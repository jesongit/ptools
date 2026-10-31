//! WASAPI endpoint capture. Clients run only between recording/resume and pause/stop.
use std::collections::VecDeque;
use windows::Win32::{
    Media::Audio::*,
    System::{Com::*, Performance::*},
};

pub(crate) const RATE: u64 = 48_000;
pub(crate) fn clock() -> u64 {
    unsafe {
        let mut value = 0;
        let mut frequency = 0;
        let _ = QueryPerformanceCounter(&mut value);
        let _ = QueryPerformanceFrequency(&mut frequency);
        (value as u128 * 10_000_000 / frequency.max(1) as u128) as u64
    }
}
struct Packet {
    start: u64,
    samples: Vec<[f32; 2]>,
}
struct Endpoint {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    channels: usize,
    rate: u32,
    bits: usize,
    float: bool,
    packets: VecDeque<Packet>,
    frames: u64,
    peak: f32,
}
impl Endpoint {
    unsafe fn new(system: bool) -> Result<Self, String> {
        unsafe {
            let name = if system { "电脑声音" } else { "麦克风" };
            let create = || -> windows::core::Result<Self> {
                let devices: IMMDeviceEnumerator =
                    CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
                let device = devices
                    .GetDefaultAudioEndpoint(if system { eRender } else { eCapture }, eConsole)?;
                let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
                let format = client.GetMixFormat()?;
                let copied = *format;
                let float = copied.wFormatTag == 3
                    || (copied.wFormatTag == 0xfffe
                        && copied.cbSize as usize
                            >= std::mem::size_of::<WAVEFORMATEXTENSIBLE>()
                                - std::mem::size_of::<WAVEFORMATEX>()
                        && (*format.cast::<WAVEFORMATEXTENSIBLE>()).SubFormat.data1 == 3);
                let result = client.Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    if system {
                        AUDCLNT_STREAMFLAGS_LOOPBACK
                    } else {
                        0
                    },
                    1_000_000,
                    0,
                    format,
                    None,
                );
                CoTaskMemFree(Some(format.cast()));
                result?;
                let channels = copied.nChannels as usize;
                let bits = copied.wBitsPerSample as usize;
                if channels == 0
                    || channels > 32
                    || copied.nSamplesPerSec == 0
                    || !matches!(bits, 16 | 24 | 32 | 64)
                    || (float && !matches!(bits, 32 | 64))
                {
                    return Err(windows::core::Error::new(
                        windows::core::HRESULT(0x80070057u32 as i32),
                        "音频设备格式暂不支持",
                    ));
                }
                let capture = client.GetService()?;
                Ok(Self {
                    client,
                    capture,
                    channels,
                    rate: copied.nSamplesPerSec,
                    bits,
                    float,
                    packets: VecDeque::new(),
                    frames: 0,
                    peak: 0.0,
                })
            };
            create().map_err(|error| {
                format!("无法打开{name}：{error}。请检查设备和系统隐私权限，或关闭该声音选项。")
            })
        }
    }
    unsafe fn poll(&mut self, epoch: u64, offset: u64) -> Result<(), String> {
        unsafe {
            while self
                .capture
                .GetNextPacketSize()
                .map_err(|error| error.to_string())?
                > 0
            {
                let mut pointer = std::ptr::null_mut();
                let mut count = 0;
                let mut flags = 0;
                let mut position = 0;
                self.capture
                    .GetBuffer(
                        &mut pointer,
                        &mut count,
                        &mut flags,
                        None,
                        Some(&mut position),
                    )
                    .map_err(|error| error.to_string())?;
                let bytes_per = self.bits / 8;
                let samples = if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
                    vec![[0.0; 2]; count as usize]
                } else {
                    let bytes = std::slice::from_raw_parts(
                        pointer,
                        count as usize * self.channels * bytes_per,
                    );
                    bytes
                        .chunks_exact(self.channels * bytes_per)
                        .map(|frame| {
                            let value = |channel: usize| {
                                let bytes = &frame[channel * bytes_per..][..bytes_per];
                                let value = match (self.float, self.bits) {
                                    (true, 32) => f32::from_le_bytes(bytes.try_into().unwrap()),
                                    (true, 64) => {
                                        f64::from_le_bytes(bytes.try_into().unwrap()) as f32
                                    }
                                    (_, 16) => {
                                        i16::from_le_bytes(bytes.try_into().unwrap()) as f32
                                            / 32768.0
                                    }
                                    (_, 24) => {
                                        (i32::from_le_bytes([0, bytes[0], bytes[1], bytes[2]]) >> 8)
                                            as f32
                                            / 8_388_608.0
                                    }
                                    (_, 32) => {
                                        i32::from_le_bytes(bytes.try_into().unwrap()) as f32
                                            / 2_147_483_648.0
                                    }
                                    _ => 0.0,
                                };
                                if value.is_finite() { value } else { 0.0 }
                            };
                            let mut stereo =
                                [value(0), value(if self.channels > 1 { 1 } else { 0 })];
                            if self.channels > 2 {
                                stereo[0] += value(2) * 0.707;
                                stereo[1] += value(2) * 0.707;
                                for channel in 4..self.channels {
                                    stereo[channel % 2] += value(channel) * 0.5;
                                }
                            }
                            stereo
                        })
                        .collect::<Vec<_>>()
                };
                self.capture
                    .ReleaseBuffer(count)
                    .map_err(|error| error.to_string())?;
                self.frames += count as u64;
                for sample in &samples {
                    self.peak = self.peak.max(sample[0].abs()).max(sample[1].abs());
                }
                if flags & AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32 != 0 {
                    position = clock().saturating_sub(count as u64 * 10_000_000 / self.rate as u64);
                }
                let output_count = (count as u64 * RATE / self.rate as u64) as usize;
                let mut converted = Vec::with_capacity(output_count);
                for index in 0..output_count {
                    let at = index as f64 * self.rate as f64 / RATE as f64;
                    let a = (at as usize).min(samples.len().saturating_sub(1));
                    let b = (a + 1).min(samples.len().saturating_sub(1));
                    let fraction = (at - a as f64) as f32;
                    converted.push([
                        samples[a][0] * (1.0 - fraction) + samples[b][0] * fraction,
                        samples[a][1] * (1.0 - fraction) + samples[b][1] * fraction,
                    ]);
                }
                let lead = if position < epoch {
                    ((epoch - position) * RATE / 10_000_000) as usize
                } else {
                    0
                };
                if lead >= converted.len() {
                    continue;
                }
                if lead > 0 {
                    converted.drain(..lead);
                }
                let start = offset + position.saturating_sub(epoch) * RATE / 10_000_000;
                self.packets.push_back(Packet {
                    start,
                    samples: converted,
                });
                // Bound delayed input even if a codec stalls. Missing intervals become silence.
                while self.packets.len() > 240 {
                    self.packets.pop_front();
                }
            }
            Ok(())
        }
    }
}
impl Drop for Endpoint {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}
pub(crate) struct Mixer {
    sources: Vec<Endpoint>,
    epoch: u64,
    offset: u64,
    written: u64,
}
impl Mixer {
    pub(crate) fn new(system: bool, microphone: bool) -> Result<Self, String> {
        let mut sources = Vec::new();
        unsafe {
            if system {
                sources.push(Endpoint::new(true)?);
            }
            if microphone {
                sources.push(Endpoint::new(false)?);
            }
        }
        Ok(Self {
            sources,
            epoch: 0,
            offset: 0,
            written: 0,
        })
    }
    pub(crate) fn start(&mut self, offset: u64) -> Result<(), String> {
        self.epoch = clock();
        self.offset = offset;
        for source in &mut self.sources {
            source.packets.clear();
            unsafe {
                source.client.Reset().map_err(|error| error.to_string())?;
                source.client.Start().map_err(|error| error.to_string())?;
            }
        }
        Ok(())
    }
    pub(crate) fn stop(&mut self) -> Result<(), String> {
        for source in &self.sources {
            unsafe {
                source.client.Stop().map_err(|error| error.to_string())?;
            }
        }
        self.poll()
    }
    pub(crate) fn poll(&mut self) -> Result<(), String> {
        for source in &mut self.sources {
            unsafe {
                source.poll(self.epoch, self.offset)?;
            }
        }
        Ok(())
    }
    pub(crate) fn drain(&mut self, end: u64) -> Vec<i16> {
        let mut pcm = Vec::with_capacity(end.saturating_sub(self.written) as usize * 2);
        let gain = if self.sources.len() > 1 { 0.5 } else { 1.0 };
        for index in self.written..end {
            let mut mixed = [0.0; 2];
            for source in &mut self.sources {
                while source
                    .packets
                    .front()
                    .is_some_and(|packet| packet.start + packet.samples.len() as u64 <= index)
                {
                    source.packets.pop_front();
                }
                if let Some(packet) = source.packets.front()
                    && index >= packet.start
                    && let Some(sample) = packet.samples.get((index - packet.start) as usize)
                {
                    mixed[0] += sample[0] * gain;
                    mixed[1] += sample[1] * gain;
                }
            }
            pcm.extend(mixed.map(|sample| (sample.clamp(-1.0, 1.0) * 32767.0).round() as i16));
        }
        self.written = end;
        pcm
    }
    pub(crate) fn diagnostics(&self) -> serde_json::Value {
        serde_json::json!({"sources":self.sources.iter().map(|source|serde_json::json!({"device_frames":source.frames,"peak":source.peak,"rate":source.rate,"channels":source.channels})).collect::<Vec<_>>(),"written_frames":self.written})
    }
}
