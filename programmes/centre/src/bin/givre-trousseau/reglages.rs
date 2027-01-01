//! Quand le trousseau se verrouille tout seul. Rien de secret ici.

use crate::moteur::dossier;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Attente {
    /// Avec la session : écran verrouillé, veille, fin de session.
    #[default]
    Session,
    QuinzeMinutes,
    UneHeure,
}

impl Attente {
    pub const TOUTES: [Self; 3] = [Self::Session, Self::QuinzeMinutes, Self::UneHeure];

    pub fn nom(self) -> &'static str {
        match self {
            Self::Session => "Avec ta session",
            Self::QuinzeMinutes => "Après 15 min",
            Self::UneHeure => "Après 1 heure",
        }
    }

    pub fn duree(self) -> Option<Duration> {
        match self {
            Self::Session => None,
            Self::QuinzeMinutes => Some(Duration::from_secs(900)),
            Self::UneHeure => Some(Duration::from_secs(3600)),
        }
    }
}

fn fichier() -> PathBuf {
    dossier("XDG_CONFIG_HOME", ".config").join("givre/trousseau-verrou")
}

pub fn attente() -> Attente {
    match std::fs::read_to_string(fichier()).unwrap_or_default().trim() {
        "15" => Attente::QuinzeMinutes,
        "60" => Attente::UneHeure,
        _ => Attente::Session,
    }
}

pub fn garde(a: Attente) {
    let f = fichier();
    let _ = f.parent().map(std::fs::create_dir_all);
    let _ = std::fs::write(f, a.duree().map_or("session".into(), |d| (d.as_secs() / 60).to_string()));
}
