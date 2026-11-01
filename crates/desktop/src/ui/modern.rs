//! Light two-pane launcher, explicit actions and configurable hotkeys.
// Raw-pointer field borrows must be explicit under dangerous_implicit_autorefs.
#![allow(clippy::needless_borrow)]
use super::*;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

const WM_RECORD: u32 = WM_APP + 45;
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

const FIRST: usize = 410;
const HISTORY: usize = 430;
const COMMAND_HOTKEY: i32 = 102;
#[derive(Clone, PartialEq, Eq)]
pub(super) enum HotkeyTarget {
    Search,
    Command,
    Plugin(String, String),
    CaptureLocal(String),
}
#[derive(Clone, Copy)]
enum Operation {
    Execute,
    Copy,
    AppAdmin,
    AppUninstall,
    AppSettings,
    AppLocation,
    AppCopy,
    Expression,
    Fill,
    Grouping,
    ClearHistory,
    CommandAdmin,
    ClearOutput,
    OpenTerminal,
    Disable,
    ResetHotkey,
    CancelHotkey,
    PluginToggle,
    PluginUninstall,
    PluginBack,
}
#[derive(Default)]
pub(super) struct Modern {
    shell_actions: HashMap<String, Vec<crate::app_shell::Kind>>,
    shell_pending: std::collections::HashSet<String>,
    shell_menu: Option<(String, LPARAM, String)>,
    buttons: Vec<HWND>,
    close: HWND,
    result_font: HFONT,
    font_scale: i32,
    operations: Vec<Operation>,
    history: HWND,
    recording: Option<HotkeyTarget>,
    record_hook: HHOOK,
    saved: Option<(Page, InputState)>,
    history_selection: Option<usize>,
    details: String,
    pub(super) window_shape: Option<[i32; 3]>,
    history_items: Vec<String>,
}

pub(super) unsafe fn create(hwnd: HWND) {
    let s = state(hwnd);
    for id in FIRST..FIRST + 8 {
        let control = CreateWindowExW(
            0,
            wide("BUTTON").as_ptr(),
            wide("").as_ptr(),
            WS_CHILD | BS_PUSHBUTTON as u32,
            0,
            0,
            10,
            36,
            hwnd,
            id as HMENU,
            GetModuleHandleW(null()),
            null(),
        );
        theme::button(
            control,
            if id == FIRST {
                theme::PRIMARY_BUTTON
            } else {
                theme::SECONDARY_BUTTON
            },
        );
        SetWindowSubclass(control, Some(result_control_proc), 1, hwnd as usize);
        (*s).modern.buttons.push(control);
    }
    (*s).modern.history = CreateWindowExW(
        0,
        wide("LISTBOX").as_ptr(),
        wide("").as_ptr(),
        WS_CHILD
            | WS_VSCROLL
            | LBS_NOTIFY as u32
            | LBS_OWNERDRAWFIXED as u32
            | LBS_HASSTRINGS as u32
            | LBS_NOINTEGRALHEIGHT as u32,
        0,
        0,
        10,
        10,
        hwnd,
        HISTORY as HMENU,
        GetModuleHandleW(null()),
        null(),
    );
    theme::control((*s).modern.history);
    (*s).modern.close = CreateWindowExW(
        0,
        wide("BUTTON").as_ptr(),
        wide("close").as_ptr(),
        WS_CHILD | WS_VISIBLE,
        0,
        0,
        28,
        28,
        hwnd,
        431 as HMENU,
        GetModuleHandleW(null()),
        null(),
    );
    theme::button((*s).modern.close, theme::ICON_BUTTON);
    register_command_hotkey(hwnd);
}

pub(super) unsafe fn register_command_hotkey(hwnd: HWND) {
    let s = state(hwnd);
    UnregisterHotKey(hwnd, COMMAND_HOTKEY);
    if let Some((mods, key)) = crate::interactive::hotkey(&(*s).settings.command_hotkey)
        && RegisterHotKey(hwnd, COMMAND_HOTKEY, mods | MOD_NOREPEAT, key) == 0
    {
        (*s).status = "命令模式快捷键注册失败，请在设置中修改".into();
    }
}

pub(super) unsafe fn selected(hwnd: HWND) -> Option<Row> {
    let s = state(hwnd);
    let index = SendMessageW((*s).list, LB_GETCURSEL, 0, 0);
    (&(*s).rows).get(index as usize).cloned()
}
unsafe fn plugin_id(hwnd: HWND) -> Option<String> {
    let s = state(hwnd);
    if let Page::Plugin(id) = &(*s).page {
        return Some(id.clone());
    }
    selected(hwnd).and_then(|row| match row.action {
        Action::Detail(id) => Some(id),
        _ => None,
    })
}
pub(super) fn path(row: &Row) -> Option<String> {
    match &row.action {
        Action::Launch(item) => match &item.entry.target {
            Target::Path { path } => Some(path.clone()),
            Target::System { id } => system_command(id)
                .filter(|s| matches!(s.location, SystemLocation::File(_)))
                .and_then(|s| s.resolve().ok()),
            _ => None,
        },
        _ => None,
    }
}

fn app_id(row: &Row) -> Option<String> {
    match &row.action {
        Action::Launch(item) => match &item.entry.target {
            Target::App { app_id } => Some(app_id.clone()),
            _ => None,
        },
        _ => None,
    }
}
pub(super) unsafe fn shell_commands_ready(
    hwnd: HWND,
    id: String,
    commands: Vec<crate::app_shell::Kind>,
) {
    unsafe {
        let s = state(hwnd);
        (*s).modern.shell_pending.remove(&id);
        (*s).modern.shell_actions.insert(id.clone(), commands);
        sync(hwnd);
        InvalidateRect(hwnd, null(), 0);
        if (*s)
            .modern
            .shell_menu
            .as_ref()
            .is_some_and(|request| request.0 == id)
        {
            let (_, point, query) = (*s).modern.shell_menu.take().unwrap();
            if selected(hwnd).and_then(|row| app_id(&row)).as_ref() == Some(&id)
                && (*s).input.text == query
                && IsWindowVisible(hwnd) != 0
                && GetForegroundWindow() == hwnd
            {
                PostMessageW(hwnd, WM_CONTEXTMENU, (*s).list as usize, point);
            }
        }
    }
}
unsafe fn app_command(hwnd: HWND, kind: crate::app_shell::Kind) {
    unsafe {
        let s = state(hwnd);
        let Some(row) = selected(hwnd) else { return };
        let Some(id) = app_id(&row) else { return };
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
}
pub(super) unsafe fn split(hwnd: HWND, width: i32) -> i32 {
    let s = state(hwnd);
    width
        * if (*s).page.hotkey_settings() {
            44
        } else if (*s).panel.as_ref().is_some_and(|p| !p.terminal) {
            58
        } else if (*s).panel.is_some() {
            63
        } else {
            52
        }
        / 100
}
pub(super) unsafe fn font(hwnd: HWND, size: i32, weight: i32, mono: bool) -> HFONT {
    let s = state(hwnd);
    CreateFontW(
        -px(s, size.max(theme::CAPTION_SIZE)),
        0,
        0,
        0,
        weight,
        0,
        0,
        0,
        DEFAULT_CHARSET as u32,
        0,
        0,
        theme::TEXT_QUALITY,
        0,
        wide(if mono {
            theme::mono()
        } else if size >= 30 {
            theme::latin()
        } else {
            theme::sans()
        })
        .as_ptr(),
    )
}
#[allow(clippy::too_many_arguments)]
unsafe fn text(
    hwnd: HWND,
    dc: HDC,
    value: &str,
    r: RECT,
    size: i32,
    weight: i32,
    color: u32,
    flags: u32,
) {
    let f = font(hwnd, size, weight, false);
    draw_text(dc, value, r, f, color, flags);
    DeleteObject(f);
}
pub(super) unsafe fn sync(hwnd: HWND) {
    let s = state(hwnd);
    if (*s).modern.buttons.is_empty() {
        return;
    }
    let mut rc = RECT::default();
    GetClientRect(hwnd, &mut rc);
    let sp = split(hwnd, rc.right);
    let calc = (*s).panel.as_ref().is_some_and(|p| !p.terminal);
    let terminal = (*s).panel.as_ref().is_some_and(|p| p.terminal);
    let settings = (*s).page.hotkey_settings();
    let plugin_selected = matches!((*s).page, Page::Plugins) && plugin_id(hwnd).is_some();
    let recording = (*s).modern.recording.is_some();
    let mut actions: Vec<(Operation, &str)> = vec![];
    let mut details = String::new();
    let mut y = 86;
    if settings {
        y = (rc.bottom as f64 / (*s).scale).round() as i32 - 83;
    }
    if recording {
        details="请直接按下新快捷键（如 F1、Ctrl+1）\n\n按下后立即生效，无需另点保存\nEsc 取消，保留当前设置\n发生冲突时不会覆盖原快捷键".into();
        actions.push((Operation::CancelHotkey, "取消修改\tEsc"));
    } else if calc {
        actions = vec![
            (Operation::Execute, "复制计算结果\tEnter"),
            (Operation::Expression, "复制完整算式\tCtrl+Shift+E"),
            (Operation::Fill, "置入输入框继续计算\tCtrl+Enter"),
            (Operation::Grouping, "切换千分位格式\tCtrl+T"),
            (Operation::ClearHistory, "清空计算历史\t"),
        ];
    } else if terminal {
        actions = vec![
            (Operation::Execute, "重新执行\tEnter"),
            (Operation::Copy, "复制输出结果\tCtrl+Shift+C"),
            (Operation::CommandAdmin, "以管理员身份运行\tCtrl+Enter"),
            (Operation::ClearOutput, "清空终端输出\tCtrl+L"),
            (Operation::OpenTerminal, "在系统终端中打开\tAlt+T"),
        ];
    } else if let Some(row) = selected(hwnd) {
        let primary = if matches!(row.action, Action::Detail(_)) {
            "快捷键管理\tEnter"
        } else if matches!(row.action, Action::Home) {
            "返回搜索\tEnter"
        } else if matches!(row.action, Action::Exit) {
            "退出 ptools\tEnter"
        } else if matches!(row.action, Action::Refresh) {
            "重新扫描应用索引\tCtrl+R"
        } else if matches!(row.action, Action::Plugins) {
            "打开插件管理\tEnter"
        } else if matches!(row.action, Action::Settings) {
            "打开设置\tEnter"
        } else if matches!(row.action, Action::Install) {
            "安装本地插件\tEnter"
        } else if matches!(row.action, Action::RecordHotkey(_)) {
            "修改快捷键\tEnter"
        } else if matches!(row.action, Action::Update) && (*s).repair_required {
            if (*s).update_busy {
                "正在修复…"
            } else {
                "重试修复\tEnter"
            }
        } else if matches!(row.action, Action::Launch(_)) {
            "启动应用\tEnter"
        } else {
            "执行操作\tEnter"
        };
        actions.push((Operation::Execute, primary));
        if plugin_selected {
            let id = plugin_id(hwnd).unwrap();
            actions.push((
                Operation::PluginToggle,
                if (*s).settings.disabled_plugins.contains(&id) {
                    "启用插件\tCtrl+Enter"
                } else {
                    "停用插件\tCtrl+Enter"
                },
            ));
            actions.push((Operation::PluginUninstall, "卸载插件…\tCtrl+Shift+Delete"));
        }
        if let Some(p) = path(&row) {
            actions.extend([
                (Operation::AppAdmin, "以管理员身份运行\tCtrl+Enter"),
                (Operation::AppLocation, "打开文件所在位置\tCtrl+O"),
                (Operation::AppCopy, "复制完整路径\tCtrl+Shift+C"),
            ]);
            details = p;
        } else if let Some(id) = app_id(&row) {
            if let Some(commands) = (*s).modern.shell_actions.get(&id) {
                for kind in commands {
                    actions.push(match kind {
                        crate::app_shell::Kind::Admin => {
                            (Operation::AppAdmin, "以管理员身份运行\tCtrl+Enter")
                        }
                        crate::app_shell::Kind::Uninstall => (Operation::AppUninstall, "卸载应用…"),
                        crate::app_shell::Kind::Settings => (Operation::AppSettings, "应用设置"),
                    });
                }
            } else if (*s).modern.shell_pending.len() < 2
                && (*s).modern.shell_pending.insert(id.clone())
            {
                let tx = (*s).tx.clone();
                let owner = hwnd as usize;
                std::thread::spawn(move || {
                    let commands = crate::app_shell::available(&id).unwrap_or_default();
                    let _ = tx.send(Event::ShellCommands(id, commands));
                    PostMessageW(owner as HWND, WM_WORK, 0, 0);
                });
            }
        } else if matches!(row.action,Action::RecordHotkey(ref target) if !matches!(target,HotkeyTarget::Search))
            && binding_set(&row.subtitle)
        {
            actions.push((Operation::Disable, "清除\t"));
        }
        if matches!(row.action, Action::RecordHotkey(_)) {
            actions.push((Operation::ResetHotkey, "恢复默认\t"));
        }
    }

    if matches!((*s).page, Page::Plugin(_)) && !recording {
        actions.push((Operation::PluginBack, "返回插件管理\t"));
    }
    (*s).modern.details = details;
    (*s).modern.operations = actions.iter().map(|a| a.0).collect();
    let repair_blocked = (*s).repair_required
        && (*s).update_busy
        && selected(hwnd).is_some_and(|row| matches!(row.action, Action::Update));
    for (i, &button) in (*s).modern.buttons.iter().enumerate() {
        if i < actions.len() {
            let yy = y + if i == 0 {
                0
            } else {
                (if !calc && !settings { 72 } else { 48 }) + (i as i32 - 1) * 32
            };
            sync_control_text(
                button,
                wide(if i == 0 && (*s).copied && calc {
                    "已复制到剪贴板\tEnter"
                } else {
                    actions[i].1
                })
                .as_ptr(),
            );
            theme::button(
                button,
                if matches!(
                    actions[i].0,
                    Operation::PluginUninstall | Operation::AppUninstall
                ) {
                    theme::DANGER_ACTION
                } else if matches!(actions[i].0, Operation::PluginBack) {
                    theme::ACTION_BUTTON
                } else if i == 0 {
                    theme::PRIMARY_BUTTON
                } else {
                    if calc {
                        theme::TINTED_ACTION
                    } else if terminal {
                        theme::ICON_ACTION
                    } else {
                        theme::ACTION_BUTTON
                    }
                },
            );
            if settings {
                sync_control_geometry(
                    button,
                    if matches!(actions[i].0, Operation::PluginBack) {
                        sp + px(s, 20)
                    } else if i == 0 {
                        rc.right - px(s, 192)
                    } else if matches!(actions[i].0, Operation::ResetHotkey)
                        && actions.iter().any(|a| matches!(a.0, Operation::Disable))
                    {
                        sp + px(s, 108)
                    } else {
                        sp + px(s, 20)
                    },
                    px(
                        s,
                        if matches!(actions[i].0, Operation::PluginBack) {
                            y - 42
                        } else {
                            y
                        },
                    ),
                    px(
                        s,
                        if i == 0 {
                            168
                        } else if matches!(
                            actions[i].0,
                            Operation::Disable | Operation::ResetHotkey
                        ) {
                            80
                        } else {
                            112
                        },
                    ),
                    px(s, if i == 0 { 36 } else { 30 }),
                    1,
                );
            } else {
                sync_control_geometry(
                    button,
                    sp + px(s, 24),
                    px(s, yy),
                    rc.right - sp - px(s, 48),
                    px(s, if i == 0 { 36 } else { 30 }),
                    1,
                );
            }
            sync_control_font(
                button,
                if i == 0 { (*s).font } else { (*s).small_font } as usize,
            );
            EnableWindow(
                button,
                i32::from(
                    !(matches!(
                        actions[i].0,
                        Operation::PluginToggle | Operation::PluginUninstall
                    ) && (*s).busy
                        || i == 0 && repair_blocked
                        || i == 0
                            && (*s).panel.as_ref().is_some_and(|p| {
                                if p.terminal {
                                    (*s).command_running || (*s).input.text.trim().is_empty()
                                } else {
                                    p.copy.is_none()
                                }
                            })),
                ),
            );
        }
        sync_control_visibility(
            button,
            if i < actions.len() {
                SW_SHOWNA
            } else {
                SW_HIDE
            },
        );
    }
    sync_control_geometry(
        (*s).modern.close,
        rc.right - px(s, 40),
        px(s, 14),
        px(s, 28),
        px(s, 28),
        1,
    );
    sync_control_visibility((*s).copy_button, SW_HIDE);
    let result_size = if (*s).panel.as_ref().is_some_and(|p| p.copy.is_some()) {
        36
    } else {
        16
    };
    if (*s).modern.font_scale != px(s, result_size) || (*s).modern.result_font.is_null() {
        if !(*s).modern.result_font.is_null() {
            DeleteObject((*s).modern.result_font);
        }
        (*s).modern.result_font = font(hwnd, result_size, 600, false);
        (*s).modern.font_scale = px(s, result_size);
    }
    sync_control_font(
        (*s).output,
        if calc {
            (*s).modern.result_font as usize
        } else {
            (*s).output_font as usize
        },
    );
    if calc {
        SendMessageW((*s).output, EM_SETMARGINS, 3, px(s, 3) as isize);
        let dc = GetDC(hwnd);
        let old = SelectObject(dc, (*s).modern.result_font);
        let value = (*s).panel.as_ref().map(|p| p.output.as_str()).unwrap_or("");
        let wide_value = wide(value);
        let mut extent = SIZE::default();
        GetTextExtentPoint32W(
            dc,
            wide_value.as_ptr(),
            wide_value.len().saturating_sub(1) as i32,
            &mut extent,
        );
        SelectObject(dc, old);
        ReleaseDC(hwnd, dc);
        let width = (extent.cx + px(s, 8)).min(sp - px(s, 50));
        sync_control_geometry((*s).output, px(s, 25), px(s, 103), width, px(s, 58), 1);
        let format = RECT {
            left: px(s, 3),
            top: 0,
            right: width,
            bottom: px(s, 58),
        };
        SendMessageW(
            (*s).output,
            EM_SETRECT,
            0,
            (&format as *const RECT) as isize,
        );
    }
    if calc {
        let expression = format!(
            "{} = {}",
            (*s).input
                .text
                .replace('*', " × ")
                .replace('/', " ÷ ")
                .replace('+', " + "),
            (*s).panel
                .as_ref()
                .and_then(|p| p.copy.clone())
                .unwrap_or_default()
        );
        sync_control_text(
            (*s).output_status,
            wide(if (*s).input.text.trim().is_empty() {
                "输入算式开始计算 · 支持括号与常用函数"
            } else {
                &expression
            })
            .as_ptr(),
        );
    }
    sync_control_visibility((*s).modern.history, if calc { SW_SHOWNA } else { SW_HIDE });
    if calc {
        let h = (*s).modern.history;
        if (*s).modern.history_items != (*s).settings.calculator_history {
            let was_visible = GetWindowLongPtrW(h, GWL_STYLE) & WS_VISIBLE as isize != 0;
            if was_visible {
                SendMessageW(h, WM_SETREDRAW, 0, 0);
            }
            SendMessageW(h, LB_RESETCONTENT, 0, 0);
            for expression in &(*s).settings.calculator_history {
                SendMessageW(h, LB_ADDSTRING, 0, wide(expression).as_ptr() as isize);
            }
            (*s).modern.history_items = (*s).settings.calculator_history.clone();
            if was_visible {
                SendMessageW(h, WM_SETREDRAW, 1, 0);
            }
            RedrawWindow(h, null(), null_mut(), RDW_INVALIDATE | RDW_NOERASE);
        }
        sync_control_geometry(
            h,
            px(s, 25),
            px(s, 224),
            sp - px(s, 50),
            (rc.bottom - px(s, 312)).max(1),
            1,
        );
        SendMessageW(h, LB_SETITEMHEIGHT, 0, px(s, 36) as isize);
        if let Some(i) = (*s).modern.history_selection {
            SendMessageW(h, LB_SETCURSEL, i, 0);
        }
    }
    InvalidateRect(hwnd, null(), 0);
}

pub(super) fn grouped(value: &str) -> String {
    if value.contains(['e', 'E']) {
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
pub(super) fn binding_set(value: &str) -> bool {
    let binding = value.split('·').next().unwrap_or("").trim();
    crate::interactive::hotkey(binding).is_some()
        || ptools_core::capture_keys::parse(binding).is_some()
}
fn hotkey_scope(row: &Row) -> &str {
    match &row.action {
        Action::RecordHotkey(HotkeyTarget::CaptureLocal(_)) => "仅截图画布内 · 文字输入时不触发",
        Action::RecordHotkey(HotkeyTarget::Search) => "全局呼出主输入框",
        Action::RecordHotkey(HotkeyTarget::Command) => "直接进入命令模式面板",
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
unsafe fn keycaps(hwnd: HWND, dc: HDC, binding: &str, area: RECT) {
    let s = state(hwnd);
    if !binding.contains('+') {
        text(
            hwnd,
            dc,
            match binding {
                "," => "逗号  ,",
                "." => "句号  .",
                _ => binding,
            },
            area,
            14,
            500,
            theme::ACCENT,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );
        return;
    }
    let f = font(hwnd, 13, 500, true);
    let old = SelectObject(dc, f);
    let parts: Vec<_> = binding.split('+').map(str::trim).collect();
    let widths: Vec<_> = parts
        .iter()
        .map(|key| {
            let value = wide(key);
            let mut size = SIZE::default();
            GetTextExtentPoint32W(dc, value.as_ptr(), value.len() as i32 - 1, &mut size);
            size.cx + px(s, 18)
        })
        .collect();
    let total = widths.iter().sum::<i32>() + px(s, 19) * (parts.len().saturating_sub(1) as i32);
    let mut x = area.left + (area.right - area.left - total) / 2;
    let cy = (area.top + area.bottom) / 2;
    for (i, (key, w)) in parts.iter().zip(widths).enumerate() {
        if i > 0 {
            text(
                hwnd,
                dc,
                "+",
                RECT {
                    left: x - px(s, 19),
                    right: x,
                    top: area.top,
                    bottom: area.bottom,
                },
                12,
                400,
                theme::MUTED,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
        }
        let cap = RECT {
            left: x,
            top: cy - px(s, 14),
            right: x + w,
            bottom: cy + px(s, 14),
        };
        theme::rounded(dc, cap, px(s, 5), theme::BACKGROUND, Some(theme::BORDER));
        let mut tr = cap;
        SetTextColor(
            dc,
            if i + 1 == parts.len() {
                theme::ACCENT
            } else {
                theme::TEXT
            },
        );
        theme::draw_text(
            dc,
            wide(key).as_ptr(),
            -1,
            &mut tr,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
        x += w + px(s, 19);
    }
    SelectObject(dc, old);
    DeleteObject(f);
}
pub(super) unsafe fn paint(hwnd: HWND, printed: Option<HDC>) {
    let s = state(hwnd);
    let mut ps = PAINTSTRUCT::default();
    let target = printed.unwrap_or_else(|| BeginPaint(hwnd, &mut ps));
    let glass = theme::GlassPaint::new(hwnd, target);
    let dc = glass.dc();
    let mut rc = RECT::default();
    GetClientRect(hwnd, &mut rc);
    let sp = split(hwnd, rc.right);
    let terminal = (*s).panel.as_ref().is_some_and(|p| p.terminal);
    let calc = (*s).panel.as_ref().is_some_and(|p| !p.terminal);
    let settings = (*s).page.hotkey_settings();
    let foot = rc.bottom - px(s, 40);
    let r = |x: i32, y: i32, w: i32, h: i32| RECT {
        left: px(s, x),
        top: px(s, y),
        right: px(s, x + w),
        bottom: px(s, y + h),
    };
    let sw = (rc.right - sp) as f64 / (*s).scale;
    let sx = (sp as f64 / (*s).scale).round() as i32;
    theme::fill(dc, &rc, theme::BACKGROUND);
    theme::fill(
        dc,
        &RECT {
            left: sp,
            top: px(s, 62),
            right: rc.right,
            bottom: foot,
        },
        if terminal || settings || !calc {
            theme::BACKGROUND
        } else {
            theme::rgb(250, 252, 254)
        },
    );
    theme::fill(
        dc,
        &RECT {
            left: 0,
            top: foot,
            right: rc.right,
            bottom: rc.bottom,
        },
        theme::rgb(248, 250, 252),
    );
    for line in [
        RECT {
            left: 0,
            top: px(s, 61),
            right: rc.right,
            bottom: px(s, 62),
        },
        RECT {
            left: sp,
            top: px(s, 62),
            right: sp + 1,
            bottom: foot,
        },
        RECT {
            left: 0,
            top: foot,
            right: rc.right,
            bottom: foot + 1,
        },
    ] {
        theme::fill(dc, &line, theme::rgb(239, 241, 244));
    }
    let kind = if settings {
        "keyboard"
    } else if terminal {
        "terminal"
    } else if calc {
        "app"
    } else {
        "search"
    };
    if calc || settings {
        theme::rounded(
            dc,
            r(18, 19, if settings { 104 } else { 70 }, 25),
            6,
            theme::SELECTION,
            None,
        );
        let f = font(hwnd, 12, 500, false);
        let old = SelectObject(dc, f);
        theme::icon_label(
            dc,
            r(18, 19, if settings { 104 } else { 70 }, 25),
            kind,
            if settings {
                "快捷键设置"
            } else {
                "计算"
            },
            px(s, 14),
            px(s, 6),
            theme::ACCENT,
        );
        SelectObject(dc, old);
        DeleteObject(f);
    } else {
        theme::icon(
            dc,
            r(22, 22, 20, 20),
            kind,
            if terminal {
                theme::ACCENT
            } else {
                theme::DISABLED
            },
        );
    }
    if terminal {
        theme::rounded(
            dc,
            RECT {
                left: px(s, 13),
                top: px(s, 102),
                right: sp - px(s, 13),
                bottom: foot - px(s, 12),
            },
            px(s, 12),
            theme::SURFACE,
            Some(theme::BORDER),
        );
        if let Some(panel) = &(*s).panel {
            let waiting = (*s).command_running;
            let exit = (*s)
                .command_result
                .as_ref()
                .and_then(|r| r.as_ref().ok())
                .and_then(|r| r.exit_code);
            let label = if waiting {
                "正在执行".into()
            } else if let Some(exit) = exit {
                format!("退出码 {exit}")
            } else {
                "等待执行".into()
            };
            let badge = r(14, 70, 80, 20);
            theme::rounded(
                dc,
                badge,
                px(s, 4),
                if panel.error {
                    theme::rgb(255, 237, 237)
                } else {
                    theme::rgb(230, 247, 243)
                },
                None,
            );
            text(
                hwnd,
                dc,
                &label,
                badge,
                11,
                500,
                if panel.error {
                    theme::DANGER
                } else {
                    theme::SUCCESS
                },
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
            let elapsed = (*s)
                .command_result
                .as_ref()
                .and_then(|r| r.as_ref().ok())
                .map(|r| format!("耗时 {} ms · Windows PowerShell", r.elapsed.as_millis()))
                .unwrap_or_else(|| "Windows PowerShell · 按次执行".into());
            text(
                hwnd,
                dc,
                &elapsed,
                r(102, 70, sx - 116, 20),
                11,
                400,
                theme::MUTED,
                DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
            );
        }
        text(
            hwnd,
            dc,
            "快捷操作",
            r(sx + 16, 138, sw as i32 - 32, 20),
            11,
            400,
            theme::MUTED,
            DT_SINGLELINE,
        );
    } else if calc {
        text(
            hwnd,
            dc,
            "主结果（精确运算）",
            r(25, 84, sx - 50, 17),
            11,
            600,
            theme::MUTED,
            DT_SINGLELINE,
        );
        if let Some(panel) = &(*s).panel {
            let old = SelectObject(dc, (*s).modern.result_font);
            let value = wide(&panel.output);
            let mut extent = SIZE::default();
            GetTextExtentPoint32W(
                dc,
                value.as_ptr(),
                value.len().saturating_sub(1) as i32,
                &mut extent,
            );
            SelectObject(dc, old);
            let left = px(s, 25) + extent.cx + px(s, 16);
            if left + px(s, 36) < sp - px(s, 20) {
                let badge = RECT {
                    left,
                    top: px(s, 131),
                    right: left + px(s, 35),
                    bottom: px(s, 151),
                };
                theme::rounded(dc, badge, px(s, 4), theme::SELECTION, Some(theme::BORDER));
                text(
                    hwnd,
                    dc,
                    "DEC",
                    badge,
                    11,
                    500,
                    theme::ACCENT,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                );
            }
        }
        theme::fill(dc, &r(25, 190, sx - 50, 1), theme::BORDER);
        text(
            hwnd,
            dc,
            "计算历史",
            r(25, 205, 130, 20),
            12,
            600,
            theme::TEXT,
            DT_SINGLELINE,
        );
        text(
            hwnd,
            dc,
            "↑↓ / Ctrl+J/K 选择",
            r(sx - 173, 205, 148, 20),
            11,
            400,
            theme::MUTED,
            DT_RIGHT | DT_SINGLELINE,
        );
        text(
            hwnd,
            dc,
            "支持常数 pi、e、基本算术与常用函数",
            RECT {
                left: px(s, 25),
                top: foot - px(s, 35),
                right: sp - px(s, 25),
                bottom: foot - px(s, 12),
            },
            11,
            400,
            theme::MUTED,
            DT_SINGLELINE,
        );
        let card = RECT {
            left: sp + px(s, 24),
            top: foot - px(s, 124),
            right: rc.right - px(s, 24),
            bottom: foot - px(s, 24),
        };
        theme::rounded(dc, card, px(s, 12), theme::BACKGROUND, Some(theme::BORDER));
        if let Some(value) = (*s).panel.as_ref().and_then(|p| p.copy.as_ref()) {
            if let Ok(n) = value.parse::<i64>() {
                for (i, (name, value)) in [
                    ("十六进制 HEX", format!("{n:#X}")),
                    ("二进制 BIN", format!("{n:b}")),
                    ("存储单位", format!("{:.2} KiB", n as f64 / 1024.0)),
                ]
                .iter()
                .enumerate()
                {
                    let rr = RECT {
                        left: card.left + px(s, 14),
                        top: card.top + px(s, 14 + i as i32 * 27),
                        right: card.right - px(s, 14),
                        bottom: card.top + px(s, 34 + i as i32 * 27),
                    };
                    text(hwnd, dc, name, rr, 11, 400, theme::MUTED, DT_SINGLELINE);
                    text(
                        hwnd,
                        dc,
                        value,
                        RECT {
                            left: rr.left + px(s, 84),
                            ..rr
                        },
                        11,
                        400,
                        if i == 2 { theme::ACCENT } else { theme::TEXT },
                        DT_SINGLELINE | DT_RIGHT | DT_END_ELLIPSIS,
                    );
                }
            } else {
                text(
                    hwnd,
                    dc,
                    "进制转换适用于 64 位整数",
                    card,
                    11,
                    400,
                    theme::MUTED,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                );
            }
        }
    } else if let Some(row) = selected(hwnd) {
        if settings {
            text(
                hwnd,
                dc,
                row_display_title(&row),
                r(sx + 20, 84, sw as i32 - 40, 23),
                15,
                600,
                theme::TEXT,
                DT_SINGLELINE,
            );
            text(
                hwnd,
                dc,
                hotkey_scope(&row),
                r(sx + 20, 111, sw as i32 - 40, 24),
                11,
                400,
                theme::MUTED,
                DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            if matches!(row.action, Action::RecordHotkey(_)) {
                let card = r(sx + 20, 148, sw as i32 - 40, 132);
                theme::rounded(dc, card, px(s, 12), theme::BACKGROUND, Some(theme::BORDER));
                text(
                    hwnd,
                    dc,
                    if matches!(
                        row.action,
                        Action::RecordHotkey(HotkeyTarget::CaptureLocal(_))
                    ) {
                        "当前快捷键（截图内）"
                    } else {
                        "当前快捷键（全局）"
                    },
                    r(sx + 34, 162, sw as i32 - 68, 18),
                    11,
                    500,
                    theme::MUTED,
                    DT_SINGLELINE,
                );
                theme::rounded(
                    dc,
                    r(sx + 34, 190, sw as i32 - 68, 43),
                    px(s, 6),
                    theme::SURFACE,
                    Some(theme::BORDER),
                );
                let binding = if (*s).modern.recording.is_some() {
                    "请按快捷键…"
                } else {
                    row.subtitle.split('·').next().unwrap_or("未设置").trim()
                };
                keycaps(hwnd, dc, binding, r(sx + 34, 190, sw as i32 - 68, 43));
                text(
                    hwnd,
                    dc,
                    "点击上方按键或“修改快捷键”",
                    r(sx + 34, 247, sw as i32 - 68, 18),
                    11,
                    400,
                    theme::MUTED,
                    DT_SINGLELINE,
                );
                text(
                    hwnd,
                    dc,
                    if (*s).modern.recording.is_some() {
                        "按下组合键后立即生效。Esc 取消；冲突时保留原设置。"
                    } else if matches!(
                        row.action,
                        Action::RecordHotkey(HotkeyTarget::CaptureLocal(_))
                    ) {
                        "只在截图画布内生效。文字输入、贴图、长截图和录屏中不触发，不会注册为全局热键。"
                    } else if matches!((*s).page,Page::Plugin(ref id) if id=="capture") {
                        "全局快捷键在其他应用也能使用。回溯按键在此页单独设置，只在截图画布内生效。"
                    } else {
                        "在其他应用也能使用。按下新的组合键后立即生效；冲突时保留原设置。"
                    },
                    r(sx + 20, 302, sw as i32 - 40, 35),
                    11,
                    400,
                    theme::MUTED,
                    DT_WORDBREAK,
                );
            } else {
                text(
                    hwnd,
                    dc,
                    &row.subtitle,
                    r(sx + 20, 162, sw as i32 - 40, 120),
                    12,
                    400,
                    theme::MUTED,
                    DT_WORDBREAK,
                );
            }
        } else {
            let caption = match (*s).page {
                Page::Menu => "功能菜单",
                Page::Plugins => "本地插件",
                _ => "最佳匹配",
            };
            text(
                hwnd,
                dc,
                caption,
                r(20, 76, sx - 40, 18),
                12,
                500,
                theme::MUTED,
                DT_SINGLELINE,
            );
            if let Action::Detail(id) = &row.action {
                if let Ok(plugin) = load_plugin(&(*s).paths.plugins.join(id)) {
                    text(
                        hwnd,
                        dc,
                        "常用快捷操作",
                        r(sx + 24, 138, sw as i32 - 48, 20),
                        12,
                        400,
                        theme::MUTED,
                        DT_SINGLELINE,
                    );
                    text(
                        hwnd,
                        dc,
                        &plugin.manifest.description,
                        r(sx + 24, 250, sw as i32 - 48, 100),
                        12,
                        400,
                        theme::MUTED,
                        DT_WORDBREAK | DT_END_ELLIPSIS,
                    );
                }
            } else if path(&row).is_some() || app_id(&row).is_some() {
                text(
                    hwnd,
                    dc,
                    "常用快捷操作",
                    r(sx + 24, 138, sw as i32 - 48, 20),
                    12,
                    400,
                    theme::MUTED,
                    DT_SINGLELINE,
                );
            } else {
                text(
                    hwnd,
                    dc,
                    &row.subtitle,
                    r(sx + 24, 148, sw as i32 - 48, 100),
                    13,
                    400,
                    theme::MUTED,
                    DT_WORDBREAK,
                );
            }
        }
    } else if let Page::Plugin(id) = &(*s).page {
        let name = load_plugin(&(*s).paths.plugins.join(id))
            .map(|p| p.manifest.name)
            .unwrap_or_else(|_| id.clone());
        text(
            hwnd,
            dc,
            &name,
            r(sx + 20, 84, sw as i32 - 40, 28),
            16,
            600,
            theme::TEXT,
            DT_SINGLELINE,
        );
        text(
            hwnd,
            dc,
            if (&(*s).input.text).is_empty() {
                "此插件未提供可绑定的独立动作。"
            } else {
                "没有匹配的插件动作。"
            },
            r(sx + 20, 134, sw as i32 - 40, 80),
            13,
            400,
            theme::MUTED,
            DT_WORDBREAK,
        );
    } else {
        text(
            hwnd,
            dc,
            "没有匹配结果",
            r(25, 105, sx - 50, 50),
            14,
            400,
            theme::MUTED,
            DT_SINGLELINE,
        );
    }
    let plugin_status = if let Page::Plugin(id) = &(*s).page {
        format!(
            "{} · {}",
            load_plugin(&(*s).paths.plugins.join(id))
                .map(|p| p.manifest.name)
                .unwrap_or_else(|_| id.clone()),
            if selected(hwnd).is_some_and(|row| matches!(
                row.action,
                Action::RecordHotkey(HotkeyTarget::CaptureLocal(_))
            )) {
                "截图内快捷键"
            } else {
                "全局快捷键"
            }
        )
    } else {
        String::new()
    };
    let status = if (*s).modern.recording.is_some() {
        "正在设置快捷键"
    } else if terminal {
        "终端命令 · Windows PowerShell"
    } else if calc {
        "实时计算"
    } else if matches!((*s).page, Page::Plugin(_)) {
        &plugin_status
    } else if settings {
        "快捷键与应用设置"
    } else if matches!((*s).page, Page::Menu) {
        "功能菜单"
    } else if matches!((*s).page, Page::Plugins) {
        "插件管理"
    } else {
        "应用检索"
    };
    text(
        hwnd,
        dc,
        status,
        RECT {
            left: px(s, 24),
            top: foot + px(s, 10),
            right: sp,
            bottom: rc.bottom - px(s, 10),
        },
        11,
        400,
        theme::MUTED,
        DT_SINGLELINE,
    );
    text(
        hwnd,
        dc,
        if (*s).modern.recording.is_some() {
            "直接按组合键 · 立即生效 · Esc 取消"
        } else if calc {
            "Tab 菜单 · Ctrl+J/K 历史 · Esc 返回搜索"
        } else if settings {
            "↑↓ 选择 · Enter 修改 · Tab 菜单 · Esc 返回"
        } else {
            "↑↓ 选择 · Enter 执行 · Tab 菜单 · Esc 返回"
        },
        RECT {
            left: sp,
            top: foot + px(s, 10),
            right: rc.right - px(s, 24),
            bottom: rc.bottom - px(s, 10),
        },
        11,
        400,
        theme::MUTED,
        DT_SINGLELINE | DT_RIGHT,
    );
    glass.finish();
    if printed.is_none() {
        EndPaint(hwnd, &ps);
    }
}

pub(super) unsafe fn remember_calculation(hwnd: HWND) {
    let s = state(hwnd);
    if (*s).input.mode == InputMode::Calculator
        && (*s).panel.as_ref().is_some_and(|p| p.copy.is_some())
    {
        let expression = (*s).input.text.trim().to_owned();
        (*s).settings
            .calculator_history
            .retain(|x| x != &expression);
        (*s).settings.calculator_history.insert(0, expression);
        (*s).settings.calculator_history.truncate(30);
        save_settings(hwnd);
    }
}
unsafe fn copy(hwnd: HWND, text: &str) {
    let s = state(hwnd);
    let old = (*s).panel.take();
    (*s).panel = Some(ResultPanel {
        title: String::new(),
        metadata: String::new(),
        output: text.into(),
        copy: Some(text.into()),
        terminal: false,
        error: false,
    });
    copy_result(hwnd);
    (*s).panel = old;
    (*s).status = "已复制".into();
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
unsafe fn operate(hwnd: HWND, op: Operation) {
    let s = state(hwnd);
    match op {
        Operation::CancelHotkey => {
            cancel_recording(hwnd);
            sync(hwnd);
        }
        Operation::ResetHotkey => {
            if let Some(Row {
                action: Action::RecordHotkey(target),
                ..
            }) = selected(hwnd)
            {
                let name = match &target {
                    HotkeyTarget::CaptureLocal(id) => ptools_core::capture_keys::DEFINITIONS
                        .iter()
                        .find(|d| d.0 == id)
                        .map(|d| d.2)
                        .unwrap_or("")
                        .into(),
                    HotkeyTarget::Search => Settings::default().hotkey,
                    HotkeyTarget::Command => Settings::default().command_hotkey,
                    HotkeyTarget::Plugin(plugin, action) => {
                        load_plugin(&(*s).paths.plugins.join(plugin))
                            .ok()
                            .and_then(|p| p.manifest.actions.into_iter().find(|a| a.id == *action))
                            .and_then(|a| a.hotkey)
                            .unwrap_or_default()
                    }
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
        }
        Operation::PluginToggle | Operation::PluginUninstall => {
            if let Some(id) = plugin_id(hwnd) {
                act(
                    hwnd,
                    if matches!(op, Operation::PluginToggle) {
                        Action::Toggle(id)
                    } else {
                        Action::Uninstall(id)
                    },
                );
            }
        }
        Operation::PluginBack => navigate(hwnd, Page::Plugins),
        Operation::Execute => execute(hwnd),
        Operation::Copy => copy_result(hwnd),
        Operation::AppUninstall => app_command(hwnd, crate::app_shell::Kind::Uninstall),
        Operation::AppSettings => app_command(hwnd, crate::app_shell::Kind::Settings),
        Operation::AppAdmin | Operation::AppLocation | Operation::AppCopy => {
            if matches!(op, Operation::AppAdmin)
                && selected(hwnd).is_some_and(|row| app_id(&row).is_some())
            {
                app_command(hwnd, crate::app_shell::Kind::Admin);
                return;
            }
            if let Some(row) = selected(hwnd)
                && let Some(p) = path(&row)
            {
                match op {
                    Operation::AppAdmin => run_shell(hwnd, "runas", &p, ""),
                    Operation::AppLocation => {
                        let folder = std::path::Path::new(&p)
                            .parent()
                            .unwrap_or(std::path::Path::new(&p));
                        shell_open(hwnd, &folder.to_string_lossy());
                    }
                    _ => copy(hwnd, &p),
                }
            }
        }
        Operation::Expression => {
            if let Some(value) = (*s).panel.as_ref().and_then(|p| p.copy.clone()) {
                copy(hwnd, &format!("{} = {}", (*s).input.text, value));
            }
        }
        Operation::Fill => {
            let from_history = (*s)
                .modern
                .history_selection
                .and_then(|i| (&(*s).settings.calculator_history).get(i).cloned());
            if let Some(text) =
                from_history.or_else(|| (*s).panel.as_ref().and_then(|p| p.copy.clone()))
            {
                (*s).input.text = text;
                sync_input_control(hwnd);
                (*s).modern.history_selection = None;
                rebuild(hwnd);
            }
        }
        Operation::Grouping => {
            (*s).settings.calculator_grouping = !(*s).settings.calculator_grouping;
            save_settings(hwnd);
            rebuild(hwnd);
        }
        Operation::ClearHistory => {
            if alert(hwnd, "清空计算历史？", true) {
                (*s).settings.calculator_history.clear();
                save_settings(hwnd);
                rebuild(hwnd);
            }
        }
        Operation::CommandAdmin => command_terminal(hwnd, true),
        Operation::OpenTerminal => command_terminal(hwnd, false),
        Operation::ClearOutput => {
            (*s).command_result = None;
            (*s).submitted_command.clear();
            rebuild(hwnd);
        }
        Operation::Disable => {
            if let Some(Row {
                action: Action::RecordHotkey(target),
                ..
            }) = selected(hwnd)
            {
                save_hotkey(hwnd, target, String::new());
            }
        }
    }
    sync(hwnd);
    SetFocus((*s).edit);
}

pub(super) unsafe fn record(hwnd: HWND, target: HotkeyTarget) {
    let s = state(hwnd);
    RECORD_LOCAL.store(
        matches!(target, HotkeyTarget::CaptureLocal(_)),
        Ordering::Relaxed,
    );
    (*s).modern.recording = Some(target);
    (*s).composing = false;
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
    (*s).modern.record_hook = SetWindowsHookExW(
        WH_KEYBOARD_LL,
        Some(record_hook),
        GetModuleHandleW(null()),
        0,
    );
    if (*s).modern.record_hook.is_null() {
        RECORD_WINDOW.store(0, Ordering::Relaxed);
        (*s).modern.recording = None;
        alert(hwnd, "无法开始设置快捷键，请稍后重试。", false);
    }
    sync(hwnd);
    SetFocus((*s).edit);
}
pub(super) unsafe fn cancel_recording(hwnd: HWND) {
    let s = state(hwnd);
    RECORD_WINDOW.store(0, Ordering::Relaxed);
    RECORD_LOCAL.store(false, Ordering::Relaxed);
    if !(*s).modern.record_hook.is_null() {
        UnhookWindowsHookEx((*s).modern.record_hook);
        (*s).modern.record_hook = null_mut();
    }
    (*s).modern.recording = None;
}
pub(super) unsafe fn dispose(hwnd: HWND) {
    let s = state(hwnd);
    if !(*s).modern.result_font.is_null() {
        DeleteObject((*s).modern.result_font);
        (*s).modern.result_font = null_mut();
    }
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
            let old = (*s)
                .settings
                .plugin_hotkeys
                .insert(key.clone(), name.clone());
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
                    || discover_plugins(&(*s).paths.plugins)
                        .0
                        .iter()
                        .any(|plugin| {
                            !(*s).settings.disabled_plugins.contains(&plugin.manifest.id)
                                && plugin.manifest.actions.iter().any(|action| {
                                    same(
                                        (*s).settings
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
            // Temporarily release our own registration so unchanged bindings can be recorded.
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
    (*s).modern.recording = None;
    rebuild(hwnd);
}

pub(super) unsafe fn key(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> bool {
    let s = state(hwnd);
    if s.is_null() {
        return false;
    }
    if let Some(target) = (*s).modern.recording.clone() {
        let w = if w == 0xE5 {
            MapVirtualKeyW(((l >> 16) & 0xff) as u32, MAPVK_VSC_TO_VK_EX) as usize
        } else {
            w
        };
        if [WM_KEYDOWN, WM_SYSKEYDOWN].contains(&msg) && l & (1 << 30) == 0 {
            trace(
                hwnd,
                &format!(
                    "record-key vk={w} ctrl={} alt={} shift={}",
                    GetKeyState(VK_CONTROL as i32) < 0,
                    GetKeyState(VK_MENU as i32) < 0,
                    GetKeyState(VK_SHIFT as i32) < 0
                ),
            );
            if w == VK_ESCAPE as usize {
                cancel_recording(hwnd);
                sync(hwnd);
                return true;
            }
            if w == VK_BACK as usize {
                save_hotkey(hwnd, target, String::new());
                return true;
            }
            let key = if (0x70..=0x87).contains(&w) {
                Some(format!("F{}", w - 0x6f))
            } else if (0x30..=0x5A).contains(&w) {
                char::from_u32(w as u32).map(|c| c.to_string())
            } else if [0xbc, 0xbe].contains(&w) && matches!(target, HotkeyTarget::CaptureLocal(_)) {
                Some(if w == 0xbc { "," } else { "." }.into())
            } else if w == VK_SPACE as usize {
                Some("Space".into())
            } else {
                None
            };
            if let Some(key) = key {
                let mut parts = vec![];
                for (vk, name) in [
                    (VK_CONTROL, "Ctrl"),
                    (VK_MENU, "Alt"),
                    (VK_SHIFT, "Shift"),
                    (VK_LWIN, "Win"),
                ] {
                    if GetKeyState(vk as i32) < 0 {
                        parts.push(name);
                    }
                }
                if GetKeyState(VK_RWIN as i32) < 0 && !parts.contains(&"Win") {
                    parts.push("Win");
                }
                if !parts.is_empty()
                    || (0x70..=0x87).contains(&w)
                    || matches!(target, HotkeyTarget::CaptureLocal(_))
                {
                    let name = if parts.is_empty() {
                        key
                    } else {
                        format!("{}+{key}", parts.join("+"))
                    };
                    save_hotkey(hwnd, target, name);
                }
            }
        }
        return [
            WM_KEYDOWN,
            WM_KEYUP,
            WM_SYSKEYDOWN,
            WM_SYSKEYUP,
            WM_CHAR,
            WM_SYSCHAR,
            WM_IME_STARTCOMPOSITION,
            WM_IME_ENDCOMPOSITION,
        ]
        .contains(&msg);
    }
    if (*s).composing {
        return false;
    }
    let ctrl = GetKeyState(VK_CONTROL as i32) < 0;
    let shift = GetKeyState(VK_SHIFT as i32) < 0;
    let alt = GetKeyState(VK_MENU as i32) < 0;
    let calc = (*s).input.mode == InputMode::Calculator && matches!((*s).page, Page::Home);
    let terminal = (*s).input.mode == InputMode::Terminal && matches!((*s).page, Page::Home);
    if msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN {
        let plugin = matches!((*s).page, Page::Plugins) && plugin_id(hwnd).is_some() && !(*s).busy;
        let op = if plugin && ctrl && !alt && !shift && w == VK_RETURN as usize {
            Some(Operation::PluginToggle)
        } else if plugin && ctrl && !alt && shift && w == VK_DELETE as usize {
            Some(Operation::PluginUninstall)
        } else if ctrl && w == VK_RETURN as usize {
            Some(if calc {
                Operation::Fill
            } else if terminal {
                Operation::CommandAdmin
            } else {
                Operation::AppAdmin
            })
        } else if ctrl && shift && w == 0x45 && calc {
            Some(Operation::Expression)
        } else if ctrl && !shift && w == 0x54 && calc {
            Some(Operation::Grouping)
        } else if ctrl && !shift && w == 0x4C && terminal {
            Some(Operation::ClearOutput)
        } else if alt && w == 0x54 && terminal {
            Some(Operation::OpenTerminal)
        } else if ctrl && w == 0x4F && !calc && !terminal {
            Some(Operation::AppLocation)
        } else if ctrl && shift && w == 0x43 && !calc && !terminal {
            Some(Operation::AppCopy)
        } else {
            None
        };
        if let Some(op) = op {
            if l & (1 << 30) == 0 {
                operate(hwnd, op);
            }
            return true;
        }
        if calc && [VK_UP as usize, VK_DOWN as usize].contains(&w)
            || calc && ctrl && [0x4A, 0x4B].contains(&w)
        {
            let count = (*s).settings.calculator_history.len();
            if count > 0 {
                let down = [VK_DOWN as usize, 0x4A].contains(&w);
                let next = (*s).modern.history_selection.map_or(0, |i| {
                    if down {
                        (i + 1) % count
                    } else {
                        (i + count - 1) % count
                    }
                });
                (*s).modern.history_selection = Some(next);
                SendMessageW((*s).modern.history, LB_SETCURSEL, next, 0);
            }
            return true;
        }
    }
    if msg == WM_CHAR
        && ctrl
        && shift
        && !alt
        && w == 0x7f
        && matches!((*s).page, Page::Plugins)
        && plugin_id(hwnd).is_some()
    {
        return true;
    }
    if msg == WM_CHAR
        && ctrl
        && (calc && [5, 20].contains(&w) || terminal && w == 12 || (!calc && !terminal && w == 15))
    {
        return true;
    }
    false
}

pub(super) unsafe fn app_menu(hwnd: HWND, l: LPARAM) -> bool {
    unsafe {
        let s = state(hwnd);
        if !matches!((*s).page, Page::Home) || (*s).input.mode != InputMode::Search {
            return false;
        }
        if !selected(hwnd).is_some_and(|row| matches!(row.action, Action::Launch(_))) {
            return false;
        }
        if let Some(id) = selected(hwnd).and_then(|row| app_id(&row))
            && !(*s).modern.shell_actions.contains_key(&id)
        {
            (*s).modern.shell_menu = Some((id, l, (*s).input.text.clone()));
            return true;
        }
        (*s).modern.shell_menu = None;
        let ops = (*s).modern.operations.clone();
        let menu = CreatePopupMenu();
        for (index, op) in ops.iter().enumerate() {
            let label = match op {
                Operation::Execute => "启动应用",
                Operation::AppAdmin => "管理员运行",
                Operation::AppUninstall => "卸载应用…",
                Operation::AppSettings => "应用设置",
                Operation::AppLocation => "打开所在位置",
                Operation::AppCopy => "复制完整路径",
                _ => continue,
            };
            theme::menu_item(
                menu,
                index + 1,
                label,
                match op {
                    Operation::Execute => "play",
                    Operation::AppAdmin => "shield",
                    Operation::AppUninstall => "clear",
                    Operation::AppSettings => "settings",
                    Operation::AppLocation => "folder",
                    Operation::AppCopy => "copy",
                    _ => "app",
                },
                false,
                true,
                matches!(op, Operation::AppUninstall),
                GetDpiForWindow(hwnd),
                false,
            );
        }
        let mut point = POINT {
            x: (l as u32 as u16 as i16) as i32,
            y: ((l as u32 >> 16) as u16 as i16) as i32,
        };
        if l == -1 {
            GetCursorPos(&mut point);
        }
        (*s).dialog = true;
        SetForegroundWindow(hwnd);
        let chosen = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            point.x,
            point.y,
            0,
            hwnd,
            null(),
        );
        DestroyMenu(menu);
        theme::menu_clear();
        (*s).dialog = false;
        PostMessageW(hwnd, WM_NULL, 0, 0);
        if chosen > 0
            && let Some(op) = ops.get(chosen as usize - 1)
        {
            operate(hwnd, *op);
        }
        true
    }
}
pub(super) unsafe fn menu(hwnd: HWND) {
    let s = state(hwnd);
    if matches!((*s).page, Page::Menu) {
        if let Some((page, input)) = (*s).modern.saved.take() {
            (*s).page = page;
            (*s).input = input;
            sync_input_control(hwnd);
            rebuild(hwnd);
        } else {
            navigate(hwnd, Page::Home);
        }
    } else {
        (*s).modern.saved = Some(((*s).page.clone(), (*s).input.clone()));
        navigate(hwnd, Page::Menu);
    }
}

pub(super) unsafe fn message(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    let s = state(hwnd);
    if msg == WM_NCHITTEST {
        let mut point = POINT {
            x: l as u16 as i16 as i32,
            y: (l >> 16) as u16 as i16 as i32,
        };
        ScreenToClient(hwnd, &mut point);
        let mut client = RECT::default();
        GetClientRect(hwnd, &mut client);
        if point.x >= 0
            && point.x < client.right
            && point.y >= 0
            && point.y < px(s, 62)
            && ChildWindowFromPointEx(hwnd, point, CWP_SKIPINVISIBLE) == hwnd
        {
            return Some(HTCAPTION as isize);
        }
    }
    if msg == WM_ACTIVATE && w & 0xffff == WA_INACTIVE as usize && (*s).modern.recording.is_some() {
        cancel_recording(hwnd);
        sync(hwnd);
    }
    if msg == WM_LBUTTONUP && (*s).page.hotkey_settings() && (*s).modern.recording.is_none() {
        let x = (l as u16 as i16) as i32;
        let y = ((l >> 16) as u16 as i16) as i32;
        let mut client = RECT::default();
        GetClientRect(hwnd, &mut client);
        let split = split(hwnd, client.right);
        if x >= split + px(s, 34)
            && x <= client.right - px(s, 34)
            && y >= px(s, 190)
            && y <= px(s, 233)
            && let Some(Row {
                action: Action::RecordHotkey(target),
                ..
            }) = selected(hwnd)
        {
            record(hwnd, target);
            return Some(0);
        }
    }
    if msg == WM_RECORD {
        if let Some(target) = (*s).modern.recording.clone() {
            cancel_recording(hwnd);
            if w == VK_ESCAPE as usize {
                sync(hwnd);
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
        return Some(0);
    }
    if msg == WM_HOTKEY && w == COMMAND_HOTKEY as usize {
        show(hwnd);
        (*s).page = Page::Home;
        (*s).input.reset();
        (*s).input.update(">".into());
        sync_input_control(hwnd);
        rebuild(hwnd);
        return Some(0);
    }
    if msg == WM_MEASUREITEM && theme::menu_measure(&mut *(l as *mut MEASUREITEMSTRUCT)) {
        return Some(1);
    }
    if msg == WM_DRAWITEM && theme::menu_draw(&*(l as *const DRAWITEMSTRUCT)) {
        return Some(1);
    }
    if msg == WM_MEASUREITEM {
        let item = &mut *(l as *mut MEASUREITEMSTRUCT);
        if item.CtlID == HISTORY as u32 {
            item.itemHeight = px(s, 36) as u32;
            return Some(1);
        }
    }
    if msg == WM_DRAWITEM {
        let draw = &*(l as *const DRAWITEMSTRUCT);
        if draw.CtlID == HISTORY as u32 {
            let buffer = theme::GlassPaint::region(draw.hwndItem, draw.hDC, draw.rcItem);
            let draw = DRAWITEMSTRUCT {
                hDC: buffer.dc(),
                ..*draw
            };

            let i = draw.itemID as usize;
            if let Some(expression) = (&(*s).settings.calculator_history).get(i) {
                let dc = draw.hDC;
                theme::fill(dc, &draw.rcItem, theme::BACKGROUND);
                if draw.itemState & ODS_SELECTED != 0 {
                    theme::rounded(dc, draw.rcItem, px(s, 8), theme::SELECTION, None);
                }
                let mut rr = draw.rcItem;
                rr.left += px(s, 30);
                rr.right -= px(s, 145);
                theme::icon(
                    dc,
                    RECT {
                        left: draw.rcItem.left + px(s, 7),
                        top: draw.rcItem.top + px(s, 10),
                        right: draw.rcItem.left + px(s, 22),
                        bottom: draw.rcItem.top + px(s, 25),
                    },
                    "history",
                    theme::DISABLED,
                );
                draw_text(
                    dc,
                    expression,
                    rr,
                    (*s).output_font,
                    theme::TEXT,
                    DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
                );
                let value = crate::calculator::evaluate(expression).unwrap_or_default();
                rr.left = draw.rcItem.right - px(s, 140);
                rr.right = draw.rcItem.right - px(s, 8);
                draw_text(
                    dc,
                    &value,
                    rr,
                    (*s).output_font,
                    theme::MUTED,
                    DT_SINGLELINE | DT_VCENTER | DT_RIGHT | DT_END_ELLIPSIS,
                );
            }
            return Some(1);
        }
    }
    if msg == WM_COMMAND {
        let id = w & 0xffff;
        let event = w >> 16;
        if id == 431 {
            hide(hwnd, true);
            return Some(0);
        }
        if (FIRST..FIRST + 8).contains(&id) && event == BN_CLICKED as usize {
            if let Some(op) = (&(*s).modern.operations).get(id - FIRST).copied() {
                operate(hwnd, op);
            }
            return Some(0);
        }
        if id == HISTORY && [LBN_SELCHANGE as usize, LBN_DBLCLK as usize].contains(&event) {
            let i = SendMessageW((*s).modern.history, LB_GETCURSEL, 0, 0);
            (*s).modern.history_selection = (i >= 0).then_some(i as usize);
            if event == LBN_DBLCLK as usize {
                operate(hwnd, Operation::Fill);
            }
            SetFocus((*s).edit);
            return Some(0);
        }
    }
    None
}
