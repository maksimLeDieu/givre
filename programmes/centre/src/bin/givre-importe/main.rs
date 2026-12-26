//! Importer depuis Windows : copie les fichiers d'un Windows (autre disque, clé USB, dossier partagé)
//! dans les dossiers de Givre.

mod fenetre;
mod moteur;
#[path = "../../quitter.rs"]
mod quitter;

use moteur::{Dossier, taille};
use serde_json::json;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;

const AIDE: &str = "Importer depuis Windows : copie tes fichiers Windows dans Givre.

Utilisation : givre-importe [--depuis DOSSIER]... [--json | --copie [NOM]...]

  (rien)             ouvre la fenêtre
  --json             dit ce qui a été trouvé, sans rien copier
  --copie [NOM]...   copie ces dossiers, ou tous : bureau, documents, images, videos,
                     musique, telechargements, minecraft, favoris
  --depuis DOSSIER   cherche aussi dans ce dossier";

fn main() -> ExitCode {
    let mut ajoutes = Vec::new();
    let mut arguments = std::env::args().skip(1);
    while let Some(a) = arguments.next() {
        match a.as_str() {
            "--depuis" => ajoutes.extend(arguments.next().map(PathBuf::from)),
            "--json" => return dit_en_json(&ajoutes),
            "--copie" => return copie(&ajoutes, &arguments.collect::<Vec<_>>()),
            "--version" | "-V" => {
                println!("givre-importe {}", env!("CARGO_PKG_VERSION"));
                return ExitCode::SUCCESS;
            }
            "--help" | "-h" => {
                println!("{AIDE}");
                return ExitCode::SUCCESS;
            }
            _ => {
                eprintln!("Option inconnue : {a}\n\n{AIDE}");
                return ExitCode::from(2);
            }
        }
    }
    if let Err(e) = fenetre::ouvre(ajoutes) {
        eprintln!("La fenêtre n'a pas pu s'ouvrir : {e}");
        return ExitCode::from(2);
    }
    quitter::quitter(0)
}

fn dit_en_json(ajoutes: &[PathBuf]) -> ExitCode {
    let personnes: Vec<_> = moteur::personnes(ajoutes)
        .into_iter()
        .map(|mut p| {
            p.dossiers.iter_mut().for_each(Dossier::mesure);
            let dossiers: Vec<_> = p
                .dossiers
                .iter()
                .map(|d| {
                    json!({"id": d.id, "nom": d.nom, "fichiers": d.fichiers, "octets": d.octets,
                           "en_ligne": d.en_ligne, "vers": d.vers.to_string_lossy()})
                })
                .collect();
            json!({"nom": p.nom, "racine": p.racine.to_string_lossy(), "dossiers": dossiers})
        })
        .collect();
    let disques: Vec<_> = moteur::disques()
        .into_iter()
        .map(|d| {
            json!({"chemin": d.chemin, "nom": d.nom, "octets": d.octets, "ouvert": d.monte, "protege": d.protege})
        })
        .collect();
    println!("{}", json!({"personnes": personnes, "disques": disques}));
    ExitCode::SUCCESS
}

fn copie(ajoutes: &[PathBuf], choix: &[String]) -> ExitCode {
    let mut dossiers: Vec<_> = moteur::personnes(ajoutes)
        .into_iter()
        .flat_map(|p| p.dossiers)
        .filter(|d| choix.is_empty() || choix.iter().any(|c| c == d.id))
        .collect();
    if dossiers.is_empty() {
        eprintln!("Erreur : je n'ai pas trouvé de fichiers Windows.");
        return ExitCode::FAILURE;
    }
    let mut dernier = None;
    let (bilan, raison) = moteur::copie(&mut dossiers, &AtomicBool::new(false), &mut |s| {
        let part = (100 * s.fait).checked_div(s.total).unwrap_or(0).min(99);
        if dernier.replace(part) != Some(part) {
            let (fait, total) = (taille(s.fait), taille(s.total));
            println!("%% {part} {} : {fait} sur {total}", s.dossier);
        }
    });
    for ligne in bilan.phrases() {
        println!("{ligne}");
    }
    if let Some(raison) = raison {
        eprintln!("Erreur : {raison}");
        return ExitCode::FAILURE;
    }
    println!("%% 100 Terminé");
    ExitCode::SUCCESS
}
