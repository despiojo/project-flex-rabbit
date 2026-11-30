struct Camera {
    view_projection: mat4x4<f32>,
}

@group(0) @binding(0) var<uniform> camera: Camera;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) shade: f32,
    @location(2) model_0: vec4<f32>,
    @location(3) model_1: vec4<f32>,
    @location(4) model_2: vec4<f32>,
    @location(5) model_3: vec4<f32>,
    @location(6) color: vec4<f32>,
}

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec4<f32>,
}

@vertex
fn vs_main(input: VertexInput) -> VertexOutput {
    let model = mat4x4<f32>(input.model_0, input.model_1, input.model_2, input.model_3);
    var output: VertexOutput;
    output.position = camera.view_projection * model * vec4<f32>(input.position, 1.0);
    output.color = vec4<f32>(input.color.rgb * input.shade, input.color.a);
    return output;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    return input.color;
}

struct Light {
    direction: vec4<f32>,
    directional_radiance: vec4<f32>,
    ambient_radiance: vec4<f32>,
    camera: vec4<f32>,
}

struct Material {
    base_color: vec4<f32>,
    emissive_normal_scale: vec4<f32>,
    metallic_roughness_occlusion: vec4<f32>,
}

@group(1) @binding(0) var<uniform> light: Light;
@group(2) @binding(0) var<uniform> material: Material;
@group(2) @binding(1) var base_color_map: texture_2d<f32>;
@group(2) @binding(2) var base_color_sampler: sampler;
@group(2) @binding(3) var metallic_roughness_map: texture_2d<f32>;
@group(2) @binding(4) var metallic_roughness_sampler: sampler;
@group(2) @binding(5) var normal_map: texture_2d<f32>;
@group(2) @binding(6) var normal_sampler: sampler;
@group(2) @binding(7) var occlusion_map: texture_2d<f32>;
@group(2) @binding(8) var occlusion_sampler: sampler;
@group(2) @binding(9) var emissive_map: texture_2d<f32>;
@group(2) @binding(10) var emissive_sampler: sampler;

struct LitVertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) tangent: vec4<f32>,
    @location(4) model_0: vec4<f32>,
    @location(5) model_1: vec4<f32>,
    @location(6) model_2: vec4<f32>,
    @location(7) model_3: vec4<f32>,
    @location(8) normal_0: vec4<f32>,
    @location(9) normal_1: vec4<f32>,
    @location(10) normal_2: vec4<f32>,
}

struct LitVertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) world_position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) tangent: vec4<f32>,
    @location(3) uv: vec2<f32>,
}

fn safe_unit(v: vec3<f32>, fallback: vec3<f32>) -> vec3<f32> {
    let scale = max(max(abs(v.x), abs(v.y)), abs(v.z));
    if scale < 1e-30 {
        return fallback;
    }
    return normalize(v / scale);
}

@vertex
fn vs_lit(input: LitVertexInput) -> LitVertexOutput {
    let model = mat4x4<f32>(input.model_0, input.model_1, input.model_2, input.model_3);
    let normal_matrix = mat3x3<f32>(input.normal_0.xyz, input.normal_1.xyz, input.normal_2.xyz);
    let linear_model = mat3x3<f32>(input.model_0.xyz, input.model_1.xyz, input.model_2.xyz);
    let world = model * vec4<f32>(input.position, 1.0);
    var output: LitVertexOutput;
    output.position = camera.view_projection * world;
    output.world_position = world.xyz;
    output.normal = safe_unit(normal_matrix * input.normal, vec3<f32>(0.0, 0.0, 1.0));
    output.tangent = vec4<f32>(linear_model * input.tangent.xyz, input.tangent.w);
    output.uv = input.uv;
    return output;
}

@fragment
fn fs_lit(input: LitVertexOutput, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    var n = safe_unit(input.normal, vec3<f32>(0.0, 0.0, 1.0));
    if !front {
        n = -n;
    }
    var fallback_tangent = cross(vec3<f32>(0.0, 1.0, 0.0), n);
    if dot(fallback_tangent, fallback_tangent) < 1e-8 {
        fallback_tangent = cross(vec3<f32>(1.0, 0.0, 0.0), n);
    }
    let tangent = safe_unit(input.tangent.xyz - n * dot(n, input.tangent.xyz), safe_unit(fallback_tangent, vec3<f32>(1.0, 0.0, 0.0)));
    let bitangent = cross(n, tangent) * input.tangent.w;
    let mapped = textureSample(normal_map, normal_sampler, input.uv).xyz * 2.0 - vec3<f32>(1.0);
    let tangent_normal = safe_unit(vec3<f32>(mapped.xy * material.emissive_normal_scale.w, mapped.z), vec3<f32>(0.0, 0.0, 1.0));
    n = safe_unit(tangent * tangent_normal.x + bitangent * tangent_normal.y + n * tangent_normal.z, n);

    let base = textureSample(base_color_map, base_color_sampler, input.uv).rgb * material.base_color.rgb;
    let mr = textureSample(metallic_roughness_map, metallic_roughness_sampler, input.uv);
    let metallic = clamp(material.metallic_roughness_occlusion.x * mr.b, 0.0, 1.0);
    let roughness = clamp(material.metallic_roughness_occlusion.y * mr.g, 0.045, 1.0);
    let ao = mix(1.0, textureSample(occlusion_map, occlusion_sampler, input.uv).r, material.metallic_roughness_occlusion.z);
    let emissive = textureSample(emissive_map, emissive_sampler, input.uv).rgb * material.emissive_normal_scale.rgb;
    let l = safe_unit(-light.direction.xyz, vec3<f32>(0.0, 0.0, 1.0));
    let v = safe_unit(light.camera.xyz - input.world_position, vec3<f32>(0.0, 0.0, 1.0));
    let h = safe_unit(l + v, n);
    let ndl = max(dot(n, l), 0.0);
    let ndv = max(dot(n, v), 0.0001);
    let ndh = max(dot(n, h), 0.0);
    let vdh = max(dot(v, h), 0.0);
    let alpha = roughness * roughness;
    let alpha2 = alpha * alpha;
    let denominator = max(ndh * ndh * (alpha2 - 1.0) + 1.0, 0.0001);
    let distribution = alpha2 / (3.14159265 * denominator * denominator);
    let k = (roughness + 1.0) * (roughness + 1.0) / 8.0;
    let visibility = (ndv / (ndv * (1.0 - k) + k)) * (ndl / (ndl * (1.0 - k) + k));
    let f0 = mix(vec3<f32>(0.04), base, metallic);
    let fresnel = f0 + (vec3<f32>(1.0) - f0) * pow(1.0 - vdh, 5.0);
    let specular = distribution * visibility * fresnel / max(4.0 * ndv * ndl, 0.0001);
    let diffuse = (vec3<f32>(1.0) - fresnel) * (1.0 - metallic) * base / 3.14159265;
    let direct = (diffuse + specular) * light.directional_radiance.rgb * ndl;
    let ambient = light.ambient_radiance.rgb * base * (1.0 - metallic) * ao;
    return vec4<f32>(
        min(direct, vec3<f32>(1.0)) + min(ambient, vec3<f32>(1.0)) + min(emissive, vec3<f32>(1.0)),
        1.0
    );
}
