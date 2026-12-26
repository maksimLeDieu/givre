//! Mode jeu : quand un jeu s'ouvre, le PC est pour lui.
//!
//! Tourne sans bruit dans la session et regarde toutes les 3 secondes s'il y a un jeu parmi les
//! programmes ouverts. Tant qu'il y en a un :
//! - le processeur est en « performance » et l'écran reste allumé ;
//! - la mémoire du jeu est protégée, jusqu'à la moitié du PC (32 Go sur 64) ;
//! - l'IA rend sa mémoire, celle de la carte graphique d'abord ;
//! - l'arrière-plan passe après, pour le processeur, le disque et la mémoire.
//!
//! Sans jeu, l'IA et l'arrière-plan laissent toujours de quoi en lancer un (16 Go sur 64), et les
//! applications les plus ouvertes sont gardées prêtes (voir prechauffe.rs).

mod ia;
mod memoire;
mod prechauffe;
mod programmes;

use memoire::{Go, Memoire, Reglages};
use programmes::{Jeu, Programmes};
use serde_json::json;
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::task::JoinHandle;
use zbus::{Connection, Variant};

const PAUSE: Duration = Duration::from_secs(3);
/// Quand l'arrière-plan occupe plus d'un Go : un jeu qui se charge peut vider la mémoire en deux secondes.
const VITE: Duration = Duration::from_millis(500);
/// Où vont l'IA et les travaux longs.
const FOND: &str = "background.slice";
const APPLIS: &str = "app.slice";
/// Poids de processeur et de disque : 100 est la normale, 0 veut dire « quand personne d'autre n'en veut ».
const PRIORITAIRE: u64 = 1000;
const NORMAL: u64 = u64::MAX;
const EFFACE: u64 = 0;

fn main() -> ExitCode {
    let r = match std::env::args().nth(1).as_deref() {
        None => veille(),
        Some("--etat") => {
            println!("{}", etat());
            Ok(())
        }
        Some("--prechauffe") => {
            let m = Memoire::lis();
            let (lus, duree) = prechauffe::tout_de_suite(m.total, m.disponible);
            println!("{} Mo lus en {} ms", lus >> 20, duree.as_millis());
            Ok(())
        }
        Some(_) => {
            eprintln!("Utilisation : givre-jeux [--etat | --prechauffe]");
            return ExitCode::from(2);
        }
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Erreur : {e}");
            ExitCode::FAILURE
        }
    }
}

fn dossier(variable: &str, sinon: &str) -> PathBuf {
    std::env::var_os(variable)
        .map_or_else(|| programmes::chez_soi().join(sinon), PathBuf::from)
}

/// Existe tant qu'un jeu est ouvert : les mises à jour et l'IA le regardent.
fn drapeau() -> PathBuf {
    dossier("XDG_RUNTIME_DIR", ".cache").join("givre-jeu")
}

fn derniere() -> PathBuf {
    dossier("XDG_STATE_HOME", ".local/state").join("givre/partie.json")
}

/// Pour Centre Givre.
fn etat() -> serde_json::Value {
    let m = Memoire::lis();
    let r = Reglages::lis(m.total);
    let lis = |c: PathBuf| {
        std::fs::read_to_string(c)
            .ok()
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
    };
    json!({
        "auto": r.auto, "total_go": m.total.arrondi(), "disponible_go": m.disponible.arrondi(),
        "reserve_go": r.reserve.arrondi(), "jeu_go": r.jeu.arrondi(),
        "partie": lis(drapeau()), "derniere": lis(derniere()),
    })
}

#[tokio::main(flavor = "current_thread")]
async fn veille() -> Result<(), String> {
    let _seul = programmes::seul(&dossier("XDG_RUNTIME_DIR", ".cache").join("givre-jeux.lock"))
        .ok_or("le mode jeu tourne déjà.")?;
    let bus = Connection::session().await.map_err(|e| e.to_string())?;
    let mut fin = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .map_err(|e| e.to_string())?;
    let mut ouverts = Programmes::default();
    let mut partie: Option<Partie> = None;
    let mut fond = Fond::default();
    let mut apprend = prechauffe::Apprend::default();
    let moi = memoire::moi();
    range(&bus).await;
    let m = Memoire::lis();
    prechauffe::commence(m.total, m.disponible, drapeau());
    loop {
        let m = Memoire::lis();
        let r = Reglages::lis(m.total);
        let jeu = ouverts.jeu().filter(|_| r.auto);
        partie = match (partie, jeu) {
            (None, Some(j)) => Some(Partie::commence(j, &r, &bus).await),
            (Some(p), Some(j)) if p.jeu.unite != j.unite => {
                p.relache(&bus).await;
                let suite = Partie { jeu: j, ..p };
                suite.protege(&r, &bus).await;
                Some(suite)
            }
            (Some(p), None) => {
                p.finit(&bus).await;
                fond = Fond::default();
                None
            }
            (p, _) => p,
        };
        if let Some(moi) = moi.as_deref().filter(|_| partie.is_none()) {
            apprend.regarde(moi);
        }
        fond.borne(&m, &r, partie.is_some(), &bus).await;
        tokio::select! {
            () = tokio::time::sleep(fond.pause()) => {}
            _ = fin.recv() => break,
        }
    }
    if let Some(p) = partie {
        p.finit(&bus).await;
    }
    range(&bus).await;
    Ok(())
}

/// Règle un groupe de programmes, jusqu'à la fin de la session.
async fn regle(bus: &Connection, unite: &str, valeurs: &[(&str, u64)]) {
    let valeurs: Vec<_> = valeurs.iter().map(|(n, v)| (*n, Variant::from(*v))).collect();
    let r = bus
        .call_method(
            Some("org.freedesktop.systemd1"),
            "/org/freedesktop/systemd1",
            Some("org.freedesktop.systemd1.Manager"),
            "SetUnitProperties",
            &(unite, true, valeurs),
        )
        .await;
    if let Err(e) = r {
        eprintln!("{unite} : {e}");
    }
}

/// Les réglages de tous les jours.
async fn range(bus: &Connection) {
    let _ = std::fs::remove_file(drapeau());
    regle(bus, APPLIS, &[("MemoryLow", EFFACE)]).await;
    let sans = u64::MAX;
    // Pas de mémoire compressée pour l'arrière-plan : un modèle d'IA ne se compresse pas, il y
    // mangerait la réserve et ferait attendre le jeu.
    let valeurs = [("CPUWeight", 30), ("IOWeight", 30), ("MemoryHigh", sans), ("MemoryMax", sans), ("MemorySwapMax", 0)];
    regle(bus, FOND, &valeurs).await;
}

struct Partie {
    jeu: Jeu,
    debut: Instant,
    /// Se fait à côté : la mémoire reste surveillée pendant que le jeu se charge.
    prepare: JoinHandle<Prepare>,
}

#[derive(Default)]
struct Prepare {
    libere: Go,
    /// Ces demandes durent autant que ces connexions.
    _demandes: Vec<Connection>,
}

impl Partie {
    async fn commence(jeu: Jeu, r: &Reglages, bus: &Connection) -> Self {
        let _ = std::fs::write(drapeau(), json!({"nom": jeu.nom}).to_string());
        let nom = jeu.nom.clone();
        let p = Self { jeu, debut: Instant::now(), prepare: tokio::spawn(prepare(nom)) };
        p.protege(r, bus).await;
        regle(bus, FOND, &[("CPUWeight", 0), ("IOWeight", 1)]).await;
        p
    }

    /// Le noyau ne reprend pas cette mémoire au jeu : il range d'abord le reste.
    async fn protege(&self, r: &Reglages, bus: &Connection) {
        regle(bus, APPLIS, &[("MemoryLow", r.jeu.0)]).await;
        if let Some(unite) = &self.jeu.unite {
            let valeurs = [("MemoryLow", r.jeu.0), ("CPUWeight", PRIORITAIRE), ("IOWeight", PRIORITAIRE)];
            regle(bus, unite, &valeurs).await;
        }
    }

    /// Steam reste souvent ouvert après le jeu : il redevient un programme comme un autre.
    async fn relache(&self, bus: &Connection) {
        if let Some(unite) = self.jeu.unite.as_deref().filter(|u| programmes::existe(u)) {
            let valeurs = [("MemoryLow", EFFACE), ("CPUWeight", NORMAL), ("IOWeight", NORMAL)];
            regle(bus, unite, &valeurs).await;
        }
    }

    async fn finit(self, bus: &Connection) {
        self.relache(bus).await;
        let minutes = self.debut.elapsed().as_secs().div_ceil(60);
        let p = self.prepare.await.unwrap_or_default();
        range(bus).await;
        let texte = json!({"nom": self.jeu.nom, "minutes": minutes, "libere_go": p.libere.arrondi()});
        let _ = std::fs::write(derniere(), texte.to_string());
    }
}

/// « Performance », écran allumé, et l'IA rend sa mémoire.
async fn prepare(nom: String) -> Prepare {
    let avant = Memoire::lis().disponible;
    let _demandes = demandes().await;
    let _ = tokio::task::spawn_blocking(ia::libere).await;
    // Le temps que l'IA rende la mémoire.
    tokio::time::sleep(Duration::from_secs(1)).await;
    let libere = Go(Memoire::lis().disponible.0.saturating_sub(avant.0));
    let depuis = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let texte = json!({"nom": nom, "depuis": depuis, "libere_go": libere.arrondi()});
    let _ = std::fs::write(drapeau(), texte.to_string());
    Prepare { libere, _demandes }
}

/// « Performance » et écran allumé.
async fn demandes() -> Vec<Connection> {
    let raison = "Un jeu est ouvert";
    let mut l = Vec::new();
    if let Ok(c) = Connection::system().await {
        let nom = "org.freedesktop.UPower.PowerProfiles";
        let options = ("performance", raison, "org.givre.jeux");
        let _ = c
            .call_method(Some(nom), "/org/freedesktop/UPower/PowerProfiles", Some(nom), "HoldProfile", &options)
            .await;
        l.push(c);
    }
    if let Ok(c) = Connection::session().await {
        let nom = "org.freedesktop.ScreenSaver";
        let _ = c
            .call_method(Some(nom), "/org/freedesktop/ScreenSaver", Some(nom), "Inhibit", &("Givre", raison))
            .await;
        l.push(c);
    }
    l
}

/// Les limites de mémoire de l'arrière-plan, demandées seulement quand elles changent vraiment.
#[derive(Default)]
struct Fond {
    limites: HashMap<&'static str, u64>,
    arretes: Option<u64>,
    lourd: bool,
}

impl Fond {
    async fn borne(&mut self, m: &Memoire, r: &Reglages, en_jeu: bool, bus: &Connection) {
        let fond = memoire::fond();
        self.lourd = fond.lourd();
        if en_jeu {
            self.demande("MemoryHigh", m.borne_en_jeu(fond, r.jeu), bus).await;
            if let Some(reste) = m.place_au_jeu(fond) {
                self.demande("MemoryMax", reste, bus).await;
                memoire::reprends(reste);
            }
        } else {
            self.demande("MemoryMax", m.borne_au_repos(fond, r.reserve), bus).await;
        }
        // Le compte repart de zéro quand le groupe se referme.
        if self.arretes.replace(fond.arretes).is_some_and(|avant| fond.arretes > avant) {
            previent(r, en_jeu);
        }
    }

    fn pause(&self) -> Duration {
        if self.lourd { VITE } else { PAUSE }
    }

    async fn demande(&mut self, nom: &'static str, limite: Go, bus: &Connection) {
        let avant = self.limites.get(nom).copied().unwrap_or(u64::MAX);
        if limite.0.abs_diff(avant) > avant / 16 {
            self.limites.insert(nom, limite.0);
            regle(bus, FOND, &[(nom, limite.0)]).await;
        }
    }
}

/// La réserve à proposer pour laisser plus de place à l'arrière-plan, s'il y a de quoi baisser.
fn moitie(reserve: Go) -> Option<u64> {
    let moins = (reserve.arrondi() / 2.) as u64;
    (moins > 0).then_some(moins)
}

fn previent(r: &Reglages, en_jeu: bool) {
    let texte = if en_jeu {
        "Le jeu avait besoin de sa mémoire. Relance-le quand tu auras fini de jouer.".into()
    } else {
        let mut t = format!(
            "Il demandait plus de mémoire que ce que Givre laisse à l'IA et à l'arrière-plan : {} Go restent toujours libres pour tes jeux.",
            r.reserve.arrondi()
        );
        if let Some(moins) = moitie(r.reserve) {
            t += &format!(" Pour n'en garder que {moins}, tape « givre jeux --reserve {moins} » dans le terminal.");
        }
        t
    };
    let _ = std::process::Command::new("notify-send")
        .args(["-a", "Givre", "-i", "org.givre.Jeux", "Un programme d'arrière-plan s'est arrêté", &texte])
        .spawn()
        .map(|mut p| std::thread::spawn(move || p.wait()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn propose_toujours_moins_que_la_reserve() {
        let go = |n: u64| Go(n << 30);
        assert_eq!(moitie(go(16)), Some(8));
        assert_eq!(moitie(go(4)), Some(2));
        assert_eq!(moitie(go(2)), Some(1));
        assert_eq!(moitie(go(1)), None);
    }
}
