//! Ce qui est posé sur le bureau : genres, tailles, places, et leur sauvegarde.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Côté d'une petite carte, et écart entre deux cartes.
pub const UNITE: f32 = 160.;
pub const ECART: f32 = 16.;
/// Les cartes s'alignent sur une grille d'une demi-carte.
pub const PAS: f32 = (UNITE + ECART) / 2.;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Genre {
    Horloge,
    Calendrier,
    Meteo,
    Performances,
    Musique,
    Note,
    Photo,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Taille {
    Petit,
    Moyen,
    Grand,
}

impl Taille {
    pub fn nom(self) -> &'static str {
        match self {
            Self::Petit => "Petit",
            Self::Moyen => "Moyen",
            Self::Grand => "Grand",
        }
    }

    pub fn cotes(self) -> (f32, f32) {
        let double = 2. * UNITE + ECART;
        match self {
            Self::Petit => (UNITE, UNITE),
            Self::Moyen => (double, UNITE),
            Self::Grand => (double, double),
        }
    }
}

impl Genre {
    pub const TOUS: [Self; 7] = [
        Self::Horloge,
        Self::Meteo,
        Self::Performances,
        Self::Musique,
        Self::Calendrier,
        Self::Note,
        Self::Photo,
    ];

    pub fn nom(self) -> &'static str {
        match self {
            Self::Horloge => "Horloge",
            Self::Calendrier => "Calendrier",
            Self::Meteo => "Météo",
            Self::Performances => "Performances",
            Self::Musique => "Musique",
            Self::Note => "Note",
            Self::Photo => "Photo",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Horloge => "L'heure et la date.",
            Self::Calendrier => "Le jour ou le mois en cours.",
            Self::Meteo => "Le temps dans ta ville.",
            Self::Performances => "Processeur, mémoire et carte graphique.",
            Self::Musique => "Le morceau en cours et ses boutons.",
            Self::Note => "Un mot à garder sous les yeux.",
            Self::Photo => "Une image que tu aimes.",
        }
    }

    pub fn tailles(self) -> &'static [Taille] {
        use Taille::*;
        match self {
            Self::Horloge | Self::Musique => &[Petit, Moyen],
            Self::Calendrier => &[Petit, Grand],
            _ => &[Petit, Moyen, Grand],
        }
    }

    pub fn taille_habituelle(self) -> Taille {
        match self {
            Self::Calendrier | Self::Note | Self::Photo => Taille::Petit,
            _ => Taille::Moyen,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ville {
    pub nom: String,
    #[serde(default)]
    pub region: String,
    pub latitude: f64,
    pub longitude: f64,
}

/// Une carte. `x` et `y` partent du bord le plus proche : si l'écran change de taille,
/// ce qui était à droite reste à droite.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Carte {
    pub id: u32,
    pub genre: Genre,
    pub taille: Taille,
    #[serde(default)]
    pub ecran: Option<String>,
    #[serde(default)]
    pub droite: bool,
    #[serde(default)]
    pub bas: bool,
    pub x: f32,
    pub y: f32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub texte: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub photo: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ville: Option<Ville>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zone {
    pub x: f32,
    pub y: f32,
    pub l: f32,
    pub h: f32,
}

impl Zone {
    pub fn touche(&self, autre: &Self) -> bool {
        self.x < autre.x + autre.l
            && autre.x < self.x + self.l
            && self.y < autre.y + autre.h
            && autre.y < self.y + self.h
    }
}

impl Carte {
    pub fn zone(&self, (el, eh): (f32, f32)) -> Zone {
        let (l, h) = self.taille.cotes();
        let place = |loin: bool, d: f32, cote: f32, ecran: f32| {
            let p = if loin { ecran - d - cote } else { d };
            p.min(ecran - cote - ECART).max(ECART.min((ecran - cote).max(0.)))
        };
        Zone {
            x: place(self.droite, self.x, l, el),
            y: place(self.bas, self.y, h, eh),
            l,
            h,
        }
    }

    /// Pose la carte à la place libre la plus proche : contre une autre carte, ou sur la grille.
    /// Rend `false` si l'écran est plein : la carte reste alors où elle était.
    /// `autres` : la zone de chaque carte, et si elle compte depuis la droite et depuis le bas.
    pub fn poser(&mut self, x: f32, y: f32, ecran: (f32, f32), autres: &[(Zone, bool, bool)]) -> bool {
        let (l, h) = self.taille.cotes();
        let en_x = points(ecran.0, l, autres.iter().map(|(a, droite, _)| (*droite, a.x, a.l)));
        let en_y = points(ecran.1, h, autres.iter().map(|(a, _, bas)| (*bas, a.y, a.h)));
        let mut meilleur: Option<(f32, Point, Point)> = None;
        for px in &en_x {
            for py in &en_y {
                let zone = Zone { x: px.place, y: py.place, l, h };
                let loin = (px.place - x).powi(2) + (py.place - y).powi(2) + px.gene + py.gene;
                if meilleur.as_ref().is_none_or(|m| loin < m.0)
                    && !autres.iter().any(|(a, ..)| a.touche(&zone))
                {
                    meilleur = Some((loin, *px, *py));
                }
            }
        }
        let Some((_, px, py)) = meilleur else {
            return false;
        };
        let ((droite, dx), (bas, dy)) = (px.bord(ecran.0, l), py.bord(ecran.1, h));
        (self.droite, self.x, self.bas, self.y) = (droite, dx, bas, dy);
        true
    }
}

/// Une place possible sur un axe.
#[derive(Clone, Copy, Debug)]
struct Point {
    place: f32,
    /// Comptée depuis la fin de l'axe.
    fin: bool,
    /// À distance égale, une place contre une autre carte passe avant la grille.
    gene: f32,
}

impl Point {
    fn bord(self, ecran: f32, cote: f32) -> (bool, f32) {
        (self.fin, if self.fin { ecran - cote - self.place } else { self.place })
    }
}

/// Les places d'un axe : la grille, comptée dans chaque moitié depuis son propre bord, puis avant,
/// après et au niveau de chaque voisine (fin, place, côté), comptées comme elle : l'écart reste
/// le même quand l'écran change de taille.
fn points(ecran: f32, cote: f32, voisines: impl Iterator<Item = (bool, f32, f32)>) -> Vec<Point> {
    let dernier = (ecran - cote - ECART).max(ECART);
    let mut v = Vec::new();
    for (fin, place, c) in voisines {
        for p in [place, place + c + ECART, place - cote - ECART] {
            if (ECART..=dernier).contains(&p) {
                v.push(Point { place: p, fin, gene: 0. });
            }
        }
    }
    let gene = if v.is_empty() { 0. } else { (PAS / 4.).powi(2) };
    let milieu = (ecran - cote) / 2.;
    let mut d = ECART;
    while d <= milieu.max(ECART) {
        v.push(Point { place: d, fin: false, gene });
        v.push(Point { place: ecran - cote - d, fin: true, gene });
        d += PAS;
    }
    v
}

/// Écrit par le programme des icônes du bureau, dans le dossier où nous lui disons où sont les cartes.
fn fichier_icones() -> Option<PathBuf> {
    Some(dirs::runtime_dir()?.join("givre-bureau/bureau.json"))
}

pub fn lire_icones() -> std::collections::HashMap<String, u64> {
    fichier_icones()
        .and_then(|f| std::fs::read(f).ok())
        .and_then(|t| serde_json::from_slice(&t).ok())
        .unwrap_or_default()
}

/// Appelle `change` à chaque fois que ce fichier est écrit. S'arrête quand on lâche le résultat.
pub fn veiller_icones(change: impl Fn() + Send + 'static) -> Option<notify::RecommendedWatcher> {
    use notify::Watcher;
    let fichier = fichier_icones()?;
    let dossier = fichier.parent()?.to_owned();
    let essai = || -> notify::Result<_> {
        std::fs::create_dir_all(&dossier)?;
        let mut veille = notify::recommended_watcher(move |e: notify::Result<notify::Event>| {
            if e.is_ok_and(|e| !e.kind.is_access() && e.paths.contains(&fichier)) {
                change();
            }
        })?;
        veille.watch(&dossier, notify::RecursiveMode::NonRecursive)?;
        Ok(veille)
    };
    essai().map_err(|e| eprintln!("givre-widgets : {} : {e}", dossier.display())).ok()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bureau {
    pub cartes: Vec<Carte>,
}

impl Default for Bureau {
    /// Le premier bureau : l'heure et les performances, en haut à droite.
    fn default() -> Self {
        let mut b = Self { cartes: Vec::new() };
        for (genre, y) in [
            (Genre::Horloge, ECART),
            (Genre::Performances, ECART + 2. * PAS),
        ] {
            let mut c = b.nouvelle(genre, None);
            (c.droite, c.x, c.y) = (true, ECART, y);
            b.cartes.push(c);
        }
        b
    }
}

impl Bureau {
    pub fn nouvelle(&self, genre: Genre, ecran: Option<String>) -> Carte {
        Carte {
            id: self.cartes.iter().map(|c| c.id).max().unwrap_or(0) + 1,
            genre,
            taille: genre.taille_habituelle(),
            ecran,
            droite: true,
            bas: false,
            x: ECART,
            y: ECART,
            texte: String::new(),
            photo: None,
            // La ville déjà choisie sert aussi à la nouvelle carte.
            ville: self.cartes.iter().find_map(|c| c.ville.clone()),
        }
    }

    pub fn fichier() -> Option<PathBuf> {
        Some(dirs::config_dir()?.join("givre/widgets.json"))
    }

    pub fn lire() -> Self {
        let Some(f) = Self::fichier() else {
            return Self::default();
        };
        let Ok(texte) = std::fs::read(&f) else {
            return Self::default();
        };
        serde_json::from_slice(&texte).unwrap_or_else(|e| {
            // On garde le fichier abîmé : une note peut encore s'y trouver.
            eprintln!("givre-widgets : {} illisible : {e}", f.display());
            _ = std::fs::rename(&f, f.with_extension("abime"));
            Self::default()
        })
    }

    pub fn garder(&self) {
        let Some(f) = Self::fichier() else { return };
        if let Ok(texte) = serde_json::to_vec_pretty(self) {
            ecrire(&f, &texte);
        }
    }
}

/// L'écran des cartes que personne n'a mises ailleurs : le premier jamais vu. Sans ce souvenir, un
/// écran qui s'éteint puis revient passe après l'autre, et les cartes changent d'écran.
fn fichier_principal() -> Option<PathBuf> {
    Some(dirs::state_dir()?.join("givre/ecran-widgets"))
}

pub fn lire_principal() -> Option<String> {
    let nom = std::fs::read_to_string(fichier_principal()?).ok()?;
    Some(nom.trim().to_owned()).filter(|n| !n.is_empty())
}

pub fn garder_principal(nom: &str) {
    if let Some(f) = fichier_principal() {
        ecrire(&f, nom.as_bytes());
    }
}

/// Où montrer une carte : sur son écran s'il est là, sinon sur le principal, sinon sur le premier.
pub fn quel_ecran<'a>(
    noms: impl Iterator<Item = &'a str> + Clone,
    le_sien: Option<&str>,
    principal: Option<&str>,
) -> Option<usize> {
    let ou = |voulu: Option<&str>| noms.clone().position(|n| Some(n) == voulu);
    ou(le_sien).or_else(|| ou(principal)).or(noms.clone().next().map(|_| 0))
}

/// Écrit à côté puis renomme : une coupure de courant ne laisse jamais un demi-fichier.
pub fn ecrire(fichier: &std::path::Path, texte: &[u8]) {
    let nouveau = fichier.with_extension("nouveau");
    let essai = || -> std::io::Result<()> {
        if let Some(d) = fichier.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::write(&nouveau, texte)?;
        std::fs::rename(&nouveau, fichier)
    };
    if let Err(e) = essai() {
        eprintln!("givre-widgets : {} : {e}", fichier.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ECRAN: (f32, f32) = (1920., 1000.);

    #[test]
    fn le_premier_bureau_ne_se_chevauche_pas() {
        let b = Bureau::default();
        let z: Vec<_> = b.cartes.iter().map(|c| c.zone(ECRAN)).collect();
        assert!(!z[0].touche(&z[1]));
        assert_eq!(z[0].x + z[0].l, 1920. - ECART);
        assert_eq!(z[1].y - (z[0].y + z[0].h), ECART);
    }

    #[test]
    fn poser_colle_a_la_grille_et_au_bord_proche() {
        let b = Bureau::default();
        let mut c = b.nouvelle(Genre::Note, None);
        assert!(c.poser(1700., 800., ECRAN, &[]));
        assert!(c.droite && c.bas);
        let z = c.zone(ECRAN);
        assert!((z.x - 1700.).abs() <= PAS / 2. + 1. && (z.y - 800.).abs() <= PAS / 2. + 1.);
        // écran plus petit : toujours à la même distance du coin
        let p = c.zone((1280., 700.));
        assert_eq!(1280. - p.x, 1920. - z.x);
        assert_eq!(700. - p.y, 1000. - z.y);
    }

    #[test]
    fn poser_evite_les_autres() {
        let b = Bureau::default();
        let autres: Vec<_> = b.cartes.iter().map(|c| (c.zone(ECRAN), c.droite, c.bas)).collect();
        let mut c = b.nouvelle(Genre::Performances, None);
        assert!(c.poser(1600., 20., ECRAN, &autres));
        let z = c.zone(ECRAN);
        assert!(autres.iter().all(|(a, ..)| !a.touche(&z)));
    }

    #[test]
    fn une_carte_ajoutee_garde_le_meme_ecart() {
        // Sur un petit écran, la grille du bas laissait un trou sous la deuxième carte.
        for ecran in [(1280., 682.), (1920., 962.), (2560., 1322.)] {
            let mut b = Bureau::default();
            for _ in 0..2 {
                let autres: Vec<_> = b.cartes.iter().map(|c| (c.zone(ecran), c.droite, c.bas)).collect();
                let mut c = b.nouvelle(Genre::Meteo, None);
                assert!(c.poser(ecran.0, 0., ecran, &autres));
                b.cartes.push(c);
            }
            let z: Vec<_> = b.cartes.iter().map(|c| c.zone(ecran)).collect();
            assert_eq!((z[2].x, z[2].y - z[1].y - z[1].h), (z[1].x, ECART), "{ecran:?}");
            assert!(!z.iter().enumerate().any(|(i, a)| z[..i].iter().any(|b| a.touche(b))), "{z:?}");
        }
    }

    #[test]
    fn un_ecran_qui_revient_reprend_ses_cartes() {
        let ou = |noms: &[&str], le_sien, principal| quel_ecran(noms.iter().copied(), le_sien, principal);
        // Sans écran choisi : le principal, même quand il est revenu après l'autre.
        assert_eq!(ou(&["DP-1", "DP-2"], None, Some("DP-1")), Some(0));
        assert_eq!(ou(&["DP-2"], None, Some("DP-1")), Some(0));
        assert_eq!(ou(&["DP-2", "DP-1"], None, Some("DP-1")), Some(1));
        // L'écran choisi passe avant, et la carte va sur le principal tant qu'il n'est pas là.
        assert_eq!(ou(&["DP-2", "DP-1"], Some("DP-2"), Some("DP-1")), Some(0));
        assert_eq!(ou(&["DP-3", "DP-1"], Some("DP-2"), Some("DP-1")), Some(1));
        assert_eq!(ou(&[], Some("DP-2"), Some("DP-1")), None);
    }

    #[test]
    fn ecran_plein() {
        let plein = [(Zone { x: 0., y: 0., l: 1920., h: 1000. }, false, false)];
        let mut c = Bureau::default().nouvelle(Genre::Note, None);
        let avant = c.clone();
        assert!(!c.poser(0., 0., ECRAN, &plein));
        assert_eq!(c, avant);
    }

    #[test]
    fn un_ecran_minuscule_ne_fait_pas_sortir_la_carte() {
        let mut c = Bureau::default().nouvelle(Genre::Calendrier, None);
        c.taille = Taille::Grand;
        let z = c.zone((300., 200.));
        assert_eq!((z.x, z.y), (0., 0.));
        assert!(c.poser(0., 0., (300., 200.), &[]));
    }

    #[test]
    fn aller_retour_du_fichier() {
        let b = Bureau::default();
        let t = serde_json::to_string(&b).unwrap();
        assert_eq!(serde_json::from_str::<Bureau>(&t).unwrap(), b);
    }
}
