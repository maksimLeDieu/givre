//! Ce que l'on voit.

use crate::code::Totp;
use crate::coffre::{Fiche, Genre};
use crate::fenetre::{Appli, Champ, Dialogue, Edition, LISTE, Message, Page, RECHERCHE, SAISIE, SECONDE, Vue};
use crate::icones::{Dessin, dessin};
use crate::moteur::Secret;
use crate::reglages::Attente;
use crate::{coffre, navigateur, sites};
use cosmic::iced::core::text::{Ellipsize, EllipsizeHeightLimit, LineHeight, Wrapping};
use cosmic::iced::font::Weight;
use cosmic::iced::gradient::Linear;
use cosmic::iced::widget::{rich_text, span, stack};
use cosmic::iced::{Alignment, Background, Border, Color, Font, Gradient, Length, Radians, Shadow, Vector};
use cosmic::widget::{Space, button, column, container, icon, mouse_area, row, scrollable, slider, text, text_input, toggler, tooltip};
use cosmic::{Element, Theme, theme};
use std::borrow::Cow;
use std::collections::HashMap;

const LOGO: &[u8] = include_bytes!("logo.svg");
const COIN: f32 = 14.;
const PETIT: f32 = 10.;
const FAIBLE: f64 = 50.;

type E<'a> = Element<'a, Message>;

fn voile(c: Color, a: f32) -> Color {
    Color { a: c.a * a, ..c }
}
fn encre(t: &Theme) -> Color {
    t.cosmic().on_bg_color().into()
}
fn accent(t: &Theme) -> Color {
    t.cosmic().accent_color().into()
}

// ---------------------------------------------------------------- les mots

#[derive(Clone, Copy, PartialEq)]
enum Encre {
    Forte,
    Douce,
    Pale,
    Accent,
    Bon,
    Alerte,
    Mal,
}

fn couleur(e: Encre) -> theme::Text {
    macro_rules! s {
        ($t:ident => $c:expr) => {
            theme::Text::Custom(|$t| cosmic::iced::widget::text::Style { color: Some($c), ..Default::default() })
        };
    }
    match e {
        Encre::Forte => s!(t => encre(t)),
        Encre::Douce => s!(t => voile(encre(t), 0.72)),
        Encre::Pale => s!(t => voile(encre(t), 0.58)),
        Encre::Accent => s!(t => t.cosmic().accent_text_color().into()),
        Encre::Bon => s!(t => t.cosmic().success_text_color().into()),
        Encre::Alerte => s!(t => t.cosmic().warning_text_color().into()),
        Encre::Mal => s!(t => t.cosmic().destructive_text_color().into()),
    }
}

fn mot<'a>(t: impl Into<Cow<'a, str>> + 'a, taille: f32, poids: Weight, e: Encre) -> E<'a> {
    text(t)
        .size(taille)
        .line_height(LineHeight::Relative(1.25))
        .font(Font { weight: poids, ..cosmic::font::default() })
        .wrapping(Wrapping::None)
        .ellipsize(Ellipsize::End(EllipsizeHeightLimit::Lines(1)))
        .class(couleur(e))
        .into()
}

fn phrase<'a>(t: impl Into<Cow<'a, str>> + 'a, taille: f32, e: Encre) -> E<'a> {
    text(t).size(taille).line_height(LineHeight::Relative(1.45)).wrapping(Wrapping::Word).ellipsize(Ellipsize::None).class(couleur(e)).into()
}

/// Un secret montré : les chiffres et les signes ont leur couleur, pour le recopier sans se tromper.
fn secret_montre<'a>(s: &str, taille: f32) -> E<'a> {
    let t = theme::active();
    let (chiffre, signe): (Color, Color) = (t.cosmic().accent_text_color().into(), t.cosmic().warning_text_color().into());
    let mut v: Vec<(u8, String)> = Vec::new();
    for c in s.chars() {
        let sorte = if c.is_ascii_digit() { 1 } else if c.is_alphabetic() { 0 } else { 2 };
        match v.last_mut() {
            Some(d) if d.0 == sorte => d.1.push(c),
            _ => v.push((sorte, c.into())),
        }
    }
    let encre = encre(&t);
    rich_text(v.into_iter().map(|(n, t)| span::<(), Font>(t).color([encre, chiffre, signe][usize::from(n)])).collect::<Vec<_>>())
        .size(taille)
        .font(cosmic::font::mono())
        .wrapping(Wrapping::Glyph)
        .into()
}

// ---------------------------------------------------------------- les fonds

fn verre(t: &Theme) -> container::Style {
    let sombre = t.cosmic().is_dark;
    container::Style {
        background: Some(Background::Color(voile(encre(t), if sombre { 0.055 } else { 0.05 }))),
        border: Border { radius: COIN.into(), width: 1., color: voile(encre(t), if sombre { 0.07 } else { 0.08 }) },
        ..Default::default()
    }
}

fn carte<'a>(c: impl Into<E<'a>>) -> E<'a> {
    container(c).width(Length::Fill).class(theme::Container::custom(verre)).into()
}

fn filet<'a>() -> E<'a> {
    let l = container(Space::new().height(1.).width(Length::Fill))
        .width(Length::Fill)
        .class(theme::Container::custom(|t| container::Style { background: Some(Background::Color(voile(encre(t), 0.09))), ..Default::default() }));
    container(l).padding([0, 16]).into()
}

#[derive(Clone, Copy, PartialEq)]
enum Fond {
    Nu,
    Verre,
    Plein,
    Danger,
    /// Une ligne de liste, choisie ou non.
    Ligne(bool),
}

fn bouton(fond: Fond, coin: f32) -> theme::Button {
    let style = move |t: &Theme, force: f32, focus: bool, mort: bool| {
        let c = t.cosmic();
        let (dessus, plein): (Color, Option<Color>) = match fond {
            Fond::Plein => (c.on_accent_color().into(), Some(accent(t))),
            Fond::Danger => (c.on_destructive_color().into(), Some(c.destructive_color().into())),
            Fond::Ligne(true) => (encre(t), Some(voile(accent(t), 0.22))),
            _ => (encre(t), None),
        };
        let base = if fond == Fond::Verre { 0.09 } else { 0. };
        let mut s = button::Style::new();
        s.background = match plein {
            Some(p) => Some(Background::Color(voile(p, if mort { 0.4 } else { 1. }))),
            None if base + force > 0. => Some(Background::Color(voile(encre(t), base + force))),
            None => None,
        };
        if plein.is_some() && force > 0. {
            s.overlay = Some(Background::Color(Color::from_rgba(1., 1., 1., force)));
        }
        s.border_radius = coin.into();
        if fond == Fond::Ligne(true) {
            s.border_width = 1.;
            s.border_color = voile(accent(t), 0.45);
        }
        s.outline_width = if focus { 2. } else { 0. };
        s.outline_color = if matches!(fond, Fond::Plein) { encre(t) } else { accent(t) };
        let dessus = if mort { voile(encre(t), 0.6) } else { dessus };
        (s.text_color, s.icon_color) = (Some(dessus), Some(dessus));
        s
    };
    theme::Button::Custom {
        active: Box::new(move |f, t| style(t, 0., f, false)),
        disabled: Box::new(move |t| style(t, 0., false, true)),
        hovered: Box::new(move |f, t| style(t, 0.06, f, false)),
        pressed: Box::new(move |f, t| style(t, 0.12, f, false)),
    }
}

fn action<'a>(fond: Fond, d: Option<Dessin>, nom: &'a str, m: Option<Message>) -> E<'a> {
    let t = text(nom).size(14.).font(Font { weight: Weight::Semibold, ..cosmic::font::default() }).wrapping(Wrapping::None);
    let c = row::with_capacity(2).push_maybe(d.map(|d| dessin(d, 17))).push(t).spacing(8).align_y(Alignment::Center);
    button::custom(container(c).center_y(Length::Fill)).height(38.).padding([0, 16]).class(bouton(fond, PETIT)).on_press_maybe(m).into()
}

fn rond<'a>(d: Dessin, aide: &'a str, m: Message) -> E<'a> {
    let b = button::custom(container(dessin(d, 18)).center(Length::Fill)).width(34.).height(34.).padding(0).class(bouton(Fond::Nu, PETIT)).name(aide).on_press(m);
    tooltip(b, text::caption(aide), tooltip::Position::Bottom).into()
}

// ---------------------------------------------------------------- les visages

/// Une couleur à elle pour chaque fiche, toujours la même. Aucune image n'est cherchée sur Internet : cela dirait où sont tes comptes.
fn teinte(cle: &str) -> (Color, Color) {
    let h = cle.bytes().fold(2166136261_u32, |h, b| (h ^ u32::from(b)).wrapping_mul(16777619));
    let h = (h % 360) as f32;
    (tsl(h, 0.62, 0.60), tsl(h + 28., 0.66, 0.38))
}

fn tsl(h: f32, s: f32, l: f32) -> Color {
    let c = (1. - (2. * l - 1.).abs()) * s;
    let x = (h / 60.).rem_euclid(6.);
    let y = c * (1. - (x % 2. - 1.).abs());
    let (r, v, b) = match x as u8 {
        0 => (c, y, 0.),
        1 => (y, c, 0.),
        2 => (0., c, y),
        3 => (0., y, c),
        4 => (y, 0., c),
        _ => (c, 0., y),
    };
    let m = l - c / 2.;
    Color::from_rgb(r + m, v + m, b + m)
}

fn visage<'a>(f: &Fiche, cote: f32) -> E<'a> {
    let cle = if f.adresse.is_empty() { f.titre.to_lowercase() } else { sites::hote(&f.adresse) };
    let (a, b) = teinte(&cle);
    let dedans: E = match f.genre {
        Genre::Compte => {
            let l: String = f.titre.chars().find(|c| c.is_alphanumeric()).map_or_else(|| "?".into(), |c| c.to_uppercase().collect());
            text(l)
                .size(cote * 0.46)
                .font(Font { weight: Weight::Bold, ..cosmic::font::default() })
                .class(theme::Text::Custom(|_| cosmic::iced::widget::text::Style { color: Some(Color::WHITE), ..Default::default() }))
                .into()
        }
        g => dessin(dessin_du_genre(g), (cote * 0.54) as u16).into(),
    };
    container(dedans)
        .center(Length::Fixed(cote))
        .class(theme::Container::custom(move |_| container::Style {
            background: Some(Background::Gradient(Gradient::Linear(Linear::new(Radians(2.5)).add_stop(0., a).add_stop(1., b)))),
            icon_color: Some(Color::WHITE),
            border: Border { radius: (cote * 0.29).into(), width: 1., color: Color::from_rgba(1., 1., 1., 0.22) },
            shadow: Shadow { color: Color::from_rgba(0., 0., 0., 0.22), offset: Vector::new(0., 1.5), blur_radius: 5. },
            ..Default::default()
        }))
        .into()
}

fn dessin_du_genre(g: Genre) -> Dessin {
    match g {
        Genre::Compte => Dessin::Compte,
        Genre::Wifi => Dessin::Wifi,
        Genre::Carte => Dessin::Carte,
        Genre::Note => Dessin::Note,
    }
}

fn logo<'a>(cote: u16) -> E<'a> {
    icon::from_svg_bytes(LOGO).icon().size(cote).into()
}

// ---------------------------------------------------------------- la fenêtre

pub fn fenetre(a: &Appli) -> E<'_> {
    let corps: E = match &a.vue {
        Vue::Ouvert => ouvert(a),
        v => ferme(a, v),
    };
    let agrandie = a.agrandie;
    let fond = container(corps).width(Length::Fill).height(Length::Fill).class(theme::Container::custom(move |t| {
        let c = t.cosmic();
        let mut f = Color::from(c.background(c.frosted_windows).base);
        // Assez de matière pour lire sur n'importe quel fond d'écran.
        f.a = f.a.max(if c.is_dark { 0.86 } else { 0.84 });
        let r = if agrandie { [0.; 4] } else { c.corner_radii.radius_s.map(|r| if r > 0. { r + 4. } else { 0. }) };
        container::Style {
            text_color: Some(encre(t)),
            icon_color: Some(encre(t)),
            background: Some(Background::Color(f)),
            border: Border { radius: r.into(), width: if agrandie { 0. } else { 1. }, color: voile(encre(t), 0.12) },
            ..Default::default()
        }
    }));
    let mut couches = vec![fond.into()];
    couches.extend(a.dialogue.as_ref().map(|d| dialogue(a, d)));
    couches.extend(a.avis.as_ref().filter(|x| x.0 != Ok(String::new())).map(|x| avis(&x.0)));
    stack(couches).width(Length::Fill).height(Length::Fill).into()
}

fn avis(r: &Result<String, String>) -> E<'_> {
    let (d, t) = match r {
        Ok(t) => (Dessin::Bon, t),
        Err(t) => (Dessin::Attention, t),
    };
    let mal = r.is_err();
    let c = row::with_capacity(2).push(dessin(d, 18)).push(container(phrase(t.as_str(), 14., Encre::Forte)).max_width(520.)).spacing(10).align_y(Alignment::Center);
    let c = container(c).padding([11, 18]).class(theme::Container::custom(move |t| {
        let c = t.cosmic();
        let bord: Color = if mal { c.warning_color().into() } else { accent(t) };
        container::Style {
            text_color: Some(encre(t)),
            icon_color: Some(bord),
            background: Some(Background::Color(voile(Color::from(c.background(false).component.base), 1.))),
            border: Border { radius: 21.0.into(), width: 1., color: voile(bord, 0.55) },
            shadow: Shadow { color: Color::from_rgba(0., 0., 0., 0.35), offset: Vector::new(0., 4.), blur_radius: 18. },
            ..Default::default()
        }
    }));
    container(c).center_x(Length::Fill).align_bottom(Length::Fill).padding(22).into()
}

/// Le haut de la fenêtre : on la déplace en le tirant.
fn poignee<'a>(c: impl Into<E<'a>>) -> E<'a> {
    mouse_area(container(c).width(Length::Fill).height(54.).align_y(Alignment::Center)).on_press(Message::Glisse).on_double_press(Message::Agrandit).into()
}

fn fermer<'a>(a: &Appli) -> E<'a> {
    let Some(id) = a.fenetre else { return Space::new().into() };
    rond(Dessin::Ferme, "Fermer la fenêtre", Message::Ferme(id))
}

fn case<'a>(a: &Appli, invite: &'a str, valeur: &'a str, id: &cosmic::widget::Id, ecrit: fn(String) -> Message, fini: Message) -> E<'a> {
    cache_input(a, invite, valeur).id(id.clone()).on_input(ecrit).on_submit(move |_| fini.clone()).size(15.).width(Length::Fill).into()
}

fn cache_input<'a>(a: &Appli, invite: &'a str, valeur: &'a str) -> text_input::TextInput<'a, Message> {
    let oeil = button::custom(dessin(if a.voit { Dessin::OeilFerme } else { Dessin::Oeil }, 18)).padding(7).class(bouton(Fond::Nu, PETIT)).name(if a.voit { "Cacher" } else { "Montrer" }).on_press(Message::Voit);
    let i = text_input::text_input(invite, valeur).padding([3, 12]).trailing_icon(oeil.into());
    if a.voit { i } else { i.password() }
}

fn ferme<'a>(a: &'a Appli, v: &Vue) -> E<'a> {
    let titre = |t: &'a str| mot(t, 25., Weight::Semibold, Encre::Forte);
    let centre = |t: Cow<'a, str>| -> E<'a> { container(text(t).size(14.5).line_height(LineHeight::Relative(1.5)).align_x(Alignment::Center).class(couleur(Encre::Douce))).max_width(430.).into() };
    let mut c = column::with_capacity(9).spacing(18).align_x(Alignment::Center).width(Length::Fixed(430.));
    c = c.push(logo(if matches!(v, Vue::Code) { 72 } else { 104 }));
    let pret = !a.occupe && !a.mot.is_empty();
    let attente = |nom: &'a str, cours: &'a str| if a.occupe { cours } else { nom };
    c = match v {
        Vue::Creer => c
            .push(titre("Ton trousseau"))
            .push(centre("Tous tes mots de passe au même endroit, chiffrés sur ton PC. Un seul à retenir : celui de ta session.".into()))
            .push(case(a, "Mot de passe de ta session", &a.mot, &SAISIE, Message::Mot, Message::Cree))
            .push(large(Fond::Plein, attente("Créer mon trousseau", "Je prépare ton trousseau…"), pret.then_some(Message::Cree)))
            .push(large(Fond::Nu, "J'ai déjà un trousseau", (!a.occupe).then_some(Message::ChoisitCopie))),
        Vue::Verrou if a.usb && !a.cle_la => c
            .push(titre("Branche ta clé USB"))
            .push(centre("C'est elle, avec ton mot de passe, qui ouvre ton trousseau.".into()))
            .push(large(Fond::Plein, "C'est fait", Some(Message::RegardeCle)))
            .push(large(Fond::Nu, "J'ai perdu ma clé", Some(Message::VersSecours))),
        Vue::Verrou => c
            .push(titre(if a.usb { "Ta clé est là" } else { "Ton trousseau est fermé" }))
            .push(case(a, "Mot de passe de ta session", &a.mot, &SAISIE, Message::Mot, Message::Ouvre))
            .push(large(Fond::Plein, attente("Ouvrir", "J'ouvre…"), pret.then_some(Message::Ouvre)))
            .push(large(Fond::Nu, "Mot de passe changé ou oublié ?", Some(Message::VersSecours))),
        Vue::Secours(_) => c
            .push(titre("Rouvrir ton trousseau"))
            .push(case(a, "Mot de passe de ta session, celui d'aujourd'hui", &a.mot, &SAISIE, Message::Mot, Message::Secourt))
            .push(case(a, "Ton code de secours, ou ton ancien mot de passe", &a.autre, &SECONDE, Message::Autre, Message::Secourt))
            .push(large(Fond::Plein, attente("Ouvrir", "J'ouvre…"), (pret && !a.autre.is_empty()).then_some(Message::Secourt)))
            .push(large(Fond::Nu, "Retour", Some(Message::VersVerrou))),
        Vue::Perdu => c
            .push(titre("Ton trousseau n'est plus là"))
            .push(centre(format!("Il devrait être ici : {}. Il a peut-être été déplacé ou effacé. Prends-le là où il est, ou dans une de tes copies.", coffre::chemin().display()).into()))
            .push(large(Fond::Plein, "Choisir le fichier", Some(Message::ChoisitCopie))),
        Vue::Code | Vue::Ouvert => c
            .push(titre("Ton code de secours"))
            .push(centre("Écris-le sur un papier, à garder loin du PC. Il rouvre ton trousseau si tu oublies le mot de passe de ta session, ou sur un autre appareil. Personne ne pourra te le redonner.".into()))
            .push(code_en_groupes(a.code.as_ref()))
            .push(toggler(a.note).label("Je l'ai écrit sur papier".to_owned()).on_toggle(Message::Note).spacing(12))
            .push(large(Fond::Plein, "Ouvrir mon trousseau", a.note.then_some(Message::CodeEcrit))),
    };
    if let Some(s) = &a.souci {
        c = c.push(alerte(s));
    }
    let haut = poignee(container(fermer(a)).align_right(Length::Fill).padding([0, 12]));
    column::with_capacity(2).push(haut).push(container(c).center(Length::Fill).padding(iced_padding(0., 0., 54., 0.))).into()
}

fn iced_padding(top: f32, right: f32, bottom: f32, left: f32) -> cosmic::iced::Padding {
    cosmic::iced::Padding { top, right, bottom, left }
}

fn large<'a>(fond: Fond, nom: &'a str, m: Option<Message>) -> E<'a> {
    let t = text(nom).size(15.).font(Font { weight: if fond == Fond::Nu { Weight::Normal } else { Weight::Semibold }, ..cosmic::font::default() });
    button::custom(container(t).center(Length::Fill)).width(Length::Fill).height(44.).padding(0).class(bouton(fond, 12.)).on_press_maybe(m).into()
}

fn alerte(t: &str) -> E<'_> {
    let c = row::with_capacity(2).push(dessin(Dessin::Attention, 20)).push(container(phrase(t, 14., Encre::Forte)).width(Length::Fill)).spacing(12).align_y(Alignment::Center);
    container(c)
        .padding([12, 16])
        .width(Length::Fill)
        .class(theme::Container::custom(|t| {
            let c: Color = t.cosmic().warning_color().into();
            container::Style { icon_color: Some(c), background: Some(Background::Color(voile(c, 0.13))), border: Border { radius: 12.0.into(), width: 1., color: voile(c, 0.4) }, ..Default::default() }
        }))
        .into()
}

fn code_en_groupes<'a>(code: Option<&Secret>) -> E<'a> {
    let groupes: Vec<String> = code.map(|c| c.split('-').map(str::to_owned).collect()).unwrap_or_default();
    let ligne = |g: &[String]| {
        g.iter()
            .fold(row::with_capacity(4).spacing(10), |l, g| {
                let t = text(g.clone()).size(20.).font(Font { weight: Weight::Semibold, ..cosmic::font::mono() });
                l.push(container(t).center_x(Length::Fixed(94.)).padding([10, 0]).class(theme::Container::custom(verre)))
            })
            .into()
    };
    column::with_children(groupes.chunks(4).map(ligne).collect::<Vec<E>>()).spacing(10).into()
}

// ---------------------------------------------------------------- ouvert

fn ouvert(a: &Appli) -> E<'_> {
    let droite: E = match (a.page, &a.edition) {
        (_, Some(e)) => edition(a, e),
        (Page::Sante, _) => sante(a),
        (Page::Reglages, _) => reglages(a),
        // Rien encore : la place va à l'accueil.
        (Page::Tous, _) if a.fiches.iter().all(|f| f.jete) && a.recherche.is_empty() => vide(a),
        _ => return row::with_capacity(5).push(menu(a)).push(debout()).push(liste(a)).push(debout()).push(detail(a)).into(),
    };
    if a.edition.is_some() && !matches!(a.page, Page::Sante | Page::Reglages) {
        return row::with_capacity(5).push(menu(a)).push(debout()).push(liste(a)).push(debout()).push(droite).into();
    }
    row::with_capacity(3).push(menu(a)).push(debout()).push(droite).into()
}

/// Un filet vertical entre deux colonnes.
fn debout<'a>() -> E<'a> {
    container(Space::new().width(1.).height(Length::Fill))
        .height(Length::Fill)
        .class(theme::Container::custom(|t| container::Style { background: Some(Background::Color(voile(encre(t), 0.08))), ..Default::default() }))
        .into()
}

fn menu(a: &Appli) -> E<'_> {
    let compte = |p: Page| a.fiches.iter().filter(|f| a.dans(p, f)).count();
    let ligne = |p: Page, d: Dessin, nom: &'static str, n: usize| -> E<'_> {
        let ici = a.page == p && a.recherche.is_empty();
        let c = row::with_capacity(3)
            .push(dessin(d, 19))
            .push(container(mot(nom, 14.5, if ici { Weight::Semibold } else { Weight::Normal }, Encre::Forte)).width(Length::Fill))
            .push_maybe((n > 0).then(|| mot(n.to_string(), 12.5, Weight::Normal, Encre::Pale)))
            .spacing(11)
            .align_y(Alignment::Center);
        button::custom(container(c).center_y(Length::Fill)).width(Length::Fill).height(38.).padding([0, 11]).class(bouton(Fond::Ligne(ici), PETIT)).on_press(Message::Page(p)).into()
    };
    let haut = row::with_capacity(2).push(logo(30)).push(mot("Trousseau", 17., Weight::Semibold, Encre::Forte)).spacing(10).align_y(Alignment::Center);
    let titre = |t: &'static str| container(mot(t, 12., Weight::Semibold, Encre::Pale)).padding(iced_padding(14., 0., 4., 11.));
    let mut c = column::with_capacity(16)
        .push(ligne(Page::Tous, Dessin::Tous, "Tout", compte(Page::Tous)))
        .push(ligne(Page::Favoris, Dessin::Etoile, "Favoris", compte(Page::Favoris)))
        .push(ligne(Page::Codes, Dessin::Code, "Codes A2F", compte(Page::Codes)))
        .push(titre("Rangés par sorte"));
    for (g, nom) in [(Genre::Compte, "Comptes"), (Genre::Wifi, "Wi-Fi"), (Genre::Carte, "Cartes"), (Genre::Note, "Notes")] {
        c = c.push(ligne(Page::Genre(g), dessin_du_genre(g), nom, compte(Page::Genre(g))));
    }
    c = c
        .push(titre("Entretien"))
        .push(ligne(Page::Sante, Dessin::Sante, "Santé", 0))
        .push(ligne(Page::Corbeille, Dessin::Corbeille, "Corbeille", compte(Page::Corbeille)))
        .push(ligne(Page::Reglages, Dessin::Reglages, "Réglages", 0))
        .push(Space::new().height(Length::Fill))
        .push_maybe(a.copie.as_ref().map(|e| {
            let (t, e) = match e {
                Ok(true) => ("Clé USB à jour", Encre::Bon),
                Ok(false) => ("Je mets ta clé à jour…", Encre::Pale),
                Err(_) => ("Clé USB pas à jour", Encre::Alerte),
            };
            let l = row::with_capacity(2).push(dessin(Dessin::Cle, 16)).push(mot(t, 12.5, Weight::Normal, e)).spacing(9).align_y(Alignment::Center);
            // Un clic redit pourquoi.
            let quoi = a.copie.as_ref().and_then(|c| c.as_ref().err()).map(|e| Message::Avis(Err(e.clone())));
            container(button::custom(l).padding([5, 11]).class(bouton(Fond::Nu, PETIT)).on_press_maybe(quoi)).padding(iced_padding(0., 0., 7., 0.))
        }))
        .push(action(Fond::Verre, Some(Dessin::Cadenas), "Verrouiller", Some(Message::Verrouille)));
    column::with_capacity(2)
        .push(poignee(container(haut).padding([0, 20])))
        .push(container(c.spacing(1)).padding(iced_padding(4., 12., 14., 12.)).height(Length::Fill))
        .width(Length::Fixed(216.))
        .into()
}

fn liste(a: &Appli) -> E<'_> {
    let v = a.visibles();
    let cherche = text_input::search_input("Chercher", &a.recherche).id(RECHERCHE.clone()).on_input(Message::Cherche).on_submit(|_| Message::Entree).width(Length::Fill);
    let cherche = if a.recherche.is_empty() { cherche } else { cherche.on_clear(Message::Cherche(String::new())) };
    let haut = row::with_capacity(2)
        .push(cherche)
        .push(rond(Dessin::Plus, "Ajouter", Message::Nouvelle(if let Page::Genre(g) = a.page { g } else { Genre::Compte })))
        .spacing(6)
        .align_y(Alignment::Center);
    let mut c = column::with_capacity(v.len() + 1).spacing(3);
    if v.is_empty() {
        let t = if !a.recherche.is_empty() {
            "Rien ne porte ce nom."
        } else {
            match a.page {
                Page::Corbeille => "La corbeille est vide.",
                Page::Favoris => "Touche l'étoile d'une fiche pour la garder ici.",
                Page::Codes => "Aucun compte n'a encore de code à six chiffres.",
                _ => "Rien ici pour l'instant.",
            }
        };
        c = c.push(container(phrase(t, 14., Encre::Pale)).padding([18, 12]));
    }
    for f in v {
        c = c.push(ligne(a, f));
    }
    let bas = (a.page == Page::Corbeille && a.recherche.is_empty() && a.fiches.iter().any(|f| f.jete))
        .then(|| container(action(Fond::Verre, Some(Dessin::Corbeille), "Vider la corbeille", Some(Message::ViderCorbeille))).padding(12));
    column::with_capacity(3)
        .push(poignee(container(haut).padding([0, 12])))
        .push(scrollable(container(c).padding(iced_padding(2., 12., 14., 12.))).id(LISTE.clone()).height(Length::Fill))
        .push_maybe(bas)
        .width(Length::Fixed(304.))
        .into()
}

/// Une ligne de la liste et l'espace qui la suit.
pub const PAS: f32 = 59.;

fn ligne<'a>(a: &Appli, f: &'a Fiche) -> E<'a> {
    let ici = a.choisie.as_ref() == Some(&f.id) && a.edition.as_ref().is_none_or(|e| !e.fiche.id.is_empty());
    let dessous = match f.genre {
        _ if !f.nom.is_empty() => f.nom.as_str(),
        Genre::Carte => "Carte",
        Genre::Note => "Note",
        Genre::Wifi => "Réseau Wi-Fi",
        Genre::Compte if f.adresse.is_empty() => "Compte",
        Genre::Compte => f.adresse.as_str(),
    };
    let textes = column::with_capacity(2).push(mot(f.titre.as_str(), 14.5, Weight::Semibold, Encre::Forte)).push(mot(dessous, 12.5, Weight::Normal, Encre::Douce)).spacing(1).width(Length::Fill);
    let bout: Option<E> = if a.page == Page::Codes {
        Totp::lit(&f.otp).map(|t| mot(groupe(&t.maintenant()), 15., Weight::Semibold, Encre::Accent))
    } else {
        f.favori.then(|| dessin(Dessin::EtoilePleine, 13).into())
    };
    let c = row::with_capacity(3).push(visage(f, 38.)).push(textes).push_maybe(bout).spacing(11).align_y(Alignment::Center);
    button::custom(container(c).center_y(Length::Fill)).width(Length::Fill).height(56.).padding([0, 9]).class(bouton(Fond::Ligne(ici), 12.)).on_press(Message::Choisit(f.id.clone())).into()
}

/// « 123 456 »
fn groupe(t: &str) -> String {
    let m = t.len() / 2;
    format!("{} {}", &t[..m], &t[m..])
}

// ---------------------------------------------------------------- une fiche

fn detail(a: &Appli) -> E<'_> {
    let Some(f) = a.fiche() else { return vide(a) };
    let outils = row::with_capacity(4).spacing(4).align_y(Alignment::Center);
    let outils = if f.jete {
        outils.push(action(Fond::Verre, Some(Dessin::Retour), "Reprendre", Some(Message::Reprend(f.id.clone()))))
    } else {
        outils
            .push(rond(if f.favori { Dessin::EtoilePleine } else { Dessin::Etoile }, if f.favori { "Retirer des favoris" } else { "Mettre en favori" }, Message::Favori(f.id.clone())))
            .push(rond(Dessin::Crayon, "Modifier", Message::Modifie))
            .push(rond(Dessin::Corbeille, "Mettre à la corbeille", Message::Jette(f.id.clone())))
    };
    let haut = poignee(container(outils.push(fermer(a))).align_right(Length::Fill).padding([0, 12]));
    let site = sites::a_ouvrir(&f.adresse);
    let mut titre = column::with_capacity(2).push(mot(f.titre.as_str(), 25., Weight::Semibold, Encre::Forte)).spacing(3).width(Length::Fill);
    titre = titre.push(mot(
        match f.genre {
            Genre::Compte if site.is_some() => sites::hote(&f.adresse),
            Genre::Compte => "Compte".into(),
            Genre::Wifi => "Réseau Wi-Fi".into(),
            Genre::Carte => "Carte".into(),
            Genre::Note => "Note".into(),
        },
        14.,
        Weight::Normal,
        Encre::Douce,
    ));
    let tete = row::with_capacity(3)
        .push(visage(f, 68.))
        .push(titre)
        .push_maybe(site.map(|s| action(Fond::Verre, Some(Dessin::Ouvre), "Ouvrir le site", Some(Message::Visite(s)))))
        .spacing(18)
        .align_y(Alignment::Center);
    let mut c = column::with_capacity(8).push(tete).spacing(16);

    if let Some(t) = Totp::lit(&f.otp).filter(|_| !f.jete) {
        c = c.push(code_vivant(&t));
    }
    let mut champs: Vec<E> = Vec::new();
    let nom = match f.genre {
        Genre::Carte => "Nom sur la carte",
        _ => "Identifiant",
    };
    if !f.nom.is_empty() {
        champs.push(champ(a, nom, &Secret(f.nom.clone()), false, true));
    }
    if !f.mot.is_empty() {
        champs.push(champ(a, "Mot de passe", &f.mot, true, true));
    }
    // Une carte se lit dans l'ordre où elle est écrite, pas dans celui du fichier.
    let place = |n: &str| ["Numéro", "Expiration", "Cryptogramme", "Code secret"].iter().position(|x| *x == n).unwrap_or(9);
    let mut autres: Vec<_> = f.autres.iter().collect();
    autres.sort_by_key(|x| place(&x.nom));
    for x in autres {
        champs.push(champ(a, &x.nom, &x.valeur, x.cache, true));
    }
    if !f.adresse.is_empty() {
        champs.push(champ(a, "Adresse", &Secret(f.adresse.clone()), false, false));
    }
    if !champs.is_empty() {
        let n = champs.len();
        let mut k = column::with_capacity(2 * n);
        for (i, x) in champs.into_iter().enumerate() {
            if i > 0 {
                k = k.push(filet());
            }
            k = k.push(x);
        }
        c = c.push(carte(k));
    }
    if !f.note.is_empty() {
        let n = column::with_capacity(2).push(mot("Note", 12.5, Weight::Normal, Encre::Pale)).push(text(f.note.0.as_str()).size(14.5).line_height(LineHeight::Relative(1.5))).spacing(5);
        c = c.push(carte(container(n).padding([13, 16])));
    }
    if !f.pieces.is_empty() {
        c = c.push(phrase(format!("Fichiers joints avec KeePassXC : {}", f.pieces.join(", ")), 13., Encre::Pale));
    }
    if !f.anciens.is_empty() {
        let ouvert = a.montres.contains("anciens");
        let mut k = column::with_capacity(f.anciens.len() + 1).push(
            button::custom(container(mot(if ouvert { "Cacher les anciens mots de passe".into() } else { format!("Anciens mots de passe ({})", f.anciens.len()) }, 13.5, Weight::Normal, Encre::Douce)).center_y(Length::Fill))
                .height(40.)
                .padding([0, 16])
                .width(Length::Fill)
                .class(bouton(Fond::Nu, COIN))
                .on_press(Message::Montre("anciens".into())),
        );
        if ouvert {
            for (quand, m) in &f.anciens {
                k = k.push(filet()).push(champ(a, &format!("Choisi le {}", date(*quand)), m, true, false));
            }
        }
        c = c.push(carte(k));
    }
    if f.modifie > 0 {
        c = c.push(mot(format!("Modifiée le {}", date(f.modifie)), 12.5, Weight::Normal, Encre::Pale));
    }
    column::with_capacity(2).push(haut).push(scrollable(container(c).padding(iced_padding(4., 28., 28., 28.))).height(Length::Fill)).width(Length::Fill).into()
}

fn champ<'a>(a: &Appli, nom: &str, s: &Secret, cache: bool, colle: bool) -> E<'a> {
    let montre = !cache || a.montres.contains(nom);
    let valeur: E = if !cache {
        text(s.0.clone()).size(15.5).wrapping(Wrapping::Glyph).into()
    } else if montre {
        secret_montre(s, 16.)
    } else {
        // Toujours douze points : la longueur aussi se devine à l'écran.
        mot("••••••••••••", 16., Weight::Normal, Encre::Forte)
    };
    let textes = column::with_capacity(2).push(mot(nom.to_owned(), 12.5, Weight::Normal, Encre::Pale)).push(valeur).spacing(3).width(Length::Fill);
    let boutons = row::with_capacity(3)
        .push_maybe(cache.then(|| rond(if montre { Dessin::OeilFerme } else { Dessin::Oeil }, if montre { "Cacher" } else { "Montrer" }, Message::Montre(nom.to_owned()))))
        .push_maybe(colle.then(|| rond(Dessin::Colle, "Écrire dans la fenêtre d'avant", Message::Colle(s.clone()))))
        .push(rond(Dessin::Copie, "Copier", Message::Copie(nom.to_owned(), s.clone())))
        .spacing(2);
    container(row::with_capacity(2).push(textes).push(boutons).spacing(10).align_y(Alignment::Center)).padding(iced_padding(11., 10., 11., 16.)).into()
}

fn code_vivant<'a>(t: &Totp) -> E<'a> {
    let c = t.maintenant();
    let (reste, secondes) = t.reste();
    let presse = secondes <= 5;
    let rond_ = stack(vec![
        cosmic::widget::determinate_circular(reste).size(44.).bar_height(3.5).into(),
        container(mot(secondes.to_string(), 13.5, Weight::Semibold, if presse { Encre::Alerte } else { Encre::Douce })).center(Length::Fixed(44.)).into(),
    ]);
    let chiffres = text(groupe(&c)).size(32.).font(Font { weight: Weight::Semibold, ..cosmic::font::mono() }).class(couleur(if presse { Encre::Alerte } else { Encre::Accent }));
    let textes = column::with_capacity(2).push(mot("Code A2F, à six chiffres", 12.5, Weight::Normal, Encre::Pale)).push(chiffres).width(Length::Fill);
    let s = Secret(c);
    let l = row::with_capacity(4)
        .push(rond_)
        .push(textes)
        .push(rond(Dessin::Colle, "Écrire dans la fenêtre d'avant", Message::Colle(s.clone())))
        .push(rond(Dessin::Copie, "Copier", Message::Copie("Code".into(), s)))
        .spacing(14)
        .align_y(Alignment::Center);
    container(l)
        .padding(iced_padding(13., 10., 13., 16.))
        .width(Length::Fill)
        .class(theme::Container::custom(|t| {
            let a = accent(t);
            container::Style {
                background: Some(Background::Gradient(Gradient::Linear(Linear::new(Radians(1.9)).add_stop(0., voile(a, 0.20)).add_stop(1., voile(a, 0.06))))),
                border: Border { radius: COIN.into(), width: 1., color: voile(a, 0.30) },
                ..Default::default()
            }
        }))
        .into()
}

fn vide(a: &Appli) -> E<'_> {
    let haut = poignee(container(fermer(a)).align_right(Length::Fill).padding([0, 12]));
    let premier = a.fiches.iter().all(|f| f.jete) && a.page != Page::Corbeille && a.recherche.is_empty();
    let c: E = if premier {
        let pas = |d, t: &'static str, s: &'static str, m| -> E<'_> {
            let c = row::with_capacity(2)
                .push(dessin(d, 24))
                .push(column::with_capacity(2).push(mot(t, 15., Weight::Semibold, Encre::Forte)).push(phrase(s, 13.5, Encre::Douce)).spacing(2).width(Length::Fill))
                .spacing(16)
                .align_y(Alignment::Center);
            button::custom(c).width(Length::Fill).padding([14, 18]).class(bouton(Fond::Verre, COIN)).on_press(m).into()
        };
        column::with_capacity(5)
            .push(mot("Bienvenue dans ton trousseau", 23., Weight::Semibold, Encre::Forte))
            .push(phrase("Il est prêt. Par où commencer ?", 14.5, Encre::Douce))
            .push(Space::new().height(4.))
            .push(pas(Dessin::Import, "Ranger ceux que tu as déjà", "Firefox, Chrome, Edge, iPhone, Bitwarden, Keeper et d'autres", Message::Importe))
            .push(pas(Dessin::Plus, "Ajouter un compte", "Avec un mot de passe solide fabriqué pour toi", Message::Nouvelle(Genre::Compte)))
            .push(pas(Dessin::Lien, "Relier Firefox", "Tes mots de passe s'y remplissent et s'y enregistrent tout seuls", Message::Page(Page::Reglages)))
            .spacing(12)
            .max_width(460.)
            .into()
    } else {
        column::with_capacity(2).push(logo(72)).push(mot("Choisis une fiche", 15., Weight::Normal, Encre::Pale)).spacing(14).align_x(Alignment::Center).into()
    };
    column::with_capacity(2).push(haut).push(container(c).center(Length::Fill).padding(iced_padding(0., 28., 54., 28.))).width(Length::Fill).into()
}

// ---------------------------------------------------------------- modifier

fn edition<'a>(a: &'a Appli, e: &'a Edition) -> E<'a> {
    let f = &e.fiche;
    let neuve = f.id.is_empty();
    let outils = row::with_capacity(3)
        .push(container(mot(if neuve { "Nouvelle fiche" } else { "Modifier la fiche" }, 17., Weight::Semibold, Encre::Forte)).width(Length::Fill))
        .push(action(Fond::Verre, None, "Annuler", Some(Message::Annule)))
        .push(action(Fond::Plein, None, if a.occupe { "J'enregistre…" } else { "Enregistrer" }, (!a.occupe).then_some(Message::Garde)))
        .spacing(8)
        .align_y(Alignment::Center);
    let haut = poignee(container(outils).padding(iced_padding(0., 14., 0., 28.)));
    let saisie = |nom: &'static str, invite: &'static str, v: &'a str, c: Champ| -> E<'a> {
        let i = text_input::text_input(invite, v).padding([9, 12]).on_input(move |t| Message::Ecrit(c, t)).on_submit(|_| Message::Garde).size(15.).width(Length::Fill);
        let i = if c == Champ::Titre { i.id(SAISIE.clone()) } else { i };
        column::with_capacity(2).push(mot(nom, 13., Weight::Normal, Encre::Douce)).push(i).spacing(6).into()
    };
    let cachee = |nom: &'static str, invite: &'static str, v: &'a str, c: Champ| -> E<'a> {
        let i = cache_input(a, invite, v).on_input(move |t| Message::Ecrit(c, t)).on_submit(|_| Message::Garde).size(15.).width(Length::Fill);
        column::with_capacity(2).push(mot(nom, 13., Weight::Normal, Encre::Douce)).push(i).spacing(6).into()
    };
    let mut c = column::with_capacity(10).spacing(18);
    if neuve {
        let sortes = Genre::TOUS.into_iter().fold(row::with_capacity(4).spacing(8), |l, g| {
            let nom = match g {
                Genre::Compte => "Compte",
                Genre::Wifi => "Wi-Fi",
                Genre::Carte => "Carte",
                Genre::Note => "Note",
            };
            l.push(action(if g == f.genre { Fond::Plein } else { Fond::Verre }, Some(dessin_du_genre(g)), nom, Some(Message::Nouvelle(g))))
        });
        c = c.push(sortes);
    }
    c = c.push(saisie(
        "Nom",
        match f.genre {
            Genre::Compte => "Steam, banque, impôts…",
            Genre::Wifi => "Maison",
            Genre::Carte => "Carte bleue",
            Genre::Note => "Coffre du grenier",
        },
        &f.titre,
        Champ::Titre,
    ));
    let mot_de_passe = |c: cosmic::widget::Column<'a, Message, Theme>| {
        let l = row::with_capacity(2)
            .push(container(cachee("Mot de passe", "", &f.mot.0, Champ::Mot)).width(Length::Fill))
            .push(action(if e.fabrique { Fond::Plein } else { Fond::Verre }, Some(Dessin::De), "Fabriquer", Some(Message::Fabrique)))
            .spacing(8)
            .align_y(Alignment::End);
        c.push(l).push_maybe(e.fabrique.then(|| atelier(e)))
    };
    c = match f.genre {
        Genre::Compte => {
            let c = c.push(saisie("Identifiant", "Ton adresse e-mail ou ton pseudo", &f.nom, Champ::Nom));
            let qr = row::with_capacity(2)
                .push(container(cachee("Code A2F, à six chiffres", "Le secret donné par le site", &e.otp, Champ::Otp)).width(Length::Fill))
                .push(action(Fond::Verre, Some(Dessin::Cadre), "Lire le QR code", Some(Message::LitQr)))
                .spacing(8)
                .align_y(Alignment::End);
            mot_de_passe(c).push(saisie("Adresse du site", "exemple.fr", &f.adresse, Champ::Adresse)).push(qr)
        }
        Genre::Wifi => mot_de_passe(c),
        Genre::Carte => {
            let deux = row::with_capacity(3)
                .push(container(saisie("Expire", "MM/AA", f.autre("Expiration"), Champ::Expire)).width(Length::Fill))
                .push(container(cachee("Cryptogramme", "3 chiffres", f.autre("Cryptogramme"), Champ::Cryptogramme)).width(Length::Fill))
                .push(container(cachee("Code secret", "", f.autre("Code secret"), Champ::Pin)).width(Length::Fill))
                .spacing(10);
            c.push(cachee("Numéro", "", f.autre("Numéro"), Champ::Numero)).push(saisie("Nom sur la carte", "", &f.nom, Champ::Nom)).push(deux)
        }
        Genre::Note => c,
    };
    c = c.push(saisie("Note", "Ce que tu veux retenir", &f.note.0, Champ::Note));
    column::with_capacity(2).push(haut).push(scrollable(container(c).padding(iced_padding(10., 28., 28., 28.))).height(Length::Fill)).width(Length::Fill).into()
}

/// Fabriquer un mot de passe.
fn atelier(e: &Edition) -> E<'_> {
    let r = e.recette;
    let choix = |ici: bool, nom: &'static str, m: bool| action(if ici { Fond::Plein } else { Fond::Verre }, None, nom, Some(Message::Tire(crate::hasards::Recette { mots: m, ..r })));
    let mut c = column::with_capacity(5).spacing(14).push(
        row::with_capacity(4)
            .push(choix(!r.mots, "Au hasard", false))
            .push(choix(r.mots, "Facile à taper", true))
            .push(Space::new().width(Length::Fill))
            .push(action(Fond::Verre, Some(Dessin::De), "Un autre", Some(Message::Tire(r))))
            .spacing(8),
    );
    c = c.push(container(secret_montre(&e.fiche.mot, 17.)).padding([4, 0]));
    let regle: E = if r.mots {
        row::with_capacity(2).push(mot(format!("{} mots", r.nombre), 14., Weight::Normal, Encre::Forte)).push(slider(4..=8, r.nombre as u8, move |n| Message::Tire(crate::hasards::Recette { nombre: n.into(), ..r }))).spacing(16).align_y(Alignment::Center).into()
    } else {
        row::with_capacity(2)
            .push(container(mot(format!("{} signes", r.longueur), 14., Weight::Normal, Encre::Forte)).width(Length::Fixed(76.)))
            .push(slider(8..=64, r.longueur as u8, move |n| Message::Tire(crate::hasards::Recette { longueur: n.into(), ..r })))
            .spacing(16)
            .align_y(Alignment::Center)
            .into()
    };
    c = c.push(regle);
    if !r.mots {
        c = c.push(
            row::with_capacity(2)
                .push(toggler(r.chiffres).label("Chiffres".to_owned()).on_toggle(move |x| Message::Tire(crate::hasards::Recette { chiffres: x, ..r })).spacing(10))
                .push(toggler(r.signes).label("Signes (!, #, ?)".to_owned()).on_toggle(move |x| Message::Tire(crate::hasards::Recette { signes: x, ..r })).spacing(10))
                .spacing(26),
        );
    }
    c = c.push(jauge(r.force()));
    carte(container(c).padding(16))
}

fn niveau(bits: f64) -> (&'static str, Encre) {
    match bits {
        b if b < 35. => ("Se devine vite", Encre::Mal),
        b if b < FAIBLE => ("Trop faible", Encre::Alerte),
        b if b < 75. => ("Correct", Encre::Accent),
        b if b < 100. => ("Solide", Encre::Bon),
        _ => ("Très solide", Encre::Bon),
    }
}

fn jauge<'a>(bits: f64) -> E<'a> {
    let (nom, e) = niveau(bits);
    let part = (bits / 120.).clamp(0.04, 1.) as f32;
    row::with_capacity(2).push(container(cosmic::widget::determinate_linear(part).width(Length::Fill).girth(5.)).width(Length::Fill)).push(mot(nom, 13., Weight::Semibold, e)).spacing(14).align_y(Alignment::Center).into()
}

// ---------------------------------------------------------------- la santé

fn page<'a>(a: &Appli, titre: &'a str, dessous: &'a str, c: impl Into<E<'a>>) -> E<'a> {
    let haut = poignee(container(fermer(a)).align_right(Length::Fill).padding([0, 12]));
    let c = column::with_capacity(4).push(mot(titre, 25., Weight::Semibold, Encre::Forte)).push(phrase(dessous, 14.5, Encre::Douce)).push(Space::new().height(8.)).push(c).spacing(6).max_width(720.);
    let c = container(container(c).center_x(Length::Fill)).padding(iced_padding(4., 36., 28., 36.));
    column::with_capacity(2).push(haut).push(scrollable(c).height(Length::Fill)).width(Length::Fill).into()
}

fn sante(a: &Appli) -> E<'_> {
    let vifs: Vec<&Fiche> = a.fiches.iter().filter(|f| !f.jete && !f.mot.is_empty() && f.genre != Genre::Note).collect();
    let mut fois: HashMap<&str, usize> = HashMap::new();
    for f in &vifs {
        *fois.entry(&f.mot).or_default() += 1;
    }
    let mut soucis: Vec<(u8, &Fiche, String, Encre)> = Vec::new();
    for f in &vifs {
        let n = fois[&*f.mot];
        let force = a.forces.get(&f.mot).copied();
        if force.is_some_and(|b| b < FAIBLE) {
            let (nom, e) = niveau(force.unwrap_or_default());
            soucis.push((0, f, nom.into(), e));
        } else if n > 1 {
            soucis.push((1, f, format!("Sert {n} fois"), Encre::Alerte));
        }
    }
    soucis.sort_by(|a, b| (a.0, &a.1.titre).cmp(&(b.0, &b.1.titre)));
    let faibles = soucis.iter().filter(|s| s.0 == 0).count();
    let doubles = vifs.iter().filter(|f| fois[&*f.mot] > 1).count();
    let codes = a.fiches.iter().filter(|f| !f.jete && !f.otp.is_empty()).count();
    let mesure = !vifs.is_empty() && !vifs.iter().all(|f| a.forces.contains_key(&f.mot));
    let tuile = |n: usize, nom: &'static str, e: Encre| -> E<'_> {
        let c = column::with_capacity(2).push(mot(n.to_string(), 32., Weight::Semibold, e)).push(mot(nom, 13.5, Weight::Normal, Encre::Douce)).spacing(2);
        carte(container(c).padding([14, 18]))
    };
    let tuiles = row::with_capacity(3)
        .push(tuile(faibles, "faciles à deviner", if faibles > 0 { Encre::Mal } else { Encre::Bon }))
        .push(tuile(doubles, "utilisés plusieurs fois", if doubles > 0 { Encre::Alerte } else { Encre::Bon }))
        .push(tuile(codes, "protégés par un code", Encre::Accent))
        .spacing(12);
    let mut c = column::with_capacity(4).push(tuiles).spacing(14);
    if mesure {
        c = c.push(mot("Je mesure tes mots de passe…", 14., Weight::Normal, Encre::Pale));
    } else if soucis.is_empty() {
        let t = if vifs.is_empty() { "Rien à regarder pour l'instant." } else { "Tout va bien : aucun mot de passe faible, aucun en double." };
        c = c.push(carte(container(row::with_capacity(2).push(dessin(Dessin::Sante, 24)).push(phrase(t, 14.5, Encre::Forte)).spacing(14).align_y(Alignment::Center)).padding([16, 18])));
    } else {
        let mut k = column::with_capacity(2 * soucis.len());
        for (i, (_, f, nom, e)) in soucis.into_iter().enumerate() {
            if i > 0 {
                k = k.push(filet());
            }
            let l = row::with_capacity(3)
                .push(visage(f, 36.))
                .push(column::with_capacity(2).push(mot(f.titre.as_str(), 14.5, Weight::Semibold, Encre::Forte)).push(mot(f.nom.as_str(), 12.5, Weight::Normal, Encre::Douce)).width(Length::Fill))
                .push(mot(nom, 13.5, Weight::Semibold, e))
                .spacing(12)
                .align_y(Alignment::Center);
            k = k.push(button::custom(l).width(Length::Fill).padding([10, 16]).class(bouton(Fond::Nu, COIN)).on_press(Message::Choisit(f.id.clone())));
        }
        c = c.push(carte(k));
        c = c.push(phrase("Commence par ta messagerie et ta banque : change le mot de passe sur leur site, avec un neuf fabriqué ici.", 13.5, Encre::Pale));
    }
    page(a, "Santé", "Tout est regardé sur ton PC. Rien ne part sur Internet.", c)
}

// ---------------------------------------------------------------- les réglages

fn reglages(a: &Appli) -> E<'_> {
    let ligne = |d: Dessin, t: &'static str, s: String, b: E<'static>| -> E<'_> {
        let l = row::with_capacity(3)
            .push(dessin(d, 22))
            .push(column::with_capacity(2).push(mot(t, 15., Weight::Semibold, Encre::Forte)).push(phrase(s, 13.5, Encre::Douce)).spacing(2).width(Length::Fill))
            .push(b)
            .spacing(16)
            .align_y(Alignment::Center);
        container(l).padding([14, 18]).into()
    };
    let firefox = if navigateur::relie() {
        "Relié. Sur une page de connexion, clique sur l'icône verte dans la case.".to_owned()
    } else {
        "Dans Firefox, clique sur l'icône KeePassXC en haut à droite, puis sur « Se connecter ». Je te demanderai ton accord ici.".to_owned()
    };
    let verrou = Attente::TOUTES.into_iter().fold(row::with_capacity(3).spacing(6), |l, x| l.push(action(if a.attente == x { Fond::Plein } else { Fond::Verre }, None, x.nom(), Some(Message::Attend(x)))));
    let c = column::with_capacity(11)
        .push(ligne(Dessin::Lien, "Firefox", firefox, Space::new().into()))
        .push(filet())
        .push(ligne(Dessin::Import, "Ranger des mots de passe", "Depuis un navigateur, l'iPhone ou un autre gestionnaire : le fichier CSV qu'ils savent exporter, ou un fichier KeePass.".into(), action(Fond::Verre, None, "Choisir", (!a.occupe).then_some(Message::Importe))))
        .push(filet())
        .push(ligne(Dessin::Cadenas, "Verrouillage", "Quand ton trousseau se ferme tout seul.".into(), verrou.into()))
        .push(filet())
        .push(ligne(
            Dessin::Cle,
            "Clé USB",
            if a.usb { "La brancher fait apparaître ton trousseau, la retirer le verrouille. Une deuxième clé peut servir de rechange.".into() } else { "Branche ta clé, et ton trousseau apparaît. Elle l'ouvre aussi sur un autre PC. Si tu la perds, ton code de secours ouvre toujours.".into() },
            if a.usb {
                row::with_capacity(2).push(action(Fond::Verre, None, "Préparer", Some(Message::AjouteUsb))).push(action(Fond::Verre, None, "Ne plus demander", Some(Message::RetireUsb))).spacing(6).into()
            } else {
                action(Fond::Verre, None, "Préparer", Some(Message::AjouteUsb))
            },
        ))
        .push(filet())
        .push(ligne(Dessin::Papier, "Code de secours", "Pour le recopier si tu as perdu ton papier.".into(), action(Fond::Verre, None, "Montrer", Some(Message::MontreCode))));
    let ou = format!("Ton trousseau est ici : {}. C'est un fichier KeePass : KeePassXC l'ouvre aussi, avec ton code de secours.", coffre::chemin().display());
    page(a, "Réglages", "", column::with_capacity(2).push(carte(c)).push(phrase(ou, 13., Encre::Pale)).spacing(14))
}

// ---------------------------------------------------------------- les questions

fn dialogue<'a>(a: &'a Appli, d: &'a Dialogue) -> E<'a> {
    let deux = |non: &'a str, fond, oui: &'a str| -> E<'a> {
        row::with_capacity(3)
            .push(Space::new().width(Length::Fill))
            .push(action(Fond::Verre, None, non, Some(Message::Repond(false))))
            .push(action(fond, None, if a.occupe { "Un instant…" } else { oui }, (!a.occupe).then_some(Message::Repond(true))))
            .spacing(8)
            .into()
    };
    let dit = |t: Cow<'a, str>| phrase(t, 14.5, Encre::Douce);
    let mut c = column::with_capacity(6).spacing(16);
    let titre = |t: &'a str| mot(t, 19., Weight::Semibold, Encre::Forte);
    c = match d {
        Dialogue::Relier(_) => c.push(titre("Relier Firefox à ton trousseau ?")).push(dit("Firefox pourra remplir et enregistrer tes mots de passe quand ton trousseau est ouvert. Dis oui seulement si tu viens de cliquer sur « Se connecter » dans Firefox.".into())).push(deux("Non", Fond::Plein, "Relier")),
        Dialogue::ViderCorbeille => c.push(titre("Vider la corbeille ?")).push(dit("Ces fiches seront effacées pour de bon.".into())).push(deux("Annuler", Fond::Danger, "Effacer")),
        Dialogue::EffacerImport(p, bilan) => c
            .push(titre(bilan))
            .push(dit(format!("Le fichier « {} » montre encore tous ces mots de passe en clair. Le mieux est de l'effacer.", p.file_name().unwrap_or_default().to_string_lossy()).into()))
            .push(deux("Le garder", Fond::Plein, "Effacer le fichier")),
        Dialogue::AutreKeepass(_) => c.push(titre("Le mot de passe de ce fichier")).push(case(a, "Mot de passe ou code de secours", &a.autre, &SAISIE, Message::Autre, Message::Repond(true))).push(deux("Annuler", Fond::Plein, "Ranger")),
        Dialogue::AjouterUsb(l) if l.is_empty() => {
            let (t, quoi) = if a.cle_prise {
                ("Cette clé sert à démarrer Givre", "Branche une autre clé. Ou, si tu n'en as plus besoin pour démarrer, formate-la d'abord avec Disques : tout ce qu'elle contient sera effacé.")
            } else {
                ("Branche une clé USB", "Rien n'y est effacé : j'y ajoute seulement de quoi ouvrir ton trousseau.")
            };
            c.push(titre(t)).push(dit(quoi.into())).push(
                row::with_capacity(3)
                    .push(Space::new().width(Length::Fill))
                    .push(action(Fond::Verre, None, "Annuler", Some(Message::Repond(false))))
                    .push(action(Fond::Plein, None, "C'est fait", Some(Message::AjouteUsb)))
                    .spacing(8),
            )
        }
        Dialogue::AjouterUsb(l) => {
            let quoi = if a.occupe {
                "Je prépare ta clé. Laisse-la branchée : ça peut prendre deux minutes la première fois."
            } else if a.phrase {
                "Le mot de passe de ta session est trop simple : quelqu'un qui trouve ta clé finirait par le deviner. Sur un autre PC, tu taperas cette phrase. Écris-la, ou change-la."
            } else {
                "Rien n'y est effacé : j'y ajoute de quoi ouvrir ton trousseau."
            };
            c = c.push(titre(if a.phrase { "Une phrase pour ta clé" } else { "Quelle clé USB ?" })).push(dit(quoi.into()));
            if a.phrase {
                c = c.push(text_input::text_input("Ta phrase", &a.autre).padding([10, 12]).on_input(Message::Autre).on_submit(|_| Message::Entree).width(Length::Fill));
            } else {
                let suite = l.first().filter(|_| l.len() == 1).map_or(Message::Rien, |s| Message::Usb(s.clone()));
                c = c.push(case(a, "Mot de passe de ta session", &a.mot, &SAISIE, Message::Mot, suite)).push(toggler(a.partout).label("Marche aussi sur un autre PC".to_owned()).on_toggle(Message::Partout).spacing(12));
            }
            for s in l {
                let t = row::with_capacity(3)
                    .push(dessin(Dessin::Cle, 20))
                    .push(container(mot(s.nom.as_str(), 15., Weight::Semibold, Encre::Forte)).width(Length::Fill))
                    .push(mot(s.taille.as_str(), 13., Weight::Normal, Encre::Pale))
                    .spacing(12)
                    .align_y(Alignment::Center);
                c = c.push(button::custom(container(t).center_y(Length::Fill)).width(Length::Fill).height(48.).padding([0, 16]).class(bouton(Fond::Verre, 12.)).on_press_maybe((!a.occupe).then(|| Message::Usb(s.clone()))));
            }
            // Une seule clé : un bouton dit comment continuer. Avec plusieurs, on choisit dans la liste.
            let seule = l.first().filter(|_| l.len() == 1).map(|s| {
                let pret = !a.occupe && if a.phrase { !a.autre.trim().is_empty() } else { !a.mot.is_empty() };
                action(Fond::Plein, None, if a.occupe { "Je prépare…" } else { "Préparer" }, pret.then(|| Message::Usb(s.clone())))
            });
            c.push_maybe(a.souci.as_ref().map(|s| alerte(s))).push(
                row::with_capacity(3)
                    .push(Space::new().width(Length::Fill))
                    .push(action(Fond::Verre, None, if a.usb { "Fermer" } else { "Annuler" }, (!a.occupe).then_some(Message::Repond(false))))
                    .push_maybe(seule)
                    .spacing(8),
            )
        }
        Dialogue::RetirerUsb => c.push(titre("Ne plus demander la clé USB")).push(case(a, "Mot de passe de ta session", &a.mot, &SAISIE, Message::Mot, Message::Repond(true))).push_maybe(a.souci.as_ref().map(|s| alerte(s))).push(deux("Annuler", Fond::Plein, "Valider")),
        Dialogue::DemanderCode => c
            .push(titre("Montrer ton code de secours"))
            .push(case(a, "Mot de passe de ta session", &a.mot, &SAISIE, Message::Mot, Message::Repond(true)))
            .push_maybe(a.souci.as_ref().map(|s| alerte(s)))
            .push(deux("Annuler", Fond::Plein, "Montrer")),
        Dialogue::Code => c
            .push(titre("Ton code de secours"))
            .push(dit("Écris-le sur papier, et garde-le loin du PC.".into()))
            .push(container(code_en_groupes(a.code.as_ref())).center_x(Length::Fill))
            .push(row::with_capacity(2).push(Space::new().width(Length::Fill)).push(action(Fond::Plein, None, "C'est écrit", Some(Message::Repond(false))))),
    };
    let c = container(c).padding(24).width(Length::Fixed(478.)).class(theme::Container::custom(|t| {
        let c = t.cosmic();
        let f = Color { a: 1., ..Color::from(c.background(false).base) };
        container::Style {
            text_color: Some(encre(t)),
            icon_color: Some(encre(t)),
            background: Some(Background::Color(f)),
            border: Border { radius: 20.0.into(), width: 1., color: voile(encre(t), 0.14) },
            shadow: Shadow { color: Color::from_rgba(0., 0., 0., 0.45), offset: Vector::new(0., 10.), blur_radius: 40. },
            ..Default::default()
        }
    }));
    let voile_ = container(c).center(Length::Fill).class(theme::Container::custom(|_| container::Style { background: Some(Background::Color(Color::from_rgba(0., 0., 0., 0.42))), border: Border { radius: 12.0.into(), ..Default::default() }, ..Default::default() }));
    // Rien ne traverse : ce qui est derrière attend la réponse.
    cosmic::iced::widget::opaque(voile_)
}

/// « 26 décembre 2026 »
fn date(quand: i64) -> String {
    const MOIS: [&str; 12] = ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"];
    // SAFETY : une structure de nombres, remplie par `localtime_r`.
    let t = unsafe {
        let mut t: libc::tm = std::mem::zeroed();
        libc::localtime_r(&quand, &mut t);
        t
    };
    let jour = if t.tm_mday == 1 { "1er".into() } else { t.tm_mday.to_string() };
    format!("{jour} {} {}", MOIS[t.tm_mon.clamp(0, 11) as usize], t.tm_year + 1900)
}
