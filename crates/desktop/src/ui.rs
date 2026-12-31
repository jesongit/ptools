//! Native Win32 launcher host embedding a lightweight wry (WebView2) uTools-style UI.
#![allow(unsafe_op_in_unsafe_fn)]
#![allow(clippy::needless_borrow)]

use crate::input::{InputMode, InputState};
use ptools_core::*;
use ptools_ui as theme;
use serde_json::json;
use std::{
    collections::{BTreeMap, HashMap, HashSet, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    mem::{size_of, zeroed},
    path::PathBuf,
    ptr::{null, null_mut},
    sync::{
        atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering},
        mpsc::{self, Receiver, Sender},
    },
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::{Dwm::*, Gdi::*},
    System::{
        Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
        DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
        LibraryLoader::GetModuleHandleW,
        Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
        Registry::*,
        Threading::CreateMutexW,
    },
    UI::{
        Controls::{
            DRAWITEMSTRUCT, Dialogs::*, ICC_STANDARD_CLASSES, INITCOMMONCONTROLSEX,
            InitCommonControlsEx, MEASUREITEMSTRUCT,
        },
        HiDpi::*,
        Input::KeyboardAndMouse::*,
        Shell::*,
        WindowsAndMessaging::*,
    },
};

mod center;
mod history;
mod icons;
mod webview;

const WM_SHOW: u32 = WM_APP + 1;
const WM_WORK: u32 = WM_APP + 2;
const WM_TRAY: u32 = WM_APP + 3;
const WM_IPC: u32 = WM_APP + 20;
const WM_RECORD: u32 = WM_APP + 45;

const HOTKEY_ID: i32 = 101;
const COMMAND_HOTKEY: i32 = 102;
const TIMER_SMOKE: usize = 301;
const TIMER_UPDATE: usize = 302;
const TIMER_REPAIR: usize = 303;
const TIMER_HISTORY: usize = 304;
const APPLICATION_ICON_ID: usize = 1;

const WINDOW_WIDTH: i32 = 800;
const TOP_BAR_HEIGHT: i32 = 60;
const GRID_COLS: usize = 8;
const GRID_MAX_ROWS: usize = 3;

static RECORD_LOCAL: AtomicBool = AtomicBool::new(false);
static RECORD_WINDOW: AtomicUsize = AtomicUsize::new(0);
static RECORD_MODIFIERS: AtomicU32 = AtomicU32::new(0);

unsafe extern "system" fn record_hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    let hwnd = RECORD_WINDOW.load(Ordering::Relaxed) as HWND;
    if code >= 0 && !hwnd.is_null() {
        let vk = (*(l as *const KBDLLHOOKSTRUCT)).vkCode;
        let down = [WM_KEYDOWN, WM_SYSKEYDOWN].contains(&(w as u32));
        let up = [WM_KEYUP, WM_SYSKEYUP].contains(&(w as u32));
        let bit = match vk as u16 {
            VK_CONTROL | VK_LCONTROL | VK_RCONTROL => MOD_CONTROL,
            VK_MENU | VK_LMENU | VK_RMENU => MOD_ALT,
            VK_SHIFT | VK_LSHIFT | VK_RSHIFT => MOD_SHIFT,
            VK_LWIN | VK_RWIN => MOD_WIN,
            _ => 0,
        };
        if bit != 0 {
            if down {
                RECORD_MODIFIERS.fetch_or(bit, Ordering::Relaxed);
            } else if up {
                RECORD_MODIFIERS.fetch_and(!bit, Ordering::Relaxed);
            }
        } else if down {
            let mods = RECORD_MODIFIERS.load(Ordering::Relaxed);
            if [VK_ESCAPE as u32, VK_BACK as u32].contains(&vk)
                || mods != 0 && ((0x30..=0x5A).contains(&vk) || vk == VK_SPACE as u32)
                || (0x70..=0x87).contains(&vk)
                || RECORD_LOCAL.load(Ordering::Relaxed) && [0xbc, 0xbe].contains(&vk)
            {
                PostMessageW(hwnd, WM_RECORD, vk as usize, mods as isize);
            }
        }
        return 1;
    }
    CallNextHookEx(null_mut(), code, w, l)
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

unsafe fn application_icon(small: bool) -> HICON {
    let (width, height) = if small {
        (SM_CXSMICON, SM_CYSMICON)
    } else {
        (SM_CXICON, SM_CYICON)
    };
    let icon = LoadImageW(
        GetModuleHandleW(null()),
        APPLICATION_ICON_ID as *const u16,
        IMAGE_ICON,
        GetSystemMetrics(width),
        GetSystemMetrics(height),
        LR_SHARED,
    ) as HICON;
    if icon.is_null() {
        LoadIconW(null_mut(), IDI_APPLICATION)
    } else {
        icon
    }
}

#[derive(Clone, PartialEq, Eq)]
enum HotkeyTarget {
    Search,
    Command,
    Plugin(String, String),
    CaptureLocal(String),
}

#[derive(Clone)]
enum Page {
    Home,
    Menu,
    Plugins,
    Plugin(String),
    Settings,
    /// Embedded image history, rendered inside the launcher WebView below the search bar.
    History,
}
impl Page {
    fn hotkey_settings(&self) -> bool {
        matches!(self, Self::Settings | Self::Plugin(_))
    }
}

#[derive(Clone)]
enum Action {
    Launch(Box<SearchEntry>),
    Refresh,
    Plugins,
    Settings,
    Detail(String),
    Toggle(String),
    Uninstall(String),
    SetHotkey(String),
    RecordHotkey(HotkeyTarget),
    OpenData,
    OpenLog,
    ResetHistory,
    Autostart,
    Update,
    ToggleUpdateCheck,
    Exit,
}

#[derive(Clone)]
struct Row {
    title: String,
    subtitle: String,
    icon_path: Option<String>,
    badge: String,
    version: Option<String>,
    description: Option<String>,
    action: Action,
}

enum Event {
    Center(center::Change),
    ShellCommands(String, Vec<crate::app_shell::Kind>),
    ShellInvoked(Result<()>),
    Refreshed(Cache, Vec<String>, Option<String>),
    Installed(Result<Manifest>),
    Uninstalled(String, Result<()>),
    CommandFinished(u64, Result<crate::command::CommandResult>),
    UpdateChecked(Result<crate::updater::Check>),
    UpdatePrepared(Result<crate::updater::Prepared>),
    RepairPrepared(Result<crate::updater::Prepared>),
}

struct ResultPanel {
    output: String,
    copy: Option<String>,
    terminal: bool,
    error: bool,
}

/// State for the image history page embedded in the launcher WebView.
#[derive(Default)]
struct HistoryPanel {
    items: Vec<history::HistoryItem>,
    selected_ids: Vec<String>,
    active_id: Option<String>,
    query: String,
    texts: BTreeMap<String, String>,
    status: String,
    /// Set while waiting for the capture plugin's OCR result for `active_id`.
    ocr_pending: Option<String>,
}

struct State {
    center: center::Center,
    webview: Option<webview::LauncherWebView>,
    web_ready: bool,
    ipc_tx: Sender<String>,
    ipc_rx: Receiver<String>,
    gesture: Option<crate::gesture::Gesture>,
    sessions: crate::interactive::Sessions,
    plugin_hotkeys: HashMap<i32, (String, String)>,
    paths: Paths,
    settings: Settings,
    cache: Cache,
    index: Vec<SearchEntry>,
    page: Page,
    rows: Vec<Row>,
    selected: usize,
    input: InputState,
    saved: Option<(Page, InputState)>,
    status: String,
    busy: bool,
    update_busy: bool,
    update_candidate: Option<crate::updater::Candidate>,
    host_pending: Option<crate::updater::Prepared>,
    repair_prepared: Option<crate::updater::Prepared>,
    repair_last_try: u64,
    repair_last_probe: u64,
    repair_required: bool,
    update_message: String,
    dialog: bool,
    hotkey_ok: bool,
    panel: Option<ResultPanel>,
    copied: bool,
    history_selection: Option<usize>,
    /// Embedded image history panel state (see `history` module).
    history: HistoryPanel,
    command_directory: PathBuf,
    submitted_command: String,
    command_running: bool,
    command_id: u64,
    command_result: Option<Result<crate::command::CommandResult>>,
    recording: Option<HotkeyTarget>,
    record_hook: HHOOK,
    shell_actions: HashMap<String, Vec<crate::app_shell::Kind>>,
    shell_pending: HashSet<String>,
    pending_ctx_menu: Option<(String, i32, i32, String)>,
    scale: f64,
    positioning: bool,
    drag_origin: Option<LauncherPosition>,
    tx: Sender<Event>,
    rx: Receiver<Event>,
    tray: NOTIFYICONDATAW,
    previous_window: HWND,
    monitor: HMONITOR,
    taskbar_message: u32,
}

fn instance_name(paths: &Paths) -> String {
    let mut hasher = DefaultHasher::new();
    paths
        .root
        .canonicalize()
        .unwrap_or_else(|_| paths.root.clone())
        .to_string_lossy()
        .to_lowercase()
        .hash(&mut hasher);
    format!("ptools.window.{:016x}", hasher.finish())
}

pub fn is_running(paths: &Paths) -> bool {
    unsafe { !FindWindowW(wide(&instance_name(paths)).as_ptr(), null()).is_null() }
}

pub fn error_box(message: &str) {
    unsafe {
        MessageBoxW(
            null_mut(),
            wide(message).as_ptr(),
            wide("ptools").as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}

unsafe fn state(hwnd: HWND) -> *mut State {
    GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut State
}

unsafe fn px(s: *mut State, n: i32) -> i32 {
    (n as f64 * (*s).scale).round() as i32
}

unsafe fn monitor_scale(monitor: HMONITOR) -> f64 {
    let mut dpi_x: u32 = 0;
    let mut dpi_y: u32 = 0;
    if !monitor.is_null()
        && GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) == 0
        && dpi_x > 0
    {
        return dpi_x as f64 / 96.0;
    }
    GetDpiForSystem().max(96) as f64 / 96.0
}

pub fn run(
    paths: Paths,
    settings: Settings,
    mut cache: Cache,
    hidden: bool,
    smoke: bool,
) -> Result<()> {
    unsafe {
        let class_name = wide(&instance_name(&paths));
        let existing = FindWindowW(class_name.as_ptr(), null());
        if !existing.is_null() {
            let mut pid = 0;
            GetWindowThreadProcessId(existing, &mut pid);
            AllowSetForegroundWindow(pid);
            PostMessageW(existing, WM_SHOW, usize::from(std::env::args().any(|a|a=="--plugin-center")), 0);
            return Ok(());
        }
        let mutex_name = wide(&format!("Local\\{}", instance_name(&paths)));
        let mutex = CreateMutexW(null(), 0, mutex_name.as_ptr());
        if mutex.is_null() {
            return Err("无法创建单实例锁".into());
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            CloseHandle(mutex);
            return Err("ptools 正在启动，请稍后重试".into());
        }
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let com_init = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) >= 0;
        let controls = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_STANDARD_CLASSES,
        };
        InitCommonControlsEx(&controls);
        let (plugins, errors) = discover_plugins(&paths.plugins);
        cache
            .plugins
            .retain(|id, _| plugins.iter().any(|p| &p.manifest.id == id));
        let index = build_index(&cache, &settings);
        let (tx, rx) = mpsc::channel();
        let (ipc_tx, ipc_rx) = mpsc::channel();
        let background = CreateSolidBrush(theme::BACKGROUND);
        let update_message = crate::updater::source_summary(&settings);
        let mut app = Box::new(State {
            center: center::Center::load(&paths),
            webview: None,
            web_ready: false,
            ipc_tx,
            ipc_rx,
            gesture: None,
            sessions: Default::default(),
            plugin_hotkeys: HashMap::new(),
            paths,
            settings,
            cache,
            index,
            page: Page::Home,
            rows: vec![],
            selected: 0,
            input: InputState::default(),
            saved: None,
            status: if errors.is_empty() {
                "输入应用或系统功能 · 拼音 / 首字母也可以".into()
            } else {
                format!("{} 个插件加载失败，打开通用设置查看日志", errors.len())
            },
            busy: false,
            update_busy: false,
            update_candidate: None,
            host_pending: None,
            repair_prepared: None,
            repair_last_try: 0,
            repair_last_probe: now(),
            repair_required: false,
            update_message,
            dialog: false,
            hotkey_ok: false,
            panel: None,
            copied: false,
            history_selection: None,
            history: HistoryPanel::default(),
            command_directory: crate::command::working_directory(),
            submitted_command: String::new(),
            command_running: false,
            command_id: 0,
            command_result: None,
            recording: None,
            record_hook: null_mut(),
            shell_actions: HashMap::new(),
            shell_pending: HashSet::new(),
            pending_ctx_menu: None,
            scale: GetDpiForSystem().max(96) as f64 / 96.0,
            positioning: false,
            drag_origin: None,
            tx,
            rx,
            tray: zeroed(),
            previous_window: null_mut(),
            monitor: null_mut(),
            taskbar_message: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
        });

        let module = GetModuleHandleW(null());
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(window_proc),
            hInstance: module,
            hIcon: application_icon(false),
            hIconSm: application_icon(true),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: background,
            lpszClassName: class_name.as_ptr(),
            ..zeroed()
        };
        if RegisterClassExW(&wc) == 0 {
            CloseHandle(mutex);
            if com_init {
                CoUninitialize();
            }
            return Err(format!("注册窗口类失败：{}", GetLastError()));
        }
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            class_name.as_ptr(),
            wide("ptools").as_ptr(),
            WS_POPUP | WS_CLIPCHILDREN,
            0,
            0,
            px(&raw mut *app, WINDOW_WIDTH),
            px(&raw mut *app, TOP_BAR_HEIGHT),
            null_mut(),
            null_mut(),
            module,
            (&mut *app as *mut State).cast(),
        );
        if hwnd.is_null() {
            CloseHandle(mutex);
            if com_init {
                CoUninitialize();
            }
            return Err(format!("创建窗口失败：{}", GetLastError()));
        }
        apply_window_frame(hwnd);

        // Initialize WebView2 inside portable data_dir/webview2
        let mut client = RECT::default();
        GetClientRect(hwnd, &mut client);
        match webview::LauncherWebView::new(
            hwnd,
            app.paths.root.join("webview2"),
            app.paths.root.join("plugin-data").join("capture"),
            client.right,
            client.bottom,
            app.ipc_tx.clone(),
            WM_IPC,
        ) {
            Ok(wv) => app.webview = Some(wv),
            Err(err) => {
                DestroyWindow(hwnd);
                CloseHandle(mutex);
                if com_init {
                    CoUninitialize();
                }
                return Err(err);
            }
        }

        app.hotkey_ok = register_hotkey(hwnd, &app.settings.hotkey);
        if !app.hotkey_ok {
            app.status = format!("{} 已被占用，请在快捷键设置中更换", app.settings.hotkey);
        }
        register_command_hotkey(hwnd);
        setup_tray(hwnd);
        sync_plugin_hotkeys(hwnd);
        rebuild(hwnd);
        if std::env::args().any(|arg| arg == "--plugin-center") {
            navigate(hwnd, Page::Plugins);
            show(hwnd);
        } else if !hidden {
            show(hwnd);
        }
        start_refresh(hwnd);
        if !smoke {
            center::check(hwnd,false);
            start_update_check(hwnd, false);
            SetTimer(hwnd, TIMER_UPDATE, 24 * 60 * 60 * 1000, None);
            SetTimer(hwnd, TIMER_REPAIR, 2000, None);
        } else {
            SetTimer(hwnd, TIMER_SMOKE, 5000, None);
        }

        let mut message: MSG = zeroed();
        loop {
            let status = GetMessageW(&mut message, null_mut(), 0, 0);
            if status <= 0 {
                break;
            }
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        app.webview = None;
        DeleteObject(background);
        CloseHandle(mutex);
        if com_init {
            CoUninitialize();
        }
        Ok(())
    }
}

unsafe fn apply_window_frame(hwnd: HWND) {
    let corner: i32 = DWMWCP_ROUND;
    DwmSetWindowAttribute(
        hwnd,
        DWMWA_WINDOW_CORNER_PREFERENCE as u32,
        (&corner as *const i32).cast(),
        4,
    );
    let border: u32 = theme::rgb(212, 218, 228);
    DwmSetWindowAttribute(hwnd, 34, (&border as *const u32).cast(), 4);
    let light: u32 = 0;
    DwmSetWindowAttribute(
        hwnd,
        DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
        (&light as *const u32).cast(),
        4,
    );
}

unsafe fn register_hotkey(hwnd: HWND, name: &str) -> bool {
    crate::interactive::hotkey(name).is_some_and(|(modifiers, key)| {
        RegisterHotKey(hwnd, HOTKEY_ID, modifiers | MOD_NOREPEAT, key) != 0
    })
}

unsafe fn register_command_hotkey(hwnd: HWND) {
    let s = state(hwnd);
    UnregisterHotKey(hwnd, COMMAND_HOTKEY);
    if let Some((mods, key)) = crate::interactive::hotkey(&(*s).settings.command_hotkey)
        && RegisterHotKey(hwnd, COMMAND_HOTKEY, mods | MOD_NOREPEAT, key) == 0
    {
        (*s).status = "命令模式快捷键注册失败，请在设置中修改".into();
    }
}

unsafe fn sync_plugin_hotkeys(hwnd: HWND) {
    sync_hotkeys_for(hwnd, None);
}

unsafe fn sync_hotkeys_for(hwnd: HWND, changed: Option<&str>) {
    let s = state(hwnd);
    let mut plugins = match changed {
        Some(id) => load_plugin(&(*s).paths.plugins.join(id)).ok()
            .filter(|p| p.manifest.id == id).into_iter().collect(),
        None => discover_plugins(&(*s).paths.plugins).0,
    };
    // An existing binding keeps priority over a newly installed default.
    plugins.sort_by_key(|p| !(*s).plugin_hotkeys.values().any(|(id,_)| *id==p.manifest.id));
    (*s).plugin_hotkeys.retain(|id, (owner, _)| {
        if changed.is_some_and(|plugin| plugin != owner) { return true; }
        UnregisterHotKey(hwnd, *id);
        false
    });
    if changed.is_none_or(|id| id == "capture") {
        sync_capture(hwnd, &plugins);
    }
    let mut id = 1000;
    for plugin in plugins {
        let name = &plugin.manifest.id;
        if (*s).settings.disabled_plugins.contains(name) {
            continue;
        }
        for action in &plugin.manifest.actions {
            if action_is_internal(&action.id) { continue; }
            let key = format!("{name}:{}", action.id);
            let value = (*s).settings.plugin_hotkeys.get(&key).map(String::as_str)
                .or(action.hotkey.as_deref());
            if let Some(value) = value.filter(|s| !s.is_empty())
                && let Some((mods, vk)) = crate::interactive::hotkey(value)
            {
                while (*s).plugin_hotkeys.contains_key(&id) { id += 1; }
                if RegisterHotKey(hwnd, id, mods, vk) != 0 {
                    (*s).plugin_hotkeys.insert(id, (name.clone(), action.id.clone()));
                } else {
                    (*s).status = format!("{} 的快捷键 {value} 被占用，可在快捷键管理中更换", action.title);
                }
                id += 1;
            }
        }
    }
}

unsafe fn sync_capture(hwnd: HWND, plugins: &[Plugin]) {
    let s = state(hwnd);
    if plugins.iter().any(|plugin| plugin.manifest.id == "capture")
        && let Err(error) =
            ptools_core::capture_keys::CaptureKeys::from_overrides(&(*s).settings.plugin_hotkeys)
                .store(&(*s).paths.root.join("plugin-data/capture"))
    {
        (*s).status = format!("截图内快捷键保存失败：{error}");
    }
    let capture_enabled = plugins.iter().any(|plugin| {
        plugin.manifest.id == "capture"
            && !(*s).settings.disabled_plugins.contains("capture")
            && interactive_executable(plugin, "capture").is_ok()
    });
    if capture_enabled && (*s).sessions.switching.as_deref()!=Some("capture") {
        let _ = (*s).sessions.prepare_capture(&(*s).paths, &(*s).settings);
    } else {
        (*s).sessions.stop("capture");
    }
    let gesture_enabled = plugins.iter().any(|plugin| {
        plugin.manifest.id == "capture"
            && !(*s).settings.disabled_plugins.contains("capture")
            && plugin.manifest.actions.iter().any(|a| a.id == "quick")
            && interactive_executable(plugin, "quick").is_ok()
    });
    if !gesture_enabled {
        (*s).gesture = None;
    } else if (*s).gesture.is_none() {
        match crate::gesture::Gesture::start(hwnd) {
            Ok(gesture) => (*s).gesture = Some(gesture),
            Err(error) => (*s).status = error,
        }
    }
}

unsafe fn setup_tray(hwnd: HWND) {
    let s = state(hwnd);
    let mut tray: NOTIFYICONDATAW = zeroed();
    tray.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    tray.hWnd = hwnd;
    tray.uID = 1;
    tray.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    tray.uCallbackMessage = WM_TRAY;
    tray.hIcon = application_icon(true);
    let tip = wide(&format!("ptools · {}", (*s).settings.hotkey));
    tray.szTip[..tip.len().min(128)].copy_from_slice(&tip[..tip.len().min(128)]);
    Shell_NotifyIconW(NIM_ADD, &tray);
    (*s).tray = tray;
}

unsafe fn desired_dimensions(s: *mut State) -> (i32, i32) {
    if matches!((*s).page, Page::History) {
        return (WINDOW_WIDTH, 600);
    }
    if !matches!((*s).page, Page::Home) {
        return (WINDOW_WIDTH, 540);
    }
    if let Some(panel) = &(*s).panel {
        return (WINDOW_WIDTH, if panel.terminal { 548 } else { 456 });
    }
    let count = (*s).rows.len();
    if count == 0 {
        if (*s).input.text.trim().is_empty() {
            return (WINDOW_WIDTH, TOP_BAR_HEIGHT);
        }
        return (WINDOW_WIDTH, 168);
    }
    let rows_vis = count.div_ceil(GRID_COLS).clamp(1, GRID_MAX_ROWS) as i32;
    (WINDOW_WIDTH, TOP_BAR_HEIGHT + 34 + rows_vis * 96 + 18 + 32)
}

unsafe fn layout(hwnd: HWND) {
    let s = state(hwnd);
    let monitor = if (*s).monitor.is_null() {
        MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST)
    } else {
        (*s).monitor
    };
    let mut info: MONITORINFO = zeroed();
    info.cbSize = size_of::<MONITORINFO>() as u32;
    if GetMonitorInfoW(monitor, &mut info) == 0 {
        (*s).monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW((*s).monitor, &mut info);
    }
    let work = info.rcWork;
    let (lw, lh) = desired_dimensions(s);
    let width = px(s, lw).min(work.right - work.left - 20).max(1);
    let height = px(s, lh).min(work.bottom - work.top - 20).max(1);
    let mut current = RECT::default();
    GetWindowRect(hwnd, &mut current);
    if current.right - current.left != width || current.bottom - current.top != height {
        let remembered = (*s).settings.launcher_position;
        let mut x = remembered.map_or(current.left, |p| p.x);
        let mut y = remembered.map_or(current.top, |p| p.y);
        if let Some(position) = remembered {
            x = position.x.clamp(work.left, work.right - width);
        } else if current.right - current.left <= 0 || x < work.left || x + width > work.right {
            x = work.left + (work.right - work.left - width) / 2;
        }
        if remembered.is_none() && (current.bottom - current.top <= 0 || y < work.top) {
            y = work.top + (work.bottom - work.top) * 20 / 100;
        }
        y = y
            .min(work.bottom - height - px(s, 16))
            .max(work.top + px(s, 8));
        SetWindowPos(
            hwnd,
            null_mut(),
            x,
            y,
            width,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
    let mut cr = RECT::default();
    GetClientRect(hwnd, &mut cr);
    if let Some(wv) = &(*s).webview {
        wv.resize(cr.right, cr.bottom);
    }
}

unsafe fn show(hwnd: HWND) {
    let s = state(hwnd);
    let foreground = GetForegroundWindow();
    if foreground != hwnd && GetAncestor(foreground, GA_ROOT) != hwnd {
        (*s).previous_window = foreground;
    }
    let remembered = (*s).settings.launcher_position;
    let mut point: POINT = zeroed();
    if let Some(position) = remembered {
        point.x = position.x;
        point.y = position.y;
    } else {
        GetCursorPos(&mut point);
    }
    let monitor = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
    (*s).monitor = monitor;
    (*s).scale = monitor_scale(monitor);
    let mut info: MONITORINFO = zeroed();
    info.cbSize = size_of::<MONITORINFO>() as u32;
    GetMonitorInfoW(monitor, &mut info);
    let work = info.rcWork;
    let (lw, lh) = desired_dimensions(s);
    let calc_rect = |scale: f64| -> (i32, i32, i32, i32) {
        let width = ((lw as f64 * scale).round() as i32)
            .min(work.right - work.left - 20)
            .max(1);
        let height = ((lh as f64 * scale).round() as i32)
            .min(work.bottom - work.top - 20)
            .max(1);
        let pad_bottom = (16.0 * scale).round() as i32;
        let pad_top = (8.0 * scale).round() as i32;
        let x = remembered
            .map_or(work.left + (work.right - work.left - width) / 2, |p| p.x)
            .clamp(work.left, work.right - width);
        let top = remembered
            .map_or(work.top + (work.bottom - work.top) * 20 / 100, |p| p.y)
            .min(work.bottom - height - pad_bottom)
            .max(work.top + pad_top);
        (x, top, width, height)
    };
    let (x, top, width, height) = calc_rect((*s).scale);
    (*s).positioning = true;
    SetWindowPos(hwnd, HWND_TOPMOST, x, top, width, height, SWP_SHOWWINDOW);
    let actual_dpi = GetDpiForWindow(hwnd);
    if actual_dpi > 0 {
        (*s).scale = actual_dpi as f64 / 96.0;
    }
    let (fx, fy, fw, fh) = calc_rect((*s).scale);
    let mut actual = RECT::default();
    GetWindowRect(hwnd, &mut actual);
    if actual.left != fx
        || actual.top != fy
        || actual.right - actual.left != fw
        || actual.bottom - actual.top != fh
    {
        SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            fx,
            fy,
            fw,
            fh,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
    (*s).positioning = false;
    let mut cr = RECT::default();
    GetClientRect(hwnd, &mut cr);
    if let Some(wv) = &(*s).webview {
        wv.resize(cr.right, cr.bottom);
    }
    SetForegroundWindow(hwnd);
    if let Some(wv) = &(*s).webview {
        wv.focus();
        if (*s).web_ready {
            wv.send(&json!({ "kind": "focus", "selectAll": true }));
        }
    }
}

unsafe fn hide(hwnd: HWND, restore: bool) {
    cancel_recording(hwnd);
    let previous = (*state(hwnd)).previous_window;
    ShowWindow(hwnd, SW_HIDE);
    if restore && !previous.is_null() && IsWindow(previous) != 0 {
        SetForegroundWindow(previous);
    }
}

/// Image history retention days, read from the capture plugin's own settings.json so the
/// embedded panel honours the same retention rule as the native history window.
fn capture_history_days(root: &std::path::Path) -> u32 {
    #[derive(serde::Deserialize, Default)]
    struct CaptureSettings {
        #[serde(default)]
        history_days: Option<u32>,
    }
    read_json::<CaptureSettings>(&root.join("settings.json"))
        .ok()
        .and_then(|s| s.history_days)
        .unwrap_or(7)
        .clamp(1, 3650)
}

fn grouped(value: &str) -> String {    if value.contains(['e', 'E']) {
        return value.into();
    }
    let (integer, fraction) = value
        .split_once('.')
        .map_or((value, None), |(a, b)| (a, Some(b)));
    let negative = integer.starts_with('-');
    let digits = integer.trim_start_matches('-');
    let mut out = String::new();
    if negative {
        out.push('-');
    }
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if let Some(f) = fraction {
        out.push('.');
        out.push_str(f);
    }
    out
}

fn binding_set(value: &str) -> bool {
    let binding = value.split('·').next().unwrap_or("").trim();
    crate::interactive::hotkey(binding).is_some()
        || ptools_core::capture_keys::parse(binding).is_some()
}

fn row_path(row: &Row) -> Option<String> {
    if let Some(p) = &row.icon_path {
        return Some(p.clone());
    }
    match &row.action {
        Action::Launch(item) => match &item.entry.target {
            Target::Path { path } => Some(path.clone()),
            Target::System { id } => system_command(id)
                .filter(|s| matches!(s.location, SystemLocation::File(_)))
                .and_then(|s| s.resolve().ok()),
            Target::App { app_id } => Some(format!("shell:AppsFolder\\{app_id}")),
            _ => None,
        },
        _ => None,
    }
}

fn row_app_id(row: &Row) -> Option<String> {
    match &row.action {
        Action::Launch(item) => match &item.entry.target {
            Target::App { app_id } => Some(app_id.clone()),
            _ => None,
        },
        _ => None,
    }
}

fn row_icon_kind(row: &Row) -> &'static str {
    match &row.action {
        Action::Refresh => "refresh",
        Action::Plugins | Action::Detail(_) => "plugins",
        Action::Settings | Action::RecordHotkey(_) => "keyboard",
        Action::Update => "download",
        Action::OpenData => "folder",
        Action::OpenLog => "external",
        Action::ResetHistory => "trash",
        Action::Autostart | Action::ToggleUpdateCheck => "settings",
        Action::Exit => "power",
        Action::Launch(item) => match &item.entry.target {
            Target::Plugin { .. } => "plugins",
            Target::System { .. } => "settings",
            Target::Url { .. } => "external",
            _ => "app",
        },
        _ => "app",
    }
}

fn row_display_title(row: &Row) -> &str {
    match &row.action {
        Action::RecordHotkey(HotkeyTarget::Search) => "唤醒搜索框",
        Action::RecordHotkey(HotkeyTarget::Command) => "命令模式唤醒",
        Action::RecordHotkey(HotkeyTarget::Plugin(plugin, action)) if plugin == "capture" => {
            match action.as_str() {
                "capture" => "区域截图",
                "pin" => "贴出剪贴板",
                "history" => "历史与 OCR",
                "custom" => "延时与固定区域截图",
                "quick" => "快速截图并贴图",
                "settings" => "截图插件设置",
                _ => &row.title,
            }
        }
        _ => &row.title,
    }
}

fn hotkey_scope(row: &Row) -> &str {
    match &row.action {
        Action::RecordHotkey(HotkeyTarget::CaptureLocal(_)) => "仅截图画布内 · 文字输入时不触发",
        Action::RecordHotkey(HotkeyTarget::Search) => "全局呼出主搜索框",
        Action::RecordHotkey(HotkeyTarget::Command) => "全局呼出终端命令模式",
        Action::RecordHotkey(HotkeyTarget::Plugin(plugin, action)) if plugin == "capture" => {
            match action.as_str() {
                "capture" => "拖选区域、标注并复制截图",
                "pin" => "将剪贴板图片贴到桌面",
                "history" => "浏览图片历史与检索 OCR 文字",
                "custom" => "设置延时或固定区域截图",
                "quick" => "快速截图并贴到桌面",
                "record" => "开始录屏；录制中再次按下可暂停或继续",
                "settings" => "打开截图与翻译设置",
                _ => "打开对应工具或设置",
            }
        }
        _ => &row.subtitle,
    }
}

fn command(title: &str, subtitle: &str, badge: &str, action: Action) -> Row {
    Row {
        title: title.into(),
        subtitle: subtitle.into(),
        icon_path: None,
        badge: badge.into(),
        version: None,
        description: None,
        action,
    }
}

fn entry_badge(entry: &Entry) -> &'static str {
    match &entry.target {
        Target::System { id } => match system_command(id).map(|c| &c.location) {
            Some(SystemLocation::Uri(uri)) if uri.starts_with("shell:") => "目录",
            Some(SystemLocation::Uri(_)) => "设置",
            _ => "系统",
        },
        _ => "应用",
    }
}

unsafe fn update_row(s: *mut State) -> Row {
    let title = if (*s).update_busy {
        if (*s).repair_required {
            "正在修复…".into()
        } else {
            "正在处理更新…".into()
        }
    } else if let Some(candidate) = &(*s).update_candidate {
        format!("更新到 {}", candidate.version)
    } else if (*s).repair_required {
        "修复程序".into()
    } else {
        "检查更新".into()
    };
    command(
        &title,
        &format!(
            "当前 {} · {}",
            env!("CARGO_PKG_VERSION"),
            (*s).update_message
        ),
        if (*s).update_busy {
            "请稍候"
        } else if (*s).repair_required {
            "修复"
        } else {
            "更新"
        },
        Action::Update,
    )
}

fn build_result_panel(state: &State) -> Option<ResultPanel> {
    if !matches!(state.page, Page::Home) {
        return None;
    }
    match state.input.mode {
        InputMode::Search => None,
        InputMode::Calculator => {
            let expression = state.input.text.trim();
            let (output, copy, error) = if expression.is_empty() {
                ("例如：(18 + 2) * 3 或 sqrt(144)".into(), None, false)
            } else {
                match crate::calculator::evaluate(expression) {
                    Ok(value) => (
                        if state.settings.calculator_grouping {
                            grouped(&value)
                        } else {
                            value.clone()
                        },
                        Some(value),
                        false,
                    ),
                    Err(error) => (error, None, true),
                }
            };
            Some(ResultPanel {
                output,
                copy,
                terminal: false,
                error,
            })
        }
        InputMode::Terminal => {
            let command = state.input.text.trim();
            let mut panel = ResultPanel {
                output: "输入 PowerShell 命令后按 Enter 执行\n例如：Get-Date 或 ipconfig".into(),
                copy: None,
                terminal: true,
                error: false,
            };
            if state.command_running {
                panel.output = if command == state.submitted_command {
                    "命令正在运行，结果将在这里显示…".into()
                } else {
                    "上一条命令仍在运行，完成后可执行这条命令。".into()
                };
            } else if !command.is_empty() && command == state.submitted_command {
                match &state.command_result {
                    Some(Ok(result)) => {
                        panel.error =
                            result.timed_out || result.truncated || result.exit_code != Some(0);
                        panel.output = if result.output.is_empty() {
                            "命令没有输出。".into()
                        } else {
                            result.output.clone()
                        };
                        if result.timed_out {
                            panel.output.push_str("\n\n命令超过 30 秒，已停止运行。");
                        } else if result.truncated {
                            panel.output.push_str("\n\n输出超过 1 MiB，命令已停止运行。");
                        }
                        panel.copy = (!result.output.is_empty()).then(|| result.output.clone());
                    }
                    Some(Err(error)) => {
                        panel.output = error.clone();
                        panel.copy = Some(error.clone());
                        panel.error = true;
                    }
                    None => {}
                }
            }
            Some(panel)
        }
    }
}

unsafe fn selected_row(hwnd: HWND) -> Option<Row> {
    let s = state(hwnd);
    (&(*s).rows).get((*s).selected).cloned()
}

unsafe fn plugin_id(hwnd: HWND) -> Option<String> {
    let s = state(hwnd);
    if let Page::Plugin(id) = &(*s).page {
        return Some(id.clone());
    }
    selected_row(hwnd).and_then(|row| match row.action {
        Action::Detail(id) => Some(id),
        _ => None,
    })
}

unsafe fn request_shell_actions_for_selected(hwnd: HWND) {
    let s = state(hwnd);
    if let Some(row) = selected_row(hwnd)
        && let Some(id) = row_app_id(&row)
        && !(*s).shell_actions.contains_key(&id)
        && (*s).shell_pending.len() < 2
        && (*s).shell_pending.insert(id.clone())
    {
        let tx = (*s).tx.clone();
        let owner = hwnd as usize;
        std::thread::spawn(move || {
            let commands = crate::app_shell::available(&id).unwrap_or_default();
            let _ = tx.send(Event::ShellCommands(id, commands));
            PostMessageW(owner as HWND, WM_WORK, 0, 0);
        });
    }
}

unsafe fn push_state(hwnd: HWND) {
    let s = state(hwnd);
    if !(*s).web_ready {
        return;
    }
    let Some(wv) = &(*s).webview else {
        return;
    };

    let page_name = match &(*s).page {
        Page::Home => "home",
        Page::Menu => "menu",
        Page::Plugins => "plugins",
        Page::Plugin(_) => "plugin",
        Page::Settings => "settings",
        Page::History => "history",
    };
    let mode_name = match (*s).input.mode {
        InputMode::Search => "search",
        InputMode::Calculator => "calculator",
        InputMode::Terminal => "terminal",
    };
    let placeholder = match &(*s).page {
        Page::Home => match (*s).input.mode {
            InputMode::Search if center::preparing(s) => "正在准备应用搜索…  ·  = 计算，> 运行命令",
            InputMode::Search => "Hi, ptools  ·  搜索应用，= 计算，> 运行命令",
            InputMode::Calculator => "输入算式，如 (18 + 2) * 3 或 sqrt(144)",
            InputMode::Terminal => "输入 PowerShell 命令，如 Get-Date",
        },
        Page::Menu => "搜索通用设置与系统操作…",
        Page::Plugins => "搜索插件名称或功能…",
        Page::Plugin(_) => "搜索此插件的动作或快捷键…",
        Page::Settings => "搜索全局或插件快捷键…",
        Page::History => "搜索历史时间、来源或 OCR 文字…",
    };
    let pill = match &(*s).page {
        Page::Home => match (*s).input.mode {
            InputMode::Search => json!(null),
            InputMode::Calculator => json!({ "icon": "calc", "label": "计算" }),
            InputMode::Terminal => json!({ "icon": "terminal", "label": "终端" }),
        },
        Page::Menu => json!({ "icon": "settings", "label": "通用设置" }),
        Page::Plugins => json!({ "icon": "plugins", "label": "插件中心" }),
        Page::Settings => json!({ "icon": "keyboard", "label": "快捷键" }),
        Page::Plugin(id) => {
            let name = load_plugin(&(*s).paths.plugins.join(id))
                .map(|p| p.manifest.name)
                .unwrap_or_else(|_| id.clone());
            json!({ "icon": "keyboard", "label": name })
        }
        Page::History => json!({ "icon": "history", "label": "图片历史" }),
    };
    let page_title = match &(*s).page {
        Page::Plugin(id) => {
            let name = load_plugin(&(*s).paths.plugins.join(id))
                .map(|p| p.manifest.name)
                .unwrap_or_else(|_| id.clone());
            format!("{name} · 快捷键")
        }
        Page::Settings => "快捷键设置".into(),
        Page::Plugins => "已安装插件".into(),
        Page::Menu => "通用设置与系统".into(),
        Page::Home => String::new(),
        Page::History => "图片历史".into(),
    };

    let rows_json: Vec<serde_json::Value> = (&(*s).rows)
        .iter()
        .map(|row| {
            let p = row_path(row);
            let icon_url = p
                .as_ref()
                .map(|path| icons::icon_url(path));
            let is_recordable = matches!(row.action, Action::RecordHotkey(_));
            let is_local = matches!(row.action, Action::RecordHotkey(HotkeyTarget::CaptureLocal(_)));
            let is_plugin_link = matches!(row.action, Action::Detail(_));
            let binding = if is_recordable {
                row.subtitle.split('·').next().unwrap_or("").trim()
            } else {
                ""
            };
            let bound = is_recordable && binding_set(binding);
            let badge_text = if is_recordable {
                if bound { binding.to_string() } else { "未绑定".into() }
            } else if is_plugin_link {
                "管理 ›".into()
            } else {
                row.badge.clone()
            };
            let can_clear = matches!(
                &row.action,
                Action::RecordHotkey(t) if !matches!(t, HotkeyTarget::Search)
            ) && bound;
            let plugin_id_str = match &row.action {
                Action::Detail(id) => Some(id.clone()),
                _ => None,
            };
            let enabled = plugin_id_str
                .as_ref()
                .map(|id| !(*s).settings.disabled_plugins.contains(id))
                .unwrap_or(true);
            let has_toggle = matches!(row.action, Action::ToggleUpdateCheck | Action::Autostart);
            let toggle_on = match row.action {
                Action::ToggleUpdateCheck => (*s).settings.auto_update_check,
                Action::Autostart => autostart_enabled(&(*s).paths),
                _ => false,
            };
            json!({
                "title": row_display_title(row),
                "subtitle": row.subtitle,
                "path": p,
                "iconUrl": icon_url,
                "iconKind": row_icon_kind(row),
                "badge": row.badge,
                "danger": matches!(row.action, Action::Exit),
                "pluginId": plugin_id_str,
                "version": row.version,
                "description": row.description,
                "enabled": enabled,
                "hasToggle": has_toggle,
                "toggleOn": toggle_on,
                "isRecordable": is_recordable,
                "isLocal": is_local,
                "isPluginLink": is_plugin_link,
                "binding": binding,
                "bound": bound,
                "badgeText": badge_text,
                "canClear": can_clear,
                "scopeDesc": hotkey_scope(row),
            })
        })
        .collect();

    let calc_json = if let Some(panel) = (*s).panel.as_ref().filter(|p| !p.terminal) {
        let mut conversions = vec![];
        if let Some(raw) = &panel.copy
            && let Ok(n) = raw.parse::<i64>()
        {
            conversions.push(format!("HEX {n:#X}"));
            conversions.push(format!("BIN {n:b}"));
            conversions.push(format!("{:.2} KiB", n as f64 / 1024.0));
        }
        let expr_line = if (*s).input.text.trim().is_empty() {
            "输入算式开始实时计算 · 支持括号与常用数学函数".into()
        } else if let Some(v) = &panel.copy {
            format!(
                "{} = {}",
                (*s).input
                    .text
                    .replace('*', " × ")
                    .replace('/', " ÷ ")
                    .replace('+', " + "),
                v
            )
        } else {
            (*s).input.text.clone()
        };
        let history: Vec<serde_json::Value> = (*s)
            .settings
            .calculator_history
            .iter()
            .map(|expr| {
                let val = crate::calculator::evaluate(expr).unwrap_or_default();
                json!({ "expr": expr, "value": val })
            })
            .collect();
        json!({
            "output": panel.output,
            "hasValue": panel.copy.is_some(),
            "error": panel.error,
            "copied": (*s).copied,
            "grouping": (*s).settings.calculator_grouping,
            "expressionLine": expr_line,
            "conversions": conversions,
            "history": history,
            "historySelection": (*s).history_selection,
        })
    } else {
        json!(null)
    };

    let term_json = if let Some(panel) = (*s).panel.as_ref().filter(|p| p.terminal) {
        let exit = (*s)
            .command_result
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .and_then(|r| r.exit_code);
        let badge = if (*s).command_running {
            "正在执行".into()
        } else if let Some(code) = exit {
            format!("退出码 {code}")
        } else {
            "等待执行".into()
        };
        let meta = (*s)
            .command_result
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .map(|r| format!("耗时 {} ms · Windows PowerShell", r.elapsed.as_millis()))
            .unwrap_or_else(|| "Windows PowerShell · 按 Enter 执行".into());
        json!({
            "output": panel.output,
            "error": panel.error,
            "running": (*s).command_running,
            "hasResult": exit.is_some(),
            "badge": badge,
            "meta": meta,
            "cwd": (*s).command_directory.display().to_string(),
            "canRun": !(*s).command_running && !(*s).input.text.trim().is_empty(),
            "canCopy": panel.copy.is_some(),
        })
    } else {
        json!(null)
    };

    let history_json = if matches!((*s).page, Page::History) {
        let h = &(*s).history;
        let root = (*s).paths.root.join("plugin-data").join("capture");
        let store = history::History::new(&root, capture_history_days(&root)).ok();
        let query = h.query.to_lowercase();
        let items: Vec<serde_json::Value> = h
            .items
            .iter()
            .filter(|item| {
                query.is_empty()
                    || format!(
                        "{} {} {} {} {}",
                        history::local_time(item.created),
                        item.source,
                        item.created,
                        history::relative_age(item.created),
                        h.texts.get(&item.id).map_or("", String::as_str)
                    )
                    .to_lowercase()
                    .contains(&query)
            })
            .map(|item| {
                json!({
                    "id": item.id,
                    "source": item.source,
                    "width": item.width,
                    "height": item.height,
                    "time": history::local_time(item.created).split_whitespace().last().unwrap_or("").to_string(),
                    "age": history::relative_age(item.created),
                })
            })
            .collect();
        let active = h.active_id.as_deref().and_then(|id| {
            h.items.iter().find(|i| i.id == id).cloned()
        });
        let ocr_text = match h.active_id.as_deref() {
            None => "没有选中图片".into(),
            Some(id) => match h.texts.get(id) {
                Some(text) if text.trim().is_empty() => {
                    "未识别到文字，仍可复制或保存图片。".into()
                }
                Some(text) => text.clone(),
                None if h.ocr_pending.as_deref() == Some(id) => "正在离线识别文字…".into(),
                None => "正在离线识别文字…".into(),
            },
        };
        let can_replay = h.selected_ids.len() == 1
            && active
                .as_ref()
                .is_some_and(|i| store.as_ref().is_some_and(|s| s.has_replay(&i.id)));
        let can_copy_ocr = h
            .active_id
            .as_deref()
            .and_then(|id| h.texts.get(id))
            .is_some_and(|t| !t.trim().is_empty());
        json!({
            "items": items,
            "totalCount": h.items.len(),
            "query": h.query,
            "selectedIds": h.selected_ids,
            "activeId": h.active_id,
            "ocrText": ocr_text,
            "canCopyOcr": can_copy_ocr,
            "canReplay": can_replay,
            "status": h.status,
        })
    } else {
        json!(null)
    };

    wv.send(&json!({
        "kind": "state",
        "version": env!("CARGO_PKG_VERSION"),
        "page": page_name,
        "pageTitle": page_title,
        "mode": mode_name,
        "query": (*s).input.text,
        "placeholder": placeholder,
        "pill": pill,
        "rows": rows_json,
        "selected": (*s).selected,
        "status": (*s).status,
        "busy": (*s).busy,
        "center":center::view(s),
        "recording": (*s).recording.is_some(),
        "calc": calc_json,
        "terminal": term_json,
        "history": history_json,
    }));
}

unsafe fn rebuild(hwnd: HWND) {
    let s = state(hwnd);
    let hotkey_selection = if (*s).page.hotkey_settings() {
        selected_row(hwnd).and_then(|row| match row.action {
            Action::RecordHotkey(target) => Some(target),
            _ => None,
        })
    } else {
        None
    };
    let plugin_selection = if matches!((*s).page, Page::Plugins) {
        selected_row(hwnd).and_then(|row| match row.action {
            Action::Detail(id) => Some(id),
            _ => None,
        })
    } else {
        None
    };

    (*s).panel = build_result_panel(&*s);
    if (*s).panel.is_some() {
        (*s).rows.clear();
        (*s).selected = 0;
        layout(hwnd);
        push_state(hwnd);
        return;
    }

    let query = (*s).input.text.trim().to_lowercase();
    let mut rows = Vec::new();
    match (*s).page.clone() {
        Page::History => {
            // The gallery reads the capture plugin's manifest directly; OCR text is
            // filled asynchronously by the capture plugin and polled on TIMER_HISTORY.
            let root = (*s).paths.root.join("plugin-data").join("capture");
            let days = capture_history_days(&root);
            match history::History::new(&root, days).and_then(|h| h.list()) {
                Ok(items) => (*s).history.items = items,
                Err(e) => {
                    (*s).history.items.clear();
                    (*s).status = format!("读取图片历史失败：{e}");
                }
            }
            (*s).history.query = query.clone();
            if let Some(texts) =
                read_json::<BTreeMap<String, String>>(&root.join("history-ocr.json")).ok()
            {
                (*s).history.texts = texts;
            }
            (*s).rows = rows;
            (*s).selected = 0;
            layout(hwnd);
            push_state(hwnd);
            return;
        }
        Page::Home => {
            if !query.is_empty() {
                for i in search(&(*s).index, &query, &(*s).settings, 50) {
                    let hit = (&(*s).index)[i].clone();
                    rows.push(Row {
                        title: hit.entry.title.clone(),
                        subtitle: hit.entry.subtitle.clone(),
                        icon_path: None,
                        badge: entry_badge(&hit.entry).into(),
                        version: None,
                        description: None,
                        action: Action::Launch(Box::new(hit)),
                    });
                }
            } else {
                for i in search(&(*s).index, "", &(*s).settings, 50) {
                    let hit = (&(*s).index)[i].clone();
                    if (*s).settings.usage.contains_key(&hit.key) {
                        rows.push(Row {
                            title: hit.entry.title.clone(),
                            subtitle: "常用应用".into(),
                            icon_path: None,
                            badge: entry_badge(&hit.entry).into(),
                            version: None,
                            description: None,
                            action: Action::Launch(Box::new(hit)),
                        });
                    }
                    if rows.len() >= GRID_COLS {
                        break;
                    }
                }
            }
            for (keywords, row) in [
                ("更新 update gengxin gx 修复 repair xiufu xf", update_row(s)),
                (
                    "插件中心 插件管理 plugins chajian cj",
                    command("插件中心", "发现、安装和管理插件", "管理", Action::Plugins),
                ),
                (
                    "设置 settings shezhi sz 快捷键 hotkey",
                    command("设置", "快捷键、开机启动和数据目录", "设置", Action::Settings),
                ),
                (
                    "刷新 refresh shuaxin sx",
                    command(
                        "重新扫描应用索引",
                        "重新扫描应用、系统工具和文件夹，更新搜索结果",
                        "刷新",
                        Action::Refresh,
                    ),
                ),
                (
                    "退出 quit exit tuichu tc",
                    command("退出 ptools", "结束程序并释放全局快捷键", "退出", Action::Exit),
                ),
            ] {
                if !query.is_empty()
                    && (keywords.split_whitespace().any(|x| x.starts_with(&query))
                        || row.title.contains(&query))
                {
                    rows.insert(0, row);
                }
            }
            if query.is_empty() && (*s).update_candidate.is_some() {
                rows.insert(0, update_row(s));
            }
        }
        Page::Menu => {
            for row in [
                update_row(s),
                command(
                    "自动检查更新",
                    if (*s).settings.auto_update_check {
                        "启动后及每 24 小时检查，主程序更新需确认，官方插件按各自设置更新"
                    } else {
                        "已关闭 · 仅手动检查更新"
                    },
                    if (*s).settings.auto_update_check {
                        "开启"
                    } else {
                        "关闭"
                    },
                    Action::ToggleUpdateCheck,
                ),
                command(
                    "开机自启动",
                    if autostart_enabled(&(*s).paths) {
                        "已开启 · 仅当前用户，无需管理员权限"
                    } else {
                        "已关闭 · 登录 Windows 时不自动启动"
                    },
                    if autostart_enabled(&(*s).paths) { "开启" } else { "关闭" },
                    Action::Autostart,
                ),
                command(
                    "重新扫描应用索引",
                    "应用变更后重新扫描本地应用、系统工具与快捷方式（Ctrl+R）",
                    "Ctrl+R",
                    Action::Refresh,
                ),
                command(
                    "打开数据目录",
                    &format!(
                        "{} · {}",
                        if (*s).paths.portable {
                            "便携模式"
                        } else {
                            "用户模式"
                        },
                        (*s).paths.root.display()
                    ),
                    "打开",
                    Action::OpenData,
                ),
                command(
                    "查看刷新日志",
                    "查看最近一次应用索引刷新中的警告与错误",
                    "查看",
                    Action::OpenLog,
                ),
                command(
                    "清空使用记录",
                    "重置最近使用网格与使用频率排序",
                    "清空",
                    Action::ResetHistory,
                ),
                command("退出 ptools", "结束程序并释放全局快捷键", "退出", Action::Exit),
            ] {
                if query.is_empty()
                    || format!("{} {}", row.title, row.subtitle)
                        .to_lowercase()
                        .contains(&query)
                {
                    rows.push(row);
                }
            }
        }
        Page::Plugins => {
            let (plugins, errors) = discover_plugins(&(*s).paths.plugins);
            for plugin in plugins {
                let id = plugin.manifest.id.clone();
                let enabled = !(*s).settings.disabled_plugins.contains(&id);
                let count = (*s).cache.plugins.get(&id).map_or(0, Vec::len);
                let mut row = command(
                    &plugin.manifest.name,
                    &format!("{} · {} 个搜索入口", if enabled { "已启用" } else { "已停用" }, count),
                    "插件",
                    Action::Detail(id),
                );
                row.version = Some(plugin.manifest.version.clone());
                row.description = Some(plugin.manifest.description.clone());
                if matches!(
                    plugin.manifest.runtime,
                    Runtime::Executable | Runtime::Interactive
                ) {
                    row.icon_path = plugin.manifest.executable.as_ref().map(|executable| {
                        plugin
                            .directory
                            .join(executable)
                            .to_string_lossy()
                            .into_owned()
                    });
                }
                if query.is_empty()
                    || format!("{} {} {}", row.title, row.subtitle, plugin.manifest.description)
                        .to_lowercase()
                        .contains(&query)
                {
                    rows.push(row);
                }
            }
            if !errors.is_empty() {
                (*s).status = format!("{} 个插件无效；打开数据目录检查清单", errors.len());
            }
        }
        Page::Plugin(id) => {
            if let Ok(plugin) = load_plugin(&(*s).paths.plugins.join(&id)) {
                for action in plugin.manifest.actions.into_iter().filter(|a| !action_is_internal(&a.id)) {
                    let key = format!("{id}:{}", action.id);
                    let current = (*s)
                        .settings
                        .plugin_hotkeys
                        .get(&key)
                        .cloned()
                        .or(action.hotkey)
                        .unwrap_or_default();
                    let searchable = format!(
                        "{} {} {} {}",
                        action.title,
                        action.id,
                        action.keywords.join(" "),
                        current
                    )
                    .to_lowercase();
                    let chord = current.to_lowercase().replace([' ', '+'], "");
                    let needle = query.replace([' ', '+'], "");
                    if !query.is_empty()
                        && !searchable.contains(&query)
                        && (needle.is_empty() || !chord.contains(&needle))
                    {
                        continue;
                    }
                    rows.push(command(
                        &action.title,
                        if current.is_empty() { "未绑定" } else { &current },
                        "热键",
                        Action::RecordHotkey(HotkeyTarget::Plugin(id.clone(), action.id)),
                    ));
                }
                if id == "capture" {
                    for (key, title, default) in ptools_core::capture_keys::DEFINITIONS {
                        let current = (*s)
                            .settings
                            .plugin_hotkeys
                            .get(&format!("capture:{key}"))
                            .map(String::as_str)
                            .unwrap_or(default);
                        let subtitle = if current.is_empty() { "未绑定" } else { current };
                        if query.is_empty()
                            || format!("{title} 截图内 {subtitle}")
                                .to_lowercase()
                                .contains(&query)
                        {
                            rows.push(command(
                                title,
                                subtitle,
                                "截图内",
                                Action::RecordHotkey(HotkeyTarget::CaptureLocal(key.into())),
                            ));
                        }
                    }
                }
            }
        }
        Page::Settings => {
            rows.push(command(
                "唤醒搜索框",
                &(*s).settings.hotkey,
                "热键",
                Action::RecordHotkey(HotkeyTarget::Search),
            ));
            rows.push(command(
                "命令模式唤醒",
                if (&(*s).settings.command_hotkey).is_empty() {
                    "未绑定"
                } else {
                    &(*s).settings.command_hotkey
                },
                "热键",
                Action::RecordHotkey(HotkeyTarget::Command),
            ));
            let (plugins, _) = discover_plugins(&(*s).paths.plugins);
            for plugin in plugins {
                rows.push(command(
                    &format!("{} · 快捷键", plugin.manifest.name),
                    "单独管理此插件的工具快捷键",
                    "热键",
                    Action::Detail(plugin.manifest.id),
                ));
            }
            for hotkey in ["Alt+Space", "Ctrl+Alt+Space", "Ctrl+Space"] {
                let current = (*s).settings.hotkey == hotkey;
                rows.push(command(
                    &format!("预设热键：{hotkey}"),
                    if current {
                        if (*s).hotkey_ok {
                            "当前唤醒快捷键"
                        } else {
                            "当前快捷键注册失败，请选择其他组合"
                        }
                    } else {
                        "按回车快速切换；冲突时保留原设置"
                    },
                    if current { "当前" } else { "切换" },
                    Action::SetHotkey(hotkey.into()),
                ));
            }
        }
    }

    if (*s).page.hotkey_settings() {
        rows.retain(|row| {
            query.is_empty()
                || format!("{} {} {}", row_display_title(row), row.title, row.subtitle)
                    .to_lowercase()
                    .contains(&query)
        });
        rows.sort_by_key(|row| !matches!(row.action, Action::RecordHotkey(_)));
    }

    (*s).rows = rows;
    (*s).selected = if (*s).rows.is_empty() {
        0
    } else {
        plugin_selection
            .and_then(|id| {
                (&(*s).rows)
                    .iter()
                    .position(|r| matches!(&r.action, Action::Detail(found) if found == &id))
            })
            .or_else(|| {
                hotkey_selection.and_then(|target| {
                    (&(*s).rows)
                        .iter()
                        .position(|r| matches!(&r.action, Action::RecordHotkey(f) if *f == target))
                })
            })
            .unwrap_or_else(|| (*s).selected.min((*s).rows.len() - 1))
    };

    request_shell_actions_for_selected(hwnd);
    layout(hwnd);
    push_state(hwnd);
}

unsafe fn navigate(hwnd: HWND, page: Page) {
    let s = state(hwnd);
    cancel_recording(hwnd);
    (*s).page = page;
    (*s).input.reset();
    (*s).selected = 0;
    if matches!((*s).page, Page::History) {
        // Poll OCR results and manifest changes while the embedded panel is visible.
        SetTimer(hwnd, TIMER_HISTORY, 400, None);
        (*s).history.status = "双击或 Enter 贴图 · Ctrl+C 复制图片 · Esc 返回".into();
    } else {
        KillTimer(hwnd, TIMER_HISTORY);
        (*s).history.ocr_pending = None;
    }
    rebuild(hwnd);
    if matches!((*s).page, Page::History) && (*s).history.active_id.is_none() {
        // Auto-select the newest capture so the preview and OCR start immediately.
        if let Some(first) = (*s).history.items.first().map(|i| i.id.clone()) {
            (*s).history.selected_ids = vec![first.clone()];
            (*s).history.active_id = Some(first);
            history_request_ocr(hwnd);
            push_state(hwnd);
        }
    }
}

/// Ids that survive the current history query filter, in gallery order.
unsafe fn history_visible_ids(s: *mut State) -> Vec<String> {
    let h = &(*s).history;
    let query = h.query.to_lowercase();
    h.items
        .iter()
        .filter(|item| {
            query.is_empty()
                || format!(
                    "{} {} {} {} {}",
                    history::local_time(item.created),
                    item.source,
                    item.created,
                    history::relative_age(item.created),
                    h.texts.get(&item.id).map_or("", String::as_str)
                )
                .to_lowercase()
                .contains(&query)
        })
        .map(|item| item.id.clone())
        .collect()
}

/// Ask the capture plugin to OCR the active image if it has no cached text yet.
unsafe fn history_request_ocr(hwnd: HWND) {
    let s = state(hwnd);
    let Some(id) = (*s).history.active_id.clone() else {
        return;
    };
    if (*s).history.texts.contains_key(&id) || (*s).history.ocr_pending.as_deref() == Some(&id) {
        return;
    }
    (*s).history.ocr_pending = Some(id.clone());
    (*s).history.status = "正在离线识别文字，可继续操作".into();
    if let Err(e) =
        (*s)
            .sessions
            .invoke_item(&(*s).paths, &(*s).settings, "capture", "history_ocr", &id)
    {
        (*s).history.ocr_pending = None;
        (*s).history.status = format!("文字识别不可用：{e}");
    }
}

/// Poll the OCR cache written by the capture plugin and refresh the panel when it lands.
unsafe fn history_poll(hwnd: HWND) {
    let s = state(hwnd);
    if !matches!((*s).page, Page::History) || IsWindowVisible(hwnd) == 0 {
        return;
    }
    let root = (*s).paths.root.join("plugin-data").join("capture");
    if let Ok(texts) = read_json::<BTreeMap<String, String>>(&root.join("history-ocr.json"))
        && texts != (*s).history.texts
    {
        (*s).history.texts = texts;
        let pending = (*s).history.ocr_pending.take();
        if pending.is_some() {
            (*s).history.status = "双击或 Enter 贴图 · Ctrl+C 复制图片 · Esc 返回".into();
        }
        // A query may now match more items once OCR text exists.
        rebuild(hwnd);
        return;
    }
    // The manifest may have gained new captures while the panel was open.
    let days = capture_history_days(&root);
    if let Ok(items) = history::History::new(&root, days).and_then(|h| h.list())
        && items.len() != (*s).history.items.len()
    {
        rebuild(hwnd);
    }
}

unsafe fn history_action(hwnd: HWND, op: &str) -> Result<()> {
    let s = state(hwnd);
    let root = (*s).paths.root.join("plugin-data").join("capture");
    let days = capture_history_days(&root);
    let store = history::History::new(&root, days)?;
    let active = (*s)
        .history
        .active_id
        .clone()
        .and_then(|id| (*s).history.items.iter().find(|i| i.id == id).cloned());
    match op {
        "pin" => {
            let item = active.clone().ok_or("请先选择一张图片")?;
            (*s).sessions.invoke_item(&(*s).paths, &(*s).settings, "capture", "pin", &item.id)?;
            (*s).history.status = "已贴到桌面".into();
        }
        "replay" => {
            let item = active.clone().ok_or("请先选择一张图片")?;
            if !store.has_replay(&item.id) {
                return Err("此记录没有整屏快照，无法回溯".into());
            }
            (*s).sessions.invoke_item(&(*s).paths, &(*s).settings, "capture", "capture", &item.id)?;
            (*s).history.status = "已打开整屏快照".into();
        }
        "copyImage" => {
            let item = active.clone().ok_or("请先选择一张图片")?;
            (*s).sessions.invoke_item(&(*s).paths, &(*s).settings, "capture", "history_copy", &item.id)?;
            (*s).history.status = "已复制原图".into();
        }
        "copyOcr" => {
            let id = active.as_ref().map(|i| i.id.clone()).ok_or("请先选择一张图片")?;
            let text = (*s)
                .history
                .texts
                .get(&id)
                .filter(|t| !t.trim().is_empty())
                .ok_or("这张图片还没有可复制的识别文字")?;
            if copy_text_to_clipboard(hwnd, text) {
                (*s).history.status = "已复制识别文字".into();
            }
        }
        "saveImage" => {
            let item = active.clone().ok_or("请先选择一张图片")?;
            (*s).sessions.invoke_item(&(*s).paths, &(*s).settings, "capture", "history_save", &item.id)?;
            (*s).history.status = "已另存为图片".into();
        }
        "removeSelected" => {
            let ids = (*s).history.selected_ids.clone();
            if ids.is_empty() {
                return Ok(());
            }
            if !alert(
                hwnd,
                &format!(
                    "从历史中删除选中的 {} 张图片？当前桌面贴图不受影响。",
                    ids.len()
                ),
                true,
            ) {
                return Ok(());
            }
            (*s).sessions.invoke_items(&(*s).paths, &(*s).settings, "capture", "history_remove", &ids)?;
            (*s).history.selected_ids.clear();
            (*s).history.active_id = None;
            (*s).history.status = format!("已删除 {} 张图片", ids.len());
            rebuild(hwnd);
        }
        "clearAll" => {
            if (*s).history.items.is_empty() {
                return Ok(());
            }
            if !alert(hwnd, "删除全部图片历史？当前桌面贴图不受影响。", true) {
                return Ok(());
            }
            let ids: Vec<String> = (*s).history.items.iter().map(|i| i.id.clone()).collect();
            (*s).sessions.invoke_items(&(*s).paths, &(*s).settings, "capture", "history_remove", &ids)?;
            (*s).history.selected_ids.clear();
            (*s).history.active_id = None;
            (*s).history.status = "已清空图片历史".into();
            rebuild(hwnd);
        }
        _ => {}
    }
    Ok(())
}

unsafe fn leave_input_mode(hwnd: HWND) -> bool {
    let s = state(hwnd);
    if !(*s).input.leave_mode() {
        return false;
    }
    (*s).copied = false;
    (*s).selected = 0;
    rebuild(hwnd);
    true
}

unsafe fn toggle_menu(hwnd: HWND) {
    let s = state(hwnd);
    cancel_recording(hwnd);
    if matches!((*s).page, Page::Home) {
        (*s).saved = Some(((*s).page.clone(), (*s).input.clone()));
        navigate(hwnd, Page::Menu);
    } else if let Some((page, input)) = (*s).saved.take() {
        (*s).page = page;
        (*s).input = input;
        rebuild(hwnd);
    } else {
        navigate(hwnd, Page::Home);
    }
}

unsafe fn save_settings(hwnd: HWND) -> bool {
    let s = state(hwnd);
    match write_json(&(*s).paths.settings(), &(*s).settings) {
        Ok(()) => true,
        Err(e) => {
            alert(hwnd, &e, false);
            false
        }
    }
}

unsafe fn alert(hwnd: HWND, text: &str, confirm: bool) -> bool {
    let s = state(hwnd);
    (*s).dialog = true;
    let result = MessageBoxW(
        hwnd,
        wide(text).as_ptr(),
        wide("ptools").as_ptr(),
        if confirm {
            MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2
        } else {
            MB_OK | MB_ICONINFORMATION
        },
    );
    (*s).dialog = false;
    if let Some(wv) = &(*s).webview {
        wv.focus();
    }
    result == IDYES
}

unsafe fn shell_open(hwnd: HWND, target: &str) -> bool {
    let result = ShellExecuteW(
        hwnd,
        wide("open").as_ptr(),
        wide(target).as_ptr(),
        null(),
        null(),
        SW_SHOWNORMAL,
    );
    if (result as isize) <= 32 {
        alert(
            hwnd,
            &format!(
                "无法打开目标（错误 {}）。目标可能不可用或已被移除，请刷新索引。",
                result as isize
            ),
            false,
        );
        false
    } else {
        true
    }
}

unsafe fn run_shell(hwnd: HWND, verb: &str, file: &str, args: &str) {
    let s = state(hwnd);
    (*s).dialog = true;
    let result = ShellExecuteW(
        hwnd,
        wide(verb).as_ptr(),
        wide(file).as_ptr(),
        if args.is_empty() {
            null()
        } else {
            wide(args).as_ptr()
        },
        wide(&(*s).command_directory.to_string_lossy()).as_ptr(),
        SW_SHOWNORMAL,
    );
    (*s).dialog = false;
    if result as isize <= 32 {
        alert(hwnd, "操作未完成，可能被取消或目标不可用。", false);
    }
}

unsafe fn copy_text_to_clipboard(hwnd: HWND, text: &str) -> bool {
    let value = wide(text);
    let memory = GlobalAlloc(GMEM_MOVEABLE, value.len() * size_of::<u16>());
    if memory.is_null() {
        return false;
    }
    let buffer = GlobalLock(memory);
    if buffer.is_null() {
        GlobalFree(memory);
        return false;
    }
    std::ptr::copy_nonoverlapping(value.as_ptr(), buffer.cast(), value.len());
    GlobalUnlock(memory);
    if OpenClipboard(hwnd) == 0 {
        GlobalFree(memory);
        return false;
    }
    let copied = EmptyClipboard() != 0 && !SetClipboardData(13, memory).is_null();
    CloseClipboard();
    if !copied {
        GlobalFree(memory);
    }
    copied
}

unsafe fn remember_calculation(hwnd: HWND) {
    let s = state(hwnd);
    if (*s).input.mode == InputMode::Calculator
        && (*s).panel.as_ref().is_some_and(|p| p.copy.is_some())
    {
        let expression = (*s).input.text.trim().to_owned();
        (*s).settings.calculator_history.retain(|x| x != &expression);
        (*s).settings.calculator_history.insert(0, expression);
        (*s).settings.calculator_history.truncate(30);
        save_settings(hwnd);
    }
}

unsafe fn copy_result(hwnd: HWND) {
    let s = state(hwnd);
    let Some(text) = (*s).panel.as_ref().and_then(|p| p.copy.clone()) else {
        return;
    };
    remember_calculation(hwnd);
    if copy_text_to_clipboard(hwnd, &text) {
        (*s).copied = true;
        push_state(hwnd);
    }
}

unsafe fn start_command(hwnd: HWND) {
    let s = state(hwnd);
    if (*s).command_running || (*s).input.mode != InputMode::Terminal {
        return;
    }
    let command = (*s).input.text.trim();
    if command.is_empty() {
        return;
    }
    let command = command.to_owned();
    (*s).submitted_command = command.clone();
    (*s).command_result = None;
    (*s).command_running = true;
    (*s).copied = false;
    (*s).command_id = (*s).command_id.wrapping_add(1);
    let request = (*s).command_id;
    let directory = (*s).command_directory.clone();
    let tx = (*s).tx.clone();
    let window = hwnd as usize;
    std::thread::spawn(move || {
        let result = crate::command::run(&command, &directory);
        let _ = tx.send(Event::CommandFinished(request, result));
        PostMessageW(window as HWND, WM_WORK, 0, 0);
    });
    rebuild(hwnd);
}

unsafe fn command_terminal(hwnd: HWND, admin: bool) {
    let s = state(hwnd);
    let text = (*s).input.text.clone();
    let args = format!(
        "-NoProfile -NoExit -EncodedCommand {}",
        crate::command::encode_text(&text)
    );
    let system = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    run_shell(
        hwnd,
        if admin { "runas" } else { "open" },
        &format!("{system}\\System32\\WindowsPowerShell\\v1.0\\powershell.exe"),
        &args,
    );
}

unsafe fn execute(hwnd: HWND) {
    let s = state(hwnd);
    if (*s).panel.is_some() {
        match (*s).input.mode {
            InputMode::Calculator => copy_result(hwnd),
            InputMode::Terminal => start_command(hwnd),
            InputMode::Search => {}
        }
        return;
    }
    let Some(row) = selected_row(hwnd) else {
        return;
    };
    act(hwnd, row.action);
}

unsafe fn app_command(hwnd: HWND, kind: crate::app_shell::Kind) {
    let s = state(hwnd);
    let Some(row) = selected_row(hwnd) else { return };
    let Some(id) = row_app_id(&row) else { return };
    if kind == crate::app_shell::Kind::Uninstall
        && !alert(
            hwnd,
            &format!(
                "卸载应用“{}”？\n\n确认后将交给 Windows 的卸载流程。",
                row.title
            ),
            true,
        )
    {
        return;
    }
    let tx = (*s).tx.clone();
    let owner = hwnd as usize;
    std::thread::spawn(move || {
        let result = crate::app_shell::invoke(&id, kind, owner);
        let _ = tx.send(Event::ShellInvoked(result));
        PostMessageW(owner as HWND, WM_WORK, 0, 0);
    });
}

unsafe fn send_context_menu(hwnd: HWND, x: i32, y: i32) {
    let s = state(hwnd);
    let Some(row) = selected_row(hwnd) else {
        return;
    };
    if !matches!(row.action, Action::Launch(_)) {
        return;
    }
    if let Some(id) = row_app_id(&row)
        && !(*s).shell_actions.contains_key(&id)
    {
        request_shell_actions_for_selected(hwnd);
        (*s).pending_ctx_menu = Some((id, x, y, (*s).input.text.clone()));
        return;
    }
    (*s).pending_ctx_menu = None;
    let mut items = vec![json!({
        "op": "execute", "label": "启动应用", "icon": "play", "shortcut": "Enter", "danger": false
    })];
    if row_path(&row).is_some() {
        items.push(json!({
            "op": "admin", "label": "以管理员身份运行", "icon": "shield", "shortcut": "Ctrl+Enter", "danger": false
        }));
        items.push(json!({
            "op": "location", "label": "打开文件所在位置", "icon": "folder", "shortcut": "Ctrl+O", "danger": false
        }));
        items.push(json!({
            "op": "copyPath", "label": "复制完整路径", "icon": "copy", "shortcut": "Ctrl+Shift+C", "danger": false
        }));
    } else if let Some(id) = row_app_id(&row)
        && let Some(cmds) = (*s).shell_actions.get(&id)
    {
        for kind in cmds {
            match kind {
                crate::app_shell::Kind::Admin => items.push(json!({
                    "op": "admin", "label": "以管理员身份运行", "icon": "shield", "shortcut": "Ctrl+Enter", "danger": false
                })),
                crate::app_shell::Kind::Settings => items.push(json!({
                    "op": "settings", "label": "应用设置", "icon": "settings", "shortcut": "", "danger": false
                })),
                crate::app_shell::Kind::Uninstall => items.push(json!({
                    "op": "uninstall", "label": "卸载应用…", "icon": "trash", "shortcut": "", "danger": true
                })),
            }
        }
    }
    if let Some(wv) = &(*s).webview {
        wv.send(&json!({
            "kind": "contextMenu",
            "x": x,
            "y": y,
            "items": items,
        }));
    }
}

unsafe fn start_record(hwnd: HWND, target: HotkeyTarget) {
    let s = state(hwnd);
    RECORD_LOCAL.store(matches!(target, HotkeyTarget::CaptureLocal(_)), Ordering::Relaxed);
    (*s).recording = Some(target);
    let mut mods = 0;
    for (vk, bit) in [
        (VK_CONTROL, MOD_CONTROL),
        (VK_MENU, MOD_ALT),
        (VK_SHIFT, MOD_SHIFT),
        (VK_LWIN, MOD_WIN),
        (VK_RWIN, MOD_WIN),
    ] {
        if GetAsyncKeyState(vk as i32) < 0 {
            mods |= bit;
        }
    }
    RECORD_MODIFIERS.store(mods, Ordering::Relaxed);
    RECORD_WINDOW.store(hwnd as usize, Ordering::Relaxed);
    (*s).record_hook = SetWindowsHookExW(
        WH_KEYBOARD_LL,
        Some(record_hook),
        GetModuleHandleW(null()),
        0,
    );
    if (*s).record_hook.is_null() {
        RECORD_WINDOW.store(0, Ordering::Relaxed);
        (*s).recording = None;
        alert(hwnd, "无法开始设置快捷键，请稍后重试。", false);
    }
    push_state(hwnd);
}

unsafe fn cancel_recording(hwnd: HWND) {
    let s = state(hwnd);
    RECORD_WINDOW.store(0, Ordering::Relaxed);
    RECORD_LOCAL.store(false, Ordering::Relaxed);
    if !(*s).record_hook.is_null() {
        UnhookWindowsHookEx((*s).record_hook);
        (*s).record_hook = null_mut();
    }
    (*s).recording = None;
}

unsafe fn save_hotkey(hwnd: HWND, target: HotkeyTarget, name: String) {
    cancel_recording(hwnd);
    let s = state(hwnd);
    if !matches!(target, HotkeyTarget::CaptureLocal(_))
        && crate::interactive::hotkey(&name).is_some_and(|(_, key)| key == 0x7b)
    {
        alert(
            hwnd,
            "F12 是 Windows 为调试器保留的按键，不能设为全局快捷键；保留原设置。",
            false,
        );
        rebuild(hwnd);
        return;
    }
    match target {
        HotkeyTarget::Search => {
            if name.is_empty() {
                alert(hwnd, "搜索热键不能留空。", false);
            } else {
                act(hwnd, Action::SetHotkey(name));
            }
        }
        HotkeyTarget::Command => {
            let old = (*s).settings.command_hotkey.clone();
            UnregisterHotKey(hwnd, COMMAND_HOTKEY);
            let valid = name.is_empty()
                || crate::interactive::hotkey(&name).is_some_and(|(mods, key)| {
                    RegisterHotKey(hwnd, COMMAND_HOTKEY, mods | MOD_NOREPEAT, key) != 0
                });
            if valid {
                (*s).settings.command_hotkey = name;
                if !save_settings(hwnd) {
                    (*s).settings.command_hotkey = old;
                    register_command_hotkey(hwnd);
                }
            } else {
                register_command_hotkey(hwnd);
                alert(hwnd, "快捷键已被占用，保留原设置。", false);
            }
        }
        HotkeyTarget::CaptureLocal(action) => {
            let key = format!("capture:{action}");
            let old = (*s).settings.plugin_hotkeys.insert(key.clone(), name.clone());
            let keys = ptools_core::capture_keys::CaptureKeys::from_overrides(
                &(*s).settings.plugin_hotkeys,
            );
            let chord = ptools_core::capture_keys::parse(&name);
            let global_conflict = chord.is_some_and(|chord| {
                let same = |value: &str| {
                    crate::interactive::hotkey(value)
                        .is_some_and(|(mods, key)| (mods & 15, key) == chord)
                };
                same(&(*s).settings.hotkey)
                    || same(&(*s).settings.command_hotkey)
                    || discover_plugins(&(*s).paths.plugins).0.iter().any(|plugin| {
                        !(*s).settings.disabled_plugins.contains(&plugin.manifest.id)
                            && plugin.manifest.actions.iter().any(|action| {
                                same(
                                    (*s)
                                        .settings
                                        .plugin_hotkeys
                                        .get(&format!("{}:{}", plugin.manifest.id, action.id))
                                        .map(String::as_str)
                                        .or(action.hotkey.as_deref())
                                        .unwrap_or(""),
                                )
                            })
                    })
            });
            let result = if global_conflict {
                Err("与已启用的全局快捷键冲突，请换一个按键".into())
            } else {
                keys.validate()
            };
            if let Err(error) = result {
                if let Some(old) = old {
                    (*s).settings.plugin_hotkeys.insert(key, old);
                } else {
                    (*s).settings.plugin_hotkeys.remove(&key);
                }
                alert(hwnd, &error, false);
            } else if !save_settings(hwnd) {
                if let Some(old) = old {
                    (*s).settings.plugin_hotkeys.insert(key, old);
                } else {
                    (*s).settings.plugin_hotkeys.remove(&key);
                }
            } else if let Err(error) = keys.store(&(*s).paths.root.join("plugin-data/capture")) {
                if let Some(old) = old {
                    (*s).settings.plugin_hotkeys.insert(key, old);
                } else {
                    (*s).settings.plugin_hotkeys.remove(&key);
                }
                save_settings(hwnd);
                alert(hwnd, &format!("保存失败，保留原设置：{error}"), false);
            } else {
                sync_plugin_hotkeys(hwnd);
            }
        }
        HotkeyTarget::Plugin(plugin, action) => {
            let key = format!("{plugin}:{action}");
            let old = (*s).settings.plugin_hotkeys.get(&key).cloned();
            let own = (*s)
                .plugin_hotkeys
                .iter()
                .find(|(_, v)| v.0 == plugin && v.1 == action)
                .map(|(id, _)| *id);
            if let Some(id) = own {
                UnregisterHotKey(hwnd, id);
            }
            let valid = name.is_empty()
                || crate::interactive::hotkey(&name).is_some_and(|(mods, vk)| {
                    let ok = RegisterHotKey(hwnd, 999, mods | MOD_NOREPEAT, vk) != 0;
                    if ok {
                        UnregisterHotKey(hwnd, 999);
                    }
                    ok
                });
            if valid {
                (*s).settings.plugin_hotkeys.insert(key.clone(), name);
                if !save_settings(hwnd) {
                    if let Some(old) = old {
                        (*s).settings.plugin_hotkeys.insert(key, old);
                    } else {
                        (*s).settings.plugin_hotkeys.remove(&key);
                    }
                }
            } else {
                alert(hwnd, "快捷键已被占用，保留原设置。", false);
            }
            sync_plugin_hotkeys(hwnd);
        }
    }
    rebuild(hwnd);
}

unsafe fn reset_selected_hotkey(hwnd: HWND) {
    let s = state(hwnd);
    let Some(Row {
        action: Action::RecordHotkey(target),
        ..
    }) = selected_row(hwnd)
    else {
        return;
    };
    let name = match &target {
        HotkeyTarget::CaptureLocal(id) => ptools_core::capture_keys::DEFINITIONS
            .iter()
            .find(|d| d.0 == id)
            .map(|d| d.2)
            .unwrap_or("")
            .into(),
        HotkeyTarget::Search => Settings::default().hotkey,
        HotkeyTarget::Command => Settings::default().command_hotkey,
        HotkeyTarget::Plugin(plugin, action) => load_plugin(&(*s).paths.plugins.join(plugin))
            .ok()
            .and_then(|p| p.manifest.actions.into_iter().find(|a| a.id == *action))
            .and_then(|a| a.hotkey)
            .unwrap_or_default(),
    };
    save_hotkey(hwnd, target.clone(), name.clone());
    let override_key = match target {
        HotkeyTarget::Plugin(plugin, action) => Some(format!("{plugin}:{action}")),
        HotkeyTarget::CaptureLocal(action) => Some(format!("capture:{action}")),
        _ => None,
    };
    if let Some(key) = override_key
        && (*s).settings.plugin_hotkeys.get(&key) == Some(&name)
    {
        let old = (*s).settings.plugin_hotkeys.remove(&key);
        if !save_settings(hwnd)
            && let Some(old) = old
        {
            (*s).settings.plugin_hotkeys.insert(key, old);
        }
        sync_plugin_hotkeys(hwnd);
        rebuild(hwnd);
    }
}

unsafe fn start_refresh(hwnd: HWND) {
    let s = state(hwnd);
    if (*s).busy {
        return;
    }
    (*s).busy = true;
    (*s).status = "正在后台刷新应用…".into();
    push_state(hwnd);
    let paths = (*s).paths.clone();
    let settings = (*s).settings.clone();
    let old = (*s).cache.clone();
    let tx = (*s).tx.clone();
    let window = hwnd as usize;
    std::thread::spawn(move || {
        let (cache, mut errors) = refresh(&paths, &settings, &old);
        if let Err(e) = write_json(&paths.cache(), &cache) {
            errors.push(e);
        }
        if let Err(e) = write_json(&paths.root.join("last-refresh.json"), &errors) {
            errors.push(e);
        }
        let _ = tx.send(Event::Refreshed(cache, errors, None));
        PostMessageW(window as HWND, WM_WORK, 0, 0);
    });
}

unsafe fn finish_repair(hwnd: HWND) -> bool {
    let s = state(hwnd);
    if (*s).repair_prepared.is_none()
        || (*s).busy
        || (*s).command_running
        || (*s).dialog
        || (*s).sessions.has_open_windows()
    {
        return false;
    }
    let result: Result<bool> = (|| {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let issues = crate::repair::issues(exe.parent().ok_or("程序目录不存在")?, &(*s).paths)?;
        if issues.is_empty() {
            (*s).repair_prepared.take();
            (*s).update_busy = false;
            (*s).update_message = "程序已完整，无需修复".into();
            (*s).repair_required = false;
            return Ok(false);
        }
        crate::repair::mark_attempt(&(*s).paths, issues)?;
        (*s).repair_prepared.take().unwrap().launch()?;
        Ok(true)
    })();
    match result {
        Ok(true) => {
            DestroyWindow(hwnd);
            true
        }
        Ok(false) => false,
        Err(error) => {
            (*s).update_busy = false;
            (*s).update_message = format!("自动修复未完成：{error}；点击重试");
            let _ = std::fs::write((*s).paths.root.join("last-repair.txt"), error);
            false
        }
    }
}

unsafe fn start_update_check(hwnd: HWND, manual: bool) {
    let s = state(hwnd);
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from));
    let issues = exe_dir
        .as_ref()
        .map(|dir| crate::repair::issues(dir, &(*s).paths))
        .transpose();
    let issues = match issues {
        Ok(Some(issues)) => issues,
        Ok(None) => vec![],
        Err(error) => {
            (*s).update_message = format!("完整性检测失败：{error}");
            return;
        }
    };
    let repair = !issues.is_empty();
    (*s).repair_required = repair;
    if (*s).update_busy || (!manual && !repair && !(*s).settings.auto_update_check) {
        return;
    }
    if repair
        && !manual
        && (now().saturating_sub((*s).repair_last_try) < crate::repair::RETRY_SECONDS
            || crate::repair::recent(&(*s).paths, &issues))
    {
        return;
    }
    (*s).update_busy = true;
    if repair {
        (*s).repair_last_try = now();
        (*s).update_candidate = None;
        (*s).update_message = "检测到程序不完整，正在下载校验修复包…".into();
        let paths = (*s).paths.clone();
        let settings = (*s).settings.clone();
        let tx = (*s).tx.clone();
        let window = hwnd as usize;
        std::thread::spawn(move || {
            let result = crate::repair::prepare(&paths, &settings);
            let _ = tx.send(Event::RepairPrepared(result));
            PostMessageW(window as HWND, WM_WORK, 0, 0);
        });
        rebuild(hwnd);
        return;
    }
    (*s).update_message = format!(
        "正在检查：{}…", crate::updater::source_summary(&(*s).settings)
    );
    let settings = (*s).settings.clone();
    let paths = (*s).paths.clone();
    let tx = (*s).tx.clone();
    let window = hwnd as usize;
    std::thread::spawn(move || {
        let result = crate::updater::check(&settings, &paths, false);
        let _ = tx.send(Event::UpdateChecked(result));
        PostMessageW(window as HWND, WM_WORK, 0, 0);
    });
    rebuild(hwnd);
}

unsafe fn install_plugin(hwnd: HWND) {
    let s = state(hwnd);
    if (*s).busy {
        alert(hwnd, "正在刷新或安装插件，请完成后重试。", false);
        return;
    }
    let mut filename = vec![0u16; 32768];
    let filter = wide("ptools 插件\0*.ptplugin;*.zip;plugin.json\0所有文件\0*.*\0");
    let mut ofn: OPENFILENAMEW = zeroed();
    ofn.lStructSize = size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = hwnd;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.lpstrFile = filename.as_mut_ptr();
    ofn.nMaxFile = filename.len() as u32;
    let title = wide("选择插件包，或插件目录中的 plugin.json");
    ofn.lpstrTitle = title.as_ptr();
    ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
    (*s).dialog = true;
    let selected = GetOpenFileNameW(&mut ofn);
    (*s).dialog = false;
    if selected == 0 {
        return;
    }
    let path = PathBuf::from(String::from_utf16_lossy(
        &filename[..filename.iter().position(|x| *x == 0).unwrap_or(0)],
    ));
    if !alert(
        hwnd,
        &format!(
            "安装插件：{}\n\n原生插件可以访问当前用户的文件和系统。请只安装你信任的插件。",
            path.display()
        ),
        true,
    ) {
        return;
    }
    (*s).busy = true;
    (*s).status = "正在安装插件…".into();
    push_state(hwnd);
    let paths = (*s).paths.clone();
    let tx = (*s).tx.clone();
    let window = hwnd as usize;
    std::thread::spawn(move || {
        let result = crate::bundled::install(&path, &paths);
        let _ = tx.send(Event::Installed(result));
        PostMessageW(window as HWND, WM_WORK, 0, 0);
    });
}

unsafe fn act(hwnd: HWND, action: Action) {
    let s = state(hwnd);
    match action {
        Action::Update => {
            if (*s).update_busy {
                return;
            }
            if !crate::updater::distributor::enabled(&(*s).settings){
                if !alert(hwnd,"旧自定义更新源已暂停。是否改用官方 Distributor 检查主程序和插件？",true){return}
                let old=(*s).settings.clone();
                (*s).settings.update_lan_api=Settings::default().update_lan_api;
                (*s).settings.update_github_api=Settings::default().update_github_api;
                if !save_settings(hwnd){(*s).settings=old;return}
            }
            center::check(hwnd,true);
            if let Some(candidate) = (*s).update_candidate.clone() {
                if (*s).busy || (*s).command_running {
                    alert(hwnd, "请等待当前任务完成后再更新。", false);
                    return;
                }
                if !alert(
                    hwnd,
                    &format!(
                        "更新到 {}？\n\n下载并校验主程序后，ptools 将在工具空闲时重新启动。配置和历史会保留。",
                        candidate.version
                    ),
                    true,
                ) {
                    return;
                }
                (*s).update_busy = true;
                (*s).update_message = "正在下载并校验，完成后自动重启…".into();
                let paths = (*s).paths.clone();
                let settings = (*s).settings.clone();
                let tx = (*s).tx.clone();
                let window = hwnd as usize;
                std::thread::spawn(move || {
                    let result = crate::updater::prepare(&candidate, &paths, &settings);
                    let _ = tx.send(Event::UpdatePrepared(result));
                    PostMessageW(window as HWND, WM_WORK, 0, 0);
                });
                rebuild(hwnd);
            } else {
                start_update_check(hwnd, true);
            }
        }
        Action::ToggleUpdateCheck => {
            (*s).settings.auto_update_check = !(*s).settings.auto_update_check;
            if !save_settings(hwnd) {
                (*s).settings.auto_update_check = !(*s).settings.auto_update_check;
            }
            rebuild(hwnd);
        }
        Action::Launch(item) => {
            if let Target::Plugin { action } = &item.entry.target {
                // Image history is embedded in the launcher WebView; every other plugin
                // action hides the launcher and runs in the plugin's own windows.
                if item.plugin_id == "capture" && action == "history" {
                    navigate(hwnd, Page::History);
                    show(hwnd);
                    return;
                }
                hide(hwnd, false);
                let result = (*s).sessions
                    .invoke(&(*s).paths, &(*s).settings, &item.plugin_id, action);
                if let Err(e) = result {
                    alert(hwnd, &e, false);
                }
                return;
            }
            let target = match &item.entry.target {
                Target::Path { path } => path.replace('/', "\\"),
                Target::Url { url } => url.clone(),
                Target::App { app_id } => format!("shell:AppsFolder\\{app_id}"),
                Target::System { id } => {
                    let resolved = system_command(id)
                        .ok_or_else(|| "未知的 Windows 系统入口".to_string())
                        .and_then(SystemCommand::resolve);
                    match resolved {
                        Ok(target) => target,
                        Err(error) => {
                            alert(hwnd, &error, false);
                            return;
                        }
                    }
                }
                Target::Plugin { .. } => unreachable!(),
            };
            hide(hwnd, false);
            if shell_open(hwnd, &target) {
                let usage = (*s).settings.usage.entry(item.key).or_default();
                usage.count = usage.count.saturating_add(1);
                usage.last_used = now();
                save_settings(hwnd);
                navigate(hwnd, Page::Home);
            } else {
                show(hwnd);
            }
        }
        Action::RecordHotkey(target) => start_record(hwnd, target),
        Action::Plugins => navigate(hwnd, Page::Plugins),
        Action::Settings => navigate(hwnd, Page::Settings),
        Action::Detail(id) => navigate(hwnd, Page::Plugin(id)),
        Action::Refresh => {
            start_refresh(hwnd);
            navigate(hwnd, Page::Home);
        }
        Action::OpenData => {
            shell_open(hwnd, &(*s).paths.root.to_string_lossy());
        }
        Action::OpenLog => {
            let log = (*s).paths.root.join("last-refresh.json");
            if log.exists() {
                shell_open(hwnd, &log.to_string_lossy());
            } else {
                alert(hwnd, "还没有刷新日志。", false);
            }
        }
        Action::SetHotkey(name) => {
            if (*s).settings.hotkey == name && (*s).hotkey_ok {
                return;
            }
            let old = (*s).settings.hotkey.clone();
            UnregisterHotKey(hwnd, HOTKEY_ID);
            if register_hotkey(hwnd, &name) {
                (*s).settings.hotkey = name;
                (*s).hotkey_ok = true;
                if !save_settings(hwnd) {
                    UnregisterHotKey(hwnd, HOTKEY_ID);
                    (*s).hotkey_ok = register_hotkey(hwnd, &old);
                    (*s).settings.hotkey = old;
                }
                (*s).status = format!("{} 显示 / 隐藏", (*s).settings.hotkey);
                Shell_NotifyIconW(NIM_DELETE, &(*s).tray);
                setup_tray(hwnd);
            } else {
                (*s).hotkey_ok = register_hotkey(hwnd, &old);
                alert(hwnd, "这个快捷键已被其他程序占用，请选择其他组合。", false);
            }
            rebuild(hwnd);
        }
        Action::Autostart => {
            if let Err(e) = set_autostart(!autostart_enabled(&(*s).paths), &(*s).paths) {
                alert(hwnd, &e, false);
            }
            rebuild(hwnd);
        }
        Action::ResetHistory => {
            if alert(hwnd, "清空最近使用和使用频率记录？", true) {
                (*s).settings.usage.clear();
                save_settings(hwnd);
                (*s).status = "使用记录已清空".into();
                rebuild(hwnd);
            }
        }
        Action::Toggle(id) => {
            if (*s).busy {
                alert(hwnd, "正在刷新或安装插件，请完成后重试。", false);
                return;
            }
            if (*s).sessions.has_open_windows(){alert(hwnd,"请先完成当前工具操作，再更改插件状态。",false);return}
            if !(*s).settings.disabled_plugins.remove(&id) {
                (*s).sessions.stop(&id);
                (*s).settings.disabled_plugins.insert(id.clone());
            }
            sync_hotkeys_for(hwnd, Some(&id));
            save_settings(hwnd);
            (*s).index = build_index(&(*s).cache, &(*s).settings);
            rebuild(hwnd);
            center::refresh_one(hwnd,id);
        }
        Action::Uninstall(id) => {
            if (*s).busy {
                alert(hwnd, "正在刷新或安装插件，请完成后重试。", false);
                return;
            }
            if (*s).sessions.has_open_windows(){alert(hwnd,"请先完成当前工具操作，再卸载插件。",false);return}
            if !alert(hwnd, "卸载此插件并移除它提供的全部搜索入口？", true) {
                return;
            }
            (*s).busy = true;
            center::cancel(s,&id);
            (*s).sessions.stop(&id);
            (*s).status = "正在卸载插件…".into();
            push_state(hwnd);
            let paths = (*s).paths.clone();
            let tx = (*s).tx.clone();
            let window = hwnd as usize;
            std::thread::spawn(move || {
                let result = crate::bundled::uninstall(&paths, &id);
                let _ = tx.send(Event::Uninstalled(id, result));
                PostMessageW(window as HWND, WM_WORK, 0, 0);
            });
        }
        Action::Exit => {
            DestroyWindow(hwnd);
        }
    }
}

unsafe fn autostart_enabled(paths: &Paths) -> bool {
    let mut key = null_mut();
    if RegOpenKeyExW(
        HKEY_CURRENT_USER,
        wide("Software\\Microsoft\\Windows\\CurrentVersion\\Run").as_ptr(),
        0,
        KEY_QUERY_VALUE,
        &mut key,
    ) != 0
    {
        return false;
    }
    let mut buffer = vec![0u16; 32768];
    let mut size = (buffer.len() * 2) as u32;
    let mut kind = 0;
    let result = RegQueryValueExW(
        key,
        wide("ptools").as_ptr(),
        null(),
        &mut kind,
        buffer.as_mut_ptr().cast(),
        &mut size,
    );
    RegCloseKey(key);
    if result != 0 || kind != REG_SZ { return false; }
    let Ok(exe) = std::env::current_exe() else {return false};
    let value = String::from_utf16_lossy(&buffer[..size as usize / 2]);
    value.trim_end_matches('\0').eq_ignore_ascii_case(&format!(
        "\"{}\" --hidden --data-dir \"{}\"",exe.display(),paths.root.display()
    ))
}

unsafe fn set_autostart(enable: bool, paths: &Paths) -> Result<()> {
    let mut key = null_mut();
    let code = RegCreateKeyExW(
        HKEY_CURRENT_USER,
        wide("Software\\Microsoft\\Windows\\CurrentVersion\\Run").as_ptr(),
        0,
        null(),
        0,
        KEY_SET_VALUE,
        null(),
        &mut key,
        null_mut(),
    );
    if code != 0 {
        return Err(format!("无法修改开机启动：{code}"));
    }
    let code = if enable {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let command = wide(&format!(
            "\"{}\" --hidden --data-dir \"{}\"",
            exe.display(),
            paths.root.display()
        ));
        RegSetValueExW(
            key,
            wide("ptools").as_ptr(),
            0,
            REG_SZ,
            command.as_ptr().cast(),
            (command.len() * 2) as u32,
        )
    } else {
        RegDeleteValueW(key, wide("ptools").as_ptr())
    };
    RegCloseKey(key);
    if code != 0 {
        Err(format!("修改开机启动失败：{code}"))
    } else {
        Ok(())
    }
}

unsafe fn handle_ipc(hwnd: HWND) {
    let s = state(hwnd);
    let messages: Vec<String> = (*s).ipc_rx.try_iter().collect();
    for raw in messages {
        let Ok(msg) = serde_json::from_str::<serde_json::Value>(&raw) else {
            continue;
        };
        let kind = msg.get("type").and_then(|v| v.as_str()).unwrap_or("");
        match kind {
            "ready" => {
                (*s).web_ready = true;
                crate::updater::confirm_startup(&(*s).paths);
                push_state(hwnd);
                if IsWindowVisible(hwnd) != 0
                    && let Some(wv) = &(*s).webview
                {
                    wv.focus();
                    wv.send(&json!({ "kind": "focus", "selectAll": false }));
                }
            }
            "startDrag" => {
                if (GetAsyncKeyState(VK_LBUTTON as i32) as u16 & 0x8000) != 0 {
                    ReleaseCapture();
                    SendMessageW(hwnd, WM_NCLBUTTONDOWN, HTCAPTION as usize, 0);
                }
            }
            "input" => {
                let text = msg
                    .get("text")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                if matches!((*s).page, Page::Home) {
                    (*s).input.update(text);
                } else {
                    (*s).input.text = text;
                }
                (*s).copied = false;
                (*s).selected = 0;
                rebuild(hwnd);
            }
            "select" => {
                if let Some(idx) = msg.get("index").and_then(|v| v.as_u64())
                    && (idx as usize) < (*s).rows.len()
                {
                    (*s).selected = idx as usize;
                    request_shell_actions_for_selected(hwnd);
                    push_state(hwnd);
                }
            }
            "selectAndExecute" => {
                if let Some(idx) = msg.get("index").and_then(|v| v.as_u64())
                    && (idx as usize) < (*s).rows.len()
                {
                    (*s).selected = idx as usize;
                    execute(hwnd);
                }
            }
            "execute" => execute(hwnd),
            "toggleMenu" => toggle_menu(hwnd),
            "leaveMode" => {
                leave_input_mode(hwnd);
            }
            "pillClick" => {
                if matches!((*s).page, Page::Home) {
                    leave_input_mode(hwnd);
                } else if matches!((*s).page, Page::Plugin(_)) {
                    navigate(hwnd, Page::Plugins);
                } else if matches!((*s).page, Page::History) {
                    navigate(hwnd, Page::Home);
                } else {
                    toggle_menu(hwnd);
                }
            }
            "escape" => {
                if (*s).recording.is_some() {
                    cancel_recording(hwnd);
                    push_state(hwnd);
                } else {
                    match (*s).page.clone() {
                        Page::Home => {
                            if !leave_input_mode(hwnd) {
                                navigate(hwnd, Page::Home);
                                hide(hwnd, true);
                            }
                        }
                        Page::Plugin(_) => navigate(hwnd, Page::Plugins),
                        // Leaving the embedded history returns to the search box; a
                        // second Escape hides the launcher like every other page.
                        Page::History => navigate(hwnd, Page::Home),
                        _ => toggle_menu(hwnd),
                    }
                }
            }
            "imageHistorySelect" => {
                if matches!((*s).page, Page::History) {
                    let ids: Vec<String> = msg
                        .get("ids")
                        .and_then(|v| v.as_array())
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|v| v.as_str().map(String::from))
                                .collect()
                        })
                        .unwrap_or_default();
                    let visible: HashSet<String> =
                        history_visible_ids(s).into_iter().collect();
                    (*s).history.selected_ids = ids.into_iter().filter(|id| visible.contains(id)).collect();
                    (*s).history.active_id = msg
                        .get("activeId")
                        .and_then(|v| v.as_str())
                        .filter(|id| visible.contains(*id))
                        .map(String::from)
                        .or_else(|| (*s).history.selected_ids.first().cloned());
                    history_request_ocr(hwnd);
                    push_state(hwnd);
                }
            }
            "imageHistoryAction" => {
                if matches!((*s).page, Page::History) {
                    let op = msg.get("op").and_then(|v| v.as_str()).unwrap_or("");
                    if let Err(e) = history_action(hwnd, op) {
                        alert(hwnd, &e, false);
                    }
                    push_state(hwnd);
                }
            }
            "navigate" => match msg.get("page").and_then(|v| v.as_str()).unwrap_or("") {
                "plugins" => navigate(hwnd, Page::Plugins),
                "settings" => navigate(hwnd, Page::Settings),
                "menu" => navigate(hwnd, Page::Menu),
                _ => navigate(hwnd, Page::Home),
            },
            "openPlugin" => {
                if let Some(id) = msg.get("id").and_then(|v| v.as_str()) {
                    navigate(hwnd, Page::Plugin(id.into()));
                }
            }
            "center"=>center::request(hwnd,&msg),
            "installPlugin" => install_plugin(hwnd),
            "pluginToggle" => {
                if let Some(id) = plugin_id(hwnd) {
                    act(hwnd, Action::Toggle(id));
                }
            }
            "pluginToggleById" => {
                if let Some(id) = msg.get("id").and_then(|v| v.as_str()) {
                    act(hwnd, Action::Toggle(id.into()));
                }
            }
            "pluginUninstall" => {
                if let Some(id) = plugin_id(hwnd) {
                    act(hwnd, Action::Uninstall(id));
                }
            }
            "pluginUninstallById" => {
                if let Some(id) = msg.get("id").and_then(|v| v.as_str()) {
                    act(hwnd, Action::Uninstall(id.into()));
                }
            }
            "cancelRecord" => {
                cancel_recording(hwnd);
                push_state(hwnd);
            }
            "clearHotkey" => {
                if let Some(Row {
                    action: Action::RecordHotkey(target),
                    ..
                }) = selected_row(hwnd)
                {
                    save_hotkey(hwnd, target, String::new());
                }
            }
            "resetHotkey" => reset_selected_hotkey(hwnd),
            "refresh" => start_refresh(hwnd),
            "copyResult" => copy_result(hwnd),
            "calcCopyExpr" => {
                if let Some(value) = (*s).panel.as_ref().and_then(|p| p.copy.clone()) {
                    remember_calculation(hwnd);
                    copy_text_to_clipboard(hwnd, &format!("{} = {value}", (*s).input.text));
                    (*s).copied = true;
                    push_state(hwnd);
                }
            }
            "calcFill" => {
                let from_history = (*s)
                    .history_selection
                    .and_then(|i| (&(*s).settings.calculator_history).get(i).cloned());
                if let Some(text) =
                    from_history.or_else(|| (*s).panel.as_ref().and_then(|p| p.copy.clone()))
                {
                    (*s).input.text = text;
                    (*s).history_selection = None;
                    rebuild(hwnd);
                }
            }
            "calcGrouping" => {
                (*s).settings.calculator_grouping = !(*s).settings.calculator_grouping;
                save_settings(hwnd);
                rebuild(hwnd);
            }
            "calcClearHistory" => {
                if alert(hwnd, "清空计算历史？", true) {
                    (*s).settings.calculator_history.clear();
                    (*s).history_selection = None;
                    save_settings(hwnd);
                    rebuild(hwnd);
                }
            }
            "historySelect" => {
                (*s).history_selection = msg.get("index").and_then(|v| v.as_u64()).map(|i| i as usize);
                push_state(hwnd);
            }
            "historyFill" => {
                if let Some(idx) = msg.get("index").and_then(|v| v.as_u64())
                    && let Some(expr) = (&(*s).settings.calculator_history).get(idx as usize).cloned()
                {
                    (*s).input.text = expr;
                    (*s).history_selection = None;
                    rebuild(hwnd);
                }
            }
            "historyStep" => {
                let count = (*s).settings.calculator_history.len();
                if count > 0 {
                    let delta = msg.get("delta").and_then(|v| v.as_i64()).unwrap_or(1);
                    let next = (*s).history_selection.map_or(0, |i| {
                        if delta >= 0 {
                            (i + 1) % count
                        } else {
                            (i + count - 1) % count
                        }
                    });
                    (*s).history_selection = Some(next);
                    push_state(hwnd);
                }
            }
            "termAdmin" => command_terminal(hwnd, true),
            "termOpen" => command_terminal(hwnd, false),
            "termClear" => {
                (*s).command_result = None;
                (*s).submitted_command.clear();
                rebuild(hwnd);
            }
            "requestContextMenu" => {
                let idx = msg.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                let x = msg.get("x").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                let y = msg.get("y").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                if idx < (*s).rows.len() {
                    (*s).selected = idx;
                    send_context_menu(hwnd, x, y);
                }
            }
            "appAction" => {
                let op = msg.get("op").and_then(|v| v.as_str()).unwrap_or("");
                match op {
                    "execute" => execute(hwnd),
                    "uninstall" => app_command(hwnd, crate::app_shell::Kind::Uninstall),
                    "settings" => app_command(hwnd, crate::app_shell::Kind::Settings),
                    "admin" => {
                        if selected_row(hwnd).is_some_and(|r| row_app_id(&r).is_some()) {
                            app_command(hwnd, crate::app_shell::Kind::Admin);
                        } else if let Some(p) = selected_row(hwnd).and_then(|r| row_path(&r)) {
                            run_shell(hwnd, "runas", &p, "");
                        }
                    }
                    "location" => {
                        if let Some(p) = selected_row(hwnd).and_then(|r| row_path(&r)) {
                            let folder = std::path::Path::new(&p)
                                .parent()
                                .unwrap_or(std::path::Path::new(&p));
                            shell_open(hwnd, &folder.to_string_lossy());
                        }
                    }
                    "copyPath" => {
                        if let Some(p) = selected_row(hwnd).and_then(|r| row_path(&r)) {
                            copy_text_to_clipboard(hwnd, &p);
                            (*s).status = "已复制完整路径".into();
                            push_state(hwnd);
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

unsafe fn handle_events(hwnd: HWND) {
    let s = state(hwnd);
    let events: Vec<_> = (*s).rx.try_iter().collect();
    for event in events {
        if matches!(
            &event,
            Event::Refreshed(..) | Event::Installed(_) | Event::Uninstalled(_, _)
        ) {
            (*s).busy = false;
        }
        match event {
            Event::Center(change)=>center::event(hwnd,change),
            Event::ShellCommands(id, commands) => {
                (*s).shell_pending.remove(&id);
                (*s).shell_actions.insert(id.clone(), commands);
                if (*s)
                    .pending_ctx_menu
                    .as_ref()
                    .is_some_and(|req| req.0 == id)
                {
                    let (_, x, y, query) = (*s).pending_ctx_menu.take().unwrap();
                    if selected_row(hwnd).and_then(|r| row_app_id(&r)).as_ref() == Some(&id)
                        && (*s).input.text == query
                        && IsWindowVisible(hwnd) != 0
                    {
                        send_context_menu(hwnd, x, y);
                    }
                }
            }
            Event::ShellInvoked(result) => {
                if let Err(error) = result {
                    alert(hwnd, &error, false);
                } else {
                    ShowWindow(hwnd, SW_HIDE);
                }
            }
            Event::UpdateChecked(result) => {
                (*s).update_busy = false;
                match result {
                    Ok(check) => {
                        (*s).update_candidate = check.update;
                        (*s).update_message = check.message;
                    }
                    Err(error) => {
                        (*s).update_message = format!("检查失败：{error}；点击重试");
                    }
                }
                rebuild(hwnd);
            }
            Event::RepairPrepared(result) => {
                match result {
                    Ok(prepared) => {
                        (*s).repair_prepared = Some(prepared);
                        (*s).update_message = "修复包已校验，待当前操作完成后自动重启…".into();
                        let _ = std::fs::write(
                            (*s).paths.root.join("last-repair.txt"),
                            "修复包已校验，等待当前命令和工具窗口结束",
                        );
                        if finish_repair(hwnd) {
                            return;
                        }
                    }
                    Err(error) => {
                        (*s).update_busy = false;
                        (*s).update_message = format!("自动修复失败：{error}；点击重试");
                        let _ = std::fs::write((*s).paths.root.join("last-repair.txt"), &error);
                    }
                }
                rebuild(hwnd);
            }
            Event::UpdatePrepared(result) => {
                if (*s).busy || (*s).dialog || (*s).command_running || (*s).sessions.has_open_windows() {
                    if let Ok(prepared) = result {
                        (*s).host_pending = Some(prepared);
                        (*s).update_message = "主程序已校验，等待工具和任务结束".into();
                        rebuild(hwnd);
                        continue;
                    }
                }
                let result = result.and_then(|prepared| prepared.launch());
                match result {
                    Ok(()) => {
                        DestroyWindow(hwnd);
                        return;
                    }
                    Err(error) => {
                        (*s).update_busy = false;
                        (*s).update_message = "更新失败，点击重试".into();
                        let _ = std::fs::write((*s).paths.root.join("last-update.txt"), &error);
                        alert(hwnd, &error, false);
                        rebuild(hwnd);
                    }
                }
            }
            Event::CommandFinished(request, result) => {
                if request == (*s).command_id {
                    (*s).command_running = false;
                    (*s).command_result = Some(result);
                    (*s).copied = false;
                    rebuild(hwnd);
                }
            }
            Event::Refreshed(cache, errors, changed) => {
                if let Some(id) = &changed {
                    icons::refresh_plugin(&(*s).paths.plugins.join(id));
                } else {
                    icons::refresh();
                }
                (*s).cache = cache;
                (*s).index = build_index(&(*s).cache, &(*s).settings);
                (*s).status = if !(*s).hotkey_ok {
                    format!("{} 已被占用，请在快捷键设置中更换", (*s).settings.hotkey)
                } else if errors.is_empty() {
                    format!("{} 个启动入口 · 按 Tab 打开偏好设置", (*s).index.len())
                } else {
                    format!(
                        "{} 个入口 · {} 条刷新警告，通用设置中查看日志",
                        (*s).index.len(),
                        errors.len()
                    )
                };
                sync_hotkeys_for(hwnd, changed.as_deref());
                rebuild(hwnd);
            }
            Event::Installed(result) => match result {
                Ok(manifest) => {
                    (*s).settings.disabled_plugins.remove(&manifest.id);
                    save_settings(hwnd);
                    navigate(hwnd, Page::Plugins);
                    center::refresh_one(hwnd,manifest.id);
                }
                Err(e) => {
                    (*s).status = "安装失败".into();
                    alert(hwnd, &e, false);
                    rebuild(hwnd);
                }
            },
            Event::Uninstalled(id, result) => match result {
                Ok(()) => {
                    (*s).cache.plugins.remove(&id);
                    (*s).settings.disabled_plugins.remove(&id);
                    (*s).settings
                        .usage
                        .retain(|key, _| !key.starts_with(&format!("{id}:")));
                    if let Err(e) = write_json(&(*s).paths.cache(), &(*s).cache) {
                        alert(hwnd, &e, false);
                    }
                    save_settings(hwnd);
                    sync_hotkeys_for(hwnd, Some(&id));
                    icons::refresh_plugin(&(*s).paths.plugins.join(&id));
                    (*s).index = build_index(&(*s).cache, &(*s).settings);
                    (*s).status = "插件已卸载".into();
                    navigate(hwnd, Page::Plugins);
                }
                Err(e) => {
                    alert(hwnd, &e, false);
                    rebuild(hwnd);
                }
            },
        }
    }
}

unsafe fn tray_menu(hwnd: HWND) {
    let s = state(hwnd);
    let popup = CreatePopupMenu();
    if popup.is_null() {
        return;
    }
    let dpi = GetDpiForWindow(hwnd);
    theme::menu_item(popup, 5, "打开搜索框", "search", false, true, false, dpi, false);
    theme::menu_item(popup, 6, "区域截图", "capture", false, true, false, dpi, false);
    theme::menu_item(popup, 7, "贴出剪贴板", "pin", false, true, false, dpi, false);
    theme::menu_item(popup, 8, "图片历史", "history", false, true, false, dpi, false);
    theme::menu_item(popup, 9, "录屏", "record", false, true, false, dpi, false);
    AppendMenuW(popup, MF_SEPARATOR, 0, null());
    theme::menu_item(
        popup,
        2,
        "开机自启动",
        "refresh",
        autostart_enabled(&(*s).paths),
        true,
        false,
        dpi,
        false,
    );
    theme::menu_item(popup, 4, "偏好设置…", "settings", false, true, false, dpi, false);
    let update = update_row(s);
    theme::menu_item(
        popup,
        3,
        &update.title,
        "download",
        false,
        !(*s).update_busy,
        false,
        dpi,
        false,
    );
    AppendMenuW(popup, MF_SEPARATOR, 0, null());
    theme::menu_item(popup, 1, "退出 ptools", "power", false, true, true, dpi, false);
    let mut point: POINT = zeroed();
    GetCursorPos(&mut point);
    (*s).dialog = true;
    SetForegroundWindow(hwnd);
    let selected = TrackPopupMenu(
        popup,
        TPM_RETURNCMD | TPM_RIGHTBUTTON,
        point.x,
        point.y,
        0,
        hwnd,
        null(),
    );
    DestroyMenu(popup);
    theme::menu_clear();
    (*s).dialog = false;
    PostMessageW(hwnd, WM_NULL, 0, 0);
    match selected {
        5 => show(hwnd),
        6 => {
            hide(hwnd, false);
            if let Err(e) = (*s).sessions.invoke(&(*s).paths, &(*s).settings, "capture", "capture") {
                alert(hwnd, &e, false);
            }
        }
        7 => {
            hide(hwnd, false);
            if let Err(e) = (*s).sessions.invoke(&(*s).paths, &(*s).settings, "capture", "pin") {
                alert(hwnd, &e, false);
            }
        }
        8 => {
            navigate(hwnd, Page::History);
            show(hwnd);
        }
        9 => {
            hide(hwnd, false);
            if let Err(e) = (*s).sessions.invoke(&(*s).paths, &(*s).settings, "capture", "record") {
                alert(hwnd, &e, false);
            }
        }
        4 => {
            navigate(hwnd, Page::Plugins);
            show(hwnd);
        }
        1 => act(hwnd, Action::Exit),
        2 => act(hwnd, Action::Autostart),
        3 => {
            navigate(hwnd, Page::Menu);
            show(hwnd);
            act(hwnd, Action::Update);
        }
        _ => {}
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_NCCREATE {
        let create = &*(l as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
    }
    let s = state(hwnd);
    if s.is_null() {
        return DefWindowProcW(hwnd, msg, w, l);
    }
    if msg == (*s).taskbar_message {
        setup_tray(hwnd);
        return 0;
    }
    match msg {
        WM_IPC => {
            handle_ipc(hwnd);
            return 0;
        }
        WM_RECORD => {
            if let Some(target) = (*s).recording.clone() {
                cancel_recording(hwnd);
                if w == VK_ESCAPE as usize {
                    push_state(hwnd);
                } else if w == VK_BACK as usize {
                    save_hotkey(hwnd, target, String::new());
                } else {
                    let mut parts = vec![];
                    for (bit, name) in [
                        (MOD_CONTROL, "Ctrl"),
                        (MOD_ALT, "Alt"),
                        (MOD_SHIFT, "Shift"),
                        (MOD_WIN, "Win"),
                    ] {
                        if l as u32 & bit != 0 {
                            parts.push(name);
                        }
                    }
                    let key = if (0x70..=0x87).contains(&w) {
                        format!("F{}", w - 0x6f)
                    } else if [0xbc, 0xbe].contains(&w) {
                        if w == 0xbc { "," } else { "." }.into()
                    } else if w == VK_SPACE as usize {
                        "Space".into()
                    } else {
                        char::from_u32(w as u32).unwrap_or(' ').to_string()
                    };
                    let name = if parts.is_empty() {
                        key
                    } else {
                        format!("{}+{key}", parts.join("+"))
                    };
                    save_hotkey(hwnd, target, name);
                }
            }
            return 0;
        }
        crate::gesture::WM_QUICK_PIN => {
            while let Some(region) = (*s).gesture.as_ref().and_then(|g| g.region()) {
                hide(hwnd, false);
                if let Err(e) = (*s).sessions.invoke_region(
                    &(*s).paths,
                    &(*s).settings,
                    "capture",
                    "quick",
                    Some(region),
                ) {
                    alert(hwnd, &e, false);
                }
            }
            return 0;
        }
        WM_HOTKEY => {
            if w == COMMAND_HOTKEY as usize {
                (*s).page = Page::Home;
                (*s).input.reset();
                (*s).input.update(">".into());
                rebuild(hwnd);
                show(hwnd);
                return 0;
            }
            if let Some((id, action)) = (*s).plugin_hotkeys.get(&(w as i32)).cloned() {
                // The image history hotkey opens the embedded panel instead of the
                // plugin's standalone window, keeping the launcher visible above it.
                if id == "capture" && action == "history" {
                    navigate(hwnd, Page::History);
                    show(hwnd);
                    return 0;
                }
                hide(hwnd, false);
                if let Err(e) = (*s).sessions.invoke(&(*s).paths, &(*s).settings, &id, &action) {
                    alert(hwnd, &e, false);
                }
                return 0;
            }
            if IsWindowVisible(hwnd) != 0 {
                hide(hwnd, true);
            } else {
                navigate(hwnd, Page::Home);
                show(hwnd);
            }
            return 0;
        }
        WM_SHOW => {
            navigate(hwnd, if w == 1 { Page::Plugins } else { Page::Home });
            show(hwnd);
            return 0;
        }
        WM_ACTIVATE if w & 0xffff == WA_INACTIVE as usize => {
            let other = l as HWND;
            let same_root = !other.is_null() && (other == hwnd || GetAncestor(other, GA_ROOT) == hwnd);
            if !same_root {
                if (*s).recording.is_some() {
                    cancel_recording(hwnd);
                    push_state(hwnd);
                }
                if !(*s).dialog {
                    hide(hwnd, false);
                }
            }
            return 0;
        }
        WM_WORK => {
            handle_events(hwnd);
            return 0;
        }
        WM_TRAY => {
            match l as u32 {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                    navigate(hwnd, Page::Home);
                    show(hwnd);
                }
                WM_RBUTTONUP => tray_menu(hwnd),
                _ => {}
            }
            return 0;
        }
        WM_MEASUREITEM => {
            if theme::menu_measure(&mut *(l as *mut MEASUREITEMSTRUCT)) {
                return 1;
            }
        }
        WM_DRAWITEM => {
            if theme::menu_draw(&*(l as *const DRAWITEMSTRUCT)) {
                return 1;
            }
        }
        WM_ENTERIDLE => {
            theme::menu_idle();
            return 0;
        }
        WM_SIZE => {
            let mut cr = RECT::default();
            GetClientRect(hwnd, &mut cr);
            if let Some(wv) = &(*s).webview {
                wv.resize(cr.right, cr.bottom);
            }
            return 0;
        }
        WM_DPICHANGED => {
            (*s).scale = (w & 0xffff) as f64 / 96.0;
            if (*s).positioning {
                return 0;
            }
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
            (*s).monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            layout(hwnd);
            return 0;
        }
        WM_ENTERSIZEMOVE => {
            let mut rect = RECT::default();
            if GetWindowRect(hwnd, &mut rect) != 0 {
                (*s).drag_origin = Some(LauncherPosition { x: rect.left, y: rect.top });
            }
            return 0;
        }
        WM_EXITSIZEMOVE => {
            (*s).monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let dpi = GetDpiForWindow(hwnd);
            if dpi > 0 {
                (*s).scale = dpi as f64 / 96.0;
            }
            // Save only deliberate moves. Layout expansion and DPI/work-area
            // corrections must not overwrite the user's preferred search origin.
            let mut rect = RECT::default();
            if !(*s).positioning && GetWindowRect(hwnd, &mut rect) != 0 {
                let origin = LauncherPosition { x: rect.left, y: rect.top };
                if (*s).drag_origin.take() == Some(origin) {
                    return 0;
                }
                // Normalize on the monitor owning most of the dragged window,
                // so the saved origin selects that same monitor on the next show.
                let mut info: MONITORINFO = zeroed();
                info.cbSize = size_of::<MONITORINFO>() as u32;
                if GetMonitorInfoW((*s).monitor, &mut info) != 0 {
                    let work = info.rcWork;
                    let width = (rect.right - rect.left).min(work.right - work.left - 20).max(1);
                    let height = (rect.bottom - rect.top).min(work.bottom - work.top - 20).max(1);
                    let x = rect.left.clamp(work.left, work.right - width);
                    let y = rect.top.min(work.bottom - height - px(s, 16)).max(work.top + px(s, 8));
                    (*s).positioning = true;
                    SetWindowPos(hwnd, null_mut(), x, y, width, height, SWP_NOZORDER | SWP_NOACTIVATE);
                    (*s).positioning = false;
                    GetWindowRect(hwnd, &mut rect);
                }
                let position = LauncherPosition { x: rect.left, y: rect.top };
                if (*s).settings.launcher_position != Some(position) {
                    (*s).settings.launcher_position = Some(position);
                    save_settings(hwnd);
                }
            }
            return 0;
        }
        WM_TIMER if w == TIMER_REPAIR => {
            if (*s).host_pending.is_some() {
                if !(*s).busy && !(*s).dialog && !(*s).command_running && !(*s).sessions.has_open_windows()
                    && let Some(prepared) = (*s).host_pending.take() {
                    let _ = (*s).tx.send(Event::UpdatePrepared(Ok(prepared)));
                    PostMessageW(hwnd, WM_WORK, 0, 0);
                }
                return 0;
            }
            center::tick(hwnd);
            if (*s).repair_prepared.is_some() {
                finish_repair(hwnd);
            } else if !(*s).update_busy
                && now().saturating_sub((*s).repair_last_probe) >= 30
                && now().saturating_sub((*s).repair_last_try) >= crate::repair::RETRY_SECONDS
            {
                if let Ok(exe) = std::env::current_exe()
                    && let Some(target) = exe.parent()
                {
                    let target = target.to_owned();
                    std::thread::spawn(move || crate::updater::cleanup(&target));
                }
                (*s).repair_last_probe = now();
                if let Ok(exe) = std::env::current_exe()
                    && let Some(dir) = exe.parent()
                    && crate::repair::issues(dir, &(*s).paths)
                        .is_ok_and(|issues| !issues.is_empty())
                {
                    start_update_check(hwnd, false);
                }
            }
            return 0;
        }
        WM_TIMER if w == TIMER_HISTORY => {
            history_poll(hwnd);
            return 0;
        }
        WM_TIMER if w == TIMER_UPDATE => {
            center::check(hwnd,false);
            start_update_check(hwnd, false);
            return 0;
        }
        WM_TIMER if w == TIMER_SMOKE => {
            DestroyWindow(hwnd);
            return 0;
        }
        WM_CLOSE => {
            hide(hwnd, true);
            return 0;
        }
        WM_DESTROY => {
            cancel_recording(hwnd);
            (*s).gesture = None;
            for (id, _) in (*s).plugin_hotkeys.drain() {
                UnregisterHotKey(hwnd, id);
            }
            UnregisterHotKey(hwnd, HOTKEY_ID);
            UnregisterHotKey(hwnd, COMMAND_HOTKEY);
            Shell_NotifyIconW(NIM_DELETE, &(*s).tray);
            PostQuitMessage(0);
            return 0;
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, w, l)
}
