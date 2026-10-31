use super::backend::Clip;
use crate::{
    native::wide,
    record_media::{self as media, FPS},
};
use image::RgbaImage;
use std::{
    path::Path,
    sync::{
        Arc, Mutex,
        mpsc::{self, Sender},
    },
    thread::{self, JoinHandle},
};
use windows::{Win32::Media::Multimedia::mciSendStringW, core::PCWSTR};

pub(super) type Decoded = Option<(u64, u32, Result<RgbaImage, String>)>;
pub(super) struct Decoder {
    pub requests: Option<Sender<(u64, u32)>>,
    pub latest: Arc<Mutex<Decoded>>,
    worker: Option<JoinHandle<()>>,
}
impl Decoder {
    pub fn new(clip: Clip) -> Self {
        let (send, receive) = mpsc::channel::<(u64, u32)>();
        let latest = Arc::new(Mutex::new(None));
        let output = latest.clone();
        let worker = thread::spawn(move || {
            let runtime = media::Runtime::new();
            let mut reader = runtime
                .as_ref()
                .map_err(|e| e.to_string())
                .and_then(|_| media::Reader::new(&clip.video()).map_err(|e| e.to_string()));
            while let Ok(mut request) = receive.recv() {
                while let Ok(newer) = receive.try_recv() {
                    request = newer;
                }
                let image = match &mut reader {
                    Ok(reader) => reader.at(request.1, FPS).map_err(|e| e.to_string()),
                    Err(error) => Err(error.clone()),
                };
                *output.lock().unwrap_or_else(|error| error.into_inner()) =
                    Some((request.0, request.1, image));
            }
        });
        Self {
            requests: Some(send),
            latest,
            worker: Some(worker),
        }
    }
}
impl Drop for Decoder {
    fn drop(&mut self) {
        self.requests.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

pub(super) struct Sound {
    alias: String,
}
impl Sound {
    fn command(&self, text: &str) -> Result<(), String> {
        let text = wide(text);
        let code = unsafe { mciSendStringW(PCWSTR(text.as_ptr()), None, None) };
        if code == 0 {
            Ok(())
        } else {
            Err(format!("声音预览失败（{code}）"))
        }
    }
    pub fn new(path: &Path, token: usize) -> Result<Self, String> {
        let sound = Self {
            alias: format!("ptools_record_{token}"),
        };
        sound.command(&format!(
            "open \"{}\" type waveaudio alias {}",
            path.display(),
            sound.alias
        ))?;
        sound.command(&format!("set {} time format milliseconds", sound.alias))?;
        Ok(sound)
    }
    pub fn play(&self, start: u32, end: u32) -> Result<(), String> {
        self.command(&format!(
            "play {} from {} to {}",
            self.alias,
            start as u64 * 1000 / FPS as u64,
            (end + 1) as u64 * 1000 / FPS as u64
        ))
    }
    pub fn stop(&self) {
        let _ = self.command(&format!("stop {}", self.alias));
    }
}
impl Drop for Sound {
    fn drop(&mut self) {
        let _ = self.command(&format!("close {}", self.alias));
    }
}
