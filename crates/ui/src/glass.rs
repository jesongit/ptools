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
            gradient: 0x99ff_ffff,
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
    if msg == WM_PAINT && !GetPropW(GetAncestor(hwnd, GA_ROOT), wide(MATERIAL).as_ptr()).is_null() {
        let mut ps = PAINTSTRUCT::default();
        let target = BeginPaint(hwnd, &mut ps);
        let glass = GlassPaint::new(hwnd, target);
        let dc = glass.dc();
        if dc == target {
            DefSubclassProc(
                hwnd,
                WM_PRINTCLIENT,
                dc as usize,
                (PRF_CLIENT | PRF_ERASEBKGND) as isize,
            );
            EndPaint(hwnd, &ps);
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
        EndPaint(hwnd, &ps);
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
        112
    } else if color == SURFACE {
        196
    } else if color & 255 >= 245 && (color >> 8) & 255 >= 245 && (color >> 16) & 255 >= 245 {
        186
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
/// Keep captured image pixels opaque inside a material window.
/// # Safety
/// `dc` must be live.
pub unsafe fn opaque(dc: HDC, r: RECT) {
    alpha_rect(dc, r, |_, _, a| *a = 255);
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
