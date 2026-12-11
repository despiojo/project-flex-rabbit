use rapier3d::prelude::*;
use std::fmt::Write as _;
use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const DT: f32 = 1.0 / 60.0;
const STEPS: usize = 3_600;
const REST_RADIUS: f32 = 0.68;
const CORE_RADIUS: f32 = 0.22;
const RIM_RADIUS: f32 = 0.15;
const SQUEEZE_SCALE: f32 = 0.55;
const FLOOR_GROUP: InteractionGroups =
    InteractionGroups::new(Group::GROUP_2, Group::GROUP_1, InteractionTestMode::And);
const BODY_GROUP: InteractionGroups =
    InteractionGroups::new(Group::GROUP_1, Group::GROUP_2, InteractionTestMode::And);

#[derive(Clone, Copy)]
struct Spring {
    handle: ImpulseJointHandle,
    body1: RigidBodyHandle,
    body2: RigidBodyHandle,
    rest: f32,
}

fn rim_y_span(blob: &Blob) -> f32 {
    let (mut min_y, mut max_y) = (f32::INFINITY, f32::NEG_INFINITY);
    for handle in &blob.rim {
        let y = blob.world.bodies[*handle].translation().y;
        min_y = min_y.min(y);
        max_y = max_y.max(y);
    }
    max_y - min_y
}

struct Blob {
    world: PhysicsWorld,
    core: RigidBodyHandle,
    rim: Vec<RigidBodyHandle>,
    colliders: Vec<ColliderHandle>,
    springs: Vec<Spring>,
}

#[derive(Default)]
struct Measurements {
    max_stretch: f32,
    stretch_sum: f64,
    stretch_samples: usize,
    max_speed: f32,
    min_speed: f32,
    stop_distance: Option<f32>,
    jump_apex: Option<f32>,
    final_x: f32,
    final_speed: f32,
    rim_y_span: f32,
    wall_time: Duration,
    frames: Vec<String>,
}

#[derive(Clone, Copy)]
enum Course {
    Flat,
    Gap { squeeze: bool },
    StepEdge,
}

fn main() -> Result<(), String> {
    let trace_path = std::env::args_os().nth(1).map(PathBuf::from);
    if std::env::args_os().len() > 2 {
        return Err("usage: blob-experiment [trace-output-path]".into());
    }

    let mut best: Option<(usize, f32, Measurements)> = None;
    println!(
        "variant,rim_balls,stiffness_N_per_m,finite,no_quarantine,max_stretch_ratio,mean_stretch_ratio,max_speed_mps,min_speed_mps,stop_distance_m,jump_apex_m,us_per_step"
    );
    for rim_count in [8, 12] {
        for stiffness in [200.0, 800.0] {
            let result = run(Course::Flat, rim_count, stiffness, false)?;
            println!(
                "flat,{rim_count},{stiffness:.0},true,true,{:.4},{:.4},{:.3},{:.3},{},{},{:.2}",
                result.max_stretch,
                result.stretch_sum as f32 / result.stretch_samples.max(1) as f32,
                result.max_speed,
                result.min_speed,
                option(result.stop_distance),
                option(result.jump_apex),
                result.wall_time.as_secs_f64() * 1.0e6 / STEPS as f64
            );
            if best.as_ref().is_none_or(|(_, _, old)| {
                result.max_stretch < old.max_stretch
                    && result.max_speed >= 1.0
                    && result.jump_apex.is_some()
            }) {
                best = Some((rim_count, stiffness, result));
            }
        }
    }

    for (rim_count, stiffness) in [(8, 200.0), (8, 800.0), (12, 200.0), (12, 800.0)] {
        for squeeze in [false, true] {
            let result = run(Course::Gap { squeeze }, rim_count, stiffness, false)?;
            println!(
                "gap,{rim_count},{stiffness:.0},squeeze={squeeze},passed={},final_x_m={:.3}",
                result.final_x > 4.5,
                result.final_x
            );
        }
    }

    for (rim_count, stiffness) in [(8, 200.0), (8, 800.0), (12, 200.0), (12, 800.0)] {
        let result = run(Course::StepEdge, rim_count, stiffness, false)?;
        println!(
            "step_edge,{rim_count},{stiffness:.0},final_x_m={:.3},final_speed_mps={:.3},rim_y_span_m={:.3},cleared={}",
            result.final_x,
            result.final_speed,
            result.rim_y_span,
            result.final_x > 2.3
        );
    }

    let (rim_count, stiffness, _) =
        best.ok_or_else(|| "no stable run qualified for trace export".to_owned())?;
    if let Some(path) = trace_path {
        let result = run(Course::Flat, rim_count, stiffness, true)?;
        write_new(&path, &trace_json(rim_count, stiffness, &result.frames))?;
        println!(
            "trace_frames={}, trace_path={}",
            result.frames.len(),
            path.display()
        );
    }
    Ok(())
}

fn option(value: Option<f32>) -> String {
    value.map_or_else(|| "n/a".to_owned(), |value| format!("{value:.3}"))
}

fn run(
    course: Course,
    rim_count: usize,
    stiffness: f32,
    record: bool,
) -> Result<Measurements, String> {
    let mut blob = build_blob(rim_count, stiffness, course)?;
    let mut measurements = Measurements::default();
    let mut stop_start_x = None;
    let mut jumped = false;
    if record {
        measurements.frames.push(trace_frame(&blob));
    }

    for step in 0..STEPS {
        let squeeze =
            matches!(course, Course::Gap { squeeze: true }) && !(1_800..2_400).contains(&step);
        set_squeeze(&mut blob, squeeze, stiffness);
        let target = match course {
            Course::Flat => match step {
                0..=119 => 4.0,
                240..=359 => -4.0,
                _ => 0.0,
            },
            Course::Gap { .. } => {
                if step < 360 {
                    3.0
                } else {
                    0.0
                }
            }
            Course::StepEdge => {
                if step < 160 {
                    3.0
                } else {
                    0.0
                }
            }
        };
        if matches!(course, Course::Flat) && step == 120 {
            stop_start_x = Some(center_x(&blob));
        }
        drive(&mut blob, target);
        if !jumped && matches!(course, Course::Flat) && step >= 500 && grounded(&blob) {
            jump(&mut blob);
            jumped = true;
        }

        let tick_start = Instant::now();
        blob.world.step();
        measurements.wall_time += tick_start.elapsed();
        if !blob.world.quarantine().is_empty() {
            return Err(format!(
                "Rapier quarantined bodies at step {}: {:?}",
                step + 1,
                blob.world.quarantine().bodies()
            ));
        }
        if !finite(&blob) {
            return Err(format!("non-finite body state at step {}", step + 1));
        }

        let core = &blob.world.bodies[blob.core];
        let core_y = core.translation().y;
        if jumped && step >= 500 {
            let apex = measurements.jump_apex.get_or_insert(core_y);
            *apex = apex.max(core_y);
        }
        let speed = center_velocity_x(&blob).abs();
        measurements.max_speed = measurements.max_speed.max(speed);
        measurements.min_speed = measurements.min_speed.min(center_velocity_x(&blob));

        for spring in blob.springs.iter().filter(|spring| spring.rest > 0.0) {
            let body1 = &blob.world.bodies[spring.body1];
            let body2 = &blob.world.bodies[spring.body2];
            let displacement = (body2.translation() - body1.translation()).length();
            let rest = spring.rest * if squeeze { SQUEEZE_SCALE } else { 1.0 };
            let stretch = (displacement - rest).abs() / rest;
            measurements.max_stretch = measurements.max_stretch.max(stretch);
            measurements.stretch_sum += f64::from(stretch);
            measurements.stretch_samples += 1;
        }

        if matches!(course, Course::Flat)
            && step == 239
            && let Some(start_x) = stop_start_x
        {
            measurements.stop_distance = Some((center_x(&blob) - start_x).abs());
        }
        if record && (step + 1) % 4 == 0 {
            measurements.frames.push(trace_frame(&blob));
        }
    }

    if matches!(course, Course::Flat) && !jumped {
        return Err("no support contact found to trigger the measured jump".into());
    }
    measurements.final_x = center_x(&blob);
    measurements.final_speed = center_velocity_x(&blob).abs();
    measurements.rim_y_span = rim_y_span(&blob);
    Ok(measurements)
}

fn build_blob(rim_count: usize, stiffness: f32, course: Course) -> Result<Blob, String> {
    let mut world = PhysicsWorld::new();
    world.integration_parameters.dt = DT;

    let floor = RigidBodyBuilder::fixed()
        .translation(Vector::new(0.0, -0.5, 0.0))
        .build();
    let floor_handle = world.bodies.insert(floor);
    let floor_collider = ColliderBuilder::cuboid(40.0, 0.5, 2.0)
        .collision_groups(FLOOR_GROUP)
        .friction(0.7)
        .build();
    world
        .colliders
        .insert_with_parent(floor_collider, floor_handle, &mut world.bodies);

    match course {
        Course::Gap { .. } => {
            add_platform(
                &mut world,
                Vector::new(0.0, 1.31, 0.0),
                Vector::new(1.7, 0.15, 2.0),
            );
        }
        Course::StepEdge => {
            add_platform(
                &mut world,
                Vector::new(1.5, 0.25, 0.0),
                Vector::new(1.5, 0.25, 2.0),
            );
        }
        Course::Flat => {}
    }

    let start_x = if matches!(course, Course::Flat) {
        0.0
    } else {
        -4.0
    };
    let start_y = match course {
        Course::StepEdge => 1.9,
        _ => 1.55,
    };
    let lock = LockedAxes::TRANSLATION_LOCKED_Z | LockedAxes::ROTATION_LOCKED;
    let core_body = RigidBodyBuilder::dynamic()
        .translation(Vector::new(start_x, start_y, 0.0))
        .locked_axes(lock)
        .can_sleep(false)
        .build();
    let core = world.bodies.insert(core_body);
    let core_shape = ColliderBuilder::ball(CORE_RADIUS)
        .density(4.0)
        .collision_groups(BODY_GROUP)
        .friction(0.7)
        .build();
    let core_collider = world
        .colliders
        .insert_with_parent(core_shape, core, &mut world.bodies);

    let mut rim = Vec::with_capacity(rim_count);
    let mut colliders = vec![core_collider];
    let mut joints = Vec::with_capacity(rim_count * 2);
    for i in 0..rim_count {
        let angle = std::f32::consts::TAU * i as f32 / rim_count as f32;
        let radial = Vector::new(angle.cos(), angle.sin(), 0.0);
        let center = Vector::new(start_x, start_y, 0.0) + radial * REST_RADIUS;
        let body = RigidBodyBuilder::dynamic()
            .translation(center)
            .locked_axes(lock)
            .can_sleep(false)
            .build();
        let handle = world.bodies.insert(body);
        let collider = ColliderBuilder::ball(RIM_RADIUS)
            .density(4.0)
            .collision_groups(BODY_GROUP)
            .friction(0.7)
            .build();
        let collider = world
            .colliders
            .insert_with_parent(collider, handle, &mut world.bodies);
        colliders.push(collider);
        rim.push(handle);

        insert_axis_spring(
            &mut world,
            core,
            handle,
            radial,
            REST_RADIUS,
            stiffness,
            &mut joints,
        );
        insert_axis_spring(
            &mut world,
            core,
            handle,
            Vector::new(-radial.y, radial.x, 0.0),
            0.0,
            stiffness,
            &mut joints,
        );
    }

    for i in 0..rim_count {
        let next = (i + 1) % rim_count;
        let a = Vector::new(
            (std::f32::consts::TAU * i as f32 / rim_count as f32).cos(),
            (std::f32::consts::TAU * i as f32 / rim_count as f32).sin(),
            0.0,
        );
        let b = Vector::new(
            (std::f32::consts::TAU * next as f32 / rim_count as f32).cos(),
            (std::f32::consts::TAU * next as f32 / rim_count as f32).sin(),
            0.0,
        );
        let direction = (b - a).normalize();
        let rest = REST_RADIUS * (std::f32::consts::PI / rim_count as f32).sin() * 2.0;
        insert_axis_spring(
            &mut world,
            rim[i],
            rim[next],
            direction,
            rest,
            stiffness,
            &mut joints,
        );
        insert_axis_spring(
            &mut world,
            rim[i],
            rim[next],
            Vector::new(-direction.y, direction.x, 0.0),
            0.0,
            stiffness,
            &mut joints,
        );
    }

    Ok(Blob {
        world,
        core,
        rim,
        colliders,
        springs: joints,
    })
}

fn add_platform(world: &mut PhysicsWorld, center: Vector, half: Vector) {
    let body = RigidBodyBuilder::fixed().translation(center).build();
    let handle = world.bodies.insert(body);
    let collider = ColliderBuilder::cuboid(half.x, half.y, half.z)
        .collision_groups(FLOOR_GROUP)
        .friction(0.7)
        .build();
    world
        .colliders
        .insert_with_parent(collider, handle, &mut world.bodies);
}

fn damping(stiffness: f32) -> f32 {
    2.0 * (stiffness * 0.05).sqrt()
}

fn insert_axis_spring(
    world: &mut PhysicsWorld,
    body1: RigidBodyHandle,
    body2: RigidBodyHandle,
    direction: Vector,
    rest: f32,
    stiffness: f32,
    springs: &mut Vec<Spring>,
) {
    let rotation = Rotation::from_rotation_z(direction.y.atan2(direction.x));
    let mut spring = SpringJointBuilder::new(rest, stiffness, damping(stiffness))
        .contacts_enabled(false)
        .build();
    spring
        .data
        .set_local_frame1(Pose::from_parts(Vector::ZERO, rotation));
    spring
        .data
        .set_local_frame2(Pose::from_parts(Vector::ZERO, rotation));
    let handle = world.impulse_joints.insert(body1, body2, spring, true);
    springs.push(Spring {
        handle,
        body1,
        body2,
        rest,
    });
}

fn set_squeeze(blob: &mut Blob, squeeze: bool, stiffness: f32) {
    let scale = if squeeze { SQUEEZE_SCALE } else { 1.0 };
    for spring in &blob.springs {
        if let Some(joint) = blob.world.impulse_joints.get_mut(spring.handle, true) {
            joint.data.set_motor_position(
                JointAxis::LinX,
                spring.rest * scale,
                stiffness,
                damping(stiffness),
            );
        }
    }
}

fn drive(blob: &mut Blob, target_speed: f32) {
    for handle in std::iter::once(&blob.core).chain(&blob.rim) {
        let body = &mut blob.world.bodies[*handle];
        let acceleration = ((target_speed - body.linvel().x) * 8.0).clamp(-40.0, 40.0);
        body.add_force(Vector::new(body.mass() * acceleration, 0.0, 0.0), true);
    }
}

fn grounded(blob: &Blob) -> bool {
    blob.colliders.iter().skip(1).any(|collider| {
        blob.world
            .contact_pairs_with(*collider)
            .any(ContactPair::has_any_active_contact)
    })
}

fn jump(blob: &mut Blob) {
    for handle in std::iter::once(&blob.core).chain(&blob.rim) {
        let body = &mut blob.world.bodies[*handle];
        body.apply_impulse(Vector::Y * body.mass() * 4.5, true);
    }
}

fn center_x(blob: &Blob) -> f32 {
    let mut weighted_x = 0.0;
    let mut total_mass = 0.0;
    for handle in std::iter::once(&blob.core).chain(&blob.rim) {
        let body = &blob.world.bodies[*handle];
        weighted_x += body.translation().x * body.mass();
        total_mass += body.mass();
    }
    weighted_x / total_mass
}

fn center_velocity_x(blob: &Blob) -> f32 {
    let mut weighted_velocity = 0.0;
    let mut total_mass = 0.0;
    for handle in std::iter::once(&blob.core).chain(&blob.rim) {
        let body = &blob.world.bodies[*handle];
        weighted_velocity += body.linvel().x * body.mass();
        total_mass += body.mass();
    }
    weighted_velocity / total_mass
}

fn finite(blob: &Blob) -> bool {
    std::iter::once(&blob.core).chain(&blob.rim).all(|handle| {
        let body = &blob.world.bodies[*handle];
        body.translation().is_finite() && body.linvel().is_finite() && body.rotation().is_finite()
    })
}

fn trace_frame(blob: &Blob) -> String {
    let mut out = String::new();
    out.push_str("{\"boxes\":[");
    let mut handles = Vec::with_capacity(blob.rim.len() + 1);
    handles.push((blob.core, CORE_RADIUS, [1.0, 0.72, 0.12, 1.0]));
    handles.extend(
        blob.rim
            .iter()
            .map(|handle| (*handle, RIM_RADIUS, [0.2, 0.72, 1.0, 1.0])),
    );
    for (i, (handle, radius, color)) in handles.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let body = &blob.world.bodies[*handle];
        let p = body.translation();
        let r = body.rotation();
        let _ = write!(
            out,
            "{{\"center\":[{:.4},{:.4},{:.4}],\"rotation\":[{:.4},{:.4},{:.4},{:.4}],\"half_extents\":[{radius},{radius},{radius}],\"color\":[{},{},{},{}]}}",
            p.x, p.y, p.z, r.x, r.y, r.z, r.w, color[0], color[1], color[2], color[3]
        );
    }
    out.push_str("],\"lines\":[{\"color\":[0.75,0.82,0.95,1.0],\"segments\":[");
    for (i, handle) in blob.rim.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let core = blob.world.bodies[blob.core].translation();
        let rim = blob.world.bodies[*handle].translation();
        let _ = write!(
            out,
            "[{:.4},{:.4},{:.4},{:.4},{:.4},{:.4}]",
            core.x, core.y, core.z, rim.x, rim.y, rim.z
        );
    }
    out.push_str(
        "]},{\"color\":[0.45,0.45,0.5,1.0],\"segments\":[[-12.0,0.0,0.0,12.0,0.0,0.0]]}]}",
    );
    out
}

fn trace_json(rim_count: usize, stiffness: f32, frames: &[String]) -> String {
    let mut out = format!(
        "{{\"format\":\"flex-trace\",\"version\":1,\"name\":\"blob-spring-{rim_count}-{stiffness:.0}\",\"frames\":["
    );
    for (index, frame) in frames.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str(frame);
    }
    out.push_str("]}\n");
    out
}

fn write_new(path: &PathBuf, contents: &str) -> Result<(), String> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| format!("{}: {error}", path.display()))?;
    file.write_all(contents.as_bytes())
        .map_err(|error| format!("{}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_cluster_remains_finite_and_is_not_quarantined() {
        let mut blob = build_blob(8, 200.0, Course::Flat).unwrap();
        for step in 0..600 {
            drive(&mut blob, if step < 300 { 3.0 } else { 0.0 });
            blob.world.step();
            assert!(blob.world.quarantine().is_empty(), "quarantined at {step}");
            assert!(finite(&blob), "non-finite state at {step}");
        }
    }
}
