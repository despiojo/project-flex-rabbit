//! Opt-in headless parameter sweeps over an immutable scene definition.
//! Wall-clock timings are observational and never participate in ranking.

use crate::{ToolError, evaluate::MAX_EVAL_BODIES, physics_error, scene_errors};
use flex_physics::{MIN_STEP_SECONDS, STEP_SECONDS, Simulation};
use flex_scene::Scene;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Instant;

pub const MAX_CANDIDATES: usize = 64;
pub const MAX_STEPS: u32 = 3_600;
pub const MAX_SUBSTEPS: u32 = 16;
pub const MAX_BODY_SUBSTEPS: u64 = 1_000_000;
pub const MAX_PENETRATION_M: f64 = 0.005;
pub const MAX_ABS_Z_M: f64 = 0.001;
pub const MAX_SPEED_MPS: f64 = 50.0;

/// Cartesian product in supplied axis order; duplicate values are preserved.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Grid {
    pub gravity: Vec<[f32; 3]>,
    /// Applied to both linear and angular damping of every dynamic body.
    pub damping: Vec<f32>,
    /// Applied only to dynamic bodies, not floor/platform/static mesh materials.
    pub restitution: Vec<f32>,
    pub substeps: Vec<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Parameters {
    pub gravity: [f32; 3],
    pub damping: f32,
    pub restitution: f32,
    pub substeps: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Complete run with finite metrics and no physics fault; not necessarily settled.
    Ok,
    Fault,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Metrics {
    pub max_penetration_m: f64,
    pub max_abs_z_m: f64,
    pub max_speed_mps: f64,
    /// Mass-weighted COM using the scene's initial masses throughout the run.
    pub final_com_displacement_m: [f64; 3],
    pub final_com_displacement_norm_m: f64,
}

#[derive(Clone, Debug, Serialize)]
pub struct CandidateReport {
    pub index: usize,
    pub rank: usize,
    pub parameters: Parameters,
    pub status: Status,
    /// None on fault; true means the three documented measured bounds hold.
    pub within_stability_limits: Option<bool>,
    pub fault: Option<Value>,
    /// Last finite observation on fault, never fabricated zero metrics.
    pub metrics: Option<Metrics>,
    pub substeps_completed: u32,
    pub steps_completed: u32,
    pub simulated_seconds: f64,
    pub wall_clock_microseconds: u128,
}

#[derive(Clone, Debug, Serialize)]
pub struct Report {
    pub schema_version: u32,
    pub steps: u32,
    pub bodies_per_candidate: usize,
    pub body_substeps: u64,
    /// Original candidate indices, best first; timings do not affect this order.
    pub ranking: Vec<usize>,
    pub candidates: Vec<CandidateReport>,
}

fn limit(message: impl Into<String>) -> ToolError {
    ToolError::new("limit_exceeded", message)
}

fn parameters(grid: &Grid, steps: u32, bodies: usize) -> Result<(Vec<Parameters>, u64), ToolError> {
    if !(1..=MAX_STEPS).contains(&steps) {
        return Err(limit(format!("steps must be in 1..={MAX_STEPS}")));
    }
    if bodies > MAX_EVAL_BODIES {
        return Err(limit(format!(
            "at most {MAX_EVAL_BODIES} bodies including floor"
        )));
    }
    let mut count = 1usize;
    for length in [
        grid.gravity.len(),
        grid.damping.len(),
        grid.restitution.len(),
        grid.substeps.len(),
    ] {
        if length == 0 || length > MAX_CANDIDATES {
            return Err(limit("each grid axis must contain 1..=64 values"));
        }
        count = count
            .checked_mul(length)
            .filter(|&n| n <= MAX_CANDIDATES)
            .ok_or_else(|| limit("grid exceeds 64 candidates"))?;
    }
    if grid.gravity.iter().flatten().any(|v| !v.is_finite())
        || grid.damping.iter().any(|v| !v.is_finite() || *v < 0.0)
        || grid
            .restitution
            .iter()
            .any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
    {
        return Err(ToolError::new(
            "invalid_configuration",
            "gravity must be finite, damping finite and >= 0, restitution in 0..=1",
        ));
    }
    if grid.substeps.iter().any(|&n| {
        !(1..=MAX_SUBSTEPS).contains(&n) || STEP_SECONDS / f64::from(n) < MIN_STEP_SECONDS
    }) {
        return Err(limit(format!("substeps must be in 1..={MAX_SUBSTEPS}")));
    }
    let mut work = 0u64;
    let mut candidates = Vec::with_capacity(count);
    for &gravity in &grid.gravity {
        for &damping in &grid.damping {
            for &restitution in &grid.restitution {
                for &substeps in &grid.substeps {
                    let candidate_work = (bodies as u64)
                        .checked_mul(u64::from(steps))
                        .and_then(|n| n.checked_mul(u64::from(substeps)));
                    work = candidate_work
                        .and_then(|n| work.checked_add(n))
                        .filter(|&n| n <= MAX_BODY_SUBSTEPS)
                        .ok_or_else(|| limit("grid exceeds 1000000 body-substeps"))?;
                    candidates.push(Parameters {
                        gravity,
                        damping,
                        restitution,
                        substeps,
                    });
                }
            }
        }
    }
    Ok((candidates, work))
}

fn configure(sim: &mut Simulation, parameters: Parameters) -> Result<(), ToolError> {
    sim.set_gravity(parameters.gravity)
        .map_err(|e| physics_error(&e))?;
    sim.set_timestep(STEP_SECONDS / f64::from(parameters.substeps))
        .map_err(|e| physics_error(&e))?;
    let ids: Vec<_> = sim.box_ids().collect();
    for id in ids {
        let mut properties = sim.box_properties(id).map_err(|e| physics_error(&e))?;
        properties.linear_damping = parameters.damping;
        properties.angular_damping = parameters.damping;
        properties.restitution = parameters.restitution;
        sim.set_box_properties(id, properties)
            .map_err(|e| physics_error(&e))?;
    }
    Ok(())
}

fn nonfinite() -> ToolError {
    ToolError::new(
        "nonfinite_metric",
        "observation contains a nonfinite metric",
    )
}

fn com(sim: &Simulation, scene: &Scene) -> Result<[f64; 3], ToolError> {
    let mut weighted = [0.0; 3];
    let mut mass = 0.0;
    for (id, spec) in sim.box_ids().zip(&scene.scenario().boxes) {
        let state = sim.box_state(id).map_err(|e| physics_error(&e))?;
        for (sum, coordinate) in weighted.iter_mut().zip(state.center_of_mass) {
            if !coordinate.is_finite() {
                return Err(nonfinite());
            }
            *sum += f64::from(coordinate) * f64::from(spec.mass);
        }
        mass += f64::from(spec.mass);
    }
    if !mass.is_finite() || mass <= 0.0 {
        return Err(nonfinite());
    }
    Ok(weighted.map(|sum| sum / mass))
}

fn observe(
    sim: &Simulation,
    scene: &Scene,
    initial_com: [f64; 3],
    previous: Option<&Metrics>,
) -> Result<Metrics, ToolError> {
    let mut penetration = previous.map_or(0.0, |m| m.max_penetration_m);
    let mut z = previous.map_or(0.0, |m| m.max_abs_z_m);
    let mut speed = previous.map_or(0.0, |m| m.max_speed_mps);
    let floor = sim.floor_state();
    let floor_top =
        f64::from(floor.pose.translation[1]) + f64::from(floor.properties.half_extents[1]);
    for id in sim.box_ids() {
        let state = sim.box_state(id).map_err(|e| physics_error(&e))?;
        if !state.bottom_y.is_finite()
            || state.pose.translation.iter().any(|v| !v.is_finite())
            || state.linear_velocity.iter().any(|v| !v.is_finite())
            || state.pose.rotation.iter().any(|v| !v.is_finite())
            || state.angular_velocity.iter().any(|v| !v.is_finite())
        {
            return Err(nonfinite());
        }
        penetration = penetration.max(floor_top - f64::from(state.bottom_y));
        z = z.max(f64::from(state.pose.translation[2]).abs());
        speed = speed.max(
            state
                .linear_velocity
                .iter()
                .map(|&v| f64::from(v).powi(2))
                .sum::<f64>()
                .sqrt(),
        );
    }
    for contact in sim.debug_contacts() {
        if !contact.signed_distance.is_finite() {
            return Err(nonfinite());
        }
        penetration = penetration.max(-f64::from(contact.signed_distance));
    }
    let final_com = com(sim, scene)?;
    let displacement = std::array::from_fn(|i| final_com[i] - initial_com[i]);
    if displacement.iter().any(|v| !v.is_finite())
        || !penetration.is_finite()
        || !z.is_finite()
        || !speed.is_finite()
    {
        return Err(nonfinite());
    }
    Ok(Metrics {
        max_penetration_m: penetration,
        max_abs_z_m: z,
        max_speed_mps: speed,
        final_com_displacement_m: displacement,
        final_com_displacement_norm_m: displacement.iter().map(|v| v * v).sum::<f64>().sqrt(),
    })
}

fn rank(candidates: &mut [CandidateReport]) -> Vec<usize> {
    let mut ranking: Vec<_> = (0..candidates.len()).collect();
    ranking.sort_by(|&a, &b| {
        let a = &candidates[a];
        let b = &candidates[b];
        match (a.status, b.status, &a.metrics, &b.metrics) {
            (Status::Ok, Status::Ok, Some(x), Some(y)) => x
                .max_penetration_m
                .total_cmp(&y.max_penetration_m)
                .then(
                    x.final_com_displacement_norm_m
                        .total_cmp(&y.final_com_displacement_norm_m),
                )
                .then(a.index.cmp(&b.index)),
            (Status::Ok, Status::Fault, _, _) => std::cmp::Ordering::Less,
            (Status::Fault, Status::Ok, _, _) => std::cmp::Ordering::Greater,
            _ => a.index.cmp(&b.index),
        }
    });
    for (rank, &index) in ranking.iter().enumerate() {
        candidates[index].rank = rank + 1;
    }
    ranking
}

/// Evaluate a fresh simulation for every combination, never mutating `scene`.
///
/// All axes and work limits are validated before building or stepping. A run's
/// fault is reported explicitly and does not prevent the remaining candidates.
/// Timing covers construction through observation, excluding JSON and ranking.
pub fn evaluate(scene: &Scene, grid: &Grid, steps: u32) -> Result<Report, ToolError> {
    let scenario = scene.scenario();
    if scenario.boxes.is_empty() {
        return Err(ToolError::new(
            "invalid_scene",
            "sweep requires at least one dynamic body",
        ));
    }
    let bodies = scenario
        .boxes
        .len()
        .saturating_add(scenario.platforms.len())
        .saturating_add(scenario.static_meshes.len())
        .saturating_add(1);
    let (parameters, body_substeps) = parameters(grid, steps, bodies)?;
    let mut candidates = Vec::with_capacity(parameters.len());
    for (index, parameters) in parameters.into_iter().enumerate() {
        let start = Instant::now();
        let mut sim = scene.build().map_err(|e| scene_errors(vec![e]))?;
        configure(&mut sim, parameters)?;
        let mut metrics = None;
        let mut failure = None;
        let mut completed = 0;
        let initial_com = match com(&sim, scene) {
            Ok(com) => Some(com),
            Err(error) => {
                failure = Some(error);
                None
            }
        };
        for observation in 0..=steps * parameters.substeps {
            let Some(initial_com) = initial_com else {
                break;
            };
            if observation > 0 {
                if let Err(error) = sim.advance_steps(1) {
                    failure = Some(physics_error(&error));
                    break;
                }
                completed += 1;
            }
            match observe(&sim, scene, initial_com, metrics.as_ref()) {
                Ok(next) => metrics = Some(next),
                Err(error) => {
                    failure = Some(error);
                    break;
                }
            }
        }
        if failure.is_none() {
            failure = sim.diagnostics().fault.as_ref().map(physics_error);
        }
        let status = if failure.is_some() {
            Status::Fault
        } else {
            Status::Ok
        };
        let within_stability_limits = if status == Status::Ok {
            metrics.as_ref().map(|m| {
                m.max_penetration_m <= MAX_PENETRATION_M
                    && m.max_abs_z_m <= MAX_ABS_Z_M
                    && m.max_speed_mps <= MAX_SPEED_MPS
            })
        } else {
            None
        };
        candidates.push(CandidateReport {
            index,
            rank: 0,
            parameters,
            status,
            within_stability_limits,
            fault: failure.map(|e| json!({ "code": e.code, "message": e.message })),
            metrics,
            substeps_completed: completed,
            steps_completed: completed / parameters.substeps,
            simulated_seconds: sim.diagnostics().simulated_seconds,
            wall_clock_microseconds: start.elapsed().as_micros(),
        });
    }
    let ranking = rank(&mut candidates);
    Ok(Report {
        schema_version: 1,
        steps,
        bodies_per_candidate: bodies,
        body_substeps,
        ranking,
        candidates,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use flex_physics::BoxId;

    fn scene(id: &str) -> Scene {
        flex_scene::parse(
            flex_scene::EXAMPLES
                .iter()
                .find(|e| e.id == id)
                .unwrap()
                .source
                .as_bytes(),
        )
        .unwrap()
    }

    fn grid() -> Grid {
        Grid {
            gravity: vec![[0.0, -9.81, 0.0], [0.0, -4.0, 0.0]],
            damping: vec![0.0, 0.5],
            restitution: vec![0.0],
            substeps: vec![1, 2],
        }
    }

    #[test]
    fn deterministic_metrics_order_and_json_excluding_time() {
        let base = scene("default");
        let first = evaluate(&base, &grid(), 120).unwrap();
        let second = evaluate(&base, &grid(), 120).unwrap();
        let canonical = |report: &Report| {
            let mut value = serde_json::to_value(report).unwrap();
            for candidate in value["candidates"].as_array_mut().unwrap() {
                candidate
                    .as_object_mut()
                    .unwrap()
                    .remove("wall_clock_microseconds");
            }
            value
        };
        assert_eq!(canonical(&first), canonical(&second));
        assert_eq!(first.candidates.len(), 8);
        assert_eq!(first.candidates[1].parameters.substeps, 2);
        assert_eq!(first.candidates[2].parameters.damping, 0.5);
        assert_eq!(first.candidates[4].parameters.gravity, [0.0, -4.0, 0.0]);
        for &index in &first.ranking {
            assert_eq!(first.candidates[index].status, Status::Ok);
            assert!(first.candidates[index].fault.is_none());
        }
        for pair in first.ranking.windows(2) {
            let a = first.candidates[pair[0]].metrics.as_ref().unwrap();
            let b = first.candidates[pair[1]].metrics.as_ref().unwrap();
            assert!(a.max_penetration_m <= b.max_penetration_m);
        }
        for candidate in &first.candidates {
            assert!((candidate.simulated_seconds - 2.0).abs() < 1e-10);
            assert_eq!(candidate.steps_completed, 120);
        }
    }

    #[test]
    fn ties_use_index_and_ignore_timing_faults_rank_last() {
        let mut duplicates = grid();
        duplicates.gravity = vec![[0.0, -9.81, 0.0]; 2];
        duplicates.damping = vec![0.0];
        duplicates.substeps = vec![1];
        let mut report = evaluate(&scene("default"), &duplicates, 60).unwrap();
        assert_eq!(report.ranking, vec![0, 1]);
        report.candidates[0].wall_clock_microseconds = u128::MAX;
        report.candidates[1].wall_clock_microseconds = 0;
        assert_eq!(rank(&mut report.candidates), vec![0, 1]);
        report.candidates[0].status = Status::Fault;
        assert_eq!(rank(&mut report.candidates), vec![1, 0]);
    }

    #[test]
    fn rejects_empty_oversized_and_expensive_grids() {
        let base = scene("default");
        let mut invalid = grid();
        invalid.gravity.clear();
        assert_eq!(
            evaluate(&base, &invalid, 1).unwrap_err().code,
            "limit_exceeded"
        );
        invalid = grid();
        invalid.damping = vec![0.0; 17];
        assert_eq!(
            evaluate(&base, &invalid, 1).unwrap_err().code,
            "limit_exceeded"
        );
        invalid = grid();
        invalid.gravity = vec![[0.0; 3]; 65];
        assert_eq!(
            evaluate(&base, &invalid, 1).unwrap_err().code,
            "limit_exceeded"
        );
        invalid = grid();
        invalid.gravity = vec![[0.0; 3]; 64];
        invalid.damping = vec![0.0];
        invalid.substeps = vec![16];
        assert_eq!(
            evaluate(&base, &invalid, 3_600).unwrap_err().code,
            "limit_exceeded"
        );
        invalid.substeps = vec![1];
        assert_eq!(parameters(&invalid, 1, 2).unwrap().0.len(), 64);
        assert_eq!(
            parameters(&invalid, 1, MAX_EVAL_BODIES + 1)
                .unwrap_err()
                .code,
            "limit_exceeded"
        );
    }

    #[test]
    fn rejects_invalid_axes_and_steps_before_simulation() {
        let base = scene("default");
        for steps in [0, MAX_STEPS + 1] {
            assert_eq!(
                evaluate(&base, &grid(), steps).unwrap_err().code,
                "limit_exceeded"
            );
        }
        for substeps in [0, MAX_SUBSTEPS + 1] {
            let mut invalid = grid();
            invalid.substeps = vec![substeps];
            assert_eq!(
                evaluate(&base, &invalid, 1).unwrap_err().code,
                "limit_exceeded"
            );
        }
        for damping in [-1.0, f32::NAN, f32::INFINITY] {
            let mut invalid = grid();
            invalid.damping = vec![0.0, damping];
            assert_eq!(
                evaluate(&base, &invalid, 1).unwrap_err().code,
                "invalid_configuration"
            );
        }
        for restitution in [-1.0, 1.1, f32::NAN] {
            let mut invalid = grid();
            invalid.restitution = vec![restitution];
            assert_eq!(
                evaluate(&base, &invalid, 1).unwrap_err().code,
                "invalid_configuration"
            );
        }
        let mut invalid = grid();
        invalid.gravity[1][0] = f32::INFINITY;
        assert_eq!(
            evaluate(&base, &invalid, 1).unwrap_err().code,
            "invalid_configuration"
        );
    }

    #[test]
    fn scene_and_preexisting_world_are_unchanged() {
        let base = scene("two-link-chain");
        let mut world = base.build().unwrap();
        let mut reference = base.build().unwrap();
        world.advance_steps(10).unwrap();
        reference.advance_steps(10).unwrap();
        let before = world.box_state(BoxId::from_index(0)).unwrap();
        let diagnostics = world.diagnostics();
        let properties = world.box_properties(BoxId::from_index(0)).unwrap();
        let specs: Vec<_> = world
            .joint_ids()
            .map(|id| world.joint_spec(id).unwrap())
            .collect();
        let scenario_before = base.scenario().clone();
        let articulation_before = base.articulation().clone();
        evaluate(&base, &grid(), 30).unwrap();
        assert_eq!(world.box_state(BoxId::from_index(0)).unwrap(), before);
        assert_eq!(world.diagnostics(), diagnostics);
        assert_eq!(
            world.box_properties(BoxId::from_index(0)).unwrap(),
            properties
        );
        assert_eq!(
            world
                .joint_ids()
                .map(|id| world.joint_spec(id).unwrap())
                .collect::<Vec<_>>(),
            specs
        );
        assert_eq!(base.scenario(), &scenario_before);
        assert_eq!(base.articulation(), &articulation_before);
        world.advance_steps(30).unwrap();
        reference.advance_steps(30).unwrap();
        for id in world.box_ids() {
            assert_eq!(
                world.box_state(id).unwrap(),
                reference.box_state(id).unwrap()
            );
        }
        assert_eq!(world.diagnostics(), reference.diagnostics());
    }

    #[test]
    fn com_is_mass_weighted_and_nonfinite_observations_are_errors() {
        let source = json!({
            "format": "flex-scene", "version": 1,
            "bodies": [
                { "id": "a", "center": [0, 10, 0], "mass": 1, "linear_velocity": [1, 0, 0] },
                { "id": "b", "center": [10, 10, 0], "mass": 3, "linear_velocity": [0, 0, 0] }
            ]
        });
        let base = flex_scene::parse(&serde_json::to_vec(&source).unwrap()).unwrap();
        let sim = base.build().unwrap();
        assert_eq!(com(&sim, &base).unwrap(), [7.5, 10.0, 0.0]);
        let grid = Grid {
            gravity: vec![[0.0; 3]],
            damping: vec![0.0],
            restitution: vec![0.0],
            substeps: vec![1],
        };
        let report = evaluate(&base, &grid, 60).unwrap();
        let metrics = report.candidates[0].metrics.as_ref().unwrap();
        assert!((metrics.final_com_displacement_m[0] - 0.25).abs() < 1e-5);
        let bad_com = [f64::NAN, 0.0, 0.0];
        // Nonfinite displacement is rejected rather than becoming JSON null.
        assert!(observe(&sim, &base, bad_com, None).is_err());
    }

    #[test]
    fn rejects_undefined_com_and_reports_initial_penetration() {
        let empty = flex_scene::parse(br#"{"format":"flex-scene","version":1}"#).unwrap();
        assert_eq!(
            evaluate(&empty, &grid(), 1).unwrap_err().code,
            "invalid_scene"
        );
        let base = flex_scene::parse(
            br#"{"format":"flex-scene","version":1,"bodies":[{"id":"box","center":[0,0.25,0]}]}"#,
        )
        .unwrap();
        let report = evaluate(&base, &grid(), 1).unwrap();
        for candidate in report.candidates {
            assert!(candidate.metrics.unwrap().max_penetration_m >= 0.25);
            assert_eq!(candidate.within_stability_limits, Some(false));
        }
    }
}
