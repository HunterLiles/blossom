#include "sdf.slang"

struct Frame {
  float4 camera_rotation;
  float3 camera_position;
  uint2 resolution;
  float cube_size;
  float relief_depth;
  uint max_steps;
  float max_distance;
};

[vk::binding(0, 0)][vk::image_format("rgba8")] RWTexture2D<float4> result;
[vk::binding(1, 0)] ConstantBuffer<Frame> frame;
[vk::binding(2, 0)] Texture2D<float4> albedo_texture;
[vk::binding(3, 0)] Sampler2D<float4> relief_texture;
[vk::binding(4, 0)] RWStructuredBuffer<uint> sdf_steps;

static const float HIT_EPSILON = 0.0005;

float scene_sdf(float3 point) { return cube_sdf(point, frame.cube_size * 0.5); }

#include "lighting.slang"
#include "textures.slang"

[shader("compute")][numthreads(8, 8, 1)] void
main(uint3 id : SV_DispatchThreadID) {
  if (any(id.xy >= frame.resolution))
    return;

  float2 screen = (2.0 * (float2(id.xy) + 0.5) - float2(frame.resolution)) /
                  float(frame.resolution.y);
  screen.y = -screen.y;
  float fov_scale = tan(radians(90 * 0.5)); // fov
  float4 rotation = frame.camera_rotation;
  float3 direction = normalize(float3(screen * fov_scale, -1.0));
  float3 cross_term = 2.0 * cross(rotation.xyz, direction);
  direction =
      direction + rotation.w * cross_term + cross(rotation.xyz, cross_term);

  float dist = 0.0;
  uint steps = 0;
  float3 color = float3(0.0);
  while (steps < frame.max_steps && dist < frame.max_distance) {
    float3 point = frame.camera_position + dist * direction;
    float step_dist = abs(scene_sdf(point));
    ++steps;
    if (step_dist <= HIT_EPSILON) {
      float3 surface_normal = normal(point);
      float3x3 axes = box_axes(surface_normal);
      float2 uv = saturate(0.5 + mul(axes, point).xy / frame.cube_size);
      float3 local_ray = mul(axes, direction);
      float2 uv_dir =
          local_ray.xy * sign(local_ray.z) / max(abs(local_ray.z), 0.25);
      float offset = depth_offset(uv) * (frame.relief_depth / frame.cube_size);
      uv = saturate(uv + offset * uv_dir);

      float3 bump = relief_texture.SampleLevel(uv, 0.0).rgb * 255.0 - 128.0;
      color = lighting(sample_albedo(uv), normalize(mul(bump, axes)),
                       AO(point, surface_normal));
      break;
    }
    dist += step_dist;
  }

  result[id.xy] = float4(color, 1.0);
  if (all(id.xy == frame.resolution / 2))
    sdf_steps[0] = steps;
}
