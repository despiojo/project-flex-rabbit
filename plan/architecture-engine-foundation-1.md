---
goal: Define the foundation plan for project-flex-rabbit
version: 1.0
date_created: 2026-11-28
last_updated: 2026-12-12
owner: project-flex-rabbit
status: 'In progress'
tags: [architecture, rust, windows, vulkan, rapier, physics, ragdoll]
---

# Introduction

![Status: In progress](https://img.shields.io/badge/status-In%20progress-yellow)

This plan tracks the architecture and validation of a Windows-first, custom 3D game engine in Rust. The rigid-body foundation, a provisional playable slice, Blender mesh import, and the headless implementation of a second ability-based prototype are implemented; visual acceptance remains pending.

### Current checklist — 2026-12-11

- [x] Provisional prototype with player, platforms, goal, restart and bounce pad; the updated route reaches the goal headlessly and replays exactly (TASK-027–032).
- [x] The first phase of the [game prototype plan](feature-game-prototype-1.md) evaluates and latches gameplay outcomes after each fixed step; it still samples the player center rather than sweeping between steps.
- [x] The second phase adds opt-in coyote time, jump buffering and variable jump height; default controller state remains bit-identical across the 300-step regression route.
- [x] The [first game prototype plan](feature-game-prototype-1.md) now has a validated three-level headless campaign and application progression/HUD; a player reports seeing victory on reaching the goal in a Vulkan run, and a scripted live APNG of all three levels (same win steps as headless) is in `docs\album`; on 2026-12-01 the player reported the keyboard acceptance run (TASK-019) as "all ok" without itemizing the checks, so that plan is completed.
- [x] Import Blender glTF geometry for scene-file loading, rendering and physics, within the limits of TASK-033.
- [x] Reusable Poly Haven import skill and opt-in player/obstacle/platform scene, with retained textures/provenance and a Vulkan album image (TASK-034).
- [x] For the measured Poly Haven 600-step drop, opt-in 0.1 m soft CCD prediction and 240 Hz static-contact frequency reduce maximum floor penetration from 56.359 mm to 2.741 mm, below TEST-004's 5 mm limit. Other impacts and the visual result remain unverified.
- [x] glTF textures and opt-in directional-plus-ambient lighting (TASK-036–038) pass the TEST-013 Vulkan comparison and are captured live in `docs\album`.
- [x] Headless scene loading, agent control, recording/replay and candidate evaluation; live capture and measurements are opt-in.
- [x] TASK-039 combines imported glTF geometry, revolute joints, player control, a bounce platform and a goal in an opt-in showcase; headless tests pass and the live Vulkan route reaches the goal in 236 steps. A 119-frame APNG is retained in `docs\album`.
- [ ] Complete visual acceptance and validate the updated prototype route live; recording shows the route, but the live outcome was not read.
- [ ] Finish AG-24 exposure of ragdoll/deformables when integrated; live scene loading has been tested. The native plugin host (AG-30) runs opt-in in headless MCP and in the graphical application, including live `sim_step` and frame recording.
- [ ] Continue the partial ragdoll, deformable, destruction and fluid experiments (TASK-018, 020, 022–024). Plugin-provided MCP tools (AG-34) run opt-in in headless `flex-mcp` with namespaced names and `tools/list_changed`; validated on 2026-11-30 by plugin-api 18, agent 65 and root 55 tests plus the five Vulkan live tests.
- [x] An isolated WASM adapter enforces guest fuel, linear-memory and table limits with an explicit import allowlist; adversarial tests passed. This does not bound wall-clock time or total host-process memory. Since 2026-11-30 the graphical application loads modules opt-in (`--plugin-wasm PATH`, explicit `--plugin-wasm-allow`, optional `--plugin-wasm-fuel`, plus `--start-paused` for deterministic captures); a live run shows an out-of-fuel guest faulting alone at tick 120 while another keeps spawning boxes (album APNG). Headless `flex-mcp` accepts the same flags through a shared loader (`flex_agent::wasm`); no MCP tool loads modules or grants capabilities, and `--agent-pipe` rejects the flags. Validated on 2026-11-30 by agent 70 and root 66 tests, including a run of the binary.
- [ ] Extend AG-32 beyond the evaluated opt-in semi-active damping example; active balance and procedural animation remain unimplemented. The damper runs live with `--plugin-demo-balance-damper` next to an undamped control and is captured in `docs\album`.
- [x] Opt-in album views for headless-only experiments (2026-11-30): `--trace PATH` replays `flex-trace` files exported by the TASK-022/023, TASK-024 and TASK-018/020 experiments, one frame per live physics step, without reading or mutating physics. The four replays and the AG-32 live run are in `docs\album` and labelled as replays where applicable; AG-31 has had its own live capture since the application linked the WASM host (ADR 0007).
- [x] `flex://catalog/availability` lists all seven examples; a protocol test checks the published list against resource discovery.
- [x] Headless CI includes the standalone `crates\model` tests alongside physics, agent, scene and plugin-api. The updated GitHub Actions workflow has not yet run.
- [ ] Add a preserved visual album capture for the Blender import milestone; the previously observed live frame was not saved as an album artifact.
- [x] Implement the second game prototype headlessly: squeeze/stick/heavy progression, swept pickup detection, render-only reactive blob, horizontal camera follow and an opt-in three-level campaign. Windows MSVC tests and campaign-scene validation pass; headless wins occur at 342/458/532 steps, and the level-3 box is pushed past X=17 m. The isolated spring-cluster experiment completes its 3,600-step matrix with finite states and no quarantine; measured limits favor retaining the rigid core. Details in [the second prototype plan](feature-game-prototype-2.md), [`crates\scene\README.md`](../crates/scene/README.md) and [`crates\blob-experiment\README.md`](../crates/blob-experiment/README.md).
- [ ] Complete TASK-023 live Vulkan keyboard acceptance and visual review of ability feel, blob deformation and camera bounds. Headless suites and scene validation pass; strict clippy `--all-targets` passes for the root and modified standalone crates.
- [x] Compare render-only landing responses in the isolated sponge experiment. An analytic 5 Hz profile rebounds 4.06% and settles in 11 steps in the synthetic test. Offline visual evidence exists; live replay and 3D gameplay are unverified.
- [x] Integrate the sponge as an optional render profile for the second campaign and fix blob drawing in scenes without lit meshes. The wall route still wins at step 458 with identical physics to the box profile; a live Vulkan jump, landing and squeeze capture is in the album.
- [x] Add an opt-in physical sponge playground (`--features physics-blob -- --physics-blob`): 19 Rapier particles, distance springs and floor contacts at 240 Hz; forces for movement, impulses for jumps, and a continuous-state switch to weakly compressible 2D SPH. Five new regression tests pass. The 12-second drop/rest/melt test measures 2.230 mm maximum floor penetration and zero Z drift. A separate 10-second live Vulkan route is preserved as a 301-frame APNG. No pose animation drives deformation. Campaign integration, general 3D fluid behavior and human keyboard acceptance remain out of scope and unverified.
- [x] Make the playable second-campaign player physically soft (`appearance: "jelly"`): a Rapier skin of 20 particles around the unchanged gameplay box, with force-based joint motors to home points, neighbour springs and world contacts; melt (F / `sim_control.melt`) releases the shape joints into a cohesive, self-colliding puddle that flows with input and reforms on release. Measured: 25% landing squash from 2.5 m, 5.42 mm maximum particle penetration, puddle 1.125×0.239 m, 12.5 mm reform error; routes win at 342/514/529. Vulkan test and a 228-frame APNG are in the album. Keyboard acceptance and performance remain unverified.
- [x] Promote `melt` to the 4th unlockable progression ability (`Abilities::melt`, `start_abilities`, `pickups`, `sim_set_abilities`, HUD `melt (F)`) with `platforms[].permeable` grates (`GRATE_GROUP`, render-only 3D cyan bars), clearance-gated re-solidification, per-particle `jelly` grate recovery (`pass_grates`), and `campaign-2` Level 4 ("La rejilla fluida"). Validated on 2026-12-12: `physics` 69, `scene` 36 (campaign-2 routes win at 342/514/529/678 steps; idle and missing `melt`/`heavy`/`stick` fail), `agent` 75, root 76, strict clippy `--all-targets` across all four workspaces, ignored Vulkan test `jelly_skin_lands_and_melts_in_vulkan_from_rapier_particles`, and a 354-frame 640×360 live Vulkan APNG of Level 4 (`docs\album\2026-12-12-melt-grates-level-4.png`, step 682).
- [x] Complete TASK-022 (`docs\album\2026-12-12-blob-spring-cluster.png`, 301-frame 640×360 replay APNG of the 8-ball 200 N/m trace) and TASK-024 (`docs\album\2026-12-12-ability-campaign-diorama.png`, 192-frame 400×225 live APNG covering all 4 levels of `campaign-2` winning at steps 348/520/534/826).
- [x] Add opt-in render-only `"theme": "diorama"` (`--theme classic|diorama`) and per-body/platform `"material"` presets (`stone`, `moss_stone`, `wood_crate`, `iron_crate`, `brass`, `grate`) with bit-identical physics: procedural beveled PBR masonry with normal perturbation, riveted wood/iron crates, gunmetal-cyan grates, 2048×2048 3×3 PCF shadow map, `Rgba16Float` 4× MSAA HDR, half-res Bloom, ACES tone mapping, contact AO (`occluders`), translucent pickup crystal auras, stepped shrine goal, 2.5D parallax ruins, and compact Wyvill metaballs for melted `jelly`. Validated on RTX 4090 Vulkan across all 4 `campaign-2` levels (`diorama_theme_renders_level_4_in_vulkan_and_supports_depth_capture`, `diorama_theme_renders_all_campaign_2_levels`, plus 226-frame 640×360 and 151-frame 400×225 Level 4 APNGs in `docs\album\`).
- [x] Add opt-in 3D perspective volumetric soft-body playground (`crates/softbody`, `--soft-playground`, `PerspectiveCamera` in `src/render.rs`, physical ray-casted `EyeSclera`/`EyePupil` spheres, and Beer-Lambert subsurface absorption + caustics in `src/diorama.wgsl` following the Nano Banana 3 visual review in `docs/visual-reviews/2026-12-12-softbody-3d-playground.md`): 240 Hz 42-node XPBD creature with gas-pressure volume constraint, 21 antipodal muscle fibers, peristaltic crawl wave, breakable adhesion bonds, bidirectional Rapier 3D impulses, and 2-pass Loop subdivision (`642` verts / `1,280` tris). Validated cleanly (`crates/softbody` 5/5 tests, root 79/79 + 2 ignored Vulkan tests passing, strict `clippy --all-targets -- -D warnings` zero warnings, and a 141-frame 400×225 APNG in `docs/album/2026-12-12-softbody-xpbd-playground.png`; commits `54aab63`, `fd1ef1e`). Human keyboard acceptance remains pending.
- [x] Expand `--soft-playground` (v2): 3D volumetric `StickyGel` tendrils with glowing wall menisci, calibrated Rapier `FixedJoint` breakable terracotta brick wall (Zone 6a), interactive buoyant water basin + underwater dive weir (Zone 6b), deeper mortar AO + wet moss roughness, projected underwater caustics, Beer-Lambert depth absorption, and weir meniscus foam per Nano Banana 3 review #3 (`docs/visual-reviews/2026-12-12-softbody-v2-tendrils-water-fracture.md`). Validated (`crates/softbody` 7/7 tests, root 79/79 + 2 ignored Vulkan tests passing, strict `clippy` clean, 151-frame 400×225 APNG in `docs/album/2026-12-12-softbody-v2-tendrils-water-fracture.png`; commits `da6df3e`, `d84265c`). Human keyboard acceptance remains pending.
- [x] Capture Vulkan replay APNGs for the headless ragdoll gait (`docs/album/2026-12-12-ragdoll-procedural-gait.png`, 281 frames), deformables tearable 3D bridge (`docs/album/2026-12-12-deformables-tearable-bridge.png`, 401 frames), and fluids wavemaker + multi-density buoyancy (`docs/album/2026-12-12-fluids-wavemaker-buoyancy.png`, 201 frames) traces (commit `e23374a`).
- [x] Expand softbody v3 physics, multi-blob diorama renderer, `--soft-campaign`, and shader polish: Zone 6b kinematic `Wavemaker` + 3-density buoyant rigid bodies (`WoodFloat`, `RubberBuoy`, `IronAnchor`), Zone 7 dual-cable `SpringJoint` tearable 6-plank suspension bridge, Zone 8 procedural wind vortex + `VortexDebris` + autonomous 42-node companion XPBD soft-body sharing the step solver, multi-blob rendering in `src/render.rs`, 3-stage campaign progression (`--soft-campaign`, `1/2/3`, `Enter`), and Nano Banana 3 review #4 (`docs/visual-reviews/2026-12-12-softbody-v3-bridge-vortex-campaign.md`: edge-free `PickupAura` radial halos, helical vortex currents with dust motes, tinted `GoalCore`, exponential Beer-Lambert gel absorption, rim AO weighting, and smooth background fog). Validated (`crates/softbody` 10/10, root 79/79 + both ignored Vulkan diorama tests passing, strict `clippy` clean, 141-frame 400×225 APNG `docs/album/2026-12-12-softbody-v3-campaign-vortex-bridge.png`; commits `bcb0d25`, `e722b10`). Human keyboard acceptance remains pending.

## 1. Requirements & Constraints

- **REQ-001**: The engine shall be written in Rust and use specialized libraries.
- **REQ-002**: The first supported platform shall be Windows.
- **REQ-003**: The engine shall represent models and physics in 3D.
- **REQ-004**: The initial camera shall present a lateral 2.5D view while physics remains 3D.
- **REQ-005**: The initial simulation shall restrict dynamic motion to a lateral plane using locked translations and rotations.
- **REQ-006**: Rigid-body physics, joints, active procedural animation, and responsive elasticity shall have priority over visual completeness.
- **REQ-007**: The roadmap shall progress from rigid bodies toward deformable bodies, destruction, and fluids.
- **REQ-008**: A Rapier fork shall be retained in-repository or on D: and upstream changes shall be reviewed before integration.
- **REQ-009**: Keep source, tools, Cargo caches, build outputs, and documentation on D:\project-flex-rabbit when viable; record exceptions.
- **REQ-010**: The initial Windows build target shall be `x86_64-pc-windows-msvc`.
- **REQ-011**: Imported assets shall support glTF metallic-roughness materials and base-color, normal, occlusion and metallic-roughness textures without changing collision geometry or fixed-step state.
- **REQ-012**: Provide a basic, scene-configurable directional key light plus ambient fill before adding shadows or environment lighting. Preserve existing untextured scenes and their diagnostic colors.
- **CON-001**: wgpu, winit, and egui are proposals to evaluate, not final decisions.
- **CON-002**: Vulkan through wgpu is the proposed Windows-first rendering backend.
- **CON-003**: An active ragdoll is a proposed character-architecture experiment, not a mandatory initial implementation or acceptance gate.
- **GUD-001**: Simulation and rendering shall use explicit fixed-step ownership and separate frame/interpolation timing.
- **GUD-002**: New profiling, diagnostics, and debug rendering shall be opt-in and avoid changing normal behavior.
- **PAT-001**: Keep physics data, scene data, asset data, rendering data, and tools behind stable internal boundaries.

## 2. Implementation Steps

### Implementation Phase 1

- GOAL-001: Establish a documented, reproducible Windows workspace without implementing the engine runtime.

| Task | Description | Completed | Date |
|------|-------------|-------------|------|
| TASK-001 | Confirm the `x86_64-pc-windows-msvc` Rust toolchain, Vulkan runtime/driver, and repository layout; record all host-specific exceptions in D:\project-flex-rabbit\docs\toolchain.md. | Yes | 2026-11-28 |
| TASK-002 | Create an architecture diagram showing winit, egui, wgpu, scene data, Rapier, procedural animation, and the lateral camera. | Yes | 2026-11-28 |
| TASK-003 | Define fixed-timestep, interpolation, frame pacing, and 3D-to-lateral-plane conventions in `docs/simulacion.md`, recorded by ADR-0002. | Yes | 2026-11-28 |
| TASK-004 | Record dependency versions, feature flags, and fork/update policy before the first implementation phase. | Yes: implementation profiles and resolved lockfiles recorded. | 2026-11-28 |

### Implementation Phase 2

- GOAL-002: Render a deterministic scene with wgpu and a winit window.

| Task | Description | Completed | Date |
|------|-------------|-------------|------|
| TASK-005 | Define a minimal scene containing a camera, ground plane, and one colored box mesh. | Yes: implemented in the Vulkan application. | 2026-11-28 |
| TASK-006 | Define a wgpu Vulkan-backend probe that reports adapter, device, surface format, and backend; retain DX12 as a fallback only after evaluation. | Yes: Vulkan reports diagnostics or a controlled error; DX12 is not enabled. | 2026-11-28 |
| TASK-007 | Define a lateral camera transform with a 3D scene, depth, and constrained motion on a selected X/Y plane. | Yes: 3D XY scene and +Z camera integrated. | 2026-11-28 |
| TASK-008 | Define a screenshot or frame-capture acceptance procedure for visual stability and shader/format correctness. | Yes: procedure in docs\validacion-visual.md; full endurance evidence remains pending. | 2026-11-28 |

### Implementation Phase 3

- GOAL-003: Add a physical box and robust fixed-step diagnostics.
- Prerequisite for TASK-009: complete TASK-026, including explicit
  authorization, base-commit review, solver correction, and independent
  TEST-003-F and TEST-004-F regression runs in the fork.

| Task | Description | Completed | Date |
|------|-------------|-------------|------|
| TASK-009 | Add a Rapier3D dynamic box, static ground colliders, gravity, and a fixed 60 Hz or 120 Hz simulation step. | Yes: patched fork integrated, default 60 Hz. | 2026-11-28 |
| TASK-010 | Add safe input to reset, add, pause, and step physics bodies one step at a time. | Yes: keyboard and egui commands integrated. | 2026-11-28 |
| TASK-011 | Add debug rendering for colliders, joints, contacts, sleeping states, velocities, and center-of-mass frames. | Yes: joint anchors for impulse and multibody joints are read from Rapier; the base scene has no joints to display. | 2026-11-28 |
| TASK-012 | Capture at least 10,000 simulated steps for stability, penetration, drift, NaN, and frame-pacing evidence. | Yes: 10,000-step physics thresholds pass; a separate 300-second integrated run captured 18,000 steps and CPU presentation intervals. | 2026-11-28 |
| TASK-026 | After explicit authorization and completion of TASK-004's base-commit review, create the Rapier fork on D:; review upstream PR #1048 without adopting its diagonal fallback; implement the friction correction and run TEST-003-F and TEST-004-F in the fork's independent regression harness, plus light-body, oblique-normal, and unlocked-reference cases in both friction models. Record the base commit, patch, test results, and upstream decision in docs\dependencias.md. TASK-009 remains blocked until all criteria pass. | Yes: local fork, reviewed correction, frozen patch, and all 12 friction regressions validated. | 2026-11-28 |

### Implementation Phase 4

- GOAL-004: Add egui tools for scene, simulation, camera, and performance inspection.

| Task | Description | Completed | Date |
|------|-------------|-------------|------|
| TASK-013 | Evaluate egui integration with winit/wgpu and keep it behind a debug-tools boundary. | Yes: F1/--tools opt in; Vulkan integration exercised. | 2026-11-28 |
| TASK-014 | Add inspector controls for timestep, gravity, damping, restitution, friction, CCD, solver iterations, and body locking. | Yes: current selection is limited to the first box. | 2026-11-28 |
| TASK-015 | Add frame, physics-step, and rendering timing displays plus counters for bodies, colliders, contacts, islands, and warnings. | Yes: displayed timings measure CPU, not GPU. | 2026-11-28 |
| TASK-016 | Add reproducible scenario recording and reset with named seed and configuration. | Yes: named configurations can be saved and loaded without overwriting; seed is an identifier and runtime-added bodies are not recorded. | 2026-11-28 |

### Implementation Phase 5

- GOAL-005: Evaluate articulated characters and elastic procedural animation as an optional experiment after the foundation gate passes.

| Task | Description | Completed | Date |
|------|-------------|-------------|------|
| TASK-017 | Evaluate an active ragdoll built from rigid body segments and revolute/spherical impulse joints whose axes are explicit. | Yes: revolute leg joints and a spherical shoulder evaluated in isolated scenarios. | 2026-11-28 |
| TASK-018 | Evaluate optional procedural targets for stance, balance, landing, reach, recoil, and recovery using spring-damper constraints. | Partial: a paired shoulder-gain sweep of 27 gain/seed combinations found no reach within 0.05 m or completed recovery window; the character falls and standing recovery remains unverified. Results and limits: `crates\ragdoll\README.md`. | 2026-11-30 |
| TASK-019 | If evaluated, apply animated pose targets as forces/targets rather than by directly overriding simulated rigid-body transforms. | Yes: bounded joint motors, no transform overrides. | 2026-11-28 |
| TASK-020 | If evaluated, tune bounded elasticity for expressive motion and document reset behavior for instability. | Partial: a bounded shoulder-gain sweep and reset were evaluated; no tested combination completed the recovery window, and expressive motion remains unverified. | 2026-11-30 |
| TASK-021 | If evaluated, record lateral behavior and any depth, roll, yaw, or out-of-plane drift; do not block rigid-body foundation acceptance on this experiment. | Yes: recorded in crates\ragdoll\README.md; the 3D experiment reaches 0.573 m depth drift. | 2026-11-28 |

### Implementation Phase 6

- GOAL-006: Expand toward deformables, destruction, and fluid effects with isolated experiments.

| Task | Description | Completed | Date |
|------|-------------|-------------|------|
| TASK-022 | Prototype Rapier soft bodies as the first deformable capability; evaluate particles, clusters, deformable colliders, plasticity, and tearing against target 2.5D scenarios. | Partial: automatically torn cloth pieces respond independently to the tested Z impulse without contact (0.068221495 m response in the impulsed piece, 0 m difference in the other versus control). Spring-damper Z control reduces drift under the tested off-center box impact from 0.491 m to 0.0192 m but is not an exact plane restriction; other loads and integration remain unvalidated. See `crates\deformables\README.md`. | 2026-12-06 |
| TASK-023 | Prototype destruction using only bonded fragments or Rapier soft-body tearing first; do not assume Rapier supplies general rigid-fracture tooling. | Partial: independence after automatic cloth tearing measured without contact; bonded rigid fragments tested, but the 6 m/s impact still produces approximately 50 mm manifold penetration without CCD. The impulse rule depends on solver and timestep; see `crates\deformables\README.md`. | 2026-12-06 |
| TASK-024 | Evaluate fluids as a separate particle or external solver subsystem and determine whether Rapier integration is viable. | Partial: an isolated 2D particle solver exchanges impulses with a Rapier cuboid; the 2,400-step example conserves momentum within 0.00000668 kg·m/s after wall impulses, but the cuboid leaves the particle container at step 466. No production integration; an album replay of the exported trace exists (not a live simulation); see `crates\fluids\README.md`. | 2026-11-30 |
| TASK-025 | Define an adapter boundary so an external deformable, destruction, or fluid system can coexist with Rapier rigid bodies. | Yes: data contract proposed, functional integration remains future work. | 2026-11-28 |

### Implementation Phase 7

- GOAL-007: Ship a first playable single-screen prototype: a player box that runs and jumps across static platforms, pushes physics boxes, and reaches a goal, with fall/restart. Agentic tooling is extended only where it helps playtest this slice.
- The player is a dynamic Rapier body driven by a velocity controller applied at every fixed step, not a kinematic character controller, so contacts and impulses still act on it. Active ragdoll and deformables stay out of this phase.
- This is a provisional vertical slice for testing engine capabilities, not a settled game genre or core mechanic. TASK-032 adds a restitution-based bounce pad after the basic loop became playable.

| Task | Description | Completed | Date |
|------|-------------|-------------|------|
| TASK-027 | Add static platforms and a per-fixed-step player controller (move, jump on press edge from ground, rotation locked) to `flex-physics`; reset restores neutral input. | Yes: `PlatformSpec`, `ControllerSpec`, `ControlInput`, `controller_state`; nine controller tests. Ground steady speed is 4.918 m/s for 5 m/s target (friction μ 0.5). | 2026-11-29 |
| TASK-028 | Extend flex-scene v1 (backward compatible) with `platforms`, `player` and gameplay `goal`/`kill_y`; add a gameplay outcome evaluation and a prototype level example. | Yes: prototype-level reaches its goal in a 233-step headless script with three jumps; idle stays playing and walking left falls. | 2026-11-29 |
| TASK-029 | In the application, track held keys (A/D, arrows, Space), feed the controller every frame so it applies per fixed step, and render platforms and the player distinctly. Debug keys keep working. | Yes: held input and distinct platform/player rendering; Vulkan startup and live control verified. | 2026-11-29 |
| TASK-030 | Close the loop: detect win (player in goal) and loss (below `kill_y`), show it on screen, and restart the level. | Yes: goal outline and result in the window title, with reset. The pre-bounce version reached the goal in a 230-step live Vulkan run; the updated 233-step route is headless-verified only. The game prototype plan changes gameplay sampling from once per frame batch to once per fixed step; sufficiently narrow regions can still be missed between steps. | 2026-11-29 |
| TASK-031 | Let agents playtest headlessly: MCP control input, platforms and controller state in `sim_state`/`sim_load_scene`, and a recorded run that completes the prototype level. | Yes: `sim_control`, player/platform state, recorded inputs and `sim_evaluate` input scripts; the updated 233-step prototype-level run reaches the goal and replays exactly. | 2026-11-29 |
| TASK-032 | Add one springy interaction (e.g. bounce pad or elastic joint) to the level once the base loop is playable. | Yes: `step_two` uses restitution 0.7 and renders orange; a headless drop produced 2.460685 m/s upward speed, and the three-jump route reaches the goal in 233 steps. | 2026-11-29 |

### Implementation Phase 8

- GOAL-008: Import Blender geometry into declarative scenes without changing implicit loading or physics ownership.

| Task | Description | Completed | Date |
|------|-------------|-------------|------|
| TASK-033 | Import glTF 2.0 models and use their triangle meshes for rendering and collision in scene files. | Yes: `crates\model`, scene-relative loading via `--scene` and `flex-scene validate`, dynamic convex hulls and static concave trimeshes. MCP accepts inline meshes but does not resolve model paths; the watcher monitors the scene JSON only. TASK-035 now preserves render attributes and material assignments, but the renderer remains flat-shaded; image loading, texture sampling and animation are not implemented. Large-mesh performance is unmeasured. Evidence: `crates\scene\README.md` and `crates\model\README.md`. | 2026-11-30 |
| TASK-034 | Add `.github\skills\flex-polyhaven-import` with an explicit, no-overwrite downloader for official glTF assets, their buffers/textures and a checksum provenance manifest; prepare the duck, crate and board in `schemas\examples\polyhaven.scene.json` without changing default startup. | Yes: offline importer regressions, scene-file validation, normalized dimensions, 600 finite headless steps and a preserved Vulkan image. The original drop penetrated 56.36 mm; opt-in contact settings subsequently reduced the same measured drop to 2.741 mm. Evidence and limits: `crates\scene\README.md` and `docs\album`. | 2026-11-30 |

### Implementation Phase 9

- GOAL-009: Display the imported Poly Haven assets with materials, textures and basic lighting while physics remains authoritative.
- Prerequisites: TASK-035 requires TASK-033; TASK-036 and TASK-037 each require TASK-035 and may proceed independently; TASK-038 requires TASK-034–037.
- Initial scope: opaque glTF metallic-roughness materials, one directional
  key light and constant ambient fill. Shadows, HDRI/IBL, multiple dynamic
  lights, transmission, transparency and animation are deferred. Unsupported
  requested features must produce an explicit diagnostic.

| Task | Description | Completed | Date |
|------|-------------|-------------|------|
| TASK-035 | Extend `crates\model\src\lib.rs` with render-only primitive/material assignments, vertex normals, UV0 and tangents; preserve authored normals and generate missing normals/tangents when required. Import `baseColorFactor`, `metallicFactor`, `roughnessFactor`, emissive factor and texture references with glTF defaults. Carry this render data through `crates\scene` and `src\scene.rs` without merging away material boundaries or changing the existing physics mesh. | Yes | 2026-11-30 |
| TASK-036 | Add bounded PNG/JPEG image loading for scene-relative glTF URIs, data URIs and GLB buffer views in `crates\model`; reject traversal and unsupported image formats explicitly. In `src\render.rs`, upload and reuse textures/samplers, implement base-color/emissive sRGB versus linear normal/occlusion/metallic-roughness maps, UV0 and glTF sampler wrap/filter modes. Read occlusion from R, roughness from G and metallic from B (including Poly Haven ARM maps). Supply neutral maps only when a texture is omitted; a declared missing or corrupt image is an error. | Yes: model 29 and root 58 tests; textured live capture. | 2026-11-30 |
| TASK-037 | Add a backward-compatible optional `lighting` field to `schemas\scene.schema.json` and `crates\scene`: a nonzero directional-light vector, finite nonnegative RGB/intensity and constant ambient RGB/intensity. Add matching render uniforms and world-space normals with the inverse-transpose normal matrix in `src\render.rs` and `src\scene.wgsl`; implement direct metallic-roughness shading plus ambient diffuse fill. `--scene` selects the authored setup explicitly; omitted lighting preserves the current appearance and debug colors, with no physics mutation. | Yes: scene 29 tests; lit vs unlit live capture differs in 16,686 pixels with unchanged physics. | 2026-11-30 |
| TASK-038 | Add material/texture parser regressions, missing/corrupt image and lighting validation cases, plus an opt-in Vulkan render test that compares textured/untextured and light-on/light-off captures at the same paused physics state. Exercise the duck, crate and board together in `schemas\examples\polyhaven.scene.json`, retain a dated image in `docs\album`, and document measured limits and commands in `crates\model\README.md` and `docs\agentic.md`. | Yes: parser and validation regressions, TEST-013 Vulkan test (pixels >=8/255 at 640x360: texture 15,552, key light 15,552, ARM R/G/B 15,552/14,936/14,106), album image. | 2026-11-30 |
| TASK-039 | Prepare an opt-in showcase combining imported glTF bodies, static mesh geometry, revolute joints, player control, a bounce platform and a goal; add reproducible headless route and articulation checks, then retain an APNG of the live route in `docs\album`. | Yes: scene validation, both headless tests, 236-step live Vulkan goal route, and 119-frame APNG. | 2026-11-30 |

Acceptance gates: TEST-011–013. TASK-035–038 are implemented; TEST-013 passed on
2026-11-30 (Vulkan, RTX 4090).

### Agentic catalog (AG-22)

AG-22 is implemented: read-only MCP resource
list/read and prompt list/get, bundled ADRs and experiment READMEs, published
tool input schemas, the built-in headless scenario, the AG-20 scene schema
(`flex://schemas/scene`) and the seven built-in declarative scene examples
(`flex://scenes/examples/{id}`) as the versioned saved scenes. Prompts supply
bounded experiment instructions and ADR review.
The catalog performs no runtime filesystem access or simulation mutation;
inspector ScenarioFile configurations are not implicitly imported or converted.
URI templates, subscriptions and change notifications are not supported.
Headless protocol tests cover discovery, error contracts, stdio and
state/recording preservation. The availability text lists all seven examples.

AG-24 is in progress: the headless `sim_load_scene` tool validates a
flex-scene v1 document (or built-in example id) with `crates\scene`, reports
accumulated JSON-Pointer errors as `invalid_scene`, and replaces the
simulation with the scene's `Scenario` and revolute/spherical `Articulation`.
Recordings store an `initial_scene` baseline and normalized scene documents.
Live loading replaces the scene transactionally and was tested with a
two-body chain; ragdoll and deformables remain pending. A partial failure
during live frame recording now keeps its error code and reports
`steps_applied`, physics and recording state; the due frame is captured on
the next step. This was validated on 2026-11-30 by the agent (56) and root
(50) tests and by a hidden-window live reproduction.

### Declarative scene format (AG-20)

AG-20 is implemented as a separate boundary: `schemas\scene.schema.json`
(JSON Schema 2020-12, `"format": "flex-scene"`, version 1) and the
`crates\scene` (`flex-scene`) crate, which parses and validates scene files
without a GPU and explicitly converts them into `Scenario` plus
`Articulation`. Bodies are boxes with stable string ids mapped to array
order; joints are revolute or spherical between bodies or `world`. Omitted
fields use physics defaults; semantic errors are collected with JSON Pointer
paths; size and count limits are 1 MiB and 1,000 bodies/joints. A
`flex-scene validate` CLI reports JSON. Seven headless tests check the
examples against the schema and the physics types, and schema/parser
agreement on invalid documents; the chain example runs 60 steps without
fault. There is no timestep or plugin support in the format. Mesh support
(2026-11-30): dynamic bodies may use a `mesh` shape (convex hull collider) and a
`meshes` section adds static trimesh geometry (concave allowed), both inline
or from a Blender glTF 2.0 model loaded by the host through `crates\model`
(see DEP-008). Only `--scene` and `flex-scene validate` resolve model files;
MCP accepts inline meshes but rejects model references; the gallery is a
closed set of bundled examples.
`sim_create`,
recordings and default startup are unchanged; files are never read implicitly.
The developer inspector now exposes seven bundled JSON examples (default,
stack, bounce, friction, two-link chain, 48-box rain and prototype level) through an explicit
selector/load command. Loading and restarting preserve pause and rebuild the
complete scene, including joints, at the host command boundary with fresh
inspector IDs. Parameter-only recording/draft reset retain their old contract.
Gallery tests validate the schema and sample 600 headless steps; the original
six-example measurements and separate prototype measurements are in
`crates\scene\README.md`. Bounce transient floor overlap
is 52.56 mm even with CCD: a visual demo, not TEST-004 acceptance evidence.
No GPU performance or long-run stability claim is made.
Joints on boxes with the default Z translation lock
are documented as divergent, not rejected. The previously planned MCP
publication is implemented: AG-22 publishes the schema and seven built-in
examples, and AG-24 provides headless and live `sim_load_scene` for documents
and examples. Ragdoll and deformable exposure remain outside the completed
scope.

### Scene file loading and hot reload (AG-21)

AG-21 is implemented (2026-11-29): opt-in `--scene PATH` startup loading
and `--watch-scene` content polling (250 ms) with 250 ms debounce, without
new dependencies. Both use the gallery's explicit transactional replacement
at the EventLoop command boundary, preserving pause, renewing inspector IDs,
and rebuilding geometry, materials, locks and joints. R restarts the last
valid in-memory document. Invalid input leaves the world unchanged and emits
JSON errors with stable codes and JSON Pointer paths to stderr and inspector
warnings. The host retains its 64-box cap. Polling continues while paused or
hidden, but bounded synchronous reads can delay the event loop on slow files.
Root tests pass (31 unit tests), and all-target clippy passes with warnings
denied. A Vulkan integration regression verifies startup loading, paused
reload, unchanged state after rejection, recovery, and no reload without
the watcher; both application processes are closed. Commands and measured
limits are recorded in `crates\scene\README.md`. No maximum reload latency
or GPU performance claim is made.

### Authoring skills (AG-23)

Project skills cover declarative scene authoring, isolated experiment
crates, reproducible result recording and explicit Poly Haven asset import
(`.github\skills\flex-polyhaven-import`). They retain the existing opt-in
boundaries and preserve earlier measurements. Headless `sim_load_scene`
accepts a scene document or bundled example, not a filesystem path; model
references require a host loader. The validation CLI does not step physics.

### Live engine control (AG-10/11)

AG-10/11 are implemented: opt-in Windows named pipes in the graphical
application and flex-mcp, shared JSON-RPC/tool validation, and bounded pending
events executed against authoritative physics on the simulation thread,
outside rendering and stepping. Live supports explicit pause/resume, up to
60 manual steps per call and 64 boxes; it rejects recording/replay rather
than substituting a headless world. AG-22's static catalog also uses this
shared dispatch without accessing live state or recordings.

Agent tests (19), root tests (24), strict agent and root clippy, and a real
Vulkan stdio-to-live run passed. Measured results, tested source revision and
limits are recorded in docs\agentic.md. Long-duration IPC endurance, cross-user
isolation remain unverified. AG-12 adds the live-only
`frame_capture` tool: an on-demand offscreen render of the current scene,
read back as an sRGB PNG (longest side ≤ 256 px) plus optional linear
Depth32Float values, with a 2 s GPU wait and no physics stepping. It requires
a paused simulation (`simulation_running` otherwise) and returns both payloads
through `content` for every negotiated MCP version. Headless calls return
`live_required`; covered windows are not detected on Windows. Vulkan
measurements are in docs\agentic.md; the ignored root test
`tests\live_capture.rs` (`--test live_capture -- --ignored`) automates the
paused color/depth capture against the real application.

AG-15 (2026-11-29) adds live-only milestone media: `frame_screenshot` writes a
new compressed PNG (longest side ≤ 4096 px, window size by default) and
`frame_record` (`start`/`status`/`stop`/`cancel`) films agent `sim_step` calls
into a new looping APNG, one frame every `every_steps` (1–60) fixed steps, at
most 1920 px, 1800 frames or 256 MiB. Files are written by the graphical
process to relative `.png` paths and are never overwritten (`file_exists`).
Both require a paused, visible window; unpaused real-time play is not filmed
and a recording is lost if the application exits before `stop`. The encoder
(LZ77 + fixed Huffman) is in-crate, with no new dependencies. Captures for the
visual-evolution album live in `docs\album\`; measured timings are in
docs\agentic.md.

AG-13 is implemented: live-only `measurements://live/pacing` exposes immutable
F2 counters and the latest finished/interrupted in-memory report;
`measurements://live/memory` reads Windows current graphical-process working
set, peak working set and private commit counters in bytes. Resource reads
use a separate EventLoop callback, without stepping, resetting clocks,
starting F2, flushing samples, requesting redraws or reading files. Headless
does not advertise these resources and rejects explicit reads. Measurement
text is capped at 64 KiB with explicit unavailable/size errors. ADR 0006 is
also bundled in the closed catalog and review prompt.

AG-13 validation: 30 agent and 32 root tests, strict clippy for both, plus
the selective ignored Vulkan live measurement test passed. Three paused
live reads left the complete physics state and unstarted F2 unchanged and
returned actual Windows memory counters for the graphical PID. Commands,
source baseline and measured values are in docs\agentic.md. Active probe
read invariants are covered by deterministic unit tests, not a new 300 s
live run; sustained IPC overhead and GPU memory remain unmeasured.

### Native plugin API (AG-30)

AG-30 is partially delivered as the headless crate
`crates\plugin-api` (`flex-plugin-api`), depending only on `flex-physics`
(ADR 0006). Plugins declare a namespaced name, contract version and
deny-by-default capabilities; the host rejects invalid, duplicate and
foreign-version manifests with stable codes and drives register → init →
per-fixed-step hook → shutdown. Hooks only read a capability-filtered view
and queue bounded commands that the host applies after all hooks, before
the fixed step, through the validated `Simulation` API. Hook errors and
panics fault only that plugin and discard its tick commands. `flex-mcp`
can run statically linked plugins opt-in in headless mode; recording and
replay are rejected while plugins are active. It is not a sandbox (AG-31),
and has no dynamic loading. The graphical application runs the same host opt-in
(`--plugin-demo-gravity`) before every frame, manual and live step; validated
on 2026-11-30 by physics 48, plugin-api 11, agent 58 and root 55 tests (after rebasing onto the partial-progress fix) and
five Vulkan live tests, including `live_plugin_is_opt_in_and_runs_during_recorded_steps`.

### Headless candidate evaluation (AG-33)

`flex-mcp` exposes the headless-only `sim_evaluate` tool
(`crates\agent\src\evaluate.rs`). It runs 1–16 agent-proposed candidates
(sim_create scenario, flex-scene v1 document or built-in example) for the
same fixed step count (≤ 3600) in isolated simulations, never touching the
server world or an active recording, and reports the existing `sim_step`
metrics plus final speed and height per candidate. The score is one
caller-selected metric with an explicit goal; ranking is deterministic.
Requests are fully validated before any work (≤ 256 bodies per candidate,
total bodies×steps ≤ 1,000,000). Live mode rejects it. No automatic search
or optimiser is provided; limits and measurements are in
`crates\agent\README.md`.

## 3. Alternatives

- **ALT-001**: Bevy instead of a custom engine. Reject for the foundation due to a broader ECS/game-runtime commitment; revisit if its renderer, physics, and tooling reduce integration cost enough to justify the tradeoff.
- **ALT-002**: Direct Vulkan via ash or Vulkan graphics libraries instead of wgpu. Reject for the initial implementation because it increases platform and maintenance cost before the gameplay loop is proven.
- **ALT-003**: DirectX 12 as the Windows-first backend instead of Vulkan. Not selected initially; require a Vulkan implementation and benchmark evidence before enabling it as the primary or fallback backend.
- **ALT-004**: A bespoke physics solver instead of Rapier. Reject because rigid-body, collider, CCD, and joint implementations are non-trivial and should not precede engine-core validation.
- **ALT-005**: 2D Rapier for a side-on appearance. Reject because agreed scope requires models and physics in 3D.
- **ALT-006**: A 2D ragdoll or transform-only character animation is allowed as an explicit low-cost character experiment, but it must not redefine the 3D core foundation.
- **ALT-007**: Prebaked animation with a separate rigid-body response is allowed as an alternative to active procedural control if the active-ragdoll experiment is not selected.

## 4. Dependencies

- **DEP-001**: Rust stable toolchain and Cargo targeting `x86_64-pc-windows-msvc`.
- **DEP-002**: Windows Vulkan-capable GPU driver and Vulkan loader/runtime for validation.
- **DEP-003**: winit for native windowing and input.
- **DEP-004**: wgpu for graphics abstraction.
- **DEP-005**: egui and egui-winit/egui-wgpu integrations for optional diagnostics.
- **DEP-006**: Rapier 3D and Parry 3D as the rigid/soft-body foundation.
- **DEP-007**: 3D math types compatible with the selected wgpu, scene, and Rapier interfaces.
- **DEP-008**: Asset loading only after the first in-code mesh and basic scene prove the runtime. Implemented (2026-11-30) for mesh geometry: `crates\model` (`flex-model`, only `serde`/`serde_json`) imports glTF 2.0 `.glb`/`.gltf` triangle meshes exported from Blender; `--scene` resolves scene-relative models and the renderer draws them with flat shading. TASK-035 preserves material factors/references, primitive boundaries, normals, UV0 and tangents for render use; image loading, texture sampling, material shading, skins and animation are not implemented. Dynamic meshes collide as their convex hull.

## 5. Files

- **FILE-001**: plan\architecture-engine-foundation-1.md defines phases and acceptance gates.
- **FILE-002**: docs\adr\0001-rust-y-bibliotecas.md records language/library boundaries.
- **FILE-003**: docs\simulacion.md records spatial and temporal conventions; docs\adr\0002-mundo-3d-lateral.md records the architecture decision.
- **FILE-004**: docs\adr\0003-fisicas-rapier.md records Rapier and soft/fluid/destruction posture.
- **FILE-005**: docs\adr\0004-renderizado.md records the initial wgpu/Vulkan decision.
- **FILE-006**: docs\toolchain.md records local exceptions and installed tool locations without moving existing tools by default.
- **FILE-007**: docs\arquitectura.md records the proposed component diagram and data boundaries.
- **FILE-008**: docs\dependencias.md records the version candidates, features, fork provenance, and update policy.
- **FILE-009**: `.github\skills\flex-polyhaven-import`, `schemas\examples\polyhaven.scene.json` and `schemas\examples\models\polyhaven` define the asset-authoring workflow and its opt-in reference scene.
- **FILE-010**: `crates\model\src\lib.rs`, `crates\scene\src\lib.rs`, `schemas\scene.schema.json`, `src\scene.rs`, `src\render.rs` and `src\scene.wgsl` are the material, texture and lighting boundaries; TASK-035 implements material/attribute import and render-pose plumbing, while TASK-036–038 remain.
- **FILE-011**: GLOSSARY.md defines the engine's domain vocabulary.

## 6. Testing

- **TEST-001**: Launch a window on Windows and enumerate the Vulkan adapter or report a controlled no-Vulkan result.
- **TEST-002**: Render a 3D ground and box scene with correct depth, resize behavior, and stable frame presentation. Preserve camera proportions when the window changes between 1280x720 and 1920x1080.
- **TEST-003**: Run 10,000 fixed-step iterations of a one-box/ground scene at 60 Hz. Pass when 100% of transforms, velocities, and accelerations remain finite, maximum vertical penetration is <= 1 mm, and the box does not move > 1 mm outside the initial lateral plane.
- **TEST-003-F**: In a separate friction regression, use a 1 m cube of mass 1 kg centered at `(0, 0.5, 0)` on a fixed floor centered at `(0, -0.5, 0)` with half-extents `(20, 0.5, 20)` m. Use gravity `(0, -9.81, 0)` m/s², zero damping and restitution, and friction 0.5 on both colliders. Restrict translation Z and rotation X/Y, apply a 3 N·s impulse at the center along +X, and run exactly 180 steps at 60 Hz. Require 0.25 m <= X displacement <= 2 m and final |X velocity| <= 0.1 m/s. A friction-zero control with the same setup must travel 8–10 m and finish with X velocity >= 2.8 m/s. These bounds distinguish braking from the 9 m friction-loss reproduction in RISK-008.
- **TEST-004**: Drop 20 boxes onto a static floor for 60 seconds. Pass when no body reports NaN, no velocity exceeds 50 m/s, no collider leaks into duplicate handles, and no body penetrates the floor by more than 5 mm.
- **TEST-003/004 status**: Physics-crate tests pass with a patched fork on MSVC 1.99.1: maximum penetration 0.042886 mm and Z drift 0 mm for TEST-003; maximum penetration 0.302851 mm and speed 6.540024 m/s for TEST-004. Separate 300-second CPU pacing and process/GPU memory samples are documented in docs\validacion-visual.md; real display presentation and full visual acceptance remain unverified.
- **TEST-004-F**: Use the same cube and material parameters, initially stationary on a fixed 15° ramp with half-extents `(20, 0.5, 20)` m and rotation +15° about Z. Let the ramp's upward normal be `n = (-sin(15°), cos(15°), 0)`; center the ramp at `-0.5 * n` and the cube at `0.5 * n`, with the cube aligned to the ramp. Apply the same gravity and planar restrictions as TEST-003-F. Over 180 steps at 60 Hz, require the maximum displacement projected along the ramp to be <= 0.10 m; an otherwise identical zero-friction control must slide at least 1 m downhill. Record the measured distances.
- **TEST-003-F/004-F status**: Passed on the final frozen fork patch with MSVC 1.99.1. All 12 harness regressions pass for Simplified and Coulomb, including light bodies, normals with Z and XYZ components, and unlocked upstream references. The Coulomb XYZ case now stops after 1.5316012 m rather than the initial patch's 10.751537 m. Results, patch identity, and reproduction commands are recorded in docs\dependencias.md.
- **TEST-003/004 invalid-state guard**: Treat any non-finite state or body recorded in Rapier quarantine as a failure, even if that body is subsequently rolled back or disabled.
- **TEST-005**: Optional ragdoll test. If the ragdoll is evaluated, run the same deterministic scenario twice with the same seed and report final-state position drift and maximum out-of-plane displacement; there is no pass/fail gate for the core foundation.
- **TEST-006**: Exercise reset, pause, single-step, fixed-step accumulation, and collider/contact debug rendering through egui. Pass when reset restores a documented seed state, pause leaves simulation state unchanged, single-step advances exactly one fixed step, and debug rendering adds no state mutation. With an accumulator of `10.25 * dt`, an interactive frame executes eight steps, discards `2 * dt`, retains `0.25 * dt`, reports `alpha = 0.25`, and advances simulated time by only `8 * dt`; with `8.75 * dt`, it executes eight steps, discards none, and retains `0.75 * dt`.
- **TEST-007**: Optional 5,000-box stress test. Capture frame and physics times for 300 seconds only after baseline scenarios pass, and report body/collider counts, 95th-percentile frame time, 95th-percentile physics-step time, and memory growth; set no initial pass threshold.
- **TEST-008**: Bench soft-body and deformable-collider prototypes separately before integrating them into the main scene.
- **TEST-009**: Verify soft-body tearing/cutting isolates pieces, updates deformable meshes, and does not corrupt fixed-step state.
- **TEST-010**: Document why fluid and general destruction remain external or future experiments if Rapier core APIs do not provide the required behavior.
- **TEST-011**: For TASK-035/036, load a fixture with two primitive materials and PNG/JPEG textures in external, data-URI and GLB-buffer-view forms. Assert preserved UVs/material assignments, glTF defaults and the ARM R/G/B mapping. Missing/corrupt images, traversal and unsupported formats must return explicit errors; existing geometry/collider regression outputs must remain unchanged.
- **TEST-012**: For TASK-037, assert omitted lighting preserves legacy render configuration, valid key/ambient values round-trip, and zero-length directions, negative intensities and non-finite/out-of-range values are rejected with field paths. Rendering changes must not change any paused physics state.
- **TEST-013**: For TASK-038, capture a fixed paused Vulkan scene at 640x360 with a UV checker and a neutral material. Require at least 100 pixels to differ by >=8/255 in one RGB channel between textured/untextured captures and between key-on/key-off captures with nonzero ambient. Include a nonuniformly scaled model for normal-matrix inspection; preserve the Poly Haven milestone image and document the capture revision, light parameters and limits. Do not claim GPU performance from these image checks.
- **TEST-005/008/009/010 evidence**: Isolated experiment results and their limitations are documented in `crates\ragdoll\README.md` and `crates\deformables\README.md`. The deformable floor-contact experiment measures contact skin separately from geometric clearance. These do not establish renderer or integrated-engine acceptance.
- **Core joint API evidence (REQ-006)**: `flex-physics` now creates and removes validated revolute (explicit per-body axes) and spherical impulse joints between boxes or a fixed world frame, with atomic rejection, stale-id errors, and reset reconstruction of a construction-time `Articulation`. Headless tests in `crates\physics\tests\joints.rs` measured maximum anchor separation of 0.0416 mm (revolute, 600 steps), 0.0435 mm (spherical, 600 steps, 0.4387 m out-of-plane swing), and 0.2786 mm (two-link revolute chain, 1,200 steps), plus bit-identical traces after reset. Exposed declaratively through the AG-20 scene format (`crates\scene`) and loadable headless over MCP with `sim_load_scene`; this advances AG-24 but does not complete it or any ragdoll task.

## 7. Risks & Assumptions

- **RISK-001**: Vulkan availability varies across Windows systems and GPU/driver configurations.
- **RISK-002**: Rapier fork divergence may delay upstream security, stability, or API updates.
- **RISK-003**: Soft-body tearing and deformable simulation can cost significantly more than rigid-body boxes.
- **RISK-004**: Rapier core currently provides soft-body deformation and tearing/cutting, but general rigid-body destruction and a complete fluid solver should not be assumed available without an API and integration proof.
- **RISK-005**: An overly expressive ragdoll experiment with many joints may become unstable or diverge under high restitution or insufficient damping.
- **RISK-006**: Restricting three translational and rotational degrees of freedom can make joint axes or mass properties unexpectedly under- or over-constrained. Measured: with the default Z-translation lock, core impulse joints diverge (a two-link chain reached 1.466 m anchor separation and 345 m/s within 300 steps); releasing translation while keeping X/Y rotation locks kept it within 0.2786 mm. See `crates\physics\README.md`.
- **RISK-007**: Directly using upstream crate releases does not expose every newly landed soft-body API and can make fork-versus-release comparisons ambiguous.
- **RISK-008**: [Rapier issue #1047](https://github.com/dimforge/rapier/issues/1047) was reproduced on the 0.36.1 baseline and is mitigated by the validated local solver patch. All 12 friction regressions pass; TASK-009 is no longer blocked by friction. Preserve these regressions across upstream updates, and measure the bounded anisotropic solve's cost during engine integration; this does not establish general solver stability or performance.
- **RISK-009**: The `v0.36.1` upstream tag and the published crate's recorded VCS commit differ, and the crate records `dirty: true`. The code and original manifest match after normalizing the library path; the normalized manifest has equivalent Cargo metadata. The published lockfile is not the consumer's lockfile, and the upstream workspace does not version its own; identical resolutions or a clean published tree are not established. The tag commit was selected as the local code base; see docs\dependencias.md.
- **ASSUMPTION-001**: Windows 10 or 11, a Vulkan-capable GPU, and stable Rust/Cargo are available for later implementation.
- **ASSUMPTION-002**: 60 Hz fixed simulation is adequate for initial gameplay, and later 120 Hz or variable substeps can be profile-driven.
- **ASSUMPTION-003**: A 2.5D side-on game can use 3D models and 3D physics without exposing full six-degree-of-freedom gameplay initially.

## 8. Related Specifications / Further Reading

- [Rapier documentation](https://rapier.rs/docs/)
- [Rapier soft-bodies and deformable colliders](https://rapier.rs/docs/user_guides/rust/soft_bodies/)
- [Rapier soft-body tearing and cutting](https://rapier.rs/docs/user_guides/rust/soft_body_tearing/)
- [Rapier upstream repository](https://github.com/dimforge/rapier)
- [Rapier changelog](https://github.com/dimforge/rapier/blob/master/CHANGELOG.md)
- [wgpu documentation](https://docs.rs/wgpu/latest/wgpu/)
- [winit documentation](https://docs.rs/winit/latest/winit/)
- [egui-winit documentation](https://docs.rs/egui-winit/latest/egui_winit/)
