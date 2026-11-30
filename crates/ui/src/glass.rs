//! Alpha-aware GDI surfaces over the compositor's live Desktop Acrylic.
//! Text, icons and captured pixels retain their opacity; only UI materials transmit light.
use super::*;
use std::cell::{Cell, RefCell};

#[repr(C)]
struct Accent {
    state: i32,
    flags: i32,
    gradient: u32,
    animation: i32,
}
#[repr(C)]
struct CompositionData {
    attribute: i32,
    data: *mut std::ffi::c_void,
    size: usize,
}
unsafe fn enable_accent(hwnd: HWND) {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    type SetComposition = unsafe extern "system" fn(HWND, *mut CompositionData) -> i32;
    let module = GetModuleHandleW(wide("user32.dll").as_ptr());
    if let Some(address) = GetProcAddress(module, c"SetWindowCompositionAttribute".as_ptr().cast())
    {
        let set: SetComposition = std::mem::transmute(address);
        let mut accent = Accent {
            state: 4,
            flags: 2,
            gradient: 0xeaff_ffff,
            animation: 0,
        };
        let mut data = CompositionData {
            attribute: 19,
            data: (&mut accent as *mut Accent).cast(),
            size: size_of::<Accent>(),
        };
        if set(hwnd, &mut data) != 0 {
            let none = DWMSBT_NONE;
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE as u32,
                (&none as *const i32).cast(),
                4,
            );
        }
    }
}
const MATERIAL: &str = "ptools.acrylic";
struct Canvas {
    prepared: bool,
    dc: HDC,
    bits: *mut u32,
    width: i32,
    height: i32,
    alpha: Vec<u8>,
}
thread_local! { static NATIVE_PASS: Cell<Option<u32>> = const { Cell::new(None) }; }
thread_local! { static CANVASES: RefCell<Vec<Canvas>> = const { RefCell::new(Vec::new()) }; }

/// Enable the supported Windows 11 transient-window backdrop, with a solid fallback.
/// # Safety
/// `hwnd` must be a top-level window owned by this thread.
pub unsafe fn acrylic(hwnd: HWND) {
    if !GetPropW(hwnd, wide(MATERIAL).as_ptr()).is_null() {
        let m = MARGINS {
            cxLeftWidth: -1,
            cxRightWidth: -1,
            cyTopHeight: -1,
            cyBottomHeight: -1,
        };
        DwmExtendFrameIntoClientArea(hwnd, &m);
        return;
    }
    let light = 0u32;
    DwmSetWindowAttribute(
        hwnd,
        DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
        (&light as *const u32).cast(),
        4,
    );
    let kind = DWMSBT_TRANSIENTWINDOW;
    if DwmSetWindowAttribute(
        hwnd,
        DWMWA_SYSTEMBACKDROP_TYPE as u32,
        (&kind as *const i32).cast(),
        4,
    ) >= 0
    {
        // SDK constant 39: documented from Windows 11 build 26100. Older systems
        // keep the established solid renderer rather than displaying premultiplied gray.
        let alpha = 1i32;
        if DwmSetWindowAttribute(hwnd, 39, (&alpha as *const i32).cast(), 4) < 0 {
            return;
        }
        let margins = MARGINS {
            cxLeftWidth: -1,
            cxRightWidth: -1,
            cyTopHeight: -1,
            cyBottomHeight: -1,
        };
        DwmExtendFrameIntoClientArea(hwnd, &margins);
        // A system backdrop can resolve to an opaque inactive material for a
        // frameless tool window. Use the compositor accent to retain live blur
        // and the reference's white tint on these transient surfaces.
        enable_accent(hwnd);
        SetPropW(hwnd, wide(MATERIAL).as_ptr(), 1usize as HANDLE);
    }
}

/// Preserve native edit, selection, caret and list rendering on the alpha bitmap.
/// # Safety
/// The child control is owned by this thread.
pub unsafe fn native_control(hwnd: HWND) {
    SetWindowSubclass(hwnd, Some(native_proc), 0x4e5603, 0);
}
unsafe extern "system" fn native_proc(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    if msg == WM_ERASEBKGND
        && !GetPropW(GetAncestor(hwnd, GA_ROOT), wide(MATERIAL).as_ptr()).is_null()
    {
        // WM_PAINT replaces the complete control through its alpha buffer.
        // Native erasure here would expose an intermediate white rectangle.
        return 1;
    }
    if matches!(msg, WM_PAINT | WM_PRINTCLIENT)
        && !GetPropW(GetAncestor(hwnd, GA_ROOT), wide(MATERIAL).as_ptr()).is_null()
    {
        let mut ps = PAINTSTRUCT::default();
        let target = if msg == WM_PAINT {
            BeginPaint(hwnd, &mut ps)
        } else {
            w as HDC
        };
        let glass = GlassPaint::new(hwnd, target);
        let dc = glass.dc();
        if dc == target {
            DefSubclassProc(
                hwnd,
                WM_PRINTCLIENT,
                dc as usize,
                (PRF_CLIENT | PRF_ERASEBKGND) as isize,
            );
            if msg == WM_PAINT {
                EndPaint(hwnd, &ps);
            }
            return 0;
        }
        let mut r = RECT::default();
        GetClientRect(hwnd, &mut r);
        let parent = GetParent(hwnd);
        let color_message = if super::class(hwnd).eq_ignore_ascii_case("listbox") {
            WM_CTLCOLORLISTBOX
        } else {
            WM_CTLCOLOREDIT
        };
        SendMessageW(parent, color_message, dc as usize, hwnd as isize);
        let base = GetBkColor(dc);
        let font = SendMessageW(hwnd, WM_GETFONT, 0, 0) as HFONT;
        if !font.is_null() {
            SelectObject(dc, font);
        }
        let mut dark = Vec::new();
        for color in [rgb(0, 0, 0), BACKGROUND] {
            NATIVE_PASS.set(Some(color));
            let brush = CreateSolidBrush(color);
            FillRect(dc, &r, brush);
            DeleteObject(brush);
            DefSubclassProc(
                hwnd,
                WM_PRINTCLIENT,
                dc as usize,
                (PRF_CLIENT | PRF_ERASEBKGND) as isize,
            );
            GdiFlush();
            if color == 0 {
                CANVASES.with_borrow(|v| {
                    if let Some(c) = v.last() {
                        dark = std::slice::from_raw_parts(c.bits, (c.width * c.height) as usize)
                            .to_vec();
                    }
                });
            }
        }
        NATIVE_PASS.set(None);
        CANVASES.with_borrow_mut(|v| {
            let Some(c) = v.last_mut() else {
                return;
            };
            let base_alpha = material_alpha(base) as u32;
            for (i, black) in dark.into_iter().enumerate() {
                let white = *c.bits.add(i);
                let delta = [0, 8, 16]
                    .into_iter()
                    .map(|shift| ((white >> shift) & 255).saturating_sub((black >> shift) & 255))
                    .max()
                    .unwrap_or(255);
                let coverage = 255 - delta;
                let a = coverage + base_alpha * delta / 255;
                let mut pixel = a << 24;
                for (shift, base_shift) in [(0, 16), (8, 8), (16, 0)] {
                    let premultiplied = ((black >> shift) & 255)
                        + ((base >> base_shift) & 255) * base_alpha * delta / (255 * 255);
                    pixel |= premultiplied.min(a) << shift;
                }
                *c.bits.add(i) = pixel;
            }
            c.prepared = true;
        });
        glass.finish();
        if msg == WM_PAINT {
            EndPaint(hwnd, &ps);
        }
        return 0;
    }
    if msg == WM_NCDESTROY {
        RemoveWindowSubclass(hwnd, Some(native_proc), id);
    }
    DefSubclassProc(hwnd, msg, w, l)
}

/// An owned 32-bit paint buffer. It preserves the alpha of each material layer.
pub struct GlassPaint {
    target: HDC,
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    commit: RECT,
}
impl GlassPaint {
    /// # Safety
    /// The target DC and window must remain valid until `finish`.
    pub unsafe fn new(hwnd: HWND, target: HDC) -> Self {
        let mut r = RECT::default();
        GetClientRect(hwnd, &mut r);
        let mut result = Self {
            target,
            dc: target,
            bitmap: null_mut(),
            old: null_mut(),
            commit: r,
        };
        let root = GetAncestor(hwnd, GA_ROOT);
        if GetPropW(root, wide(MATERIAL).as_ptr()).is_null() || r.right <= 0 || r.bottom <= 0 {
            return result;
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: r.right,
                biHeight: -r.bottom,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..zeroed()
            },
            ..zeroed()
        };
        let mut bits = null_mut();
        let bitmap = CreateDIBSection(target, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        let dc = CreateCompatibleDC(target);
        if bitmap.is_null() || dc.is_null() {
            if !bitmap.is_null() {
                DeleteObject(bitmap);
            }
            if !dc.is_null() {
                DeleteDC(dc);
            }
            return result;
        }
        let old = SelectObject(dc, bitmap);
        std::ptr::write_bytes(bits, 0, r.right as usize * r.bottom as usize * 4);
        CANVASES.with_borrow_mut(|v| {
            v.push(Canvas {
                prepared: false,
                dc,
                bits: bits.cast(),
                width: r.right,
                height: r.bottom,
                alpha: vec![0; (r.right * r.bottom) as usize],
            })
        });
        result.dc = dc;
        result.bitmap = bitmap;
        result.old = old;
        result
    }
    /// Restrict a menu-row commit to the rectangle supplied by WM_DRAWITEM.
    /// # Safety
    /// The rectangle is in client coordinates of this paint buffer.
    pub unsafe fn region(hwnd: HWND, target: HDC, rect: RECT) -> Self {
        if CANVASES.with_borrow(|surfaces| surfaces.iter().any(|surface| surface.dc == target)) {
            return Self {
                target,
                dc: target,
                bitmap: null_mut(),
                old: null_mut(),
                commit: rect,
            };
        }
        let mut paint = Self::new(hwnd, target);
        paint.commit = rect;
        paint
    }
    pub fn dc(&self) -> HDC {
        self.dc
    }
    /// # Safety
    /// Called once after painting, before releasing the target DC.
    pub unsafe fn finish(self) {
        drop(self);
    }
}
impl Drop for GlassPaint {
    fn drop(&mut self) {
        unsafe {
            if self.bitmap.is_null() {
                return;
            }
            GdiFlush();
            let canvas = CANVASES.with_borrow_mut(|v| v.pop().expect("balanced glass paint"));
            debug_assert_eq!(canvas.dc, self.dc);
            if !canvas.prepared {
                for (i, a) in canvas.alpha.into_iter().enumerate() {
                    let p = canvas.bits.add(i);
                    let rgb = *p;
                    let a = if a == 0 && rgb & 0x00ff_ffff != 0 {
                        255
                    } else {
                        a
                    } as u32;
                    let b = (rgb & 255) * a / 255;
                    let g = ((rgb >> 8) & 255) * a / 255;
                    let r = ((rgb >> 16) & 255) * a / 255;
                    *p = b | g << 8 | r << 16 | a << 24;
                }
            }
            BitBlt(
                self.target,
                self.commit.left,
                self.commit.top,
                self.commit.right - self.commit.left,
                self.commit.bottom - self.commit.top,
                self.dc,
                self.commit.left,
                self.commit.top,
                SRCCOPY,
            );
            SelectObject(self.dc, self.old);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

unsafe fn alpha_rect(dc: HDC, r: RECT, mut f: impl FnMut(i32, i32, &mut u8)) {
    CANVASES.with_borrow_mut(|v| {
        let Some(c) = v.iter_mut().rev().find(|c| c.dc == dc) else {
            return;
        };
        for y in r.top.max(0)..r.bottom.min(c.height) {
            for x in r.left.max(0)..r.right.min(c.width) {
                f(x, y, &mut c.alpha[(y * c.width + x) as usize]);
            }
        }
    });
}
fn material_alpha(color: u32) -> u8 {
    if color == BACKGROUND {
        238
    } else if color == SURFACE {
        246
    } else if color & 255 >= 242 && (color >> 8) & 255 >= 242 && (color >> 16) & 255 >= 242 {
        242
    } else {
        255
    }
}
/// Native controls supply the requested black/white background during alpha recovery.
/// # Safety
/// The DC and fallback brush are live.
pub unsafe fn material_brush(dc: HDC, fallback: HBRUSH) -> HBRUSH {
    if let Some(color) = NATIVE_PASS.get() {
        SetBkColor(dc, color);
        SetBkMode(dc, TRANSPARENT as i32);
        return GetStockObject(if color == 0 { BLACK_BRUSH } else { WHITE_BRUSH }) as HBRUSH;
    }
    fallback
}
pub(super) fn native_fill(color: u32) -> u32 {
    if color == BACKGROUND || color == SURFACE {
        NATIVE_PASS.get().unwrap_or(color)
    } else {
        color
    }
}
pub(super) unsafe fn surface(dc: HDC, r: RECT, radius: i32, color: u32, border: Option<u32>) {
    let a = material_alpha(color);
    alpha_rect(dc, r, |x, y, p| {
        let dx = (r.left + radius - x).max(x - (r.right - radius - 1)).max(0);
        let dy = (r.top + radius - y).max(y - (r.bottom - radius - 1)).max(0);
        if radius == 0 || dx * dx + dy * dy <= radius * radius {
            let edge = border.is_some()
                && (x == r.left
                    || x == r.right - 1
                    || y == r.top
                    || y == r.bottom - 1
                    || radius > 0 && dx * dx + dy * dy >= (radius - 1) * (radius - 1));
            *p = if edge { 255 } else { a };
        }
    });
}
pub(super) unsafe fn outline_alpha(dc: HDC, r: RECT, radius: i32) {
    alpha_rect(dc, r, |x, y, alpha| {
        let dx = (r.left + radius - x).max(x - (r.right - radius - 1)).max(0);
        let dy = (r.top + radius - y).max(y - (r.bottom - radius - 1)).max(0);
        let distance = dx * dx + dy * dy;
        if (radius == 0 || distance <= radius * radius)
            && (x == r.left
                || x == r.right - 1
                || y == r.top
                || y == r.bottom - 1
                || radius > 0 && distance >= (radius - 1) * (radius - 1))
        {
            *alpha = 255;
        }
    });
}
/// Keep captured image pixels opaque inside a material window.
/// # Safety
/// `dc` must be live.
pub unsafe fn opaque(dc: HDC, r: RECT) {
    alpha_rect(dc, r, |_, _, a| *a = 255);
}

fn text_pixel(background: u32, alpha: u8, ink: u32, coverage: u32) -> (u32, u8) {
    let remaining = alpha as u32 * (255 - coverage);
    let total = coverage * 255 + remaining;
    if total == 0 {
        return (background, alpha);
    }
    let mut color = 0;
    for shift in [0, 8, 16] {
        let channel = (((ink >> shift) & 255) * coverage * 255
            + ((background >> shift) & 255) * remaining
            + total / 2)
            / total;
        color |= channel << shift;
    }
    (color, ((total + 127) / 255) as u8)
}

/// Preserve grayscale glyph coverage independently of the translucent backing.
/// Opaque antialiased edges would bake a pale material-colored fringe into text.
pub(super) unsafe fn text(
    dc: HDC,
    value: *const u16,
    length: i32,
    rect: *mut RECT,
    flags: u32,
) -> i32 {
    if flags & DT_CALCRECT != 0 || NATIVE_PASS.get().is_some() {
        return DrawTextW(dc, value, length, rect, flags);
    }
    CANVASES.with_borrow_mut(|canvases| {
        let Some(canvas) = canvases.iter_mut().rev().find(|c| c.dc == dc) else {
            return DrawTextW(dc, value, length, rect, flags);
        };
        let mut clip = *rect;
        let mut current_clip = RECT::default();
        GetClipBox(dc, &mut current_clip);
        clip.left = clip.left.max(0).max(current_clip.left);
        clip.top = clip.top.max(0).max(current_clip.top);
        clip.right = clip.right.min(canvas.width).min(current_clip.right);
        clip.bottom = clip.bottom.min(canvas.height).min(current_clip.bottom);
        let width = clip.right - clip.left;
        let height = clip.bottom - clip.top;
        if width <= 0 || height <= 0 {
            return 0;
        }
        // Solid primary buttons and keycaps need no alpha recovery. Rendering
        // on their actual color also preserves GDI's white-on-blue contrast.
        if (clip.top..clip.bottom).all(|y| {
            (clip.left..clip.right).all(|x| canvas.alpha[(y * canvas.width + x) as usize] == 255)
        }) {
            return DrawTextW(dc, value, length, rect, flags);
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..zeroed()
            },
            ..zeroed()
        };
        let mask_dc = CreateCompatibleDC(dc);
        let mut mask_bits = null_mut();
        let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut mask_bits, null_mut(), 0);
        if mask_dc.is_null() || bitmap.is_null() {
            if !bitmap.is_null() {
                DeleteObject(bitmap);
            }
            if !mask_dc.is_null() {
                DeleteDC(mask_dc);
            }
            return DrawTextW(dc, value, length, rect, flags);
        }
        let old_bitmap = SelectObject(mask_dc, bitmap);
        SelectObject(mask_dc, GetCurrentObject(dc, OBJ_FONT as u32));
        SetBkMode(mask_dc, TRANSPARENT as i32);
        SetTextColor(mask_dc, BACKGROUND);
        std::ptr::write_bytes(mask_bits, 0, (width * height) as usize * 4);
        let mut layout = *rect;
        OffsetRect(&mut layout, -clip.left, -clip.top);
        let result = DrawTextW(mask_dc, value, length, &mut layout, flags);
        GdiFlush();
        let color = GetTextColor(dc);
        let ink = (color & 255) << 16 | color & 0xff00 | (color >> 16) & 255;
        let mask = std::slice::from_raw_parts(mask_bits.cast::<u32>(), (width * height) as usize);
        for y in 0..height {
            for x in 0..width {
                let coverage = mask[(y * width + x) as usize] & 255;
                if coverage == 0 {
                    continue;
                }
                let i = ((y + clip.top) * canvas.width + x + clip.left) as usize;
                let (pixel, alpha) =
                    text_pixel(*canvas.bits.add(i), canvas.alpha[i], ink, coverage);
                *canvas.bits.add(i) = pixel;
                canvas.alpha[i] = alpha;
            }
        }
        SelectObject(mask_dc, old_bitmap);
        DeleteObject(bitmap);
        DeleteDC(mask_dc);
        result
    })
}

/// Records only pixels changed by a GDI foreground primitive, keeping its ink opaque.
pub struct Ink {
    dc: HDC,
    pixels: Vec<(usize, u32)>,
}
impl Ink {
    /// # Safety
    /// `dc` and its active paint buffer must outlive this guard.
    pub unsafe fn new(dc: HDC, r: RECT) -> Self {
        let mut pixels = Vec::new();
        CANVASES.with_borrow(|v| {
            if let Some(c) = v.iter().rev().find(|c| c.dc == dc) {
                GdiFlush();
                for y in r.top.max(0)..r.bottom.min(c.height) {
                    for x in r.left.max(0)..r.right.min(c.width) {
                        let i = (y * c.width + x) as usize;
                        pixels.push((i, *c.bits.add(i) & 0x00ff_ffff));
                    }
                }
            }
        });
        Self { dc, pixels }
    }
}
impl Drop for Ink {
    fn drop(&mut self) {
        if self.pixels.is_empty() {
            return;
        }
        unsafe {
            GdiFlush();
            CANVASES.with_borrow_mut(|v| {
                if let Some(c) = v.iter_mut().rev().find(|c| c.dc == self.dc) {
                    for &(i, before) in &self.pixels {
                        if *c.bits.add(i) & 0x00ff_ffff != before {
                            c.alpha[i] = 255;
                        }
                    }
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn outline_preserves_translucent_interior_and_rounded_corners() {
        let dc = null_mut();
        CANVASES.with_borrow_mut(|v| {
            v.push(Canvas {
                prepared: false,
                dc,
                bits: null_mut(),
                width: 40,
                height: 30,
                alpha: vec![112; 40 * 30],
            })
        });
        unsafe {
            outline_alpha(
                dc,
                RECT {
                    left: 0,
                    top: 0,
                    right: 40,
                    bottom: 30,
                },
                8,
            );
        }
        let canvas = CANVASES.with_borrow_mut(|v| v.pop().unwrap());
        assert_eq!(canvas.alpha[15 * 40 + 20], 112);
        assert_eq!(canvas.alpha[0], 112);
        assert_eq!(canvas.alpha[20], 255);
        assert_eq!(canvas.alpha[15 * 40], 255);
    }
    #[test]
    fn glyph_edges_keep_coverage_instead_of_baking_in_opaque_material() {
        let (color, alpha) = text_pixel(0x00ffffff, 112, 0, 128);
        assert_eq!(alpha, 184);
        assert!(((color & 255) * alpha as u32 / 255).abs_diff(56) <= 1);
        assert!(alpha < 255);
    }
    #[test]
    fn text_compositing_preserves_empty_pixels_solid_ink_and_opaque_buttons() {
        assert_eq!(text_pixel(0x123456, 112, 0, 0), (0x123456, 112));
        assert_eq!(text_pixel(0xffffff, 112, 0x123456, 255), (0x123456, 255));
        assert_eq!(text_pixel(0xffffff, 255, 0, 128), (0x7f7f7f, 255));
        assert_eq!(text_pixel(0, 0, 0x123456, 128), (0x123456, 128));
    }

    #[test]
    fn real_chinese_and_latin_glyph_edges_keep_grayscale_alpha() {
        unsafe {
            let width = 400;
            let height = 52;
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    ..zeroed()
                },
                ..zeroed()
            };
            let dc = CreateCompatibleDC(null_mut());
            let mut raw = null_mut();
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut raw, null_mut(), 0);
            assert!(!dc.is_null() && !bitmap.is_null());
            let previous = SelectObject(dc, bitmap);
            let bits = raw.cast::<u32>();
            for i in 0..(width * height) as usize {
                *bits.add(i) = 0xffffff;
            }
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
                wide(sans()).as_ptr(),
            );
            let old_font = SelectObject(dc, font);
            SetTextColor(dc, 0);
            CANVASES.with_borrow_mut(|v| {
                v.push(Canvas {
                    prepared: false,
                    dc,
                    bits,
                    width,
                    height,
                    alpha: vec![112; (width * height) as usize],
                })
            });
            let mut rect = RECT {
                left: 5,
                top: 5,
                right: width - 5,
                bottom: height - 5,
            };
            text(
                dc,
                wide("计算历史 Ctrl+Enter 128.06").as_ptr(),
                -1,
                &mut rect,
                DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            );
            let canvas = CANVASES.with_borrow_mut(|v| v.pop().unwrap());
            let mut edges = 0;
            let mut cores = 0;
            for (i, alpha) in canvas.alpha.into_iter().enumerate() {
                let color = *bits.add(i);
                assert_eq!(color & 255, (color >> 8) & 255, "colored text fringe");
                assert_eq!(color & 255, (color >> 16) & 255, "colored text fringe");
                if alpha > 112 && alpha < 255 {
                    edges += 1;
                }
                if alpha == 255 && color & 0xffffff == 0 {
                    cores += 1;
                }
            }
            SelectObject(dc, old_font);
            DeleteObject(font);
            SelectObject(dc, previous);
            DeleteObject(bitmap);
            DeleteDC(dc);
            assert!(edges > 50, "grayscale edges must retain partial coverage");
            assert!(cores > 50, "text must retain solid readable stroke cores");
        }
    }
}
