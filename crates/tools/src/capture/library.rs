//! History keeps its image files and JSON index; OCR text is a separate local cache.
use super::*;
use std::collections::BTreeMap;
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
const POLL: usize = 708;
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
unsafe fn selected(data: &View) -> Option<crate::history::HistoryItem> {
    let i = SendMessageW(data.list, LB_GETCURSEL, 0, 0);
    data.history.get(i as usize).cloned()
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
    let data = &mut *view(hwnd);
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
        wide("搜索时间、来源或 OCR 内容…").as_ptr() as isize,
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
        (CLOSE, "×"),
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
                theme::PRIMARY_BUTTON
            } else if [CLEAR, REMOVE].contains(&id) {
                theme::DANGER_BUTTON
            } else {
                theme::SECONDARY_BUTTON
            },
        );
        buttons.push(button);
    }
    data.list = child(
        hwnd,
        "LISTBOX",
        "",
        WS_VSCROLL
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
        sender,
        receiver,
        cancelled,
        indexing: false,
        pending: 0,
        status: "双击或 Enter 贴图 · Ctrl+C 复制图片 · Esc 关闭".into(),
    });
    for control in [filter, text, data.list] {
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
    let gap = 16;
    let split = rc.right * 42 / 100;
    let footer = (24 * GetDpiForWindow(hwnd).max(96) / 96) as i32;
    MoveWindow(lib.filter, 20, 16, rc.right - 88, 34, 1);
    MoveWindow(
        data.list,
        12,
        65,
        split - 24,
        (rc.bottom - footer - 96).max(1),
        1,
    );
    MoveWindow(
        lib.text,
        split + 20,
        rc.bottom - footer - 170,
        rc.right - split - 40,
        115,
        1,
    );
    for (i, &button) in lib.buttons.iter().enumerate() {
        let (x, y, w) = if i < 3 {
            (
                split + 20 + i as i32 * (rc.right - split - 40) / 3,
                rc.bottom - footer - 40,
                (rc.right - split - 40) / 3 - gap / 2,
            )
        } else if i == 3 {
            (rc.right - 132, rc.bottom - footer - 206, 112)
        } else if i == 6 {
            (rc.right - 52, 16, 32)
        } else {
            (16 + (i - 4) as i32 * 140, rc.bottom - footer - 40, 132)
        };
        MoveWindow(button, x, y, w, 32, 1);
    }
    InvalidateRect(hwnd, null(), 0);
}
unsafe fn refresh(hwnd: HWND, select_first: bool) {
    let data = &mut *view(hwnd);
    let lib = data.library.as_mut().unwrap();
    let previous = lib.selected.clone();
    let query = lib.query.to_lowercase();
    data.history = lib
        .all
        .iter()
        .filter(|item| {
            query.is_empty()
                || format!(
                    "{} {} {} {}",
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
        SendMessageW(data.list, LB_SETCURSEL, i, 0);
    }
    SendMessageW(data.list, WM_SETREDRAW, 1, 0);
    InvalidateRect(data.list, null(), 1);
    select(hwnd);
}
unsafe fn select(hwnd: HWND) {
    let data = &mut *view(hwnd);
    let item = selected(data);
    let lib = data.library.as_mut().unwrap();
    lib.selected = item.as_ref().map(|i| i.id.clone());
    lib.preview = item.as_ref().and_then(|i| {
        History::new(&(*data.app).root, (*data.app).settings.history_days)
            .ok()?
            .load_item(i, false)
            .ok()
    });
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
            selected(data).map(|i| vec![i.id]).unwrap_or_default()
        };
        if ids.is_empty() {
            return Ok(());
        }
        if !confirm(
            hwnd,
            if id == CLEAR {
                "删除全部图片历史？当前桌面贴图不受影响。"
            } else {
                "从历史中删除选中图片？当前桌面贴图不受影响。"
            },
        ) {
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
    match msg {
        WM_PAINT | WM_PRINTCLIENT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = if msg == WM_PAINT {
                BeginPaint(hwnd, &mut ps)
            } else {
                w as HDC
            };
            let mut rc = RECT::default();
            GetClientRect(hwnd, &mut rc);
            theme::fill(dc, &rc, theme::BACKGROUND);
            let split = rc.right * 42 / 100;
            theme::fill(
                dc,
                &RECT {
                    left: split,
                    top: 64,
                    right: rc.right,
                    bottom: rc.bottom - 25,
                },
                theme::SURFACE,
            );
            let lib = data.library.as_ref().unwrap();
            if let Some(image) = &lib.preview {
                let space = [(rc.right - split - 40).max(1), (rc.bottom - 330).max(1)];
                let ratio = (space[0] as f64 / image.width() as f64)
                    .min(space[1] as f64 / image.height() as f64);
                let width = (image.width() as f64 * ratio) as i32;
                let height = (image.height() as f64 * ratio) as i32;
                draw_image(
                    dc,
                    image,
                    [
                        split + 20 + (space[0] - width) / 2,
                        78 + (space[1] - height) / 2,
                        width,
                        height,
                    ],
                );
            }
            SetBkMode(dc, TRANSPARENT as i32);
            SetTextColor(dc, theme::MUTED);
            SelectObject(dc, data.font);
            let mut r = RECT {
                left: 20,
                top: rc.bottom - (24 * GetDpiForWindow(hwnd).max(96) / 96) as i32,
                right: rc.right - 20,
                bottom: rc.bottom - 4,
            };
            DrawTextW(
                dc,
                wide(&format!(
                    "{} / {} 项 · {}",
                    data.history.len(),
                    lib.all.len(),
                    lib.status
                ))
                .as_ptr(),
                -1,
                &mut r,
                DT_SINGLELINE | DT_END_ELLIPSIS | DT_VCENTER,
            );
            if msg == WM_PAINT {
                EndPaint(hwnd, &ps);
            }
            Some(0)
        }
        WM_SIZE => {
            layout(hwnd);
            Some(0)
        }
        WM_TIMER if w == POLL => {
            let lib = data.library.as_mut().unwrap();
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
                refresh(hwnd, true);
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
            } else if (PIN..=CLOSE).contains(&id) {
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
