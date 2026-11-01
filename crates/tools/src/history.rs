use image::{RgbaImage, imageops::FilterType};
use ptools_core::{Result, now, read_json, write_json};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock, mpsc},
    time::{SystemTime, UNIX_EPOCH},
};

static WRITES: Mutex<()> = Mutex::new(());
const FILES: &[&str] = &[
    ".png",
    "-thumb.png",
    "-screen.png",
    "-capture.json",
    "-screen.pending.png",
    "-capture.pending",
    "-replay.pending",
];
enum ReplayWrite {
    Save(PathBuf, String, RgbaImage, serde_json::Value),
    Flush(mpsc::Sender<()>),
}
static REPLAYS: OnceLock<mpsc::SyncSender<ReplayWrite>> = OnceLock::new();

fn replay_writer() -> &'static mpsc::SyncSender<ReplayWrite> {
    REPLAYS.get_or_init(|| {
        let (tx, rx) = mpsc::sync_channel(2);
        std::thread::spawn(move || {
            for task in rx {
                match task {
                    ReplayWrite::Flush(done) => {
                        let _ = done.send(());
                    }
                    ReplayWrite::Save(root, id, image, state) => {
                        let pending = root.join(format!("{id}-screen.pending.png"));
                        let metadata = root.join(format!("{id}-capture.pending"));
                        let saved = (|| -> Result<()> {
                            use image::{
                                ImageEncoder,
                                codecs::png::{CompressionType, FilterType, PngEncoder},
                            };
                            let file = fs::File::create(&pending).map_err(|e| e.to_string())?;
                            PngEncoder::new_with_quality(
                                file,
                                CompressionType::Fast,
                                FilterType::Sub,
                            )
                            .write_image(
                                image.as_raw(),
                                image.width(),
                                image.height(),
                                image::ExtendedColorType::Rgba8,
                            )
                            .map_err(|e| e.to_string())?;
                            fs::write(
                                &metadata,
                                serde_json::to_vec(&state).map_err(|e| e.to_string())?,
                            )
                            .map_err(|e| e.to_string())?;
                            let _guard = WRITES.lock().unwrap_or_else(|e| e.into_inner());
                            if !root.join(format!("{id}.png")).is_file() {
                                return Ok(());
                            }
                            fs::rename(&pending, root.join(format!("{id}-screen.png")))
                                .map_err(|e| e.to_string())?;
                            fs::rename(&metadata, root.join(format!("{id}-capture.json")))
                                .map_err(|e| e.to_string())?;
                            Ok(())
                        })();
                        let _ = fs::remove_file(pending);
                        let _ = fs::remove_file(metadata);
                        let _ = fs::remove_file(root.join(format!("{id}-replay.pending")));
                        if let Err(error) = saved {
                            let _ = fs::write(
                                root.join("last-replay-error.txt"),
                                format!("{id}: {error}"),
                            );
                        }
                    }
                }
            }
        });
        tx
    })
}

pub fn flush_replays() {
    if let Some(writer) = REPLAYS.get() {
        let (tx, rx) = mpsc::channel();
        if writer.send(ReplayWrite::Flush(tx)).is_ok() {
            let _ = rx.recv();
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct HistoryItem {
    pub id: String,
    pub created: u64,
    pub source: String,
    pub width: u32,
    pub height: u32,
}

pub struct History {
    root: PathBuf,
    days: u32,
}

impl History {
    pub fn new(root: &Path, days: u32) -> Result<Self> {
        let root = root.join("images");
        fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        Ok(Self {
            root,
            days: days.clamp(1, 3650),
        })
    }
    fn valid(id: &str) -> bool {
        !id.is_empty() && id.len() < 80 && id.bytes().all(|b| b.is_ascii_digit() || b == b'-')
    }
    pub fn list(&self) -> Result<Vec<HistoryItem>> {
        let _guard = WRITES.lock().unwrap_or_else(|e| e.into_inner());
        self.list_unlocked()
    }
    fn list_unlocked(&self) -> Result<Vec<HistoryItem>> {
        let mut items: Vec<HistoryItem> = read_json(&self.root.join("index.json"))?;
        let before = items.len();
        let cutoff = now().saturating_sub(self.days as u64 * 86400);
        items.retain(|item| {
            if !Self::valid(&item.id) {
                return false;
            }
            if item.created < cutoff {
                for suffix in FILES {
                    let _ = fs::remove_file(self.root.join(format!("{}{suffix}", item.id)));
                }
                false
            } else {
                let exists = self.root.join(format!("{}.png", item.id)).is_file();
                if !exists {
                    for suffix in FILES {
                        let _ = fs::remove_file(self.root.join(format!("{}{suffix}", item.id)));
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
    pub fn add(&self, image: &RgbaImage, source: &str) -> Result<HistoryItem> {
        let _guard = WRITES.lock().unwrap_or_else(|e| e.into_inner());
        let id = format!(
            "{}-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(|e| e.to_string())?
                .as_nanos(),
            std::process::id()
        );
        let item = HistoryItem {
            id,
            created: now(),
            source: source.to_owned(),
            width: image.width(),
            height: image.height(),
        };
        let mut items = self.list_unlocked()?;
        image
            .save(self.root.join(format!("{}.png", item.id)))
            .map_err(|e| e.to_string())?;
        image::DynamicImage::ImageRgba8(image.clone())
            .resize(240, 160, FilterType::Triangle)
            .save(self.root.join(format!("{}-thumb.png", item.id)))
            .map_err(|e| e.to_string())?;
        items.insert(0, item.clone());
        write_json(&self.root.join("index.json"), &items)?;
        Ok(item)
    }
    pub fn save_replay(&self, id: &str, image: RgbaImage, state: serde_json::Value) -> Result<()> {
        if !Self::valid(id) {
            return Err("无效的截图记录".into());
        }
        fs::write(self.root.join(format!("{id}-replay.pending")), b"")
            .map_err(|e| e.to_string())?;
        replay_writer()
            .send(ReplayWrite::Save(
                self.root.clone(),
                id.into(),
                image,
                state,
            ))
            .map_err(|e| e.to_string())
    }
    pub fn has_replay(&self, id: &str) -> bool {
        Self::valid(id)
            && self.root.join(format!("{id}-capture.json")).is_file()
            && self.root.join(format!("{id}-screen.png")).is_file()
    }
    pub fn replay_pending(&self, id: &str) -> bool {
        Self::valid(id) && self.root.join(format!("{id}-replay.pending")).is_file()
    }
    pub fn replay_error(&self, id: &str) -> Option<String> {
        let file = self.root.join("last-replay-error.txt");
        if !Self::valid(id) || fs::metadata(&file).ok()?.len() > 16384 {
            return None;
        }
        fs::read_to_string(file)
            .ok()?
            .strip_prefix(&format!("{id}: "))
            .map(str::to_owned)
    }
    pub fn load_replay(&self, id: &str) -> Result<(RgbaImage, serde_json::Value)> {
        if !Self::valid(id) || !self.list()?.iter().any(|item| item.id == id) {
            return Err("截图记录已过期或不存在".into());
        }
        let file = self.root.join(format!("{id}-capture.json"));
        if fs::metadata(&file).map_err(|e| e.to_string())?.len() > 8 * 1024 * 1024 {
            return Err("截图状态文件过大".into());
        }
        let state = serde_json::from_slice(&fs::read(file).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        let image = image::open(self.root.join(format!("{id}-screen.png")))
            .map_err(|e| e.to_string())?
            .to_rgba8();
        Ok((image, state))
    }
    pub fn load(&self, id: &str, thumbnail: bool) -> Result<RgbaImage> {
        if !Self::valid(id) {
            return Err("图片历史已过期或不存在".into());
        }
        self.load_item(
            self.list()?
                .iter()
                .find(|item| item.id == id)
                .ok_or("图片已过期")?,
            thumbnail,
        )
    }
    /// Delete only selected, validated cache entries. Open pin windows own their pixels.
    pub fn remove(&self, ids: &[String]) -> Result<()> {
        let _guard = WRITES.lock().unwrap_or_else(|e| e.into_inner());
        if ids.iter().any(|id| !Self::valid(id)) {
            return Err("无效的图片记录".into());
        }
        let mut items = self.list_unlocked()?;
        for item in items.iter().filter(|item| ids.contains(&item.id)) {
            for suffix in FILES {
                let path = self.root.join(format!("{}{}", item.id, suffix));
                if path.is_file() {
                    fs::remove_file(path).map_err(|e| e.to_string())?;
                }
            }
        }
        items.retain(|item| !ids.contains(&item.id));
        write_json(&self.root.join("index.json"), &items)
    }
    pub fn load_item(&self, item: &HistoryItem, thumbnail: bool) -> Result<RgbaImage> {
        if !Self::valid(&item.id) || item.created < now().saturating_sub(self.days as u64 * 86400) {
            return Err("图片已过期".into());
        }
        let id = &item.id;
        image::open(
            self.root
                .join(format!("{id}{}.png", if thumbnail { "-thumb" } else { "" })),
        )
        .map(|i| i.to_rgba8())
        .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replay_keeps_full_pixels_separate_and_deletion_cleans_only_its_sidecars() {
        let root = std::env::temp_dir().join(format!(
            "ptools-replay-store-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let history = History::new(&root, 7).unwrap();
        let crop = RgbaImage::from_pixel(3, 2, image::Rgba([10, 20, 30, 255]));
        let full = RgbaImage::from_fn(25, 17, |x, y| image::Rgba([x as u8, y as u8, 90, 255]));
        let first = history.add(&crop, "截图").unwrap();
        let other = history.add(&crop, "贴图").unwrap();
        let state = serde_json::json!({"selection":[1,2,4,4],"marks":[{"text":"可编辑"}]});
        history
            .save_replay(&first.id, full.clone(), state.clone())
            .unwrap();
        flush_replays();
        assert!(history.has_replay(&first.id));
        assert!(!history.has_replay(&other.id));
        assert_eq!(history.load(&first.id, false).unwrap(), crop);
        let (loaded, saved) = history.load_replay(&first.id).unwrap();
        assert_eq!(loaded, full);
        assert_eq!(saved, state);
        history.remove(std::slice::from_ref(&first.id)).unwrap();
        flush_replays();
        assert!(!history.has_replay(&first.id));
        assert!(history.load(&other.id, false).is_ok());
        assert!(
            FILES
                .iter()
                .all(|suffix| !history.root.join(format!("{}{suffix}", first.id)).exists())
        );
        let late = history.add(&crop, "截图").unwrap();
        history.save_replay(&late.id, full, state).unwrap();
        history.remove(std::slice::from_ref(&late.id)).unwrap();
        flush_replays();
        assert!(!history.has_replay(&late.id));
        assert!(
            !history
                .root
                .join(format!("{}-screen.png", late.id))
                .exists()
        );
        assert!(root.starts_with(std::env::temp_dir()));
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn removes_only_selected_images_and_preserves_other_cache_content() {
        let root = std::env::temp_dir().join(format!(
            "ptools-history-remove-{}-{}",
            std::process::id(),
            now()
        ));
        let history = History::new(&root, 7).unwrap();
        let image = RgbaImage::new(10, 10);
        let first = history.add(&image, "first").unwrap();
        let second = history.add(&image, "second").unwrap();
        fs::write(root.join("settings.json"), "preserve").unwrap();
        assert!(history.remove(&["../settings".into()]).is_err());
        history.remove(std::slice::from_ref(&first.id)).unwrap();
        assert_eq!(history.list().unwrap().len(), 1);
        assert!(history.load(&first.id, false).is_err());
        assert!(history.load(&second.id, false).is_ok());
        assert_eq!(
            fs::read_to_string(root.join("settings.json")).unwrap(),
            "preserve"
        );
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn persists_prunes_and_rejects_paths_outside_cache() {
        let root = std::env::temp_dir().join(format!(
            "ptools-history-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let image = RgbaImage::from_pixel(20, 10, image::Rgba([1, 2, 3, 255]));
        let store = History::new(&root, 7).unwrap();
        let item = store.add(&image, "截图").unwrap();
        let reopened = History::new(&root, 7).unwrap();
        assert_eq!(reopened.load(&item.id, false).unwrap(), image);
        assert!(reopened.load("../../outside", false).is_err());
        let mut items = reopened.list().unwrap();
        items[0].created = now() - 8 * 86400;
        write_json(&reopened.root.join("index.json"), &items).unwrap();
        assert!(reopened.list().unwrap().is_empty());
        assert!(!reopened.root.join(format!("{}.png", item.id)).exists());
        // The only recursive removal is the exact unique fixture created above.
        fs::remove_dir_all(root).unwrap();
    }
}
