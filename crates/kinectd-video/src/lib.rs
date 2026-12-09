//! Captura de cámara del Kinect v1 y conversión a YUYV para v4l2loopback.
//! Usa la API async camera-only; el color llega en Bayer y se debayera con
//! calidad automática (VNG/PPG/bilinear). IR y depth salen por separado.

use std::ffi::c_void;
use std::ptr;

pub const WIDTH: usize = 640;
pub const HEIGHT: usize = 480;
pub const BAYER_SIZE: usize = WIDTH * HEIGHT;
pub const RGB_SIZE: usize = WIDTH * HEIGHT * 3;
pub const YUYV_SIZE: usize = WIDTH * HEIGHT * 2;

mod quality;
pub use quality::{
    benchmark_quality, Demosaicer, EffectiveQuality, Quality, QualityBenchmark,
};

/// `FREENECT_VIDEO_RGB` en libfreenect.
pub const FREENECT_VIDEO_RGB: i32 = 0;

#[link(name = "freenect_sync")]
unsafe extern "C" {
    fn freenect_sync_get_video(
        video: *mut *mut c_void,
        timestamp: *mut u32,
        index: i32,
        fmt: i32,
    ) -> i32;
    fn freenect_sync_stop();
}

/// Copia el frame RGB más reciente de la cámara en `out`.
pub fn grab_rgb_into(out: &mut [u8]) -> Result<u32, i32> {
    assert_eq!(out.len(), RGB_SIZE);
    let mut ptr: *mut c_void = ptr::null_mut();
    let mut timestamp: u32 = 0;
    let ret = unsafe { freenect_sync_get_video(&mut ptr, &mut timestamp, 0, FREENECT_VIDEO_RGB) };
    if ret != 0 {
        return Err(ret);
    }
    if ptr.is_null() {
        return Err(-1);
    }
    unsafe {
        ptr::copy_nonoverlapping(ptr as *const u8, out.as_mut_ptr(), RGB_SIZE);
    }
    Ok(timestamp)
}

/// Libera el contexto global de la API sync de libfreenect.
pub fn sync_stop() {
    unsafe { freenect_sync_stop() };
}

/// Convierte RGB24 a YUYV 4:2:2 con los mismos coeficientes que usa el
/// proyecto original, con saturación a 0..255.
pub fn rgb_to_yuyv(rgb: &[u8], yuyv: &mut [u8]) {
    assert_eq!(rgb.len(), RGB_SIZE);
    assert_eq!(yuyv.len(), YUYV_SIZE);
    let mut i = 0usize;
    while i < WIDTH * HEIGHT {
        let r1 = rgb[i * 3] as i32;
        let g1 = rgb[i * 3 + 1] as i32;
        let b1 = rgb[i * 3 + 2] as i32;
        let r2 = rgb[(i + 1) * 3] as i32;
        let g2 = rgb[(i + 1) * 3 + 1] as i32;
        let b2 = rgb[(i + 1) * 3 + 2] as i32;

        let y1 = ((66 * r1 + 129 * g1 + 25 * b1 + 128) >> 8) + 16;
        let u = ((-38 * r1 - 74 * g1 + 112 * b1 + 128) >> 8) + 128;
        let v = ((112 * r1 - 94 * g1 - 18 * b1 + 128) >> 8) + 128;
        let y2 = ((66 * r2 + 129 * g2 + 25 * b2 + 128) >> 8) + 16;

        yuyv[i * 2] = clamp_u8(y1);
        yuyv[i * 2 + 1] = clamp_u8(u);
        yuyv[i * 2 + 2] = clamp_u8(y2);
        yuyv[i * 2 + 3] = clamp_u8(v);
        i += 2;
    }
}

/// Convierte YUYV 4:2:2 a RGB24.
pub fn yuyv_to_rgb(yuyv: &[u8], rgb: &mut [u8]) {
    assert!(yuyv.len() >= YUYV_SIZE);
    assert_eq!(rgb.len(), RGB_SIZE);
    for i in (0..YUYV_SIZE).step_by(4) {
        let y0 = yuyv[i] as i32;
        let u = yuyv[i + 1] as i32 - 128;
        let y1 = yuyv[i + 2] as i32;
        let v = yuyv[i + 3] as i32 - 128;

        for (pixel, y) in [(0usize, y0), (3usize, y1)] {
            let c = (y - 16).max(0);
            let o = (i / 2) * 3 + pixel;
            rgb[o] = clamp_u8((298 * c + 409 * v + 128) >> 8);
            rgb[o + 1] = clamp_u8((298 * c - 100 * u - 208 * v + 128) >> 8);
            rgb[o + 2] = clamp_u8((298 * c + 516 * u + 128) >> 8);
        }
    }
}

fn clamp_u8(v: i32) -> u8 {
    v.clamp(0, 255) as u8
}

// ─── API async camera-only ────────────────────────────────────────────────
//
// `freenect_sync_*` abre todos los subdispositivos; en el 1473 eso incluye
// `02bb` y deja IF0 tomada. Para convivir con el motor usamos la API async
// con `FREENECT_DEVICE_CAMERA` únicamente.

use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct FreenectFrameMode {
    pub reserved: u32,
    pub resolution: i32,
    pub video_format: i32,
    pub bytes: i32,
    pub width: i16,
    pub height: i16,
    pub data_bits_per_pixel: i8,
    pub padding_bits_per_pixel: i8,
    pub framerate: i8,
    pub is_valid: i8,
}

#[repr(C)]
struct FreenectContext {
    _private: [u8; 0],
}

#[repr(C)]
struct FreenectDevice {
    _private: [u8; 0],
}

const FREENECT_DEVICE_CAMERA: i32 = 0x02;
const FREENECT_RESOLUTION_MEDIUM: i32 = 1;

type VideoCallback =
    extern "C" fn(dev: *mut FreenectDevice, video: *mut c_void, timestamp: u32);
type DepthCallback =
    extern "C" fn(dev: *mut FreenectDevice, depth: *mut c_void, timestamp: u32);

#[link(name = "freenect")]
unsafe extern "C" {
    fn freenect_init(ctx: *mut *mut FreenectContext, usb_ctx: *mut c_void) -> i32;
    fn freenect_shutdown(ctx: *mut FreenectContext) -> i32;
    fn freenect_select_subdevices(ctx: *mut FreenectContext, subdevs: i32);
    fn freenect_open_device(
        ctx: *mut FreenectContext,
        dev: *mut *mut FreenectDevice,
        index: i32,
    ) -> i32;
    fn freenect_close_device(dev: *mut FreenectDevice) -> i32;
    fn freenect_find_video_mode(res: i32, fmt: i32) -> FreenectFrameMode;
    fn freenect_set_video_mode(dev: *mut FreenectDevice, mode: FreenectFrameMode) -> i32;
    fn freenect_set_video_callback(dev: *mut FreenectDevice, cb: Option<VideoCallback>);
    fn freenect_start_video(dev: *mut FreenectDevice) -> i32;
    fn freenect_stop_video(dev: *mut FreenectDevice) -> i32;
    fn freenect_find_depth_mode(res: i32, fmt: i32) -> FreenectFrameMode;
    fn freenect_set_depth_mode(dev: *mut FreenectDevice, mode: FreenectFrameMode) -> i32;
    fn freenect_set_depth_callback(dev: *mut FreenectDevice, cb: Option<DepthCallback>);
    fn freenect_start_depth(dev: *mut FreenectDevice) -> i32;
    fn freenect_stop_depth(dev: *mut FreenectDevice) -> i32;
    fn freenect_process_events_timeout(
        ctx: *mut FreenectContext,
        timeout: *mut libc::timeval,
    ) -> i32;
}

pub const IR_SIZE: usize = WIDTH * HEIGHT;
pub const DEPTH_SIZE: usize = WIDTH * HEIGHT * 2;

const FREENECT_VIDEO_BAYER: i32 = 1;
const FREENECT_VIDEO_IR_8BIT: i32 = 2;
const FREENECT_DEPTH_MM: i32 = 5;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CameraMode {
    Rgb,
    Ir,
    Depth,
}

impl CameraMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Rgb => "rgb",
            Self::Ir => "ir",
            Self::Depth => "depth",
        }
    }
}

pub enum CameraFrame<'a> {
    /// Bayer GRBG crudo, junto con la calidad de debayer ya resuelta.
    Bayer(&'a [u8], EffectiveQuality),
    Ir(&'a [u8]),
    DepthMm(&'a [u8]),
}

static CURRENT_MODE: AtomicU8 = AtomicU8::new(0);
static VIDEO_SLOT: OnceLock<Mutex<Option<Vec<u8>>>> = OnceLock::new();
static DEPTH_SLOT: OnceLock<Mutex<Option<Vec<u8>>>> = OnceLock::new();

fn lock_slot<'a>(
    slot: &'a OnceLock<Mutex<Option<Vec<u8>>>>,
) -> std::sync::MutexGuard<'a, Option<Vec<u8>>> {
    match slot.get_or_init(|| Mutex::new(None)).lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    }
}

extern "C" fn video_callback(
    _dev: *mut FreenectDevice,
    video: *mut c_void,
    _timestamp: u32,
) {
    if video.is_null() {
        return;
    }
    let mode = CURRENT_MODE.load(Ordering::SeqCst);
    if mode == CameraMode::Depth as u8 {
        return;
    }
    let size = if mode == CameraMode::Ir as u8 {
        IR_SIZE
    } else {
        BAYER_SIZE
    };
    let mut guard = lock_slot(&VIDEO_SLOT);
    let frame = guard.get_or_insert_with(|| vec![0u8; size]);
    if frame.len() != size {
        *frame = vec![0u8; size];
    }
    unsafe {
        ptr::copy_nonoverlapping(video as *const u8, frame.as_mut_ptr(), size);
    }
}

extern "C" fn depth_callback(
    _dev: *mut FreenectDevice,
    depth: *mut c_void,
    _timestamp: u32,
) {
    if depth.is_null() {
        return;
    }
    let mut guard = lock_slot(&DEPTH_SLOT);
    let frame = guard.get_or_insert_with(|| vec![0u8; DEPTH_SIZE]);
    unsafe {
        ptr::copy_nonoverlapping(depth as *const u8, frame.as_mut_ptr(), DEPTH_SIZE);
    }
}

fn take_slot(
    slot: &OnceLock<Mutex<Option<Vec<u8>>>>,
    out: &mut [u8],
) -> Option<usize> {
    let mut guard = lock_slot(slot);
    if let Some(frame) = guard.take() {
        if frame.len() > out.len() {
            return None;
        }
        out[..frame.len()].copy_from_slice(&frame);
        Some(frame.len())
    } else {
        None
    }
}

fn clear_slots() {
    let _ = lock_slot(&VIDEO_SLOT).take();
    let _ = lock_slot(&DEPTH_SLOT).take();
}

/// Corre la cámara en modo camera-only. Arranca Bayer + depth y escucha
/// cambios de modo por `modes` (rgb/ir/depth). `quality_requested` guarda
/// `auto/fast/balanced/sharp`; `quality_effective` publica lo que se está
/// usando. Nunca abre `02bb` como subdispositivo.
pub fn run_camera<F>(
    running: &AtomicBool,
    modes: std::sync::mpsc::Receiver<CameraMode>,
    quality_requested: &AtomicU8,
    quality_effective: &AtomicU8,
    mut on_frame: F,
) -> Result<(), String>
where
    F: FnMut(CameraFrame<'_>),
{
    let mut ctx: *mut FreenectContext = std::ptr::null_mut();
    let ret = unsafe { freenect_init(&mut ctx, std::ptr::null_mut()) };
    if ret < 0 || ctx.is_null() {
        return Err(format!("freenect_init falló: {ret}"));
    }

    unsafe { freenect_select_subdevices(ctx, FREENECT_DEVICE_CAMERA) };

    let mut dev: *mut FreenectDevice = std::ptr::null_mut();
    let ret = unsafe { freenect_open_device(ctx, &mut dev, 0) };
    if ret < 0 || dev.is_null() {
        unsafe { freenect_shutdown(ctx) };
        return Err(format!("freenect_open_device falló: {ret}"));
    }

    let bayer =
        unsafe { freenect_find_video_mode(FREENECT_RESOLUTION_MEDIUM, FREENECT_VIDEO_BAYER) };
    if bayer.is_valid == 0 || bayer.bytes as usize != BAYER_SIZE {
        unsafe {
            freenect_close_device(dev);
            freenect_shutdown(ctx);
        }
        return Err(format!(
            "modo Bayer inválido: valid={} bytes={}",
            bayer.is_valid, bayer.bytes
        ));
    }
    if unsafe { freenect_set_video_mode(dev, bayer) } < 0 {
        unsafe {
            freenect_close_device(dev);
            freenect_shutdown(ctx);
        }
        return Err("freenect_set_video_mode(Bayer) falló".to_owned());
    }
    unsafe { freenect_set_video_callback(dev, Some(video_callback)) };
    if unsafe { freenect_start_video(dev) } < 0 {
        unsafe {
            freenect_close_device(dev);
            freenect_shutdown(ctx);
        }
        return Err("freenect_start_video falló".to_owned());
    }

    let depth =
        unsafe { freenect_find_depth_mode(FREENECT_RESOLUTION_MEDIUM, FREENECT_DEPTH_MM) };
    if depth.is_valid == 0 || depth.bytes as usize != DEPTH_SIZE {
        unsafe {
            freenect_stop_video(dev);
            freenect_close_device(dev);
            freenect_shutdown(ctx);
        }
        return Err(format!(
            "modo depth inválido: valid={} bytes={}",
            depth.is_valid, depth.bytes
        ));
    }
    if unsafe { freenect_set_depth_mode(dev, depth) } < 0 {
        unsafe {
            freenect_stop_video(dev);
            freenect_close_device(dev);
            freenect_shutdown(ctx);
        }
        return Err("freenect_set_depth_mode falló".to_owned());
    }
    unsafe { freenect_set_depth_callback(dev, Some(depth_callback)) };
    if unsafe { freenect_start_depth(dev) } < 0 {
        unsafe {
            freenect_stop_video(dev);
            freenect_close_device(dev);
            freenect_shutdown(ctx);
        }
        return Err("freenect_start_depth falló".to_owned());
    }

    let requested_start =
        Quality::from_u8(quality_requested.load(Ordering::Relaxed)).unwrap_or(Quality::Auto);
    let mut auto_choice = EffectiveQuality::Fast;
    if requested_start == Quality::Auto {
        let bench = benchmark_quality();
        auto_choice = bench.chosen;
        eprintln!(
            "kinectd-video: calidad auto -> {} (VNG {:.1} ms, PPG {:.1} ms, bilinear {:.1} ms)",
            auto_choice.as_str(),
            bench.sharp_ms,
            bench.balanced_ms,
            bench.fast_ms
        );
    }
    let mut effective = requested_start.effective().unwrap_or(auto_choice);
    quality_effective.store(effective as u8, Ordering::Relaxed);

    CURRENT_MODE.store(CameraMode::Rgb as u8, Ordering::SeqCst);
    let mut current = CameraMode::Rgb;
    let mut video_buf = vec![0u8; BAYER_SIZE];
    let mut depth_buf = vec![0u8; DEPTH_SIZE];

    while running.load(Ordering::SeqCst) {
        let requested =
            Quality::from_u8(quality_requested.load(Ordering::Relaxed)).unwrap_or(Quality::Auto);
        let wanted = requested.effective().unwrap_or(auto_choice);
        if wanted != effective {
            effective = wanted;
            quality_effective.store(effective as u8, Ordering::Relaxed);
            eprintln!("kinectd-video: calidad -> {}", effective.as_str());
        }

        while let Ok(mode) = modes.try_recv() {
            if mode == current {
                continue;
            }
            if mode != CameraMode::Depth {
                unsafe {
                    freenect_stop_video(dev);
                }
                let fmt = match mode {
                    CameraMode::Rgb => FREENECT_VIDEO_BAYER,
                    CameraMode::Ir => FREENECT_VIDEO_IR_8BIT,
                    CameraMode::Depth => unreachable!(),
                };
                let m = unsafe { freenect_find_video_mode(FREENECT_RESOLUTION_MEDIUM, fmt) };
                let valid = m.is_valid != 0
                    && if mode == CameraMode::Rgb {
                        m.bytes as usize == BAYER_SIZE
                    } else {
                        m.bytes as usize >= IR_SIZE
                    };
                if !valid {
                    return Err(format!(
                        "modo de video {:?} inválido: valid={} bytes={}",
                        mode, m.is_valid, m.bytes
                    ));
                }
                if unsafe { freenect_set_video_mode(dev, m) } < 0 {
                    return Err(format!("no pude cambiar a video {:?}", mode));
                }
                if unsafe { freenect_start_video(dev) } < 0 {
                    return Err(format!("no pude reiniciar video {:?}", mode));
                }
            }
            CURRENT_MODE.store(mode as u8, Ordering::SeqCst);
            clear_slots();
            current = mode;
        }

        let mut tv = libc::timeval {
            tv_sec: 0,
            tv_usec: 10_000,
        };
        unsafe {
            freenect_process_events_timeout(ctx, &mut tv);
        }

        match current {
            CameraMode::Rgb => {
                if let Some(n) = take_slot(&VIDEO_SLOT, &mut video_buf) {
                    let n = n.min(BAYER_SIZE);
                    on_frame(CameraFrame::Bayer(&video_buf[..n], effective));
                }
            }
            CameraMode::Ir => {
                if let Some(n) = take_slot(&VIDEO_SLOT, &mut video_buf) {
                    let n = n.min(IR_SIZE);
                    on_frame(CameraFrame::Ir(&video_buf[..n]));
                }
            }
            CameraMode::Depth => {
                if let Some(n) = take_slot(&DEPTH_SLOT, &mut depth_buf) {
                    on_frame(CameraFrame::DepthMm(&depth_buf[..n]));
                }
            }
        }
    }

    unsafe {
        freenect_stop_depth(dev);
        freenect_stop_video(dev);
        freenect_close_device(dev);
        freenect_shutdown(ctx);
    }
    Ok(())
}

/// Convierte IR 8-bit (640x480) a RGB gris, para el stream MJPEG.
pub fn ir_to_rgb(ir: &[u8], rgb: &mut [u8]) {
    assert!(ir.len() >= IR_SIZE);
    assert_eq!(rgb.len(), RGB_SIZE);
    for (i, &value) in ir.iter().take(IR_SIZE).enumerate() {
        rgb[i * 3] = value;
        rgb[i * 3 + 1] = value;
        rgb[i * 3 + 2] = value;
    }
}

/// Convierte IR 8-bit (640x480) a YUYV.
pub fn ir_to_yuyv(ir: &[u8], yuyv: &mut [u8]) {
    assert!(ir.len() >= IR_SIZE);
    assert_eq!(yuyv.len(), YUYV_SIZE);
    let mut i = 0usize;
    while i < IR_SIZE {
        yuyv[i * 2] = ir[i];
        yuyv[i * 2 + 1] = 128;
        yuyv[i * 2 + 2] = ir[i + 1];
        yuyv[i * 2 + 3] = 128;
        i += 2;
    }
}

/// Convierte profundidad en milímetros a un mapa de calor cálido RGB.
pub fn depth_mm_to_rgb(depth: &[u8], rgb: &mut [u8]) {
    assert!(depth.len() >= DEPTH_SIZE);
    assert_eq!(rgb.len(), RGB_SIZE);
    for i in 0..WIDTH * HEIGHT {
        let mm = u16::from_le_bytes([depth[i * 2], depth[i * 2 + 1]]) as f32;
        let (r, g, b) = if mm == 0.0 {
            (24, 20, 18)
        } else {
            let t = ((mm - 500.0) / 4000.0).clamp(0.0, 1.0);
            if t < 0.5 {
                lerp_rgb((244, 241, 234), (217, 119, 87), t * 2.0)
            } else {
                lerp_rgb((217, 119, 87), (58, 42, 34), (t - 0.5) * 2.0)
            }
        };
        rgb[i * 3] = r;
        rgb[i * 3 + 1] = g;
        rgb[i * 3 + 2] = b;
    }
}

fn lerp_rgb(a: (u8, u8, u8), b: (u8, u8, u8), t: f32) -> (u8, u8, u8) {
    let t = t.clamp(0.0, 1.0);
    (
        (a.0 as f32 + (b.0 as f32 - a.0 as f32) * t) as u8,
        (a.1 as f32 + (b.1 as f32 - a.1 as f32) * t) as u8,
        (a.2 as f32 + (b.2 as f32 - a.2 as f32) * t) as u8,
    )
}
