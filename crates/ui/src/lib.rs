//! Shared light native theme for ptools.
#![allow(unsafe_op_in_unsafe_fn)]

mod fonts;
pub use fonts::{
    ACTION_SIZE, BODY_SIZE, CAPTION_SIZE, CODE_SIZE, KEY_SIZE, TEXT_QUALITY, latin, mono, sans,
};
mod glass;
pub use glass::{GlassPaint, Ink, acrylic, material_brush, native_control, opaque};

use std::{
    mem::{size_of, zeroed},
    ptr::{null, null_mut},
    sync::OnceLock,
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::{Dwm::*, Gdi::*},
    UI::{Controls::*, HiDpi::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
};

pub const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    r as u32 | (g as u32) << 8 | (b as u32) << 16
}
pub const BACKGROUND: u32 = rgb(255, 255, 255);
pub const SURFACE: u32 = rgb(246, 247, 249);
pub const RAISED: u32 = rgb(238, 240, 245);
pub const BORDER: u32 = rgb(229, 232, 239);
pub const WINDOW_BORDER: u32 = rgb(208, 214, 224);
pub const TEXT: u32 = rgb(24, 28, 36);
pub const MUTED: u32 = rgb(92, 101, 115);
pub const DISABLED: u32 = rgb(148, 157, 170);
pub const ACCENT: u32 = rgb(51, 112, 255);
pub const ACCENT_HOVER: u32 = rgb(36, 91, 219);
pub const SELECTION: u32 = rgb(238, 244, 255);
pub const SUCCESS: u32 = rgb(0, 180, 42);
pub const DANGER: u32 = rgb(245, 63, 63);
pub const ICON_LABEL_PRIMARY: usize = 7;
pub const ICON_LABEL_SECONDARY: usize = 8;
pub const ICON_ACTION: usize = 6;
pub const TINTED_ACTION: usize = 5;
pub const ACTION_BUTTON: usize = 3;
pub const ICON_BUTTON: usize = 4;
pub const SECONDARY_BUTTON: usize = 0;
pub const PRIMARY_BUTTON: usize = 1;
pub const DANGER_BUTTON: usize = 2;
pub const DANGER_ACTION: usize = 9;
/// A persistent selection within a mutually exclusive native button group.
pub const SELECTED_BUTTON: usize = 10;
const THEME_SUBCLASS: usize = 0x4e5602;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}
// Three shared immutable brushes are deliberately retained for the process lifetime.
fn brushes() -> &'static [usize; 3] {
    static BRUSHES: OnceLock<[usize; 3]> = OnceLock::new();
    BRUSHES.get_or_init(|| unsafe {
        [
            CreateSolidBrush(BACKGROUND) as usize,
            CreateSolidBrush(SURFACE) as usize,
            CreateSolidBrush(SELECTION) as usize,
        ]
    })
}
pub fn background_brush() -> HBRUSH {
    brushes()[0] as HBRUSH
}
pub fn surface_brush() -> HBRUSH {
    brushes()[1] as HBRUSH
}
pub fn selection_brush() -> HBRUSH {
    brushes()[2] as HBRUSH
}

/// # Safety
/// `dc` must be a live device context on this thread.
pub unsafe fn fill(dc: HDC, rect: &RECT, color: u32) {
    let brush = CreateSolidBrush(glass::native_fill(color));
    FillRect(dc, rect, brush);
    DeleteObject(brush);
    glass::surface(dc, *rect, 0, color, None);
}
/// # Safety
/// `dc` must be a live device context on this thread.
pub unsafe fn frame(dc: HDC, rect: &RECT, color: u32) {
    let brush = CreateSolidBrush(color);
    FrameRect(dc, rect, brush);
    DeleteObject(brush);
}
/// Rounded solid surface used by native floating components.
/// # Safety
/// `dc` must be a live device context.
pub unsafe fn rounded(dc: HDC, rect: RECT, radius: i32, color: u32, border: Option<u32>) {
    let b = CreateSolidBrush(color);
    let p = CreatePen(PS_SOLID, 1, border.unwrap_or(color));
    let ob = SelectObject(dc, b);
    let op = SelectObject(dc, p);
    RoundRect(
        dc,
        rect.left,
        rect.top,
        rect.right,
        rect.bottom,
        radius * 2,
        radius * 2,
    );
    SelectObject(dc, op);
    SelectObject(dc, ob);
    DeleteObject(p);
    DeleteObject(b);
    glass::surface(dc, rect, radius, color, border);
}
/// Draw an opaque one-pixel outer edge without making the material inside opaque.
/// # Safety
/// `dc` is live and `rect` uses client coordinates.
pub unsafe fn window_outline(dc: HDC, rect: RECT, radius: i32) {
    let saved = SaveDC(dc);
    let pen = CreatePen(PS_SOLID, 1, WINDOW_BORDER);
    SelectObject(dc, pen);
    SelectObject(dc, GetStockObject(NULL_BRUSH));
    RoundRect(
        dc,
        rect.left,
        rect.top,
        rect.right,
        rect.bottom,
        radius * 2,
        radius * 2,
    );
    RestoreDC(dc, saved);
    DeleteObject(pen);
    glass::outline_alpha(dc, rect, radius);
}

/// A non-layered tool window whose Acrylic, antialiased corners and border share
/// the compositor's geometry. Child controls continue using `floating` regions.
/// # Safety
/// `hwnd` is a top-level window owned by this thread.
pub unsafe fn framed_floating(hwnd: HWND, radius: i32) -> bool {
    let key = wide("ptools.native-frame");
    if !GetPropW(hwnd, key.as_ptr()).is_null() {
        return true;
    }
    acrylic(hwnd);
    let corner = DWMWCP_ROUND;
    if GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_LAYERED as isize == 0
        && DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            (&corner as *const i32).cast(),
            4,
        ) >= 0
    {
        SetWindowRgn(hwnd, null_mut(), 1);
        let border = WINDOW_BORDER;
        DwmSetWindowAttribute(hwnd, 34, (&border as *const u32).cast(), 4);
        SetPropW(hwnd, key.as_ptr(), 1usize as HANDLE);
        SetWindowPos(
            hwnd,
            null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
        true
    } else {
        floating(hwnd, radius);
        false
    }
}

/// # Safety
/// `hwnd` is live on this thread.
pub unsafe fn has_native_frame(hwnd: HWND) -> bool {
    !GetPropW(hwnd, wide("ptools.native-frame").as_ptr()).is_null()
}

/// Clip a frameless floating surface to its design radius (physical pixels).
/// # Safety
/// `hwnd` must be owned by this thread.
pub unsafe fn floating(hwnd: HWND, radius: i32) {
    if GetAncestor(hwnd, GA_ROOT) == hwnd
        && GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_LAYERED as isize == 0
    {
        acrylic(hwnd);
    }
    if matches!(class(hwnd).as_str(), "#32768" | "ptools.capture.long-panel") {
        // Let DWM clip the backdrop itself. A USER window region clips GDI
        // content but does not clip the compositor's Acrylic plate.
        let corner = DWMWCP_ROUND;
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            (&corner as *const i32).cast(),
            4,
        );
        if class(hwnd) == "ptools.capture.long-panel" {
            // The painted hairline already matches the capture toolbar. Avoid
            // adding a second, darker native frame around this small surface.
            let border = 0xffff_fffeu32; // DWMWA_COLOR_NONE
            DwmSetWindowAttribute(hwnd, 34, (&border as *const u32).cast(), 4);
        }
        SetWindowRgn(hwnd, null_mut(), 1);
        return;
    }
    let mut r = RECT::default();
    GetWindowRect(hwnd, &mut r);
    r.right -= r.left;
    r.bottom -= r.top;
    let region = CreateRoundRectRgn(0, 0, r.right + 1, r.bottom + 1, radius * 2, radius * 2);
    if SetWindowRgn(hwnd, region, 1) == 0 {
        DeleteObject(region);
    }
}
/// A small coherent outline icon set, drawn as vectors rather than text glyphs.
/// # Safety
/// `dc` must be live. `kind`: search, copy, terminal, more, close, history,
/// shield, folder, external, keyboard, pin, refresh, clear, app, settings, plugins, power.
pub unsafe fn icon(dc: HDC, r: RECT, kind: &str, color: u32) {
    let _ink = Ink::new(dc, r);
    let saved = SaveDC(dc);
    let n = (r.right - r.left).min(r.bottom - r.top);
    let x = r.left + (r.right - r.left - n) / 2;
    let y = r.top + (r.bottom - r.top - n) / 2;
    let pt = |a: i32, b: i32| POINT {
        x: x + a * n / 24,
        y: y + b * n / 24,
    };
    let pen = CreatePen(PS_SOLID, (n / 12).max(1), color);
    SelectObject(dc, pen);
    SelectObject(dc, GetStockObject(NULL_BRUSH));
    let line = |points: &[(i32, i32)]| {
        let ps: Vec<_> = points.iter().map(|&(a, b)| pt(a, b)).collect();
        Polyline(dc, ps.as_ptr(), ps.len() as i32);
    };
    let box_at = |a, b, c, d| {
        let a = pt(a, b);
        let b = pt(c, d);
        Rectangle(dc, a.x, a.y, b.x, b.y);
    };
    match kind {
        "search" => {
            let a = pt(3, 3);
            let b = pt(16, 16);
            Ellipse(dc, a.x, a.y, b.x, b.y);
            line(&[(14, 14), (21, 21)]);
        }
        "copy" => {
            box_at(8, 3, 20, 17);
            line(&[(5, 7), (3, 7), (3, 21), (15, 21), (15, 19)]);
        }
        "terminal" => {
            box_at(2, 4, 22, 20);
            line(&[(6, 8), (10, 12), (6, 16)]);
            line(&[(13, 16), (18, 16)]);
        }
        "capture" => {
            box_at(3, 5, 21, 19);
            line(&[(7, 3), (7, 7)]);
            line(&[(17, 3), (17, 7)]);
            line(&[(7, 21), (7, 17)]);
            line(&[(17, 21), (17, 17)]);
        }
        "record" => {
            Ellipse(dc, pt(5, 5).x, pt(5, 5).y, pt(19, 19).x, pt(19, 19).y);
            SelectObject(dc, GetStockObject(DC_BRUSH));
            SetDCBrushColor(dc, color);
            let dot = pt(12, 12);
            Ellipse(dc, dot.x - n / 8, dot.y - n / 8, dot.x + n / 8, dot.y + n / 8);
        }
        "close" => {
            line(&[(6, 6), (18, 18)]);
            line(&[(18, 6), (6, 18)]);
        }
        "more" => {
            SelectObject(dc, GetStockObject(DC_BRUSH));
            SetDCBrushColor(dc, color);
            for a in [5, 12, 19] {
                let a = pt(a, 12);
                Ellipse(dc, a.x - 1, a.y - 1, a.x + 2, a.y + 2);
            }
        }
        "history" | "refresh" => {
            let points: Vec<_> = (0..20)
                .map(|i| {
                    let angle = (-110.0 + i as f64 * 16.0).to_radians();
                    pt(
                        12 + (8.0 * angle.cos()).round() as i32,
                        12 + (8.0 * angle.sin()).round() as i32,
                    )
                })
                .collect();
            Polyline(dc, points.as_ptr(), points.len() as i32);
            line(&[(3, 4), (3, 10), (9, 10)]);
            if kind == "history" {
                line(&[(12, 8), (12, 13), (16, 15)]);
            }
        }
        "shield" => {
            line(&[
                (12, 2),
                (21, 6),
                (20, 15),
                (12, 22),
                (4, 15),
                (3, 6),
                (12, 2),
            ]);
        }
        "folder" => {
            line(&[(2, 6), (9, 6), (12, 9), (22, 9), (20, 20), (2, 20), (2, 6)]);
        }
        "edit" => {
            line(&[(4, 16), (15, 4), (20, 9), (9, 20), (3, 21), (4, 16)]);
            line(&[(13, 6), (18, 11)]);
        }
        "opacity" => {
            line(&[
                (12, 2),
                (20, 14),
                (20, 18),
                (16, 22),
                (8, 22),
                (4, 18),
                (4, 14),
                (12, 2),
            ]);
            line(&[(12, 8), (12, 19)]);
        }
        "download" => {
            line(&[(12, 3), (12, 16)]);
            line(&[(7, 11), (12, 16), (17, 11)]);
            line(&[(3, 17), (3, 21), (21, 21), (21, 17)]);
        }
        "play" => line(&[(7, 3), (21, 12), (7, 21), (7, 3)]),
        "pause" => {
            line(&[(8, 4), (8, 20)]);
            line(&[(16, 4), (16, 20)]);
        }
        "speaker" => {
            line(&[(3, 9), (7, 9), (13, 4), (13, 20), (7, 15), (3, 15), (3, 9)]);
            line(&[(17, 7), (20, 10), (20, 14), (17, 17)]);
        }
        "crop" => {
            line(&[(5, 3), (5, 19), (21, 19)]);
            line(&[(3, 5), (19, 5), (19, 21)]);
            line(&[(9, 15), (21, 3)]);
        }
        "monitor" => {
            line(&[(3, 4), (21, 4), (21, 17), (3, 17), (3, 4)]);
            line(&[(12, 17), (12, 21), (7, 21), (17, 21)]);
        }
        "trash" => {
            line(&[(4, 6), (20, 6)]);
            line(&[(9, 3), (15, 3)]);
            line(&[(6, 6), (7, 21), (17, 21), (18, 6)]);
            line(&[(10, 10), (10, 17)]);
            line(&[(14, 10), (14, 17)]);
        }
        "layers" => {
            line(&[(2, 8), (12, 3), (22, 8), (12, 13), (2, 8)]);
            line(&[(3, 13), (12, 18), (21, 13)]);
            line(&[(3, 18), (12, 23), (21, 18)]);
        }
        "microphone" => {
            line(&[
                (9, 4),
                (9, 12),
                (12, 15),
                (15, 12),
                (15, 4),
                (12, 2),
                (9, 4),
            ]);
            line(&[(5, 10), (5, 14), (9, 18), (15, 18), (19, 14), (19, 10)]);
            line(&[(12, 18), (12, 22)]);
        }
        "mosaic-grid" => {
            line(&[(3, 3), (21, 3), (21, 21), (3, 21), (3, 3)]);
            line(&[(12, 3), (12, 21)]);
            line(&[(3, 12), (21, 12)]);
        }
        "external" => {
            line(&[(13, 3), (21, 3), (21, 11)]);
            line(&[(21, 3), (10, 14)]);
            line(&[(10, 5), (4, 5), (4, 21), (20, 21), (20, 14)]);
        }
        "keyboard" => {
            box_at(2, 5, 22, 19);
            for a in [6, 10, 14, 18] {
                line(&[(a, 9), (a + 1, 9)]);
                line(&[(a, 12), (a + 1, 12)]);
            }
            line(&[(7, 16), (17, 16)]);
        }
        "pin" => {
            line(&[
                (7, 3),
                (17, 3),
                (15, 6),
                (15, 12),
                (19, 15),
                (5, 15),
                (9, 12),
                (9, 6),
                (7, 3),
            ]);
            line(&[(12, 15), (12, 22)]);
        }
        "clear" => {
            line(&[(3, 7), (21, 7)]);
            line(&[(7, 7), (8, 21), (17, 21), (18, 7)]);
            line(&[(9, 3), (15, 3)]);
        }
        "settings" => {
            for y in [6, 12, 18] {
                line(&[(3, y), (21, y)]);
            }
            box_at(7, 3, 10, 9);
            box_at(14, 9, 17, 15);
            box_at(7, 15, 10, 21);
        }
        "plugins" => {
            box_at(3, 3, 10, 10);
            box_at(3, 14, 10, 21);
            box_at(14, 14, 21, 21);
            line(&[(18, 2), (23, 7), (18, 12), (13, 7), (18, 2)]);
        }
        "power" => {
            let points: Vec<_> = (0..25)
                .map(|i| {
                    let angle = (-50.0 + i as f64 * 280.0 / 24.0).to_radians();
                    pt(
                        12 + (8.0 * angle.cos()).round() as i32,
                        13 + (8.0 * angle.sin()).round() as i32,
                    )
                })
                .collect();
            Polyline(dc, points.as_ptr(), points.len() as i32);
            line(&[(12, 2), (12, 12)]);
        }
        _ => {
            box_at(3, 3, 21, 21);
            line(&[(3, 8), (21, 8)]);
            line(&[(8, 8), (8, 21)]);
        }
    }
    RestoreDC(dc, saved);
    DeleteObject(pen);
}

#[derive(Clone)]
struct MenuItem {
    submenu: bool,
    label: String,
    icon: String,
    checked: bool,
    enabled: bool,
    danger: bool,
    dpi: u32,
}
thread_local! {static MENUS:std::cell::RefCell<std::collections::HashMap<usize,MenuItem>>=std::cell::RefCell::new(std::collections::HashMap::new());}
static MENU_KEY: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0x6f000000);
/// Append an owner-drawn native menu item. Submenus use their HMENU as `id`.
/// # Safety
/// `menu` must be live on this UI thread; call `menu_clear` after TrackPopupMenu.
#[allow(clippy::too_many_arguments)]
pub unsafe fn menu_item(
    menu: HMENU,
    id: usize,
    label: &str,
    kind: &str,
    checked: bool,
    enabled: bool,
    danger: bool,
    dpi: u32,
    submenu: bool,
) {
    let info = MENUINFO {
        cbSize: size_of::<MENUINFO>() as u32,
        fMask: MIM_BACKGROUND,
        hbrBack: background_brush(),
        ..zeroed()
    };
    SetMenuInfo(menu, &info);
    let key = MENU_KEY.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    MENUS.with(|items| {
        items.borrow_mut().insert(
            key,
            MenuItem {
                submenu,
                label: label.into(),
                icon: kind.into(),
                checked,
                enabled,
                danger,
                dpi,
            },
        )
    });
    AppendMenuW(
        menu,
        MF_OWNERDRAW | if submenu { MF_POPUP } else { 0 } | if enabled { 0 } else { MF_GRAYED },
        id,
        key as *const u16,
    );
}
/// Apply native rounded regions to this process's open popup menus.
/// # Safety
/// Call only on the UI thread from a menu idle notification.
pub unsafe fn menu_idle() {
    unsafe extern "system" fn visit(hwnd: HWND, _: LPARAM) -> i32 {
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == std::process::id() && class(hwnd) == "#32768" {
            let mut r = RECT::default();
            GetClientRect(hwnd, &mut r);
            let key = wide("ptools.rounded-menu");
            let dimensions = ((r.right as usize) << 16) | (r.bottom as usize & 0xffff);
            if GetPropW(hwnd, key.as_ptr()) as usize != dimensions {
                SetPropW(hwnd, key.as_ptr(), dimensions as HANDLE);
                SetWindowSubclass(hwnd, Some(popup_proc), 0x4e5604, 0);
                floating(hwnd, (12 * GetDpiForWindow(hwnd).max(96) / 96) as i32);
            }
        }
        1
    }
    EnumWindows(Some(visit), 0);
}
unsafe extern "system" fn popup_proc(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    let result = DefSubclassProc(hwnd, msg, w, l);
    if msg == WM_NCDESTROY {
        RemoveWindowSubclass(hwnd, Some(popup_proc), id);
    }
    result
}
pub fn menu_clear() {
    MENUS.with(|items| items.borrow_mut().clear());
}
/// # Safety
/// `item` must be a current WM_MEASUREITEM payload.
pub unsafe fn menu_measure(item: &mut MEASUREITEMSTRUCT) -> bool {
    if item.CtlType != ODT_MENU {
        return false;
    }
    MENUS.with(|items| {
        let items = items.borrow();
        let Some(entry) = items.get(&item.itemData) else {
            return false;
        };
        let s = entry.dpi.max(96);
        item.itemWidth = 150 * s / 96;
        item.itemHeight = 32 * s / 96;
        true
    })
}
/// # Safety
/// `item` must be a current WM_DRAWITEM payload.
pub unsafe fn menu_draw(item: &DRAWITEMSTRUCT) -> bool {
    if item.CtlType != ODT_MENU {
        return false;
    }
    menu_idle();
    let entry = MENUS.with(|items| items.borrow().get(&item.itemData).cloned());
    let Some(entry) = entry else {
        return false;
    };
    let scale = |v: i32| (v * entry.dpi.max(96) as i32 + 48) / 96;
    let dc = item.hDC;
    let popup = WindowFromDC(dc);
    if !popup.is_null() && class(popup) == "#32768" {
        let mut cr = RECT::default();
        GetClientRect(popup, &mut cr);
        let key = wide("ptools.rounded-menu");
        let dimensions = ((cr.right as usize) << 16) | (cr.bottom as usize & 0xffff);
        if GetPropW(popup, key.as_ptr()) as usize != dimensions {
            SetPropW(popup, key.as_ptr(), dimensions as HANDLE);
            SetWindowSubclass(popup, Some(popup_proc), 0x4e5604, 0);
            floating(popup, scale(12));
        }
    }
    let glass = GlassPaint::region(popup, dc, item.rcItem);
    let dc = glass.dc();
    let r = item.rcItem;
    let saved = SaveDC(dc);
    fill(dc, &r, BACKGROUND);
    if item.itemState & ODS_SELECTED != 0 && entry.enabled {
        rounded(
            dc,
            RECT {
                left: r.left + scale(4),
                top: r.top + scale(1),
                right: r.right - scale(4),
                bottom: r.bottom - scale(1),
            },
            scale(7),
            if entry.danger {
                rgb(255, 240, 240)
            } else {
                SURFACE
            },
            None,
        );
    }
    let ink = if !entry.enabled {
        DISABLED
    } else if entry.danger {
        DANGER
    } else {
        TEXT
    };
    let ir = RECT {
        left: r.left + scale(12),
        top: r.top + scale(8),
        right: r.left + scale(28),
        bottom: r.top + scale(24),
    };
    if entry.checked {
        let _ink = Ink::new(dc, ir);
        let pen = CreatePen(PS_SOLID, scale(2).max(1), ACCENT);
        let old = SelectObject(dc, pen);
        MoveToEx(dc, ir.left, ir.top + scale(8), null_mut());
        LineTo(dc, ir.left + scale(5), ir.top + scale(13));
        LineTo(dc, ir.left + scale(14), ir.top + scale(3));
        SelectObject(dc, old);
        DeleteObject(pen);
    } else {
        icon(
            dc,
            ir,
            &entry.icon,
            if entry.danger { DANGER } else { MUTED },
        );
    }
    let font = CreateFontW(
        -scale(13),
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
    SelectObject(dc, font);
    SetBkMode(dc, TRANSPARENT as i32);
    SetTextColor(dc, ink);
    let mut tr = RECT {
        left: r.left + scale(40),
        right: r.right - scale(if entry.submenu { 36 } else { 14 }),
        ..r
    };
    draw_text(
        dc,
        wide(&entry.label).as_ptr(),
        -1,
        &mut tr,
        DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
    );
    if entry.submenu {
        let cr = RECT {
            left: r.right - scale(32),
            top: (r.top + r.bottom) / 2 - scale(5),
            right: r.right - scale(22),
            bottom: (r.top + r.bottom) / 2 + scale(5),
        };
        let _ink = Ink::new(dc, cr);
        let pen = CreatePen(PS_SOLID, scale(1).max(1), MUTED);
        let old = SelectObject(dc, pen);
        MoveToEx(dc, cr.left + scale(2), cr.top, null_mut());
        LineTo(dc, cr.right - scale(2), (cr.top + cr.bottom) / 2);
        LineTo(dc, cr.left + scale(2), cr.bottom);
        SelectObject(dc, old);
        DeleteObject(pen);
    }
    RestoreDC(dc, saved);
    DeleteObject(font);
    glass.finish();
    true
}

unsafe fn class(hwnd: HWND) -> String {
    let mut buffer = [0u16; 64];
    let n = GetClassNameW(hwnd, buffer.as_mut_ptr(), buffer.len() as i32);
    String::from_utf16_lossy(&buffer[..n.max(0) as usize])
}

/// Attach the theme without replacing the owner's window procedure or state.
/// # Safety
/// `hwnd` must be a live window owned by the calling thread.
pub unsafe fn window(hwnd: HWND) {
    if hwnd.is_null() {
        return;
    }
    let enabled: i32 = 0;
    DwmSetWindowAttribute(
        hwnd,
        DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
        (&enabled as *const i32).cast(),
        size_of::<i32>() as u32,
    );
    SetWindowSubclass(hwnd, Some(window_proc), THEME_SUBCLASS, 0);
}

/// Theme a child control while keeping its native input and accessibility behavior.
/// # Safety
/// `hwnd` must be a live control owned by the calling thread.
pub unsafe fn control(hwnd: HWND) {
    native_control(hwnd);
    if hwnd.is_null() {
        return;
    }
    let name = class(hwnd);
    SetWindowTheme(hwnd, wide("Explorer").as_ptr(), null());
    match name.as_str() {
        "Button" | "BUTTON" => button(hwnd, SECONDARY_BUTTON),
        "SysListView32" => {
            SendMessageW(hwnd, LVM_SETBKCOLOR, 0, BACKGROUND as isize);
            SendMessageW(hwnd, LVM_SETTEXTBKCOLOR, 0, BACKGROUND as isize);
            SendMessageW(hwnd, LVM_SETTEXTCOLOR, 0, TEXT as isize);
            SetWindowSubclass(hwnd, Some(window_proc), THEME_SUBCLASS, 0);
        }
        _ => {}
    }
}

/// # Safety
/// `hwnd` must be a live BUTTON control on the calling thread.
pub unsafe fn button(hwnd: HWND, role: usize) {
    let mut previous = 0;
    if GetWindowSubclass(hwnd, Some(button_proc), THEME_SUBCLASS, &mut previous) != 0
        && previous == role
    {
        return;
    }
    SetWindowSubclass(hwnd, Some(button_proc), THEME_SUBCLASS, role);
    InvalidateRect(hwnd, null(), 0);
}

/// Install dark state images after enabling LVS_EX_CHECKBOXES. State indexes and
/// native mouse/keyboard toggling are unchanged.
/// # Safety
/// `hwnd` must be a live list-view control owned by the calling thread.
pub unsafe fn list_checkboxes(hwnd: HWND) {
    let images = ImageList_Create(20, 20, ILC_COLOR24 | ILC_MASK, 2, 0);
    if images == 0 {
        return;
    }
    let screen = GetDC(hwnd);
    let dc = CreateCompatibleDC(screen);
    let bitmap = CreateCompatibleBitmap(screen, 40, 20);
    let previous = SelectObject(dc, bitmap);
    fill(
        dc,
        &RECT {
            left: 0,
            top: 0,
            right: 40,
            bottom: 20,
        },
        BACKGROUND,
    );
    for index in 0..2 {
        let x = index * 20;
        let r = RECT {
            left: x + 2,
            top: 2,
            right: x + 18,
            bottom: 18,
        };
        fill(dc, &r, if index == 1 { ACCENT } else { SURFACE });
        frame(dc, &r, if index == 1 { ACCENT } else { BORDER });
        if index == 1 {
            let pen = CreatePen(PS_SOLID, 2, BACKGROUND);
            let old = SelectObject(dc, pen);
            MoveToEx(dc, x + 5, 10, null_mut());
            LineTo(dc, x + 9, 14);
            LineTo(dc, x + 15, 6);
            SelectObject(dc, old);
            DeleteObject(pen);
        }
    }
    SelectObject(dc, previous);
    let added = ImageList_AddMasked(images, bitmap, BACKGROUND);
    DeleteObject(bitmap);
    DeleteDC(dc);
    ReleaseDC(hwnd, screen);
    if added < 0 {
        ImageList_Destroy(images);
        return;
    }
    let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
    SetWindowLongPtrW(hwnd, GWL_STYLE, style | LVS_SHAREIMAGELISTS as isize);
    let old = SendMessageW(
        hwnd,
        LVM_SETIMAGELIST,
        LVSIL_STATE as usize,
        images as isize,
    );
    if old != 0 {
        ImageList_Destroy(old as _);
    }
    SetWindowSubclass(hwnd, Some(window_proc), THEME_SUBCLASS, images as usize);
}

unsafe fn paint_selected_row(hwnd: HWND, draw: &NMCUSTOMDRAW) {
    let saved = SaveDC(draw.hdc);
    fill(draw.hdc, &draw.rc, SELECTION);
    SetTextColor(draw.hdc, TEXT);
    SetBkMode(draw.hdc, TRANSPARENT as i32);
    let font = SendMessageW(hwnd, WM_GETFONT, 0, 0) as HFONT;
    if !font.is_null() {
        SelectObject(draw.hdc, font);
    }
    let state = SendMessageW(hwnd, LVM_GETITEMSTATE, draw.dwItemSpec, 0xffff) as u32;
    let images = SendMessageW(hwnd, LVM_GETIMAGELIST, LVSIL_STATE as usize, 0);
    if images != 0 && state >> 12 != 0 {
        ImageList_Draw(
            images as _,
            ((state >> 12) & 0xf) as i32 - 1,
            draw.hdc,
            draw.rc.left + 4,
            draw.rc.top + (draw.rc.bottom - draw.rc.top - 20) / 2,
            ILD_TRANSPARENT,
        );
    }
    let header = SendMessageW(hwnd, LVM_GETHEADER, 0, 0) as HWND;
    let columns = SendMessageW(header, HDM_GETITEMCOUNT, 0, 0).max(0) as usize;
    let mut left = draw.rc.left;
    for order in 0..columns {
        let column = SendMessageW(header, HDM_ORDERTOINDEX, order, 0).max(0) as usize;
        let width = SendMessageW(hwnd, LVM_GETCOLUMNWIDTH, column, 0) as i32;
        let mut buffer = [0u16; 1024];
        let mut item: LVITEMW = zeroed();
        item.iSubItem = column as i32;
        item.pszText = buffer.as_mut_ptr();
        item.cchTextMax = buffer.len() as i32;
        SendMessageW(
            hwnd,
            LVM_GETITEMTEXTW,
            draw.dwItemSpec,
            (&mut item as *mut LVITEMW) as isize,
        );
        let mut rect = RECT {
            left: left + if column == 0 { 30 } else { 6 },
            top: draw.rc.top,
            right: left + width - 6,
            bottom: draw.rc.bottom,
        };
        draw_text(
            draw.hdc,
            buffer.as_ptr(),
            -1,
            &mut rect,
            DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
        left += width;
    }
    let marker = RECT {
        right: draw.rc.left + 3,
        ..draw.rc
    };
    fill(draw.hdc, &marker, ACCENT);
    if GetFocus() == hwnd && state & LVIS_FOCUSED != 0 {
        frame(draw.hdc, &draw.rc, ACCENT);
    }
    RestoreDC(draw.hdc, saved);
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    owned_images: usize,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => {
            let mut rect = RECT::default();
            GetClientRect(hwnd, &mut rect);
            FillRect(w as HDC, &rect, background_brush());
            return 1;
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX | WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
            let dc = w as HDC;
            let input = msg == WM_CTLCOLOREDIT
                || msg == WM_CTLCOLORLISTBOX
                || class(l as HWND).eq_ignore_ascii_case("edit");
            SetTextColor(
                dc,
                if IsWindowEnabled(l as HWND) != 0 {
                    TEXT
                } else {
                    DISABLED
                },
            );
            SetBkColor(dc, if input { SURFACE } else { BACKGROUND });
            return if input {
                surface_brush()
            } else {
                background_brush()
            } as LRESULT;
        }
        WM_NOTIFY if l != 0 => {
            let source = (*(l as *const NMHDR)).hwndFrom;
            let code = (*(l as *const NMHDR)).code;
            if code == NM_CUSTOMDRAW {
                let draw = &mut *(l as *mut NMCUSTOMDRAW);
                let name = class(source);
                if name == "SysListView32" {
                    if draw.dwDrawStage == CDDS_PREPAINT {
                        return CDRF_NOTIFYITEMDRAW as isize;
                    }
                    if draw.dwDrawStage == CDDS_ITEMPREPAINT {
                        // Query the actual list state: custom-draw state flags can include
                        // themed checkbox state and must not tint every row as selected.
                        let selected = SendMessageW(
                            source,
                            LVM_GETITEMSTATE,
                            draw.dwItemSpec,
                            LVIS_SELECTED as isize,
                        ) & LVIS_SELECTED as isize
                            != 0;
                        // The OS theme otherwise overrides clrTextBk with blue selection.
                        // Draw only selected report rows; native state/input stay intact.
                        if selected {
                            paint_selected_row(source, draw);
                            return CDRF_SKIPDEFAULT as isize;
                        }
                        let item = &mut *(l as *mut NMLVCUSTOMDRAW);
                        item.clrText = TEXT;
                        item.clrTextBk = BACKGROUND;
                        return CDRF_NEWFONT as isize;
                    }
                } else if name == "SysHeader32" {
                    if draw.dwDrawStage == CDDS_PREPAINT {
                        return CDRF_NOTIFYITEMDRAW as isize;
                    }
                    if draw.dwDrawStage == CDDS_ITEMPREPAINT {
                        fill(draw.hdc, &draw.rc, SURFACE);
                        frame(draw.hdc, &draw.rc, BORDER);
                        let mut buffer = [0u16; 256];
                        let mut item: HDITEMW = zeroed();
                        item.mask = HDI_TEXT;
                        item.pszText = buffer.as_mut_ptr();
                        item.cchTextMax = buffer.len() as i32;
                        SendMessageW(
                            source,
                            HDM_GETITEMW,
                            draw.dwItemSpec,
                            (&mut item as *mut HDITEMW) as isize,
                        );
                        let mut rect = draw.rc;
                        rect.left += 10;
                        rect.right -= 6;
                        SetTextColor(draw.hdc, MUTED);
                        SetBkMode(draw.hdc, TRANSPARENT as i32);
                        draw_text(
                            draw.hdc,
                            buffer.as_ptr(),
                            -1,
                            &mut rect,
                            DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
                        );
                        return CDRF_SKIPDEFAULT as isize;
                    }
                }
            }
        }
        WM_NCDESTROY => {
            if owned_images != 0 {
                ImageList_Destroy(owned_images as _);
            }
            RemoveWindowSubclass(hwnd, Some(window_proc), id);
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, w, l)
}

unsafe fn paint_button(hwnd: HWND, dc: HDC, role: usize) {
    let saved = SaveDC(dc);
    let mut rect = RECT::default();
    GetClientRect(hwnd, &mut rect);
    let enabled = IsWindowEnabled(hwnd) != 0;
    let mut cursor = POINT::default();
    GetCursorPos(&mut cursor);
    ScreenToClient(hwnd, &mut cursor);
    let hover = enabled && PtInRect(&rect, cursor) != 0;
    let state = SendMessageW(hwnd, BM_GETSTATE, 0, 0) as u32;
    let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
    let check = matches!(style & BS_TYPEMASK as u32, x if x == BS_AUTOCHECKBOX as u32 || x == BS_CHECKBOX as u32);
    let pressed = state & BST_PUSHED != 0;
    let focused = GetFocus() == hwnd;
    let plain = [
        ACTION_BUTTON,
        ICON_BUTTON,
        TINTED_ACTION,
        ICON_ACTION,
        DANGER_ACTION,
    ]
    .contains(&role);
    let primary = [PRIMARY_BUTTON, ICON_LABEL_PRIMARY].contains(&role) && !check && enabled;
    let selected = role == SELECTED_BUTTON;
    let background = if check {
        BACKGROUND
    } else if primary {
        if hover { ACCENT_HOVER } else { ACCENT }
    } else if selected || pressed {
        SELECTION
    } else if hover {
        RAISED
    } else if role == TINTED_ACTION {
        rgb(250, 252, 254)
    } else if plain {
        BACKGROUND
    } else {
        SURFACE
    };
    fill(
        dc,
        &rect,
        if role == TINTED_ACTION {
            rgb(250, 252, 254)
        } else {
            BACKGROUND
        },
    );
    let ink = if !enabled {
        DISABLED
    } else if primary {
        BACKGROUND
    } else if selected {
        ACCENT
    } else if [DANGER_BUTTON, DANGER_ACTION].contains(&role) {
        DANGER
    } else {
        TEXT
    };
    SetBkMode(dc, TRANSPARENT as i32);
    SetTextColor(dc, ink);
    let font = SendMessageW(hwnd, WM_GETFONT, 0, 0) as HFONT;
    if !font.is_null() {
        SelectObject(dc, font);
    }
    let mut label = vec![0u16; GetWindowTextLengthW(hwnd).max(0) as usize + 1];
    GetWindowTextW(hwnd, label.as_mut_ptr(), label.len() as i32);
    let mut text_rect = rect;
    text_rect.left += 10;
    text_rect.right -= 10;
    if check {
        let y = (rect.bottom - 16) / 2;
        let box_rect = RECT {
            left: 2,
            top: y,
            right: 18,
            bottom: y + 16,
        };
        let checked = SendMessageW(hwnd, BM_GETCHECK, 0, 0) == BST_CHECKED as isize;
        fill(dc, &box_rect, if checked { ACCENT } else { SURFACE });
        frame(dc, &box_rect, if focused { ACCENT } else { BORDER });
        if checked {
            let pen = CreatePen(PS_SOLID, 2, BACKGROUND);
            let old = SelectObject(dc, pen);
            MoveToEx(dc, 5, y + 8, null_mut());
            LineTo(dc, 9, y + 12);
            LineTo(dc, 15, y + 4);
            SelectObject(dc, old);
            DeleteObject(pen);
        }
        text_rect.left = 28;
    } else {
        let brush = CreateSolidBrush(background);
        let pen = CreatePen(
            PS_SOLID,
            1,
            if focused || selected {
                ACCENT
            } else if primary || plain {
                background
            } else {
                BORDER
            },
        );
        let old_brush = SelectObject(dc, brush);
        let old_pen = SelectObject(dc, pen);
        let radius =
            ((rect.bottom - rect.top) * 5 / 9).min(20 * GetDpiForWindow(hwnd).max(96) as i32 / 96);
        RoundRect(
            dc,
            rect.left,
            rect.top,
            rect.right,
            rect.bottom,
            radius,
            radius,
        );
        SelectObject(dc, old_pen);
        SelectObject(dc, old_brush);
        DeleteObject(pen);
        DeleteObject(brush);
        glass::surface(
            dc,
            rect,
            radius / 2,
            background,
            if selected {
                Some(ACCENT)
            } else if primary || plain {
                None
            } else {
                Some(BORDER)
            },
        );
    }
    if pressed {
        OffsetRect(&mut text_rect, 1, 1);
    }
    let label_text = String::from_utf16_lossy(&label[..label.len().saturating_sub(1)]);
    if let Some((name, key)) = label_text.split_once('\t') {
        let inset = (rect.bottom * 2 / 5).max(10);
        text_rect.left = inset;
        text_rect.right = rect.right - inset;
        let action_icon = if name.contains("复制") {
            Some("copy")
        } else if name.contains("重新执行") || name.contains("重新扫描") {
            Some("refresh")
        } else if name.contains("快捷键管理") {
            Some("settings")
        } else if name.contains("启动应用") {
            Some("play")
        } else {
            None
        };
        if let Some(kind) = action_icon.filter(|_| primary) {
            let n = (rect.bottom - rect.top) * 4 / 9;
            icon(
                dc,
                RECT {
                    left: inset,
                    top: (rect.bottom - n) / 2,
                    right: inset + n,
                    bottom: (rect.bottom + n) / 2,
                },
                kind,
                ink,
            );
            text_rect.left += n + inset / 2;
        }
        let dpi = GetDpiForWindow(hwnd).max(96) as i32;
        let label_font = if plain || primary {
            CreateFontW(
                -(ACTION_SIZE * dpi / 96),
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
            )
        } else {
            null_mut()
        };
        let previous_font = if !label_font.is_null() {
            SelectObject(dc, label_font)
        } else {
            null_mut()
        };
        if role == ICON_ACTION {
            let n = 16 * dpi / 96;
            let ir = RECT {
                left: text_rect.left,
                top: (rect.bottom - n) / 2,
                right: text_rect.left + n,
                bottom: (rect.bottom + n) / 2,
            };
            icon(
                dc,
                ir,
                if name.contains("管理员") {
                    "shield"
                } else if name.contains("复制") {
                    "copy"
                } else if name.contains("清空") {
                    "clear"
                } else {
                    "external"
                },
                MUTED,
            );
            text_rect.left += n + 8 * dpi / 96;
        }
        let mut rr = text_rect;
        if !key.is_empty() {
            let kf = CreateFontW(
                -(KEY_SIZE * dpi / 96),
                0,
                0,
                0,
                500,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                0,
                0,
                TEXT_QUALITY,
                0,
                wide(mono()).as_ptr(),
            );
            let old = SelectObject(dc, kf);
            let k = wide(key);
            let mut size = SIZE::default();
            GetTextExtentPoint32W(dc, k.as_ptr(), k.len() as i32 - 1, &mut size);
            SelectObject(dc, old);
            DeleteObject(kf);
            rr.right -= size.cx
                + if primary {
                    24 * dpi / 96
                } else {
                    12 * dpi / 96
                };
        }
        draw_text(
            dc,
            wide(name).as_ptr(),
            -1,
            &mut rr,
            DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
        if !label_font.is_null() {
            SelectObject(dc, previous_font);
            DeleteObject(label_font);
        }
        if !key.is_empty() {
            let key_font = CreateFontW(
                -(KEY_SIZE * dpi / 96),
                0,
                0,
                0,
                500,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                0,
                0,
                TEXT_QUALITY,
                0,
                wide(mono()).as_ptr(),
            );
            let previous = SelectObject(dc, key_font);
            SetTextColor(dc, if primary { BACKGROUND } else { MUTED });
            let mut kr = text_rect;
            if primary {
                let k = wide(key);
                let mut size = SIZE::default();
                GetTextExtentPoint32W(dc, k.as_ptr(), k.len().saturating_sub(1) as i32, &mut size);
                kr.left = kr.right - size.cx - 12 * dpi / 96;
                kr.top = (rect.bottom - 18 * dpi / 96) / 2;
                kr.bottom = kr.top + 18 * dpi / 96;
                rounded(dc, kr, 4 * dpi / 96, rgb(51, 141, 233), None);
            }
            draw_text(
                dc,
                wide(key).as_ptr(),
                -1,
                &mut kr,
                DT_SINGLELINE
                    | DT_VCENTER
                    | DT_NOPREFIX
                    | if primary { DT_CENTER } else { DT_RIGHT },
            );
            SelectObject(dc, previous);
            DeleteObject(key_font);
        }
    } else if [ICON_LABEL_PRIMARY, ICON_LABEL_SECONDARY].contains(&role) {
        let kind = if label_text.contains("贴到") {
            "pin"
        } else if label_text.contains("回溯") {
            "history"
        } else if label_text.contains("复制") {
            "copy"
        } else {
            "download"
        };
        let dpi = GetDpiForWindow(hwnd).max(96) as i32;
        icon_label(
            dc,
            rect,
            kind,
            &label_text,
            16 * dpi / 96,
            7 * dpi / 96,
            ink,
        );
    } else if role == ICON_BUTTON {
        let inset = (rect.bottom / 4).max(3);
        let ir = RECT {
            left: inset,
            top: inset,
            right: rect.right - inset,
            bottom: rect.bottom - inset,
        };
        icon(dc, ir, &label_text, ink);
    } else {
        draw_text(
            dc,
            label.as_ptr(),
            -1,
            &mut text_rect,
            DT_SINGLELINE
                | DT_VCENTER
                | DT_END_ELLIPSIS
                | DT_NOPREFIX
                | if check { DT_LEFT } else { DT_CENTER },
        );
    }
    if focused
        && state & BST_FOCUS != 0
        && SendMessageW(hwnd, WM_QUERYUISTATE, 0, 0) & UISF_HIDEFOCUS as isize == 0
    {
        let f = RECT {
            left: 2,
            top: 2,
            right: rect.right - 2,
            bottom: rect.bottom - 2,
        };
        frame(dc, &f, if primary { BACKGROUND } else { ACCENT });
    }
    RestoreDC(dc, saved);
}

unsafe extern "system" fn button_proc(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    role: usize,
) -> LRESULT {
    match msg {
        WM_SETTEXT => {
            // BUTTON's default WM_SETTEXT can draw its classic surface directly,
            // before our buffered WM_PAINT gets a chance to draw the themed one.
            let visible = IsWindowVisible(hwnd) != 0;
            if visible {
                DefSubclassProc(hwnd, WM_SETREDRAW, 0, 0);
            }
            let result = DefSubclassProc(hwnd, msg, w, l);
            if visible {
                DefSubclassProc(hwnd, WM_SETREDRAW, 1, 0);
            }
            RedrawWindow(hwnd, null(), null_mut(), RDW_INVALIDATE | RDW_NOERASE);
            return result;
        }
        WM_PAINT | WM_PRINTCLIENT => {
            let mut ps: PAINTSTRUCT = zeroed();
            let dc = if msg == WM_PAINT {
                BeginPaint(hwnd, &mut ps)
            } else {
                w as HDC
            };
            let glass = GlassPaint::new(hwnd, dc);
            paint_button(hwnd, glass.dc(), role);
            glass.finish();
            if msg == WM_PAINT {
                EndPaint(hwnd, &ps);
            }
            return 0;
        }
        WM_ERASEBKGND => return 1,
        WM_MOUSEMOVE => {
            let mut tracking = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            TrackMouseEvent(&mut tracking);
            InvalidateRect(hwnd, null(), 0);
        }
        WM_MOUSELEAVE | WM_ENABLE | WM_SETFOCUS | WM_KILLFOCUS | BM_SETCHECK | BM_SETSTATE
        | WM_UPDATEUISTATE => {
            let result = DefSubclassProc(hwnd, msg, w, l);
            InvalidateRect(hwnd, null(), 0);
            return result;
        }
        WM_NCDESTROY => {
            RemoveWindowSubclass(hwnd, Some(button_proc), id);
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, w, l)
}

/// GDI text with grayscale coverage preserved on a translucent material.
/// # Safety
/// Arguments have the same requirements as Win32 DrawTextW.
pub unsafe fn draw_text(
    dc: HDC,
    value: *const u16,
    length: i32,
    rect: *mut RECT,
    flags: u32,
) -> i32 {
    glass::text(dc, value, length, rect, flags)
}
/// Center an icon and label as one measured group, at any DPI.
/// # Safety
/// The DC and selected font must be live.
pub unsafe fn icon_label(
    dc: HDC,
    rect: RECT,
    kind: &str,
    label: &str,
    icon_size: i32,
    gap: i32,
    color: u32,
) {
    let value = wide(label);
    let mut extent = SIZE::default();
    GetTextExtentPoint32W(dc, value.as_ptr(), value.len() as i32 - 1, &mut extent);
    let left = rect.left + (rect.right - rect.left - icon_size - gap - extent.cx) / 2;
    let cy = (rect.top + rect.bottom) / 2;
    icon(
        dc,
        RECT {
            left,
            top: cy - icon_size / 2,
            right: left + icon_size,
            bottom: cy + (icon_size + 1) / 2,
        },
        kind,
        color,
    );
    let mut tr = RECT {
        left: left + icon_size + gap,
        right: left + icon_size + gap + extent.cx,
        ..rect
    };
    SetBkMode(dc, TRANSPARENT as i32);
    SetTextColor(dc, color);
    draw_text(
        dc,
        value.as_ptr(),
        -1,
        &mut tr,
        DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
}
