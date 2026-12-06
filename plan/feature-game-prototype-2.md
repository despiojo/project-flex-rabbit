---
goal: Ability-based progression with a reactive blob player, plus an isolated spring-cluster blob experiment
version: 2.0
date_created: 2026-12-01
last_updated: 2026-12-06
owner: project-flex-rabbit
status: 'In progress'
tags: [feature, gameplay, prototype, progression, abilities, blob, camera, experiment, rust]
---

# Introduction

![Status: In progress](https://img.shields.io/badge/status-In%20progress-yellow)

The [first game prototype plan](feature-game-prototype-1.md) delivered three
single-screen levels, per-step win/loss detection, an opt-in forgiving
controller and a window-title HUD. The goal of this second prototype is
**progression through abilities** and **a reactive player character that
blends with the physics and the environment**, imagined as a semi-fluid blob.

The approach chosen with the owner on 2026-12-01 is:

- **Approach A (built in this plan):** the player keeps one dynamic rigid
  body as its physical core. Abilities picked up in levels really change that
  body's physics (collider size, mass, wall adhesion). A soft blob body is
  drawn around the core and squashes, stretches and wobbles from physics state
  (velocity changes, landings, wall contact) without ever mutating it.
- **Approach B (experiment only):** an isolated, throwaway spring-cluster blob
  (a ring of small Rapier bodies joined by springs around a core) measures
  whether a physically deforming player is stable and controllable enough to
  replace A's core later. Its result is recorded; it is not integrated.

To support progression, levels grow longer than one screen (horizontal camera
follow) and ability pickups use swept trigger detection so they cannot be
skipped at speed. A second, opt-in campaign of three levels teaches one ability
each and requires earlier ones later. The first campaign and every existing
scene keep their current behavior. Identifiers in this file are local to this
plan.

## 1. Requirements & Constraints

- **REQ-001**: Abilities: `squeeze` (while held, the player's collider shrinks to a lower, wider profile to pass low gaps; it only expands back when there is room), `stick` (when airborne and pressing toward a wall, the player clings: downward speed is capped to a slow slide, and jump pushes off the wall), and `heavy` (while held, the player's mass is multiplied so it can push heavy boxes and is barely moved by them).
- **REQ-002**: Abilities are applied by the physics controller at the start of each fixed step from the current ability set and control input, so they are deterministic and replay exactly from recorded input scripts.
- **REQ-003**: With no abilities granted and the new input fields false, every existing scene and recorded input script produces bit-identical physics state (including the first campaign's win steps 174/292/196, the 233-step `prototype-level` route and the 236-step `showcase` route).
- **REQ-004**: A scene may declare ability pickups. A pickup is collected the first time the player enters it and grants its ability immediately. Collecting never mutates physics directly; the granted ability is applied through the explicit ability command (REQ-002).
- **REQ-005**: In a campaign, abilities persist across levels. Restarting a level restores the abilities held when the level started. Restarting the campaign clears them. A scene may declare `start_abilities` so a level can be loaded and tested on its own.
- **REQ-006**: A scene may opt into swept trigger detection: a trigger (goal or pickup) is entered when the player's axis-aligned box, moving in a straight line from its center at the previous gameplay observation to its current center, overlaps the trigger box at any point of that step. Without it, outcomes are evaluated exactly as today.
- **REQ-007**: When the goal and the kill plane are both reached during the same step under swept detection, the earlier entry wins; on a tie, `Lost` wins (existing precedence).
- **REQ-008**: The player may be drawn as a blob: a smooth closed mesh around the physical core whose shape follows render-only state driven by the core's velocity, acceleration, support/wall contacts and active abilities. The blob never changes physics, and its state is deterministic for a given sequence of physics states and rendered frames.
- **REQ-009**: A scene may opt into a camera that follows the player horizontally with a dead zone and level bounds, computed from the rendered player pose only and snapped on load, reset and level change. Without it, the camera and existing renders are unchanged.
- **REQ-010**: The title HUD shows the abilities held and their keys.
- **REQ-011**: A second campaign of three levels: level 1 grants `squeeze`, level 2 grants `stick`, level 3 grants `heavy`; each level needs its new ability to reach the goal, and levels 2 and 3 also need earlier abilities. Each level has headless tests proving a scripted route wins, an idle run never wins, the goal is unreachable without the required abilities, and all states stay finite.
- **REQ-012**: The B experiment answers, with measurements: does a spring-cluster blob stay stable (finite, no quarantine, bounded stretch) for 3,600 steps under player-like forcing; can it be driven left/right and made to jump; can it pass through a gap narrower than its rest width; and what does it cost per step.
- **CON-001**: Use the Rust toolchain `+1.99.1-x86_64-pc-windows-msvc` with `--locked`; each crate under `crates\` is its own workspace (`--manifest-path`).
- **CON-002**: Physics remains authoritative. Gameplay, pickups, camera, blob rendering and HUD read physics state; they change it only through explicit commands (control input, ability set, load, reset).
- **CON-003**: No new crate dependencies in existing crates. The B experiment is a new isolated crate depending only on the local Rapier fork, like the deformables and fluids experiments.
- **CON-004**: Default startup, the built-in gallery (`flex_scene::EXAMPLES`), the MCP catalog count and the first campaign (`schemas\examples\campaign\`) shall not change. The second campaign is loaded only with `--campaign`.
- **CON-005**: Do not overwrite existing recordings, measurements or album images.
- **CON-006**: Out of scope: enemies, an on-screen (in-world or egui) HUD, vertical camera follow, scores, saving progress, sound, integrating the B experiment into the engine.
- **CON-007**: Campaign levels use only box bodies and box platforms (same reason as the first plan's CON-003); the blob is a render mesh, not a collider.
- **GUD-001**: Documentation is written in Spanish (`README.md`, `crates\*\README.md`, `docs\`); this plan is in English.
- **GUD-002**: Record measured results and limits only; do not claim unmeasured behavior.
- **PAT-001**: Ability mechanics live in `crates\physics` (controller); pickup and progression rules live in `crates\scene`; both are testable headless. `src\` wires input, camera, blob rendering, HUD and level switching.
- **PAT-002**: New scene-schema fields are optional, use `#[serde(default, deny_unknown_fields)]`, are validated with JSON-Pointer paths in `crates\scene\src\lib.rs`, and are mirrored in `schemas\scene.schema.json`. `sim_load_scene` accepts them through the same parser; MCP does not evaluate gameplay.

## 2. Implementation Steps

### Implementation Phase 1

- GOAL-001: Abilities in the physics controller.

| Task | Description | Completed | Date |
|------|-------------|-----------|------|
| TASK-001 | In `crates\physics\src\lib.rs`, add `pub struct Abilities { pub squeeze: bool, pub stick: bool, pub heavy: bool }` (default all false), `Simulation::set_abilities(Abilities)` / `abilities()` (explicit command; error without a controller), and to `ControlInput` add `squeeze: bool` and `heavy: bool` (default false). `reset` keeps the ability set and clears input, like other explicit settings. Add ability tuning to `ControllerSpec` with validated defaults: `squeeze_height_scale` (0.5, `0.2..=1.0`), `squeeze_width_scale` (1.3, `1.0..=2.0`), `wall_normal_min_x` (0.7), `wall_slide_speed` (1.0 m/s), `wall_jump_speed_x` (4.0 m/s), `heavy_mass_scale` (4.0, `1.0..=20.0`). | Yes | 2026-12-01 |
| TASK-002 | Squeeze: add a private collider-resize path that swaps the player's cuboid half-extents keeping the bottom face at the same height, preserving velocity. When `squeeze` input is held and the ability is granted, shrink; when released, expand only if a shape-cast/intersection query of the full-size box at the target pose finds no static or dynamic overlap, otherwise stay squeezed and retry each step. Expose `ControllerState::squeezed`. | Yes | 2026-12-01 |
| TASK-003 | Stick: extend contact inspection (next to `is_grounded`) with wall detection: a contact whose normal toward the player has `|x| >= wall_normal_min_x` and separation within `GROUND_CONTACT_TOLERANCE`. When airborne, the ability is granted and `move_x` pushes into the wall, cap downward velocity at `-wall_slide_speed`; a jump press edge (or buffered jump) while clinging sets `v.x = -sign(wall) * wall_jump_speed_x` and `v.y = jump_speed`, counts as a jump, and resets coyote state. Expose `ControllerState::clinging`. | Yes | 2026-12-01 |
| TASK-004 | Heavy: add a private mass setter (Rapier additional mass or density change) applied when `heavy` input is held and the ability is granted, restored on release. Expose `ControllerState::heavy`. Document the measured effect on pushing a 4 kg box in the crate README. | Yes | 2026-12-01 |
| TASK-005 | Physics tests: (a) with no abilities and default input, the existing 300-step regression route and the nine controller tests are bit-identical; (b) squeeze passes under a 0.6 m-high gap that blocks the unsqueezed player, and stays squeezed while under it after release; (c) stick: falling along a wall with `move_x` toward it caps vertical speed at `-wall_slide_speed`, and a jump from the wall moves away from it and upward; without the ability it falls freely; (d) heavy: the same push moves a 4 kg box farther with heavy held than without, and a box dropped on the heavy player displaces it less; (e) granting an ability whose input is not held changes nothing. | Yes | 2026-12-01 |
| TASK-006 | Wire through: `crates\scene\src\lib.rs` `PlayerDef` gets the tuning fields (validated with `/player/...` paths) and an optional `start_abilities: ["squeeze", "stick", "heavy"]`; mirror in `schemas\scene.schema.json`. `crates\agent\src\lib.rs`: `ControllerInput` and its JSON schema/output get the tuning fields; the control tool accepts `squeeze`/`heavy`; add a `sim_set_abilities` tool, and include `abilities`, `squeezed`, `clinging` and `heavy` in controller state output. Update `ControllerSpec { .. }` literals in tests. | Yes | 2026-12-01 |

### Implementation Phase 2

- GOAL-002: Swept triggers, ability pickups and progression.

| Task | Description | Completed | Date |
|------|-------------|-----------|------|
| TASK-007 | In `crates\scene\src\lib.rs`, add `pub enum Detection { Center, SweptBounds }` (serde `center` / `swept_bounds`, default `Center`) as an optional `gameplay.detection`, and a pure `swept_entry(prev, curr, player_half, trigger) -> Option<f32>` returning the earliest entry fraction in `0.0..=1.0` (slab test of the center segment against the trigger expanded by the player's current half-extents; `Some(0.0)` when already overlapping). Unit-test: stationary inside/outside, a 30 m/s pass through a 0.1 m trigger within one step, a grazing segment, a zero-length segment. | Yes: TEST-002 passed on Windows (32 scene tests) after fixing the stationary-axis boundary tolerance and the schema test document | 2026-12-06 |
| TASK-008 | Add `gameplay.pickups: [{ id, ability, center, half_extents }]` (at most 16, unique ids, known ability names, positive half-extents; paths `/gameplay/pickups/{i}/...`). Add `pub struct GameplayState { outcome, collected: Vec<bool>, last_center }` with `new(&Gameplay, &Simulation)`, `observe(&mut self, &Gameplay, &Simulation) -> Vec<Ability>` (returns abilities granted this step), `outcome()`, `collected()`, `reset(&Simulation)`. Under `Center` the outcome reproduces `Gameplay::evaluate` exactly; under `SweptBounds` it sweeps from `last_center` (not `BoxState::previous_pose`, which `single_step` overwrites), applies REQ-007 ordering and stores the current center. Pickups are checked before the goal. | Yes: TEST-002/TEST-005 passed on Windows on 2026-12-06 (physics 60, scene 36, agent 75, root 70 tests) | 2026-12-06 |
| TASK-009 | In `src\scene.rs`, hold `Option<GameplayState>`; every path that advances physics calls `observe` once per fixed step (the `advance_frame_observed` observer, the single-step `S` path and any multi-step pipe/MCP path) and applies granted abilities with `set_abilities` before the next step. Reset and load recreate the state and apply `start_abilities` (or the campaign's held set). Draw uncollected pickups as outlines colored by ability. Test that N single steps and one N-step advance yield the same outcome, collected set and abilities. | Yes: TEST-002/TEST-005 passed on Windows on 2026-12-06 (physics 60, scene 36, agent 75, root 70 tests) | 2026-12-06 |
| TASK-010 | In `src\campaign.rs`, `CampaignRun` keeps `abilities` (held across levels) and `abilities_at_level_start`; `restart_level` restores the latter, `advance` keeps the current set, campaign restart clears it. In `src\input.rs`, map ArrowDown/C to `squeeze` and LeftShift/X to `heavy` (S stays single-step). In `src\main.rs` `gameplay_title`, show held abilities with their keys. Extend the input, campaign and title tests. | Yes: TEST-002/TEST-005 passed on Windows on 2026-12-06 (physics 60, scene 36, agent 75, root 70 tests) | 2026-12-06 |
| TASK-011 | Tests in `crates\scene`: the first campaign still wins at 174/292/196 with unchanged jump counts; a swept scene wins through a thin goal crossed in one step while the `center` version does not; goal/kill ordering in one step; pickups latch, grant once, reset clears them; validation errors use the expected paths. | Yes: TEST-002/TEST-005 passed on Windows on 2026-12-06 (physics 60, scene 36, agent 75, root 70 tests) | 2026-12-06 |

### Implementation Phase 3

- GOAL-003: The blob body (render-only).

| Task | Description | Completed | Date |
|------|-------------|-----------|------|
| TASK-012 | Add an optional `player.appearance: "box" | "blob"` (default `box`) in `crates\scene` and the schema. | Yes: scene 39 and root 81 tests passed on Windows; partial live capture on 2026-12-06 (candidate campaign-2 level 1), full acceptance pending | 2026-12-06 |
| TASK-013 | Add `src\blob.rs` with a procedural subdivided sphere (fixed vertex count, generated once) and `BlobVisual`, a render-side state advanced once per **fixed physics step** (not per frame) from the player's `BoxState` and `ControllerState`: a damped spring for squash/stretch along the velocity direction, an impact impulse on landing proportional to the vertical speed change, flattening against the support plane while grounded, flattening against the wall while clinging, a lower wider rest shape while squeezed, and a denser, darker look while heavy. Rendered vertices interpolate between the last two blob states with the same alpha as physics poses. Unit-test determinism (same state sequence gives identical vertices), rest shape at rest, bounded deformation under a 30 m/s impact, and the squeezed rest shape fitting the squeezed collider. | Yes: six blob tests pass, including the 30 m/s impact after applying its impulse after spring integration; landing squash and squeeze seen live in a partial capture, heavy and wall cling not yet checked live | 2026-12-06 |
| TASK-014 | In `src\render.rs`, draw the player with the blob mesh instead of its box when `appearance` is `blob`: a dynamic vertex buffer updated per frame (CPU deformation; mesh under ~1,000 vertices), using the existing lit shading. Other bodies are unchanged. The inspector and debug lines keep showing the physical collider outline when enabled. | Yes: 960 GPU vertices, render-only regression passes; partial album capture `docs\album\2026-12-06-task-012-014-blob-route.png` (binary `60476b1`, RTX 4090); keyboard play and full visual acceptance pending | 2026-12-06 |

### Implementation Phase 4

- GOAL-004: Opt-in horizontal camera follow.

| Task | Description | Completed | Date |
|------|-------------|-----------|------|
| TASK-015 | Add an optional top-level scene field `camera: { follow: bool, bounds_x: [min, max], dead_zone_x: f32 }` (`dead_zone_x` default 1.5, `0..=4`; `bounds_x` finite with `max > min`). `follow` requires a `player`. Validate under `/camera`; mirror in the schema; expose `Scene::camera()`. | Yes: scene 38 and root 74 tests passed on Windows on 2026-12-06; live view not yet checked | 2026-12-06 |
| TASK-016 | In `src\render.rs`, `camera_matrix` takes a focus X replacing the X of `CAMERA_EYE`/`CAMERA_TARGET`; the renderer keeps `camera_focus_x` (default 0.0) used by the main pass (create and resize), frame capture and the shading camera position. The frame-capture metadata in `src\main.rs` (`capture::CameraInfo`) reports the focused eye and target. Existing call sites pass 0.0. Extend `lateral_camera_preserves_aspect_axes_and_depth` (pure math). | Yes: scene 38 and root 74 tests passed on Windows on 2026-12-06; live view not yet checked | 2026-12-06 |
| TASK-017 | Add `src\camera.rs` with `CameraFollow { focus_x }`: `snap` and `update(player_x, dead_zone, bounds, half_width)` moving the focus only by the amount the player leaves the dead zone, clamped so the view stays within `bounds_x` (centered when the level is narrower than the view). Unit-test dead zone, both clamps and the narrow case. In `src\main.rs`, update it per rendered frame from the interpolated player pose and window aspect; snap on load, reset and level change. | Yes: scene 38 and root 74 tests passed on Windows on 2026-12-06; live view not yet checked | 2026-12-06 |

### Implementation Phase 5

- GOAL-005: The ability campaign.

| Task | Description | Completed | Date |
|------|-------------|-----------|------|
| TASK-018 | Author `schemas\examples\campaign-2\` with `campaign.json` and three levels, each at least 25 m long, with `detection: swept_bounds`, `camera.follow`, `appearance: blob` and the first campaign's controller values: level 1 grants `squeeze` early and ends behind a low tunnel; level 2 starts with `squeeze`, grants `stick` and needs a wall climb and a later squeeze; level 3 starts with both, grants `heavy` and needs pushing a heavy box onto a ledge as a step, plus a climb. Each level sets `start_abilities` to what earlier levels grant. Validate with `flex-scene validate` and `validate-campaign`. | Yes: `flex-scene validate` (three levels valid, 1/1/2 bodies) and `validate-campaign` (valid, 3 levels) passed on Windows on 2026-12-06; routes and results in `schemas\examples\campaign-2\README.md`; live keyboard play pending (TASK-023); per-level scripted live replays captured on 2026-12-06 (TASK-024) | 2026-12-06 |
| TASK-019 | Add `crates\scene\tests\campaign_2.rs`: per level, a hard-coded input route (including `squeeze`/`heavy` inputs) wins; an idle run never wins; the same route with the level's required ability removed from `start_abilities` and its pickup removed does not win; all states stay finite. Print win step, jumps and abilities with `--nocapture`. | Yes: passed on Windows on 2026-12-06 within the 42-test `crates\scene` suite (wins at steps 359/430/639 with 0/3/5 jumps; idle for 1,200 steps and every missing-ability control do not win); clippy `-D warnings`, rustfmt and diff check clean | 2026-12-06 |

### Implementation Phase 6

- GOAL-006: Isolated spring-cluster blob experiment (Approach B). Independent of Phases 1–5.

The independent experiment is published in [PR #40](https://github.com/despiojo/project-flex-rabbit/pull/40), but is not integrated
into this ability-campaign baseline. The rows below and TEST-008 remain
uncompleted here; documentation of Approach A must not imply a spring-based
player or import the experiment's measurements as engine acceptance.

| Task | Description | Completed | Date |
|------|-------------|-----------|------|
| TASK-020 | Create the isolated crate `crates\blob-experiment` (own workspace and `Cargo.lock`, depending only on `third_party\rapier\crates\rapier3d`, like `crates\deformables`). Build a 2D-plane blob: one core ball plus 8 and 12 rim balls (two variants), rim-to-core and rim-to-neighbor spring joints (Rapier `SpringJoint`), Z translation and all rotations locked as in the engine. Drive it with a horizontal force/velocity target on all bodies, a jump impulse when any rim ball has a support contact, and an optional "squeeze" that lowers spring rest lengths. | | |
| TASK-021 | Measure for each variant and two spring stiffnesses, over 3,600 steps at 60 Hz: finiteness and quarantine; maximum and mean rim stretch relative to rest; horizontal speed reached and stopping distance; jump apex; passing a gap 0.7× the rest width with and without squeeze; settling on a 0.5 m step edge (does it drape over it); wall-clock time per step. Fail the run on non-finite state. | | |
| TASK-022 | Export a `flex-trace` of the best variant's run so the existing `--trace PATH` view can replay it, capture it into the album (`docs\album\YYYY-MM-DD-blob-spring-cluster.png`, labelled as a replay), and record results, limits and a recommendation (replace A's core, keep A, or needs more work) in `crates\blob-experiment\README.md`. | | |

### Implementation Phase 7

- GOAL-007: Live validation, evidence and documentation.

| Task | Description | Completed | Date |
|------|-------------|-----------|------|
| TASK-023 | Run all affected test suites (TEST-001–TEST-007) and clippy. Play `--campaign schemas\examples\campaign-2\campaign.json` on Vulkan by keyboard: all three levels, at least one deliberate loss per level, and one attempt to pass each gate without its ability. Record win steps, ability feel (squeeze, stick, heavy), blob look (does it read as soft and reactive) and camera behavior, itemizing each check. | Partial: scene 42 tests and clippy `-D warnings`, root 81 tests and six live Vulkan tests passed. Root clippy reported pre-existing `chunks_exact` warnings in `src\render.rs` and `tests\live_capture.rs`; TEST-007 is not established for all modified workspaces. Keyboard acceptance and itemized TEST-009 checks remain pending; scripted per-level replays are not human acceptance | 2026-12-06 |
| TASK-024 | Capture one APNG of a scripted live run of the three levels over the pipe into `docs\album\YYYY-MM-DD-ability-campaign.png` (date of capture, never overwriting) and add its row to `docs\album\README.md`. | Yes: `docs\album\2026-12-06-ability-campaign.png` (718 frames, 640×360, 30 fps) is a lossless concatenation of three per-level scripted live replays captured over the pipe on 2026-12-06 with the exact `campaign_2.rs` routes (`docs\album\2026-12-06-campaign-2-level-{1,2,3}-route*.png`; states at steps 359/430/639 match headless, 0/3/5 jumps); framemd5 confirms every frame matches its source in order. It is a montage, not one continuous run with live level transitions; the album row says so | 2026-12-06 |
| TASK-025 | Document in Spanish: abilities and their tuning in `crates\physics` docs and `crates\scene\README.md` (with measured results and limits), `appearance`, pickups, `detection` and `camera` in `crates\scene\README.md`, the new MCP tool and fields in `crates\agent\README.md`, the second campaign and keys in `README.md` (section *Motor*); update `plan\architecture-engine-foundation-1.md` and `docs\agentic.md`. Set this plan's status to `Completed` only when TASK-001–TASK-024 are done. | Documented: contracts checked against the implementation at `b6f32067d1b72571bfaf5de6b368f88c317f956d`; existing measurements and album limitations retained. Status stays In progress: TASK-023/TEST-009, full TEST-007 and integration of independent TASK-020–022/TEST-008 remain unresolved | 2026-12-06 |

## 3. Alternatives

- **ALT-001**: Make the player a real soft body from `crates\deformables` now. Rejected: not integrated in the engine, never evaluated as a character, and the experiment records manifold penetration problems; it would turn the prototype into research.
- **ALT-002**: Build the spring-cluster blob (B) as the player directly. Rejected for now by the owner: ground detection, controller, camera and pickups would all need redesigning around many bodies before the progression loop exists. Phase 6 measures it so the decision can be revisited.
- **ALT-003**: Abilities as pure controller tweaks without physical effect (e.g. squeeze only as a visual). Rejected: the goal is a character that merges with the physics; squeeze and heavy change the collider and mass for real.
- **ALT-004**: Advance the blob's visual springs per rendered frame. Rejected: frame-rate dependent and not reproducible in captures; it advances per fixed step and is interpolated like poses.
- **ALT-005**: Make swept detection the default. Rejected: it changes when existing levels report `Won` (REQ-003).
- **ALT-006**: Pickups as Rapier sensor colliders. Rejected: they add colliders to the physics world and risk bit-identical replays; gameplay-side boxes keep physics untouched.
- **ALT-007**: An on-screen HUD (egui or text renderer). Rejected again: egui stays tied to the inspector and a text renderer adds a dependency.
- **ALT-008**: Extend the first campaign. Rejected: it would change its measured win steps and album evidence (CON-004).

## 4. Dependencies

- **DEP-001**: Patched Rapier fork in `third_party\rapier` (tag `v0.36.1`, commit `3406750a38286a0d3c7d0f4be2f9d53153e81d90`, patch `friction-harness\solver-final.patch`), prepared by `.github\skills\motor-flex\scripts\prepare-rapier.ps1`. The fork provides `SpringJoint` (`src\dynamics\joint\spring_joint.rs`) for Phase 6.
- **DEP-002**: The completed first game prototype plan: per-step observation (`advance_frame_observed`), controller options, campaign format, `--campaign`, `CampaignRun`, title HUD.
- **DEP-003**: Vulkan-capable adapter for TASK-014's visual check, TASK-022's capture, TASK-023 and TASK-024.
- **DEP-004**: Phase 2 depends on Phase 1 (abilities to grant). Phase 3 depends on Phase 1 (`squeezed`, `clinging`, `heavy` state). Phase 4 is independent. Phase 5 depends on Phases 1–4. Phase 6 is independent of all others. Phase 7 depends on Phases 1–5 (and records Phase 6's result).

## 5. Files

- **FILE-001**: `crates\physics\src\lib.rs` — `Abilities`, input fields, squeeze/stick/heavy, ability tuning, tests.
- **FILE-002**: `crates\scene\src\lib.rs` — player tuning, `start_abilities`, `appearance`, `Detection`, `swept_entry`, pickups, `GameplayState`, camera field, validation.
- **FILE-003**: `crates\scene\tests\campaign.rs` (regression), `crates\scene\tests\campaign_2.rs` (new).
- **FILE-004**: `crates\agent\src\lib.rs` — controller fields, `sim_set_abilities`, state output.
- **FILE-005**: `schemas\scene.schema.json`; `schemas\examples\campaign-2\campaign.json`, `level-1.scene.json`, `level-2.scene.json`, `level-3.scene.json` (new).
- **FILE-006**: `src\scene.rs` (gameplay state, ability application, pickup drawing), `src\campaign.rs` (ability persistence), `src\input.rs` (keys), `src\main.rs` (title HUD, camera wiring, capture metadata).
- **FILE-007**: `src\blob.rs` (new), `src\render.rs` (blob mesh, camera focus), `src\camera.rs` (new).
- **FILE-008**: `crates\blob-experiment\` (new isolated crate, README with results).
- **FILE-009**: `README.md`, `crates\scene\README.md`, `crates\agent\README.md`, `docs\agentic.md`, `docs\album\README.md`, `plan\architecture-engine-foundation-1.md`.

## 6. Testing

- **TEST-001**: `cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\physics\Cargo.toml` passes, including TASK-005 (bit-identical defaults, squeeze, stick, heavy).
- **TEST-002**: `cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\scene\Cargo.toml` passes, including the unchanged first-campaign win steps and TASK-007, TASK-011 tests.
- **TEST-003**: `cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\scene\Cargo.toml --test campaign_2 -- --nocapture` passes and prints win step, jumps and abilities per level (REQ-011).
- **TEST-004**: `cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\agent\Cargo.toml` passes; recorded player scripts replay exactly; the catalog count is unchanged; `sim_set_abilities` and the new state fields are covered.
- **TEST-005**: `cargo +1.99.1-x86_64-pc-windows-msvc test --locked` (root) passes, including TASK-009, TASK-010, TASK-013, TASK-016 and TASK-017 tests.
- **TEST-006**: `flex-scene validate` passes for the three new levels and `validate-campaign schemas\examples\campaign-2\campaign.json` exits 0.
- **TEST-007**: `cargo +1.99.1-x86_64-pc-windows-msvc clippy --locked --all-targets -- -D warnings` passes for each modified workspace.
- **TEST-008**: `cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\blob-experiment\Cargo.toml` and its `run --release` complete without non-finite state, printing the TASK-021 measurements.
- **TEST-009**: Live Vulkan run (TASK-023) with each check itemized: all three levels completed by keyboard; each gate blocks without its ability; restart restores abilities held at level start; the blob visibly squashes on landing, flattens on walls and changes when squeezed/heavy; the camera follows within its dead zone and stops at bounds.

## 7. Risks & Assumptions

- **RISK-001**: Resizing a collider while in contact can make Rapier push the player out violently. Mitigation: keep the bottom face fixed, expand only when the clearance query is empty, and test squeeze in and out under a gap in TASK-005.
- **RISK-002**: Wall contacts on box corners or platform edges can flicker between wall and ground. Mitigation: the `|x| >= 0.7` threshold, the existing contact tolerance, and TASK-023 records any flicker.
- **RISK-003**: Changing mass every press may disturb contact stacks (the heavy box tests, stacked boxes). Mitigation: change mass only on the press/release edge and measure push results in TASK-004/TASK-005.
- **RISK-004**: A blob mesh larger than the collider may visually clip into platforms or hide the collider's true extent, making gaps look wrong. Mitigation: the blob's rest shape is sized to the collider and flattens on support; the inspector can show the collider outline.
- **RISK-005**: The spring-cluster experiment may be unstable at 60 Hz with game-like forcing. Mitigation: that is a valid result; record it with the measured limits instead of tuning without bound.
- **RISK-006**: The swept test uses the straight segment between consecutive observed centers, not the true path within a step. Mitigation: under one step of travel at 60 Hz; record live cases in TASK-023.
- **ASSUMPTION-001**: Three abilities (squeeze, stick, heavy) are enough to prove ability-based progression; more abilities are follow-up content.
- **ASSUMPTION-002**: A render-only blob around a rigid core reads as "semi-fluid" well enough for this prototype; Phase 6 decides whether a physically deforming core is worth integrating later.
- **ASSUMPTION-003**: Horizontal camera follow is enough; levels keep their vertical extent within the fixed view (about 8 m).
- **ASSUMPTION-004**: Ability tuning defaults are starting values; TASK-023 may tune them in level files only.

## 8. Related Specifications / Further Reading

- [First game prototype plan](feature-game-prototype-1.md)
- [Foundation plan](architecture-engine-foundation-1.md)
- [Scene crate README and measured limits](../crates/scene/README.md)
- [Deformables experiment](../crates/deformables/README.md)
- [Fluids experiment](../crates/fluids/README.md)
- [Agentic needs](../docs/agentic.md)
- [ADR 0002: 3D world with lateral view](../docs/adr/0002-mundo-3d-lateral.md)
- [Milestone album](../docs/album/README.md)
