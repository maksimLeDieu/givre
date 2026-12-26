//! L'état du bureau et ses réactions.

use crate::images;
use crate::meteo::{self, Meteo};
use crate::modele::{self, Bureau, Carte, ECART, Genre, Taille, Ville, Zone};
use crate::musique::{self, Morceau};
use crate::systeme::{Lecteur, Mesures};
use crate::toile::{Enfant, Geste, Toile};
use crate::vues::{self, RAYON};
use cosmic::app::{Core, CosmicFlags, Task};
use cosmic::iced::event::{self, wayland};
use cosmic::iced::platform_specific::runtime::wayland::layer_surface::{
    IcedMargin, IcedOutput, SctkLayerSurfaceSettings,
};
use cosmic::iced::platform_specific::shell::wayland::commands::{
    blur::blur,
    layer_surface::{
        Anchor, KeyboardInteractivity, Layer, destroy_layer_surface, set_input_zone,
    },
};
use cosmic::iced::{Event, Limits, Point, Rectangle, Size, Subscription, keyboard, stream, window};
use cosmic::widget::{self, image, text_editor};
use cosmic::{Application, Element, dbus_activation, surface};
use cosmic::cctk::wayland_client::protocol::wl_output::WlOutput;
use futures::SinkExt;
use jiff::Zoned;
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Le menu est un enfant de la toile comme les autres, avec ce numéro.
const MENU: u32 = u32::MAX;
const METEO_CHAQUE: Duration = Duration::from_secs(30 * 60);
const METEO_ENCORE: Duration = Duration::from_secs(60);
/// Le temps laissé aux icônes du bureau pour arriver avant nous.
const PATIENCE: Duration = Duration::from_millis(2500);

#[derive(Clone, Debug)]
pub enum Demande {
    Galerie(String),
}

#[derive(Clone, Debug)]
pub struct Demarrage {
    pub demande: Option<Demande>,
}

impl CosmicFlags for Demarrage {
    type SubCommand = Demande;
    type Args = Vec<String>;
    fn action(&self) -> Option<&Demande> {
        self.demande.as_ref()
    }
}

/// Le texte qui voyage jusqu'au programme déjà ouvert.
impl std::fmt::Display for Demande {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self::Galerie(ecran) = self;
        write!(f, "galerie {ecran}")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Actions,
    Ville,
}

pub struct Menu {
    pub carte: u32,
    pub page: Page,
    coin: Point,
    pub champ: widget::Id,
    pub saisie: String,
    pub villes: Vec<Ville>,
    pub message: &'static str,
    /// Une note écrite ne part qu'au deuxième clic.
    pub confirme: bool,
}

#[derive(Clone, Debug)]
pub enum Message {
    Sortie(wayland::OutputEvent, WlOutput),
    /// Les icônes du bureau viennent d'arriver sur ces écrans.
    Icones(Arrivees),
    Patience,
    Ouverte(window::Id, Size),
    Geste(window::Id, Geste),
    Image(window::Id, Instant),
    Heure,
    Mesures(Box<Mesures>),
    Morceau(Option<Morceau>),
    Commande(&'static str),
    Meteo(String, Option<Meteo>),
    Edite(u32, text_editor::Action),
    GarderNotes(u64),
    Taille(u32, Taille),
    Page(u32, Page),
    Retirer(u32),
    AutreEcran(u32),
    ChoisirPhoto(u32),
    Photo(u32, Option<PathBuf>),
    Vignette(u32, PathBuf, Taille, Option<image::Handle>),
    SaisieVille(String),
    ChercheVille,
    Villes(Option<Vec<Ville>>),
    PrendreVille(u32, Ville),
    FermerGalerie,
    Ajouter(Genre),
    Echap,
    /// Les boutons des exemples de la galerie ne font rien.
    Rien,
}

/// Ce que les cartes montrent.
pub struct Donnees {
    pub maintenant: Zoned,
    pub mesures: Mesures,
    pub morceau: Option<Morceau>,
    pub meteo: HashMap<String, Meteo>,
    pub meteo_muette: bool,
    pub notes: HashMap<u32, text_editor::Content<cosmic::Renderer>>,
    pub photos: HashMap<u32, image::Handle>,
    pub exemples: Vec<Carte>,
    pub exemple_musique: Morceau,
}

/// Nombre d'images pendant lesquelles les zones sont renvoyées à un écran qui s'ouvre.
const PREMIERES: u8 = 4;

/// Le nom de chaque écran, et quand ses icônes sont arrivées.
type Arrivees = HashMap<String, u64>;

struct Ecran {
    surface: window::Id,
    ouverte: bool,
    /// L'arrivée des icônes sous cette surface.
    icones: Option<u64>,
    sortie: WlOutput,
    nom: String,
    taille: (f32, f32),
    /// Dernières zones envoyées : souris, puis flou.
    zones: Option<(Option<Vec<Rectangle>>, Vec<Rectangle>)>,
    /// Images déjà dessinées. Ce qu'on envoie avant les premières peut se perdre.
    images: u8,
}

/// Un ressort amorti : la carte rejoint sa place sans rebondir.
#[derive(Clone, Copy, Debug)]
struct Ressort {
    valeur: f32,
    vitesse: f32,
}

impl Ressort {
    const FORCE: f32 = 26.;

    fn vers(&mut self, but: f32, dt: f32, fini: f32) -> bool {
        // Solution exacte de l'amortissement critique : stable à 60 comme à 180 images par seconde.
        let ecart = self.valeur - but;
        let pente = self.vitesse + Self::FORCE * ecart;
        let e = (-Self::FORCE * dt).exp();
        self.valeur = but + (ecart + pente * dt) * e;
        self.vitesse = (self.vitesse - Self::FORCE * pente * dt) * e;
        if (self.valeur - but).abs() < fini && self.vitesse.abs() < fini * 20. {
            (self.valeur, self.vitesse) = (but, 0.);
            return false;
        }
        true
    }
}

struct Mouvement {
    x: Ressort,
    y: Ressort,
    echelle: Ressort,
}

impl Mouvement {
    fn depuis(x: f32, y: f32, echelle: f32) -> Self {
        let r = |valeur| Ressort { valeur, vitesse: 0. };
        Self { x: r(x), y: r(y), echelle: r(echelle) }
    }
}

struct Galerie {
    surface: window::Id,
    ecran: String,
    taille: (f32, f32),
}

pub struct Widgets {
    core: Core,
    bureau: Bureau,
    ecrans: Vec<Ecran>,
    /// L'écran des cartes que personne n'a mises ailleurs.
    principal: Option<String>,
    icones: Arrivees,
    d: Donnees,
    menu: Option<Menu>,
    galerie: Option<Galerie>,
    /// Galerie demandée avant que le premier écran soit connu.
    en_attente: Option<String>,
    mouvements: HashMap<u32, Mouvement>,
    image: Option<Instant>,
    prise: Option<u32>,
    version_notes: u64,
    zones_ecrites: Vec<u8>,
    zones_dites: Instant,
}

impl Application for Widgets {
    type Executor = cosmic::SingleThreadExecutor;
    type Flags = Demarrage;
    type Message = Message;
    const APP_ID: &'static str = "org.givre.Widgets";

    fn core(&self) -> &Core {
        &self.core
    }
    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn init(mut core: Core, flags: Demarrage) -> (Self, Task<Message>) {
        // Seules les cartes sont floutées, pas tout l'écran : voir `flou`.
        core.set_auto_blur(Default::default());
        let bureau = Bureau::lire();
        let vide = Bureau { cartes: vec![] };
        let mut exemples = Genre::TOUS.map(|g| vide.nouvelle(g, None)).to_vec();
        for (c, id) in exemples.iter_mut().zip((1..MENU).rev()) {
            // Des numéros qu'aucune vraie carte n'aura.
            c.id = id;
            c.ville = Some(meteo::exemple().0);
        }
        let mut app = Self {
            core,
            d: Donnees {
                maintenant: Zoned::now(),
                mesures: Mesures::default(),
                morceau: None,
                meteo: HashMap::from([(meteo::exemple().0.nom, meteo::exemple().1)]),
                meteo_muette: false,
                notes: HashMap::new(),
                photos: HashMap::new(),
                exemples,
                exemple_musique: Morceau::exemple(),
            },
            bureau,
            ecrans: vec![],
            principal: modele::lire_principal(),
            icones: modele::lire_icones(),
            menu: None,
            galerie: None,
            en_attente: flags.demande.map(|Demande::Galerie(e)| e),
            mouvements: HashMap::new(),
            image: None,
            prise: None,
            version_notes: 0,
            zones_ecrites: vec![],
            zones_dites: Instant::now(),
        };
        let mut taches = vec![];
        for c in &app.bureau.cartes {
            if c.genre == Genre::Note {
                app.d.notes.insert(c.id, text_editor::Content::with_text(&c.texte));
            }
            taches.push(vignette(c));
        }
        (app, Task::batch(taches))
    }

    fn dbus_activation(&mut self, m: dbus_activation::Message) -> Task<Message> {
        match m.msg {
            dbus_activation::Details::ActivateAction { action, .. } => {
                match action.strip_prefix("galerie ") {
                    Some(ecran) => self.ouvrir_galerie(ecran.to_owned()),
                    None => Task::none(),
                }
            }
            _ => Task::none(),
        }
    }

    fn view(&self) -> Element<'_, Message> {
        widget::Space::new().into()
    }

    fn view_window(&self, id: window::Id) -> Element<'_, Message> {
        if let Some(g) = self.galerie.as_ref().filter(|g| g.surface == id) {
            let (l, h) = g.taille;
            return Toile::new(
                vec![Enfant {
                    id: 0,
                    zone: Rectangle::new(Point::ORIGIN, Size::new(l, h)),
                    echelle: 1.,
                    dessus: false,
                    mobile: false,
                    contenu: vues::galerie(&self.d),
                }],
                move |g| Message::Geste(id, g),
            )
            .into();
        }
        let Some(ecran) = self.ecrans.iter().find(|e| e.surface == id) else {
            return widget::Space::new().into();
        };
        let mut enfants: Vec<_> = self
            .cartes_de(ecran)
            .map(|c| {
                let (zone, echelle) = self.ou(c, ecran.taille);
                Enfant {
                    id: c.id,
                    zone,
                    echelle,
                    dessus: self.prise == Some(c.id),
                    mobile: true,
                    contenu: vues::carte(c, &self.d),
                }
            })
            .collect();
        if let Some((menu, carte, zone)) = self.menu_de(ecran) {
            enfants.push(Enfant {
                id: MENU,
                zone,
                echelle: self.mouvements.get(&MENU).map_or(1., |m| m.echelle.valeur),
                dessus: true,
                mobile: false,
                contenu: vues::menu(menu, carte, self.ecrans.len()),
            });
        }
        Toile::new(enfants, move |g| Message::Geste(id, g)).into()
    }

    fn on_window_resize(&mut self, id: window::Id, l: f32, h: f32) {
        if let Some(e) = self.ecrans.iter_mut().find(|e| e.surface == id) {
            e.taille = (l, h);
            e.zones = None;
        } else if let Some(g) = self.galerie.as_mut().filter(|g| g.surface == id) {
            g.taille = (l, h);
        }
        // Les zones suivent à la prochaine image.
        self.image.get_or_insert_with(Instant::now);
    }

    fn subscription(&self) -> Subscription<Message> {
        let ouverte = self.galerie.is_some();
        let a = |g: Genre| ouverte || self.bureau.cartes.iter().any(|c| c.genre == g);
        let mut v = vec![event::listen_with(|e, _, id| match e {
            Event::PlatformSpecific(event::PlatformSpecific::Wayland(wayland::Event::Output(e, o))) => {
                Some(Message::Sortie(e, o))
            }
            // `on_window_resize` ne reçoit que les changements : la première taille arrive ici.
            Event::Window(window::Event::Opened { size, .. }) => Some(Message::Ouverte(id, size)),
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(keyboard::key::Named::Escape),
                ..
            }) => Some(Message::Echap),
            _ => None,
        })];
        let secondes = ouverte
            || self.d.morceau.as_ref().is_some_and(|m| m.joue) && a(Genre::Musique)
            || self
                .bureau
                .cartes
                .iter()
                .any(|c| c.genre == Genre::Horloge && c.taille == Taille::Petit);
        if secondes || a(Genre::Horloge) || a(Genre::Calendrier) {
            v.push(Subscription::run_with(secondes, |s| heures(*s)));
        }
        v.push(Subscription::run(icones));
        if a(Genre::Performances) {
            v.push(Subscription::run(mesures));
        }
        if a(Genre::Musique) {
            v.push(Subscription::run(musique::flux).map(Message::Morceau));
        }
        let mut villes: Vec<&Ville> = vec![];
        for ville in self.bureau.cartes.iter().filter_map(|c| c.ville.as_ref()) {
            if !villes.iter().any(|v| v.nom == ville.nom) && a(Genre::Meteo) {
                villes.push(ville);
                v.push(Subscription::run_with(VilleSuivie(ville.clone()), |v| temps(v.0.clone())));
            }
        }
        if self.ecrans.is_empty() || self.image.is_some() {
            // Au démarrage, la boucle peut s'endormir avec l'arrivée de l'écran encore dans
            // sa file : sans ce rappel, le bureau resterait vide jusqu'au prochain événement.
            v.push(cosmic::iced::time::every(Duration::from_millis(80)).map(|_| Message::Rien));
        }
        if self.image.is_some() {
            v.push(window::frames().map(|(f, t)| Message::Image(f, t)));
        }
        Subscription::batch(v)
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Sortie(e, sortie) => return self.sortie(e, sortie),
            Message::Icones(i) => {
                self.icones = i;
                return self.se_poser(false);
            }
            Message::Patience => return self.se_poser(true),
            Message::Ouverte(id, t) => self.on_window_resize(id, t.width, t.height),
            Message::Heure => self.d.maintenant = Zoned::now(),
            Message::Mesures(m) => self.d.mesures = *m,
            Message::Morceau(m) => self.d.morceau = m,
            Message::Commande(ordre) => {
                if let Some(m) = self.d.morceau.as_ref().filter(|m| !m.lecteur.is_empty()) {
                    let lecteur = m.lecteur.clone();
                    return cosmic::iced::Task::future(musique::commander(lecteur, ordre)).discard();
                }
            }
            Message::Meteo(ville, m) => {
                self.d.meteo_muette = m.is_none();
                if let Some(m) = m {
                    self.d.meteo.insert(ville, m);
                }
            }
            Message::Image(f, t) => return self.image(f, t),
            Message::Geste(fenetre, g) => return self.geste(fenetre, g),

            Message::Edite(id, action) => {
                let change = action.is_edit();
                if let Some(n) = self.d.notes.get_mut(&id) {
                    n.perform(action);
                }
                if change {
                    self.version_notes += 1;
                    let v = self.version_notes;
                    return Task::perform(tokio::time::sleep(Duration::from_millis(600)), move |()| {
                        cosmic::Action::App(Message::GarderNotes(v))
                    });
                }
            }
            // Seule la dernière frappe écrit sur le disque.
            Message::GarderNotes(v) if v == self.version_notes => self.garder(),
            Message::GarderNotes(_) => {}

            Message::Taille(id, t) => {
                if let Some((ecran, avant)) = self.place(id) {
                    self.carte(id, |c| c.taille = t);
                    self.poser(id, avant.x, avant.y, ecran);
                    self.garder();
                }
                return Task::batch([self.relire_photo(id), self.fermer_menu()]);
            }
            Message::Page(id, page) => return self.ouvrir_menu(id, page),
            Message::Retirer(id) => {
                let ecrite = self.d.notes.get(&id).is_some_and(|n| !n.text().trim().is_empty());
                if let Some(m) = self.menu.as_mut().filter(|m| ecrite && !m.confirme) {
                    m.confirme = true;
                    return Task::none();
                }
                self.bureau.cartes.retain(|c| c.id != id);
                self.d.notes.remove(&id);
                self.d.photos.remove(&id);
                self.mouvements.remove(&id);
                self.garder();
                return self.fermer_menu();
            }
            Message::AutreEcran(id) => {
                if let Some((ecran, z)) = self.place(id) {
                    let suivant = (ecran + 1) % self.ecrans.len();
                    let nom = self.ecrans[suivant].nom.clone();
                    self.carte(id, |c| c.ecran = Some(nom));
                    self.mouvements.remove(&id);
                    self.poser(id, z.x, z.y, suivant);
                    self.garder();
                }
                return self.fermer_menu();
            }

            Message::ChoisirPhoto(id) => {
                let choix = cosmic::task::future(async move {
                    use cosmic::dialog::file_chooser::{self, FileFilter};
                    // Seulement ce que `images` sait lire.
                    let images = ["jpeg", "png", "webp", "gif", "bmp"]
                        .iter()
                        .fold(FileFilter::new("Images"), |f, t| f.mimetype(&format!("image/{t}")));
                    let dossier = dirs::picture_dir().filter(|d| d.is_dir()).or_else(dirs::home_dir);
                    let r = file_chooser::open::Dialog::new()
                        .title("Choisir une photo")
                        .directory(dossier.unwrap_or_else(|| "/".into()))
                        .filter(images)
                        .open_file()
                        .await;
                    let chemin = match r {
                        Ok(r) => r.url().to_file_path().ok(),
                        Err(file_chooser::Error::Cancelled) => None,
                        Err(e) => {
                            eprintln!("givre-widgets : choix de la photo : {e}");
                            None
                        }
                    };
                    Message::Photo(id, chemin)
                });
                return Task::batch([self.fermer_menu(), choix]);
            }
            Message::Photo(id, Some(p)) => {
                self.carte(id, |c| c.photo = Some(p.clone()));
                self.garder();
                return self.relire_photo(id);
            }
            Message::Photo(_, None) => {}
            Message::Vignette(id, p, taille, h) => {
                // La photo a pu changer pendant la lecture.
                let voulue = |c: &Carte| c.id == id && c.taille == taille && c.photo.as_ref() == Some(&p);
                let encore = self.bureau.cartes.iter().any(voulue);
                match h {
                    Some(h) if encore => _ = self.d.photos.insert(id, h),
                    None if encore => _ = self.d.photos.remove(&id),
                    _ => {}
                }
            }

            Message::SaisieVille(t) => {
                if let Some(m) = &mut self.menu {
                    (m.saisie, m.message) = (t, "Appuie sur Entrée pour chercher.");
                    m.villes.clear();
                }
                return self.zones();
            }
            Message::ChercheVille => {
                if let Some(m) = self.menu.as_mut().filter(|m| m.saisie.trim().chars().count() > 1) {
                    m.message = "Je cherche…";
                    return Task::perform(meteo::villes(m.saisie.trim().to_owned()), |v| {
                        cosmic::Action::App(Message::Villes(v))
                    });
                }
            }
            Message::Villes(v) => {
                if let Some(m) = &mut self.menu {
                    m.message = match &v {
                        None => "Pas de réponse. Es-tu connecté à Internet ?",
                        Some(_) => "Aucune ville de ce nom.",
                    };
                    m.villes = v.unwrap_or_default();
                }
                return self.zones();
            }
            Message::PrendreVille(id, ville) => {
                self.carte(id, |c| c.ville = Some(ville));
                self.garder();
                return self.fermer_menu();
            }

            Message::Rien => {}
            Message::FermerGalerie => return self.fermer_galerie(),
            Message::Echap => {
                return if self.menu.is_some() {
                    self.fermer_menu()
                } else {
                    self.fermer_galerie()
                };
            }
            Message::Ajouter(genre) => {
                let voulu = self.galerie.as_ref().map(|g| g.ecran.clone()).unwrap_or_default();
                let i = self.ecrans.iter().position(|e| e.nom == voulu).unwrap_or(0);
                let Some(ecran) = self.ecrans.get(i) else {
                    return Task::none();
                };
                let c = self.bureau.nouvelle(genre, Some(ecran.nom.clone()));
                let id = c.id;
                let large = ecran.taille.0;
                self.bureau.cartes.push(c);
                if genre == Genre::Note {
                    self.d.notes.insert(id, text_editor::Content::new());
                }
                if !self.poser(id, large, 0., i) {
                    self.bureau.cartes.pop();
                    self.d.notes.remove(&id);
                    return Task::none();
                }
                if let Some((_, z)) = self.place(id) {
                    self.mouvements.insert(id, Mouvement::depuis(z.x, z.y, 0.8));
                }
                self.garder();
            }
        }
        Task::none()
    }
}

impl Widgets {
    fn carte(&mut self, id: u32, f: impl FnOnce(&mut Carte)) {
        if let Some(c) = self.bureau.cartes.iter_mut().find(|c| c.id == id) {
            f(c);
        }
    }

    /// Une carte dont l'écran est débranché se montre sur un autre, sans l'oublier.
    fn ecran_de(&self, c: &Carte) -> Option<usize> {
        let noms = self.ecrans.iter().map(|e| e.nom.as_str());
        modele::quel_ecran(noms, c.ecran.as_deref(), self.principal.as_deref())
    }

    fn cartes_de<'a>(&'a self, ecran: &'a Ecran) -> impl Iterator<Item = &'a Carte> {
        self.bureau.cartes.iter().filter(move |c| {
            self.ecran_de(c).is_some_and(|i| self.ecrans[i].surface == ecran.surface)
        })
    }

    fn place(&self, id: u32) -> Option<(usize, Zone)> {
        let c = self.bureau.cartes.iter().find(|c| c.id == id)?;
        let i = self.ecran_de(c)?;
        Some((i, c.zone(self.ecrans[i].taille)))
    }

    /// Où la carte se dessine à cet instant, et à quelle échelle.
    fn ou(&self, c: &Carte, ecran: (f32, f32)) -> (Rectangle, f32) {
        let z = c.zone(ecran);
        let taille = Size::new(z.l, z.h);
        match self.mouvements.get(&c.id) {
            Some(m) => (Rectangle::new(Point::new(m.x.valeur, m.y.valeur), taille), m.echelle.valeur),
            None => (Rectangle::new(Point::new(z.x, z.y), taille), 1.),
        }
    }

    fn poser(&mut self, id: u32, x: f32, y: f32, ecran: usize) -> bool {
        let Some(e) = self.ecrans.get(ecran) else {
            return false;
        };
        let taille = e.taille;
        let autres: Vec<_> = self
            .cartes_de(e)
            .filter(|c| c.id != id)
            .map(|c| (c.zone(taille), c.droite, c.bas))
            .collect();
        let mut pose = false;
        self.carte(id, |c| pose = c.poser(x, y, taille, &autres));
        self.image.get_or_insert_with(Instant::now);
        pose
    }

    fn garder(&mut self) {
        for c in &mut self.bureau.cartes {
            if let Some(n) = self.d.notes.get(&c.id) {
                c.texte = n.text().trim_end().to_owned();
            }
        }
        self.bureau.garder();
        self.image.get_or_insert_with(Instant::now);
    }

    // --- mouvements

    fn geste(&mut self, fenetre: window::Id, g: Geste) -> Task<Message> {
        let Some(ecran) = self.ecrans.iter().position(|e| e.surface == fenetre) else {
            return Task::none();
        };
        match g {
            Geste::Deplace(id, p) => {
                let (l, h) = self.ecrans[ecran].taille;
                let Some((_, z)) = self.place(id) else {
                    return Task::none();
                };
                // La carte reste entière à l'écran.
                let x = p.x.clamp(0., (l - z.l).max(0.));
                let y = p.y.clamp(0., (h - z.h).max(0.));
                self.prise = Some(id);
                let m = self.mouvements.entry(id).or_insert_with(|| Mouvement::depuis(x, y, 1.));
                m.x = Ressort { valeur: x, vitesse: 0. };
                m.y = Ressort { valeur: y, vitesse: 0. };
                self.image.get_or_insert_with(Instant::now);
                if self.menu.is_some() {
                    return Task::batch([self.fermer_menu(), self.zones()]);
                }
                // Le flou part avec la carte, dans la même image : sinon il traîne derrière.
                // Une souris de jeu parle mille fois par seconde, bien plus que l'écran.
                if self.zones_dites.elapsed() > Duration::from_millis(3) {
                    return self.zones();
                }
            }
            Geste::Lache(id) => {
                self.prise = None;
                if let Some((x, y)) = self.mouvements.get(&id).map(|m| (m.x.valeur, m.y.valeur)) {
                    let nom = self.ecrans[ecran].nom.clone();
                    self.carte(id, |c| c.ecran = Some(nom));
                    self.poser(id, x, y, ecran);
                    self.garder();
                }
            }
            Geste::Menu(id, _) if self.menu.as_ref().is_some_and(|m| m.carte == id) => {
                return self.fermer_menu();
            }
            Geste::Menu(id, p) => {
                let t = self.ouvrir_menu(id, Page::Actions);
                if let Some(m) = &mut self.menu {
                    m.coin = p;
                }
                return t;
            }
            Geste::Clic(_) | Geste::Dehors => return self.fermer_menu(),
        }
        Task::none()
    }

    /// Une image de l'animation. Quand tout est arrivé, plus rien ne se redessine.
    fn image(&mut self, fenetre: window::Id, t: Instant) -> Task<Message> {
        let Some(avant) = self.image else {
            return Task::none();
        };
        if let Some(e) = self.ecrans.iter_mut().find(|e| e.surface == fenetre && e.images < PREMIERES) {
            e.images += 1;
            e.zones = None;
        }
        // Chaque écran annonce ses images : la même date ne compte qu'une fois.
        let dt = t.saturating_duration_since(avant).as_secs_f32().min(0.05);
        let mut buts: HashMap<u32, (Option<(f32, f32)>, f32)> = HashMap::new();
        for id in self.mouvements.keys().copied() {
            let but = if self.prise == Some(id) {
                (None, 1.035)
            } else {
                (self.place(id).map(|(_, z)| (z.x, z.y)), 1.)
            };
            buts.insert(id, but);
        }
        self.mouvements.retain(|id, m| {
            let (place, echelle) = buts[id];
            let mut bouge = m.echelle.vers(echelle, dt, 0.001);
            if let Some((x, y)) = place {
                bouge |= m.x.vers(x, dt, 0.2);
                bouge |= m.y.vers(y, dt, 0.2);
            }
            bouge || place.is_none() && *id != MENU
        });
        let encore = self.mouvements.keys().any(|id| self.prise != Some(*id))
            || self.mouvements.values().any(|m| m.echelle.vitesse != 0.)
            || self.ecrans.iter().any(|e| e.images < PREMIERES);
        self.image = (encore || self.prise.is_some()).then_some(t.max(avant));
        self.zones()
    }

    fn relire_photo(&self, id: u32) -> Task<Message> {
        self.bureau.cartes.iter().find(|c| c.id == id).map_or_else(Task::none, vignette)
    }

    /// Dit au bureau où sont les cartes : là où il faut flouter, là où la souris compte,
    /// et là où les icônes de fichiers ne doivent pas se cacher.
    fn zones(&mut self) -> Task<Message> {
        self.zones_dites = Instant::now();
        let mut taches = vec![];
        let mut dites = vec![];
        for e in &self.ecrans {
            if !e.ouverte {
                dites.push(None);
                continue;
            }
            let mut souris = vec![];
            let mut verres = vec![];
            for c in self.cartes_de(e) {
                let (z, echelle) = self.ou(c, e.taille);
                souris.push(z);
                // Une photo couvre toute sa carte : rien à flouter derrière.
                if !self.d.photos.contains_key(&c.id) {
                    verres.extend(flou(z, echelle));
                }
            }
            let menu = self.menu_de(e);
            if let Some((.., z)) = menu {
                let echelle = self.mouvements.get(&MENU).map_or(1., |m| m.echelle.valeur);
                verres.extend(flou(z, echelle));
            }
            // Menu ouvert ou carte en main : tout l'écran écoute la souris.
            let tout = menu.is_some() || self.prise.is_some();
            let zones = Some(((!tout).then_some(souris), verres));
            if let Some((souris, verres)) = zones.clone().filter(|_| zones != e.zones) {
                taches.push(set_input_zone(e.surface, souris));
                taches.push(blur(e.surface, Some(verres)).discard());
            }
            dites.push(zones);
        }
        for (e, z) in self.ecrans.iter_mut().zip(dites) {
            e.zones = z;
        }
        if self.prise.is_none() {
            let zones: HashMap<&str, Vec<[f32; 4]>> = self
                .ecrans
                .iter()
                .map(|e| {
                    let z = self.cartes_de(e).map(|c| c.zone(e.taille));
                    (e.nom.as_str(), z.map(|z| [z.x, z.y, z.l, z.h]).collect())
                })
                .collect();
            if let (Ok(t), Some(d)) = (serde_json::to_vec(&zones), dirs::runtime_dir())
                && t != self.zones_ecrites
            {
                modele::ecrire(&d.join("givre-bureau/widgets.json"), &t);
                self.zones_ecrites = t;
            }
        }
        Task::batch(taches)
    }

    // --- menu

    fn menu_de<'a>(&'a self, e: &'a Ecran) -> Option<(&'a Menu, &'a Carte, Rectangle)> {
        let m = self.menu.as_ref()?;
        let c = self.cartes_de(e).find(|c| c.id == m.carte)?;
        let (l, h) = (vues::LARGE_MENU, vues::hauteur_menu(m, c, self.ecrans.len()));
        let x = m.coin.x.min(e.taille.0 - l - ECART).max(ECART);
        let y = m.coin.y.min(e.taille.1 - h - ECART).max(ECART);
        Some((m, c, Rectangle::new(Point::new(x, y), Size::new(l, h))))
    }

    fn ouvrir_menu(&mut self, id: u32, page: Page) -> Task<Message> {
        // Dans la galerie, les cartes sont des exemples.
        let Some((_, z)) = self.place(id) else {
            return Task::none();
        };
        let coin = match &self.menu {
            Some(m) if m.carte == id => m.coin,
            _ => Point::new(z.x + 12., z.y + 12.),
        };
        let champ = widget::Id::unique();
        self.menu = Some(Menu {
            carte: id,
            page,
            coin,
            champ: champ.clone(),
            saisie: String::new(),
            villes: vec![],
            message: "Écris le nom, puis Entrée.",
            confirme: false,
        });
        self.mouvements.insert(MENU, Mouvement::depuis(0., 0., 0.94));
        self.image.get_or_insert_with(Instant::now);
        let ecrire = match page {
            Page::Ville => widget::text_input::focus(champ),
            Page::Actions => Task::none(),
        };
        Task::batch([self.zones(), ecrire])
    }

    fn fermer_menu(&mut self) -> Task<Message> {
        if self.menu.take().is_none() {
            return Task::none();
        }
        self.mouvements.remove(&MENU);
        self.zones()
    }

    // --- surfaces

    fn sortie(&mut self, e: wayland::OutputEvent, sortie: WlOutput) -> Task<Message> {
        match e {
            wayland::OutputEvent::Created(info) => {
                if self.ecrans.iter().any(|e| e.sortie == sortie) {
                    return Task::none();
                }
                let nom = info.as_ref().and_then(|i| i.name.clone()).unwrap_or_default();
                let taille = info
                    .and_then(|i| i.logical_size)
                    .map_or((1920., 1080.), |(l, h)| (l as f32, h as f32));
                if self.principal.is_none() && !nom.is_empty() {
                    modele::garder_principal(&nom);
                    self.principal = Some(nom.clone());
                }
                self.ecrans.push(Ecran {
                    surface: window::Id::unique(),
                    ouverte: false,
                    icones: None,
                    sortie,
                    nom,
                    taille,
                    zones: None,
                    images: 0,
                });
                let galerie = match self.en_attente.take() {
                    Some(e) => self.ouvrir_galerie(e),
                    None => Task::none(),
                };
                let patience = Task::perform(tokio::time::sleep(PATIENCE), |()| {
                    cosmic::Action::App(Message::Patience)
                });
                Task::batch([self.se_poser(false), patience, galerie])
            }
            wayland::OutputEvent::Removed => {
                let Some(i) = self.ecrans.iter().position(|e| e.sortie == sortie) else {
                    return Task::none();
                };
                let e = self.ecrans.remove(i);
                self.prise = None;
                self.mouvements.clear();
                let galerie = match &self.galerie {
                    Some(g) if g.ecran == e.nom => self.fermer_galerie(),
                    _ => Task::none(),
                };
                let fermer = if e.ouverte { destroy_layer_surface(e.surface) } else { Task::none() };
                Task::batch([fermer, galerie, self.zones()])
            }
            wayland::OutputEvent::InfoUpdate(_) => Task::none(),
        }
    }

    /// Deux surfaces de la même couche s'empilent dans l'ordre d'arrivée. La nôtre vient donc après
    /// les icônes du bureau, et revient quand elles reviennent : sinon la souris traverse les cartes.
    fn se_poser(&mut self, sans_attendre: bool) -> Task<Message> {
        let mut taches = vec![];
        for e in &mut self.ecrans {
            let icones = self.icones.get(&e.nom).copied();
            let nouvelles = icones.is_some() && icones != e.icones;
            if !nouvelles && (e.ouverte || !sans_attendre) {
                continue;
            }
            if e.ouverte {
                taches.push(destroy_layer_surface(e.surface));
            }
            (e.surface, e.ouverte, e.icones) = (window::Id::unique(), true, icones);
            (e.zones, e.images) = (None, 0);
            taches.push(couche(SctkLayerSurfaceSettings {
                id: e.surface,
                layer: Layer::Bottom,
                keyboard_interactivity: KeyboardInteractivity::OnDemand,
                input_zone: Some(vec![]),
                anchor: Anchor::all(),
                output: IcedOutput::Output(e.sortie.clone()),
                namespace: "givre-widgets".into(),
                size: Some((None, None)),
                size_limits: Limits::NONE.min_width(1.).min_height(1.),
                ..Default::default()
            }));
        }
        if taches.is_empty() {
            return Task::none();
        }
        self.prise = None;
        self.image.get_or_insert_with(Instant::now);
        taches.push(self.zones());
        Task::batch(taches)
    }

    fn ouvrir_galerie(&mut self, voulu: String) -> Task<Message> {
        if self.ecrans.is_empty() {
            self.en_attente = Some(voulu);
            return Task::none();
        }
        let ecran = self.ecrans.iter().find(|e| e.nom == voulu).unwrap_or(&self.ecrans[0]);
        if self.galerie.as_ref().is_some_and(|g| g.ecran == ecran.nom) {
            return Task::none();
        }
        let surface = window::Id::unique();
        let taille = ((ecran.taille.0 - 48.).min(1360.), vues::HAUT_GALERIE);
        let nouvelle = Galerie { surface, ecran: ecran.nom.clone(), taille };
        let reglages = SctkLayerSurfaceSettings {
            id: surface,
            layer: Layer::Top,
            keyboard_interactivity: KeyboardInteractivity::OnDemand,
            anchor: Anchor::BOTTOM,
            output: IcedOutput::Output(ecran.sortie.clone()),
            namespace: "givre-widgets-galerie".into(),
            size: Some((Some(taille.0 as u32), Some(taille.1 as u32))),
            margin: IcedMargin { bottom: 16, ..Default::default() },
            size_limits: Limits::NONE.min_width(1.).min_height(1.),
            ..Default::default()
        };
        let fermer = self.fermer_galerie();
        self.galerie = Some(nouvelle);
        let zone = Rectangle::new(Point::ORIGIN, Size::new(taille.0, taille.1));
        Task::batch([
            fermer,
            couche(reglages),
            blur(surface, Some(flou(zone, 1.))).discard(),
        ])
    }

    fn fermer_galerie(&mut self) -> Task<Message> {
        match self.galerie.take() {
            Some(g) => destroy_layer_surface(g.surface),
            None => Task::none(),
        }
    }
}

fn couche(reglages: SctkLayerSurfaceSettings) -> Task<Message> {
    cosmic::task::message(cosmic::Action::Surface(surface::action::app_layer_shell(
        |_: &Widgets| Default::default(),
        move |_: &mut Widgets| reglages.clone(),
        None,
    )))
}

/// Les bandes qui suivent les coins ronds d'une carte : le flou ne déborde pas.
fn flou(z: Rectangle, echelle: f32) -> Vec<Rectangle> {
    let (l, h) = (z.width * echelle, z.height * echelle);
    let (x, y) = (z.center_x() - l / 2., z.center_y() - h / 2.);
    let r = (RAYON * echelle).min(h / 2.);
    let n = r.ceil() as i32;
    let mut v = vec![Rectangle::new(Point::new(x, y + n as f32), Size::new(l, h - 2. * n as f32))];
    let mut i = 0;
    while i < n {
        let creux = |i: i32| {
            let d = r - i as f32 - 0.5;
            (r - (r * r - d * d).max(0.).sqrt()).ceil()
        };
        let c = creux(i);
        let mut j = i + 1;
        while j < n && creux(j) == c {
            j += 1;
        }
        let bande = Size::new(l - 2. * c, (j - i) as f32);
        v.push(Rectangle::new(Point::new(x + c, y + i as f32), bande));
        v.push(Rectangle::new(Point::new(x + c, y + h - j as f32), bande));
        i = j;
    }
    v
}

/// Prépare la photo d'une carte, à la taille de cette carte.
fn vignette(c: &Carte) -> Task<Message> {
    let Some(chemin) = c.photo.clone() else {
        return Task::none();
    };
    let (id, taille) = (c.id, c.taille);
    cosmic::task::future(async move {
        let (l, h) = taille.cotes();
        let image = images::charger(chemin.clone(), l, h, RAYON).await;
        Message::Vignette(id, chemin, taille, image)
    })
}

// --- ce qui arrive avec le temps

/// L'arrivée des icônes du bureau, à chaque fois que leur programme l'écrit.
fn icones() -> impl futures::Stream<Item = Message> {
    stream::channel(1, async |mut sortie| {
        let (dire, mut entendre) = tokio::sync::mpsc::unbounded_channel();
        let _veille = modele::veiller_icones(move || _ = dire.send(()));
        let mut avant = Arrivees::new();
        loop {
            let i = modele::lire_icones();
            if i != avant {
                avant = i.clone();
                if sortie.send(Message::Icones(i)).await.is_err() {
                    return;
                }
            }
            if entendre.recv().await.is_none() {
                return std::future::pending().await;
            }
        }
    })
}

/// L'heure, juste au changement de seconde ou de minute.
fn heures(secondes: bool) -> impl futures::Stream<Item = Message> {
    stream::channel(1, async move |mut sortie| {
        let mut dernier = None;
        loop {
            let t = Zoned::now();
            let ici = (t.date(), t.hour(), t.minute(), if secondes { t.second() } else { 0 });
            if dernier != Some(ici) {
                dernier = Some(ici);
                if sortie.send(Message::Heure).await.is_err() {
                    return;
                }
            }
            let ms = 1000 - t.subsec_nanosecond() as u64 / 1_000_000;
            // Au plus 5 secondes d'un coup : l'heure est juste aussitôt après une mise en veille.
            let reste = if secondes { ms } else { ms + 1000 * (59 - t.second() as u64).min(4) };
            tokio::time::sleep(Duration::from_millis(reste + 2)).await;
        }
    })
}

fn mesures() -> impl futures::Stream<Item = Message> {
    stream::channel(1, async |mut sortie| {
        let mut l = Lecteur::new();
        // L'occupation se calcule entre deux lectures : la première vient vite.
        let mut attente = Duration::from_millis(250);
        loop {
            tokio::time::sleep(attente).await;
            attente = Duration::from_secs(2);
            l.lire();
            if sortie.send(Message::Mesures(Box::new(l.mesures.clone()))).await.is_err() {
                return;
            }
        }
    })
}

struct VilleSuivie(Ville);
impl std::hash::Hash for VilleSuivie {
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        (&self.0.nom, self.0.latitude.to_bits(), self.0.longitude.to_bits()).hash(h);
    }
}

fn temps(v: Ville) -> impl futures::Stream<Item = Message> {
    stream::channel(1, async move |mut sortie| {
        loop {
            let m = meteo::chercher(v.clone()).await;
            let attente = if m.is_some() { METEO_CHAQUE } else { METEO_ENCORE };
            if sortie.send(Message::Meteo(v.nom.clone(), m)).await.is_err() {
                return;
            }
            tokio::time::sleep(attente).await;
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_ressort_arrive_a_toutes_les_cadences() {
        for hz in [30., 60., 180.] {
            let mut r = Ressort { valeur: 0., vitesse: 0. };
            let mut t = 0.;
            while r.vers(100., 1. / hz, 0.2) {
                assert!(r.valeur <= 100.01, "dépasse à {hz} Hz");
                t += 1. / hz;
                assert!(t < 0.6, "trop long à {hz} Hz");
            }
            assert_eq!(r.valeur, 100.);
        }
    }

    #[test]
    fn le_flou_suit_les_coins() {
        let z = Rectangle::new(Point::new(10., 20.), Size::new(160., 160.));
        let v = flou(z, 1.);
        let aire: f32 = v.iter().map(|r| r.width * r.height).sum();
        let ronde = 160. * 160. - (4. - std::f32::consts::PI) * RAYON * RAYON;
        assert!((aire - ronde).abs() < 90., "{aire} contre {ronde}");
        assert!(v.iter().all(|r| r.x >= 10. && r.y >= 20. && r.x + r.width <= 170. && r.y + r.height <= 180.));
    }
}
