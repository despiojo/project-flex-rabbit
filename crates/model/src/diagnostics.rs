//! Opt-in, deterministic mesh quality diagnostics.
//!
//! Nothing here mutates a [`Mesh`] or changes how models are loaded. All sums are
//! accumulated in `f64` in triangle order, and edge maps are ordered, so the same
//! mesh always yields the same report.

use crate::{Mesh, Model};
use std::collections::BTreeMap;

/// Default per-mesh triangle budget used by [`DiagnosticsConfig::default`].
pub const DEFAULT_MESH_TRIANGLE_BUDGET: usize = 32_768;
/// Default whole-model triangle budget used by [`DiagnosticsConfig::default`].
pub const DEFAULT_MODEL_TRIANGLE_BUDGET: usize = 131_072;

/// Thresholds for [`Mesh::diagnose`] and [`Model::diagnose`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DiagnosticsConfig {
    /// Triangles with area at or below this (m²) are degenerate.
    pub area_epsilon: f64,
    /// Closed meshes with |signed volume| at or below this (m³) have no defined orientation.
    pub volume_epsilon: f64,
    /// Allowed deviation of a render normal's length from 1.
    pub normal_tolerance: f64,
    /// Warn when a mesh has more triangles than this. `None` disables the check.
    pub mesh_triangle_budget: Option<usize>,
    /// Warn when a model has more triangles in total than this. `None` disables the check.
    pub model_triangle_budget: Option<usize>,
}

impl Default for DiagnosticsConfig {
    fn default() -> Self {
        Self {
            area_epsilon: 1e-12,
            volume_epsilon: 1e-12,
            normal_tolerance: 1e-3,
            mesh_triangle_budget: Some(DEFAULT_MESH_TRIANGLE_BUDGET),
            model_triangle_budget: Some(DEFAULT_MODEL_TRIANGLE_BUDGET),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DegenerateReason {
    IndexOutOfRange,
    RepeatedIndex,
    NonFinitePosition,
    /// Area at or below [`DiagnosticsConfig::area_epsilon`].
    ZeroArea,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DegenerateTriangle {
    /// Index into [`Mesh::triangles`].
    pub triangle: usize,
    /// First failing check, in declaration order of [`DegenerateReason`].
    pub reason: DegenerateReason,
}

/// Orientation of the non-degenerate triangles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Winding {
    /// No non-degenerate triangles.
    Empty,
    /// Some edge is traversed twice in the same direction.
    Inconsistent,
    /// Consistent but with boundary or non-manifold edges: outward is undefined.
    Open,
    /// Closed and consistent, but the enclosed volume is within the epsilon.
    ZeroVolume,
    /// Closed, consistent, counter-clockwise seen from outside (positive volume).
    Outward,
    /// Closed, consistent, clockwise seen from outside (negative volume).
    Inward,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CenterOfMassKind {
    /// Centroid of the enclosed solid, assuming uniform density.
    Solid,
    /// Area-weighted centroid of the surface (open or zero-volume meshes).
    Surface,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MeshWarning {
    Empty,
    DegenerateTriangles {
        count: usize,
    },
    InconsistentWinding {
        edges: usize,
    },
    OpenSurface {
        boundary_edges: usize,
        non_manifold_edges: usize,
    },
    ZeroVolume,
    InwardWinding,
    NormalIndexErrors {
        count: usize,
    },
    NonUnitNormals {
        count: usize,
    },
    NormalsAgainstFaces {
        count: usize,
    },
    TriangleBudgetExceeded {
        triangles: usize,
        budget: usize,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct MeshDiagnostics {
    pub name: String,
    pub vertices: usize,
    pub triangles: usize,
    pub degenerate: Vec<DegenerateTriangle>,
    /// Axis-aligned bounds of all positions, as [`Mesh::bounds`].
    pub bounds: Option<([f32; 3], [f32; 3])>,
    /// Total area of non-degenerate triangles (m²).
    pub surface_area: f64,
    /// Undirected edges used by exactly one non-degenerate triangle.
    pub boundary_edges: usize,
    /// Undirected edges used by more than two non-degenerate triangles.
    pub non_manifold_edges: usize,
    /// Directed edges used more than once.
    pub inconsistent_edges: usize,
    /// Signed volume of the non-degenerate triangles (m³); meaningful when closed.
    pub signed_volume: f64,
    pub winding: Winding,
    pub center_of_mass: Option<([f64; 3], CenterOfMassKind)>,
    /// Render normals checked across all primitives.
    pub normals_checked: usize,
    /// Primitive indices with no matching normal.
    pub normal_index_errors: usize,
    /// Normals that are non-finite or whose length deviates beyond the tolerance.
    pub non_unit_normals: usize,
    /// Triangle corners whose render normal points against the face (dot ≤ 0).
    pub normals_against_faces: usize,
    pub warnings: Vec<MeshWarning>,
}

impl MeshDiagnostics {
    /// True when the mesh is closed, outward-wound and free of degenerate triangles and normal problems.
    pub fn is_clean(&self) -> bool {
        self.warnings.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ModelWarning {
    TriangleBudgetExceeded { triangles: usize, budget: usize },
}

#[derive(Clone, Debug, PartialEq)]
pub struct ModelDiagnostics {
    /// One entry per [`Model::meshes`], in the same order.
    pub meshes: Vec<MeshDiagnostics>,
    pub total_triangles: usize,
    pub warnings: Vec<ModelWarning>,
}

impl Model {
    /// Runs [`Mesh::diagnose`] on every mesh and checks the whole-model triangle budget.
    pub fn diagnose(&self, config: &DiagnosticsConfig) -> ModelDiagnostics {
        let meshes: Vec<_> = self.meshes.iter().map(|m| m.diagnose(config)).collect();
        let total_triangles = meshes.iter().map(|m| m.triangles).sum();
        let mut warnings = Vec::new();
        if let Some(budget) = config.model_triangle_budget
            && total_triangles > budget
        {
            warnings.push(ModelWarning::TriangleBudgetExceeded {
                triangles: total_triangles,
                budget,
            });
        }
        ModelDiagnostics {
            meshes,
            total_triangles,
            warnings,
        }
    }
}

#[derive(Default)]
struct EdgeUse {
    forward: u32,
    backward: u32,
}

impl Mesh {
    /// Geometry quality report. Degenerate triangles are excluded from topology, volume and normal checks.
    pub fn diagnose(&self, config: &DiagnosticsConfig) -> MeshDiagnostics {
        let bounds = self.bounds();
        let origin = bounds.map_or([0.0; 3], |(min, max)| {
            std::array::from_fn(|axis| (f64::from(min[axis]) + f64::from(max[axis])) * 0.5)
        });
        let point = |index: u32| -> [f64; 3] {
            let p = self.positions[index as usize];
            std::array::from_fn(|axis| f64::from(p[axis]) - origin[axis])
        };

        let mut degenerate = Vec::new();
        let mut edges: BTreeMap<(u32, u32), EdgeUse> = BTreeMap::new();
        let mut valid = 0usize;
        let mut surface_area = 0.0;
        let mut surface_moment = [0.0; 3];
        let mut volume6 = 0.0;
        let mut volume_moment = [0.0; 3];

        for (triangle, &[a, b, c]) in self.triangles.iter().enumerate() {
            let Some(face) = self.face(a, b, c, config) else {
                degenerate.push(DegenerateTriangle {
                    triangle,
                    reason: self.degenerate_reason(a, b, c, config),
                });
                continue;
            };
            valid += 1;
            let [p0, p1, p2] = [point(a), point(b), point(c)];
            let area = 0.5 * length(face);
            surface_area += area;
            let tetra = dot(p0, cross(p1, p2));
            volume6 += tetra;
            for axis in 0..3 {
                let sum = p0[axis] + p1[axis] + p2[axis];
                surface_moment[axis] += area * sum / 3.0;
                volume_moment[axis] += tetra * sum / 4.0;
            }
            for (from, to) in [(a, b), (b, c), (c, a)] {
                let edge = edges.entry((from.min(to), from.max(to))).or_default();
                if from < to {
                    edge.forward += 1;
                } else {
                    edge.backward += 1;
                }
            }
        }

        let mut boundary_edges = 0;
        let mut non_manifold_edges = 0;
        let mut inconsistent_edges = 0;
        for edge in edges.values() {
            match edge.forward + edge.backward {
                1 => boundary_edges += 1,
                2 => {}
                _ => non_manifold_edges += 1,
            }
            inconsistent_edges += usize::from(edge.forward > 1) + usize::from(edge.backward > 1);
        }

        let signed_volume = volume6 / 6.0;
        let winding = if valid == 0 {
            Winding::Empty
        } else if inconsistent_edges > 0 {
            Winding::Inconsistent
        } else if boundary_edges > 0 || non_manifold_edges > 0 {
            Winding::Open
        } else if signed_volume.abs() <= config.volume_epsilon {
            Winding::ZeroVolume
        } else if signed_volume > 0.0 {
            Winding::Outward
        } else {
            Winding::Inward
        };

        let translate = |moment: [f64; 3], weight: f64| -> [f64; 3] {
            std::array::from_fn(|axis| moment[axis] / weight + origin[axis])
        };
        let center_of_mass = if matches!(winding, Winding::Outward | Winding::Inward) {
            Some((translate(volume_moment, volume6), CenterOfMassKind::Solid))
        } else if surface_area > 0.0 {
            Some((
                translate(surface_moment, surface_area),
                CenterOfMassKind::Surface,
            ))
        } else {
            None
        };

        let normals = self.check_normals(config);

        let mut warnings = Vec::new();
        if valid == 0 {
            warnings.push(MeshWarning::Empty);
        }
        if !degenerate.is_empty() {
            warnings.push(MeshWarning::DegenerateTriangles {
                count: degenerate.len(),
            });
        }
        match winding {
            Winding::Inconsistent => warnings.push(MeshWarning::InconsistentWinding {
                edges: inconsistent_edges,
            }),
            Winding::Open => warnings.push(MeshWarning::OpenSurface {
                boundary_edges,
                non_manifold_edges,
            }),
            Winding::ZeroVolume => warnings.push(MeshWarning::ZeroVolume),
            Winding::Inward => warnings.push(MeshWarning::InwardWinding),
            Winding::Empty | Winding::Outward => {}
        }
        if normals.index_errors > 0 {
            warnings.push(MeshWarning::NormalIndexErrors {
                count: normals.index_errors,
            });
        }
        if normals.non_unit > 0 {
            warnings.push(MeshWarning::NonUnitNormals {
                count: normals.non_unit,
            });
        }
        if normals.against_faces > 0 {
            warnings.push(MeshWarning::NormalsAgainstFaces {
                count: normals.against_faces,
            });
        }
        if let Some(budget) = config.mesh_triangle_budget
            && self.triangles.len() > budget
        {
            warnings.push(MeshWarning::TriangleBudgetExceeded {
                triangles: self.triangles.len(),
                budget,
            });
        }

        MeshDiagnostics {
            name: self.name.clone(),
            vertices: self.positions.len(),
            triangles: self.triangles.len(),
            degenerate,
            bounds,
            surface_area,
            boundary_edges,
            non_manifold_edges,
            inconsistent_edges,
            signed_volume,
            winding,
            center_of_mass,
            normals_checked: normals.checked,
            normal_index_errors: normals.index_errors,
            non_unit_normals: normals.non_unit,
            normals_against_faces: normals.against_faces,
            warnings,
        }
    }

    /// Unnormalized face normal (|n| = 2·area) of a non-degenerate triangle.
    fn face(&self, a: u32, b: u32, c: u32, config: &DiagnosticsConfig) -> Option<[f64; 3]> {
        let [p0, p1, p2] = [a, b, c].map(|i| self.positions.get(i as usize).copied());
        let [p0, p1, p2] = [p0?, p1?, p2?].map(|p| p.map(f64::from));
        if a == b || b == c || a == c || [p0, p1, p2].iter().flatten().any(|v| !v.is_finite()) {
            return None;
        }
        let normal = cross(sub(p1, p0), sub(p2, p0));
        (0.5 * length(normal) > config.area_epsilon).then_some(normal)
    }

    fn degenerate_reason(
        &self,
        a: u32,
        b: u32,
        c: u32,
        config: &DiagnosticsConfig,
    ) -> DegenerateReason {
        let indices = [a, b, c];
        if indices.iter().any(|&i| i as usize >= self.positions.len()) {
            DegenerateReason::IndexOutOfRange
        } else if a == b || b == c || a == c {
            DegenerateReason::RepeatedIndex
        } else if indices
            .iter()
            .flat_map(|&i| self.positions[i as usize])
            .any(|v| !v.is_finite())
        {
            DegenerateReason::NonFinitePosition
        } else {
            debug_assert!(self.face(a, b, c, config).is_none());
            DegenerateReason::ZeroArea
        }
    }

    // Primitive `k` owns normals for positions starting at the sum of the earlier primitives' normal counts,
    // which is how the importer and `Model::merged` lay them out.
    fn check_normals(&self, config: &DiagnosticsConfig) -> NormalStats {
        let mut stats = NormalStats::default();
        let mut base = 0usize;
        for primitive in &self.render_primitives {
            for normal in &primitive.normals {
                stats.checked += 1;
                let n = normal.map(f64::from);
                if n.iter().any(|v| !v.is_finite())
                    || (length(n) - 1.0).abs() > config.normal_tolerance
                {
                    stats.non_unit += 1;
                }
            }
            for &[a, b, c] in primitive.indices.as_chunks::<3>().0 {
                let Some(face) = self.face(a, b, c, config) else {
                    continue;
                };
                for index in [a, b, c] {
                    match (index as usize)
                        .checked_sub(base)
                        .and_then(|local| primitive.normals.get(local))
                    {
                        Some(normal) if dot(normal.map(f64::from), face) <= 0.0 => {
                            stats.against_faces += 1;
                        }
                        Some(_) => {}
                        None => stats.index_errors += 1,
                    }
                }
            }
            base += primitive.normals.len();
        }
        stats
    }
}

#[derive(Default)]
struct NormalStats {
    checked: usize,
    index_errors: usize,
    non_unit: usize,
    against_faces: usize,
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn length(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RenderPrimitive;
    use std::sync::Arc;

    // Unit cube [0,1]³, counter-clockwise seen from outside.
    const CUBE_POSITIONS: [[f32; 3]; 8] = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [1.0, 0.0, 1.0],
        [1.0, 1.0, 1.0],
        [0.0, 1.0, 1.0],
    ];
    const CUBE_TRIANGLES: [[u32; 3]; 12] = [
        [0, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [3, 6, 2],
        [3, 7, 6],
        [0, 4, 7],
        [0, 7, 3],
        [1, 2, 6],
        [1, 6, 5],
    ];

    fn mesh(positions: &[[f32; 3]], triangles: &[[u32; 3]]) -> Mesh {
        Mesh {
            name: "test".to_owned(),
            positions: positions.to_vec(),
            triangles: triangles.to_vec(),
            render_primitives: Vec::new(),
        }
    }

    fn cube() -> Mesh {
        mesh(&CUBE_POSITIONS, &CUBE_TRIANGLES)
    }

    fn with_normals(mut mesh: Mesh, normals: Vec<[f32; 3]>) -> Mesh {
        mesh.render_primitives.push(RenderPrimitive {
            indices: mesh.triangles.iter().flatten().copied().collect(),
            normals,
            tex_coords_0: None,
            tangents: None,
            material: None,
            textures: Arc::from(Vec::new()),
        });
        mesh
    }

    fn cube_corner_normals() -> Vec<[f32; 3]> {
        let s = 1.0 / 3f32.sqrt();
        CUBE_POSITIONS
            .iter()
            .map(|p| p.map(|v| (v * 2.0 - 1.0) * s))
            .collect()
    }

    fn assert_close(actual: [f64; 3], expected: [f64; 3]) {
        for axis in 0..3 {
            assert!(
                (actual[axis] - expected[axis]).abs() < 1e-9,
                "{actual:?} != {expected:?}"
            );
        }
    }

    #[test]
    fn valid_cube_is_clean() {
        let report =
            with_normals(cube(), cube_corner_normals()).diagnose(&DiagnosticsConfig::default());
        assert!(report.is_clean(), "{:?}", report.warnings);
        assert_eq!(report.winding, Winding::Outward);
        assert!((report.signed_volume - 1.0).abs() < 1e-12);
        assert!((report.surface_area - 6.0).abs() < 1e-12);
        assert_eq!(report.bounds, Some(([0.0; 3], [1.0; 3])));
        let (center, kind) = report.center_of_mass.unwrap();
        assert_eq!(kind, CenterOfMassKind::Solid);
        assert_close(center, [0.5; 3]);
        assert_eq!(report.normals_checked, 8);
        assert_eq!(
            (
                report.boundary_edges,
                report.non_manifold_edges,
                report.inconsistent_edges
            ),
            (0, 0, 0)
        );
    }

    #[test]
    fn translated_cube_keeps_solid_center() {
        let shifted: Vec<_> = CUBE_POSITIONS
            .iter()
            .map(|p| [p[0] + 1000.0, p[1] - 5.0, p[2] + 0.25])
            .collect();
        let report = mesh(&shifted, &CUBE_TRIANGLES).diagnose(&DiagnosticsConfig::default());
        assert_eq!(report.winding, Winding::Outward);
        assert!((report.signed_volume - 1.0).abs() < 1e-9);
        assert_close(report.center_of_mass.unwrap().0, [1000.5, -4.5, 0.75]);
    }

    #[test]
    fn inverted_cube_is_inward() {
        let flipped: Vec<_> = CUBE_TRIANGLES.iter().map(|&[a, b, c]| [a, c, b]).collect();
        let report = with_normals(mesh(&CUBE_POSITIONS, &flipped), cube_corner_normals())
            .diagnose(&DiagnosticsConfig::default());
        assert_eq!(report.winding, Winding::Inward);
        assert!((report.signed_volume + 1.0).abs() < 1e-12);
        // Solid centroid is still correct for a consistently inverted mesh.
        assert_close(report.center_of_mass.unwrap().0, [0.5; 3]);
        assert_eq!(
            report.warnings,
            vec![
                MeshWarning::InwardWinding,
                MeshWarning::NormalsAgainstFaces { count: 36 },
            ]
        );
    }

    #[test]
    fn one_flipped_face_is_inconsistent() {
        let mut triangles = CUBE_TRIANGLES;
        triangles[0] = [0, 1, 2];
        let report = mesh(&CUBE_POSITIONS, &triangles).diagnose(&DiagnosticsConfig::default());
        assert_eq!(report.winding, Winding::Inconsistent);
        // 0→1, 1→2 and 2→0 are now each traversed twice in the same direction.
        assert_eq!(report.inconsistent_edges, 3);
        assert_eq!(
            report.warnings,
            vec![MeshWarning::InconsistentWinding { edges: 3 }]
        );
        assert_eq!(report.center_of_mass.unwrap().1, CenterOfMassKind::Surface);
    }

    #[test]
    fn degenerate_triangles_are_reported_and_excluded() {
        let mut positions = CUBE_POSITIONS.to_vec();
        positions.push([0.5, 0.0, 0.0]); // 8: collinear with 0 and 1
        positions.push([f32::NAN, 0.0, 0.0]); // 9
        let mut triangles = CUBE_TRIANGLES.to_vec();
        triangles.extend([[0, 8, 1], [0, 0, 1], [0, 1, 99], [0, 1, 9]]);
        let report = mesh(&positions, &triangles).diagnose(&DiagnosticsConfig::default());
        let reasons: Vec<_> = report
            .degenerate
            .iter()
            .map(|d| (d.triangle, d.reason))
            .collect();
        assert_eq!(
            reasons,
            vec![
                (12, DegenerateReason::ZeroArea),
                (13, DegenerateReason::RepeatedIndex),
                (14, DegenerateReason::IndexOutOfRange),
                (15, DegenerateReason::NonFinitePosition),
            ]
        );
        // The remaining cube is still closed and outward.
        assert_eq!(report.winding, Winding::Outward);
        assert!((report.signed_volume - 1.0).abs() < 1e-12);
        assert_eq!(
            report.warnings,
            vec![MeshWarning::DegenerateTriangles { count: 4 }]
        );
    }

    #[test]
    fn area_epsilon_is_configurable() {
        let sliver = mesh(&[[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1e-6, 0.0]], &[[0, 1, 2]]);
        let default = sliver.diagnose(&DiagnosticsConfig::default());
        assert!(default.degenerate.is_empty());
        let strict = sliver.diagnose(&DiagnosticsConfig {
            area_epsilon: 1e-6,
            ..Default::default()
        });
        assert_eq!(strict.degenerate[0].reason, DegenerateReason::ZeroArea);
        assert_eq!(strict.winding, Winding::Empty);
        assert!(strict.center_of_mass.is_none());
        assert_eq!(strict.warnings[0], MeshWarning::Empty);
    }

    #[test]
    fn open_quad_uses_surface_center() {
        let quad = mesh(
            &[
                [0.0, 0.0, 0.0],
                [2.0, 0.0, 0.0],
                [2.0, 2.0, 0.0],
                [0.0, 2.0, 0.0],
            ],
            &[[0, 1, 2], [0, 2, 3]],
        );
        let report =
            with_normals(quad, vec![[0.0, 0.0, 1.0]; 4]).diagnose(&DiagnosticsConfig::default());
        assert_eq!(report.winding, Winding::Open);
        assert_eq!(report.boundary_edges, 4);
        let (center, kind) = report.center_of_mass.unwrap();
        assert_eq!(kind, CenterOfMassKind::Surface);
        assert_close(center, [1.0, 1.0, 0.0]);
        assert_eq!(
            report.warnings,
            vec![MeshWarning::OpenSurface {
                boundary_edges: 4,
                non_manifold_edges: 0
            }]
        );
    }

    #[test]
    fn double_sided_quad_has_zero_volume() {
        let report = mesh(
            &[[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            &[[0, 1, 2], [0, 2, 1]],
        )
        .diagnose(&DiagnosticsConfig::default());
        assert_eq!(report.winding, Winding::ZeroVolume);
        assert_eq!(report.warnings, vec![MeshWarning::ZeroVolume]);
    }

    #[test]
    fn bad_normals_are_reported() {
        let mut normals = cube_corner_normals();
        normals[0] = [0.0, 0.0, 2.0];
        normals[1] = [f32::NAN, 0.0, 0.0];
        normals.pop(); // vertex 7 has no normal
        let report = with_normals(cube(), normals).diagnose(&DiagnosticsConfig::default());
        assert_eq!(report.normals_checked, 7);
        assert_eq!(report.non_unit_normals, 2);
        // Vertex 7 appears in 4 triangles.
        assert_eq!(report.normal_index_errors, 4);
        // At vertex 0, (0,0,2) opposes the 2 bottom (-Z) triangles and is perpendicular to the
        // 4 front (-Y) and left (-X) ones; the NaN normal never compares as against.
        assert_eq!(report.normals_against_faces, 6);
    }

    #[test]
    fn triangle_budgets_warn() {
        let config = DiagnosticsConfig {
            mesh_triangle_budget: Some(11),
            model_triangle_budget: Some(20),
            ..Default::default()
        };
        let model = Model {
            meshes: vec![cube(), cube()],
        };
        let report = model.diagnose(&config);
        assert_eq!(report.total_triangles, 24);
        assert_eq!(
            report.meshes[0].warnings,
            vec![MeshWarning::TriangleBudgetExceeded {
                triangles: 12,
                budget: 11
            }]
        );
        assert_eq!(
            report.warnings,
            vec![ModelWarning::TriangleBudgetExceeded {
                triangles: 24,
                budget: 20
            }]
        );
        let unlimited = DiagnosticsConfig {
            mesh_triangle_budget: None,
            model_triangle_budget: None,
            ..Default::default()
        };
        let report = model.diagnose(&unlimited);
        assert!(report.warnings.is_empty() && report.meshes.iter().all(MeshDiagnostics::is_clean));
    }

    #[test]
    fn report_is_deterministic() {
        let mesh = with_normals(cube(), cube_corner_normals());
        let config = DiagnosticsConfig::default();
        assert_eq!(mesh.diagnose(&config), mesh.diagnose(&config));
    }
}
