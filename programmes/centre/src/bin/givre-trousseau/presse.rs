//! Le presse-papiers et les avis.

use crate::moteur::{Resultat, Secret, dit};
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// Au bout de ce temps, ce qui a été copié s'efface.
pub const DUREE: Duration = Duration::from_secs(30);

static DERNIER: Mutex<Option<Secret>> = Mutex::new(None);
static NUMERO: AtomicU64 = AtomicU64::new(0);

pub fn copie(s: &Secret) -> Resultat<()> {
    // « sensitive » : ni Super+V ni l'assistant ne le gardent.
    let mut c = Command::new("wl-copy");
    c.args(["--sensitive", "--type", "text/plain;charset=utf-8"]);
    let mut e = c.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|e| dit("La copie n'a pas marché", e))?;
    if let Some(mut entree) = e.stdin.take() {
        entree.write_all(s.as_bytes()).map_err(|e| dit("La copie n'a pas marché", e))?;
    }
    e.wait().map_err(|e| dit("La copie n'a pas marché", e))?;
    *DERNIER.lock().unwrap_or_else(|e| e.into_inner()) = Some(s.clone());
    let n = NUMERO.fetch_add(1, Ordering::SeqCst) + 1;
    std::thread::spawn(move || {
        std::thread::sleep(DUREE);
        if NUMERO.load(Ordering::SeqCst) == n {
            oublie();
        }
    });
    Ok(())
}

/// Efface ce qu'on a copié, si c'est toujours lui.
pub fn oublie() {
    let Some(s) = DERNIER.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
    let la = Command::new("wl-paste").args(["--no-newline"]).stderr(Stdio::null()).output();
    if la.is_ok_and(|o| Secret(String::from_utf8_lossy(&o.stdout).into_owned()) == s) {
        let _ = Command::new("wl-copy").arg("--clear").status();
    }
}

/// Écrit dans la fenêtre d'avant (Steam, Discord…), une fois la nôtre partie.
pub fn colle(s: &Secret) -> Resultat<String> {
    let mut e = Command::new("givre-colle").args(["--attendre", "org.givre.Trousseau"]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    if let Ok(e) = &mut e
        && let Some(mut entree) = e.stdin.take()
    {
        let _ = entree.write_all(s.as_bytes());
    }
    if e.and_then(|mut e| e.wait()).is_ok_and(|s| s.success()) {
        return Ok(String::new());
    }
    copie(s)?;
    avertit("Je n'ai pas pu l'écrire à ta place", "C'est copié : clique dans la case, puis Ctrl+V.");
    Ok(String::new())
}

pub fn avertit(titre: &str, texte: &str) {
    let _ = Command::new("notify-send").args(["-a", "Trousseau", "-i", "org.givre.Trousseau", "-t", "6000", "--", titre, texte]).stderr(Stdio::null()).spawn().map(|mut e| std::thread::spawn(move || e.wait()));
}
