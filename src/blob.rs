//! Render-only blob look for the player (`player.appearance: "blob"`).
//!
//! A fixed icosphere is deformed around the physics core: it follows the
//! collider size (squeezed included), stretches along the velocity, squashes on
//! landing, flattens against the ground and the wall it clings to, and darkens
//! while heavy. It reads physics state once per fixed step and never mutates it;
//! frames only interpolate between the last two steps.

use std::{
    collections::HashMap,
    sync::{Arc, OnceLock},
};

use flex_physics::{BoxState, ControllerState};
use glam::Vec3;

/// 162 shared vertices, 320 triangles and 960 vertices in the GPU triangle list.
const SUBDIVISIONS: u32 = 2;
const SPRING_STIFFNESS: f32 = 220.0;
const SPRING_DAMPING: f32 = 16.0;
/// Stretch target per m/s along each world axis, in log-scale units.
const STRETCH_PER_SPEED: f32 = 0.03;
const MAX_STRETCH_TARGET: f32 = 0.25;
/// Squash impulse per m/s of landing speed.
const IMPACT_GAIN: f32 = 0.12;
const LANDING_THRESHOLD: f32 = 1.0;
/// Bound of the per-axis log-scale deformation: the scale stays in
/// `[exp(-MAX_DEFORMATION), exp(MAX_DEFORMATION)]` times the rest radius.
pub const MAX_DEFORMATION: f32 = 0.45;
const MAX_DEFORMATION_RATE: f32 = 8.0;
/// Fraction of the gap to the collider size closed per step.
const SHAPE_RATE: f32 = 0.35;
const HEAVY_RATE: f32 = 0.2;
const HEAVY_DARKEN: f32 = 0.45;
const MAX_STEP_SECONDS: f32 = 0.1;

/// Physics facts the blob reads after one fixed step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlobInput {
    /// Current collider half extents (already squeezed when squeezing).
    pub half_extents: [f32; 3],
    pub velocity: [f32; 3],
    pub grounded: bool,
    /// Side of the wall being clung to: -1 left, 1 right, 0 none.
    pub wall_side: f32,
    pub heavy: bool,
}

impl BlobInput {
    pub fn from_physics(body: &BoxState, controller: &ControllerState) -> Self {
        // Clinging requires pushing into the wall, so the input gives its side.
        let wall_side = if controller.clinging && controller.input.move_x != 0.0 {
            controller.input.move_x.signum()
        } else {
            0.0
        };
        Self {
            half_extents: body.half_extents,
            velocity: body.linear_velocity,
            grounded: controller.grounded,
            wall_side,
            heavy: controller.heavy,
        }
    }

    fn is_valid(&self) -> bool {
        self.half_extents.iter().all(|h| h.is_finite() && *h > 0.0)
            && self.velocity.iter().all(|v| v.is_finite())
            && self.wall_side.is_finite()
    }
}

/// One vertex of the blob triangle list, relative to the body centre in world axes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlobVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
}

/// Non-indexed triangle list of the blob for one interpolated frame.
#[derive(Clone, Debug, PartialEq)]
pub struct BlobSurface {
    pub vertices: Vec<BlobVertex>,
}

struct Sphere {
    directions: Vec<Vec3>,
    triangles: Vec<[u32; 3]>,
}

fn sphere() -> Arc<Sphere> {
    static SPHERE: OnceLock<Arc<Sphere>> = OnceLock::new();
    SPHERE
        .get_or_init(|| {
            let (directions, triangles) = icosphere(SUBDIVISIONS);
            Arc::new(Sphere {
                directions,
                triangles,
            })
        })
        .clone()
}

fn icosphere(subdivisions: u32) -> (Vec<Vec3>, Vec<[u32; 3]>) {
    let t = (1.0 + 5.0_f32.sqrt()) / 2.0;
    let mut vertices: Vec<Vec3> = [
        [-1.0, t, 0.0],
        [1.0, t, 0.0],
        [-1.0, -t, 0.0],
        [1.0, -t, 0.0],
        [0.0, -1.0, t],
        [0.0, 1.0, t],
        [0.0, -1.0, -t],
        [0.0, 1.0, -t],
        [t, 0.0, -1.0],
        [t, 0.0, 1.0],
        [-t, 0.0, -1.0],
        [-t, 0.0, 1.0],
    ]
    .into_iter()
    .map(|v| Vec3::from_array(v).normalize())
    .collect();
    let mut triangles: Vec<[u32; 3]> = vec![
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
    for _ in 0..subdivisions {
        let mut midpoints = HashMap::new();
        let mut next = Vec::with_capacity(triangles.len() * 4);
        for [a, b, c] in triangles {
            let ab = midpoint(&mut vertices, &mut midpoints, a, b);
            let bc = midpoint(&mut vertices, &mut midpoints, b, c);
            let ca = midpoint(&mut vertices, &mut midpoints, c, a);
            next.extend([[a, ab, ca], [b, bc, ab], [c, ca, bc], [ab, bc, ca]]);
        }
        triangles = next;
    }
    (vertices, triangles)
}

fn midpoint(vertices: &mut Vec<Vec3>, cache: &mut HashMap<(u32, u32), u32>, a: u32, b: u32) -> u32 {
    *cache.entry((a.min(b), a.max(b))).or_insert_with(|| {
        let index = vertices.len() as u32;
        let point = (vertices[a as usize] + vertices[b as usize]) * 0.5;
        vertices.push(point.normalize());
        index
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Shape {
    /// Rest radii; follow the collider half extents.
    radii: Vec3,
    /// Per-axis log-scale deformation.
    deformation: Vec3,
    heavy: f32,
    /// Depth of the support plane below the centre while grounded.
    support: Option<f32>,
    /// Signed X of the wall plane while clinging.
    wall: Option<f32>,
}

impl Shape {
    fn at_rest(input: &BlobInput) -> Self {
        let half = Vec3::from_array(input.half_extents);
        Self {
            radii: half,
            deformation: Vec3::ZERO,
            heavy: if input.heavy { 1.0 } else { 0.0 },
            support: input.grounded.then_some(half.y),
            wall: (input.wall_side != 0.0).then(|| input.wall_side.signum() * half.x),
        }
    }
}

/// Deterministic blob state advanced once per fixed physics step.
pub struct BlobVisual {
    sphere: Arc<Sphere>,
    previous: Shape,
    current: Shape,
    rate: Vec3,
    last_velocity_y: f32,
    was_grounded: bool,
}

impl BlobVisual {
    /// Starts at rest around the given state; invalid input yields a unit blob.
    pub fn new(input: &BlobInput) -> Self {
        let input = if input.is_valid() {
            *input
        } else {
            BlobInput {
                half_extents: [0.5; 3],
                velocity: [0.0; 3],
                grounded: false,
                wall_side: 0.0,
                heavy: false,
            }
        };
        let shape = Shape::at_rest(&input);
        Self {
            sphere: sphere(),
            previous: shape,
            current: shape,
            rate: Vec3::ZERO,
            last_velocity_y: input.velocity[1],
            was_grounded: input.grounded,
        }
    }

    /// Advances one fixed step of `dt` seconds. Invalid input keeps the state.
    pub fn step(&mut self, input: &BlobInput, dt: f32) {
        if !input.is_valid() || !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let dt = dt.min(MAX_STEP_SECONDS);
        let velocity = Vec3::from_array(input.velocity);
        let half = Vec3::from_array(input.half_extents);
        self.previous = self.current;
        let mut shape = self.current;
        // Grows smoothly but never exceeds a shrinking collider.
        shape.radii = (shape.radii + (half - shape.radii) * SHAPE_RATE).min(half);
        let stretch = (velocity.abs() * STRETCH_PER_SPEED).min(Vec3::splat(MAX_STRETCH_TARGET));
        let target = stretch - Vec3::splat((stretch.x + stretch.y + stretch.z) / 3.0);
        let acceleration =
            (target - shape.deformation) * SPRING_STIFFNESS - self.rate * SPRING_DAMPING;
        self.rate += acceleration * dt;
        if input.grounded && !self.was_grounded {
            let landing = (-self.last_velocity_y).max(0.0);
            if landing > LANDING_THRESHOLD {
                self.rate += Vec3::new(0.5, -1.0, 0.5) * (IMPACT_GAIN * landing);
            }
        }
        self.rate = self.rate.clamp(
            Vec3::splat(-MAX_DEFORMATION_RATE),
            Vec3::splat(MAX_DEFORMATION_RATE),
        );
        shape.deformation += self.rate * dt;
        for axis in 0..3 {
            let value = shape.deformation[axis];
            if value.abs() > MAX_DEFORMATION {
                shape.deformation[axis] = value.clamp(-MAX_DEFORMATION, MAX_DEFORMATION);
                self.rate[axis] = 0.0;
            }
        }
        let heavy = if input.heavy { 1.0 } else { 0.0 };
        shape.heavy += (heavy - shape.heavy) * HEAVY_RATE;
        shape.support = input.grounded.then_some(half.y);
        shape.wall = (input.wall_side != 0.0).then(|| input.wall_side.signum() * half.x);
        self.current = shape;
        self.last_velocity_y = velocity.y;
        self.was_grounded = input.grounded;
    }

    /// Triangle list between the last two steps; `alpha` 0 is the previous step.
    pub fn surface(&self, alpha: f32) -> BlobSurface {
        let alpha = if alpha.is_finite() {
            alpha.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let (a, b) = (self.previous, self.current);
        let radii = a.radii.lerp(b.radii, alpha);
        let deformation = a.deformation.lerp(b.deformation, alpha);
        let scale = radii
            * Vec3::new(
                deformation.x.exp(),
                deformation.y.exp(),
                deformation.z.exp(),
            );
        // Keep the deformed blob touching its support and wall instead of floating.
        let mut offset = Vec3::ZERO;
        if let Some(support) = b.support {
            offset.y = scale.y - support;
        }
        if let Some(wall) = b.wall {
            offset.x = wall - wall.signum() * scale.x;
        }
        let points: Vec<(Vec3, Vec3)> = self
            .sphere
            .directions
            .iter()
            .map(|&direction| {
                let mut position = direction * scale + offset;
                let mut normal = (direction / scale).normalize_or_zero();
                if let Some(support) = b.support
                    && position.y < -support
                {
                    position.y = -support;
                    normal = Vec3::NEG_Y;
                }
                if let Some(wall) = b.wall
                    && (position.x - wall) * wall.signum() > 0.0
                {
                    position.x = wall;
                    normal = Vec3::X * wall.signum();
                }
                (position, normal)
            })
            .collect();
        let vertices = self
            .sphere
            .triangles
            .iter()
            .flat_map(|triangle| {
                triangle.map(|index| {
                    let (position, normal) = points[index as usize];
                    BlobVertex {
                        position: position.to_array(),
                        normal: normal.to_array(),
                    }
                })
            })
            .collect();
        BlobSurface { vertices }
    }

    /// Base color darkened while heavy, interpolated like the shape.
    pub fn color(&self, base: [f32; 4], alpha: f32) -> [f32; 4] {
        let alpha = if alpha.is_finite() {
            alpha.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let heavy = self.previous.heavy + (self.current.heavy - self.previous.heavy) * alpha;
        let factor = 1.0 - HEAVY_DARKEN * heavy;
        [
            base[0] * factor,
            base[1] * factor,
            base[2] * factor,
            base[3],
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 60.0;

    fn input(half_extents: [f32; 3], velocity: [f32; 3], grounded: bool) -> BlobInput {
        BlobInput {
            half_extents,
            velocity,
            grounded,
            wall_side: 0.0,
            heavy: false,
        }
    }

    fn positions(surface: &BlobSurface) -> impl Iterator<Item = Vec3> + '_ {
        surface
            .vertices
            .iter()
            .map(|vertex| Vec3::from_array(vertex.position))
    }

    #[test]
    fn mesh_has_a_fixed_closed_vertex_count() {
        let blob = BlobVisual::new(&input([0.5; 3], [0.0; 3], true));
        assert_eq!(blob.sphere.directions.len(), 162);
        assert_eq!(blob.sphere.triangles.len(), 320);
        assert!(blob.surface(1.0).vertices.len() < 1_000);
        // Closed: every edge is shared by exactly two triangles.
        let mut edges = HashMap::new();
        for [a, b, c] in &blob.sphere.triangles {
            for (p, q) in [(a, b), (b, c), (c, a)] {
                *edges.entry((*p.min(q), *p.max(q))).or_insert(0) += 1;
            }
        }
        assert!(edges.values().all(|&count| count == 2));
    }

    #[test]
    fn same_inputs_give_identical_vertices() {
        let script: Vec<BlobInput> = (0..180)
            .map(|step| {
                let t = step as f32 * DT;
                let grounded = step % 60 > 40;
                BlobInput {
                    half_extents: if step > 120 {
                        [0.6, 0.3, 0.5]
                    } else {
                        [0.5; 3]
                    },
                    velocity: [3.0 * t.sin(), if grounded { 0.0 } else { -8.0 }, 0.0],
                    grounded,
                    wall_side: if step % 50 < 10 { 1.0 } else { 0.0 },
                    heavy: step > 90,
                }
            })
            .collect();
        let mut a = BlobVisual::new(&script[0]);
        let mut b = BlobVisual::new(&script[0]);
        for (step, input) in script.iter().enumerate() {
            a.step(input, DT);
            b.step(input, DT);
            let alpha = (step % 7) as f32 / 7.0;
            assert_eq!(a.surface(alpha), b.surface(alpha));
            assert_eq!(
                a.color([1.0, 0.8, 0.12, 1.0], alpha),
                b.color([1.0, 0.8, 0.12, 1.0], alpha)
            );
        }
    }

    #[test]
    fn rest_shape_is_the_collider_ellipsoid() {
        let half = [0.5, 0.4, 0.3];
        let rest = input(half, [0.0; 3], true);
        let mut blob = BlobVisual::new(&rest);
        for _ in 0..120 {
            blob.step(&rest, DT);
        }
        let half = Vec3::from_array(half);
        for position in positions(&blob.surface(0.5)) {
            assert!(
                ((position / half).length() - 1.0).abs() < 1e-4,
                "{position}"
            );
        }
    }

    #[test]
    fn deformation_stays_bounded_after_a_30_m_s_impact() {
        let half = Vec3::splat(0.5);
        let mut blob = BlobVisual::new(&input(half.to_array(), [0.0, -30.0, 0.0], false));
        for _ in 0..30 {
            blob.step(&input(half.to_array(), [0.0, -30.0, 0.0], false), DT);
        }
        let rest = input(half.to_array(), [0.0; 3], true);
        let bound = half * (2.0 * MAX_DEFORMATION.exp()) + Vec3::splat(1e-4);
        let mut lowest_top = f32::INFINITY;
        for _ in 0..300 {
            blob.step(&rest, DT);
            for alpha in [0.0, 0.5, 1.0] {
                let surface = blob.surface(alpha);
                let mut top = f32::NEG_INFINITY;
                for position in positions(&surface) {
                    assert!(position.is_finite());
                    assert!(position.abs().cmple(bound).all(), "{position}");
                    assert!(position.y >= -half.y - 1e-5, "sank below support");
                    top = top.max(position.y);
                }
                lowest_top = lowest_top.min(top);
            }
        }
        assert!(
            lowest_top < half.y * 0.9,
            "landing did not squash: lowest top = {lowest_top}"
        );
        for position in positions(&blob.surface(1.0)) {
            assert!(
                ((position / half).length() - 1.0).abs() < 1e-3,
                "did not relax"
            );
        }
    }

    #[test]
    fn squeezed_rest_shape_fits_the_squeezed_collider() {
        let mut blob = BlobVisual::new(&input([0.5; 3], [0.0; 3], true));
        for _ in 0..10 {
            blob.step(&input([0.5; 3], [0.0; 3], true), DT);
        }
        let squeezed = [0.65, 0.25, 0.5];
        for _ in 0..60 {
            blob.step(&input(squeezed, [0.0; 3], true), DT);
        }
        let half = Vec3::from_array(squeezed);
        let surface = blob.surface(1.0);
        let mut extent = Vec3::ZERO;
        for position in positions(&surface) {
            assert!(
                position.abs().cmple(half + Vec3::splat(1e-5)).all(),
                "{position}"
            );
            extent = extent.max(position.abs());
        }
        assert!((extent - half).abs().max_element() < 1e-3, "{extent}");
    }

    #[test]
    fn heavy_darkens_the_color() {
        let heavy = BlobInput {
            heavy: true,
            ..input([0.5; 3], [0.0; 3], true)
        };
        let mut blob = BlobVisual::new(&input([0.5; 3], [0.0; 3], true));
        let base = [1.0, 0.8, 0.12, 1.0];
        assert_eq!(blob.color(base, 1.0), base);
        for _ in 0..60 {
            blob.step(&heavy, DT);
        }
        let color = blob.color(base, 1.0);
        assert!(color[0] < base[0] * 0.6 && color[3] == base[3]);
    }
}
