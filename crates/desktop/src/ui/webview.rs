//! Lightweight wry (WebView2) child surface embedded inside the native Win32 launcher window.
#![allow(unsafe_op_in_unsafe_fn)]

use super::{history, icons};
use raw_window_handle::{HandleError, HasWindowHandle, RawWindowHandle, Win32WindowHandle};
use std::{num::NonZeroIsize, path::PathBuf, sync::mpsc::Sender};
use windows_sys::Win32::{Foundation::HWND, UI::WindowsAndMessaging::PostMessageW};
use wry::{
    Rect, Theme, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows,
    dpi::{PhysicalPosition, PhysicalSize},
    http::{Response, StatusCode, header::CONTENT_TYPE},
};

const INDEX_HTML: &str = include_str!("../../../../ui/launcher/index.html");
const STYLES_CSS: &str = include_str!("../../../../ui/launcher/styles.css");
const APP_JS: &str = include_str!("../../../../ui/launcher/app.js");
const ICONS_JS: &str = include_str!("../../../../ui/launcher/icons.js");

struct ParentHwnd(HWND);

impl HasWindowHandle for ParentHwnd {
    fn window_handle(&self) -> Result<raw_window_handle::WindowHandle<'_>, HandleError> {
        let hwnd = NonZeroIsize::new(self.0 as isize).ok_or(HandleError::Unavailable)?;
        let handle = Win32WindowHandle::new(hwnd);
        Ok(unsafe { raw_window_handle::WindowHandle::borrow_raw(RawWindowHandle::Win32(handle)) })
    }
}

pub struct LauncherWebView {
    _context: WebContext,
    webview: WebView,
}

impl LauncherWebView {
    pub unsafe fn new(
        hwnd: HWND,
        data_dir: PathBuf,
        history_root: PathBuf,
        width: i32,
        height: i32,
        ipc_tx: Sender<String>,
        ipc_msg: u32,
    ) -> Result<Self, String> {
        let mut context = WebContext::new(Some(data_dir));
        let owner = hwnd as usize;
        let webview = WebViewBuilder::new_with_web_context(&mut context)
            .with_bounds(Rect {
                position: PhysicalPosition::new(0, 0).into(),
                size: PhysicalSize::new(width.max(1) as u32, height.max(1) as u32).into(),
            })
            .with_background_color((255, 255, 255, 255))
            .with_hotkeys_zoom(false)
            .with_default_context_menus(false)
            .with_browser_accelerator_keys(false)
            .with_theme(Theme::Light)
            .with_custom_protocol("ptools".into(), move |_webview_id, request| {
                let uri = request.uri();
                let path = uri.path();
                match path {
                    "/" | "/index.html" => response(StatusCode::OK, "text/html; charset=utf-8", INDEX_HTML.as_bytes()),
                    "/styles.css" => response(StatusCode::OK, "text/css; charset=utf-8", STYLES_CSS.as_bytes()),
                    "/app.js" => response(StatusCode::OK, "application/javascript; charset=utf-8", APP_JS.as_bytes()),
                    "/icons.js" => response(StatusCode::OK, "application/javascript; charset=utf-8", ICONS_JS.as_bytes()),
                    "/brand.png" => response(StatusCode::OK, "image/png", icons::brand_png()),
                    "/icon" => {
                        let raw_path = uri
                            .query()
                            .and_then(icons::icon_request_path)
                            .unwrap_or_default();
                        if let Some(png) = icons::file_icon_png(&raw_path) {
                            let mut result = response(StatusCode::OK, "image/png", &png);
                            result.headers_mut().insert("Cache-Control", "no-store".parse().unwrap());
                            result
                        } else {
                            response(StatusCode::NOT_FOUND, "text/plain", b"not found")
                        }
                    }
                    _ if path.starts_with("/history-image/") => {
                        match history::serve_image(&history_root, &path["/history-image/".len()..]) {
                            Some(bytes) => response(StatusCode::OK, "image/png", &bytes),
                            None => response(StatusCode::NOT_FOUND, "text/plain", b"not found"),
                        }
                    }
                    _ => response(StatusCode::NOT_FOUND, "text/plain", b"not found"),
                }
            })
            .with_ipc_handler(move |req| {
                let body = req.into_body();
                if ipc_tx.send(body).is_ok() {
                    PostMessageW(owner as HWND, ipc_msg, 0, 0);
                }
            })
            .with_url("http://ptools.localhost/index.html")
            .build_as_child(&ParentHwnd(hwnd))
            .map_err(|e| format!("初始化 WebView2 失败（请确认系统已安装 Microsoft Edge WebView2 Runtime）：{e}"))?;

        Ok(Self {
            _context: context,
            webview,
        })
    }

    pub fn resize(&self, width: i32, height: i32) {
        let _ = self.webview.set_bounds(Rect {
            position: PhysicalPosition::new(0, 0).into(),
            size: PhysicalSize::new(width.max(1) as u32, height.max(1) as u32).into(),
        });
    }

    pub fn focus(&self) {
        let _ = self.webview.focus();
    }

    pub fn send(&self, payload: &serde_json::Value) {
        if let Ok(json) = serde_json::to_string(payload) {
            let script = format!("window.__ptoolsReceive&&window.__ptoolsReceive({json});");
            let _ = self.webview.evaluate_script(&script);
        }
    }
}

fn response(status: StatusCode, mime: &str, body: &[u8]) -> Response<std::borrow::Cow<'static, [u8]>> {
    Response::builder()
        .status(status)
        .header(CONTENT_TYPE, mime)
        .header("Cache-Control", "public, max-age=3600")
        .body(std::borrow::Cow::Owned(body.to_vec()))
        .unwrap()
}
