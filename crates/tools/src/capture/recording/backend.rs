use crate::{
    hdr,
    record_audio::Mixer,
    record_media::{self as media, AUDIO_RATE, FPS},
};
use image::RgbaImage;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{BufWriter, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, Sender},
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::Foundation::RECT;

#[derive(Clone, Default, Serialize, Deserialize)]
pub(super) struct Clip {
    pub directory: PathBuf,
    pub width: u32,
    pub height: u32,
    pub frames: u32,
    pub audio: bool,
}
impl Clip {
    pub fn video(&self) -> PathBuf {
        self.directory.join("source.mp4")
    }
    pub fn wave(&self) -> PathBuf {
        self.directory.join("sound.wav")
    }
}
pub(super) enum Command {
    Start,
    Pause,
    Resume,
    Stop,
    Probe,
}
pub(super) enum Event {
    Ready,
    Started,
    Paused,
    Progress(u32, serde_json::Value),
    Done(Clip, Option<String>),
    Error(String),
}
pub(super) struct Session {
    pub commands: Sender<Command>,
    pub events: Receiver<Event>,
    worker: Option<JoinHandle<Result<Clip, String>>>,
}
impl Session {
    pub fn new(root: &Path, region: RECT, system: bool, microphone: bool) -> Result<Self, String> {
        let recordings = root.join("recordings");
        fs::create_dir_all(&recordings).map_err(|e| e.to_string())?;
        let directory = recordings.join(format!(
            "{}-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos(),
            std::process::id()
        ));
        fs::create_dir(&directory).map_err(|e| e.to_string())?;
        let (commands, receive) = mpsc::channel();
        let (send, events) = mpsc::channel();
        let root = root.to_owned();
        let worker = thread::spawn(move || {
            let result = record(
                &root, directory, region, system, microphone, &receive, &send,
            );
            if let Err(error) = &result {
                let _ = send.send(Event::Error(error.clone()));
            }
            result
        });
        Ok(Self {
            commands,
            events,
            worker: Some(worker),
        })
    }
    pub fn finish(&mut self) -> Result<Clip, String> {
        let _ = self.commands.send(Command::Stop);
        self.worker
            .take()
            .ok_or("录制已结束")?
            .join()
            .map_err(|_| "录制线程意外退出".to_owned())?
    }
    pub fn completed(&mut self) {
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        if self.worker.is_some() {
            let _ = self.finish();
        }
    }
}
struct Wave {
    writer: BufWriter<File>,
    bytes: u64,
}
impl Wave {
    fn new(path: &Path) -> Result<Self, String> {
        let mut writer = BufWriter::new(File::create(path).map_err(|e| e.to_string())?);
        writer.write_all(&[0; 44]).map_err(|e| e.to_string())?;
        Ok(Self { writer, bytes: 0 })
    }
    fn write(&mut self, pcm: &[i16]) -> Result<(), String> {
        let bytes: Vec<u8> = pcm.iter().flat_map(|value| value.to_le_bytes()).collect();
        self.writer.write_all(&bytes).map_err(|e| e.to_string())?;
        self.bytes += bytes.len() as u64;
        Ok(())
    }
    fn finish(mut self) -> Result<(), String> {
        let size = u32::try_from(self.bytes).map_err(|_| "声音草稿超出 WAV 大小限制")?;
        let mut header = Vec::with_capacity(44);
        header.extend(b"RIFF");
        header.extend((size + 36).to_le_bytes());
        header.extend(b"WAVEfmt ");
        header.extend(16u32.to_le_bytes());
        header.extend(1u16.to_le_bytes());
        header.extend(2u16.to_le_bytes());
        header.extend(AUDIO_RATE.to_le_bytes());
        header.extend((AUDIO_RATE * 4).to_le_bytes());
        header.extend(4u16.to_le_bytes());
        header.extend(16u16.to_le_bytes());
        header.extend(b"data");
        header.extend(size.to_le_bytes());
        self.writer
            .seek(SeekFrom::Start(0))
            .map_err(|e| e.to_string())?;
        self.writer.write_all(&header).map_err(|e| e.to_string())?;
        self.writer.flush().map_err(|e| e.to_string())
    }
}
pub(super) fn size(region: RECT) -> (u32, u32) {
    let width = (region.right - region.left).max(2) as f64;
    let height = (region.bottom - region.top).max(2) as f64;
    let scale = (1920.0 / width).min(1080.0 / height).min(1.0);
    (
        ((width * scale).floor() as u32 / 2 * 2).max(2),
        ((height * scale).floor() as u32 / 2 * 2).max(2),
    )
}
fn first(source: &mut hdr::record::Source) -> Result<RgbaImage, String> {
    let deadline = Instant::now() + Duration::from_millis(1000);
    loop {
        if let Some(image) = unsafe { source.frame()? } {
            return Ok(image.clone());
        }
        if Instant::now() > deadline {
            return Err("等待屏幕录制画面超时".into());
        }
        thread::sleep(Duration::from_millis(5));
    }
}
fn record(
    root: &Path,
    directory: PathBuf,
    region: RECT,
    system: bool,
    microphone: bool,
    receive: &Receiver<Command>,
    send: &Sender<Event>,
) -> Result<Clip, String> {
    let _runtime = media::Runtime::new().map_err(|e| e.to_string())?;
    let (width, height) = size(region);
    let audio = system || microphone;
    let mut mixer = Mixer::new(system, microphone)?;
    let mut writer = media::Writer::new(&directory.join("source.mp4"), width, height, FPS, audio)
        .map_err(|e| e.to_string())?;
    let mut wave = if audio {
        Some(Wave::new(&directory.join("sound.wav"))?)
    } else {
        None
    };
    let mut source = None;
    let mut image = None;
    let mut epoch = Instant::now();
    let mut base = 0u32;
    let mut frames = 0u32;
    let mut written = 0u64;
    let mut active = false;
    let mut progress = Instant::now();
    let _ = send.send(Event::Ready);
    let loop_result = (|| -> Result<(), String> {
        loop {
            let command = if !active {
                Some(receive.recv().unwrap_or(Command::Stop))
            } else {
                receive.try_recv().ok()
            };
            if let Some(command) = command {
                match command {
                    Command::Start | Command::Resume if !active => {
                        let mut capture =
                            unsafe { hdr::record::Source::new(region, width, height)? };
                        image = Some(first(&mut capture)?);
                        source = Some(capture);
                        mixer.start(frames as u64 * AUDIO_RATE as u64 / FPS as u64)?;
                        epoch = Instant::now();
                        base = frames;
                        active = true;
                        let _ = send.send(Event::Started);
                    }
                    Command::Pause | Command::Stop => {
                        if active {
                            mixer.stop()?;
                        }
                        if audio {
                            let end = frames as u64 * AUDIO_RATE as u64 / FPS as u64;
                            let pcm = mixer.drain(end);
                            if !pcm.is_empty() {
                                writer.audio(&pcm, written).map_err(|e| e.to_string())?;
                                if let Some(wave) = &mut wave {
                                    wave.write(&pcm)?;
                                }
                                written = end;
                            }
                        }
                        source = None;
                        image = None;
                        active = false;
                        unsafe {
                            hdr::idle();
                        }
                        if matches!(command, Command::Stop) {
                            break;
                        }
                        let _=send.send(Event::Progress(frames,serde_json::json!({"audio":mixer.diagnostics(),"capture":hdr::diagnostics()})));
                        let _ = send.send(Event::Paused);
                    }
                    Command::Probe => {
                        let _=send.send(Event::Progress(frames,serde_json::json!({"audio":mixer.diagnostics(),"capture":hdr::diagnostics()})));
                    }
                    _ => {}
                }
            }
            if !active {
                continue;
            }
            mixer.poll()?;
            let expected = base + (epoch.elapsed().as_secs_f64() * FPS as f64) as u32;
            if frames <= expected {
                if let Some(capture) = &mut source
                    && let Some(latest) = unsafe { capture.frame()? }
                {
                    image = Some(latest.clone());
                }
                if let Some(image) = &image {
                    for _ in 0..4 {
                        if frames > expected {
                            break;
                        }
                        writer.frame(image, frames).map_err(|e| e.to_string())?;
                        frames += 1;
                    }
                }
            }
            if audio {
                let available = base as u64 * AUDIO_RATE as u64 / FPS as u64
                    + (epoch.elapsed().as_secs_f64() * AUDIO_RATE as f64) as u64;
                let end = available
                    .saturating_sub(AUDIO_RATE as u64 / 10)
                    .min(frames as u64 * AUDIO_RATE as u64 / FPS as u64)
                    .max(written);
                let pcm = mixer.drain(end);
                if !pcm.is_empty() {
                    writer.audio(&pcm, written).map_err(|e| e.to_string())?;
                    if let Some(wave) = &mut wave {
                        wave.write(&pcm)?;
                    }
                    written = end;
                }
            }
            if progress.elapsed() > Duration::from_millis(250) {
                progress = Instant::now();
                let _ = send.send(Event::Progress(
                    frames,
                    serde_json::json!({"audio":mixer.diagnostics(),"capture":hdr::diagnostics()}),
                ));
            }
            thread::sleep(Duration::from_millis(5));
        }
        Ok(())
    })();
    drop(source);
    let _ = mixer.stop();
    let final_result = writer.finish().map_err(|e| e.to_string());
    if let Some(wave) = wave {
        wave.finish()?;
    }
    if frames == 0 {
        return Err(loop_result.err().unwrap_or_else(|| "已取消录制".into()));
    }
    final_result?;
    let clip = Clip {
        directory,
        width,
        height,
        frames,
        audio,
    };
    ptools_core::write_json(&clip.directory.join("clip.json"), &clip)?;
    ptools_core::write_json(&root.join("recording-last.json"), &clip)?;
    let audio_diagnostics = mixer.diagnostics();
    drop(mixer);
    hdr::shutdown();
    let _ = send.send(Event::Progress(
        frames,
        serde_json::json!({"audio":audio_diagnostics,"capture":hdr::diagnostics()}),
    ));
    let _ = send.send(Event::Done(clip.clone(), loop_result.err()));
    Ok(clip)
}
