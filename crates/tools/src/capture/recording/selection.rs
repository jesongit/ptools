use super::*;

pub(in super::super) const ACTIONS: [usize; 6] = [202, 203, 204, 206, 100, 9];
pub(in super::super) fn hint(id: usize) -> &'static str {
    match id {
        202 => "当前屏幕 · Ctrl+A",
        203 => "电脑声音 · S · 蓝色表示开启",
        204 => "麦克风 · M · 蓝色表示开启",
        206 => "恢复上次录制",
        100 => "取消 · Esc",
        9 => "开始录制 · Enter",
        _ => "框选录制区域，拖动边缘调整",
    }
}
pub(in super::super) unsafe fn draw(dc: HDC, view: &View, buttons: &[(usize, RECT)], scale: i32) {
    unsafe {
        let value = &*data(view.record_region);
        let s = |v| (v * scale + 48) / 96;
        let saved = SaveDC(dc);
        SelectObject(dc, view.font);
        for &(id, rect) in buttons {
            let active = id == 203 && !value.preferences.system_off
                || id == 204 && !value.preferences.microphone_off;
            let available = toolbar::enabled(view, id);
            if active || id == 9 || view.hover_button == Some(id) && available {
                theme::rounded(
                    dc,
                    RECT {
                        left: rect.left + s(2),
                        top: rect.top + s(2),
                        right: rect.right - s(2),
                        bottom: rect.bottom - s(2),
                    },
                    s(6),
                    if id == 9 && available {
                        theme::ACCENT
                    } else if active {
                        theme::SELECTION
                    } else {
                        theme::SURFACE
                    },
                    None,
                );
            }
            let color = if !toolbar::enabled(view, id) {
                theme::DISABLED
            } else if id == 9 {
                theme::BACKGROUND
            } else if active {
                theme::ACCENT
            } else {
                theme::TEXT
            };
            let icon = match id {
                202 => "monitor",
                203 => "speaker",
                204 => "microphone",
                206 => "history",
                100 => "close",
                9 => "play",
                _ => "",
            };
            if id == 9 {
                theme::icon_label(dc, rect, "play", "录制", s(16), s(5), color);
            } else {
                theme::icon(
                    dc,
                    RECT {
                        left: rect.left + s(7),
                        top: rect.top + s(7),
                        right: rect.right - s(7),
                        bottom: rect.bottom - s(7),
                    },
                    icon,
                    color,
                );
            }
        }
        RestoreDC(dc, saved);
    }
}
pub(in super::super) unsafe fn command(window: HWND, id: usize) -> Result<()> {
    unsafe {
        let ptr = view(window);
        let owner = (*ptr).record_region;
        match id {
            203 | 204 => {
                let value = &mut *data(owner);
                if id == 203 {
                    value.preferences.system_off = !value.preferences.system_off;
                } else {
                    value.preferences.microphone_off = !value.preferences.microphone_off;
                }
                preference(value);
            }
            202 | 20 => {
                let screen = (*ptr).screen.unwrap();
                let mut point = POINT::default();
                GetCursorPos(&mut point);
                let mut info = MONITORINFO {
                    cbSize: size_of::<MONITORINFO>() as u32,
                    ..zeroed()
                };
                GetMonitorInfoW(MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST), &mut info);
                (*ptr).selection = RECT {
                    left: info.rcMonitor.left - screen.left,
                    top: info.rcMonitor.top - screen.top,
                    right: info.rcMonitor.right - screen.left,
                    bottom: info.rcMonitor.bottom - screen.top,
                };
            }
            9 | 205 => {
                let r = (*ptr).selection;
                if r.right - r.left < 4 || r.bottom - r.top < 4 {
                    return Err("请先框选录制区域".into());
                }
                let screen = (*ptr).screen.unwrap();
                let value = &mut *data(owner);
                value.region = RECT {
                    left: r.left + screen.left,
                    top: r.top + screen.top,
                    right: r.right + screen.left,
                    bottom: r.bottom + screen.top,
                };
                value.preferences.region = Some([
                    value.region.left,
                    value.region.top,
                    value.region.right,
                    value.region.bottom,
                ]);
                preference(value);
                super::command(owner, 205)?;
                (*ptr).record_region = null_mut();
                (*data(owner)).selector = null_mut();
                DestroyWindow(window);
                ui::resize_stage(owner, false);
                ShowWindow(owner, SW_SHOWNOACTIVATE);
                frame(owner);
                return Ok(());
            }
            206 => {
                super::command(owner, 206)?;
                (*ptr).record_region = null_mut();
                (*data(owner)).selector = null_mut();
                DestroyWindow(window);
                ShowWindow(owner, SW_SHOW);
                SetForegroundWindow(owner);
                return Ok(());
            }
            100 => {
                DestroyWindow(window);
                return Ok(());
            }
            _ => return Ok(()),
        }
        InvalidateRect(window, null(), 0);
        Ok(())
    }
}
pub(in super::super) unsafe fn menu(window: HWND) {
    unsafe {
        let popup = CreatePopupMenu();
        for id in ACTIONS {
            AppendMenuW(popup, MF_STRING, id, wide(hint(id)).as_ptr());
        }
        let mut p = POINT::default();
        GetCursorPos(&mut p);
        let id = TrackPopupMenu(
            popup,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            p.x,
            p.y,
            0,
            window,
            null(),
        );
        DestroyMenu(popup);
        if id != 0
            && let Err(error) = super::super::command(window, id as usize)
        {
            alert(window, &error);
        }
    }
}

pub(super) unsafe fn frame(owner: HWND) {
    unsafe {
        let value = &mut *data(owner);
        if !value.frame.is_null() {
            return;
        }
        let class = wide("ptools.record.frame");
        let module = GetModuleHandleW(null());
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(frame_proc),
            hInstance: module,
            lpszClassName: class.as_ptr(),
            ..zeroed()
        });
        let r = value.region;
        value.frame = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE,
            class.as_ptr(),
            null(),
            WS_POPUP,
            r.left - 2,
            r.top - 2,
            r.right - r.left + 4,
            r.bottom - r.top + 4,
            owner,
            null_mut(),
            module,
            owner.cast(),
        );
        SetLayeredWindowAttributes(value.frame, theme::rgb(255, 0, 255), 255, LWA_COLORKEY);
        SetWindowDisplayAffinity(value.frame, WDA_EXCLUDEFROMCAPTURE);
        ShowWindow(value.frame, SW_SHOWNOACTIVATE);
        SetWindowPos(
            value.frame,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}
pub(super) unsafe fn close_frame(owner: HWND) {
    unsafe {
        let value = &mut *data(owner);
        if !value.frame.is_null() {
            DestroyWindow(value.frame);
            value.frame = null_mut();
        }
    }
}
unsafe extern "system" fn frame_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if msg == WM_NCCREATE {
            let c = &*(l as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, c.lpCreateParams as isize);
        }
        if msg == WM_NCHITTEST {
            return HTTRANSPARENT as isize;
        }
        if msg == WM_ERASEBKGND {
            return 1;
        }
        if msg == WM_PAINT {
            let mut ps = PAINTSTRUCT::default();
            let target = BeginPaint(hwnd, &mut ps);
            let paint = ps.rcPaint;
            let dc = CreateCompatibleDC(target);
            let bitmap = CreateCompatibleBitmap(
                target,
                (paint.right - paint.left).max(1),
                (paint.bottom - paint.top).max(1),
            );
            let old_bitmap = SelectObject(dc, bitmap);
            SetViewportOrgEx(dc, -paint.left, -paint.top, null_mut());
            let owner = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as HWND;
            if !owner.is_null() && (*data(owner)).stage == Stage::Countdown {
                (*data(owner)).countdown_paints += 1;
            }
            draw_frame(hwnd, dc);
            SetViewportOrgEx(dc, 0, 0, null_mut());
            BitBlt(
                target,
                paint.left,
                paint.top,
                paint.right - paint.left,
                paint.bottom - paint.top,
                dc,
                0,
                0,
                SRCCOPY,
            );
            SelectObject(dc, old_bitmap);
            DeleteObject(bitmap);
            DeleteDC(dc);
            EndPaint(hwnd, &ps);
            return 0;
        }
        if msg == WM_PRINTCLIENT {
            draw_frame(hwnd, w as HDC);
            return 0;
        }
        DefWindowProcW(hwnd, msg, w, l)
    }
}

unsafe fn draw_frame(hwnd: HWND, dc: HDC) {
    unsafe {
        let mut r = RECT::default();
        GetClientRect(hwnd, &mut r);
        theme::fill(dc, &r, theme::ACCENT);
        InflateRect(&mut r, -2, -2);
        theme::fill(dc, &r, theme::rgb(255, 0, 255));
        let owner = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as HWND;
        if !owner.is_null() && IsWindow(owner) != 0 {
            panels::countdown(owner, dc, r);
        }
    }
}

pub(super) unsafe fn render_countdown(owner: HWND) {
    unsafe {
        let v = &*data(owner);
        if v.stage != Stage::Countdown || v.frame.is_null() {
            return;
        }
        let mut r = RECT::default();
        GetClientRect(v.frame, &mut r);
        let mut image = RgbaImage::new(r.right.max(1) as u32, r.bottom.max(1) as u32);
        paint_native(&mut image, |dc| {
            draw_frame(v.frame, dc);
            GdiFlush();
        });
        let _ = image.save((*v.app).root.join(".recording-countdown.png"));
    }
}
