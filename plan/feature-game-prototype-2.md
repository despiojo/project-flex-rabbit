---
goal: Grow the first game prototype into longer scrolling levels with collectibles and swept trigger detection
version: 1.0
date_created: 2026-12-01
last_updated: 2026-12-01
owner: project-flex-rabbit
status: 'Planned'
tags: [feature, gameplay, prototype, camera, collectibles, levels, rust]
---

# Introduction

![Status: Planned](https://img.shields.io/badge/status-Planned-blue)

The [first game prototype plan](feature-game-prototype-1.md) delivered three
single-screen levels played in sequence, per-step win/loss detection, an opt-in
forgiving controller and a window-title HUD. It deferred a scrolling camera,
detection that does not depend on sampling the player center, collectibles,
enemies and an on-screen HUD. This plan takes the first three: levels longer
than one screen with a camera that follows the player, swept trigger detection
against the player's bounds, and collectibles that can gate the goal. It adds a
second, opt-in campaign that uses them; the first campaign and every existing
scene keep their current behavior. Identifiers in this file are local to this
plan.

## 1. Requirements & Constraints

- **REQ-001**: A scene may opt into swept trigger detection: a trigger (goal or collectible) is entered when the player's axis-aligned box, moving in a straight line from its center at the previous gameplay observation to its current center during a fixed step, overlaps the trigger box at any point of that step.
- **REQ-002**: With detection omitted or set to `center`, outcomes are evaluated exactly as today (player center inside the goal box, center below `kill_y`), so the first campaign keeps its measured win steps 174/292/196 and the `prototype-level` and `showcase` routes are unchanged.
- **REQ-003**: When the goal and the kill plane are both reached during the same step under swept detection, the earlier entry time wins; on a tie, `Lost` wins (existing precedence).
- **REQ-004**: A scene may declare up to 64 collectibles. Each is collected the first time it is entered under the scene's detection mode and stays collected until reset or level change. Collecting never mutates physics.
- **REQ-005**: The goal may require all collectibles (`requires_collectibles`, default `false`). Entering a gated goal before all are collected leaves the outcome `Playing`; the goal can be entered again later.
- **REQ-006**: A scene may opt into a camera that follows the player horizontally, with a dead zone and level bounds. Without it, the camera uses the current constants and existing renders are unchanged.
- **REQ-007**: The followed camera is computed from the rendered (interpolated) player pose only; it is render state, deterministic for a given pose sequence and window size, and is snapped to the player on load and reset.
- **REQ-008**: The title HUD shows collected/total for levels with collectibles, and the campaign's final title shows the total collected across levels.
- **REQ-009**: A second campaign of two levels, each at least 30 m long, uses the followed camera, swept detection and collectibles; level 2 gates its goal on all collectibles.
- **REQ-010**: Each second-campaign level has a headless test proving a scripted route wins with all collectibles, an idle run never wins, all states stay finite, and (level 2) a route that skips a collectible reaches the goal without winning.
- **CON-001**: Use the Rust toolchain `+1.99.1-x86_64-pc-windows-msvc` with `--locked`; each crate under `crates\` is its own workspace (`--manifest-path`).
- **CON-002**: Physics remains authoritative. Gameplay evaluation, collectibles, camera and HUD read physics state and never mutate it.
- **CON-003**: No new crate dependencies.
- **CON-004**: Default startup, the built-in gallery (`flex_scene::EXAMPLES`), the MCP catalog count and the first campaign (`schemas\examples\campaign\`) shall not change. The second campaign is loaded only with `--campaign`.
- **CON-005**: Do not overwrite existing recordings, measurements or album images.
- **CON-006**: Out of scope: enemies, an on-screen (in-world or egui) HUD, vertical camera follow, scoring beyond collected counts, saving progress, sound.
- **CON-007**: Campaign levels use only box bodies and box platforms (same reason as the first plan's CON-003).
- **GUD-001**: Documentation is written in Spanish (`README.md`, `crates\*\README.md`, `docs\`); this plan is in English.
- **GUD-002**: Record measured results and limits only; do not claim unmeasured behavior.
- **PAT-001**: Gameplay rules live in `crates\scene` and are testable headless; `src\` only wires the camera, title HUD and drawing.
- **PAT-002**: New scene-schema fields are optional, use `#[serde(default, deny_unknown_fields)]`, are validated with JSON-Pointer paths in `crates\scene\src\lib.rs`, and are mirrored in `schemas\scene.schema.json`. `sim_load_scene` accepts them through the same parser; MCP does not evaluate gameplay.

## 2. Implementation Steps

### Implementation Phase 1

- GOAL-001: Stateful gameplay evaluation with opt-in swept trigger detection.

| Task | Description | Completed | Date |
|------|-------------|-----------|------|
| TASK-001 | In `crates\scene\src\lib.rs`, add `pub enum Detection { Center, SweptBounds }` (serde `center` / `swept_bounds`, default `Center`) and an optional `detection` field in `GameplayDef`/`Gameplay`. Store the player's half-extents in `Gameplay` when the scene is built. Add `detection` to `schemas\scene.schema.json` `gameplay`. | | |
| TASK-002 | Add a pure function `swept_entry(prev: [f32; 3], curr: [f32; 3], player_half: [f32; 3], trigger: &Goal) -> Option<f32>` returning the earliest entry fraction in `0.0..=1.0` of the moving player box into the trigger box (slab test of the center segment against the trigger expanded by `player_half`); `Some(0.0)` when already overlapping. Unit-test: stationary inside/outside, a 30 m/s pass through a 0.1 m trigger within one step, a grazing segment, a zero-length segment. | | |
| TASK-003 | Add `pub struct GameplayState { outcome: Outcome, collected: Vec<bool>, last_center: [f32; 3] }` in `crates\scene` with `new(&Gameplay, &Simulation)` (takes `last_center` from the player's current pose), `observe(&mut self, &Gameplay, &Simulation)`, `outcome()`, `collected()` and `reset(&Simulation)`. `observe` does nothing once the outcome is not `Playing`. Under `Center` it reproduces `Gameplay::evaluate` exactly; keep `evaluate` as a thin wrapper for existing callers. Under `SweptBounds` it calls `swept_entry` from `last_center` to the current center, computes the kill-plane crossing fraction from the center's Y, and applies REQ-003 ordering; it then stores the current center in `last_center`. Do not use `BoxState::previous_pose`: `Simulation::single_step` overwrites it with the post-step pose, which would yield a zero-length segment. | | |
| TASK-004 | In `src\scene.rs`, replace `gameplay_outcome: Option<Outcome>` with `Option<GameplayState>`; reset and scene load recreate the state. Every path that advances physics must call `observe` once per fixed step: the `advance_frame_observed` observer, the single-step (`S`) path, and any multi-step path used by the pipe or MCP (switch those to a per-step loop or an observed variant). Keep `gameplay_outcome()` with its current signature. Add a test that N single steps and one N-step advance yield the same outcome and collected set. | | |
| TASK-005 | Tests: (a) in `crates\scene\tests\campaign.rs`, the first campaign still wins at steps 174/292/196 with unchanged jump counts; (b) a scene with `swept_bounds` and a 0.1 m-wide goal crossed at high speed in one step yields `Won`, while the same scene with `center` stays `Playing`; (c) a step that crosses both the kill plane and the goal yields the earlier event, and `Lost` on a tie. | | |

### Implementation Phase 2

- GOAL-002: Collectibles that can gate the goal.

| Task | Description | Completed | Date |
|------|-------------|-----------|------|
| TASK-006 | In `GameplayDef`, add `collectibles: Vec<CollectibleDef { id: String, center, half_extents }>` (default empty) and `requires_collectibles: bool` on `goal` (default `false`). Validate: at most 64, unique non-empty ids, finite centers, positive half-extents, `requires_collectibles` only with at least one collectible; paths `/gameplay/collectibles/{i}/...` and `/gameplay/goal/requires_collectibles`. Mirror in `schemas\scene.schema.json`. | | |
| TASK-007 | In `GameplayState::observe`, mark collectibles entered during the step (under the scene's detection mode) before evaluating the goal, so a collectible and a gated goal entered in the same step count in that order. A gated goal entered with any collectible missing leaves the outcome `Playing`. | | |
| TASK-008 | In `src\scene.rs` `debug_lines`, draw each uncollected collectible as a yellow outline at its front face, like the goal; collected ones are not drawn. When the goal is gated and collectibles remain, draw the goal outline grey instead of green. | | |
| TASK-009 | In `src\main.rs` `gameplay_title`, append `Estrellas: c/t` for levels with collectibles; change the playing text to `Recoge todas las estrellas` while a gated goal is locked. In `src\campaign.rs`, `CampaignRun` records collected/total per level on `Won`, and the final title shows the campaign total. Extend the existing title tests. | | |
| TASK-010 | Tests in `crates\scene`: collectibles latch and survive later steps, reset clears them, a gated goal does not win until all are collected and then wins on re-entry, and validation errors use the expected paths. | | |

### Implementation Phase 3

- GOAL-003: Opt-in horizontal camera follow.

| Task | Description | Completed | Date |
|------|-------------|-----------|------|
| TASK-011 | Add an optional top-level scene field `camera: { follow: bool, bounds_x: [min, max], dead_zone_x: f32 }` (`dead_zone_x` default 1.5, `0..=4`; `bounds_x` finite with `max > min`; a level narrower than the view is centered by TASK-013, since the visible width depends on the window aspect and is unknown to `crates\scene`). `follow` requires a `player`. Validate with paths under `/camera`; mirror in `schemas\scene.schema.json`; expose `Scene::camera()`. | | |
| TASK-012 | In `src\render.rs`, change `camera_matrix(width, height)` to take a focus X (`CAMERA_EYE`/`CAMERA_TARGET` X replaced by it, Y and Z unchanged) and keep a `camera_focus_x: f32` (default 0.0) used by the main pass (create and resize), frame capture and the shading camera position. In `src\main.rs`, the frame-capture metadata (`capture::CameraInfo`, which today copies `CAMERA_EYE`/`CAMERA_TARGET`) must report the focused eye and target. Existing call sites pass 0.0, so renders and capture metadata without `camera` are unchanged. Extend `lateral_camera_preserves_aspect_axes_and_depth` (pure math, no GPU). | | |
| TASK-013 | Add `src\camera.rs` with `CameraFollow { focus_x }`: `snap(player_x, bounds, half_width)` and `update(player_x, dead_zone, bounds, half_width)`, which moves the focus only by the amount the player leaves the dead zone, then clamps it so the view stays within `bounds_x`. Unit-test dead zone, clamping at both ends, and a level narrower than the view (centered). | | |
| TASK-014 | In `src\main.rs`, when the active scene has `camera.follow`, update `CameraFollow` each rendered frame from the interpolated player pose and window aspect, and pass its focus to the renderer; snap on load, reset and level change. Debug lines and the inspector keep working in world space. | | |

### Implementation Phase 4

- GOAL-004: A second campaign of two long levels.

| Task | Description | Completed | Date |
|------|-------------|-----------|------|
| TASK-015 | Author `schemas\examples\campaign-2\level-1.scene.json` (at least 30 m: run and jump sections, a bounce pad, 5 collectibles, ungated goal) and `level-2.scene.json` (at least 30 m: a pushable box used as a step, 6 collectibles, gated goal), both with `detection: swept_bounds`, `camera.follow` and the first campaign's controller values; plus `campaign.json` listing them. Validate each with `flex-scene validate` and the campaign with `validate-campaign`. | | |
| TASK-016 | Add `crates\scene\tests\campaign_2.rs`: for each level, a hard-coded input route wins with all collectibles; an idle run never wins; all states stay finite; for level 2, a route that skips one collectible reaches the goal and stays `Playing`. Print win step, jump count and collected count with `--nocapture`. | | |

### Implementation Phase 5

- GOAL-005: Live validation, evidence and documentation.

| Task | Description | Completed | Date |
|------|-------------|-----------|------|
| TASK-017 | Run all affected test suites (TEST-001–TEST-006) and clippy. Play `--campaign schemas\examples\campaign-2\campaign.json` on Vulkan by keyboard: both levels, at least one deliberate loss per level, and a gated-goal attempt with a star missing. Record win steps, collected counts, camera observations (dead zone, clamping, snapping) and any missed triggers. | | |
| TASK-018 | Capture one APNG of a scripted live run of both levels over the pipe into `docs\album\YYYY-MM-DD-game-prototype-2-campaign.png` (date of capture, never overwriting) and add its row to `docs\album\README.md`. | | |
| TASK-019 | Document in Spanish: `detection`, collectibles and `camera` in `crates\scene\README.md` with measured win steps and limits; the second campaign in `README.md` (section *Motor*); update `plan\architecture-engine-foundation-1.md` current checklist and `docs\agentic.md`. Set this plan's status to `Completed` only when TASK-001–TASK-018 are done. | | |

## 3. Alternatives

- **ALT-001**: Make swept detection the default. Rejected: it changes when existing levels report `Won` and breaks REQ-002 and the recorded win steps.
- **ALT-002**: Sample the player center more often (substeps) instead of sweeping. Rejected: still misses thin triggers at high speed and ignores the player's size; the swept slab test is exact for axis-aligned boxes with locked rotation.
- **ALT-003**: Implement collectibles as physics sensors (Rapier sensor colliders). Rejected: adds colliders to the physics world, changes broad-phase contents and risks bit-identical replays; gameplay-side boxes keep physics untouched.
- **ALT-004**: Smooth the camera with a time-based lerp. Rejected for this prototype: frame-rate dependent and harder to reproduce in captures; a dead zone with clamping is deterministic from the rendered pose.
- **ALT-005**: Render an on-screen HUD with egui or a text renderer. Rejected again (first plan's ALT-002): egui stays tied to the inspector and a text renderer would add a dependency (CON-003). The title HUD is extended instead.
- **ALT-006**: Add enemies now. Deferred: a pushing enemy is a scripted dynamic body or a plugin behavior and needs its own design; this plan keeps to triggers and camera.
- **ALT-007**: Extend the first campaign with longer levels. Rejected: it would change its measured win steps and its album evidence (CON-004).

## 4. Dependencies

- **DEP-001**: Patched Rapier fork in `third_party\rapier` (tag `v0.36.1`, commit `3406750a38286a0d3c7d0f4be2f9d53153e81d90`, patch `friction-harness\solver-final.patch`), prepared by `.github\skills\motor-flex\scripts\prepare-rapier.ps1`.
- **DEP-002**: The completed first game prototype plan: per-step observation (`advance_frame_observed`), controller options, campaign format, `--campaign`, `CampaignRun` and the title HUD.
- **DEP-003**: Vulkan-capable adapter for TASK-017 and TASK-018 only.
- **DEP-004**: Phase 2 depends on Phase 1 (`GameplayState`); Phase 3 is independent of Phases 1–2; Phase 4 depends on Phases 1–3; Phase 5 depends on Phases 1–4.

## 5. Files

- **FILE-001**: `crates\scene\src\lib.rs` — `Detection`, `swept_entry`, `GameplayState`, collectibles, camera field, validation.
- **FILE-002**: `crates\scene\tests\campaign.rs` — first-campaign regression and swept/kill ordering tests.
- **FILE-003**: `crates\scene\tests\campaign_2.rs` (new) — second-campaign routes.
- **FILE-004**: `schemas\scene.schema.json` — `detection`, `collectibles`, `requires_collectibles`, `camera`.
- **FILE-005**: `schemas\examples\campaign-2\campaign.json`, `level-1.scene.json`, `level-2.scene.json` (new).
- **FILE-006**: `src\scene.rs` — `GameplayState` wiring and collectible drawing.
- **FILE-007**: `src\render.rs` — camera focus.
- **FILE-008**: `src\camera.rs` (new) — `CameraFollow`.
- **FILE-009**: `src\main.rs`, `src\campaign.rs` — camera wiring, title HUD, collected totals.
- **FILE-010**: `README.md`, `crates\scene\README.md`, `docs\agentic.md`, `docs\album\README.md`, `plan\architecture-engine-foundation-1.md`.

## 6. Testing

- **TEST-001**: `cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\scene\Cargo.toml` passes, including the unchanged first-campaign win steps (REQ-002) and TASK-002, TASK-005 and TASK-010 tests.
- **TEST-002**: `cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\scene\Cargo.toml --test campaign_2 -- --nocapture` passes and prints win step, jumps and collected count per level (REQ-010).
- **TEST-003**: `cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\agent\Cargo.toml` passes; the MCP catalog count is unchanged and `sim_load_scene` accepts a scene with the new fields.
- **TEST-004**: `cargo +1.99.1-x86_64-pc-windows-msvc test --locked` (root) passes, including TASK-009, TASK-012 and TASK-013 tests.
- **TEST-005**: `flex-scene validate` passes for both new levels and `validate-campaign schemas\examples\campaign-2\campaign.json` exits 0.
- **TEST-006**: `cargo +1.99.1-x86_64-pc-windows-msvc clippy --locked --all-targets -- -D warnings` passes for each modified workspace.
- **TEST-007**: Live Vulkan run (TASK-017): both levels completed by keyboard; the camera follows inside its dead zone, stops at level bounds and snaps on reset; the gated goal does not win with a star missing; the title shows collected counts.

## 7. Risks & Assumptions

- **RISK-001**: The swept test uses the straight segment between consecutive observed centers, not the true path within the step; a bounce inside one step could be missed or reported slightly early. Mitigation: at 60 Hz the error is under one step of travel; record any live case in TASK-017.
- **RISK-002**: Long levels add platforms and may cost frame time. Mitigation: levels stay under 40 static boxes; record frame time in TASK-017 if it drops below 60 Hz.
- **RISK-003**: Changing `camera_matrix`'s signature touches frame capture and shading paths. Mitigation: existing call sites pass focus 0.0 and the existing render test plus an unchanged first-campaign capture check no visual change.
- **RISK-004**: A dead-zone camera with no smoothing may feel abrupt at bounds. Mitigation: TASK-017 records it; smoothing is a follow-up, not part of this plan.
- **ASSUMPTION-001**: Horizontal follow is enough; levels keep their vertical extent within the fixed view (about 8 m).
- **ASSUMPTION-002**: Two levels are enough to exercise the new features; more levels are content work, not engine work.
- **ASSUMPTION-003**: Collectibles have no score value beyond counting; the title HUD is still acceptable for the prototype.

## 8. Related Specifications / Further Reading

- [First game prototype plan](feature-game-prototype-1.md)
- [Foundation plan](architecture-engine-foundation-1.md)
- [Scene crate README and measured limits](../crates/scene/README.md)
- [Agentic needs](../docs/agentic.md)
- [ADR 0002: 3D world with lateral view](../docs/adr/0002-mundo-3d-lateral.md)
- [Milestone album](../docs/album/README.md)
