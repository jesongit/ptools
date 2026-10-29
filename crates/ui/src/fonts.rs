//! Reference typefaces are embedded and registered privately, without installing system fonts.
use std::sync::OnceLock;
use windows_sys::Win32::Graphics::Gdi::{ANTIALIASED_QUALITY, AddFontMemResourceEx};

// ClearType has three independent coverages per pixel. A glass bitmap has only
// one alpha channel: use grayscale coverage before the compositor blends it.
pub const TEXT_QUALITY: u32 = ANTIALIASED_QUALITY as u32;
pub const BODY_SIZE: i32 = 14;
pub const CAPTION_SIZE: i32 = 12;
pub const ACTION_SIZE: i32 = 13;
pub const CODE_SIZE: i32 = 13;
pub const KEY_SIZE: i32 = 12;

fn load() {
    static LOADED: OnceLock<()> = OnceLock::new();
    LOADED.get_or_init(|| unsafe {
        for bytes in [
            include_bytes!("../assets/fonts/PlusJakartaSans.ttf").as_slice(),
            include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf").as_slice(),
        ] {
            let mut count = 0;
            // The embedded bytes and registered resources live for the process lifetime.
            AddFontMemResourceEx(
                bytes.as_ptr().cast(),
                bytes.len() as u32,
                std::ptr::null(),
                &raw mut count,
            );
        }
    });
}
pub fn sans() -> &'static str {
    load();
    "Microsoft YaHei UI"
}
pub fn latin() -> &'static str {
    load();
    "Plus Jakarta Sans"
}
pub fn mono() -> &'static str {
    load();
    "JetBrains Mono"
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Graphics::Gdi::*;
    #[test]
    fn embedded_faces_resolve_without_installing_system_fonts() {
        unsafe {
            let dc = CreateCompatibleDC(std::ptr::null_mut());
            for face in [sans(), latin(), mono()] {
                let name: Vec<_> = face.encode_utf16().chain(Some(0)).collect();
                let font = CreateFontW(
                    -24,
                    0,
                    0,
                    0,
                    400,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET as u32,
                    0,
                    0,
                    TEXT_QUALITY,
                    0,
                    name.as_ptr(),
                );
                let old = SelectObject(dc, font);
                let mut actual = [0u16; 64];
                let n = GetTextFaceW(dc, actual.len() as i32, actual.as_mut_ptr());
                let actual = String::from_utf16_lossy(&actual[..n.saturating_sub(1) as usize]);
                assert_eq!(actual, face, "font mapper substituted a different face");
                if face == sans() {
                    let chinese: Vec<u16> = "计算历史截图快捷键".encode_utf16().collect();
                    let mut glyphs = vec![0; chinese.len()];
                    assert_ne!(
                        GetGlyphIndicesW(
                            dc,
                            chinese.as_ptr(),
                            chinese.len() as i32,
                            glyphs.as_mut_ptr(),
                            GGI_MARK_NONEXISTING_GLYPHS
                        ),
                        u32::MAX
                    );
                    assert!(
                        glyphs.iter().all(|&g| g != 0xffff),
                        "Chinese UI must not fall back to a different family"
                    );
                }
                SelectObject(dc, old);
                DeleteObject(font);
            }
            DeleteDC(dc);
        }
    }
}
