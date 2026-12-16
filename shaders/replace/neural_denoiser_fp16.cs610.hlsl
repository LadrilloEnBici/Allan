// Allan — Retail SM 6.10 DirectX Linear Algebra FP16 Neural Denoiser (dx::linalg)
//
// 3-layer FP16 residual MLP (16 -> 16 -> 16 -> 16) executed natively on hardware
// matrix units (NVIDIA RTX 20/30/40/50 Tensor Cores, AMD RDNA 4, Intel Arc XMX) via
// retail Agility SDK 1.621 / SM 6.10 `dx::linalg::Matrix<ComponentType::F16, ...>`
// and `dx::linalg::MultiplyAdd<float16_t>`.
//
// Advantages over legacy INT8 path:
//   - Zero HDR quantization banding/clipping in dark interiors & bright Vice City neon.
//   - Cross-vendor retail DirectX Linear Algebra standard (same HLSL path as NVIDIA RTXNS).
//   - 128-byte aligned row-major weight matrices (validated by DXC 1.10+).
//
// Compile with DXC 1.10+:
//   dxc -nologo -T cs_6_10 -E main -HV 2021 -O3 -enable-16bit-types -Qstrip_reflect neural_denoiser_fp16.cs610.hlsl -Fo neural_denoiser_fp16.cs610.dxil

#include <dx/linalg.h>

using namespace dx::linalg;

Texture2D<float4>   g_Noisy   : register(t0);
Texture2D<float>    g_Depth   : register(t1);
Texture2D<float4>   g_Normal  : register(t2);
ByteAddressBuffer   g_Weights : register(t3);
RWTexture2D<float4> g_Output  : register(u0);

// Weight layout in `g_Weights` (1632 bytes total; all matrices 128-byte aligned):
//   [   0..511 ] W1: 16x16 FP16 row-major (512 bytes, offset    0, stride 32)
//   [ 512..1023] W2: 16x16 FP16 row-major (512 bytes, offset  512, stride 32)
//   [1024..1535] W3: 16x16 FP16 row-major (512 bytes, offset 1024, stride 32)
//   [1536..1567] B1: 16x FP16             ( 32 bytes, offset 1536)
//   [1568..1599] B2: 16x FP16             ( 32 bytes, offset 1568)
//   [1600..1631] B3: 16x FP16             ( 32 bytes, offset 1600)
groupshared float16_t g_B1[16];
groupshared float16_t g_B2[16];
groupshared float16_t g_B3[16];
groupshared float3    g_TileRgb[100]; // 10x10 padded 8x8 threadgroup radiance tile

static float16_t unpack_f16_lo(uint packed) { return float16_t(f16tof32(packed & 0xFFFFu)); }
static float16_t unpack_f16_hi(uint packed) { return float16_t(f16tof32(packed >> 16u)); }

static vector<float16_t, 16> relu_f16x16(vector<float16_t, 16> v)
{
    vector<float16_t, 16> res;
    [unroll]
    for (int i = 0; i < 16; ++i)
    {
        res[i] = max(v[i], float16_t(0.0h));
    }
    return res;
}

static float3 soft_clamp_hdr(float3 c, float max_hdr)
{
    float peak = max(c.r, max(c.g, c.b));
    if (peak <= 1e-6)
    {
        return float3(0.0, 0.0, 0.0);
    }
    float compressed = (peak * max_hdr) / (peak + max_hdr);
    return c * (compressed / peak);
}

[numthreads(8, 8, 1)]
void main(
    uint3 dtid : SV_DispatchThreadID,
    uint3 gtid : SV_GroupThreadID,
    uint3 gid  : SV_GroupID,
    uint  gidx : SV_GroupIndex)
{
    uint width = 0, height = 0;
    g_Output.GetDimensions(width, height);
    int2 maxP = int2(max(width, 1u) - 1u, max(height, 1u) - 1u);

    // 1. Load FP16 biases & 10x10 radiance neighborhood ONCE per threadgroup into groupshared.
    if (gidx < 8u)
    {
        uint p1 = g_Weights.Load(1536u + gidx * 4u);
        uint p2 = g_Weights.Load(1568u + gidx * 4u);
        uint p3 = g_Weights.Load(1600u + gidx * 4u);
        g_B1[gidx * 2u]      = unpack_f16_lo(p1);
        g_B1[gidx * 2u + 1u] = unpack_f16_hi(p1);
        g_B2[gidx * 2u]      = unpack_f16_lo(p2);
        g_B2[gidx * 2u + 1u] = unpack_f16_hi(p2);
        g_B3[gidx * 2u]      = unpack_f16_lo(p3);
        g_B3[gidx * 2u + 1u] = unpack_f16_hi(p3);
    }

    int2 tileOrigin = int2(gid.xy * 8u) - int2(1, 1);
    for (uint idx = gidx; idx < 100u; idx += 64u)
    {
        int2 tp = clamp(tileOrigin + int2(idx % 10u, idx / 10u), int2(0, 0), maxP);
        g_TileRgb[idx] = g_Noisy.Load(int3(tp, 0)).rgb;
    }
    GroupMemoryBarrierWithGroupSync();

    if (dtid.x >= width || dtid.y >= height)
    {
        return;
    }

    int2 p = int2(dtid.xy);
    uint localIdx = (gtid.y + 1u) * 10u + (gtid.x + 1u);

    // 2. Gather noisy radiance + minimal G-Buffer (depth & normal).
    float  noisyA  = g_Noisy.Load(int3(p, 0)).a;
    float3 noisy   = g_TileRgb[localIdx];
    float3 nL      = g_TileRgb[localIdx - 1u];
    float3 nR      = g_TileRgb[localIdx + 1u];
    float3 nU      = g_TileRgb[localIdx - 10u];
    float3 nD      = g_TileRgb[localIdx + 10u];
    float3 meanRgb = 0.2 * (noisy + nL + nR + nU + nD);
    float3 diffRgb = noisy - meanRgb;

    float  depth  = g_Depth.Load(int3(p, 0));
    float  dX     = g_Depth.Load(int3(clamp(p + int2(1, 0), int2(0, 0), maxP), 0)) - depth;
    float  dY     = g_Depth.Load(int3(clamp(p + int2(0, 1), int2(0, 0), maxP), 0)) - depth;
    float3 normal = normalize(g_Normal.Load(int3(p, 0)).xyz * 2.0 - 1.0 + float3(0.0, 0.0, 1e-5));
    float  lum    = dot(noisy, float3(0.2126, 0.7152, 0.0722));
    float  var    = dot(diffRgb, diffRgb);

    float3 logNoisy = log2(1.0 + max(noisy,   0.0)) * 0.25;
    float3 logMean  = log2(1.0 + max(meanRgb, 0.0)) * 0.25;
    float3 logDiff  = clamp(logNoisy - logMean, -1.0, 1.0);

    vector<float16_t, 16> x0;
    x0[0]  = float16_t(logNoisy.r);
    x0[1]  = float16_t(logNoisy.g);
    x0[2]  = float16_t(logNoisy.b);
    x0[3]  = float16_t(clamp(lum, 0.0, 4.0));
    x0[4]  = float16_t(logMean.r);
    x0[5]  = float16_t(logMean.g);
    x0[6]  = float16_t(logMean.b);
    x0[7]  = float16_t(clamp(var, 0.0, 4.0));
    x0[8]  = float16_t(normal.x);
    x0[9]  = float16_t(normal.y);
    x0[10] = float16_t(normal.z);
    x0[11] = float16_t(saturate(depth));
    x0[12] = float16_t(logDiff.r);
    x0[13] = float16_t(logDiff.g);
    x0[14] = float16_t(logDiff.b);
    x0[15] = float16_t(clamp((dX + dY) * 16.0, -1.0, 1.0));

    // 3. Load FP16 weight matrices & biases and execute 3-layer MLP via retail dx::linalg.
    vector<float16_t, 16> b1, b2, b3;
    [unroll]
    for (int i = 0; i < 16; ++i)
    {
        b1[i] = g_B1[i];
        b2[i] = g_B2[i];
        b3[i] = g_B3[i];
    }

    using Mat16 = Matrix<ComponentType::F16, 16, 16, MatrixUse::A, MatrixScope::Thread>;
    Mat16 W1 = Mat16::Load<MatrixLayout::RowMajor, 128>(g_Weights, 0u,    32u);
    Mat16 W2 = Mat16::Load<MatrixLayout::RowMajor, 128>(g_Weights, 512u,  32u);
    Mat16 W3 = Mat16::Load<MatrixLayout::RowMajor, 128>(g_Weights, 1024u, 32u);

    vector<float16_t, 16> h1 = relu_f16x16(MultiplyAdd<float16_t>(W1, x0, b1));
    vector<float16_t, 16> h2 = relu_f16x16(MultiplyAdd<float16_t>(W2, h1, b2));
    vector<float16_t, 16> y  = MultiplyAdd<float16_t>(W3, h2, b3);

    // 4. Decode residual denoised RGB + spatial blend weight and write HDR-safe output.
    float3 residual = float3((float)y[0], (float)y[1], (float)y[2]) * 0.25;
    float  alpha    = saturate(0.5 + (float)y[3] * 0.5);
    float3 denoised = max(lerp(meanRgb, noisy, alpha) + residual, 0.0);
    denoised = soft_clamp_hdr(denoised, 16.0);

    g_Output[p] = float4(denoised, noisyA);
}
