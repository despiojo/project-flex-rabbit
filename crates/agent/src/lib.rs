//! MCP server that exposes the headless `flex-physics` simulation to agents.
//!
//! The server speaks JSON-RPC 2.0 over newline-delimited stdio and implements
//! tools plus read-only resource and prompt discovery. It owns one simulation
//! per process. Built-in headless tools, resources and prompts perform no file
//! or network I/O; trusted native plugins can perform arbitrary I/O, while
//! opt-in WASM plugins run sandboxed with the capabilities granted at startup.
//! Tool
//! failures are returned as results with `isError: true`
//! and a stable `code`, so the caller can correct its arguments; malformed
//! protocol messages receive JSON-RPC errors.

use flex_physics::{
    Abilities, BoxId, BoxProperties, BoxSpec, BoxState, ControlInput, ControllerSpec, Diagnostics,
    PhysicsError, PlatformSpec, Pose, Scenario, Simulation,
};
use flex_plugin_api::{
    Capability, Fault, HostError, MAX_PLUGIN_TOOL_IO_BYTES, Plugin, PluginCommand, PluginError,
    PluginHost, PluginManifest, PluginToolCallError, StepContext, qualified_tool_name,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub mod capture;
mod catalog;
pub mod cli;
pub mod evaluate;
pub mod measurements;
pub mod media;
#[cfg(windows)]
pub mod pipe;
pub mod sweep;
pub mod wasm;

/// Supported MCP revisions, newest first.
pub const PROTOCOL_VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];
/// Upper bound on fixed steps advanced by a single `sim_step` call.
pub const MAX_STEPS_PER_CALL: u32 = 36_000;
/// Upper bound on boxes in a scenario plus runtime additions.
pub const MAX_BOXES: usize = 1_000;
pub const MAX_PLATFORMS: usize = 1_000;
/// Upper bound on contacts returned by `sim_contacts`.
pub const MAX_CONTACTS: usize = 4_096;
pub const MAX_RECORDED_COMMANDS: usize = 10_000;
pub const MAX_RECORDING_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_PLUGIN_EVENTS: usize = 128;
const RECORDING_ENVELOPE_BYTES: usize = 128;
const RECORDED_COMMAND_ENVELOPE_BYTES: usize = 64;

const INSTRUCTIONS: &str = "Headless 3D rigid-body simulation restricted to the XY plane. \
Units: metres, seconds, radians; quaternions are [x, y, z, w]; the floor top is Y=0. \
A default scenario (one box) exists at start. Use sim_create to define a scenario, or \
sim_load_scene to load a flex-scene v1 document with joints (schema flex://schemas/scene, \
examples flex://scenes/examples/*); sim_step advances and returns validation metrics, and \
sim_state or sim_contacts inspect; platforms are static boxes and an optional controller \
accepts held move_x/jump input through sim_control. sim_evaluate scores candidate scenarios in isolated \
simulations without changing the world. Errors carry a stable code; an invalid_state fault persists \
until sim_reset, sim_create or sim_load_scene.";

// The scene format bounds bodies at least as tightly as the headless server.
const _: () = assert!(flex_scene::MAX_BODIES <= MAX_BOXES);

const JSONRPC_PARSE_ERROR: i64 = -32700;
const JSONRPC_INVALID_REQUEST: i64 = -32600;
const JSONRPC_METHOD_NOT_FOUND: i64 = -32601;
const JSONRPC_INVALID_PARAMS: i64 = -32602;

/// A tool failure reported to the agent with a stable code.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolError {
    pub code: &'static str,
    pub message: String,
    pub data: Option<Value>,
}

type BeforeStepHook<'a> = dyn FnMut(&mut Simulation) -> Result<(), ToolError> + 'a;
type AfterStepHook<'a> = dyn FnMut(&Simulation) + 'a;

impl ToolError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }

    fn to_json(&self) -> Value {
        let mut error = json!({ "code": self.code, "message": self.message });
        if let Some(data) = &self.data {
            error["data"] = data.clone();
        }
        json!({ "error": error })
    }
}

impl From<PhysicsError> for ToolError {
    fn from(error: PhysicsError) -> Self {
        physics_error(&error)
    }
}

/// Explicit opt-in example used by the headless and graphical binaries.
pub struct DemoGravityPlugin;

impl Plugin for DemoGravityPlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new("examples.gravity", &[Capability::CommandWorld])
    }

    fn on_step(&mut self, ctx: &mut StepContext<'_>) -> Result<(), PluginError> {
        ctx.submit(PluginCommand::SetGravity([0.0, -4.0, 0.0]))
    }
}

fn physics_error(error: &PhysicsError) -> ToolError {
    match error {
        PhysicsError::InvalidConfiguration => ToolError::new(
            "invalid_configuration",
            "values must be finite; extents, mass and static contact frequency > 0; friction, damping and soft CCD prediction >= 0; restitution in 0..=1; \
             solver_iterations in 1..=128; timestep in 0.0001..=1 s; box Z velocity must be 0; \
             controller body must reference a scenario box, speeds/accelerations >= 0, jump_release_scale and ground_normal_min_y in 0..=1, \
             squeeze_height_scale in 0.2..=1, squeeze_width_scale in 1..=2, wall_normal_min_x in 0..=1, heavy_mass_scale in 1..=20; \
             player inputs and abilities require a controller",
        ),
        PhysicsError::InvalidElapsed => ToolError::new("invalid_elapsed", "invalid elapsed time"),
        PhysicsError::UnknownBox => ToolError::new("unknown_box", "box id does not exist"),
        PhysicsError::NotPaused => ToolError::new("not_paused", "simulation is not paused"),
        PhysicsError::InvalidJoint => ToolError::new("invalid_joint", "invalid joint state"),
        PhysicsError::InvalidState { .. } => ToolError::new(
            "invalid_state",
            format!("{error:?}; call sim_reset, sim_create or sim_load_scene to recover"),
        ),
    }
}

fn fault_json(fault: &Option<PhysicsError>) -> Value {
    match fault {
        None => Value::Null,
        Some(e) => {
            let e = physics_error(e);
            json!({ "code": e.code, "message": e.message })
        }
    }
}

fn parse<T: DeserializeOwned>(args: Value) -> Result<T, ToolError> {
    let args = if args.is_null() { json!({}) } else { args };
    serde_json::from_value(args).map_err(|e| ToolError::new("invalid_arguments", e.to_string()))
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct BoxInput {
    center: [f32; 3],
    half_extents: [f32; 3],
    angle_z: f32,
    linear_velocity: [f32; 3],
    angular_velocity_z: f32,
    mass: f32,
    friction: f32,
    restitution: f32,
    linear_damping: f32,
    angular_damping: f32,
    ccd: bool,
    soft_ccd_prediction: f32,
}

impl Default for BoxInput {
    fn default() -> Self {
        let b = BoxSpec::default();
        Self {
            center: b.center,
            half_extents: b.half_extents,
            angle_z: b.angle_z,
            linear_velocity: b.linear_velocity,
            angular_velocity_z: b.angular_velocity_z,
            mass: b.mass,
            friction: b.friction,
            restitution: b.restitution,
            linear_damping: b.linear_damping,
            angular_damping: b.angular_damping,
            ccd: b.ccd,
            soft_ccd_prediction: b.soft_ccd_prediction,
        }
    }
}

impl From<BoxInput> for BoxSpec {
    fn from(b: BoxInput) -> Self {
        Self {
            center: b.center,
            half_extents: b.half_extents,
            angle_z: b.angle_z,
            linear_velocity: b.linear_velocity,
            angular_velocity_z: b.angular_velocity_z,
            mass: b.mass,
            friction: b.friction,
            restitution: b.restitution,
            linear_damping: b.linear_damping,
            angular_damping: b.angular_damping,
            ccd: b.ccd,
            soft_ccd_prediction: b.soft_ccd_prediction,
            mesh: None,
        }
    }
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct PlatformInput {
    center: [f32; 3],
    half_extents: [f32; 3],
    angle_z: f32,
    friction: f32,
    restitution: f32,
    permeable: bool,
}

impl Default for PlatformInput {
    fn default() -> Self {
        let p = PlatformSpec::default();
        Self {
            center: p.center,
            half_extents: p.half_extents,
            angle_z: p.angle_z,
            friction: p.friction,
            restitution: p.restitution,
            permeable: p.permeable,
        }
    }
}

impl From<PlatformInput> for PlatformSpec {
    fn from(p: PlatformInput) -> Self {
        Self {
            center: p.center,
            half_extents: p.half_extents,
            angle_z: p.angle_z,
            friction: p.friction,
            restitution: p.restitution,
            permeable: p.permeable,
        }
    }
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct ControllerInput {
    body: usize,
    max_speed: f32,
    acceleration: f32,
    air_acceleration: f32,
    jump_speed: f32,
    coyote_steps: u32,
    jump_buffer_steps: u32,
    jump_release_scale: f32,
    ground_normal_min_y: f32,
    squeeze_height_scale: f32,
    squeeze_width_scale: f32,
    wall_normal_min_x: f32,
    wall_slide_speed: f32,
    wall_jump_speed_x: f32,
    heavy_mass_scale: f32,
    melt_height_scale: f32,
    melt_width_scale: f32,
    melt_speed_scale: f32,
    melt_mass_scale: f32,
}

impl Default for ControllerInput {
    fn default() -> Self {
        let c = ControllerSpec::default();
        Self {
            body: c.body.index(),
            max_speed: c.max_speed,
            acceleration: c.acceleration,
            air_acceleration: c.air_acceleration,
            jump_speed: c.jump_speed,
            coyote_steps: c.coyote_steps,
            jump_buffer_steps: c.jump_buffer_steps,
            jump_release_scale: c.jump_release_scale,
            ground_normal_min_y: c.ground_normal_min_y,
            squeeze_height_scale: c.squeeze_height_scale,
            squeeze_width_scale: c.squeeze_width_scale,
            wall_normal_min_x: c.wall_normal_min_x,
            wall_slide_speed: c.wall_slide_speed,
            wall_jump_speed_x: c.wall_jump_speed_x,
            heavy_mass_scale: c.heavy_mass_scale,
            melt_height_scale: c.melt_height_scale,
            melt_width_scale: c.melt_width_scale,
            melt_speed_scale: c.melt_speed_scale,
            melt_mass_scale: c.melt_mass_scale,
        }
    }
}

impl From<ControllerInput> for ControllerSpec {
    fn from(c: ControllerInput) -> Self {
        Self {
            body: BoxId::from_index(c.body),
            max_speed: c.max_speed,
            acceleration: c.acceleration,
            air_acceleration: c.air_acceleration,
            jump_speed: c.jump_speed,
            coyote_steps: c.coyote_steps,
            jump_buffer_steps: c.jump_buffer_steps,
            jump_release_scale: c.jump_release_scale,
            ground_normal_min_y: c.ground_normal_min_y,
            squeeze_height_scale: c.squeeze_height_scale,
            squeeze_width_scale: c.squeeze_width_scale,
            wall_normal_min_x: c.wall_normal_min_x,
            wall_slide_speed: c.wall_slide_speed,
            wall_jump_speed_x: c.wall_jump_speed_x,
            heavy_mass_scale: c.heavy_mass_scale,
            melt_height_scale: c.melt_height_scale,
            melt_width_scale: c.melt_width_scale,
            melt_speed_scale: c.melt_speed_scale,
            melt_mass_scale: c.melt_mass_scale,
            soft_body: None,
        }
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct ControlToolInput {
    move_x: f32,
    jump: bool,
    #[serde(default)]
    squeeze: bool,
    #[serde(default)]
    heavy: bool,
    #[serde(default)]
    melt: bool,
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct AbilitiesInput {
    squeeze: bool,
    stick: bool,
    heavy: bool,
    melt: bool,
}

impl ControlToolInput {
    fn validate(&self) -> Result<(), ToolError> {
        if !self.move_x.is_finite() || !(-1.0..=1.0).contains(&self.move_x) {
            return Err(ToolError::new(
                "invalid_arguments",
                "move_x must be finite and in -1..=1",
            ));
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct ScenarioInput {
    seed: u64,
    gravity: [f32; 3],
    floor_half_extents: [f32; 3],
    floor_friction: f32,
    floor_restitution: f32,
    solver_iterations: usize,
    static_contact_frequency_hz: Option<f32>,
    boxes: Vec<BoxInput>,
    platforms: Vec<PlatformInput>,
    controller: Option<ControllerInput>,
}

impl Default for ScenarioInput {
    fn default() -> Self {
        let s = Scenario::default();
        Self {
            seed: s.seed,
            gravity: s.gravity,
            floor_half_extents: s.floor_half_extents,
            floor_friction: s.floor_friction,
            floor_restitution: s.floor_restitution,
            solver_iterations: s.solver_iterations,
            static_contact_frequency_hz: s.static_contact_frequency_hz,
            boxes: vec![BoxInput::default()],
            platforms: Vec::new(),
            controller: None,
        }
    }
}

impl From<ScenarioInput> for Scenario {
    fn from(input: ScenarioInput) -> Self {
        Self {
            seed: input.seed,
            gravity: input.gravity,
            floor_half_extents: input.floor_half_extents,
            floor_friction: input.floor_friction,
            floor_restitution: input.floor_restitution,
            solver_iterations: input.solver_iterations,
            static_contact_frequency_hz: input.static_contact_frequency_hz,
            boxes: input.boxes.into_iter().map(BoxSpec::from).collect(),
            platforms: input
                .platforms
                .into_iter()
                .map(PlatformSpec::from)
                .collect(),
            static_meshes: Vec::new(),
            controller: input.controller.map(ControllerSpec::from),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LoadSceneInput {
    scene: Option<Value>,
    example: Option<String>,
}

impl LoadSceneInput {
    /// Resolves the input to a validated scene and its source document.
    fn resolve(&self) -> Result<(flex_scene::Scene, Value), ToolError> {
        let bytes = match (&self.scene, &self.example) {
            (Some(scene), None) => serde_json::to_vec(scene)
                .map_err(|e| ToolError::new("invalid_arguments", e.to_string()))?,
            (None, Some(id)) => flex_scene::EXAMPLES
                .iter()
                .find(|e| e.id == id)
                .ok_or_else(|| {
                    ToolError::new(
                        "unknown_example",
                        "example must be an id listed under flex://scenes/examples/",
                    )
                })?
                .source
                .as_bytes()
                .to_vec(),
            _ => {
                return Err(ToolError::new(
                    "invalid_arguments",
                    "provide exactly one of scene or example",
                ));
            }
        };
        let scene = flex_scene::parse(&bytes).map_err(scene_errors)?;
        let document = serde_json::from_slice(&bytes)
            .map_err(|e| ToolError::new("internal_error", e.to_string()))?;
        Ok((scene, document))
    }
}

/// Reports scene validation or construction errors consistently across hosts.
pub fn scene_errors(errors: Vec<flex_scene::SceneError>) -> ToolError {
    ToolError {
        code: "invalid_scene",
        message: format!(
            "scene failed validation with {} error(s); see data.errors",
            errors.len()
        ),
        data: Some(json!({ "errors": errors })),
    }
}

/// Resolves a live scene without filesystem access and enforces live world limits.
pub fn resolve_live_scene(
    arguments: Value,
) -> Result<(flex_scene::Scene, Option<String>), ToolError> {
    let input: LoadSceneInput = parse(arguments)?;
    let (scene, _) = input.resolve()?;
    if scene.scenario().boxes.len() > MAX_LIVE_BOXES {
        return Err(ToolError::new(
            "limit_exceeded",
            "live mode allows at most 64 boxes",
        ));
    }
    if scene.scenario().platforms.len() > MAX_LIVE_PLATFORMS {
        return Err(ToolError::new(
            "limit_exceeded",
            "live mode allows at most 64 platforms",
        ));
    }
    Ok((scene, input.example))
}

/// Returns the normal simulation state and the identifiers of a loaded scene.
pub fn loaded_scene_state(sim: &mut Simulation, scene: &flex_scene::Scene) -> Value {
    let mut state = SimulationTools { sim }.state(true);
    state["scene"] = json!({
        "name": scene.name(),
        "body_ids": scene.body_ids(),
        "joint_ids": scene.joint_ids(),
        "joint_count": scene.articulation().joints.len(),
    });
    state
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StepInput {
    #[serde(default = "one")]
    steps: u32,
}

fn one() -> u32 {
    1
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct ConfigureInput {
    gravity: Option<[f32; 3]>,
    timestep_seconds: Option<f64>,
    solver_iterations: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BoxPropertiesInput {
    id: usize,
    friction: Option<f32>,
    restitution: Option<f32>,
    linear_damping: Option<f32>,
    angular_damping: Option<f32>,
    ccd: Option<bool>,
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct StateInput {
    include_boxes: bool,
}

impl Default for StateInput {
    fn default() -> Self {
        Self {
            include_boxes: true,
        }
    }
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct ContactsInput {
    limit: usize,
}

impl Default for ContactsInput {
    fn default() -> Self {
        Self { limit: 256 }
    }
}

fn vec3_schema(description: &str) -> Value {
    json!({
        "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3,
        "description": description
    })
}

fn box_properties_schema() -> Value {
    json!({
        "center": vec3_schema("Initial centre in metres; default [0, 2, 0]."),
        "half_extents": vec3_schema("Half extents in metres, each > 0; default [0.5, 0.5, 0.5]."),
        "angle_z": { "type": "number", "description": "Initial rotation about Z in radians." },
        "linear_velocity": vec3_schema("Initial velocity in m/s; Z must be 0."),
        "angular_velocity_z": { "type": "number", "description": "Initial angular velocity about Z in rad/s." },
        "mass": { "type": "number", "exclusiveMinimum": 0, "description": "Mass in kg; default 1." },
        "friction": { "type": "number", "minimum": 0, "description": "Default 0.5." },
        "restitution": { "type": "number", "minimum": 0, "maximum": 1 },
        "linear_damping": { "type": "number", "minimum": 0 },
        "angular_damping": { "type": "number", "minimum": 0 },
        "ccd": { "type": "boolean", "description": "Continuous collision detection." },
        "soft_ccd_prediction": { "type": "number", "minimum": 0, "default": 0, "description": "Predictive contact distance in metres, independent of hard CCD." }
    })
}

fn platform_schema() -> Value {
    json!({
        "type": "object", "additionalProperties": false,
        "properties": {
            "center": vec3_schema("Default [0, 1, 0] metres."),
            "half_extents": vec3_schema("Positive half extents; default [1, 0.25, 0.5]."),
            "angle_z": { "type": "number", "description": "Radians; default 0." },
            "friction": { "type": "number", "minimum": 0, "default": 0.5 },
            "restitution": { "type": "number", "minimum": 0, "maximum": 1, "default": 0 },
            "permeable": { "type": "boolean", "default": false }
        }
    })
}

fn controller_schema() -> Value {
    json!({
        "type": ["object", "null"], "additionalProperties": false,
        "properties": {
            "body": { "type": "integer", "minimum": 0, "default": 0, "description": "Scenario box index." },
            "max_speed": { "type": "number", "minimum": 0, "default": 5 },
            "acceleration": { "type": "number", "minimum": 0, "default": 40 },
            "air_acceleration": { "type": "number", "minimum": 0, "default": 15 },
            "jump_speed": { "type": "number", "minimum": 0, "default": 6 },
            "coyote_steps": { "type": "integer", "minimum": 0, "maximum": 4294967295_u64, "default": 0 },
            "jump_buffer_steps": { "type": "integer", "minimum": 0, "maximum": 4294967295_u64, "default": 0 },
            "jump_release_scale": { "type": "number", "minimum": 0, "maximum": 1, "default": 1 },
            "ground_normal_min_y": { "type": "number", "minimum": 0, "maximum": 1, "default": 0.7 },
            "squeeze_height_scale": { "type": "number", "minimum": 0.2, "maximum": 1, "default": 0.5 },
            "squeeze_width_scale": { "type": "number", "minimum": 1, "maximum": 2, "default": 1.3 },
            "wall_normal_min_x": { "type": "number", "minimum": 0, "maximum": 1, "default": 0.7 },
            "wall_slide_speed": { "type": "number", "minimum": 0, "default": 1 },
            "wall_jump_speed_x": { "type": "number", "minimum": 0, "default": 4 },
            "heavy_mass_scale": { "type": "number", "minimum": 1, "maximum": 20, "default": 4 },
            "melt_height_scale": { "type": "number", "minimum": 0.15, "maximum": 1, "default": 0.25 },
            "melt_width_scale": { "type": "number", "minimum": 0.5, "maximum": 2, "default": 1 },
            "melt_speed_scale": { "type": "number", "minimum": 0.1, "maximum": 1, "default": 0.65 },
            "melt_mass_scale": { "type": "number", "minimum": 0.01, "maximum": 1, "default": 0.1 }
        }
    })
}

fn control_properties_schema() -> Value {
    json!({
        "move_x": { "type": "number", "minimum": -1, "maximum": 1, "description": "Held horizontal input." },
        "jump": { "type": "boolean", "description": "Held jump; fires on press edge, with controller coyote time and buffering if configured. Also wall-jumps while clinging with stick." },
        "squeeze": { "type": "boolean", "default": false, "description": "Held squeeze; shrinks the player only while the squeeze ability is granted, and expands back only when there is room." },
        "heavy": { "type": "boolean", "default": false, "description": "Held heavy; multiplies the player's mass only while the heavy ability is granted." },
        "melt": { "type": "boolean", "default": false, "description": "Held melt; liquefies the player (plus the jelly soft skin if present) to pass permeable grates and ultra-low gaps while the melt ability is granted." }
    })
}

/// MCP tool definitions advertised by `tools/list`.
pub fn tool_definitions() -> Value {
    let box_schema = json!({
        "type": "object", "properties": box_properties_schema(), "additionalProperties": false
    });
    json!([
        {
            "name": "sim_create",
            "description": "Replace the simulation with a new scenario. Omitted fields use defaults; omitting boxes creates one default box. Reset reconstructs this scenario.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "seed": { "type": "integer", "minimum": 0, "description": "Opaque scenario identifier; no randomness is applied." },
                    "gravity": vec3_schema("World gravity in m/s²; default [0, -9.81, 0]."),
                    "floor_half_extents": vec3_schema("Static floor half extents; its top stays at Y=0. Default [20, 0.5, 20]."),
                    "floor_friction": { "type": "number", "minimum": 0 },
                    "floor_restitution": { "type": "number", "minimum": 0, "maximum": 1 },
                    "solver_iterations": { "type": "integer", "minimum": 1, "maximum": 128, "description": "Default 8." },
                    "static_contact_frequency_hz": { "type": ["number", "null"], "exclusiveMinimum": 0, "description": "Optional natural frequency for fixed-body contacts; omission preserves the physics default." },
                    "boxes": { "type": "array", "items": box_schema, "maxItems": MAX_BOXES },
                    "platforms": { "type": "array", "items": platform_schema(), "maxItems": MAX_PLATFORMS },
                    "controller": controller_schema()
                },
                "additionalProperties": false
            }
        },
        {
            "name": "sim_load_scene",
            "description": "Replace the simulation with a flex-scene v1 document (boxes, axis locks, revolute and spherical joints). Provide exactly one of scene (the document, schema flex://schemas/scene) or example (a built-in id from flex://scenes/examples/<id>). Body i of the document becomes box index i. Validation errors return code invalid_scene with data.errors [{code, path (JSON Pointer), message}]; the previous simulation is kept. sim_reset rebuilds the loaded scene; sim_create discards it. Live preserves pause and refreshes inspector IDs, with at most 64 bodies and 64 platforms.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "scene": { "type": "object", "description": "flex-scene v1 document, at most 1 MiB serialized, 1000 bodies and 1000 joints." },
                    "example": {
                        "type": "string",
                        "enum": flex_scene::EXAMPLES.iter().map(|e| e.id).collect::<Vec<_>>(),
                        "description": "Built-in example id."
                    }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "sim_reset",
            "description": "Rebuild the current scenario, discarding runtime-added boxes, live parameter changes and any fault. Plugins (native or WASM), when enabled, retain their state and tick counter.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        },
        {
            "name": "sim_step",
            "description": "Advance exactly N fixed steps and return validation metrics over the run: maximum floor penetration, maximum |Z| (out-of-plane drift), maximum speed, and final diagnostics. When plugins are enabled, plugin_events reports up to 128 hook failures or rejected commands and plugin_events_omitted counts the rest.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "steps": { "type": "integer", "minimum": 1, "maximum": MAX_STEPS_PER_CALL, "description": "Default 1." }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "sim_control",
            "description": "Set held player input before subsequent fixed steps, without advancing physics. Requires a controller; available headless and live. Reset clears input and jumps.",
            "inputSchema": {
                "type": "object", "properties": control_properties_schema(),
                "required": ["move_x", "jump"], "additionalProperties": false
            }
        },
        {
            "name": "sim_set_abilities",
            "description": "Replace the set of abilities granted to the player (omitted abilities are revoked), without advancing physics. squeeze: holding the squeeze input shrinks the collider; stick: pushing into a wall while airborne clings and jump pushes off; heavy: holding the heavy input multiplies mass; melt: holding the melt input liquefies the player to pass permeable grates and ultra-low gaps. Requires a controller; available headless and live. Reset keeps the granted set.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "squeeze": { "type": "boolean", "default": false },
                    "stick": { "type": "boolean", "default": false },
                    "heavy": { "type": "boolean", "default": false },
                    "melt": { "type": "boolean", "default": false }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "sim_state",
            "description": "Return diagnostics, floor, static platforms, controller spec/input/grounded/jumps and, optionally, every box's pose, velocities, sleep state and AABB bottom.",
            "inputSchema": {
                "type": "object",
                "properties": { "include_boxes": { "type": "boolean", "description": "Default true." } },
                "additionalProperties": false
            }
        },
        {
            "name": "sim_add_box",
            "description": "Add a dynamic box restricted to the XY plane. Runtime boxes are discarded by sim_reset.",
            "inputSchema": box_schema
        },
        {
            "name": "sim_configure",
            "description": "Change live gravity, fixed timestep or solver iterations. sim_reset restores the scenario values.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "gravity": vec3_schema("World gravity in m/s²."),
                    "timestep_seconds": { "type": "number", "minimum": 0.0001, "maximum": 1 },
                    "solver_iterations": { "type": "integer", "minimum": 1, "maximum": 128 }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "sim_set_box_properties",
            "description": "Change a box's live material, damping or CCD. Omitted fields keep their current values.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "integer", "minimum": 0, "description": "Box index from sim_state." },
                    "friction": { "type": "number", "minimum": 0 },
                    "restitution": { "type": "number", "minimum": 0, "maximum": 1 },
                    "linear_damping": { "type": "number", "minimum": 0 },
                    "angular_damping": { "type": "number", "minimum": 0 },
                    "ccd": { "type": "boolean" }
                },
                "required": ["id"],
                "additionalProperties": false
            }
        },
        {
            "name": "sim_contacts",
            "description": "Return Rapier manifold contacts from the last step, in world space. Collider handles match sim_state.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "limit": { "type": "integer", "minimum": 0, "maximum": MAX_CONTACTS, "description": "Default 256." }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "sim_record",
            "description": "Start or stop a deterministic command recording (max 10,000 commands and 8 MiB). Starting resets to the current baseline; the returned recording includes that baseline (initial_scenario, or initial_scene after sim_load_scene) and the engine version. Unavailable with plugins.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["start", "stop"] }
                },
                "required": ["action"],
                "additionalProperties": false
            }
        },
        {
            "name": "sim_replay",
            "description": "Replay a sim_record result atomically and return the final state plus its FNV-1a 64-bit hash. Replay requires the same engine version and is unavailable with plugins.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "recording": { "type": "object" }
                },
                "required": ["recording"],
                "additionalProperties": false
            }
        },
        evaluate::tool_definition()
    ])
}

fn pose_json(p: &Pose) -> Value {
    json!({ "translation": p.translation, "rotation": p.rotation })
}

fn diagnostics_json(d: &Diagnostics) -> Value {
    json!({
        "steps": d.steps,
        "simulated_seconds": d.simulated_seconds,
        "timestep_seconds": d.timestep_seconds,
        "solver_iterations": d.solver_iterations,
        "bodies": d.bodies,
        "colliders": d.colliders,
        "active_contacts": d.active_contacts,
        "islands": d.islands,
        "fault": fault_json(&d.fault),
    })
}

fn box_json(index: usize, s: &BoxState) -> Value {
    json!({
        "id": index,
        "pose": pose_json(&s.pose),
        "linear_velocity": s.linear_velocity,
        "angular_velocity": s.angular_velocity,
        "linear_acceleration": s.linear_acceleration,
        "sleeping": s.sleeping,
        "half_extents": s.half_extents,
        "bottom_y": s.bottom_y,
        "collider": s.collider_handle,
    })
}

fn norm(v: [f32; 3]) -> f32 {
    v.iter().map(|x| x * x).sum::<f32>().sqrt()
}

/// One MCP server session owning a single simulation.
pub struct Server {
    sim: Simulation,
    plugins: Option<PluginHost>,
    recording: Option<Recording>,
    /// Source document when the current baseline came from `sim_load_scene`.
    scene: Option<Value>,
    client_initialized: bool,
    pending_tool_list_changed: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Recording {
    schema_version: u32,
    engine_version: String,
    /// `sim_create` arguments; absent when the baseline is `initial_scene`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    initial_scenario: Option<Value>,
    /// flex-scene v1 document; replaces `initial_scenario` after `sim_load_scene`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    initial_scene: Option<Value>,
    commands: Vec<RecordedCommand>,
    #[serde(skip)]
    encoded_bytes: usize,
    #[serde(skip)]
    invalidated: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RecordedCommand {
    name: String,
    arguments: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RecordInput {
    action: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReplayInput {
    recording: Recording,
}

const RECORDABLE_TOOLS: [&str; 9] = [
    "sim_create",
    "sim_load_scene",
    "sim_reset",
    "sim_step",
    "sim_add_box",
    "sim_configure",
    "sim_set_box_properties",
    "sim_control",
    "sim_set_abilities",
];

impl Default for Server {
    fn default() -> Self {
        Self::new()
    }
}

impl Server {
    pub fn new() -> Self {
        Self {
            sim: Simulation::new(Scenario::default()).expect("default scenario is valid"),
            plugins: None,
            recording: None,
            scene: None,
            client_initialized: false,
            pending_tool_list_changed: false,
        }
    }

    /// Starts a plugin set for this headless session: trusted, statically
    /// linked plugins and sandboxed WASM modules (see [wasm]).
    pub fn with_plugins(plugins: Vec<Box<dyn Plugin>>) -> Result<Self, ToolError> {
        let mut server = Self::new();
        let mut host = PluginHost::new();
        for plugin in plugins {
            host.register(plugin).map_err(plugin_host_error)?;
        }
        let faults = host.start(&server.sim).map_err(plugin_host_error)?;
        if let Some((_, fault)) = faults.first() {
            return Err(ToolError::new(
                fault.code(),
                format!("plugin initialization: {faults:?}"),
            ));
        }
        server.plugins = Some(host);
        Ok(server)
    }

    /// Stops plugins in reverse order and reports shutdown failures.
    pub fn shutdown_plugins(&mut self) -> Result<(), ToolError> {
        if let Some(mut host) = self.plugins.take() {
            if self.client_initialized && host.tools().next().is_some() {
                self.pending_tool_list_changed = true;
            }
            let faults = host.shutdown().map_err(plugin_host_error)?;
            if let Some((_, fault)) = faults.first() {
                return Err(ToolError::new(
                    fault.code(),
                    format!("plugin shutdown: {faults:?}"),
                ));
            }
        }
        Ok(())
    }

    /// Handles one stdio line; returns the serialized response, if any.
    pub fn handle_line(&mut self, line: &str) -> Option<String> {
        if line.trim().is_empty() {
            return None;
        }
        let response = match serde_json::from_str::<Value>(line) {
            Ok(message) => self.handle(message)?,
            Err(e) => rpc_error(Value::Null, JSONRPC_PARSE_ERROR, &e.to_string()),
        };
        Some(response.to_string())
    }

    /// Handles one parsed JSON-RPC message. Notifications and responses yield `None`.
    pub fn handle(&mut self, message: Value) -> Option<Value> {
        if !self.client_initialized
            && message["jsonrpc"] == "2.0"
            && message["method"] == "notifications/initialized"
            && message.get("id").is_none()
        {
            self.client_initialized = true;
            self.pending_tool_list_changed = false;
        }
        let plugin_tools = if message["method"] == "tools/list" {
            self.plugins
                .as_ref()
                .into_iter()
                .flat_map(PluginHost::tools)
                .map(|(plugin, tool)| {
                    json!({
                        "name": qualified_tool_name(plugin, &tool.name),
                        "description": tool.description,
                        "inputSchema": tool.input_schema
                    })
                })
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        let is_plugin_tool = message["method"] == "tools/call"
            && message["params"]["name"].as_str().is_some_and(|name| {
                self.plugins
                    .as_ref()
                    .is_some_and(|host| host.has_tool(name))
            });
        let list_changed = self.plugins.is_some();
        handle_request_with_plugin_tools(
            message,
            false,
            |name, args| self.call_tool(name, args),
            |_| {
                Err(ToolError::new(
                    "live_unavailable",
                    "host does not supply live measurements",
                ))
            },
            &plugin_tools,
            list_changed,
            is_plugin_tool,
        )
    }

    /// Returns a coalesced server notification after a catalog change.
    /// Embedders should drain it after handling each message or direct call.
    pub fn take_notification(&mut self) -> Option<Value> {
        std::mem::take(&mut self.pending_tool_list_changed)
            .then(|| json!({ "jsonrpc": "2.0", "method": "notifications/tools/list_changed" }))
    }

    /// Executes a tool directly; useful for tests and in-process hosts.
    pub fn call_tool(&mut self, name: &str, arguments: Value) -> Result<Value, ToolError> {
        let before = self.plugins.as_ref().map(PluginHost::tools_revision);
        let result = self.call_tool_inner(name, arguments);
        if self.client_initialized
            && before != self.plugins.as_ref().map(PluginHost::tools_revision)
        {
            self.pending_tool_list_changed = true;
        }
        result
    }

    fn call_tool_inner(&mut self, name: &str, arguments: Value) -> Result<Value, ToolError> {
        if self
            .plugins
            .as_ref()
            .is_some_and(|host| host.has_tool(name))
        {
            return self
                .plugins
                .as_mut()
                .expect("plugin host exists")
                .call_mcp_tool(&mut self.sim, name, arguments, MAX_BOXES)
                .map_err(plugin_tool_error);
        }
        if self.plugins.is_some() && (name == "sim_record" || name == "sim_replay") {
            return Err(ToolError::new(
                "plugins_incompatible",
                "recording and replay are unavailable with plugins",
            ));
        }
        if name == "sim_record" {
            return self.record(parse(arguments)?);
        }
        if name == "sim_replay" {
            return self.replay(parse(arguments)?);
        }
        // Isolated simulations only: never touches self.sim or the recording.
        if name == evaluate::EVALUATE_TOOL {
            return evaluate::evaluate(parse(arguments)?);
        }
        let recordable = RECORDABLE_TOOLS.contains(&name);
        // Scenes are resolved first so recordings store the exact document, never an example id.
        let mut loaded = None;
        let arguments = if name == "sim_load_scene" {
            match parse::<LoadSceneInput>(arguments).and_then(|input| input.resolve()) {
                Ok((scene, document)) => {
                    let arguments = json!({ "scene": document });
                    loaded = Some((scene, document));
                    arguments
                }
                Err(error) => {
                    self.invalidate_recording(name, &error);
                    return Err(error);
                }
            }
        } else {
            arguments
        };
        if recordable && let Some(recording) = &self.recording {
            if recording.commands.len() >= MAX_RECORDED_COMMANDS {
                return Err(ToolError::new(
                    "limit_exceeded",
                    format!("recording is limited to {MAX_RECORDED_COMMANDS} commands"),
                ));
            }
            let command_bytes = serde_json::to_vec(&arguments)
                .map_err(|error| ToolError::new("invalid_arguments", error.to_string()))?
                .len()
                .saturating_add(name.len())
                .saturating_add(RECORDED_COMMAND_ENVELOPE_BYTES);
            if recording.encoded_bytes.saturating_add(command_bytes) > MAX_RECORDING_BYTES {
                return Err(ToolError::new(
                    "limit_exceeded",
                    format!("recording is limited to {MAX_RECORDING_BYTES} bytes"),
                ));
            }
        }
        let record_arguments = arguments.clone();
        let result = match loaded {
            Some((scene, document)) => self.load_scene(&scene, document),
            None if name == "sim_step" && self.plugins.is_some() => {
                parse(arguments).and_then(|input| {
                    SimulationTools { sim: &mut self.sim }.step_script_with_plugins(
                        input,
                        &[],
                        self.plugins.as_mut(),
                    )
                })
            }
            None => SimulationTools { sim: &mut self.sim }.call(name, arguments),
        };
        if name == "sim_create" && result.is_ok() {
            self.scene = None;
        }
        if recordable && let Some(recording) = &mut self.recording {
            match &result {
                Ok(_) => {
                    let command_bytes = serde_json::to_vec(&record_arguments)
                        .map_or(0, |bytes| bytes.len())
                        .saturating_add(name.len())
                        .saturating_add(RECORDED_COMMAND_ENVELOPE_BYTES);
                    recording.encoded_bytes = recording.encoded_bytes.saturating_add(command_bytes);
                    recording.commands.push(RecordedCommand {
                        name: name.to_owned(),
                        arguments: record_arguments,
                    });
                }
                Err(error) => {
                    recording.invalidated = Some(format!(
                        "A mutating command failed ({name}: {}); start a new recording.",
                        error.code
                    ));
                }
            }
        }
        result
    }

    fn invalidate_recording(&mut self, name: &str, error: &ToolError) {
        if let Some(recording) = &mut self.recording {
            recording.invalidated = Some(format!(
                "A mutating command failed ({name}: {}); start a new recording.",
                error.code
            ));
        }
    }

    /// Builds before replacing, so a rejected scene keeps the previous simulation.
    fn load_scene(
        &mut self,
        scene: &flex_scene::Scene,
        document: Value,
    ) -> Result<Value, ToolError> {
        self.sim = scene.build().map_err(|e| scene_errors(vec![e]))?;
        self.scene = Some(document);
        Ok(loaded_scene_state(&mut self.sim, scene))
    }

    fn record(&mut self, input: RecordInput) -> Result<Value, ToolError> {
        match input.action.as_str() {
            "start" => {
                if self.recording.is_some() {
                    return Err(ToolError::new(
                        "recording_active",
                        "stop the active recording before starting another",
                    ));
                }
                let (initial_scenario, initial_scene) = match &self.scene {
                    Some(document) => (None, Some(document.clone())),
                    None => (Some(scenario_json(self.sim.scenario())), None),
                };
                let baseline = initial_scenario.as_ref().or(initial_scene.as_ref());
                // Abilities survive reset but are not part of the baseline, so a
                // granted set is recorded as the first command.
                let commands: Vec<RecordedCommand> = self
                    .sim
                    .abilities()
                    .filter(|a| *a != Abilities::default())
                    .map(|a| RecordedCommand {
                        name: "sim_set_abilities".to_owned(),
                        arguments: json!({
                            "squeeze": a.squeeze,
                            "stick": a.stick,
                            "heavy": a.heavy,
                            "melt": a.melt,
                        }),
                    })
                    .into_iter()
                    .collect();
                let encoded_bytes = serde_json::to_vec(&baseline)
                    .map_err(|error| ToolError::new("internal_error", error.to_string()))?
                    .len()
                    .saturating_add(RECORDING_ENVELOPE_BYTES)
                    .saturating_add(
                        commands
                            .iter()
                            .map(|c| {
                                c.arguments.to_string().len()
                                    + c.name.len()
                                    + RECORDED_COMMAND_ENVELOPE_BYTES
                            })
                            .sum(),
                    );
                if encoded_bytes > MAX_RECORDING_BYTES {
                    return Err(ToolError::new(
                        "limit_exceeded",
                        format!("recording is limited to {MAX_RECORDING_BYTES} bytes"),
                    ));
                }
                self.sim.reset();
                self.recording = Some(Recording {
                    schema_version: 1,
                    engine_version: flex_physics::ENGINE_VERSION.to_owned(),
                    initial_scenario,
                    initial_scene,
                    commands,
                    encoded_bytes,
                    invalidated: None,
                });
                Ok(json!({
                    "recording": true,
                    "engine_version": flex_physics::ENGINE_VERSION,
                    "state": self.state(true),
                }))
            }
            "stop" => {
                let recording = self.recording.take().ok_or_else(|| {
                    ToolError::new("recording_inactive", "no active recording to stop")
                })?;
                if let Some(reason) = recording.invalidated.as_ref() {
                    return Err(ToolError::new("recording_invalidated", reason.clone()));
                }
                serde_json::to_value(recording)
                    .map_err(|error| ToolError::new("internal_error", error.to_string()))
            }
            _ => Err(ToolError::new(
                "invalid_arguments",
                "action must be 'start' or 'stop'",
            )),
        }
    }

    fn replay(&mut self, input: ReplayInput) -> Result<Value, ToolError> {
        let recording = input.recording;
        if recording.schema_version != 1 {
            return Err(ToolError::new(
                "unsupported_recording",
                "recording schema_version must be 1",
            ));
        }
        if recording.engine_version != flex_physics::ENGINE_VERSION {
            return Err(ToolError::new(
                "engine_version_mismatch",
                format!(
                    "recording requires engine {}; current engine is {}",
                    recording.engine_version,
                    flex_physics::ENGINE_VERSION
                ),
            ));
        }
        if recording.commands.len() > MAX_RECORDED_COMMANDS {
            return Err(ToolError::new(
                "limit_exceeded",
                format!("recording is limited to {MAX_RECORDED_COMMANDS} commands"),
            ));
        }
        let recording_bytes = serde_json::to_vec(&recording)
            .map_err(|error| ToolError::new("invalid_recording", error.to_string()))?
            .len();
        if recording_bytes > MAX_RECORDING_BYTES {
            return Err(ToolError::new(
                "limit_exceeded",
                format!("recording is limited to {MAX_RECORDING_BYTES} bytes"),
            ));
        }
        if self.recording.is_some() {
            return Err(ToolError::new(
                "recording_active",
                "stop the active recording before replay",
            ));
        }
        let mut replay = Server::new();
        match (&recording.initial_scenario, &recording.initial_scene) {
            (Some(scenario), None) => replay.call_tool("sim_create", scenario.clone())?,
            (None, Some(scene)) => {
                replay.call_tool("sim_load_scene", json!({ "scene": scene.clone() }))?
            }
            _ => {
                return Err(ToolError::new(
                    "invalid_recording",
                    "recording needs exactly one of initial_scenario or initial_scene",
                ));
            }
        };
        for (index, command) in recording.commands.iter().enumerate() {
            if !RECORDABLE_TOOLS.contains(&command.name.as_str()) {
                return Err(ToolError {
                    code: "invalid_recording",
                    message: format!("command {index} is not replayable"),
                    data: None,
                });
            }
            if let Err(mut error) = replay.call_tool(&command.name, command.arguments.clone()) {
                error.data = Some(json!({ "command_index": index }));
                return Err(error);
            }
        }
        let final_state = replay.state(true);
        let final_state_hash = state_hash(&final_state);
        self.sim = replay.sim;
        self.scene = replay.scene;
        self.recording = None;
        Ok(json!({
            "commands_replayed": recording.commands.len(),
            "engine_version": flex_physics::ENGINE_VERSION,
            "final_state_hash": final_state_hash,
            "hash_algorithm": "fnv1a64",
            "final_state": final_state,
        }))
    }

    fn state(&mut self, include_boxes: bool) -> Value {
        SimulationTools { sim: &mut self.sim }.state(include_boxes)
    }
}

fn plugin_host_error(error: HostError) -> ToolError {
    match error {
        HostError::Physics(error) => physics_error(&error),
        other => ToolError::new(other.code(), format!("{other:?}")),
    }
}

/// Bounded plugin failures and rejected commands for one host operation.
#[derive(Default)]
pub struct PluginEvents {
    events: Vec<Value>,
    omitted: u64,
}

impl PluginEvents {
    fn push(&mut self, event: Value) -> Result<(), ToolError> {
        if self.events.len() < MAX_PLUGIN_EVENTS {
            self.events.push(event);
        } else {
            self.omitted = self.omitted.checked_add(1).ok_or_else(|| {
                ToolError::new("plugin_event_overflow", "plugin event count overflowed")
            })?;
        }
        Ok(())
    }

    /// Runs one plugin boundary without advancing physics.
    pub fn pre_step(
        &mut self,
        host: &mut PluginHost,
        sim: &mut Simulation,
        max_boxes: usize,
    ) -> Result<(), ToolError> {
        if let Some(error) = sim.diagnostics().fault {
            return Err(physics_error(&error));
        }
        let (report, limited) = host
            .pre_step_with_box_limit(sim, max_boxes)
            .map_err(plugin_host_error)?;
        for (id, fault) in report.faults {
            self.push(json!({"tick": report.tick, "plugin": id.index(), "name": host.plugin(id).map(|info| info.name), "code": fault.code(), "detail": format!("{fault:?}")}))?;
        }
        for outcome in report.outcomes {
            if let Err(error) = outcome.result {
                self.push(json!({"tick": report.tick, "plugin": outcome.plugin.index(), "name": host.plugin(outcome.plugin).map(|info| info.name), "command": outcome.command.code(), "code": physics_error(&error).code, "detail": format!("{error:?}")}))?;
            }
        }
        for id in limited {
            self.push(json!({"tick": report.tick, "plugin": id.index(), "name": host.plugin(id).map(|info| info.name), "command": "add_box", "code": "limit_exceeded"}))?;
        }
        Ok(())
    }

    pub fn events(&self) -> &[Value] {
        &self.events
    }

    pub fn omitted(&self) -> u64 {
        self.omitted
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty() && self.omitted == 0
    }

    /// Merges the plugin fields of a step report, preserving the global bound.
    /// Returns false when the report has no plugin fields.
    pub fn merge_report(&mut self, report: &Value) -> Result<bool, ToolError> {
        let (events, omitted) = match (
            report.get("plugin_events"),
            report.get("plugin_events_omitted"),
        ) {
            (None, None) => return Ok(false),
            (Some(Value::Array(events)), Some(omitted)) => {
                let omitted = omitted.as_u64().ok_or_else(|| {
                    ToolError::new("invalid_plugin_report", "invalid omitted event count")
                })?;
                (events, omitted)
            }
            _ => {
                return Err(ToolError::new(
                    "invalid_plugin_report",
                    "invalid plugin event fields",
                ));
            }
        };
        let kept = events.len().min(MAX_PLUGIN_EVENTS - self.events.len());
        let dropped = (events.len() - kept) as u64;
        let total_omitted = self
            .omitted
            .checked_add(omitted)
            .and_then(|count| count.checked_add(dropped))
            .ok_or_else(|| {
                ToolError::new("plugin_event_overflow", "plugin event count overflowed")
            })?;
        self.events.extend(events.iter().take(kept).cloned());
        self.omitted = total_omitted;
        Ok(true)
    }

    /// Adds plugin fields to a step result or its partial error report.
    pub fn attach(&self, result: &mut Result<Value, ToolError>) {
        let report = match result {
            Ok(report) => Some(report),
            Err(error) => {
                if error.data.is_none() && !self.is_empty() {
                    error.data = Some(json!({}));
                }
                error.data.as_mut()
            }
        };
        if let Some(report) = report {
            report["plugin_events"] = json!(self.events);
            report["plugin_events_omitted"] = json!(self.omitted);
        }
    }
}

fn bounded_plugin_text(text: &str) -> &str {
    let mut end = text.len().min(1_024);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

fn plugin_error_message(error: &PluginError) -> String {
    match error {
        PluginError::InvalidArguments(message)
        | PluginError::InvalidToolDefinition(message)
        | PluginError::ToolLimitExceeded(message)
        | PluginError::Failed(message) => bounded_plugin_text(message).to_owned(),
        other => format!("{other:?}"),
    }
}

fn plugin_fault_message(fault: &Fault) -> String {
    match fault {
        Fault::Panicked { hook, message } => {
            format!("plugin {hook:?} panicked: {}", bounded_plugin_text(message))
        }
        Fault::Failed { hook, error } => {
            format!("plugin {hook:?} failed: {}", plugin_error_message(error))
        }
    }
}

fn plugin_tool_error(error: PluginToolCallError) -> ToolError {
    match error {
        PluginToolCallError::CommandRejected {
            command,
            applied,
            error,
        } => {
            let mut result = physics_error(&error);
            result.data = Some(json!({ "command": command, "applied_commands": applied }));
            result
        }
        PluginToolCallError::BoxLimit { applied } => {
            let mut result = ToolError::new(
                "limit_exceeded",
                format!("plugin commands may not exceed {MAX_BOXES} boxes"),
            );
            result.data = Some(json!({ "command": "add_box", "applied_commands": applied }));
            result
        }
        PluginToolCallError::Plugin(error) => {
            ToolError::new(error.code(), plugin_error_message(&error))
        }
        PluginToolCallError::Fault(fault) => {
            ToolError::new(fault.code(), plugin_fault_message(&fault))
        }
        PluginToolCallError::InvalidArguments(message) => {
            ToolError::new("invalid_arguments", message)
        }
        PluginToolCallError::LimitExceeded(what) => ToolError::new(
            "limit_exceeded",
            format!("{what} exceeds {MAX_PLUGIN_TOOL_IO_BYTES} bytes"),
        ),
        PluginToolCallError::InvalidOutput => ToolError::new(
            "invalid_tool_output",
            "plugin tool output must be an object",
        ),
        other => ToolError::new(other.code(), format!("{other:?}")),
    }
}

struct SimulationTools<'a> {
    sim: &'a mut Simulation,
}

impl SimulationTools<'_> {
    fn call(&mut self, name: &str, arguments: Value) -> Result<Value, ToolError> {
        match name {
            "sim_create" => self.create(parse(arguments)?),
            "sim_reset" => {
                parse::<Empty>(arguments)?;
                self.sim.reset();
                Ok(self.state(false))
            }
            "sim_step" => self.step(parse(arguments)?),
            "sim_control" => self.control(parse(arguments)?),
            "sim_set_abilities" => self.set_abilities(parse(arguments)?),
            "sim_state" => {
                let input: StateInput = parse(arguments)?;
                Ok(self.state(input.include_boxes))
            }
            "sim_add_box" => self.add_box(parse(arguments)?),
            "sim_configure" => self.configure(parse(arguments)?),
            "sim_set_box_properties" => self.set_box_properties(parse(arguments)?),
            "sim_contacts" => self.contacts(parse(arguments)?),
            _ => Err(ToolError::new(
                "unknown_tool",
                format!("unknown tool: {name}"),
            )),
        }
    }

    fn box_id(&self, index: usize) -> Result<BoxId, ToolError> {
        self.sim
            .box_ids()
            .nth(index)
            .ok_or_else(|| physics_error(&PhysicsError::UnknownBox))
    }

    fn state(&self, include_boxes: bool) -> Value {
        let floor = self.sim.floor_state();
        let mut state = json!({
            "seed": self.sim.scenario().seed,
            "gravity": self.sim.gravity(),
            "box_count": self.sim.box_ids().count(),
            "diagnostics": diagnostics_json(&self.sim.diagnostics()),
            "platforms": self.sim.platform_states().iter().enumerate().map(|(id, p)| json!({
                "id": id, "pose": pose_json(&p.pose),
                "half_extents": p.half_extents, "collider": p.collider_handle,
                "permeable": p.permeable,
            })).collect::<Vec<_>>(),
            "controller": self.sim.controller_state().map(|c| json!({
                "spec": controller_json(&c.spec),
                "input": {
                    "move_x": c.input.move_x, "jump": c.input.jump,
                    "squeeze": c.input.squeeze, "heavy": c.input.heavy,
                    "melt": c.input.melt,
                },
                "grounded": c.grounded, "jumps": c.jumps,
                "abilities": {
                    "squeeze": c.abilities.squeeze, "stick": c.abilities.stick,
                    "heavy": c.abilities.heavy, "melt": c.abilities.melt,
                },
                "squeezed": c.squeezed, "clinging": c.clinging, "heavy": c.heavy,
                "liquid": c.liquid,
            })),
            "soft_body": self.sim.soft_body_state().map(|s| json!({
                "liquid": s.liquid,
                "particle_radius": s.spec.particle_radius,
                "particles": s.particles.iter().map(|p| json!({
                    "position": p.position, "home": p.home, "touching": p.touching,
                })).collect::<Vec<_>>(),
            })),
            "floor": {
                "pose": pose_json(&floor.pose),
                "half_extents": floor.properties.half_extents,
                "friction": floor.properties.friction,
                "restitution": floor.properties.restitution,
                "collider": floor.collider_handle,
            },
        });
        if include_boxes {
            let boxes: Vec<Value> = self
                .sim
                .box_ids()
                .enumerate()
                .filter_map(|(i, id)| self.sim.box_state(id).ok().map(|s| box_json(i, &s)))
                .collect();
            state["boxes"] = Value::Array(boxes);
        }
        state
    }

    fn create(&mut self, input: ScenarioInput) -> Result<Value, ToolError> {
        if input.boxes.len() > MAX_BOXES {
            return Err(ToolError::new(
                "limit_exceeded",
                format!("at most {MAX_BOXES} boxes"),
            ));
        }
        if input.platforms.len() > MAX_PLATFORMS {
            return Err(ToolError::new(
                "limit_exceeded",
                format!("at most {MAX_PLATFORMS} platforms"),
            ));
        }
        *self.sim = Simulation::new(Scenario::from(input)).map_err(|e| physics_error(&e))?;
        Ok(self.state(true))
    }

    fn step(&mut self, input: StepInput) -> Result<Value, ToolError> {
        self.step_script(input, &[])
    }

    fn control(&mut self, input: ControlToolInput) -> Result<Value, ToolError> {
        self.apply_control(input)?;
        Ok(self.state(false))
    }

    fn apply_control(&mut self, input: ControlToolInput) -> Result<(), ToolError> {
        input.validate()?;
        if self.sim.controller_state().is_none() {
            return Err(ToolError::new(
                "no_controller",
                "scenario has no controller",
            ));
        }
        self.sim
            .set_control_input(ControlInput {
                move_x: input.move_x,
                jump: input.jump,
                squeeze: input.squeeze,
                heavy: input.heavy,
                melt: input.melt,
            })
            .map_err(|e| physics_error(&e))
    }

    fn set_abilities(&mut self, input: AbilitiesInput) -> Result<Value, ToolError> {
        if self.sim.controller_state().is_none() {
            return Err(ToolError::new(
                "no_controller",
                "scenario has no controller",
            ));
        }
        self.sim
            .set_abilities(Abilities {
                squeeze: input.squeeze,
                stick: input.stick,
                heavy: input.heavy,
                melt: input.melt,
            })
            .map_err(|e| physics_error(&e))?;
        Ok(self.state(false))
    }

    fn step_script(
        &mut self,
        input: StepInput,
        script: &[evaluate::ScriptInput],
    ) -> Result<Value, ToolError> {
        self.step_script_with_hook(input, script, None, None)
    }

    fn step_script_with_plugins(
        &mut self,
        input: StepInput,
        script: &[evaluate::ScriptInput],
        plugins: Option<&mut PluginHost>,
    ) -> Result<Value, ToolError> {
        let Some(host) = plugins else {
            return self.step_script(input, script);
        };
        let mut events = PluginEvents::default();
        let mut result = {
            let mut hook = |sim: &mut Simulation| events.pre_step(host, sim, MAX_BOXES);
            self.step_script_with_hook(input, script, Some(&mut hook), None)
        };
        events.attach(&mut result);
        result
    }

    fn step_script_with_hook(
        &mut self,
        input: StepInput,
        script: &[evaluate::ScriptInput],
        mut before_step: Option<&mut BeforeStepHook<'_>>,
        mut after_step: Option<&mut AfterStepHook<'_>>,
    ) -> Result<Value, ToolError> {
        if !(1..=MAX_STEPS_PER_CALL).contains(&input.steps) {
            return Err(ToolError::new(
                "invalid_arguments",
                format!("steps must be between 1 and {MAX_STEPS_PER_CALL}"),
            ));
        }
        let floor_top = {
            let floor = self.sim.floor_state();
            floor.pose.translation[1] + floor.properties.half_extents[1]
        };
        let mut max_penetration = 0.0f32;
        let mut max_abs_z = 0.0f32;
        let mut max_speed = 0.0f32;
        let mut completed = 0u32;
        let mut failure = None;
        let mut changes = script.iter().peekable();
        for step_index in 0..input.steps {
            if let Some(change) = changes.peek()
                && change.step == step_index
            {
                self.apply_control(change.control())?;
                changes.next();
            }
            if let Some(hook) = before_step.as_deref_mut() {
                if let Some(error) = self.sim.diagnostics().fault {
                    failure = Some(physics_error(&error));
                    break;
                }
                if let Err(error) = hook(self.sim) {
                    failure = Some(error);
                    break;
                }
            }
            // Paused live steps must synchronize interpolation like inspector steps.
            let step = if self.sim.is_paused() {
                self.sim.single_step()
            } else {
                self.sim.advance_steps(1)
            };
            if let Err(e) = step {
                failure = Some(physics_error(&e));
                break;
            }
            completed += 1;
            if let Some(observer) = after_step.as_deref_mut() {
                observer(self.sim);
            }
            for id in self.sim.box_ids() {
                if let Ok(s) = self.sim.box_state(id) {
                    max_penetration = max_penetration.max(floor_top - s.bottom_y);
                    max_abs_z = max_abs_z.max(s.pose.translation[2].abs());
                    max_speed = max_speed.max(norm(s.linear_velocity));
                }
            }
        }
        let state = self.state(false);
        let report = json!({
            "steps_requested": input.steps,
            "steps_completed": completed,
            "max_penetration_m": max_penetration,
            "max_abs_z_m": max_abs_z,
            "max_speed_mps": max_speed,
            "diagnostics": diagnostics_json(&self.sim.diagnostics()),
            "platforms": state["platforms"],
            "controller": state["controller"],
        });
        match failure {
            None => Ok(report),
            Some(mut error) => {
                error.data = Some(report);
                Err(error)
            }
        }
    }

    fn add_box(&mut self, input: BoxInput) -> Result<Value, ToolError> {
        if self.sim.box_ids().count() >= MAX_BOXES {
            return Err(ToolError::new(
                "limit_exceeded",
                format!("at most {MAX_BOXES} boxes"),
            ));
        }
        self.sim
            .add_box(input.into())
            .map_err(|e| physics_error(&e))?;
        let index = self.sim.box_ids().count() - 1;
        let state = self
            .sim
            .box_state(self.box_id(index)?)
            .map_err(|e| physics_error(&e))?;
        Ok(box_json(index, &state))
    }

    fn configure(&mut self, input: ConfigureInput) -> Result<Value, ToolError> {
        // Validate everything before mutating so a rejected call changes nothing.
        if let Some(g) = input.gravity
            && !g.iter().all(|v| v.is_finite())
        {
            return Err(physics_error(&PhysicsError::InvalidConfiguration));
        }
        if let Some(t) = input.timestep_seconds
            && !(flex_physics::MIN_STEP_SECONDS..=flex_physics::MAX_STEP_SECONDS).contains(&t)
        {
            return Err(physics_error(&PhysicsError::InvalidConfiguration));
        }
        if let Some(n) = input.solver_iterations
            && !(1..=flex_physics::MAX_SOLVER_ITERATIONS).contains(&n)
        {
            return Err(physics_error(&PhysicsError::InvalidConfiguration));
        }
        if let Some(g) = input.gravity {
            self.sim.set_gravity(g).map_err(|e| physics_error(&e))?;
        }
        if let Some(t) = input.timestep_seconds {
            self.sim.set_timestep(t).map_err(|e| physics_error(&e))?;
        }
        if let Some(n) = input.solver_iterations {
            self.sim
                .set_solver_iterations(n)
                .map_err(|e| physics_error(&e))?;
        }
        Ok(self.state(false))
    }

    fn set_box_properties(&mut self, input: BoxPropertiesInput) -> Result<Value, ToolError> {
        let id = self.box_id(input.id)?;
        let current = self.sim.box_properties(id).map_err(|e| physics_error(&e))?;
        let properties = BoxProperties {
            friction: input.friction.unwrap_or(current.friction),
            restitution: input.restitution.unwrap_or(current.restitution),
            linear_damping: input.linear_damping.unwrap_or(current.linear_damping),
            angular_damping: input.angular_damping.unwrap_or(current.angular_damping),
            ccd: input.ccd.unwrap_or(current.ccd),
        };
        self.sim
            .set_box_properties(id, properties)
            .map_err(|e| physics_error(&e))?;
        Ok(json!({
            "id": input.id,
            "friction": properties.friction,
            "restitution": properties.restitution,
            "linear_damping": properties.linear_damping,
            "angular_damping": properties.angular_damping,
            "ccd": properties.ccd,
        }))
    }

    fn contacts(&self, input: ContactsInput) -> Result<Value, ToolError> {
        if input.limit > MAX_CONTACTS {
            return Err(ToolError::new(
                "invalid_arguments",
                format!("limit must be at most {MAX_CONTACTS}"),
            ));
        }
        let all = self.sim.debug_contacts();
        let contacts: Vec<Value> = all
            .iter()
            .take(input.limit)
            .map(|c| {
                json!({
                    "collider1": c.collider1,
                    "collider2": c.collider2,
                    "normal": c.normal,
                    "point1": c.point1,
                    "point2": c.point2,
                    "signed_distance": c.signed_distance,
                })
            })
            .collect();
        Ok(json!({
            "total": all.len(),
            "truncated": all.len() > contacts.len(),
            "contacts": contacts,
        }))
    }
}

fn controller_json(c: &ControllerSpec) -> Value {
    json!({
        "body": c.body.index(), "max_speed": c.max_speed, "acceleration": c.acceleration,
        "air_acceleration": c.air_acceleration, "jump_speed": c.jump_speed,
        "coyote_steps": c.coyote_steps, "jump_buffer_steps": c.jump_buffer_steps,
        "jump_release_scale": c.jump_release_scale,
        "ground_normal_min_y": c.ground_normal_min_y,
        "squeeze_height_scale": c.squeeze_height_scale,
        "squeeze_width_scale": c.squeeze_width_scale,
        "wall_normal_min_x": c.wall_normal_min_x,
        "wall_slide_speed": c.wall_slide_speed,
        "wall_jump_speed_x": c.wall_jump_speed_x,
        "heavy_mass_scale": c.heavy_mass_scale,
        "melt_height_scale": c.melt_height_scale,
        "melt_width_scale": c.melt_width_scale,
        "melt_speed_scale": c.melt_speed_scale,
        "melt_mass_scale": c.melt_mass_scale,
    })
}

fn scenario_json(scenario: &Scenario) -> Value {
    let mut result = json!({
        "seed": scenario.seed,
        "gravity": scenario.gravity,
        "floor_half_extents": scenario.floor_half_extents,
        "floor_friction": scenario.floor_friction,
        "floor_restitution": scenario.floor_restitution,
        "solver_iterations": scenario.solver_iterations,
        "platforms": scenario.platforms.iter().map(|p| json!({
            "center": p.center, "half_extents": p.half_extents, "angle_z": p.angle_z,
            "friction": p.friction, "restitution": p.restitution, "permeable": p.permeable,
        })).collect::<Vec<_>>(),
        "controller": scenario.controller.as_ref().map(controller_json),
        "boxes": scenario.boxes.iter().map(|b| {
            let mut body = json!({
                "center": b.center,
                "half_extents": b.half_extents,
                "angle_z": b.angle_z,
                "linear_velocity": b.linear_velocity,
                "angular_velocity_z": b.angular_velocity_z,
                "mass": b.mass,
                "friction": b.friction,
                "restitution": b.restitution,
                "linear_damping": b.linear_damping,
                "angular_damping": b.angular_damping,
                "ccd": b.ccd,
            });
            if b.soft_ccd_prediction != 0.0 {
                body["soft_ccd_prediction"] = json!(b.soft_ccd_prediction);
            }
            body
        }).collect::<Vec<_>>(),
    });
    if let Some(hz) = scenario.static_contact_frequency_hz {
        result["static_contact_frequency_hz"] = json!(hz);
    }
    result
}

fn state_hash(state: &Value) -> String {
    let bytes = serde_json::to_vec(state).expect("JSON state serialization is infallible");
    let hash = bytes.iter().fold(0xcbf29ce484222325u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
    });
    format!("{hash:016x}")
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Empty {}

pub const MAX_LIVE_BOXES: usize = 64;
pub const MAX_LIVE_PLATFORMS: usize = 64;
pub const MAX_LIVE_STEPS: u32 = 60;

fn live_step_input(sim: &Simulation, arguments: Value) -> Result<StepInput, ToolError> {
    let input: StepInput = parse(arguments)?;
    if !(1..=MAX_LIVE_STEPS).contains(&input.steps) {
        return Err(ToolError::new(
            "limit_exceeded",
            "live steps must be in 1..=60",
        ));
    }
    if !sim.is_paused() {
        return Err(physics_error(&PhysicsError::NotPaused));
    }
    Ok(input)
}

/// Advances a validated, paused live request, calling the host boundary before
/// each step. The callback must not step, reset, pause, or change the timestep.
pub fn call_live_step_with_hook(
    sim: &mut Simulation,
    arguments: Value,
    mut before_step: impl FnMut(&mut Simulation) -> Result<(), ToolError>,
) -> Result<Value, ToolError> {
    let input = live_step_input(sim, arguments)?;
    SimulationTools { sim }.step_script_with_hook(input, &[], Some(&mut before_step), None)
}

/// Advances a paused live request, applying a validated boundary before each
/// step and observing each successful step before the next boundary.
pub fn call_live_step_with_observer(
    sim: &mut Simulation,
    arguments: Value,
    mut before_step: impl FnMut(&mut Simulation) -> Result<(), ToolError>,
    mut observe: impl FnMut(&Simulation),
) -> Result<Value, ToolError> {
    let input = live_step_input(sim, arguments)?;
    SimulationTools { sim }.step_script_with_hook(
        input,
        &[],
        Some(&mut before_step),
        Some(&mut observe),
    )
}

/// Revalidates a command against the authoritative world at the host's safe boundary.
/// Recording/replay are intentionally unavailable while wall-clock simulation can advance.
pub fn call_live_tool(
    sim: &mut Simulation,
    name: &str,
    arguments: Value,
) -> Result<Value, ToolError> {
    match name {
        "sim_record" | "sim_replay" => {
            return Err(ToolError::new(
                "unsupported_live_tool",
                "record/replay require headless mode",
            ));
        }
        "sim_load_scene" => {
            let (scene, _) = resolve_live_scene(arguments)?;
            let mut replacement = scene.build().map_err(|error| scene_errors(vec![error]))?;
            replacement.set_paused(sim.is_paused());
            *sim = replacement;
            return Ok(loaded_scene_state(sim, &scene));
        }
        evaluate::EVALUATE_TOOL => {
            return Err(ToolError::new(
                "unsupported_live_tool",
                "sim_evaluate requires headless mode; it must not block the live frame loop",
            ));
        }
        capture::CAPTURE_TOOL => {
            return Err(ToolError::new(
                "capture_unavailable",
                "frame_capture is served by the graphical host's renderer, not the simulation",
            ));
        }
        media::SCREENSHOT_TOOL | media::RECORD_TOOL => {
            return Err(ToolError::new(
                "capture_unavailable",
                format!("{name} is served by the graphical host's renderer, not the simulation"),
            ));
        }
        "sim_pause" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct PauseInput {
                paused: bool,
            }
            let input: PauseInput = parse(arguments)?;
            if !input.paused
                && let Some(error) = sim.diagnostics().fault
            {
                return Err(physics_error(&error));
            }
            sim.set_paused(input.paused);
            return Ok(json!({ "paused": sim.is_paused() }));
        }
        "sim_step" => {
            live_step_input(sim, arguments.clone())?;
        }
        "sim_create" => {
            let input: ScenarioInput = parse(arguments.clone())?;
            if input.boxes.len() > MAX_LIVE_BOXES {
                return Err(ToolError::new(
                    "limit_exceeded",
                    "live mode allows at most 64 boxes",
                ));
            }
            if input.platforms.len() > MAX_LIVE_PLATFORMS {
                return Err(ToolError::new(
                    "limit_exceeded",
                    "live mode allows at most 64 platforms",
                ));
            }
        }
        "sim_add_box" if sim.box_ids().count() >= MAX_LIVE_BOXES => {
            return Err(ToolError::new(
                "limit_exceeded",
                "live mode allows at most 64 boxes",
            ));
        }
        _ => {}
    }
    let paused = sim.is_paused();
    let result = SimulationTools { sim }.call(name, arguments);
    if name == "sim_create" && result.is_ok() {
        sim.set_paused(paused);
    }
    result
}

/// Shared JSON-RPC envelope; hosts supply the executor, never a fallback world.
pub fn handle_request(
    message: Value,
    live: bool,
    execute: impl FnMut(&str, Value) -> Result<Value, ToolError>,
) -> Option<Value> {
    handle_request_with_resources(message, live, execute, |_| {
        Err(ToolError::new(
            "live_unavailable",
            "host does not supply live measurements",
        ))
    })
}

/// Resource callbacks are immutable host snapshots, separate from tool commands.
pub fn handle_request_with_resources(
    message: Value,
    live: bool,
    execute: impl FnMut(&str, Value) -> Result<Value, ToolError>,
    measure: impl FnMut(&str) -> Result<Value, ToolError>,
) -> Option<Value> {
    handle_request_with_plugin_tools(message, live, execute, measure, &[], false, false)
}

fn handle_request_with_plugin_tools(
    message: Value,
    live: bool,
    mut execute: impl FnMut(&str, Value) -> Result<Value, ToolError>,
    measure: impl FnMut(&str) -> Result<Value, ToolError>,
    plugin_tools: &[Value],
    list_changed: bool,
    is_plugin_tool: bool,
) -> Option<Value> {
    let Some(object) = message.as_object() else {
        return Some(rpc_error(
            Value::Null,
            JSONRPC_INVALID_REQUEST,
            "expected a single JSON-RPC object; batches are not supported",
        ));
    };
    let id = object.get("id").cloned();
    let Some(method) = object.get("method").and_then(Value::as_str) else {
        return id.map(|id| rpc_error(id, JSONRPC_INVALID_REQUEST, "missing method"));
    };
    let id = id?;
    let params = object.get("params").cloned().unwrap_or(Value::Null);
    let result = match method {
        "initialize" => {
            let mut result = initialize_result(&params);
            result["capabilities"]["tools"]["listChanged"] = json!(list_changed);
            if live {
                result["instructions"] = json!(
                    "Live graphical application; no headless fallback. Units: metres, seconds, radians. sim_pause before sim_step (1..=60). At most 64 boxes and 64 platforms. sim_load_scene accepts a document or built-in example without loading model files. sim_control sets held player input without stepping. Box indices become obsolete after reset/create/load_scene. Record/replay and sim_evaluate are headless-only. frame_capture (requires sim_pause(true)) reads back the window's color (PNG) and depth (f32, in content[1] JSON) without advancing physics. frame_screenshot writes a new PNG file and frame_record films agent sim_step calls into a new APNG file (milestone evidence; never overwrites)."
                );
            }
            Ok(result)
        }
        "ping" => Ok(json!({})),
        "resources/list" => catalog::list_resources(params, live),
        "resources/templates/list" => catalog::list_templates(params),
        "resources/read" => catalog::read_resource(params, live, measure),
        "prompts/list" => catalog::list_prompts(params),
        "prompts/get" => catalog::get_prompt(params),
        "tools/list" => {
            let mut tools = tool_definitions();
            tools
                .as_array_mut()
                .expect("tool definitions are an array")
                .extend_from_slice(plugin_tools);
            if live {
                let definitions = tools.as_array_mut().expect("tool definitions are an array");
                definitions.retain(|t| {
                    !matches!(
                        t["name"].as_str(),
                        Some("sim_record" | "sim_replay" | evaluate::EVALUATE_TOOL)
                    )
                });
                for tool in definitions.iter_mut() {
                    match tool["name"].as_str() {
                        Some("sim_create") => {
                            tool["inputSchema"]["properties"]["boxes"]["maxItems"] =
                                json!(MAX_LIVE_BOXES);
                            tool["inputSchema"]["properties"]["platforms"]["maxItems"] =
                                json!(MAX_LIVE_PLATFORMS);
                        }
                        Some("sim_load_scene") => {
                            tool["inputSchema"]["properties"]["scene"]["description"] = json!(
                                "flex-scene v1 document; at most 64 bodies, 64 platforms and 1000 joints. The entire IPC request is limited to 1 MiB. Model file references are not loaded."
                            );
                        }
                        Some("sim_add_box") => {
                            tool["description"] =
                                json!("Add a box to the live world; at most 64 boxes.")
                        }
                        Some("sim_step") => {
                            tool["inputSchema"]["properties"]["steps"]["maximum"] =
                                json!(MAX_LIVE_STEPS);
                            tool["description"] =
                                json!("Advance 1..=60 fixed steps; requires sim_pause(true).");
                        }
                        _ => {}
                    }
                }
                definitions.push(json!({
                    "name": "sim_pause", "description": "Pause/resume the live simulation clock.",
                    "inputSchema": { "type": "object", "properties": { "paused": { "type": "boolean" } }, "required": ["paused"], "additionalProperties": false }
                }));
                definitions.push(capture::tool_definition());
                definitions.push(media::screenshot_definition());
                definitions.push(media::record_definition());
            }
            Ok(json!({ "tools": tools }))
        }
        "tools/call" => match params["name"].as_str() {
            None => Err((JSONRPC_INVALID_PARAMS, "missing tool name".to_owned())),
            Some(capture::CAPTURE_TOOL) if !live => Ok(json!({
                "content": [{ "type": "text", "text": capture::live_required().to_json().to_string() }],
                "structuredContent": capture::live_required().to_json(), "isError": true
            })),
            Some(capture::CAPTURE_TOOL) => {
                let args = params.get("arguments").cloned().unwrap_or(Value::Null);
                Ok(match execute(capture::CAPTURE_TOOL, args) {
                    Ok(value) => capture::tool_response(value),
                    Err(error) => json!({
                        "content": [{ "type": "text", "text": error.to_json().to_string() }],
                        "structuredContent": error.to_json(), "isError": true
                    }),
                })
            }
            Some(name) if !live && media::is_media_tool(name) => {
                let error = media::live_required(name).to_json();
                Ok(json!({
                    "content": [{ "type": "text", "text": error.to_string() }],
                    "structuredContent": error, "isError": true
                }))
            }
            Some(name)
                if is_plugin_tool
                    || live && (name == "sim_pause" || media::is_media_tool(name))
                    || tool_definitions()
                        .as_array()
                        .expect("tool array")
                        .iter()
                        .any(|t| t["name"] == name) =>
            {
                let args = params.get("arguments").cloned().unwrap_or(Value::Null);
                let (value, is_error) = match execute(name, args) {
                    Ok(value) => (value, false),
                    Err(error) => (error.to_json(), true),
                };
                Ok(json!({
                    "content": [{ "type": "text", "text": value.to_string() }],
                    "structuredContent": value, "isError": is_error
                }))
            }
            Some(name) => Err((JSONRPC_INVALID_PARAMS, format!("unknown tool: {name}"))),
        },
        _ => Err((
            JSONRPC_METHOD_NOT_FOUND,
            format!("method not found: {method}"),
        )),
    };
    Some(match result {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err((code, message)) => rpc_error(id, code, &message),
    })
}

/// Transport failures have an explicit JSON-RPC error, retaining the request id.
pub fn transport_error(id: Value, message: &str) -> Value {
    rpc_error(id, -32001, message)
}

fn initialize_result(params: &Value) -> Value {
    let requested = params["protocolVersion"].as_str();
    let version = requested
        .filter(|v| PROTOCOL_VERSIONS.contains(v))
        .unwrap_or(PROTOCOL_VERSIONS[0]);
    json!({
        "protocolVersion": version,
        "capabilities": {
            "tools": { "listChanged": false },
            "resources": { "subscribe": false, "listChanged": false },
            "prompts": { "listChanged": false }
        },
        "serverInfo": { "name": "flex-mcp", "version": env!("CARGO_PKG_VERSION") },
        "instructions": INSTRUCTIONS,
    })
}

fn rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}
