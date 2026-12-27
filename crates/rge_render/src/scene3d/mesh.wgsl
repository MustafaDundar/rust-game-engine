// Meshes in linear light. `tonemap.wgsl` stands in front of this.

struct Lamp {
    position_range: vec4<f32>,
    light_specular: vec4<f32>,
    direction_cos: vec4<f32>,
    // Distance exponent, then cone exponent (zero for an omni light).
    decay: vec4<f32>,
};

struct Frame {
    view_proj: mat4x4<f32>,
    view: mat4x4<f32>,
    // Position (w = 1) or direction toward an orthogonal camera (w = 0).
    camera: vec4<f32>,
    // The way from any surface to the sun, of length 1 (xyz).
    sun_toward: vec4<f32>,
    // Its light (rgb), and the strength of its reflection (w).
    sun_light: vec4<f32>,
    ambient: vec4<f32>,
    background: vec4<f32>,
    // x: seconds since the game started; y: 1 if all is unshaded; z: lamp count.
    params: vec4<f32>,
    // x: the number of the ToneMapper; y: exposure; z: 1 if colors are drawn
    // here, 0 if it is light, which becomes colors later.
    tonemap: vec4<f32>,
    tonemap_params: vec4<f32>,
    lamps: array<Lamp, 32>,
};

struct Material {
    albedo: vec4<f32>,
    // uv1_scale (xy) and uv1_offset (zw).
    uv_scale_offset: vec4<f32>,
    // x: bit 0: unshaded; bit 1: vertex colors count; bit 2: alpha counts;
    // bit 3: crisp pixels.
    flags: vec4<u32>,
    // Metallic, reflectance of a non-metal seen head on, roughness, normal scale.
    surface: vec4<f32>,
    emission: vec4<f32>,
};

@group(0) @binding(0) var<uniform> frame: Frame;
@group(1) @binding(0) var<uniform> material: Material;
@group(1) @binding(1) var albedo_tex: texture_2d<f32>;
@group(1) @binding(2) var albedo_samp: sampler;

struct Vertex {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec4<f32>,
    @location(2) uv: vec2<f32>,
    // sRGB.
    @location(3) color: vec4<f32>,
    // The rows of the instance's 3x4 matrix, from the mesh to the world.
    @location(4) row_x: vec4<f32>,
    @location(5) row_y: vec4<f32>,
    @location(6) row_z: vec4<f32>,
};

fn to_linear(c: vec3<f32>) -> vec3<f32> {
    return select(pow((c + 0.055) / 1.055, vec3(2.4)), c / 12.92, c <= vec3(0.04045));
}

// All that is seen goes through here. The target may keep any number, so light is
// never more than it can hold, and a surface never more than opaque.
fn finish(light: vec3<f32>, alpha: f32) -> vec4<f32> {
    // Even the largest exposure (1000) fits after this limit.
    let bounded = min(light, vec3(1e34));
    let seen = clamp(bounded * frame.tonemap.y, vec3(0.0), vec3(4096.0));
    let a = clamp(alpha, 0.0, 1.0);
    if frame.tonemap.z > 0.5 {
        return vec4(tonemap(seen, frame.tonemap.x, frame.tonemap_params), a);
    }
    return vec4(seen, a);
}

fn largest(v: vec3<f32>) -> f32 {
    return max(max(abs(v.x), abs(v.y)), abs(v.z));
}

@vertex
fn vs_mesh(v: Vertex) -> VsOut {
    let p = vec4(v.position, 1.0);
    let world = vec3(dot(v.row_x, p), dot(v.row_y, p), dot(v.row_z, p));
    // Normals stay at right angles to their surface also where the scale is not
    // the same in all directions: with the cofactors of the matrix, which need
    // no division, so that a scale of 0 works.
    var x = vec3(v.row_x.x, v.row_y.x, v.row_z.x);
    var y = vec3(v.row_x.y, v.row_y.y, v.row_z.y);
    var z = vec3(v.row_x.z, v.row_y.z, v.row_z.z);
    if MAPPED {
        // Keep the cofactors in range even for a very large or tiny mesh.
        let extent = max(max(largest(x), largest(y)), max(largest(z), 1e-37));
        x /= extent;
        y /= extent;
        z /= extent;
    }
    let x_y = cross(x, y);
    let normal = cross(y, z) * v.normal.x + cross(z, x) * v.normal.y + x_y * v.normal.z;

    return vertex_output(v, world, normal);
}

// Of length 1. Zero stays zero.
fn unit(v: vec3<f32>) -> vec3<f32> {
    return v * inverseSqrt(max(dot(v, v), 1e-37));
}

struct Surface {
    geometric: vec3<f32>,
    normal: vec3<f32>,
    eye: vec3<f32>,
    nv: f32,
    diffuse: vec3<f32>,
    f0: vec3<f32>,
    f90: f32,
    roughness: f32,
};

// Lazarov's approximation to the environment BRDF, with the same color
// everywhere in the sky. At full roughness it no longer depends on the view.
fn reflection(s: Surface, metal: f32) -> vec3<f32> {
    let r = s.roughness;
    if r == 1.0 {
        return max(0.4524 * s.f0 - 0.0024 * max(metal, s.f90), vec3(0.0));
    }
    let polish = 1.0 - r;
    let grazing = min(polish * polish, exp2(-9.28 * s.nv));
    let bias = 1.04 * (polish * grazing + 0.0425 - 0.0275 * r);
    let scale = 1.04 - 0.572 * r - bias;
    let offset = bias + 0.022 * r - 0.04;
    return max(s.f0 * scale + max(metal, s.f90) * offset, vec3(0.0));
}

// Godot scales light energy by pi, cancelling the 1/pi of both Lambert
// and the GGX distribution. The color already includes the energy here.
fn direct(s: Surface, toward: vec3<f32>, light: vec4<f32>, world: vec3<f32>, index: u32) -> vec3<f32> {
    let nl = saturate(dot(s.normal, toward));
    if nl <= 0.0 || (MAPPED && dot(s.geometric, toward) <= 0.0) {
        return vec3(0.0);
    }
    var response = s.diffuse;
    if light.w > 0.0 && s.roughness > 0.0 && any(s.f0 > vec3(0.0)) {
        // At full roughness pi*D is 1, and L.H is cos of half the
        // angle between light and eye. No need to find H itself.
        let nv = max(s.nv, 0.0001);
        var factor: f32;
        var lh: f32;
        if s.roughness == 1.0 {
            factor = 0.5 / (nl + nv);
            lh = sqrt(saturate(0.5 + 0.5 * dot(toward, s.eye)));
        } else {
            let halfway = unit(s.eye + toward);
            lh = saturate(dot(toward, halfway));
            let nh = saturate(dot(s.normal, halfway));
            // Keep the peak finite even for a nearly perfect mirror.
            let alpha = max(s.roughness * s.roughness, 0.0001);
            let a = alpha * nh;
            let k = alpha / max((1.0 - nh * nh) + a * a, alpha * alpha);
            let visibility = 0.5 / mix(2.0 * nl * nv, nl + nv, alpha);
            factor = k * k * visibility;
        }
        // Schlick Fresnel.
        let edge = 1.0 - lh;
        let square = edge * edge;
        let fresnel = mix(s.f0, vec3(s.f90), square * square * edge);
        response += fresnel * (factor * light.w);
    }
    // As the sun sets, a bump loses its light with the surface below it.
    var lambert = nl;
    if MAPPED {
        lambert = min(nl, 4.0 * dot(s.geometric, toward));
    }
    return light.rgb * lambert * response * visibility(index, world, s.geometric, toward);
}

fn from_lamp(s: Surface, world: vec3<f32>, lamp: Lamp, index: u32) -> vec3<f32> {
    let delta = lamp.position_range.xyz - world;
    let range = lamp.position_range.w;
    // Reject distant lights before squaring large coordinates.
    if any(abs(delta) >= vec3(range)) {
        return vec3(0.0);
    }
    let d = length(delta);
    if d >= range || d == 0.0 {
        return vec3(0.0);
    }
    let toward = delta / d;
    let fraction = d / range;
    let square = fraction * fraction;
    let fade = 1.0 - square * square;
    var weight = fade * fade;
    if lamp.decay.y > 0.0 {
        let cosine = dot(-toward, lamp.direction_cos.xyz);
        let limit = lamp.direction_cos.w;
        if cosine <= limit {
            return vec3(0.0);
        }
        let rim = max(0.0001, (1.0 - cosine) / (1.0 - limit));
        weight *= 1.0 - pow(rim, lamp.decay.y);
    }
    // d^(-decay) can exceed f32 even before it multiplies the energy.
    // Leave room for 1e9, then bound the result like the light of the sun.
    let exponent = -lamp.decay.x * log2(max(d, 0.0001));
    weight *= exp2(clamp(exponent, -126.0, 94.0));
    let light = min(lamp.light_specular.rgb * weight, vec3(1e9));
    return direct(s, toward, vec4(light, lamp.light_specular.w), world, index);
}

@fragment
fn fs_mesh(in: VsOut, @builtin(front_facing) is_front: bool) -> @location(0) vec4<f32> {
    let flags = material.flags.x;
    // With crisp pixels the one beside the picture, or beside its part of it,
    // would be a line along the edge. Smooth ones mix a bit of it in anyway. They
    // stay in the middle, or a floor would show where its two triangles meet.
    let uv = select(in.uv, in.inside.xy, (flags & 8u) != 0u);
    var albedo = textureSample(albedo_tex, albedo_samp, uv) * material.albedo;
    if (flags & 2u) != 0u {
        albedo *= in.color;
    }
    let alpha = select(1.0, albedo.a, (flags & 4u) != 0u);
    if (flags & 1u) != 0u || frame.params.y > 0.5 {
        return finish(albedo.rgb, alpha);
    }
    // The back of a triangle, seen where it is not culled, faces the other way.
    // Mirroring flips both the cofactor normal and the winding, so this also
    // lights the visible side of a mirrored instance.
    let n = unit(in.normal_z.xyz);
    let geometric = select(-n, n, is_front);
    let normal = normal_at(in, uv, geometric);
    let world = vec3(in.inside.zw, in.normal_z.w);
    let eye = unit(frame.camera.xyz - world * frame.camera.w);
    let metal = material.surface.x;
    let f0 = mix(vec3(material.surface.y), albedo.rgb, metal);
    let s = Surface(geometric, normal, eye, saturate(dot(normal, eye)), albedo.rgb * (1.0 - metal),
        f0, saturate(50.0 * f0.g), material.surface.z);
    var light = frame.ambient.rgb * (s.diffuse + reflection(s, metal));
    light += direct(s, frame.sun_toward.xyz, frame.sun_light, world, 0u);
    for (var i = 0u; i < u32(frame.params.z); i++) {
        light += from_lamp(s, world, frame.lamps[i], i + 1u);
    }
    // Glass blends the whole result, including highlights and emission.
    return finish(light + material.emission.rgb, alpha);
}

// One triangle that covers everything, as far away as can be.
@vertex
fn vs_background(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let corner = vec2(f32(i & 1u), f32(i >> 1u));
    return vec4(corner * 4.0 - 1.0, 1.0, 1.0);
}

@fragment
fn fs_background() -> @location(0) vec4<f32> {
    return finish(frame.background.rgb, 1.0);
}
