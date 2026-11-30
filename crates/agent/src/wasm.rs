//! Opt-in loading of sandboxed WASM plugins (AG-31), shared by `flex-mcp`
//! and the graphical application so both apply the same allow-list rules.
//!
//! Capabilities are granted only by whoever starts the process: a guest
//! module cannot grant itself any, and no MCP tool loads modules at runtime.

use std::path::Path;

use flex_plugin_api::{Capabilities, Capability, Plugin};
use flex_plugin_wasm::{SandboxLimits, WasmPlugin};

/// Upper bound of `--plugin-wasm` modules per process.
pub const MAX_WASM_PLUGINS: usize = 8;

/// Parses a comma-separated list of [`Capability::code`] values.
///
/// Returns the first unknown name on failure.
pub fn parse_capabilities(list: &str) -> Result<Capabilities, String> {
    list.split(',')
        .map(str::trim)
        .try_fold(Capabilities::NONE, |set, name| {
            Capability::ALL
                .into_iter()
                .find(|capability| capability.code() == name)
                .map(|capability| set.with(capability))
                .ok_or_else(|| name.to_owned())
        })
}

/// Comma-separated list of every capability code, for error messages.
pub fn capability_codes() -> String {
    Capability::ALL
        .iter()
        .map(|capability| capability.code())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Reads and instantiates one module after checking its size, rejecting any
/// declared capability outside `allowed`. Errors start with a stable code
/// (`io_error`, `module_too_large` or the sandbox's own load code).
pub fn load_wasm_plugin(
    path: &Path,
    allowed: Capabilities,
    fuel: Option<u64>,
) -> Result<WasmPlugin, String> {
    let mut limits = SandboxLimits::default();
    if let Some(fuel) = fuel {
        limits.fuel_per_call = fuel;
    }
    let size = std::fs::metadata(path)
        .map_err(|error| format!("io_error: {error}"))?
        .len();
    if size > limits.max_module_bytes as u64 {
        return Err(format!(
            "module_too_large: {size} > {} bytes",
            limits.max_module_bytes
        ));
    }
    let bytes = std::fs::read(path).map_err(|error| format!("io_error: {error}"))?;
    WasmPlugin::load(&bytes, limits, allowed)
        .map_err(|error| format!("{}: {error:?}", error.code()))
}

/// One-line summary of a loaded module: name, capabilities and fuel.
pub fn describe(plugin: &WasmPlugin, fuel: Option<u64>) -> String {
    let manifest = plugin.manifest();
    let capabilities: Vec<_> = manifest.capabilities.iter().map(Capability::code).collect();
    format!(
        "{} [{}] fuel {}",
        manifest.name,
        capabilities.join(", "),
        fuel.unwrap_or(SandboxLimits::default().fuel_per_call)
    )
}
