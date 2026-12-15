//! Samplers as the host describes them, from the console's sampler
//! description (`CreateSamplerX`), which names the hardware's sampler
//! fields. (Immediate samplers in shader code come decoded with the
//! translation.)
//!
//! Includes LarpCity #6531 descriptor sanitization + `D3D12_OPTIONS19`
//! anisotropic point-mip query and Legend v0.3.0 signed 1.4 secondary LOD bias.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};

use windows::Win32::Graphics::Direct3D12::*;

/// Optional dynamic sampler anisotropy cap (`LARP_MAX_ANISOTROPY=auto|16|8|4|2|1`).
/// Zero shader-cache rebuild: dynamic heap samplers are created at runtime, so
/// capping 16x -> 8x cuts worst-case grazing-angle TMU/GDDR6 bandwidth across
/// city avenues and skyscrapers by ~25-40% with negligible visual change.
static LIVE_MAX_ANISO: AtomicU32 = AtomicU32::new(0);

fn parse_max_anisotropy(raw: Option<&str>) -> u32 {
    let Some(s) = raw else { return 16 };
    match s.trim().to_ascii_lowercase().as_str() {
        "" | "auto" | "default" | "off" | "16" | "16x" => 16,
        "8" | "8x" => 8,
        "4" | "4x" => 4,
        "2" | "2x" => 2,
        "1" | "1x" => 1,
        other => other
            .trim_end_matches('x')
            .parse::<u32>()
            .ok()
            .map_or(16, |v| v.clamp(1, 16)),
    }
}

/// Active maximum dynamic sampler anisotropy (`1..=16`, default `16`).
pub fn max_anisotropy() -> u32 {
    let raw = LIVE_MAX_ANISO.load(Ordering::Relaxed);
    if raw != 0 {
        return raw;
    }
    let initial = parse_max_anisotropy(std::env::var("LARP_MAX_ANISOTROPY").ok().as_deref());
    let _ = LIVE_MAX_ANISO.compare_exchange(0, initial, Ordering::AcqRel, Ordering::Acquire);
    let active = LIVE_MAX_ANISO.load(Ordering::Relaxed);
    if active < 16 {
        tracing::info!(
            max_anisotropy = active,
            "sampler: dynamic anisotropic filtering cap active (LARP_MAX_ANISOTROPY)"
        );
    }
    active
}

/// Applies `LARP_MAX_ANISOTROPY` cleanly to anisotropic samplers while leaving
/// point, bilinear, comparison, and min/max reduction samplers untouched.
pub(crate) fn clamp_anisotropy(mut desc: D3D12_SAMPLER_DESC) -> D3D12_SAMPLER_DESC {
    let cap = max_anisotropy();
    if cap >= 16 {
        return desc;
    }
    let filter = desc.Filter.0;
    let reduction = (filter >> 7) & 3;
    let is_aniso = (filter & 0x40) != 0;
    if is_aniso && reduction == 0 && desc.MaxAnisotropy > cap {
        desc.MaxAnisotropy = cap;
    }
    desc
}

/// The fields both forms share.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Fields {
    /// Point 0, bilinear 1, anisotropic point 2, anisotropic bilinear 3.
    mag: u32,
    min: u32,
    /// None 0, point 1, linear 2.
    mip: u32,
    /// Plain 0, minimum 1, maximum 2.
    mode: u32,
    /// Host address modes.
    address: [u32; 3],
    anisotropy: u32,
    /// Host comparison function.
    compare: u32,
    min_lod: f32,
    max_lod: f32,
    bias: f32,
    border: [f32; 4],
}

impl Fields {
    /// Converts console sampler fields into a sanitized D3D12 descriptor.
    fn host(&self, aniso_point_mip: bool) -> D3D12_SAMPLER_DESC {
        let linear = |f: u32| u32::from(f == 1 || f == 3);
        // CreateSamplerX encodes point sampling as ANISO_POINT on both
        // axes. At 1x this is one point tap. D3D12's anisotropic filter
        // would blend neighbouring texels and force linear mip filtering.
        let point_1x = self.mag == 2 && self.min == 2 && self.anisotropy == 1;
        let aniso = !point_1x && (self.mag >= 2 || self.min >= 2);
        // The console compares when the instruction says so, with the
        // sampler's function; the host needs a comparison sampler for that.
        // A sampler given a real test (less ... greater-or-equal) is one;
        // never, always and none are plain samplers.
        const LESS: u32 = 2;
        const GREATER_EQUAL: u32 = 7;
        let compares = (LESS..=GREATER_EQUAL).contains(&self.compare);
        let reduction = match self.mode {
            1 => 2,
            2 => 3,
            _ => u32::from(compares),
        };
        let filter = if aniso {
            // Anisotropic with point mips where the host supports it
            // (`D3D12_OPTIONS19::AnisoFilterWithPointMipSupported`); else
            // with linear mips (`0x55`), the nearest legal filter.
            0x54 | u32::from(self.mip == 2 || !aniso_point_mip)
        } else {
            linear(self.min) << 4 | linear(self.mag) << 2 | u32::from(self.mip == 2)
        };
        let min_lod = finite_lod(self.min_lod, 0.0);
        // Without a mip filter the console clamps sampling to `min_lod`.
        let max_lod = if self.mip == 0 {
            min_lod
        } else {
            finite_lod(self.max_lod, min_lod).max(min_lod)
        };
        D3D12_SAMPLER_DESC {
            Filter: D3D12_FILTER((reduction << 7 | filter) as i32),
            AddressU: address_mode(self.address[0]),
            AddressV: address_mode(self.address[1]),
            AddressW: address_mode(self.address[2]),
            MipLODBias: if self.bias.is_nan() {
                0.0
            } else {
                self.bias
                    .clamp(D3D12_MIP_LOD_BIAS_MIN, D3D12_MIP_LOD_BIAS_MAX)
            },
            MaxAnisotropy: if aniso {
                self.anisotropy.clamp(1, max_anisotropy())
            } else {
                1
            },
            ComparisonFunc: if reduction == 1 {
                comparison_func(self.compare)
            } else {
                D3D12_COMPARISON_FUNC_NEVER
            },
            BorderColor: self.border.map(border_component),
            MinLOD: min_lod,
            MaxLOD: max_lod,
        }
    }
}

/// Queries `device` directly for `D3D12_OPTIONS19::AnisoFilterWithPointMipSupported`.
fn query_aniso_point_mip(device: &ID3D12Device) -> bool {
    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS19::default();
    // SAFETY: `device` is a live `ID3D12Device` and `options` matches `D3D12_FEATURE_D3D12_OPTIONS19`.
    unsafe {
        device.CheckFeatureSupport(
            D3D12_FEATURE_D3D12_OPTIONS19,
            (&raw mut options).cast(),
            size_of_val(&options) as u32,
        )
    }
    .is_ok()
        && options.AnisoFilterWithPointMipSupported.as_bool()
}

/// Cached host support for anisotropic filtering with point mips.
fn host_aniso_point_mip() -> bool {
    static SUPPORTED: OnceLock<bool> = OnceLock::new();
    let Some(host) = crate::host::host() else {
        return false;
    };
    *SUPPORTED.get_or_init(|| query_aniso_point_mip(&host.device))
}

/// Maps a console address mode (`1..=5`) to host D3D12, falling back to `CLAMP`.
fn address_mode(mode: u32) -> D3D12_TEXTURE_ADDRESS_MODE {
    match mode {
        1..=5 => D3D12_TEXTURE_ADDRESS_MODE(mode as i32),
        _ => D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
    }
}

/// Maps a console comparison function (`1..=8`) to host D3D12, falling back to `NEVER`.
fn comparison_func(func: u32) -> D3D12_COMPARISON_FUNC {
    match func {
        1..=8 => D3D12_COMPARISON_FUNC(func as i32),
        _ => D3D12_COMPARISON_FUNC_NEVER,
    }
}

/// Sanitizes an LOD bound for D3D12, substituting `fallback` for `NaN` and clamping infinities.
fn finite_lod(value: f32, fallback: f32) -> f32 {
    if value.is_nan() {
        fallback
    } else {
        value.clamp(-D3D12_FLOAT32_MAX, D3D12_FLOAT32_MAX)
    }
}

/// Sanitizes a border color component for D3D12, replacing `NaN` with `0.0` and clamping to `[0.0, 1.0]`.
fn border_component(value: f32) -> f32 {
    if value.is_nan() {
        0.0
    } else {
        value.clamp(
            D3D12_MIN_BORDER_COLOR_COMPONENT,
            D3D12_MAX_BORDER_COLOR_COMPONENT,
        )
    }
}

/// Secondary LOD bias in the sampler's signed 1.4 field (Legend v0.3.0).
/// The title also sends a NaN when resetting the upscaler; it must not reach D3D12.
fn secondary_bias(bits: u32) -> f32 {
    let f = f32::from_bits(bits);
    if !f.is_finite() {
        return 0.0;
    }
    (f * 16.0).trunc().clamp(-31.0, 31.0) / 16.0
}

fn console_with(words: &[u32; 27], aniso_point_mip: bool) -> D3D12_SAMPLER_DESC {
    let f = |i: usize| f32::from_bits(words[i]);
    Fields {
        mag: words[1],
        min: words[2],
        mip: words[3],
        mode: words[5],
        address: [words[6], words[7], words[8]],
        min_lod: f(9),
        max_lod: f(10),
        // D3D12 exposes one bias per sampler; combine primary + quantized secondary bias.
        bias: f(11) + secondary_bias(words[12]),
        anisotropy: words[13],
        compare: words[16],
        border: [f(17), f(18), f(19), f(20)],
    }
    .host(aniso_point_mip)
}

/// The console's sampler description (27 words): flags, magnification,
/// minification, mip and depth filters, filter mode, three address modes,
/// minimum and maximum LOD, LOD bias, secondary bias, anisotropy, its bias
/// and threshold, comparison, border color, then tuning words.
pub(crate) fn console(words: &[u32; 27]) -> D3D12_SAMPLER_DESC {
    console_with(words, host_aniso_point_mip())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn console_preserves_the_title_bias_for_the_shared_policy() {
        let mut words = [0; 27];
        words[1..=3].copy_from_slice(&[1, 1, 2]);
        words[10] = 8.0f32.to_bits();
        words[11] = (-0.5f32).to_bits();
        assert_eq!(console_with(&words, false).MipLODBias, -0.5);
    }

    #[test]
    fn secondary_bias_truncates_magnitude_and_sanitizes_nonfinite() {
        for (input, expected) in [
            (-1.580_f32, -1.5625),
            (-1.778, -1.75),
            (-2.58, -1.9375),
            (3.0, 1.9375),
            (1.580, 1.5625),
            (0.0625, 0.0625),
            (-0.0624, 0.0),
            (f32::MAX, 1.9375),
        ] {
            assert_eq!(secondary_bias(input.to_bits()), expected);
        }
        let mut words = [0; 27];
        words[1..=3].copy_from_slice(&[1, 1, 2]);
        words[10] = 8.0f32.to_bits();
        words[11] = (-0.5_f32).to_bits();
        for bits in [0, 0x7fc0_0000, f32::INFINITY.to_bits(), f32::NEG_INFINITY.to_bits()] {
            words[12] = bits;
            assert_eq!(console_with(&words, false).MipLODBias, -0.5);
        }
        words[12] = (-1.580_f32).to_bits();
        assert_eq!(console_with(&words, false).MipLODBias, -2.0625);
    }

    #[test]
    fn sanitizer_clamps_invalid_modes_lods_and_nans() {
        let mut words = [0; 27];
        words[1..=3].copy_from_slice(&[2, 2, 1]); // aniso + point mip
        words[6..=8].copy_from_slice(&[0, 99, 3]);
        words[9] = f32::NAN.to_bits();
        words[10] = (-5.0_f32).to_bits();
        words[11] = f32::NAN.to_bits();
        words[13] = 4;
        words[17] = f32::NAN.to_bits();
        words[18] = 2.0_f32.to_bits();
        let d_no = console_with(&words, false);
        assert_eq!(d_no.Filter.0, 0x55);
        assert_eq!(d_no.AddressU, D3D12_TEXTURE_ADDRESS_MODE_CLAMP);
        assert_eq!(d_no.AddressV, D3D12_TEXTURE_ADDRESS_MODE_CLAMP);
        assert_eq!(d_no.AddressW, D3D12_TEXTURE_ADDRESS_MODE_CLAMP);
        assert_eq!(d_no.MipLODBias, 0.0);
        assert_eq!(d_no.MinLOD, 0.0);
        assert_eq!(d_no.MaxLOD, 0.0);
        assert_eq!(d_no.BorderColor[0], 0.0);
        assert_eq!(d_no.BorderColor[1], 1.0);
        let d_yes = console_with(&words, true);
        assert_eq!(d_yes.Filter.0, 0x54);
    }

    fn point_1x() -> [u32; 27] {
        let mut words = [0; 27];
        words[1..5].copy_from_slice(&[2, 2, 1, 1]);
        words[6..9].fill(1);
        words[10] = 12.0_f32.to_bits();
        words[13] = 1;
        words[16] = 1;
        words
    }

    #[test]
    fn one_tap_point_preserves_the_requested_mip_filter() {
        let mut words = point_1x();
        let desc = console_with(&words, false);
        assert_eq!(desc.Filter, D3D12_FILTER_MIN_MAG_MIP_POINT);
        assert_eq!((desc.MinLOD, desc.MaxLOD, desc.MaxAnisotropy), (0.0, 12.0, 1));
        words[3] = 2;
        assert_eq!(console_with(&words, false).Filter, D3D12_FILTER_MIN_MAG_POINT_MIP_LINEAR);
    }

    #[test]
    fn one_tap_point_keeps_comparison_and_reduction() {
        let mut words = point_1x();
        words[16] = D3D12_COMPARISON_FUNC_LESS_EQUAL.0 as u32;
        assert_eq!(console_with(&words, false).Filter, D3D12_FILTER_COMPARISON_MIN_MAG_MIP_POINT);
        words[5] = 1;
        assert_eq!(console_with(&words, false).Filter, D3D12_FILTER_MINIMUM_MIN_MAG_MIP_POINT);
        words[5] = 2;
        assert_eq!(console_with(&words, false).Filter, D3D12_FILTER_MAXIMUM_MIN_MAG_MIP_POINT);
    }

    #[test]
    fn anisotropic_linear_and_multiple_taps_keep_anisotropy() {
        for (xy, ratio) in [(3, 1), (3, 4), (3, 16), (2, 4)] {
            let mut words = point_1x();
            words[1..3].fill(xy);
            words[3] = 2;
            words[13] = ratio;
            let desc = console_with(&words, false);
            assert_eq!(desc.Filter, D3D12_FILTER_ANISOTROPIC);
            assert_eq!(desc.MaxAnisotropy, ratio);
        }
    }

    #[test]
    fn max_anisotropy_parsing_and_clamping() {
        assert_eq!(parse_max_anisotropy(None), 16);
        assert_eq!(parse_max_anisotropy(Some("auto")), 16);
        assert_eq!(parse_max_anisotropy(Some("8")), 8);
        assert_eq!(parse_max_anisotropy(Some("8x")), 8);
        assert_eq!(parse_max_anisotropy(Some("4x")), 4);
        assert_eq!(parse_max_anisotropy(Some("99")), 16);
        assert_eq!(parse_max_anisotropy(Some("0")), 1);
    }
}
