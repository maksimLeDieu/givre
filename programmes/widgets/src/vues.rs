//! Ce que montre chaque carte, le petit menu du clic droit, et la galerie.

use crate::app::{Donnees, Menu, Message, Page};
use crate::dessins::{Anneau, Cadran, Courbe, accent, encre};
use crate::meteo::{self, Ciel, ciel};
use crate::modele::{Carte, ECART, Genre, Taille};
use crate::musique::Morceau;
use crate::systeme::POINTS;
use cosmic::iced::alignment::{Horizontal, Vertical};
use cosmic::iced::widget::scrollable::{Direction, Scrollbar};
use cosmic::iced::core::text::{Ellipsize, EllipsizeHeightLimit, Wrapping};
use cosmic::iced::{Alignment, Background, Border, Color, ContentFit, Font, Length, font::Weight};
use cosmic::widget::{self, Space, button, canvas, column, container, icon, row, svg, text};
use cosmic::{Element, Theme, theme};
use jiff::civil::Date;
use std::cell::RefCell;
use std::collections::HashMap;

pub const RAYON: f32 = 22.;
pub const LARGE_MENU: f32 = 268.;
const JOURS: [&str; 7] = ["lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche"];
const MOIS: [&str; 12] = [
    "janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre",
    "novembre", "décembre",
];

type E<'a> = Element<'a, Message>;

fn jour(d: Date) -> &'static str {
    JOURS[d.weekday().to_monday_zero_offset() as usize]
}
fn mois(d: Date) -> &'static str {
    MOIS[d.month() as usize - 1]
}

fn police(poids: Weight) -> Font {
    Font {
        weight: poids,
        ..cosmic::font::default()
    }
}

/// Un texte d'une ligne, coupé proprement s'il est trop long.
fn mot<'a>(t: impl Into<std::borrow::Cow<'a, str>> + 'a, taille: f32, poids: Weight, force: f32) -> E<'a> {
    text(t)
        .size(taille)
        .line_height(cosmic::iced::core::text::LineHeight::Relative(1.2))
        .font(police(poids))
        .wrapping(Wrapping::None)
        .ellipsize(Ellipsize::End(EllipsizeHeightLimit::Lines(1)))
        .class(theme::Text::Custom(match force {
            f if f > 0.9 => |t| style_texte(encre(t, 1.)),
            f if f > 0.5 => |t| style_texte(encre(t, 0.72)),
            f if f > 0.1 => |t| style_texte(encre(t, 0.36)),
            _ => |t| style_texte(accent(t)),
        }))
        .into()
}
const FORT: f32 = 1.;
const DOUX: f32 = 0.7;
const PALE: f32 = 0.3;
const ACCENT: f32 = 0.;

fn style_texte(c: Color) -> cosmic::iced::widget::text::Style {
    cosmic::iced::widget::text::Style {
        color: Some(c),
        ..Default::default()
    }
}

/// Le verre d'une carte. Le flou derrière est fait par le bureau (voir `app::flou`).
/// `opaque` : opacité minimale. Le petit menu passe au-dessus des cartes, que le bureau
/// ne peut pas flouter : il est presque plein.
fn verre(t: &Theme, opaque: f32) -> container::Style {
    let c = t.cosmic();
    let mut fond = Color::from(c.background(c.frosted_system_interface).base);
    fond.a = fond.a.max(opaque);
    container::Style {
        text_color: Some(c.on_bg_color().into()),
        icon_color: Some(c.on_bg_color().into()),
        background: Some(Background::Color(fond)),
        border: Border {
            radius: RAYON.into(),
            width: 1.,
            color: if c.is_dark {
                Color::from_rgba(1., 1., 1., 0.13)
            } else {
                Color::from_rgba(1., 1., 1., 0.65)
            },
        },
        ..Default::default()
    }
}

fn cadre<'a>(contenu: impl Into<E<'a>>, marge: f32) -> E<'a> {
    container(contenu)
        .padding(marge)
        .width(Length::Fill)
        .height(Length::Fill)
        .class(theme::Container::custom(|t| verre(t, 0.)))
        .into()
}

pub fn carte<'a>(c: &'a Carte, d: &'a Donnees) -> E<'a> {
    match c.genre {
        Genre::Horloge => horloge(c.taille, d),
        Genre::Calendrier => calendrier(c.taille, d),
        Genre::Meteo => temps(c, d),
        Genre::Performances => performances(c.taille, d),
        Genre::Musique => musique(c.taille, d.morceau.as_ref()),
        Genre::Note => note(c, d),
        Genre::Photo => photo(c, d),
    }
}

fn horloge<'a>(taille: Taille, d: &Donnees) -> E<'a> {
    let t = &d.maintenant;
    if taille == Taille::Petit {
        let cadran = Cadran {
            heure: t.hour().into(),
            minute: t.minute().into(),
            seconde: t.second().into(),
        };
        return cadre(canvas(cadran).width(Length::Fill).height(Length::Fill), 14.);
    }
    let date = t.date();
    let ligne = format!("{} {} {}", jour(date), date.day(), mois(date));
    cadre(
        column::with_children([
            mot(format!("{:02}:{:02}", t.hour(), t.minute()), 76., Weight::Light, FORT),
            mot(majuscule(&ligne), 17., Weight::Medium, DOUX),
        ])
        .align_x(Alignment::Center)
        .spacing(2)
        .width(Length::Fill)
        .height(Length::Fill)
        .apply_centre(),
        16.,
    )
}

trait Centre<'a> {
    fn apply_centre(self) -> E<'a>;
}
impl<'a, T: Into<E<'a>>> Centre<'a> for T {
    fn apply_centre(self) -> E<'a> {
        container(self)
            .center(Length::Fill)
            .into()
    }
}

fn majuscule(t: &str) -> String {
    let mut c = t.chars();
    c.next()
        .map(|p| p.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

fn calendrier<'a>(taille: Taille, d: &Donnees) -> E<'a> {
    let auj = d.maintenant.date();
    if taille != Taille::Grand {
        return cadre(
            column::with_children([
                mot(majuscule(jour(auj)), 16., Weight::Semibold, ACCENT),
                mot(auj.day().to_string(), 66., Weight::Light, FORT),
                Space::new().height(Length::Fill).into(),
                mot(majuscule(mois(auj)), 15., Weight::Medium, DOUX),
            ]),
            16.,
        );
    }
    let mut grille = column::with_capacity(7).spacing(2);
    let cellule = |e: E<'a>| -> E<'a> { container(e).center_x(Length::Fill).center_y(36).into() };
    grille = grille.push(
        row::with_children(JOURS.iter().enumerate().map(|(i, j)| {
            container(mot(j[..1].to_uppercase(), 13., Weight::Semibold, if i > 4 { PALE } else { DOUX }))
                .center_x(Length::Fill)
                .into()
        })),
    );
    for semaine in semaines(auj) {
        grille = grille.push(row::with_children(semaine.map(|j| {
            let ici = j.month() == auj.month();
            let e = mot(
                j.day().to_string(),
                15.,
                if j == auj { Weight::Bold } else { Weight::Medium },
                if ici { FORT } else { PALE },
            );
            if j != auj {
                return cellule(e);
            }
            cellule(
                container(text(j.day().to_string()).size(15).font(police(Weight::Bold)))
                    .center(34)
                    .class(theme::Container::custom(|t| container::Style {
                        text_color: Some(t.cosmic().on_accent_color().into()),
                        background: Some(accent(t).into()),
                        border: Border { radius: 17.0.into(), ..Default::default() },
                        ..Default::default()
                    }))
                    .into(),
            )
        })));
    }
    cadre(
        column::with_children([
            row::with_children([
                mot(majuscule(mois(auj)), 22., Weight::Semibold, FORT),
                Space::new().width(Length::Fill).into(),
                mot(auj.year().to_string(), 22., Weight::Light, DOUX),
            ])
            .into(),
            grille.into(),
        ])
        .spacing(14),
        18.,
    )
}

/// Les semaines du mois, du lundi au dimanche.
fn semaines(auj: Date) -> Vec<[Date; 7]> {
    use jiff::ToSpan;
    let premier = auj.first_of_month();
    let mut lundi =
        premier.saturating_sub(i64::from(premier.weekday().to_monday_zero_offset()).days());
    let mut v = Vec::new();
    while lundi <= auj.last_of_month() {
        v.push(std::array::from_fn(|i| lundi.saturating_add((i as i64).days())));
        lundi = lundi.saturating_add(7.days());
    }
    v
}

/// Sur le thème clair, les nuages blancs se perdraient dans la carte : on les ombre.
const OMBRES: [(&str, &str); 11] = [
    ("#B4C8EC", "#7996D0"),
    ("#C5D2EA", "#A3B5DA"),
    ("#7F94C0", "#566FA6"),
    ("#F6F9FF", "#93A9DC"),
    ("#A9BFEF", "#4B66AB"),
    ("#CFEBFF", "#3E8FE0"),
    ("#B9C9E8", "#7389BD"),
    ("#8FDCFF", "#4FB4F5"),
    ("#2F9BFF", "#1673DC"),
    ("#FFE58A", "#FFCC40"),
    ("#FFC04D", "#F59C1F"),
];

fn dessin_ciel(code: u8, jour: bool, cote: f32) -> E<'static> {
    macro_rules! d {
        ($n:literal) => {{
            static D: std::sync::LazyLock<[svg::Handle; 2]> = std::sync::LazyLock::new(|| {
                let sombre = include_str!(concat!("../res/meteo/", $n, ".svg"));
                let clair = OMBRES.iter().fold(sombre.to_owned(), |s, (a, b)| s.replace(a, b));
                [svg::Handle::from_memory(clair.into_bytes()), svg::Handle::from_memory(sombre.as_bytes())]
            });
            &*D
        }};
    }
    let h = match (ciel(code).0, jour) {
        (Ciel::Clair, true) => d!("soleil"),
        (Ciel::Clair, false) => d!("lune"),
        (Ciel::PeuNuageux, true) => d!("nuage-soleil"),
        (Ciel::PeuNuageux, false) => d!("nuage-lune"),
        (Ciel::Couvert, _) => d!("nuage"),
        (Ciel::Brouillard, _) => d!("brouillard"),
        (Ciel::Pluie, _) => d!("pluie"),
        (Ciel::Neige, _) => d!("neige"),
        (Ciel::Orage, _) => d!("orage"),
    };
    svg(h[usize::from(theme::is_dark())].clone()).width(cote).height(cote).into()
}

fn degres(d: f32) -> String {
    // Pas de « -0 ».
    format!("{}°", d.round() as i32)
}

fn invite<'a>(dessin: E<'a>, titre: &'a str, bouton: &'a str, action: Message) -> E<'a> {
    cadre(
        column::with_children([
            dessin,
            mot(titre, 14., Weight::Medium, DOUX),
            button::text(bouton).on_press(action).into(),
        ])
        .spacing(6)
        .align_x(Alignment::Center)
        .apply_centre(),
        12.,
    )
}

fn temps<'a>(c: &'a Carte, d: &'a Donnees) -> E<'a> {
    let Some(ville) = &c.ville else {
        return invite(dessin_ciel(2, true, 56.), "Le temps chez toi", "Choisir la ville", Message::Page(c.id, Page::Ville));
    };
    let Some(m) = d.meteo.get(&ville.nom) else {
        return cadre(
            column::with_children([
                mot(&ville.nom, 16., Weight::Semibold, FORT),
                mot(
                    if d.meteo_muette { "Météo indisponible" } else { "Un instant…" },
                    14.,
                    Weight::Normal,
                    DOUX,
                ),
            ])
            .spacing(4),
            16.,
        );
    };
    let (max, min) = m.jours.first().map_or((m.degres, m.degres), |j| (j.2, j.3));
    let extremes = format!("{} / {}", degres(max), degres(min));
    if c.taille == Taille::Petit {
        return cadre(
            column::with_children([
                mot(&ville.nom, 15., Weight::Semibold, FORT),
                row::with_children([
                    mot(degres(m.degres), 44., Weight::Light, FORT),
                    Space::new().width(Length::Fill).into(),
                    dessin_ciel(m.code, m.jour, 46.),
                ])
                .align_y(Alignment::Center)
                .into(),
                Space::new().height(Length::Fill).into(),
                mot(ciel(m.code).1, 13., Weight::Medium, DOUX),
                mot(extremes, 13., Weight::Normal, DOUX),
            ]),
            16.,
        );
    }
    let haut = row::with_children([
        column::with_children([
            mot(&ville.nom, 16., Weight::Semibold, FORT),
            mot(format!("{} · {extremes}", ciel(m.code).1), 13., Weight::Medium, DOUX),
        ])
        .spacing(2)
        .width(Length::Fill)
        .into(),
        dessin_ciel(m.code, m.jour, 42.),
        mot(degres(m.degres), 40., Weight::Light, FORT),
    ])
    .spacing(10)
    .align_y(Alignment::Center);
    let heures = row::with_children(m.heures.iter().map(|&(h, t, code, jour)| {
        column::with_children([
            mot(format!("{h} h"), 12., Weight::Normal, DOUX),
            dessin_ciel(code, jour, 26.),
            mot(degres(t), 13., Weight::Semibold, FORT),
        ])
        .spacing(3)
        .align_x(Alignment::Center)
        .width(Length::Fill)
        .into()
    }));
    let mut tout = column::with_children([
        haut.into(),
        Space::new().height(Length::Fill).into(),
        heures.into(),
    ]);
    if c.taille == Taille::Grand {
        tout = tout.push(Space::new().height(Length::Fill));
        for (date, code, max, min) in m.jours.iter().skip(1).take(4) {
            let nom = date.parse::<Date>().map(jour).unwrap_or_default();
            tout = tout.push(
                row::with_children([
                    container(mot(majuscule(nom), 14., Weight::Medium, FORT)).width(Length::Fill).into(),
                    dessin_ciel(*code, true, 26.),
                    container(mot(degres(*min), 14., Weight::Normal, DOUX)).width(44).align_x(Horizontal::Right).into(),
                    container(mot(degres(*max), 14., Weight::Semibold, FORT)).width(44).align_x(Horizontal::Right).into(),
                ])
                .align_y(Alignment::Center)
                .height(31),
            );
        }
        tout = tout.push(
            row::with_children([
                mot(format!("Ressenti {} · vent {} km/h", degres(m.ressenti), m.vent.round()), 11., Weight::Normal, DOUX),
                Space::new().width(Length::Fill).into(),
                mot(meteo::SOURCE, 11., Weight::Normal, PALE),
            ]),
        );
    }
    cadre(tout, 16.)
}

fn anneau<'a>(nom: &'a str, v: Option<f32>, detail: String, cote: f32) -> E<'a> {
    let centre = v.map_or("–".into(), |v| format!("{}", (v * 100.).round()));
    column::with_children([
        cosmic::iced::widget::stack![
            canvas(Anneau { valeur: v.unwrap_or(0.) }).width(cote).height(cote),
            container(
                row::with_children([
                    mot(centre, cote * 0.29, Weight::Semibold, FORT),
                    mot(if v.is_some() { "%" } else { "" }, cote * 0.15, Weight::Medium, DOUX),
                ])
                .align_y(Alignment::Center)
            )
            .center_x(cote)
            .center_y(cote),
        ]
        .into(),
        mot(nom, 13., Weight::Semibold, FORT),
        mot(detail, 12., Weight::Normal, DOUX),
    ])
    .spacing(1)
    .align_x(Alignment::Center)
    .width(Length::Fill)
    .into()
}

fn chaleur(d: Option<f32>) -> String {
    d.map_or(String::new(), |d| format!("{} °C", d.round()))
}

fn debit(o: f32) -> String {
    match o {
        o if o >= 1e6 => format!("{:.1} Mo/s", o / 1e6).replace('.', ","),
        o => format!("{} Ko/s", (o / 1e3).round()),
    }
}

fn performances<'a>(taille: Taille, d: &Donnees) -> E<'a> {
    let m = &d.mesures;
    if taille == Taille::Petit {
        return cadre(
            anneau("Processeur", Some(m.processeur), chaleur(m.degres_processeur), 88.).apply_centre(),
            10.,
        );
    }
    if taille == Taille::Moyen {
        let go = format!("{:.1} Go", m.memoire_go.0).replace('.', ",");
        return cadre(
            row::with_children([
                anneau("Processeur", Some(m.processeur), chaleur(m.degres_processeur), 84.),
                anneau("Graphique", m.graphique, chaleur(m.degres_graphique), 84.),
                anneau("Mémoire", Some(m.memoire), go, 84.),
            ])
            .apply_centre(),
            10.,
        );
    }
    let courbe = |nom: &'a str, v: Option<f32>, t: Option<f32>, points: &std::collections::VecDeque<f32>| -> E<'a> {
        let droite = match (v, chaleur(t)) {
            (None, _) => "non mesuré".to_owned(),
            (Some(v), t) if t.is_empty() => format!("{} %", (v * 100.).round()),
            (Some(v), t) => format!("{} % · {t}", (v * 100.).round()),
        };
        column::with_children([
            row::with_children([
                mot(nom, 14., Weight::Semibold, FORT),
                Space::new().width(Length::Fill).into(),
                mot(droite, 13., Weight::Medium, DOUX),
            ])
            .into(),
            canvas(Courbe {
                points: if v.is_some() { points.iter().copied().collect() } else { vec![] },
                total: POINTS,
            })
            .width(Length::Fill)
            .height(62)
            .into(),
        ])
        .spacing(6)
        .into()
    };
    let barre = |nom: &'a str, v: f32, detail: String| -> E<'a> {
        column::with_children([
            row::with_children([
                mot(nom, 13., Weight::Semibold, FORT),
                Space::new().width(Length::Fill).into(),
                mot(detail, 12., Weight::Medium, DOUX),
            ])
            .into(),
            jauge(v),
        ])
        .spacing(5)
        .into()
    };
    cadre(
        column::with_children([
            courbe("Processeur", Some(m.processeur), m.degres_processeur, &m.courbe_processeur),
            courbe("Carte graphique", m.graphique, m.degres_graphique, &m.courbe_graphique),
            barre("Mémoire", m.memoire, format!("{:.1} sur {:.0} Go", m.memoire_go.0, m.memoire_go.1).replace('.', ",")),
            barre("Disque", m.disque, format!("{:.0} Go libres", m.disque_libre_go)),
            row::with_children([
                mot("Réseau", 13., Weight::Semibold, FORT),
                Space::new().width(Length::Fill).into(),
                mot(format!("↓ {}   ↑ {}", debit(m.recu), debit(m.envoye)), 12., Weight::Medium, DOUX),
            ])
            .into(),
        ])
        .spacing(13),
        18.,
    )
}

/// Une barre fine, remplie de 0 à 1.
fn jauge<'a>(v: f32) -> E<'a> {
    let plein = (v.clamp(0., 1.) * 1000.).round() as u16;
    let bout = |plein: bool| {
        theme::Container::custom(move |t: &Theme| container::Style {
            background: Some(if plein { accent(t) } else { encre(t, 0.12) }.into()),
            border: Border { radius: 2.5.into(), ..Default::default() },
            ..Default::default()
        })
    };
    let mut barre = row::with_capacity(2);
    if plein > 0 {
        barre = barre.push(
            container(Space::new().width(Length::Fill)).width(Length::FillPortion(plein)).height(5).class(bout(true)),
        );
    }
    if plein < 1000 {
        barre = barre.push(Space::new().width(Length::FillPortion(1000 - plein)));
    }
    container(barre).width(Length::Fill).height(5).class(bout(false)).into()
}

/// Un signe du thème d'icônes. Le chercher sur le disque à chaque image coûtait plus cher
/// que dessiner toutes les cartes : on garde ce qui est trouvé.
fn signe(nom: &'static str, taille: u16) -> icon::Icon {
    type Trouves = HashMap<(String, &'static str, u16), icon::Handle>;
    thread_local!(static TROUVES: RefCell<Trouves> = RefCell::default());
    let clef = (cosmic::icon_theme::default(), nom, taille);
    let signe = TROUVES.with_borrow_mut(|t| {
        t.entry(clef).or_insert_with(|| icon::from_name(nom).size(taille).symbolic(true).handle()).clone()
    });
    icon::icon(signe).size(taille)
}

fn bouton_rond<'a>(nom: &'static str, taille: u16, action: Option<Message>) -> E<'a> {
    button::custom(signe(nom, taille))
        .padding(8)
        .class(theme::Button::Icon)
        .on_press_maybe(action)
        .into()
}

fn minutes(s: f32) -> String {
    let s = s as u32;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

fn musique<'a>(taille: Taille, m: Option<&'a Morceau>) -> E<'a> {
    let Some(m) = m else {
        return cadre(
            column::with_children([
                signe("audio-x-generic-symbolic", 36).into(),
                mot("Rien ne joue", 14., Weight::Medium, DOUX),
            ])
            .spacing(10)
            .align_x(Alignment::Center)
            .apply_centre(),
            16.,
        );
    };
    let pochette = |cote: f32| -> E<'a> {
        match &m.pochette {
            Some(i) => widget::image(i.clone())
                .width(cote)
                .height(cote)
                .content_fit(ContentFit::Fill)
                .into(),
            None => container(signe("audio-x-generic-symbolic", (cote * 0.4) as u16))
                .center(cote)
                .class(theme::Container::custom(|t| container::Style {
                    icon_color: Some(accent(t)),
                    background: Some(encre(t, 0.09).into()),
                    border: Border { radius: 12.0.into(), ..Default::default() },
                    ..Default::default()
                }))
                .into(),
        }
    };
    let boutons = |t: u16| -> E<'a> {
        row::with_children([
            bouton_rond("media-skip-backward-symbolic", t, m.precedent.then_some(Message::Commande("Previous"))),
            bouton_rond(
                if m.joue { "media-playback-pause-symbolic" } else { "media-playback-start-symbolic" },
                t + 4,
                Some(Message::Commande("PlayPause")),
            ),
            bouton_rond("media-skip-forward-symbolic", t, m.suivant.then_some(Message::Commande("Next"))),
        ])
        .align_y(Alignment::Center)
        .into()
    };
    if taille == Taille::Petit {
        return cadre(
            column::with_children([
                pochette(56.),
                mot(&m.titre, 14., Weight::Semibold, FORT),
                container(boutons(14)).center_x(Length::Fill).into(),
            ])
            .spacing(6),
            14.,
        );
    }
    let mut droite = column::with_children([
        mot(&m.titre, 17., Weight::Semibold, FORT),
        mot(&m.artiste, 14., Weight::Medium, DOUX),
        Space::new().height(Length::Fill).into(),
    ])
    .width(Length::Fill)
    .spacing(2);
    if m.duree > 0. {
        droite = droite.push(jauge(m.position() / m.duree)).push(row::with_children([
            mot(minutes(m.position()), 11., Weight::Medium, DOUX),
            Space::new().width(Length::Fill).into(),
            mot(minutes(m.duree), 11., Weight::Medium, DOUX),
        ]));
    }
    droite = droite.push(container(boutons(16)).center_x(Length::Fill));
    cadre(row::with_children([pochette(128.), droite.into()]).spacing(16), 16.)
}

fn note<'a>(c: &'a Carte, d: &'a Donnees) -> E<'a> {
    let entete = row::with_children([
        signe("text-editor-symbolic", 14).into(),
        mot("Note", 13., Weight::Semibold, DOUX),
    ])
    .spacing(6)
    .align_y(Alignment::Center);
    let corps: E<'a> = match d.notes.get(&c.id) {
        Some(contenu) => {
            let id = c.id;
            widget::text_editor::TextEditor::new(contenu)
                .placeholder("Écris ici…")
                .context_menu(false)
                .padding([2, 0])
                .size(15.)
                .height(Length::Fill)
                .style(|t, _| {
                    cosmic::iced::widget::text_editor::Style {
                        background: Color::TRANSPARENT.into(),
                        border: Border::default(),
                        placeholder: encre(t, 0.4),
                        value: encre(t, 1.),
                        selection: Color { a: 0.35, ..accent(t) },
                    }
                })
                .on_action(move |a| Message::Edite(id, a))
                .into()
        }
        None => mot("Écris ici…", 15., Weight::Normal, PALE),
    };
    cadre(column::with_children([entete.into(), corps]).spacing(6), 16.)
}

fn photo<'a>(c: &'a Carte, d: &'a Donnees) -> E<'a> {
    match d.photos.get(&c.id) {
        Some(h) => container(
            widget::image(h.clone())
                .width(Length::Fill)
                .height(Length::Fill)
                .content_fit(ContentFit::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .into(),
        None => invite(
            signe("image-x-generic-symbolic", 40).into(),
            if c.photo.is_some() { "Image introuvable" } else { "Ta photo ici" },
            "Choisir",
            Message::ChoisirPhoto(c.id),
        ),
    }
}

// --- le menu du clic droit

/// Une ligne de menu dont le fond, au survol, suit l'arrondi de la feuille.
fn classe_ligne() -> theme::Button {
    fn style(t: &Theme, fond: f32) -> widget::button::Style {
        widget::button::Style {
            background: (fond > 0.).then(|| encre(t, fond).into()),
            border_radius: 14.0.into(),
            text_color: Some(encre(t, 1.)),
            icon_color: Some(encre(t, 1.)),
            ..Default::default()
        }
    }
    theme::Button::Custom {
        active: Box::new(|_, t| style(t, 0.)),
        disabled: Box::new(|t| style(t, 0.)),
        hovered: Box::new(|_, t| style(t, 0.09)),
        pressed: Box::new(|_, t| style(t, 0.16)),
    }
}

fn ligne<'a>(nom: &'a str, icone: &'static str, action: Message) -> E<'a> {
    button::custom(
        row::with_children([
            signe(icone, 16).into(),
            text(nom).size(14).into(),
        ])
        .spacing(12)
        .align_y(Alignment::Center),
    )
    .padding([9, 12])
    .width(Length::Fill)
    .class(classe_ligne())
    .on_press(action)
    .into()
}

fn feuille<'a>(contenu: impl Into<E<'a>>, marge: impl Into<cosmic::iced::Padding>, opaque: f32) -> E<'a> {
    container(contenu)
        .padding(marge)
        .width(Length::Fill)
        .height(Length::Fill)
        .class(theme::Container::custom(move |t| verre(t, opaque)))
        .into()
}

pub fn hauteur_menu(m: &Menu, c: &Carte, ecrans: usize) -> f32 {
    let lignes = 1 + usize::from(matches!(c.genre, Genre::Meteo | Genre::Photo)) + usize::from(ecrans > 1);
    match m.page {
        Page::Actions => 16. + 40. + 9. + lignes as f32 * 38.,
        Page::Ville => 16. + 30. + 44. + if m.villes.is_empty() { 30. } else { m.villes.len() as f32 * 48. },
    }
}

pub fn menu<'a>(m: &'a Menu, c: &'a Carte, ecrans: usize) -> E<'a> {
    let id = c.id;
    if m.page == Page::Ville {
        let mut v = column::with_children([
            container(mot("Ta ville", 15., Weight::Semibold, FORT)).padding([4, 8]).into(),
            widget::text_input("Paris, Lyon, Lille…", &m.saisie)
                .id(m.champ.clone())
                .on_input(Message::SaisieVille)
                .on_submit(|_| Message::ChercheVille)
                .into(),
        ])
        .spacing(4);
        for ville in &m.villes {
            v = v.push(
                button::custom(column::with_children([
                    mot(&ville.nom, 14., Weight::Medium, FORT),
                    mot(&ville.region, 12., Weight::Normal, DOUX),
                ]))
                .padding([6, 12])
                .width(Length::Fill)
                .class(classe_ligne())
                .on_press(Message::PrendreVille(id, ville.clone())),
            );
        }
        if m.villes.is_empty() {
            v = v.push(container(mot(m.message, 12., Weight::Normal, DOUX)).padding([4, 8]));
        }
        return feuille(v, 8., 0.98);
    }
    let tailles = row::with_children(c.genre.tailles().iter().map(|&t| {
        button::custom(container(text(t.nom()).size(13)).center_x(Length::Fill))
            .padding([8, 4])
            .width(Length::Fill)
            .class(if t == c.taille { theme::Button::Suggested } else { theme::Button::Text })
            .on_press(Message::Taille(id, t))
            .into()
    }))
    .spacing(4);
    let mut v = column::with_children([
        container(tailles).height(40).into(),
        container(widget::divider::horizontal::default()).padding([4, 0]).into(),
    ]);
    match c.genre {
        Genre::Meteo => v = v.push(ligne("Changer de ville", "mark-location-symbolic", Message::Page(id, Page::Ville))),
        Genre::Photo => v = v.push(ligne("Choisir une photo", "image-x-generic-symbolic", Message::ChoisirPhoto(id))),
        _ => {}
    }
    if ecrans > 1 {
        v = v.push(ligne("Mettre sur l'autre écran", "video-display-symbolic", Message::AutreEcran(id)));
    }
    v = v.push(ligne(
        if m.confirme { "Oui, effacer cette note" } else { "Retirer" },
        "edit-delete-symbolic",
        Message::Retirer(id),
    ));
    feuille(v, 8., 0.98)
}

// --- la galerie

pub const HAUT_GALERIE: f32 = 330.;

pub fn galerie(d: &Donnees) -> E<'_> {
    let cartes = row::with_children(Genre::TOUS.iter().zip(&d.exemples).map(|(&g, exemple)| {
        let (l, h) = exemple.taille.cotes();
        let vue = match (&d.morceau, g) {
            (None, Genre::Musique) => musique(exemple.taille, Some(&d.exemple_musique)),
            _ => carte(exemple, d),
        };
        column::with_children([
            container(vue.map(|_| Message::Rien)).width(l).height(h).into(),
            mot(g.nom(), 15., Weight::Semibold, FORT),
            row::with_children([
                container(
                    text(g.description())
                        .size(12)
                        .class(theme::Text::Custom(|t| style_texte(encre(t, 0.72)))),
                )
                .width(Length::Fill)
                .into(),
                button::custom(signe("list-add-symbolic", 16))
                    .padding(8)
                    .class(theme::Button::Suggested)
                    .on_press(Message::Ajouter(g))
                    .into(),
            ])
            .spacing(8)
            .align_y(Vertical::Center)
            .into(),
        ])
        .spacing(4)
        .width(l)
        .into()
    }))
    .spacing(ECART + 4.)
    .padding([0, 20, 18, 20]);
    let haut = row::with_children([
        column::with_children([
            mot("Widgets", 22., Weight::Semibold, FORT),
            mot("Ajoute-les à ton bureau, puis déplace-les à la souris. Clic droit pour les régler.", 13., Weight::Normal, DOUX),
        ])
        .width(Length::Fill)
        .into(),
        bouton_rond("window-close-symbolic", 16, Some(Message::FermerGalerie)),
    ])
    .padding([0, 20])
    .align_y(Alignment::Center);
    feuille(
        column::with_children([
            haut.into(),
            // Les cartes glissent jusqu'au bord de la feuille.
            widget::scrollable(cartes)
                .direction(Direction::Horizontal(Scrollbar::new().width(4).scroller_width(4)))
                .width(Length::Fill)
                .into(),
        ])
        .spacing(16),
        [20, 1, 6, 1],
        0.86,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_mois_commence_un_lundi() {
        // Décembre 2026 : le 1er est un mardi, le 31 un jeudi.
        let s = semaines(jiff::civil::date(2026, 12, 25));
        assert_eq!(s.len(), 5);
        assert_eq!(s[0][0], jiff::civil::date(2026, 11, 30));
        assert_eq!(s[4][6], jiff::civil::date(2027, 1, 3));
        assert_eq!(jour(jiff::civil::date(2026, 12, 25)), "vendredi");
    }

    #[test]
    fn six_semaines_quand_il_le_faut() {
        assert_eq!(semaines(jiff::civil::date(2026, 8, 5)).len(), 6);
        assert_eq!(semaines(jiff::civil::date(2027, 2, 5)).len(), 4);
    }

    #[test]
    fn ecrit_les_nombres_a_la_francaise() {
        assert_eq!(degres(-0.3), "0°");
        assert_eq!(debit(1_540_000.), "1,5 Mo/s");
        assert_eq!(minutes(3725.), "1:02:05");
        assert_eq!(majuscule("été"), "Été");
    }
}
