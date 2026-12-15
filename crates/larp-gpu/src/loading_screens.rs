//! Custom loading screen slideshow loaded from a user folder (`loading/` or
//! `loading-screens/` beside the executable, or `LARP_LOADING_SCREENS=<dir>`).
//!
//! Uses Windows' built-in `gdiplus.dll` (loaded dynamically, zero extra Cargo
//! dependencies) to decode `.png`, `.jpg`, `.jpeg`, `.bmp`, `.gif`, and `.tif`
//! images once into GPU textures, then renders them onto the swap chain back
//! buffer with a lightweight native D3D12 fullscreen-triangle shader pass:
//!
//! - **Top-anchored cover crop**: taller images (e.g. 16:9 artwork on 21:9
//!   ultrawide monitors) anchor to the top edge (`v = 0`) and crop the bottom
//!   rather than slicing off the top of the frame.
//! - **Slow Ken Burns zoom + gentle parallax drift**: smooth cinematic zoom
//!   and subtle alternating pan that stays strictly inside the image bounds and
//!   never clips the top edge.
//! - **Smooth crossfade**: C1-continuous dissolve between consecutive slides
//!   when 2+ images are present.
//! - **Stock-style loading wheel**: crisp antialiased rotating tapered ring
//!   with a subtle dark halo in the bottom-right corner (`LARP_LOADING_SPINNER=0`
//!   disables it).
//!
//! As soon as [`mark_world_entered`] fires (first 3D world frame), the swapper
//! disables itself permanently for the session and releases all GPU textures,
//! pipelines, and descriptor heaps so gameplay incurs zero overhead.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

/// Seconds each slide leads before crossfading into the next image.
const SLIDE_INTERVAL_SECS: f32 = 8.0;
/// Duration of the crossfade dissolve between consecutive slides.
const CROSSFADE_SECS: f32 = 1.2;
/// Maximum decoded source dimension on the long edge (keeps VRAM modest while
/// preserving full crispness up to 4K).
const MAX_SOURCE_DIM: u32 = 3840;
/// Number of 2-SRV descriptor pairs in the shader-visible ring heap.
const RING_PAIRS: u32 = 32;

/// Flipped permanently to `true` once the 3D world begins rendering.
static WORLD_ENTERED: AtomicBool = AtomicBool::new(false);
/// Temporarily hides the custom loading screen whenever the game shows an
/// interactive menu/map/prompt underneath (`set_ui_active(true)`).
static UI_ACTIVE: AtomicBool = AtomicBool::new(false);
/// Flipped to `true` if the user presses Esc / Space / Enter / Left Click
/// while the custom loading screen is showing, immediately revealing whatever
/// prompt or menu is underneath.
static USER_DISMISSED: AtomicBool = AtomicBool::new(false);

/// Discovered image paths (checked once on startup).
static SLIDES: OnceLock<Vec<PathBuf>> = OnceLock::new();

const SHADER_SOURCE: &str = r#"
Texture2D<float4> slide_a : register(t0);
Texture2D<float4> slide_b : register(t1);
SamplerState linear_clamp : register(s0);

cbuffer Params : register(b0) {
    float4 uv_a;            // (off_x, off_y, span_x, span_y)
    float4 uv_b;            // (off_x, off_y, span_x, span_y)
    float4 misc;            // (blend, time_secs, out_w, out_h)
    float paper_white_nits;
    uint flags;             // bit 0: HDR10 PQ output, bit 1: draw loading wheel
};

struct Corner {
    float4 at : SV_Position;
    float2 uv : TEXCOORD0;
};

Corner vs_main(uint i : SV_VertexID) {
    Corner c;
    c.uv = float2(float(i & 1), float(i >> 1)) * 2.0;
    c.at = float4(c.uv.x * 2.0 - 1.0, 1.0 - c.uv.y * 2.0, 0.0, 1.0);
    return c;
}

float3 linear_to_pq(float3 nits) {
    float3 y = saturate(nits / 10000.0);
    float3 p = pow(y, 0.1593017578125);
    return pow((0.8359375 + 18.8515625 * p) / (1.0 + 18.6875 * p), 78.84375);
}

float3 srgb_to_pq(float3 srgb, float nits) {
    float3 lin709 = pow(saturate(srgb), 2.2);
    float3 lin2020 = float3(
        0.6274039 * lin709.r + 0.3292830 * lin709.g + 0.0433131 * lin709.b,
        0.0690973 * lin709.r + 0.9195404 * lin709.g + 0.0113623 * lin709.b,
        0.0163914 * lin709.r + 0.0880133 * lin709.g + 0.8955953 * lin709.b
    );
    return linear_to_pq(lin2020 * nits);
}

float4 ps_main(Corner c) : SV_Target {
    float2 coord_a = uv_a.xy + c.uv * uv_a.zw;
    float3 col = slide_a.Sample(linear_clamp, coord_a).rgb;

    float blend = misc.x;
    if (blend > 0.0005) {
        float2 coord_b = uv_b.xy + c.uv * uv_b.zw;
        float3 col_b = slide_b.Sample(linear_clamp, coord_b).rgb;
        col = lerp(col, col_b, saturate(blend));
    }

    // Subtle bottom-edge readability gradient & stock-style bottom-right spinning wheel.
    if ((flags & 2u) != 0u) {
        float out_w = max(misc.z, 1.0);
        float out_h = max(misc.w, 1.0);
        float2 px = c.uv * float2(out_w, out_h);

        float radius = max(13.0, out_h * 0.0165);
        float thick = max(2.5, radius * 0.21);
        float margin = max(42.0, out_h * 0.052);
        float2 center = float2(out_w - margin, out_h - margin);
        float2 d = px - center;
        float dist = length(d);

        // Soft dark halo behind the wheel so white arcs read cleanly on bright art.
        float halo = exp(-((dist * dist) / max(radius * radius * 3.4, 1.0))) * 0.36;
        col *= (1.0 - halo);

        // Faint full circular track.
        float ring_dist = abs(dist - radius);
        float ring_aa = 1.0 - smoothstep(thick * 0.5 - 0.75, thick * 0.5 + 0.75, ring_dist);
        float track_alpha = ring_aa * 0.16;

        // Clockwise rotating tapered arc (~275 deg) with a crisp rounded leading tip.
        const float TWO_PI = 6.28318530718;
        float head = frac(misc.y * 0.92) * TWO_PI;
        float ang = atan2(d.y, d.x);
        if (ang < 0.0) ang += TWO_PI;
        // Distance behind the leading head in [0, 1) going counter-clockwise.
        float behind = frac((head - ang) / TWO_PI);

        float arc_span = 0.76;
        float tail = 1.0 - smoothstep(0.0, arc_span, behind);
        float arc_mask = pow(saturate(tail), 1.35) * ring_aa;

        // Rounded circular cap at the leading edge of the arc.
        float2 head_pos = float2(cos(head), sin(head)) * radius;
        float cap_aa = 1.0 - smoothstep(thick * 0.5 - 0.75, thick * 0.5 + 0.75, length(d - head_pos));
        float spinner_alpha = saturate(max(track_alpha, max(arc_mask * 0.96, cap_aa * 0.96)));

        col = lerp(col, float3(1.0, 1.0, 1.0), spinner_alpha);
    }

    if ((flags & 1u) != 0u) {
        col = srgb_to_pq(col, max(paper_white_nits, 80.0));
    }
    return float4(col, 1.0);
}
"#;

struct SlideTexture {
    texture: ID3D12Resource,
    width: u32,
    height: u32,
}

struct Pass {
    views: ID3D12DescriptorHeap,
    cpu: usize,
    gpu: u64,
    step: u32,
    next: AtomicU32,
    root: ID3D12RootSignature,
    pipelines: Vec<(i32, Option<ID3D12PipelineState>)>,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Pass {}
unsafe impl Sync for Pass {}

impl Pass {
    fn new(device: &ID3D12Device) -> windows::core::Result<Self> {
        let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
        let range = D3D12_DESCRIPTOR_RANGE {
            RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
            NumDescriptors: 2,
            BaseShaderRegister: 0,
            RegisterSpace: 0,
            OffsetInDescriptorsFromTableStart: D3D12_DESCRIPTOR_RANGE_OFFSET_APPEND,
        };
        let params = [
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                        NumDescriptorRanges: 1,
                        pDescriptorRanges: &range,
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
            },
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    Constants: D3D12_ROOT_CONSTANTS {
                        ShaderRegister: 0,
                        RegisterSpace: 0,
                        Num32BitValues: 14,
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
            },
        ];
        let sampler = D3D12_STATIC_SAMPLER_DESC {
            Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            ComparisonFunc: D3D12_COMPARISON_FUNC_NEVER,
            MaxLOD: f32::MAX,
            ShaderRegister: 0,
            RegisterSpace: 0,
            ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
            ..Default::default()
        };
        let desc = D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: params.len() as u32,
            pParameters: params.as_ptr(),
            NumStaticSamplers: 1,
            pStaticSamplers: &sampler,
            Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
        };
        // SAFETY: `desc` points at live stack structs through serialization.
        unsafe {
            let mut blob: Option<windows::Win32::Graphics::Direct3D::ID3DBlob> = None;
            D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None)?;
            let blob = blob.ok_or_else(windows::core::Error::empty)?;
            let bytes = std::slice::from_raw_parts(
                blob.GetBufferPointer().cast::<u8>(),
                blob.GetBufferSize(),
            );
            let root: ID3D12RootSignature = device.CreateRootSignature(0, bytes)?;
            let views: ID3D12DescriptorHeap = device.CreateDescriptorHeap(
                &D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: kind,
                    NumDescriptors: RING_PAIRS * 2,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                    NodeMask: 0,
                },
            )?;
            Ok(Self {
                cpu: views.GetCPUDescriptorHandleForHeapStart().ptr,
                gpu: views.GetGPUDescriptorHandleForHeapStart().ptr,
                step: device.GetDescriptorHandleIncrementSize(kind),
                views,
                next: AtomicU32::new(0),
                root,
                pipelines: Vec::new(),
            })
        }
    }

    fn pipeline(&mut self, device: &ID3D12Device, format: DXGI_FORMAT) -> Option<ID3D12PipelineState> {
        if let Some((_, pso)) = self.pipelines.iter().find(|(f, _)| *f == format.0) {
            return pso.clone();
        }
        let pso = match self.make(device, format) {
            Ok(pso) => Some(pso),
            Err(e) => {
                tracing::warn!(error = %e, format = format.0, "loading screens: failed to build render pipeline");
                None
            }
        };
        self.pipelines.push((format.0, pso.clone()));
        pso
    }

    fn make(&self, device: &ID3D12Device, format: DXGI_FORMAT) -> windows::core::Result<ID3D12PipelineState> {
        use windows::core::s;
        let vs = crate::host::compile(SHADER_SOURCE, s!("vs_main"), s!("vs_5_1"))?;
        let ps = crate::host::compile(SHADER_SOURCE, s!("ps_main"), s!("ps_5_1"))?;
        let code = |bytes: &[u8]| D3D12_SHADER_BYTECODE {
            pShaderBytecode: bytes.as_ptr().cast(),
            BytecodeLength: bytes.len(),
        };
        let mut blending = D3D12_BLEND_DESC::default();
        blending.RenderTarget[0] = D3D12_RENDER_TARGET_BLEND_DESC {
            BlendEnable: false.into(),
            LogicOp: D3D12_LOGIC_OP_NOOP,
            RenderTargetWriteMask: D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8,
            ..Default::default()
        };
        let mut targets = [DXGI_FORMAT_UNKNOWN; 8];
        targets[0] = format;
        // SAFETY: `desc` references live shader bytecode and root signature.
        unsafe {
            let desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&self.root),
                VS: code(&vs[..]),
                PS: code(&ps[..]),
                BlendState: blending,
                SampleMask: u32::MAX,
                RasterizerState: D3D12_RASTERIZER_DESC {
                    FillMode: D3D12_FILL_MODE_SOLID,
                    CullMode: D3D12_CULL_MODE_NONE,
                    DepthClipEnable: true.into(),
                    ..Default::default()
                },
                PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                NumRenderTargets: 1,
                RTVFormats: targets,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                ..Default::default()
            };
            device.CreateGraphicsPipelineState(&desc)
        }
    }
}

struct State {
    started: Option<Instant>,
    pass: Option<Pass>,
    pass_failed: bool,
    slides: Vec<(usize, Option<SlideTexture>)>,
}

static STATE: Mutex<State> = Mutex::new(State {
    started: None,
    pass: None,
    pass_failed: false,
    slides: Vec::new(),
});

fn spinner_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        !std::env::var("LARP_LOADING_SPINNER")
            .ok()
            .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false"))
    })
}

fn is_supported_image(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "bmp" | "gif" | "tif" | "tiff"
            )
        })
}

fn resolve_folder() -> Option<PathBuf> {
    if let Ok(env_dir) = std::env::var("LARP_LOADING_SCREENS") {
        let trimmed = env_dir.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            if p.is_dir() {
                return Some(p);
            }
            return None;
        }
    }
    let exe_dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    for folder in ["loading", "loading-screens"] {
        let dir = exe_dir.join(folder);
        if dir.is_dir() {
            return Some(dir);
        }
    }
    None
}

fn slides() -> &'static [PathBuf] {
    SLIDES.get_or_init(|| {
        let Some(dir) = resolve_folder() else {
            return Vec::new();
        };
        let Ok(entries) = std::fs::read_dir(&dir) else {
            return Vec::new();
        };
        let mut files: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file() && is_supported_image(p))
            .collect();
        files.sort();
        if !files.is_empty() {
            tracing::info!(
                folder = %dir.display(),
                count = files.len(),
                "loading screens: animated custom slideshow active"
            );
        }
        files
    })
}

/// Checks whether the user pressed Esc or F8 (after a 2-second startup grace
/// period so stale launcher clicks never hide the slideshow) to immediately
/// reveal any underlying menu/calibration/EULA screen.
fn poll_user_dismiss() -> bool {
    static FIRST_CHECK: OnceLock<Instant> = OnceLock::new();
    let started = *FIRST_CHECK.get_or_init(Instant::now);
    if started.elapsed().as_secs_f32() < 2.0 {
        return false;
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetAsyncKeyState(vkey: i32) -> i16;
    }
    // VK_ESCAPE (0x1B), VK_F8 (0x77)
    const KEYS: [i32; 2] = [0x1B, 0x77];
    for vk in KEYS {
        // SAFETY: plain Win32 key state query.
        if unsafe { GetAsyncKeyState(vk) } < 0 {
            USER_DISMISSED.store(true, Ordering::Release);
            tracing::info!(vk, "loading screens: dismissed by Esc/F8 to reveal underlying screen");
            return true;
        }
    }
    false
}

/// Fast check used on every present: returns `false` immediately once the 3D
/// world is running, while an interactive menu/UI is open, if the user
/// dismissed it, or when no custom loading images are present.
#[inline]
pub(crate) fn active() -> bool {
    if WORLD_ENTERED.load(Ordering::Relaxed)
        || UI_ACTIVE.load(Ordering::Relaxed)
        || USER_DISMISSED.load(Ordering::Relaxed)
        || slides().is_empty()
    {
        return false;
    }
    !poll_user_dismiss()
}

/// Temporarily hides or restores the custom loading screen when the game's own
/// menu/map UI opens or closes before the 3D world is entered.
pub fn set_ui_active(open: bool) {
    let prev = UI_ACTIVE.swap(open, Ordering::AcqRel);
    if prev != open && !WORLD_ENTERED.load(Ordering::Relaxed) && !slides().is_empty() {
        tracing::info!(
            ui_open = open,
            "loading screens: {} because game UI state changed",
            if open { "hidden" } else { "resumed" }
        );
    }
}

/// Whether the 3D world has started rendering.
#[inline]
pub(crate) fn world_entered() -> bool {
    WORLD_ENTERED.load(Ordering::Relaxed)
}

/// Called once the 3D world renders its first frame (e.g. DLSS/FSR world
/// dispatch or G-buffer match). Permanently hides the custom loading screen
/// and releases all GPU slide textures, pipelines, and descriptor heaps.
pub fn mark_world_entered() {
    if !WORLD_ENTERED.swap(true, Ordering::AcqRel) {
        crate::overlay::hide_top();
        if let Ok(mut guard) = STATE.lock() {
            guard.slides.clear();
            guard.pass = None;
        }
    }
}

/// Computes the top-anchored cover UV transform `(off_x, off_y, span_x, span_y)`
/// for a source image of `(src_w, src_h)` rendered onto `(dst_w, dst_h)` at
/// normalized slide progress `progress` in `[0.0, 1.0]` and `slide_index`.
///
/// - When the image is taller than the screen (`src_aspect < dst_aspect`, e.g.
///   16:9 art on a 21:9 ultrawide), the base crop anchors to the top (`off_y = 0`)
///   so the **bottom** is cropped, never the top.
/// - Applies a gentle Ken Burns zoom (`1.00 -> 1.065`) and subtle parallax pan
///   that alternates direction per slide while staying strictly inside `[0, 1]`
///   and keeping the top edge preserved.
fn slide_uv_rect(
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
    progress: f32,
    slide_index: usize,
) -> [f32; 4] {
    let p = progress.clamp(0.0, 1.0);
    let smooth = p * p * (3.0 - 2.0 * p);
    // Blend linear + smoothstep for a steady, cinematic Ken Burns curve.
    let motion = 0.65 * p + 0.35 * smooth;

    let src_aspect = (src_w.max(1) as f32) / (src_h.max(1) as f32);
    let dst_aspect = (dst_w.max(1) as f32) / (dst_h.max(1) as f32);

    let (base_span_x, base_span_y) = if src_aspect > dst_aspect {
        ((dst_aspect / src_aspect).clamp(0.01, 1.0), 1.0)
    } else {
        (1.0, (src_aspect / dst_aspect).clamp(0.01, 1.0))
    };

    // Slow zoom: 1.00 -> 1.065 across the slide's lifetime.
    let zoom = 1.0 + 0.065 * motion;
    let span_x = (base_span_x / zoom).clamp(0.01, 1.0);
    let span_y = (base_span_y / zoom).clamp(0.01, 1.0);

    let slack_x = (1.0 - span_x).max(0.0);
    let slack_y = (1.0 - span_y).max(0.0);

    // Gentle horizontal parallax drift (alternates left/right each slide).
    let dir = if slide_index.is_multiple_of(2) { 1.0 } else { -1.0 };
    let drift_x = dir * (motion - 0.5) * 0.45 * slack_x;
    let off_x = (0.5 * slack_x + drift_x).clamp(0.0, slack_x);

    // Strictly top-anchored vertical framing: starts at `0.0` (exact top edge)
    // and allows only a subtle downward parallax drift (<= 1.8% of image height)
    // so heads/skies near the top are never cropped off.
    let max_drift_y = (slack_y * 0.12).min(0.018);
    let off_y = (max_drift_y * motion).clamp(0.0, slack_y);

    [off_x, off_y, span_x, span_y]
}

/// Computes `(idx_a, progress_a, idx_b, progress_b, blend)` for `count` slides
/// at `elapsed` seconds since loading started, with C1-continuous motion across
/// every crossfade transition.
fn slideshow_frame(elapsed: f32, count: usize) -> (usize, f32, usize, f32, f32) {
    let t = elapsed.max(0.0);
    if count <= 1 {
        // Single image: gentle breathing Ken Burns zoom & parallax loop (16s period).
        let phase = (t * std::f32::consts::TAU / 16.0).cos();
        let p = 0.5 - 0.5 * phase;
        return (0, p, 0, p, 0.0);
    }

    let total_life = SLIDE_INTERVAL_SECS + CROSSFADE_SECS;
    let cycle = (t / SLIDE_INTERVAL_SECS).floor() as usize;
    let local_t = t - (cycle as f32) * SLIDE_INTERVAL_SECS;
    let curr = cycle % count;

    if cycle > 0 && local_t < CROSSFADE_SECS {
        let prev = (cycle + count - 1) % count;
        let raw = (local_t / CROSSFADE_SECS).clamp(0.0, 1.0);
        let blend = raw * raw * (3.0 - 2.0 * raw);
        let p_prev = ((SLIDE_INTERVAL_SECS + local_t) / total_life).clamp(0.0, 1.0);
        let p_curr = (local_t / total_life).clamp(0.0, 1.0);
        (prev, p_prev, curr, p_curr, blend)
    } else {
        let p_curr = (local_t / total_life).clamp(0.0, 1.0);
        (curr, p_curr, curr, p_curr, 0.0)
    }
}

/// Dynamically loaded Windows GDI+ API for zero-dependency PNG/JPG/BMP decoding.
mod gdiplus {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::sync::OnceLock;

    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

    #[repr(C)]
    struct StartupInput {
        version: u32,
        debug_event_callback: usize,
        suppress_background_thread: i32,
        suppress_external_codecs: i32,
    }

    #[repr(C)]
    struct RectI {
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    }

    #[repr(C)]
    struct BitmapData {
        width: u32,
        height: u32,
        stride: i32,
        pixel_format: i32,
        scan0: *mut u8,
        reserved: usize,
    }

    /// `PixelFormat32bppARGB` (BGRA in little-endian memory).
    const PIXEL_FORMAT_32BPP_ARGB: i32 = 0x0026_200A;
    const LOCK_MODE_READ: u32 = 1;
    const UNIT_PIXEL: i32 = 2;
    const INTERP_HIGH_QUALITY_BICUBIC: i32 = 7;

    type StartupFn = unsafe extern "system" fn(*mut usize, *const StartupInput, *mut c_void) -> i32;
    type CreateBitmapFromFileFn = unsafe extern "system" fn(*const u16, *mut *mut c_void) -> i32;
    type GetDimFn = unsafe extern "system" fn(*mut c_void, *mut u32) -> i32;
    type CreateBitmapFromScan0Fn =
        unsafe extern "system" fn(i32, i32, i32, i32, *mut u8, *mut *mut c_void) -> i32;
    type GetGraphicsFn = unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32;
    type SetInterpFn = unsafe extern "system" fn(*mut c_void, i32) -> i32;
    type DrawImageRectRectIFn = unsafe extern "system" fn(
        *mut c_void,
        *mut c_void,
        i32,
        i32,
        i32,
        i32,
        i32,
        i32,
        i32,
        i32,
        i32,
        *const c_void,
        usize,
        *mut c_void,
    ) -> i32;
    type LockBitsFn =
        unsafe extern "system" fn(*mut c_void, *const RectI, u32, i32, *mut BitmapData) -> i32;
    type UnlockBitsFn = unsafe extern "system" fn(*mut c_void, *mut BitmapData) -> i32;
    type DeleteGraphicsFn = unsafe extern "system" fn(*mut c_void) -> i32;
    type DisposeImageFn = unsafe extern "system" fn(*mut c_void) -> i32;

    struct Api {
        create_from_file: CreateBitmapFromFileFn,
        get_width: GetDimFn,
        get_height: GetDimFn,
        create_scan0: CreateBitmapFromScan0Fn,
        get_graphics: GetGraphicsFn,
        set_interp: SetInterpFn,
        draw_rect_rect: DrawImageRectRectIFn,
        lock_bits: LockBitsFn,
        unlock_bits: UnlockBitsFn,
        delete_graphics: DeleteGraphicsFn,
        dispose_image: DisposeImageFn,
    }

    static API: OnceLock<Option<Api>> = OnceLock::new();

    fn api() -> Option<&'static Api> {
        API.get_or_init(|| unsafe {
            let dll: Vec<u16> = "gdiplus.dll\0".encode_utf16().collect();
            let module = LoadLibraryW(dll.as_ptr());
            if module.is_null() {
                return None;
            }
            macro_rules! load {
                ($name:literal, $ty:ty) => {{
                    let p = GetProcAddress(module, concat!($name, "\0").as_ptr());
                    if p.is_none() {
                        return None;
                    }
                    std::mem::transmute::<_, $ty>(p.unwrap())
                }};
            }
            let startup: StartupFn = load!("GdiplusStartup", StartupFn);
            let input = StartupInput {
                version: 1,
                debug_event_callback: 0,
                suppress_background_thread: 0,
                suppress_external_codecs: 0,
            };
            let mut token: usize = 0;
            if startup(&mut token, &input, std::ptr::null_mut()) != 0 {
                return None;
            }
            Some(Api {
                create_from_file: load!("GdipCreateBitmapFromFile", CreateBitmapFromFileFn),
                get_width: load!("GdipGetImageWidth", GetDimFn),
                get_height: load!("GdipGetImageHeight", GetDimFn),
                create_scan0: load!("GdipCreateBitmapFromScan0", CreateBitmapFromScan0Fn),
                get_graphics: load!("GdipGetImageGraphicsContext", GetGraphicsFn),
                set_interp: load!("GdipSetInterpolationMode", SetInterpFn),
                draw_rect_rect: load!("GdipDrawImageRectRectI", DrawImageRectRectIFn),
                lock_bits: load!("GdipBitmapLockBits", LockBitsFn),
                unlock_bits: load!("GdipBitmapUnlockBits", UnlockBitsFn),
                delete_graphics: load!("GdipDeleteGraphics", DeleteGraphicsFn),
                dispose_image: load!("GdipDisposeImage", DisposeImageFn),
            })
        })
        .as_ref()
    }

    /// Decodes `path` preserving its full aspect ratio (clamped to `max_dim` on
    /// the long edge) into a tightly packed `BGRA8` buffer `(width, height, bytes)`.
    pub(super) fn decode_full_bgra(path: &Path, max_dim: u32) -> Option<(u32, u32, Vec<u8>)> {
        let api = api()?;
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
        let mut src_img: *mut c_void = std::ptr::null_mut();
        // SAFETY: valid wide null-terminated path & out pointer.
        if unsafe { (api.create_from_file)(wide.as_ptr(), &mut src_img) } != 0 || src_img.is_null() {
            return None;
        }

        let mut src_w: u32 = 0;
        let mut src_h: u32 = 0;
        let dim_ok = unsafe {
            (api.get_width)(src_img, &mut src_w) == 0 && (api.get_height)(src_img, &mut src_h) == 0
        };
        if !dim_ok || src_w == 0 || src_h == 0 {
            unsafe { (api.dispose_image)(src_img) };
            return None;
        }

        let long_edge = src_w.max(src_h);
        let (dst_w, dst_h) = if long_edge > max_dim {
            let scale = f64::from(max_dim) / f64::from(long_edge);
            (
                ((f64::from(src_w) * scale).round() as u32).clamp(1, max_dim),
                ((f64::from(src_h) * scale).round() as u32).clamp(1, max_dim),
            )
        } else {
            (src_w, src_h)
        };

        let mut dst_img: *mut c_void = std::ptr::null_mut();
        let ok = unsafe {
            (api.create_scan0)(
                dst_w as i32,
                dst_h as i32,
                0,
                PIXEL_FORMAT_32BPP_ARGB,
                std::ptr::null_mut(),
                &mut dst_img,
            ) == 0
                && !dst_img.is_null()
        };
        if !ok {
            unsafe { (api.dispose_image)(src_img) };
            return None;
        }

        let mut gfx: *mut c_void = std::ptr::null_mut();
        let drawn = unsafe {
            if (api.get_graphics)(dst_img, &mut gfx) == 0 && !gfx.is_null() {
                let _ = (api.set_interp)(gfx, INTERP_HIGH_QUALITY_BICUBIC);
                let st = (api.draw_rect_rect)(
                    gfx,
                    src_img,
                    0,
                    0,
                    dst_w as i32,
                    dst_h as i32,
                    0,
                    0,
                    src_w as i32,
                    src_h as i32,
                    UNIT_PIXEL,
                    std::ptr::null(),
                    0,
                    std::ptr::null_mut(),
                );
                let _ = (api.delete_graphics)(gfx);
                st == 0
            } else {
                false
            }
        };
        unsafe { (api.dispose_image)(src_img) };

        if !drawn {
            unsafe { (api.dispose_image)(dst_img) };
            return None;
        }

        let rect = RectI { x: 0, y: 0, width: dst_w as i32, height: dst_h as i32 };
        let mut data = BitmapData {
            width: 0,
            height: 0,
            stride: 0,
            pixel_format: 0,
            scan0: std::ptr::null_mut(),
            reserved: 0,
        };
        let locked = unsafe {
            (api.lock_bits)(dst_img, &rect, LOCK_MODE_READ, PIXEL_FORMAT_32BPP_ARGB, &mut data) == 0
                && !data.scan0.is_null()
        };
        let mut pixels = None;
        if locked {
            let row_bytes = (dst_w as usize) * 4;
            let mut out = vec![0u8; row_bytes * (dst_h as usize)];
            for y in 0..(dst_h as usize) {
                let src_row = unsafe { data.scan0.offset((y as isize) * (data.stride as isize)) };
                let dst_row = &mut out[y * row_bytes..(y + 1) * row_bytes];
                unsafe { std::ptr::copy_nonoverlapping(src_row, dst_row.as_mut_ptr(), row_bytes) };
            }
            unsafe { (api.unlock_bits)(dst_img, &mut data) };
            pixels = Some(out);
        }
        unsafe { (api.dispose_image)(dst_img) };
        pixels.map(|p| (dst_w, dst_h, p))
    }
}

/// Decodes a `.png`, `.jpg`, `.jpeg`, or `.bmp` image into tightly packed
/// top-down `RGBA8` bytes `(width, height, rgba)`. Clamps the long edge to
/// `max_dim` (pass `16384` for full resolution).
pub fn decode_image_rgba(path: &Path, max_dim: u32) -> Option<(u32, u32, Vec<u8>)> {
    let (w, h, mut px) = gdiplus::decode_full_bgra(path, max_dim)?;
    for chunk in px.chunks_exact_mut(4) {
        chunk.swap(0, 2); // BGRA -> RGBA
    }
    Some((w, h, px))
}

fn upload_slide_texture(
    host: &crate::host::Host,
    list: &ID3D12GraphicsCommandList,
    path: &Path,
    retired: &mut Vec<ID3D12Resource>,
) -> Option<SlideTexture> {
    let (width, height, bgra) = gdiplus::decode_full_bgra(path, MAX_SOURCE_DIM)?;
    let pitch = (width * 4).next_multiple_of(D3D12_TEXTURE_DATA_PITCH_ALIGNMENT);
    let total = u64::from(pitch) * u64::from(height);
    let (upload, mapped) = host.upload_buffer(crate::hostmem::Pool::Upload, total)?;
    if mapped.is_null() {
        return None;
    }

    let row_src_len = (width as usize) * 4;
    for y in 0..(height as usize) {
        let src_row = &bgra[y * row_src_len..(y + 1) * row_src_len];
        // SAFETY: `mapped` covers `pitch * height` bytes in a persistently mapped upload buffer.
        let dst_row = unsafe {
            std::slice::from_raw_parts_mut(mapped.add(y * pitch as usize), row_src_len)
        };
        dst_row.copy_from_slice(src_row);
    }

    let heap = D3D12_HEAP_PROPERTIES {
        Type: D3D12_HEAP_TYPE_DEFAULT,
        ..Default::default()
    };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: u64::from(width),
        Height: height,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
        Flags: D3D12_RESOURCE_FLAG_NONE,
        ..Default::default()
    };
    let mut tex: Option<ID3D12Resource> = None;
    // SAFETY: valid device, heap properties, and 2D texture descriptor.
    unsafe {
        host.device
            .CreateCommittedResource(
                &heap,
                D3D12_HEAP_FLAG_NONE,
                &desc,
                D3D12_RESOURCE_STATE_COPY_DEST,
                None,
                &mut tex,
            )
            .ok()?;
    }
    let texture = tex?;

    let footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
        Offset: 0,
        Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            Width: width,
            Height: height,
            Depth: 1,
            RowPitch: pitch,
        },
    };
    let mut dst = D3D12_TEXTURE_COPY_LOCATION {
        pResource: std::mem::ManuallyDrop::new(Some(texture.clone())),
        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
    };
    let mut src = D3D12_TEXTURE_COPY_LOCATION {
        pResource: std::mem::ManuallyDrop::new(Some(upload.clone())),
        Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: footprint },
    };
    let mut barrier = D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            Transition: std::mem::ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                pResource: std::mem::ManuallyDrop::new(Some(texture.clone())),
                Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                StateBefore: D3D12_RESOURCE_STATE_COPY_DEST,
                StateAfter: D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
            }),
        },
    };
    // SAFETY: `list` is open; `texture` is in `COPY_DEST` and transitions to `PIXEL_SHADER_RESOURCE`.
    unsafe {
        list.CopyTextureRegion(&dst, 0, 0, 0, &src, None);
        list.ResourceBarrier(std::slice::from_ref(&barrier));
        std::mem::ManuallyDrop::drop(&mut dst.pResource);
        std::mem::ManuallyDrop::drop(&mut src.pResource);
        std::mem::ManuallyDrop::drop(&mut (*barrier.Anonymous.Transition).pResource);
        std::mem::ManuallyDrop::drop(&mut barrier.Anonymous.Transition);
    }
    // Keep staging upload buffer alive until this frame finishes on the GPU.
    retired.push(upload);

    Some(SlideTexture { texture, width, height })
}

/// Renders the animated custom loading slide (with top-anchored cover crop,
/// slow Ken Burns zoom/parallax, crossfade, and bottom-right loading wheel)
/// directly onto `back` (which must be in `D3D12_RESOURCE_STATE_RENDER_TARGET`).
///
/// Returns GPU resources that must stay alive until `list` finishes executing
/// (newly staged upload buffers and the sampled slide textures).
pub(crate) fn record(
    host: &crate::host::Host,
    list: &ID3D12GraphicsCommandList,
    back: &ID3D12Resource,
    format: DXGI_FORMAT,
    width: u32,
    height: u32,
) -> Option<Vec<ID3D12Resource>> {
    if !active() || width == 0 || height == 0 {
        return None;
    }
    let files = slides();
    if files.is_empty() {
        return None;
    }

    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let started = *state.started.get_or_insert_with(Instant::now);
    let elapsed = started.elapsed().as_secs_f32();

    if state.pass.is_none() {
        if state.pass_failed {
            return None;
        }
        match Pass::new(&host.device) {
            Ok(p) => state.pass = Some(p),
            Err(e) => {
                tracing::warn!(error = %e, "loading screens: failed to initialize GPU pass");
                state.pass_failed = true;
                return None;
            }
        }
    }

    let (idx_a, prog_a, idx_b, prog_b, blend) = slideshow_frame(elapsed, files.len());
    let mut retired: Vec<ID3D12Resource> = Vec::with_capacity(4);

    // Lazily decode & upload active slides once into DEFAULT-heap textures.
    for idx in [idx_a, idx_b] {
        if !state.slides.iter().any(|(k, _)| *k == idx) {
            let uploaded = upload_slide_texture(host, list, &files[idx], &mut retired);
            state.slides.push((idx, uploaded));
        }
    }

    let slide_a = match state.slides.iter().find(|(k, _)| *k == idx_a).and_then(|(_, s)| s.as_ref()) {
        Some(s) => (s.texture.clone(), s.width, s.height),
        None => return None,
    };
    let (slide_b, effective_blend) = if blend > 0.0005 {
        match state.slides.iter().find(|(k, _)| *k == idx_b).and_then(|(_, s)| s.as_ref()) {
            Some(s) => ((s.texture.clone(), s.width, s.height), blend),
            None => (slide_a.clone(), 0.0),
        }
    } else {
        (slide_a.clone(), 0.0)
    };

    let pass = state.pass.as_mut()?;
    let pipeline = pass.pipeline(&host.device, format)?;

    let uv_a = slide_uv_rect(slide_a.1, slide_a.2, width, height, prog_a, idx_a);
    let uv_b = slide_uv_rect(slide_b.1, slide_b.2, width, height, prog_b, idx_b);

    let pair = pass.next.fetch_add(1, Ordering::Relaxed) % RING_PAIRS;
    let base_slot = pair * 2;
    let cpu0 = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: pass.cpu + (base_slot * pass.step) as usize };
    let cpu1 = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: pass.cpu + ((base_slot + 1) * pass.step) as usize };
    let gpu0 = D3D12_GPU_DESCRIPTOR_HANDLE { ptr: pass.gpu + u64::from(base_slot * pass.step) };

    let srv_desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1, ..Default::default() },
        },
    };
    let target = host.rtv(0, Some(back), None);

    let mut flags: u32 = 0;
    if crate::hdr::hdr_active() {
        flags |= 1;
    }
    if spinner_enabled() {
        flags |= 2;
    }
    let constants: [u32; 14] = [
        uv_a[0].to_bits(),
        uv_a[1].to_bits(),
        uv_a[2].to_bits(),
        uv_a[3].to_bits(),
        uv_b[0].to_bits(),
        uv_b[1].to_bits(),
        uv_b[2].to_bits(),
        uv_b[3].to_bits(),
        effective_blend.to_bits(),
        elapsed.to_bits(),
        (width as f32).to_bits(),
        (height as f32).to_bits(),
        crate::hdr::paper_white().to_bits(),
        flags,
    ];

    // SAFETY: `list` is open; `back` is in `RENDER_TARGET`; both slide textures
    // are in `PIXEL_SHADER_RESOURCE` and kept alive in `retired` for this frame.
    unsafe {
        host.device.CreateShaderResourceView(&slide_a.0, Some(&srv_desc), cpu0);
        host.device.CreateShaderResourceView(&slide_b.0, Some(&srv_desc), cpu1);
        list.SetDescriptorHeaps(&[Some(pass.views.clone())]);
        list.SetGraphicsRootSignature(&pass.root);
        list.SetPipelineState(&pipeline);
        list.SetGraphicsRootDescriptorTable(0, gpu0);
        list.SetGraphicsRoot32BitConstants(1, constants.len() as u32, constants.as_ptr().cast(), 0);
        list.OMSetRenderTargets(1, Some(&target), false, None);
        list.RSSetViewports(&[D3D12_VIEWPORT {
            TopLeftX: 0.0,
            TopLeftY: 0.0,
            Width: width as f32,
            Height: height as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        }]);
        list.RSSetScissorRects(&[RECT {
            left: 0,
            top: 0,
            right: width as i32,
            bottom: height as i32,
        }]);
        list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY(4));
        list.DrawInstanced(3, 1, 0, 0);
    }

    retired.push(slide_a.0);
    if effective_blend > 0.0005 {
        retired.push(slide_b.0);
    }
    Some(retired)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supported_image_extensions_detected() {
        assert!(is_supported_image(Path::new("art.png")));
        assert!(is_supported_image(Path::new("art.JPG")));
        assert!(is_supported_image(Path::new("art.jpeg")));
        assert!(is_supported_image(Path::new("art.bmp")));
        assert!(!is_supported_image(Path::new("readme.txt")));
        assert!(!is_supported_image(Path::new("no_ext")));
    }

    #[test]
    fn taller_image_crops_bottom_and_never_top() {
        // 16:9 image (1920x1080) displayed on 21:9 ultrawide (2560x1080).
        let [ox, oy, sx, sy] = slide_uv_rect(1920, 1080, 2560, 1080, 0.0, 0);
        assert!((ox - 0.0).abs() < 1e-5, "full width used at p=0");
        assert!((oy - 0.0).abs() < 1e-5, "top edge anchored at v=0");
        assert!((sx - 1.0).abs() < 1e-5, "full width span at p=0");
        assert!((sy - 0.75).abs() < 1e-4, "bottom 25% cropped, top 75% visible");
    }

    #[test]
    fn zoom_and_parallax_stay_within_unit_uv_and_preserve_top() {
        for (src_w, src_h, dst_w, dst_h) in [
            (1920, 1080, 2560, 1080),
            (2560, 1080, 1920, 1080),
            (3840, 2160, 2560, 1080),
            (1080, 1920, 2560, 1080),
        ] {
            for slide in 0..4 {
                for step in 0..=20 {
                    let p = step as f32 / 20.0;
                    let [ox, oy, sx, sy] = slide_uv_rect(src_w, src_h, dst_w, dst_h, p, slide);
                    assert!(ox >= -1e-6 && oy >= -1e-6, "negative offset: {ox}, {oy}");
                    assert!(ox + sx <= 1.0 + 1e-5, "x out of bounds: {ox} + {sx}");
                    assert!(oy + sy <= 1.0 + 1e-5, "y out of bounds: {oy} + {sy}");
                    assert!(oy <= 0.0181, "vertical offset drifted too far from top: {oy}");
                }
            }
        }
    }

    #[test]
    fn slideshow_transitions_are_continuous() {
        let (a0, p0, _, _, b0) = slideshow_frame(0.0, 2);
        assert_eq!((a0, b0), (0, 0.0));
        assert!(p0.abs() < 1e-5);

        // Just before and just after slide 0 -> slide 1 crossfade begins at t = 8.0s:
        let (a_before, p_before, _, _, blend_before) = slideshow_frame(SLIDE_INTERVAL_SECS - 0.001, 2);
        let (a_after, p_after, b_after, pb_after, blend_after) = slideshow_frame(SLIDE_INTERVAL_SECS + 0.001, 2);
        assert_eq!(a_before, 0);
        assert_eq!(a_after, 0);
        assert_eq!(b_after, 1);
        assert_eq!(blend_before, 0.0);
        assert!(blend_after < 0.01);
        assert!((p_after - p_before).abs() < 0.001, "continuous slide A motion across transition");
        assert!(pb_after < 0.001);
    }

    #[test]
    fn loading_screen_shaders_compile_cleanly() {
        use windows::core::s;
        let vs = crate::host::compile(SHADER_SOURCE, s!("vs_main"), s!("vs_5_1")).expect("vs_main compiles");
        let ps = crate::host::compile(SHADER_SOURCE, s!("ps_main"), s!("ps_5_1")).expect("ps_main compiles");
        assert!(!vs.is_empty());
        assert!(!ps.is_empty());
    }
}
