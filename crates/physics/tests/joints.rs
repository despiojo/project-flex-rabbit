use flex_physics::{
    Articulation, AxisLocks, BoxId, BoxSpec, JointBody, JointKind, JointSpec, PhysicsError,
    Scenario, Simulation,
};

const Z: [f32; 3] = [0.0, 0.0, 1.0];
const UNLOCKED: AxisLocks = AxisLocks {
    translation: [false; 3],
    rotation: [false; 3],
};

fn revolute_z() -> JointKind {
    JointKind::Revolute {
        local_axis1: Z,
        local_axis2: Z,
    }
}

fn joint(
    body1: JointBody,
    body2: JointBody,
    a1: [f32; 3],
    a2: [f32; 3],
    kind: JointKind,
) -> JointSpec {
    JointSpec {
        body1,
        body2,
        local_anchor1: a1,
        local_anchor2: a2,
        kind,
        contacts_enabled: false,
    }
}

fn boxed(center: [f32; 3], half_extents: [f32; 3]) -> BoxSpec {
    BoxSpec {
        center,
        half_extents,
        ..BoxSpec::default()
    }
}

fn ids(sim: &Simulation) -> Vec<BoxId> {
    sim.box_ids().collect()
}

#[derive(Default, Debug)]
struct Run {
    separation: f32,
    abs_z: f32,
    tilt: f32,
    min_y: f32,
    speed: f32,
}

/// Steps one at a time, asserting finite state, and measures joint anchor
/// separation (from `debug_joints`), |z|, X/Y quaternion components and speed.
fn run(sim: &mut Simulation, steps: u32) -> Run {
    let mut r = Run {
        min_y: f32::INFINITY,
        ..Run::default()
    };
    for _ in 0..steps {
        sim.advance_steps(1).unwrap();
        assert!(sim.diagnostics().fault.is_none());
        for j in sim.debug_joints().unwrap() {
            let d: f32 = (0..3).map(|i| (j.anchor1[i] - j.anchor2[i]).powi(2)).sum();
            r.separation = r.separation.max(d.sqrt());
        }
        for id in ids(sim) {
            let s = sim.box_state(id).unwrap();
            for v in s
                .pose
                .translation
                .iter()
                .chain(&s.pose.rotation)
                .chain(&s.linear_velocity)
                .chain(&s.angular_velocity)
            {
                assert!(v.is_finite());
            }
            r.abs_z = r.abs_z.max(s.pose.translation[2].abs());
            r.tilt = r
                .tilt
                .max(s.pose.rotation[0].abs().max(s.pose.rotation[1].abs()));
            r.min_y = r.min_y.min(s.pose.translation[1]);
            let v = s.linear_velocity;
            r.speed = r
                .speed
                .max((v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt());
        }
    }
    r
}

/// Box of half-extent 0.25 hanging 1.5 m from a world pivot at (0, 4, 0),
/// with all axis locks released and gravity pulling out of the XY plane.
fn pendulum(kind: JointKind) -> Simulation {
    let mut sim = Simulation::with_articulation(
        Scenario {
            boxes: vec![boxed([1.5, 4.0, 0.0], [0.25; 3])],
            ..Scenario::default()
        },
        Articulation {
            box_locks: vec![(BoxId::from_index(0), UNLOCKED)],
            joints: vec![joint(
                JointBody::World,
                JointBody::Box(BoxId::from_index(0)),
                [0.0, 4.0, 0.0],
                [-1.5, 0.0, 0.0],
                kind,
            )],
        },
    )
    .unwrap();
    sim.set_gravity([0.0, -9.81, 3.0]).unwrap();
    sim
}

#[test]
fn revolute_hinge_to_world_constrains_unlocked_box_to_its_plane() {
    let mut sim = pendulum(revolute_z());
    let id = ids(&sim)[0];
    assert_eq!(sim.box_locks(id).unwrap(), UNLOCKED);
    let r = run(&mut sim, 600);
    let c = sim.box_state(id).unwrap().pose.translation;
    let radius = ((c[0]).powi(2) + (c[1] - 4.0).powi(2) + c[2].powi(2)).sqrt();
    println!(
        "JOINT revolute-world steps=600 separation={:.9} abs_z={:.9} tilt={:.9} min_y={:.6} speed={:.6} radius_error={:.9}",
        r.separation,
        r.abs_z,
        r.tilt,
        r.min_y,
        r.speed,
        (radius - 1.5).abs()
    );
    assert!(r.min_y < 3.0, "the pendulum swung down");
    assert!(r.separation <= 0.005, "separation {}", r.separation);
    assert!(r.abs_z <= 0.005, "z {}", r.abs_z);
    assert!(r.tilt <= 0.005, "tilt {}", r.tilt);
    assert!((radius - 1.5).abs() <= 0.005);
}

#[test]
fn spherical_joint_to_world_allows_three_dimensional_swing() {
    let mut sim = pendulum(JointKind::Spherical);
    let r = run(&mut sim, 600);
    println!(
        "JOINT spherical-world steps=600 separation={:.9} abs_z={:.6} tilt={:.6} min_y={:.6} speed={:.6}",
        r.separation, r.abs_z, r.tilt, r.min_y, r.speed
    );
    assert!(r.min_y < 3.0);
    assert!(r.abs_z > 0.1, "z {}", r.abs_z);
    assert!(r.separation <= 0.005, "separation {}", r.separation);
}

/// Planar chain recipe: translation stays unlocked because Rapier's Z
/// translation lock destabilizes these joints (measured in docs); the hinge
/// axis and X/Y rotation locks keep the chain in the plane.
const PLANAR: AxisLocks = AxisLocks {
    translation: [false; 3],
    rotation: [true, true, false],
};

fn chain_scenario() -> (Scenario, Articulation) {
    let b0 = BoxId::from_index(0);
    let b1 = BoxId::from_index(1);
    (
        Scenario {
            boxes: vec![
                boxed([0.5, 4.0, 0.0], [0.5, 0.1, 0.1]),
                boxed([1.5, 4.0, 0.0], [0.5, 0.1, 0.1]),
            ],
            ..Scenario::default()
        },
        Articulation {
            box_locks: vec![(b0, PLANAR), (b1, PLANAR)],
            joints: vec![
                joint(
                    JointBody::World,
                    JointBody::Box(b0),
                    [0.0, 4.0, 0.0],
                    [-0.5, 0.0, 0.0],
                    revolute_z(),
                ),
                joint(
                    JointBody::Box(b0),
                    JointBody::Box(b1),
                    [0.5, 0.0, 0.0],
                    [-0.5, 0.0, 0.0],
                    revolute_z(),
                ),
            ],
        },
    )
}

#[test]
fn revolute_chain_keeps_connected_boxes_attached() {
    let (scenario, articulation) = chain_scenario();
    let mut sim = Simulation::with_articulation(scenario, articulation).unwrap();
    assert_eq!(sim.debug_joints().unwrap().len(), 2);
    let r = run(&mut sim, 1200);
    println!(
        "JOINT revolute-chain steps=1200 separation={:.9} abs_z={:.9} min_y={:.6} speed={:.6}",
        r.separation, r.abs_z, r.min_y, r.speed
    );
    assert!(r.min_y < 3.0);
    assert!(r.separation <= 0.005, "separation {}", r.separation);
    assert!(r.abs_z <= 1e-6, "z {}", r.abs_z);
}

#[test]
fn invalid_joints_are_rejected_without_mutation() {
    let mut sim = Simulation::new(Scenario::default()).unwrap();
    let id = ids(&sim)[0];
    let good = joint(
        JointBody::World,
        JointBody::Box(id),
        [0.0, 3.0, 0.0],
        [0.0, 0.5, 0.0],
        revolute_z(),
    );
    let revolute = |a1: [f32; 3], a2: [f32; 3]| JointSpec {
        kind: JointKind::Revolute {
            local_axis1: a1,
            local_axis2: a2,
        },
        ..good
    };
    let unknown = BoxId::from_index(1);
    let before = (sim.diagnostics(), sim.box_state(id).unwrap());
    let cases = [
        (
            JointSpec {
                body1: JointBody::Box(id),
                ..good
            },
            PhysicsError::InvalidJoint,
        ),
        (
            JointSpec {
                body2: JointBody::World,
                ..good
            },
            PhysicsError::InvalidJoint,
        ),
        (
            JointSpec {
                body2: JointBody::Box(unknown),
                ..good
            },
            PhysicsError::UnknownBox,
        ),
        (
            JointSpec {
                local_anchor1: [f32::NAN, 0.0, 0.0],
                ..good
            },
            PhysicsError::InvalidJoint,
        ),
        (
            JointSpec {
                local_anchor2: [0.0, f32::INFINITY, 0.0],
                ..good
            },
            PhysicsError::InvalidJoint,
        ),
        (revolute([0.0; 3], Z), PhysicsError::InvalidJoint),
        (revolute(Z, [0.0, 0.0, 1e-7]), PhysicsError::InvalidJoint),
        (
            revolute([f32::NAN, 0.0, 1.0], Z),
            PhysicsError::InvalidJoint,
        ),
        (
            revolute(Z, [f32::MAX, f32::MAX, 0.0]),
            PhysicsError::InvalidJoint,
        ),
    ];
    for (spec, error) in cases {
        assert_eq!(sim.add_joint(spec), Err(error), "{spec:?}");
        assert_eq!((sim.diagnostics(), sim.box_state(id).unwrap()), before);
        assert!(sim.debug_joints().unwrap().is_empty());
        assert_eq!(sim.joint_ids().count(), 0);
    }
    // Spherical joints ignore axes; a valid joint adds the world anchor body.
    let spherical = JointSpec {
        kind: JointKind::Spherical,
        ..good
    };
    sim.add_joint(spherical).unwrap();
    assert_eq!(sim.diagnostics().bodies, before.0.bodies + 1);
    assert_eq!(
        Simulation::with_articulation(
            Scenario::default(),
            Articulation {
                box_locks: vec![(unknown, UNLOCKED)],
                joints: Vec::new(),
            },
        )
        .err(),
        Some(PhysicsError::UnknownBox)
    );
    assert_eq!(
        Simulation::with_articulation(
            Scenario::default(),
            Articulation {
                box_locks: Vec::new(),
                joints: vec![revolute([0.0; 3], Z)],
            },
        )
        .err(),
        Some(PhysicsError::InvalidJoint)
    );
}

#[test]
fn removed_and_reset_invalidated_joint_ids_are_rejected() {
    let mut sim = pendulum(revolute_z());
    let id = ids(&sim)[0];
    let construction = sim.joint_ids().next().unwrap();
    let spec = sim.joint_spec(construction).unwrap();
    assert_eq!(sim.remove_joint(construction), Ok(spec));
    assert_eq!(
        sim.remove_joint(construction),
        Err(PhysicsError::InvalidJoint)
    );
    assert_eq!(
        sim.joint_spec(construction),
        Err(PhysicsError::InvalidJoint)
    );
    assert!(sim.debug_joints().unwrap().is_empty());
    run(&mut sim, 120);
    assert!(
        sim.box_state(id).unwrap().pose.translation[1] < 2.0,
        "released box falls"
    );

    let runtime = sim.add_joint(spec).unwrap();
    sim.reset();
    assert_eq!(sim.remove_joint(runtime), Err(PhysicsError::InvalidJoint));
    assert_eq!(
        sim.remove_joint(construction),
        Err(PhysicsError::InvalidJoint)
    );
    assert_eq!(sim.joint_ids().count(), 1, "construction joint restored");
    assert_eq!(sim.box_locks(id).unwrap(), UNLOCKED);
    let fresh = sim.joint_ids().next().unwrap();
    assert_ne!(fresh, construction);
    assert_eq!(sim.joint_spec(fresh), Ok(spec));
}

#[test]
fn joint_ids_from_another_simulation_are_rejected_without_mutation() {
    fn handle_and_epoch(id: impl std::fmt::Debug) -> String {
        let text = format!("{id:?}");
        text[text.find("handle").unwrap()..].to_owned()
    }
    let mut a = pendulum(revolute_z());
    let mut b = pendulum(revolute_z());
    for reset in [false, true] {
        if reset {
            a.reset();
            b.reset();
        }
        let id_a = a.joint_ids().next().unwrap();
        let id_b = b.joint_ids().next().unwrap();
        assert_eq!(
            handle_and_epoch(id_a),
            handle_and_epoch(id_b),
            "handles and epochs coincide (reset: {reset})"
        );
        assert_ne!(id_a, id_b);
        let joints_before = b.debug_joints().unwrap();
        assert_eq!(b.joint_spec(id_a), Err(PhysicsError::InvalidJoint));
        assert_eq!(b.remove_joint(id_a), Err(PhysicsError::InvalidJoint));
        assert_eq!(b.joint_ids().collect::<Vec<_>>(), vec![id_b]);
        assert_eq!(b.debug_joints().unwrap(), joints_before);
        assert!(a.joint_spec(id_a).is_ok() && b.joint_spec(id_b).is_ok());
    }
}

#[test]
fn reset_reproduces_articulated_motion_exactly() {
    let (scenario, articulation) = chain_scenario();
    let mut sim = Simulation::with_articulation(scenario, articulation.clone()).unwrap();
    let trace = |sim: &mut Simulation| {
        let mut out = Vec::new();
        for _ in 0..300 {
            sim.advance_steps(1).unwrap();
            for id in ids(sim) {
                let s = sim.box_state(id).unwrap();
                out.push((s.pose, s.linear_velocity, s.angular_velocity));
            }
        }
        out
    };
    let first = trace(&mut sim);
    let extra = sim.add_box(boxed([5.0, 2.0, 0.0], [0.25; 3])).unwrap();
    sim.add_joint(joint(
        JointBody::World,
        JointBody::Box(extra),
        [5.0, 3.0, 0.0],
        [0.0, 0.5, 0.0],
        JointKind::Spherical,
    ))
    .unwrap();
    sim.set_box_locks(ids(&sim)[0], UNLOCKED).unwrap();
    sim.reset();
    assert_eq!(sim.articulation(), &articulation);
    assert_eq!(ids(&sim).len(), 2);
    assert_eq!(sim.joint_ids().count(), 2);
    assert_eq!(sim.box_locks(ids(&sim)[0]).unwrap(), PLANAR);
    assert_eq!(trace(&mut sim), first);
}
