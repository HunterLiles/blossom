[vk::binding(2, 0)] Texture2D<float4> albedo_texture;

[vk::binding(3, 0)] Sampler2D<float4> relief_texture;

float3 sample_albedo(float2 uv, uint2 size) {
  int2 texel = min(int2(saturate(uv) * float2(size)), int2(size) - 1);
  return albedo_texture.Load(int3(texel, 0)).rgb;
}

float3 sample_relief_albedo(float2 uv, uint2 size, float2 cell, float2 slope,
                            float wall) {
  float3 albedo = sample_albedo(uv, size);
  if (wall == 0.0)
    return albedo;

  float2 axis = abs(slope.x) >= abs(slope.y) ? float2(1, 0) : float2(0, 1);
  float2 upper_edge = 1.0 - step(0.0, slope);
  float2 shoulder_uv = uv + axis * (upper_edge - cell) / float2(size);
  return lerp(albedo, sample_albedo(shoulder_uv, size), wall);
}

float3 surface_normal(float3 encoded, Surface surface) {
  float3 tangent_normal = encoded * 255.0 - 128.0;
  return normalize(tangent_normal.x * surface.tangent +
                   tangent_normal.y * surface.bitangent +
                   tangent_normal.z * surface.normal);
}
