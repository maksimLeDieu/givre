//! La fenêtre : ce qui est choisi, ce qu'on peut en faire, le travail, le résultat.

use crate::fichiers::{Fichier, Genre, duree, taille};
use crate::moteur::{self, Atelier, Bilan, Choix, Pour, Souci, Suivi};
use crate::propositions::{Proposition, propose};
use crate::quitter::quitter;
use crate::{copie, reglages};
use cosmic::app::{Core, Settings, Task};
use cosmic::iced::core::{Border, layout::Limits};
use cosmic::iced::keyboard::{self, Key, key::Named};
use cosmic::iced::{Alignment, Background, Color, ContentFit, Event, Length, Size, Subscription, event, window};
use cosmic::theme::{self, Container};
use cosmic::widget::{self, button, column, container, icon, image, row, text};
use cosmic::{Application, ApplicationExt, Element};
use futures::StreamExt;
use futures::channel::mpsc;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

const TITRE: &str = "Convertir ou réduire";
/// Cadence d'envoi à la fenêtre : fluide, et léger à dessiner.
const CADENCE: Duration = Duration::from_millis(80);
static SAISIE: LazyLock<widget::Id> = LazyLock::new(widget::Id::unique);

pub fn ouvre(chemins: Vec<PathBuf>) -> cosmic::iced::Result {
    let fichiers: Vec<_> = chemins.into_iter().map(Fichier::nouveau).collect();
    let reglages = Settings::default()
        .size(Size::new(LARGEUR, hauteur(&fichiers)))
        .size_limits(Limits::NONE.min_width(400.).min_height(400.))
        // la fermeture passe par nous : rien ne doit rester derrière
        .exit_on_close(false);
    cosmic::app::run::<Fenetre>(reglages, fichiers)
}

const LARGEUR: f32 = 560.;
/// Le conseil pour une vidéo trop longue a une explication et trois choix.
const HAUTEUR_AVIS: f32 = 590.;

/// Juste la place des choix : deux ou trois rangées sous le principal.
fn hauteur(fichiers: &[Fichier]) -> f32 {
    let un = |g| fichiers.iter().all(|f| f.genre == g);
    if un(Genre::Video) && fichiers.iter().any(|f| crate::fichiers::extension(&f.chemin) != "mp4") {
        510.
    } else if un(Genre::Image) {
        470.
    } else {
        430.
    }
}

enum Etape {
    Choix,
    Taille,
    /// L'image serait floue : le dire avant, et proposer mieux.
    Avis(u64, Pour),
    Travail(Suivi),
    Fini(Bilan),
    Rate(String),
}

#[derive(Clone, Debug)]
pub enum Message {
    Connus(Arc<Vec<Fichier>>),
    Vignette(usize, image::Handle),
    Legere(Option<u64>),
    Choisir(Choix),
    Lancer(Choix),
    Saisie(String),
    Infos(bool),
    Suivi(Suivi),
    Fini(Result<Bilan, Souci>),
    Annuler,
    Retour,
    Copier,
    Copie(bool),
    Dossier,
    Entree,
    Bouge(bool),
    Fermer,
}

struct Fenetre {
    core: Core,
    fichiers: Vec<Fichier>,
    connus: bool,
    vignettes: Vec<(usize, image::Handle)>,
    legere: Option<u64>,
    propositions: Result<Vec<Proposition>, String>,
    etape: Etape,
    saisie: String,
    sans_infos: bool,
    stop: Arc<AtomicBool>,
    /// Échap pendant le travail : la deuxième fois arrête.
    echap: Option<Instant>,
    /// Fermer dès que le ménage est fait.
    ferme_apres: bool,
    copie: Option<bool>,
}

impl Application for Fenetre {
    type Executor = cosmic::executor::Default;
    type Flags = Vec<Fichier>;
    type Message = Message;
    const APP_ID: &'static str = "org.givre.Convertir";

    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn init(mut core: Core, fichiers: Vec<Fichier>) -> (Self, Task<Message>) {
        core.window.show_maximize = false;
        core.window.show_minimize = true;
        let mut f = Self {
            core,
            propositions: Ok(Vec::new()),
            connus: false,
            vignettes: Vec::new(),
            legere: None,
            etape: Etape::Choix,
            saisie: String::new(),
            sans_infos: false,
            stop: Arc::default(),
            echap: None,
            ferme_apres: false,
            copie: None,
            fichiers,
        };
        f.set_header_title(TITRE.into());
        let titre = match f.core.main_window_id() {
            Some(id) => f.set_window_title(TITRE.into(), id),
            None => Task::none(),
        };
        let regarde = regarde(f.fichiers.clone());
        (f, Task::batch([titre, regarde]))
    }

    fn on_app_exit(&mut self) -> Option<Message> {
        Some(Message::Fermer)
    }

    fn on_escape(&mut self) -> Task<Message> {
        match self.etape {
            Etape::Taille | Etape::Avis(..) => self.update(Message::Retour),
            Etape::Travail(_) if self.echap.is_none_or(|e| e.elapsed() > Duration::from_secs(4)) => {
                self.echap = Some(Instant::now());
                Task::none()
            }
            Etape::Travail(_) => self.update(Message::Annuler),
            _ => self.update(Message::Fermer),
        }
    }

    fn subscription(&self) -> Subscription<Message> {
        event::listen_with(|e, statut, _| match e {
            Event::Window(window::Event::CloseRequested) => Some(Message::Fermer),
            Event::Keyboard(keyboard::Event::KeyPressed { key: Key::Named(k), .. }) if statut == event::Status::Ignored => match k {
                Named::Enter => Some(Message::Entree),
                Named::ArrowDown | Named::ArrowRight => Some(Message::Bouge(true)),
                Named::ArrowUp | Named::ArrowLeft => Some(Message::Bouge(false)),
                _ => None,
            },
            _ => None,
        })
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Connus(l) => {
                self.fichiers.clone_from(&l);
                self.connus = true;
                self.propose();
            }
            Message::Vignette(i, v) => self.vignettes.push((i, v)),
            Message::Legere(t) => {
                // « rien à gagner » quand l'essai n'a pas marché
                self.legere = Some(t.unwrap_or(u64::MAX));
                self.propose();
            }
            Message::Choisir(c) => {
                if let Choix::Limite(max, pour, None) = c {
                    if pour == Pour::Libre && max == 0 {
                        self.etape = Etape::Taille;
                        return widget::text_input::focus(SAISIE.clone());
                    }
                    if self.floue(max) {
                        self.etape = Etape::Avis(max, pour);
                        return self.haute(HAUTEUR_AVIS);
                    }
                }
                return self.lancer(c);
            }
            Message::Lancer(c) => return self.lancer(c),
            Message::Saisie(t) => self.saisie = t.chars().filter(|c| c.is_ascii_digit() || matches!(c, ',' | '.')).take(6).collect(),
            Message::Infos(oui) => self.sans_infos = oui,
            Message::Suivi(mut s) => {
                if let Etape::Travail(avant) = &mut self.etape {
                    // le temps qui reste ne saute pas
                    if let (Some(a), Some(n)) = (avant.reste, s.reste) {
                        s.reste = Some(a.mul_f32(0.85) + n.mul_f32(0.15));
                    }
                    *avant = s;
                }
            }
            Message::Fini(r) => {
                if self.ferme_apres {
                    self.fin();
                }
                match r {
                    Ok(b) => {
                        self.etape = Etape::Fini(b);
                        self.copie = None;
                    }
                    Err(Souci::Arrete) => self.etape = Etape::Choix,
                    Err(Souci::Rate(e)) => self.etape = Etape::Rate(e),
                }
            }
            Message::Annuler => self.stop.store(true, Ordering::Relaxed),
            Message::Retour => {
                let avis = matches!(self.etape, Etape::Avis(..));
                self.etape = Etape::Choix;
                if avis {
                    return self.haute(hauteur(&self.fichiers));
                }
            }
            Message::Copier => {
                if let Etape::Fini(b) = &self.etape {
                    let l = b.sorties.clone();
                    return cosmic::task::future(async move { Message::Copie(tokio::task::spawn_blocking(move || copie::copie(&l)).await.unwrap_or(false)) });
                }
            }
            Message::Copie(oui) => self.copie = Some(oui),
            Message::Dossier => {
                if let Etape::Fini(b) = &self.etape
                    && let Some(s) = b.sorties.last()
                {
                    // Fichiers ouvre le dossier et choisit le nouveau fichier ; un autre ouvre au moins le dossier
                    let ouvre = |p: &str, a: &std::path::Path| std::process::Command::new(p).arg(a).process_group(0).spawn();
                    if ouvre("cosmic-files", s).is_err() {
                        let _ = ouvre("xdg-open", s.parent().unwrap_or(s));
                    }
                }
                self.fin();
            }
            Message::Entree => match &self.etape {
                Etape::Choix => {
                    if let Some(p) = self.propositions.as_ref().ok().and_then(|p| p.first()).filter(|p| p.possible) {
                        return self.update(Message::Choisir(p.choix.clone()));
                    }
                }
                Etape::Taille => {
                    if let Some(max) = self.max_saisi() {
                        return self.update(Message::Choisir(Choix::Limite(max, Pour::Libre, None)));
                    }
                }
                Etape::Avis(max, pour) => {
                    if let Some(d) = self.debut(*max) {
                        return self.lancer(Choix::Limite(*max, *pour, Some(d)));
                    }
                }
                Etape::Fini(_) if self.copie == Some(true) => self.fin(),
                Etape::Fini(_) => return self.update(Message::Copier),
                Etape::Rate(_) => self.etape = Etape::Choix,
                Etape::Travail(_) => {}
            },
            Message::Bouge(suivant) => {
                return if suivant { cosmic::iced::widget::operation::focus_next() } else { cosmic::iced::widget::operation::focus_previous() };
            }
            Message::Fermer => {
                if matches!(self.etape, Etape::Travail(_)) {
                    // le ménage d'abord, la fenêtre ensuite
                    self.ferme_apres = true;
                    self.stop.store(true, Ordering::Relaxed);
                } else {
                    self.fin();
                }
            }
        }
        Task::none()
    }

    fn view(&self) -> Element<'_, Message> {
        let e = theme::spacing();
        let corps = match &self.etape {
            Etape::Choix => self.vue_choix(),
            Etape::Taille => self.vue_taille(),
            Etape::Avis(max, pour) => self.vue_avis(*max, *pour),
            Etape::Travail(s) => self.vue_travail(s),
            Etape::Fini(b) => self.vue_fini(b),
            Etape::Rate(raison) => milieu(vec![
                rond("dialog-warning-symbolic", Teinte::Attention),
                text::title3("Ça n'a pas marché").into(),
                text::body(raison).align_x(Alignment::Center).into(),
                discret("Ton fichier d'origine n'a pas été touché."),
            ]),
        };
        container(corps).width(Length::Fill).height(Length::Fill).padding([0, e.space_m]).into()
    }

    fn footer(&self) -> Option<Element<'_, Message>> {
        let (gauche, droite): (Option<Element<'_, Message>>, Element<'_, Message>) = match &self.etape {
            Etape::Choix => {
                if self.propositions.is_ok() {
                    return None;
                }
                (None, button::standard("Fermer").on_press(Message::Fermer).into())
            }
            Etape::Taille => (
                Some(button::text("Retour").on_press(Message::Retour).into()),
                button::suggested("Réduire").on_press_maybe(self.max_saisi().map(|m| Message::Choisir(Choix::Limite(m, Pour::Libre, None)))).into(),
            ),
            Etape::Avis(..) => (Some(button::text("Retour").on_press(Message::Retour).into()), widget::space::horizontal().width(0).into()),
            Etape::Travail(_) => {
                let arret = self.stop.load(Ordering::Relaxed);
                let b = button::standard(if arret { "Arrêt…" } else { "Annuler" }).on_press_maybe((!arret).then_some(Message::Annuler));
                return Some(container(b).center_x(Length::Fill).padding([0, 0, 8, 0]).into());
            }
            Etape::Fini(b) => (
                Some(button::standard("Ouvrir le dossier").on_press(Message::Dossier).into()),
                match self.copie {
                    Some(true) => button::suggested("Fermer").on_press(Message::Fermer).into(),
                    _ => button::suggested(if b.sorties.len() > 1 { "Copier les fichiers" } else { "Copier le fichier" }).on_press(Message::Copier).into(),
                },
            ),
            Etape::Rate(_) => (
                Some(button::text("Fermer").on_press(Message::Fermer).into()),
                button::suggested("Choisir autre chose").on_press(Message::Retour).into(),
            ),
        };
        let barre = row::with_capacity(3).push_maybe(gauche).push(widget::space::horizontal()).push(droite).align_y(Alignment::Center);
        Some(container(barre).padding([0, 16, 8, 16]).width(Length::Fill).into())
    }
}

/// Regarde les fichiers, leurs vignettes, puis ce que les images gagneraient. Jamais sur le fil de la fenêtre.
fn regarde(mut l: Vec<Fichier>) -> Task<Message> {
    let (tx, rx) = mpsc::unbounded();
    std::thread::spawn(move || {
        let fils = std::thread::available_parallelism().map_or(2, usize::from).min(8);
        let part = l.len().div_ceil(fils).max(1);
        std::thread::scope(|s| {
            for bout in l.chunks_mut(part) {
                s.spawn(|| bout.iter_mut().for_each(Fichier::regarde));
            }
        });
        let _ = tx.unbounded_send(Message::Connus(Arc::new(l.clone())));
        let Ok(atelier) = Atelier::ouvre("vignettes") else { return };
        for (i, f) in l.iter().enumerate().take(3) {
            if let Some(o) = moteur::vignette(f, &atelier, i).and_then(|v| std::fs::read(v).ok()) {
                let _ = tx.unbounded_send(Message::Vignette(i, image::Handle::from_bytes(o)));
            }
        }
        if l.iter().all(|f| f.genre == Genre::Image && !f.illisible) {
            let _ = tx.unbounded_send(Message::Legere(moteur::taille_legere(&l, &atelier)));
        }
    });
    cosmic::task::stream(rx.map(cosmic::Action::from))
}

impl Fenetre {
    /// Change la hauteur de la fenêtre, pour que tous les choix se voient d'un coup.
    fn haute(&self, h: f32) -> Task<Message> {
        self.core.main_window_id().map_or_else(Task::none, |id| window::resize(id, Size::new(LARGEUR, h)))
    }

    fn propose(&mut self) {
        self.propositions = propose(&self.fichiers, self.legere, moteur::present("gs"));
    }

    /// Plus rien à nous sur le disque, puis la fin.
    fn fin(&self) -> ! {
        moteur::menage();
        quitter(0)
    }

    fn videos(&self) -> impl Iterator<Item = &Fichier> {
        self.fichiers.iter().filter(|f| f.genre == Genre::Video)
    }

    fn floue(&self, max: u64) -> bool {
        self.videos().filter(|f| !moteur::deja_bon(f, max)).any(|f| reglages::plan(f, max, f.duree).is_none_or(|p| p.laid))
    }

    /// Le début qui reste net, le même pour toutes les vidéos.
    fn debut(&self, max: u64) -> Option<f64> {
        let floues = self.videos().filter(|f| reglages::plan(f, max, f.duree).is_none_or(|p| p.laid));
        floues.map(|f| reglages::debut_net(f, max)).try_fold(f64::INFINITY, |a, d| Some(a.min(d?)))
    }

    fn max_saisi(&self) -> Option<u64> {
        let mo: f64 = self.saisie.replace(',', ".").parse().ok()?;
        (0.1..=100_000.).contains(&mo).then_some((mo * 1e6) as u64)
    }

    fn lancer(&mut self, choix: Choix) -> Task<Message> {
        self.etape = Etape::Travail(Suivi { nombre: self.fichiers.len(), ..Suivi::default() });
        self.stop = Arc::default();
        self.echap = None;
        let (stop, fichiers, sans) = (Arc::clone(&self.stop), self.fichiers.clone(), self.sans_infos);
        let (tx, rx) = mpsc::unbounded();
        std::thread::spawn(move || {
            let mut dernier: Option<Instant> = None;
            let r = moteur::convertit(&fichiers, &choix, sans, &stop, &mut |s| {
                if dernier.is_none_or(|d| d.elapsed() >= CADENCE) {
                    dernier = Some(Instant::now());
                    let _ = tx.unbounded_send(Message::Suivi(s));
                }
            });
            let _ = tx.unbounded_send(Message::Fini(r));
        });
        cosmic::task::stream(rx.map(cosmic::Action::from))
    }

    // ------------------------------------------------------------ vues

    /// Ce qui a été choisi : son image, son nom, ses mesures.
    fn entete(&self) -> Element<'_, Message> {
        let e = theme::spacing();
        let (nom, details) = match self.fichiers.as_slice() {
            [f] => (court(&f.nom, 40), if self.connus { f.details() } else { taille(f.octets) }),
            l => {
                let mot = |g: Genre, un: &str| l.iter().all(|f| f.genre == g).then(|| format!("{} {un}s", l.len()));
                let nom = mot(Genre::Video, "vidéo")
                    .or_else(|| mot(Genre::Image, "image"))
                    .or_else(|| mot(Genre::Son, "son"))
                    .or_else(|| mot(Genre::Bureau, "document"))
                    .or_else(|| mot(Genre::Pdf, "PDF").map(|_| format!("{} PDF", l.len())))
                    .unwrap_or_else(|| format!("{} fichiers", l.len()));
                let total: f64 = l.iter().map(|f| f.duree).sum();
                let mut d = taille(l.iter().map(|f| f.octets).sum());
                if total > 1. {
                    d = format!("{}  ·  {d}", duree(total));
                }
                (nom, d)
            }
        };
        let mots = column::with_capacity(2).push(text::title4(nom)).push(discret_gauche(details)).spacing(e.space_xxs).width(Length::Fill);
        row::with_capacity(2).push(self.vignette()).push(mots).spacing(e.space_s).align_y(Alignment::Center).into()
    }

    fn vignette(&self) -> Element<'_, Message> {
        let premiere = self.vignettes.iter().min_by_key(|v| v.0);
        let dedans: Element<'_, Message> = match premiere {
            Some((_, v)) => image(v.clone()).content_fit(ContentFit::Cover).border_radius([12.; 4]).width(Length::Fixed(112.)).height(Length::Fixed(72.)).into(),
            None => icon::from_name(symbole(self.fichiers.first().map_or(Genre::Autre, |f| f.genre))).size(32).icon().into(),
        };
        container(dedans)
            .center_x(Length::Fixed(112.))
            .center_y(Length::Fixed(72.))
            .class(Container::custom(|t| {
                let c = t.cosmic();
                let accent: Color = c.accent_color().into();
                container::Style {
                    background: Some(Background::Color(Color { a: 0.12, ..accent })),
                    icon_color: Some(c.accent_text_color().into()),
                    border: Border { radius: 12.0.into(), ..Border::default() },
                    ..container::Style::default()
                }
            }))
            .into()
    }

    fn vue_choix(&self) -> Element<'_, Message> {
        let e = theme::spacing();
        let mut c = column::with_capacity(6).push(self.entete()).spacing(e.space_s).width(Length::Fill);
        match &self.propositions {
            Err(raison) => {
                c = c.push(widget::Space::new().height(Length::Fixed(8.))).push(carte(
                    row::with_capacity(2)
                        .push(icon::from_name("dialog-information-symbolic").size(20).icon())
                        .push(text::body(raison).width(Length::Fill))
                        .spacing(e.space_s)
                        .align_y(Alignment::Center),
                ));
            }
            Ok(l) => {
                if let Some((premiere, suite)) = l.split_first() {
                    c = c.push(choix(premiere, true));
                    for paire in suite.chunks(2) {
                        let mut r = row::with_capacity(2).spacing(e.space_xs);
                        for p in paire {
                            r = r.push(choix(p, false));
                        }
                        if paire.len() == 1 {
                            r = r.push(widget::Space::new().width(Length::Fill));
                        }
                        c = c.push(r);
                    }
                }
                if self.connus && self.fichiers.iter().all(|f| f.genre == Genre::Image) {
                    c = c.push(
                        row::with_capacity(3)
                            .push(icon::from_name("changes-prevent-symbolic").size(16).icon())
                            .push(text::body("Enlever le lieu et les infos cachées").width(Length::Fill))
                            .push(widget::toggler(self.sans_infos).on_toggle(Message::Infos))
                            .spacing(e.space_xs)
                            .padding([4, 4])
                            .align_y(Alignment::Center),
                    );
                }
            }
        }
        widget::scrollable(container(c).padding([e.space_xxs, 0, e.space_s, 0])).height(Length::Fill).into()
    }

    fn vue_taille(&self) -> Element<'_, Message> {
        let e = theme::spacing();
        let saisie = widget::text_input("50", &self.saisie)
            .id(SAISIE.clone())
            .on_input(Message::Saisie)
            .on_submit(|_| Message::Entree)
            .size(24)
            .width(Length::Fixed(132.));
        let ligne = row::with_capacity(3).push(text::title4("Moins de")).push(saisie).push(text::title4("Mo")).spacing(e.space_xs).align_y(Alignment::Center);
        let puces = ["10", "15", "50", "100"].into_iter().map(|t| {
            button::custom(text::body(format!("{t} Mo")))
                .padding([6, 14])
                .class(if self.saisie == t { theme::Button::Suggested } else { theme::Button::Standard })
                .on_press(Message::Saisie(t.into()))
                .into()
        });
        let puces = row::with_children(puces.collect::<Vec<_>>()).spacing(e.space_xxs);
        // ce que cette taille donnerait, avant de lancer
        let avis = match (self.max_saisi(), self.fichiers.as_slice()) {
            (None, _) => "Écris un nombre, ou choisis-en un.".to_owned(),
            (Some(m), [f]) if f.octets <= m => format!("La vidéo fait déjà {}.", taille(f.octets)),
            (Some(m), [f]) => match reglages::plan(f, m, f.duree) {
                None => format!("Trop peu pour {} de vidéo.", duree(f.duree)),
                Some(p) if p.laid => format!("L'image serait floue. Pour une belle image, il faudrait environ {}.", taille(reglages::taille_nette(f))),
                Some(p) => format!("Image nette, en {} × {}.", p.largeur, p.hauteur),
            },
            (Some(_), l) => format!("Chacune des {} vidéos fera moins que cela.", l.len()),
        };
        column::with_capacity(5)
            .push(self.entete())
            .push(widget::Space::new().height(Length::Fixed(16.)))
            .push(ligne)
            .push(puces)
            .push(text::body(avis).align_x(Alignment::Center))
            .spacing(e.space_s)
            .align_x(Alignment::Center)
            .width(Length::Fill)
            .into()
    }

    fn vue_avis(&self, max: u64, pour: Pour) -> Element<'_, Message> {
        let e = theme::spacing();
        let entier = self.videos().all(|f| moteur::deja_bon(f, max) || reglages::plan(f, max, f.duree).is_some());
        let (titre, phrase) = match self.fichiers.as_slice() {
            [f] if entier => (
                "Trop longue pour rester nette",
                format!("{} dans {}, c'est peu : l'image serait floue. Pour tout garder avec une belle image, il faudrait environ {}.", duree(f.duree), taille(max), taille(reglages::taille_nette(f))),
            ),
            [f] => (
                "Trop longue pour cette taille",
                format!("{} ne tiennent pas dans {}. Pour tout garder avec une belle image, il faudrait environ {}.", duree(f.duree), taille(max), taille(reglages::taille_nette(f))),
            ),
            _ => ("Des vidéos sont trop longues", format!("En {}, l'image des plus longues serait floue.", taille(max))),
        };
        let mut c = column::with_capacity(6).push(self.entete()).spacing(e.space_s).width(Length::Fill).push(carte(
            row::with_capacity(2)
                .push(icon::from_name("dialog-information-symbolic").size(20).icon())
                .push(column::with_capacity(2).push(text::heading(titre)).push(text::body(phrase)).spacing(e.space_xxxs).width(Length::Fill))
                .spacing(e.space_s),
        ));
        let mut l = Vec::new();
        if let Some(d) = self.debut(max) {
            let titre = if d >= 60. {
                let m = (d / 60.) as u32;
                if m > 1 { format!("Garder les {m} premières minutes") } else { "Garder la première minute".into() }
            } else {
                format!("Garder les {d:.0} premières secondes")
            };
            let net = self.videos().next().and_then(|f| reglages::plan(f, max, d.min(f.duree)));
            l.push(Proposition {
                choix: Choix::Limite(max, pour, Some(d)),
                icone: "edit-cut-symbolic",
                titre,
                detail: net.map_or_else(String::new, |p| format!("Image nette, en {} × {}", p.largeur, p.hauteur)),
                possible: true,
            });
        }
        if entier {
            let petit = self.videos().next().and_then(|f| reglages::plan(f, max, f.duree));
            l.push(Proposition {
                choix: Choix::Limite(max, pour, Some(f64::INFINITY)),
                icone: "video-x-generic-symbolic",
                titre: "Tout garder, en petit".into(),
                detail: petit.map_or_else(String::new, |p| format!("{} × {}, un peu flou en plein écran", p.largeur, p.hauteur)),
                possible: true,
            });
        }
        l.push(Proposition { choix: Choix::Limite(0, Pour::Libre, None), icone: "disk-usage-analyzer-symbolic", titre: "Choisir une autre taille".into(), detail: "C'est toi qui dis combien".into(), possible: true });
        for (i, p) in l.into_iter().enumerate() {
            c = c.push(choix_de(p, i == 0));
        }
        widget::scrollable(container(c).padding([e.space_xxs, 0, e.space_xs, 0])).height(Length::Fill).into()
    }

    fn vue_travail(&self, s: &Suivi) -> Element<'_, Message> {
        let arret = self.stop.load(Ordering::Relaxed);
        let pourcent = s.part.map(|p| format!("{:.0} %", (p * 100.).min(99.)));
        let cercle: Element<'_, Message> = match s.part {
            Some(p) => widget::determinate_circular(p.clamp(0., 1.)).size(132.).bar_height(8.).into(),
            None => widget::indeterminate_circular().size(132.).bar_height(8.).into(),
        };
        let dedans = container(text::title3(pourcent.unwrap_or_default())).center(Length::Fixed(132.));
        let anneau = cosmic::iced::widget::stack([cercle, dedans.into()]);
        let quoi = if s.nombre > 1 { format!("Fichier {} sur {}", s.numero.max(1), s.nombre) } else { "Je prépare ton fichier".into() };
        let reste = if arret {
            "J'arrête, et j'enlève ce qui était commencé.".to_owned()
        } else if self.echap.is_some_and(|e| e.elapsed() < Duration::from_secs(4)) {
            "Appuie encore sur Échap pour arrêter.".into()
        } else {
            s.reste.map_or_else(|| "Un instant…".into(), encore)
        };
        let nom = if s.nom.is_empty() { self.fichiers.first().map_or("", |f| f.nom.as_str()) } else { &s.nom };
        milieu(vec![
            anneau.into(),
            text::title4(quoi).into(),
            text::body(reste).align_x(Alignment::Center).into(),
            discret(court(nom, 48)),
            discret("Tu peux continuer à utiliser ton PC."),
        ])
    }

    fn vue_fini(&self, b: &Bilan) -> Element<'_, Message> {
        let e = theme::spacing();
        let tailles = row::with_capacity(3)
            .push(text::title3(taille(b.avant)).class(theme::Text::Custom(|t| style_texte(t, 0.72))))
            .push(icon::from_name("go-next-symbolic").size(20).icon())
            .push(text::title2(taille(b.apres)).class(theme::Text::Accent))
            .spacing(e.space_xs)
            .align_y(Alignment::Center);
        let nom = match b.sorties.as_slice() {
            [s] => court(&s.file_name().unwrap_or_default().to_string_lossy(), 48),
            l => format!("{} fichiers", l.len()),
        };
        let ou = if b.ailleurs {
            "Rangé dans Téléchargements : le dossier d'origine n'accepte pas de nouveaux fichiers.".to_owned()
        } else {
            "Rangé à côté de l'original, qui n'a pas changé.".into()
        };
        let mut l: Vec<Element<'_, Message>> = vec![rond("object-select-symbolic", Teinte::Reussite), text::title3("C'est prêt").into(), tailles.into(), text::body(nom).align_x(Alignment::Center).into(), discret(ou)];
        if b.intacts > 0 {
            l.push(discret(if b.intacts == 1 { "1 fichier était déjà assez léger.".into() } else { format!("{} fichiers étaient déjà assez légers.", b.intacts) }));
        }
        for (nom, raison) in b.rates.iter().take(2) {
            l.push(text::body(format!("« {} » : {raison}", court(nom, 30))).align_x(Alignment::Center).into());
        }
        match self.copie {
            Some(true) => l.push(text::body("Copié ! Fais Ctrl+V dans Discord, un e-mail ou un dossier.").class(theme::Text::Accent).align_x(Alignment::Center).into()),
            Some(false) => l.push(text::body("La copie n'a pas marché. Ouvre le dossier, et glisse le fichier.").align_x(Alignment::Center).into()),
            None => {}
        }
        milieu(l)
    }
}

/// « Encore 2 min environ »
fn encore(d: Duration) -> String {
    match d.as_secs() {
        0..=7 => "Encore quelques secondes".into(),
        s @ 8..=55 => format!("Encore {} s environ", s.div_ceil(5) * 5),
        s @ 56..=3599 => format!("Encore {} min environ", s.div_ceil(60)),
        s => format!("Encore {} environ", duree(s as f64)),
    }
}

/// Un nom trop long garde son début et sa fin.
fn court(nom: &str, max: usize) -> String {
    let c: Vec<char> = nom.chars().collect();
    if c.len() <= max {
        return nom.to_owned();
    }
    let fin = max / 3;
    let (a, b): (String, String) = (c[..max - fin - 1].iter().collect(), c[c.len() - fin..].iter().collect());
    format!("{}…{}", a.trim_end(), b.trim_start())
}

fn symbole(g: Genre) -> &'static str {
    match g {
        Genre::Video => "video-x-generic-symbolic",
        Genre::Image => "image-x-generic-symbolic",
        Genre::Son => "audio-x-generic-symbolic",
        Genre::Bureau | Genre::Pdf => "x-office-document-symbolic",
        Genre::Autre => "text-x-generic-symbolic",
    }
}

fn choix(p: &Proposition, principale: bool) -> Element<'static, Message> {
    choix_de(p.clone(), principale)
}

/// Une carte à cliquer : un dessin, ce qu'on obtient, et le détail qui aide à choisir.
fn choix_de(p: Proposition, principale: bool) -> Element<'static, Message> {
    let e = theme::spacing();
    let mots = column::with_capacity(2)
        .push(if principale { text::title4(p.titre.clone()) } else { text::heading(p.titre.clone()) })
        .push(discret_gauche(p.detail))
        .spacing(2)
        .width(Length::Fill);
    let dedans = row::with_capacity(2)
        .push(pastille(p.icone, principale))
        .push(mots)
        .spacing(e.space_xs)
        .align_y(Alignment::Center);
    let message = match &p.choix {
        // « tout garder » : on a déjà prévenu
        Choix::Limite(m, pour, Some(d)) if d.is_infinite() => Message::Lancer(Choix::Limite(*m, *pour, Some(f64::MAX))),
        c @ Choix::Limite(_, _, Some(_)) => Message::Lancer(c.clone()),
        c => Message::Choisir(c.clone()),
    };
    button::custom(container(dedans).center_y(Length::Fill))
        .padding([0, 14])
        .width(Length::Fill)
        .height(Length::Fixed(if principale { 76. } else { 68. }))
        .class(verre(principale))
        .name(p.titre)
        .on_press_maybe(p.possible.then_some(message))
        .into()
}

/// Du verre bleu : plus clair sous la souris, cerclé quand le clavier est dessus.
fn verre(principale: bool) -> theme::Button {
    let style = move |t: &cosmic::Theme, force: f32, focus: bool, eteint: bool| {
        let c = t.cosmic();
        let accent: Color = c.accent_color().into();
        let texte: Color = t.current_container().component.on.into();
        let mut s = button::Style::new();
        s.background = Some(Background::Color(Color { a: if principale { 0.20 } else { 0.08 } + force, ..accent }));
        s.border_radius = 14.0.into();
        s.border_width = 1.;
        s.border_color = Color { a: if principale { 0.65 } else { 0.18 }, ..accent };
        s.outline_width = if focus { 2. } else { 0. };
        s.outline_color = accent;
        s.text_color = Some(Color { a: if eteint { 0.55 } else { 1. }, ..texte });
        s.icon_color = Some(c.accent_text_color().into());
        s
    };
    theme::Button::Custom {
        active: Box::new(move |f, t| style(t, 0., f, false)),
        disabled: Box::new(move |t| style(t, -0.03, false, true)),
        hovered: Box::new(move |f, t| style(t, 0.08, f, false)),
        pressed: Box::new(move |f, t| style(t, 0.14, f, false)),
    }
}

fn pastille<'a>(nom: &'static str, principale: bool) -> Element<'a, Message> {
    let cote = if principale { 44. } else { 36. };
    container(icon::from_name(nom).size(if principale { 22 } else { 18 }).icon())
        .center(Length::Fixed(cote))
        .class(Container::custom(move |t| {
            let c = t.cosmic();
            let accent: Color = c.accent_color().into();
            container::Style {
                background: Some(Background::Color(if principale { accent } else { Color { a: 0.16, ..accent } })),
                icon_color: Some(if principale { c.on_accent_color().into() } else { c.accent_text_color().into() }),
                border: Border { radius: (cote / 2.).into(), ..Border::default() },
                ..container::Style::default()
            }
        }))
        .into()
}

fn carte<'a>(contenu: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(contenu).padding(theme::spacing().space_s).width(Length::Fill).class(Container::List).into()
}

fn milieu(l: Vec<Element<'_, Message>>) -> Element<'_, Message> {
    let c = column::with_children(l).spacing(theme::spacing().space_xs).align_x(Alignment::Center).max_width(440.);
    container(c).center(Length::Fill).into()
}

#[derive(Clone, Copy)]
enum Teinte {
    Reussite,
    Attention,
}

/// Un dessin dans un rond de verre teinté.
fn rond<'a>(nom: &'static str, teinte: Teinte) -> Element<'a, Message> {
    container(icon::from_name(nom).size(36).icon())
        .center(Length::Fixed(76.))
        .class(Container::custom(move |t| {
            let c = t.cosmic();
            let (fond, trait_): (Color, Color) = match teinte {
                Teinte::Reussite => (c.success_color().into(), c.success_text_color().into()),
                Teinte::Attention => (c.warning_color().into(), c.warning_text_color().into()),
            };
            container::Style {
                background: Some(Background::Color(Color { a: 0.18, ..fond })),
                icon_color: Some(trait_),
                border: Border { radius: 38.0.into(), ..Border::default() },
                ..container::Style::default()
            }
        }))
        .into()
}

fn style_texte(t: &cosmic::Theme, a: f32) -> cosmic::iced::core::widget::text::Style {
    let c: Color = t.current_container().component.on.into();
    cosmic::iced::core::widget::text::Style { color: Some(Color { a, ..c }), ..Default::default() }
}

fn discret_gauche<'a>(t: impl Into<std::borrow::Cow<'a, str>> + 'a) -> Element<'a, Message> {
    text::caption(t).class(theme::Text::Custom(|t| style_texte(t, 0.76))).into()
}

fn discret<'a>(t: impl Into<std::borrow::Cow<'a, str>> + 'a) -> Element<'a, Message> {
    text::caption(t).align_x(Alignment::Center).class(theme::Text::Custom(|t| style_texte(t, 0.76))).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noms_courts_et_temps() {
        assert_eq!(court("court.mp4", 20), "court.mp4");
        let c = court(&format!("{}.mp4", "é".repeat(80)), 30);
        assert!(c.chars().count() <= 30 && c.ends_with(".mp4") && c.contains('…'));
        assert_eq!([3, 12, 61, 4000].map(|s| encore(Duration::from_secs(s))), ["Encore quelques secondes", "Encore 15 s environ", "Encore 2 min environ", "Encore 1 h 06 min environ"]);
    }
}
