use flex_physics::{BoxState, ControllerState};
use glam::Vec3;

use crate::render::{BlobMesh, BlobVertex};

const STACKS: usize = 8;
const SLICES: usize = 16;
const SPRING_FREQUENCY: f32 = 12.0;
const SPRING_DAMPING: f32 = 0.85;

#[derive(Clone, Debug)]
pub struct BlobVisual {
    directions: Vec<Vec3>,
    sponge_normals: Option<Vec<Vec3>>,
    triangles: Vec<[usize; 3]>,
    previous_shape: [f32; 3],
    current_shape: [f32; 3],
    shape_velocity: [f32; 3],
    previous_offset_y: f32,
    offset_y: f32,
    color: [f32; 4],
}

impl BlobVisual {
    pub fn new() -> Self {
        let mut directions = Vec::with_capacity((STACKS + 1) * (SLICES + 1));
        for stack in 0..=STACKS {
            let latitude = std::f32::consts::PI * stack as f32 / STACKS as f32;
            for slice in 0..=SLICES {
                let longitude = std::f32::consts::TAU * slice as f32 / SLICES as f32;
                directions.push(Vec3::new(
                    latitude.sin() * longitude.cos(),
                    latitude.cos(),
                    latitude.sin() * longitude.sin(),
                ));
            }
        }
        let mut triangles = Vec::with_capacity(STACKS * SLICES * 2);
        for stack in 0..STACKS {
            for slice in 0..SLICES {
                let a = stack * (SLICES + 1) + slice;
                let b = a + SLICES + 1;
                triangles.push([a, b, a + 1]);
                triangles.push([a + 1, b, b + 1]);
            }
        }
        Self {
            directions,
            sponge_normals: None,
            triangles,
            previous_shape: [1.0; 3],
            current_shape: [1.0; 3],
            shape_velocity: [0.0; 3],
            previous_offset_y: 0.0,
            offset_y: 0.0,
            color: [0.96, 0.55, 0.22, 1.0],
        }
    }

    pub fn sponge() -> Self {
        const POWER: f32 = 0.7;
        let mut visual = Self::new();
        let signed_pow = |x: f32| x.abs().powf(POWER).copysign(x);
        for direction in &mut visual.directions {
            *direction = Vec3::new(
                signed_pow(direction.x),
                signed_pow(direction.y),
                signed_pow(direction.z),
            );
        }
        let gradient = |x: f32| x.abs().powf(2.0 / POWER - 1.0).copysign(x);
        visual.sponge_normals = Some(
            visual
                .directions
                .iter()
                .map(|&v| Vec3::new(gradient(v.x), gradient(v.y), gradient(v.z)))
                .collect(),
        );
        visual.color = [0.65, 0.45, 0.92, 1.0];
        visual
    }

    pub fn step(&mut self, state: BoxState, controller: ControllerState, dt: f32) {
        self.previous_shape = self.current_shape;
        self.previous_offset_y = self.offset_y;
        let sponge = self.sponge_normals.is_some();
        // The solver can stop a fall one tick before ground support is reported.
        let previous_vy = state.linear_velocity[1] - state.linear_acceleration[1] * dt;
        let landing = if !sponge || controller.grounded || previous_vy < -0.5 {
            (state.linear_acceleration[1] / 80.0).clamp(0.0, 0.35)
        } else {
            0.0
        };
        let speed = Vec3::from_array(state.linear_velocity).truncate().length();
        let mut target = [
            (1.0 + speed * 0.025).clamp(1.0, 1.15),
            (1.0 - landing * 0.7).clamp(0.72, 1.0),
            1.0,
        ];
        if controller.grounded {
            target[0] = target[0].min(1.06);
            target[1] = target[1].min(0.88);
        } else if sponge {
            target[1] += (state.linear_velocity[1].abs() * 0.02).min(0.10);
        }
        if controller.clinging {
            target[0] = 0.82;
            target[1] = target[1].max(1.04);
        }
        if controller.squeezed {
            target[0] = target[0].min(0.96);
            target[1] = target[1].min(0.88);
        }
        target[2] = (1.0 / (target[0] * target[1]).sqrt()).clamp(0.85, 1.15);
        if controller.squeezed {
            target[2] = target[2].min(1.0);
        }
        let dt = dt.clamp(0.0, 0.05);
        if sponge {
            self.step_sponge(target, controller, dt);
        } else {
            let omega = std::f32::consts::TAU * SPRING_FREQUENCY;
            for (axis, target) in target.into_iter().enumerate() {
                let displacement = self.current_shape[axis] - target;
                self.shape_velocity[axis] += (-omega * omega * displacement
                    - 2.0 * SPRING_DAMPING * omega * self.shape_velocity[axis])
                    * dt;
                self.current_shape[axis] =
                    (self.current_shape[axis] + self.shape_velocity[axis] * dt).clamp(0.65, 1.15);
            }
        }
        self.color = if controller.heavy {
            [0.46, 0.28, 0.21, 1.0]
        } else if sponge {
            [0.65, 0.45, 0.92, 1.0]
        } else {
            [0.96, 0.55, 0.22, 1.0]
        };
    }

    fn step_sponge(&mut self, target: [f32; 3], controller: ControllerState, dt: f32) {
        const OMEGA: f32 = std::f32::consts::TAU * 5.0;
        const DAMPING: f32 = 0.48;
        let decay = DAMPING * OMEGA;
        let frequency = OMEGA * (1.0 - DAMPING * DAMPING).sqrt();
        let (sin, cos) = (frequency * dt).sin_cos();
        let fade = (-decay * dt).exp();
        let upper = [
            if controller.squeezed || controller.clinging {
                1.0
            } else {
                1.15
            },
            if controller.squeezed || controller.grounded {
                1.0
            } else {
                1.15
            },
            if controller.squeezed { 1.0 } else { 1.15 },
        ];
        for (axis, (target, upper)) in target.into_iter().zip(upper).enumerate() {
            let offset = self.current_shape[axis] - target;
            let velocity = self.shape_velocity[axis];
            // Exact damped spring with the target held constant for this tick.
            let scale =
                target + fade * (offset * cos + (velocity + decay * offset) / frequency * sin);
            let velocity = fade
                * (velocity * cos - (decay * velocity + OMEGA * OMEGA * offset) / frequency * sin);
            self.current_shape[axis] = scale.clamp(0.65, upper);
            self.shape_velocity[axis] = if scale != self.current_shape[axis] {
                0.0
            } else {
                velocity
            };
        }
        self.offset_y = if controller.grounded {
            self.current_shape[1] - 1.0
        } else {
            0.0
        };
        if controller.squeezed {
            // Both poses use the new collider extents while squeezing.
            self.previous_shape = self.previous_shape.map(|value| value.min(1.0));
            self.previous_offset_y = self
                .previous_offset_y
                .clamp(self.previous_shape[1] - 1.0, 1.0 - self.previous_shape[1]);
        }
    }

    pub fn mesh(&self, alpha: f32) -> BlobMesh {
        let alpha = alpha.clamp(0.0, 1.0);
        let shape = std::array::from_fn(|axis| {
            self.previous_shape[axis]
                + (self.current_shape[axis] - self.previous_shape[axis]) * alpha
        });
        let scale = Vec3::from_array(shape);
        let offset_y = self.previous_offset_y + (self.offset_y - self.previous_offset_y) * alpha;
        let mut vertices = Vec::with_capacity(self.triangles.len() * 3);
        for triangle in &self.triangles {
            for index in triangle {
                let direction = self.directions[*index];
                let position = direction * scale + Vec3::Y * offset_y;
                let base_normal = self
                    .sponge_normals
                    .as_ref()
                    .map_or(direction, |normals| normals[*index]);
                let normal = (base_normal / scale).normalize_or_zero();
                vertices.push(BlobVertex {
                    position: position.to_array(),
                    normal: normal.to_array(),
                });
            }
        }
        BlobMesh {
            vertices,
            color: self.color,
        }
    }
}

impl Default for BlobVisual {
    fn default() -> Self {
        Self::new()
    }
}

const SKIN_STACKS: usize = 8;
const DROP_STACKS: usize = 4;
const DROP_SLICES: usize = 6;

/// Meshes the Rapier skin as it is: an inflated outline through the
/// interpolated particle positions while elastic, and one droplet per
/// particle while liquid. Output is in the player's instance space (offsets
/// from `core` divided by `half_extents`); nothing here feeds back to physics.
pub fn soft_body_mesh(
    soft: &flex_physics::SoftBodyState,
    core: [f32; 3],
    half_extents: [f32; 3],
    alpha: f32,
    heavy: bool,
) -> BlobMesh {
    let alpha = alpha.clamp(0.0, 1.0);
    let core = Vec3::from_array(core);
    let inverse = Vec3::from_array(half_extents).recip();
    let radius = soft.spec.particle_radius;
    let points: Vec<Vec3> = soft
        .particles
        .iter()
        .map(|p| {
            Vec3::from_array(p.previous_position)
                .lerp(Vec3::from_array(p.position), alpha)
                .with_z(0.0)
        })
        .collect();
    let mut vertices = Vec::new();
    let mut push = |position: Vec3, normal: Vec3| {
        vertices.push(BlobVertex {
            position: ((position - core) * inverse).to_array(),
            normal: normal.normalize_or_zero().to_array(),
        });
    };
    if soft.liquid {
        let drop = radius * 2.0;
        let sphere = |stack: usize, slice: usize| {
            let latitude = std::f32::consts::PI * stack as f32 / DROP_STACKS as f32;
            let longitude = std::f32::consts::TAU * slice as f32 / DROP_SLICES as f32;
            Vec3::new(
                latitude.sin() * longitude.cos(),
                latitude.cos(),
                latitude.sin() * longitude.sin(),
            )
        };
        for &center in &points {
            for stack in 0..DROP_STACKS {
                for slice in 0..DROP_SLICES {
                    let quad = [
                        sphere(stack, slice),
                        sphere(stack + 1, slice),
                        sphere(stack, slice + 1),
                        sphere(stack + 1, slice + 1),
                    ];
                    for index in [0, 1, 2, 2, 1, 3] {
                        push(center + quad[index] * drop, quad[index]);
                    }
                }
            }
        }
    } else {
        let n = points.len();
        let centroid = points.iter().copied().sum::<Vec3>() / n as f32;
        // Outward normals of the counter-clockwise ring; the surface passes
        // through the outer edge of each particle ball.
        let rim: Vec<(Vec3, Vec3)> = (0..n)
            .map(|i| {
                let tangent = points[(i + 1) % n] - points[(i + n - 1) % n];
                let outward = Vec3::new(tangent.y, -tangent.x, 0.0).normalize_or_zero();
                (points[i] + outward * radius, outward)
            })
            .collect();
        let depth = half_extents[2];
        let ring = |stack: usize, i: usize| {
            let angle = std::f32::consts::PI * (stack as f32 / SKIN_STACKS as f32 - 0.5);
            let (sin, cos) = angle.sin_cos();
            let (point, outward) = rim[i % n];
            (
                centroid + (point - centroid) * cos + Vec3::Z * depth * sin,
                outward * cos + Vec3::Z * sin,
            )
        };
        for stack in 0..SKIN_STACKS {
            for i in 0..n {
                let quad = [
                    ring(stack, i),
                    ring(stack, i + 1),
                    ring(stack + 1, i),
                    ring(stack + 1, i + 1),
                ];
                for index in [0, 1, 2, 2, 1, 3] {
                    push(quad[index].0, quad[index].1);
                }
            }
        }
    }
    BlobMesh {
        vertices,
        color: if heavy {
            [0.20, 0.42, 0.30, 1.0]
        } else if soft.liquid {
            [0.30, 0.62, 0.95, 1.0]
        } else {
            [0.36, 0.82, 0.52, 1.0]
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flex_physics::{Abilities, ControllerSpec};

    fn sample() -> (BoxState, ControllerState) {
        let simulation = flex_physics::Simulation::new(flex_physics::Scenario {
            controller: Some(ControllerSpec::default()),
            ..Default::default()
        })
        .unwrap();
        (
            simulation
                .box_state(ControllerSpec::default().body)
                .unwrap(),
            simulation.controller_state().unwrap(),
        )
    }

    #[test]
    fn rest_mesh_is_rounded_and_stays_within_its_core_bounds() {
        let (state, controller) = sample();
        let mut visual = BlobVisual::new();
        visual.step(state, controller, 1.0 / 60.0);
        let mesh = visual.mesh(1.0);
        assert_eq!(mesh.vertices.len(), STACKS * SLICES * 6);
        assert!(mesh.vertices.len() < 1_000);
        assert!(
            mesh.vertices
                .iter()
                .flat_map(|vertex| vertex.position)
                .all(f32::is_finite)
        );
        assert!(mesh.vertices.iter().any(|vertex| vertex.position[0] > 0.8));
        assert!(mesh.vertices.iter().any(|vertex| vertex.position[1] < -0.8));
    }

    #[test]
    fn identical_fixed_state_sequences_produce_identical_meshes() {
        let (mut state, mut controller) = sample();
        let mut first = BlobVisual::new();
        let mut second = BlobVisual::new();
        for step in 0..120 {
            state.linear_velocity[0] = (step as f32 * 0.1).sin() * 4.0;
            state.linear_acceleration[1] = if step == 40 { 28.0 } else { -9.81 };
            controller.grounded = step % 30 == 0;
            first.step(state, controller, 1.0 / 60.0);
            second.step(state, controller, 1.0 / 60.0);
        }
        assert_eq!(first.mesh(0.5).vertices, second.mesh(0.5).vertices);
    }

    #[test]
    fn squeeze_and_impact_deformation_remain_bounded() {
        let (mut state, mut controller) = sample();
        let mut visual = BlobVisual::new();
        state.linear_acceleration[1] = 30_000.0;
        controller.squeezed = true;
        controller.abilities = Abilities {
            squeeze: true,
            ..Abilities::default()
        };
        visual.step(state, controller, 1.0 / 60.0);
        let mesh = visual.mesh(1.0);
        for vertex in mesh.vertices {
            assert!(vertex.position.iter().all(|value| value.abs() <= 1.0));
        }
    }

    #[test]
    fn sponge_recovers_after_impact_and_stays_inside_squeezed_bounds() {
        let (mut state, mut controller) = sample();
        let mut visual = BlobVisual::sponge();
        let dt = 1.0 / 60.0;
        controller.grounded = true;
        for _ in 0..60 {
            visual.step(state, controller, dt);
        }
        state.linear_acceleration[1] = 100.0;
        for tick in 0..4 {
            controller.grounded = tick != 0;
            visual.step(state, controller, dt);
            if tick == 0 {
                assert!(visual.current_shape[1] < 0.875);
            }
        }
        assert!(visual.current_shape[1] < 0.81);
        state.linear_acceleration[1] = 0.0;
        let mut rebound: f32 = 0.0;
        for _ in 0..30 {
            visual.step(state, controller, dt);
            rebound = rebound.max(visual.current_shape[1]);
        }
        assert!((0.89..0.92).contains(&rebound));
        assert!((visual.current_shape[1] - 0.88).abs() < 0.001);
        state.linear_velocity = [6.0, 0.0, 0.0];
        controller.squeezed = true;
        visual.step(state, controller, dt);
        for alpha in [0.0, 0.5, 1.0] {
            let mesh = visual.mesh(alpha);
            assert!(mesh.vertices.iter().all(|vertex| {
                vertex.position.iter().all(|value| value.abs() <= 1.00001)
                    && Vec3::from_array(vertex.normal).is_normalized()
            }));
            let foot = mesh
                .vertices
                .iter()
                .map(|vertex| vertex.position[1])
                .fold(0.0, f32::min);
            assert!((foot + 1.0).abs() < 1e-5);
        }
    }
}
