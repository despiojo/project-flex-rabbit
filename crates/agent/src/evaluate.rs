//! `sim_evaluate`: bounded objective evaluation of candidate scenarios (AG-33).
//!
//! Every candidate runs in its own fresh `Simulation`; the server world and any
//! active recording are never touched. All candidates are validated and built
//! before any step runs, so an invalid request does no simulation work. The
//! score is one existing metric, chosen explicitly by the caller; no search or
//! optimisation happens here, the agent proposes the candidates.

use super::{
    LoadSceneInput, MAX_STEPS_PER_CALL, ScenarioInput, SimulationTools, StepInput, ToolError,
    diagnostics_json, norm, parse, physics_error, scene_errors,
};
use flex_physics::{Scenario, Simulation};
use serde::Deserialize;
use serde_json::{Value, json};

pub const EVALUATE_TOOL: &str = "sim_evaluate";
pub const MAX_EVAL_CANDIDATES: usize = 16;
pub const MAX_EVAL_STEPS: u32 = 3_600;
pub const MAX_EVAL_BODIES: usize = 256;
/// Upper bound on the sum over candidates of `bodies * steps`.
pub const MAX_EVAL_BODY_STEPS: u64 = 1_000_000;
pub const MAX_LABEL_CHARS: usize = 64;
const DEFAULT_STEPS: u32 = 600;

const _: () = assert!(MAX_EVAL_STEPS <= MAX_STEPS_PER_CALL);

/// Metrics accepted as objective, in report order.
pub const METRICS: [&str; 5] = [
    "max_penetration_m",
    "max_abs_z_m",
    "max_speed_mps",
    "final_max_speed_mps",
    "final_max_center_y_m",
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct EvaluateInput {
    /// Parsed per candidate so malformed fields report `candidate_index`.
    candidates: Vec<Value>,
    #[serde(default = "default_steps")]
    steps: u32,
    objective: ObjectiveInput,
}

fn default_steps() -> u32 {
    DEFAULT_STEPS
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CandidateInput {
    label: Option<String>,
    scenario: Option<Value>,
    scene: Option<Value>,
    example: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ObjectiveInput {
    metric: String,
    goal: String,
}

pub fn tool_definition() -> Value {
    json!({
        "name": EVALUATE_TOOL,
        "description": "Evaluate up to 16 candidate scenarios headlessly, each in its own isolated simulation (the server world and any recording are unchanged). Each candidate is exactly one of scenario (sim_create arguments), scene (flex-scene v1 document) or example (built-in id). All candidates run the same number of steps; score = the chosen metric; rank sorts by score (ascending for minimize, descending for maximize), ties by candidate index, faulted candidates last. Limits: steps <= 3600, bodies per candidate <= 256, sum of bodies*steps <= 1,000,000. Invalid input rejects the whole call before simulating. Headless only; no search is performed.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "candidates": {
                    "type": "array", "minItems": 1, "maxItems": MAX_EVAL_CANDIDATES,
                    "items": {
                        "type": "object",
                        "properties": {
                            "label": { "type": "string", "maxLength": MAX_LABEL_CHARS, "description": "Optional caller label echoed in the result." },
                            "scenario": { "type": "object", "description": "sim_create arguments (schema in flex://schemas/tool-inputs)." },
                            "scene": { "type": "object", "description": "flex-scene v1 document (flex://schemas/scene)." },
                            "example": { "type": "string", "enum": flex_scene::EXAMPLES.iter().map(|e| e.id).collect::<Vec<_>>() }
                        },
                        "additionalProperties": false
                    }
                },
                "steps": { "type": "integer", "minimum": 1, "maximum": MAX_EVAL_STEPS, "description": "Fixed steps per candidate; default 600 (10 s at 60 Hz)." },
                "objective": {
                    "type": "object",
                    "properties": {
                        "metric": { "type": "string", "enum": METRICS },
                        "goal": { "type": "string", "enum": ["minimize", "maximize"] }
                    },
                    "required": ["metric", "goal"],
                    "additionalProperties": false
                }
            },
            "required": ["candidates", "objective"],
            "additionalProperties": false
        }
    })
}

fn rejected(index: usize, mut error: ToolError) -> ToolError {
    let mut data = json!({ "candidate_index": index });
    if let Some(inner) = error.data.take() {
        data["details"] = inner;
    }
    error.data = Some(data);
    error
}

fn build(candidate: CandidateInput) -> Result<Simulation, ToolError> {
    match (candidate.scenario, candidate.scene, candidate.example) {
        (Some(scenario), None, None) => {
            let input: ScenarioInput = parse(scenario)?;
            if input.boxes.len() > MAX_EVAL_BODIES {
                return Err(body_limit());
            }
            Simulation::new(Scenario::from(input)).map_err(|e| physics_error(&e))
        }
        (None, scene, example) if scene.is_some() != example.is_some() => {
            let (scene, _) = LoadSceneInput { scene, example }.resolve()?;
            if scene.body_ids().len() > MAX_EVAL_BODIES {
                return Err(body_limit());
            }
            scene.build().map_err(|e| scene_errors(vec![e]))
        }
        _ => Err(ToolError::new(
            "invalid_arguments",
            "each candidate needs exactly one of scenario, scene or example",
        )),
    }
}

fn body_limit() -> ToolError {
    ToolError::new(
        "limit_exceeded",
        format!("at most {MAX_EVAL_BODIES} bodies per candidate"),
    )
}

pub(crate) fn evaluate(input: EvaluateInput) -> Result<Value, ToolError> {
    if input.candidates.is_empty() || input.candidates.len() > MAX_EVAL_CANDIDATES {
        return Err(ToolError::new(
            "limit_exceeded",
            format!("candidates must contain 1..={MAX_EVAL_CANDIDATES} entries"),
        ));
    }
    if !(1..=MAX_EVAL_STEPS).contains(&input.steps) {
        return Err(ToolError::new(
            "limit_exceeded",
            format!("steps must be in 1..={MAX_EVAL_STEPS}"),
        ));
    }
    let metric = METRICS
        .iter()
        .position(|m| *m == input.objective.metric)
        .ok_or_else(|| {
            ToolError::new(
                "unsupported_objective",
                format!("metric must be one of {}", METRICS.join(", ")),
            )
        })?;
    let maximize = match input.objective.goal.as_str() {
        "minimize" => false,
        "maximize" => true,
        _ => {
            return Err(ToolError::new(
                "unsupported_objective",
                "goal must be 'minimize' or 'maximize'",
            ));
        }
    };

    let steps = input.steps;
    let mut work = 0u64;
    let mut prepared = Vec::with_capacity(input.candidates.len());
    for (index, candidate) in input.candidates.into_iter().enumerate() {
        let mut candidate: CandidateInput = parse(candidate).map_err(|e| rejected(index, e))?;
        let label = candidate.label.take();
        if label
            .as_ref()
            .is_some_and(|l| l.chars().count() > MAX_LABEL_CHARS)
        {
            return Err(rejected(
                index,
                ToolError::new(
                    "invalid_arguments",
                    format!("label is limited to {MAX_LABEL_CHARS} characters"),
                ),
            ));
        }
        let sim = build(candidate).map_err(|e| rejected(index, e))?;
        work = work.saturating_add(sim.box_ids().count() as u64 * u64::from(steps));
        if work > MAX_EVAL_BODY_STEPS {
            return Err(rejected(
                index,
                ToolError::new(
                    "limit_exceeded",
                    format!("sum of bodies*steps exceeds {MAX_EVAL_BODY_STEPS}"),
                ),
            ));
        }
        prepared.push((label, sim));
    }

    let mut results = Vec::with_capacity(prepared.len());
    let mut scores = Vec::with_capacity(prepared.len());
    for (index, (label, mut sim)) in prepared.into_iter().enumerate() {
        let (report, error) = match (SimulationTools { sim: &mut sim }).step(StepInput { steps }) {
            Ok(report) => (report, None),
            Err(mut error) => (error.data.take().unwrap_or_else(|| json!({})), Some(error)),
        };
        let mut final_max_speed = 0.0f32;
        let mut final_max_center_y = f32::NEG_INFINITY;
        for id in sim.box_ids() {
            if let Ok(s) = sim.box_state(id) {
                final_max_speed = final_max_speed.max(norm(s.linear_velocity));
                final_max_center_y = final_max_center_y.max(s.pose.translation[1]);
            }
        }
        let metrics = json!({
            "steps_completed": report["steps_completed"],
            "max_penetration_m": report["max_penetration_m"],
            "max_abs_z_m": report["max_abs_z_m"],
            "max_speed_mps": report["max_speed_mps"],
            "final_max_speed_mps": final_max_speed,
            "final_max_center_y_m": final_max_center_y.is_finite().then_some(final_max_center_y),
        });
        let score = metrics[METRICS[metric]]
            .as_f64()
            .filter(|s| s.is_finite() && error.is_none());
        let mut result = json!({
            "index": index,
            "label": label,
            "bodies": sim.box_ids().count(),
            "status": if error.is_some() { "fault" } else if score.is_some() { "ok" } else { "nonfinite_metric" },
            "score": score,
            "metrics": metrics,
            "diagnostics": diagnostics_json(&sim.diagnostics()),
        });
        if let Some(error) = error {
            result["error"] = json!({ "code": error.code, "message": error.message });
        }
        scores.push(score);
        results.push(result);
    }

    let mut ranking: Vec<usize> = (0..results.len()).collect();
    ranking.sort_by(|&a, &b| match (scores[a], scores[b]) {
        (Some(x), Some(y)) => {
            let order = x.total_cmp(&y);
            if maximize { order.reverse() } else { order }.then(a.cmp(&b))
        }
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => a.cmp(&b),
    });
    for (rank, &index) in ranking.iter().enumerate() {
        results[index]["rank"] = json!(rank + 1);
    }
    let best = ranking.first().copied().filter(|&i| scores[i].is_some());
    Ok(json!({
        "objective": {
            "metric": METRICS[metric],
            "goal": if maximize { "maximize" } else { "minimize" },
            "score": "score = objective metric of the run; null when the candidate faulted or the metric is not finite",
            "ranking": "scored candidates first, by score (ascending for minimize, descending for maximize), ties by index; then unscored by index",
        },
        "steps": steps,
        "body_steps": work,
        "limits": {
            "candidates": MAX_EVAL_CANDIDATES,
            "steps": MAX_EVAL_STEPS,
            "bodies_per_candidate": MAX_EVAL_BODIES,
            "body_steps": MAX_EVAL_BODY_STEPS,
        },
        "ranking": ranking,
        "best": best,
        "candidates": results,
    }))
}
