//! Live WGC sources exist only while actively recording. Screenshot standby is separate.
use super::*;
use windows::Graphics::Capture::GraphicsCaptureSession;

struct Monitor {
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    staging: ID3D11Texture2D,
    source: RECT,
    target: RECT,
    conversion: SdrMap,
}
impl Drop for Monitor {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
        ACTIVITY.with_borrow_mut(|value| {
            value.active_sessions = value.active_sessions.saturating_sub(1)
        });
    }
}
pub(crate) struct Source {
    device: CaptureDevice,
    monitors: Vec<Monitor>,
    image: RgbaImage,
    ready: Vec<bool>,
}
impl Source {
    pub(crate) unsafe fn new(region: RECT, width: u32, height: u32) -> Result<Self, String> {
        unsafe {
            let device = capture_device().map_err(|error| error.to_string())?;
            let hdr = outputs()?;
            let mut all = Vec::<Output>::new();
            unsafe extern "system" fn enumerate(
                monitor: HMONITOR,
                _: HDC,
                _: *mut RECT,
                parameter: LPARAM,
            ) -> i32 {
                unsafe {
                    let mut info = MONITORINFO {
                        cbSize: size_of::<MONITORINFO>() as u32,
                        ..Default::default()
                    };
                    if GetMonitorInfoW(monitor, &mut info) != 0 {
                        (*(parameter as *mut Vec<Output>)).push(Output {
                            monitor,
                            rect: info.rcMonitor,
                            white: 1.0,
                        });
                    }
                    1
                }
            }
            EnumDisplayMonitors(
                null_mut(),
                std::ptr::null(),
                Some(enumerate),
                (&mut all as *mut Vec<Output>) as isize,
            );
            let mut monitors = Vec::new();
            for mut output in all {
                let Some(overlap) = intersection(region, output.rect) else {
                    continue;
                };
                if let Some(color) = hdr.iter().find(|color| color.monitor == output.monitor) {
                    output.white = color.white;
                }
                let create = || -> windows::core::Result<Monitor> {
                    let item = capture_item(&output)?;
                    let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
                        &device.winrt,
                        DirectXPixelFormat::R16G16B16A16Float,
                        1,
                        item.Size()?,
                    )?;
                    let session = pool.CreateCaptureSession(&item)?;
                    session.SetIsCursorCaptureEnabled(true)?;
                    let _ = session.SetMinUpdateInterval(windows::Foundation::TimeSpan {
                        Duration: 10_000_000 / crate::record_media::FPS as i64,
                    });
                    let source = RECT {
                        left: overlap.left - output.rect.left,
                        top: overlap.top - output.rect.top,
                        right: overlap.right - output.rect.left,
                        bottom: overlap.bottom - output.rect.top,
                    };
                    let target = RECT {
                        left: ((overlap.left - region.left) as i64 * width as i64
                            / (region.right - region.left) as i64)
                            as i32,
                        top: ((overlap.top - region.top) as i64 * height as i64
                            / (region.bottom - region.top) as i64)
                            as i32,
                        right: ((overlap.right - region.left) as i64 * width as i64
                            / (region.right - region.left) as i64)
                            as i32,
                        bottom: ((overlap.bottom - region.top) as i64 * height as i64
                            / (region.bottom - region.top) as i64)
                            as i32,
                    };
                    let desc = D3D11_TEXTURE2D_DESC {
                        Width: (source.right - source.left) as u32,
                        Height: (source.bottom - source.top) as u32,
                        MipLevels: 1,
                        ArraySize: 1,
                        Format: DXGI_FORMAT_R16G16B16A16_FLOAT,
                        SampleDesc: DXGI_SAMPLE_DESC {
                            Count: 1,
                            Quality: 0,
                        },
                        Usage: D3D11_USAGE_STAGING,
                        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                        ..Default::default()
                    };
                    let mut staging = None;
                    device
                        .device
                        .CreateTexture2D(&desc, None, Some(&mut staging))?;
                    session.StartCapture()?;
                    ACTIVITY.with_borrow_mut(|value| {
                        value.sessions_started += 1;
                        value.active_sessions += 1;
                    });
                    Ok(Monitor {
                        pool,
                        session,
                        staging: staging.unwrap(),
                        source,
                        target,
                        conversion: SdrMap::new(output.white),
                    })
                };
                monitors.push(create().map_err(|error| format!("无法开始屏幕录制：{error}"))?);
            }
            if monitors.is_empty() {
                return Err("录制区域不在任何显示器内".into());
            }
            let ready = vec![false; monitors.len()];
            Ok(Self {
                device,
                monitors,
                image: RgbaImage::from_pixel(width, height, image::Rgba([0, 0, 0, 255])),
                ready,
            })
        }
    }
    pub(crate) unsafe fn frame(&mut self) -> Result<Option<&RgbaImage>, String> {
        unsafe {
            for (index, monitor) in self.monitors.iter_mut().enumerate() {
                let Ok(frame) = monitor.pool.TryGetNextFrame() else {
                    continue;
                };
                let mut convert = || -> windows::core::Result<()> {
                    let surface = frame.Surface()?;
                    let access: IDirect3DDxgiInterfaceAccess = surface.cast()?;
                    let texture: ID3D11Texture2D = access.GetInterface()?;
                    let mut desc = D3D11_TEXTURE2D_DESC::default();
                    texture.GetDesc(&mut desc);
                    if desc.Format != DXGI_FORMAT_R16G16B16A16_FLOAT
                        || desc.Width < monitor.source.right as u32
                        || desc.Height < monitor.source.bottom as u32
                    {
                        return Err(windows::core::Error::new(
                            windows::core::HRESULT(0x80070057u32 as i32),
                            "录制期间屏幕尺寸发生变化",
                        ));
                    }
                    let source = D3D11_BOX {
                        left: monitor.source.left as u32,
                        top: monitor.source.top as u32,
                        front: 0,
                        right: monitor.source.right as u32,
                        bottom: monitor.source.bottom as u32,
                        back: 1,
                    };
                    self.device.context.CopySubresourceRegion(
                        &monitor.staging,
                        0,
                        0,
                        0,
                        0,
                        &texture,
                        0,
                        Some(&source),
                    );
                    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                    self.device.context.Map(
                        &monitor.staging,
                        0,
                        D3D11_MAP_READ,
                        0,
                        Some(&mut mapped),
                    )?;
                    let target = monitor.target;
                    for y in target.top..target.bottom {
                        let sy = (y - target.top) as usize
                            * (monitor.source.bottom - monitor.source.top) as usize
                            / (target.bottom - target.top) as usize;
                        for x in target.left..target.right {
                            let sx = (x - target.left) as usize
                                * (monitor.source.right - monitor.source.left) as usize
                                / (target.right - target.left) as usize;
                            let pixel = mapped
                                .pData
                                .cast::<u8>()
                                .add(sy * mapped.RowPitch as usize + sx * 8)
                                .cast::<u16>();
                            self.image.put_pixel(
                                x as u32,
                                y as u32,
                                image::Rgba(monitor.conversion.pixel([
                                    *pixel,
                                    *pixel.add(1),
                                    *pixel.add(2),
                                ])),
                            );
                        }
                    }
                    self.device.context.Unmap(&monitor.staging, 0);
                    Ok(())
                };
                let result = convert();
                let _ = frame.Close();
                result.map_err(|error| error.to_string())?;
                self.ready[index] = true;
                ACTIVITY.with_borrow_mut(|value| value.frames_received += 1);
            }
            Ok(self.ready.iter().all(|ready| *ready).then_some(&self.image))
        }
    }
}
