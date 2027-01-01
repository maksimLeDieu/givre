//! Lire à l'écran le QR code d'un site qui propose les codes à six chiffres (« double authentification »).

use crate::code;
use crate::moteur::{Resultat, Secret};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// La personne trace une zone ; rend l'image, à effacer ensuite.
fn capture() -> Option<PathBuf> {
    let d = std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
    let s = Command::new("cosmic-screenshot").args(["--interactive=true", "--notify=false"]).stderr(Stdio::null()).output().ok()?;
    let sortie = String::from_utf8_lossy(&s.stdout).trim().to_owned();
    if Path::new(&sortie).is_absolute() {
        return Some(sortie.into());
    }
    if !s.status.success() || sortie.contains("cancelled") {
        return None;
    }
    // L'outil de COSMIC n'a fait que copier l'image.
    let p = d.join("givre-trousseau-qr.png");
    let i = Command::new("wl-paste").args(["-t", "image/png"]).output().ok()?.stdout;
    fs::write(&p, i).ok()?;
    let _ = Command::new("/usr/share/givre/bin/givre-copies").arg("--oublie").arg(&p).status();
    Some(p)
}

/// Rien : la personne a renoncé.
pub fn lit_l_ecran() -> Resultat<Option<Secret>> {
    let Some(image) = capture() else { return Ok(None) };
    let s = Command::new("zbarimg").args(["-q", "--raw", "--nodbus", "-Sdisable", "-Sqrcode.enable"]).arg(&image).output();
    let _ = fs::remove_file(&image);
    let lu = Secret(s.map(|s| String::from_utf8_lossy(&s.stdout).into_owned()).unwrap_or_default());
    lu.lines()
        .find_map(|l| code::adresse(l, "").filter(|_| l.starts_with("otpauth://")))
        .map(Some)
        .ok_or_else(|| "Pas de QR code de sécurité dans cette zone. Trace une zone un peu plus grande que le QR code du site.".into())
}
