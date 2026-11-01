//! Persist the frozen source pixels and editable capture state, independently of exports.
use super::*;
use std::collections::HashMap;

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct State {
    version: u32,
    screen: [i32; 4],
    selection: [i32; 4],
    marks: Vec<Mark>,
    redo: Vec<Mark>,
    tool: Tool,
    color: u32,
    stroke: i32,
    groups: [usize; 3],
    text_selection_enabled: bool,
    decoration: [u32; 3],
    quick: bool,
}
struct Frame {
    image: RgbaImage,
    state: State,
}
pub(super) struct Cursor {
    items: Vec<crate::history::HistoryItem>,
    position: Option<usize>,
    live: Option<Frame>,
    edits: HashMap<String, State>,
}
fn coordinates(r: RECT) -> [i32; 4] {
    [r.left, r.top, r.right, r.bottom]
}
fn rectangle(r: [i32; 4]) -> RECT {
    RECT {
        left: r[0],
        top: r[1],
        right: r[2],
        bottom: r[3],
    }
}
pub(super) unsafe fn desktop() -> RECT {
    let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
    let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
    RECT {
        left: x,
        top: y,
        right: x + GetSystemMetrics(SM_CXVIRTUALSCREEN),
        bottom: y + GetSystemMetrics(SM_CYVIRTUALSCREEN),
    }
}
fn state(data: &View) -> State {
    State {
        version: 1,
        screen: coordinates(data.screen.unwrap()),
        selection: coordinates(data.selection),
        marks: data.marks.clone(),
        redo: data.redo.clone(),
        tool: data.tool,
        color: data.color,
        stroke: data.stroke,
        groups: data.group_tools,
        text_selection_enabled: data.text_selection_enabled,
        decoration: unsafe { decoration(data) },
        quick: data.quick,
    }
}
pub(super) unsafe fn decoration(data: &View) -> [u32; 3] {
    data.decoration.unwrap_or_else(|| {
        if data.app.is_null() {
            return [0, 0, 0];
        }
        let settings = &(*data.app).settings;
        [
            settings.radius,
            u32::from(settings.shadow),
            u32::from(settings.border),
        ]
    })
}
fn validate(saved: &State, image: &RgbaImage) -> Result<()> {
    let [x, y, right, bottom] = saved.screen;
    if saved.version != 1
        || right as i64 - x as i64 != image.width() as i64
        || bottom as i64 - y as i64 != image.height() as i64
        || image.width() == 0
        || image.height() == 0
        || image.width() > 32768
        || image.height() > 32768
        || !(1..=32).contains(&saved.stroke)
        || ![1, 2].contains(&saved.groups[0])
        || ![3, 17, 18].contains(&saved.groups[1])
        || ![4, 5].contains(&saved.groups[2])
        || saved.selection[0] < 0
        || saved.selection[1] < 0
        || saved.selection[2] > image.width() as i32
        || saved.selection[3] > image.height() as i32
        || saved.selection[0] > saved.selection[2]
        || saved.selection[1] > saved.selection[3]
        || saved.marks.len() + saved.redo.len() > 10000
        || saved.marks.iter().chain(&saved.redo).any(|mark| {
            !(1..=32).contains(&mark.width)
                || mark.points.len() > 1_000_000
                || mark.text.len() > 1_000_000
                || mark.points.iter().any(|p| {
                    p[0].unsigned_abs() > image.width() + 100
                        || p[1].unsigned_abs() > image.height() + 100
                })
        })
    {
        return Err("截图回溯状态无效，原历史图片仍可使用".into());
    }
    Ok(())
}
pub(super) unsafe fn save(data: &View, image: &RgbaImage, source: &str) -> Result<()> {
    let app = &*data.app;
    let history = History::new(&app.root, app.settings.history_days)?;
    let item = history.add(image, source)?;
    if data.screen.is_some() && data.record_region.is_null() {
        history.save_replay(
            &item.id,
            data.image.clone(),
            serde_json::to_value(state(data)).map_err(|e| e.to_string())?,
        )?;
    }
    Ok(())
}
fn records(history: &History) -> Result<Vec<crate::history::HistoryItem>> {
    Ok(history
        .list()?
        .into_iter()
        .filter(|item| history.has_replay(&item.id))
        .collect())
}
fn load(history: &History, id: &str) -> Result<Frame> {
    let (image, value) = history.load_replay(id)?;
    let saved: State = serde_json::from_value(value).map_err(|e| e.to_string())?;
    validate(&saved, &image)?;
    Ok(Frame {
        image,
        state: saved,
    })
}
unsafe fn apply(data: &mut View, frame: Frame) {
    data.image = frame.image;
    data.screen = Some(rectangle(frame.state.screen));
    data.selection = rectangle(frame.state.selection);
    data.marks = frame.state.marks;
    data.redo = frame.state.redo;
    data.tool = frame.state.tool;
    data.color = frame.state.color;
    data.stroke = frame.state.stroke;
    data.group_tools = frame.state.groups;
    data.text_selection_enabled = frame.state.text_selection_enabled;
    data.decoration = Some(frame.state.decoration);
    data.quick = frame.state.quick;
    data.text_selection = TextSelection::default();
    data.recognition = None;
    data.recognition_attempted = false;
    data.recognition_pending = false;
    data.recognition_generation = data.recognition_generation.wrapping_add(1);
    data.background = None;
    data.shaded_background = None;
    data.toolbar_frost.borrow_mut().clear();
    data.detector = None;
    data.hover = RECT::default();
    data.polyline_active = false;
    data.selecting_text = false;
}
fn compatible(frame: &Frame, current: RECT) -> Result<()> {
    if frame.state.screen != coordinates(current) {
        return Err("显示器布局已改变，暂不能按原坐标回溯；原历史图片仍可复制、保存或贴图".into());
    }
    Ok(())
}
pub(super) unsafe fn open(app: &mut App, id: &str) -> Result<()> {
    let history = History::new(&app.root, app.settings.history_days)?;
    let frame = load(&history, id)?;
    let screen = desktop();
    compatible(&frame, screen)?;
    let items = records(&history)?;
    let position = items
        .iter()
        .position(|item| item.id == id)
        .ok_or("没有可回溯的整屏快照")?;
    let mut data = empty_view(RgbaImage::new(1, 1));
    apply(&mut data, frame);
    data.quick = false;
    data.replay = Some(Cursor {
        items,
        position: Some(position),
        live: None,
        edits: HashMap::new(),
    });
    let hwnd = create_view(app, data, "ptools 截图回溯", screen, true);
    if hwnd.is_null() {
        return Err("无法打开截图回溯".into());
    }
    Ok(())
}
pub(super) unsafe fn navigate(hwnd: HWND, older: bool) -> Result<()> {
    let data = &mut *view(hwnd);
    if data.screen.is_none()
        || data.long.is_some()
        || !data.record_region.is_null()
        || data.dragging
        || data.text_editor.is_some()
    {
        return Ok(());
    }
    let app = &*data.app;
    let history = History::new(&app.root, app.settings.history_days)?;
    if data.replay.is_none() {
        let items = records(&history)?;
        if items.is_empty() {
            return Err("还没有可回溯的截图；新增截图完成后会保存整屏状态".into());
        }
        data.replay = Some(Cursor {
            items,
            position: None,
            live: Some(Frame {
                image: data.image.clone(),
                state: state(data),
            }),
            edits: HashMap::new(),
        });
    }
    let cursor = data.replay.as_ref().unwrap();
    let next = if older {
        Some(cursor.position.map_or(0, |p| p + 1))
    } else {
        match cursor.position {
            None => return Ok(()),
            Some(0) if cursor.live.is_none() => return Ok(()),
            Some(p) => p.checked_sub(1),
        }
    };
    if next.is_some_and(|p| p >= cursor.items.len()) {
        return Ok(());
    }
    let mut frame = if let Some(p) = next {
        let id = &cursor.items[p].id;
        let mut frame = load(&history, id)?;
        if let Some(edit) = cursor.edits.get(id) {
            frame.state = edit.clone();
        }
        frame
    } else {
        let live = cursor.live.as_ref().unwrap();
        Frame {
            image: live.image.clone(),
            state: live.state.clone(),
        }
    };
    compatible(&frame, desktop())?;
    validate(&frame.state, &frame.image)?;
    let current = state(data);
    let cursor = data.replay.as_mut().unwrap();
    if let Some(p) = cursor.position {
        cursor.edits.insert(cursor.items[p].id.clone(), current);
    } else if let Some(live) = cursor.live.as_mut() {
        live.state = current;
    }
    cursor.position = next;
    apply(
        data,
        Frame {
            image: std::mem::take(&mut frame.image),
            state: frame.state,
        },
    );
    if next.is_none() {
        data.detector = Some(Detector::new(
            data.screen.unwrap(),
            (*data.app).settings.detect_ui,
        ));
        SetTimer(hwnd, 7, 16, None);
    } else {
        data.quick = false;
    }
    tooltip::hide(data);
    if !data.slider_window.is_null() {
        ShowWindow(data.slider_window, SW_HIDE);
    }
    InvalidateRect(hwnd, null(), 0);
    Ok(())
}
pub(super) unsafe fn draw(hwnd: HWND, dc: HDC, data: &View) {
    let Some(cursor) = data.replay.as_ref() else {
        return;
    };
    let keys = if data.app.is_null() {
        ptools_core::capture_keys::CaptureKeys::default()
    } else {
        (*data.app).settings.replay_keys.clone()
    };
    let mut label = match cursor.position {
        Some(p) => format!("历史截图 {}", library::local_time(cursor.items[p].created)),
        None => "本次截图".into(),
    };
    if !keys.previous.is_empty() {
        label.push_str(&format!(" · {} 上一张", keys.previous));
    }
    if cursor.position.is_some() && !keys.next.is_empty() {
        label.push_str(&format!(" · {} 下一张", keys.next));
    }
    let mut point = POINT::default();
    GetCursorPos(&mut point);
    let monitor = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
    let mut info: MONITORINFO = zeroed();
    info.cbSize = size_of::<MONITORINFO>() as u32;
    GetMonitorInfoW(monitor, &mut info);
    let screen = data.screen.unwrap();
    let scale = GetDpiForWindow(hwnd).max(96) as i32;
    let pad = 12 * scale / 96;
    let top = info.rcMonitor.top - screen.top + pad;
    let left = info.rcMonitor.left - screen.left + pad;
    let old = SelectObject(dc, data.font);
    let value = wide(&label);
    let mut size = SIZE::default();
    GetTextExtentPoint32W(dc, value.as_ptr(), value.len() as i32 - 1, &mut size);
    let mut bounds = RECT {
        left,
        top,
        right: left + size.cx + pad * 2,
        bottom: top + 32 * scale / 96,
    };
    theme::rounded(
        dc,
        bounds,
        8 * scale / 96,
        theme::BACKGROUND,
        Some(theme::BORDER),
    );
    bounds.left += pad;
    bounds.right -= pad;
    SetBkMode(dc, TRANSPARENT as i32);
    SetTextColor(dc, theme::TEXT);
    DrawTextW(
        dc,
        value.as_ptr(),
        value.len() as i32 - 1,
        &mut bounds,
        DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    SelectObject(dc, old);
}

pub(super) unsafe fn key_direction(
    data: &View,
    mods: u32,
    key: u32,
    repeated: bool,
) -> Option<bool> {
    if repeated
        || data.screen.is_none()
        || data.long.is_some()
        || data.text_editor.is_some()
        || !data.record_region.is_null()
    {
        return None;
    }
    if data.app.is_null() {
        ptools_core::capture_keys::CaptureKeys::default().direction(mods, key)
    } else {
        (*data.app).settings.replay_keys.direction(mods, key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replay_keys_are_limited_to_the_screenshot_canvas() {
        unsafe {
            let mut data = empty_view(RgbaImage::new(4, 4));
            assert_eq!(key_direction(&data, 0, 0xbc, false), None); // pin
            data.screen = Some(RECT {
                left: 0,
                top: 0,
                right: 4,
                bottom: 4,
            });
            assert_eq!(key_direction(&data, 0, 0xbc, false), Some(true));
            assert_eq!(key_direction(&data, 0, 0xbe, false), Some(false));
            assert_eq!(key_direction(&data, 0, 0xbc, true), None);
            assert_eq!(key_direction(&data, 2, 0xbc, false), None);
            data.text_editor = Some(zeroed());
            assert_eq!(key_direction(&data, 0, 0xbc, false), None);
            data.text_editor = None;
            data.record_region = 1usize as HWND;
            assert_eq!(key_direction(&data, 0, 0xbc, false), None);
        }
    }
    #[test]
    fn state_restores_editable_marks_redo_and_rejects_invalid_geometry() {
        unsafe {
            let mut original = empty_view(RgbaImage::from_pixel(80, 60, Rgba([12, 34, 56, 255])));
            original.screen = Some(RECT {
                left: -80,
                top: 0,
                right: 0,
                bottom: 60,
            });
            original.selection = RECT {
                left: 10,
                top: 5,
                right: 40,
                bottom: 25,
            };
            original.marks.push(Mark {
                tool: Tool::Arrow,
                points: vec![[15, 10], [30, 20]],
                text: String::new(),
                color: 0x123456,
                width: 3,
            });
            original.redo.push(Mark {
                tool: Tool::Text,
                points: vec![[20, 20]],
                text: "继续编辑".into(),
                color: 0,
                width: 2,
            });
            let saved = state(&original);
            validate(&saved, &original.image).unwrap();
            let mut restored = empty_view(RgbaImage::new(1, 1));
            apply(
                &mut restored,
                Frame {
                    image: original.image.clone(),
                    state: saved.clone(),
                },
            );
            assert_eq!(restored.image, original.image);
            assert_eq!(coordinates(restored.selection), [10, 5, 40, 25]);
            assert_eq!(restored.marks[0].points, vec![[15, 10], [30, 20]]);
            assert_eq!(restored.redo[0].text, "继续编辑");
            let mut invalid = saved;
            invalid.selection[2] = 81;
            assert!(validate(&invalid, &original.image).is_err());
        }
    }
}
