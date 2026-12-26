//! givre-code : demande un code de 4 à 12 chiffres, ou montre une clé à garder.
//!
//! Le code tapé sort sur la sortie standard. Codes de retour : 0 validé, 1 annulé,
//! 2 mauvaise utilisation, 3 « Code oublié ? ».

use cosmic::app::{Core, Settings, Task};
use cosmic::iced::core::{Border, layout::Limits};
use cosmic::iced::keyboard::{self, Key, key};
use cosmic::iced::{Alignment, Background, Color, Event, Length, Size, Subscription, event, window};
use cosmic::theme::{self, Container};
use cosmic::widget::{self, button, column, container, icon, row, text};
use cosmic::{Application, ApplicationExt, Element};
use std::io::{Read, Write};
use std::process::ExitCode;

#[path = "../quitter.rs"]
mod quitter;
use quitter::quitter;

const MINIMUM: usize = 4;
const MAXIMUM: usize = 12;

const AIDE: &str = "givre-code : demande un code de 4 à 12 chiffres.

  givre-code --titre T --texte T [--erreur T] [--nouveau] [--oublie]
  givre-code --info --titre T --texte T [--cle K]

  --nouveau   demande le code deux fois
  --oublie    montre « Code oublié ? » (code de retour 3)
  --info      montre un message, et une clé à copier si elle est donnée
  --cle -     lit la clé sur l'entrée standard, invisible pour les autres programmes";

#[derive(Clone, Debug, Default, PartialEq)]
struct Demande {
    titre: String,
    texte: String,
    erreur: Option<String>,
    nouveau: bool,
    oublie: bool,
    info: bool,
    cle: Option<String>,
}

fn analyser(arguments: impl IntoIterator<Item = String>) -> Result<Demande, String> {
    let mut d = Demande::default();
    let mut arguments = arguments.into_iter();
    while let Some(a) = arguments.next() {
        let mut valeur = || arguments.next().ok_or(format!("Il manque une valeur après {a}"));
        match a.as_str() {
            "--titre" => d.titre = valeur()?,
            "--texte" => d.texte = valeur()?,
            "--erreur" => d.erreur = Some(valeur()?).filter(|e| !e.is_empty()),
            "--cle" => d.cle = Some(valeur()?).filter(|c| !c.is_empty()),
            "--nouveau" => d.nouveau = true,
            "--oublie" => d.oublie = true,
            "--info" => d.info = true,
            _ => return Err(format!("Option inconnue : {a}")),
        }
    }
    if d.titre.is_empty() {
        d.titre = if d.info { "Givre" } else { "Entre ton code" }.into();
    }
    Ok(d)
}

fn main() -> ExitCode {
    let mut demande = match analyser(std::env::args().skip(1)) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("{e}\n\n{AIDE}");
            return ExitCode::from(2);
        }
    };
    if demande.cle.as_deref() == Some("-") {
        let mut cle = String::new();
        let _ = std::io::stdin().read_to_string(&mut cle);
        demande.cle = Some(cle.trim().to_owned()).filter(|c| !c.is_empty());
    }
    // Une ligne tient environ 40 caractères, 50 dans la fenêtre d'information.
    let lignes = |largeur: usize| demande.texte.chars().count().div_ceil(largeur).clamp(2, 12);
    let taille = if demande.info {
        Size::new(484., 300. + 20. * lignes(50) as f32)
    } else {
        Size::new(380., 560. + 20. * lignes(40) as f32)
    };
    // Le gestionnaire de fenêtres ouvre une fenêtre aux deux tiers de l'écran au plus, sauf si elle dit
    // qu'il lui en faut davantage : sans ce minimum, un écran de 800 lignes coupait le bas du clavier.
    let reglages = Settings::default()
        .size(taille)
        .size_limits(Limits::NONE.min_width(taille.width).min_height(taille.height))
        .resizable(None);
    let fermee = i32::from(!demande.info);
    if let Err(e) = cosmic::app::run::<Fenetre>(reglages, demande) {
        eprintln!("La fenêtre n'a pas pu s'ouvrir : {e}");
        return ExitCode::from(2);
    }
    // Fenêtre fermée sans valider.
    quitter(fermee)
}

/// La saisie, sans rien de graphique.
#[derive(Default)]
struct Saisie {
    code: String,
    /// Le premier des deux codes, avec `--nouveau`.
    premier: Option<String>,
    erreur: Option<String>,
}

impl Saisie {
    fn chiffre(&mut self, c: char) {
        if c.is_ascii_digit() && self.code.len() < MAXIMUM {
            self.erreur = None;
            self.code.push(c);
        }
    }

    fn efface(&mut self) {
        self.code.pop();
    }

    const fn complet(&self) -> bool {
        self.code.len() >= MINIMUM
    }

    /// Rend le code quand tout est bon.
    fn valide(&mut self, nouveau: bool) -> Option<String> {
        if !self.complet() {
            self.erreur = Some(format!("Il faut au moins {MINIMUM} chiffres."));
            return None;
        }
        let code = std::mem::take(&mut self.code);
        if !nouveau {
            return Some(code);
        }
        match self.premier.take() {
            None => self.premier = Some(code),
            Some(premier) if premier == code => return Some(code),
            Some(_) => self.erreur = Some("Les deux codes sont différents. Recommence.".into()),
        }
        None
    }
}

#[derive(Clone, Debug)]
enum Message {
    Chiffre(char),
    Efface,
    Valide,
    Annule,
    Oublie,
    Copie,
}

struct Fenetre {
    core: Core,
    demande: Demande,
    saisie: Saisie,
    copie: bool,
}

impl Application for Fenetre {
    type Executor = cosmic::executor::Default;
    type Flags = Demande;
    type Message = Message;
    const APP_ID: &'static str = "org.givre.Code";

    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn init(mut core: Core, demande: Demande) -> (Self, Task<Message>) {
        core.window.show_maximize = false;
        core.window.show_minimize = false;
        let saisie = Saisie {
            erreur: demande.erreur.clone(),
            ..Saisie::default()
        };
        let titre = demande.titre.clone();
        let mut f = Self {
            core,
            demande,
            saisie,
            copie: false,
        };
        let tache = match f.core.main_window_id() {
            Some(id) => f.set_window_title(titre, id),
            None => Task::none(),
        };
        (f, tache)
    }

    fn on_escape(&mut self) -> Task<Message> {
        self.update(Message::Annule)
    }

    fn subscription(&self) -> Subscription<Message> {
        event::listen_with(|e, statut, _| match e {
            Event::Window(window::Event::CloseRequested) => Some(Message::Annule),
            Event::Keyboard(keyboard::Event::KeyPressed {
                key,
                physical_key,
                text,
                ..
            }) => touche(&key, physical_key, text.as_deref(), statut),
            _ => None,
        })
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        if self.demande.info {
            match message {
                Message::Copie => return self.copier(),
                Message::Valide | Message::Annule => quitter(0),
                _ => return Task::none(),
            }
        }
        match message {
            Message::Chiffre(c) => self.saisie.chiffre(c),
            Message::Efface => self.saisie.efface(),
            Message::Valide => {
                if let Some(code) = self.saisie.valide(self.demande.nouveau) {
                    let mut sortie = std::io::stdout();
                    let ecrit = writeln!(sortie, "{code}").and_then(|()| sortie.flush());
                    quitter(i32::from(ecrit.is_err()));
                }
            }
            Message::Annule => quitter(1),
            Message::Oublie => quitter(3),
            Message::Copie => {}
        }
        Task::none()
    }

    fn view(&self) -> Element<'_, Message> {
        let contenu = if self.demande.info {
            self.vue_info()
        } else {
            self.vue_code()
        };
        container(contenu)
            .center_x(Length::Fill)
            .padding([0, 24, 24, 24])
            .into()
    }
}

/// Les chiffres se lisent à l'emplacement de la touche : en AZERTY, pas besoin de Maj.
fn touche(
    touche: &Key,
    physique: key::Physical,
    texte: Option<&str>,
    statut: event::Status,
) -> Option<Message> {
    use key::{Code, Named, Physical};
    match touche {
        // Un bouton choisi avec Tab répond lui-même à Entrée.
        Key::Named(Named::Enter) => {
            return (statut == event::Status::Ignored).then_some(Message::Valide);
        }
        Key::Named(Named::Backspace | Named::Delete) => return Some(Message::Efface),
        _ => {}
    }
    if let Some(c) = texte.and_then(|t| t.chars().next()).filter(char::is_ascii_digit) {
        return Some(Message::Chiffre(c));
    }
    let (Key::Character(_), Physical::Code(code)) = (touche, physique) else {
        return None;
    };
    Some(Message::Chiffre(match code {
        Code::Digit0 => '0',
        Code::Digit1 => '1',
        Code::Digit2 => '2',
        Code::Digit3 => '3',
        Code::Digit4 => '4',
        Code::Digit5 => '5',
        Code::Digit6 => '6',
        Code::Digit7 => '7',
        Code::Digit8 => '8',
        Code::Digit9 => '9',
        _ => return None,
    }))
}

impl Fenetre {
    /// `wl-copy` garde la clé après la fermeture de la fenêtre, le bureau non.
    fn copier(&mut self) -> Task<Message> {
        let Some(cle) = self.demande.cle.clone() else {
            return Task::none();
        };
        self.copie = true;
        // « sensitive » : ni Windows+V ni l'assistant ne gardent cette clé.
        let garde = std::process::Command::new("wl-copy")
            .arg("--sensitive")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .and_then(|mut e| {
                if let Some(mut entree) = e.stdin.take() {
                    entree.write_all(cle.as_bytes())?;
                }
                e.wait()
            });
        if garde.is_ok_and(|s| s.success()) {
            Task::none()
        } else {
            cosmic::iced::clipboard::write(cle)
        }
    }

    fn entete(&self) -> widget::Column<'_, Message, cosmic::Theme, cosmic::Renderer> {
        let cadenas = container(
            icon::from_name("system-lock-screen-symbolic")
                .size(28)
                .icon(),
        )
        .center(Length::Fixed(56.))
        .class(Container::custom(|t| {
            let accent: Color = t.cosmic().accent_color().into();
            container::Style {
                background: Some(Background::Color(Color { a: 0.18, ..accent })),
                icon_color: Some(t.cosmic().accent_text_color().into()),
                border: Border {
                    radius: 28.0.into(),
                    ..Border::default()
                },
                ..container::Style::default()
            }
        }));
        column::with_capacity(8)
            .push(cadenas)
            .push(text::title4(&self.demande.titre).align_x(Alignment::Center))
            .align_x(Alignment::Center)
            .spacing(theme::spacing().space_xs)
            .width(Length::Fill)
    }

    fn vue_code(&self) -> Element<'_, Message> {
        let e = theme::spacing();
        let phrase = match (&self.saisie.premier, self.demande.nouveau) {
            (Some(_), _) => "Tape le même code une deuxième fois.",
            (None, true) if self.demande.texte.is_empty() => "Choisis un code de 4 à 12 chiffres.",
            _ => &self.demande.texte,
        };
        let points: Vec<_> = (0..self.saisie.code.len().max(MINIMUM))
            .map(|i| point(i < self.saisie.code.len()))
            .collect();
        // Cette ligne garde sa hauteur : le clavier ne bouge pas quand une erreur arrive.
        let erreur = text::body(self.saisie.erreur.as_deref().unwrap_or_default())
            .class(theme::Text::Custom(|t| {
                cosmic::iced::core::widget::text::Style {
                    color: Some(t.cosmic().destructive_text_color().into()),
                    ..Default::default()
                }
            }))
            .align_x(Alignment::Center);

        let mut clavier = column::with_capacity(4).spacing(e.space_xxs);
        for ligne in ["123", "456", "789", "<0>"] {
            clavier = clavier.push(
                row::with_children(ligne.chars().map(|c| self.touche_ecran(c)).collect::<Vec<_>>())
                    .spacing(e.space_xxs),
            );
        }

        let mut bas = row::with_capacity(2).spacing(e.space_xs);
        if self.demande.oublie {
            bas = bas.push(button::text("Code oublié ?").on_press(Message::Oublie));
        }
        bas = bas.push(button::standard("Annuler").on_press(Message::Annule));

        self.entete()
            .push(text::body(phrase).align_x(Alignment::Center))
            .push(
                container(row::with_children(points).spacing(e.space_xxs))
                    .center_y(Length::Fixed(24.)),
            )
            .push(container(erreur).center_y(Length::Fixed(22.)))
            .push(clavier)
            .push(bas)
            .into()
    }

    fn touche_ecran(&self, c: char) -> Element<'_, Message> {
        let (dessin, nom, message, classe): (Element<'_, Message>, _, _, _) = match c {
            '<' => (
                icon::from_name("edit-clear-symbolic").size(20).icon().into(),
                "Effacer".to_owned(),
                (!self.saisie.code.is_empty()).then_some(Message::Efface),
                theme::Button::Text,
            ),
            '>' => (
                icon::from_name("object-select-symbolic").size(20).icon().into(),
                "Valider".to_owned(),
                self.saisie.complet().then_some(Message::Valide),
                theme::Button::Suggested,
            ),
            c => (
                text::title4(c.to_string()).into(),
                c.to_string(),
                Some(Message::Chiffre(c)),
                theme::Button::Standard,
            ),
        };
        button::custom(container(dessin).center(Length::Fill))
            .padding(0)
            .width(Length::Fixed(84.))
            .height(Length::Fixed(52.))
            .class(classe)
            .name(nom)
            .on_press_maybe(message)
            .into()
    }

    fn vue_info(&self) -> Element<'_, Message> {
        let e = theme::spacing();
        let mut c = self
            .entete()
            .push(text::body(&self.demande.texte).align_x(Alignment::Center));
        if let Some(cle) = &self.demande.cle {
            c = c.push(
                container(
                    row::with_capacity(2)
                        .push(text::monotext(cle).width(Length::Fill))
                        .push(
                            button::standard(if self.copie { "Copié" } else { "Copier" })
                                .on_press(Message::Copie),
                        )
                        .spacing(e.space_s)
                        .align_y(Alignment::Center),
                )
                .padding(e.space_xs)
                .width(Length::Fill)
                .class(Container::List),
            );
        }
        c.push(button::suggested("OK").on_press(Message::Valide))
            .into()
    }
}

fn point<'a>(plein: bool) -> Element<'a, Message> {
    container(widget::Space::new())
        .width(Length::Fixed(14.))
        .height(Length::Fixed(14.))
        .class(Container::custom(move |t| {
            let accent: Color = t.cosmic().accent_color().into();
            let trait_: Color = t.cosmic().background(false).on.into();
            container::Style {
                background: plein.then_some(Background::Color(accent)),
                border: Border {
                    color: if plein { accent } else { Color { a: 0.5, ..trait_ } },
                    width: 1.5,
                    radius: 7.0.into(),
                },
                ..container::Style::default()
            }
        }))
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tape(s: &mut Saisie, code: &str) {
        code.chars().for_each(|c| s.chiffre(c));
    }

    #[test]
    fn code_simple() {
        let mut s = Saisie::default();
        tape(&mut s, "12a3");
        assert_eq!(s.valide(false), None);
        assert!(s.erreur.is_some());
        tape(&mut s, "4");
        assert_eq!(s.erreur, None);
        assert_eq!(s.valide(false).as_deref(), Some("1234"));
        tape(&mut s, "1234567890123456");
        assert_eq!(s.code.len(), MAXIMUM);
    }

    #[test]
    fn nouveau_code_tape_deux_fois() {
        let mut s = Saisie::default();
        for essai in ["1234", "1235"] {
            tape(&mut s, essai);
            assert_eq!(s.valide(true), None);
        }
        assert!(s.erreur.is_some() && s.premier.is_none());
        tape(&mut s, "0042");
        assert_eq!(s.valide(true), None);
        tape(&mut s, "0042");
        assert_eq!(s.valide(true).as_deref(), Some("0042"));
    }

    #[test]
    fn options() {
        let a = |t: &str| analyser(t.split(' ').map(str::to_owned));
        let d = a("--titre T --texte X --oublie --erreur E").unwrap();
        assert!(d.oublie && !d.nouveau && d.erreur.as_deref() == Some("E"));
        assert!(a("--titre").is_err() && a("--autre x").is_err());
    }
}
