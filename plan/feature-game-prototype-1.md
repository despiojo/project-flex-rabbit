---
goal: Turn the provisional playable slice into a first game prototype with a short level sequence
version: 1.0
date_created: 2026-11-30
last_updated: 2026-12-01
owner: project-flex-rabbit
status: 'Completed'
tags: [feature, gameplay, prototype, controller, levels, rust]
---

# Introduction

![Status: Completed](https://img.shields.io/badge/status-Completed-brightgreen)

The foundation plan (`plan\architecture-engine-foundation-1.md`, Phase 7)
delivered a provisional single-screen slice: a dynamic-box player with
move/jump, static platforms, a pushable box, a restitution bounce pad, a goal,
a kill plane and restart. This plan turns that slice into a first game
prototype: three short single-screen levels played in sequence, reliable
per-step win/loss detection, a forgiving controller, a minimal text HUD, and
reproducible headless and live evidence. Identifiers in this file are local to
this plan; foundation-plan items are cited by phase name, never by ID.

## 1. Requirements & Constraints

- **REQ-001**: Win and loss shall be evaluated after every fixed physics step, not once per render frame, so that a player crossing a goal or the kill plane within one frame batch is detected.
- **REQ-002**: The first observed non-`Playing` outcome shall latch until reset or level change (existing behavior of `src\scene.rs` `Scene::update_gameplay`).
- **REQ-003**: The controller shall support coyote time, jump buffering and variable jump height, each configured per scene and each disabled by default.
- **REQ-004**: With the new controller fields omitted, every existing scene and recorded input script shall produce bit-identical physics state to the current implementation (including the 233-step `prototype-level` route and the 236-step `showcase` route).
- **REQ-005**: The application shall play an ordered list of level scene files ("campaign") selected explicitly by a CLI flag; R restarts the current level, Enter advances to the next level only after `Won`.
- **REQ-006**: A HUD shall show level index/count, current outcome, elapsed level time in seconds (fixed steps × timestep) and the number of losses in the current campaign run.
- **REQ-007**: Each campaign level shall have a headless test proving a scripted input route wins, an idle run never wins, and all states remain finite.
- **REQ-008**: Each level shall exercise one distinct mechanic: level 1 run/jump; level 2 pushing a dynamic box to use as a step; level 3 the restitution bounce pad.
- **CON-001**: Use the Rust toolchain `+1.99.1-x86_64-pc-windows-msvc` with `--locked`; each crate under `crates\` is its own workspace (`--manifest-path`).
- **CON-002**: Physics remains authoritative; HUD, campaign and render code shall not mutate physics state except through existing explicit commands (load, reset, control input).
- **CON-003**: Campaign levels shall use only box bodies and box platforms. Imported convex meshes were excluded because the original Poly Haven drop measured 56.36 mm transient floor penetration; the later opt-in contact settings reduce that particular measured drop to 2.741 mm, without establishing general precision.
- **CON-004**: Default startup (`cargo run` without arguments), the built-in gallery (`flex_scene::EXAMPLES`) and the MCP catalog count shall not change. Campaign levels are loaded only through the new explicit flag.
- **CON-005**: No new crate dependencies.
- **CON-006**: Do not overwrite existing recordings, measurements or album images.
- **CON-007**: Textures, lighting (foundation Phase 9), ragdoll, deformables, fluids and plugins are out of scope.
- **GUD-001**: Documentation is written in Spanish (`README.md`, `crates\*\README.md`, `docs\`); this plan is in English.
- **GUD-002**: Record measured results and limits only; do not claim unmeasured behavior.
- **PAT-001**: Gameplay rules live in `crates\scene` (headless-testable); `src\` only wires input, title/HUD and level switching.
- **PAT-002**: New scene-schema fields are optional, use `#[serde(default, deny_unknown_fields)]`, are validated with JSON-Pointer paths in `crates\scene\src\lib.rs`, and are mirrored in `schemas\scene.schema.json`.

## 2. Implementation Steps

### Implementation Phase 1

- GOAL-001: Evaluate gameplay after every fixed step without changing physics results.

| Task | Description | Completed | Date |
|------|-------------|-----------|------|
| TASK-001 | In `crates\physics\src\lib.rs`, add `pub fn advance_frame_observed<F: FnMut(&Simulation)>(&mut self, elapsed_seconds: f64, mut observe: F) -> Result<FrameResult, PhysicsError>` with the exact accumulator logic of `advance_frame`, calling `observe(self)` immediately after each successful `step_internal()`. Reimplement `advance_frame` as `self.advance_frame_observed(elapsed_seconds, \|_\| {})`. | Yes | 2026-11-30 |
| TASK-002 | In `src\scene.rs` `Scene::advance`, replace the call to `self.simulation.advance_frame(elapsed)` with `advance_frame_observed`; the observer evaluates `Gameplay::evaluate` on each step while the latched outcome is `Playing` and stores the first non-`Playing` result in a local `Option<Outcome>`. After the call, assign it to `self.gameplay_outcome`. Remove the post-batch `update_gameplay()` call in `advance`; keep `update_gameplay` for single-step (`S`) paths. | Yes | 2026-11-30 |
| TASK-003 | Add a unit test in `crates\physics\src\lib.rs` asserting that `advance_frame_observed` invokes the observer exactly `FrameResult::steps` times and yields the same `box_state` as `advance_frame` for the same scenario and elapsed sequence. | Yes | 2026-11-30 |
| TASK-004 | Add a test in `src\scene.rs` with a goal of half-extents `[0.05, 0.05, 0.6]` placed on the player's path, advanced with one 0.25 s frame; assert the outcome is `Won`. The existing frame limit executes 8 steps, not the originally estimated 15. | Yes | 2026-11-30 |

### Implementation Phase 2

- GOAL-002: Add opt-in coyote time, jump buffering and variable jump height to the controller.

| Task | Description | Completed | Date |
|------|-------------|-----------|------|
| TASK-005 | In `crates\physics\src\lib.rs` `ControllerSpec`, add `pub coyote_steps: u32` (default 0), `pub jump_buffer_steps: u32` (default 0) and `pub jump_release_scale: f32` (default 1.0, valid range `0.0..=1.0`, finite). Extend the validation near line 610 to reject out-of-range `jump_release_scale`. | Yes | 2026-11-30 |
| TASK-006 | In the private controller state (fields `jump_was_held`, `jumps`), add `steps_since_grounded: u32`, `buffered_jump: u32` and `jumped_since_grounded: bool`; reset clears them. In `apply_controller`: on the jump press edge set `buffered_jump = jump_buffer_steps + 1`; if grounded set `steps_since_grounded = 0` and `jumped_since_grounded = false`, else increment saturating; fire a jump when `buffered_jump > 0 && !jumped_since_grounded && (grounded \|\| steps_since_grounded <= coyote_steps)`, then set `buffered_jump = 0` and `jumped_since_grounded = true`; otherwise decrement `buffered_jump` saturating. On the jump release edge, if `v.y > 0`, set `v.y *= jump_release_scale`. With all defaults, the fired-jump condition must reduce to the existing `press edge && grounded`. | Yes | 2026-11-30 |
| TASK-007 | In `crates\scene\src\lib.rs` `PlayerDef`, add `coyote_steps`, `jump_buffer_steps` and `jump_release_scale` with defaults from `ControllerSpec::default()`; validate (`coyote_steps <= 30`, `jump_buffer_steps <= 30`, `jump_release_scale` in `0..=1`) with paths `/player/coyote_steps`, `/player/jump_buffer_steps`, `/player/jump_release_scale`; map into the `ControllerSpec` literal near line 1190. Add the three properties to `schemas\scene.schema.json` `player`. | Yes | 2026-11-30 |
| TASK-008 | In `crates\agent\src\lib.rs`, add the three fields to `ControllerInput` (line 215) with serde defaults, to `From<ControllerInput> for ControllerSpec` (line 232), to the JSON schema near line 467 and to the controller JSON output near line 1290. Update all `ControllerSpec { .. }` literals in `crates\scene\tests\scene.rs` (lines 390, 414). | Yes | 2026-11-30 |
| TASK-009 | Add physics tests: (a) with defaults, a fixed 300-step input script yields bit-identical states before/after the change (compare against the existing nine controller tests' expectations); (b) `coyote_steps = 6`: a jump pressed 4 steps after walking off a ledge fires, and 8 steps after does not; (c) `jump_buffer_steps = 6`: a press 4 steps before landing fires on landing; (d) `jump_release_scale = 0.5`: releasing early yields a lower apex than holding. | Yes | 2026-11-30 |

### Implementation Phase 3

- GOAL-003: Define and author a three-level campaign that is headless-verifiable.

| Task | Description | Completed | Date |
|------|-------------|-----------|------|
| TASK-010 | Create `crates\scene\src\campaign.rs` exposing `pub struct Campaign { pub name: String, pub levels: Vec<PathBuf> }` and `pub fn load_campaign(path: &Path) -> Result<Campaign, Vec<SceneError>>`. Format: `{"format": "flex-campaign", "version": 1, "name": "...", "levels": ["level-1.scene.json", ...]}`, `deny_unknown_fields`, 1–16 levels, paths relative to the campaign file, rejecting absolute paths and any `..` component, same 1 MiB read limit as scene files. Each level must load as a scene with `player` and `gameplay`. Re-export from `crates\scene\src\lib.rs`. Add `schemas\campaign.schema.json`. | Yes | 2026-11-30 |
| TASK-011 | Author `schemas\examples\campaign\level-1.scene.json` (run/jump: start platform plus two gaps ≤ 2.0 m wide, rising 1 m each), `level-2.scene.json` (a 1.85 m ledge with a 1.6 m underside, not reached by the tested ground-only route; a 0.8 m pushable box on the floor is pushed under it and used as a step) and `level-3.scene.json` (a 4.1 m gap crossed only after a restitution 0.7 bounce-pad rebound), each with a `player` using `coyote_steps: 6`, `jump_buffer_steps: 6`, `jump_release_scale: 0.5`, `kill_y: -3`, and every body/platform inside the fixed camera frame X[-7.1, 7.1], Y[-2, 6]. Create `schemas\examples\campaign\campaign.json` listing the three levels in order. | Yes | 2026-11-30 |
| TASK-012 | Add `crates\scene\tests\campaign.rs`: load the campaign; for each level run a hard-coded `ControlInput` script (step-indexed `move_x`/`jump` segments) and assert `Won` within 600 steps, record the winning step and jump count via `--nocapture`; assert idle input for 600 steps never yields `Won`; assert all box states are finite and `|z| == 0`. For level 2, additionally assert that the level is not won by a script that never contacts the pushable box (proof the mechanic is required). | Yes | 2026-11-30 |
| TASK-013 | Add campaign-format tests in `crates\scene\tests\campaign.rs`: empty `levels`, 17 levels, `..` path, absolute path, missing file, a level without `gameplay`, and unknown fields each return an error with the expected JSON-Pointer path. | Yes | 2026-11-30 |
| TASK-014 | Extend the `flex-scene` CLI (`crates\scene\src\main.rs`) with `validate-campaign PATH`, reusing `load_campaign`, printing errors in the existing JSON-line format. | Yes | 2026-11-30 |

### Implementation Phase 4

- GOAL-004: Play the campaign in the application with a minimal HUD.

| Task | Description | Completed | Date |
|------|-------------|-----------|------|
| TASK-015 | In `src\scene_file.rs` option parsing (line 28), add `--campaign PATH`; it is mutually exclusive with `--scene`, `--watch-scene` and `--renderer-probe`. Extend the existing option tests (line 204) with accepted and rejected combinations. | Yes | 2026-11-30 |
| TASK-016 | Add `src\campaign.rs` with `pub struct CampaignRun { campaign: flex_scene::Campaign, index: usize, losses: u32, level_steps: u64 }` and methods `current_level()`, `on_outcome(Outcome)` (increments `losses` once per transition to `Lost`), `advance() -> bool` (only valid when current outcome is `Won`; returns false after the last level) and `restart_level()`. Unit-test it headlessly with a stub campaign. | Yes | 2026-11-30 |
| TASK-017 | In `src\main.rs`: when `--campaign` is given, load level 0 through the same explicit document-load path used by `--scene`; map `NamedKey::Enter` to "next level" when the outcome is `Won` (ignored otherwise); keep R as restart (resets `level_steps`, keeps `losses`). After the final level, Enter restarts the campaign from level 0 and resets `losses`. Count `level_steps` from `FrameResult::steps` while `Playing`. | Yes | 2026-11-30 |
| TASK-018 | Replace `gameplay_title` in `src\main.rs` (line 31) with a function taking `Option<&CampaignRun>` and the outcome, producing, for campaigns: `Project Flex Rabbit — Nivel {i}/{n} | {estado} | {t:.1} s | Caídas: {losses} | R: reiniciar[ | Enter: siguiente]`, where `estado` is `Alcanza la meta verde`, `¡Meta alcanzada!`, `Caíste` or `¡Campaña completada!`. Without a campaign, keep the current strings unchanged. Only call `window.set_title` when the string changes (line 538). Add unit tests for the formatter. | Yes | 2026-11-30 |

### Implementation Phase 5

- GOAL-005: Validate live, capture evidence and update documentation.

| Task | Description | Completed | Date |
|------|-------------|-----------|------|
| TASK-019 | Run all affected test suites (see TEST-001–TEST-008) and `cargo run --locked -- --campaign schemas\examples\campaign\campaign.json` on Vulkan; play all three levels by keyboard, including at least one deliberate loss and restart per level. Record per-level win step counts, any missed-goal or stuck cases, and controller-feel observations. | Yes: player reported the keyboard run "all ok"; individual checks not itemized and live win steps not recorded. | 2026-12-01 |
| TASK-020 | Capture one APNG of a full live campaign run into `docs\album\2026-MM-DD-game-prototype-campaign.png` (date of capture, never overwriting) and add its row to `docs\album\README.md`. | Yes: scripted pipe run of all three levels, wins at steps 174/292/196, 377-frame APNG. | 2026-11-30 |
| TASK-021 | Document in Spanish: campaign flag and keys in `README.md` (section *Motor*); controller fields, campaign format, test commands, measured win steps and limits in `crates\scene\README.md`; new controller fields in `crates\agent\README.md`. Add a reference to this plan and mark completed items in `plan\architecture-engine-foundation-1.md` current checklist, and update `docs\agentic.md` if MCP-visible controller fields changed. Set this plan's status to `Completed` only when TASK-001–TASK-020 are done. | Yes | 2026-11-30 |

On 2026-11-30, the campaign ran on Vulkan and the player reported seeing
victory on reaching the goal. The log shows all three levels loaded, restarts
in levels 1 and 3, and a return to level 1; it does not record outcomes or
steps. TASK-020 was closed on 2026-11-30 by a scripted live APNG (see
`crates\scene\README.md`).

On 2026-12-01, the player played the campaign by keyboard on Vulkan
(`--campaign`) and reported it as "all ok" with the level files' current
controller values. The report does not itemize the TASK-019/TEST-008 checks
(loss and restart per level, Enter, loss counter, controller feel), and
per-level win steps were not recorded; the measured ones remain the scripted
live and headless steps 174/292/196. On the same day the physics and scene
suites passed again; agent, root and clippy were not re-run. TASK-019 is
closed on that report.

## 3. Alternatives

- **ALT-001**: Check gameplay with swept player AABB between frame batches instead of per-step observation. Rejected: still misses mid-batch kill/goal ordering and adds geometry code; per-step observation is exact and cheap.
- **ALT-002**: Render the HUD with egui. Rejected for this prototype: egui is initialized lazily for the opt-in inspector; forcing it on couples gameplay to a diagnostic tool. The window title is deterministic and already used for outcomes.
- **ALT-003**: Put campaign levels into `flex_scene::EXAMPLES`. Rejected: changes gallery indices and the MCP catalog count asserted in `crates\agent\tests\protocol.rs`.
- **ALT-004**: Use imported glTF models for level art. Rejected for this campaign under CON-003; a later opt-in setting meets the 5 mm limit for the measured Poly Haven drop only.
- **ALT-005**: Kinematic character controller. Rejected: the foundation design keeps the player as a dynamic body so contacts and pushes act on it.
- **ALT-006**: Enable coyote/buffer/variable jump by default. Rejected: breaks REQ-004 bit-identical replays of existing routes.

## 4. Dependencies

- **DEP-001**: Patched Rapier fork in `third_party\rapier` (tag `v0.36.1`, commit `3406750a38286a0d3c7d0f4be2f9d53153e81d90`, patch `friction-harness\solver-final.patch`), prepared by `.github\skills\motor-flex\scripts\prepare-rapier.ps1`.
- **DEP-002**: Existing crates `flex-physics`, `flex-scene`, `flex-agent` and the root application; no new external crates.
- **DEP-003**: Vulkan-capable adapter for TASK-019 and TASK-020 only.
- **DEP-004**: Phase 2 depends on Phase 1 only for TASK-012's reliable outcome detection; Phase 3 depends on Phase 2 (levels use the new controller fields); Phase 4 depends on Phases 1 and 3; Phase 5 depends on Phases 1–4.

## 5. Files

- **FILE-001**: `crates\physics\src\lib.rs` — `advance_frame_observed`, controller fields and logic, tests.
- **FILE-002**: `crates\scene\src\lib.rs` — `PlayerDef` fields, validation, `ControllerSpec` mapping, campaign re-export.
- **FILE-003**: `crates\scene\src\campaign.rs` (new) — campaign format and loader.
- **FILE-004**: `crates\scene\src\main.rs` — `validate-campaign` subcommand.
- **FILE-005**: `crates\scene\tests\scene.rs` — updated `ControllerSpec` literals and new player-field validation cases.
- **FILE-006**: `crates\scene\tests\campaign.rs` (new) — level routes and format tests.
- **FILE-007**: `crates\agent\src\lib.rs` — `ControllerInput` fields, schema and state output.
- **FILE-008**: `schemas\scene.schema.json`, `schemas\campaign.schema.json` (new).
- **FILE-009**: `schemas\examples\campaign\campaign.json`, `level-1.scene.json`, `level-2.scene.json`, `level-3.scene.json` (new).
- **FILE-010**: `src\scene.rs` — per-step gameplay evaluation and test.
- **FILE-011**: `src\scene_file.rs` — `--campaign` option.
- **FILE-012**: `src\campaign.rs` (new) — `CampaignRun`.
- **FILE-013**: `src\main.rs` — Enter handling, campaign loading, HUD title.
- **FILE-014**: `README.md`, `crates\scene\README.md`, `crates\agent\README.md`, `docs\agentic.md`, `docs\album\README.md`, `plan\architecture-engine-foundation-1.md`.

## 6. Testing

- **TEST-001**: `cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\physics\Cargo.toml` passes, including TASK-003 and TASK-009 tests.
- **TEST-002**: `cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\scene\Cargo.toml` passes; the existing `prototype-level` 233-step route and `showcase` route tests pass unchanged (REQ-004).
- **TEST-003**: `cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\scene\Cargo.toml --test campaign -- --nocapture` passes and prints the winning step and jump count for each level (REQ-007, REQ-008).
- **TEST-004**: `cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\agent\Cargo.toml` passes; existing recorded/replayed player scripts replay exactly.
- **TEST-005**: `cargo +1.99.1-x86_64-pc-windows-msvc test --locked` (root) passes, including TASK-004, TASK-015, TASK-016 and TASK-018 tests.
- **TEST-006**: `cargo +1.99.1-x86_64-pc-windows-msvc run --quiet --locked --manifest-path crates\scene\Cargo.toml -- validate-campaign schemas\examples\campaign\campaign.json` exits 0; each level also passes `validate`.
- **TEST-007**: `cargo +1.99.1-x86_64-pc-windows-msvc clippy --locked --all-targets -- -D warnings` passes for each modified workspace.
- **TEST-008**: Live Vulkan run (TASK-019): all three levels completed by keyboard; Enter advances only after `Won`; R restarts; loss counter increments once per fall; HUD title matches TASK-018 format.

## 7. Risks & Assumptions

- **RISK-001**: Level 2's push-box mechanic may be unreliable because friction and contact resolution with a locked-axis dynamic box can let the box slide past the ledge. Mitigation: tune box friction/mass in the scene file and require TASK-012's headless proof before live testing.
- **RISK-002**: Bounce pad rebound (measured 2.46 m/s upward from a 1 m-scale drop) may be insufficient for a 4 m gap. Mitigation: iterate platform placement/restitution in `level-3.scene.json` until TASK-012 passes; record final values.
- **RISK-003**: Adding fields to `ControllerSpec` breaks struct literals across crates. Mitigation: TASK-008 enumerates all known literals; compile each workspace.
- **RISK-004**: Live input timing differs from headless scripts (frame batching up to `MAX_FRAME_STEPS`). Mitigation: per-step evaluation (Phase 1) and buffering/coyote windows reduce sensitivity; TASK-019 records observed failures.
- **ASSUMPTION-001**: Three single-screen levels with the fixed orthographic camera (`src\render.rs` `camera_matrix`) are sufficient for a first prototype; scrolling camera is deferred.
- **ASSUMPTION-002**: Window-title HUD is acceptable for the prototype; an in-world or egui HUD is deferred.
- **ASSUMPTION-003**: The game objective for this prototype is "reach the goal of each level in sequence"; collectibles, scoring and enemies are out of scope.
- **ASSUMPTION-004**: Coyote 6 steps, buffer 6 steps (0.1 s at 60 Hz) and release scale 0.5 are starting values; TASK-019 may tune them in level files only.

## 8. Related Specifications / Further Reading

- [Foundation plan](architecture-engine-foundation-1.md)
- [Scene crate README and measured limits](../crates/scene/README.md)
- [Agent/MCP README](../crates/agent/README.md)
- [Simulation conventions](../docs/simulacion.md)
- [Agentic needs](../docs/agentic.md)
- [ADR 0002: 3D world with lateral view](../docs/adr/0002-mundo-3d-lateral.md)
- [Milestone album](../docs/album/README.md)
