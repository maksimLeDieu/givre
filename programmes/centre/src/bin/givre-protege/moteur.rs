//! Ce que la fenêtre demande au système : l'état de la copie, les disques, les versions gardées.
//!
//! Rien ici n'a de droit particulier. Ce qui touche aux disques passe par `givre-sauve-admin`, que le
//! bureau n'ouvre qu'avec le mot de passe de la personne.

use crate::dates::Moment;
use crate::effaces::{self, Efface};
use serde::Deserialize;
use std::ffi::OsStr;
use std::fs;
use std::io::{self, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};

const COURS: &str = "/run/givre-sauve-cours.json";

fn place(variable: &str, sinon: &str) -> PathBuf {
    std::env::var_os(variable).filter(|v| !v.is_empty()).map_or_else(|| sinon.into(), PathBuf::from)
}

fn outil(nom: &str) -> PathBuf {
    place("GIVRE_DIR", "/usr/share/givre").join("bin").join(nom)
}

pub fn chez() -> PathBuf {
    place("HOME", "/")
}

/// Où en est la copie sur un autre disque : `givre-sauve` l'écrit pour tout le monde.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Etat {
    pub actif: bool,
    pub disque: String,
    pub uuid: String,
    pub reussie: Option<bool>,
    pub message: String,
    pub derniere: i64,
    /// Le dernier essai, réussi ou non.
    essai: i64,
    pub partielle: bool,
    /// Une copie faite avant une réinstallation, reprise avec sa clé.
    pub retrouvee: bool,
}

impl Etat {
    pub fn lit() -> Self {
        let f = place("GIVRE_VAR", "/var/lib/givre").join("sauve.json");
        fs::read(f).ok().and_then(|o| serde_json::from_slice(&o).ok()).unwrap_or_default()
    }
}

/// Ce que le moteur est en train de faire, que ce soit nous ou l'horloge du PC qui l'ait lancé.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Cours {
    pid: u32,
    pub quoi: String,
    pub part: f32,
    pub fait: u64,
    pub total: u64,
    pub reste: u64,
}

impl Cours {
    pub fn lit() -> Option<Self> {
        let c: Self = serde_json::from_slice(&fs::read(COURS).ok()?).ok()?;
        Path::new("/proc").join(c.pid.to_string()).exists().then_some(c)
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct Disque {
    pub uuid: String,
    pub nom: String,
    pub taille: u64,
    pub libre: Option<u64>,
    pub amovible: bool,
}

/// Une copie sur le disque, à une date.
#[derive(Clone, Debug, Deserialize)]
pub struct Copie {
    pub id: String,
    date: String,
    pub octets: Option<u64>,
}

impl Copie {
    pub fn quand(&self) -> String {
        Moment::lit(&self.date).map_or_else(|| self.date.clone(), |m| m.dit(Moment::de(crate::dates::maintenant())))
    }
}

/// La clé qui vient d'être faite, et si le disque a l'air assez grand.
#[derive(Clone, Debug, Deserialize)]
pub struct Cle {
    pub cle: String,
    pub assez_de_place: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Souci {
    /// La personne a fermé la demande de mot de passe, ou arrêté le travail.
    Annule,
    Dit(String),
}

fn souci(t: &str) -> Souci {
    Souci::Dit(t.to_owned())
}

/// Ce qui arrête proprement un long travail : le mot « stop », que le moteur attend.
#[derive(Clone, Debug, Default)]
pub struct Frein(Arc<Mutex<Option<ChildStdin>>>);

impl Frein {
    pub fn serre(&self) {
        if let Some(mut e) = self.0.lock().unwrap_or_else(PoisonError::into_inner).take() {
            let _ = writeln!(e, "stop");
        }
    }
}

/// Lance une action de `givre-sauve-admin` et attend sa fin : jamais sur le fil de la fenêtre.
pub fn admin(action: &[&str], entree: Option<&str>, frein: Option<&Frein>) -> Result<String, Souci> {
    pkexec(&outil("givre-sauve-admin"), action, entree, frein)
}

fn pkexec(programme: &Path, action: &[&str], entree: Option<&str>, frein: Option<&Frein>) -> Result<String, Souci> {
    let lance = Command::new("pkexec").arg(programme).args(action).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn();
    let mut e = lance.map_err(|_| souci("La demande de mot de passe n'a pas pu s'ouvrir."))?;
    let mut tuyau = e.stdin.take();
    if let (Some(t), Some(m)) = (&mut tuyau, entree) {
        let _ = writeln!(t, "{m}");
    }
    match frein {
        Some(f) => *f.0.lock().unwrap_or_else(PoisonError::into_inner) = tuyau,
        None => drop(tuyau),
    }
    let s = e.wait_with_output().map_err(|_| souci("Le travail s'est arrêté tout seul."))?;
    match s.status.code() {
        Some(0) => Ok(String::from_utf8_lossy(&s.stdout).trim_end().to_owned()),
        Some(126 | 3) => Err(Souci::Annule),
        code => {
            let dit = String::from_utf8_lossy(&s.stderr);
            let dit = dit.lines().rev().find_map(|l| l.strip_prefix("Erreur : ")).map(crate::dates::capitale);
            Err(Souci::Dit(dit.unwrap_or_else(|| {
                match code {
                    Some(127) => "Ton mot de passe n'a pas été accepté. Rien n'a changé.",
                    _ => "Le travail s'est arrêté en route. Rien n'est perdu.",
                }
                .into()
            })))
        }
    }
}

fn lit<T: for<'a> Deserialize<'a>>(t: &str) -> Result<T, Souci> {
    serde_json::from_str(t).map_err(|_| souci("La réponse du disque n'a pas été comprise."))
}

pub fn disques() -> Vec<Disque> {
    let s = Command::new(outil("givre-root")).arg("sauve-disques").stderr(Stdio::null()).output();
    s.ok().and_then(|s| serde_json::from_slice(&s.stdout).ok()).unwrap_or_default()
}

pub fn regle(uuid: &str) -> Result<Cle, Souci> {
    lit(&admin(&["sauve-regle", uuid], None, None)?)
}

pub fn copies() -> Result<Vec<Copie>, Souci> {
    let l: Vec<Copie> = lit(&admin(&["sauve-liste"], None, None)?)?;
    if l.is_empty() { Err(souci("Il n'y a encore aucune copie sur ce disque.")) } else { Ok(l) }
}

pub fn contenu(copie: &str) -> Result<Vec<String>, Souci> {
    lit(&admin(&["sauve-contenu", copie, &qui()], None, None)?)
}

/// Rapporte tout, ou un seul dossier, dans un nouveau dossier : jamais par-dessus.
pub fn rends(copie: &str, dossier: Option<&str>, frein: &Frein) -> Result<PathBuf, Souci> {
    admin(&["sauve-rends", copie, &qui(), dossier.unwrap_or_default()], None, Some(frein)).map(PathBuf::from)
}

/// Le nom du compte.
fn qui() -> String {
    unsafe {
        let p = libc::getpwuid(libc::getuid());
        if p.is_null() { String::new() } else { std::ffi::CStr::from_ptr((*p).pw_name).to_string_lossy().into_owned() }
    }
}

// ------------------------------------------------------------ ce que Givre garde sur ce PC

/// Les états gardés du dossier personnel, du plus récent au plus ancien.
#[derive(Clone, Debug)]
pub struct Histoire {
    points: Vec<(u64, i64, PathBuf)>,
}

impl Histoire {
    /// Quand un fichier est verrouillé par un code, les états d'avant, qui le contiennent encore en
    /// clair, sont fermés : le mot de passe les ouvre pour dix minutes.
    pub fn ouvre() -> Result<Self, Souci> {
        let mut racine = place("GIVRE_VERSIONS", "/home/.snapshots");
        if !racine.is_dir() {
            return Err(souci("Givre ne garde pas encore de versions sur ce PC."));
        }
        if !entre(&racine) {
            racine = pkexec(&outil("givre-historique"), &["montre"], None, None)?.into();
        }
        let mut points: Vec<_> = fs::read_dir(&racine)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let (d, numero) = (e.path(), e.file_name().to_str()?.parse().ok()?);
                let date = fs::metadata(d.join("info.xml")).or_else(|_| fs::metadata(&d)).ok()?.mtime();
                let etat = d.join("snapshot");
                etat.is_dir().then_some((numero, date, etat))
            })
            .collect();
        points.sort_by_key(|p| std::cmp::Reverse(p.0));
        Ok(Self { points })
    }

    /// Le dossier de la personne, comme il était à chaque date.
    pub fn etats(&self) -> Vec<effaces::Etat> {
        let chez = chez();
        let nom = chez.strip_prefix("/home").unwrap_or(&chez);
        let l = self.points.iter().map(|(_, date, d)| effaces::Etat { date: *date, dossier: d.join(nom) });
        l.filter(|e| e.dossier.is_dir()).collect()
    }

    /// Les autres versions d'un fichier ou d'un dossier.
    pub fn versions(&self, chemin: &Path) -> Result<Vec<Version>, Souci> {
        let Ok(place) = chemin.strip_prefix("/home") else {
            return Err(souci("Givre garde les versions des fichiers de ton dossier personnel seulement."));
        };
        let meme = |m: &fs::Metadata| (m.len(), m.mtime());
        let mut vus: Vec<_> = fs::symlink_metadata(chemin).iter().filter(|m| m.is_file()).map(meme).collect();
        let mut l = Vec::new();
        for (numero, date, etat) in &self.points {
            let garde = etat.join(place);
            let Ok(m) = fs::symlink_metadata(&garde) else { continue };
            if m.is_dir() {
                l.push(Version { numero: *numero, date: *date, octets: None, garde });
            } else if m.is_file() && !vus.contains(&meme(&m)) {
                // une ligne pour chaque contenu différent, à la date où il a été écrit
                vus.push(meme(&m));
                l.push(Version { numero: *numero, date: m.mtime(), octets: Some(m.len()), garde });
            }
        }
        Ok(l)
    }
}

fn entre(dossier: &Path) -> bool {
    std::ffi::CString::new(dossier.as_os_str().as_bytes()).is_ok_and(|d| unsafe { libc::access(d.as_ptr(), libc::X_OK | libc::R_OK) } == 0)
}

#[derive(Clone, Debug)]
pub struct Version {
    pub numero: u64,
    pub date: i64,
    /// Rien pour un dossier.
    pub octets: Option<u64>,
    pub garde: PathBuf,
}

/// Le fichier demandé, en entier et sans suivre les liens.
pub fn chemin(t: &OsStr) -> io::Result<PathBuf> {
    let p = std::path::absolute(t)?;
    let mut net = PathBuf::new();
    for c in p.components() {
        if c == std::path::Component::ParentDir { net.pop(); } else { net.push(c); }
    }
    Ok(net)
}

/// Pose une version à côté du fichier d'aujourd'hui, qui ne change pas.
pub fn reprend(v: &Version, chemin: &Path) -> Result<PathBuf, Souci> {
    let nom = chemin.file_name().unwrap_or_default().to_string_lossy();
    let date = Moment::de(v.date).nom();
    let (debut, fin) = match nom.rsplit_once('.') {
        Some((d, f)) if v.octets.is_some() && !d.is_empty() => (d, format!(".{f}")),
        _ => (&*nom, String::new()),
    };
    let dossier = chemin.parent().unwrap_or(Path::new("/"));
    let vers = libre(|k| dossier.join(format!("{debut} (version du {date}){}{fin}", rang(k))));
    pose(&v.garde, &vers)?;
    Ok(vers)
}

/// Remet un fichier effacé à sa place. S'il y a de nouveau quelque chose, il se pose à côté.
pub fn remet(e: &Efface) -> Result<PathBuf, Souci> {
    let vers = chez().join(&e.place);
    let nom = vers.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let fin = vers.extension().map(|f| format!(".{}", f.to_string_lossy())).unwrap_or_default();
    let vers = libre(|k| if k == 1 { vers.clone() } else { vers.with_file_name(format!("{nom} (retrouvé){}{fin}", rang(k - 1))) });
    if let Some(d) = vers.parent() {
        fs::create_dir_all(d).map_err(|_| souci("Son dossier d'avant n'a pas pu être refait."))?;
    }
    pose(&e.garde, &vers)?;
    Ok(vers)
}

fn rang(k: u32) -> String {
    if k == 1 { String::new() } else { format!(" {k}") }
}

/// Le premier nom qui n'existe pas encore.
fn libre(nom: impl Fn(u32) -> PathBuf) -> PathBuf {
    (1..).map(nom).find(|p| fs::symlink_metadata(p).is_err()).unwrap_or_default()
}

/// Une copie exacte : dates, droits, et sans prendre de place quand le disque sait le faire.
fn pose(de: &Path, vers: &Path) -> Result<(), Souci> {
    let s = Command::new("cp").args(["-a", "--reflink=auto", "-T", "--"]).arg(de).arg(vers).stderr(Stdio::null()).status();
    if s.is_ok_and(|s| s.success()) {
        return Ok(());
    }
    let _ = if vers.is_dir() { fs::remove_dir_all(vers) } else { fs::remove_file(vers) };
    Err(souci("La copie n'a pas pu se faire. Vérifie qu'il reste de la place."))
}

// ------------------------------------------------------------ ouvrir

/// Ouvre un fichier ou un dossier avec son application.
pub fn ouvre(p: &Path) {
    detache(Command::new("xdg-open").arg(p));
}

/// Montre un fichier dans son dossier.
pub fn montre(p: &Path) {
    if !detache(Command::new("cosmic-files").arg(p)) {
        ouvre(p.parent().unwrap_or(p));
    }
}

fn detache(c: &mut Command) -> bool {
    c.process_group(0).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().is_ok()
}

/// La fenêtre se ferme pendant un travail : quelqu'un reste pour dire quand il est fini.
pub fn suis(quoi: &str) {
    if let Ok(moi) = std::env::current_exe() {
        detache(Command::new(moi).args(["--suit", quoi]));
    }
}

pub fn attends_et_dis(quoi: &str) {
    let (debut, avant) = (crate::dates::maintenant(), Etat::lit().essai);
    // tant que rien n'a commencé, le mot de passe peut encore se faire attendre
    let (mut rien, mut commence) = (0, false);
    while rien < if commence { 2 } else { 20 } {
        std::thread::sleep(std::time::Duration::from_millis(500));
        rien = if Cours::lit().is_some() { 0 } else { rien + 1 };
        commence |= rien == 0;
    }
    let e = Etat::lit();
    let revenu = || {
        let l = fs::read_dir(chez()).into_iter().flatten().flatten();
        l.filter(|d| d.file_name().to_string_lossy().starts_with("Fichiers retrouvés") && d.metadata().is_ok_and(|m| m.ctime() >= debut)).last()
    };
    let (titre, texte) = match quoi {
        "retour" => match revenu() {
            Some(d) => ("Tes fichiers sont revenus", format!("Ils sont dans « {} ».", d.file_name().to_string_lossy())),
            None => ("Tes fichiers ne sont pas revenus", "Ouvre « Protéger mes fichiers » et recommence.".into()),
        },
        // le mot de passe n'a pas été donné, ou la copie a été arrêtée
        _ if e.essai == avant => return,
        _ if e.reussie == Some(false) => ("La copie n'est pas finie", e.message),
        _ => ("Tes fichiers sont copiés", format!("Sur « {} ». Tu peux débrancher le disque.", e.disque)),
    };
    let _ = Command::new("notify-send").args(["-a", "Protéger mes fichiers", "-i", "org.givre.Protege", titre, &texte]).status();
}

/// « 1,2 Go » : assez précis pour choisir, pas plus.
pub fn taille(octets: u64) -> String {
    let (mut n, mut unite) = (octets as f64, "octets");
    for u in ["ko", "Mo", "Go", "To"] {
        if n < 999.5 {
            break;
        }
        (n, unite) = (n / 1000., u);
    }
    let decimales = usize::from(n < 9.95 && unite != "octets" && unite != "ko" && (n * 10.).round() % 10. != 0.);
    format!("{n:.decimales$} {unite}").replace('.', ",")
}

pub fn nombre(n: u64, un: &str) -> String {
    format!("{n} {un}{}", if n > 1 { "s" } else { "" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tailles() {
        let dit = [0, 999, 1000, 12_345, 3_400_000, 4_000_000, 99_960_000, 1_234_567_890, 8_001_563_222_016].map(taille);
        assert_eq!(dit, ["0 octets", "999 octets", "1 ko", "12 ko", "3,4 Mo", "4 Mo", "100 Mo", "1,2 Go", "8 To"]);
        assert_eq!([nombre(0, "fichier"), nombre(1, "fichier"), nombre(2, "fichier")], ["0 fichier", "1 fichier", "2 fichiers"]);
    }

    #[test]
    fn chemins_nets() {
        assert_eq!(chemin(OsStr::new("/home/max/../lou/./a b")).unwrap(), Path::new("/home/lou/a b"));
    }

    #[test]
    fn versions_et_reprise() {
        let racine = std::env::temp_dir().join(format!("givre-versions-{}", std::process::id()));
        let _ = fs::remove_dir_all(&racine);
        fs::create_dir_all(&racine).unwrap();
        let (garde, chemin) = (racine.join("garde"), racine.join("rapport.final.odt"));
        fs::write(&garde, "avant").unwrap();
        fs::write(&chemin, "après").unwrap();
        let v = Version { numero: 1, date: 0, octets: Some(5), garde };
        let (a, b) = (reprend(&v, &chemin).unwrap(), reprend(&v, &chemin).unwrap());
        let nom = |p: &Path| p.file_name().unwrap().to_string_lossy().into_owned();
        assert!(nom(&a).starts_with("rapport.final (version du 19") && nom(&a).ends_with(").odt"), "{a:?}");
        assert!(nom(&b).ends_with(") 2.odt"), "{b:?}");
        assert_eq!((fs::read_to_string(&a).unwrap(), fs::read_to_string(&chemin).unwrap()), ("avant".into(), "après".into()));
        let absent = Version { garde: racine.join("absent"), ..v };
        assert!(matches!(reprend(&absent, &chemin), Err(Souci::Dit(_))));
        fs::remove_dir_all(&racine).unwrap();
    }
}
