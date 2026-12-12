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
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TendrilAnchor {
    pub node_pos: [f32; 3],
    pub wall_pos: [f32; 3],
    pub tension: f32,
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
}

#[derive(Clone, Copy)]
struct BrickBond {
    joint: Option<ImpulseJointHandle>,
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
struct TrackedBody {
    handle: RigidBodyHandle,
    half_extents: [f32; 3],
    kind: BodyKind,
}

struct LoopStencil {
    rows: Vec<Vec<(usize, f32)>>,
    triangles: Vec<[usize; 3]>,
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
    brick_bodies: Vec<RigidBodyHandle>,
    brick_bonds: Vec<BrickBond>,
    broken_brick_bonds: usize,
    water_center: [f32; 3],
    water_half_extents: [f32; 3],
    submerged_nodes: usize,

    // Soft-body state (42 surface nodes)
    pos: Vec<Vector>,
    prev_step_pos: Vec<Vector>,
    vel: Vec<Vector>,
    triangles: Vec<[usize; 3]>,
    edges: Vec<EdgeConstraint>,
    bend_edges: Vec<EdgeConstraint>,
    muscles: Vec<MuscleFiber>,
    rest_volume: f32,
    bonds: Vec<Option<AdhesionBond>>,
    loop_stencil: LoopStencil,

    // Previous rigid body poses for smooth 60 Hz frame interpolation
    prev_body_poses: Vec<([f32; 3], [f32; 4])>,

    // Runtime & telemetry state
    input: CreatureInput,
    last_look_x: f32,
    wave_phase: f32,
    jump_charge: f32,
    was_charging: bool,
    spring_snap_timer: f32,
    prev_contacts: Vec<(ColliderHandle, Vector)>,
    prev_ground_contacts: usize,
    current_volume_ratio: f32,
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

        // Main floor across all 6 zones (-8.0..60.0 m, top at y=0.0)
        let (_floor_b, floor_collider) =
            add_fixed(&mut world, &mut tracked_bodies, [26.0, -0.5, 0.0], [34.0, 0.5, 2.2], 0.0, 0.85, BodyKind::Floor);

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

        // Zone 6b: Interactive buoyant water basin (x=48.0..56.0, surface y=1.55) with underwater weir
        add_fixed(&mut world, &mut tracked_bodies, [47.6, 0.80, 0.0], [0.45, 0.80, 1.4], 0.0, 0.85, BodyKind::Stone);
        add_fixed(&mut world, &mut tracked_bodies, [56.4, 0.80, 0.0], [0.45, 0.80, 1.4], 0.0, 0.85, BodyKind::Stone);
        add_fixed(&mut world, &mut tracked_bodies, [52.0, 1.60, 0.0], [0.50, 0.72, 1.4], 0.0, 0.65, BodyKind::MossStone);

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

        let start = Vector::from_array(START_CENTER);
        let pos: Vec<Vector> = base_nodes.into_iter().map(|p| start + p).collect();
        let prev_step_pos = pos.clone();
        let vel = vec![Vector::ZERO; pos.len()];
        let bonds = vec![None; pos.len()];

        let mut sim = Self {
            world,
            floor_collider,
            tracked_bodies,
            seesaw_body,
            counterweight_body,
            pendulum_body,
            gate_body,
            pivot_anchors,
            goal_center: [39.8, 3.65, 0.0],
            goal_half_extents: [0.85, 0.85, 0.85],
            brick_bodies,
            brick_bonds,
            broken_brick_bonds: 0,
            water_center: [52.0, 0.775, 0.0],
            water_half_extents: [4.0, 0.775, 1.38],
            submerged_nodes: 0,
            pos,
            prev_step_pos,
            vel,
            triangles,
            edges,
            bend_edges,
            muscles,
            rest_volume,
            bonds,
            loop_stencil,
            prev_body_poses: Vec::new(),
            input: CreatureInput::default(),
            last_look_x: 1.0,
            wave_phase: 0.0,
            jump_charge: 0.0,
            was_charging: false,
            spring_snap_timer: 0.0,
            prev_contacts: Vec::new(),
            prev_ground_contacts: 0,
            current_volume_ratio: 1.0,
            steps: 0,
            last_substep_us: 0.0,
            fault: None,
        };
        sim.snapshot_prev_bodies();
        sim
    }

    pub fn reset(&mut self) {
        *self = Self::new();
    }

    /// Relocates the creature center without modifying world contraptions (handy for focused tests).
    pub fn place_creature(&mut self, center: [f32; 3]) {
        let com = self.com();
        let shift = Vector::from_array(center) - com;
        for p in &mut self.pos {
            *p += shift;
        }
        for p in &mut self.prev_step_pos {
            *p += shift;
        }
        self.vel.fill(Vector::ZERO);
        self.bonds.fill(None);
        self.prev_contacts.clear();
        self.prev_ground_contacts = 0;
        self.jump_charge = 0.0;
        self.was_charging = false;
    }

    pub fn set_input(&mut self, input: CreatureInput) {
        self.input = input;
        if input.move_x.abs() > 0.1 {
            self.last_look_x = input.move_x.signum();
        }
    }

    pub fn step(&mut self) -> Result<(), String> {
        if let Some(err) = &self.fault {
            return Err(err.clone());
        }
        self.prev_step_pos.copy_from_slice(&self.pos);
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
        Ok(())
    }

    pub fn com(&self) -> Vector {
        self.pos.iter().copied().sum::<Vector>() / self.pos.len() as f32
    }

    pub fn com_vel(&self) -> Vector {
        self.vel.iter().copied().sum::<Vector>() / self.vel.len() as f32
    }

    pub fn node_positions(&self) -> Vec<[f32; 3]> {
        self.pos.iter().map(|p| p.to_array()).collect()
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

    pub fn render_mesh(&self, alpha: f32) -> Vec<SoftMeshVertex> {
        let a = alpha.clamp(0.0, 1.0);
        let interp: Vec<Vector> = self
            .prev_step_pos
            .iter()
            .zip(&self.pos)
            .map(|(&p0, &p1)| p0.lerp(p1, a))
            .collect();
        self.build_subdivided_mesh(&interp)
    }

    pub fn eye_poses(&self, alpha: f32) -> [EyePose; 2] {
        let a = alpha.clamp(0.0, 1.0);
        let interp: Vec<Vector> = self
            .prev_step_pos
            .iter()
            .zip(&self.pos)
            .map(|(&p0, &p1)| p0.lerp(p1, a))
            .collect();
        let com = interp.iter().copied().sum::<Vector>() / interp.len() as f32;
        let v = self.com_vel();
        let mesh = self.build_subdivided_mesh(&interp);
        let up = Vector::new((v.x * 0.03).clamp(-0.22, 0.22), 1.0, 0.0).normalize();
        let right = up.cross(Vector::Z).normalize();
        let gaze_shift = self.last_look_x * 0.26;
        let eye_r = if self.input.soften {
            0.072
        } else if self.input.inflate {
            0.105
        } else {
            0.090
        };
        let cast_eye = |side: f32| -> EyePose {
            let dir = (Vector::Z * 0.88 + up * 0.22 + right * (gaze_shift + side * 0.30)).normalize();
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
            let sclera = best_hit + best_n * (eye_r * 0.32);
            let look_dir = (Vector::Z * 0.88 + up * 0.14 + right * (self.last_look_x * 0.32)).normalize();
            let pupil = sclera + look_dir * (eye_r * 0.62);
            EyePose {
                sclera_pos: sclera.to_array(),
                pupil_pos: pupil.to_array(),
                radius: eye_r,
            }
        };
        [cast_eye(-1.0), cast_eye(1.0)]
    }

    pub fn muscle_lines(&self, alpha: f32) -> Vec<DebugSegment> {
        let a = alpha.clamp(0.0, 1.0);
        self.muscles
            .iter()
            .map(|m| {
                let pa = self.prev_step_pos[m.a].lerp(self.pos[m.a], a);
                let pb = self.prev_step_pos[m.b].lerp(self.pos[m.b], a);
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
        for (i, bond) in self.bonds.iter().enumerate() {
            if let Some(bond) = bond
                && let Some(co) = self.world.colliders.get(bond.collider)
            {
                let p = self.prev_step_pos[i].lerp(self.pos[i], a);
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

    pub fn adhesion_lines(&self, alpha: f32) -> Vec<DebugSegment> {
        let a = alpha.clamp(0.0, 1.0);
        let mut lines = Vec::new();
        for (i, bond) in self.bonds.iter().enumerate() {
            if let Some(bond) = bond
                && let Some(co) = self.world.colliders.get(bond.collider)
            {
                let p = self.prev_step_pos[i].lerp(self.pos[i], a);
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
        let com = self.com();
        let com_vel = self.com_vel();
        let mut min_y = f32::MAX;
        let mut max_y = f32::MIN;
        let mut min_z = f32::MAX;
        let mut max_z = f32::MIN;
        for p in &self.pos {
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
            volume_ratio: self.current_volume_ratio,
            z_half_span: (max_z - min_z) * 0.5,
            y_half_span: (max_y - min_y) * 0.5,
            contact_count: self.prev_contacts.len(),
            bond_count: self.bonds.iter().filter(|b| b.is_some()).count(),
            jump_charge: self.jump_charge,
            steps: self.steps,
            substep_us: self.last_substep_us,
            seesaw_angle,
            counterweight_pos,
            pendulum_angle,
            gate_angle,
            broken_brick_bonds: self.broken_brick_bonds,
            submerged_nodes: self.submerged_nodes,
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

    fn substep(&mut self) -> Result<(), String> {
        let dt = SUBSTEP_DT;
        let com = self.com();
        let com_vel = self.com_vel();
        let in_contact = !self.prev_contacts.is_empty();
        let bonded_count = self.bonds.iter().filter(|b| b.is_some()).count();
        let supported = self.prev_ground_contacts >= 2 || bonded_count >= 2;

        // Clear adhesion when button released
        if !self.input.sticky {
            self.bonds.fill(None);
        }

        // Charge / release muscle jump
        let mut jump_impulse: Option<Vector> = None;
        if self.input.jump && supported {
            self.jump_charge = (self.jump_charge + dt / 0.24).min(1.0);
            self.was_charging = true;
        } else if !self.input.jump && self.was_charging {
            let charge = self.jump_charge.max(0.48);
            let mut avg_n = Vector::ZERO;
            for (_, n) in &self.prev_contacts {
                avg_n += *n;
            }
            if avg_n.length_squared() > 1e-6 {
                avg_n = avg_n.normalize();
            } else {
                avg_n = Vector::Y;
            }
            let dir = (avg_n * 0.45 + Vector::Y * 0.88 + Vector::X * self.input.move_x * 0.30)
                .normalize();
            let dv = 5.6 + 4.4 * charge;
            jump_impulse = Some(dir * dv);
            self.spring_snap_timer = 0.14;
            self.jump_charge = 0.0;
            self.was_charging = false;
            self.bonds.fill(None);
        } else if !self.input.jump {
            self.jump_charge = (self.jump_charge - dt * 4.0).max(0.0);
            self.was_charging = false;
        }
        self.spring_snap_timer = (self.spring_snap_timer - dt).max(0.0);

        if self.input.move_x.abs() > 0.05 && (in_contact || bonded_count > 0) {
            self.wave_phase += self.input.move_x * dt * 15.0;
        }

        // Compute per-node forces & semi-implicit Euler prediction
        let grav_scale = if self.input.inflate {
            1.45
        } else if self.input.soften {
            0.95
        } else {
            1.0
        };
        let z_center_acc = -32.0 * com.z - 6.5 * com_vel.z;
        let torque_gain = if in_contact {
            if self.input.inflate {
                34.0
            } else if self.input.soften {
                12.0
            } else {
                26.0
            }
        } else {
            3.0
        };
        let drive_accel = if in_contact || bonded_count > 0 {
            if self.input.soften {
                24.0
            } else if bonded_count > 0 {
                16.0
            } else {
                13.5
            }
        } else {
            4.5
        };

        let mut prev_pos = self.pos.clone();
        let w_min_x = self.water_center[0] - self.water_half_extents[0];
        let w_max_x = self.water_center[0] + self.water_half_extents[0];
        let w_surface_y = self.water_center[1] + self.water_half_extents[1];
        let mut submerged = 0_usize;

        for i in 0..self.pos.len() {
            let p = self.pos[i];
            let in_water = p.x >= w_min_x && p.x <= w_max_x && p.y <= w_surface_y;
            let mut acc = self.world.gravity * grav_scale;
            acc.z += z_center_acc;

            // Rolling torque around COM + contact locomotion drive
            let r_xy = Vector::new(p.x - com.x, p.y - com.y, 0.0);
            acc += Vector::new(r_xy.y, -r_xy.x, 0.0) * (self.input.move_x * torque_gain);
            acc.x += self.input.move_x * drive_accel;
            if bonded_count > 0 || self.input.sticky {
                acc.y += self.input.move_y * 17.5;
            }
            if in_water {
                submerged += 1;
                let depth = (w_surface_y - p.y).clamp(0.0, 1.2);
                let buoyancy_acc = if self.input.soften {
                    2.5 * depth.min(0.45)
                } else if self.input.inflate {
                    25.0 * depth.min(0.85) + 12.5
                } else {
                    17.0 * depth.min(0.85) + 6.5
                };
                acc.y += buoyancy_acc;
                acc.x += self.input.move_x * 11.5;
                acc.y += self.input.move_y * 9.5;
            }

            if let Some(dv) = jump_impulse {
                self.vel[i] += dv;
            }
            self.vel[i] += acc * dt;
            // Subtle aerodynamic damping (stronger viscous drag inside the water basin)
            let drag = if in_water { 4.2 } else { 0.55 };
            self.vel[i] *= 1.0 - drag * dt;
            self.pos[i] += self.vel[i] * dt;
        }
        self.submerged_nodes = submerged;

        // If jumping off dynamic rigid bodies, push those bodies with Newton-3rd-law opposite impulse
        if let Some(dv) = jump_impulse {
            let total_launch_j = dv * TOTAL_MASS;
            let dyn_hits: Vec<(RigidBodyHandle, Vector)> = self
                .prev_contacts
                .iter()
                .filter_map(|&(ch, _)| {
                    let co = self.world.colliders.get(ch)?;
                    let bh = co.parent()?;
                    if self.world.bodies.get(bh)?.is_dynamic() {
                        Some((bh, com))
                    } else {
                        None
                    }
                })
                .collect();
            if !dyn_hits.is_empty() {
                let per_body = -total_launch_j / dyn_hits.len() as f32;
                for (bh, pt) in dyn_hits {
                    if let Some(rb) = self.world.bodies.get_mut(bh) {
                        rb.apply_impulse_at_point(per_body, pt, true);
                    }
                }
            }
        }

        // XPBD parameters for this substep
        let (alpha_edge, alpha_bend, alpha_muscle, alpha_vol, pressure_scale, friction_mu) =
            if self.input.soften {
                (4.5e-3 / (dt * dt), 2.5e-2 / (dt * dt), 1.8e-3 / (dt * dt), 6.0e-4 / (dt * dt), 0.36, 0.06)
            } else if self.input.inflate {
                (5.5e-5 / (dt * dt), 2.2e-4 / (dt * dt), 8.0e-5 / (dt * dt), 1.0e-5 / (dt * dt), 1.40, 0.92)
            } else {
                (6.5e-4 / (dt * dt), 4.5e-3 / (dt * dt), 1.2e-3 / (dt * dt), 1.0e-5 / (dt * dt), 1.05, 0.88)
            };
        let alpha_stick = 1.4e-4 / (dt * dt);

        let mut lambda_edge = vec![0.0_f32; self.edges.len()];
        let mut lambda_bend = vec![0.0_f32; self.bend_edges.len()];
        let mut lambda_muscle = vec![0.0_f32; self.muscles.len()];
        let mut lambda_vol = 0.0_f32;

        // Track cumulative contact normals & body impulses across solver iterations
        let mut node_contact_dp_n = vec![Vector::ZERO; self.pos.len()];
        let mut node_contact_collider: Vec<Option<(ColliderHandle, Vector, Vector)>> =
            vec![None; self.pos.len()];
        let mut body_reaction_impulses: Vec<(RigidBodyHandle, Vector, Vector)> = Vec::new();

        for iter in 0..SOLVER_ITERS {
            // 1. Surface 1-ring membrane edges (with subtle peristaltic locomotion wave on lower nodes)
            for (ei, edge) in self.edges.iter().enumerate() {
                let mut rest = edge.rest_len;
                if self.input.move_x.abs() > 0.1
                    && in_contact
                    && self.pos[edge.a].y < com.y + 0.08
                    && self.pos[edge.b].y < com.y + 0.08
                {
                    let mx = 0.5 * (self.pos[edge.a].x + self.pos[edge.b].x);
                    rest *= 1.0 + 0.13 * (self.wave_phase - mx * 4.5).sin();
                }
                solve_distance(
                    &mut self.pos,
                    edge.a,
                    edge.b,
                    rest,
                    alpha_edge,
                    &mut lambda_edge[ei],
                );
            }

            // 2. 2-ring bending struts
            for (bi, edge) in self.bend_edges.iter().enumerate() {
                solve_distance(
                    &mut self.pos,
                    edge.a,
                    edge.b,
                    edge.rest_len,
                    alpha_bend,
                    &mut lambda_bend[bi],
                );
            }

            // 3. Internal muscle fibers (jump crouch/snap + inflate/soften targets)
            let snap_t = self.spring_snap_timer / 0.14;
            for (mi, m) in self.muscles.iter().enumerate() {
                let mut scale = if self.input.soften {
                    if m.abs_dir_y > 0.35 {
                        0.26
                    } else {
                        1.25
                    }
                } else if self.input.inflate {
                    1.16
                } else {
                    1.0
                };
                if self.jump_charge > 0.0 {
                    if m.abs_dir_y > 0.35 {
                        scale *= 1.0 - 0.44 * self.jump_charge;
                    } else {
                        scale *= 1.0 + 0.15 * self.jump_charge;
                    }
                } else if snap_t > 0.0 {
                    if m.abs_dir_y > 0.35 {
                        scale *= 1.0 + 0.16 * snap_t;
                    } else {
                        scale *= 1.0 - 0.08 * snap_t;
                    }
                }
                solve_distance(
                    &mut self.pos,
                    m.a,
                    m.b,
                    m.rest_len * scale,
                    alpha_muscle,
                    &mut lambda_muscle[mi],
                );
            }

            // 4. Global 3D signed-volume gas pressure constraint
            solve_volume(
                &mut self.pos,
                &self.triangles,
                self.rest_volume * pressure_scale,
                alpha_vol,
                &mut lambda_vol,
            );

            // 5. Sticky adhesion constraints
            if self.input.sticky {
                for i in 0..self.pos.len() {
                    let Some(bond) = self.bonds[i] else {
                        continue;
                    };
                    let Some(co) = self.world.colliders.get(bond.collider) else {
                        self.bonds[i] = None;
                        continue;
                    };
                    let target = co.position().transform_point(bond.local_anchor);
                    let delta = target - self.pos[i];
                    let dist = delta.length();
                    if dist > 0.42 {
                        self.bonds[i] = None;
                        continue;
                    }
                    if dist > 1e-6 {
                        let w_body = bond
                            .body
                            .and_then(|bh| self.world.bodies.get(bh))
                            .filter(|rb| rb.is_dynamic())
                            .map_or(0.0, |rb| rb.mass().recip());
                        let w_sum = NODE_INV_MASS + w_body + alpha_stick;
                        let dp = delta * (NODE_INV_MASS / w_sum);
                        self.pos[i] += dp;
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

            // 6. Bidirectional Rapier 3D Collider Contact Projection
            let is_last = iter == SOLVER_ITERS - 1;
            if is_last {
                self.prev_contacts.clear();
                self.prev_ground_contacts = 0;
            }
            for i in 0..self.pos.len() {
                for (ch, co) in self.world.colliders.iter() {
                    if co.is_sensor() {
                        continue;
                    }
                    let aabb = co.compute_aabb();
                    let p = self.pos[i];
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
                        .and_then(|h| self.world.bodies.get(h))
                        .filter(|rb| rb.is_dynamic())
                        .map_or(0.0, |rb| rb.mass().recip());
                    let w_sum = NODE_INV_MASS + w_body;
                    let dp = n * (pen * (NODE_INV_MASS / w_sum));
                    self.pos[i] += dp;
                    node_contact_dp_n[i] += dp;
                    node_contact_collider[i] = Some((ch, n, surface_pt));

                    // Sticky latching: bind newly contacting node unless on the flat main floor when pressing sideways
                    if self.input.sticky
                        && self.bonds[i].is_none()
                        && (ch != self.floor_collider || self.input.move_x.abs() < 0.1)
                    {
                        self.bonds[i] = Some(AdhesionBond {
                            collider: ch,
                            body: bh,
                            local_anchor: co.position().inverse_transform_point(surface_pt),
                        });
                    }
                }
            }
        }

        // Apply Coulomb surface friction + equal-and-opposite dynamic Rapier impulses
        for i in 0..self.pos.len() {
            if let Some((ch, n, surface_pt)) = node_contact_collider[i] {
                self.prev_contacts.push((ch, n));
                if n.y > 0.45 {
                    self.prev_ground_contacts += 1;
                }
                let co = &self.world.colliders[ch];
                let bh = co.parent();
                let body_vel = bh
                    .and_then(|h| self.world.bodies.get(h))
                    .map_or(Vector::ZERO, |rb| rb.velocity_at_point(surface_pt));
                let dp = self.pos[i] - prev_pos[i];
                let rel_dp = dp - body_vel * dt;
                let dp_n = rel_dp.dot(n);
                let tangent_dp = rel_dp - n * dp_n;
                let t_len = tangent_dp.length();
                let normal_push = node_contact_dp_n[i].length();
                let max_friction = normal_push * friction_mu;
                if t_len > 1e-7 && normal_push > 0.0 {
                    let scale = (max_friction / t_len).min(1.0);
                    let friction_dp = -tangent_dp * scale;
                    // Rolling grip opposes slip at the contact point
                    prev_pos[i] -= friction_dp * 0.85;
                    if let Some(bh) = bh
                        && self.world.bodies.get(bh).is_some_and(|rb| rb.is_dynamic())
                    {
                        let j_n = -node_contact_dp_n[i] * (NODE_MASS / dt);
                        let j_t = -friction_dp * (NODE_MASS / dt) * 0.6;
                        body_reaction_impulses.push((bh, j_n + j_t, surface_pt));
                    }
                } else if let Some(bh) = bh
                    && normal_push > 0.0
                    && self.world.bodies.get(bh).is_some_and(|rb| rb.is_dynamic())
                {
                    let j_n = -node_contact_dp_n[i] * (NODE_MASS / dt);
                    body_reaction_impulses.push((bh, j_n, surface_pt));
                }
            }
        }

        for (bh, j, pt) in body_reaction_impulses {
            if let Some(rb) = self.world.bodies.get_mut(bh)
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

        // Recover velocities from XPBD displacement & step Rapier 3D
        for ((vel_i, &p_cur), &p_old) in self.vel.iter_mut().zip(&self.pos).zip(&prev_pos) {
            let mut v = (p_cur - p_old) / dt;
            if v.length() > 28.0 {
                v = v.normalize() * 28.0;
            }
            *vel_i = v;
        }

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
        self.current_volume_ratio = (signed_volume(&self.pos, &self.triangles) / self.rest_volume).max(0.0);

        if !self.world.quarantine().is_empty()
            || self
                .pos
                .iter()
                .chain(&self.vel)
                .any(|v| !v.is_finite())
        {
            let err = format!("softbody XPBD fault at step {}", self.steps);
            self.fault = Some(err.clone());
            return Err(err);
        }
        Ok(())
    }

    fn build_subdivided_mesh(&self, nodes: &[Vector]) -> Vec<SoftMeshVertex> {
        let mut verts = Vec::with_capacity(self.loop_stencil.rows.len());
        for row in &self.loop_stencil.rows {
            let mut p = Vector::ZERO;
            for &(idx, w) in row {
                p += nodes[idx] * w;
            }
            verts.push(p);
        }
        let mut normals = vec![Vector::ZERO; verts.len()];
        for &[a, b, c] in &self.loop_stencil.triangles {
            let n = (verts[b] - verts[a]).cross(verts[c] - verts[a]);
            normals[a] += n;
            normals[b] += n;
            normals[c] += n;
        }
        for n in &mut normals {
            *n = n.normalize_or(Vector::Z);
        }
        let mut out = Vec::with_capacity(self.loop_stencil.triangles.len() * 3);
        for &[a, b, c] in &self.loop_stencil.triangles {
            for idx in [a, b, c] {
                // Push slightly outward along normal so rendered skin reflects node thickness
                let pos = verts[idx] + normals[idx] * (NODE_RADIUS * 0.45);
                out.push(SoftMeshVertex {
                    position: pos.to_array(),
                    normal: normals[idx].to_array(),
                });
            }
        }
        out
    }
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

fn solve_distance(
    pos: &mut [Vector],
    a: usize,
    b: usize,
    rest_len: f32,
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
    let w_sum = 2.0 * NODE_INV_MASS + alpha_tilde;
    let dlambda = -(c + alpha_tilde * *lambda) / w_sum;
    *lambda += dlambda;
    let dp = dir * (dlambda * NODE_INV_MASS);
    pos[a] += dp;
    pos[b] -= dp;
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
