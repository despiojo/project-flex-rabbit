struct ShadowUniform {
    light_view_proj: mat4x4<f32>,
};

@group(0) @binding(0) var<uniform> shadow_u: ShadowUniform;

struct FrameUniforms {
    view_proj: mat4x4<f32>,
    light_view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,          // xyz = eye, w = time_seconds
    sun_dir: vec4<f32>,             // xyz = normalized direction FROM light TO scene, w = shadow_texel_size
    sun_color: vec4<f32>,           // rgb = radiance, w = sky_exposure
    sky_top: vec4<f32>,
    sky_mid: vec4<f32>,
    sky_bot: vec4<f32>,
    hemi_sky: vec4<f32>,
    hemi_ground: vec4<f32>,
    point_pos_rad: array<vec4<f32>, 4>,
    point_col_int: array<vec4<f32>, 4>,
    occluders: array<vec4<f32>, 4>,
};

@group(0) @binding(0) var<uniform> frame: FrameUniforms;
@group(0) @binding(1) var shadow_tex: texture_depth_2d;
@group(0) @binding(2) var shadow_cmp: sampler_comparison;

struct PostUniform {
    texel_and_dir: vec4<f32>,       // xy = inv_size, zw = blur direction
    params: vec4<f32>,              // x = bloom_threshold, y = bloom_intensity, z = exposure, w = radius_scale
};

@group(0) @binding(0) var post_tex_a: texture_2d<f32>;
@group(0) @binding(1) var post_tex_b: texture_2d<f32>;
@group(0) @binding(2) var post_sampler: sampler;
@group(0) @binding(3) var<uniform> post: PostUniform;

struct MeshVertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
};

struct BlobVertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
};

struct InstanceInput {
    @location(3) model_0: vec4<f32>,
    @location(4) model_1: vec4<f32>,
    @location(5) model_2: vec4<f32>,
    @location(6) model_3: vec4<f32>,
    @location(7) normal_0: vec4<f32>,
    @location(8) normal_1: vec4<f32>,
    @location(9) normal_2: vec4<f32>,
    @location(10) color: vec4<f32>,
    @location(11) extents_mat: vec4<f32>,
    @location(12) params: vec4<f32>,
};

// ---------------- Shadow Pass ----------------

@vertex
fn vs_shadow(v: MeshVertexInput, inst: InstanceInput) -> @builtin(position) vec4<f32> {
    let model = mat4x4<f32>(inst.model_0, inst.model_1, inst.model_2, inst.model_3);
    let world = model * vec4<f32>(v.position, 1.0);
    return shadow_u.light_view_proj * world;
}

@vertex
fn vs_shadow_blob(v: BlobVertexInput, inst: InstanceInput) -> @builtin(position) vec4<f32> {
    let model = mat4x4<f32>(inst.model_0, inst.model_1, inst.model_2, inst.model_3);
    let world = model * vec4<f32>(v.position, 1.0);
    return shadow_u.light_view_proj * world;
}

// ---------------- Sky & Volumetric Sunbeams ----------------

struct FullscreenOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_fullscreen(@builtin(vertex_index) idx: u32) -> FullscreenOut {
    let positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    let p = positions[idx];
    var out: FullscreenOut;
    out.position = vec4<f32>(p, 0.99999, 1.0);
    out.uv = vec2<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    return out;
}

@fragment
fn fs_diorama_sky(in: FullscreenOut) -> @location(0) vec4<f32> {
    let y = clamp(1.0 - in.uv.y, 0.0, 1.0);
    var sky = mix(frame.sky_bot.rgb, frame.sky_mid.rgb, smoothstep(0.0, 0.50, y));
    sky = mix(sky, frame.sky_top.rgb, smoothstep(0.42, 0.96, y));

    // Warm golden sun halo in upper-left background ruins
    let sun_uv = vec2<f32>(0.22, 0.06);
    let d = length((in.uv - sun_uv) * vec2<f32>(1.45, 1.0));
    let sun_halo = exp(-d * 2.5) * 0.48 + exp(-d * 7.5) * 0.35;
    sky += vec3<f32>(1.0, 0.89, 0.62) * sun_halo;

    // Multi-layered diagonal volumetric sunbeams streaming across the valley
    let beam_coord = in.uv.x * 0.78 + in.uv.y * 0.58;
    let time = frame.camera_pos.w;
    let b1 = pow(0.5 + 0.5 * sin(beam_coord * 19.0 + time * 0.10), 2.8);
    let b2 = pow(0.5 + 0.5 * sin(beam_coord * 34.0 - 1.2 - time * 0.06), 3.6);
    let b3 = pow(0.5 + 0.5 * sin(beam_coord * 11.0 + 0.7), 2.0);
    let shaft_mask = smoothstep(0.98, 0.10, in.uv.y) * smoothstep(0.96, 0.04, in.uv.x);
    let rays = (b1 * 0.52 + b2 * 0.28 + b3 * 0.20) * shaft_mask * 0.30;
    sky += vec3<f32>(1.0, 0.91, 0.66) * rays;

    // Subtle sunlit atmospheric dust motes drifting inside rays
    let mote_grid = floor(in.uv * vec2<f32>(48.0, 28.0) + vec2<f32>(time * 0.12, -time * 0.18));
    let mote_cell = fract(in.uv * vec2<f32>(48.0, 28.0) + vec2<f32>(time * 0.12, -time * 0.18));
    let mote_seed = hash21(mote_grid);
    let mote_dot = 1.0 - smoothstep(0.02, 0.18, length(mote_cell - vec2<f32>(0.5)));
    let motes = select(0.0, mote_dot * 0.22, mote_seed > 0.955) * shaft_mask;
    sky += vec3<f32>(1.0, 0.94, 0.72) * motes;

    return vec4<f32>(sky * frame.sun_color.w, 1.0);
}

// ---------------- Procedural Noise & PBR Helpers ----------------

fn hash21(p: vec2<f32>) -> f32 {
    var q = fract(p * vec2<f32>(123.34, 456.21));
    q += dot(q, q + 45.32);
    return fract(q.x * q.y);
}

fn noise2(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash21(i);
    let b = hash21(i + vec2<f32>(1.0, 0.0));
    let c = hash21(i + vec2<f32>(0.0, 1.0));
    let d = hash21(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn fbm2(p: vec2<f32>) -> f32 {
    var v = 0.0;
    var amp = 0.5;
    var pos = p;
    for (var i = 0; i < 3; i = i + 1) {
        v += amp * noise2(pos);
        pos = pos * 2.07 + vec2<f32>(17.3, 9.1);
        amp *= 0.5;
    }
    return v;
}

fn distribution_ggx(n_dot_h: f32, roughness: f32) -> f32 {
    let a = roughness * roughness;
    let a2 = a * a;
    let denom = n_dot_h * n_dot_h * (a2 - 1.0) + 1.0;
    return a2 / (3.14159265 * denom * denom + 1e-5);
}

fn geometry_smith(n_dot_v: f32, n_dot_l: f32, roughness: f32) -> f32 {
    let r = roughness + 1.0;
    let k = (r * r) / 8.0;
    let ggx1 = n_dot_v / (n_dot_v * (1.0 - k) + k + 1e-5);
    let ggx2 = n_dot_l / (n_dot_l * (1.0 - k) + k + 1e-5);
    return ggx1 * ggx2;
}

fn fresnel_schlick(cos_theta: f32, f0: vec3<f32>) -> vec3<f32> {
    return f0 + (1.0 - f0) * pow(clamp(1.0 - cos_theta, 0.0, 1.0), 5.0);
}

fn eval_pbr_light(
    n: vec3<f32>,
    v: vec3<f32>,
    l: vec3<f32>,
    radiance: vec3<f32>,
    albedo: vec3<f32>,
    metallic: f32,
    roughness: f32,
) -> vec3<f32> {
    let n_dot_l = max(dot(n, l), 0.0);
    if n_dot_l <= 0.0 {
        return vec3<f32>(0.0);
    }
    let n_dot_v = max(dot(n, v), 0.02);
    let h = normalize(v + l);
    let n_dot_h = max(dot(n, h), 0.0);
    let h_dot_v = max(dot(h, v), 0.0);

    let f0 = mix(vec3<f32>(0.04), albedo, metallic);
    let ndf = distribution_ggx(n_dot_h, roughness);
    let g = geometry_smith(n_dot_v, n_dot_l, roughness);
    let f = fresnel_schlick(h_dot_v, f0);

    let spec = (ndf * g * f) / max(4.0 * n_dot_v * n_dot_l, 0.001);
    let kd = (vec3<f32>(1.0) - f) * (1.0 - metallic);
    let diff = kd * albedo / 3.14159265;
    return (diff + spec) * radiance * n_dot_l;
}

fn sample_shadow_pcf(world_pos: vec3<f32>, world_normal: vec3<f32>) -> f32 {
    let biased_pos = world_pos + world_normal * 0.035;
    let shadow_clip = frame.light_view_proj * vec4<f32>(biased_pos, 1.0);
    let ndc = shadow_clip.xyz / shadow_clip.w;
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    let clamped_uv = clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0));
    let depth_ref = clamp(ndc.z - 0.0008, 0.0, 1.0);
    let texel = frame.sun_dir.w;

    var vis = 0.0;
    for (var sy = -1; sy <= 1; sy = sy + 1) {
        for (var sx = -1; sx <= 1; sx = sx + 1) {
            let offset = vec2<f32>(f32(sx), f32(sy)) * (1.35 * texel);
            vis += textureSampleCompare(shadow_tex, shadow_cmp, clamped_uv + offset, depth_ref);
        }
    }
    vis /= 9.0;
    let inside = uv.x >= 0.0 && uv.x <= 1.0 && uv.y >= 0.0 && uv.y <= 1.0 && ndc.z >= 0.0 && ndc.z <= 1.0;
    return select(1.0, vis, inside);
}

// ---------------- Tactile Diorama Scene Pipeline ----------------

struct DioramaOut {
    @builtin(position) position: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) local_pos: vec3<f32>,
    @location(3) uv: vec2<f32>,
    @location(4) color: vec4<f32>,
    @location(5) extents_mat: vec4<f32>,
    @location(6) params: vec4<f32>,
};

@vertex
fn vs_diorama(v: MeshVertexInput, inst: InstanceInput) -> DioramaOut {
    let model = mat4x4<f32>(inst.model_0, inst.model_1, inst.model_2, inst.model_3);
    let normal_mat = mat3x3<f32>(inst.normal_0.xyz, inst.normal_1.xyz, inst.normal_2.xyz);
    let world = model * vec4<f32>(v.position, 1.0);

    var out: DioramaOut;
    out.position = frame.view_proj * world;
    out.world_pos = world.xyz;
    out.world_normal = normalize(normal_mat * v.normal);
    out.local_pos = v.position;
    out.uv = v.uv;
    out.color = inst.color;
    out.extents_mat = inst.extents_mat;
    out.params = inst.params;
    return out;
}

struct MasonrySample {
    albedo_rough: vec4<f32>,
    metal_ao: vec4<f32>,
    normal: vec3<f32>,
};

fn stone_height(p: vec2<f32>, col_w: f32, row_h: f32) -> vec3<f32> {
    // Returns (height, mortar_mask, cell_var)
    let row = floor(p.y / row_h);
    let stagger = (row - floor(row * 0.5) * 2.0) * 0.5;
    let u = p.x / col_w + stagger;
    let v = p.y / row_h;
    let cell_id = vec2<f32>(floor(u), row);
    let cell_f = fract(vec2<f32>(u, v));
    let edge_x = min(cell_f.x, 1.0 - cell_f.x) * col_w;
    let edge_y = min(cell_f.y, 1.0 - cell_f.y) * row_h;
    let mortar = 1.0 - smoothstep(0.012, 0.046, min(edge_x, edge_y));
    let micro = fbm2(p * 12.0);
    let bevel = smoothstep(0.012, 0.065, min(edge_x, edge_y));
    let h = bevel * 0.58 + micro * 0.24 - mortar * 0.65;
    return vec3<f32>(h, mortar, hash21(cell_id));
}

fn stone_masonry_sample(
    world_pos: vec3<f32>,
    local_pos: vec3<f32>,
    extents: vec3<f32>,
    n: vec3<f32>,
    base_tint: vec3<f32>,
    allow_frieze: bool,
    moss_strength: f32,
) -> MasonrySample {
    let an = abs(n);
    var p = world_pos.xy;
    var u_dir = vec3<f32>(1.0, 0.0, 0.0);
    var v_dir = vec3<f32>(0.0, 1.0, 0.0);
    if an.y > an.x && an.y > an.z {
        p = world_pos.xz + vec2<f32>(0.0, world_pos.y * 0.25);
        u_dir = vec3<f32>(1.0, 0.0, 0.0);
        v_dir = vec3<f32>(0.0, 0.0, 1.0);
    } else if an.x > an.z {
        p = world_pos.zy;
        u_dir = vec3<f32>(0.0, 0.0, 1.0);
        v_dir = vec3<f32>(0.0, 1.0, 0.0);
    }

    let grain = fbm2(p * 3.6);
    let fine = fbm2(p * 16.0);
    let row_h = 0.34;
    let col_w = 0.72;
    let eps = 0.016;
    let h_c = stone_height(p, col_w, row_h);
    let h_u = stone_height(p + vec2<f32>(eps, 0.0), col_w, row_h);
    let h_v = stone_height(p + vec2<f32>(0.0, eps), col_w, row_h);
    let grad_u = (h_c.x - h_u.x) / eps;
    let grad_v = (h_c.x - h_v.x) / eps;
    var perturbed_n = normalize(n + (u_dir * grad_u + v_dir * grad_v) * 0.085);

    let mortar = h_c.y;
    let block_var = h_c.z * 0.22 - 0.11;
    let warmth = mix(vec3<f32>(0.92, 0.94, 0.98), vec3<f32>(1.06, 0.99, 0.90), fract(h_c.z * 7.3));
    var albedo = base_tint * warmth * (0.90 + block_var + (grain - 0.5) * 0.18 + (fine - 0.5) * 0.09);

    // Richer dark mortar crevices (Nano Banana 3 AO contrast)
    albedo = mix(albedo, base_tint * 0.24, mortar * 0.90);
    var ao = 1.0 - mortar * 0.72;
    var roughness = clamp(0.76 + (fine - 0.5) * 0.18 + mortar * 0.18, 0.42, 0.98);

    // Carved lower stone frieze trim on elevated slabs
    let metre_pos = local_pos * extents;
    let half_ext = extents * 0.5;
    if allow_frieze && extents.y < 1.2 && n.z > 0.5 && metre_pos.y < -half_ext.y * 0.08 {
        let band = smoothstep(-half_ext.y * 0.06, -half_ext.y * 0.28, metre_pos.y);
        let rune = smoothstep(0.26, 0.54, abs(fract(world_pos.x * 2.4) - 0.5) * 2.0);
        albedo = mix(albedo, albedo * (0.58 + 0.28 * rune), band * 0.72);
        ao *= mix(1.0, 0.76 + 0.24 * rune, band);
        perturbed_n = normalize(perturbed_n + vec3<f32>(0.0, (rune - 0.5) * band * 0.18, 0.0));
    }

    // World-space chamfer wear highlight along edges of foreground stone slabs (skip background ruins)
    if allow_frieze || moss_strength > 0.70 {
        let d_edge = min(half_ext.x - abs(metre_pos.x), half_ext.y - abs(metre_pos.y));
        let edge_wear = 1.0 - smoothstep(0.01, 0.075, d_edge);
        albedo += base_tint * edge_wear * 0.18;
    }

    // Lush moss blanket along upward surfaces & top edges
    let top_mask = smoothstep(0.42, 0.85, n.y);
    let overhang_noise = fbm2(world_pos.xz * 2.5 + vec2<f32>(3.1, 7.4));
    let overhang_moss = smoothstep(half_ext.y - 0.15, half_ext.y - 0.01, metre_pos.y)
        * smoothstep(0.38, 0.62, overhang_noise);
    let moss_noise = fbm2(world_pos.xz * 2.9 + vec2<f32>(1.7, 5.2));
    let moss = clamp(
        (top_mask * smoothstep(0.28, 0.64, moss_noise) + overhang_moss * 0.82) * moss_strength,
        0.0,
        1.0,
    );
    let moss_col = mix(vec3<f32>(0.035, 0.13, 0.015), vec3<f32>(0.12, 0.29, 0.035), fine);
    albedo = mix(albedo, moss_col, moss);
    roughness = mix(roughness, 0.34, moss * 0.85);
    perturbed_n = normalize(mix(perturbed_n, n, moss * 0.55));

    return MasonrySample(
        vec4<f32>(albedo, roughness),
        vec4<f32>(0.02, ao, 0.0, 0.0),
        perturbed_n,
    );
}

@fragment
fn fs_diorama(in: DioramaOut) -> @location(0) vec4<f32> {
    let base_n = normalize(in.world_normal);
    let v = normalize(frame.camera_pos.xyz - in.world_pos);
    let mat_id = u32(round(in.extents_mat.w));
    let extents = in.extents_mat.xyz;
    let time = frame.camera_pos.w;

    var n = base_n;
    var albedo = in.color.rgb;
    var roughness = 0.65;
    var metallic = 0.05;
    var ao = 1.0;
    var emissive = vec3<f32>(0.0);

    if mat_id == 0u {
        // Wooden crate with diagonal cross-plank + riveted iron corner frame
        let metre_pos = in.local_pos * extents;
        let half_ext = extents * 0.5;
        let an = abs(base_n);
        var uv_m = metre_pos.xy;
        var span = half_ext.xy;
        var u_dir = vec3<f32>(1.0, 0.0, 0.0);
        var v_dir = vec3<f32>(0.0, 1.0, 0.0);
        if an.x > an.z && an.x > an.y {
            uv_m = metre_pos.zy;
            span = half_ext.zy;
            u_dir = vec3<f32>(0.0, 0.0, 1.0);
            v_dir = vec3<f32>(0.0, 1.0, 0.0);
        } else if an.y > an.z {
            uv_m = metre_pos.xz;
            span = half_ext.xz;
            u_dir = vec3<f32>(1.0, 0.0, 0.0);
            v_dir = vec3<f32>(0.0, 0.0, 1.0);
        }

        let rim = min(0.20, min(span.x, span.y) * 0.28);
        let dx = span.x - abs(uv_m.x);
        let dy = span.y - abs(uv_m.y);
        let in_frame = dx < rim || dy < rim;
        let corner = dx < rim * 1.48 && dy < rim * 1.48;

        // Raised metallic corner rivets
        let r_off = rim * 0.58;
        let r_dist = length(vec2<f32>(abs(uv_m.x) - (span.x - r_off), abs(uv_m.y) - (span.y - r_off)));
        let rivet = 1.0 - smoothstep(0.018, 0.036, r_dist);
        let rivet_ring = smoothstep(0.025, 0.044, r_dist) * (1.0 - smoothstep(0.044, 0.062, r_dist));

        // Diagonal wooden brace across inner panel
        let diag = abs((uv_m.x / max(span.x, 0.01)) - (uv_m.y / max(span.y, 0.01)));
        let is_brace = diag < 0.22;
        let brace_edge = 1.0 - smoothstep(0.18, 0.24, diag);

        let grain = fbm2(vec2<f32>(uv_m.x * 3.0, uv_m.y * 18.0));
        let plank_coord = uv_m.y * 2.5;
        let plank_seam = 1.0 - smoothstep(0.008, 0.024, abs(fract(plank_coord) - 0.5) * 0.4);
        var wood = mix(vec3<f32>(0.30, 0.16, 0.075), vec3<f32>(0.47, 0.27, 0.125), grain);
        if is_brace {
            wood *= 0.90;
        }
        wood *= (1.0 - plank_seam * 0.50);

        let iron_noise = fbm2(uv_m * 16.0);
        var iron = mix(vec3<f32>(0.15, 0.19, 0.25), vec3<f32>(0.26, 0.32, 0.39), iron_noise);
        iron = mix(iron, vec3<f32>(0.52, 0.58, 0.66), rivet * 0.75);
        iron *= (1.0 - rivet_ring * 0.45);
        let iron_mask = select(0.0, 1.0, in_frame || corner);

        let wood_bump = (fract(plank_coord) - 0.5) * plank_seam * 0.65 + (brace_edge - 0.5) * 0.12;
        let iron_bump = select(0.0, 0.22, corner) + rivet * 0.35;
        n = normalize(base_n + v_dir * wood_bump + (u_dir + v_dir) * iron_bump * 0.35);

        albedo = mix(wood, iron, iron_mask);
        metallic = mix(0.0, 0.86, iron_mask);
        roughness = mix(0.74, mix(0.34, 0.20, rivet), iron_mask);
        ao = mix(1.0 - plank_seam * 0.35, 0.92 - rivet_ring * 0.25, iron_mask);
    } else if mat_id == 1u || mat_id == 2u {
        // StoneFloor (1) or StonePlatform (2)
        let base_tint = select(vec3<f32>(0.22, 0.19, 0.15), vec3<f32>(0.29, 0.25, 0.20), mat_id == 2u);
        let moss_strength = select(0.80, 0.94, mat_id == 2u);
        let s = stone_masonry_sample(
            in.world_pos,
            in.local_pos,
            extents,
            base_n,
            base_tint,
            mat_id == 2u,
            moss_strength,
        );
        albedo = s.albedo_rough.rgb;
        roughness = s.albedo_rough.a;
        metallic = s.metal_ao.x;
        ao = s.metal_ao.y;
        n = s.normal;
    } else if mat_id == 3u {
        // BouncePad / kinetic wavemaker: hammered copper/brass locked to body space
        let p_local = in.local_pos.xz * extents.xz;
        let grain = fbm2(p_local * 12.0);
        albedo = mix(vec3<f32>(0.58, 0.30, 0.12), vec3<f32>(0.82, 0.46, 0.18), grain);
        metallic = 0.88;
        roughness = 0.26;
        let pulse = 0.78 + 0.22 * sin(time * 4.0);
        let top_glow = smoothstep(0.4, 0.85, base_n.y);
        emissive = vec3<f32>(1.0, 0.44, 0.08) * top_glow * 0.90 * pulse;
    } else if mat_id == 4u {
        // Grate: forged dark gunmetal-slate brushed steel + crisp cyan rim energy accent
        let brush = fbm2(vec2<f32>(in.world_pos.x * 26.0, in.world_pos.y * 8.0));
        albedo = mix(vec3<f32>(0.08, 0.12, 0.16), vec3<f32>(0.17, 0.24, 0.31), brush);
        metallic = 0.88;
        roughness = 0.26;
        let fresnel = pow(clamp(1.0 - max(dot(base_n, v), 0.0), 0.0, 1.0), 3.0);
        emissive = vec3<f32>(0.08, 0.68, 0.94) * (0.04 + 0.42 * fresnel);
    } else if mat_id == 5u {
        // PickupOrb: radiant crystalline core / energy sphere
        let ndv = max(dot(base_n, v), 0.0);
        let rim = pow(1.0 - ndv, 2.2);
        let pulse = 0.90 + 0.10 * sin(time * 3.6);
        albedo = in.color.rgb;
        metallic = 0.1;
        roughness = 0.10;
        emissive = in.color.rgb * (in.params.x * (0.85 + 1.25 * pow(ndv, 1.5) + 0.95 * rim)) * pulse;
    } else if mat_id == 6u {
        // GoalFrame: carved stone shrine with warm gold-brass inlay
        let trim = smoothstep(0.28, 0.42, abs(in.local_pos.x));
        let s = stone_masonry_sample(
            in.world_pos,
            in.local_pos,
            extents,
            base_n,
            vec3<f32>(0.42, 0.38, 0.32),
            false,
            0.35,
        );
        let brass = vec3<f32>(0.78, 0.58, 0.25);
        albedo = mix(s.albedo_rough.rgb, brass, trim * 0.48);
        roughness = mix(s.albedo_rough.a, 0.28, trim * 0.48);
        metallic = mix(s.metal_ao.x, 0.84, trim * 0.48);
        ao = s.metal_ao.y;
        n = mix(s.normal, base_n, trim * 0.48);
    } else if mat_id == 7u {
        // GoalCore: shimmering jewel crystal tinted by prop color (golden in playground, emerald in scenes)
        let ndv = max(dot(base_n, v), 0.0);
        let wave = 0.5 + 0.5 * sin(in.world_pos.y * 9.5 - time * 3.5 + in.world_pos.x * 4.0);
        let wisp = fbm2(vec2<f32>(in.world_pos.x * 4.0, in.world_pos.y * 3.0 - time * 1.4));
        albedo = in.color.rgb;
        metallic = 0.0;
        roughness = 0.12;
        let beam = 0.72 + 0.50 * wave * wisp + 0.55 * pow(ndv, 1.3);
        let core_hi = min(in.color.rgb * 1.35 + vec3<f32>(0.18), vec3<f32>(1.4));
        emissive = mix(in.color.rgb * 0.88, core_hi, wave * wisp) * (in.params.x * beam);
    } else if mat_id == 8u {
        // RuinStone backdrop masonry locked to object space so textures never swim
        let p_obj = in.local_pos * extents;
        let s = stone_masonry_sample(
            p_obj,
            in.local_pos,
            extents,
            base_n,
            in.color.rgb * 0.31,
            false,
            0.60,
        );
        albedo = s.albedo_rough.rgb;
        roughness = s.albedo_rough.a;
        metallic = s.metal_ao.x;
        ao = s.metal_ao.y;
        n = s.normal;
    } else if mat_id == 9u {
        // RuinBrass pipes, collars & swirling debris locked to object space
        let grain = fbm2((in.local_pos.xy * extents.xy) * 8.0);
        albedo = mix(in.color.rgb * 0.34, in.color.rgb * 0.56, grain);
        metallic = 0.86;
        roughness = 0.32;
    } else if mat_id == 10u {
        // Foliage moss & fern tufts locked to object space
        let leaf = fbm2((in.local_pos.xy * extents.xy) * 11.0);
        albedo = mix(vec3<f32>(0.04, 0.14, 0.02), vec3<f32>(0.13, 0.30, 0.04), leaf);
        metallic = 0.0;
        roughness = 0.85;
    } else if mat_id == 12u {
        // IronCrate: heavy forged steel crate with dark cast frame & metallic corner rivets
        let metre_pos = in.local_pos * extents;
        let half_ext = extents * 0.5;
        let an = abs(base_n);
        var uv_m = metre_pos.xy;
        var span = half_ext.xy;
        var u_dir = vec3<f32>(1.0, 0.0, 0.0);
        var v_dir = vec3<f32>(0.0, 1.0, 0.0);
        if an.x > an.z && an.x > an.y {
            uv_m = metre_pos.zy;
            span = half_ext.zy;
            u_dir = vec3<f32>(0.0, 0.0, 1.0);
            v_dir = vec3<f32>(0.0, 1.0, 0.0);
        } else if an.y > an.z {
            uv_m = metre_pos.xz;
            span = half_ext.xz;
            u_dir = vec3<f32>(1.0, 0.0, 0.0);
            v_dir = vec3<f32>(0.0, 0.0, 1.0);
        }
        let rim = min(0.20, min(span.x, span.y) * 0.28);
        let dx = span.x - abs(uv_m.x);
        let dy = span.y - abs(uv_m.y);
        let in_frame = dx < rim || dy < rim;
        let r_off = rim * 0.58;
        let r_dist = length(vec2<f32>(abs(uv_m.x) - (span.x - r_off), abs(uv_m.y) - (span.y - r_off)));
        let rivet = 1.0 - smoothstep(0.020, 0.040, r_dist);
        let diag = abs((uv_m.x / max(span.x, 0.01)) - (uv_m.y / max(span.y, 0.01)));
        let rib = 1.0 - smoothstep(0.14, 0.22, diag);
        let grain = fbm2(uv_m * 14.0);
        var steel = mix(vec3<f32>(0.12, 0.15, 0.19), vec3<f32>(0.24, 0.29, 0.35), grain);
        steel = mix(steel, steel * 0.65, select(0.0, 1.0, in_frame) * 0.7);
        steel = mix(steel, vec3<f32>(0.42, 0.46, 0.52), max(rivet, rib * 0.45) * 0.7);
        n = normalize(base_n + (u_dir + v_dir) * (rivet * 0.3 + rib * 0.12) * 0.35);
        albedo = steel;
        metallic = 0.88;
        roughness = mix(0.38, 0.22, rivet);
        ao = 1.0 - select(0.0, 0.2, in_frame);
    } else if mat_id == 14u {
        // EyeSclera (14): glossy wet eye white for physical 3D soft-body eyes
        albedo = vec3<f32>(0.95, 0.96, 0.98);
        metallic = 0.0;
        roughness = 0.08;
        ao = 1.0;
    } else if mat_id == 15u {
        // EyePupil (15): deep glossy obsidian pupil for physical 3D soft-body eyes
        albedo = vec3<f32>(0.015, 0.02, 0.03);
        metallic = 0.05;
        roughness = 0.04;
        ao = 1.0;
    } else if mat_id == 16u {
        // StickyGel (16): translucent bio-adhesive tendril & glowing contact meniscus
        let pulse = 0.85 + 0.15 * sin(time * 7.0 + in.world_pos.y * 9.0);
        albedo = in.color.rgb * 0.78;
        metallic = 0.02;
        roughness = 0.08;
        ao = 1.0;
        emissive = (in.color.rgb * 0.95 + vec3<f32>(0.06, 0.18, 0.10)) * max(in.params.x, 0.5) * pulse;
    } else if in.color.r > 0.70 {
        // Elastic matte buoy (e.g., RubberBuoy) with object-locked subtle rubber texture
        let grain = fbm2((in.local_pos.xy * extents.xy) * 14.0);
        albedo = in.color.rgb * (0.48 + 0.18 * grain);
        metallic = 0.02;
        roughness = 0.55;
        ao = 1.0;
        n = base_n;
    } else if in.color.r > 0.50 {
        // Dynamic fragile terracotta masonry locked to body space so bricks tumble cleanly
        let s = stone_masonry_sample(
            in.local_pos * extents,
            in.local_pos,
            extents,
            base_n,
            in.color.rgb * 0.58,
            false,
            0.12,
        );
        albedo = s.albedo_rough.rgb;
        roughness = s.albedo_rough.a;
        metallic = s.metal_ao.x;
        ao = s.metal_ao.y;
        n = s.normal;
    } else {
        // PlainStone (13): static carved ashlar blocks
        let s = stone_masonry_sample(
            in.world_pos,
            in.local_pos,
            extents,
            base_n,
            vec3<f32>(0.30, 0.27, 0.22),
            true,
            0.14,
        );
        albedo = s.albedo_rough.rgb;
        roughness = s.albedo_rough.a;
        metallic = s.metal_ao.x;
        ao = s.metal_ao.y;
        n = s.normal;
    }

    // Contact AO beneath player & foreground dynamic crates on horizontal surfaces
    var contact_ao = 1.0;
    if base_n.y > 0.35 && abs(in.world_pos.z) < 2.2 {
        for (var i = 0; i < 4; i = i + 1) {
            let occ = frame.occluders[i];
            if occ.w > 0.0 {
                let dy = in.world_pos.y - occ.y;
                if dy < 0.25 && dy > -0.55 {
                    let dx = (in.world_pos.x - occ.x) / occ.w;
                    let dz = (in.world_pos.z - occ.z) / max(occ.w * 0.9, 0.25);
                    let r2 = dx * dx + dz * dz;
                    let vert = 1.0 - smoothstep(0.0, 0.45, abs(dy));
                    let fall = exp(-r2 * 1.45) * vert * 0.62;
                    contact_ao *= (1.0 - fall);
                }
            }
        }
    }

    // Submerged Zone 6b water basin caustics & wet-stone splash band (strictly x in [47.6, 56.4])
    if in.world_pos.x >= 47.6 && in.world_pos.x <= 56.4 && abs(in.world_pos.z) <= 1.55 {
        if in.world_pos.y <= 1.55 && base_n.y > -0.35 {
            let sun_shift = frame.sun_dir.xz / max(abs(frame.sun_dir.y), 0.35);
            let caust_p = (in.world_pos.xz - sun_shift * (1.55 - in.world_pos.y)) * 2.4;
            let c1 = fbm2(caust_p + vec2<f32>(time * 0.48, time * 0.22));
            let c2 = fbm2(caust_p * 1.45 - vec2<f32>(time * 0.36, -time * 0.28));
            let caustic = pow(smoothstep(0.46, 0.88, (c1 + c2) * 0.5), 2.2) * (0.35 + 0.65 * max(n.y, 0.0));
            albedo *= vec3<f32>(0.84, 0.96, 1.0);
            roughness = min(roughness, 0.26);
            emissive += vec3<f32>(0.24, 0.72, 0.85) * caustic * 0.55;
        } else if in.world_pos.y > 1.55 && in.world_pos.y <= 1.72 {
            let wet = 1.0 - smoothstep(1.55, 1.72, in.world_pos.y);
            albedo *= mix(1.0, 0.68, wet);
            roughness = mix(roughness, 0.20, wet);
        }
    }

    let l_sun = normalize(-frame.sun_dir.xyz);
    let shadow_vis = sample_shadow_pcf(in.world_pos, base_n);
    let sun_lit = eval_pbr_light(n, v, l_sun, frame.sun_color.rgb, albedo, metallic, roughness) * shadow_vis;

    // Hemisphere ambient (sunlit golden sky above, cool forest bounce below)
    let hemi_t = clamp(n.y * 0.5 + 0.5, 0.0, 1.0);
    let ambient_col = mix(frame.hemi_ground.rgb, frame.hemi_sky.rgb, hemi_t);
    let ambient = ambient_col * albedo * (1.0 - metallic * 0.45) * ao * contact_ao;

    // Sunlit warm-amber rim fill on foreground props weighted by crevice AO so mortar stays deep
    let fg_mask = select(1.0, 0.0, mat_id >= 8u);
    let rim = pow(clamp(1.0 - max(dot(n, v), 0.0), 0.0, 1.0), 3.0);
    let rim_light = vec3<f32>(0.98, 0.86, 0.60) * rim * (0.14 + 0.18 * max(n.y, 0.0)) * ao * contact_ao * fg_mask;

    // Up to 4 local dynamic point lights (pickups + emerald goal)
    var local_lights = vec3<f32>(0.0);
    for (var i = 0; i < 4; i = i + 1) {
        let pr = frame.point_pos_rad[i];
        let ci = frame.point_col_int[i];
        if pr.w > 0.0 && ci.w > 0.0 {
            let to_light = pr.xyz - in.world_pos;
            let dist = length(to_light);
            if dist < pr.w {
                let atten = pow(1.0 - dist / pr.w, 2.0);
                let l_pt = to_light / max(dist, 0.001);
                local_lights += eval_pbr_light(n, v, l_pt, ci.rgb * (ci.w * atten), albedo, metallic, roughness);
            }
        }
    }

    var color = sun_lit * mix(0.55, 1.0, contact_ao) + ambient + rim_light + local_lights + emissive;

    // Atmospheric depth fog for 2.5D background layers (zero fog on z ~ 0 playplane)
    let dist_behind = max(0.0, -in.world_pos.z - 1.5);
    let fog = clamp(1.0 - exp(-dist_behind * 0.095) + in.params.y * 0.16, 0.0, 0.84);
    let fog_color = mix(frame.sky_mid.rgb, frame.sky_top.rgb, clamp((in.world_pos.y + 1.0) / 8.0, 0.0, 1.0)) * frame.sun_color.w;
    color = mix(color, fog_color, fog * smoothstep(1.4, 3.2, -in.world_pos.z));

    return vec4<f32>(color, 1.0);
}

@fragment
fn fs_diorama_aura(in: DioramaOut) -> @location(0) vec4<f32> {
    let n = normalize(in.world_normal);
    let v = normalize(frame.camera_pos.xyz - in.world_pos);
    let time = frame.camera_pos.w;
    let mat_id = u32(round(in.extents_mat.w));

    if mat_id == 17u {
        // Translucent shimmering water basin: Beer-Lambert depth absorption, dual ripples & meniscus foam
        let uv_a = in.world_pos.xz * 2.2 + vec2<f32>(time * 0.45, time * 0.20);
        let uv_b = in.world_pos.xz * 4.1 - vec2<f32>(time * 0.34, -time * 0.28);
        let ripple = (fbm2(uv_a) * 0.58 + fbm2(uv_b) * 0.42) - 0.5;
        let wn = normalize(n + vec3<f32>(ripple * 0.32, 0.0, -ripple * 0.24));
        let l_sun = normalize(-frame.sun_dir.xyz);
        let h = normalize(v + l_sun);
        let spec = pow(max(dot(wn, h), 0.0), 160.0) * 2.6;
        let fresnel = pow(1.0 - max(dot(wn, v), 0.0), 2.6);
        let top_face = smoothstep(0.65, 0.95, n.y);
        let waterline_band = smoothstep(0.455, 0.495, in.local_pos.y) * (1.0 - top_face);
        let weir_dist = abs(abs(in.world_pos.x - 52.0) - 0.50);
        let weir_foam = (1.0 - smoothstep(0.0, 0.22, weir_dist)) * top_face * (0.45 + 0.55 * fbm2(uv_b));
        let ripple_foam = top_face * smoothstep(0.20, 0.44, abs(ripple)) * 0.55;
        let foam = clamp(ripple_foam + waterline_band * 0.85 + weir_foam * 0.72, 0.0, 1.0);
        let depth_t = clamp(0.5 - in.local_pos.y, 0.0, 1.0);
        let beer = exp(-vec3<f32>(2.4, 0.72, 0.48) * (0.35 + depth_t * 1.15));
        let body_col = in.color.rgb * mix(1.35, 0.55, depth_t) * beer * 1.45;
        let col = body_col * (0.65 + 0.35 * max(dot(wn, l_sun), 0.0))
            + vec3<f32>(0.50, 0.92, 1.0) * fresnel * 0.62
            + frame.sun_color.rgb * spec
            + vec3<f32>(0.90, 0.98, 1.0) * foam * 0.75;
        let alpha = clamp(0.24 + depth_t * 0.14 + fresnel * 0.28 + foam * 0.36 + top_face * 0.08, 0.24, 0.72);
        return vec4<f32>(col, alpha);
    }

    if mat_id == 18u {
        // SlimeTrail (18): surface-tension viscous mucus glob with wet meniscus & bubbles
        let radial = in.local_pos.xz * 2.0;
        let seed = in.params.x * 13.7;
        let angle = atan2(radial.y, radial.x);
        let lobes = 0.14 * cos(angle * 2.0 + seed)
            + 0.11 * sin(angle * 3.0 - seed * 1.3)
            + 0.06 * cos(angle * 5.0 + seed * 2.1);
        let wobble = lobes + (fbm2(radial * 2.4 + vec2<f32>(seed, -seed * 0.7)) - 0.5) * 0.22;
        let dist = length(radial) + wobble;
        if dist >= 0.99 {
            discard;
        }
        let body_mask = 1.0 - smoothstep(0.82, 0.92, dist);
        let rim_shadow = smoothstep(0.84, 0.93, dist) * (1.0 - smoothstep(0.93, 0.99, dist));

        // Orthonormal tangent basis around world surface normal (works on floors, ramps, seesaws & vertical walls)
        let up_ref = select(vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(1.0, 0.0, 0.0), abs(n.z) > 0.9);
        let t1 = normalize(cross(up_ref, n));
        let t2 = cross(n, t1);
        let r_dir = radial / max(length(radial), 1e-4);
        let meniscus = smoothstep(0.35, 0.88, dist) * 1.85;
        let eps = 0.06;
        let rc = fbm2(radial * 3.2 + vec2<f32>(seed, seed * 0.4));
        let ru = fbm2((radial + vec2<f32>(eps, 0.0)) * 3.2 + vec2<f32>(seed, seed * 0.4));
        let rv = fbm2((radial + vec2<f32>(0.0, eps)) * 3.2 + vec2<f32>(seed, seed * 0.4));
        let surf_grad = vec2<f32>((rc - ru) / eps, (rc - rv) / eps) * 0.08;
        let wn = normalize(
            n - t1 * (r_dir.x * meniscus - surf_grad.x) - t2 * (r_dir.y * meniscus - surf_grad.y),
        );

        let l_sun = normalize(-frame.sun_dir.xyz);
        let h = normalize(v + l_sun);
        let ndv = max(dot(wn, v), 0.01);
        let ndl = max(dot(wn, l_sun), 0.0);
        let clearcoat = pow(max(dot(wn, h), 0.0), 128.0) * 3.6 + pow(max(dot(wn, h), 0.0), 36.0) * 0.08;
        let fresnel = pow(1.0 - ndv, 3.2);

        // Procedural trapped micro-bubbles suspended inside thicker mucus
        let bub_uv = radial * 5.2 + vec2<f32>(seed * 0.7, -seed * 0.3);
        let bub_id = floor(bub_uv);
        let bub_f = fract(bub_uv) - vec2<f32>(0.5);
        let bub_seed = hash21(bub_id + vec2<f32>(seed));
        let bub_d = length(bub_f);
        let bubble = select(0.0, 1.0 - smoothstep(0.10, 0.26, bub_d), bub_seed > 0.78) * body_mask;
        let bub_spec = select(0.0, 1.0 - smoothstep(0.02, 0.13, length(bub_f - vec2<f32>(-0.07, 0.07))), bub_seed > 0.78) * body_mask;

        let sigma = max(vec3<f32>(1.0) - in.color.rgb, vec3<f32>(0.08)) * 3.8;
        let beer = exp(-sigma * (0.75 + (1.0 - clamp(dist, 0.0, 1.0)) * 1.85));
        let wet_core = in.color.rgb * beer * (0.24 + 0.38 * ndl + 0.14 * rc);
        let rim_glint = in.color.rgb * 0.90 * fresnel * 0.48;
        var col = (wet_core + rim_glint) * body_mask
            + vec3<f32>(0.015, 0.04, 0.02) * rim_shadow * 0.85
            + frame.sun_color.rgb * (clearcoat * body_mask + bub_spec * 0.95)
            + in.color.rgb * bubble * 0.18;
        let alpha = clamp(
            (body_mask * (0.78 + 0.16 * (1.0 - smoothstep(0.0, 0.85, dist))) + rim_shadow * 0.58) * in.color.a,
            0.0,
            0.94,
        );
        return vec4<f32>(col, alpha);
    }

    if mat_id == 19u {
        // SlimeDroplet (19): glossy liquid teardrop & hourglass mucus bridge
        let l_sun = normalize(-frame.sun_dir.xyz);
        let h = normalize(v + l_sun);
        let ndv = max(dot(n, v), 0.01);
        let ndl = max(dot(n, l_sun), 0.0);
        let fresnel = pow(1.0 - ndv, 2.5);
        let clearcoat = pow(max(dot(n, h), 0.0), 110.0) * 3.4 + pow(max(dot(n, h), 0.0), 24.0) * 0.22;
        let shimmer_uv = in.world_pos.xy * 6.0 - vec2<f32>(0.0, time * 0.9);
        let visc = fbm2(shimmer_uv);
        let sigma = max(vec3<f32>(1.0) - in.color.rgb, vec3<f32>(0.08)) * 2.8;
        let core = in.color.rgb * exp(-sigma * (0.28 + pow(ndv, 1.1))) * (0.52 + 0.48 * ndl + 0.14 * visc);
        let rim = (in.color.rgb * 1.55 + vec3<f32>(0.18)) * fresnel * 0.88;
        let col = core + rim + frame.sun_color.rgb * clearcoat;
        let alpha = clamp(in.color.a * (0.64 + 0.30 * ndv), 0.0, 0.92);
        return vec4<f32>(col, alpha);
    }

    let ndv = clamp(dot(n, v), 0.0, 1.0);
    let swirl = 0.5 + 0.5 * sin(in.local_pos.y * 10.0 - time * 4.5 + in.local_pos.x * 6.0);
    let shimmer = fbm2(in.world_pos.xy * 6.5 - vec2<f32>(time * 0.8, time * 1.1));
    if in.extents_mat.x > 2.2 {
        // Volumetric wind vortex: layered helical ribbons with smooth silhouette fade (zero solid bubble shell)
        let angle = atan2(in.local_pos.z, in.local_pos.x);
        let h1 = 0.5 + 0.5 * sin(angle * 3.0 + in.local_pos.y * 11.0 - time * 5.2 + shimmer * 1.8);
        let h2 = 0.5 + 0.5 * sin(angle * 2.0 - in.local_pos.y * 7.5 - time * 3.6);
        let ribbon = pow(h1, 3.2) * 0.78 + pow(h2, 2.4) * 0.36;
        let edge_fade = smoothstep(0.0, 0.34, ndv) * smoothstep(0.98, 0.24, ndv);
        let cap_fade = 1.0 - smoothstep(0.30, 0.49, abs(in.local_pos.y));
        let tint = mix(vec3<f32>(0.16, 0.42, 0.96), in.color.rgb * 1.45, clamp(ribbon + 0.2, 0.0, 1.0));
        let alpha = clamp(ribbon * edge_fade * cap_fade * 0.68, 0.0, 0.58);
        let col = tint * (0.95 + 0.70 * ribbon) * max(in.params.x, 1.0);
        return vec4<f32>(col, alpha);
    }
    // Soft radial goal/pickup energy halo fading smoothly toward the silhouette edge
    let halo = pow(ndv, 1.9) * smoothstep(0.0, 0.45, ndv) * (0.45 + 0.25 * shimmer);
    let alpha = clamp(halo * 0.62, 0.0, 0.52);
    let col = in.color.rgb * (0.85 + 0.55 * swirl) * max(in.params.x, 1.0);
    return vec4<f32>(col, alpha);
}

// ---------------- Signature Glossy Translucent Jelly Shader ----------------

struct JellyOut {
    @builtin(position) position: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) local_pos: vec3<f32>,
    @location(3) local_normal: vec3<f32>,
    @location(4) color: vec4<f32>,
    @location(5) params: vec4<f32>,
};

@vertex
fn vs_diorama_jelly(v: BlobVertexInput, inst: InstanceInput) -> JellyOut {
    let model = mat4x4<f32>(inst.model_0, inst.model_1, inst.model_2, inst.model_3);
    let normal_mat = mat3x3<f32>(inst.normal_0.xyz, inst.normal_1.xyz, inst.normal_2.xyz);
    let world = model * vec4<f32>(v.position, 1.0);

    var out: JellyOut;
    out.position = frame.view_proj * world;
    out.world_pos = world.xyz;
    out.world_normal = normalize(normal_mat * v.normal);
    out.local_pos = v.position;
    out.local_normal = normalize(v.normal);
    out.color = inst.color;
    out.params = inst.params;
    return out;
}

@fragment
fn fs_diorama_jelly(in: JellyOut) -> @location(0) vec4<f32> {
    let base_n = normalize(in.world_normal);
    let time = frame.camera_pos.w;
    let eps = 0.04;
    let wobble_uv = in.local_pos.xy * 4.8 + vec2<f32>(time * 0.32, -time * 0.24 + in.local_pos.z * 2.1);
    let wc = fbm2(wobble_uv);
    let wu = fbm2(wobble_uv + vec2<f32>(eps, 0.0));
    let wv = fbm2(wobble_uv + vec2<f32>(0.0, eps));
    let bump = vec3<f32>((wc - wu) / eps, (wc - wv) / eps, 0.0) * 0.045;
    let n = normalize(base_n + bump);
    let v = normalize(frame.camera_pos.xyz - in.world_pos);
    let l_sun = normalize(-frame.sun_dir.xyz);
    let ndv = max(dot(n, v), 0.001);
    let fresnel = pow(1.0 - ndv, 3.0);

    let shadow_vis = mix(0.48, 1.0, sample_shadow_pcf(in.world_pos, n));
    let is_liquid = in.params.w > 0.5 && in.params.w < 1.5;
    let is_heavy = in.params.w >= 1.5;

    // Beer-Lambert exponential subsurface gel absorption + suspended mucus micro-bubbles
    let base = in.color.rgb;
    let caustic_uv = in.local_pos.xy * 4.2 + vec2<f32>(time * 0.45, -time * 0.25);
    let inner_caustic = smoothstep(0.42, 0.82, fbm2(caustic_uv));
    let jb_uv = in.local_pos.xy * 9.5 + vec2<f32>(in.local_pos.z * 3.0, -time * 0.18);
    let jb_seed = hash21(floor(jb_uv));
    let jb_dist = length(fract(jb_uv) - vec2<f32>(0.5));
    let gel_bubble = select(0.0, 1.0 - smoothstep(0.05, 0.22, jb_dist), jb_seed > 0.86);
    let thickness = pow(ndv, 1.15);
    let sigma = max(vec3<f32>(1.0) - base, vec3<f32>(0.08)) * 3.4;
    let absorbed_core = base * exp(-sigma * (0.34 + thickness * 1.85));
    let n_dot_l = max(dot(n, l_sun), 0.0);
    let wrap_diffuse = clamp((dot(n, l_sun) + 0.55) / 1.55, 0.0, 1.0);
    let back_sss = pow(clamp(dot(v, -normalize(l_sun + n * 0.45)), 0.0, 1.0), 3.0);

    var color = absorbed_core * (frame.hemi_sky.rgb * 0.68 + frame.sun_color.rgb * wrap_diffuse * shadow_vis * 0.34);
    color += base * (inner_caustic * 0.20 * (1.0 - thickness * 0.4) + back_sss * 0.38)
        + base * gel_bubble * 0.16;

    // Wet clearcoat specular highlight attenuated on underside belly so contact stays rich emerald
    let top_glint_mask = smoothstep(-0.25, 0.35, n.y);
    let h = normalize(v + l_sun);
    let clearcoat = (pow(max(dot(n, h), 0.0), 175.0) * 2.2 + pow(max(dot(n, h), 0.0), 32.0) * 0.06) * top_glint_mask;
    color += frame.sun_color.rgb * clearcoat * shadow_vis;

    // Fresnel sunlit rim derived from creature tint
    let normal_rim = clamp(base * 1.45 + vec3<f32>(0.04), vec3<f32>(0.0), vec3<f32>(1.05));
    let rim_color = select(
        select(normal_rim, vec3<f32>(1.0, 0.72, 0.24), is_heavy),
        vec3<f32>(0.22, 0.86, 1.0),
        is_liquid,
    );
    color += rim_color * fresnel * (0.52 + 0.42 * n_dot_l) * (0.45 + 0.55 * top_glint_mask);

    if is_liquid {
        // Extra bioluminescent inner radiance + shimmering water caustic for melted cobalt-cyan fluid
        let caustic = fbm2(in.world_pos.xy * 7.5 + vec2<f32>(frame.camera_pos.w * 0.9, 0.0));
        color += vec3<f32>(0.05, 0.42, 0.88) * (0.36 + 0.34 * pow(ndv, 1.4) + 0.25 * caustic);
    }

    // Minimal cute vertical oval eyes on the +Z front face in elastic emerald mode
    if in.params.y < 0.5 && !is_liquid && !is_heavy && in.local_normal.z > 0.35 {
        let facing = clamp(in.params.z, -1.0, 1.0);
        let center_x = facing * 0.16;
        let eye_y = 0.22;
        let eye_sep = 0.23;
        for (var side = -1; side <= 1; side = side + 2) {
            let ex = center_x + f32(side) * eye_sep;
            let d = vec2<f32>((in.local_pos.x - ex) / 0.11, (in.local_pos.y - eye_y) / 0.18);
            let r2 = dot(d, d);
            let eye_mask = 1.0 - smoothstep(0.70, 1.04, r2);
            let glint_d = vec2<f32>((in.local_pos.x - (ex - 0.028)) / 0.036, (in.local_pos.y - (eye_y + 0.055)) / 0.048);
            let glint = (1.0 - smoothstep(0.55, 1.0, dot(glint_d, glint_d))) * eye_mask;
            color = mix(color, vec3<f32>(0.008, 0.03, 0.012), eye_mask * 0.96);
            color += vec3<f32>(1.85, 1.85, 1.85) * glint;
        }
    }

    // Local point light tint on the glossy gel
    for (var i = 0; i < 4; i = i + 1) {
        let pr = frame.point_pos_rad[i];
        let ci = frame.point_col_int[i];
        if pr.w > 0.0 && ci.w > 0.0 {
            let to_light = pr.xyz - in.world_pos;
            let dist = length(to_light);
            if dist < pr.w {
                let atten = pow(1.0 - dist / pr.w, 2.0);
                let l_pt = to_light / max(dist, 0.001);
                let h_pt = normalize(v + l_pt);
                let spec_pt = pow(max(dot(n, h_pt), 0.0), 48.0) * 0.85;
                color += ci.rgb * (ci.w * atten * (0.28 + spec_pt));
            }
        }
    }

    let alpha = select(0.90, 0.84, is_liquid);
    return vec4<f32>(color, alpha);
}

// ---------------- Debug Lines in HDR Pass ----------------

struct LineIn {
    @location(0) position: vec3<f32>,
    @location(1) color: vec4<f32>,
};

struct LineOut {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn vs_diorama_line(in: LineIn) -> LineOut {
    var out: LineOut;
    out.position = frame.view_proj * vec4<f32>(in.position, 1.0);
    out.color = in.color;
    return out;
}

@fragment
fn fs_diorama_line(in: LineOut) -> @location(0) vec4<f32> {
    return in.color;
}

// ---------------- HDR Bloom & ACES Filmic Tone Mapping ----------------

@fragment
fn fs_bloom_extract(in: FullscreenOut) -> @location(0) vec4<f32> {
    let c = textureSample(post_tex_a, post_sampler, in.uv).rgb;
    let luma = dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
    let threshold = post.params.x;
    let knee = 0.35;
    let soft = clamp(luma - threshold + knee, 0.0, 2.0 * knee);
    let contrib = max(luma - threshold, (soft * soft) / (4.0 * knee + 1e-5)) / max(luma, 1e-4);
    return vec4<f32>(max(c * max(contrib, 0.0), vec3<f32>(0.0)), 1.0);
}

@fragment
fn fs_bloom_blur(in: FullscreenOut) -> @location(0) vec4<f32> {
    let step_uv = post.texel_and_dir.xy * post.texel_and_dir.zw * post.params.w;
    let weights = array<f32, 5>(0.227027, 0.1945946, 0.1216216, 0.054054, 0.016216);
    var acc = textureSample(post_tex_a, post_sampler, in.uv).rgb * weights[0];
    for (var i = 1; i < 5; i = i + 1) {
        let offset = step_uv * f32(i);
        acc += textureSample(post_tex_a, post_sampler, in.uv + offset).rgb * weights[i];
        acc += textureSample(post_tex_a, post_sampler, in.uv - offset).rgb * weights[i];
    }
    return vec4<f32>(acc, 1.0);
}

fn aces_filmic(x: vec3<f32>) -> vec3<f32> {
    let a = 2.51;
    let b = 0.03;
    let c = 2.43;
    let d = 0.59;
    let e = 0.14;
    return clamp((x * (a * x + b)) / (x * (c * x + d) + e), vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs_tonemap(in: FullscreenOut) -> @location(0) vec4<f32> {
    let scene_hdr = textureSample(post_tex_a, post_sampler, in.uv).rgb;
    let bloom = textureSample(post_tex_b, post_sampler, in.uv).rgb;
    var hdr = (scene_hdr + bloom * post.params.y) * post.params.z;

    // Gentle sunlit vignette for framing
    let centered = in.uv - vec2<f32>(0.5);
    let vignette = clamp(1.0 - dot(centered, centered) * 0.18, 0.86, 1.0);
    hdr *= vignette;

    return vec4<f32>(aces_filmic(hdr), 1.0);
}
