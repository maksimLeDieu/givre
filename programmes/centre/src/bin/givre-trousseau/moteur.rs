//! Ce qui touche au chiffrement passe par `keepassxc-cli` : rien n'est écrit ici.
//!
//! Un mot de passe ne va jamais dans les arguments d'une commande (tout le PC les voit) ni dans un fichier :
//! seulement dans un tuyau ou dans la mémoire (memfd).

use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub type Resultat<T> = Result<T, String>;

pub fn dit(quoi: &str, e: impl std::fmt::Display) -> String {
    format!("{quoi} ({e})")
}

/// Un texte effacé de la mémoire quand il ne sert plus.
#[derive(Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Secret(pub String);

impl Drop for Secret {
    fn drop(&mut self) {
        efface(&mut self.0);
    }
}
impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("…")
    }
}
impl std::ops::Deref for Secret {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0
    }
}
impl From<String> for Secret {
    fn from(s: String) -> Self {
        Self(s)
    }
}
impl From<&str> for Secret {
    fn from(s: &str) -> Self {
        Self(s.into())
    }
}

pub fn efface(s: &mut String) {
    // SAFETY : des zéros sont de l'UTF-8 ; `explicit_bzero` n'est jamais retiré par le compilateur.
    unsafe { libc::explicit_bzero(s.as_mut_ptr().cast(), s.len()) };
    s.clear();
}

pub fn maison() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| "/".into(), PathBuf::from)
}

pub fn dossier(variable: &str, defaut: &str) -> PathBuf {
    std::env::var_os(variable).map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| maison().join(defaut))
}

/// Un dossier de la personne (Documents, Téléchargements), sous le nom qu'il a chez elle.
pub fn dossier_personnel(nom: &str, defaut: &str) -> PathBuf {
    let reglage = fs::read_to_string(dossier("XDG_CONFIG_HOME", ".config").join("user-dirs.dirs")).unwrap_or_default();
    reglage
        .lines()
        .find_map(|l| l.strip_prefix(&format!("XDG_{nom}_DIR="))?.trim_matches('"').strip_prefix("$HOME/").map(str::to_owned))
        .filter(|d| !d.is_empty())
        .map_or_else(|| maison().join(defaut), |d| maison().join(d))
}

/// Un dossier que les autres comptes du PC ne peuvent pas lire.
pub fn dossier_prive(d: &Path) -> Resultat<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(d).map_err(|e| dit("Je n'ai pas pu créer le dossier", e))
}

/// Le dossier de la session, en mémoire vive, fermé aux autres comptes.
pub fn session() -> Resultat<PathBuf> {
    let base = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|p| p.is_absolute());
    let d = base.ok_or("Ta session n'a pas de dossier à elle")?.join("givre-trousseau");
    dossier_prive(&d)?;
    Ok(d)
}

/// Un hasard donné par le noyau.
pub fn hasard<const N: usize>() -> Resultat<[u8; N]> {
    let mut o = [0_u8; N];
    // SAFETY : le tampon a la taille annoncée ; moins de 256 octets sont toujours rendus en une fois.
    let n = unsafe { libc::getrandom(o.as_mut_ptr().cast(), N, 0) };
    if usize::try_from(n) == Ok(N) { Ok(o) } else { Err("Le hasard du système ne répond pas".into()) }
}

/// Un nombre au hasard sous `n`, sans favoriser les premiers.
pub fn tire(n: usize) -> Resultat<usize> {
    loop {
        let x = usize::from(u16::from_le_bytes(hasard()?));
        if x < 65536 / n * n {
            return Ok(x % n);
        }
    }
}

pub fn neuf(p: &Path, contenu: &[u8]) -> io::Result<()> {
    let _ = fs::remove_file(p);
    let mut f = OpenOptions::new().write(true).create_new(true).mode(0o600).open(p)?;
    f.write_all(contenu)?;
    f.sync_all()
}

/// Un fichier de travail, effacé quoi qu'il arrive.
pub struct Brouillon(pub PathBuf);
impl Drop for Brouillon {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Le met à sa place d'un coup : il y a toujours l'ancien entier, ou le nouveau entier.
pub fn remplace(neuf: &Path, place: &Path) -> io::Result<()> {
    File::open(neuf)?.sync_all()?;
    fs::rename(neuf, place)?;
    File::open(place.parent().unwrap_or(Path::new("/")))?.sync_all()
}

pub fn texte(p: &Path) -> Resultat<&str> {
    p.to_str().ok_or_else(|| "Le nom de ce dossier contient des signes que je ne sais pas lire".into())
}

/// Un fichier qui n'existe qu'en mémoire, à donner à une commande.
pub fn en_memoire(contenu: &str) -> Resultat<File> {
    // SAFETY : le nom est une chaîne C ; le descripteur rendu n'appartient qu'à nous.
    let n = unsafe { libc::memfd_create(c"trousseau".as_ptr(), libc::MFD_CLOEXEC) };
    if n < 0 {
        return Err(dit("Pas assez de mémoire", io::Error::last_os_error()));
    }
    // SAFETY : juste au-dessus.
    let mut f = unsafe { File::from_raw_fd(n) };
    f.write_all(contenu.as_bytes()).map_err(|e| dit("Pas assez de mémoire", e))?;
    Ok(f)
}

pub struct Sortie {
    pub bon: bool,
    pub dit: Secret,
    pub erreur: String,
}

/// Une commande de KeePassXC, avec ces lignes sur son entrée.
pub fn commande(arguments: &[&str], lignes: &[&str], herite: Option<&File>) -> Resultat<Sortie> {
    let mut c = Command::new("keepassxc-cli");
    c.args(arguments).env("LC_ALL", "C.UTF-8").env("QT_QPA_PLATFORM", "offscreen");
    c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let n = herite.map(AsRawFd::as_raw_fd);
    // SAFETY : seuls `prctl` et `fcntl` sont appelés entre fork et exec.
    unsafe {
        c.pre_exec(move || {
            // Pas d'image de sa mémoire sur le disque s'il plante.
            let rien = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
            libc::setrlimit(libc::RLIMIT_CORE, &rien);
            match n {
                Some(n) if libc::fcntl(n, libc::F_SETFD, 0) == -1 => Err(io::Error::last_os_error()),
                _ => Ok(()),
            }
        });
    }
    let mut enfant = c.spawn().map_err(|e| dit("Le moteur du trousseau (KeePassXC) ne répond pas", e))?;
    if let Some(mut entree) = enfant.stdin.take() {
        for l in lignes {
            // Un programme qui s'arrête tôt ferme le tuyau : son code de retour le dira.
            let _ = entree.write_all(l.as_bytes()).and_then(|()| entree.write_all(b"\n"));
        }
    }
    let s = enfant.wait_with_output().map_err(|e| dit("Le moteur du trousseau s'est arrêté", e))?;
    let erreur = String::from_utf8_lossy(&s.stderr);
    let erreur = erreur.lines().filter(|l| !l.starts_with("Enter password") && !l.starts_with("Repeat password")).collect::<Vec<_>>().join(" ").trim().to_owned();
    let mut brut = s.stdout;
    let lu = std::str::from_utf8(&brut).map(Secret::from);
    // SAFETY : le tampon est à nous.
    unsafe { libc::explicit_bzero(brut.as_mut_ptr().cast(), brut.len()) };
    Ok(Sortie { bon: s.status.success(), dit: lu.map_err(|e| dit("Réponse illisible du moteur", e))?, erreur })
}

/// Combien d'essais il faudrait pour deviner ce mot de passe, en bits.
pub fn force(mot: &str) -> f64 {
    if mot.is_empty() {
        return 0.;
    }
    commande(&["estimate"], &[mot], None)
        .ok()
        .and_then(|s| s.dit.split("Entropy").nth(1)?.split_whitespace().next()?.parse().ok())
        .unwrap_or(0.)
}
