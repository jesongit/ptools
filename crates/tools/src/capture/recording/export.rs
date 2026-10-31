use super::{
    backend::Clip,
    model::{Range, TimedMark, composite},
};
use crate::record_media::{self as media, AUDIO_RATE, FPS};
use image::{
    Delay, Frame, RgbaImage,
    codecs::gif::{GifEncoder, Repeat},
    imageops::FilterType,
};
use std::{
    fs::{self, File},
    io::{BufWriter, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
    thread::{self, JoinHandle},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Format {
    Gif,
    Mp4,
}
impl Format {
    pub fn extension(self) -> &'static str {
        if self == Self::Gif { "gif" } else { "mp4" }
    }
}
pub(super) enum Event {
    Progress(u32),
    Done(Result<PathBuf, String>),
}
struct Output {
    range: Range,
    format: Format,
    width: u32,
    fps: u32,
}
pub(super) struct Job {
    pub events: Receiver<Event>,
    cancel: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}
impl Job {
    pub fn start(
        clip: Clip,
        marks: Vec<TimedMark>,
        range: Range,
        format: Format,
        width: u32,
        fps: u32,
    ) -> Self {
        let (send, events) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let abort = cancel.clone();
        let worker = thread::spawn(move || {
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let path = clip
                .directory
                .join(format!("ptools-{stamp}.{}", format.extension()));
            let result = encode(
                &clip,
                &marks,
                Output {
                    range,
                    format,
                    width,
                    fps,
                },
                &path,
                &abort,
                |progress| {
                    let _ = send.send(Event::Progress(progress));
                },
            );
            if result.is_err() {
                let _ = fs::remove_file(&path);
            }
            let _ = send.send(Event::Done(result.map(|_| path)));
        });
        Self {
            events,
            cancel,
            worker: Some(worker),
        }
    }
    pub fn completed(&mut self) {
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.completed();
    }
}
fn encode(
    clip: &Clip,
    marks: &[TimedMark],
    output: Output,
    path: &Path,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u32),
) -> Result<(), String> {
    let Output {
        range,
        format,
        width,
        fps,
    } = output;
    let _runtime = media::Runtime::new().map_err(|e| e.to_string())?;
    let mut reader = media::Reader::new(&clip.video()).map_err(|e| e.to_string())?;
    let width = width.min(clip.width).max(2) / 2 * 2;
    let height = ((clip.height as u64 * width as u64 / clip.width as u64) as u32 / 2 * 2).max(2);
    let count = ((range.end - range.start + 1) as u64 * fps as u64).div_ceil(FPS as u64) as u32;
    let mut gif_file = if format == Format::Gif {
        Some(BufWriter::new(
            File::create(path).map_err(|error| error.to_string())?,
        ))
    } else {
        None
    };
    let mut gif = if let Some(file) = &mut gif_file {
        let mut encoder = GifEncoder::new_with_speed(file, 30);
        encoder
            .set_repeat(Repeat::Infinite)
            .map_err(|e| e.to_string())?;
        Some(encoder)
    } else {
        None
    };
    let mut mp4 = if format == Format::Mp4 {
        Some(media::Writer::new(path, width, height, fps, clip.audio).map_err(|e| e.to_string())?)
    } else {
        None
    };
    let mut wave = if format == Format::Mp4 && clip.audio {
        let mut file = File::open(clip.wave()).map_err(|e| e.to_string())?;
        file.seek(SeekFrom::Start(
            44 + range.start as u64 * AUDIO_RATE as u64 / FPS as u64 * 4,
        ))
        .map_err(|e| e.to_string())?;
        Some(file)
    } else {
        None
    };
    let mut last_source = None;
    let mut last_image = None::<RgbaImage>;
    for index in 0..count {
        if cancel.load(Ordering::Relaxed) {
            return Err("已取消导出".into());
        }
        let source = (range.start + index * FPS / fps).min(range.end);
        if last_source != Some(source) {
            let image = reader.at(source, FPS).map_err(|e| e.to_string())?;
            let image = composite(image, marks, source)?;
            last_image = Some(if image.width() == width && image.height() == height {
                image
            } else {
                image::imageops::resize(&image, width, height, FilterType::Triangle)
            });
            last_source = Some(source);
        }
        let image = last_image.as_ref().unwrap();
        if let Some(gif) = &mut gif {
            gif.encode_frame(Frame::from_parts(
                image.clone(),
                0,
                0,
                // GIF stores whole centiseconds: distribute 6/7 cs at 15 fps.
                gif_delay(index, fps),
            ))
            .map_err(|e| e.to_string())?;
        }
        if let Some(mp4) = &mut mp4 {
            mp4.frame(image, index).map_err(|e| e.to_string())?;
            if let Some(wave) = &mut wave {
                let first = index as u64 * AUDIO_RATE as u64 / fps as u64;
                let end = (index + 1) as u64 * AUDIO_RATE as u64 / fps as u64;
                let mut bytes = vec![0; ((end - first) * 4) as usize];
                let remaining = ((range.end + 1 - range.start) as u64 * AUDIO_RATE as u64
                    / FPS as u64)
                    .saturating_sub(first);
                let mut read = 0;
                let limit = bytes.len().min((remaining * 4) as usize);
                while read < limit {
                    let n = wave
                        .read(&mut bytes[read..limit])
                        .map_err(|e| e.to_string())?;
                    if n == 0 {
                        break;
                    }
                    read += n;
                }
                let pcm: Vec<i16> = bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|bytes| i16::from_le_bytes([bytes[0], bytes[1]]))
                    .collect();
                mp4.audio(&pcm, first).map_err(|e| e.to_string())?;
            }
        }
        progress((index + 1) * 100 / count.max(1));
    }
    if let Some(mp4) = mp4 {
        mp4.finish().map_err(|e| e.to_string())?;
    }
    drop(gif);
    if let Some(mut file) = gif_file {
        file.flush().map_err(|error| error.to_string())?;
    }
    Ok(())
}
fn gif_delay(index: u32, fps: u32) -> Delay {
    Delay::from_numer_denom_ms(((index + 1) * 100 / fps - index * 100 / fps) * 10, 1)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gif_centiseconds_preserve_elapsed_time() {
        for (fps, frames) in [(15, 15), (15, 31), (10, 37), (5, 9)] {
            let elapsed: u32 = (0..frames)
                .map(|index| {
                    let (numerator, denominator) = gif_delay(index, fps).numer_denom_ms();
                    numerator / denominator
                })
                .sum();
            assert_eq!(elapsed, frames * 100 / fps * 10);
            assert!(frames as f64 * 1000.0 / fps as f64 - (elapsed as f64) < 10.0);
        }
    }
}
