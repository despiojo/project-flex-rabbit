use flex_physics::*;

const REST_HALF: [f32; 3] = [0.3, 0.5, 0.3];

fn scenario(center_y: f32, platforms: Vec<PlatformSpec>) -> Scenario {
    Scenario {
        boxes: vec![BoxSpec {
            center: [0.0, center_y, 0.0],
            half_extents: REST_HALF,
            ccd: true,
            ..BoxSpec::default()
        }],
        platforms,
        controller: Some(ControllerSpec {
            soft_body: Some(SoftBodySpec::default()),
            ..ControllerSpec::default()
        }),
        ..Scenario::default()
    }
}

/// Skin extents (width, height) from particle centres, plus the lowest
/// particle surface below Y=0 (floor penetration, m).
fn extents(soft: &SoftBodyState) -> (f32, f32, f32) {
    let r = soft.spec.particle_radius;
    let (mut min, mut max) = ([f32::MAX; 2], [f32::MIN; 2]);
    for p in &soft.particles {
        for axis in 0..2 {
            min[axis] = min[axis].min(p.position[axis]);
            max[axis] = max[axis].max(p.position[axis]);
        }
    }
    (
        max[0] - min[0] + 2.0 * r,
        max[1] - min[1] + 2.0 * r,
        (r - min[1]).max(0.0),
    )
}

fn check(sim: &Simulation) -> SoftBodyState {
    assert!(sim.diagnostics().fault.is_none());
    let soft = sim.soft_body_state().unwrap();
    for p in &soft.particles {
        assert!(
            p.position
                .iter()
                .chain(&p.linear_velocity)
                .all(|v| v.is_finite())
        );
        assert_eq!(p.position[2], 0.0);
    }
    soft
}

fn step(sim: &mut Simulation, input: ControlInput, steps: u32) -> Vec<SoftBodyState> {
    sim.set_control_input(input).unwrap();
    (0..steps)
        .map(|_| {
            sim.advance_steps(1).unwrap();
            check(sim)
        })
        .collect()
}

#[test]
fn landing_squashes_the_skin_through_floor_contacts_and_it_recovers() {
    let mut sim = Simulation::new(scenario(2.5, Vec::new())).unwrap();
    let (_, rest_height, _) = extents(&check(&sim));
    let states = step(&mut sim, ControlInput::default(), 240);
    let landing = states
        .iter()
        .position(|s| s.particles.iter().any(|p| p.touching))
        .expect("the skin touches the floor");
    let heights: Vec<f32> = states.iter().map(|s| extents(s).1).collect();
    let squash = heights[landing..landing + 30]
        .iter()
        .copied()
        .fold(f32::MAX, f32::min);
    let penetration = states.iter().map(|s| extents(s).2).fold(0.0, f32::max);
    let last = states.last().unwrap();
    let (_, final_height, _) = extents(last);
    let touching = last.particles.iter().filter(|p| p.touching).count();
    println!(
        "landing_step={landing} rest_h={rest_height:.4} squash_h={squash:.4} final_h={final_height:.4} \
         penetration_m={penetration:.5} touching={touching}"
    );
    assert!(
        squash < rest_height - 0.05,
        "landing must squash the skin by more than 5 cm"
    );
    assert!((final_height - rest_height).abs() < 0.02, "skin recovers");
    assert!(penetration < 0.01, "floor contacts hold the particles");
    assert!(touching >= 3, "the resting skin stands on its particles");
    assert!(sim.controller_state().unwrap().grounded);
}

#[test]
fn melting_spreads_a_puddle_that_follows_the_core_and_reforms() {
    let mut sim = Simulation::new(scenario(0.5, Vec::new())).unwrap();
    sim.set_abilities(Abilities {
        melt: true,
        ..Abilities::default()
    })
    .unwrap();
    step(&mut sim, ControlInput::default(), 60);
    let (rest_width, rest_height, _) = extents(&check(&sim));
    let melt = ControlInput {
        melt: true,
        ..ControlInput::default()
    };
    let melted = step(&mut sim, melt, 150);
    let (puddle_width, puddle_height, penetration) = extents(melted.last().unwrap());
    assert!(sim.controller_state().unwrap().liquid);
    let core_x = sim
        .box_state(BoxId::from_index(0))
        .unwrap()
        .pose
        .translation[0];
    step(
        &mut sim,
        ControlInput {
            move_x: 1.0,
            ..melt
        },
        60,
    );
    let moved = check(&sim);
    let core_after = sim
        .box_state(BoxId::from_index(0))
        .unwrap()
        .pose
        .translation[0];
    let centroid =
        moved.particles.iter().map(|p| p.position[0]).sum::<f32>() / moved.particles.len() as f32;
    let reform = step(&mut sim, ControlInput::default(), 120);
    assert!(!sim.controller_state().unwrap().liquid);
    let (reformed_width, reformed_height, _) = extents(reform.last().unwrap());
    let home_error = reform
        .last()
        .unwrap()
        .particles
        .iter()
        .map(|p| {
            let dx = p.position[0] - p.home[0];
            let dy = p.position[1] - p.home[1];
            (dx * dx + dy * dy).sqrt()
        })
        .fold(0.0, f32::max);
    println!(
        "rest={rest_width:.3}x{rest_height:.3} puddle={puddle_width:.3}x{puddle_height:.3} \
         penetration_m={penetration:.5} core_dx={:.3} centroid_lag={:.3} \
         reformed={reformed_width:.3}x{reformed_height:.3} home_error={home_error:.4}",
        core_after - core_x,
        core_after - centroid,
    );
    assert!(puddle_width > 1.7 * rest_width, "the liquid spreads");
    assert!(puddle_height < 0.5 * rest_height, "the liquid flattens");
    assert!(penetration < 0.01);
    assert!(core_after - core_x > 1.0);
    assert!((core_after - centroid).abs() < 0.6, "the puddle follows");
    assert!(home_error < 0.05, "the skin reforms around the core");
}

#[test]
fn soft_runs_are_deterministic_and_reset_rebuilds_the_skin() {
    let route = |sim: &mut Simulation| {
        let mut trace = Vec::new();
        for (input, steps) in [
            (ControlInput::default(), 60),
            (
                ControlInput {
                    move_x: 1.0,
                    jump: true,
                    ..ControlInput::default()
                },
                40,
            ),
            (
                ControlInput {
                    melt: true,
                    ..ControlInput::default()
                },
                60,
            ),
            (ControlInput::default(), 40),
        ] {
            trace.extend(step(sim, input, steps));
        }
        trace
    };
    let mut first = Simulation::new(scenario(1.5, Vec::new())).unwrap();
    let mut second = Simulation::new(scenario(1.5, Vec::new())).unwrap();
    let melt = Abilities {
        melt: true,
        ..Abilities::default()
    };
    first.set_abilities(melt).unwrap();
    second.set_abilities(melt).unwrap();
    let a = route(&mut first);
    assert_eq!(a, route(&mut second));
    first.reset();
    assert_eq!(
        first.soft_body_state().unwrap().particles.len(),
        SoftBodySpec::default().particles as usize
    );
    assert!(!first.controller_state().unwrap().liquid);
    assert_eq!(a, route(&mut first));
}

#[test]
fn squeezed_soft_player_passes_a_low_gap_and_expands_again() {
    let roof = PlatformSpec {
        center: [4.0, 1.24, 0.0],
        half_extents: [1.5, 0.28, 1.0],
        ..PlatformSpec::default()
    };
    let mut sim = Simulation::new(scenario(0.5, vec![roof])).unwrap();
    sim.set_abilities(Abilities {
        squeeze: true,
        ..Abilities::default()
    })
    .unwrap();
    let squeeze = ControlInput {
        move_x: 1.0,
        squeeze: true,
        ..ControlInput::default()
    };
    let states = step(&mut sim, squeeze, 150);
    let max_top = states
        .iter()
        .flat_map(|s| &s.particles)
        .filter(|p| (3.0..5.0).contains(&p.position[0]))
        .map(|p| p.position[1] + SoftBodySpec::default().particle_radius)
        .fold(0.0, f32::max);
    let x = sim
        .box_state(BoxId::from_index(0))
        .unwrap()
        .pose
        .translation[0];
    assert!(x > 6.0, "the core crossed the gap: x={x}");
    step(&mut sim, ControlInput::default(), 60);
    let c = sim.controller_state().unwrap();
    assert!(!c.squeezed, "skin particles must not block expanding");
    println!("crossed_x={x:.3} max_particle_top_under_roof={max_top:.4}");
    assert!(max_top < 0.96 + 0.01, "particles stay under the roof");
}

#[test]
fn melt_input_without_ability_keeps_jelly_skin_solid() {
    let mut sim = Simulation::new(scenario(0.5, Vec::new())).unwrap();
    step(&mut sim, ControlInput::default(), 60);
    let (_, rest_height, _) = extents(&check(&sim));
    step(
        &mut sim,
        ControlInput {
            melt: true,
            ..ControlInput::default()
        },
        90,
    );
    let c = sim.controller_state().unwrap();
    assert!(!c.liquid);
    let (_, height, _) = extents(&check(&sim));
    assert!((height - rest_height).abs() < 0.02);
}

#[test]
fn jelly_skin_crosses_vertical_grate_and_recovers_all_particles() {
    let grate = PlatformSpec {
        center: [2.2, 1.5, 0.0],
        half_extents: [0.25, 1.5, 0.5],
        permeable: true,
        ..PlatformSpec::default()
    };
    let mut sim = Simulation::new(scenario(0.5, vec![grate])).unwrap();
    sim.set_abilities(Abilities {
        melt: true,
        ..Abilities::default()
    })
    .unwrap();
    step(
        &mut sim,
        ControlInput {
            move_x: 1.0,
            melt: true,
            ..ControlInput::default()
        },
        120,
    );
    let x = sim
        .box_state(BoxId::from_index(0))
        .unwrap()
        .pose
        .translation[0];
    assert!(x > 3.2, "jelly core crossed vertical grate: x={x}");

    let reform = step(&mut sim, ControlInput::default(), 120);
    assert!(!sim.controller_state().unwrap().liquid);
    let last = reform.last().unwrap();
    let max_home_error = last
        .particles
        .iter()
        .map(|p| {
            let dx = p.position[0] - p.home[0];
            let dy = p.position[1] - p.home[1];
            (dx * dx + dy * dy).sqrt()
        })
        .fold(0.0, f32::max);
    assert!(
        max_home_error < 0.05,
        "all 20 particles recovered past the grate without snagging: max_home_error={max_home_error}"
    );
}

#[test]
fn invalid_soft_specs_are_rejected() {
    for spec in [
        SoftBodySpec {
            particles: 4,
            ..SoftBodySpec::default()
        },
        SoftBodySpec {
            particle_radius: 0.3,
            ..SoftBodySpec::default()
        },
        SoftBodySpec {
            stiffness: f32::NAN,
            ..SoftBodySpec::default()
        },
        SoftBodySpec {
            particle_mass: 0.0,
            ..SoftBodySpec::default()
        },
    ] {
        let mut s = scenario(0.5, Vec::new());
        s.controller.as_mut().unwrap().soft_body = Some(spec);
        assert!(matches!(
            Simulation::new(s),
            Err(PhysicsError::InvalidConfiguration)
        ));
    }
}
