use flex_physics::{BoxSpec, MeshShape, PhysicsError, Scenario, Simulation, StaticMeshSpec};
use std::sync::Arc;

/// Square pyramid: base 1 m at y = -0.5, apex at y = 0.5.
fn pyramid() -> Arc<MeshShape> {
    Arc::new(MeshShape {
        positions: vec![
            [-0.5, -0.5, -0.5],
            [0.5, -0.5, -0.5],
            [0.5, -0.5, 0.5],
            [-0.5, -0.5, 0.5],
            [0.0, 0.5, 0.0],
        ],
        triangles: vec![
            [0, 1, 2],
            [0, 2, 3],
            [3, 2, 4],
            [2, 1, 4],
            [1, 0, 4],
            [0, 3, 4],
        ],
    })
}

/// Concave V-shaped valley along Z: bottom at y = 1 (x = 0), rims at y = 2 (x = ±1).
fn valley() -> Arc<MeshShape> {
    Arc::new(MeshShape {
        positions: vec![
            [-1.0, 2.0, -1.0],
            [-1.0, 2.0, 1.0],
            [0.0, 1.0, -1.0],
            [0.0, 1.0, 1.0],
            [1.0, 2.0, -1.0],
            [1.0, 2.0, 1.0],
        ],
        triangles: vec![[1, 3, 2], [1, 2, 0], [3, 5, 4], [3, 4, 2]],
    })
}

#[test]
fn mesh_body_uses_mesh_bounds_and_rests_on_floor() {
    let mesh = pyramid();
    let mut sim = Simulation::new(Scenario {
        boxes: vec![BoxSpec {
            center: [0.0, 1.5, 0.0],
            mesh: Some(mesh.clone()),
            ..BoxSpec::default()
        }],
        ..Scenario::default()
    })
    .unwrap();
    let id = sim.box_ids().next().unwrap();
    assert_eq!(sim.box_mesh(id).unwrap(), Some(mesh));
    assert_eq!(sim.box_state(id).unwrap().half_extents, [0.5; 3]);
    sim.advance_steps(240).unwrap();
    let s = sim.box_state(id).unwrap();
    println!(
        "mesh body bottom_y={:.6} y={:.6}",
        s.bottom_y, s.pose.translation[1]
    );
    assert!(s.bottom_y.abs() <= 0.01, "bottom_y {}", s.bottom_y);
    assert!(sim.diagnostics().fault.is_none());
}

#[test]
fn static_mesh_keeps_concavity() {
    let mut sim = Simulation::new(Scenario {
        boxes: vec![BoxSpec {
            center: [0.0, 3.0, 0.0],
            half_extents: [0.2; 3],
            ..BoxSpec::default()
        }],
        static_meshes: vec![StaticMeshSpec {
            center: [0.0; 3],
            angle_z: 0.0,
            mesh: valley(),
            friction: 0.5,
            restitution: 0.0,
        }],
        ..Scenario::default()
    })
    .unwrap();
    let id = sim.box_ids().next().unwrap();
    sim.advance_steps(240).unwrap();
    let s = sim.box_state(id).unwrap();
    println!(
        "valley box x={:.6} bottom_y={:.6}",
        s.pose.translation[0], s.bottom_y
    );
    // A convex hull would hold the box at the rims (y = 2); the floor is at 0.
    assert!(
        (0.9..1.5).contains(&s.bottom_y),
        "bottom_y {} outside valley",
        s.bottom_y
    );
    assert!(s.pose.translation[0].abs() < 0.2);
    let states = sim.static_mesh_states();
    assert_eq!(states.len(), 1);
    assert_eq!(states[0].mesh.triangles.len(), 4);
}

#[test]
fn invalid_meshes_are_rejected() {
    let bad_index = Arc::new(MeshShape {
        triangles: vec![[0, 1, 9]],
        ..(*pyramid()).clone()
    });
    let flat = Arc::new(MeshShape {
        positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
        triangles: vec![[0, 1, 2]],
    });
    for mesh in [bad_index, flat.clone()] {
        let spec = BoxSpec {
            mesh: Some(mesh),
            ..BoxSpec::default()
        };
        let mut sim = Simulation::new(Scenario::default()).unwrap();
        assert_eq!(sim.add_box(spec), Err(PhysicsError::InvalidConfiguration));
    }
    let static_mesh = |mesh| Scenario {
        static_meshes: vec![StaticMeshSpec {
            center: [0.0; 3],
            angle_z: 0.0,
            mesh,
            friction: 0.5,
            restitution: 0.0,
        }],
        ..Scenario::default()
    };
    let bad_index = Arc::new(MeshShape {
        triangles: vec![[0, 1, 9]],
        ..(*pyramid()).clone()
    });
    assert!(matches!(
        Simulation::new(static_mesh(bad_index)),
        Err(PhysicsError::InvalidConfiguration)
    ));
    // A flat ground plane is a valid static mesh.
    assert!(Simulation::new(static_mesh(flat)).is_ok());
}
