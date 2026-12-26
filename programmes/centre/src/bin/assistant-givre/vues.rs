//! Ce que montre la fenêtre.

use crate::dialogue::{EtatMoteur, Fichier, Lien, Moteur};
use crate::selection::Prise;
use crate::{Assistant, Bloc, Choix, FIL, Message, SAISIE, Travail, en_bas};
use cosmic::iced::core::text::{Ellipsize, EllipsizeHeightLimit, Highlight};
use cosmic::iced::{Alignment, Background, Border, Color, Length};
use cosmic::theme::{self, Container};
use cosmic::widget::{
    self, button, column, container, icon, markdown, row, scrollable, text, text_input, tooltip,
};
use cosmic::{Apply, Element};

const LOGO: &[u8] = include_bytes!("../../../res/logo.svg");
/// Au-delà, les lignes sont trop longues pour être lues sans effort.
const LARGEUR_MAX: f32 = 760.;

const IDEES: [(&str, &str); 4] = [
    ("system-search-symbolic", "Retrouve le dernier PDF que j'ai téléchargé"),
    ("web-browser-symbolic", "Cherche sur Internet les nouveautés de Minecraft"),
    ("disks-symbolic", "Combien de place reste-t-il sur mon disque ?"),
    ("utilities-terminal-symbolic", "Écris un script Python qui trie mes photos par date"),
];

pub fn nouvelle_discussion<'a>() -> Element<'a, Message> {
    tooltip(
        button::icon(icon::from_name("list-add-symbolic"))
            .name("Nouvelle discussion")
            .on_press(Message::Nouveau),
        text::body("Nouvelle discussion"),
        tooltip::Position::Bottom,
    )
    .into()
}

pub fn choix_moteur(a: &Assistant) -> Option<Element<'_, Message>> {
    (a.moteurs.len() > 1).then(|| {
        let boutons = a.moteurs.iter().map(|m| {
            let choisi = m.id == a.moteur;
            let classe = if choisi {
                theme::Button::Suggested
            } else {
                theme::Button::Text
            };
            button::custom(text::body(nom(m)))
                .padding([4, 12])
                .class(classe)
                .name(nom(m))
                .on_press_maybe((!a.occupe()).then(|| Message::Choisir(m.id.clone())))
                .into()
        });
        row::with_children(boutons.collect::<Vec<_>>())
            .spacing(theme::spacing().space_xxxs)
            .into()
    })
}

fn nom(m: &Moteur) -> &str {
    if m.nom.is_empty() { &m.id } else { &m.nom }
}

pub fn page(a: &Assistant) -> Element<'_, Message> {
    let e = theme::spacing();
    let mut fil = column::with_capacity(a.fil.len() + 2).spacing(e.space_s);
    if a.fil.is_empty() && !a.occupe() {
        fil = fil.push(accueil(a));
    }
    let dernier = a.fil.len().saturating_sub(1);
    for (i, b) in a.fil.iter().enumerate() {
        fil = fil.push(match b {
            Bloc::Resultat { texte, note, entier, place } => {
                let remet = *entier && !place.coupee && place.numero == a.numero_prise && !a.occupe();
                resultat(texte, note, remet.then_some(i), a.occupe() && i == dernier, i == dernier)
            }
            b => bloc(b, a.occupe() && i == dernier),
        });
    }
    if let Some(etape) = &a.etape {
        fil = fil.push(
            row::with_capacity(2)
                .push(widget::indeterminate_circular().size(18.))
                .push(text::body(etape))
                .spacing(e.space_xs)
                .align_y(Alignment::Center),
        );
    }
    let fil = scrollable(centre(fil))
        .id(FIL.clone())
        .on_scroll(|v| Message::Defile(en_bas(&v)))
        .height(Length::Fill);

    column::with_capacity(4)
        .push_maybe(a.prise.as_ref().map(|p| centre(selection(a, p))))
        .push(fil)
        .push_maybe(a.avis.as_deref().map(|avis| {
            centre(
                row::with_capacity(2)
                    .push(text::body(avis).width(Length::Fill))
                    .push(
                        button::icon(icon::from_name("window-close-symbolic"))
                            .name("Fermer ce message")
                            .on_press(Message::FermerAvis),
                    )
                    .align_y(Alignment::Center),
            )
        }))
        .push(centre(bas(a)))
        .into()
}

/// Colonne lisible au milieu de la fenêtre.
fn centre<'a>(contenu: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    let e = theme::spacing();
    container(container(contenu).max_width(LARGEUR_MAX).width(Length::Fill))
        .center_x(Length::Fill)
        .padding([e.space_xxs, e.space_s])
        .into()
}

fn carte<'a>(contenu: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(contenu)
        .padding(theme::spacing().space_s)
        .width(Length::Fill)
        .class(Container::List)
        .into()
}

fn discret<'a>(t: impl Into<std::borrow::Cow<'a, str>> + 'a) -> Element<'a, Message> {
    text::caption(t)
        .class(theme::Text::Custom(|t| {
            let c: Color = t.current_container().component.on.into();
            cosmic::iced::core::widget::text::Style {
                color: Some(Color { a: 0.72, ..c }),
                ..Default::default()
            }
        }))
        .into()
}

/// Le texte sélectionné ailleurs et ce qu'on peut en faire. Il part seulement avec un bouton ou une question.
fn selection<'a>(a: &'a Assistant, p: &'a Prise) -> Element<'a, Message> {
    let e = theme::spacing();
    let croix = tooltip(
        button::icon(icon::from_name("window-close-symbolic"))
            .name("Enlever ce texte")
            .on_press(Message::OterSelection),
        text::caption("Enlever ce texte"),
        tooltip::Position::Bottom,
    );
    let Some(x) = &p.choisi else {
        let copie = p.copie.as_ref().map(|c| {
            column::with_capacity(2)
                .push(discret(format!("Copié en dernier : « {} »", c.citation())))
                .push(
                    container(button::standard("Prendre ce texte copié").on_press(Message::PrendreCopie))
                        .align_right(Length::Fill),
                )
                .spacing(e.space_xs)
        });
        return carte(
            column::with_capacity(2)
                .push(
                    row::with_capacity(3)
                        .push(icon::from_name("edit-select-all-symbolic").size(20).icon())
                        .push(
                            text::body("Sélectionne un texte dans un programme, ou copie-le avec Ctrl + C, puis appuie sur Windows + Maj + C.")
                                .width(Length::Fill),
                        )
                        .push(croix)
                        .spacing(e.space_s)
                        .align_y(Alignment::Center),
                )
                .push_maybe(copie)
                .spacing(e.space_xs),
        );
    };
    let debut = text::body(x.apercu())
        .ellipsize(Ellipsize::End(EllipsizeHeightLimit::Lines(3)))
        .width(Length::Fill);
    let debut = if x.code() { debut.font(cosmic::font::mono()) } else { debut };
    let francais = x.francais();
    let libre = !a.occupe() && (a.utilisable() || (!a.pret && a.mort.is_none()));
    let boutons = a.taches().iter().enumerate().map(|(i, t)| {
        tooltip(
            button::custom(
                row::with_capacity(2)
                    .push(discret((i + 1).to_string()))
                    .push(text::body(t.nom()))
                    .spacing(e.space_xxs)
                    .align_y(Alignment::Center),
            )
            .padding([6, 12])
            .class(theme::Button::Standard)
            .name(t.nom())
            .on_press_maybe(libre.then_some(Message::Tache(*t))),
            text::caption(t.aide(francais)),
            tooltip::Position::Bottom,
        )
        .into()
    });
    carte(
        column::with_capacity(2)
            .push(
                row::with_capacity(2)
                    .push(
                        column::with_capacity(2)
                            .push(debut)
                            .push(
                                row::with_capacity(2)
                                    .push(discret(x.compte()))
                                    .push_maybe(p.copie.as_ref().map(|c| {
                                        tooltip(
                                            button::custom(text::caption("Prendre plutôt le texte copié"))
                                                .padding([2, 8])
                                                .class(theme::Button::Text)
                                                .on_press(Message::PrendreCopie),
                                            text::caption(format!("« {} »", c.citation())),
                                            tooltip::Position::Bottom,
                                        )
                                    }))
                                    .spacing(e.space_xxs)
                                    .align_y(Alignment::Center),
                            )
                            .spacing(e.space_xxs)
                            .width(Length::Fill),
                    )
                    .push(croix)
                    .spacing(e.space_s),
            )
            .push(
                widget::flex_row(boutons.collect::<Vec<_>>())
                    .column_spacing(e.space_xxs)
                    .row_spacing(e.space_xxs),
            )
            .spacing(e.space_s),
    )
}

/// Un texte prêt à servir, montré tel qu'il sera collé.
fn resultat<'a>(
    texte: &'a str,
    note: &'a str,
    remet: Option<usize>,
    en_cours: bool,
    dernier: bool,
) -> Element<'a, Message> {
    let e = theme::spacing();
    let boutons = (!en_cours).then(|| {
        row::with_capacity(3)
            .push(container(discret(note)).width(Length::Fill))
            .push(button::text("Copier").on_press(Message::Copier(texte.to_owned())))
            .push_maybe(remet.map(|i| {
                let b = if dernier {
                    button::suggested("Mettre à la place")
                } else {
                    button::standard("Mettre à la place")
                };
                tooltip(
                    b.on_press(Message::Remettre(i)),
                    text::caption("Remplacer le texte sélectionné par celui-ci"),
                    tooltip::Position::Top,
                )
            }))
            .spacing(e.space_xs)
            .align_y(Alignment::Center)
    });
    carte(
        column::with_capacity(2)
            .push(text::body(texte).width(Length::Fill))
            .push_maybe(boutons)
            .spacing(e.space_s),
    )
}

fn accueil(a: &Assistant) -> Element<'_, Message> {
    let e = theme::spacing();
    let sur_texte = a.extrait().is_some();
    let titre = if sur_texte {
        text::title3("Que veux-tu savoir sur ce texte ?")
    } else {
        text::title2("Que puis-je faire pour toi ?")
    };
    let mut c = column::with_capacity(4)
        .push(widget::Space::new().height(Length::Fixed(24.)))
        .push_maybe((!sur_texte).then(|| icon::from_svg_bytes(LOGO).icon().size(72)))
        .push(titre.align_x(Alignment::Center))
        .push_maybe(sur_texte.then(|| {
            text::body("Choisis un bouton, appuie sur son numéro, ou écris ta question.")
                .align_x(Alignment::Center)
        }))
        .align_x(Alignment::Center)
        .spacing(e.space_s)
        .width(Length::Fill);
    if a.utilisable() && a.prise.is_none() {
        for (symbole, idee) in IDEES {
            c = c.push(
                button::custom(
                    row::with_capacity(2)
                        .push(icon::from_name(symbole).size(18).icon())
                        .push(text::body(idee).width(Length::Fill))
                        .spacing(e.space_s)
                        .align_y(Alignment::Center),
                )
                .padding([12, 16])
                .width(Length::Fill)
                .class(theme::Button::Standard)
                .name(idee)
                .on_press(Message::Demander(idee.into()))
                .apply(container)
                .max_width(520.),
            );
        }
    }
    c.into()
}

fn bloc(b: &Bloc, en_cours: bool) -> Element<'_, Message> {
    let e = theme::spacing();
    match b {
        Bloc::Question { texte, citation } => container(
            container(
                column::with_capacity(2)
                    .push_maybe(citation.as_deref().map(|c| {
                        text::caption(format!("« {c} »"))
                            .ellipsize(Ellipsize::End(EllipsizeHeightLimit::Lines(2)))
                    }))
                    .push(text::body(texte))
                    .spacing(4),
            )
                .padding([10, 16])
                .max_width(560.)
                .class(Container::custom(|t| {
                    let c = t.cosmic();
                    container::Style {
                        background: Some(Background::Color(c.accent_color().into())),
                        text_color: Some(c.on_accent_color().into()),
                        border: Border {
                            radius: 18.0.into(),
                            ..Border::default()
                        },
                        ..container::Style::default()
                    }
                })),
        )
        .align_right(Length::Fill)
        .into(),
        Bloc::Reponse { brut, contenu } => column::with_capacity(2)
            .push(markdown::view_with(contenu.items(), reglages(), &Lecteur))
            .push_maybe((!en_cours).then(|| {
                button::custom(
                    row::with_capacity(2)
                        .push(icon::from_name("edit-copy-symbolic").size(14).icon())
                        .push(text::caption("Copier"))
                        .spacing(e.space_xxs)
                        .align_y(Alignment::Center),
                )
                .padding([4, 8])
                .class(theme::Button::Text)
                .on_press(Message::Copier(brut.clone()))
            }))
            .spacing(e.space_xxs)
            .into(),
        Bloc::Fichiers(liste) => {
            let lignes = liste.iter().map(fichier).collect::<Vec<_>>();
            carte(column::with_children(lignes).spacing(e.space_s))
        }
        Bloc::Liens(liste) => {
            let lignes = liste.iter().map(lien).collect::<Vec<_>>();
            carte(column::with_children(lignes).spacing(e.space_xxs))
        }
        Bloc::Demande {
            id,
            texte,
            oui,
            non,
            choix,
        } => {
            let suite: Element<'_, Message> = match choix {
                Choix::Attendu => row::with_capacity(2)
                    .push(button::standard(non).on_press(Message::Repondre(*id, false)))
                    .push(button::suggested(oui).on_press(Message::Repondre(*id, true)))
                    .spacing(e.space_xs)
                    .into(),
                Choix::Oui => discret(format!("Ta réponse : {oui}")),
                Choix::Non => discret(format!("Ta réponse : {non}")),
                Choix::Seul => discret(format!("{oui} : oui, sans te demander")),
                Choix::Aucun => discret("Sans réponse"),
            };
            carte(
                column::with_capacity(2)
                    .push(text::body(texte).width(Length::Fill))
                    .push(container(suite).align_right(Length::Fill))
                    .spacing(e.space_s),
            )
        }
        Bloc::Erreur(texte) => panne(texte, None),
        // Dessiné par la page, qui sait s'il peut encore prendre la place du texte.
        Bloc::Resultat { texte, note, .. } => resultat(texte, note, None, en_cours, false),
    }
}

fn panne<'a>(texte: &'a str, bouton: Option<Element<'a, Message>>) -> Element<'a, Message> {
    let e = theme::spacing();
    carte(
        row::with_capacity(3)
            .push(icon::from_name("dialog-warning-symbolic").size(20).icon())
            .push(text::body(texte).width(Length::Fill))
            .push_maybe(bouton)
            .spacing(e.space_s)
            .align_y(Alignment::Center),
    )
}

fn fichier(f: &Fichier) -> Element<'_, Message> {
    let e = theme::spacing();
    let nom = if f.nom.is_empty() { &f.chemin } else { &f.nom };
    let detail = [f.dossier.as_str(), f.date.as_str()]
        .into_iter()
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    let dossier = std::path::Path::new(&f.chemin)
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .filter(|p| !p.is_empty());
    let symbole = if f.est_dossier {
        "folder-symbolic"
    } else {
        "text-x-generic-symbolic"
    };
    row::with_capacity(4)
        .push(icon::from_name(symbole).size(20).icon())
        .push(
            column::with_capacity(2)
                .push(text::body(nom))
                .push_maybe((!detail.is_empty()).then(|| discret(detail)))
                .width(Length::Fill),
        )
        .push_maybe(dossier.map(|d| {
            tooltip(
                button::icon(icon::from_name("folder-open-symbolic"))
                    .name("Montrer dans le dossier")
                    .on_press(Message::Ouvrir(d)),
                text::body("Montrer dans le dossier"),
                tooltip::Position::Top,
            )
        }))
        .push(
            button::standard("Ouvrir")
                .on_press_maybe((!f.chemin.is_empty()).then(|| Message::Ouvrir(f.chemin.clone()))),
        )
        .spacing(e.space_xs)
        .align_y(Alignment::Center)
        .into()
}

fn lien(l: &Lien) -> Element<'_, Message> {
    let titre = if l.titre.is_empty() { &l.adresse } else { &l.titre };
    button::custom(
        row::with_capacity(2)
            .push(icon::from_name("web-browser-symbolic").size(18).icon())
            .push(
                column::with_capacity(2)
                    .push(text::body(titre))
                    // L'adresse reste visible : on sait où mène le lien avant de cliquer.
                    .push(discret(site(&l.adresse)))
                    .width(Length::Fill),
            )
            .spacing(theme::spacing().space_xs)
            .align_y(Alignment::Center),
    )
    .padding([6, 8])
    .width(Length::Fill)
    .class(theme::Button::Text)
    .on_press(Message::Lien(l.adresse.clone()))
    .into()
}

/// « https://www.exemple.fr/page » donne « www.exemple.fr ».
fn site(adresse: &str) -> &str {
    let suite = adresse.split_once("://").map_or(adresse, |(_, s)| s);
    let hote = suite.split(['/', '?', '#', '\\']).next().unwrap_or(suite);
    hote.rsplit_once('@').map_or(hote, |(_, h)| h)
}

fn bas(a: &Assistant) -> Element<'_, Message> {
    let e = theme::spacing();
    if let Some(raison) = &a.mort {
        let bouton = button::suggested("Relancer").on_press(Message::Relancer);
        return panne(raison, Some(bouton.into()));
    }
    if a.pret && !a.occupe() {
        match a.choisi() {
            None => return panne("Aucune IA n'est disponible sur ce PC.", None),
            Some(m) if m.etat != EtatMoteur::Pret => return a_preparer(m),
            Some(_) => {}
        }
    }

    let vide = a.saisie.trim().is_empty();
    let envoi = if a.occupe() {
        button::icon(icon::from_name("media-playback-stop-symbolic"))
            .name(if a.travail == Travail::Repond {
                "Arrêter la réponse"
            } else {
                "Relancer l'assistant"
            })
            .on_press(Message::Stop)
    } else {
        button::icon(icon::from_name("go-up-symbolic"))
            .name("Envoyer")
            .class(theme::Button::Suggested)
            .on_press_maybe((!vide).then(|| Message::Demander(a.saisie.clone())))
    };
    let invite = if a.extrait().is_some() {
        "Pose ta question sur ce texte"
    } else if a.pret {
        "Pose ta question"
    } else {
        "L'assistant démarre…"
    };
    column::with_capacity(2)
        .push(
            row::with_capacity(3)
                .push(
                    text_input(invite, &a.saisie)
                        .id(SAISIE.clone())
                        .on_input(Message::Saisie)
                        .on_paste(Message::Saisie)
                        .on_submit(Message::Demander)
                        .padding([10, 14])
                        .width(Length::Fill),
                )
                .push(tooltip(
                    button::icon(icon::from_name("audio-input-microphone-symbolic"))
                        .name("Dicter la question")
                        .on_press(Message::Dicter),
                    text("Dicter (Windows+H)"),
                    tooltip::Position::Top,
                ))
                .push(envoi)
                .spacing(e.space_xs)
                .align_y(Alignment::Center),
        )
        .push(
            row::with_capacity(2)
                .push(
                    container(discret(match a.moteur.as_str() {
                        "claude" if a.extrait().is_some() && a.texte_parti() => {
                            "Ta question et ce texte sont partis à Claude, par Internet. L'IA peut se tromper."
                        }
                        "claude" if a.extrait().is_some() => {
                            "Ce texte n'est pas encore parti. Ta question et lui iront à Claude, par Internet."
                        }
                        "claude" => {
                            "Tes questions sont envoyées à Claude, par Internet. L'IA peut se tromper."
                        }
                        _ => "L'IA peut se tromper. Vérifie ce qui est important.",
                    }))
                    .width(Length::Fill),
                )
                .push_maybe(a.pret.then(|| agir_seul(a.libre)))
                .spacing(e.space_s)
                .align_y(Alignment::Center),
        )
        .spacing(e.space_xxs)
        .into()
}

/// L'assistant écrit, range et installe tout de suite, ou demande avant.
fn agir_seul<'a>(libre: bool) -> Element<'a, Message> {
    tooltip(
        widget::toggler(libre)
            .label("Agir sans me demander".to_owned())
            .text_size(12.)
            .size(18.)
            .spacing(8.)
            .on_toggle(Message::Libre),
        text::caption(
            "Écrire, ranger, mettre à la corbeille, installer : tout de suite, sans question.\nRien n'est écrasé, et la corbeille garde ce qui est jeté.",
        ),
        tooltip::Position::Top,
    )
    .into()
}

fn a_preparer(m: &Moteur) -> Element<'_, Message> {
    let e = theme::spacing();
    let bouton = match m.etat {
        EtatMoteur::AConnecter => Some("Se connecter"),
        EtatMoteur::AInstaller => Some("Installer"),
        EtatMoteur::Pret | EtatMoteur::Absent => None,
    };
    let message = if m.message.is_empty() {
        format!("{} n'est pas prêt sur ce PC.", nom(m))
    } else {
        m.message.clone()
    };
    carte(
        row::with_capacity(2)
            .push(text::body(message).width(Length::Fill))
            .push_maybe(
                bouton.map(|b| button::suggested(b).on_press(Message::Preparer(m.id.clone()))),
            )
            .spacing(e.space_s)
            .align_y(Alignment::Center),
    )
}

// ---------------------------------------------------------------- réponses mises en forme

fn reglages() -> markdown::Settings {
    let t = theme::active();
    let c = t.cosmic();
    let fond: Color = c.background(false).component.base.into();
    let style = markdown::Style {
        font: cosmic::font::default(),
        inline_code_highlight: Highlight {
            background: fond.into(),
            border: Border {
                radius: 4.0.into(),
                ..Border::default()
            },
        },
        inline_code_padding: [0, 3].into(),
        inline_code_color: c.background(false).component.on.into(),
        inline_code_font: cosmic::font::mono(),
        code_block_font: cosmic::font::mono(),
        link_color: c.accent_text_color().into(),
    };
    markdown::Settings {
        h1_size: 24.into(),
        h2_size: 20.into(),
        h3_size: 18.into(),
        h4_size: 16.into(),
        code_size: 13.into(),
        ..markdown::Settings::with_text_size(14, style)
    }
}

struct Lecteur;

impl<'a> markdown::Viewer<'a, Message, cosmic::Theme, cosmic::Renderer> for Lecteur {
    fn on_link_click(url: String) -> Message {
        Message::Lien(url)
    }

    /// Le bloc de code du bureau est toujours noir : celui-ci suit le thème, et se copie.
    fn code_block(
        &self,
        reglages: markdown::Settings,
        langage: Option<&'a str>,
        code: &'a str,
        lignes: &'a [markdown::Text],
    ) -> Element<'a, Message> {
        let e = theme::spacing();
        // Chaque morceau de texte porte sa police : c'est elle qu'il faut changer.
        let style = markdown::Style {
            font: reglages.style.code_block_font,
            ..reglages.style
        };
        let lignes = lignes.iter().map(|l| {
            cosmic::iced::widget::rich_text(l.spans(style))
                .on_link_click(Self::on_link_click)
                .font(reglages.style.code_block_font)
                .size(reglages.code_size)
                .into()
        });
        let entete = row::with_capacity(2)
            .push(container(discret(langage.unwrap_or("code"))).width(Length::Fill))
            .push(
                button::custom(text::caption("Copier le code"))
                    .padding([2, 8])
                    .class(theme::Button::Text)
                    .on_press(Message::Copier(code.to_owned())),
            )
            .align_y(Alignment::Center);
        let code = scrollable::horizontal(
            container(column::with_children(lignes.collect::<Vec<_>>())).padding([0, 0, 12, 0]),
        );
        container(column::with_capacity(2).push(entete).push(code).spacing(e.space_xxs))
            .padding([8, 12])
            .width(Length::Fill)
            .class(Container::List)
            .into()
    }
}

#[cfg(test)]
mod tests {
    use super::site;

    #[test]
    fn site_reel_du_lien() {
        assert_eq!(site("https://www.exemple.fr/a?b"), "www.exemple.fr");
        assert_eq!(site("https://banque.fr@pirate.net/x"), "pirate.net");
    }
}
