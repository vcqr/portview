//! Process icon extraction and caching, ported from `src-tauri/src/lib.rs`.
//!
//! Disk cache compatibility with the original app is exact:
//! `~/.portview/<md5(exe_path)>.png` stores the *unmodified* extracted bytes
//! (no `-Z 32` downscale written back to disk, so GPUI never degrades the cache
//! shared with the Tauri original). In memory we sniff PNG vs SVG bytes so
//! Linux `.svg` icons render natively with `svg().data(...)` instead of failing
//! PNG decoding (and without rewriting the shared disk cache).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::SystemTime;

use gpui::{AnyElement, Image, ImageFormat, ImageSource, IntoElement, Pixels, Styled, img};

const DEFAULT_EXE_SVG: &[u8] = include_bytes!("../assets/default-exe.svg");
/// Offscreen raster size for SVG process icons (covers 34px @2x Retina).
const SVG_ICON_RASTER_PX: u32 = 96;

/// Full-color image handle for GPUI `img()` rendering.
/// (GPUI's `svg()` pipeline renders alpha masks tinted by one color, so colored
/// icons must be rasterized to RGBA PNG and drawn with `img()`.)
#[derive(Clone)]
pub struct ProcessIcon(pub Arc<Image>);

impl std::fmt::Debug for ProcessIcon {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ProcessIcon(..)")
    }
}

impl ProcessIcon {
    pub fn render(&self, size: Pixels) -> AnyElement {
        img(ImageSource::Image(self.0.clone()))
            .size(size)
            .flex_shrink_0()
            .into_any_element()
    }
}

fn default_icon_cached() -> &'static Option<ProcessIcon> {
    static DEFAULT_ICON: LazyLock<Option<ProcessIcon>> =
        LazyLock::new(|| rasterize_svg(DEFAULT_EXE_SVG, SVG_ICON_RASTER_PX));
    &DEFAULT_ICON
}

pub fn render_process_icon(icon: Option<&ProcessIcon>, size: Pixels) -> AnyElement {
    match icon.or_else(|| default_icon_cached().as_ref()) {
        Some(icon) => icon.render(size),
        None => div_placeholder_icon(size),
    }
}

fn div_placeholder_icon(size: Pixels) -> AnyElement {
    gpui::div().size(size).into_any_element()
}

/// Rasterize an SVG to full-color PNG bytes with CSS `object-fit: contain`
/// letterboxing on a transparent square canvas.
fn rasterize_svg(svg_bytes: &[u8], canvas_px: u32) -> Option<ProcessIcon> {
    use resvg::{tiny_skia, usvg};
    let opts = usvg::Options::default();
    let resolvers = usvg::Resolvers::default();
    let tree = match usvg::Tree::from_data(svg_bytes, &opts, &resolvers) {
        Ok(tree) => tree,
        Err(err) => {
            eprintln!("Failed to parse SVG icon: {}", err);
            return None;
        }
    };
    let mut pixmap = tiny_skia::Pixmap::new(canvas_px, canvas_px)?;
    let w = tree.size().width().max(1.0);
    let h = tree.size().height().max(1.0);
    let canvas = canvas_px as f32;
    let scale = (canvas / w).min(canvas / h);
    let tx = (canvas - w * scale) / 2.0;
    let ty = (canvas - h * scale) / 2.0;
    let transform = tiny_skia::Transform {
        sx: scale,
        kx: 0.0,
        ky: 0.0,
        sy: scale,
        tx,
        ty,
    };
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    let png = pixmap.encode_png().ok()?;
    Some(ProcessIcon(Arc::new(Image::from_bytes(
        ImageFormat::Png,
        png,
    ))))
}

fn looks_like_svg(bytes: &[u8]) -> bool {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return false;
    }
    let head = &bytes[..bytes.len().min(1024)];
    let trimmed = head
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .map(|i| &head[i..])
        .unwrap_or(head);
    trimmed.first() == Some(&b'<') && head.windows(4).any(|w| w.eq_ignore_ascii_case(b"<svg"))
}

fn decode_icon_bytes(bytes: Vec<u8>) -> Option<ProcessIcon> {
    if bytes.is_empty() {
        return None;
    }
    if looks_like_svg(&bytes) {
        return rasterize_svg(&bytes, SVG_ICON_RASTER_PX);
    }
    let scaled = downscale_raster_png(bytes);
    Some(ProcessIcon(Arc::new(Image::from_bytes(
        ImageFormat::Png,
        scaled,
    ))))
}

/// Cap the in-memory raster texture at `SVG_ICON_RASTER_PX` (96px, same budget
/// as the SVG path). The UI only draws icons at 16/18/34px (68px @2x Retina),
/// so a 96px texture stays pixel-perfect while avoiding multi-MB decoded
/// textures for 512/1024px icns-derived PNGs. The *disk* cache keeps the
/// original unscaled bytes (written in `get_process_icon` before this runs),
/// preserving compatibility with the Tauri original's shared cache.
fn downscale_raster_png(bytes: Vec<u8>) -> Vec<u8> {
    let Ok(img) = image::load_from_memory(&bytes) else {
        return bytes;
    };
    let (w, h) = (img.width(), img.height());
    if w <= SVG_ICON_RASTER_PX && h <= SVG_ICON_RASTER_PX {
        return bytes;
    }
    let scaled = img.resize(
        SVG_ICON_RASTER_PX,
        SVG_ICON_RASTER_PX,
        image::imageops::FilterType::Lanczos3,
    );
    let mut out = Vec::new();
    if scaled
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .is_ok()
    {
        out
    } else {
        bytes
    }
}

struct CachedIcon {
    icon: Option<ProcessIcon>,
    #[allow(dead_code)]
    updated_at: SystemTime,
    /// Mirrors the original `has_cached` flag: `false` = negative cache entry
    /// that is never retried during this process run.
    has_cached: bool,
}

static ICON_CACHE: LazyLock<Mutex<HashMap<String, CachedIcon>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

static CACHE_DIR_PATH: LazyLock<Option<PathBuf>> = LazyLock::new(initialize_cache_directory);

fn initialize_cache_directory() -> Option<PathBuf> {
    let cache_dir = dirs::home_dir().map(|home| home.join(".portview"));
    let Some(cache_dir) = cache_dir else {
        eprintln!("Failed to get home directory");
        return None;
    };
    match std::fs::create_dir_all(&cache_dir) {
        Ok(_) => Some(cache_dir),
        Err(err) => {
            eprintln!("Failed to create cache directory {:?}: {}", cache_dir, err);
            None
        }
    }
}

/// Mirrors the original `get_process_icon_by_path` (two-level cache + negative
/// memory cache), returning a native renderable icon handle.
pub fn get_process_icon(exe_path: &str) -> Option<ProcessIcon> {
    let cache_key = format!("{:x}", md5::compute(exe_path.as_bytes()));

    {
        let cache = ICON_CACHE.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(cached) = cache.get(&cache_key) {
            if !cached.has_cached {
                return None;
            }
            return cached.icon.clone();
        }
    }

    let icon_filename = format!("{}.png", cache_key);
    let cache_dir = CACHE_DIR_PATH.as_ref()?;
    let png_cache_path = cache_dir.join(&icon_filename);

    if png_cache_path.exists()
        && let Ok(bytes) = std::fs::read(&png_cache_path)
    {
        let icon = decode_icon_bytes(bytes);
        let mut cache = ICON_CACHE.lock().unwrap_or_else(|p| p.into_inner());
        cache.insert(
            cache_key,
            CachedIcon {
                icon: icon.clone(),
                updated_at: SystemTime::now(),
                has_cached: true,
            },
        );
        return icon;
    }

    let raw_data = match extract_icon_from_exe(exe_path) {
        Some(data) => data,
        None => {
            let mut cache = ICON_CACHE.lock().unwrap_or_else(|p| p.into_inner());
            cache.insert(
                cache_key,
                CachedIcon {
                    icon: None,
                    updated_at: SystemTime::now(),
                    has_cached: false,
                },
            );
            return None;
        }
    };

    // Persist the exact original bytes for cross-app cache compatibility.
    let cache_result = std::fs::write(&png_cache_path, &raw_data);
    if cache_result.is_err() {
        eprintln!(
            "Warning: Failed to write icon cache file: {:?}",
            png_cache_path
        );
    }
    let icon = decode_icon_bytes(raw_data);
    let mut cache = ICON_CACHE.lock().unwrap_or_else(|p| p.into_inner());
    cache.insert(
        cache_key,
        CachedIcon {
            icon: icon.clone(),
            updated_at: SystemTime::now(),
            has_cached: true,
        },
    );
    icon
}

/// Extract the icon of an executable as raw bytes (platform specific).
fn extract_icon_from_exe(exe_path: &str) -> Option<Vec<u8>> {
    #[cfg(target_os = "windows")]
    {
        extract_icon_from_exe_windows(exe_path)
    }
    #[cfg(target_os = "macos")]
    {
        extract_icon_from_exe_macos(exe_path)
    }
    #[cfg(target_os = "linux")]
    {
        extract_icon_from_exe_linux(exe_path)
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        let _ = exe_path;
        None
    }
}

// ==================== Windows 平台实现（与原版 GDI 逻辑一致） ====================

#[cfg(target_os = "windows")]
fn extract_icon_from_exe_windows(exe_path: &str) -> Option<Vec<u8>> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;
    use winapi::shared::minwindef::HINSTANCE;
    use winapi::um::shellapi::ExtractIconW;
    use winapi::um::winuser::DestroyIcon;

    let wide_path: Vec<u16> = OsStr::new(exe_path)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        let h_instance = ptr::null_mut() as HINSTANCE;
        let h_icon = ExtractIconW(h_instance, wide_path.as_ptr(), 0);
        if h_icon as usize > 1 {
            let icon_data = extract_icon_to_png(h_icon);
            DestroyIcon(h_icon);
            return icon_data;
        }
    }
    None
}

#[cfg(target_os = "windows")]
fn extract_icon_to_png(h_icon: winapi::shared::windef::HICON) -> Option<Vec<u8>> {
    use std::mem;
    use std::ptr;
    use winapi::um::wingdi::{
        BI_RGB, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject,
        GetDIBits, SelectObject,
    };
    use winapi::um::winnt::HANDLE;
    use winapi::um::winuser::{DrawIconEx, GetDC, GetIconInfo, ReleaseDC};

    unsafe {
        let mut icon_info: winapi::um::winuser::ICONINFO = mem::zeroed();
        if GetIconInfo(h_icon, &mut icon_info) == 0 {
            return None;
        }

        let hdc_screen = GetDC(ptr::null_mut());
        if hdc_screen.is_null() {
            cleanup_icon_info(&icon_info);
            return None;
        }

        let hdc_mem = CreateCompatibleDC(hdc_screen);
        if hdc_mem.is_null() {
            ReleaseDC(ptr::null_mut(), hdc_screen);
            cleanup_icon_info(&icon_info);
            return None;
        }

        let hbm_old = SelectObject(hdc_mem, icon_info.hbmColor as *mut _);

        let mut bitmap: winapi::um::wingdi::BITMAP = mem::zeroed();
        if winapi::um::wingdi::GetObjectW(
            icon_info.hbmColor as HANDLE,
            mem::size_of::<winapi::um::wingdi::BITMAP>() as i32,
            &mut bitmap as *mut _ as *mut _,
        ) == 0
        {
            SelectObject(hdc_mem, hbm_old);
            DeleteDC(hdc_mem);
            ReleaseDC(ptr::null_mut(), hdc_screen);
            cleanup_icon_info(&icon_info);
            return None;
        }

        let width = bitmap.bmWidth;
        let height = bitmap.bmHeight.abs();

        let mut bmi: winapi::um::wingdi::BITMAPINFO = mem::zeroed();
        bmi.bmiHeader.biSize = mem::size_of::<winapi::um::wingdi::BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = width;
        bmi.bmiHeader.biHeight = height;
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;

        let mut bits: *mut winapi::ctypes::c_void = ptr::null_mut();
        let h_bitmap =
            CreateDIBSection(hdc_mem, &bmi, DIB_RGB_COLORS, &mut bits, ptr::null_mut(), 0);
        if h_bitmap.is_null() {
            SelectObject(hdc_mem, hbm_old);
            DeleteDC(hdc_mem);
            ReleaseDC(ptr::null_mut(), hdc_screen);
            cleanup_icon_info(&icon_info);
            return None;
        }

        let hbm_old_dib = SelectObject(hdc_mem, h_bitmap as *mut _);
        DrawIconEx(
            hdc_mem,
            0,
            0,
            h_icon,
            width,
            height,
            0,
            ptr::null_mut(),
            0x0003,
        );

        let buffer_size = (width * height * 4) as usize;
        let mut buffer: Vec<u8> = vec![0; buffer_size];

        let nbits = GetDIBits(
            hdc_mem,
            h_bitmap,
            0,
            height as u32,
            buffer.as_mut_ptr() as *mut _,
            &mut bmi,
            DIB_RGB_COLORS,
        );

        SelectObject(hdc_mem, hbm_old_dib);
        SelectObject(hdc_mem, hbm_old);

        DeleteObject(h_bitmap as *mut _);
        DeleteDC(hdc_mem);
        ReleaseDC(ptr::null_mut(), hdc_screen);

        if nbits != 0 {
            for chunk in buffer.chunks_exact_mut(4) {
                chunk.swap(0, 2);
            }
            let row_size = (width * 4) as usize;
            let mut flipped_buffer = Vec::with_capacity(buffer.len());
            for row in (0..height).rev() {
                let start = (row * width * 4) as usize;
                let end = start + row_size;
                flipped_buffer.extend_from_slice(&buffer[start..end]);
            }

            use image::ImageFormat;
            use std::io::Cursor;

            if let Some(img) =
                image::RgbaImage::from_raw(width as u32, height as u32, flipped_buffer)
            {
                let mut png_data: Vec<u8> = Vec::new();
                if img
                    .write_to(&mut Cursor::new(&mut png_data), ImageFormat::Png)
                    .is_ok()
                {
                    cleanup_icon_info(&icon_info);
                    return Some(png_data);
                }
            }
        }

        cleanup_icon_info(&icon_info);
        None
    }
}

#[cfg(target_os = "windows")]
fn cleanup_icon_info(icon_info: &winapi::um::winuser::ICONINFO) {
    use winapi::um::wingdi::DeleteObject;
    unsafe {
        if !icon_info.hbmColor.is_null() {
            DeleteObject(icon_info.hbmColor as *mut _);
        }
        if !icon_info.hbmMask.is_null() {
            DeleteObject(icon_info.hbmMask as *mut _);
        }
    }
}

// ==================== macOS 平台实现（与原版一致，不加 -Z 缩放） ====================

#[cfg(target_os = "macos")]
fn extract_icon_from_exe_macos(exe_path: &str) -> Option<Vec<u8>> {
    let app_index = exe_path.rfind(".app/")?;
    let app_path = &exe_path[..app_index + 4];
    let resources_path = format!("{}/Contents/Resources", app_path);

    if !std::path::Path::new(&resources_path).exists() {
        return None;
    }

    let resources_dir = std::path::PathBuf::from(resources_path);
    let icns_path = {
        let mut icns_file_path = None;
        if let Ok(entries) = std::fs::read_dir(&resources_dir) {
            for entry in entries.flatten() {
                let file_name = entry.file_name();
                if let Some(name_str) = file_name.to_str()
                    && name_str.to_lowercase().ends_with(".icns")
                {
                    icns_file_path = Some(entry.path());
                    break;
                }
            }
        }
        icns_file_path?
    };

    convert_icns_to_png(icns_path.to_str()?).ok()
}

#[cfg(target_os = "macos")]
fn convert_icns_to_png(icns_path: &str) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    use std::process::Command;
    use tempfile::NamedTempFile;

    let temp_file = NamedTempFile::new()?;
    let temp_path = temp_file.path().to_str().ok_or("Invalid temp file path")?;

    // Exact argument order from the original backend (source before -o, no scaling).
    let output = Command::new("sips")
        .args(["-s", "format", "png", icns_path, "-o", temp_path])
        .output()?;

    if !output.status.success() {
        return Err(format!(
            "sips command failed: {}",
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }

    let png_data = std::fs::read(temp_path)?;
    if png_data.is_empty() {
        return Err("Converted PNG data is empty".into());
    }
    Ok(png_data)
}

// ==================== Linux 平台实现（与原版一致） ====================

#[cfg(target_os = "linux")]
fn extract_icon_from_exe_linux(exe_path: &str) -> Option<Vec<u8>> {
    use std::path::Path;

    let basename = Path::new(exe_path)
        .file_name()?
        .to_string_lossy()
        .to_string();

    let icon_sizes = [
        "16x16", "24x24", "32x32", "48x48", "64x64", "128x128", "256x256", "scalable",
    ];
    let icon_themes = ["hicolor", "oxygen", "gnome", "breeze"];
    let icon_types = ["apps", "categories", "devices", "mimetypes"];

    let desktop_file_path = format!("/usr/share/applications/{}.desktop", &basename);
    if Path::new(&desktop_file_path).exists() {
        if let Ok(desktop_content) = std::fs::read_to_string(&desktop_file_path) {
            for line in desktop_content.lines() {
                if line.starts_with("Icon=") {
                    let icon_name = line.strip_prefix("Icon=").unwrap_or("");
                    if !icon_name.is_empty() {
                        for size in &icon_sizes {
                            for theme in &icon_themes {
                                for icon_type in &icon_types {
                                    let icon_path = format!(
                                        "/usr/share/icons/{}/{}/{}/{}.png",
                                        theme, size, icon_type, icon_name
                                    );
                                    if Path::new(&icon_path).exists() {
                                        if let Ok(image_data) = std::fs::read(&icon_path) {
                                            return Some(image_data);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    for size in &icon_sizes {
        for theme in &icon_themes {
            for icon_type in &icon_types {
                let icon_paths = [
                    format!(
                        "/usr/share/icons/{}/{}/{}/{}.png",
                        theme, size, icon_type, &basename
                    ),
                    format!(
                        "/usr/share/icons/{}/{}/{}/{}.svg",
                        theme, size, icon_type, &basename
                    ),
                    format!("/usr/share/pixmaps/{}.png", &basename),
                    format!("/usr/share/pixmaps/{}.svg", &basename),
                ];
                for icon_path in icon_paths {
                    if Path::new(&icon_path).exists() {
                        if let Ok(image_data) = std::fs::read(&icon_path) {
                            return Some(image_data);
                        }
                    }
                }
            }
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn svg_sniffing_and_full_color_rasterization_work() {
        assert!(looks_like_svg(
            b"<?xml version=\"1.0\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>"
        ));
        assert!(looks_like_svg(b"  <svg viewBox=\"0 0 10 10\"></svg>"));
        assert!(!looks_like_svg(b"\x89PNG\r\n\x1a\n...."));
        assert!(!looks_like_svg(b"not an icon"));
        let icon = decode_icon_bytes(DEFAULT_EXE_SVG.to_vec()).expect("default exe.svg rasterizes");
        assert_eq!(icon.0.format, ImageFormat::Png);
        assert!(icon.0.bytes.len() > 100);
        // Verify multi-color fills survived rasterization (blue accent present).
        let decoded = image::load_from_memory(&icon.0.bytes).unwrap().to_rgba8();
        assert!(
            decoded
                .pixels()
                .any(|p| p[2] > 200 && p[0] < 150 && p[3] == 255),
            "expected blue fill pixels in full-color icon"
        );
    }

    #[test]
    fn raster_icons_are_capped_in_memory_only() {
        // A 1024x1024 PNG, like the icns conversions the shared disk cache holds.
        let big = image::RgbaImage::from_fn(1024, 1024, |x, y| {
            image::Rgba([255, (x % 256) as u8, (y % 256) as u8, 255])
        });
        let mut png = Vec::new();
        big.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let icon = decode_icon_bytes(png.clone()).expect("decodes");
        let (w, h) = image::ImageReader::new(std::io::Cursor::new(&icon.0.bytes))
            .with_guessed_format()
            .unwrap()
            .into_dimensions()
            .unwrap();
        assert!(
            w <= 96 && h <= 96,
            "in-memory texture should be capped at 96px, got {w}x{h}"
        );
        // Original bytes stay untouched (the disk cache keeps full resolution).
        let (ow, oh) = image::ImageReader::new(std::io::Cursor::new(&png))
            .with_guessed_format()
            .unwrap()
            .into_dimensions()
            .unwrap();
        assert_eq!((ow, oh), (1024, 1024));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_icns_extracts_unscaled_png_for_app_bundle() {
        let exe = if std::path::Path::new("/Applications/PortView.app/Contents/MacOS/portview")
            .exists()
        {
            "/Applications/PortView.app/Contents/MacOS/portview"
        } else {
            "/System/Applications/Calculator.app/Contents/MacOS/Calculator"
        };
        let png = extract_icon_from_exe_macos(exe).expect("icns extraction");
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        let (w, h) = image::ImageReader::new(std::io::Cursor::new(&png))
            .with_guessed_format()
            .unwrap()
            .into_dimensions()
            .unwrap();
        assert!(
            w >= 128 && h >= 128,
            "expected unscaled icns size, got {w}x{h}"
        );
        let decoded = decode_icon_bytes(png);
        assert!(decoded.is_some());
        // Non-.app executable returns None like original.
        assert!(extract_icon_from_exe_macos("/bin/zsh").is_none());
    }
}
