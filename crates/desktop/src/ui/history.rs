//! Host-side image history for the embedded launcher panel.
//!
//! The capture plugin (`ptools-capture.exe`) owns the screenshot store, OCR engine and
//! thumbnail/preview files. The launcher does **not** duplicate that engine. Instead it:
//!
//! * reads the small `images/index.json` manifest directly (same data directory, same user),
//!   so the gallery renders instantly without a round-trip;
//! * asks the capture plugin for OCR text over the existing stdin protocol (`history_ocr`);
//! * serves thumbnails/previews straight from disk through the launcher custom protocol.
//!
//! Remove/clear go through the manifest contract; pin/replay are delegated to the plugin so
//! the pinned image keeps its native window behaviour.
#![allow(unsafe_op_in_unsafe_fn)]

use ptools_core::{Result, now, read_json, write_json};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};

static WRITES: Mutex<()> = Mutex::new(());

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct HistoryItem {
    pub id: String,
    pub created: u64,
    pub source: String,
    pub width: u32,
    pub height: u32,
}

pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() < 80 && id.bytes().all(|b| b.is_ascii_digit() || b == b'-')
}

pub struct History {
    root: PathBuf,
    days: u32,
}

const FILES: &[&str] = &[
    ".png",
    "-thumb.png",
    "-screen.png",
    "-capture.json",
    "-screen.pending.png",
    "-capture.pending",
    "-replay.pending",
];

impl History {
    pub fn new(root: &Path, days: u32) -> Result<Self> {
        let root = root.join("images");
        std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        Ok(Self {
            root,
            days: days.clamp(1, 3650),
        })
    }

    /// Same retention/pruning contract as the capture plugin's `history::History::list`.
    pub fn list(&self) -> Result<Vec<HistoryItem>> {
        let _guard = WRITES.lock().unwrap_or_else(|e| e.into_inner());
        let mut items: Vec<HistoryItem> = read_json(&self.root.join("index.json"))?;
        let before = items.len();
        let cutoff = now().saturating_sub(self.days as u64 * 86400);
        items.retain(|item| {
            if !valid_id(&item.id) {
                return false;
            }
            if item.created < cutoff {
                for suffix in FILES {
                    let _ = std::fs::remove_file(self.root.join(format!("{}{suffix}", item.id)));
                }
                false
            } else {
                let exists = self.root.join(format!("{}.png", item.id)).is_file();
                if !exists {
                    for suffix in FILES {
                        let _ = std::fs::remove_file(self.root.join(format!("{}{suffix}", item.id)));
                    }
                }
                exists
            }
        });
        if items.len() != before {
            write_json(&self.root.join("index.json"), &items)?;
        }
        items.sort_by(|a, b| b.created.cmp(&a.created).then_with(|| b.id.cmp(&a.id)));
        Ok(items)
    }

    pub fn has_replay(&self, id: &str) -> bool {
        valid_id(id)
            && self.root.join(format!("{id}-capture.json")).is_file()
            && self.root.join(format!("{id}-screen.png")).is_file()
    }
}

/// Serve a thumbnail or preview PNG from the capture history store.
/// `rest` is `<thumb|preview>/<id>`; ids are validated before touching the filesystem.
pub fn serve_image(root: &Path, rest: &str) -> Option<Vec<u8>> {
    let (kind, id) = rest.split_once('/')?;
    if !valid_id(id) {
        return None;
    }
    let images = root.join("images");
    let path = match kind {
        "thumb" => {
            let thumb = images.join(format!("{id}-thumb.png"));
            if thumb.is_file() {
                thumb
            } else {
                images.join(format!("{id}.png"))
            }
        }
        "preview" => images.join(format!("{id}.png")),
        _ => return None,
    };
    std::fs::read(path).ok()
}

pub fn relative_age(created: u64) -> String {
    let age = now().saturating_sub(created);
    if age < 60 {
        "刚刚".into()
    } else if age < 3600 {
        format!("{}分钟前", age / 60)
    } else if age < 86400 {
        format!("{}小时前", age / 3600)
    } else {
        format!("{}天前", age / 86400)
    }
}

/// `YYYY-MM-DD HH:MM:SS` in local time, matching the capture plugin's gallery cards
/// (same FILETIME → local conversion, so DST is handled identically).
pub fn local_time(created: u64) -> String {
    // Windows FILETIME epoch is 1601-01-01; Unix epoch is 1970-01-01.
    let ticks = created
        .saturating_add(11_644_473_600)
        .saturating_mul(10_000_000);
    use windows_sys::Win32::{
        Foundation::{FILETIME, SYSTEMTIME},
        Storage::FileSystem::FileTimeToLocalFileTime,
        System::Time::FileTimeToSystemTime,
    };
    let time = unsafe {
        let utc = FILETIME {
            dwLowDateTime: ticks as u32,
            dwHighDateTime: (ticks >> 32) as u32,
        };
        let mut local: FILETIME = std::mem::zeroed();
        let mut st: SYSTEMTIME = std::mem::zeroed();
        if FileTimeToLocalFileTime(&utc, &mut local) == 0 || FileTimeToSystemTime(&local, &mut st) == 0
        {
            return created.to_string();
        }
        st
    };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        time.wYear, time.wMonth, time.wDay, time.wHour, time.wMinute, time.wSecond
    )
}
