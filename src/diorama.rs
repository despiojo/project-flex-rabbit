use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Quat, Vec3};

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct DioramaVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
pub enum SurfaceMaterial {
    #[default]
    Crate = 0,
    StoneFloor = 1,
    StonePlatform = 2,
    BouncePad = 3,
    Grate = 4,
    PickupOrb = 5,
    GoalFrame = 6,
    GoalCore = 7,
    RuinStone = 8,
    RuinBrass = 9,
    Foliage = 10,
    PickupAura = 11,
    IronCrate = 12,
    PlainStone = 13,
    EyeSclera = 14,
    EyePupil = 15,
    StickyGel = 16,
    Water = 17,
    SlimeTrail = 18,
    SlimeDroplet = 19,
}

impl SurfaceMaterial {
    pub fn as_f32(self) -> f32 {
        self as u32 as f32
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DioramaShape {
    #[default]
    BeveledBox,
    Sphere,
    Crystal,
    Cylinder,
    HourglassStrand,
    Teardrop,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct PointLight {
    pub position: [f32; 3],
    pub radius: f32,
    pub color: [f32; 3],
    pub intensity: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct DioramaProp {
    pub transform: Mat4,
    pub half_extents: [f32; 3],
    pub color: [f32; 4],
    pub material: SurfaceMaterial,
    pub shape: DioramaShape,
    pub emissive: f32,
    pub fog_boost: f32,
    pub casts_shadow: bool,
}

#[derive(Clone, Debug)]
pub struct MeshData {
    pub vertices: Vec<DioramaVertex>,
    pub indices: Vec<u16>,
}

/// Unit box `[-0.5, 0.5]^3` with subtle watertight chamfered edges and smooth corner/edge normals.
pub fn beveled_box_mesh() -> MeshData {
    const CHAMFER: f32 = 0.035;
    let h = 0.5 - CHAMFER;
    let stops = [-0.5, -h, h, 0.5];
    let faces = [
        (Vec3::X, Vec3::Y, Vec3::Z),
        (-Vec3::X, Vec3::Y, -Vec3::Z),
        (-Vec3::Z, Vec3::Y, Vec3::X),
        (Vec3::Z, Vec3::Y, -Vec3::X),
        (Vec3::X, -Vec3::Z, Vec3::Y),
        (Vec3::X, Vec3::Z, -Vec3::Y),
    ];

    let mut vertices = Vec::with_capacity(faces.len() * 16);
    let mut indices = Vec::with_capacity(faces.len() * 18);

    for (u_axis, v_axis, w_axis) in faces {
        let base = vertices.len() as u16;
        for &v in &stops {
            for &u in &stops {
                let raw = u_axis * u + v_axis * v + w_axis * 0.5;
                let core = raw.clamp(Vec3::splat(-h), Vec3::splat(h));
                let delta = raw - core;
                let normal = delta.normalize_or_zero();
                let position = core + normal * CHAMFER;
                vertices.push(DioramaVertex {
                    position: position.to_array(),
                    normal: normal.to_array(),
                    uv: [u + 0.5, 0.5 - v],
                });
            }
        }
        for row in 0..3_u16 {
            for col in 0..3_u16 {
                let a = base + row * 4 + col;
                let b = a + 1;
                let c = a + 4;
                let d = c + 1;
                indices.extend_from_slice(&[a, b, c, b, d, c]);
            }
        }
    }

    MeshData { vertices, indices }
}

/// Smooth unit sphere (diameter 1.0, radius 0.5) centered at origin.
pub fn sphere_mesh(stacks: u16, slices: u16) -> MeshData {
    let mut vertices = Vec::with_capacity(((stacks + 1) * (slices + 1)) as usize);
    let mut indices = Vec::with_capacity((stacks * slices * 6) as usize);

    for stack in 0..=stacks {
        let v = stack as f32 / stacks as f32;
        let phi = std::f32::consts::PI * v;
        let (sin_phi, cos_phi) = phi.sin_cos();
        for slice in 0..=slices {
            let u = slice as f32 / slices as f32;
            let theta = std::f32::consts::TAU * u;
            let (sin_theta, cos_theta) = theta.sin_cos();
            let normal = Vec3::new(sin_phi * cos_theta, cos_phi, sin_phi * sin_theta).normalize();
            vertices.push(DioramaVertex {
                position: (normal * 0.5).to_array(),
                normal: normal.to_array(),
                uv: [u, v],
            });
        }
    }

    let stride = slices + 1;
    for stack in 0..stacks {
        for slice in 0..slices {
            let a = stack * stride + slice;
            let b = a + stride;
            indices.extend_from_slice(&[a, a + 1, b, a + 1, b + 1, b]);
        }
    }

    MeshData { vertices, indices }
}

/// Faceted gem/crystal octahedron within `[-0.5, 0.5]^3`.
pub fn crystal_mesh() -> MeshData {
    let top = Vec3::new(0.0, 0.5, 0.0);
    let bottom = Vec3::new(0.0, -0.5, 0.0);
    let waist = [
        Vec3::new(0.36, 0.04, 0.0),
        Vec3::new(0.0, 0.04, 0.36),
        Vec3::new(-0.36, 0.04, 0.0),
        Vec3::new(0.0, 0.04, -0.36),
    ];

    let mut vertices = Vec::with_capacity(24);
    let mut indices = Vec::with_capacity(24);

    let mut push_tri = |a: Vec3, b: Vec3, c: Vec3| {
        let normal = (b - a).cross(c - a).normalize_or_zero().to_array();
        let base = vertices.len() as u16;
        vertices.push(DioramaVertex {
            position: a.to_array(),
            normal,
            uv: [0.5, 0.0],
        });
        vertices.push(DioramaVertex {
            position: b.to_array(),
            normal,
            uv: [0.0, 1.0],
        });
        vertices.push(DioramaVertex {
            position: c.to_array(),
            normal,
            uv: [1.0, 1.0],
        });
        indices.extend_from_slice(&[base, base + 1, base + 2]);
    };

    for i in 0..4 {
        let next = (i + 1) % 4;
        push_tri(top, waist[next], waist[i]);
        push_tri(bottom, waist[i], waist[next]);
    }

    MeshData { vertices, indices }
}

/// Unit Y-aligned cylinder (`radius = 0.5`, `y in [-0.5, 0.5]`) with capped ends.
pub fn cylinder_mesh(slices: u16) -> MeshData {
    let mut vertices = Vec::with_capacity((slices as usize + 1) * 4 + 2);
    let mut indices = Vec::with_capacity(slices as usize * 12);

    // Side ring vertices
    let side_base = 0_u16;
    for row in 0..=1 {
        let y = if row == 0 { 0.5 } else { -0.5 };
        for slice in 0..=slices {
            let u = slice as f32 / slices as f32;
            let theta = std::f32::consts::TAU * u;
            let (sin_t, cos_t) = theta.sin_cos();
            let normal = Vec3::new(cos_t, 0.0, sin_t);
            vertices.push(DioramaVertex {
                position: [cos_t * 0.5, y, sin_t * 0.5],
                normal: normal.to_array(),
                uv: [u, row as f32],
            });
        }
    }
    let stride = slices + 1;
    for slice in 0..slices {
        let a = side_base + slice;
        let b = a + stride;
        indices.extend_from_slice(&[a, a + 1, b, a + 1, b + 1, b]);
    }

    // Top cap (+Y)
    let top_center = vertices.len() as u16;
    vertices.push(DioramaVertex {
        position: [0.0, 0.5, 0.0],
        normal: [0.0, 1.0, 0.0],
        uv: [0.5, 0.5],
    });
    let top_ring = vertices.len() as u16;
    for slice in 0..=slices {
        let theta = std::f32::consts::TAU * (slice as f32 / slices as f32);
        let (sin_t, cos_t) = theta.sin_cos();
        vertices.push(DioramaVertex {
            position: [cos_t * 0.5, 0.5, sin_t * 0.5],
            normal: [0.0, 1.0, 0.0],
            uv: [cos_t * 0.5 + 0.5, sin_t * 0.5 + 0.5],
        });
    }
    for slice in 0..slices {
        indices.extend_from_slice(&[top_center, top_ring + slice + 1, top_ring + slice]);
    }

    // Bottom cap (-Y)
    let bottom_center = vertices.len() as u16;
    vertices.push(DioramaVertex {
        position: [0.0, -0.5, 0.0],
        normal: [0.0, -1.0, 0.0],
        uv: [0.5, 0.5],
    });
    let bottom_ring = vertices.len() as u16;
    for slice in 0..=slices {
        let theta = std::f32::consts::TAU * (slice as f32 / slices as f32);
        let (sin_t, cos_t) = theta.sin_cos();
        vertices.push(DioramaVertex {
            position: [cos_t * 0.5, -0.5, sin_t * 0.5],
            normal: [0.0, -1.0, 0.0],
            uv: [cos_t * 0.5 + 0.5, sin_t * 0.5 + 0.5],
        });
    }
    for slice in 0..slices {
        indices.extend_from_slice(&[bottom_center, bottom_ring + slice, bottom_ring + slice + 1]);
    }

    MeshData { vertices, indices }
}

/// Unit-bounded Y-aligned liquid bridge (`[-0.5, 0.5]^3`) with flared suction ends and pinched waist.
pub fn hourglass_strand_mesh(slices: u16, stacks: u16) -> MeshData {
    let slices = slices.max(6);
    let stacks = stacks.max(4);
    let mut vertices = Vec::with_capacity((slices as usize + 1) * (stacks as usize + 3) + 2);
    let mut indices = Vec::with_capacity(slices as usize * (stacks as usize + 1) * 6);

    for stack in 0..=stacks {
        let v = stack as f32 / stacks as f32;
        let y = 0.5 - v;
        let t = (2.0 * y).clamp(-1.0, 1.0);
        let r = 0.13 + 0.37 * t * t * t * t;
        let dr_dy = 2.96 * t * t * t;
        for slice in 0..=slices {
            let u = slice as f32 / slices as f32;
            let theta = std::f32::consts::TAU * u;
            let (sin_t, cos_t) = theta.sin_cos();
            let normal = Vec3::new(cos_t, -dr_dy, sin_t).normalize_or_zero();
            vertices.push(DioramaVertex {
                position: [cos_t * r, y, sin_t * r],
                normal: normal.to_array(),
                uv: [u, v],
            });
        }
    }

    let stride = slices + 1;
    for stack in 0..stacks {
        let row0 = stack * stride;
        let row1 = row0 + stride;
        for slice in 0..slices {
            let a = row0 + slice;
            let b = row1 + slice;
            indices.extend_from_slice(&[a, a + 1, b, a + 1, b + 1, b]);
        }
    }

    // Top cap (+Y)
    let top_center = vertices.len() as u16;
    vertices.push(DioramaVertex {
        position: [0.0, 0.5, 0.0],
        normal: [0.0, 1.0, 0.0],
        uv: [0.5, 0.5],
    });
    let top_ring = vertices.len() as u16;
    for slice in 0..=slices {
        let theta = std::f32::consts::TAU * (slice as f32 / slices as f32);
        let (sin_t, cos_t) = theta.sin_cos();
        vertices.push(DioramaVertex {
            position: [cos_t * 0.5, 0.5, sin_t * 0.5],
            normal: [0.0, 1.0, 0.0],
            uv: [cos_t * 0.5 + 0.5, sin_t * 0.5 + 0.5],
        });
    }
    for slice in 0..slices {
        indices.extend_from_slice(&[top_center, top_ring + slice + 1, top_ring + slice]);
    }

    // Bottom cap (-Y)
    let bottom_center = vertices.len() as u16;
    vertices.push(DioramaVertex {
        position: [0.0, -0.5, 0.0],
        normal: [0.0, -1.0, 0.0],
        uv: [0.5, 0.5],
    });
    let bottom_ring = vertices.len() as u16;
    for slice in 0..=slices {
        let theta = std::f32::consts::TAU * (slice as f32 / slices as f32);
        let (sin_t, cos_t) = theta.sin_cos();
        vertices.push(DioramaVertex {
            position: [cos_t * 0.5, -0.5, sin_t * 0.5],
            normal: [0.0, -1.0, 0.0],
            uv: [cos_t * 0.5 + 0.5, sin_t * 0.5 + 0.5],
        });
    }
    for slice in 0..slices {
        indices.extend_from_slice(&[bottom_center, bottom_ring + slice, bottom_ring + slice + 1]);
    }

    MeshData { vertices, indices }
}

/// Unit-bounded teardrop (`[-0.5, 0.5]^3`) with bulbous +Y head and pinched -Y tail.
pub fn teardrop_mesh(stacks: u16, slices: u16) -> MeshData {
    let stacks = stacks.max(6);
    let slices = slices.max(6);
    let stride = (slices + 1) as usize;
    let ring_count = (stacks + 1) as usize;
    let mut positions = Vec::with_capacity(ring_count * stride);
    let mut uvs = Vec::with_capacity(ring_count * stride);

    for stack in 0..=stacks {
        let v = stack as f32 / stacks as f32;
        let phi = std::f32::consts::PI * v;
        let (sin_p, cos_p) = phi.sin_cos();
        let y = 0.5 * cos_p;
        let u_head = ((1.0 + cos_p) * 0.5).clamp(0.0, 1.0);
        let r = 0.5 * sin_p * (0.18 + 0.82 * u_head.powf(0.65));
        for slice in 0..=slices {
            let u = slice as f32 / slices as f32;
            let theta = std::f32::consts::TAU * u;
            let (sin_t, cos_t) = theta.sin_cos();
            positions.push(Vec3::new(cos_t * r, y, sin_t * r));
            uvs.push([u, v]);
        }
    }

    let mut indices = Vec::with_capacity(stacks as usize * slices as usize * 6);
    for stack in 0..stacks {
        let row0 = stack * (slices + 1);
        let row1 = row0 + (slices + 1);
        for slice in 0..slices {
            let a = row0 + slice;
            let b = row1 + slice;
            indices.extend_from_slice(&[a, a + 1, b, a + 1, b + 1, b]);
        }
    }

    let mut normals = vec![Vec3::ZERO; positions.len()];
    for tri in indices.as_chunks::<3>().0 {
        let (ia, ib, ic) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        let fn_vec = (positions[ib] - positions[ia]).cross(positions[ic] - positions[ia]);
        normals[ia] += fn_vec;
        normals[ib] += fn_vec;
        normals[ic] += fn_vec;
    }
    // Weld seam normals across u=0 and u=1 and enforce exact pole normals
    for stack in 0..=stacks as usize {
        let first = stack * stride;
        let last = first + slices as usize;
        let combined = normals[first] + normals[last];
        normals[first] = combined;
        normals[last] = combined;
    }
    for s in 0..stride {
        normals[s] = Vec3::Y;
        normals[stacks as usize * stride + s] = Vec3::NEG_Y;
    }

    let vertices = positions
        .into_iter()
        .zip(normals)
        .zip(uvs)
        .map(|((p, n), uv)| DioramaVertex {
            position: p.to_array(),
            normal: n.normalize_or(Vec3::Y).to_array(),
            uv,
        })
        .collect();

    MeshData { vertices, indices }
}

fn box_prop(
    center: Vec3,
    half_extents: [f32; 3],
    rotation: Quat,
    color: [f32; 4],
    material: SurfaceMaterial,
    shape: DioramaShape,
    fog_boost: f32,
) -> DioramaProp {
    let scale = Vec3::from_array(half_extents) * 2.0;
    DioramaProp {
        transform: Mat4::from_scale_rotation_translation(scale, rotation, center),
        half_extents,
        color,
        material,
        shape,
        emissive: 0.0,
        fog_boost,
        casts_shadow: false,
    }
}

fn add_arch(
    props: &mut Vec<DioramaProp>,
    center: Vec3,
    radius: f32,
    depth_z: f32,
    stone_color: [f32; 4],
    fog_boost: f32,
) {
    let segments = 9;
    let arc_step = std::f32::consts::PI / segments as f32;
    let half_chord = radius * (arc_step * 0.5).sin() * 1.15;
    for i in 0..segments {
        let angle = (i as f32 + 0.5) * arc_step;
        let offset = Vec3::new(-angle.cos() * radius, angle.sin() * radius, 0.0);
        let rot = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2 - angle);
        props.push(box_prop(
            center + offset,
            [half_chord, 0.28, depth_z],
            rot,
            stone_color,
            SurfaceMaterial::RuinStone,
            DioramaShape::BeveledBox,
            fog_boost,
        ));
    }
}

/// Deterministic 2.5D multi-layer sunlit ruins backdrop with parallax scrolling.
pub fn build_ruin_backdrop(bounds_x: [f32; 2], camera_focus_x: f32) -> Vec<DioramaProp> {
    let min_x = bounds_x[0].min(-16.0) - 14.0;
    let max_x = bounds_x[1].max(16.0) + 14.0;
    let mut props = Vec::new();

    let mid_stone = [0.68, 0.61, 0.49, 1.0];
    let warm_stone = [0.76, 0.68, 0.54, 1.0];
    let brass_color = [0.74, 0.52, 0.25, 1.0];
    let deep_stone = [0.64, 0.58, 0.47, 1.0];
    let far_stone = [0.58, 0.54, 0.46, 1.0];
    let fern_color = [0.34, 0.52, 0.20, 1.0];

    // Layer 1 (mid ruins behind playspace, gentle parallax 0.22)
    let mid_step = 8.5_f32;
    let mid_parallax = camera_focus_x * 0.22;
    let first_mid = (min_x / mid_step).floor() as i32;
    let last_mid = (max_x / mid_step).ceil() as i32;
    for bay in first_mid..=last_mid {
        let x = bay as f32 * mid_step + mid_parallax;
        let variant = bay.rem_euclid(3);
        let z = -3.6;

        // Low ruined stone wall plinth with mossy ledge (resting cleanly on y >= 0)
        props.push(box_prop(
            Vec3::new(x, 0.55, z - 0.3),
            [2.4, 0.55, 0.45],
            Quat::IDENTITY,
            mid_stone,
            SurfaceMaterial::RuinStone,
            DioramaShape::BeveledBox,
            0.18,
        ));

        // Left & right weathered stone pillars standing on y = 0
        let pillar_half_h = if variant == 1 { 2.05 } else { 1.75 };
        for side in [-1.85_f32, 1.85] {
            props.push(box_prop(
                Vec3::new(x + side, pillar_half_h, z),
                [0.42, pillar_half_h, 0.42],
                Quat::IDENTITY,
                warm_stone,
                SurfaceMaterial::RuinStone,
                DioramaShape::BeveledBox,
                0.18,
            ));
            // Pillar base plinth
            props.push(box_prop(
                Vec3::new(x + side, 0.22, z + 0.05),
                [0.54, 0.22, 0.50],
                Quat::IDENTITY,
                mid_stone,
                SurfaceMaterial::RuinStone,
                DioramaShape::BeveledBox,
                0.18,
            ));
        }

        // Complete or broken Romanesque arch resting on the pillar capitals
        let capital_y = pillar_half_h * 2.0;
        if variant != 2 {
            add_arch(
                &mut props,
                Vec3::new(x, capital_y, z),
                1.85,
                0.38,
                warm_stone,
                0.20,
            );
        } else {
            // Asymmetric broken ruin lintel
            props.push(box_prop(
                Vec3::new(x - 0.9, capital_y + 0.25, z),
                [1.35, 0.30, 0.40],
                Quat::from_rotation_z(-0.08),
                mid_stone,
                SurfaceMaterial::RuinStone,
                DioramaShape::BeveledBox,
                0.20,
            ));
        }

        // Brass steam pipework curving behind alternate bays
        if bay.rem_euclid(2) == 0 {
            let px = x + 3.1;
            props.push(box_prop(
                Vec3::new(px, 1.6, z + 0.35),
                [0.16, 2.2, 0.16],
                Quat::IDENTITY,
                brass_color,
                SurfaceMaterial::RuinBrass,
                DioramaShape::Cylinder,
                0.16,
            ));
            // Pipe elbow sphere
            props.push(box_prop(
                Vec3::new(px, 3.7, z + 0.35),
                [0.21, 0.21, 0.21],
                Quat::IDENTITY,
                brass_color,
                SurfaceMaterial::RuinBrass,
                DioramaShape::Sphere,
                0.16,
            ));
            // Horizontal brass segment
            props.push(box_prop(
                Vec3::new(px - 0.95, 3.7, z + 0.35),
                [0.15, 0.95, 0.15],
                Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
                brass_color,
                SurfaceMaterial::RuinBrass,
                DioramaShape::Cylinder,
                0.16,
            ));
            // Brass pipe collar
            props.push(box_prop(
                Vec3::new(px, 1.6, z + 0.35),
                [0.24, 0.11, 0.24],
                Quat::IDENTITY,
                brass_color,
                SurfaceMaterial::RuinBrass,
                DioramaShape::BeveledBox,
                0.16,
            ));
        }

        // Stylized multi-frond fern tufts at ground level + hanging moss on upper arch
        for (dx, scale) in [(-2.35_f32, 0.28_f32), (2.30, 0.24)] {
            for &(tilt, height) in &[(-0.65_f32, 0.85_f32), (-0.22, 1.1), (0.25, 1.05), (0.68, 0.8)] {
                let len = scale * height;
                props.push(box_prop(
                    Vec3::new(x + dx + tilt.sin() * len * 0.45, len * 0.55, z + 0.48),
                    [scale * 0.20, len * 0.65, scale * 0.18],
                    Quat::from_rotation_z(-tilt),
                    fern_color,
                    SurfaceMaterial::Foliage,
                    DioramaShape::BeveledBox,
                    0.14,
                ));
            }
        }
        // Ruined masonry block ledge along Layer 1 corners (stays at y >= 0, z < -2.5)
        if bay.rem_euclid(2) == 1 {
            props.push(box_prop(
                Vec3::new(x + 2.7, 0.48, z + 0.25),
                [0.85, 0.48, 0.45],
                Quat::IDENTITY,
                mid_stone,
                SurfaceMaterial::RuinStone,
                DioramaShape::BeveledBox,
                0.18,
            ));
        }
    }

    // Layer 2 (deep sunlit temple ruins, parallax 0.48)
    let deep_step = 11.0_f32;
    let deep_parallax = camera_focus_x * 0.48;
    let first_deep = (min_x / deep_step).floor() as i32;
    let last_deep = (max_x / deep_step).ceil() as i32;
    for bay in first_deep..=last_deep {
        let x = bay as f32 * deep_step + 4.2 + deep_parallax;
        let z = -7.2;
        props.push(box_prop(
            Vec3::new(x - 2.3, 2.0, z),
            [0.52, 2.0, 0.52],
            Quat::IDENTITY,
            deep_stone,
            SurfaceMaterial::RuinStone,
            DioramaShape::BeveledBox,
            0.46,
        ));
        props.push(box_prop(
            Vec3::new(x + 2.3, 2.0, z),
            [0.52, 2.0, 0.52],
            Quat::IDENTITY,
            deep_stone,
            SurfaceMaterial::RuinStone,
            DioramaShape::BeveledBox,
            0.46,
        ));
        add_arch(
            &mut props,
            Vec3::new(x, 4.0, z),
            2.3,
            0.45,
            deep_stone,
            0.46,
        );
        props.push(box_prop(
            Vec3::new(x, 0.75, z - 0.35),
            [4.5, 0.75, 0.55],
            Quat::IDENTITY,
            deep_stone,
            SurfaceMaterial::RuinStone,
            DioramaShape::BeveledBox,
            0.48,
        ));
    }

    // Layer 3 (far aqueduct/colonnade fading into sunlit mist, parallax 0.74)
    let far_step = 14.0_f32;
    let far_parallax = camera_focus_x * 0.74;
    let first_far = (min_x / far_step).floor() as i32;
    let last_far = (max_x / far_step).ceil() as i32;
    for bay in first_far..=last_far {
        let x = bay as f32 * far_step + 1.5 + far_parallax;
        let z = -11.6;
        props.push(box_prop(
            Vec3::new(x, 2.6, z),
            [0.65, 2.6, 0.65],
            Quat::IDENTITY,
            far_stone,
            SurfaceMaterial::RuinStone,
            DioramaShape::BeveledBox,
            0.70,
        ));
        props.push(box_prop(
            Vec3::new(x + 7.0, 5.2, z),
            [7.0, 0.55, 0.60],
            Quat::IDENTITY,
            far_stone,
            SurfaceMaterial::RuinStone,
            DioramaShape::BeveledBox,
            0.72,
        ));
    }

    props
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_valid_mesh(mesh: &MeshData) {
        assert!(!mesh.vertices.is_empty());
        assert!(!mesh.indices.is_empty());
        assert_eq!(mesh.indices.len() % 3, 0);
        for v in &mesh.vertices {
            assert!(v.position.iter().all(|x| x.is_finite()));
            assert!(v.normal.iter().all(|x| x.is_finite()));
            assert!(v.uv.iter().all(|x| x.is_finite()));
            let len = Vec3::from_array(v.normal).length();
            assert!((len - 1.0).abs() < 1e-4, "non-unit normal: {len}");
            assert!(
                v.position.iter().all(|x| x.abs() <= 0.5001),
                "out of unit bounds: {:?}",
                v.position
            );
        }
        let max_idx = mesh.vertices.len() as u16;
        assert!(mesh.indices.iter().all(|&i| i < max_idx));
    }

    #[test]
    fn procedural_diorama_meshes_are_valid_and_unit_bounded() {
        assert_valid_mesh(&beveled_box_mesh());
        assert_valid_mesh(&sphere_mesh(16, 24));
        assert_valid_mesh(&crystal_mesh());
        assert_valid_mesh(&cylinder_mesh(16));
        assert_valid_mesh(&hourglass_strand_mesh(16, 12));
        assert_valid_mesh(&teardrop_mesh(14, 16));
    }

    #[test]
    fn ruin_backdrop_is_deterministic_and_stays_behind_foreground() {
        let a = build_ruin_backdrop([-2.0, 35.0], 6.0);
        let b = build_ruin_backdrop([-2.0, 35.0], 6.0);
        assert_eq!(a.len(), b.len());
        assert!(!a.is_empty());
        for prop in a {
            let z = prop.transform.w_axis.z;
            assert!(z < -2.5, "ruin backdrop too close to z=0: z={z}");
        }
    }
}
