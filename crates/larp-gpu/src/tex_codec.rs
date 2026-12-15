//! Offline texture mod toolkit:
//! - Hardware/WARP D3D12 decoder for any `.dds` format (BC7 all 8 modes, BC6H,
//!   BC5 normal maps, BC4, BC3, BC2, BC1, RGBA8, BGRA8, HDR) -> `RGBA8` & PNG.
//! - Pure-Rust PNG writer (via workspace `zlib-rs`) & contact-sheet generator.
//! - High-quality pure-Rust BC7 (Mode 6 + verified Mode 1 2-subset partitions),
//!   BC1, BC3, BC5, and RGBA8 encoder with sRGB-aware full mipmap generation.
//! - 50/50 UV alignment overlay & side-by-side comparison generator.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::{D3D_FEATURE_LEVEL_11_0, ID3DBlob};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory4};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, WaitForSingleObject};

use crate::tex_replace::{self, DdsTexture, FormatInfo};

// ---------------------------------------------------------------------------
// PNG Writer (pure Rust using workspace `zlib-rs`)

fn push_png_chunk(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(tag);
    out.extend_from_slice(data);
    let crc = zlib_rs::crc32::crc32(0, tag);
    let crc = zlib_rs::crc32::crc32(crc, data);
    out.extend_from_slice(&crc.to_be_bytes());
}

/// Encodes tightly packed `RGBA8` pixels `(w * h * 4)` to a PNG byte buffer.
pub fn encode_png_rgba(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let expected = (width as usize) * (height as usize) * 4;
    if rgba.len() < expected || width == 0 || height == 0 {
        return Err(format!("invalid RGBA buffer for {width}x{height}: got {} bytes", rgba.len()));
    }
    let row_bytes = (width as usize) * 4;
    let mut raw = Vec::with_capacity((row_bytes + 1) * (height as usize));
    for y in 0..(height as usize) {
        raw.push(0); // Filter: None
        raw.extend_from_slice(&rgba[y * row_bytes..(y + 1) * row_bytes]);
    }
    let mut compressed = vec![0u8; zlib_rs::compress_bound(raw.len())];
    let (idat, rc) = zlib_rs::compress_slice(&mut compressed, &raw, zlib_rs::DeflateConfig::new(4));
    if rc != zlib_rs::ReturnCode::Ok {
        return Err(format!("zlib compress failed: {rc:?}"));
    }

    let mut out = Vec::with_capacity(64 + idat.len());
    out.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8; // bit depth
    ihdr[9] = 6; // RGBA
    ihdr[10] = 0;
    ihdr[11] = 0;
    ihdr[12] = 0;
    push_png_chunk(&mut out, b"IHDR", &ihdr);
    push_png_chunk(&mut out, b"IDAT", idat);
    push_png_chunk(&mut out, b"IEND", &[]);
    Ok(out)
}

pub fn write_png_rgba(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
    let png = encode_png_rgba(width, height, rgba)?;
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    fs::write(path, png).map_err(|e| format!("writing {}: {e}", path.display()))
}

// ---------------------------------------------------------------------------
// D3D12 Hardware / WARP Bit-Exact DDS Decoder (all DXGI formats, BC1..BC7)

const DECODE_CS_HLSL: &str = r#"
Texture2D<float4> SrcTex : register(t0);
RWByteAddressBuffer DstBuf : register(u0);
cbuffer Params : register(b0) {
    uint Width;
    uint Height;
    uint Mode; // 0 = RGBA, 1 = BC5 normal (reconstruct Z), 2 = BC4/R8 grayscale
    uint Pad;
};

[numthreads(8, 8, 1)]
void cs_main(uint3 tid : SV_DispatchThreadID) {
    if (tid.x >= Width || tid.y >= Height) return;
    float4 c = SrcTex.Load(int3(tid.xy, 0));
    if (Mode == 1u) {
        float nx = c.r * 2.0 - 1.0;
        float ny = c.g * 2.0 - 1.0;
        float nz = sqrt(saturate(1.0 - nx * nx - ny * ny));
        c = float4(c.r, c.g, nz * 0.5 + 0.5, 1.0);
    } else if (Mode == 2u) {
        c = float4(c.r, c.r, c.r, 1.0);
    }
    uint r = (uint)round(saturate(c.r) * 255.0);
    uint g = (uint)round(saturate(c.g) * 255.0);
    uint b = (uint)round(saturate(c.b) * 255.0);
    uint a = (uint)round(saturate(c.a) * 255.0);
    uint packed = r | (g << 8) | (b << 16) | (a << 24);
    uint idx = (tid.y * Width + tid.x) * 4u;
    DstBuf.Store(idx, packed);
}
"#;

/// Reusable D3D12 offline compute context for bit-exact BCn/DXGI decoding.
pub struct D3dDecoder {
    device: ID3D12Device,
    queue: ID3D12CommandQueue,
    allocator: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList,
    fence: ID3D12Fence,
    fence_val: u64,
    event: windows::Win32::Foundation::HANDLE,
    root: ID3D12RootSignature,
    pso: ID3D12PipelineState,
    heap: ID3D12DescriptorHeap,
    heap_step: u32,
}

impl Drop for D3dDecoder {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(self.event);
        }
    }
}

fn compile_cs(source: &str) -> Result<Vec<u8>, String> {
    let mut blob: Option<ID3DBlob> = None;
    let mut err: Option<ID3DBlob> = None;
    let hr = unsafe {
        D3DCompile(
            source.as_ptr().cast(),
            source.len(),
            None,
            None,
            None,
            windows::core::s!("cs_main"),
            windows::core::s!("cs_5_1"),
            0,
            0,
            &mut blob,
            Some(&mut err),
        )
    };
    if let Err(e) = hr {
        let msg = err
            .map(|b| unsafe {
                let ptr = b.GetBufferPointer() as *const u8;
                String::from_utf8_lossy(std::slice::from_raw_parts(ptr, b.GetBufferSize())).into_owned()
            })
            .unwrap_or_default();
        return Err(format!("D3DCompile failed: {e} {msg}"));
    }
    let blob = blob.ok_or_else(|| "D3DCompile returned null blob".to_string())?;
    let bytes = unsafe {
        std::slice::from_raw_parts(blob.GetBufferPointer() as *const u8, blob.GetBufferSize()).to_vec()
    };
    Ok(bytes)
}

impl D3dDecoder {
    pub fn new() -> Result<Self, String> {
        let factory: IDXGIFactory4 =
            unsafe { CreateDXGIFactory1() }.map_err(|e| format!("CreateDXGIFactory1: {e}"))?;

        // Try hardware adapter first; fall back to WARP software adapter (works headless).
        let mut device: Option<ID3D12Device> = None;
        if let Ok(warp) = unsafe { factory.EnumWarpAdapter::<windows::Win32::Graphics::Dxgi::IDXGIAdapter>() } {
            let mut dev: Option<ID3D12Device> = None;
            if unsafe { D3D12CreateDevice(&warp, D3D_FEATURE_LEVEL_11_0, &mut dev) }.is_ok() {
                device = dev;
            }
        }
        if device.is_none() {
            let mut dev: Option<ID3D12Device> = None;
            unsafe { D3D12CreateDevice(None, D3D_FEATURE_LEVEL_11_0, &mut dev) }
                .map_err(|e| format!("D3D12CreateDevice: {e}"))?;
            device = dev;
        }
        let device = device.ok_or_else(|| "no D3D12 device available".to_string())?;

        let qdesc = D3D12_COMMAND_QUEUE_DESC {
            Type: D3D12_COMMAND_LIST_TYPE_DIRECT,
            ..Default::default()
        };
        let queue: ID3D12CommandQueue =
            unsafe { device.CreateCommandQueue(&qdesc) }.map_err(|e| format!("CreateCommandQueue: {e}"))?;
        let allocator: ID3D12CommandAllocator = unsafe {
            device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)
        }
        .map_err(|e| format!("CreateCommandAllocator: {e}"))?;
        let list: ID3D12GraphicsCommandList = unsafe {
            device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None)
        }
        .map_err(|e| format!("CreateCommandList: {e}"))?;
        unsafe { list.Close() }.map_err(|e| format!("Close initial list: {e}"))?;

        let fence: ID3D12Fence =
            unsafe { device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.map_err(|e| format!("CreateFence: {e}"))?;
        let event = unsafe { CreateEventW(None, false, false, None) }.map_err(|e| format!("CreateEventW: {e}"))?;

        // Root signature: [0] SRV table t0, [1] UAV root u0, [2] 4x 32-bit constants b0.
        let ranges = [D3D12_DESCRIPTOR_RANGE {
            RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
            NumDescriptors: 1,
            BaseShaderRegister: 0,
            RegisterSpace: 0,
            OffsetInDescriptorsFromTableStart: 0,
        }];
        let params = [
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                        NumDescriptorRanges: 1,
                        pDescriptorRanges: ranges.as_ptr(),
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_UAV,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    Descriptor: D3D12_ROOT_DESCRIPTOR {
                        ShaderRegister: 0,
                        RegisterSpace: 0,
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    Constants: D3D12_ROOT_CONSTANTS {
                        ShaderRegister: 0,
                        RegisterSpace: 0,
                        Num32BitValues: 4,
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
        let mut rs_blob: Option<ID3DBlob> = None;
        let mut rs_err: Option<ID3DBlob> = None;
        unsafe {
            D3D12SerializeRootSignature(&rs_desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut rs_blob, Some(&mut rs_err))
        }
        .map_err(|e| format!("D3D12SerializeRootSignature: {e}"))?;
        let rs_blob = rs_blob.ok_or_else(|| "null root sig blob".to_string())?;
        let root: ID3D12RootSignature = unsafe {
            device.CreateRootSignature(
                0,
                std::slice::from_raw_parts(rs_blob.GetBufferPointer() as *const u8, rs_blob.GetBufferSize()),
            )
        }
        .map_err(|e| format!("CreateRootSignature: {e}"))?;

        let cs = compile_cs(DECODE_CS_HLSL)?;
        let pso_desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::ManuallyDrop::new(Some(root.clone())),
            CS: D3D12_SHADER_BYTECODE {
                pShaderBytecode: cs.as_ptr().cast(),
                BytecodeLength: cs.len(),
            },
            ..Default::default()
        };
        let pso: ID3D12PipelineState =
            unsafe { device.CreateComputePipelineState(&pso_desc) }.map_err(|e| format!("CreateComputePipelineState: {e}"))?;
        let _ = std::mem::ManuallyDrop::into_inner(pso_desc.pRootSignature);

        let heap_desc = D3D12_DESCRIPTOR_HEAP_DESC {
            Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
            NumDescriptors: 2,
            Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
            NodeMask: 0,
        };
        let heap: ID3D12DescriptorHeap =
            unsafe { device.CreateDescriptorHeap(&heap_desc) }.map_err(|e| format!("CreateDescriptorHeap: {e}"))?;
        let heap_step = unsafe { device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) };

        Ok(Self {
            device,
            queue,
            allocator,
            list,
            fence,
            fence_val: 0,
            event,
            root,
            pso,
            heap,
            heap_step,
        })
    }

    fn make_buffer(&self, heap_type: D3D12_HEAP_TYPE, size: u64, flags: D3D12_RESOURCE_FLAGS, state: D3D12_RESOURCE_STATES) -> Result<ID3D12Resource, String> {
        let hp = D3D12_HEAP_PROPERTIES {
            Type: heap_type,
            ..Default::default()
        };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: size.max(4),
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: DXGI_FORMAT_UNKNOWN,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            Flags: flags,
            ..Default::default()
        };
        let mut res: Option<ID3D12Resource> = None;
        unsafe {
            self.device.CreateCommittedResource(&hp, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut res)
        }
        .map_err(|e| format!("CreateCommittedResource(buf): {e}"))?;
        res.ok_or_else(|| "null buffer".to_string())
    }

    /// Decodes mip 0 (slice 0) of `dds` to tightly packed `RGBA8` bytes `(width, height, rgba)`.
    /// Note: sRGB formats are decoded as their UNORM counterparts so PNG output preserves
    /// exact encoded display values without double-gamma shifting.
    pub fn decode_dds_mip0(&mut self, dds: &DdsTexture) -> Result<(u32, u32, Vec<u8>), String> {
        let sub = dds.subresources.first().ok_or_else(|| "DDS has no subresources".to_string())?;
        let info = tex_replace::format_info(dds.dxgi_format)
            .ok_or_else(|| format!("unsupported DXGI format {}", dds.dxgi_format))?;
        let w = sub.width;
        let h = sub.height;

        // Decode sRGB formats as UNORM so the decoded 0..255 bytes match the sRGB PNG directly!
        let srv_dxgi: u32 = match dds.dxgi_format {
            29 => 28, // RGBA8_SRGB -> RGBA8_UNORM
            72 => 71, // BC1_SRGB -> BC1_UNORM
            75 => 74, // BC2_SRGB -> BC2_UNORM
            78 => 77, // BC3_SRGB -> BC3_UNORM
            91 => 87, // BGRA8_SRGB -> BGRA8_UNORM
            99 => 98, // BC7_SRGB -> BC7_UNORM
            other => tex_replace::format_info(other).map_or(other, |i| i.typed_dxgi),
        };
        let mode: u32 = match info.family {
            17 => 1,      // BC5 normal map
            16 | 11 => 2, // BC4 / R8 grayscale
            _ => 0,
        };

        let tex_desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: u64::from(w),
            Height: h,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: DXGI_FORMAT(srv_dxgi as i32),
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
            Flags: D3D12_RESOURCE_FLAG_NONE,
            ..Default::default()
        };
        let mut fp = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
        let (mut rows, mut row_bytes, mut total) = (0u32, 0u64, 0u64);
        unsafe {
            self.device.GetCopyableFootprints(
                &tex_desc,
                0,
                1,
                0,
                Some(&mut fp),
                Some(&mut rows),
                Some(&mut row_bytes),
                Some(&mut total),
            );
        }
        if total == u64::MAX || rows != sub.rows || row_bytes != u64::from(sub.row_bytes) {
            return Err(format!(
                "footprint mismatch for {w}x{h} fmt={srv_dxgi}: d3d=({rows}x{row_bytes}), dds=({}x{})",
                sub.rows, sub.row_bytes
            ));
        }

        let hp_def = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_DEFAULT,
            ..Default::default()
        };
        let mut tex: Option<ID3D12Resource> = None;
        unsafe {
            self.device.CreateCommittedResource(
                &hp_def,
                D3D12_HEAP_FLAG_NONE,
                &tex_desc,
                D3D12_RESOURCE_STATE_COPY_DEST,
                None,
                &mut tex,
            )
        }
        .map_err(|e| format!("CreateCommittedResource(tex {w}x{h} fmt={srv_dxgi}): {e}"))?;
        let tex = tex.ok_or_else(|| "null texture".to_string())?;

        let upload = self.make_buffer(
            D3D12_HEAP_TYPE_UPLOAD,
            total,
            D3D12_RESOURCE_FLAG_NONE,
            D3D12_RESOURCE_STATE_GENERIC_READ,
        )?;
        let mut mapped: *mut std::ffi::c_void = std::ptr::null_mut();
        unsafe { upload.Map(0, None, Some(&mut mapped)) }.map_err(|e| format!("upload.Map: {e}"))?;
        let pitch = fp.Footprint.RowPitch as usize;
        let src = &dds.bytes[sub.offset..sub.offset + sub.size];
        let rb = sub.row_bytes as usize;
        for r in 0..(rows as usize) {
            unsafe {
                std::ptr::copy_nonoverlapping(
                    src.as_ptr().add(r * rb),
                    (mapped as *mut u8).add(fp.Offset as usize + r * pitch),
                    rb,
                );
            }
        }
        unsafe { upload.Unmap(0, None) };

        let out_bytes = u64::from(w) * u64::from(h) * 4;
        let gpu_out = self.make_buffer(
            D3D12_HEAP_TYPE_DEFAULT,
            out_bytes,
            D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        )?;
        let readback = self.make_buffer(
            D3D12_HEAP_TYPE_READBACK,
            out_bytes,
            D3D12_RESOURCE_FLAG_NONE,
            D3D12_RESOURCE_STATE_COPY_DEST,
        )?;

        let srv_desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: DXGI_FORMAT(srv_dxgi as i32),
            ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Texture2D: D3D12_TEX2D_SRV {
                    MostDetailedMip: 0,
                    MipLevels: 1,
                    ..Default::default()
                },
            },
        };
        let cpu0 = unsafe { self.heap.GetCPUDescriptorHandleForHeapStart() };
        let gpu0 = unsafe { self.heap.GetGPUDescriptorHandleForHeapStart() };
        let _ = self.heap_step;
        unsafe {
            self.device.CreateShaderResourceView(&tex, Some(&srv_desc), cpu0);
            self.allocator.Reset().map_err(|e| format!("allocator.Reset: {e}"))?;
            self.list.Reset(&self.allocator, Some(&self.pso)).map_err(|e| format!("list.Reset: {e}"))?;

            let dst_loc = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::ManuallyDrop::new(Some(tex.clone())),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };
            let src_loc = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::ManuallyDrop::new(Some(upload.clone())),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: fp },
            };
            self.list.CopyTextureRegion(&dst_loc, 0, 0, 0, &src_loc, None);
            let _ = std::mem::ManuallyDrop::into_inner(dst_loc.pResource);
            let _ = std::mem::ManuallyDrop::into_inner(src_loc.pResource);

            let b1 = [D3D12_RESOURCE_BARRIER {
                Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
                Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
                Anonymous: D3D12_RESOURCE_BARRIER_0 {
                    Transition: std::mem::ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                        pResource: std::mem::ManuallyDrop::new(Some(tex.clone())),
                        Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                        StateBefore: D3D12_RESOURCE_STATE_COPY_DEST,
                        StateAfter: D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
                    }),
                },
            }];
            self.list.ResourceBarrier(&b1);
            let [b1] = b1;
            let _ = std::mem::ManuallyDrop::into_inner(std::mem::ManuallyDrop::into_inner(b1.Anonymous.Transition).pResource);

            self.list.SetDescriptorHeaps(&[Some(self.heap.clone())]);
            self.list.SetComputeRootSignature(&self.root);
            self.list.SetComputeRootDescriptorTable(0, gpu0);
            self.list.SetComputeRootUnorderedAccessView(1, gpu_out.GetGPUVirtualAddress());
            let consts = [w, h, mode, 0u32];
            self.list.SetComputeRoot32BitConstants(2, 4, consts.as_ptr().cast(), 0);
            self.list.Dispatch(w.div_ceil(8), h.div_ceil(8), 1);

            let b2 = [D3D12_RESOURCE_BARRIER {
                Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
                Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
                Anonymous: D3D12_RESOURCE_BARRIER_0 {
                    Transition: std::mem::ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                        pResource: std::mem::ManuallyDrop::new(Some(gpu_out.clone())),
                        Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                        StateBefore: D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                        StateAfter: D3D12_RESOURCE_STATE_COPY_SOURCE,
                    }),
                },
            }];
            self.list.ResourceBarrier(&b2);
            let [b2] = b2;
            let _ = std::mem::ManuallyDrop::into_inner(std::mem::ManuallyDrop::into_inner(b2.Anonymous.Transition).pResource);

            self.list.CopyResource(&readback, &gpu_out);
            self.list.Close().map_err(|e| format!("list.Close: {e}"))?;

            let cmd_list: ID3D12CommandList = self.list.clone().into();
            self.queue.ExecuteCommandLists(&[Some(cmd_list)]);
            self.fence_val += 1;
            self.queue.Signal(&self.fence, self.fence_val).map_err(|e| format!("Signal: {e}"))?;
            if self.fence.GetCompletedValue() < self.fence_val {
                self.fence
                    .SetEventOnCompletion(self.fence_val, self.event)
                    .map_err(|e| format!("SetEventOnCompletion: {e}"))?;
                WaitForSingleObject(self.event, INFINITE);
            }
        }

        let mut rb_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
        let read_range = D3D12_RANGE {
            Begin: 0,
            End: out_bytes as usize,
        };
        unsafe { readback.Map(0, Some(&read_range), Some(&mut rb_ptr)) }.map_err(|e| format!("readback.Map: {e}"))?;
        let rgba = unsafe { std::slice::from_raw_parts(rb_ptr as *const u8, out_bytes as usize).to_vec() };
        let empty = D3D12_RANGE { Begin: 0, End: 0 };
        unsafe { readback.Unmap(0, Some(&empty)) };
        Ok((w, h, rgba))
    }
}

// ---------------------------------------------------------------------------
// Image Resizing, sRGB-Aware Mipmap Generation & Contact Sheets

#[inline]
fn srgb_to_linear(u: u8) -> f32 {
    let x = f32::from(u) / 255.0;
    if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
}

#[inline]
fn linear_to_srgb(x: f32) -> u8 {
    let x = x.clamp(0.0, 1.0);
    let s = if x <= 0.0031308 { x * 12.92 } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 };
    (s * 255.0 + 0.5).clamp(0.0, 255.0) as u8
}

/// Bilinearly resizes an `RGBA8` image to `(dst_w, dst_h)` (sRGB-aware when `srgb` is true).
pub fn resize_rgba(src_w: u32, src_h: u32, src: &[u8], dst_w: u32, dst_h: u32, srgb: bool) -> Vec<u8> {
    if src_w == dst_w && src_h == dst_h {
        return src[..(src_w as usize * src_h as usize * 4)].to_vec();
    }
    let mut out = vec![0u8; (dst_w as usize) * (dst_h as usize) * 4];
    let sx = src_w as f32 / dst_w as f32;
    let sy = src_h as f32 / dst_h as f32;
    let sample_ch = |x: u32, y: u32, c: usize| -> f32 {
        let v = src[((y as usize) * (src_w as usize) + (x as usize)) * 4 + c];
        if srgb && c < 3 { srgb_to_linear(v) } else { f32::from(v) / 255.0 }
    };
    for dy in 0..dst_h {
        let fy = ((dy as f32 + 0.5) * sy - 0.5).clamp(0.0, (src_h - 1) as f32);
        let y0 = fy.floor() as u32;
        let y1 = (y0 + 1).min(src_h - 1);
        let wy = fy - y0 as f32;
        for dx in 0..dst_w {
            let fx = ((dx as f32 + 0.5) * sx - 0.5).clamp(0.0, (src_w - 1) as f32);
            let x0 = fx.floor() as u32;
            let x1 = (x0 + 1).min(src_w - 1);
            let wx = fx - x0 as f32;
            let dst_idx = ((dy as usize) * (dst_w as usize) + (dx as usize)) * 4;
            for c in 0..4 {
                let top = sample_ch(x0, y0, c) * (1.0 - wx) + sample_ch(x1, y0, c) * wx;
                let bot = sample_ch(x0, y1, c) * (1.0 - wx) + sample_ch(x1, y1, c) * wx;
                let v = top * (1.0 - wy) + bot * wy;
                out[dst_idx + c] = if srgb && c < 3 {
                    linear_to_srgb(v)
                } else {
                    (v * 255.0 + 0.5).clamp(0.0, 255.0) as u8
                };
            }
        }
    }
    out
}

/// Generates a full 2x2 box-filtered mipmap chain (sRGB-aware when `srgb` is true).
pub fn generate_mips(w: u32, h: u32, base: Vec<u8>, srgb: bool, is_normal: bool) -> Vec<(u32, u32, Vec<u8>)> {
    let mut chain = vec![(w, h, base)];
    loop {
        let (pw, ph, ref prev) = *chain.last().expect("non-empty chain");
        if pw == 1 && ph == 1 {
            break;
        }
        let nw = (pw / 2).max(1);
        let nh = (ph / 2).max(1);
        let mut next = vec![0u8; (nw as usize) * (nh as usize) * 4];
        for y in 0..nh {
            let y0 = (y * 2).min(ph - 1);
            let y1 = (y * 2 + 1).min(ph - 1);
            for x in 0..nw {
                let x0 = (x * 2).min(pw - 1);
                let x1 = (x * 2 + 1).min(pw - 1);
                let coords = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)];
                let mut acc = [0.0f32; 4];
                for &(cx, cy) in &coords {
                    let i = ((cy as usize) * (pw as usize) + (cx as usize)) * 4;
                    for c in 0..4 {
                        let v = prev[i + c];
                        acc[c] += if srgb && c < 3 { srgb_to_linear(v) } else { f32::from(v) / 255.0 };
                    }
                }
                for c in &mut acc {
                    *c *= 0.25;
                }
                if is_normal {
                    let nx = acc[0] * 2.0 - 1.0;
                    let ny = acc[1] * 2.0 - 1.0;
                    let nz = (1.0 - nx * nx - ny * ny).max(0.0).sqrt();
                    let len = (nx * nx + ny * ny + nz * nz).sqrt().max(1e-5);
                    acc[0] = (nx / len) * 0.5 + 0.5;
                    acc[1] = (ny / len) * 0.5 + 0.5;
                    acc[2] = (nz / len) * 0.5 + 0.5;
                    acc[3] = 1.0;
                }
                let o = ((y as usize) * (nw as usize) + (x as usize)) * 4;
                for c in 0..4 {
                    next[o + c] = if srgb && c < 3 {
                        linear_to_srgb(acc[c])
                    } else {
                        (acc[c] * 255.0 + 0.5).clamp(0.0, 255.0) as u8
                    };
                }
            }
        }
        chain.push((nw, nh, next));
    }
    chain
}

// ---------------------------------------------------------------------------
// High-Quality BC7 (Mode 6 + Mode 1), BC1, BC3, BC5, RGBA8 Encoder

const W4: [i32; 16] = [0, 4, 9, 13, 17, 21, 26, 30, 34, 38, 43, 47, 51, 55, 60, 64];
const W3: [i32; 8] = [0, 9, 18, 27, 37, 46, 55, 64];

/// Verified first 32 2-subset BC7 partitions (bit `i` = subset of pixel `i`).
const P2_32: [u16; 32] = [
    0xCCCC, 0x8888, 0xEEEE, 0xECC8, 0xC880, 0xFEEC, 0xFEC8, 0xEC80,
    0xC800, 0xFFEC, 0xFE80, 0xE800, 0xFFE8, 0xFF00, 0xFFF0, 0xF000,
    0xF710, 0x008E, 0x7100, 0x08CE, 0x008C, 0x7310, 0x3100, 0x8CCE,
    0x088C, 0x3110, 0x6666, 0x366C, 0x17E8, 0x0FF0, 0x718E, 0x399C,
];

const ANCHOR2_32: [u8; 32] = [
    15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15,
    15,  2,  8,  2,  2,  8,  8, 15,  2,  8,  2,  2,  8,  8,  2,  2,
];

struct BitWriter {
    bits: u128,
    pos: u32,
}

impl BitWriter {
    fn new() -> Self {
        Self { bits: 0, pos: 0 }
    }
    #[inline]
    fn put(&mut self, val: u32, count: u32) {
        let mask = (1u128 << count) - 1;
        self.bits |= (u128::from(val) & mask) << self.pos;
        self.pos += count;
    }
    fn finish(self) -> [u8; 16] {
        debug_assert_eq!(self.pos, 128);
        self.bits.to_le_bytes()
    }
}

#[inline]
fn interp(e0: i32, e1: i32, w: i32) -> i32 {
    ((64 - w) * e0 + w * e1 + 32) >> 6
}

/// Computes initial min/max endpoints projected onto the principal RGB(A) axis of `indices`.
fn pca_endpoints(pixels: &[[u8; 4]; 16], indices: &[usize], use_alpha: bool) -> ([f32; 4], [f32; 4]) {
    let n = indices.len() as f32;
    let mut mean = [0.0f32; 4];
    for &i in indices {
        for c in 0..4 {
            mean[c] += f32::from(pixels[i][c]);
        }
    }
    for c in 0..4 {
        mean[c] /= n;
    }

    // Power iteration for principal axis (4 steps).
    let mut dir = [0.577f32, 0.577, 0.577, if use_alpha { 0.2 } else { 0.0 }];
    let mut cov = [[0.0f32; 4]; 4];
    let dims = if use_alpha { 4 } else { 3 };
    for &i in indices {
        let d = [
            f32::from(pixels[i][0]) - mean[0],
            f32::from(pixels[i][1]) - mean[1],
            f32::from(pixels[i][2]) - mean[2],
            if use_alpha { f32::from(pixels[i][3]) - mean[3] } else { 0.0 },
        ];
        for r in 0..dims {
            for c in 0..dims {
                cov[r][c] += d[r] * d[c];
            }
        }
    }
    for _ in 0..4 {
        let mut next = [0.0f32; 4];
        for r in 0..dims {
            for c in 0..dims {
                next[r] += cov[r][c] * dir[c];
            }
        }
        let len = (next[0] * next[0] + next[1] * next[1] + next[2] * next[2] + next[3] * next[3]).sqrt();
        if len > 1e-6 {
            for c in 0..dims {
                dir[c] = next[c] / len;
            }
        } else {
            break;
        }
    }

    let mut min_t = f32::INFINITY;
    let mut max_t = f32::NEG_INFINITY;
    let mut min_px = mean;
    let mut max_px = mean;
    for &i in indices {
        let p = [
            f32::from(pixels[i][0]),
            f32::from(pixels[i][1]),
            f32::from(pixels[i][2]),
            f32::from(pixels[i][3]),
        ];
        let t = (p[0] - mean[0]) * dir[0]
            + (p[1] - mean[1]) * dir[1]
            + (p[2] - mean[2]) * dir[2]
            + if use_alpha { (p[3] - mean[3]) * dir[3] } else { 0.0 };
        if t < min_t {
            min_t = t;
            min_px = p;
        }
        if t > max_t {
            max_t = t;
            max_px = p;
        }
    }
    (min_px, max_px)
}

/// Refines continuous endpoints via least-squares given pixel weights `ws` in `[0, 64]`.
fn refine_least_squares(pixels: &[[u8; 4]; 16], indices: &[usize], idxs: &[usize], weights: &[i32]) -> Option<([f32; 4], [f32; 4])> {
    let mut a00 = 0.0f32;
    let mut a01 = 0.0f32;
    let mut a11 = 0.0f32;
    let mut b0 = [0.0f32; 4];
    let mut b1 = [0.0f32; 4];
    for (&pix_i, &idx) in indices.iter().zip(idxs.iter()) {
        let w = weights[idx] as f32 / 64.0;
        let iw = 1.0 - w;
        a00 += iw * iw;
        a01 += iw * w;
        a11 += w * w;
        for c in 0..4 {
            let v = f32::from(pixels[pix_i][c]);
            b0[c] += iw * v;
            b1[c] += w * v;
        }
    }
    let det = a00 * a11 - a01 * a01;
    if det.abs() < 1e-4 {
        return None;
    }
    let inv = 1.0 / det;
    let mut e0 = [0.0f32; 4];
    let mut e1 = [0.0f32; 4];
    for c in 0..4 {
        e0[c] = ((a11 * b0[c] - a01 * b1[c]) * inv).clamp(0.0, 255.0);
        e1[c] = ((-a01 * b0[c] + a00 * b1[c]) * inv).clamp(0.0, 255.0);
    }
    Some((e0, e1))
}

/// Encodes one 4x4 RGBA block in BC7 Mode 6 (1 subset, 7-bit RGBA + individual P-bit = 8-bit endpoints, 4-bit indices).
fn encode_bc7_mode6(pixels: &[[u8; 4]; 16]) -> ([u8; 16], u64) {
    const ALL: [usize; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];
    let has_alpha = pixels.iter().any(|p| p[3] != 255);
    let (mut f0, mut f1) = pca_endpoints(pixels, &ALL, has_alpha);

    let mut idxs = [0usize; 16];
    for _iter in 0..3 {
        let e0 = [f0[0].round() as i32, f0[1].round() as i32, f0[2].round() as i32, f0[3].round() as i32];
        let e1 = [f1[0].round() as i32, f1[1].round() as i32, f1[2].round() as i32, f1[3].round() as i32];
        for i in 0..16 {
            let mut best_k = 0usize;
            let mut best_d = i32::MAX;
            for (k, &w) in W4.iter().enumerate() {
                let dr = interp(e0[0], e1[0], w) - i32::from(pixels[i][0]);
                let dg = interp(e0[1], e1[1], w) - i32::from(pixels[i][1]);
                let db = interp(e0[2], e1[2], w) - i32::from(pixels[i][2]);
                let da = if has_alpha { interp(e0[3], e1[3], w) - i32::from(pixels[i][3]) } else { 0 };
                let d = dr * dr + dg * dg + db * db + da * da;
                if d < best_d {
                    best_d = d;
                    best_k = k;
                }
            }
            idxs[i] = best_k;
        }
        if let Some((n0, n1)) = refine_least_squares(pixels, &ALL, &idxs, &W4) {
            f0 = n0;
            f1 = n1;
        } else {
            break;
        }
    }

    // Try all 4 combinations of (p0, p1) in {0,1}x{0,1}.
    let mut best_err = u64::MAX;
    let mut best_e0 = [0u8; 4];
    let mut best_e1 = [0u8; 4];
    let mut best_p = (0u8, 0u8);
    let mut best_idxs = [0u8; 16];

    for p0 in 0..=1u8 {
        for p1 in 0..=1u8 {
            let mut q0 = [0u8; 4];
            let mut q1 = [0u8; 4];
            for c in 0..4 {
                q0[c] = (((f0[c] - f32::from(p0)) * 0.5).round().clamp(0.0, 127.0)) as u8;
                q1[c] = (((f1[c] - f32::from(p1)) * 0.5).round().clamp(0.0, 127.0)) as u8;
            }
            if !has_alpha {
                q0[3] = 127;
                q1[3] = 127;
            }
            let r0 = [
                i32::from((q0[0] << 1) | p0),
                i32::from((q0[1] << 1) | p0),
                i32::from((q0[2] << 1) | p0),
                i32::from((q0[3] << 1) | p0),
            ];
            let r1 = [
                i32::from((q1[0] << 1) | p1),
                i32::from((q1[1] << 1) | p1),
                i32::from((q1[2] << 1) | p1),
                i32::from((q1[3] << 1) | p1),
            ];
            let mut err = 0u64;
            let mut cur_idxs = [0u8; 16];
            for i in 0..16 {
                let mut bk = 0u8;
                let mut bd = i32::MAX;
                for (k, &w) in W4.iter().enumerate() {
                    let dr = interp(r0[0], r1[0], w) - i32::from(pixels[i][0]);
                    let dg = interp(r0[1], r1[1], w) - i32::from(pixels[i][1]);
                    let db = interp(r0[2], r1[2], w) - i32::from(pixels[i][2]);
                    let da = interp(r0[3], r1[3], w) - i32::from(pixels[i][3]);
                    let d = dr * dr + dg * dg + db * db + da * da;
                    if d < bd {
                        bd = d;
                        bk = k as u8;
                    }
                }
                cur_idxs[i] = bk;
                err += bd as u64;
            }
            if err < best_err {
                best_err = err;
                best_e0 = q0;
                best_e1 = q1;
                best_p = (p0, p1);
                best_idxs = cur_idxs;
            }
        }
    }

    // Anchor pixel 0 must have MSB = 0 (index < 8); flip endpoints & indices if needed.
    if best_idxs[0] >= 8 {
        std::mem::swap(&mut best_e0, &mut best_e1);
        best_p = (best_p.1, best_p.0);
        for idx in &mut best_idxs {
            *idx = 15 - *idx;
        }
    }

    // Mode 6 bit layout (128 bits):
    // 7 bits mode (0b1000000), R0(7), R1(7), G0(7), G1(7), B0(7), B1(7), A0(7), A1(7),
    // P0(1), P1(1), index[0](3), index[1..16](4 each) = 7 + 56 + 2 + 3 + 60 = 128 bits.
    let mut bw = BitWriter::new();
    bw.put(1 << 6, 7);
    for c in 0..4 {
        bw.put(u32::from(best_e0[c]), 7);
        bw.put(u32::from(best_e1[c]), 7);
    }
    bw.put(u32::from(best_p.0), 1);
    bw.put(u32::from(best_p.1), 1);
    bw.put(u32::from(best_idxs[0]), 3);
    for &idx in &best_idxs[1..] {
        bw.put(u32::from(idx), 4);
    }
    (bw.finish(), best_err)
}

/// Encodes one opaque 4x4 block in BC7 Mode 1 (2 subsets from verified P2_32, 6-bit RGB + shared P-bit, 3-bit indices).
fn encode_bc7_mode1(pixels: &[[u8; 4]; 16]) -> ([u8; 16], u64) {
    // Rank the 32 partitions by sum of squared distances to subset means (fast filter).
    let mut ranked: [(f32, usize); 32] = [(0.0, 0); 32];
    for (p, &mask) in P2_32.iter().enumerate() {
        let mut s = [[0.0f32; 3]; 2];
        let mut cnt = [0.0f32; 2];
        for i in 0..16 {
            let sub = ((mask >> i) & 1) as usize;
            cnt[sub] += 1.0;
            for c in 0..3 {
                s[sub][c] += f32::from(pixels[i][c]);
            }
        }
        for sub in 0..2 {
            if cnt[sub] > 0.0 {
                for c in 0..3 {
                    s[sub][c] /= cnt[sub];
                }
            }
        }
        let mut var = 0.0f32;
        for i in 0..16 {
            let sub = ((mask >> i) & 1) as usize;
            for c in 0..3 {
                let d = f32::from(pixels[i][c]) - s[sub][c];
                var += d * d;
            }
        }
        ranked[p] = (var, p);
    }
    ranked.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut best_block = [0u8; 16];
    let mut best_err = u64::MAX;

    // Evaluate top-4 candidate partitions accurately.
    for &(_, part) in &ranked[..4] {
        let mask = P2_32[part];
        let anchor1 = usize::from(ANCHOR2_32[part]);
        let mut ep0 = [[0u8; 3]; 2];
        let mut ep1 = [[0u8; 3]; 2];
        let mut sp = [0u8; 2];
        let mut idxs = [0u8; 16];
        let mut total_err = 0u64;

        for sub in 0..2 {
            let members: Vec<usize> = (0..16).filter(|&i| (((mask >> i) & 1) as usize) == sub).collect();
            let (mut f0, mut f1) = pca_endpoints(pixels, &members, false);
            let mut m_idxs = vec![0usize; members.len()];
            for _ in 0..2 {
                let e0 = [f0[0].round() as i32, f0[1].round() as i32, f0[2].round() as i32];
                let e1 = [f1[0].round() as i32, f1[1].round() as i32, f1[2].round() as i32];
                for (mi, &pi) in members.iter().enumerate() {
                    let mut bk = 0usize;
                    let mut bd = i32::MAX;
                    for (k, &w) in W3.iter().enumerate() {
                        let dr = interp(e0[0], e1[0], w) - i32::from(pixels[pi][0]);
                        let dg = interp(e0[1], e1[1], w) - i32::from(pixels[pi][1]);
                        let db = interp(e0[2], e1[2], w) - i32::from(pixels[pi][2]);
                        let d = dr * dr + dg * dg + db * db;
                        if d < bd {
                            bd = d;
                            bk = k;
                        }
                    }
                    m_idxs[mi] = bk;
                }
                if let Some((n0, n1)) = refine_least_squares(pixels, &members, &m_idxs, &W3) {
                    f0 = n0;
                    f1 = n1;
                } else {
                    break;
                }
            }

            let mut sub_err = u64::MAX;
            let mut sub_q0 = [0u8; 3];
            let mut sub_q1 = [0u8; 3];
            let mut sub_p = 0u8;
            let mut sub_idxs = vec![0u8; members.len()];

            for pbit in 0..=1u8 {
                let mut q0 = [0u8; 3];
                let mut q1 = [0u8; 3];
                let mut r0 = [0i32; 3];
                let mut r1 = [0i32; 3];
                for c in 0..3 {
                    // 7-bit unquantized: (q << 1) | pbit, expanded to 8-bit: (v << 1) | (v >> 6).
                    let t0 = ((f0[c] * 127.0 / 255.0 - f32::from(pbit)) * 0.5).round().clamp(0.0, 63.0) as u8;
                    let t1 = ((f1[c] * 127.0 / 255.0 - f32::from(pbit)) * 0.5).round().clamp(0.0, 63.0) as u8;
                    q0[c] = t0;
                    q1[c] = t1;
                    let v0 = (t0 << 1) | pbit;
                    let v1 = (t1 << 1) | pbit;
                    r0[c] = i32::from((v0 << 1) | (v0 >> 6));
                    r1[c] = i32::from((v1 << 1) | (v1 >> 6));
                }
                let mut err = 0u64;
                let mut cur = vec![0u8; members.len()];
                for (mi, &pi) in members.iter().enumerate() {
                    let mut bk = 0u8;
                    let mut bd = i32::MAX;
                    for (k, &w) in W3.iter().enumerate() {
                        let dr = interp(r0[0], r1[0], w) - i32::from(pixels[pi][0]);
                        let dg = interp(r0[1], r1[1], w) - i32::from(pixels[pi][1]);
                        let db = interp(r0[2], r1[2], w) - i32::from(pixels[pi][2]);
                        let d = dr * dr + dg * dg + db * db;
                        if d < bd {
                            bd = d;
                            bk = k as u8;
                        }
                    }
                    cur[mi] = bk;
                    err += bd as u64;
                }
                if err < sub_err {
                    sub_err = err;
                    sub_q0 = q0;
                    sub_q1 = q1;
                    sub_p = pbit;
                    sub_idxs = cur;
                }
            }
            let anchor = if sub == 0 { 0 } else { anchor1 };
            let anchor_pos = members.iter().position(|&m| m == anchor).unwrap_or(0);
            if sub_idxs[anchor_pos] >= 4 {
                std::mem::swap(&mut sub_q0, &mut sub_q1);
                for x in &mut sub_idxs {
                    *x = 7 - *x;
                }
            }
            ep0[sub] = sub_q0;
            ep1[sub] = sub_q1;
            sp[sub] = sub_p;
            for (&pi, &ix) in members.iter().zip(sub_idxs.iter()) {
                idxs[pi] = ix;
            }
            total_err += sub_err;
        }

        if total_err < best_err {
            best_err = total_err;
            // Mode 1 bit layout (128 bits):
            // mode(2 = 0b10), part(6), R0,R1,R2,R3(6 each), G0..3(6 each), B0..3(6 each),
            // P0(1), P1(1), 16 indices (2 bits for anchors 0 and anchor1, 3 bits for rest)
            // = 2 + 6 + 72 + 2 + 46 = 128 bits.
            let mut bw = BitWriter::new();
            bw.put(1 << 1, 2);
            bw.put(part as u32, 6);
            for c in 0..3 {
                bw.put(u32::from(ep0[0][c]), 6);
                bw.put(u32::from(ep1[0][c]), 6);
                bw.put(u32::from(ep0[1][c]), 6);
                bw.put(u32::from(ep1[1][c]), 6);
            }
            bw.put(u32::from(sp[0]), 1);
            bw.put(u32::from(sp[1]), 1);
            for i in 0..16 {
                let bits = if i == 0 || i == anchor1 { 2 } else { 3 };
                bw.put(u32::from(idxs[i]), bits);
            }
            best_block = bw.finish();
        }
    }
    (best_block, best_err)
}

fn encode_bc7_block(pixels: &[[u8; 4]; 16]) -> [u8; 16] {
    let (b6, e6) = encode_bc7_mode6(pixels);
    if e6 <= 32 || pixels.iter().any(|p| p[3] != 255) {
        return b6;
    }
    let (b1, e1) = encode_bc7_mode1(pixels);
    if e1 < e6 { b1 } else { b6 }
}

fn rgb888_to_565(r: u8, g: u8, b: u8) -> u16 {
    let r5 = (u16::from(r) * 31 + 127) / 255;
    let g6 = (u16::from(g) * 63 + 127) / 255;
    let b5 = (u16::from(b) * 31 + 127) / 255;
    (r5 << 11) | (g6 << 5) | b5
}

fn rgb565_to_888(c: u16) -> [i32; 3] {
    let r5 = ((c >> 11) & 31) as i32;
    let g6 = ((c >> 5) & 63) as i32;
    let b5 = (c & 31) as i32;
    [(r5 << 3) | (r5 >> 2), (g6 << 2) | (g6 >> 4), (b5 << 3) | (b5 >> 2)]
}

fn encode_bc1_block(pixels: &[[u8; 4]; 16]) -> [u8; 8] {
    const ALL: [usize; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];
    let (f0, f1) = pca_endpoints(pixels, &ALL, false);
    let mut c0 = rgb888_to_565(f0[0].round() as u8, f0[1].round() as u8, f0[2].round() as u8);
    let mut c1 = rgb888_to_565(f1[0].round() as u8, f1[1].round() as u8, f1[2].round() as u8);
    if c0 < c1 {
        std::mem::swap(&mut c0, &mut c1);
    }
    if c0 == c1 {
        let mut out = [0u8; 8];
        out[0..2].copy_from_slice(&c0.to_le_bytes());
        out[2..4].copy_from_slice(&c1.to_le_bytes());
        return out;
    }
    let e0 = rgb565_to_888(c0);
    let e1 = rgb565_to_888(c1);
    let pal = [
        e0,
        e1,
        [(2 * e0[0] + e1[0] + 1) / 3, (2 * e0[1] + e1[1] + 1) / 3, (2 * e0[2] + e1[2] + 1) / 3],
        [(e0[0] + 2 * e1[0] + 1) / 3, (e0[1] + 2 * e1[1] + 1) / 3, (e0[2] + 2 * e1[2] + 1) / 3],
    ];
    let mut mask = 0u32;
    for i in 0..16 {
        let mut bk = 0u32;
        let mut bd = i32::MAX;
        for (k, p) in pal.iter().enumerate() {
            let dr = p[0] - i32::from(pixels[i][0]);
            let dg = p[1] - i32::from(pixels[i][1]);
            let db = p[2] - i32::from(pixels[i][2]);
            let d = dr * dr + dg * dg + db * db;
            if d < bd {
                bd = d;
                bk = k as u32;
            }
        }
        mask |= bk << (2 * i);
    }
    let mut out = [0u8; 8];
    out[0..2].copy_from_slice(&c0.to_le_bytes());
    out[2..4].copy_from_slice(&c1.to_le_bytes());
    out[4..8].copy_from_slice(&mask.to_le_bytes());
    out
}

fn encode_bc4_channel(vals: &[u8; 16]) -> [u8; 8] {
    let min_v = *vals.iter().min().unwrap_or(&0);
    let max_v = *vals.iter().max().unwrap_or(&0);
    if min_v == max_v {
        return [max_v, min_v, 0, 0, 0, 0, 0, 0];
    }
    let a0 = max_v;
    let a1 = min_v;
    let mut pal = [0i32; 8];
    pal[0] = i32::from(a0);
    pal[1] = i32::from(a1);
    for k in 1..7 {
        pal[k + 1] = ((7 - k as i32) * i32::from(a0) + (k as i32) * i32::from(a1) + 3) / 7;
    }
    let mut bits = 0u64;
    for (i, &v) in vals.iter().enumerate() {
        let mut bk = 0u64;
        let mut bd = i32::MAX;
        for (k, &p) in pal.iter().enumerate() {
            let d = (p - i32::from(v)).abs();
            if d < bd {
                bd = d;
                bk = k as u64;
            }
        }
        bits |= bk << (3 * i);
    }
    let mut out = [0u8; 8];
    out[0] = a0;
    out[1] = a1;
    out[2..8].copy_from_slice(&bits.to_le_bytes()[..6]);
    out
}

fn encode_mip_bytes(w: u32, h: u32, rgba: &[u8], dxgi: u32, info: FormatInfo) -> Result<Vec<u8>, String> {
    if info.block_dim == 1 {
        return match info.family {
            6 => Ok(rgba[..(w as usize * h as usize * 4)].to_vec()),
            12 => {
                let mut bgra = rgba[..(w as usize * h as usize * 4)].to_vec();
                for px in bgra.chunks_exact_mut(4) {
                    px.swap(0, 2);
                }
                Ok(bgra)
            }
            _ => Err(format!("uncompressed encoding for DXGI format {dxgi} is not implemented")),
        };
    }

    let bw = w.div_ceil(4) as usize;
    let bh = h.div_ceil(4) as usize;
    let bpe = info.bytes_per_element as usize;
    let mut out = vec![0u8; bw * bh * bpe];

    let encode_row = |by: usize, dst_row: &mut [u8]| {
        for bx in 0..bw {
            let mut block = [[0u8; 4]; 16];
            for py in 0..4 {
                let y = (by * 4 + py).min(h as usize - 1);
                for px in 0..4 {
                    let x = (bx * 4 + px).min(w as usize - 1);
                    let src_i = (y * (w as usize) + x) * 4;
                    block[py * 4 + px].copy_from_slice(&rgba[src_i..src_i + 4]);
                }
            }
            let dst = &mut dst_row[bx * bpe..(bx + 1) * bpe];
            match info.family {
                19 => dst.copy_from_slice(&encode_bc7_block(&block)),
                13 => dst.copy_from_slice(&encode_bc1_block(&block)),
                15 => {
                    let alphas: [u8; 16] = std::array::from_fn(|i| block[i][3]);
                    dst[0..8].copy_from_slice(&encode_bc4_channel(&alphas));
                    dst[8..16].copy_from_slice(&encode_bc1_block(&block));
                }
                16 => {
                    let rs: [u8; 16] = std::array::from_fn(|i| block[i][0]);
                    dst.copy_from_slice(&encode_bc4_channel(&rs));
                }
                17 => {
                    let xs: [u8; 16] = std::array::from_fn(|i| block[i][0]);
                    let ys: [u8; 16] = std::array::from_fn(|i| block[i][1]);
                    dst[0..8].copy_from_slice(&encode_bc4_channel(&xs));
                    dst[8..16].copy_from_slice(&encode_bc4_channel(&ys));
                }
                _ => {}
            }
        }
    };

    if !matches!(info.family, 13 | 15 | 16 | 17 | 19) {
        return Err(format!("block encoding for DXGI format {dxgi} ({}) is not implemented", info.name));
    }

    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(bh.max(1));
    if threads <= 1 || bh < 8 {
        for (by, dst_row) in out.chunks_exact_mut(bw * bpe).enumerate() {
            encode_row(by, dst_row);
        }
    } else {
        let rows_per = bh.div_ceil(threads);
        std::thread::scope(|s| {
            for (t_idx, chunk) in out.chunks_mut(rows_per * bw * bpe).enumerate() {
                let start_by = t_idx * rows_per;
                s.spawn(move || {
                    for (local_y, dst_row) in chunk.chunks_exact_mut(bw * bpe).enumerate() {
                        encode_row(start_by + local_y, dst_row);
                    }
                });
            }
        });
    }
    Ok(out)
}

/// Encodes an `RGBA8` image into a full DX10 `.dds` byte buffer in `dxgi_format`.
pub fn encode_rgba_to_dds(
    width: u32,
    height: u32,
    rgba: Vec<u8>,
    dxgi_format: u32,
    with_mips: bool,
) -> Result<Vec<u8>, String> {
    let info = tex_replace::format_info(dxgi_format)
        .ok_or_else(|| format!("unsupported DXGI format {dxgi_format}"))?;
    let srgb = matches!(dxgi_format, 29 | 72 | 75 | 78 | 91 | 99);
    let is_normal = info.family == 17;
    let mips = if with_mips {
        generate_mips(width, height, rgba, srgb, is_normal)
    } else {
        vec![(width, height, rgba)]
    };
    let hdr = tex_replace::build_dds_dx10_header(width, height, mips.len() as u32, 1, dxgi_format);
    let mut out = Vec::new();
    out.extend_from_slice(&hdr);
    for (mw, mh, data) in &mips {
        let encoded = encode_mip_bytes(*mw, *mh, data, dxgi_format, info)?;
        out.extend_from_slice(&encoded);
    }
    Ok(out)
}

/// Parses a human-friendly format name (`bc7_srgb`, `bc7`, `bc1_srgb`, `bc1`,
/// `bc3_srgb`, `bc3`, `bc4`, `bc5`, `rgba8`, `rgba8_srgb`, `bgra8`) or numeric DXGI ID.
pub fn parse_format_name(s: &str) -> Result<u32, String> {
    if let Ok(n) = s.trim().parse::<u32>()
        && tex_replace::format_info(n).is_some()
    {
        return Ok(n);
    }
    match s.trim().to_ascii_lowercase().as_str() {
        "bc7_srgb" | "bc7_unorm_srgb" => Ok(99),
        "bc7" | "bc7_unorm" => Ok(98),
        "bc1_srgb" | "bc1_unorm_srgb" | "dxt1_srgb" => Ok(72),
        "bc1" | "bc1_unorm" | "dxt1" => Ok(71),
        "bc3_srgb" | "bc3_unorm_srgb" | "dxt5_srgb" => Ok(78),
        "bc3" | "bc3_unorm" | "dxt5" => Ok(77),
        "bc4" | "bc4_unorm" => Ok(80),
        "bc5" | "bc5_unorm" => Ok(83),
        "rgba8" | "rgba8_unorm" => Ok(28),
        "rgba8_srgb" | "rgba8_unorm_srgb" => Ok(29),
        "bgra8" | "bgra8_unorm" => Ok(87),
        "bgra8_srgb" | "bgra8_unorm_srgb" => Ok(91),
        other => Err(format!("unknown format '{other}' (try bc7_srgb, bc7, bc1_srgb, bc3_srgb, bc5, rgba8)")),
    }
}

// ---------------------------------------------------------------------------
// Contact Sheet & Alignment Overlay Generators

/// Minimal 5x7 pixel font for digits 0-9 and `#` (burned into contact sheet tiles).
fn digit_glyph(ch: char) -> [u8; 7] {
    match ch {
        '0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        '2' => [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111],
        '3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        '6' => [0b01110, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110],
        '#' => [0b01010, 0b01010, 0b11111, 0b01010, 0b11111, 0b01010, 0b01010],
        _ => [0; 7],
    }
}

fn draw_badge(canvas: &mut [u8], cw: usize, ch: usize, ox: usize, oy: usize, label: &str) {
    let scale = 2usize;
    let bw = (label.len() * 6 + 4) * scale;
    let bh = (7 + 4) * scale;
    for y in oy..(oy + bh).min(ch) {
        for x in ox..(ox + bw).min(cw) {
            let i = (y * cw + x) * 4;
            canvas[i] = 15;
            canvas[i + 1] = 15;
            canvas[i + 2] = 20;
            canvas[i + 3] = 255;
        }
    }
    for (ci, c) in label.chars().enumerate() {
        let g = digit_glyph(c);
        for (gy, &row) in g.iter().enumerate() {
            for gx in 0..5 {
                if (row >> (4 - gx)) & 1 != 0 {
                    for sy in 0..scale {
                        for sx in 0..scale {
                            let x = ox + (2 + ci * 6 + gx) * scale + sx;
                            let y = oy + (2 + gy) * scale + sy;
                            if x < cw && y < ch {
                                let i = (y * cw + x) * 4;
                                canvas[i] = 255;
                                canvas[i + 1] = 240;
                                canvas[i + 2] = 80;
                                canvas[i + 3] = 255;
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Decodes one `.dds` file or all `.dds` files in a directory into PNGs, and
/// optionally builds numbered 5x5 contact sheets (`sheet_001.png`, ... + `sheets_index.txt`).
pub fn decode_dds_path(input: &Path, out_dir: &Path, make_sheets: bool) -> Result<usize, String> {
    fs::create_dir_all(out_dir).map_err(|e| format!("mkdir {}: {e}", out_dir.display()))?;
    let mut files: Vec<PathBuf> = if input.is_file() {
        vec![input.to_path_buf()]
    } else {
        let mut list: Vec<PathBuf> = fs::read_dir(input)
            .map_err(|e| format!("read_dir {}: {e}", input.display()))?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("dds")))
            .collect();
        list.sort();
        list
    };

    // Sort larger textures first so high-res face textures appear right on sheet_001!
    files.sort_by(|a, b| {
        let sa = fs::metadata(a).map_or(0, |m| m.len());
        let sb = fs::metadata(b).map_or(0, |m| m.len());
        sb.cmp(&sa).then_with(|| a.cmp(b))
    });

    let mut dec = D3dDecoder::new()?;
    let mut thumbs: Vec<(usize, String, Vec<u8>)> = Vec::new();
    let mut decoded = 0usize;

    for path in &files {
        let raw = match fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("skip {}: {e}", path.display());
                continue;
            }
        };
        let dds = match tex_replace::parse_dds("decode".into(), path.clone(), raw) {
            Ok(d) => d,
            Err(why) => {
                eprintln!("skip {}: {why}", path.display());
                continue;
            }
        };
        let (w, h, rgba) = match dec.decode_dds_mip0(&dds) {
            Ok(v) => v,
            Err(why) => {
                eprintln!("decode failed {}: {why}", path.display());
                continue;
            }
        };
        let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "tex".into());
        let png_path = out_dir.join(format!("{stem}.png"));
        write_png_rgba(&png_path, w, h, &rgba)?;
        decoded += 1;
        if make_sheets {
            let thumb = resize_rgba(w, h, &rgba, 256, 256, false);
            thumbs.push((decoded, path.file_name().unwrap_or_default().to_string_lossy().into_owned(), thumb));
        }
    }

    if make_sheets && !thumbs.is_empty() {
        let cols = 5usize;
        let rows = 5usize;
        let tile = 256usize;
        let per_sheet = cols * rows;
        let mut idx_file = File::create(out_dir.join("sheets_index.txt"))
            .map_err(|e| format!("create sheets_index.txt: {e}"))?;

        for (s_idx, chunk) in thumbs.chunks(per_sheet).enumerate() {
            let cw = cols * tile;
            let ch = rows * tile;
            let mut canvas = vec![24u8; cw * ch * 4];
            for p in canvas.chunks_exact_mut(4) {
                p[3] = 255;
            }
            for (slot, (num, fname, thumb)) in chunk.iter().enumerate() {
                let gx = (slot % cols) * tile;
                let gy = (slot / cols) * tile;
                for y in 0..tile {
                    let src_off = y * tile * 4;
                    let dst_off = ((gy + y) * cw + gx) * 4;
                    canvas[dst_off..dst_off + tile * 4].copy_from_slice(&thumb[src_off..src_off + tile * 4]);
                }
                let badge = format!("#{num:03}");
                draw_badge(&mut canvas, cw, ch, gx + 4, gy + 4, &badge);
                let _ = writeln!(idx_file, "sheet_{:03}.png  #{:03}  {}", s_idx + 1, num, fname);
            }
            let sheet_path = out_dir.join(format!("sheet_{:03}.png", s_idx + 1));
            write_png_rgba(&sheet_path, cw as u32, ch as u32, &canvas)?;
        }
    }

    Ok(decoded)
}

/// Creates a 3-panel UV alignment comparison PNG: `[Original | 50/50 Overlay | Replacement]`.
pub fn blend_compare_png(path_a: &Path, path_b: &Path, out_path: &Path) -> Result<(), String> {
    let (wa, ha, rgba_a) = crate::loading_screens::decode_image_rgba(path_a, 16384)
        .ok_or_else(|| format!("cannot decode {}", path_a.display()))?;
    let (wb, hb, rgba_b) = crate::loading_screens::decode_image_rgba(path_b, 16384)
        .ok_or_else(|| format!("cannot decode {}", path_b.display()))?;
    let b_matched = if (wb, hb) == (wa, ha) {
        rgba_b
    } else {
        resize_rgba(wb, hb, &rgba_b, wa, ha, true)
    };

    // Build a 1536x512 3-panel comparison so it's fast to inspect clearly.
    let pw = wa.min(512);
    let ph = ha.min(512);
    let pa = resize_rgba(wa, ha, &rgba_a, pw, ph, true);
    let pb = resize_rgba(wa, ha, &b_matched, pw, ph, true);
    let total_w = pw * 3;
    let mut out = vec![0u8; (total_w as usize) * (ph as usize) * 4];
    for y in 0..(ph as usize) {
        for x in 0..(pw as usize) {
            let si = (y * (pw as usize) + x) * 4;
            let o0 = (y * (total_w as usize) + x) * 4;
            let o1 = (y * (total_w as usize) + (pw as usize) + x) * 4;
            let o2 = (y * (total_w as usize) + (pw as usize) * 2 + x) * 4;
            out[o0..o0 + 4].copy_from_slice(&pa[si..si + 4]);
            for c in 0..3 {
                out[o1 + c] = ((u16::from(pa[si + c]) + u16::from(pb[si + c])) / 2) as u8;
            }
            out[o1 + 3] = 255;
            out[o2..o2 + 4].copy_from_slice(&pb[si..si + 4]);
        }
    }
    write_png_rgba(out_path, total_w, ph, &out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p2_32_partitions_match_spec_anchors() {
        for p in 0..32 {
            assert_eq!(P2_32[p] & 1, 0, "partition {p} pixel 0 must be subset 0");
            let a = ANCHOR2_32[p];
            assert_eq!((P2_32[p] >> a) & 1, 1, "partition {p} anchor {a} must be subset 1");
        }
    }

    #[test]
    fn bc7_encode_and_d3d12_decode_roundtrip_high_psnr() {
        // 64x64 synthetic image combining smooth skin-like gradients AND sharp high-contrast edges.
        let (w, h) = (64u32, 64u32);
        let mut src = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                let sharp = x >= 32 && ((x + y) % 8 < 4);
                if sharp {
                    src[i] = 230;
                    src[i + 1] = 190;
                    src[i + 2] = 165;
                } else {
                    src[i] = (140 + x * 2).min(255) as u8;
                    src[i + 1] = (100 + y * 2).min(255) as u8;
                    src[i + 2] = (80 + ((x + y) % 64) * 2).min(255) as u8;
                }
                src[i + 3] = 255;
            }
        }

        let dds_bytes = encode_rgba_to_dds(w, h, src.clone(), 99, true).expect("BC7_SRGB encode");
        let parsed = tex_replace::parse_dds("test".into(), PathBuf::from("test.dds"), dds_bytes).expect("parse encoded dds");
        assert_eq!(parsed.mip_count, 7); // 64 -> 32 -> 16 -> 8 -> 4 -> 2 -> 1

        let mut dec = D3dDecoder::new().expect("D3D12 WARP/HW decoder");
        let (dw, dh, decoded) = dec.decode_dds_mip0(&parsed).expect("D3D12 decode mip0");
        assert_eq!((dw, dh), (w, h));

        let mut mse = 0.0f64;
        for px in 0..((w * h) as usize) {
            for c in 0..3 {
                let d = f64::from(src[px * 4 + c]) - f64::from(decoded[px * 4 + c]);
                mse += d * d;
            }
        }
        mse /= f64::from(w * h * 3);
        let psnr = if mse < 1e-9 { 99.0 } else { 10.0 * (255.0f64 * 255.0 / mse).log10() };
        assert!(psnr > 38.0, "BC7 round-trip PSNR too low: {psnr:.2} dB (mse={mse:.2})");
    }

    #[test]
    fn png_encoder_writes_valid_signature_and_chunks() {
        let rgba = vec![200u8, 120, 90, 255, 50, 80, 140, 255, 10, 20, 30, 255, 255, 255, 255, 255];
        let png = encode_png_rgba(2, 2, &rgba).expect("encode png");
        assert_eq!(&png[0..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(&png[12..16], b"IHDR");
        assert!(png.ends_with(b"IEND\xAE\x42\x60\x82"));
    }
}
