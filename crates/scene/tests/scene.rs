use flex_physics::{
    Abilities, Articulation, AxisLocks, BoxId, BoxSpec, ControlInput, ControllerSpec, JointBody,
    JointKind, JointSpec, PlatformSpec, Scenario,
};
use flex_scene::{
    AbilityName, Appearance, CameraConfig, Detection, ErrorCode, GameplayState, Goal,
    MAX_SCENE_BYTES, Outcome, SCHEMA, VisualTheme, parse, swept_entry,
};
use serde_json::{Value, json};

const DEFAULT: &str = include_str!("../../../schemas/examples/default.scene.json");
const CHAIN: &str = include_str!("../../../schemas/examples/two-link-chain.scene.json");

#[test]
fn gallery_examples_match_schema_and_run_for_ten_seconds() {
    for example in flex_scene::EXAMPLES {
        let doc: Value = serde_json::from_str(example.source).unwrap();
        assert!(schema_accepts(&doc), "{}", example.id);
        let scene = parse(example.source.as_bytes()).unwrap();
        assert!(scene.scenario().boxes.len() <= 64);
        let mut sim = scene.build().unwrap();
        let (mut penetration, mut abs_z, mut speed) = (0.0_f32, 0.0_f32, 0.0_f32);
        for _ in 0..600 {
            sim.advance_steps(1).unwrap();
            for id in sim.box_ids() {
                let state = sim.box_state(id).unwrap();
                penetration = penetration.max(-state.bottom_y);
                abs_z = abs_z.max(state.pose.translation[2].abs());
                speed = speed.max(
                    state
                        .linear_velocity
                        .iter()
                        .map(|v| v * v)
                        .sum::<f32>()
                        .sqrt(),
                );
            }
        }
        assert!(sim.diagnostics().fault.is_none(), "{}", example.id);
        println!(
            "{}: floor_penetration_m={penetration:.9} abs_z_m={abs_z:.9} speed_mps={speed:.6}",
            example.id
        );
        // Restitution produces a larger transient floor overlap in the bounce demo.
        let floor_limit = if example.id == "bounce" { 0.06 } else { 0.005 };
        assert!(penetration <= floor_limit, "{}: {penetration}", example.id);
        assert!(abs_z <= 0.001, "{}: {abs_z}", example.id);
        assert!(speed <= 50.0, "{}: {speed}", example.id);
    }
}

#[test]
fn comparisons_show_distinct_bounce_and_friction() {
    let build = |id| {
        let example = flex_scene::EXAMPLES
            .iter()
            .find(|example| example.id == id)
            .unwrap();
        parse(example.source.as_bytes()).unwrap().build().unwrap()
    };
    let mut bounce = build("bounce");
    bounce.advance_steps(55).unwrap();
    let mut heights = [0.0_f32; 3];
    for _ in 0..45 {
        bounce.advance_steps(1).unwrap();
        for (id, height) in heights.iter_mut().enumerate() {
            *height = height.max(
                bounce
                    .box_state(BoxId::from_index(id))
                    .unwrap()
                    .pose
                    .translation[1],
            );
        }
    }
    assert!(heights[2] > heights[1] + 0.2, "{heights:?}");
    assert!(heights[1] > heights[0] + 0.1, "{heights:?}");

    let mut friction = build("friction");
    friction.advance_steps(120).unwrap();
    let smooth = friction.box_state(BoxId::from_index(0)).unwrap();
    let rough = friction.box_state(BoxId::from_index(1)).unwrap();
    assert!(smooth.linear_velocity[0] > 1.9);
    assert!(rough.linear_velocity[0].abs() < 0.05);
    assert!(smooth.pose.translation[0] > 3.9);
    assert!(rough.pose.translation[0] < -2.0);
}

fn schema_accepts(doc: &Value) -> bool {
    let schema: Value = serde_json::from_str(SCHEMA).unwrap();
    jsonschema::validator_for(&schema).unwrap().is_valid(doc)
}

fn scene(extra: Value) -> Value {
    let mut doc = json!({ "format": "flex-scene", "version": 1 });
    doc.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    doc
}

fn errors(doc: &Value) -> Vec<(ErrorCode, String)> {
    parse(doc.to_string().as_bytes())
        .unwrap_err()
        .into_iter()
        .map(|e| (e.code, e.path))
        .collect()
}

#[test]
fn theme_defaults_to_classic_and_diorama_leaves_physics_unchanged() {
    let classic = scene(json!({ "bodies": [{ "id": "box", "center": [0, 2, 0] }] }));
    let mut diorama = classic.clone();
    diorama["theme"] = json!("diorama");
    assert!(schema_accepts(&classic));
    assert!(schema_accepts(&diorama));
    let classic = parse(classic.to_string().as_bytes()).unwrap();
    let diorama = parse(diorama.to_string().as_bytes()).unwrap();
    assert_eq!(classic.theme(), VisualTheme::Classic);
    assert_eq!(diorama.theme(), VisualTheme::Diorama);
    assert_eq!(classic.to_physics(), diorama.to_physics());
    let mut invalid = scene(json!({ "theme": "neon" }));
    assert!(!schema_accepts(&invalid));
    let err = parse(invalid.to_string().as_bytes()).unwrap_err();
    assert_eq!(err[0].code, ErrorCode::InvalidJson);
    invalid["theme"] = json!("classic");
    assert_eq!(
        parse(invalid.to_string().as_bytes()).unwrap().theme(),
        VisualTheme::Classic
    );
}

#[test]
fn lighting_round_trips_without_changing_physics() {
    let legacy = scene(json!({ "bodies": [{ "id": "box", "center": [0, 2, 0] }] }));
    let lighting = json!({
        "directional": { "direction": [1, -2, -3], "color": [1, 0.5, 0.25], "intensity": 2 },
        "ambient": { "color": [0.2, 0.3, 0.4], "intensity": 0.6 }
    });
    let mut lit = legacy.clone();
    lit["lighting"] = lighting.clone();
    assert!(schema_accepts(&lit));
    let legacy = parse(legacy.to_string().as_bytes()).unwrap();
    let lit = parse(lit.to_string().as_bytes()).unwrap();
    assert!(legacy.lighting().is_none());
    let serialized = serde_json::to_vec(lit.lighting().unwrap()).unwrap();
    assert_eq!(
        serde_json::from_slice::<flex_scene::Lighting>(&serialized).unwrap(),
        *lit.lighting().unwrap()
    );
    assert_eq!(legacy.to_physics(), lit.to_physics());
    let mut before = legacy.build().unwrap();
    let mut after = lit.build().unwrap();
    before.set_paused(true);
    after.set_paused(true);
    assert_eq!(
        before.box_state(BoxId::from_index(0)).unwrap(),
        after.box_state(BoxId::from_index(0)).unwrap()
    );
}

#[test]
fn lighting_rejects_zero_directions_and_invalid_components_with_paths() {
    let valid = json!({
        "directional": { "direction": [1, -2, -3], "color": [1, 1, 1], "intensity": 2 },
        "ambient": { "color": [0.2, 0.3, 0.4], "intensity": 0.6 }
    });
    for (pointer, value, path) in [
        (
            "/directional/direction",
            json!([0, 0, 0]),
            "/lighting/directional/direction",
        ),
        (
            "/directional/direction",
            json!([1e39, 0, 0]),
            "/lighting/directional/direction",
        ),
        (
            "/directional/color",
            json!([1, -0.1, 1]),
            "/lighting/directional/color",
        ),
        (
            "/directional/intensity",
            json!(-1),
            "/lighting/directional/intensity",
        ),
        (
            "/ambient/color",
            json!([1e39, 1, 1]),
            "/lighting/ambient/color",
        ),
        (
            "/ambient/intensity",
            json!(-0.1),
            "/lighting/ambient/intensity",
        ),
        (
            "/ambient/intensity",
            json!(1e39),
            "/lighting/ambient/intensity",
        ),
    ] {
        let mut lighting = valid.clone();
        *lighting.pointer_mut(pointer).unwrap() = value;
        let document = scene(json!({ "lighting": lighting }));
        assert!(errors(&document).contains(&(ErrorCode::InvalidValue, path.to_owned())));
        assert!(!schema_accepts(&document));
    }
    let document = scene(json!({ "lighting": null }));
    assert!(!schema_accepts(&document));
    assert_eq!(errors(&document)[0].0, ErrorCode::InvalidJson);
}

#[test]
fn scene_retains_model_render_data_without_changing_physics_geometry() {
    let source = scene(json!({
        "meshes": [{
            "id": "character",
            "model": "models/character.glb",
            "object": "Body"
        }]
    }));
    let model = flex_model::Model {
        meshes: vec![flex_model::Mesh {
            name: "Body".into(),
            positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            triangles: vec![[0, 1, 2]],
            render_primitives: vec![flex_model::RenderPrimitive {
                indices: vec![0, 1, 2],
                normals: vec![[0.0, 0.0, 1.0]; 3],
                tex_coords_0: Some(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
                tangents: None,
                material: Some(flex_model::Material {
                    base_color_factor: [0.3, 0.4, 0.5, 1.0],
                    metallic_factor: 0.2,
                    roughness_factor: 0.7,
                    emissive_factor: [0.0; 3],
                    base_color_texture: None,
                    metallic_roughness_texture: None,
                    normal_texture: None,
                    occlusion_texture: None,
                    emissive_texture: None,
                }),
                textures: Default::default(),
            }],
        }],
    };
    let mut loader = |path: &str| {
        assert_eq!(path, "models/character.glb");
        Ok(model.clone())
    };
    let parsed =
        flex_scene::parse_with_models(&source.to_string().into_bytes(), &mut loader).unwrap();

    let physics_mesh = &parsed.scenario().static_meshes[0].mesh;
    assert_eq!(physics_mesh.positions, model.meshes[0].positions);
    assert_eq!(physics_mesh.triangles, model.meshes[0].triangles);
    let render_mesh = parsed.static_render_meshes()[0].as_ref().unwrap();
    assert_eq!(
        render_mesh.render_primitives,
        model.meshes[0].render_primitives
    );
}

#[test]
fn default_example_is_the_physics_default() {
    let doc: Value = serde_json::from_str(DEFAULT).unwrap();
    assert!(schema_accepts(&doc));
    let scene = parse(DEFAULT.as_bytes()).unwrap();
    assert_eq!(
        scene.to_physics(),
        (Scenario::default(), Articulation::default())
    );
    assert_eq!(scene.name(), Some("default"));
    scene.build().unwrap();
}

#[test]
fn omitted_fields_use_physics_defaults() {
    let doc = scene(json!({ "bodies": [{ "id": "a" }] }));
    assert!(schema_accepts(&doc));
    let s = parse(doc.to_string().as_bytes()).unwrap();
    assert_eq!(
        s.to_physics(),
        (Scenario::default(), Articulation::default())
    );

    let empty = parse(scene(json!({})).to_string().as_bytes()).unwrap();
    assert!(empty.scenario().boxes.is_empty());
}

#[test]
fn opt_in_contact_settings_survive_scene_reset() {
    let doc = scene(json!({
        "world": { "static_contact_frequency_hz": 240 },
        "bodies": [{ "id": "a", "ccd": true, "soft_ccd_prediction": 0.1 }]
    }));
    assert!(schema_accepts(&doc));
    let scene = parse(doc.to_string().as_bytes()).unwrap();
    assert_eq!(scene.scenario().static_contact_frequency_hz, Some(240.0));
    assert_eq!(scene.scenario().boxes[0].soft_ccd_prediction, 0.1);
    let mut sim = scene.build().unwrap();
    sim.advance_steps(90).unwrap();
    let before = sim.box_state(BoxId::from_index(0)).unwrap();
    sim.reset();
    sim.advance_steps(90).unwrap();
    assert_eq!(sim.box_state(BoxId::from_index(0)).unwrap(), before);
}

#[test]
fn chain_example_converts_ids_locks_and_joints_in_order() {
    let doc: Value = serde_json::from_str(CHAIN).unwrap();
    assert!(schema_accepts(&doc));
    let scene = parse(CHAIN.as_bytes()).unwrap();
    let (a, b) = (BoxId::from_index(0), BoxId::from_index(1));
    assert_eq!(scene.box_id("link_a"), Some(a));
    assert_eq!(scene.box_id("link_b"), Some(b));
    assert_eq!(scene.box_id("world"), None);
    let planar = AxisLocks {
        translation: [false; 3],
        rotation: [true, true, false],
    };
    let link = |x| BoxSpec {
        center: [x, 4.0, 0.0],
        half_extents: [0.5, 0.1, 0.1],
        ..BoxSpec::default()
    };
    let hinge = |body1, body2, a1, a2| JointSpec {
        body1,
        body2,
        local_anchor1: a1,
        local_anchor2: a2,
        kind: JointKind::Revolute {
            local_axis1: [0.0, 0.0, 1.0],
            local_axis2: [0.0, 0.0, 1.0],
        },
        contacts_enabled: false,
    };
    assert_eq!(
        scene.to_physics(),
        (
            Scenario {
                boxes: vec![link(0.5), link(1.5)],
                ..Scenario::default()
            },
            Articulation {
                box_locks: vec![(a, planar), (b, planar)],
                joints: vec![
                    hinge(
                        JointBody::World,
                        JointBody::Box(a),
                        [0.0, 4.0, 0.0],
                        [-0.5, 0.0, 0.0]
                    ),
                    hinge(
                        JointBody::Box(a),
                        JointBody::Box(b),
                        [0.5, 0.0, 0.0],
                        [-0.5, 0.0, 0.0]
                    ),
                ],
            },
        )
    );
    let mut sim = scene.build().unwrap();
    assert_eq!(sim.joint_ids().count(), 2);
    sim.advance_steps(60).unwrap();
    assert!(sim.diagnostics().fault.is_none());
}

#[test]
fn schema_and_parser_reject_structural_and_range_errors() {
    let cases = [
        (json!({ "extra": 1 }), ErrorCode::InvalidJson, ""),
        (
            json!({ "bodies": [{}] }),
            ErrorCode::InvalidId,
            "/bodies/0/id",
        ),
        (
            json!({ "bodies": [{ "id": "Bad" }] }),
            ErrorCode::InvalidId,
            "/bodies/0/id",
        ),
        (
            json!({ "bodies": [{ "id": "world" }] }),
            ErrorCode::ReservedId,
            "/bodies/0/id",
        ),
        (
            json!({ "bodies": [{ "id": "a", "restitution": 1.5 }] }),
            ErrorCode::InvalidValue,
            "/bodies/0/restitution",
        ),
        (
            json!({ "bodies": [{ "id": "a", "linear_velocity": [0, 0, 1] }] }),
            ErrorCode::InvalidValue,
            "/bodies/0/linear_velocity/2",
        ),
        (
            json!({ "bodies": [{ "id": "a", "mass": 0 }] }),
            ErrorCode::InvalidValue,
            "/bodies/0/mass",
        ),
        (
            json!({ "bodies": [{ "id": "a", "shape": { "type": "sphere" } }] }),
            ErrorCode::InvalidJson,
            "",
        ),
        (
            json!({ "floor": { "half_extents": [1, 0, 1] } }),
            ErrorCode::InvalidValue,
            "/floor/half_extents",
        ),
        (
            json!({ "world": { "solver_iterations": 0 } }),
            ErrorCode::InvalidValue,
            "/world/solver_iterations",
        ),
        (
            json!({ "world": { "static_contact_frequency_hz": 0 } }),
            ErrorCode::InvalidValue,
            "/world/static_contact_frequency_hz",
        ),
        (
            json!({ "world": { "static_contact_frequency_hz": null } }),
            ErrorCode::InvalidJson,
            "",
        ),
        (
            json!({ "bodies": [{ "id": "a", "soft_ccd_prediction": -0.1 }] }),
            ErrorCode::InvalidValue,
            "/bodies/0/soft_ccd_prediction",
        ),
        (
            json!({ "bodies": [{ "id": "a" }], "joints": [{ "kind": "revolute", "body1": "world", "body2": "a" }] }),
            ErrorCode::InvalidValue,
            "/joints/0/axis1",
        ),
        (
            json!({ "bodies": [{ "id": "a" }], "joints": [{ "kind": "spherical", "body1": "world", "body2": "a", "axis1": [0, 0, 1] }] }),
            ErrorCode::InvalidValue,
            "/joints/0/axis1",
        ),
        (
            json!({ "bodies": [{ "id": "a" }], "joints": [{ "body1": "world", "body2": "a" }] }),
            ErrorCode::InvalidValue,
            "/joints/0/kind",
        ),
    ];
    for (extra, code, path) in cases {
        let doc = scene(extra);
        assert!(!schema_accepts(&doc), "schema accepted {doc}");
        let found = errors(&doc);
        assert_eq!(found[0], (code, path.to_string()), "{doc}");
    }
}

#[test]
fn format_and_version_are_checked_before_fields() {
    for (doc, code) in [
        (json!({ "version": 1 }), ErrorCode::UnsupportedFormat),
        (
            json!({ "format": "flex-scene", "version": 2, "future": true }),
            ErrorCode::UnsupportedVersion,
        ),
        (
            json!({ "format": "flex-scene" }),
            ErrorCode::UnsupportedVersion,
        ),
    ] {
        assert!(!schema_accepts(&doc));
        assert_eq!(errors(&doc)[0].0, code);
    }
    assert_eq!(parse(b"[1").unwrap_err()[0].code, ErrorCode::InvalidJson);
}

#[test]
fn parser_reports_every_semantic_error_with_paths() {
    let doc = scene(json!({
        "bodies": [{ "id": "a" }, { "id": "a", "mass": 1e39 }],
        "joints": [
            { "id": "a", "kind": "spherical", "body1": "a", "body2": "a" },
            { "kind": "revolute", "body1": "ghost", "body2": "world", "axis1": [0, 0, 1e-7], "axis2": [0, 0, 1] }
        ]
    }));
    // Duplicate, unknown and self references and f32 overflow are parser-only.
    assert!(schema_accepts(&doc));
    assert_eq!(
        errors(&doc),
        [
            (ErrorCode::DuplicateId, "/bodies/1/id".into()),
            (ErrorCode::InvalidValue, "/bodies/1/mass".into()),
            (ErrorCode::DuplicateId, "/joints/0/id".into()),
            (ErrorCode::SelfJoint, "/joints/0/body2".into()),
            (ErrorCode::UnknownBody, "/joints/1/body1".into()),
            (ErrorCode::InvalidValue, "/joints/1/axis1".into()),
        ]
    );
}

#[test]
fn opt_in_contact_settings_reject_values_not_representable_as_f32() {
    let doc = scene(json!({
        "world": { "static_contact_frequency_hz": 1e39 },
        "bodies": [{ "id": "a", "soft_ccd_prediction": 1e39 }]
    }));
    assert!(schema_accepts(&doc));
    assert_eq!(
        errors(&doc),
        [
            (
                ErrorCode::InvalidValue,
                "/world/static_contact_frequency_hz".into()
            ),
            (
                ErrorCode::InvalidValue,
                "/bodies/0/soft_ccd_prediction".into()
            )
        ]
    );
}

#[test]
fn size_and_count_limits_are_enforced() {
    let big = vec![b' '; MAX_SCENE_BYTES + 1];
    assert_eq!(parse(&big).unwrap_err()[0].code, ErrorCode::TooLarge);
    let bodies: Vec<Value> = (0..1001)
        .map(|i| json!({ "id": format!("b{i}") }))
        .collect();
    let doc = scene(json!({ "bodies": bodies }));
    assert!(!schema_accepts(&doc));
    assert_eq!(
        errors(&doc),
        [(ErrorCode::LimitExceeded, "/bodies".to_string())]
    );
}

#[test]
fn platforms_and_player_map_defaults_and_explicit_parameters() {
    let doc = scene(json!({
        "bodies": [{"id": "a"}, {"id": "b"}],
        "platforms": [{}, {"id": "ledge", "center": [2, 3, 0],
            "half_extents": [2, 0.1, 1], "angle_z": 0.2, "friction": 0.9, "restitution": 0.3,
            "permeable": true}],
        "player": {"body": "b"}
    }));
    assert!(schema_accepts(&doc));
    let s = parse(doc.to_string().as_bytes()).unwrap();
    assert_eq!(s.player(), Some(BoxId::from_index(1)));
    assert!(s.gameplay().is_none());
    assert_eq!(
        s.scenario().controller,
        Some(ControllerSpec {
            body: BoxId::from_index(1),
            ..ControllerSpec::default()
        })
    );
    assert_eq!(
        s.scenario().platforms,
        [
            PlatformSpec::default(),
            PlatformSpec {
                center: [2.0, 3.0, 0.0],
                half_extents: [2.0, 0.1, 1.0],
                angle_z: 0.2,
                friction: 0.9,
                restitution: 0.3,
                permeable: true,
            }
        ]
    );
    let mut doc = doc;
    doc["player"] = json!({"body": "a", "max_speed": 3, "acceleration": 20,
        "air_acceleration": 8, "jump_speed": 4, "coyote_steps": 6,
        "jump_buffer_steps": 5, "jump_release_scale": 0.5, "ground_normal_min_y": 0.5,
        "squeeze_height_scale": 0.4, "squeeze_width_scale": 1.5, "wall_normal_min_x": 0.8,
        "wall_slide_speed": 0.5, "wall_jump_speed_x": 3, "heavy_mass_scale": 6,
        "melt_height_scale": 0.3, "melt_width_scale": 1.2, "melt_speed_scale": 0.5,
        "melt_mass_scale": 0.2, "start_abilities": ["stick", "squeeze", "melt"]});
    assert!(schema_accepts(&doc));
    let s = parse(doc.to_string().as_bytes()).unwrap();
    assert_eq!(
        s.scenario().controller,
        Some(ControllerSpec {
            body: BoxId::from_index(0),
            max_speed: 3.0,
            acceleration: 20.0,
            air_acceleration: 8.0,
            jump_speed: 4.0,
            coyote_steps: 6,
            jump_buffer_steps: 5,
            jump_release_scale: 0.5,
            ground_normal_min_y: 0.5,
            squeeze_height_scale: 0.4,
            squeeze_width_scale: 1.5,
            wall_normal_min_x: 0.8,
            wall_slide_speed: 0.5,
            wall_jump_speed_x: 3.0,
            heavy_mass_scale: 6.0,
            melt_height_scale: 0.3,
            melt_width_scale: 1.2,
            melt_speed_scale: 0.5,
            melt_mass_scale: 0.2,
            soft_body: None,
        })
    );
    let expected = Abilities {
        squeeze: true,
        stick: true,
        heavy: false,
        melt: true,
    };
    assert_eq!(s.start_abilities(), expected);
    let mut sim = s.build().unwrap();
    assert_eq!(sim.platform_states().len(), 2);
    assert_eq!(sim.abilities(), Some(expected));
    sim.advance_steps(3).unwrap();
    sim.reset();
    assert_eq!(sim.abilities(), Some(expected));
}

#[test]
fn player_ability_fields_report_precise_paths() {
    let base = json!({
        "format": "flex-scene", "version": 1,
        "bodies": [{"id": "a"}],
        "player": {"body": "a"}
    });
    for (field, value) in [
        ("squeeze_height_scale", json!(0.1)),
        ("squeeze_width_scale", json!(2.5)),
        ("wall_normal_min_x", json!(1.5)),
        ("wall_slide_speed", json!(-1)),
        ("wall_jump_speed_x", json!(-0.5)),
        ("heavy_mass_scale", json!(0.5)),
        ("melt_height_scale", json!(0.1)),
        ("melt_width_scale", json!(0.2)),
        ("melt_speed_scale", json!(1.5)),
        ("melt_mass_scale", json!(0.0)),
    ] {
        let mut doc = base.clone();
        doc["player"][field] = value;
        assert!(!schema_accepts(&doc), "schema accepted {field}");
        let errors = parse(doc.to_string().as_bytes()).unwrap_err();
        assert!(
            errors
                .iter()
                .any(|e| e.code == ErrorCode::InvalidValue && e.path == format!("/player/{field}")),
            "{field}: {errors:?}"
        );
    }
    let mut doc = base.clone();
    doc["player"]["start_abilities"] = json!(["heavy", "heavy"]);
    assert!(!schema_accepts(&doc));
    let errors = parse(doc.to_string().as_bytes()).unwrap_err();
    assert!(
        errors.iter().any(|e| e.path == "/player/start_abilities/1"),
        "{errors:?}"
    );
    let mut doc = base;
    doc["player"]["start_abilities"] = json!(["fly"]);
    assert!(!schema_accepts(&doc));
    assert!(parse(doc.to_string().as_bytes()).is_err());
}

#[test]
fn gameplay_validation_reports_precise_paths() {
    for (extra, code, path) in [
        (
            json!({"player": {"body": "ghost"}}),
            ErrorCode::UnknownBody,
            "/player/body",
        ),
        (
            json!({"platforms": [{"id": "ledge"}], "player": {"body": "ledge"}}),
            ErrorCode::UnknownBody,
            "/player/body",
        ),
        (
            json!({"player": {"body": "world"}}),
            ErrorCode::UnknownBody,
            "/player/body",
        ),
        (json!({"player": {}}), ErrorCode::InvalidId, "/player/body"),
        (
            json!({"platforms": [{"half_extents": [1, 0, 1]}]}),
            ErrorCode::InvalidValue,
            "/platforms/0/half_extents",
        ),
        (
            json!({"platforms": [{"center": [1e39, 0, 0]}]}),
            ErrorCode::InvalidValue,
            "/platforms/0/center",
        ),
        (
            json!({"platforms": [{"friction": -1}]}),
            ErrorCode::InvalidValue,
            "/platforms/0/friction",
        ),
        (
            json!({"platforms": [{"restitution": 2}]}),
            ErrorCode::InvalidValue,
            "/platforms/0/restitution",
        ),
        (
            json!({"platforms": [{"id": "a"}]}),
            ErrorCode::DuplicateId,
            "/platforms/0/id",
        ),
        (
            json!({"platforms": [{"id": "world"}]}),
            ErrorCode::ReservedId,
            "/platforms/0/id",
        ),
        (
            json!({"player": {"body": "a", "acceleration": -1}}),
            ErrorCode::InvalidValue,
            "/player/acceleration",
        ),
        (
            json!({"player": {"body": "a", "jump_speed": 1e39}}),
            ErrorCode::InvalidValue,
            "/player/jump_speed",
        ),
        (
            json!({"player": {"body": "a", "coyote_steps": 31}}),
            ErrorCode::InvalidValue,
            "/player/coyote_steps",
        ),
        (
            json!({"player": {"body": "a", "jump_buffer_steps": 31}}),
            ErrorCode::InvalidValue,
            "/player/jump_buffer_steps",
        ),
        (
            json!({"player": {"body": "a", "jump_release_scale": -0.1}}),
            ErrorCode::InvalidValue,
            "/player/jump_release_scale",
        ),
        (
            json!({"player": {"body": "a", "jump_release_scale": 1.1}}),
            ErrorCode::InvalidValue,
            "/player/jump_release_scale",
        ),
        (
            json!({"player": {"body": "a", "ground_normal_min_y": 1.1}}),
            ErrorCode::InvalidValue,
            "/player/ground_normal_min_y",
        ),
        (
            json!({"gameplay": {"goal": {"center": [0, 0, 0], "half_extents": [1, 1, 1]}, "kill_y": -3}}),
            ErrorCode::InvalidValue,
            "/gameplay",
        ),
        (
            json!({"player": {"body": "a"}, "gameplay": {"goal": {"center": [0, 0, 0], "half_extents": [0, 1, 1]}, "kill_y": -3}}),
            ErrorCode::InvalidValue,
            "/gameplay/goal/half_extents",
        ),
        (
            json!({"player": {"body": "a"}, "gameplay": {"goal": {"center": [0, 0, 0], "half_extents": [1, 1, 1]}, "kill_y": 1e39}}),
            ErrorCode::InvalidValue,
            "/gameplay/kill_y",
        ),
    ] {
        let mut doc = scene(json!({"bodies": [{"id": "a"}]}));
        doc.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        assert!(errors(&doc).contains(&(code, path.into())), "{doc}");
    }
    let doc = scene(json!({"platforms": vec![json!({}); 1001]}));
    assert!(!schema_accepts(&doc));
    assert_eq!(
        errors(&doc),
        [(ErrorCode::LimitExceeded, "/platforms".into())]
    );
}

#[test]
fn gameplay_is_pure_and_uses_center_boundaries_with_loss_precedence() {
    for (center, kill_y, outcome) in [
        ([1.0, 1.0, 1.0], -3.0, Outcome::Won),
        ([1.01, 0.0, 0.0], -3.0, Outcome::Playing),
        ([0.0, 0.0, 1.01], -3.0, Outcome::Playing),
        ([0.0, -1.0, 0.0], -1.0, Outcome::Won),
        ([0.0, -1.01, 0.0], -1.0, Outcome::Lost),
        ([0.0, 0.0, 0.0], 0.1, Outcome::Lost),
    ] {
        let doc = scene(json!({"bodies": [{"id": "a", "center": center}],
            "player": {"body": "a"}, "gameplay": {"goal": {
                "center": [0, 0, 0], "half_extents": [1, 1, 1]}, "kill_y": kill_y}}));
        assert!(schema_accepts(&doc));
        let s = parse(doc.to_string().as_bytes()).unwrap();
        let sim = s.build().unwrap();
        let before = sim.box_state(s.player().unwrap()).unwrap();
        assert_eq!(s.gameplay().unwrap().evaluate(&sim), outcome);
        assert_eq!(sim.box_state(s.player().unwrap()).unwrap(), before);
        assert_eq!(s.gameplay().unwrap().evaluate(&sim), outcome);
    }
}

#[test]
fn swept_entry_handles_stationary_pass_grazing_and_zero_length_segments() {
    let trigger = Goal {
        center: [0.0; 3],
        half_extents: [0.05; 3],
    };
    let player_half = [0.1; 3];

    assert_eq!(
        swept_entry([0.0; 3], [0.0; 3], player_half, trigger),
        Some(0.0)
    );
    assert_eq!(swept_entry([1.0; 3], [1.0; 3], player_half, trigger), None);

    // A 30 m/s player moves 0.5 m in a 60 Hz step and crosses the trigger.
    let entry = swept_entry([-0.25, 0.0, 0.0], [0.25, 0.0, 0.0], player_half, trigger)
        .expect("crossing should be detected");
    assert!((entry - 0.2).abs() <= f32::EPSILON);

    assert_eq!(
        swept_entry([-1.0, 0.15, 0.0], [1.0, 0.15, 0.0], player_half, trigger),
        Some(0.425)
    );
    assert_eq!(
        swept_entry(
            [-1.0, 0.1501, 0.0],
            [1.0, 0.1501, 0.0],
            player_half,
            trigger
        ),
        None
    );
}

#[test]
fn gameplay_detection_is_opt_in_and_schema_limited() {
    let base = scene(json!({
        "bodies": [{"id": "a"}],
        "player": {"body": "a"},
        "gameplay": {
            "goal": {"center": [0, 0, 0], "half_extents": [1, 1, 1]},
            "kill_y": -3
        }
    }));
    assert!(schema_accepts(&base));
    let scene = parse(base.to_string().as_bytes()).unwrap();
    assert_eq!(scene.gameplay().unwrap().detection, Detection::Center);

    let mut swept = base.clone();
    swept["gameplay"]["detection"] = json!("swept_bounds");
    assert!(schema_accepts(&swept));
    assert_eq!(
        parse(swept.to_string().as_bytes())
            .unwrap()
            .gameplay()
            .unwrap()
            .detection,
        Detection::SweptBounds
    );
    swept["gameplay"]["detection"] = json!("unknown");
    assert!(!schema_accepts(&swept));
}

#[test]
fn pickups_are_validated_latched_and_reset_without_mutating_physics() {
    let mut document = scene(json!({
        "world": {"gravity": [0, 0, 0]},
        "bodies": [{"id": "player", "center": [0, 2, 0]}],
        "player": {"body": "player"},
        "gameplay": {
            "goal": {"center": [10, 2, 0], "half_extents": [0.2, 0.2, 0.2]},
            "kill_y": -10,
            "pickups": [{
                "id": "squeeze-upgrade",
                "ability": "squeeze",
                "center": [0, 2, 0],
                "half_extents": [0.2, 0.2, 0.2]
            }]
        }
    }));
    assert!(schema_accepts(&document));
    let scene = parse(document.to_string().as_bytes()).unwrap();
    let gameplay = scene.gameplay().unwrap();
    let mut simulation = scene.build().unwrap();
    let mut state = GameplayState::new(gameplay, &simulation);

    simulation.advance_steps(1).unwrap();
    assert_eq!(
        state.observe(gameplay, &simulation),
        vec![AbilityName::Squeeze]
    );
    assert_eq!(state.collected(), &[true]);
    assert_eq!(simulation.abilities(), Some(Abilities::default()));
    assert!(state.observe(gameplay, &simulation).is_empty());

    state.reset(gameplay, &simulation);
    assert_eq!(state.collected(), &[false]);
    assert_eq!(
        state.observe(gameplay, &simulation),
        vec![AbilityName::Squeeze]
    );

    document["gameplay"]["pickups"][0]["ability"] = json!("flight");
    assert!(!schema_accepts(&document));
    let errors = parse(document.to_string().as_bytes()).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.path == "/gameplay/pickups/0/ability")
    );
}

#[test]
fn blob_appearance_and_camera_follow_are_optional_validated_scene_settings() {
    let mut document = scene(json!({
        "bodies": [{"id": "player"}],
        "player": {"body": "player", "appearance": "blob"},
        "camera": {"follow": true, "bounds_x": [-10, 30]}
    }));
    assert!(schema_accepts(&document));
    let parsed = parse(document.to_string().as_bytes()).unwrap();
    assert_eq!(parsed.appearance(), Appearance::Blob);
    assert_eq!(
        parsed.camera(),
        Some(CameraConfig {
            follow: true,
            bounds_x: [-10.0, 30.0],
            dead_zone_x: 1.5,
        })
    );
    document["player"]["appearance"] = json!("sponge");
    assert!(schema_accepts(&document));
    assert_eq!(
        parse(document.to_string().as_bytes()).unwrap().appearance(),
        Appearance::Sponge
    );

    let default = parse(
        scene(json!({"bodies": [{"id": "player"}], "player": {"body": "player"}}))
            .to_string()
            .as_bytes(),
    )
    .unwrap();
    assert_eq!(default.appearance(), Appearance::Box);
    assert_eq!(default.camera(), None);

    let invalid = scene(json!({"camera": {"follow": true, "bounds_x": [2, 1]}}));
    assert!(
        parse(invalid.to_string().as_bytes())
            .unwrap_err()
            .iter()
            .any(|error| error.path == "/camera/follow")
    );
    let invalid = scene(json!({
        "bodies": [{"id": "player"}],
        "player": {"body": "player"},
        "camera": {"follow": true, "bounds_x": [2, 1]}
    }));
    assert!(
        parse(invalid.to_string().as_bytes())
            .unwrap_err()
            .iter()
            .any(|error| error.path == "/camera/bounds_x")
    );
}

#[test]
fn swept_pickup_detects_a_fast_pass() {
    let scene = parse(
        scene(json!({
            "world": {"gravity": [0, 0, 0]},
            "bodies": [{"id": "player", "center": [-2, 2, 0]}],
            "player": {
                "body": "player",
                "max_speed": 120,
                "acceleration": 10000,
                "air_acceleration": 10000
            },
            "gameplay": {
                "goal": {"center": [20, 2, 0], "half_extents": [0.2, 0.2, 0.2]},
                "kill_y": -10,
                "detection": "swept_bounds",
                "pickups": [{
                    "id": "heavy-upgrade",
                    "ability": "heavy",
                    "center": [-1, 2, 0],
                    "half_extents": [0.01, 0.2, 0.2]
                }]
            }
        }))
        .to_string()
        .as_bytes(),
    )
    .unwrap();
    let gameplay = scene.gameplay().unwrap();
    let mut simulation = scene.build().unwrap();
    let mut state = GameplayState::new(gameplay, &simulation);
    simulation
        .set_control_input(ControlInput {
            move_x: 1.0,
            ..ControlInput::default()
        })
        .unwrap();
    simulation.advance_steps(1).unwrap();
    assert_eq!(
        state.observe(gameplay, &simulation),
        vec![AbilityName::Heavy]
    );
    assert_eq!(state.collected(), &[true]);
}

#[test]
fn prototype_level_script_wins_idle_plays_and_walking_falls() {
    let source = flex_scene::EXAMPLES
        .iter()
        .find(|e| e.id == "prototype-level")
        .unwrap()
        .source;
    let scene = parse(source.as_bytes()).unwrap();
    let gameplay = scene.gameplay().unwrap();
    let mut idle = scene.build().unwrap();
    for _ in 0..600 {
        idle.advance_steps(1).unwrap();
        assert_eq!(gameplay.evaluate(&idle), Outcome::Playing);
    }
    let mut walking = scene.build().unwrap();
    let mut lost = false;
    for step in 0..600 {
        walking
            .set_control_input(ControlInput {
                move_x: -1.0,
                jump: false,
                ..ControlInput::default()
            })
            .unwrap();
        walking.advance_steps(1).unwrap();
        if gameplay.evaluate(&walking) == Outcome::Lost {
            println!("lost_step={}", step + 1);
            lost = true;
            break;
        }
    }
    assert!(lost, "walking without jumps must fall into the pit");
    let mut sim = scene.build().unwrap();
    let (mut max_speed, mut abs_z) = (0.0_f32, 0.0_f32);
    for step in 0..360 {
        sim.set_control_input(ControlInput {
            move_x: if (30..78).contains(&step) || (110..155).contains(&step) || step >= 180 {
                1.0
            } else {
                0.0
            },
            jump: [48, 115, 180].contains(&step),
            ..ControlInput::default()
        })
        .unwrap();
        sim.advance_steps(1).unwrap();
        let player = sim.box_state(scene.player().unwrap()).unwrap();
        let [x, y, _] = player.pose.translation;
        assert!(
            x - 0.3 >= -7.11 && x + 0.3 <= 7.11,
            "camera X at step {step}"
        );
        assert!(y - 0.5 >= -2.0 && y + 0.5 <= 6.0, "camera Y at step {step}");
        for id in sim.box_ids() {
            let state = sim.box_state(id).unwrap();
            assert!(state.pose.translation.iter().all(|v| v.is_finite()));
            let speed = state
                .linear_velocity
                .iter()
                .map(|v| v * v)
                .sum::<f32>()
                .sqrt();
            assert!(speed.is_finite() && speed <= 50.0);
            max_speed = max_speed.max(speed);
            abs_z = abs_z.max(state.pose.translation[2].abs());
        }
        assert!(abs_z <= 0.001);
        assert!(sim.diagnostics().fault.is_none());
        match gameplay.evaluate(&sim) {
            Outcome::Won => {
                assert_eq!(sim.controller_state().unwrap().jumps, 3);
                println!(
                    "won_step={} center={:?} jumps={} max_speed_mps={max_speed:.6} max_abs_z_m={abs_z:.9}",
                    step + 1,
                    player.pose.translation,
                    sim.controller_state().unwrap().jumps
                );
                return;
            }
            Outcome::Lost => panic!("lost at step {step}: {:?}", player.pose.translation),
            Outcome::Playing => {}
        }
    }
    panic!("script did not reach the goal");
}

const BLENDER: &str = include_str!("../../../schemas/examples/blender-model.scene.json");

fn examples_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas/examples")
}

#[test]
fn inline_meshes_build_convex_bodies_and_static_trimeshes() {
    let pyramid = json!({
        "positions": [[-0.5, -0.5, -0.5], [0.5, -0.5, -0.5], [0.5, -0.5, 0.5], [-0.5, -0.5, 0.5], [0, 0.5, 0]],
        "triangles": [[0, 1, 2], [0, 2, 3], [3, 2, 4], [2, 1, 4], [1, 0, 4], [0, 3, 4]]
    });
    let mut shape = pyramid.clone();
    shape["type"] = json!("mesh");
    let mut ground = pyramid.clone();
    ground["id"] = json!("ground");
    ground["center"] = json!([4, 0.5, 0]);
    let doc = scene(json!({
        "bodies": [{ "id": "pyramid", "center": [0, 1.5, 0], "shape": shape }],
        "meshes": [ground]
    }));
    assert!(schema_accepts(&doc));
    let scene = parse(doc.to_string().as_bytes()).unwrap();
    let (scenario, _) = scene.to_physics();
    assert_eq!(scenario.boxes[0].mesh.as_ref().unwrap().triangles.len(), 6);
    assert_eq!(scenario.static_meshes[0].center, [4.0, 0.5, 0.0]);
    let mut sim = scene.build().unwrap();
    sim.advance_steps(240).unwrap();
    let state = sim.box_state(BoxId::from_index(0)).unwrap();
    assert!(state.bottom_y.abs() <= 0.01, "{}", state.bottom_y);
    assert_eq!(sim.static_mesh_states().len(), 1);
}

#[test]
fn invalid_meshes_report_precise_paths() {
    let flat = json!({
        "type": "mesh",
        "positions": [[0, 0, 0], [1, 0, 0], [0, 0, 1]],
        "triangles": [[0, 1, 2]]
    });
    let bad_index =
        json!({ "positions": [[0, 0, 0], [1, 0, 0], [0, 0, 1]], "triangles": [[0, 1, 3]] });
    let doc = scene(json!({
        "bodies": [
            { "id": "flat", "shape": flat },
            { "id": "both", "shape": { "type": "mesh", "model": "a.glb", "positions": [[0, 0, 0]] } }
        ],
        "meshes": [bad_index, { "triangles": [[0, 1, 2]] }]
    }));
    assert!(!schema_accepts(&doc));
    let got = errors(&doc);
    for path in [
        "/bodies/0/shape",
        "/bodies/1/shape",
        "/meshes/0",
        "/meshes/1",
    ] {
        assert!(
            got.contains(&(ErrorCode::InvalidValue, path.into())),
            "{path}: {got:?}"
        );
    }
}

#[test]
fn model_references_need_a_loader_and_a_safe_path() {
    let doc = scene(json!({ "meshes": [{ "model": "level.glb" }] }));
    assert!(schema_accepts(&doc));
    assert_eq!(
        errors(&doc),
        vec![(ErrorCode::ModelUnavailable, "/meshes/0/model".into())]
    );
    let unsafe_paths = [
        "../level.glb",
        "C:/level.glb",
        "/level.glb",
        "a//b.glb",
        "level.obj",
    ];
    let doc = scene(json!({
        "meshes": unsafe_paths.iter().map(|m| json!({ "model": m })).collect::<Vec<_>>()
    }));
    let mut calls = 0;
    let result = flex_scene::parse_with_models(doc.to_string().as_bytes(), &mut |_| {
        calls += 1;
        Err(flex_model::ModelError::NoMeshes)
    });
    let got: Vec<_> = result
        .unwrap_err()
        .into_iter()
        .map(|e| (e.code, e.path))
        .collect();
    assert_eq!(calls, 0);
    for i in 0..unsafe_paths.len() {
        assert!(got.contains(&(ErrorCode::InvalidValue, format!("/meshes/{i}/model"))));
    }
}

#[test]
fn blender_example_loads_each_model_once_and_settles_in_the_valley() {
    let doc: Value = serde_json::from_str(BLENDER).unwrap();
    assert!(schema_accepts(&doc));
    let dir = examples_dir();
    let mut loads = Vec::new();
    let scene = flex_scene::parse_with_models(BLENDER.as_bytes(), &mut |model| {
        loads.push(model.to_owned());
        flex_model::load_file(&dir.join(model))
    })
    .unwrap();
    assert_eq!(loads, ["models/blender-demo.glb"]);
    let rock = scene.box_id("rock").unwrap();
    let mut sim = scene.build().unwrap();
    let (mut min_bottom, mut max_x) = (f32::MAX, 0.0_f32);
    for _ in 0..600 {
        sim.advance_steps(1).unwrap();
        let state = sim.box_state(rock).unwrap();
        min_bottom = min_bottom.min(state.bottom_y);
        max_x = max_x.max(state.pose.translation[0].abs());
    }
    let state = sim.box_state(rock).unwrap();
    println!(
        "blender-model: rock x={:.4} bottom_y={:.6} min_bottom_y={min_bottom:.6} max_abs_x={max_x:.4} speed={:.4}",
        state.pose.translation[0],
        state.bottom_y,
        state
            .linear_velocity
            .iter()
            .map(|v| v * v)
            .sum::<f32>()
            .sqrt()
    );
    assert!(sim.diagnostics().fault.is_none());
    assert!(max_x < 4.0, "rock left the valley: {max_x}");
    // The trench floor of the Blender valley is 0.25 m above the ground.
    assert!(
        min_bottom > 0.245,
        "rock went through the valley: {min_bottom}"
    );

    let missing = BLENDER.replace("\"Valley\"", "\"Missing\"");
    let errors = flex_scene::parse_with_models(missing.as_bytes(), &mut |model| {
        flex_model::load_file(&dir.join(model))
    })
    .unwrap_err();
    assert_eq!(errors[0].code, ErrorCode::InvalidModel);
    assert_eq!(errors[0].path, "/meshes/0/object");
}

#[test]
fn polyhaven_assets_are_centered_scaled_and_load_as_a_scene() {
    let dir = examples_dir();
    let source = include_bytes!("../../../schemas/examples/polyhaven.scene.json");
    assert!(schema_accepts(&serde_json::from_slice(source).unwrap()));
    let expected = [
        ("player", [0.8, 0.8, 0.6], 4288),
        ("obstacle", [0.9, 0.65, 0.6], 5176),
        ("platform", [2.4, 0.25, 1.2], 3520),
    ];
    for (role, size, triangles) in expected {
        let model = flex_model::load_file(&dir.join(format!("models/polyhaven/{role}/model.gltf")))
            .unwrap();
        let mesh = model.merged(role).unwrap();
        assert_eq!(mesh.triangles.len(), triangles);
        let (min, max) = mesh.bounds().unwrap();
        for axis in 0..3 {
            assert!((max[axis] - min[axis] - size[axis]).abs() < 0.00001);
            assert!((max[axis] + min[axis]).abs() < 0.00001);
        }
    }
    let mut loads = Vec::new();
    let scene = flex_scene::parse_with_models(source, &mut |model| {
        loads.push(model.to_owned());
        flex_model::load_file(&dir.join(model))
    })
    .unwrap();
    assert_eq!(loads.len(), 3, "the two platforms share one model load");
    assert_eq!(scene.scenario().static_meshes.len(), 2);
    assert_eq!(scene.player(), scene.box_id("player"));
    let mut sim = scene.build().unwrap();
    let (mut penetration, mut abs_z, mut speed) = (0.0_f32, 0.0_f32, 0.0_f32);
    let mut aabb_penetration = 0.0_f32;
    for _ in 0..600 {
        sim.advance_steps(1).unwrap();
        assert!(sim.diagnostics().fault.is_none());
        for id in sim.box_ids() {
            let state = sim.box_state(id).unwrap();
            assert!(state.pose.translation.iter().all(|v| v.is_finite()));
            assert!(state.pose.rotation.iter().all(|v| v.is_finite()));
            assert!(state.linear_velocity.iter().all(|v| v.is_finite()));
            assert!(state.angular_velocity.iter().all(|v| v.is_finite()));
            assert!(state.bottom_y.is_finite());
            aabb_penetration = aabb_penetration.max(-state.bottom_y);
            let [x, y, z, w] = state.pose.rotation;
            let mesh = scene.scenario().boxes[id.index()].mesh.as_ref().unwrap();
            // Measure actual transformed vertices, not a rotated local AABB.
            let bottom = mesh
                .positions
                .iter()
                .map(|p| {
                    state.pose.translation[1]
                        + 2.0 * (x * y + z * w) * p[0]
                        + (1.0 - 2.0 * (x * x + z * z)) * p[1]
                        + 2.0 * (y * z - x * w) * p[2]
                })
                .fold(f32::MAX, f32::min);
            penetration = penetration.max(-bottom);
            abs_z = abs_z.max(state.pose.translation[2].abs());
            speed = speed.max(
                state
                    .linear_velocity
                    .iter()
                    .map(|v| v * v)
                    .sum::<f32>()
                    .sqrt(),
            );
        }
    }
    println!(
        "polyhaven: vertex_floor_penetration_m={penetration:.9} aabb_floor_overlap_m={aabb_penetration:.9} abs_z_m={abs_z:.9} speed_mps={speed:.6}"
    );
    assert!(penetration <= 0.005, "floor penetration: {penetration} m");
    assert!(
        aabb_penetration <= 0.005,
        "AABB floor overlap: {aabb_penetration} m"
    );
    assert!(abs_z <= 0.001, "{abs_z}");
    assert!(speed <= 50.0, "{speed}");
}

#[test]
fn prototype_bounce_pad_rebounds_the_player() {
    let source = flex_scene::EXAMPLES
        .iter()
        .find(|example| example.id == "prototype-level")
        .unwrap()
        .source;
    let mut document: Value = serde_json::from_str(source).unwrap();
    document["bodies"][0]["center"] = json!([1.0, 5.0, 0.0]);
    let scene = parse(document.to_string().as_bytes()).unwrap();
    let pad = scene.scenario().platforms[2];
    assert_eq!(pad.restitution, 0.7);

    let mut simulation = scene.build().unwrap();
    let player = scene.player().unwrap();
    let mut max_upward_speed = 0.0_f32;
    for _ in 0..120 {
        simulation
            .set_control_input(ControlInput::default())
            .unwrap();
        simulation.advance_steps(1).unwrap();
        let state = simulation.box_state(player).unwrap();
        max_upward_speed = max_upward_speed.max(state.linear_velocity[1]);
        assert!(simulation.diagnostics().fault.is_none());
    }
    println!("bounce_pad_max_upward_speed_mps={max_upward_speed:.6}");
    assert!(
        max_upward_speed > 2.0,
        "bounce pad should launch the player upward: {max_upward_speed}"
    );
}

#[test]
fn material_presets_round_trip_validate_and_leave_physics_unchanged() {
    use flex_scene::SurfaceMaterialPreset;

    let base_doc = json!({
        "format": "flex-scene",
        "version": 1,
        "theme": "diorama",
        "bodies": [
            { "id": "crate", "center": [0.0, 2.0, 0.0], "mass": 4.0 }
        ],
        "platforms": [
            { "id": "ledge", "center": [0.0, 1.0, 0.0], "half_extents": [2.0, 0.25, 0.5] }
        ]
    });
    let mut themed_doc = base_doc.clone();
    themed_doc["bodies"][0]["material"] = json!("iron_crate");
    themed_doc["platforms"][0]["material"] = json!("moss_stone");
    assert!(schema_accepts(&base_doc));
    assert!(schema_accepts(&themed_doc));

    let base_scene = parse(base_doc.to_string().as_bytes()).unwrap();
    let themed_scene = parse(themed_doc.to_string().as_bytes()).unwrap();
    assert_eq!(base_scene.body_material_at(0), None);
    assert_eq!(base_scene.platform_material(0), None);
    assert_eq!(
        themed_scene.body_material_at(0),
        Some(SurfaceMaterialPreset::IronCrate)
    );
    assert_eq!(
        themed_scene.platform_material(0),
        Some(SurfaceMaterialPreset::MossStone)
    );
    assert_eq!(base_scene.to_physics(), themed_scene.to_physics());

    let mut sim_base = base_scene.build().unwrap();
    let mut sim_themed = themed_scene.build().unwrap();
    sim_base.advance_steps(60).unwrap();
    sim_themed.advance_steps(60).unwrap();
    let id = base_scene.box_id("crate").unwrap();
    assert_eq!(
        sim_base.box_state(id).unwrap(),
        sim_themed.box_state(id).unwrap()
    );

    let mut bad_body = themed_doc.clone();
    bad_body["bodies"][0]["material"] = json!("plasma");
    assert!(!schema_accepts(&bad_body));
    let err = parse(bad_body.to_string().as_bytes()).unwrap_err();
    assert_eq!(err[0].code, ErrorCode::InvalidJson);

    let mut bad_plat = themed_doc;
    bad_plat["platforms"][0]["material"] = json!("glass");
    assert!(!schema_accepts(&bad_plat));
    let err = parse(bad_plat.to_string().as_bytes()).unwrap_err();
    assert_eq!(err[0].code, ErrorCode::InvalidJson);
}
