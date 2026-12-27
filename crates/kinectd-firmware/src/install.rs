//! Descarga del KinectRuntime oficial y extracción del UACFirmware.
//!
//! Flujo:
//! 1. Si ya hay un UAC válido en las rutas estándar, se usa.
//! 2. Si no, se baja KinectRuntime-v1.8-Setup.exe, se verifica su SHA-256.
//! 3. Se extrae `UACFirmware` con `cabextract` + `7z`.
//! 4. Se valida el UAC y se cachea en `~/.local/share/kinectd/firmware/`.
//! 5. El instalador queda en `~/.cache/kinectd/` para reutilizarlo; los
//!    temporales de extracción se limpian solos.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::os::unix::fs::PermissionsExt;
use std::process::Command;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use crate::{load, load_default, validate_for_1473, FirmwareImage};

pub const INSTALLER_URL: &str =
    "https://download.microsoft.com/download/e/c/5/ec50686b-82f4-4dbf-a922-980183b214e6/KinectRuntime-v1.8-Setup.exe";
pub const INSTALLER_SHA256: &str =
    "f4d4143fb0f0a8d276889c077bfc8af42bfe99c128cadab5e316bf015a9858e9";
pub const INSTALLER_SIZE: u64 = 116_273_144;
pub const UAC_NAME: &str = "UAC-1.2.709.0.bin";

#[derive(Debug, Clone)]
pub enum InstallEvent {
    Downloading { received: u64, total: u64 },
    VerifyingInstaller,
    Extracting,
    VerifyingFirmware,
    Done,
}

pub fn ensure_firmware<F>(mut progress: F) -> Result<FirmwareImage, String>
where
    F: FnMut(InstallEvent),
{
    if let Ok(image) = load_default() {
        progress(InstallEvent::Done);
        return Ok(image);
    }
    ensure_firmware_forced(progress)
}

/// Fuerza la descarga y extracción aunque ya exista un UAC en las rutas
/// estándar. Pensado para tests y para “recargar firmware”.
pub fn ensure_firmware_forced<F>(mut progress: F) -> Result<FirmwareImage, String>
where
    F: FnMut(InstallEvent),
{
    let cache = cache_dir()?;
    fs::create_dir_all(&cache)
        .map_err(|e| format!("No pude crear {}: {e}", cache.display()))?;
    let installer = cache.join("KinectRuntime-v1.8-Setup.exe");

    let valid_installer = installer.is_file()
        && file_sha256(&installer)
            .map(|h| h == INSTALLER_SHA256)
            .unwrap_or(false);
    if !valid_installer {
        if installer.exists() {
            let _ = fs::remove_file(&installer);
        }
        download(&installer, &mut progress)?;
    }

    progress(InstallEvent::VerifyingInstaller);
    let hash = file_sha256(&installer)?;
    if hash != INSTALLER_SHA256 {
        let _ = fs::remove_file(&installer);
        return Err(format!(
            "SHA-256 del instalador no coincide: {hash} (esperado {INSTALLER_SHA256})"
        ));
    }

    progress(InstallEvent::Extracting);
    let tmp = tempfile::Builder::new()
        .prefix("kinectd-fw-")
        .tempdir_in(&cache)
        .map_err(|e| format!("No pude crear temporal: {e}"))?;
    extract_uac(&installer, tmp.path())?;

    let extracted = find_uac(tmp.path())?;
    let image = load(&extracted)?;
    progress(InstallEvent::VerifyingFirmware);
    validate_for_1473(&image)?;

    let dest_dir = firmware_dir()?;
    fs::create_dir_all(&dest_dir)
        .map_err(|e| format!("No pude crear {}: {e}", dest_dir.display()))?;
    let dest = dest_dir.join(UAC_NAME);
    if dest.exists() {
        let _ = fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o600));
        let _ = fs::remove_file(&dest);
    }
    fs::copy(&extracted, &dest)
        .map_err(|e| format!("No pude cachear el firmware en {}: {e}", dest.display()))?;
    let _ = fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o600));

    // El instalador queda en cache para no volver a bajarlo; el UAC es el
    // archivo que se reutiliza en cada init.
    progress(InstallEvent::Done);
    load(&dest)
}


/// Extrae y cachea el UAC desde un instalador local, sin borrar el archivo
/// del usuario. Útil para probar o para usuarios offline.
pub fn install_from_installer<F>(installer: &Path, mut progress: F) -> Result<FirmwareImage, String>
where
    F: FnMut(InstallEvent),
{
    progress(InstallEvent::VerifyingInstaller);
    let hash = file_sha256(installer)?;
    if hash != INSTALLER_SHA256 {
        return Err(format!(
            "SHA-256 del instalador no coincide: {hash} (esperado {INSTALLER_SHA256})"
        ));
    }
    let cache = cache_dir()?;
    fs::create_dir_all(&cache).map_err(|e| format!("No pude crear {}: {e}", cache.display()))?;
    let tmp = tempfile::Builder::new()
        .prefix("kinectd-fw-")
        .tempdir_in(&cache)
        .map_err(|e| format!("No pude crear temporal: {e}"))?;
    progress(InstallEvent::Extracting);
    extract_uac(installer, tmp.path())?;
    let extracted = find_uac(tmp.path())?;
    let image = load(&extracted)?;
    progress(InstallEvent::VerifyingFirmware);
    validate_for_1473(&image)?;
    let dest_dir = firmware_dir()?;
    fs::create_dir_all(&dest_dir)
        .map_err(|e| format!("No pude crear {}: {e}", dest_dir.display()))?;
    let dest = dest_dir.join(UAC_NAME);
    if dest.exists() {
        let _ = fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o600));
        let _ = fs::remove_file(&dest);
    }
    fs::copy(&extracted, &dest)
        .map_err(|e| format!("No pude cachear el firmware en {}: {e}", dest.display()))?;
    let _ = fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o600));
    progress(InstallEvent::Done);
    load(&dest)
}

/// Valida un UAC elegido por el usuario y lo cachea en la ruta estándar.
/// No modifica ni borra el archivo original.
pub fn cache_firmware(image: &FirmwareImage) -> Result<FirmwareImage, String> {
    validate_for_1473(image)?;
    let dest_dir = firmware_dir()?;
    fs::create_dir_all(&dest_dir)
        .map_err(|e| format!("No pude crear {}: {e}", dest_dir.display()))?;
    let dest = dest_dir.join(UAC_NAME);
    // Si el usuario eligió directamente el UAC ya cacheado, no lo borramos.
    let same_file = match (image.path.canonicalize(), dest.canonicalize()) {
        (Ok(selected), Ok(cached)) => selected == cached,
        _ => false,
    };
    if same_file {
        let _ = fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o600));
        return load(&dest);
    }
    if dest.exists() {
        let _ = fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o600));
        let _ = fs::remove_file(&dest);
    }
    fs::copy(&image.path, &dest)
        .map_err(|e| format!("No pude cachear el firmware en {}: {e}", dest.display()))?;
    let _ = fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o600));
    load(&dest)
}

fn download<F>(dest: &Path, progress: &mut F) -> Result<(), String>
where
    F: FnMut(InstallEvent),
{
    let part = dest.with_extension("part");
    let _ = fs::remove_file(&part);

    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(30))
        .timeout_read(Duration::from_secs(120))
        .build();
    let response = agent
        .get(&installer_url())
        .call()
        .map_err(|e| format!("No pude descargar KinectRuntime: {e}"))?;
    let total = response
        .header("Content-Length")
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(INSTALLER_SIZE);

    let mut reader = response.into_reader();
    let mut file = File::create(&part)
        .map_err(|e| format!("No pude crear {}: {e}", part.display()))?;
    let mut buffer = vec![0u8; 128 * 1024];
    let mut received = 0u64;
    let mut last_report = Instant::now();
    loop {
        let n = reader
            .read(&mut buffer)
            .map_err(|e| format!("Error leyendo descarga: {e}"))?;
        if n == 0 {
            break;
        }
        file.write_all(&buffer[..n])
            .map_err(|e| format!("Error escribiendo descarga: {e}"))?;
        received += n as u64;
        if last_report.elapsed() >= Duration::from_millis(200) {
            progress(InstallEvent::Downloading { received, total });
            last_report = Instant::now();
        }
    }
    file.flush().map_err(|e| format!("Error cerrando descarga: {e}"))?;
    drop(file);
    progress(InstallEvent::Downloading { received, total });

    if received != INSTALLER_SIZE {
        let _ = fs::remove_file(&part);
        return Err(format!(
            "Descarga incompleta: {received} bytes (esperado {INSTALLER_SIZE})"
        ));
    }
    fs::rename(&part, dest)
        .map_err(|e| format!("No pude mover la descarga: {e}"))?;
    Ok(())
}

fn extract_uac(installer: &Path, out: &Path) -> Result<(), String> {
    let status = Command::new("cabextract")
        .arg("-F")
        .arg("0")
        .arg("-F")
        .arg("a2")
        .arg("-d")
        .arg(out)
        .arg(installer)
        .status()
        .map_err(|e| format!("cabextract no está disponible: {e}. Instalá cabextract."))?;
    if !status.success() {
        return Err(format!("cabextract falló con {status}"));
    }

    let msi = out.join("a2");
    if !msi.is_file() {
        return Err("cabextract no produjo el MSI 'a2'".to_owned());
    }

    let status = Command::new("7z")
        .arg("e")
        .arg("-y")
        .arg(&msi)
        .arg(format!("-o{}", out.display()))
        .arg("UACFirmware")
        .status()
        .map_err(|e| format!("7z no está disponible: {e}. Instalá p7zip."))?;
    if !status.success() {
        return Err(format!("7z falló con {status}"));
    }
    Ok(())
}

fn find_uac(dir: &Path) -> Result<PathBuf, String> {
    let direct = dir.join("UACFirmware");
    if direct.is_file() {
        return Ok(direct);
    }
    for entry in fs::read_dir(dir).map_err(|e| format!("No pude listar {}: {e}", dir.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        if path.is_file() {
            if let Ok(meta) = path.metadata() {
                if meta.len() == crate::FW_SIZE as u64 {
                    return Ok(path);
                }
            }
        }
    }
    Err("No encontré el UACFirmware extraído".to_owned())
}

fn file_sha256(path: &Path) -> Result<String, String> {
    let mut file = File::open(path)
        .map_err(|e| format!("No pude abrir {}: {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut buffer)
            .map_err(|e| format!("Error leyendo {}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

fn installer_url() -> String {
    std::env::var("K4W_INSTALLER_URL").unwrap_or_else(|_| INSTALLER_URL.to_owned())
}

pub fn cache_dir() -> Result<PathBuf, String> {
    if let Some(dir) = std::env::var_os("XDG_CACHE_HOME") {
        return Ok(PathBuf::from(dir).join("kinectd"));
    }
    if let Some(home) = std::env::var_os("HOME") {
        return Ok(PathBuf::from(home).join(".cache/kinectd"));
    }
    Err("No pude determinar el cache XDG".to_owned())
}

fn firmware_dir() -> Result<PathBuf, String> {
    if let Some(dir) = std::env::var_os("XDG_DATA_HOME") {
        return Ok(PathBuf::from(dir).join("kinectd/firmware"));
    }
    if let Some(home) = std::env::var_os("HOME") {
        return Ok(PathBuf::from(home).join(".local/share/kinectd/firmware"));
    }
    Err("No pude determinar el directorio de datos XDG".to_owned())
}
