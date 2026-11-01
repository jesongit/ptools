mod backend;
mod export;
mod model;
mod panels;
mod preview;
pub(super) mod selection;
mod ui;

use super::*;
use backend::{Clip, Command, Event, Session};
use export::Format;
use model::{Boundary, Range, TimedMark};
use std::cell::Cell;

thread_local! {static ROOT:Cell<HWND>=const{Cell::new(null_mut())};}
#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Setup,
    Preparing,
    Countdown,
    Recording,
    Paused,
    Editor,
}
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Preferences {
    system_off: bool,
    microphone_off: bool,
    region: Option<[i32; 4]>,
}
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Draft {
    marks: Vec<TimedMark>,
    trim: Option<Range>,
    current: u32,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Panel {
    None,
    Tool,
    Layers,
}
struct Record {
    app: *mut App,
    selector: HWND,
    frame: HWND,
    stage: Stage,
    region: RECT,
    custom: bool,
    preferences: Preferences,
    font: HFONT,
    small: HFONT,
    countdown_font: HFONT,
    countdown_paints: u32,
    panel: Panel,
    rail_scroll: i32,
    panel_scroll: i32,
    controls_paint_state: Option<[u64; 9]>,
    layer_labels: Vec<String>,
    finish_hotkey: bool,
    session: Option<Session>,
    countdown: u8,
    countdown_at: Instant,
    recorded: u32,
    diagnostics: serde_json::Value,
    clip: Option<Clip>,
    decoder: Option<preview::Decoder>,
    sound: Option<preview::Sound>,
    request: u64,
    pending_frame: Option<u32>,
    decoded_frame: Option<u32>,
    image: Option<RgbaImage>,
    rendered: Option<RgbaImage>,
    current: u32,
    temporary: Option<u32>,
    boundary_origin: Option<(u32, RgbaImage)>,
    range: Range,
    trim: Range,
    drag: Option<Drag>,
    marks: Vec<TimedMark>,
    undo: Vec<Vec<TimedMark>>,
    redo: Vec<Vec<TimedMark>>,
    selected: Option<usize>,
    tool: usize,
    color: u32,
    stroke: i32,
    text_edit: Option<TextEdit>,
    playing: Option<(Instant, u32)>,
    format: Format,
    output_width: u32,
    output_fps: u32,
    export: Option<export::Job>,
    export_destination: Option<PathBuf>,
    export_progress: u32,
    status: String,
    tooltip: HWND,
    tooltip_texts: Vec<Vec<u16>>,
}
enum Drag {
    Boundary(Boundary),
    Playhead,
    Draw,
    Move([i32; 2], Vec<[i32; 2]>),
    RailScroll(i32, i32),
    PanelScroll(i32, i32),
}
struct TextEdit {
    hwnd: HWND,
    point: [i32; 2],
    index: Option<usize>,
    composing: bool,
}
pub(super) fn is_open() -> bool {
    ROOT.with(|root| !root.get().is_null())
}
unsafe fn data(hwnd: HWND) -> *mut Record {
    unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Record }
}
pub(super) unsafe fn open(app: &mut App) -> Result<()> {
    unsafe {
        let existing = ROOT.with(Cell::get);
        if !existing.is_null() {
            if matches!((*data(existing)).stage, Stage::Recording | Stage::Paused) {
                command(existing, 210)?;
                return Ok(());
            }
            let target = if (*data(existing)).stage == Stage::Setup {
                (*data(existing)).selector
            } else {
                existing
            };
            ShowWindow(target, SW_RESTORE);
            SetForegroundWindow(target);
            return Ok(());
        }
        let preferences: Preferences = read_json(&app.root.join("recording-settings.json"))?;
        let region = preferences
            .region
            .map(|r| RECT {
                left: r[0],
                top: r[1],
                right: r[2],
                bottom: r[3],
            })
            .filter(|r| r.left < r.right && r.top < r.bottom)
            .unwrap_or_else(|| ui::monitor_rect(null_mut()));
        let mut value = Box::new(Record {
            app,
            selector: null_mut(),
            frame: null_mut(),
            stage: Stage::Setup,
            region,
            custom: preferences.region.is_some(),
            preferences,
            font: null_mut(),
            small: null_mut(),
            countdown_font: null_mut(),
            countdown_paints: 0,
            panel: Panel::None,
            rail_scroll: 0,
            panel_scroll: 0,
            controls_paint_state: None,
            layer_labels: vec![],
            finish_hotkey: false,
            session: None,
            countdown: 3,
            countdown_at: Instant::now(),
            recorded: 0,
            diagnostics: serde_json::Value::Null,
            clip: None,
            decoder: None,
            sound: None,
            request: 0,
            pending_frame: None,
            decoded_frame: None,
            image: None,
            rendered: None,
            current: 0,
            temporary: None,
            boundary_origin: None,
            range: Range::full(1),
            trim: Range::full(1),
            drag: None,
            marks: vec![],
            undo: vec![],
            redo: vec![],
            selected: None,
            tool: 0,
            color: toolbar::COLORS[0],
            stroke: 3,
            text_edit: None,
            playing: None,
            format: Format::Gif,
            output_width: 960,
            output_fps: 15,
            export: None,
            export_destination: None,
            export_progress: 0,
            status: String::new(),
            tooltip: null_mut(),
            tooltip_texts: vec![],
        });
        let class = wide("ptools.record.window");
        let module = GetModuleHandleW(null());
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(proc),
            hInstance: module,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: class.as_ptr(),
            ..zeroed()
        };
        RegisterClassExW(&wc);
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            class.as_ptr(),
            wide("ptools 录屏").as_ptr(),
            WS_POPUP | WS_THICKFRAME,
            200,
            160,
            520,
            270,
            null_mut(),
            null_mut(),
            module,
            (&mut *value as *mut Record).cast(),
        );
        if hwnd.is_null() {
            return Err("无法打开录屏窗口".into());
        }
        let _ = Box::into_raw(value);
        ROOT.with(|root| root.set(hwnd));
        ui::create_controls(hwnd);
        ui::font(hwnd);
        ui::resize_stage(hwnd, true);
        ui::layout(hwnd);
        SetTimer(hwnd, 1, 33, None);
        if let Err(error) = command(hwnd, 201) {
            DestroyWindow(hwnd);
            return Err(error);
        }
        Ok(())
    }
}
pub(super) unsafe fn shutdown() {
    unsafe {
        let hwnd = ROOT.with(Cell::get);
        if !hwnd.is_null() {
            finish_text(hwnd, true);
            DestroyWindow(hwnd);
        }
    }
}
pub(super) unsafe fn dialog_message(message: &MSG) -> bool {
    unsafe {
        let root = ROOT.with(Cell::get);
        if root.is_null() || GetAncestor(message.hwnd, GA_ROOT) != root {
            return false;
        }
        let ptr = data(root);
        if ptr.is_null() {
            return false;
        }
        let editing = (*ptr)
            .text_edit
            .as_ref()
            .is_some_and(|edit| edit.hwnd == message.hwnd);
        let key = if message.message == WM_KEYDOWN && !editing {
            canvas_key(message.hwnd, message.wParam, message.lParam)
        } else {
            message.wParam
        };
        if message.message == WM_KEYDOWN
            && key == VK_RETURN as usize
            && !editing
            && message.hwnd != root
        {
            let mut class = [0u16; 16];
            let length = GetClassNameW(message.hwnd, class.as_mut_ptr(), class.len() as i32);
            if String::from_utf16_lossy(&class[..length.max(0) as usize])
                .eq_ignore_ascii_case("button")
            {
                SendMessageW(message.hwnd, BM_CLICK, 0, 0);
                return true;
            }
        }
        if message.message == WM_KEYDOWN
            && !editing
            && message.hwnd != root
            && (GetKeyState(VK_CONTROL as i32) < 0
                || [
                    VK_ESCAPE as usize,
                    VK_LEFT as usize,
                    VK_RIGHT as usize,
                    VK_DELETE as usize,
                    VK_SPACE as usize,
                    0x56,
                    0x41,
                    0x52,
                    0x54,
                    0x50,
                    0x4d,
                ]
                .contains(&key))
        {
            SendMessageW(root, WM_KEYDOWN, key, message.lParam);
            return true;
        }
        message.message == WM_KEYDOWN
            && message.wParam == VK_TAB as usize
            && IsDialogMessageW(root, message) != 0
    }
}
unsafe fn preference(value: &Record) {
    unsafe {
        let _ = write_json(
            &(*value.app).root.join("recording-settings.json"),
            &value.preferences,
        );
    }
}
pub(super) unsafe fn region_selected(hwnd: HWND, region: RECT) {
    unsafe {
        if IsWindow(hwnd) != 0 {
            let value = &mut *data(hwnd);
            value.region = region;
            value.custom = true;
            value.preferences.region = Some([region.left, region.top, region.right, region.bottom]);
            preference(value);
            ShowWindow(hwnd, SW_SHOW);
            SetForegroundWindow(hwnd);
            ui::layout(hwnd);
            ui::invalidate(hwnd);
        }
    }
}
pub(super) unsafe fn region_cancelled(hwnd: HWND) {
    unsafe {
        if IsWindow(hwnd) != 0 {
            (*data(hwnd)).selector = null_mut();
            DestroyWindow(hwnd);
        }
    }
}
impl Record {
    fn editing_clip_range(&self) -> bool {
        self.tool == 0 && self.selected.is_none()
    }
    fn active_range(&self) -> Range {
        if self.editing_clip_range() {
            self.trim
        } else {
            self.selected
                .and_then(|index| self.marks.get(index))
                .map_or(self.range, |mark| Range {
                    start: mark.range[0],
                    end: mark.range[1],
                })
        }
    }
    fn set_range(&mut self, range: Range) {
        if self.editing_clip_range() {
            self.trim = range;
        } else if let Some(index) = self.selected {
            if let Some(mark) = self.marks.get_mut(index) {
                mark.range = [range.start, range.end];
            }
        } else {
            self.range = range;
        }
    }
    fn remember(&mut self) {
        self.status.clear();
        if self.undo.len() >= 32 {
            self.undo.remove(0);
        }
        self.undo.push(self.marks.clone());
        self.redo.clear();
    }
    fn request_frame(&mut self, frame: u32) {
        if self.pending_frame == Some(frame)
            || (self.pending_frame.is_none() && self.decoded_frame == Some(frame))
        {
            return;
        }
        self.request += 1;
        self.pending_frame = Some(frame);
        if let Some(decoder) = &self.decoder
            && let Some(send) = &decoder.requests
        {
            let _ = send.send((self.request, frame));
        }
    }
    fn rebuild(&mut self) {
        if let (Some(image), Some(frame)) = (&self.image, self.decoded_frame) {
            let hidden = self.text_edit.as_ref().and_then(|edit| edit.index);
            let marks: Vec<_> = self
                .marks
                .iter()
                .enumerate()
                .filter(|(index, _)| Some(*index) != hidden)
                .map(|(_, mark)| mark.clone())
                .collect();
            match model::composite(image.clone(), &marks, frame) {
                Ok(image) => self.rendered = Some(image),
                Err(error) => self.status = error,
            }
        }
    }
    fn stop_playing(&mut self) {
        self.playing = None;
        if let Some(sound) = &self.sound {
            sound.stop();
        }
    }
    fn save_draft(&self) {
        if self.stage == Stage::Editor
            && let Some(clip) = &self.clip
        {
            let draft = Draft {
                marks: self.marks.clone(),
                trim: Some(self.trim),
                current: self.current,
            };
            let _ = write_json(&clip.directory.join("edit.json"), &draft);
        }
    }
    fn seek(&mut self, frame: u32) {
        let range = if self.playing.is_some() {
            self.trim
        } else {
            self.active_range()
        };
        self.current = range.clamp(frame);
        self.temporary = None;
        self.request_frame(self.current);
    }
}
unsafe fn edit_clip(hwnd: HWND, clip: Clip) {
    unsafe {
        let value = &mut *data(hwnd);
        value.stop_playing();
        value.decoder = None;
        value.sound = None;
        selection::close_frame(hwnd);
        if value.finish_hotkey {
            UnregisterHotKey(hwnd, 0x5241);
            value.finish_hotkey = false;
        }
        value.panel = Panel::None;
        value.rail_scroll = 0;
        value.layer_labels.clear();
        value.stage = Stage::Editor;
        value.current = 0;
        value.temporary = None;
        value.range = Range::full(clip.frames);
        value.trim = value.range;
        value.marks.clear();
        value.undo.clear();
        value.redo.clear();
        value.selected = None;
        value.image = None;
        value.rendered = None;
        value.decoded_frame = None;
        value.pending_frame = None;
        value.boundary_origin = None;
        value.output_width = 960.min(clip.width);
        value.decoder = Some(preview::Decoder::new(clip.clone()));
        if clip.audio {
            match preview::Sound::new(&clip.wave(), hwnd as usize) {
                Ok(sound) => value.sound = Some(sound),
                Err(error) => value.status = format!("{error}；导出仍保留声音"),
            }
        }
        match read_json::<Draft>(&clip.directory.join("edit.json")) {
            Ok(draft) => {
                value.marks = draft
                    .marks
                    .into_iter()
                    .filter(|mark| {
                        !mark.mark.points.is_empty()
                            && mark.range[0] <= mark.range[1]
                            && mark.range[1] < clip.frames
                            && (1..=8).contains(&mark.mark.width)
                    })
                    .collect();
                if let Some(trim) = draft.trim
                    && trim.start <= trim.end
                    && trim.end < clip.frames
                {
                    value.trim = trim;
                }
                value.current = draft.current.min(clip.frames - 1);
            }
            Err(error) => value.status = format!("编辑草稿读取失败：{error}"),
        }
        value.clip = Some(clip);
        value.request_frame(value.current);
        SetWindowDisplayAffinity(hwnd, 0);
        ui::resize_stage(hwnd, false);
        ui::layout(hwnd);
        ui::invalidate(hwnd);
    }
}
unsafe fn finish_text(hwnd: HWND, accept: bool) {
    unsafe {
        let value = &mut *data(hwnd);
        if let Some(edit) = value.text_edit.take() {
            let label = text(edit.hwnd);
            DestroyWindow(edit.hwnd);
            if accept && let Some(index) = edit.index {
                value.remember();
                if label.trim().is_empty() {
                    value.marks.remove(index);
                    value.selected = None;
                } else {
                    value.marks[index].mark.text = label.clone();
                    value.selected = Some(index);
                }
            } else if accept && !label.trim().is_empty() {
                value.remember();
                let range = value.active_range();
                value.marks.push(TimedMark {
                    mark: Mark {
                        tool: Tool::Text,
                        points: vec![edit.point],
                        text: label,
                        color: value.color,
                        width: value.stroke,
                    },
                    range: [range.start, range.end],
                    mosaic: false,
                });
                value.selected = Some(value.marks.len() - 1);
            }
            value.rebuild();
            SetFocus(hwnd);
            ui::layout(hwnd);
            ui::invalidate(hwnd);
        }
    }
}
unsafe fn command(hwnd: HWND, id: usize) -> Result<()> {
    unsafe {
        if id == 405 {
            finish_text(hwnd, true);
            let format = (*data(hwnd)).format;
            let Some(path) = ui::save_dialog(hwnd, format) else {
                return Ok(());
            };
            (*data(hwnd)).export_destination = Some(path);
            return start_export(hwnd);
        }

        if id != 701 {
            finish_text(hwnd, true);
        }
        let value = &mut *data(hwnd);
        match id {
            900 => {
                PostMessageW(hwnd, WM_CLOSE, 0, 0);
            }
            201 => {
                value.save_draft();
                value.stop_playing();
                value.decoder = None;
                value.sound = None;
                value.clip = None;
                value.stage = Stage::Setup;
                ShowWindow(hwnd, SW_HIDE);
                let app = &mut *value.app;
                let before = app.windows.clone();
                if let Err(error) = capture(app, false, false) {
                    ShowWindow(hwnd, SW_SHOW);
                    return Err(error);
                }
                if let Some(window) = app.windows.difference(&before).copied().next() {
                    let overlay = window as HWND;
                    (*view(overlay)).record_region = hwnd;
                    (*view(overlay)).text_selection_enabled = false;
                    value.selector = overlay;
                }
            }
            202 => {
                value.region = ui::monitor_rect(hwnd);
                value.custom = false;
                value.preferences.region = None;
                preference(value);
            }
            203 | 204 => {
                let checked = SendMessageW(GetDlgItem(hwnd, id as i32), BM_GETCHECK, 0, 0)
                    != BST_UNCHECKED as isize;
                if id == 203 {
                    value.preferences.system_off = !checked;
                } else {
                    value.preferences.microphone_off = !checked;
                }
                preference(value);
            }
            205 => {
                value.session = Some(Session::new(
                    &(*value.app).root,
                    value.region,
                    !value.preferences.system_off,
                    !value.preferences.microphone_off,
                )?);
                value.finish_hotkey =
                    RegisterHotKey(hwnd, 0x5241, MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT, 0x34) != 0;
                ui::finish_hotkey_hint(hwnd);
                value.stage = Stage::Preparing;
                value.status.clear();
                value.recorded = 0;
                SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
                ui::resize_stage(hwnd, false);
            }
            206 => {
                let clip: Clip = read_json(&(*value.app).root.join("recording-last.json"))?;
                if !clip.video().is_file() || clip.frames == 0 || clip.width < 2 || clip.height < 2
                {
                    return Err("没有可恢复的录屏草稿".into());
                }
                edit_clip(hwnd, clip);
                return Ok(());
            }
            210 => {
                if value.stage == Stage::Paused {
                    SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
                }
                if let Some(session) = &value.session {
                    let _ = session.commands.send(if value.stage == Stage::Paused {
                        Command::Resume
                    } else {
                        Command::Pause
                    });
                }
            }
            211 => {
                if let Some(session) = &value.session {
                    let _ = session.commands.send(Command::Stop);
                    value.status = "正在完成录制…".into();
                }
            }
            300..=305 => {
                value.status.clear();
                value.stop_playing();
                if !value.editing_clip_range() {
                    value.range = value.active_range();
                }
                if value.tool != id - 300 || id == 300 {
                    value.selected = None;
                }
                value.panel_scroll = 0;
                value.tool = id - 300;
                value.panel = if id == 300 && value.selected.is_none() {
                    Panel::None
                } else {
                    Panel::Tool
                };
                value.seek(value.current);
            }
            306 => {
                value.status.clear();
                if let Some(previous) = value.undo.pop() {
                    value.redo.push(value.marks.clone());
                    value.marks = previous;
                    value.selected = None;
                    value.rebuild();
                }
            }
            307 => {
                value.status.clear();
                if let Some(next) = value.redo.pop() {
                    value.undo.push(value.marks.clone());
                    value.marks = next;
                    value.selected = None;
                    value.rebuild();
                }
            }
            308 => {
                value.stop_playing();
                value.panel = if value.panel == Panel::Layers {
                    Panel::None
                } else {
                    Panel::Layers
                };
            }
            430 => {
                let index = SendMessageW(GetDlgItem(hwnd, 430), LB_GETCURSEL, 0, 0);
                if index >= 0 {
                    return command(hwnd, 5000 + index as usize);
                }
            }
            5000..=9999 => {
                let index = id - 5000;
                if index < value.marks.len() {
                    value.stop_playing();
                    value.selected = Some(index);
                    value.tool = 0;
                    value.color = value.marks[index].mark.color;
                    value.stroke = value.marks[index].mark.width;
                    value.range = Range {
                        start: value.marks[index].range[0],
                        end: value.marks[index].range[1],
                    };
                    value.current = value.range.clamp(value.current);
                    value.request_frame(value.current);
                }
            }
            320..=325 => {
                value.color = toolbar::COLORS[id - 320];
                if let Some(index) = value.selected {
                    value.remember();
                    value.color = toolbar::COLORS[id - 320];
                    value.marks[index].mark.color = value.color;
                    value.rebuild();
                }
            }
            326 => {
                value.stroke = if value.stroke >= 8 {
                    1
                } else {
                    value.stroke + 1
                };
                if let Some(index) = value.selected {
                    value.remember();
                    value.marks[index].mark.width = value.stroke;
                    value.rebuild();
                }
            }
            327 => {
                if let Some(index) = value.selected {
                    value.remember();
                    value.marks.remove(index);
                    value.selected = None;
                    value.rebuild();
                }
            }
            400 => {
                if value.playing.is_some() {
                    value.stop_playing();
                } else {
                    value.selected = None;
                    value.range = Range::full(value.clip.as_ref().unwrap().frames);
                    if value.current >= value.trim.end {
                        value.current = value.trim.start;
                    }
                    value.current = value.trim.clamp(value.current);
                    value.playing = Some((Instant::now(), value.current));
                    if let Some(sound) = &value.sound
                        && let Err(error) = sound.play(value.current, value.trim.end)
                    {
                        value.status = error;
                    }
                    value.request_frame(value.current);
                }
            }
            402 => {
                value.format = Format::Gif;
                value.status.clear();
            }
            403 => {
                value.format = Format::Mp4;
                value.status.clear();
            }
            404 => {
                value.export_destination = None;
                return start_export(hwnd);
            }
            407 => {
                value.stop_playing();
                let range = Range::full(value.clip.as_ref().unwrap().frames);
                if value.editing_clip_range() {
                    value.trim = range;
                } else {
                    value.range = range;
                    if let Some(i) = value.selected {
                        value.remember();
                        value.marks[i].range = [range.start, range.end];
                    }
                }
            }
            410 => {
                let Some(selected) = ui::parameter_menu(hwnd, 410) else {
                    return Ok(());
                };
                value.output_width = match selected {
                    0 => value.clip.as_ref().map_or(960, |clip| clip.width),
                    1 => 1280,
                    2 => 960,
                    _ => 640,
                };
            }
            411 => {
                let Some(selected) = ui::parameter_menu(hwnd, 411) else {
                    return Ok(());
                };
                value.output_fps = match selected {
                    0 => 15,
                    1 => 10,
                    _ => 5,
                };
            }
            _ => {}
        }
        ui::layout(hwnd);
        ui::invalidate(hwnd);
        Ok(())
    }
}
unsafe fn start_export(hwnd: HWND) -> Result<()> {
    unsafe {
        let value = &mut *data(hwnd);
        if value.export.is_some() {
            return Ok(());
        }
        let clip = value.clip.clone().ok_or("没有录制内容")?;
        if value.drag.take().is_some() {
            ReleaseCapture();
        }
        value.temporary = None;
        if let Some((frame, image)) = value.boundary_origin.take() {
            value.decoded_frame = Some(frame);
            value.image = Some(image);
            value.rebuild();
        }
        value.request_frame(value.current);
        value.stop_playing();
        value.export_progress = 0;
        value.status = "正在导出…".into();
        value.export = Some(export::Job::start(
            clip,
            value.marks.clone(),
            value.trim,
            value.format,
            value.output_width,
            value.output_fps,
        ));
        ui::layout(hwnd);
        ui::invalidate(hwnd);
        Ok(())
    }
}
unsafe fn poll(hwnd: HWND) {
    unsafe {
        let mut events = Vec::new();
        {
            let value = &mut *data(hwnd);
            if let Some(session) = &value.session {
                while let Ok(event) = session.events.try_recv() {
                    events.push(event);
                }
            }
        }
        for event in events {
            let value = &mut *data(hwnd);
            match event {
                Event::Ready => {
                    value.stage = Stage::Countdown;
                    value.countdown = 3;
                    value.countdown_at = Instant::now();
                }
                Event::Started => {
                    if !value.frame.is_null() {
                        InvalidateRect(value.frame, null(), 0);
                    }
                    value.stage = Stage::Recording;
                    value.status.clear();
                    SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
                }
                Event::Paused => {
                    value.stage = Stage::Paused;
                    SetWindowDisplayAffinity(hwnd, 0);
                }
                Event::Progress(frames, diagnostics) => {
                    value.recorded = frames;
                    value.diagnostics = diagnostics;
                }
                Event::Done(clip, error) => {
                    if let Some(session) = &mut value.session {
                        session.completed();
                    }
                    value.session = None;
                    value.status = error.unwrap_or_default();
                    edit_clip(hwnd, clip);
                }
                Event::Error(error) => {
                    if let Some(session) = &mut value.session {
                        session.completed();
                    }
                    value.session = None;
                    if value.finish_hotkey {
                        UnregisterHotKey(hwnd, 0x5241);
                        value.finish_hotkey = false;
                    }
                    if error == "已取消录制" {
                        DestroyWindow(hwnd);
                        return;
                    }
                    value.stage = Stage::Setup;
                    value.status = if error == "已取消录制" {
                        String::new()
                    } else {
                        error
                    };
                    SetWindowDisplayAffinity(hwnd, 0);
                    selection::close_frame(hwnd);
                    PostMessageW(hwnd, WM_APP + 25, 0, 0);
                }
            }
            ui::layout(hwnd);
            ui::invalidate(hwnd);
        }
        let value = &mut *data(hwnd);
        if value.stage == Stage::Countdown && !value.frame.is_null() {
            let mut r = RECT::default();
            GetClientRect(value.frame, &mut r);
            let radius = (GetDpiForWindow(hwnd).max(96) as i32 * 100) / 96;
            let center = RECT {
                left: r.right / 2 - radius,
                top: r.bottom / 2 - radius,
                right: r.right / 2 + radius,
                bottom: r.bottom / 2 + radius,
            };
            InvalidateRect(value.frame, &center, 0);
            UpdateWindow(value.frame);
        }
        if value.stage == Stage::Countdown && value.countdown_at.elapsed().as_secs() >= 1 {
            value.countdown_at = Instant::now();
            value.countdown = value.countdown.saturating_sub(1);
            if value.countdown == 0
                && let Some(session) = &value.session
            {
                let _ = session.commands.send(Command::Start);
                value.stage = Stage::Preparing;
            }
            ui::invalidate(hwnd);
        }
        if let Some((started, first)) = value.playing {
            let frame =
                first + (started.elapsed().as_secs_f64() * crate::record_media::FPS as f64) as u32;
            if frame >= value.trim.end {
                value.current = value.trim.end;
                value.request_frame(value.current);
                value.stop_playing();
                ui::layout(hwnd);
                ui::invalidate(hwnd);
            } else if frame != value.current {
                value.current = frame;
                value.request_frame(frame);
                ui::invalidate(hwnd);
            }
        }
        let decoded = value.decoder.as_ref().and_then(|decoder| {
            decoder
                .latest
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .take()
        });
        if let Some((request, frame, result)) = decoded
            && request == value.request
        {
            value.pending_frame = None;
            match result {
                Ok(image) => {
                    value.image = Some(image);
                    value.decoded_frame = Some(frame);
                    value.rebuild();
                }
                Err(error) => {
                    value.status = error;
                    value.stop_playing();
                }
            }
            ui::invalidate(hwnd);
        }
        let mut exports = Vec::new();
        if let Some(job) = &value.export {
            while let Ok(event) = job.events.try_recv() {
                exports.push(event);
            }
        }
        for event in exports {
            let value = &mut *data(hwnd);
            match event {
                export::Event::Progress(progress) => value.export_progress = progress,
                export::Event::Done(result) => {
                    if let Some(job) = &mut value.export {
                        job.completed();
                    }
                    value.export = None;
                    match result {
                        Ok(path) => {
                            let result = if let Some(destination) = value.export_destination.take()
                            {
                                ui::save_file(&path, &destination).map(|_| "已保存".to_owned())
                            } else {
                                ui::copy_file(hwnd, &path).map(|_| "已复制文件".to_owned())
                            };
                            value.status = result.unwrap_or_else(|error| error);
                        }
                        Err(error) => value.status = error,
                    }
                    ui::layout(hwnd);
                }
            }
            ui::invalidate(hwnd);
        }
    }
}

unsafe extern "system" fn proc(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if message == WM_NCCREATE {
            let create = &*(l as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
        }
        let ptr = data(hwnd);
        if ptr.is_null() {
            return DefWindowProcW(hwnd, message, w, l);
        }
        match message {
            WM_NCCALCSIZE => return 0,
            WM_ERASEBKGND => return 1,
            WM_PAINT | WM_PRINTCLIENT => {
                ui::paint(hwnd, message, w);
                return 0;
            }
            WM_ENTERIDLE => {
                theme::menu_idle();
                return 0;
            }
            WM_MEASUREITEM if theme::menu_measure(&mut *(l as *mut MEASUREITEMSTRUCT)) => return 1,
            WM_DRAWITEM if theme::menu_draw(&*(l as *const DRAWITEMSTRUCT)) => return 1,
            WM_DRAWITEM if (*(l as *const DRAWITEMSTRUCT)).CtlID == 430 => {
                panels::draw_layer(hwnd, &*(l as *const DRAWITEMSTRUCT));
                return 1;
            }
            WM_DRAWITEM => {
                ui::draw_native_button(hwnd, &*(l as *const DRAWITEMSTRUCT));
                ui::invalidate(hwnd);
                return 1;
            }
            WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC | WM_CTLCOLORLISTBOX => {
                let dc = w as HDC;
                SetTextColor(dc, theme::TEXT);
                SetBkColor(dc, theme::SURFACE);
                return theme::material_brush(dc, theme::surface_brush()) as isize;
            }
            WM_COMMAND => {
                if (w >> 16) as u32 == EN_KILLFOCUS && w & 0xffff == 701 {
                    finish_text(hwnd, true);
                } else if ((w >> 16) == 0 || (w >> 16) as u32 == CBN_SELCHANGE)
                    && let Err(error) = command(hwnd, w & 0xffff)
                {
                    (*ptr).status = error;
                    ui::layout(hwnd);
                    ui::invalidate(hwnd);
                }
                return 0;
            }
            WM_HOTKEY if w == 0x5241 => {
                let _ = command(hwnd, 211);
                return 0;
            }
            WM_MOUSEWHEEL => {
                panels::wheel(hwnd, ((w >> 16) as u16) as i16 as i32, l);
                return 0;
            }
            WM_TIMER if w == 1 => {
                poll(hwnd);
                return 0;
            }
            WM_SIZE => {
                if w == SIZE_MINIMIZED as usize {
                    (*ptr).stop_playing();
                }
                ui::layout(hwnd);
                ui::invalidate(hwnd);
                return 0;
            }
            WM_DPICHANGED => {
                let r = &*(l as *const RECT);
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                ui::font(hwnd);
                if matches!(
                    (*ptr).stage,
                    Stage::Preparing | Stage::Countdown | Stage::Recording | Stage::Paused
                ) {
                    ui::resize_stage(hwnd, false);
                }
                ui::layout(hwnd);
                return 0;
            }
            WM_GETMINMAXINFO => {
                ui::minmax(hwnd, &mut *(l as *mut MINMAXINFO));
                return 0;
            }
            WM_NCHITTEST => return ui::hit_test(hwnd, l),
            WM_LBUTTONDBLCLK => {
                ui::double_click(hwnd, l);
                return 0;
            }
            WM_LBUTTONDOWN | WM_MOUSEMOVE | WM_LBUTTONUP | WM_CAPTURECHANGED => {
                ui::mouse(hwnd, message, l);
                return 0;
            }
            WM_KEYDOWN if l & (1 << 30) != 0 && w == VK_SPACE as usize => {
                return 0;
            }
            WM_KEYDOWN => {
                ui::key(hwnd, canvas_key(hwnd, w, l));
                return 0;
            }
            WM_DISPLAYCHANGE if matches!((*ptr).stage, Stage::Recording | Stage::Paused) => {
                let _ = command(hwnd, 211);
                return 0;
            }
            message if message == WM_APP + 25 => {
                if let Err(error) = command(hwnd, 201) {
                    alert(hwnd, &error);
                    DestroyWindow(hwnd);
                }
                return 0;
            }
            WM_CLOSE
                if matches!(
                    (*ptr).stage,
                    Stage::Preparing | Stage::Countdown | Stage::Recording | Stage::Paused
                ) =>
            {
                let _ = command(hwnd, 211);
                return 0;
            }
            WM_CLOSE => {
                finish_text(hwnd, true);
                DestroyWindow(hwnd);
                return 0;
            }
            WM_NCDESTROY => {
                selection::close_frame(hwnd);
                if (*ptr).finish_hotkey {
                    UnregisterHotKey(hwnd, 0x5241);
                }
                if !(*ptr).countdown_font.is_null() {
                    DeleteObject((*ptr).countdown_font);
                }
                if !(*ptr).selector.is_null() {
                    let overlay = (*ptr).selector;
                    (*ptr).selector = null_mut();
                    (*view(overlay)).record_region = null_mut();
                    DestroyWindow(overlay);
                }
                KillTimer(hwnd, 1);
                ROOT.with(|root| root.set(null_mut()));
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                let mut value = Box::from_raw(ptr);
                value.save_draft();
                value.stop_playing();
                value.export = None;
                value.session = None;
                value.decoder = None;
                value.sound = None;
                if !value.font.is_null() {
                    DeleteObject(value.font);
                }
                if !value.small.is_null() {
                    DeleteObject(value.small);
                }
                PostMessageW((*value.app).hwnd, WM_IDLE, 0, 0);
                return 0;
            }
            message if message == WM_APP + 24 => {
                if w == 1 && (*ptr).stage == Stage::Countdown {
                    selection::render_countdown(hwnd);
                }
                ui::diagnostics(hwnd);
                return 0;
            }
            _ => {}
        }
        DefWindowProcW(hwnd, message, w, l)
    }
}
