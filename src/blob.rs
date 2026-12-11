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
    triangles: Vec<[usize; 3]>,
    previous_shape: [f32; 3],
    current_shape: [f32; 3],
    shape_velocity: [f32; 3],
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
            triangles,
            previous_shape: [1.0; 3],
            current_shape: [1.0; 3],
            shape_velocity: [0.0; 3],
            color: [0.96, 0.55, 0.22, 1.0],
        }
    }

    pub fn step(&mut self, state: BoxState, controller: ControllerState, dt: f32) {
        self.previous_shape = self.current_shape;
        let landing = (state.linear_acceleration[1] / 80.0).clamp(0.0, 0.35);
        let speed = Vec3::from_array(state.linear_velocity).truncate().length();
        let mut target = [
            (1.0 + speed * 0.025).clamp(1.0, 1.15),
            (1.0 - landing * 0.7).clamp(0.72, 1.0),
            1.0,
        ];
        if controller.grounded {
            target[0] = target[0].min(1.06);
            target[1] = target[1].min(0.88);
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
        let omega = std::f32::consts::TAU * SPRING_FREQUENCY;
        for (axis, target) in target.into_iter().enumerate() {
            let displacement = self.current_shape[axis] - target;
            self.shape_velocity[axis] += (-omega * omega * displacement
                - 2.0 * SPRING_DAMPING * omega * self.shape_velocity[axis])
                * dt;
            self.current_shape[axis] =
                (self.current_shape[axis] + self.shape_velocity[axis] * dt).clamp(0.65, 1.15);
        }
        self.color = if controller.heavy {
            [0.46, 0.28, 0.21, 1.0]
        } else {
            [0.96, 0.55, 0.22, 1.0]
        };
    }

    pub fn mesh(&self, alpha: f32) -> BlobMesh {
        let alpha = alpha.clamp(0.0, 1.0);
        let shape = std::array::from_fn(|axis| {
            self.previous_shape[axis]
                + (self.current_shape[axis] - self.previous_shape[axis]) * alpha
        });
        let scale = Vec3::from_array(shape);
        let mut vertices = Vec::with_capacity(self.triangles.len() * 3);
        for triangle in &self.triangles {
            for index in triangle {
                let direction = self.directions[*index];
                let position = direction * scale;
                let normal = (direction / scale).normalize_or_zero();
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
}
