const MAPPED = false;

// A pixel with several samples is drawn even where a triangle covers only its
// corner. In its middle there would be numbers from beyond the triangle, such as
// colors that no vertex has: `centroid` is a place that is covered.
struct VsOut {
    @builtin(position) clip: vec4<f32>,
    // World position fits beside the normal (z) and the covered UV (xy).
    // Another location makes meshes of many triangles slower.
    @location(0) @interpolate(perspective, centroid) normal_z: vec4<f32>,
    // In the middle of the pixel.
    @location(1) uv: vec2<f32>,
    @location(2) @interpolate(perspective, centroid) color: vec4<f32>,
    @location(3) @interpolate(perspective, centroid) inside: vec4<f32>,
};

fn vertex_output(v: Vertex, world: vec3<f32>, normal: vec3<f32>) -> VsOut {
    var out: VsOut;
    out.clip = frame.view_proj * vec4(world, 1.0);
    out.normal_z = vec4(normal, world.z);
    out.uv = v.uv * material.uv_scale_offset.xy + material.uv_scale_offset.zw;
    out.color = vec4(to_linear(v.color.rgb), v.color.a);
    out.inside = vec4(out.uv, world.xy);
    return out;
}

fn normal_at(in: VsOut, uv: vec2<f32>, geometric: vec3<f32>) -> vec3<f32> {
    return geometric;
}
