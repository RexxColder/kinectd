//! kinectd — cámara RGB/IR/depth a v4l2loopback.
//!
//! Expone un socket de control en `$XDG_RUNTIME_DIR/kinectd/control.sock`
//! para cambiar el modo y la calidad desde la GUI:
//!   mode rgb | mode ir | mode depth
//!   quality auto | quality fast | quality balanced | quality sharp
//!
//! La GUI recibe el preview por `$XDG_RUNTIME_DIR/kinectd/preview.sock` para
//! no ocupar `/dev/video10`; el loopback queda libre para Discord/navegadores.
//!
//! Usa libfreenect en modo camera-only (FREENECT_DEVICE_CAMERA) para no
//! retener `02bb`; motor y audio pueden convivir.

use std::error::Error;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use jpeg_encoder::{ColorType as JpegColorType, Encoder as JpegEncoder};
use kinectd_video::{CameraFrame, Demosaicer, EffectiveQuality, Quality};
use v4l::buffer::Type;

mod preview;
use v4l::format::{Format, FourCC};
use v4l::io::traits::OutputStream;
use v4l::prelude::*;
use v4l::video::Output;

fn main() -> Result<(), Box<dyn Error>> {
    let device = parse_device();
    eprintln!("kinectd: cámara -> {device}");

    let dev = v4l::Device::with_path(&device).map_err(|err| {
        format!(
            "no pude abrir {device}: {err}. Si no existe, cargá v4l2loopback \
             (sudo modprobe v4l2loopback) o ejecutá packaging/install.sh"
        )
    })?;
    let fmt = Format::new(
        kinectd_video::WIDTH as u32,
        kinectd_video::HEIGHT as u32,
        FourCC::new(b"MJPG"),
    );
    let actual = Output::set_format(&dev, &fmt)?;
    eprintln!(
        "kinectd: loopback {}x{} {:?}",
        actual.width, actual.height, actual.fourcc
    );

    let mut stream = MmapStream::with_buffers(&dev, Type::VideoOutput, 4)?;
    let mut yuyv = vec![0u8; kinectd_video::YUYV_SIZE];
    let mut rgb = vec![0u8; kinectd_video::RGB_SIZE];
    let mut depth_rgb = vec![0u8; kinectd_video::RGB_SIZE];
    let mut jpeg = Vec::with_capacity(256 * 1024);
    let mut demosaicer = Demosaicer::new();

    let quality_requested = Arc::new(AtomicU8::new(Quality::Auto as u8));
    let quality_effective = Arc::new(AtomicU8::new(EffectiveQuality::Fast as u8));
    if let Ok(value) = std::env::var("KINECTD_QUALITY") {
        match Quality::from_str(value.trim()) {
            Some(quality) => {
                quality_requested.store(quality as u8, Ordering::Relaxed);
                eprintln!("kinectd: calidad inicial {}", quality.as_str());
            }
            None => eprintln!(
                "kinectd: KINECTD_QUALITY inválido ({value:?}); uso auto"
            ),
        }
    }

    let (mode_tx, mode_rx) = mpsc::channel();
    if let Err(err) = spawn_control(
        mode_tx,
        quality_requested.clone(),
        quality_effective.clone(),
    ) {
        eprintln!("kinectd: control socket: {err}");
    }

    let preview_hub = match preview::PreviewHub::spawn() {
        Ok(hub) => Some(hub),
        Err(err) => {
            eprintln!("kinectd: preview: {err}");
            None
        }
    };

    let running = Arc::new(AtomicBool::new(true));
    let start = Instant::now();
    let mut frames = 0u64;
    let mut errors = 0u64;
    let mut last_report = Instant::now();
    let mut last_frames = 0u64;

    let result = kinectd_video::run_camera(
        &running,
        mode_rx,
        &quality_requested,
        &quality_effective,
        |frame| {
            let jpeg_src: &[u8] = match frame {
                CameraFrame::Bayer(data, quality) => {
                    demosaicer.process(data, quality, &mut rgb);
                    kinectd_video::rgb_to_yuyv(&rgb, &mut yuyv);
                    &rgb
                }
                CameraFrame::Ir(data) => {
                    kinectd_video::ir_to_rgb(data, &mut rgb);
                    kinectd_video::ir_to_yuyv(data, &mut yuyv);
                    &rgb
                }
                CameraFrame::DepthMm(data) => {
                    kinectd_video::depth_mm_to_rgb(data, &mut depth_rgb);
                    kinectd_video::rgb_to_yuyv(&depth_rgb, &mut yuyv);
                    &depth_rgb
                }
            };

            if let Some(hub) = &preview_hub {
                hub.send(&yuyv);
            }

            jpeg.clear();
            let encoded = {
                let encoder = JpegEncoder::new(&mut jpeg, 85);
                encoder
                    .encode(
                        jpeg_src,
                        kinectd_video::WIDTH as u16,
                        kinectd_video::HEIGHT as u16,
                        JpegColorType::Rgb,
                    )
                    .is_ok()
            };
            if !encoded {
                errors += 1;
                if errors <= 3 {
                    eprintln!("kinectd: no pude codificar el frame MJPEG");
                }
            } else {
                match OutputStream::next(&mut stream) {
                    Ok((buf, meta)) => {
                        if jpeg.len() > buf.len() {
                            errors += 1;
                            if errors <= 3 {
                                eprintln!(
                                    "kinectd: frame MJPEG no entra en el buffer ({} > {})",
                                    jpeg.len(),
                                    buf.len()
                                );
                            }
                        } else {
                            let n = jpeg.len();
                            buf[..n].copy_from_slice(&jpeg[..n]);
                            meta.field = 0;
                            meta.bytesused = n as u32;
                            frames += 1;
                        }
                    }
                    Err(err) => {
                        errors += 1;
                        if errors <= 3 {
                            eprintln!("kinectd: error escribiendo loopback: {err}");
                        }
                    }
                }
            }

            if last_report.elapsed() >= Duration::from_secs(5) {
                let elapsed = last_report.elapsed().as_secs_f64();
                let fps = (frames - last_frames) as f64 / elapsed;
                eprintln!(
                    "kinectd: frames={frames} fps={fps:.1} errors={errors} uptime={:.1}s",
                    start.elapsed().as_secs_f64()
                );
                last_report = Instant::now();
                last_frames = frames;
            }
        },
    );

    if let Err(err) = result {
        eprintln!("kinectd: {err}");
        return Err(err.into());
    }
    eprintln!("kinectd: detenido ({frames} frames, {errors} errores)");
    Ok(())
}

fn spawn_control(
    tx: mpsc::Sender<kinectd_video::CameraMode>,
    quality_requested: Arc<AtomicU8>,
    quality_effective: Arc<AtomicU8>,
) -> Result<(), String> {
    let path = control_path()?;
    let dir = path.parent().ok_or("ruta de control inválida")?;
    std::fs::create_dir_all(dir)
        .map_err(|e| format!("no pude crear {}: {e}", dir.display()))?;
    let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    if let Ok(meta) = std::fs::symlink_metadata(&path) {
        if meta.file_type().is_socket() {
            let _ = std::fs::remove_file(&path);
        } else {
            return Err(format!("{} existe y no es un socket", path.display()));
        }
    }
    let listener = UnixListener::bind(&path)
        .map_err(|e| format!("no pude escuchar en {}: {e}", path.display()))?;
    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    eprintln!("kinectd: control en {}", path.display());

    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = match stream {
                Ok(stream) => stream,
                Err(_) => continue,
            };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let mut reader = match stream.try_clone() {
                Ok(clone) => BufReader::new(clone),
                Err(_) => continue,
            };
            let mut line = String::new();
            if reader.read_line(&mut line).is_err() {
                continue;
            }
            let response = match line.trim() {
                "mode rgb" => {
                    let _ = tx.send(kinectd_video::CameraMode::Rgb);
                    "ok rgb\n".to_owned()
                }
                "mode ir" => {
                    let _ = tx.send(kinectd_video::CameraMode::Ir);
                    "ok ir\n".to_owned()
                }
                "mode depth" => {
                    let _ = tx.send(kinectd_video::CameraMode::Depth);
                    "ok depth\n".to_owned()
                }
                "quality auto" => {
                    quality_requested.store(Quality::Auto as u8, Ordering::Relaxed);
                    "ok auto\n".to_owned()
                }
                "quality fast" => {
                    quality_requested.store(Quality::Fast as u8, Ordering::Relaxed);
                    "ok fast\n".to_owned()
                }
                "quality balanced" => {
                    quality_requested.store(Quality::Balanced as u8, Ordering::Relaxed);
                    "ok balanced\n".to_owned()
                }
                "quality sharp" => {
                    quality_requested.store(Quality::Sharp as u8, Ordering::Relaxed);
                    "ok sharp\n".to_owned()
                }
                "status" => {
                    let requested = Quality::from_u8(
                        quality_requested.load(Ordering::Relaxed),
                    )
                    .map(Quality::as_str)
                    .unwrap_or("auto");
                    let effective = EffectiveQuality::from_u8(
                        quality_effective.load(Ordering::Relaxed),
                    )
                    .map(EffectiveQuality::as_str)
                    .unwrap_or("fast");
                    format!("ok {requested} {effective}\n")
                }
                _ => "error\n".to_owned(),
            };
            let _ = stream.write_all(response.as_bytes());
        }
    });
    Ok(())
}

fn control_path() -> Result<PathBuf, String> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")
        .ok_or_else(|| "XDG_RUNTIME_DIR no está definido".to_owned())?;
    Ok(PathBuf::from(runtime).join("kinectd/control.sock"))
}

fn parse_device() -> String {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--device" {
            if let Some(path) = args.next() {
                return path;
            }
        }
        if let Some(path) = arg.strip_prefix("--device=") {
            return path.to_owned();
        }
    }
    "/dev/video10".to_owned()
}
