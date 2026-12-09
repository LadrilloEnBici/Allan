// Allan — Compact INT8 Neural Denoiser for DirectX 12 Shader Model 6.10 (dx::linalg)
//
// 3-layer MLP (16 -> 16 -> 16 -> 16, first 4 output channels = residual RGB + blend)
// with INT8 quantized weights executed on Tensor Cores / XMX via `dx::linalg::Matrix`
// Wave Matrix-Matrix Multiply (`16x16x16`, INT8 x INT8 -> INT32).
//
// Mandatory optimization:
//   All INT8 weight matrices and INT32 biases (960 bytes total) are cooperatively
//   loaded ONCE per 8x8 threadgroup into `groupshared` memory, and every MLP layer
//   loads its `Matrix<ComponentType::I8, 16, 16, MatrixUse::B, MatrixScope::Wave>`
//   directly from `groupshared` memory.
//
// Compile with DXC 1.10+:
//   dxc -nologo -T cs_6_10 -E main -HV 2021 -O3 -enable-16bit-types -Qstrip_reflect neural_denoiser_int8.cs610.hlsl -Fo neural_denoiser_int8.cs610.dxil

#include <dx/linalg.h>

using namespace dx::linalg;

Texture2D<float4>   g_Noisy   : register(t0);
Texture2D<float>    g_Depth   : register(t1);
Texture2D<float4>   g_Normal  : register(t2);
ByteAddressBuffer   g_Weights : register(t3);
RWTexture2D<float4> g_Output  : register(u0);

// Weight layout in `g_Weights` (960 bytes total = 240 uint32s):
//   [0..63]    W1: 16x16 INT8 row-major (256 bytes = 64 uints)
//   [64..79]   B1: 16x INT32            (64 bytes  = 16 uints)
//   [80..143]  W2: 16x16 INT8 row-major (256 bytes = 64 uints)
//   [144..159] B2: 16x INT32            (64 bytes  = 16 uints)
//   [160..223] W3: 16x16 INT8 row-major (256 bytes = 64 uints)
//   [224..239] B3: 16x INT32            (64 bytes  = 16 uints)
groupshared uint g_W1[64];
groupshared int  g_B1[16];
groupshared uint g_W2[64];
groupshared int  g_B2[16];
groupshared uint g_W3[64];
groupshared int  g_B3[16];

// Cooperative activation tiles for 64 pixels (4 tiles of 16 pixels x 16 channels):
//   g_ActI8:  64 pixels x 4 uints (16 packed INT8s each) = 256 uints (1 KB)
//   g_AccI32: 64 pixels x 16 int32s                       = 1024 ints (4 KB)
groupshared uint g_ActI8[256];
groupshared int  g_AccI32[1024];

static uint pack_s8x4(int a, int b, int c, int d)
{
    uint ua = (uint)(clamp(a, -127, 127) & 0xFF);
    uint ub = (uint)(clamp(b, -127, 127) & 0xFF);
    uint uc = (uint)(clamp(c, -127, 127) & 0xFF);
    uint ud = (uint)(clamp(d, -127, 127) & 0xFF);
    return ua | (ub << 8) | (uc << 16) | (ud << 24);
}

static uint quantize_f4_to_s8x4(float4 v, float scale)
{
    int4 q = (int4)round(clamp(v * scale, -127.0, 127.0));
    return pack_s8x4(q.x, q.y, q.z, q.w);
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
    uint3 dtid  : SV_DispatchThreadID,
    uint  gidx  : SV_GroupIndex)
{
    // 1. Load all INT8 weight matrices & INT32 biases ONCE per 8x8 threadgroup into groupshared.
    g_W1[gidx] = g_Weights.Load(gidx * 4u);
    g_W2[gidx] = g_Weights.Load((80u + gidx) * 4u);
    g_W3[gidx] = g_Weights.Load((160u + gidx) * 4u);
    if (gidx < 16u)
    {
        g_B1[gidx] = asint(g_Weights.Load((64u + gidx) * 4u));
        g_B2[gidx] = asint(g_Weights.Load((144u + gidx) * 4u));
        g_B3[gidx] = asint(g_Weights.Load((224u + gidx) * 4u));
    }

    uint width = 0, height = 0;
    g_Output.GetDimensions(width, height);
    bool inBounds = (dtid.x < width) && (dtid.y < height);
    int2 maxP = int2(max(width, 1u) - 1u, max(height, 1u) - 1u);
    int2 p = clamp(int2(dtid.xy), int2(0, 0), maxP);

    // 2. Gather noisy radiance + minimal G-Buffer (depth & normal) + 4-neighbor spatial context.
    float4 noisy  = g_Noisy.Load(int3(p, 0));
    float  depth  = g_Depth.Load(int3(p, 0));
    float3 normal = normalize(g_Normal.Load(int3(p, 0)).xyz * 2.0 - 1.0 + float3(0.0, 0.0, 1e-5));

    float3 nL = g_Noisy.Load(int3(clamp(p + int2(-1, 0), int2(0, 0), maxP), 0)).rgb;
    float3 nR = g_Noisy.Load(int3(clamp(p + int2( 1, 0), int2(0, 0), maxP), 0)).rgb;
    float3 nU = g_Noisy.Load(int3(clamp(p + int2( 0,-1), int2(0, 0), maxP), 0)).rgb;
    float3 nD = g_Noisy.Load(int3(clamp(p + int2( 0, 1), int2(0, 0), maxP), 0)).rgb;
    float3 meanRgb = 0.2 * (noisy.rgb + nL + nR + nU + nD);
    float3 diffRgb = noisy.rgb - meanRgb;

    float dX = g_Depth.Load(int3(clamp(p + int2(1, 0), int2(0, 0), maxP), 0)) - depth;
    float dY = g_Depth.Load(int3(clamp(p + int2(0, 1), int2(0, 0), maxP), 0)) - depth;
    float lum = dot(noisy.rgb, float3(0.2126, 0.7152, 0.0722));
    float var = dot(diffRgb, diffRgb);

    float3 logNoisy = log2(1.0 + max(noisy.rgb, 0.0)) * 0.25;
    float3 logMean  = log2(1.0 + max(meanRgb,   0.0)) * 0.25;
    float3 logDiff  = clamp(logNoisy - logMean, -1.0, 1.0);

    uint actBase = gidx * 4u;
    g_ActI8[actBase + 0u] = quantize_f4_to_s8x4(float4(logNoisy, clamp(lum, 0.0, 1.0)), 127.0);
    g_ActI8[actBase + 1u] = quantize_f4_to_s8x4(float4(logMean,  clamp(var, 0.0, 1.0)), 127.0);
    g_ActI8[actBase + 2u] = quantize_f4_to_s8x4(float4(normal,   saturate(depth)),      127.0);
    g_ActI8[actBase + 3u] = quantize_f4_to_s8x4(float4(logDiff,  clamp((dX + dY) * 16.0, -1.0, 1.0)), 127.0);
    GroupMemoryBarrierWithGroupSync();

    // Wave-uniform tile range so every lane in a Wave32 (NVIDIA) or Wave64 (AMD)
    // executes the exact same Matrix::Load / Multiply / Store coordinates:
    //   - Wave32: 2 waves in the 64-thread group, each wave processes 2 tiles of 16 pixels.
    //   - Wave64: 1 wave in the 64-thread group, processes all 4 tiles of 16 pixels.
    uint laneCount    = WaveGetLaneCount();
    uint waveIdx      = WaveReadLaneFirst(gidx) / laneCount;
    uint tilesPerWave = max(laneCount / 16u, 1u);
    uint firstTile    = waveIdx * tilesPerWave;

    // 3. Layer 1 (16x16 INT8 MMA on Tensor Cores, weights loaded from groupshared).
    Matrix<ComponentType::I8, 16, 16, MatrixUse::B, MatrixScope::Wave> W1 =
        Matrix<ComponentType::I8, 16, 16, MatrixUse::B, MatrixScope::Wave>::Load(
            g_W1, 0, 4, MatrixLayout::RowMajor);

    for (uint t1 = 0u; t1 < tilesPerWave; ++t1)
    {
        uint tile = firstTile + t1;
        Matrix<ComponentType::I8, 16, 16, MatrixUse::A, MatrixScope::Wave> X0 =
            Matrix<ComponentType::I8, 16, 16, MatrixUse::A, MatrixScope::Wave>::Load(
                g_ActI8, tile * 64u, 4, MatrixLayout::RowMajor);
        Matrix<ComponentType::I32, 16, 16, MatrixUse::Accumulator, MatrixScope::Wave> H1 =
            Multiply<ComponentType::I32>(X0, W1);
        H1.Store(g_AccI32, tile * 256u, 16, MatrixLayout::RowMajor);
    }
    GroupMemoryBarrierWithGroupSync();

    // Bias + ReLU + INT8 requantization for Layer 1 -> Layer 2.
    uint accBase = gidx * 16u;
    [unroll]
    for (uint g = 0u; g < 4u; ++g)
    {
        uint c = g * 4u;
        int v0 = clamp(max((g_AccI32[accBase + c + 0u] + g_B1[c + 0u]) >> 7, 0), 0, 127);
        int v1 = clamp(max((g_AccI32[accBase + c + 1u] + g_B1[c + 1u]) >> 7, 0), 0, 127);
        int v2 = clamp(max((g_AccI32[accBase + c + 2u] + g_B1[c + 2u]) >> 7, 0), 0, 127);
        int v3 = clamp(max((g_AccI32[accBase + c + 3u] + g_B1[c + 3u]) >> 7, 0), 0, 127);
        g_ActI8[actBase + g] = pack_s8x4(v0, v1, v2, v3);
    }
    GroupMemoryBarrierWithGroupSync();

    // 4. Layer 2 (16x16 INT8 MMA on Tensor Cores).
    Matrix<ComponentType::I8, 16, 16, MatrixUse::B, MatrixScope::Wave> W2 =
        Matrix<ComponentType::I8, 16, 16, MatrixUse::B, MatrixScope::Wave>::Load(
            g_W2, 0, 4, MatrixLayout::RowMajor);
    for (uint t2 = 0u; t2 < tilesPerWave; ++t2)
    {
        uint tile = firstTile + t2;
        Matrix<ComponentType::I8, 16, 16, MatrixUse::A, MatrixScope::Wave> X1 =
            Matrix<ComponentType::I8, 16, 16, MatrixUse::A, MatrixScope::Wave>::Load(
                g_ActI8, tile * 64u, 4, MatrixLayout::RowMajor);
        Matrix<ComponentType::I32, 16, 16, MatrixUse::Accumulator, MatrixScope::Wave> H2 =
            Multiply<ComponentType::I32>(X1, W2);
        H2.Store(g_AccI32, tile * 256u, 16, MatrixLayout::RowMajor);
    }
    GroupMemoryBarrierWithGroupSync();

    // Bias + ReLU + INT8 requantization for Layer 2 -> Layer 3.
    [unroll]
    for (uint g2 = 0u; g2 < 4u; ++g2)
    {
        uint c = g2 * 4u;
        int v0 = clamp(max((g_AccI32[accBase + c + 0u] + g_B2[c + 0u]) >> 7, 0), 0, 127);
        int v1 = clamp(max((g_AccI32[accBase + c + 1u] + g_B2[c + 1u]) >> 7, 0), 0, 127);
        int v2 = clamp(max((g_AccI32[accBase + c + 2u] + g_B2[c + 2u]) >> 7, 0), 0, 127);
        int v3 = clamp(max((g_AccI32[accBase + c + 3u] + g_B2[c + 3u]) >> 7, 0), 0, 127);
        g_ActI8[actBase + g2] = pack_s8x4(v0, v1, v2, v3);
    }
    GroupMemoryBarrierWithGroupSync();

    // 5. Layer 3 (output projection: 16x16 INT8 MMA on Tensor Cores).
    Matrix<ComponentType::I8, 16, 16, MatrixUse::B, MatrixScope::Wave> W3 =
        Matrix<ComponentType::I8, 16, 16, MatrixUse::B, MatrixScope::Wave>::Load(
            g_W3, 0, 4, MatrixLayout::RowMajor);
    for (uint t3 = 0u; t3 < tilesPerWave; ++t3)
    {
        uint tile = firstTile + t3;
        Matrix<ComponentType::I8, 16, 16, MatrixUse::A, MatrixScope::Wave> X2 =
            Matrix<ComponentType::I8, 16, 16, MatrixUse::A, MatrixScope::Wave>::Load(
                g_ActI8, tile * 64u, 4, MatrixLayout::RowMajor);
        Matrix<ComponentType::I32, 16, 16, MatrixUse::Accumulator, MatrixScope::Wave> Y =
            Multiply<ComponentType::I32>(X2, W3);
        Y.Store(g_AccI32, tile * 256u, 16, MatrixLayout::RowMajor);
    }
    GroupMemoryBarrierWithGroupSync();

    if (!inBounds)
    {
        return;
    }

    // 6. Decode residual denoised RGB + spatial blend weight and write HDR-safe output.
    float3 residual = float3(
        g_AccI32[accBase + 0u] + g_B3[0],
        g_AccI32[accBase + 1u] + g_B3[1],
        g_AccI32[accBase + 2u] + g_B3[2]
    ) * (1.0 / 16384.0);
    float alpha = saturate(0.5 + (float)(g_AccI32[accBase + 3u] + g_B3[3]) * (1.0 / 16384.0));
    float3 denoised = max(lerp(meanRgb, noisy.rgb, alpha) + residual, 0.0);
    denoised = soft_clamp_hdr(denoised, 16.0);

    g_Output[p] = float4(denoised, noisy.a);
}
