//! Retrouve les fichiers de Windows et les copie dans Givre.
//!
//! Côté Windows il ne fait que lire. Côté Givre il n'écrase jamais rien : un fichier différent
//! du même nom est gardé à côté, sous le nom « photo (Windows).jpg ».

use serde_json::{Value, json};
use std::collections::HashSet;
use std::ffi::{CString, OsStr, OsString};
use std::fmt::Write as _;
use std::fs::{self, File, FileTimes, Metadata, OpenOptions};
use std::io::{self, ErrorKind, Read, Write as _};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Identifiant, nom montré, clé XDG, noms côté Windows, icône.
type Modele = (&'static str, &'static str, &'static str, &'static [&'static str], &'static str);
const DOSSIERS: [Modele; 6] = [
    ("bureau", "Bureau", "DESKTOP", &["Desktop", "Bureau"], "user-desktop"),
    ("documents", "Documents", "DOCUMENTS", &["Documents"], "folder-documents"),
    ("images", "Images", "PICTURES", &["Pictures", "Images"], "folder-pictures"),
    ("videos", "Vidéos", "VIDEOS", &["Videos", "Vidéos"], "folder-videos"),
    ("musique", "Musique", "MUSIC", &["Music", "Musique"], "folder-music"),
    (
        "telechargements",
        "Téléchargements",
        "DOWNLOAD",
        &["Downloads", "Téléchargements"],
        "folder-download",
    ),
];
const MINECRAFT: &str = "AppData/Roaming/.minecraft";
const MINECRAFT_GARDE: [&str; 5] = ["saves", "screenshots", "resourcepacks", "shaderpacks", "schematics"];
const NAVIGATEURS: [(&str, &str); 5] = [
    ("Edge", "AppData/Local/Microsoft/Edge/User Data"),
    ("Chrome", "AppData/Local/Google/Chrome/User Data"),
    ("Brave", "AppData/Local/BraveSoftware/Brave-Browser/User Data"),
    ("Opera", "AppData/Roaming/Opera Software/Opera Stable"),
    ("Opera GX", "AppData/Roaming/Opera Software/Opera GX Stable"),
];
const PAS_DES_PERSONNES: [&str; 6] = [
    "public",
    "default",
    "default user",
    "all users",
    "defaultuser0",
    "wdagutilityaccount",
];
/// Ce que Windows fabrique pour lui-même.
const INUTILES: [&str; 4] = ["desktop.ini", "thumbs.db", "ehthumbs.db", ".ds_store"];
const DOSSIERS_INUTILES: [&str; 8] = [
    "$recycle.bin",
    "system volume information",
    "my music",
    "my pictures",
    "my videos",
    "ma musique",
    "mes images",
    "mes vidéos",
];
const SYSTEMES: [&str; 8] = [
    "vboxsf", "ntfs", "ntfs3", "ntfsplus", "fuseblk", "exfat", "9p", "virtiofs",
];
/// Place laissée libre sur le disque de Givre.
const MARGE: u64 = 512 << 20;

fn chez_soi() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| "/".into(), PathBuf::from)
}

fn minuscules(nom: &OsStr) -> String {
    nom.to_string_lossy().to_lowercase()
}

pub fn taille(octets: u64) -> String {
    for (n, unite) in [(1e9, "Go"), (1e6, "Mo"), (1e3, "Ko")] {
        let v = octets as f64 / n;
        if v >= 1. {
            let texte = if v < 10. { format!("{v:.1}") } else { format!("{v:.0}") };
            let texte = texte.strip_suffix(".0").unwrap_or(&texte).replace('.', ",");
            return format!("{texte} {unite}");
        }
    }
    format!("{octets} octet{}", if octets > 1 { "s" } else { "" })
}

/// « 1 807 fichiers »
pub fn nombre(n: u64, mot: &str) -> String {
    let chiffres = n.to_string();
    let mut texte = String::new();
    for (i, c) in chiffres.chars().enumerate() {
        if i > 0 && (chiffres.len() - i).is_multiple_of(3) {
            texte.push('\u{202f}');
        }
        texte.push(c);
    }
    format!("{texte} {mot}{}", if n > 1 { "s" } else { "" })
}

// ---------------------------------------------------------------- trouver

/// Dossier et système de fichiers de tout ce qui est branché.
fn montages() -> Vec<(PathBuf, String)> {
    let texte = fs::read("/proc/self/mounts").unwrap_or_default();
    texte
        .split(|&o| o == b'\n')
        .filter_map(|ligne| {
            let mut champs = ligne.split(|&o| o == b' ').skip(1);
            let dossier = sans_octal(champs.next()?);
            let genre = String::from_utf8_lossy(champs.next()?).into_owned();
            Some((OsString::from_vec(dossier).into(), genre))
        })
        .collect()
}

/// « Fichiers\040Windows » : le noyau note ainsi les espaces.
fn sans_octal(brut: &[u8]) -> Vec<u8> {
    let mut net = Vec::with_capacity(brut.len());
    let mut i = 0;
    while i < brut.len() {
        let code = (brut[i] == b'\\')
            .then(|| brut.get(i + 1..i + 4))
            .flatten()
            .and_then(|c| std::str::from_utf8(c).ok())
            .and_then(|c| u8::from_str_radix(c, 8).ok());
        net.push(code.unwrap_or(brut[i]));
        i += if code.is_some() { 4 } else { 1 };
    }
    net
}

#[derive(Clone, Debug)]
pub struct Disque {
    pub chemin: String,
    pub nom: String,
    pub octets: u64,
    pub monte: bool,
    /// Protégé par BitLocker, et pas encore ouvert.
    pub protege: bool,
}

/// Les disques de Windows, ouverts ou non.
pub fn disques() -> Vec<Disque> {
    let sortie = Command::new("lsblk")
        .args(["-Jbo", "PATH,FSTYPE,LABEL,SIZE,MOUNTPOINTS"])
        .output();
    let mut trouves = Vec::new();
    if let Ok(v) = sortie
        .map_err(|_| ())
        .and_then(|s| serde_json::from_slice::<Value>(&s.stdout).map_err(|_| ()))
    {
        ajoute_disques(&v["blockdevices"], &mut trouves);
    }
    trouves
}

fn ajoute_disques(liste: &Value, vers: &mut Vec<Disque>) {
    for d in liste.as_array().into_iter().flatten() {
        let genre = d["fstype"].as_str().unwrap_or_default();
        let octets = d["size"].as_u64().unwrap_or_default();
        let enfants = &d["children"];
        let deja_ouvert = enfants
            .as_array()
            .is_some_and(|e| e.iter().any(|e| e["fstype"].is_string()));
        // Les petites partitions sont celles de démarrage et de réparation.
        if ["ntfs", "exfat", "BitLocker"].contains(&genre) && octets > 2_000_000_000 && !deja_ouvert {
            vers.push(Disque {
                chemin: d["path"].as_str().unwrap_or_default().to_owned(),
                nom: d["label"].as_str().unwrap_or("Disque Windows").to_owned(),
                octets,
                monte: d["mountpoints"]
                    .as_array()
                    .is_some_and(|m| m.iter().any(Value::is_string)),
                protege: genre == "BitLocker",
            });
        }
        ajoute_disques(enfants, vers);
    }
}

/// Ouvre un disque de Windows, en lecture seule.
pub fn ouvre(d: &Disque) -> bool {
    Command::new("udisksctl")
        .args(["mount", "-b", &d.chemin, "-o", "ro"])
        .output()
        .is_ok_and(|s| s.status.success())
}

/// Un dossier de Windows, ce qu'il pèse et où il ira.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dossier {
    pub id: &'static str,
    pub nom: &'static str,
    pub icone: &'static str,
    pub depuis: Vec<PathBuf>,
    pub vers: PathBuf,
    /// Garde le nom de chaque dossier copié : « saves » va dans « .minecraft/saves ».
    garde_nom: bool,
    /// Des favoris de navigateurs, et pas des dossiers.
    pub favoris: Vec<(&'static str, PathBuf)>,
    pub fichiers: u64,
    pub octets: u64,
    /// Fichiers qui ne sont que sur Internet (OneDrive, iCloud).
    pub en_ligne: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Personne {
    pub nom: String,
    pub racine: PathBuf,
    pub dossiers: Vec<Dossier>,
}

fn sous_dossiers(racine: &Path) -> Vec<(String, PathBuf)> {
    let mut l: Vec<_> = fs::read_dir(racine)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| (minuscules(&e.file_name()), e.path()))
        .collect();
    l.sort();
    l
}

/// Le dossier de Givre qui correspond, dans la langue du système.
fn dossier_xdg(cle: &str, defaut: &str) -> PathBuf {
    let chez = chez_soi();
    Command::new("xdg-user-dir")
        .arg(cle)
        .output()
        .ok()
        .map(|s| PathBuf::from(OsStr::from_bytes(s.stdout.trim_ascii())))
        .filter(|d| d.is_absolute() && d != &chez)
        .unwrap_or_else(|| chez.join(defaut))
}

/// Ce qui peut être copié depuis le dossier d'une personne.
fn personne(racine: &Path, minimum: usize) -> Option<Personne> {
    let contenu = sous_dossiers(racine);
    // Avec OneDrive, Windows range Bureau, Documents et Images un étage plus bas.
    let onedrive: Vec<_> = contenu
        .iter()
        .filter(|(n, _)| n.starts_with("onedrive"))
        .flat_map(|(_, d)| sous_dossiers(d))
        .collect();
    let mut dossiers = Vec::new();
    for (id, nom, xdg, noms, icone) in DOSSIERS {
        let depuis: Vec<_> = [&contenu, &onedrive]
            .into_iter()
            .flat_map(|l| {
                l.iter()
                    .filter(|(n, _)| noms.iter().any(|x| &x.to_lowercase() == n))
            })
            .map(|(_, d)| d.clone())
            .collect();
        if !depuis.is_empty() {
            dossiers.push(Dossier {
                id,
                nom,
                icone,
                depuis,
                vers: dossier_xdg(xdg, nom),
                ..Dossier::default()
            });
        }
    }
    if dossiers.len() < minimum {
        return None;
    }
    let jeu = racine.join(MINECRAFT);
    let depuis: Vec<_> = MINECRAFT_GARDE.iter().map(|d| jeu.join(d)).filter(|d| d.is_dir()).collect();
    if !depuis.is_empty() {
        dossiers.push(Dossier {
            id: "minecraft",
            nom: "Minecraft",
            icone: "input-gaming",
            depuis,
            vers: chez_soi().join(".minecraft"),
            garde_nom: true,
            ..Dossier::default()
        });
    }
    let favoris: Vec<_> = NAVIGATEURS
        .iter()
        .flat_map(|&(nom, d)| {
            ["Default/Bookmarks", "Bookmarks"].map(|f| (nom, racine.join(d).join(f)))
        })
        .filter(|(_, f)| f.is_file())
        .collect();
    if !favoris.is_empty() {
        dossiers.push(Dossier {
            id: "favoris",
            nom: "Favoris Internet",
            icone: "user-bookmarks",
            vers: dossier_xdg("DOCUMENTS", "Documents"),
            favoris,
            ..Dossier::default()
        });
    }
    Some(Personne {
        nom: racine
            .file_name()
            .map_or_else(|| "Windows".into(), |n| n.to_string_lossy().into_owned()),
        racine: racine.to_owned(),
        dossiers,
    })
}

/// Toutes les personnes de Windows : dans les dossiers donnés, puis sur ce qui est branché.
pub fn personnes(ajoutes: &[PathBuf]) -> Vec<Personne> {
    let mut trouvees: Vec<Personne> = Vec::new();
    let mut vues: Vec<PathBuf> = Vec::new();
    for d in ajoutes {
        cherche(d, 1, &mut vues, &mut trouvees);
    }
    let mut branches = montages();
    branches.retain(|(_, genre)| SYSTEMES.contains(&genre.as_str()));
    // Un dossier partagé dans un autre est déjà compté avec lui.
    branches.sort_by_key(|(d, _)| d.as_os_str().len());
    for (d, _) in branches {
        cherche(&d, 2, &mut vues, &mut trouvees);
    }
    trouvees
}

fn cherche(racine: &Path, minimum: usize, vues: &mut Vec<PathBuf>, vers: &mut Vec<Personne>) {
    let mut essaie = |d: &Path| {
        let Ok(vrai) = d.canonicalize() else {
            return false;
        };
        if vues.iter().any(|v| vrai.starts_with(v)) {
            return true;
        }
        let Some(p) = personne(&vrai, minimum) else {
            return false;
        };
        vues.push(vrai);
        vers.push(p);
        true
    };
    let mut quelqu_un = false;
    for (n, d) in sous_dossiers(racine) {
        if n == "users" || n == "utilisateurs" {
            for (n, d) in sous_dossiers(&d) {
                quelqu_un |= !PAS_DES_PERSONNES.contains(&n.as_str()) && essaie(&d);
            }
        }
    }
    if !quelqu_un {
        essaie(racine);
    }
}

// ---------------------------------------------------------------- mesurer

/// Un fichier sans contenu sur le disque : le lire ne donnerait que des zéros, ou le ferait
/// télécharger par Windows.
fn seulement_en_ligne(chemin: &Path, m: &Metadata) -> bool {
    if m.blocks() != 0 || m.len() == 0 {
        return false;
    }
    // Rappel à la lecture, rappel à l'ouverture, hors ligne.
    attributs_ntfs(chemin).map_or(m.len() > 4096, |a| a & 0x0044_1000 != 0)
}

fn attributs_ntfs(chemin: &Path) -> Option<u32> {
    let chemin = CString::new(chemin.as_os_str().as_bytes()).ok()?;
    let mut valeur = [0u8; 4];
    let lu = unsafe {
        libc::lgetxattr(
            chemin.as_ptr(),
            c"system.ntfs_attrib".as_ptr(),
            valeur.as_mut_ptr().cast(),
            valeur.len(),
        )
    };
    (lu == 4).then(|| u32::from_le_bytes(valeur))
}

fn a_copier(nom: &str) -> bool {
    !(INUTILES.contains(&nom)
        || nom.starts_with("~$")
        || Path::new(nom).extension().is_some_and(|e| e == "lnk")
        // L'image qui a servi à installer Givre pèse 4 Go et ne sert plus.
        || (nom.starts_with("givre-") && nom.ends_with(".iso")))
}

enum Vu<'a> {
    Fichier(&'a Path, &'a Metadata),
    EnLigne,
    Illisible(&'a Path, io::Error),
}

/// Passe sur les fichiers à copier d'un dossier, dans l'ordre des noms. S'arrête à la première erreur
/// rendue par `voit`. Les liens ne sont jamais suivis.
fn parcourt(
    dossier: &Path,
    voit: &mut dyn FnMut(Vu) -> Result<(), String>,
) -> Result<(), String> {
    let mut entrees: Vec<_> = match fs::read_dir(dossier) {
        Ok(l) => l.flatten().map(|e| (minuscules(&e.file_name()), e)).collect(),
        Err(e) => return voit(Vu::Illisible(dossier, e)),
    };
    entrees.sort_by(|a, b| a.0.cmp(&b.0));
    for (nom, e) in entrees {
        let chemin = e.path();
        match e.metadata() {
            Ok(m) if m.is_dir() => {
                if !DOSSIERS_INUTILES.contains(&nom.as_str()) {
                    parcourt(&chemin, voit)?;
                }
            }
            Ok(m) if m.is_file() && a_copier(&nom) => {
                if seulement_en_ligne(&chemin, &m) {
                    voit(Vu::EnLigne)?;
                } else {
                    voit(Vu::Fichier(&chemin, &m))?;
                }
            }
            Ok(_) => {}
            Err(x) => voit(Vu::Illisible(&chemin, x))?,
        }
    }
    Ok(())
}

impl Dossier {
    /// Compte ce qu'il y a à copier.
    pub fn mesure(&mut self) {
        (self.fichiers, self.octets, self.en_ligne) = (0, 0, 0);
        for (_, f) in &self.favoris {
            self.fichiers += 1;
            self.octets += f.metadata().map_or(0, |m| m.len());
        }
        for d in &self.depuis {
            let _ = parcourt(d, &mut |vu| {
                match vu {
                    Vu::Fichier(_, m) => {
                        self.fichiers += 1;
                        self.octets += m.len();
                    }
                    Vu::EnLigne => self.en_ligne += 1,
                    Vu::Illisible(..) => {}
                }
                Ok(())
            });
        }
    }
}

// ---------------------------------------------------------------- copier

/// Où en est la copie.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Suivi {
    pub fait: u64,
    pub total: u64,
    pub dossier: &'static str,
    pub fichier: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bilan {
    pub copies: u64,
    pub deja: u64,
    /// Gardés à côté d'un fichier différent du même nom.
    pub a_cote: u64,
    pub en_ligne: u64,
    pub octets: u64,
    pub rates: Vec<(String, String)>,
}

pub const ARRET: &str = "La copie est arrêtée. Ce qui est déjà copié est gardé.";

impl Bilan {
    /// Ce qui s'est passé, en phrases.
    pub fn phrases(&self) -> Vec<String> {
        let s = |n: u64, un: &str, des: &str| if n > 1 { des.to_owned() } else { un.to_owned() };
        let mut l = vec![match (self.copies, self.deja) {
            (0, 0) => "Il n'y avait rien à copier.".to_owned(),
            (0, _) => "Tout était déjà copié.".to_owned(),
            (n, _) => format!(
                "{} {} ({}).",
                nombre(n, "fichier"),
                s(n, "copié", "copiés"),
                taille(self.octets)
            ),
        }];
        if self.copies > 0 && self.deja > 0 {
            let mot = s(self.deja, "était", "étaient");
            l.push(format!("{} {mot} déjà là.", nombre(self.deja, "fichier")));
        }
        if self.a_cote > 0 {
            let mot = s(self.a_cote, "est gardé", "sont gardés");
            l.push(format!(
                "{} du même nom {mot} à côté, avec « (Windows) » dans le nom.",
                nombre(self.a_cote, "fichier")
            ));
        }
        if self.en_ligne > 0 {
            let mot = s(self.en_ligne, "est", "sont");
            l.push(format!(
                "{} {mot} seulement en ligne (OneDrive, iCloud) : télécharge-les dans Windows, ou ouvre leur site.",
                nombre(self.en_ligne, "fichier")
            ));
        }
        let n = self.rates.len() as u64;
        if n > 0 {
            let mot = s(n, "n'a pas pu être copié", "n'ont pas pu être copiés");
            l.push(format!("{} {mot}.", nombre(n, "fichier")));
        }
        l
    }

    fn note(&self) {
        let etat = std::env::var_os("XDG_STATE_HOME")
            .map_or_else(|| chez_soi().join(".local/state"), PathBuf::from)
            .join("givre");
        let rates: Vec<_> = self.rates.iter().take(500).collect();
        let texte = json!({
            "copies": self.copies, "deja": self.deja, "a_cote": self.a_cote,
            "en_ligne": self.en_ligne, "octets": self.octets, "rates": rates,
        });
        let _ = fs::create_dir_all(&etat)
            .and_then(|()| fs::write(etat.join("importe.json"), format!("{texte:#}\n")));
    }
}

/// Place libre pour cette personne, en octets.
fn place() -> Option<u64> {
    let chez = CString::new(chez_soi().as_os_str().as_bytes()).ok()?;
    let mut s = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    let s = unsafe {
        if libc::statvfs(chez.as_ptr(), s.as_mut_ptr()) != 0 {
            return None;
        }
        s.assume_init()
    };
    Some(s.f_bavail * s.f_frsize)
}

/// Copie ces dossiers. Rend ce qui a été fait, et la raison si tout n'a pas été jusqu'au bout.
pub fn copie(
    dossiers: &mut [Dossier],
    stop: &AtomicBool,
    dit: &mut dyn FnMut(Suivi),
) -> (Bilan, Option<String>) {
    for d in dossiers.iter_mut().filter(|d| d.fichiers + d.en_ligne == 0) {
        d.mesure();
    }
    let total = dossiers.iter().map(|d| d.octets).sum();
    if let Some(libre) = place().filter(|&libre| total + MARGE > libre) {
        let raison = format!(
            "Il faut {}, et il reste {} sur ce disque.",
            taille(total + MARGE),
            taille(libre)
        );
        return (Bilan::default(), Some(raison));
    }
    let mut c = Copie {
        stop,
        dit,
        total,
        fait: 0,
        bilan: Bilan::default(),
        tampon: vec![0; 4 << 20],
        crees: HashSet::new(),
    };
    let fin = dossiers.iter().try_for_each(|d| c.dossier(d));
    // « C'est copié » veut dire : écrit sur le disque, pas en attente dans la mémoire.
    if let Ok(chez) = File::open(chez_soi()) {
        unsafe { libc::syncfs(chez.as_raw_fd()) };
    }
    c.bilan.note();
    (c.bilan, fin.err())
}

struct Copie<'a> {
    stop: &'a AtomicBool,
    dit: &'a mut dyn FnMut(Suivi),
    total: u64,
    fait: u64,
    bilan: Bilan,
    tampon: Vec<u8>,
    crees: HashSet<PathBuf>,
}

/// Pourquoi un fichier n'est pas passé.
enum Rate {
    /// Celui-là seulement : on continue.
    Fichier(String),
    /// Plus rien ne passera.
    Tout(String),
}

impl From<io::Error> for Rate {
    fn from(e: io::Error) -> Self {
        match e.kind() {
            ErrorKind::StorageFull | ErrorKind::QuotaExceeded => Self::Tout(
                "Il n'y a plus de place sur ce disque. Ce qui est déjà copié est gardé.".into(),
            ),
            _ => Self::Fichier(e.to_string()),
        }
    }
}

impl Copie<'_> {
    fn dossier(&mut self, d: &Dossier) -> Result<(), String> {
        for (navigateur, fichier) in &d.favoris {
            self.favoris(d, navigateur, fichier);
        }
        for racine in &d.depuis {
            let mut vers = d.vers.clone();
            if d.garde_nom {
                vers.extend(racine.file_name());
            }
            parcourt(racine, &mut |vu| {
                if self.stop.load(Ordering::Relaxed) {
                    return Err(ARRET.into());
                }
                let (source, raison) = match vu {
                    Vu::EnLigne => {
                        self.bilan.en_ligne += 1;
                        return Ok(());
                    }
                    Vu::Fichier(source, m) => {
                        let relatif = source.strip_prefix(racine).unwrap_or(source);
                        let fait = self.fait;
                        let r = self.fichier(d.nom, source, m, &vers.join(relatif));
                        self.fait = fait + m.len();
                        match r {
                            Ok(()) => return Ok(()),
                            Err(Rate::Tout(raison)) => return Err(raison),
                            Err(Rate::Fichier(raison)) => (source, raison),
                        }
                    }
                    Vu::Illisible(source, e) => (source, e.to_string()),
                };
                self.bilan.rates.push((source.display().to_string(), raison));
                // Clé USB retirée, ou dossier partagé coupé : inutile d'essayer les suivants.
                if racine.is_dir() {
                    Ok(())
                } else {
                    Err("Le disque de Windows n'est plus là. Rebranche-le et recommence : ce qui est déjà copié est gardé.".into())
                }
            })?;
        }
        Ok(())
    }

    fn fichier(&mut self, nom: &'static str, source: &Path, m: &Metadata, voulu: &Path) -> Result<(), Rate> {
        let affiche = source.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let mut suivi = Suivi {
            fait: self.fait,
            total: self.total,
            dossier: nom,
            fichier: affiche,
        };
        (self.dit)(suivi.clone());
        let mut noms = noms(voulu);
        // Le même fichier, déjà copié une fois ?
        let mut but = loop {
            let c = noms.next().unwrap_or_default();
            match c.symlink_metadata() {
                Ok(la) if pareil(&la, m) => {
                    self.bilan.deja += 1;
                    return Ok(());
                }
                Ok(_) => {}
                Err(_) => break c,
            }
        };
        let parent = voulu.parent().unwrap_or(voulu);
        if self.crees.insert(parent.to_owned()) {
            fs::create_dir_all(parent)?;
        }

        // Un nom de passage : jamais de fichier à moitié copié sous son vrai nom.
        let passage = Passage(parent.join(format!(".givre-{}.part", std::process::id())));
        let mut entree = File::open(source)?;
        let mut sortie = OpenOptions::new().write(true).create(true).truncate(true).open(&passage.0)?;
        let mut copie = 0;
        loop {
            if self.stop.load(Ordering::Relaxed) {
                return Err(Rate::Tout(ARRET.into()));
            }
            let n = match entree.read(&mut self.tampon) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => return Err(Rate::Fichier(e.to_string())),
            };
            sortie.write_all(&self.tampon[..n])?;
            copie += n as u64;
            suivi.fait = self.fait + copie.min(m.len());
            (self.dit)(suivi.clone());
        }
        if copie != m.len() {
            return Err(Rate::Fichier("il a changé pendant la copie".into()));
        }
        if let Ok(date) = m.modified() {
            sortie.set_times(FileTimes::new().set_modified(date))?;
        }
        drop(sortie);
        // Quelqu'un a pu créer ce nom entre-temps : on prend alors le suivant.
        while let Err(e) = renomme(&passage.0, &but) {
            if e.kind() != ErrorKind::AlreadyExists {
                return Err(e.into());
            }
            but = noms.next().unwrap_or_default();
        }
        self.bilan.copies += 1;
        self.bilan.octets += copie;
        if but != voulu {
            self.bilan.a_cote += 1;
        }
        Ok(())
    }

    fn favoris(&mut self, d: &Dossier, navigateur: &str, fichier: &Path) {
        let ecrit = || -> Result<Option<u64>, String> {
            let brut = fs::read(fichier).map_err(|e| e.to_string())?;
            let lu = serde_json::from_slice(&brut).map_err(|e| e.to_string())?;
            let Some(page) = page_de_favoris(&lu) else {
                return Ok(None);
            };
            fs::create_dir_all(&d.vers).map_err(|e| e.to_string())?;
            for c in noms(&d.vers.join(format!("Favoris Internet ({navigateur}).html"))) {
                match OpenOptions::new().write(true).create_new(true).open(&c) {
                    Ok(mut f) => {
                        f.write_all(page.as_bytes()).map_err(|e| e.to_string())?;
                        return Ok(Some(page.len() as u64));
                    }
                    Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                        if fs::read(&c).is_ok_and(|b| b == page.as_bytes()) {
                            return Ok(Some(0));
                        }
                    }
                    Err(e) => return Err(e.to_string()),
                }
            }
            Ok(None)
        };
        match ecrit() {
            Ok(None) => {}
            Ok(Some(0)) => self.bilan.deja += 1,
            Ok(Some(n)) => {
                self.bilan.copies += 1;
                self.bilan.octets += n;
            }
            Err(raison) => self.bilan.rates.push((fichier.display().to_string(), raison)),
        }
        self.fait += fichier.metadata().map_or(0, |m| m.len());
    }
}

/// Le fichier de passage disparaît s'il n'a pas reçu son vrai nom.
struct Passage(PathBuf);

impl Drop for Passage {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// « photo.jpg », puis « photo (Windows).jpg », « photo (Windows 2).jpg »…
fn noms(voulu: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    let voulu = voulu.to_owned();
    (0..).map(move |n| {
        if n == 0 {
            return voulu.clone();
        }
        let mut nom = voulu.file_stem().unwrap_or_default().to_owned();
        nom.push(if n == 1 { " (Windows)".to_owned() } else { format!(" (Windows {n})") });
        if let Some(e) = voulu.extension() {
            nom.push(".");
            nom.push(e);
        }
        voulu.with_file_name(nom)
    })
}

/// Même taille et même date, à deux secondes près (la finesse de certains disques).
fn pareil(la: &Metadata, m: &Metadata) -> bool {
    let ecart = match (la.modified(), m.modified()) {
        (Ok(a), Ok(b)) => a.duration_since(b).unwrap_or_else(|e| e.duration()),
        _ => return false,
    };
    la.is_file() && la.len() == m.len() && ecart <= Duration::from_secs(2)
}

/// Donne son vrai nom à un fichier, sans jamais en remplacer un autre.
fn renomme(de: &Path, vers: &Path) -> io::Result<()> {
    let c = |p: &Path| CString::new(p.as_os_str().as_bytes()).map_err(io::Error::from);
    let (d, v) = (c(de)?, c(vers)?);
    let r = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            d.as_ptr(),
            libc::AT_FDCWD,
            v.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if r == 0 {
        return Ok(());
    }
    let e = io::Error::last_os_error();
    match e.raw_os_error() {
        // Ce système de fichiers ne sait pas le faire en un geste.
        Some(libc::EINVAL | libc::ENOSYS | libc::ENOTSUP) => {
            if vers.symlink_metadata().is_ok() {
                return Err(ErrorKind::AlreadyExists.into());
            }
            fs::rename(de, vers)
        }
        _ => Err(e),
    }
}

/// Les favoris d'un navigateur de la famille de Chrome, en une page que tous les navigateurs savent lire.
fn page_de_favoris(lu: &Value) -> Option<String> {
    fn net(v: &Value) -> String {
        let t = v.as_str().unwrap_or_default();
        t.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
    }
    fn ecrit(n: &Value, vers: &mut String) {
        if n["type"] == "url" {
            let _ = writeln!(vers, "<DT><A HREF=\"{}\">{}</A>", net(&n["url"]), net(&n["name"]));
        } else if let Some(enfants) = n["children"].as_array().filter(|e| !e.is_empty()) {
            let _ = writeln!(vers, "<DT><H3>{}</H3>\n<DL><p>", net(&n["name"]));
            enfants.iter().for_each(|e| ecrit(e, vers));
            vers.push_str("</DL><p>\n");
        }
    }
    let mut corps = String::new();
    for n in lu["roots"].as_object()?.values() {
        ecrit(n, &mut corps);
    }
    (!corps.is_empty()).then(|| {
        format!(
            "<!DOCTYPE NETSCAPE-Bookmark-file-1>\n<META HTTP-EQUIV=\"Content-Type\" CONTENT=\"text/html; charset=UTF-8\">\n<TITLE>Favoris</TITLE>\n<H1>Favoris</H1>\n<DL><p>\n{corps}</DL><p>\n"
        )
    })
}

// ---------------------------------------------------------------- vérifier

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::SystemTime;

    struct Essai(PathBuf);
    impl Essai {
        fn new(nom: &str) -> Self {
            let d = std::env::temp_dir().join(format!("givre-importe-{nom}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&d);
            fs::create_dir_all(&d).unwrap();
            Self(d.canonicalize().unwrap())
        }
        fn ecrit(&self, chemin: &str, texte: &str) -> PathBuf {
            let c = self.0.join(chemin);
            fs::create_dir_all(c.parent().unwrap()).unwrap();
            fs::write(&c, texte).unwrap();
            let date = SystemTime::UNIX_EPOCH + Duration::from_secs(1_600_000_000);
            File::options().write(true).open(&c).unwrap().set_modified(date).unwrap();
            c
        }
        fn dossier(&self, depuis: &str, vers: &str) -> Dossier {
            Dossier {
                nom: "Documents",
                depuis: vec![self.0.join(depuis)],
                vers: self.0.join(vers),
                ..Dossier::default()
            }
        }
    }
    impl Drop for Essai {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn lance(d: &Dossier) -> (Bilan, Option<String>) {
        copie(&mut [d.clone()], &AtomicBool::new(false), &mut |_| {})
    }

    #[test]
    fn copie_sans_rien_ecraser() {
        let e = Essai::new("copie");
        for f in ["a.txt", "sous/é t.txt", "desktop.ini", "Lien.lnk", "~$a.docx", "givre-0.3.iso"] {
            e.ecrit(&format!("w/{f}"), "windows");
        }
        std::os::unix::fs::symlink("/etc/passwd", e.0.join("w/lien")).unwrap();
        e.ecrit("g/a.txt", "le mien, différent");
        let d = e.dossier("w", "g");
        let (b, raison) = lance(&d);
        assert_eq!((b.copies, b.deja, b.a_cote, b.rates.len()), (2, 0, 1, 0), "{raison:?}");
        assert_eq!(raison, None);
        assert_eq!(fs::read_to_string(e.0.join("g/a.txt")).unwrap(), "le mien, différent");
        let copie = e.0.join("g/a (Windows).txt");
        assert_eq!(fs::read_to_string(&copie).unwrap(), "windows");
        assert_eq!(fs::read_to_string(e.0.join("g/sous/é t.txt")).unwrap(), "windows");
        let date = |c: &Path| c.metadata().unwrap().modified().unwrap();
        assert_eq!(date(&copie), date(&e.0.join("w/a.txt")));
        assert_eq!(fs::read_dir(e.0.join("g")).unwrap().count(), 3);

        // Une deuxième fois : rien de neuf, et rien en double.
        let (b, _) = lance(&d);
        assert_eq!((b.copies, b.deja), (0, 2));
        assert_eq!(b.phrases(), ["Tout était déjà copié."]);
        assert_eq!(fs::read_dir(e.0.join("g")).unwrap().count(), 3);

        // Un troisième fichier différent du même nom.
        fs::write(e.0.join("w/a.txt"), "windows, plus tard").unwrap();
        assert_eq!(lance(&d).0.a_cote, 1);
        assert!(e.0.join("g/a (Windows 2).txt").exists());
    }

    #[test]
    fn arret_sans_reste() {
        let e = Essai::new("arret");
        e.ecrit("w/a.txt", "un");
        let (b, raison) = copie(&mut [e.dossier("w", "g")], &AtomicBool::new(true), &mut |_| {});
        assert_eq!((b.copies, raison.as_deref()), (0, Some(ARRET)));
        assert!(!e.0.join("g").exists());
    }

    #[test]
    fn dossier_illisible_ou_parti() {
        let e = Essai::new("parti");
        let (b, raison) = lance(&e.dossier("absent", "g"));
        assert_eq!((b.copies, b.rates.len()), (0, 1));
        assert!(raison.unwrap().contains("n'est plus là"));
    }

    #[test]
    fn trouve_les_personnes() {
        let e = Essai::new("trouve");
        for f in [
            "d/Users/Léa/Desktop/a", "d/Users/Léa/OneDrive/Documents/b", "d/Users/Léa/Documents/c",
            "d/Users/Léa/AppData/Roaming/.minecraft/saves/Monde/level.dat",
            "d/Users/Public/Desktop/x", "d/Users/Public/Documents/x",
            "cle/Images/i", "autre/Photos/i",
        ] {
            e.ecrit(f, "x");
        }
        let l = personnes(&[e.0.join("d"), e.0.join("cle"), e.0.join("autre"), e.0.join("d/Users/Léa")]);
        let l: Vec<_> = l.iter().filter(|p| p.racine.starts_with(&e.0)).collect();
        assert_eq!(l.iter().map(|p| p.nom.as_str()).collect::<Vec<_>>(), ["Léa", "cle"]);
        let ids: Vec<_> = l[0].dossiers.iter().map(|d| (d.id, d.depuis.len())).collect();
        assert_eq!(ids, [("bureau", 1), ("documents", 2), ("minecraft", 1)]);
        let mut jeu = l[0].dossiers[2].clone();
        jeu.vers = e.0.join("g");
        assert_eq!(lance(&jeu).0.copies, 1);
        assert!(e.0.join("g/saves/Monde/level.dat").exists());
    }

    #[test]
    fn fichier_seulement_en_ligne() {
        let e = Essai::new("ligne");
        e.ecrit("w/la.txt", "la");
        File::create(e.0.join("w/ailleurs.jpg")).unwrap().set_len(1 << 20).unwrap();
        let mut d = e.dossier("w", "g");
        d.mesure();
        assert_eq!((d.fichiers, d.octets, d.en_ligne), (1, 2, 1));
        let (b, _) = lance(&d);
        assert_eq!((b.copies, b.en_ligne), (1, 1));
        assert!(!e.0.join("g/ailleurs.jpg").exists());
    }

    #[test]
    fn favoris_en_une_page() {
        let e = Essai::new("favoris");
        let f = e.ecrit("Bookmarks", r#"{"roots":{"bookmark_bar":{"type":"folder","name":"Barre","children":[{"type":"url","name":"A & <B>","url":"https://exemple.fr/?a=1&b=2"}]},"other":{"type":"folder","name":"Vide","children":[]}}}"#);
        let mut d = e.dossier("w", "g");
        d.depuis.clear();
        d.favoris = vec![("Edge", f)];
        assert_eq!(lance(&d).0.copies, 1);
        assert_eq!(lance(&d).0.deja, 1);
        let page = fs::read_to_string(e.0.join("g/Favoris Internet (Edge).html")).unwrap();
        assert!(page.contains(r#"<DT><A HREF="https://exemple.fr/?a=1&amp;b=2">A &amp; &lt;B&gt;</A>"#));
        assert!(page.contains("Barre") && !page.contains("Vide"));
    }

    #[test]
    fn disques_de_windows() {
        let v = json!([{"path":"/dev/sda","fstype":null,"size":1e12 as u64,"children":[
            {"path":"/dev/sda1","fstype":"vfat","size":104_857_600_u64},
            {"path":"/dev/sda3","fstype":"ntfs","label":"Windows","size":900_000_000_000_u64,"mountpoints":[null]},
            {"path":"/dev/sda4","fstype":"ntfs","size":700_000_000_u64},
            {"path":"/dev/sda5","fstype":"BitLocker","size":900_000_000_000_u64,"mountpoints":[null]},
            {"path":"/dev/sda6","fstype":"BitLocker","size":900_000_000_000_u64,"children":[
                {"path":"/dev/mapper/x","fstype":"ntfs","size":900_000_000_000_u64,"mountpoints":["/run/media/x"]}]}
        ]}]);
        let mut l = Vec::new();
        ajoute_disques(&v, &mut l);
        let l: Vec<_> = l.iter().map(|d| (d.chemin.as_str(), d.monte, d.protege)).collect();
        assert_eq!(l, [("/dev/sda3", false, false), ("/dev/sda5", false, true), ("/dev/mapper/x", true, false)]);
    }

    #[test]
    fn textes() {
        assert_eq!(taille(3_884_433_408), "3,9 Go");
        assert_eq!(taille(10_000_000), "10 Mo");
        assert_eq!(taille(2_000), "2 Ko");
        assert_eq!(taille(1), "1 octet");
        assert_eq!(nombre(1_807, "fichier"), "1\u{202f}807 fichiers");
        assert_eq!(nombre(1, "fichier"), "1 fichier");
        assert_eq!(sans_octal(br"/home/x/Fichiers\040Windows\134"), br"/home/x/Fichiers Windows\");
        let n: Vec<_> = noms(Path::new("/x/a.tar.gz")).take(3).collect();
        assert_eq!(n, ["/x/a.tar.gz", "/x/a.tar (Windows).gz", "/x/a.tar (Windows 2).gz"].map(PathBuf::from));
    }
}
