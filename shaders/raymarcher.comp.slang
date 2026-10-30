[vk::binding(0, 0)]
[vk::image_format("rgba8")]
RWTexture2D<float4> result;

struct Frame {
  float3 camera_position;
  float time;
  float4 camera_rotation;
  uint2 resolution;
};

[vk::binding(1, 0)]
ConstantBuffer<Frame> frame;

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 id: SV_DispatchThreadID) {
  if (any(id.xy >= frame.resolution))
    return;

  float2 uv = (float2(id.xy) + 0.5) / float2(frame.resolution);
  result[id.xy] = float4(uv, 0.5 + 0.5 * sin(frame.time), 1.0);
}
