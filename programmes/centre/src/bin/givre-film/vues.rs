//! Ce que l'on voit : la carte de choix, le voile de la zone, le compte à rebours et la pastille du film.

use crate::fenetre::{Appli, Message};
use crate::film::{self, Film, Micro, Quoi};
use cosmic::iced::core::text::{Ellipsize, EllipsizeHeightLimit, LineHeight, Wrapping};
use cosmic::iced::font::Weight;
use cosmic::iced::{Alignment, Background, Border, Color, Font, Length, Point, Rectangle, Size, mouse};
use cosmic::widget::{Space, button, column, container, icon, mouse_area, row, text};
use cosmic::{Element, Theme, theme};
use std::borrow::Cow;

pub const CARTE: Size = Size::new(472., 348.);
pub const COMPTE: Size = Size::new(300., 190.);
pub const PASTILLE: Size = Size::new(376., 48.);
/// Sous la barre du haut.
pub const HAUT_PASTILLE: f32 = 56.;
const ROND: f32 = 16.;
const COIN: f32 = 12.;
const ECART: f32 = 8.;
const ROUGE: Color = Color::from_rgb(1., 0.32, 0.36);

type E<'a> = Element<'a, Message>;

fn voile(c: Color, a: f32) -> Color {
    Color { a: c.a * a, ..c }
}
fn encre(t: &Theme) -> Color {
    t.cosmic().on_bg_color().into()
}

#[derive(Clone, Copy, PartialEq)]
enum Encre {
    Forte,
    Douce,
    Allumee,
    AllumeeDouce,
    Eteinte,
    Alerte,
    Blanche,
}

fn mot<'a>(t: impl Into<Cow<'a, str>> + 'a, taille: f32, poids: Weight, e: Encre) -> E<'a> {
    text(t)
        .size(taille)
        .line_height(LineHeight::Relative(1.25))
        .font(Font { weight: poids, ..cosmic::font::default() })
        .wrapping(Wrapping::None)
        .ellipsize(Ellipsize::End(EllipsizeHeightLimit::Lines(1)))
        .class(theme::Text::Custom(match e {
            Encre::Forte => |t| cosmic::iced::widget::text::Style { color: Some(encre(t)), ..Default::default() },
            Encre::Douce => |t| cosmic::iced::widget::text::Style { color: Some(voile(encre(t), 0.72)), ..Default::default() },
            Encre::Allumee => |t| cosmic::iced::widget::text::Style { color: Some(t.cosmic().on_accent_color().into()), ..Default::default() },
            Encre::AllumeeDouce => |t| cosmic::iced::widget::text::Style { color: Some(voile(t.cosmic().on_accent_color().into(), 0.8)), ..Default::default() },
            Encre::Eteinte => |t| cosmic::iced::widget::text::Style { color: Some(voile(encre(t), 0.45)), ..Default::default() },
            Encre::Alerte => |t| cosmic::iced::widget::text::Style { color: Some(t.cosmic().warning_text_color().into()), ..Default::default() },
            Encre::Blanche => |_| cosmic::iced::widget::text::Style { color: Some(Color::WHITE), ..Default::default() },
        }))
        .into()
}

fn dessin<'a>(nom: &'static str, cote: u16) -> E<'a> {
    icon::from_name(nom).size(cote).symbolic(true).icon().into()
}

/// Le fond d'un bouton : du verre, l'accent quand il est choisi, rien, ou le rouge du film.
#[derive(Clone, Copy, PartialEq)]
enum Fond {
    Verre,
    Allume,
    Nu,
    Rouge,
}

fn bouton(fond: Fond, coin: f32) -> theme::Button {
    let style = move |t: &Theme, force: f32, focus: bool, mort: bool| {
        let c = t.cosmic();
        let accent: Color = c.accent_color().into();
        let (dessus, plein) = match fond {
            Fond::Allume => (c.on_accent_color().into(), Some(accent)),
            Fond::Rouge => (Color::WHITE, Some(Color::from_rgb(0.85, 0.16, 0.22))),
            Fond::Verre => (encre(t), None),
            Fond::Nu => (encre(t), None),
        };
        let base = if fond == Fond::Verre { if c.is_dark { 0.08 } else { 0.07 } } else { 0. };
        let mut s = button::Style::new();
        s.background = match plein {
            Some(p) => Some(Background::Color(voile(p, if mort { 0.4 } else { 1. }))),
            None if base + force > 0. => Some(Background::Color(voile(encre(t), base + force))),
            None => None,
        };
        if plein.is_some() && force > 0. {
            s.overlay = Some(Background::Color(Color::from_rgba(1., 1., 1., force * 2.)));
        }
        s.border_radius = coin.into();
        s.outline_width = if focus { 2. } else { 0. };
        s.outline_color = if plein.is_some() { encre(t) } else { accent };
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

fn verre(t: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(voile(encre(t), if t.cosmic().is_dark { 0.08 } else { 0.07 }))),
        border: Border { radius: COIN.into(), ..Default::default() },
        ..Default::default()
    }
}

/// Le verre d'une carte posée sur n'importe quoi : assez sombre pour lire dessus.
fn carte(t: &Theme) -> container::Style {
    let c = t.cosmic();
    let mut fond = Color::from(c.background(c.frosted_system_interface).base);
    fond.a = fond.a.max(if c.is_dark { 0.82 } else { 0.78 });
    container::Style {
        text_color: Some(encre(t)),
        icon_color: Some(encre(t)),
        background: Some(Background::Color(fond)),
        border: Border { radius: ROND.into(), width: 1., color: Color::from_rgba(1., 1., 1., if c.is_dark { 0.13 } else { 0.65 }) },
        ..Default::default()
    }
}

/// Les bandes qui suivent les coins ronds : le flou ne déborde pas.
pub fn flou(t: Size) -> Vec<Rectangle> {
    let r = ROND;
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

fn point<'a>(cote: f32, couleur: Color) -> E<'a> {
    container(Space::new().width(cote).height(cote))
        .class(theme::Container::custom(move |_| container::Style {
            background: Some(Background::Color(couleur)),
            border: Border { radius: (cote / 2.).into(), ..Default::default() },
            ..Default::default()
        }))
        .into()
}

// --- la carte de choix

fn tuile<'a>(image: &'static str, nom: &'static str, choisie: bool, action: Message) -> E<'a> {
    let dedans = column::with_children([dessin(image, 24), mot(nom, 13.5, Weight::Semibold, if choisie { Encre::Allumee } else { Encre::Forte })]).spacing(10).align_x(Alignment::Center);
    button::custom(container(dedans).center(Length::Fill))
        .padding(0)
        .width(Length::Fill)
        .height(88)
        .class(bouton(if choisie { Fond::Allume } else { Fond::Verre }, COIN))
        .name(nom)
        .on_press(action)
        .into()
}

/// Un interrupteur en forme de tuile : le nom, et ce qu'il fera.
fn prise<'a>(image: &'static str, nom: &'static str, etat: &'static str, allumee: bool, action: Option<Message>) -> E<'a> {
    let (fort, doux) = match (allumee, action.is_some()) {
        (_, false) => (Encre::Eteinte, Encre::Eteinte),
        (true, _) => (Encre::Allumee, Encre::AllumeeDouce),
        _ => (Encre::Forte, Encre::Douce),
    };
    let mots = column::with_children([mot(nom, 13.5, Weight::Semibold, fort), mot(etat, 12., Weight::Normal, doux)]);
    let dedans = row::with_children([dessin(image, 20), mots.width(Length::Fill).into()]).spacing(12).align_y(Alignment::Center);
    button::custom(container(dedans).center_y(Length::Fill))
        .padding([0, 14])
        .width(Length::Fill)
        .height(56)
        .class(bouton(if allumee { Fond::Allume } else { Fond::Verre }, COIN))
        .name(nom)
        .description(etat)
        .on_press_maybe(action)
        .into()
}

/// La ligne sous les tuiles : quel écran, quelle fenêtre.
fn precise(a: &Appli) -> E<'_> {
    let phrase = |p: &'static str| -> E<'_> { container(mot(p, 13., Weight::Medium, Encre::Douce)).center(Length::Fill).into() };
    let dedans: E<'_> = match a.reglages.quoi {
        Quoi::Zone => phrase("Tu la traceras à la souris juste après"),
        Quoi::Fenetre if a.carte != Some(false) => phrase("Givre te demandera laquelle juste après"),
        Quoi::Fenetre => match a.fenetres.get(a.fenetre) {
            None => phrase("Aucune fenêtre n'est ouverte"),
            Some(f) => {
                let fleche = |image, nom, pas| {
                    button::custom(container(dessin(image, 16)).center(Length::Fill)).padding(0).width(32).height(32).class(bouton(Fond::Nu, 8.)).name(nom).on_press_maybe((a.fenetres.len() > 1).then_some(Message::Fenetre(pas)))
                };
                row::with_children([
                    fleche("go-previous-symbolic", "Fenêtre précédente", -1).into(),
                    container(mot(f.titre.as_str(), 13., Weight::Medium, Encre::Forte)).center_x(Length::Fill).into(),
                    fleche("go-next-symbolic", "Fenêtre suivante", 1).into(),
                ])
                .align_y(Alignment::Center)
                .into()
            }
        },
        Quoi::Ecran if a.ecrans.len() < 2 => phrase("Tout ce que tu vois sera dans le film"),
        Quoi::Ecran => {
            let choisi = a.ecran().map(|e| e.nom.clone());
            let choix = a.ecrans.iter().enumerate().map(|(i, e)| {
                let pris = Some(&e.nom) == choisi.as_ref();
                let nom = nom_de_l_ecran(i, &a.ecrans.iter().map(|e| e.coin.0).collect::<Vec<_>>());
                button::custom(container(mot(nom, 13., if pris { Weight::Semibold } else { Weight::Medium }, if pris { Encre::Allumee } else { Encre::Forte })).center(Length::Fill))
                    .padding(0)
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .class(bouton(if pris { Fond::Allume } else { Fond::Nu }, COIN - 4.))
                    .on_press(Message::Ecran(e.nom.clone()))
                    .into()
            });
            row::with_children(choix).spacing(4).into()
        }
    };
    container(dedans).padding(4).width(Length::Fill).height(40).class(theme::Container::custom(verre)).into()
}

/// Deux écrans côte à côte : la gauche et la droite se comprennent mieux qu'un numéro.
fn nom_de_l_ecran(i: usize, gauches: &[i32]) -> String {
    match (gauches, i) {
        ([a, b], 0) if a < b => "Écran de gauche".into(),
        ([a, b], 1) if a < b => "Écran de droite".into(),
        _ => format!("Écran {}", i + 1),
    }
}

pub fn choix(a: &Appli) -> E<'_> {
    let q = a.reglages.quoi;
    let titre = row::with_children([
        container(mot("Filmer l'écran", 16., Weight::Semibold, Encre::Forte)).width(Length::Fill).into(),
        button::custom(container(dessin("window-close-symbolic", 16)).center(Length::Fill)).padding(0).width(28).height(28).class(bouton(Fond::Nu, 8.)).name("Fermer").on_press(Message::Echap).into(),
    ])
    .align_y(Alignment::Center);
    let quoi = row::with_children([
        tuile("video-display-symbolic", "Tout l'écran", q == Quoi::Ecran, Message::Quoi(Quoi::Ecran)),
        tuile("screenshot-window-symbolic", "Une fenêtre", q == Quoi::Fenetre, Message::Quoi(Quoi::Fenetre)),
        tuile("screenshot-selection-symbolic", "Une zone", q == Quoi::Zone, Message::Quoi(Quoi::Zone)),
    ])
    .spacing(ECART);
    let (etat, parle) = match (a.micro, a.reglages.micro) {
        (Micro::Absent, _) => ("Aucun micro branché", false),
        (Micro::Coupe, true) => ("Coupé dans le PC", true),
        (_, true) => ("Ta voix sera dans le film", true),
        (_, false) => ("Sans ta voix", false),
    };
    let son = a.reglages.son;
    let prises = row::with_children([
        prise(if son { "audio-volume-high-symbolic" } else { "audio-volume-muted-symbolic" }, "Son du PC", if son { "Dans le film" } else { "Film sans le son du PC" }, son, Some(Message::Son)),
        prise(
            if parle { "audio-input-microphone-symbolic" } else { "microphone-sensitivity-muted-symbolic" },
            "Micro",
            etat,
            parle,
            (a.micro != Micro::Absent).then_some(Message::Micro),
        ),
    ])
    .spacing(ECART);

    let souci = a.souci();
    let sous = match (souci, a.place) {
        (Some(s), _) => mot(s, 12., Weight::Medium, Encre::Alerte),
        (None, Some(p)) => {
            let points = a.ecran().map_or(1920 * 1080, |e| u64::from(e.taille.0) * u64::from(e.taille.1));
            mot(place_en_mots(film::heures(p, points)), 12., Weight::Normal, Encre::Douce)
        }
        _ => Space::new().into(),
    };
    let lance = row::with_children([point(10., Color::WHITE), mot("Filmer", 14., Weight::Semibold, Encre::Blanche)]).spacing(10).align_y(Alignment::Center);
    let bas = row::with_children([
        column::with_children([mot("Sans limite de temps", 13., Weight::Medium, Encre::Forte), sous]).spacing(2).width(Length::Fill).into(),
        button::custom(container(lance).center(Length::Fill)).padding(0).width(124).height(44).class(bouton(Fond::Rouge, COIN)).name("Filmer").on_press_maybe(souci.is_none().then_some(Message::Filmer)).into(),
    ])
    .spacing(12)
    .align_y(Alignment::Center);

    let haut = column::with_children([quoi.into(), precise(a), prises.into()]).spacing(ECART);
    let dedans = column::with_children([titre.into(), haut.into(), Space::new().height(Length::Fill).into(), bas.into()]).spacing(12);
    container(dedans).padding([14, 16, 16, 16]).width(Length::Fill).height(Length::Fill).class(theme::Container::custom(carte)).into()
}

fn place_en_mots(heures: u64) -> String {
    match heures {
        0 => "Moins d'une heure de place sur le disque".into(),
        1 => "De la place pour environ 1 heure".into(),
        h => format!("De la place pour environ {h} heures"),
    }
}

// --- la zone

pub fn trace<'a>(zone: Option<Rectangle>, commence: bool) -> E<'a> {
    let sombre = |l: Length, h: Length| -> E<'a> {
        container(Space::new())
            .width(l)
            .height(h)
            .class(theme::Container::custom(|_| container::Style { background: Some(Background::Color(Color::from_rgba(0.01, 0.03, 0.09, 0.55))), ..Default::default() }))
            .into()
    };
    let plein = Length::Fill;
    let dedans: E<'a> = match zone {
        None if commence => sombre(plein, plein),
        None => {
            let mots = column::with_children([mot("Trace la zone à filmer", 20., Weight::Semibold, Encre::Blanche), mot("Échap pour revenir", 13., Weight::Normal, Encre::Blanche)]).spacing(6).align_x(Alignment::Center);
            cosmic::iced::widget::stack([sombre(plein, plein), container(mots).center(plein).into()]).into()
        }
        Some(r) => {
            let taille = format!("{} × {}", r.width as u32, r.height as u32);
            let trou = container(if r.width > 110. && r.height > 40. { mot(taille, 13., Weight::Semibold, Encre::Blanche) } else { Space::new().into() }).center(plein).class(theme::Container::custom(|t| container::Style {
                border: Border { width: 2., color: t.cosmic().accent_color().into(), radius: 2.0.into() },
                ..Default::default()
            }));
            let milieu = row::with_children([sombre(r.x.into(), plein), trou.width(r.width).height(plein).into(), sombre(plein, plein)]).height(r.height);
            column::with_children([sombre(plein, r.y.into()), milieu.into(), sombre(plein, plein)]).into()
        }
    };
    mouse_area(dedans).interaction(mouse::Interaction::Crosshair).into()
}

// --- le compte à rebours et la pastille

pub fn rebours<'a>(n: u8) -> E<'a> {
    let dedans = column::with_children([
        mot(n.to_string(), 76., Weight::Light, Encre::Forte),
        mot("Windows + Alt + R pour arrêter", 13., Weight::Medium, Encre::Forte),
        mot("Échap pour annuler", 12., Weight::Normal, Encre::Douce),
    ])
    .spacing(4)
    .align_x(Alignment::Center);
    container(dedans).center(Length::Fill).class(theme::Container::custom(carte)).into()
}

pub fn pastille(f: &Film) -> E<'_> {
    let petit = |image: &'static str, nom: &'static str, action: Message| button::custom(container(dessin(image, 18)).center(Length::Fill)).padding(0).width(36).height(36).class(bouton(Fond::Nu, 10.)).name(nom).on_press(action);
    let etat = match f.octets() {
        _ if f.pause => "En pause".into(),
        // les premières secondes attendent d'être écrites
        ..100_000 => String::new(),
        o => film::taille(o),
    };
    let mut r = row::with_capacity(7)
        .push(point(10., if f.pause { Color::from_rgb(1., 0.72, 0.3) } else { ROUGE }))
        .push(container(mot(film::chrono(f.temps()), 15., Weight::Semibold, Encre::Forte)).width(66))
        .push(container(mot(etat, 12., Weight::Normal, Encre::Douce)).width(Length::Fill));
    if f.commande.micro {
        r = r.push(petit(
            if f.muet { "microphone-sensitivity-muted-symbolic" } else { "audio-input-microphone-symbolic" },
            if f.muet { "Rendre le micro" } else { "Couper le micro" },
            Message::Muet,
        ));
    }
    let arrete = row::with_children([dessin("media-playback-stop-symbolic", 16), mot("Arrêter", 13., Weight::Semibold, Encre::Blanche)]).spacing(6).align_y(Alignment::Center);
    r = r
        .push(petit(if f.pause { "media-playback-start-symbolic" } else { "media-playback-pause-symbolic" }, if f.pause { "Reprendre" } else { "Pause" }, Message::Pause))
        .push(button::custom(container(arrete).center(Length::Fill)).padding(0).width(96).height(36).class(bouton(Fond::Rouge, 10.)).name("Arrêter le film").on_press(Message::Arrete));
    container(r.spacing(6).align_y(Alignment::Center)).padding([0, 6, 0, 16]).center_y(Length::Fill).width(Length::Fill).class(theme::Container::custom(carte)).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_nom_des_ecrans() {
        assert_eq!([nom_de_l_ecran(0, &[0, 1920]), nom_de_l_ecran(1, &[0, 1920])], ["Écran de gauche", "Écran de droite"]);
        assert_eq!(nom_de_l_ecran(1, &[0, 0]), "Écran 2", "l'un au-dessus de l'autre");
        assert_eq!(nom_de_l_ecran(2, &[0, 1920, 3840]), "Écran 3");
    }
}
