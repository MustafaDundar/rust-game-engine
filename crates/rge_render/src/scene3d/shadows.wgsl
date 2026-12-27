struct Shadow {
    // First view and number of views.
    views: vec4<u32>,
    // Bias, normal bias, opacity and blur.
    params: vec4<f32>,
};

struct ShadowView {
    matrix: mat4x4<f32>,
    // Top left and size in UV, then the size of one pixel in UV.
    rect: vec4<f32>,
    // World size at unit depth, then how to undo the projection scale.
    texel: vec4<f32>,
    depth: vec4<f32>,
};

struct Shadows {
    splits: vec4<f32>,
    fade_from: vec4<f32>,
    lights: array<Shadow, 33>,
    views: array<ShadowView, 68>,
};

@group(2) @binding(0) var<uniform> shadows: Shadows;
@group(2) @binding(1) var sun_depth: texture_depth_2d;
@group(2) @binding(2) var lamp_depth: texture_depth_2d;
@group(2) @binding(3) var comparison: sampler_comparison;

fn face(ray: vec3<f32>) -> u32 {
    let d = abs(ray);
    if d.x >= max(d.y, d.z) {
        return select(0u, 1u, ray.x < 0.0);
    }
    if d.y >= d.z {
        return select(2u, 3u, ray.y < 0.0);
    }
    return select(4u, 5u, ray.z < 0.0);
}

// Close together, a square grid with staggered rows gives a soft edge.
// Spread the same taps into a disc as they move apart, keeping their
// projections evenly spaced across oblique edges too.
const TAPS = array<vec4<f32>, 16>(
    vec4(-7.5, -6.5, -0.27565, -0.39396), vec4(-6.5,  7.5, -0.37561,  0.33360),
    vec4(-5.5,  1.5, -0.36941,  0.13155), vec4(-4.5, -3.5, -0.40395, -0.24136),
    vec4(-3.5,  4.5, -0.16620,  0.34148), vec4(-2.5, -0.5, -0.45882, -0.06906),
    vec4(-1.5, -5.5, -0.05367, -0.46611), vec4(-0.5,  2.5,  0.14638,  0.26069),
    vec4( 0.5, -2.5,  0.03953, -0.09669), vec4( 1.5,  5.5,  0.04146,  0.45986),
    vec4( 2.5,  0.5,  0.25915, -0.10823), vec4( 3.5, -4.5,  0.04730, -0.34241),
    vec4( 4.5,  3.5,  0.37804,  0.21381), vec4( 5.5, -1.5,  0.45563,  0.00981),
    vec4( 6.5, -7.5,  0.33102, -0.36454), vec4( 7.5,  6.5,  0.41088,  0.32761),
);

// Each comparison also filters the four nearest pixels. Stay half a pixel
// inside the square, even for a wide filter at the edge of a cube face.
fn filtered(map: texture_depth_2d, rect: vec4<f32>, p: vec3<f32>, blur: f32) -> f32 {
    let uv = rect.xy + (p.xy * vec2(0.5, -0.5) + 0.5) * rect.z;
    let lo = rect.xy + 0.5 * rect.w;
    let hi = rect.xy + (rect.z - 0.5 * rect.w);
    let step_uv = rect.w * blur;
    let wide = smoothstep(2.0, 4.0, blur);
    var sum = 0.0;
    for (var k = 0u; k < 16u; k++) {
        let tap = mix(TAPS[k].xy * (1.5 / 16.0), TAPS[k].zw, wide);
        let at = clamp(uv + tap * step_uv, lo, hi);
        sum += textureSampleCompareLevel(map, comparison, at, p.z);
    }
    return sum / 16.0;
}

fn visibility(index: u32, world: vec3<f32>, normal: vec3<f32>, toward: vec3<f32>) -> f32 {
    let shadow = shadows.lights[index];
    if shadow.views.y == 0u {
        return 1.0;
    }
    var i = shadow.views.x;
    var opacity = shadow.params.z;
    if index == 0u {
        let distance = -(frame.view * vec4(world, 1.0)).z;
        let ends = shadows.splits;
        if distance >= ends.w {
            return 1.0;
        }
        i += u32(distance > ends.x) + u32(distance > ends.y) + u32(distance > ends.z);
        if distance > shadows.fade_from.x {
            opacity *= (ends.w - distance) / (ends.w - shadows.fade_from.x);
        }
    } else if shadow.views.y == 6u {
        i += face(-toward);
    }

    let view = shadows.views[i];
    let clip = view.matrix * vec4(world, 1.0);
    if clip.w <= 0.0 {
        return 1.0;
    }
    // At this depth a filter tap can reach its radius plus one pixel
    // along either axis. Project that square onto the surface normal.
    // For a lamp the axes belong to the face, even away from its centre.
    let pixel = view.texel.x * clip.w;
    let n = view.matrix * vec4(normal, 0.0);
    let slope = dot(abs(n.xy), view.texel.yz);
    let wide = smoothstep(2.0, 4.0, shadow.params.w);
    let radius = mix(7.5 * 1.5 / 16.0, 0.5, wide) * shadow.params.w;
    let along_normal = shadow.params.y * select(1.0, 0.5, index == 0u);
    let ray = view.matrix * vec4(toward, 0.0);
    // For a wide sun filter, take most of the extra offset along the
    // light ray. Its height above the surface stays the same.
    let nl = saturate(dot(normal, toward));
    let narrow_offset = n + (ray + (1.0 - nl) * n) * radius;
    let wide_offset = (ray / max(nl, 0.5) + max(1.0 - 2.0 * nl, 0.0) * n) * (1.0 + radius);
    let offset = select(n * (1.0 + radius), mix(narrow_offset, wide_offset, wide), index == 0u);
    let bias = offset * (along_normal * slope) + ray * (shadow.params.x * 2.0);
    var biased = clip + pixel * bias;
    // Use the same rounded distance as the caster, even far from the origin.
    if index != 0u {
        biased.z = view.depth.x * biased.w + view.depth.y;
    }
    if biased.w <= 0.0 || biased.z <= 0.0 || biased.z > biased.w {
        return 1.0;
    }
    // A normal offset can cross an omni seam. Use the padded edge of
    // the selected face there, just as for taps that reach past it.
    if shadow.views.y != 6u && any(abs(biased.xy) > vec2(biased.w)) {
        return 1.0;
    }
    let p = biased.xyz / biased.w;
    var lit: f32;
    if index == 0u {
        lit = filtered(sun_depth, view.rect, p, shadow.params.w);
    } else {
        // At long range a fraction of a pixel can be smaller than the
        // rounding error of perspective depth. Allow two steps near 1.
        let reference = vec3(p.xy, p.z - 2.0 / 16777216.0);
        lit = filtered(lamp_depth, view.rect, reference, shadow.params.w);
    }
    return mix(1.0, lit, opacity);
}
