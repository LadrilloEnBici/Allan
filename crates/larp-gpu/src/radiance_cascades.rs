//! Native D3D12 **Screen-Space Radiance Cascades 2.5D (SSRC)** GI replacement
//! (`LARP_RT_BYPASS=radiance_cascades`).
//!
//! Runs directly on the title's command list right before DLSS/FSR upscaling
//! using the live pre-tonemap linear HDR `color`, full-resolution `depth`, and
//! GTA VI's live G-Buffer (`albedo` + 24-bit octahedral world-space `normals`)
//! tracked by [`crate::rr::gbuffer`].
//!
//! # 4-Level Radiance Cascades Layout (zero stochastic noise, ~5 MB VRAM)
//! - **Cascade 3** (8×8 half-res probe grid, 64 angular directions/probe,
//!   48–220 px screen-space raymarch + hemispheric sky/ground dome fallback)
//!   → writes `cascade_a` (`RGBA16F`: RGB radiance, A transmittance).
//! - **Cascade 2** (4×4 probe grid, 16 directions/probe, 16–48 px raymarch,
//!   merges bilinearly with Cascade 3 when transmittance > 0) → writes `cascade_b`.
//! - **Cascade 1** (2×2 probe grid, 4 directions/probe, 4–16 px raymarch,
//!   merges bilinearly with Cascade 2) → writes `cascade_a`.
//! - **Cascade 0 + Bilateral Composite** (full resolution): gathers the 4
//!   surrounding C1 probes weighted by full-res decoded `oct24` normal + depth
//!   edge awareness, adds 4 short-range 0–4 px contact-GI / AO taps, scales by
//!   `DiffuseAlbedo * GI_INTENSITY`, applies smooth Reinhard **HDR Soft-Clamp
//!   (`MAX_GI`)** so Vice City neon and sunlit walls never trigger auto-exposure
//!   or bloom blowouts, and writes to our own `lit_out` UAV→SRV scratch texture
//!   handed to DLSS/FSR (leaving the title's original `color` read-only).
//!
//! When `LARP_RT_BYPASS` is not `radiance_cascades`, [`active()`] returns
//! `false` via a cached `OnceLock` and zero VRAM or GPU work is spent.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

use crate::barriers::{ACCESS_SHADER_RESOURCE, LAYOUT_UNORDERED_ACCESS};
use crate::host::HostList;

const GROUP_DIM: u32 = 8;
/// 6 descriptors per pass (5 SRVs + 1 UAV) * 4 passes = 24 descriptors/frame.
/// 384 descriptors = 16 frames in flight without ring overwrite.
const PASS_DESCRIPTORS: u32 = 6;
const RING_SLOTS: u32 = 64;
const TOTAL_DESCRIPTORS: u32 = PASS_DESCRIPTORS * RING_SLOTS;
const FIRST: [u32; 6] = [0; 6];
const CASCADE_FORMAT: DXGI_FORMAT = DXGI_FORMAT_R16G16B16A16_FLOAT;

#[derive(Clone, Copy, Debug)]
struct RcConfig {
    active: bool,
    gi_intensity: f32,
    hdr_clamp: f32,
}

static LIVE_INIT: OnceLock<()> = OnceLock::new();
static LIVE_ACTIVE: AtomicBool = AtomicBool::new(false);
static LIVE_HEMISPHERIC: AtomicBool = AtomicBool::new(false);
static LIVE_GI_INTENSITY: AtomicU32 = AtomicU32::new(0x3d75_c28f); // 0.06f32
static LIVE_HDR_CLAMP: AtomicU32 = AtomicU32::new(0x3e19_999a); // 0.15f32

fn ensure_init() {
    LIVE_INIT.get_or_init(|| {
        let mode = std::env::var("LARP_RT_BYPASS")
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        let active = matches!(mode.as_str(), "radiance_cascades" | "rc" | "ssrc");
        let hemispheric = matches!(mode.as_str(), "hemispheric" | "hemi");
        let gi_intensity = std::env::var("LARP_RT_BYPASS_GI_INTENSITY")
            .ok()
            .and_then(|s| s.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite())
            .unwrap_or(0.06)
            .clamp(0.01, 0.25);
        let hdr_clamp = std::env::var("LARP_RT_BYPASS_HDR_CLAMP")
            .ok()
            .and_then(|s| s.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite())
            .unwrap_or(0.15)
            .clamp(0.05, 0.50);
        LIVE_ACTIVE.store(active, Relaxed);
        LIVE_HEMISPHERIC.store(hemispheric, Relaxed);
        LIVE_GI_INTENSITY.store(gi_intensity.to_bits(), Relaxed);
        LIVE_HDR_CLAMP.store(hdr_clamp.to_bits(), Relaxed);
        if active {
            tracing::info!(
                gi_intensity,
                hdr_clamp,
                "radiance cascades: 2.5D Screen-Space Radiance Cascades active (4 levels, half-res RGBA16F; skipping RTAS ray dispatches)"
            );
        } else if hemispheric {
            tracing::info!(
                gi_intensity,
                hdr_clamp,
                "RT Bypass: Hemispheric fallback active (skipping RTAS ray dispatches)"
            );
        }
    });
}

fn config() -> RcConfig {
    ensure_init();
    RcConfig {
        active: LIVE_ACTIVE.load(Relaxed),
        gi_intensity: f32::from_bits(LIVE_GI_INTENSITY.load(Relaxed)).clamp(0.01, 0.25),
        hdr_clamp: f32::from_bits(LIVE_HDR_CLAMP.load(Relaxed)).clamp(0.05, 0.50),
    }
}

/// Whether Screen-Space Radiance Cascades 2.5D is enabled (`LARP_RT_BYPASS=radiance_cascades`).
pub fn active() -> bool {
    config().active
}

/// Whether Hemispheric RT Bypass is enabled (`LARP_RT_BYPASS=hemispheric`).
pub fn hemispheric_active() -> bool {
    ensure_init();
    LIVE_HEMISPHERIC.load(Relaxed)
}

/// Toggles Screen-Space Radiance Cascades 2.5D live from the in-game settings menu.
pub fn ask_active(on: bool) {
    ensure_init();
    LIVE_ACTIVE.store(on, Relaxed);
}

/// Toggles Hemispheric RT Bypass live from the in-game settings menu.
pub fn ask_hemispheric(on: bool) {
    ensure_init();
    LIVE_HEMISPHERIC.store(on, Relaxed);
}

/// Updates linear GI intensity (`0.01..=0.25`) live from the in-game settings menu.
pub fn ask_gi_intensity(value: f32) {
    ensure_init();
    let v = if value.is_finite() { value.clamp(0.01, 0.25) } else { 0.06 };
    LIVE_GI_INTENSITY.store(v.to_bits(), Relaxed);
}

/// Updates HDR soft-clamp (`0.05..=0.50`) live from the in-game settings menu.
pub fn ask_hdr_clamp(value: f32) {
    ensure_init();
    let v = if value.is_finite() { value.clamp(0.05, 0.50) } else { 0.15 };
    LIVE_HDR_CLAMP.store(v.to_bits(), Relaxed);
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CascadeParams {
    full_w: u32,
    full_h: u32,
    half_w: u32,
    half_h: u32,
    cascade_idx: u32, // 3, 2, or 1
    depth_inverted: u32,
    has_upper: u32,
    oct24: u32,
    gi_intensity: f32,
    hdr_clamp: f32,
    ray_start: f32,
    ray_end: f32,
    pre_exposure: f32,
}

const CONSTANTS: u32 = (size_of::<CascadeParams>() / 4) as u32;
const _: () = assert!(CONSTANTS == 13);

const CASCADE_HLSL: &str = r#"
cbuffer Params : register(b0) {
    uint g_full_w;
    uint g_full_h;
    uint g_half_w;
    uint g_half_h;
    uint g_cascade_idx;
    uint g_depth_inverted;
    uint g_has_upper;
    uint g_oct24;
    float g_gi_intensity;
    float g_hdr_clamp;
    float g_ray_start;
    float g_ray_end;
    float g_pre_exposure;
};

Texture2D<float4> g_color  : register(t0);
Texture2D<float>  g_depth  : register(t1);
Texture2D<float4> g_albedo : register(t2);
Texture2D<float4> g_normal : register(t3);
Texture2D<float4> g_upper  : register(t4);
RWTexture2D<float4> g_out  : register(u0);

float3 sanitize_hdr(float3 c) {
    float3 s = float3(
        (isfinite(c.r) && c.r > 0.0) ? min(c.r, 16.0) : 0.0,
        (isfinite(c.g) && c.g > 0.0) ? min(c.g, 16.0) : 0.0,
        (isfinite(c.b) && c.b > 0.0) ? min(c.b, 16.0) : 0.0
    );
    // Compress by peak channel & gently desaturate extreme emissives (tail lights,
    // neon signs) so screen-space cascade bounces never bloom into intense red flares.
    float peak = max(s.r, max(s.g, s.b));
    float luma = dot(s, float3(0.2126, 0.7152, 0.0722));
    float3 balanced = lerp(float3(luma, luma, luma), s, 0.65);
    float cap = max(1.25 * g_pre_exposure, 0.25);
    float scale = (peak > 1e-4) ? (min(peak, cap) / (peak * (1.0 + peak / cap))) : 0.0;
    return balanced * scale;
}

float linearize_depth(float d) {
    // Handles both inverted-Z (near=1, far=0; GTA VI default) and standard-Z cleanly.
    float z = (g_depth_inverted != 0u) ? max(d, 1e-5) : max(1.0 - d, 1e-5);
    return 1.0 / z;
}

bool is_sky(float d) {
    return (g_depth_inverted != 0u) ? (d <= 1e-5) : (d >= 0.99999);
}

float3 hemispheric_dome(float2 dir) {
    // Upward screen direction samples cool tropical sky; downward samples warm Vice ground bounce.
    // Scaled by title pre-exposure so synthetic sky/ground fill matches scene-referred HDR color.
    float up = saturate(-dir.y * 0.5 + 0.5);
    const float3 sky_col = float3(0.45, 0.64, 0.94);
    const float3 gnd_col = float3(0.32, 0.26, 0.22);
    return lerp(gnd_col, sky_col, up) * g_pre_exposure;
}

float4 sample_upper_probe(int2 upper_probe, int2 upper_grid, uint upper_stride, uint dir_idx) {
    int2 p = clamp(upper_probe, int2(0, 0), upper_grid - 1);
    uint ux = dir_idx % upper_stride;
    uint uy = dir_idx / upper_stride;
    int2 tc = p * int(upper_stride) + int2(ux, uy);
    tc = clamp(tc, int2(0, 0), int2(int(g_half_w) - 1, int(g_half_h) - 1));
    return g_upper.Load(int3(tc, 0));
}

[numthreads(8, 8, 1)]
void main(uint3 tid : SV_DispatchThreadID) {
    if (tid.x >= g_half_w || tid.y >= g_half_h) {
        return;
    }
    uint stride = 1u << g_cascade_idx; // C3=8 (64 dirs), C2=4 (16 dirs), C1=2 (4 dirs)
    uint num_dirs = stride * stride;
    uint2 probe = tid.xy / stride;
    uint2 local_xy = tid.xy - probe * stride;
    uint dir_idx = local_xy.y * stride + local_xy.x;

    // Probe center in full-res pixel space.
    float2 half_center = (float2(probe) + 0.5) * float(stride);
    float2 full_scale = float2(float(g_full_w) / float(g_half_w), float(g_full_h) / float(g_half_h));
    float2 origin_px = half_center * full_scale;
    int2 origin_i = clamp(int2(origin_px), int2(0, 0), int2(int(g_full_w) - 1, int(g_full_h) - 1));

    float d0 = g_depth.Load(int3(origin_i, 0));
    if (is_sky(d0)) {
        g_out[tid.xy] = float4(0.0, 0.0, 0.0, 1.0);
        return;
    }
    float z0 = linearize_depth(d0);

    // Uniform angular bin center for this cascade direction.
    float angle = (float(dir_idx) + 0.5) * (6.28318530718 / float(num_dirs));
    float2 dir = float2(cos(angle), sin(angle));

    // Raymarch interval [g_ray_start, g_ray_end] in full-res pixels.
    uint steps = (g_cascade_idx == 3u) ? 6u : ((g_cascade_idx == 2u) ? 5u : 4u);
    float3 radiance = float3(0.0, 0.0, 0.0);
    float transmittance = 1.0;

    [unroll]
    for (uint s = 0u; s < 6u; ++s) {
        if (s >= steps) break;
        float t = lerp(g_ray_start, g_ray_end, (float(s) + 0.5) / float(steps));
        float2 sample_px = origin_px + dir * t;
        if (sample_px.x < 0.0 || sample_px.y < 0.0 || sample_px.x >= float(g_full_w) || sample_px.y >= float(g_full_h)) {
            break;
        }
        int2 si = int2(sample_px);
        float ds = g_depth.Load(int3(si, 0));
        if (is_sky(ds)) {
            // Unoccluded sky sightline on far cascade contributes cool sky light.
            if (g_cascade_idx == 3u) {
                radiance = hemispheric_dome(dir);
                transmittance = 0.0;
                break;
            }
            continue;
        }
        float zs = linearize_depth(ds);
        // Thickness-bounded screen-space occlusion test with positive near-field bias so
        // rays starting on the character's own torso/shadows do not self-intersect at dz ~ 0.
        float dz = z0 - zs;
        float min_bias = max(0.06, z0 * 0.03);
        float thickness = max(0.45, z0 * 0.16);
        if (dz > min_bias && dz < thickness) {
            float3 lit = sanitize_hdr(g_color.Load(int3(si, 0)).rgb);
            float dist_atten = 1.0 / (1.0 + t * 0.015);
            float luma = dot(lit, float3(0.2126, 0.7152, 0.0722));
            if (luma < 0.02 * g_pre_exposure) {
                // Dark / shadowed occluder: apply soft contact occlusion instead of hard black
                // so sky dome and upper cascades still bounce soft indirect light onto the player.
                radiance += lit * dist_atten * transmittance;
                transmittance *= 0.48;
                if (transmittance < 0.12) {
                    break;
                }
            } else {
                radiance += lit * dist_atten * transmittance;
                transmittance = 0.0;
                break;
            }
        }
    }

    if (transmittance > 0.001) {
        if (g_has_upper != 0u) {
            // Bilinearly merge 4 corresponding angular rays from the 4 surrounding upper probes.
            uint upper_stride = stride * 2u;
            int2 upper_grid = max(int2(int(g_half_w / upper_stride), int(g_half_h / upper_stride)), int2(1, 1));
            float2 upper_f = (float2(probe) + 0.5) * 0.5 - 0.5;
            int2 p00 = int2(floor(upper_f));
            float2 frac_p = saturate(upper_f - float2(p00));

            float4 merged = float4(0.0, 0.0, 0.0, 0.0);
            [unroll]
            for (uint sub = 0u; sub < 4u; ++sub) {
                uint udir = dir_idx * 4u + sub;
                float4 c00 = sample_upper_probe(p00 + int2(0, 0), upper_grid, upper_stride, udir);
                float4 c10 = sample_upper_probe(p00 + int2(1, 0), upper_grid, upper_stride, udir);
                float4 c01 = sample_upper_probe(p00 + int2(0, 1), upper_grid, upper_stride, udir);
                float4 c11 = sample_upper_probe(p00 + int2(1, 1), upper_grid, upper_stride, udir);
                float4 bi = lerp(lerp(c00, c10, frac_p.x), lerp(c01, c11, frac_p.x), frac_p.y);
                merged += bi * 0.25;
            }
            radiance += merged.rgb * transmittance;
            transmittance *= merged.a;
        } else {
            // Top cascade (C3): fill remaining unoccluded ray energy with calibrated hemispheric dome.
            radiance += hemispheric_dome(dir) * transmittance;
            transmittance = 0.0;
        }
    }

    g_out[tid.xy] = float4(radiance, transmittance);
}
"#;

const COMPOSITE_HLSL: &str = r#"
cbuffer Params : register(b0) {
    uint g_full_w;
    uint g_full_h;
    uint g_half_w;
    uint g_half_h;
    uint g_cascade_idx;
    uint g_depth_inverted;
    uint g_has_upper;
    uint g_oct24;
    float g_gi_intensity;
    float g_hdr_clamp;
    float g_ray_start;
    float g_ray_end;
    float g_pre_exposure;
};

Texture2D<float4> g_color  : register(t0);
Texture2D<float>  g_depth  : register(t1);
Texture2D<float4> g_albedo : register(t2);
Texture2D<float4> g_normal : register(t3);
Texture2D<float4> g_c1     : register(t4);
RWTexture2D<float4> g_out  : register(u0);

float3 oct24(float3 gba) {
    uint3 b = (uint3)round(saturate(gba) * 255.0);
    uint p = b.x | (b.y << 8) | (b.z << 16);
    float2 e = float2((float)(p & 0xfff), (float)((p >> 12) & 0xfff)) / 2047.5 - 1.0;
    float3 n = float3(e, 1.0 - abs(e.x) - abs(e.y));
    float t = saturate(-n.z);
    n.x -= n.x >= 0.0 ? t : -t;
    n.y -= n.y >= 0.0 ? t : -t;
    float l2 = dot(n, n);
    return (l2 > 1e-6) ? (n * rsqrt(l2)) : float3(0.0, 0.0, 1.0);
}

bool is_sky(float d) {
    return (g_depth_inverted != 0u) ? (d <= 1e-5) : (d >= 0.99999);
}

float linearize_depth(float d) {
    float z = (g_depth_inverted != 0u) ? max(d, 1e-5) : max(1.0 - d, 1e-5);
    return 1.0 / z;
}

float3 soft_clamp_hdr(float3 color, float max_val) {
    float3 c = max(color, 0.0);
    float m = max(max_val, 1e-4);
    float3 compressed = c / (1.0 + c / m);
    return min(compressed, m);
}

float3 gather_c1_probe(int2 probe, int2 grid) {
    int2 p = clamp(probe, int2(0, 0), grid - 1);
    int2 base = p * 2;
    int2 lim = int2(int(g_half_w) - 1, int(g_half_h) - 1);
    float3 r0 = g_c1.Load(int3(clamp(base + int2(0, 0), int2(0, 0), lim), 0)).rgb;
    float3 r1 = g_c1.Load(int3(clamp(base + int2(1, 0), int2(0, 0), lim), 0)).rgb;
    float3 r2 = g_c1.Load(int3(clamp(base + int2(0, 1), int2(0, 0), lim), 0)).rgb;
    float3 r3 = g_c1.Load(int3(clamp(base + int2(1, 1), int2(0, 0), lim), 0)).rgb;
    return (r0 + r1 + r2 + r3) * 0.25;
}

[numthreads(8, 8, 1)]
void main(uint3 tid : SV_DispatchThreadID) {
    if (tid.x >= g_full_w || tid.y >= g_full_h) {
        return;
    }
    int2 pos = int2(tid.xy);
    float4 src = g_color.Load(int3(pos, 0));
    float d0 = g_depth.Load(int3(pos, 0));
    if (is_sky(d0)) {
        g_out[tid.xy] = src;
        return;
    }

    float3 albedo = saturate(g_albedo.Load(int3(pos, 0)).rgb);
    float4 n_raw = g_normal.Load(int3(pos, 0));
    float3 normal_ws = (g_oct24 != 0u) ? oct24(n_raw.gba) : normalize(n_raw.rgb * 2.0 - 1.0);
    // Dominant upward hemisphere weight (Z-up in RAGE world space).
    float up = saturate(normal_ws.z * 0.5 + 0.5);

    // Depth-aware bilateral gather of the 4 surrounding C1 probes.
    int2 c1_grid = max(int2(int(g_half_w / 2u), int(g_half_h / 2u)), int2(1, 1));
    float2 uv = (float2(tid.xy) + 0.5) / float2(float(g_full_w), float(g_full_h));
    float2 pf = uv * float2(c1_grid) - 0.5;
    int2 p00 = int2(floor(pf));
    float2 f = saturate(pf - float2(p00));
    float z0 = linearize_depth(d0);

    float3 sum_rad = float3(0.0, 0.0, 0.0);
    float sum_w = 0.0;
    const int2 offs[4] = { int2(0, 0), int2(1, 0), int2(0, 1), int2(1, 1) };
    const float bw[4] = { (1.0 - f.x) * (1.0 - f.y), f.x * (1.0 - f.y), (1.0 - f.x) * f.y, f.x * f.y };
    [unroll]
    for (uint i = 0u; i < 4u; ++i) {
        int2 pr = clamp(p00 + offs[i], int2(0, 0), c1_grid - 1);
        int2 probe_full = clamp(int2((float2(pr) + 0.5) / float2(c1_grid) * float2(float(g_full_w), float(g_full_h))),
                                int2(0, 0), int2(int(g_full_w) - 1, int(g_full_h) - 1));
        float zp = linearize_depth(g_depth.Load(int3(probe_full, 0)));
        float dw = exp(-abs(z0 - zp) / max(0.25, z0 * 0.12));
        float w = bw[i] * max(dw, 0.02);
        sum_rad += gather_c1_probe(pr, c1_grid) * w;
        sum_w += w;
    }
    float3 cascade_irrad = sum_rad / max(sum_w, 1e-4);

    // Cascade 0 short-range contact occlusion & local color bounce (4 taps at 3 px).
    float contact_vis = 0.0;
    const int2 c0_dirs[4] = { int2(3, 0), int2(-3, 0), int2(0, 3), int2(0, -3) };
    [unroll]
    for (uint k = 0u; k < 4u; ++k) {
        int2 sp = clamp(pos + c0_dirs[k], int2(0, 0), int2(int(g_full_w) - 1, int(g_full_h) - 1));
        float zs = linearize_depth(g_depth.Load(int3(sp, 0)));
        float occ = saturate((z0 - zs) / max(0.18, z0 * 0.06));
        contact_vis += (1.0 - occ * 0.55) * 0.25;
    }

    // Calibrated hemispheric ambient floor for interiors & normal orientation (pre-exposed).
    const float3 sky_tint = float3(0.36, 0.50, 0.74);
    const float3 gnd_tint = float3(0.24, 0.20, 0.17);
    const float3 interior_floor = float3(0.10, 0.10, 0.11);
    float3 hemi = max(lerp(gnd_tint, sky_tint, up), interior_floor) * g_pre_exposure;

    float3 combined_irrad = (cascade_irrad * 0.72 + hemi * 0.28) * contact_vis;
    // Shadow-adaptive mask: inject indirect GI mainly into shadows & interiors so
    // already sunlit surfaces and neon never overexpose or trigger auto-exposure/bloom.
    float src_luma = max(dot(max(src.rgb, 0.0), float3(0.2126, 0.7152, 0.0722)), 0.0) / max(g_pre_exposure, 0.05);
    float shadow_mask = 1.0 / (1.0 + src_luma * 3.5);
    float3 diffuse_albedo = max(albedo, float3(0.06, 0.06, 0.06));
    float3 gi_linear = combined_irrad * diffuse_albedo * (g_gi_intensity * 1.25) * shadow_mask;
    float3 gi_safe = soft_clamp_hdr(gi_linear, g_hdr_clamp * g_pre_exposure);

    g_out[tid.xy] = float4(src.rgb + gi_safe, src.a);
}
"#;

struct Targets {
    full_w: u32,
    full_h: u32,
    half_w: u32,
    half_h: u32,
    color_format: DXGI_FORMAT,
    cascade_a: ID3D12Resource,
    cascade_b: ID3D12Resource,
    lit_out: ID3D12Resource,
    lit_out_is_srv: bool,
}

struct Pass {
    root: ID3D12RootSignature,
    cascade_pso: ID3D12PipelineState,
    composite_pso: ID3D12PipelineState,
    views: ID3D12DescriptorHeap,
    cpu: usize,
    gpu: u64,
    step: u32,
    next: AtomicU32,
    targets: Mutex<Option<Targets>>,
}

static PASS: OnceLock<Option<Pass>> = OnceLock::new();
static GIVEN_UP: OnceLock<String> = OnceLock::new();
static FRAMES_RUN: AtomicU64 = AtomicU64::new(0);
static GBUF_MISSES: AtomicU64 = AtomicU64::new(0);

/// Releases cached ping-pong / composite targets when the host GPU is settled
/// (e.g. during an upscaler resolution reset) so old-resolution VRAM is freed
/// cleanly without colliding with in-flight command lists.
pub(crate) fn release_targets() {
    if let Some(Some(pass)) = PASS.get() {
        *pass.targets.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

fn give_up(why: String) {
    if GIVEN_UP.set(why.clone()).is_ok() {
        tracing::warn!("radiance cascades: disabled for this run: {why}");
    }
}

fn depth_srv_format(fmt: DXGI_FORMAT) -> Option<DXGI_FORMAT> {
    match fmt {
        DXGI_FORMAT_D32_FLOAT | DXGI_FORMAT_R32_TYPELESS | DXGI_FORMAT_R32_FLOAT => {
            Some(DXGI_FORMAT_R32_FLOAT)
        }
        DXGI_FORMAT_D24_UNORM_S8_UINT
        | DXGI_FORMAT_R24G8_TYPELESS
        | DXGI_FORMAT_R24_UNORM_X8_TYPELESS => Some(DXGI_FORMAT_R24_UNORM_X8_TYPELESS),
        DXGI_FORMAT_D32_FLOAT_S8X24_UINT
        | DXGI_FORMAT_R32G8X24_TYPELESS
        | DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS => Some(DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS),
        DXGI_FORMAT_D16_UNORM | DXGI_FORMAT_R16_TYPELESS | DXGI_FORMAT_R16_UNORM => {
            Some(DXGI_FORMAT_R16_UNORM)
        }
        _ => None,
    }
}

fn color_srv_format(res_fmt: DXGI_FORMAT, view_fmt: u32) -> DXGI_FORMAT {
    if res_fmt == DXGI_FORMAT_R8G8B8A8_TYPELESS {
        if view_fmt == DXGI_FORMAT_R8G8B8A8_UNORM_SRGB.0 as u32 {
            DXGI_FORMAT_R8G8B8A8_UNORM_SRGB
        } else {
            DXGI_FORMAT_R8G8B8A8_UNORM
        }
    } else if res_fmt == DXGI_FORMAT_B8G8R8A8_TYPELESS {
        if view_fmt == DXGI_FORMAT_B8G8R8A8_UNORM_SRGB.0 as u32 {
            DXGI_FORMAT_B8G8R8A8_UNORM_SRGB
        } else {
            DXGI_FORMAT_B8G8R8A8_UNORM
        }
    } else if res_fmt == DXGI_FORMAT_R16G16B16A16_TYPELESS {
        DXGI_FORMAT_R16G16B16A16_FLOAT
    } else {
        res_fmt
    }
}

fn create_uav_tex(
    device: &ID3D12Device,
    width: u32,
    height: u32,
    format: DXGI_FORMAT,
) -> windows::core::Result<ID3D12Resource> {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Alignment: 0,
        Width: u64::from(width),
        Height: height,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
    };
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: plain committed 2D texture in UNORDERED_ACCESS layout.
    unsafe {
        device.CreateCommittedResource(
            &heap,
            D3D12_HEAP_FLAG_NONE,
            &desc,
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            None,
            &mut made,
        )?;
    }
    let tex = made.expect("CreateCommittedResource returned Ok(None)");
    crate::hostmem::committed(crate::hostmem::Pool::Sharpen, &heap, &tex);
    Ok(tex)
}

fn make_pass(device: &ID3D12Device) -> Result<Pass, String> {
    use windows::core::s;
    let ranges = [
        D3D12_DESCRIPTOR_RANGE {
            RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
            NumDescriptors: 5,
            BaseShaderRegister: 0,
            RegisterSpace: 0,
            OffsetInDescriptorsFromTableStart: 0,
        },
        D3D12_DESCRIPTOR_RANGE {
            RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_UAV,
            NumDescriptors: 1,
            BaseShaderRegister: 0,
            RegisterSpace: 0,
            OffsetInDescriptorsFromTableStart: 5,
        },
    ];
    let params = [
        D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
            Anonymous: D3D12_ROOT_PARAMETER_0 {
                Constants: D3D12_ROOT_CONSTANTS {
                    ShaderRegister: 0,
                    RegisterSpace: 0,
                    Num32BitValues: CONSTANTS,
                },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        },
        D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
            Anonymous: D3D12_ROOT_PARAMETER_0 {
                DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                    NumDescriptorRanges: ranges.len() as u32,
                    pDescriptorRanges: ranges.as_ptr(),
                },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        },
    ];
    let rs_desc = D3D12_ROOT_SIGNATURE_DESC {
        NumParameters: params.len() as u32,
        pParameters: params.as_ptr(),
        NumStaticSamplers: 0,
        pStaticSamplers: std::ptr::null(),
        Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
    };
    let mut blob = None;
    let mut err = None;
    // SAFETY: valid root signature descriptor.
    unsafe { D3D12SerializeRootSignature(&rs_desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, Some(&mut err)) }
        .map_err(|e| format!("serialize root signature: {e:?}"))?;
    let blob = blob.ok_or_else(|| "empty root signature blob".to_owned())?;
    // SAFETY: valid serialized blob.
    let bytes = unsafe { std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize()) };
    let root: ID3D12RootSignature = unsafe { device.CreateRootSignature(0, bytes) }
        .map_err(|e| format!("create root signature: {e:?}"))?;

    let c_code = crate::host::compile(CASCADE_HLSL, s!("main"), s!("cs_5_1"))
        .map_err(|e| format!("compile CS_Cascade: {e:?}"))?;
    let m_code = crate::host::compile(COMPOSITE_HLSL, s!("main"), s!("cs_5_1"))
        .map_err(|e| format!("compile CS_Composite: {e:?}"))?;

    let cascade_pso: ID3D12PipelineState = unsafe {
        device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::transmute_copy(&root),
            CS: D3D12_SHADER_BYTECODE { pShaderBytecode: c_code.as_ptr().cast(), BytecodeLength: c_code.len() },
            ..Default::default()
        })
    }
    .map_err(|e| format!("create cascade PSO: {e:?}"))?;

    let composite_pso: ID3D12PipelineState = unsafe {
        device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::transmute_copy(&root),
            CS: D3D12_SHADER_BYTECODE { pShaderBytecode: m_code.as_ptr().cast(), BytecodeLength: m_code.len() },
            ..Default::default()
        })
    }
    .map_err(|e| format!("create composite PSO: {e:?}"))?;

    let views: ID3D12DescriptorHeap = unsafe {
        device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
            Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
            NumDescriptors: TOTAL_DESCRIPTORS,
            Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
            NodeMask: 0,
        })
    }
    .map_err(|e| format!("create descriptor heap: {e:?}"))?;
    let cpu = unsafe { views.GetCPUDescriptorHandleForHeapStart() }.ptr;
    let gpu = unsafe { views.GetGPUDescriptorHandleForHeapStart() }.ptr;
    let step = unsafe { device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) };

    Ok(Pass {
        root,
        cascade_pso,
        composite_pso,
        views,
        cpu,
        gpu,
        step,
        next: AtomicU32::new(0),
        targets: Mutex::new(None),
    })
}

fn pass(device: &ID3D12Device) -> Option<&'static Pass> {
    PASS.get_or_init(|| match make_pass(device) {
        Ok(p) => Some(p),
        Err(why) => {
            give_up(why);
            None
        }
    })
    .as_ref()
}

fn srv_2d(format: DXGI_FORMAT) -> D3D12_SHADER_RESOURCE_VIEW_DESC {
    D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: format,
        ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1, ..Default::default() },
        },
    }
}

fn uav_2d(format: DXGI_FORMAT) -> D3D12_UNORDERED_ACCESS_VIEW_DESC {
    D3D12_UNORDERED_ACCESS_VIEW_DESC {
        Format: format,
        ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
        Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_UAV { MipSlice: 0, PlaneSlice: 0 },
        },
    }
}

/// Runs the 4-pass Screen-Space Radiance Cascades 2.5D pipeline right before
/// DLSS/FSR upscaling when `LARP_RT_BYPASS=radiance_cascades`.
///
/// Returns our composited linear HDR `lit_out` resource (already transitioned
/// to `SHADER_RESOURCE`) to hand to DLSS/FSR in place of `color`, or `None` if
/// disabled or if the G-Buffer is not bound on this frame (menus/loading).
pub(crate) fn record(
    list: &HostList,
    state: &mut crate::draw::State,
    color_raw: *mut c_void,
    depth_raw: *mut c_void,
    render: [u32; 2],
    depth_inverted: bool,
    hdr: bool,
    pre_exposure: f32,
) -> Option<ID3D12Resource> {
    let cfg = config();
    if !cfg.active || !hdr || GIVEN_UP.get().is_some() || render[0] < 64 || render[1] < 64 {
        return None;
    }
    let Some(gbuf) = crate::rr::gather_for_rc(list, render) else {
        if GBUF_MISSES.fetch_add(1, Relaxed) == 60 && FRAMES_RUN.load(Relaxed) == 0 {
            tracing::warn!(
                render = format_args!("{}x{}", render[0], render[1]),
                "radiance cascades: G-Buffer not captured after 60 upscaler dispatches (check OMSetRenderTargets pass formats)"
            );
        }
        return None;
    };
    let pre_exposure = if pre_exposure.is_finite() && pre_exposure > 0.0 {
        pre_exposure.clamp(0.1, 16.0)
    } else {
        1.0
    };
    // SAFETY: live D3D12 resources for this dispatch.
    let color = unsafe { ID3D12Resource::from_raw_borrowed(&color_raw) }?;
    let depth = unsafe { ID3D12Resource::from_raw_borrowed(&depth_raw) }?;
    let host = crate::host::host()?;
    let pass = pass(&host.device)?;

    let color_desc = unsafe { color.GetDesc() };
    let depth_desc = unsafe { depth.GetDesc() };
    let depth_fmt = depth_srv_format(depth_desc.Format)?;
    let albedo_desc = unsafe { gbuf.albedo.GetDesc() };
    let normals_desc = unsafe { gbuf.normals.GetDesc() };
    let albedo_fmt = color_srv_format(albedo_desc.Format, gbuf.albedo_view_format);
    let normals_fmt = color_srv_format(normals_desc.Format, gbuf.normals_view_format);
    let color_fmt = color_srv_format(color_desc.Format, 0);

    let full_w = (color_desc.Width as u32).min(render[0]);
    let full_h = color_desc.Height.min(render[1]);
    // Half-res dimensions aligned to 8 for clean C3 (8x8), C2 (4x4), C1 (2x2) probe tiling.
    let half_w = ((full_w / 2).max(16) + 7) & !7;
    let half_h = ((full_h / 2).max(16) + 7) & !7;

    let (cascade_a, cascade_b, lit_out, lit_was_srv) = {
        let mut guard = pass.targets.lock().unwrap_or_else(|e| e.into_inner());
        let needs_new = guard.as_ref().is_none_or(|t| {
            t.full_w != full_w
                || t.full_h != full_h
                || t.half_w != half_w
                || t.half_h != half_h
                || t.color_format != color_fmt
        });
        if needs_new {
            let ca = create_uav_tex(&host.device, half_w, half_h, CASCADE_FORMAT).ok()?;
            let cb = create_uav_tex(&host.device, half_w, half_h, CASCADE_FORMAT).ok()?;
            let lo = create_uav_tex(&host.device, full_w, full_h, color_fmt).ok()?;
            tracing::info!(
                full = format_args!("{full_w}x{full_h}"),
                half = format_args!("{half_w}x{half_h}"),
                format = color_fmt.0,
                "radiance cascades: allocated 4-level half-res RGBA16F ping-pong + HDR composite targets"
            );
            *guard = Some(Targets {
                full_w,
                full_h,
                half_w,
                half_h,
                color_format: color_fmt,
                cascade_a: ca,
                cascade_b: cb,
                lit_out: lo,
                lit_out_is_srv: false,
            });
        }
        let t = guard.as_mut()?;
        let was_srv = t.lit_out_is_srv;
        t.lit_out_is_srv = true;
        (t.cascade_a.clone(), t.cascade_b.clone(), t.lit_out.clone(), was_srv)
    };

    let color_srv = srv_2d(color_fmt);
    let depth_srv = srv_2d(depth_fmt);
    let albedo_srv = srv_2d(albedo_fmt);
    let normals_srv = srv_2d(normals_fmt);
    let cascade_srv = srv_2d(CASCADE_FORMAT);
    let cascade_uav = uav_2d(CASCADE_FORMAT);
    let lit_uav = uav_2d(color_fmt);

    let [ca_to_srv, ca_to_uav] =
        crate::barriers::around(&cascade_a, FIRST, LAYOUT_UNORDERED_ACCESS, ACCESS_SHADER_RESOURCE);
    let [cb_to_srv, cb_to_uav] =
        crate::barriers::around(&cascade_b, FIRST, LAYOUT_UNORDERED_ACCESS, ACCESS_SHADER_RESOURCE);
    let [lit_to_srv, lit_to_uav] =
        crate::barriers::around(&lit_out, FIRST, LAYOUT_UNORDERED_ACCESS, ACCESS_SHADER_RESOURCE);

    let l = &list.list;
    crate::cardzones::own(list, "layer: Screen-Space Radiance Cascades 2.5D");

    let dispatch_stage = |pso: &ID3D12PipelineState,
                              upper: &ID3D12Resource,
                              out_res: &ID3D12Resource,
                              out_uav: &D3D12_UNORDERED_ACCESS_VIEW_DESC,
                              params: CascadeParams,
                              gw: u32,
                              gh: u32| {
        let base_slot = (pass.next.fetch_add(1, Relaxed) % RING_SLOTS) * PASS_DESCRIPTORS;
        let cpu = |i: u32| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: pass.cpu + ((base_slot + i) * pass.step) as usize };
        // SAFETY: open command list, valid descriptors and live resources.
        unsafe {
            host.device.CreateShaderResourceView(color, Some(&color_srv), cpu(0));
            host.device.CreateShaderResourceView(depth, Some(&depth_srv), cpu(1));
            host.device.CreateShaderResourceView(&gbuf.albedo, Some(&albedo_srv), cpu(2));
            host.device.CreateShaderResourceView(&gbuf.normals, Some(&normals_srv), cpu(3));
            host.device.CreateShaderResourceView(upper, Some(&cascade_srv), cpu(4));
            host.device.CreateUnorderedAccessView(out_res, None::<&ID3D12Resource>, Some(out_uav), cpu(5));

            l.SetDescriptorHeaps(&[Some(pass.views.clone())]);
            l.SetComputeRootSignature(&pass.root);
            l.SetPipelineState(pso);
            l.SetComputeRoot32BitConstants(0, CONSTANTS, (&raw const params).cast(), 0);
            l.SetComputeRootDescriptorTable(
                1,
                D3D12_GPU_DESCRIPTOR_HANDLE { ptr: pass.gpu + u64::from(base_slot * pass.step) },
            );
            l.Dispatch(gw.div_ceil(GROUP_DIM), gh.div_ceil(GROUP_DIM), 1);
        }
    };

    let base_params = CascadeParams {
        full_w,
        full_h,
        half_w,
        half_h,
        cascade_idx: 3,
        depth_inverted: u32::from(depth_inverted),
        has_upper: 0,
        oct24: u32::from(gbuf.oct24),
        gi_intensity: cfg.gi_intensity,
        hdr_clamp: cfg.hdr_clamp,
        ray_start: 48.0,
        ray_end: 220.0,
        pre_exposure,
    };

    // Pass 1: Cascade 3 (8x8 probe grid, 64 rays, 48..220 px + hemispheric dome) -> cascade_a
    // Note: cascade_b is bound as dummy t4 (not sampled because has_upper == 0).
    dispatch_stage(
        &pass.cascade_pso,
        &cascade_b,
        &cascade_a,
        &cascade_uav,
        base_params,
        half_w,
        half_h,
    );

    // Pass 2: Cascade 2 (4x4 probe grid, 16 rays, 16..48 px, merges C3 from cascade_a) -> cascade_b
    crate::barriers::record_textures(l, &[ca_to_srv]);
    dispatch_stage(
        &pass.cascade_pso,
        &cascade_a,
        &cascade_b,
        &cascade_uav,
        CascadeParams {
            cascade_idx: 2,
            has_upper: 1,
            ray_start: 16.0,
            ray_end: 48.0,
            ..base_params
        },
        half_w,
        half_h,
    );

    // Pass 3: Cascade 1 (2x2 probe grid, 4 rays, 4..16 px, merges C2 from cascade_b) -> cascade_a
    crate::barriers::record_textures(l, &[cb_to_srv, ca_to_uav]);
    dispatch_stage(
        &pass.cascade_pso,
        &cascade_b,
        &cascade_a,
        &cascade_uav,
        CascadeParams {
            cascade_idx: 1,
            has_upper: 1,
            ray_start: 4.0,
            ray_end: 16.0,
            ..base_params
        },
        half_w,
        half_h,
    );

    // Pass 4: Cascade 0 contact-GI + bilateral upsample + HDR soft-clamp composite -> lit_out
    if lit_was_srv {
        crate::barriers::record_textures(l, &[ca_to_srv, cb_to_uav, lit_to_uav]);
    } else {
        crate::barriers::record_textures(l, &[ca_to_srv, cb_to_uav]);
    }
    dispatch_stage(
        &pass.composite_pso,
        &cascade_a,
        &lit_out,
        &lit_uav,
        CascadeParams {
            cascade_idx: 0,
            has_upper: 1,
            ray_start: 0.0,
            ray_end: 4.0,
            ..base_params
        },
        full_w,
        full_h,
    );

    // Restore cascade_a to UAV for next frame; transition lit_out to SRV for DLSS/FSR.
    crate::barriers::record_textures(l, &[ca_to_uav, lit_to_srv]);
    list.keep(&cascade_a);
    list.keep(&cascade_b);
    list.keep(&lit_out);
    state.after_foreign(list);
    if FRAMES_RUN.fetch_add(1, Relaxed) == 0 {
        tracing::info!(
            full = format_args!("{full_w}x{full_h}"),
            half = format_args!("{half_w}x{half_h}"),
            pre_exposure,
            albedo_fmt = albedo_fmt.0,
            normals_fmt = normals_fmt.0,
            oct24 = gbuf.oct24,
            "radiance cascades: first 4-level 2.5D GI frame dispatched"
        );
    }
    Some(lit_out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn depth_and_color_srv_format_mapping_handles_typeless_buffers() {
        assert_eq!(depth_srv_format(DXGI_FORMAT_D32_FLOAT), Some(DXGI_FORMAT_R32_FLOAT));
        assert_eq!(depth_srv_format(DXGI_FORMAT_R32_TYPELESS), Some(DXGI_FORMAT_R32_FLOAT));
        assert_eq!(
            depth_srv_format(DXGI_FORMAT_D24_UNORM_S8_UINT),
            Some(DXGI_FORMAT_R24_UNORM_X8_TYPELESS)
        );
        assert_eq!(
            color_srv_format(DXGI_FORMAT_R8G8B8A8_TYPELESS, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB.0 as u32),
            DXGI_FORMAT_R8G8B8A8_UNORM_SRGB
        );
        assert_eq!(
            color_srv_format(DXGI_FORMAT_R8G8B8A8_TYPELESS, DXGI_FORMAT_R8G8B8A8_UNORM.0 as u32),
            DXGI_FORMAT_R8G8B8A8_UNORM
        );
    }

    #[test]
    fn rc_shaders_compile_cleanly_with_d3dcompiler() {
        use windows::core::s;
        let c = crate::host::compile(CASCADE_HLSL, s!("main"), s!("cs_5_1")).expect("CS_Cascade compile");
        let m = crate::host::compile(COMPOSITE_HLSL, s!("main"), s!("cs_5_1")).expect("CS_Composite compile");
        assert!(c.len() > 256);
        assert!(m.len() > 256);
    }
}
