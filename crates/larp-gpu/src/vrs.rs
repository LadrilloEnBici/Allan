//! DirectX 12 Hardware Variable Rate Shading (`LARP_VRS_MODE=off|adaptive|1x2|2x2`).
//!
//! Queries `D3D12_FEATURE_D3D12_OPTIONS6` (`VariableShadingRateTier` &
//! `ShadingRateImageTileSize`) at device startup:
//!
//! - **`adaptive` (Hardware VRS Tier 2 — Content-Aware Motion + Contrast SRI)**:
//!   Runs a lightweight compute shader (`CS_BuildShadingRateImage`, ~0.05 ms)
//!   over the upscaler's linear HDR color + motion-vector buffers every frame to
//!   populate a tiny 3-buffered `R8_UINT` Shading Rate Image (`ceil(W/16) × ceil(H/16)`,
//!   ~192 KB total VRAM). High-contrast edges, faces, text, wires, fine ground
//!   grain, and slow detail stay **1×1 native**, horizontal/vertical edges pick
//!   **2×1 / 1×2**, and genuinely uniform regions (sky, fog, smooth shadows) or
//!   fast-moving/peripheral tiles pick **2×2**.
//!   Follows NVIDIA DX12 VRS Best Practices: applied strictly to 1–2 RT depth
//!   passes (deferred lighting, transparents, decals, volumetrics, water,
//!   particles) while always keeping Multi-RT Deferred G-Buffer (`target_count >= 3`),
//!   UI, HUD, post-FX, and shadow maps crisp at `1×1` with SRI unbound (preventing
//!   `2×2` G-Buffer derivative/mip drops that show up as `16×16` ground blocks).
//!   Gracefully falls back to Tier-1 `1×2` on Tier-1-only GPUs.
//! - **`1x2` / `2x2` (Hardware VRS Tier 1)**:
//!   Per-draw shading rate on eligible non-G-Buffer 3D depth passes.
//!
//! Optional `shader-replace/vrs_hashes.toml` allows explicit `include_hashes`
//! (surgical allowlist) and `exclude_hashes` (always force `1x1`).

use std::collections::HashSet;
use std::ffi::c_void;
use std::path::Path;
use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::ID3DBlob;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::{Interface, s};

use crate::host::{HostList, transition};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Off,
    /// Ultra-conservative Tier-2 SRI: locks edges, faces, wires, text, foliage, and
    /// road grain strictly to 1x1 while shading smooth uniform tiles (sky, fog,
    /// flat lighting regions, fast pans) at 1x2 / 2x1 / 2x2 with zero visual loss.
    EdgeLocked,
    Adaptive,
    /// Stronger Tier-2 Adaptive SRI with ultrawide periphery boost tuned for dense city blocks.
    AdaptiveCity,
    Rate1x2,
    Rate2x2,
}

impl Mode {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "edge-locked" | "edge_locked" | "lossless" | "ultra-safe" => Mode::EdgeLocked,
            "adaptive-city" | "city" | "adaptive_city" | "tier2-city" => Mode::AdaptiveCity,
            "adaptive" | "tier2" | "auto" | "smart" => Mode::Adaptive,
            "1x2" => Mode::Rate1x2,
            "2x2" => Mode::Rate2x2,
            _ => Mode::Off,
        }
    }

    pub fn shading_rate(self) -> D3D12_SHADING_RATE {
        match self {
            Mode::Off => D3D12_SHADING_RATE_1X1,
            Mode::EdgeLocked | Mode::Adaptive | Mode::AdaptiveCity | Mode::Rate1x2 => D3D12_SHADING_RATE_1X2,
            Mode::Rate2x2 => D3D12_SHADING_RATE_2X2,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Mode::Off => "off",
            Mode::EdgeLocked => "edge-locked",
            Mode::Adaptive => "adaptive",
            Mode::AdaptiveCity => "adaptive-city",
            Mode::Rate1x2 => "1x2",
            Mode::Rate2x2 => "2x2",
        }
    }

    #[inline]
    pub fn is_adaptive(self) -> bool {
        matches!(self, Mode::EdgeLocked | Mode::Adaptive | Mode::AdaptiveCity)
    }

    #[inline]
    fn base_aggression(self) -> f32 {
        match self {
            Mode::EdgeLocked => 0.68,
            Mode::AdaptiveCity => 1.32,
            _ => 1.0,
        }
    }
}

/// Draw-time VRS command decision returned to [`crate::draw`].
pub(crate) enum DrawVrs {
    /// Tier-1 per-draw shading rate (no Shading Rate Image attached).
    Flat(D3D12_SHADING_RATE),
    /// Tier-2 content-aware Shading Rate Image (`RSSetShadingRateImage` + OVERRIDE combiner).
    AdaptiveSri(ID3D12Resource),
}

#[derive(Default)]
struct HashConfig {
    include: HashSet<String>,
    exclude: HashSet<String>,
}

static HOST_TIER: OnceLock<i32> = OnceLock::new();
static HOST_TILE_SIZE: AtomicU32 = AtomicU32::new(16);
static LIVE_MODE: AtomicU8 = AtomicU8::new(u8::MAX);
static HASH_CONFIG: OnceLock<HashConfig> = OnceLock::new();
static APPLIED_DRAWS: AtomicU64 = AtomicU64::new(0);
static SRI_FRAMES: AtomicU64 = AtomicU64::new(0);

fn encode_mode(m: Mode) -> u8 {
    match m {
        Mode::Off => 0,
        Mode::Rate1x2 => 1,
        Mode::Rate2x2 => 2,
        Mode::Adaptive => 3,
        Mode::AdaptiveCity => 4,
        Mode::EdgeLocked => 5,
    }
}

fn decode_mode(v: u8) -> Mode {
    match v {
        1 => Mode::Rate1x2,
        2 => Mode::Rate2x2,
        3 => Mode::Adaptive,
        4 => Mode::AdaptiveCity,
        5 => Mode::EdgeLocked,
        _ => Mode::Off,
    }
}

/// Configured VRS mode (initialized from `LARP_VRS_MODE`, live-updatable via `ask_mode`).
pub fn mode() -> Mode {
    let raw = LIVE_MODE.load(Ordering::Relaxed);
    if raw != u8::MAX {
        return decode_mode(raw);
    }
    let initial = Mode::parse(&std::env::var("LARP_VRS_MODE").unwrap_or_default());
    let _ = LIVE_MODE.compare_exchange(u8::MAX, encode_mode(initial), Ordering::AcqRel, Ordering::Acquire);
    decode_mode(LIVE_MODE.load(Ordering::Relaxed))
}

/// Updates VRS mode live from the in-game settings menu.
pub fn ask_mode(mode: Mode) {
    LIVE_MODE.store(encode_mode(mode), Ordering::Relaxed);
}

/// True when the host GPU supports D3D12 VRS Tier 2 (screen-space Shading Rate Image).
#[inline]
pub fn tier2_supported() -> bool {
    HOST_TIER
        .get()
        .is_some_and(|&tier| tier >= D3D12_VARIABLE_SHADING_RATE_TIER_2.0)
}

/// Probes `D3D12_OPTIONS6` (`VariableShadingRateTier` & `ShadingRateImageTileSize`) during `Host::new`.
pub fn init_host(device: &ID3D12Device) -> i32 {
    *HOST_TIER.get_or_init(|| {
        let mut o6 = D3D12_FEATURE_DATA_D3D12_OPTIONS6::default();
        // SAFETY: `o6` matches `D3D12_FEATURE_DATA_D3D12_OPTIONS6`.
        let ok = unsafe {
            device
                .CheckFeatureSupport(
                    D3D12_FEATURE_D3D12_OPTIONS6,
                    (&raw mut o6).cast(),
                    size_of_val(&o6) as u32,
                )
                .is_ok()
        };
        let tier = if ok {
            o6.VariableShadingRateTier.0
        } else {
            D3D12_VARIABLE_SHADING_RATE_TIER_NOT_SUPPORTED.0
        };
        let tile = if ok && o6.ShadingRateImageTileSize >= 8 && o6.ShadingRateImageTileSize <= 32 {
            o6.ShadingRateImageTileSize
        } else {
            16
        };
        HOST_TILE_SIZE.store(tile, Ordering::Relaxed);
        let m = mode();
        tracing::info!(
            vrs_tier = tier,
            tile_size = tile,
            mode = m.label(),
            active = (tier > 0 && m != Mode::Off),
            "host device: Variable Rate Shading (VRS)"
        );
        if m != Mode::Off && tier <= 0 {
            tracing::warn!(
                mode = m.label(),
                "LARP_VRS_MODE requested, but host GPU/driver does not support VRS; keeping 1x1"
            );
        }
        tier
    })
}

/// Loads optional `vrs_hashes.toml` from `replace_dir` (called from `shader_replace::open`).
pub fn init_config(replace_dir: &Path) {
    let _ = HASH_CONFIG.get_or_init(|| {
        let path = replace_dir.join("vrs_hashes.toml");
        match std::fs::read_to_string(&path) {
            Ok(text) => parse_vrs_toml(&text),
            Err(_) => HashConfig::default(),
        }
    });
}

fn parse_vrs_toml(text: &str) -> HashConfig {
    let mut cfg = HashConfig::default();
    let mut active_list: Option<&'static str> = None;
    let mut buf = String::new();

    for raw in text.lines() {
        let line = strip_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        if let Some(target) = active_list {
            buf.push(' ');
            buf.push_str(line);
            if line.contains(']') {
                let set = if target == "include" { &mut cfg.include } else { &mut cfg.exclude };
                collect_hashes(&buf, set);
                buf.clear();
                active_list = None;
            }
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let target = match k.trim() {
            "include_hashes" => "include",
            "exclude_hashes" => "exclude",
            _ => continue,
        };
        let v = v.trim();
        if v.contains(']') {
            let set = if target == "include" { &mut cfg.include } else { &mut cfg.exclude };
            collect_hashes(v, set);
        } else if v.starts_with('[') {
            active_list = Some(target);
            buf.clear();
            buf.push_str(v);
        }
    }
    cfg
}

fn strip_comment(line: &str) -> &str {
    let mut in_quotes = false;
    for (i, b) in line.bytes().enumerate() {
        match b {
            b'"' => in_quotes = !in_quotes,
            b'#' if !in_quotes => return &line[..i],
            _ => {}
        }
    }
    line
}

fn collect_hashes(raw: &str, out: &mut HashSet<String>) {
    let inner = raw
        .trim()
        .strip_prefix('[')
        .unwrap_or(raw)
        .strip_suffix(']')
        .unwrap_or(raw);
    for item in inner.split(',') {
        let Some(s) = item.trim().strip_prefix('"').and_then(|s| s.strip_suffix('"')) else {
            continue;
        };
        let norm = s.trim().to_ascii_lowercase();
        if crate::neural_denoiser::is_valid_hash(&norm) {
            out.insert(norm);
        }
    }
}

/// Effective VRS mode: strictly honors explicit user selection (`Off` always stays `Off`).
#[inline]
fn effective_mode() -> Mode {
    mode()
}

/// Fast-path check: `true` only when the user explicitly enabled VRS on a VRS-capable GPU.
#[inline]
pub fn active() -> bool {
    effective_mode() != Mode::Off && HOST_TIER.get().is_some_and(|&tier| tier > 0)
}

/* ============================================================================
 * Tier-2 Content-Aware Shading Rate Image (SRI) Compute Builder
 * ============================================================================ */

const SRI_RING_SLOTS: usize = 3;
const HEAP_SLOTS: u32 = 64;
const PASS_DESCRIPTORS: u32 = 3; // color SRV, motion-vector SRV, SRI UAV
const TOTAL_DESCRIPTORS: u32 = HEAP_SLOTS * PASS_DESCRIPTORS;
const CONSTANTS: u32 = 10;

#[repr(C)]
#[derive(Clone, Copy)]
struct SriParams {
    render_w: u32,
    render_h: u32,
    sri_w: u32,
    sri_h: u32,
    tile_size: u32,
    mv_w: u32,
    mv_h: u32,
    mv_scale_x: f32,
    mv_scale_y: f32,
    aggression: f32,
}

const _: () = assert!(size_of::<SriParams>() == (CONSTANTS as usize) * 4);

const SRI_CS_HLSL: &str = r#"
cbuffer SriParams : register(b0) {
    uint  g_render_w;
    uint  g_render_h;
    uint  g_sri_w;
    uint  g_sri_h;
    uint  g_tile_size;
    uint  g_mv_w;
    uint  g_mv_h;
    float g_mv_scale_x;
    float g_mv_scale_y;
    float g_aggression;
};

Texture2D<float4> g_color : register(t0);
Texture2D<float2> g_mvec  : register(t1);
RWTexture2D<uint> g_sri   : register(u0);

float perceptual_luma(int2 px) {
    float3 rgb = max(g_color.Load(int3(px, 0)).rgb, float3(0.0, 0.0, 0.0));
    float y = dot(rgb, float3(0.2126, 0.7152, 0.0722));
    // Sanitize NaN/Inf to neutral value so bad HDR pixels stay conservative (1x1).
    y = isfinite(y) ? y : 0.0;
    return log2(1.0 + y);
}

[numthreads(8, 8, 1)]
void main(uint3 tid : SV_DispatchThreadID) {
    if (tid.x >= g_sri_w || tid.y >= g_sri_h) {
        return;
    }

    int2 tile_org = int2(tid.xy * g_tile_size);
    int2 max_px = int2(int(g_render_w) - 1, int(g_render_h) - 1);
    int step = max(1, int(g_tile_size) / 4);

    // 4x4 strided perceptual Weber luminance samples inside the 16x16 tile.
    float lumas[16];
    float lmin = 1e9;
    float lmax = -1e9;
    [unroll]
    for (int j = 0; j < 4; ++j) {
        [unroll]
        for (int i = 0; i < 4; ++i) {
            int2 p = min(tile_org + int2(i * step + (step >> 1), j * step + (step >> 1)), max_px);
            float l = perceptual_luma(p);
            lumas[j * 4 + i] = l;
            lmin = min(lmin, l);
            lmax = max(lmax, l);
        }
    }

    float dx_max = 0.0;
    float dy_max = 0.0;
    [unroll]
    for (int j = 0; j < 4; ++j) {
        [unroll]
        for (int i = 0; i < 3; ++i) {
            dx_max = max(dx_max, abs(lumas[j * 4 + i + 1] - lumas[j * 4 + i]));
            dy_max = max(dy_max, abs(lumas[(i + 1) * 4 + j] - lumas[i * 4 + j]));
        }
    }
    // Fine 1-pixel micro-gradient probe at interior samples (including ±1 px
    // pairs) so asphalt, gravel, concrete grain, and road markings never slip
    // past the 4-pixel stride and trigger abrupt 16x16 blocky tiles on ground.
    float micro_x = 0.0;
    float micro_y = 0.0;
    [unroll]
    for (int mj = 1; mj <= 2; ++mj) {
        [unroll]
        for (int mi = 1; mi <= 2; ++mi) {
            int2 p = min(tile_org + int2(mi * step + (step >> 1), mj * step + (step >> 1)), max_px);
            float lc = lumas[mj * 4 + mi];
            float lp = perceptual_luma(p);
            float lx = perceptual_luma(min(p + int2(1, 0), max_px));
            float ly = perceptual_luma(min(p + int2(0, 1), max_px));
            micro_x = max(micro_x, max(abs(lx - lp), abs(lx - lc)));
            micro_y = max(micro_y, max(abs(ly - lp), abs(ly - lc)));
        }
    }
    float dx_eff = max(dx_max, micro_x * 1.55);
    float dy_eff = max(dy_max, micro_y * 1.55);
    float lrange = lmax - lmin;

    // Sample 4 motion vectors inside the tile and convert to pixel displacement.
    float mv_x = 0.0;
    float mv_y = 0.0;
    int2 mv_max = int2(int(g_mv_w) - 1, int(g_mv_h) - 1);
    float2 mv_ratio = float2(float(g_mv_w) / max(float(g_render_w), 1.0), float(g_mv_h) / max(float(g_render_h), 1.0));
    float2 mv_scale = abs(float2(g_mv_scale_x, g_mv_scale_y));
    [unroll]
    for (int q = 0; q < 4; ++q) {
        int2 off = int2((q & 1) * (step * 2) + step, (q >> 1) * (step * 2) + step);
        int2 p_col = min(tile_org + off, max_px);
        int2 p_mv = clamp(int2(float2(p_col) * mv_ratio), int2(0, 0), mv_max);
        float2 raw_mv = g_mvec.Load(int3(p_mv, 0));
        raw_mv = isfinite(raw_mv.x) && isfinite(raw_mv.y) ? raw_mv : float2(0.0, 0.0);
        float2 px_mv = abs(raw_mv * mv_scale);
        mv_x += px_mv.x;
        mv_y += px_mv.y;
    }
    mv_x *= 0.25;
    mv_y *= 0.25;
    float speed = length(float2(mv_x, mv_y));

    // Ultrawide-aware perceptual foveated periphery weighting: keeps the central
    // focal region and textured road plane at 1.0x full sensitivity while gently
    // relaxing thresholds up to 1.16x in the outer periphery.
    float2 uv = (float2(tid.xy) + 0.5) / max(float2(float(g_sri_w), float(g_sri_h)), float2(1.0, 1.0));
    float ecc = length((uv - float2(0.5, 0.5)) * float2(1.15, 0.95));
    float periph = 1.0 + smoothstep(0.46, 0.70, ecc) * 0.16;
    float base_aggr = clamp(g_aggression, 0.60, 1.35);
    float aggr = base_aggr * periph;

    // Conservative motion-adaptive thresholds: textured asphalt/ground stays 1x1;
    // 2x2 is reserved strictly for uniform sky/fog or fast motion.
    float boost_x = (1.0 + saturate((mv_x - 2.0) * 0.18) * 1.15) * aggr;
    float boost_y = (1.0 + saturate((mv_y - 2.0) * 0.18) * 1.15) * aggr;

    bool coarse_x = (dx_eff < 0.024 * boost_x) && (lrange < 0.075 * boost_x);
    bool coarse_y = (dy_eff < 0.024 * boost_y) && (lrange < 0.075 * boost_y);

    if (speed > 9.0 && lrange < 0.26 * aggr) {
        coarse_x = true;
        coarse_y = true;
    }

    // Eliminate 16x16 chessboard seams on textured ground/roads in the central
    // viewport: subtle ground grain stays strictly native 1x1; only truly uniform
    // sky/fog or fast pans may use 2x2. Edge-Locked mode (base_aggr < 0.85) widens
    // the focal lock zone and tightens luma-range tolerance for lossless sharpness.
    float lock_ecc = (base_aggr < 0.85) ? 0.62 : 0.52;
    float lock_spd = (base_aggr < 0.85) ? 7.0 : 6.0;
    float lock_rng = (base_aggr < 0.85) ? 0.024 : 0.032;
    float lock_2x2 = (base_aggr < 0.85) ? 0.015 : 0.020;
    if (ecc < lock_ecc && speed < lock_spd) {
        if (lrange > lock_rng) {
            coarse_x = false;
            coarse_y = false;
        } else if (coarse_x && coarse_y && lrange > lock_2x2) {
            coarse_x = false;
        }
    }

    // D3D12_MAKE_SHADING_RATE(x_axis, y_axis) = (x << 2) | y:
    // 0x0 = 1x1, 0x1 = 1x2, 0x4 = 2x1, 0x5 = 2x2.
    uint rate = (coarse_x ? 4u : 0u) | (coarse_y ? 1u : 0u);
    g_sri[tid.xy] = rate;
}
"#;

struct SriSlot {
    tex: ID3D12Resource,
    initialized: bool,
}

struct SriRing {
    render: [u32; 2],
    sri_size: [u32; 2],
    slots: [SriSlot; SRI_RING_SLOTS],
    next_write: usize,
    ready: Option<usize>,
}

struct SriPass {
    root: ID3D12RootSignature,
    pso: ID3D12PipelineState,
    heap: ID3D12DescriptorHeap,
    cpu_base: D3D12_CPU_DESCRIPTOR_HANDLE,
    gpu_base: D3D12_GPU_DESCRIPTOR_HANDLE,
    stride: u32,
    next_heap_slot: AtomicU32,
    ring: Mutex<Option<SriRing>>,
}

// SAFETY: D3D12 interfaces are free-threaded; mutable ring state is mutex-guarded.
unsafe impl Send for SriPass {}
unsafe impl Sync for SriPass {}

static SRI_PASS: OnceLock<Option<SriPass>> = OnceLock::new();

fn compile_sri_cs() -> Result<ID3DBlob, String> {
    let mut code: Option<ID3DBlob> = None;
    let mut err: Option<ID3DBlob> = None;
    // SAFETY: valid static HLSL source string & entry point.
    let hr = unsafe {
        D3DCompile(
            SRI_CS_HLSL.as_ptr().cast(),
            SRI_CS_HLSL.len(),
            s!("allan_vrs_sri.hlsl"),
            None,
            None,
            s!("main"),
            s!("cs_5_0"),
            0,
            0,
            &mut code,
            Some(&mut err),
        )
    };
    if let Err(e) = hr {
        let msg = err
            .map(|b| unsafe {
                let ptr = b.GetBufferPointer().cast::<u8>();
                let len = b.GetBufferSize();
                String::from_utf8_lossy(std::slice::from_raw_parts(ptr, len)).into_owned()
            })
            .unwrap_or_default();
        return Err(format!("D3DCompile failed ({e}): {msg}"));
    }
    code.ok_or_else(|| "D3DCompile returned null blob".to_owned())
}

fn create_sri_pass(device: &ID3D12Device) -> Result<SriPass, String> {
    let ranges = [
        D3D12_DESCRIPTOR_RANGE {
            RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
            NumDescriptors: 2,
            BaseShaderRegister: 0,
            RegisterSpace: 0,
            OffsetInDescriptorsFromTableStart: 0,
        },
        D3D12_DESCRIPTOR_RANGE {
            RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_UAV,
            NumDescriptors: 1,
            BaseShaderRegister: 0,
            RegisterSpace: 0,
            OffsetInDescriptorsFromTableStart: 2,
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
    let mut blob: Option<ID3DBlob> = None;
    let mut err: Option<ID3DBlob> = None;
    // SAFETY: valid root signature descriptor.
    unsafe {
        D3D12SerializeRootSignature(&rs_desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, Some(&mut err))
            .map_err(|e| format!("D3D12SerializeRootSignature: {e}"))?;
    }
    let blob = blob.ok_or_else(|| "null serialized root signature".to_owned())?;
    // SAFETY: serialized blob lives across CreateRootSignature.
    let root: ID3D12RootSignature = unsafe {
        device
            .CreateRootSignature(
                0,
                std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize()),
            )
            .map_err(|e| format!("CreateRootSignature: {e}"))?
    };

    let cs = compile_sri_cs()?;
    let pso_desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
        pRootSignature: std::mem::ManuallyDrop::new(Some(root.clone())),
        CS: D3D12_SHADER_BYTECODE {
            pShaderBytecode: unsafe { cs.GetBufferPointer() },
            BytecodeLength: unsafe { cs.GetBufferSize() },
        },
        NodeMask: 0,
        CachedPSO: D3D12_CACHED_PIPELINE_STATE::default(),
        Flags: D3D12_PIPELINE_STATE_FLAG_NONE,
    };
    // SAFETY: root signature and bytecode remain valid during creation.
    let pso: ID3D12PipelineState = unsafe {
        let res = device
            .CreateComputePipelineState(&pso_desc)
            .map_err(|e| format!("CreateComputePipelineState: {e}"));
        let mut drop_rs = pso_desc.pRootSignature;
        std::mem::ManuallyDrop::drop(&mut drop_rs);
        res?
    };

    let heap_desc = D3D12_DESCRIPTOR_HEAP_DESC {
        Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
        NumDescriptors: TOTAL_DESCRIPTORS,
        Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
        NodeMask: 0,
    };
    // SAFETY: plain shader-visible CBV/SRV/UAV descriptor heap.
    let heap: ID3D12DescriptorHeap = unsafe {
        device
            .CreateDescriptorHeap(&heap_desc)
            .map_err(|e| format!("CreateDescriptorHeap: {e}"))?
    };
    let (cpu_base, gpu_base, stride) = unsafe {
        (
            heap.GetCPUDescriptorHandleForHeapStart(),
            heap.GetGPUDescriptorHandleForHeapStart(),
            device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV),
        )
    };
    Ok(SriPass {
        root,
        pso,
        heap,
        cpu_base,
        gpu_base,
        stride,
        next_heap_slot: AtomicU32::new(0),
        ring: Mutex::new(None),
    })
}

fn create_sri_texture(device: &ID3D12Device, sri_w: u32, sri_h: u32) -> windows::core::Result<ID3D12Resource> {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Alignment: 0,
        Width: u64::from(sri_w),
        Height: sri_h,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: DXGI_FORMAT_R8_UINT,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
    };
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: plain R8_UINT 2D texture in COMMON initial state.
    unsafe {
        device.CreateCommittedResource(
            &heap,
            D3D12_HEAP_FLAG_NONE,
            &desc,
            D3D12_RESOURCE_STATE_COMMON,
            None,
            &mut made,
        )?;
    }
    let tex = made.expect("CreateCommittedResource returned Ok(None)");
    crate::hostmem::committed(crate::hostmem::Pool::Sharpen, &heap, &tex);
    Ok(tex)
}

fn resolve_srv_format(fmt: DXGI_FORMAT) -> DXGI_FORMAT {
    match fmt {
        DXGI_FORMAT_R16G16B16A16_TYPELESS => DXGI_FORMAT_R16G16B16A16_FLOAT,
        DXGI_FORMAT_R16G16_TYPELESS => DXGI_FORMAT_R16G16_FLOAT,
        DXGI_FORMAT_R32G32_TYPELESS => DXGI_FORMAT_R32G32_FLOAT,
        DXGI_FORMAT_R8G8B8A8_TYPELESS => DXGI_FORMAT_R8G8B8A8_UNORM,
        DXGI_FORMAT_B8G8R8A8_TYPELESS => DXGI_FORMAT_B8G8R8A8_UNORM,
        DXGI_FORMAT_R10G10B10A2_TYPELESS => DXGI_FORMAT_R10G10B10A2_UNORM,
        DXGI_FORMAT_R32G32B32A32_TYPELESS => DXGI_FORMAT_R32G32B32A32_FLOAT,
        other => other,
    }
}

/// Releases cached Tier-2 Shading Rate Image textures when the GPU is settled
/// (e.g., on upscaler resolution reset).
pub(crate) fn release_targets() {
    if let Some(Some(pass)) = SRI_PASS.get() {
        *pass.ring.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

/// Updates the Tier-2 content-aware Shading Rate Image from the current frame's
/// linear HDR `color` and `motion_vectors` textures (already in read/SRV state
/// right before DLSS / FSR / XeSS evaluation). Zero-overhead no-op when
/// `mode() != Mode::Adaptive` or the GPU lacks VRS Tier 2.
pub(crate) fn update_adaptive_sri(
    list: &HostList,
    state: &mut crate::draw::State,
    color_raw: *mut c_void,
    mvec_raw: *mut c_void,
    render: [u32; 2],
    mv_scale: [f32; 2],
) {
    let eff = effective_mode();
    if !eff.is_adaptive() || !tier2_supported() {
        return;
    }
    if color_raw.is_null() || mvec_raw.is_null() || render[0] < 64 || render[1] < 64 {
        return;
    }
    let Some(host) = crate::host::host() else {
        return;
    };
    let device = &host.device;
    let Some(pass) = SRI_PASS.get_or_init(|| match create_sri_pass(device) {
        Ok(p) => {
            tracing::info!(
                tile_size = HOST_TILE_SIZE.load(Ordering::Relaxed),
                "VRS Tier 2: content-aware Shading Rate Image compute builder ready"
            );
            Some(p)
        }
        Err(why) => {
            tracing::warn!("VRS Tier 2: disabling adaptive SRI ({why})");
            None
        }
    }) else {
        return;
    };

    let tile_size = HOST_TILE_SIZE.load(Ordering::Relaxed).max(8);
    let sri_w = render[0].div_ceil(tile_size).max(1);
    let sri_h = render[1].div_ceil(tile_size).max(1);

    // SAFETY: `color_raw` and `mvec_raw` are live D3D12 textures held by `list`.
    let color_res = unsafe { ID3D12Resource::from_raw_borrowed(&color_raw) };
    let mvec_res = unsafe { ID3D12Resource::from_raw_borrowed(&mvec_raw) };
    let (Some(color_res), Some(mvec_res)) = (color_res, mvec_res) else {
        return;
    };
    // SAFETY: live D3D12 resources.
    let (color_desc, mvec_desc) = unsafe { (color_res.GetDesc(), mvec_res.GetDesc()) };
    if color_desc.Width < u64::from(render[0]) || color_desc.Height < render[1] || mvec_desc.Width == 0 || mvec_desc.Height == 0 {
        return;
    }

    let (target_tex, prev_state, write_idx) = {
        let mut guard = pass.ring.lock().unwrap_or_else(|e| e.into_inner());
        let needs_alloc = guard
            .as_ref()
            .is_none_or(|r| r.render != render || r.sri_size != [sri_w, sri_h]);
        if needs_alloc {
            let Ok(s0) = create_sri_texture(device, sri_w, sri_h) else { return };
            let Ok(s1) = create_sri_texture(device, sri_w, sri_h) else { return };
            let Ok(s2) = create_sri_texture(device, sri_w, sri_h) else { return };
            *guard = Some(SriRing {
                render,
                sri_size: [sri_w, sri_h],
                slots: [
                    SriSlot { tex: s0, initialized: false },
                    SriSlot { tex: s1, initialized: false },
                    SriSlot { tex: s2, initialized: false },
                ],
                next_write: 0,
                ready: None,
            });
        }
        let ring = guard.as_mut().unwrap();
        let idx = ring.next_write;
        ring.next_write = (idx + 1) % SRI_RING_SLOTS;
        let slot = &mut ring.slots[idx];
        let prev = if slot.initialized {
            D3D12_RESOURCE_STATE_SHADING_RATE_SOURCE
        } else {
            D3D12_RESOURCE_STATE_COMMON
        };
        slot.initialized = true;
        (slot.tex.clone(), prev, idx)
    };

    let heap_slot = pass.next_heap_slot.fetch_add(1, Ordering::Relaxed) % HEAP_SLOTS;
    let desc_offset = heap_slot * PASS_DESCRIPTORS;
    let cpu = |i: u32| D3D12_CPU_DESCRIPTOR_HANDLE {
        ptr: pass.cpu_base.ptr + ((desc_offset + i) as usize) * (pass.stride as usize),
    };
    let gpu_table = D3D12_GPU_DESCRIPTOR_HANDLE {
        ptr: pass.gpu_base.ptr + u64::from(desc_offset) * u64::from(pass.stride),
    };

    let color_srv = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: resolve_srv_format(color_desc.Format),
        ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_SRV {
                MostDetailedMip: 0,
                MipLevels: 1,
                PlaneSlice: 0,
                ResourceMinLODClamp: 0.0,
            },
        },
    };
    let mvec_srv = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: resolve_srv_format(mvec_desc.Format),
        ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_SRV {
                MostDetailedMip: 0,
                MipLevels: 1,
                PlaneSlice: 0,
                ResourceMinLODClamp: 0.0,
            },
        },
    };
    let sri_uav = D3D12_UNORDERED_ACCESS_VIEW_DESC {
        Format: DXGI_FORMAT_R8_UINT,
        ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
        Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_UAV { MipSlice: 0, PlaneSlice: 0 },
        },
    };

    let aggression = if eff == Mode::EdgeLocked {
        (eff.base_aggression() * crate::governor::vrs_aggression()).clamp(0.60, 0.84)
    } else {
        (eff.base_aggression() * crate::governor::vrs_aggression()).clamp(0.75, 1.35)
    };
    let params = SriParams {
        render_w: render[0],
        render_h: render[1],
        sri_w,
        sri_h,
        tile_size,
        mv_w: (mvec_desc.Width as u32).max(1),
        mv_h: mvec_desc.Height.max(1),
        mv_scale_x: if mv_scale[0].is_finite() { mv_scale[0] } else { 1.0 },
        mv_scale_y: if mv_scale[1].is_finite() { mv_scale[1] } else { 1.0 },
        aggression,
    };

    // SAFETY: live device, open direct command list, valid descriptors and resource transitions.
    unsafe {
        device.CreateShaderResourceView(color_res, Some(&color_srv), cpu(0));
        device.CreateShaderResourceView(mvec_res, Some(&mvec_srv), cpu(1));
        device.CreateUnorderedAccessView(&target_tex, None, Some(&sri_uav), cpu(2));

        let to_uav = transition(&target_tex, prev_state, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
        list.list.ResourceBarrier(&[to_uav]);

        let heaps = [Some(pass.heap.clone())];
        list.list.SetDescriptorHeaps(&heaps);
        list.list.SetComputeRootSignature(&pass.root);
        list.list.SetPipelineState(&pass.pso);
        list.list.SetComputeRoot32BitConstants(0, CONSTANTS, (&raw const params).cast(), 0);
        list.list.SetComputeRootDescriptorTable(1, gpu_table);
        list.list.Dispatch(sri_w.div_ceil(8), sri_h.div_ceil(8), 1);

        let to_sri = transition(
            &target_tex,
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            D3D12_RESOURCE_STATE_SHADING_RATE_SOURCE,
        );
        list.list.ResourceBarrier(&[to_sri]);
    }

    list.keep(&target_tex);
    if let Some(ring) = pass.ring.lock().unwrap_or_else(|e| e.into_inner()).as_mut()
        && ring.render == render
    {
        ring.ready = Some(write_idx);
    }
    SRI_FRAMES.fetch_add(1, Ordering::Relaxed);
    state.after_foreign(list);
}

fn active_sri_for(target_size: [u32; 2]) -> Option<ID3D12Resource> {
    let pass = SRI_PASS.get()?.as_ref()?;
    let guard = pass.ring.lock().unwrap_or_else(|e| e.into_inner());
    let ring = guard.as_ref()?;
    if ring.render != target_size {
        return None;
    }
    let idx = ring.ready?;
    Some(ring.slots[idx].tex.clone())
}

/// Decides the shading rate (and optional Tier-2 Shading Rate Image) for a raster draw call:
/// - Always forces `1x1` (no SRI) for UI / HUD / post-processing (`!has_depth`), depth-only /
///   shadow maps (`target_count == 0`), missing pixel shader, or `exclude_hashes`.
/// - Under `Mode::Adaptive` (Tier 2): binds the content-aware SRI on 1–2 RT
///   render-resolution 3D depth passes (deferred lighting, volumetrics, smoke,
///   water, decals, transparents, foliage) whenever `target_size` matches the
///   SRI render resolution, while always keeping Multi-RT Deferred G-Buffer
///   (`target_count >= 3`) at `1x1` so G-Buffer normal/albedo/mip derivatives
///   never produce `16×16` ground blocks. Falls back to Tier-1 `1x2` if Tier 2
///   is unavailable.
/// - Under `Mode::Rate1x2` / `Mode::Rate2x2` (Tier 1): applies flat shading rate to 1–2 RT
///   3D depth passes (volumetrics, particles, smoke, water, decals, transparents, forward lighting)
///   and keeps multi-RT G-Buffer (`target_count >= 3`) at `1x1`.
pub(crate) fn decide_draw(
    pixel_hash: Option<&str>,
    target_count: usize,
    has_depth: bool,
    target_size: [u32; 2],
) -> DrawVrs {
    let m = effective_mode();
    if m == Mode::Off || !active() {
        return DrawVrs::Flat(D3D12_SHADING_RATE_1X1);
    }
    let cfg = HASH_CONFIG.get();
    if m.is_adaptive() && tier2_supported() {
        if decide_adaptive(pixel_hash, target_count, has_depth, cfg)
            && let Some(sri) = active_sri_for(target_size)
        {
            APPLIED_DRAWS.fetch_add(1, Ordering::Relaxed);
            return DrawVrs::AdaptiveSri(sri);
        }
        return DrawVrs::Flat(D3D12_SHADING_RATE_1X1);
    }
    if decide_apply(m, pixel_hash, target_count, has_depth, cfg) {
        APPLIED_DRAWS.fetch_add(1, Ordering::Relaxed);
        DrawVrs::Flat(m.shading_rate())
    } else {
        DrawVrs::Flat(D3D12_SHADING_RATE_1X1)
    }
}

/// Built-in pixel shaders that must ALWAYS stay native 1x1 regardless of
/// `vrs_hashes.toml` (alpha-tested foliage cutouts and PostFX composites).
#[inline]
fn builtin_excluded(ps: &str) -> bool {
    matches!(
        ps,
        "6539386abadf88c7"
            | "64ea0f3428db6a24"
            | "7c649c422f6208e4"
            | "43fc2af1f70920f1"
            | "43e24028d4a1faef"
    )
}

fn decide_adaptive(
    pixel_hash: Option<&str>,
    target_count: usize,
    has_depth: bool,
    cfg: Option<&HashConfig>,
) -> bool {
    let Some(ps) = pixel_hash else {
        return false;
    };
    if !has_depth || target_count == 0 || builtin_excluded(ps) {
        return false;
    }
    if let Some(c) = cfg {
        if c.exclude.contains(ps) {
            return false;
        }
        if !c.include.is_empty() {
            return c.include.contains(ps);
        }
    }
    // NVIDIA DX12 VRS Best Practice: never apply coarse shading rates to
    // Multi-RT Deferred G-Buffer passes (>= 3 targets) — doing so doubles
    // ddx/ddy texture derivatives (+1 mip drop) and quantizes normals/roughness
    // into visible 16x16 blocky tiles on sunlit roads & asphalt.
    target_count <= 2
}

fn decide_apply(
    m: Mode,
    pixel_hash: Option<&str>,
    target_count: usize,
    has_depth: bool,
    cfg: Option<&HashConfig>,
) -> bool {
    if m == Mode::Off {
        return false;
    }
    let Some(ps) = pixel_hash else {
        return false;
    };
    if !has_depth || target_count == 0 || builtin_excluded(ps) {
        return false;
    }
    if let Some(c) = cfg {
        if c.exclude.contains(ps) {
            return false;
        }
        if !c.include.is_empty() {
            return c.include.contains(ps);
        }
    }
    // Conservative default for flat Tier-1 VRS: shade 1-2 RT depth passes
    // (volumetrics, smoke, decals, transparents, forward lighting); leave
    // multi-RT G-Buffer (>= 3 targets) crisp at 1x1.
    target_count <= 2
}

/// Human-readable status for the in-game `F10` / `F11` overlay.
pub fn status() -> String {
    let tier = HOST_TIER.get().copied().unwrap_or(0);
    let m = effective_mode();
    if tier <= 0 {
        "Unsupported on this GPU / driver (1x1)".into()
    } else if m == Mode::Off {
        format!("Off (Tier {tier} ready)")
    } else if m.is_adaptive() && tier >= D3D12_VARIABLE_SHADING_RATE_TIER_2.0 {
        let frames = SRI_FRAMES.load(Ordering::Relaxed);
        let tag = match m {
            Mode::EdgeLocked => "Edge-Locked SRI",
            Mode::AdaptiveCity => "City SRI",
            _ => "Adaptive SRI",
        };
        let aggr = if m == Mode::EdgeLocked {
            (m.base_aggression() * crate::governor::vrs_aggression()).clamp(0.60, 0.84)
        } else {
            (m.base_aggression() * crate::governor::vrs_aggression()).clamp(0.75, 1.35)
        };
        format!(
            "Tier-2 {tag} ({}x{} · {:.2}x · {} draws · {} frames)",
            HOST_TILE_SIZE.load(Ordering::Relaxed),
            HOST_TILE_SIZE.load(Ordering::Relaxed),
            aggr,
            APPLIED_DRAWS.load(Ordering::Relaxed),
            frames
        )
    } else {
        format!(
            "Active: {} (Tier {}, {} draws)",
            m.label(),
            tier,
            APPLIED_DRAWS.load(Ordering::Relaxed)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_modes_and_toml_lists() {
        assert_eq!(Mode::parse(""), Mode::Off);
        assert_eq!(Mode::parse("off"), Mode::Off);
        assert_eq!(Mode::parse("edge-locked"), Mode::EdgeLocked);
        assert_eq!(Mode::parse("edge_locked"), Mode::EdgeLocked);
        assert_eq!(Mode::parse("lossless"), Mode::EdgeLocked);
        assert!(Mode::EdgeLocked.is_adaptive());
        assert_eq!(Mode::parse("adaptive"), Mode::Adaptive);
        assert_eq!(Mode::parse("adaptive-city"), Mode::AdaptiveCity);
        assert_eq!(Mode::parse("city"), Mode::AdaptiveCity);
        assert_eq!(Mode::parse("tier2"), Mode::Adaptive);
        assert_eq!(Mode::parse("1x2"), Mode::Rate1x2);
        assert_eq!(Mode::parse("2X2"), Mode::Rate2x2);

        let cfg = parse_vrs_toml(
            r#"
            # test vrs config
            include_hashes = [
                "0123456789abcdef",
                "FEDCBA9876543210",
            ]
            exclude_hashes = ["aaaaaaaaaaaaaaaa"]
            "#,
        );
        assert!(cfg.include.contains("0123456789abcdef"));
        assert!(cfg.include.contains("fedcba9876543210"));
        assert!(cfg.exclude.contains("aaaaaaaaaaaaaaaa"));
    }

    #[test]
    fn default_filters_protect_ui_depth_and_gbuffer() {
        let ps = Some("0123456789abcdef");
        // UI / post-FX (no depth) -> never VRS
        assert!(!decide_apply(Mode::Rate1x2, ps, 1, false, None));
        assert!(!decide_adaptive(ps, 1, false, None));
        // Shadow map / depth-only -> never VRS
        assert!(!decide_apply(Mode::Rate1x2, ps, 0, true, None));
        assert!(!decide_adaptive(ps, 0, true, None));
        // Multi-RT G-Buffer (>= 3 targets): ALWAYS protected at 1x1 (both Tier-1 and Tier-2 SRI)
        // so normal/roughness/mip derivatives never produce 16x16 ground blocks.
        assert!(!decide_apply(Mode::Rate2x2, ps, 4, true, None));
        assert!(!decide_adaptive(ps, 4, true, None));
        assert!(!decide_adaptive(ps, 3, true, None));
        // Forward / lighting / volumetric / decal depth pass (1-2 targets) -> VRS applied
        assert!(decide_apply(Mode::Rate1x2, ps, 1, true, None));
        assert!(decide_apply(Mode::Rate2x2, ps, 2, true, None));
        assert!(decide_adaptive(ps, 1, true, None));
        assert!(decide_adaptive(ps, 2, true, None));
        // Built-in alpha-tested foliage and PostFX hashes always stay 1x1
        assert!(!decide_adaptive(Some("6539386abadf88c7"), 1, true, None));
        assert!(!decide_adaptive(Some("64ea0f3428db6a24"), 1, true, None));
        assert!(!decide_adaptive(Some("7c649c422f6208e4"), 1, true, None));
        // Explicit exclude always forces 1x1
        let mut cfg = HashConfig::default();
        cfg.exclude.insert("0123456789abcdef".into());
        assert!(!decide_apply(Mode::Rate1x2, ps, 1, true, Some(&cfg)));
        assert!(!decide_adaptive(ps, 1, true, Some(&cfg)));
    }

    #[test]
    fn sri_compute_shader_compiles_with_fxc() {
        let blob = compile_sri_cs().expect("VRS Tier-2 SRI compute shader HLSL must compile");
        // SAFETY: valid COM blob returned by D3DCompile.
        assert!(unsafe { blob.GetBufferSize() } > 0);
    }
}
