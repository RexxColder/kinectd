//! Validación y carga del firmware UAC del Kinect for Windows 1473.
//!
//! El firmware es una imagen ARM que se carga en RAM (`02ad` -> `02bb`).
//! No se graba en flash: al cortar la alimentación hay que volver a subirlo.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rusb::{DeviceHandle, GlobalContext};
use sha2::{Digest, Sha256};

mod install;
pub use install::*;

pub const VID: u16 = 0x045e;
pub const PID_BOOTLOADER: u16 = 0x02ad;
pub const PID_RUNTIME: u16 = 0x02bb;
pub const PID_1414_MOTOR: u16 = 0x02b0;
pub const PID_1517_CAMERA: u16 = 0x02bf;

pub const FW_MAGIC: u32 = 0xCA77_F00D;
pub const BOOT_MAGIC: u32 = 0x0602_2009;
pub const REPLY_MAGIC: u32 = 0x0a6f_e000;
pub const PAGE_SIZE: usize = 0x4000;
pub const CHUNK_SIZE: usize = 512;

pub const FW_SIZE: usize = 145_920;
pub const FW_BASE: u32 = 0x0008_0000;
pub const FW_ENTRY: u32 = 0x0008_0030;
pub const FW_VERSION: (u16, u16, u16, u16) = (1, 2, 709, 0);
pub const FW_SHA256: &str = "4467ae36ad378c58477432729d74eed0f9d45d35213f4430a781d90f64cea3f9";

#[derive(Debug, Clone, Copy)]
pub struct Header {
    pub minor: u16,
    pub major: u16,
    pub release: u16,
    pub patch: u16,
    pub base: u32,
    pub size: u32,
    pub entry: u32,
}

impl Header {
    pub fn version(&self) -> (u16, u16, u16, u16) {
        (self.major, self.minor, self.release, self.patch)
    }
}

#[derive(Debug, Clone)]
pub struct FirmwareImage {
    pub path: PathBuf,
    pub data: Vec<u8>,
    pub header: Header,
    pub sha256: String,
}

#[derive(Debug, Clone)]
pub enum UploadEvent {
    Validated,
    Uploading { sent: usize, total: usize },
    Launching,
    WaitingRuntime,
    Done,
}

pub fn default_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Ok(path) = std::env::var("K4W_FIRMWARE") {
        paths.push(PathBuf::from(path));
    }
    paths.push(PathBuf::from("/usr/lib/firmware/kinect_uac_firmware.bin"));
    paths.push(PathBuf::from("/lib/firmware/kinect_uac_firmware.bin"));
    if let Some(home) = std::env::var_os("HOME") {
        let base = PathBuf::from(home).join(".local/share/kinectd/firmware");
        paths.push(base.join("UAC-1.2.709.0.bin"));
        paths.push(base.join("kinect_uac_firmware.bin"));
    }
    paths
}

pub fn load_default() -> Result<FirmwareImage, String> {
    for path in default_paths() {
        if path.is_file() {
            if let Ok(image) = load(&path) {
                return Ok(image);
            }
        }
    }
    Err("No encontré el firmware UAC del 1473. Extraelo del KinectRuntime o pasá una ruta.".to_owned())
}

pub fn load(path: &Path) -> Result<FirmwareImage, String> {
    let data = std::fs::read(path).map_err(|e| format!("No pude leer {}: {e}", path.display()))?;
    let header = parse_header(&data)?;
    let sha256 = hex::encode(Sha256::digest(&data));
    Ok(FirmwareImage {
        path: path.to_path_buf(),
        data,
        header,
        sha256,
    })
}

pub fn parse_header(data: &[u8]) -> Result<Header, String> {
    if data.len() < 0x30 {
        return Err("La imagen es más chica que el header de 0x30 bytes".to_owned());
    }
    let magic = u32::from_le_bytes(data[0..4].try_into().unwrap());
    if magic != FW_MAGIC {
        return Err(format!("Magic inválido: {magic:#010x}"));
    }
    let minor = u16::from_le_bytes(data[4..6].try_into().unwrap());
    let major = u16::from_le_bytes(data[6..8].try_into().unwrap());
    let release = u16::from_le_bytes(data[8..10].try_into().unwrap());
    let patch = u16::from_le_bytes(data[10..12].try_into().unwrap());
    let base = u32::from_le_bytes(data[12..16].try_into().unwrap());
    let size = u32::from_le_bytes(data[16..20].try_into().unwrap());
    let entry = u32::from_le_bytes(data[20..24].try_into().unwrap());
    let header = Header {
        minor,
        major,
        release,
        patch,
        base,
        size,
        entry,
    };
    if size as usize != data.len() {
        return Err(format!(
            "Tamaño declarado {} != archivo {}",
            size,
            data.len()
        ));
    }
    if size as usize > 1024 * 1024 {
        return Err("Tamaño de firmware sospechosamente grande".to_owned());
    }
    if base != FW_BASE {
        return Err(format!("Base inesperada: {base:#x}"));
    }
    if entry < base || entry >= base + size || entry % 4 != 0 {
        return Err(format!("Entry inválido: {entry:#x}"));
    }
    Ok(header)
}

pub fn validate_for_1473(image: &FirmwareImage) -> Result<(), String> {
    if image.sha256 != FW_SHA256 {
        return Err(format!(
            "SHA-256 inesperado: {} (esperado {FW_SHA256})",
            image.sha256
        ));
    }
    if image.header.version() != FW_VERSION {
        return Err(format!(
            "Versión inesperada: {:?} (esperada {FW_VERSION:?})",
            image.header.version()
        ));
    }
    if image.data.len() != FW_SIZE || image.header.size as usize != FW_SIZE {
        return Err(format!(
            "Tamaño inesperado: {} (esperado {FW_SIZE})",
            image.data.len()
        ));
    }
    if image.header.entry != FW_ENTRY {
        return Err(format!(
            "Entry inesperado: {:#x} (esperado {FW_ENTRY:#x})",
            image.header.entry
        ));
    }
    Ok(())
}

fn ensure_1473() -> Result<(), String> {
    let devices = rusb::devices().map_err(|e| format!("rusb: {e}"))?;
    for device in devices.iter() {
        let desc = match device.device_descriptor() {
            Ok(d) => d,
            Err(_) => continue,
        };
        if desc.vendor_id() != VID {
            continue;
        }
        match desc.product_id() {
            PID_1414_MOTOR => {
                return Err("Es un Xbox 360 Kinect 1414; no le subo el UAC del 1473.".to_owned());
            }
            PID_1517_CAMERA => {
                return Err("Es un Kinect 1517; usa el firmware K4W específico.".to_owned());
            }
            _ => {}
        }
    }
    Ok(())
}

fn present(pid: u16) -> bool {
    let Ok(devices) = rusb::devices() else {
        return false;
    };
    devices.iter().any(|device| {
        device
            .device_descriptor()
            .map(|d| d.vendor_id() == VID && d.product_id() == pid)
            .unwrap_or(false)
    })
}

pub fn bootloader_present() -> bool {
    present(PID_BOOTLOADER)
}

pub fn runtime_present() -> bool {
    present(PID_RUNTIME)
}

fn write_command(
    handle: &DeviceHandle<GlobalContext>,
    command: &[u8],
) -> Result<Vec<u8>, String> {
    handle
        .write_bulk(0x01, command, Duration::from_secs(2))
        .map_err(|e| format!("bulk OUT: {e}"))?;
    let mut reply = [0u8; 512];
    let n = handle
        .read_bulk(0x81, &mut reply, Duration::from_secs(2))
        .map_err(|e| format!("bulk IN: {e}"))?;
    if n < 4 {
        return Err(format!("reply corto: {n} bytes"));
    }
    let magic = u32::from_le_bytes(reply[0..4].try_into().unwrap());
    if magic != REPLY_MAGIC {
        return Err(format!("reply magic inválido: {magic:#010x}"));
    }
    Ok(reply[..n].to_vec())
}

fn boot_cmd(tag: u32, bytes: u32, cmd: u32, addr: u32) -> [u8; 24] {
    let mut buf = [0u8; 24];
    buf[0..4].copy_from_slice(&BOOT_MAGIC.to_le_bytes());
    buf[4..8].copy_from_slice(&tag.to_le_bytes());
    buf[8..12].copy_from_slice(&bytes.to_le_bytes());
    buf[12..16].copy_from_slice(&cmd.to_le_bytes());
    buf[16..20].copy_from_slice(&addr.to_le_bytes());
    buf
}

pub fn upload<F>(image: &FirmwareImage, mut progress: F) -> Result<(), String>
where
    F: FnMut(UploadEvent),
{
    validate_for_1473(image)?;
    ensure_1473()?;
    if !bootloader_present() {
        return Err("No hay bootloader 02ad; ¿ya está cargado el firmware?".to_owned());
    }

    let handle = rusb::open_device_with_vid_pid(VID, PID_BOOTLOADER)
        .ok_or_else(|| "No pude abrir 045e:02ad".to_owned())?;
    let _ = handle.set_auto_detach_kernel_driver(true);
    handle
        .claim_interface(0)
        .map_err(|e| format!("claim IF0: {e}"))?;

    let _ = handle.clear_halt(0x01);
    let _ = handle.clear_halt(0x81);
    progress(UploadEvent::Validated);

    // Query de versión del bootloader (no es fatal si el reply varía).
    let _ = write_command(&handle, &boot_cmd(1, 0x60, 0, 0x15));

    let mut tag = 2u32;
    let mut offset = 0usize;
    while offset < image.data.len() {
        let read = PAGE_SIZE.min(image.data.len() - offset);
        let addr = image.header.base + offset as u32;
        let cmd = boot_cmd(tag, read as u32, 0x03, addr);
        handle
            .write_bulk(0x01, &cmd, Duration::from_secs(2))
            .map_err(|e| format!("página {offset}: cmd: {e}"))?;
        let mut sent = 0usize;
        while sent < read {
            let n = CHUNK_SIZE.min(read - sent);
            handle
                .write_bulk(
                    0x01,
                    &image.data[offset + sent..offset + sent + n],
                    Duration::from_secs(2),
                )
                .map_err(|e| format!("página {offset}: datos: {e}"))?;
            sent += n;
        }
        let mut reply = [0u8; 512];
        let n = handle
            .read_bulk(0x81, &mut reply, Duration::from_secs(2))
            .map_err(|e| format!("página {offset}: reply: {e}"))?;
        if n < 4 {
            return Err(format!("página {offset}: reply corto ({n})"));
        }
        let magic = u32::from_le_bytes(reply[0..4].try_into().unwrap());
        if magic != REPLY_MAGIC {
            return Err(format!("página {offset}: reply magic {magic:#010x}"));
        }
        offset += read;
        tag = tag.wrapping_add(1);
        progress(UploadEvent::Uploading {
            sent: offset,
            total: image.data.len(),
        });
    }

    progress(UploadEvent::Launching);
    let launch = boot_cmd(tag, 0, 0x04, image.header.entry);
    write_command(&handle, &launch)?;

    let _ = handle.release_interface(0);
    drop(handle);

    progress(UploadEvent::WaitingRuntime);
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(10) {
        if runtime_present() {
            progress(UploadEvent::Done);
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Err("El firmware se subió pero 02bb no reapareció en 10 s".to_owned())
}
