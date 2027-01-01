//! Trousseau : les mots de passe de la personne, chiffrés sur son PC et ouverts avec le mot de passe de sa session.

mod arbre;
mod cle;
mod code;
mod coffre;
mod fenetre;
mod hasards;
mod icones;
mod import;
mod moteur;
mod navigateur;
mod pam;
mod presse;
mod qr;
#[path = "../../quitter.rs"]
mod quitter;
mod reglages;
mod sites;
mod sodium;
mod veille;
mod vues;

use std::process::ExitCode;

const AIDE: &str = "Trousseau : tes mots de passe, chiffrés sur ton PC.

Utilisation : givre-trousseau [--bascule | --verrouille | --fond | --chemin]

  (rien)        ouvre la fenêtre
  --bascule     l'ouvre, ou la ferme si elle est déjà là (pour un raccourci)
  --verrouille  ferme le trousseau à clé
  --fond        attend Firefox sans rien montrer
  --chemin      dit où est le fichier du trousseau, ou rien s'il n'y en a pas";

fn quitte() -> ! {
    if let Ok(p) = navigateur::prise() {
        let _ = std::fs::remove_file(p);
    }
    quitter::quitter(0)
}

fn main() -> ExitCode {
    if std::env::args().nth(1).as_deref() == Some("--choisit") {
        return match fenetre::choisit_ici(std::env::args().nth(2).as_deref() == Some("kdbx")) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        };
    }
    // La clé USB vient d'être branchée ou retirée : c'est le système qui nous le dit (givre-trousseau-cle@.service).
    match (std::env::args().nth(1).as_deref(), std::env::args().nth(2)) {
        (Some("--cle"), Some(noyau)) => {
            // À l'ouverture de la session, le bureau n'est pas encore là : la clé servira quand on en aura besoin.
            if std::env::var_os("WAYLAND_DISPLAY").is_some() && cle::est_a_nous(&noyau) && !navigateur::demande_ailleurs("cle") {
                let moi = std::env::current_exe().unwrap_or_else(|_| "givre-trousseau".into());
                // Dans son propre service : celui-ci s'arrête avec la clé.
                let _ = std::process::Command::new("systemd-run").args(["--user", "--collect", "--quiet", "--"]).arg(moi).status();
            }
            return ExitCode::SUCCESS;
        }
        (Some("--cle-retiree"), _) => {
            if cle::demandee() && !cle::connue_branchee() {
                navigateur::demande_ailleurs("verrouille");
            }
            return ExitCode::SUCCESS;
        }
        _ => {}
    }
    // Les autres programmes ne peuvent pas lire notre mémoire, et elle ne va pas sur le disque en cas de panne.
    // SAFETY : un appel sans pointeur.
    unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0) };
    let quoi = std::env::args().nth(1);
    match quoi.as_deref() {
        None | Some("--bascule" | "--fond" | "--verrouille") => {}
        Some("--chemin") => {
            let p = coffre::chemin();
            if p.exists() {
                println!("{}", p.display());
            }
            return ExitCode::from(u8::from(!p.exists()));
        }
        Some("--version" | "-V") => {
            println!("givre-trousseau {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Some("--help" | "-h") => {
            println!("{AIDE}");
            return ExitCode::SUCCESS;
        }
        Some(a) => {
            eprintln!("Option inconnue : {a}\n\n{AIDE}");
            return ExitCode::from(2);
        }
    }
    let quoi = quoi.unwrap_or_else(|| "--montre".into());
    if navigateur::demande_ailleurs(&quoi[2..]) || quoi == "--verrouille" {
        return ExitCode::SUCCESS;
    }
    let (dit, appels) = futures::channel::mpsc::unbounded();
    if let Err(e) = navigateur::ecoute(dit) {
        eprintln!("{e}");
    }
    if let Err(e) = fenetre::ouvre(fenetre::Entrees { appels, montre: quoi != "--fond" }) {
        eprintln!("La fenêtre n'a pas pu s'ouvrir : {e}");
        return ExitCode::from(2);
    }
    quitte()
}
