//! Preview local para la GUI.
//!
//! La GUI **no** abre `/dev/video10`: v4l2loopback sólo permite un lector
//! que haga streaming a la vez, y si la GUI lo ocupa, Discord/Chrome/Firefox
//! no pueden usar la cámara virtual. El daemon les manda los mismos frames
//! YUYV por este socket 0600 y deja el loopback libre para las apps.

use std::io::Write;
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

type Frame = Arc<[u8]>;

#[derive(Clone)]
pub struct PreviewHub {
    clients: Arc<Mutex<Vec<SyncSender<Frame>>>>,
}

impl PreviewHub {
    pub fn spawn() -> Result<Self, String> {
        let path = preview_path()?;
        let dir = path.parent().ok_or("ruta de preview inválida")?;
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
        eprintln!("kinectd: preview en {}", path.display());

        let clients: Arc<Mutex<Vec<SyncSender<Frame>>>> = Arc::new(Mutex::new(Vec::new()));
        let accept_clients = clients.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = match stream {
                    Ok(stream) => stream,
                    Err(_) => continue,
                };
                let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                let (tx, rx) = mpsc::sync_channel::<Frame>(2);
                if let Ok(mut guard) = accept_clients.lock() {
                    guard.push(tx);
                }
                thread::spawn(move || {
                    for frame in rx {
                        if stream.write_all(&frame).is_err() {
                            break;
                        }
                    }
                });
            }
        });

        Ok(Self { clients })
    }

    /// Envía un frame YUYV a las GUIs conectadas. Si no hay ninguna, no
    /// copia nada. Si una GUI está lenta se saltea el frame en vez de
    /// bloquear la cámara.
    pub fn send(&self, frame: &[u8]) {
        let mut clients = match self.clients.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        if clients.is_empty() {
            return;
        }
        let frame: Frame = Arc::from(frame);
        clients.retain(|tx| match tx.try_send(frame.clone()) {
            Ok(()) | Err(TrySendError::Full(_)) => true,
            Err(TrySendError::Disconnected(_)) => false,
        });
    }
}

fn preview_path() -> Result<PathBuf, String> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")
        .ok_or_else(|| "XDG_RUNTIME_DIR no está definido".to_owned())?;
    Ok(PathBuf::from(runtime).join("kinectd/preview.sock"))
}
