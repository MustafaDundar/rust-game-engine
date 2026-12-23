// Instanced 2D quads: solid rectangles, textured sprites, anti-aliased circles,
// triangles (polygons and lines are built from them), glyphs from distance
// fields, soft lights, and shadowed lights being added to the light map.
//
// Materials with a shader replace the block between `@fragment-begin` and
// `@fragment-end` with their uniforms and `fn fragment`.

struct Globals {
    view_proj: mat4x4<f32>,
    // The game area in target pixels: origin (xy) and size (zw).
    screen: vec4<f32>,
    // The CanvasModulate color (rgb), for LIGHT_ONLY items.
    ambient: vec4<f32>,
    // x: seconds since the game started.
    time: vec4<f32>,
};

@group(0) @binding(0) var<uniform> globals: Globals;
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;
// The light map, stored at half strength (white without lighting).
@group(2) @binding(0) var light_tex: texture_2d<f32>;
@group(2) @binding(1) var light_samp: sampler;

/// What a material's `fragment` function gets (Godot's canvas_item built-ins).
struct Fragment {
    // UV
    uv: vec2<f32>,
    // COLOR: the texture times the vertex color (modulate).
    color: vec4<f32>,
    // The vertex color alone.
    modulate: vec4<f32>,
    // TIME
    time: f32,
    // SCREEN_UV
    screen_uv: vec2<f32>,
    // TEXTURE_PIXEL_SIZE
    texture_pixel_size: vec2<f32>,
    // FRAGCOORD
    frag_coord: vec4<f32>,
};

// @fragment-begin
fn load_params() {}

fn fragment(f: Fragment) -> vec4<f32> {
    return f.color;
}
// @fragment-end

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
    @location(3) @interpolate(flat) shape: u32,
    // Bit 0: lit by 2D lights; bit 1: LIGHT_ONLY.
    @location(4) @interpolate(flat) flags: u32,
    // Rounded boxes: the instance's uv rect, unchanged.
    @location(5) @interpolate(flat) params: vec4<f32>,
    // World position (for lights shading normal maps).
    @location(6) world: vec2<f32>,
    // Lights: where the light comes from (see `light_factor`). MSDF glyphs:
    // x is the width of the field's distance range, in texels, and y how much
    // of it an outline adds.
    @location(7) @interpolate(flat) extra: vec4<f32>,
    // Normal-mapped items: the texture's x and y axes in world space.
    @location(8) @interpolate(flat) frame: vec4<f32>,
};

// Signed distance to a box of half size `h` with corner radius `r`.
fn round_box(p: vec2<f32>, h: vec2<f32>, r: f32) -> f32 {
    let rr = min(r, min(h.x, h.y));
    let q = abs(p) - (h - vec2(rr));
    return length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0) - rr;
}

@vertex
fn vs_main(
    @builtin(vertex_index) vi: u32,
    // Columns of the 2x2 matrix that maps the unit square into world space.
    @location(0) basis: vec4<f32>,
    @location(1) translation: vec2<f32>,
    @location(2) shape: u32,
    @location(5) flags: u32,
    @location(3) color: vec4<f32>,
    @location(4) uv_rect: vec4<f32>,
    @location(6) extra: vec4<f32>,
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
    out.flags = flags;
    out.params = uv_rect;
    out.world = world;
    out.extra = extra;
    // Flipped sprites (uv running backwards) flip their normals too.
    let flip = vec2(
        select(1.0, -1.0, uv_rect.z < uv_rect.x),
        select(1.0, -1.0, uv_rect.w < uv_rect.y),
    );
    let ax = basis.xy / max(length(basis.xy), 1e-6) * flip.x;
    let ay = basis.zw / max(length(basis.zw), 1e-6) * flip.y;
    out.frame = vec4(ax, ay);
    return out;
}

// The item's texture color. For a glyph of an MSDF font (shape 9) or its
// outline (shape 10), whose texture holds distances to the glyph's edge,
// white with the coverage.
// Takes derivatives, so it must be called in uniform control flow.
fn item_texel(in: VsOut) -> vec4<f32> {
    let texel = textureSample(tex, samp, in.uv);
    // Texels crossed by a step to the next screen pixel.
    let at = in.uv * vec2<f32>(textureDimensions(tex));
    let dx = dpdx(at);
    let dy = dpdy(at);
    // Which way the outline is, in texels, from how the plain distance (alpha)
    // changes on the screen. It only matters for stretched text, whose
    // vertical and horizontal edges need different amounts of smoothing.
    let slope = vec2(dpdx(texel.a), dpdy(texel.a));
    let n = vec2(slope.x * dy.y - slope.y * dx.y, slope.y * dx.x - slope.x * dy.x);
    let along = vec2(dot(dx, n), dot(dy, n));
    // Field texels per screen pixel: across the outline, or on average.
    let per_axis = max(vec2(length(vec2(dx.x, dy.x)), length(vec2(dx.y, dy.y))), vec2(1e-6));
    let average = 2.0 / (1.0 / per_axis.x + 1.0 / per_axis.y);
    let len = length(n);
    let texels = select(average, length(along) / max(len, 1e-12), len > 1e-9);
    // The distance range in screen pixels (Chlumsky's screenPxRange).
    let range = max(in.extra.x / max(texels, 1e-6), 1.0);
    let median = max(min(texel.r, texel.g), min(max(texel.r, texel.g), texel.b));
    // An outline is round, so it follows the plain distance. Where that ends
    // nothing is drawn, however small the text.
    let glyph = clamp(range * (median - 0.5) + 0.5, 0.0, 1.0);
    let grown = clamp(range * (texel.a - 0.5 + in.extra.y) + 0.5, 0.0, 1.0);
    let outline = min(grown, texel.a * in.extra.x);
    let coverage = select(glyph, outline, in.shape == 10u);
    let field = in.shape == 9u || in.shape == 10u;
    return select(texel, vec4(1.0, 1.0, 1.0, coverage), field);
}

// For a light drawn into the light map (flags bit 3): how much of it reaches
// this pixel, by the normal there (the normal buffer is bound as light_tex;
// alpha 0 means no normal map: fully lit). Godot's light_normal_compute.
fn light_factor(in: VsOut) -> f32 {
    let dims = vec2<f32>(textureDimensions(light_tex));
    let nb = textureSampleLevel(light_tex, light_samp, in.clip.xy / dims, 0.0);
    if nb.a < 0.5 {
        return 1.0;
    }
    let n = normalize(nb.xyz * 2.0 - 1.0);
    var lv: vec3<f32>;
    if in.extra.w > 1.5 {
        // Directional: toward the light, raised toward the viewer by height.
        lv = normalize(mix(vec3(in.extra.xy, 0.0), vec3(0.0, 0.0, 1.0), in.extra.z));
    } else {
        lv = normalize(vec3(in.extra.xy - in.world, in.extra.z));
    }
    return max(dot(n, lv), 0.0);
}

// Linear to sRGB-encoded values (the inverse of sampling an sRGB texture).
fn srgb_encode(c: vec2<f32>) -> vec2<f32> {
    let lo = c * 12.92;
    let hi = 1.055 * pow(max(c, vec2(0.0)), vec2(1.0 / 2.4)) - 0.055;
    return select(hi, lo, c <= vec2(0.0031308));
}

// The normal buffer: each lit world item writes its normal (from its normal
// map, turned with the item) where it is opaque, or "no normal map".
@fragment
fn fs_normal(in: VsOut) -> @location(0) vec4<f32> {
    let texel = item_texel(in);
    // The item's normal map is bound in place of the light map.
    let nm = textureSample(light_tex, light_samp, in.uv);
    if (in.flags & 1u) == 0u || texel.a * in.color.a < 0.5 {
        discard;
    }
    if (in.flags & 4u) == 0u {
        return vec4(0.5, 0.5, 1.0, 0.0);
    }
    // Textures are sampled as sRGB; normal maps hold plain numbers, so undo
    // that. Then OpenGL convention (green up) into y-down screen space, like
    // Godot.
    let raw = srgb_encode(nm.xy);
    let xy = raw * vec2(2.0, -2.0) - vec2(1.0, -1.0);
    let z = sqrt(max(0.0, 1.0 - dot(xy, xy)));
    let w = in.frame.xy * xy.x + in.frame.zw * xy.y;
    let n = normalize(vec3(w, z));
    return vec4(n * 0.5 + 0.5, 1.0);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    // Sample and take derivatives in uniform control flow, before branching.
    let texel = item_texel(in);
    let dist = length(in.local);
    let aa = max(fwidth(dist), 1e-4);
    // Rounded boxes, in the item's pixels.
    let half = in.params.xy;
    let bp = in.local * half;
    // A feathered box (shadow) covers its core plus the feather on each side.
    let feather = select(0.0, max(in.params.w, 0.0), in.shape == 7u);
    let bd = round_box(bp, half - vec2(feather), in.params.z);
    let baa = max(fwidth(bd), 1e-4);
    let screen_uv = (in.clip.xy - globals.screen.xy) / max(globals.screen.zw, vec2(1.0));

    load_params();
    var f: Fragment;
    f.uv = in.uv;
    f.color = texel * in.color;
    f.modulate = in.color;
    f.time = globals.time.x;
    f.screen_uv = screen_uv;
    f.texture_pixel_size = 1.0 / vec2<f32>(textureDimensions(tex));
    f.frag_coord = in.clip;
    var color = fragment(f);

    if in.shape == 1u {
        color.a *= 1.0 - smoothstep(1.0 - aa, 1.0, dist);
    }
    if in.shape == 7u {
        if feather > 0.0 {
            color.a *= 1.0 - smoothstep(-feather, feather, bd);
        } else {
            color.a *= clamp(0.5 - bd / baa, 0.0, 1.0);
        }
    }
    if in.shape == 8u {
        let w = in.params.w;
        let inner = round_box(bp, half - vec2(w), max(in.params.z - w, 0.0));
        color.a *= clamp(0.5 - bd / baa, 0.0, 1.0) * clamp(0.5 + inner / baa, 0.0, 1.0);
    }
    if in.shape == 3u {
        // A soft light: full in the middle, smoothly down to 0 at the edge.
        let falloff = clamp(1.0 - dist, 0.0, 1.0);
        color.a *= falloff * falloff * (3.0 - 2.0 * falloff);
    }
    if in.shape >= 4u && in.shape <= 6u {
        // A shadowed light (color) with its shadows in alpha: shadowed
        // parts keep the fraction of the light given by the instance color.
        // The quad covers the light map, so its own position is the uv; the
        // instance's uv holds the light's position for soft edges.
        let uv = in.local * 0.5 + 0.5;
        let base = textureSampleLevel(tex, samp, uv, 0.0);
        var shadow = base.a;
        if in.shape >= 5u && in.shape <= 6u {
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
    if (in.flags & 8u) != 0u {
        color.a *= light_factor(in);
    }
    if (in.flags & 3u) != 0u {
        // Lit by the light map (twice its stored value).
        let light = textureSampleLevel(light_tex, light_samp, screen_uv, 0.0).rgb * 2.0;
        if (in.flags & 2u) != 0u {
            color = vec4(color.rgb * max(light - globals.ambient.rgb, vec3(0.0)), color.a);
        } else {
            color = vec4(color.rgb * light, color.a);
        }
    }
    if color.a <= 0.0 {
        discard;
    }
    return color;
}
