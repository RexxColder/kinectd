//! Validación y carga manual del firmware UAC.
//!
//! Uso:
//!   cargo run -p kinectd-firmware --bin firmware-spike -- status
//!   cargo run -p kinectd-firmware --bin firmware-spike -- validate [ruta]
//!   cargo run -p kinectd-firmware --bin firmware-spike -- upload [ruta]

use std::path::PathBuf;

use kinectd_firmware::{ensure_firmware_forced, install_from_installer, load, load_default, upload};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [cmd] if cmd == "status" => {
            println!(
                "bootloader={} runtime={}",
                kinectd_firmware::bootloader_present(),
                kinectd_firmware::runtime_present()
            );
        }
        [cmd] if cmd == "validate" => {
            let image = load_default()?;
            print_image(&image);
        }
        [cmd, path] if cmd == "validate" => {
            let image = load(&PathBuf::from(path))?;
            print_image(&image);
        }
        [cmd] if cmd == "download-test" => {
            let image = ensure_firmware_forced(|event| println!("{event:?}"))?;
            print_image(&image);
        }
        [cmd, path] if cmd == "extract" => {
            let image = install_from_installer(&PathBuf::from(path), |event| {
                println!("{event:?}");
            })?;
            print_image(&image);
        }
        [cmd] if cmd == "upload" => {
            let image = load_default()?;
            print_image(&image);
            upload(&image, |event| println!("{event:?}"))?;
        }
        [cmd, path] if cmd == "upload" => {
            let image = load(&PathBuf::from(path))?;
            print_image(&image);
            upload(&image, |event| println!("{event:?}"))?;
        }
        _ => {
            eprintln!("uso: firmware-spike status | validate [ruta] | upload [ruta]");
        }
    }
    Ok(())
}

fn print_image(image: &kinectd_firmware::FirmwareImage) {
    println!(
        "{}: {} bytes, versión {:?}, base {:#x}, entry {:#x}, sha256 {}",
        image.path.display(),
        image.data.len(),
        image.header.version(),
        image.header.base,
        image.header.entry,
        image.sha256
    );
}
