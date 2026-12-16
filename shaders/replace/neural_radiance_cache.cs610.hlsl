// Allan — Retail SM 6.10 DirectX Linear Algebra Neural Radiance Cache (NRC)
//
// Runs inside Allan Hybrid Zero-RT 2.0 (`LARP_NEURAL_RADIANCE_CACHE=1`) on hardware
// matrix cores (NVIDIA RTX 20/30/40/50 Tensor Cores, AMD RDNA 4, Intel Arc XMX) via
// retail Agility SDK 1.621 / SM 6.10 `dx::linalg::Matrix<ComponentType::F16, ...>`
// and `dx::linalg::MultiplyAdd<float16_t>`.
//
// Architecture:
//   - Half-res persistent temporal multi-bounce radiance cache (`g_prev` -> `g_out`).
//   - Depth-disocclusion rejection (`g_prev_depth` vs live `g_depth`) eliminates ghosting
//     on moving cars, pedestrians, and fast camera pans.
//   - 2-layer 16x16 FP16 Residual MLP (`W1` + ReLU + `W2`) evaluated inline on Tensor Cores
//     over (current C1 radiance, neighbor bounce radiance, world normal, albedo chroma,
//     log depth, temporal cache state) to synthesize rich multi-bounce indirect GI &
//     color bleeding without hardware RT traversal.
//
// Root signature matches `radiance_cascades.rs`:
//   - b0: 16x 32-bit root constants (CascadeParams)
//   - t0: g_color (full-res HDR)
//   - t1: g_depth (full-res depth)
//   - t2: g_albedo (full-res albedo)
//   - t3: g_normal (full-res G-Buffer RT1 gloss+oct24 normal)
//   - t4: g_c1 (half-res Cascade 1 radiance)
//   - t5: g_prev_cache (half-res previous frame NRC cache: rgb=radiance, a=prev_linear_z)
//   - t6: g_weights (1088-byte ByteAddressBuffer: W1 512B + W2 512B + B1 32B + B2 32B, 128B aligned)
//   - u0: g_out (half-res updated NRC cache: rgb=multi-bounce radiance, a=current_linear_z)
//
// Compile with DXC 1.10+:
//   dxc -nologo -T cs_6_10 -E main -HV 2021 -O3 -enable-16bit-types -Qstrip_reflect neural_radiance_cache.cs610.hlsl -Fo neural_radiance_cache.cs610.dxil

#include <dx/linalg.h>

using namespace dx::linalg;

cbuffer Params : register(b0)
{
    uint  g_full_w;
    uint  g_full_h;
    uint  g_half_w;
    uint  g_half_h;
    uint  g_cascade_idx;
    uint  g_depth_inverted;
    uint  g_has_upper;
    uint  g_oct24;
    float g_gi_intensity;
    float g_hdr_clamp;
    float g_ray_start;
    float g_ray_end;
    float g_pre_exposure;
    uint  g_hybrid_flags;
    float g_tan_half_fov;
    float g_ssr_intensity;
};

Texture2D<float4>   g_color      : register(t0);
Texture2D<float>    g_depth      : register(t1);
Texture2D<float4>   g_albedo     : register(t2);
Texture2D<float4>   g_normal     : register(t3);
Texture2D<float4>   g_c1         : register(t4);
Texture2D<float4>   g_prev_cache : register(t5);
ByteAddressBuffer   g_weights    : register(t6);
RWTexture2D<float4> g_out        : register(u0);

groupshared float16_t g_B1[16];
groupshared float16_t g_B2[16];

static float16_t unpack_f16_lo(uint packed) { return float16_t(f16tof32(packed & 0xFFFFu)); }
static float16_t unpack_f16_hi(uint packed) { return float16_t(f16tof32(packed >> 16u)); }

static bool is_sky(float d)
{
    return (g_depth_inverted != 0u) ? (d <= 1e-5) : (d >= 0.99999);
}

static float linearize_depth(float d)
{
    float z = (g_depth_inverted != 0u) ? max(d, 1e-5) : max(1.0 - d, 1e-5);
    return 1.0 / z;
}

static float3 oct24(float3 gba)
{
    uint3 b = (uint3)round(saturate(gba) * 255.0);
    uint p = b.x | (b.y << 8u) | (b.z << 16u);
    float2 e = float2((float)(p & 0xfffu), (float)((p >> 12u) & 0xfffu)) / 2047.5 - 1.0;
    float3 n = float3(e, 1.0 - abs(e.x) - abs(e.y));
    float t = saturate(-n.z);
    n.x -= n.x >= 0.0 ? t : -t;
    n.y -= n.y >= 0.0 ? t : -t;
    float l2 = dot(n, n);
    return (l2 > 1e-6) ? (n * rsqrt(l2)) : float3(0.0, 0.0, 1.0);
}

static float3 sanitize_rad(float3 c)
{
    float3 s = float3(
        (isfinite(c.r) && c.r > 0.0) ? min(c.r, 16.0) : 0.0,
        (isfinite(c.g) && c.g > 0.0) ? min(c.g, 16.0) : 0.0,
        (isfinite(c.b) && c.b > 0.0) ? min(c.b, 16.0) : 0.0
    );
    return s;
}

static float3 gather_c1_at(int2 hp, int2 hlim)
{
    int2 base = (hp / 2) * 2;
    float3 r0 = g_c1.Load(int3(clamp(base + int2(0, 0), int2(0, 0), hlim), 0)).rgb;
    float3 r1 = g_c1.Load(int3(clamp(base + int2(1, 0), int2(0, 0), hlim), 0)).rgb;
    float3 r2 = g_c1.Load(int3(clamp(base + int2(0, 1), int2(0, 0), hlim), 0)).rgb;
    float3 r3 = g_c1.Load(int3(clamp(base + int2(1, 1), int2(0, 0), hlim), 0)).rgb;
    return sanitize_rad((r0 + r1 + r2 + r3) * 0.25);
}

static vector<float16_t, 16> relu_f16(vector<float16_t, 16> v)
{
    vector<float16_t, 16> res;
    [unroll]
    for (int i = 0; i < 16; ++i)
    {
        res[i] = max(v[i], float16_t(0.0h));
    }
    return res;
}

[numthreads(8, 8, 1)]
void main(uint3 dtid : SV_DispatchThreadID, uint gidx : SV_GroupIndex)
{
    // Load FP16 bias vectors ONCE per threadgroup into groupshared.
    if (gidx < 8u)
    {
        uint p1 = g_weights.Load(1024u + gidx * 4u);
        uint p2 = g_weights.Load(1056u + gidx * 4u);
        g_B1[gidx * 2u]      = unpack_f16_lo(p1);
        g_B1[gidx * 2u + 1u] = unpack_f16_hi(p1);
        g_B2[gidx * 2u]      = unpack_f16_lo(p2);
        g_B2[gidx * 2u + 1u] = unpack_f16_hi(p2);
    }
    GroupMemoryBarrierWithGroupSync();

    if (dtid.x >= g_half_w || dtid.y >= g_half_h)
    {
        return;
    }

    int2 hp = int2(dtid.xy);
    int2 hlim = int2(int(g_half_w) - 1, int(g_half_h) - 1);
    int2 flim = int2(int(g_full_w) - 1, int(g_full_h) - 1);
    float2 full_scale = float2(float(g_full_w) / float(g_half_w), float(g_full_h) / float(g_half_h));
    int2 fp = clamp(int2((float2(hp) + 0.5) * full_scale), int2(0, 0), flim);

    float d0 = g_depth.Load(int3(fp, 0));
    if (is_sky(d0))
    {
        g_out[dtid.xy] = float4(0.0, 0.0, 0.0, 0.0);
        return;
    }

    float z0 = linearize_depth(d0);
    float3 c1_now = gather_c1_at(hp, hlim);
    float3 albedo = saturate(g_albedo.Load(int3(fp, 0)).rgb);
    float4 n_raw  = g_normal.Load(int3(fp, 0));
    float3 normal_ws = (g_oct24 != 0u) ? oct24(n_raw.gba) : normalize(n_raw.rgb * 2.0 - 1.0);

    // Depth-validated 5-tap spatial-temporal multi-bounce radiance history lookup.
    float4 prev_center = g_prev_cache.Load(int3(hp, 0));
    float prev_z = prev_center.a;
    float history_valid = (g_has_upper != 0u && prev_z > 0.01)
        ? exp(-abs(z0 - prev_z) / max(0.35, z0 * 0.14))
        : 0.0;
    float3 prev_rad = sanitize_rad(prev_center.rgb);

    // Sample 4 cardinal cached neighbors (2-px stride in half-res) for secondary bounce bleed.
    float3 bounce_sum = float3(0.0, 0.0, 0.0);
    float bounce_w = 0.0;
    const int2 nb[4] = { int2(2, 0), int2(-2, 0), int2(0, 2), int2(0, -2) };
    [unroll]
    for (uint i = 0u; i < 4u; ++i)
    {
        int2 np = clamp(hp + nb[i], int2(0, 0), hlim);
        float4 nc = g_prev_cache.Load(int3(np, 0));
        if (g_has_upper != 0u && nc.a > 0.01)
        {
            float dw = exp(-abs(z0 - nc.a) / max(0.85, z0 * 0.28));
            bounce_sum += sanitize_rad(nc.rgb) * dw;
            bounce_w += dw;
        }
    }
    float3 neigh_bounce = (bounce_w > 0.05) ? (bounce_sum / bounce_w) : c1_now;

    // Encode 16-channel FP16 feature vector (normalized by pre_exposure for HDR stability).
    float inv_exp = 1.0 / max(g_pre_exposure, 0.1);
    float3 c1_n = log2(1.0 + c1_now * inv_exp);
    float3 pv_n = log2(1.0 + prev_rad * inv_exp);
    float3 nb_n = log2(1.0 + neigh_bounce * inv_exp);

    vector<float16_t, 16> x0;
    x0[0]  = float16_t(c1_n.r);
    x0[1]  = float16_t(c1_n.g);
    x0[2]  = float16_t(c1_n.b);
    x0[3]  = float16_t(pv_n.r);
    x0[4]  = float16_t(pv_n.g);
    x0[5]  = float16_t(pv_n.b);
    x0[6]  = float16_t(nb_n.r);
    x0[7]  = float16_t(nb_n.g);
    x0[8]  = float16_t(nb_n.b);
    x0[9]  = float16_t(normal_ws.x);
    x0[10] = float16_t(normal_ws.y);
    x0[11] = float16_t(normal_ws.z);
    x0[12] = float16_t(albedo.r);
    x0[13] = float16_t(albedo.g);
    x0[14] = float16_t(albedo.b);
    x0[15] = float16_t(history_valid);

    vector<float16_t, 16> b1, b2;
    [unroll]
    for (int j = 0; j < 16; ++j)
    {
        b1[j] = g_B1[j];
        b2[j] = g_B2[j];
    }

    // Retail SM 6.10 DirectX Linear Algebra Tensor Core MLP evaluation (16x16 FP16).
    using Mat16 = Matrix<ComponentType::F16, 16, 16, MatrixUse::A, MatrixScope::Thread>;
    Mat16 W1 = Mat16::Load<MatrixLayout::RowMajor, 128>(g_weights, 0u,   32u);
    Mat16 W2 = Mat16::Load<MatrixLayout::RowMajor, 128>(g_weights, 512u, 32u);

    vector<float16_t, 16> h1 = relu_f16(MultiplyAdd<float16_t>(W1, x0, b1));
    vector<float16_t, 16> y  = MultiplyAdd<float16_t>(W2, h1, b2);

    // Decode multi-bounce residual & adaptive temporal blend weight.
    float3 mlp_log = max(float3((float)y[0], (float)y[1], (float)y[2]), 0.0);
    float3 mlp_rad = (exp2(min(mlp_log, 4.5)) - 1.0) * g_pre_exposure;
    float  temporal_k = clamp(0.76 * history_valid + saturate((float)y[3]) * 0.12 * history_valid, 0.0, 0.86);

    // Secondary diffuse bounce feedback (albedo-tinted neighbor radiance, energy-capped).
    float3 bounce_fill = neigh_bounce * lerp(float3(0.42, 0.42, 0.42), albedo, 0.55) * 0.34;
    float3 instant_rad = c1_now + bounce_fill * history_valid;
    float3 neural_rad  = lerp(instant_rad, mlp_rad, 0.35);
    float3 cached_rad  = lerp(neural_rad, prev_rad, temporal_k);

    g_out[dtid.xy] = float4(sanitize_rad(cached_rad), z0);
}
