//! Ce que montre le panneau : des tuiles, le profil, le son, et une rangée de petits boutons.

use crate::etat::{Jeu, Profil, Son};
use crate::{Message, Outil, Panneau};
use cosmic::iced::alignment::Horizontal;
use cosmic::iced::core::text::{Ellipsize, EllipsizeHeightLimit, LineHeight, Wrapping};
use cosmic::iced::font::Weight;
use cosmic::iced::widget::slider as reglette;
use cosmic::iced::{Alignment, Background, Border, Color, Font, Length};
use cosmic::widget::{Space, button, column, container, icon, row, slider, text};
use cosmic::{Element, Theme, theme};
use std::borrow::Cow;
use std::rc::Rc;

pub const LARGE: f32 = 360.;
pub const ROND: f32 = 16.;
const MARGE: f32 = 16.;
/// Entre deux tuiles, puis entre deux groupes.
const ECART: f32 = 8.;
const GROUPE: f32 = 16.;
const TUILE: f32 = 88.;
const BANDE: f32 = 60.;
const LIGNE: f32 = 52.;
const TITRE: f32 = 18.;
const SEGMENTS: f32 = 40.;
const PETITS: f32 = 60.;
/// Les coins des tuiles : ils suivent ceux de la carte.
const COIN: f32 = 12.;

/// La hauteur exacte de la carte : la surface et le flou en ont besoin avant de dessiner.
pub fn hauteur(lumiere: bool) -> f32 {
    let tuiles = TUILE + ECART + TUILE + ECART + BANDE;
    let profil = TITRE + ECART + SEGMENTS;
    let reglettes = if lumiere { LIGNE + ECART + LIGNE } else { LIGNE };
    MARGE + tuiles + GROUPE + profil + GROUPE + reglettes + GROUPE + PETITS + ECART
}

type E<'a> = Element<'a, Message>;

#[derive(Clone, Copy, PartialEq)]
enum Encre {
    Forte,
    Douce,
    /// Sur une tuile allumée.
    Allumee,
    AllumeeDouce,
    Eteinte,
    Alerte,
}

fn voile(c: Color, a: f32) -> Color {
    Color { a: c.a * a, ..c }
}
fn encre(t: &Theme) -> Color {
    t.cosmic().on_bg_color().into()
}

fn mot<'a>(t: impl Into<Cow<'a, str>> + 'a, taille: f32, poids: Weight, e: Encre) -> E<'a> {
    text(t)
        .size(taille)
        .line_height(LineHeight::Relative(1.25))
        .font(Font { weight: poids, ..cosmic::font::default() })
        .wrapping(Wrapping::None)
        .ellipsize(Ellipsize::End(EllipsizeHeightLimit::Lines(1)))
        .class(theme::Text::Custom(match e {
            Encre::Forte => |t| style_de(encre(t)),
            Encre::Douce => |t| style_de(voile(encre(t), 0.72)),
            Encre::Allumee => |t| style_de(t.cosmic().on_accent_color().into()),
            Encre::AllumeeDouce => |t| style_de(voile(t.cosmic().on_accent_color().into(), 0.8)),
            Encre::Eteinte => |t| style_de(voile(encre(t), 0.45)),
            Encre::Alerte => |t| style_de(t.cosmic().warning_text_color().into()),
        }))
        .into()
}

fn style_de(c: Color) -> cosmic::iced::widget::text::Style {
    cosmic::iced::widget::text::Style { color: Some(c), ..Default::default() }
}

fn dessin<'a>(nom: &'static str, cote: u16) -> E<'a> {
    icon::from_name(nom).size(cote).symbolic(true).icon().into()
}

/// Le fond d'un bouton : du verre, l'accent quand il est allumé, rien quand il est nu.
#[derive(Clone, Copy, PartialEq)]
enum Fond {
    Verre,
    Allume,
    Nu,
}

fn bouton(fond: Fond, coin: f32) -> theme::Button {
    let style = move |t: &Theme, force: f32, focus: bool, mort: bool| {
        let c = t.cosmic();
        let accent: Color = c.accent_color().into();
        let (dessus, base) = match fond {
            Fond::Allume => (c.on_accent_color().into(), 0.),
            Fond::Verre => (encre(t), if c.is_dark { 0.08 } else { 0.07 }),
            Fond::Nu => (encre(t), 0.),
        };
        let mut s = button::Style::new();
        s.background = match fond {
            Fond::Allume => Some(Background::Color(accent)),
            _ if base + force > 0. => Some(Background::Color(voile(encre(t), base + force))),
            _ => None,
        };
        // sur l'accent, la souris éclaircit
        if fond == Fond::Allume && force > 0. {
            s.overlay = Some(Background::Color(Color::from_rgba(1., 1., 1., force * 2.)));
        }
        s.border_radius = coin.into();
        s.outline_width = if focus { 2. } else { 0. };
        s.outline_color = if fond == Fond::Allume { encre(t) } else { accent };
        let dessus = if mort { voile(dessus, 0.45) } else { dessus };
        (s.text_color, s.icon_color) = (Some(dessus), Some(dessus));
        s
    };
    theme::Button::Custom {
        active: Box::new(move |f, t| style(t, 0., f, false)),
        disabled: Box::new(move |t| style(t, 0., false, true)),
        hovered: Box::new(move |f, t| style(t, 0.05, f, false)),
        pressed: Box::new(move |f, t| style(t, 0.10, f, false)),
    }
}

/// Une tuile : le dessin en haut, le nom et l'état en bas.
fn tuile<'a>(dessin_: &'static str, nom: &'static str, etat: &'static str, allumee: bool, action: Option<Message>) -> E<'a> {
    let (fort, doux) = encres(allumee, action.is_some());
    let dedans = column::with_children([
        dessin(dessin_, 22),
        Space::new().height(Length::Fill).into(),
        mot(nom, 14., Weight::Semibold, fort),
        mot(etat, 12., Weight::Normal, doux),
    ]);
    button::custom(dedans)
        .padding([13, 14, 12, 14])
        .width(Length::Fill)
        .height(TUILE)
        .class(bouton(if allumee { Fond::Allume } else { Fond::Verre }, COIN))
        .name(nom)
        .description(etat)
        .on_press_maybe(action)
        .into()
}

fn encres(allumee: bool, vivante: bool) -> (Encre, Encre) {
    match (allumee, vivante) {
        (_, false) => (Encre::Eteinte, Encre::Eteinte),
        (true, _) => (Encre::Allumee, Encre::AllumeeDouce),
        (false, _) => (Encre::Forte, Encre::Douce),
    }
}

/// Ce que fait le mode jeu, en une ligne.
pub fn phrase_du_jeu(j: Option<&Jeu>) -> String {
    match j {
        None => "Pas de réponse".into(),
        Some(Jeu { nom: Some(n), maximum, .. }) => format!("{n} peut prendre {maximum} Go"),
        Some(Jeu { auto: false, .. }) => "Coupé".into(),
        Some(Jeu { reserve: 0, .. }) => "Se met tout seul".into(),
        Some(Jeu { reserve, .. }) => format!("Se met tout seul, {reserve} Go gardés"),
    }
}

fn mode_jeu(p: &Panneau) -> E<'_> {
    let allume = p.jeu.as_ref().is_some_and(|j| j.auto);
    let (fort, doux) = encres(allume, p.jeu.is_some());
    let phrase = if p.jeu_su { phrase_du_jeu(p.jeu.as_ref()) } else { "Un instant…".into() };
    let mots = column::with_children([mot("Mode jeu", 14., Weight::Semibold, fort), mot(phrase.clone(), 12., Weight::Normal, doux)]);
    let dedans = row::with_children([dessin("input-gaming-symbolic", 22), mots.width(Length::Fill).into()]).spacing(14).align_y(Alignment::Center);
    button::custom(container(dedans).center_y(Length::Fill))
        .padding([0, 14])
        .width(Length::Fill)
        .height(BANDE)
        .class(bouton(if allume { Fond::Allume } else { Fond::Verre }, COIN))
        .name("Mode jeu")
        .description(phrase)
        .on_press_maybe(p.jeu.is_some().then_some(Message::Jeu))
        .into()
}

fn profils(p: &Panneau) -> E<'_> {
    let choix = Profil::TOUS.map(|q| {
        let pris = p.profil == Some(q);
        let encre = match (pris, p.profil.is_some()) {
            (true, _) => Encre::Allumee,
            (_, true) => Encre::Forte,
            _ => Encre::Eteinte,
        };
        button::custom(container(mot(q.nom(), 13., if pris { Weight::Semibold } else { Weight::Medium }, encre)).center(Length::Fill))
            .padding(0)
            .width(Length::Fill)
            .height(Length::Fill)
            .class(bouton(if pris { Fond::Allume } else { Fond::Nu }, COIN - 4.))
            .name(q.nom())
            .on_press_maybe(p.profil.is_some().then_some(Message::Profil(q)))
            .into()
    });
    container(row::with_children(choix).spacing(4)).padding(4).width(Length::Fill).height(SEGMENTS).class(theme::Container::custom(verre)).into()
}

/// Le verre d'un groupe : le même que celui d'une tuile éteinte.
fn verre(t: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(voile(encre(t), if t.cosmic().is_dark { 0.08 } else { 0.07 }))),
        border: Border { radius: COIN.into(), ..Default::default() },
        ..Default::default()
    }
}

fn dessin_du_son(s: &Son) -> &'static str {
    match s {
        Son { coupe: true, .. } | Son { volume: 0, .. } => "audio-volume-muted-symbolic",
        Son { volume: ..=33, .. } => "audio-volume-low-symbolic",
        Son { volume: ..=66, .. } => "audio-volume-medium-symbolic",
        _ => "audio-volume-high-symbolic",
    }
}

fn ligne<'a>(tete: E<'a>, milieu: E<'a>, fin: E<'a>) -> E<'a> {
    let fin = container(fin).width(30).align_x(Horizontal::Right);
    container(row::with_children([tete, milieu, fin.into()]).spacing(10).align_y(Alignment::Center))
        .padding([0, 14, 0, 7])
        .center_y(LIGNE)
        .width(Length::Fill)
        .class(theme::Container::custom(verre))
        .into()
}

fn glissiere<'a>(valeur: u32, pale: bool, dit: impl Fn(u32) -> Message + 'a) -> E<'a> {
    let style = move |t: &Theme, rayon: f32| {
        let c = t.cosmic();
        let plein: Color = if pale { voile(encre(t), 0.4) } else { c.accent_color().into() };
        reglette::Style {
            rail: reglette::Rail {
                backgrounds: (plein.into(), voile(encre(t), 0.16).into()),
                width: 6.,
                border: Border { radius: 3.0.into(), ..Default::default() },
            },
            handle: reglette::Handle {
                shape: reglette::HandleShape::Circle { radius: rayon },
                background: Color::WHITE.into(),
                border_width: if c.is_dark { 0. } else { 1. },
                border_color: Color::from_rgba(0., 0., 0., 0.18),
            },
            breakpoint: reglette::Breakpoint { color: Color::TRANSPARENT },
        }
    };
    slider(0..=100, valeur.min(100), dit)
        .height(28.)
        .width(Length::Fill)
        .class(theme::iced::Slider::Custom {
            active: Rc::new(move |t| style(t, 9.)),
            hovered: Rc::new(move |t| style(t, 10.)),
            dragging: Rc::new(move |t| style(t, 10.)),
        })
        .into()
}

fn volume(p: &Panneau) -> E<'_> {
    let Some(s) = &p.sortie else {
        let vide = container(dessin("audio-volume-muted-symbolic", 20)).center(34);
        let phrase = if p.sortie_sue { "Aucune sortie audio" } else { "Un instant…" };
        return ligne(vide.into(), container(mot(phrase, 13., Weight::Medium, Encre::Douce)).width(Length::Fill).into(), Space::new().into());
    };
    let muet = button::custom(container(dessin(dessin_du_son(s), 20)).center(Length::Fill))
        .padding(0)
        .width(34)
        .height(34)
        .class(bouton(Fond::Nu, 10.))
        .name(if s.coupe { "Remettre le son" } else { "Couper le son" })
        .on_press(Message::Muet);
    ligne(muet.into(), glissiere(s.volume, s.coupe, Message::Volume), mot(s.volume.to_string(), 13., Weight::Medium, if s.coupe { Encre::Eteinte } else { Encre::Forte }))
}

fn lumiere(p: &Panneau) -> Option<E<'_>> {
    let pour_cent = p.lumiere.as_ref()?.1.pour_cent();
    let tete = container(dessin("display-brightness-symbolic", 20)).center(34);
    // jamais tout noir : on ne verrait plus le panneau
    Some(ligne(tete.into(), glissiere(pour_cent, false, |v| Message::Lumiere(v.max(5))), mot(pour_cent.to_string(), 13., Weight::Medium, Encre::Forte)))
}

fn petits(p: &Panneau) -> E<'_> {
    row::with_children(p.outils.iter().map(|&o| {
        let (d, court, nom) = match o {
            Outil::Capture => ("accessories-screenshot-symbolic", "Capture", "Capture d'écran"),
            Outil::Dicter => ("insert-text-symbolic", "Dicter", "Dicter un texte"),
            Outil::Themes => ("preferences-desktop-theme-symbolic", "Thèmes", "Thèmes"),
            Outil::Parametres => ("preferences-system-symbolic", "Paramètres", "Paramètres"),
            Outil::Arreter | Outil::Filmer => ("system-shutdown-symbolic", "Arrêter", "Arrêter le PC"),
        };
        let dedans = column::with_children([dessin(d, 20), mot(court, 11.5, Weight::Medium, Encre::Douce)]).spacing(6).align_x(Alignment::Center);
        button::custom(container(dedans).center(Length::Fill))
            .padding(0)
            .width(Length::Fill)
            .height(PETITS)
            .class(bouton(Fond::Nu, COIN))
            .name(nom)
            .on_press(Message::Ouvre(o))
            .into()
    }))
    .into()
}

pub fn panneau(p: &Panneau) -> E<'_> {
    let etat = |oui: bool| if oui { "Activé" } else { "Désactivé" };
    let (micro, parle) = match &p.micro {
        None => (if p.micro_su { "Aucun micro" } else { "Un instant…" }, false),
        Some(m) if m.coupe => ("Coupé", false),
        Some(_) => ("Activé", true),
    };
    let deux = |a, b| -> E<'_> { row::with_children([a, b]).spacing(ECART).into() };
    let tuiles = column::with_children([
        deux(
            tuile("weather-clear-night-symbolic", "Mode sombre", etat(p.sombre), p.sombre, Some(Message::Sombre)),
            tuile("notification-disabled-symbolic", "Ne pas déranger", etat(p.calme), p.calme, Some(Message::Calme)),
        ),
        deux(
            tuile(
                if parle { "audio-input-microphone-symbolic" } else { "microphone-sensitivity-muted-symbolic" },
                "Micro",
                micro,
                parle,
                p.micro.is_some().then_some(Message::Micro),
            ),
            tuile("camera-video-symbolic", "Filmer l'écran", if p.film { "En cours, arrêter" } else { "Commencer" }, p.film, Some(Message::Film)),
        ),
        mode_jeu(p),
    ])
    .spacing(ECART);

    // la ligne du titre sert aussi à dire ce qui n'a pas marché
    let titre = match &p.avis {
        Some((_, a)) => mot(a.as_str(), 12., Weight::Medium, Encre::Alerte),
        None if p.profil_su && p.profil.is_none() => mot("Ce PC ne permet pas de changer de profil", 12., Weight::Medium, Encre::Douce),
        None => mot("Profil", 12., Weight::Medium, Encre::Douce),
    };
    let profil = column::with_children([container(titre).padding([0, 4]).height(TITRE).into(), profils(p)]).spacing(ECART);

    let mut reglettes = column::with_capacity(2).spacing(ECART).push(volume(p));
    if let Some(l) = lumiere(p) {
        reglettes = reglettes.push(l);
    }
    let dedans = column::with_children([tuiles.into(), profil.into(), reglettes.into(), petits(p)]).spacing(GROUPE);
    container(dedans).padding([MARGE as u16, MARGE as u16, ECART as u16, MARGE as u16]).width(Length::Fill).height(Length::Fill).class(theme::Container::custom(carte)).into()
}

/// Le verre du panneau, cerclé de clair comme les widgets du bureau.
fn carte(t: &Theme) -> container::Style {
    let c = t.cosmic();
    let mut fond = Color::from(c.background(c.frosted_system_interface).base);
    // posé sur n'importe quelle fenêtre, le texte doit rester facile à lire
    fond.a = fond.a.max(if c.is_dark { 0.78 } else { 0.74 });
    container::Style {
        text_color: Some(encre(t)),
        icon_color: Some(encre(t)),
        background: Some(Background::Color(fond)),
        border: Border { radius: ROND.into(), width: 1., color: Color::from_rgba(1., 1., 1., if c.is_dark { 0.13 } else { 0.65 }) },
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_phrase_du_mode_jeu() {
        let j = Jeu { auto: true, reserve: 16, maximum: 32, nom: None };
        assert_eq!(phrase_du_jeu(Some(&j)), "Se met tout seul, 16 Go gardés");
        assert_eq!(phrase_du_jeu(Some(&Jeu { nom: Some("Minecraft".into()), ..j.clone() })), "Minecraft peut prendre 32 Go");
        assert_eq!(phrase_du_jeu(Some(&Jeu { auto: false, ..j })), "Coupé");
        assert_eq!(phrase_du_jeu(None), "Pas de réponse");
    }

    #[test]
    fn la_hauteur_tient_sur_un_petit_ecran() {
        // 768 de haut, moins la barre et les marges
        assert!(hauteur(true) < 768. - 46. - 32.);
    }
}
