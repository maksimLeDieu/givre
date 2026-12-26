//! Lit l'état de la machine, sans lancer aucun programme : quelques petits fichiers du noyau,
//! et la bibliothèque du pilote NVIDIA quand elle est là.

use std::collections::VecDeque;
use std::ffi::{c_int, c_uint, c_void};
use std::fs;
use std::path::PathBuf;
use std::time::Instant;

/// Points gardés pour les courbes : deux minutes, un point toutes les deux secondes.
pub const POINTS: usize = 60;

#[derive(Clone, Debug, Default)]
pub struct Mesures {
    /// Tout est entre 0 et 1.
    pub processeur: f32,
    pub memoire: f32,
    pub graphique: Option<f32>,
    pub memoire_go: (f32, f32),
    pub degres_processeur: Option<f32>,
    pub degres_graphique: Option<f32>,
    pub disque: f32,
    pub disque_libre_go: f32,
    /// Octets par seconde.
    pub recu: f32,
    pub envoye: f32,
    pub courbe_processeur: VecDeque<f32>,
    pub courbe_graphique: VecDeque<f32>,
}

pub struct Lecteur {
    avant_processeur: (u64, u64),
    avant_reseau: Option<(u64, u64, Instant)>,
    capteur: Option<PathBuf>,
    carte: CarteGraphique,
    pub mesures: Mesures,
}

enum CarteGraphique {
    Nvidia(Nvidia),
    /// Pilote AMD : occupation, et température si elle est lisible.
    Amd(PathBuf, Option<PathBuf>),
    Aucune,
}

impl Lecteur {
    pub fn new() -> Self {
        let mut l = Self {
            avant_processeur: processeur().unwrap_or_default(),
            avant_reseau: None,
            capteur: capteur(&["k10temp", "zenpower", "coretemp"]),
            carte: carte_graphique(),
            mesures: Mesures::default(),
        };
        l.lire();
        l
    }

    pub fn lire(&mut self) {
        let m = &mut self.mesures;
        if let Some((occupe, total)) = processeur() {
            let (o, t) = self.avant_processeur;
            if total > t {
                m.processeur = (occupe.saturating_sub(o) as f32 / (total - t) as f32).min(1.);
            }
            self.avant_processeur = (occupe, total);
        }
        if let Some((utilise, total)) =
            fs::read_to_string("/proc/meminfo").ok().and_then(|t| memoire(&t))
        {
            m.memoire = utilise / total;
            m.memoire_go = (utilise, total);
        }
        m.degres_processeur = self.capteur.as_deref().and_then(degres);
        (m.graphique, m.degres_graphique) = match &self.carte {
            CarteGraphique::Nvidia(n) => n.lire(),
            CarteGraphique::Amd(occupe, t) => (
                fs::read_to_string(occupe)
                    .ok()
                    .and_then(|t| t.trim().parse::<f32>().ok())
                    .map(|p| p / 100.),
                t.as_deref().and_then(degres),
            ),
            CarteGraphique::Aucune => (None, None),
        };
        if let Some((libre, total)) = disque() {
            m.disque = 1. - libre / total;
            m.disque_libre_go = libre;
        }
        if let Some((r, e)) = fs::read_to_string("/proc/net/dev").ok().map(|t| reseau(&t)) {
            let ici = Instant::now();
            if let Some((ar, ae, quand)) = self.avant_reseau {
                let s = (ici - quand).as_secs_f32().max(0.1);
                m.recu = r.saturating_sub(ar) as f32 / s;
                m.envoye = e.saturating_sub(ae) as f32 / s;
            }
            self.avant_reseau = Some((r, e, ici));
        }
        for (c, v) in [
            (&mut m.courbe_processeur, m.processeur),
            (&mut m.courbe_graphique, m.graphique.unwrap_or(0.)),
        ] {
            c.push_back(v);
            if c.len() > POINTS {
                c.pop_front();
            }
        }
    }
}

/// (temps occupé, temps total) depuis le démarrage.
fn processeur() -> Option<(u64, u64)> {
    let t = fs::read_to_string("/proc/stat").ok()?;
    let v: Vec<u64> = t
        .lines()
        .next()?
        .split_whitespace()
        .skip(1)
        .take(8)
        .filter_map(|x| x.parse().ok())
        .collect();
    let total: u64 = v.iter().sum();
    let repos = v.get(3)? + v.get(4)?;
    Some((total - repos, total))
}

/// (utilisée, totale) en Go.
fn memoire(t: &str) -> Option<(f32, f32)> {
    let champ = |nom: &str| {
        t.lines()
            .find_map(|l| l.strip_prefix(nom)?.split_whitespace().next()?.parse::<f32>().ok())
    };
    let total = champ("MemTotal:")?;
    let libre = champ("MemAvailable:")?;
    (total > 0.).then_some(((total - libre) / 1_048_576., total / 1_048_576.))
}

/// Octets reçus et envoyés par les vraies cartes réseau. Les réseaux virtuels
/// (conteneurs, machines) feraient compter deux fois la même chose.
fn reseau(t: &str) -> (u64, u64) {
    t.lines()
        .filter_map(|l| l.split_once(':'))
        .filter(|(nom, _)| nom.trim().starts_with("en") || nom.trim().starts_with("wl") || nom.trim().starts_with("eth"))
        .filter_map(|(_, v)| {
            let v: Vec<&str> = v.split_whitespace().collect();
            Some((v.first()?.parse::<u64>().ok()?, v.get(8)?.parse::<u64>().ok()?))
        })
        .fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1))
}

/// (libre, total) en Go, pour le dossier personnel.
fn disque() -> Option<(f32, f32)> {
    let ici = std::ffi::CString::new(dirs::home_dir()?.into_os_string().into_encoded_bytes()).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    // Le noyau remplit `s`, et `ici` vit jusqu'à la fin de l'appel.
    if unsafe { libc::statvfs(ici.as_ptr(), &mut s) } != 0 || s.f_blocks == 0 {
        return None;
    }
    let go = |blocs: u64| (blocs as f64 * s.f_frsize as f64 / 1e9) as f32;
    Some((go(s.f_bavail), go(s.f_blocks)))
}

fn capteur(noms: &[&str]) -> Option<PathBuf> {
    fs::read_dir("/sys/class/hwmon").ok()?.flatten().find_map(|d| {
        let nom = fs::read_to_string(d.path().join("name")).ok()?;
        noms.contains(&nom.trim()).then(|| d.path().join("temp1_input"))
    })
}

fn degres(f: &std::path::Path) -> Option<f32> {
    Some(fs::read_to_string(f).ok()?.trim().parse::<f32>().ok()? / 1000.)
}

fn carte_graphique() -> CarteGraphique {
    // Beaucoup de processeurs AMD ont aussi une petite puce graphique : la vraie carte passe d'abord.
    if let Some(n) = Nvidia::ouvrir() {
        return CarteGraphique::Nvidia(n);
    }
    let amd = fs::read_dir("/sys/class/drm").ok().and_then(|d| {
        d.flatten()
            .map(|e| e.path().join("device/gpu_busy_percent"))
            .find(|p| p.exists())
    });
    match amd {
        Some(f) => CarteGraphique::Amd(f, capteur(&["amdgpu"])),
        None => CarteGraphique::Aucune,
    }
}

/// NVML, la bibliothèque de mesure du pilote NVIDIA.
struct Nvidia {
    occupation: unsafe extern "C" fn(*mut c_void, *mut [c_uint; 2]) -> c_int,
    temperature: unsafe extern "C" fn(*mut c_void, c_uint, *mut c_uint) -> c_int,
    carte: *mut c_void,
    /// Les fonctions ci-dessus ne valent que tant que la bibliothèque est ouverte.
    _lib: libloading::Library,
}

// NVML accepte les appels depuis n'importe quel fil.
unsafe impl Send for Nvidia {}

impl Nvidia {
    fn ouvrir() -> Option<Self> {
        unsafe {
            let lib = libloading::Library::new("libnvidia-ml.so.1").ok()?;
            let init: unsafe extern "C" fn() -> c_int = *lib.get(b"nvmlInit_v2\0").ok()?;
            let trouve: unsafe extern "C" fn(c_uint, *mut *mut c_void) -> c_int =
                *lib.get(b"nvmlDeviceGetHandleByIndex_v2\0").ok()?;
            let occupation = *lib.get(b"nvmlDeviceGetUtilizationRates\0").ok()?;
            let temperature = *lib.get(b"nvmlDeviceGetTemperature\0").ok()?;
            let mut carte = std::ptr::null_mut();
            if init() != 0 || trouve(0, &mut carte) != 0 {
                return None;
            }
            Some(Self {
                occupation,
                temperature,
                carte,
                _lib: lib,
            })
        }
    }

    fn lire(&self) -> (Option<f32>, Option<f32>) {
        let (mut o, mut t) = ([0; 2], 0);
        // Le capteur 0 est celui de la puce.
        unsafe {
            (
                ((self.occupation)(self.carte, &mut o) == 0).then(|| o[0] as f32 / 100.),
                ((self.temperature)(self.carte, 0, &mut t) == 0).then_some(t as f32),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lit_la_memoire() {
        let t = "MemTotal:       65536000 kB\nMemFree: 1 kB\nMemAvailable:   49152000 kB\n";
        let (u, total) = memoire(t).unwrap();
        assert!((u - 15.625).abs() < 0.01 && (total - 62.5).abs() < 0.01);
        assert!(memoire("").is_none());
    }

    #[test]
    fn le_reseau_oublie_les_cartes_virtuelles() {
        let t = "Inter-| Receive | Transmit\n face |bytes\n  lo: 5 0 0 0 0 0 0 0 5 0\nenp5s0: 100 1 0 0 0 0 0 0 40 1\ndocker0: 9 0 0 0 0 0 0 0 9 0\n";
        assert_eq!(reseau(t), (100, 40));
    }

    #[test]
    fn les_vraies_mesures_restent_dans_les_bornes() {
        let mut l = Lecteur::new();
        for _ in 0..POINTS + 5 {
            l.lire();
        }
        let m = &l.mesures;
        assert!((0. ..=1.).contains(&m.processeur) && (0. ..=1.).contains(&m.memoire));
        assert!((0. ..=1.).contains(&m.disque) && m.courbe_processeur.len() == POINTS);
    }
}
