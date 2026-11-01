use super::*;
use windows_sys::Win32::{System::Memory::*, UI::Controls::Dialogs::*};

const TOOLS: [usize; 8] = [0, 3, 1, 6, 4, 24, 21, 22];
const TOOL_LABELS: [&str; 8] = [
    "选择 · V",
    "箭头 · A",
    "矩形 · R",
    "文字 · T",
    "画笔 · P",
    "固定区域马赛克 · M",
    "撤销 · Ctrl+Z",
    "重做 · Ctrl+Y",
];
pub(super) unsafe fn s(hwnd: HWND, value: i32) -> i32 {
    unsafe { (value * GetDpiForWindow(hwnd).max(96) as i32 + 48) / 96 }
}
pub(super) fn r(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}
pub(super) unsafe fn client(hwnd: HWND) -> RECT {
    unsafe {
        let mut rect = RECT::default();
        GetClientRect(hwnd, &mut rect);
        rect
    }
}
pub(super) unsafe fn monitor_rect(hwnd: HWND) -> RECT {
    unsafe {
        let monitor = if hwnd.is_null() {
            let mut point = POINT::default();
            GetCursorPos(&mut point);
            MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST)
        } else {
            MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST)
        };
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..zeroed()
        };
        GetMonitorInfoW(monitor, &mut info);
        info.rcMonitor
    }
}
pub(super) unsafe fn font(hwnd: HWND) {
    unsafe {
        let value = &mut *data(hwnd);
        let previous = value.font;
        let previous_small = value.small;
        let make = |size| {
            CreateFontW(
                -s(hwnd, size),
                0,
                0,
                0,
                FW_NORMAL as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                0,
                0,
                theme::TEXT_QUALITY,
                0,
                wide(theme::sans()).as_ptr(),
            )
        };
        value.font = make(theme::ACTION_SIZE);
        value.small = make(theme::CAPTION_SIZE);
        if !value.countdown_font.is_null() {
            DeleteObject(value.countdown_font);
        }
        value.countdown_font = make(54);
        let mut child = GetWindow(hwnd, GW_CHILD);
        while !child.is_null() {
            SendMessageW(child, WM_SETFONT, value.font as usize, 1);
            child = GetWindow(child, GW_HWNDNEXT);
        }
        if !previous.is_null() {
            DeleteObject(previous);
        }
        if !previous_small.is_null() {
            DeleteObject(previous_small);
        }
    }
}
unsafe fn add(hwnd: HWND, id: usize, label: &str, style: u32) -> HWND {
    unsafe {
        if style & 0xf == BS_OWNERDRAW as u32 {
            let control = CreateWindowExW(
                WS_EX_TRANSPARENT,
                wide("BUTTON").as_ptr(),
                wide(label).as_ptr(),
                WS_CHILD | WS_TABSTOP | WS_CLIPSIBLINGS | style,
                0,
                0,
                1,
                1,
                hwnd,
                id as HMENU,
                GetModuleHandleW(null()),
                null(),
            );
            SetWindowSubclass(control, Some(hover_proc), 1, 0);
            control
        } else {
            child(hwnd, "BUTTON", label, style, id, [0, 0, 1, 1])
        }
    }
}
pub(super) unsafe fn create_controls(hwnd: HWND) {
    unsafe {
        for (id, label) in [
            (201, "选择区域"),
            (202, "当前屏幕"),
            (205, "开始录制"),
            (206, "上次录制"),
            (210, "暂停"),
            (211, "结束"),
            (400, "播放"),
            (402, "GIF"),
            (403, "MP4"),
            (404, "复制"),
            (405, "保存…"),
            (407, "整段"),
            (308, "标注列表"),
        ] {
            add(
                hwnd,
                id,
                label,
                if matches!(id, 201 | 210 | 211 | 400 | 407 | 308 | 404 | 405) {
                    BS_OWNERDRAW as u32
                } else if matches!(id, 202 | 402 | 403) {
                    BS_RADIOBUTTON as u32 | BS_PUSHLIKE as u32
                } else {
                    BS_PUSHBUTTON as u32
                },
            );
        }
        add(hwnd, 203, "电脑声音", BS_AUTOCHECKBOX as u32);
        add(hwnd, 204, "麦克风", BS_AUTOCHECKBOX as u32);
        for (index, label) in TOOL_LABELS.iter().enumerate() {
            // Keep native BUTTON focus/click/accessibility, with the capture toolbar's icons.
            let button = CreateWindowExW(
                WS_EX_TRANSPARENT,
                wide("BUTTON").as_ptr(),
                wide(label).as_ptr(),
                WS_CHILD | WS_TABSTOP | WS_CLIPSIBLINGS | BS_OWNERDRAW as u32,
                0,
                0,
                1,
                1,
                hwnd,
                (300 + index) as HMENU,
                GetModuleHandleW(null()),
                null(),
            );
            SetWindowSubclass(button, Some(hover_proc), 1, 0);
        }
        for index in 0..6 {
            let button = CreateWindowExW(
                WS_EX_TRANSPARENT,
                wide("BUTTON").as_ptr(),
                wide(&format!("标注颜色 {}", index + 1)).as_ptr(),
                WS_CHILD | WS_TABSTOP | WS_CLIPSIBLINGS | BS_OWNERDRAW as u32,
                0,
                0,
                1,
                1,
                hwnd,
                (320 + index) as HMENU,
                GetModuleHandleW(null()),
                null(),
            );
            SetWindowSubclass(button, Some(hover_proc), 1, 0);
        }
        add(hwnd, 326, "粗细", BS_OWNERDRAW as u32);
        add(hwnd, 327, "删除", BS_OWNERDRAW as u32);
        let close = add(hwnd, 900, "close", BS_PUSHBUTTON as u32);
        theme::button(close, theme::ICON_BUTTON);
        add(hwnd, 410, "960 px", BS_OWNERDRAW as u32);
        add(hwnd, 411, "15 fps", BS_OWNERDRAW as u32);
        child(
            hwnd,
            "LISTBOX",
            "",
            LBS_NOTIFY as u32
                | LBS_OWNERDRAWFIXED as u32
                | LBS_HASSTRINGS as u32
                | LBS_NOINTEGRALHEIGHT as u32
                | WS_VSCROLL,
            430,
            [0, 0, 1, 1],
        );
        let value = &mut *data(hwnd);
        value.tooltip = CreateWindowExW(
            WS_EX_TOPMOST,
            TOOLTIPS_CLASSW,
            null(),
            WS_POPUP | TTS_ALWAYSTIP,
            0,
            0,
            0,
            0,
            hwnd,
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        let tips = TOOL_LABELS
            .iter()
            .enumerate()
            .map(|(i, label)| (300 + i as i32, *label))
            .chain([
                (201, "重新框选录制"),
                (210, "暂停 / 继续录制 · 再按录屏快捷键，或本窗口 Space"),
                (211, "结束录制并打开预览"),
                (400, "播放 / 暂停预览"),
                (407, "恢复整段范围"),
                (327, "删除选中标注"),
                (326, "调整线宽 / 字号 / 马赛克大小"),
                (308, "选择已有标注"),
            ]);
        for (id, label) in tips {
            let target = GetDlgItem(hwnd, id);
            value.tooltip_texts.push(wide(label));
            let mut info = TTTOOLINFOW {
                cbSize: size_of::<TTTOOLINFOW>() as u32,
                uFlags: TTF_IDISHWND | TTF_SUBCLASS,
                hwnd,
                uId: target as usize,
                lpszText: value.tooltip_texts.last_mut().unwrap().as_mut_ptr(),
                ..zeroed()
            };
            SendMessageW(
                value.tooltip,
                TTM_ADDTOOLW,
                0,
                (&mut info as *mut TTTOOLINFOW) as isize,
            );
        }
    }
}
pub(super) unsafe fn finish_hotkey_hint(hwnd: HWND) {
    unsafe {
        let v = &mut *data(hwnd);
        let tip = if v.finish_hotkey {
            "结束录制并打开预览 · Ctrl+Shift+4"
        } else {
            "结束录制并打开预览 · Ctrl+Shift+4 已被占用"
        };
        v.tooltip_texts.push(wide(tip));
        let mut info = TTTOOLINFOW {
            cbSize: size_of::<TTTOOLINFOW>() as u32,
            hwnd,
            uId: GetDlgItem(hwnd, 211) as usize,
            lpszText: v.tooltip_texts.last_mut().unwrap().as_mut_ptr(),
            ..zeroed()
        };
        SendMessageW(
            v.tooltip,
            TTM_UPDATETIPTEXTW,
            0,
            (&mut info as *mut TTTOOLINFOW) as isize,
        );
    }
}
pub(super) unsafe fn resize_stage(hwnd: HWND, center: bool) {
    unsafe {
        let value = &*data(hwnd);
        let (width, height) = match value.stage {
            Stage::Setup => (520, if value.status.is_empty() { 280 } else { 328 }),
            Stage::Editor => (860, 590),
            _ => (204, 44),
        };
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..zeroed()
        };
        GetMonitorInfoW(
            if matches!(value.stage, Stage::Setup | Stage::Editor) {
                MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST)
            } else {
                MonitorFromRect(&value.region, MONITOR_DEFAULTTONEAREST)
            },
            &mut info,
        );
        let work = info.rcWork;
        let mut before = RECT::default();
        GetWindowRect(hwnd, &mut before);
        let w = s(hwnd, width).min(work.right - work.left - s(hwnd, 24));
        let h = s(hwnd, height).min(work.bottom - work.top - s(hwnd, 24));
        let sidebar = !matches!(value.stage, Stage::Setup | Stage::Editor);
        let x = if sidebar {
            (value.region.right - w).clamp(work.left, work.right - w)
        } else if center {
            work.left + (work.right - work.left - w) / 2
        } else {
            (before.left + (before.right - before.left - w) / 2).clamp(work.left, work.right - w)
        };
        let y = if sidebar {
            if value.region.bottom + s(hwnd, 8) + h <= work.bottom {
                value.region.bottom + s(hwnd, 8)
            } else if value.region.top - s(hwnd, 8) - h >= work.top {
                value.region.top - s(hwnd, 8) - h
            } else {
                (value.region.bottom - h - s(hwnd, 8)).clamp(work.top, work.bottom - h)
            }
        } else if center {
            work.top + (work.bottom - work.top - h) / 2
        } else {
            before.top.clamp(work.top, work.bottom - h)
        };
        SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            x,
            y,
            w,
            h,
            SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
        theme::framed_floating(hwnd, s(hwnd, 12));
    }
}
pub(super) unsafe fn minmax(hwnd: HWND, info: &mut MINMAXINFO) {
    unsafe {
        let value = &*data(hwnd);
        if value.stage == Stage::Editor {
            info.ptMinTrackSize = POINT {
                x: s(hwnd, 660),
                y: s(hwnd, 460),
            };
        } else {
            // Allow logical-size stage transitions at the window's actual DPI.
            info.ptMinTrackSize = POINT {
                x: s(hwnd, 50),
                y: s(hwnd, 40),
            };
        }
    }
}
pub(super) unsafe fn hit_test(hwnd: HWND, l: LPARAM) -> LRESULT {
    unsafe {
        let mut point = POINT {
            x: l as i16 as i32,
            y: (l >> 16) as i16 as i32,
        };
        ScreenToClient(hwnd, &mut point);
        let rect = client(hwnd);
        let edge = s(hwnd, 5);
        if (*data(hwnd)).stage == Stage::Editor {
            let left = point.x < edge;
            let right = point.x >= rect.right - edge;
            let top = point.y < edge;
            let bottom = point.y >= rect.bottom - edge;
            let hit = match (left, right, top, bottom) {
                (true, _, true, _) => HTTOPLEFT,
                (_, true, true, _) => HTTOPRIGHT,
                (true, _, _, true) => HTBOTTOMLEFT,
                (_, true, _, true) => HTBOTTOMRIGHT,
                (true, _, _, _) => HTLEFT,
                (_, true, _, _) => HTRIGHT,
                (_, _, true, _) => HTTOP,
                (_, _, _, true) => HTBOTTOM,
                _ => HTCLIENT,
            };
            if hit != HTCLIENT {
                return hit as isize;
            }
        }
        if point.y < s(hwnd, 42) {
            HTCAPTION as isize
        } else {
            HTCLIENT as isize
        }
    }
}
pub(super) struct Layout {
    pub preview: RECT,
    pub track: RECT,
    pub footer: i32,
    pub rail: RECT,
    pub side: RECT,
}
pub(super) unsafe fn geometry(hwnd: HWND) -> Layout {
    unsafe {
        let v = &*data(hwnd);
        let rect = client(hwnd);
        let u = |n| s(hwnd, n);
        let footer = rect.bottom - u(50);
        let track_y = footer - u(22);
        let preview = r(u(16), u(44), rect.right - u(16), track_y - u(25));
        let rail = r(
            preview.left + u(8),
            preview.top + u(8),
            preview.left + u(52),
            (preview.top + u(8) + u(12 + 32 * panels::RAIL.len() as i32))
                .min(preview.bottom - u(8)),
        );
        let desired = match v.panel {
            Panel::Tool => u(
                if v.tool == 5 || v.selected.is_some_and(|i| v.marks[i].mosaic) {
                    132
                } else {
                    348
                },
            ),
            Panel::Layers => u(48 + 38 * (v.marks.len() as i32).clamp(1, 7)),
            Panel::None => 0,
        };
        let height = desired.min(preview.bottom - preview.top - u(16));
        let index = match v.panel {
            Panel::Tool => panels::RAIL
                .iter()
                .position(|id| *id == 300 + v.tool as i32)
                .unwrap_or(0),
            Panel::Layers => 8,
            _ => 0,
        };
        let y = (rail.top + u(6 + index as i32 * 32) - v.rail_scroll).clamp(
            preview.top + u(8),
            (preview.bottom - height - u(8)).max(preview.top + u(8)),
        );
        let side = r(
            rail.right + u(6),
            y,
            rail.right + u(if v.panel == Panel::Layers { 166 } else { 66 }),
            y + height,
        );
        Layout {
            preview,
            track: r(u(60), track_y, rect.right - u(88), track_y + u(3)),
            footer,
            rail,
            side,
        }
    }
}
unsafe fn owned_button(hwnd: HWND) -> bool {
    unsafe {
        if GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 & 0xf != BS_OWNERDRAW as u32 {
            return false;
        }
        let mut name = [0u16; 16];
        let length = GetClassNameW(hwnd, name.as_mut_ptr(), name.len() as i32);
        String::from_utf16_lossy(&name[..length.max(0) as usize]).eq_ignore_ascii_case("button")
    }
}
// Native BUTTON windows retain focus, keyboard and accessibility. Their pixels
// are drawn with the parent in a single alpha buffer, so moving a property
// column cannot expose old icons or a partly painted set of color controls.
pub(super) unsafe fn invalidate(hwnd: HWND) {
    unsafe {
        if GetWindowLongPtrW(hwnd, GWL_STYLE) & WS_CHILD as isize != 0 {
            let parent = GetParent(hwnd);
            let mut rect = RECT::default();
            GetWindowRect(hwnd, &mut rect);
            MapWindowPoints(null_mut(), parent, (&mut rect as *mut RECT).cast(), 2);
            InvalidateRect(parent, &rect, 0);
            return;
        }
        InvalidateRect(hwnd, null(), 0);
    }
}
unsafe fn apply_layout(hwnd: HWND, controls: &[(i32, RECT, bool)]) {
    unsafe {
        let mut updates = Vec::new();
        let mut dirty = RECT::default();
        let mut dirty_any = false;
        for &(id, rect, show) in controls {
            let control = GetDlgItem(hwnd, id);
            if control.is_null() {
                continue;
            }
            let was_visible = GetWindowLongPtrW(control, GWL_STYLE) & WS_VISIBLE as isize != 0;
            let mut old = RECT::default();
            GetWindowRect(control, &mut old);
            MapWindowPoints(null_mut(), hwnd, (&mut old as *mut RECT).cast(), 2);
            let moved = show
                && (old.left != rect.left
                    || old.top != rect.top
                    || old.right != rect.right
                    || old.bottom != rect.bottom);
            if !moved && was_visible == show {
                continue;
            }
            let mut flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOCOPYBITS;
            if owned_button(control) {
                // These HWNDs supply input/accessibility, not separate pixels.
                // Moving them must not clear/copy portions of the parent image.
                flags |= SWP_NOREDRAW;
            }
            if !moved {
                flags |= SWP_NOMOVE | SWP_NOSIZE;
            }
            if was_visible != show {
                flags |= if show { SWP_SHOWWINDOW } else { SWP_HIDEWINDOW };
            }
            for area in [
                if was_visible { Some(old) } else { None },
                if show { Some(rect) } else { None },
            ]
            .into_iter()
            .flatten()
            {
                if dirty_any {
                    let prev = dirty;
                    UnionRect(&mut dirty, &prev, &area);
                } else {
                    dirty = area;
                    dirty_any = true;
                }
            }
            RemovePropW(control, wide("ptools.record.hover").as_ptr());
            updates.push((control, rect, flags));
        }
        if updates.is_empty() {
            return;
        }
        let tooltip = (*data(hwnd)).tooltip;
        if !tooltip.is_null() {
            SendMessageW(tooltip, TTM_POP, 0, 0);
        }
        let mut batch = BeginDeferWindowPos(updates.len() as i32);
        if !batch.is_null() {
            for &(control, rect, flags) in &updates {
                batch = DeferWindowPos(
                    batch,
                    control,
                    null_mut(),
                    rect.left,
                    rect.top,
                    rect.right - rect.left,
                    rect.bottom - rect.top,
                    flags,
                );
                if batch.is_null() {
                    break;
                }
            }
        }
        if batch.is_null() {
            for &(control, rect, flags) in &updates {
                SetWindowPos(
                    control,
                    null_mut(),
                    rect.left,
                    rect.top,
                    rect.right - rect.left,
                    rect.bottom - rect.top,
                    flags,
                );
            }
        } else {
            EndDeferWindowPos(batch);
        }
        if dirty_any {
            RedrawWindow(hwnd, &dirty, null_mut(), RDW_INVALIDATE | RDW_NOCHILDREN);
        }
    }
}
unsafe fn label_control(hwnd: HWND, id: i32, label: &str) {
    unsafe {
        let control = GetDlgItem(hwnd, id);
        if text(control) != label {
            let deferred = owned_button(control) && IsWindowVisible(control) != 0;
            if deferred {
                SendMessageW(control, WM_SETREDRAW, 0, 0);
            }
            SetWindowTextW(control, wide(label).as_ptr());
            if deferred {
                SendMessageW(control, WM_SETREDRAW, 1, 0);
            }
        }
    }
}
pub(super) unsafe fn layout(hwnd: HWND) {
    unsafe {
        let value = &mut *data(hwnd);
        let rect = client(hwnd);
        let unit = |v| s(hwnd, v);
        let setup = value.stage == Stage::Setup;
        let editor = value.stage == Stage::Editor;
        let hud = !setup && !editor;
        let geo = geometry(hwnd);
        let mut controls = vec![
            (
                900,
                r(
                    rect.right - unit(38),
                    unit(5),
                    rect.right - unit(8),
                    unit(35),
                ),
                editor,
            ),
            (
                201,
                r(unit(16), geo.footer, unit(48), geo.footer + unit(32)),
                editor,
            ),
            (210, r(unit(124), unit(6), unit(156), unit(38)), hud),
            (211, r(unit(164), unit(6), unit(196), unit(38)), hud),
            (
                400,
                r(
                    unit(16),
                    geo.track.top - unit(14),
                    unit(48),
                    geo.track.top + unit(18),
                ),
                editor,
            ),
            (
                402,
                r(
                    rect.right - unit(312),
                    geo.footer + unit(2),
                    rect.right - unit(262),
                    geo.footer + unit(32),
                ),
                editor,
            ),
            (
                403,
                r(
                    rect.right - unit(260),
                    geo.footer + unit(2),
                    rect.right - unit(210),
                    geo.footer + unit(32),
                ),
                editor,
            ),
            (
                404,
                r(
                    rect.right - unit(198),
                    geo.footer,
                    rect.right - unit(112),
                    geo.footer + unit(34),
                ),
                editor,
            ),
            (
                405,
                r(
                    rect.right - unit(100),
                    geo.footer,
                    rect.right - unit(16),
                    geo.footer + unit(34),
                ),
                editor,
            ),
            (
                410,
                r(
                    unit(90),
                    geo.footer + unit(2),
                    unit(194),
                    geo.footer + unit(32),
                ),
                editor,
            ),
            (
                411,
                r(
                    unit(238),
                    geo.footer + unit(2),
                    unit(310),
                    geo.footer + unit(32),
                ),
                editor,
            ),
        ];
        for id in [202, 203, 204, 205, 206] {
            controls.push((id, r(0, 0, 1, 1), false));
        }
        panels::layout(hwnd, &mut controls);
        apply_layout(hwnd, &controls);
        EnableWindow(
            GetDlgItem(hwnd, 210),
            matches!(value.stage, Stage::Recording | Stage::Paused) as i32,
        );
        SendMessageW(
            GetDlgItem(hwnd, 203),
            BM_SETCHECK,
            if value.preferences.system_off {
                BST_UNCHECKED
            } else {
                BST_CHECKED
            } as usize,
            0,
        );
        SendMessageW(
            GetDlgItem(hwnd, 204),
            BM_SETCHECK,
            if value.preferences.microphone_off {
                BST_UNCHECKED
            } else {
                BST_CHECKED
            } as usize,
            0,
        );
        label_control(
            hwnd,
            210,
            if value.stage == Stage::Paused {
                "继续录制"
            } else {
                "暂停"
            },
        );
        label_control(
            hwnd,
            400,
            if value.playing.is_some() {
                "暂停"
            } else {
                "播放"
            },
        );
        let property = value
            .selected
            .and_then(|index| value.marks.get(index))
            .map_or(
                if value.tool == 5 {
                    (value.stroke * 4).clamp(8, 64)
                } else if value.tool == 3 {
                    18 + value.stroke * 2
                } else {
                    value.stroke
                },
                |mark| {
                    if mark.mosaic {
                        (value.stroke * 4).clamp(8, 64)
                    } else if mark.mark.tool == Tool::Text {
                        18 + value.stroke * 2
                    } else {
                        value.stroke
                    }
                },
            );
        label_control(hwnd, 326, &format!("{property}px"));
        label_control(
            hwnd,
            410,
            &if value.output_width == value.clip.as_ref().map_or(0, |clip| clip.width) {
                "原始尺寸".into()
            } else {
                format!("{} px", value.output_width)
            },
        );
        label_control(hwnd, 411, &format!("{} fps", value.output_fps));
        for (id, role) in [
            (205, theme::PRIMARY_BUTTON),
            (
                202,
                if value.custom {
                    theme::SECONDARY_BUTTON
                } else {
                    theme::SELECTED_BUTTON
                },
            ),
            (
                402,
                if value.format == Format::Gif {
                    theme::SELECTED_BUTTON
                } else {
                    theme::SECONDARY_BUTTON
                },
            ),
            (
                403,
                if value.format == Format::Mp4 {
                    theme::SELECTED_BUTTON
                } else {
                    theme::SECONDARY_BUTTON
                },
            ),
        ] {
            theme::button(GetDlgItem(hwnd, id), role);
        }
        for (id, checked) in [
            (201, value.custom),
            (202, !value.custom),
            (402, value.format == Format::Gif),
            (403, value.format == Format::Mp4),
        ] {
            let control = GetDlgItem(hwnd, id);
            let state = if checked { BST_CHECKED } else { BST_UNCHECKED };
            if SendMessageW(control, BM_GETCHECK, 0, 0) != state as isize {
                SendMessageW(control, BM_SETCHECK, state as usize, 0);
            }
        }
        label_control(hwnd, 404, "复制");
        label_control(hwnd, 201, "重新录制");
        for id in [
            201, 308, 407, 430, 300, 301, 302, 303, 304, 305, 306, 307, 320, 321, 322, 323, 324,
            325, 326, 327, 400, 402, 403, 404, 405, 410, 411,
        ] {
            let enabled = value.export.is_none()
                && match id {
                    306 => !value.undo.is_empty(),
                    307 => !value.redo.is_empty(),
                    327 => value.selected.is_some(),
                    _ => true,
                };
            let control = GetDlgItem(hwnd, id);
            if (IsWindowEnabled(control) != 0) != enabled {
                let deferred = owned_button(control) && IsWindowVisible(control) != 0;
                if deferred {
                    SendMessageW(control, WM_SETREDRAW, 0, 0);
                }
                EnableWindow(control, enabled as i32);
                if deferred {
                    SendMessageW(control, WM_SETREDRAW, 1, 0);
                }
            }
        }
        let paint_state = [
            value.tool as u64,
            value.color as u64,
            value.stroke as u64,
            value.selected.unwrap_or(usize::MAX) as u64,
            value.undo.len() as u64,
            value.redo.len() as u64,
            value.playing.is_some() as u64,
            value.panel as u64,
            value.export.is_some() as u64,
        ];
        if value.controls_paint_state != Some(paint_state) {
            value.controls_paint_state = Some(paint_state);
            for id in (300..=308).chain(320..=327).chain([407]) {
                invalidate(GetDlgItem(hwnd, id));
            }
        }
    }
}
pub(super) unsafe fn text_at(
    dc: HDC,
    font: HFONT,
    text: &str,
    mut rect: RECT,
    color: u32,
    flags: u32,
) {
    unsafe {
        let saved = SaveDC(dc);
        SelectObject(dc, font);
        SetTextColor(dc, color);
        SetBkMode(dc, TRANSPARENT as i32);
        theme::draw_text(dc, wide(text).as_ptr(), -1, &mut rect, flags | DT_NOPREFIX);
        RestoreDC(dc, saved);
    }
}
pub(super) fn time(frame: u32) -> String {
    let seconds = frame / 15;
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}
unsafe fn image_rect(hwnd: HWND) -> RECT {
    unsafe {
        let geo = geometry(hwnd);
        let value = &*data(hwnd);
        let Some(clip) = &value.clip else {
            return geo.preview;
        };
        let width = geo.preview.right - geo.preview.left;
        let height = geo.preview.bottom - geo.preview.top;
        let scale = (width as f64 / clip.width as f64).min(height as f64 / clip.height as f64);
        let w = (clip.width as f64 * scale).round() as i32;
        let h = (clip.height as f64 * scale).round() as i32;
        let x = geo.preview.left + (width - w) / 2;
        let y = geo.preview.top + (height - h) / 2;
        r(x, y, x + w, y + h)
    }
}
pub(super) unsafe fn paint(hwnd: HWND, message: u32, w: WPARAM) {
    unsafe {
        let value = &*data(hwnd);
        let mut ps = PAINTSTRUCT::default();
        let target = if message == WM_PAINT {
            BeginPaint(hwnd, &mut ps)
        } else {
            w as HDC
        };
        let clip_state = SaveDC(target);
        let mut child = GetWindow(hwnd, GW_CHILD);
        while !child.is_null() {
            if IsWindowVisible(child) != 0 && !owned_button(child) {
                let mut rect = RECT::default();
                GetWindowRect(child, &mut rect);
                MapWindowPoints(null_mut(), hwnd, (&mut rect as *mut RECT).cast(), 2);
                ExcludeClipRect(target, rect.left, rect.top, rect.right, rect.bottom);
            }
            child = GetWindow(child, GW_HWNDNEXT);
        }
        let glass = theme::GlassPaint::new(hwnd, target);
        let dc = glass.dc();
        let rect = client(hwnd);
        // Empty backdrop pixels must retain coverage for rendering and hit testing.
        theme::fill(dc, &rect, theme::BACKGROUND);
        let unit = |v| s(hwnd, v);
        if value.stage == Stage::Editor {
            theme::fill(dc, &r(0, 0, rect.right, unit(38)), theme::SURFACE);
            theme::fill(
                dc,
                &r(0, rect.bottom - unit(60), rect.right, rect.bottom),
                theme::SURFACE,
            );
        }
        let title = match value.stage {
            Stage::Setup => "录屏",
            Stage::Editor => "录屏预览",
            Stage::Paused => "录制已暂停",
            Stage::Countdown => "准备录制",
            Stage::Preparing => "正在准备",
            Stage::Recording => "正在录制",
        };
        if value.stage == Stage::Editor {
            text_at(
                dc,
                value.font,
                title,
                r(unit(20), unit(8), rect.right - unit(100), unit(38)),
                theme::TEXT,
                DT_SINGLELINE | DT_VCENTER,
            );
        }
        if value.stage == Stage::Setup {
            text_at(
                dc,
                value.small,
                "Ctrl+4",
                r(
                    rect.right - unit(108),
                    unit(8),
                    rect.right - unit(48),
                    unit(38),
                ),
                theme::MUTED,
                DT_SINGLELINE | DT_VCENTER | DT_RIGHT,
            );
            let dimensions = format!(
                "{} · {} × {}",
                if value.custom {
                    "自选区域"
                } else {
                    "整个屏幕"
                },
                value.region.right - value.region.left,
                value.region.bottom - value.region.top
            );
            text_at(
                dc,
                value.small,
                &dimensions,
                r(unit(22), unit(106), rect.right - unit(20), unit(136)),
                theme::MUTED,
                DT_SINGLELINE | DT_VCENTER,
            );
            if value.status.is_empty() {
                text_at(
                    dc,
                    value.small,
                    "录完再选 GIF 或 MP4",
                    r(unit(20), unit(182), rect.right - unit(20), unit(212)),
                    theme::MUTED,
                    DT_SINGLELINE | DT_VCENTER,
                );
            } else {
                text_at(
                    dc,
                    value.small,
                    &value.status,
                    r(
                        unit(20),
                        unit(179),
                        rect.right - unit(20),
                        rect.bottom - unit(62),
                    ),
                    theme::DANGER,
                    DT_WORDBREAK,
                );
            }
        } else if value.stage == Stage::Editor {
            let geo = geometry(hwnd);
            let image_rect = image_rect(hwnd);
            theme::rounded(dc, geo.preview, unit(10), theme::SURFACE, None);
            if let Some(image) = &value.rendered {
                draw_image(
                    dc,
                    image,
                    [
                        image_rect.left,
                        image_rect.top,
                        image_rect.right - image_rect.left,
                        image_rect.bottom - image_rect.top,
                    ],
                );
            } else {
                text_at(
                    dc,
                    value.small,
                    "正在读取画面…",
                    geo.preview,
                    theme::MUTED,
                    DT_SINGLELINE | DT_CENTER | DT_VCENTER,
                );
            }
            if let Some(index) = value.selected
                && let Some(mark) = value.marks.get(index)
            {
                let b = model::bounds(&mark.mark);
                if let Some(clip) = &value.clip {
                    let x = |n: i32| {
                        image_rect.left
                            + (n as i64 * (image_rect.right - image_rect.left) as i64
                                / clip.width as i64) as i32
                    };
                    let y = |n: i32| {
                        image_rect.top
                            + (n as i64 * (image_rect.bottom - image_rect.top) as i64
                                / clip.height as i64) as i32
                    };
                    let outline = r(
                        x(b[0]) - unit(3),
                        y(b[1]) - unit(3),
                        x(b[2]) + unit(3),
                        y(b[3]) + unit(3),
                    );
                    theme::frame(dc, &outline, theme::ACCENT);
                }
            }
            if let Some(clip) = &value.clip {
                let range = value.active_range();
                let last = clip.frames.saturating_sub(1).max(1);
                let x = |frame: u32| {
                    geo.track.left
                        + (frame as i64 * (geo.track.right - geo.track.left) as i64 / last as i64)
                            as i32
                };
                theme::rounded(
                    dc,
                    r(
                        geo.track.left,
                        geo.track.top,
                        geo.track.right,
                        geo.track.bottom,
                    ),
                    unit(2),
                    theme::BORDER,
                    None,
                );
                theme::rounded(
                    dc,
                    r(
                        geo.track.left,
                        geo.track.top,
                        x(value.current).max(geo.track.left + 1),
                        geo.track.bottom,
                    ),
                    unit(2),
                    theme::ACCENT,
                    None,
                );
                for (frame, color, offset) in [
                    (range.start, theme::ACCENT, -4),
                    (range.end, theme::rgb(20, 135, 146), 4),
                ] {
                    let x = x(frame);
                    let points = [
                        POINT {
                            x: x + unit(offset) - unit(6),
                            y: geo.track.top - unit(16),
                        },
                        POINT {
                            x: x + unit(offset) + unit(6),
                            y: geo.track.top - unit(16),
                        },
                        POINT {
                            x,
                            y: geo.track.top - unit(5),
                        },
                    ];
                    let brush = CreateSolidBrush(color);
                    let old = SelectObject(dc, brush);
                    let pen = SelectObject(dc, GetStockObject(NULL_PEN));
                    Polygon(dc, points.as_ptr(), 3);
                    SelectObject(dc, pen);
                    SelectObject(dc, old);
                    DeleteObject(brush);
                }
                let dot = x(value.current);
                let brush = CreateSolidBrush(theme::ACCENT);
                let old = SelectObject(dc, brush);
                let pen = SelectObject(dc, GetStockObject(NULL_PEN));
                Ellipse(
                    dc,
                    dot - unit(5),
                    geo.track.top - unit(4),
                    dot + unit(5),
                    geo.track.top + unit(6),
                );
                SelectObject(dc, pen);
                SelectObject(dc, old);
                DeleteObject(brush);
                text_at(
                    dc,
                    value.small,
                    &time(value.current),
                    r(
                        rect.right - unit(78),
                        geo.track.top - unit(12),
                        rect.right - unit(16),
                        geo.track.top + unit(16),
                    ),
                    theme::TEXT,
                    DT_SINGLELINE | DT_VCENTER,
                );
                text_at(
                    dc,
                    value.small,
                    &format!("{} × {} · {}", clip.width, clip.height, time(clip.frames)),
                    r(
                        rect.right - unit(230),
                        unit(8),
                        rect.right - unit(54),
                        unit(38),
                    ),
                    theme::MUTED,
                    DT_SINGLELINE | DT_RIGHT | DT_VCENTER,
                );
            }
            let status = if value.export.is_some() {
                format!("导出 {}%", value.export_progress)
            } else if !value.status.is_empty() {
                value.status.clone()
            } else {
                String::new()
            };
            text_at(
                dc,
                value.small,
                &status,
                r(unit(108), unit(8), rect.right - unit(242), unit(38)),
                theme::MUTED,
                DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
            );
            panels::draw(hwnd, dc);
            for (label, box_) in [
                (
                    "尺寸",
                    r(unit(60), geo.footer, unit(88), geo.footer + unit(34)),
                ),
                (
                    "帧率",
                    r(unit(208), geo.footer, unit(236), geo.footer + unit(34)),
                ),
            ] {
                text_at(
                    dc,
                    value.small,
                    label,
                    box_,
                    theme::MUTED,
                    DT_SINGLELINE | DT_VCENTER,
                );
            }
        } else {
            let status = match value.stage {
                Stage::Countdown => format!("{} 秒后开始", value.countdown),
                Stage::Preparing => "准备录制…".into(),
                Stage::Paused => format!("{} 暂停", time(value.recorded)),
                _ => time(value.recorded),
            };
            let color = if value.stage == Stage::Recording {
                theme::DANGER
            } else {
                theme::MUTED
            };
            theme::rounded(
                dc,
                r(unit(14), unit(19), unit(20), unit(25)),
                unit(3),
                color,
                None,
            );
            text_at(
                dc,
                value.font,
                &status,
                r(unit(28), unit(6), unit(120), unit(38)),
                theme::TEXT,
                DT_SINGLELINE | DT_VCENTER,
            );
            theme::fill(
                dc,
                &r(unit(118), unit(12), unit(119), unit(32)),
                theme::BORDER,
            );
        }
        if !theme::has_native_frame(hwnd) {
            theme::window_outline(dc, rect, unit(12));
        }
        let mut child = GetWindow(hwnd, GW_CHILD);
        while !child.is_null() {
            if IsWindowVisible(child) != 0 && owned_button(child) {
                let mut rect = RECT::default();
                GetWindowRect(child, &mut rect);
                MapWindowPoints(null_mut(), hwnd, (&mut rect as *mut RECT).cast(), 2);
                let state = SendMessageW(child, BM_GETSTATE, 0, 0) as u32;
                let item = DRAWITEMSTRUCT {
                    CtlType: ODT_BUTTON,
                    CtlID: GetDlgCtrlID(child) as u32,
                    hwndItem: child,
                    hDC: dc,
                    rcItem: rect,
                    itemState: if state & BST_PUSHED != 0 {
                        ODS_SELECTED
                    } else {
                        0
                    } | if GetFocus() == child { ODS_FOCUS } else { 0 }
                        | if IsWindowEnabled(child) == 0 {
                            ODS_DISABLED
                        } else {
                            0
                        },
                    ..zeroed()
                };
                draw_button(hwnd, &item);
            }
            child = GetWindow(child, GW_HWNDNEXT);
        }
        glass.finish();
        RestoreDC(target, clip_state);
        if message == WM_PAINT {
            EndPaint(hwnd, &ps);
        }
    }
}
pub(super) unsafe fn draw_native_button(hwnd: HWND, item: &DRAWITEMSTRUCT) {
    unsafe {
        // BUTTON may request an immediate pressed/focus paint outside WM_PAINT.
        // Honor that DC as well as the parent's atomic layout paint.
        let paint = theme::GlassPaint::region(item.hwndItem, item.hDC, item.rcItem);
        let draw = DRAWITEMSTRUCT {
            hDC: paint.dc(),
            ..*item
        };
        draw_button(hwnd, &draw);
        paint.finish();
    }
}
unsafe fn draw_button(hwnd: HWND, item: &DRAWITEMSTRUCT) {
    unsafe {
        let value = &*data(hwnd);
        let dc = item.hDC;
        let rect = item.rcItem;
        let id = item.CtlID as usize;
        let hover = GetPropW(item.hwndItem, wide("ptools.record.hover").as_ptr()) as usize != 0;
        let selected = if id == 210 {
            value.stage == Stage::Paused
        } else if (300..306).contains(&id) {
            value.tool == id - 300
        } else {
            false
        };
        let background = if id == 404 {
            if hover {
                theme::ACCENT_HOVER
            } else {
                theme::ACCENT
            }
        } else if item.itemState & ODS_SELECTED != 0 || hover || selected {
            theme::SELECTION
        } else {
            theme::BACKGROUND
        };
        theme::rounded(dc, rect, s(hwnd, 6), background, None);
        let ink = if item.itemState & ODS_DISABLED != 0 {
            theme::DISABLED
        } else if id == 404 {
            theme::BACKGROUND
        } else if selected {
            theme::ACCENT
        } else {
            theme::TEXT
        };
        if [410, 411].contains(&id) {
            text_at(
                dc,
                value.font,
                &text(item.hwndItem),
                r(
                    rect.left + s(hwnd, 10),
                    rect.top,
                    rect.right - s(hwnd, 24),
                    rect.bottom,
                ),
                ink,
                DT_SINGLELINE | DT_VCENTER,
            );
            let pen = CreatePen(PS_SOLID, s(hwnd, 1).max(1), ink);
            let old = SelectObject(dc, pen);
            let cx = rect.right - s(hwnd, 13);
            let cy = (rect.top + rect.bottom) / 2;
            let points = [
                POINT {
                    x: cx - s(hwnd, 3),
                    y: cy - s(hwnd, 1),
                },
                POINT {
                    x: cx,
                    y: cy + s(hwnd, 2),
                },
                POINT {
                    x: cx + s(hwnd, 3),
                    y: cy - s(hwnd, 1),
                },
            ];
            Polyline(dc, points.as_ptr(), 3);
            SelectObject(dc, old);
            DeleteObject(pen);
        } else if [201, 210, 211, 326, 400, 407, 327, 308, 404, 405].contains(&id) {
            let kind = match id {
                201 => "refresh",
                210 => {
                    if value.stage == Stage::Paused {
                        "play"
                    } else {
                        "pause"
                    }
                }
                211 => "close",
                400 => {
                    if value.playing.is_some() {
                        "pause"
                    } else {
                        "play"
                    }
                }
                327 => "trash",
                308 => "layers",
                404 => "copy",
                405 => "download",
                _ => "",
            };
            if [404, 405].contains(&id) {
                SelectObject(dc, value.font);
                let label = text(item.hwndItem);
                theme::icon_label(dc, rect, kind, &label, s(hwnd, 15), s(hwnd, 6), ink);
            } else if id == 407 || id == 326 {
                text_at(
                    dc,
                    value.small,
                    &text(item.hwndItem),
                    rect,
                    theme::MUTED,
                    DT_SINGLELINE | DT_CENTER | DT_VCENTER,
                );
            } else {
                theme::icon(
                    dc,
                    r(
                        rect.left + s(hwnd, 7),
                        rect.top + s(hwnd, 7),
                        rect.right - s(hwnd, 7),
                        rect.bottom - s(hwnd, 7),
                    ),
                    kind,
                    ink,
                );
            }
        } else if id == 305 {
            theme::icon(
                dc,
                r(
                    rect.left + s(hwnd, 7),
                    rect.top + s(hwnd, 7),
                    rect.right - s(hwnd, 7),
                    rect.bottom - s(hwnd, 7),
                ),
                "mosaic-grid",
                ink,
            );
        } else if (300..308).contains(&id) {
            toolbar::icon(
                dc,
                TOOLS[id - 300],
                rect,
                ink,
                GetDpiForWindow(hwnd) as i32 * 3 / 4,
            );
        } else if (320..326).contains(&id) {
            let color = toolbar::COLORS[id - 320];
            theme::rounded(
                dc,
                r(
                    rect.left + s(hwnd, 4),
                    rect.top + s(hwnd, 4),
                    rect.right - s(hwnd, 4),
                    rect.bottom - s(hwnd, 4),
                ),
                s(hwnd, 8),
                color,
                Some(if color == value.color {
                    theme::TEXT
                } else {
                    theme::BORDER
                }),
            );
        }
        if item.itemState & ODS_FOCUS != 0 {
            theme::frame(
                dc,
                &r(rect.left + 1, rect.top + 1, rect.right - 1, rect.bottom - 1),
                theme::ACCENT,
            );
        }
    }
}
unsafe extern "system" fn hover_proc(
    hwnd: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        match message {
            WM_PAINT => {
                // The parent already painted these pixels. Acquiring an empty
                // child DC would commit an intermediate Acrylic surface.
                ValidateRect(hwnd, null());
                return 0;
            }
            WM_ERASEBKGND => return 1,
            WM_SETFOCUS | WM_KILLFOCUS | WM_ENABLE | BM_SETSTATE => invalidate(hwnd),
            WM_MOUSEMOVE => {
                if GetPropW(hwnd, wide("ptools.record.hover").as_ptr()).is_null() {
                    SetPropW(hwnd, wide("ptools.record.hover").as_ptr(), 1usize as HANDLE);
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    TrackMouseEvent(&mut track);
                    invalidate(hwnd);
                }
            }
            WM_MOUSELEAVE => {
                RemovePropW(hwnd, wide("ptools.record.hover").as_ptr());
                invalidate(hwnd);
            }
            WM_NCDESTROY => {
                RemoveWindowSubclass(hwnd, Some(hover_proc), 1);
            }
            _ => {}
        }
        DefSubclassProc(hwnd, message, w, l)
    }
}
unsafe fn frame_at(hwnd: HWND, x: i32) -> u32 {
    unsafe {
        let geo = geometry(hwnd);
        let value = &*data(hwnd);
        let last = value
            .clip
            .as_ref()
            .map_or(0, |clip| clip.frames.saturating_sub(1));
        (((x - geo.track.left).clamp(0, geo.track.right - geo.track.left) as u64 * last as u64
            + (geo.track.right - geo.track.left) as u64 / 2)
            / (geo.track.right - geo.track.left).max(1) as u64) as u32
    }
}
unsafe fn image_point(hwnd: HWND, point: [i32; 2]) -> [i32; 2] {
    unsafe {
        let rect = image_rect(hwnd);
        let value = &*data(hwnd);
        let clip = value.clip.as_ref().unwrap();
        [
            ((point[0] - rect.left) as i64 * clip.width as i64
                / (rect.right - rect.left).max(1) as i64)
                .clamp(0, clip.width.saturating_sub(1) as i64) as i32,
            ((point[1] - rect.top) as i64 * clip.height as i64
                / (rect.bottom - rect.top).max(1) as i64)
                .clamp(0, clip.height.saturating_sub(1) as i64) as i32,
        ]
    }
}
pub(super) unsafe fn mouse(hwnd: HWND, message: u32, l: LPARAM) {
    unsafe {
        let value = &mut *data(hwnd);
        if value.stage != Stage::Editor || value.export.is_some() {
            return;
        }
        let p = point(l);
        let geo = geometry(hwnd);
        if panels::scroll_mouse(hwnd, message, p) {
            return;
        }
        if message == WM_LBUTTONDOWN
            && (contains(geo.rail, p) || (value.panel != Panel::None && contains(geo.side, p)))
        {
            return;
        }
        if message == WM_LBUTTONDOWN {
            finish_text(hwnd, true);
            let value = &mut *data(hwnd);
            SetFocus(hwnd);
            if p[0] >= geo.track.left - s(hwnd, 10)
                && p[0] <= geo.track.right + s(hwnd, 10)
                && p[1] >= geo.track.top - s(hwnd, 24)
                && p[1] <= geo.track.bottom + s(hwnd, 14)
            {
                value.stop_playing();
                let range = value.active_range();
                let last = value.clip.as_ref().unwrap().frames.saturating_sub(1).max(1);
                let x = |frame| {
                    geo.track.left
                        + (frame as u64 * (geo.track.right - geo.track.left) as u64 / last as u64)
                            as i32
                };
                let start = (p[0] - x(range.start) + s(hwnd, 4)).abs();
                let end = (p[0] - x(range.end) - s(hwnd, 4)).abs();
                value.drag = Some(
                    if p[1] < geo.track.top - s(hwnd, 3)
                        && (start <= s(hwnd, 10) || end <= s(hwnd, 10))
                    {
                        if !value.editing_clip_range() && value.selected.is_some() {
                            value.remember();
                        } else {
                            value.status.clear();
                        }
                        if let (Some(frame), Some(image)) = (value.decoded_frame, &value.image)
                            && frame == value.current
                        {
                            value.boundary_origin = Some((frame, image.clone()));
                        }
                        Drag::Boundary(if start < end || (start == end && p[0] < x(range.start)) {
                            Boundary::Start
                        } else {
                            Boundary::End
                        })
                    } else {
                        Drag::Playhead
                    },
                );
                SetCapture(hwnd);
            } else if contains(image_rect(hwnd), p) && value.playing.is_none() {
                let point = image_point(hwnd, p);
                if value.tool == 0 {
                    let hit = value
                        .marks
                        .iter()
                        .enumerate()
                        .rev()
                        .find(|(_, mark)| {
                            mark.range[0] <= value.current && value.current <= mark.range[1] && {
                                let b = model::bounds(&mark.mark);
                                point[0] >= b[0] - 8
                                    && point[0] <= b[2] + 8
                                    && point[1] >= b[1] - 8
                                    && point[1] <= b[3] + 8
                            }
                        })
                        .map(|(index, _)| index);
                    value.selected = hit;
                    value.panel_scroll = 0;
                    value.panel = if hit.is_some() {
                        Panel::Tool
                    } else {
                        Panel::None
                    };
                    if let Some(index) = hit {
                        value.color = value.marks[index].mark.color;
                        value.stroke = value.marks[index].mark.width;
                        value.remember();
                        value.drag =
                            Some(Drag::Move(point, value.marks[index].mark.points.clone()));
                        SetCapture(hwnd);
                    }
                } else if value.tool == 3 {
                    let edit = child(
                        hwnd,
                        "EDIT",
                        "",
                        ES_MULTILINE as u32 | ES_AUTOVSCROLL as u32 | WS_BORDER,
                        701,
                        [
                            p[0],
                            p[1],
                            s(hwnd, 240).min(geo.preview.right - p[0]),
                            s(hwnd, 72).min(geo.preview.bottom - p[1]),
                        ],
                    );
                    SendMessageW(edit, WM_SETFONT, value.font as usize, 1);
                    SetWindowSubclass(edit, Some(text_proc), 1, hwnd as usize);
                    value.text_edit = Some(TextEdit {
                        hwnd: edit,
                        point,
                        index: None,
                        composing: false,
                    });
                    SetFocus(edit);
                } else {
                    value.remember();
                    let range = value.active_range();
                    let tool = match value.tool {
                        1 => Tool::Arrow,
                        2 | 5 => Tool::Rect,
                        _ => Tool::Pen,
                    };
                    value.marks.push(TimedMark {
                        mark: Mark {
                            tool,
                            points: vec![point, point],
                            text: String::new(),
                            color: value.color,
                            width: value.stroke,
                        },
                        range: [range.start, range.end],
                        mosaic: value.tool == 5,
                    });
                    value.selected = Some(value.marks.len() - 1);
                    value.drag = Some(Drag::Draw);
                    SetCapture(hwnd);
                }
                ui::layout(hwnd);
                invalidate(hwnd);
                return;
            } else {
                value.selected = None;
                value.panel = Panel::None;
                value.range = Range::full(value.clip.as_ref().unwrap().frames);
                value.seek(value.current);
                ui::layout(hwnd);
                invalidate(hwnd);
                return;
            }
        }
        let value = &mut *data(hwnd);
        if message == WM_MOUSEMOVE || message == WM_LBUTTONDOWN {
            match &value.drag {
                Some(Drag::Boundary(boundary)) => {
                    let mut range = value.active_range();
                    let frame = range.drag(
                        *boundary,
                        frame_at(hwnd, p[0]),
                        value.current,
                        value.clip.as_ref().unwrap().frames - 1,
                    );
                    value.set_range(range);
                    value.temporary = Some(frame);
                    value.request_frame(frame);
                }
                Some(Drag::Playhead) => value.seek(frame_at(hwnd, p[0])),
                Some(Drag::Draw) => {
                    if let Some(mark) = value.marks.last_mut() {
                        let point = image_point(hwnd, p);
                        if mark.mark.tool == Tool::Pen {
                            if mark.mark.points.last() != Some(&point) {
                                mark.mark.points.push(point);
                            }
                        } else {
                            *mark.mark.points.last_mut().unwrap() = point;
                        }
                        value.rebuild();
                    }
                }
                Some(Drag::Move(start, original)) => {
                    if let Some(index) = value.selected {
                        let point = image_point(hwnd, p);
                        let dx = point[0] - start[0];
                        let dy = point[1] - start[1];
                        let bounds = model::bounds(&Mark {
                            tool: value.marks[index].mark.tool,
                            points: original.clone(),
                            text: value.marks[index].mark.text.clone(),
                            color: 0,
                            width: 1,
                        });
                        let clip = value.clip.as_ref().unwrap();
                        let dx =
                            dx.clamp(-bounds[0], (clip.width as i32 - bounds[2]).max(-bounds[0]));
                        let dy =
                            dy.clamp(-bounds[1], (clip.height as i32 - bounds[3]).max(-bounds[1]));
                        value.marks[index].mark.points =
                            original.iter().map(|p| [p[0] + dx, p[1] + dy]).collect();
                        value.rebuild();
                    }
                }
                _ => {}
            }
            if value.drag.is_some() {
                invalidate(hwnd);
            }
        }
        if (message == WM_LBUTTONUP || message == WM_CAPTURECHANGED)
            && let Some(drag) = value.drag.take()
        {
            if matches!(drag, Drag::Boundary(_)) {
                value.temporary = None;
                if let Some((frame, image)) = value.boundary_origin.take() {
                    value.decoded_frame = Some(frame);
                    value.image = Some(image);
                }
                value.request_frame(value.current);
            }
            value.rebuild();
            ReleaseCapture();
            ui::layout(hwnd);
            invalidate(hwnd);
        }
    }
}
unsafe extern "system" fn text_proc(
    hwnd: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    parent: usize,
) -> LRESULT {
    unsafe {
        let root = parent as HWND;
        if let Some(edit) = &mut (*data(root)).text_edit {
            if message == WM_IME_STARTCOMPOSITION {
                edit.composing = true;
            }
            if message == WM_IME_ENDCOMPOSITION {
                edit.composing = false;
            }
            if edit.composing && matches!(message, WM_KEYDOWN | WM_CHAR) {
                return DefSubclassProc(hwnd, message, w, l);
            }
        }
        if message == WM_KEYDOWN && w == VK_ESCAPE as usize {
            finish_text(parent as HWND, false);
            return 0;
        }
        if message == WM_KEYDOWN && w == VK_RETURN as usize && GetKeyState(VK_SHIFT as i32) >= 0 {
            finish_text(parent as HWND, true);
            return 0;
        }
        if message == WM_NCDESTROY {
            RemoveWindowSubclass(hwnd, Some(text_proc), 1);
        }
        DefSubclassProc(hwnd, message, w, l)
    }
}
pub(super) unsafe fn double_click(hwnd: HWND, l: LPARAM) {
    unsafe {
        finish_text(hwnd, true);
        let value = &mut *data(hwnd);
        if value.stage != Stage::Editor || value.export.is_some() || value.playing.is_some() {
            return;
        }
        let Some(index) = value.selected else {
            return;
        };
        if value.marks[index].mark.tool != Tool::Text {
            return;
        }
        let p = point(l);
        let point = value.marks[index].mark.points[0];
        let geo = geometry(hwnd);
        let edit = child(
            hwnd,
            "EDIT",
            &value.marks[index].mark.text,
            ES_MULTILINE as u32 | ES_AUTOVSCROLL as u32 | WS_BORDER,
            701,
            [
                p[0],
                p[1],
                s(hwnd, 280).min(geo.preview.right - p[0]).max(s(hwnd, 100)),
                s(hwnd, 80).min(geo.preview.bottom - p[1]).max(s(hwnd, 40)),
            ],
        );
        SendMessageW(edit, WM_SETFONT, value.font as usize, 1);
        SetWindowSubclass(edit, Some(text_proc), 1, hwnd as usize);
        value.text_edit = Some(TextEdit {
            hwnd: edit,
            point,
            index: Some(index),
            composing: false,
        });
        value.rebuild();
        SetFocus(edit);
        SendMessageW(edit, EM_SETSEL, 0, -1);
        invalidate(hwnd);
    }
}
pub(super) unsafe fn key(hwnd: HWND, key: usize) {
    unsafe {
        let value = &mut *data(hwnd);
        if value.stage == Stage::Setup && key == VK_RETURN as usize {
            let _ = command(hwnd, 205);
            return;
        }
        let control = GetKeyState(VK_CONTROL as i32) < 0;
        let id = if control {
            match key {
                0x5a => Some(306),
                0x59 => Some(307),
                0x43 => Some(404),
                0x53 => Some(405),
                _ => None,
            }
        } else {
            match key {
                0x56 => Some(300),
                0x41 => Some(301),
                0x52 => Some(302),
                0x54 => Some(303),
                0x50 => Some(304),
                0x4d => Some(305),
                key if key == VK_SPACE as usize => Some(400),
                _ => None,
            }
        };
        if value.stage == Stage::Editor {
            if let Some(id) = id {
                if let Err(error) = command(hwnd, id) {
                    (*data(hwnd)).status = error;
                }
            } else if key == VK_LEFT as usize || key == VK_RIGHT as usize {
                value.stop_playing();
                value.seek(if key == VK_LEFT as usize {
                    value.current.saturating_sub(1)
                } else {
                    value.current.saturating_add(1)
                });
                layout(hwnd);
                invalidate(hwnd);
            } else if key == VK_DELETE as usize {
                let _ = command(hwnd, 327);
            } else if key == VK_ESCAPE as usize {
                value.selected = None;
                value.panel = Panel::None;
                value.range = Range::full(value.clip.as_ref().unwrap().frames);
                value.stop_playing();
                value.seek(value.current);
                layout(hwnd);
                invalidate(hwnd);
            }
        } else if key == VK_SPACE as usize
            && matches!(value.stage, Stage::Recording | Stage::Paused)
        {
            let _ = command(hwnd, 210);
        } else if key == VK_RETURN as usize && value.stage == Stage::Setup {
            let _ = command(hwnd, 205);
        } else if key == VK_ESCAPE as usize {
            let _ = command(
                hwnd,
                if value.stage == Stage::Setup {
                    900
                } else {
                    211
                },
            );
        }
    }
}
pub(super) unsafe fn parameter_menu(hwnd: HWND, id: usize) -> Option<u32> {
    unsafe {
        let v = &*data(hwnd);
        let labels: &[&str] = if id == 410 {
            &["原始尺寸", "1280 px", "960 px", "640 px"]
        } else {
            &["15 fps", "10 fps", "5 fps"]
        };
        let current = if id == 410 {
            if v.clip
                .as_ref()
                .is_some_and(|clip| v.output_width == clip.width)
            {
                0
            } else {
                match v.output_width {
                    1280 => 1,
                    960 => 2,
                    640 => 3,
                    _ => 0,
                }
            }
        } else {
            match v.output_fps {
                15 => 0,
                10 => 1,
                _ => 2,
            }
        };
        let menu = CreatePopupMenu();
        for (i, label) in labels.iter().enumerate() {
            theme::menu_item(
                menu,
                i + 1,
                label,
                "",
                i == current,
                true,
                false,
                GetDpiForWindow(hwnd),
                false,
            );
        }
        let mut rect = RECT::default();
        GetWindowRect(GetDlgItem(hwnd, id as i32), &mut rect);
        let chosen = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_LEFTALIGN | TPM_BOTTOMALIGN,
            rect.left,
            rect.top,
            0,
            hwnd,
            null(),
        ) as u32;
        DestroyMenu(menu);
        theme::menu_clear();
        chosen.checked_sub(1)
    }
}
pub(super) unsafe fn save_dialog(hwnd: HWND, format: Format) -> Option<PathBuf> {
    unsafe {
        let mut file = vec![0u16; 32768];
        let default = wide(&format!("录屏.{}", format.extension()));
        file[..default.len()].copy_from_slice(&default);
        let filter = wide(if format == Format::Gif {
            "GIF 动图\0*.gif\0\0"
        } else {
            "MP4 视频\0*.mp4\0\0"
        });
        let extension = wide(format.extension());
        let mut dialog: OPENFILENAMEW = zeroed();
        dialog.lStructSize = size_of::<OPENFILENAMEW>() as u32;
        dialog.hwndOwner = hwnd;
        dialog.lpstrFilter = filter.as_ptr();
        dialog.lpstrFile = file.as_mut_ptr();
        dialog.nMaxFile = file.len() as u32;
        dialog.lpstrDefExt = extension.as_ptr();
        dialog.Flags = OFN_OVERWRITEPROMPT | OFN_NOCHANGEDIR;
        if GetSaveFileNameW(&mut dialog) == 0 {
            return None;
        }
        let mut path = PathBuf::from(String::from_utf16_lossy(
            &file[..file.iter().position(|value| *value == 0).unwrap_or(0)],
        ));
        if !path
            .extension()
            .and_then(|value| value.to_str())
            .is_some_and(|value| value.eq_ignore_ascii_case(format.extension()))
        {
            path.set_extension(format.extension());
            if path.exists() && !confirm(hwnd, &format!("覆盖 {}？", path.display())) {
                return None;
            }
        }
        Some(path)
    }
}
pub(super) fn save_file(source: &Path, destination: &Path) -> Result<()> {
    let parent = destination.parent().ok_or("保存路径无效")?;
    let temporary = parent.join(format!(
        ".ptools-{}-{}.tmp",
        std::process::id(),
        ptools_core::now()
    ));
    if temporary.exists() {
        return Err("保存临时文件已存在，请稍后重试".into());
    }
    let result = fs::copy(source, &temporary)
        .map_err(|error| error.to_string())
        .and_then(|_| fs::rename(&temporary, destination).map_err(|error| error.to_string()));
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}
pub(super) unsafe fn copy_file(hwnd: HWND, path: &Path) -> Result<()> {
    unsafe {
        use std::os::windows::ffi::OsStrExt;
        let name: Vec<u16> = path.as_os_str().encode_wide().chain([0, 0]).collect();
        let length = size_of::<DROPFILES>() + name.len() * 2;
        let memory = GlobalAlloc(GMEM_MOVEABLE, length);
        if memory.is_null() {
            return Err("剪贴板内存不足".into());
        }
        let pointer = GlobalLock(memory);
        if pointer.is_null() {
            GlobalFree(memory);
            return Err("无法准备剪贴板".into());
        }
        std::ptr::write(
            pointer.cast::<DROPFILES>(),
            DROPFILES {
                pFiles: size_of::<DROPFILES>() as u32,
                pt: POINT::default(),
                fNC: 0,
                fWide: 1,
            },
        );
        std::ptr::copy_nonoverlapping(
            name.as_ptr().cast::<u8>(),
            pointer.cast::<u8>().add(size_of::<DROPFILES>()),
            name.len() * 2,
        );
        GlobalUnlock(memory);
        if OpenClipboard(hwnd) == 0 {
            GlobalFree(memory);
            return Err("剪贴板正被其他程序占用，请重试".into());
        }
        EmptyClipboard();
        let result = SetClipboardData(15, memory);
        CloseClipboard();
        if result.is_null() {
            GlobalFree(memory);
            return Err("无法复制录屏文件".into());
        }
        Ok(())
    }
}
pub(super) unsafe fn diagnostics(hwnd: HWND) {
    unsafe {
        let value = &*data(hwnd);
        if let Some(session) = &value.session {
            let _ = session.commands.send(Command::Probe);
        }
        let rect = client(hwnd);
        let geo = geometry(hwnd);
        let frame = image_rect(hwnd);
        let range = value.active_range();
        let mut controls = Vec::new();
        let mut button = GetWindow(hwnd, GW_CHILD);
        while !button.is_null() {
            let id = GetDlgCtrlID(button);
            if id > 0 {
                let mut bounds = RECT::default();
                GetWindowRect(button, &mut bounds);
                controls.push(serde_json::json!({"id":id,"label":text(button),"visible":IsWindowVisible(button)!=0,"enabled":IsWindowEnabled(button)!=0,"bounds":[bounds.left,bounds.top,bounds.right,bounds.bottom]}));
            }
            button = GetWindow(button, GW_HWNDNEXT);
        }
        let stage = match value.stage {
            Stage::Setup => "setup",
            Stage::Preparing => "preparing",
            Stage::Countdown => "countdown",
            Stage::Recording => "recording",
            Stage::Paused => "paused",
            Stage::Editor => "editor",
        };
        let selection = if value.selector.is_null() {
            serde_json::Value::Null
        } else {
            let v = &*view(value.selector);
            let bar = toolbar::layout(value.selector, v);
            serde_json::json!({"hwnd":value.selector as usize,"selection":[v.selection.left,v.selection.top,v.selection.right,v.selection.bottom],"start":v.start,"point":v.point,"dragging":v.dragging,"bounds":[bar.bounds.left,bar.bounds.top,bar.bounds.right,bar.bounds.bottom],"buttons":bar.buttons.iter().map(|(id,r)|serde_json::json!({"id":id,"bounds":[r.left,r.top,r.right,r.bottom]})).collect::<Vec<_>>()})
        };
        let report = serde_json::json!({"selector":selection,"frame_visible":IsWindowVisible(value.frame)!=0,"frame_owner":GetWindowLongPtrW(value.frame,GWLP_USERDATA),"countdown_paints":value.countdown_paints,"system_audio":!value.preferences.system_off,"microphone":!value.preferences.microphone_off,"stage":stage,"version":env!("CARGO_PKG_VERSION"),"dpi":GetDpiForWindow(hwnd),"client":[rect.right,rect.bottom],"region":[value.region.left,value.region.top,value.region.right,value.region.bottom],"recorded_frames":value.recorded,"capture":value.diagnostics,"clip":value.clip,"current":value.current,"temporary":value.temporary,"decoded_frame":value.decoded_frame,"range":[range.start,range.end],"trim":[value.trim.start,value.trim.end],"trim_mode":value.editing_clip_range(),"range_target":if value.editing_clip_range(){"clip"}else{"annotation"},"marks":value.marks.iter().map(|mark|serde_json::json!({"range":mark.range,"mosaic":mark.mosaic,"points":mark.mark.points,"text":mark.mark.text})).collect::<Vec<_>>(),"format":value.format.extension(),"exporting":value.export.is_some(),"export_progress":value.export_progress,"status":value.status,"preview":[frame.left,frame.top,frame.right,frame.bottom],"track":[geo.track.left,geo.track.top,geo.track.right,geo.track.bottom],"rail":[geo.rail.left,geo.rail.top,geo.rail.right,geo.rail.bottom],"side":[geo.side.left,geo.side.top,geo.side.right,geo.side.bottom],"panel":match value.panel{Panel::None=>"none",Panel::Tool=>"tool",Panel::Layers=>"layers"},"rail_scroll":value.rail_scroll,"panel_scroll":value.panel_scroll,"finish_hotkey":value.finish_hotkey,"controls":controls});
        let _ = write_json(
            &(*value.app).root.join(".recording-diagnostics.json"),
            &report,
        );
    }
}
