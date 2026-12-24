// Meshes in 3D: a StandardMaterial3D lit by one sun and by light from all
// sides, and the background behind them. All colors are linear here; the target
// makes them sRGB. `tonemap.wgsl` stands in front of this.

struct Frame {
    view_proj: mat4x4<f32>,
    view: mat4x4<f32>,
    // Where the camera is (xyz).
    camera: vec4<f32>,
    // The way from any surface to the sun, of length 1 (xyz).
    sun_toward: vec4<f32>,
    // Its light (rgb), and 1 if there is one (w).
    sun_light: vec4<f32>,
    ambient: vec4<f32>,
    background: vec4<f32>,
    // x: seconds since the game started; y: 1 if everything is unshaded.
    params: vec4<f32>,
    // x: the number of the ToneMapper; y: exposure; z: 1 if colors are drawn
    // here, 0 if it is light, which becomes colors later.
    tonemap: vec4<f32>,
    tonemap_params: vec4<f32>,
};

struct Material {
    albedo: vec4<f32>,
    // uv1_scale (xy) and uv1_offset (zw).
    uv_scale_offset: vec4<f32>,
    // x: bit 0: unshaded; bit 1: vertex colors count; bit 2: alpha counts.
    flags: vec4<u32>,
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

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
    // -1 for an instance that is turned inside out, else 1.
    @location(3) @interpolate(flat, either) side: f32,
};

fn to_linear(c: vec3<f32>) -> vec3<f32> {
    return select(pow((c + 0.055) / 1.055, vec3(2.4)), c / 12.92, c <= vec3(0.04045));
}

// All that is seen goes through here. The target may keep any number, so light is
// never more than it can hold, and a surface never more than opaque.
fn finish(light: vec3<f32>, alpha: f32) -> vec4<f32> {
    let seen = clamp(light * frame.tonemap.y, vec3(0.0), vec3(4096.0));
    let a = clamp(alpha, 0.0, 1.0);
    if frame.tonemap.z > 0.5 {
        return vec4(tonemap(seen, frame.tonemap.x, frame.tonemap_params), a);
    }
    return vec4(seen, a);
}

@vertex
fn vs_mesh(v: Vertex) -> VsOut {
    let p = vec4(v.position, 1.0);
    let world = vec3(dot(v.row_x, p), dot(v.row_y, p), dot(v.row_z, p));
    // Normals stay at right angles to their surface also where the scale is not
    // the same in all directions: with the cofactors of the matrix, which need
    // no division, so that a scale of 0 works.
    let x = vec3(v.row_x.x, v.row_y.x, v.row_z.x);
    let y = vec3(v.row_x.y, v.row_y.y, v.row_z.y);
    let z = vec3(v.row_x.z, v.row_y.z, v.row_z.z);
    let x_y = cross(x, y);
    let side = select(1.0, -1.0, dot(z, x_y) < 0.0);
    let normal = cross(y, z) * v.normal.x + cross(z, x) * v.normal.y + x_y * v.normal.z;

    var out: VsOut;
    out.clip = frame.view_proj * vec4(world, 1.0);
    out.normal = normal * side;
    out.uv = v.uv * material.uv_scale_offset.xy + material.uv_scale_offset.zw;
    out.color = vec4(to_linear(v.color.rgb), v.color.a);
    out.side = side;
    return out;
}

@fragment
fn fs_mesh(in: VsOut, @builtin(front_facing) is_front: bool) -> @location(0) vec4<f32> {
    var albedo = textureSample(albedo_tex, albedo_samp, in.uv) * material.albedo;
    let flags = material.flags.x;
    if (flags & 2u) != 0u {
        albedo *= in.color;
    }
    let alpha = select(1.0, albedo.a, (flags & 4u) != 0u);
    if (flags & 1u) != 0u || frame.params.y > 0.5 {
        return finish(albedo.rgb, alpha);
    }
    // The length is 0 only where the scale leaves no surface.
    var normal = in.normal * inverseSqrt(max(dot(in.normal, in.normal), 1e-37));
    // The back of a triangle, seen where it is not culled.
    if is_front != (in.side > 0.0) {
        normal = -normal;
    }
    let sun = frame.sun_light.rgb * max(dot(normal, frame.sun_toward.xyz), 0.0);
    return finish(albedo.rgb * (frame.ambient.rgb + sun), alpha);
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
