//! 240 Hz 3D volumetric XPBD soft-body creature bidirectionally coupled with Rapier 3D.
//!
//! No rigid-box core or collider-size swaps exist here: the player is a closed
//! 3D pressurized membrane (42 nodes, 80 surface triangles, 120 1-ring edges,
//! ~240 2-ring bending struts, and 21 internal diametric muscle fibers) solved
//! with XPBD gas pressure, muscle waves, breakable adhesion bonds, and
//! bilateral impulses against Rapier 3D rigid bodies and joints.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use rapier3d::glamx::Quat;
use rapier3d::prelude::*;

pub const STEP_DT: f32 = 1.0 / 60.0;
pub const SUBSTEPS: usize = 4;
pub const SUBSTEP_DT: f32 = STEP_DT / SUBSTEPS as f32;
pub const SOLVER_ITERS: usize = 4;

pub const REST_RADIUS: f32 = 0.52;
pub const NODE_RADIUS: f32 = 0.085;
pub const TOTAL_MASS: f32 = 6.0;
pub const NODE_COUNT: usize = 42;
pub const NODE_MASS: f32 = TOTAL_MASS / NODE_COUNT as f32;
pub const NODE_INV_MASS: f32 = 1.0 / NODE_MASS;
pub const START_CENTER: [f32; 3] = [-2.0, 2.6, 0.0];
pub const STAGE_COUNT: usize = 3;
pub const VORTEX_CENTER: [f32; 3] = [71.8, 3.35, 0.0];
pub const VORTEX_RADIUS: f32 = 4.4;
pub const WAVEMAKER_BASE_X: f32 = 48.32;
pub const WAVEMAKER_AMPLITUDE: f32 = 0.34;
pub const COMPANION_SPAWN: [f32; 3] = [75.4, 2.35, 0.25];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CreatureInput {
    pub move_x: f32,
    pub move_y: f32,
    pub jump: bool,
    pub sticky: bool,
    pub soften: bool,
    pub inflate: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyKind {
    Floor,
    Stone,
    MossStone,
    Ramp,
    WoodCrate,
    HeavyCrate,
    Brass,
    Seesaw,
    Pendulum,
    Gate,
    FragileBrick,
    BridgePlank,
    WoodFloat,
    RubberBuoy,
    IronAnchor,
    Wavemaker,
    VortexDebris,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StageInfo {
    pub index: usize,
    pub title: &'static str,
    pub spawn: [f32; 3],
    pub goal_center: [f32; 3],
    pub goal_half_extents: [f32; 3],
}

pub fn stage_catalog() -> [StageInfo; STAGE_COUNT] {
    [
        StageInfo {
            index: 0,
            title: "I. Acrobacia y muro",
            spawn: START_CENTER,
            goal_center: [39.8, 3.65, 0.0],
            goal_half_extents: [0.85, 0.85, 0.85],
        },
        StageInfo {
            index: 1,
            title: "II. Estanque de olas y puente",
            spawn: [49.4, 2.25, 0.0],
            goal_center: [66.85, 2.45, 0.0],
            goal_half_extents: [0.85, 0.85, 0.85],
        },
        StageInfo {
            index: 2,
            title: "III. Vórtice eólico y gemelo",
            spawn: [67.3, 2.45, 0.0],
            goal_center: [78.4, 2.45, 0.0],
            goal_half_extents: [0.95, 0.95, 0.95],
        },
    ]
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TendrilAnchor {
    pub node_pos: [f32; 3],
    pub wall_pos: [f32; 3],
    pub tension: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SlimeDecal {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub radius: f32,
    pub stretch_x: f32,
    pub thickness: f32,
    pub color: [f32; 4],
    pub alpha: f32,
    pub seed: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SlimeDroplet {
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub radius: f32,
    pub color: [f32; 4],
    pub alpha: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PeelStrandVisual {
    pub node_pos: [f32; 3],
    pub surface_pos: [f32; 3],
    pub tension: f32,
    pub color: [f32; 4],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlaygroundBody {
    pub position: [f32; 3],
    pub rotation: [f32; 4],
    pub half_extents: [f32; 3],
    pub kind: BodyKind,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlaygroundJoint {
    pub anchor_a: [f32; 3],
    pub anchor_b: [f32; 3],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SoftMeshVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EyePose {
    pub sclera_pos: [f32; 3],
    pub pupil_pos: [f32; 3],
    pub radius: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DebugSegment {
    pub start: [f32; 3],
    pub end: [f32; 3],
    pub color: [f32; 4],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Telemetry {
    pub com: [f32; 3],
    pub com_vel: [f32; 3],
    pub volume_ratio: f32,
    pub z_half_span: f32,
    pub y_half_span: f32,
    pub contact_count: usize,
    pub bond_count: usize,
    pub jump_charge: f32,
    pub steps: u64,
    pub substep_us: f64,
    pub seesaw_angle: f32,
    pub counterweight_pos: [f32; 3],
    pub pendulum_angle: f32,
    pub gate_angle: f32,
    pub broken_brick_bonds: usize,
    pub submerged_nodes: usize,
    pub broken_bridge_links: usize,
    pub wavemaker_x: f32,
    pub vortex_active_nodes: usize,
    pub companion_com: [f32; 3],
}

#[derive(Clone, Copy)]
struct BrickBond {
    joint: Option<ImpulseJointHandle>,
}

#[derive(Clone, Copy)]
struct BridgeLink {
    joint: Option<ImpulseJointHandle>,
    body_a: RigidBodyHandle,
    body_b: RigidBodyHandle,
    anchor_a: Vector,
    anchor_b: Vector,
}

#[derive(Clone, Copy)]
struct BuoyancyBody {
    handle: RigidBodyHandle,
    half_y: f32,
    rel_buoyancy: f32,
}

#[derive(Clone, Copy)]
struct EdgeConstraint {
    a: usize,
    b: usize,
    rest_len: f32,
}

#[derive(Clone, Copy)]
struct MuscleFiber {
    a: usize,
    b: usize,
    rest_len: f32,
    abs_dir_y: f32,
}

#[derive(Clone, Copy)]
struct AdhesionBond {
    collider: ColliderHandle,
    body: Option<RigidBodyHandle>,
    local_anchor: Vector,
}

#[derive(Clone, Copy)]
struct PeelStrand {
    collider: ColliderHandle,
    local_anchor: Vector,
    color: [f32; 4],
    age: f32,
}

#[derive(Clone, Copy)]
struct StoredSlimeDecal {
    collider: ColliderHandle,
    local_pos: Vector,
    local_normal: Vector,
    radius: f32,
    stretch_x: f32,
    thickness: f32,
    color: [f32; 4],
    age: f32,
    max_age: f32,
    seed: f32,
}

#[derive(Clone, Copy)]
struct StoredSlimeDroplet {
    pos: Vector,
    prev_pos: Vector,
    vel: Vector,
    radius: f32,
    color: [f32; 4],
    age: f32,
    max_age: f32,
    stuck_collider: Option<ColliderHandle>,
    local_pos: Vector,
    local_normal: Vector,
}

#[derive(Clone, Copy)]
struct TrackedBody {
    handle: RigidBodyHandle,
    half_extents: [f32; 3],
    kind: BodyKind,
}

struct LoopStencil {
    rows: Vec<Vec<(usize, f32)>>,
    triangles: Vec<[usize; 3]>,
}

struct SoftBodyTopology {
    triangles: Vec<[usize; 3]>,
    edges: Vec<EdgeConstraint>,
    bend_edges: Vec<EdgeConstraint>,
    muscles: Vec<MuscleFiber>,
    rest_volume: f32,
    loop_stencil: LoopStencil,
}

struct SoftBodyState {
    pos: Vec<Vector>,
    prev_step_pos: Vec<Vector>,
    vel: Vec<Vector>,
    bonds: Vec<Option<AdhesionBond>>,
    peel_strands: Vec<Option<PeelStrand>>,
    step_contact_samples: Vec<(ColliderHandle, Vector, Vector)>,
    step_impact_speed: f32,
    step_jump_launched: bool,
    last_look_x: f32,
    wave_phase: f32,
    jump_charge: f32,
    prev_jump_held: bool,
    coyote_timer: f32,
    jump_buffer_timer: f32,
    sticky_suppress_timer: f32,
    jump_cut_active: bool,
    player_jumped_arc: bool,
    landing_squash_timer: f32,
    spring_snap_timer: f32,
    prev_contacts: Vec<(ColliderHandle, Vector)>,
    prev_ground_contacts: usize,
    was_grounded: bool,
    current_volume_ratio: f32,
    submerged_nodes: usize,
    vortex_nodes: usize,
}

impl SoftBodyState {
    fn from_nodes(base_nodes: &[Vector], spawn: [f32; 3]) -> Self {
        let start = Vector::from_array(spawn);
        let pos: Vec<Vector> = base_nodes.iter().map(|&p| start + p).collect();
        let prev_step_pos = pos.clone();
        let vel = vec![Vector::ZERO; pos.len()];
        let bonds = vec![None; pos.len()];
        let peel_strands = vec![None; pos.len()];
        Self {
            pos,
            prev_step_pos,
            vel,
            bonds,
            peel_strands,
            step_contact_samples: Vec::new(),
            step_impact_speed: 0.0,
            step_jump_launched: false,
            last_look_x: 1.0,
            wave_phase: 0.0,
            jump_charge: 0.0,
            prev_jump_held: false,
            coyote_timer: 0.0,
            jump_buffer_timer: 0.0,
            sticky_suppress_timer: 0.0,
            jump_cut_active: false,
            player_jumped_arc: false,
            landing_squash_timer: 0.0,
            spring_snap_timer: 0.0,
            prev_contacts: Vec::new(),
            prev_ground_contacts: 0,
            was_grounded: false,
            current_volume_ratio: 1.0,
            submerged_nodes: 0,
            vortex_nodes: 0,
        }
    }

    fn com(&self) -> Vector {
        self.pos.iter().copied().sum::<Vector>() / self.pos.len() as f32
    }

    fn com_vel(&self) -> Vector {
        self.vel.iter().copied().sum::<Vector>() / self.vel.len() as f32
    }

    fn place_at(&mut self, center: [f32; 3]) {
        let shift = Vector::from_array(center) - self.com();
        for p in &mut self.pos {
            *p += shift;
        }
        for p in &mut self.prev_step_pos {
            *p += shift;
        }
        self.vel.fill(Vector::ZERO);
        self.bonds.fill(None);
        self.peel_strands.fill(None);
        self.step_contact_samples.clear();
        self.step_impact_speed = 0.0;
        self.step_jump_launched = false;
        self.prev_contacts.clear();
        self.prev_ground_contacts = 0;
        self.was_grounded = false;
        self.jump_charge = 0.0;
        self.prev_jump_held = false;
        self.coyote_timer = 0.0;
        self.jump_buffer_timer = 0.0;
        self.sticky_suppress_timer = 0.0;
        self.jump_cut_active = false;
        self.player_jumped_arc = false;
        self.landing_squash_timer = 0.0;
        self.spring_snap_timer = 0.0;
    }
}

struct WorldFields {
    floor_collider: ColliderHandle,
    water_center: [f32; 3],
    water_half_extents: [f32; 3],
    sim_time: f32,
    vortex_center: Vector,
    vortex_radius: f32,
}

pub struct SoftPlaygroundWorld {
    world: PhysicsWorld,
    floor_collider: ColliderHandle,
    tracked_bodies: Vec<TrackedBody>,
    seesaw_body: RigidBodyHandle,
    counterweight_body: RigidBodyHandle,
    pendulum_body: RigidBodyHandle,
    gate_body: RigidBodyHandle,
    pivot_anchors: Vec<(RigidBodyHandle, Vector)>,
    goal_center: [f32; 3],
    goal_half_extents: [f32; 3],
    current_stage: usize,
    brick_bodies: Vec<RigidBodyHandle>,
    brick_bonds: Vec<BrickBond>,
    broken_brick_bonds: usize,
    bridge_links: Vec<BridgeLink>,
    broken_bridge_links: usize,
    wavemaker_body: RigidBodyHandle,
    buoyancy_bodies: Vec<BuoyancyBody>,
    vortex_debris_bodies: Vec<RigidBodyHandle>,
    water_center: [f32; 3],
    water_half_extents: [f32; 3],

    // Shared 42-node topology + player & autonomous companion XPBD creatures
    topology: SoftBodyTopology,
    player: SoftBodyState,
    companion: SoftBodyState,

    // Previous rigid body poses for smooth 60 Hz frame interpolation
    prev_body_poses: Vec<([f32; 3], [f32; 4])>,

    // Surface-anchored viscous slime residue & airborne droplets
    slime_decals: Vec<StoredSlimeDecal>,
    slime_droplets: Vec<StoredSlimeDroplet>,

    // Runtime & telemetry state
    input: CreatureInput,
    steps: u64,
    last_substep_us: f64,
    fault: Option<String>,
}

impl Default for SoftPlaygroundWorld {
    fn default() -> Self {
        Self::new()
    }
}

impl SoftPlaygroundWorld {
    pub fn new() -> Self {
        Self::build_world()
    }

    fn build_world() -> Self {
        let mut world = PhysicsWorld::new();
        world.integration_parameters.dt = SUBSTEP_DT;
        world.gravity = Vector::new(0.0, -9.81, 0.0);

        let mut tracked_bodies = Vec::new();
        let mut pivot_anchors = Vec::new();
        fn add_fixed(
            world: &mut PhysicsWorld,
            tracked_bodies: &mut Vec<TrackedBody>,
            center: [f32; 3],
            half: [f32; 3],
            angle_z: f32,
            friction: f32,
            kind: BodyKind,
        ) -> (RigidBodyHandle, ColliderHandle) {
            let rot = Quat::from_rotation_z(angle_z);
            let (body, collider) = world.insert(
                RigidBodyBuilder::fixed()
                    .translation(Vector::from_array(center))
                    .rotation(rot.to_scaled_axis()),
                ColliderBuilder::cuboid(half[0], half[1], half[2])
                    .friction(friction)
                    .restitution(0.05),
            );
            tracked_bodies.push(TrackedBody {
                handle: body,
                half_extents: half,
                kind,
            });
            (body, collider)
        }

        // Main floor across Zones 1..6b (-8.0..56.85 m, top at y=0.0; Zone 7 chasm opens past x=56.85)
        let (_floor_b, floor_collider) =
            add_fixed(&mut world, &mut tracked_bodies, [24.425, -0.5, 0.0], [32.425, 0.5, 2.2], 0.0, 0.85, BodyKind::Floor);

        // Zone 1: Landing bump + approach ramps
        add_fixed(&mut world, &mut tracked_bodies, [1.5, 0.14, 0.0], [0.65, 0.14, 1.4], 0.0, 0.85, BodyKind::Stone);
        add_fixed(&mut world, &mut tracked_bodies, [4.8, 0.65, 0.0], [1.9, 0.18, 1.4], 0.30, 0.88, BodyKind::Ramp);
        add_fixed(&mut world, &mut tracked_bodies, [7.4, 0.62, 0.0], [0.95, 0.62, 1.4], 0.0, 0.85, BodyKind::MossStone);

        // Zone 2: Hinged Seesaw Bridge on an exact pivot at (11.4, 1.32, 0.0)
        let (seesaw_pivot, seesaw_pivot_col) =
            add_fixed(&mut world, &mut tracked_bodies, [11.4, 1.32, 0.0], [0.14, 0.14, 1.46], 0.0, 0.5, BodyKind::Brass);
        world.colliders[seesaw_pivot_col].set_sensor(true);
        let (seesaw_body, _) = world.insert(
            RigidBodyBuilder::dynamic()
                .translation(Vector::new(11.4, 1.32, 0.0))
                .locked_axes(
                    LockedAxes::TRANSLATION_LOCKED_Z
                        | LockedAxes::ROTATION_LOCKED_X
                        | LockedAxes::ROTATION_LOCKED_Y,
                )
                .linear_damping(0.2)
                .angular_damping(0.35)
                .can_sleep(false),
            ColliderBuilder::cuboid(2.85, 0.14, 1.32)
                .mass(8.0)
                .friction(0.75),
        );
        tracked_bodies.push(TrackedBody {
            handle: seesaw_body,
            half_extents: [2.85, 0.14, 1.32],
            kind: BodyKind::Seesaw,
        });
        world.insert_impulse_joint(
            seesaw_pivot,
            seesaw_body,
            RevoluteJointBuilder::new(Vector::Z)
                .local_anchor1(Vector::ZERO)
                .local_anchor2(Vector::ZERO)
                .limits([-0.38, 0.38])
                .contacts_enabled(false),
        );
        pivot_anchors.push((seesaw_pivot, Vector::ZERO));

        // Counterweight crate resting on the right end of the seesaw
        let (counterweight_body, _) = world.insert(
            RigidBodyBuilder::dynamic()
                .translation(Vector::new(13.5, 1.95, 0.0))
                .locked_axes(
                    LockedAxes::TRANSLATION_LOCKED_Z
                        | LockedAxes::ROTATION_LOCKED_X
                        | LockedAxes::ROTATION_LOCKED_Y,
                )
                .ccd_enabled(true)
                .can_sleep(false),
            ColliderBuilder::cuboid(0.42, 0.42, 0.50)
                .mass(2.4)
                .friction(0.75)
                .restitution(0.05),
        );
        tracked_bodies.push(TrackedBody {
            handle: counterweight_body,
            half_extents: [0.42, 0.42, 0.50],
            kind: BodyKind::HeavyCrate,
        });

        // Zone 3: Narrow wedge funnel & 0.48 m squeeze chute (blocks full pressure, passes when soften=true)
        add_fixed(&mut world, &mut tracked_bodies, [18.5, 0.65, 0.0], [4.0, 0.65, 1.4], 0.0, 0.85, BodyKind::MossStone);
        add_fixed(&mut world, &mut tracked_bodies, [16.5, 2.58, 0.0], [1.8, 0.25, 1.4], -0.34, 0.40, BodyKind::Ramp);
        add_fixed(&mut world, &mut tracked_bodies, [20.0, 2.03, 0.0], [1.9, 0.25, 1.4], 0.0, 0.35, BodyKind::Stone);

        // Zone 4: 6 stacked dynamic crates + Hinged swinging gate
        let crate_specs = [
            ([24.1, 0.42, 0.0], 2.0),
            ([25.0, 0.42, 0.0], 2.0),
            ([25.9, 0.42, 0.0], 2.0),
            ([24.55, 1.26, 0.0], 1.8),
            ([25.45, 1.26, 0.0], 1.8),
            ([25.0, 2.10, 0.0], 1.6),
        ];
        for (idx, (pos, mass)) in crate_specs.into_iter().enumerate() {
            let (crate_b, _) = world.insert(
                RigidBodyBuilder::dynamic()
                    .translation(Vector::from_array(pos))
                    .locked_axes(
                        LockedAxes::TRANSLATION_LOCKED_Z
                            | LockedAxes::ROTATION_LOCKED_X
                            | LockedAxes::ROTATION_LOCKED_Y,
                    )
                    .ccd_enabled(true),
                ColliderBuilder::cuboid(0.42, 0.42, 0.48)
                    .mass(mass)
                    .friction(0.75)
                    .restitution(0.05),
            );
            tracked_bodies.push(TrackedBody {
                handle: crate_b,
                half_extents: [0.42, 0.42, 0.48],
                kind: if idx == 0 {
                    BodyKind::HeavyCrate
                } else {
                    BodyKind::WoodCrate
                },
            });
        }

        let (gate_beam, _) =
            add_fixed(&mut world, &mut tracked_bodies, [28.0, 2.55, 0.0], [0.22, 0.22, 1.42], 0.0, 0.7, BodyKind::Stone);
        let (gate_body, _) = world.insert(
            RigidBodyBuilder::dynamic()
                .translation(Vector::new(28.0, 1.38, 0.0))
                .locked_axes(
                    LockedAxes::TRANSLATION_LOCKED_Z
                        | LockedAxes::ROTATION_LOCKED_X
                        | LockedAxes::ROTATION_LOCKED_Y,
                )
                .angular_damping(0.35)
                .can_sleep(false),
            ColliderBuilder::cuboid(0.14, 0.90, 1.25)
                .mass(4.5)
                .friction(0.6),
        );
        tracked_bodies.push(TrackedBody {
            handle: gate_body,
            half_extents: [0.14, 0.90, 1.25],
            kind: BodyKind::Gate,
        });
        world.insert_impulse_joint(
            gate_beam,
            gate_body,
            RevoluteJointBuilder::new(Vector::Z)
                .local_anchor1(Vector::new(0.0, -0.25, 0.0))
                .local_anchor2(Vector::new(0.0, 0.92, 0.0))
                .limits([-1.45, 1.45])
                .contacts_enabled(false),
        );

        // Zone 5: Sticky climb wall + ceiling beam + 3D swinging pendulum + Goal shrine ledge
        add_fixed(&mut world, &mut tracked_bodies, [30.4, 1.75, 0.0], [0.42, 1.75, 1.4], 0.0, 0.90, BodyKind::Stone);
        let (ceiling_b, _) =
            add_fixed(&mut world, &mut tracked_bodies, [33.8, 4.90, 0.0], [3.2, 0.26, 1.4], 0.0, 0.90, BodyKind::MossStone);
        let (pendulum_body, _) = world.insert(
            RigidBodyBuilder::dynamic()
                .translation(Vector::new(34.5, 2.34, 0.0))
                .locked_axes(
                    LockedAxes::TRANSLATION_LOCKED_Z
                        | LockedAxes::ROTATION_LOCKED_X
                        | LockedAxes::ROTATION_LOCKED_Y,
                )
                .angvel(Vector::new(0.0, 0.0, 1.65))
                .linear_damping(0.04)
                .angular_damping(0.04)
                .can_sleep(false),
            ColliderBuilder::cuboid(0.45, 0.45, 0.60)
                .mass(6.0)
                .friction(0.85),
        );
        tracked_bodies.push(TrackedBody {
            handle: pendulum_body,
            half_extents: [0.45, 0.45, 0.60],
            kind: BodyKind::Pendulum,
        });
        world.insert_impulse_joint(
            ceiling_b,
            pendulum_body,
            RevoluteJointBuilder::new(Vector::Z)
                .local_anchor1(Vector::new(0.70, -0.26, 0.0))
                .local_anchor2(Vector::new(0.0, 2.30, 0.0))
                .contacts_enabled(false),
        );
        pivot_anchors.push((pendulum_body, Vector::new(0.0, 2.30, 0.0)));

        add_fixed(&mut world, &mut tracked_bodies, [39.2, 2.50, 0.0], [2.2, 0.30, 1.5], 0.0, 0.85, BodyKind::MossStone);

        // Zone 6a: Breakable mortar-bonded brick wall (2 columns x 3 rows, flush on y=0.0 floor)
        let mut brick_bodies = Vec::with_capacity(6);
        for &y in &[0.34_f32, 1.02, 1.70] {
            for &x in &[44.2_f32, 44.95] {
                let (brick_b, _) = world.insert(
                    RigidBodyBuilder::dynamic()
                        .translation(Vector::new(x, y, 0.0))
                        .locked_axes(
                            LockedAxes::TRANSLATION_LOCKED_Z
                                | LockedAxes::ROTATION_LOCKED_X
                                | LockedAxes::ROTATION_LOCKED_Y,
                        )
                        .ccd_enabled(true)
                        .linear_damping(0.25)
                        .angular_damping(0.35),
                    ColliderBuilder::cuboid(0.36, 0.34, 0.62)
                        .mass(1.45)
                        .friction(0.75)
                        .restitution(0.05),
                );
                tracked_bodies.push(TrackedBody {
                    handle: brick_b,
                    half_extents: [0.36, 0.34, 0.62],
                    kind: BodyKind::FragileBrick,
                });
                brick_bodies.push(brick_b);
            }
        }
        let mut brick_bonds = Vec::new();
        let mut add_brick_bond = |a: usize, b: usize, anchor: Vector| {
            let j = FixedJointBuilder::new()
                .local_anchor1(anchor)
                .local_anchor2(-anchor)
                .contacts_enabled(false);
            brick_bonds.push(BrickBond {
                joint: Some(world.insert_impulse_joint(brick_bodies[a], brick_bodies[b], j)),
            });
        };
        for row in 0..3 {
            let base = row * 2;
            add_brick_bond(base, base + 1, Vector::new(0.375, 0.0, 0.0));
            if row < 2 {
                add_brick_bond(base, base + 2, Vector::new(0.0, 0.34, 0.0));
                add_brick_bond(base + 1, base + 3, Vector::new(0.0, 0.34, 0.0));
            }
        }

        // Zone 6b: Interactive buoyant water basin (x=48.0..56.0, surface y=1.55) with underwater weir,
        // kinematic wavemaker paddle, and 3 multi-density buoyant rigid bodies
        add_fixed(&mut world, &mut tracked_bodies, [47.6, 0.80, 0.0], [0.45, 0.80, 1.4], 0.0, 0.85, BodyKind::Stone);
        add_fixed(&mut world, &mut tracked_bodies, [56.4, 0.80, 0.0], [0.45, 0.80, 1.4], 0.0, 0.85, BodyKind::Stone);
        add_fixed(&mut world, &mut tracked_bodies, [52.0, 1.60, 0.0], [0.50, 0.72, 1.4], 0.0, 0.65, BodyKind::MossStone);

        let (wavemaker_body, _) = world.insert(
            RigidBodyBuilder::kinematic_position_based()
                .translation(Vector::new(WAVEMAKER_BASE_X, 0.80, 0.0)),
            ColliderBuilder::cuboid(0.18, 0.78, 1.24)
                .friction(0.55)
                .restitution(0.05),
        );
        tracked_bodies.push(TrackedBody {
            handle: wavemaker_body,
            half_extents: [0.18, 0.78, 1.24],
            kind: BodyKind::Wavemaker,
        });

        let mut buoyancy_bodies = Vec::with_capacity(3);
        let float_specs = [
            ([50.65_f32, 1.38, -0.55], [0.24_f32, 0.14, 0.40], 0.55_f32, 2.35_f32, BodyKind::WoodFloat),
            ([53.45, 1.12, 0.48], [0.22, 0.18, 0.38], 1.10, 1.05, BodyKind::RubberBuoy),
            ([54.85, 1.20, -0.45], [0.20, 0.15, 0.36], 3.20, 0.32, BodyKind::IronAnchor),
        ];
        for (pos, half, mass, rel_buoyancy, kind) in float_specs {
            let (bh, _) = world.insert(
                RigidBodyBuilder::dynamic()
                    .translation(Vector::from_array(pos))
                    .locked_axes(
                        LockedAxes::TRANSLATION_LOCKED_Z
                            | LockedAxes::ROTATION_LOCKED_X
                            | LockedAxes::ROTATION_LOCKED_Y,
                    )
                    .linear_damping(0.25)
                    .angular_damping(0.45)
                    .can_sleep(false),
                ColliderBuilder::cuboid(half[0], half[1], half[2])
                    .mass(mass)
                    .friction(0.6)
                    .restitution(0.08),
            );
            tracked_bodies.push(TrackedBody {
                handle: bh,
                half_extents: half,
                kind,
            });
            buoyancy_bodies.push(BuoyancyBody {
                handle: bh,
                half_y: half[1],
                rel_buoyancy,
            });
        }

        // Zone 7: Tearable 6-plank dual-cable SpringJoint suspension bridge (x=56.85..65.89) over chasm
        let bridge_left_x = 56.85_f32;
        let bridge_right_x = 65.89_f32;
        let (bridge_left, _) =
            add_fixed(&mut world, &mut tracked_bodies, [bridge_left_x, 1.50, 0.0], [0.16, 0.14, 1.40], 0.0, 0.8, BodyKind::Brass);
        let (bridge_right, _) =
            add_fixed(&mut world, &mut tracked_bodies, [bridge_right_x, 1.50, 0.0], [0.16, 0.14, 1.40], 0.0, 0.8, BodyKind::Brass);
        let mut planks = Vec::with_capacity(6);
        for i in 0..6_usize {
            let cx = 57.77 + i as f32 * 1.44;
            let (pb, _) = world.insert(
                RigidBodyBuilder::dynamic()
                    .translation(Vector::new(cx, 1.50, 0.0))
                    .locked_axes(
                        LockedAxes::TRANSLATION_LOCKED_Z
                            | LockedAxes::ROTATION_LOCKED_X
                            | LockedAxes::ROTATION_LOCKED_Y,
                    )
                    .linear_damping(0.8)
                    .angular_damping(1.6)
                    .can_sleep(false),
                ColliderBuilder::cuboid(0.68, 0.11, 1.28)
                    .mass(0.85)
                    .friction(0.85)
                    .restitution(0.05),
            );
            tracked_bodies.push(TrackedBody {
                handle: pb,
                half_extents: [0.68, 0.11, 1.28],
                kind: BodyKind::BridgePlank,
            });
            planks.push(pb);
        }
        let mut bridge_links = Vec::with_capacity(14);
        let mut add_bridge_pair = |a: RigidBodyHandle, b: RigidBodyHandle, ax: f32, bx: f32| {
            for z in [-1.12_f32, 1.12] {
                let la = Vector::new(ax, 0.0, z);
                let lb = Vector::new(bx, 0.0, z);
                let j = SpringJointBuilder::new(0.08, 2200.0, 22.0)
                    .local_anchor1(la)
                    .local_anchor2(lb)
                    .contacts_enabled(false);
                bridge_links.push(BridgeLink {
                    joint: Some(world.insert_impulse_joint(a, b, j)),
                    body_a: a,
                    body_b: b,
                    anchor_a: la,
                    anchor_b: lb,
                });
            }
        };
        add_bridge_pair(bridge_left, planks[0], 0.16, -0.68);
        for k in 0..5 {
            add_bridge_pair(planks[k], planks[k + 1], 0.68, -0.68);
        }
        add_bridge_pair(planks[5], bridge_right, 0.68, -0.16);

        // Zone 8: Wind vortex deck (x=66.05..80.51, y_top=1.50), swirling debris & companion shrine
        let z8_start_x = 66.05_f32;
        let z8_end_x = 80.51_f32;
        let z8_half_x = (z8_end_x - z8_start_x) * 0.5;
        let z8_center_x = z8_start_x + z8_half_x;
        add_fixed(&mut world, &mut tracked_bodies, [z8_center_x, 0.75, 0.0], [z8_half_x, 0.75, 2.2], 0.0, 0.85, BodyKind::Stone);
        add_fixed(&mut world, &mut tracked_bodies, [80.20, 2.50, 0.0], [0.40, 1.20, 2.0], 0.0, 0.85, BodyKind::MossStone);
        let mut vortex_debris_bodies = Vec::with_capacity(3);
        for dpos in [
            [70.4_f32, 2.25, -0.55],
            [72.0, 2.75, 0.60],
            [73.1, 2.15, -0.35],
        ] {
            let (db, _) = world.insert(
                RigidBodyBuilder::dynamic()
                    .translation(Vector::from_array(dpos))
                    .linear_damping(0.35)
                    .angular_damping(0.35)
                    .can_sleep(false),
                ColliderBuilder::cuboid(0.22, 0.22, 0.22)
                    .mass(0.42)
                    .friction(0.6)
                    .restitution(0.15),
            );
            tracked_bodies.push(TrackedBody {
                handle: db,
                half_extents: [0.22, 0.22, 0.22],
                kind: BodyKind::VortexDebris,
            });
            vortex_debris_bodies.push(db);
        }

        let IcosphereTopology {
            nodes: base_nodes,
            triangles,
            edges,
            bend_edges,
            muscles,
        } = build_icosphere(REST_RADIUS);
        let loop_stencil = build_loop_stencil(&base_nodes, &triangles);
        let rest_volume = signed_volume(&base_nodes, &triangles);
        assert!(rest_volume > 0.0, "rest volume must be positive");

        let player = SoftBodyState::from_nodes(&base_nodes, START_CENTER);
        let companion = SoftBodyState::from_nodes(&base_nodes, COMPANION_SPAWN);
        let stage0 = stage_catalog()[0];

        let mut sim = Self {
            world,
            floor_collider,
            tracked_bodies,
            seesaw_body,
            counterweight_body,
            pendulum_body,
            gate_body,
            pivot_anchors,
            goal_center: stage0.goal_center,
            goal_half_extents: stage0.goal_half_extents,
            current_stage: 0,
            brick_bodies,
            brick_bonds,
            broken_brick_bonds: 0,
            bridge_links,
            broken_bridge_links: 0,
            wavemaker_body,
            buoyancy_bodies,
            vortex_debris_bodies,
            water_center: [52.0, 0.775, 0.0],
            water_half_extents: [4.0, 0.775, 1.38],
            topology: SoftBodyTopology {
                triangles,
                edges,
                bend_edges,
                muscles,
                rest_volume,
                loop_stencil,
            },
            player,
            companion,
            prev_body_poses: Vec::new(),
            slime_decals: Vec::new(),
            slime_droplets: Vec::new(),
            input: CreatureInput::default(),
            steps: 0,
            last_substep_us: 0.0,
            fault: None,
        };
        sim.snapshot_prev_bodies();
        sim
    }

    pub fn reset(&mut self) {
        let stage = self.current_stage;
        *self = Self::new();
        if stage != 0 {
            self.load_stage(stage);
        }
    }

    pub fn load_stage(&mut self, stage: usize) {
        let catalog = stage_catalog();
        let idx = stage.min(STAGE_COUNT - 1);
        *self = Self::new();
        let info = catalog[idx];
        self.current_stage = idx;
        self.goal_center = info.goal_center;
        self.goal_half_extents = info.goal_half_extents;
        self.player.place_at(info.spawn);
    }

    pub fn current_stage(&self) -> usize {
        self.current_stage
    }

    pub fn stage_info(&self) -> StageInfo {
        stage_catalog()[self.current_stage]
    }

    pub fn stage_won(&self) -> bool {
        if self.steps < 5 {
            return false;
        }
        let com = self.player.com();
        let margin = REST_RADIUS * 0.65;
        (com.x - self.goal_center[0]).abs() <= self.goal_half_extents[0] + margin
            && (com.y - self.goal_center[1]).abs() <= self.goal_half_extents[1] + margin
            && (com.z - self.goal_center[2]).abs() <= self.goal_half_extents[2] + margin
    }

    /// Relocates the creature center without modifying world contraptions (handy for focused tests).
    pub fn place_creature(&mut self, center: [f32; 3]) {
        self.player.place_at(center);
    }

    pub fn set_input(&mut self, input: CreatureInput) {
        self.input = input;
        if input.move_x.abs() > 0.1 {
            self.player.last_look_x = input.move_x.signum();
        }
    }

    pub fn step(&mut self) -> Result<(), String> {
        if let Some(err) = &self.fault {
            return Err(err.clone());
        }
        self.player.prev_step_pos.copy_from_slice(&self.player.pos);
        self.companion
            .prev_step_pos
            .copy_from_slice(&self.companion.pos);
        self.player.step_contact_samples.clear();
        self.player.step_impact_speed = 0.0;
        self.player.step_jump_launched = false;
        self.companion.step_contact_samples.clear();
        self.companion.step_impact_speed = 0.0;
        self.companion.step_jump_launched = false;
        self.snapshot_prev_bodies();

        for _ in 0..SUBSTEPS {
            let t0 = Instant::now();
            self.substep()?;
            let us = t0.elapsed().as_secs_f64() * 1_000_000.0;
            self.last_substep_us = if self.steps == 0 {
                us
            } else {
                self.last_substep_us * 0.9 + us * 0.1
            };
        }
        self.steps += 1;
        self.update_slime_effects();
        Ok(())
    }

    pub fn com(&self) -> Vector {
        self.player.com()
    }

    pub fn com_vel(&self) -> Vector {
        self.player.com_vel()
    }

    pub fn companion_com(&self) -> [f32; 3] {
        self.companion.com().to_array()
    }

    pub fn node_positions(&self) -> Vec<[f32; 3]> {
        self.player.pos.iter().map(|p| p.to_array()).collect()
    }

    pub fn wavemaker_x(&self) -> f32 {
        self.world.bodies[self.wavemaker_body]
            .position()
            .translation
            .x
    }

    pub fn vortex_info(&self) -> ([f32; 3], f32, usize) {
        (VORTEX_CENTER, VORTEX_RADIUS, self.player.vortex_nodes)
    }

    pub fn bridge_joint_lines(&self, alpha: f32) -> Vec<DebugSegment> {
        let _ = alpha;
        self.bridge_links
            .iter()
            .filter_map(|link| {
                link.joint?;
                let pa = self
                    .world
                    .bodies[link.body_a]
                    .position()
                    .transform_point(link.anchor_a);
                let pb = self
                    .world
                    .bodies[link.body_b]
                    .position()
                    .transform_point(link.anchor_b);
                Some(DebugSegment {
                    start: pa.to_array(),
                    end: pb.to_array(),
                    color: [0.95, 0.72, 0.25, 0.95],
                })
            })
            .collect()
    }

    pub fn goal_bounds(&self) -> ([f32; 3], [f32; 3]) {
        (self.goal_center, self.goal_half_extents)
    }

    pub fn water_bounds(&self) -> ([f32; 3], [f32; 3]) {
        (self.water_center, self.water_half_extents)
    }

    pub fn fragile_brick_positions(&self) -> Vec<[f32; 3]> {
        self.brick_bodies
            .iter()
            .map(|&h| self.world.bodies[h].position().translation.to_array())
            .collect()
    }

    pub fn pendulum_pivot_line(&self) -> PlaygroundJoint {
        let body = &self.world.bodies[self.pendulum_body];
        let a = body.position().transform_point(self.pivot_anchors[1].1);
        let b = body.position().translation;
        PlaygroundJoint {
            anchor_a: a.to_array(),
            anchor_b: b.to_array(),
        }
    }

    pub fn bodies(&self, alpha: f32) -> Vec<PlaygroundBody> {
        let a = alpha.clamp(0.0, 1.0);
        self.tracked_bodies
            .iter()
            .enumerate()
            .map(|(i, tb)| {
                let body = &self.world.bodies[tb.handle];
                let pos = body.position().translation;
                let rot = Quat::from_xyzw(
                    body.position().rotation.x,
                    body.position().rotation.y,
                    body.position().rotation.z,
                    body.position().rotation.w,
                )
                .normalize();
                let (p0, r0) = self
                    .prev_body_poses
                    .get(i)
                    .copied()
                    .unwrap_or((pos.to_array(), rot.to_array()));
                let ipos = Vector::from_array(p0).lerp(pos, a);
                let irot = Quat::from_array(r0).slerp(rot, a).normalize();
                PlaygroundBody {
                    position: ipos.to_array(),
                    rotation: irot.to_array(),
                    half_extents: tb.half_extents,
                    kind: tb.kind,
                }
            })
            .collect()
    }

    fn render_mesh_for(&self, state: &SoftBodyState, alpha: f32) -> Vec<SoftMeshVertex> {
        let a = alpha.clamp(0.0, 1.0);
        let interp: Vec<Vector> = state
            .prev_step_pos
            .iter()
            .zip(&state.pos)
            .map(|(&p0, &p1)| p0.lerp(p1, a))
            .collect();
        self.build_subdivided_mesh(&interp)
    }

    pub fn render_mesh(&self, alpha: f32) -> Vec<SoftMeshVertex> {
        self.render_mesh_for(&self.player, alpha)
    }

    pub fn companion_render_mesh(&self, alpha: f32) -> Vec<SoftMeshVertex> {
        self.render_mesh_for(&self.companion, alpha)
    }

    fn eye_poses_for(
        &self,
        state: &SoftBodyState,
        input: CreatureInput,
        alpha: f32,
    ) -> [EyePose; 2] {
        let a = alpha.clamp(0.0, 1.0);
        let interp: Vec<Vector> = state
            .prev_step_pos
            .iter()
            .zip(&state.pos)
            .map(|(&p0, &p1)| p0.lerp(p1, a))
            .collect();
        let com = interp.iter().copied().sum::<Vector>() / interp.len() as f32;
        let v = state.com_vel();
        let mesh = self.build_subdivided_mesh(&interp);
        let up = Vector::new((v.x * 0.03).clamp(-0.22, 0.22), 1.0, 0.0).normalize();
        let right = up.cross(Vector::Z).normalize();
        let gaze_shift = state.last_look_x * 0.26;
        let eye_r = if input.soften {
            0.072
        } else if input.inflate {
            0.105
        } else {
            0.090
        };
        let cast_eye = |side: f32| -> EyePose {
            let dir = (Vector::Z * 0.88 + up * 0.28 + right * (gaze_shift + side * 0.30)).normalize();
            let mut best_t = 0.0_f32;
            let mut best_hit = com + dir * (REST_RADIUS * 0.92);
            let mut best_n = dir;
            for tri in mesh.as_chunks::<3>().0 {
                let p0 = Vector::from_array(tri[0].position);
                let p1 = Vector::from_array(tri[1].position);
                let p2 = Vector::from_array(tri[2].position);
                if let Some(t) = ray_triangle(com, dir, p0, p1, p2)
                    && t > best_t
                {
                    best_t = t;
                    best_hit = com + dir * t;
                    let n = (p1 - p0).cross(p2 - p0).normalize_or_zero();
                    best_n = if n.dot(dir) >= 0.0 { n } else { dir };
                }
            }
            let sclera = best_hit + best_n * (eye_r * 0.22);
            let look_dir = (Vector::Z * 0.88 + up * 0.14 + right * (state.last_look_x * 0.32)).normalize();
            let pupil = sclera + look_dir * (eye_r * 0.62);
            EyePose {
                sclera_pos: sclera.to_array(),
                pupil_pos: pupil.to_array(),
                radius: eye_r,
            }
        };
        [cast_eye(-1.0), cast_eye(1.0)]
    }

    pub fn eye_poses(&self, alpha: f32) -> [EyePose; 2] {
        self.eye_poses_for(&self.player, self.input, alpha)
    }

    pub fn companion_eye_poses(&self, alpha: f32) -> [EyePose; 2] {
        self.eye_poses_for(&self.companion, CreatureInput::default(), alpha)
    }

    pub fn muscle_lines(&self, alpha: f32) -> Vec<DebugSegment> {
        let a = alpha.clamp(0.0, 1.0);
        self.topology
            .muscles
            .iter()
            .map(|m| {
                let pa = self.player.prev_step_pos[m.a].lerp(self.player.pos[m.a], a);
                let pb = self.player.prev_step_pos[m.b].lerp(self.player.pos[m.b], a);
                let ratio = pa.distance(pb) / m.rest_len.max(1e-4);
                let color = if ratio < 0.82 {
                    [1.0, 0.35, 0.18, 0.95]
                } else if ratio > 1.12 {
                    [0.35, 0.85, 1.0, 0.95]
                } else {
                    [0.25, 0.95, 0.45, 0.85]
                };
                DebugSegment {
                    start: pa.to_array(),
                    end: pb.to_array(),
                    color,
                }
            })
            .collect()
    }

    pub fn adhesion_tendrils(&self, alpha: f32) -> Vec<TendrilAnchor> {
        let a = alpha.clamp(0.0, 1.0);
        let mut out = Vec::new();
        for (i, bond) in self.player.bonds.iter().enumerate() {
            if let Some(bond) = bond
                && let Some(co) = self.world.colliders.get(bond.collider)
            {
                let p = self.player.prev_step_pos[i].lerp(self.player.pos[i], a);
                let anchor = co.position().transform_point(bond.local_anchor);
                let tension = (p.distance(anchor) / 0.55).clamp(0.0, 1.0);
                out.push(TendrilAnchor {
                    node_pos: p.to_array(),
                    wall_pos: anchor.to_array(),
                    tension,
                });
            }
        }
        out
    }

    pub fn viscous_peel_strands(&self, alpha: f32) -> Vec<PeelStrandVisual> {
        let a = alpha.clamp(0.0, 1.0);
        let mut out = Vec::new();
        for state in [&self.player, &self.companion] {
            if state.prev_ground_contacts >= 1 && state.com_vel().length() < 0.75 {
                continue;
            }
            let com = state.com();
            for (i, strand) in state.peel_strands.iter().enumerate() {
                let Some(strand) = strand else {
                    continue;
                };
                let Some((c_pos, c_rot)) = self.collider_interpolated_pose(strand.collider, a) else {
                    continue;
                };
                let p = state.prev_step_pos[i].lerp(state.pos[i], a);
                let anchor = c_pos + c_rot * strand.local_anchor;
                if state.prev_ground_contacts >= 1
                    && anchor.y < com.y - 0.12
                    && (p.x - anchor.x).abs() < 0.14
                {
                    continue;
                }
                let len = p.distance(anchor);
                let pulling_away =
                    len > NODE_RADIUS + 0.045 && state.vel[i].dot(p - anchor) > 0.35;
                if len > NODE_RADIUS + 0.075 || pulling_away {
                    out.push(PeelStrandVisual {
                        node_pos: p.to_array(),
                        surface_pos: anchor.to_array(),
                        tension: ((len - NODE_RADIUS) / (0.46 - NODE_RADIUS)).clamp(0.0, 1.0),
                        color: strand.color,
                    });
                }
            }
        }
        out
    }

    pub fn slime_decals(&self, alpha: f32) -> Vec<SlimeDecal> {
        let a = alpha.clamp(0.0, 1.0);
        let mut out = Vec::with_capacity(self.slime_decals.len());
        for d in &self.slime_decals {
            let Some((c_pos, c_rot)) = self.collider_interpolated_pose(d.collider, a) else {
                continue;
            };
            let world_pos = c_pos + c_rot * d.local_pos;
            let world_normal = (c_rot * d.local_normal).normalize_or(Vector::Y);
            let remaining = (d.max_age - d.age).max(0.0);
            let fade = (remaining / 4.0).clamp(0.0, 1.0);
            out.push(SlimeDecal {
                position: world_pos.to_array(),
                normal: world_normal.to_array(),
                radius: d.radius,
                stretch_x: d.stretch_x,
                thickness: d.thickness,
                color: d.color,
                alpha: fade * 0.88,
                seed: d.seed,
            });
        }
        out
    }

    pub fn slime_droplets(&self, alpha: f32) -> Vec<SlimeDroplet> {
        let a = alpha.clamp(0.0, 1.0);
        self.slime_droplets
            .iter()
            .map(|d| {
                let remaining = (d.max_age - d.age).max(0.0);
                let fade = (remaining / 0.45).clamp(0.0, 1.0);
                SlimeDroplet {
                    position: d.prev_pos.lerp(d.pos, a).to_array(),
                    velocity: d.vel.to_array(),
                    radius: d.radius,
                    color: d.color,
                    alpha: fade * 0.90,
                }
            })
            .collect()
    }

    fn collider_interpolated_pose(
        &self,
        collider: ColliderHandle,
        alpha: f32,
    ) -> Option<(Vector, Quat)> {
        let co = self.world.colliders.get(collider)?;
        let cur_p = co.position().translation;
        let cur_r = Quat::from_xyzw(
            co.position().rotation.x,
            co.position().rotation.y,
            co.position().rotation.z,
            co.position().rotation.w,
        )
        .normalize();
        if alpha >= 1.0 {
            return Some((cur_p, cur_r));
        }
        if let Some(bh) = co.parent()
            && let Some(idx) = self.tracked_bodies.iter().position(|tb| tb.handle == bh)
            && let Some(&(p0, r0)) = self.prev_body_poses.get(idx)
        {
            let ipos = Vector::from_array(p0).lerp(cur_p, alpha);
            let irot = Quat::from_array(r0).slerp(cur_r, alpha).normalize();
            return Some((ipos, irot));
        }
        Some((cur_p, cur_r))
    }

    fn update_slime_effects(&mut self) {
        for d in &mut self.slime_decals {
            d.age += STEP_DT;
        }
        let world = &self.world;
        self.slime_decals
            .retain(|d| d.age < d.max_age && world.colliders.get(d.collider).is_some());

        let player_color = state_slime_color(self.input);
        emit_slime_from_creature(
            &self.player,
            player_color,
            self.input.soften,
            self.steps,
            1,
            &self.world,
            &mut self.slime_decals,
            &mut self.slime_droplets,
        );
        let comp_color = [0.92, 0.16, 0.48, 1.0];
        emit_slime_from_creature(
            &self.companion,
            comp_color,
            false,
            self.steps,
            2,
            &self.world,
            &mut self.slime_decals,
            &mut self.slime_droplets,
        );

        let mut next_droplets = Vec::with_capacity(self.slime_droplets.len());
        for (d_idx, mut d) in self.slime_droplets.drain(..).enumerate() {
            d.prev_pos = d.pos;
            d.age += STEP_DT;
            if d.age >= d.max_age {
                continue;
            }
            if let Some(ch) = d.stuck_collider {
                let Some(co) = self.world.colliders.get(ch) else {
                    continue;
                };
                let c_rot = Quat::from_xyzw(
                    co.position().rotation.x,
                    co.position().rotation.y,
                    co.position().rotation.z,
                    co.position().rotation.w,
                )
                .normalize();
                let mut world_pos = co.position().transform_point(d.local_pos);
                let world_n = (c_rot * d.local_normal).normalize_or(Vector::Y);
                let t_down = (Vector::NEG_Y - world_n * (-world_n.y)).normalize_or(Vector::NEG_Y);
                world_pos += t_down * (0.48 * STEP_DT);
                let aabb = co.compute_aabb();
                if world_pos.y < aabb.mins.y - 0.02 || world_pos.y < -8.0 {
                    continue;
                }
                let proj = co.shape().project_point(co.position(), world_pos, false);
                let snapped_pos = proj.point + world_n * (d.radius * 0.45);
                d.pos = snapped_pos;
                d.vel = t_down * 0.55;
                d.local_pos = co.position().inverse_transform_point(proj.point);
                push_slime_decal(
                    &mut self.slime_decals,
                    &self.world,
                    ch,
                    proj.point,
                    world_n,
                    d.radius * 1.45,
                    0.85,
                    0.012,
                    d.color,
                    16.0,
                    hash01(self.steps * 23 + d_idx as u64),
                    0.11,
                );
                next_droplets.push(d);
                continue;
            }

            d.vel.y -= 13.5 * STEP_DT;
            d.vel *= 1.0 - 0.6 * STEP_DT;
            d.pos += d.vel * STEP_DT;
            if d.pos.y < -8.0 {
                continue;
            }
            let mut hit_info: Option<(ColliderHandle, Vector, Vector)> = None;
            for (ch, co) in self.world.colliders.iter() {
                if co.is_sensor() {
                    continue;
                }
                let aabb = co.compute_aabb();
                if d.pos.x < aabb.mins.x - d.radius
                    || d.pos.x > aabb.maxs.x + d.radius
                    || d.pos.y < aabb.mins.y - d.radius
                    || d.pos.y > aabb.maxs.y + d.radius
                    || d.pos.z < aabb.mins.z - d.radius
                    || d.pos.z > aabb.maxs.z + d.radius
                {
                    continue;
                }
                let proj = co.shape().project_point(co.position(), d.pos, false);
                if proj.is_inside || proj.point.distance(d.pos) <= d.radius {
                    let n = if proj.is_inside {
                        (proj.point - d.pos).normalize_or(Vector::Y)
                    } else {
                        (d.pos - proj.point).normalize_or(Vector::Y)
                    };
                    hit_info = Some((ch, proj.point, n));
                    break;
                }
            }
            if let Some((ch, pt, n)) = hit_info {
                if n.y.abs() < 0.45 {
                    let co = &self.world.colliders[ch];
                    let c_rot = Quat::from_xyzw(
                        co.position().rotation.x,
                        co.position().rotation.y,
                        co.position().rotation.z,
                        co.position().rotation.w,
                    )
                    .normalize();
                    let t_down = (Vector::NEG_Y - n * (-n.y)).normalize_or(Vector::NEG_Y);
                    d.stuck_collider = Some(ch);
                    d.local_pos = co.position().inverse_transform_point(pt);
                    d.local_normal = (c_rot.inverse() * n).normalize_or(Vector::Y);
                    d.pos = pt + n * (d.radius * 0.45);
                    d.prev_pos = d.pos;
                    d.vel = t_down * 0.55;
                    d.age = 0.0;
                    d.max_age = 1.1;
                    push_slime_decal(
                        &mut self.slime_decals,
                        &self.world,
                        ch,
                        pt,
                        n,
                        d.radius * 1.85,
                        1.05,
                        0.014,
                        d.color,
                        18.0,
                        hash01(self.steps * 19 + d_idx as u64),
                        0.08,
                    );
                    next_droplets.push(d);
                } else {
                    push_slime_decal(
                        &mut self.slime_decals,
                        &self.world,
                        ch,
                        pt,
                        n,
                        d.radius * 2.4,
                        1.08,
                        0.015,
                        d.color,
                        16.0,
                        hash01(self.steps * 19 + d_idx as u64),
                        0.12,
                    );
                }
            } else {
                next_droplets.push(d);
            }
        }
        self.slime_droplets = next_droplets;
        while self.slime_droplets.len() > 64 {
            self.slime_droplets.remove(0);
        }
    }

    pub fn adhesion_lines(&self, alpha: f32) -> Vec<DebugSegment> {
        let a = alpha.clamp(0.0, 1.0);
        let mut lines = Vec::new();
        for (i, bond) in self.player.bonds.iter().enumerate() {
            if let Some(bond) = bond
                && let Some(co) = self.world.colliders.get(bond.collider)
            {
                let p = self.player.prev_step_pos[i].lerp(self.player.pos[i], a);
                let anchor = co.position().transform_point(bond.local_anchor);
                lines.push(DebugSegment {
                    start: p.to_array(),
                    end: anchor.to_array(),
                    color: [0.85, 0.55, 1.0, 1.0],
                });
            }
        }
        lines
    }

    pub fn telemetry(&self) -> Telemetry {
        let com = self.player.com();
        let com_vel = self.player.com_vel();
        let mut min_y = f32::MAX;
        let mut max_y = f32::MIN;
        let mut min_z = f32::MAX;
        let mut max_z = f32::MIN;
        for p in &self.player.pos {
            min_y = min_y.min(p.y - NODE_RADIUS);
            max_y = max_y.max(p.y + NODE_RADIUS);
            min_z = min_z.min(p.z - NODE_RADIUS);
            max_z = max_z.max(p.z + NODE_RADIUS);
        }
        let seesaw_angle = body_angle_z(&self.world.bodies[self.seesaw_body]);
        let counterweight_pos = self.world.bodies[self.counterweight_body]
            .position()
            .translation
            .to_array();
        let pendulum_angle = body_angle_z(&self.world.bodies[self.pendulum_body]);
        let gate_angle = body_angle_z(&self.world.bodies[self.gate_body]);
        Telemetry {
            com: com.to_array(),
            com_vel: com_vel.to_array(),
            volume_ratio: self.player.current_volume_ratio,
            z_half_span: (max_z - min_z) * 0.5,
            y_half_span: (max_y - min_y) * 0.5,
            contact_count: self.player.prev_contacts.len(),
            bond_count: self.player.bonds.iter().filter(|b| b.is_some()).count(),
            jump_charge: self.player.jump_charge,
            steps: self.steps,
            substep_us: self.last_substep_us,
            seesaw_angle,
            counterweight_pos,
            pendulum_angle,
            gate_angle,
            broken_brick_bonds: self.broken_brick_bonds,
            submerged_nodes: self.player.submerged_nodes,
            broken_bridge_links: self.broken_bridge_links,
            wavemaker_x: self.wavemaker_x(),
            vortex_active_nodes: self.player.vortex_nodes,
            companion_com: self.companion.com().to_array(),
        }
    }

    fn snapshot_prev_bodies(&mut self) {
        self.prev_body_poses.clear();
        for tb in &self.tracked_bodies {
            let p = self.world.bodies[tb.handle].position();
            self.prev_body_poses.push((
                p.translation.to_array(),
                [p.rotation.x, p.rotation.y, p.rotation.z, p.rotation.w],
            ));
        }
    }

    fn companion_input(&self, sim_time: f32) -> CreatureInput {
        let p_com = self.player.com();
        let c_com = self.companion.com();
        let near_player = p_com.x > 64.5 && (p_com.x - c_com.x).abs() < 8.5;
        let move_x = if near_player {
            let desired = (p_com.x + 1.8).clamp(68.2, 78.6);
            ((desired - c_com.x) * 0.85).clamp(-0.9, 0.9)
        } else {
            let patrol_x = 75.4 + 2.1 * (sim_time * 0.65).sin();
            ((patrol_x - c_com.x) * 0.8).clamp(-0.75, 0.75)
        };
        let phase = (sim_time * 1.45) % 1.0;
        let jump = phase > 0.72 && phase < 0.84;
        CreatureInput {
            move_x,
            move_y: 0.0,
            jump,
            sticky: false,
            soften: false,
            inflate: near_player && self.input.inflate,
        }
    }

    fn substep(&mut self) -> Result<(), String> {
        let dt = SUBSTEP_DT;
        let sim_time = (self.steps as f32) * STEP_DT;

        // Kinematic wavemaker paddle oscillates across the left water boundary
        let paddle_x = WAVEMAKER_BASE_X + WAVEMAKER_AMPLITUDE * (sim_time * 3.1).sin();
        if let Some(wm) = self.world.bodies.get_mut(self.wavemaker_body) {
            wm.set_next_kinematic_translation(Vector::new(paddle_x, 0.80, 0.0));
        }

        // Traveling fluid wave buoyancy on the 3 multi-density Zone 6b rigid objects
        let w_min_x = self.water_center[0] - self.water_half_extents[0];
        let w_max_x = self.water_center[0] + self.water_half_extents[0];
        let w_base_y = self.water_center[1] + self.water_half_extents[1];
        for bb in &self.buoyancy_bodies {
            let Some(rb) = self.world.bodies.get_mut(bb.handle) else {
                continue;
            };
            let pos = rb.position().translation;
            if pos.x >= w_min_x && pos.x <= w_max_x {
                let eff_surf_y = wave_surface_y(w_base_y, pos.x, sim_time);
                let sub = ((eff_surf_y - (pos.y - bb.half_y)) / (2.0 * bb.half_y)).clamp(0.0, 1.0);
                if sub > 0.0 {
                    let mass = rb.mass();
                    let wave_x_push =
                        1.4 * ((pos.x - 48.2) * 1.65 - sim_time * 4.4).cos();
                    let lv = rb.linvel();
                    let av = rb.angvel();
                    let buoy_acc = Vector::new(
                        wave_x_push * sub - lv.x * (2.8 * sub),
                        9.81 * bb.rel_buoyancy * sub - lv.y * (3.6 * sub),
                        0.0,
                    );
                    rb.apply_impulse(buoy_acc * (mass * dt), true);
                    rb.apply_torque_impulse(-av * (mass * 1.4 * sub * dt), true);
                }
            }
        }

        // Procedural wind vortex forces on Zone 8 debris
        let vortex_c = Vector::from_array(VORTEX_CENTER);
        for &dbh in &self.vortex_debris_bodies {
            let Some(rb) = self.world.bodies.get_mut(dbh) else {
                continue;
            };
            let pos = rb.position().translation;
            let vel = rb.linvel();
            let mut acc = vortex_accel_at(pos, vortex_c, VORTEX_RADIUS, sim_time, 1.05);
            if pos.y < 3.4 {
                acc.y += (3.4 - pos.y) * 5.2;
            }
            // Gentle restoring force keeps orbiting debris inside visible Zone 8 channel
            acc.x += (vortex_c.x - pos.x) * 2.2 - vel.x * 0.65;
            acc.z += -pos.z * 8.5 - vel.z * 2.2;
            let mass = rb.mass();
            rb.apply_impulse(acc * (mass * dt), true);
        }

        let fields = WorldFields {
            floor_collider: self.floor_collider,
            water_center: self.water_center,
            water_half_extents: self.water_half_extents,
            sim_time,
            vortex_center: vortex_c,
            vortex_radius: VORTEX_RADIUS,
        };
        let p_input = self.input;
        let c_input = self.companion_input(sim_time);

        step_soft_body(
            &mut self.player,
            &self.topology,
            &mut self.world,
            &fields,
            p_input,
            0.0,
            state_slime_color(p_input),
        )?;
        step_soft_body(
            &mut self.companion,
            &self.topology,
            &mut self.world,
            &fields,
            c_input,
            0.25,
            [0.92, 0.16, 0.48, 1.0],
        )?;

        self.world.step();
        if self.steps >= 4 {
            for bond in &mut self.brick_bonds {
                if let Some(handle) = bond.joint
                    && let Some(joint) = self.world.impulse_joints.get(handle)
                {
                    let imp = Vector::new(joint.impulses[0], joint.impulses[1], joint.impulses[2]).length();
                    if imp.is_finite() && imp > 0.24 {
                        self.world.remove_impulse_joint(handle);
                        bond.joint = None;
                        self.broken_brick_bonds += 1;
                    }
                }
            }
        }
        if self.steps >= 20 {
            for link in &mut self.bridge_links {
                if let Some(handle) = link.joint
                    && let Some(joint) = self.world.impulse_joints.get(handle)
                {
                    let tension = joint.data.motors[0].impulse.max(0.0) / dt;
                    if tension.is_finite() && tension > 55.0 {
                        self.world.remove_impulse_joint(handle);
                        link.joint = None;
                        self.broken_bridge_links += 1;
                    }
                }
            }
        }

        if !self.world.quarantine().is_empty()
            || self
                .player
                .pos
                .iter()
                .chain(&self.player.vel)
                .chain(&self.companion.pos)
                .chain(&self.companion.vel)
                .any(|v| !v.is_finite())
        {
            let err = format!("softbody XPBD fault at step {}", self.steps);
            self.fault = Some(err.clone());
            return Err(err);
        }
        Ok(())
    }

    fn build_subdivided_mesh(&self, nodes: &[Vector]) -> Vec<SoftMeshVertex> {
        let mut verts = Vec::with_capacity(self.topology.loop_stencil.rows.len());
        for row in &self.topology.loop_stencil.rows {
            let mut p = Vector::ZERO;
            for &(idx, w) in row {
                p += nodes[idx] * w;
            }
            verts.push(p);
        }
        let mut normals = vec![Vector::ZERO; verts.len()];
        for &[a, b, c] in &self.topology.loop_stencil.triangles {
            let n = (verts[b] - verts[a]).cross(verts[c] - verts[a]);
            normals[a] += n;
            normals[b] += n;
            normals[c] += n;
        }
        for n in &mut normals {
            *n = n.normalize_or(Vector::Z);
        }
        let mut out = Vec::with_capacity(self.topology.loop_stencil.triangles.len() * 3);
        for &[a, b, c] in &self.topology.loop_stencil.triangles {
            for idx in [a, b, c] {
                // Push outward along normal to match physical node radius & close floor hover gap
                let pos = verts[idx] + normals[idx] * (NODE_RADIUS * 0.95);
                out.push(SoftMeshVertex {
                    position: pos.to_array(),
                    normal: normals[idx].to_array(),
                });
            }
        }
        out
    }
}

fn wave_surface_y(base_y: f32, x: f32, sim_time: f32) -> f32 {
    base_y
        + 0.095 * ((x - 48.2) * 1.65 - sim_time * 4.4).sin()
        + 0.032 * ((x - 48.2) * 3.1 + sim_time * 2.6).cos()
}

fn vortex_accel_at(pos: Vector, center: Vector, radius: f32, sim_time: f32, gain: f32) -> Vector {
    let rel = pos - center;
    let d = rel.length();
    if d >= radius {
        return Vector::ZERO;
    }
    let falloff = (1.0 - d / radius).powf(1.2);
    let r_xy = (rel.x * rel.x + rel.y * rel.y).sqrt().max(0.35);
    let tangent = Vector::new(
        -rel.y / r_xy,
        rel.x / r_xy,
        0.30 * (sim_time * 3.2 + pos.x * 0.9).sin(),
    );
    let swirl = tangent * (16.5 * gain);
    let updraft = Vector::new(0.0, 9.2 * gain, 0.0);
    (swirl + updraft) * falloff
}

fn state_slime_color(input: CreatureInput) -> [f32; 4] {
    if input.soften {
        [0.04, 0.44, 0.88, 1.0]
    } else if input.inflate {
        [0.88, 0.36, 0.05, 1.0]
    } else {
        [0.04, 0.48, 0.14, 1.0]
    }
}

fn hash01(seed: u64) -> f32 {
    let mut x = seed ^ 0x9e37_79b9_7f4a_7c15;
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^= x >> 31;
    ((x >> 40) as f32) / 16_777_216.0
}

#[allow(clippy::too_many_arguments)]
fn push_slime_decal(
    decals: &mut Vec<StoredSlimeDecal>,
    world: &PhysicsWorld,
    collider: ColliderHandle,
    world_pos: Vector,
    world_normal: Vector,
    radius: f32,
    stretch_x: f32,
    thickness: f32,
    color: [f32; 4],
    max_age: f32,
    seed: f32,
    min_spacing: f32,
) {
    let Some(co) = world.colliders.get(collider) else {
        return;
    };
    let mut local_pos = co.position().inverse_transform_point(world_pos);
    let rot = Quat::from_xyzw(
        co.position().rotation.x,
        co.position().rotation.y,
        co.position().rotation.z,
        co.position().rotation.w,
    )
    .normalize();
    let local_normal = (rot.inverse() * world_normal).normalize_or(Vector::Y);

    let mut final_radius = radius;
    let mut final_stretch_x = stretch_x;
    if let Some(cuboid) = co.shape().as_cuboid() {
        let he = cuboid.half_extents;
        // Align tangent bounds (u -> decal X, v -> decal Z) with BoxPose's rotation_arc(Y, normal)
        let (span_u, span_v, u_axis, v_axis) = if local_normal.y.abs() > 0.5 {
            (he.x, he.z, 0_usize, 2_usize)
        } else if local_normal.x.abs() > 0.5 {
            (he.y, he.z, 1_usize, 2_usize)
        } else {
            (he.x, he.y, 0_usize, 1_usize)
        };
        if span_u < 0.12 || span_v < 0.12 {
            return;
        }
        let mut lp = local_pos.to_array();
        let pull_u = (span_u - 0.07).max(0.0);
        let pull_v = (span_v - 0.07).max(0.0);
        lp[u_axis] = lp[u_axis].clamp(-pull_u, pull_u);
        lp[v_axis] = lp[v_axis].clamp(-pull_v, pull_v);
        local_pos = Vector::from_array(lp);

        let max_ru = (span_u - lp[u_axis].abs() - 0.02).min(span_u * 0.82);
        let max_rv = (span_v - lp[v_axis].abs() - 0.02).min(span_v * 0.82);
        if max_ru < 0.045 || max_rv < 0.045 {
            return;
        }
        final_radius = radius.min(max_rv);
        final_stretch_x = ((radius * stretch_x).min(max_ru) / final_radius).clamp(0.45, 1.85);
    }

    if min_spacing > 0.0 {
        let min_sq = min_spacing * min_spacing;
        if decals
            .iter()
            .any(|d| d.collider == collider && d.local_pos.distance_squared(local_pos) < min_sq)
        {
            return;
        }
    }
    decals.push(StoredSlimeDecal {
        collider,
        local_pos,
        local_normal,
        radius: final_radius,
        stretch_x: final_stretch_x,
        thickness,
        color,
        age: 0.0,
        max_age,
        seed,
    });
    while decals.len() > 240 {
        decals.remove(0);
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_slime_from_creature(
    state: &SoftBodyState,
    body_color: [f32; 4],
    soften: bool,
    step_idx: u64,
    tag: u64,
    world: &PhysicsWorld,
    decals: &mut Vec<StoredSlimeDecal>,
    droplets: &mut Vec<StoredSlimeDroplet>,
) {
    let com = state.com();
    let com_vel = state.com_vel();
    let spawn_droplets = |origin: Vector,
                          n: Vector,
                          count: usize,
                          spread_x: f32,
                          base_vy: f32,
                          max_age: f32,
                          seed_salt: u64,
                          droplets: &mut Vec<StoredSlimeDroplet>| {
        for k in 0..count {
            let s0 = hash01(step_idx * 131 + tag * 17 + seed_salt + k as u64 * 29);
            let s1 = hash01(step_idx * 257 + tag * 31 + seed_salt + k as u64 * 53);
            let s2 = hash01(step_idx * 389 + tag * 43 + seed_salt + k as u64 * 71);
            let vel = Vector::new(
                (s0 * 2.0 - 1.0) * spread_x + com_vel.x * 0.35,
                base_vy + s1 * 2.4,
                (s2 * 2.0 - 1.0) * 1.2,
            );
            let pos = origin + n * 0.08;
            let rad = if soften {
                0.022 + s2 * 0.016
            } else {
                0.032 + s2 * 0.050
            };
            droplets.push(StoredSlimeDroplet {
                pos,
                prev_pos: pos,
                vel,
                radius: rad,
                color: body_color,
                age: 0.0,
                max_age,
                stuck_collider: None,
                local_pos: Vector::ZERO,
                local_normal: Vector::Y,
            });
        }
    };

    if !state.step_contact_samples.is_empty() && state.submerged_nodes < 12 {
        let primary_ch = state.step_contact_samples[0].0;
        let mut sum_p = Vector::ZERO;
        let mut sum_n = Vector::ZERO;
        let mut count = 0_usize;
        for &(ch, p, n) in &state.step_contact_samples {
            if ch == primary_ch {
                sum_p += p;
                sum_n += n;
                count += 1;
            }
        }
        let avg_pos = sum_p / count.max(1) as f32;
        let avg_n = sum_n.normalize_or(Vector::Y);

        if state.step_impact_speed > 1.8 {
            let splat_r = (0.38 + (state.step_impact_speed - 1.8) * 0.055).clamp(0.40, 0.58);
            push_slime_decal(
                decals,
                world,
                primary_ch,
                avg_pos,
                avg_n,
                splat_r,
                1.18,
                0.022,
                body_color,
                26.0,
                hash01(step_idx * 97 + tag),
                0.08,
            );
            for k in 0..3 {
                let s0 = hash01(step_idx * 173 + tag * 19 + k as u64 * 41);
                let s1 = hash01(step_idx * 211 + tag * 29 + k as u64 * 67);
                let t_ang = std::f32::consts::TAU * (k as f32 / 3.0 + s0 * 0.25);
                let dist_off = 0.28 + s1 * 0.24;
                let off_pos = avg_pos + Vector::new(t_ang.cos() * dist_off, 0.0, t_ang.sin() * dist_off);
                push_slime_decal(
                    decals,
                    world,
                    primary_ch,
                    off_pos,
                    avg_n,
                    0.09 + s0 * 0.07,
                    1.15,
                    0.015,
                    body_color,
                    20.0,
                    hash01(step_idx * 149 + k as u64),
                    0.08,
                );
            }
            let drop_count = (6 + ((state.step_impact_speed - 1.8) as usize).min(3)).min(9);
            spawn_droplets(avg_pos, avg_n, drop_count, 2.8, 1.6, 2.2, 11, droplets);
        } else if state.step_jump_launched {
            spawn_droplets(avg_pos, avg_n, 4, 2.0, 1.2, 2.0, 23, droplets);
        }

        let r_jit = 0.72 + hash01(step_idx * 41 + tag) * 0.56;
        let smear_r = if soften { 0.28 * r_jit } else { 0.22 * r_jit };
        let stretch_x = (1.25 + com_vel.x.abs() * 0.10).clamp(1.25, 1.85);
        push_slime_decal(
            decals,
            world,
            primary_ch,
            avg_pos,
            avg_n,
            smear_r,
            stretch_x,
            0.016,
            body_color,
            22.0,
            hash01(step_idx * 61 + tag),
            0.16,
        );
        if step_idx.is_multiple_of(3) {
            let s0 = hash01(step_idx * 89 + tag);
            let s1 = hash01(step_idx * 107 + tag);
            let side_x = (s0 - 0.5) * 0.36;
            let side_z = if s1 > 0.5 { 1.0 } else { -1.0 } * (0.14 + s1 * 0.10);
            push_slime_decal(
                decals,
                world,
                primary_ch,
                avg_pos + Vector::new(side_x, 0.0, side_z),
                avg_n,
                0.06 + s0 * 0.05,
                1.12,
                0.012,
                body_color,
                18.0,
                hash01(step_idx * 193 + tag),
                0.09,
            );
        }
    } else if state.step_jump_launched && state.submerged_nodes < 12 {
        spawn_droplets(
            com - Vector::Y * 0.38,
            Vector::Y,
            3,
            1.8,
            0.8,
            1.8,
            37,
            droplets,
        );
    }

    while droplets.len() > 64 {
        droplets.remove(0);
    }
}

fn step_soft_body(
    state: &mut SoftBodyState,
    topology: &SoftBodyTopology,
    world: &mut PhysicsWorld,
    fields: &WorldFields,
    input: CreatureInput,
    z_target: f32,
    body_color: [f32; 4],
) -> Result<(), String> {
    let dt = SUBSTEP_DT;
    let com = state.com();
    let com_vel = state.com_vel();
    let in_contact = !state.prev_contacts.is_empty();
    let bonded_count = state.bonds.iter().filter(|b| b.is_some()).count();
    let grounded = state.prev_ground_contacts >= 1;
    let w_min_x = fields.water_center[0] - fields.water_half_extents[0];
    let w_max_x = fields.water_center[0] + fields.water_half_extents[0];
    let w_surface_y = fields.water_center[1] + fields.water_half_extents[1];

    if !input.sticky {
        state.bonds.fill(None);
    }
    if input.move_x.abs() > 0.1 {
        state.last_look_x = input.move_x.signum();
    }

    // Update coyote time, jump buffer, landing squash & release timers
    state.sticky_suppress_timer = (state.sticky_suppress_timer - dt).max(0.0);
    state.spring_snap_timer = (state.spring_snap_timer - dt).max(0.0);
    state.landing_squash_timer = (state.landing_squash_timer - dt).max(0.0);
    if grounded {
        if !state.was_grounded && com_vel.y < -1.8 {
            state.landing_squash_timer = 0.28;
            state.step_impact_speed = state.step_impact_speed.max(-com_vel.y);
        }
        state.coyote_timer = 0.11;
        if state.spring_snap_timer <= 0.08 {
            state.jump_cut_active = false;
            state.player_jumped_arc = false;
        }
    } else {
        state.coyote_timer = (state.coyote_timer - dt).max(0.0);
    }
    if com_vel.y <= 0.0 {
        state.jump_cut_active = false;
    }

    let jump_pressed = input.jump && !state.prev_jump_held;
    state.prev_jump_held = input.jump;
    if jump_pressed {
        state.jump_buffer_timer = 0.14;
    } else {
        state.jump_buffer_timer = (state.jump_buffer_timer - dt).max(0.0);
    }

    // Immediate jump execution: ground/coyote -> sticky wall-jump -> water-surface leap
    let mut jump_impulse: Option<Vector> = None;
    if state.jump_buffer_timer > 0.0 {
        let cancel_fall = -com_vel.y.min(0.0);
        if grounded || state.coyote_timer > 0.0 {
            let mut ground_n = Vector::ZERO;
            for &(_, n) in &state.prev_contacts {
                if n.y > 0.35 {
                    ground_n += n;
                }
            }
            let avg_n = if ground_n.length_squared() > 1e-6 {
                ground_n.normalize()
            } else {
                Vector::Y
            };
            let dir = (avg_n * 0.22 + Vector::Y * 0.96 + Vector::X * input.move_x * 0.18).normalize();
            jump_impulse = Some(dir * 9.15 + Vector::Y * cancel_fall);
            state.spring_snap_timer = 0.16;
            state.jump_cut_active = true;
            state.player_jumped_arc = true;
            state.coyote_timer = 0.0;
            state.jump_buffer_timer = 0.0;
            state.bonds.fill(None);
        } else if bonded_count >= 1 {
            let mut wall_n = Vector::ZERO;
            for &(_, n) in &state.prev_contacts {
                wall_n += n;
            }
            if wall_n.length_squared() <= 1e-6 {
                for b in state.bonds.iter().flatten() {
                    if let Some(co) = world.colliders.get(b.collider) {
                        wall_n += com - co.position().transform_point(b.local_anchor);
                    }
                }
            }
            if wall_n.x.abs() < 0.25 {
                wall_n.x = -state.last_look_x * 0.65;
            }
            let away = wall_n.normalize_or(Vector::Y);
            let dir = (away * 0.62 + Vector::Y * 0.94).normalize();
            jump_impulse = Some(dir * 8.85 + Vector::Y * cancel_fall);
            state.sticky_suppress_timer = 0.16;
            state.spring_snap_timer = 0.16;
            state.jump_cut_active = true;
            state.player_jumped_arc = true;
            state.jump_buffer_timer = 0.0;
            state.bonds.fill(None);
        } else if state.submerged_nodes >= 1 && !input.soften && com.y > w_surface_y - 0.85 {
            jump_impulse = Some(Vector::new(input.move_x * 2.4, 9.4 + cancel_fall, 0.0));
            state.spring_snap_timer = 0.14;
            state.jump_cut_active = true;
            state.player_jumped_arc = true;
            state.jump_buffer_timer = 0.0;
        }
    }
    state.jump_charge = (state.jump_buffer_timer / 0.14).clamp(0.0, 1.0);

    if input.move_x.abs() > 0.05 && (in_contact || bonded_count > 0) {
        state.wave_phase += input.move_x * dt * 4.5;
    }

    // Compute per-node forces & semi-implicit Euler prediction
    let mut grav_scale = if input.inflate {
        1.45
    } else if input.soften {
        0.95
    } else {
        1.14
    };
    if !grounded && bonded_count == 0 && state.submerged_nodes == 0 {
        if state.jump_cut_active && com_vel.y > 0.6 && !input.jump {
            grav_scale *= 2.25;
        } else if state.player_jumped_arc && com_vel.y < -0.4 {
            grav_scale *= 1.32;
        }
    }
    let z_center_acc = -32.0 * (com.z - z_target) - 6.5 * com_vel.z;
    let max_vx = if input.inflate {
        6.0
    } else if input.soften {
        5.2
    } else {
        3.9
    };
    let (drive_acc_x, torque_gain, auto_brake_acc_x) = if input.move_x.abs() > 0.05 {
        let reversing = com_vel.x * input.move_x < -0.25;
        let along = com_vel.x * input.move_x.signum();
        let taper = if reversing {
            1.0
        } else {
            ((max_vx - along) / 1.8).clamp(0.0, 1.0)
        };
        let base_drive = if in_contact || bonded_count > 0 {
            let d = if input.soften {
                20.0
            } else if bonded_count > 0 || input.inflate {
                17.5
            } else {
                13.0
            };
            if reversing { d * 2.4 } else { d }
        } else {
            let d = 11.0;
            if reversing { d * 1.45 } else { d }
        };
        let base_torque = if in_contact {
            let t = if input.inflate {
                34.0
            } else if input.soften {
                8.0
            } else {
                0.0
            };
            if reversing { t * 1.6 } else { t }
        } else if input.inflate {
            3.0
        } else {
            0.0
        };
        (input.move_x * base_drive * taper, input.move_x * base_torque * taper, 0.0)
    } else if (grounded || state.coyote_timer > 0.0) && bonded_count == 0 && state.submerged_nodes == 0 {
        let brake_t = if input.inflate || input.soften {
            -com_vel.x * 24.0
        } else {
            0.0
        };
        (0.0, brake_t, -com_vel.x * 18.0)
    } else if !in_contact && bonded_count == 0 && state.submerged_nodes == 0 {
        (0.0, 0.0, -com_vel.x * 1.1)
    } else {
        (0.0, 0.0, 0.0)
    };
    let vortex_gain = if input.soften {
        1.35
    } else if input.inflate {
        0.28
    } else {
        0.90
    };

    let mut prev_pos = state.pos.clone();
    let mut submerged = 0_usize;
    let mut vortex_hits = 0_usize;

    for i in 0..state.pos.len() {
        let p = state.pos[i];
        let eff_surf_y = wave_surface_y(w_surface_y, p.x, fields.sim_time);
        let in_water = p.x >= w_min_x && p.x <= w_max_x && p.y <= eff_surf_y;
        let mut acc = world.gravity * grav_scale;
        acc.z += z_center_acc;

        let r_xy = Vector::new(p.x - com.x, p.y - com.y, 0.0);
        acc += Vector::new(r_xy.y, -r_xy.x, 0.0) * torque_gain;
        let crawl_shear = if input.move_x.abs() > 0.05 && (in_contact || bonded_count > 0) && !input.inflate {
            let h_t = ((p.y - com.y) / REST_RADIUS * 0.5 + 0.5).clamp(0.0, 1.0);
            0.90 + 0.20 * h_t
        } else {
            1.0
        };
        acc.x += drive_acc_x * crawl_shear + auto_brake_acc_x;
        if in_contact
            && grounded
            && !input.inflate
            && !input.soften
            && !state.player_jumped_arc
        {
            let skirt_t = ((com.y - p.y) / 0.22).clamp(0.0, 1.0);
            if skirt_t > 0.0 {
                acc.y -= 5.8 * skirt_t;
                let rad_xz = Vector::new(p.x - com.x, 0.0, p.z - com.z);
                let r_len = rad_xz.length();
                if r_len > 1e-4 {
                    acc += (rad_xz / r_len) * (2.8 * skirt_t);
                }
            }
        }
        if bonded_count > 0 || input.sticky {
            acc.y += input.move_y * 17.5;
        }
        if in_water {
            submerged += 1;
            let depth = (eff_surf_y - p.y).clamp(0.0, 1.2);
            let buoyancy_acc = if input.soften {
                2.5 * depth.min(0.45)
            } else if input.inflate {
                25.0 * depth.min(0.85) + 12.5
            } else {
                17.0 * depth.min(0.85) + 6.5
            };
            acc.y += buoyancy_acc;
            acc.x += input.move_x * 11.5
                + 0.95 * ((p.x - 48.2) * 1.65 - fields.sim_time * 4.4).cos();
            acc.y += input.move_y * 9.5;
        }
        let va = vortex_accel_at(
            p,
            fields.vortex_center,
            fields.vortex_radius,
            fields.sim_time,
            vortex_gain,
        );
        if va.length_squared() > 0.05 {
            vortex_hits += 1;
            acc += va;
        }

        if let Some(dv) = jump_impulse {
            state.vel[i] += dv;
        }
        state.vel[i] += acc * dt;
        let drag = if in_water && !(state.player_jumped_arc && state.vel[i].y > 1.5) {
            4.2
        } else if bonded_count > 0 && input.move_x.abs() <= 0.05 && input.move_y.abs() <= 0.05 {
            4.5
        } else if grounded && !input.inflate && !input.soften && !state.player_jumped_arc {
            1.5
        } else {
            0.55
        };
        state.vel[i] *= 1.0 - drag * dt;
        state.pos[i] += state.vel[i] * dt;
    }
    state.submerged_nodes = submerged;
    state.vortex_nodes = vortex_hits;

    if let Some(dv) = jump_impulse {
        state.step_jump_launched = true;
        let total_launch_j = dv * TOTAL_MASS;
        let dyn_hits: Vec<(RigidBodyHandle, Vector)> = state
            .prev_contacts
            .iter()
            .filter_map(|&(ch, _)| {
                let co = world.colliders.get(ch)?;
                let bh = co.parent()?;
                if world.bodies.get(bh)?.is_dynamic() {
                    Some((bh, com))
                } else {
                    None
                }
            })
            .collect();
        if !dyn_hits.is_empty() {
            let per_body = -total_launch_j / dyn_hits.len() as f32;
            for (bh, pt) in dyn_hits {
                if let Some(rb) = world.bodies.get_mut(bh) {
                    rb.apply_impulse_at_point(per_body, pt, true);
                }
            }
        }
    }

    let (alpha_edge, alpha_bend, alpha_muscle, alpha_vol, pressure_scale, friction_mu) =
        if input.soften {
            (4.5e-3 / (dt * dt), 2.5e-2 / (dt * dt), 1.8e-3 / (dt * dt), 6.0e-4 / (dt * dt), 0.36, 0.06)
        } else if input.inflate {
            (1.6e-4 / (dt * dt), 1.0e-3 / (dt * dt), 2.2e-4 / (dt * dt), 1.0e-5 / (dt * dt), 1.40, 0.92)
        } else {
            let normal_mu = if input.move_x.abs() > 0.05 { 0.0 } else { 1.15 };
            (1.8e-3 / (dt * dt), 2.8e-2 / (dt * dt), 2.2e-3 / (dt * dt), 1.8e-5 / (dt * dt), 0.96, normal_mu)
        };
    let alpha_stick = 1.4e-4 / (dt * dt);

    let mut lambda_edge = vec![0.0_f32; topology.edges.len()];
    let mut lambda_bend = vec![0.0_f32; topology.bend_edges.len()];
    let mut lambda_muscle = vec![0.0_f32; topology.muscles.len()];
    let mut lambda_vol = 0.0_f32;

    let mut node_contact_dp_n = vec![Vector::ZERO; state.pos.len()];
    let mut node_contact_collider: Vec<Option<(ColliderHandle, Vector, Vector)>> =
        vec![None; state.pos.len()];
    let mut body_reaction_impulses: Vec<(RigidBodyHandle, Vector, Vector)> = Vec::new();

    for iter in 0..SOLVER_ITERS {
        for (ei, edge) in topology.edges.iter().enumerate() {
            let mut rest = edge.rest_len;
            if input.move_x.abs() > 0.1 && in_contact {
                let mid_y = 0.5 * (state.pos[edge.a].y + state.pos[edge.b].y);
                let w_mask = ((com.y + 0.06 - mid_y) / 0.20).clamp(0.0, 1.0);
                if w_mask > 0.0 {
                    let mx = 0.5 * (state.pos[edge.a].x + state.pos[edge.b].x);
                    rest *= 1.0 + 0.035 * w_mask * (state.wave_phase - mx * 2.6).sin();
                }
            }
            solve_distance(
                &mut state.pos,
                edge.a,
                edge.b,
                rest,
                alpha_edge,
                &mut lambda_edge[ei],
            );
        }

        for (bi, edge) in topology.bend_edges.iter().enumerate() {
            solve_distance(
                &mut state.pos,
                edge.a,
                edge.b,
                edge.rest_len,
                alpha_bend,
                &mut lambda_bend[bi],
            );
        }

        let snap_t = state.spring_snap_timer / 0.16;
        let squash_t = state.landing_squash_timer / 0.28;
        let is_slumped_mound = (grounded || state.coyote_timer > 0.0) && !state.player_jumped_arc;
        for (mi, m) in topology.muscles.iter().enumerate() {
            let cur_delta = state.pos[m.a] - state.pos[m.b];
            let cur_len = cur_delta.length().max(1e-4);
            let cur_abs_y = (cur_delta.y / cur_len).abs();
            let v_t = ((cur_abs_y - 0.25) / 0.45).clamp(0.0, 1.0);
            let blend = |h: f32, v: f32| h + (v - h) * v_t;
            let mut scale = if input.soften {
                let sv_t = ((m.abs_dir_y.max(cur_abs_y) - 0.25) / 0.40).clamp(0.0, 1.0);
                1.25 + (0.26 - 1.25) * sv_t
            } else if input.inflate {
                1.16
            } else if is_slumped_mound {
                blend(1.22, 0.66)
            } else if bonded_count == 0
                && ((snap_t > 0.0 && state.spring_snap_timer <= 0.12) || com_vel.y > 1.2)
            {
                blend(0.86, 1.28)
            } else if bonded_count == 0 && com_vel.y < -2.2 {
                blend(0.94, 1.12)
            } else {
                blend(1.06, 0.88)
            };
            if squash_t > 0.0 && !input.inflate {
                scale *= blend(1.0 + 0.22 * squash_t, 1.0 - 0.34 * squash_t);
            } else if snap_t > 0.0 {
                scale *= blend(1.0 - 0.10 * snap_t, 1.0 + 0.22 * snap_t);
            }
            let anchor_inv = |y: f32| {
                if is_slumped_mound && !input.soften && !input.inflate {
                    let a_t = ((com.y - y) / 0.18).clamp(0.0, 1.0);
                    NODE_INV_MASS * (1.0 - 0.84 * a_t)
                } else {
                    NODE_INV_MASS
                }
            };
            let inv_a = anchor_inv(state.pos[m.a].y);
            let inv_b = anchor_inv(state.pos[m.b].y);
            solve_distance_weighted(
                &mut state.pos,
                m.a,
                m.b,
                m.rest_len * scale,
                [inv_a, inv_b],
                alpha_muscle,
                &mut lambda_muscle[mi],
            );
        }

        solve_volume(
            &mut state.pos,
            &topology.triangles,
            topology.rest_volume * pressure_scale,
            alpha_vol,
            &mut lambda_vol,
        );

        if input.sticky && state.sticky_suppress_timer <= 0.0 {
            for i in 0..state.pos.len() {
                let Some(bond) = state.bonds[i] else {
                    continue;
                };
                let Some(co) = world.colliders.get(bond.collider) else {
                    state.bonds[i] = None;
                    continue;
                };
                let target = co.position().transform_point(bond.local_anchor);
                let delta = target - state.pos[i];
                let dist = delta.length();
                if dist > 0.42 {
                    state.bonds[i] = None;
                    continue;
                }
                if dist > 1e-6 {
                    let w_body = bond
                        .body
                        .and_then(|bh| world.bodies.get(bh))
                        .filter(|rb| rb.is_dynamic())
                        .map_or(0.0, |rb| rb.mass().recip());
                    let w_sum = NODE_INV_MASS + w_body + alpha_stick;
                    let dp = delta * (NODE_INV_MASS / w_sum);
                    state.pos[i] += dp;
                    if iter == SOLVER_ITERS - 1
                        && let Some(bh) = bond.body
                        && w_body > 0.0
                    {
                        let reaction_j = -(delta * (1.0 / w_sum)) / dt;
                        body_reaction_impulses.push((bh, reaction_j, target));
                    }
                }
            }
        }

        let is_last = iter == SOLVER_ITERS - 1;
        if is_last {
            state.prev_contacts.clear();
            state.prev_ground_contacts = 0;
        }
        for i in 0..state.pos.len() {
            for (ch, co) in world.colliders.iter() {
                if co.is_sensor() {
                    continue;
                }
                let aabb = co.compute_aabb();
                let p = state.pos[i];
                if p.x < aabb.mins.x - NODE_RADIUS - 0.05
                    || p.x > aabb.maxs.x + NODE_RADIUS + 0.05
                    || p.y < aabb.mins.y - NODE_RADIUS - 0.05
                    || p.y > aabb.maxs.y + NODE_RADIUS + 0.05
                    || p.z < aabb.mins.z - NODE_RADIUS - 0.05
                    || p.z > aabb.maxs.z + NODE_RADIUS + 0.05
                {
                    continue;
                }
                let proj = co.shape().project_point(co.position(), p, false);
                let (n, pen, surface_pt) = if proj.is_inside {
                    let out = proj.point - p;
                    let d = out.length();
                    let n = if d > 1e-6 {
                        out / d
                    } else {
                        (p - co.position().translation).normalize_or(Vector::Y)
                    };
                    (n, d + NODE_RADIUS, proj.point)
                } else {
                    let out = p - proj.point;
                    let d = out.length();
                    if d >= NODE_RADIUS {
                        continue;
                    }
                    let n = if d > 1e-6 {
                        out / d
                    } else {
                        (p - co.position().translation).normalize_or(Vector::Y)
                    };
                    (n, NODE_RADIUS - d, proj.point)
                };
                if pen <= 0.0 {
                    continue;
                }
                let bh = co.parent();
                let w_body = bh
                    .and_then(|h| world.bodies.get(h))
                    .filter(|rb| rb.is_dynamic())
                    .map_or(0.0, |rb| rb.mass().recip());
                let w_sum = NODE_INV_MASS + w_body;
                let dp = n * (pen * (NODE_INV_MASS / w_sum));
                state.pos[i] += dp;
                node_contact_dp_n[i] += dp;
                node_contact_collider[i] = Some((ch, n, surface_pt));

                if input.sticky
                    && state.sticky_suppress_timer <= 0.0
                    && state.bonds[i].is_none()
                    && (ch != fields.floor_collider || input.move_x.abs() < 0.1)
                {
                    state.bonds[i] = Some(AdhesionBond {
                        collider: ch,
                        body: bh,
                        local_anchor: co.position().inverse_transform_point(surface_pt),
                    });
                }
            }
        }
    }

    for i in 0..state.pos.len() {
        if let Some((ch, n, surface_pt)) = node_contact_collider[i] {
            state.prev_contacts.push((ch, n));
            if n.y > 0.45 {
                state.prev_ground_contacts += 1;
            }
            if state.step_contact_samples.len() < 64 {
                state.step_contact_samples.push((ch, surface_pt, n));
            }
            let co = &world.colliders[ch];
            if !input.soften {
                state.peel_strands[i] = Some(PeelStrand {
                    collider: ch,
                    local_anchor: co.position().inverse_transform_point(surface_pt),
                    color: body_color,
                    age: 0.0,
                });
            }
            let bh = co.parent();
            let body_vel = bh
                .and_then(|h| world.bodies.get(h))
                .map_or(Vector::ZERO, |rb| rb.velocity_at_point(surface_pt));
            let dp = state.pos[i] - prev_pos[i];
            let rel_dp = dp - body_vel * dt;
            let dp_n = rel_dp.dot(n);
            if dp_n > 0.0 && !state.player_jumped_arc && !input.inflate {
                let splat_damp = if input.soften { 0.88 } else { 0.82 };
                prev_pos[i] += n * (dp_n * splat_damp);
            }
            let tangent_dp = rel_dp - n * dp_n;
            let t_len = tangent_dp.length();
            let normal_push = node_contact_dp_n[i].length();
            let max_friction = normal_push * friction_mu;
            if t_len > 1e-7 && normal_push > 0.0 {
                let scale = (max_friction / t_len).min(1.0);
                let friction_dp = -tangent_dp * scale;
                prev_pos[i] -= friction_dp * 0.85;
                if let Some(bh) = bh
                    && world.bodies.get(bh).is_some_and(|rb| rb.is_dynamic())
                {
                    let j_n = -node_contact_dp_n[i] * (NODE_MASS / dt);
                    let j_t = -friction_dp * (NODE_MASS / dt) * 0.6;
                    body_reaction_impulses.push((bh, j_n + j_t, surface_pt));
                }
            } else if let Some(bh) = bh
                && normal_push > 0.0
                && world.bodies.get(bh).is_some_and(|rb| rb.is_dynamic())
            {
                let j_n = -node_contact_dp_n[i] * (NODE_MASS / dt);
                body_reaction_impulses.push((bh, j_n, surface_pt));
            }
        }
    }

    for (bh, j, pt) in body_reaction_impulses {
        if let Some(rb) = world.bodies.get_mut(bh)
            && rb.is_dynamic()
            && j.is_finite()
            && pt.is_finite()
        {
            let clamped = if j.length() > 35.0 {
                j.normalize() * 35.0
            } else {
                j
            };
            rb.apply_impulse_at_point(clamped, pt, true);
        }
    }

    for (i, (&p_cur, &p_old)) in state.pos.iter().zip(&prev_pos).enumerate() {
        let mut v = (p_cur - p_old) / dt;
        if v.length() > 28.0 {
            v = v.normalize() * 28.0;
        }
        state.vel[i] = v;
    }

    // Absorb upward elastic rebound during the viscous landing splat window
    if state.landing_squash_timer > 0.0 && !state.player_jumped_arc && !input.inflate {
        let cur_com_vy = state.com_vel().y;
        if cur_com_vy > 0.0 {
            let damp = (85.0 * dt).min(0.92);
            let vy_drop = cur_com_vy * damp;
            for vel_i in &mut state.vel {
                if vel_i.y > 0.0 {
                    vel_i.y = (vel_i.y - vy_drop).max(0.0);
                }
            }
        }
    }

    // Internal membrane & muscle Rayleigh damping (kills beach-ball rebound & jitter)
    let visc_k = if input.soften {
        0.10
    } else if input.inflate {
        0.05
    } else {
        0.15
    };
    for edge in &topology.edges {
        let dir = (state.pos[edge.b] - state.pos[edge.a]).normalize_or_zero();
        let v_along = (state.vel[edge.b] - state.vel[edge.a]).dot(dir);
        let imp = dir * (v_along * visc_k);
        state.vel[edge.a] += imp;
        state.vel[edge.b] -= imp;
    }
    let muscle_visc_k = if input.soften {
        0.08
    } else if input.inflate {
        0.05
    } else {
        0.24
    };
    for m in &topology.muscles {
        let dir = (state.pos[m.b] - state.pos[m.a]).normalize_or_zero();
        let v_along = (state.vel[m.b] - state.vel[m.a]).dot(dir);
        let imp = dir * (v_along * muscle_visc_k);
        state.vel[m.a] += imp;
        state.vel[m.b] -= imp;
    }
    if grounded && !input.inflate && !input.soften && !state.player_jumped_arc {
        let c = state.com();
        let cv = state.com_vel();
        let mut l_z = 0.0_f32;
        let mut i_z = 0.0_f32;
        for (&p, &v) in state.pos.iter().zip(&state.vel) {
            let rx = p.x - c.x;
            let ry = p.y - c.y;
            let vx = v.x - cv.x;
            let vy = v.y - cv.y;
            l_z += rx * vy - ry * vx;
            i_z += rx * rx + ry * ry;
        }
        if i_z > 1e-4 {
            let damp_omega = (l_z / i_z) * 0.35;
            for (p, v) in state.pos.iter().zip(&mut state.vel) {
                let rx = p.x - c.x;
                let ry = p.y - c.y;
                v.x += ry * damp_omega;
                v.y -= rx * damp_omega;
            }
        }
    }

    // Passive viscous peel filaments & micro-suction for detaching rim nodes
    if input.soften {
        state.peel_strands.fill(None);
    } else {
        let max_stretch = if input.inflate { 0.24 } else { 0.46 };
        for (i, contact) in node_contact_collider.iter().enumerate() {
            if contact.is_some() {
                continue;
            }
            let Some(mut strand) = state.peel_strands[i] else {
                continue;
            };
            let Some(co) = world.colliders.get(strand.collider) else {
                state.peel_strands[i] = None;
                continue;
            };
            let anchor = co.position().transform_point(strand.local_anchor);
            let delta = anchor - state.pos[i];
            let dist = delta.length();
            strand.age += dt;
            if dist >= max_stretch || strand.age >= 0.48 || dist <= 1e-6 {
                state.peel_strands[i] = None;
            } else {
                if !state.player_jumped_arc
                    && jump_impulse.is_none()
                    && !input.inflate
                    && state.submerged_nodes == 0
                {
                    let ramp_in = ((dist - NODE_RADIUS * 1.15) / 0.12).clamp(0.0, 1.0);
                    let ramp_out = (1.0 - dist / max_stretch).clamp(0.0, 1.0);
                    let suction_gain = if grounded && input.move_x.abs() > 0.05 {
                        2.8
                    } else {
                        6.5
                    };
                    let pull = (suction_gain * dt * ramp_in * ramp_out).min(0.45);
                    if pull > 0.0 {
                        state.vel[i] += (delta / dist) * pull;
                    }
                }
                state.peel_strands[i] = Some(strand);
            }
        }
    }

    state.was_grounded = grounded;
    state.current_volume_ratio =
        (signed_volume(&state.pos, &topology.triangles) / topology.rest_volume).max(0.0);
    Ok(())
}

fn body_angle_z(rb: &RigidBody) -> f32 {
    let q = Quat::from_xyzw(
        rb.position().rotation.x,
        rb.position().rotation.y,
        rb.position().rotation.z,
        rb.position().rotation.w,
    )
    .normalize();
    let forward_x = q * Vector::X;
    forward_x.y.atan2(forward_x.x)
}

fn solve_distance_weighted(
    pos: &mut [Vector],
    a: usize,
    b: usize,
    rest_len: f32,
    inv_masses: [f32; 2],
    alpha_tilde: f32,
    lambda: &mut f32,
) {
    let delta = pos[a] - pos[b];
    let len = delta.length();
    if len <= 1e-6 {
        return;
    }
    let dir = delta / len;
    let c = len - rest_len;
    let [inv_mass_a, inv_mass_b] = inv_masses;
    let w_sum = inv_mass_a + inv_mass_b + alpha_tilde;
    if w_sum <= 1e-9 {
        return;
    }
    let dlambda = -(c + alpha_tilde * *lambda) / w_sum;
    *lambda += dlambda;
    pos[a] += dir * (dlambda * inv_mass_a);
    pos[b] -= dir * (dlambda * inv_mass_b);
}

fn solve_distance(
    pos: &mut [Vector],
    a: usize,
    b: usize,
    rest_len: f32,
    alpha_tilde: f32,
    lambda: &mut f32,
) {
    solve_distance_weighted(
        pos,
        a,
        b,
        rest_len,
        [NODE_INV_MASS, NODE_INV_MASS],
        alpha_tilde,
        lambda,
    );
}

fn solve_volume(
    pos: &mut [Vector],
    triangles: &[[usize; 3]],
    target_vol: f32,
    alpha_tilde: f32,
    lambda: &mut f32,
) {
    let mut vol = 0.0_f32;
    let mut grads = [Vector::ZERO; NODE_COUNT];
    for &[a, b, c] in triangles {
        let pa = pos[a];
        let pb = pos[b];
        let pc = pos[c];
        let ga = pb.cross(pc) * (1.0 / 6.0);
        let gb = pc.cross(pa) * (1.0 / 6.0);
        let gc = pa.cross(pb) * (1.0 / 6.0);
        vol += pa.dot(ga);
        grads[a] += ga;
        grads[b] += gb;
        grads[c] += gc;
    }
    let c_val = vol - target_vol;
    let w_grad_sum: f32 = grads
        .iter()
        .map(|g| NODE_INV_MASS * g.length_squared())
        .sum();
    let denom = w_grad_sum + alpha_tilde;
    if denom <= 1e-9 {
        return;
    }
    let dlambda = -(c_val + alpha_tilde * *lambda) / denom;
    *lambda += dlambda;
    for i in 0..pos.len() {
        pos[i] += grads[i] * (dlambda * NODE_INV_MASS);
    }
}

fn signed_volume(pos: &[Vector], triangles: &[[usize; 3]]) -> f32 {
    triangles
        .iter()
        .map(|&[a, b, c]| pos[a].dot(pos[b].cross(pos[c])) / 6.0)
        .sum()
}

fn ray_triangle(origin: Vector, dir: Vector, v0: Vector, v1: Vector, v2: Vector) -> Option<f32> {
    let e1 = v1 - v0;
    let e2 = v2 - v0;
    let h = dir.cross(e2);
    let a = e1.dot(h);
    if a.abs() < 1e-6 {
        return None;
    }
    let f = 1.0 / a;
    let s = origin - v0;
    let u = f * s.dot(h);
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = s.cross(e1);
    let v = f * dir.dot(q);
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = f * e2.dot(q);
    (t > 0.05).then_some(t)
}

struct IcosphereTopology {
    nodes: Vec<Vector>,
    triangles: Vec<[usize; 3]>,
    edges: Vec<EdgeConstraint>,
    bend_edges: Vec<EdgeConstraint>,
    muscles: Vec<MuscleFiber>,
}

fn build_icosphere(radius: f32) -> IcosphereTopology {
    let phi = (1.0 + 5.0_f32.sqrt()) * 0.5;
    let raw = [
        [-1.0, phi, 0.0],
        [1.0, phi, 0.0],
        [-1.0, -phi, 0.0],
        [1.0, -phi, 0.0],
        [0.0, -1.0, phi],
        [0.0, 1.0, phi],
        [0.0, -1.0, -phi],
        [0.0, 1.0, -phi],
        [phi, 0.0, -1.0],
        [phi, 0.0, 1.0],
        [-phi, 0.0, -1.0],
        [-phi, 0.0, 1.0],
    ];
    let mut nodes: Vec<Vector> = raw.iter().map(|&v| Vector::from_array(v).normalize()).collect();
    let base_tris: [[usize; 3]; 20] = [
        [0, 11, 5],
        [0, 5, 1],
        [0, 1, 7],
        [0, 7, 10],
        [0, 10, 11],
        [1, 5, 9],
        [5, 11, 4],
        [11, 10, 2],
        [10, 7, 6],
        [7, 1, 8],
        [3, 9, 4],
        [3, 4, 2],
        [3, 2, 6],
        [3, 6, 8],
        [3, 8, 9],
        [4, 9, 5],
        [2, 4, 11],
        [6, 2, 10],
        [8, 6, 7],
        [9, 8, 1],
    ];

    let mut midpoint_cache: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    let mut midpoint = |a: usize, b: usize, nodes: &mut Vec<Vector>| -> usize {
        let key = (a.min(b), a.max(b));
        if let Some(&idx) = midpoint_cache.get(&key) {
            return idx;
        }
        let m = (nodes[a] + nodes[b]).normalize();
        let idx = nodes.len();
        nodes.push(m);
        midpoint_cache.insert(key, idx);
        idx
    };

    let mut triangles = Vec::with_capacity(80);
    for [a, b, c] in base_tris {
        let ab = midpoint(a, b, &mut nodes);
        let bc = midpoint(b, c, &mut nodes);
        let ca = midpoint(c, a, &mut nodes);
        for mut tri in [[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]] {
            let n = (nodes[tri[1]] - nodes[tri[0]]).cross(nodes[tri[2]] - nodes[tri[0]]);
            if n.dot(nodes[tri[0]] + nodes[tri[1]] + nodes[tri[2]]) < 0.0 {
                tri.swap(1, 2);
            }
            triangles.push(tri);
        }
    }
    assert_eq!(nodes.len(), NODE_COUNT);
    for n in &mut nodes {
        *n *= radius;
    }

    let mut edge_set = BTreeSet::new();
    let mut neighbors = vec![BTreeSet::new(); nodes.len()];
    for &[a, b, c] in &triangles {
        for (u, v) in [(a, b), (b, c), (c, a)] {
            edge_set.insert((u.min(v), u.max(v)));
            neighbors[u].insert(v);
            neighbors[v].insert(u);
        }
    }
    let edges: Vec<EdgeConstraint> = edge_set
        .iter()
        .map(|&(a, b)| EdgeConstraint {
            a,
            b,
            rest_len: nodes[a].distance(nodes[b]),
        })
        .collect();

    // 2-ring bending struts
    let mut bend_set = BTreeSet::new();
    for (u, ring1) in neighbors.iter().enumerate() {
        for &mid in ring1 {
            for &v in &neighbors[mid] {
                if v != u && !ring1.contains(&v) {
                    bend_set.insert((u.min(v), u.max(v)));
                }
            }
        }
    }
    let bend_edges: Vec<EdgeConstraint> = bend_set
        .into_iter()
        .map(|(a, b)| EdgeConstraint {
            a,
            b,
            rest_len: nodes[a].distance(nodes[b]),
        })
        .collect();

    // 21 antipodal internal muscle fibers
    let mut used = vec![false; nodes.len()];
    let mut muscles = Vec::with_capacity(nodes.len() / 2);
    for i in 0..nodes.len() {
        if used[i] {
            continue;
        }
        let mut best_j = i;
        let mut best_dist = f32::MAX;
        for (j, &pj) in nodes.iter().enumerate() {
            if j != i && !used[j] {
                let d = (nodes[i] + pj).length_squared();
                if d < best_dist {
                    best_dist = d;
                    best_j = j;
                }
            }
        }
        used[i] = true;
        used[best_j] = true;
        let delta = nodes[i] - nodes[best_j];
        let rest_len = delta.length();
        muscles.push(MuscleFiber {
            a: i,
            b: best_j,
            rest_len,
            abs_dir_y: (delta.y / rest_len.max(1e-6)).abs(),
        });
    }

    IcosphereTopology {
        nodes,
        triangles,
        edges,
        bend_edges,
        muscles,
    }
}

fn build_loop_stencil(base_nodes: &[Vector], base_tris: &[[usize; 3]]) -> LoopStencil {
    let mut rows: Vec<Vec<(usize, f32)>> = (0..base_nodes.len()).map(|i| vec![(i, 1.0)]).collect();
    let mut tris = base_tris.to_vec();

    for _pass in 0..2 {
        let mut adj: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
        let mut neighbors = vec![BTreeSet::new(); rows.len()];
        for &[a, b, c] in &tris {
            for (u, v, opp) in [(a, b, c), (b, c, a), (c, a, b)] {
                adj.entry((u.min(v), u.max(v))).or_default().push(opp);
                neighbors[u].insert(v);
                neighbors[v].insert(u);
            }
        }

        let combine = |terms: &[(&[(usize, f32)], f32)]| -> Vec<(usize, f32)> {
            let mut acc: BTreeMap<usize, f32> = BTreeMap::new();
            for &(src, factor) in terms {
                for &(idx, w) in src {
                    *acc.entry(idx).or_default() += w * factor;
                }
            }
            let mut out: Vec<(usize, f32)> = acc
                .into_iter()
                .filter(|&(_, w)| w.abs() > 1e-6)
                .collect();
            let sum: f32 = out.iter().map(|&(_, w)| w).sum();
            if sum.abs() > 1e-6 {
                for &mut (_, ref mut w) in &mut out {
                    *w /= sum;
                }
            }
            out
        };

        let mut next_rows = Vec::with_capacity(rows.len() + adj.len());
        for v in 0..rows.len() {
            let k = neighbors[v].len();
            let beta = if k == 3 {
                3.0 / 16.0
            } else {
                3.0 / (8.0 * k as f32)
            };
            let mut terms: Vec<(&[(usize, f32)], f32)> = Vec::with_capacity(k + 1);
            terms.push((&rows[v], 1.0 - k as f32 * beta));
            for &u in &neighbors[v] {
                terms.push((&rows[u], beta));
            }
            next_rows.push(combine(&terms));
        }

        let mut edge_vert: BTreeMap<(usize, usize), usize> = BTreeMap::new();
        for (&(u, v), opps) in &adj {
            let idx = next_rows.len();
            let row = if opps.len() == 2 {
                combine(&[
                    (&rows[u], 0.375),
                    (&rows[v], 0.375),
                    (&rows[opps[0]], 0.125),
                    (&rows[opps[1]], 0.125),
                ])
            } else {
                combine(&[(&rows[u], 0.5), (&rows[v], 0.5)])
            };
            next_rows.push(row);
            edge_vert.insert((u, v), idx);
        }

        let mut next_tris = Vec::with_capacity(tris.len() * 4);
        for [a, b, c] in tris {
            let ab = edge_vert[&(a.min(b), a.max(b))];
            let bc = edge_vert[&(b.min(c), b.max(c))];
            let ca = edge_vert[&(c.min(a), c.max(a))];
            next_tris.extend_from_slice(&[
                [a, ab, ca],
                [ab, b, bc],
                [ca, bc, c],
                [ab, bc, ca],
            ]);
        }
        rows = next_rows;
        tris = next_tris;
    }

    LoopStencil {
        rows,
        triangles: tris,
    }
}
