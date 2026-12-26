//! Les réglages d'une vidéo ou d'un son pour tenir sous une taille. Que du calcul : rien n'est lancé ici.

use crate::fichiers::{Fichier, Lumiere, Piste};

/// La limite de Discord sans abonnement, en octets : 20 Mo depuis le 13 août 2026, 10 Mo avant.
/// Lue le 25 décembre 2026 sur support.discord.com (« File Attachments FAQ »).
pub const DISCORD: u64 = 20_000_000;
/// La plus grande pièce jointe de Gmail, en octets.
pub const COURRIEL: u64 = 25_000_000;
/// Les petits côtés essayés, du plus beau au plus petit.
const COTES: [u32; 8] = [2160, 1440, 1080, 720, 540, 480, 360, 240];
/// Sous ce petit côté, l'image est floue en plein écran.
const NET: u32 = 480;
/// Un GIF plus long serait énorme.
pub const GIF_MAX: f64 = 20.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Son {
    /// En kbit/s.
    pub debit: u32,
    pub voies: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    /// Assez de place : la qualité commande, avec un plafond en kbit/s.
    Qualite(u32),
    /// Peu de place : deux passes, et ce débit en kbit/s.
    DeuxPasses(u32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub largeur: u32,
    pub hauteur: u32,
    /// Seulement s'il faut baisser le nombre d'images par seconde.
    pub ips: Option<f64>,
    pub son: Option<Son>,
    pub mode: Mode,
    /// En secondes : le début seulement, quand c'est plus court que la vidéo.
    pub duree: f64,
    /// L'image sera floue : à dire avant.
    pub laid: bool,
}

fn pair(v: f64) -> u32 {
    ((v / 2.).round() as u32 * 2).max(2)
}

/// Les dimensions pour ce petit côté, paires comme H.264 les veut.
pub fn dimensions(f: &Fichier, cote: u32) -> (u32, u32) {
    let (l, h) = (f64::from(f.largeur.max(2)), f64::from(f.hauteur.max(2)));
    let r = (f64::from(cote) / l.min(h)).min(1.);
    (pair(l * r), pair(h * r))
}

/// Le débit d'une image correcte avec x264, en kbit/s : 2200 en 1080p à 30 images par seconde, 1200 en 720p,
/// 650 en 480p. Le double d'images ne demande pas le double de place.
pub fn besoin(l: u32, h: u32, ips: f64) -> f64 {
    0.0402 * (f64::from(l) * f64::from(h)).powf(0.75) * (ips / 30.).sqrt()
}

/// Le son laisse la place à l'image quand il y en a peu.
fn choix_du_son(total: f64, s: &Piste) -> Son {
    let (debit, voies) = match total {
        t if t >= 2500. => (160, 2),
        t if t >= 1500. => (128, 2),
        t if t >= 650. => (96, 2),
        t if t >= 300. => (64, 1),
        t if t >= 150. => (48, 1),
        _ => (32, 1),
    };
    let voies = voies.min(s.voies.max(1));
    Son { debit: if voies == 1 { debit.min(96) } else { debit }, voies }
}

/// Ce que le fichier MP4 prend en plus de l'image et du son, en kbit/s : 16 octets par image, 8 par paquet de son.
fn emballage(ips: f64, son: bool) -> f64 {
    (ips * 16. + if son { 47. * 8. } else { 0. }) * 8. / 1000.
}

/// Le meilleur choix honnête pour `duree` secondes en moins de `limite` octets. `None` : même tout petit, ce n'est pas possible.
pub fn plan(f: &Fichier, limite: u64, duree: f64) -> Option<Plan> {
    let duree = duree.max(0.1);
    // 8 Ko pour l'en-tête, et 1,5 % de prudence
    let total = limite.saturating_sub(8_000) as f64 * 8. * 0.985 / duree / 1000.;
    let son = f.son.as_ref().map(|s| choix_du_son(total, s));
    let ips = f.ips.clamp(1., 240.);
    let reste = |i: f64| total - son.map_or(0., |s| f64::from(s.debit)) - emballage(i, son.is_some());
    let source = f.largeur.min(f.hauteur).max(2);

    let mut essais: Vec<(u32, f64)> = Vec::new();
    for c in std::iter::once(source).chain(COTES.into_iter().filter(|c| *c < source)) {
        // 60 images par seconde : agréable dans un jeu, tant que l'image reste grande
        if ips > 32. && c >= 720 {
            essais.push((c, ips.min(60.)));
        }
        essais.push((c, ips.min(30.)));
    }
    let tient = |&(c, i): &(u32, f64)| {
        let (l, h) = dimensions(f, c);
        reste(i) >= besoin(l, h, i)
    };
    let valeur = |&(c, i): &(u32, f64)| {
        let (l, h) = dimensions(f, c);
        besoin(l, h, 30.) * if i > 32. { 1.9 } else { 1. }
    };
    let meilleur = essais.iter().filter(|e| tient(e)).max_by(|a, b| valeur(a).total_cmp(&valeur(b))).copied();
    let (cote, i) = match meilleur {
        Some(m) => m,
        None => {
            // le plus petit, et moins d'images : flou, mais tout y est
            let m = (source.min(240), ips.min(15.));
            let (l, h) = dimensions(f, m.0);
            if reste(m.1) < besoin(l, h, m.1) * 0.45 {
                return None;
            }
            m
        }
    };
    let (largeur, hauteur) = dimensions(f, cote);
    let video = reste(i).max(1.);
    let beau = besoin(largeur, hauteur, i) * 3.;
    Some(Plan {
        largeur,
        hauteur,
        ips: (i < ips * 0.95).then_some(i),
        son,
        mode: if video >= beau { Mode::Qualite(video as u32) } else { Mode::DeuxPasses(video as u32) },
        duree,
        laid: cote < NET && cote < source,
    })
}

/// Le plus long début de la vidéo qui reste net, en secondes.
pub fn debut_net(f: &Fichier, limite: u64) -> Option<f64> {
    [120., 60., 30., 15.].into_iter().filter(|d| *d < f.duree * 0.9).find(|d| plan(f, limite, *d).is_some_and(|p| !p.laid))
}

/// La taille qu'il faudrait pour garder toute la vidéo nette, arrondie à 5 Mo.
pub fn taille_nette(f: &Fichier) -> u64 {
    let (l, h) = dimensions(f, f.largeur.min(f.hauteur).min(720));
    let debit = besoin(l, h, f.ips.min(30.)) + 128. + emballage(30., true);
    ((debit * 1000. / 8. * f.duree * 1.03 / 5e6).ceil() * 5e6) as u64
}

/// Le débit d'un son seul, en kbit/s, pour tenir sous la limite. `None` : trop long.
pub fn son_seul(duree: f64, limite: u64) -> Option<u32> {
    let place = limite.saturating_sub(20_000) as f64 * 8. * 0.98 / duree.max(0.1) / 1000.;
    [320, 256, 192, 160, 128, 112, 96, 80, 64, 48, 32].into_iter().find(|d| f64::from(*d) <= place)
}

/// Les filtres de ffmpeg : cadence, dimensions, puis des couleurs que tout le monde sait lire.
pub fn filtre(f: &Fichier, l: u32, h: u32, ips: Option<f64>) -> String {
    let mut v = Vec::new();
    if let Some(i) = ips {
        v.push(format!("fps={i:.3}"));
    }
    let couleurs = ["rgb", "bgr", "gbr", "pal", "argb", "abgr"].iter().any(|p| f.pixels.starts_with(p));
    let matrice = if couleurs { ":out_color_matrix=bt709:out_range=tv" } else { "" };
    v.push(format!("scale={l}:{h}:flags=lanczos{matrice}"));
    if let Some(entree) = match f.lumiere {
        Lumiere::Normale => None,
        Lumiere::Hlg => Some("arib-std-b67"),
        Lumiere::Pq => Some("smpte2084"),
    } {
        v.push(format!("zscale=tin={entree}:min=bt2020nc:pin=bt2020:rin=tv:t=linear:npl=203"));
        // 203 nits deviennent le blanc ; au-dessus, jusqu'à 1000, les reflets sont adoucis au lieu d'être coupés.
        // Comparé avec la même image en couleurs normales : « hable », l'habituel, la rendait un tiers plus sombre.
        v.push("format=gbrpf32le,zscale=p=bt709,tonemap=mobius:param=0.7:desat=0:peak=4.93,zscale=t=bt709:m=bt709:r=tv".into());
    }
    v.push("format=yuv420p,setsar=1".into());
    v.join(",")
}

/// Les couleurs sont écrites dans le fichier quand c'est nous qui les avons choisies.
pub fn marque_couleurs(f: &Fichier) -> bool {
    f.lumiere != Lumiere::Normale || filtre(f, 2, 2, None).contains("out_color_matrix")
}

/// Déjà lisible partout : il suffit de changer l'emballage.
pub fn partout(f: &Fichier) -> bool {
    f.codec == "h264"
        && f.pixels == "yuv420p"
        && f.largeur.min(f.hauteur) <= 1080
        && f.ips <= 61.
        && f.son.as_ref().is_none_or(|s| matches!(s.codec.as_str(), "aac" | "mp3") && s.voies <= 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn film(l: u32, h: u32, ips: f64, duree: f64) -> Fichier {
        let son = Some(Piste { codec: "aac".into(), debit: 192, voies: 2 });
        Fichier { largeur: l, hauteur: h, ips, duree, son, codec: "h264".into(), pixels: "yuv420p".into(), ..Fichier::default() }
    }

    /// Le total promis, en octets.
    fn poids(p: &Plan) -> f64 {
        let (Mode::Qualite(v) | Mode::DeuxPasses(v)) = p.mode;
        (f64::from(v) + p.son.map_or(0., |s| f64::from(s.debit))) * 1000. / 8. * p.duree
    }

    #[test]
    fn jamais_plus_que_la_limite() {
        for limite in [2_000_000, 10_000_000, DISCORD, COURRIEL, 100_000_000] {
            for (l, h) in [(1920, 1080), (1080, 1920), (3840, 2160), (640, 361), (853, 480)] {
                for ips in [15., 24., 29.97, 60., 144.] {
                    for duree in [0.5, 8., 45., 90., 200., 600., 1800., 7200.] {
                        let Some(p) = plan(&film(l, h, ips, duree), limite, duree) else { continue };
                        assert!(poids(&p) < limite as f64, "{limite} {l}x{h} {ips} {duree} {p:?}");
                        assert!(p.largeur % 2 == 0 && p.hauteur % 2 == 0 && p.largeur <= l + 1 && p.hauteur <= h + 1);
                    }
                }
            }
        }
    }

    #[test]
    fn un_clip_de_jeu_garde_ses_images() {
        // 30 s, 1080p60 : tout tient
        let p = plan(&film(1920, 1080, 60., 30.), DISCORD, 30.).unwrap();
        assert_eq!((p.largeur, p.hauteur, p.ips, p.laid), (1920, 1080, None, false));
        // 1 min : 720p, mais toujours fluide
        let p = plan(&film(1920, 1080, 60., 60.), DISCORD, 60.).unwrap();
        assert_eq!((p.largeur, p.hauteur, p.ips), (1280, 720, None));
        // un clip très court n'a pas besoin de deux passes
        assert!(matches!(plan(&film(1280, 720, 30., 6.), DISCORD, 6.).unwrap().mode, Mode::Qualite(_)));
    }

    #[test]
    fn dix_minutes_se_disent_avant() {
        let f = film(1920, 1080, 60., 600.);
        let p = plan(&f, 10_000_000, f.duree).unwrap();
        assert!(p.laid && p.hauteur == 240 && p.son.unwrap().voies == 1);
        assert!(plan(&f, DISCORD, f.duree).unwrap().laid);
        assert_eq!(debut_net(&f, DISCORD), Some(120.));
        assert_eq!(debut_net(&f, 10_000_000), Some(60.));
        // un film entier : impossible, et on le dit
        assert_eq!(plan(&film(1920, 1080, 24., 7200.), DISCORD, 7200.), None);
        // la taille proposée tient vraiment ce qu'elle promet
        let p = plan(&f, taille_nette(&f), f.duree).unwrap();
        assert!(!p.laid && p.hauteur >= 720, "{p:?}");
    }

    #[test]
    fn portrait_et_dimensions_impaires() {
        assert_eq!(dimensions(&film(1080, 1920, 30., 1.), 720), (720, 1280));
        assert_eq!(dimensions(&film(641, 361, 30., 1.), 361), (642, 362));
        assert_eq!(dimensions(&film(320, 240, 30., 1.), 1080), (320, 240));
        // une petite vidéo n'est jamais agrandie, ni dite laide
        let p = plan(&film(320, 240, 30., 20.), DISCORD, 20.).unwrap();
        assert_eq!((p.largeur, p.hauteur, p.laid), (320, 240, false));
    }

    #[test]
    fn sans_son_toute_la_place_va_a_l_image() {
        let avec = film(1920, 1080, 30., 120.);
        let sans = Fichier { son: None, ..avec.clone() };
        let (a, s) = (plan(&avec, DISCORD, 120.).unwrap(), plan(&sans, DISCORD, 120.).unwrap());
        assert!(s.son.is_none());
        let v = |p: &Plan| match p.mode { Mode::Qualite(v) | Mode::DeuxPasses(v) => v };
        assert!(v(&s) >= v(&a) + 90);
    }

    #[test]
    fn sons_seuls() {
        assert_eq!(son_seul(180., DISCORD), Some(320));
        assert_eq!(son_seul(3600., DISCORD), Some(32));
        assert_eq!(son_seul(36_000., DISCORD), None);
    }

    #[test]
    fn couleurs() {
        let mut f = film(1920, 1080, 30., 1.);
        assert!(!filtre(&f, 1280, 720, None).contains("zscale") && !marque_couleurs(&f));
        f.lumiere = Lumiere::Hlg;
        assert!(filtre(&f, 1280, 720, Some(30.)).starts_with("fps=30.000,scale=1280:720") && filtre(&f, 2, 2, None).contains("arib-std-b67"));
        f.lumiere = Lumiere::Normale;
        f.pixels = "gbrp".into();
        assert!(marque_couleurs(&f));
        assert!(partout(&film(1920, 1080, 60., 1.)) && !partout(&f) && !partout(&film(3840, 2160, 30., 1.)));
    }
}
