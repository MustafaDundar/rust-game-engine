const MAPPED = true;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(perspective, centroid) normal_z: vec4<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) @interpolate(perspective, centroid) color: vec4<f32>,
    @location(3) @interpolate(perspective, centroid) inside: vec4<f32>,
    // Both differences must be between pixel centers. At a shared edge two
    // centroids can be almost on top of one another.
    @location(4) world: vec3<f32>,
    @location(5) mesh_uv: vec2<f32>,
};

fn vertex_output(v: Vertex, world: vec3<f32>, normal: vec3<f32>) -> VsOut {
    let uv = v.uv * material.uv_scale_offset.xy + material.uv_scale_offset.zw;
    return VsOut(frame.view_proj * vec4(world, 1.0), vec4(normal, world.z), uv,
        vec4(to_linear(v.color.rgb), v.color.a), vec4(uv, world.xy), world, v.uv);
}

fn normal_at(in: VsOut, uv: vec2<f32>, geometric: vec3<f32>) -> vec3<f32> {
    let dx = dpdx(in.world);
    let dy = dpdy(in.world);
    let a = dpdx(in.mesh_uv);
    let b = dpdy(in.mesh_uv);
    // Even crisp pixels choose the level by the distance between centers.
    let texel = textureSampleGrad(normal_tex, normal_samp, uv, dpdx(in.uv), dpdy(in.uv)).rg;

    // Solve for the directions of +U and -V. Only the signs of the two
    // scales matter. Bring each axis into range before taking products.
    let scale = material.uv_scale_offset.xy;
    let extent = max(abs(a), abs(b));
    // Beyond these there is no direction left in the numbers: they would
    // become infinite, or the GPU takes them for zero.
    if any(extent < vec2(1e-30)) || any(extent > vec2(1e30)) || any(scale == vec2(0.0)) {
        return geometric;
    }
    let x = a / extent;
    let y = b / extent;
    let det = x.x * y.y - y.x * x.y;
    if abs(det) < 1e-6 {
        return geometric;
    }
    let size = max(max(largest(dx), largest(dy)), 1e-37);
    if size > 1e30 {
        return geometric;
    }
    let right = (dx / size * y.y - dy / size * x.y) * sign(det) * sign(scale.x);
    let up = (dx / size * y.x - dy / size * x.x) * sign(det) * sign(scale.y);
    let t = unit(right - geometric * dot(geometric, right));
    let b_up = unit(up - geometric * dot(geometric, up));

    let xy = slopes(texel);
    let z = sqrt(max(0.0, 1.0 - dot(xy, xy)));
    // Mix before normalizing. Divide both terms by the same number so
    // even a very large strength cannot overflow.
    let strength = material.surface.w;
    let divisor = max(1.0, abs(strength));
    let change = t * xy.x + b_up * xy.y + geometric * (z - 1.0);
    let result = geometric / divisor + change * (strength / divisor);
    if largest(result) < 1e-18 {
        return geometric;
    }
    return unit(result);
}
