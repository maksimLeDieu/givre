//! La fenêtre : chercher, choisir, copier, et dire ce qui s'est passé.

use crate::moteur::{self, Bilan, Dossier, Personne, Suivi, nombre, taille};
use crate::quitter::quitter;
use cosmic::app::{Core, Settings, Task};
use cosmic::iced::core::{Border, layout::Limits};
use cosmic::iced::{Alignment, Background, Color, Event, Length, Size, Subscription, event, window};
use cosmic::theme::{self, Container};
use cosmic::widget::{self, button, column, container, icon, row, text};
use cosmic::{Application, ApplicationExt, Element};
use futures::StreamExt;
use futures::channel::mpsc;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const TITRE: &str = "Importer depuis Windows";
/// Cadence d'envoi à la fenêtre : lisible, et léger à dessiner.
const CADENCE: Duration = Duration::from_millis(80);

pub fn ouvre(ajoutes: Vec<PathBuf>) -> cosmic::iced::Result {
    let reglages = Settings::default()
        .size(Size::new(620., 700.))
        .size_limits(Limits::NONE.min_width(380.).min_height(420.))
        // La fermeture passe par nous : jamais au milieu d'un fichier.
        .exit_on_close(false);
    cosmic::app::run::<Fenetre>(reglages, ajoutes)
}

/// Ce qu'une recherche a trouvé.
#[derive(Clone, Debug)]
pub struct Trouvaille {
    personnes: Vec<Personne>,
    /// Pourquoi un disque de Windows n'a pas pu être lu.
    ferme: Option<&'static str>,
}

const BITLOCKER: &str = "Le disque de Windows est protégé par BitLocker. Ouvre-le d'abord dans « Disques » avec ta clé de récupération : 48 chiffres, que Microsoft garde sur aka.ms/myrecoverykey. Puis réessaie.";
const EN_VEILLE: &str = "J'ai trouvé un disque Windows, mais il ne s'ouvre pas. Dans Windows, choisis Arrêter en gardant la touche Maj enfoncée, puis réessaie ici.";
const RIEN: &str = "Branche le disque ou la clé USB qui contient tes fichiers, puis réessaie. Tu peux aussi me montrer le dossier.";

/// Travail long : jamais sur le fil de la fenêtre.
fn cherche(ajoutes: &[PathBuf]) -> Trouvaille {
    let mut ferme = None;
    for d in moteur::disques() {
        if d.protege {
            ferme = Some(BITLOCKER);
        } else if !d.monte && !moteur::ouvre(&d) {
            ferme = ferme.or(Some(EN_VEILLE));
        }
    }
    let mut personnes = moteur::personnes(ajoutes);
    for p in &mut personnes {
        p.dossiers.iter_mut().for_each(Dossier::mesure);
        p.dossiers.retain(|d| d.fichiers + d.en_ligne > 0);
    }
    personnes.retain(|p| !p.dossiers.is_empty());
    Trouvaille { personnes, ferme }
}

enum Etape {
    Cherche,
    Rien(&'static str),
    Choix,
    Copie(Suivi),
    Fini(Bilan, Option<String>),
}

#[derive(Clone, Debug)]
pub enum Message {
    Chercher,
    Trouve(Arc<Trouvaille>),
    Choisir(usize, usize, bool),
    Ailleurs,
    Montre(Option<PathBuf>),
    Copier,
    Suivi(Suivi),
    Fini(Bilan, Option<String>),
    Arreter,
    Ouvrir,
    Fermer,
}

struct Fenetre {
    core: Core,
    ajoutes: Vec<PathBuf>,
    etape: Etape,
    personnes: Vec<Personne>,
    /// Les dossiers cochés, dans l'ordre de `personnes`.
    choix: Vec<Vec<bool>>,
    stop: Arc<AtomicBool>,
}

impl Application for Fenetre {
    type Executor = cosmic::executor::Default;
    type Flags = Vec<PathBuf>;
    type Message = Message;
    const APP_ID: &'static str = "org.givre.Importe";

    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn init(core: Core, ajoutes: Vec<PathBuf>) -> (Self, Task<Message>) {
        let mut f = Self {
            core,
            ajoutes,
            etape: Etape::Cherche,
            personnes: Vec::new(),
            choix: Vec::new(),
            stop: Arc::default(),
        };
        let titre = match f.core.main_window_id() {
            Some(id) => f.set_window_title(TITRE.into(), id),
            None => Task::none(),
        };
        let recherche = f.update(Message::Chercher);
        (f, Task::batch([titre, recherche]))
    }

    fn on_app_exit(&mut self) -> Option<Message> {
        Some(Message::Fermer)
    }

    fn subscription(&self) -> Subscription<Message> {
        event::listen_with(|e, _, _| {
            matches!(e, Event::Window(window::Event::CloseRequested)).then_some(Message::Fermer)
        })
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Chercher => {
                self.etape = Etape::Cherche;
                let ajoutes = self.ajoutes.clone();
                return cosmic::task::future(async move {
                    let r = tokio::task::spawn_blocking(move || cherche(&ajoutes)).await;
                    Message::Trouve(Arc::new(r.unwrap_or(Trouvaille {
                        personnes: Vec::new(),
                        ferme: None,
                    })))
                });
            }
            Message::Trouve(t) => {
                self.personnes.clone_from(&t.personnes);
                self.choix = t
                    .personnes
                    .iter()
                    .map(|p| p.dossiers.iter().map(|d| d.fichiers > 0).collect())
                    .collect();
                self.etape = if t.personnes.is_empty() {
                    Etape::Rien(t.ferme.unwrap_or(RIEN))
                } else {
                    Etape::Choix
                };
            }
            Message::Choisir(p, d, oui) => {
                if let Some(c) = self.choix.get_mut(p).and_then(|c| c.get_mut(d)) {
                    *c = oui;
                }
            }
            Message::Ailleurs => {
                return cosmic::task::future(async {
                    let choisi = cosmic::dialog::file_chooser::open::Dialog::new()
                        .title("Où sont tes fichiers Windows ?")
                        .accept_label("Choisir")
                        .open_folder()
                        .await;
                    Message::Montre(choisi.ok().and_then(|r| r.url().to_file_path().ok()))
                });
            }
            Message::Montre(dossier) => {
                if let Some(d) = dossier {
                    self.ajoutes.insert(0, d);
                    return self.update(Message::Chercher);
                }
            }
            Message::Copier => return self.copier(),
            Message::Suivi(s) => {
                if let Etape::Copie(avant) = &mut self.etape {
                    *avant = s;
                }
            }
            Message::Fini(bilan, raison) => self.etape = Etape::Fini(bilan, raison),
            Message::Arreter => self.stop.store(true, Ordering::Relaxed),
            Message::Ouvrir => {
                let chez = std::env::var_os("HOME").unwrap_or_else(|| "/".into());
                let _ = std::process::Command::new("xdg-open").arg(chez).spawn();
                quitter(0)
            }
            Message::Fermer => {
                if matches!(self.etape, Etape::Copie(_)) {
                    // Le fichier en cours s'arrête proprement, et la fenêtre dit où on en est.
                    self.stop.store(true, Ordering::Relaxed);
                } else {
                    quitter(0)
                }
            }
        }
        Task::none()
    }

    fn view(&self) -> Element<'_, Message> {
        let e = theme::spacing();
        let corps = match &self.etape {
            Etape::Cherche => centre(
                widget::indeterminate_circular().size(48.).into(),
                "Je cherche tes fichiers Windows…",
                vec!["Je regarde sans rien modifier.".into()],
                None,
            ),
            Etape::Rien(raison) => centre(
                rond("folder-symbolic", Teinte::Accent),
                "Je n'ai pas trouvé de fichiers Windows",
                vec![(*raison).into()],
                None,
            ),
            Etape::Choix => self.vue_choix(),
            Etape::Copie(s) => {
                let part = if s.total == 0 { 0. } else { s.fait as f32 / s.total as f32 };
                let fichier = if s.fichier.is_empty() {
                    "Préparation…".to_owned()
                } else {
                    format!("{} : {}", s.dossier, court(&s.fichier))
                };
                let barre = column::with_capacity(2)
                    .push(widget::determinate_linear(part.clamp(0., 1.)).width(Length::Fill))
                    .push(discret(fichier))
                    .spacing(e.space_xs)
                    .align_x(Alignment::Center)
                    .width(Length::Fill);
                centre(
                    rond("folder-download-symbolic", Teinte::Accent),
                    "Copie en cours",
                    vec![
                        format!("{} sur {}", taille(s.fait), taille(s.total)),
                        "Tu peux continuer à utiliser ton PC.".into(),
                    ],
                    Some(barre.into()),
                )
            }
            Etape::Fini(bilan, raison) => {
                let mut lignes: Vec<String> = raison.iter().cloned().collect();
                if raison.is_none() || bilan.copies > 0 {
                    lignes.extend(bilan.phrases());
                }
                match raison {
                    None => centre(rond("object-select-symbolic", Teinte::Reussite), "C'est copié", lignes, None),
                    Some(_) => centre(rond("dialog-warning-symbolic", Teinte::Attention), "La copie n'est pas finie", lignes, None),
                }
            }
        };
        container(corps)
            .center_x(Length::Fill)
            .height(Length::Fill)
            .padding([0, e.space_s])
            .into()
    }

    fn footer(&self) -> Option<Element<'_, Message>> {
        let ailleurs = || button::text("Choisir un dossier…").on_press(Message::Ailleurs);
        let (gauche, droite) = match &self.etape {
            Etape::Cherche => return None,
            Etape::Rien(_) => (
                ailleurs(),
                button::suggested("Réessayer").on_press(Message::Chercher),
            ),
            Etape::Choix => {
                let l = self.choisis();
                let poids: u64 = l.iter().map(|d| d.octets).sum();
                let nom = if l.is_empty() {
                    "Copier".to_owned()
                } else {
                    format!("Copier ({})", taille(poids))
                };
                (
                    ailleurs(),
                    button::suggested(nom).on_press_maybe((!l.is_empty()).then_some(Message::Copier)),
                )
            }
            Etape::Copie(_) => {
                let arret = self.stop.load(Ordering::Relaxed);
                let b = button::standard(if arret { "Arrêt…" } else { "Arrêter" })
                    .on_press_maybe((!arret).then_some(Message::Arreter));
                return Some(container(b).center_x(Length::Fill).into());
            }
            Etape::Fini(_, raison) => (
                button::text("Fermer").on_press(Message::Fermer),
                if raison.is_none() {
                    button::suggested("Ouvrir mes fichiers").on_press(Message::Ouvrir)
                } else {
                    button::suggested("Reprendre").on_press(Message::Chercher)
                },
            ),
        };
        // the words on the left and the button on the right end where the list does
        let barre = row::with_capacity(3)
            .push(gauche)
            .push(widget::space::horizontal())
            .push(droite)
            .align_y(Alignment::Center);
        let barre = container(barre).max_width(572.).padding([0, 16, 0, 0]);
        Some(container(barre).center_x(Length::Fill).into())
    }
}

impl Fenetre {
    fn choisis(&self) -> Vec<&Dossier> {
        let coches = self.choix.iter().flatten();
        self.personnes
            .iter()
            .flat_map(|p| &p.dossiers)
            .zip(coches)
            .filter_map(|(d, oui)| oui.then_some(d))
            .collect()
    }

    fn copier(&mut self) -> Task<Message> {
        let mut dossiers: Vec<_> = self.choisis().into_iter().cloned().collect();
        self.etape = Etape::Copie(Suivi {
            total: dossiers.iter().map(|d| d.octets).sum(),
            ..Suivi::default()
        });
        self.stop = Arc::default();
        let stop = Arc::clone(&self.stop);
        let (tx, rx) = mpsc::unbounded();
        std::thread::spawn(move || {
            let mut dernier: Option<Instant> = None;
            let (bilan, raison) = moteur::copie(&mut dossiers, &stop, &mut |s| {
                if dernier.is_none_or(|d| d.elapsed() >= CADENCE) {
                    dernier = Some(Instant::now());
                    let _ = tx.unbounded_send(Message::Suivi(s));
                }
            });
            let _ = tx.unbounded_send(Message::Fini(bilan, raison));
        });
        cosmic::task::stream(rx.map(cosmic::Action::from))
    }

    fn vue_choix(&self) -> Element<'_, Message> {
        let e = theme::spacing();
        let mut c = column::with_capacity(4 + self.personnes.len())
            .push(
                column::with_capacity(2)
                    .push(text::title2("Tes fichiers Windows"))
                    .push(
                        text::body("Givre les copie ici. Rien n'est déplacé ni modifié côté Windows.")
                            .align_x(Alignment::Center),
                    )
                    .spacing(e.space_xxs)
                    .align_x(Alignment::Center)
                    .width(Length::Fill),
            )
            .spacing(e.space_m)
            .max_width(560.);
        for (i, (p, coches)) in self.personnes.iter().zip(&self.choix).enumerate() {
            let mut liste = widget::settings::section();
            if self.personnes.len() > 1 {
                liste = liste.title(&p.nom);
            }
            for (j, (d, &oui)) in p.dossiers.iter().zip(coches).enumerate() {
                let choisir = move |oui| Message::Choisir(i, j, oui);
                liste = liste.add(
                    widget::settings::item::builder(d.nom)
                        .description(detail(d))
                        .icon(icon::from_name(d.icone).size(32).icon())
                        .toggler_maybe(oui, (d.fichiers > 0).then_some(choisir)),
                );
            }
            c = c.push(liste);
        }
        if self.personnes.iter().flat_map(|p| &p.dossiers).any(|d| d.en_ligne > 0) {
            c = c.push(discret("Les fichiers « seulement en ligne » (OneDrive, iCloud) ne sont pas sur ton disque. Télécharge-les dans Windows avant, ou retrouve-les sur leur site."));
        }
        widget::scrollable(
            container(c)
                .center_x(Length::Fill)
                .padding([e.space_xs, e.space_s, e.space_m, e.space_s]),
        )
        .height(Length::Fill)
        .into()
    }
}

fn detail(d: &Dossier) -> String {
    if !d.favoris.is_empty() {
        let mut noms: Vec<_> = d.favoris.iter().map(|(n, _)| *n).collect();
        noms.dedup();
        return format!("Les pages gardées dans {}", noms.join(", "));
    }
    let ligne = format!("{} seulement en ligne", nombre(d.en_ligne, "fichier"));
    if d.fichiers == 0 {
        return ligne;
    }
    let mut t = format!("{}, {}", nombre(d.fichiers, "fichier"), taille(d.octets));
    if d.id == "minecraft" {
        t = format!("Mondes, captures et packs : {t}");
    }
    if d.en_ligne > 0 {
        t = format!("{t}. {ligne}");
    }
    t
}

/// Un nom trop long garde son début et sa fin.
fn court(nom: &str) -> String {
    let c: Vec<char> = nom.chars().collect();
    if c.len() <= 44 {
        return nom.to_owned();
    }
    let (debut, fin): (String, String) = (c[..28].iter().collect(), c[c.len() - 14..].iter().collect());
    format!("{debut}…{fin}")
}

fn centre<'a>(
    marque: Element<'a, Message>,
    titre: &'a str,
    lignes: Vec<String>,
    suite: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    let e = theme::spacing();
    let mut c = column::with_capacity(4 + lignes.len())
        .push(marque)
        .push(text::title3(titre).align_x(Alignment::Center))
        .spacing(e.space_xs)
        .align_x(Alignment::Center)
        .max_width(440.);
    for l in lignes {
        c = c.push(text::body(l).align_x(Alignment::Center));
    }
    c = c.push_maybe(suite.map(|s| container(s).padding([e.space_s, 0, 0, 0])));
    container(c).center(Length::Fill).into()
}

#[derive(Clone, Copy)]
enum Teinte {
    Accent,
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
                Teinte::Accent => (c.accent_color().into(), c.accent_text_color().into()),
                Teinte::Reussite => (c.success_color().into(), c.success_text_color().into()),
                Teinte::Attention => (c.warning_color().into(), c.warning_text_color().into()),
            };
            container::Style {
                background: Some(Background::Color(Color { a: 0.18, ..fond })),
                icon_color: Some(trait_),
                border: Border {
                    radius: 38.0.into(),
                    ..Border::default()
                },
                ..container::Style::default()
            }
        }))
        .into()
}

fn discret<'a>(t: impl Into<std::borrow::Cow<'a, str>> + 'a) -> Element<'a, Message> {
    text::caption(t)
        .align_x(Alignment::Center)
        .class(theme::Text::Custom(|t| {
            let c: Color = t.current_container().component.on.into();
            cosmic::iced::core::widget::text::Style {
                color: Some(Color { a: 0.72, ..c }),
                ..Default::default()
            }
        }))
        .into()
}
