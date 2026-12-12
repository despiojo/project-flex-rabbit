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
        if controller.liquid {
            target[0] = 1.15;
            target[1] = 0.65;
            target[2] = 1.0;
        } else {
            target[2] = (1.0 / (target[0] * target[1]).sqrt()).clamp(0.85, 1.15);
            if controller.squeezed {
                target[2] = target[2].min(1.0);
            }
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
        self.color = if controller.liquid {
            [0.30, 0.62, 0.95, 1.0]
        } else if controller.heavy {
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
            ..Default::default()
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
        liquid: soft.liquid,
        heavy,
        facing_x: 1.0,
        no_shader_eyes: false,
    }
}

/// High-detail diorama version of `soft_body_mesh`: Catmull-Rom smooth perimeter when
/// elastic, and a cohesive 2.5D marching-squares metaball dome when melted. Physics
/// remains authoritative and unchanged.
pub fn soft_body_diorama_mesh(
    soft: &flex_physics::SoftBodyState,
    core: [f32; 3],
    half_extents: [f32; 3],
    alpha: f32,
    heavy: bool,
    facing_x: f32,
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
        build_metaball_liquid_mesh(&points, radius, half_extents[2] * 0.68, &mut push);
        if vertices.is_empty() {
            return BlobMesh {
                facing_x,
                ..soft_body_mesh(
                    soft,
                    core.to_array(),
                    half_extents,
                    alpha,
                    heavy,
                )
            };
        }
    } else {
        const DIORAMA_STACKS: usize = 14;
        let n = points.len();
        let centroid = points.iter().copied().sum::<Vec3>() / n as f32;
        let mut smooth_pts: Vec<Vec3> = (0..n)
            .map(|i| {
                let tangent = points[(i + 1) % n] - points[(i + n - 1) % n];
                let outward = Vec3::new(tangent.y, -tangent.x, 0.0).normalize_or_zero();
                points[i] + outward * radius
            })
            .collect();
        // Corner-cutting stays strictly inside the convex hull of the expanded rim.
        for _ in 0..2 {
            let len = smooth_pts.len();
            let mut next = Vec::with_capacity(len * 2);
            for i in 0..len {
                let a = smooth_pts[i];
                let b = smooth_pts[(i + 1) % len];
                next.push(a * 0.75 + b * 0.25);
                next.push(a * 0.25 + b * 0.75);
            }
            smooth_pts = next;
        }
        let m = smooth_pts.len();
        let rim: Vec<(Vec3, Vec3)> = (0..m)
            .map(|i| {
                let tangent = smooth_pts[(i + 1) % m] - smooth_pts[(i + m - 1) % m];
                let outward = Vec3::new(tangent.y, -tangent.x, 0.0).normalize_or_zero();
                (smooth_pts[i], outward)
            })
            .collect();
        let depth = half_extents[2] * 1.12;
        let ring = |stack: usize, i: usize| {
            let angle = std::f32::consts::PI * (stack as f32 / DIORAMA_STACKS as f32 - 0.5);
            let (sin, cos) = angle.sin_cos();
            let (point, outward) = rim[i % m];
            (
                centroid + (point - centroid) * cos + Vec3::Z * depth * sin,
                outward * cos + Vec3::Z * sin,
            )
        };
        for stack in 0..DIORAMA_STACKS {
            for i in 0..m {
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
            [0.04, 0.18, 0.10, 1.0]
        } else if soft.liquid {
            [0.03, 0.34, 0.78, 1.0]
        } else {
            [0.06, 0.52, 0.12, 1.0]
        },
        liquid: soft.liquid,
        heavy,
        facing_x,
        no_shader_eyes: false,
    }
}

#[derive(Clone, Copy)]
struct MetaballVertex {
    x: f32,
    y: f32,
    z: f32,
    nx: f32,
    ny: f32,
    nz: f32,
}

fn build_metaball_liquid_mesh(
    points: &[Vec3],
    radius: f32,
    max_depth: f32,
    push: &mut impl FnMut(Vec3, Vec3),
) {
    if points.is_empty() {
        return;
    }
    let r_eff = (radius * 2.95).max(0.18);
    let r2 = r_eff * r_eff;
    let pad = r_eff * 1.05;
    let mut all_points = points.to_vec();
    let half = points.len() / 2;
    if half > 0 {
        for i in 0..half {
            let a = points[i];
            let b = points[i + half];
            let dist = a.distance(b);
            if dist > r_eff * 0.5 && dist < (radius * 14.0).max(1.15) {
                let steps = ((dist / (r_eff * 0.75)).ceil() as usize).clamp(2, 6);
                for s in 1..steps {
                    let t = s as f32 / steps as f32;
                    all_points.push(a.lerp(b, t));
                }
            }
        }
    }
    let points = &all_points;
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for p in points {
        min_x = min_x.min(p.x);
        max_x = max_x.max(p.x);
        min_y = min_y.min(p.y);
        max_y = max_y.max(p.y);
    }
    min_x -= pad;
    max_x += pad;
    min_y -= pad;
    max_y += pad;
    let span_x = (max_x - min_x).max(0.1);
    let span_y = (max_y - min_y).max(0.1);
    let step = (span_x / 54.0).max(span_y / 46.0).max(radius * 0.34);
    let nx = ((span_x / step).ceil() as usize).clamp(4, 58);
    let ny = ((span_y / step).ceil() as usize).clamp(4, 50);
    let dx_cell = span_x / nx as f32;
    let dy_cell = span_y / ny as f32;

    const THRESHOLD: f32 = 0.24;
    let stride = nx + 1;
    let mut field = Vec::with_capacity((nx + 1) * (ny + 1));
    let mut grads = Vec::with_capacity((nx + 1) * (ny + 1));

    for iy in 0..=ny {
        let y = min_y + iy as f32 * dy_cell;
        for ix in 0..=nx {
            let x = min_x + ix as f32 * dx_cell;
            let mut val = 0.0_f32;
            let mut gx = 0.0_f32;
            let mut gy = 0.0_f32;
            for p in points {
                let dx = x - p.x;
                let dy = y - p.y;
                let d2 = dx * dx + dy * dy;
                if d2 < r2 {
                    let q = 1.0 - d2 / r2;
                    let q2 = q * q;
                    val += q2 * q;
                    let df = -6.0 * q2 / r2;
                    gx += dx * df;
                    gy += dy * df;
                }
            }
            field.push(val);
            grads.push([gx, gy]);
        }
    }

    let make_vertex = |x: f32, y: f32, val: f32, grad: [f32; 2]| -> MetaballVertex {
        let excess = (val - THRESHOLD).max(0.0);
        let z = max_depth * (excess / (excess + 0.95)).sqrt();
        let glen = (grad[0] * grad[0] + grad[1] * grad[1]).sqrt();
        let (ox, oy) = if glen > 1e-6 {
            (-grad[0] / glen, -grad[1] / glen)
        } else {
            (0.0, 0.0)
        };
        let dome_t = (excess / 0.85).clamp(0.0, 1.0);
        let xy_weight = 1.0 - dome_t * 0.72;
        let z_weight = 0.25 + dome_t * 0.75;
        let n = Vec3::new(ox * xy_weight, oy * xy_weight, z_weight).normalize_or_zero();
        MetaballVertex {
            x,
            y,
            z,
            nx: n.x,
            ny: n.y,
            nz: n.z,
        }
    };

    for iy in 0..ny {
        let y0 = min_y + iy as f32 * dy_cell;
        let y1 = min_y + (iy + 1) as f32 * dy_cell;
        for ix in 0..nx {
            let x0 = min_x + ix as f32 * dx_cell;
            let x1 = min_x + (ix + 1) as f32 * dx_cell;
            let idx = [
                iy * stride + ix,
                iy * stride + ix + 1,
                (iy + 1) * stride + ix + 1,
                (iy + 1) * stride + ix,
            ];
            let pos = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
            let inside = idx.map(|i| field[i] >= THRESHOLD);
            if !inside.into_iter().any(|b| b) {
                continue;
            }
            let mut poly = [MetaballVertex {
                x: 0.0,
                y: 0.0,
                z: 0.0,
                nx: 0.0,
                ny: 0.0,
                nz: 1.0,
            }; 8];
            let mut count = 0_usize;
            for edge in 0..4 {
                let a = edge;
                let b = (edge + 1) % 4;
                if inside[a] {
                    poly[count] = make_vertex(pos[a][0], pos[a][1], field[idx[a]], grads[idx[a]]);
                    count += 1;
                }
                if inside[a] != inside[b] {
                    let va = field[idx[a]];
                    let vb = field[idx[b]];
                    let t = ((THRESHOLD - va) / (vb - va)).clamp(0.0, 1.0);
                    let mx = pos[a][0] + (pos[b][0] - pos[a][0]) * t;
                    let my = pos[a][1] + (pos[b][1] - pos[a][1]) * t;
                    let gx = grads[idx[a]][0] + (grads[idx[b]][0] - grads[idx[a]][0]) * t;
                    let gy = grads[idx[a]][1] + (grads[idx[b]][1] - grads[idx[a]][1]) * t;
                    poly[count] = make_vertex(mx, my, THRESHOLD, [gx, gy]);
                    count += 1;
                }
            }
            if count < 3 {
                continue;
            }
            for k in 1..count - 1 {
                for v in [poly[0], poly[k], poly[k + 1]] {
                    push(Vec3::new(v.x, v.y, v.z), Vec3::new(v.nx, v.ny, v.nz));
                }
                for v in [poly[0], poly[k + 1], poly[k]] {
                    push(Vec3::new(v.x, v.y, -v.z), Vec3::new(v.nx, v.ny, -v.nz));
                }
            }
        }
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

    #[test]
    fn diorama_soft_body_meshes_are_valid_and_deterministic_in_elastic_and_liquid_states() {
        let mut simulation = flex_physics::Simulation::new(flex_physics::Scenario {
            boxes: vec![flex_physics::BoxSpec {
                center: [0.0, 1.0, 0.0],
                half_extents: [0.3, 0.5, 0.3],
                ..Default::default()
            }],
            controller: Some(ControllerSpec {
                soft_body: Some(flex_physics::SoftBodySpec::default()),
                ..ControllerSpec::default()
            }),
            ..Default::default()
        })
        .unwrap();
        let body = ControllerSpec::default().body;
        simulation.advance_steps(20).unwrap();
        let state = simulation.box_state(body).unwrap();
        let soft = simulation.soft_body_state().unwrap();
        let elastic_a = soft_body_diorama_mesh(
            &soft,
            state.pose.translation,
            state.half_extents,
            0.5,
            false,
            1.0,
        );
        let elastic_b = soft_body_diorama_mesh(
            &soft,
            state.pose.translation,
            state.half_extents,
            0.5,
            false,
            1.0,
        );
        assert_eq!(elastic_a.vertices, elastic_b.vertices);
        assert!(!elastic_a.liquid);
        assert!(!elastic_a.vertices.is_empty());
        assert_eq!(elastic_a.vertices.len() % 3, 0);
        assert!(elastic_a.vertices.iter().all(|v| {
            v.position.iter().all(|x| x.is_finite()) && Vec3::from_array(v.normal).is_normalized()
        }));

        simulation
            .set_abilities(Abilities {
                melt: true,
                ..Abilities::default()
            })
            .unwrap();
        simulation
            .set_control_input(flex_physics::ControlInput {
                melt: true,
                ..Default::default()
            })
            .unwrap();
        simulation.advance_steps(30).unwrap();
        let state = simulation.box_state(body).unwrap();
        let soft = simulation.soft_body_state().unwrap();
        assert!(soft.liquid);
        let liquid = soft_body_diorama_mesh(
            &soft,
            state.pose.translation,
            state.half_extents,
            1.0,
            false,
            -1.0,
        );
        assert!(liquid.liquid);
        assert!(!liquid.vertices.is_empty());
        assert_eq!(liquid.vertices.len() % 3, 0);
        assert!(liquid.vertices.iter().all(|v| {
            v.position.iter().all(|x| x.is_finite() && x.abs() < 15.0)
                && Vec3::from_array(v.normal).is_normalized()
        }));
        let max_p_y = soft
            .particles
            .iter()
            .map(|p| (p.position[1] - state.pose.translation[1]) / state.half_extents[1].max(0.05))
            .fold(f32::NEG_INFINITY, f32::max);
        let max_v_y = liquid
            .vertices
            .iter()
            .map(|v| v.position[1])
            .fold(f32::NEG_INFINITY, f32::max);
        let r_norm = soft.spec.particle_radius / state.half_extents[1].max(0.05);
        assert!(
            max_v_y <= max_p_y + r_norm * 2.6 + 0.05,
            "liquid mesh bloated above particles: max_v_y={max_v_y}, max_p_y={max_p_y}"
        );
    }
}
