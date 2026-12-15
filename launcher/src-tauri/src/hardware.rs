use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuInfo {
    pub name: String,
    pub vram_bytes: u64,
    pub shared_bytes: u64,
    pub vendor: String,
    pub is_integrated: bool,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hardware {
    pub gpu: Option<String>,
    pub vram_bytes: Option<usize>,
    pub logical_cores: usize,
    pub os: String,
    pub cpu_name: Option<String>,
    pub ram_total_bytes: u64,
    pub ram_avail_bytes: u64,
    pub pagefile_total_bytes: u64,
    pub gpus: Vec<GpuInfo>,
    pub has_igpu: bool,
}

fn cpu_brand_string() -> Option<String> {
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::__cpuid;
        let max_ext = __cpuid(0x8000_0000).eax;
        if max_ext < 0x8000_0004 {
            return None;
        }
        let mut bytes = Vec::with_capacity(48);
        for leaf in 0x8000_0002u32..=0x8000_0004 {
            let r = __cpuid(leaf);
            bytes.extend_from_slice(&r.eax.to_le_bytes());
            bytes.extend_from_slice(&r.ebx.to_le_bytes());
            bytes.extend_from_slice(&r.ecx.to_le_bytes());
            bytes.extend_from_slice(&r.edx.to_le_bytes());
        }
        let s = String::from_utf8_lossy(&bytes)
            .trim_matches(|c: char| c == '\0' || c.is_whitespace())
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        (!s.is_empty()).then_some(s)
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        None
    }
}

fn vendor_name(vendor_id: u32) -> &'static str {
    match vendor_id {
        0x10DE => "NVIDIA",
        0x1002 => "AMD",
        0x8086 => "Intel",
        0x1414 => "Microsoft",
        _ => "Other",
    }
}

fn looks_integrated(vendor_id: u32, name: &str, dedicated: u64, shared: u64) -> bool {
    let lower = name.to_ascii_lowercase();
    if lower.contains("uhd")
        || lower.contains("iris")
        || lower.contains("hd graphics")
        || lower.contains("radeon(tm) graphics")
        || lower.contains("radeon graphics")
    {
        return true;
    }
    match vendor_id {
        0x8086 => dedicated < (1 << 30),
        0x1002 => dedicated <= (2 << 30) && shared > dedicated.saturating_mul(2),
        _ => false,
    }
}

#[cfg(windows)]
pub fn detect() -> Hardware {
    use windows::{
        Wdk::System::SystemServices::RtlGetVersion,
        Win32::{
            Graphics::Dxgi::{
                CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE,
                DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE, IDXGIAdapter1, IDXGIFactory1, IDXGIFactory6,
            },
            System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX, OSVERSIONINFOW},
        },
        core::Interface,
    };

    let mut version = OSVERSIONINFOW {
        dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };

    let mut gpus: Vec<GpuInfo> = Vec::new();
    let mut primary_gpu: Option<String> = None;
    let mut primary_vram: Option<usize> = None;

    // Enumerate hardware adapters in high-performance preference order.
    unsafe {
        if let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() {
            let preferred = factory.cast::<IDXGIFactory6>().ok();
            let mut seen_luids: Vec<(u32, i32)> = Vec::new();
            for index in 0u32..16 {
                let adapter = preferred
                    .as_ref()
                    .map_or_else(
                        || factory.EnumAdapters1(index),
                        |f| {
                            f.EnumAdapterByGpuPreference::<IDXGIAdapter1>(
                                index,
                                DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE,
                            )
                        },
                    )
                    .ok();
                let Some(adapter) = adapter else { break };
                let Ok(desc) = adapter.GetDesc1() else { continue };
                if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                    continue;
                }
                let luid = (desc.AdapterLuid.LowPart, desc.AdapterLuid.HighPart);
                if seen_luids.contains(&luid) {
                    continue;
                }
                seen_luids.push(luid);
                let name = String::from_utf16_lossy(&desc.Description)
                    .trim_end_matches('\0')
                    .to_owned();
                let vram = desc.DedicatedVideoMemory as u64;
                let shared = desc.SharedSystemMemory as u64;
                let is_integrated = looks_integrated(desc.VendorId, &name, vram, shared);
                if primary_gpu.is_none() {
                    primary_gpu = Some(name.clone());
                    primary_vram = Some(desc.DedicatedVideoMemory);
                }
                gpus.push(GpuInfo {
                    name,
                    vram_bytes: vram,
                    shared_bytes: shared,
                    vendor: vendor_name(desc.VendorId).to_owned(),
                    is_integrated,
                });
            }
        }
    }

    let mut mem = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    let (ram_total_bytes, ram_avail_bytes, pagefile_total_bytes) =
        if unsafe { GlobalMemoryStatusEx(&mut mem) }.is_ok() {
            (mem.ullTotalPhys, mem.ullAvailPhys, mem.ullTotalPageFile)
        } else {
            (0, 0, 0)
        };

    let os = if unsafe { RtlGetVersion(&mut version) }.is_ok() {
        let name = if version.dwBuildNumber >= 22000 {
            "Windows 11"
        } else {
            "Windows 10"
        };
        format!(
            "{name} · {}.{}.{}",
            version.dwMajorVersion, version.dwMinorVersion, version.dwBuildNumber
        )
    } else {
        "Windows".into()
    };

    let has_discrete = gpus.iter().any(|g| !g.is_integrated);
    let has_igpu = has_discrete && gpus.iter().any(|g| g.is_integrated);

    Hardware {
        gpu: primary_gpu,
        vram_bytes: primary_vram,
        logical_cores: std::thread::available_parallelism().map_or(1, usize::from),
        os,
        cpu_name: cpu_brand_string(),
        ram_total_bytes,
        ram_avail_bytes,
        pagefile_total_bytes,
        gpus,
        has_igpu,
    }
}

#[cfg(not(windows))]
pub fn detect() -> Hardware {
    Hardware {
        gpu: None,
        vram_bytes: None,
        logical_cores: std::thread::available_parallelism().map_or(1, usize::from),
        os: std::env::consts::OS.to_owned(),
        cpu_name: cpu_brand_string(),
        ram_total_bytes: 0,
        ram_avail_bytes: 0,
        pagefile_total_bytes: 0,
        gpus: Vec::new(),
        has_igpu: false,
    }
}
