//! Light two-pane launcher, explicit actions and configurable hotkeys.
// Raw-pointer field borrows must be explicit under dangerous_implicit_autorefs.
#![allow(clippy::needless_borrow)]
use super::*;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

const WM_RECORD: u32 = WM_APP + 45;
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
#[derive(Clone)]
pub(super) enum HotkeyTarget {
    Search,
    Command,
    Plugin(String, String),
}
#[derive(Clone, Copy)]
enum Operation {
    Execute,
    AppAdmin,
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
}
#[derive(Default)]
pub(super) struct Modern {
    buttons: Vec<HWND>,
    operations: Vec<Operation>,
    history: HWND,
    recording: Option<HotkeyTarget>,
    record_hook: HHOOK,
    saved: Option<(Page, InputState)>,
    history_selection: Option<usize>,
    details: String,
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
        WS_CHILD | WS_VSCROLL | LBS_NOTIFY as u32 | LBS_NOINTEGRALHEIGHT as u32,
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

unsafe fn selected(hwnd: HWND) -> Option<Row> {
    let s = state(hwnd);
    let index = SendMessageW((*s).list, LB_GETCURSEL, 0, 0);
    (&(*s).rows).get(index as usize).cloned()
}
fn path(row: &Row) -> Option<String> {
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

pub(super) unsafe fn sync(hwnd: HWND) {
    let s = state(hwnd);
    if (*s).modern.buttons.is_empty() {
        return;
    }
    let mut rc = RECT::default();
    GetClientRect(hwnd, &mut rc);
    let split = rc.right * 60 / 100;
    let mut actions = vec![];
    let details;
    if (*s).modern.recording.is_some() {
        details="请按新的组合键\n\n支持 Ctrl、Alt、Shift、Win + 字母、数字或 Space\n\nEsc 取消 · Backspace 取消此热键\n冲突时保留原配置".into();
    } else if let Some(panel) = &(*s).panel {
        if panel.terminal {
            actions = vec![
                (Operation::Execute, "执行 / 重新执行     Enter"),
                (Operation::CommandAdmin, "管理员终端执行   Ctrl+Enter"),
                (Operation::ClearOutput, "清空输出                 Ctrl+L"),
                (Operation::OpenTerminal, "在终端中打开           Alt+T"),
            ];
            details = format!(
                "Windows PowerShell\n\n{}\n\n每次独立执行\n最长 30 秒 · 最多 1 MiB 输出\n\n管理员执行在独立窗口中显示结果",
                (*s).command_directory.display()
            );
        } else {
            actions = vec![
                (Operation::Execute, "复制结果                      Enter"),
                (Operation::Expression, "复制完整算式  Ctrl+Shift+E"),
                (Operation::Fill, "继续计算                Ctrl+Enter"),
                (Operation::Grouping, "切换千分位格式        Ctrl+T"),
                (Operation::ClearHistory, "清空计算历史"),
            ];
            details = panel.copy.as_deref().map(conversions).unwrap_or_else(|| {
                "支持算术、pi、e、sqrt、abs、sin、cos、tan、ln、log\n\n三角函数使用弧度".into()
            });
        }
    } else if let Some(row) = selected(hwnd) {
        actions.push((
            Operation::Execute,
            match row.action {
                Action::Launch(_) => "启动应用                     Enter",
                Action::RecordHotkey(_) => "录制快捷键                  Enter",
                _ => "执行操作                     Enter",
            },
        ));
        if let Some(p) = path(&row) {
            actions.extend([
                (Operation::AppAdmin, "以管理员启动          Ctrl+Enter"),
                (Operation::AppLocation, "打开所在位置              Ctrl+O"),
                (Operation::AppCopy, "复制路径          Ctrl+Shift+C"),
            ]);
            details = format!("{}\n\n{}\n\n{}", row.title, row.subtitle, p);
        } else {
            if matches!(row.action, Action::RecordHotkey(_)) {
                actions.push((Operation::Disable, "取消此热键"));
            }
            details = format!("{}\n\n{}", row.title, row.subtitle);
        }
    } else {
        details = "搜索应用或系统功能\n\n输入 = 进入计算\n输入 > 进入命令\n\nTab 打开菜单".into();
    }
    (*s).modern.details = details;
    (*s).modern.operations = actions.iter().map(|a| a.0).collect();
    for (i, &button) in (*s).modern.buttons.iter().enumerate() {
        let visible = i < actions.len();
        if visible {
            SetWindowTextW(button, wide(actions[i].1).as_ptr());
            MoveWindow(
                button,
                split + px(s, 20),
                px(s, 84 + i as i32 * 43),
                rc.right - split - px(s, 40),
                px(s, 35),
                1,
            );
            SendMessageW(button, WM_SETFONT, (*s).small_font as usize, 1);
            let enabled = !(i == 0
                && (*s).panel.as_ref().is_some_and(|p| {
                    if p.terminal {
                        (*s).command_running || (*s).input.text.trim().is_empty()
                    } else {
                        p.copy.is_none()
                    }
                }));
            EnableWindow(button, i32::from(enabled));
        }
        ShowWindow(button, if visible { SW_SHOWNA } else { SW_HIDE });
    }
    if (*s).panel.is_some() {
        MoveWindow(
            (*s).copy_button,
            split + px(s, 20),
            rc.bottom - px(s, 80),
            rc.right - split - px(s, 40),
            px(s, 32),
            1,
        );
        SetWindowTextW(
            (*s).copy_button,
            wide(if (*s).copied {
                "已复制 ✓"
            } else {
                "复制结果    Ctrl+Shift+C"
            })
            .as_ptr(),
        );
    }
    let calculator = (*s).panel.as_ref().is_some_and(|p| !p.terminal);
    ShowWindow(
        (*s).modern.history,
        if calculator { SW_SHOWNA } else { SW_HIDE },
    );
    if calculator {
        let history = (*s).modern.history;
        SendMessageW(history, LB_RESETCONTENT, 0, 0);
        for expression in &(*s).settings.calculator_history {
            let result = crate::calculator::evaluate(expression).unwrap_or_default();
            SendMessageW(
                history,
                LB_ADDSTRING,
                0,
                wide(&format!("{expression}   = {result}")).as_ptr() as isize,
            );
        }
        MoveWindow(
            history,
            px(s, 24),
            px(s, 238),
            split - px(s, 48),
            (rc.bottom - px(s, 284)).max(1),
            1,
        );
        SendMessageW(history, WM_SETFONT, (*s).small_font as usize, 1);
        if let Some(i) = (*s).modern.history_selection {
            SendMessageW(history, LB_SETCURSEL, i, 0);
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
fn conversions(value: &str) -> String {
    if let Ok(n) = value.parse::<i64>() {
        format!(
            "HEX    {n:#X}\n\nBIN    {n:b}\n\n按字节换算\n{:.2} KiB\n{:.2} MiB",
            n as f64 / 1024.0,
            n as f64 / 1048576.0
        )
    } else {
        "进制转换适用于 64 位整数\n\n支持算术、常量及常用函数".into()
    }
}

pub(super) unsafe fn paint(hwnd: HWND, printed: Option<HDC>) {
    let s = state(hwnd);
    let mut ps = PAINTSTRUCT::default();
    let dc = printed.unwrap_or_else(|| BeginPaint(hwnd, &mut ps));
    let mut rc = RECT::default();
    GetClientRect(hwnd, &mut rc);
    let split = rc.right * 60 / 100;
    theme::fill(dc, &rc, theme::BACKGROUND);
    theme::fill(
        dc,
        &RECT {
            left: split,
            top: px(s, 64),
            right: rc.right,
            bottom: rc.bottom - px(s, 38),
        },
        theme::SURFACE,
    );
    for r in [
        RECT {
            left: 0,
            top: px(s, 63),
            right: rc.right,
            bottom: px(s, 64),
        },
        RECT {
            left: split,
            top: px(s, 64),
            right: split + 1,
            bottom: rc.bottom - px(s, 38),
        },
        RECT {
            left: 0,
            top: rc.bottom - px(s, 38),
            right: rc.right,
            bottom: rc.bottom - px(s, 37),
        },
    ] {
        theme::fill(dc, &r, theme::BORDER);
    }
    let mode = match (*s).input.mode {
        InputMode::Search => "⌕",
        InputMode::Calculator => "=",
        InputMode::Terminal => ">",
    };
    draw_text(
        dc,
        mode,
        RECT {
            left: px(s, 16),
            top: px(s, 14),
            right: px(s, 45),
            bottom: px(s, 50),
        },
        (*s).search_font,
        theme::ACCENT,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
    );
    let top = px(s, 94 + (*s).modern.operations.len() as i32 * 43);
    draw_text(
        dc,
        &(*s).modern.details,
        RECT {
            left: split + px(s, 24),
            top,
            right: rc.right - px(s, 24),
            bottom: rc.bottom - px(s, 90),
        },
        (*s).small_font,
        theme::MUTED,
        DT_WORDBREAK | DT_NOPREFIX,
    );
    if let Some(panel) = &(*s).panel {
        draw_text(
            dc,
            &panel.title,
            RECT {
                left: px(s, 24),
                top: px(s, 83),
                right: split - px(s, 24),
                bottom: px(s, 109),
            },
            (*s).font,
            if panel.error {
                theme::DANGER
            } else {
                theme::TEXT
            },
            DT_SINGLELINE,
        );
        if !panel.terminal {
            draw_text(
                dc,
                "计算历史 · ↑↓ / Ctrl+J/K 选择 · Ctrl+Enter 回填",
                RECT {
                    left: px(s, 24),
                    top: px(s, 210),
                    right: split - px(s, 15),
                    bottom: px(s, 234),
                },
                (*s).small_font,
                theme::MUTED,
                DT_SINGLELINE | DT_END_ELLIPSIS,
            );
        }
    } else if (*s).rows.is_empty() {
        draw_text(
            dc,
            "没有匹配结果\n\n输入应用名称、拼音或首字母",
            RECT {
                left: px(s, 28),
                top: px(s, 100),
                right: split - px(s, 28),
                bottom: rc.bottom - px(s, 55),
            },
            (*s).font,
            theme::MUTED,
            DT_WORDBREAK,
        );
    }
    let status = if (*s).modern.recording.is_some() {
        "正在录制快捷键 · Esc 取消".into()
    } else if let Some(p) = &(*s).panel {
        if p.terminal {
            "PowerShell · 按次执行".into()
        } else {
            "实时计算".into()
        }
    } else {
        (*s).status.clone()
    };
    draw_text(
        dc,
        &status,
        RECT {
            left: px(s, 20),
            top: rc.bottom - px(s, 30),
            right: rc.right / 2,
            bottom: rc.bottom - px(s, 6),
        },
        (*s).small_font,
        theme::MUTED,
        DT_SINGLELINE | DT_END_ELLIPSIS,
    );
    draw_text(
        dc,
        "Tab 菜单 · Ctrl+R 刷新 · Esc 返回",
        RECT {
            left: rc.right / 2,
            top: rc.bottom - px(s, 30),
            right: rc.right - px(s, 18),
            bottom: rc.bottom - px(s, 6),
        },
        (*s).small_font,
        theme::MUTED,
        DT_SINGLELINE | DT_RIGHT,
    );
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
        Operation::Execute => execute(hwnd),
        Operation::AppAdmin | Operation::AppLocation | Operation::AppCopy => {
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
        alert(hwnd, "无法开始热键录制，请稍后重试。", false);
    }
    sync(hwnd);
    SetFocus((*s).edit);
}
pub(super) unsafe fn cancel_recording(hwnd: HWND) {
    let s = state(hwnd);
    RECORD_WINDOW.store(0, Ordering::Relaxed);
    if !(*s).modern.record_hook.is_null() {
        UnhookWindowsHookEx((*s).modern.record_hook);
        (*s).modern.record_hook = null_mut();
    }
    (*s).modern.recording = None;
}
unsafe fn save_hotkey(hwnd: HWND, target: HotkeyTarget, name: String) {
    cancel_recording(hwnd);
    let s = state(hwnd);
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
            let key = if (0x30..=0x5A).contains(&w) {
                char::from_u32(w as u32).map(|c| c.to_string())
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
                if !parts.is_empty() {
                    let name = format!("{}+{key}", parts.join("+"));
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
        let op = if ctrl && w == VK_RETURN as usize {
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
        && (calc && [5, 20].contains(&w) || terminal && w == 12 || (!calc && !terminal && w == 15))
    {
        return true;
    }
    false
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
                let key = if w == VK_SPACE as usize {
                    "Space".into()
                } else {
                    char::from_u32(w as u32).unwrap_or(' ').to_string()
                };
                save_hotkey(hwnd, target, format!("{}+{key}", parts.join("+")));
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
    if msg == WM_COMMAND {
        let id = w & 0xffff;
        let event = w >> 16;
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
