use ptools_core::*;
use std::{
    collections::HashMap,
    io::Write,
    process::{Child, Command, Stdio},
};

struct Session {
    child: Child,
    _job: PluginJob,
}
impl Session {
    fn shutdown(&mut self) {
        // EOF lets the native recorder finish its MP4 and persist its draft.
        // The job still provides bounded cleanup for an unresponsive plugin.
        self.child.stdin.take();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            if std::time::Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Default)]
pub struct Sessions {
    workers: HashMap<String, Session>,
    pub(crate) switching: Option<String>,
}

impl Sessions {
    pub fn has_open_windows(&self) -> bool {
        #[repr(C)]
        struct Probe {
            pid: u32,
            open: u32,
        }
        unsafe extern "system" fn check(
            hwnd: windows_sys::Win32::Foundation::HWND,
            param: isize,
        ) -> i32 {
            unsafe {
                use windows_sys::Win32::UI::WindowsAndMessaging::{
                    GetClassNameW, GetWindowThreadProcessId, IsWindowVisible,
                };
                let probe = param as *mut Probe;
                let mut pid = 0;
                GetWindowThreadProcessId(hwnd, &mut pid);
                if pid == (*probe).pid {
                    let mut class = [0u16; 128];
                    let len = GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32);
                    let class = String::from_utf16_lossy(&class[..len.max(0) as usize]);
                    // Native tools can temporarily hide or suspend redraw. Their window
                    // lifetime, not one sampled WS_VISIBLE bit, protects unsaved work.
                    if IsWindowVisible(hwnd) != 0
                        || matches!(
                            class.as_str(),
                            "ptools.capture.view" | "ptools.record.window"
                        )
                    {
                        std::ptr::write_volatile(std::ptr::addr_of_mut!((*probe).open), 1);
                    }
                }
                1
            }
        }
        self.workers.values().any(|session| {
            let mut probe = Probe {
                pid: session.child.id(),
                open: 0,
            };
            unsafe {
                windows_sys::Win32::UI::WindowsAndMessaging::EnumWindows(
                    Some(check),
                    std::ptr::addr_of_mut!(probe) as isize,
                );
                std::ptr::read_volatile(std::ptr::addr_of!(probe.open)) != 0
            }
        })
    }
    pub fn invoke(
        &mut self,
        paths: &Paths,
        settings: &Settings,
        id: &str,
        action: &str,
    ) -> Result<()> {
        self.invoke_region(paths, settings, id, action, None)
    }

    pub fn invoke_region(
        &mut self,
        paths: &Paths,
        settings: &Settings,
        id: &str,
        action: &str,
        region: Option<[i32; 4]>,
    ) -> Result<()> {
        self.send(paths, settings, id, action, region, None, None, "invoke")
    }

    pub fn invoke_item(
        &mut self,
        paths: &Paths,
        settings: &Settings,
        id: &str,
        action: &str,
        item_id: &str,
    ) -> Result<()> {
        self.send(
            paths,
            settings,
            id,
            action,
            None,
            Some(item_id),
            None,
            "invoke",
        )
    }

    pub fn invoke_items(
        &mut self,
        paths: &Paths,
        settings: &Settings,
        id: &str,
        action: &str,
        item_ids: &[String],
    ) -> Result<()> {
        self.send(
            paths,
            settings,
            id,
            action,
            None,
            None,
            Some(item_ids),
            "invoke",
        )
    }

    pub fn prepare_capture(&mut self, paths: &Paths, settings: &Settings) -> Result<()> {
        if let Some(session) = self.workers.get_mut("capture")
            && session
                .child
                .try_wait()
                .map_err(|e| e.to_string())?
                .is_none()
        {
            return Ok(());
        }
        self.send(
            paths, settings, "capture", "capture", None, None, None, "prepare",
        )
    }

    fn send(
        &mut self,
        paths: &Paths,
        settings: &Settings,
        id: &str,
        action: &str,
        region: Option<[i32; 4]>,
        item_id: Option<&str>,
        item_ids: Option<&[String]>,
        operation: &str,
    ) -> Result<()> {
        if self.switching.as_deref() == Some(id)
            || self
                .workers
                .get(id)
                .is_some_and(|s| s.child.stdin.is_none())
                && !self.finished(id)
        {
            return Err("插件正在切换版本，请稍后重试".into());
        }
        if settings.disabled_plugins.contains(id) {
            return Err("插件已停用".into());
        }
        let plugin = load_plugin(&paths.plugins.join(id))?;
        let exe = interactive_executable(&plugin, action)?;
        let mut request = serde_json::json!({"protocol_version":2,"operation":operation,"action":action,"data_dir":paths.root.join("plugin-data").join(id)});
        if let Some(region) = region {
            request["region"] = serde_json::json!(region);
        }
        if let Some(item_id) = item_id {
            request["item_id"] = serde_json::json!(item_id);
        }
        if let Some(item_ids) = item_ids {
            request["item_ids"] = serde_json::json!(item_ids);
        }
        let mut bytes = serde_json::to_vec(&request).map_err(|e| e.to_string())?;
        bytes.push(b'\n');
        for attempt in 0..2 {
            if let Some(session) = self.workers.get_mut(id)
                && session
                    .child
                    .try_wait()
                    .map_err(|e| e.to_string())?
                    .is_some()
            {
                self.workers.remove(id);
            }
            if !self.workers.contains_key(id) {
                use std::os::windows::process::CommandExt;
                let mut child = Command::new(&exe)
                    .arg("--interactive")
                    .current_dir(&plugin.directory)
                    .creation_flags(0x08000000)
                    .stdin(Stdio::piped())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .map_err(|e| format!("无法打开 {}：{e}", plugin.manifest.name))?;
                let job = match PluginJob::attach(&child) {
                    Ok(job) => job,
                    Err(error) => {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err(error);
                    }
                };
                unsafe {
                    windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(
                        child.id(),
                    );
                }
                self.workers
                    .insert(id.to_owned(), Session { child, _job: job });
                if id == "capture" && operation == "invoke" {
                    let mut prepare = serde_json::to_vec(&serde_json::json!({
                        "protocol_version":2,"operation":"prepare","action":"capture",
                        "data_dir":paths.root.join("plugin-data").join(id)
                    }))
                    .map_err(|e| e.to_string())?;
                    prepare.push(b'\n');
                    if let Err(error) = self
                        .workers
                        .get_mut(id)
                        .unwrap()
                        .child
                        .stdin
                        .as_mut()
                        .unwrap()
                        .write_all(&prepare)
                    {
                        self.stop(id);
                        if attempt == 1 {
                            return Err(format!("插件无法接收预热请求：{error}"));
                        }
                        continue;
                    }
                }
            }
            if operation == "invoke" {
                // Startup prewarming's foreground grant expires on later user input.
                // Renew it for each real action dispatched to the resident worker.
                unsafe {
                    windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(
                        self.workers.get(id).unwrap().child.id(),
                    );
                }
            }
            let result = self
                .workers
                .get_mut(id)
                .unwrap()
                .child
                .stdin
                .as_mut()
                .ok_or_else(|| "插件输入已关闭".to_owned())
                .and_then(|input| input.write_all(&bytes).map_err(|e| e.to_string()));
            match result {
                Ok(()) => return Ok(()),
                Err(error) => {
                    self.stop(id);
                    if attempt == 1 {
                        return Err(format!("插件无法接收动作：{error}"));
                    }
                }
            }
        }
        unreachable!()
    }

    // An automatic update may request a graceful exit but must never kill
    // a recorder or a worker that is still flushing data.
    fn finished(&mut self, id: &str) -> bool {
        self.workers
            .get_mut(id)
            .is_none_or(|s| matches!(s.child.try_wait(), Ok(Some(_))))
    }
    pub fn release_idle(&mut self, id: &str) -> bool {
        if self.has_open_windows() {
            return false;
        }
        let Some(session) = self.workers.get_mut(id) else {
            return true;
        };
        session.child.stdin.take();
        if !self.finished(id) {
            return false;
        }
        self.workers.remove(id);
        true
    }
    pub fn stop(&mut self, id: &str) {
        if let Some(mut session) = self.workers.remove(id) {
            session.shutdown();
        }
    }
}

impl Drop for Sessions {
    fn drop(&mut self) {
        for (_, mut session) in self.workers.drain() {
            session.shutdown();
        }
    }
}

pub fn hotkey(value: &str) -> Option<(u32, u32)> {
    let mut modifiers = 0;
    let mut key = None;
    for part in value.split('+').map(str::trim) {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" => modifiers |= 2,
            "alt" => modifiers |= 1,
            "shift" => modifiers |= 4,
            "win" => modifiers |= 8,
            "space" if key.is_none() => key = Some(32),
            _ if key.is_none() && ptools_core::capture_keys::function_key(part).is_some() => {
                key = ptools_core::capture_keys::function_key(part);
            }
            _ => {
                if key.is_none() && part.len() == 1 && part.as_bytes()[0].is_ascii_alphanumeric() {
                    key = Some(part.as_bytes()[0].to_ascii_uppercase() as u32);
                } else {
                    return None;
                }
            }
        }
    }
    if modifiers == 0 && !key.is_some_and(|key| (0x70..=0x87).contains(&key)) {
        None
    } else {
        key.map(|key| (modifiers | 0x4000, key))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hotkeys_require_modifiers_except_function_keys_and_reject_multiple_primary_keys() {
        assert_eq!(hotkey("Ctrl+1"), Some((0x4002, 49)));
        assert_eq!(hotkey("F1"), Some((0x4000, 0x70)));
        assert_eq!(hotkey("Ctrl+F1"), Some((0x4002, 0x70)));
        assert_eq!(hotkey("Alt+Shift+F24"), Some((0x4005, 0x87)));
        for invalid in ["F0", "F25", "F1+F2"] {
            assert!(hotkey(invalid).is_none());
        }
        assert_eq!(hotkey("Alt+Shift+Space"), Some((0x4005, 32)));
        for invalid in ["Ctrl+A+B", "Ctrl+Space+A", "Ctrl", "A", "Ctrl+unknown"] {
            assert!(hotkey(invalid).is_none(), "{invalid}");
        }
    }
}
