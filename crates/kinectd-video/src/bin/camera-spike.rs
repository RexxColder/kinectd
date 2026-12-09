//! Spike de cámara: libfreenect -> /dev/video10 (v4l2loopback).
//!
//! Uso:
//!   cargo run -p kinectd-video --bin camera-spike -- [segundos] [device]
//!
//! Por defecto corre 15 segundos sobre /dev/video10. No toca firmware ni
//! audio; solo abre la cámara RGB.

use std::time::{Duration, Instant};

use v4l::buffer::Type;
use v4l::format::{Format, FourCC};
use v4l::io::traits::OutputStream;
use v4l::prelude::*;
use v4l::video::Output;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let seconds: u64 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(15);
    let device = std::env::args()
        .nth(2)
        .unwrap_or_else(|| "/dev/video10".to_owned());

    let dev = v4l::Device::with_path(&device)?;
    let fmt = Format::new(
        kinectd_video::WIDTH as u32,
        kinectd_video::HEIGHT as u32,
        FourCC::new(b"YUYV"),
    );
    let actual = Output::set_format(&dev, &fmt)?;
    println!(
        "loopback {}: {}x{} {:?}",
        device, actual.width, actual.height, actual.fourcc
    );

    let mut stream = MmapStream::with_buffers(&dev, Type::VideoOutput, 4)?;
    let mut rgb = vec![0u8; kinectd_video::RGB_SIZE];
    let mut yuyv = vec![0u8; kinectd_video::YUYV_SIZE];

    let start = Instant::now();
    let mut frames = 0u64;
    let mut last_report = Instant::now();
    let mut errors = 0u64;

    while start.elapsed() < Duration::from_secs(seconds) {
        match kinectd_video::grab_rgb_into(&mut rgb) {
            Ok(_) => {
                kinectd_video::rgb_to_yuyv(&rgb, &mut yuyv);
                let (buf_out, meta) = OutputStream::next(&mut stream)?;
                let n = yuyv.len().min(buf_out.len());
                buf_out[..n].copy_from_slice(&yuyv[..n]);
                meta.field = 0;
                meta.bytesused = n as u32;
                frames += 1;
            }
            Err(e) => {
                errors += 1;
                if errors <= 3 {
                    eprintln!("freenect_sync_get_video error {e}");
                }
            }
        }

        if last_report.elapsed() >= Duration::from_secs(1) {
            let fps = frames as f64 / last_report.elapsed().as_secs_f64();
            println!("frames={frames} fps={fps:.1} errors={errors}");
            last_report = Instant::now();
        }

        std::thread::sleep(Duration::from_millis(33));
    }

    kinectd_video::sync_stop();
    println!("spike terminado: {frames} frames, {errors} errores");
    Ok(())
}
