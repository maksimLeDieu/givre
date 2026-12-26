//! Les widgets du bureau de Givre : des cartes de verre posées sous les fenêtres.

mod app;
mod dessins;
mod images;
mod meteo;
mod modele;
mod musique;
mod systeme;
mod toile;
mod vues;

use app::{Demande, Demarrage};
use cosmic::app::Settings;
use std::io::{ErrorKind, Read};
use std::os::unix::net::UnixStream;
use std::path::Path;

const AIDE: &str = "Les widgets du bureau de Givre.

Utilisation : givre-widgets [--galerie [ÉCRAN]]

  --galerie     ouvre la galerie, pour ajouter des widgets
  --version     affiche la version

Un seul programme tourne à la fois : le relancer s'adresse à celui qui est ouvert.";

/// Les widgets vivent et meurent avec le bureau. Sa fin se voit sur une liaison à nous :
/// à ce moment-là, les bibliothèques d'affichage plantent en rangeant leurs affaires.
/// 75 : « réessaie plus tard ». Le service relance donc les widgets si le bureau revient.
fn suivre_le_bureau() {
    let Some(nom) = std::env::var_os("WAYLAND_DISPLAY") else {
        return;
    };
    let dossier = std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_default();
    let Ok(mut bureau) = UnixStream::connect(Path::new(&dossier).join(nom)) else {
        eprintln!("givre-widgets : le bureau n'est pas là");
        std::process::exit(75);
    };
    std::thread::spawn(move || {
        loop {
            match bureau.read(&mut [0; 64]) {
                Ok(1..) => {}
                Err(erreur) if erreur.kind() == ErrorKind::Interrupted => {}
                _ => unsafe { libc::_exit(75) },
            }
        }
    });
}

fn main() -> cosmic::iced::Result {
    let mut arguments = std::env::args().skip(1);
    let demande = match arguments.next().as_deref() {
        None => None,
        Some("--galerie") => Some(Demande::Galerie(arguments.next().unwrap_or_default())),
        Some("--version" | "-V") => {
            println!("givre-widgets {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Some(autre) => {
            let aide = matches!(autre, "--help" | "-h");
            if !aide {
                eprintln!("Option inconnue : {autre}\n");
            }
            println!("{AIDE}");
            std::process::exit(if aide { 0 } else { 2 });
        }
    };
    suivre_le_bureau();
    let reglages = Settings::default()
        .no_main_window(true)
        .client_decorations(false)
        .exit_on_close(false);
    cosmic::app::run_single_instance::<app::Widgets>(reglages, Demarrage { demande })?;
    // Le ménage des bibliothèques C plante parfois à la sortie : le noyau rend tout de toute façon.
    unsafe { libc::_exit(0) }
}
