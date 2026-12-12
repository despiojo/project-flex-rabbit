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
    var sky = mix(frame.sky_bot.rgb, frame.sky_mid.rgb, smoothstep(0.0, 0.52, y));
    sky = mix(sky, frame.sky_top.rgb, smoothstep(0.45, 0.98, y));

    // Sun glow in upper-left background
    let sun_uv = vec2<f32>(0.20, 0.08);
    let d = length((in.uv - sun_uv) * vec2<f32>(1.45, 1.0));
    let sun_halo = exp(-d * 2.8) * 0.34;
    sky += vec3<f32>(1.0, 0.88, 0.60) * sun_halo;

    // Soft diagonal sunbeams streaming from upper-left ruins
    let beam_coord = in.uv.x * 0.85 + in.uv.y * 0.55;
    let time = frame.camera_pos.w;
    let b1 = pow(0.5 + 0.5 * sin(beam_coord * 21.0 + time * 0.12), 3.0);
    let b2 = pow(0.5 + 0.5 * sin(beam_coord * 37.0 - 1.4), 4.0);
    let shaft_mask = smoothstep(0.95, 0.12, in.uv.y) * smoothstep(0.95, 0.05, in.uv.x);
    let rays = (b1 * 0.65 + b2 * 0.35) * shaft_mask * 0.18;
    sky += vec3<f32>(1.0, 0.90, 0.65) * rays;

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

fn stone_masonry_sample(
    world_pos: vec3<f32>,
    local_pos: vec3<f32>,
    extents: vec3<f32>,
    n: vec3<f32>,
    base_tint: vec3<f32>,
    allow_frieze: bool,
    moss_strength: f32,
) -> array<vec4<f32>, 2> {
    // Result[0]: rgb = albedo, a = roughness; Result[1]: x = metallic, y = ao, zw = unused
    let an = abs(n);
    var p = world_pos.xy;
    if an.y > an.x && an.y > an.z {
        p = world_pos.xz + vec2<f32>(0.0, world_pos.y * 0.25);
    } else if an.x > an.z {
        p = world_pos.zy;
    }

    let grain = fbm2(p * 3.6);
    let fine = fbm2(p * 14.0);

    // Ashlar block courses in world metres
    let row_h = 0.34;
    let col_w = 0.72;
    let row = floor(p.y / row_h);
    let stagger = (row - floor(row * 0.5) * 2.0) * 0.5;
    let u = p.x / col_w + stagger;
    let v = p.y / row_h;
    let cell_id = vec2<f32>(floor(u), row);
    let cell_f = fract(vec2<f32>(u, v));

    let edge_x = min(cell_f.x, 1.0 - cell_f.x) * col_w;
    let edge_y = min(cell_f.y, 1.0 - cell_f.y) * row_h;
    let mortar = 1.0 - smoothstep(0.015, 0.042, min(edge_x, edge_y));

    let block_var = hash21(cell_id) * 0.18 - 0.09;
    var albedo = base_tint * (0.90 + block_var + (grain - 0.5) * 0.16 + (fine - 0.5) * 0.08);

    // Darken mortar crevices
    albedo = mix(albedo, base_tint * 0.36, mortar * 0.85);
    var ao = 1.0 - mortar * 0.52;
    var roughness = clamp(0.80 + (fine - 0.5) * 0.16 + mortar * 0.15, 0.45, 0.98);

    // Carved lower stone frieze trim on elevated slabs
    let metre_pos = local_pos * extents;
    let half_ext = extents * 0.5;
    if allow_frieze && extents.y < 1.2 && n.z > 0.5 && metre_pos.y < -half_ext.y * 0.12 {
        let band = smoothstep(-half_ext.y * 0.10, -half_ext.y * 0.30, metre_pos.y);
        let glyph = smoothstep(0.30, 0.55, abs(fract(world_pos.x * 2.2) - 0.5) * 2.0);
        albedo = mix(albedo, albedo * (0.64 + 0.22 * glyph), band * 0.65);
        ao *= mix(1.0, 0.82 + 0.18 * glyph, band);
    }

    // Subtle world-space chamfer wear highlight along edges of stone slabs
    let d_edge = min(half_ext.x - abs(metre_pos.x), half_ext.y - abs(metre_pos.y));
    let edge_wear = 1.0 - smoothstep(0.01, 0.075, d_edge);
    albedo += base_tint * edge_wear * 0.14;

    // Lush moss blanket along upward surfaces & top edges
    let top_mask = smoothstep(0.45, 0.86, n.y);
    let overhang_moss = smoothstep(half_ext.y - 0.13, half_ext.y - 0.01, metre_pos.y)
        * step(0.4, fbm2(world_pos.xz * 2.2 + vec2<f32>(3.1, 7.4)));
    let moss_noise = fbm2(world_pos.xz * 2.6 + vec2<f32>(1.7, 5.2));
    let moss = clamp(
        (top_mask * smoothstep(0.32, 0.68, moss_noise) + overhang_moss * 0.72) * moss_strength,
        0.0,
        1.0,
    );
    let moss_col = mix(vec3<f32>(0.04, 0.13, 0.02), vec3<f32>(0.11, 0.25, 0.03), fine);
    albedo = mix(albedo, moss_col, moss);
    roughness = mix(roughness, 0.92, moss);

    return array<vec4<f32>, 2>(
        vec4<f32>(albedo, roughness),
        vec4<f32>(0.02, ao, 0.0, 0.0),
    );
}

@fragment
fn fs_diorama(in: DioramaOut) -> @location(0) vec4<f32> {
    let n = normalize(in.world_normal);
    let v = normalize(frame.camera_pos.xyz - in.world_pos);
    let mat_id = u32(round(in.extents_mat.w));
    let extents = in.extents_mat.xyz;
    let time = frame.camera_pos.w;

    var albedo = in.color.rgb;
    var roughness = 0.65;
    var metallic = 0.05;
    var ao = 1.0;
    var emissive = vec3<f32>(0.0);

    if mat_id == 0u {
        // Wooden crate with diagonal cross-plank + riveted iron corner frame
        let metre_pos = in.local_pos * extents;
        let half_ext = extents * 0.5;
        let an = abs(n);
        var uv_m = metre_pos.xy;
        var span = half_ext.xy;
        if an.x > an.z && an.x > an.y {
            uv_m = metre_pos.zy;
            span = half_ext.zy;
        } else if an.y > an.z {
            uv_m = metre_pos.xz;
            span = half_ext.xz;
        }

        let rim = min(0.20, min(span.x, span.y) * 0.28);
        let dx = span.x - abs(uv_m.x);
        let dy = span.y - abs(uv_m.y);
        let in_frame = dx < rim || dy < rim;
        let corner = dx < rim * 1.45 && dy < rim * 1.45;

        // Diagonal wooden brace across inner panel
        let diag = abs((uv_m.x / max(span.x, 0.01)) - (uv_m.y / max(span.y, 0.01)));
        let is_brace = diag < 0.22;

        let grain = fbm2(vec2<f32>(uv_m.x * 3.0, uv_m.y * 18.0));
        let plank_seam = 1.0 - smoothstep(0.008, 0.022, abs(fract(uv_m.y * 2.5) - 0.5) * 0.4);
        var wood = mix(vec3<f32>(0.29, 0.16, 0.08), vec3<f32>(0.44, 0.26, 0.13), grain);
        if is_brace {
            wood *= 0.88;
        }
        wood *= (1.0 - plank_seam * 0.45);

        let iron_noise = fbm2(uv_m * 16.0);
        let iron = mix(vec3<f32>(0.16, 0.20, 0.26), vec3<f32>(0.26, 0.31, 0.38), iron_noise);
        let iron_mask = select(0.0, 1.0, in_frame || corner);

        albedo = mix(wood, iron, iron_mask);
        metallic = mix(0.0, 0.84, iron_mask);
        roughness = mix(0.76, 0.34, iron_mask);
        ao = mix(1.0 - plank_seam * 0.30, 0.92, iron_mask);
    } else if mat_id == 1u || mat_id == 2u {
        // StoneFloor (1) or StonePlatform (2)
        let base_tint = select(vec3<f32>(0.22, 0.19, 0.15), vec3<f32>(0.28, 0.24, 0.19), mat_id == 2u);
        let moss_strength = select(0.78, 0.90, mat_id == 2u);
        let s = stone_masonry_sample(
            in.world_pos,
            in.local_pos,
            extents,
            n,
            base_tint,
            mat_id == 2u,
            moss_strength,
        );
        albedo = s[0].rgb;
        roughness = s[0].a;
        metallic = s[1].x;
        ao = s[1].y;
    } else if mat_id == 3u {
        // BouncePad: aged hammered copper/brass + warm amber spring glow
        let grain = fbm2(in.world_pos.xz * 12.0);
        albedo = mix(vec3<f32>(0.58, 0.30, 0.12), vec3<f32>(0.80, 0.45, 0.18), grain);
        metallic = 0.86;
        roughness = 0.28;
        let pulse = 0.75 + 0.25 * sin(time * 4.0);
        let top_glow = smoothstep(0.4, 0.85, n.y);
        emissive = vec3<f32>(1.0, 0.42, 0.08) * top_glow * 0.85 * pulse;
    } else if mat_id == 4u {
        // Grate: brushed forged slate-cyan steel with glowing cyan edge highlight
        let brush = fbm2(vec2<f32>(in.world_pos.x * 24.0, in.world_pos.y * 6.0));
        albedo = mix(vec3<f32>(0.22, 0.36, 0.46), vec3<f32>(0.36, 0.58, 0.70), brush);
        metallic = 0.84;
        roughness = 0.28;
        let fresnel = pow(clamp(1.0 - max(dot(n, v), 0.0), 0.0, 1.0), 2.5);
        emissive = vec3<f32>(0.12, 0.65, 0.92) * (0.10 + 0.35 * fresnel);
    } else if mat_id == 5u {
        // PickupOrb: radiant crystalline core / energy sphere
        let ndv = max(dot(n, v), 0.0);
        let rim = pow(1.0 - ndv, 2.2);
        let pulse = 0.88 + 0.12 * sin(time * 3.6);
        albedo = in.color.rgb;
        metallic = 0.1;
        roughness = 0.12;
        emissive = in.color.rgb * (in.params.x * (0.75 + 1.15 * pow(ndv, 1.6) + 0.9 * rim)) * pulse;
    } else if mat_id == 6u {
        // GoalFrame: carved stone shrine with warm gold-brass inlay
        let trim = smoothstep(0.28, 0.42, abs(in.local_pos.x));
        let s = stone_masonry_sample(
            in.world_pos,
            in.local_pos,
            extents,
            n,
            vec3<f32>(0.42, 0.38, 0.32),
            false,
            0.35,
        );
        let brass = vec3<f32>(0.76, 0.56, 0.24);
        albedo = mix(s[0].rgb, brass, trim * 0.45);
        roughness = mix(s[0].a, 0.30, trim * 0.45);
        metallic = mix(s[1].x, 0.82, trim * 0.45);
        ao = s[1].y;
    } else if mat_id == 7u {
        // GoalCore: shimmering emerald energy portal
        let ndv = max(dot(n, v), 0.0);
        let wave = 0.5 + 0.5 * sin(in.world_pos.y * 9.5 - time * 3.5 + in.world_pos.x * 4.0);
        let wisp = fbm2(vec2<f32>(in.world_pos.x * 4.0, in.world_pos.y * 3.0 - time * 1.4));
        albedo = vec3<f32>(0.05, 0.85, 0.36);
        metallic = 0.0;
        roughness = 0.15;
        let beam = 0.60 + 0.45 * wave * wisp + 0.45 * pow(ndv, 1.3);
        emissive = mix(vec3<f32>(0.03, 0.82, 0.32), vec3<f32>(0.24, 1.0, 0.54), wave * wisp)
            * (in.params.x * beam);
    } else if mat_id == 8u {
        // RuinStone backdrop masonry
        let s = stone_masonry_sample(
            in.world_pos,
            in.local_pos,
            extents,
            n,
            in.color.rgb * 0.32,
            false,
            0.55,
        );
        albedo = s[0].rgb;
        roughness = s[0].a;
        metallic = s[1].x;
        ao = s[1].y;
    } else if mat_id == 9u {
        // RuinBrass backdrop pipes & collars
        let grain = fbm2(in.world_pos.xy * 8.0);
        albedo = mix(in.color.rgb * 0.34, in.color.rgb * 0.56, grain);
        metallic = 0.84;
        roughness = 0.34;
    } else {
        // Foliage moss & fern tufts
        let leaf = fbm2(in.world_pos.xy * 11.0);
        albedo = mix(vec3<f32>(0.04, 0.13, 0.02), vec3<f32>(0.12, 0.27, 0.04), leaf);
        metallic = 0.0;
        roughness = 0.86;
    }

    let l_sun = normalize(-frame.sun_dir.xyz);
    let shadow_vis = sample_shadow_pcf(in.world_pos, n);
    let sun_lit = eval_pbr_light(n, v, l_sun, frame.sun_color.rgb, albedo, metallic, roughness) * shadow_vis;

    // Hemisphere ambient (sunlit golden sky above, cool forest bounce below)
    let hemi_t = clamp(n.y * 0.5 + 0.5, 0.0, 1.0);
    let ambient_col = mix(frame.hemi_ground.rgb, frame.hemi_sky.rgb, hemi_t);
    let ambient = ambient_col * albedo * (1.0 - metallic * 0.45) * ao;

    // Gentle back-rim fill so foreground stone/crates separate cleanly from ruins
    let rim = pow(clamp(1.0 - max(dot(n, v), 0.0), 0.0, 1.0), 3.2);
    let rim_light = vec3<f32>(0.95, 0.86, 0.64) * rim * (0.08 + 0.10 * max(n.y, 0.0));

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

    var color = sun_lit + ambient + rim_light + local_lights + emissive;

    // Atmospheric depth fog for 2.5D background layers (zero fog on z ~ 0 playplane)
    let dist_behind = max(0.0, -in.world_pos.z - 1.6);
    let fog = clamp(1.0 - exp(-dist_behind * 0.085) + in.params.y * 0.15, 0.0, 0.82);
    let fog_color = mix(frame.sky_mid.rgb, frame.sky_top.rgb, clamp((in.world_pos.y + 1.0) / 8.0, 0.0, 1.0)) * frame.sun_color.w;
    color = mix(color, fog_color, fog * step(2.0, -in.world_pos.z));

    return vec4<f32>(color, 1.0);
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
    let n = normalize(in.world_normal);
    let v = normalize(frame.camera_pos.xyz - in.world_pos);
    let l_sun = normalize(-frame.sun_dir.xyz);
    let ndv = max(dot(n, v), 0.001);
    let fresnel = pow(1.0 - ndv, 3.0);

    let shadow_vis = mix(0.48, 1.0, sample_shadow_pcf(in.world_pos, n));
    let is_liquid = in.params.w > 0.5 && in.params.w < 1.5;
    let is_heavy = in.params.w >= 1.5;

    // Translucent gel subsurface shading: luminous warm inner core -> deeper saturated edge
    let base = in.color.rgb;
    let inner_glow = mix(base * 0.26, base * 1.20 + vec3<f32>(0.04, 0.10, 0.01), pow(ndv, 1.35));
    let n_dot_l = max(dot(n, l_sun), 0.0);
    let wrap_diffuse = clamp((dot(n, l_sun) + 0.55) / 1.55, 0.0, 1.0);

    var color = inner_glow * (frame.hemi_sky.rgb * 0.85 + frame.sun_color.rgb * wrap_diffuse * shadow_vis * 0.42);

    // Wet clearcoat specular highlight (crisp primary sun pill + soft secondary highlight)
    let h = normalize(v + l_sun);
    let clearcoat = pow(max(dot(n, h), 0.0), 135.0) * 2.2 + pow(max(dot(n, h), 0.0), 28.0) * 0.22;
    color += frame.sun_color.rgb * clearcoat * shadow_vis;

    // Fresnel sunlit/cyan rim glow
    let rim_color = select(vec3<f32>(0.42, 0.92, 0.30), vec3<f32>(0.25, 0.85, 1.0), is_liquid);
    color += rim_color * fresnel * (0.48 + 0.40 * n_dot_l);

    if is_liquid {
        // Extra bioluminescent inner radiance for melted cobalt-cyan fluid
        color += vec3<f32>(0.04, 0.36, 0.80) * (0.34 + 0.30 * pow(ndv, 1.5));
    }

    // Minimal cute vertical oval eyes on the +Z front face in elastic emerald mode
    if !is_liquid && !is_heavy && in.local_normal.z > 0.35 {
        let facing = clamp(in.params.z, -1.0, 1.0);
        let center_x = facing * 0.14;
        let eye_y = 0.24;
        let eye_sep = 0.22;
        for (var side = -1; side <= 1; side = side + 2) {
            let ex = center_x + f32(side) * eye_sep;
            let d = vec2<f32>((in.local_pos.x - ex) / 0.095, (in.local_pos.y - eye_y) / 0.16);
            let r2 = dot(d, d);
            let eye_mask = 1.0 - smoothstep(0.72, 1.05, r2);
            let glint_d = vec2<f32>((in.local_pos.x - (ex - 0.025)) / 0.032, (in.local_pos.y - (eye_y + 0.05)) / 0.042);
            let glint = (1.0 - smoothstep(0.6, 1.0, dot(glint_d, glint_d))) * eye_mask;
            color = mix(color, vec3<f32>(0.01, 0.04, 0.015), eye_mask * 0.95);
            color += vec3<f32>(1.6, 1.6, 1.6) * glint;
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
