//! Le panneau rapide, Windows+A : l'essentiel du PC sous la main, et il s'en va.
//!
//! Il n'a pas de moteur à lui : il montre et appelle ce qui existe (les réglages de COSMIC, `wpctl`,
//! `givre profil`, `givre jeux`, `givre-enregistre`). Fermé, il ne reste rien : le programme est parti.

mod etat;
#[path = "../../quitter.rs"]
mod quitter;
mod vues;

use cosmic::app::{Core, Settings, Task};
use cosmic::iced::event::{self, wayland};
use cosmic::iced::keyboard::{self, Key, key::Named};
use cosmic::iced::platform_specific::runtime::wayland::layer_surface::{IcedMargin, SctkLayerSurfaceSettings};
use cosmic::iced::platform_specific::shell::wayland::commands::{
    blur::blur,
    layer_surface::{Anchor, KeyboardInteractivity, Layer, destroy_layer_surface},
};
use cosmic::iced::{Color, Event, Limits, Point, Rectangle, Size, Subscription, mouse, stream, window};
use cosmic::{Application, Element, surface, widget};
use etat::{Jeu, Lumiere, Profil, Son};
use futures::channel::mpsc::{UnboundedReceiver, unbounded};
use futures::{SinkExt, StreamExt};
use quitter::quitter;
use std::fs::File;
use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, BufReader};

const AIDE: &str = "Le panneau rapide de Givre : l'essentiel du PC, en haut à droite de l'écran.

Utilisation : givre-panneau

  Relancé, il se ferme : le même raccourci l'ouvre et le ferme.
  --version   affiche la version";

/// Le temps laissé aux premières valeurs : le panneau s'ouvre alors déjà juste.
const PATIENCE: Duration = Duration::from_millis(70);

#[derive(Clone, Debug)]
pub enum Valeur {
    Sombre(bool),
    Calme(bool),
    Film(bool),
    Sortie(Option<Son>),
    Micro(Option<Son>),
    Jeu(Option<Jeu>),
    Profil(Option<Profil>),
    Lumiere(Option<(String, Lumiere)>),
}

/// Les petits boutons du bas : ils ferment le panneau et ouvrent autre chose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outil {
    Capture,
    Dicter,
    Themes,
    Parametres,
    Arreter,
    Filmer,
}

impl Outil {
    pub const PETITS: [Self; 5] = [Self::Capture, Self::Dicter, Self::Themes, Self::Parametres, Self::Arreter];

    fn programme(self) -> &'static str {
        match self {
            Self::Capture => "givre-capture",
            Self::Dicter => "givre-dicte",
            Self::Themes => "givre-theme",
            Self::Parametres => "cosmic-settings",
            Self::Arreter => "givre-arret",
            Self::Filmer => "givre-enregistre",
        }
    }
}

#[derive(Clone, Debug)]
pub enum Message {
    Ouverte(window::Id),
    Perdu(window::Id),
    Clic(window::Id),
    Fermer,
    Parti,
    Vu(Valeur),
    Sombre,
    Calme,
    Micro,
    Muet,
    Volume(u32),
    VolumeMis,
    Lumiere(u32),
    LumiereMise,
    Jeu,
    Profil(Profil),
    Film,
    Ouvre(Outil),
    /// Une commande a fini : la valeur relue, et la phrase à montrer si elle a échoué.
    Fait(Valeur, Option<String>),
    AvisFini(Instant),
}

pub struct Panneau {
    core: Core,
    carte: window::Id,
    /// Derrière la carte, tout l'écran : un clic dehors ferme.
    autour: window::Id,
    pub sombre: bool,
    pub calme: bool,
    pub film: bool,
    pub sortie: Option<Son>,
    pub micro: Option<Son>,
    pub jeu: Option<Jeu>,
    pub profil: Option<Profil>,
    /// Ce qui a répondu : avant, « aucun micro » serait un mensonge.
    pub profil_su: bool,
    pub sortie_sue: bool,
    pub micro_su: bool,
    pub jeu_su: bool,
    pub lumiere: Option<(String, Lumiere)>,
    pub outils: Vec<Outil>,
    pub avis: Option<(Instant, String)>,
    s_en_va: bool,
    /// Commandes en route : ce qu'on lit pendant ce temps est déjà vieux.
    en_route: u32,
    /// Volume et lumière : une seule commande à la fois, et toujours la dernière demande.
    volume: Reglette,
    eclat: Reglette,
}

#[derive(Default)]
struct Reglette {
    voulu: Option<u32>,
    part: bool,
    quand: Option<Instant>,
}

impl Reglette {
    /// La prochaine valeur à envoyer, si rien n'est déjà en route.
    fn prochaine(&mut self) -> Option<u32> {
        let v = if self.part { None } else { self.voulu.take() };
        self.part |= v.is_some();
        v
    }
    /// Le doigt est dessus, ou vient de partir.
    fn tenue(&self) -> bool {
        self.part || self.quand.is_some_and(|q| q.elapsed() < Duration::from_millis(500))
    }
}

impl Application for Panneau {
    type Executor = cosmic::executor::Default;
    type Flags = UnboundedReceiver<Valeur>;
    type Message = Message;
    const APP_ID: &'static str = "org.givre.Panneau";

    fn core(&self) -> &Core {
        &self.core
    }
    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn init(mut core: Core, mut lues: UnboundedReceiver<Valeur>) -> (Self, Task<Message>) {
        // Le flou suit les coins ronds de la carte : voir `flou`.
        core.set_auto_blur(Default::default());
        let mut p = Self {
            core,
            carte: window::Id::unique(),
            autour: window::Id::unique(),
            sombre: etat::reglage(etat::SOMBRE),
            calme: etat::reglage(etat::CALME),
            film: etat::lis_film(),
            sortie: None,
            micro: None,
            jeu: None,
            profil: None,
            profil_su: false,
            sortie_sue: false,
            micro_su: false,
            jeu_su: false,
            lumiere: etat::lis_lumiere(),
            outils: Outil::PETITS.into_iter().filter(|o| *o != Outil::Dicter || etat::outil(o.programme()).is_some()).collect(),
            avis: None,
            s_en_va: false,
            en_route: 0,
            volume: Reglette::default(),
            eclat: Reglette::default(),
        };
        let (fin, mut recues) = (Instant::now() + PATIENCE, 0);
        while recues < PREMIERES && Instant::now() < fin {
            match lues.try_recv() {
                Ok(v) => {
                    p.prend(v);
                    recues += 1;
                }
                Err(_) => std::thread::sleep(Duration::from_millis(2)),
            }
        }
        let suite = Task::stream(lues.map(|v| cosmic::Action::App(Message::Vu(v))));
        let taches = Task::batch([p.pose_la_carte(), p.pose_autour(), suite]);
        (p, taches)
    }

    fn view(&self) -> Element<'_, Message> {
        widget::Space::new().into()
    }

    fn view_window(&self, id: window::Id) -> Element<'_, Message> {
        if id == self.carte { vues::panneau(self) } else { widget::Space::new().into() }
    }

    fn style(&self) -> Option<cosmic::iced::theme::Style> {
        let encre = cosmic::theme::active().cosmic().on_bg_color().into();
        Some(cosmic::iced::theme::Style { background_color: Color::TRANSPARENT, text_color: encre, icon_color: encre })
    }

    fn subscription(&self) -> Subscription<Message> {
        let gestes = event::listen_with(|e, _, id| match e {
            Event::Window(window::Event::Opened { .. }) => Some(Message::Ouverte(id)),
            Event::Mouse(mouse::Event::ButtonPressed(_)) => Some(Message::Clic(id)),
            Event::Keyboard(keyboard::Event::KeyPressed { key: Key::Named(Named::Escape), .. }) => Some(Message::Fermer),
            Event::PlatformSpecific(event::PlatformSpecific::Wayland(wayland::Event::Layer(wayland::LayerEvent::Unfocused, _, id))) => {
                Some(Message::Perdu(id))
            }
            _ => None,
        });
        Subscription::batch([gestes, Subscription::run(suit_le_son), Subscription::run(suit_le_reste)])
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            // ce qu'on dit d'une surface avant sa première image peut se perdre
            Message::Ouverte(id) if id == self.carte => return self.floute(),
            Message::Ouverte(_) => {}
            Message::Parti => self.ferme(),
            // un outil va s'ouvrir : on attend qu'il soit lancé
            _ if self.s_en_va => {}
            Message::Perdu(id) if id == self.carte => self.ferme(),
            Message::Clic(id) if id == self.autour => self.ferme(),
            Message::Perdu(_) | Message::Clic(_) => {}
            Message::Fermer => self.ferme(),

            Message::Vu(v) => {
                let tenu = match v {
                    Valeur::Sortie(_) => self.volume.tenue(),
                    Valeur::Lumiere(_) => self.eclat.tenue(),
                    _ => self.en_route > 0,
                };
                if !tenu {
                    self.prend(v);
                }
            }
            Message::Fait(v, souci) => {
                self.en_route = self.en_route.saturating_sub(1);
                match (v, &mut self.sortie) {
                    // la réglette bouge encore : sa position est plus récente que ce qu'on vient de relire
                    (Valeur::Sortie(Some(lu)), Some(s)) if self.volume.tenue() => s.coupe = lu.coupe,
                    (v, _) => self.prend(v),
                }
                if let Some(s) = souci {
                    return self.dit(s);
                }
            }
            Message::AvisFini(quand) => {
                if self.avis.as_ref().is_some_and(|a| a.0 == quand) {
                    self.avis = None;
                }
            }

            Message::Sombre => {
                self.sombre = !self.sombre;
                if etat::regle(etat::SOMBRE, self.sombre).is_err() {
                    self.sombre = !self.sombre;
                    return self.dit("Le réglage n'a pas pu être écrit.".into());
                }
            }
            Message::Calme => {
                self.calme = !self.calme;
                if etat::regle(etat::CALME, self.calme).is_err() {
                    self.calme = !self.calme;
                    return self.dit("Le réglage n'a pas pu être écrit.".into());
                }
            }
            Message::Micro => {
                if let Some(m) = &mut self.micro {
                    m.coupe = !m.coupe;
                    let mots = ["set-mute", etat::MICRO, if m.coupe { "1" } else { "0" }];
                    return self.commande("wpctl", &mots, || Valeur::Micro(etat::lis_son(etat::MICRO)));
                }
            }
            Message::Muet => {
                if let Some(s) = &mut self.sortie {
                    s.coupe = !s.coupe;
                    let mots = ["set-mute", etat::SORTIE, if s.coupe { "1" } else { "0" }];
                    return self.commande("wpctl", &mots, || Valeur::Sortie(etat::lis_son(etat::SORTIE)));
                }
            }
            Message::Volume(v) => {
                let Some(s) = &mut self.sortie else { return Task::none() };
                // bouger le son le rallume
                let rallume = std::mem::take(&mut s.coupe);
                s.volume = v;
                self.volume.voulu = Some(v);
                self.volume.quand = Some(Instant::now());
                let envoie = self.envoie_le_volume();
                if rallume {
                    return Task::batch([envoie, self.commande("wpctl", &["set-mute", etat::SORTIE, "0"], || Valeur::Sortie(etat::lis_son(etat::SORTIE)))]);
                }
                return envoie;
            }
            Message::VolumeMis => {
                self.volume.part = false;
                return self.envoie_le_volume();
            }
            Message::Lumiere(v) => {
                let Some((_, l)) = &mut self.lumiere else { return Task::none() };
                l.valeur = (v * l.max + 50) / 100;
                self.eclat.voulu = Some(l.valeur);
                self.eclat.quand = Some(Instant::now());
                return self.envoie_la_lumiere();
            }
            Message::LumiereMise => {
                self.eclat.part = false;
                return self.envoie_la_lumiere();
            }
            Message::Jeu => {
                if let Some(j) = &mut self.jeu {
                    j.auto = !j.auto;
                    let mots = ["jeux", if j.auto { "--auto" } else { "--coupe" }];
                    return self.commande("givre", &mots, || Valeur::Jeu(etat::lis_jeu()));
                }
            }
            Message::Profil(p) => {
                self.profil = Some(p);
                return self.commande("givre", &["profil", p.mot()], || Valeur::Profil(etat::lis_profil()));
            }
            // la même commande arrête le film : le panneau reste, et le montre
            Message::Film if self.film => {
                self.film = false;
                return self.commande(Outil::Filmer.programme(), &[], || Valeur::Film(etat::lis_film()));
            }
            Message::Film => return self.ouvre(Outil::Filmer),
            Message::Ouvre(o) => return self.ouvre(o),
        }
        Task::none()
    }
}

/// Valeurs demandées avant l'ouverture, sans compter le profil : la commande est plus lente, il se pose juste après.
const PREMIERES: usize = 3;

impl Panneau {
    fn prend(&mut self, v: Valeur) {
        match v {
            Valeur::Sombre(b) => self.sombre = b,
            Valeur::Calme(b) => self.calme = b,
            Valeur::Film(b) => self.film = b,
            Valeur::Sortie(s) => (self.sortie, self.sortie_sue) = (s, true),
            Valeur::Micro(s) => (self.micro, self.micro_su) = (s, true),
            Valeur::Jeu(j) => (self.jeu, self.jeu_su) = (j, true),
            Valeur::Profil(p) => (self.profil, self.profil_su) = (p, true),
            Valeur::Lumiere(l) => self.lumiere = l,
        }
    }

    fn dit(&mut self, phrase: String) -> Task<Message> {
        let quand = Instant::now();
        self.avis = Some((quand, phrase));
        cosmic::task::future(async move {
            tokio::time::sleep(Duration::from_secs(5)).await;
            Message::AvisFini(quand)
        })
    }

    /// Lance une commande, puis relit la valeur : c'est le PC qui a raison, pas le bouton.
    fn commande(&mut self, programme: &str, mots: &[&str], relis: impl FnOnce() -> Valeur + Send + 'static) -> Task<Message> {
        self.en_route += 1;
        let mut c = Command::new(etat::outil(programme).unwrap_or_else(|| programme.into()));
        c.args(mots);
        cosmic::task::future(async move {
            tokio::task::spawn_blocking(move || {
                let souci = match c.stdin(Stdio::null()).output() {
                    Ok(r) if r.status.success() => None,
                    Ok(r) => Some(phrase(&String::from_utf8_lossy(&r.stderr))),
                    Err(_) => Some(phrase("")),
                };
                Message::Fait(relis(), souci)
            })
            .await
            .unwrap_or(Message::Fermer)
        })
    }

    fn envoie_le_volume(&mut self) -> Task<Message> {
        let Some(v) = self.volume.prochaine() else { return Task::none() };
        attends(regle_le_volume(v), Message::VolumeMis)
    }

    fn envoie_la_lumiere(&mut self) -> Task<Message> {
        let Some((ecran, _)) = &self.lumiere else { return Task::none() };
        let Some(v) = self.eclat.prochaine() else { return Task::none() };
        attends(regle_la_lumiere(ecran, v), Message::LumiereMise)
    }

    /// Le panneau part d'abord : ni la capture ni le film ne doivent le montrer.
    fn ouvre(&mut self, o: Outil) -> Task<Message> {
        let Some(chemin) = etat::outil(o.programme()) else {
            return self.dit(format!("Il manque le programme « {} ».", o.programme()));
        };
        let partir = cosmic::task::future(async move {
            tokio::time::sleep(Duration::from_millis(120)).await;
            let _ = Command::new(chemin).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0).spawn();
            Message::Parti
        });
        self.s_en_va = true;
        Task::batch([destroy_layer_surface(self.carte), destroy_layer_surface(self.autour), partir])
    }

    fn ferme(&mut self) -> ! {
        // la dernière position de la réglette part toujours
        if let Some(v) = self.volume.voulu.take() {
            let _ = regle_le_volume(v).spawn();
        }
        if let (Some(v), Some((ecran, _))) = (self.eclat.voulu.take(), &self.lumiere) {
            let _ = regle_la_lumiere(ecran, v).spawn();
        }
        quitter(0)
    }

    // --- les deux surfaces

    fn taille(&self) -> Size {
        Size::new(vues::LARGE, vues::hauteur(self.lumiere.is_some()))
    }

    fn pose_la_carte(&self) -> Task<Message> {
        let t = self.taille();
        couche(SctkLayerSurfaceSettings {
            id: self.carte,
            layer: Layer::Overlay,
            keyboard_interactivity: KeyboardInteractivity::OnDemand,
            anchor: Anchor::TOP | Anchor::RIGHT,
            namespace: "givre-panneau".into(),
            margin: IcedMargin { top: 16, right: 16, ..Default::default() },
            size: Some((Some(t.width as u32), Some(t.height as u32))),
            size_limits: Limits::NONE.min_width(1.).min_height(1.),
            ..Default::default()
        })
    }

    /// Sous la carte, et par-dessus la barre et le dock.
    fn pose_autour(&self) -> Task<Message> {
        couche(SctkLayerSurfaceSettings {
            id: self.autour,
            layer: Layer::Top,
            keyboard_interactivity: KeyboardInteractivity::None,
            anchor: Anchor::all(),
            namespace: "givre-panneau-autour".into(),
            size: Some((None, None)),
            exclusive_zone: -1,
            size_limits: Limits::NONE.min_width(1.).min_height(1.),
            ..Default::default()
        })
    }

    fn floute(&self) -> Task<Message> {
        blur(self.carte, Some(flou(self.taille()))).discard()
    }
}

fn couche(reglages: SctkLayerSurfaceSettings) -> Task<Message> {
    cosmic::task::message(cosmic::Action::Surface(surface::action::app_layer_shell(
        |_: &Panneau| Default::default(),
        move |_: &mut Panneau| reglages.clone(),
        None,
    )))
}

/// Les bandes qui suivent les coins ronds : le flou ne déborde pas.
fn flou(t: Size) -> Vec<Rectangle> {
    let r = vues::ROND;
    let creux = |i: f32| {
        let d = r - i - 0.5;
        (r - (r * r - d * d).max(0.).sqrt()).ceil()
    };
    let bande = |y: f32, h: f32, c: f32| Rectangle::new(Point::new(c, y), Size::new(t.width - 2. * c, h));
    let mut v = vec![bande(r, t.height - 2. * r, 0.)];
    for i in 0..r as u32 {
        let (i, c) = (i as f32, creux(i as f32));
        v.extend([bande(i, 1., c), bande(t.height - i - 1., 1., c)]);
    }
    v
}

/// La raison donnée par la commande, telle qu'on la montre.
fn phrase(plainte: &str) -> String {
    let p = plainte.lines().find_map(|l| l.trim().strip_prefix("Erreur :")).map(str::trim).unwrap_or_default();
    let mut c = p.chars();
    match c.next() {
        Some(premier) => premier.to_uppercase().chain(c).collect(),
        None => "Ça n'a pas marché. Réessaie dans un instant.".into(),
    }
}

fn regle_le_volume(v: u32) -> Command {
    let mut c = Command::new("wpctl");
    c.args(["set-volume", etat::SORTIE, &format!("{v}%")]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    c
}

/// La session a le droit de régler son écran, sans mot de passe.
fn regle_la_lumiere(ecran: &str, v: u32) -> Command {
    let mut c = Command::new("busctl");
    c.args(["call", "org.freedesktop.login1", "/org/freedesktop/login1/session/auto", "org.freedesktop.login1.Session", "SetBrightness", "ssu"]);
    c.args(["backlight", ecran, &v.to_string()]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    c
}

fn attends(mut c: Command, apres: Message) -> Task<Message> {
    cosmic::task::future(async move {
        let _ = tokio::task::spawn_blocking(move || c.status()).await;
        apres
    })
}

// --- ce qui change pendant que le panneau est ouvert

/// PipeWire dit quand le son change ; sans lui, on regarde toutes les secondes.
fn suit_le_son() -> impl futures::Stream<Item = Message> {
    stream::channel(4, async |mut dit| {
        let mut ecoute = ecoute_le_son();
        // le premier tour lit tout de suite : sans rien qui bouge, aucune annonce ne viendrait
        let mut premier = true;
        loop {
            match &mut ecoute {
                _ if std::mem::take(&mut premier) => {}
                Some((_, lignes)) => match lignes.next_line().await {
                    Ok(Some(l)) if l.contains(" on sink") || l.contains(" on source") || l.contains(" on server") => {
                        // un seul geste fait plusieurs annonces
                        while let Ok(Ok(Some(_))) = tokio::time::timeout(Duration::from_millis(30), lignes.next_line()).await {}
                    }
                    Ok(Some(_)) => continue,
                    _ => {
                        ecoute = None;
                        continue;
                    }
                },
                None => tokio::time::sleep(Duration::from_secs(1)).await,
            }
            for (prise, valeur) in [(etat::SORTIE, Valeur::Sortie as fn(_) -> _), (etat::MICRO, Valeur::Micro)] {
                let Ok(s) = tokio::task::spawn_blocking(move || etat::lis_son(prise)).await else { return };
                if dit.send(Message::Vu(valeur(s))).await.is_err() {
                    return;
                }
            }
        }
    })
}

type Annonces = (tokio::process::Child, tokio::io::Lines<BufReader<tokio::process::ChildStdout>>);

fn ecoute_le_son() -> Option<Annonces> {
    let mut c = tokio::process::Command::new("pactl");
    c.arg("subscribe").env("LC_ALL", "C").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
    // il part avec nous, même quand on part d'un coup
    unsafe { c.pre_exec(|| { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL); Ok(()) }) };
    let mut e = c.spawn().ok()?;
    let lignes = BufReader::new(e.stdout.take()?).lines();
    Some((e, lignes))
}

fn suit_le_reste() -> impl futures::Stream<Item = Message> {
    stream::channel(8, async |mut dit| {
        for tour in 1u32.. {
            tokio::time::sleep(Duration::from_millis(700)).await;
            let lues = tokio::task::spawn_blocking(move || {
                let mut v = vec![Valeur::Sombre(etat::reglage(etat::SOMBRE)), Valeur::Calme(etat::reglage(etat::CALME)), Valeur::Film(etat::lis_film())];
                if let l @ Some(_) = etat::lis_lumiere() {
                    v.push(Valeur::Lumiere(l));
                }
                if tour % 4 == 0 {
                    v.extend([Valeur::Jeu(etat::lis_jeu()), Valeur::Profil(etat::lis_profil())]);
                }
                v
            });
            for v in lues.await.unwrap_or_default() {
                if dit.send(Message::Vu(v)).await.is_err() {
                    return;
                }
            }
        }
    })
}

/// Le même raccourci ouvre et ferme : le panneau ouvert tient le verrou, avec son numéro dedans.
fn deja_ouvert() -> bool {
    let chemin = etat::dossier_session().join("givre-panneau");
    let Ok(mut f) = File::options().read(true).write(true).create(true).truncate(false).open(chemin) else { return false };
    if f.try_lock().is_ok() {
        let _ = f.set_len(0);
        let _ = write!(f, "{}", std::process::id());
        std::mem::forget(f); // le verrou tombe avec le programme
        return false;
    }
    let mut numero = String::new();
    let _ = f.read_to_string(&mut numero);
    if let Ok(n @ 2..) = numero.trim().parse::<i32>() {
        unsafe { libc::kill(n, libc::SIGTERM) };
    }
    true
}

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        None => {}
        Some("--version" | "-V") => {
            println!("givre-panneau {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Some(a) => {
            let aide = matches!(a, "--help" | "-h");
            if !aide {
                eprintln!("Option inconnue : {a}\n");
            }
            println!("{AIDE}");
            return ExitCode::from(if aide { 0 } else { 2 });
        }
    }
    if deja_ouvert() {
        return ExitCode::SUCCESS;
    }
    // les lectures partent tout de suite : elles finissent pendant que la fenêtre se prépare
    let (dit, lues) = unbounded();
    let lectures: [fn() -> Valeur; 4] = [
        || Valeur::Sortie(etat::lis_son(etat::SORTIE)),
        || Valeur::Micro(etat::lis_son(etat::MICRO)),
        || Valeur::Jeu(etat::lis_jeu()),
        || Valeur::Profil(etat::lis_profil()),
    ];
    for lis in lectures {
        let dit = dit.clone();
        std::thread::spawn(move || _ = dit.unbounded_send(lis()));
    }
    drop(dit);
    let reglages = Settings::default().no_main_window(true).client_decorations(false).exit_on_close(false);
    if let Err(e) = cosmic::app::run::<Panneau>(reglages, lues) {
        eprintln!("Le panneau n'a pas pu s'ouvrir : {e}");
        return ExitCode::FAILURE;
    }
    quitter(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_reglette_envoie_une_demande_a_la_fois() {
        let mut r = Reglette::default();
        assert_eq!(r.prochaine(), None);
        r.voulu = Some(10);
        assert_eq!(r.prochaine(), Some(10));
        // deux gestes pendant que la première commande travaille : seul le dernier compte
        r.voulu = Some(20);
        assert_eq!(r.prochaine(), None);
        r.voulu = Some(30);
        assert_eq!(r.prochaine(), None);
        r.part = false;
        assert_eq!(r.prochaine(), Some(30));
        r.part = false;
        assert_eq!(r.prochaine(), None);
    }

    #[test]
    fn les_phrases() {
        assert_eq!(phrase("Erreur : ce profil n'est pas disponible sur cette machine.\n"), "Ce profil n'est pas disponible sur cette machine.");
        assert!(phrase("Translate ID error").starts_with("Ça n'a pas marché"));
    }

    #[test]
    fn le_flou_suit_les_coins() {
        let t = Size::new(360., 500.);
        let v = flou(t);
        let aire: f32 = v.iter().map(|r| r.width * r.height).sum();
        let ronde = 360. * 500. - (4. - std::f32::consts::PI) * vues::ROND * vues::ROND;
        assert!((aire - ronde).abs() < 60., "{aire} contre {ronde}");
        assert!(v.iter().all(|r| r.x >= 0. && r.y >= 0. && r.x + r.width <= 360. && r.y + r.height <= 500.));
    }
}
