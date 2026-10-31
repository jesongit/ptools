//! Read HDR outputs in linear scRGB before converting to an SDR screenshot.
//! GDI's already-clipped video pixels cannot be repaired by dimming the bitmap.
pub(crate) mod record;
use image::RgbaImage;
use std::{
    cell::RefCell,
    mem::size_of,
    ptr::null_mut,
    time::{Duration, Instant},
};
use windows::{
    Graphics::{
        Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem},
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
    },
    Win32::{
        Foundation::HMODULE,
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_HARDWARE,
            Direct3D11::*,
            Dxgi::{
                Common::*, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL,
                DXGI_QUERY_VIDEO_MEMORY_INFO, IDXGIAdapter3, IDXGIDevice, IDXGIDevice3,
            },
        },
        System::WinRT::{
            Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess},
            Graphics::Capture::IGraphicsCaptureItemInterop,
        },
    },
    core::{Interface, factory},
};
use windows_sys::Win32::{Devices::Display::*, Foundation::*, Graphics::Gdi::*};

#[derive(Clone)]
struct Output {
    monitor: HMONITOR,
    rect: RECT,
    white: f32,
}
thread_local! { static OUTPUTS: RefCell<Option<(Instant,Vec<Output>)>> = const { RefCell::new(None) }; }
#[derive(Clone)]
struct CaptureDevice {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    winrt: IDirect3DDevice,
}
// Retain only the device and item metadata in the host-owned standby process. Sessions,
// pools and frames still close after each sample; there is no background capture.
thread_local! { static DEVICE: RefCell<Option<CaptureDevice>> = const { RefCell::new(None) }; }
thread_local! {
    static ITEMS: RefCell<Vec<(HMONITOR, RECT, GraphicsCaptureItem)>> = const { RefCell::new(Vec::new()) };
    static ACTIVITY: RefCell<Activity> = RefCell::new(Activity::default());
}
#[derive(Default, serde::Serialize)]
struct Activity {
    devices_created: u64,
    sessions_started: u64,
    frames_received: u64,
    active_sessions: u64,
    prewarm_ms: Option<u64>,
    prewarm_error: Option<String>,
    last_capture_ms: Option<u64>,
    idle_trims: u64,
}
pub(super) fn diagnostics() -> serde_json::Value {
    let memory = DEVICE.with_borrow(|cache| -> Option<serde_json::Value> {
        unsafe {
            let dxgi: IDXGIDevice = cache.as_ref()?.device.cast().ok()?;
            let adapter: IDXGIAdapter3 = dxgi.GetAdapter().ok()?.cast().ok()?;
            let mut local = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
            let mut shared = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
            adapter
                .QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut local)
                .ok()?;
            adapter
                .QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL, &mut shared)
                .ok()?;
            Some(
                serde_json::json!({"local_current_usage_bytes":local.CurrentUsage,
            "non_local_current_usage_bytes":shared.CurrentUsage,"local_budget_bytes":local.Budget,
            "scope":"DXGI per-process budget usage on the capture device adapter"}),
            )
        }
    });
    serde_json::json!({
        "activity":ACTIVITY.with_borrow(|value| serde_json::to_value(value).unwrap()),
        "cached_device":DEVICE.with_borrow(|value| value.is_some()),
        "cached_items":ITEMS.with_borrow(|value| value.len()),
        "adapter_memory":memory
    })
}
pub(super) fn shutdown() {
    // Release COM/GPU objects while the message thread's apartment is alive,
    // rather than during thread-local destruction after CoUninitialize.
    ITEMS.with_borrow_mut(Vec::clear);
    OUTPUTS.with_borrow_mut(|cache| *cache = None);
    DEVICE.with_borrow_mut(|cache| *cache = None);
}
/// Keep the device while releasing the driver's deferred temporary allocations.
/// Called once after the last window closes and the short idle grace period ends.
pub(super) unsafe fn idle() {
    DEVICE.with_borrow(|cache| {
        if let Some(device) = cache {
            device.context.ClearState();
            device.context.Flush();
            let _ = device.winrt.Trim();
            if let Ok(dxgi) = device.device.cast::<IDXGIDevice3>() {
                dxgi.Trim();
            }
            ACTIVITY.with_borrow_mut(|value| value.idle_trims += 1);
        }
    });
}
/// Prepares device and monitor metadata only. Never creates a frame pool or session.
pub(super) unsafe fn prewarm() -> Result<(), String> {
    let clock = Instant::now();
    let result = (|| {
        let displays = outputs()?;
        if displays.is_empty() {
            shutdown();
        } else {
            capture_device().map_err(|e| e.to_string())?;
            for output in &displays {
                capture_item(output).map_err(|e| e.to_string())?;
            }
        }
        OUTPUTS.with_borrow_mut(|cache| *cache = Some((Instant::now(), displays)));
        Ok(())
    })();
    if result.is_err() {
        shutdown();
    }
    ACTIVITY.with_borrow_mut(|value| {
        value.prewarm_ms = Some(clock.elapsed().as_millis() as u64);
        value.prewarm_error = result.as_ref().err().cloned();
    });
    result
}

unsafe fn capture_item(output: &Output) -> windows::core::Result<GraphicsCaptureItem> {
    ITEMS.with_borrow_mut(|cache| {
        let same = |rect: &RECT| {
            rect.left == output.rect.left
                && rect.top == output.rect.top
                && rect.right == output.rect.right
                && rect.bottom == output.rect.bottom
        };
        if let Some((_, _, item)) = cache
            .iter()
            .find(|(monitor, rect, _)| *monitor == output.monitor && same(rect))
        {
            return Ok(item.clone());
        }
        let interop: IGraphicsCaptureItemInterop =
            factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
        let item: GraphicsCaptureItem =
            interop.CreateForMonitor(windows::Win32::Graphics::Gdi::HMONITOR(output.monitor))?;
        cache.retain(|(monitor, _, _)| *monitor != output.monitor);
        cache.push((output.monitor, output.rect, item.clone()));
        Ok(item)
    })
}
unsafe fn capture_device() -> windows::core::Result<CaptureDevice> {
    DEVICE.with_borrow_mut(|cache| {
        if let Some(device) = cache {
            return Ok(device.clone());
        }
        let mut device = None;
        let mut context = None;
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )?;
        let device = device.unwrap();
        let context = context.unwrap();
        let dxgi: IDXGIDevice = device.cast()?;
        let winrt = CreateDirect3D11DeviceFromDXGIDevice(&dxgi)?.cast()?;
        let created = CaptureDevice {
            device,
            context,
            winrt,
        };
        *cache = Some(created.clone());
        ACTIVITY.with_borrow_mut(|value| value.devices_created += 1);
        Ok(created)
    })
}

unsafe fn header(
    kind: i32,
    size: usize,
    adapter: LUID,
    id: u32,
) -> DISPLAYCONFIG_DEVICE_INFO_HEADER {
    DISPLAYCONFIG_DEVICE_INFO_HEADER {
        r#type: kind,
        size: size as u32,
        adapterId: adapter,
        id,
    }
}
unsafe fn outputs() -> Result<Vec<Output>, String> {
    let mut path_count = 0;
    let mut mode_count = 0;
    if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count) != 0 {
        return Ok(vec![]);
    }
    let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
    let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
    if QueryDisplayConfig(
        QDC_ONLY_ACTIVE_PATHS,
        &mut path_count,
        paths.as_mut_ptr(),
        &mut mode_count,
        modes.as_mut_ptr(),
        null_mut(),
    ) != 0
    {
        return Ok(vec![]);
    }
    let mut monitors = Vec::<(HMONITOR, MONITORINFOEXW)>::new();
    unsafe extern "system" fn enumerate(
        h: HMONITOR,
        _: HDC,
        _: *mut RECT,
        data: LPARAM,
    ) -> windows_sys::core::BOOL {
        unsafe {
            let all = &mut *(data as *mut Vec<(HMONITOR, MONITORINFOEXW)>);
            let mut info = MONITORINFOEXW {
                monitorInfo: MONITORINFO {
                    cbSize: size_of::<MONITORINFOEXW>() as u32,
                    ..Default::default()
                },
                ..Default::default()
            };
            if GetMonitorInfoW(h, (&mut info as *mut MONITORINFOEXW).cast()) != 0 {
                all.push((h, info))
            }
            1
        }
    }
    EnumDisplayMonitors(
        null_mut(),
        std::ptr::null(),
        Some(enumerate),
        (&mut monitors as *mut Vec<_>) as isize,
    );
    let mut result = vec![];
    for path in paths.into_iter().take(path_count as usize) {
        let target = path.targetInfo;
        let mut color = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO {
            header: header(
                DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
                size_of::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>(),
                target.adapterId,
                target.id,
            ),
            ..Default::default()
        };
        if DisplayConfigGetDeviceInfo(
            (&mut color as *mut DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO).cast(),
        ) != 0
            || color.Anonymous.value & 2 == 0
        {
            continue;
        }
        let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
            header: header(
                DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>(),
                path.sourceInfo.adapterId,
                path.sourceInfo.id,
            ),
            ..Default::default()
        };
        if DisplayConfigGetDeviceInfo((&mut source as *mut DISPLAYCONFIG_SOURCE_DEVICE_NAME).cast())
            != 0
        {
            continue;
        }
        let mut white = DISPLAYCONFIG_SDR_WHITE_LEVEL {
            header: header(
                DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL,
                size_of::<DISPLAYCONFIG_SDR_WHITE_LEVEL>(),
                target.adapterId,
                target.id,
            ),
            ..Default::default()
        };
        if DisplayConfigGetDeviceInfo((&mut white as *mut DISPLAYCONFIG_SDR_WHITE_LEVEL).cast())
            != 0
            || white.SDRWhiteLevel == 0
        {
            return Err("无法查询 HDR 显示器的 SDR 白色亮度".into());
        }
        for (monitor, info) in &monitors {
            if info.szDevice == source.viewGdiDeviceName {
                result.push(Output {
                    monitor: *monitor,
                    rect: info.monitorInfo.rcMonitor,
                    white: white.SDRWhiteLevel as f32 / 1000.0,
                });
            }
        }
    }
    Ok(result)
}
fn intersection(a: RECT, b: RECT) -> Option<RECT> {
    let r = RECT {
        left: a.left.max(b.left),
        top: a.top.max(b.top),
        right: a.right.min(b.right),
        bottom: a.bottom.min(b.bottom),
    };
    (r.left < r.right && r.top < r.bottom).then_some(r)
}

/// The caller uses physical desktop coordinates. SDR outputs are left untouched.
pub unsafe fn correct(image: &mut RgbaImage, region: RECT) -> Result<(), String> {
    let displays = OUTPUTS.with_borrow_mut(|cache| -> Result<Vec<Output>, String> {
        if cache
            .as_ref()
            .is_none_or(|(at, _)| at.elapsed() > Duration::from_secs(1))
        {
            *cache = Some((Instant::now(), outputs()?))
        }
        Ok(cache.as_ref().unwrap().1.clone())
    })?;
    for output in displays {
        let Some(overlap) = intersection(region, output.rect) else {
            continue;
        };
        let corrected = capture(&output, overlap).map_err(|e| format!("HDR 截图转换失败：{e}"))?;

        let dst_x = (overlap.left - region.left) as u32;
        let dst_y = (overlap.top - region.top) as u32;
        let width = (overlap.right - overlap.left) as u32;
        let height = (overlap.bottom - overlap.top) as u32;
        if width != corrected.width() || height != corrected.height() {
            return Err("HDR 截图期间显示器尺寸发生变化，请重试".into());
        }
        let stride = image.width() as usize * 4;
        let row_bytes = width as usize * 4;
        let target = image.as_mut();
        for (y, source) in corrected.as_raw().chunks_exact(row_bytes).enumerate() {
            let offset = (dst_y as usize + y) * stride + dst_x as usize * 4;
            target[offset..offset + row_bytes].copy_from_slice(source);
        }
    }
    Ok(())
}
unsafe fn capture(output: &Output, region: RECT) -> Result<RgbaImage, String> {
    let clock = Instant::now();
    let result = capture_inner(output, region);
    ACTIVITY
        .with_borrow_mut(|value| value.last_capture_ms = Some(clock.elapsed().as_millis() as u64));
    if result.is_err() {
        shutdown();
    }
    result.map_err(|e| e.to_string())
}
unsafe fn capture_inner(output: &Output, region: RECT) -> windows::core::Result<RgbaImage> {
    let clock = Instant::now();
    let trace = std::env::var_os("PTOOLS_CAPTURE_TIMING").is_some();
    let stamp = |phase: &str| {
        if trace {
            eprintln!("HDR {phase}: {} ms", clock.elapsed().as_millis());
        }
    };
    use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};
    struct Apartment(bool);
    impl Drop for Apartment {
        fn drop(&mut self) {
            if self.0 {
                unsafe { RoUninitialize() }
            }
        }
    }
    let initialized = RoInitialize(RO_INIT_MULTITHREADED).is_ok();
    let _apartment = Apartment(initialized);
    let CaptureDevice {
        device,
        context,
        winrt,
    } = capture_device()?;
    stamp("device");
    let item = capture_item(output)?;
    let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
        &winrt,
        DirectXPixelFormat::R16G16B16A16Float,
        1,
        item.Size()?,
    )?;
    let session = pool.CreateCaptureSession(&item)?;
    struct Session(
        windows::Graphics::Capture::GraphicsCaptureSession,
        Direct3D11CaptureFramePool,
    );
    impl Drop for Session {
        fn drop(&mut self) {
            let _ = self.0.Close();
            let _ = self.1.Close();
            ACTIVITY.with_borrow_mut(|value| value.active_sessions = 0);
        }
    }
    let _session = Session(session.clone(), pool.clone());
    // Cursor compositing remains the screenshot plugin's existing export option.
    session.SetIsCursorCaptureEnabled(false)?;
    session.StartCapture()?;
    ACTIVITY.with_borrow_mut(|value| {
        value.sessions_started += 1;
        value.active_sessions = 1;
    });
    stamp("session");
    let start = Instant::now();
    let frame = loop {
        if let Ok(frame) = pool.TryGetNextFrame() {
            break frame;
        }
        if start.elapsed() > Duration::from_millis(500) {
            return Err(windows::core::Error::new(
                windows::core::HRESULT(0x800705B4u32 as i32),
                "等待 HDR 屏幕帧超时",
            ));
        }
        std::thread::sleep(Duration::from_millis(2));
    };
    struct Frame(windows::Graphics::Capture::Direct3D11CaptureFrame);
    impl Drop for Frame {
        fn drop(&mut self) {
            let _ = self.0.Close();
        }
    }
    let frame = Frame(frame);
    let surface = frame.0.Surface()?;
    ACTIVITY.with_borrow_mut(|value| value.frames_received += 1);
    stamp("frame");
    let access: IDirect3DDxgiInterfaceAccess = surface.cast()?;
    let texture: ID3D11Texture2D = access.GetInterface()?;
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    texture.GetDesc(&mut desc);
    if desc.Format != DXGI_FORMAT_R16G16B16A16_FLOAT
        || desc.Width == 0
        || desc.Height == 0
        || desc.Width as u64 * desc.Height as u64 > 100_000_000
    {
        return Err(windows::core::Error::new(
            windows::core::HRESULT(0x80070057u32 as i32),
            "HDR 帧的格式或尺寸无效",
        ));
    }
    desc.Usage = D3D11_USAGE_STAGING;
    desc.BindFlags = 0;
    desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
    desc.MiscFlags = 0;
    let mut staging = None;
    device.CreateTexture2D(&desc, None, Some(&mut staging))?;
    let staging = staging.unwrap();
    context.CopyResource(&staging, &texture);
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
    stamp("readback");
    let width = (region.right - region.left) as u32;
    let height = (region.bottom - region.top) as u32;
    let sx = (region.left - output.rect.left) as u32;
    let sy = (region.top - output.rect.top) as u32;
    if sx + width > desc.Width || sy + height > desc.Height {
        context.Unmap(&staging, 0);
        return Err(windows::core::Error::new(
            windows::core::HRESULT(0x80070057u32 as i32),
            "HDR 显示器尺寸已改变",
        ));
    }
    let mut image = RgbaImage::new(width, height);
    let conversion = SdrMap::new(output.white);
    stamp("lookup");
    for (y, row) in image
        .as_mut()
        .chunks_exact_mut(width as usize * 4)
        .enumerate()
    {
        for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let p = mapped
                .pData
                .cast::<u8>()
                .add((sy as usize + y) * mapped.RowPitch as usize + (sx as usize + x) * 8)
                .cast::<u16>();
            pixel.copy_from_slice(&conversion.pixel([*p, *p.add(1), *p.add(2)]));
        }
    }
    context.Unmap(&staging, 0);
    stamp("pixels");
    // Release surface references before returning the frame to WGC.
    drop(staging);
    drop(texture);
    drop(access);
    drop(surface);
    drop(frame);
    drop(_session);
    stamp("close");
    Ok(image)
}
struct SdrMap {
    white: f32,
    linear: Box<[f32; 65536]>,
    encoded: Box<[u8; 65536]>,
    gamma: Box<[u8; 65536]>,
}
impl SdrMap {
    fn new(white: f32) -> Self {
        let white = if white.is_finite() && white > 0.0 {
            white
        } else {
            1.0
        };
        let linear: Box<[f32; 65536]> = (0..=u16::MAX)
            .map(half)
            .map(|v| if v.is_finite() { v.max(0.0) } else { 0.0 })
            .collect::<Vec<_>>()
            .into_boxed_slice()
            .try_into()
            .unwrap();
        let encoded = linear
            .iter()
            .map(|v| encode((*v / white).clamp(0.0, 1.0)))
            .collect::<Vec<_>>()
            .into_boxed_slice()
            .try_into()
            .unwrap();
        let gamma = (0..=u16::MAX)
            .map(|value| encode(value as f32 / u16::MAX as f32))
            .collect::<Vec<_>>()
            .into_boxed_slice()
            .try_into()
            .unwrap();
        Self {
            white,
            linear,
            encoded,
            gamma,
        }
    }
    #[inline(always)]
    fn pixel(&self, rgb: [u16; 3]) -> [u8; 4] {
        // Positive finite FP16 values sort in their unsigned representation.
        // Most desktop/SDR video pixels need three lookups, not three powf calls.
        let peak = rgb[0].max(rgb[1]).max(rgb[2]);
        if peak < 0x7c00 && self.linear[peak as usize] <= self.white {
            [
                self.encoded[rgb[0] as usize],
                self.encoded[rgb[1] as usize],
                self.encoded[rgb[2] as usize],
                255,
            ]
        } else {
            let r = self.linear[rgb[0] as usize];
            let g = self.linear[rgb[1] as usize];
            let b = self.linear[rgb[2] as usize];
            let peak = r.max(g).max(b).max(self.white);
            let encode = |v: f32| self.gamma[(v / peak * u16::MAX as f32).round() as u16 as usize];
            [encode(r), encode(g), encode(b), 255]
        }
    }
}
fn encode(value: f32) -> u8 {
    let s = if value <= 0.0031308 {
        12.92 * value
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round().clamp(0.0, 255.0) as u8
}
fn half(value: u16) -> f32 {
    let sign = (value as u32 & 0x8000) << 16;
    let exp = (value as u32 >> 10) & 31;
    let fraction = value as u32 & 1023;
    match exp {
        0 => {
            let n = fraction as f32 * 5.960_464_5e-8;
            if sign == 0 { n } else { -n }
        }
        31 => f32::from_bits(sign | 0x7f80_0000 | (fraction << 13)),
        _ => f32::from_bits(sign | ((exp + 112) << 23) | (fraction << 13)),
    }
}
#[cfg(test)]
fn sdr(linear: [f32; 3], white: f32) -> [u8; 4] {
    let scale = if white.is_finite() && white > 0.0 {
        white
    } else {
        1.0
    };
    let rgb = linear.map(|v| {
        if v.is_finite() {
            (v / scale).max(0.0)
        } else {
            0.0
        }
    });
    // Keep all SDR pixels at their original white level. Out-of-SDR highlights
    // are gamut-limited together, preserving their RGB ratios rather than
    // clipping each channel independently before conversion.
    let peak = rgb.into_iter().fold(1.0f32, f32::max);
    let encoded = rgb.map(|v| encode(v / peak));
    [encoded[0], encoded[1], encoded[2], 255]
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lookup_is_within_one_level_for_every_fp16_value_and_mixed_highlights() {
        for white in [1.0, 3.0] {
            let map = SdrMap::new(white);
            for value in 0..=u16::MAX {
                let rgb = [value, 0x3800, 0x3c00];
                let actual = map.pixel(rgb);
                let reference = sdr(rgb.map(half), white);
                assert!(
                    actual
                        .into_iter()
                        .zip(reference)
                        .all(|(a, b)| a.abs_diff(b) <= 1),
                    "FP16 {value:x}, white {white}"
                );
            }
        }
    }
    #[test]
    fn normalizes_hdr_desktop_white_without_dimming_sdr_pixels() {
        assert_eq!(sdr([3.0; 3], 3.0), [255, 255, 255, 255]);
        assert_eq!(sdr([0.75; 3], 3.0), sdr([0.25; 3], 1.0));
        assert_eq!(sdr([0.0; 3], 3.0), [0, 0, 0, 255]);
        assert_eq!(sdr([1.0, 0.0, 0.0], 1.0), [255, 0, 0, 255]);
    }
    #[test]
    fn handles_fp16_highlights_special_values_and_negative_monitor_origins() {
        assert_eq!(half(0x3c00), 1.0);
        assert_eq!(half(0x4200), 3.0);
        assert_eq!(half(0), 0.0);
        assert!(half(0x7c00).is_infinite());
        assert!(half(0x7e00).is_nan());
        assert_eq!(sdr([f32::NAN, -1.0, f32::INFINITY], 3.0), [0, 0, 0, 255]);
        assert_eq!(sdr([12.0, 6.0, 0.0], 3.0)[0], 255);
        let r = intersection(
            RECT {
                left: -1920,
                top: 0,
                right: 0,
                bottom: 1080,
            },
            RECT {
                left: -100,
                top: 100,
                right: 100,
                bottom: 200,
            },
        )
        .unwrap();
        assert_eq!((r.left, r.top, r.right, r.bottom), (-100, 100, 0, 200));
        assert!(
            intersection(
                r,
                RECT {
                    left: 0,
                    top: 0,
                    right: 100,
                    bottom: 100
                }
            )
            .is_none()
        );
    }
}
