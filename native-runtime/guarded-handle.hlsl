cbuffer Parameters : register(b0) { uint image_index; uint enabled; };
RWStructuredBuffer<uint> output_words : register(u0);
[numthreads(64, 1, 1)]
void main(uint3 tid : SV_DispatchThreadID) {
    Texture2D<float4> image = ResourceDescriptorHeap[image_index];
    uint value = 7;
    if (enabled != 0 && tid.x == 0)
        value = asuint(image.Load(int3(0, 0, 0)).x);
    output_words[tid.x] = value;
}
