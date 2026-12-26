//! La carte de choix, la zone à tracer, le compte à rebours et la pastille du film : quatre surfaces, une seule à la fois.

use crate::film::{self, Commande, Film, Fin, Micro, Quoi, Reglages};
use crate::image::Fenetre;
use crate::moteur::Zone;
use crate::quitter::quitter;
use crate::{barre, image, vues};
use cosmic::app::{Core, Settings, Task};
use cosmic::iced::event::{self, wayland};
use cosmic::iced::keyboard::{self, Key, key::Named};
use cosmic::iced::platform_specific::runtime::wayland::layer_surface::{IcedMargin, IcedOutput, SctkLayerSurfaceSettings};
use cosmic::iced::platform_specific::shell::wayland::commands::{
    blur::blur,
    layer_surface::{Anchor, KeyboardInteractivity, Layer, destroy_layer_surface},
};
use cosmic::iced::{Color, Event, Limits, Point, Rectangle, Size, Subscription, mouse, stream, time, window};
use cosmic::{Application, Element, surface, widget};
use futures::SinkExt;
use futures::channel::mpsc::{UnboundedReceiver, unbounded};
use std::io::{Read, Write};
use std::os::unix::net::UnixListener;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use wayland_client::protocol::wl_output::WlOutput;

/// La pastille demandée s'en va toute seule quand elle serait dans le film.
const VUE: Duration = Duration::from_secs(5);
/// Une zone plus petite est un clic raté.
const PETITE: f32 = 48.;

#[derive(Clone, Debug)]
pub enum Message {
    Sortie(wayland::OutputEvent, WlOutput),
    Ouverte(window::Id),
    Souris(window::Id, Point),
    Presse(window::Id),
    Lache(window::Id),
    Echap,
    Entree,
    Quoi(Quoi),
    Ecran(String),
    Fenetre(isize),
    Son,
    Micro,
    Filmer,
    Vues(Vec<Fenetre>),
    MicroVu(Micro),
    CarteVue(bool),
    Compte,
    Pret(bool),
    Regarde,
    Pause,
    Muet,
    Arrete,
    Montre,
    Ordre(String),
}

#[derive(Clone, Debug)]
pub struct Ecran {
    pub sortie: WlOutput,
    pub nom: String,
    pub coin: (i32, i32),
    pub taille: (u32, u32),
    surface: window::Id,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Trait {
    surface: window::Id,
    de: Point,
    a: Point,
}

impl Trait {
    fn rectangle(&self) -> Rectangle {
        let (x, y) = (self.de.x.min(self.a.x), self.de.y.min(self.a.y));
        Rectangle::new(Point::new(x, y), Size::new((self.de.x - self.a.x).abs(), (self.de.y - self.a.y).abs()))
    }
}

pub enum Etape {
    Choix,
    Trace(Option<Trait>),
    Rebours(u8),
    /// Entre le compte à rebours et le film.
    Part,
    Filme(Box<Film>),
}

pub struct Appli {
    core: Core,
    pub etape: Etape,
    pub reglages: Reglages,
    pub ecrans: Vec<Ecran>,
    pub fenetres: Vec<Fenetre>,
    pub fenetre: usize,
    pub micro: Micro,
    /// La carte graphique sait filmer. Rien : on ne sait pas encore.
    pub carte: Option<bool>,
    pub place: Option<u64>,
    zone: Option<(String, Zone)>,
    /// La surface de l'étape : la carte, le compte ou la pastille.
    surface: Option<(window::Id, Size)>,
    souris: Point,
    vue: Option<Instant>,
    etat: Arc<Mutex<String>>,
}

pub struct Entrees {
    ordres: UnboundedReceiver<String>,
    etat: Arc<Mutex<String>>,
    micro: bool,
}

/// Ouvre la fenêtre ; `micro` l'allume d'office.
pub fn ouvre(ecoute: UnixListener, micro: bool) -> cosmic::iced::Result {
    let etat = Arc::new(Mutex::new(String::from("Choix du film")));
    let (dit, ordres) = unbounded();
    let dernier = etat.clone();
    std::thread::spawn(move || {
        for mut s in ecoute.incoming().flatten() {
            let mut mot = String::new();
            let _ = s.set_read_timeout(Some(Duration::from_secs(1)));
            if s.read_to_string(&mut mot).is_ok() {
                let reponse = if mot == "etat" { dernier.lock().unwrap().clone() } else { "C'est demandé".into() };
                let _ = s.write_all(reponse.as_bytes());
                let _ = dit.unbounded_send(mot);
            }
        }
    });
    let reglages = Settings::default().no_main_window(true).client_decorations(false).exit_on_close(false);
    cosmic::app::run::<Appli>(reglages, Entrees { ordres, etat, micro })
}

fn tache(f: impl FnOnce() -> Message + Send + 'static) -> Task<Message> {
    cosmic::task::future(async move { tokio::task::spawn_blocking(f).await.unwrap_or(Message::Regarde) })
}

fn apres(d: Duration, m: Message) -> Task<Message> {
    cosmic::task::future(async move {
        tokio::time::sleep(d).await;
        m
    })
}

impl Application for Appli {
    type Executor = cosmic::executor::Default;
    type Flags = Entrees;
    type Message = Message;
    const APP_ID: &'static str = "org.givre.Film";

    fn core(&self) -> &Core {
        &self.core
    }
    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn init(mut core: Core, e: Entrees) -> (Self, Task<Message>) {
        // le flou suit les coins ronds
        core.set_auto_blur(Default::default());
        let mut reglages = Reglages::lis();
        reglages.micro |= e.micro;
        let mut a = Self {
            core,
            etape: Etape::Choix,
            reglages,
            ecrans: vec![],
            fenetres: vec![],
            fenetre: 0,
            micro: Micro::Pret,
            carte: None,
            place: film::place(&film::dossier()),
            zone: None,
            surface: None,
            souris: Point::ORIGIN,
            vue: None,
            etat: e.etat,
        };
        use futures::StreamExt;
        let ordres = Task::stream(e.ordres.map(|m| cosmic::Action::App(Message::Ordre(m))));
        let lectures = [
            tache(|| Message::Vues(image::fenetres().unwrap_or_default())),
            tache(|| Message::MicroVu(film::micro())),
            tache(|| Message::CarteVue(film::carte())),
        ];
        let carte = a.pose(vues::CARTE, Anchor::empty(), IcedMargin::default(), None);
        (a, Task::batch([carte, ordres, Task::batch(lectures)]))
    }

    fn view(&self) -> Element<'_, Message> {
        widget::Space::new().into()
    }

    fn view_window(&self, id: window::Id) -> Element<'_, Message> {
        if let Etape::Trace(t) = &self.etape {
            let ici = t.filter(|t| t.surface == id).map(|t| t.rectangle());
            return vues::trace(ici, t.is_some());
        }
        match (&self.etape, &self.surface) {
            (Etape::Choix, Some((s, _))) if *s == id => vues::choix(self),
            (Etape::Rebours(n), Some((s, _))) if *s == id => vues::rebours(*n),
            (Etape::Filme(f), Some((s, _))) if *s == id => vues::pastille(f),
            _ => widget::Space::new().into(),
        }
    }

    fn style(&self) -> Option<cosmic::iced::theme::Style> {
        let encre = cosmic::theme::active().cosmic().on_bg_color().into();
        Some(cosmic::iced::theme::Style { background_color: Color::TRANSPARENT, text_color: encre, icon_color: encre })
    }

    fn subscription(&self) -> Subscription<Message> {
        let gestes = event::listen_with(|e, _, id| match e {
            Event::Window(window::Event::Opened { .. }) => Some(Message::Ouverte(id)),
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => Some(Message::Presse(id)),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => Some(Message::Lache(id)),
            Event::Mouse(mouse::Event::CursorMoved { position }) => Some(Message::Souris(id, position)),
            Event::Keyboard(keyboard::Event::KeyPressed { key: Key::Named(Named::Escape), .. }) => Some(Message::Echap),
            Event::Keyboard(keyboard::Event::KeyPressed { key: Key::Named(Named::Enter), .. }) => Some(Message::Entree),
            Event::PlatformSpecific(event::PlatformSpecific::Wayland(wayland::Event::Output(e, o))) => Some(Message::Sortie(e, o)),
            _ => None,
        });
        match &self.etape {
            Etape::Filme(f) => {
                let mut s = vec![gestes, time::every(Duration::from_millis(500)).map(|_| Message::Regarde)];
                if f.commence() || f.finit {
                    s.push(Subscription::run(barre::point));
                }
                Subscription::batch(s)
            }
            // un micro branché ou coupé pendant qu'on choisit
            Etape::Choix => Subscription::batch([gestes, Subscription::run(suit_le_micro)]),
            _ => gestes,
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Sortie(e, o) => return self.sortie(e, o),
            Message::Ouverte(id) => {
                if let Some((s, t)) = self.surface
                    && s == id
                {
                    return blur(s, Some(vues::flou(t))).discard();
                }
            }
            Message::Souris(id, p) => {
                self.souris = p;
                if let Etape::Trace(Some(t)) = &mut self.etape
                    && t.surface == id
                {
                    t.a = p;
                }
                if self.vue.is_some() {
                    self.vue = Some(Instant::now());
                }
            }
            Message::Presse(id) => {
                if let Etape::Trace(t) = &mut self.etape {
                    *t = Some(Trait { surface: id, de: self.souris, a: self.souris });
                }
            }
            Message::Lache(id) => return self.lache(id),
            Message::Echap => match self.etape {
                Etape::Trace(_) => return self.revient(),
                Etape::Choix | Etape::Rebours(_) => quitter_net(),
                _ => {}
            },
            Message::Entree if matches!(self.etape, Etape::Choix) => return self.commence(),
            Message::Entree => {}
            Message::Quoi(q) => self.reglages.quoi = q,
            Message::Ecran(n) => self.reglages.ecran = n,
            Message::Fenetre(pas) => {
                let n = self.fenetres.len().max(1) as isize;
                self.fenetre = (self.fenetre as isize + pas).rem_euclid(n) as usize;
            }
            Message::Son => self.reglages.son = !self.reglages.son,
            Message::Micro => self.reglages.micro = !self.reglages.micro,
            Message::Vues(l) => self.fenetres = l,
            Message::MicroVu(m) => self.micro = m,
            Message::CarteVue(c) => self.carte = Some(c),
            Message::Filmer => return self.commence(),

            Message::Compte => {
                if let Etape::Rebours(n) = &mut self.etape {
                    *n -= 1;
                    if *n > 0 {
                        return apres(Duration::from_secs(1), Message::Compte);
                    }
                    return self.part();
                }
            }
            Message::Pret(carte) => return self.filme(carte),
            Message::Regarde => return self.regarde(),

            Message::Pause => {
                if let Etape::Filme(f) = &mut self.etape {
                    f.pause();
                    self.vue = Some(Instant::now());
                }
                return self.pastille();
            }
            Message::Muet => {
                if let Etape::Filme(f) = &mut self.etape {
                    f.muet();
                }
            }
            Message::Arrete => {
                if let Etape::Filme(f) = &mut self.etape {
                    f.arrete();
                }
                return self.regarde();
            }
            Message::Montre => {
                self.vue = if self.vue.is_some() { None } else { Some(Instant::now()) };
                return self.pastille();
            }
            Message::Ordre(o) => match (o.as_str(), &self.etape) {
                ("bascule", Etape::Choix) => return self.commence(),
                ("bascule", Etape::Trace(_)) => return self.revient(),
                ("bascule" | "arrete", Etape::Rebours(_)) => quitter_net(),
                ("bascule" | "arrete", Etape::Filme(_)) => return self.update(Message::Arrete),
                ("arrete", Etape::Choix | Etape::Trace(_)) => quitter_net(),
                ("pause", Etape::Filme(_)) => return self.update(Message::Pause),
                _ => {}
            },
        }
        Task::none()
    }
}

/// Le micro peut être branché ou coupé pendant que la carte est ouverte.
fn suit_le_micro() -> impl futures::Stream<Item = Message> {
    stream::channel(1, async |mut dit| {
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let Ok(m) = tokio::task::spawn_blocking(film::micro).await else { return };
            if dit.send(Message::MicroVu(m)).await.is_err() {
                return;
            }
        }
    })
}

fn quitter_net() -> ! {
    let _ = std::fs::remove_file(crate::prise());
    let _ = std::fs::remove_file(numero());
    quitter(0)
}

/// Le panneau rapide y regarde s'il y a un film en cours.
fn numero() -> std::path::PathBuf {
    film::session().join("givre-enregistre.pid")
}

impl Appli {
    /// L'écran choisi, ou le premier.
    pub fn ecran(&self) -> Option<&Ecran> {
        self.ecrans.iter().find(|e| e.nom == self.reglages.ecran).or(self.ecrans.first())
    }

    /// Ce qui empêche de filmer ce choix, dit en une ligne.
    pub fn souci(&self) -> Option<&'static str> {
        if self.place.is_some_and(|p| p < film::POUR_COMMENCER) {
            return Some("Le disque est presque plein : libère 3 Go pour filmer");
        }
        (self.reglages.quoi == Quoi::Fenetre && self.carte == Some(false) && self.fenetres.is_empty()).then_some("Aucune fenêtre n'est ouverte")
    }

    fn sortie(&mut self, e: wayland::OutputEvent, sortie: WlOutput) -> Task<Message> {
        match e {
            wayland::OutputEvent::Created(Some(i)) | wayland::OutputEvent::InfoUpdate(i) => {
                let taille = i.logical_size.map_or((1920, 1080), |(l, h)| (l.max(1) as u32, h.max(1) as u32));
                let coin = i.logical_position.unwrap_or(i.location);
                let nom = i.name.clone().unwrap_or_default();
                match self.ecrans.iter_mut().find(|e| e.sortie == sortie) {
                    Some(e) => (e.nom, e.coin, e.taille) = (nom, coin, taille),
                    None => self.ecrans.push(Ecran { sortie, nom, coin, taille, surface: window::Id::unique() }),
                }
                self.ecrans.sort_by_key(|e| e.coin);
            }
            wayland::OutputEvent::Created(None) => {}
            wayland::OutputEvent::Removed => self.ecrans.retain(|e| e.sortie != sortie),
        }
        Task::none()
    }

    // --- les étapes

    fn commence(&mut self) -> Task<Message> {
        if !matches!(self.etape, Etape::Choix) || self.souci().is_some() {
            return Task::none();
        }
        self.reglages.garde();
        match self.reglages.quoi {
            Quoi::Zone => self.trace(),
            // COSMIC demande laquelle : pas de compte à rebours avant sa question
            Quoi::Fenetre if self.carte != Some(false) => {
                let enleve = self.enleve();
                Task::batch([enleve, self.part()])
            }
            _ => self.rebours(),
        }
    }

    fn trace(&mut self) -> Task<Message> {
        self.etape = Etape::Trace(None);
        let mut t = vec![self.enleve()];
        for e in &mut self.ecrans {
            e.surface = window::Id::unique();
            t.push(couche(SctkLayerSurfaceSettings {
                id: e.surface,
                layer: Layer::Overlay,
                keyboard_interactivity: KeyboardInteractivity::Exclusive,
                anchor: Anchor::all(),
                output: IcedOutput::Output(e.sortie.clone()),
                namespace: "givre-film-zone".into(),
                size: Some((None, None)),
                exclusive_zone: -1,
                size_limits: Limits::NONE.min_width(1.).min_height(1.),
                ..Default::default()
            }));
        }
        Task::batch(t)
    }

    fn enleve_les_voiles(&self) -> Task<Message> {
        Task::batch(self.ecrans.iter().map(|e| destroy_layer_surface(e.surface)))
    }

    /// De la zone à la carte de choix.
    fn revient(&mut self) -> Task<Message> {
        let voiles = self.enleve_les_voiles();
        self.etape = Etape::Choix;
        Task::batch([voiles, self.pose(vues::CARTE, Anchor::empty(), IcedMargin::default(), None)])
    }

    fn lache(&mut self, id: window::Id) -> Task<Message> {
        let Etape::Trace(trace) = &mut self.etape else { return Task::none() };
        let Some(t) = trace.take().filter(|t| t.surface == id) else { return Task::none() };
        let r = t.rectangle();
        let Some(e) = self.ecrans.iter().find(|e| e.surface == id) else { return Task::none() };
        let (l, h) = e.taille;
        let (x, y) = (r.x.clamp(0., l as f32), r.y.clamp(0., h as f32));
        let (large, haut) = ((r.x + r.width).min(l as f32) - x, (r.y + r.height).min(h as f32) - y);
        if large < PETITE || haut < PETITE {
            return Task::none();
        }
        let zone = Zone { x: x as u32, y: y as u32, large: large as u32, haut: haut as u32, ecran: e.taille };
        self.zone = Some((e.nom.clone(), zone));
        let voiles = self.enleve_les_voiles();
        Task::batch([voiles, self.rebours()])
    }

    /// L'écran où il se passe quelque chose : celui qu'on filme.
    fn ecran_filme(&self) -> Option<&Ecran> {
        match (&self.reglages.quoi, &self.zone) {
            (Quoi::Zone, Some((n, _))) => self.ecrans.iter().find(|e| &e.nom == n),
            (Quoi::Ecran, _) => self.ecran(),
            _ => None,
        }
    }

    fn rebours(&mut self) -> Task<Message> {
        let enleve = self.enleve();
        self.etape = Etape::Rebours(3);
        let sur = self.ecran_filme().map(|e| e.sortie.clone());
        let pose = self.pose(vues::COMPTE, Anchor::empty(), IcedMargin::default(), sur);
        Task::batch([enleve, pose, apres(Duration::from_secs(1), Message::Compte)])
    }

    fn part(&mut self) -> Task<Message> {
        self.etape = Etape::Part;
        let enleve = self.enleve();
        let sait = self.carte;
        let pret = cosmic::task::future(async move {
            // le temps que nos cartes quittent l'écran : elles ne doivent pas être dans le film
            tokio::time::sleep(Duration::from_millis(350)).await;
            Message::Pret(match sait {
                Some(c) => c,
                None => tokio::task::spawn_blocking(film::carte).await.unwrap_or(false),
            })
        });
        Task::batch([enleve, pret])
    }

    fn filme(&mut self, carte: bool) -> Task<Message> {
        self.carte = Some(carte);
        let (cible, zone, coin) = match (self.reglages.quoi, &self.zone) {
            (Quoi::Fenetre, _) => (self.fenetres.get(self.fenetre).map(|f| f.id.clone()).unwrap_or_default(), None, (0, 0)),
            (Quoi::Zone, Some((n, z))) => (n.clone(), Some(*z), self.ecran_filme().map_or((0, 0), |e| e.coin)),
            _ => (self.ecran().map(|e| e.nom.clone()).unwrap_or_default(), None, (0, 0)),
        };
        let micro = self.reglages.micro && self.micro != Micro::Absent;
        let commande = Commande { quoi: self.reglages.quoi, cible, zone, coin, son: self.reglages.son, micro };
        // lancé d'ici, le fil principal : le moteur s'arrête avec le fil qui l'a lancé
        match Film::lance(commande, carte) {
            Ok(f) => {
                let _ = std::fs::write(numero(), std::process::id().to_string());
                self.etape = Etape::Filme(Box::new(f));
                self.pastille()
            }
            Err(e) => {
                eprintln!("{e}");
                self.dernier_mot("Le film n'a pas pu commencer", "Je ne peux pas écrire dans Vidéos, Enregistrements. Vérifie le disque.")
            }
        }
    }

    fn regarde(&mut self) -> Task<Message> {
        let Etape::Filme(f) = &mut self.etape else { return Task::none() };
        let plein = !f.finit && film::place(&f.fichier).is_some_and(|p| p < film::POUR_CONTINUER);
        if plein {
            f.arrete();
            self.place = Some(0);
        }
        let mot = if f.finit { "Fin du film" } else if f.pause { "Film en pause" } else { "Film en cours" };
        *self.etat.lock().unwrap() = format!("{mot}, {}, {}, {}", film::chrono(f.temps()), film::taille(f.octets()), f.fichier.display());
        let Some(fin) = f.regarde() else { return self.pastille() };
        let raison = match fin {
            Fin::Garde if self.place == Some(0) => "plein",
            Fin::Garde => "bien",
            Fin::Coupe => "coupe",
            Fin::Annule => quitter_net(),
            Fin::Rate => return self.dernier_mot("Le film n'a pas pu commencer", "Réessaie. Si cela continue : ~/.local/state/givre/enregistre.log"),
        };
        let mut c = Command::new(std::env::current_exe().unwrap_or_else(|_| "givre-film".into()));
        c.args(["--fini", raison]).arg(&f.fichier).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0);
        let _ = c.spawn();
        quitter_net()
    }

    /// Une phrase, puis plus rien.
    fn dernier_mot(&mut self, titre: &'static str, texte: &'static str) -> Task<Message> {
        self.etape = Etape::Part;
        let enleve = self.enleve();
        let _ = std::fs::remove_file(numero());
        Task::batch([enleve, tache(move || {
            crate::previens(titre, texte);
            quitter_net()
        })])
    }

    // --- la pastille

    /// Où poser la pastille sans qu'elle soit filmée. Rien : elle le serait partout.
    fn hors_du_film(&self) -> Option<Option<WlOutput>> {
        let Some(filme) = self.ecran_filme() else { return Some(None) }; // une fenêtre seule est filmée sans ce qui passe devant
        if let Some(autre) = self.ecrans.iter().find(|e| e.nom != filme.nom) {
            return Some(Some(autre.sortie.clone()));
        }
        let (_, z) = self.zone.as_ref().filter(|_| self.reglages.quoi == Quoi::Zone)?;
        let t = vues::PASTILLE;
        let x = (filme.taille.0 as f32 - t.width) / 2.;
        let libre = z.y as f32 > vues::HAUT_PASTILLE + t.height || z.x as f32 > x + t.width || ((z.x + z.large) as f32) < x;
        libre.then(|| Some(filme.sortie.clone()))
    }

    /// Montre ou cache la pastille, selon ce qu'elle montrerait dans le film.
    fn pastille(&mut self) -> Task<Message> {
        let Etape::Filme(f) = &self.etape else { return Task::none() };
        let demandee = f.pause || self.vue.is_some_and(|v| v.elapsed() < VUE);
        if !demandee {
            self.vue = None;
        }
        let ou = self.hors_du_film();
        let voulue = f.commence() && !f.finit && (ou.is_some() || demandee);
        match (voulue, self.surface.is_some()) {
            (true, false) => {
                let sur = ou.unwrap_or_else(|| self.ecran_filme().map(|e| e.sortie.clone()));
                let marge = IcedMargin { top: vues::HAUT_PASTILLE as i32, ..Default::default() };
                self.pose(vues::PASTILLE, Anchor::TOP, marge, sur)
            }
            (false, true) => self.enleve(),
            _ => Task::none(),
        }
    }

    // --- les surfaces

    fn enleve(&mut self) -> Task<Message> {
        self.surface.take().map_or_else(Task::none, |(s, _)| destroy_layer_surface(s))
    }

    fn pose(&mut self, t: Size, anchor: Anchor, margin: IcedMargin, sur: Option<WlOutput>) -> Task<Message> {
        let id = window::Id::unique();
        self.surface = Some((id, t));
        // la pastille ne prend jamais le clavier : on est en train de jouer ou d'écrire
        let clavier = if matches!(self.etape, Etape::Filme(_)) { KeyboardInteractivity::None } else { KeyboardInteractivity::OnDemand };
        couche(SctkLayerSurfaceSettings {
            id,
            layer: Layer::Overlay,
            keyboard_interactivity: clavier,
            anchor,
            output: sur.map_or(IcedOutput::Active, IcedOutput::Output),
            namespace: "givre-film".into(),
            margin,
            size: Some((Some(t.width as u32), Some(t.height as u32))),
            exclusive_zone: -1,
            size_limits: Limits::NONE.min_width(1.).min_height(1.),
            ..Default::default()
        })
    }
}

fn couche(reglages: SctkLayerSurfaceSettings) -> Task<Message> {
    cosmic::task::message(cosmic::Action::Surface(surface::action::app_layer_shell(
        |_: &Appli| Default::default(),
        move |_: &mut Appli| reglages.clone(),
        None,
    )))
}
