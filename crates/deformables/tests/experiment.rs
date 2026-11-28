use deformables_experiment::{
    DT, Scenario, benchmark, check_state, cut_in_half, make_scene, skinned_scene,
};
use rapier3d::prelude::*;

#[test]
fn soft_particles_fall_in_fixed_3d_steps_without_a_surface_collider() {
    let (mut world, handle) = make_scene(Scenario::SoftOnly);
    let initial = world.soft_bodies[handle].particle_position(0);
    assert_eq!(world.integration_parameters.dt, DT);
    assert!(world.soft_bodies[handle].collision_mesh().is_none());
    assert_eq!(world.soft_bodies[handle].num_particles(), 45);
    for _ in 0..60 {
        world.step();
        check_state(&world).unwrap();
    }
    let position = world.soft_bodies[handle].particle_position(0);
    assert!(position.y < initial.y - 1.0, "{initial:?} -> {position:?}");
}

#[test]
fn deformable_collider_mesh_follows_particles_and_contacts_ground() {
    let (mut world, handle) = make_scene(Scenario::DeformableCollider);
    let body = &world.soft_bodies[handle];
    let before: Vec<_> = body
        .collision_mesh()
        .unwrap()
        .vertex_positions(body)
        .collect();
    for _ in 0..120 {
        world.step();
        check_state(&world).unwrap();
    }
    let body = &world.soft_bodies[handle];
    let mesh = body.collision_mesh().unwrap();
    let after: Vec<_> = mesh.vertex_positions(body).collect();
    assert_eq!(before.len(), after.len());
    assert!(before.iter().zip(&after).any(|(a, b)| b.y < a.y - 0.1));
    assert!(after.iter().map(|p| p.y).fold(f32::INFINITY, f32::min) > -0.2);
    let collider = &world.colliders[mesh.collider()];
    let trimesh = collider.shape().as_trimesh().expect("deformable trimesh");
    for (local, expected) in trimesh.vertices().iter().zip(&after) {
        assert!((*collider.position() * *local - *expected).length() < 1.0e-3);
    }
}

#[test]
fn cluster_proxies_track_selected_particles() {
    let (mut world, handle) = make_scene(Scenario::DeformableCollider);
    let cluster = world.add_soft_body_cluster(handle, &[0, 1, 2, 3]).unwrap();
    let proxy = world.soft_bodies[handle].cluster_proxy(cluster).unwrap();
    assert_eq!(world.bodies[proxy].soft_body(), Some(handle));
    assert_eq!(
        world.soft_bodies[handle]
            .cluster(cluster)
            .unwrap()
            .particles()
            .len(),
        4
    );
    for _ in 0..30 {
        world.step();
        check_state(&world).unwrap();
    }
    assert!(world.bodies[proxy].translation().y < 1.5);
}

#[test]
fn stretched_edge_plastically_flows_and_can_be_reset() {
    let mut world = PhysicsWorld::new();
    world.gravity = Vector::ZERO;
    world.integration_parameters.dt = DT;
    let handle = world.insert_soft_body(
        SoftBodyBuilder::new(vec![Vector::ZERO, Vector::X, Vector::new(2.0, 0.0, 0.0)])
            .edges(vec![[0, 1], [1, 2]])
            .no_surface_collider()
            .pinned_particles([0, 1])
            .can_sleep(false)
            .material(SoftBodyMaterial {
                edge_plastic_yield: 0.1,
                edge_plastic_creep: 100.0,
                edge_plastic_max: 0.5,
                ..Default::default()
            }),
    );
    let initial = world.soft_bodies[handle].edges()[0].rest_length;
    world.soft_bodies[handle].set_particle_position(1, Vector::new(1.4, 0.0, 0.0));
    for _ in 0..10 {
        world.step();
        check_state(&world).unwrap();
    }
    let edge = &world.soft_bodies[handle].edges()[0];
    assert!(
        edge.rest_length > initial + 0.1,
        "plastic rest length: {}",
        edge.rest_length
    );
    assert!(edge.plastic_strain() > 0.0);
    world.soft_bodies[handle].reset_plasticity();
    let edge = &world.soft_bodies[handle].edges()[0];
    assert!((edge.rest_length - initial).abs() < 1.0e-5);
    assert_eq!(edge.plastic_strain(), 0.0);
}

#[test]
fn cut_splits_skinned_body_and_meshes_and_pieces_move_independently() {
    let (mut world, handle) = skinned_scene();
    world.step();
    check_state(&world).unwrap();
    world.gravity = Vector::ZERO;
    let original = world.soft_bodies[handle]
        .meshes()
        .find(|m| m.is_skinned())
        .unwrap()
        .vertex_count();
    let event = cut_in_half(&mut world, handle).expect("blade crosses the cage");
    assert!(!event.torn_cells.is_empty());
    assert_eq!(event.pieces.len(), 2);
    let pieces: Vec<_> = event.bodies().collect();
    assert_ne!(pieces[0], pieces[1]);
    let mut total_vertices = 0;
    for piece in &event.pieces {
        let body = &world.soft_bodies[piece.soft_body];
        body.validate_topology().unwrap();
        assert_eq!(body.connected_pieces().len(), 1);
        assert!(!piece.particles.is_empty());
        for (i, &source) in piece.particles.iter().enumerate() {
            assert_eq!(
                event.particle_destination(source),
                Some((piece.soft_body, i as u32))
            );
        }
        let skin = body.meshes().find(|m| m.is_skinned()).unwrap();
        assert!(skin.collision_enabled());
        assert!(!skin.indices().is_empty());
        total_vertices += skin.vertex_count();
        let SoftMeshMapping::Skinned { bindings } = skin.binding() else {
            panic!("expected skinned binding")
        };
        for triangle in skin.indices() {
            for &vertex in triangle {
                assert!((bindings[vertex as usize].cell as usize) < body.cells().len());
            }
        }
    }
    assert!(
        total_vertices > original,
        "vertices should be split across the crack"
    );
    let prior: Vec<Vec<_>> = pieces
        .iter()
        .map(|h| {
            let body = &world.soft_bodies[*h];
            body.meshes()
                .find(|m| m.is_skinned())
                .unwrap()
                .vertex_positions(body)
                .collect()
        })
        .collect();
    world.step();
    check_state(&world).unwrap();
    for (h, before) in pieces.iter().zip(&prior) {
        let body = &world.soft_bodies[*h];
        let skin = body.meshes().find(|m| m.is_skinned()).unwrap();
        assert_eq!(skin.vertex_count(), before.len());
        assert!(
            skin.vertex_positions(body)
                .zip(before)
                .all(|(a, b)| (a - *b).length() < 0.1)
        );
    }
    let relative_before = world.soft_bodies[pieces[0]].center_of_mass().x
        - world.soft_bodies[pieces[1]].center_of_mass().x;
    let direction = relative_before.signum();
    world.soft_bodies[pieces[0]].apply_impulse(Vector::new(5.0 * direction, 0.0, 0.0), true);
    world.soft_bodies[pieces[1]].apply_impulse(Vector::new(-5.0 * direction, 0.0, 0.0), true);
    for _ in 0..120 {
        world.step();
        check_state(&world).unwrap();
    }
    for (h, before) in pieces.iter().zip(&prior) {
        let body = &world.soft_bodies[*h];
        let skin = body.meshes().find(|m| m.is_skinned()).unwrap();
        assert!(
            skin.vertex_positions(body)
                .zip(before)
                .any(|(a, b)| (a - *b).length() > 0.05)
        );
    }
    let relative_after = world.soft_bodies[pieces[0]].center_of_mass().x
        - world.soft_bodies[pieces[1]].center_of_mass().x;
    assert!(
        relative_after.abs() > relative_before.abs() + 0.05,
        "pieces did not separate: {relative_before} -> {relative_after}"
    );
}

#[test]
fn missed_cut_preserves_the_body_and_skin() {
    let (mut world, handle) = skinned_scene();
    let body = &world.soft_bodies[handle];
    let before: Vec<_> = body.particle_positions().collect();
    let triangles = body
        .meshes()
        .find(|mesh| mesh.is_skinned())
        .unwrap()
        .indices()
        .to_vec();
    let blade = [
        Vector::new(100.0, -5.0, -5.0),
        Vector::new(100.0, 15.0, -5.0),
        Vector::new(100.0, -5.0, 15.0),
    ];
    assert!(world.cut_soft_body(handle, &blade).is_none());
    let body = &world.soft_bodies[handle];
    assert_eq!(body.particle_positions().collect::<Vec<_>>(), before);
    assert_eq!(
        body.meshes()
            .find(|mesh| mesh.is_skinned())
            .unwrap()
            .indices(),
        triangles
    );
    world.step();
    check_state(&world).unwrap();
}

#[test]
fn state_check_fails_if_rapier_quarantines_a_nonfinite_rigid_body() {
    let mut world = PhysicsWorld::new();
    let handle = world.insert_body(RigidBodyBuilder::dynamic());
    world.bodies[handle].set_linvel(Vector::new(f32::NAN, 0.0, 0.0), true);
    world.step();
    assert!(!world.quarantine().is_empty());
    assert!(check_state(&world).is_err());
}

#[test]
fn separate_benchmarks_reject_empty_measurement_and_run() {
    assert!(benchmark(Scenario::SoftOnly, 0, 0).is_err());
    for scenario in [Scenario::SoftOnly, Scenario::DeformableCollider] {
        benchmark(scenario, 1, 3).unwrap();
    }
}
