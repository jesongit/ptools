//! Discover and invoke the actual AppsFolder context commands, never guessed executables.
use windows::{
    Win32::{
        Foundation::HWND,
        System::Com::*,
        UI::{Shell::*, WindowsAndMessaging::HMENU},
    },
    core::{PCSTR, PCWSTR, PSTR},
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreatePopupMenu, DestroyMenu, GetMenuItemCount, GetMenuItemID, GetMenuStringW, MF_BYPOSITION,
};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Admin,
    Uninstall,
    Settings,
}
struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}
struct Context {
    commands: IContextMenu,
    menu: windows_sys::Win32::UI::WindowsAndMessaging::HMENU,
    _apartment: Apartment,
}
impl Drop for Context {
    fn drop(&mut self) {
        unsafe {
            DestroyMenu(self.menu);
        }
    }
}
fn classify(verb: &str, label: &str) -> Option<Kind> {
    let text = label
        .split(['(', '（'])
        .next()
        .unwrap_or(label)
        .replace(['&', ' '], "")
        .trim_end_matches(['…', '.'])
        .to_lowercase();
    match verb.to_ascii_lowercase().as_str() {
        "runas" => Some(Kind::Admin),
        "uninstall" => Some(Kind::Uninstall),
        "appsettings" => Some(Kind::Settings),
        _ if ["以管理员身份运行", "runasadministrator"].contains(&text.as_str()) => {
            Some(Kind::Admin)
        }
        _ if ["卸载", "卸载…", "uninstall"].contains(&text.as_str()) => Some(Kind::Uninstall),
        _ if ["应用设置", "appsettings"].contains(&text.as_str()) => Some(Kind::Settings),
        _ => None,
    }
}
impl Context {
    unsafe fn new(app_id: &str) -> Result<Self, String> {
        unsafe {
            if app_id.is_empty()
                || app_id.len() > 1024
                || app_id.contains(['/', '\\', '"', '\r', '\n'])
            {
                return Err("无效的应用标识".into());
            }
            CoInitializeEx(None, COINIT_APARTMENTTHREADED)
                .ok()
                .map_err(|e| e.to_string())?;
            let apartment = Apartment;
            let name: Vec<u16> = format!("shell:AppsFolder\\{app_id}")
                .encode_utf16()
                .chain(Some(0))
                .collect();
            let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(name.as_ptr()), None)
                .map_err(|e| e.to_string())?;
            let commands: IContextMenu = item
                .BindToHandler(None, &BHID_SFUIObject)
                .map_err(|e| e.to_string())?;
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return Err("无法读取系统应用操作".into());
            }
            let value = Self {
                commands,
                menu,
                _apartment: apartment,
            };
            value
                .commands
                .QueryContextMenu(HMENU(menu), 0, 1, 0x7fff, CMF_NORMAL)
                .ok()
                .map_err(|e| e.to_string())?;
            Ok(value)
        }
    }
    unsafe fn entries(&self) -> Vec<(Kind, u32)> {
        unsafe {
            let mut result = vec![];
            for index in 0..GetMenuItemCount(self.menu) {
                let id = GetMenuItemID(self.menu, index);
                if id == u32::MAX || id == 0 {
                    continue;
                }
                let mut label = [0u16; 256];
                let length = GetMenuStringW(
                    self.menu,
                    index as u32,
                    label.as_mut_ptr(),
                    label.len() as i32,
                    MF_BYPOSITION,
                );
                let mut verb = [0u16; 256];
                let _ = self.commands.GetCommandString(
                    (id - 1) as usize,
                    GCS_VERBW,
                    None,
                    PSTR(verb.as_mut_ptr().cast()),
                    verb.len() as u32,
                );
                let verb = String::from_utf16_lossy(
                    &verb[..verb.iter().position(|&c| c == 0).unwrap_or(verb.len())],
                );
                if let Some(kind) = classify(
                    &verb,
                    &String::from_utf16_lossy(&label[..length.max(0) as usize]),
                ) {
                    result.push((kind, id - 1));
                }
            }
            result
        }
    }
}
pub fn available(app_id: &str) -> Result<Vec<Kind>, String> {
    unsafe {
        Ok(Context::new(app_id)?
            .entries()
            .into_iter()
            .map(|v| v.0)
            .collect())
    }
}
pub fn invoke(app_id: &str, kind: Kind, owner: usize) -> Result<(), String> {
    unsafe {
        let context = Context::new(app_id)?;
        let id = context
            .entries()
            .into_iter()
            .find(|v| v.0 == kind)
            .ok_or("此应用未提供该系统操作")?
            .1;
        let info = CMINVOKECOMMANDINFO {
            cbSize: std::mem::size_of::<CMINVOKECOMMANDINFO>() as u32,
            hwnd: HWND(owner as *mut _),
            lpVerb: PCSTR(id as usize as *const u8),
            nShow: 1,
            ..Default::default()
        };
        context
            .commands
            .InvokeCommand(&info)
            .map_err(|e| format!("系统应用操作失败：{e}"))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_known_commands_are_promoted() {
        assert_eq!(classify("runas", "Anything"), Some(Kind::Admin));
        assert_eq!(classify("", "卸载(&U)"), Some(Kind::Uninstall));
        assert_eq!(classify("", "卸载"), Some(Kind::Uninstall));
        assert_eq!(classify("delete", "删除"), None);
    }
    #[test]
    #[ignore = "Native installed Windows Terminal capability read; never invokes a command"]
    fn terminal_commands() {
        let commands = available("Microsoft.WindowsTerminal_8wekyb3d8bbwe!App").unwrap();
        assert!(commands.contains(&Kind::Admin));
        assert!(commands.contains(&Kind::Uninstall));
    }
}
