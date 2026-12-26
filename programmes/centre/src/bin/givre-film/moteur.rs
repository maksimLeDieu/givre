//! Le moteur sans carte graphique : `givre-film --moteur`. Il prend les images au gestionnaire de fenêtres, le son à
//! PipeWire, et donne le tout à ffmpeg. Il obéit aux mêmes signaux que gpu-screen-recorder : INT arrête et garde le film,
//! USR2 met en pause ou reprend. En plus, USR1 coupe ou rend le micro.
//!
//! Une seule horloge pour tout : on calcule combien d'images et de sons devraient déjà être écrits, et on écrit ce qui
//! manque. Le son et l'image ne peuvent donc pas s'éloigner, même après des heures.

use crate::image::{Image, Ordre, Prise, Res, Source};
use std::collections::VecDeque;
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub struct Demande {
    pub source: Source,
    pub zone: Option<Zone>,
    pub son: bool,
    pub micro: bool,
    pub vers: PathBuf,
}

/// Une partie de l'écran, dans les mesures du bureau : un écran agrandi à 150 % a plus de points que cela.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zone {
    pub x: u32,
    pub y: u32,
    pub large: u32,
    pub haut: u32,
    /// La taille de tout l'écran, dans les mêmes mesures.
    pub ecran: (u32, u32),
}

impl Zone {
    /// « x,y,largeur,hauteur,largeur de l'écran,hauteur de l'écran ».
    pub fn lis(mot: &str) -> Option<Self> {
        let v: Vec<u32> = mot.split(',').map(str::parse).collect::<Result<_, _>>().ok()?;
        let &[x, y, large, haut, l, h] = v.as_slice() else { return None };
        (large > 0 && haut > 0 && l > 0 && h > 0).then_some(Self { x, y, large, haut, ecran: (l, h) })
    }
    pub fn mot(&self) -> String {
        format!("{},{},{},{},{},{}", self.x, self.y, self.large, self.haut, self.ecran.0, self.ecran.1)
    }
    /// x, y, largeur et hauteur en points de l'image, sans jamais en sortir.
    fn points(&self, (l, h): (u32, u32)) -> (u32, u32, u32, u32) {
        let sur = |v: u32, n: u32, de: u32| (u64::from(v) * u64::from(n) / u64::from(de)) as u32;
        let (x, y) = (sur(self.x, l, self.ecran.0).min(l.saturating_sub(2)), sur(self.y, h, self.ecran.1).min(h.saturating_sub(2)));
        (x, y, sur(self.large, l, self.ecran.0).clamp(2, l - x), sur(self.haut, h, self.ecran.1).clamp(2, h - y))
    }
}

const HERTZ: usize = 48_000;
/// Deux voix de deux octets.
const TRAME: usize = 4;
/// Le son attend ce temps avant d'être écrit : assez pour les petits retards de PipeWire.
const RESERVE: Duration = Duration::from_millis(80);
/// Le temps que `parec` garde déjà un son avant de le donner.
const LATENCE: Duration = Duration::from_millis(20);

static FIN: AtomicBool = AtomicBool::new(false);
static PAUSE: AtomicBool = AtomicBool::new(false);
static MUET: AtomicBool = AtomicBool::new(false);

extern "C" fn signal(s: libc::c_int) {
    match s {
        libc::SIGUSR1 => _ = MUET.fetch_xor(true, Relaxed),
        libc::SIGUSR2 => _ = PAUSE.fetch_xor(true, Relaxed),
        _ => FIN.store(true, Relaxed),
    }
}

/// Le temps du film : il ne passe pas pendant une pause.
struct Horloge {
    passe: Duration,
    depuis: Option<Instant>,
}

impl Horloge {
    fn lance(quand: Instant) -> Self {
        Self { passe: Duration::ZERO, depuis: Some(quand) }
    }
    fn temps(&self, ici: Instant) -> Duration {
        self.passe + self.depuis.map_or(Duration::ZERO, |d| ici.saturating_duration_since(d))
    }
    fn pause(&mut self, ici: Instant) {
        self.passe = self.temps(ici);
        self.depuis = None;
    }
    fn reprend(&mut self, ici: Instant) {
        self.depuis.get_or_insert(ici);
    }
    /// Suit la demande de pause, et dit où en est le film.
    fn suit(&mut self, pause: bool) -> Duration {
        let ici = Instant::now();
        if pause { self.pause(ici) } else { self.reprend(ici) }
        self.temps(ici)
    }
}

fn dus(t: Duration, par_seconde: usize) -> u64 {
    (t.as_nanos() * par_seconde as u128 / 1_000_000_000) as u64
}

/// Le son d'une prise qui attend d'être écrit. Si elle n'a rien, du silence ; si elle a pris trop d'avance, le plus vieux part.
#[derive(Default)]
struct Voie {
    file: VecDeque<u8>,
    coule: bool,
}

const TROP: usize = HERTZ * TRAME / 4;

impl Voie {
    fn arrive(&mut self, octets: &[u8]) {
        self.file.extend(octets);
    }
    fn vide(&mut self) {
        self.file.clear();
        self.coule = false;
    }
    /// Ajoute ce que la voie a à dire dans `mele`, qui a le nombre de sons voulu.
    fn mele(&mut self, mele: &mut [i32], muet: bool) {
        let reserve = dus(RESERVE - LATENCE, HERTZ) as usize * TRAME;
        if self.file.len() > TROP + mele.len() * 2 {
            let garde = reserve + mele.len() * 2;
            // jamais au milieu d'un son : la gauche et la droite seraient échangées
            let trop = (self.file.len() - garde) / TRAME * TRAME;
            self.file.drain(..trop);
        }
        if !self.coule && self.file.len() < reserve {
            return;
        }
        self.coule = true;
        for m in mele.chunks_exact_mut(TRAME / 2) {
            if self.file.len() < TRAME {
                self.coule = false;
                return;
            }
            for v in m {
                let o = [self.file.pop_front().unwrap_or(0), self.file.pop_front().unwrap_or(0)];
                if !muet {
                    *v += i32::from(i16::from_le_bytes(o));
                }
            }
        }
    }
}

/// Met l'image à la taille du film. La taille du film ne change jamais ; celle d'une fenêtre, si :
/// elle est alors réduite ou agrandie sans être déformée, sur fond noir.
fn pose(image: &Image, zone: Option<(u32, u32, u32, u32)>, (large, haut): (u32, u32), toile: &mut Vec<u8>) {
    let (l, h) = (large as usize, haut as usize);
    toile.resize(l * h * 4, 0);
    let (il, ih) = (image.large as usize, image.haut as usize);
    let ligne = |y: usize| &image.points[y * il * 4..(y + 1) * il * 4];
    let (zx, zy) = zone.map_or((0, 0), |z| (z.0 as usize, z.1 as usize));
    // un point de bord en trop ou en moins (les films ont des côtés pairs) ne vaut pas de tout recalculer
    if zone.is_some() || (il.abs_diff(l) <= 1 && ih.abs_diff(h) <= 1) {
        for (y, vers) in toile.chunks_exact_mut(l * 4).enumerate() {
            if y + zy < ih && zx < il {
                let n = l.min(il - zx);
                vers[..n * 4].copy_from_slice(&ligne(y + zy)[zx * 4..(zx + n) * 4]);
            }
        }
        return;
    }
    toile.fill(0);
    let k = (l as f32 / il as f32).min(h as f32 / ih as f32);
    let (nl, nh) = (((il as f32 * k) as usize).clamp(1, l), ((ih as f32 * k) as usize).clamp(1, h));
    let (dx, dy) = ((l - nl) / 2, (h - nh) / 2);
    // bilinéaire, en 1/256 de point
    let place = |i: usize, n: usize, de: usize| {
        let p = ((i * 2 + 1) * de * 128 / n).saturating_sub(128);
        let a = (p >> 8).min(de - 1);
        (a, (a + 1).min(de - 1), (p & 255) as u32)
    };
    let colonnes: Vec<_> = (0..nl).map(|x| place(x, nl, il)).collect();
    for y in 0..nh {
        let (a, b, fy) = place(y, nh, ih);
        let (la, lb) = (ligne(a), ligne(b));
        let debut = ((y + dy) * l + dx) * 4;
        for (vers, &(g, d, fx)) in toile[debut..debut + nl * 4].chunks_exact_mut(4).zip(&colonnes) {
            for c in 0..3 {
                let m = |l: &[u8]| u32::from(l[g * 4 + c]) * (256 - fx) + u32::from(l[d * 4 + c]) * fx;
                vers[c] = ((m(la) * (256 - fy) + m(lb) * fy) >> 16) as u8;
            }
        }
    }
}

fn pair(n: u32) -> u32 {
    (n & !1).max(2)
}

/// Un tuyau dont le bout à lire survit au lancement de ffmpeg.
fn tuyau() -> Res<(OwnedFd, File)> {
    let mut f = [0; 2];
    if unsafe { libc::pipe2(f.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    // une image entière tient dans peu de lectures
    unsafe { libc::fcntl(f[1], libc::F_SETPIPE_SZ, 1 << 20) };
    Ok(unsafe { (OwnedFd::from_raw_fd(f[0]), File::from_raw_fd(f[1])) })
}

fn ffmpeg(d: &Demande, (l, h): (u32, u32), ordre: Ordre, ips: usize, coeurs: usize, images: &OwnedFd, sons: Option<&OwnedFd>) -> Res<Child> {
    let mut c = Command::new("ffmpeg");
    c.args(["-hide_banner", "-loglevel", "warning", "-nostdin", "-y"]);
    c.args(["-f", "rawvideo", "-pix_fmt", ordre.mot(), "-s", &format!("{l}x{h}"), "-framerate", &ips.to_string()]);
    c.args(["-i", &format!("pipe:{}", images.as_raw_fd())]);
    if let Some(s) = sons {
        c.args(["-f", "s16le", "-ar", &HERTZ.to_string(), "-ch_layout", "stereo", "-i", &format!("pipe:{}", s.as_raw_fd())]);
        c.args(["-c:a", "aac", "-b:a", "192k"]);
    }
    c.args(["-vf", "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p", "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", "-color_range", "tv"]);
    c.args(["-c:v", "libx264", "-preset", if coeurs > 6 { "veryfast" } else { "superfast" }, "-crf", "22", "-g", &(ips * 2).to_string()]);
    // le film se lit même si le PC s'éteint au milieu ; bien arrêté, c'est un MP4 ordinaire
    c.args(["-map_metadata", "-1", "-movflags", "+hybrid_fragmented", "-frag_duration", "2000000", "-f", "mp4"]).arg(&d.vers);
    c.stdin(Stdio::null()).stdout(Stdio::null()).process_group(0);
    let garde: Vec<_> = [Some(images), sons].into_iter().flatten().map(AsRawFd::as_raw_fd).collect();
    unsafe {
        c.pre_exec(move || {
            for f in &garde {
                libc::fcntl(*f, libc::F_SETFD, 0);
            }
            Ok(())
        })
    };
    Ok(c.spawn().map_err(|e| format!("ffmpeg : {e}"))?)
}

/// Écoute une prise de PipeWire tant que le film dure. Si elle s'en va, on y retourne : le film, lui, continue.
fn ecoute(prise: &'static str, voie: Arc<Mutex<Voie>>) {
    std::thread::spawn(move || {
        while !FIN.load(Relaxed) {
            let mut c = Command::new("parec");
            c.args(["-d", prise, "--raw", "--format=s16le", "--rate=48000", "--channels=2", "--latency-msec=20", "--client-name=givre-film"]);
            c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
            unsafe { c.pre_exec(|| { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL); Ok(()) }) };
            if let Ok(mut p) = c.spawn() {
                let mut sortie = p.stdout.take().expect("un tuyau");
                let mut b = [0; 3840];
                let mut reste = 0;
                while let Ok(n @ 1..) = sortie.read(&mut b[reste..]) {
                    let plein = (reste + n) / TRAME * TRAME;
                    if !PAUSE.load(Relaxed) {
                        voie.lock().unwrap().arrive(&b[..plein]);
                    }
                    b.copy_within(plein..reste + n, 0);
                    reste = reste + n - plein;
                }
                let _ = p.kill();
                let _ = p.wait();
            }
            std::thread::sleep(Duration::from_millis(700));
        }
    });
}

pub fn filme(d: &Demande) -> Res<()> {
    for s in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP, libc::SIGUSR1, libc::SIGUSR2] {
        unsafe { libc::signal(s, signal as *const () as libc::sighandler_t) };
    }
    // si la fenêtre de commande disparaît, le film se termine proprement
    unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGINT) };

    let mut prise = Prise::nouvelle(&d.source)?;
    let mut premiere = Image { large: 0, haut: 0, ordre: Ordre::Bgr0, points: vec![] };
    if !prise.suivante(&mut premiere)? {
        return Err("il n'y a plus rien à filmer".into());
    }
    let zone = d.zone.map(|z| z.points((premiere.large, premiere.haut)));
    let taille = zone.map_or((premiere.large, premiere.haut), |z| (z.2, z.3));
    let taille = (pair(taille.0), pair(taille.1));
    let ordre = premiere.ordre;
    let coeurs = std::thread::available_parallelism().map_or(1, |n| n.get());
    let ips = if coeurs >= 12 { 60 } else { 30 };

    let (lit_images, mut ecrit_images) = tuyau()?;
    let sons = (d.son || d.micro).then(tuyau).transpose()?;
    let mut enfant = ffmpeg(d, taille, ordre, ips, coeurs, &lit_images, sons.as_ref().map(|s| &s.0))?;
    drop(lit_images);

    let mut voies: Vec<(bool, Arc<Mutex<Voie>>)> = vec![];
    for (voulue, micro, nom) in [(d.son, false, "@DEFAULT_MONITOR@"), (d.micro, true, "@DEFAULT_SOURCE@")] {
        if voulue {
            let v = Arc::new(Mutex::new(Voie::default()));
            ecoute(nom, v.clone());
            voies.push((micro, v));
        }
    }

    // la dernière image vue ; le fil de l'écran la remplace, celui du film la copie
    let derniere = Arc::new(Mutex::new((premiere, 1u64)));
    let vue = derniere.clone();
    std::thread::spawn(move || {
        let mut im = Image { large: 0, haut: 0, ordre, points: vec![] };
        loop {
            let debut = Instant::now();
            match prise.suivante(&mut im) {
                Ok(true) => {
                    let mut v = vue.lock().unwrap();
                    std::mem::swap(&mut v.0, &mut im);
                    v.1 += 1;
                }
                Ok(false) => break,
                Err(e) => {
                    eprintln!("image : {e}");
                    break;
                }
            }
            // pas plus d'images que le film n'en garde
            std::thread::sleep(Duration::from_micros(900_000 / ips as u64).saturating_sub(debut.elapsed()));
        }
        FIN.store(true, Relaxed);
    });

    let horloge = Arc::new(Mutex::new(Horloge::lance(Instant::now())));
    eprintln!("commence à {:.3}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs_f64());
    let fil_du_son = sons.map(|(lit, mut ecrit)| {
        drop(lit);
        let (envoie, recoit) = sync_channel::<Vec<u8>>(4096);
        std::thread::spawn(move || {
            for b in recoit {
                if ecrit.write_all(&b).is_err() {
                    FIN.store(true, Relaxed);
                    return;
                }
            }
        });
        envoie
    });

    let (mut images, mut sons_ecrits, mut vue_no) = (0u64, 0u64, 0u64);
    let mut toile = vec![];
    // le son est mêlé par un fil à part : une image lente à écrire ne doit pas le retenir
    let fini = Arc::new(AtomicBool::new(false));
    let meleur = fil_du_son.map(|envoie| {
        let (horloge, fini) = (horloge.clone(), fini.clone());
        std::thread::spawn(move || {
            // ce qui sort des prises est vieux de RESERVE : le tout début ne s'écrit pas, et le son retombe sur l'image
            // (moins le retard de l'image elle-même : une image du film, et le temps de la prendre)
            let saute = dus(RESERVE - Duration::from_millis(40), HERTZ);
            voies.iter().for_each(|(_, v)| v.lock().unwrap().vide());
            loop {
                let dernier = fini.load(Relaxed);
                let t = horloge.lock().unwrap().suit(PAUSE.load(Relaxed));
                let du = dus(t + if dernier { RESERVE - Duration::from_millis(40) } else { Duration::ZERO }, HERTZ);
                while sons_ecrits < du {
                    let n = (du - sons_ecrits).min(HERTZ as u64 / 10) as usize;
                    let mut m = vec![0i32; n * 2];
                    for (micro, v) in &voies {
                        v.lock().unwrap().mele(&mut m, *micro && MUET.load(Relaxed));
                    }
                    let jette = saute.saturating_sub(sons_ecrits).min(n as u64) as usize;
                    let b: Vec<u8> = m[jette * 2..].iter().flat_map(|&s| (s.clamp(-32768, 32767) as i16).to_le_bytes()).collect();
                    sons_ecrits += n as u64;
                    if !b.is_empty() && envoie.send(b).is_err() {
                        return;
                    }
                }
                if dernier {
                    return;
                }
                if PAUSE.load(Relaxed) {
                    voies.iter().for_each(|(_, v)| v.lock().unwrap().vide());
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        })
    });

    let mut rate = false;
    while !FIN.load(Relaxed) {
        let t = horloge.lock().unwrap().suit(PAUSE.load(Relaxed));
        if images < dus(t, ips) + 1 {
            {
                let v = derniere.lock().unwrap();
                if v.1 != vue_no {
                    vue_no = v.1;
                    pose(&v.0, zone, taille, &mut toile);
                }
            }
            if ecrit_images.write_all(&toile).is_err() {
                rate = true;
                break;
            }
            images += 1;
            continue;
        }
        std::thread::sleep(Duration::from_millis(3));
        if let Ok(Some(_)) = enfant.try_wait() {
            rate = true;
            break;
        }
    }
    FIN.store(true, Relaxed);
    fini.store(true, Relaxed);
    drop(ecrit_images);
    if let Some(m) = meleur {
        let _ = m.join();
    }
    let r = enfant.wait()?;
    if rate || !r.success() {
        return Err(format!("ffmpeg s'est arrêté ({r})").into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(l: u32, h: u32, points: impl Fn(u32, u32) -> u8) -> Image {
        let points = (0..h).flat_map(|y| (0..l).map(move |x| (x, y))).flat_map(|(x, y)| [points(x, y); 4]).collect();
        Image { large: l, haut: h, ordre: Ordre::Bgr0, points }
    }

    #[test]
    fn la_zone_suit_l_agrandissement_de_l_ecran() {
        let z = Zone::lis("100,50,400,300,1280,720").unwrap();
        assert_eq!(z.points((1280, 720)), (100, 50, 400, 300));
        assert_eq!(z.points((1920, 1080)), (150, 75, 600, 450));
        assert_eq!(Zone::lis(&z.mot()), Some(z));
        // tracée au bord : elle ne dépasse pas
        assert_eq!(Zone::lis("1200,700,400,300,1280,720").unwrap().points((1280, 720)), (1200, 700, 80, 20));
        for faux in ["", "1,2,3,4", "0,0,0,10,1280,720", "0,0,10,10,0,720", "a,b,c,d,e,f", "-1,0,10,10,20,20"] {
            assert_eq!(Zone::lis(faux), None, "{faux}");
        }
    }

    #[test]
    fn la_pause_ne_compte_pas() {
        let d = Instant::now();
        let s = Duration::from_secs;
        let mut h = Horloge::lance(d);
        h.pause(d + s(10));
        h.pause(d + s(15));
        assert_eq!(h.temps(d + s(60)), s(10));
        h.reprend(d + s(60));
        h.reprend(d + s(61));
        assert_eq!(h.temps(d + s(65)), s(15));
    }

    #[test]
    fn dix_heures_de_film_tombent_juste() {
        let t = Duration::from_secs(36_000);
        assert_eq!(dus(t, 60), 2_160_000);
        assert_eq!(dus(t, HERTZ), 1_728_000_000);
    }

    fn sons(n: usize, v: i16) -> Vec<u8> {
        std::iter::repeat_n(v.to_le_bytes(), n * 2).flatten().collect()
    }

    #[test]
    fn les_voix_se_melent() {
        let (mut a, mut b) = (Voie::default(), Voie::default());
        a.arrive(&sons(9600, 1000));
        b.arrive(&sons(9600, 200));
        let mut m = vec![0; 960];
        a.mele(&mut m, false);
        b.mele(&mut m, false);
        assert!(m.iter().all(|&v| v == 1200));
        // coupé, le micro se vide quand même : il ne parlera pas en retard
        let avant = b.file.len();
        b.mele(&mut [0; 960], true);
        assert_eq!(avant - b.file.len(), 1920);
    }

    #[test]
    fn un_trou_donne_du_silence_et_un_exces_part() {
        let mut v = Voie::default();
        v.arrive(&sons(100, 1000));
        let mut m = vec![0; 960];
        v.mele(&mut m, false);
        assert!(m.iter().all(|&v| v == 0), "il attend d'avoir une réserve");
        v.arrive(&sons(HERTZ * 2, 1000));
        v.mele(&mut m, false);
        assert!(v.file.len() < TROP, "{}", v.file.len());
        assert_eq!(v.file.len() % TRAME, 0);
    }

    #[test]
    fn l_image_garde_la_taille_du_film() {
        let mut t = vec![];
        // un côté impair : le dernier point part
        pose(&image(5, 5, |x, _| x as u8), None, (4, 4), &mut t);
        assert_eq!(t.len(), 64);
        assert_eq!([t[0], t[4], t[8], t[12]], [0, 1, 2, 3]);
        // une zone
        pose(&image(8, 8, |x, y| (y * 10 + x) as u8), Some((2, 3, 4, 2)), (4, 2), &mut t);
        assert_eq!([t[0], t[12], t[16]], [32, 35, 42]);
        // la fenêtre est devenue deux fois plus large : bandes noires en haut et en bas, rien de déformé
        pose(&image(16, 8, |_, _| 200), None, (8, 8), &mut t);
        assert_eq!(t[0], 0);
        assert_eq!(t[(4 * 8 + 4) * 4], 200);
        assert_eq!(t[(7 * 8 + 4) * 4], 0);
    }
}
