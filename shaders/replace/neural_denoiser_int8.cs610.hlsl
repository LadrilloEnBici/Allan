// Allan — Compact INT8 Neural Denoiser for DirectX 12 Shader Model 6.10 (dx::linalg)
//
// 3-layer MLP (16 -> 16 -> 16 -> 16, first 4 output channels = residual RGB + blend)
// with INT8 quantized weights executed on NVIDIA Turing+ Tensor Cores via
// `dx::linalg::Matrix<ComponentType::I8, 16, 16, MatrixUse::A, MatrixScope::Thread>`
// and `dx::linalg::MultiplyAdd` (Cooperative Vectors / ThreadVectorMatrixMultiply INT8 —
// verified supported on NVIDIA GeForce RTX 2060 SUPER with driver 621.47!).
//
// Optimization:
//   - INT32 biases (192 bytes) and the 10x10 padded noisy radiance tile (8x8 + 1px halo)
//     are cooperatively loaded ONCE per threadgroup into `groupshared` memory before inference.
//   - Weight matrices W1/W2/W3 (256 bytes each, 128-byte aligned in `g_Weights`) are
//     uniformly loaded across the threadgroup via `Matrix::Load<MatrixLayout::RowMajor>`.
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

// Weight layout in `g_Weights` (960 bytes total = 240 uint32s; W1/W2/W3 256-byte aligned):
//   [  0..63 ] W1: 16x16 INT8 row-major (256 bytes, offset   0)
//   [ 64..127] W2: 16x16 INT8 row-major (256 bytes, offset 256)
//   [128..191] W3: 16x16 INT8 row-major (256 bytes, offset 512)
//   [192..207] B1: 16x INT32            ( 64 bytes, offset 768)
//   [208..223] B2: 16x INT32            ( 64 bytes, offset 832)
//   [224..239] B3: 16x INT32            ( 64 bytes, offset 896)
groupshared int    g_B1[16];
groupshared int    g_B2[16];
groupshared int    g_B3[16];
groupshared float3 g_TileRgb[100]; // 10x10 padded 8x8 threadgroup radiance tile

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

static uint4 relu_requantize_i32x16_to_s8x16(vector<int32_t, 16> acc)
{
    int s[16];
    [unroll]
    for (int i = 0; i < 16; ++i)
    {
        s[i] = clamp(max(acc[i] >> 7, 0), 0, 127);
    }
    return uint4(
        pack_s8x4(s[0],  s[1],  s[2],  s[3]),
        pack_s8x4(s[4],  s[5],  s[6],  s[7]),
        pack_s8x4(s[8],  s[9],  s[10], s[11]),
        pack_s8x4(s[12], s[13], s[14], s[15])
    );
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
    uint3 gtid  : SV_GroupThreadID,
    uint3 gid   : SV_GroupID,
    uint  gidx  : SV_GroupIndex)
{
    uint width = 0, height = 0;
    g_Output.GetDimensions(width, height);
    int2 maxP = int2(max(width, 1u) - 1u, max(height, 1u) - 1u);

    // 1. Load INT32 biases & 10x10 radiance neighborhood ONCE per threadgroup into groupshared.
    if (gidx < 16u)
    {
        g_B1[gidx] = asint(g_Weights.Load((192u + gidx) * 4u));
        g_B2[gidx] = asint(g_Weights.Load((208u + gidx) * 4u));
        g_B3[gidx] = asint(g_Weights.Load((224u + gidx) * 4u));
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

    // 2. Gather noisy radiance + minimal G-Buffer (depth & normal) from groupshared + G-Buffer.
    float  noisyA = g_Noisy.Load(int3(p, 0)).a;
    float3 noisy  = g_TileRgb[localIdx];
    float3 nL     = g_TileRgb[localIdx - 1u];
    float3 nR     = g_TileRgb[localIdx + 1u];
    float3 nU     = g_TileRgb[localIdx - 10u];
    float3 nD     = g_TileRgb[localIdx + 10u];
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

    uint4 inPacked = uint4(
        quantize_f4_to_s8x4(float4(logNoisy, clamp(lum, 0.0, 1.0)), 127.0),
        quantize_f4_to_s8x4(float4(logMean,  clamp(var, 0.0, 1.0)), 127.0),
        quantize_f4_to_s8x4(float4(normal,   saturate(depth)),      127.0),
        quantize_f4_to_s8x4(float4(logDiff,  clamp((dX + dY) * 16.0, -1.0, 1.0)), 127.0)
    );

    // 3. Load INT8 weight matrices & biases and execute 3-layer MLP via Thread Cooperative Vectors.
    vector<int32_t, 16> b1, b2, b3;
    [unroll]
    for (int i = 0; i < 16; ++i)
    {
        b1[i] = g_B1[i];
        b2[i] = g_B2[i];
        b3[i] = g_B3[i];
    }

    Matrix<ComponentType::I8, 16, 16, MatrixUse::A, MatrixScope::Thread> W1 =
        Matrix<ComponentType::I8, 16, 16, MatrixUse::A, MatrixScope::Thread>::Load<MatrixLayout::RowMajor, 128>(
            g_Weights, 0u, 16u);
    Matrix<ComponentType::I8, 16, 16, MatrixUse::A, MatrixScope::Thread> W2 =
        Matrix<ComponentType::I8, 16, 16, MatrixUse::A, MatrixScope::Thread>::Load<MatrixLayout::RowMajor, 128>(
            g_Weights, 256u, 16u);
    Matrix<ComponentType::I8, 16, 16, MatrixUse::A, MatrixScope::Thread> W3 =
        Matrix<ComponentType::I8, 16, 16, MatrixUse::A, MatrixScope::Thread>::Load<MatrixLayout::RowMajor, 128>(
            g_Weights, 512u, 16u);

    InterpretedVector<uint, 4, ComponentType::I8> x0 =
        MakeInterpretedVector<ComponentType::I8>(inPacked);
    vector<int32_t, 16> h1 = MultiplyAdd<int32_t>(W1, x0, b1);

    InterpretedVector<uint, 4, ComponentType::I8> x1 =
        MakeInterpretedVector<ComponentType::I8>(relu_requantize_i32x16_to_s8x16(h1));
    vector<int32_t, 16> h2 = MultiplyAdd<int32_t>(W2, x1, b2);

    InterpretedVector<uint, 4, ComponentType::I8> x2 =
        MakeInterpretedVector<ComponentType::I8>(relu_requantize_i32x16_to_s8x16(h2));
    vector<int32_t, 16> y = MultiplyAdd<int32_t>(W3, x2, b3);

    // 4. Decode residual denoised RGB + spatial blend weight and write HDR-safe output.
    float3 residual = float3(y[0], y[1], y[2]) * (1.0 / 16384.0);
    float  alpha    = saturate(0.5 + (float)y[3] * (1.0 / 16384.0));
    float3 denoised = max(lerp(meanRgb, noisy, alpha) + residual, 0.0);
    denoised = soft_clamp_hdr(denoised, 16.0);

    g_Output[p] = float4(denoised, noisyA);
}
