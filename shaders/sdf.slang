float cube_sdf(float3 point, float half_size) {
  float3 q = abs(point) - half_size;
  return length(max(q, 0.0)) + min(max(q.x, max(q.y, q.z)), 0.0);
}
