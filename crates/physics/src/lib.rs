//! Fixed-step 3D rigid-body simulation in the XY gameplay plane.
//!
//! The caller owns wall-clock sampling and rendering. All distances are metres,
//! rotations are radians, and quaternion components are ordered x, y, z, w.

use rapier3d::parry::utils::PoseOpt;
use rapier3d::prelude::*;
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

mod soft_body;
pub use soft_body::{
    MAX_SOFT_PARTICLES, MIN_SOFT_PARTICLES, SoftBodySpec, SoftBodyState, SoftParticleState,
};
use soft_body::{SoftBodyRuntime, valid_soft_body};

/// Process-unique identity of each `Simulation`, preserved across `reset`.
static NEXT_SIMULATION_INSTANCE: AtomicU64 = AtomicU64::new(1);

pub const STEP_SECONDS: f64 = 1.0 / 60.0;
pub const MAX_FRAME_STEPS: u32 = 8;
pub const MIN_STEP_SECONDS: f64 = 0.0001;
pub const MAX_STEP_SECONDS: f64 = 1.0;
pub const MAX_SOLVER_ITERATIONS: usize = 128;
pub const ENGINE_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const MAX_MESH_VERTICES: usize = 65_536;
pub const MAX_MESH_TRIANGLES: usize = 131_072;
/// Maximum Euclidean magnitude (N·s) accepted by `Simulation::apply_box_impulse`.
pub const MAX_BOX_IMPULSE: f32 = 1_000.0;

/// Triangle mesh in body-local metres, e.g. imported from a Blender glTF export.
/// Triangles are counter-clockwise when seen from outside.
#[derive(Clone, Debug, PartialEq)]
pub struct MeshShape {
    pub positions: Vec<[f32; 3]>,
    pub triangles: Vec<[u32; 3]>,
}

impl MeshShape {
    /// Local axis-aligned bounds (min, max); `None` if there are no positions.
    pub fn bounds(&self) -> Option<([f32; 3], [f32; 3])> {
        let first = *self.positions.first()?;
        Some(self.positions.iter().fold((first, first), |(lo, hi), p| {
            (
                std::array::from_fn(|i| lo[i].min(p[i])),
                std::array::from_fn(|i| hi[i].max(p[i])),
            )
        }))
    }

    /// Half the size of the local bounds, per axis.
    pub fn half_extents(&self) -> Option<[f32; 3]> {
        self.bounds()
            .map(|(lo, hi)| std::array::from_fn(|i| (hi[i] - lo[i]) * 0.5))
    }

    /// Checks the limits physics enforces. Dynamic bodies use the convex hull
    /// and need positive extent on every axis; static meshes may be flat.
    pub fn check(&self, dynamic: bool) -> Result<(), &'static str> {
        let n = self.positions.len();
        if !(3..=MAX_MESH_VERTICES).contains(&n) {
            return Err("mesh needs 3 to 65536 vertices");
        }
        if !(1..=MAX_MESH_TRIANGLES).contains(&self.triangles.len()) {
            return Err("mesh needs 1 to 131072 triangles");
        }
        if !self.positions.iter().flatten().all(|x| x.is_finite()) {
            return Err("vertex positions must be finite");
        }
        if !self.triangles.iter().flatten().all(|&i| (i as usize) < n) {
            return Err("triangle index out of range");
        }
        let h = self.half_extents().unwrap_or([f32::NAN; 3]);
        if !h.iter().all(|x| x.is_finite()) {
            return Err("mesh bounds must be finite");
        }
        if dynamic && !h.iter().all(|x| *x > 0.0) {
            return Err("dynamic mesh bodies need volume on every axis");
        }
        Ok(())
    }

    fn points(&self) -> Vec<Vector> {
        self.positions.iter().map(|&p| vector(p)).collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub translation: [f32; 3],
    pub rotation: [f32; 4],
}

impl Pose {
    /// Interpolates without extrapolation. Invalid poses or alpha return `None`.
    pub fn interpolate(self, other: Self, alpha: f32) -> Option<Self> {
        let valid = |p: &Pose| {
            p.translation
                .iter()
                .chain(&p.rotation)
                .all(|x| x.is_finite())
                && p.rotation.iter().map(|x| x * x).sum::<f32>().is_finite()
                && p.rotation.iter().map(|x| x * x).sum::<f32>() > 1e-12
        };
        if !alpha.is_finite() || !valid(&self) || !valid(&other) {
            return None;
        }
        let alpha = alpha.clamp(0.0, 1.0);
        let a = Rotation::from_xyzw(
            self.rotation[0],
            self.rotation[1],
            self.rotation[2],
            self.rotation[3],
        )
        .normalize();
        let b = Rotation::from_xyzw(
            other.rotation[0],
            other.rotation[1],
            other.rotation[2],
            other.rotation[3],
        )
        .normalize();
        let rotation = a.slerp(b, alpha);
        Some(Self {
            translation: std::array::from_fn(|i| {
                self.translation[i] + (other.translation[i] - self.translation[i]) * alpha
            }),
            rotation: rotation.to_array(),
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BoxSpec {
    pub center: [f32; 3],
    pub half_extents: [f32; 3],
    pub angle_z: f32,
    pub linear_velocity: [f32; 3],
    pub angular_velocity_z: f32,
    pub mass: f32,
    pub friction: f32,
    pub restitution: f32,
    pub linear_damping: f32,
    pub angular_damping: f32,
    pub ccd: bool,
    /// Predictive contact distance in metres; zero disables soft CCD.
    pub soft_ccd_prediction: f32,
    /// Uses the convex hull of this mesh as collider instead of a cuboid. The
    /// mesh is in body-local space around `center`; `half_extents` is then
    /// replaced by the half size of its bounds.
    pub mesh: Option<Arc<MeshShape>>,
}

impl Default for BoxSpec {
    fn default() -> Self {
        Self {
            center: [0.0, 2.0, 0.0],
            half_extents: [0.5; 3],
            angle_z: 0.0,
            linear_velocity: [0.0; 3],
            angular_velocity_z: 0.0,
            mass: 1.0,
            friction: 0.5,
            restitution: 0.0,
            linear_damping: 0.0,
            angular_damping: 0.0,
            ccd: false,
            soft_ccd_prediction: 0.0,
            mesh: None,
        }
    }
}

/// Fixed (static) triangle-mesh collider, e.g. level geometry modelled in
/// Blender. The mesh is used exactly (concave shapes are allowed).
#[derive(Clone, Debug, PartialEq)]
pub struct StaticMeshSpec {
    pub center: [f32; 3],
    pub angle_z: f32,
    pub mesh: Arc<MeshShape>,
    pub friction: f32,
    pub restitution: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StaticMeshState {
    pub pose: Pose,
    pub mesh: Arc<MeshShape>,
    pub collider_handle: (u32, u32),
}

/// Fixed (static) box collider, e.g. a level platform or wall. Platforms never
/// move and are not `BoxId`s.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlatformSpec {
    pub center: [f32; 3],
    pub half_extents: [f32; 3],
    pub angle_z: f32,
    pub friction: f32,
    pub restitution: f32,
    /// Allows a melted (`liquid`) player to pass through this platform.
    pub permeable: bool,
}

impl Default for PlatformSpec {
    fn default() -> Self {
        Self {
            center: [0.0, 1.0, 0.0],
            half_extents: [1.0, 0.25, 0.5],
            angle_z: 0.0,
            friction: 0.5,
            restitution: 0.0,
            permeable: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlatformState {
    pub pose: Pose,
    pub half_extents: [f32; 3],
    pub collider_handle: (u32, u32),
    pub permeable: bool,
}

/// Gameplay controller for one dynamic box (the player). It is applied at the
/// start of every fixed step, so its behaviour does not depend on frame rate.
///
/// Horizontal velocity moves toward `move_x * max_speed` by at most
/// `acceleration * dt` (grounded) or `air_acceleration * dt` (airborne) per
/// step. Contacts and impulses still act on the body, so it can push and be
/// pushed. Contact friction acts after the control update, so on ground the
/// steady speed is about `mu * g * dt` below `max_speed` (measured 4.918 m/s
/// for 5 m/s, mu 0.5, 60 Hz). Optional coyote time, jump buffering and variable
/// jump height are disabled by default. The controlled box gets X/Y/Z rotation
/// locked so it does not tumble.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ControllerSpec {
    pub body: BoxId,
    pub max_speed: f32,
    pub acceleration: f32,
    pub air_acceleration: f32,
    pub jump_speed: f32,
    /// Extra fixed steps after leaving support in which a jump can still fire.
    pub coyote_steps: u32,
    /// Fixed steps for which a jump press is remembered before landing.
    pub jump_buffer_steps: u32,
    /// Multiplier applied to upward velocity when jump is released.
    pub jump_release_scale: f32,
    /// Minimum Y component of a support contact normal to count as ground.
    pub ground_normal_min_y: f32,
    /// Collider height multiplier while squeezed, in `0.2..=1.0`.
    pub squeeze_height_scale: f32,
    /// Collider width (X) multiplier while squeezed, in `1.0..=2.0`.
    pub squeeze_width_scale: f32,
    /// Minimum |X| of a contact normal to count as a wall for `stick`.
    pub wall_normal_min_x: f32,
    /// Maximum downward speed (m/s) while clinging to a wall.
    pub wall_slide_speed: f32,
    /// Horizontal speed (m/s) away from the wall given by a wall jump.
    pub wall_jump_speed_x: f32,
    /// Mass multiplier while `heavy` is active, in `1.0..=20.0`.
    pub heavy_mass_scale: f32,
    /// Collider height multiplier while melted (`liquid`), in `0.15..=1.0`.
    pub melt_height_scale: f32,
    /// Collider width (X) multiplier while melted (`liquid`), in `0.5..=2.0`.
    pub melt_width_scale: f32,
    /// Maximum horizontal speed multiplier while melted (`liquid`), in `0.1..=1.0`.
    pub melt_speed_scale: f32,
    /// Mass multiplier while melted (`liquid`), in `0.01..=1.0`.
    pub melt_mass_scale: f32,
    /// Optional Rapier skin of particles around the controlled cuboid.
    pub soft_body: Option<SoftBodySpec>,
}

impl Default for ControllerSpec {
    fn default() -> Self {
        Self {
            body: BoxId(0),
            max_speed: 5.0,
            acceleration: 40.0,
            air_acceleration: 15.0,
            jump_speed: 6.0,
            coyote_steps: 0,
            jump_buffer_steps: 0,
            jump_release_scale: 1.0,
            ground_normal_min_y: 0.7,
            squeeze_height_scale: 0.5,
            squeeze_width_scale: 1.3,
            wall_normal_min_x: 0.7,
            wall_slide_speed: 1.0,
            wall_jump_speed_x: 4.0,
            heavy_mass_scale: 4.0,
            melt_height_scale: 0.25,
            melt_width_scale: 1.0,
            melt_speed_scale: 0.65,
            melt_mass_scale: 0.1,
            soft_body: None,
        }
    }
}

/// Runtime input for the controller; reset restores the neutral input.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ControlInput {
    /// Clamped to [-1, 1]; non-finite values are rejected.
    pub move_x: f32,
    /// Held state; a jump fires on the press edge only.
    pub jump: bool,
    /// Held state; shrinks the player while the `squeeze` ability is granted.
    pub squeeze: bool,
    /// Held state; multiplies the player's mass while `heavy` is granted.
    pub heavy: bool,
    /// Held state; liquefies the player while the `melt` ability is granted.
    pub melt: bool,
}

/// Abilities granted to the controlled player. They change physics only
/// through the controller, at the start of each fixed step, and survive
/// `reset` like other explicit settings. All are off by default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Abilities {
    /// Holding `ControlInput::squeeze` shrinks the collider to pass low gaps.
    pub squeeze: bool,
    /// Pushing into a wall while airborne clings to it; jump pushes off.
    pub stick: bool,
    /// Holding `ControlInput::heavy` multiplies the player's mass.
    pub heavy: bool,
    /// Holding `ControlInput::melt` liquefies the player to pass grates and ultra-low gaps.
    pub melt: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ControllerState {
    pub spec: ControllerSpec,
    pub input: ControlInput,
    /// Ground support observed in the contacts of the last fixed step.
    pub grounded: bool,
    /// Jumps fired since construction or the last reset (wall jumps included).
    pub jumps: u64,
    pub abilities: Abilities,
    /// The collider currently has its squeezed size.
    pub squeezed: bool,
    /// The player clung to a wall in the last fixed step.
    pub clinging: bool,
    /// The heavy mass is currently applied.
    pub heavy: bool,
    /// The player is currently melted (`liquid`).
    pub liquid: bool,
}

/// Maximum contact separation (m) still accepted as ground support; filters
/// Rapier's predictive contacts.
pub const GROUND_CONTACT_TOLERANCE: f32 = 0.02;

/// Reset reconstructs exactly this scenario, in the supplied box order.
/// `seed` is an opaque scenario identifier; no random generation is implicit.
#[derive(Clone, Debug, PartialEq)]
pub struct Scenario {
    pub seed: u64,
    pub gravity: [f32; 3],
    pub floor_half_extents: [f32; 3],
    pub floor_friction: f32,
    pub floor_restitution: f32,
    pub solver_iterations: usize,
    /// Optional natural frequency in Hz for contacts with fixed bodies.
    pub static_contact_frequency_hz: Option<f32>,
    pub boxes: Vec<BoxSpec>,
    pub platforms: Vec<PlatformSpec>,
    pub static_meshes: Vec<StaticMeshSpec>,
    /// Must reference a scenario box (not a runtime-added one).
    pub controller: Option<ControllerSpec>,
}

impl Default for Scenario {
    fn default() -> Self {
        Self {
            seed: 0,
            gravity: [0.0, -9.81, 0.0],
            floor_half_extents: [20.0, 0.5, 20.0],
            floor_friction: 0.5,
            floor_restitution: 0.0,
            solver_iterations: 8,
            static_contact_frequency_hz: None,
            boxes: vec![BoxSpec::default()],
            platforms: Vec::new(),
            static_meshes: Vec::new(),
            controller: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BoxId(usize);

impl BoxId {
    /// Boxes are numbered densely in insertion order: scenario boxes first,
    /// then runtime-added boxes. Unknown indices are rejected with `UnknownBox`.
    pub const fn from_index(index: usize) -> Self {
        Self(index)
    }
    pub const fn index(self) -> usize {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoxState {
    pub previous_pose: Pose,
    pub pose: Pose,
    pub linear_velocity: [f32; 3],
    pub angular_velocity: [f32; 3],
    /// Finite difference of linear velocity over the last fixed step.
    pub linear_acceleration: [f32; 3],
    pub angular_acceleration: [f32; 3],
    pub sleeping: bool,
    pub enabled: bool,
    pub center_of_mass: [f32; 3],
    pub half_extents: [f32; 3],
    pub collider_handle: (u32, u32),
    /// World-space AABB lower Y, suitable for measuring floor penetration.
    pub bottom_y: f32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PhysicsError {
    InvalidConfiguration,
    InvalidElapsed,
    UnknownBox,
    NotPaused,
    InvalidJoint,
    /// Sticky until reset, including a quarantine subsequently rolled back by Rapier.
    InvalidState {
        step: u64,
        quarantined_bodies: usize,
        quarantined_colliders: usize,
        quarantined_soft_bodies: usize,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoxProperties {
    pub friction: f32,
    pub restitution: f32,
    pub linear_damping: f32,
    pub angular_damping: f32,
    pub ccd: bool,
}

/// `true` locks the corresponding world-space axis.
///
/// The default locks Z translation, which makes impulse joints unstable in
/// measured runs (anchor separation up to 1.466 m and 345 m/s within 300
/// steps for a two-link chain); see `JointSpec` and the crate README.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AxisLocks {
    pub translation: [bool; 3],
    pub rotation: [bool; 3],
}

impl Default for AxisLocks {
    fn default() -> Self {
        Self {
            translation: [false, false, true],
            rotation: [true, true, false],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FloorProperties {
    pub half_extents: [f32; 3],
    pub friction: f32,
    pub restitution: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FloorState {
    pub pose: Pose,
    pub properties: FloorProperties,
    pub collider_handle: (u32, u32),
}

/// One Rapier manifold contact, with actual surface points in world space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DebugContact {
    pub collider1: (u32, u32),
    pub collider2: (u32, u32),
    pub normal: [f32; 3],
    pub point1: [f32; 3],
    pub point2: [f32; 3],
    pub signed_distance: f32,
}

/// Minimum length accepted for a revolute axis before normalization.
pub const MIN_JOINT_AXIS_LENGTH: f32 = 1e-6;

/// Joint endpoint. `World` is a fixed frame at the origin with identity rotation,
/// independent of the floor, so anchors and axes on it are in world space.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum JointBody {
    World,
    Box(BoxId),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum JointKind {
    /// One free rotation about `local_axis1` (in body1's frame) aligned with
    /// `local_axis2` (in body2's frame). Axes are normalized; their tangent
    /// frames are completed deterministically by Rapier.
    Revolute {
        local_axis1: [f32; 3],
        local_axis2: [f32; 3],
    },
    /// Shared anchor point with free relative rotation; body axis locks still apply.
    Spherical,
}

/// Rapier impulse joint between two distinct endpoints, with anchors in
/// each endpoint's local frame. Limits and motors are not exposed.
///
/// **Known limit:** joined boxes that keep the default Z-translation lock
/// (`AxisLocks::default`) were measured to diverge (two-link chain: 1.466 m
/// anchor separation and 345 m/s within 300 steps; a single box hung from
/// `World`: 40.7 mm in 1,200 steps). Unlocking translation and locking only
/// X/Y rotation kept the same chain within 0.28 mm over 1,200 steps. This is
/// not rejected because other combinations were not measured and locks can
/// change after creation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JointSpec {
    pub body1: JointBody,
    pub body2: JointBody,
    pub local_anchor1: [f32; 3],
    pub local_anchor2: [f32; 3],
    pub kind: JointKind,
    /// Whether colliders of the two joined bodies may still collide.
    pub contacts_enabled: bool,
}

/// Valid only for the simulation instance and reset epoch that created it;
/// ids from another `Simulation` are rejected even when handles coincide.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct JointId {
    instance: u64,
    handle: ImpulseJointHandle,
    epoch: u64,
}

/// Construction-time articulation reproduced by every reset: box axis locks
/// are applied in order, then joints are inserted in order. Box ids refer to
/// the scenario's boxes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Articulation {
    pub box_locks: Vec<(BoxId, AxisLocks)>,
    pub joints: Vec<JointSpec>,
}

/// Joint anchors transformed into world space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DebugJoint {
    pub anchor1: [f32; 3],
    pub anchor2: [f32; 3],
}

#[derive(Clone, Debug, PartialEq)]
pub struct Diagnostics {
    pub steps: u64,
    pub simulated_seconds: f64,
    pub timestep_seconds: f64,
    pub solver_iterations: usize,
    pub accumulator_seconds: f64,
    pub discarded_seconds: f64,
    pub bodies: usize,
    pub colliders: usize,
    pub active_contacts: usize,
    /// Number of distinct persistent islands assigned to dynamic bodies.
    pub islands: usize,
    pub fault: Option<PhysicsError>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameResult {
    pub steps: u32,
    pub alpha: f32,
    pub discarded_seconds: f64,
}

struct BoxEntry {
    body: RigidBodyHandle,
    collider: ColliderHandle,
    previous_pose: Pose,
    linear_acceleration: Vector,
    angular_acceleration: Vector,
    half_extents: [f32; 3],
    locks: AxisLocks,
    mesh: Option<Arc<MeshShape>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BodyShape {
    Normal,
    Squeezed,
    Liquid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MassMode {
    Normal,
    Heavy,
    Liquid,
}

struct ControllerRuntime {
    spec: ControllerSpec,
    input: ControlInput,
    jump_was_held: bool,
    steps_since_grounded: u32,
    buffered_jump: u32,
    jumped_since_grounded: bool,
    grounded: bool,
    jumps: u64,
    abilities: Abilities,
    shape: BodyShape,
    clinging: bool,
    mass_mode: MassMode,
}

/// Separation (m) removed from each half-extent of the clearance probe used
/// before un-squeezing, so resting contacts do not block expansion.
const SQUEEZE_CLEARANCE_MARGIN: f32 = GROUND_CONTACT_TOLERANCE;

pub struct Simulation {
    scenario: Scenario,
    articulation: Articulation,
    world: PhysicsWorld,
    boxes: Vec<BoxEntry>,
    /// Lazily created fixed body without collider for `JointBody::World`.
    world_anchor: Option<RigidBodyHandle>,
    /// Live joints in insertion order.
    joints: Vec<(ImpulseJointHandle, JointSpec)>,
    instance: u64,
    epoch: u64,
    floor_body: RigidBodyHandle,
    floor_collider: ColliderHandle,
    floor_half_extents: [f32; 3],
    platforms: Vec<(RigidBodyHandle, ColliderHandle, [f32; 3], bool)>,
    static_meshes: Vec<(RigidBodyHandle, ColliderHandle, Arc<MeshShape>)>,
    controller: Option<ControllerRuntime>,
    soft_body: Option<SoftBodyRuntime>,
    steps: u64,
    simulated_seconds: f64,
    timestep_seconds: f64,
    accumulator: f64,
    discarded: f64,
    paused: bool,
    fault: Option<PhysicsError>,
    contacts_valid: bool,
    pending_impulses: Vec<(BoxId, [f32; 3])>,
}

fn vector(v: [f32; 3]) -> Vector {
    Vector::new(v[0], v[1], v[2])
}

fn pose(body: &RigidBody) -> Pose {
    Pose {
        translation: body.translation().to_array(),
        rotation: body.rotation().to_array(),
    }
}

fn valid_box(b: &BoxSpec) -> bool {
    b.center
        .iter()
        .chain(&b.linear_velocity)
        .all(|x| x.is_finite())
        && b.mesh.as_ref().map_or(
            b.half_extents.iter().all(|x| x.is_finite() && *x > 0.0),
            |m| m.check(true).is_ok(),
        )
        && b.linear_velocity[2] == 0.0
        && b.angle_z.is_finite()
        && b.angular_velocity_z.is_finite()
        && b.mass.is_finite()
        && b.mass > 0.0
        && b.friction.is_finite()
        && b.friction >= 0.0
        && b.restitution.is_finite()
        && (0.0..=1.0).contains(&b.restitution)
        && b.linear_damping.is_finite()
        && b.linear_damping >= 0.0
        && b.angular_damping.is_finite()
        && b.angular_damping >= 0.0
        && b.soft_ccd_prediction.is_finite()
        && b.soft_ccd_prediction >= 0.0
}

fn valid_platform(p: &PlatformSpec) -> bool {
    p.center.iter().all(|x| x.is_finite())
        && p.half_extents.iter().all(|x| x.is_finite() && *x > 0.0)
        && p.angle_z.is_finite()
        && p.friction.is_finite()
        && p.friction >= 0.0
        && p.restitution.is_finite()
        && (0.0..=1.0).contains(&p.restitution)
}

fn valid_static_mesh(m: &StaticMeshSpec) -> bool {
    m.center.iter().all(|x| x.is_finite())
        && m.angle_z.is_finite()
        && m.mesh.check(false).is_ok()
        && m.friction.is_finite()
        && m.friction >= 0.0
        && m.restitution.is_finite()
        && (0.0..=1.0).contains(&m.restitution)
}

fn valid_controller(c: &ControllerSpec, boxes: &[BoxSpec]) -> bool {
    c.body.0 < boxes.len()
        && [
            c.max_speed,
            c.acceleration,
            c.air_acceleration,
            c.jump_speed,
        ]
        .iter()
        .all(|x| x.is_finite() && *x >= 0.0)
        && c.jump_release_scale.is_finite()
        && (0.0..=1.0).contains(&c.jump_release_scale)
        && c.ground_normal_min_y.is_finite()
        && (0.0..=1.0).contains(&c.ground_normal_min_y)
        && (0.2..=1.0).contains(&c.squeeze_height_scale)
        && (1.0..=2.0).contains(&c.squeeze_width_scale)
        && (0.0..=1.0).contains(&c.wall_normal_min_x)
        && [c.wall_slide_speed, c.wall_jump_speed_x]
            .iter()
            .all(|x| x.is_finite() && *x >= 0.0)
        && (1.0..=20.0).contains(&c.heavy_mass_scale)
        && (0.15..=1.0).contains(&c.melt_height_scale)
        && (0.5..=2.0).contains(&c.melt_width_scale)
        && (0.1..=1.0).contains(&c.melt_speed_scale)
        && (0.01..=1.0).contains(&c.melt_mass_scale)
        && c.soft_body.as_ref().is_none_or(|s| {
            boxes[c.body.0].mesh.is_none() && valid_soft_body(s, boxes[c.body.0].half_extents)
        })
}

impl Simulation {
    pub fn new(scenario: Scenario) -> Result<Self, PhysicsError> {
        if !scenario.gravity.iter().all(|x| x.is_finite())
            || !scenario
                .floor_half_extents
                .iter()
                .all(|x| x.is_finite() && *x > 0.0)
            || !scenario.floor_friction.is_finite()
            || scenario.floor_friction < 0.0
            || !scenario.floor_restitution.is_finite()
            || !(0.0..=1.0).contains(&scenario.floor_restitution)
            || !(1..=MAX_SOLVER_ITERATIONS).contains(&scenario.solver_iterations)
            || scenario
                .static_contact_frequency_hz
                .is_some_and(|hz| !hz.is_finite() || hz <= 0.0)
            || !scenario.boxes.iter().all(valid_box)
            || !scenario.platforms.iter().all(valid_platform)
            || !scenario.static_meshes.iter().all(valid_static_mesh)
            || !scenario
                .controller
                .as_ref()
                .is_none_or(|c| valid_controller(c, &scenario.boxes))
        {
            return Err(PhysicsError::InvalidConfiguration);
        }
        let mut world = PhysicsWorld::new();
        world.gravity = vector(scenario.gravity);
        world.integration_parameters.dt = STEP_SECONDS as f32;
        world.integration_parameters.num_solver_iterations = scenario.solver_iterations;
        if let Some(hz) = scenario.static_contact_frequency_hz {
            world
                .integration_parameters
                .static_contact_softness
                .natural_frequency = hz;
        }
        let [x, y, z] = scenario.floor_half_extents;
        let (floor_body, floor_collider) = world.insert(
            RigidBodyBuilder::fixed().translation(Vector::new(0.0, -y, 0.0)),
            ColliderBuilder::cuboid(x, y, z)
                .friction(scenario.floor_friction)
                .restitution(scenario.floor_restitution),
        );
        let platforms = scenario
            .platforms
            .iter()
            .map(|p| {
                let [x, y, z] = p.half_extents;
                let mut collider = ColliderBuilder::cuboid(x, y, z)
                    .friction(p.friction)
                    .restitution(p.restitution);
                if p.permeable {
                    collider = collider.collision_groups(InteractionGroups::new(
                        soft_body::GRATE_GROUP,
                        Group::ALL,
                        InteractionTestMode::And,
                    ));
                }
                let (body, collider) = world.insert(
                    RigidBodyBuilder::fixed()
                        .translation(vector(p.center))
                        .rotation(Vector::Z * p.angle_z),
                    collider,
                );
                (body, collider, p.half_extents, p.permeable)
            })
            .collect();
        let mut static_meshes = Vec::with_capacity(scenario.static_meshes.len());
        for m in &scenario.static_meshes {
            let collider = ColliderBuilder::trimesh(m.mesh.points(), m.mesh.triangles.clone())
                .map_err(|_| PhysicsError::InvalidConfiguration)?
                .friction(m.friction)
                .restitution(m.restitution);
            let (body, collider) = world.insert(
                RigidBodyBuilder::fixed()
                    .translation(vector(m.center))
                    .rotation(Vector::Z * m.angle_z),
                collider,
            );
            static_meshes.push((body, collider, m.mesh.clone()));
        }
        let mut sim = Self {
            platforms,
            static_meshes,
            controller: None,
            soft_body: None,
            floor_half_extents: scenario.floor_half_extents,
            scenario,
            articulation: Articulation::default(),
            world,
            boxes: Vec::new(),
            world_anchor: None,
            joints: Vec::new(),
            instance: NEXT_SIMULATION_INSTANCE.fetch_add(1, Ordering::Relaxed),
            epoch: 0,
            floor_body,
            floor_collider,
            steps: 0,
            simulated_seconds: 0.0,
            timestep_seconds: STEP_SECONDS,
            accumulator: 0.0,
            discarded: 0.0,
            paused: false,
            fault: None,
            contacts_valid: false,
            pending_impulses: Vec::new(),
        };
        for b in sim.scenario.boxes.clone() {
            sim.add_box(b)?;
        }
        if let Some(spec) = sim.scenario.controller {
            let locks = AxisLocks {
                rotation: [true; 3],
                ..AxisLocks::default()
            };
            sim.set_box_locks(spec.body, locks)?;
            sim.controller = Some(ControllerRuntime {
                spec,
                input: ControlInput::default(),
                jump_was_held: false,
                steps_since_grounded: 0,
                buffered_jump: 0,
                jumped_since_grounded: false,
                grounded: false,
                jumps: 0,
                abilities: Abilities::default(),
                shape: BodyShape::Normal,
                clinging: false,
                mass_mode: MassMode::Normal,
            });
            if let Some(soft) = spec.soft_body {
                let entry = &sim.boxes[spec.body.0];
                sim.soft_body = Some(SoftBodyRuntime::build(
                    &mut sim.world,
                    soft,
                    entry.body,
                    entry.collider,
                    entry.half_extents,
                ));
            }
        }
        Ok(sim)
    }

    /// Static platforms in scenario order.
    pub fn platform_states(&self) -> Vec<PlatformState> {
        self.platforms
            .iter()
            .map(|&(body, collider, half_extents, permeable)| PlatformState {
                pose: pose(&self.world.bodies[body]),
                half_extents,
                collider_handle: collider.into_raw_parts(),
                permeable,
            })
            .collect()
    }

    /// Static triangle meshes in scenario order.
    pub fn static_mesh_states(&self) -> Vec<StaticMeshState> {
        self.static_meshes
            .iter()
            .map(|(body, collider, mesh)| StaticMeshState {
                pose: pose(&self.world.bodies[*body]),
                mesh: mesh.clone(),
                collider_handle: collider.into_raw_parts(),
            })
            .collect()
    }

    /// The source mesh of a mesh body (its collider is the convex hull), or
    /// `None` for a cuboid.
    pub fn box_mesh(&self, id: BoxId) -> Result<Option<Arc<MeshShape>>, PhysicsError> {
        Ok(self
            .boxes
            .get(id.0)
            .ok_or(PhysicsError::UnknownBox)?
            .mesh
            .clone())
    }

    pub fn controller_state(&self) -> Option<ControllerState> {
        self.controller.as_ref().map(|c| ControllerState {
            spec: c.spec,
            input: c.input,
            grounded: c.grounded,
            jumps: c.jumps,
            abilities: c.abilities,
            squeezed: c.shape == BodyShape::Squeezed,
            clinging: c.clinging,
            heavy: c.mass_mode == MassMode::Heavy,
            liquid: c.shape == BodyShape::Liquid,
        })
    }

    /// Grants or revokes player abilities. They take effect at the next fixed
    /// step and are kept by `reset`. Without a controller returns
    /// `InvalidConfiguration`.
    pub fn set_abilities(&mut self, abilities: Abilities) -> Result<(), PhysicsError> {
        if let Some(e) = &self.fault {
            return Err(e.clone());
        }
        self.controller
            .as_mut()
            .ok_or(PhysicsError::InvalidConfiguration)?
            .abilities = abilities;
        Ok(())
    }

    /// Abilities currently granted, or `None` without a controller.
    pub fn abilities(&self) -> Option<Abilities> {
        self.controller.as_ref().map(|c| c.abilities)
    }

    /// Stores the input applied at every subsequent fixed step. Without a
    /// controller returns `InvalidConfiguration`.
    pub fn set_control_input(&mut self, input: ControlInput) -> Result<(), PhysicsError> {
        if let Some(e) = &self.fault {
            return Err(e.clone());
        }
        if !input.move_x.is_finite() {
            return Err(PhysicsError::InvalidConfiguration);
        }
        let c = self
            .controller
            .as_mut()
            .ok_or(PhysicsError::InvalidConfiguration)?;
        let move_x = input.move_x.clamp(-1.0, 1.0);
        c.input = ControlInput { move_x, ..input };
        Ok(())
    }

    fn is_grounded(&self, spec: &ControllerSpec) -> bool {
        let collider = self.boxes[spec.body.0].collider;
        self.world.contact_pairs_with(collider).any(|pair| {
            let sign = if pair.collider1 == collider {
                -1.0
            } else {
                1.0
            };
            pair.manifolds().iter().any(|m| {
                sign * m.data.normal.y >= spec.ground_normal_min_y
                    && m.contacts()
                        .iter()
                        .any(|c| c.dist <= GROUND_CONTACT_TOLERANCE)
            })
        })
    }

    /// X component, pointing toward the player, of a touching wall contact
    /// normal with `|x| >= wall_normal_min_x`, or `None`.
    fn wall_normal_x(&self, spec: &ControllerSpec) -> Option<f32> {
        let collider = self.boxes[spec.body.0].collider;
        self.world.contact_pairs_with(collider).find_map(|pair| {
            let sign = if pair.collider1 == collider {
                -1.0
            } else {
                1.0
            };
            pair.manifolds().iter().find_map(|m| {
                let x = sign * m.data.normal.x;
                (x.abs() >= spec.wall_normal_min_x
                    && m.contacts()
                        .iter()
                        .any(|c| c.dist <= GROUND_CONTACT_TOLERANCE))
                .then_some(x)
            })
        })
    }

    fn shape_extents(full: [f32; 3], spec: &ControllerSpec, shape: BodyShape) -> [f32; 3] {
        match shape {
            BodyShape::Normal => full,
            BodyShape::Squeezed => [
                full[0] * spec.squeeze_width_scale,
                full[1] * spec.squeeze_height_scale,
                full[2],
            ],
            BodyShape::Liquid => [
                full[0] * spec.melt_width_scale,
                full[1] * spec.melt_height_scale,
                full[2],
            ],
        }
    }

    /// Swaps the player's cuboid among normal, squeezed and liquid sizes,
    /// keeping its bottom face at the same height and its velocity unchanged.
    /// Expanding or exiting liquid only happens when the target box fits
    /// (including clearance from permeable grates).
    fn update_body_shape(
        &mut self,
        spec: &ControllerSpec,
        want_liquid: bool,
        want_squeeze: bool,
        current: BodyShape,
    ) -> BodyShape {
        let target = if want_liquid {
            BodyShape::Liquid
        } else if want_squeeze {
            BodyShape::Squeezed
        } else {
            BodyShape::Normal
        };
        let index = spec.body.0;
        if target == current || self.boxes[index].mesh.is_some() {
            return current;
        }
        let full = self.scenario.boxes[index].half_extents;
        let current_extents = Self::shape_extents(full, spec, current);
        let target_extents = Self::shape_extents(full, spec, target);
        let dy = target_extents[1] - current_extents[1];
        let entry = &self.boxes[index];
        let mut position = *self.world.bodies[entry.body].position();
        position.translation.y += dy;
        let need_probe = current == BodyShape::Liquid
            || target == BodyShape::Normal
            || (target == BodyShape::Liquid
                && (target_extents[0] > current_extents[0]
                    || target_extents[1] > current_extents[1]));
        if need_probe {
            let probe = Cuboid::new(Vector::new(
                (target_extents[0] - SQUEEZE_CLEARANCE_MARGIN).max(SQUEEZE_CLEARANCE_MARGIN),
                (target_extents[1] - SQUEEZE_CLEARANCE_MARGIN).max(SQUEEZE_CLEARANCE_MARGIN),
                (target_extents[2] - SQUEEZE_CLEARANCE_MARGIN).max(SQUEEZE_CLEARANCE_MARGIN),
            ));
            let filter = QueryFilter::default()
                .exclude_rigid_body(entry.body)
                .groups(soft_body::without_particles());
            if self
                .world
                .intersect_shape(position, &probe, filter)
                .next()
                .is_some()
            {
                return current;
            }
        }
        let (body, collider) = (entry.body, entry.collider);
        self.world.colliders[collider].set_shape(SharedShape::cuboid(
            target_extents[0],
            target_extents[1],
            target_extents[2],
        ));
        if (target == BodyShape::Liquid) != (current == BodyShape::Liquid) {
            self.world.colliders[collider].set_collision_groups(soft_body::core_groups(
                self.soft_body.is_some(),
                target == BodyShape::Liquid,
            ));
        }
        self.world.bodies[body].set_position(position, true);
        self.boxes[index].half_extents = target_extents;
        // The bottom face does not move, so last step's contacts still describe
        // ground and walls for this step's controller.
        target
    }

    fn apply_controller(&mut self) {
        let Some(c) = self.controller.as_ref() else {
            return;
        };
        let spec = c.spec;
        let (abilities, input, was_shape, was_mass_mode) =
            (c.abilities, c.input, c.shape, c.mass_mode);
        let want_liquid = abilities.melt && input.melt;
        let want_squeeze = !want_liquid && abilities.squeeze && input.squeeze;
        let shape = self.update_body_shape(&spec, want_liquid, want_squeeze, was_shape);
        let liquid = shape == BodyShape::Liquid;
        let heavy = !liquid && abilities.heavy && input.heavy;
        let mass_mode = if liquid {
            MassMode::Liquid
        } else if heavy {
            MassMode::Heavy
        } else {
            MassMode::Normal
        };
        if mass_mode != was_mass_mode {
            let base = self.scenario.boxes[spec.body.0].mass;
            let mass = match mass_mode {
                MassMode::Normal => base,
                MassMode::Heavy => base * spec.heavy_mass_scale,
                MassMode::Liquid => base * spec.melt_mass_scale,
            };
            let entry = &self.boxes[spec.body.0];
            self.world.colliders[entry.collider].set_mass(mass);
            self.world.bodies[entry.body].wake_up(true);
        }
        let grounded = self.contacts_valid && self.is_grounded(&spec);
        let wall_x = (!liquid && abilities.stick && !grounded && self.contacts_valid)
            .then(|| self.wall_normal_x(&spec))
            .flatten()
            // The wall lies opposite its normal; cling only when pushing into it.
            .filter(|x| input.move_x * -x.signum() > 0.0);
        let c = self.controller.as_mut().expect("checked above");
        c.shape = shape;
        c.mass_mode = mass_mode;
        c.clinging = wall_x.is_some();
        c.grounded = grounded;
        let jump_pressed = c.input.jump && !c.jump_was_held;
        let jump_released = !c.input.jump && c.jump_was_held;
        c.jump_was_held = c.input.jump;
        if jump_pressed && !liquid {
            c.buffered_jump = spec.jump_buffer_steps.saturating_add(1);
        }
        if grounded {
            c.steps_since_grounded = 0;
            c.jumped_since_grounded = false;
        } else {
            c.steps_since_grounded = c.steps_since_grounded.saturating_add(1);
        }
        let jump = !liquid
            && c.buffered_jump > 0
            && !c.jumped_since_grounded
            && (grounded || c.steps_since_grounded <= spec.coyote_steps);
        let wall_jump = !liquid && !jump && c.buffered_jump > 0 && wall_x.is_some();
        if liquid {
            c.buffered_jump = 0;
        } else if jump || wall_jump {
            c.buffered_jump = 0;
            c.jumped_since_grounded = true;
        } else {
            c.buffered_jump = c.buffered_jump.saturating_sub(1);
        }
        if jump || wall_jump {
            c.jumps += 1;
        }
        let input = c.input;
        let dt = self.world.integration_parameters.dt;
        let body = &mut self.world.bodies[self.boxes[spec.body.0].body];
        let mut v = body.linvel();
        let max_speed = if liquid {
            spec.max_speed * spec.melt_speed_scale
        } else {
            spec.max_speed
        };
        let target = input.move_x * max_speed;
        let rate = if grounded {
            spec.acceleration
        } else {
            spec.air_acceleration
        };
        let max_dv = rate * dt;
        v.x += (target - v.x).clamp(-max_dv, max_dv);
        if jump {
            v.y = v.y.max(spec.jump_speed);
        } else if !liquid && jump_released && v.y > 0.0 && spec.jump_release_scale != 1.0 {
            v.y *= spec.jump_release_scale;
        }
        if let Some(x) = wall_x {
            if wall_jump {
                v.x = x.signum() * spec.wall_jump_speed_x;
                v.y = v.y.max(spec.jump_speed);
            } else {
                v.y = v.y.max(-spec.wall_slide_speed);
            }
        }
        if v != body.linvel() {
            body.set_linvel(v, true);
        }
    }

    /// Builds the scenario, then applies the articulation; any invalid entry
    /// rejects the whole construction. Reset reproduces both.
    pub fn with_articulation(
        scenario: Scenario,
        articulation: Articulation,
    ) -> Result<Self, PhysicsError> {
        let mut sim = Self::new(scenario)?;
        for &(id, locks) in &articulation.box_locks {
            sim.set_box_locks(id, locks)?;
        }
        if let Some(controller) = sim.scenario.controller {
            let mut locks = sim.box_locks(controller.body)?;
            locks.rotation = [true; 3];
            sim.set_box_locks(controller.body, locks)?;
        }
        for spec in &articulation.joints {
            sim.add_joint(*spec)?;
        }
        sim.articulation = articulation;
        Ok(sim)
    }

    pub fn scenario(&self) -> &Scenario {
        &self.scenario
    }
    pub fn articulation(&self) -> &Articulation {
        &self.articulation
    }
    pub fn box_ids(&self) -> impl Iterator<Item = BoxId> + '_ {
        (0..self.boxes.len()).map(BoxId)
    }
    pub fn is_paused(&self) -> bool {
        self.paused
    }
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    pub fn timestep_seconds(&self) -> f64 {
        self.timestep_seconds
    }

    pub fn solver_iterations(&self) -> usize {
        self.world.integration_parameters.num_solver_iterations
    }

    pub fn gravity(&self) -> [f32; 3] {
        self.world.gravity.to_array()
    }

    /// Changes subsequent steps only. Accumulated wall time is retained.
    pub fn set_timestep(&mut self, seconds: f64) -> Result<(), PhysicsError> {
        if let Some(e) = &self.fault {
            return Err(e.clone());
        }
        if !seconds.is_finite() || !(MIN_STEP_SECONDS..=MAX_STEP_SECONDS).contains(&seconds) {
            return Err(PhysicsError::InvalidConfiguration);
        }
        if seconds == self.timestep_seconds {
            return Ok(());
        }
        self.timestep_seconds = seconds;
        self.world.integration_parameters.dt = seconds as f32;
        self.world.integration_parameters.min_ccd_dt = seconds as f32 / 100.0;
        // Avoid interpolating across a pose interval with a different duration.
        for entry in &mut self.boxes {
            entry.previous_pose = pose(&self.world.bodies[entry.body]);
        }
        Ok(())
    }

    pub fn set_solver_iterations(&mut self, iterations: usize) -> Result<(), PhysicsError> {
        if let Some(e) = &self.fault {
            return Err(e.clone());
        }
        if !(1..=MAX_SOLVER_ITERATIONS).contains(&iterations) {
            return Err(PhysicsError::InvalidConfiguration);
        }
        self.world.integration_parameters.num_solver_iterations = iterations;
        for entry in &self.boxes {
            self.world.bodies[entry.body].wake_up(true);
        }
        Ok(())
    }

    pub fn floor_state(&self) -> FloorState {
        let collider = &self.world.colliders[self.floor_collider];
        FloorState {
            pose: pose(&self.world.bodies[self.floor_body]),
            properties: FloorProperties {
                half_extents: self.floor_half_extents,
                friction: collider.friction(),
                restitution: collider.restitution(),
            },
            collider_handle: self.floor_collider.into_raw_parts(),
        }
    }

    /// Resizes the floor while retaining its top at Y=0, and changes its material.
    pub fn set_floor_properties(&mut self, p: FloorProperties) -> Result<(), PhysicsError> {
        if let Some(e) = &self.fault {
            return Err(e.clone());
        }
        if !p.half_extents.iter().all(|v| v.is_finite() && *v > 0.0)
            || !p.friction.is_finite()
            || p.friction < 0.0
            || !p.restitution.is_finite()
            || !(0.0..=1.0).contains(&p.restitution)
        {
            return Err(PhysicsError::InvalidConfiguration);
        }
        if p.half_extents != self.floor_half_extents {
            let [x, y, z] = p.half_extents;
            self.world.bodies[self.floor_body].set_translation(Vector::new(0.0, -y, 0.0), false);
            self.world.colliders[self.floor_collider].set_shape(SharedShape::cuboid(x, y, z));
            self.floor_half_extents = p.half_extents;
        }
        let collider = &mut self.world.colliders[self.floor_collider];
        collider.set_friction(p.friction);
        collider.set_restitution(p.restitution);
        for entry in &self.boxes {
            self.world.bodies[entry.body].wake_up(true);
        }
        self.contacts_valid = false;
        Ok(())
    }

    pub fn box_properties(&self, id: BoxId) -> Result<BoxProperties, PhysicsError> {
        let entry = self.boxes.get(id.0).ok_or(PhysicsError::UnknownBox)?;
        let body = &self.world.bodies[entry.body];
        let collider = &self.world.colliders[entry.collider];
        Ok(BoxProperties {
            friction: collider.friction(),
            restitution: collider.restitution(),
            linear_damping: body.linear_damping(),
            angular_damping: body.angular_damping(),
            ccd: body.is_ccd_enabled(),
        })
    }

    pub fn box_locks(&self, id: BoxId) -> Result<AxisLocks, PhysicsError> {
        Ok(self.boxes.get(id.0).ok_or(PhysicsError::UnknownBox)?.locks)
    }

    /// Newly locked velocity components are zeroed; unlocking does not restore them.
    pub fn set_box_locks(&mut self, id: BoxId, locks: AxisLocks) -> Result<(), PhysicsError> {
        if let Some(e) = &self.fault {
            return Err(e.clone());
        }
        let entry = self.boxes.get_mut(id.0).ok_or(PhysicsError::UnknownBox)?;
        let body = &mut self.world.bodies[entry.body];
        body.set_enabled_translations(
            !locks.translation[0],
            !locks.translation[1],
            !locks.translation[2],
            true,
        );
        body.set_enabled_rotations(
            !locks.rotation[0],
            !locks.rotation[1],
            !locks.rotation[2],
            true,
        );
        let mut v = body.linvel().to_array();
        let mut w = body.angvel().to_array();
        for i in 0..3 {
            if locks.translation[i] {
                v[i] = 0.0;
            }
            if locks.rotation[i] {
                w[i] = 0.0;
            }
        }
        body.set_linvel(vector(v), true);
        body.set_angvel(vector(w), true);
        entry.locks = locks;
        Ok(())
    }

    /// Queues a world-space linear impulse (N·s) to be applied at the start of the
    /// next fixed step. Rejects unknown box ids, non-finite values, and impulses
    /// whose Euclidean magnitude exceeds [`MAX_BOX_IMPULSE`]; fixed or kinematic
    /// bodies are left unchanged.
    pub fn apply_box_impulse(&mut self, id: BoxId, impulse: [f32; 3]) -> Result<(), PhysicsError> {
        if let Some(e) = &self.fault {
            return Err(e.clone());
        }
        let mag_sq =
            impulse[0] * impulse[0] + impulse[1] * impulse[1] + impulse[2] * impulse[2];
        if !impulse.iter().all(|v| v.is_finite())
            || !mag_sq.is_finite()
            || mag_sq.sqrt() > MAX_BOX_IMPULSE
        {
            return Err(PhysicsError::InvalidConfiguration);
        }
        let entry = self.boxes.get(id.0).ok_or(PhysicsError::UnknownBox)?;
        let body = &mut self.world.bodies[entry.body];
        if !body.is_dynamic() {
            return Ok(());
        }
        body.wake_up(true);
        self.pending_impulses.push((id, impulse));
        Ok(())
    }

    /// Changes live gravity. Reset restores the scenario's gravity.
    pub fn set_gravity(&mut self, gravity: [f32; 3]) -> Result<(), PhysicsError> {
        if let Some(e) = &self.fault {
            return Err(e.clone());
        }
        if !gravity.iter().all(|v| v.is_finite()) {
            return Err(PhysicsError::InvalidConfiguration);
        }
        self.world.gravity = vector(gravity);
        for entry in &self.boxes {
            self.world.bodies[entry.body].wake_up(true);
        }
        Ok(())
    }

    /// Changes live material, damping and CCD. Reset restores the initial values.
    pub fn set_box_properties(&mut self, id: BoxId, p: BoxProperties) -> Result<(), PhysicsError> {
        if let Some(e) = &self.fault {
            return Err(e.clone());
        }
        if !p.friction.is_finite()
            || p.friction < 0.0
            || !p.restitution.is_finite()
            || !(0.0..=1.0).contains(&p.restitution)
            || !p.linear_damping.is_finite()
            || p.linear_damping < 0.0
            || !p.angular_damping.is_finite()
            || p.angular_damping < 0.0
        {
            return Err(PhysicsError::InvalidConfiguration);
        }
        let entry = self.boxes.get(id.0).ok_or(PhysicsError::UnknownBox)?;
        let collider = &mut self.world.colliders[entry.collider];
        collider.set_friction(p.friction);
        collider.set_restitution(p.restitution);
        let body = &mut self.world.bodies[entry.body];
        body.set_linear_damping(p.linear_damping);
        body.set_angular_damping(p.angular_damping);
        body.enable_ccd(p.ccd);
        body.wake_up(true);
        Ok(())
    }

    /// Rebuilds the entire solver, scenario and construction articulation.
    /// Runtime-added boxes and joints and runtime lock changes are discarded,
    /// and every previously issued `JointId` becomes stale. The instance
    /// identity is kept, so ids from other simulations stay foreign.
    pub fn reset(&mut self) {
        let paused = self.paused;
        let instance = self.instance;
        let epoch = self.epoch + 1;
        let abilities = self.abilities();
        *self = Self::with_articulation(self.scenario.clone(), self.articulation.clone())
            .expect("validated articulation");
        if let (Some(c), Some(abilities)) = (self.controller.as_mut(), abilities) {
            c.abilities = abilities;
        }
        self.paused = paused;
        self.instance = instance;
        self.epoch = epoch;
    }

    fn joint_endpoint(&self, body: JointBody) -> Result<Option<RigidBodyHandle>, PhysicsError> {
        match body {
            JointBody::World => Ok(None),
            JointBody::Box(id) => Ok(Some(
                self.boxes.get(id.0).ok_or(PhysicsError::UnknownBox)?.body,
            )),
        }
    }

    /// Validates everything before mutating; on error the world is unchanged.
    /// Unknown boxes return `UnknownBox`; self-joints, non-finite anchors and
    /// degenerate or non-finite axes return `InvalidJoint`. Boxes keeping the
    /// default Z-translation lock are accepted but were measured to diverge;
    /// see `JointSpec`.
    pub fn add_joint(&mut self, spec: JointSpec) -> Result<JointId, PhysicsError> {
        if let Some(e) = &self.fault {
            return Err(e.clone());
        }
        let b1 = self.joint_endpoint(spec.body1)?;
        let b2 = self.joint_endpoint(spec.body2)?;
        if spec.body1 == spec.body2
            || !spec
                .local_anchor1
                .iter()
                .chain(&spec.local_anchor2)
                .all(|v| v.is_finite())
        {
            return Err(PhysicsError::InvalidJoint);
        }
        let mut joint: GenericJoint = match spec.kind {
            JointKind::Revolute {
                local_axis1,
                local_axis2,
            } => {
                let unit = |a: [f32; 3]| {
                    let a = vector(a);
                    let length = a.length();
                    (a.is_finite() && length.is_finite() && length >= MIN_JOINT_AXIS_LENGTH)
                        .then(|| a / length)
                        .ok_or(PhysicsError::InvalidJoint)
                };
                let (axis1, axis2) = (unit(local_axis1)?, unit(local_axis2)?);
                let mut joint: GenericJoint = RevoluteJointBuilder::new(axis1).into();
                joint.set_local_axis2(axis2);
                joint
            }
            JointKind::Spherical => SphericalJointBuilder::new().into(),
        };
        joint
            .set_local_anchor1(vector(spec.local_anchor1))
            .set_local_anchor2(vector(spec.local_anchor2))
            .set_contacts_enabled(spec.contacts_enabled);
        let mut anchor = || {
            *self.world_anchor.get_or_insert_with(|| {
                self.world
                    .insert_body(RigidBodyBuilder::fixed().translation(Vector::ZERO))
            })
        };
        let b1 = b1.unwrap_or_else(&mut anchor);
        let b2 = b2.unwrap_or_else(&mut anchor);
        let handle = self.world.insert_impulse_joint(b1, b2, joint);
        self.joints.push((handle, spec));
        self.contacts_valid = false;
        Ok(JointId {
            instance: self.instance,
            handle,
            epoch: self.epoch,
        })
    }

    /// Removes a live joint and wakes its bodies. Removed, reset-invalidated or
    /// foreign ids return `InvalidJoint` without mutation.
    pub fn remove_joint(&mut self, id: JointId) -> Result<JointSpec, PhysicsError> {
        if let Some(e) = &self.fault {
            return Err(e.clone());
        }
        let index = self.joint_index(id)?;
        self.world
            .remove_impulse_joint(id.handle)
            .ok_or(PhysicsError::InvalidJoint)?;
        self.contacts_valid = false;
        Ok(self.joints.remove(index).1)
    }

    fn joint_index(&self, id: JointId) -> Result<usize, PhysicsError> {
        if id.instance != self.instance || id.epoch != self.epoch {
            return Err(PhysicsError::InvalidJoint);
        }
        self.joints
            .iter()
            .position(|(h, _)| *h == id.handle)
            .ok_or(PhysicsError::InvalidJoint)
    }

    pub fn joint_spec(&self, id: JointId) -> Result<JointSpec, PhysicsError> {
        Ok(self.joints[self.joint_index(id)?].1)
    }

    /// Live joints in insertion order.
    pub fn joint_ids(&self) -> impl Iterator<Item = JointId> + '_ {
        self.joints.iter().map(|(handle, _)| JointId {
            instance: self.instance,
            handle: *handle,
            epoch: self.epoch,
        })
    }

    pub fn add_box(&mut self, spec: BoxSpec) -> Result<BoxId, PhysicsError> {
        if let Some(e) = &self.fault {
            return Err(e.clone());
        }
        if !valid_box(&spec) {
            return Err(PhysicsError::InvalidConfiguration);
        }
        let [x, y, z] = spec.half_extents;
        let (shape, half_extents) = match &spec.mesh {
            Some(mesh) => (
                ColliderBuilder::convex_hull(&mesh.points())
                    .ok_or(PhysicsError::InvalidConfiguration)?,
                mesh.half_extents().expect("validated mesh"),
            ),
            None => (ColliderBuilder::cuboid(x, y, z), spec.half_extents),
        };
        let (body, collider) = self.world.insert(
            RigidBodyBuilder::dynamic()
                .translation(vector(spec.center))
                .rotation(Vector::Z * spec.angle_z)
                .linvel(vector(spec.linear_velocity))
                .angvel(Vector::Z * spec.angular_velocity_z)
                .enabled_translations(true, true, false)
                .enabled_rotations(false, false, true)
                .linear_damping(spec.linear_damping)
                .angular_damping(spec.angular_damping)
                .ccd_enabled(spec.ccd)
                .soft_ccd_prediction(spec.soft_ccd_prediction),
            shape
                .mass(spec.mass)
                .friction(spec.friction)
                .restitution(spec.restitution),
        );
        let id = BoxId(self.boxes.len());
        self.boxes.push(BoxEntry {
            body,
            collider,
            previous_pose: pose(&self.world.bodies[body]),
            linear_acceleration: Vector::ZERO,
            angular_acceleration: Vector::ZERO,
            half_extents,
            locks: AxisLocks::default(),
            mesh: spec.mesh,
        });
        self.contacts_valid = false;
        Ok(id)
    }

    pub fn box_state(&self, id: BoxId) -> Result<BoxState, PhysicsError> {
        let entry = self.boxes.get(id.0).ok_or(PhysicsError::UnknownBox)?;
        let b = &self.world.bodies[entry.body];
        Ok(BoxState {
            previous_pose: entry.previous_pose,
            pose: pose(b),
            linear_velocity: b.linvel().to_array(),
            angular_velocity: b.angvel().to_array(),
            linear_acceleration: entry.linear_acceleration.to_array(),
            angular_acceleration: entry.angular_acceleration.to_array(),
            sleeping: b.is_sleeping(),
            enabled: b.is_enabled(),
            center_of_mass: b.center_of_mass().to_array(),
            half_extents: entry.half_extents,
            collider_handle: entry.collider.into_raw_parts(),
            bottom_y: self.world.colliders[entry.collider].compute_aabb().mins.y,
        })
    }

    /// Returns Rapier manifold points, not reconstructed or synthetic contact positions.
    /// Contact data is refreshed by a step and can reflect Rapier's contact recycling.
    pub fn debug_joints(&self) -> Result<Vec<DebugJoint>, PhysicsError> {
        let anchors = |body1: RigidBodyHandle, body2: RigidBodyHandle, joint: &GenericJoint| {
            let a = self
                .world
                .bodies
                .get(body1)
                .ok_or(PhysicsError::InvalidJoint)?;
            let b = self
                .world
                .bodies
                .get(body2)
                .ok_or(PhysicsError::InvalidJoint)?;
            let anchor1 = a.position().transform_point(joint.local_anchor1());
            let anchor2 = b.position().transform_point(joint.local_anchor2());
            if !anchor1.is_finite() || !anchor2.is_finite() {
                return Err(PhysicsError::InvalidJoint);
            }
            Ok(DebugJoint {
                anchor1: anchor1.to_array(),
                anchor2: anchor2.to_array(),
            })
        };
        let mut joints = Vec::new();
        for (_, joint) in self.world.impulse_joints.iter() {
            joints.push(anchors(joint.body1(), joint.body2(), &joint.data)?);
        }
        for (_, _, multibody, link) in self.world.multibody_joints.iter() {
            let parent = link
                .parent_id()
                .and_then(|id| multibody.link(id))
                .ok_or(PhysicsError::InvalidJoint)?;
            joints.push(anchors(
                parent.rigid_body_handle(),
                link.rigid_body_handle(),
                &link.joint.data,
            )?);
        }
        Ok(joints)
    }

    pub fn debug_contacts(&self) -> Vec<DebugContact> {
        if !self.contacts_valid {
            return Vec::new();
        }
        self.world
            .narrow_phase
            .contact_pairs()
            .flat_map(|pair| {
                if !pair.has_any_active_contact() {
                    return Vec::new();
                }
                let c1 = &self.world.colliders[pair.collider1];
                let c2 = &self.world.colliders[pair.collider2];
                let mut contacts = Vec::new();
                for manifold in pair.manifolds() {
                    let p1 = manifold.subshape_pos1().prepend_to(c1.position());
                    let p2 = manifold.subshape_pos2().prepend_to(c2.position());
                    for contact in manifold.contacts() {
                        contacts.push(DebugContact {
                            collider1: pair.collider1.into_raw_parts(),
                            collider2: pair.collider2.into_raw_parts(),
                            normal: manifold.data.normal.to_array(),
                            point1: (p1 * contact.local_p1).to_array(),
                            point2: (p2 * contact.local_p2).to_array(),
                            signed_distance: contact.dist,
                        });
                    }
                }
                contacts
            })
            .collect()
    }

    /// Includes the static floor and every box collider.
    pub fn collider_handles(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        self.world.colliders.iter().map(|(h, _)| h.into_raw_parts())
    }

    pub fn diagnostics(&self) -> Diagnostics {
        let islands: HashSet<_> = self
            .boxes
            .iter()
            .filter_map(|b| {
                self.world
                    .islands
                    .persistent_island_of(&self.world.bodies, b.body)
            })
            .collect();
        Diagnostics {
            steps: self.steps,
            simulated_seconds: self.simulated_seconds,
            timestep_seconds: self.timestep_seconds,
            solver_iterations: self.solver_iterations(),
            accumulator_seconds: self.accumulator,
            discarded_seconds: self.discarded,
            bodies: self.world.bodies.len(),
            colliders: self.world.colliders.len(),
            active_contacts: if self.contacts_valid {
                self.world
                    .narrow_phase
                    .contact_pairs()
                    .filter(|p| p.has_any_active_contact())
                    .count()
            } else {
                0
            },
            islands: islands.len(),
            fault: self.fault.clone(),
        }
    }

    fn invalid(
        &mut self,
        step: u64,
        bodies: usize,
        colliders: usize,
        soft_bodies: usize,
    ) -> PhysicsError {
        let error = PhysicsError::InvalidState {
            step,
            quarantined_bodies: bodies,
            quarantined_colliders: colliders,
            quarantined_soft_bodies: soft_bodies,
        };
        self.fault = Some(error.clone());
        error
    }

    fn check_quarantine(&mut self) -> Result<(), PhysicsError> {
        let q = self.world.quarantine();
        let (qb, qc, qs) = (q.bodies().len(), q.colliders().len(), q.soft_bodies().len());
        if qb + qc + qs > 0 {
            return Err(self.invalid(self.steps, qb, qc, qs));
        }
        Ok(())
    }

    fn step_internal(&mut self) -> Result<(), PhysicsError> {
        if let Some(e) = &self.fault {
            return Err(e.clone());
        }
        if self.world.bodies.iter().any(|(_, b)| {
            !b.translation().is_finite()
                || !b.rotation().is_finite()
                || !b.linvel().is_finite()
                || !b.angvel().is_finite()
                || !b.user_force().is_finite()
                || !b.user_torque().is_finite()
                || !b.center_of_mass().is_finite()
                || !b.mass().is_finite()
                || !b.is_enabled()
        }) || self.world.colliders.iter().any(|(_, c)| {
            let aabb = c.compute_aabb();
            !c.is_enabled() || !aabb.mins.is_finite() || !aabb.maxs.is_finite()
        }) {
            return Err(self.invalid(self.steps, 0, 0, 0));
        }
        let old: Vec<_> = self
            .boxes
            .iter()
            .map(|e| {
                let b = &self.world.bodies[e.body];
                (pose(b), b.linvel(), b.angvel())
            })
            .collect();
        self.apply_controller();
        for (id, impulse) in self.pending_impulses.drain(..) {
            if let Some(entry) = self.boxes.get(id.0) {
                let body = &mut self.world.bodies[entry.body];
                if body.is_dynamic() {
                    body.apply_impulse(vector(impulse), true);
                }
            }
        }
        self.update_soft_body();
        self.world.step();
        self.steps += 1;
        self.simulated_seconds += self.timestep_seconds;
        self.contacts_valid = true;
        self.check_quarantine()?;
        let mut bad = false;
        for (entry, (previous_pose, v, w)) in self.boxes.iter_mut().zip(old) {
            let b = &self.world.bodies[entry.body];
            entry.previous_pose = previous_pose;
            entry.linear_acceleration = (b.linvel() - v) / self.world.integration_parameters.dt;
            entry.angular_acceleration = (b.angvel() - w) / self.world.integration_parameters.dt;
            let aabb = self.world.colliders[entry.collider].compute_aabb();
            bad |= !b.translation().is_finite()
                || !b.rotation().is_finite()
                || !b.linvel().is_finite()
                || !b.angvel().is_finite()
                || !entry.linear_acceleration.is_finite()
                || !entry.angular_acceleration.is_finite()
                || !b.user_force().is_finite()
                || !b.user_torque().is_finite()
                || !b.center_of_mass().is_finite()
                || !b.mass().is_finite()
                || !aabb.mins.is_finite()
                || !aabb.maxs.is_finite()
                || !b.is_enabled();
        }

        if bad {
            return Err(self.invalid(self.steps, 0, 0, 0));
        }
        Ok(())
    }

    /// Advances exactly n steps regardless of pause or frame budget.
    pub fn advance_steps(&mut self, n: u32) -> Result<(), PhysicsError> {
        for _ in 0..n {
            self.step_internal()?;
        }
        Ok(())
    }

    /// One explicit step, with visual poses synchronized, leaving the accumulator intact.
    pub fn single_step(&mut self) -> Result<(), PhysicsError> {
        if let Some(e) = &self.fault {
            return Err(e.clone());
        }
        if !self.paused {
            return Err(PhysicsError::NotPaused);
        }
        self.step_internal()?;
        for entry in &mut self.boxes {
            entry.previous_pose = pose(&self.world.bodies[entry.body]);
        }
        Ok(())
    }

    /// Consumes elapsed wall time while running; drops excess complete steps only.
    pub fn advance_frame(&mut self, elapsed_seconds: f64) -> Result<FrameResult, PhysicsError> {
        self.advance_frame_observed(elapsed_seconds, |_| {})
    }

    /// Advances a frame, observing the simulation immediately after each successful fixed step.
    pub fn advance_frame_observed<F: FnMut(&Simulation)>(
        &mut self,
        elapsed_seconds: f64,
        observe: F,
    ) -> Result<FrameResult, PhysicsError> {
        self.advance_frame_with_hooks(elapsed_seconds, |_| Ok(()), observe)
    }

    /// Advances a frame with a fallible boundary before each fixed step and an
    /// observer after each successful step. The boundary may apply validated
    /// world commands, but must not step, reset, pause, or change the timestep.
    /// On error, completed steps remain applied and unconsumed time remains in
    /// the accumulator.
    pub fn advance_frame_with_hooks<E, B, A>(
        &mut self,
        elapsed_seconds: f64,
        mut before_step: B,
        mut observe: A,
    ) -> Result<FrameResult, E>
    where
        E: From<PhysicsError>,
        B: FnMut(&mut Simulation) -> Result<(), E>,
        A: FnMut(&Simulation),
    {
        if !elapsed_seconds.is_finite() || elapsed_seconds < 0.0 {
            return Err(PhysicsError::InvalidElapsed.into());
        }
        if let Some(e) = &self.fault {
            return Err(e.clone().into());
        }
        if self.paused {
            return Ok(FrameResult {
                steps: 0,
                alpha: (self.accumulator / self.timestep_seconds).min(1.0) as f32,
                discarded_seconds: 0.0,
            });
        }
        let total = self.accumulator + elapsed_seconds;
        if !total.is_finite() {
            return Err(PhysicsError::InvalidElapsed.into());
        }
        let dt = self.timestep_seconds;
        let quotient = total / dt;
        if !quotient.is_finite() {
            return Err(PhysicsError::InvalidElapsed.into());
        }
        let floor = quotient.floor();
        let tolerance = (quotient.abs().max(1.0) * f64::EPSILON * 4.0).min(1e-9);
        let rounded_boundary = quotient.fract() > 0.0 && 1.0 - quotient.fract() <= tolerance;
        let whole = if rounded_boundary { floor + 1.0 } else { floor };
        let count = whole.min(MAX_FRAME_STEPS as f64) as u32;
        let dropped = (whole - count as f64) * dt;
        if !(self.discarded + dropped).is_finite() {
            return Err(PhysicsError::InvalidElapsed.into());
        }
        self.accumulator = total;
        for _ in 0..count {
            before_step(self)?;
            self.step_internal()?;
            observe(self);
            self.accumulator -= dt;
        }
        self.accumulator = if rounded_boundary { 0.0 } else { total % dt };
        self.discarded += dropped;
        Ok(FrameResult {
            steps: count,
            alpha: (self.accumulator / dt).min(1.0) as f32,
            discarded_seconds: dropped,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn observed_frames_match_unobserved_frames_and_each_fixed_step() {
        let scenario = Scenario {
            seed: 42,
            ..Scenario::default()
        };
        let mut observed = Simulation::new(scenario.clone()).unwrap();
        let mut unobserved = Simulation::new(scenario.clone()).unwrap();
        let mut stepped = Simulation::new(scenario).unwrap();
        let id = BoxId::from_index(0);

        for (elapsed, expected_steps) in [
            (0.0, 0),
            (0.25 * STEP_SECONDS, 0),
            (0.75 * STEP_SECONDS, 1),
            (2.25 * STEP_SECONDS, 2),
            (10.5 * STEP_SECONDS, MAX_FRAME_STEPS),
            (0.30 * STEP_SECONDS, 1),
        ] {
            let initial_steps = observed.diagnostics().steps;
            let mut accumulator_at_step = observed.diagnostics().accumulator_seconds + elapsed;
            let mut snapshots = Vec::new();
            let frame = observed
                .advance_frame_observed(elapsed, |sim| {
                    let diagnostics = sim.diagnostics();
                    snapshots.push((
                        diagnostics.steps,
                        diagnostics.accumulator_seconds,
                        sim.box_state(id).unwrap(),
                    ));
                })
                .unwrap();
            assert_eq!(
                frame.steps, expected_steps,
                "elapsed={elapsed:?}, frame={frame:?}"
            );
            assert_eq!(snapshots.len(), frame.steps as usize);
            for (index, (step, accumulator, state)) in snapshots.into_iter().enumerate() {
                stepped.advance_steps(1).unwrap();
                assert_eq!(step, initial_steps + index as u64 + 1);
                assert_eq!(accumulator, accumulator_at_step);
                accumulator_at_step -= STEP_SECONDS;
                assert_eq!(state, stepped.box_state(id).unwrap());
            }
            if elapsed == 10.5 * STEP_SECONDS {
                assert!((frame.discarded_seconds - 2.0 * STEP_SECONDS).abs() < 1e-12);
                assert!((frame.alpha - 0.75).abs() < 1e-5);
            }
            assert_eq!(frame, unobserved.advance_frame(elapsed).unwrap());
            assert_eq!(observed.box_state(id), unobserved.box_state(id));
            assert_eq!(observed.diagnostics(), unobserved.diagnostics());
        }
    }

    #[test]
    fn observed_frame_handles_pause_invalid_elapsed_and_remainder() {
        let mut sim = Simulation::new(Scenario::default()).unwrap();
        let mut calls = 0;
        let first = sim
            .advance_frame_observed(0.75 * STEP_SECONDS, |_| calls += 1)
            .unwrap();
        assert_eq!(first.steps, 0);
        assert_eq!(calls, 0);
        let before = sim.diagnostics();
        sim.set_paused(true);
        let paused = sim
            .advance_frame_observed(2.0 * STEP_SECONDS, |_| calls += 1)
            .unwrap();
        assert_eq!(paused.steps, 0);
        assert_eq!(paused.alpha, first.alpha);
        assert_eq!(paused.discarded_seconds, 0.0);
        assert_eq!(sim.diagnostics(), before);
        for elapsed in [-1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(
                sim.advance_frame_observed(elapsed, |_| calls += 1),
                Err(PhysicsError::InvalidElapsed)
            );
        }
        sim.set_paused(false);
        assert_eq!(
            sim.advance_frame_observed(f64::MAX, |_| calls += 1),
            Err(PhysicsError::InvalidElapsed)
        );
        assert_eq!(sim.diagnostics(), before);
        assert_eq!(calls, 0);
        let resumed = sim
            .advance_frame_observed(0.25 * STEP_SECONDS, |_| calls += 1)
            .unwrap();
        assert_eq!(resumed.steps, 1);
        assert_eq!(calls, 1);
    }

    #[test]
    fn frame_hooks_run_around_each_fixed_step_only() {
        let mut sim = Simulation::new(Scenario::default()).unwrap();
        let mut before = Vec::new();
        let mut after = Vec::new();
        let result = sim
            .advance_frame_with_hooks(
                2.5 * STEP_SECONDS,
                |sim| {
                    before.push(sim.diagnostics().steps);
                    sim.set_gravity([0.0, -(before.len() as f32), 0.0])
                },
                |sim| after.push((sim.diagnostics().steps, sim.gravity())),
            )
            .unwrap();
        assert_eq!(result.steps, 2);
        assert_eq!(before, [0, 1]);
        assert_eq!(after, [(1, [0.0, -1.0, 0.0]), (2, [0.0, -2.0, 0.0])]);

        sim.set_paused(true);
        sim.advance_frame_with_hooks(
            STEP_SECONDS,
            |_| -> Result<(), PhysicsError> { panic!("paused frame ran the boundary") },
            |_| panic!("paused frame ran the observer"),
        )
        .unwrap();
        sim.set_paused(false);
        assert_eq!(
            sim.advance_frame_with_hooks(
                f64::NAN,
                |_| -> Result<(), PhysicsError> { panic!("invalid frame ran the boundary") },
                |_| panic!("invalid frame ran the observer"),
            ),
            Err(PhysicsError::InvalidElapsed)
        );
    }

    #[test]
    fn frame_hook_error_stops_before_the_step_and_keeps_remaining_time() {
        let mut sim = Simulation::new(Scenario::default()).unwrap();
        let mut before = 0;
        let mut observed = 0;
        let result = sim.advance_frame_with_hooks(
            3.0 * STEP_SECONDS,
            |_| {
                before += 1;
                if before == 2 {
                    Err(PhysicsError::InvalidConfiguration)
                } else {
                    Ok(())
                }
            },
            |_| observed += 1,
        );
        assert_eq!(result, Err(PhysicsError::InvalidConfiguration));
        assert_eq!(before, 2);
        assert_eq!(observed, 1);
        let diagnostics = sim.diagnostics();
        assert_eq!(diagnostics.steps, 1);
        assert!((diagnostics.accumulator_seconds - 2.0 * STEP_SECONDS).abs() < 1e-12);
    }

    #[test]
    fn observed_frame_does_not_observe_a_failed_step_or_existing_fault() {
        let mut sim = Simulation::new(Scenario::default()).unwrap();
        let body = sim.boxes[0].body;
        sim.world.bodies[body].set_linvel(Vector::new(f32::NAN, 0.0, 0.0), true);
        let mut calls = 0;
        let error = sim
            .advance_frame_observed(STEP_SECONDS, |_| calls += 1)
            .unwrap_err();
        assert!(matches!(error, PhysicsError::InvalidState { step: 0, .. }));
        assert_eq!(calls, 0);
        assert_eq!(
            sim.advance_frame_observed(STEP_SECONDS, |_| calls += 1),
            Err(error)
        );
        assert_eq!(calls, 0);
    }

    #[test]
    fn joint_debug_anchors_follow_both_joint_sets_and_body_rotations() {
        let mut sim = Simulation::new(Scenario {
            boxes: vec![
                BoxSpec {
                    center: [1.0, 2.0, 0.0],
                    angle_z: std::f32::consts::FRAC_PI_2,
                    ..BoxSpec::default()
                },
                BoxSpec {
                    center: [-1.0, 3.0, 0.0],
                    ..BoxSpec::default()
                },
            ],
            ..Scenario::default()
        })
        .unwrap();
        assert!(sim.debug_joints().unwrap().is_empty());
        let joint = RevoluteJointBuilder::new(Vector::Z)
            .local_anchor1(Vector::new(2.0, 0.5, 0.0))
            .local_anchor2(Vector::new(0.0, -1.0, 0.0));
        sim.world
            .insert_impulse_joint(sim.floor_body, sim.boxes[0].body, joint);
        let joint = RevoluteJointBuilder::new(Vector::Z)
            .local_anchor1(Vector::new(0.0, 0.5, 0.0))
            .local_anchor2(Vector::new(0.0, -1.0, 0.0));
        sim.world
            .insert_multibody_joint(sim.floor_body, sim.boxes[1].body, joint)
            .unwrap();
        let before = sim.diagnostics();
        let joints = sim.debug_joints().unwrap();
        assert_eq!(joints.len(), 2);
        for (joint, a, b) in [
            (&joints[0], [2.0, 0.0, 0.0], [2.0, 2.0, 0.0]),
            (&joints[1], [0.0, 0.0, 0.0], [-1.0, 2.0, 0.0]),
        ] {
            assert!((Vector::from_array(joint.anchor1) - Vector::from_array(a)).length() < 1e-5);
            assert!((Vector::from_array(joint.anchor2) - Vector::from_array(b)).length() < 1e-5);
        }
        assert_eq!(sim.diagnostics(), before);
    }

    #[test]
    fn invalid_state_with_joints_halts_joint_edits_until_reset_rebuilds_them() {
        let articulation = Articulation {
            box_locks: Vec::new(),
            joints: vec![JointSpec {
                body1: JointBody::World,
                body2: JointBody::Box(BoxId(0)),
                local_anchor1: [0.0, 3.0, 0.0],
                local_anchor2: [0.0, 0.5, 0.0],
                kind: JointKind::Spherical,
                contacts_enabled: false,
            }],
        };
        let mut sim = Simulation::with_articulation(Scenario::default(), articulation).unwrap();
        let id = sim.joint_ids().next().unwrap();
        let spec = sim.joint_spec(id).unwrap();
        let body = sim.boxes[0].body;
        sim.world.bodies[body].set_linvel(Vector::new(f32::NAN, 0.0, 0.0), true);
        let error = sim.advance_steps(1).unwrap_err();
        assert!(matches!(error, PhysicsError::InvalidState { step: 0, .. }));
        assert_eq!(sim.add_joint(spec), Err(error.clone()));
        assert_eq!(sim.remove_joint(id), Err(error));
        assert_eq!(sim.joint_ids().count(), 1);
        sim.reset();
        assert!(sim.diagnostics().fault.is_none());
        assert_eq!(sim.debug_joints().unwrap().len(), 1);
        sim.advance_steps(1).unwrap();
    }

    #[test]
    fn non_finite_state_halts_until_reset() {
        let mut sim = Simulation::new(Scenario::default()).unwrap();
        let body = sim.boxes[0].body;
        sim.world.bodies[body].set_linvel(Vector::new(f32::NAN, 0.0, 0.0), true);
        let error = sim.advance_steps(1).unwrap_err();
        assert!(matches!(error, PhysicsError::InvalidState { step: 0, .. }));
        assert_eq!(sim.advance_steps(1), Err(error.clone()));
        assert_eq!(sim.diagnostics().fault, Some(error));
        sim.reset();
        sim.advance_steps(1).unwrap();
    }

    #[test]
    fn quarantine_remains_a_failure_even_after_rapier_repairs_state() {
        let mut sim = Simulation::new(Scenario::default()).unwrap();
        let body = sim.boxes[0].body;
        sim.world.bodies[body].set_linvel(Vector::new(f32::NAN, 0.0, 0.0), true);
        sim.world.step();
        sim.steps += 1;
        assert!(sim.world.bodies[body].linvel().is_finite());
        let error = sim.check_quarantine().unwrap_err();
        assert!(matches!(
            error,
            PhysicsError::InvalidState {
                step: 1,
                quarantined_bodies: 1,
                ..
            }
        ));
        assert_eq!(sim.advance_steps(1), Err(error.clone()));
        assert_eq!(sim.diagnostics().fault, Some(error));
        sim.reset();
        assert!(sim.diagnostics().fault.is_none());
    }

    #[test]
    fn apply_box_impulse_queues_velocity_change_validates_and_is_deterministic() {
        let scenario = Scenario {
            gravity: [0.0, 0.0, 0.0],
            boxes: vec![BoxSpec {
                center: [0.0, 3.0, 0.0],
                mass: 2.5,
                linear_damping: 0.0,
                ..BoxSpec::default()
            }],
            ..Scenario::default()
        };
        let mut sim = Simulation::new(scenario.clone()).unwrap();
        let id = BoxId::from_index(0);

        assert_eq!(
            sim.apply_box_impulse(BoxId::from_index(99), [1.0, 0.0, 0.0]),
            Err(PhysicsError::UnknownBox)
        );
        assert_eq!(
            sim.apply_box_impulse(id, [f32::NAN, 0.0, 0.0]),
            Err(PhysicsError::InvalidConfiguration)
        );
        assert_eq!(
            sim.apply_box_impulse(id, [f32::INFINITY, 0.0, 0.0]),
            Err(PhysicsError::InvalidConfiguration)
        );
        assert_eq!(
            sim.apply_box_impulse(id, [MAX_BOX_IMPULSE + 1.0, 0.0, 0.0]),
            Err(PhysicsError::InvalidConfiguration)
        );

        sim.apply_box_impulse(id, [5.0, 2.5, 0.0]).unwrap();
        // Queued impulse must not mutate linear_velocity before the step.
        assert_eq!(sim.box_state(id).unwrap().linear_velocity, [0.0, 0.0, 0.0]);
        sim.advance_steps(1).unwrap();
        let v = sim.box_state(id).unwrap().linear_velocity;
        assert!((v[0] - 2.0).abs() < 1e-5, "expected dv_x=2.0, got {}", v[0]);
        assert!((v[1] - 1.0).abs() < 1e-5, "expected dv_y=1.0, got {}", v[1]);
        assert!((v[2]).abs() < 1e-5);

        // Fixed/kinematic bodies are left unchanged.
        let mut fixed_sim = Simulation::new(scenario.clone()).unwrap();
        let handle = fixed_sim.boxes[0].body;
        fixed_sim.world.bodies[handle].set_body_type(RigidBodyType::Fixed, false);
        fixed_sim.apply_box_impulse(id, [5.0, 0.0, 0.0]).unwrap();
        fixed_sim.advance_steps(1).unwrap();
        assert_eq!(
            fixed_sim.box_state(id).unwrap().linear_velocity,
            [0.0, 0.0, 0.0]
        );

        // Determinism across fresh run & reset.
        let mut a = Simulation::new(scenario.clone()).unwrap();
        let mut b = Simulation::new(scenario).unwrap();
        a.apply_box_impulse(id, [3.0, 1.5, 0.0]).unwrap();
        a.advance_steps(5).unwrap();
        a.reset();
        a.apply_box_impulse(id, [3.0, 1.5, 0.0]).unwrap();
        a.advance_steps(5).unwrap();

        b.apply_box_impulse(id, [3.0, 1.5, 0.0]).unwrap();
        b.advance_steps(5).unwrap();
        assert_eq!(a.box_state(id).unwrap(), b.box_state(id).unwrap());
    }
}
