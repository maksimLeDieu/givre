//! Met les fichiers eux-mêmes dans le presse-papiers : Ctrl+V les donne à Discord comme à Fichiers.
//!
//! Sous Wayland, c'est le programme qui a copié qui répond quand on colle. Un petit processus à part reste donc là,
//! sans fenêtre, jusqu'à la copie suivante. Il donne les mêmes formats que Fichiers.

use cosmic::cctk::wayland_client::globals::{GlobalListContents, registry_queue_init};
use cosmic::cctk::wayland_client::protocol::{wl_registry::WlRegistry, wl_seat::WlSeat};
use cosmic::cctk::wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop, event_created_child};
use cosmic::cctk::wayland_protocols::ext::data_control::v1::client::{
    ext_data_control_device_v1::{self, ExtDataControlDeviceV1},
    ext_data_control_manager_v1::ExtDataControlManagerV1,
    ext_data_control_offer_v1::ExtDataControlOfferV1,
    ext_data_control_source_v1::{self, ExtDataControlSourceV1},
};
use std::fs::File;
use std::io::{Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};

const FICHIERS: &str = "x-special/gnome-copied-files";
const ADRESSES: &str = "text/uri-list";
const TEXTES: [&str; 3] = ["text/plain;charset=utf-8", "text/plain", "UTF8_STRING"];

/// « file:///home/moi/%C3%A9t%C3%A9.mp4 »
fn adresse(p: &std::path::Path) -> String {
    let mut a = String::from("file://");
    for &o in p.as_os_str().as_bytes() {
        if o.is_ascii_alphanumeric() || b"/-._~".contains(&o) {
            a.push(char::from(o));
        } else {
            a.push_str(&format!("%{o:02X}"));
        }
    }
    a
}

fn contenu(fichiers: &[PathBuf], genre: &str) -> Vec<u8> {
    let a: Vec<_> = fichiers.iter().map(|f| adresse(f)).collect();
    match genre {
        FICHIERS => format!("copy\n{}", a.join("\n")).into_bytes(),
        ADRESSES => a.iter().map(|a| format!("{a}\r\n")).collect::<String>().into_bytes(),
        _ => fichiers.iter().map(|f| f.to_string_lossy()).collect::<Vec<_>>().join("\n").into_bytes(),
    }
}

/// Depuis la fenêtre. Vrai quand les fichiers sont vraiment dans le presse-papiers.
pub fn copie(fichiers: &[PathBuf]) -> bool {
    let garde = std::env::current_exe().and_then(|moi| {
        let mut e = Command::new(moi).arg("--garde-copie").args(fichiers).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
        let mut mot = [0; 2];
        let lu = e.stdout.take().map(|mut s| s.read_exact(&mut mot));
        Ok(matches!(lu, Some(Ok(()))) && &mot == b"ok")
    });
    if garde.unwrap_or(false) {
        return true;
    }
    // un seul format, mais c'est celui que tout le monde lit
    let e = Command::new("wl-copy").args(["--type", ADRESSES]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    e.is_ok_and(|mut e| {
        let ecrit = e.stdin.take().is_some_and(|mut s| s.write_all(&contenu(fichiers, ADRESSES)).is_ok());
        ecrit && e.wait().is_ok_and(|s| s.success())
    })
}

struct Garde {
    fichiers: Vec<PathBuf>,
    fini: bool,
}

impl Dispatch<ExtDataControlSourceV1, ()> for Garde {
    fn event(g: &mut Self, _: &ExtDataControlSourceV1, e: ext_data_control_source_v1::Event, (): &(), _: &Connection, _: &QueueHandle<Self>) {
        match e {
            ext_data_control_source_v1::Event::Send { mime_type, fd } => {
                let _ = File::from(fd).write_all(&contenu(&g.fichiers, &mime_type));
            }
            // autre chose a été copié
            ext_data_control_source_v1::Event::Cancelled => g.fini = true,
            _ => {}
        }
    }
}

impl Dispatch<ExtDataControlDeviceV1, ()> for Garde {
    fn event(g: &mut Self, _: &ExtDataControlDeviceV1, e: ext_data_control_device_v1::Event, (): &(), _: &Connection, _: &QueueHandle<Self>) {
        match e {
            ext_data_control_device_v1::Event::DataOffer { id } => id.destroy(),
            ext_data_control_device_v1::Event::Finished => g.fini = true,
            _ => {}
        }
    }
    event_created_child!(Garde, ExtDataControlDeviceV1, [ext_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (ExtDataControlOfferV1, ())]);
}

impl Dispatch<WlRegistry, GlobalListContents> for Garde {
    fn event(_: &mut Self, _: &WlRegistry, _: <WlRegistry as cosmic::cctk::wayland_client::Proxy>::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}
delegate_noop!(Garde: ignore WlSeat);
delegate_noop!(Garde: ignore ExtDataControlManagerV1);
delegate_noop!(Garde: ignore ExtDataControlOfferV1);

/// Le petit processus. Il dit « ok » une fois en place, et ne rend la main qu'à la copie suivante.
pub fn garde(fichiers: Vec<PathBuf>) -> Result<(), Box<dyn std::error::Error>> {
    // la fenêtre peut se fermer sans nous emporter
    unsafe { libc::setsid() };
    let c = Connection::connect_to_env()?;
    let (globaux, mut file) = registry_queue_init::<Garde>(&c)?;
    let q = file.handle();
    let siege: WlSeat = globaux.bind(&q, 1..=1, ())?;
    let chef: ExtDataControlManagerV1 = globaux.bind(&q, 1..=1, ())?;
    let source = chef.create_data_source(&q, ());
    for genre in [ADRESSES, FICHIERS].into_iter().chain(TEXTES) {
        source.offer(genre.into());
    }
    chef.get_data_device(&siege, &q, ()).set_selection(Some(&source));
    let mut g = Garde { fichiers, fini: false };
    file.roundtrip(&mut g)?;
    println!("ok");
    // la fenêtre ne lit plus : ne pas rester accroché à elle
    unsafe { libc::close(1) };
    while !g.fini {
        file.blocking_dispatch(&mut g)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_du_presse_papiers() {
        let f = [PathBuf::from("/home/moi/l'été 100%.mp4"), PathBuf::from("/b.jpg")];
        assert_eq!(contenu(&f, ADRESSES), b"file:///home/moi/l%27%C3%A9t%C3%A9%20100%25.mp4\r\nfile:///b.jpg\r\n");
        assert_eq!(contenu(&f, FICHIERS), b"copy\nfile:///home/moi/l%27%C3%A9t%C3%A9%20100%25.mp4\nfile:///b.jpg");
        assert_eq!(contenu(&f, "text/plain"), "/home/moi/l'été 100%.mp4\n/b.jpg".as_bytes());
    }
}
