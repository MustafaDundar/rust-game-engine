// Instanced 2D quads: solid rectangles, textured sprites, anti-aliased circles,
// triangles (polygons and lines are built from them), soft lights, and
// shadowed lights being added to the light map.

struct Globals {
    view_proj: mat4x4<f32>,
};

@group(0) @binding(0) var<uniform> globals: Globals;
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
    @location(3) @interpolate(flat) shape: u32,
};

@vertex
fn vs_main(
    @builtin(vertex_index) vi: u32,
    // Columns of the 2x2 matrix that maps the unit square into world space.
    @location(0) basis: vec4<f32>,
    @location(1) translation: vec2<f32>,
    @location(2) shape: u32,
    @location(3) color: vec4<f32>,
    @location(4) uv_rect: vec4<f32>,
) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(1.0, 1.0),
        vec2(0.0, 0.0), vec2(1.0, 1.0), vec2(0.0, 1.0),
    );
    var c = corners[vi];
    // A triangle is the quad's first half, (0,0) (1,0) (1,1): collapsing the
    // second half lets the GPU rasterize it exactly, so neighbors never overlap.
    if shape == 2u && vi >= 3u {
        c = vec2(0.0, 0.0);
    }
    let world = basis.xy * c.x + basis.zw * c.y + translation;

    var out: VsOut;
    out.clip = globals.view_proj * vec4(world, 0.0, 1.0);
    out.local = c * 2.0 - 1.0;
    out.uv = mix(uv_rect.xy, uv_rect.zw, c);
    out.color = color;
    out.shape = shape;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    // Sample and take derivatives in uniform control flow, before branching.
    let texel = textureSample(tex, samp, in.uv);
    var color = texel * in.color;
    let dist = length(in.local);
    let aa = max(fwidth(dist), 1e-4);

    if in.shape == 1u {
        color.a *= 1.0 - smoothstep(1.0 - aa, 1.0, dist);
    }
    if in.shape == 3u {
        // A soft light: full in the middle, smoothly down to 0 at the edge.
        let f = clamp(1.0 - dist, 0.0, 1.0);
        color.a *= f * f * (3.0 - 2.0 * f);
    }
    if in.shape >= 4u {
        // A shadowed light (color) with its shadows in alpha: shadowed
        // parts keep the fraction of the light given by the instance color.
        // The quad covers the light map, so its own position is the uv; the
        // instance's uv holds the light's position for soft edges.
        let uv = in.local * 0.5 + 0.5;
        let base = textureSampleLevel(tex, samp, uv, 0.0);
        var shadow = base.a;
        if in.shape >= 5u {
            // Like Godot's PCF: samples around the light, in pixels so the
            // angle is the same across a non-square target.
            let dims = vec2<f32>(textureDimensions(tex));
            let center = in.uv * dims;
            let p = uv * dims - center;
            let n = select(2, 6, in.shape == 6u);
            var sum = 0.0;
            for (var k = -n; k <= n; k++) {
                let a = f32(k) * in.color.a;
                let r = vec2(p.x * cos(a) - p.y * sin(a), p.x * sin(a) + p.y * cos(a));
                sum += textureSampleLevel(tex, samp, (center + r) / dims, 0.0).a;
            }
            shadow = sum / f32(2 * n + 1);
        }
        color = vec4(base.rgb * mix(vec3(1.0), in.color.rgb, shadow), 1.0);
    }
    if color.a <= 0.0 {
        discard;
    }
    return color;
}
