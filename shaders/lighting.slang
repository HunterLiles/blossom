float3 shade(float3 albedo, float3 normal) {
  float3 light = normalize(float3(0.45, 0.9, 0.68));
  float diffuse = max(dot(normal, light), 0.0);
  return albedo * (0.28 + 0.72 * diffuse);
}
