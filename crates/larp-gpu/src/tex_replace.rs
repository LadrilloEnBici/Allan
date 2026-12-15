//! Runtime texture replacement mods and asynchronous texture dumping.
//!
//! Scans `LARP_TEXTURE_REPLACE` (when set), else `mods\textures` and
//! `texture-replace` beside the executable. Supports both flat `.dds` files
//! and folder-based mod packs (`mods\textures\<mod_name>\mod.toml` + `.dds`),
//! matching textures by:
//! - Streamed TTPF content identity (`mip_<path_hex8>_<index>`, O(1) lookup,
//!   applies cleanly to every streamed mip level 0..N),
//! - Title texture name hash (`name_<hash_hex16>`), or
//! - Detiled subresource BLAKE3 hash (`hash_<blake3_hex16>`, covering loaded
//!   `.rpf` and placed textures as well as streamed mip textures).
//!
//! Disabled for replacements when `LARP_NO_MODS=1` or
//! `LARP_NO_TEXTURE_MODS=1`.
//!
//! Texture dumping (`LARP_DUMP_TEXTURES=peds|peds_only|all|<ttpf_substr>`,
//! output in `LARP_DUMP_TEXTURES_DIR` or `texture-dump\` beside the
//! executable) runs asynchronously on a dedicated background writer thread so
//! gameplay streaming never stalls.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock, RwLock, mpsc};

use windows::Win32::Graphics::Direct3D12::D3D12_PLACED_SUBRESOURCE_FOOTPRINT;

use crate::mips::Content;

/// One subresource slice+mip inside a parsed `.dds` replacement texture.
#[derive(Debug, Clone, Copy)]
pub struct DdsSubresource {
    pub slice: u32,
    pub mip: u32,
    pub width: u32,
    pub height: u32,
    pub row_bytes: u32,
    pub rows: u32,
    pub offset: usize,
    pub size: usize,
}

/// A validated DX10/DX9 `.dds` replacement texture held in memory.
#[derive(Debug)]
pub struct DdsTexture {
    pub mod_name: String,
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub mip_count: u32,
    pub array_size: u32,
    pub dxgi_format: u32,
    pub subresources: Vec<DdsSubresource>,
    pub bytes: Vec<u8>,
}

/// Format geometry for a DXGI format used in DDS and D3D12 uploads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FormatInfo {
    /// Typeless compatibility family ID (bit-compatible formats share a family).
    pub family: u8,
    /// Texels per block edge (4 for BCn, 1 for uncompressed).
    pub block_dim: u32,
    /// Bytes per element (block for BCn, pixel for uncompressed).
    pub bytes_per_element: u32,
    /// Standard typed DXGI format for writing viewable DDS files.
    pub typed_dxgi: u32,
    /// Short readable tag for filenames & logs.
    pub name: &'static str,
    /// True for color/albedo-like formats (BC1/BC2/BC3/BC7/RGBA8/BGRA8).
    pub is_color: bool,
}

/// Returns geometry and compatibility metadata for a DXGI_FORMAT integer value.
pub fn format_info(dxgi: u32) -> Option<FormatInfo> {
    let info = match dxgi {
        // R32G32B32A32
        1 => FormatInfo { family: 1, block_dim: 1, bytes_per_element: 16, typed_dxgi: 2, name: "RGBA32F", is_color: false },
        2 => FormatInfo { family: 1, block_dim: 1, bytes_per_element: 16, typed_dxgi: 2, name: "RGBA32F", is_color: false },
        3 | 4 => FormatInfo { family: 1, block_dim: 1, bytes_per_element: 16, typed_dxgi: dxgi, name: "RGBA32I", is_color: false },
        // R16G16B16A16
        9 => FormatInfo { family: 3, block_dim: 1, bytes_per_element: 8, typed_dxgi: 10, name: "RGBA16F", is_color: false },
        10 => FormatInfo { family: 3, block_dim: 1, bytes_per_element: 8, typed_dxgi: 10, name: "RGBA16F", is_color: false },
        11 => FormatInfo { family: 3, block_dim: 1, bytes_per_element: 8, typed_dxgi: 11, name: "RGBA16", is_color: true },
        12..=14 => FormatInfo { family: 3, block_dim: 1, bytes_per_element: 8, typed_dxgi: dxgi, name: "RGBA16I", is_color: false },
        // R32G32
        15..=18 => FormatInfo { family: 4, block_dim: 1, bytes_per_element: 8, typed_dxgi: if dxgi == 15 { 16 } else { dxgi }, name: "RG32", is_color: false },
        // R10G10B10A2
        23..=25 => FormatInfo { family: 5, block_dim: 1, bytes_per_element: 4, typed_dxgi: if dxgi == 23 { 24 } else { dxgi }, name: "RGB10A2", is_color: true },
        // R11G11B10_FLOAT
        26 => FormatInfo { family: 20, block_dim: 1, bytes_per_element: 4, typed_dxgi: 26, name: "R11G11B10F", is_color: true },
        // R8G8B8A8
        27 => FormatInfo { family: 6, block_dim: 1, bytes_per_element: 4, typed_dxgi: 28, name: "RGBA8", is_color: true },
        28 => FormatInfo { family: 6, block_dim: 1, bytes_per_element: 4, typed_dxgi: 28, name: "RGBA8", is_color: true },
        29 => FormatInfo { family: 6, block_dim: 1, bytes_per_element: 4, typed_dxgi: 29, name: "RGBA8_SRGB", is_color: true },
        30..=32 => FormatInfo { family: 6, block_dim: 1, bytes_per_element: 4, typed_dxgi: dxgi, name: "RGBA8I", is_color: false },
        // R16G16
        33..=38 => FormatInfo { family: 7, block_dim: 1, bytes_per_element: 4, typed_dxgi: if dxgi == 33 { 34 } else { dxgi }, name: "RG16", is_color: false },
        // R32
        39..=43 => FormatInfo { family: 8, block_dim: 1, bytes_per_element: 4, typed_dxgi: if dxgi == 39 { 41 } else { dxgi }, name: "R32", is_color: false },
        // R8G8
        48..=52 => FormatInfo { family: 9, block_dim: 1, bytes_per_element: 2, typed_dxgi: if dxgi == 48 { 49 } else { dxgi }, name: "RG8", is_color: false },
        // R16
        53..=59 => FormatInfo { family: 10, block_dim: 1, bytes_per_element: 2, typed_dxgi: if dxgi == 53 { 56 } else { dxgi }, name: "R16", is_color: false },
        // R8
        60..=65 => FormatInfo { family: 11, block_dim: 1, bytes_per_element: 1, typed_dxgi: if dxgi == 60 { 61 } else { dxgi }, name: "R8", is_color: false },
        // B8G8R8A8
        87 => FormatInfo { family: 12, block_dim: 1, bytes_per_element: 4, typed_dxgi: 87, name: "BGRA8", is_color: true },
        90 => FormatInfo { family: 12, block_dim: 1, bytes_per_element: 4, typed_dxgi: 87, name: "BGRA8", is_color: true },
        91 => FormatInfo { family: 12, block_dim: 1, bytes_per_element: 4, typed_dxgi: 91, name: "BGRA8_SRGB", is_color: true },
        // BC1
        70 => FormatInfo { family: 13, block_dim: 4, bytes_per_element: 8, typed_dxgi: 71, name: "BC1", is_color: true },
        71 => FormatInfo { family: 13, block_dim: 4, bytes_per_element: 8, typed_dxgi: 71, name: "BC1", is_color: true },
        72 => FormatInfo { family: 13, block_dim: 4, bytes_per_element: 8, typed_dxgi: 72, name: "BC1_SRGB", is_color: true },
        // BC2
        73 => FormatInfo { family: 14, block_dim: 4, bytes_per_element: 16, typed_dxgi: 74, name: "BC2", is_color: true },
        74 => FormatInfo { family: 14, block_dim: 4, bytes_per_element: 16, typed_dxgi: 74, name: "BC2", is_color: true },
        75 => FormatInfo { family: 14, block_dim: 4, bytes_per_element: 16, typed_dxgi: 75, name: "BC2_SRGB", is_color: true },
        // BC3
        76 => FormatInfo { family: 15, block_dim: 4, bytes_per_element: 16, typed_dxgi: 77, name: "BC3", is_color: true },
        77 => FormatInfo { family: 15, block_dim: 4, bytes_per_element: 16, typed_dxgi: 77, name: "BC3", is_color: true },
        78 => FormatInfo { family: 15, block_dim: 4, bytes_per_element: 16, typed_dxgi: 78, name: "BC3_SRGB", is_color: true },
        // BC4
        79 => FormatInfo { family: 16, block_dim: 4, bytes_per_element: 8, typed_dxgi: 80, name: "BC4", is_color: false },
        80 => FormatInfo { family: 16, block_dim: 4, bytes_per_element: 8, typed_dxgi: 80, name: "BC4", is_color: false },
        81 => FormatInfo { family: 16, block_dim: 4, bytes_per_element: 8, typed_dxgi: 81, name: "BC4_SNORM", is_color: false },
        // BC5
        82 => FormatInfo { family: 17, block_dim: 4, bytes_per_element: 16, typed_dxgi: 83, name: "BC5", is_color: false },
        83 => FormatInfo { family: 17, block_dim: 4, bytes_per_element: 16, typed_dxgi: 83, name: "BC5", is_color: false },
        84 => FormatInfo { family: 17, block_dim: 4, bytes_per_element: 16, typed_dxgi: 84, name: "BC5_SNORM", is_color: false },
        // BC6H
        94 => FormatInfo { family: 18, block_dim: 4, bytes_per_element: 16, typed_dxgi: 95, name: "BC6H", is_color: false },
        95 => FormatInfo { family: 18, block_dim: 4, bytes_per_element: 16, typed_dxgi: 95, name: "BC6H_UF16", is_color: false },
        96 => FormatInfo { family: 18, block_dim: 4, bytes_per_element: 16, typed_dxgi: 96, name: "BC6H_SF16", is_color: false },
        // BC7
        97 => FormatInfo { family: 19, block_dim: 4, bytes_per_element: 16, typed_dxgi: 98, name: "BC7", is_color: true },
        98 => FormatInfo { family: 19, block_dim: 4, bytes_per_element: 16, typed_dxgi: 98, name: "BC7", is_color: true },
        99 => FormatInfo { family: 19, block_dim: 4, bytes_per_element: 16, typed_dxgi: 99, name: "BC7_SRGB", is_color: true },
        _ => return None,
    };
    Some(info)
}

pub fn mip_layout(width: u32, height: u32, mip: u32, info: FormatInfo) -> (u32, u32, u32, u32) {
    let mw = (width >> mip).max(1);
    let mh = (height >> mip).max(1);
    let bw = mw.div_ceil(info.block_dim);
    let bh = mh.div_ceil(info.block_dim);
    (mw, mh, bw * info.bytes_per_element, bh)
}

/// Parses a DX10 or legacy DX9 `.dds` file into a validated [`DdsTexture`].
pub fn parse_dds(mod_name: String, path: PathBuf, bytes: Vec<u8>) -> Result<DdsTexture, String> {
    if bytes.len() < 128 || &bytes[0..4] != b"DDS " {
        return Err("missing 'DDS ' magic or file shorter than 128 bytes".into());
    }
    let u32_at = |off: usize| -> u32 {
        u32::from_le_bytes(bytes[off..off + 4].try_into().expect("4 bytes"))
    };
    if u32_at(4) != 124 {
        return Err(format!("invalid DDS_HEADER dwSize {} (expected 124)", u32_at(4)));
    }
    let height = u32_at(12);
    let width = u32_at(16);
    if width == 0 || height == 0 || width > 16384 || height > 16384 {
        return Err(format!("invalid DDS dimensions {width}x{height}"));
    }
    let mip_count = u32_at(28).max(1);
    let pf_flags = u32_at(80);
    let fourcc = &bytes[84..88];
    const DDPF_FOURCC: u32 = 0x4;
    const DDPF_RGB: u32 = 0x40;

    let (dxgi_format, array_size, data_offset) = if pf_flags & DDPF_FOURCC != 0 && fourcc == b"DX10" {
        if bytes.len() < 148 {
            return Err("DX10 DDS shorter than 148 bytes".into());
        }
        let fmt = u32_at(128);
        let arr = u32_at(140).max(1);
        (fmt, arr, 148usize)
    } else if pf_flags & DDPF_FOURCC != 0 {
        let fmt = match fourcc {
            b"DXT1" => 71,
            b"DXT3" => 74,
            b"DXT5" => 77,
            b"ATI1" | b"BC4U" => 80,
            b"BC4S" => 81,
            b"ATI2" | b"BC5U" => 83,
            b"BC5S" => 84,
            _ => return Err(format!("unsupported legacy DDS FourCC {:?}", String::from_utf8_lossy(fourcc))),
        };
        (fmt, 1u32, 128usize)
    } else if pf_flags & DDPF_RGB != 0 {
        let bpp = u32_at(88);
        let rmask = u32_at(92);
        let gmask = u32_at(96);
        let bmask = u32_at(100);
        if bpp == 32 && rmask == 0x0000_00FF && gmask == 0x0000_FF00 && bmask == 0x00FF_0000 {
            (28u32, 1u32, 128usize) // R8G8B8A8_UNORM
        } else if bpp == 32 && rmask == 0x00FF_0000 && gmask == 0x0000_FF00 && bmask == 0x0000_00FF {
            (87u32, 1u32, 128usize) // B8G8R8A8_UNORM
        } else {
            return Err(format!("unsupported uncompressed DDS pixel format (bpp={bpp}, masks={rmask:#x}/{gmask:#x}/{bmask:#x})"));
        }
    } else {
        return Err(format!("unsupported DDS pixel format flags {pf_flags:#x}"));
    };

    let info = format_info(dxgi_format)
        .ok_or_else(|| format!("unsupported DXGI_FORMAT {dxgi_format}"))?;

    let mut subresources = Vec::with_capacity((array_size * mip_count) as usize);
    let mut cursor = data_offset;
    for slice in 0..array_size {
        for mip in 0..mip_count {
            let (mw, mh, row_bytes, rows) = mip_layout(width, height, mip, info);
            let size = (row_bytes as usize)
                .checked_mul(rows as usize)
                .ok_or_else(|| "DDS subresource size overflow".to_string())?;
            let end = cursor
                .checked_add(size)
                .ok_or_else(|| "DDS offset overflow".to_string())?;
            if end > bytes.len() {
                return Err(format!(
                    "truncated DDS: slice {slice} mip {mip} ({mw}x{mh}) needs {end} bytes, file has {}",
                    bytes.len()
                ));
            }
            subresources.push(DdsSubresource {
                slice,
                mip,
                width: mw,
                height: mh,
                row_bytes,
                rows,
                offset: cursor,
                size,
            });
            cursor = end;
        }
    }

    Ok(DdsTexture {
        mod_name,
        path,
        width,
        height,
        mip_count,
        array_size,
        dxgi_format,
        subresources,
        bytes,
    })
}

impl DdsTexture {
    /// Finds a subresource for `slice` (falling back to slice 0 if the mod has
    /// one slice) matching exact dimensions `(mw, mh)` first, or exact mip
    /// index if dimensions also match.
    pub fn find_subresource(&self, slice: u32, mw: u32, mh: u32) -> Option<&DdsSubresource> {
        let target_slice = if slice < self.array_size { slice } else if self.array_size == 1 { 0 } else { return None };
        self.subresources
            .iter()
            .find(|s| s.slice == target_slice && s.width == mw && s.height == mh)
    }
}

/// Encodes a standard DX10 `.dds` header (148 bytes) for a 2D texture (or 2D array).
pub fn build_dds_dx10_header(
    width: u32,
    height: u32,
    mip_count: u32,
    array_size: u32,
    dxgi_format: u32,
) -> [u8; 148] {
    let mut hdr = [0u8; 148];
    let put = |buf: &mut [u8], off: usize, v: u32| {
        buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
    };
    let info = format_info(dxgi_format);
    let typed_fmt = info.map_or(dxgi_format, |i| i.typed_dxgi);
    let pitch_or_linear = info.map_or(0, |i| {
        let (_, _, row_bytes, rows) = mip_layout(width, height, 0, i);
        if i.block_dim > 1 { row_bytes * rows } else { row_bytes }
    });
    let mut flags: u32 = 0x1 | 0x2 | 0x4 | 0x1000; // CAPS | HEIGHT | WIDTH | PIXELFORMAT
    if mip_count > 1 {
        flags |= 0x20000; // MIPMAPCOUNT
    }
    if info.is_some_and(|i| i.block_dim > 1) {
        flags |= 0x80000; // LINEARSIZE
    } else {
        flags |= 0x8; // PITCH
    }
    let mut caps: u32 = 0x1000; // TEXTURE
    if mip_count > 1 || array_size > 1 {
        caps |= 0x8; // COMPLEX
    }
    if mip_count > 1 {
        caps |= 0x400000; // MIPMAP
    }

    hdr[0..4].copy_from_slice(b"DDS ");
    put(&mut hdr, 4, 124); // dwSize
    put(&mut hdr, 8, flags);
    put(&mut hdr, 12, height);
    put(&mut hdr, 16, width);
    put(&mut hdr, 20, pitch_or_linear);
    put(&mut hdr, 24, 1); // dwDepth
    put(&mut hdr, 28, mip_count.max(1));
    // DDS_PIXELFORMAT at offset 76 (32 bytes)
    put(&mut hdr, 76, 32); // pf.dwSize
    put(&mut hdr, 80, 0x4); // DDPF_FOURCC
    hdr[84..88].copy_from_slice(b"DX10");
    // dwCaps at offset 108
    put(&mut hdr, 108, caps);
    // DDS_HEADER_DXT10 at offset 128 (20 bytes)
    put(&mut hdr, 128, typed_fmt);
    put(&mut hdr, 132, 3); // D3D10_RESOURCE_DIMENSION_TEXTURE2D
    put(&mut hdr, 136, 0); // miscFlag
    put(&mut hdr, 140, array_size.max(1));
    put(&mut hdr, 144, 0); // miscFlags2
    hdr
}

/// Identifies a texture target in a mod pack or filename.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TargetKey {
    /// Streamed TTPF texture: `(path_hash, texinfo_index)`.
    Mip(u32, u32),
    /// Title `tex_mip_texinfo_name_hash(texinfo)` 64-bit hash.
    Name(u64),
    /// 64-bit BLAKE3 prefix hash of detiled subresource bytes (loaded / placed / streamed).
    Hash(u64),
}

/// Parses a target key token from a filename stem or `mod.toml` key.
/// Recognizes `mip_<hex8>_<dec>`, `name_<hex16>`, or `hash_<hex16>` anywhere
/// in double-underscore-separated tokens (or the whole string).
pub fn parse_target_keys(stem: &str) -> Vec<TargetKey> {
    let mut keys = Vec::new();
    let lower = stem.to_ascii_lowercase();
    for segment in lower.split("__") {
        if let Some(rest) = segment.strip_prefix("mip_")
            && let Some((hex, idx)) = rest.split_once('_')
            && hex.len() == 8
            && let (Ok(path), Ok(index)) = (u32::from_str_radix(hex, 16), idx.parse::<u32>())
        {
            keys.push(TargetKey::Mip(path, index));
        } else if let Some(hex) = segment.strip_prefix("name_")
            && hex.len() == 16
            && let Ok(h) = u64::from_str_radix(hex, 16)
        {
            keys.push(TargetKey::Name(h));
        } else if let Some(hex) = segment.strip_prefix("hash_")
            && hex.len() == 16
            && let Ok(h) = u64::from_str_radix(hex, 16)
        {
            keys.push(TargetKey::Hash(h));
        }
    }
    keys
}

#[derive(Default)]
struct ModManifest {
    name: Option<String>,
    author: Option<String>,
    version: Option<String>,
    enabled: bool,
    mappings: Vec<(String, String)>,
}

fn strip_toml_quotes(v: &str) -> String {
    let v = v.trim();
    if (v.starts_with('"') && v.ends_with('"')) || (v.starts_with('\'') && v.ends_with('\'')) {
        v[1..v.len() - 1].to_string()
    } else {
        v.to_string()
    }
}

fn parse_mod_toml(text: &str) -> ModManifest {
    let mut m = ModManifest { enabled: true, ..Default::default() };
    let mut in_replace = false;
    for raw_line in text.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            let sec = line[1..line.len() - 1].trim().to_ascii_lowercase();
            in_replace = sec == "replace" || sec == "textures";
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        let key = k.trim();
        let val = strip_toml_quotes(v);
        if in_replace {
            m.mappings.push((key.to_string(), val));
        } else {
            match key.to_ascii_lowercase().as_str() {
                "name" => m.name = Some(val),
                "author" => m.author = Some(val),
                "version" => m.version = Some(val),
                "enabled" => {
                    m.enabled = !matches!(val.to_ascii_lowercase().as_str(), "false" | "0" | "no" | "off");
                }
                _ => {}
            }
        }
    }
    m
}

#[derive(Default)]
struct Registry {
    by_mip: HashMap<(u32, u32), Arc<DdsTexture>>,
    by_name: HashMap<u64, Arc<DdsTexture>>,
    by_hash: HashMap<u64, Arc<DdsTexture>>,
    mod_count: usize,
    file_count: usize,
}

impl Registry {
    fn is_empty(&self) -> bool {
        self.by_mip.is_empty() && self.by_name.is_empty() && self.by_hash.is_empty()
    }

    fn insert(&mut self, key: TargetKey, tex: Arc<DdsTexture>) {
        match key {
            TargetKey::Mip(p, i) => {
                self.by_mip.entry((p, i)).or_insert(tex);
            }
            TargetKey::Name(h) => {
                self.by_name.entry(h).or_insert(tex);
            }
            TargetKey::Hash(h) => {
                self.by_hash.entry(h).or_insert(tex);
            }
        }
    }
}

static REGISTRY: OnceLock<Registry> = OnceLock::new();
static HAS_MODS: AtomicBool = AtomicBool::new(false);
static HAS_HASH_MODS: AtomicBool = AtomicBool::new(false);
static REPLACED_COUNT: AtomicU64 = AtomicU64::new(0);
static LOGGED_HITS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

/// Maps a TTPF path hash (`Content.path`) to its lowercase leaf filename (e.g. `peds_loose.ttpf`).
static PATH_NAMES: OnceLock<RwLock<HashMap<u32, String>>> = OnceLock::new();

fn path_names() -> &'static RwLock<HashMap<u32, String>> {
    PATH_NAMES.get_or_init(|| RwLock::new(HashMap::new()))
}

/// Associates a streamed TTPF `Content.path` hash with the file path opened by DirectStorage.
pub fn register_path_name(path_hash: u32, full_path: &str) {
    if path_names().read().unwrap_or_else(|e| e.into_inner()).contains_key(&path_hash) {
        return;
    }
    let leaf = Path::new(full_path)
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_else(|| full_path.to_ascii_lowercase());
    let mut map = path_names().write().unwrap_or_else(|e| e.into_inner());
    if map.insert(path_hash, leaf.clone()).is_none() {
        tracing::debug!(path_hash = format_args!("{path_hash:08x}"), file = %leaf, "tex-replace: mapped ttpf path hash");
    }
}

/// Returns the known leaf `.ttpf` filename for `path_hash`, if observed via DirectStorage.
pub fn path_name(path_hash: u32) -> Option<String> {
    path_names().read().unwrap_or_else(|e| e.into_inner()).get(&path_hash).cloned()
}

fn mod_roots() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(dir) = std::env::var_os("LARP_TEXTURE_REPLACE").filter(|v| !v.is_empty()) {
        dirs.push(PathBuf::from(dir));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(parent) = exe.parent()
    {
        for sub in [PathBuf::from("mods").join("textures"), PathBuf::from("texture-replace")] {
            let candidate = parent.join(sub);
            if !dirs.contains(&candidate) {
                dirs.push(candidate);
            }
        }
    }
    dirs
}

fn load_dds_file(mod_name: &str, path: &Path) -> Option<Arc<DdsTexture>> {
    let bytes = match fs::read(path) {
        Ok(b) => b,
        Err(e) => {
            tracing::warn!(path = %path.display(), error = %e, "tex-replace: cannot read DDS file");
            return None;
        }
    };
    match parse_dds(mod_name.to_string(), path.to_path_buf(), bytes) {
        Ok(dds) => Some(Arc::new(dds)),
        Err(why) => {
            tracing::warn!(path = %path.display(), %why, "tex-replace: invalid DDS file skipped");
            None
        }
    }
}

fn load_dir_into(reg: &mut Registry, dir: &Path, mod_name: &str) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();

    // Check for mod.toml in this directory.
    let manifest_path = dir.join("mod.toml");
    let mut effective_name = mod_name.to_string();
    let mut explicit_files: HashSet<PathBuf> = HashSet::new();
    if manifest_path.is_file()
        && let Ok(text) = fs::read_to_string(&manifest_path)
    {
        let manifest = parse_mod_toml(&text);
        if let Some(n) = manifest.name {
            effective_name = n;
        }
        if !manifest.enabled {
            tracing::info!(mod_name = %effective_name, dir = %dir.display(), "tex-replace: mod disabled in mod.toml");
            return;
        }
        reg.mod_count += 1;
        tracing::info!(
            mod_name = %effective_name,
            author = manifest.author.as_deref().unwrap_or("unknown"),
            version = manifest.version.as_deref().unwrap_or("1.0"),
            dir = %dir.display(),
            "tex-replace: loading texture mod pack"
        );
        for (target_str, rel_file) in manifest.mappings {
            let keys = parse_target_keys(&target_str);
            if keys.is_empty() {
                tracing::warn!(mod_name = %effective_name, target = %target_str, "tex-replace: unrecognized target key in mod.toml");
                continue;
            }
            let dds_path = dir.join(&rel_file);
            if let Some(tex) = load_dds_file(&effective_name, &dds_path) {
                explicit_files.insert(dds_path.clone());
                let mut added = false;
                for k in keys {
                    reg.insert(k, tex.clone());
                    added = true;
                }
                if added {
                    reg.file_count += 1;
                }
            }
        }
    }

    for path in paths {
        if path.is_dir() {
            let sub_name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| effective_name.clone());
            load_dir_into(reg, &path, &sub_name);
        } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("dds")) && !explicit_files.contains(&path) {
            let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let keys = parse_target_keys(&stem);
            if keys.is_empty() {
                continue;
            }
            if let Some(tex) = load_dds_file(&effective_name, &path) {
                for k in keys {
                    reg.insert(k, tex.clone());
                }
                reg.file_count += 1;
            }
        }
    }
}

/// Scans texture mod folders and initializes the optional asynchronous dumper.
/// Safe to call once at startup (before the title executes).
pub fn open() {
    let disabled = std::env::var("LARP_NO_MODS").is_ok_and(|v| v.trim() == "1")
        || std::env::var("LARP_NO_TEXTURE_MODS").is_ok_and(|v| v.trim() == "1");

    let mut reg = Registry::default();
    if disabled {
        tracing::info!("tex-replace: disabled (LARP_NO_MODS=1 or LARP_NO_TEXTURE_MODS=1)");
    } else {
        for root in mod_roots() {
            if root.is_dir() {
                load_dir_into(&mut reg, &root, "loose");
            }
        }
    }

    let has_mods = !reg.is_empty();
    let has_hash = !reg.by_hash.is_empty();
    if has_mods {
        tracing::info!(
            mods = reg.mod_count,
            files = reg.file_count,
            by_mip = reg.by_mip.len(),
            by_name = reg.by_name.len(),
            by_hash = reg.by_hash.len(),
            "tex-replace: loaded texture replacement mods"
        );
        eprintln!(
            "Allan texture mods ready: {} pack(s), {} texture(s) ({} mip, {} name, {} hash).",
            reg.mod_count,
            reg.file_count,
            reg.by_mip.len(),
            reg.by_name.len(),
            reg.by_hash.len(),
        );
    }
    HAS_MODS.store(has_mods, Relaxed);
    HAS_HASH_MODS.store(has_hash, Relaxed);
    let _ = REGISTRY.set(reg);

    init_dumper();
}

/// Fast-path check: true if either texture replacements OR texture dumping is active.
#[inline]
pub fn active() -> bool {
    HAS_MODS.load(Relaxed) || DUMPER_ACTIVE.load(Relaxed)
}

/// True if any hash-keyed mods or texture dumping requires computing piece BLAKE3 hashes.
#[inline]
pub fn needs_hash() -> bool {
    HAS_HASH_MODS.load(Relaxed) || DUMPER_ACTIVE.load(Relaxed)
}

/// Metadata for one texture upload batch passed into [`process_mip_batch`].
#[derive(Clone, Copy, Debug)]
pub struct TexIdentity {
    pub content: Option<Content>,
    pub name_hash: u64,
    pub is_loaded: bool,
    pub full_width: u32,
    pub full_height: u32,
    pub full_mips: u32,
    pub slices: u32,
}

/// One detiled piece already written into linear D3D12 upload memory (`data`).
#[derive(Clone, Copy)]
pub struct DetiledPiece {
    pub level: u32,
    pub slice: u32,
    pub footprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
    pub rows: u32,
    pub row_bytes: u64,
}

/// Computes the 64-bit BLAKE3 prefix hash of tight (unpadded) detiled rows.
///
/// # Safety
/// `data` must point to readable upload memory holding `piece.footprint`.
pub unsafe fn hash_piece(data: *const u8, piece: &DetiledPiece) -> u64 {
    let mut h = blake3::Hasher::new();
    let rows = piece.rows as usize;
    let pitch = piece.footprint.Footprint.RowPitch as usize;
    let depth = piece.footprint.Footprint.Depth.max(1) as usize;
    let row_bytes = piece.row_bytes as usize;
    let base = piece.footprint.Offset as usize;
    for row in 0..(depth * rows) {
        // SAFETY: caller guarantees upload buffer contains the full footprint.
        let slice = unsafe { std::slice::from_raw_parts(data.add(base + row * pitch), row_bytes) };
        h.update(slice);
    }
    let out = h.finalize();
    u64::from_le_bytes(out.as_bytes()[..8].try_into().expect("8 bytes"))
}

/// Extracts tight (unpadded) bytes from one detiled subresource in upload memory.
///
/// # Safety
/// `data` must point to readable upload memory holding `piece.footprint`.
unsafe fn copy_tight_bytes(data: *const u8, piece: &DetiledPiece) -> Vec<u8> {
    let rows = piece.rows as usize;
    let pitch = piece.footprint.Footprint.RowPitch as usize;
    let row_bytes = piece.row_bytes as usize;
    let base = piece.footprint.Offset as usize;
    let mut out = vec![0u8; rows * row_bytes];
    for row in 0..rows {
        // SAFETY: caller guarantees upload buffer contains the full footprint.
        let src = unsafe { std::slice::from_raw_parts(data.add(base + row * pitch), row_bytes) };
        out[row * row_bytes..(row + 1) * row_bytes].copy_from_slice(src);
    }
    out
}

/// Overwrites one detiled subresource in upload memory from a matching [`DdsSubresource`].
///
/// # Safety
/// `data` must point to writable upload memory holding `piece.footprint`.
unsafe fn overwrite_piece(data: *mut u8, piece: &DetiledPiece, dds: &DdsTexture, sub: &DdsSubresource) -> bool {
    if sub.rows != piece.rows || u64::from(sub.row_bytes) != piece.row_bytes {
        return false;
    }
    let rows = piece.rows as usize;
    let dst_pitch = piece.footprint.Footprint.RowPitch as usize;
    let src_row_bytes = sub.row_bytes as usize;
    let dst_base = piece.footprint.Offset as usize;
    let src = &dds.bytes[sub.offset..sub.offset + sub.size];
    for row in 0..rows {
        let src_row = &src[row * src_row_bytes..(row + 1) * src_row_bytes];
        // SAFETY: caller guarantees writable upload buffer holds the footprint.
        unsafe {
            std::ptr::copy_nonoverlapping(src_row.as_ptr(), data.add(dst_base + row * dst_pitch), src_row_bytes);
        }
    }
    true
}

fn log_hit_once(key: String, msg: impl FnOnce() -> String) {
    let set = LOGGED_HITS.get_or_init(|| Mutex::new(HashSet::new()));
    let mut guard = set.lock().unwrap_or_else(|e| e.into_inner());
    if guard.insert(key) {
        let text = msg();
        tracing::info!("{text}");
        eprintln!("{text}");
    }
}

/// Inspects a freshly detiled upload batch: dumps matching textures (if
/// `LARP_DUMP_TEXTURES` is enabled) and applies any loaded texture replacement
/// mod directly into upload memory before GPU copy submission.
///
/// # Safety
/// `data` must point to readable & writable upload memory covering every
/// footprint in `pieces`.
pub unsafe fn process_batch(
    id: &TexIdentity,
    host_dxgi: u32,
    pieces: &[DetiledPiece],
    data: *mut u8,
) {
    if !active() || pieces.is_empty() {
        return;
    }
    let Some(host_info) = format_info(host_dxgi) else {
        return;
    };

    // 1. Optional non-blocking dump (captures original game texture before replacement).
    if DUMPER_ACTIVE.load(Relaxed) {
        // SAFETY: forwarded from caller.
        unsafe { maybe_dump_batch(id, host_dxgi, host_info, pieces, data as *const u8) };
    }

    // 2. Replacement lookup.
    if !HAS_MODS.load(Relaxed) {
        return;
    }
    let Some(reg) = REGISTRY.get() else {
        return;
    };

    // Prefer deterministic O(1) streamed identity lookup first.
    let mut matched: Option<(Arc<DdsTexture>, String)> = None;
    if let Some(c) = id.content {
        if let Some(tex) = reg.by_mip.get(&(c.path, c.index)) {
            matched = Some((tex.clone(), format!("mip_{:08x}_{}", c.path, c.index)));
        }
    }
    if matched.is_none() && id.name_hash != 0 {
        if let Some(tex) = reg.by_name.get(&id.name_hash) {
            matched = Some((tex.clone(), format!("name_{:016x}", id.name_hash)));
        }
    }
    if matched.is_none() && HAS_HASH_MODS.load(Relaxed) {
        // Check finest piece in this batch (smallest level number, slice 0).
        if let Some(finest) = pieces.iter().filter(|p| p.slice == 0).min_by_key(|p| p.level) {
            // SAFETY: caller guarantees readable upload memory.
            let h = unsafe { hash_piece(data as *const u8, finest) };
            if let Some(tex) = reg.by_hash.get(&h) {
                matched = Some((tex.clone(), format!("hash_{h:016x}")));
            }
        }
    }

    let Some((dds, match_key)) = matched else {
        return;
    };

    let Some(dds_info) = format_info(dds.dxgi_format) else {
        return;
    };
    if dds_info.family != host_info.family {
        log_hit_once(format!("mismatch:{match_key}"), || {
            format!(
                "tex-replace: mod '{}' matched {} but format differs (mod={} [{}], game={} [{}]): skipped",
                dds.mod_name, match_key, dds_info.name, dds.dxgi_format, host_info.name, host_dxgi
            )
        });
        return;
    }

    let mut applied_levels = Vec::new();
    for piece in pieces {
        let mw = (id.full_width >> piece.level).max(1);
        let mh = (id.full_height >> piece.level).max(1);
        let Some(sub) = dds.find_subresource(piece.slice, mw, mh) else {
            continue;
        };
        // SAFETY: caller guarantees writable upload memory for piece.footprint.
        if unsafe { overwrite_piece(data, piece, &dds, sub) } {
            applied_levels.push(piece.level);
        }
    }
    if !applied_levels.is_empty() {
        REPLACED_COUNT.fetch_add(applied_levels.len() as u64, Relaxed);
        log_hit_once(format!("hit:{match_key}"), || {
            format!(
                "tex-replace: applied mod '{}' -> {} ({}x{} {}, {} mip level(s) replaced: {:?})",
                dds.mod_name,
                match_key,
                id.full_width,
                id.full_height,
                host_info.name,
                applied_levels.len(),
                applied_levels,
            )
        });
    }
}

// ---------------------------------------------------------------------------
// Asynchronous Texture Dumper (`LARP_DUMP_TEXTURES`)

#[derive(Debug, Clone)]
enum DumpFilter {
    /// All `*peds*.ttpf` streamed textures + loaded color/normal textures >= 256x256.
    Peds,
    /// Only `*peds*.ttpf` streamed textures.
    PedsOnly,
    /// All 2D textures >= 128x128.
    All,
    /// Streamed textures whose `.ttpf` filename contains this lowercase substring.
    Substring(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum DumpKey {
    Mip(u32, u32),
    Hash(u64),
}

struct DumpJob {
    filename: String,
    source_ttpf: String,
    mip_id: String,
    name_hash: u64,
    blake3: u64,
    width: u32,
    height: u32,
    full_w: u32,
    full_h: u32,
    full_mips: u32,
    level: u32,
    dxgi_format: u32,
    format_name: &'static str,
    bytes: Vec<u8>,
}

struct Dumper {
    filter: DumpFilter,
    tx: mpsc::SyncSender<DumpJob>,
    best_level: Mutex<HashMap<DumpKey, u32>>,
}

static DUMPER: OnceLock<Option<Dumper>> = OnceLock::new();
static DUMPER_ACTIVE: AtomicBool = AtomicBool::new(false);
static DUMPED_COUNT: AtomicU64 = AtomicU64::new(0);

fn init_dumper() {
    let raw = match std::env::var("LARP_DUMP_TEXTURES") {
        Ok(v) => v.trim().to_ascii_lowercase(),
        Err(_) => return,
    };
    if raw.is_empty() || matches!(raw.as_str(), "0" | "off" | "false" | "no") {
        return;
    }
    let filter = match raw.as_str() {
        "peds" | "1" | "true" => DumpFilter::Peds,
        "peds_only" | "pedsonly" => DumpFilter::PedsOnly,
        "all" => DumpFilter::All,
        other => DumpFilter::Substring(other.to_string()),
    };
    let out_dir = std::env::var_os("LARP_DUMP_TEXTURES_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::current_exe()
                .ok()
                .and_then(|e| e.parent().map(|p| p.join("texture-dump")))
        })
        .unwrap_or_else(|| PathBuf::from("texture-dump"));

    if let Err(e) = fs::create_dir_all(&out_dir) {
        tracing::warn!(dir = %out_dir.display(), error = %e, "tex-dump: cannot create dump folder");
        return;
    }
    let (tx, rx) = mpsc::sync_channel::<DumpJob>(256);
    let writer_dir = out_dir.clone();
    let spawned = std::thread::Builder::new()
        .name("larp-tex-dump".into())
        .spawn(move || dump_writer_loop(writer_dir, rx));
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "tex-dump: failed to spawn writer thread");
        return;
    }
    tracing::info!(filter = ?filter, dir = %out_dir.display(), "tex-dump: enabled (LARP_DUMP_TEXTURES)");
    eprintln!("Allan texture dumper ON (filter: {raw}) -> {}", out_dir.display());
    let _ = DUMPER.set(Some(Dumper {
        filter,
        tx,
        best_level: Mutex::new(HashMap::new()),
    }));
    DUMPER_ACTIVE.store(true, Relaxed);
}

fn dump_writer_loop(dir: PathBuf, rx: mpsc::Receiver<DumpJob>) {
    let manifest_path = dir.join("manifest.tsv");
    let write_header = !manifest_path.exists();
    let mut manifest = OpenOptions::new().create(true).append(true).open(&manifest_path).ok();
    if write_header
        && let Some(ref mut f) = manifest
    {
        let _ = writeln!(
            f,
            "filename\tsource_ttpf\tmip_id\tname_hash\tblake3\twidth\theight\tfull_w\tfull_h\tfull_mips\tlevel\tdxgi_format\tformat_name"
        );
    }

    for job in rx {
        let dds_path = dir.join(&job.filename);
        let hdr = build_dds_dx10_header(job.width, job.height, 1, 1, job.dxgi_format);
        let written = File::create(&dds_path)
            .and_then(|mut f| {
                f.write_all(&hdr)?;
                f.write_all(&job.bytes)
            });
        if let Err(e) = written {
            tracing::warn!(path = %dds_path.display(), error = %e, "tex-dump: write failed");
            continue;
        }
        let n = DUMPED_COUNT.fetch_add(1, Relaxed) + 1;
        if let Some(ref mut f) = manifest {
            let _ = writeln!(
                f,
                "{}\t{}\t{}\t{:016x}\t{:016x}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                job.filename,
                job.source_ttpf,
                job.mip_id,
                job.name_hash,
                job.blake3,
                job.width,
                job.height,
                job.full_w,
                job.full_h,
                job.full_mips,
                job.level,
                job.dxgi_format,
                job.format_name,
            );
            let _ = f.flush();
        }
        if n <= 16 || n.is_multiple_of(50) {
            tracing::info!(
                count = n,
                file = %job.filename,
                source = %job.source_ttpf,
                dims = format_args!("{}x{} (full {}x{} mip {})", job.width, job.height, job.full_w, job.full_h, job.level),
                "tex-dump: saved texture"
            );
        }
    }
}

/// Decides if a detiled batch passes the active dump filter and sends its
/// finest slice-0 mip to the background writer thread.
///
/// # Safety
/// `data` must point to readable upload memory covering `pieces`.
unsafe fn maybe_dump_batch(
    id: &TexIdentity,
    _host_dxgi: u32,
    host_info: FormatInfo,
    pieces: &[DetiledPiece],
    data: *const u8,
) {
    let Some(Some(dumper)) = DUMPER.get() else {
        return;
    };
    // Only dump standard 2D textures (slice 0) with sensible sizes.
    let Some(finest) = pieces.iter().filter(|p| p.slice == 0).min_by_key(|p| p.level) else {
        return;
    };
    let mw = (id.full_width >> finest.level).max(1);
    let mh = (id.full_height >> finest.level).max(1);
    if mw < 64 || mh < 64 {
        return;
    }

    let source_ttpf = id
        .content
        .and_then(|c| path_name(c.path))
        .unwrap_or_else(|| if id.is_loaded { "loaded_rpf".to_string() } else { "unknown".to_string() });

    let matches = match &dumper.filter {
        DumpFilter::Peds => {
            if id.content.is_some() {
                source_ttpf.contains("ped") && mw >= 128 && mh >= 128
            } else {
                // Also capture large loaded color/normal textures (e.g. player base textures in story000.rpf).
                id.is_loaded && mw >= 256 && mh >= 256 && (host_info.is_color || host_info.family == 17)
            }
        }
        DumpFilter::PedsOnly => id.content.is_some() && source_ttpf.contains("ped") && mw >= 128 && mh >= 128,
        DumpFilter::All => mw >= 128 && mh >= 128,
        DumpFilter::Substring(sub) => source_ttpf.contains(sub.as_str()) && mw >= 64 && mh >= 64,
    };
    if !matches {
        return;
    }

    // SAFETY: caller guarantees readable upload memory.
    let blake3 = unsafe { hash_piece(data, finest) };
    let dump_key = match id.content {
        Some(c) => DumpKey::Mip(c.path, c.index),
        None => DumpKey::Hash(blake3),
    };

    // Only dump if unseen or if a strictly finer (higher-res) mip arrived.
    {
        let mut best = dumper.best_level.lock().unwrap_or_else(|e| e.into_inner());
        match best.get_mut(&dump_key) {
            Some(prev) if *prev <= finest.level => return,
            Some(prev) => *prev = finest.level,
            None => {
                best.insert(dump_key, finest.level);
            }
        }
    }

    // SAFETY: caller guarantees readable upload memory.
    let bytes = unsafe { copy_tight_bytes(data, finest) };
    let stem = source_ttpf.trim_end_matches(".ttpf");
    let (mip_id, filename) = match id.content {
        Some(c) => {
            let mid = format!("mip_{:08x}_{}", c.path, c.index);
            let name = format!(
                "{stem}__{mid}__{}x{}_{}.dds",
                id.full_width, id.full_height, host_info.name
            );
            (mid, name)
        }
        None => {
            let mid = format!("hash_{blake3:016x}");
            let name = format!(
                "{stem}__{mid}__{}x{}_{}.dds",
                mw, mh, host_info.name
            );
            (mid, name)
        }
    };

    let _ = dumper.tx.try_send(DumpJob {
        filename,
        source_ttpf,
        mip_id,
        name_hash: id.name_hash,
        blake3,
        width: mw,
        height: mh,
        full_w: id.full_width,
        full_h: id.full_height,
        full_mips: id.full_mips,
        level: finest.level,
        dxgi_format: host_info.typed_dxgi,
        format_name: host_info.name,
        bytes,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_target_keys_from_filenames_and_manifests() {
        assert_eq!(
            parse_target_keys("jason_head__mip_1a2b3c4d_512__2048x2048_BC7"),
            vec![TargetKey::Mip(0x1a2b_3c4d, 512)]
        );
        assert_eq!(
            parse_target_keys("name_0123456789abcdef"),
            vec![TargetKey::Name(0x0123_4567_89ab_cdef)]
        );
        assert_eq!(
            parse_target_keys("loaded__hash_fedcba9876543210__1024x1024_BC7"),
            vec![TargetKey::Hash(0xfedc_ba98_7654_3210)]
        );
        assert_eq!(
            parse_target_keys("peds_loose__mip_deadbeef_77__name_0011223344556677"),
            vec![TargetKey::Mip(0xdead_beef, 77), TargetKey::Name(0x0011_2233_4455_6677)]
        );
    }

    #[test]
    fn dx10_dds_roundtrip_and_mip_lookup() {
        let info = format_info(99).expect("BC7_SRGB");
        let (_, _, r0, h0) = mip_layout(16, 16, 0, info);
        let (_, _, r1, h1) = mip_layout(16, 16, 1, info);
        let (_, _, r2, h2) = mip_layout(16, 16, 2, info);
        assert_eq!((r0, h0), (64, 4));
        assert_eq!((r1, h1), (32, 2));
        assert_eq!((r2, h2), (16, 1));

        let hdr = build_dds_dx10_header(16, 16, 3, 1, 99);
        let mut raw = Vec::new();
        raw.extend_from_slice(&hdr);
        raw.extend(vec![0xAA; (r0 * h0) as usize]);
        raw.extend(vec![0xBB; (r1 * h1) as usize]);
        raw.extend(vec![0xCC; (r2 * h2) as usize]);

        let parsed = parse_dds("test".into(), PathBuf::from("test.dds"), raw).expect("valid dds");
        assert_eq!(parsed.width, 16);
        assert_eq!(parsed.height, 16);
        assert_eq!(parsed.mip_count, 3);
        assert_eq!(parsed.dxgi_format, 99);
        assert_eq!(parsed.subresources.len(), 3);

        let s1 = parsed.find_subresource(0, 8, 8).expect("mip 1");
        assert_eq!(s1.mip, 1);
        assert!(parsed.bytes[s1.offset..s1.offset + s1.size].iter().all(|&b| b == 0xBB));
    }

    #[test]
    fn typeless_format_families_match() {
        assert_eq!(format_info(97).unwrap().family, format_info(99).unwrap().family);
        assert_eq!(format_info(98).unwrap().family, format_info(99).unwrap().family);
        assert_eq!(format_info(70).unwrap().family, format_info(72).unwrap().family);
        assert_ne!(format_info(98).unwrap().family, format_info(83).unwrap().family);
    }

    #[test]
    fn overwrite_piece_respects_row_pitch_padding() {
        let info = format_info(98).unwrap();
        let hdr = build_dds_dx10_header(8, 8, 1, 1, 98);
        let mut raw = hdr.to_vec();
        // 8x8 BC7 = 2x2 blocks = 2 rows of 32 bytes each.
        let mut payload = vec![0u8; 64];
        payload[..32].fill(0x11);
        payload[32..64].fill(0x22);
        raw.extend_from_slice(&payload);
        let dds = parse_dds("m".into(), PathBuf::from("m.dds"), raw).unwrap();
        let sub = dds.find_subresource(0, 8, 8).unwrap();

        // Simulate D3D12 256-byte row pitch padding with an offset of 512.
        let mut upload = vec![0xEEu8; 512 + 256 * 2];
        let mut fp = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
        fp.Offset = 512;
        fp.Footprint.RowPitch = 256;
        fp.Footprint.Depth = 1;
        let piece = DetiledPiece {
            level: 0,
            slice: 0,
            footprint: fp,
            rows: 2,
            row_bytes: 32,
        };
        assert_eq!(info.bytes_per_element, 16);
        let ok = unsafe { overwrite_piece(upload.as_mut_ptr(), &piece, &dds, sub) };
        assert!(ok);
        assert!(upload[512..512 + 32].iter().all(|&b| b == 0x11));
        assert!(upload[512 + 32..512 + 256].iter().all(|&b| b == 0xEE));
        assert!(upload[512 + 256..512 + 256 + 32].iter().all(|&b| b == 0x22));
    }

    #[test]
    fn parses_mod_toml_manifest() {
        let toml = r#"
            # Allan Texture Mod
            name = "Jason Custom Face"
            author = "Allan"
            version = "1.0"
            enabled = true

            [replace]
            mip_1234abcd_42 = "jason_head_diff.dds"
            hash_0123456789abcdef = "jason_fallback.dds"
        "#;
        let m = parse_mod_toml(toml);
        assert_eq!(m.name.as_deref(), Some("Jason Custom Face"));
        assert_eq!(m.author.as_deref(), Some("Allan"));
        assert_eq!(m.version.as_deref(), Some("1.0"));
        assert!(m.enabled);
        assert_eq!(m.mappings.len(), 2);
        assert_eq!(m.mappings[0], ("mip_1234abcd_42".into(), "jason_head_diff.dds".into()));
    }
}
