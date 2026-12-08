#include "sdf.slang"
#include "textures.slang"

struct ReliefQuery {
  Ray ray;
  float face_size;
  float depth;
  float2 height_bounds;
  uint2 texture_size;
  uint max_steps;
};

struct ReliefHit {
  float travel;
  float2 uv;
  float2 cell_uv;
  float2 slope;
  Surface surface;
};

Ray face_ray(Ray ray, Surface surface, float size) {
  Ray local;
  local.origin = float3(0.5 + face_uv_delta(ray.origin, surface, size),
                        dot(ray.origin, surface.normal) - size * 0.5);
  local.direction = float3(face_uv_delta(ray.direction, surface, size),
                           dot(ray.direction, surface.normal));
  return local;
}

bool clip_face(Ray ray, float2 height_bounds, inout float2 range) {
  return clip_axis(ray.origin.x, ray.direction.x, 0.0, 1.0, range) &&
         clip_axis(ray.origin.y, ray.direction.y, 0.0, 1.0, range) &&
         clip_axis(ray.origin.z, ray.direction.z, height_bounds.x,
                   height_bounds.y, range);
}

float bilinear_recess(float4 recess, float2 uv) {
  return lerp(lerp(recess.x, recess.y, uv.x), lerp(recess.z, recess.w, uv.x),
              uv.y);
}

float2 recess_gradient(float4 recess, float2 uv) {
  float du = lerp(recess.y - recess.x, recess.w - recess.z, uv.y);
  float dv = lerp(recess.z - recess.x, recess.w - recess.y, uv.x);
  return float2(du, dv);
}

bool first_root(float a, float b, float c, out float root) {
  root = 0.0;
  if (abs(c) <= 1e-7)
    return true;

  if (abs(a) <= 1e-7) {
    if (abs(b) <= 1e-7)
      return false;
    root = -c / b;
    return root >= 0.0 && root <= 1.0;
  }

  float discriminant = b * b - 4.0 * a * c;
  if (discriminant < 0.0)
    return false;

  float s = sqrt(discriminant);
  float q = -0.5 * (b + (b >= 0.0 ? s : -s));
  float2 roots = float2(q / a, c / q);
  roots = select((roots >= 0.0) & (roots <= 1.0), roots, float2(2.0));
  root = min(roots.x, roots.y);
  return root <= 1.0;
}

bool trace_face(ReliefQuery query, Surface surface, float2 range,
                inout uint steps, out ReliefHit hit) {
  hit = {};
  Ray local = face_ray(query.ray, surface, query.face_size);
  float3 entry = local.origin + range.x * local.direction;
  float2 texels = float2(query.texture_size);
  float2 entry_uv = saturate(entry.xy) * texels - 0.5;
  float2 speed = local.direction.xy * texels;

  float2 positive = step(0.0, speed);
  float2 cell = lerp(ceil(entry_uv) - 1.0, floor(entry_uv), positive);
  float2 cell_step = sign(speed);
  float2 cell_time = 1.0 / max(abs(speed), 1e-20);
  float2 crossing = abs(cell + positive - entry_uv) * cell_time;
  crossing = select(speed == 0.0, float2(1e30), crossing);

  float span = range.y - range.x;
  float begin = 0.0;
  while (steps < query.max_steps) {
    float end = min(span, min(crossing.x, crossing.y));
    float2 a = saturate(entry_uv + begin * speed - cell);
    float2 b = saturate(entry_uv + end * speed - cell);
    float4 depth = relief_texture.GatherAlpha((cell + 1.0) / texels).wzxy;
    float4 recess = (depth * 255.0 - 128.0) * (query.depth / 128.0);
    ++steps;

    float c = entry.z + begin * local.direction.z + bilinear_recess(recess, a);
    float exit = entry.z + end * local.direction.z + bilinear_recess(recess, b);
    float2 delta = b - a;
    float quadratic =
        (recess.w - recess.z - recess.y + recess.x) * delta.x * delta.y;
    float root;
    if (first_root(quadratic, exit - c - quadratic, c, root)) {
      hit.travel = range.x + lerp(begin, end, root);
      hit.cell_uv = lerp(a, b, root);
      hit.uv = (cell + hit.cell_uv + 0.5) / texels;
      hit.slope =
          recess_gradient(recess, hit.cell_uv) * texels / query.face_size;
      hit.surface = surface;
      return true;
    }

    if (end >= span)
      return false;

    float2 crossed = step(crossing, end);
    cell += crossed * cell_step;
    crossing += crossed * cell_time;
    begin = end;
  }

  return false;
}

bool trace_cube_relief(ReliefQuery query, float2 range, inout uint steps,
                       out ReliefHit hit) {
  hit = {};
  float2 intervals[6];
  for (uint face = 0; face < 6; ++face) {
    Ray local = face_ray(query.ray, cube_face(face), query.face_size);
    float2 interval = range;
    if (!clip_face(local, query.height_bounds, interval))
      interval = float2(1.0, 0.0);
    intervals[face] = interval;
  }

  float nearest = range.y;
  bool found = false;
  for (uint visit = 0; visit < 6; ++visit) {
    int candidate = -1;
    float entry = nearest;
    for (int face = 0; face < 6; ++face) {
      float2 interval = intervals[face];
      if (interval.x <= interval.y && interval.x <= entry) {
        entry = interval.x;
        candidate = face;
      }
    }

    if (candidate < 0 || (found && entry >= nearest))
      break;
    if (steps == query.max_steps)
      return false;

    float2 interval = float2(entry, min(intervals[candidate].y, nearest));
    intervals[candidate] = float2(1.0, 0.0);
    ReliefHit candidate_hit;
    if (trace_face(query, cube_face(candidate), interval, steps,
                   candidate_hit)) {
      hit = candidate_hit;
      nearest = hit.travel;
      found = true;
    } else if (steps == query.max_steps) {
      return false;
    }
  }

  return found;
}
