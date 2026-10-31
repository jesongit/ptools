//! Windows codecs used by recording and export; no external executable is needed.
use image::RgbaImage;
use std::{path::Path, ptr::null_mut};
use windows::{
    Win32::{
        Media::MediaFoundation::*,
        System::{Com::StructuredStorage::PROPVARIANT, WinRT::*},
    },
    core::{GUID, Interface, PCWSTR},
};

pub(crate) const FPS: u32 = 15;
pub(crate) const AUDIO_RATE: u32 = 48_000;
type Result<T> = windows::core::Result<T>;

pub(crate) struct Runtime;
impl Runtime {
    pub(crate) fn new() -> Result<Self> {
        unsafe {
            RoInitialize(RO_INIT_MULTITHREADED)?;
            if let Err(error) = MFStartup(MF_VERSION, MFSTARTUP_FULL) {
                RoUninitialize();
                return Err(error);
            }
        }
        Ok(Self)
    }
}
impl Drop for Runtime {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
            crate::hdr::shutdown();
            RoUninitialize();
        }
    }
}
fn wide_path(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}
fn ratio(a: u32, b: u32) -> u64 {
    ((a as u64) << 32) | b as u64
}
pub(crate) fn ticks(frame: u32, fps: u32) -> i64 {
    frame as i64 * 10_000_000 / fps as i64
}
unsafe fn attributes() -> Result<IMFAttributes> {
    let mut value = None;
    unsafe { MFCreateAttributes(&mut value, 4)? };
    Ok(value.unwrap())
}
unsafe fn video_type(subtype: &GUID, width: u32, height: u32, fps: u32) -> Result<IMFMediaType> {
    unsafe {
        let media = MFCreateMediaType()?;
        media.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        media.SetGUID(&MF_MT_SUBTYPE, subtype)?;
        media.SetUINT64(&MF_MT_FRAME_SIZE, ratio(width, height))?;
        media.SetUINT64(&MF_MT_FRAME_RATE, ratio(fps, 1))?;
        media.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, ratio(1, 1))?;
        media.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        Ok(media)
    }
}
unsafe fn pcm_type() -> Result<IMFMediaType> {
    unsafe {
        let media = MFCreateMediaType()?;
        media.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        media.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
        media.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
        media.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, AUDIO_RATE)?;
        media.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        media.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
        media.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, AUDIO_RATE * 4)?;
        media.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)?;
        Ok(media)
    }
}
unsafe fn sample(bytes: &[u8], time: i64, duration: i64) -> Result<IMFSample> {
    unsafe {
        let buffer = MFCreateMemoryBuffer(bytes.len() as u32)?;
        let mut pointer = null_mut();
        buffer.Lock(&mut pointer, None, None)?;
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), pointer, bytes.len());
        buffer.Unlock()?;
        buffer.SetCurrentLength(bytes.len() as u32)?;
        let sample = MFCreateSample()?;
        sample.AddBuffer(&buffer)?;
        sample.SetSampleTime(time)?;
        sample.SetSampleDuration(duration)?;
        Ok(sample)
    }
}

pub(crate) struct Writer {
    writer: IMFSinkWriter,
    video: u32,
    audio: Option<u32>,
    width: u32,
    height: u32,
    fps: u32,
    bgra: Vec<u8>,
}
impl Writer {
    pub(crate) fn new(path: &Path, width: u32, height: u32, fps: u32, audio: bool) -> Result<Self> {
        unsafe {
            let attrs = attributes()?;
            attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
            attrs.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)?;
            let path = wide_path(path);
            let writer = MFCreateSinkWriterFromURL(PCWSTR(path.as_ptr()), None, &attrs)?;
            let output = video_type(&MFVideoFormat_H264, width, height, fps)?;
            output.SetUINT32(
                &MF_MT_AVG_BITRATE,
                (width * height * 4).clamp(600_000, 12_000_000),
            )?;
            let video = writer.AddStream(&output)?;
            let input = video_type(&MFVideoFormat_RGB32, width, height, fps)?;
            input.SetUINT32(&MF_MT_DEFAULT_STRIDE, width * 4)?;
            writer.SetInputMediaType(video, &input, None)?;
            let audio = if audio {
                let output = MFCreateMediaType()?;
                output.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                output.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)?;
                output.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
                output.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, AUDIO_RATE)?;
                output.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
                output.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 20_000)?;
                let stream = writer.AddStream(&output)?;
                writer.SetInputMediaType(stream, &pcm_type()?, None)?;
                Some(stream)
            } else {
                None
            };
            writer.BeginWriting()?;
            Ok(Self {
                writer,
                video,
                audio,
                width,
                height,
                fps,
                bgra: vec![0; width as usize * height as usize * 4],
            })
        }
    }
    pub(crate) fn frame(&mut self, image: &RgbaImage, index: u32) -> Result<()> {
        if image.width() != self.width || image.height() != self.height {
            return Err(windows::core::Error::new(
                windows::core::HRESULT(0x80070057u32 as i32),
                "录制画面尺寸发生变化",
            ));
        }
        for (source, target) in image
            .as_raw()
            .as_chunks::<4>()
            .0
            .iter()
            .zip(self.bgra.as_chunks_mut::<4>().0.iter_mut())
        {
            target.copy_from_slice(&[source[2], source[1], source[0], 255]);
        }
        unsafe {
            let time = ticks(index, self.fps);
            self.writer.WriteSample(
                self.video,
                &sample(&self.bgra, time, ticks(index + 1, self.fps) - time)?,
            )
        }
    }
    pub(crate) fn audio(&self, pcm: &[i16], first_sample: u64) -> Result<()> {
        if let Some(stream) = self.audio {
            let bytes: Vec<u8> = pcm.iter().flat_map(|value| value.to_le_bytes()).collect();
            let time = (first_sample * 10_000_000 / AUDIO_RATE as u64) as i64;
            let end =
                ((first_sample + pcm.len() as u64 / 2) * 10_000_000 / AUDIO_RATE as u64) as i64;
            unsafe {
                self.writer
                    .WriteSample(stream, &sample(&bytes, time, end - time)?)?;
            }
        }
        Ok(())
    }
    pub(crate) fn finish(self) -> Result<()> {
        unsafe { self.writer.Finalize() }
    }
}

pub(crate) struct Reader {
    reader: IMFSourceReader,
    width: u32,
    height: u32,
    stride: i32,
    next: u32,
}
impl Reader {
    pub(crate) fn new(path: &Path) -> Result<Self> {
        unsafe {
            let attrs = attributes()?;
            attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
            let path = wide_path(path);
            let reader = MFCreateSourceReaderFromURL(PCWSTR(path.as_ptr()), &attrs)?;
            reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
            let video = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
            reader.SetStreamSelection(video, true)?;
            let media = MFCreateMediaType()?;
            media.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            media.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
            reader.SetCurrentMediaType(video, None, &media)?;
            let media = reader.GetCurrentMediaType(video)?;
            let size = media.GetUINT64(&MF_MT_FRAME_SIZE)?;
            let width = (size >> 32) as u32;
            let height = size as u32;
            let stride = media.GetUINT32(&MF_MT_DEFAULT_STRIDE).unwrap_or(width * 4) as i32;
            Ok(Self {
                reader,
                width,
                height,
                stride,
                next: 0,
            })
        }
    }
    pub(crate) fn at(&mut self, frame: u32, fps: u32) -> Result<RgbaImage> {
        unsafe {
            if frame < self.next || frame > self.next.saturating_add(FPS) {
                let position = PROPVARIANT::from(ticks(frame, fps));
                self.reader.SetCurrentPosition(&GUID::zeroed(), &position)?;
            }
            loop {
                let mut flags = 0;
                let mut time = 0;
                let mut output = None;
                self.reader.ReadSample(
                    MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut time),
                    Some(&mut output),
                )?;
                if let Some(output) = output {
                    if time + ticks(1, fps) / 2 < ticks(frame, fps) {
                        continue;
                    }
                    // The first decoder sample can negotiate the coded pitch:
                    // 820 visible pixels may use 832 pixels of storage per row.
                    if self.next == 0
                        || flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0
                    {
                        let media = self
                            .reader
                            .GetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32)?;
                        let size = media.GetUINT64(&MF_MT_FRAME_SIZE)?;
                        let coded_width = (size >> 32) as u32;
                        self.stride = media
                            .GetUINT32(&MF_MT_DEFAULT_STRIDE)
                            .unwrap_or(coded_width * 4)
                            as i32;
                        #[cfg(test)]
                        eprintln!(
                            "decode display={}x{} coded={}x{} pitch={}",
                            self.width, self.height, coded_width, size as u32, self.stride
                        );
                    }
                    let buffer = if output.GetBufferCount()? == 1 {
                        output.GetBufferByIndex(0)?
                    } else {
                        output.ConvertToContiguousBuffer()?
                    };
                    let mut image = RgbaImage::new(self.width, self.height);
                    let copy = |top: *const u8, stride: i32, image: &mut RgbaImage| {
                        for (y, row) in image
                            .as_mut()
                            .chunks_exact_mut(self.width as usize * 4)
                            .enumerate()
                        {
                            let source = std::slice::from_raw_parts(
                                top.offset(y as isize * stride as isize),
                                self.width as usize * 4,
                            );
                            for (source, pixel) in source
                                .as_chunks::<4>()
                                .0
                                .iter()
                                .zip(row.as_chunks_mut::<4>().0.iter_mut())
                            {
                                pixel.copy_from_slice(&[source[2], source[1], source[0], 255]);
                            }
                        }
                    };
                    if let Ok(buffer2d) = buffer.cast::<IMF2DBuffer>() {
                        let mut top = null_mut();
                        let mut stride = 0;
                        buffer2d.Lock2D(&mut top, &mut stride)?;
                        copy(top, stride, &mut image);
                        buffer2d.Unlock2D()?;
                    } else {
                        let mut data = null_mut();
                        let mut length = 0;
                        buffer.Lock(&mut data, None, Some(&mut length))?;
                        if length as u64 >= self.stride.unsigned_abs() as u64 * self.height as u64 {
                            let top = if self.stride < 0 {
                                data.add(
                                    (self.height - 1) as usize
                                        * self.stride.unsigned_abs() as usize,
                                )
                            } else {
                                data
                            };
                            copy(top, self.stride, &mut image);
                        } else {
                            let _ = buffer.Unlock();
                            return Err(windows::core::Error::new(
                                windows::core::HRESULT(0x80070057u32 as i32),
                                "解码画面长度无效",
                            ));
                        }
                        buffer.Unlock()?;
                    }
                    self.next = frame + 1;
                    return Ok(image);
                }
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    return Err(windows::core::Error::new(
                        windows::core::HRESULT(0xC00D3E84u32 as i32),
                        "已到录像结尾",
                    ));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "Native H.264/AAC codec round trip; creates acceptance evidence in artifacts"]
    fn native_codec_round_trip() {
        let _runtime = Runtime::new().unwrap();
        let root =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../artifacts/recording-codec-test");
        std::fs::create_dir_all(&root).unwrap();
        for (width, height) in [(64, 48), (820, 430), (854, 480)] {
            let path = root.join(format!("codec-{width}x{height}.mp4"));
            let expected = RgbaImage::from_fn(width, height, |x, y| {
                image::Rgba(match (x < width / 2, y < height / 2) {
                    (true, true) => [240, 20, 20, 255],
                    (false, true) => [20, 240, 20, 255],
                    (true, false) => [20, 20, 240, 255],
                    (false, false) => [230, 230, 230, 255],
                })
            });
            let mut writer = Writer::new(&path, width, height, FPS, true).unwrap();
            for frame in 0..30 {
                writer.frame(&expected, frame).unwrap();
                let pcm: Vec<i16> = (0..3200)
                    .flat_map(|index| {
                        let value =
                            ((((frame * 3200 + index) as f32 * 440.0 * std::f32::consts::TAU
                                / AUDIO_RATE as f32)
                                .sin())
                                * 4000.0) as i16;
                        [value, value]
                    })
                    .collect();
                writer.audio(&pcm, frame as u64 * 3200).unwrap();
            }
            writer.finish().unwrap();
            let mut reader = Reader::new(&path).unwrap();
            for index in [0, 1, 17, 4, 29] {
                let actual = reader.at(index, FPS).unwrap();
                assert_eq!(actual.dimensions(), (width, height));
                for (x, y) in [
                    (width / 4, height / 4),
                    (width * 3 / 4, height / 4),
                    (width / 4, height * 3 / 4),
                    (width * 3 / 4, height * 3 / 4),
                ] {
                    for channel in 0..3 {
                        assert!(
                            actual[(x, y)][channel].abs_diff(expected[(x, y)][channel]) < 16,
                            "frame {index}, pixel {x},{y}: {:?}",
                            actual[(x, y)]
                        );
                    }
                }
                actual
                    .save(root.join(format!("frame-{width}x{height}-{index}.png")))
                    .unwrap();
            }
        }
    }
}
