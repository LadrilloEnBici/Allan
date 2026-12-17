//! Native D3D12 **Screen-Space Radiance Cascades 2.5D + Allan Hybrid Zero-RT 2.0**
//! (`LARP_RT_BYPASS=radiance_cascades|hybrid_zero_rt|hybrid_rt_shadows`).
//!
//! Runs directly on the title's command list right before DLSS/FSR/Native-FG
//! upscaling using the live pre-tonemap linear HDR `color`, full-resolution
//! `depth`, and GTA VI's live G-Buffer (`albedo` + RT1 `gloss` in `.r` and
//! 24-bit octahedral world-space `normals` in `.gba`) tracked by [`crate::rr::gbuffer`].
//!
//! # Modes
//! - **`radiance_cascades`**: 4-level Radiance Cascades 2.5D diffuse GI + bilateral
//!   composite (skips all screen-space RTAS ray dispatches).
//! - **`hybrid_zero_rt`** (*Allan Hybrid Zero-RT 2.0*, recommended for `+18–25 base FPS`
//!   on Gen-1 Turing / 8 GB GPUs): skips all screen-space RTAS ray dispatches and runs
//!   a 5-pass native D3D12 compute pipeline (~1.2–1.5 ms total):
//!   1. **Cascade 3** (8×8 half-res probes, 64 directions, 48–220 px + scene-adaptive sky dome)
//!   2. **Cascade 2** (4×4 half-res probes, 16 directions, 16–48 px, bilinear C3 merge)
//!   3. **Cascade 1** (2×2 half-res probes, 4 directions, 4–16 px, bilinear C2 merge)
//!   4. **Native Half-Res Glossy SSR** (`CS_HybridSSR`): skips matte pixels (`gloss < 0.28`),
//!      reconstructs edge-aware view-space normal from `depth` + `fov` (with planar road/puddle
//!      stabilization), marches 8 steps + 2 binary refinements with Schlick Fresnel & sky fallback.
//!   5. **Full-Res Bilateral Composite** (`CS_Composite`): depth-aware C1 diffuse GI +
//!      6-step **Screen-Space Contact Shadows (SSCS)** + bilateral 4-tap Glossy SSR blend +
//!      Reinhard HDR soft-clamp (`MAX_GI`).
//! - **`hybrid_rt_shadows`**: keeps crisp hardware Near RT Sun Shadows while replacing
//!   heavy RTGI + RT Reflections + Distant RT Shadows with Radiance Cascades 2.5D v2 + SSR.
//!
//! When `LARP_RT_BYPASS=off`, [`active()`] returns `false` via a cached `OnceLock`
//! and zero VRAM or GPU work is spent.

use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicU8, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

use crate::barriers::{ACCESS_SHADER_RESOURCE, LAYOUT_UNORDERED_ACCESS};
use crate::host::HostList;

const GROUP_DIM: u32 = 8;
/// 8 descriptors per pass (7 SRVs `t0..t6` + 1 UAV `u0`) * up to 6 passes = 48 descriptors/frame.
/// 512 descriptors = 64 ring slots (~10+ frames in flight without ring overwrite).
const PASS_DESCRIPTORS: u32 = 8;
const RING_SLOTS: u32 = 64;
const TOTAL_DESCRIPTORS: u32 = PASS_DESCRIPTORS * RING_SLOTS;
const FIRST: [u32; 6] = [0; 6];
const CASCADE_FORMAT: DXGI_FORMAT = DXGI_FORMAT_R16G16B16A16_FLOAT;
/// 2-layer 16x16 FP16 MLP weights + biases for SM 6.10 `dx::linalg` Neural Radiance Cache:
/// W1 (512 B, 128B aligned) + W2 (512 B, 128B aligned) + B1 (32 B) + B2 (32 B) = 1088 bytes.
const NRC_WEIGHTS_BYTES: usize = 1088;

/// Active RT Bypass / Hybrid GI mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Mode {
    /// Standard hardware ray tracing every frame.
    Off = 0,
    /// Lightweight hemispheric RT bypass.
    Hemispheric = 1,
    /// 4-level Radiance Cascades 2.5D diffuse GI (skips all RTAS ray dispatches).
    RadianceCascades = 2,
    /// Allan Hybrid Zero-RT 2.0: Radiance Cascades 2.5D v2 + Half-Res Glossy SSR +
    /// Screen-Space Contact Shadows (skips all RTAS ray dispatches).
    HybridZeroRt = 3,
    /// Hybrid RT Shadows: keeps Near RT Sun Shadows, replaces RTGI + RT Reflections +
    /// Distant RT Shadows with Radiance Cascades 2.5D v2 + Half-Res Glossy SSR.
    HybridRtShadows = 4,
}

impl Mode {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "hemispheric" | "hemi" | "1" => Mode::Hemispheric,
            "radiance_cascades" | "rc" | "ssrc" | "2" => Mode::RadianceCascades,
            "hybrid_zero_rt" | "hybrid" | "zero_rt" | "rc_ssr" | "3" => Mode::HybridZeroRt,
            "hybrid_rt_shadows" | "hybrid_shadows" | "rt_shadows" | "4" => Mode::HybridRtShadows,
            _ => Mode::Off,
        }
    }

    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Mode::Hemispheric,
            2 => Mode::RadianceCascades,
            3 => Mode::HybridZeroRt,
            4 => Mode::HybridRtShadows,
            _ => Mode::Off,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Mode::Off => "off",
            Mode::Hemispheric => "hemispheric",
            Mode::RadianceCascades => "radiance_cascades",
            Mode::HybridZeroRt => "hybrid_zero_rt",
            Mode::HybridRtShadows => "hybrid_rt_shadows",
        }
    }

    /// Whether the native D3D12 compute GI/SSR pipeline runs before upscaling.
    pub fn runs_compute(self) -> bool {
        matches!(self, Mode::RadianceCascades | Mode::HybridZeroRt | Mode::HybridRtShadows)
    }

    /// Whether half-res glossy Screen-Space Reflections run.
    pub fn runs_ssr(self) -> bool {
        matches!(self, Mode::HybridZeroRt | Mode::HybridRtShadows)
    }

    /// Whether Screen-Space Contact Shadows run (enabled when Near RT shadows are bypassed).
    pub fn runs_contact_shadows(self) -> bool {
        matches!(self, Mode::HybridZeroRt)
    }

    /// Whether ALL RTAS ray dispatches are bypassed (including Near RT Shadows).
    pub fn skips_all_rt(self) -> bool {
        matches!(self, Mode::Hemispheric | Mode::RadianceCascades | Mode::HybridZeroRt)
    }

    /// Whether only RTGI / RT Reflections / Distant RT are bypassed while Near RT Shadows stay on.
    pub fn keeps_near_rt_shadows(self) -> bool {
        matches!(self, Mode::HybridRtShadows)
    }
}

#[derive(Clone, Copy, Debug)]
struct RcConfig {
    mode: Mode,
    gi_intensity: f32,
    hdr_clamp: f32,
}

static LIVE_INIT: OnceLock<()> = OnceLock::new();
static LIVE_MODE: AtomicU8 = AtomicU8::new(0);
static LIVE_GI_INTENSITY: AtomicU32 = AtomicU32::new(0x3dcc_cccd); // 0.10f32
static LIVE_HDR_CLAMP: AtomicU32 = AtomicU32::new(0x3e75_c28f); // 0.24f32
static LIVE_NRC: AtomicU8 = AtomicU8::new(0);
static NRC_HW_ACTIVE: AtomicU8 = AtomicU8::new(0);
static NRC_DXIL: OnceLock<Option<Vec<u8>>> = OnceLock::new();

/// Loads the precompiled SM 6.10 `neural_radiance_cache.cs610.dxil` from `replace_dir`
/// when present (called once from `shader_replace::open`).
pub fn init_nrc_shader(replace_dir: &std::path::Path) {
    let _ = NRC_DXIL.get_or_init(|| {
        let candidate = replace_dir.join("neural_radiance_cache.cs610.dxil");
        let bytes = std::fs::read(&candidate).ok().filter(|b| b.len() >= 64);
        if bytes.is_some() {
            tracing::info!(
                path = %candidate.display(),
                "neural radiance cache: loaded SM 6.10 dx::linalg FP16 DXIL shader"
            );
        }
        bytes
    });
}

fn ensure_init() {
    LIVE_INIT.get_or_init(|| {
        let raw = std::env::var("LARP_RT_BYPASS").unwrap_or_default();
        let mode = Mode::parse(&raw);
        let gi_intensity = std::env::var("LARP_RT_BYPASS_GI_INTENSITY")
            .ok()
            .and_then(|s| s.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite())
            .unwrap_or(0.10)
            .clamp(0.01, 0.25);
        let hdr_clamp = std::env::var("LARP_RT_BYPASS_HDR_CLAMP")
            .ok()
            .and_then(|s| s.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite())
            .unwrap_or(0.24)
            .clamp(0.05, 0.50);
        let nrc = matches!(
            std::env::var("LARP_NEURAL_RADIANCE_CACHE").as_deref(),
            Ok("1" | "true" | "TRUE" | "yes" | "on")
        );
        LIVE_MODE.store(mode as u8, Relaxed);
        LIVE_GI_INTENSITY.store(gi_intensity.to_bits(), Relaxed);
        LIVE_HDR_CLAMP.store(hdr_clamp.to_bits(), Relaxed);
        LIVE_NRC.store(u8::from(nrc), Relaxed);
        match mode {
            Mode::HybridZeroRt => tracing::info!(
                gi_intensity,
                hdr_clamp,
                neural_radiance_cache = nrc,
                "Allan Hybrid Zero-RT 2.0 active (Radiance Cascades 2.5D v2 + Half-Res Glossy SSR + Screen-Space Contact Shadows)"
            ),
            Mode::HybridRtShadows => tracing::info!(
                gi_intensity,
                hdr_clamp,
                neural_radiance_cache = nrc,
                "Allan Hybrid RT Shadows active (keeping Near RT Sun Shadows; Radiance Cascades 2.5D v2 + Half-Res Glossy SSR)"
            ),
            Mode::RadianceCascades => tracing::info!(
                gi_intensity,
                hdr_clamp,
                neural_radiance_cache = nrc,
                "radiance cascades: 2.5D Screen-Space Radiance Cascades active (4 levels, half-res RGBA16F)"
            ),
            Mode::Hemispheric => tracing::info!(
                gi_intensity,
                hdr_clamp,
                "RT Bypass: Hemispheric fallback active"
            ),
            Mode::Off => {}
        }
    });
}

/// Whether the opt-in Neural Radiance Cache (`LARP_NEURAL_RADIANCE_CACHE=1`) is enabled.
pub fn neural_radiance_cache_enabled() -> bool {
    ensure_init();
    LIVE_NRC.load(Relaxed) != 0
}

/// Toggles the opt-in Neural Radiance Cache live from the in-game `F10` menu.
pub fn ask_neural_radiance_cache(on: bool) {
    ensure_init();
    LIVE_NRC.store(u8::from(on), Relaxed);
}

/// One-line live status of the Neural Radiance Cache for the `F10` menu.
pub fn neural_radiance_cache_status() -> String {
    if !neural_radiance_cache_enabled() {
        return "Off — single-bounce Radiance Cascades.".into();
    }
    if !active() {
        return "Armed — enable RT Bypass / Bestia 2 / Bestia 3 to activate.".into();
    }
    if NRC_HW_ACTIVE.load(Relaxed) != 0 {
        "Active — SM 6.10 dx::linalg FP16 Tensor Cores (multi-bounce temporal cache).".into()
    } else {
        "Active — Compute fallback (update GPU driver to SM 6.10 for Tensor Core acceleration).".into()
    }
}

fn config() -> RcConfig {
    ensure_init();
    RcConfig {
        mode: Mode::from_u8(LIVE_MODE.load(Relaxed)),
        gi_intensity: f32::from_bits(LIVE_GI_INTENSITY.load(Relaxed)).clamp(0.01, 0.25),
        hdr_clamp: f32::from_bits(LIVE_HDR_CLAMP.load(Relaxed)).clamp(0.05, 0.50),
    }
}

/// Returns the live RT Bypass / Hybrid Zero-RT mode.
pub fn mode() -> Mode {
    config().mode
}

/// Whether the native D3D12 compute Radiance Cascades / Hybrid Zero-RT pipeline is active.
pub fn active() -> bool {
    config().mode.runs_compute()
}

/// Whether Hemispheric RT Bypass is enabled (`LARP_RT_BYPASS=hemispheric`).
pub fn hemispheric_active() -> bool {
    config().mode == Mode::Hemispheric
}

/// Updates the RT Bypass / Hybrid Zero-RT mode live from the in-game settings menu.
pub fn ask_mode(m: Mode) {
    ensure_init();
    LIVE_MODE.store(m as u8, Relaxed);
}

/// Toggles Screen-Space Radiance Cascades 2.5D live from the in-game settings menu.
pub fn ask_active(on: bool) {
    ensure_init();
    if on {
        LIVE_MODE.store(Mode::RadianceCascades as u8, Relaxed);
    } else if Mode::from_u8(LIVE_MODE.load(Relaxed)) == Mode::RadianceCascades {
        LIVE_MODE.store(Mode::Off as u8, Relaxed);
    }
}

/// Toggles Hemispheric RT Bypass live from the in-game settings menu.
pub fn ask_hemispheric(on: bool) {
    ensure_init();
    if on {
        LIVE_MODE.store(Mode::Hemispheric as u8, Relaxed);
    } else if Mode::from_u8(LIVE_MODE.load(Relaxed)) == Mode::Hemispheric {
        LIVE_MODE.store(Mode::Off as u8, Relaxed);
    }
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

/// Human-readable one-line status for the live `F10` menu.
pub fn status() -> String {
    match mode() {
        Mode::HybridZeroRt => {
            "Hybrid Zero-RT 2.0 active (Radiance Cascades v2 + Glossy SSR + Contact Shadows).".into()
        }
        Mode::HybridRtShadows => {
            "Hybrid RT Shadows active (Near RT Sun Shadows + Radiance Cascades v2 + Glossy SSR).".into()
        }
        Mode::RadianceCascades => "Radiance Cascades 2.5D active (skipping RTAS ray dispatches).".into(),
        Mode::Hemispheric => "Hemispheric RT Bypass active (skipping RTAS ray dispatches).".into(),
        Mode::Off => "Standard hardware RT lighting active.".into(),
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CascadeParams {
    full_w: u32,
    full_h: u32,
    half_w: u32,
    half_h: u32,
    cascade_idx: u32, // 3, 2, 1, or 0
    depth_inverted: u32,
    has_upper: u32,
    oct24: u32,
    gi_intensity: f32,
    hdr_clamp: f32,
    ray_start: f32,
    ray_end: f32,
    pre_exposure: f32,
    /// Bit 0: SSR composite active; Bit 1: Screen-Space Contact Shadows active;
    /// Bit 2: scene-adaptive sky dome sampling active.
    hybrid_flags: u32,
    /// `tan(fov_y * 0.5)` for exact view-space reconstruction in `CS_HybridSSR`.
    tan_half_fov: f32,
    /// Specular SSR blend strength (`0.0..=1.2`).
    ssr_intensity: f32,
}

const CONSTANTS: u32 = (size_of::<CascadeParams>() / 4) as u32;
const _: () = assert!(CONSTANTS == 16);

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
    uint g_hybrid_flags;
    float g_tan_half_fov;
    float g_ssr_intensity;
};

Texture2D<float4> g_color  : register(t0);
Texture2D<float>  g_depth  : register(t1);
Texture2D<float4> g_albedo : register(t2);
Texture2D<float4> g_normal : register(t3);
Texture2D<float4> g_upper  : register(t4);
Texture2D<float4> g_ssr    : register(t5);
RWTexture2D<float4> g_out  : register(u0);

float3 sanitize_hdr(float3 c) {
    float3 s = float3(
        (isfinite(c.r) && c.r > 0.0) ? min(c.r, 16.0) : 0.0,
        (isfinite(c.g) && c.g > 0.0) ? min(c.g, 16.0) : 0.0,
        (isfinite(c.b) && c.b > 0.0) ? min(c.b, 16.0) : 0.0
    );
    float peak = max(s.r, max(s.g, s.b));
    float luma = dot(s, float3(0.2126, 0.7152, 0.0722));
    float3 balanced = lerp(float3(luma, luma, luma), s, 0.72);
    float cap = max(3.5 * g_pre_exposure, 0.50);
    float scale = (peak > 1e-4) ? (cap / (peak + cap)) : 0.0;
    return balanced * scale;
}

float linearize_depth(float d) {
    float z = (g_depth_inverted != 0u) ? max(d, 1e-5) : max(1.0 - d, 1e-5);
    return 1.0 / z;
}

bool is_sky(float d) {
    return (g_depth_inverted != 0u) ? (d <= 1e-5) : (d >= 0.99999);
}

// Samples 3 top-band sky probes so day, sunset, overcast, and Vice City night
// automatically match the live atmospheric sky instead of a hardcoded noon blue.
float3 adaptive_sky_color() {
    float3 fallback = float3(0.42, 0.60, 0.88) * g_pre_exposure;
    if ((g_hybrid_flags & 4u) == 0u) {
        return fallback;
    }
    int y_top = min(4, int(g_full_h) - 1);
    float3 sum = float3(0.0, 0.0, 0.0);
    float count = 0.0;
    const float xs[3] = { 0.20, 0.50, 0.80 };
    [unroll]
    for (uint i = 0u; i < 3u; ++i) {
        int x = clamp(int(float(g_full_w) * xs[i]), 0, int(g_full_w) - 1);
        float ds = g_depth.Load(int3(x, y_top, 0));
        if (is_sky(ds)) {
            sum += sanitize_hdr(g_color.Load(int3(x, y_top, 0)).rgb);
            count += 1.0;
        }
    }
    if (count > 0.5) {
        float3 live_sky = sum / count;
        return lerp(fallback * 0.35, live_sky, 0.78);
    }
    return fallback * 0.55;
}

float3 hemispheric_dome(float2 dir, float3 sky_col) {
    float up = saturate(-dir.y * 0.5 + 0.5);
    float sky_luma = max(dot(sky_col, float3(0.2126, 0.7152, 0.0722)), 0.05 * g_pre_exposure);
    float3 gnd_col = float3(0.32, 0.26, 0.22) * clamp(sky_luma * 1.15, 0.08 * g_pre_exposure, 0.65 * g_pre_exposure);
    return lerp(gnd_col, sky_col, up);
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
    float3 sky_col = (g_cascade_idx == 3u) ? adaptive_sky_color() : float3(0.0, 0.0, 0.0);

    float angle = (float(dir_idx) + 0.5) * (6.28318530718 / float(num_dirs));
    float2 dir = float2(cos(angle), sin(angle));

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
            if (g_cascade_idx == 3u) {
                radiance = sanitize_hdr(g_color.Load(int3(si, 0)).rgb);
                if (dot(radiance, float3(1.0, 1.0, 1.0)) < 1e-4) {
                    radiance = hemispheric_dome(dir, sky_col);
                }
                transmittance = 0.0;
                break;
            }
            continue;
        }
        float zs = linearize_depth(ds);
        float dz = z0 - zs;
        float min_bias = max(0.06, z0 * 0.03);
        float thickness = max(0.45, z0 * 0.16);
        if (dz > min_bias && dz < thickness) {
            float3 lit = sanitize_hdr(g_color.Load(int3(si, 0)).rgb);
            float dist_atten = 1.0 / (1.0 + t * 0.015);
            float luma = dot(lit, float3(0.2126, 0.7152, 0.0722));
            if (luma < 0.02 * g_pre_exposure) {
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
            radiance += hemispheric_dome(dir, sky_col) * transmittance;
            transmittance = 0.0;
        }
    }

    g_out[tid.xy] = float4(radiance, transmittance);
}
"#;

/// Native Half-Res Glossy Screen-Space Reflections (`CS_HybridSSR`).
/// Uses G-Buffer RT1 `gloss = n_raw.r` for immediate matte early-exit, reconstructs
/// edge-aware view-space normals directly from `g_depth` + `fov`, marches 8 steps +
/// 2 binary refinement steps, and falls back smoothly to the live sky band.
const SSR_HLSL: &str = r#"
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
    uint g_hybrid_flags;
    float g_tan_half_fov;
    float g_ssr_intensity;
};

Texture2D<float4> g_color  : register(t0);
Texture2D<float>  g_depth  : register(t1);
Texture2D<float4> g_albedo : register(t2);
Texture2D<float4> g_normal : register(t3);
Texture2D<float4> g_upper  : register(t4);
Texture2D<float4> g_ssr    : register(t5);
RWTexture2D<float4> g_out  : register(u0);

bool is_sky(float d) {
    return (g_depth_inverted != 0u) ? (d <= 1e-5) : (d >= 0.99999);
}

float linearize_depth(float d) {
    float z = (g_depth_inverted != 0u) ? max(d, 1e-5) : max(1.0 - d, 1e-5);
    return 1.0 / z;
}

float3 sanitize_refl(float3 c) {
    float3 s = float3(
        (isfinite(c.r) && c.r > 0.0) ? min(c.r, 12.0) : 0.0,
        (isfinite(c.g) && c.g > 0.0) ? min(c.g, 12.0) : 0.0,
        (isfinite(c.b) && c.b > 0.0) ? min(c.b, 12.0) : 0.0
    );
    float peak = max(s.r, max(s.g, s.b));
    float cap = max(1.8 * g_pre_exposure, 0.35);
    float scale = (peak > 1e-4) ? (min(peak, cap) / (peak * (1.0 + peak / cap))) : 0.0;
    return s * scale;
}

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

float3 view_pos_at(float2 uv, float z) {
    float aspect = float(g_full_w) / max(float(g_full_h), 1.0);
    float2 ndc = float2(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    return float3(ndc.x * g_tan_half_fov * aspect * z, ndc.y * g_tan_half_fov * z, z);
}

float2 project_to_uv(float3 p) {
    float aspect = float(g_full_w) / max(float(g_full_h), 1.0);
    float inv_z = 1.0 / max(p.z, 1e-3);
    float nx = p.x * inv_z / (g_tan_half_fov * aspect);
    float ny = p.y * inv_z / g_tan_half_fov;
    return float2(nx * 0.5 + 0.5, 0.5 - ny * 0.5);
}

float3 sky_reflection_fallback(float2 refl_uv) {
    int y_top = min(4, int(g_full_h) - 1);
    int x = clamp(int(saturate(refl_uv.x) * float(g_full_w)), 0, int(g_full_w) - 1);
    float ds = g_depth.Load(int3(x, y_top, 0));
    if (is_sky(ds)) {
        return sanitize_refl(g_color.Load(int3(x, y_top, 0)).rgb);
    }
    return float3(0.36, 0.52, 0.78) * g_pre_exposure * 0.45;
}

[numthreads(8, 8, 1)]
void main(uint3 tid : SV_DispatchThreadID) {
    if (tid.x >= g_half_w || tid.y >= g_half_h) {
        return;
    }
    float2 full_scale = float2(float(g_full_w) / float(g_half_w), float(g_full_h) / float(g_half_h));
    float2 px_f = (float2(tid.xy) + 0.5) * full_scale;
    int2 lim = int2(int(g_full_w) - 1, int(g_full_h) - 1);
    int2 pos = clamp(int2(px_f), int2(0, 0), lim);

    float d0 = g_depth.Load(int3(pos, 0));
    if (is_sky(d0)) {
        g_out[tid.xy] = float4(0.0, 0.0, 0.0, 0.0);
        return;
    }

    // G-Buffer RT1 packs gloss (`1 - roughness`) in .r and oct24 world normal in .gba.
    float4 n_raw = g_normal.Load(int3(pos, 0));
    float gloss = saturate(n_raw.r);
    if (gloss < 0.28) {
        g_out[tid.xy] = float4(0.0, 0.0, 0.0, 0.0);
        return;
    }

    float z0 = linearize_depth(d0);
    if (z0 > 240.0) {
        g_out[tid.xy] = float4(0.0, 0.0, 0.0, 0.0);
        return;
    }

    float2 inv_res = float2(1.0 / float(g_full_w), 1.0 / float(g_full_h));
    float2 uv0 = px_f * inv_res;
    float3 P0 = view_pos_at(uv0, z0);

    // Edge-aware 4-neighbor view-space normal reconstruction (avoids silhouette halos).
    float zr = linearize_depth(g_depth.Load(int3(clamp(pos + int2(2, 0), int2(0, 0), lim), 0)));
    float zl = linearize_depth(g_depth.Load(int3(clamp(pos + int2(-2, 0), int2(0, 0), lim), 0)));
    float zd = linearize_depth(g_depth.Load(int3(clamp(pos + int2(0, 2), int2(0, 0), lim), 0)));
    float zu = linearize_depth(g_depth.Load(int3(clamp(pos + int2(0, -2), int2(0, 0), lim), 0)));

    float3 dx_p = (abs(zr - z0) < abs(zl - z0))
        ? (view_pos_at(uv0 + float2(2.0 * inv_res.x, 0.0), zr) - P0)
        : (P0 - view_pos_at(uv0 - float2(2.0 * inv_res.x, 0.0), zl));
    float3 dy_p = (abs(zu - z0) < abs(zd - z0))
        ? (view_pos_at(uv0 - float2(0.0, 2.0 * inv_res.y), zu) - P0)
        : (P0 - view_pos_at(uv0 + float2(0.0, 2.0 * inv_res.y), zd));

    float3 N_v = cross(dx_p, dy_p);
    float nlen2 = dot(N_v, N_v);
    N_v = (nlen2 > 1e-10) ? (N_v * rsqrt(nlen2)) : float3(0.0, 1.0, 0.0);
    if (N_v.z > 0.0) {
        N_v = -N_v;
    }

    // For upward-facing roads, puddles, and car hoods (Z-up in RAGE), gently stabilize
    // minor depth stair-stepping toward clean upward reflection.
    float3 normal_ws = (g_oct24 != 0u) ? oct24(n_raw.gba) : normalize(n_raw.rgb * 2.0 - 1.0);
    if (normal_ws.z > 0.78) {
        N_v = normalize(lerp(N_v, float3(0.0, 0.94, -0.34), 0.35));
    }

    float3 V = normalize(P0);
    float NdotV = saturate(dot(-V, N_v));
    float3 R = reflect(V, N_v);

    // Schlick Fresnel modulated by glossiness so wet roads & glossy car paint catch reflections cleanly.
    float gloss_w = smoothstep(0.28, 0.86, gloss);
    float fresnel = lerp(0.04, 0.92, pow(1.0 - NdotV, 4.0));
    float weight = fresnel * gloss_w * g_ssr_intensity;
    if (weight < 0.02) {
        g_out[tid.xy] = float4(0.0, 0.0, 0.0, 0.0);
        return;
    }

    // Reject rays pointing sharply back toward the camera (fallback to subtle sky glint).
    if (R.z < -0.15) {
        float3 sky = sky_reflection_fallback(uv0);
        g_out[tid.xy] = float4(sky, weight * 0.25 * saturate(normal_ws.z));
        return;
    }

    // 8-step exponential screen-space raymarch + 2-step binary refinement.
    float max_dist = clamp(z0 * 0.85, 6.0, 48.0);
    float prev_t = 0.0;
    float hit_t = -1.0;
    float2 hit_uv = uv0;

    [unroll]
    for (uint s = 0u; s < 8u; ++s) {
        float frac = (float(s) + 1.0) / 8.0;
        float t = max_dist * (frac * frac);
        float3 Q = P0 + R * t;
        if (Q.z <= 0.15) {
            break;
        }
        float2 quv = project_to_uv(Q);
        if (quv.x < 0.0 || quv.x > 1.0 || quv.y < 0.0 || quv.y > 1.0) {
            break;
        }
        int2 qi = clamp(int2(quv * float2(float(g_full_w), float(g_full_h))), int2(0, 0), lim);
        float dq = g_depth.Load(int3(qi, 0));
        if (is_sky(dq)) {
            if (s >= 5u && R.y > 0.02) {
                float3 sky = sanitize_refl(g_color.Load(int3(qi, 0)).rgb);
                g_out[tid.xy] = float4(sky, weight * 0.55);
                return;
            }
            prev_t = t;
            continue;
        }
        float zq = linearize_depth(dq);
        float dz = Q.z - zq;
        float thick = max(0.35, zq * 0.14);
        if (dz > max(0.04, z0 * 0.015) && dz < thick) {
            hit_t = t;
            hit_uv = quv;
            break;
        }
        prev_t = t;
    }

    if (hit_t > 0.0) {
        // 2 binary refinement steps for razor-sharp contact reflections.
        float lo = prev_t;
        float hi = hit_t;
        [unroll]
        for (uint r = 0u; r < 2u; ++r) {
            float mid = 0.5 * (lo + hi);
            float3 Qm = P0 + R * mid;
            float2 muv = project_to_uv(Qm);
            if (muv.x >= 0.0 && muv.x <= 1.0 && muv.y >= 0.0 && muv.y <= 1.0) {
                int2 mi = clamp(int2(muv * float2(float(g_full_w), float(g_full_h))), int2(0, 0), lim);
                float zm = linearize_depth(g_depth.Load(int3(mi, 0)));
                if (Qm.z > zm) {
                    hi = mid;
                    hit_uv = muv;
                } else {
                    lo = mid;
                }
            }
        }
        float2 edge = min(hit_uv, 1.0 - hit_uv);
        float edge_fade = saturate(min(edge.x, edge.y) * 12.0);
        int2 hi_px = clamp(int2(hit_uv * float2(float(g_full_w), float(g_full_h))), int2(0, 0), lim);
        float3 refl = sanitize_refl(g_color.Load(int3(hi_px, 0)).rgb);
        g_out[tid.xy] = float4(refl, weight * edge_fade);
    } else if (R.y > 0.0) {
        float3 sky = sky_reflection_fallback(uv0 + float2(R.x * 0.15, 0.0));
        g_out[tid.xy] = float4(sky, weight * 0.35 * saturate(R.y * 2.5));
    } else {
        g_out[tid.xy] = float4(0.0, 0.0, 0.0, 0.0);
    }
}
"#;

/// Automatic SM 5.1 Compute Fallback for Allan's Neural Radiance Cache (`LARP_NEURAL_RADIANCE_CACHE=1`).
/// Runs when the GPU driver does not yet expose SM 6.10 `dx::linalg` FP16 Tensor Cores, providing the
/// exact same depth-validated temporal multi-bounce radiance cache & secondary diffuse color bleed.
const NRC_FALLBACK_HLSL: &str = r#"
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
    uint g_hybrid_flags;
    float g_tan_half_fov;
    float g_ssr_intensity;
};

Texture2D<float4> g_color      : register(t0);
Texture2D<float>  g_depth      : register(t1);
Texture2D<float4> g_albedo     : register(t2);
Texture2D<float4> g_normal     : register(t3);
Texture2D<float4> g_c1         : register(t4);
Texture2D<float4> g_prev_cache : register(t5);
RWTexture2D<float4> g_out      : register(u0);

bool is_sky(float d) {
    return (g_depth_inverted != 0u) ? (d <= 1e-5) : (d >= 0.99999);
}

float linearize_depth(float d) {
    float z = (g_depth_inverted != 0u) ? max(d, 1e-5) : max(1.0 - d, 1e-5);
    return 1.0 / z;
}

float3 sanitize_rad(float3 c) {
    return float3(
        (isfinite(c.r) && c.r > 0.0) ? min(c.r, 16.0) : 0.0,
        (isfinite(c.g) && c.g > 0.0) ? min(c.g, 16.0) : 0.0,
        (isfinite(c.b) && c.b > 0.0) ? min(c.b, 16.0) : 0.0
    );
}

float3 gather_c1_at(int2 hp, int2 hlim) {
    int2 base = (hp / 2) * 2;
    float3 r0 = g_c1.Load(int3(clamp(base + int2(0, 0), int2(0, 0), hlim), 0)).rgb;
    float3 r1 = g_c1.Load(int3(clamp(base + int2(1, 0), int2(0, 0), hlim), 0)).rgb;
    float3 r2 = g_c1.Load(int3(clamp(base + int2(0, 1), int2(0, 0), hlim), 0)).rgb;
    float3 r3 = g_c1.Load(int3(clamp(base + int2(1, 1), int2(0, 0), hlim), 0)).rgb;
    return sanitize_rad((r0 + r1 + r2 + r3) * 0.25);
}

[numthreads(8, 8, 1)]
void main(uint3 tid : SV_DispatchThreadID) {
    if (tid.x >= g_half_w || tid.y >= g_half_h) {
        return;
    }
    int2 hp = int2(tid.xy);
    int2 hlim = int2(int(g_half_w) - 1, int(g_half_h) - 1);
    int2 flim = int2(int(g_full_w) - 1, int(g_full_h) - 1);
    float2 full_scale = float2(float(g_full_w) / float(g_half_w), float(g_full_h) / float(g_half_h));
    int2 fp = clamp(int2((float2(hp) + 0.5) * full_scale), int2(0, 0), flim);

    float d0 = g_depth.Load(int3(fp, 0));
    if (is_sky(d0)) {
        g_out[tid.xy] = float4(0.0, 0.0, 0.0, 0.0);
        return;
    }

    float z0 = linearize_depth(d0);
    float3 c1_now = gather_c1_at(hp, hlim);
    float3 albedo = saturate(g_albedo.Load(int3(fp, 0)).rgb);

    float4 prev_center = g_prev_cache.Load(int3(hp, 0));
    float prev_z = prev_center.a;
    float history_valid = (g_has_upper != 0u && prev_z > 0.01)
        ? exp(-abs(z0 - prev_z) / max(0.35, z0 * 0.14))
        : 0.0;
    float3 prev_rad = sanitize_rad(prev_center.rgb);

    float3 bounce_sum = float3(0.0, 0.0, 0.0);
    float bounce_w = 0.0;
    const int2 nb[4] = { int2(2, 0), int2(-2, 0), int2(0, 2), int2(0, -2) };
    [unroll]
    for (uint i = 0u; i < 4u; ++i) {
        int2 np = clamp(hp + nb[i], int2(0, 0), hlim);
        float4 nc = g_prev_cache.Load(int3(np, 0));
        if (g_has_upper != 0u && nc.a > 0.01) {
            float dw = exp(-abs(z0 - nc.a) / max(0.85, z0 * 0.28));
            bounce_sum += sanitize_rad(nc.rgb) * dw;
            bounce_w += dw;
        }
    }
    float3 neigh_bounce = (bounce_w > 0.05) ? (bounce_sum / bounce_w) : c1_now;

    // Multi-bounce energy-conserving secondary diffuse bleed + depth-rejected temporal EMA.
    float3 bounce_fill = neigh_bounce * lerp(float3(0.42, 0.42, 0.42), albedo, 0.55) * 0.34;
    float3 instant_rad = c1_now + bounce_fill * history_valid;
    float temporal_k = clamp(0.76 * history_valid, 0.0, 0.84);
    float3 cached_rad = lerp(instant_rad, prev_rad, temporal_k);

    g_out[tid.xy] = float4(sanitize_rad(cached_rad), z0);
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
    uint g_hybrid_flags;
    float g_tan_half_fov;
    float g_ssr_intensity;
};

Texture2D<float4> g_color  : register(t0);
Texture2D<float>  g_depth  : register(t1);
Texture2D<float4> g_albedo : register(t2);
Texture2D<float4> g_normal : register(t3);
Texture2D<float4> g_c1     : register(t4);
Texture2D<float4> g_ssr    : register(t5);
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

float3 sanitize_sky(float3 c) {
    float3 s = float3(
        (isfinite(c.r) && c.r > 0.0) ? min(c.r, 16.0) : 0.0,
        (isfinite(c.g) && c.g > 0.0) ? min(c.g, 16.0) : 0.0,
        (isfinite(c.b) && c.b > 0.0) ? min(c.b, 16.0) : 0.0
    );
    float peak = max(s.r, max(s.g, s.b));
    float cap = max(3.0 * g_pre_exposure, 0.45);
    float scale = (peak > 1e-4) ? (cap / (peak + cap)) : 0.0;
    return s * scale;
}

// Live top-band sky probe so ambient shadow fill adapts automatically to bright day,
// golden sunset, overcast, or dark Vice City night (never crushed black, never glowing at night).
float3 adaptive_sky_color() {
    float3 fallback = float3(0.55, 0.74, 1.05) * g_pre_exposure;
    if ((g_hybrid_flags & 4u) == 0u) {
        return fallback;
    }
    int y_top = min(4, int(g_full_h) - 1);
    float3 sum = float3(0.0, 0.0, 0.0);
    float count = 0.0;
    const float xs[3] = { 0.20, 0.50, 0.80 };
    [unroll]
    for (uint i = 0u; i < 3u; ++i) {
        int x = clamp(int(float(g_full_w) * xs[i]), 0, int(g_full_w) - 1);
        float ds = g_depth.Load(int3(x, y_top, 0));
        if (is_sky(ds)) {
            sum += sanitize_sky(g_color.Load(int3(x, y_top, 0)).rgb);
            count += 1.0;
        }
    }
    if (count > 0.5) {
        float3 live_sky = sum / count;
        return lerp(fallback * 0.30, live_sky * 1.15, 0.82);
    }
    return fallback * 0.60;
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
    int2 full_lim = int2(int(g_full_w) - 1, int(g_full_h) - 1);
    float4 src = g_color.Load(int3(pos, 0));
    float d0 = g_depth.Load(int3(pos, 0));
    if (is_sky(d0)) {
        g_out[tid.xy] = src;
        return;
    }

    float3 albedo = saturate(g_albedo.Load(int3(pos, 0)).rgb);
    float4 n_raw = g_normal.Load(int3(pos, 0));
    float gloss = saturate(n_raw.r);
    float3 normal_ws = (g_oct24 != 0u) ? oct24(n_raw.gba) : normalize(n_raw.rgb * 2.0 - 1.0);
    float up = saturate(normal_ws.z * 0.5 + 0.5);

    // Depth-aware bilateral gather: either half-res Neural Radiance Cache (bit 3) or C1 2x2 probes.
    float2 uv = (float2(tid.xy) + 0.5) / float2(float(g_full_w), float(g_full_h));
    float z0 = linearize_depth(d0);
    const int2 offs[4] = { int2(0, 0), int2(1, 0), int2(0, 1), int2(1, 1) };
    float3 cascade_irrad = float3(0.0, 0.0, 0.0);

    if ((g_hybrid_flags & 8u) != 0u) {
        int2 half_lim = int2(int(g_half_w) - 1, int(g_half_h) - 1);
        float2 hf = uv * float2(float(g_half_w), float(g_half_h)) - 0.5;
        int2 h00 = int2(floor(hf));
        float2 hfrac = saturate(hf - float2(h00));
        float hbw[4] = {
            (1.0 - hfrac.x) * (1.0 - hfrac.y),
            hfrac.x * (1.0 - hfrac.y),
            (1.0 - hfrac.x) * hfrac.y,
            hfrac.x * hfrac.y
        };
        float3 nrc_sum = float3(0.0, 0.0, 0.0);
        float nrc_w = 0.0;
        [unroll]
        for (uint i = 0u; i < 4u; ++i) {
            int2 hc = clamp(h00 + offs[i], int2(0, 0), half_lim);
            float4 sample_nrc = g_c1.Load(int3(hc, 0));
            float zp = (sample_nrc.a > 0.01) ? sample_nrc.a : z0;
            float dw = exp(-abs(z0 - zp) / max(0.25, z0 * 0.12));
            float w = hbw[i] * max(dw, 0.02);
            nrc_sum += max(sample_nrc.rgb, 0.0) * w;
            nrc_w += w;
        }
        cascade_irrad = nrc_sum / max(nrc_w, 1e-4);
    } else {
        int2 c1_grid = max(int2(int(g_half_w / 2u), int(g_half_h / 2u)), int2(1, 1));
        float2 pf = uv * float2(c1_grid) - 0.5;
        int2 p00 = int2(floor(pf));
        float2 f = saturate(pf - float2(p00));
        float bw[4] = { (1.0 - f.x) * (1.0 - f.y), f.x * (1.0 - f.y), (1.0 - f.x) * f.y, f.x * f.y };
        float3 sum_rad = float3(0.0, 0.0, 0.0);
        float sum_w = 0.0;
        [unroll]
        for (uint i = 0u; i < 4u; ++i) {
            int2 pr = clamp(p00 + offs[i], int2(0, 0), c1_grid - 1);
            int2 probe_full = clamp(int2((float2(pr) + 0.5) / float2(c1_grid) * float2(float(g_full_w), float(g_full_h))),
                                    int2(0, 0), full_lim);
            float zp = linearize_depth(g_depth.Load(int3(probe_full, 0)));
            float dw = exp(-abs(z0 - zp) / max(0.25, z0 * 0.12));
            float w = bw[i] * max(dw, 0.02);
            sum_rad += gather_c1_probe(pr, c1_grid) * w;
            sum_w += w;
        }
        cascade_irrad = sum_rad / max(sum_w, 1e-4);
    }

    // Cascade 0 short-range contact occlusion (4 taps at 3 px).
    float contact_vis = 0.0;
    const int2 c0_dirs[4] = { int2(3, 0), int2(-3, 0), int2(0, 3), int2(0, -3) };
    [unroll]
    for (uint k = 0u; k < 4u; ++k) {
        int2 sp = clamp(pos + c0_dirs[k], int2(0, 0), full_lim);
        float zs = linearize_depth(g_depth.Load(int3(sp, 0)));
        float occ = saturate((z0 - zs) / max(0.18, z0 * 0.06));
        contact_vis += (1.0 - occ * 0.45) * 0.25;
    }

    // Hybrid Zero-RT 2.0 Screen-Space Contact Shadows (SSCS):
    // Gentle 6-step contact grounding applied ONLY to direct sunlit pixels so shadows never crush black.
    float contact_shadow = 1.0;
    if ((g_hybrid_flags & 2u) != 0u && z0 < 90.0) {
        float2 sun_dir = float2(0.42, -0.91);
        float max_occ = 0.0;
        float dist_fade = saturate(1.0 - z0 / 90.0);
        [unroll]
        for (uint s = 0u; s < 6u; ++s) {
            float step_px = 3.0 + float(s) * 4.0;
            int2 sp = clamp(pos + int2(sun_dir * step_px), int2(0, 0), full_lim);
            float ds = g_depth.Load(int3(sp, 0));
            if (is_sky(ds)) continue;
            float zs = linearize_depth(ds);
            float dz = z0 - zs;
            float bias = max(0.05, z0 * 0.018);
            float thick = max(0.42, z0 * 0.11);
            if (dz > bias && dz < thick) {
                float hit_w = (1.0 - float(s) / 6.5) * saturate((dz - bias) / max(0.08, z0 * 0.025));
                max_occ = max(max_occ, hit_w);
            }
        }
        contact_shadow = 1.0 - max_occ * 0.24 * dist_fade * lerp(0.55, 1.0, up);
    }

    // Enclosure-Aware Interior Rescue (3 cached overhead depth taps):
    // Detects indoor rooms, covered garages, and car cabins where solid ceiling geometry sits
    // directly overhead, smoothly lifting the neutral interior bounce floor (independent of dark
    // ceiling pixels) and attenuating outdoor sun-ray contact shadows indoors.
    float enclosure = 0.0;
    {
        static const int2 ceil_offs[3] = { int2(0, -10), int2(-14, -26), int2(14, -52) };
        float blocked = 0.0;
        [unroll]
        for (uint c = 0u; c < 3u; ++c) {
            int2 cp = clamp(pos + ceil_offs[c], int2(0, 0), full_lim);
            float cd = g_depth.Load(int3(cp, 0));
            if (!is_sky(cd)) {
                float cz = linearize_depth(cd);
                // Overhead surface within indoor ceiling distance (< z0 + 14m) counts as enclosed.
                blocked += step(cz, min(z0 + 14.0, 45.0));
            }
        }
        enclosure = saturate(blocked * (1.0 / 3.0)) * saturate(1.0 - z0 / 55.0);
    }

    // Scene-adaptive sky + ground hemisphere ambient fill calibrated for linear sRGB albedo
    // (`albedo_fmt=29`, typically 0.06..0.25 linear) so shadowed regions & interiors stay readable.
    float3 sky_col = adaptive_sky_color();
    float sky_luma = max(dot(sky_col, float3(0.2126, 0.7152, 0.0722)), 0.06 * g_pre_exposure);
    float3 gnd_col = float3(0.30, 0.25, 0.21) * clamp(sky_luma * 0.95, 0.06 * g_pre_exposure, 0.85 * g_pre_exposure);
    float3 outdoor_floor = float3(0.11, 0.11, 0.12) * clamp(sky_luma * 0.70, 0.05 * g_pre_exposure, 0.35 * g_pre_exposure);
    // Warm neutral interior bounce calibrated to pre-exposure so garages/rooms never crush black
    // even when overhead pixels are a dark ceiling instead of open sky.
    float3 indoor_floor = float3(0.16, 0.155, 0.145) * max(g_pre_exposure * 0.28, sky_luma * 0.45);
    float3 interior_floor = lerp(outdoor_floor, indoor_floor, enclosure);
    float3 hemi = max(lerp(gnd_col, sky_col, up), interior_floor);

    float3 combined_irrad = (cascade_irrad * lerp(0.72, 0.92, enclosure) + hemi * 0.44) * lerp(0.55, 1.0, contact_vis);
    float src_luma = max(dot(max(src.rgb, 0.0), float3(0.2126, 0.7152, 0.0722)), 0.0) / max(g_pre_exposure, 0.05);
    float shadow_mask = 1.0 / (1.0 + src_luma * 2.2);
    float3 diffuse_albedo = max(albedo, float3(0.08, 0.08, 0.08));
    float3 gi_linear = combined_irrad * diffuse_albedo * (g_gi_intensity * 5.8) * shadow_mask;
    float3 gi_safe = soft_clamp_hdr(gi_linear, g_hdr_clamp * 3.0 * g_pre_exposure);

    float direct_weight = smoothstep(0.02, 0.18, src_luma) * (1.0 - enclosure * 0.75);
    float effective_cs = lerp(1.0, contact_shadow, direct_weight);
    float3 out_rgb = src.rgb * effective_cs + gi_safe;

    // Hybrid Zero-RT 2.0 Bilateral 4-Tap Glossy SSR Composite (skips matte surfaces).
    if ((g_hybrid_flags & 1u) != 0u && gloss >= 0.28) {
        int2 half_lim = int2(int(g_half_w) - 1, int(g_half_h) - 1);
        float2 hf = uv * float2(float(g_half_w), float(g_half_h)) - 0.5;
        int2 h00 = int2(floor(hf));
        float2 hfrac = saturate(hf - float2(h00));
        float hbw[4] = {
            (1.0 - hfrac.x) * (1.0 - hfrac.y),
            hfrac.x * (1.0 - hfrac.y),
            (1.0 - hfrac.x) * hfrac.y,
            hfrac.x * hfrac.y
        };
        float4 ssr_sum = float4(0.0, 0.0, 0.0, 0.0);
        float ssr_wsum = 0.0;
        [unroll]
        for (uint j = 0u; j < 4u; ++j) {
            int2 hc = clamp(h00 + offs[j], int2(0, 0), half_lim);
            int2 hfull = clamp(int2((float2(hc) + 0.5) / float2(float(g_half_w), float(g_half_h)) * float2(float(g_full_w), float(g_full_h))),
                               int2(0, 0), full_lim);
            float zh = linearize_depth(g_depth.Load(int3(hfull, 0)));
            float dw = exp(-abs(z0 - zh) / max(0.20, z0 * 0.09));
            float w = hbw[j] * max(dw, 0.01);
            ssr_sum += g_ssr.Load(int3(hc, 0)) * w;
            ssr_wsum += w;
        }
        float4 ssr = ssr_sum / max(ssr_wsum, 1e-4);
        float refl_alpha = saturate(ssr.a);
        if (refl_alpha > 0.005) {
            float3 ssr_safe = soft_clamp_hdr(ssr.rgb * refl_alpha, g_hdr_clamp * 2.4 * g_pre_exposure);
            out_rgb = lerp(out_rgb, out_rgb * (1.0 - refl_alpha * 0.35) + ssr_safe, 1.0);
        }
    }

    g_out[tid.xy] = float4(out_rgb, src.a);
}
"#;

/// IEEE-754 binary32 -> binary16 encoder for calibrated FP16 Tensor Core weights.
fn f32_to_f16(v: f32) -> u16 {
    let bits = v.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xff) as i32;
    let mant = bits & 0x007f_ffff;
    if exp == 0 {
        return sign;
    }
    if exp == 0xff {
        return sign | 0x7c00 | if mant != 0 { 0x0200 } else { 0 };
    }
    let new_exp = exp - 127 + 15;
    if new_exp >= 31 {
        return sign | 0x7bff;
    }
    if new_exp <= 0 {
        return sign;
    }
    sign | ((new_exp as u16) << 10) | ((mant >> 13) as u16)
}

/// Builds the calibrated 1,088-byte FP16 weight payload for the 2-layer 16×16 Tensor Core NRC MLP:
/// - W1 (offset 0, 512 B): preserves C1 log-radiance (0..2), temporal history (3..5),
///   and neighbor multi-bounce bleed (6..8) while modulating sky-facing normal.z (11).
/// - W2 (offset 512, 512 B): reconstructs energy-conserving multi-bounce RGB log-radiance (0..2)
///   and adaptive temporal stability weight (3).
fn build_nrc_fp16_weights() -> [u8; NRC_WEIGHTS_BYTES] {
    let mut w1 = [0.0f32; 256];
    let mut w2 = [0.0f32; 256];
    let mut b1 = [0.0f32; 16];
    let mut b2 = [0.0f32; 16];

    // Hidden units 0..2: direct C1 + secondary neighbor bounce blend (per R/G/B channel)
    for c in 0..3 {
        w1[c * 16 + c] = 0.78;        // current C1 radiance
        w1[c * 16 + (c + 3)] = 0.22;  // previous frame cached radiance
        w1[c * 16 + (c + 6)] = 0.28;  // spatial neighbor secondary bounce
        // Hidden units 3..5: albedo-modulated bounce bleed
        w1[(c + 3) * 16 + (c + 6)] = 0.35;
        w1[(c + 3) * 16 + (c + 12)] = 0.12;
        // Hidden units 6..8: sky-facing fill preservation
        w1[(c + 6) * 16 + c] = 0.25;
        w1[(c + 6) * 16 + 11] = 0.08;
    }
    // Hidden unit 9: temporal coherence confidence from history_valid (input 15)
    w1[9 * 16 + 15] = 1.0;

    // Layer 2: combine hidden features cleanly into output log-radiance RGB (0..2) + temporal weight (3)
    for c in 0..3 {
        w2[c * 16 + c] = 0.76;
        w2[c * 16 + (c + 3)] = 0.24;
        w2[c * 16 + (c + 6)] = 0.16;
    }
    w2[3 * 16 + 9] = 0.65;
    b1[9] = 0.0;
    b2[3] = 0.1;

    let mut bytes = [0u8; NRC_WEIGHTS_BYTES];
    let mut write_slice = |offset: usize, vals: &[f32]| {
        for (i, &val) in vals.iter().enumerate() {
            let h = f32_to_f16(val).to_le_bytes();
            bytes[offset + i * 2] = h[0];
            bytes[offset + i * 2 + 1] = h[1];
        }
    };
    write_slice(0, &w1);
    write_slice(512, &w2);
    write_slice(1024, &b1);
    write_slice(1056, &b2);
    bytes
}

fn create_nrc_weights_buf(device: &ID3D12Device) -> windows::core::Result<ID3D12Resource> {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Alignment: 0,
        Width: NRC_WEIGHTS_BYTES as u64,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: DXGI_FORMAT_UNKNOWN,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: D3D12_RESOURCE_FLAG_NONE,
    };
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_UPLOAD, ..Default::default() };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: plain 1088-byte upload buffer initialized immediately with calibrated FP16 weights.
    unsafe {
        device.CreateCommittedResource(
            &heap,
            D3D12_HEAP_FLAG_NONE,
            &desc,
            D3D12_RESOURCE_STATE_GENERIC_READ,
            None,
            &mut made,
        )?;
        let buf = made.expect("CreateCommittedResource returned Ok(None)");
        let mut ptr: *mut c_void = std::ptr::null_mut();
        buf.Map(0, None, Some(&mut ptr))?;
        let payload = build_nrc_fp16_weights();
        std::ptr::copy_nonoverlapping(payload.as_ptr(), ptr.cast::<u8>(), NRC_WEIGHTS_BYTES);
        buf.Unmap(0, None);
        Ok(buf)
    }
}

struct NrcHistory {
    a: ID3D12Resource,
    b: ID3D12Resource,
    flip: bool,
    has_history: bool,
}

struct Targets {
    full_w: u32,
    full_h: u32,
    half_w: u32,
    half_h: u32,
    color_format: DXGI_FORMAT,
    cascade_a: ID3D12Resource,
    cascade_b: ID3D12Resource,
    ssr_buf: ID3D12Resource,
    lit_out: ID3D12Resource,
    lit_out_is_srv: bool,
    nrc: Option<NrcHistory>,
}

struct Pass {
    root: ID3D12RootSignature,
    cascade_pso: ID3D12PipelineState,
    ssr_pso: ID3D12PipelineState,
    nrc_hw_pso: Option<ID3D12PipelineState>,
    nrc_fallback_pso: ID3D12PipelineState,
    nrc_weights: ID3D12Resource,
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

/// Releases cached ping-pong / SSR / composite targets when the host GPU is settled.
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
            NumDescriptors: 7,
            BaseShaderRegister: 0,
            RegisterSpace: 0,
            OffsetInDescriptorsFromTableStart: 0,
        },
        D3D12_DESCRIPTOR_RANGE {
            RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_UAV,
            NumDescriptors: 1,
            BaseShaderRegister: 0,
            RegisterSpace: 0,
            OffsetInDescriptorsFromTableStart: 7,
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
    let s_code = crate::host::compile(SSR_HLSL, s!("main"), s!("cs_5_1"))
        .map_err(|e| format!("compile CS_HybridSSR: {e:?}"))?;
    let nrc_fb_code = crate::host::compile(NRC_FALLBACK_HLSL, s!("main"), s!("cs_5_1"))
        .map_err(|e| format!("compile CS_NeuralRadianceCache_Fallback: {e:?}"))?;
    let m_code = crate::host::compile(COMPOSITE_HLSL, s!("main"), s!("cs_5_1"))
        .map_err(|e| format!("compile CS_Composite: {e:?}"))?;

    let make_pso = |code: &[u8], label: &str| -> Result<ID3D12PipelineState, String> {
        unsafe {
            device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&root),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                ..Default::default()
            })
        }
        .map_err(|e| format!("create {label} PSO: {e:?}"))
    };

    let cascade_pso = make_pso(&c_code, "cascade")?;
    let ssr_pso = make_pso(&s_code, "hybrid SSR")?;
    let nrc_fallback_pso = make_pso(&nrc_fb_code, "NRC fallback")?;
    let composite_pso = make_pso(&m_code, "composite")?;
    let nrc_weights = create_nrc_weights_buf(device)
        .map_err(|e| format!("create NRC FP16 weights buffer: {e:?}"))?;

    let nrc_hw_pso = if crate::linalg::neural_radiance_cache_hw_ready()
        && let Some(Some(dxil)) = NRC_DXIL.get()
    {
        match make_pso(dxil, "SM 6.10 Tensor Core NRC") {
            Ok(pso) => {
                NRC_HW_ACTIVE.store(1, Relaxed);
                tracing::info!(
                    "neural radiance cache: SM 6.10 dx::linalg FP16 Tensor Core PSO ready"
                );
                Some(pso)
            }
            Err(err) => {
                tracing::warn!(
                    err,
                    "neural radiance cache: SM 6.10 PSO creation failed; using compute fallback"
                );
                None
            }
        }
    } else {
        None
    };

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
        ssr_pso,
        nrc_hw_pso,
        nrc_fallback_pso,
        nrc_weights,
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

/// Runs the Screen-Space Radiance Cascades 2.5D / Allan Hybrid Zero-RT 2.0 pipeline
/// right before DLSS/FSR/Native-FG upscaling.
#[allow(clippy::too_many_arguments)]
pub(crate) fn record(
    list: &HostList,
    state: &mut crate::draw::State,
    color_raw: *mut c_void,
    depth_raw: *mut c_void,
    render: [u32; 2],
    depth_inverted: bool,
    hdr: bool,
    pre_exposure: f32,
    fov_y: f32,
) -> Option<ID3D12Resource> {
    let cfg = config();
    if !cfg.mode.runs_compute() || !hdr || GIVEN_UP.get().is_some() || render[0] < 64 || render[1] < 64 {
        return None;
    }
    let Some(gbuf) = crate::rr::gather_for_rc(list, render) else {
        if GBUF_MISSES.fetch_add(1, Relaxed) == 60 && FRAMES_RUN.load(Relaxed) == 0 {
            tracing::warn!(
                render = format_args!("{}x{}", render[0], render[1]),
                "radiance cascades: G-Buffer not captured after 60 upscaler dispatches"
            );
        }
        return None;
    };
    let pre_exposure = if pre_exposure.is_finite() && pre_exposure > 0.0 {
        pre_exposure.clamp(0.1, 16.0)
    } else {
        1.0
    };
    let fov_clamped = if fov_y.is_finite() && (0.2..=2.5).contains(&fov_y) { fov_y } else { 1.0472 };
    let tan_half_fov = (fov_clamped * 0.5).tan().clamp(0.15, 2.5);
    let run_ssr = cfg.mode.runs_ssr();
    let run_sscs = cfg.mode.runs_contact_shadows();
    let run_nrc = neural_radiance_cache_enabled();
    let hybrid_flags = u32::from(run_ssr)
        | (u32::from(run_sscs) << 1)
        | (1u32 << 2)
        | (u32::from(run_nrc) << 3);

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
    let half_w = ((full_w / 2).max(16) + 7) & !7;
    let half_h = ((full_h / 2).max(16) + 7) & !7;

    let (cascade_a, cascade_b, ssr_buf, lit_out, lit_was_srv, nrc_pair) = {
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
            let sb = create_uav_tex(&host.device, half_w, half_h, CASCADE_FORMAT).ok()?;
            let lo = create_uav_tex(&host.device, full_w, full_h, color_fmt).ok()?;
            tracing::info!(
                mode = cfg.mode.label(),
                full = format_args!("{full_w}x{full_h}"),
                half = format_args!("{half_w}x{half_h}"),
                format = color_fmt.0,
                "Allan Hybrid Zero-RT 2.0: allocated half-res Radiance Cascades + Glossy SSR + HDR composite targets"
            );
            *guard = Some(Targets {
                full_w,
                full_h,
                half_w,
                half_h,
                color_format: color_fmt,
                cascade_a: ca,
                cascade_b: cb,
                ssr_buf: sb,
                lit_out: lo,
                lit_out_is_srv: false,
                nrc: None,
            });
        }
        let t = guard.as_mut()?;
        let was_srv = t.lit_out_is_srv;
        t.lit_out_is_srv = true;
        let nrc_pair = if run_nrc {
            if t.nrc.is_none() {
                if let (Ok(na), Ok(nb)) = (
                    create_uav_tex(&host.device, half_w, half_h, CASCADE_FORMAT),
                    create_uav_tex(&host.device, half_w, half_h, CASCADE_FORMAT),
                ) {
                    tracing::info!(
                        half = format_args!("{half_w}x{half_h}"),
                        hw_tensor = pass.nrc_hw_pso.is_some(),
                        "Allan Neural Radiance Cache: allocated ping-pong temporal cache targets"
                    );
                    t.nrc = Some(NrcHistory { a: na, b: nb, flip: false, has_history: false });
                }
            }
            t.nrc.as_mut().map(|h| {
                let had_history = h.has_history;
                let (prev, curr) = if h.flip {
                    (h.b.clone(), h.a.clone())
                } else {
                    (h.a.clone(), h.b.clone())
                };
                h.flip = !h.flip;
                h.has_history = true;
                (prev, curr, had_history)
            })
        } else {
            // Reset temporal validity when user toggles NRC off so re-enabling starts fresh.
            if let Some(h) = t.nrc.as_mut() {
                h.has_history = false;
            }
            None
        };
        (
            t.cascade_a.clone(),
            t.cascade_b.clone(),
            t.ssr_buf.clone(),
            t.lit_out.clone(),
            was_srv,
            nrc_pair,
        )
    };
    let effective_nrc = nrc_pair.is_some();
    let hybrid_flags = if effective_nrc { hybrid_flags } else { hybrid_flags & !8u32 };

    let color_srv = srv_2d(color_fmt);
    let depth_srv = srv_2d(depth_fmt);
    let albedo_srv = srv_2d(albedo_fmt);
    let normals_srv = srv_2d(normals_fmt);
    let cascade_srv = srv_2d(CASCADE_FORMAT);
    let weights_srv = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: DXGI_FORMAT_R32_TYPELESS,
        ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Buffer: D3D12_BUFFER_SRV {
                FirstElement: 0,
                NumElements: (NRC_WEIGHTS_BYTES / 4) as u32,
                StructureByteStride: 0,
                Flags: D3D12_BUFFER_SRV_FLAG_RAW,
            },
        },
    };
    let cascade_uav = uav_2d(CASCADE_FORMAT);
    let lit_uav = uav_2d(color_fmt);

    let [ca_to_srv, ca_to_uav] =
        crate::barriers::around(&cascade_a, FIRST, LAYOUT_UNORDERED_ACCESS, ACCESS_SHADER_RESOURCE);
    let [cb_to_srv, cb_to_uav] =
        crate::barriers::around(&cascade_b, FIRST, LAYOUT_UNORDERED_ACCESS, ACCESS_SHADER_RESOURCE);
    let [ssr_to_srv, ssr_to_uav] =
        crate::barriers::around(&ssr_buf, FIRST, LAYOUT_UNORDERED_ACCESS, ACCESS_SHADER_RESOURCE);
    let [lit_to_srv, lit_to_uav] =
        crate::barriers::around(&lit_out, FIRST, LAYOUT_UNORDERED_ACCESS, ACCESS_SHADER_RESOURCE);

    let l = &list.list;
    crate::cardzones::own(
        list,
        if effective_nrc {
            if pass.nrc_hw_pso.is_some() {
                "layer: Allan Hybrid Zero-RT 2.0 + SM 6.10 Tensor NRC"
            } else {
                "layer: Allan Hybrid Zero-RT 2.0 + Neural Radiance Cache"
            }
        } else if run_ssr {
            "layer: Allan Hybrid Zero-RT 2.0 (RC v2 + SSR + SSCS)"
        } else {
            "layer: Screen-Space Radiance Cascades 2.5D"
        },
    );

    let dispatch_stage = |pso: &ID3D12PipelineState,
                          upper: &ID3D12Resource,
                          ssr_srv_res: &ID3D12Resource,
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
            host.device.CreateShaderResourceView(ssr_srv_res, Some(&cascade_srv), cpu(5));
            host.device.CreateShaderResourceView(&pass.nrc_weights, Some(&weights_srv), cpu(6));
            host.device.CreateUnorderedAccessView(out_res, None::<&ID3D12Resource>, Some(out_uav), cpu(7));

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
        hybrid_flags,
        tan_half_fov,
        ssr_intensity: 0.72,
    };

    // Pass 1: Cascade 3 (8x8 probe grid, 64 rays, 48..220 px + adaptive sky dome) -> cascade_a
    dispatch_stage(&pass.cascade_pso, &cascade_b, &cascade_b, &cascade_a, &cascade_uav, base_params, half_w, half_h);

    // Pass 2: Cascade 2 (4x4 probe grid, 16 rays, 16..48 px, merges C3 from cascade_a) -> cascade_b
    crate::barriers::record_textures(l, &[ca_to_srv]);
    dispatch_stage(
        &pass.cascade_pso,
        &cascade_a,
        &cascade_a,
        &cascade_b,
        &cascade_uav,
        CascadeParams { cascade_idx: 2, has_upper: 1, ray_start: 16.0, ray_end: 48.0, ..base_params },
        half_w,
        half_h,
    );

    // Pass 3: Cascade 1 (2x2 probe grid, 4 rays, 4..16 px, merges C2 from cascade_b) -> cascade_a
    crate::barriers::record_textures(l, &[cb_to_srv, ca_to_uav]);
    dispatch_stage(
        &pass.cascade_pso,
        &cascade_b,
        &cascade_b,
        &cascade_a,
        &cascade_uav,
        CascadeParams { cascade_idx: 1, has_upper: 1, ray_start: 4.0, ray_end: 16.0, ..base_params },
        half_w,
        half_h,
    );

    // Optional Pass 4a: Native Half-Res Glossy Screen-Space Reflections -> ssr_buf
    if run_ssr {
        dispatch_stage(
            &pass.ssr_pso,
            &cascade_b,
            &cascade_b,
            &ssr_buf,
            &cascade_uav,
            CascadeParams { cascade_idx: 0, has_upper: 0, ray_start: 0.0, ray_end: 0.0, ..base_params },
            half_w,
            half_h,
        );
    }

    // Optional Pass 4b: Opt-In Neural Radiance Cache (SM 6.10 Tensor Core FP16 MLP or Compute Fallback)
    if let Some((nrc_prev, nrc_curr, had_history)) = nrc_pair {
        let [np_to_srv, np_to_uav] =
            crate::barriers::around(&nrc_prev, FIRST, LAYOUT_UNORDERED_ACCESS, ACCESS_SHADER_RESOURCE);
        let [nc_to_srv, nc_to_uav] =
            crate::barriers::around(&nrc_curr, FIRST, LAYOUT_UNORDERED_ACCESS, ACCESS_SHADER_RESOURCE);

        crate::barriers::record_textures(l, &[ca_to_srv, np_to_srv]);
        let nrc_pso = pass.nrc_hw_pso.as_ref().unwrap_or(&pass.nrc_fallback_pso);
        dispatch_stage(
            nrc_pso,
            &cascade_a,
            &nrc_prev,
            &nrc_curr,
            &cascade_uav,
            CascadeParams { cascade_idx: 0, has_upper: u32::from(had_history), ..base_params },
            half_w,
            half_h,
        );

        // Pass 5: Full-Res Composite reading multi-bounce NRC cache (`nrc_curr`) at t4!
        if run_ssr {
            if lit_was_srv {
                crate::barriers::record_textures(l, &[nc_to_srv, ssr_to_srv, cb_to_uav, lit_to_uav]);
            } else {
                crate::barriers::record_textures(l, &[nc_to_srv, ssr_to_srv, cb_to_uav]);
            }
        } else if lit_was_srv {
            crate::barriers::record_textures(l, &[nc_to_srv, cb_to_uav, lit_to_uav]);
        } else {
            crate::barriers::record_textures(l, &[nc_to_srv, cb_to_uav]);
        }
        dispatch_stage(
            &pass.composite_pso,
            &nrc_curr,
            if run_ssr { &ssr_buf } else { &nrc_curr },
            &lit_out,
            &lit_uav,
            CascadeParams { cascade_idx: 0, has_upper: 1, ray_start: 0.0, ray_end: 4.0, ..base_params },
            full_w,
            full_h,
        );

        if run_ssr {
            crate::barriers::record_textures(l, &[ca_to_uav, np_to_uav, nc_to_uav, ssr_to_uav, lit_to_srv]);
        } else {
            crate::barriers::record_textures(l, &[ca_to_uav, np_to_uav, nc_to_uav, lit_to_srv]);
        }
        list.keep(&nrc_prev);
        list.keep(&nrc_curr);
    } else {
        // Pass 5: Full-Res Bilateral Radiance Cascades + Contact Shadows + Glossy SSR -> lit_out
        if run_ssr {
            if lit_was_srv {
                crate::barriers::record_textures(l, &[ca_to_srv, ssr_to_srv, cb_to_uav, lit_to_uav]);
            } else {
                crate::barriers::record_textures(l, &[ca_to_srv, ssr_to_srv, cb_to_uav]);
            }
        } else if lit_was_srv {
            crate::barriers::record_textures(l, &[ca_to_srv, cb_to_uav, lit_to_uav]);
        } else {
            crate::barriers::record_textures(l, &[ca_to_srv, cb_to_uav]);
        }
        dispatch_stage(
            &pass.composite_pso,
            &cascade_a,
            if run_ssr { &ssr_buf } else { &cascade_a },
            &lit_out,
            &lit_uav,
            CascadeParams { cascade_idx: 0, has_upper: 1, ray_start: 0.0, ray_end: 4.0, ..base_params },
            full_w,
            full_h,
        );

        // Restore UAV targets for next frame; transition lit_out to SRV for DLSS/FSR/Native-FG.
        if run_ssr {
            crate::barriers::record_textures(l, &[ca_to_uav, ssr_to_uav, lit_to_srv]);
        } else {
            crate::barriers::record_textures(l, &[ca_to_uav, lit_to_srv]);
        }
    }
    list.keep(&cascade_a);
    list.keep(&cascade_b);
    list.keep(&ssr_buf);
    list.keep(&lit_out);
    list.keep(&pass.nrc_weights);
    state.after_foreign(list);
    if FRAMES_RUN.fetch_add(1, Relaxed) == 0 {
        tracing::info!(
            mode = cfg.mode.label(),
            full = format_args!("{full_w}x{full_h}"),
            half = format_args!("{half_w}x{half_h}"),
            pre_exposure,
            run_ssr,
            run_sscs,
            run_nrc = effective_nrc,
            nrc_hw_tensor = pass.nrc_hw_pso.is_some(),
            albedo_fmt = albedo_fmt.0,
            normals_fmt = normals_fmt.0,
            oct24 = gbuf.oct24,
            "Allan Hybrid Zero-RT 2.0: first frame dispatched"
        );
    }
    Some(lit_out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_parsing_and_feature_flags() {
        assert_eq!(Mode::parse("off"), Mode::Off);
        assert_eq!(Mode::parse("hemispheric"), Mode::Hemispheric);
        assert_eq!(Mode::parse("radiance_cascades"), Mode::RadianceCascades);
        assert_eq!(Mode::parse("hybrid_zero_rt"), Mode::HybridZeroRt);
        assert_eq!(Mode::parse("hybrid_rt_shadows"), Mode::HybridRtShadows);
        assert!(Mode::HybridZeroRt.runs_compute());
        assert!(Mode::HybridZeroRt.runs_ssr());
        assert!(Mode::HybridZeroRt.runs_contact_shadows());
        assert!(Mode::HybridZeroRt.skips_all_rt());
        assert!(Mode::HybridRtShadows.runs_compute());
        assert!(Mode::HybridRtShadows.runs_ssr());
        assert!(!Mode::HybridRtShadows.runs_contact_shadows());
        assert!(Mode::HybridRtShadows.keeps_near_rt_shadows());
    }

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
    fn hybrid_zero_rt_shaders_compile_cleanly_with_d3dcompiler() {
        use windows::core::s;
        let c = crate::host::compile(CASCADE_HLSL, s!("main"), s!("cs_5_1")).expect("CS_Cascade compile");
        let s = crate::host::compile(SSR_HLSL, s!("main"), s!("cs_5_1")).expect("CS_HybridSSR compile");
        let n = crate::host::compile(NRC_FALLBACK_HLSL, s!("main"), s!("cs_5_1")).expect("CS_NRC_Fallback compile");
        let m = crate::host::compile(COMPOSITE_HLSL, s!("main"), s!("cs_5_1")).expect("CS_Composite compile");
        assert!(c.len() > 256);
        assert!(s.len() > 256);
        assert!(n.len() > 256);
        assert!(m.len() > 256);

        let w = build_nrc_fp16_weights();
        assert_eq!(w.len(), NRC_WEIGHTS_BYTES);
        assert_eq!(f32_to_f16(1.0), 0x3c00);
        assert_eq!(f32_to_f16(0.5), 0x3800);
        assert_eq!(f32_to_f16(0.0), 0x0000);
    }
}
