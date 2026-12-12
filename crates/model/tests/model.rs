use flex_model::{
    CenterOfMassKind, DiagnosticsConfig, MAX_MODEL_BYTES, MAX_VERTICES, Mesh, Model, ModelError,
    Winding, load_file, parse,
};
use image::ImageEncoder;
use serde_json::{Value, json};
use std::cell::Cell;
use std::path::PathBuf;

fn glb(document: &Value, bin: &[u8]) -> Vec<u8> {
    let mut json = serde_json::to_vec(document).unwrap();
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let mut bin = bin.to_vec();
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let bin_chunk = if bin.is_empty() { 0 } else { 8 + bin.len() };
    let total = 12 + 8 + json.len() + bin_chunk;
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json);
    if !bin.is_empty() {
        out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        out.extend_from_slice(b"BIN\0");
        out.extend_from_slice(&bin);
    }
    out
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn f32_bytes(positions: &[[f32; 3]]) -> Vec<u8> {
    positions
        .iter()
        .flatten()
        .flat_map(|v| v.to_le_bytes())
        .collect()
}

fn png_rgba(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    image::codecs::png::PngEncoder::new(&mut bytes)
        .write_image(rgba, width, height, image::ExtendedColorType::Rgba8)
        .unwrap();
    bytes
}

fn jpeg_rgb(width: u32, height: u32, rgb: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 95)
        .encode(rgb, width, height, image::ExtendedColorType::Rgb8)
        .unwrap();
    bytes
}

fn no_loader(_: &str) -> Result<Vec<u8>, String> {
    panic!("loader must not be called")
}

fn parse_glb(document: &Value, bin: &[u8]) -> Result<Model, ModelError> {
    parse(&glb(document, bin), &mut no_loader)
}

fn cube_positions() -> Vec<[f32; 3]> {
    (0..8)
        .map(|i| [i & 1, i & 2, i & 4].map(|bit| if bit != 0 { 0.5 } else { -0.5 }))
        .collect()
}

const CUBE_INDICES: [u16; 36] = [
    1, 3, 7, 1, 7, 5, 0, 6, 2, 0, 4, 6, 2, 6, 7, 2, 7, 3, 0, 1, 5, 0, 5, 4, 4, 5, 7, 4, 7, 6, 0, 2,
    3, 0, 3, 1,
];

/// Spec-valid single-buffer cube document (positions + u16 indices) with the given nodes.
fn cube_document(nodes: Value, scene_nodes: Value) -> (Value, Vec<u8>) {
    let mut bin = f32_bytes(&cube_positions());
    bin.extend(CUBE_INDICES.iter().flat_map(|i| i.to_le_bytes()));
    let document = json!({
        "asset": { "version": "2.0", "generator": "flex-model tests" },
        "scene": 0,
        "scenes": [{ "nodes": scene_nodes }],
        "nodes": nodes,
        "meshes": [{ "name": "Cube", "primitives": [{ "attributes": { "POSITION": 0 }, "indices": 1, "mode": 4 }] }],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": 8, "type": "VEC3",
              "min": [-0.5, -0.5, -0.5], "max": [0.5, 0.5, 0.5] },
            { "bufferView": 1, "componentType": 5123, "count": 36, "type": "SCALAR" }
        ],
        "bufferViews": [
            { "buffer": 0, "byteOffset": 0, "byteLength": 96, "target": 34962 },
            { "buffer": 0, "byteOffset": 96, "byteLength": 72, "target": 34963 }
        ],
        "buffers": [{ "byteLength": bin.len() }]
    });
    (document, bin)
}

fn cube_glb() -> Vec<u8> {
    let (document, bin) = cube_document(json!([{ "name": "Cube", "mesh": 0 }]), json!([0]));
    glb(&document, &bin)
}

/// One triangle (0,0,0), (1,0,0), (0,1,0) in an embedded data URI, with custom nodes/scene.
fn triangle_gltf(nodes: Value, scene_nodes: Value) -> Value {
    let bin = f32_bytes(&[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]);
    json!({
        "asset": { "version": "2.0" },
        "scenes": [{ "nodes": scene_nodes }],
        "nodes": nodes,
        "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0 } }] }],
        "accessors": [{ "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3" }],
        "bufferViews": [{ "buffer": 0, "byteLength": 36 }],
        "buffers": [{ "byteLength": 36, "uri": format!("data:application/octet-stream;base64,{}", base64(&bin)) }]
    })
}

fn triangle_with_render_data() -> (Value, Vec<u8>) {
    let mut bin = f32_bytes(&[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]);
    let normals_offset = bin.len();
    bin.extend(f32_bytes(&[[0.0, 0.0, 1.0]; 3]));
    let uv_offset = bin.len();
    bin.extend(
        [[0.0_f32, 0.0], [1.0, 0.0], [0.0, 1.0]]
            .iter()
            .flatten()
            .flat_map(|value| value.to_le_bytes()),
    );
    let tangent_offset = bin.len();
    bin.extend(
        [[1.0_f32, 0.0, 0.0, 1.0]; 3]
            .iter()
            .flatten()
            .flat_map(|value| value.to_le_bytes()),
    );
    let document = json!({
        "asset": { "version": "2.0" },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{ "name": "Triangle", "mesh": 0 }],
        "meshes": [{ "primitives": [{
            "attributes": { "POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2, "TANGENT": 3 },
            "material": 0
        }]}],
        "materials": [{
            "pbrMetallicRoughness": {
                "baseColorFactor": [0.2, 0.3, 0.4, 1.0],
                "metallicFactor": 0.25,
                "roughnessFactor": 0.6,
                "baseColorTexture": { "index": 0, "texCoord": 0 },
                "metallicRoughnessTexture": { "index": 0 }
            },
            "normalTexture": { "index": 0, "scale": 0.8 },
            "occlusionTexture": { "index": 0, "strength": 0.7 },
            "emissiveFactor": [0.1, 0.2, 0.3],
            "emissiveTexture": { "index": 0 }
        }],
        "textures": [{ "source": 0 }],
        "images": [{ "uri": format!(
            "data:image/png;base64,{}",
            base64(&png_rgba(1, 1, &[255, 255, 255, 255]))
        ) }],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3" },
            { "bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC3" },
            { "bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC2" },
            { "bufferView": 3, "componentType": 5126, "count": 3, "type": "VEC4" }
        ],
        "bufferViews": [
            { "buffer": 0, "byteOffset": 0, "byteLength": 36 },
            { "buffer": 0, "byteOffset": normals_offset, "byteLength": 36 },
            { "buffer": 0, "byteOffset": uv_offset, "byteLength": 24 },
            { "buffer": 0, "byteOffset": tangent_offset, "byteLength": 48 }
        ],
        "buffers": [{ "byteLength": bin.len() }]
    });
    (document, bin)
}

fn parse_json(document: &Value) -> Result<Model, ModelError> {
    parse(&serde_json::to_vec(document).unwrap(), &mut no_loader)
}

fn assert_close(actual: [f32; 3], expected: [f32; 3]) {
    for axis in 0..3 {
        assert!(
            (actual[axis] - expected[axis]).abs() < 1e-5,
            "{actual:?} != {expected:?}"
        );
    }
}

fn normal(mesh: &Mesh, triangle: [u32; 3]) -> [f32; 3] {
    let [a, b, c] = triangle.map(|i| mesh.positions[i as usize]);
    let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ]
}

fn assert_outward(mesh: &Mesh) {
    let (min, max) = mesh.bounds().unwrap();
    let center: [f32; 3] = std::array::from_fn(|i| (min[i] + max[i]) / 2.0);
    for &triangle in &mesh.triangles {
        let n = normal(mesh, triangle);
        let a = mesh.positions[triangle[0] as usize];
        let outward: f32 = (0..3).map(|i| n[i] * (a[i] - center[i])).sum();
        assert!(outward > 0.0, "triangle {triangle:?} faces inwards");
    }
}

#[test]
fn glb_cube_bakes_node_translation() {
    let (document, bin) = cube_document(
        json!([{ "name": "Box", "mesh": 0, "translation": [1.0, 2.0, 3.0] }]),
        json!([0]),
    );
    let model = parse_glb(&document, &bin).unwrap();
    assert_eq!(model.meshes.len(), 1);
    let mesh = model.mesh("Box").unwrap();
    assert_eq!(mesh.positions.len(), 8);
    assert_eq!(mesh.triangles.len(), 12);
    assert_eq!(mesh.bounds(), Some(([0.5, 1.5, 2.5], [1.5, 2.5, 3.5])));
    assert_outward(mesh);
}

#[test]
fn gltf_render_attributes_and_material_assignments_survive_import() {
    let (document, bin) = triangle_with_render_data();
    let model = parse_glb(&document, &bin).unwrap();
    let mesh = model.mesh("Triangle").unwrap();

    assert_eq!(
        mesh.positions,
        vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]
    );
    assert_eq!(mesh.triangles, vec![[0, 1, 2]]);
    assert_eq!(mesh.render_primitives.len(), 1);
    let primitive = &mesh.render_primitives[0];
    assert_eq!(primitive.indices, vec![0, 1, 2]);
    assert_eq!(primitive.normals, vec![[0.0, 0.0, 1.0]; 3]);
    assert_eq!(
        primitive.tex_coords_0,
        Some(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]])
    );
    assert_eq!(primitive.tangents, Some(vec![[1.0, 0.0, 0.0, 1.0]; 3]));
    assert_eq!(
        primitive.material,
        Some(flex_model::Material {
            base_color_factor: [0.2, 0.3, 0.4, 1.0],
            metallic_factor: 0.25,
            roughness_factor: 0.6,
            emissive_factor: [0.1, 0.2, 0.3],
            base_color_texture: Some(flex_model::TextureReference {
                index: 0,
                tex_coord: 0
            }),
            metallic_roughness_texture: Some(flex_model::TextureReference {
                index: 0,
                tex_coord: 0
            }),
            normal_texture: Some(flex_model::NormalTextureReference {
                index: 0,
                tex_coord: 0,
                scale: 0.8
            }),
            occlusion_texture: Some(flex_model::OcclusionTextureReference {
                index: 0,
                tex_coord: 0,
                strength: 0.7
            }),
            emissive_texture: Some(flex_model::TextureReference {
                index: 0,
                tex_coord: 0
            }),
        })
    );
}

#[test]
fn missing_normals_and_tangents_are_generated_for_render_primitives() {
    let (mut document, bin) = triangle_with_render_data();
    document["meshes"][0]["primitives"][0]["attributes"]
        .as_object_mut()
        .unwrap()
        .remove("NORMAL");
    document["meshes"][0]["primitives"][0]["attributes"]
        .as_object_mut()
        .unwrap()
        .remove("TANGENT");
    let model = parse_glb(&document, &bin).unwrap();
    let primitive = &model.meshes[0].render_primitives[0];

    assert_eq!(primitive.normals, vec![[0.0, 0.0, 1.0]; 3]);
    assert_eq!(primitive.tangents, Some(vec![[1.0, 0.0, 0.0, 1.0]; 3]));
    assert_eq!(
        primitive.tex_coords_0,
        Some(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]])
    );
}

#[test]
fn node_transform_uses_inverse_transpose_for_normals_and_reorthogonalizes_tangents() {
    let (mut document, mut bin) = triangle_with_render_data();
    document["nodes"][0]["scale"] = json!([2.0, 1.0, 1.0]);
    let diagonal = std::f32::consts::FRAC_1_SQRT_2;
    for vertex in 0..3 {
        for (component, value) in [diagonal, diagonal, 0.0].into_iter().enumerate() {
            let offset = 36 + vertex * 12 + component * 4;
            bin[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        }
    }
    let model = parse_glb(&document, &bin).unwrap();
    let primitive = &model.meshes[0].render_primitives[0];
    assert_close(
        primitive.normals[0],
        [1.0 / 5.0_f32.sqrt(), 2.0 / 5.0_f32.sqrt(), 0.0],
    );
    let tangent = primitive.tangents.as_ref().unwrap()[0];
    assert!((tangent[0] - 2.0 / 5.0_f32.sqrt()).abs() < 1e-5);
    assert!((tangent[1] + 1.0 / 5.0_f32.sqrt()).abs() < 1e-5);
    assert_eq!(tangent[3], 1.0);
}

#[test]
fn primitive_material_boundaries_and_gltf_defaults_are_preserved() {
    let (mut document, bin) = triangle_with_render_data();
    document["materials"]
        .as_array_mut()
        .unwrap()
        .push(json!({}));
    let mut second = document["meshes"][0]["primitives"][0].clone();
    second["material"] = json!(1);
    document["meshes"][0]["primitives"]
        .as_array_mut()
        .unwrap()
        .push(second);

    let model = parse_glb(&document, &bin).unwrap();
    let mesh = &model.meshes[0];
    assert_eq!(mesh.triangles.len(), 2);
    assert_eq!(mesh.render_primitives.len(), 2);
    let material = mesh.render_primitives[1].material.as_ref().unwrap();
    assert_eq!(material.base_color_factor, [1.0; 4]);
    assert_eq!(material.metallic_factor, 1.0);
    assert_eq!(material.roughness_factor, 1.0);
    assert_eq!(material.emissive_factor, [0.0; 3]);
    assert_eq!(mesh.render_primitives[0].indices, [0, 1, 2]);
    assert_eq!(mesh.render_primitives[1].indices, [3, 4, 5]);
}

#[test]
fn merging_node_instances_offsets_each_render_primitive() {
    let (mut document, bin) = triangle_with_render_data();
    document["nodes"] = json!([{ "name": "First", "mesh": 0 }, { "name": "Second", "mesh": 0 }]);
    document["scenes"][0]["nodes"] = json!([0, 1]);
    let model = parse_glb(&document, &bin).unwrap();
    let merged = model.merged("combined").unwrap();

    assert_eq!(merged.triangles, [[0, 1, 2], [3, 4, 5]]);
    assert_eq!(merged.render_primitives.len(), 2);
    assert_eq!(merged.render_primitives[0].indices, [0, 1, 2]);
    assert_eq!(merged.render_primitives[1].indices, [3, 4, 5]);
    assert_eq!(
        merged.render_primitives[0].material,
        merged.render_primitives[1].material
    );
}

#[test]
fn invalid_material_texture_references_are_rejected() {
    let (mut document, bin) = triangle_with_render_data();
    document["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"]["index"] = json!(3);
    let error = parse_glb(&document, &bin).unwrap_err();
    assert!(
        matches!(error, ModelError::InvalidData(message) if message.contains("texture 3 out of range"))
    );
}

#[test]
fn textures_load_from_external_data_and_glb_views_without_changing_geometry() {
    let (mut document, mut bin) = triangle_with_render_data();
    let arm = [17, 128, 224, 255];
    let external_png = png_rgba(1, 1, &arm);
    let embedded_jpeg = jpeg_rgb(1, 1, &[80, 120, 160]);
    let embedded_png = png_rgba(1, 1, &[128, 128, 255, 255]);
    let image_offset = bin.len();
    bin.extend_from_slice(&embedded_png);
    document["buffers"][0]["byteLength"] = json!(bin.len());
    document["bufferViews"].as_array_mut().unwrap().push(json!({
        "buffer": 0, "byteOffset": image_offset, "byteLength": embedded_png.len()
    }));
    document["images"] = json!([
        { "uri": "textures%2Farm.png" },
        { "uri": format!("data:image/jpeg;base64,{}", base64(&embedded_jpeg)) },
        { "bufferView": 4, "mimeType": "image/png" }
    ]);
    document["textures"] = json!([
        { "source": 0, "sampler": 0 },
        { "source": 1 },
        { "source": 2 }
    ]);
    document["samplers"] = json!([{
        "wrapS": 33071, "wrapT": 33648, "magFilter": 9728, "minFilter": 9986
    }]);
    let material = &mut document["materials"][0];
    material["pbrMetallicRoughness"]["baseColorTexture"]["index"] = json!(1);
    material["normalTexture"]["index"] = json!(2);
    let mut second = document["meshes"][0]["primitives"][0].clone();
    second["material"] = json!(1);
    document["materials"]
        .as_array_mut()
        .unwrap()
        .push(json!({}));
    document["meshes"][0]["primitives"]
        .as_array_mut()
        .unwrap()
        .push(second);

    let mut loads = 0;
    let model = parse(&glb(&document, &bin), &mut |uri| {
        assert_eq!(uri, "textures/arm.png");
        loads += 1;
        Ok(external_png.clone())
    })
    .unwrap();
    assert_eq!(loads, 1);
    let mesh = &model.meshes[0];
    assert_eq!(mesh.triangles, [[0, 1, 2], [3, 4, 5]]);
    assert_eq!(mesh.render_primitives.len(), 2);
    let primitive = &mesh.render_primitives[0];
    let material = primitive.material.as_ref().unwrap();
    assert_eq!(material.metallic_roughness_texture.unwrap().index, 0);
    assert_eq!(material.occlusion_texture.unwrap().index, 0);
    assert_eq!(primitive.textures[0].image.rgba8, arm);
    assert_eq!(primitive.textures[2].image.rgba8, [128, 128, 255, 255]);
    assert_eq!(
        (
            primitive.textures[1].image.width,
            primitive.textures[1].image.height
        ),
        (1, 1)
    );
    for (actual, expected) in primitive.textures[1].image.rgba8[..3]
        .iter()
        .zip([80, 120, 160])
    {
        assert!(actual.abs_diff(expected) <= 3);
    }
    assert_eq!(
        primitive.textures[0].sampler,
        flex_model::Sampler {
            wrap_s: flex_model::WrapMode::ClampToEdge,
            wrap_t: flex_model::WrapMode::MirroredRepeat,
            mag_filter: flex_model::FilterMode::Nearest,
            min_filter: flex_model::FilterMode::Nearest,
            mipmap_filter: flex_model::FilterMode::Linear,
            use_mipmaps: true,
        }
    );
    assert!(std::sync::Arc::ptr_eq(
        &primitive.textures,
        &mesh.render_primitives[1].textures
    ));
    let default_material = mesh.render_primitives[1].material.as_ref().unwrap();
    assert_eq!(default_material.base_color_factor, [1.0; 4]);
    assert_eq!(
        (
            default_material.metallic_factor,
            default_material.roughness_factor
        ),
        (1.0, 1.0)
    );
}

#[test]
fn polyhaven_arm_variants_preserve_geometry_and_declare_occlusion() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("schemas")
        .join("examples")
        .join("models")
        .join("polyhaven");
    for asset in ["player", "obstacle", "platform"] {
        let directory = root.join(asset);
        let original = load_file(&directory.join("model.gltf")).unwrap();
        let variant = load_file(&directory.join("model-lit.gltf")).unwrap();
        assert_eq!(original.meshes.len(), variant.meshes.len(), "{asset}");
        for (original, variant) in original.meshes.iter().zip(&variant.meshes) {
            assert_eq!(original.positions, variant.positions, "{asset}");
            assert_eq!(original.triangles, variant.triangles, "{asset}");
            assert_eq!(
                original.render_primitives.len(),
                variant.render_primitives.len(),
                "{asset}"
            );
            for (original, variant) in original
                .render_primitives
                .iter()
                .zip(&variant.render_primitives)
            {
                assert_eq!(original.indices, variant.indices, "{asset}");
                assert_eq!(original.normals, variant.normals, "{asset}");
                assert_eq!(original.tex_coords_0, variant.tex_coords_0, "{asset}");
                let original_material = original.material.as_ref().unwrap();
                let variant_material = variant.material.as_ref().unwrap();
                assert!(original_material.occlusion_texture.is_none(), "{asset}");
                let metallic_roughness = variant_material.metallic_roughness_texture.unwrap();
                let occlusion = variant_material.occlusion_texture.unwrap();
                assert_eq!(occlusion.index, metallic_roughness.index, "{asset}");
                assert_eq!(occlusion.tex_coord, metallic_roughness.tex_coord, "{asset}");
                assert_eq!(occlusion.strength, 1.0, "{asset}");
            }
        }
    }
}

#[test]
fn invalid_images_and_texture_coordinates_are_rejected() {
    let (mut document, bin) = triangle_with_render_data();
    document["images"][0]["uri"] = json!("missing.png");
    let error = parse(&glb(&document, &bin), &mut |_| Err("file missing".into())).unwrap_err();
    assert!(matches!(error, ModelError::Image(message) if message.contains("file missing")));

    let mut corrupt = document.clone();
    corrupt["images"][0]["uri"] = json!("data:image/png;base64,iVBORw0KGgo=");
    assert!(matches!(
        parse_glb(&corrupt, &bin),
        Err(ModelError::Image(_))
    ));

    let mut traversal = document.clone();
    traversal["images"][0]["uri"] = json!("%2e%2e/secret.png");
    assert!(
        matches!(parse_glb(&traversal, &bin), Err(ModelError::Buffer(message)) if message.contains("rejected uri"))
    );

    let mut unsupported = document.clone();
    unsupported["images"][0]["uri"] = json!("data:image/webp;base64,AAAA");
    assert!(
        matches!(parse_glb(&unsupported, &bin), Err(ModelError::Unsupported(message)) if message.contains("image/webp"))
    );

    let mut conflicting_mime = triangle_with_render_data().0;
    conflicting_mime["images"][0]["mimeType"] = json!("image/jpeg");
    assert!(
        matches!(parse_glb(&conflicting_mime, &bin), Err(ModelError::Image(message)) if message.contains("conflicting MIME"))
    );

    let mut missing_mime = triangle_with_render_data().0;
    missing_mime["images"][0] = json!({ "bufferView": 0 });
    assert!(
        matches!(parse_glb(&missing_mime, &bin), Err(ModelError::Image(message)) if message.contains("requires mimeType"))
    );

    let mut bad_uv = triangle_with_render_data().0;
    bad_uv["materials"][0]["normalTexture"]["texCoord"] = json!(1);
    assert!(
        matches!(parse_glb(&bad_uv, &bin), Err(ModelError::Unsupported(message)) if message.contains("TEXCOORD_0"))
    );

    let mut no_uv = triangle_with_render_data().0;
    no_uv["meshes"][0]["primitives"][0]["attributes"]
        .as_object_mut()
        .unwrap()
        .remove("TEXCOORD_0");
    assert!(
        matches!(parse_glb(&no_uv, &bin), Err(ModelError::InvalidData(message)) if message.contains("requires TEXCOORD_0"))
    );
}

#[test]
fn sampler_modes_and_image_size_limits_are_checked() {
    let (mut document, bin) = triangle_with_render_data();
    for (value, min, mip, enabled) in [
        (
            9728,
            flex_model::FilterMode::Nearest,
            flex_model::FilterMode::Nearest,
            false,
        ),
        (
            9729,
            flex_model::FilterMode::Linear,
            flex_model::FilterMode::Nearest,
            false,
        ),
        (
            9984,
            flex_model::FilterMode::Nearest,
            flex_model::FilterMode::Nearest,
            true,
        ),
        (
            9985,
            flex_model::FilterMode::Linear,
            flex_model::FilterMode::Nearest,
            true,
        ),
        (
            9986,
            flex_model::FilterMode::Nearest,
            flex_model::FilterMode::Linear,
            true,
        ),
        (
            9987,
            flex_model::FilterMode::Linear,
            flex_model::FilterMode::Linear,
            true,
        ),
    ] {
        document["samplers"] = json!([{ "minFilter": value }]);
        document["textures"][0]["sampler"] = json!(0);
        let model = parse_glb(&document, &bin).unwrap();
        let sampler = model.meshes[0].render_primitives[0].textures[0].sampler;
        assert_eq!(
            (
                sampler.min_filter,
                sampler.mipmap_filter,
                sampler.use_mipmaps
            ),
            (min, mip, enabled)
        );
    }
    document["samplers"][0]["wrapS"] = json!(123);
    assert!(
        matches!(parse_glb(&document, &bin), Err(ModelError::Unsupported(message)) if message.contains("wrap mode"))
    );

    let (mut oversized, bin) = triangle_with_render_data();
    let pixels = vec![255; (flex_model::MAX_IMAGE_DIMENSION as usize + 1) * 4];
    let png = png_rgba(flex_model::MAX_IMAGE_DIMENSION + 1, 1, &pixels);
    oversized["images"][0]["uri"] = json!(format!("data:image/png;base64,{}", base64(&png)));
    assert!(matches!(
        parse_glb(&oversized, &bin),
        Err(ModelError::Image(_) | ModelError::LimitExceeded(_))
    ));

    let (mut too_many, bin) = triangle_with_render_data();
    too_many["images"] = json!(vec![
        json!({ "uri": "unused.png" });
        flex_model::MAX_IMAGES + 1
    ]);
    assert!(matches!(
        parse_glb(&too_many, &bin),
        Err(ModelError::LimitExceeded(_))
    ));
    let (mut too_many, bin) = triangle_with_render_data();
    too_many["textures"] = json!(vec![json!({ "source": 0 }); flex_model::MAX_TEXTURES + 1]);
    assert!(matches!(
        parse_glb(&too_many, &bin),
        Err(ModelError::LimitExceeded(_))
    ));
}

#[test]
fn normalized_glb_attributes_are_decoded_and_non_opaque_materials_are_rejected() {
    let mut bin = f32_bytes(&[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]);
    bin.extend([127_i8, 0, 0, 127, 0, 0, 127, 0, 0].map(|value| value as u8));
    bin.extend([0_u8, 0, 255, 0, 0, 255]);
    let document = json!({
        "asset": { "version": "2.0" },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{ "mesh": 0 }],
        "meshes": [{ "primitives": [{
            "attributes": { "POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2 },
            "material": 0
        }]}],
        "materials": [{ "alphaMode": "OPAQUE" }],
        "textures": [],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3" },
            { "bufferView": 1, "componentType": 5120, "normalized": true, "count": 3, "type": "VEC3" },
            { "bufferView": 2, "componentType": 5121, "normalized": true, "count": 3, "type": "VEC2" }
        ],
        "bufferViews": [
            { "buffer": 0, "byteOffset": 0, "byteLength": 36 },
            { "buffer": 0, "byteOffset": 36, "byteLength": 9 },
            { "buffer": 0, "byteOffset": 45, "byteLength": 6 }
        ],
        "buffers": [{ "byteLength": bin.len() }]
    });
    let model = parse_glb(&document, &bin).unwrap();
    let primitive = &model.meshes[0].render_primitives[0];
    assert_eq!(primitive.normals, vec![[1.0, 0.0, 0.0]; 3]);
    assert_eq!(
        primitive.tex_coords_0,
        Some(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]])
    );

    let (mut unsupported, bin) = triangle_with_render_data();
    unsupported["materials"][0]["alphaMode"] = json!("BLEND");
    assert!(matches!(
        parse_glb(&unsupported, &bin),
        Err(ModelError::Unsupported(message)) if message.contains("alphaMode BLEND")
    ));
}

#[test]
fn embedded_gltf_composes_parent_and_child_transforms() {
    let half = std::f64::consts::FRAC_1_SQRT_2;
    let document = triangle_gltf(
        json!([
            { "name": "Parent", "children": [1], "scale": [2.0, 2.0, 2.0], "rotation": [0.0, half, 0.0, half] },
            { "name": "Child", "mesh": 0, "translation": [1.0, 0.0, 0.0] }
        ]),
        json!([0]),
    );
    let model = parse_json(&document).unwrap();
    let mesh = &model.meshes[0];
    assert_eq!(mesh.name, "Child");
    assert_close(mesh.positions[0], [0.0, 0.0, -2.0]);
    assert_close(mesh.positions[1], [0.0, 0.0, -4.0]);
    assert_close(mesh.positions[2], [0.0, 2.0, -2.0]);
    assert_eq!(mesh.triangles, vec![[0, 1, 2]]);
}

#[test]
fn mesh_name_falls_back_to_gltf_mesh_name_then_index() {
    let mut document = triangle_gltf(
        json!([{ "mesh": 0 }, { "mesh": 0, "name": "" }]),
        json!([0, 1]),
    );
    document["meshes"][0]["name"] = json!("Tri");
    let model = parse_json(&document).unwrap();
    assert_eq!(model.meshes[0].name, "Tri");
    document["meshes"][0]["name"] = Value::Null;
    let model = parse_json(&document).unwrap();
    assert_eq!(model.meshes[1].name, "mesh1");
}

#[test]
fn external_buffer_is_resolved_through_loader() {
    let (mut document, bin) = cube_document(json!([{ "name": "Cube", "mesh": 0 }]), json!([0]));
    document["buffers"][0]["uri"] = json!("sub%20dir/model.bin");
    let mut requested = Vec::new();
    let model = parse(&serde_json::to_vec(&document).unwrap(), &mut |uri| {
        requested.push(uri.to_owned());
        Ok(bin.clone())
    })
    .unwrap();
    assert_eq!(requested, ["sub dir/model.bin"]);
    assert_eq!(model.meshes[0].triangles.len(), 12);

    let err = parse(&serde_json::to_vec(&document).unwrap(), &mut |_| {
        Err("disk on fire".to_owned())
    })
    .unwrap_err();
    assert_eq!(err, ModelError::Buffer("disk on fire".to_owned()));
}

#[test]
fn unsafe_buffer_uris_are_rejected_before_loading() {
    let (mut document, _) = cube_document(json!([{ "mesh": 0 }]), json!([0]));
    for uri in [
        "../evil.bin",
        "a/%2E%2E/evil.bin",
        "a\\..\\evil.bin",
        "C:/x.bin",
        "/etc/x.bin",
        "\\\\server\\x.bin",
        "http://x",
        "file:///x.bin",
        "%zz.bin",
    ] {
        document["buffers"][0]["uri"] = json!(uri);
        let calls = Cell::new(0);
        let err = parse(&serde_json::to_vec(&document).unwrap(), &mut |_| {
            calls.set(calls.get() + 1);
            Ok(Vec::new())
        })
        .unwrap_err();
        assert!(matches!(err, ModelError::Buffer(_)), "{uri}: {err:?}");
        assert_eq!(calls.get(), 0, "{uri}");
    }
}

#[test]
fn bad_data_uris_are_buffer_errors() {
    let mut document = triangle_gltf(json!([{ "mesh": 0 }]), json!([0]));
    for uri in [
        "data:application/octet-stream;base64,@@@@",
        "data:text/plain;base64,AAAA",
        "data:application/octet-stream,AAAA",
    ] {
        document["buffers"][0]["uri"] = json!(uri);
        assert!(
            matches!(parse_json(&document), Err(ModelError::Buffer(_))),
            "{uri}"
        );
    }
}

#[test]
fn container_errors() {
    let cube = cube_glb();

    let mut version_one = cube.clone();
    version_one[4] = 1;
    assert!(matches!(
        parse(&version_one, &mut no_loader),
        Err(ModelError::InvalidGlb(_))
    ));

    let mut bad_length = cube.clone();
    bad_length[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(matches!(
        parse(&bad_length, &mut no_loader),
        Err(ModelError::InvalidGlb(_))
    ));

    let mut bad_chunk = cube.clone();
    bad_chunk[12..16].copy_from_slice(&10_000u32.to_le_bytes());
    assert!(matches!(
        parse(&bad_chunk, &mut no_loader),
        Err(ModelError::InvalidGlb(_))
    ));

    assert!(matches!(
        parse(&cube[..cube.len() - 4], &mut no_loader),
        Err(ModelError::InvalidGlb(_))
    ));

    let mut bad_magic = cube.clone();
    bad_magic[3] = b'X';
    assert!(matches!(
        parse(&bad_magic, &mut no_loader),
        Err(ModelError::InvalidJson(_))
    ));

    let too_large = vec![b' '; MAX_MODEL_BYTES + 1];
    assert_eq!(parse(&too_large, &mut no_loader), Err(ModelError::TooLarge));
}

#[test]
fn oversized_external_buffer_is_too_large() {
    let (mut document, _) = cube_document(json!([{ "mesh": 0 }]), json!([0]));
    document["buffers"][0]["uri"] = json!("big.bin");
    let err = parse(&serde_json::to_vec(&document).unwrap(), &mut |_| {
        Ok(vec![0; MAX_MODEL_BYTES + 1])
    })
    .unwrap_err();
    assert_eq!(err, ModelError::TooLarge);
}

#[test]
fn document_errors() {
    let base = triangle_gltf(json!([{ "mesh": 0 }]), json!([0]));

    let mut doc = base.clone();
    doc["asset"]["version"] = json!("1.0");
    assert_eq!(
        parse_json(&doc),
        Err(ModelError::UnsupportedVersion("1.0".to_owned()))
    );

    let mut doc = base.clone();
    doc["extensionsRequired"] = json!(["KHR_draco_mesh_compression"]);
    assert!(matches!(parse_json(&doc), Err(ModelError::Unsupported(_))));

    let mut doc = base.clone();
    doc["extensionsRequired"] = json!(["KHR_materials_emissive_strength"]);
    assert!(matches!(parse_json(&doc), Err(ModelError::Unsupported(_))));

    let mut doc = base.clone();
    doc["meshes"][0]["primitives"][0]["mode"] = json!(1);
    assert!(matches!(parse_json(&doc), Err(ModelError::Unsupported(_))));

    let mut doc = base.clone();
    doc["accessors"][0]["componentType"] = json!(5123);
    assert!(matches!(parse_json(&doc), Err(ModelError::Unsupported(_))));

    let mut doc = base.clone();
    doc["accessors"][0]["count"] = json!(4);
    assert!(matches!(parse_json(&doc), Err(ModelError::InvalidData(_))));

    let mut doc = base.clone();
    doc["meshes"][0]["primitives"][0]["attributes"] = json!({ "NORMAL": 0 });
    assert!(matches!(parse_json(&doc), Err(ModelError::InvalidData(_))));

    let mut doc = base.clone();
    doc["nodes"] = json!([{ "mesh": 0, "children": [1] }, { "children": [0] }]);
    assert!(matches!(parse_json(&doc), Err(ModelError::InvalidData(_))));

    let mut doc = base.clone();
    doc["nodes"] = json!([{ "name": "Empty" }]);
    assert_eq!(parse_json(&doc), Err(ModelError::NoMeshes));

    assert!(matches!(
        parse(b"{ not json", &mut no_loader),
        Err(ModelError::InvalidJson(_))
    ));
}

#[test]
fn index_out_of_range_is_invalid_data() {
    let (document, mut bin) = cube_document(json!([{ "mesh": 0 }]), json!([0]));
    bin[96..98].copy_from_slice(&8u16.to_le_bytes());
    let err = parse_glb(&document, &bin).unwrap_err();
    assert!(
        matches!(err, ModelError::InvalidData(ref msg) if msg.contains("index 8")),
        "{err:?}"
    );
}

#[test]
fn accessor_without_buffer_view_is_zero_filled() {
    let mut document = triangle_gltf(json!([{ "mesh": 0 }]), json!([0]));
    document["accessors"][0] = json!({ "componentType": 5126, "count": 3, "type": "VEC3" });
    let model = parse_json(&document).unwrap();
    assert_eq!(model.meshes[0].positions, vec![[0.0; 3]; 3]);
    assert_eq!(model.meshes[0].triangles, vec![[0, 1, 2]]);
}

#[test]
fn vertex_limit_is_enforced() {
    let mut document = triangle_gltf(json!([{ "mesh": 0 }]), json!([0]));
    document["accessors"][0] =
        json!({ "componentType": 5126, "count": MAX_VERTICES + 1, "type": "VEC3" });
    assert!(matches!(
        parse_json(&document),
        Err(ModelError::LimitExceeded(_))
    ));
}

#[test]
fn negative_scale_flips_winding() {
    let document = triangle_gltf(
        json!([{ "mesh": 0, "scale": [-1.0, 1.0, 1.0] }]),
        json!([0]),
    );
    let model = parse_json(&document).unwrap();
    let mesh = &model.meshes[0];
    assert_eq!(mesh.triangles, vec![[0, 2, 1]]);
    assert!(normal(mesh, mesh.triangles[0])[2] > 0.0);
}

#[test]
fn triangle_strips_are_converted() {
    let bin = f32_bytes(&[
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [1.0, 1.0, 0.0],
    ]);
    let mut document = triangle_gltf(json!([{ "mesh": 0 }]), json!([0]));
    document["meshes"][0]["primitives"][0]["mode"] = json!(5);
    document["accessors"][0]["count"] = json!(4);
    document["bufferViews"][0]["byteLength"] = json!(48);
    document["buffers"][0] = json!({
        "byteLength": 48,
        "uri": format!("data:application/gltf-buffer;base64,{}", base64(&bin))
    });
    let model = parse_json(&document).unwrap();
    let mesh = &model.meshes[0];
    assert_eq!(mesh.triangles, vec![[0, 1, 2], [1, 3, 2]]);
    assert!(mesh.triangles.iter().all(|&t| normal(mesh, t)[2] > 0.0));
}

#[test]
fn merged_offsets_indices() {
    let (document, bin) = cube_document(
        json!([
            { "name": "A", "mesh": 0 },
            { "name": "B", "mesh": 0, "translation": [3.0, 0.0, 0.0] }
        ]),
        json!([0, 1]),
    );
    let model = parse_glb(&document, &bin).unwrap();
    assert_eq!(model.meshes.len(), 2);
    let merged = model.merged("All").unwrap();
    assert_eq!(merged.name, "All");
    assert_eq!(merged.positions.len(), 16);
    assert_eq!(merged.triangles.len(), 24);
    assert_eq!(
        merged.triangles[12],
        CUBE_INDICES[..3]
            .iter()
            .map(|&i| u32::from(i) + 8)
            .collect::<Vec<_>>()[..]
    );
    assert_eq!(merged.bounds(), Some(([-0.5; 3], [3.5, 0.5, 0.5])));
}

#[test]
fn merged_enforces_limits() {
    let mut document = triangle_gltf(json!([{ "mesh": 0 }, { "mesh": 0 }]), json!([0, 1]));
    document["accessors"][0] = json!({ "componentType": 5126, "count": 39_999, "type": "VEC3" });
    let model = parse_json(&document).unwrap();
    assert!(matches!(
        model.merged("All"),
        Err(ModelError::LimitExceeded(_))
    ));
}

fn fixture_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/cube.glb")
}

#[test]
fn cube_fixture_loads_from_file() {
    let model = load_file(&fixture_path()).unwrap();
    let cube = model.mesh("Cube").unwrap();
    assert_eq!(cube.positions.len(), 8);
    assert_eq!(cube.triangles.len(), 12);
    assert_eq!(cube.bounds(), Some(([-0.5; 3], [0.5; 3])));
    assert_outward(cube);
}

#[test]
fn cube_fixture_passes_diagnostics() {
    let model = load_file(&fixture_path()).unwrap();
    let report = model.diagnose(&DiagnosticsConfig::default());
    assert!(report.warnings.is_empty());
    let cube = &report.meshes[0];
    assert!(cube.is_clean(), "{:?}", cube.warnings);
    assert_eq!(cube.winding, Winding::Outward);
    assert!((cube.signed_volume - 1.0).abs() < 1e-6);
    assert_eq!(cube.normals_checked, 8);
    let (center, kind) = cube.center_of_mass.unwrap();
    assert_eq!(kind, CenterOfMassKind::Solid);
    assert!(center.iter().all(|v| v.abs() < 1e-6), "{center:?}");
}

/// Regenerates `tests/fixtures/cube.glb`; refuses to overwrite an existing file.
#[test]
#[ignore]
fn write_cube_fixture() {
    use std::io::Write;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(fixture_path())
        .unwrap()
        .write_all(&cube_glb())
        .unwrap();
}
