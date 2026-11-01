//! History keeps its image files and JSON index; OCR text is a separate local cache.
use super::*;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::mpsc::Sender;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

const FILTER: usize = 701;
const TEXT: usize = 702;
const PIN: usize = 703;
const COPY: usize = 704;
const SAVE: usize = 705;
const OCR_COPY: usize = 706;
const CLEAR: usize = 707;
const REMOVE: usize = 708;
const CLOSE: usize = 709;
const REPLAY: usize = 710;
const POLL: usize = 708;
unsafe fn unit(hwnd: HWND, v: i32) -> i32 {
    (v * GetDpiForWindow(hwnd).max(96) as i32 + 48) / 96
}
unsafe fn rect(hwnd: HWND, x: i32, y: i32, w: i32, h: i32) -> RECT {
    RECT {
        left: unit(hwnd, x),
        top: unit(hwnd, y),
        right: unit(hwnd, x + w),
        bottom: unit(hwnd, y + h),
    }
}
unsafe fn label(dc: HDC, data: &View, value: &str, mut r: RECT, color: u32, flags: u32) {
    SelectObject(dc, data.font);
    SetBkMode(dc, TRANSPARENT as i32);
    SetTextColor(dc, color);
    theme::draw_text(dc, wide(value).as_ptr(), -1, &mut r, flags | DT_NOPREFIX);
}

pub(super) struct Library {
    filter: HWND,
    text: HWND,
    buttons: Vec<HWND>,
    all: Vec<crate::history::HistoryItem>,
    texts: BTreeMap<String, String>,
    errors: BTreeMap<String, String>,
    attempted: HashSet<String>,
    query: String,
    selected: Option<String>,
    preview: Option<RgbaImage>,
    media_sender: Sender<(crate::history::HistoryItem, bool)>,
    media_receiver: Receiver<(String, bool, Result<RgbaImage>)>,
    thumbnails: HashMap<String, Option<RgbaImage>>,
    thumbnail_order: VecDeque<String>,
    thumbnail_pending: HashSet<String>,
    sender: Sender<Vec<crate::history::HistoryItem>>,
    receiver: Receiver<(String, Result<String>)>,
    cancelled: Arc<AtomicBool>,
    indexing: bool,
    pending: usize,
    status: String,
}
impl Drop for Library {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}
pub(super) fn local_time(created: u64) -> String {
    let ticks = created
        .saturating_add(11_644_473_600)
        .saturating_mul(10_000_000);
    let utc = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut local = FILETIME::default();
    let mut time = SYSTEMTIME::default();
    unsafe {
        if windows_sys::Win32::Storage::FileSystem::FileTimeToLocalFileTime(&utc, &mut local) == 0
            || windows_sys::Win32::System::Time::FileTimeToSystemTime(&local, &mut time) == 0
        {
            return created.to_string();
        }
    }
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        time.wYear, time.wMonth, time.wDay, time.wHour, time.wMinute, time.wSecond
    )
}
unsafe fn selected(data: &View) -> Option<crate::history::HistoryItem> {
    let i = SendMessageW(data.list, LB_GETCARETINDEX, 0, 0);
    let caret =
        (i >= 0 && SendMessageW(data.list, LB_GETSEL, i as usize, 0) > 0).then_some(i as usize);
    let index = caret.or_else(|| {
        (0..data.history.len()).find(|&i| SendMessageW(data.list, LB_GETSEL, i, 0) > 0)
    });
    index.and_then(|i| data.history.get(i)).cloned()
}
unsafe fn selected_ids(data: &View) -> Vec<String> {
    let count = SendMessageW(data.list, LB_GETSELCOUNT, 0, 0).max(0) as usize;
    let mut indices = vec![0i32; count];
    let actual = SendMessageW(
        data.list,
        LB_GETSELITEMS,
        count,
        indices.as_mut_ptr() as isize,
    )
    .max(0) as usize;
    indices
        .into_iter()
        .take(actual)
        .filter_map(|i| data.history.get(i as usize).map(|item| item.id.clone()))
        .collect()
}
pub(super) unsafe fn open(state: &mut App) -> Result<()> {
    let all = History::new(&state.root, state.settings.history_days)?.list()?;
    let data = empty_view(RgbaImage::new(1, 1));
    let hwnd = create_view(
        state,
        data,
        "图片历史与 OCR 检索",
        RECT {
            left: 200,
            top: 160,
            right: 1200,
            bottom: 820,
        },
        false,
    );
    if hwnd.is_null() {
        return Err("无法打开图片历史".into());
    }
    SetWindowLongPtrW(
        hwnd,
        GWL_EXSTYLE,
        GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & !(WS_EX_LAYERED as isize),
    );
    theme::acrylic(hwnd);
    let data = &mut *view(hwnd);
    let mut work = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..zeroed()
    };
    GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut work);
    let width = unit(hwnd, 890).min(work.rcWork.right - work.rcWork.left - 32);
    let height = unit(hwnd, 580).min(work.rcWork.bottom - work.rcWork.top - 32);
    SetWindowPos(
        hwnd,
        HWND_TOPMOST,
        work.rcWork.left + (work.rcWork.right - work.rcWork.left - width) / 2,
        work.rcWork.top + (work.rcWork.bottom - work.rcWork.top - height) / 2,
        width,
        height,
        SWP_NOACTIVATE,
    );
    let old = data.font;
    data.font = CreateFontW(
        -unit(hwnd, theme::ACTION_SIZE),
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
        theme::TEXT_QUALITY,
        0,
        wide(theme::sans()).as_ptr(),
    );
    DeleteObject(old);
    let (sender, tasks) = mpsc::channel::<Vec<crate::history::HistoryItem>>();
    let (results, receiver) = mpsc::channel();
    let cancelled = Arc::new(AtomicBool::new(false));
    let stop = cancelled.clone();
    let root = state.root.clone();
    let days = state.settings.history_days;
    std::thread::spawn(move || {
        windows_sys::Win32::System::Com::CoInitializeEx(null(), 0);
        while !stop.load(Ordering::Relaxed) {
            let Ok(batch) = tasks.recv_timeout(std::time::Duration::from_millis(200)) else {
                continue;
            };
            for item in batch {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                let result = History::new(&root, days)
                    .and_then(|store| store.load_item(&item, false))
                    .and_then(|image| crate::ocr::recognize(&image))
                    .map(|r| r.text);
                if results.send((item.id, result)).is_err() {
                    break;
                }
            }
        }
        windows_sys::Win32::System::Com::CoUninitialize();
    });
    // Disk access, PNG decoding and preview resizing never run inside paint/select.
    let (media_sender, media_tasks) = mpsc::channel::<(crate::history::HistoryItem, bool)>();
    let (media_results, media_receiver) = mpsc::channel();
    let media_root = state.root.clone();
    let media_stop = cancelled.clone();
    std::thread::spawn(move || {
        let mut pending = VecDeque::new();
        while !media_stop.load(Ordering::Relaxed) {
            let Some(mut task) = pending.pop_front().or_else(|| {
                media_tasks
                    .recv_timeout(std::time::Duration::from_millis(100))
                    .ok()
            }) else {
                continue;
            };
            while let Ok(next) = media_tasks.try_recv() {
                if !next.1 {
                    if task.1 {
                        pending.push_back(task);
                    }
                    task = next;
                    pending.retain(|task: &(crate::history::HistoryItem, bool)| task.1);
                } else {
                    pending.push_back(next);
                }
            }
            let (item, thumbnail) = task;
            let result = History::new(&media_root, days)
                .and_then(|store| store.load_item(&item, thumbnail))
                .map(|image| {
                    let bounds = if thumbnail { (240, 160) } else { (1280, 1280) };
                    image::DynamicImage::ImageRgba8(image)
                        .thumbnail(bounds.0, bounds.1)
                        .to_rgba8()
                });
            if media_results.send((item.id, thumbnail, result)).is_err() {
                break;
            }
        }
    });
    let filter = child(
        hwnd,
        "EDIT",
        "",
        ES_AUTOHSCROLL as u32,
        FILTER,
        [20, 16, 600, 34],
    );
    SendMessageW(
        filter,
        EM_SETCUEBANNER,
        1,
        wide("搜索历史 / OCR…").as_ptr() as isize,
    );
    let text = child(
        hwnd,
        "EDIT",
        "",
        ES_MULTILINE as u32 | ES_READONLY as u32 | ES_AUTOVSCROLL as u32 | WS_VSCROLL,
        TEXT,
        [450, 430, 500, 130],
    );
    let mut buttons = vec![];
    for (id, label) in [
        (PIN, "贴到桌面"),
        (COPY, "复制原图"),
        (SAVE, "另存为…"),
        (OCR_COPY, "复制文字"),
        (CLEAR, "清空历史…"),
        (REMOVE, "删除选中…"),
        (CLOSE, "close"),
        (REPLAY, "回溯"),
    ] {
        let button = child(
            hwnd,
            "BUTTON",
            label,
            BS_PUSHBUTTON as u32,
            id,
            [0, 0, 100, 32],
        );
        theme::button(
            button,
            if id == PIN {
                theme::ICON_LABEL_PRIMARY
            } else if [CLEAR, REMOVE].contains(&id) {
                theme::DANGER_BUTTON
            } else if [COPY, SAVE, REPLAY].contains(&id) {
                theme::ICON_LABEL_SECONDARY
            } else {
                if id == CLOSE {
                    theme::ICON_BUTTON
                } else {
                    theme::ACTION_BUTTON
                }
            },
        );
        buttons.push(button);
    }
    data.list = child(
        hwnd,
        "LISTBOX",
        "",
        WS_VSCROLL
            | LBS_EXTENDEDSEL as u32
            | LBS_NOTIFY as u32
            | LBS_OWNERDRAWFIXED as u32
            | LBS_HASSTRINGS as u32
            | LBS_NOINTEGRALHEIGHT as u32,
        1,
        [10, 65, 390, 500],
    );
    data.library = Some(Library {
        filter,
        text,
        buttons,
        all,
        texts: read_json(&state.root.join("history-ocr.json")).unwrap_or_default(),
        errors: BTreeMap::new(),
        attempted: HashSet::new(),
        query: String::new(),
        selected: None,
        preview: None,
        media_sender,
        media_receiver,
        thumbnails: HashMap::new(),
        thumbnail_order: VecDeque::new(),
        thumbnail_pending: HashSet::new(),
        sender,
        receiver,
        cancelled,
        indexing: false,
        pending: 0,
        status: "双击或 Enter 贴图 · Ctrl+C 复制图片 · Esc 关闭".into(),
    });
    for control in [filter, text, data.list]
        .into_iter()
        .chain(data.library.as_ref().unwrap().buttons.iter().copied())
    {
        if [filter, text, data.list].contains(&control) {
            theme::native_control(control);
        }
        SendMessageW(control, WM_SETFONT, data.font as usize, 1);
        SetWindowSubclass(control, Some(control_proc), 7, hwnd as usize);
    }
    refresh(hwnd, true);
    layout(hwnd);
    SetTimer(hwnd, POLL, 120, None);
    SetFocus(filter);
    Ok(())
}
unsafe fn layout(hwnd: HWND) {
    let data = &mut *view(hwnd);
    let Some(lib) = &data.library else {
        return;
    };
    let mut rc = RECT::default();
    GetClientRect(hwnd, &mut rc);
    let s = |v| unit(hwnd, v);
    let split = rc.right * 45 / 100;
    MoveWindow(lib.filter, rc.right - s(206), s(17), s(158), s(23), 1);
    theme::floating(lib.filter, s(10));
    MoveWindow(
        data.list,
        s(10),
        s(96),
        split - s(20),
        (rc.bottom - s(168)).max(1),
        1,
    );
    SendMessageW(data.list, LB_SETITEMHEIGHT, 0, s(86) as isize);
    MoveWindow(
        lib.text,
        split + s(24),
        s(308),
        rc.right - split - s(48),
        s(66),
        1,
    );
    let footer = rc.bottom - s(32);
    let inset = split + s(16);
    let w = rc.right - split - s(32);
    for (i, &button) in lib.buttons.iter().enumerate() {
        let (x, y, width, height) = match i {
            0 => (inset, footer - s(96), (w - s(8)) / 2, s(40)),
            7 => (
                inset + (w + s(8)) / 2,
                footer - s(96),
                (w - s(8)) / 2,
                s(40),
            ),
            1 => (inset, footer - s(48), (w - s(8)) / 2, s(32)),
            2 => (
                inset + (w + s(8)) / 2,
                footer - s(48),
                (w - s(8)) / 2,
                s(32),
            ),
            3 => (rc.right - s(104), s(281), s(80), s(24)),
            4 => (split - s(100), s(62), s(88), s(26)),
            5 => (split - s(200), s(62), s(96), s(26)),
            _ => (rc.right - s(38), s(13), s(26), s(26)),
        };
        MoveWindow(button, x, y, width, height, 1);
    }
    theme::framed_floating(hwnd, s(12));
    InvalidateRect(hwnd, null(), 0);
}
unsafe fn refresh(hwnd: HWND, select_first: bool) {
    let data = &mut *view(hwnd);
    let selected_before = selected_ids(data);
    let lib = data.library.as_mut().unwrap();
    let previous = lib.selected.clone();
    let query = lib.query.to_lowercase();
    data.history = lib
        .all
        .iter()
        .filter(|item| {
            query.is_empty()
                || format!(
                    "{} {} {} {} {}",
                    local_time(item.created),
                    item.source,
                    item.created,
                    relative_age(item.created),
                    lib.texts.get(&item.id).map_or("", String::as_str)
                )
                .to_lowercase()
                .contains(&query)
        })
        .cloned()
        .collect();
    SendMessageW(data.list, WM_SETREDRAW, 0, 0);
    SendMessageW(data.list, LB_RESETCONTENT, 0, 0);
    for item in &data.history {
        SendMessageW(
            data.list,
            LB_ADDSTRING,
            0,
            wide(&format!("{} · {}×{}", item.source, item.width, item.height)).as_ptr() as isize,
        );
    }
    let selection = previous
        .and_then(|id| data.history.iter().position(|i| i.id == id))
        .or_else(|| (!data.history.is_empty() && select_first).then_some(0));
    if let Some(i) = selection {
        SendMessageW(data.list, LB_SETSEL, 1, i as isize);
        SendMessageW(data.list, LB_SETCARETINDEX, i, 0);
    }
    for (i, item) in data.history.iter().enumerate() {
        if selected_before.contains(&item.id) {
            SendMessageW(data.list, LB_SETSEL, 1, i as isize);
        }
    }
    SendMessageW(data.list, WM_SETREDRAW, 1, 0);
    InvalidateRect(data.list, null(), 1);
    select(hwnd);
}
unsafe fn select(hwnd: HWND) {
    let data = &mut *view(hwnd);
    let item = selected(data);
    let count = selected_ids(data).len();
    let lib = data.library.as_mut().unwrap();
    EnableWindow(lib.buttons[5], i32::from(count > 0));
    SetWindowTextW(
        lib.buttons[5],
        wide(&if count > 1 {
            format!("删除选中 ({count})")
        } else {
            "删除选中…".into()
        })
        .as_ptr(),
    );
    let next_selected = item.as_ref().map(|i| i.id.clone());
    let changed = lib.selected != next_selected;
    lib.selected = next_selected;
    EnableWindow(
        lib.buttons[7],
        i32::from(
            count == 1
                && item.as_ref().is_some_and(|item| {
                    History::new(&(*data.app).root, (*data.app).settings.history_days)
                        .is_ok_and(|h| h.has_replay(&item.id))
                }),
        ),
    );
    if changed {
        lib.preview = item
            .as_ref()
            .and_then(|i| lib.thumbnails.get(&i.id))
            .and_then(|image| image.clone());
        if let Some(item) = &item {
            let _ = lib.media_sender.send((item.clone(), false));
        }
    }
    let content = match item.as_ref() {
        None => "没有选中图片".into(),
        Some(item) => {
            if let Some(text) = lib.texts.get(&item.id) {
                if text.trim().is_empty() {
                    "未识别到文字，仍可复制或保存图片。".into()
                } else {
                    text.clone()
                }
            } else if let Some(error) = lib.errors.get(&item.id) {
                format!("文字识别失败：{error}\r\n\r\n关闭并重新打开历史可重试；图片操作仍可使用。")
            } else {
                "正在离线识别文字…".into()
            }
        }
    };
    SetWindowTextW(lib.text, wide(&content).as_ptr());
    for &button in &lib.buttons[..4] {
        EnableWindow(button, i32::from(item.is_some()));
    }
    EnableWindow(
        lib.buttons[3],
        i32::from(
            item.as_ref()
                .and_then(|i| lib.texts.get(&i.id))
                .is_some_and(|s| !s.is_empty()),
        ),
    );
    if let Some(item) = item
        && !lib.texts.contains_key(&item.id)
        && !lib.attempted.contains(&item.id)
        && lib.pending == 0
    {
        lib.pending = 1;
        lib.attempted.insert(item.id.clone());
        let _ = lib.sender.send(vec![item]);
    }
    InvalidateRect(hwnd, null(), 0);
}
unsafe fn action(hwnd: HWND, id: usize) -> Result<()> {
    if id == CLOSE {
        DestroyWindow(hwnd);
        return Ok(());
    }
    let data = &mut *view(hwnd);
    let state = &mut *data.app;
    if id == CLEAR || id == REMOVE {
        let ids: Vec<String> = if id == CLEAR {
            data.library
                .as_ref()
                .unwrap()
                .all
                .iter()
                .map(|i| i.id.clone())
                .collect()
        } else {
            selected_ids(data)
        };
        if ids.is_empty() {
            return Ok(());
        }
        let message = if id == CLEAR {
            "删除全部图片历史？当前桌面贴图不受影响。".to_string()
        } else {
            format!(
                "从历史中删除选中的 {} 张图片？当前桌面贴图不受影响。",
                ids.len()
            )
        };
        if !confirm(hwnd, &message) {
            return Ok(());
        }
        History::new(&state.root, state.settings.history_days)?.remove(&ids)?;
        let lib = data.library.as_mut().unwrap();
        lib.all.retain(|i| !ids.contains(&i.id));
        lib.texts.retain(|id, _| !ids.contains(id));
        write_json(&state.root.join("history-ocr.json"), &lib.texts)?;
        refresh(hwnd, true);
        return Ok(());
    }
    let Some(item) = selected(data) else {
        return Ok(());
    };
    if id == REPLAY {
        return replay::open(state, &item.id);
    }
    let image = History::new(&state.root, state.settings.history_days)?.load_item(&item, false)?;
    match id {
        PIN => {
            pin(state, image, None, false, None)?;
        }
        COPY => copy_image(hwnd, &image)?,
        SAVE => {
            if let Some(path) = save_dialog(hwnd) {
                save_image(&path, &image)?;
            }
        }
        OCR_COPY => {
            if let Some(text) = data.library.as_ref().and_then(|l| l.texts.get(&item.id)) {
                copy_text(hwnd, text)?;
            }
        }
        _ => {}
    }
    Ok(())
}
unsafe extern "system" fn control_proc(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    _id: usize,
    parent: usize,
) -> LRESULT {
    if msg == WM_KEYDOWN && [VK_RETURN as usize, VK_ESCAPE as usize].contains(&w) {
        PostMessageW(parent as HWND, WM_KEYDOWN, w, l);
        return 0;
    }
    if msg == WM_KEYDOWN
        && w == 0x43
        && GetKeyState(VK_CONTROL as i32) < 0
        && hwnd == (*view(parent as HWND)).list
    {
        PostMessageW(parent as HWND, WM_COMMAND, COPY, 0);
        return 0;
    }
    if msg == WM_CHAR && [VK_RETURN as usize, VK_ESCAPE as usize].contains(&w) {
        return 0;
    }
    DefSubclassProc(hwnd, msg, w, l)
}
pub(super) unsafe fn message(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    let data = &mut *view(hwnd);
    data.library.as_ref()?;
    if msg == WM_APP + 26 {
        let lib = data.library.as_ref().unwrap();
        let _ = write_json(
            &(*data.app).root.join(".history-diagnostics.json"),
            &serde_json::json!({
                "count":data.history.len(),"preview_size":lib.preview.as_ref().map(|image|[image.width(),image.height()]),"thumbnails":lib.thumbnails.len()
            }),
        );
        return Some(0);
    }
    match msg {
        WM_PAINT | WM_PRINTCLIENT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = if msg == WM_PAINT {
                BeginPaint(hwnd, &mut ps)
            } else {
                w as HDC
            };
            let glass = theme::GlassPaint::new(hwnd, dc);
            let dc = glass.dc();
            let mut rc = RECT::default();
            GetClientRect(hwnd, &mut rc);
            theme::fill(dc, &rc, theme::BACKGROUND);
            let split = rc.right * 45 / 100;
            let s = |v| unit(hwnd, v);
            let footer = rc.bottom - s(32);
            theme::fill(
                dc,
                &RECT {
                    left: 0,
                    top: s(56),
                    right: split,
                    bottom: footer,
                },
                theme::SURFACE,
            );
            theme::fill(
                dc,
                &RECT {
                    left: split,
                    top: s(56),
                    right: rc.right,
                    bottom: footer,
                },
                theme::rgb(252, 251, 253),
            );
            theme::fill(
                dc,
                &RECT {
                    left: 0,
                    top: footer,
                    right: rc.right,
                    bottom: rc.bottom,
                },
                theme::SURFACE,
            );
            for line in [
                RECT {
                    left: 0,
                    top: s(56),
                    right: rc.right,
                    bottom: s(56) + 1,
                },
                RECT {
                    left: split,
                    top: s(56),
                    right: split + 1,
                    bottom: footer,
                },
            ] {
                theme::fill(dc, &line, theme::BORDER);
            }
            let lib = data.library.as_ref().unwrap();
            theme::icon(dc, rect(hwnd, 16, 18, 22, 22), "history", theme::ACCENT);
            let heading = CreateFontW(
                -s(16),
                0,
                0,
                0,
                600,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                0,
                0,
                theme::TEXT_QUALITY,
                0,
                wide(theme::sans()).as_ptr(),
            );
            let old_heading = SelectObject(dc, heading);
            SetBkMode(dc, TRANSPARENT as i32);
            SetTextColor(dc, theme::TEXT);
            let mut heading_rect = rect(hwnd, 48, 15, 380, 28);
            theme::draw_text(
                dc,
                wide(&format!("历史与贴图库  {} 项", lib.all.len())).as_ptr(),
                -1,
                &mut heading_rect,
                DT_SINGLELINE | DT_VCENTER,
            );
            SelectObject(dc, old_heading);
            DeleteObject(heading);
            theme::rounded(
                dc,
                RECT {
                    left: rc.right - s(232),
                    top: s(13),
                    right: rc.right - s(44),
                    bottom: s(43),
                },
                s(15),
                theme::SURFACE,
                None,
            );
            theme::icon(
                dc,
                RECT {
                    left: rc.right - s(225),
                    top: s(20),
                    right: rc.right - s(211),
                    bottom: s(34),
                },
                "search",
                theme::MUTED,
            );
            label(
                dc,
                data,
                "",
                rect(hwnd, 48, 15, 380, 28),
                theme::TEXT,
                DT_SINGLELINE | DT_VCENTER,
            );
            label(
                dc,
                data,
                "最近捕获",
                rect(hwnd, 12, 64, 160, 24),
                theme::MUTED,
                DT_SINGLELINE | DT_VCENTER,
            );
            let preview = RECT {
                left: split + s(16),
                top: s(73),
                right: rc.right - s(16),
                bottom: s(265),
            };
            theme::rounded(dc, preview, s(12), theme::SURFACE, Some(theme::BORDER));
            if let Some(image) = &lib.preview {
                let space = [
                    (preview.right - preview.left - s(18)).max(1),
                    (preview.bottom - preview.top - s(18)).max(1),
                ];
                let ratio = (space[0] as f64 / image.width() as f64)
                    .min(space[1] as f64 / image.height() as f64);
                let w = (image.width() as f64 * ratio) as i32;
                let h = (image.height() as f64 * ratio) as i32;
                draw_image(
                    dc,
                    image,
                    [
                        preview.left + (preview.right - preview.left - w) / 2,
                        preview.top + (preview.bottom - preview.top - h) / 2,
                        w,
                        h,
                    ],
                );
            }
            theme::rounded(
                dc,
                RECT {
                    left: split + s(16),
                    top: s(277),
                    right: rc.right - s(16),
                    bottom: s(384),
                },
                s(12),
                theme::SURFACE,
                None,
            );
            theme::icon(
                dc,
                RECT {
                    left: split + s(26),
                    top: s(286),
                    right: split + s(42),
                    bottom: s(302),
                },
                "copy",
                theme::ACCENT,
            );
            label(
                dc,
                data,
                "离线识别文本",
                RECT {
                    left: split + s(48),
                    top: s(280),
                    right: rc.right - s(80),
                    bottom: s(306),
                },
                theme::TEXT,
                DT_SINGLELINE | DT_VCENTER,
            );
            label(
                dc,
                data,
                &format!("{} / {} 项 · Ctrl 多选", data.history.len(), lib.all.len()),
                RECT {
                    left: s(16),
                    top: footer,
                    right: split - s(16),
                    bottom: rc.bottom,
                },
                theme::MUTED,
                DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
            );
            label(
                dc,
                data,
                &lib.status,
                RECT {
                    left: split + s(16),
                    top: footer,
                    right: rc.right - s(16),
                    bottom: rc.bottom,
                },
                theme::MUTED,
                DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
            );
            if !theme::has_native_frame(hwnd) {
                theme::window_outline(dc, rc, s(12));
            }
            glass.finish();
            if msg == WM_PAINT {
                EndPaint(hwnd, &ps);
            }
            Some(0)
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC | WM_CTLCOLORLISTBOX => {
            let dc = w as HDC;
            SetBkColor(dc, theme::SURFACE);
            SetTextColor(dc, theme::TEXT);
            Some(theme::material_brush(dc, theme::surface_brush()) as isize)
        }
        WM_MEASUREITEM => {
            let item = &mut *(l as *mut MEASUREITEMSTRUCT);
            if item.CtlType == ODT_LISTBOX {
                item.itemHeight = unit(hwnd, 86) as u32;
                Some(1)
            } else {
                None
            }
        }
        WM_DRAWITEM => {
            let item = &*(l as *const DRAWITEMSTRUCT);
            if item.CtlType != ODT_LISTBOX {
                return None;
            }
            let s = |v| unit(hwnd, v);
            theme::fill(item.hDC, &item.rcItem, theme::SURFACE);
            if let Some(h) = data.history.get(item.itemID as usize) {
                let r = RECT {
                    left: item.rcItem.left + s(2),
                    top: item.rcItem.top + s(3),
                    right: item.rcItem.right - s(2),
                    bottom: item.rcItem.bottom - s(3),
                };
                theme::rounded(
                    item.hDC,
                    r,
                    s(12),
                    theme::BACKGROUND,
                    Some(if item.itemState & ODS_SELECTED != 0 {
                        theme::ACCENT
                    } else {
                        theme::BORDER
                    }),
                );
                {
                    let lib = data.library.as_mut().unwrap();
                    if !lib.thumbnails.contains_key(&h.id)
                        && lib.thumbnail_pending.insert(h.id.clone())
                    {
                        let _ = lib.media_sender.send((h.clone(), true));
                    }
                    if let Some(Some(image)) = lib.thumbnails.get(&h.id) {
                        let ratio = (s(78) as f64 / image.width() as f64)
                            .min(s(62) as f64 / image.height() as f64);
                        let w = (image.width() as f64 * ratio) as i32;
                        let height = (image.height() as f64 * ratio) as i32;
                        draw_image(
                            item.hDC,
                            image,
                            [
                                r.left + s(8) + (s(78) - w) / 2,
                                r.top + (r.bottom - r.top - height) / 2,
                                w,
                                height,
                            ],
                        );
                    }
                }
                let badge = RECT {
                    left: r.right - s(66),
                    top: r.top + s(14),
                    right: r.right - s(10),
                    bottom: r.top + s(34),
                };
                theme::rounded(item.hDC, badge, s(4), theme::SURFACE, None);
                label(
                    item.hDC,
                    data,
                    &h.source,
                    badge,
                    theme::MUTED,
                    DT_SINGLELINE | DT_CENTER | DT_VCENTER | DT_END_ELLIPSIS,
                );
                label(
                    item.hDC,
                    data,
                    local_time(h.created)
                        .split_whitespace()
                        .last()
                        .unwrap_or(""),
                    RECT {
                        left: r.left + s(96),
                        top: r.top + s(16),
                        right: r.right - s(10),
                        bottom: r.top + s(35),
                    },
                    theme::TEXT,
                    DT_SINGLELINE | DT_END_ELLIPSIS,
                );
                label(
                    item.hDC,
                    data,
                    &format!("{} × {} · {}", h.width, h.height, relative_age(h.created)),
                    RECT {
                        left: r.left + s(96),
                        top: r.top + s(42),
                        right: r.right - s(10),
                        bottom: r.top + s(63),
                    },
                    theme::MUTED,
                    DT_SINGLELINE | DT_END_ELLIPSIS,
                );
            }
            Some(1)
        }
        WM_DPICHANGED => {
            let mut font: LOGFONTW = zeroed();
            GetObjectW(
                data.font,
                size_of::<LOGFONTW>() as i32,
                (&mut font as *mut LOGFONTW).cast(),
            );
            font.lfHeight = -unit(hwnd, theme::ACTION_SIZE);
            let next = CreateFontIndirectW(&font);
            if !next.is_null() {
                let previous = data.font;
                data.font = next;
                let lib = data.library.as_ref().unwrap();
                for control in [lib.filter, lib.text, data.list]
                    .into_iter()
                    .chain(lib.buttons.iter().copied())
                {
                    SendMessageW(control, WM_SETFONT, next as usize, 1);
                }
                DeleteObject(previous);
            }
            SendMessageW(data.list, LB_SETITEMHEIGHT, 0, unit(hwnd, 86) as isize);
            let rect = &*(l as *const RECT);
            SetWindowPos(
                hwnd,
                null_mut(),
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            layout(hwnd);
            Some(0)
        }
        WM_SIZE => {
            layout(hwnd);
            Some(0)
        }
        WM_TIMER if w == POLL => {
            let lib = data.library.as_mut().unwrap();
            let mut media_changed = false;
            while let Ok((id, thumbnail, result)) = lib.media_receiver.try_recv() {
                if thumbnail {
                    lib.thumbnail_pending.remove(&id);
                    if lib.all.iter().any(|item| item.id == id) {
                        if lib.thumbnail_order.len() >= 64
                            && let Some(old) = lib.thumbnail_order.pop_front()
                        {
                            lib.thumbnails.remove(&old);
                        }
                        lib.thumbnail_order.push_back(id.clone());
                        lib.thumbnails.insert(id, result.ok());
                        media_changed = true;
                    }
                } else if lib.selected.as_deref() == Some(id.as_str()) {
                    match result {
                        Ok(image) => lib.preview = Some(image),
                        Err(error) => lib.status = format!("预览不可用：{error}"),
                    };
                    media_changed = true;
                }
            }
            if media_changed {
                InvalidateRect(data.list, null(), 0);
                InvalidateRect(hwnd, null(), 0);
            }
            let item = selected(data);
            let available = selected_ids(data).len() == 1
                && item.as_ref().is_some_and(|item| {
                    History::new(&(*data.app).root, (*data.app).settings.history_days)
                        .is_ok_and(|h| h.has_replay(&item.id))
                });
            EnableWindow(
                data.library.as_ref().unwrap().buttons[7],
                i32::from(available),
            );
            let replay_note = item.as_ref().and_then(|item| {
                let history =
                    History::new(&(*data.app).root, (*data.app).settings.history_days).ok()?;
                if history.has_replay(&item.id) {
                    return None;
                }
                Some(if history.replay_pending(&item.id) {
                    "整屏快照正在后台保存，完成后可回溯。".into()
                } else if let Some(error) = history.replay_error(&item.id) {
                    format!("整屏快照保存失败：{error}；原图片仍可使用")
                } else {
                    "此记录没有整屏快照；仍可贴图、复制或保存。".into()
                })
            });
            let lib = data.library.as_mut().unwrap();
            if let Some(note) = replay_note {
                if lib.status != note {
                    lib.status = note;
                    InvalidateRect(hwnd, null(), 0);
                }
            } else if lib.status.starts_with("整屏快照") || lib.status.starts_with("此记录没有")
            {
                lib.status = "回溯恢复整屏、选区与标注 · Esc 关闭".into();
                InvalidateRect(hwnd, null(), 0);
            }
            let mut changed = false;
            while let Ok((id, result)) = lib.receiver.try_recv() {
                lib.pending = lib.pending.saturating_sub(1);
                if lib.all.iter().any(|i| i.id == id) {
                    match result {
                        Ok(text) => {
                            lib.texts.insert(id, text);
                        }
                        Err(error) => {
                            lib.status = format!("OCR 不可用：{error}");
                            lib.errors.insert(id, error);
                        }
                    }
                    changed = true;
                }
            }
            if changed {
                let _ = write_json(&(*data.app).root.join("history-ocr.json"), &lib.texts);
                if lib.pending == 0 {
                    lib.indexing = false;
                }
                if lib.query.is_empty() {
                    select(hwnd);
                } else {
                    refresh(hwnd, true);
                }
            }
            Some(0)
        }
        WM_COMMAND => {
            let id = w & 0xffff;
            let event = (w >> 16) as u32;
            if id == FILTER && event == EN_CHANGE {
                let lib = data.library.as_mut().unwrap();
                let mut text = vec![0u16; GetWindowTextLengthW(lib.filter).min(4096) as usize + 1];
                let n = GetWindowTextW(lib.filter, text.as_mut_ptr(), text.len() as i32);
                lib.query = String::from_utf16_lossy(&text[..n.max(0) as usize]);
                if !lib.query.is_empty() && !lib.indexing {
                    let batch: Vec<_> = lib
                        .all
                        .iter()
                        .filter(|i| {
                            !lib.texts.contains_key(&i.id) && !lib.attempted.contains(&i.id)
                        })
                        .cloned()
                        .collect();
                    if !batch.is_empty() {
                        lib.pending += batch.len();
                        lib.attempted.extend(batch.iter().map(|i| i.id.clone()));
                        lib.indexing = true;
                        lib.status = "正在建立离线文字索引，可继续操作".into();
                        let _ = lib.sender.send(batch);
                    }
                }
                refresh(hwnd, true);
                Some(0)
            } else if id == 1 && [LBN_SELCHANGE, LBN_DBLCLK].contains(&event) {
                if event == LBN_DBLCLK {
                    if let Err(e) = action(hwnd, PIN) {
                        alert(hwnd, &e);
                    }
                } else {
                    select(hwnd);
                }
                Some(0)
            } else if (PIN..=REPLAY).contains(&id) {
                if let Err(e) = action(hwnd, id) {
                    alert(hwnd, &e);
                }
                Some(0)
            } else {
                None
            }
        }
        WM_KEYDOWN if w == VK_ESCAPE as usize => {
            DestroyWindow(hwnd);
            Some(0)
        }
        WM_KEYDOWN if w == VK_RETURN as usize => {
            if let Err(e) = action(hwnd, PIN) {
                alert(hwnd, &e);
            }
            Some(0)
        }
        WM_CONTEXTMENU => Some(0),
        _ => {
            let _ = l;
            None
        }
    }
}
