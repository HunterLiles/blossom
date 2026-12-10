#include "lighting.slang"
#include "relief.slang"

[vk::binding(0, 0)][vk::image_format("rgba8")] RWTexture2D<float4> result;

struct Frame {
  float4 camera_rotation;
  float3 camera_position;
  uint2 resolution;
  float cube_size;
  float relief_depth;
  uint max_steps;
  float max_distance;
  float2 relief_bounds;
};

[vk::binding(1, 0)] ConstantBuffer<Frame> frame;

[vk::binding(4, 0)] RWStructuredBuffer<uint> sdf_steps;

float3 camera_ray(uint2 pixel) {
  float2 screen = (2.0 * (float2(pixel) + 0.5) - float2(frame.resolution)) /
                  float(frame.resolution.y);
  screen.y = -screen.y;

  float4 rotation = frame.camera_rotation;
  float3 ray = normalize(float3(screen, -1.73205));
  float3 cross_term = 2.0 * cross(rotation.xyz, ray);
  return ray + rotation.w * cross_term + cross(rotation.xyz, cross_term);
}

float3 shade_hit(ReliefHit hit, uint2 texture_size) {
  Surface surface = hit.surface;
  float3 encoded = relief_texture.SampleLevel(hit.uv, 0.0).rgb;
  float3 smooth_normal = surface_normal(encoded, surface);
  float3 wall_normal =
      normalize(surface.normal + hit.slope.x * surface.tangent +
                hit.slope.y * surface.bitangent);

  float wall = smoothstep(0.75, 2.0, length(hit.slope));
  float3 normal = normalize(lerp(smooth_normal, wall_normal, wall));
  float3 albedo =
      sample_relief_albedo(hit.uv, texture_size, hit.cell_uv, hit.slope, wall);
  return shade(albedo, normal);
}

[shader("compute")][numthreads(8, 8, 1)] void
main(uint3 id : SV_DispatchThreadID) {
  if (any(id.xy >= frame.resolution))
    return;

  Ray ray = {frame.camera_position, camera_ray(id.xy)};
  float3 color = float3(0.0);
  uint steps = 0;

  float2 range = float2(0.0, frame.max_distance);
  float half_size = 0.5 * frame.cube_size;
  float half_bounds = half_size + frame.relief_bounds.y;
  if (clip_cube(ray, half_bounds, range)) {
    float2 core = range;
    float half_core = half_size + frame.relief_bounds.x;
    if (range.x > 0.0 && half_core > 0.0 && clip_cube(ray, half_core, core))
      range.y = min(range.y, core.x + 1e-5);

    ReliefQuery query;
    query.ray = ray;
    query.face_size = frame.cube_size;
    query.depth = frame.relief_depth;
    query.height_bounds = frame.relief_bounds;
    query.max_steps = frame.max_steps;
    albedo_texture.GetDimensions(query.texture_size.x, query.texture_size.y);

    ReliefHit hit;
    if (trace_cube_relief(query, range, steps, hit))
      color = shade_hit(hit, query.texture_size);
  }

  result[id.xy] = float4(color, 1.0);
  if (all(id.xy == frame.resolution / 2))
    sdf_steps[0] = steps;
}
