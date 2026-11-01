#![allow(unsafe_op_in_unsafe_fn)]

use crate::input::{InputMode, InputState};
use ptools_core::*;
use ptools_ui as theme;
use std::{
    collections::{HashMap, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    mem::{size_of, zeroed},
    path::PathBuf,
    ptr::{null, null_mut},
    sync::mpsc::{self, Receiver, Sender},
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
        Controls::Dialogs::*, Controls::*, HiDpi::*, Input::KeyboardAndMouse::*, Shell::*,
        WindowsAndMessaging::*,
    },
};

mod modern;

const WM_SHOW: u32 = WM_APP + 1;
const WM_WORK: u32 = WM_APP + 2;
const WM_TRAY: u32 = WM_APP + 3;
const WM_KEY_ACTION: u32 = WM_APP + 4;
const WM_REFRESH_ACTION: u32 = WM_APP + 5;
const HOTKEY_ID: i32 = 101;
const EDIT_ID: usize = 201;
const LIST_ID: usize = 202;
const MENU_ID: usize = 203;
const COPY_ID: usize = 204;
const OUTPUT_ID: usize = 205;
const OUTPUT_STATUS_ID: usize = 206;
const TIMER_SMOKE: usize = 301;
const TIMER_UPDATE: usize = 302;
const TIMER_REPAIR: usize = 303;
const MAX_ICONS: usize = 64;
// winresource::set_icon embeds the application icon with resource ID 1.
const APPLICATION_ICON_ID: usize = 1;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

unsafe fn application_icon(small: bool) -> HICON {
    let (width, height) = if small {
        (SM_CXSMICON, SM_CYSMICON)
    } else {
        (SM_CXICON, SM_CYICON)
    };
    // Shared resource handles live for the process lifetime; do not DestroyIcon them.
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

#[derive(Clone)]
enum Page {
    Home,
    Menu,
    Plugins,
    Plugin(String),
    Settings,
}
impl Page {
    fn hotkey_settings(&self) -> bool {
        matches!(self, Self::Settings | Self::Plugin(_))
    }
}
#[derive(Clone)]
enum Action {
    Launch(Box<SearchEntry>),
    Home,
    Refresh,
    Plugins,
    Settings,
    Install,
    Detail(String),
    Toggle(String),
    Uninstall(String),
    SetHotkey(String),
    RecordHotkey(modern::HotkeyTarget),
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
    #[allow(dead_code)]
    badge: String,
    action: Action,
}
enum Event {
    ShellCommands(String, Vec<crate::app_shell::Kind>),
    ShellInvoked(Result<()>),
    Icon(String, usize),
    Refreshed(Cache, Vec<String>),
    Installed(Result<Manifest>),
    Uninstalled(String, Result<()>),
    CommandFinished(u64, Result<crate::command::CommandResult>),
    UpdateChecked(Result<crate::updater::Check>),
    UpdatePrepared(Result<crate::updater::Prepared>),
    RepairPrepared(Result<crate::updater::Prepared>),
}

struct ResultPanel {
    title: String,
    metadata: String,
    output: String,
    copy: Option<String>,
    terminal: bool,
    error: bool,
}

struct State {
    modern: modern::Modern,
    gesture: Option<crate::gesture::Gesture>,
    sessions: crate::interactive::Sessions,
    plugin_hotkeys: HashMap<i32, (String, String)>,
    paths: Paths,
    settings: Settings,
    cache: Cache,
    index: Vec<SearchEntry>,
    page: Page,
    rows: Vec<Row>,
    input: InputState,
    mode_exit_delete: Option<usize>,
    status: String,
    busy: bool,
    update_busy: bool,
    update_candidate: Option<crate::updater::Candidate>,
    repair_prepared: Option<crate::updater::Prepared>,
    repair_last_try: u64,
    repair_last_probe: u64,
    repair_required: bool,
    update_message: String,
    dialog: bool,
    suppress_edit: bool,
    composing: bool,
    hotkey_ok: bool,
    edit: HWND,
    list: HWND,
    button: HWND,
    menu_hover: bool,
    output: HWND,
    copy_button: HWND,
    output_status: HWND,
    panel: Option<ResultPanel>,
    copied: bool,
    command_directory: PathBuf,
    submitted_command: String,
    command_running: bool,
    command_id: u64,
    command_result: Option<Result<crate::command::CommandResult>>,
    font: HFONT,
    small_font: HFONT,
    search_font: HFONT,
    output_font: HFONT,
    background: HBRUSH,
    scale: f64,
    tx: Sender<Event>,
    rx: Receiver<Event>,
    icons: HashMap<String, HICON>,
    icon_tx: Option<Sender<String>>,
    tray: NOTIFYICONDATAW,
    previous_window: HWND,
    monitor: HMONITOR,
    taskbar_message: u32,
    trace: bool,
}

unsafe fn trace(hwnd: HWND, event: &str) {
    let s = state(hwnd);
    if s.is_null() || !(*s).trace {
        return;
    }
    use std::io::Write;
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open((*s).paths.root.join("window-trace.log"))
    {
        let _ = writeln!(
            file,
            "{:?} {event} visible={} foreground={:?}",
            std::time::SystemTime::now(),
            IsWindowVisible(hwnd),
            GetForegroundWindow()
        );
    }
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
            PostMessageW(existing, WM_SHOW, 0, 0);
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
        let background = CreateSolidBrush(theme::BACKGROUND);
        let mut app = Box::new(State {
            modern: Default::default(),
            gesture: None,
            sessions: Default::default(),
            plugin_hotkeys: HashMap::new(),
            paths,
            settings,
            cache,
            index,
            page: Page::Home,
            rows: vec![],
            input: InputState::default(),
            mode_exit_delete: None,
            status: if errors.is_empty() {
                "输入应用或系统功能 · 拼音 / 首字母也可以".into()
            } else {
                format!("{} 个插件加载失败，输入“设置”查看日志", errors.len())
            },
            busy: false,
            update_busy: false,
            update_candidate: None,
            repair_prepared: None,
            repair_last_try: 0,
            repair_last_probe: now(),
            repair_required: false,
            update_message: "内网优先，连接失败时使用 GitHub".into(),
            dialog: false,
            suppress_edit: false,
            composing: false,
            hotkey_ok: false,
            edit: null_mut(),
            list: null_mut(),
            button: null_mut(),
            menu_hover: false,
            output: null_mut(),
            copy_button: null_mut(),
            output_status: null_mut(),
            panel: None,
            copied: false,
            command_directory: crate::command::working_directory(),
            submitted_command: String::new(),
            command_running: false,
            command_id: 0,
            command_result: None,
            font: null_mut(),
            small_font: null_mut(),
            search_font: null_mut(),
            output_font: null_mut(),
            background,
            scale: GetDpiForSystem() as f64 / 96.0,
            tx,
            rx,
            icons: HashMap::new(),
            icon_tx: None,
            tray: zeroed(),
            previous_window: null_mut(),
            monitor: null_mut(),
            taskbar_message: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
            trace: std::env::var_os("PTOOLS_TRACE").is_some(),
        });
        let module = GetModuleHandleW(null());
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_DROPSHADOW | CS_DBLCLKS,
            lpfnWndProc: Some(window_proc),
            hInstance: module,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: background,
            lpszClassName: class_name.as_ptr(),
            hIcon: application_icon(false),
            hIconSm: application_icon(true),
            ..zeroed()
        };
        if RegisterClassExW(&class) == 0 {
            CloseHandle(mutex);
            return Err(format!("注册窗口失败：{}", GetLastError()));
        }
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            class_name.as_ptr(),
            wide("ptools").as_ptr(),
            WS_POPUP | WS_CLIPCHILDREN,
            100,
            100,
            (660.0 * app.scale) as i32,
            (120.0 * app.scale) as i32,
            null_mut(),
            null_mut(),
            module,
            (&mut *app as *mut State).cast(),
        );
        if hwnd.is_null() {
            CloseHandle(mutex);
            return Err(format!("创建窗口失败：{}", GetLastError()));
        }
        let rounded: u32 = 2;
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            (&rounded as *const u32).cast(),
            4,
        );
        app.hotkey_ok = register_hotkey(hwnd, &app.settings.hotkey);
        if !app.hotkey_ok {
            app.status = format!("{} 已被占用，请进入“设置”更换快捷键", app.settings.hotkey);
        }
        setup_tray(hwnd);
        sync_plugin_hotkeys(hwnd);
        rebuild(hwnd);
        if !hidden {
            show(hwnd);
        }
        start_refresh(hwnd);
        if !smoke {
            start_update_check(hwnd, false);
            SetTimer(hwnd, TIMER_UPDATE, 24 * 60 * 60 * 1000, None);
            SetTimer(hwnd, TIMER_REPAIR, 2000, None);
        }
        if smoke {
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
        for (_, icon) in app.icons.drain() {
            DestroyIcon(icon);
        }
        for font in [app.font, app.small_font, app.search_font, app.output_font] {
            if !font.is_null() {
                DeleteObject(font);
            }
        }
        DeleteObject(background);
        CloseHandle(mutex);
        Ok(())
    }
}

unsafe fn register_hotkey(hwnd: HWND, name: &str) -> bool {
    crate::interactive::hotkey(name).is_some_and(|(modifiers, key)| {
        RegisterHotKey(hwnd, HOTKEY_ID, modifiers | MOD_NOREPEAT, key) != 0
    })
}

unsafe fn sync_plugin_hotkeys(hwnd: HWND) {
    let s = state(hwnd);
    for (id, _) in (*s).plugin_hotkeys.drain() {
        UnregisterHotKey(hwnd, id);
    }
    let (plugins, _) = discover_plugins(&(*s).paths.plugins);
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
    if capture_enabled {
        // Device preparation happens inside the owned child, never on this UI thread.
        let _ = (*s).sessions.prepare_capture(&(*s).paths, &(*s).settings);
    } else {
        (*s).sessions.stop("capture");
    }
    let gesture_enabled = plugins.iter().any(|plugin| {
        plugin.manifest.id == "capture"
            && !(*s).settings.disabled_plugins.contains("capture")
            && plugin
                .manifest
                .actions
                .iter()
                .any(|action| action.id == "quick")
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
    let mut id = 1000;
    for plugin in plugins {
        if (*s).settings.disabled_plugins.contains(&plugin.manifest.id) {
            continue;
        }
        for action in &plugin.manifest.actions {
            let key = format!("{}:{}", plugin.manifest.id, action.id);
            let value = (*s)
                .settings
                .plugin_hotkeys
                .get(&key)
                .map(String::as_str)
                .or(action.hotkey.as_deref());
            if let Some(value) = value.filter(|s| !s.is_empty()) {
                if let Some((mods, vk)) = crate::interactive::hotkey(value) {
                    if RegisterHotKey(hwnd, id, mods, vk) != 0 {
                        (*s).plugin_hotkeys
                            .insert(id, (plugin.manifest.id.clone(), action.id.clone()));
                    } else {
                        (*s).status =
                            format!("{} 的快捷键 {value} 被占用；仍可通过搜索打开", action.title);
                    }
                }
                id += 1;
            }
        }
    }
}

unsafe fn fonts(hwnd: HWND) {
    let s = state(hwnd);
    let mut old = Vec::new();
    for (slot, size, weight, family) in [
        (&raw mut (*s).font, theme::BODY_SIZE, 400, theme::sans()),
        (
            &raw mut (*s).small_font,
            theme::CAPTION_SIZE,
            400,
            theme::sans(),
        ),
        (&raw mut (*s).search_font, 17, 400, theme::sans()),
        (
            &raw mut (*s).output_font,
            theme::CODE_SIZE,
            400,
            theme::mono(),
        ),
    ] {
        old.push(*slot);
        *slot = CreateFontW(
            -px(s, size),
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            theme::TEXT_QUALITY,
            DEFAULT_PITCH as u32,
            wide(family).as_ptr(),
        );
    }
    SendMessageW((*s).edit, WM_SETFONT, (*s).search_font as usize, 1);
    SendMessageW((*s).list, WM_SETFONT, (*s).font as usize, 1);
    SendMessageW((*s).button, WM_SETFONT, (*s).font as usize, 1);
    SendMessageW((*s).copy_button, WM_SETFONT, (*s).font as usize, 1);
    SendMessageW((*s).output_status, WM_SETFONT, (*s).small_font as usize, 1);
    SendMessageW(
        (*s).output,
        WM_SETFONT,
        if (*s).panel.as_ref().is_some_and(|panel| panel.terminal) {
            (*s).output_font as usize
        } else {
            (*s).search_font as usize
        },
        1,
    );
    SendMessageW((*s).list, LB_SETITEMHEIGHT, 0, px(s, 52) as isize);
    for font in old {
        if !font.is_null() {
            DeleteObject(font);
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

unsafe fn show(hwnd: HWND) {
    trace(hwnd, "show");
    let s = state(hwnd);
    let foreground = GetForegroundWindow();
    if foreground != hwnd {
        (*s).previous_window = foreground;
    }
    let mut point: POINT = zeroed();
    GetCursorPos(&mut point);
    let monitor = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
    (*s).monitor = monitor;
    let mut info: MONITORINFO = zeroed();
    info.cbSize = size_of::<MONITORINFO>() as u32;
    GetMonitorInfoW(monitor, &mut info);
    let work = info.rcWork;
    let width = px(s, 760).min(work.right - work.left - 20);
    let mut rect: RECT = zeroed();
    GetWindowRect(hwnd, &mut rect);
    let height = rect.bottom - rect.top;
    SetWindowPos(
        hwnd,
        HWND_TOPMOST,
        work.left + (work.right - work.left - width) / 2,
        work.top + (work.bottom - work.top - height) / 2,
        width,
        height,
        SWP_SHOWWINDOW,
    );
    trace(hwnd, "show-positioned");
    layout(hwnd);
    trace(hwnd, "show-layout");
    SetForegroundWindow(hwnd);
    trace(hwnd, "show-foreground");
    SetFocus((*s).edit);
    trace(hwnd, "show-focused");
    SendMessageW((*s).edit, EM_SETSEL, 0, -1);
    // Reopening an Acrylic window can discard its child surfaces even when
    // their geometry/text is unchanged. Repaint the native controls explicitly.
    RedrawWindow(
        hwnd,
        null(),
        null_mut(),
        RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_NOERASE | RDW_UPDATENOW,
    );
    trace(hwnd, "show-finished");
}

unsafe fn hide(hwnd: HWND, restore: bool) {
    modern::cancel_recording(hwnd);
    trace(hwnd, if restore { "hide-restore" } else { "hide" });
    let previous = (*state(hwnd)).previous_window;
    ShowWindow(hwnd, SW_HIDE);
    if restore && !previous.is_null() && IsWindow(previous) != 0 {
        SetForegroundWindow(previous);
    }
}

unsafe fn sync_control_text(hwnd: HWND, text: *const u16) {
    let mut length = 0;
    if !text.is_null() {
        while *text.add(length) != 0 {
            length += 1;
        }
    }
    if GetWindowTextLengthW(hwnd) as usize == length {
        let mut old = vec![0u16; length + 1];
        let read = GetWindowTextW(hwnd, old.as_mut_ptr(), old.len() as i32) as usize;
        if read == length
            && (length == 0 || old[..length] == *std::slice::from_raw_parts(text, length))
        {
            return;
        }
    }
    SetWindowTextW(hwnd, text);
}
unsafe fn sync_control_font(hwnd: HWND, font: usize) {
    if SendMessageW(hwnd, WM_GETFONT, 0, 0) as usize != font {
        SendMessageW(hwnd, WM_SETFONT, font, 0);
        InvalidateRect(hwnd, null(), 0);
    }
}
unsafe fn sync_control_geometry(
    hwnd: HWND,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    _repaint: i32,
) {
    let mut old = RECT::default();
    GetWindowRect(hwnd, &mut old);
    MapWindowPoints(
        null_mut(),
        GetParent(hwnd),
        (&mut old as *mut RECT).cast(),
        2,
    );
    if old.left == x
        && old.top == y
        && old.right - old.left == width
        && old.bottom - old.top == height
    {
        return;
    }
    MoveWindow(hwnd, x, y, width, height, 0);
    InvalidateRect(hwnd, null(), 0);
    InvalidateRect(GetParent(hwnd), null(), 0);
}
unsafe fn sync_control_visibility(hwnd: HWND, command: i32) {
    let visible = GetWindowLongPtrW(hwnd, GWL_STYLE) & WS_VISIBLE as isize != 0;
    if visible != (command != SW_HIDE) {
        ShowWindow(hwnd, command);
    }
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
    let count = (*s).rows.len().min(7) as i32;
    let width = px(
        s,
        if (*s).page.hotkey_settings() {
            700
        } else {
            760
        },
    )
    .min(work.right - work.left - 20)
    .max(1);
    let logical_height = if (*s).panel.as_ref().is_some_and(|p| p.terminal) {
        594
    } else if (*s).page.hotkey_settings() {
        474
    } else {
        454
    };
    let height = px(s, logical_height)
        .min(work.bottom - work.top - 20)
        .max(1);
    let mut current = RECT::default();
    GetWindowRect(hwnd, &mut current);
    if current.right - current.left != width || current.bottom - current.top != height {
        SetWindowPos(
            hwnd,
            null_mut(),
            work.left + (work.right - work.left - width) / 2,
            work.top + (work.bottom - work.top - height) / 2,
            width,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
    let shape = [width, height, px(s, 16)];
    if (*s).modern.window_shape != Some(shape) {
        theme::floating(hwnd, shape[2]);
        (*s).modern.window_shape = Some(shape);
    }
    position_children(hwnd);
    let quick = (*s).panel.is_some();
    sync_control_visibility(
        (*s).list,
        if !quick && count > 0 {
            SW_SHOWNA
        } else {
            SW_HIDE
        },
    );
    sync_control_visibility((*s).copy_button, SW_HIDE);
    for control in [(*s).output, (*s).output_status] {
        sync_control_visibility(
            control,
            if quick
                && !(control == (*s).output_status
                    && (*s).panel.as_ref().is_some_and(|p| p.terminal))
            {
                SW_SHOWNA
            } else {
                SW_HIDE
            },
        );
    }
    InvalidateRect(hwnd, null(), 0);
}

unsafe fn position_children(hwnd: HWND) {
    let s = state(hwnd);
    let mut r = RECT::default();
    GetClientRect(hwnd, &mut r);
    let split = modern::split(hwnd, r.right);
    let terminal = (*s).panel.as_ref().is_some_and(|p| p.terminal);
    let calc = (*s).panel.as_ref().is_some_and(|p| !p.terminal);
    let settings = (*s).page.hotkey_settings();
    sync_control_font(
        (*s).edit,
        if settings {
            (*s).font
        } else {
            (*s).search_font
        } as usize,
    );
    sync_control_geometry(
        (*s).edit,
        px(
            s,
            if settings {
                138
            } else if calc {
                100
            } else {
                54
            },
        ),
        px(s, 17),
        r.right
            - px(
                s,
                if settings {
                    220
                } else if calc {
                    182
                } else {
                    136
                },
            ),
        px(s, 26),
        1,
    );
    sync_control_geometry(
        (*s).button,
        r.right - px(s, 68),
        px(s, 14),
        px(s, 28),
        px(s, 28),
        1,
    );
    sync_control_geometry(
        (*s).list,
        px(s, if settings { 8 } else { 12 }),
        px(s, if settings { 65 } else { 94 }),
        split - px(s, if settings { 16 } else { 24 }),
        ((r.bottom - px(s, if settings { 109 } else { 138 }))
            / px(s, if settings { 38 } else { 52 })
            * px(s, if settings { 38 } else { 52 }))
        .max(1),
        1,
    );
    SendMessageW(
        (*s).list,
        LB_SETITEMHEIGHT,
        0,
        px(s, if settings { 38 } else { 52 }) as isize,
    );
    sync_control_geometry(
        (*s).output_status,
        px(s, if terminal { 14 } else { 25 }),
        px(s, if terminal { 68 } else { 163 }),
        split - px(s, if terminal { 28 } else { 50 }),
        px(s, 20),
        1,
    );
    sync_control_geometry(
        (*s).output,
        px(s, 25),
        px(s, if terminal { 112 } else { 103 }),
        split - px(s, 50),
        if terminal {
            (r.bottom - px(s, 175)).max(1)
        } else {
            px(s, 58)
        },
        1,
    );
    if calc {
        let format = RECT {
            left: 0,
            top: 0,
            right: split - px(s, 50),
            bottom: px(s, 58),
        };
        SendMessageW(
            (*s).output,
            EM_SETRECT,
            0,
            (&format as *const RECT) as isize,
        );
    }
    modern::sync(hwnd);
    if let Some(panel) = &(*s).panel {
        let mut out = RECT::default();
        GetClientRect((*s).output, &mut out);
        let columns = (out.right as f64 / (6.5 * (*s).scale)).max(1.0) as usize;
        let horizontal = terminal
            && panel.output.lines().any(|l| {
                l.chars()
                    .map(|c| if c.is_ascii() { 1 } else { 2 })
                    .sum::<usize>()
                    > columns
            });
        let lines = ((out.bottom - if horizontal { px(s, 18) } else { 0 }) / px(s, 17).max(1))
            .max(1) as usize;
        ShowScrollBar((*s).output, SB_HORZ, i32::from(horizontal));
        ShowScrollBar(
            (*s).output,
            SB_VERT,
            i32::from(terminal && panel.output.lines().count() > lines),
        );
    }
}

fn command(title: &str, subtitle: &str, badge: &str, action: Action) -> Row {
    Row {
        title: title.into(),
        subtitle: subtitle.into(),
        icon_path: None,
        badge: badge.into(),
        action,
    }
}

fn entry_badge(entry: &Entry) -> &'static str {
    match &entry.target {
        Target::System { id } => match system_command(id).map(|command| &command.location) {
            Some(SystemLocation::Uri(uri)) if uri.starts_with("shell:") => "目录",
            Some(SystemLocation::Uri(_)) => "设置",
            _ => "系统",
        },
        _ => "应用",
    }
}

fn result_panel(state: &State) -> Option<ResultPanel> {
    if !matches!(state.page, Page::Home) {
        return None;
    }
    match state.input.mode {
        InputMode::Search => None,
        InputMode::Calculator => {
            let expression = state.input.text.trim();
            let (output, copy, error) = if expression.is_empty() {
                ("例如：(18 + 2) * 3".into(), None, false)
            } else {
                match crate::calculator::evaluate(expression) {
                    Ok(value) => (
                        if state.settings.calculator_grouping {
                            modern::grouped(&value)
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
                title: if error {
                    "表达式有误"
                } else {
                    "计算结果"
                }
                .into(),
                metadata: "实时计算 · 支持括号、四则运算、幂和取余".into(),
                output,
                copy,
                terminal: false,
                error,
            })
        }
        InputMode::Terminal => {
            let command = state.input.text.trim();
            let mut panel = ResultPanel {
                title: "终端命令".into(),
                metadata: format!("PowerShell · {}", state.command_directory.display()),
                output: "输入命令后按 Enter 执行\n例如：Get-Date 或 ipconfig".into(),
                copy: None,
                terminal: true,
                error: false,
            };
            if state.command_running {
                panel.title = "正在执行".into();
                panel.output = if command == state.submitted_command {
                    "命令正在运行，结果将在这里显示…".into()
                } else {
                    "上一条命令仍在运行，完成后可执行这条命令。".into()
                };
                panel.metadata = "PowerShell · 正在执行".into();
            } else if !command.is_empty() && command == state.submitted_command {
                match &state.command_result {
                    Some(Ok(result)) => {
                        panel.error =
                            result.timed_out || result.truncated || result.exit_code != Some(0);
                        panel.title = if result.timed_out {
                            "执行超时"
                        } else if result.truncated {
                            "输出已截断"
                        } else if panel.error {
                            "命令失败"
                        } else {
                            "命令输出"
                        }
                        .into();
                        let exit = result.exit_code.map_or("—".into(), |code| code.to_string());
                        panel.metadata = format!(
                            "PowerShell · 退出码 {exit} · {} ms{}",
                            result.elapsed.as_millis(),
                            if result.truncated {
                                " · 输出已截断"
                            } else {
                                ""
                            },
                        );
                        panel.output = if result.output.is_empty() {
                            "命令没有输出。".into()
                        } else {
                            result.output.clone()
                        };
                        if result.timed_out {
                            panel.output.push_str("\n\n命令超过 30 秒，已停止运行。");
                        } else if result.truncated {
                            panel
                                .output
                                .push_str("\n\n输出超过 1 MiB，命令已停止运行。");
                        }
                        panel.copy = (!result.output.is_empty()).then(|| result.output.clone());
                    }
                    Some(Err(error)) => {
                        panel.title = "执行失败".into();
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

unsafe fn update_result_panel(hwnd: HWND) {
    let s = state(hwnd);
    let panel = result_panel(&*s);
    if let Some(panel) = &panel {
        let text = panel.output.replace("\r\n", "\n").replace('\n', "\r\n");
        // A refresh event should not reset a user's selection or output scroll position.
        if (*s)
            .panel
            .as_ref()
            .is_none_or(|old| old.output != panel.output)
        {
            SetWindowTextW((*s).output, wide(&text).as_ptr());
        }
        SetWindowTextW((*s).output_status, wide(&panel.metadata).as_ptr());
        EnableWindow((*s).copy_button, i32::from(panel.copy.is_some()));
        SetWindowTextW(
            (*s).copy_button,
            wide(if (*s).copied {
                "已复制 ✓"
            } else {
                "复制结果"
            })
            .as_ptr(),
        );
        SendMessageW(
            (*s).output,
            WM_SETFONT,
            if panel.terminal {
                (*s).output_font
            } else if panel.copy.is_some() {
                (*s).search_font
            } else {
                (*s).font
            } as usize,
            1,
        );
    }
    (*s).panel = panel;
}

#[allow(clippy::needless_borrow)]
unsafe fn rebuild(hwnd: HWND) {
    let s = state(hwnd);
    let hotkey_selection = if (*s).page.hotkey_settings() {
        modern::selected(hwnd).and_then(|row| {
            if let Action::RecordHotkey(target) = row.action {
                Some(target)
            } else {
                None
            }
        })
    } else {
        None
    };
    let plugin_selection = if matches!((*s).page, Page::Plugins) {
        modern::selected(hwnd).and_then(|r| {
            if let Action::Detail(id) = r.action {
                Some(id)
            } else {
                None
            }
        })
    } else {
        None
    };
    update_result_panel(hwnd);
    if (*s).panel.is_some() {
        (*s).rows.clear();
        SendMessageW((*s).list, LB_RESETCONTENT, 0, 0);
        layout(hwnd);
        return;
    }
    let query = (*s).input.text.trim().to_lowercase();
    let mut rows = Vec::new();
    match (*s).page.clone() {
        Page::Home => {
            if !query.is_empty() {
                for i in search(&(*s).index, &query, &(*s).settings, 50) {
                    let hit = (&(*s).index)[i].clone();
                    rows.push(Row {
                        title: hit.entry.title.clone(),
                        subtitle: hit.entry.subtitle.clone(),
                        icon_path: None,
                        badge: entry_badge(&hit.entry).into(),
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
                            action: Action::Launch(Box::new(hit)),
                        });
                    }
                    if rows.len() >= 5 {
                        break;
                    }
                }
            }
            for (keywords, row) in [
                ("更新 update gengxin gx 修复 repair xiufu xf", update_row(s)),
                (
                    "插件 plugins chajian cj",
                    command(
                        "插件管理",
                        "安装、启用、停用和卸载本地插件",
                        "管理",
                        Action::Plugins,
                    ),
                ),
                (
                    "设置 settings shezhi sz",
                    command(
                        "设置",
                        "快捷键、开机启动和数据目录",
                        "设置",
                        Action::Settings,
                    ),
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
                    command(
                        "退出 ptools",
                        "结束程序并释放全局快捷键",
                        "退出",
                        Action::Exit,
                    ),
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
                command("返回搜索", "搜索应用、系统功能或拼音", "←", Action::Home),
                command(
                    "重新扫描应用索引",
                    "应用变更后重新扫描，更新搜索结果",
                    "↻",
                    Action::Refresh,
                ),
                command("插件管理", "安装与管理你的本地插件", "+", Action::Plugins),
                command("设置", "快捷键、开机启动和数据目录", "⚙", Action::Settings),
                update_row(s),
                command("退出 ptools", "结束程序并释放快捷键", "×", Action::Exit),
            ] {
                if query.is_empty() || row.title.to_lowercase().contains(&query) {
                    rows.push(row);
                }
            }
        }
        Page::Plugins => {
            rows.push(command(
                "安装本地插件",
                "选择 .ptplugin / .zip 或插件目录中的 plugin.json",
                "+",
                Action::Install,
            ));
            let (plugins, errors) = discover_plugins(&(*s).paths.plugins);
            for plugin in plugins {
                let id = plugin.manifest.id.clone();
                let enabled = !(*s).settings.disabled_plugins.contains(&id);
                let count = (*s).cache.plugins.get(&id).map_or(0, Vec::len);
                let mut row = command(
                    &plugin.manifest.name,
                    &format!(
                        "{} · {} · {} 个入口",
                        plugin.manifest.version,
                        if enabled { "已启用" } else { "已停用" },
                        count
                    ),
                    "插件",
                    Action::Detail(id),
                );
                // Resolve once while rebuilding, never read manifests during painting.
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
                if query.is_empty() || row.title.to_lowercase().contains(&query) {
                    rows.push(row);
                }
            }
            if !errors.is_empty() {
                (*s).status = format!("{} 个插件无效；打开数据目录检查清单", errors.len());
            }
            rows.push(command("返回搜索", "Esc 也可返回", "←", Action::Home));
        }
        Page::Plugin(id) => {
            if let Ok(plugin) = load_plugin(&(*s).paths.plugins.join(&id)) {
                for action in plugin.manifest.actions {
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
                        if current.is_empty() {
                            "未绑定"
                        } else {
                            &current
                        },
                        "热键",
                        Action::RecordHotkey(modern::HotkeyTarget::Plugin(id.clone(), action.id)),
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
                        let subtitle = if current.is_empty() {
                            "未绑定"
                        } else {
                            current
                        };
                        if query.is_empty()
                            || format!("{title} 截图内 {subtitle}")
                                .to_lowercase()
                                .contains(&query)
                        {
                            rows.push(command(
                                title,
                                subtitle,
                                "截图内",
                                Action::RecordHotkey(modern::HotkeyTarget::CaptureLocal(
                                    key.into(),
                                )),
                            ));
                        }
                    }
                }
            }
        }
        Page::Settings => {
            rows.push(update_row(s));
            rows.push(command(
                if (*s).settings.auto_update_check {
                    "自动检查更新：已开启"
                } else {
                    "自动检查更新：已关闭"
                },
                "启动时及每 24 小时检查；安装前由你点击更新",
                if (*s).settings.auto_update_check {
                    "开启"
                } else {
                    "关闭"
                },
                Action::ToggleUpdateCheck,
            ));
            rows.push(command(
                "唤醒搜索框",
                &(*s).settings.hotkey,
                "热键",
                Action::RecordHotkey(modern::HotkeyTarget::Search),
            ));
            rows.push(command(
                "命令模式唤醒",
                if (&(*s).settings.command_hotkey).is_empty() {
                    "尚未设置"
                } else {
                    &(*s).settings.command_hotkey
                },
                "热键",
                Action::RecordHotkey(modern::HotkeyTarget::Command),
            ));
            {
                let (plugins, _) = discover_plugins(&(*s).paths.plugins);
                for plugin in plugins {
                    rows.push(command(
                        &format!("{} · 快捷键", plugin.manifest.name),
                        "单独管理此插件的工具快捷键",
                        "热键",
                        Action::Detail(plugin.manifest.id),
                    ));
                }
            }
            for hotkey in ["Alt+Space", "Ctrl+Alt+Space", "Ctrl+Space"] {
                let current = (*s).settings.hotkey == hotkey;
                rows.push(command(
                    &format!("快捷键：{hotkey}"),
                    if current {
                        if (*s).hotkey_ok {
                            "当前快捷键"
                        } else {
                            "当前快捷键注册失败，请选择其他组合"
                        }
                    } else {
                        "按回车切换；冲突时保留原设置"
                    },
                    if current { "当前" } else { "切换" },
                    Action::SetHotkey(hotkey.into()),
                ));
            }
            rows.push(command(
                if autostart_enabled() {
                    "关闭开机启动"
                } else {
                    "开启开机启动"
                },
                "仅当前用户，无需管理员权限",
                "启动",
                Action::Autostart,
            ));
            rows.push(command(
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
                "目录",
                Action::OpenData,
            ));
            rows.push(command(
                "查看刷新日志",
                "记录最近一次刷新中的警告和错误",
                "日志",
                Action::OpenLog,
            ));
            rows.push(command(
                "清空使用记录",
                "重置最近使用与使用频率排序",
                "清空",
                Action::ResetHistory,
            ));
            rows.push(command("返回搜索", "Esc 也可返回", "←", Action::Home));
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
    let titles_changed = (*s)
        .rows
        .iter()
        .map(|r| &r.title)
        .ne(rows.iter().map(|r| &r.title));
    (*s).rows = rows;
    let was_visible = GetWindowLongPtrW((*s).list, GWL_STYLE) & WS_VISIBLE as isize != 0;
    if titles_changed {
        if was_visible {
            SendMessageW((*s).list, WM_SETREDRAW, 0, 0);
        }
        SendMessageW((*s).list, LB_RESETCONTENT, 0, 0);
        let titles: Vec<_> = (*s).rows.iter().map(|r| wide(&r.title)).collect();
        for title in titles {
            SendMessageW((*s).list, LB_ADDSTRING, 0, title.as_ptr() as isize);
        }
        if was_visible {
            SendMessageW((*s).list, WM_SETREDRAW, 1, 0);
        }
    }
    if !(*s).rows.is_empty() {
        let selection = plugin_selection
            .and_then(|id| {
                (&(*s).rows)
                    .iter()
                    .position(|row| matches!(&row.action, Action::Detail(found) if found == &id))
            })
            .or_else(|| {
                hotkey_selection.and_then(|target| {
                    (&(*s).rows).iter().position(
                        |row| matches!(&row.action,Action::RecordHotkey(found) if *found==target),
                    )
                })
            })
            .unwrap_or(0);
        SendMessageW((*s).list, LB_SETCURSEL, selection, 0);
    }
    layout(hwnd);
    RedrawWindow((*s).list, null(), null_mut(), RDW_INVALIDATE | RDW_NOERASE);
}

unsafe fn sync_input_control(hwnd: HWND) {
    let s = state(hwnd);
    let cue = match (*s).input.mode {
        InputMode::Search => "搜索应用，= 计算，> 运行命令",
        InputMode::Calculator => "输入算式，如 1 + 2 * 3",
        InputMode::Terminal => "输入命令，如 Get-Date",
    };
    (*s).suppress_edit = true;
    SetWindowTextW((*s).edit, wide(&(*s).input.text).as_ptr());
    SendMessageW((*s).edit, EM_SETCUEBANNER, 1, wide(cue).as_ptr() as isize);
    SendMessageW((*s).edit, EM_SETSEL, usize::MAX, -1);
    (*s).suppress_edit = false;
}

unsafe fn leave_input_mode(hwnd: HWND) -> bool {
    let s = state(hwnd);
    if !(*s).input.leave_mode() {
        return false;
    }
    (*s).copied = false;
    sync_input_control(hwnd);
    rebuild(hwnd);
    if IsWindowVisible(hwnd) != 0 {
        SetFocus((*s).edit);
    }
    true
}

unsafe fn navigate(hwnd: HWND, page: Page) {
    let s = state(hwnd);
    let cue = match &page {
        Page::Home => "搜索应用，= 计算，> 运行命令",
        Page::Menu => "菜单",
        Page::Plugins => "插件管理",
        Page::Plugin(_) => "搜索此插件的动作或快捷键…",
        Page::Settings => "搜索热键、动作或指令…",
    };
    (*s).page = page;
    (*s).input.reset();
    (*s).mode_exit_delete = None;
    (*s).suppress_edit = true;
    SetWindowTextW((*s).edit, wide("").as_ptr());
    SendMessageW((*s).edit, EM_SETCUEBANNER, 1, wide(cue).as_ptr() as isize);
    (*s).suppress_edit = false;
    rebuild(hwnd);
    InvalidateRect((*s).button, null(), 0);
    // A hidden child must never receive focus: SetFocus can activate its hidden parent
    // and steal focus back from the application we have just launched.
    if IsWindowVisible(hwnd) != 0 {
        SetFocus((*s).edit);
    }
}

unsafe fn start_refresh(hwnd: HWND) {
    let s = state(hwnd);
    if (*s).busy {
        return;
    }
    (*s).busy = true;
    (*s).status = "正在后台刷新应用…".into();
    modern::sync(hwnd);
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
        let _ = tx.send(Event::Refreshed(cache, errors));
        PostMessageW(window as HWND, WM_WORK, 0, 0);
    });
    InvalidateRect(hwnd, null(), 0);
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
    SetFocus((*s).edit);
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

#[allow(clippy::needless_borrow)]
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
    let selected = SendMessageW((*s).list, LB_GETCURSEL, 0, 0);
    if selected < 0 {
        return;
    }
    let Some(row) = (&(*s).rows).get(selected as usize).cloned() else {
        return;
    };
    act(hwnd, row.action);
}

unsafe fn copy_result(hwnd: HWND) {
    let s = state(hwnd);
    let Some(text) = (*s)
        .panel
        .as_ref()
        .and_then(|panel| panel.copy.as_ref())
        .cloned()
    else {
        return;
    };
    modern::remember_calculation(hwnd);
    let value = wide(&text);
    let memory = GlobalAlloc(GMEM_MOVEABLE, value.len() * size_of::<u16>());
    let error = if memory.is_null() {
        Some("无法分配剪贴板内存")
    } else {
        let buffer = GlobalLock(memory);
        if buffer.is_null() {
            GlobalFree(memory);
            Some("无法访问剪贴板内存")
        } else {
            std::ptr::copy_nonoverlapping(value.as_ptr(), buffer.cast(), value.len());
            GlobalUnlock(memory);
            if OpenClipboard(hwnd) == 0 {
                GlobalFree(memory);
                Some("剪贴板正被占用，请再试一次")
            } else {
                let copied = EmptyClipboard() != 0 && !SetClipboardData(13, memory).is_null();
                CloseClipboard();
                if copied {
                    None
                } else {
                    GlobalFree(memory);
                    Some("复制失败，请再试一次")
                }
            }
        }
    };
    if let Some(error) = error {
        SetWindowTextW((*s).output_status, wide(error).as_ptr());
    } else {
        (*s).copied = true;
        SetWindowTextW((*s).copy_button, wide("已复制 ✓").as_ptr());
    }
    InvalidateRect(hwnd, null(), 0);
}

unsafe fn start_command(hwnd: HWND) {
    let s = state(hwnd);
    if (*s).command_running {
        return;
    }
    if (*s).input.mode != InputMode::Terminal {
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

unsafe fn update_row(s: *mut State) -> Row {
    let title = if (*s).update_busy {
        if (*s).repair_required {
            "正在修复…".into()
        } else {
            "正在处理更新…".into()
        }
    } else if let Some(candidate) = &(*s).update_candidate {
        format!("更新到 {}", candidate.version)
    } else {
        if (*s).repair_required {
            "修复程序".into()
        } else {
            "检查更新".into()
        }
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
    (*s).update_message = "正在检查：内网优先，GitHub 备用…".into();
    let settings = (*s).settings.clone();
    let tx = (*s).tx.clone();
    let window = hwnd as usize;
    std::thread::spawn(move || {
        let result = crate::updater::check(&settings, env!("CARGO_PKG_VERSION"));
        let _ = tx.send(Event::UpdateChecked(result));
        PostMessageW(window as HWND, WM_WORK, 0, 0);
    });
    rebuild(hwnd);
}

unsafe fn act(hwnd: HWND, action: Action) {
    let s = state(hwnd);
    match action {
        Action::Update => {
            if (*s).update_busy {
                return;
            }
            if let Some(candidate) = (*s).update_candidate.clone() {
                if (*s).busy || (*s).command_running {
                    alert(hwnd, "请等待当前任务完成后再更新。", false);
                    return;
                }
                if !alert(
                    hwnd,
                    &format!(
                        "更新到 {}？\n\n下载并校验完整软件包后，ptools 将关闭截图和贴图窗口并重新启动。配置和历史会保留。",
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
                hide(hwnd, false);
                if let Err(e) =
                    (*s).sessions
                        .invoke(&(*s).paths, &(*s).settings, &item.plugin_id, action)
                {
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
            // Hide before launch so focus loss from the launched application cannot restore a stale foreground window.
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
        Action::RecordHotkey(target) => modern::record(hwnd, target),
        Action::Home => navigate(hwnd, Page::Home),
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
            if let Err(e) = set_autostart(!autostart_enabled(), &(*s).paths) {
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
            if !(*s).settings.disabled_plugins.remove(&id) {
                (*s).sessions.stop(&id);
                (*s).settings.disabled_plugins.insert(id);
            }
            sync_plugin_hotkeys(hwnd);
            save_settings(hwnd);
            (*s).index = build_index(&(*s).cache, &(*s).settings);
            rebuild(hwnd);
            start_refresh(hwnd);
        }
        Action::Install => {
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
            let paths = (*s).paths.clone();
            let tx = (*s).tx.clone();
            let window = hwnd as usize;
            std::thread::spawn(move || {
                let result = crate::bundled::install(&path, &paths);
                let _ = tx.send(Event::Installed(result));
                PostMessageW(window as HWND, WM_WORK, 0, 0);
            });
            InvalidateRect(hwnd, null(), 0);
        }
        Action::Uninstall(id) => {
            if (*s).busy {
                alert(hwnd, "正在刷新或安装插件，请完成后重试。", false);
                return;
            }
            if !alert(hwnd, "卸载此插件并移除它提供的全部搜索入口？", true) {
                return;
            }
            (*s).busy = true;
            (*s).sessions.stop(&id);
            (*s).status = "正在卸载插件…".into();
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

unsafe fn autostart_enabled() -> bool {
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
    let result = RegQueryValueExW(
        key,
        wide("ptools").as_ptr(),
        null(),
        null_mut(),
        null_mut(),
        null_mut(),
    );
    RegCloseKey(key);
    result == 0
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

unsafe fn handle_events(hwnd: HWND) {
    let s = state(hwnd);
    let events: Vec<_> = (*s).rx.try_iter().collect();
    for event in events {
        if matches!(
            &event,
            Event::Refreshed(_, _) | Event::Installed(_) | Event::Uninstalled(_, _)
        ) {
            (*s).busy = false;
        }
        match event {
            Event::ShellCommands(id, commands) => {
                modern::shell_commands_ready(hwnd, id, commands);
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
            Event::Icon(path, icon) => {
                (*s).icons.insert(path, icon as HICON);
                InvalidateRect((*s).list, null(), 0);
            }
            Event::Refreshed(cache, errors) => {
                (*s).cache = cache;
                (*s).index = build_index(&(*s).cache, &(*s).settings);
                (*s).status = if !(*s).hotkey_ok {
                    format!("{} 已被占用，输入“设置”更换", (*s).settings.hotkey)
                } else if errors.is_empty() {
                    format!("{} 个启动入口 · 输入“插件”或“设置”管理", (*s).index.len())
                } else {
                    format!(
                        "{} 个入口 · {} 条刷新警告，设置中查看日志",
                        (*s).index.len(),
                        errors.len()
                    )
                };
                rebuild(hwnd);
                sync_plugin_hotkeys(hwnd);
            }
            Event::Installed(result) => match result {
                Ok(manifest) => {
                    (*s).settings.disabled_plugins.remove(&manifest.id);
                    save_settings(hwnd);
                    sync_plugin_hotkeys(hwnd);
                    navigate(hwnd, Page::Plugins);
                    start_refresh(hwnd);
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
                    sync_plugin_hotkeys(hwnd);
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

unsafe fn draw_text(dc: HDC, text: &str, mut rect: RECT, font: HFONT, rgb: u32, flags: u32) {
    let old = SelectObject(dc, font);
    SetBkMode(dc, TRANSPARENT as i32);
    SetTextColor(dc, rgb);
    let text = wide(text);
    theme::draw_text(
        dc,
        text.as_ptr(),
        (text.len() - 1) as i32,
        &mut rect,
        DT_NOPREFIX | flags,
    );
    SelectObject(dc, old);
}

unsafe fn app_icon(hwnd: HWND, s: *mut State, row: &Row) -> HICON {
    let path = if let Some(path) = &row.icon_path {
        path.clone()
    } else if let Action::Launch(entry) = &row.action {
        match &entry.entry.target {
            Target::Path { path } => path.clone(),
            Target::System { id } => {
                let Some(command) = system_command(id) else {
                    return null_mut();
                };
                if !matches!(command.location, SystemLocation::File(_)) {
                    return null_mut();
                }
                let Ok(path) = command.resolve() else {
                    return null_mut();
                };
                path
            }
            _ => return null_mut(),
        }
    } else {
        return null_mut();
    };
    // current_exe/portable paths can use the extended local namespace. They
    // are local files, while extended UNC paths must still avoid Shell queries.
    let path = path
        .strip_prefix("\\\\?\\")
        .filter(|value| {
            !value
                .get(..4)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("UNC\\"))
        })
        .unwrap_or(&path)
        .to_owned();
    if let Some(icon) = (*s).icons.get(&path) {
        return *icon;
    }
    if (*s).icons.len() >= MAX_ICONS {
        return null_mut();
    }
    // Network paths use the generic icon. Shell extensions are queried away from the UI thread.
    if path.starts_with("\\\\") {
        return null_mut();
    }
    (*s).icons.insert(path.clone(), null_mut());
    if let Some(tx) = &(*s).icon_tx
        && tx.send(path.clone()).is_ok()
    {
        return null_mut();
    }
    let (tx, rx) = mpsc::channel::<String>();
    let events = (*s).tx.clone();
    let window = hwnd as usize;
    let _ = tx.send(path.clone());
    (*s).icon_tx = Some(tx);
    std::thread::spawn(move || {
        let initialized = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) >= 0;
        while let Ok(path) = rx.recv_timeout(std::time::Duration::from_millis(500)) {
            let mut info: SHFILEINFOW = zeroed();
            let result = SHGetFileInfoW(
                wide(&path.replace('/', "\\")).as_ptr(),
                0,
                &mut info,
                size_of::<SHFILEINFOW>() as u32,
                SHGFI_ICON | SHGFI_LARGEICON,
            );
            let icon = if result == 0 { null_mut() } else { info.hIcon };
            if events.send(Event::Icon(path, icon as usize)).is_err() {
                if !icon.is_null() {
                    DestroyIcon(icon);
                }
                break;
            }
            PostMessageW(window as HWND, WM_WORK, 0, 0);
        }
        if initialized {
            CoUninitialize();
        }
    });
    null_mut()
}

fn row_display_title(row: &Row) -> &str {
    match &row.action {
        Action::RecordHotkey(modern::HotkeyTarget::Search) => "唤醒搜索框",
        Action::RecordHotkey(modern::HotkeyTarget::Command) => "命令模式唤醒",
        Action::RecordHotkey(modern::HotkeyTarget::Plugin(plugin, action))
            if plugin == "capture" =>
        {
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

#[allow(clippy::needless_borrow)]
unsafe fn draw_row(hwnd: HWND, draw: &DRAWITEMSTRUCT) {
    let s = state(hwnd);
    let Some(row) = (&(*s).rows).get(draw.itemID as usize).cloned() else {
        return;
    };
    let buffer = theme::GlassPaint::region(draw.hwndItem, draw.hDC, draw.rcItem);
    let draw = DRAWITEMSTRUCT {
        hDC: buffer.dc(),
        ..*draw
    };
    let selected = draw.itemState & ODS_SELECTED != 0;
    let rect = draw.rcItem;
    theme::fill(draw.hDC, &rect, theme::BACKGROUND);
    if selected {
        theme::rounded(
            draw.hDC,
            RECT {
                top: rect.top + px(s, 2),
                bottom: rect.bottom - px(s, 2),
                ..rect
            },
            px(s, 6),
            theme::SELECTION,
            None,
        );
    }
    let icon = app_icon(hwnd, s, &row);
    let menu_icon = if matches!((*s).page, Page::Menu) {
        match &row.action {
            Action::Home => Some("search"),
            Action::Refresh => Some("refresh"),
            Action::Plugins => Some("plugins"),
            Action::Settings => Some("settings"),
            Action::Update => Some("download"),
            Action::Exit => Some("power"),
            _ => None,
        }
    } else if matches!((*s).page, Page::Plugins) {
        match &row.action {
            Action::Detail(_) => Some("plugins"),
            Action::Install => Some("folder"),
            Action::Home => Some("search"),
            _ => None,
        }
    } else {
        None
    };
    let has_icon = !icon.is_null() || menu_icon.is_some();
    if !icon.is_null() {
        let top = rect.top + (rect.bottom - rect.top - px(s, 28)) / 2;
        let _ink = theme::Ink::new(
            draw.hDC,
            RECT {
                left: rect.left + px(s, 14),
                top,
                right: rect.left + px(s, 42),
                bottom: top + px(s, 28),
            },
        );
        DrawIconEx(
            draw.hDC,
            rect.left + px(s, 14),
            rect.top + (rect.bottom - rect.top - px(s, 28)) / 2,
            icon,
            px(s, 28),
            px(s, 28),
            0,
            null_mut(),
            DI_NORMAL,
        );
    } else if let Some(kind) = menu_icon {
        let top = rect.top + (rect.bottom - rect.top - px(s, 24)) / 2;
        theme::icon(
            draw.hDC,
            RECT {
                left: rect.left + px(s, 16),
                top,
                right: rect.left + px(s, 40),
                bottom: top + px(s, 24),
            },
            kind,
            if matches!(row.action, Action::Exit) {
                theme::DANGER
            } else if selected {
                theme::ACCENT
            } else {
                theme::MUTED
            },
        );
    }
    let secondary = modern::path(&row).or_else(|| {
        (matches!((*s).page, Page::Plugins) && matches!(row.action, Action::Detail(_)))
            .then(|| row.subtitle.clone())
    });
    let is_setting = (*s).page.hotkey_settings();
    let setting_key = match row.action {
        Action::RecordHotkey(_) => row.subtitle.split('·').next().unwrap_or("").trim(),
        Action::Detail(_) => "管理",
        _ => "",
    };
    let binding_width = if is_setting
        && matches!(row.action, Action::RecordHotkey(_))
        && modern::binding_set(setting_key)
    {
        let font = modern::font(hwnd, theme::KEY_SIZE, 500, true);
        let previous = SelectObject(draw.hDC, font);
        let value = wide(setting_key);
        let mut extent = SIZE::default();
        GetTextExtentPoint32W(
            draw.hDC,
            value.as_ptr(),
            value.len() as i32 - 1,
            &mut extent,
        );
        SelectObject(draw.hDC, previous);
        DeleteObject(font);
        Some(extent.cx + px(s, 26))
    } else {
        None
    };
    let display = row_display_title(&row);
    let title_rect = RECT {
        left: rect.left + px(s, if has_icon { 58 } else { 24 }),
        top: if secondary.is_some() {
            rect.top + px(s, 6)
        } else {
            rect.top
        },
        right: rect.right
            - binding_width.unwrap_or_else(|| {
                px(
                    s,
                    if is_setting && !setting_key.is_empty() {
                        if matches!(row.action, Action::RecordHotkey(_)) {
                            118
                        } else {
                            54
                        }
                    } else {
                        20
                    },
                )
            }),
        bottom: if secondary.is_some() {
            rect.top + px(s, 28)
        } else {
            rect.bottom
        },
    };
    draw_text(
        draw.hDC,
        display,
        title_rect,
        (*s).font,
        if is_setting && selected {
            theme::ACCENT
        } else {
            theme::TEXT
        },
        DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
    );
    if let Some(location) = secondary {
        draw_text(
            draw.hDC,
            &location,
            RECT {
                left: title_rect.left,
                top: rect.top + px(s, 28),
                right: title_rect.right,
                bottom: rect.bottom - px(s, 6),
            },
            (*s).small_font,
            theme::MUTED,
            DT_SINGLELINE | DT_VCENTER | DT_PATH_ELLIPSIS,
        );
    }
    if (*s).page.hotkey_settings() && !setting_key.is_empty() {
        let key = setting_key;
        let bound = matches!(row.action, Action::RecordHotkey(_)) && modern::binding_set(key);
        let mut rr = RECT {
            left: rect.right - px(s, 130),
            top: rect.top,
            right: rect.right - px(s, 10),
            bottom: rect.bottom,
        };
        if bound {
            let f = modern::font(hwnd, theme::KEY_SIZE, 500, true);
            let old = SelectObject(draw.hDC, f);
            let value = wide(key);
            let mut size = SIZE::default();
            GetTextExtentPoint32W(draw.hDC, value.as_ptr(), value.len() as i32 - 1, &mut size);
            SelectObject(draw.hDC, old);
            let cap = RECT {
                left: rr.right - size.cx - px(s, 16),
                top: rr.top + px(s, 8),
                right: rr.right,
                bottom: rr.bottom - px(s, 8),
            };
            theme::rounded(draw.hDC, cap, px(s, 4), theme::SURFACE, None);
            rr.left = cap.left + px(s, 6);
            rr.right -= px(s, 6);
            draw_text(
                draw.hDC,
                key,
                rr,
                f,
                theme::MUTED,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            DeleteObject(f);
        } else {
            draw_text(
                draw.hDC,
                key,
                rr,
                (*s).small_font,
                theme::MUTED,
                DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
        }
    }
}

unsafe fn paint(hwnd: HWND) {
    modern::paint(hwnd, None);
}

unsafe fn menu(hwnd: HWND) {
    modern::menu(hwnd);
}

unsafe fn tray_menu(hwnd: HWND) {
    let s = state(hwnd);
    let popup = CreatePopupMenu();
    if popup.is_null() {
        return;
    }
    let dpi = GetDpiForWindow(hwnd);
    theme::menu_item(
        popup,
        2,
        "开机自启动",
        "refresh",
        autostart_enabled(),
        true,
        false,
        dpi,
        false,
    );
    theme::menu_item(
        popup,
        4,
        "设置…",
        "settings",
        false,
        true,
        false,
        dpi,
        false,
    );
    let update = update_row(s);
    theme::menu_item(
        popup,
        3,
        &update.title,
        "refresh",
        false,
        !(*s).update_busy,
        false,
        dpi,
        false,
    );
    AppendMenuW(popup, MF_SEPARATOR, 0, null());
    theme::menu_item(
        popup,
        1,
        "退出 ptools",
        "close",
        false,
        true,
        true,
        dpi,
        false,
    );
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
    // Let the shell dismiss the menu reliably on subsequent tray clicks.
    PostMessageW(hwnd, WM_NULL, 0, 0);
    match selected {
        4 => {
            navigate(hwnd, Page::Settings);
            show(hwnd);
        }
        1 => act(hwnd, Action::Exit),
        2 => act(hwnd, Action::Autostart),
        3 => {
            navigate(hwnd, Page::Settings);
            show(hwnd);
            act(hwnd, Action::Update);
        }
        _ => {}
    }
}

unsafe fn draw_menu_button(hwnd: HWND, draw: &DRAWITEMSTRUCT) {
    let s = state(hwnd);
    let active = matches!((*s).page, Page::Menu);
    theme::fill(draw.hDC, &draw.rcItem, theme::BACKGROUND);
    let brush = CreateSolidBrush(if active || draw.itemState & ODS_SELECTED != 0 {
        theme::SELECTION
    } else if (*s).menu_hover {
        theme::RAISED
    } else {
        theme::BACKGROUND
    });
    let old_brush = SelectObject(draw.hDC, brush);
    let old_pen = SelectObject(draw.hDC, GetStockObject(NULL_PEN));
    let r = draw.rcItem;
    RoundRect(
        draw.hDC,
        r.left,
        r.top,
        r.right,
        r.bottom,
        px(s, 10),
        px(s, 10),
    );
    SelectObject(draw.hDC, old_brush);
    DeleteObject(brush);
    let ink = CreateSolidBrush(if active {
        theme::ACCENT
    } else {
        theme::DISABLED
    });
    let old_brush = SelectObject(draw.hDC, ink);
    let cy = (r.top + r.bottom) / 2;
    for offset in [-7, 0, 7] {
        let cx = (r.left + r.right) / 2 + px(s, offset);
        Ellipse(
            draw.hDC,
            cx - px(s, 2),
            cy - px(s, 2),
            cx + px(s, 2),
            cy + px(s, 2),
        );
    }
    SelectObject(draw.hDC, old_brush);
    SelectObject(draw.hDC, old_pen);
    DeleteObject(ink);
}

unsafe extern "system" fn button_proc(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    _id: usize,
    parent: usize,
) -> LRESULT {
    if modern::key(parent as HWND, msg, w, l) {
        return 0;
    }
    if refresh_shortcut(parent as HWND, msg, w, l) {
        return 0;
    }
    let s = state(parent as HWND);
    if !s.is_null() {
        if msg == WM_MOUSEMOVE && !(*s).menu_hover {
            (*s).menu_hover = true;
            let mut tracking = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            TrackMouseEvent(&mut tracking);
            InvalidateRect(hwnd, null(), 0);
        } else if msg == WM_MOUSELEAVE {
            (*s).menu_hover = false;
            InvalidateRect(hwnd, null(), 0);
        }
    }
    DefSubclassProc(hwnd, msg, w, l)
}

unsafe fn refresh_shortcut(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> bool {
    let s = state(hwnd);
    if s.is_null()
        || (*s).composing
        || GetKeyState(VK_CONTROL as i32) >= 0
        || GetKeyState(VK_MENU as i32) < 0
        || GetKeyState(VK_SHIFT as i32) < 0
    {
        return false;
    }
    if msg == WM_KEYDOWN && w == 0x52 {
        if l & (1 << 30) == 0 {
            PostMessageW(hwnd, WM_REFRESH_ACTION, 0, 0);
        }
        true
    } else {
        msg == WM_CHAR && w == 0x12
    }
}

unsafe extern "system" fn list_proc(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    _id: usize,
    parent: usize,
) -> LRESULT {
    if modern::key(parent as HWND, msg, w, l) {
        return 0;
    }
    if refresh_shortcut(parent as HWND, msg, w, l) {
        return 0;
    }
    DefSubclassProc(hwnd, msg, w, l)
}

unsafe fn result_copy_shortcut(hwnd: HWND, msg: u32, w: WPARAM) -> bool {
    let s = state(hwnd);
    if (*s).panel.is_none()
        || (*s).composing
        || GetKeyState(VK_CONTROL as i32) >= 0
        || GetKeyState(VK_SHIFT as i32) >= 0
        || GetKeyState(VK_MENU as i32) < 0
    {
        return false;
    }
    if msg == WM_KEYDOWN && w == 0x43 {
        copy_result(hwnd);
        true
    } else {
        // TranslateMessage emits Ctrl+C after WM_KEYDOWN; keep the input's
        // native copy action from replacing the result just put on the clipboard.
        msg == WM_CHAR && w == 3
    }
}

unsafe extern "system" fn result_control_proc(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    _id: usize,
    parent: usize,
) -> LRESULT {
    let parent = parent as HWND;
    if refresh_shortcut(parent, msg, w, l) {
        return 0;
    }
    if modern::key(parent, msg, w, l) {
        return 0;
    }
    if result_copy_shortcut(parent, msg, w) {
        return 0;
    }
    match msg {
        WM_KEYDOWN if w == VK_ESCAPE as usize => {
            if l & (1 << 30) == 0 {
                PostMessageW(parent, WM_KEY_ACTION, w, 0);
            }
            return 0;
        }
        WM_KEYDOWN if w == VK_TAB as usize => {
            menu(parent);
            return 0;
        }
        WM_KEYDOWN if w == VK_RETURN as usize => {
            if l & (1 << 30) == 0 {
                copy_result(parent);
            }
            return 0;
        }
        WM_KEYDOWN if w == 0x41 && GetKeyState(VK_CONTROL as i32) < 0 => {
            SendMessageW(hwnd, EM_SETSEL, 0, -1);
            return 0;
        }
        WM_CHAR if [VK_RETURN as usize, VK_TAB as usize, VK_ESCAPE as usize].contains(&w) => {
            return 0;
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, w, l)
}

unsafe extern "system" fn edit_proc(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    _id: usize,
    parent: usize,
) -> LRESULT {
    let parent = parent as HWND;
    let s = state(parent);
    if s.is_null() {
        return DefSubclassProc(hwnd, msg, w, l);
    }
    if modern::key(parent, msg, w, l) {
        return 0;
    }
    if result_copy_shortcut(parent, msg, w) {
        return 0;
    }
    if refresh_shortcut(parent, msg, w, l) {
        return 0;
    }
    match msg {
        WM_IME_STARTCOMPOSITION => {
            (*s).composing = true;
        }
        WM_IME_ENDCOMPOSITION => {
            (*s).composing = false;
        }
        WM_KEYUP if (*s).mode_exit_delete == Some(w) => {
            (*s).mode_exit_delete = None;
        }
        WM_KEYDOWN if !(*s).composing => {
            // A held Enter cannot rerun a command; a held Esc only goes back once.
            if [VK_RETURN as usize, VK_ESCAPE as usize].contains(&w) && l & (1 << 30) != 0 {
                return 0;
            }
            if [VK_BACK as usize, VK_DELETE as usize].contains(&w) {
                if l & (1 << 30) == 0 {
                    (*s).mode_exit_delete = None;
                } else if (*s).mode_exit_delete == Some(w) {
                    return 0;
                }
                let empty_tool = {
                    let input = &(*s).input;
                    input.mode != InputMode::Search && input.text.is_empty()
                };
                if empty_tool {
                    leave_input_mode(parent);
                    // Swallow the translated Backspace character and held-key
                    // repeats, which otherwise delete the restored search text.
                    (*s).mode_exit_delete = Some(w);
                    return 0;
                }
            }
            if GetKeyState(VK_CONTROL as i32) < 0
                && GetKeyState(VK_MENU as i32) >= 0
                && [0x4A, 0x4B].contains(&w)
            {
                let direction = if w == 0x4A { VK_DOWN } else { VK_UP };
                PostMessageW(parent, WM_KEY_ACTION, direction as usize, 0);
                return 0;
            }
            if [
                VK_RETURN as usize,
                VK_ESCAPE as usize,
                VK_UP as usize,
                VK_DOWN as usize,
                VK_TAB as usize,
            ]
            .contains(&w)
            {
                PostMessageW(parent, WM_KEY_ACTION, w, 0);
                return 0;
            }
            if w == 0x41 && GetKeyState(VK_CONTROL as i32) < 0 {
                SendMessageW(hwnd, EM_SETSEL, 0, -1);
                return 0;
            }
        }
        WM_CHAR
            if !(*s).composing
                && [VK_BACK as usize, 0x7F].contains(&w)
                && (*s).mode_exit_delete == Some(VK_BACK as usize) =>
        {
            return 0;
        }
        WM_CHAR
            if !(*s).composing
                // TranslateMessage produces LF / VT for Ctrl+J / Ctrl+K.
                && [VK_RETURN as usize, VK_ESCAPE as usize, VK_TAB as usize, 0x0A, 0x0B]
                    .contains(&w) =>
        {
            return 0;
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, w, l)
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
    if let Some(result) = modern::message(hwnd, msg, w, l) {
        return result;
    }
    if modern::key(hwnd, msg, w, l) {
        return 0;
    }
    if refresh_shortcut(hwnd, msg, w, l) {
        return 0;
    }
    if msg == (*s).taskbar_message {
        setup_tray(hwnd);
        return 0;
    }
    match msg {
        WM_CREATE => {
            let module = GetModuleHandleW(null());
            (*s).edit = CreateWindowExW(
                0,
                wide("EDIT").as_ptr(),
                wide("").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | ES_AUTOHSCROLL as u32,
                56,
                24,
                500,
                34,
                hwnd,
                EDIT_ID as HMENU,
                module,
                null(),
            );
            (*s).list = CreateWindowExW(
                0,
                wide("LISTBOX").as_ptr(),
                null(),
                WS_CHILD
                    | WS_VISIBLE
                    | WS_VSCROLL
                    | LBS_NOTIFY as u32
                    | LBS_OWNERDRAWFIXED as u32
                    | LBS_HASSTRINGS as u32
                    | LBS_NOINTEGRALHEIGHT as u32,
                10,
                80,
                640,
                100,
                hwnd,
                LIST_ID as HMENU,
                module,
                null(),
            );
            (*s).button = CreateWindowExW(
                0,
                wide("BUTTON").as_ptr(),
                wide("菜单").as_ptr(),
                WS_CHILD | WS_VISIBLE | BS_OWNERDRAW as u32,
                610,
                22,
                32,
                34,
                hwnd,
                MENU_ID as HMENU,
                module,
                null(),
            );
            (*s).copy_button = CreateWindowExW(
                0,
                wide("BUTTON").as_ptr(),
                wide("复制结果").as_ptr(),
                WS_CHILD | WS_TABSTOP | BS_PUSHBUTTON as u32,
                0,
                0,
                100,
                32,
                hwnd,
                COPY_ID as HMENU,
                module,
                null(),
            );
            (*s).output = CreateWindowExW(
                0,
                wide("EDIT").as_ptr(),
                wide("").as_ptr(),
                WS_CHILD
                    | WS_TABSTOP
                    | WS_VSCROLL
                    | WS_HSCROLL
                    | ES_MULTILINE as u32
                    | ES_READONLY as u32
                    | ES_AUTOVSCROLL as u32
                    | ES_AUTOHSCROLL as u32
                    | ES_NOHIDESEL as u32,
                0,
                0,
                500,
                180,
                hwnd,
                OUTPUT_ID as HMENU,
                module,
                null(),
            );
            (*s).output_status = CreateWindowExW(
                0,
                wide("STATIC").as_ptr(),
                wide("").as_ptr(),
                // SS_LEFTNOWORDWRAP | SS_NOPREFIX | SS_ENDELLIPSIS.
                WS_CHILD | 0x000C | 0x0080 | 0x4000,
                0,
                0,
                500,
                22,
                hwnd,
                OUTPUT_STATUS_ID as HMENU,
                module,
                null(),
            );
            SetWindowSubclass((*s).edit, Some(edit_proc), 1, hwnd as usize);
            SetWindowSubclass((*s).list, Some(list_proc), 1, hwnd as usize);
            SetWindowSubclass((*s).button, Some(button_proc), 1, hwnd as usize);
            SetWindowSubclass((*s).output, Some(result_control_proc), 1, hwnd as usize);
            SetWindowSubclass(
                (*s).copy_button,
                Some(result_control_proc),
                1,
                hwnd as usize,
            );
            SendMessageW((*s).edit, EM_SETLIMITTEXT, 4096, 0);
            SendMessageW(
                (*s).edit,
                EM_SETCUEBANNER,
                1,
                wide("搜索应用，= 计算，> 运行命令").as_ptr() as isize,
            );
            theme::control((*s).edit);
            theme::control((*s).list);
            theme::control((*s).output);
            theme::control((*s).output_status);
            theme::native_control((*s).button);
            theme::button((*s).copy_button, theme::PRIMARY_BUTTON);
            fonts(hwnd);
            modern::create(hwnd);
            return 0;
        }
        WM_CONTEXTMENU if w as HWND == (*s).list => {
            if l != -1 {
                let mut point = POINT {
                    x: (l as u32 as u16 as i16) as i32,
                    y: ((l as u32 >> 16) as u16 as i16) as i32,
                };
                ScreenToClient((*s).list, &mut point);
                let hit = SendMessageW(
                    (*s).list,
                    LB_ITEMFROMPOINT,
                    0,
                    ((point.y as u32) << 16 | (point.x as u32 & 0xffff)) as isize,
                );
                if hit >> 16 == 0 {
                    SendMessageW((*s).list, LB_SETCURSEL, (hit & 0xffff) as usize, 0);
                    modern::sync(hwnd);
                }
            }
            if modern::app_menu(hwnd, l) {
                return 0;
            }
        }
        WM_COMMAND => {
            let id = w & 0xffff;
            let event = (w >> 16) & 0xffff;
            if id == EDIT_ID && event == EN_CHANGE as usize && !(*s).suppress_edit {
                InvalidateRect((*s).edit, null(), 0);
                let mut text =
                    vec![0u16; GetWindowTextLengthW((*s).edit).clamp(0, 4096) as usize + 1];
                let len = GetWindowTextW((*s).edit, text.as_mut_ptr(), text.len() as i32);
                let text = String::from_utf16_lossy(&text[..len.max(0) as usize]);
                if matches!((*s).page, Page::Home) {
                    if (*s).input.update(text) {
                        sync_input_control(hwnd);
                    }
                } else {
                    (*s).input.text = text;
                }
                (*s).copied = false;
                rebuild(hwnd);
            } else if id == LIST_ID && event == LBN_DBLCLK as usize {
                execute(hwnd);
            } else if id == LIST_ID && event == LBN_SELCHANGE as usize {
                modern::sync(hwnd);
                SetFocus((*s).edit);
            } else if id == MENU_ID && event == BN_CLICKED as usize {
                menu(hwnd);
            } else if id == COPY_ID && event == BN_CLICKED as usize {
                copy_result(hwnd);
            }
            return 0;
        }
        WM_REFRESH_ACTION => {
            start_refresh(hwnd);
            return 0;
        }
        WM_KEY_ACTION => {
            match w as u16 {
                VK_RETURN => execute(hwnd),
                VK_ESCAPE => match (*s).page.clone() {
                    Page::Home => {
                        if !leave_input_mode(hwnd) {
                            navigate(hwnd, Page::Home);
                            hide(hwnd, true);
                        }
                    }
                    Page::Menu => menu(hwnd),
                    Page::Plugin(_) => navigate(hwnd, Page::Plugins),
                    _ => navigate(hwnd, Page::Home),
                },
                VK_UP | VK_DOWN => {
                    let count = (*s).rows.len() as isize;
                    if count > 0 {
                        let current = SendMessageW((*s).list, LB_GETCURSEL, 0, 0).max(0);
                        let next =
                            (current + if w as u16 == VK_DOWN { 1 } else { -1 }).rem_euclid(count);
                        SendMessageW((*s).list, LB_SETCURSEL, next as usize, 0);
                        InvalidateRect((*s).list, null(), 0);
                        modern::sync(hwnd);
                    }
                }
                VK_TAB => {
                    menu(hwnd);
                }
                _ => {}
            }
            return 0;
        }
        crate::gesture::WM_QUICK_PIN => {
            while let Some(region) = (*s).gesture.as_ref().and_then(|gesture| gesture.region()) {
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
            if let Some((id, action)) = (*s).plugin_hotkeys.get(&(w as i32)).cloned() {
                hide(hwnd, false);
                if let Err(e) = (*s)
                    .sessions
                    .invoke(&(*s).paths, &(*s).settings, &id, &action)
                {
                    alert(hwnd, &e, false);
                }
                return 0;
            }
            trace(hwnd, "hotkey");
            if IsWindowVisible(hwnd) != 0 {
                hide(hwnd, true);
            } else {
                navigate(hwnd, Page::Home);
                show(hwnd);
            }
            return 0;
        }
        WM_SHOW => {
            trace(hwnd, "second-instance-show");
            navigate(hwnd, Page::Home);
            show(hwnd);
            return 0;
        }
        WM_ACTIVATE if w & 0xffff == WA_INACTIVE as usize => {
            if !(*s).dialog {
                hide(hwnd, false);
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
            let measure = &mut *(l as *mut MEASUREITEMSTRUCT);
            if theme::menu_measure(measure) {
                return 1;
            }
            measure.itemHeight = px(s, 52) as u32;
            return 1;
        }
        WM_DRAWITEM => {
            let draw = &*(l as *const DRAWITEMSTRUCT);
            if theme::menu_draw(draw) {
                return 1;
            }
            if draw.CtlID == MENU_ID as u32 {
                draw_menu_button(hwnd, draw);
            } else {
                draw_row(hwnd, draw);
            }
            return 1;
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX | WM_CTLCOLORSTATIC => {
            if l as HWND == (*s).output || l as HWND == (*s).output_status {
                SetBkColor(
                    w as HDC,
                    if (*s).panel.as_ref().is_some_and(|p| p.terminal) {
                        theme::SURFACE
                    } else {
                        theme::BACKGROUND
                    },
                );
                SetTextColor(
                    w as HDC,
                    if (*s).panel.as_ref().is_some_and(|panel| panel.error)
                        && (l as HWND == (*s).output_status
                            || !(*s).panel.as_ref().unwrap().terminal)
                    {
                        theme::DANGER
                    } else if l as HWND == (*s).output_status {
                        theme::MUTED
                    } else {
                        theme::TEXT
                    },
                );
                return if (*s).panel.as_ref().is_some_and(|p| p.terminal) {
                    theme::material_brush(w as HDC, theme::surface_brush())
                } else {
                    theme::material_brush(w as HDC, theme::background_brush())
                } as isize;
            }
            SetBkColor(w as HDC, theme::BACKGROUND);
            SetTextColor(w as HDC, theme::TEXT);
            return theme::material_brush(w as HDC, (*s).background) as isize;
        }
        WM_SIZE => {
            if !(*s).edit.is_null() {
                position_children(hwnd);
            }
            return 0;
        }
        WM_PRINTCLIENT => {
            modern::paint(hwnd, Some(w as HDC));
            return 0;
        }
        WM_PAINT => {
            paint(hwnd);
            return 0;
        }
        WM_ERASEBKGND => return 1,
        WM_DPICHANGED => {
            (*s).scale = (w & 0xffff) as f64 / 96.0;
            fonts(hwnd);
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
            return 0;
        }
        WM_TIMER if w == TIMER_REPAIR => {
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
        WM_TIMER if w == TIMER_UPDATE => {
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
        WM_ENTERIDLE => {
            theme::menu_idle();
            return 0;
        }
        WM_DESTROY => {
            modern::cancel_recording(hwnd);
            modern::dispose(hwnd);
            (*s).gesture = None;
            for (id, _) in (*s).plugin_hotkeys.drain() {
                UnregisterHotKey(hwnd, id);
            }
            UnregisterHotKey(hwnd, HOTKEY_ID);
            Shell_NotifyIconW(NIM_DELETE, &(*s).tray);
            PostQuitMessage(0);
            return 0;
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, w, l)
}

#[cfg(test)]
mod rendering_tests {
    use super::*;
    unsafe extern "system" fn edit_test_parent(
        hwnd: HWND,
        msg: u32,
        w: WPARAM,
        l: LPARAM,
    ) -> LRESULT {
        if matches!(msg, WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC) {
            SetTextColor(w as HDC, theme::TEXT);
            SetBkColor(w as HDC, theme::BACKGROUND);
            return theme::material_brush(w as HDC, theme::background_brush()) as isize;
        }
        DefWindowProcW(hwnd, msg, w, l)
    }
    #[test]
    fn native_edit_text_survives_repeated_alpha_prints() {
        unsafe {
            let name = wide("ptools.test.native-edit-alpha");
            let module = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(null());
            let wc = WNDCLASSW {
                lpfnWndProc: Some(edit_test_parent),
                hInstance: module,
                lpszClassName: name.as_ptr(),
                ..zeroed()
            };
            RegisterClassW(&wc);
            let parent = CreateWindowExW(
                0,
                name.as_ptr(),
                wide("").as_ptr(),
                WS_POPUP,
                0,
                0,
                500,
                80,
                null_mut(),
                null_mut(),
                module,
                null(),
            );
            assert!(!parent.is_null());
            SetPropW(parent, wide("ptools.acrylic").as_ptr(), 1usize as HANDLE);
            let edit = CreateWindowExW(
                0,
                wide("EDIT").as_ptr(),
                wide("搜索文字 Ctrl+4").as_ptr(),
                WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL as u32,
                0,
                0,
                440,
                45,
                parent,
                null_mut(),
                module,
                null(),
            );
            theme::control(edit);
            let dc = CreateCompatibleDC(null_mut());
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: 440,
                    biHeight: -45,
                    biPlanes: 1,
                    biBitCount: 32,
                    ..zeroed()
                },
                ..zeroed()
            };
            let mut raw = null_mut();
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut raw, null_mut(), 0);
            assert!(!bitmap.is_null());
            let old = SelectObject(dc, bitmap);
            for pass in 0..3 {
                std::ptr::write_bytes(raw, 0, 440 * 45 * 4);
                SendMessageW(
                    edit,
                    WM_PRINTCLIENT,
                    dc as usize,
                    (PRF_CLIENT | PRF_ERASEBKGND) as isize,
                );
                GdiFlush();
                let pixels = std::slice::from_raw_parts(raw.cast::<u32>(), 440 * 45);
                let ink = pixels
                    .iter()
                    .filter(|&&p| p >> 24 > 230 && (p & 255) < 90 && ((p >> 8) & 255) < 90)
                    .count();
                assert!(
                    ink > 25,
                    "native edit lost its text on pass {pass}: {ink} ink pixels"
                );
            }
            SetWindowTextW(edit, wide("").as_ptr());
            SendMessageW(
                edit,
                EM_SETCUEBANNER,
                1,
                wide("搜索应用，= 计算，> 运行命令").as_ptr() as isize,
            );
            std::ptr::write_bytes(raw, 0, 440 * 45 * 4);
            SendMessageW(
                edit,
                WM_PRINTCLIENT,
                dc as usize,
                (PRF_CLIENT | PRF_ERASEBKGND) as isize,
            );
            GdiFlush();
            let cue = std::slice::from_raw_parts(raw.cast::<u32>(), 440 * 45)
                .iter()
                .filter(|&&p| {
                    let a = p >> 24;
                    a > 145 && (p & 255) * 255 / a < 210 && ((p >> 8) & 255) * 255 / a < 210
                })
                .count();
            assert!(
                cue > 25,
                "native edit cue banner vanished: {cue} ink pixels"
            );
            SelectObject(dc, old);
            DeleteObject(bitmap);
            DeleteDC(dc);
            DestroyWindow(parent);
        }
    }
}
