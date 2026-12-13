//! Playground 3D interactivo para criatura deformable XPBD volumétrica (`--soft-playground`).

use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use flex_softbody::{
    BodyKind, CreatureInput, EyePose, STAGE_COUNT, STEP_DT, SoftMeshVertex, SoftPlaygroundWorld,
    VORTEX_CENTER,
};
use glam::{Quat, Vec3};
use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::{ElementState, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    keyboard::{KeyCode, PhysicalKey},
    window::{Window, WindowId},
};

use crate::{
    AppEvent,
    diorama::{DioramaShape, PointLight, SurfaceMaterial},
    render::{BlobMesh, BlobVertex, BoxPose, DebugLine, PerspectiveCamera, RenderVisuals, Renderer},
};

const TITLE: &str = "Softbody XPBD 3D | A/D: rodar | W/S: trepar | Espacio: saltar | E/Shift: pegar | C: ablandar | X: inflar | B: músculos | Q: cámara | R: reiniciar";
const RECORD_SIZE: [u32; 2] = [400, 225];
const CAPTURE_SHOT_SIZE: [u32; 2] = [1280, 720];

enum Mode {
    Interactive,
    CaptureDir(PathBuf),
    Record(PathBuf),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CameraView {
    Perspective3D,
    Closeup3D,
    Diorama25D,
}

impl CameraView {
    fn next(self) -> Self {
        match self {
            Self::Perspective3D => Self::Closeup3D,
            Self::Closeup3D => Self::Diorama25D,
            Self::Diorama25D => Self::Perspective3D,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Perspective3D => "3D",
            Self::Closeup3D => "3D cerca",
            Self::Diorama25D => "2.5D",
        }
    }
}

pub fn run(campaign: bool) -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().skip(2).collect();
    let mode = parse_mode(&args)?;
    let event_loop = EventLoop::<AppEvent>::with_user_event().build()?;
    let mut sim = SoftPlaygroundWorld::new();
    if campaign {
        sim.load_stage(0);
    }
    let com = sim.com().to_array();
    let mut app = SoftPlayground {
        proxy: event_loop.create_proxy(),
        window: None,
        renderer: None,
        sim,
        campaign,
        input: CreatureInput::default(),
        soften_held: false,
        inflate_held: false,
        left: false,
        right: false,
        up: false,
        down: false,
        paused: false,
        show_debug: false,
        camera_view: CameraView::Perspective3D,
        cam_x: com[0],
        cam_y: com[1],
        cam_lookahead_x: 0.0,
        last: Instant::now(),
        accumulator: 0.0,
        mode,
        recorder: None,
        record_steps: 0,
        shots_done: false,
        error: None,
    };
    event_loop.run_app(&mut app)?;
    if let Some(error) = app.error {
        return Err(error.into());
    }
    Ok(())
}

fn parse_mode(args: &[std::ffi::OsString]) -> Result<Mode, String> {
    match args {
        [] => Ok(Mode::Interactive),
        [flag, path] if flag == "--capture-dir" => Ok(Mode::CaptureDir(PathBuf::from(path))),
        [flag, path] if flag == "--record" => {
            let raw = path.to_str().ok_or("Ruta no Unicode")?;
            let valid = flex_agent::media::output_path(raw).map_err(|e| e.message)?;
            Ok(Mode::Record(valid))
        }
        _ => Err(
            "Uso: --soft-playground | --soft-campaign [--capture-dir DIR | --record ruta-nueva.png]"
                .into(),
        ),
    }
}

fn body_style(kind: BodyKind) -> (SurfaceMaterial, [f32; 4]) {
    match kind {
        BodyKind::Floor => (SurfaceMaterial::StoneFloor, [0.24, 0.22, 0.19, 1.0]),
        BodyKind::Stone => (SurfaceMaterial::PlainStone, [0.43, 0.41, 0.38, 1.0]),
        BodyKind::MossStone => (SurfaceMaterial::StonePlatform, [0.36, 0.45, 0.34, 1.0]),
        BodyKind::Ramp => (SurfaceMaterial::PlainStone, [0.48, 0.44, 0.38, 1.0]),
        BodyKind::WoodCrate => (SurfaceMaterial::Crate, [0.66, 0.44, 0.24, 1.0]),
        BodyKind::HeavyCrate => (SurfaceMaterial::IronCrate, [0.24, 0.28, 0.34, 1.0]),
        BodyKind::Brass => (SurfaceMaterial::RuinBrass, [0.78, 0.58, 0.25, 1.0]),
        BodyKind::Seesaw => (SurfaceMaterial::Crate, [0.74, 0.50, 0.24, 1.0]),
        BodyKind::Pendulum => (SurfaceMaterial::IronCrate, [0.28, 0.33, 0.40, 1.0]),
        BodyKind::Gate => (SurfaceMaterial::Crate, [0.70, 0.44, 0.22, 1.0]),
        BodyKind::FragileBrick => (SurfaceMaterial::PlainStone, [0.56, 0.40, 0.30, 1.0]),
        BodyKind::BridgePlank => (SurfaceMaterial::Crate, [0.58, 0.38, 0.22, 1.0]),
        BodyKind::WoodFloat => (SurfaceMaterial::Crate, [0.80, 0.58, 0.28, 1.0]),
        BodyKind::RubberBuoy => (SurfaceMaterial::PlainStone, [0.92, 0.24, 0.32, 1.0]),
        BodyKind::IronAnchor => (SurfaceMaterial::IronCrate, [0.22, 0.26, 0.32, 1.0]),
        BodyKind::Wavemaker => (SurfaceMaterial::BouncePad, [0.16, 0.74, 0.86, 1.0]),
        BodyKind::VortexDebris => (SurfaceMaterial::RuinBrass, [0.78, 0.64, 0.38, 1.0]),
    }
}

#[allow(clippy::too_many_arguments)]
fn push_soft_body_and_eyes(
    poses: &mut Vec<BoxPose>,
    mesh: Vec<SoftMeshVertex>,
    com: [f32; 3],
    eyes: [EyePose; 2],
    color: [f32; 4],
    liquid: bool,
    heavy: bool,
    facing_x: f32,
) {
    let vertices: Vec<BlobVertex> = mesh
        .into_iter()
        .map(|v| BlobVertex {
            position: [
                v.position[0] - com[0],
                v.position[1] - com[1],
                v.position[2] - com[2],
            ],
            normal: v.normal,
        })
        .collect();
    poses.push(BoxPose {
        position: com,
        rotation: [0.0, 0.0, 0.0, 1.0],
        half_extents: [1.0, 1.0, 1.0],
        blob: Some(BlobMesh {
            vertices,
            color,
            liquid,
            heavy,
            facing_x,
            no_shader_eyes: true,
        }),
        ..Default::default()
    });
    for eye in eyes {
        let r = eye.radius;
        poses.push(BoxPose {
            position: eye.sclera_pos,
            half_extents: [r, r, r],
            color: Some([0.96, 0.97, 0.99, 1.0]),
            material: SurfaceMaterial::EyeSclera,
            shape: DioramaShape::Sphere,
            casts_shadow: false,
            ..Default::default()
        });
        let pr = r * 0.56;
        poses.push(BoxPose {
            position: eye.pupil_pos,
            half_extents: [pr, pr, pr],
            color: Some([0.02, 0.02, 0.03, 1.0]),
            material: SurfaceMaterial::EyePupil,
            shape: DioramaShape::Sphere,
            casts_shadow: false,
            ..Default::default()
        });
    }
}

fn build_scene_geometry(
    sim: &SoftPlaygroundWorld,
    alpha: f32,
    input: CreatureInput,
    show_muscles: bool,
    show_adhesion: bool,
) -> (Vec<BoxPose>, BoxPose, Vec<DebugLine>, Vec<PointLight>) {
    let com = sim.com().to_array();
    let vel = sim.com_vel().to_array();
    let mut poses = Vec::with_capacity(64);
    let mut floor_pose = BoxPose {
        position: [26.0, -0.5, 0.0],
        rotation: [0.0, 0.0, 0.0, 1.0],
        half_extents: [34.0, 0.5, 2.2],
        color: Some([0.24, 0.22, 0.19, 1.0]),
        material: SurfaceMaterial::StoneFloor,
        casts_shadow: false,
        ..Default::default()
    };

    for body in sim.bodies(alpha) {
        if body.kind == BodyKind::Floor {
            floor_pose.position = body.position;
            floor_pose.rotation = body.rotation;
            floor_pose.half_extents = body.half_extents;
            continue;
        }
        let (material, color) = body_style(body.kind);
        poses.push(BoxPose {
            position: body.position,
            rotation: body.rotation,
            half_extents: body.half_extents,
            color: Some(color),
            material,
            shape: DioramaShape::BeveledBox,
            ..Default::default()
        });
    }

    // Visual brass tether linking the swinging 3D pendulum to the overhead beam
    let joint = sim.pendulum_pivot_line();
    let a = Vec3::from_array(joint.anchor_a);
    let b = Vec3::from_array(joint.anchor_b);
    let delta = b - a;
    let len = delta.length();
    if len > 0.05 {
        let dir = delta / len;
        let rot = Quat::from_rotation_arc(Vec3::Y, dir);
        poses.push(BoxPose {
            position: ((a + b) * 0.5).to_array(),
            rotation: rot.to_array(),
            half_extents: [0.045, len * 0.5, 0.045],
            color: Some([0.78, 0.58, 0.25, 1.0]),
            material: SurfaceMaterial::RuinBrass,
            shape: DioramaShape::Cylinder,
            casts_shadow: false,
            ..Default::default()
        });
    }

    // Goal shrine props on the final overhang ledge
    let (goal_center, goal_half) = sim.goal_bounds();
    let gx = goal_center[0];
    let base_y = goal_center[1] - goal_half[1];
    poses.push(BoxPose {
        position: [gx - 0.65, base_y + 0.9, -0.55],
        half_extents: [0.16, 0.9, 0.16],
        color: Some([0.82, 0.68, 0.34, 1.0]),
        material: SurfaceMaterial::GoalFrame,
        ..Default::default()
    });
    poses.push(BoxPose {
        position: [gx + 0.65, base_y + 0.9, -0.55],
        half_extents: [0.16, 0.9, 0.16],
        color: Some([0.82, 0.68, 0.34, 1.0]),
        material: SurfaceMaterial::GoalFrame,
        ..Default::default()
    });
    poses.push(BoxPose {
        position: [gx, base_y + 1.85, -0.55],
        half_extents: [0.85, 0.16, 0.20],
        color: Some([0.82, 0.68, 0.34, 1.0]),
        material: SurfaceMaterial::GoalFrame,
        ..Default::default()
    });
    poses.push(BoxPose {
        position: [gx, goal_center[1], 0.0],
        half_extents: [0.34, 0.52, 0.34],
        color: Some([0.96, 0.86, 0.34, 1.0]),
        material: SurfaceMaterial::GoalCore,
        shape: DioramaShape::Crystal,
        emissive: 1.85,
        casts_shadow: false,
        ..Default::default()
    });
    poses.push(BoxPose {
        position: [gx, goal_center[1], 0.0],
        half_extents: [0.75, 0.75, 0.75],
        color: Some([0.96, 0.82, 0.30, 0.24]),
        material: SurfaceMaterial::PickupAura,
        shape: DioramaShape::Sphere,
        emissive: 0.9,
        casts_shadow: false,
        ..Default::default()
    });

    // Visual brass suspension cables linking Zone 7 bridge planks
    for seg in sim.bridge_joint_lines(alpha) {
        let sa = Vec3::from_array(seg.start);
        let sb = Vec3::from_array(seg.end);
        let delta = sb - sa;
        let len = delta.length();
        if len > 0.02 {
            let rot = Quat::from_rotation_arc(Vec3::Y, delta / len);
            poses.push(BoxPose {
                position: ((sa + sb) * 0.5).to_array(),
                rotation: rot.to_array(),
                half_extents: [0.028, len * 0.5 + 0.03, 0.028],
                color: Some([0.84, 0.64, 0.28, 1.0]),
                material: SurfaceMaterial::RuinBrass,
                shape: DioramaShape::Cylinder,
                casts_shadow: false,
                ..Default::default()
            });
        }
    }

    // Deformed volumetric player + autonomous coral-magenta companion soft-body
    let (blob_color, liquid, heavy) = if input.soften {
        ([0.04, 0.44, 0.88, 1.0], true, false)
    } else if input.inflate {
        ([0.88, 0.36, 0.05, 1.0], false, true)
    } else {
        ([0.04, 0.48, 0.14, 1.0], false, false)
    };
    let facing_x = if vel[0].abs() > 0.15 {
        vel[0].signum()
    } else {
        1.0
    };
    push_soft_body_and_eyes(
        &mut poses,
        sim.render_mesh(alpha),
        com,
        sim.eye_poses(alpha),
        blob_color,
        liquid,
        heavy,
        facing_x,
    );
    let comp_com = sim.companion_com();
    push_soft_body_and_eyes(
        &mut poses,
        sim.companion_render_mesh(alpha),
        comp_com,
        sim.companion_eye_poses(alpha),
        [0.92, 0.14, 0.46, 1.0],
        false,
        false,
        if com[0] >= comp_com[0] { 1.0 } else { -1.0 },
    );

    let mut lines = Vec::new();
    // Physical 3D volumetric sticky tendrils & glowing contact menisci on wall/ceiling/pendulum
    for tendril in sim.adhesion_tendrils(alpha) {
        let p_node = Vec3::from_array(tendril.node_pos);
        let p_wall = Vec3::from_array(tendril.wall_pos);
        let delta = p_wall - p_node;
        let len = delta.length();
        if len > 0.02 {
            let dir = delta / len;
            let rot = if dir.y < -0.999 {
                Quat::from_rotation_x(std::f32::consts::PI)
            } else {
                Quat::from_rotation_arc(Vec3::Y, dir)
            };
            let r = 0.042 + 0.026 * (1.0 - tendril.tension);
            poses.push(BoxPose {
                position: ((p_node + p_wall) * 0.5).to_array(),
                rotation: rot.to_array(),
                half_extents: [r, len * 0.5 + 0.02, r],
                color: Some(blob_color),
                material: SurfaceMaterial::StickyGel,
                shape: DioramaShape::HourglassStrand,
                emissive: 0.70 + 0.75 * tendril.tension,
                casts_shadow: false,
                ..Default::default()
            });
        }
        poses.push(BoxPose {
            position: tendril.wall_pos,
            half_extents: [0.064, 0.064, 0.064],
            color: Some(blob_color),
            material: SurfaceMaterial::StickyGel,
            shape: DioramaShape::Sphere,
            emissive: 1.55,
            casts_shadow: false,
            ..Default::default()
        });
    }

    // Passive viscous peel filaments & meniscus beads on surface liftoff (hourglass liquid bridge)
    for strand in sim.viscous_peel_strands(alpha) {
        let p_surf = Vec3::from_array(strand.surface_pos);
        let p_raw = Vec3::from_array(strand.node_pos);
        let to_surf = p_surf - p_raw;
        let raw_len = to_surf.length();
        if raw_len > 0.03 {
            let dir = to_surf / raw_len;
            // Anchor bridge slightly inside the jelly skin so hourglass suction cone melts cleanly into belly
            let p_node = p_raw + dir * (flex_softbody::NODE_RADIUS * 0.35).min(raw_len * 0.30);
            let delta = p_surf - p_node;
            let len = delta.length();
            if len > 0.025 {
                let rot = if dir.y < -0.999 {
                    Quat::from_rotation_x(std::f32::consts::PI)
                } else {
                    Quat::from_rotation_arc(Vec3::Y, dir)
                };
                let r = 0.036 + 0.032 * (1.0 - strand.tension);
                let mut color = strand.color;
                color[3] = 0.88 * (1.0 - 0.30 * strand.tension);
                poses.push(BoxPose {
                    position: ((p_node + p_surf) * 0.5).to_array(),
                    rotation: rot.to_array(),
                    half_extents: [r, len * 0.5 + 0.008, r],
                    color: Some(color),
                    material: SurfaceMaterial::SlimeDroplet,
                    shape: DioramaShape::HourglassStrand,
                    casts_shadow: false,
                    ..Default::default()
                });
                let bead_r = 0.028 * (1.0 - 0.35 * strand.tension);
                poses.push(BoxPose {
                    position: strand.surface_pos,
                    half_extents: [bead_r, bead_r * 0.55, bead_r],
                    color: Some(color),
                    material: SurfaceMaterial::SlimeDroplet,
                    shape: DioramaShape::Teardrop,
                    casts_shadow: false,
                    ..Default::default()
                });
            }
        }
    }

    // Ballistic & wall-dripping teardrop mucus globs
    for droplet in sim.slime_droplets(alpha) {
        let vel = Vec3::from_array(droplet.velocity);
        let speed = vel.length();
        let (rot, stretch_y) = if speed > 0.25 {
            let v_dir = vel / speed;
            let q = if v_dir.y < -0.999 {
                Quat::from_rotation_x(std::f32::consts::PI)
            } else {
                Quat::from_rotation_arc(Vec3::Y, v_dir)
            };
            (q, (1.15 + speed * 0.14).clamp(1.15, 2.15))
        } else {
            (Quat::IDENTITY, 1.1)
        };
        let mut color = droplet.color;
        color[3] = droplet.alpha;
        let r = droplet.radius;
        poses.push(BoxPose {
            position: droplet.position,
            rotation: rot.to_array(),
            half_extents: [r * 0.92, r * stretch_y, r * 0.92],
            color: Some(color),
            material: SurfaceMaterial::SlimeDroplet,
            shape: DioramaShape::Teardrop,
            casts_shadow: false,
            ..Default::default()
        });
    }

    // Surface-anchored glossy wet slime trails & impact splat puddles
    for decal in sim.slime_decals(alpha) {
        let normal = Vec3::from_array(decal.normal).normalize_or(Vec3::Y);
        let rot = if normal.y < -0.999 {
            Quat::from_rotation_x(std::f32::consts::PI)
        } else {
            Quat::from_rotation_arc(Vec3::Y, normal)
        };
        let mut color = decal.color;
        color[3] = decal.alpha;
        poses.push(BoxPose {
            position: (Vec3::from_array(decal.position) + normal * (decal.thickness * 0.22)).to_array(),
            rotation: rot.to_array(),
            half_extents: [decal.radius * decal.stretch_x, decal.thickness, decal.radius],
            color: Some(color),
            material: SurfaceMaterial::SlimeTrail,
            shape: DioramaShape::Sphere,
            emissive: decal.seed,
            casts_shadow: false,
            ..Default::default()
        });
    }

    // Translucent shimmering water basin (rendered after opaque terrain & creature via water_boxes pass)
    let (water_center, water_half) = sim.water_bounds();
    poses.push(BoxPose {
        position: water_center,
        half_extents: water_half,
        color: Some([0.08, 0.56, 0.72, 0.48]),
        material: SurfaceMaterial::Water,
        shape: DioramaShape::BeveledBox,
        emissive: 1.0,
        casts_shadow: false,
        ..Default::default()
    });

    if show_muscles {
        for seg in sim.muscle_lines(alpha) {
            lines.push(DebugLine {
                start: seg.start,
                end: seg.end,
                color: seg.color,
            });
        }
    }
    if show_debug_lines(show_muscles, show_adhesion) {
        for seg in sim.adhesion_lines(alpha) {
            lines.push(DebugLine {
                start: seg.start,
                end: seg.end,
                color: seg.color,
            });
        }
    }

    // Zone 8 helical wind vortex currents + drifting glowing dust motes (zero solid shell)
    let (vc, vr, _) = sim.vortex_info();
    let sim_t = sim.telemetry().steps as f32 * STEP_DT;
    let vortex_y = vc[1] + 0.30;
    poses.push(BoxPose {
        position: [vc[0], vortex_y, vc[2]],
        half_extents: [vr * 0.52, vr * 0.42, vr * 0.52],
        color: Some([0.22, 0.74, 1.0, 0.22]),
        material: SurfaceMaterial::PickupAura,
        shape: DioramaShape::Sphere,
        emissive: 1.35,
        casts_shadow: false,
        ..Default::default()
    });
    poses.push(BoxPose {
        position: [vc[0], vortex_y, vc[2]],
        half_extents: [vr * 0.34, vr * 0.30, vr * 0.34],
        color: Some([0.48, 0.94, 1.0, 0.26]),
        material: SurfaceMaterial::PickupAura,
        shape: DioramaShape::Sphere,
        emissive: 1.55,
        casts_shadow: false,
        ..Default::default()
    });
    for mote in 0..5_usize {
        let frac = mote as f32 / 5.0;
        let angle = sim_t * 3.4 + frac * std::f32::consts::TAU;
        let orbit_r = 1.1 + 1.15 * (frac * 2.3 + sim_t * 0.6).sin().abs();
        poses.push(BoxPose {
            position: [
                vc[0] + orbit_r * angle.cos(),
                vortex_y + 0.95 * (angle * 0.5 + frac * 3.0).sin(),
                0.75 * (angle * 1.5).sin(),
            ],
            half_extents: [0.055, 0.055, 0.055],
            color: Some([0.62, 0.96, 1.0, 1.0]),
            material: SurfaceMaterial::GoalCore,
            shape: DioramaShape::Sphere,
            emissive: 1.85,
            casts_shadow: false,
            ..Default::default()
        });
    }

    let blob_light_col = if input.soften {
        [0.14, 0.64, 1.0]
    } else if input.inflate {
        [1.0, 0.54, 0.14]
    } else {
        [0.18, 0.88, 0.36]
    };
    let zone_light = if com[0] > 64.0 {
        PointLight {
            position: [VORTEX_CENTER[0], VORTEX_CENTER[1], 1.6],
            radius: 9.0,
            color: [0.42, 0.88, 1.0],
            intensity: 1.85,
        }
    } else if com[0] > 41.0 {
        PointLight {
            position: [52.0, 2.2, 1.4],
            radius: 8.5,
            color: [0.24, 0.86, 0.96],
            intensity: 1.65,
        }
    } else {
        PointLight {
            position: [11.4, 2.5, 1.5],
            radius: 6.0,
            color: [0.98, 0.76, 0.42],
            intensity: 1.3,
        }
    };
    let lights = vec![
        PointLight {
            position: [com[0], com[1] + 0.55, 1.35],
            radius: 4.5,
            color: blob_light_col,
            intensity: 0.95,
        },
        PointLight {
            position: [gx, goal_center[1] + 0.2, 0.8],
            radius: 6.5,
            color: [1.0, 0.82, 0.34],
            intensity: 2.2,
        },
        zone_light,
        PointLight {
            position: [comp_com[0], comp_com[1] + 0.55, 1.25],
            radius: 5.5,
            color: [0.96, 0.24, 0.58],
            intensity: 0.55,
        },
    ];

    (poses, floor_pose, lines, lights)
}

fn show_debug_lines(show_muscles: bool, show_adhesion: bool) -> bool {
    show_muscles || show_adhesion
}

fn camera_for(cam_x: f32, cam_y: f32, view: CameraView) -> PerspectiveCamera {
    match view {
        CameraView::Perspective3D => PerspectiveCamera {
            eye: [cam_x - 2.2, (cam_y + 2.4).max(2.6), 8.2],
            target: [cam_x + 0.7, cam_y + 0.25, 0.0],
            fov_y_radians: 38.0_f32.to_radians(),
            ortho_half_height: None,
        },
        CameraView::Closeup3D => PerspectiveCamera {
            eye: [cam_x - 1.25, (cam_y + 1.05).max(1.1), 4.1],
            target: [cam_x + 0.15, cam_y + 0.05, 0.0],
            fov_y_radians: 38.0_f32.to_radians(),
            ortho_half_height: None,
        },
        CameraView::Diorama25D => PerspectiveCamera {
            eye: [cam_x - 1.6, (cam_y + 3.1).max(3.3), 14.0],
            target: [cam_x, (cam_y + 0.35).max(0.75), 0.0],
            fov_y_radians: 24.0_f32.to_radians(),
            ortho_half_height: Some(3.7),
        },
    }
}

fn scripted_record_input(step: u64, sim: &mut SoftPlaygroundWorld) -> Option<CreatureInput> {
    if step == 85 {
        sim.place_creature([9.4, 2.2, 0.0]);
    } else if step == 145 {
        sim.place_creature([16.5, 2.0, 0.0]);
    } else if step == 205 {
        sim.place_creature([29.35, 2.0, 0.0]);
    } else if step == 265 {
        sim.place_creature([42.2, 0.85, 0.0]);
    } else if step == 325 {
        sim.place_creature([50.2, 1.4, 0.0]);
    } else if step == 400 {
        sim.place_creature([61.5, 3.0, 0.0]);
    } else if step == 470 {
        sim.load_stage(2);
        sim.place_creature([70.6, 2.45, 0.0]);
    }
    let input = match step {
        0..=28 => CreatureInput::default(),
        29..=84 => CreatureInput {
            move_x: 1.0,
            ..Default::default()
        },
        85..=144 => CreatureInput {
            move_x: 1.0,
            inflate: step >= 105,
            ..Default::default()
        },
        145..=204 => CreatureInput {
            move_x: 1.0,
            soften: true,
            ..Default::default()
        },
        205..=264 => CreatureInput {
            move_x: 1.0,
            move_y: 1.0,
            sticky: true,
            ..Default::default()
        },
        265..=324 => CreatureInput {
            move_x: 1.0,
            inflate: true,
            ..Default::default()
        },
        325..=399 => CreatureInput {
            move_x: 1.0,
            soften: true,
            ..Default::default()
        },
        400..=469 => CreatureInput {
            move_x: 0.4,
            inflate: true,
            ..Default::default()
        },
        _ => CreatureInput {
            move_x: 0.65,
            soften: true,
            ..Default::default()
        },
    };
    Some(input)
}

fn write_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
    let bytes = flex_agent::media::encode_png(width, height, rgba);
    fs::write(path, bytes).map_err(|e| format!("Error escribiendo {}: {e}", path.display()))
}

struct SoftPlayground {
    proxy: EventLoopProxy<AppEvent>,
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    sim: SoftPlaygroundWorld,
    campaign: bool,
    input: CreatureInput,
    soften_held: bool,
    inflate_held: bool,
    left: bool,
    right: bool,
    up: bool,
    down: bool,
    paused: bool,
    show_debug: bool,
    camera_view: CameraView,
    cam_x: f32,
    cam_y: f32,
    cam_lookahead_x: f32,
    last: Instant,
    accumulator: f64,
    mode: Mode,
    recorder: Option<flex_agent::media::Recorder>,
    record_steps: u64,
    shots_done: bool,
    error: Option<String>,
}

impl SoftPlayground {
    fn select_stage(&mut self, stage: usize) {
        self.sim.load_stage(stage);
        self.reset_camera_and_input();
    }

    fn reset_camera_and_input(&mut self) {
        let com = self.sim.com().to_array();
        self.cam_x = com[0];
        self.cam_y = com[1];
        self.cam_lookahead_x = 0.0;
        self.input = CreatureInput::default();
        self.soften_held = false;
        self.inflate_held = false;
        self.left = false;
        self.right = false;
        self.up = false;
        self.down = false;
        self.accumulator = 0.0;
    }

    fn fail(&mut self, event_loop: &ActiveEventLoop, error: String) {
        eprintln!("{error}");
        self.error = Some(error);
        event_loop.exit();
    }

    fn run_capture_dir(&mut self, dir: &Path) -> Result<(), String> {
        fs::create_dir_all(dir)
            .map_err(|e| format!("No se pudo crear {}: {e}", dir.display()))?;
        let renderer = self.renderer.as_mut().ok_or("Renderer no inicializado")?;

        struct ShotSpec {
            filename: &'static str,
            stage: Option<usize>,
            start: Option<[f32; 3]>,
            steps: usize,
            input: CreatureInput,
            closeup: bool,
            show_muscles: bool,
            show_adhesion: bool,
            eye_offset: [f32; 3],
            target_offset: [f32; 3],
        }

        let shots = [
            ShotSpec {
                filename: "01_landing_bulge.png",
                stage: None,
                start: Some([-2.0, 2.6, 0.0]),
                steps: 42,
                input: CreatureInput::default(),
                closeup: true,
                show_muscles: false,
                show_adhesion: false,
                eye_offset: [-1.15, 0.75, 3.2],
                target_offset: [0.05, -0.05, 0.0],
            },
            ShotSpec {
                filename: "02_seesaw_tilt.png",
                stage: None,
                start: Some([9.5, 2.2, 0.0]),
                steps: 90,
                input: CreatureInput {
                    move_x: 1.0,
                    inflate: true,
                    ..Default::default()
                },
                closeup: false,
                show_muscles: false,
                show_adhesion: false,
                eye_offset: [-1.8, 2.2, 7.2],
                target_offset: [0.8, -0.2, 0.0],
            },
            ShotSpec {
                filename: "03_funnel_squeeze.png",
                stage: None,
                start: Some([16.5, 2.0, 0.0]),
                steps: 38,
                input: CreatureInput {
                    move_x: 1.0,
                    soften: true,
                    ..Default::default()
                },
                closeup: true,
                show_muscles: false,
                show_adhesion: false,
                eye_offset: [-0.65, 0.32, 4.15],
                target_offset: [0.25, -0.04, 0.0],
            },
            ShotSpec {
                filename: "04_crate_gate_smash.png",
                stage: None,
                start: Some([22.8, 0.55, 0.0]),
                steps: 22,
                input: CreatureInput {
                    move_x: 1.0,
                    inflate: true,
                    ..Default::default()
                },
                closeup: false,
                show_muscles: false,
                show_adhesion: false,
                eye_offset: [-1.8, 1.6, 6.6],
                target_offset: [1.3, 0.25, 0.0],
            },
            ShotSpec {
                filename: "05_sticky_climb_pendulum.png",
                stage: None,
                start: Some([29.35, 2.0, 0.0]),
                steps: 125,
                input: CreatureInput {
                    move_x: 1.0,
                    move_y: 1.0,
                    sticky: true,
                    ..Default::default()
                },
                closeup: false,
                show_muscles: false,
                show_adhesion: false,
                eye_offset: [-1.45, 1.55, 5.4],
                target_offset: [0.95, 0.35, 0.0],
            },
            ShotSpec {
                filename: "06_brick_wall_shatter.png",
                stage: None,
                start: Some([42.2, 0.85, 0.0]),
                steps: 105,
                input: CreatureInput {
                    move_x: 1.0,
                    inflate: true,
                    ..Default::default()
                },
                closeup: false,
                show_muscles: false,
                show_adhesion: false,
                eye_offset: [-1.7, 1.75, 6.2],
                target_offset: [1.0, 0.15, 0.0],
            },
            ShotSpec {
                filename: "07_water_basin_dive.png",
                stage: None,
                start: Some([50.2, 1.4, 0.0]),
                steps: 44,
                input: CreatureInput {
                    move_x: 1.0,
                    soften: true,
                    ..Default::default()
                },
                closeup: false,
                show_muscles: false,
                show_adhesion: false,
                eye_offset: [-1.3, 1.65, 6.4],
                target_offset: [0.4, -0.1, 0.0],
            },
            ShotSpec {
                filename: "08_wavemaker_buoyancy.png",
                stage: Some(1),
                start: Some([50.2, 1.45, 0.0]),
                steps: 165,
                input: CreatureInput {
                    inflate: true,
                    ..Default::default()
                },
                closeup: false,
                show_muscles: false,
                show_adhesion: false,
                eye_offset: [1.1, 1.45, 7.6],
                target_offset: [2.0, -0.15, 0.0],
            },
            ShotSpec {
                filename: "09_tearable_bridge.png",
                stage: Some(1),
                start: Some([61.5, 3.0, 0.0]),
                steps: 68,
                input: CreatureInput {
                    move_x: 0.4,
                    inflate: true,
                    ..Default::default()
                },
                closeup: false,
                show_muscles: false,
                show_adhesion: false,
                eye_offset: [-1.2, 2.0, 8.6],
                target_offset: [0.3, -0.1, 0.0],
            },
            ShotSpec {
                filename: "10_vortex_companion_shrine.png",
                stage: Some(2),
                start: Some([70.9, 2.75, 0.0]),
                steps: 28,
                input: CreatureInput {
                    move_x: 0.05,
                    soften: true,
                    ..Default::default()
                },
                closeup: false,
                show_muscles: false,
                show_adhesion: false,
                eye_offset: [1.4, 2.1, 11.4],
                target_offset: [2.2, 0.35, 0.0],
            },
            ShotSpec {
                filename: "11_viscous_slime_trail.png",
                stage: None,
                start: Some([-2.0, 2.2, 0.0]),
                steps: 95,
                input: CreatureInput {
                    move_x: 1.0,
                    ..Default::default()
                },
                closeup: true,
                show_muscles: false,
                show_adhesion: false,
                eye_offset: [-1.85, 1.25, 4.5],
                target_offset: [-0.75, -0.25, 0.0],
            },
        ];

        for shot in shots {
            self.sim.reset();
            if let Some(st) = shot.stage {
                self.sim.load_stage(st);
            }
            if let Some(pos) = shot.start {
                self.sim.place_creature(pos);
            }
            self.sim.set_input(shot.input);
            for _ in 0..shot.steps {
                self.sim.step()?;
            }
            let com = self.sim.com().to_array();
            let focus_x = com[0];
            renderer.set_camera_focus_x(focus_x)?;
            let view = if shot.closeup {
                CameraView::Closeup3D
            } else {
                CameraView::Perspective3D
            };
            let mut cam = camera_for(focus_x, com[1], view);
            cam.eye = [
                com[0] + shot.eye_offset[0],
                (com[1] + shot.eye_offset[1]).max(0.85),
                shot.eye_offset[2],
            ];
            cam.target = [
                com[0] + shot.target_offset[0],
                com[1] + shot.target_offset[1],
                shot.target_offset[2],
            ];
            let (poses, floor, lines, lights) = build_scene_geometry(
                &self.sim,
                1.0,
                shot.input,
                shot.show_muscles,
                shot.show_adhesion,
            );
            let visuals = RenderVisuals {
                lighting: None,
                theme: flex_scene::VisualTheme::Diorama,
                time_seconds: self.sim.telemetry().steps as f32 * STEP_DT,
                point_lights: &lights,
                bounds_x: [-12.0, 86.0],
                perspective: Some(cam),
            };
            let cap = renderer
                .capture_with_visuals(&poses, Some(floor), &lines, visuals, CAPTURE_SHOT_SIZE, false)
                .map_err(|e| format!("Captura {}: {e:?}", shot.filename))?;
            let out_path = dir.join(shot.filename);
            write_png(&out_path, CAPTURE_SHOT_SIZE[0], CAPTURE_SHOT_SIZE[1], &cap.rgba)?;
            let t = self.sim.telemetry();
            println!(
                "Captura {} | com=({:.2}, {:.2}, {:.2}) | bridge_broken={} | vortex={} | comp=({:.2},{:.2})",
                out_path.display(),
                t.com[0],
                t.com[1],
                t.com[2],
                t.broken_bridge_links,
                t.vortex_active_nodes,
                t.companion_com[0],
                t.companion_com[1],
            );
        }
        Ok(())
    }

    fn draw(&mut self) -> Result<bool, String> {
        if let Mode::CaptureDir(dir) = &self.mode {
            if !self.shots_done {
                let dir = dir.clone();
                self.run_capture_dir(&dir)?;
                self.shots_done = true;
            }
            return Ok(true);
        }

        let recording = matches!(self.mode, Mode::Record(_));
        let now = Instant::now();
        let elapsed = now.duration_since(self.last).as_secs_f64().min(0.1);
        self.last = now;

        if recording && self.recorder.is_none() {
            let record_path = match &self.mode {
                Mode::Record(path) => path.clone(),
                _ => unreachable!(),
            };
            let com = self.sim.com().to_array();
            self.cam_x = com[0];
            self.cam_y = com[1];
            let cam = camera_for(self.cam_x, self.cam_y, CameraView::Perspective3D);
            let (poses, floor, lines, lights) =
                build_scene_geometry(&self.sim, 1.0, self.input, false, false);
            let visuals = RenderVisuals {
                lighting: None,
                theme: flex_scene::VisualTheme::Diorama,
                time_seconds: 0.0,
                point_lights: &lights,
                bounds_x: [-12.0, 86.0],
                perspective: Some(cam),
            };
            let renderer = self.renderer.as_mut().ok_or("Renderer no inicializado")?;
            renderer.set_camera_focus_x(self.cam_x)?;
            let first = renderer
                .capture_with_visuals(&poses, Some(floor), &lines, visuals, RECORD_SIZE, false)
                .map_err(|e| format!("Captura inicial APNG: {e:?}"))?;
            self.recorder = Some(
                flex_agent::media::Recorder::new(
                    record_path,
                    RECORD_SIZE,
                    4,
                    f64::from(STEP_DT),
                    0,
                    &first.rgba,
                )
                .map_err(|e| e.message)?,
            );
        }

        if !self.paused {
            self.accumulator += if recording {
                4.0 * f64::from(STEP_DT)
            } else {
                elapsed
            };
            while self.accumulator >= f64::from(STEP_DT) {
                if recording
                    && let Some(script_in) =
                        scripted_record_input(self.record_steps, &mut self.sim)
                {
                    self.input = script_in;
                }
                self.sim.set_input(self.input);
                self.sim.step()?;
                if recording {
                    self.record_steps += 1;
                }
                if let Some(recorder) = &mut self.recorder {
                    recorder.advanced(1);
                }
                self.accumulator -= f64::from(STEP_DT);
            }
        }

        let com = self.sim.com().to_array();
        let interactive = matches!(self.mode, Mode::Interactive);
        if interactive && com[1] < -5.5 {
            if self.campaign {
                let stage = self.sim.current_stage();
                self.select_stage(stage);
            } else if com[0] > 55.0 {
                self.sim.place_creature([55.6, 2.3, 0.0]);
                self.reset_camera_and_input();
            } else {
                self.sim.reset();
                self.reset_camera_and_input();
            }
        }
        let com = self.sim.com().to_array();
        let vel = self.sim.com_vel().to_array();
        if recording && (com[0] - self.cam_x).abs() > 3.0 {
            self.cam_x = com[0];
            self.cam_y = com[1];
            self.cam_lookahead_x = 0.0;
        } else {
            let target_look = (vel[0] * 0.22).clamp(-1.4, 1.4);
            self.cam_lookahead_x += (target_look - self.cam_lookahead_x) * 0.08;
            self.cam_x += (com[0] + self.cam_lookahead_x - self.cam_x) * 0.15;
            let dy = com[1] - self.cam_y;
            let y_blend = if dy.abs() > 0.45 { 0.14 } else { 0.04 };
            self.cam_y += dy * y_blend;
        }

        let alpha = if self.paused || recording {
            1.0
        } else {
            (self.accumulator / f64::from(STEP_DT)) as f32
        };
        let t = self.sim.telemetry();
        let cam = camera_for(self.cam_x, self.cam_y, self.camera_view);
        let (poses, floor, lines, lights) = build_scene_geometry(
            &self.sim,
            alpha,
            self.input,
            self.show_debug,
            self.show_debug,
        );
        let visuals = RenderVisuals {
            lighting: None,
            theme: flex_scene::VisualTheme::Diorama,
            time_seconds: t.steps as f32 * STEP_DT,
            point_lights: &lights,
            bounds_x: [-12.0, 86.0],
            perspective: Some(cam),
        };
        let renderer = self.renderer.as_mut().ok_or("Renderer no inicializado")?;
        renderer.set_camera_focus_x(self.cam_x)?;
        renderer.render_with_visuals(&poses, Some(floor.clone()), &lines, visuals, |_, _| {})?;

        if let Some(recorder) = &mut self.recorder
            && recorder.frame_due()
        {
            let frame = renderer
                .capture_with_visuals(&poses, Some(floor), &lines, visuals, RECORD_SIZE, false)
                .map_err(|e| format!("Captura APNG: {e:?}"))?;
            recorder.push(&frame.rgba).map_err(|e| e.message)?;
        }

        if recording && self.record_steps >= 560 {
            let summary = self
                .recorder
                .take()
                .ok_or("Grabación ausente")?
                .finish(self.record_steps)
                .map_err(|e| e.message)?;
            println!("{summary}");
            return Ok(true);
        }

        if let Some(window) = &self.window {
            let stage_tag = if self.campaign {
                let st = self.sim.stage_info();
                let won = if self.sim.stage_won() {
                    " | ¡META! (Enter: siguiente)"
                } else {
                    ""
                };
                format!("[Fase {}/{}: {}]{} | ", st.index + 1, STAGE_COUNT, st.title, won)
            } else {
                String::new()
            };
            window.set_title(&format!(
                "{}Softbody XPBD 3D [{}] | x={:.2} y={:.2} | enlaces={} puente_roto={} | {:.0} us/sub{}",
                stage_tag,
                self.camera_view.label(),
                t.com[0],
                t.com[1],
                t.bond_count,
                t.broken_bridge_links,
                t.substep_us,
                if self.paused { " | PAUSA" } else { "" }
            ));
        }
        Ok(false)
    }
}

impl ApplicationHandler<AppEvent> for SoftPlayground {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let result = (|| {
            let window = Arc::new(
                event_loop
                    .create_window(
                        Window::default_attributes()
                            .with_title(TITLE)
                            .with_inner_size(LogicalSize::new(1280, 720)),
                    )
                    .map_err(|e| e.to_string())?,
            );
            let renderer = pollster::block_on(Renderer::new(window.clone(), self.proxy.clone()))?;
            self.window = Some(window);
            self.renderer = Some(renderer);
            self.last = Instant::now();
            Ok::<_, String>(())
        })();
        if let Err(error) = result {
            self.fail(event_loop, error);
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: AppEvent) {
        if let AppEvent::RendererError(error) = event {
            self.fail(event_loop, error);
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let interactive = matches!(self.mode, Mode::Interactive);
        match event {
            WindowEvent::CloseRequested => {
                if !interactive {
                    self.fail(event_loop, "Grabación o captura interrumpida".into());
                } else {
                    event_loop.exit();
                }
            }
            WindowEvent::Resized(size) => {
                if let Some(renderer) = &mut self.renderer
                    && let Err(error) = renderer.resize(size)
                {
                    self.fail(event_loop, error);
                }
            }
            WindowEvent::Focused(false) => {
                self.left = false;
                self.right = false;
                self.up = false;
                self.down = false;
                self.soften_held = false;
                self.inflate_held = false;
                self.input = CreatureInput::default();
            }
            WindowEvent::KeyboardInput { event, .. } if !event.repeat && interactive => {
                let down = event.state == ElementState::Pressed;
                match event.physical_key {
                    PhysicalKey::Code(KeyCode::KeyA | KeyCode::ArrowLeft) => self.left = down,
                    PhysicalKey::Code(KeyCode::KeyD | KeyCode::ArrowRight) => self.right = down,
                    PhysicalKey::Code(KeyCode::KeyW | KeyCode::ArrowUp) => self.up = down,
                    PhysicalKey::Code(KeyCode::KeyS | KeyCode::ArrowDown) => self.down = down,
                    PhysicalKey::Code(KeyCode::Space) => self.input.jump = down,
                    PhysicalKey::Code(
                        KeyCode::KeyE | KeyCode::ShiftLeft | KeyCode::ShiftRight,
                    ) => self.input.sticky = down,
                    PhysicalKey::Code(
                        KeyCode::KeyC | KeyCode::ControlLeft | KeyCode::ControlRight,
                    ) => {
                        self.soften_held = down;
                        self.input.soften = down;
                        self.input.inflate = !down && self.inflate_held;
                    }
                    PhysicalKey::Code(KeyCode::KeyX | KeyCode::KeyF) => {
                        self.inflate_held = down;
                        self.input.inflate = down;
                        self.input.soften = !down && self.soften_held;
                    }
                    PhysicalKey::Code(KeyCode::KeyB) if down => self.show_debug = !self.show_debug,
                    PhysicalKey::Code(KeyCode::KeyQ | KeyCode::KeyV) if down => {
                        self.camera_view = self.camera_view.next();
                    }
                    PhysicalKey::Code(KeyCode::KeyP) if down => self.paused = !self.paused,
                    PhysicalKey::Code(KeyCode::Digit1) if down && self.campaign => {
                        self.select_stage(0);
                    }
                    PhysicalKey::Code(KeyCode::Digit2) if down && self.campaign => {
                        self.select_stage(1);
                    }
                    PhysicalKey::Code(KeyCode::Digit3) if down && self.campaign => {
                        self.select_stage(2);
                    }
                    PhysicalKey::Code(KeyCode::Enter) if down && self.campaign && self.sim.stage_won() => {
                        let next = (self.sim.current_stage() + 1) % STAGE_COUNT;
                        self.select_stage(next);
                    }
                    PhysicalKey::Code(KeyCode::KeyR) if down => {
                        self.sim.reset();
                        self.reset_camera_and_input();
                    }
                    PhysicalKey::Code(KeyCode::Escape) if down => event_loop.exit(),
                    _ => {}
                }
                self.input.move_x = f32::from(self.right) - f32::from(self.left);
                self.input.move_y = f32::from(self.up) - f32::from(self.down);
            }
            WindowEvent::RedrawRequested => match self.draw() {
                Ok(true) => event_loop.exit(),
                Ok(false) => {}
                Err(error) => self.fail(event_loop, error),
            },
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        event_loop.set_control_flow(ControlFlow::WaitUntil(
            Instant::now() + crate::FRAME_INTERVAL,
        ));
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }
}
