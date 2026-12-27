struct View {
    matrix: mat4x4<f32>,
    depth: vec4<f32>,
};

@group(0) @binding(0) var<uniform> view: View;

struct Vertex {
    @location(0) position: vec3<f32>,
    @location(4) x: vec4<f32>,
    @location(5) y: vec4<f32>,
    @location(6) z: vec4<f32>,
};

fn project(v: Vertex) -> vec4<f32> {
    let p = vec4(v.position, 1.0);
    return view.matrix * vec4(dot(v.x, p), dot(v.y, p), dot(v.z, p), 1.0);
}

fn cast_position(v: Vertex) -> vec4<f32> {
    var clip = project(v);
    // Each sun caster here lies entirely on one side of the near plane.
    if view.depth.x == 0.0 {
        clip.z = max(clip.z, 0.0);
    } else {
        clip.z = view.depth.x * clip.w + view.depth.y;
    }
    return clip;
}

@vertex
fn vs_cast(v: Vertex) -> @builtin(position) vec4<f32> {
    return cast_position(v);
}

struct Crossing {
    @builtin(position) clip: vec4<f32>,
    @location(0) depth: f32,
};

// A triangle that crosses the plane needs its original slope all the
// way to the cut. The sun is orthographic, so w is always one.
@vertex
fn vs_crossing(v: Vertex) -> Crossing {
    let clip = project(v);
    return Crossing(vec4(clip.xy, 0.0, 1.0), clip.z);
}

@fragment
fn fs_crossing(in: Crossing) -> @builtin(frag_depth) f32 {
    return saturate(in.depth);
}
