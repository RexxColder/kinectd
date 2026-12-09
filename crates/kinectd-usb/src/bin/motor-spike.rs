//! Prueba manual del motor/LED.
//!
//! Uso:
//!   cargo run -p kinectd-usb --bin motor-spike -- led green
//!   cargo run -p kinectd-usb --bin motor-spike -- led off
//!   cargo run -p kinectd-usb --bin motor-spike -- tilt 10
//!   cargo run -p kinectd-usb --bin motor-spike -- status

use std::time::Duration;

use kinectd_usb::{Led, Motor};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut motor = Motor::open()?;

    match args.as_slice() {
        [cmd, value] if cmd == "led" => {
            let led = match value.as_str() {
                "off" => Led::Off,
                "green" | "verde" => Led::Green,
                "red" | "rojo" => Led::Red,
                "blink" => Led::Blink,
                other => return Err(format!("LED desconocido: {other}").into()),
            };
            motor.set_led(led)?;
            println!("LED {led:?}");
        }
        [cmd, value] if cmd == "tilt" => {
            let angle: f64 = value.parse()?;
            let final_tilt = motor.tilt_and_wait(angle, Duration::from_secs(6))?;
            println!("tilt objetivo={angle} final={final_tilt:.1}");
        }
        [cmd] if cmd == "status" => {
            let a = motor.accel()?;
            println!(
                "tilt={:.1}° accel=({:.2}, {:.2}, {:.2}) m/s²",
                a.tilt, a.x, a.y, a.z
            );
        }
        _ => {
            eprintln!("uso: motor-spike led <off|green|red|blink> | tilt <grados> | status");
        }
    }
    Ok(())
}
