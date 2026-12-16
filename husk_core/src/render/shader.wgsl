struct SceneUniform {
    view_proj: mat4x4<f32>,
    model: mat4x4<f32>,
    normal_matrix: mat4x4<f32>,
    light_dir: vec4<f32>,
    light_color: vec4<f32>,
    // x, y, z: the emissive colour. w: how strong the normal map is (0 when the
    // material has none).
    emission_params: vec4<f32>,
    // How the base colour image is mapped: x, y tiling, z, w offset.
    texture_params: vec4<f32>,
    base_color: vec4<f32>,
    material: vec4<f32>,
    camera_pos: vec4<f32>,
};
@group(0) @binding(0)
var<uniform> scene: SceneUniform;

// The image on the object's base colour (a 1 by 1 white one when it has none).
@group(0) @binding(1)
var albedo_texture: texture_2d<f32>;
@group(0) @binding(2)
var albedo_sampler: sampler;
// The other maps of the material (a 1 by 1 white one when it has none): the normal
// map, roughness (read from the green channel), metalness (blue), ambient
// occlusion (red) and emissive. A picture packed the glTF way (roughness in green,
// metalness in blue) can be in both the roughness and the metalness slot.
@group(0) @binding(3)
var normal_texture: texture_2d<f32>;
@group(0) @binding(4)
var roughness_texture: texture_2d<f32>;
@group(0) @binding(5)
var metalness_texture: texture_2d<f32>;
@group(0) @binding(6)
var occlusion_texture: texture_2d<f32>;
@group(0) @binding(7)
var emissive_texture: texture_2d<f32>;
@group(1) @binding(0)
var<storage, read> bone_matrices: array<mat4x4<f32>>;

// The same bones as dual quaternions, for Preserve volume: for every bone a real
// quaternion, then a dual quaternion, each as (x, y, z, w).
@group(1) @binding(1)
var<storage, read> bone_dual_quats: array<vec4<f32>>;

struct GpuLight {
    position: vec4<f32>,
    direction: vec4<f32>,
    color: vec4<f32>,
};

struct LightsUniform {
    count: vec4<u32>,
    items: array<GpuLight, 8>,
};
@group(2) @binding(0)
var<uniform> lights: LightsUniform;

// The world: x is how strong the soft studio light on surfaces is, y how
// strong the studio reflections are.
@group(3) @binding(0)
var<uniform> world: vec4<f32>;

// Shadows. This is `ShadowUniform` of shadow.rs, field for field.
struct ShadowData {
    // The view-projection matrix of each sun's shadow map.
    sun_view_proj: array<mat4x4<f32>, 2>,
    // The six views (+X, -X, +Y, -Y, +Z, -Z) of each point light's shadow.
    point_view_proj: array<mat4x4<f32>, 12>,
    // For each light: x is its sun map plus 1 and y its point light map plus
    // 1, or 0 when it casts no shadow.
    light_slots: array<vec4<f32>, 8>,
    // x: how dark a shadow is, y: how soft its edge is (in pixels of the map),
    // z: the size of one pixel of a sun's map in scene units, w: 1 when there
    // are shadows.
    params: vec4<f32>,
    // x: 1 when the studio's key light casts the shadow, because the scene
    // has no lights of its own.
    studio: vec4<f32>,
};
@group(3) @binding(1)
var<uniform> shadow: ShadowData;
@group(3) @binding(2)
var sun_shadow_map: texture_depth_2d_array;
@group(3) @binding(3)
var point_shadow_map: texture_depth_2d_array;
@group(3) @binding(4)
var shadow_sampler: sampler_comparison;
struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) joint_indices: vec4<u32>,
    @location(3) weights: vec4<f32>,
    @location(4) uv: vec2<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_normal: vec3<f32>,
    @location(1) world_position: vec3<f32>,
    @location(2) bone_weight: f32,
    @location(3) uv: vec2<f32>,
};


struct DualQuatSkin {
    position: vec3<f32>,
    normal: vec3<f32>,
};

// Turns `v` by the unit quaternion `q`, held as (x, y, z, w).
fn quat_rotate(q: vec4<f32>, v: vec3<f32>) -> vec3<f32> {
    let t = 2.0 * cross(q.xyz, v);
    return v + q.w * t + cross(q.xyz, t);
}

// Dual quaternion skinning: the bones' dual quaternions are blended by weight
// instead of their matrices, so a bent or twisted limb keeps its thickness.
//
// Ported from Blender (SPDX-FileCopyrightText: 2001-2002 NaN Holding BV. All
// rights reserved., SPDX-License-Identifier: GPL-2.0-or-later): `add_weighted_dq_dq`,
// `normalize_dq` and `mul_v3m3_dq` in BLI math_rotation, and the rule of
// `armature_deform` that a vertex with a total weight under 0.0001 is not moved.
// The same blend is in dual_quat.rs, which has the tests.
fn dual_quat_skin(
    joints: vec4<u32>,
    weights: vec4<f32>,
    position: vec3<f32>,
    normal: vec3<f32>,
) -> DualQuatSkin {
    var real = vec4<f32>(0.0);
    var dual = vec4<f32>(0.0);
    var total = 0.0;
    for (var slot = 0u; slot < 4u; slot = slot + 1u) {
        let weight = weights[slot];
        if (weight <= 0.0) {
            continue;
        }
        let bone = joints[slot];
        var r = bone_dual_quats[bone * 2u];
        var d = bone_dual_quats[bone * 2u + 1u];
        // Turn a quaternion that points away from what is added so far round.
        if (dot(r, real) < 0.0) {
            r = -r;
            d = -d;
        }
        real = real + r * weight;
        dual = dual + d * weight;
        total = total + weight;
    }

    var skin: DualQuatSkin;
    skin.position = position;
    skin.normal = normal;
    let length_squared = dot(real, real);
    if (total < 0.0001 || length_squared < 1e-12) {
        return skin;
    }
    let rotation = real / sqrt(length_squared);
    let translation = 2.0
        * (dual.xyz * real.w - real.xyz * dual.w - cross(dual.xyz, real.xyz))
        / length_squared;
    skin.position = quat_rotate(rotation, position) + translation;
    skin.normal = quat_rotate(rotation, normal);
    return skin;
}

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;

    let skin_matrix =
        bone_matrices[in.joint_indices.x] * in.weights.x +
        bone_matrices[in.joint_indices.y] * in.weights.y +
        bone_matrices[in.joint_indices.z] * in.weights.z +
        bone_matrices[in.joint_indices.w] * in.weights.w;

    var skinned_position = skin_matrix * vec4<f32>(in.position, 1.0);
        var skinned_normal = skin_matrix * vec4<f32>(in.normal, 0.0);

    // With Preserve volume on, the bones' dual quaternions are blended instead
    // of their matrices.
    if (scene.material.w > 0.5) {
        let skin = dual_quat_skin(in.joint_indices, in.weights, in.position, in.normal);
        skinned_position = vec4<f32>(skin.position, 1.0);
        skinned_normal = vec4<f32>(skin.normal, 0.0);
    }

out.clip_position = scene.view_proj * scene.model * skinned_position;
    out.world_normal = (scene.normal_matrix * skinned_normal).xyz;
    out.world_position = (scene.model * skinned_position).xyz;
    out.uv = in.uv;
    // How much of the bone being shown (if any) moves this vertex: the sum of
    // the weights of the slots that name that bone.
    let shown = max(i32(round(scene.material.z)) - 1, 0);
    let named = in.joint_indices == vec4<u32>(u32(shown));
    out.bone_weight = dot(select(vec4<f32>(0.0), vec4<f32>(1.0), named), in.weights);
    return out;
}


const PI: f32 = 3.14159265;

// How much of the microscopic surface faces the halfway direction: tight
// for smooth surfaces, broad for rough ones (the GGX curve).
fn distribution_ggx(n_dot_h: f32, a: f32) -> f32 {
    let a2 = a * a;
    let d = n_dot_h * n_dot_h * (a2 - 1.0) + 1.0;
    return a2 / (PI * d * d);
}

// How much the surface's own bumps block the light (Smith with Schlick).
fn geometry_schlick(n_dot_x: f32, k: f32) -> f32 {
    return n_dot_x / (n_dot_x * (1.0 - k) + k);
}

// How much light a surface reflects instead of scattering: little head-on
// for non-metals, almost all of it at grazing angles.
fn fresnel_schlick(cos_theta: f32, f0: vec3<f32>) -> vec3<f32> {
    return f0 + (vec3<f32>(1.0) - f0) * pow(1.0 - cos_theta, 5.0);
}

// How much light a surface reflects when lit from all around, as a scale and a
// bias: the reflection is f0 * scale + 1.0 * bias. Blender reads the two
// numbers from a table made ahead of time; Husk has no such table, so this is
// Brian Karis's fit of the same two numbers (EnvBRDFApprox, "Physically Based
// Shading on Mobile", Epic Games, 2014).
fn env_brdf_approx(n_dot_v: f32, roughness: f32) -> vec2<f32> {
    let c0 = vec4<f32>(-1.0, -0.0275, -0.572, 0.022);
    let c1 = vec4<f32>(1.0, 0.0425, 1.04, -0.04);
    let r = roughness * c0 + c1;
    let a004 = min(r.x * r.x, exp2(-9.28 * n_dot_v)) * r.x + r.y;
    return vec2<f32>(-1.0 * 1.04, 1.04) * a004 + r.zw;
}

// The light that bounces more than once between the bumps of a rough surface,
// added back as one factor.
//
// Ported from Blender (SPDX-FileCopyrightText: 2022-2023 Blender Authors,
// SPDX-License-Identifier: GPL-2.0-or-later): `F_brdf_multi_scatter` in the
// EEVEE nodetree library, with f90 = 1. The `max` keeps the fit from giving a
// negative Ems; it is not in Blender.
fn multi_scatter_gain(f0: vec3<f32>, n_dot_v: f32, roughness: f32) -> vec3<f32> {
    let lut = env_brdf_approx(n_dot_v, roughness);
    let ems = max(1.0 - (lut.x + lut.y), 0.0);
    let f_avg = f0 + (vec3<f32>(1.0) - f0) / 21.0;
    return vec3<f32>(1.0) / (vec3<f32>(1.0) - ems * f_avg);
}

// What fraction of the studio light a surface reflects towards the viewer.
// Ported from Blender: `F_brdf_multi_scatter` (see above).
fn env_reflectance(f0: vec3<f32>, n_dot_v: f32, roughness: f32) -> vec3<f32> {
    let lut = env_brdf_approx(n_dot_v, roughness);
    return (f0 * lut.x + vec3<f32>(lut.y)) * multi_scatter_gain(f0, n_dot_v, roughness);
}

// One soft light panel as seen in a direction: 1 inside it, 0 outside, with
// a soft edge.
fn softbox(dir: vec3<f32>, centre: vec3<f32>, size: f32, softness: f32) -> f32 {
    let c = dot(dir, normalize(centre));
    let edge = cos(size);
    return smoothstep(edge - softness, edge + softness, c);
}

// A made-up photo studio to reflect: a soft sky above, a dark floor below,
// a key light panel and a rim light panel. Rougher surfaces see the panels
// as wider, dimmer glows.
fn studio_environment(dir: vec3<f32>, roughness: f32) -> vec3<f32> {
    let horizon = vec3<f32>(0.62, 0.64, 0.68);
    let zenith = vec3<f32>(0.95, 0.97, 1.0);
    let ground = vec3<f32>(0.42, 0.42, 0.44);
    var colour = mix(horizon, zenith, smoothstep(0.0, 0.9, dir.y));
    colour = mix(colour, ground, smoothstep(-0.15, 0.6, -dir.y));

    let softness = mix(0.08, 0.6, roughness * roughness);
    let dimming = 1.0 / (1.0 + 5.0 * softness);
    colour += softbox(dir, vec3<f32>(-0.55, 0.7, 0.45), 0.32, softness)
        * 3.0 * dimming * vec3<f32>(1.0, 0.98, 0.95);
    colour += softbox(dir, vec3<f32>(0.75, 0.35, -0.6), 0.25, softness)
        * 2.0 * dimming * vec3<f32>(0.85, 0.92, 1.0);
    return colour;
}

// What one light does to the surface: a soft diffuse part (rougher
// surfaces soften the edge of the shading) and a highlight. `l` points
// from the surface towards the light, `radiance` is the light's colour
// times its strength where it arrives.
fn direct_light(
    n: vec3<f32>,
    v: vec3<f32>,
    l: vec3<f32>,
    radiance: vec3<f32>,
    albedo: vec3<f32>,
    roughness: f32,
    metalness: f32,
    f0: vec3<f32>,
) -> vec3<f32> {
    let h = normalize(l + v);
    let n_dot_v = max(dot(n, v), 0.0001);
    let n_dot_l = max(dot(n, l), 0.0);
    let n_dot_h = max(dot(n, h), 0.0);
    let v_dot_h = max(dot(v, h), 0.0);

    let fresnel = fresnel_schlick(v_dot_h, f0);

    let wrap = roughness * 0.5;
    let wrapped = max((dot(n, l) + wrap) / (1.0 + wrap), 0.0);
    let k_diffuse = (vec3<f32>(1.0) - fresnel) * (1.0 - metalness);
    let diffuse_direct = albedo * k_diffuse * wrapped * radiance;

    let a = roughness * roughness;
    let k = (roughness + 1.0) * (roughness + 1.0) / 8.0;
    let geometry = geometry_schlick(n_dot_v, k) * geometry_schlick(n_dot_l, k);
    let specular_direct = distribution_ggx(n_dot_h, a) * geometry * fresnel * PI
        / (4.0 * n_dot_v) * radiance * multi_scatter_gain(f0, n_dot_v, roughness);
    return diffuse_direct + specular_direct;
}

// Squeezes bright values towards 1 instead of cutting them off, so
// several lights add up without turning flat white. Everything below the
// knee is left exactly as it was.
fn soft_clip(c: vec3<f32>) -> vec3<f32> {
    let knee = 0.8;
    let over = max(c - vec3<f32>(knee), vec3<f32>(0.0));
    let shoulder = vec3<f32>(knee)
        + (1.0 - knee) * (vec3<f32>(1.0) - exp(-over / (1.0 - knee)));
    return select(shoulder, c, c <= vec3<f32>(knee));
}

// The weight colour ramp: blue at 0, then cyan, green, yellow, and red at 1.
//
// Ported from Blender (SPDX-FileCopyrightText: 2001-2002 NaN Holding BV. All
// rights reserved., SPDX-License-Identifier: GPL-2.0-or-later):
// `BKE_defvert_weight_to_rgb` in deform.cc, the ramp the weight paint overlay
// uses by default.
fn weight_to_rgb(weight: f32) -> vec3<f32> {
    let blend = weight / 2.0 + 0.5;
    if (weight <= 0.25) {
        return vec3<f32>(0.0, blend * weight * 4.0, blend);
    }
    if (weight <= 0.5) {
        return vec3<f32>(0.0, blend, blend * (1.0 - (weight - 0.25) * 4.0));
    }
    if (weight <= 0.75) {
        return vec3<f32>(blend * (weight - 0.5) * 4.0, blend, 0.0);
    }
    return vec3<f32>(blend, blend * (1.0 - (weight - 0.75) * 4.0), 0.0);
}

// The standard sRGB curve. A colour picked in the colour boxes is an sRGB
// colour; lighting is worked out in linear light and converted back for the
// screen.
fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let low = c / 12.92;
    let high = pow((c + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return select(high, low, c <= vec3<f32>(0.04045));
}

// How close to a point light a shadow can start. The same number as
// POINT_NEAR in shadow.rs.
const POINT_NEAR: f32 = 0.05;

// Where the studio's main panel is (see `studio_environment`): a scene with
// no lights of its own is shadowed from there.
const STUDIO_KEY: vec3<f32> = vec3<f32>(-0.55, 0.7, 0.45);

// How much of a sun's light reaches `position`: 1 when nothing is in the way,
// 0 in its shadow, and in between along the soft edge. `to_light` points from
// the surface towards the sun.
fn sun_light_reaching(
    slot: u32,
    position: vec3<f32>,
    normal: vec3<f32>,
    to_light: vec3<f32>,
) -> f32 {
    // The point is moved off the surface along its normal, further when the
    // surface turns away from the light, so a surface does not shadow itself.
    let n_dot_l = clamp(dot(normal, to_light), 0.0, 1.0);
    let slope = sqrt(max(1.0 - n_dot_l * n_dot_l, 0.0));
    let shifted = position + normal * shadow.params.z * (1.5 + 2.0 * slope);
    let clip = shadow.sun_view_proj[slot] * vec4<f32>(shifted, 1.0);
    let uv = vec2<f32>(clip.x * 0.5 + 0.5, 0.5 - clip.y * 0.5);
    // Outside the map nothing is known to be in the way.
    if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0 || clip.z > 1.0) {
        return 1.0;
    }
    let depth = clip.z - 0.001;
    let texel_uv = shadow.params.y / vec2<f32>(textureDimensions(sun_shadow_map));
    var lit = 0.0;
    for (var y = -1; y <= 1; y = y + 1) {
        for (var x = -1; x <= 1; x = x + 1) {
            let at = uv + vec2<f32>(f32(x), f32(y)) * texel_uv;
            lit = lit + textureSampleCompareLevel(sun_shadow_map, shadow_sampler, at, slot, depth);
        }
    }
    return lit / 9.0;
}

// The same for a point light: the view that sees the point is the one whose
// axis the direction from the light goes along most (the choice
// `face_for_direction` of shadow.rs makes, with the same tie rule).
fn point_light_reaching(
    slot: u32,
    position: vec3<f32>,
    normal: vec3<f32>,
    light_position: vec3<f32>,
) -> f32 {
    let to_light = light_position - position;
    let dist = max(length(to_light), 0.01);
    let n_dot_l = clamp(dot(normal, to_light / dist), 0.0, 1.0);
    let slope = sqrt(max(1.0 - n_dot_l * n_dot_l, 0.0));
    // One pixel of a view, in scene units, at this distance.
    let texel = 2.0 * dist / f32(textureDimensions(point_shadow_map).x);
    let shifted = position + normal * texel * (1.5 + 2.0 * slope);
    let from_light = shifted - light_position;
    let a = abs(from_light);
    var face = 4u;
    if (a.x >= a.y && a.x >= a.z) {
        face = select(1u, 0u, from_light.x >= 0.0);
    } else if (a.y >= a.z) {
        face = select(3u, 2u, from_light.y >= 0.0);
    } else {
        face = select(5u, 4u, from_light.z >= 0.0);
    }
    let layer = slot * 6u + face;
    let clip = shadow.point_view_proj[layer] * vec4<f32>(shifted, 1.0);
    if (clip.w <= 0.0) {
        return 1.0;
    }
    let ndc = clip.xyz / clip.w;
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0 || ndc.z > 1.0) {
        return 1.0;
    }
    // Depth in a perspective view changes by about POINT_NEAR over the
    // distance squared for every unit of distance.
    let depth = ndc.z - texel * 2.0 * POINT_NEAR / (dist * dist);
    let texel_uv = shadow.params.y / f32(textureDimensions(point_shadow_map).x);
    var lit = 0.0;
    for (var y = -1; y <= 1; y = y + 1) {
        for (var x = -1; x <= 1; x = x + 1) {
            let at = uv + vec2<f32>(f32(x), f32(y)) * texel_uv;
            lit = lit + textureSampleCompareLevel(point_shadow_map, shadow_sampler, at, layer, depth);
        }
    }
    return lit / 9.0;
}

// How much of light number `index` of the lights list reaches `position`
// (see the two functions above). A light that casts no shadow always does.
fn light_reaching(
    index: u32,
    position: vec3<f32>,
    normal: vec3<f32>,
    to_light: vec3<f32>,
    light_position: vec3<f32>,
) -> f32 {
    if (shadow.params.w < 0.5) {
        return 1.0;
    }
    let slots = shadow.light_slots[index];
    if (slots.x > 0.5) {
        return sun_light_reaching(u32(slots.x) - 1u, position, normal, to_light);
    }
    if (slots.y > 0.5) {
        return point_light_reaching(u32(slots.y) - 1u, position, normal, light_position);
    }
    return 1.0;
}

// What a light's strength is multiplied by at `position`: 1 in the light, and
// 1 minus the darkness of the shadows in its shadow.
fn shadow_visibility(
    index: u32,
    position: vec3<f32>,
    normal: vec3<f32>,
    to_light: vec3<f32>,
    light_position: vec3<f32>,
) -> f32 {
    let reaching = light_reaching(index, position, normal, to_light, light_position);
    return 1.0 - shadow.params.x * (1.0 - reaching);
}

// The same for the light that stands in when the scene has none: it is
// shadowed from the studio's key light.
fn studio_shadow_visibility(position: vec3<f32>, normal: vec3<f32>) -> f32 {
    if (shadow.params.w < 0.5 || shadow.studio.x < 0.5) {
        return 1.0;
    }
    let reaching = sun_light_reaching(0u, position, normal, normalize(STUDIO_KEY));
    return 1.0 - shadow.params.x * (1.0 - reaching);
}

// How much of its own look a surface keeps at `position` once the shadows
// are counted: 1 in the light, and 1 minus the darkness in a full shadow. Each
// light counts by its strength, and by how squarely it faces the surface, so a
// surface turned away from a light takes no shadow from it. This is the same
// dimming the ground gets (see `fs_ground`), so a shadow looks the same on the
// ground and on an object.
fn surface_shade(position: vec3<f32>, normal: vec3<f32>) -> f32 {
    if (shadow.params.w < 0.5) {
        return 1.0;
    }
    var shadowed = 0.0;
    var total_weight = 0.0;
    if (lights.count.x == 0u) {
        total_weight = 1.0;
        if (shadow.studio.x > 0.5) {
            let l = normalize(STUDIO_KEY);
            let facing = clamp(dot(normal, l) * 4.0, 0.0, 1.0);
            shadowed = (1.0 - sun_light_reaching(0u, position, normal, l)) * facing;
        }
    } else {
        for (var i = 0u; i < lights.count.x; i = i + 1u) {
            let light = lights.items[i];
            var l = normalize(-light.direction.xyz);
            var radiance = light.color.rgb;
            if (light.position.w > 0.5) {
                let to_light = light.position.xyz - position;
                let dist = max(length(to_light), 0.1);
                l = to_light / dist;
                radiance = radiance / (dist * dist);
            }
            let weight = max(radiance.r, max(radiance.g, radiance.b));
            let facing = clamp(dot(normal, l) * 4.0, 0.0, 1.0);
            let reaching = light_reaching(i, position, normal, l, light.position.xyz);
            shadowed = shadowed + weight * (1.0 - reaching) * facing;
            total_weight = total_weight + weight;
        }
    }
    if (total_weight <= 0.0) {
        return 1.0;
    }
    return 1.0 - shadow.params.x * (shadowed / total_weight);
}

struct ShadowOutput {
    @builtin(position) clip_position: vec4<f32>,
};

// The shadow pass: an object seen from a light, with the same pose as in
// `vs_main`. The instance number says which map's view to use: the suns'
// views come first, then the six views of each point light.
@vertex
fn vs_shadow(in: VertexInput, @builtin(instance_index) view_index: u32) -> ShadowOutput {
    let skin_matrix =
        bone_matrices[in.joint_indices.x] * in.weights.x +
        bone_matrices[in.joint_indices.y] * in.weights.y +
        bone_matrices[in.joint_indices.z] * in.weights.z +
        bone_matrices[in.joint_indices.w] * in.weights.w;
    var skinned_position = skin_matrix * vec4<f32>(in.position, 1.0);
    if (scene.material.w > 0.5) {
        let skin = dual_quat_skin(in.joint_indices, in.weights, in.position, in.normal);
        skinned_position = vec4<f32>(skin.position, 1.0);
    }
    var view_proj = shadow.sun_view_proj[0];
    if (view_index < 2u) {
        view_proj = shadow.sun_view_proj[view_index];
    } else {
        view_proj = shadow.point_view_proj[min(view_index - 2u, 11u)];
    }
    var out: ShadowOutput;
    out.clip_position = view_proj * scene.model * skinned_position;
    return out;
}

struct GroundOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_position: vec3<f32>,
};

// The ground that shows shadows: a big square at y = 0, drawn after the
// objects and before the grid.
@vertex
fn vs_ground(@builtin(vertex_index) index: u32) -> GroundOutput {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(1.0, -1.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, 1.0),
    );
    let corner = corners[index] * 400.0;
    let world_position = vec3<f32>(corner.x, 0.0, corner.y);
    var out: GroundOutput;
    out.clip_position = scene.view_proj * vec4<f32>(world_position, 1.0);
    out.world_position = world_position;
    return out;
}

// Black, as see-through as the ground is lit: where every light reaches it
// there is nothing to see, and in a full shadow it is as dark as the shadows
// are. Each light counts by how much light it gives the ground there.
@fragment
fn fs_ground(in: GroundOutput) -> @location(0) vec4<f32> {
    if (shadow.params.w < 0.5) {
        return vec4<f32>(0.0);
    }
    let up = vec3<f32>(0.0, 1.0, 0.0);
    var lit_weight = 0.0;
    var total_weight = 0.0;
    if (lights.count.x == 0u) {
        total_weight = 1.0;
        lit_weight = 1.0;
        if (shadow.studio.x > 0.5) {
            lit_weight = sun_light_reaching(0u, in.world_position, up, normalize(STUDIO_KEY));
        }
    } else {
        for (var i = 0u; i < lights.count.x; i = i + 1u) {
            let light = lights.items[i];
            var l = normalize(-light.direction.xyz);
            var radiance = light.color.rgb;
            if (light.position.w > 0.5) {
                let to_light = light.position.xyz - in.world_position;
                let dist = max(length(to_light), 0.1);
                l = to_light / dist;
                radiance = radiance / (dist * dist);
            }
            let weight = max(radiance.r, max(radiance.g, radiance.b)) * max(l.y, 0.0);
            let reaching = light_reaching(i, in.world_position, up, l, light.position.xyz);
            lit_weight = lit_weight + weight * reaching;
            total_weight = total_weight + weight;
        }
    }
    if (total_weight <= 0.0) {
        return vec4<f32>(0.0);
    }
    let visibility = lit_weight / total_weight;
    return vec4<f32>(0.0, 0.0, 0.0, shadow.params.x * (1.0 - visibility));
}

// The surface's normal with a normal map's bumps added.
//
// The tangent frame comes from how the position and the texture coordinates change
// from one pixel to the next (Christian Schuler, "Normal Mapping Without
// Precomputed Tangents", ShaderX5), so no tangents have to be stored. The map is
// combined the way Blender's `node_normal_map` does it: the colour becomes a
// direction (2 * colour - 1), the strength scales its x and y and pulls its z
// towards 1, and the result is x * T + y * B + z * N. glTF's normal maps point green
// up the picture, and v runs down it, so B is the other way from the v direction.
// Screen y runs down here (it runs up in GL), so both y derivatives are negated to
// get the same frame GL's formula gives.
fn perturb_normal(
    n: vec3<f32>,
    position: vec3<f32>,
    uv: vec2<f32>,
    map: vec3<f32>,
    strength: f32,
) -> vec3<f32> {
    let dp1 = dpdx(position);
    let dp2 = -dpdy(position);
    let duv1 = dpdx(uv);
    let duv2 = -dpdy(uv);
    let dp2perp = cross(dp2, n);
    let dp1perp = cross(n, dp1);
    let tangent = dp2perp * duv1.x + dp1perp * duv2.x;
    let bitangent = -(dp2perp * duv1.y + dp1perp * duv2.y);
    let size = max(dot(tangent, tangent), dot(bitangent, bitangent));
    if (size <= 1e-20 || strength <= 0.0) {
        return n;
    }
    let scale = inverseSqrt(size);
    var tex = map * 2.0 - vec3<f32>(1.0);
    tex = vec3<f32>(tex.xy * strength, mix(1.0, tex.z, clamp(strength, 0.0, 1.0)));
    return normalize(tex.x * tangent * scale + tex.y * bitangent * scale + tex.z * n);
}

fn linear_to_srgb(c: vec3<f32>) -> vec3<f32> {
    let held = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    let low = held * 12.92;
    let high = 1.055 * pow(held, vec3<f32>(1.0 / 2.4)) - vec3<f32>(0.055);
    return select(high, low, held <= vec3<f32>(0.0031308));
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    // The base colour image, sampled first and before any early return, because
    // sampling needs every pixel to take the same path.
    //
    // Ported from Blender (SPDX-FileCopyrightText: 2019-2023 Blender Authors,
    // SPDX-License-Identifier: GPL-2.0-or-later): the plain filtered lookup of
    // `node_tex_image_linear` (gpu_shader_material_tex_image.glsl), and the Point
    // mapping of `mapping_point` (gpu_shader_material_mapping.glsl) without its
    // rotation: coordinates * scale + location. The image is stored as sRGB, so
    // the GPU hands back linear light.
    let texel = textureSample(
        albedo_texture,
        albedo_sampler,
        in.uv * scene.texture_params.xy + scene.texture_params.zw,
    );
    let map_uv = in.uv * scene.texture_params.xy + scene.texture_params.zw;
    let normal_texel = textureSample(normal_texture, albedo_sampler, map_uv).xyz;
    let roughness_texel = textureSample(roughness_texture, albedo_sampler, map_uv);
    let metalness_texel = textureSample(metalness_texture, albedo_sampler, map_uv);
    let occlusion_texel = textureSample(occlusion_texture, albedo_sampler, map_uv);
    let emissive_texel = textureSample(emissive_texture, albedo_sampler, map_uv);
    var n = normalize(in.world_normal);
    // The normal with the normal map's bumps (worked out here, before any early
    // return, because the derivatives need every pixel to take the same path). The
    // weight view, the UV checker and the shadows keep the surface's own normal.
    let mapped_n = perturb_normal(n, in.world_position, map_uv, normal_texel, scene.emission_params.w);
    let v = normalize(scene.camera_pos.xyz - in.world_position);

    // The weight view: the weights of one bone as colours, shaded only enough
    // (a light from the camera) to show the shape of the surface. As in
    // Blender's weight overlay, the colour is never allowed to go fully black.
    if (scene.material.z > 0.5) {
        let shade = abs(dot(n, v)) * 0.9 + 0.1;
        let ramp = weight_to_rgb(clamp(in.bone_weight, 0.0, 1.0));
        return vec4<f32>(max(ramp, vec3<f32>(0.005)) * shade, 1.0);
    }

    // What shadows leave of the surface's look (see `surface_shade`).
    let shade_factor = surface_shade(in.world_position, n);

    // The UV checker (material.z is -1): a grid that follows the texture
    // coordinates, redder towards the right of the image and greener towards
    // the bottom, so a stretched, turned or mirrored unwrap shows at a glance.
    // It is shaded only enough to show the shape.
    if (scene.material.z < -0.5) {
        let cell = floor(in.uv * 8.0);
        let odd = abs(cell.x + cell.y - 2.0 * floor((cell.x + cell.y) * 0.5));
        let tint = vec3<f32>(clamp(in.uv.x, 0.0, 1.0), clamp(in.uv.y, 0.0, 1.0), 0.4);
        let shade = abs(dot(n, v)) * 0.6 + 0.4;
        return vec4<f32>(tint * (0.45 + 0.55 * odd) * shade * shade_factor, 1.0);
    }

    n = mapped_n;
    let albedo = srgb_to_linear(scene.base_color.rgb) * texel.rgb;
    let roughness = clamp(scene.material.x * roughness_texel.g, 0.05, 1.0);
    let metalness = clamp(scene.material.y * metalness_texel.b, 0.0, 1.0);
    let n_dot_v = max(dot(n, v), 0.0001);

    // Non-metals reflect about 4 percent head-on; metals reflect their colour.
    let f0 = mix(vec3<f32>(0.04), albedo, metalness);

    // With no lights in the scene, the light that follows the camera shines.
    // Once there are lights, they replace it.
    var direct = vec3<f32>(0.0);
    if (lights.count.x == 0u) {
        let l = normalize(-scene.light_dir.xyz);
        let studio_visibility = 1.0;
        direct = direct_light(n, v, l, scene.light_color.rgb, albedo, roughness, metalness, f0)
            * studio_visibility;
    } else {
        for (var i = 0u; i < lights.count.x; i = i + 1u) {
            let light = lights.items[i];
            var l = normalize(-light.direction.xyz);
            var radiance = light.color.rgb;
            // A point light shines from where it sits and fades with the
            // square of the distance (held above 0.1, as in the scene code).
            if (light.position.w > 0.5) {
                let to_light = light.position.xyz - in.world_position;
                let dist = max(length(to_light), 0.1);
                l = to_light / dist;
                radiance = radiance / (dist * dist);
            }
            let visibility = 1.0;
            direct = direct
                + direct_light(n, v, l, radiance, albedo, roughness, metalness, f0) * visibility;
        }
    }

    // The studio around the object: soft light on the surface, and its
    // reflection, which is what makes metal look like metal.
    let sky_amount = n.y * 0.5 + 0.5;
    let ambient_light = mix(vec3<f32>(0.20, 0.20, 0.22), vec3<f32>(0.55, 0.57, 0.62), sky_amount);
    let diffuse_ambient = albedo * (1.0 - metalness) * ambient_light * 0.6 * world.x
        * occlusion_texel.r;
    let reflected = reflect(-v, n);
        // A rough surface sees the studio around the way it faces more than the
    // mirror direction (the "dominant direction" from Frostbite, Lagarde and
    // de Rousiers, 2014).
    let smoothness = 1.0 - roughness;
    let reflect_blend = smoothness * (sqrt(smoothness) + roughness);
    let look_dir = normalize(mix(n, reflected, reflect_blend));
    let environment = studio_environment(look_dir, roughness);
    let f_environment = env_reflectance(f0, n_dot_v, roughness);
    let specular_ambient = environment * f_environment * world.y * occlusion_texel.r;

    let emissive = scene.emission_params.xyz * emissive_texel.rgb;
    let lit_color = soft_clip(direct + diffuse_ambient + specular_ambient + emissive);
    return vec4<f32>(linear_to_srgb(lit_color) * shade_factor, 1.0);
}