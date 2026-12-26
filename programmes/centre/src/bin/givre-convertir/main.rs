//! Convertir ou réduire : un clic droit sur des fichiers, un choix, et un nouveau fichier à côté.

mod copie;
mod fenetre;
mod fichiers;
mod moteur;
mod pdf;
mod propositions;
#[path = "../../quitter.rs"]
mod quitter;
mod reglages;

use fichiers::{Fichier, taille};
use moteur::{Choix, Pour, Souci};
use serde_json::json;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};

const AIDE: &str = "Convertir ou réduire : fait un nouveau fichier à côté de l'original.

Utilisation : givre-convertir FICHIER...
              givre-convertir --fait CHOIX [--sans-infos] FICHIER...
              givre-convertir --json FICHIER...

  FICHIER...   ouvre la fenêtre avec ces fichiers
  --fait       sans fenêtre : discord, courriel, taille=50 (en Mo), mp4, mp3, gif, jpg, png, webp,
               legere, son-leger, wav, flac, pdf, un-pdf, pdf-leger, images
  --sans-infos enlève le lieu et les infos cachées des photos
  --json       dit ce que c'est et ce qui convient, sans rien faire";

fn choix(mot: &str) -> Option<Choix> {
    Some(match mot {
        "discord" => Choix::Limite(reglages::DISCORD, Pour::Discord, None),
        "courriel" => Choix::Limite(reglages::COURRIEL, Pour::Courriel, None),
        "mp4" => Choix::Mp4,
        "mp3" => Choix::Mp3,
        "gif" => Choix::Gif,
        "jpg" => Choix::Jpg,
        "png" => Choix::Png,
        "webp" => Choix::Webp,
        "legere" => Choix::ImageLegere,
        "son-leger" => Choix::SonLeger,
        "wav" => Choix::Wav,
        "flac" => Choix::Flac,
        "pdf" => Choix::Pdf,
        "un-pdf" => Choix::UnPdf,
        "pdf-leger" => Choix::PdfLeger,
        "images" => Choix::PdfImages,
        m => {
            let mo: f64 = m.strip_prefix("taille=")?.replace(',', ".").parse().ok()?;
            (mo > 0.).then_some(Choix::Limite((mo * 1e6) as u64, Pour::Libre, None))?
        }
    })
}

fn main() -> ExitCode {
    let a: Vec<_> = std::env::args_os().skip(1).collect();
    let mots: Vec<_> = a.iter().take(3).map(|m| m.to_string_lossy().into_owned()).collect();
    let fichiers = |n: usize| fichiers::range(a.iter().skip(n).map(PathBuf::from).map(|p| std::path::absolute(&p).unwrap_or(p)).collect());
    match mots.first().map(String::as_str) {
        None | Some("--help" | "-h") => {
            println!("{AIDE}");
            ExitCode::SUCCESS
        }
        Some("--version" | "-V") => {
            println!("givre-convertir {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some("--garde-copie") => match copie::garde(fichiers(1)) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        },
        Some("--json") => dit_en_json(fichiers(1)),
        Some("--fait") => {
            let Some(c) = mots.get(1).and_then(|m| choix(m)) else {
                eprintln!("Je ne connais pas ce choix.\n\n{AIDE}");
                return ExitCode::from(2);
            };
            let sans = mots.get(2).is_some_and(|m| m == "--sans-infos");
            fait(fichiers(if sans { 3 } else { 2 }), &c, sans)
        }
        // un vrai fichier peut commencer par un tiret
        Some(m) if m.starts_with("--") && !std::path::Path::new(m).exists() => {
            eprintln!("Option inconnue : {m}\n\n{AIDE}");
            ExitCode::from(2)
        }
        Some(_) => {
            if let Err(e) = fenetre::ouvre(fichiers(0)) {
                eprintln!("La fenêtre n'a pas pu s'ouvrir : {e}");
                return ExitCode::from(2);
            }
            quitter::quitter(0)
        }
    }
}

fn regarde(chemins: Vec<PathBuf>) -> Vec<Fichier> {
    let mut l: Vec<_> = chemins.into_iter().map(Fichier::nouveau).collect();
    l.iter_mut().for_each(Fichier::regarde);
    l
}

fn dit_en_json(chemins: Vec<PathBuf>) -> ExitCode {
    let l = regarde(chemins);
    let fichiers: Vec<_> = l
        .iter()
        .map(|f| json!({"nom": f.nom, "genre": format!("{:?}", f.genre), "details": f.details(), "ips": f.ips, "codec": f.codec, "son": f.son.as_ref().map(|s| &s.codec), "lumiere": format!("{:?}", f.lumiere)}))
        .collect();
    let choix = match propositions::propose(&l, None, moteur::present("gs")) {
        Ok(p) => json!(p.iter().map(|p| json!({"titre": p.titre, "detail": p.detail, "possible": p.possible})).collect::<Vec<_>>()),
        Err(e) => json!(e),
    };
    println!("{:#}", json!({"fichiers": fichiers, "choix": choix}));
    ExitCode::SUCCESS
}

static STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn arrete(_: libc::c_int) {
    STOP.store(true, Ordering::Relaxed);
}

fn fait(chemins: Vec<PathBuf>, choix: &Choix, sans_infos: bool) -> ExitCode {
    // Ctrl+C nettoie comme « Annuler »
    unsafe {
        libc::signal(libc::SIGINT, arrete as *const () as libc::sighandler_t);
        libc::signal(libc::SIGTERM, arrete as *const () as libc::sighandler_t);
    }
    let l = regarde(chemins);
    let mut dernier = None;
    let r = moteur::convertit(&l, choix, sans_infos, &STOP, &mut |s| {
        let part = s.part.map_or(0, |p| (p * 100.) as u32);
        if dernier.replace(part) != Some(part) {
            println!("%% {part} {}", s.nom);
        }
    });
    match r {
        Ok(b) => {
            for s in &b.sorties {
                println!("{}", s.display());
            }
            for (nom, raison) in &b.rates {
                eprintln!("{nom} : {raison}");
            }
            println!("{} -> {}{}", taille(b.avant), taille(b.apres), if b.ailleurs { " (dans Téléchargements)" } else { "" });
            ExitCode::from(u8::from(!b.rates.is_empty()))
        }
        Err(Souci::Arrete) => {
            println!("Arrêté, rien n'a été gardé.");
            ExitCode::from(130)
        }
        Err(Souci::Rate(e)) => {
            eprintln!("Erreur : {e}");
            ExitCode::FAILURE
        }
    }
}
