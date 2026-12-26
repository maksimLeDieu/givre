//! Ce qu'on peut faire de cette sélection : seulement ce qui marche pour tout ce qui a été choisi.

use crate::fichiers::{Fichier, Genre, extension, taille};
use crate::moteur::{Choix, Pour, deja_bon, son_leger};
use crate::reglages::{self, COURRIEL, DISCORD, GIF_MAX};

#[derive(Clone, Debug, PartialEq)]
pub struct Proposition {
    pub choix: Choix,
    pub icone: &'static str,
    pub titre: String,
    pub detail: String,
    /// Faux : montré, mais il n'y a rien à faire.
    pub possible: bool,
}

fn p(choix: Choix, icone: &'static str, titre: impl Into<String>, detail: impl Into<String>) -> Proposition {
    Proposition { choix, icone, titre: titre.into(), detail: detail.into(), possible: true }
}

/// « 1280 × 720, image nette »
fn apercu(f: &Fichier, max: u64) -> String {
    match reglages::plan(f, max, f.duree) {
        None => "Trop longue : je te propose mieux".into(),
        Some(p) if p.laid => "L'image serait floue : je te propose mieux".into(),
        Some(p) => format!("Image nette, en {} × {}", p.largeur, p.hauteur),
    }
}

fn limite(l: &[Fichier], max: u64, pour: Pour) -> Proposition {
    let (icone, titre, mut detail) = match pour {
        Pour::Discord => ("chat-symbolic", format!("Moins de {}, pour Discord", taille(max)), "La limite sans abonnement".to_owned()),
        _ => ("mail-send-symbolic", format!("E-mail, moins de {}", taille(max)), "Limite de Gmail et Yahoo".to_owned()),
    };
    let bon = l.iter().all(|f| deja_bon(f, max));
    if bon {
        detail = if l.len() > 1 { "Déjà bons : envoie-les tels quels" } else { "Déjà bon : envoie-le tel quel" }.into();
    } else if let ([f], Pour::Discord) = (l, pour)
        && f.genre == Genre::Video
    {
        detail = apercu(f, max);
    } else if l.len() > 1 {
        detail = "Chaque fichier, l'un après l'autre".into();
    }
    Proposition { possible: !bon, ..p(Choix::Limite(max, pour, None), icone, titre, detail) }
}

/// Ce qui convient, ou la phrase qui dit pourquoi rien ne convient. La première proposition est la principale.
pub fn propose(l: &[Fichier], legere: Option<u64>, gs: bool) -> Result<Vec<Proposition>, String> {
    let plusieurs = l.len() > 1;
    let a = |g: Genre| l.iter().any(|f| f.genre == g);
    let seulement = |g: &[Genre]| l.iter().all(|f| g.contains(&f.genre));
    let ext = |e: &[&str]| l.iter().all(|f| e.contains(&extension(&f.chemin).as_str()));
    if let Some(f) = l.iter().find(|f| f.illisible) {
        return Err(format!("Je n'arrive pas à lire « {} ». Il est abîmé, incomplet, ou protégé par un mot de passe.", f.nom));
    }
    if let Some(f) = l.iter().find(|f| f.genre == Genre::Autre) {
        return Err(format!("Je ne sais pas convertir « {} ». Choisis des vidéos, des images, des sons, des documents ou des PDF.", f.nom));
    }
    let mut r = Vec::new();
    let duree: f64 = l.iter().map(|f| f.duree).sum();
    let environ = |kbit: f64| format!("Environ {}", taille((duree * kbit * 125.) as u64));
    let avec_son = l.iter().all(|f| f.son.is_some());
    if seulement(&[Genre::Video]) {
        r.push(limite(l, DISCORD, Pour::Discord));
        r.push(limite(l, COURRIEL, Pour::Courriel));
        r.push(p(Choix::Limite(0, Pour::Libre, None), "disk-usage-analyzer-symbolic", "Taille au choix", "C'est toi qui dis combien"));
        let copie = l.iter().all(reglages::partout);
        let deja = copie && ext(&["mp4"]);
        if !deja {
            r.push(p(Choix::Mp4, "video-x-generic-symbolic", "MP4 qui marche partout", if copie { "Rapide, et sans rien perdre" } else { "Téléphone, télé, vieux PC" }));
        }
        if avec_son {
            r.push(p(Choix::Mp3, "audio-x-generic-symbolic", "Seulement le son (MP3)", environ(192.)));
        }
        if l.iter().all(|f| f.duree <= GIF_MAX) && !ext(&["gif"]) {
            r.push(p(Choix::Gif, "image-loading-symbolic", "GIF animé", "Sans le son, pour réagir"));
        }
    } else if seulement(&[Genre::Image]) {
        if l.iter().any(|f| f.octets > DISCORD) {
            r.push(limite(l, DISCORD, Pour::Discord));
        }
        if !ext(&["jpg", "jpeg"]) {
            r.push(p(Choix::Jpg, "image-x-generic-symbolic", "JPG", "S'ouvre partout"));
        }
        let avant: u64 = l.iter().map(|f| f.octets).sum();
        match legere {
            Some(t) if t as f64 > avant as f64 * 0.9 => {}
            Some(t) => r.push(p(Choix::ImageLegere, "go-down-symbolic", if plusieurs { "Plus légères" } else { "Plus légère" }, format!("Environ {} au lieu de {}", taille(t), taille(avant)))),
            None => r.push(p(Choix::ImageLegere, "go-down-symbolic", if plusieurs { "Plus légères" } else { "Plus légère" }, "Je calcule…")),
        }
        if !ext(&["png"]) {
            r.push(p(Choix::Png, "applications-graphics-symbolic", "PNG", "Sans aucune perte, plus lourd"));
        }
        if !ext(&["webp"]) {
            r.push(p(Choix::Webp, "web-browser-symbolic", "WebP", "Léger, pour un site"));
        }
        r.push(if plusieurs {
            p(Choix::UnPdf, "x-office-document-symbolic", "Un seul PDF", format!("{} pages, dans l'ordre des noms", l.len()))
        } else {
            p(Choix::Pdf, "x-office-document-symbolic", "PDF", "Une page A4, prête à imprimer")
        });
    } else if seulement(&[Genre::Son]) {
        if l.iter().any(|f| f.octets > DISCORD) {
            r.push(limite(l, DISCORD, Pour::Discord));
        }
        if !ext(&["mp3"]) {
            r.push(p(Choix::Mp3, "audio-x-generic-symbolic", "MP3", format!("Marche partout, {}", environ(192.).to_lowercase())));
        }
        if let [f] = l
            && let Some(d) = son_leger(f)
        {
            r.push(p(Choix::SonLeger, "go-down-symbolic", "Plus léger", environ(f64::from(d))));
        } else if plusieurs && l.iter().any(|f| son_leger(f).is_some()) {
            r.push(p(Choix::SonLeger, "go-down-symbolic", "Plus légers", "En MP3, pour envoyer"));
        }
        if !ext(&["wav"]) {
            r.push(p(Choix::Wav, "audio-speakers-symbolic", "WAV", "Pour un logiciel de montage"));
        }
        let parfait = l.iter().all(|f| f.son.as_ref().is_some_and(|s| s.codec.starts_with("pcm") || s.codec == "alac"));
        if parfait {
            r.push(p(Choix::Flac, "emblem-music-symbolic", "FLAC", "Sans aucune perte, moitié moins lourd"));
        }
    } else if seulement(&[Genre::Video, Genre::Son]) && avec_son {
        r.push(p(Choix::Mp3, "audio-x-generic-symbolic", "Seulement le son (MP3)", environ(192.)));
        if l.iter().any(|f| !deja_bon(f, DISCORD)) {
            r.push(limite(l, DISCORD, Pour::Discord));
        }
    } else if seulement(&[Genre::Bureau, Genre::Pdf, Genre::Image]) {
        if plusieurs {
            r.push(p(Choix::UnPdf, "x-office-document-symbolic", "Réunir en un seul PDF", format!("{} fichiers, dans l'ordre des noms", l.len())));
        }
        if a(Genre::Bureau) && !a(Genre::Pdf) {
            r.push(p(Choix::Pdf, "document-print-symbolic", if plusieurs { "Un PDF pour chacun" } else { "PDF" }, "Se lit partout, et ne bouge plus"));
        }
        if seulement(&[Genre::Pdf]) {
            if gs {
                r.push(p(Choix::PdfLeger, "go-down-symbolic", if plusieurs { "Plus légers" } else { "Plus léger" }, "Les images à 150 points par pouce"));
            }
            r.push(p(Choix::PdfImages, "image-x-generic-symbolic", "En images", if plusieurs { "Un dossier de JPG par PDF" } else { "Chaque page en JPG" }));
        }
    } else if seulement(&[Genre::Video, Genre::Son, Genre::Image]) && l.iter().any(|f| f.octets > DISCORD) {
        r.push(limite(l, DISCORD, Pour::Discord));
    }
    if r.is_empty() {
        return Err("Ces fichiers sont trop différents pour aller ensemble. Choisis seulement des vidéos, des images, des sons ou des documents.".into());
    }
    // la principale doit pouvoir servir
    if let Some(i) = r.iter().position(|x| x.possible)
        && i > 0
    {
        let premiere = r.remove(i);
        r.insert(0, premiere);
    }
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fichiers::Piste;

    fn f(nom: &str, octets: u64) -> Fichier {
        let mut f = Fichier { octets, genre: crate::fichiers::genre(nom.as_ref()), ..Fichier::nouveau(nom.into()) };
        f.octets = octets;
        if matches!(f.genre, Genre::Video | Genre::Son) {
            f.duree = 60.;
            f.son = Some(Piste { codec: "aac".into(), debit: 128, voies: 2 });
        }
        if f.genre == Genre::Video {
            (f.largeur, f.hauteur, f.ips, f.codec, f.pixels) = (1920, 1080, 30., "h264".into(), "yuv420p".into());
        }
        f
    }

    fn titres(l: &[Fichier]) -> Vec<String> {
        propose(l, None, true).unwrap().into_iter().map(|p| p.titre).collect()
    }

    #[test]
    fn une_video() {
        let mut v = f("clip.mov", 184_000_000);
        assert_eq!(titres(&[v.clone()]), ["Moins de 20 Mo, pour Discord", "E-mail, moins de 25 Mo", "Taille au choix", "MP4 qui marche partout", "Seulement le son (MP3)"]);
        v.duree = 8.;
        v.son = None;
        assert!(titres(&[v.clone()]).contains(&"GIF animé".into()) && !titres(&[v.clone()]).contains(&"Seulement le son (MP3)".into()));
        // déjà léger et lisible partout : on le dit, et la suite passe devant
        let petit = f("clip.mp4", 5_000_000);
        let r = propose(&[petit], None, true).unwrap();
        assert!(r[0].possible && r.iter().any(|p| !p.possible && p.detail.starts_with("Déjà bon")));
    }

    #[test]
    fn des_images() {
        assert_eq!(titres(&[f("a.heic", 2_000_000)]), ["JPG", "Plus légère", "PNG", "WebP", "PDF"]);
        assert_eq!(titres(&[f("a.jpg", 30_000_000), f("b.jpg", 1)]), ["Moins de 20 Mo, pour Discord", "Plus légères", "PNG", "WebP", "Un seul PDF"]);
        // rien à gagner : pas proposé
        assert!(propose(&[f("a.jpg", 1000)], Some(990), true).unwrap().iter().all(|p| p.choix != Choix::ImageLegere));
    }

    #[test]
    fn des_documents_et_des_melanges() {
        assert_eq!(titres(&[f("a.docx", 1)]), ["PDF"]);
        assert_eq!(titres(&[f("a.pdf", 1)]), ["Plus léger", "En images"]);
        assert_eq!(titres(&[f("a.pdf", 1), f("b.pdf", 1)])[0], "Réunir en un seul PDF");
        assert_eq!(titres(&[f("a.pdf", 1), f("b.docx", 1), f("c.png", 1)]), ["Réunir en un seul PDF"]);
        assert_eq!(titres(&[f("a.mp4", 1), f("b.wav", 1)]), ["Seulement le son (MP3)"]);
        assert!(propose(&[f("a.mp4", 1), f("b.pdf", 1)], None, true).is_err());
        assert!(propose(&[f("a.zip", 1)], None, true).unwrap_err().contains("a.zip"));
        assert!(propose(&[f("a.pdf", 1)], None, false).unwrap().iter().all(|p| p.choix != Choix::PdfLeger));
    }
}
