//! Protéger mes fichiers : la copie sur un autre disque, les versions d'avant, les fichiers effacés.

mod dates;
mod effaces;
mod fenetre;
mod moteur;
#[path = "../../quitter.rs"]
mod quitter;
mod vues;

use serde_json::json;
use std::ffi::{OsStr, OsString};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;

const AIDE: &str = "Protéger mes fichiers : une copie sur un autre disque, et ce que Givre garde sur ce PC.

Utilisation : givre-protege [copie | versions FICHIER | perdus]

  copie                 la copie sur un autre disque (sans rien dire de plus, c'est elle)
  versions FICHIER      les versions d'avant d'un fichier ou d'un dossier
  perdus                les fichiers effacés que Givre garde encore

Sans fenêtre :
  versions FICHIER --json          leur liste
  versions FICHIER --reprend N     pose la version N à côté du fichier
  perdus --json                    la liste des fichiers effacés
  perdus --remet FICHIER           remet ce fichier à sa place";

/// Ce que la fenêtre montre en premier.
#[derive(Clone, Debug)]
pub enum Ouverture {
    Copie,
    Versions(PathBuf),
    /// Plusieurs fichiers choisis d'un coup.
    Trop,
    Perdus,
}

fn main() -> ExitCode {
    let a: Vec<OsString> = std::env::args_os().skip(1).collect();
    let mots: Vec<&str> = a.iter().map(|m| m.to_str().unwrap_or_default()).collect();
    let quoi = match (mots.as_slice(), a.as_slice()) {
        (["--help" | "-h"], _) => {
            println!("{AIDE}");
            return ExitCode::SUCCESS;
        }
        (["--suit", quoi], _) => {
            moteur::attends_et_dis(quoi);
            return ExitCode::SUCCESS;
        }
        ([] | ["copie"], _) => Ouverture::Copie,
        (["perdus"], _) => Ouverture::Perdus,
        (["perdus", "--json"], _) => return dit(effaces().map(|l| liste_effaces(&l))),
        (["perdus", "--remet", place], _) => return dit(remet(place)),
        (["versions", _, "--json"], [_, f, _]) => return dit(versions(f).map(|(_, l)| liste_versions(&l))),
        (["versions", _, "--reprend", n], [_, f, ..]) => return dit(reprend(f, n)),
        (["versions", _], [_, f]) => match moteur::chemin(f) {
            Ok(p) => Ouverture::Versions(p),
            Err(_) => return ExitCode::FAILURE,
        },
        (["versions", _, _, ..], _) => Ouverture::Trop,
        _ => {
            eprintln!("{AIDE}");
            return ExitCode::from(2);
        }
    };
    if let Err(e) = fenetre::ouvre(quoi) {
        eprintln!("La fenêtre n'a pas pu s'ouvrir : {e}");
        return ExitCode::from(2);
    }
    quitter::quitter(0)
}

fn dit(r: Result<String, moteur::Souci>) -> ExitCode {
    match r {
        Ok(t) => println!("{t}"),
        Err(moteur::Souci::Annule) => return ExitCode::from(3),
        Err(moteur::Souci::Dit(t)) => {
            eprintln!("Erreur : {t}");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

fn effaces() -> Result<Vec<effaces::Efface>, moteur::Souci> {
    let etats = moteur::Histoire::ouvre()?.etats();
    let mut l = Vec::new();
    effaces::cherche(&moteur::chez(), &etats, &AtomicBool::new(false), &mut |e| l.push(e));
    Ok(l)
}

fn liste_effaces(l: &[effaces::Efface]) -> String {
    let l: Vec<_> = l.iter().map(|e| json!({"place": e.place, "date": e.date, "octets": e.octets, "fichiers": e.dossier})).collect();
    json!(l).to_string()
}

fn remet(place: &str) -> Result<String, moteur::Souci> {
    let l = effaces()?;
    let e = l.iter().find(|e| e.place.as_os_str() == place).ok_or_else(|| moteur::Souci::Dit("Givre ne garde pas ce fichier.".into()))?;
    moteur::remet(e).map(|p| p.to_string_lossy().into_owned())
}

fn versions(f: &OsStr) -> Result<(PathBuf, Vec<moteur::Version>), moteur::Souci> {
    let p = moteur::chemin(f).map_err(|_| moteur::Souci::Dit("Ce fichier n'existe pas.".into()))?;
    let l = moteur::Histoire::ouvre()?.versions(&p)?;
    Ok((p, l))
}

fn liste_versions(l: &[moteur::Version]) -> String {
    let l: Vec<_> = l.iter().map(|v| json!({"numero": v.numero, "date": v.date, "octets": v.octets, "garde": v.garde})).collect();
    json!(l).to_string()
}

fn reprend(f: &OsStr, n: &str) -> Result<String, moteur::Souci> {
    let (p, l) = versions(f)?;
    let v = l.iter().find(|v| v.numero.to_string() == n).ok_or_else(|| moteur::Souci::Dit("Cette version n'existe pas.".into()))?;
    moteur::reprend(v, &p).map(|p| p.to_string_lossy().into_owned())
}
