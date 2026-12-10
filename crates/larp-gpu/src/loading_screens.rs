//! Custom loading screen slideshow loaded from a user folder (`loading-screens/`
//! beside the executable, or `LARP_LOADING_SCREENS=<dir>`).
//!
//! Uses Windows' built-in `gdiplus.dll` (loaded dynamically, zero extra Cargo
//! dependencies) to decode `.png`, `.jpg`, `.jpeg`, `.bmp`, `.gif`, and `.tif`
//! images and cover-fit them with high-quality bicubic filtering to the swap
//! chain's exact output resolution (16:9, 21:9, 32:9).
//!
//! While the title is still on its startup loading screen (before the first 3D
//! world frame renders), [`record`] copies the current slide onto the swap
//! chain's back buffer via `CopyTextureRegion` (before [`crate::overlay::record`]
//! so F9/F10/F11 overlays stay on top). As soon as [`mark_world_entered`] fires
//! (first DLSS/FSR world dispatch or 3D G-buffer frame), the swapper disables
//! itself permanently for the session and releases all cached upload buffers so
//! gameplay incurs zero overhead.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_PLACED_SUBRESOURCE_FOOTPRINT, D3D12_SUBRESOURCE_FOOTPRINT,
    D3D12_TEXTURE_COPY_LOCATION, D3D12_TEXTURE_COPY_LOCATION_0,
    D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT, D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
    D3D12_TEXTURE_DATA_PITCH_ALIGNMENT, ID3D12GraphicsCommandList, ID3D12Resource,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_B8G8R8A8_UNORM_SRGB,
    DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB, DXGI_FORMAT_R10G10B10A2_UNORM,
};

/// Slide display duration before advancing to the next image.
const SLIDE_INTERVAL: Duration = Duration::from_secs(6);

/// Flipped permanently to `true` once the 3D world begins rendering.
static WORLD_ENTERED: AtomicBool = AtomicBool::new(false);

/// Discovered image paths (checked once on startup).
static SLIDES: OnceLock<Vec<PathBuf>> = OnceLock::new();

struct CachedSlide {
    index: usize,
    output: (u32, u32, i32),
    buffer: ID3D12Resource,
    footprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
}

struct State {
    started: Option<Instant>,
    cached: Option<CachedSlide>,
}

static STATE: Mutex<State> = Mutex::new(State { started: None, cached: None });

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
                "loading screens: custom slideshow active"
            );
        }
        files
    })
}

/// Fast single-load check used on every present: returns `false` immediately
/// once the 3D world is running or when no custom loading images are present.
#[inline]
pub(crate) fn active() -> bool {
    !WORLD_ENTERED.load(Ordering::Relaxed) && !slides().is_empty()
}

/// Called once the 3D world renders its first frame (e.g. DLSS/FSR world
/// dispatch or G-buffer match). Permanently hides the custom loading screen
/// and releases cached upload memory.
pub(crate) fn mark_world_entered() {
    if !WORLD_ENTERED.swap(true, Ordering::AcqRel) {
        if let Ok(mut guard) = STATE.lock() {
            guard.cached = None;
        }
    }
}

#[derive(Clone, Copy)]
enum PixelOrder {
    Bgra8,
    Rgba8,
    Rgb10a2,
}

fn pixel_order(format: DXGI_FORMAT) -> Option<PixelOrder> {
    match format {
        DXGI_FORMAT_B8G8R8A8_UNORM | DXGI_FORMAT_B8G8R8A8_UNORM_SRGB => Some(PixelOrder::Bgra8),
        DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_R8G8B8A8_UNORM_SRGB => Some(PixelOrder::Rgba8),
        DXGI_FORMAT_R10G10B10A2_UNORM => Some(PixelOrder::Rgb10a2),
        _ => None,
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
    /// `ImageLockModeRead`.
    const LOCK_MODE_READ: u32 = 1;
    /// `UnitPixel`.
    const UNIT_PIXEL: i32 = 2;
    /// `InterpolationModeHighQualityBicubic`.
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

    /// Decodes `path` and cover-fits it (center-cropped, bicubic) into a tightly
    /// packed `BGRA8` buffer of `dst_w x dst_h`.
    pub(super) fn decode_cover_bgra(path: &Path, dst_w: u32, dst_h: u32) -> Option<Vec<u8>> {
        if dst_w == 0 || dst_h == 0 || dst_w > 7680 || dst_h > 4320 {
            return None;
        }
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

        // Compute centered aspect-preserving cover crop rectangle in source pixels.
        let src_aspect = f64::from(src_w) / f64::from(src_h);
        let dst_aspect = f64::from(dst_w) / f64::from(dst_h);
        let (crop_x, crop_y, crop_w, crop_h) = if src_aspect > dst_aspect {
            let cw = ((f64::from(src_h) * dst_aspect).round() as u32).clamp(1, src_w);
            (((src_w - cw) / 2) as i32, 0i32, cw as i32, src_h as i32)
        } else {
            let ch = ((f64::from(src_w) / dst_aspect).round() as u32).clamp(1, src_h);
            (0i32, ((src_h - ch) / 2) as i32, src_w as i32, ch as i32)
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
                    crop_x,
                    crop_y,
                    crop_w,
                    crop_h,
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
        pixels
    }
}

fn prepare_slide(
    host: &crate::host::Host,
    path: &Path,
    format: DXGI_FORMAT,
    order: PixelOrder,
    width: u32,
    height: u32,
) -> Option<(ID3D12Resource, D3D12_PLACED_SUBRESOURCE_FOOTPRINT)> {
    let bgra = gdiplus::decode_cover_bgra(path, width, height)?;
    let pitch = (width * 4).next_multiple_of(D3D12_TEXTURE_DATA_PITCH_ALIGNMENT);
    let total = u64::from(pitch) * u64::from(height);
    let (buffer, mapped) = host.upload_buffer(crate::hostmem::Pool::Upload, total)?;
    if mapped.is_null() {
        return None;
    }

    let row_src_len = (width as usize) * 4;
    for y in 0..(height as usize) {
        let src_row = &bgra[y * row_src_len..(y + 1) * row_src_len];
        let dst_row = unsafe {
            std::slice::from_raw_parts_mut(mapped.add(y * pitch as usize), row_src_len)
        };
        match order {
            PixelOrder::Bgra8 => dst_row.copy_from_slice(src_row),
            PixelOrder::Rgba8 => {
                for (d, s) in dst_row.chunks_exact_mut(4).zip(src_row.chunks_exact(4)) {
                    d[0] = s[2];
                    d[1] = s[1];
                    d[2] = s[0];
                    d[3] = 255;
                }
            }
            PixelOrder::Rgb10a2 => {
                for (d, s) in dst_row.chunks_exact_mut(4).zip(src_row.chunks_exact(4)) {
                    let r = (u32::from(s[2]) * 1023 + 127) / 255;
                    let g = (u32::from(s[1]) * 1023 + 127) / 255;
                    let b = (u32::from(s[0]) * 1023 + 127) / 255;
                    let packed = (3u32 << 30) | (b << 20) | (g << 10) | r;
                    d.copy_from_slice(&packed.to_le_bytes());
                }
            }
        }
    }

    let footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
        Offset: 0,
        Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
            Format: format,
            Width: width,
            Height: height,
            Depth: 1,
            RowPitch: pitch,
        },
    };
    Some((buffer, footprint))
}

/// Records the active custom loading screen slide into `back` (which must be
/// in `D3D12_RESOURCE_STATE_COPY_DEST`). Returns the upload buffer to keep
/// alive until the present command list retires.
pub(crate) fn record(
    host: &crate::host::Host,
    list: &ID3D12GraphicsCommandList,
    back: &ID3D12Resource,
    format: DXGI_FORMAT,
    width: u32,
    height: u32,
) -> Option<ID3D12Resource> {
    if !active() {
        return None;
    }
    let list_slides = slides();
    if list_slides.is_empty() {
        return None;
    }
    let order = pixel_order(format)?;
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let started = *state.started.get_or_insert_with(Instant::now);
    let idx = ((started.elapsed().as_millis() / SLIDE_INTERVAL.as_millis()) as usize) % list_slides.len();
    let output = (width, height, format.0);

    let needs_prepare = state
        .cached
        .as_ref()
        .is_none_or(|c| c.index != idx || c.output != output);
    if needs_prepare {
        let path = &list_slides[idx];
        match prepare_slide(host, path, format, order, width, height) {
            Some((buffer, footprint)) => {
                state.cached = Some(CachedSlide { index: idx, output, buffer, footprint });
            }
            None => {
                tracing::warn!(file = %path.display(), "loading screens: could not decode image");
            }
        }
    }

    let cached = state.cached.as_ref()?;
    let from = D3D12_TEXTURE_COPY_LOCATION {
        pResource: unsafe { std::mem::transmute_copy(&cached.buffer) },
        Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: cached.footprint },
    };
    let to = D3D12_TEXTURE_COPY_LOCATION {
        pResource: unsafe { std::mem::transmute_copy(back) },
        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
    };
    // SAFETY: open command list; back buffer is in COPY_DEST and matches `width x height`.
    unsafe { list.CopyTextureRegion(&to, 0, 0, 0, &from, None) };
    Some(cached.buffer.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supported_image_extensions_are_detected() {
        assert!(is_supported_image(Path::new("vice_city.png")));
        assert!(is_supported_image(Path::new("sunset.JPG")));
        assert!(is_supported_image(Path::new("art.jpeg")));
        assert!(is_supported_image(Path::new("splash.bmp")));
        assert!(!is_supported_image(Path::new("README.txt")));
        assert!(!is_supported_image(Path::new("thumbs.db")));
    }
}
