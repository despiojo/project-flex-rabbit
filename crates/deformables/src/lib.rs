use rapier3d::prelude::*;
use std::collections::HashMap;
use std::time::{Duration, Instant};

pub mod bridge;
pub mod destruction;
pub mod lateral;
pub mod trace;

pub const DT: f32 = 1.0 / 60.0;
const CENTER: Vector = Vector::new(0.0, 1.5, 0.0);
const HALF: Vector = Vector::new(1.0, 0.5, 0.5);

/// Data exchanged at fixed-step boundaries; it is deliberately independent of Rapier handles.
pub mod adapter {
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub struct BodyId(pub u64);

    #[derive(Clone, Copy, Debug)]
    pub struct RigidSnapshot {
        pub id: BodyId,
        pub position: [f32; 3],
        pub rotation_xyzw: [f32; 4],
        pub linear_velocity: [f32; 3],
        pub angular_velocity: [f32; 3],
    }

    pub enum ColliderGeometry {
        Sphere {
            radius: f32,
        },
        Cuboid {
            half_extents: [f32; 3],
        },
        TriangleMesh {
            positions: Vec<[f32; 3]>,
            triangles: Vec<[u32; 3]>,
        },
    }

    pub struct ColliderSnapshot {
        pub owner: Option<BodyId>,
        pub world_position: [f32; 3],
        pub world_rotation_xyzw: [f32; 4],
        pub geometry: ColliderGeometry,
    }

    #[derive(Clone, Copy, Debug)]
    pub struct Impulse {
        pub body: BodyId,
        pub impulse: [f32; 3],
        pub world_point: [f32; 3],
    }

    pub struct StepInput<'a> {
        pub tick: u64,
        pub dt_seconds: f32,
        pub rigid_bodies: &'a [RigidSnapshot],
        pub colliders: &'a [ColliderSnapshot],
    }

    pub struct Fragment {
        pub id: BodyId,
        pub position: [f32; 3],
        pub rotation_xyzw: [f32; 4],
        pub linear_velocity: [f32; 3],
        pub angular_velocity: [f32; 3],
        pub mass: f32,
        pub geometry: ColliderGeometry,
    }

    pub enum TopologyCommand {
        RemoveRigid(BodyId),
        SpawnFragment(Fragment),
    }

    #[derive(Default)]
    pub struct StepOutput {
        pub impulses: Vec<Impulse>,
        pub topology: Vec<TopologyCommand>,
        pub meshes: Vec<MeshSnapshot>,
    }

    pub struct MeshSnapshot {
        pub id: u64,
        pub positions: Vec<[f32; 3]>,
        pub triangles: Vec<[u32; 3]>,
    }

    /// External solvers consume a snapshot, then return commands for the owner to validate/apply.
    pub trait Subsystem {
        type Error;
        fn step(&mut self, input: StepInput<'_>) -> Result<StepOutput, Self::Error>;
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Scenario {
    SoftOnly,
    DeformableCollider,
}

pub fn make_scene(scenario: Scenario) -> (PhysicsWorld, SoftBodyHandle) {
    let mut world = PhysicsWorld::new();
    world.integration_parameters.dt = DT;
    world.insert_collider(
        ColliderBuilder::cuboid(10.0, 0.5, 10.0).translation(Vector::new(0.0, -0.5, 0.0)),
        None,
    );
    let builder = SoftBodyBuilder::cuboid(CENTER, HALF, 5, 3, 3)
        .particle_mass(0.05)
        .can_sleep(false);
    let builder = match scenario {
        Scenario::SoftOnly => builder.no_surface_collider(),
        Scenario::DeformableCollider => builder,
    };
    let handle = world.insert_soft_body(builder);
    (world, handle)
}

/// Builds a closed, tessellated skin just inside the body's volumetric cage.
pub fn skinned_scene() -> (PhysicsWorld, SoftBodyHandle) {
    let mut world = PhysicsWorld::new();
    world.integration_parameters.dt = DT;
    world.insert_collider(
        ColliderBuilder::cuboid(10.0, 0.5, 10.0).translation(Vector::new(0.0, -0.5, 0.0)),
        None,
    );
    let (vertices, triangles) = box_skin(CENTER, HALF * 0.95, 8);
    let h = world.insert_soft_body(
        SoftBodyBuilder::cuboid(CENTER, HALF, 5, 3, 3)
            .skin(vertices, triangles)
            .skin_collision(true)
            .particle_mass(0.05)
            .can_sleep(false),
    );
    (world, h)
}

fn box_skin(center: Vector, half: Vector, subdivisions: usize) -> (Vec<Vector>, Vec<[u32; 3]>) {
    let mut ids = HashMap::new();
    let mut vertices = Vec::new();
    let mut triangles = Vec::new();
    for axis in 0..3 {
        let u = (axis + 1) % 3;
        let v = (axis + 2) % 3;
        for side in [0, subdivisions] {
            for i in 0..subdivisions {
                for j in 0..subdivisions {
                    let mut quad = [0; 4];
                    for (n, (du, dv)) in [(0, 0), (1, 0), (1, 1), (0, 1)].into_iter().enumerate() {
                        let mut grid = [0; 3];
                        grid[axis] = side;
                        grid[u] = i + du;
                        grid[v] = j + dv;
                        quad[n] = *ids.entry(grid).or_insert_with(|| {
                            let coord = |k| -1.0 + 2.0 * grid[k] as f32 / subdivisions as f32;
                            vertices
                                .push(center + Vector::new(coord(0), coord(1), coord(2)) * half);
                            (vertices.len() - 1) as u32
                        });
                    }
                    for mut triangle in [[quad[0], quad[1], quad[2]], [quad[0], quad[2], quad[3]]] {
                        let [a, b, c] = triangle.map(|index| vertices[index as usize]);
                        if (b - a).cross(c - a).dot(a - center) < 0.0 {
                            triangle.swap(1, 2);
                        }
                        triangles.push(triangle);
                    }
                }
            }
        }
    }
    (vertices, triangles)
}

pub fn cut_in_half(world: &mut PhysicsWorld, handle: SoftBodyHandle) -> Option<SoftBodyTearEvent> {
    let blade = [
        Vector::new(0.1, -5.0, -5.0),
        Vector::new(0.1, 15.0, -5.0),
        Vector::new(0.1, -5.0, 15.0),
    ];
    world.cut_soft_body(handle, &blade)
}

pub fn check_state(world: &PhysicsWorld) -> Result<(), String> {
    if !world.quarantine().is_empty() {
        return Err("Rapier quarantined a body or collider".into());
    }
    for (_, body) in world.bodies.iter() {
        if !body.translation().is_finite()
            || !body.linvel().is_finite()
            || !body.angvel().is_finite()
            || !body.rotation().is_finite()
        {
            return Err("non-finite rigid-body state".into());
        }
    }
    for (_, body) in world.soft_bodies.iter() {
        body.validate_topology()
            .map_err(|e| format!("invalid topology: {e:?}"))?;
        if (0..body.num_particles()).any(|i| {
            !body.particle_position(i).is_finite() || !body.particle_velocity(i).is_finite()
        }) {
            return Err("non-finite particle state".into());
        }
        if body
            .meshes()
            .any(|mesh| mesh.vertex_positions(body).any(|p| !p.is_finite()))
        {
            return Err("non-finite mesh vertex".into());
        }
    }
    Ok(())
}

pub struct Timing {
    pub mean: Duration,
    pub p95: Duration,
}

/// Separate headless wall-clock runs, including validation outside the timed interval.
pub fn benchmark(scenario: Scenario, warmup: usize, steps: usize) -> Result<Timing, String> {
    if steps == 0 {
        return Err("measurement requires at least one step".into());
    }
    let (mut world, _) = make_scene(scenario);
    for _ in 0..warmup {
        world.step();
        check_state(&world)?;
    }
    let mut times = Vec::with_capacity(steps);
    for _ in 0..steps {
        let start = Instant::now();
        world.step();
        times.push(start.elapsed());
        check_state(&world)?;
    }
    times.sort_unstable();
    let total: Duration = times.iter().copied().sum();
    Ok(Timing {
        mean: total / steps as u32,
        p95: times[(steps * 95).div_ceil(100) - 1],
    })
}
