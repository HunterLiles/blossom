struct Ray {
  float3 origin;
  float3 direction;
};

struct Surface {
  float3 normal;
  float3 tangent;
  float3 bitangent;
};

bool clip_axis(float origin, float direction, float low, float high,
               inout float2 range) {
  if (abs(direction) < 1e-8)
    return origin >= low && origin <= high;

  float a = (low - origin) / direction;
  float b = (high - origin) / direction;
  range.x = max(range.x, min(a, b));
  range.y = min(range.y, max(a, b));
  return range.x <= range.y;
}

bool clip_cube(Ray ray, float half_size, inout float2 range) {
  return clip_axis(ray.origin.x, ray.direction.x, -half_size, half_size,
                   range) &&
         clip_axis(ray.origin.y, ray.direction.y, -half_size, half_size,
                   range) &&
         clip_axis(ray.origin.z, ray.direction.z, -half_size, half_size, range);
}

Surface cube_face(uint face) {
  Surface surface;
  surface.normal = float3(0.0);
  surface.normal[face / 2] = (face % 2 == 0) ? 1.0 : -1.0;
  float y = surface.normal.y;
  surface.bitangent = y != 0.0 ? float3(0.0, 0.0, y) : float3(0.0, -1.0, 0.0);
  surface.tangent = cross(surface.normal, surface.bitangent);
  return surface;
}

float2 face_uv_delta(float3 v, Surface surface, float size) {
  return float2(dot(v, surface.tangent), dot(v, surface.bitangent)) / size;
}
