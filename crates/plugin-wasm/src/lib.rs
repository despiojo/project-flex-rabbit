//! Opt-in WebAssembly sandbox for plugins (AG-31).
//!
//! A [`WasmPlugin`] adapts a guest module to the native [`Plugin`] trait of
//! `flex-plugin-api`, so the existing [`flex_plugin_api::PluginHost`] keeps
//! the lifecycle, capability checks, command boundary and fault isolation.
//! This crate adds what native plugins lack: the guest runs in the `wasmi`
//! interpreter with a fuel budget per call (CPU), a cap on linear memory and
//! tables, bounded recursion and value stack, no start function and no
//! imports other than the [`abi`] functions. See `README.md` for the ABI and
//! the measured limits.

pub mod abi;

use std::panic::resume_unwind;
use std::sync::{Arc, Mutex};

use flex_physics::{AxisLocks, BoxId, BoxProperties, BoxSpec, BoxState};
use flex_plugin_api::{
    Capabilities, Capability, MAX_COMMANDS_PER_STEP, Plugin, PluginCommand, PluginError,
    PluginManifest, StepContext, WorldView,
};
use wasmi::{
    Caller, CompilationMode, Config, EnforcedLimits, Engine, Extern, Linker, Memory, Module, Store,
    StoreLimits, StoreLimitsBuilder, TrapCode, TypedFunc, WasmParams, WasmResults,
};

use abi::status;

/// Upper bound for the guest name buffer read at load time.
const MAX_NAME_READ: u32 = 1024;
/// Minimum value stack height accepted by `wasmi`.
const MIN_STACK_BYTES: usize = 1_000;

/// Resource limits of one sandboxed plugin. Every limit is per plugin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SandboxLimits {
    /// Size of the module binary.
    pub max_module_bytes: usize,
    /// Linear memory, including the initial size declared by the module.
    pub max_memory_bytes: usize,
    /// Elements of each table, including its initial size.
    pub max_table_elements: usize,
    /// Fuel for each guest call (manifest export, init, one step, shutdown).
    /// Roughly one unit per Wasm instruction; bulk memory operations are
    /// charged per byte. Exhaustion traps with `out_of_fuel`.
    pub fuel_per_call: u64,
    /// Nested Wasm calls.
    pub max_recursion_depth: usize,
    /// Value stack of the interpreter, in bytes (at least 1000).
    pub max_stack_bytes: usize,
}

impl Default for SandboxLimits {
    fn default() -> Self {
        Self {
            max_module_bytes: 1 << 20,
            max_memory_bytes: 16 << 20,
            max_table_elements: 10_000,
            fuel_per_call: 1_000_000,
            max_recursion_depth: 256,
            max_stack_bytes: 1 << 20,
        }
    }
}

/// Reason a guest call trapped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrapKind {
    OutOfFuel,
    StackOverflow,
    MemoryOutOfBounds,
    TableOutOfBounds,
    Unreachable,
    IndirectCallToNull,
    IntegerDivisionByZero,
    IntegerOverflow,
    BadConversionToInteger,
    BadSignature,
    GrowthOperationLimited,
    OutOfSystemMemory,
    /// Any other execution error reported by the interpreter.
    Other,
}

impl TrapKind {
    fn from_error(error: &wasmi::Error) -> Self {
        match error.as_trap_code() {
            Some(TrapCode::OutOfFuel) => Self::OutOfFuel,
            Some(TrapCode::StackOverflow) => Self::StackOverflow,
            Some(TrapCode::MemoryOutOfBounds) => Self::MemoryOutOfBounds,
            Some(TrapCode::TableOutOfBounds) => Self::TableOutOfBounds,
            Some(TrapCode::UnreachableCodeReached) => Self::Unreachable,
            Some(TrapCode::IndirectCallToNull) => Self::IndirectCallToNull,
            Some(TrapCode::IntegerDivisionByZero) => Self::IntegerDivisionByZero,
            Some(TrapCode::IntegerOverflow) => Self::IntegerOverflow,
            Some(TrapCode::BadConversionToInteger) => Self::BadConversionToInteger,
            Some(TrapCode::BadSignature) => Self::BadSignature,
            Some(TrapCode::GrowthOperationLimited) => Self::GrowthOperationLimited,
            Some(TrapCode::OutOfSystemMemory) => Self::OutOfSystemMemory,
            _ => Self::Other,
        }
    }

    pub const fn code(self) -> &'static str {
        match self {
            Self::OutOfFuel => "out_of_fuel",
            Self::StackOverflow => "stack_overflow",
            Self::MemoryOutOfBounds => "memory_out_of_bounds",
            Self::TableOutOfBounds => "table_out_of_bounds",
            Self::Unreachable => "unreachable",
            Self::IndirectCallToNull => "indirect_call_to_null",
            Self::IntegerDivisionByZero => "integer_division_by_zero",
            Self::IntegerOverflow => "integer_overflow",
            Self::BadConversionToInteger => "bad_conversion_to_integer",
            Self::BadSignature => "bad_signature",
            Self::GrowthOperationLimited => "growth_operation_limited",
            Self::OutOfSystemMemory => "out_of_system_memory",
            Self::Other => "wasm_error",
        }
    }
}

/// Why a module could not become a plugin. Nothing is registered on error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoadError {
    InvalidLimits,
    ModuleTooLarge {
        size: usize,
        max: usize,
    },
    /// Fails validation or the strict structural limits of `wasmi`.
    InvalidModule(String),
    /// Imports something other than an [`abi::IMPORTS`] function.
    ForbiddenImport {
        module: String,
        name: String,
    },
    /// Linking or instantiation failed, e.g. initial memory above the limit.
    Instantiation(String),
    MissingExport(&'static str),
    /// A manifest export trapped.
    Trap {
        export: &'static str,
        trap: TrapKind,
    },
    InvalidManifest(String),
    /// The guest requested a capability not granted by the caller.
    CapabilityNotAllowed(Capability),
}

impl LoadError {
    pub const fn code(&self) -> &'static str {
        match self {
            Self::InvalidLimits => "invalid_limits",
            Self::ModuleTooLarge { .. } => "module_too_large",
            Self::InvalidModule(_) => "invalid_module",
            Self::ForbiddenImport { .. } => "forbidden_import",
            Self::Instantiation(_) => "instantiation_failed",
            Self::MissingExport(_) => "missing_export",
            Self::Trap { .. } => "plugin_trapped",
            Self::InvalidManifest(_) => "invalid_manifest",
            Self::CapabilityNotAllowed(_) => "capability_not_allowed",
        }
    }
}

/// Counters of guest calls, shared through [`WasmPlugin::stats`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SandboxStats {
    pub calls: u64,
    pub last_fuel_used: u64,
    pub max_fuel_used: u64,
    /// Current linear memory size.
    pub memory_bytes: usize,
    pub last_trap: Option<TrapKind>,
}

/// Read-only copy of what the declared capabilities allow, taken before each
/// hook. `None` means denied.
struct Snapshot {
    gravity: Option<[f32; 3]>,
    timestep: Option<f64>,
    paused: Option<bool>,
    boxes: Option<Vec<Option<[f32; 13]>>>,
    contacts: Option<usize>,
}

fn pack_state(state: &BoxState) -> [f32; 13] {
    let mut out = [0.0; 13];
    out[0..3].copy_from_slice(&state.pose.translation);
    out[3..7].copy_from_slice(&state.pose.rotation);
    out[7..10].copy_from_slice(&state.linear_velocity);
    out[10..13].copy_from_slice(&state.angular_velocity);
    out
}

impl Snapshot {
    fn take(world: &WorldView<'_>) -> Self {
        let boxes = world.box_ids().ok().map(|ids| {
            let len = ids.iter().map(|id| id.index() + 1).max().unwrap_or(0);
            let mut boxes = vec![None; len];
            for id in ids {
                boxes[id.index()] = world.box_state(id).ok().map(|s| pack_state(&s));
            }
            boxes
        });
        Self {
            gravity: world.gravity().ok(),
            timestep: world.timestep_seconds().ok(),
            paused: world.is_paused().ok(),
            boxes,
            contacts: world.contacts().ok().map(|c| c.len()),
        }
    }
}

struct HostState {
    limits: StoreLimits,
    capabilities: Capabilities,
    view: Option<Snapshot>,
    accepting_commands: bool,
    commands: Vec<PluginCommand>,
}

impl HostState {
    fn queue(&mut self, command: PluginCommand) -> i32 {
        if !self.accepting_commands {
            return status::INVALID_PHASE;
        }
        if !self.capabilities.contains(command.required_capability()) {
            return status::CAPABILITY_DENIED;
        }
        if self.commands.len() >= MAX_COMMANDS_PER_STEP {
            return status::COMMAND_BUDGET_EXCEEDED;
        }
        self.commands.push(command);
        status::OK
    }

    fn read<T>(&self, f: impl FnOnce(&Snapshot) -> Option<T>) -> Result<T, i32> {
        let view = self.view.as_ref().ok_or(status::INVALID_PHASE)?;
        f(view).ok_or(status::CAPABILITY_DENIED)
    }
}

fn write_guest(caller: &mut Caller<'_, HostState>, ptr: i32, bytes: &[u8]) -> i32 {
    let Some(memory) = caller
        .get_export(abi::EXPORT_MEMORY)
        .and_then(Extern::into_memory)
    else {
        return status::INVALID_ARGUMENT;
    };
    match memory.write(caller, ptr as u32 as usize, bytes) {
        Ok(()) => status::OK,
        Err(_) => status::INVALID_ARGUMENT,
    }
}

fn f32_bytes(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn box_index(index: i32) -> Option<BoxId> {
    usize::try_from(index).ok().map(BoxId::from_index)
}

fn count(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

fn define_imports(linker: &mut Linker<HostState>) -> Result<(), wasmi::Error> {
    let m = abi::IMPORT_MODULE;
    linker.func_wrap(
        m,
        "gravity",
        |mut c: Caller<'_, HostState>, out: i32| match c.data().read(|s| s.gravity) {
            Ok(g) => write_guest(&mut c, out, &f32_bytes(&g)),
            Err(code) => code,
        },
    )?;
    linker.func_wrap(
        m,
        "timestep",
        |mut c: Caller<'_, HostState>, out: i32| match c.data().read(|s| s.timestep) {
            Ok(dt) => write_guest(&mut c, out, &dt.to_le_bytes()),
            Err(code) => code,
        },
    )?;
    linker.func_wrap(m, "is_paused", |c: Caller<'_, HostState>| {
        c.data().read(|s| s.paused).map_or_else(|e| e, i32::from)
    })?;
    linker.func_wrap(m, "box_count", |c: Caller<'_, HostState>| {
        c.data()
            .read(|s| s.boxes.as_ref().map(Vec::len))
            .map_or_else(|e| e, count)
    })?;
    linker.func_wrap(
        m,
        "box_state",
        |mut c: Caller<'_, HostState>, index: i32, out: i32| {
            let state = c.data().read(|s| {
                s.boxes.as_ref().map(|boxes| {
                    usize::try_from(index)
                        .ok()
                        .and_then(|i| boxes.get(i).copied().flatten())
                })
            });
            match state {
                Ok(Some(state)) => write_guest(&mut c, out, &f32_bytes(&state)),
                Ok(None) => status::UNKNOWN_BOX,
                Err(code) => code,
            }
        },
    )?;
    linker.func_wrap(m, "contact_count", |c: Caller<'_, HostState>| {
        c.data().read(|s| s.contacts).map_or_else(|e| e, count)
    })?;
    linker.func_wrap(
        m,
        "set_gravity",
        |mut c: Caller<'_, HostState>, x: f32, y: f32, z: f32| {
            c.data_mut().queue(PluginCommand::SetGravity([x, y, z]))
        },
    )?;
    linker.func_wrap(
        m,
        "add_box",
        |mut c: Caller<'_, HostState>,
         cx: f32,
         cy: f32,
         cz: f32,
         hx: f32,
         hy: f32,
         hz: f32,
         mass: f32,
         vx: f32,
         vy: f32,
         vz: f32| {
            c.data_mut().queue(PluginCommand::AddBox(BoxSpec {
                center: [cx, cy, cz],
                half_extents: [hx, hy, hz],
                mass,
                linear_velocity: [vx, vy, vz],
                ..BoxSpec::default()
            }))
        },
    )?;
    linker.func_wrap(
        m,
        "set_box_locks",
        |mut c: Caller<'_, HostState>, index: i32, mask: i32| {
            let Some(id) = box_index(index) else {
                return status::INVALID_ARGUMENT;
            };
            if mask & !abi::LOCK_MASK_BITS != 0 {
                return status::INVALID_ARGUMENT;
            }
            let bit = |i: i32| mask & (1 << i) != 0;
            let locks = AxisLocks {
                translation: [bit(0), bit(1), bit(2)],
                rotation: [bit(3), bit(4), bit(5)],
            };
            c.data_mut().queue(PluginCommand::SetBoxLocks { id, locks })
        },
    )?;
    linker.func_wrap(
        m,
        "set_box_properties",
        |mut c: Caller<'_, HostState>,
         index: i32,
         friction: f32,
         restitution: f32,
         linear_damping: f32,
         angular_damping: f32,
         ccd: i32| {
            let (Some(id), true) = (box_index(index), matches!(ccd, 0 | 1)) else {
                return status::INVALID_ARGUMENT;
            };
            let properties = BoxProperties {
                friction,
                restitution,
                linear_damping,
                angular_damping,
                ccd: ccd == 1,
            };
            c.data_mut()
                .queue(PluginCommand::SetBoxProperties { id, properties })
        },
    )?;
    linker.func_wrap(
        m,
        "apply_box_impulse",
        |mut c: Caller<'_, HostState>, index: i32, x: f32, y: f32, z: f32| {
            let Some(id) = box_index(index) else {
                return status::INVALID_ARGUMENT;
            };
            c.data_mut().queue(PluginCommand::ApplyBoxImpulse {
                id,
                impulse: [x, y, z],
            })
        },
    )?;
    Ok(())
}

fn engine(limits: &SandboxLimits) -> Engine {
    let mut config = Config::default();
    config
        .consume_fuel(true)
        .compilation_mode(CompilationMode::Eager)
        .enforced_limits(EnforcedLimits::strict())
        .allow_start_fn(false)
        .set_max_recursion_depth(limits.max_recursion_depth)
        .set_max_stack_height(limits.max_stack_bytes);
    Engine::new(&config)
}

/// Calls a guest export with a fresh fuel budget and records statistics.
fn call<P: WasmParams, R: WasmResults>(
    store: &mut Store<HostState>,
    memory: Memory,
    stats: &Mutex<SandboxStats>,
    fuel: u64,
    func: &TypedFunc<P, R>,
    params: P,
) -> Result<R, TrapKind> {
    store.set_fuel(fuel).expect("fuel metering is enabled");
    let result = func.call(&mut *store, params);
    let used = fuel - store.get_fuel().expect("fuel metering is enabled");
    let result = result.map_err(|e| TrapKind::from_error(&e));
    let mut stats = stats.lock().unwrap_or_else(|e| e.into_inner());
    stats.calls += 1;
    stats.last_fuel_used = used;
    stats.max_fuel_used = stats.max_fuel_used.max(used);
    stats.memory_bytes = memory.data_size(&*store);
    if let Err(trap) = result {
        stats.last_trap = Some(trap);
    }
    result
}

fn trap_error(trap: TrapKind) -> PluginError {
    PluginError::Failed(format!("wasm_trap: {}", trap.code()))
}

fn status_error(code: i32) -> PluginError {
    PluginError::Failed(format!("guest_status: {code}"))
}

/// A guest module behind the native [`Plugin`] trait. Register it in a
/// `PluginHost` like any native plugin.
pub struct WasmPlugin {
    store: Store<HostState>,
    memory: Memory,
    manifest: PluginManifest,
    init: Option<TypedFunc<(), i32>>,
    on_step: TypedFunc<i64, i32>,
    shutdown: Option<TypedFunc<(), ()>>,
    fuel_per_call: u64,
    stats: Arc<Mutex<SandboxStats>>,
}

impl WasmPlugin {
    /// Validates, links and instantiates `wasm` (binary format) under
    /// `limits`, then reads its manifest exports, each with its own fuel.
    /// Rejects any capability not explicitly allowed by the caller.
    pub fn load(
        wasm: &[u8],
        limits: SandboxLimits,
        allowed_capabilities: Capabilities,
    ) -> Result<Self, LoadError> {
        if limits.max_stack_bytes < MIN_STACK_BYTES
            || limits.max_recursion_depth == 0
            || limits.fuel_per_call == 0
        {
            return Err(LoadError::InvalidLimits);
        }
        if wasm.len() > limits.max_module_bytes {
            return Err(LoadError::ModuleTooLarge {
                size: wasm.len(),
                max: limits.max_module_bytes,
            });
        }
        let engine = engine(&limits);
        let module =
            Module::new(&engine, wasm).map_err(|e| LoadError::InvalidModule(e.to_string()))?;
        for import in module.imports() {
            let allowed = import.module() == abi::IMPORT_MODULE
                && abi::IMPORTS.iter().any(|(name, _)| *name == import.name());
            if !allowed {
                return Err(LoadError::ForbiddenImport {
                    module: import.module().to_owned(),
                    name: import.name().to_owned(),
                });
            }
        }
        let state = HostState {
            limits: StoreLimitsBuilder::new()
                .memory_size(limits.max_memory_bytes)
                .table_elements(limits.max_table_elements)
                .instances(1)
                .memories(1)
                .tables(1)
                .build(),
            capabilities: Capabilities::NONE,
            view: None,
            accepting_commands: false,
            commands: Vec::new(),
        };
        let mut store = Store::new(&engine, state);
        store.limiter(|state| &mut state.limits);
        store
            .set_fuel(limits.fuel_per_call)
            .expect("fuel metering is enabled");
        let mut linker = Linker::new(&engine);
        define_imports(&mut linker).expect("import names are unique");
        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .map_err(|e| LoadError::Instantiation(e.to_string()))?;

        let memory = instance
            .get_memory(&store, abi::EXPORT_MEMORY)
            .ok_or(LoadError::MissingExport(abi::EXPORT_MEMORY))?;
        let required = |name: &'static str| LoadError::MissingExport(name);
        let api_version = instance
            .get_typed_func::<(), i32>(&store, abi::EXPORT_API_VERSION)
            .map_err(|_| required(abi::EXPORT_API_VERSION))?;
        let name = instance
            .get_typed_func::<(), i64>(&store, abi::EXPORT_NAME)
            .map_err(|_| required(abi::EXPORT_NAME))?;
        let capabilities = instance
            .get_typed_func::<(), i32>(&store, abi::EXPORT_CAPABILITIES)
            .map_err(|_| required(abi::EXPORT_CAPABILITIES))?;
        let on_step = instance
            .get_typed_func::<i64, i32>(&store, abi::EXPORT_ON_STEP)
            .map_err(|_| required(abi::EXPORT_ON_STEP))?;
        // Optional exports must still have the right signature if present.
        let init = match instance.get_export(&store, abi::EXPORT_INIT) {
            None => None,
            Some(_) => Some(
                instance
                    .get_typed_func::<(), i32>(&store, abi::EXPORT_INIT)
                    .map_err(|_| required(abi::EXPORT_INIT))?,
            ),
        };
        let shutdown = match instance.get_export(&store, abi::EXPORT_SHUTDOWN) {
            None => None,
            Some(_) => Some(
                instance
                    .get_typed_func::<(), ()>(&store, abi::EXPORT_SHUTDOWN)
                    .map_err(|_| required(abi::EXPORT_SHUTDOWN))?,
            ),
        };

        let stats = Arc::new(Mutex::new(SandboxStats::default()));
        let fuel = limits.fuel_per_call;
        let trap = |export| move |trap| LoadError::Trap { export, trap };
        let api_version = call(&mut store, memory, &stats, fuel, &api_version, ())
            .map_err(trap(abi::EXPORT_API_VERSION))?;
        let packed =
            call(&mut store, memory, &stats, fuel, &name, ()).map_err(trap(abi::EXPORT_NAME))?;
        let mask = call(&mut store, memory, &stats, fuel, &capabilities, ())
            .map_err(trap(abi::EXPORT_CAPABILITIES))?;

        let (ptr, len) = (packed as u32, (packed >> 32) as u32);
        if len > MAX_NAME_READ {
            return Err(LoadError::InvalidManifest(format!("name length {len}")));
        }
        let mut name = vec![0; len as usize];
        memory
            .read(&store, ptr as usize, &mut name)
            .map_err(|_| LoadError::InvalidManifest("name out of bounds".to_owned()))?;
        let name = String::from_utf8(name)
            .map_err(|_| LoadError::InvalidManifest("name is not UTF-8".to_owned()))?;
        let capabilities = abi::capabilities_from_mask(mask)
            .ok_or_else(|| LoadError::InvalidManifest(format!("capability mask {mask:#x}")))?;
        if let Some(capability) = capabilities
            .iter()
            .find(|&capability| !allowed_capabilities.contains(capability))
        {
            return Err(LoadError::CapabilityNotAllowed(capability));
        }
        store.data_mut().capabilities = capabilities;

        Ok(Self {
            store,
            memory,
            manifest: PluginManifest {
                name,
                api_version: api_version as u32,
                capabilities,
            },
            init,
            on_step,
            shutdown,
            fuel_per_call: fuel,
            stats,
        })
    }

    /// Handle to this plugin's call statistics; stays valid after the plugin
    /// is moved into a host.
    pub fn stats(&self) -> Arc<Mutex<SandboxStats>> {
        Arc::clone(&self.stats)
    }

    fn call<P: WasmParams, R: WasmResults>(
        &mut self,
        func: TypedFunc<P, R>,
        params: P,
    ) -> Result<R, TrapKind> {
        call(
            &mut self.store,
            self.memory,
            &self.stats,
            self.fuel_per_call,
            &func,
            params,
        )
    }
}

impl Plugin for WasmPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    fn init(&mut self, world: &WorldView<'_>) -> Result<(), PluginError> {
        let Some(init) = self.init else {
            return Ok(());
        };
        self.store.data_mut().view = Some(Snapshot::take(world));
        let result = self.call(init, ());
        self.store.data_mut().view = None;
        match result.map_err(trap_error)? {
            status::OK => Ok(()),
            code => Err(status_error(code)),
        }
    }

    fn on_step(&mut self, ctx: &mut StepContext<'_>) -> Result<(), PluginError> {
        let state = self.store.data_mut();
        state.view = Some(Snapshot::take(ctx.world()));
        state.accepting_commands = true;
        state.commands.clear();
        let result = self.call(self.on_step, ctx.tick() as i64);
        let state = self.store.data_mut();
        state.view = None;
        state.accepting_commands = false;
        let commands = std::mem::take(&mut state.commands);
        match result.map_err(trap_error)? {
            status::OK => commands.into_iter().try_for_each(|c| ctx.submit(c)),
            code => Err(status_error(code)),
        }
    }

    /// A trap here unwinds without invoking the panic hook, so the host
    /// records the plugin as faulted in `Hook::Shutdown` and prints nothing.
    fn shutdown(&mut self) {
        if let Some(shutdown) = self.shutdown
            && let Err(trap) = self.call(shutdown, ())
        {
            resume_unwind(Box::new(format!("wasm_trap: {}", trap.code())));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::abi;

    #[test]
    fn capability_mask_rejects_unknown_bits() {
        assert_eq!(
            abi::capabilities_from_mask(0x7f).map(|c| c.iter().count()),
            Some(7)
        );
        assert_eq!(abi::capabilities_from_mask(0x80), None);
        assert_eq!(abi::capabilities_from_mask(-1), None);
    }
}
