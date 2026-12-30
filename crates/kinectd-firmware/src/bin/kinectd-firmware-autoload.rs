//! Carga silenciosa del UAC 1.2.709.0 en cada init del Kinect 1473.
//!
//! El firmware UAC se sube a RAM (`02ad` -> `02bb`), no se graba en flash:
//! cada arranque o reconexión USB hay que reenviarlo. Este binario resuelve
//! el UAC **exclusivamente desde el caché local** (nunca descarga), valida
//! SHA-256/header y lo sube con reintentos. Lo invocan el servicio systemd de
//! usuario (`kinectd.service`) y la regla udev sobre `045e:02ad`.

use std::fs::{File, OpenOptions};
use std::os::fd::AsRawFd;
use std::thread;
use std::time::Duration;

use kinectd_firmware::{
    bootloader_present, ensure_firmware_cached, runtime_present, upload, UploadEvent,
};

// En /tmp con modo 0666: lo comparten udev (root) y el servicio de usuario.
const LOCK_PATH: &str = "/tmp/kinectd-firmware-autoload.lock";

fn log(msg: impl AsRef<str>) {
    eprintln!("kinectd-firmware-autoload: {}", msg.as_ref());
}

/// Lock exclusivo con flock(2) para no subir el firmware dos veces a la vez
/// (udev y systemd pueden dispararse casi simultáneamente).
struct Lock(File);

fn acquire_lock() -> Option<Lock> {
    // flock(2) funciona también sobre un fd de solo lectura; así cualquier
    // usuario puede compartir el lock aunque lo haya creado root.
    // Root crea el archivo con 0666; los demás pueden abrirlo en solo lectura
    // porque flock(2) funciona sobre cualquier fd, sin necesidad de escritura.
    let file = OpenOptions::new()
        .create(true)
        .write(true)
        .open(LOCK_PATH)
        .or_else(|_| OpenOptions::new().read(true).open(LOCK_PATH))
        .ok()?;
    if unsafe { libc::geteuid() } == 0 {
        unsafe { libc::chmod(LOCK_PATH.as_ptr() as *const _, 0o666) };
    }
    let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if rc == 0 {
        Some(Lock(file))
    } else {
        None
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        // No desligamos el archivo: otro proceso puede estar esperando sobre
        // el mismo inode; solo liberamos el lock.
        unsafe { libc::flock(self.0.as_raw_fd(), libc::LOCK_UN) };
    }
}

fn main() {
    let _lock = match acquire_lock() {
        Some(lock) => lock,
        None => {
            log("otra instancia ya está cargando el firmware; salgo");
            return;
        }
    };

    let image = match ensure_firmware_cached(|_| {}) {
        Ok(image) => image,
        Err(err) => {
            log(format!("{err} (no se descarga nada en modo automático)"));
            std::process::exit(1);
        }
    };

    if runtime_present() {
        log("Kinect ya tiene firmware (02bb); nada que hacer");
        return;
    }
    if !bootloader_present() {
        log("Kinect no conectado (ni 02ad ni 02bb)");
        return;
    }

    log(format!(
        "bootloader 02ad detectado; subiendo UAC cacheado desde {}",
        image.path.display()
    ));
    let mut last_err = String::new();
    for attempt in 1..=3 {
        if runtime_present() {
            log("Kinect pasó a 02bb");
            return;
        }
        if !bootloader_present() {
            thread::sleep(Duration::from_millis(500));
            continue;
        }
        log(format!("intento {attempt}/3"));
        match upload(&image, |event| {
            if matches!(event, UploadEvent::WaitingRuntime) {
                log("UAC enviado; esperando 02bb…");
            }
        }) {
            Ok(()) => {
                log("OK: Kinect en 02bb (UAC activo)");
                return;
            }
            Err(err) => {
                log(format!("intento {attempt} falló: {err}"));
                last_err = err;
                thread::sleep(Duration::from_millis(800));
            }
        }
    }
    log(format!("no se pudo subir el UAC tras 3 intentos: {last_err}"));
    std::process::exit(1);
}
