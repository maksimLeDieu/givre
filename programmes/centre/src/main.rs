//! Centre Givre : l'état du PC et les logiciels, en un clic.

mod app;
mod commande;
mod grille;
mod modele;
mod quitter;
mod vues;

use app::{Demarrage, Page};
use cosmic::app::Settings;
use cosmic::iced::{Limits, Size};

const AIDE: &str = "Centre Givre : l'état du PC et les logiciels, en un clic.

Utilisation : centre-givre [--page NOM] [--bienvenue]

  --page NOM    ouvre une page : accueil, pilotes, jeux, bureautique,
                developpement, ia, internet, outils, performances, maj, apropos
  --bienvenue   ouvre la page de bienvenue
  --version     affiche la version";

fn main() -> cosmic::iced::Result {
    let mut page = None;
    let mut arguments = std::env::args().skip(1);
    while let Some(a) = arguments.next() {
        let nom = match a.as_str() {
            "--bienvenue" => {
                page = Some(Page::Bienvenue);
                continue;
            }
            "--version" | "-V" => {
                println!("centre-givre {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            "--help" | "-h" => {
                println!("{AIDE}");
                return Ok(());
            }
            "--page" => arguments.next().unwrap_or_default(),
            autre => match autre.strip_prefix("--page=") {
                Some(nom) => nom.to_owned(),
                None => {
                    eprintln!("Option inconnue : {autre}\n\n{AIDE}");
                    continue;
                }
            },
        };
        match nom.parse() {
            Ok(p) => page = Some(p),
            Err(()) => eprintln!("Page inconnue : {nom}\n\n{AIDE}"),
        }
    }

    let reglages = Settings::default()
        .size(Size::new(1040., 720.))
        .size_limits(Limits::NONE.min_width(360.).min_height(300.))
        // La fermeture passe par l'application : jamais au milieu d'une installation.
        .exit_on_close(false);
    // Une seule fenêtre : la relancer ramène celle qui est ouverte, sur la page demandée.
    cosmic::app::run_single_instance::<app::Centre>(reglages, Demarrage { page })?;
    quitter::quitter(0)
}
