//! Image History & OCR library rendered with wry (WebView2) in the unified uTools modern light style.
use super::*;
use raw_window_handle::{HandleError, HasWindowHandle, RawWindowHandle, Win32WindowHandle};
use serde_json::json;
use std::collections::{BTreeMap, HashSet};
use std::num::NonZeroIsize;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::Sender,
};
use windows_sys::Win32::Graphics::Dwm::*;
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use wry::{
    Rect, Theme, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows,
    dpi::{PhysicalPosition, PhysicalSize},
    http::{Response, StatusCode, header::CONTENT_TYPE},
};

const INDEX_HTML: &str = include_str!("../../../../ui/history/index.html");
const STYLES_CSS: &str = include_str!("../../../../ui/history/styles.css");
const APP_JS: &str = include_str!("../../../../ui/history/app.js");
const ICONS_JS: &str = include_str!("../../../../ui/launcher/icons.js");

const POLL: usize = 708;
const WM_HISTORY_IPC: u32 = WM_APP + 27;

struct ParentHwnd(HWND);
impl HasWindowHandle for ParentHwnd {
    fn window_handle(&self) -> std::result::Result<raw_window_handle::WindowHandle<'_>, HandleError> {
        let hwnd = NonZeroIsize::new(self.0 as isize).ok_or(HandleError::Unavailable)?;
        let handle = Win32WindowHandle::new(hwnd);
        Ok(unsafe { raw_window_handle::WindowHandle::borrow_raw(RawWindowHandle::Win32(handle)) })
    }
}

unsafe fn unit(hwnd: HWND, v: i32) -> i32 {
    (v * GetDpiForWindow(hwnd).max(96) as i32 + 48) / 96
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() < 80 && id.bytes().all(|b| b.is_ascii_digit() || b == b'-')
}

fn http_response(
    status: StatusCode,
    mime: &str,
    body: Vec<u8>,
) -> Response<std::borrow::Cow<'static, [u8]>> {
    Response::builder()
        .status(status)
        .header(CONTENT_TYPE, mime)
        .header("Cache-Control", "public, max-age=3600")
        .body(std::borrow::Cow::Owned(body))
        .unwrap()
}

pub(super) struct Library {
    _context: WebContext,
    webview: WebView,
    web_ready: bool,
    ipc_rx: Receiver<String>,
    all: Vec<crate::history::HistoryItem>,
    texts: BTreeMap<String, String>,
    errors: BTreeMap<String, String>,
    attempted: HashSet<String>,
    query: String,
    selected_ids: Vec<String>,
    active_id: Option<String>,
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

fn active_item(data: &View) -> Option<crate::history::HistoryItem> {
    let lib = data.library.as_ref()?;
    let id = lib.active_id.as_deref()?;
    data.history.iter().find(|i| i.id == id).cloned()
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
            right: 1120,
            bottom: 760,
        },
        false,
    );
    if hwnd.is_null() {
        return Err("无法打开图片历史".into());
    }
    // Keep the native host hidden while WebView2 initializes so users never see
    // a black/empty intermediate frame. It is shown only after the first page
    // and custom protocol are ready.
    ShowWindow(hwnd, SW_HIDE);
    SetWindowLongPtrW(
        hwnd,
        GWL_EXSTYLE,
        GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & !(WS_EX_LAYERED as isize),
    );
    SetWindowLongPtrW(
        hwnd,
        GWL_STYLE,
        GetWindowLongPtrW(hwnd, GWL_STYLE) | WS_CLIPCHILDREN as isize,
    );
    ImmAssociateContextEx(hwnd, null_mut(), IACE_DEFAULT);
    let corner: i32 = DWMWCP_ROUND;
    DwmSetWindowAttribute(
        hwnd,
        DWMWA_WINDOW_CORNER_PREFERENCE as u32,
        (&corner as *const i32).cast(),
        4,
    );
    let border: u32 = theme::WINDOW_BORDER;
    DwmSetWindowAttribute(hwnd, 34, (&border as *const u32).cast(), 4);

    let mut cursor = POINT::default();
    GetCursorPos(&mut cursor);
    let monitor = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
    let mut work = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..zeroed()
    };
    GetMonitorInfoW(monitor, &mut work);
    let mut dpi_x: u32 = 0;
    let mut dpi_y: u32 = 0;
    let dpi = if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) == 0 && dpi_x > 0
    {
        dpi_x as f64
    } else {
        GetDpiForWindow(hwnd).max(96) as f64
    };
    let scale = dpi / 96.0;
    let width = ((920.0 * scale).round() as i32)
        .min(work.rcWork.right - work.rcWork.left - 32)
        .max(320);
    let height = ((600.0 * scale).round() as i32)
        .min(work.rcWork.bottom - work.rcWork.top - 32)
        .max(240);
    SetWindowPos(
        hwnd,
        HWND_TOPMOST,
        work.rcWork.left + (work.rcWork.right - work.rcWork.left - width) / 2,
        work.rcWork.top + (work.rcWork.bottom - work.rcWork.top - height) / 2,
        width,
        height,
        SWP_NOACTIVATE | SWP_FRAMECHANGED,
    );
    let actual_dpi = GetDpiForWindow(hwnd).max(96) as f64;
    let actual_scale = actual_dpi / 96.0;
    let final_w = ((920.0 * actual_scale).round() as i32)
        .min(work.rcWork.right - work.rcWork.left - 32)
        .max(320);
    let final_h = ((600.0 * actual_scale).round() as i32)
        .min(work.rcWork.bottom - work.rcWork.top - 32)
        .max(240);
    let (final_x, final_y) = if !state.owner_hwnd.is_null() {
        let mut owner_rect = RECT::default();
        if GetWindowRect(state.owner_hwnd, &mut owner_rect) != 0 {
            let owner_width = owner_rect.right - owner_rect.left;
            let x = (owner_rect.left + (owner_width - final_w) / 2)
                .clamp(work.rcWork.left, work.rcWork.right - final_w);
            let y = owner_rect.bottom + unit(hwnd, 32);
            (x, y.min(work.rcWork.bottom - final_h).max(work.rcWork.top))
        } else {
            (
                work.rcWork.left + (work.rcWork.right - work.rcWork.left - final_w) / 2,
                work.rcWork.top + (work.rcWork.bottom - work.rcWork.top - final_h) / 2,
            )
        }
    } else {
        (
            work.rcWork.left + (work.rcWork.right - work.rcWork.left - final_w) / 2,
            work.rcWork.top + (work.rcWork.bottom - work.rcWork.top - final_h) / 2,
        )
    };
    let mut actual_rc = RECT::default();
    GetWindowRect(hwnd, &mut actual_rc);
    if actual_rc.left != final_x
        || actual_rc.top != final_y
        || actual_rc.right - actual_rc.left != final_w
        || actual_rc.bottom - actual_rc.top != final_h
    {
        SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            final_x,
            final_y,
            final_w,
            final_h,
            SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }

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

    let (ipc_tx, ipc_rx) = mpsc::channel::<String>();
    let mut context = WebContext::new(Some(state.root.join("webview2")));
    let images_root = state.root.join("images");
    let owner = hwnd as usize;
    let mut cr = RECT::default();
    GetClientRect(hwnd, &mut cr);

    let webview = WebViewBuilder::new_with_web_context(&mut context)
        .with_bounds(Rect {
            position: PhysicalPosition::new(0, 0).into(),
            size: PhysicalSize::new(cr.right.max(1) as u32, cr.bottom.max(1) as u32).into(),
        })
        .with_background_color((255, 255, 255, 255))
        .with_hotkeys_zoom(false)
        .with_default_context_menus(false)
        .with_browser_accelerator_keys(false)
        .with_theme(Theme::Light)
        .with_custom_protocol("ptools-history".into(), move |_id, request| {
            let path = request.uri().path();
            match path {
                "/" | "/index.html" => {
                    http_response(StatusCode::OK, "text/html; charset=utf-8", INDEX_HTML.into())
                }
                "/styles.css" => {
                    http_response(StatusCode::OK, "text/css; charset=utf-8", STYLES_CSS.into())
                }
                "/app.js" => http_response(
                    StatusCode::OK,
                    "application/javascript; charset=utf-8",
                    APP_JS.into(),
                ),
                "/icons.js" => http_response(
                    StatusCode::OK,
                    "application/javascript; charset=utf-8",
                    ICONS_JS.into(),
                ),
                _ if path.starts_with("/thumb/") => {
                    let id = &path["/thumb/".len()..];
                    if valid_id(id) {
                        let p = images_root.join(format!("{id}-thumb.png"));
                        let fallback = images_root.join(format!("{id}.png"));
                        if let Ok(bytes) = fs::read(&p).or_else(|_| fs::read(&fallback)) {
                            return http_response(StatusCode::OK, "image/png", bytes);
                        }
                    }
                    http_response(StatusCode::NOT_FOUND, "text/plain", b"not found".to_vec())
                }
                _ if path.starts_with("/preview/") => {
                    let id = &path["/preview/".len()..];
                    if valid_id(id)
                        && let Ok(bytes) = fs::read(images_root.join(format!("{id}.png")))
                    {
                        return http_response(StatusCode::OK, "image/png", bytes);
                    }
                    http_response(StatusCode::NOT_FOUND, "text/plain", b"not found".to_vec())
                }
                _ => http_response(StatusCode::NOT_FOUND, "text/plain", b"not found".to_vec()),
            }
        })
        .with_ipc_handler(move |req| {
            if ipc_tx.send(req.into_body()).is_ok() {
                PostMessageW(owner as HWND, WM_HISTORY_IPC, 0, 0);
            }
        })
        .with_url("http://ptools-history.localhost/index.html")
        .build_as_child(&ParentHwnd(hwnd))
        .map_err(|e| format!("初始化图片历史 WebView2 失败：{e}"))?;

    let data = &mut *view(hwnd);
    data.library = Some(Library {
        _context: context,
        webview,
        web_ready: false,
        ipc_rx,
        all,
        texts: read_json(&state.root.join("history-ocr.json")).unwrap_or_default(),
        errors: BTreeMap::new(),
        attempted: HashSet::new(),
        query: String::new(),
        selected_ids: vec![],
        active_id: None,
        sender,
        receiver,
        cancelled,
        indexing: false,
        pending: 0,
        status: "双击或 Enter 贴图 · Ctrl+C 复制图片 · Esc 关闭".into(),
    });
    refresh(hwnd, true);
    SetTimer(hwnd, POLL, 120, None);
    ShowWindow(hwnd, SW_SHOW);
    SetForegroundWindow(hwnd);
    if let Some(lib) = &data.library {
        let _ = lib.webview.focus();
    }
    Ok(())
}

unsafe fn push_state(hwnd: HWND) {
    let data = &mut *view(hwnd);
    let Some(lib) = data.library.as_ref() else {
        return;
    };
    if !lib.web_ready {
        return;
    }
    let item = active_item(data);
    let can_replay = lib.selected_ids.len() == 1
        && item.as_ref().is_some_and(|i| {
            History::new(&(*data.app).root, (*data.app).settings.history_days)
                .is_ok_and(|h| h.has_replay(&i.id))
        });
    let ocr_text = match item.as_ref() {
        None => "没有选中图片".into(),
        Some(item) => {
            if let Some(text) = lib.texts.get(&item.id) {
                if text.trim().is_empty() {
                    "未识别到文字，仍可复制或保存图片。".into()
                } else {
                    text.clone()
                }
            } else if let Some(error) = lib.errors.get(&item.id) {
                format!("文字识别失败：{error}\n\n关闭并重新打开历史可重试；图片操作仍可使用。")
            } else {
                "正在离线识别文字…".into()
            }
        }
    };
    let can_copy_ocr = item
        .as_ref()
        .and_then(|i| lib.texts.get(&i.id))
        .is_some_and(|s| !s.trim().is_empty());

    let items: Vec<serde_json::Value> = data
        .history
        .iter()
        .map(|h| {
            json!({
                "id": h.id,
                "source": h.source,
                "width": h.width,
                "height": h.height,
                "time": local_time(h.created).split_whitespace().last().unwrap_or(""),
                "age": relative_age(h.created),
            })
        })
        .collect();

    let payload = json!({
        "kind": "state",
        "totalCount": lib.all.len(),
        "query": lib.query,
        "items": items,
        "selectedIds": lib.selected_ids,
        "activeId": lib.active_id,
        "ocrText": ocr_text,
        "canCopyOcr": can_copy_ocr,
        "canReplay": can_replay,
        "status": lib.status,
    });
    if let Ok(json_str) = serde_json::to_string(&payload) {
        let script = format!("window.__ptoolsHistoryReceive&&window.__ptoolsHistoryReceive({json_str});");
        let _ = lib.webview.evaluate_script(&script);
    }
}

unsafe fn refresh(hwnd: HWND, select_first: bool) {
    let data = &mut *view(hwnd);
    let lib = data.library.as_mut().unwrap();
    let prev_active = lib.active_id.clone();
    let prev_selected = lib.selected_ids.clone();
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

    let visible_ids: HashSet<&str> = data.history.iter().map(|i| i.id.as_str()).collect();
    lib.selected_ids.retain(|id| visible_ids.contains(id.as_str()));
    if lib.selected_ids.is_empty() && select_first && !data.history.is_empty() {
        let pick = prev_active
            .filter(|id| visible_ids.contains(id.as_str()))
            .or_else(|| {
                prev_selected
                    .into_iter()
                    .find(|id| visible_ids.contains(id.as_str()))
            })
            .unwrap_or_else(|| data.history[0].id.clone());
        lib.selected_ids = vec![pick.clone()];
        lib.active_id = Some(pick);
    } else if !lib
        .active_id
        .as_deref()
        .is_some_and(|id| visible_ids.contains(id))
    {
        lib.active_id = lib.selected_ids.first().cloned();
    }
    ensure_ocr_for_active(hwnd);
    push_state(hwnd);
}

unsafe fn ensure_ocr_for_active(hwnd: HWND) {
    let data = &mut *view(hwnd);
    let item = active_item(data);
    let lib = data.library.as_mut().unwrap();
    if let Some(item) = item
        && !lib.texts.contains_key(&item.id)
        && !lib.attempted.contains(&item.id)
        && lib.pending == 0
    {
        lib.pending = 1;
        lib.attempted.insert(item.id.clone());
        let _ = lib.sender.send(vec![item]);
    }
}

unsafe fn handle_ipc(hwnd: HWND) {
    let data = &mut *view(hwnd);
    let messages: Vec<String> = data
        .library
        .as_ref()
        .map(|l| l.ipc_rx.try_iter().collect())
        .unwrap_or_default();
    for raw in messages {
        let Ok(msg) = serde_json::from_str::<serde_json::Value>(&raw) else {
            continue;
        };
        let kind = msg.get("type").and_then(|v| v.as_str()).unwrap_or("");
        match kind {
            "ready" => {
                if let Some(lib) = data.library.as_mut() {
                    lib.web_ready = true;
                }
                push_state(hwnd);
            }
            "startDrag" => {
                if (GetAsyncKeyState(VK_LBUTTON as i32) as u16 & 0x8000) != 0 {
                    ReleaseCapture();
                    SendMessageW(hwnd, WM_NCLBUTTONDOWN, HTCAPTION as usize, 0);
                }
            }
            "close" => {
                DestroyWindow(hwnd);
                return;
            }
            "filter" => {
                let query = msg
                    .get("query")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let lib = data.library.as_mut().unwrap();
                lib.query = query;
                if !lib.query.is_empty() && !lib.indexing {
                    let batch: Vec<_> = lib
                        .all
                        .iter()
                        .filter(|i| !lib.texts.contains_key(&i.id) && !lib.attempted.contains(&i.id))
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
            }
            "select" => {
                let ids: Vec<String> = msg
                    .get("ids")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|v| v.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default();
                let active = msg.get("activeId").and_then(|v| v.as_str()).map(String::from);
                if let Some(lib) = data.library.as_mut() {
                    lib.selected_ids = ids;
                    lib.active_id = active;
                }
                ensure_ocr_for_active(hwnd);
                push_state(hwnd);
            }
            "pin" | "copyImage" | "saveImage" | "copyOcr" | "replay" | "removeSelected"
            | "clearAll" => {
                if let Err(e) = perform_action(hwnd, kind) {
                    alert(hwnd, &e);
                }
            }
            _ => {}
        }
    }
}

unsafe fn perform_action(hwnd: HWND, kind: &str) -> Result<()> {
    let data = &mut *view(hwnd);
    let state = &mut *data.app;
    if kind == "clearAll" || kind == "removeSelected" {
        let ids: Vec<String> = if kind == "clearAll" {
            data.library
                .as_ref()
                .unwrap()
                .all
                .iter()
                .map(|i| i.id.clone())
                .collect()
        } else {
            data.library.as_ref().unwrap().selected_ids.clone()
        };
        if ids.is_empty() {
            return Ok(());
        }
        let message = if kind == "clearAll" {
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
    let Some(item) = active_item(data) else {
        return Ok(());
    };
    if kind == "replay" {
        return replay::open(state, &item.id);
    }
    if kind == "copyOcr" {
        if let Some(text) = data.library.as_ref().and_then(|l| l.texts.get(&item.id)) {
            copy_text(hwnd, text)?;
        }
        return Ok(());
    }
    let image = History::new(&state.root, state.settings.history_days)?.load_item(&item, false)?;
    match kind {
        "pin" => {
            pin(state, image, None, false, None)?;
        }
        "copyImage" => copy_image(hwnd, &image)?,
        "saveImage" => {
            if let Some(path) = save_dialog(hwnd) {
                save_image(&path, &image)?;
            }
        }
        _ => {}
    }
    Ok(())
}

pub(super) unsafe fn message(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    let data = &mut *view(hwnd);
    data.library.as_ref()?;
    if msg == WM_APP + 26 {
        let lib = data.library.as_ref().unwrap();
        let _ = write_json(
            &(*data.app).root.join(".history-diagnostics.json"),
            &json!({
                "count": data.history.len(),
                "total": lib.all.len(),
                "selected": lib.selected_ids.len(),
            }),
        );
        return Some(0);
    }
    match msg {
        WM_ERASEBKGND => Some(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            let mut rc = RECT::default();
            GetClientRect(hwnd, &mut rc);
            FillRect(dc, &rc, theme::background_brush());
            EndPaint(hwnd, &ps);
            Some(0)
        }
        WM_HISTORY_IPC => {
            handle_ipc(hwnd);
            Some(0)
        }
        WM_SIZE => {
            let mut cr = RECT::default();
            GetClientRect(hwnd, &mut cr);
            if let Some(lib) = &data.library {
                let _ = lib.webview.set_bounds(Rect {
                    position: PhysicalPosition::new(0, 0).into(),
                    size: PhysicalSize::new(cr.right.max(1) as u32, cr.bottom.max(1) as u32).into(),
                });
            }
            Some(0)
        }
        WM_DPICHANGED => {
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
            Some(0)
        }
        WM_TIMER if w == POLL => {
            let item = active_item(data);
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
            let mut changed = false;
            if let Some(note) = replay_note {
                if lib.status != note {
                    lib.status = note;
                    changed = true;
                }
            } else if lib.status.starts_with("整屏快照") || lib.status.starts_with("此记录没有") {
                lib.status = "回溯恢复整屏、选区与标注 · Esc 关闭".into();
                changed = true;
            }
            let mut ocr_changed = false;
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
                    ocr_changed = true;
                }
            }
            if ocr_changed {
                let _ = write_json(&(*data.app).root.join("history-ocr.json"), &lib.texts);
                if lib.pending == 0 {
                    lib.indexing = false;
                }
                if lib.query.is_empty() {
                    push_state(hwnd);
                } else {
                    refresh(hwnd, true);
                }
            } else if changed {
                push_state(hwnd);
            }
            Some(0)
        }
        WM_KEYDOWN if w == VK_ESCAPE as usize => {
            DestroyWindow(hwnd);
            Some(0)
        }
        WM_CONTEXTMENU => Some(0),
        _ => None,
    }
}
