//! Un film en cours : quel moteur le fait, où il va, comment on lui parle.
//!
//! Avec une carte graphique, gpu-screen-recorder filme et compresse sans ralentir un jeu. Sans elle, ou s'il refuse de
//! démarrer, c'est notre moteur (`givre-film --moteur`). Les deux obéissent aux mêmes signaux.

use crate::moteur::Zone;
use serde::{Deserialize, Serialize};
use std::ffi::CString;
use std::fs::File;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Quoi {
    #[default]
    Ecran,
    Fenetre,
    Zone,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Reglages {
    pub quoi: Quoi,
    pub ecran: String,
    pub son: bool,
    pub micro: bool,
}

impl Default for Reglages {
    fn default() -> Self {
        Self { quoi: Quoi::Ecran, ecran: String::new(), son: true, micro: false }
    }
}

fn maison() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| "/tmp".into(), PathBuf::from)
}
fn xdg(nom: &str, sinon: &str) -> PathBuf {
    std::env::var_os(nom).filter(|v| !v.is_empty()).map_or_else(|| maison().join(sinon), PathBuf::from).join("givre")
}
/// Le dossier de la session, privé à la personne.
pub fn session() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map_or_else(|| "/tmp".into(), PathBuf::from)
}
pub fn journal() -> PathBuf {
    xdg("XDG_STATE_HOME", ".local/state").join("enregistre.log")
}

impl Reglages {
    pub fn lis() -> Self {
        std::fs::read(xdg("XDG_CONFIG_HOME", ".config").join("film.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
    pub fn garde(&self) {
        let d = xdg("XDG_CONFIG_HOME", ".config");
        if let Ok(t) = serde_json::to_vec(self)
            && std::fs::create_dir_all(&d).is_ok()
        {
            let _ = std::fs::write(d.join("film.json"), t);
        }
    }
}

fn reponse(programme: &str, mots: &[&str]) -> Option<String> {
    let r = Command::new(programme).args(mots).env("LC_ALL", "C").stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    r.status.success().then(|| String::from_utf8_lossy(&r.stdout).into_owned())
}

/// La carte graphique sait-elle filmer ? La réponse est lente la première fois, et gardée jusqu'à la fin de la session.
pub fn carte() -> bool {
    let garde = session().join("givre-film.carte");
    if let Ok(t) = std::fs::read_to_string(&garde) {
        return t == "oui";
    }
    let oui = || {
        // sans ce droit, l'outil demanderait le mot de passe au milieu d'un jeu
        let chemin = ["/usr/bin/gsr-kms-server", "/usr/local/bin/gsr-kms-server"].into_iter().find(|c| Path::new(c).exists())?;
        reponse("/usr/bin/getcap", &[chemin])?.contains("cap_sys_admin").then_some(())?;
        sait_filmer(&reponse("gpu-screen-recorder", &["--info"])?).then_some(())
    };
    let oui = oui().is_some();
    let _ = std::fs::write(garde, if oui { "oui" } else { "non" });
    oui
}

/// Dans `--info`, « h264_software » est le processeur : ce n'est pas la carte.
fn sait_filmer(info: &str) -> bool {
    info.lines().skip_while(|l| *l != "section=video_codecs").skip(1).take_while(|l| !l.starts_with("section=")).any(|l| l == "h264")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Micro {
    Absent,
    Coupe,
    Pret,
}

/// Le micro du PC, tel que PipeWire le voit.
pub fn micro() -> Micro {
    match reponse("wpctl", &["get-volume", "@DEFAULT_AUDIO_SOURCE@"]) {
        Some(r) if r.contains("[MUTED]") => Micro::Coupe,
        Some(r) if r.starts_with("Volume:") => Micro::Pret,
        _ => Micro::Absent,
    }
}

// --- où va le film

pub fn dossier() -> PathBuf {
    let h = maison();
    let d = reponse("xdg-user-dir", &["VIDEOS"]).map(|d| PathBuf::from(d.trim())).filter(|d| d.is_absolute() && *d != h);
    d.unwrap_or_else(|| h.join("Vidéos")).join("Enregistrements")
}

fn nouveau_nom(quoi: Quoi) -> String {
    let quand = reponse("date", &["+%Y-%m-%d à %Hh%M %S"]).unwrap_or_default();
    let debut = match quoi {
        Quoi::Ecran => "Écran",
        Quoi::Fenetre => "Fenêtre",
        Quoi::Zone => "Zone",
    };
    format!("{debut} du {}.mp4", quand.trim())
}

/// La place libre sur le disque de ce dossier, ou du premier parent qui existe.
pub fn place(d: &Path) -> Option<u64> {
    let d = d.ancestors().find(|d| d.exists())?;
    let c = CString::new(d.as_os_str().as_bytes()).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    (unsafe { libc::statvfs(c.as_ptr(), &mut s) } == 0).then(|| s.f_bavail as u64 * s.f_frsize as u64)
}

/// En dessous, on ne commence pas ; plus bas encore, on arrête et on garde : un disque plein gêne tout le PC.
pub const POUR_COMMENCER: u64 = 3_000_000_000;
pub const POUR_CONTINUER: u64 = 1_500_000_000;

/// Une estimation large : 8 Go par heure en 1920 × 1080.
pub fn heures(place: u64, points: u64) -> u64 {
    let par_heure = 8_000_000_000 * points.max(640 * 480) / (1920 * 1080);
    place.saturating_sub(POUR_CONTINUER) / par_heure
}

pub fn taille(o: u64) -> String {
    match o {
        ..1_000_000 => format!("{} Ko", o / 1000),
        ..1_000_000_000 => format!("{} Mo", o / 1_000_000),
        _ => format!("{},{} Go", o / 1_000_000_000, o / 100_000_000 % 10),
    }
}

/// « 4:07 », « 1:02:33 ».
pub fn chrono(t: Duration) -> String {
    let s = t.as_secs();
    if s < 3600 { format!("{}:{:02}", s / 60, s % 60) } else { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) }
}

/// « 42 secondes », « 12 min 04 s », « 2 h 05 min ».
pub fn duree(t: Duration) -> String {
    match t.as_secs() {
        s @ ..2 => format!("{s} seconde"),
        s @ ..60 => format!("{s} secondes"),
        s @ ..3600 => format!("{} min {:02} s", s / 60, s % 60),
        s => format!("{} h {:02} min", s / 3600, s / 60 % 60),
    }
}

// --- le film

#[derive(Clone, Debug, PartialEq)]
pub struct Commande {
    pub quoi: Quoi,
    /// Le nom de l'écran, ou celui de la fenêtre pour notre moteur.
    pub cible: String,
    pub zone: Option<Zone>,
    /// Le coin de l'écran dans tout le bureau : l'autre moteur compte depuis là.
    pub coin: (i32, i32),
    pub son: bool,
    pub micro: bool,
}

pub struct Film {
    pub commande: Commande,
    pub fichier: PathBuf,
    /// gpu-screen-recorder, sinon notre moteur.
    pub carte: bool,
    pub pause: bool,
    pub muet: bool,
    pub finit: bool,
    enfant: Child,
    lance: Instant,
    /// Le fichier existe : on filme vraiment (avant, COSMIC demande peut-être quelle fenêtre).
    depuis: Option<Instant>,
    passe: Duration,
    /// Le dernier passage sur le disque ; le deuxième exemplaire est à celui qui est en route.
    pose: (Instant, Arc<()>),
}

/// Comment un film s'est terminé.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fin {
    Garde,
    /// Il s'est arrêté tout seul, mais ce qui était filmé est là.
    Coupe,
    /// Rien n'a commencé.
    Rate,
    Annule,
}

fn options_de_la_carte(c: &Commande, sons: &[&str], vers: &Path) -> Vec<String> {
    let mut a: Vec<String> = vec!["-w".into()];
    match (c.quoi, &c.zone) {
        (Quoi::Fenetre, _) => a.push("portal".into()),
        (Quoi::Zone, Some(z)) => a.extend(["region".into(), "-region".into(), format!("{}x{}+{}+{}", z.large, z.haut, c.coin.0 + z.x as i32, c.coin.1 + z.y as i32)]),
        _ => a.push(c.cible.clone()),
    }
    a.extend("-c mp4 -k h264 -f 60 -ac aac -ab 192 -fallback-cpu-encoding yes -exclude-metadata yes -v no".split(' ').map(String::from));
    if !sons.is_empty() {
        a.extend(["-a".into(), sons.join("|")]);
    }
    a.extend(["-o".into(), vers.to_string_lossy().into_owned()]);
    a
}

impl Film {
    pub fn lance(commande: Commande, carte: bool) -> std::io::Result<Self> {
        let d = dossier();
        std::fs::create_dir_all(&d)?;
        let fichier = d.join(nouveau_nom(commande.quoi));
        Self::vers(commande, carte, fichier)
    }

    fn vers(commande: Commande, carte: bool, fichier: PathBuf) -> std::io::Result<Self> {
        let j = journal();
        if let Some(d) = j.parent() {
            std::fs::create_dir_all(d)?;
        }
        let sortie = File::create(j)?;
        let mut c = if carte {
            // il refuse de démarrer pour une prise qui manque : on ne demande que ce qui est là
            let la = reponse("gpu-screen-recorder", &["--list-audio-devices"]).unwrap_or_default();
            let voulus = [(commande.son, "default_output"), (commande.micro, "default_input")];
            let sons: Vec<_> = voulus.into_iter().filter(|(v, n)| *v && la.lines().any(|l| l.split('|').next() == Some(n))).map(|(_, n)| n).collect();
            let mut c = Command::new("gpu-screen-recorder");
            c.args(options_de_la_carte(&commande, &sons, &fichier));
            c
        } else {
            let mut c = Command::new(std::env::current_exe().unwrap_or_else(|_| "givre-film".into()));
            c.arg("--moteur").arg(format!("{}={}", if commande.quoi == Quoi::Fenetre { "fenetre" } else { "ecran" }, commande.cible));
            if let Some(z) = &commande.zone {
                c.args(["--zone", &z.mot()]);
            }
            c.args(commande.son.then_some("--son")).args(commande.micro.then_some("--micro")).arg(&fichier);
            c
        };
        c.stdin(Stdio::null()).stdout(sortie.try_clone()?).stderr(sortie).process_group(0);
        // si nous disparaissons, le film se termine proprement au lieu de continuer tout seul
        unsafe { c.pre_exec(|| { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGINT); Ok(()) }) };
        let enfant = c.spawn()?;
        Ok(Self { commande, fichier, carte, pause: false, muet: false, finit: false, enfant, lance: Instant::now(), depuis: None, passe: Duration::ZERO, pose: (Instant::now(), Arc::default()) })
    }

    fn signale(&self, s: libc::c_int) {
        unsafe { libc::kill(self.enfant.id() as i32, s) };
    }
    pub fn temps(&self) -> Duration {
        self.passe + self.depuis.map_or(Duration::ZERO, |d| d.elapsed())
    }
    /// L'image arrive dans le fichier.
    pub fn commence(&self) -> bool {
        self.depuis.is_some() || self.pause
    }
    pub fn octets(&self) -> u64 {
        std::fs::metadata(&self.fichier).map_or(0, |m| m.len())
    }
    pub fn pause(&mut self) {
        if self.finit || !self.commence() {
            return;
        }
        self.signale(libc::SIGUSR2);
        self.pause = !self.pause;
        if self.pause {
            self.passe = self.temps();
            self.depuis = None;
        } else {
            self.depuis = Some(Instant::now());
        }
    }
    /// Coupe ou rend le micro, dans le film seulement : un appel en cours l'entend toujours.
    pub fn muet(&mut self) {
        self.muet = !self.muet;
        if !self.carte {
            return self.signale(libc::SIGUSR1);
        }
        let (n, muet) = (self.enfant.id(), self.muet);
        std::thread::spawn(move || {
            let l = reponse("pactl", &["-f", "json", "list", "source-outputs"]).unwrap_or_default();
            let s = reponse("pactl", &["-f", "json", "list", "sources"]).unwrap_or_default();
            for i in prises_du_micro(&l, &s, n) {
                reponse("pactl", &["set-source-output-mute", &i.to_string(), if muet { "1" } else { "0" }]);
            }
        });
    }
    pub fn arrete(&mut self) {
        if !self.finit {
            self.finit = true;
            if !self.pause {
                self.passe = self.temps();
            }
            self.depuis = None;
            self.signale(libc::SIGINT);
        }
    }

    /// Ce qui est filmé va sur le disque toutes les cinq secondes. Sinon il attend jusqu'à une minute dans la mémoire, et un jeu
    /// qui fige le PC ou une coupure de courant emporte cette minute.
    fn pose(&mut self) {
        let (quand, libre) = &mut self.pose;
        if self.depuis.is_none() || quand.elapsed() < Duration::from_secs(5) || Arc::strong_count(libre) > 1 {
            return;
        }
        *quand = Instant::now();
        let (fichier, en_route) = (self.fichier.clone(), libre.clone());
        std::thread::spawn(move || {
            let _ = File::open(fichier).and_then(|f| f.sync_data());
            drop(en_route);
        });
    }

    /// À appeler souvent. Rien tant que le film est en cours.
    pub fn regarde(&mut self) -> Option<Fin> {
        if self.depuis.is_none() && !self.pause && !self.finit && self.fichier.exists() {
            self.depuis = Some(Instant::now());
        }
        let Some(r) = self.enfant.try_wait().ok()? else {
            self.pose();
            return None;
        };
        let vide = self.octets() == 0;
        if vide {
            let _ = std::fs::remove_file(&self.fichier);
        }
        // une carte qui ne sait pas filmer s'arrête aussitôt : notre moteur prend la suite
        let tot = self.lance.elapsed() < Duration::from_secs(15) && vide;
        if self.carte && tot && !self.finit && self.commande.quoi != Quoi::Fenetre
            && let Ok(f) = Self::vers(self.commande.clone(), false, self.fichier.clone())
        {
            let _ = std::fs::write(session().join("givre-film.carte"), "non");
            *self = f;
            return None;
        }
        Some(match (vide, self.finit) {
            // 60 : la personne a fermé la question de COSMIC
            (true, false) if r.code() == Some(60) => Fin::Annule,
            (true, true) if self.temps() < Duration::from_secs(1) => Fin::Annule,
            (true, _) => Fin::Rate,
            (false, true) => Fin::Garde,
            // une fenêtre filmée puis fermée : c'est la fin normale de ce film
            (false, false) if r.success() => Fin::Garde,
            (false, false) => Fin::Coupe,
        })
    }
}

/// Les numéros des écoutes du micro que fait ce programme ; celles du son du PC viennent d'une prise « .monitor ».
fn prises_du_micro(ecoutes: &str, sources: &str, programme: u32) -> Vec<u64> {
    let lis = |t: &str| serde_json::from_str::<Vec<serde_json::Value>>(t).unwrap_or_default();
    let ecrans: Vec<u64> = lis(sources).iter().filter(|s| s["name"].as_str().is_some_and(|n| n.ends_with(".monitor"))).filter_map(|s| s["index"].as_u64()).collect();
    let a_nous = |e: &&serde_json::Value| e["properties"]["application.process.id"].as_str() == Some(&programme.to_string());
    lis(ecoutes).iter().filter(a_nous).filter(|e| e["source"].as_u64().is_some_and(|s| !ecrans.contains(&s))).filter_map(|e| e["index"].as_u64()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commande(quoi: Quoi, zone: Option<Zone>) -> Commande {
        Commande { quoi, cible: "DP-1".into(), zone, coin: (1920, 0), son: true, micro: true }
    }

    #[test]
    fn les_options_de_la_carte() {
        let o = |c, s: &[&str]| options_de_la_carte(&c, s, Path::new("/v/a.mp4")).join(" ");
        let e = o(commande(Quoi::Ecran, None), &["default_output", "default_input"]);
        assert!(e.starts_with("-w DP-1 -c mp4"), "{e}");
        assert!(e.ends_with("-a default_output|default_input -o /v/a.mp4"), "{e}");
        let z = o(commande(Quoi::Zone, Zone::lis("10,20,300,200,1920,1080")), &[]);
        assert!(z.starts_with("-w region -region 300x200+1930+20 "), "{z}");
        assert!(!z.contains("-a "), "sans prise de son, il ne faut pas en demander : {z}");
        assert!(o(commande(Quoi::Fenetre, None), &[]).starts_with("-w portal "));
    }

    #[test]
    fn la_carte() {
        assert!(sait_filmer("section=gpu_info\nvendor|nvidia\nsection=video_codecs\nh264\nhevc\nsection=image_formats\njpeg\n"));
        assert!(!sait_filmer("section=video_codecs\nh264_software\nsection=image_formats\nh264\n"));
        assert!(!sait_filmer(""));
    }

    #[test]
    fn les_mots() {
        let s = Duration::from_secs;
        assert_eq!([chrono(s(7)), chrono(s(247)), chrono(s(3753)), chrono(s(90_000))], ["0:07", "4:07", "1:02:33", "25:00:00"]);
        assert_eq!([duree(s(1)), duree(s(42)), duree(s(724)), duree(s(7510))], ["1 seconde", "42 secondes", "12 min 04 s", "2 h 05 min"]);
        assert_eq!([taille(340_000_000), taille(12_340_000_000), taille(900)], ["340 Mo", "12,3 Go", "0 Ko"]);
        assert_eq!(heures(731_000_000_000, 1920 * 1080), 91);
        assert_eq!(heures(1_000_000_000, 1920 * 1080), 0);
    }

    #[test]
    fn seul_notre_micro_se_coupe() {
        let sources = r#"[{"index":55,"name":"casque.monitor"},{"index":62,"name":"micro"}]"#;
        let e = r#"[{"index":7,"source":55,"properties":{"application.process.id":"42"}},{"index":8,"source":62,"properties":{"application.process.id":"42"}},{"index":9,"source":62,"properties":{"application.process.id":"50"}}]"#;
        assert_eq!(prises_du_micro(e, sources, 42), [8]);
        assert!(prises_du_micro("", "", 42).is_empty());
    }

    #[test]
    fn d_anciens_reglages_se_lisent() {
        let r: Reglages = serde_json::from_str(r#"{"micro":true}"#).unwrap();
        assert_eq!(r, Reglages { micro: true, ..Default::default() });
    }
}
