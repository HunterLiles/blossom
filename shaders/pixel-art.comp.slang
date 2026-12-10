#include "sdf.slang"

struct Frame {
  float4 camera_rotation;
  float3 camera_position;
  uint2 resolution;
  float cube_size;
  float relief_depth;
  uint max_steps;
  float max_distance;
  uint pixel_size;
  float normal_bake_scale;
};

[vk::binding(0, 0)][vk::image_format("rgba8")] RWTexture2D<float4> result;
[vk::binding(1, 0)] ConstantBuffer<Frame> frame;
[vk::binding(2, 0)] Texture2D<float4> scene_textures[16];
[vk::binding(3, 0)] SamplerState relief_sampler;
[vk::binding(4, 0)] RWStructuredBuffer<uint2> render_stats;

static const float HIT_EPSILON = 0.0005;
static const float VERTICAL_FOV_DEGREES = 60.0;
static const bool DRAW_OUTLINES = true;
static const uint SDF_COUNT = 1;

float scene_sdf(float3 point) { return cube_sdf(point, frame.cube_size * 0.5); }

#include "lighting.slang"
#define SCENE_TEXTURE_ARRAY
#include "textures.slang"

float3 pixel_ray(uint2 block) {
  uint2 first = block * frame.pixel_size;
  uint2 end = min(first + frame.pixel_size, frame.resolution);
  float2 center = 0.5 * (float2(first) + float2(end));
  float2 screen =
      (2.0 * center - float2(frame.resolution)) / float(frame.resolution.y);
  screen.y = -screen.y;
  float fov_scale = tan(radians(VERTICAL_FOV_DEGREES * 0.5));
  float3 direction = normalize(float3(screen * fov_scale, -1.0));
  float4 rotation = frame.camera_rotation;
  float3 cross_term = 2.0 * cross(rotation.xyz, direction);
  return direction + rotation.w * cross_term + cross(rotation.xyz, cross_term);
}

bool march(float3 direction, out float dist, out uint steps) {
  dist = 0.0;
  steps = 0;

  while (steps < frame.max_steps && dist < frame.max_distance) {
    float step_dist = abs(scene_sdf(frame.camera_position + dist * direction));
    ++steps;
    if (step_dist <= HIT_EPSILON)
      return true;
    dist += step_dist;
  }
  return false;
}

bool outline(uint2 block, uint2 block_count) {
  const int2 offsets[4] = {int2(-1, 0), int2(1, 0), int2(0, -1), int2(0, 1)};
  for (uint i = 0; i < 4; ++i) {
    int2 neighbor = int2(block) + offsets[i];
    if (any(neighbor < 0) || any(neighbor >= int2(block_count)))
      continue;

    float dist;
    uint steps;
    if (!march(pixel_ray(uint2(neighbor)), dist, steps))
      return true;
  }
  return false;
}

[shader("compute")][numthreads(8, 8, 1)] void
main(uint3 id : SV_DispatchThreadID) {
  uint2 block_count = (frame.resolution - 1u) / frame.pixel_size + 1u;
  if (any(id.xy >= block_count))
    return;

  uint2 first = id.xy * frame.pixel_size;
  uint2 end = min(first + frame.pixel_size, frame.resolution);
  float3 direction = pixel_ray(id.xy);
  float dist;
  uint steps;
  float3 color = float3(0.0);
  if (!march(direction, dist, steps)) {
    color = skybox(direction, id.xy);
  } else if (!DRAW_OUTLINES || !outline(id.xy, block_count)) {
    float3 point = frame.camera_position + dist * direction;
    float3 surface_normal = normal(point);
    float3x3 axes = box_axes(surface_normal);
    float2 uv = saturate(0.5 + mul(axes, point).xy / frame.cube_size);
    float3 lit_normal = surface_normal;
    if (frame.normal_bake_scale > 0.0 && frame.relief_depth > 0.0) {
      float3 local_ray = mul(axes, direction);
      float2 uv_dir =
          local_ray.xy * sign(local_ray.z) / max(abs(local_ray.z), 0.25);
      float scale = frame.relief_depth / frame.cube_size;
      uv = saturate(uv + depth_offset(uv) * scale * uv_dir);

      float3 bump = sample_relief(uv).rgb * 255.0 - 128.0;
      bump.xy *= scale / frame.normal_bake_scale;
      lit_normal = normalize(mul(bump, axes));
    }
    color = lighting(sample_albedo(uv), lit_normal, AO(point, surface_normal));
  }

  for (uint y = first.y; y < end.y; ++y)
    for (uint x = first.x; x < end.x; ++x)
      result[uint2(x, y)] = float4(color, 1.0);

  if (all(id.xy == (frame.resolution / 2u) / frame.pixel_size))
    render_stats[0] = uint2(steps, SDF_COUNT);
}
