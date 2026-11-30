//! Patched webview2-com-sys that embeds x64 WebView2Loader.dll inside the binary and loads it
//! on demand via LoadLibraryW + GetProcAddress so x86_64-pc-windows-gnu builds stay single-EXE
//! with zero external WebView2Loader.dll runtime dependency.
#![allow(
    non_snake_case,
    non_upper_case_globals,
    non_camel_case_types,
    dead_code,
    clippy::all
)]

pub(crate) mod embedded_loader {
    use std::{
        ffi::c_void,
        fs,
        path::PathBuf,
        sync::OnceLock,
    };
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows_core::{PCSTR, PCWSTR};

    const LOADER_DLL: &[u8] = include_bytes!("../x64/WebView2Loader.dll");

    fn module_handle() -> Option<usize> {
        static HANDLE: OnceLock<Option<usize>> = OnceLock::new();
        *HANDLE.get_or_init(|| {
            let dir = std::env::temp_dir().join("ptools-webview2-loader-0.39.1-x64");
            let _ = fs::create_dir_all(&dir);
            let dll_path: PathBuf = dir.join("WebView2Loader.dll");
            let needs_write = fs::metadata(&dll_path)
                .map(|m| m.len() != LOADER_DLL.len() as u64)
                .unwrap_or(true);
            if needs_write {
                let tmp = dir.join(format!("WebView2Loader.{}.tmp", std::process::id()));
                if fs::write(&tmp, LOADER_DLL).is_ok() {
                    if fs::rename(&tmp, &dll_path).is_err() {
                        let _ = fs::remove_file(&tmp);
                    }
                }
            }
            let wide: Vec<u16> = dll_path
                .to_string_lossy()
                .encode_utf16()
                .chain(Some(0))
                .collect();
            unsafe {
                LoadLibraryW(PCWSTR(wide.as_ptr()))
                    .ok()
                    .map(|h| h.0 as usize)
            }
        })
    }

    pub unsafe fn resolve(symbol_nul: &'static str) -> Option<*const c_void> {
        let handle = module_handle()?;
        let hmodule = windows::Win32::Foundation::HMODULE(handle as *mut c_void);
        GetProcAddress(hmodule, PCSTR(symbol_nul.as_ptr())).map(|f| f as *const c_void)
    }
}

pub mod Microsoft {
    pub mod Web {
        pub mod WebView2 {
            pub mod Win32 {
                mod windows_core {
                    macro_rules! link_webview2 {
                        ($library:literal $abi:literal fn $name:ident($($arg:ident : $ty:ty),* $(,)?) -> $ret:ty) => {
                            #[allow(non_snake_case)]
                            unsafe fn $name($($arg: $ty),*) -> $ret {
                                type Proc = unsafe extern "system" fn($($ty),*) -> $ret;
                                match crate::embedded_loader::resolve(concat!(stringify!($name), "\0")) {
                                    Some(addr) => {
                                        let func: Proc = core::mem::transmute(addr);
                                        func($($arg),*)
                                    }
                                    None => ::windows_core::HRESULT(-2147467259i32),
                                }
                            }
                        };
                    }

                    pub(crate) use ::windows_core::*;
                    pub(crate) use link_webview2 as link;
                }

                include!("bindings.rs");
            }
        }
    }
}

pub mod declared_interfaces;
