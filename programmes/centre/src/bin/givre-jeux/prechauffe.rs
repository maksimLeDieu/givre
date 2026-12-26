//! Les applications s'ouvrent du premier coup aussi vite que la deuxième fois.
//!
//! Une première ouverture attend surtout le disque. Juste après l'arrivée du bureau, on lit donc ce dont
//! elles auront besoin : le socle commun à COSMIC, puis les applications que la personne ouvre le plus,
//! apprises en les regardant tourner. Linux garde ces fichiers en mémoire tant qu'il y a de la place,
//! et les oublie dès qu'un programme en a besoin : rien n'est pris à personne.

use super::memoire::Go;
use super::programmes::chez_soi;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Avec leurs bibliothèques : ce que l'on ouvre le plus, puis ce qui dessine Firefox et les applications GTK.
const PROGRAMMES: [&str; 14] = [
    "cosmic-files",
    "cosmic-settings",
    "cosmic-term",
    "cosmic-edit",
    "centre-givre",
    "assistant-givre",
    "cosmic-store",
    "cosmic-screenshot",
    "cosmic-randr",
    "gsettings",
    "/usr/lib/firefox/libxul.so",
    "/usr/lib/libgtk-4.so.1",
    "/usr/lib/libEGL_mesa.so.0",
    "/usr/lib/libavcodec.so",
];
/// Lu à chaque fois : les réglages, les polices et les icônes servent à toutes les fenêtres.
const SOCLE: [&str; 15] = [
    "/usr/local/share/cosmic",
    "/usr/share/cosmic",
    "/usr/share/fontconfig",
    "/usr/share/fonts",
    "/usr/share/icons/Givre",
    "/usr/share/icons/Cosmic",
    "/usr/share/icons/Bibata-Modern-Ice",
    "/usr/share/applications",
    "/usr/local/share/applications",
    "/usr/share/X11/locale/en_US.UTF-8",
    "/usr/share/mime",
    "/usr/share/xkeyboard-config-2",
    "/usr/share/drirc.d",
    "/usr/lib/glycin-loaders",
    "/usr/lib/firefox",
];
/// Le temps que le bureau ait fini de s'afficher.
const APRES_LE_BUREAU: Duration = Duration::from_secs(2);
/// Une application ouverte depuis ce temps-là a chargé tout ce qu'il lui faut.
const POUR_APPRENDRE: Duration = Duration::from_secs(8);
/// Plus petit ne vaut pas la peine d'être retenu.
const PETIT: u64 = 64 << 10;
const GO: u64 = 1 << 30;
/// Un jour sans l'ouvrir, et une application compte un peu moins.
const OUBLI: f64 = 0.96;

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Appli {
    fois: f64,
    jour: u64,
    fichiers: BTreeSet<PathBuf>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Carnet {
    applis: HashMap<String, Appli>,
}

fn chemin() -> PathBuf {
    std::env::var_os("XDG_STATE_HOME")
        .map_or_else(|| chez_soi().join(".local/state"), PathBuf::from)
        .join("givre/applications.json")
}

fn aujourdhui() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() / 86400)
}

impl Carnet {
    fn lis() -> Self {
        fs::read_to_string(chemin())
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    fn note(&mut self, nom: String, fichiers: BTreeSet<PathBuf>, jour: u64) {
        let a = self.applis.entry(nom).or_default();
        a.fois = a.poids(jour) + 1.;
        a.jour = jour;
        a.fichiers = fichiers;
        self.applis.retain(|_, a| a.poids(jour) > 0.1);
    }

    /// Les fichiers à lire, ceux des applications les plus ouvertes d'abord.
    fn fichiers(&self, jour: u64) -> Vec<PathBuf> {
        let mut l: Vec<_> = self.applis.values().collect();
        l.sort_by(|a, b| b.poids(jour).total_cmp(&a.poids(jour)));
        l.iter().flat_map(|a| a.fichiers.iter().cloned()).collect()
    }

    fn ecris(&self) {
        let c = chemin();
        let _ = c.parent().map(fs::create_dir_all);
        let nouveau = c.with_extension("nouveau");
        if serde_json::to_string(self).is_ok_and(|t| fs::write(&nouveau, t).is_ok()) {
            let _ = fs::rename(nouveau, c);
        }
    }
}

impl Appli {
    fn poids(&self, jour: u64) -> f64 {
        self.fois * OUBLI.powi(i32::try_from(jour.saturating_sub(self.jour)).unwrap_or(i32::MAX))
    }
}

/// Retient ce que chaque application ouverte utilise.
#[derive(Default)]
pub struct Apprend {
    vues: HashMap<String, Instant>,
    sues: HashSet<String>,
}

impl Apprend {
    pub fn regarde(&mut self, groupe: &Path) {
        let Ok(l) = fs::read_dir(groupe.join("app.slice")) else {
            return;
        };
        let ouvertes: HashSet<String> = l
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| appli(n).is_some())
            .collect();
        self.vues.retain(|n, _| ouvertes.contains(n));
        self.sues.retain(|n| ouvertes.contains(n));
        let mut nouvelles = Vec::new();
        for unite in ouvertes {
            let depuis = *self.vues.entry(unite.clone()).or_insert_with(Instant::now);
            if depuis.elapsed() >= POUR_APPRENDRE && self.sues.insert(unite.clone()) {
                nouvelles.push(unite);
            }
        }
        if nouvelles.is_empty() {
            return;
        }
        let mut carnet = Carnet::lis();
        for unite in nouvelles {
            let fichiers = utilises(&groupe.join("app.slice").join(&unite));
            if let Some(nom) = appli(&unite).filter(|_| !fichiers.is_empty()) {
                carnet.note(nom, fichiers, aujourdhui());
            }
        }
        carnet.ecris();
    }
}

/// « app-firefox@4f2.service » et « app-cosmic-firefox-812.scope » donnent « firefox ».
fn appli(unite: &str) -> Option<String> {
    let n = unite.strip_prefix("app-")?;
    let n = match n.strip_suffix(".service") {
        Some(n) => n.split_once('@').map_or(n, |(n, _)| n),
        None => n.strip_suffix(".scope")?.rsplit_once('-')?.0,
    };
    let n = n.strip_prefix("cosmic-").unwrap_or(n);
    (!n.is_empty() && !unite.contains("@autostart")).then(|| n.to_owned())
}

/// Les programmes et les données que les processus d'un groupe ont ouverts en mémoire.
fn utilises(groupe: &Path) -> BTreeSet<PathBuf> {
    let mut l = BTreeSet::new();
    let pids = fs::read_to_string(groupe.join("cgroup.procs")).unwrap_or_default();
    for pid in pids.lines().take(40) {
        let cartes = fs::read_to_string(format!("/proc/{pid}/maps")).unwrap_or_default();
        l.extend(cartes.lines().filter_map(fichier_de_la_ligne).map(PathBuf::from));
    }
    l.retain(|c| fs::metadata(c).is_ok_and(|m| m.is_file() && m.len() >= PETIT));
    l
}

/// Le logiciel, pas les fichiers de la personne.
fn fichier_de_la_ligne(ligne: &str) -> Option<&str> {
    let c = &ligne[ligne.find('/')?..];
    let logiciel = ["/usr/", "/opt/", "/var/lib/flatpak/"].iter().any(|d| c.starts_with(d));
    (logiciel && !c.ends_with(" (deleted)")).then_some(c)
}

/// Ce que l'on se permet de lire : un sixième du PC, sans toucher à la moitié de ce qui est libre.
fn permis(total: Go, disponible: Go) -> u64 {
    if total.0 < 4 * GO { 0 } else { (total.0 / 6).min(disponible.0 / 2) }
}

/// Lit tout cela en arrière-plan. `arrete` dit quand laisser la place.
pub fn commence(total: Go, disponible: Go, arrete: PathBuf) {
    let permis = permis(total, disponible);
    if permis == 0 {
        return;
    }
    std::thread::spawn(move || {
        std::thread::sleep(APRES_LE_BUREAU);
        let (lus, duree) = lis_tout(a_lire(), permis, &arrete);
        eprintln!("applications prêtes : {} Mo lus en {} ms", lus >> 20, duree.as_millis());
    });
}

/// Pour essayer : lit tout de suite, et dit combien.
pub fn tout_de_suite(total: Go, disponible: Go) -> (u64, Duration) {
    lis_tout(a_lire(), permis(total, disponible), Path::new("/nonexistent"))
}

fn a_lire() -> VecDeque<PathBuf> {
    let mut vus = HashSet::new();
    let mut l = VecDeque::new();
    let mut ajoute = |c: PathBuf| {
        if vus.insert(c.clone()) {
            l.push_back(c);
        }
    };
    PROGRAMMES.iter().flat_map(|p| avec_bibliotheques(p)).for_each(&mut ajoute);
    for d in SOCLE {
        parcours(Path::new(d), &mut ajoute);
    }
    Carnet::lis().fichiers(aujourdhui()).into_iter().for_each(&mut ajoute);
    l
}

fn avec_bibliotheques(programme: &str) -> Vec<PathBuf> {
    let Some(c) = ["/usr/local/bin", "/usr/bin"].iter().map(|d| Path::new(d).join(programme)).find(|c| c.exists())
    else {
        return Vec::new();
    };
    let sortie = Command::new("ldd").arg(&c).output().map(|s| s.stdout).unwrap_or_default();
    let mut l = vec![c];
    l.extend(String::from_utf8_lossy(&sortie).lines().filter_map(|x| {
        let c = x.split("=> ").nth(1)?.split(' ').next()?;
        fs::canonicalize(c).ok()
    }));
    l
}

fn parcours(dossier: &Path, ajoute: &mut impl FnMut(PathBuf)) {
    let Ok(l) = fs::read_dir(dossier) else { return };
    for e in l.flatten() {
        match e.file_type() {
            Ok(t) if t.is_dir() => parcours(&e.path(), ajoute),
            Ok(t) if t.is_file() => ajoute(e.path()),
            _ => {}
        }
    }
}

fn lis_tout(l: VecDeque<PathBuf>, permis: u64, arrete: &Path) -> (u64, Duration) {
    let debut = Instant::now();
    let l = Arc::new(Mutex::new(l));
    let lus = Arc::new(AtomicU64::new(0));
    std::thread::scope(|s| {
        for _ in 0..3 {
            s.spawn(|| {
                en_douceur();
                let mut tampon = vec![0; 1 << 20];
                loop {
                    let Some(c) = l.lock().unwrap().pop_front() else { break };
                    if lus.load(Ordering::Relaxed) >= permis || arrete.exists() {
                        break;
                    }
                    let Ok(mut f) = File::open(&c) else { continue };
                    while let Ok(n @ 1..) = f.read(&mut tampon) {
                        lus.fetch_add(n as u64, Ordering::Relaxed);
                    }
                }
            });
        }
    });
    (lus.load(Ordering::Relaxed), debut.elapsed())
}

/// Après tout le monde pour le processeur, et dernier de la file pour le disque.
fn en_douceur() {
    const DE_CE_FIL: i32 = 1;
    const AU_MIEUX_7: i32 = 2 << 13 | 7;
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, 0, 15);
        libc::syscall(libc::SYS_ioprio_set, DE_CE_FIL, 0, AU_MIEUX_7);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nom_des_applications() {
        assert_eq!(appli("app-firefox@4f2a.service").as_deref(), Some("firefox"));
        assert_eq!(appli("app-com.system76.CosmicFiles@1.service").as_deref(), Some("com.system76.CosmicFiles"));
        assert_eq!(appli("app-cosmic-steam-812.scope").as_deref(), Some("steam"));
        for non in ["dbus.socket", "app-org.givre.Demarrage@autostart.service", "gcr-ssh-agent.service"] {
            assert_eq!(appli(non), None, "{non}");
        }
    }

    #[test]
    fn retient_le_logiciel_seulement() {
        let f = fichier_de_la_ligne;
        assert_eq!(f("7f00-7f01 r-xp 00000000 fe:00 12 /usr/lib/libxul.so"), Some("/usr/lib/libxul.so"));
        for non in [
            "7f00-7f01 r--s 00000000 fe:00 12 /home/a/Documents/secret.pdf",
            "7f00-7f01 r-xp 00000000 fe:00 12 /usr/lib/vieux.so (deleted)",
            "7ffe-7fff rw-p 00000000 00:00 0 [stack]",
        ] {
            assert_eq!(f(non), None, "{non}");
        }
    }

    #[test]
    fn les_plus_ouvertes_d_abord() {
        let f = |c: &str| BTreeSet::from([PathBuf::from(c)]);
        let mut c = Carnet::default();
        for _ in 0..3 {
            c.note("firefox".into(), f("/usr/lib/a"), 100);
        }
        c.note("zed".into(), f("/usr/lib/b"), 100);
        assert_eq!(c.fichiers(100), [PathBuf::from("/usr/lib/a"), "/usr/lib/b".into()]);
        // Plus ouverte depuis longtemps : elle passe après, puis elle est oubliée.
        c.note("zed".into(), f("/usr/lib/b"), 140);
        c.note("zed".into(), f("/usr/lib/b"), 140);
        assert_eq!(c.fichiers(140)[0], PathBuf::from("/usr/lib/b"));
        c.note("zed".into(), f("/usr/lib/b"), 300);
        assert_eq!(c.fichiers(300).len(), 1);
    }

    #[test]
    fn jamais_trop() {
        assert_eq!(permis(Go(2 * GO), Go(GO)), 0);
        assert_eq!(permis(Go(12 * GO), Go(9 * GO)), 2 * GO);
        assert_eq!(permis(Go(66 * GO), Go(60 * GO)), 11 * GO);
        assert_eq!(permis(Go(64 * GO), Go(4 * GO)), 2 * GO);
    }
}
