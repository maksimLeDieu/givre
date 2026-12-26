//! Filmer l'écran : tout l'écran, une fenêtre ou une zone, avec le son du PC et la voix, aussi longtemps qu'on veut.
//!
//! `givre-film` ouvre la petite carte de choix, puis reste le temps du film. Relancé, il commence le film qu'on prépare,
//! ou arrête celui qui tourne : le même raccourci fait tout.

mod barre;
mod fenetre;
mod film;
mod image;
mod moteur;
#[path = "../../quitter.rs"]
mod quitter;
mod vues;

use film::{duree, taille};
use quitter::quitter;
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};
use std::time::Duration;

const AIDE: &str = "Filmer l'écran de Givre, avec le son, sans limite de temps.

Utilisation : givre-film [--micro]

  (rien)       ouvre la carte de choix. Relancé : commence le film, puis l'arrête
  --micro      ouvre la carte avec le micro allumé
  --pause      met le film en pause, ou le reprend
  --arrete     arrête le film et le garde
  --etat       dit ce qui se passe";

fn prise() -> std::path::PathBuf {
    film::session().join("givre-film.prise")
}

/// Parle au programme déjà ouvert. Rien : il n'y en a pas.
fn demande(mot: &str) -> Option<String> {
    let mut s = UnixStream::connect(prise()).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(3))).ok()?;
    s.write_all(mot.as_bytes()).ok()?;
    s.shutdown(std::net::Shutdown::Write).ok()?;
    let mut r = String::new();
    s.read_to_string(&mut r).ok()?;
    Some(r)
}

fn main() -> ExitCode {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let mot = a.first().map(String::as_str);
    match mot {
        None | Some("--micro") => {}
        Some("--moteur") => return moteur(&a[1..]),
        Some("--fini") if a.len() == 3 => return fini(Path::new(&a[2]), &a[1]),
        Some("--pause" | "--arrete" | "--etat") => {
            match demande(mot.unwrap_or_default().trim_start_matches('-')) {
                Some(r) => println!("{r}"),
                None => println!("Aucun film en cours"),
            }
            return ExitCode::SUCCESS;
        }
        Some("--version" | "-V") => {
            println!("givre-film {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Some(m) => {
            let aide = matches!(m, "--help" | "-h");
            if !aide {
                eprintln!("Option inconnue : {m}\n");
            }
            println!("{AIDE}");
            return ExitCode::from(if aide { 0 } else { 2 });
        }
    }
    if demande("bascule").is_some() {
        return ExitCode::SUCCESS;
    }
    let _ = std::fs::remove_file(prise());
    let ecoute = match UnixListener::bind(prise()) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("Je ne peux pas écouter les raccourcis : {e}");
            return ExitCode::FAILURE;
        }
    };
    let r = fenetre::ouvre(ecoute, mot.is_some());
    let _ = std::fs::remove_file(prise());
    if let Err(e) = r {
        eprintln!("La fenêtre n'a pas pu s'ouvrir : {e}");
        return ExitCode::FAILURE;
    }
    quitter(0)
}

fn moteur(a: &[String]) -> ExitCode {
    let source = match a.first().and_then(|m| m.split_once('=')) {
        Some(("ecran", n)) => image::Source::Ecran(n.into()),
        Some(("fenetre", n)) => image::Source::Fenetre(n.into()),
        _ => return ExitCode::from(2),
    };
    let zone = a.iter().position(|m| m == "--zone").and_then(|i| moteur::Zone::lis(a.get(i + 1)?));
    let a_dit = |m: &str| a.iter().any(|x| x == m);
    let Some(vers) = a.last().filter(|v| v.starts_with('/')) else { return ExitCode::from(2) };
    match moteur::filme(&moteur::Demande { source, zone, son: a_dit("--son"), micro: a_dit("--micro"), vers: vers.into() }) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

/// Une carte à l'écran, montrée même avec « Ne pas déranger » : la personne vient de le demander.
fn carte(titre: &str, texte: &str, plus: &[String]) -> Command {
    let mut c = Command::new("timeout");
    // une heure au plus : pas de bouton mort sous la cloche
    c.args(["1h", "notify-send", "-c", "x-givre.direct", "-a", "Filmer l'écran", "-i", "media-record"]).args(plus).args(["--", titre, texte]).stdin(Stdio::null());
    c
}

pub fn previens(titre: &str, texte: &str) {
    let _ = carte(titre, texte, &[]).status();
}

/// La carte de la fin : elle vit à part, le programme qui filmait est déjà parti.
fn fini(f: &Path, raison: &str) -> ExitCode {
    let nom = f.file_stem().unwrap_or_default().to_string_lossy();
    let long = Command::new("ffprobe").args(["-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0"]).arg(f).output().ok();
    let long = long.and_then(|r| String::from_utf8_lossy(&r.stdout).trim().parse::<f64>().ok()).filter(|d| *d > 0.);
    let poids = std::fs::metadata(f).map_or(0, |m| m.len());
    let Some(long) = long else {
        previens("Le film ne se lit pas", "Il est dans Vidéos, Enregistrements. Détails : ~/.local/state/givre/enregistre.log");
        return ExitCode::FAILURE;
    };
    let vue = film::session().join(format!("givre-film.{}.jpg", std::process::id()));
    let milieu = format!("{:.1}", long / 2.);
    let _ = Command::new("ffmpeg").args(["-v", "error", "-y", "-ss", &milieu, "-i"]).arg(f).args(["-frames:v", "1", "-vf", "scale=480:-2"]).arg(&vue).stdin(Stdio::null()).status();
    let titre = match raison {
        "plein" => "Disque presque plein : film arrêté et gardé",
        "coupe" => "Le film s'est arrêté tout seul",
        _ => "Ton film est prêt",
    };
    let mut texte = format!("{nom}\n{}, {}", duree(Duration::from_secs_f64(long)), taille(poids));
    if raison == "coupe" {
        texte.push_str(". Tout ce qui était filmé est gardé.");
    }
    let mut plus: Vec<String> = ["-A", "voir=Regarder", "-A", "lieu=Ouvrir le dossier", "-A", "reduire=Réduire ou convertir"].map(String::from).into();
    if vue.exists() {
        plus.extend(["-h".into(), format!("string:image-path:file://{}", vue.display())]);
    }
    let choix = carte(titre, &texte, &plus).output().map(|r| String::from_utf8_lossy(&r.stdout).trim().to_owned()).unwrap_or_default();
    let _ = std::fs::remove_file(vue);
    let (programme, sur) = match choix.as_str() {
        "voir" => ("xdg-open", f),
        "lieu" => ("xdg-open", f.parent().unwrap_or(f)),
        "reduire" => ("givre-convertir", f),
        _ => return ExitCode::SUCCESS,
    };
    if !f.exists() {
        previens("Ce film n'est plus là", "Il a été déplacé ou supprimé.");
        return ExitCode::SUCCESS;
    }
    let _ = Command::new(programme).arg(sur).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    ExitCode::SUCCESS
}
