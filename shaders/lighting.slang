static const float3 SUN_DIRECTION = float3(0.45, 0.9, 0.68);

float3 normal(float3 point) {
  float2 e = float2(HIT_EPSILON, 0.0);
  return normalize(float3(scene_sdf(point + e.xyy) - scene_sdf(point - e.xyy),
                          scene_sdf(point + e.yxy) - scene_sdf(point - e.yxy),
                          scene_sdf(point + e.yyx) - scene_sdf(point - e.yyx)));
}

float AO(float3 point, float3 surface_normal) {
  const float radius = 0.08;
  return saturate(scene_sdf(point + surface_normal * radius) / radius);
}

float3 lighting(float3 albedo, float3 surface_normal,
                float ambient_visibility) {
  float3 light = normalize(SUN_DIRECTION);
  float diffuse = max(dot(surface_normal, light), 0.0);
  return albedo * (0.28 * ambient_visibility + 0.72 * diffuse);
}

float3 skybox(float3 direction, uint2 block) {
  const uint bayer[16] = {0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5};
  float dither = (float(bayer[(block.y % 4) * 4 + block.x % 4]) + 0.5) / 16.0;
  float sun_alignment = dot(direction, normalize(SUN_DIRECTION));
  float haze = smoothstep(-0.75, 0.0, direction.y);
  float elevation = sqrt(saturate(direction.y));
  float glow = smoothstep(0.87, 1.0, sun_alignment);
  float3 bands = floor(float3(haze, elevation, glow) * 16.0 + dither) / 16.0;

  const float3 horizon = float3(0.41, 0.62, 0.84);
  const float3 zenith = float3(0.03, 0.14, 0.36);
  const float3 below_horizon = float3(0.10, 0.16, 0.22);
  float3 color = lerp(below_horizon, horizon, bands.x);
  color = lerp(color, zenith, bands.y);
  color = lerp(color, float3(1.0, 0.73, 0.42), 0.46 * bands.z);

  float sun = smoothstep(cos(radians(1.5)), cos(radians(1.2)), sun_alignment);
  return lerp(color, float3(1.0, 0.96, 0.80), step(dither, sun));
}
