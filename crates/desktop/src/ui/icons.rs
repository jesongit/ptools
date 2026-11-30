//! Extracts crisp 32-bit RGBA PNGs from Windows HICONs for WebView2 custom protocol serving.
#![allow(unsafe_op_in_unsafe_fn)]

use std::{
    collections::HashMap,
    mem::{size_of, zeroed},
    ptr::{null, null_mut},
    sync::{Mutex, OnceLock},
};
use windows_sys::Win32::{
    Graphics::Gdi::*,
    System::{
        Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
        LibraryLoader::GetModuleHandleW,
    },
    UI::{Shell::*, WindowsAndMessaging::*},
};
use windows::{
    Win32::{
        System::Com::{CoCreateInstance, CoTaskMemFree, IPersistFile, CLSCTX_INPROC_SERVER, STGM},
        UI::Shell::{
            IShellItem, IShellLinkW, SHCreateItemFromParsingName, SHGetIDListFromObject,
            ShellLink, SLGP_RAWPATH,
        },
    },
    core::{Interface, PCWSTR},
};

const MAX_CACHE: usize = 256;

fn cache() -> &'static Mutex<HashMap<String, Option<Vec<u8>>>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Option<Vec<u8>>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn brand_cache() -> &'static OnceLock<Vec<u8>> {
    static BRAND: OnceLock<Vec<u8>> = OnceLock::new();
    &BRAND
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

pub fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(val) = u8::from_str_radix(hex, 16)
        {
            out.push(val);
            i += 3;
            continue;
        }
        out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Convert a Windows HICON into a 32-bit RGBA PNG buffer.
pub unsafe fn hicon_to_png(icon: HICON, size: i32) -> Option<Vec<u8>> {
    if icon.is_null() || size <= 0 {
        return None;
    }
    let screen = GetDC(null_mut());
    if screen.is_null() {
        return None;
    }
    let dc = CreateCompatibleDC(screen);
    if dc.is_null() {
        ReleaseDC(null_mut(), screen);
        return None;
    }
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size,
            biHeight: -size,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..zeroed()
        },
        ..zeroed()
    };

    // Pass 1: draw on black background; Pass 2: draw on white background to recover alpha
    // reliably for both modern 32-bit ARGB icons and legacy XOR/AND mask icons.
    let render_on = |bg: u32| -> Option<Vec<u32>> {
        let mut raw = null_mut();
        let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut raw, null_mut(), 0);
        if bmp.is_null() || raw.is_null() {
            return None;
        }
        let old = SelectObject(dc, bmp);
        let pixels = std::slice::from_raw_parts_mut(raw.cast::<u32>(), (size * size) as usize);
        pixels.fill(bg);
        DrawIconEx(dc, 0, 0, icon, size, size, 0, null_mut(), DI_NORMAL);
        GdiFlush();
        let copy = pixels.to_vec();
        SelectObject(dc, old);
        DeleteObject(bmp);
        Some(copy)
    };

    let on_black = render_on(0x0000_0000);
    let on_white = render_on(0x00FF_FFFF);
    DeleteDC(dc);
    ReleaseDC(null_mut(), screen);

    let (black, white) = (on_black?, on_white?);
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let mut has_visible = false;
    for i in 0..(size * size) as usize {
        let bp = black[i];
        let wp = white[i];
        let bb = (bp & 0xFF) as i32;
        let bg = ((bp >> 8) & 0xFF) as i32;
        let br = ((bp >> 16) & 0xFF) as i32;
        let wb = (wp & 0xFF) as i32;
        let wg = ((wp >> 8) & 0xFF) as i32;
        let wr = ((wp >> 16) & 0xFF) as i32;
        // If native alpha was written directly in the DIB (modern 32-bit icon), preserve it;
        // otherwise recover alpha from the difference between white and black backdrops.
        let native_a = ((bp >> 24) & 0xFF) as i32;
        let delta = ((wr - br).max(wg - bg).max(wb - bb)).clamp(0, 255);
        let alpha = if native_a > 0 && delta == 0 {
            native_a
        } else {
            (255 - delta).clamp(0, 255)
        };
        if alpha > 0 {
            has_visible = true;
            let (r, g, b) = if alpha == 255 {
                (br as u8, bg as u8, bb as u8)
            } else {
                (
                    ((br * 255) / alpha).min(255) as u8,
                    ((bg * 255) / alpha).min(255) as u8,
                    ((bb * 255) / alpha).min(255) as u8,
                )
            };
            rgba[i * 4] = r;
            rgba[i * 4 + 1] = g;
            rgba[i * 4 + 2] = b;
            rgba[i * 4 + 3] = alpha as u8;
        }
    }
    if !has_visible {
        return None;
    }

    let mut png_bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png_bytes, size as u32, size as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(&rgba).ok()?;
    }
    Some(png_bytes)
}

/// Embedded ptools application icon as 48x48 RGBA PNG.
pub fn brand_png() -> &'static [u8] {
    brand_cache()
        .get_or_init(|| unsafe {
            let icon = LoadImageW(
                GetModuleHandleW(null()),
                1usize as *const u16,
                IMAGE_ICON,
                48,
                48,
                LR_SHARED,
            ) as HICON;
            hicon_to_png(icon, 48).unwrap_or_default()
        })
        .as_slice()
}

fn shell_namespace_icon(path: &str, size: i32) -> Option<Vec<u8>> {
    if !path.starts_with("shell:AppsFolder\\") {
        return None;
    }
    let wide_path: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let initialized = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) >= 0;
        let result = (|| {
            let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(wide_path.as_ptr()), None).ok()?;
            let pidl = SHGetIDListFromObject(&item).ok()?;
            let mut info: SHFILEINFOW = zeroed();
            let ok = SHGetFileInfoW(
                pidl.cast(),
                0,
                &mut info,
                size_of::<SHFILEINFOW>() as u32,
                SHGFI_PIDL | SHGFI_ICON | SHGFI_LARGEICON,
            );
            CoTaskMemFree(Some(pidl.cast()));
            if ok == 0 || info.hIcon.is_null() {
                return None;
            }
            let png = hicon_to_png(info.hIcon, size);
            DestroyIcon(info.hIcon);
            png
        })();
        if initialized {
            CoUninitialize();
        }
        result
    }
}

fn shortcut_target(path: &str) -> Option<String> {
    if !path.to_ascii_lowercase().ends_with(".lnk") {
        return None;
    }
    let wide_path: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let initialized = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) >= 0;
        let result = (|| {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
            let file: IPersistFile = link.cast().ok()?;
            file.Load(PCWSTR(wide_path.as_ptr()), STGM(0)).ok()?;
            let mut target = vec![0u16; 32768];
            link.GetPath(&mut target, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32).ok()?;
            let end = target.iter().position(|c| *c == 0).unwrap_or(0);
            let value = String::from_utf16_lossy(&target[..end]);
            (!value.is_empty()).then_some(value)
        })();
        if initialized {
            CoUninitialize();
        }
        result
    }
}

/// Resolve and cache a local file/executable's Windows shell icon as a crisp 64x64 PNG.
/// Shortcut files are resolved to their target first so the WebView never receives
/// the Explorer shortcut-arrow overlay. `shell:AppsFolder\\...` paths are also
/// accepted for packaged/system applications such as Windows Terminal.
pub fn file_icon_png(raw_path: &str) -> Option<Vec<u8>> {
    let path = raw_path
        .strip_prefix("\\\\?\\")
        .filter(|value| {
            !value
                .get(..4)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("UNC\\"))
        })
        .unwrap_or(raw_path)
        .replace('/', "\\");
    if path.is_empty() || path.starts_with("\\\\") {
        return None;
    }
    let icon_source = shortcut_target(&path).unwrap_or_else(|| path.clone());
    let cache_key = format!("{path}\n{icon_source}");
    {
        let guard = cache().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(hit) = guard.get(&cache_key) {
            return hit.clone();
        }
    }
    let bytes = shell_namespace_icon(&icon_source, 64).or_else(|| unsafe {
        let init = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) >= 0;
        let mut info: SHFILEINFOW = zeroed();
        let ok = SHGetFileInfoW(
            wide(&icon_source).as_ptr(),
            0,
            &mut info,
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        );
        let result = if ok != 0 && !info.hIcon.is_null() {
            let png = hicon_to_png(info.hIcon, 64);
            DestroyIcon(info.hIcon);
            png
        } else {
            None
        };
        if init {
            CoUninitialize();
        }
        result
    });
    let mut guard = cache().lock().unwrap_or_else(|e| e.into_inner());
    if guard.len() >= MAX_CACHE {
        guard.clear();
    }
    guard.insert(cache_key, bytes.clone());
    bytes
}
