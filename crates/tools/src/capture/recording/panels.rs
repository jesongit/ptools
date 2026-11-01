use super::*;
use ui::{r, s, text_at};
pub(super) const RAIL: [i32; 10] = [300, 302, 301, 303, 304, 305, 306, 307, 401, 308];
pub(super) unsafe fn layout(hwnd: HWND) {
    unsafe {
        let v = &mut *data(hwnd);
        let g = ui::geometry(hwnd);
        let u = |n| s(hwnd, n);
        let visible = v.stage == Stage::Editor && v.playing.is_none();
        let max_scroll = (u(12 + 32 * RAIL.len() as i32) - (g.rail.bottom - g.rail.top)).max(0);
        v.rail_scroll = v.rail_scroll.clamp(0, max_scroll);
        for (i, id) in RAIL.iter().enumerate() {
            let y = g.rail.top + u(6 + i as i32 * 32) - v.rail_scroll;
            let b = r(g.rail.left + u(6), y, g.rail.left + u(38), y + u(32));
            ui::place(
                hwnd,
                *id,
                b,
                visible && b.top >= g.rail.top + u(4) && b.bottom <= g.rail.bottom - u(4),
            );
        }
        let side = g.side;
        let tool = visible && v.panel == Panel::Tool;
        let mosaic = v.selected.is_some_and(|i| v.marks[i].mosaic) || v.tool == 5;
        let body = r(side.left, side.top + u(44), side.right, side.bottom - u(8));
        let total = u(if mosaic { 80 } else { 296 });
        v.panel_scroll = v
            .panel_scroll
            .clamp(0, (total - (body.bottom - body.top)).max(0));
        let scroll = v.panel_scroll;
        for i in 0..6 {
            let x = side.left + u(14);
            let y = body.top + u(i * 36) - scroll;
            let b = r(x, y, x + u(32), y + u(32));
            ui::place(
                hwnd,
                320 + i,
                b,
                tool && !mosaic && b.top >= body.top && b.bottom <= body.bottom,
            );
        }
        let width_y = if mosaic { 0 } else { 220 };
        let b = r(
            side.left + u(6),
            body.top + u(width_y) - scroll,
            side.right - u(6),
            body.top + u(width_y + 32) - scroll,
        );
        ui::place(
            hwnd,
            326,
            b,
            tool && b.top >= body.top && b.bottom <= body.bottom,
        );
        ui::place(
            hwnd,
            407,
            r(
                side.left + u(6),
                side.top + u(6),
                side.right - u(6),
                side.top + u(38),
            ),
            visible && matches!(v.panel, Panel::Tool | Panel::Trim),
        );
        let delete_y = if mosaic { 40 } else { 260 };
        let b = r(
            side.left + u(14),
            body.top + u(delete_y) - scroll,
            side.left + u(46),
            body.top + u(delete_y + 32) - scroll,
        );
        ui::place(
            hwnd,
            327,
            b,
            tool && b.top >= body.top && b.bottom <= body.bottom,
        );
        EnableWindow(
            GetDlgItem(hwnd, 327),
            (v.selected.is_some() && v.export.is_none()) as i32,
        );
        let layers = visible && v.panel == Panel::Layers;
        ui::place(
            hwnd,
            430,
            r(
                side.left + u(6),
                side.top + u(32),
                side.right - u(6),
                side.bottom - u(6),
            ),
            layers,
        );
        if layers {
            let labels = v
                .marks
                .iter()
                .map(|m| {
                    format!(
                        "{}  {}–{}",
                        kind(m),
                        ui::time(m.range[0]),
                        ui::time(m.range[1])
                    )
                })
                .collect::<Vec<_>>();
            let list = GetDlgItem(hwnd, 430);
            if labels != v.layer_labels {
                SendMessageW(list, WM_SETREDRAW, 0, 0);
                SendMessageW(list, LB_RESETCONTENT, 0, 0);
                for label in &labels {
                    SendMessageW(list, LB_ADDSTRING, 0, wide(label).as_ptr() as isize);
                }
                v.layer_labels = labels;
                SendMessageW(list, LB_SETITEMHEIGHT, 0, u(38) as isize);
                SendMessageW(list, WM_SETREDRAW, 1, 0);
                InvalidateRect(list, null(), 0);
            }
            let selected = v.selected.map_or(-1, |i| i as isize);
            if SendMessageW(list, LB_GETCURSEL, 0, 0) != selected {
                SendMessageW(list, LB_SETCURSEL, selected as usize, 0);
            }
        }
    }
}
fn kind(m: &TimedMark) -> &'static str {
    if m.mosaic {
        "马赛克"
    } else {
        match m.mark.tool {
            Tool::Arrow => "箭头",
            Tool::Rect => "矩形",
            Tool::Text => "文字",
            _ => "画笔",
        }
    }
}
pub(super) unsafe fn draw_layer(hwnd: HWND, item: &DRAWITEMSTRUCT) {
    unsafe {
        let v = &*data(hwnd);
        let dc = item.hDC;
        let rect = item.rcItem;
        let selected = item.itemState & ODS_SELECTED != 0;
        theme::fill(
            dc,
            &rect,
            if selected {
                theme::SELECTION
            } else {
                theme::BACKGROUND
            },
        );
        if let Some(m) = v.marks.get(item.itemID as usize) {
            let label = if m.mark.text.is_empty() {
                kind(m).into()
            } else {
                format!("文字 · {}", m.mark.text)
            };
            text_at(
                dc,
                v.font,
                &label,
                r(
                    rect.left + s(hwnd, 8),
                    rect.top,
                    rect.right - s(hwnd, 6),
                    rect.top + s(hwnd, 21),
                ),
                theme::TEXT,
                DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
            );
            text_at(
                dc,
                v.small,
                &format!("{} — {}", ui::time(m.range[0]), ui::time(m.range[1])),
                r(
                    rect.left + s(hwnd, 8),
                    rect.top + s(hwnd, 19),
                    rect.right - s(hwnd, 6),
                    rect.bottom,
                ),
                theme::MUTED,
                DT_SINGLELINE | DT_VCENTER,
            );
        }
    }
}
pub(super) unsafe fn draw(hwnd: HWND, dc: HDC) {
    unsafe {
        let v = &*data(hwnd);
        if v.playing.is_some() {
            return;
        }
        let g = ui::geometry(hwnd);
        let u = |n| s(hwnd, n);
        theme::rounded(dc, g.rail, u(12), theme::BACKGROUND, Some(theme::BORDER));
        let total = u(12 + 32 * RAIL.len() as i32);
        let height = g.rail.bottom - g.rail.top;
        if total > height {
            let thumb = (height * height / total).max(u(28));
            let y = g.rail.top + (height - thumb) * v.rail_scroll / (total - height);
            theme::rounded(
                dc,
                r(g.rail.right - u(4), y, g.rail.right - u(1), y + thumb),
                u(2),
                theme::MUTED,
                None,
            );
        }
        if v.panel != Panel::None {
            theme::rounded(dc, g.side, u(10), theme::BACKGROUND, Some(theme::BORDER));
            if v.panel == Panel::Tool {
                let (area, total, offset) = scroll_area(hwnd, true);
                draw_scroll(dc, hwnd, area, total, offset);
            }
            if v.panel == Panel::Layers {
                text_at(
                    dc,
                    v.font,
                    &format!("标注 · {}", v.marks.len()),
                    r(
                        g.side.left + u(12),
                        g.side.top + u(4),
                        g.side.right - u(10),
                        g.side.top + u(30),
                    ),
                    theme::TEXT,
                    DT_SINGLELINE | DT_VCENTER,
                );
            }
            if v.panel == Panel::Layers && v.marks.is_empty() {
                text_at(
                    dc,
                    v.small,
                    "暂无标注",
                    r(
                        g.side.left + u(12),
                        g.side.top + u(36),
                        g.side.right - u(12),
                        g.side.bottom,
                    ),
                    theme::MUTED,
                    DT_SINGLELINE | DT_VCENTER,
                );
            }
        }
    }
}
unsafe fn scroll_area(hwnd: HWND, panel: bool) -> (RECT, i32, i32) {
    unsafe {
        let v = &*data(hwnd);
        let g = ui::geometry(hwnd);
        if panel {
            (
                r(
                    g.side.left,
                    g.side.top + s(hwnd, 44),
                    g.side.right,
                    g.side.bottom - s(hwnd, 8),
                ),
                s(
                    hwnd,
                    if v.tool == 5 || v.selected.is_some_and(|i| v.marks[i].mosaic) {
                        80
                    } else {
                        296
                    },
                ),
                v.panel_scroll,
            )
        } else {
            (g.rail, s(hwnd, 332), v.rail_scroll)
        }
    }
}
unsafe fn draw_scroll(dc: HDC, hwnd: HWND, area: RECT, total: i32, offset: i32) {
    unsafe {
        let h = area.bottom - area.top;
        if total > h {
            let thumb = (h * h / total).max(s(hwnd, 28));
            let y = area.top + (h - thumb) * offset / (total - h);
            theme::rounded(
                dc,
                r(
                    area.right - s(hwnd, 4),
                    y,
                    area.right - s(hwnd, 1),
                    y + thumb,
                ),
                s(hwnd, 2),
                theme::MUTED,
                None,
            );
        }
    }
}
pub(super) unsafe fn wheel(hwnd: HWND, delta: i32, position: LPARAM) {
    unsafe {
        let v = &mut *data(hwnd);
        if v.stage != Stage::Editor {
            return;
        }
        let mut p = POINT {
            x: (position as u16) as i16 as i32,
            y: ((position >> 16) as u16) as i16 as i32,
        };
        ScreenToClient(hwnd, &mut p);
        let g = ui::geometry(hwnd);
        if contains(g.rail, [p.x, p.y]) {
            v.rail_scroll = (v.rail_scroll - delta * s(hwnd, 36) / 120).max(0);
        } else if v.panel == Panel::Tool && contains(g.side, [p.x, p.y]) {
            v.panel_scroll = (v.panel_scroll - delta * s(hwnd, 36) / 120).max(0);
        } else {
            return;
        }
        ui::layout(hwnd);
        InvalidateRect(hwnd, null(), 0);
    }
}
pub(super) unsafe fn scroll_mouse(hwnd: HWND, msg: u32, p: [i32; 2]) -> bool {
    unsafe {
        let v = &mut *data(hwnd);
        if msg == WM_LBUTTONDOWN {
            for panel in [false, true] {
                if panel && v.panel != Panel::Tool {
                    continue;
                }
                let (a, total, offset) = scroll_area(hwnd, panel);
                if total > a.bottom - a.top && p[0] >= a.right - s(hwnd, 7) && contains(a, p) {
                    v.drag = Some(if panel {
                        Drag::PanelScroll(p[1], offset)
                    } else {
                        Drag::RailScroll(p[1], offset)
                    });
                    SetCapture(hwnd);
                    return true;
                }
            }
        }
        let state = match v.drag {
            Some(Drag::RailScroll(y, start)) => Some((false, y, start)),
            Some(Drag::PanelScroll(y, start)) => Some((true, y, start)),
            _ => None,
        };
        if let Some((panel, y, start)) = state {
            if msg == WM_MOUSEMOVE {
                let (a, total, _) = scroll_area(hwnd, panel);
                let h = a.bottom - a.top;
                let thumb = (h * h / total).max(s(hwnd, 28));
                let offset = (start + (p[1] - y) * (total - h) / (h - thumb).max(1))
                    .clamp(0, (total - h).max(0));
                if panel {
                    v.panel_scroll = offset;
                } else {
                    v.rail_scroll = offset;
                }
                ui::layout(hwnd);
                InvalidateRect(hwnd, null(), 0);
            }
            if msg == WM_LBUTTONUP || msg == WM_CAPTURECHANGED {
                v.drag = None;
                ReleaseCapture();
            }
            return true;
        }
        false
    }
}
pub(super) unsafe fn countdown(owner: HWND, dc: HDC, rect: RECT) {
    unsafe {
        let v = &*data(owner);
        if v.stage != Stage::Countdown || rect.right.min(rect.bottom) < s(owner, 100) {
            return;
        }
        let phase = v.countdown_at.elapsed().as_secs_f64().min(1.0);
        let ease = 1.0 - (1.0 - (phase / 0.24).min(1.0)).powi(3);
        let radius = s(owner, 58) + (s(owner, 6) as f64 * (1.0 - ease)) as i32;
        let cx = rect.right / 2;
        let cy = rect.bottom / 2;
        let circle = r(cx - radius, cy - radius, cx + radius, cy + radius);
        theme::rounded(dc, circle, radius, theme::BACKGROUND, None);
        let pen = CreatePen(PS_SOLID, s(owner, 3), theme::ACCENT);
        let old = SelectObject(dc, pen);
        let brush = SelectObject(dc, GetStockObject(NULL_BRUSH));
        let angle = -std::f64::consts::FRAC_PI_2 + std::f64::consts::TAU * (1.0 - phase);
        let rad = radius - s(owner, 5);
        let ring = r(cx - rad, cy - rad, cx + rad, cy + rad);
        Arc(
            dc,
            ring.left,
            ring.top,
            ring.right,
            ring.bottom,
            cx,
            cy - rad,
            cx + (angle.cos() * rad as f64) as i32,
            cy + (angle.sin() * rad as f64) as i32,
        );
        SelectObject(dc, brush);
        SelectObject(dc, old);
        DeleteObject(pen);
        text_at(
            dc,
            v.countdown_font,
            &v.countdown.to_string(),
            circle,
            theme::ACCENT,
            DT_SINGLELINE | DT_CENTER | DT_VCENTER,
        );
    }
}
