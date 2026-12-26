//! Le travail : un nouveau fichier à côté de l'original, jamais par-dessus.
//!
//! Tout s'écrit d'abord sous un nom caché, puis prend son vrai nom d'un coup. Arrêter tue les programmes
//! lancés et efface ce qu'ils ont commencé.

use crate::fichiers::{self, Fichier, Genre, extension, taille};
use crate::pdf;
use crate::reglages::{self, Mode, Plan};
use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, ErrorKind};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pour {
    Discord,
    Courriel,
    Libre,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Choix {
    /// Moins de tant d'octets ; le début seulement, en secondes, s'il le faut.
    Limite(u64, Pour, Option<f64>),
    Mp4,
    Mp3,
    Gif,
    Jpg,
    Png,
    Webp,
    ImageLegere,
    SonLeger,
    Wav,
    Flac,
    /// Chaque document devient un PDF.
    Pdf,
    /// Tout dans un seul PDF.
    UnPdf,
    PdfLeger,
    PdfImages,
}

#[derive(Clone, Debug, Default)]
pub struct Suivi {
    /// De 0 à 1, `None` quand le programme ne dit rien.
    pub part: Option<f32>,
    pub reste: Option<Duration>,
    pub numero: usize,
    pub nombre: usize,
    pub nom: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bilan {
    pub sorties: Vec<PathBuf>,
    pub avant: u64,
    pub apres: u64,
    /// Le dossier d'origine refusait l'écriture : c'est dans Téléchargements.
    pub ailleurs: bool,
    /// Les fichiers qui n'ont pas marché, et pourquoi.
    pub rates: Vec<(String, String)>,
    /// Déjà assez légers : laissés comme ils sont.
    pub intacts: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Souci {
    Arrete,
    Rate(String),
}
use Souci::{Arrete, Rate};
type Fait<T> = Result<T, Souci>;

const PLUS_DE_PLACE: &str = "Il n'y a plus de place sur ce disque. Libère de la place, puis réessaie.";
const ABIME: &str = "Je n'arrive pas à lire ce fichier : il est abîmé ou incomplet.";
const PROTEGE: &str = "Ce fichier est protégé par un mot de passe. Enlève-le d'abord, puis réessaie.";

impl From<io::Error> for Souci {
    fn from(e: io::Error) -> Self {
        eprintln!("{e}");
        Rate(match e.kind() {
            ErrorKind::StorageFull | ErrorKind::QuotaExceeded => PLUS_DE_PLACE.into(),
            ErrorKind::NotFound => "Ce fichier n'est plus là. Il a été déplacé ou effacé.".into(),
            ErrorKind::PermissionDenied => "Je n'ai pas le droit de lire ce fichier.".into(),
            _ => "Le disque n'a pas répondu comme prévu. Réessaie.".into(),
        })
    }
}

pub fn present(programme: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(programme).is_file()))
}

fn cache() -> PathBuf {
    let base = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).filter(|p| p.is_absolute());
    base.unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_else(|| "/tmp".into())).join(".cache")).join("givre/convertir")
}

/// Un dossier à nous pour les fichiers de travail. Il part avec nous.
pub struct Atelier(PathBuf);

impl Atelier {
    pub fn ouvre(genre: &str) -> io::Result<Self> {
        let base = cache();
        fs::create_dir_all(&base)?;
        // ce qu'une coupure de courant a laissé
        for e in fs::read_dir(&base)?.flatten() {
            let nom = e.file_name().to_string_lossy().into_owned();
            let vivant = nom.split('-').next().is_some_and(|p| Path::new("/proc").join(p).is_dir());
            if !vivant {
                let _ = fs::remove_dir_all(e.path());
            }
        }
        let d = base.join(format!("{}-{genre}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir(&d)?;
        Ok(Self(d))
    }

    pub fn dans(&self, nom: &str) -> PathBuf {
        self.0.join(nom)
    }

    /// Un lien au nom simple : ni « : », ni « % », ni guillemet, ni tiret n'arrive jusqu'aux programmes.
    fn entree(&self, f: &Fichier) -> io::Result<PathBuf> {
        let e = extension(&f.chemin);
        let simple = !e.is_empty() && e.len() < 8 && e.bytes().all(|c| c.is_ascii_alphanumeric());
        let l = self.dans(&if simple { format!("entree.{e}") } else { "entree".into() });
        let _ = fs::remove_file(&l);
        std::os::unix::fs::symlink(fs::canonicalize(&f.chemin)?, &l)?;
        Ok(l)
    }
}

/// À la fermeture : plus aucun dossier de travail de ce programme.
pub fn menage() {
    let moi = format!("{}-", std::process::id());
    for e in fs::read_dir(cache()).into_iter().flatten().flatten() {
        if e.file_name().to_string_lossy().starts_with(&moi) {
            let _ = fs::remove_dir_all(e.path());
        }
    }
}

impl Drop for Atelier {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Un fichier caché dans le dossier d'arrivée. Il disparaît si rien ne l'a validé.
struct Provisoire {
    chemin: PathBuf,
    dossier: PathBuf,
    ailleurs: bool,
}

impl Provisoire {
    /// À côté de l'original, ou dans Téléchargements quand ce dossier refuse l'écriture.
    fn nouveau(original: &Path, ext: &str) -> io::Result<Self> {
        let parent = original.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let mut souci = None;
        for (dossier, ailleurs) in [(parent.to_path_buf(), false), (telechargements(), true)] {
            if ailleurs {
                let _ = fs::create_dir_all(&dossier);
            }
            let point = if ext.is_empty() { "" } else { "." };
            let chemin = dossier.join(format!(".givre-convertir-{}{point}{ext}", std::process::id()));
            // un vrai essai : les droits affichés d'un dossier partagé ne veulent rien dire
            let essai = if ext.is_empty() {
                fs::create_dir(&chemin)
            } else {
                OpenOptions::new().write(true).create(true).truncate(true).open(&chemin).map(drop)
            };
            match essai {
                Ok(()) => return Ok(Self { chemin, dossier, ailleurs }),
                Err(e) => souci = Some(e),
            }
        }
        Err(souci.unwrap_or_else(|| ErrorKind::PermissionDenied.into()))
    }

    /// Donne son vrai nom au fichier. La place est réservée avant : rien n'est jamais écrasé.
    fn valide(self, original: &OsStr, precision: &str, ext: &str) -> io::Result<PathBuf> {
        let dossier = self.chemin.is_dir();
        for n in 1..10_000 {
            let cible = self.dossier.join(fichiers::nom(original, precision, ext, n));
            let place = if dossier {
                fs::create_dir(&cible)
            } else {
                OpenOptions::new().write(true).create_new(true).open(&cible).map(drop)
            };
            match place {
                Ok(()) => {}
                Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
            if let Err(e) = fs::rename(&self.chemin, &cible) {
                let _ = if dossier { fs::remove_dir(&cible) } else { fs::remove_file(&cible) };
                return Err(e);
            }
            return Ok(cible);
        }
        Err(ErrorKind::AlreadyExists.into())
    }
}

impl Drop for Provisoire {
    fn drop(&mut self) {
        if self.chemin.is_dir() {
            let _ = fs::remove_dir_all(&self.chemin);
        } else {
            let _ = fs::remove_file(&self.chemin);
        }
    }
}

fn telechargements() -> PathBuf {
    let chez = PathBuf::from(std::env::var_os("HOME").unwrap_or_else(|| "/".into()));
    let dit = Command::new("xdg-user-dir").arg("DOWNLOAD").output().ok();
    let dit = dit.map(|s| PathBuf::from(String::from_utf8_lossy(&s.stdout).trim())).filter(|p| p.is_absolute() && *p != chez);
    dit.unwrap_or_else(|| chez.join("Téléchargements"))
}

fn poids(p: &Path) -> u64 {
    match fs::metadata(p) {
        Ok(m) if m.is_dir() => fs::read_dir(p).into_iter().flatten().flatten().map(|e| poids(&e.path())).sum(),
        Ok(m) => m.len(),
        Err(_) => 0,
    }
}

// ---------------------------------------------------------------- lancer

/// Priorité basse, pour que le bureau reste fluide, et un groupe à lui : l'arrêter arrête aussi ses enfants.
fn commande(programme: &str) -> Command {
    let mut c = Command::new(programme);
    c.stdin(Stdio::null()).process_group(0).env("VIPS_WARNING", "0");
    unsafe {
        c.pre_exec(|| {
            libc::setpriority(libc::PRIO_PROCESS, 0, 15);
            // le disque : seulement quand personne d'autre ne s'en sert
            libc::syscall(libc::SYS_ioprio_set, 1, 0, 3 << 13);
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
            Ok(())
        });
    }
    c
}

fn tue(e: &mut Child) {
    unsafe { libc::kill(-(e.id() as i32), libc::SIGKILL) };
    let _ = e.wait();
}

pub struct Travail<'a> {
    pub stop: &'a AtomicBool,
    pub dit: &'a mut dyn FnMut(Suivi),
    pub suivi: Suivi,
    pub atelier: &'a Atelier,
    /// Le début de ce fichier, et la part déjà faite des autres.
    debut: Instant,
}

impl Travail<'_> {
    fn arrete(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// `part` : l'avancement de ce fichier, de 0 à 1.
    fn avance(&mut self, part: Option<f64>) {
        let s = &mut self.suivi;
        s.part = part.map(|p| ((s.numero.saturating_sub(1) as f64 + p.clamp(0., 1.)) / s.nombre.max(1) as f64) as f32);
        let passe = self.debut.elapsed().as_secs_f64();
        s.reste = s.part.filter(|p| *p > 0.02 && passe > 1.5).map(|p| Duration::from_secs_f64(passe * f64::from((1. - p) / p)));
        (self.dit)(s.clone());
    }

    /// Lance, écoute, et s'arrête dès qu'on le demande.
    fn lance(&mut self, mut c: Command, ligne: &mut dyn FnMut(&mut Self, &str)) -> Fait<()> {
        if self.arrete() {
            return Err(Arrete);
        }
        let journal = self.atelier.dans("journal");
        c.stdout(Stdio::piped()).stderr(File::create(&journal)?);
        let nom = c.get_program().to_string_lossy().into_owned();
        let mut enfant = c.spawn().map_err(|e| {
            eprintln!("{nom} : {e}");
            Rate(format!("Il manque un programme pour faire cela : {nom}. Fais les mises à jour dans Centre Givre, puis réessaie."))
        })?;
        let (tx, rx) = mpsc::channel();
        if let Some(sortie) = enfant.stdout.take() {
            std::thread::spawn(move || {
                let mut l = Vec::new();
                let mut s = BufReader::new(sortie);
                while s.read_until(b'\n', &mut l).is_ok_and(|n| n > 0) {
                    if tx.send(String::from_utf8_lossy(&l).trim().to_owned()).is_err() {
                        break;
                    }
                    l.clear();
                }
            });
        }
        loop {
            if self.arrete() {
                tue(&mut enfant);
                return Err(Arrete);
            }
            match rx.recv_timeout(Duration::from_millis(80)) {
                Ok(l) => ligne(self, &l),
                Err(RecvTimeoutError::Timeout) => ligne(self, ""),
                Err(RecvTimeoutError::Disconnected) => match enfant.try_wait()? {
                    Some(s) if s.success() => return Ok(()),
                    Some(_) => {
                        let t = String::from_utf8_lossy(&fs::read(&journal).unwrap_or_default()).into_owned();
                        eprintln!("{nom} : {}", t.trim());
                        return Err(Rate(raison(&t).into()));
                    }
                    None => std::thread::sleep(Duration::from_millis(20)),
                },
            }
        }
    }

    fn simple(&mut self, c: Command) -> Fait<()> {
        self.lance(c, &mut |_, _| {})
    }

    /// ffmpeg dit où il en est : `duree` secondes feront passer la barre de `de` à `a`.
    fn ffmpeg(&mut self, mut c: Command, duree: f64, de: f64, a: f64) -> Fait<()> {
        c.args(["-progress", "pipe:1", "-stats_period", "0.2", "-nostats"]);
        self.lance(c, &mut |t, l| {
            if let Some(u) = l.strip_prefix("out_time_us=").and_then(|u| u.parse::<f64>().ok()) {
                t.avance(Some(de + (a - de) * (u / 1e6 / duree.max(0.1)).clamp(0., 1.)));
            }
        })
    }
}

/// Ce que le programme a écrit, en français simple.
fn raison(journal: &str) -> &'static str {
    let j = journal.to_lowercase();
    let dit = |l: &[&str]| l.iter().any(|m| j.contains(m));
    if dit(&["no space left", "disk quota", "file too large"]) {
        PLUS_DE_PLACE
    } else if dit(&["password", "encrypted"]) {
        PROTEGE
    } else if dit(&["permission denied"]) {
        "Je n'ai pas le droit de lire ce fichier."
    } else {
        ABIME
    }
}

fn ffmpeg(entree: &Path) -> Command {
    let mut c = commande("ffmpeg");
    c.args(["-hide_banner", "-nostdin", "-y", "-v", "error", "-i"]).arg(entree);
    c
}

// ---------------------------------------------------------------- vidéo et son

/// Moins de `limite` octets. La vraie taille est vérifiée, et le débit baisse tant qu'il le faut.
fn video_limitee(t: &mut Travail, f: &Fichier, limite: u64, plan: &Plan, vers: &Path) -> Fait<()> {
    let entree = t.atelier.entree(f)?;
    let filtre = reglages::filtre(f, plan.largeur, plan.hauteur, plan.ips);
    let duree = plan.duree.min(f.duree.max(0.1));
    let preset = if duree > 1800. { "fast" } else if duree > 300. { "medium" } else { "slow" };
    let passes = t.atelier.dans("passes");
    let base = |premiere: bool| {
        let mut c = commande("ffmpeg");
        c.args(["-hide_banner", "-nostdin", "-y", "-v", "error"]);
        if plan.duree < f.duree - 0.05 {
            c.args(["-t", &format!("{:.3}", plan.duree)]);
        }
        c.arg("-i").arg(&entree).args(["-map", "0:v:0", "-vf", &filtre, "-c:v", "libx264", "-preset", preset]);
        if reglages::marque_couleurs(f) {
            c.args(["-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709"]);
        }
        if !premiere {
            if let Some(s) = plan.son {
                c.args(["-map", "0:a:0", "-c:a", "aac", "-ar", "48000", "-b:a", &format!("{}k", s.debit), "-ac", &s.voies.to_string()]);
            }
            // c'est fait pour être envoyé : ni lieu, ni infos cachées
            c.args(["-map_metadata", "-1", "-map_chapters", "-1", "-movflags", "+faststart", "-f", "mp4"]);
        }
        c
    };
    let mut debit = match plan.mode {
        Mode::Qualite(plafond) => {
            let mut c = base(false);
            c.args(["-crf", "20", "-maxrate", &format!("{plafond}k"), "-bufsize", &format!("{plafond}k")]).arg(vers);
            t.ffmpeg(c, duree, 0., 1.)?;
            if poids(vers) <= limite {
                return Ok(());
            }
            plafond
        }
        Mode::DeuxPasses(d) => d,
    };
    // la première passe va environ trois fois plus vite
    let mut c = base(true);
    c.args(["-b:v", &format!("{debit}k"), "-pass", "1", "-passlogfile"]).arg(&passes).args(["-f", "null", "-"]);
    t.ffmpeg(c, duree, 0., 0.25)?;
    for _ in 0..5 {
        let mut c = base(false);
        c.args(["-b:v", &format!("{debit}k"), "-pass", "2", "-passlogfile"]).arg(&passes).arg(vers);
        t.ffmpeg(c, duree, 0.25, 1.)?;
        let reel = poids(vers);
        if reel <= limite {
            return Ok(());
        }
        debit = ((f64::from(debit) * limite as f64 / reel as f64 * 0.97) as u32).max(1);
    }
    Err(Rate(format!("Je n'arrive pas à descendre sous {}. Choisis une taille plus grande.", taille(limite))))
}

fn video_partout(t: &mut Travail, f: &Fichier, vers: &Path) -> Fait<()> {
    let mut c = ffmpeg(&t.atelier.entree(f)?);
    c.args(["-map", "0:v:0", "-map", "0:a:0?"]);
    if reglages::partout(f) {
        c.args(["-c", "copy"]);
    } else {
        let (l, h) = reglages::dimensions(f, f.largeur.min(f.hauteur).min(1080));
        let ips = (f.ips > 61.).then_some(60.);
        c.args(["-vf", &reglages::filtre(f, l, h, ips), "-c:v", "libx264", "-preset", "medium", "-crf", "20", "-c:a", "aac", "-b:a", "192k", "-ac", "2"]);
        if reglages::marque_couleurs(f) {
            c.args(["-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709"]);
        }
    }
    c.args(["-movflags", "+faststart", "-f", "mp4"]).arg(vers);
    t.ffmpeg(c, f.duree, 0., 1.)
}

/// Le débit d'un « Plus léger », en kbit/s. `None` quand le morceau l'est déjà.
pub fn son_leger(f: &Fichier) -> Option<u32> {
    let actuel = f.octets as f64 * 8. / f.duree.max(0.1) / 1000.;
    [128, 96, 64].into_iter().find(|d| actuel > f64::from(*d) * 1.25)
}

fn son(t: &mut Travail, f: &Fichier, choix: &Choix, vers: &Path) -> Fait<()> {
    let mut c = ffmpeg(&t.atelier.entree(f)?);
    c.args(["-map", "0:a:0", "-vn", "-dn"]);
    let mp3 = |c: &mut Command, d: &str| {
        c.args(["-c:a", "libmp3lame", "-b:a", d, "-id3v2_version", "3", "-f", "mp3"]);
    };
    match choix {
        Choix::Wav => drop(c.args(["-c:a", "pcm_s16le", "-f", "wav"])),
        Choix::Flac => drop(c.args(["-c:a", "flac", "-compression_level", "8", "-f", "flac"])),
        Choix::SonLeger => mp3(&mut c, &format!("{}k", son_leger(f).unwrap_or(64))),
        Choix::Limite(max, ..) => {
            let trop = || Rate(format!("Ce son est trop long pour tenir dans {}. Choisis une taille plus grande.", taille(*max)));
            let d = reglages::son_seul(f.duree, *max).ok_or_else(trop)?;
            mp3(&mut c, &format!("{d}k"));
            if d <= 64 {
                c.args(["-ac", "1"]);
            }
        }
        // 192 kbit/s : personne n'entend la différence, et pas plus que ce qu'il y a
        _ => mp3(&mut c, "192k"),
    }
    c.arg(vers);
    t.ffmpeg(c, f.duree, 0., 1.)?;
    match choix {
        Choix::Limite(max, ..) if poids(vers) > *max => Err(Rate(format!("Je n'arrive pas à descendre sous {}. Choisis une taille plus grande.", taille(*max)))),
        _ => Ok(()),
    }
}

fn gif(t: &mut Travail, f: &Fichier, vers: &Path) -> Fait<()> {
    let mut c = ffmpeg(&t.atelier.entree(f)?);
    let (cote, ips) = if f.duree <= 6. { (400, 20.) } else { (300, 12.) };
    let (l, h) = reglages::dimensions(f, cote);
    // les mêmes couleurs que la vidéo, puis 256 choisies pour elle
    let base = reglages::filtre(f, l, h, Some(f.ips.clamp(1., ips)));
    c.args(["-an", "-filter_complex"])
        .arg(format!("[0:v:0]{base},split[a][b];[a]palettegen=stats_mode=diff[p];[b][p]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle"))
        .args(["-f", "gif"])
        .arg(vers);
    t.ffmpeg(c, f.duree, 0., 1.)
}

// ---------------------------------------------------------------- images

/// Le petit côté n'a pas de limite, le grand oui. Couleurs ramenées à celles de tous les écrans, photo remise droite.
fn vips(entree: &Path, vers: &Path, cote: u32, options: &str) -> Command {
    let mut c = commande("vipsthumbnail");
    c.arg(entree).args(["--size", &format!("{cote}x{cote}>"), "--export-profile", "srgb", "-o"]);
    let mut o = vers.as_os_str().to_owned();
    o.push(format!("[{options}]"));
    c.arg(o);
    c
}

/// Un fichier que vips sait lire : BMP et ICO passent par ffmpeg, une photo récalcitrante par libheif.
fn image_lisible(t: &mut Travail, f: &Fichier) -> Fait<PathBuf> {
    let entree = t.atelier.entree(f)?;
    let png = t.atelier.dans("image.png");
    let mut essai = commande("vipsheader");
    essai.arg(&entree);
    if t.simple(essai).is_ok() {
        return Ok(entree);
    }
    if t.arrete() {
        return Err(Arrete);
    }
    if matches!(extension(&f.chemin).as_str(), "heic" | "heif" | "avif") {
        let mut c = commande("heif-convert");
        c.arg(&entree).arg(&png);
        t.simple(c)?;
    } else {
        let mut c = ffmpeg(&entree);
        c.args(["-frames:v", "1", "-update", "1", "-f", "image2", "-c:v", "png"]).arg(&png);
        t.simple(c)?;
    }
    Ok(png)
}

fn garde(sans_infos: bool) -> &'static str {
    if sans_infos { "keep=icc" } else { "keep=all" }
}

/// L'extension et les réglages d'une image plus légère.
pub fn legere(f: &Fichier) -> (&'static str, u32, &'static str) {
    if f.transparent {
        ("png", 2560, "palette=true,Q=90,effort=7")
    } else {
        ("jpg", 2560, "Q=80,optimize_coding=true,background=255")
    }
}

fn image(t: &mut Travail, f: &Fichier, choix: &Choix, sans_infos: bool, vers: &Path) -> Fait<()> {
    let entree = image_lisible(t, f)?;
    let k = garde(sans_infos);
    let toute = 100_000;
    match choix {
        Choix::Jpg => t.simple(vips(&entree, vers, toute, &format!("Q=92,optimize_coding=true,background=255,{k}"))),
        Choix::Png => t.simple(vips(&entree, vers, toute, &format!("compression=7,{k}"))),
        Choix::Webp => t.simple(vips(&entree, vers, 16_383, &format!("Q=88,{k}"))),
        Choix::ImageLegere => {
            let (_, cote, o) = legere(f);
            t.simple(vips(&entree, vers, cote, &format!("{o},{k}")))
        }
        Choix::Limite(max, ..) => {
            // d'abord moins de détail, ensuite moins grande
            for (cote, q) in [(toute, 92), (toute, 84), (5000, 82), (3600, 80), (2560, 78), (1800, 74), (1200, 65), (800, 55)] {
                t.simple(vips(&entree, vers, cote, &format!("Q={q},optimize_coding=true,background=255,keep=icc")))?;
                if poids(vers) <= *max {
                    return Ok(());
                }
            }
            Err(Rate(format!("Je n'arrive pas à descendre sous {}. Choisis une taille plus grande.", taille(*max))))
        }
        _ => Err(Rate("Ce choix ne va pas avec une image.".into())),
    }
}

// ---------------------------------------------------------------- documents

/// Un PDF fait avec ce fichier, dans l'atelier.
fn en_pdf(t: &mut Travail, f: &Fichier, n: usize) -> Fait<PathBuf> {
    let vers = t.atelier.dans(&format!("partie-{n}.pdf"));
    match f.genre {
        Genre::Pdf => {
            let _ = fs::remove_file(&vers);
            std::os::unix::fs::symlink(fs::canonicalize(&f.chemin)?, &vers)?;
        }
        Genre::Image => {
            let entree = image_lisible(t, f)?;
            let jpg = t.atelier.dans(&format!("page-{n}.jpg"));
            t.simple(vips(&entree, &jpg, 2400, "Q=86,optimize_coding=true,background=255,keep=none"))?;
            pdf::une_page(&fs::read(&jpg)?, &vers).map_err(Souci::from)?;
            let _ = fs::remove_file(jpg);
        }
        Genre::Bureau => {
            // une copie, sous son vrai nom : LibreOffice pose sinon un verrou à côté du document, et un tableau CSV
            // écrit le nom du fichier en haut de la page
            let (la, sorties) = (t.atelier.dans(&format!("document-{n}")), t.atelier.dans(&format!("pdf-{n}")));
            fs::create_dir_all(&la)?;
            let copie = la.join(f.chemin.file_name().unwrap_or(OsStr::new("document")));
            fs::copy(&f.chemin, &copie)?;
            let mut c = commande("soffice");
            // un profil à part : un LibreOffice déjà ouvert ne gêne pas
            c.arg(format!("-env:UserInstallation=file://{}", t.atelier.dans("profil").display()))
                .args(["--headless", "--norestore", "--nologo", "--nofirststartwizard", "--convert-to", "pdf", "--outdir"])
                .arg(&sorties)
                .arg(&copie);
            t.simple(c)?;
            let _ = fs::remove_dir_all(la);
            let fait = fs::read_dir(&sorties).ok().and_then(|mut d| d.next()).and_then(Result::ok);
            let fait = fait.ok_or(Rate("LibreOffice n'arrive pas à ouvrir ce document. Il est abîmé, ou protégé par un mot de passe.".into()))?;
            fs::rename(fait.path(), &vers)?;
        }
        _ => return Err(Rate("Ce fichier ne peut pas devenir un PDF.".into())),
    }
    Ok(vers)
}

fn pdf_leger(t: &mut Travail, f: &Fichier, vers: &Path) -> Fait<()> {
    let mut c = commande("gs");
    c.args(["-sDEVICE=pdfwrite", "-dCompatibilityLevel=1.6", "-dPDFSETTINGS=/ebook", "-dNOPAUSE", "-dBATCH", "-dSAFER", "-dAutoRotatePages=/None", "-o"])
        .arg(vers)
        .arg(t.atelier.entree(f)?);
    let pages = f64::from(f.pages.max(1));
    t.lance(c, &mut |t, l| {
        if let Some(p) = l.strip_prefix("Page ").and_then(|p| p.parse::<f64>().ok()) {
            t.avance(Some((p / pages).min(0.99)));
        }
    })?;
    if poids(vers) as f64 > f.octets as f64 * 0.97 {
        return Err(Rate("Ce PDF est déjà aussi léger que possible.".into()));
    }
    Ok(())
}

fn pdf_en_images(t: &mut Travail, f: &Fichier, vers: &Path) -> Fait<()> {
    let mut c = commande("pdftoppm");
    c.args(["-jpeg", "-jpegopt", "quality=88", "-r", "150"]).arg(t.atelier.entree(f)?).arg(vers.join("page"));
    let pages = f64::from(f.pages.max(1));
    let d = vers.to_path_buf();
    t.lance(c, &mut |t, _| {
        let faites = fs::read_dir(&d).map_or(0, Iterator::count);
        t.avance(Some((faites as f64 / pages).min(0.99)));
    })
}

// ---------------------------------------------------------------- tout

/// L'extension du nouveau fichier, et ce qui s'ajoute à son nom.
fn arrivee(f: &Fichier, choix: &Choix) -> (&'static str, String) {
    let e = extension(&f.chemin);
    let seulement = |ext: &'static str, mot: &str| (ext, if e == ext { mot.to_owned() } else { String::new() });
    match choix {
        Choix::Limite(max, pour, _) => {
            let ext = match f.genre {
                Genre::Image => "jpg",
                Genre::Son => "mp3",
                _ => "mp4",
            };
            let mot = match pour {
                Pour::Discord => "Discord".into(),
                Pour::Courriel => "e-mail".into(),
                Pour::Libre => taille(*max),
            };
            (ext, mot)
        }
        Choix::Mp4 => seulement("mp4", "compatible"),
        Choix::Mp3 => seulement("mp3", "MP3"),
        Choix::Gif => seulement("gif", "GIF"),
        Choix::Jpg => seulement("jpg", "JPG"),
        Choix::Png => seulement("png", "PNG"),
        Choix::Webp => seulement("webp", "WebP"),
        Choix::ImageLegere => (legere(f).0, "légère".into()),
        Choix::SonLeger => ("mp3", "léger".into()),
        Choix::Wav => seulement("wav", "WAV"),
        Choix::Flac => seulement("flac", "FLAC"),
        Choix::Pdf => seulement("pdf", "PDF"),
        Choix::UnPdf => ("pdf", "réuni".into()),
        Choix::PdfLeger => ("pdf", "léger".into()),
        Choix::PdfImages if f.pages == 1 => ("jpg", String::new()),
        Choix::PdfImages => ("", "images".into()),
    }
}

/// Déjà sous la limite, et lisible par tout le monde : rien à faire.
pub fn deja_bon(f: &Fichier, max: u64) -> bool {
    f.octets <= max
        && match f.genre {
            Genre::Video => reglages::partout(f) && extension(&f.chemin) == "mp4",
            Genre::Image => matches!(extension(&f.chemin).as_str(), "jpg" | "jpeg" | "png" | "webp" | "gif"),
            _ => true,
        }
}

fn un_fichier(t: &mut Travail, f: &Fichier, choix: &Choix, sans_infos: bool, bilan: &mut Bilan) -> Fait<()> {
    let (ext, mot) = arrivee(f, choix);
    let plan = match (f.genre, choix) {
        (Genre::Video, Choix::Limite(max, _, debut)) => {
            // couper seulement celles qui en ont besoin
            let entiere = reglages::plan(f, *max, f.duree).filter(|p| !p.laid);
            let coupee = || reglages::plan(f, *max, debut.unwrap_or(f.duree).min(f.duree));
            Some(entiere.or_else(coupee).ok_or_else(|| Rate(format!("Cette vidéo est trop longue pour tenir dans {}.", taille(*max))))?)
        }
        _ => None,
    };
    let p = Provisoire::nouveau(&f.chemin, ext)?;
    let vers = p.chemin.clone();
    match (f.genre, choix) {
        (Genre::Video, Choix::Limite(max, ..)) => video_limitee(t, f, *max, plan.as_ref().expect("calculé au-dessus"), &vers),
        (Genre::Video, Choix::Mp4) => video_partout(t, f, &vers),
        (Genre::Video, Choix::Gif) => gif(t, f, &vers),
        (Genre::Video | Genre::Son, Choix::Mp3 | Choix::Wav | Choix::Flac | Choix::SonLeger) | (Genre::Son, Choix::Limite(..)) => son(t, f, choix, &vers),
        (Genre::Image, _) if *choix != Choix::Pdf => image(t, f, choix, sans_infos, &vers),
        (Genre::Bureau | Genre::Image, Choix::Pdf) => {
            let fait = en_pdf(t, f, 1)?;
            fs::copy(fait, &vers).map(drop).map_err(Souci::from)
        }
        (Genre::Pdf, Choix::PdfLeger) => pdf_leger(t, f, &vers),
        (Genre::Pdf, Choix::PdfImages) if ext.is_empty() => pdf_en_images(t, f, &vers),
        (Genre::Pdf, Choix::PdfImages) => {
            let d = t.atelier.dans("pages");
            fs::create_dir_all(&d)?;
            pdf_en_images(t, f, &d)?;
            let page = fs::read_dir(&d)?.flatten().next().ok_or(Rate(ABIME.into()))?;
            fs::copy(page.path(), &vers).map(drop).map_err(Souci::from)
        }
        _ => Err(Rate("Ce choix ne va pas avec ce fichier.".into())),
    }?;
    if poids(&vers) == 0 {
        return Err(Rate(ABIME.into()));
    }
    bilan.apres += poids(&vers);
    bilan.ailleurs |= p.ailleurs;
    let original = f.chemin.file_name().unwrap_or(OsStr::new("fichier"));
    bilan.sorties.push(p.valide(original, &mot, ext)?);
    Ok(())
}

fn un_pdf(t: &mut Travail, fichiers: &[Fichier], bilan: &mut Bilan) -> Fait<()> {
    let mut parties = Vec::new();
    for (i, f) in fichiers.iter().enumerate() {
        t.suivi.numero = i + 1;
        t.suivi.nom.clone_from(&f.nom);
        t.avance(Some(0.));
        // un seul mauvais fichier : le dire par son nom, un PDF incomplet tromperait
        parties.push(en_pdf(t, f, i + 1).map_err(|e| match e {
            Rate(r) => Rate(format!("« {} » : {r}", f.nom)),
            Arrete => Arrete,
        })?);
    }
    let premier = &fichiers[0];
    let p = Provisoire::nouveau(&premier.chemin, "pdf")?;
    let mut c = commande("pdfunite");
    c.args(&parties).arg(&p.chemin);
    t.simple(c)?;
    if poids(&p.chemin) == 0 {
        return Err(Rate(ABIME.into()));
    }
    bilan.avant = fichiers.iter().map(|f| f.octets).sum();
    bilan.apres = poids(&p.chemin);
    bilan.ailleurs = p.ailleurs;
    let nom = premier.chemin.file_name().unwrap_or(OsStr::new("fichier"));
    bilan.sorties.push(p.valide(nom, "réuni", "pdf")?);
    Ok(())
}

pub fn convertit(fichiers: &[Fichier], choix: &Choix, sans_infos: bool, stop: &AtomicBool, dit: &mut dyn FnMut(Suivi)) -> Fait<Bilan> {
    let atelier = Atelier::ouvre("travail")?;
    let suivi = Suivi { nombre: fichiers.len(), ..Suivi::default() };
    let mut t = Travail { stop, dit, suivi, atelier: &atelier, debut: Instant::now() };
    let mut bilan = Bilan::default();
    if *choix == Choix::UnPdf {
        un_pdf(&mut t, fichiers, &mut bilan)?;
        return Ok(bilan);
    }
    for (i, f) in fichiers.iter().enumerate() {
        t.suivi.numero = i + 1;
        t.suivi.nom.clone_from(&f.nom);
        t.avance((fichiers.len() > 1).then_some(0.));
        if let Choix::Limite(max, ..) = choix
            && deja_bon(f, *max)
            && fichiers.len() > 1
        {
            bilan.intacts += 1;
            bilan.sorties.push(f.chemin.clone());
            bilan.avant += f.octets;
            bilan.apres += f.octets;
            continue;
        }
        match un_fichier(&mut t, f, choix, sans_infos, &mut bilan) {
            Ok(()) => bilan.avant += f.octets,
            Err(Arrete) => {
                // rien ne reste : ce qui était déjà fini s'en va aussi
                bilan.sorties.iter().filter(|s| fichiers.iter().all(|f| f.chemin != **s)).for_each(|s| {
                    let _ = if s.is_dir() { fs::remove_dir_all(s) } else { fs::remove_file(s) };
                });
                return Err(Arrete);
            }
            Err(Rate(r)) => bilan.rates.push((f.nom.clone(), r)),
        }
    }
    if bilan.sorties.len() == bilan.intacts
        && let Some((nom, r)) = bilan.rates.first()
    {
        return Err(Rate(if fichiers.len() > 1 { format!("« {nom} » : {r}") } else { r.clone() }));
    }
    Ok(bilan)
}

// ---------------------------------------------------------------- vignettes et tailles annoncées

/// Les vignettes, au double de leur taille à l'écran, et déjà coupées : la fenêtre n'a plus qu'à les arrondir.
pub const VIGNETTE: (u32, u32) = (224, 144);

/// Une petite image de ce fichier, en PNG, pour la fenêtre.
pub fn vignette(f: &Fichier, atelier: &Atelier, n: usize) -> Option<PathBuf> {
    let (l, h) = VIGNETTE;
    let vers = atelier.dans(&format!("vignette-{n}.png"));
    let entree = atelier.entree(f).ok()?;
    let fait = |c: &mut Command| c.stderr(Stdio::null()).stdout(Stdio::null()).status().is_ok_and(|s| s.success());
    let coupe = |entree: &Path, ou: &str| {
        let mut c = commande("vipsthumbnail");
        let mut o = vers.as_os_str().to_owned();
        o.push("[compression=1,keep=none]");
        c.arg(entree).args(["--size", &format!("{l}x{h}"), "--crop", ou, "--export-profile", "srgb", "-o"]).arg(o);
        c
    };
    let par_ffmpeg = || {
        let (fl, fh) = (f64::from(f.largeur.max(1)), f64::from(f.hauteur.max(1)));
        let r = (f64::from(l) / fl).max(f64::from(h) / fh);
        let pair = |v: f64| (v / 2.).ceil() as u32 * 2;
        let mut c = commande("ffmpeg");
        c.args(["-hide_banner", "-nostdin", "-y", "-v", "error"]);
        if f.duree > 0. {
            c.args(["-ss", &format!("{:.2}", (f.duree * 0.1).min(3.))]);
        }
        c.arg("-i").arg(&entree).args(["-frames:v", "1", "-vf", &format!("{},crop={l}:{h}", reglages::filtre(f, pair(fl * r), pair(fh * r), None))]);
        c.args(["-update", "1", "-f", "image2", "-c:v", "png"]).arg(&vers);
        c
    };
    let ok = match f.genre {
        Genre::Video => fait(&mut par_ffmpeg()),
        // ce que vips ne lit pas, ffmpeg le lit
        Genre::Image if matches!(extension(&f.chemin).as_str(), "bmp" | "ico" | "tga") => fait(&mut par_ffmpeg()),
        Genre::Image => fait(&mut coupe(&entree, "centre")),
        Genre::Pdf => {
            // le haut de la première page : là où est le titre
            let page = atelier.dans("premiere");
            let mut c = commande("pdftoppm");
            c.args(["-png", "-singlefile", "-scale-to", "600"]).arg(&entree).arg(&page);
            fait(&mut c) && fait(&mut coupe(&page.with_extension("png"), "low"))
        }
        _ => return None,
    };
    (ok && poids(&vers) > 0).then_some(vers)
}

/// La taille qu'auraient les images une fois plus légères : on essaie pour de vrai, sur quatre au plus.
pub fn taille_legere(fichiers: &[Fichier], atelier: &Atelier) -> Option<u64> {
    let (mut avant, mut apres) = (0, 0);
    for f in fichiers.iter().take(4) {
        let (ext, cote, o) = legere(f);
        let vers = atelier.dans(&format!("essai.{ext}"));
        let mut c = vips(&atelier.entree(f).ok()?, &vers, cote, &format!("{o},keep=icc"));
        if !c.stderr(Stdio::null()).stdout(Stdio::null()).status().is_ok_and(|s| s.success()) {
            return None;
        }
        avant += f.octets;
        apres += poids(&vers);
        let _ = fs::remove_file(vers);
    }
    let total: u64 = fichiers.iter().map(|f| f.octets).sum();
    (avant > 0).then(|| (total as f64 * apres as f64 / avant as f64) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dossier(nom: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("givre-convertir-essai-{}-{nom}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn rien_n_est_ecrase_et_rien_ne_traine() {
        let d = dossier("noms");
        let original = d.join("-l'été \"1\".mov");
        fs::write(&original, b"original").unwrap();
        for attendu in ["-l'été \"1\" (Discord).mp4", "-l'été \"1\" (Discord) 2.mp4"] {
            let p = Provisoire::nouveau(&original, "mp4").unwrap();
            fs::write(&p.chemin, b"nouveau").unwrap();
            let r = p.valide(original.file_name().unwrap(), "Discord", "mp4").unwrap();
            assert_eq!(r, d.join(attendu));
        }
        fs::write(d.join("-l'été \"1\" (Discord).mp4"), b"garde").unwrap();
        // abandonné : le fichier caché part
        drop(Provisoire::nouveau(&original, "mp4").unwrap());
        assert_eq!(fs::read(&original).unwrap(), b"original");
        assert_eq!(fs::read(d.join("-l'été \"1\" (Discord).mp4")).unwrap(), b"garde");
        assert_eq!(fs::read_dir(&d).unwrap().count(), 3);
        // un dossier d'images prend aussi un nom libre
        for attendu in ["-l'été \"1\" (images)", "-l'été \"1\" (images) 2"] {
            let p = Provisoire::nouveau(&original, "").unwrap();
            fs::write(p.chemin.join("page-1.jpg"), b"x").unwrap();
            assert_eq!(p.valide(original.file_name().unwrap(), "images", "").unwrap(), d.join(attendu));
        }
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn nom_et_genre_d_arrivee() {
        let f = |n: &str| Fichier { chemin: n.into(), genre: fichiers::genre(Path::new(n)), pages: 3, ..Fichier::default() };
        let a = |n: &str, c| arrivee(&f(n), &c);
        assert_eq!(a("a.mov", Choix::Limite(20_000_000, Pour::Discord, None)), ("mp4", "Discord".into()));
        assert_eq!(a("a.mov", Choix::Limite(50_000_000, Pour::Libre, None)), ("mp4", "50 Mo".into()));
        assert_eq!(a("a.heic", Choix::Limite(20_000_000, Pour::Discord, None)), ("jpg", "Discord".into()));
        assert_eq!(a("a.mkv", Choix::Mp4), ("mp4", String::new()));
        assert_eq!(a("a.mp4", Choix::Mp4), ("mp4", "compatible".into()));
        assert_eq!(a("a.pdf", Choix::PdfImages), ("", "images".into()));
    }

    #[test]
    fn deja_sous_la_limite() {
        let mut f = Fichier { chemin: "a.mp4".into(), genre: Genre::Video, octets: 100, largeur: 1920, hauteur: 1080, ips: 30., codec: "h264".into(), pixels: "yuv420p".into(), ..Fichier::default() };
        assert!(deja_bon(&f, 100) && !deja_bon(&f, 99));
        // léger, mais Discord ne le lirait pas
        f.codec = "hevc".into();
        assert!(!deja_bon(&f, 100));
    }

    #[test]
    fn les_erreurs_parlent_francais() {
        assert_eq!(raison("av_interleaved_write_frame(): No space left on device"), PLUS_DE_PLACE);
        assert_eq!(raison("Command Line Error: Incorrect password"), PROTEGE);
        assert_eq!(raison("moov atom not found"), ABIME);
    }
}
