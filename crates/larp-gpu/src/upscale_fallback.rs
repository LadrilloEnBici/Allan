//! Bilinear fallback upscaling when DLSS or XeSS refuses or fails to evaluate
//! at the requested render/output sizes: samples the colour input's render-size
//! region bilinearly into the output texture via a lightweight compute pass at
//! the upscaler's slot in the command list so the picture keeps moving instead
//! of freezing on the previous frame (`LARP_UPSCALE_FALLBACK=0` turns it off).
//!
//! Ported from Darner (`625e10f`, GPL-3.0-or-later).

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::ID3DBlob;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::s;

use crate::host::Host;

const SOURCE: &str = r#"
#define RS "RootConstants(num32BitConstants=8, b0), DescriptorTable(SRV(t0), UAV(u0)), StaticSampler(s0, filter=FILTER_MIN_MAG_MIP_LINEAR, addressU=TEXTURE_ADDRESS_CLAMP, addressV=TEXTURE_ADDRESS_CLAMP)"
Texture2D<float4> source : register(t0);
RWTexture2D<float4> output : register(u0);
SamplerState smooth_ : register(s0);
cbuffer Sizes : register(b0) {
    float2 scale; // the render region over the source texture
    uint2 size;   // the output
    // Half a texel inside the render region: nothing past it is blended in.
    float2 low;
    float2 high;
};
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void cs(uint3 id : SV_DispatchThreadID) {
    if (any(id.xy >= size)) return;
    float2 uv = clamp((float2(id.xy) + 0.5) / float2(size) * scale, low, high);
    output[id.xy] = source.SampleLevel(smooth_, uv, 0);
}
"#;

/// Ring of descriptor pairs so views stay alive across in-flight frames.
const RING: u32 = 32;

struct Pass {
    root: ID3D12RootSignature,
    pso: ID3D12PipelineState,
    views: ID3D12DescriptorHeap,
    step: u32,
    next: u32,
}

// SAFETY: D3D12 objects are free-threaded; `next` is protected by `PASS`.
unsafe impl Send for Pass {}

static PASS: Mutex<Option<Pass>> = Mutex::new(None);
static RAN: AtomicU64 = AtomicU64::new(0);

/// Whether fallback bilinear upscaling is enabled (on by default unless
/// `LARP_UPSCALE_FALLBACK` is `0`/`off`/`false`).
pub(crate) fn enabled() -> bool {
    !std::env::var("LARP_UPSCALE_FALLBACK").is_ok_and(|v| {
        matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false")
    })
}

/// Records the bilinear fallback pass in place of a refused/failed upscaler
/// dispatch (`who` = `"DLSS"` or `"XeSS"`), logging on the first occurrence
/// and at powers of two. Returns `true` if the fallback was recorded.
pub(crate) fn instead_of_upscaler(
    who: &str,
    list: &ID3D12GraphicsCommandList,
    colour: &ID3D12Resource,
    render: [u32; 2],
    output: &ID3D12Resource,
    size: [u32; 2],
) -> bool {
    if render.contains(&0) || size.contains(&0) || !enabled() {
        return false;
    }
    let Some(host) = crate::host::host() else {
        return false;
    };
    if !record(host, list, colour, render, output, size) {
        return false;
    }
    let n = RAN.fetch_add(1, Relaxed) + 1;
    if n == 1 || n.is_power_of_two() {
        tracing::info!(
            n,
            upscaler = who,
            ?render,
            ?size,
            "fallback upscaling (bilinear): {who} could not evaluate at these sizes (LARP_UPSCALE_FALLBACK=0 off)"
        );
    }
    true
}

fn compile() -> windows::core::Result<ID3DBlob> {
    let mut code: Option<ID3DBlob> = None;
    // SAFETY: static HLSL source and entry/target literals live through the call.
    unsafe {
        D3DCompile(
            SOURCE.as_ptr().cast(),
            SOURCE.len(),
            s!("upscale_fallback"),
            None,
            None,
            s!("cs"),
            s!("cs_5_1"),
            0,
            0,
            &mut code,
            None,
        )?;
    }
    code.ok_or_else(windows::core::Error::empty)
}

impl Pass {
    fn new(host: &Host) -> windows::core::Result<Pass> {
        let cs = compile()?;
        // SAFETY: compiled DXBC blob lives through root signature & PSO creation.
        unsafe {
            let bytes = std::slice::from_raw_parts(cs.GetBufferPointer().cast::<u8>(), cs.GetBufferSize());
            let root: ID3D12RootSignature = host.device.CreateRootSignature(0, bytes)?;
            let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::ManuallyDrop::new(Some(root.clone())),
                CS: D3D12_SHADER_BYTECODE {
                    pShaderBytecode: cs.GetBufferPointer(),
                    BytecodeLength: cs.GetBufferSize(),
                },
                ..Default::default()
            };
            let pso = host.device.CreateComputePipelineState(&desc)?;
            let views = host.device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                NumDescriptors: 2 * RING,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })?;
            let step = host.device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV);
            Ok(Pass { root, pso, views, step, next: 0 })
        }
    }
}

/// Typed UAV-compatible format for the output texture (`None` for unsupported/sRGB).
pub(crate) fn store_format(format: DXGI_FORMAT) -> Option<DXGI_FORMAT> {
    Some(match format.0 {
        1 | 2 => DXGI_FORMAT_R32G32B32A32_FLOAT,
        9 | 10 => DXGI_FORMAT_R16G16B16A16_FLOAT,
        23 | 24 => DXGI_FORMAT_R10G10B10A2_UNORM,
        26 => DXGI_FORMAT_R11G11B10_FLOAT,
        27 | 28 => DXGI_FORMAT_R8G8B8A8_UNORM,
        _ => return None,
    })
}

/// Typed SRV-compatible format for the colour input texture.
pub(crate) fn read_format(format: DXGI_FORMAT) -> Option<DXGI_FORMAT> {
    store_format(format).or(match format.0 {
        29 | 87 | 91 => Some(format),
        90 => Some(DXGI_FORMAT_B8G8R8A8_UNORM),
        _ => None,
    })
}

/// Records the bilinear compute stretch into `list`.
pub(crate) fn record(
    host: &Host,
    list: &ID3D12GraphicsCommandList,
    source: &ID3D12Resource,
    render: [u32; 2],
    output: &ID3D12Resource,
    size: [u32; 2],
) -> bool {
    // SAFETY: live D3D12 resources.
    let (s, o) = unsafe { (source.GetDesc(), output.GetDesc()) };
    let (Some(read), Some(store)) = (read_format(s.Format), store_format(o.Format)) else {
        return false;
    };
    if s.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D
        || o.Flags & D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS != D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS
    {
        return false;
    }
    let mut pass = PASS.lock().unwrap_or_else(|e| e.into_inner());
    if pass.is_none() {
        match Pass::new(host) {
            Ok(p) => *pass = Some(p),
            Err(e) => {
                tracing::warn!(error = %e, "fallback upscaling: could not create compute pipeline");
                return false;
            }
        }
    }
    let Some(p) = pass.as_mut() else {
        return false;
    };
    let slot = p.next % RING;
    p.next = p.next.wrapping_add(1);
    let size = [size[0].min(o.Width as u32), size[1].min(o.Height)];
    if size.contains(&0) || s.Width == 0 || s.Height == 0 {
        return false;
    }
    let scale = [render[0] as f32 / s.Width as f32, render[1] as f32 / s.Height as f32].map(|v| v.clamp(0.0, 1.0));
    let texels = [s.Width as f32, s.Height as f32];
    let low = texels.map(|t| 0.5 / t);
    let high = [0, 1].map(|i| ((render[i] as f32 - 0.5) / texels[i]).max(low[i]));
    let constants = [
        scale[0].to_bits(),
        scale[1].to_bits(),
        size[0],
        size[1],
        low[0].to_bits(),
        low[1].to_bits(),
        high[0].to_bits(),
        high[1].to_bits(),
    ];
    // SAFETY: open command list, live resources, and a ring slot no frame in flight reads.
    unsafe {
        let cpu = p.views.GetCPUDescriptorHandleForHeapStart();
        let gpu = p.views.GetGPUDescriptorHandleForHeapStart();
        let at = |i: u32| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: cpu.ptr + ((2 * slot + i) * p.step) as usize };
        let srv = D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: read,
            ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Texture2D: D3D12_TEX2D_SRV { MipLevels: 1, ..Default::default() },
            },
        };
        host.device.CreateShaderResourceView(source, Some(&srv), at(0));
        let uav = D3D12_UNORDERED_ACCESS_VIEW_DESC {
            Format: store,
            ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
            Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                Texture2D: D3D12_TEX2D_UAV::default(),
            },
        };
        host.device.CreateUnorderedAccessView(output, None, Some(&uav), at(1));
        list.SetDescriptorHeaps(&[Some(p.views.clone())]);
        list.SetComputeRootSignature(&p.root);
        list.SetPipelineState(&p.pso);
        list.SetComputeRoot32BitConstants(0, 8, constants.as_ptr().cast(), 0);
        list.SetComputeRootDescriptorTable(
            1,
            D3D12_GPU_DESCRIPTOR_HANDLE { ptr: gpu.ptr + u64::from(2 * slot * p.step) },
        );
        list.Dispatch(size[0].div_ceil(8), size[1].div_ceil(8), 1);
        list.ResourceBarrier(&[D3D12_RESOURCE_BARRIER {
            Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
            Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
            Anonymous: D3D12_RESOURCE_BARRIER_0 {
                UAV: std::mem::ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER {
                    pResource: std::mem::ManuallyDrop::new(std::mem::transmute_copy(output)),
                }),
            },
        }]);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_shader_compiles_with_d3dcompile() {
        let blob = compile().expect("upscale_fallback HLSL must compile");
        // SAFETY: valid compiled DXBC blob.
        assert!(unsafe { blob.GetBufferSize() } > 0);
    }

    #[test]
    fn format_tables_map_typeless_and_reject_srgb_uav() {
        assert_eq!(store_format(DXGI_FORMAT_R16G16B16A16_TYPELESS), Some(DXGI_FORMAT_R16G16B16A16_FLOAT));
        assert_eq!(store_format(DXGI_FORMAT_R11G11B10_FLOAT), Some(DXGI_FORMAT_R11G11B10_FLOAT));
        assert_eq!(store_format(DXGI_FORMAT_R8G8B8A8_UNORM_SRGB), None);
        assert_eq!(read_format(DXGI_FORMAT_R8G8B8A8_UNORM_SRGB), Some(DXGI_FORMAT_R8G8B8A8_UNORM_SRGB));
        assert_eq!(read_format(DXGI_FORMAT_B8G8R8A8_TYPELESS), Some(DXGI_FORMAT_B8G8R8A8_UNORM));
        assert_eq!(read_format(DXGI_FORMAT_D32_FLOAT), None);
    }
}
