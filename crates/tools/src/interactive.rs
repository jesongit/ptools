use serde::Deserialize;
use std::{
    io::{BufRead, Read},
    path::PathBuf,
};
use windows_sys::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{PostMessageW, WM_APP},
};

pub const WM_INVOKE: u32 = WM_APP + 20;

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Invocation {
    pub protocol_version: u32,
    pub operation: String,
    pub action: String,
    pub data_dir: PathBuf,
    #[serde(default)]
    pub region: Option<[i32; 4]>,
    #[serde(default)]
    pub item_id: Option<String>,
    #[serde(default)]
    pub item_ids: Option<Vec<String>>,
}

impl Invocation {
    fn valid(&self) -> bool {
        self.protocol_version == 2
            && self.data_dir.is_absolute()
            && (self.operation == "invoke"
                || (self.operation == "prepare"
                    && self.action == "capture"
                    && self.region.is_none()))
    }
}

pub fn read_invocations(hwnd: HWND) {
    let window = hwnd as usize;
    std::thread::spawn(move || {
        let mut input = std::io::stdin().lock();
        loop {
            let mut bytes = Vec::new();
            let read = input.by_ref().take(65537).read_until(b'\n', &mut bytes);
            match read {
                Ok(0) | Err(_) => {
                    unsafe {
                        PostMessageW(window as HWND, WM_INVOKE, 0, 0);
                    }
                    break;
                }
                Ok(_) if bytes.len() <= 65536 && bytes.last() == Some(&b'\n') => {
                    if let Ok(request) = serde_json::from_slice::<Invocation>(&bytes)
                        && request.valid()
                    {
                        let ptr = Box::into_raw(Box::new(request));
                        if unsafe { PostMessageW(window as HWND, WM_INVOKE, 0, ptr as isize) } == 0
                        {
                            unsafe {
                                drop(Box::from_raw(ptr));
                            }
                            break;
                        }
                    }
                }
                _ => {
                    unsafe {
                        PostMessageW(window as HWND, WM_INVOKE, 0, 0);
                    }
                    break;
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prepare_is_limited_to_the_capture_action_without_a_region() {
        let mut request = Invocation {
            protocol_version: 2,
            operation: "prepare".into(),
            action: "capture".into(),
            data_dir: std::env::temp_dir(),
            region: None,
            item_id: None,
            item_ids: None,
        };
        assert!(request.valid());
        request.action = "pin".into();
        assert!(!request.valid());
        request.action = "capture".into();
        request.region = Some([0, 0, 100, 100]);
        assert!(!request.valid());
        request.region = None;
        request.operation = "unknown".into();
        assert!(!request.valid());
        request.operation = "prepare".into();
        request.data_dir = "relative".into();
        assert!(!request.valid());
    }
}
