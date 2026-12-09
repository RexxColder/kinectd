//! Protocolo de motor/LED del Kinect 1473 sobre el dispositivo de audio
//! `045e:02bb`. Reclama solo las interfaces 0 y 1; nunca las 2/3, que son
//! de `snd-usb-audio`.

use std::time::{Duration, Instant};

use rusb::{DeviceHandle, GlobalContext};

pub const VID: u16 = 0x045e;
pub const PID_RUNTIME: u16 = 0x02bb;
pub const EP_OUT: u8 = 0x01;
pub const EP_IN: u8 = 0x81;

const MOTOR_MAGIC_CMD: u32 = 0x0602_2009;
const MOTOR_MAGIC_REPLY: u32 = 0x0a6f_e000;
const CMD_SET_TILT: u32 = 0x803b;
const CMD_SET_LED: u32 = 0x10;
const CMD_GET_ACCEL: u32 = 0x8032;

pub const LED_OFF: u32 = 1;
pub const LED_BLINK: u32 = 2;
pub const LED_GREEN: u32 = 3;
pub const LED_RED: u32 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Led {
    Off,
    Green,
    Red,
    Blink,
}

impl Led {
    pub fn code(self) -> u32 {
        match self {
            Self::Off => LED_OFF,
            Self::Green => LED_GREEN,
            Self::Red => LED_RED,
            Self::Blink => LED_BLINK,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Accel {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub tilt: f64,
}

pub struct Motor {
    handle: DeviceHandle<GlobalContext>,
    claimed_if1: bool,
    tag: u32,
}

impl Motor {
    pub fn open() -> Result<Self, rusb::Error> {
        let handle = rusb::open_device_with_vid_pid(VID, PID_RUNTIME)
            .ok_or(rusb::Error::NoDevice)?;
        let _ = handle.set_auto_detach_kernel_driver(true);
        handle.claim_interface(0)?;
        let claimed_if1 = handle.claim_interface(1).is_ok();
        Ok(Self {
            handle,
            claimed_if1,
            tag: 1,
        })
    }

    fn command(&mut self, buf: &[u8]) -> Result<Vec<u8>, rusb::Error> {
        self.handle
            .write_bulk(EP_OUT, buf, Duration::from_secs(2))?;
        let mut reply = vec![0u8; 512];
        let n = self
            .handle
            .read_bulk(EP_IN, &mut reply, Duration::from_secs(2))?;
        reply.truncate(n);
        if n >= 4 {
            let magic = u32::from_le_bytes([reply[0], reply[1], reply[2], reply[3]]);
            if magic != MOTOR_MAGIC_REPLY {
                // El dispositivo a veces manda un paquete corto; lo dejamos pasar
                // y que el caller decida. No es fatal para LED/tilt.
            }
        }
        Ok(reply)
    }

    pub fn set_led(&mut self, led: Led) -> Result<(), rusb::Error> {
        let tag = self.next_tag();
        let mut buf = [0u8; 20];
        buf[0..4].copy_from_slice(&MOTOR_MAGIC_CMD.to_le_bytes());
        buf[4..8].copy_from_slice(&tag.to_le_bytes());
        buf[8..12].copy_from_slice(&0u32.to_le_bytes());
        buf[12..16].copy_from_slice(&CMD_SET_LED.to_le_bytes());
        buf[16..20].copy_from_slice(&led.code().to_le_bytes());
        let _ = self.command(&buf)?;
        Ok(())
    }

    pub fn set_tilt(&mut self, angle: f64) -> Result<(), rusb::Error> {
        let angle = angle.clamp(-31.0, 31.0);
        let tag = self.next_tag();
        let mut buf = [0u8; 20];
        buf[0..4].copy_from_slice(&MOTOR_MAGIC_CMD.to_le_bytes());
        buf[4..8].copy_from_slice(&tag.to_le_bytes());
        buf[8..12].copy_from_slice(&0u32.to_le_bytes());
        buf[12..16].copy_from_slice(&CMD_SET_TILT.to_le_bytes());
        let raw = (angle * 2.0) as i32 as u32;
        buf[16..20].copy_from_slice(&raw.to_le_bytes());
        let _ = self.command(&buf)?;
        Ok(())
    }

    pub fn accel(&mut self) -> Result<Accel, rusb::Error> {
        let tag = self.next_tag();
        let mut buf = [0u8; 16];
        buf[0..4].copy_from_slice(&MOTOR_MAGIC_CMD.to_le_bytes());
        buf[4..8].copy_from_slice(&tag.to_le_bytes());
        buf[8..12].copy_from_slice(&0x68u32.to_le_bytes());
        buf[12..16].copy_from_slice(&CMD_GET_ACCEL.to_le_bytes());
        let reply = self.command(&buf)?;

        let mut accel = Accel {
            x: 0.0,
            y: 0.0,
            z: 0.0,
            tilt: 0.0,
        };
        if reply.len() >= 28 {
            let ax = i32::from_le_bytes(reply[16..20].try_into().unwrap());
            let ay = i32::from_le_bytes(reply[20..24].try_into().unwrap());
            let az = i32::from_le_bytes(reply[24..28].try_into().unwrap());
            accel.x = ax as f64 / 819.0 * 9.80665;
            accel.y = ay as f64 / 819.0 * 9.80665;
            accel.z = az as f64 / 819.0 * 9.80665;
        }
        if reply.len() >= 32 {
            let tilt = i32::from_le_bytes(reply[28..32].try_into().unwrap());
            accel.tilt = tilt as f64 / 2.0;
        }

        // El firmware manda un reply extra; lo consumimos sin bloquear.
        let mut trailing = [0u8; 64];
        let _ = self
            .handle
            .read_bulk(EP_IN, &mut trailing, Duration::from_millis(200));
        Ok(accel)
    }

    pub fn tilt_and_wait(&mut self, target: f64, timeout: Duration) -> Result<f64, rusb::Error> {
        self.set_tilt(target)?;
        let start = Instant::now();
        let mut last = None;
        while start.elapsed() < timeout {
            std::thread::sleep(Duration::from_millis(200));
            match self.accel() {
                Ok(a) => {
                    last = Some(a.tilt);
                    if (a.tilt - target).abs() <= 1.0 {
                        return Ok(a.tilt);
                    }
                }
                Err(e) => return Err(e),
            }
        }
        Ok(last.unwrap_or(target))
    }

    fn next_tag(&mut self) -> u32 {
        let tag = self.tag;
        self.tag = self.tag.wrapping_add(1);
        tag
    }
}

impl Drop for Motor {
    fn drop(&mut self) {
        if self.claimed_if1 {
            let _ = self.handle.release_interface(1);
        }
        let _ = self.handle.release_interface(0);
    }
}
