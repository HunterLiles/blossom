float3 sample_albedo(float2 uv) {
#ifdef SCENE_TEXTURE_ARRAY
  Texture2D<float4> texture = scene_textures[0];
#else
  Texture2D<float4> texture = albedo_texture;
#endif
  uint2 size;
  texture.GetDimensions(size.x, size.y);
  int2 texel = min(int2(saturate(uv) * float2(size)), int2(size) - 1);
  return texture.Load(int3(texel, 0)).rgb;
}

float4 sample_relief(float2 uv) {
#ifdef SCENE_TEXTURE_ARRAY
  return scene_textures[1].SampleLevel(relief_sampler, uv, 0.0);
#else
  return relief_texture.SampleLevel(uv, 0.0);
#endif
}

float depth_offset(float2 uv) {
  return (128.0 - sample_relief(uv).a * 255.0) / 128.0;
}

float3x3 box_axes(float3 surface_normal) {
  float3 axis_weight = abs(surface_normal);
  uint axis = axis_weight.x >= axis_weight.y ? 0u : 1u;
  if (axis_weight.z > axis_weight[axis])
    axis = 2;

  float3 face = float3(0.0);
  face[axis] = surface_normal[axis] < 0.0 ? -1.0 : 1.0;
  float3 bitangent =
      axis == 1 ? float3(0.0, 0.0, face.y) : float3(0.0, -1.0, 0.0);
  return float3x3(cross(face, bitangent), bitangent, face);
}
