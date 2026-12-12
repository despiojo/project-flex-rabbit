//! Declarative scene format v1 for `flex-physics` (AG-20).
//!
//! `parse` validates a scene document without building a physics world and
//! returns every semantic error with a JSON Pointer. Conversion into the
//! authoritative `Scenario`/`Articulation` is explicit; this crate performs no
//! file I/O (the `flex-scene` binary reads only the path it is given). Mesh
//! shapes may reference glTF models (Blender exports); the host resolves them
//! through `parse_with_models`.

use flex_model::{Model, ModelError};
use flex_physics::{
    Abilities, Articulation, AxisLocks, BoxId, BoxSpec, ControllerSpec, JointBody, JointKind,
    JointSpec, MAX_SOLVER_ITERATIONS, MIN_JOINT_AXIS_LENGTH, MeshShape, PlatformSpec, Scenario,
    Simulation, StaticMeshSpec,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

mod campaign;
pub use campaign::{Campaign, load_campaign};

/// Published JSON Schema (`schemas/scene.schema.json`).
pub const SCHEMA: &str = include_str!("../../../schemas/scene.schema.json");
/// Published JSON Schema for version-1 campaigns.
pub const CAMPAIGN_SCHEMA: &str = include_str!("../../../schemas/campaign.schema.json");

/// Bundled, editable source examples. Hosts choose explicitly when to load them.
pub struct Example {
    pub id: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub source: &'static str,
}

pub const EXAMPLES: &[Example] = &[
    Example {
        id: "default",
        label: "Caja y suelo",
        description: "Una caja en caida libre: referencia del comportamiento predeterminado.",
        source: include_str!("../../../schemas/examples/default.scene.json"),
    },
    Example {
        id: "stack",
        label: "Torre de cajas",
        description: "Ocho cajas: contactos, reposo y coste del solver. Activa colliders y sleeping.",
        source: include_str!("../../../schemas/examples/stack.scene.json"),
    },
    Example {
        id: "bounce",
        label: "Rebote comparado",
        description: "Restitucion 0, 0.5 y 0.9, de izquierda a derecha. Demo visual: solape transitorio de suelo hasta 53 mm.",
        source: include_str!("../../../schemas/examples/bounce.scene.json"),
    },
    Example {
        id: "friction",
        label: "Deslizamiento comparado",
        description: "Velocidad inicial 2 m/s: izquierda friccion 0.8, derecha 0. Activa velocities; reinicia al salir de camara.",
        source: include_str!("../../../schemas/examples/friction.scene.json"),
    },
    Example {
        id: "two-link-chain",
        label: "Cadena articulada",
        description: "Dos eslabones y dos bisagras. Activa joints; traslacion Z desbloqueada.",
        source: include_str!("../../../schemas/examples/two-link-chain.scene.json"),
    },
    Example {
        id: "box-rain",
        label: "Lluvia de cajas (48)",
        description: "48 cajas en una cuadricula: carga comparativa, no un benchmark. F2 mide CPU y pacing.",
        source: include_str!("../../../schemas/examples/box-rain.scene.json"),
    },
    Example {
        id: "prototype-level",
        label: "Primer nivel jugable",
        description: "Jugador, caja empujable, cuatro plataformas y una plataforma rebotadora sobre un foso.",
        source: include_str!("../../../schemas/examples/prototype-level.scene.json"),
    },
];

pub const FORMAT: &str = "flex-scene";
pub const VERSION: u64 = 1;
pub const MAX_SCENE_BYTES: usize = 1024 * 1024;
pub const MAX_BODIES: usize = 1_000;
pub const MAX_JOINTS: usize = 1_000;
pub const MAX_PLATFORMS: usize = 1_000;
pub const MAX_MESHES: usize = 1_000;
/// Distinct model files a scene may reference.
pub const MAX_MODELS: usize = 16;
pub const MAX_NAME_CHARS: usize = 128;
pub const MAX_ID_CHARS: usize = 64;
pub const MAX_PICKUPS: usize = 16;
/// At most this many errors are reported; validation stops afterwards.
pub const MAX_ERRORS: usize = 100;
/// Reserved joint endpoint: the fixed world frame (`JointBody::World`).
pub const WORLD: &str = "world";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    TooLarge,
    /// A campaign or one of its scene files could not be read.
    FileUnavailable,
    /// Syntax, type, missing or unknown field; reported alone, with line/column.
    InvalidJson,
    UnsupportedFormat,
    UnsupportedVersion,
    InvalidValue,
    InvalidId,
    ReservedId,
    DuplicateId,
    UnknownBody,
    SelfJoint,
    LimitExceeded,
    /// A referenced model could not be read, or the host does not load models.
    ModelUnavailable,
    /// A referenced model is not valid glTF or lacks the requested object.
    InvalidModel,
    /// Physics rejected a scene that passed validation.
    PhysicsRejected,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SceneError {
    pub code: ErrorCode,
    /// JSON Pointer (RFC 6901) to the offending value; empty for the document.
    pub path: String,
    pub message: String,
}

impl fmt::Display for SceneError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let code = serde_json::to_value(self.code).expect("code serializes");
        let path = if self.path.is_empty() {
            "/"
        } else {
            &self.path
        };
        write!(
            f,
            "{} at {path}: {}",
            code.as_str().unwrap_or("error"),
            self.message
        )
    }
}

impl std::error::Error for SceneError {}

/// A validated scene. Bodies become `BoxId`s in array order.
#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    name: Option<String>,
    body_ids: Vec<String>,
    joint_ids: Vec<Option<String>>,
    scenario: Scenario,
    articulation: Articulation,
    gameplay: Option<Gameplay>,
    appearance: Appearance,
    camera: Option<CameraConfig>,
    lighting: Option<Lighting>,
    theme: VisualTheme,
    start_abilities: Abilities,
    body_render_meshes: Vec<Option<Arc<flex_model::Mesh>>>,
    static_render_meshes: Vec<Option<Arc<flex_model::Mesh>>>,
    body_materials: Vec<Option<SurfaceMaterialPreset>>,
    platform_materials: Vec<Option<SurfaceMaterialPreset>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Playing,
    Won,
    Lost,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Appearance {
    #[default]
    Box,
    Blob,
    Sponge,
    /// Rapier soft skin around the player's box; the collider is unchanged.
    Jelly,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VisualTheme {
    #[default]
    Classic,
    Diorama,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceMaterialPreset {
    Stone,
    MossStone,
    WoodCrate,
    IronCrate,
    Brass,
    Grate,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraConfig {
    pub follow: bool,
    pub bounds_x: [f32; 2],
    pub dead_zone_x: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Detection {
    #[default]
    Center,
    SweptBounds,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Goal {
    #[serde(deserialize_with = "lossy3")]
    pub center: [f32; 3],
    #[serde(deserialize_with = "lossy3")]
    pub half_extents: [f32; 3],
}

#[derive(Clone, Debug, PartialEq)]
pub struct Gameplay {
    player: BoxId,
    pub goal: Goal,
    pub kill_y: f32,
    pub detection: Detection,
    pub pickups: Vec<Pickup>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pickup {
    pub id: String,
    pub ability: AbilityName,
    pub center: [f32; 3],
    pub half_extents: [f32; 3],
}

/// Per-run trigger state. Detection never changes physics; callers apply the
/// returned abilities through `Simulation::set_abilities`.
#[derive(Clone, Debug, PartialEq)]
pub struct GameplayState {
    outcome: Outcome,
    collected: Vec<bool>,
    last_center: [f32; 3],
}

impl GameplayState {
    pub fn new(gameplay: &Gameplay, simulation: &Simulation) -> Self {
        let state = simulation
            .box_state(gameplay.player)
            .expect("gameplay requires the scene's player body");
        Self {
            outcome: gameplay.evaluate(simulation),
            collected: vec![false; gameplay.pickups.len()],
            last_center: state.pose.translation,
        }
    }

    pub fn observe(&mut self, gameplay: &Gameplay, simulation: &Simulation) -> Vec<AbilityName> {
        if self.outcome != Outcome::Playing {
            return Vec::new();
        }
        let state = simulation
            .box_state(gameplay.player)
            .expect("gameplay requires the scene's player body");
        let current = state.pose.translation;
        let mut granted = Vec::new();
        for (index, pickup) in gameplay.pickups.iter().enumerate() {
            if self.collected[index] {
                continue;
            }
            let entered = match gameplay.detection {
                Detection::Center => point_inside(current, pickup.center, pickup.half_extents),
                Detection::SweptBounds => swept_entry(
                    self.last_center,
                    current,
                    state.half_extents,
                    Goal {
                        center: pickup.center,
                        half_extents: pickup.half_extents,
                    },
                )
                .is_some(),
            };
            if entered {
                self.collected[index] = true;
                granted.push(pickup.ability);
            }
        }

        if self.outcome == Outcome::Playing {
            self.outcome = match gameplay.detection {
                Detection::Center => gameplay.evaluate(simulation),
                Detection::SweptBounds => {
                    let goal_entry =
                        swept_entry(self.last_center, current, state.half_extents, gameplay.goal);
                    let kill_entry = if current[1] < gameplay.kill_y {
                        Some(if self.last_center[1] < gameplay.kill_y {
                            0.0
                        } else {
                            (self.last_center[1] - gameplay.kill_y)
                                / (self.last_center[1] - current[1])
                        })
                    } else {
                        None
                    };
                    match (goal_entry, kill_entry) {
                        (Some(goal), Some(kill)) if goal < kill => Outcome::Won,
                        (Some(_), Some(_)) | (None, Some(_)) => Outcome::Lost,
                        (Some(_), None) => Outcome::Won,
                        (None, None) => Outcome::Playing,
                    }
                }
            };
        }
        self.last_center = current;
        granted
    }

    pub fn outcome(&self) -> Outcome {
        self.outcome
    }

    pub fn collected(&self) -> &[bool] {
        &self.collected
    }

    pub fn reset(&mut self, gameplay: &Gameplay, simulation: &Simulation) {
        let state = simulation
            .box_state(gameplay.player)
            .expect("gameplay requires the scene's player body");
        self.outcome = gameplay.evaluate(simulation);
        self.collected.fill(false);
        self.last_center = state.pose.translation;
    }
}

/// Returns the first fraction of a center segment that overlaps an expanded trigger.
///
/// The trigger is expanded by the player's half-extents on each axis. Touching
/// the boundary counts as overlap; invalid or non-finite bounds return `None`.
pub fn swept_entry(
    prev: [f32; 3],
    curr: [f32; 3],
    player_half: [f32; 3],
    trigger: Goal,
) -> Option<f32> {
    if prev
        .iter()
        .chain(curr.iter())
        .chain(player_half.iter())
        .chain(trigger.center.iter())
        .chain(trigger.half_extents.iter())
        .any(|value| !value.is_finite())
        || player_half.iter().any(|half| *half < 0.0)
        || trigger.half_extents.iter().any(|half| *half < 0.0)
    {
        return None;
    }

    let mut entry = f64::NEG_INFINITY;
    let mut exit = f64::INFINITY;
    for axis in 0..3 {
        let start = f64::from(prev[axis]) - f64::from(trigger.center[axis]);
        let delta = f64::from(curr[axis]) - f64::from(prev[axis]);
        let half = f64::from(player_half[axis]) + f64::from(trigger.half_extents[axis]);
        let tolerance = f64::from(f32::EPSILON) * start.abs().max(half).max(1.0);
        if delta == 0.0 {
            if start.abs() > half + tolerance {
                return None;
            }
            continue;
        }

        let first = (-half - start) / delta;
        let last = (half - start) / delta;
        entry = entry.max(first.min(last));
        exit = exit.min(first.max(last));
        if entry > exit {
            return None;
        }
    }

    if exit < 0.0 || entry > 1.0 {
        None
    } else {
        Some(entry.max(0.0) as f32)
    }
}

/// Render-only illumination. Direction points from the light toward the scene.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lighting {
    pub directional: DirectionalLight,
    pub ambient: AmbientLight,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DirectionalLight {
    #[serde(deserialize_with = "lossy3")]
    pub direction: [f32; 3],
    #[serde(deserialize_with = "lossy3")]
    pub color: [f32; 3],
    #[serde(deserialize_with = "lossy")]
    pub intensity: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AmbientLight {
    #[serde(deserialize_with = "lossy3")]
    pub color: [f32; 3],
    #[serde(deserialize_with = "lossy")]
    pub intensity: f32,
}

impl Gameplay {
    /// Evaluates the current player center without advancing or mutating physics.
    /// Loss takes precedence over a goal overlapping the kill plane.
    ///
    /// # Panics
    /// The simulation must contain the scene's player body (normally `Scene::build`).
    pub fn evaluate(&self, simulation: &Simulation) -> Outcome {
        let center = simulation
            .box_state(self.player)
            .expect("gameplay requires the scene's player body")
            .pose
            .translation;
        if center[1] < self.kill_y {
            Outcome::Lost
        } else if (0..3)
            .all(|i| (center[i] - self.goal.center[i]).abs() <= self.goal.half_extents[i])
        {
            Outcome::Won
        } else {
            Outcome::Playing
        }
    }
}

fn point_inside(point: [f32; 3], center: [f32; 3], half_extents: [f32; 3]) -> bool {
    (0..3).all(|axis| (point[axis] - center[axis]).abs() <= half_extents[axis])
}

impl Scene {
    pub fn player(&self) -> Option<BoxId> {
        self.scenario.controller.map(|controller| controller.body)
    }
    pub fn gameplay(&self) -> Option<&Gameplay> {
        self.gameplay.as_ref()
    }
    pub fn appearance(&self) -> Appearance {
        self.appearance
    }
    pub fn camera(&self) -> Option<CameraConfig> {
        self.camera
    }
    pub fn lighting(&self) -> Option<&Lighting> {
        self.lighting.as_ref()
    }
    pub fn theme(&self) -> VisualTheme {
        self.theme
    }
    pub fn body_material_at(&self, index: usize) -> Option<SurfaceMaterialPreset> {
        self.body_materials.get(index).copied().flatten()
    }
    pub fn platform_material(&self, index: usize) -> Option<SurfaceMaterialPreset> {
        self.platform_materials.get(index).copied().flatten()
    }
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }
    /// Body ids in construction order; index `i` is `BoxId::from_index(i)`.
    pub fn body_ids(&self) -> &[String] {
        &self.body_ids
    }
    /// Scene-level joint names in insertion order (not physics `JointId`s).
    pub fn joint_ids(&self) -> &[Option<String>] {
        &self.joint_ids
    }
    pub fn box_id(&self, id: &str) -> Option<BoxId> {
        self.body_ids
            .iter()
            .position(|b| b == id)
            .map(BoxId::from_index)
    }
    pub fn scenario(&self) -> &Scenario {
        &self.scenario
    }
    pub fn articulation(&self) -> &Articulation {
        &self.articulation
    }
    /// Render-only model data aligned with body construction order.
    pub fn body_render_mesh(&self, id: &str) -> Option<Arc<flex_model::Mesh>> {
        let index = self.body_ids.iter().position(|body| body == id)?;
        self.body_render_mesh_at(index)
    }
    pub fn body_render_mesh_at(&self, index: usize) -> Option<Arc<flex_model::Mesh>> {
        self.body_render_meshes.get(index)?.clone()
    }
    /// Render-only model data aligned with static mesh declarations.
    pub fn static_render_meshes(&self) -> &[Option<Arc<flex_model::Mesh>>] {
        &self.static_render_meshes
    }
    pub fn to_physics(&self) -> (Scenario, Articulation) {
        (self.scenario.clone(), self.articulation.clone())
    }
    /// Abilities the player holds when this scene is loaded on its own
    /// (`player.start_abilities`).
    pub fn start_abilities(&self) -> Abilities {
        self.start_abilities
    }
    /// Constructs the authoritative simulation with `start_abilities` granted;
    /// `reset` reproduces this scene and keeps the abilities held at that time.
    pub fn build(&self) -> Result<Simulation, SceneError> {
        let rejected = |e| SceneError {
            code: ErrorCode::PhysicsRejected,
            path: String::new(),
            message: format!("flex-physics rejected the scene: {e:?}"),
        };
        let mut sim =
            Simulation::with_articulation(self.scenario.clone(), self.articulation.clone())
                .map_err(rejected)?;
        if self.start_abilities != Abilities::default() {
            sim.set_abilities(self.start_abilities).map_err(rejected)?;
        }
        Ok(sim)
    }
}

#[derive(Deserialize)]
struct Header {
    format: Option<Value>,
    version: Option<Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SceneFile {
    #[allow(dead_code)]
    format: String,
    #[allow(dead_code)]
    version: u64,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    seed: u64,
    #[serde(default)]
    world: WorldDef,
    #[serde(default)]
    floor: FloorDef,
    #[serde(default)]
    bodies: Vec<BodyDef>,
    #[serde(default)]
    joints: Vec<JointDef>,
    #[serde(default)]
    platforms: Vec<PlatformDef>,
    #[serde(default)]
    meshes: Vec<MeshDef>,
    #[serde(default)]
    player: Option<PlayerDef>,
    #[serde(default)]
    gameplay: Option<GameplayDef>,
    #[serde(default, deserialize_with = "optional_lighting")]
    lighting: Option<Lighting>,
    #[serde(default)]
    theme: VisualTheme,
    #[serde(default)]
    camera: Option<CameraDef>,
}

fn optional_lighting<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Lighting>, D::Error> {
    Lighting::deserialize(d).map(Some)
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct PlatformDef {
    id: Option<String>,
    #[serde(deserialize_with = "lossy3")]
    center: [f32; 3],
    #[serde(deserialize_with = "lossy3")]
    half_extents: [f32; 3],
    #[serde(deserialize_with = "lossy")]
    angle_z: f32,
    #[serde(deserialize_with = "lossy")]
    friction: f32,
    #[serde(deserialize_with = "lossy")]
    restitution: f32,
    permeable: bool,
    #[serde(default)]
    material: Option<SurfaceMaterialPreset>,
}

impl Default for PlatformDef {
    fn default() -> Self {
        let p = PlatformSpec::default();
        Self {
            id: None,
            center: p.center,
            half_extents: p.half_extents,
            angle_z: p.angle_z,
            friction: p.friction,
            restitution: p.restitution,
            permeable: p.permeable,
            material: None,
        }
    }
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct PlayerDef {
    body: Option<String>,
    #[serde(deserialize_with = "lossy")]
    max_speed: f32,
    #[serde(deserialize_with = "lossy")]
    acceleration: f32,
    #[serde(deserialize_with = "lossy")]
    air_acceleration: f32,
    #[serde(deserialize_with = "lossy")]
    jump_speed: f32,
    coyote_steps: u32,
    jump_buffer_steps: u32,
    #[serde(deserialize_with = "lossy")]
    jump_release_scale: f32,
    #[serde(deserialize_with = "lossy")]
    ground_normal_min_y: f32,
    #[serde(deserialize_with = "lossy")]
    squeeze_height_scale: f32,
    #[serde(deserialize_with = "lossy")]
    squeeze_width_scale: f32,
    #[serde(deserialize_with = "lossy")]
    wall_normal_min_x: f32,
    #[serde(deserialize_with = "lossy")]
    wall_slide_speed: f32,
    #[serde(deserialize_with = "lossy")]
    wall_jump_speed_x: f32,
    #[serde(deserialize_with = "lossy")]
    heavy_mass_scale: f32,
    #[serde(deserialize_with = "lossy")]
    melt_height_scale: f32,
    #[serde(deserialize_with = "lossy")]
    melt_width_scale: f32,
    #[serde(deserialize_with = "lossy")]
    melt_speed_scale: f32,
    #[serde(deserialize_with = "lossy")]
    melt_mass_scale: f32,
    start_abilities: Vec<AbilityName>,
    appearance: Appearance,
}

/// Ability names accepted by `player.start_abilities` and `gameplay.pickups`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AbilityName {
    Squeeze,
    Stick,
    Heavy,
    Melt,
}

impl AbilityName {
    pub const ALL: [AbilityName; 4] = [Self::Squeeze, Self::Stick, Self::Heavy, Self::Melt];

    pub fn parse_name(name: &str) -> Option<Self> {
        match name {
            "squeeze" => Some(Self::Squeeze),
            "stick" => Some(Self::Stick),
            "heavy" => Some(Self::Heavy),
            "melt" => Some(Self::Melt),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Squeeze => "squeeze",
            Self::Stick => "stick",
            Self::Heavy => "heavy",
            Self::Melt => "melt",
        }
    }

    pub fn is_in(self, abilities: Abilities) -> bool {
        match self {
            Self::Squeeze => abilities.squeeze,
            Self::Stick => abilities.stick,
            Self::Heavy => abilities.heavy,
            Self::Melt => abilities.melt,
        }
    }

    pub fn grant(self, abilities: &mut Abilities) {
        match self {
            Self::Squeeze => abilities.squeeze = true,
            Self::Stick => abilities.stick = true,
            Self::Heavy => abilities.heavy = true,
            Self::Melt => abilities.melt = true,
        }
    }
}

impl Default for PlayerDef {
    fn default() -> Self {
        let c = ControllerSpec::default();
        Self {
            body: None,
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
            start_abilities: Vec::new(),
            appearance: Appearance::Box,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CameraDef {
    follow: bool,
    #[serde(deserialize_with = "lossy2")]
    bounds_x: [f32; 2],
    #[serde(default = "default_camera_dead_zone", deserialize_with = "lossy")]
    dead_zone_x: f32,
}

fn default_camera_dead_zone() -> f32 {
    1.5
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GameplayDef {
    goal: Goal,
    #[serde(deserialize_with = "lossy")]
    kill_y: f32,
    #[serde(default)]
    detection: Detection,
    #[serde(default)]
    pickups: Vec<PickupDef>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PickupDef {
    id: String,
    ability: String,
    #[serde(deserialize_with = "lossy3")]
    center: [f32; 3],
    #[serde(deserialize_with = "lossy3")]
    half_extents: [f32; 3],
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct WorldDef {
    #[serde(deserialize_with = "lossy3")]
    gravity: [f32; 3],
    solver_iterations: usize,
    #[serde(deserialize_with = "lossy_some")]
    static_contact_frequency_hz: Option<f32>,
}

impl Default for WorldDef {
    fn default() -> Self {
        let s = Scenario::default();
        Self {
            gravity: s.gravity,
            solver_iterations: s.solver_iterations,
            static_contact_frequency_hz: s.static_contact_frequency_hz,
        }
    }
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct FloorDef {
    #[serde(deserialize_with = "lossy3")]
    half_extents: [f32; 3],
    #[serde(deserialize_with = "lossy")]
    friction: f32,
    #[serde(deserialize_with = "lossy")]
    restitution: f32,
}

impl Default for FloorDef {
    fn default() -> Self {
        let s = Scenario::default();
        Self {
            half_extents: s.floor_half_extents,
            friction: s.floor_friction,
            restitution: s.floor_restitution,
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum ShapeDef {
    Box {
        #[serde(default = "default_half_extents")]
        #[serde(deserialize_with = "lossy3")]
        half_extents: [f32; 3],
    },
    /// Convex hull of a triangle mesh, given inline or by a glTF model.
    Mesh {
        #[serde(default, deserialize_with = "lossy_positions")]
        positions: Option<Vec<[f32; 3]>>,
        #[serde(default)]
        triangles: Option<Vec<[u32; 3]>>,
        #[serde(default)]
        model: Option<String>,
        #[serde(default)]
        object: Option<String>,
    },
}

/// Static triangle mesh (concave allowed): level geometry from Blender.
#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct MeshDef {
    id: Option<String>,
    #[serde(deserialize_with = "lossy3")]
    center: [f32; 3],
    #[serde(deserialize_with = "lossy")]
    angle_z: f32,
    #[serde(deserialize_with = "lossy")]
    friction: f32,
    #[serde(deserialize_with = "lossy")]
    restitution: f32,
    #[serde(deserialize_with = "lossy_positions")]
    positions: Option<Vec<[f32; 3]>>,
    triangles: Option<Vec<[u32; 3]>>,
    model: Option<String>,
    object: Option<String>,
}

impl Default for MeshDef {
    fn default() -> Self {
        let p = PlatformSpec::default();
        Self {
            id: None,
            center: [0.0; 3],
            angle_z: 0.0,
            friction: p.friction,
            restitution: p.restitution,
            positions: None,
            triangles: None,
            model: None,
            object: None,
        }
    }
}

/// Where a mesh comes from: inline data or a model file.
struct MeshSource<'a> {
    positions: &'a Option<Vec<[f32; 3]>>,
    triangles: &'a Option<Vec<[u32; 3]>>,
    model: &'a Option<String>,
    object: &'a Option<String>,
}

#[derive(Clone)]
struct ResolvedMesh {
    physics: Arc<MeshShape>,
    render: Option<Arc<flex_model::Mesh>>,
}

/// Resolves a scene-relative model path to a parsed glTF model. Paths are
/// already checked to be relative, without `..`, ending in `.glb`/`.gltf`.
pub type ModelLoader<'a> = dyn FnMut(&str) -> Result<Model, ModelError> + 'a;

fn default_half_extents() -> [f32; 3] {
    BoxSpec::default().half_extents
}

impl Default for ShapeDef {
    fn default() -> Self {
        Self::Box {
            half_extents: default_half_extents(),
        }
    }
}

// Numbers are read as f64 and narrowed, so out-of-range values become
// non-finite and are reported by validation with their path. This does not
// depend on serde_json features enabled by other crates.
fn lossy<'de, D: serde::Deserializer<'de>>(d: D) -> Result<f32, D::Error> {
    f64::deserialize(d).map(|v| v as f32)
}

fn lossy_some<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<f32>, D::Error> {
    f64::deserialize(d).map(|v| Some(v as f32))
}

fn lossy3<'de, D: serde::Deserializer<'de>>(d: D) -> Result<[f32; 3], D::Error> {
    <[f64; 3]>::deserialize(d).map(|v| v.map(|x| x as f32))
}

fn lossy2<'de, D: serde::Deserializer<'de>>(d: D) -> Result<[f32; 2], D::Error> {
    <[f64; 2]>::deserialize(d).map(|v| v.map(|x| x as f32))
}

fn lossy3_opt<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<[f32; 3]>, D::Error> {
    <Option<[f64; 3]>>::deserialize(d).map(|v| v.map(|v| v.map(|x| x as f32)))
}

fn lossy_positions<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<Vec<[f32; 3]>>, D::Error> {
    <Option<Vec<[f64; 3]>>>::deserialize(d)
        .map(|v| v.map(|v| v.into_iter().map(|p| p.map(|x| x as f32)).collect()))
}

fn valid_model_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    !path.is_empty()
        && path.len() <= 256
        && (lower.ends_with(".glb") || lower.ends_with(".gltf"))
        && !path.starts_with(['/', '\\'])
        && !path.contains(':')
        && path
            .split(['/', '\\'])
            .all(|segment| !segment.is_empty() && segment != "." && segment != "..")
}

/// Loads each model file once; identical (model, object) pairs share one mesh.
struct Models<'l, 'a> {
    loader: &'l mut ModelLoader<'a>,
    files: HashMap<String, Result<Model, ModelError>>,
    meshes: HashMap<(String, Option<String>), ResolvedMesh>,
}

impl Models<'_, '_> {
    fn resolve(
        &mut self,
        e: &mut Errors,
        source: MeshSource,
        dynamic: bool,
        path: &str,
    ) -> Option<ResolvedMesh> {
        let mesh = match (source.positions, source.triangles, source.model) {
            (Some(positions), Some(triangles), None) => {
                e.check(
                    source.object.is_none(),
                    format!("{path}/object"),
                    "object requires model",
                );
                ResolvedMesh {
                    physics: Arc::new(MeshShape {
                        positions: positions.clone(),
                        triangles: triangles.clone(),
                    }),
                    render: None,
                }
            }
            (None, None, Some(model)) => {
                return self.model(e, model, source.object.as_deref(), dynamic, path);
            }
            _ => {
                e.push(
                    ErrorCode::InvalidValue,
                    path,
                    "mesh needs either positions and triangles, or model",
                );
                return None;
            }
        };
        match mesh.physics.check(dynamic) {
            Ok(()) => Some(mesh),
            Err(message) => {
                e.push(ErrorCode::InvalidValue, path, message);
                None
            }
        }
    }

    fn model(
        &mut self,
        e: &mut Errors,
        model: &str,
        object: Option<&str>,
        dynamic: bool,
        path: &str,
    ) -> Option<ResolvedMesh> {
        let model_path = format!("{path}/model");
        if !valid_model_path(model) {
            e.push(
                ErrorCode::InvalidValue,
                model_path,
                "must be a relative .glb/.gltf path without \"..\" or drive",
            );
            return None;
        }
        let key = (model.to_owned(), object.map(str::to_owned));
        let mesh = if let Some(mesh) = self.meshes.get(&key) {
            mesh.clone()
        } else {
            if !self.files.contains_key(model) && self.files.len() >= MAX_MODELS {
                e.push(
                    ErrorCode::LimitExceeded,
                    model_path,
                    format!("at most {MAX_MODELS} distinct models"),
                );
                return None;
            }
            let loader = &mut *self.loader;
            let file = self
                .files
                .entry(model.to_owned())
                .or_insert_with(|| loader(model));
            let parsed = match file {
                Ok(parsed) => parsed,
                Err(ModelError::Buffer(message)) => {
                    e.push(ErrorCode::ModelUnavailable, model_path, message.clone());
                    return None;
                }
                Err(error) => {
                    e.push(ErrorCode::InvalidModel, model_path, error.to_string());
                    return None;
                }
            };
            let mesh = match object {
                Some(name) => parsed.mesh(name).cloned().ok_or_else(|| {
                    (
                        format!("{path}/object"),
                        format!("model has no object \"{name}\""),
                    )
                }),
                None => parsed
                    .merged(model)
                    .map_err(|error| (model_path.clone(), error.to_string())),
            };
            let mesh = match mesh {
                Ok(mesh) => ResolvedMesh {
                    physics: Arc::new(MeshShape {
                        positions: mesh.positions.clone(),
                        triangles: mesh.triangles.clone(),
                    }),
                    render: Some(Arc::new(mesh)),
                },
                Err((at, message)) => {
                    e.push(ErrorCode::InvalidModel, at, message);
                    return None;
                }
            };
            self.meshes.insert(key, mesh.clone());
            mesh
        };
        match mesh.physics.check(dynamic) {
            Ok(()) => Some(mesh),
            Err(message) => {
                e.push(ErrorCode::InvalidModel, model_path, message);
                None
            }
        }
    }
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct LocksDef {
    translation: [bool; 3],
    rotation: [bool; 3],
}

impl Default for LocksDef {
    fn default() -> Self {
        let l = AxisLocks::default();
        Self {
            translation: l.translation,
            rotation: l.rotation,
        }
    }
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct BodyDef {
    id: Option<String>,
    shape: ShapeDef,
    #[serde(deserialize_with = "lossy3")]
    center: [f32; 3],
    #[serde(deserialize_with = "lossy")]
    angle_z: f32,
    #[serde(deserialize_with = "lossy3")]
    linear_velocity: [f32; 3],
    #[serde(deserialize_with = "lossy")]
    angular_velocity_z: f32,
    #[serde(deserialize_with = "lossy")]
    mass: f32,
    #[serde(deserialize_with = "lossy")]
    friction: f32,
    #[serde(deserialize_with = "lossy")]
    restitution: f32,
    #[serde(deserialize_with = "lossy")]
    linear_damping: f32,
    #[serde(deserialize_with = "lossy")]
    angular_damping: f32,
    ccd: bool,
    #[serde(deserialize_with = "lossy")]
    soft_ccd_prediction: f32,
    locks: Option<LocksDef>,
    #[serde(default)]
    material: Option<SurfaceMaterialPreset>,
}

impl Default for BodyDef {
    fn default() -> Self {
        let b = BoxSpec::default();
        Self {
            id: None,
            shape: ShapeDef::default(),
            center: b.center,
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
            locks: None,
            material: None,
        }
    }
}

#[derive(Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "snake_case")]
enum JointKindDef {
    Revolute,
    Spherical,
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct JointDef {
    id: Option<String>,
    kind: Option<JointKindDef>,
    body1: Option<String>,
    body2: Option<String>,
    #[serde(deserialize_with = "lossy3")]
    anchor1: [f32; 3],
    #[serde(deserialize_with = "lossy3")]
    anchor2: [f32; 3],
    #[serde(deserialize_with = "lossy3_opt")]
    axis1: Option<[f32; 3]>,
    #[serde(deserialize_with = "lossy3_opt")]
    axis2: Option<[f32; 3]>,
    contacts_enabled: bool,
}

impl Default for JointDef {
    fn default() -> Self {
        Self {
            id: None,
            kind: None,
            body1: None,
            body2: None,
            anchor1: [0.0; 3],
            anchor2: [0.0; 3],
            axis1: None,
            axis2: None,
            contacts_enabled: true,
        }
    }
}

struct Errors(Vec<SceneError>);

impl Errors {
    fn push(&mut self, code: ErrorCode, path: impl Into<String>, message: impl Into<String>) {
        if self.0.len() < MAX_ERRORS {
            self.0.push(SceneError {
                code,
                path: path.into(),
                message: message.into(),
            });
        }
    }
    fn check(&mut self, ok: bool, path: impl Into<String>, message: &str) {
        if !ok {
            self.push(ErrorCode::InvalidValue, path, message);
        }
    }
    fn finite(&mut self, values: &[f32], path: &str) -> bool {
        let ok = values.iter().all(|v| v.is_finite());
        self.check(ok, path, "must be finite and representable as f32");
        ok
    }
    fn non_negative(&mut self, v: f32, path: String) {
        if self.finite(&[v], &path) {
            self.check(v >= 0.0, path, "must be >= 0");
        }
    }
    fn unit_interval(&mut self, v: f32, path: String) {
        self.within(v, 0.0, 1.0, path);
    }
    fn within(&mut self, v: f32, min: f32, max: f32, path: String) {
        if self.finite(&[v], &path) {
            self.check(
                (min..=max).contains(&v),
                path,
                &format!("must be in [{min}, {max}]"),
            );
        }
    }
    fn positive3(&mut self, v: &[f32; 3], path: String) {
        if self.finite(v, &path) {
            self.check(v.iter().all(|x| *x > 0.0), path, "components must be > 0");
        }
    }
}

fn single(code: ErrorCode, path: &str, message: String) -> Vec<SceneError> {
    vec![SceneError {
        code,
        path: path.into(),
        message,
    }]
}

fn valid_id(id: &str) -> bool {
    let mut chars = id.chars();
    id.len() <= MAX_ID_CHARS
        && chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

/// Parses and validates a version-1 scene. Size, JSON and version errors are
/// reported alone; semantic errors are all collected (up to `MAX_ERRORS`).
/// Model references are rejected with `model_unavailable`; use
/// `parse_with_models` to resolve them.
pub fn parse(bytes: &[u8]) -> Result<Scene, Vec<SceneError>> {
    parse_with_models(bytes, &mut |_| {
        Err(ModelError::Buffer(
            "this host does not load model files; inline positions and triangles".into(),
        ))
    })
}

/// Like `parse`, resolving `model` references through `loader`.
pub fn parse_with_models(bytes: &[u8], loader: &mut ModelLoader) -> Result<Scene, Vec<SceneError>> {
    if bytes.len() > MAX_SCENE_BYTES {
        return Err(single(
            ErrorCode::TooLarge,
            "",
            format!("scene exceeds {MAX_SCENE_BYTES} bytes"),
        ));
    }
    let invalid_json = |e: serde_json::Error| single(ErrorCode::InvalidJson, "", e.to_string());
    let header: Header = serde_json::from_slice(bytes).map_err(invalid_json)?;
    if header.format.as_ref().and_then(Value::as_str) != Some(FORMAT) {
        return Err(single(
            ErrorCode::UnsupportedFormat,
            "/format",
            format!("format must be \"{FORMAT}\""),
        ));
    }
    if header.version.as_ref().and_then(Value::as_u64) != Some(VERSION) {
        return Err(single(
            ErrorCode::UnsupportedVersion,
            "/version",
            format!("only version {VERSION} is supported"),
        ));
    }
    let file: SceneFile = serde_json::from_slice(bytes).map_err(invalid_json)?;
    validate(
        file,
        &mut Models {
            loader,
            files: HashMap::new(),
            meshes: HashMap::new(),
        },
    )
}

fn validate(file: SceneFile, models: &mut Models) -> Result<Scene, Vec<SceneError>> {
    let mut e = Errors(Vec::new());
    if let Some(name) = &file.name {
        let n = name.chars().count();
        e.check(
            (1..=MAX_NAME_CHARS).contains(&n),
            "/name",
            "must have 1 to 128 characters",
        );
    }
    e.finite(&file.world.gravity, "/world/gravity");
    e.check(
        (1..=MAX_SOLVER_ITERATIONS).contains(&file.world.solver_iterations),
        "/world/solver_iterations",
        "must be in [1, 128]",
    );
    if let Some(hz) = file.world.static_contact_frequency_hz
        && e.finite(&[hz], "/world/static_contact_frequency_hz")
    {
        e.check(
            hz > 0.0,
            "/world/static_contact_frequency_hz",
            "must be > 0",
        );
    }
    e.positive3(&file.floor.half_extents, "/floor/half_extents".into());
    e.non_negative(file.floor.friction, "/floor/friction".into());
    e.unit_interval(file.floor.restitution, "/floor/restitution".into());
    if let Some(lighting) = &file.lighting {
        if e.finite(
            &lighting.directional.direction,
            "/lighting/directional/direction",
        ) {
            e.check(
                lighting
                    .directional
                    .direction
                    .iter()
                    .any(|&component| component != 0.0),
                "/lighting/directional/direction",
                "must be nonzero",
            );
        }
        for (color, path) in [
            (&lighting.directional.color, "/lighting/directional/color"),
            (&lighting.ambient.color, "/lighting/ambient/color"),
        ] {
            if e.finite(color, path) {
                e.check(
                    color.iter().all(|&component| component >= 0.0),
                    path,
                    "components must be >= 0",
                );
            }
        }
        e.non_negative(
            lighting.directional.intensity,
            "/lighting/directional/intensity".into(),
        );
        e.non_negative(
            lighting.ambient.intensity,
            "/lighting/ambient/intensity".into(),
        );
    }

    if file.bodies.len() > MAX_BODIES {
        e.push(
            ErrorCode::LimitExceeded,
            "/bodies",
            format!("at most {MAX_BODIES} bodies"),
        );
    }
    if file.joints.len() > MAX_JOINTS {
        e.push(
            ErrorCode::LimitExceeded,
            "/joints",
            format!("at most {MAX_JOINTS} joints"),
        );
    }
    if file.platforms.len() > MAX_PLATFORMS {
        e.push(
            ErrorCode::LimitExceeded,
            "/platforms",
            format!("at most {MAX_PLATFORMS} platforms"),
        );
    }
    if file.meshes.len() > MAX_MESHES {
        e.push(
            ErrorCode::LimitExceeded,
            "/meshes",
            format!("at most {MAX_MESHES} meshes"),
        );
    }
    if file.bodies.len() > MAX_BODIES
        || file.joints.len() > MAX_JOINTS
        || file.platforms.len() > MAX_PLATFORMS
        || file.meshes.len() > MAX_MESHES
    {
        return Err(e.0);
    }

    // First declaration owns an id; later ones are duplicates.
    let mut ids: HashMap<String, String> = HashMap::new();
    let mut declare = |e: &mut Errors, id: &Option<String>, path: String, required: bool| match id {
        None if required => e.push(ErrorCode::InvalidId, path, "id is required"),
        None => {}
        Some(id) if id == WORLD => e.push(ErrorCode::ReservedId, path, "\"world\" is reserved"),
        Some(id) if !valid_id(id) => e.push(
            ErrorCode::InvalidId,
            path,
            "must match ^[a-z][a-z0-9_-]{0,63}$",
        ),
        Some(id) => {
            if let Some(first) = ids.get(id) {
                e.push(
                    ErrorCode::DuplicateId,
                    path,
                    format!("id \"{id}\" already declared at {first}"),
                );
            } else {
                ids.insert(id.clone(), path);
            }
        }
    };

    let mut boxes = Vec::with_capacity(file.bodies.len());
    let mut box_locks = Vec::new();
    let mut body_index: HashMap<String, usize> = HashMap::new();
    let mut body_ids = Vec::with_capacity(file.bodies.len());
    let mut body_render_meshes = Vec::with_capacity(file.bodies.len());
    let mut body_materials = Vec::with_capacity(file.bodies.len());
    for (i, b) in file.bodies.iter().enumerate() {
        body_materials.push(b.material);
        let p = |field: &str| format!("/bodies/{i}/{field}");
        declare(&mut e, &b.id, p("id"), true);
        let id = b.id.clone().unwrap_or_default();
        body_index.entry(id.clone()).or_insert(i);
        body_ids.push(id);
        let (half_extents, mesh, render_mesh) = match &b.shape {
            ShapeDef::Box { half_extents } => {
                e.positive3(half_extents, p("shape/half_extents"));
                (*half_extents, None, None)
            }
            ShapeDef::Mesh {
                positions,
                triangles,
                model,
                object,
            } => {
                let resolved = models.resolve(
                    &mut e,
                    MeshSource {
                        positions,
                        triangles,
                        model,
                        object,
                    },
                    true,
                    &p("shape"),
                );
                (
                    default_half_extents(),
                    resolved.as_ref().map(|mesh| mesh.physics.clone()),
                    resolved.and_then(|mesh| mesh.render),
                )
            }
        };
        body_render_meshes.push(render_mesh);
        e.finite(&b.center, &p("center"));
        e.finite(&[b.angle_z], &p("angle_z"));
        if e.finite(&b.linear_velocity, &p("linear_velocity")) {
            e.check(
                b.linear_velocity[2] == 0.0,
                p("linear_velocity/2"),
                "Z velocity must be 0",
            );
        }
        e.finite(&[b.angular_velocity_z], &p("angular_velocity_z"));
        if e.finite(&[b.mass], &p("mass")) {
            e.check(b.mass > 0.0, p("mass"), "must be > 0");
        }
        e.non_negative(b.friction, p("friction"));
        e.unit_interval(b.restitution, p("restitution"));
        e.non_negative(b.linear_damping, p("linear_damping"));
        e.non_negative(b.angular_damping, p("angular_damping"));
        e.non_negative(b.soft_ccd_prediction, p("soft_ccd_prediction"));
        boxes.push(BoxSpec {
            center: b.center,
            half_extents,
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
            mesh,
        });
        if let Some(l) = &b.locks {
            box_locks.push((
                BoxId::from_index(i),
                AxisLocks {
                    translation: l.translation,
                    rotation: l.rotation,
                },
            ));
        }
    }

    let mut joints = Vec::with_capacity(file.joints.len());
    let mut joint_ids = Vec::with_capacity(file.joints.len());
    for (i, j) in file.joints.iter().enumerate() {
        let p = |field: &str| format!("/joints/{i}/{field}");
        declare(&mut e, &j.id, p("id"), false);
        joint_ids.push(j.id.clone());
        let endpoint = |e: &mut Errors, body: &Option<String>, field: &str| match body {
            None => {
                e.push(ErrorCode::InvalidId, p(field), "body is required");
                None
            }
            Some(b) if b == WORLD => Some(JointBody::World),
            Some(b) => match body_index.get(b) {
                Some(&index) if valid_id(b) => Some(JointBody::Box(BoxId::from_index(index))),
                _ => {
                    e.push(
                        ErrorCode::UnknownBody,
                        p(field),
                        format!("no body with id \"{b}\""),
                    );
                    None
                }
            },
        };
        let body1 = endpoint(&mut e, &j.body1, "body1");
        let body2 = endpoint(&mut e, &j.body2, "body2");
        if body1.is_some() && body1 == body2 {
            e.push(
                ErrorCode::SelfJoint,
                p("body2"),
                "a joint needs two distinct bodies",
            );
        }
        e.finite(&j.anchor1, &p("anchor1"));
        e.finite(&j.anchor2, &p("anchor2"));
        let axis = |e: &mut Errors, a: Option<[f32; 3]>, field: &str| match a {
            None => {
                e.push(
                    ErrorCode::InvalidValue,
                    p(field),
                    "revolute joints need an axis",
                );
                None
            }
            Some(a) => {
                let length = a.iter().map(|x| x * x).sum::<f32>().sqrt();
                let ok = a.iter().all(|x| x.is_finite())
                    && length.is_finite()
                    && length >= MIN_JOINT_AXIS_LENGTH;
                e.check(ok, p(field), "axis must be finite with length >= 1e-6");
                ok.then_some(a)
            }
        };
        let kind = match j.kind {
            None => {
                e.push(ErrorCode::InvalidValue, p("kind"), "kind is required");
                None
            }
            Some(JointKindDef::Revolute) => {
                let a1 = axis(&mut e, j.axis1, "axis1");
                let a2 = axis(&mut e, j.axis2, "axis2");
                a1.zip(a2)
                    .map(|(local_axis1, local_axis2)| JointKind::Revolute {
                        local_axis1,
                        local_axis2,
                    })
            }
            Some(JointKindDef::Spherical) => {
                for (field, a) in [("axis1", j.axis1), ("axis2", j.axis2)] {
                    e.check(a.is_none(), p(field), "spherical joints have no axis");
                }
                Some(JointKind::Spherical)
            }
        };
        if let (Some(body1), Some(body2), Some(kind)) = (body1, body2, kind) {
            joints.push(JointSpec {
                body1,
                body2,
                local_anchor1: j.anchor1,
                local_anchor2: j.anchor2,
                kind,
                contacts_enabled: j.contacts_enabled,
            });
        }
    }

    let mut platforms = Vec::with_capacity(file.platforms.len());
    let mut platform_materials = Vec::with_capacity(file.platforms.len());
    for (i, platform) in file.platforms.iter().enumerate() {
        platform_materials.push(platform.material);
        let p = |field: &str| format!("/platforms/{i}/{field}");
        declare(&mut e, &platform.id, p("id"), false);
        e.finite(&platform.center, &p("center"));
        e.positive3(&platform.half_extents, p("half_extents"));
        e.finite(&[platform.angle_z], &p("angle_z"));
        e.non_negative(platform.friction, p("friction"));
        e.unit_interval(platform.restitution, p("restitution"));
        platforms.push(PlatformSpec {
            center: platform.center,
            half_extents: platform.half_extents,
            angle_z: platform.angle_z,
            friction: platform.friction,
            restitution: platform.restitution,
            permeable: platform.permeable,
        });
    }
    let mut static_meshes = Vec::with_capacity(file.meshes.len());
    let mut static_render_meshes = Vec::with_capacity(file.meshes.len());
    for (i, m) in file.meshes.iter().enumerate() {
        let p = |field: &str| format!("/meshes/{i}/{field}");
        declare(&mut e, &m.id, p("id"), false);
        e.finite(&m.center, &p("center"));
        e.finite(&[m.angle_z], &p("angle_z"));
        e.non_negative(m.friction, p("friction"));
        e.unit_interval(m.restitution, p("restitution"));
        let source = MeshSource {
            positions: &m.positions,
            triangles: &m.triangles,
            model: &m.model,
            object: &m.object,
        };
        let resolved = models.resolve(&mut e, source, false, &format!("/meshes/{i}"));
        static_render_meshes.push(resolved.as_ref().and_then(|mesh| mesh.render.clone()));
        if let Some(mesh) = resolved {
            static_meshes.push(StaticMeshSpec {
                center: m.center,
                angle_z: m.angle_z,
                mesh: mesh.physics,
                friction: m.friction,
                restitution: m.restitution,
            });
        }
    }
    let appearance = file
        .player
        .as_ref()
        .map_or(Appearance::Box, |player| player.appearance);
    let controller = file.player.as_ref().and_then(|player| {
        for (field, value) in [
            ("max_speed", player.max_speed),
            ("acceleration", player.acceleration),
            ("air_acceleration", player.air_acceleration),
            ("jump_speed", player.jump_speed),
        ] {
            e.non_negative(value, format!("/player/{field}"));
        }
        for (field, value) in [
            ("coyote_steps", player.coyote_steps),
            ("jump_buffer_steps", player.jump_buffer_steps),
        ] {
            if value > 30 {
                e.push(
                    ErrorCode::InvalidValue,
                    format!("/player/{field}"),
                    "must be at most 30 fixed steps",
                );
            }
        }
        e.unit_interval(
            player.jump_release_scale,
            "/player/jump_release_scale".into(),
        );
        e.unit_interval(
            player.ground_normal_min_y,
            "/player/ground_normal_min_y".into(),
        );
        for (field, value, min, max) in [
            (
                "squeeze_height_scale",
                player.squeeze_height_scale,
                0.2,
                1.0,
            ),
            ("squeeze_width_scale", player.squeeze_width_scale, 1.0, 2.0),
            ("wall_normal_min_x", player.wall_normal_min_x, 0.0, 1.0),
            ("heavy_mass_scale", player.heavy_mass_scale, 1.0, 20.0),
            ("melt_height_scale", player.melt_height_scale, 0.15, 1.0),
            ("melt_width_scale", player.melt_width_scale, 0.5, 2.0),
            ("melt_speed_scale", player.melt_speed_scale, 0.1, 1.0),
            ("melt_mass_scale", player.melt_mass_scale, 0.01, 1.0),
        ] {
            e.within(value, min, max, format!("/player/{field}"));
        }
        for (field, value) in [
            ("wall_slide_speed", player.wall_slide_speed),
            ("wall_jump_speed_x", player.wall_jump_speed_x),
        ] {
            e.non_negative(value, format!("/player/{field}"));
        }
        for (i, ability) in player.start_abilities.iter().enumerate() {
            if player.start_abilities[..i].contains(ability) {
                e.push(
                    ErrorCode::InvalidValue,
                    format!("/player/start_abilities/{i}"),
                    format!("duplicate ability \"{}\"", ability.as_str()),
                );
            }
        }
        let body = match &player.body {
            None => {
                e.push(ErrorCode::InvalidId, "/player/body", "body is required");
                None
            }
            Some(id) => match body_index.get(id) {
                Some(&index) if valid_id(id) && id != WORLD => Some(BoxId::from_index(index)),
                _ => {
                    e.push(
                        ErrorCode::UnknownBody,
                        "/player/body",
                        format!("no body with id \"{id}\""),
                    );
                    None
                }
            },
        }?;
        let soft_body =
            (player.appearance == Appearance::Jelly).then(flex_physics::SoftBodySpec::default);
        if let (Some(soft), Some(core)) = (soft_body, boxes.get(body.index())) {
            e.check(
                core.mesh.is_none()
                    && soft.particle_radius < core.half_extents[0].min(core.half_extents[1]),
                "/player/appearance",
                "jelly requires a box player wider and taller than 0.12 m",
            );
        }
        Some(ControllerSpec {
            body,
            max_speed: player.max_speed,
            acceleration: player.acceleration,
            air_acceleration: player.air_acceleration,
            jump_speed: player.jump_speed,
            coyote_steps: player.coyote_steps,
            jump_buffer_steps: player.jump_buffer_steps,
            jump_release_scale: player.jump_release_scale,
            ground_normal_min_y: player.ground_normal_min_y,
            squeeze_height_scale: player.squeeze_height_scale,
            squeeze_width_scale: player.squeeze_width_scale,
            wall_normal_min_x: player.wall_normal_min_x,
            wall_slide_speed: player.wall_slide_speed,
            wall_jump_speed_x: player.wall_jump_speed_x,
            heavy_mass_scale: player.heavy_mass_scale,
            melt_height_scale: player.melt_height_scale,
            melt_width_scale: player.melt_width_scale,
            melt_speed_scale: player.melt_speed_scale,
            melt_mass_scale: player.melt_mass_scale,
            soft_body,
        })
    });
    let camera = file.camera.map(|camera| {
        e.finite(&camera.bounds_x, "/camera/bounds_x");
        e.check(
            camera.bounds_x[1] > camera.bounds_x[0],
            "/camera/bounds_x",
            "maximum X must be greater than minimum X",
        );
        e.within(camera.dead_zone_x, 0.0, 4.0, "/camera/dead_zone_x".into());
        e.check(
            !camera.follow || controller.is_some(),
            "/camera/follow",
            "camera follow requires a valid player",
        );
        CameraConfig {
            follow: camera.follow,
            bounds_x: camera.bounds_x,
            dead_zone_x: camera.dead_zone_x,
        }
    });
    let mut start_abilities = Abilities::default();
    for ability in file
        .player
        .as_ref()
        .map_or(&[][..], |p| &p.start_abilities[..])
    {
        ability.grant(&mut start_abilities);
    }
    let gameplay = file.gameplay.and_then(|gameplay| {
        e.finite(&gameplay.goal.center, "/gameplay/goal/center");
        e.positive3(
            &gameplay.goal.half_extents,
            "/gameplay/goal/half_extents".into(),
        );
        e.finite(&[gameplay.kill_y], "/gameplay/kill_y");
        e.check(
            controller.is_some(),
            "/gameplay",
            "gameplay requires a valid player",
        );
        if gameplay.pickups.len() > MAX_PICKUPS {
            e.push(
                ErrorCode::LimitExceeded,
                "/gameplay/pickups",
                format!("at most {MAX_PICKUPS} pickups"),
            );
        }
        let mut pickup_ids = Vec::new();
        let mut pickups = Vec::with_capacity(gameplay.pickups.len().min(MAX_PICKUPS));
        for (index, pickup) in gameplay.pickups.into_iter().enumerate() {
            let path = format!("/gameplay/pickups/{index}");
            e.check(
                valid_id(&pickup.id),
                format!("{path}/id"),
                "invalid identifier",
            );
            if pickup_ids.iter().any(|id| id == &pickup.id) {
                e.push(
                    ErrorCode::InvalidValue,
                    format!("{path}/id"),
                    format!("duplicate pickup id \"{}\"", pickup.id),
                );
            }
            pickup_ids.push(pickup.id.clone());
            let ability = AbilityName::parse_name(&pickup.ability);
            if ability.is_none() {
                e.push(
                    ErrorCode::InvalidValue,
                    format!("{path}/ability"),
                    format!("unknown ability \"{}\"", pickup.ability),
                );
            }
            let center_path = format!("{path}/center");
            e.finite(&pickup.center, &center_path);
            e.positive3(&pickup.half_extents, format!("{path}/half_extents"));
            if let Some(ability) = ability {
                pickups.push(Pickup {
                    id: pickup.id,
                    ability,
                    center: pickup.center,
                    half_extents: pickup.half_extents,
                });
            }
        }
        controller.map(|controller| Gameplay {
            player: controller.body,
            goal: gameplay.goal,
            kill_y: gameplay.kill_y,
            detection: gameplay.detection,
            pickups,
        })
    });

    if !e.0.is_empty() {
        return Err(e.0);
    }
    Ok(Scene {
        name: file.name,
        body_ids,
        joint_ids,
        scenario: Scenario {
            seed: file.seed,
            gravity: file.world.gravity,
            floor_half_extents: file.floor.half_extents,
            floor_friction: file.floor.friction,
            floor_restitution: file.floor.restitution,
            solver_iterations: file.world.solver_iterations,
            static_contact_frequency_hz: file.world.static_contact_frequency_hz,
            boxes,
            platforms,
            static_meshes,
            controller,
        },
        articulation: Articulation { box_locks, joints },
        gameplay,
        appearance,
        camera,
        lighting: file.lighting,
        theme: file.theme,
        start_abilities,
        body_render_meshes,
        static_render_meshes,
        body_materials,
        platform_materials,
    })
}
