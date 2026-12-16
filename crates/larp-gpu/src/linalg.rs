//! DirectX 12 Shader Model 6.10 and Retail DirectX Linear Algebra (`dx::linalg::Matrix` /
//! Cooperative Vectors & WaveMMA FP16 + INT8) capability probing and feature-flag gating.
//!
//! ABI constants and structures match Microsoft Direct3D 12 Agility SDK 1.621.0 (`d3d12.h`).
//! Supports both **FP16** (NVIDIA RTXNS / RTX 20–50 Tensor Cores, AMD RDNA 4, Intel Arc XMX)
//! and **INT8** matrix operations. When hardware, driver, or runtime lacks SM 6.10 LinAlg,
//! neural features fall back cleanly with zero crashes.

use std::sync::OnceLock;

use windows::Win32::Graphics::{
    Direct3D::D3D_FEATURE_LEVEL_12_0,
    Direct3D12::{
        D3D_SHADER_MODEL, D3D12_FEATURE, D3D12_FEATURE_DATA_SHADER_MODEL,
        D3D12_FEATURE_SHADER_MODEL, D3D12CreateDevice, ID3D12Device,
    },
    Dxgi::{CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, IDXGIAdapter1, IDXGIFactory4},
};

/// `D3D_SHADER_MODEL_6_10` from Agility SDK 1.621.0 (`d3d12.h`).
pub const D3D_SHADER_MODEL_6_10: i32 = 0x6a;
/// `D3D_SHADER_MODEL_6_9`.
pub const D3D_SHADER_MODEL_6_9: i32 = 0x69;
/// `D3D_SHADER_MODEL_6_8`.
pub const D3D_SHADER_MODEL_6_8: i32 = 0x68;
/// `D3D_SHADER_MODEL_6_7`.
pub const D3D_SHADER_MODEL_6_7: i32 = 0x67;
/// `D3D_SHADER_MODEL_6_6`.
pub const D3D_SHADER_MODEL_6_6: i32 = 0x66;

/// `D3D12_FEATURE_LINEAR_ALGEBRA_SUPPORT` (`d3d12.h`, Agility SDK 1.621.0).
const D3D12_FEATURE_LINEAR_ALGEBRA_SUPPORT: D3D12_FEATURE = D3D12_FEATURE(77);
/// `D3D12_FEATURE_LINEAR_ALGEBRA_MATRIX_OPERATION_SUPPORT` (`d3d12.h`, Agility SDK 1.621.0).
const D3D12_FEATURE_LINEAR_ALGEBRA_MATRIX_OPERATION_SUPPORT: D3D12_FEATURE = D3D12_FEATURE(78);

/// `D3D12_LINEAR_ALGEBRA_TIER_1_0`.
pub const LINEAR_ALGEBRA_TIER_1_0: u32 = 0x10;

/// `D3D12_LINEAR_ALGEBRA_DATATYPE` values from Agility SDK 1.621.0 (`d3d12.h`).
const DT_NONE: u32 = 0;
const DT_SINT32: u32 = 4;
const DT_FLOAT16: u32 = 7;
const DT_FLOAT32: u32 = 8;
const DT_SINT8: u32 = 18;
#[allow(dead_code)]
const DT_UINT8: u32 = 19;
#[allow(dead_code)]
const DT_FLOAT8_E4M3FN: u32 = 20;
#[allow(dead_code)]
const DT_FLOAT8_E5M2: u32 = 21;
#[allow(dead_code)]
const DT_BFLOAT16: u32 = 22;

/// `D3D12_LINEAR_ALGEBRA_OPERATION_TYPE` values from Agility SDK 1.621.0.
const OP_WAVE_MATRIX_MULTIPLY: u32 = 1;
const OP_THREAD_VECTOR_MATRIX_MULTIPLY: u32 = 3;

/// `D3D12_LINEAR_ALGEBRA_MULTIPLICATION_SUPPORT_FLAG_SUPPORTED`.
const MUL_FLAG_SUPPORTED: u32 = 1;

#[repr(C)]
#[derive(Default)]
struct FeatureDataLinearAlgebraSupport {
    linear_algebra_tier: u32,
}

/// Exact 40-byte ABI layout of `D3D12_FEATURE_DATA_LINEAR_ALGEBRA_MATRIX_OPERATION_SUPPORT`
/// (`OperationType` + 36-byte union whose largest arm is `ThreadGroupMatrixMultiply`).
#[repr(C)]
#[derive(Clone, Copy)]
struct FeatureDataLinearAlgebraMatrixOperationSupport {
    operation_type: u32,
    payload: [u32; 9],
}

impl FeatureDataLinearAlgebraMatrixOperationSupport {
    fn thread_vec_mat_mul(vec_in: u32, mat_in: u32, bias_in: u32, vec_out: u32) -> Self {
        let mut s = Self {
            operation_type: OP_THREAD_VECTOR_MATRIX_MULTIPLY,
            payload: [0; 9],
        };
        s.payload[0] = vec_in;
        s.payload[1] = mat_in;
        s.payload[2] = bias_in;
        s.payload[3] = vec_out;
        s
    }

    fn thread_vec_mat_flags(&self) -> u32 {
        self.payload[4]
    }

    fn wave_mat_mul(wave_size: u32, a: u32, b: u32, acc: u32, m: u32, k: u32, n: u32) -> Self {
        let mut s = Self {
            operation_type: OP_WAVE_MATRIX_MULTIPLY,
            payload: [0; 9],
        };
        s.payload[0] = wave_size;
        s.payload[1] = a;
        s.payload[2] = b;
        s.payload[3] = acc;
        s.payload[4] = m;
        s.payload[5] = k;
        s.payload[6] = n;
        s
    }

    fn wave_mat_flags(&self) -> u32 {
        self.payload[7]
    }
}

/// Hardware + driver SM 6.10 / Retail DirectX Linear Algebra (FP16 + INT8) capability snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Caps {
    pub adapter_name: String,
    pub highest_shader_model: i32,
    pub shader_model_6_10: bool,
    pub linear_algebra_tier: u32,
    pub coop_vec_int8: bool,
    pub wave_mma_int8: bool,
    pub coop_vec_fp16: bool,
    pub wave_mma_fp16: bool,
    pub neural_denoiser_ready: bool,
    pub neural_radiance_cache_ready: bool,
}

impl Caps {
    /// Human-readable shader model string (e.g. `"6.10"`, `"6.8"`, `"6.6"`).
    pub fn sm_string(&self) -> String {
        format_shader_model(self.highest_shader_model)
    }

    /// Stable `key=value` representation parsed by `allan-launcher` PC Setup.
    pub fn to_kv(&self) -> String {
        format!(
            "adapter={}\nsm={}\nsm610={}\nlinalg_tier=0x{:x}\nint8_coop_vec={}\nint8_wave_mma={}\nfp16_coop_vec={}\nfp16_wave_mma={}\nneural_ready={}\nnrc_ready={}\n",
            self.adapter_name,
            self.sm_string(),
            self.shader_model_6_10,
            self.linear_algebra_tier,
            self.coop_vec_int8,
            self.wave_mma_int8,
            self.coop_vec_fp16,
            self.wave_mma_fp16,
            self.neural_denoiser_ready,
            self.neural_radiance_cache_ready,
        )
    }
}

pub fn format_shader_model(sm: i32) -> String {
    if sm <= 0 {
        return "unknown".to_owned();
    }
    let major = (sm >> 4) & 0xf;
    let minor = sm & 0xf;
    format!("{major}.{minor}")
}

/// Probes SM 6.10 and LinAlg INT8 matrix operation support on `device`.
pub fn probe_device(device: &ID3D12Device, adapter_name: Option<String>) -> Caps {
    let highest_shader_model = query_highest_shader_model(device);
    let shader_model_6_10 = highest_shader_model >= D3D_SHADER_MODEL_6_10;

    let mut linalg = FeatureDataLinearAlgebraSupport::default();
    // SAFETY: `linalg` matches `D3D12_FEATURE_DATA_LINEAR_ALGEBRA_SUPPORT` (4 bytes).
    let linalg_ok = unsafe {
        device
            .CheckFeatureSupport(
                D3D12_FEATURE_LINEAR_ALGEBRA_SUPPORT,
                (&raw mut linalg).cast(),
                size_of_val(&linalg) as u32,
            )
            .is_ok()
    };
    let linear_algebra_tier = if linalg_ok { linalg.linear_algebra_tier } else { 0 };

    let mut coop_vec_int8 = false;
    let mut wave_mma_int8 = false;
    let mut coop_vec_fp16 = false;
    let mut wave_mma_fp16 = false;
    if linear_algebra_tier >= LINEAR_ALGEBRA_TIER_1_0 {
        let query_vec = |v_in: u32, m_in: u32, b_in: u32, v_out: u32| -> bool {
            let mut op = FeatureDataLinearAlgebraMatrixOperationSupport::thread_vec_mat_mul(
                v_in, m_in, b_in, v_out,
            );
            // SAFETY: `op` matches `D3D12_FEATURE_DATA_LINEAR_ALGEBRA_MATRIX_OPERATION_SUPPORT` (40 bytes).
            let ok = unsafe {
                device
                    .CheckFeatureSupport(
                        D3D12_FEATURE_LINEAR_ALGEBRA_MATRIX_OPERATION_SUPPORT,
                        (&raw mut op).cast(),
                        size_of_val(&op) as u32,
                    )
                    .is_ok()
            };
            ok && (op.thread_vec_mat_flags() & MUL_FLAG_SUPPORTED) != 0
        };

        let query_wave = |wave: u32, a: u32, b: u32, acc: u32| -> bool {
            let mut op = FeatureDataLinearAlgebraMatrixOperationSupport::wave_mat_mul(
                wave, a, b, acc, 16, 16, 16,
            );
            // SAFETY: `op` matches `D3D12_FEATURE_DATA_LINEAR_ALGEBRA_MATRIX_OPERATION_SUPPORT` (40 bytes).
            let ok = unsafe {
                device
                    .CheckFeatureSupport(
                        D3D12_FEATURE_LINEAR_ALGEBRA_MATRIX_OPERATION_SUPPORT,
                        (&raw mut op).cast(),
                        size_of_val(&op) as u32,
                    )
                    .is_ok()
            };
            ok && (op.wave_mat_flags() & MUL_FLAG_SUPPORTED) != 0
        };

        // 1. Cooperative Vector / ThreadVectorMatrixMultiply INT8
        for (v_in, m_in, b_in, v_out) in [
            (DT_SINT8, DT_SINT8, DT_SINT32, DT_SINT32),
            (DT_SINT8, DT_SINT8, DT_NONE, DT_SINT32),
            (DT_SINT8, DT_SINT8, DT_FLOAT16, DT_FLOAT16),
            (DT_FLOAT16, DT_SINT8, DT_FLOAT16, DT_FLOAT16),
        ] {
            if query_vec(v_in, m_in, b_in, v_out) {
                coop_vec_int8 = true;
                break;
            }
        }

        // 2. Cooperative Vector / ThreadVectorMatrixMultiply FP16 (NVIDIA RTXNS / NRC standard)
        for (v_in, m_in, b_in, v_out) in [
            (DT_FLOAT16, DT_FLOAT16, DT_FLOAT16, DT_FLOAT16),
            (DT_FLOAT16, DT_FLOAT16, DT_NONE, DT_FLOAT16),
            (DT_FLOAT16, DT_FLOAT16, DT_FLOAT32, DT_FLOAT32),
        ] {
            if query_vec(v_in, m_in, b_in, v_out) {
                coop_vec_fp16 = true;
                break;
            }
        }

        // 3. Wave Matrix Multiply 16×16×16 (INT8 & FP16, wave32 or wave64)
        for wave in [32u32, 64u32] {
            if !wave_mma_int8 && query_wave(wave, DT_SINT8, DT_SINT8, DT_SINT32) {
                wave_mma_int8 = true;
            }
            if !wave_mma_fp16
                && (query_wave(wave, DT_FLOAT16, DT_FLOAT16, DT_FLOAT16)
                    || query_wave(wave, DT_FLOAT16, DT_FLOAT16, DT_FLOAT32))
            {
                wave_mma_fp16 = true;
            }
        }
    }

    let neural_denoiser_ready = evaluate_neural_ready(
        shader_model_6_10,
        linear_algebra_tier,
        coop_vec_int8,
        wave_mma_int8,
        coop_vec_fp16,
        wave_mma_fp16,
    );
    let neural_radiance_cache_ready =
        evaluate_nrc_ready(shader_model_6_10, linear_algebra_tier, coop_vec_fp16, wave_mma_fp16);

    Caps {
        adapter_name: adapter_name.unwrap_or_else(|| "Unknown GPU".to_owned()),
        highest_shader_model,
        shader_model_6_10,
        linear_algebra_tier,
        coop_vec_int8,
        wave_mma_int8,
        coop_vec_fp16,
        wave_mma_fp16,
        neural_denoiser_ready,
        neural_radiance_cache_ready,
    }
}

fn query_highest_shader_model(device: &ID3D12Device) -> i32 {
    for candidate in [
        D3D_SHADER_MODEL_6_10,
        D3D_SHADER_MODEL_6_9,
        D3D_SHADER_MODEL_6_8,
        D3D_SHADER_MODEL_6_7,
        D3D_SHADER_MODEL_6_6,
    ] {
        let mut data = D3D12_FEATURE_DATA_SHADER_MODEL {
            HighestShaderModel: D3D_SHADER_MODEL(candidate),
        };
        // SAFETY: `data` matches `D3D12_FEATURE_DATA_SHADER_MODEL`.
        let ok = unsafe {
            device
                .CheckFeatureSupport(
                    D3D12_FEATURE_SHADER_MODEL,
                    (&raw mut data).cast(),
                    size_of_val(&data) as u32,
                )
                .is_ok()
        };
        if ok {
            return data.HighestShaderModel.0;
        }
    }
    0
}

pub fn evaluate_neural_ready(
    sm_6_10: bool,
    linalg_tier: u32,
    coop_vec_int8: bool,
    wave_mma_int8: bool,
    coop_vec_fp16: bool,
    wave_mma_fp16: bool,
) -> bool {
    sm_6_10
        && linalg_tier >= LINEAR_ALGEBRA_TIER_1_0
        && (coop_vec_fp16 || wave_mma_fp16 || coop_vec_int8 || wave_mma_int8)
}

pub fn evaluate_nrc_ready(
    sm_6_10: bool,
    linalg_tier: u32,
    coop_vec_fp16: bool,
    wave_mma_fp16: bool,
) -> bool {
    sm_6_10 && linalg_tier >= LINEAR_ALGEBRA_TIER_1_0 && (coop_vec_fp16 || wave_mma_fp16)
}

/// Creates a lightweight standalone D3D12 device (using the binary's Agility SDK export)
/// and probes SM 6.10 / LinAlg INT8 capabilities. Used by `vodka gpu-caps`.
pub fn probe_standalone() -> Result<Caps, String> {
    // SAFETY: standard D3D12 device creation and DXGI adapter lookup.
    unsafe {
        let mut device: Option<ID3D12Device> = None;
        D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut device)
            .map_err(|e| format!("D3D12CreateDevice failed: {e}"))?;
        let device = device.ok_or_else(|| "D3D12CreateDevice returned no device".to_owned())?;
        let adapter_name = CreateDXGIFactory2::<IDXGIFactory4>(DXGI_CREATE_FACTORY_FLAGS(0))
            .ok()
            .and_then(|f| f.EnumAdapterByLuid::<IDXGIAdapter1>(device.GetAdapterLuid()).ok())
            .and_then(|a| a.GetDesc1().ok())
            .map(|d| {
                let end = d.Description.iter().position(|&c| c == 0).unwrap_or(d.Description.len());
                String::from_utf16_lossy(&d.Description[..end])
            });
        Ok(probe_device(&device, adapter_name))
    }
}

static HOST_CAPS: OnceLock<Caps> = OnceLock::new();

/// Whether the user requested the SM 6.10 INT8 Neural Denoiser (`LARP_NEURAL_DENOISER=1`).
pub fn neural_denoiser_requested() -> bool {
    matches!(
        std::env::var("LARP_NEURAL_DENOISER").as_deref(),
        Ok("1" | "true" | "TRUE" | "yes" | "on")
    )
}

/// Probes and caches host SM 6.10 / LinAlg INT8 capabilities during `Host::new`.
/// Automatically gates `LARP_NEURAL_DENOISER` off when the hardware/driver lacks support.
pub fn init_host(device: &ID3D12Device, adapter_name: Option<String>) -> &'static Caps {
    HOST_CAPS.get_or_init(|| {
        let caps = probe_device(device, adapter_name);
        tracing::info!(
            adapter = %caps.adapter_name,
            shader_model = %caps.sm_string(),
            sm_6_10 = caps.shader_model_6_10,
            linalg_tier = format_args!("0x{:x}", caps.linear_algebra_tier),
            coop_vec_fp16 = caps.coop_vec_fp16,
            wave_mma_fp16 = caps.wave_mma_fp16,
            coop_vec_int8 = caps.coop_vec_int8,
            wave_mma_int8 = caps.wave_mma_int8,
            neural_denoiser_ready = caps.neural_denoiser_ready,
            neural_radiance_cache_ready = caps.neural_radiance_cache_ready,
            "host device: SM 6.10 / DirectX Linear Algebra (FP16 + INT8) capabilities"
        );
        if neural_denoiser_requested() && !caps.neural_denoiser_ready {
            tracing::warn!(
                shader_model = %caps.sm_string(),
                linalg_tier = format_args!("0x{:x}", caps.linear_algebra_tier),
                "LARP_NEURAL_DENOISER=1 requested, but GPU/driver does not support SM 6.10 + DirectX Linear Algebra; automatically disabling neural denoiser and falling back to stock SM 6.6"
            );
        }
        caps
    })
}

/// Returns cached host capabilities once `Host::new` has run.
pub fn caps() -> Option<&'static Caps> {
    HOST_CAPS.get()
}

/// `true` only when `LARP_NEURAL_DENOISER=1` AND the host GPU/driver passed SM 6.10 + LinAlg checks.
pub fn neural_denoiser_active() -> bool {
    neural_denoiser_requested() && HOST_CAPS.get().is_some_and(|c| c.neural_denoiser_ready)
}

/// `true` when the host GPU/driver supports SM 6.10 FP16 Cooperative Vectors (`Matrix<F16>`).
pub fn neural_denoiser_fp16_ready() -> bool {
    HOST_CAPS.get().is_some_and(|c| {
        c.shader_model_6_10 && c.linear_algebra_tier >= LINEAR_ALGEBRA_TIER_1_0 && c.coop_vec_fp16
    })
}

/// `true` when the host GPU/driver supports SM 6.10 INT8 Cooperative Vectors (`Matrix<I8>`).
pub fn neural_denoiser_int8_ready() -> bool {
    HOST_CAPS.get().is_some_and(|c| {
        c.shader_model_6_10 && c.linear_algebra_tier >= LINEAR_ALGEBRA_TIER_1_0 && c.coop_vec_int8
    })
}

/// `true` when the host GPU/driver supports SM 6.10 FP16 `dx::linalg` Tensor Core acceleration
/// for Allan's Neural Radiance Cache (`LARP_NEURAL_RADIANCE_CACHE=1`).
pub fn neural_radiance_cache_hw_ready() -> bool {
    HOST_CAPS.get().is_some_and(|c| c.neural_radiance_cache_ready && c.coop_vec_fp16)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abi_struct_sizes_match_agility_1621_header() {
        assert_eq!(size_of::<FeatureDataLinearAlgebraSupport>(), 4);
        assert_eq!(size_of::<FeatureDataLinearAlgebraMatrixOperationSupport>(), 40);
    }

    #[test]
    fn formats_shader_model_versions_cleanly() {
        assert_eq!(format_shader_model(D3D_SHADER_MODEL_6_10), "6.10");
        assert_eq!(format_shader_model(D3D_SHADER_MODEL_6_9), "6.9");
        assert_eq!(format_shader_model(D3D_SHADER_MODEL_6_6), "6.6");
        assert_eq!(format_shader_model(0), "unknown");
    }

    #[test]
    fn neural_ready_requires_sm610_linalg_tier_and_fp16_or_int8_op() {
        assert!(evaluate_neural_ready(true, LINEAR_ALGEBRA_TIER_1_0, true, false, false, false));
        assert!(evaluate_neural_ready(true, LINEAR_ALGEBRA_TIER_1_0, false, true, false, false));
        assert!(evaluate_neural_ready(true, LINEAR_ALGEBRA_TIER_1_0, false, false, true, false));
        assert!(evaluate_neural_ready(true, LINEAR_ALGEBRA_TIER_1_0, false, false, false, true));
        assert!(!evaluate_neural_ready(false, LINEAR_ALGEBRA_TIER_1_0, true, true, true, true));
        assert!(!evaluate_neural_ready(true, 0, true, true, true, true));
        assert!(!evaluate_neural_ready(true, LINEAR_ALGEBRA_TIER_1_0, false, false, false, false));

        assert!(evaluate_nrc_ready(true, LINEAR_ALGEBRA_TIER_1_0, true, false));
        assert!(evaluate_nrc_ready(true, LINEAR_ALGEBRA_TIER_1_0, false, true));
        assert!(!evaluate_nrc_ready(false, LINEAR_ALGEBRA_TIER_1_0, true, true));
        assert!(!evaluate_nrc_ready(true, LINEAR_ALGEBRA_TIER_1_0, false, false));
    }
}
