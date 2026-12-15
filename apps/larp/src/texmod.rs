//! Offline CLI utilities for Allan texture mods (`decode-dds`, `encode-dds`, `blend-compare`).

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, anyhow};
use larp_gpu::{loading_screens, tex_codec, tex_replace};

pub fn decode_dds(input: &Path, out: Option<&Path>, sheets: bool) -> Result<()> {
    let out_dir: PathBuf = match out {
        Some(p) => p.to_path_buf(),
        None if input.is_dir() => input.join("previews"),
        None => input.parent().unwrap_or_else(|| Path::new(".")).to_path_buf(),
    };
    let t0 = Instant::now();
    let count = tex_codec::decode_dds_path(input, &out_dir, sheets).map_err(|e| anyhow!("{e}"))?;
    println!(
        "Decoded {count} DDS texture(s) -> {} in {:.2}s{}",
        out_dir.display(),
        t0.elapsed().as_secs_f64(),
        if sheets { " (+ contact sheets)" } else { "" }
    );
    Ok(())
}

pub fn encode_dds(
    input: &Path,
    out: &Path,
    format: &str,
    width: Option<u32>,
    height: Option<u32>,
    no_mips: bool,
) -> Result<()> {
    let dxgi = tex_codec::parse_format_name(format).map_err(|e| anyhow!("{e}"))?;
    let info = tex_replace::format_info(dxgi).ok_or_else(|| anyhow!("unsupported DXGI format {dxgi}"))?;
    let t0 = Instant::now();
    let (mut w, mut h, mut rgba) = loading_screens::decode_image_rgba(input, 16384)
        .ok_or_else(|| anyhow!("failed to decode input image {}", input.display()))?;
    let srgb = matches!(dxgi, 29 | 72 | 75 | 78 | 91 | 99);
    let tw = width.unwrap_or(w);
    let th = height.unwrap_or(h);
    if (tw, th) != (w, h) {
        rgba = tex_codec::resize_rgba(w, h, &rgba, tw, th, srgb);
        w = tw;
        h = th;
    }
    let dds = tex_codec::encode_rgba_to_dds(w, h, rgba, dxgi, !no_mips).map_err(|e| anyhow!("{e}"))?;
    if let Some(parent) = out.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(out, &dds).with_context(|| format!("writing {}", out.display()))?;
    println!(
        "Encoded {} -> {} ({w}x{h}, {} [DXGI {dxgi}], mips={}, {} bytes) in {:.2}s",
        input.display(),
        out.display(),
        info.name,
        if no_mips { "1" } else { "full" },
        dds.len(),
        t0.elapsed().as_secs_f64(),
    );
    Ok(())
}

pub fn blend_compare(orig: &Path, modded: &Path, out: &Path) -> Result<()> {
    tex_codec::blend_compare_png(orig, modded, out).map_err(|e| anyhow!("{e}"))?;
    println!("Wrote UV alignment comparison -> {}", out.display());
    Ok(())
}
