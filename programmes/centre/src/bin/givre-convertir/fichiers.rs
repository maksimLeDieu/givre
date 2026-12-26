//! Ce qui a été choisi : son genre, sa taille, sa durée. Et le nom des nouveaux fichiers.

use serde_json::Value;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::Read;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Genre {
    Video,
    Image,
    Son,
    Bureau,
    Pdf,
    #[default]
    Autre,
}

/// La lumière de l'image : un iPhone filme en HLG, les films en PQ.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lumiere {
    #[default]
    Normale,
    Hlg,
    Pq,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Piste {
    pub codec: String,
    /// En kbit/s, 0 quand le fichier ne le dit pas.
    pub debit: u32,
    pub voies: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fichier {
    pub chemin: PathBuf,
    pub nom: String,
    pub genre: Genre,
    pub octets: u64,
    /// En secondes.
    pub duree: f64,
    /// Comme on la voit, une fois tournée.
    pub largeur: u32,
    pub hauteur: u32,
    pub ips: f64,
    pub codec: String,
    pub pixels: String,
    pub lumiere: Lumiere,
    pub son: Option<Piste>,
    /// Le nombre de pages d'un PDF.
    pub pages: u32,
    /// Une image avec des parties transparentes.
    pub transparent: bool,
    /// Le programme qui lit ce genre de fichier n'y arrive pas.
    pub illisible: bool,
}

const VIDEOS: &[&str] = &[
    "mp4", "mov", "mkv", "webm", "avi", "m4v", "wmv", "flv", "mpg", "mpeg", "ts", "m2ts", "mts", "3gp", "ogv", "vob",
];
const IMAGES: &[&str] = &[
    "jpg", "jpeg", "jfif", "png", "webp", "heic", "heif", "avif", "bmp", "tif", "tiff", "gif", "svg", "jxl", "ico", "tga",
];
const SONS: &[&str] = &[
    "mp3", "wav", "flac", "ogg", "oga", "opus", "m4a", "aac", "wma", "aif", "aiff", "amr", "caf", "ac3",
];
const BUREAU: &[&str] = &[
    "doc", "docx", "docm", "dotx", "odt", "ott", "rtf", "xls", "xlsx", "xlsm", "ods", "ots", "ppt", "pptx", "pptm", "pps",
    "ppsx", "odp", "otp", "odg", "csv",
];

pub fn extension(chemin: &Path) -> String {
    chemin.extension().unwrap_or_default().to_string_lossy().to_lowercase()
}

pub fn genre(chemin: &Path) -> Genre {
    let e = extension(chemin);
    let dans = |l: &[&str]| l.contains(&e.as_str());
    if dans(VIDEOS) {
        Genre::Video
    } else if dans(IMAGES) {
        Genre::Image
    } else if dans(SONS) {
        Genre::Son
    } else if dans(BUREAU) {
        Genre::Bureau
    } else if e == "pdf" {
        Genre::Pdf
    } else {
        selon_le_debut(chemin)
    }
}

/// Un nom sans extension connue : les premiers octets parlent.
fn selon_le_debut(chemin: &Path) -> Genre {
    let mut d = [0; 12];
    // jamais sur un tuyau ou un appareil : la lecture n'en finirait pas
    if !fs::metadata(chemin).is_ok_and(|m| m.is_file()) || fs::File::open(chemin).and_then(|mut f| f.read_exact(&mut d)).is_err() {
        return Genre::Autre;
    }
    match &d {
        [0xff, 0xd8, 0xff, ..] | [0x89, b'P', b'N', b'G', ..] | [b'G', b'I', b'F', b'8', ..] => Genre::Image,
        [b'R', b'I', b'F', b'F', .., b'W', b'E', b'B', b'P'] => Genre::Image,
        [_, _, _, _, b'f', b't', b'y', b'p', b'h', b'e', ..] | [_, _, _, _, b'f', b't', b'y', b'p', b'm', b'i', b'f', b'1'] => Genre::Image,
        [_, _, _, _, b'f', b't', b'y', b'p', ..] | [0x1a, 0x45, 0xdf, 0xa3, ..] => Genre::Video,
        [b'%', b'P', b'D', b'F', ..] => Genre::Pdf,
        [b'I', b'D', b'3', ..] | [b'f', b'L', b'a', b'C', ..] | [b'O', b'g', b'g', b'S', ..] => Genre::Son,
        [b'R', b'I', b'F', b'F', .., b'W', b'A', b'V', b'E'] => Genre::Son,
        _ => Genre::Autre,
    }
}

impl Fichier {
    /// Sans rien lancer : la fenêtre s'ouvre avec cela.
    pub fn nouveau(chemin: PathBuf) -> Self {
        Self {
            nom: chemin.file_name().unwrap_or(chemin.as_os_str()).to_string_lossy().into_owned(),
            octets: fs::metadata(&chemin).map_or(0, |m| m.len()),
            genre: genre(&chemin),
            chemin,
            ..Self::default()
        }
    }

    /// Regarde dans le fichier. Un dixième de seconde environ.
    pub fn regarde(&mut self) {
        match self.genre {
            Genre::Video | Genre::Son => self.sonde(),
            Genre::Image if extension(&self.chemin) == "gif" => {
                self.sonde();
                // un GIF animé se traite comme un petit film
                self.genre = if self.duree > 0.2 && self.ips > 0. && !self.illisible { Genre::Video } else { Genre::Image };
                self.illisible = false;
                if self.genre == Genre::Image {
                    self.duree = 0.;
                }
            }
            Genre::Image => self.mesure_image(),
            Genre::Pdf => {
                let t = sortie(Command::new("pdfinfo").arg(&self.chemin));
                let pages = t.lines().find_map(|l| l.strip_prefix("Pages:"));
                self.pages = pages.and_then(|p| p.trim().parse().ok()).unwrap_or(0);
                self.illisible = self.pages == 0;
            }
            Genre::Bureau | Genre::Autre => {}
        }
    }

    fn sonde(&mut self) {
        let t = sortie(Command::new("ffprobe").args(["-v", "error", "-show_streams", "-show_format", "-of", "json", "-i"]).arg(&self.chemin));
        self.lit_sonde(&serde_json::from_str(&t).unwrap_or(Value::Null));
    }

    /// La réponse de ffprobe.
    pub fn lit_sonde(&mut self, v: &Value) {
        let nombre = |v: &Value| v.as_f64().or_else(|| v.as_str()?.parse().ok()).unwrap_or(0.);
        let vide = Vec::new();
        let pistes = v["streams"].as_array().unwrap_or(&vide);
        let genre = |s: &&Value, g| s["codec_type"] == g;
        self.duree = nombre(&v["format"]["duration"]);
        // la pochette d'un morceau n'est pas un film
        let film = pistes.iter().filter(|s| genre(s, "video")).find(|s| s["disposition"]["attached_pic"] != 1);
        if let Some(s) = film {
            if self.duree <= 0. {
                self.duree = nombre(&s["duration"]);
            }
            let (mut l, h) = (nombre(&s["width"]), nombre(&s["height"]));
            // des points plus larges que hauts, sur les vieux DVD
            if let Some((a, b)) = s["sample_aspect_ratio"].as_str().and_then(|r| r.split_once(':')) {
                let (a, b): (f64, f64) = (a.parse().unwrap_or(1.), b.parse().unwrap_or(1.));
                if a > 0. && b > 0. {
                    l = (l * a / b).round();
                }
            }
            let tour = s["side_data_list"].as_array().into_iter().flatten().map(|d| nombre(&d["rotation"])).find(|r| *r != 0.);
            let couche = tour.unwrap_or_else(|| nombre(&s["tags"]["rotate"])).abs() as i64 % 180 == 90;
            (self.largeur, self.hauteur) = if couche { (h as u32, l as u32) } else { (l as u32, h as u32) };
            self.ips = [&s["avg_frame_rate"], &s["r_frame_rate"]]
                .into_iter()
                .filter_map(|r| {
                    let (a, b) = r.as_str()?.split_once('/')?;
                    let r = a.parse::<f64>().ok()? / b.parse::<f64>().ok()?;
                    (r.is_finite() && r > 0. && r <= 480.).then_some(r)
                })
                .next()
                .unwrap_or(30.);
            self.codec = s["codec_name"].as_str().unwrap_or_default().into();
            self.pixels = s["pix_fmt"].as_str().unwrap_or_default().into();
            self.lumiere = match s["color_transfer"].as_str() {
                Some("arib-std-b67") => Lumiere::Hlg,
                Some("smpte2084") => Lumiere::Pq,
                _ => Lumiere::Normale,
            };
        }
        self.son = pistes.iter().find(|s| genre(s, "audio")).map(|s| Piste {
            codec: s["codec_name"].as_str().unwrap_or_default().into(),
            debit: (nombre(&s["bit_rate"]) / 1000.).round() as u32,
            voies: nombre(&s["channels"]) as u32,
        });
        match self.genre {
            // un « .mp4 » ou un « .webm » qui ne contient que du son
            Genre::Video if film.is_none() && self.son.is_some() => self.genre = Genre::Son,
            Genre::Video | Genre::Image => self.illisible = film.is_none() || self.largeur == 0,
            _ => self.illisible = self.son.is_none(),
        }
    }

    fn mesure_image(&mut self) {
        let t = sortie(Command::new("vipsheader").arg("-a").arg(&self.chemin));
        let champ = |n: &str| t.lines().find_map(|l| l.strip_prefix(n)?.strip_prefix(": ")).unwrap_or_default();
        self.largeur = champ("width").parse().unwrap_or(0);
        self.hauteur = champ("height").parse().unwrap_or(0);
        self.transparent = matches!(champ("bands"), "2" | "4") && champ("interpretation") != "cmyk";
        if champ("orientation").parse::<u8>().is_ok_and(|o| o >= 5) {
            std::mem::swap(&mut self.largeur, &mut self.hauteur);
        }
        if self.largeur == 0 {
            // BMP, ICO : ffmpeg les connaît
            self.sonde();
            self.duree = 0.;
        }
    }

    /// « 1 min 32 · 1920 × 1080 · 184 Mo »
    pub fn details(&self) -> String {
        let mut l = Vec::new();
        if self.duree >= 0.1 {
            l.push(duree(self.duree));
        }
        if self.largeur > 0 {
            l.push(format!("{} × {}", self.largeur, self.hauteur));
        }
        if self.pages > 0 {
            l.push(format!("{} page{}", self.pages, if self.pages > 1 { "s" } else { "" }));
        }
        l.push(taille(self.octets));
        l.join("  ·  ")
    }
}

fn sortie(c: &mut Command) -> String {
    let s = c.env("VIPS_WARNING", "0").stdin(Stdio::null()).stderr(Stdio::null()).output();
    s.map_or_else(|_| String::new(), |s| String::from_utf8_lossy(&s.stdout).into_owned())
}

pub fn taille(octets: u64) -> String {
    for (n, unite) in [(1e9, "Go"), (1e6, "Mo"), (1e3, "Ko")] {
        let v = octets as f64 / n;
        if v >= 1. {
            // vers le bas : « 9,9 Mo » ne doit jamais devenir « 10 Mo »
            let t = if v < 10. { format!("{:.1}", (v * 10.).floor() / 10.) } else { format!("{:.0}", v.floor()) };
            return format!("{} {unite}", t.strip_suffix(".0").unwrap_or(&t).replace('.', ","));
        }
    }
    format!("{octets} octet{}", if octets > 1 { "s" } else { "" })
}

/// « 45 s », « 1 min 32 », « 1 h 04 min »
pub fn duree(s: f64) -> String {
    let t = s.round().max(1.) as u64;
    match (t / 3600, t / 60 % 60, t % 60) {
        (0, 0, s) => format!("{s} s"),
        (0, m, 0) => format!("{m} min"),
        (0, m, s) => format!("{m} min {s:02}"),
        (h, 0, _) => format!("{h} h"),
        (h, m, _) => format!("{h} h {m:02} min"),
    }
}

// ---------------------------------------------------------------- noms

/// L'ordre que l'on voit dans Fichiers : « page 2 » avant « page 10 ».
fn cle(p: &Path) -> Vec<(u64, String)> {
    let nom = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let mut l = vec![(0_u64, String::new())];
    let mut chiffres = false;
    for c in nom.chars() {
        let d = c.to_digit(10);
        if d.is_some() && !chiffres {
            l.push((0, String::new()));
        }
        chiffres = d.is_some();
        let fin = l.last_mut().expect("jamais vide");
        match d {
            Some(d) => fin.0 = fin.0.saturating_mul(10).saturating_add(u64::from(d)),
            None => fin.1.push(c),
        }
    }
    l
}

/// Dans l'ordre des noms, et chacun une seule fois.
pub fn range(mut l: Vec<PathBuf>) -> Vec<PathBuf> {
    l.sort_by_cached_key(|p| (cle(p), p.clone()));
    l.dedup();
    l
}

/// Ce qu'un système de fichiers de Linux accepte pour un nom, en octets.
const NOM_MAX: usize = 255;

/// « film (Discord).mp4 », puis « film (Discord) 2.mp4 ». Le nom d'origine est gardé octet par octet,
/// et raccourci seulement quand il ne tiendrait plus.
pub fn nom(original: &OsStr, precision: &str, ext: &str, n: u32) -> OsString {
    let mut fin = String::new();
    if !precision.is_empty() {
        fin = format!(" ({precision})");
    }
    if n > 1 {
        fin.push_str(&format!(" {n}"));
    }
    if !ext.is_empty() {
        fin.push('.');
        fin.push_str(ext);
    }
    let base = Path::new(original).file_stem().unwrap_or(original).as_bytes();
    let mut coupe = base.len().min(NOM_MAX - fin.len());
    // pas au milieu d'une lettre accentuée
    while coupe < base.len() && coupe > 0 && base[coupe] & 0xc0 == 0x80 {
        coupe -= 1;
    }
    let mut o = base[..coupe].to_vec();
    o.extend_from_slice(fin.as_bytes());
    OsString::from_vec(o)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn noms_des_copies() {
        let n = |o: &str, p, e, i| nom(OsStr::new(o), p, e, i).into_string().unwrap();
        assert_eq!(n("film.mov", "Discord", "mp4", 1), "film (Discord).mp4");
        assert_eq!(n("film.mov", "Discord", "mp4", 2), "film (Discord) 2.mp4");
        assert_eq!(n("photo.HEIC", "", "jpg", 1), "photo.jpg");
        assert_eq!(n("photo.HEIC", "", "jpg", 3), "photo 3.jpg");
        assert_eq!(n("l'été \"2026\".v2.mp4", "Discord", "mp4", 1), "l'été \"2026\".v2 (Discord).mp4");
        assert_eq!(n("-rf.mp4", "", "mp3", 1), "-rf.mp3");
        assert_eq!(n("rapport.pdf", "images", "", 1), "rapport (images)");
        assert_eq!(n("sans extension", "", "jpg", 1), "sans extension.jpg");
    }

    #[test]
    fn dans_l_ordre_des_noms() {
        let l = ["/a/page 10.jpg", "/a/page 2.jpg", "/a/Page 1.jpg", "/a/page 2.jpg"].map(PathBuf::from).to_vec();
        assert_eq!(range(l), ["/a/Page 1.jpg", "/a/page 2.jpg", "/a/page 10.jpg"].map(PathBuf::from));
    }

    #[test]
    fn nom_trop_long_reste_valide() {
        let long = format!("{}.mp4", "é".repeat(125));
        let r = nom(OsStr::new(&long), "Discord", "mp4", 12);
        assert!(r.len() <= NOM_MAX);
        assert!(r.into_string().unwrap().ends_with("é (Discord) 12.mp4"));
    }

    #[test]
    fn nom_qui_n_est_pas_du_texte() {
        let r = nom(OsStr::from_bytes(b"caf\xe9.avi"), "Discord", "mp4", 1);
        assert_eq!(r.as_bytes(), b"caf\xe9 (Discord).mp4");
    }

    #[test]
    fn genres() {
        for (n, g) in [("a.MP4", Genre::Video), ("b.HEIC", Genre::Image), ("c.docx", Genre::Bureau), ("d.pdf", Genre::Pdf), ("e.wav", Genre::Son), ("/pas/la", Genre::Autre)] {
            assert_eq!(genre(Path::new(n)), g, "{n}");
        }
    }

    #[test]
    fn portrait_d_un_telephone() {
        let mut f = Fichier { genre: Genre::Video, ..Fichier::default() };
        f.lit_sonde(&json!({"format": {"duration": "12.5"}, "streams": [
            {"codec_type": "audio", "codec_name": "aac", "bit_rate": "128000", "channels": 2},
            {"codec_type": "video", "codec_name": "hevc", "width": 1920, "height": 1080, "avg_frame_rate": "30000/1001",
             "color_transfer": "arib-std-b67", "side_data_list": [{"side_data_type": "Display Matrix", "rotation": -90}]}]}));
        assert_eq!((f.largeur, f.hauteur, f.lumiere), (1080, 1920, Lumiere::Hlg));
        assert!((f.ips - 29.97).abs() < 0.01 && f.duree == 12.5 && !f.illisible);
        assert_eq!(f.son, Some(Piste { codec: "aac".into(), debit: 128, voies: 2 }));
    }

    #[test]
    fn pochette_et_son_seul() {
        let mut f = Fichier { genre: Genre::Son, ..Fichier::default() };
        f.lit_sonde(&json!({"format": {"duration": "200"}, "streams": [{"codec_type": "audio", "codec_name": "mp3"},
            {"codec_type": "video", "codec_name": "png", "width": 600, "height": 600, "disposition": {"attached_pic": 1}}]}));
        assert_eq!((f.largeur, f.illisible), (0, false));
        let mut f = Fichier { genre: Genre::Video, ..Fichier::default() };
        f.lit_sonde(&json!({"streams": [{"codec_type": "audio", "codec_name": "opus"}]}));
        assert_eq!(f.genre, Genre::Son);
        f.lit_sonde(&Value::Null);
        assert!(f.illisible);
    }

    #[test]
    fn tailles_et_durees() {
        assert_eq!([taille(19_999_999), taille(9_960_000), taille(184_300_000), taille(1), taille(2_000_000_000)], ["19 Mo", "9,9 Mo", "184 Mo", "1 octet", "2 Go"]);
        assert_eq!([duree(0.2), duree(45.), duree(92.), duree(120.), duree(3840.)], ["1 s", "45 s", "1 min 32", "2 min", "1 h 04 min"]);
    }
}
