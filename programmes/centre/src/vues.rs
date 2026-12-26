//! Ce que montre la fenêtre.

use crate::app::{
    A_JOUR, Action, Centre, Charge, Dialogue, Fin, Message, Page, Question, RECHERCHE, Travail,
};
use crate::grille::grille;
use crate::modele::{Logiciel, Niveau, Optimisation, Verification, date, taille};
use cosmic::iced::{Alignment, Background, Border, Color, Length};
use cosmic::theme::{self, Button, Container};
use cosmic::widget::{self, button, column, container, icon, row, text};
use cosmic::{Apply, Element};

const LOGO: &[u8] = include_bytes!("../res/logo.svg");

fn logo<'a>(cote: u16) -> Element<'a, Message> {
    icon::from_svg_bytes(LOGO).icon().size(cote).into()
}

// ---------------------------------------------------------------- briques

fn carte<'a>(contenu: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(contenu)
        .padding(theme::spacing().space_s)
        .width(Length::Fill)
        .class(Container::List)
        .into()
}

fn teinte(niveau: Niveau, t: &cosmic::Theme) -> (Color, Color) {
    let c = t.cosmic();
    match niveau {
        Niveau::Ok => (c.success_color().into(), c.on_success_color().into()),
        Niveau::Attention => (c.warning_color().into(), c.on_warning_color().into()),
        Niveau::Erreur => (
            c.destructive_color().into(),
            c.on_destructive_color().into(),
        ),
        Niveau::Info => (c.accent_color().into(), c.on_accent_color().into()),
    }
}

/// Pastille d'état : la forme change avec la couleur, pour rester lisible sans elle.
fn pastille<'a>(niveau: Niveau) -> Element<'a, Message> {
    let dessin: &'static [u8] = match niveau {
        Niveau::Ok => include_bytes!("../res/ok.svg"),
        Niveau::Attention => include_bytes!("../res/attention.svg"),
        Niveau::Erreur => include_bytes!("../res/erreur.svg"),
        Niveau::Info => include_bytes!("../res/info.svg"),
    };
    container(icon::from_svg_bytes(dessin).symbolic(true).icon().size(14))
        .center(Length::Fixed(22.))
        .class(Container::custom(move |t| {
            let (fond, trait_) = teinte(niveau, t);
            container::Style {
                background: Some(Background::Color(fond)),
                icon_color: Some(trait_),
                border: Border {
                    radius: 11.0.into(),
                    ..Border::default()
                },
                ..container::Style::default()
            }
        }))
        .into()
}

fn etiquette<'a>(mot: &'a str) -> Element<'a, Message> {
    container(text::caption(mot))
        .padding([1, 8])
        .class(Container::custom(|t| {
            let c = t.cosmic();
            let accent: Color = c.accent_color().into();
            container::Style {
                background: Some(Background::Color(Color { a: 0.16, ..accent })),
                text_color: Some(c.accent_text_color().into()),
                border: Border {
                    radius: 9.0.into(),
                    ..Border::default()
                },
                ..container::Style::default()
            }
        }))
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

/// Une marque, un texte et ses boutons : à droite, ou dessous quand la place manque.
fn ligne<'a>(
    app: &Centre,
    marque: Option<Element<'a, Message>>,
    textes: Corps<'a>,
    boutons: Vec<Element<'a, Message>>,
) -> Element<'a, Message> {
    let e = theme::spacing();
    let a_des_boutons = !boutons.is_empty();
    let boutons = row::with_children(boutons).spacing(e.space_xs);
    let texte = row::with_capacity(3)
        .push_maybe(marque)
        .push(textes.width(Length::Fill))
        .spacing(e.space_s)
        .align_y(Alignment::Center);
    if !a_des_boutons {
        texte.into()
    } else if app.etroit() {
        column::with_capacity(2)
            .push(texte)
            .push(container(boutons).align_right(Length::Fill))
            .spacing(e.space_xs)
            .into()
    } else {
        texte.push(boutons).into()
    }
}

fn titre_page<'a>(
    titre: &'a str,
    sous_titre: impl Into<std::borrow::Cow<'a, str>> + 'a,
) -> Element<'a, Message> {
    column::with_capacity(2)
        .push(text::title2(titre))
        .push(text::body(sous_titre))
        .spacing(theme::spacing().space_xxxs)
        .into()
}

const LARGEUR_MAX: f32 = 1100.;

fn attente<'a>() -> Element<'a, Message> {
    row::with_capacity(2)
        .push(widget::indeterminate_circular().size(24.))
        .push(text::body("Lecture en cours…"))
        .spacing(theme::spacing().space_xs)
        .align_y(Alignment::Center)
        .apply(carte)
}

fn panne<'a>(raison: &'a str) -> Element<'a, Message> {
    row::with_capacity(3)
        .push(pastille(Niveau::Erreur))
        .push(text::body(raison).width(Length::Fill))
        .push(button::standard("Réessayer").on_press(Message::Relire))
        .spacing(theme::spacing().space_xs)
        .align_y(Alignment::Center)
        .apply(carte)
}

/// Affiche une donnée lue, ou l'attente, ou la panne.
fn selon<'a, T>(
    charge: &'a Charge<T>,
    vue: impl FnOnce(&'a T) -> Element<'a, Message>,
) -> Element<'a, Message> {
    match charge {
        Charge::Attente => attente(),
        Charge::Erreur(e) => panne(e),
        Charge::Pret(t) => vue(t),
    }
}

/// Bouton qui attend que la commande en cours soit finie.
fn si_libre(app: &Centre, m: Message) -> Option<Message> {
    (!app.occupe()).then_some(m)
}

fn action_proposee<'a>(
    app: &Centre,
    action: Option<&'a String>,
    nom: Option<&'a String>,
    important: bool,
) -> Option<Element<'a, Message>> {
    let nom = nom.map_or("Corriger", String::as_str);
    let action = Action::proposee(action?, nom)?;
    let ouvre = action.arguments[0] == "lance";
    let b = if important {
        button::suggested(nom)
    } else {
        button::standard(nom)
    };
    let m = Message::Faire(action);
    Some(
        b.on_press_maybe(if ouvre { Some(m) } else { si_libre(app, m) })
            .into(),
    )
}

fn ligne_etat<'a>(app: &Centre, v: &'a Verification) -> Element<'a, Message> {
    let pas_ok = matches!(v.etat, Niveau::Attention | Niveau::Erreur);
    let textes = column::with_capacity(2)
        .push(text::heading(&v.titre))
        .push_maybe((!v.message.is_empty()).then(|| text::body(&v.message)));
    let bouton = action_proposee(app, v.action.as_ref(), v.action_nom.as_ref(), pas_ok);
    ligne(
        app,
        Some(pastille(v.etat)),
        textes,
        bouton.into_iter().collect(),
    )
}

fn ligne_info<'a>(nom: &'a str, valeur: String) -> Element<'a, Message> {
    let valeur = if valeur.trim().is_empty() {
        "Inconnu".to_owned()
    } else {
        valeur
    };
    row::with_capacity(2)
        .push(text::body(nom).width(Length::FillPortion(2)))
        .push(text::heading(valeur).width(Length::FillPortion(3)))
        .spacing(theme::spacing().space_s)
        .into()
}

// ---------------------------------------------------------------- fenêtre

pub fn page(app: &Centre) -> Element<'_, Message> {
    let e = theme::spacing();
    let mut corps = column::with_capacity(8).spacing(e.space_m);
    let trouves = app.page.cherche().then(|| trouves(app)).flatten();
    let cherche = trouves.is_some();
    let entete = app.page.cherche().then(|| {
        entete(app, trouves.as_ref().map(Vec::len))
            .apply(container)
            .max_width(LARGEUR_MAX)
            .apply(container)
            .center_x(Length::Fill)
            .padding([e.space_xs, e.space_m, 0, e.space_m])
    });
    corps = match app.page {
        _ if cherche => resultats(app, corps, trouves.unwrap_or_default()),
        Page::Bienvenue => corps.push(bienvenue(app)),
        Page::Accueil => accueil(app, corps),
        Page::Pilotes => pilotes(app, corps),
        Page::Performances => performances(app, corps),
        Page::MisesAJour => mises_a_jour(app, corps),
        Page::APropos => a_propos(app, corps),
        Page::Jeux
        | Page::Bureautique
        | Page::Livres
        | Page::Developpement
        | Page::Ia
        | Page::Internet
        | Page::Outils => logiciels(app, corps),
    };
    let haut = if entete.is_some() { 0 } else { e.space_xs };
    let corps = corps
        .max_width(LARGEUR_MAX)
        .apply(container)
        .center_x(Length::Fill)
        .padding([haut, e.space_m, e.space_l, e.space_m])
        .apply(widget::scrollable)
        // Des résultats commencent toujours en haut.
        .id(widget::Id::new(if cherche {
            "Recherche"
        } else {
            app.page.titre()
        }))
        .width(Length::Fill)
        .height(Length::Fill);
    column::with_capacity(2)
        .push_maybe(entete)
        .push(corps)
        .spacing(e.space_m)
        .into()
}

/// Le titre et le champ de recherche : ils restent en place quand la page défile.
fn entete<'a>(app: &'a Centre, trouves: Option<usize>) -> Element<'a, Message> {
    let e = theme::spacing();
    let titre = match (trouves, app.page) {
        (Some(0), _) => titre_page("Recherche", "Aucun logiciel trouvé dans le Centre Givre."),
        (Some(1), _) => titre_page("Recherche", "1 logiciel trouvé."),
        (Some(n), _) => titre_page("Recherche", format!("{n} logiciels trouvés.")),
        (_, Page::Accueil) => row::with_capacity(2)
            .push(logo(64))
            .push(titre_page("Bonjour !", resume(app)))
            .spacing(e.space_s)
            .align_y(Alignment::Center)
            .into(),
        (_, p) => titre_page(p.titre(), sous_titre(p)),
    };
    let mut champ = widget::search_input("Chercher un logiciel", &app.recherche)
        .id(RECHERCHE.clone())
        .on_input(Message::Recherche);
    if !app.recherche.is_empty() {
        champ = champ.on_clear(Message::Recherche(String::new()));
    }
    if !app.entete_large() {
        column::with_capacity(2)
            .push(titre)
            .push(champ.width(Length::Fill))
            .spacing(e.space_xs)
            .into()
    } else {
        row::with_capacity(2)
            .push(container(titre).width(Length::Fill))
            .push(champ.width(Length::Fixed(280.)))
            .spacing(e.space_s)
            .align_y(Alignment::Center)
            .into()
    }
}

type Corps<'a> = widget::Column<'a, Message, cosmic::Theme, cosmic::Renderer>;

fn resume(app: &Centre) -> &'static str {
    match &app.etat {
        Charge::Attente => "Je regarde comment va ton PC…",
        Charge::Erreur(_) => "Je n'arrive pas à lire l'état de ton PC.",
        Charge::Pret(e) => {
            let compte = |n| e.verifications.iter().filter(|v| v.etat == n).count();
            match (compte(Niveau::Erreur), compte(Niveau::Attention)) {
                (0, 0) => "Tout va bien, ton PC est prêt.",
                (0, 1) => "Ton PC marche bien. Un point est à regarder.",
                (0, _) => "Ton PC marche bien. Quelques points sont à regarder.",
                (1, _) => "Un problème est à corriger.",
                _ => "Quelques problèmes sont à corriger.",
            }
        }
    }
}

fn accueil<'a>(app: &'a Centre, mut corps: Corps<'a>) -> Corps<'a> {
    let e = theme::spacing();
    if app.essai() {
        corps = corps.push(carte_installation(app));
    }

    let raccourcis = [
        Page::Jeux,
        Page::Bureautique,
        Page::Ia,
        Page::Developpement,
        Page::MisesAJour,
    ];
    let boutons = raccourcis.into_iter().map(|p| {
        let contenu = column::with_capacity(2)
            .push(icon::from_name(p.icone()).size(28).icon())
            .push(text::body(p.titre()))
            .spacing(e.space_xxs)
            .align_x(Alignment::Center)
            .width(Length::Fill);
        button::custom(
            container(contenu)
                .padding([e.space_s, e.space_xxs])
                .class(Container::List),
        )
        .padding(0)
        .width(Length::Fill)
        .class(Button::ListItem(theme::active().cosmic().radius_s()))
        .name(p.titre())
        .on_press(Message::Aller(p))
        .into()
    });
    corps = corps.push(grille(boutons.collect(), 118., 5, e.space_xs));

    corps.push(selon(&app.etat, |x| {
        let mut liste = widget::list_column();
        // Ce qui demande une action d'abord.
        let essai = app.essai();
        let mut verifications: Vec<_> = x
            .verifications
            .iter()
            // Pendant l'essai, une grande carte propose déjà l'installation.
            .filter(|v| !(essai && v.action.as_deref() == Some("lance installateur")))
            .collect();
        verifications.sort_by_key(|v| match v.etat {
            Niveau::Erreur => 0,
            Niveau::Attention => 1,
            Niveau::Ok | Niveau::Info => 2,
        });
        if x.jeu {
            liste = liste.add(ligne(
                app,
                Some(pastille(Niveau::Ok)),
                column::with_capacity(2)
                    .push(text::heading("Mode jeu"))
                    .push(text::body(
                        "Un jeu tourne : ton PC lui donne toute sa puissance.",
                    )),
                Vec::new(),
            ));
        }
        for v in verifications {
            liste = liste.add(ligne_etat(app, v));
        }
        let mut c = column::with_capacity(3)
            .push(
                row::with_capacity(2)
                    .push(text::heading("État du PC").width(Length::Fill))
                    .push(button::text("Vérifier à nouveau").on_press(Message::Relire))
                    .align_y(Alignment::Center),
            )
            .spacing(e.space_xs);
        c = if x.verifications.is_empty() && !x.jeu {
            c.push(carte(text::body("Aucune vérification n'est disponible.")))
        } else {
            c.push(liste)
        };
        c.into()
    }))
}

fn carte_installation<'a>(app: &Centre) -> Element<'a, Message> {
    let e = theme::spacing();
    let textes = column::with_capacity(2)
        .push(text::title4("Installer Givre"))
        .push(text::body(
            "Tu es en mode essai : ce que tu fais ici disparaît à l'arrêt. \
             Installe Givre sur ce PC pour tout garder.",
        ))
        .spacing(e.space_xxxs);
    let installer = Action::new(&["lance", "installateur"], "Installer Givre", "");
    let bouton = button::suggested("Installer Givre").on_press(Message::Faire(installer));
    container(ligne(app, None, textes, vec![bouton.into()]))
        .padding(e.space_m)
        .width(Length::Fill)
        .class(Container::custom(|t| {
            let c = t.cosmic();
            let accent: Color = c.accent_color().into();
            container::Style {
                background: Some(Background::Color(Color { a: 0.14, ..accent })),
                text_color: Some(c.background(false).on.into()),
                border: Border {
                    color: Color { a: 0.6, ..accent },
                    width: 1.,
                    radius: c.radius_s().into(),
                },
                ..container::Style::default()
            }
        }))
        .into()
}

fn pilotes<'a>(app: &'a Centre, corps: Corps<'a>) -> Corps<'a> {
    let e = theme::spacing();
    corps
        .push(titre_page(
            "Pilotes",
            "Le matériel de ton PC et ce qui le fait marcher.",
        ))
        .push(selon(&app.etat, |x| {
            let mut c = column::with_capacity(6).spacing(e.space_m);

            let mut cartes = widget::list_column();
            for g in &x.graphique {
                let pilote = match (g.pilote.as_str(), g.version.as_str()) {
                    ("", _) => "Aucun pilote".to_owned(),
                    (p, "") => format!("Pilote {p}"),
                    (p, v) => format!("Pilote {p} {v}"),
                };
                let mut textes = column::with_capacity(3).push(text::heading(&g.nom));
                if !g.message.is_empty() {
                    textes = textes.push(text::body(&g.message));
                }
                cartes = cartes.add(
                    row::with_capacity(2)
                        .push(pastille(g.etat))
                        .push(textes.push(discret(pilote)).width(Length::Fill))
                        .spacing(e.space_s)
                        .align_y(Alignment::Center),
                );
            }
            if x.graphique.is_empty() {
                cartes = cartes.add(text::body("Aucune carte graphique n'a été trouvée."));
            }
            c = c.push(section("Carte graphique", cartes));

            let p = &x.processeur;
            let microcode = match p.microcode {
                Some(true) => "À jour",
                Some(false) => "Absent",
                None => "",
            };
            c = c.push(section(
                "Processeur",
                widget::list_column()
                    .add(ligne_info("Modèle", p.nom.clone()))
                    .add(ligne_info("Cœurs", coeurs(p.coeurs, p.fils)))
                    .add(ligne_info(
                        "Gestion de la vitesse",
                        p.pilote_frequence.clone(),
                    ))
                    .add(ligne_info("Correctifs du fabricant", microcode.to_owned())),
            ));

            let m = &x.memoire;
            let part = if m.total_mo > 0. {
                (m.utilise_mo / m.total_mo) as f32
            } else {
                0.
            };
            c = c.push(section(
                "Mémoire",
                widget::list_column().add(
                    column::with_capacity(2)
                        .push(text::body(memoire(m.utilise_mo, m.total_mo)))
                        .push(widget::determinate_linear(part.clamp(0., 1.)).width(Length::Fill))
                        .spacing(e.space_xxs),
                ),
            ));

            let sain = !x.graphique.is_empty() && x.graphique.iter().all(|g| g.etat == Niveau::Ok);
            let reparer = Action::new(
                &["pilotes", "--repare"],
                "Réparation des pilotes",
                "Les pilotes sont en place. Redémarre le PC pour les utiliser.",
            );
            let b = if sain {
                button::standard("Réparer les pilotes")
            } else {
                button::suggested("Réparer les pilotes")
            };
            let conseil = column::with_capacity(1).push(text::body(
                "Écran noir, jeu lent, carte mal reconnue : la réparation remet les bons pilotes.",
            ));
            let b = b.on_press_maybe(si_libre(app, Message::Faire(reparer)));
            c.push(carte(ligne(app, None, conseil, vec![b.into()])))
                .into()
        }))
}

fn section<'a>(titre: &'a str, contenu: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    column::with_capacity(2)
        .push(text::heading(titre))
        .push(contenu)
        .spacing(theme::spacing().space_xxs)
        .into()
}

fn coeurs(coeurs: u32, fils: u32) -> String {
    match (coeurs, fils) {
        (0, _) => String::new(),
        (c, f) if f > c => format!("{c} cœurs, {f} tâches à la fois"),
        (c, _) => format!("{c} cœurs"),
    }
}

fn memoire(utilise: f64, total: f64) -> String {
    if total <= 0. {
        return "Inconnue".into();
    }
    format!("{} utilisés sur {}", taille(utilise), taille(total))
}

// ---------------------------------------------------------------- logiciels

/// Installe un ou plusieurs logiciels.
pub fn installer(logiciels: &[&Logiciel]) -> Action {
    let mut arguments = vec!["installe"];
    arguments.extend(logiciels.iter().map(|l| l.id.as_str()));
    match logiciels {
        [l] => Action::new(
            &arguments,
            format!("Installation de {}", l.nom),
            format!("{} est installé.", l.nom),
        ),
        l => Action::new(
            &arguments,
            format!("Installation de {} logiciels", l.len()),
            "Tout est installé.",
        ),
    }
}

fn conseilles(app: &Centre, page: Page) -> Vec<&Logiciel> {
    app.liste.pret().map_or_else(Vec::new, |l| {
        l.iter()
            .filter(|l| Some(l.categorie.as_str()) == page.categorie())
            .filter(|l| l.recommande && !l.installe)
            .collect()
    })
}

/// Logiciels conseillés pour les usages cochés sur la page de bienvenue.
pub fn a_preparer(app: &Centre) -> Vec<&Logiciel> {
    USAGES
        .iter()
        .filter(|(p, _)| app.usages.contains(p))
        .flat_map(|(p, _)| conseilles(app, *p))
        .collect()
}

fn poids(logiciels: &[&Logiciel]) -> String {
    let n = logiciels.len();
    let s = if n > 1 { "s" } else { "" };
    let mo: f64 = logiciels.iter().map(|l| l.taille_mo).sum();
    if mo > 0. {
        format!("{n} logiciel{s}, {}", taille(mo))
    } else {
        format!("{n} logiciel{s}")
    }
}

const fn sous_titre(page: Page) -> &'static str {
    match page {
        Page::Jeux => "Tes jeux et ce qu'il faut pour les lancer.",
        Page::Bureautique => "Écrire, calculer, lire et imprimer.",
        Page::Developpement => "Programmer, seul ou avec Claude.",
        Page::Ia => "Faire tourner tes modèles sur ton PC.",
        Page::Internet => "Naviguer, discuter, échanger.",
        _ => "Des outils pour garder la main sur ton PC.",
    }
}

fn logiciels<'a>(app: &'a Centre, mut corps: Corps<'a>) -> Corps<'a> {
    let e = theme::spacing();
    if app.essai() {
        corps = corps.push(
            row::with_capacity(2)
                .push(pastille(Niveau::Info))
                .push(
                    text::body("Mode essai : ce que tu installes ici disparaît à l'arrêt du PC.")
                        .width(Length::Fill),
                )
                .spacing(e.space_xs)
                .align_y(Alignment::Center),
        );
    }

    corps = corps.push(selon(&app.liste, |liste| {
        let mut c = column::with_capacity(2).spacing(e.space_m);
        let manque = conseilles(app, app.page);
        if manque.len() > 1 {
            let detail = format!("{} à télécharger.", poids(&manque));
            let textes = column::with_capacity(2)
                .push(text::heading("Installer tout ce qui est conseillé"))
                .push(discret(detail));
            let b = button::suggested("Tout installer")
                .on_press_maybe(si_libre(app, Message::Faire(installer(&manque))));
            c = c.push(carte(ligne(app, None, textes, vec![b.into()])));
        }
        let cartes: Vec<_> = liste
            .iter()
            .filter(|l| Some(l.categorie.as_str()) == app.page.categorie())
            .map(|l| carte_logiciel(app, l))
            .collect();
        if cartes.is_empty() {
            c.push(carte(text::body(
                "Il n'y a rien à installer ici pour l'instant.",
            )))
        } else {
            c.push(grille(cartes, 320., 3, e.space_xs))
        }
        .into()
    }));

    if app.page == Page::Jeux {
        corps = corps.push(fortnite(app));
    }
    corps
}

/// Ce que tape quelqu'un qui vient de Windows, et ce qui le remplace ici.
const CONNUS: [(&str, &str); 14] = [
    ("photoshop paint", "gimp krita"),
    ("office", "libreoffice onlyoffice"),
    ("word excel powerpoint", "onlyoffice"),
    ("outlook courrier", "thunderbird"),
    ("onenote", "obsidian"),
    ("acrobat adobe reader", "pdf"),
    ("premiere montage", "kdenlive"),
    ("vscode", "vscodium zed"),
    ("teamviewer anydesk", "rustdesk"),
    ("utorrent bittorrent", "torrents"),
    ("chatgpt copilot", "ollama claude"),
    ("ccleaner doublons", "czkawka"),
    ("logitech ghub razer", "solaar piper"),
    ("ebook kindle", "foliate"),
];

/// Sans majuscules ni accents : « Épic », « epic » et « EPIC » se valent.
fn simple(texte: &str) -> String {
    let mut s = String::with_capacity(texte.len());
    for c in texte.to_lowercase().chars() {
        match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => s.push('a'),
            'è' | 'é' | 'ê' | 'ë' => s.push('e'),
            'ì' | 'í' | 'î' | 'ï' => s.push('i'),
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' => s.push('o'),
            'ù' | 'ú' | 'û' | 'ü' => s.push('u'),
            'ç' => s.push('c'),
            'ñ' => s.push('n'),
            'ÿ' => s.push('y'),
            'œ' => s.push_str("oe"),
            'æ' => s.push_str("ae"),
            // Un accent écrit à part de sa lettre.
            '\u{300}'..='\u{36f}' => {}
            c => s.push(c),
        }
    }
    s
}

/// Les logiciels qui ont tous les mots tapés, ceux dont le nom commence pareil d'abord.
fn chercher<'a>(liste: &'a [Logiciel], recherche: &str) -> Vec<&'a Logiciel> {
    let recherche = simple(recherche);
    let mots: Vec<&str> = recherche.split_whitespace().collect();
    let debut = |t: &str, m: &str| {
        t.split(|c: char| !c.is_alphanumeric())
            .any(|x| x.starts_with(m))
    };
    let rang = |l: &Logiciel| -> Option<usize> {
        let nom = simple(&l.nom);
        let mut reste = simple(&format!("{} {} {}", l.id, l.categorie, l.description));
        for (connus, ici) in CONNUS {
            if ici.split(' ').any(|id| id == l.id) {
                reste = format!("{reste} {connus}");
            }
        }
        mots.iter()
            .map(|m| match () {
                () if nom.starts_with(m) => Some(0),
                () if debut(&nom, m) => Some(1),
                () if m.len() > 2 && nom.contains(m) => Some(2),
                () if debut(&reste, m) => Some(3),
                () => None,
            })
            .sum()
    };
    let mut trouves: Vec<_> = liste.iter().filter_map(|l| Some((rang(l)?, l))).collect();
    trouves.sort_by_key(|(r, _)| *r);
    trouves.into_iter().map(|(_, l)| l).collect()
}

/// Ce que donne le champ de recherche, ou rien s'il est vide ou si la liste n'est pas encore lue.
fn trouves(app: &Centre) -> Option<Vec<&Logiciel>> {
    let liste = app.liste.pret()?;
    (!app.recherche.trim().is_empty()).then(|| chercher(liste, &app.recherche))
}

fn resultats<'a>(app: &'a Centre, corps: Corps<'a>, trouves: Vec<&'a Logiciel>) -> Corps<'a> {
    let e = theme::spacing();
    let corps = if trouves.is_empty() {
        let textes = column::with_capacity(2)
            .push(text::heading("Regarde dans la Boutique d'applications"))
            .push(text::body("Elle en contient beaucoup plus."));
        let b = button::standard("Ouvrir la Boutique").on_press(Message::Boutique);
        corps.push(carte(ligne(app, None, textes, vec![b.into()])))
    } else {
        let cartes = trouves.into_iter().map(|l| carte_logiciel(app, l));
        corps.push(grille(cartes.collect(), 320., 3, e.space_xs))
    };
    let mot = simple(app.recherche.trim());
    if mot.len() > 2 && "fortnite".starts_with(&mot) {
        corps.push(fortnite(app))
    } else {
        corps
    }
}

fn carte_logiciel<'a>(app: &'a Centre, l: &'a Logiciel) -> Element<'a, Message> {
    let e = theme::spacing();
    let image: Element<'a, Message> = match app.icones.get(&l.icone) {
        Some(Some(h)) => icon::icon(h.clone()).size(44).into(),
        _ => initiale(&l.nom),
    };
    let mut entete = row::with_capacity(2)
        .push(text::heading(&l.nom))
        .spacing(e.space_xxs)
        .align_y(Alignment::Center);
    if l.installe {
        entete = entete.push(etiquette("Installé"));
    } else if l.recommande {
        entete = entete.push(etiquette("Conseillé"));
    }
    let mut textes = column::with_capacity(3)
        .push(entete.wrap())
        .push(text::body(&l.description))
        .spacing(e.space_xxxs)
        .width(Length::Fill);
    if let Some(n) = l.note.as_ref().filter(|n| !n.is_empty()) {
        textes = textes.push(discret(n.as_str()));
    }

    let mut bas = row::with_capacity(3)
        .spacing(e.space_xxs)
        .align_y(Alignment::Center)
        .push(
            container(discret(if l.taille_mo > 0. {
                taille(l.taille_mo)
            } else {
                String::new()
            }))
            .width(Length::Fill),
        );
    if l.installe {
        let retirer = Question {
            titre: format!("Retirer {} ?", l.nom),
            texte: "Le logiciel sera enlevé de ton PC. Tu pourras le réinstaller ici.".into(),
            bouton: "Retirer",
            destructeur: true,
            action: Action::new(
                &["retire", &l.id],
                format!("Retrait de {}", l.nom),
                format!("{} est retiré.", l.nom),
            ),
        };
        bas = bas.push(
            button::text("Retirer")
                .description(l.nom.as_str())
                .on_press_maybe(si_libre(app, Message::Demander(retirer))),
        );
        if l.lancer.is_some() {
            let ouvrir = Action::new(&["lance", &l.id], l.nom.as_str(), "");
            bas = bas.push(
                button::standard("Ouvrir")
                    .description(l.nom.as_str())
                    .on_press(Message::Faire(ouvrir)),
            );
        }
    } else {
        let b = if l.recommande {
            button::suggested("Installer")
        } else {
            button::standard("Installer")
        };
        bas = bas.push(
            b.description(l.nom.as_str())
                .on_press_maybe(si_libre(app, Message::Faire(installer(&[l])))),
        );
    }

    column::with_capacity(2)
        .push(
            row::with_capacity(2)
                .push(image)
                .push(textes)
                .spacing(e.space_s)
                .height(Length::Fill),
        )
        .push(bas)
        .spacing(e.space_xs)
        .apply(container)
        .padding(e.space_s)
        .width(Length::Fill)
        .height(Length::Fill)
        .class(Container::List)
        .into()
}

/// Tuile avec la première lettre, quand le thème n'a pas l'icône.
fn initiale<'a>(nom: &str) -> Element<'a, Message> {
    let lettre: String = nom.chars().take(1).flat_map(char::to_uppercase).collect();
    container(text::title4(lettre))
        .center(Length::Fixed(44.))
        .class(Container::custom(|t| {
            let c = t.cosmic();
            container::Style {
                background: Some(Background::Color(c.accent_color().into())),
                text_color: Some(c.on_accent_color().into()),
                border: Border {
                    radius: c.radius_s().into(),
                    ..Border::default()
                },
                ..container::Style::default()
            }
        }))
        .into()
}

fn fortnite<'a>(app: &'a Centre) -> Element<'a, Message> {
    let e = theme::spacing();
    let contenu = selon(&app.fortnite, |f| {
        let mut liste = widget::list_column();
        for v in &f.etapes {
            liste = liste.add(ligne_etat(app, v));
        }
        let fin = action_proposee(app, f.action.as_ref(), f.action_nom.as_ref(), f.possible);
        let phrase = if f.possible {
            "Ton PC peut faire tourner Fortnite. Voici ce qui est prêt et ce qui reste à faire."
        } else {
            "Fortnite ne peut pas encore tourner sur ce PC. Voici ce qui bloque."
        };
        let mut c = column::with_capacity(3)
            .push(text::body(phrase))
            .spacing(e.space_xs);
        if !f.etapes.is_empty() {
            c = c.push(liste);
        }
        c.push_maybe(fin.map(|b| container(b).align_right(Length::Fill)))
            .into()
    });
    column::with_capacity(2)
        .push(text::title4("Fortnite"))
        .push(contenu)
        .spacing(e.space_xxs)
        .into()
}

// ---------------------------------------------------------------- performances

fn performances<'a>(app: &'a Centre, corps: Corps<'a>) -> Corps<'a> {
    let e = theme::spacing();
    corps
        .push(titre_page(
            "Performances",
            "Choisis entre le calme et la vitesse.",
        ))
        .push(selon(&app.etat, |x| {
            let mut c = column::with_capacity(2).spacing(e.space_m);
            if x.profil == "indisponible" || x.profil.is_empty() {
                c = c.push(
                    row::with_capacity(2)
                        .push(pastille(Niveau::Info))
                        .push(
                            text::body(
                                "Ce PC ne permet pas de changer de profil. \
                                 C'est normal dans une machine virtuelle.",
                            )
                            .width(Length::Fill),
                        )
                        .spacing(e.space_s)
                        .align_y(Alignment::Center)
                        .apply(carte),
                );
            } else {
                let profils = [
                    (
                        "silence",
                        "Silence",
                        "Peu de bruit et de chaleur. Pour lire, écrire, regarder.",
                    ),
                    (
                        "equilibre",
                        "Équilibre",
                        "Rapide quand il faut, calme sinon. Pour tous les jours.",
                    ),
                    (
                        "performance",
                        "Performance",
                        "Toute la puissance. Pour les jeux et l'IA.",
                    ),
                ];
                let cartes = profils
                    .into_iter()
                    .map(|(id, nom, phrase)| carte_profil(app, id, nom, phrase, x.profil == id));
                c = c.push(section(
                    "Profil",
                    grille(cartes.collect(), 200., 3, e.space_xs),
                ));
            }

            let p = &x.processeur;
            let (niveau, phrase) = match p.optimisation() {
                Optimisation::Possible => (
                    Niveau::Info,
                    "Des versions plus rapides des logiciels existent pour ton processeur.",
                ),
                Optimisation::Faite => (
                    Niveau::Ok,
                    "Les logiciels sont déjà ceux faits pour ton processeur.",
                ),
                Optimisation::Inutile => (
                    Niveau::Info,
                    "Ton processeur utilise déjà les versions qui lui conviennent.",
                ),
            };
            let bouton = (p.optimisation() == Optimisation::Possible).then(|| {
                let q = Question {
                    titre: "Optimiser pour ce processeur ?".into(),
                    texte: "Givre remplace ses logiciels par des versions faites pour ton \
                            processeur. Il faut télécharger beaucoup de fichiers, puis \
                            redémarrer. Garde le PC allumé jusqu'à la fin."
                        .into(),
                    bouton: "Optimiser",
                    destructeur: false,
                    action: Action::new(
                        &["optimise"],
                        "Optimisation pour ce processeur",
                        "C'est optimisé. Redémarre le PC pour en profiter.",
                    ),
                };
                button::suggested("Optimiser pour ce processeur")
                    .on_press_maybe(si_libre(app, Message::Demander(q)))
            });
            c.push(section(
                "Processeur",
                carte(ligne(
                    app,
                    Some(pastille(niveau)),
                    column::with_capacity(2)
                        .push(text::heading(if p.nom.is_empty() {
                            "Inconnu"
                        } else {
                            &p.nom
                        }))
                        .push(text::body(phrase)),
                    bouton.into_iter().map(Element::from).collect(),
                )),
            ))
            .into()
        }))
}

fn carte_profil<'a>(
    app: &Centre,
    id: &'static str,
    nom: &'static str,
    phrase: &'static str,
    choisi: bool,
) -> Element<'a, Message> {
    let e = theme::spacing();
    let action = Action::new(
        &["profil", id],
        format!("Passage au profil {nom}"),
        format!("Le profil {nom} est actif."),
    );
    let contenu = column::with_capacity(3)
        .push(
            row::with_capacity(2)
                .push(text::heading(nom).width(Length::Fill))
                .push_maybe(choisi.then(|| pastille(Niveau::Ok)))
                .height(Length::Fixed(22.))
                .align_y(Alignment::Center),
        )
        .push(text::body(phrase).height(Length::Fixed(64.)))
        .spacing(e.space_xxs)
        .width(Length::Fill);
    let fond = container(contenu)
        .padding(e.space_s)
        .class(Container::custom(move |t| {
            use cosmic::iced::widget::container::Catalog;
            let mut style = t.style(&Container::List);
            if choisi {
                style.border.width = 2.;
                style.border.color = t.cosmic().accent_color().into();
            }
            style
        }));
    button::custom(fond)
        .padding(0)
        .width(Length::Fill)
        .class(Button::ListItem(theme::active().cosmic().radius_s()))
        .name(nom)
        .description(if choisi { "Profil actif" } else { phrase })
        // Le profil actif reste lisible : il ne se grise pas, il ne fait rien.
        .force_enabled(choisi)
        .on_press_maybe(if choisi {
            None
        } else {
            si_libre(app, Message::Faire(action))
        })
        .into()
}

// ---------------------------------------------------------------- mises à jour

/// Ce que la dernière version de Givre apporte, lisible sans Internet.
const NOUVEAUTES: &str = "/usr/share/givre/aide/nouveautes.html";

fn mises_a_jour<'a>(app: &'a Centre, corps: Corps<'a>) -> Corps<'a> {
    corps
        .push(titre_page("Mises à jour", "Garde ton PC sûr et rapide."))
        .push_maybe((app.pretes > 0).then(|| maj_a_l_arret(app)))
        .push(selon(&app.etat, |x| {
            let m = &x.mises_a_jour;
            let (niveau, titre) = match m.nombre {
                0 => (Niveau::Ok, "Ton PC est à jour".to_owned()),
                1 => (Niveau::Info, "1 mise à jour disponible".to_owned()),
                n => (Niveau::Info, format!("{n} mises à jour disponibles")),
            };
            let verifie = match m.verifie_le.as_deref().filter(|d| !d.is_empty()) {
                Some(d) => format!("Vérifié le {}", date(d)),
                None => "Pas encore vérifié".to_owned(),
            };
            let (niveau, titre) = if m.nombre == 0 && m.verifie_le.is_none() {
                (Niveau::Info, "Cherche s'il y a du nouveau".to_owned())
            } else {
                (niveau, titre)
            };
            let verifier = Action::new(
                &["maj", "--verifie"],
                "Recherche des mises à jour",
                "La recherche est finie.",
            );
            let installer = Action::new(&["maj"], "Mise à jour du PC", A_JOUR);
            let mut boutons = vec![
                button::standard("Vérifier")
                    .on_press_maybe(si_libre(app, Message::Faire(verifier)))
                    .into(),
            ];
            if m.nombre == 0 {
                boutons.insert(
                    0,
                    button::text("Nouveautés")
                        .on_press(Message::OuvrirFichier(NOUVEAUTES.to_owned()))
                        .into(),
                );
            } else {
                boutons.push(
                    if app.pretes > 0 {
                        button::standard("Mettre à jour maintenant")
                    } else {
                        button::suggested("Mettre à jour maintenant")
                    }
                    .on_press_maybe(si_libre(app, Message::Faire(installer)))
                    .into(),
                );
            }
            let textes = column::with_capacity(2)
                .push(text::heading(titre))
                .push(discret(verifie));
            carte(ligne(app, Some(pastille(niveau)), textes, boutons))
        }))
        .push(points_de_retour(app))
}

/// Mises à jour déjà téléchargées : elles s'installent en éteignant ou en redémarrant.
fn maj_a_l_arret(app: &Centre) -> Element<'_, Message> {
    let e = theme::spacing();
    let demander = |option, nom: &str, bouton| {
        Message::Demander(Question {
            titre: format!("{nom} ?"),
            texte: "Enregistre ton travail : les applications vont se fermer. \
                    N'éteins pas le PC pendant la mise à jour."
                .into(),
            bouton,
            destructeur: false,
            action: Action::new(
                &["maj", option],
                nom,
                "Le bureau va se fermer dans quelques secondes.",
            ),
        })
    };
    let redemarrer = demander("--redemarre", "Mettre à jour et redémarrer", "Redémarrer");
    let arreter = demander("--arrete", "Mettre à jour et arrêter", "Arrêter");
    let (titre, quand) = match app.pretes {
        1 => (
            "1 mise à jour est prête".to_owned(),
            "Elle s'installe quand tu redémarres ou arrêtes le PC.",
        ),
        n => (
            format!("{n} mises à jour sont prêtes"),
            "Elles s'installent quand tu redémarres ou arrêtes le PC.",
        ),
    };
    let textes = column::with_capacity(2)
        .push(text::heading(titre))
        .push(text::body(quand));
    carte(
        column::with_capacity(2)
            .push(ligne(app, Some(pastille(Niveau::Info)), textes, Vec::new()))
            .push(
                row::with_capacity(2)
                    .push(
                        button::suggested("Mettre à jour et redémarrer")
                            .on_press_maybe(si_libre(app, redemarrer)),
                    )
                    .push(
                        button::standard("Mettre à jour et arrêter")
                            .on_press_maybe(si_libre(app, arreter)),
                    )
                    .spacing(e.space_xs)
                    .wrap(),
            )
            .spacing(e.space_s),
    )
}

/// Posé par la commande « givre » quand un retour en arrière attend le redémarrage.
const RETOUR_PRET: &str = "/run/givre-retour";

fn points_de_retour(app: &Centre) -> Element<'_, Message> {
    let e = theme::spacing();
    let creer = Action::new(
        &["sauvegarde", "--cree", "Créé depuis Centre Givre"],
        "Création d'un point de retour",
        "Le point de retour est créé.",
    );
    if std::path::Path::new(RETOUR_PRET).exists() {
        let redemarre = Action::new(
            &["sauvegarde", "--redemarre"],
            "Redémarrage",
            "Le bureau va se fermer dans quelques secondes.",
        );
        let textes = column::with_capacity(2)
            .push(text::heading("Retour en arrière prêt"))
            .push(text::body(
                "Enregistre ton travail, puis redémarre le PC pour terminer.",
            ));
        return carte(
            column::with_capacity(2)
                .push(ligne(app, Some(pastille(Niveau::Info)), textes, Vec::new()))
                .push(
                    button::suggested("Redémarrer")
                        .on_press_maybe(si_libre(app, Message::Faire(redemarre))),
                )
                .spacing(e.space_s),
        );
    }
    // Rien à créer pendant un essai : le disque n'est pas utilisé.
    let installe = app.etat.pret().is_some() && !app.essai();
    let entete = row::with_capacity(2)
        .push(text::heading("Points de retour").width(Length::Fill))
        .push_maybe(installe.then(|| {
            button::text("Créer un point").on_press_maybe(si_libre(app, Message::Faire(creer)))
        }))
        .align_y(Alignment::Center);
    column::with_capacity(2)
        .push(entete)
        .push(selon(&app.sauvegardes, |s| {
            if s.is_empty() {
                return carte(text::body(
                    "Aucun point de retour. Il s'en crée un avant chaque mise à jour, \
                         quand Givre est installé sur le disque.",
                ));
            }
            let mut liste = widget::list_column();
            for s in s {
                let quand = date(&s.date);
                let q = Question {
                    titre: "Revenir en arrière ?".into(),
                    texte: format!(
                        "Le système reprendra son état du {quand}. Les logiciels installés \
                             depuis disparaîtront. Ferme d'abord ton travail en cours : \
                             il faudra redémarrer."
                    ),
                    bouton: "Revenir en arrière",
                    destructeur: true,
                    action: Action::new(
                        &["sauvegarde", "--restaure", &s.numero()],
                        "Retour en arrière",
                        "C'est prêt. Redémarre le PC pour terminer.",
                    ),
                };
                let nom: &str = if s.description.is_empty() {
                    "Point de retour"
                } else {
                    &s.description
                };
                liste = liste.add(
                    row::with_capacity(2)
                        .push(
                            column::with_capacity(2)
                                .push(text::body(nom))
                                .push(discret(quand.clone()))
                                .width(Length::Fill),
                        )
                        .push(
                            button::standard("Revenir ici")
                                .description(quand)
                                .on_press_maybe(si_libre(app, Message::Demander(q))),
                        )
                        .spacing(e.space_s)
                        .align_y(Alignment::Center),
                );
            }
            liste.into()
        }))
        .spacing(e.space_xxs)
        .into()
}

// ---------------------------------------------------------------- à propos

fn a_propos<'a>(app: &'a Centre, corps: Corps<'a>) -> Corps<'a> {
    let e = theme::spacing();
    let rapport = Action::new(&["rapport"], "Écriture du rapport", "Le rapport est écrit.");
    corps
        .push(
            column::with_capacity(3)
                .push(logo(96))
                .push(text::title2(app.etat.pret().map_or("Givre", |x| {
                    if x.systeme.nom.is_empty() {
                        "Givre"
                    } else {
                        &x.systeme.nom
                    }
                })))
                .push(text::body("Un système rapide, beau, et à toi."))
                .spacing(e.space_xxs)
                .align_x(Alignment::Center)
                .width(Length::Fill),
        )
        .push(selon(&app.etat, |x| {
            let s = &x.systeme;
            let mode = match s.mode.as_str() {
                "essai" => "Essai, sans installation",
                "installe" => "Installé sur le disque",
                "virtuel" => "Machine virtuelle",
                autre => autre,
            };
            let d = &x.disque;
            let disque = if d.total_go > 0. {
                format!(
                    "{} libres sur {}",
                    taille(d.libre_go * 1024.),
                    taille(d.total_go * 1024.)
                )
            } else {
                String::new()
            };
            let mut l = widget::list_column()
                .add(ligne_info("Version", s.version.clone()))
                .add(ligne_info("Noyau", s.noyau.clone()))
                .add(ligne_info("Mode", mode.to_owned()))
                .add(ligne_info("Nom du PC", s.nom_machine.clone()))
                .add(ligne_info("Processeur", x.processeur.nom.clone()));
            for g in &x.graphique {
                l = l.add(ligne_info("Carte graphique", g.nom.clone()));
            }
            l.add(ligne_info(
                "Mémoire",
                memoire(x.memoire.utilise_mo, x.memoire.total_mo),
            ))
            .add(ligne_info("Disque", disque))
            .into()
        }))
        .push_maybe(app.windows.then(|| {
            let demande = Question {
                titre: "Redémarrer sous Windows ?".into(),
                texte: "Enregistre ton travail : les applications vont se fermer.".into(),
                bouton: "Redémarrer",
                destructeur: false,
                action: Action::new(
                    &["windows", "--direct"],
                    "Redémarrage sous Windows",
                    "Le PC redémarre.",
                ),
            };
            carte(ligne(
                app,
                None,
                column::with_capacity(2)
                    .push(text::heading("Windows est aussi sur ce PC"))
                    .push(text::body(
                        "Le PC redémarre et ouvre Windows une seule fois. Au démarrage suivant, \
                         Givre revient.",
                    )),
                vec![
                    button::standard("Redémarrer sous Windows")
                        .on_press_maybe(si_libre(app, Message::Demander(demande)))
                        .into(),
                ],
            ))
        }))
        .push(carte(ligne(
            app,
            None,
            column::with_capacity(2)
                .push(text::heading("Besoin d'aide ?"))
                .push(text::body(
                    "Le rapport décrit ton PC et ses erreurs, pour trouver un problème.",
                )),
            vec![
                button::standard("Écrire le rapport")
                    .on_press_maybe(si_libre(app, Message::Faire(rapport)))
                    .into(),
            ],
        )))
}

// ---------------------------------------------------------------- bienvenue

const USAGES: [(Page, &str); 5] = [
    (Page::Jeux, "Jouer"),
    (Page::Bureautique, "Travailler"),
    (Page::Developpement, "Programmer"),
    (Page::Ia, "Utiliser l'IA"),
    (Page::Internet, "Naviguer et discuter"),
];

fn bienvenue(app: &Centre) -> Element<'_, Message> {
    let e = theme::spacing();
    let essai = app.essai();
    let mut c = column::with_capacity(6)
        .push(logo(72))
        .push(text::title2("Bienvenue sur Givre"))
        .spacing(e.space_xs)
        .align_x(Alignment::Center)
        .width(Length::Fill)
        .max_width(620.);
    if essai {
        c = c.push(carte_installation(app));
    }
    c = c.push(text::body(
        "Que veux-tu faire avec ce PC ? Je prépare le nécessaire.",
    ));

    let mut choix = widget::list_column();
    for (p, nom) in USAGES {
        let manque = conseilles(app, p);
        let detail = match &app.liste {
            Charge::Attente => "Lecture en cours…".to_owned(),
            Charge::Erreur(_) => "Liste indisponible".to_owned(),
            Charge::Pret(_) if manque.is_empty() => "Tout est déjà là".to_owned(),
            Charge::Pret(_) => poids(&manque),
        };
        choix = choix.add(
            row::with_capacity(3)
                .push(icon::from_name(p.icone()).size(24).icon())
                .push(
                    column::with_capacity(2)
                        .push(text::heading(nom))
                        .push(discret(detail))
                        .width(Length::Fill),
                )
                .push(
                    widget::toggler(app.usages.contains(&p))
                        .on_toggle(move |oui| Message::Usage(p, oui)),
                )
                .spacing(e.space_s)
                .align_y(Alignment::Center),
        );
    }
    c = c.push(choix);
    if let Charge::Erreur(raison) = &app.liste {
        c = c.push(panne(raison));
    }

    let choisis = a_preparer(app);
    let principal = if choisis.is_empty() {
        button::suggested("Commencer").on_press(Message::Aller(Page::Accueil))
    } else {
        button::suggested(format!("Installer ({})", poids(&choisis)))
            .on_press_maybe(si_libre(app, Message::ToutPreparer))
    };
    c = c.push(
        row::with_capacity(2)
            .push_maybe(
                (!choisis.is_empty())
                    .then(|| button::text("Plus tard").on_press(Message::Aller(Page::Accueil))),
            )
            .push(principal)
            .spacing(e.space_xs),
    );
    container(c).center_x(Length::Fill).into()
}

// ---------------------------------------------------------------- barre du bas

pub fn barre(app: &Centre) -> Option<Element<'_, Message>> {
    let e = theme::spacing();
    let avis = app.avis.as_ref().map(|a| {
        row::with_capacity(3)
            .push(pastille(Niveau::Erreur))
            .push(text::body(a).width(Length::Fill))
            .push(button::text("Fermer").on_press(Message::FermerBarre))
            .spacing(e.space_s)
            .align_y(Alignment::Center)
    });
    let travail = app.travail.as_ref().map(|t| suivi(app, t));
    if avis.is_none() && travail.is_none() {
        return None;
    }
    Some(carte(
        column::with_capacity(2)
            .push_maybe(avis)
            .push_maybe(travail)
            .spacing(e.space_xs),
    ))
}

/// Chemin de fichier donné par la dernière ligne (« givre rapport »).
fn chemin(t: &Travail) -> Option<String> {
    if t.action.arguments.first()? != "rapport" {
        return None;
    }
    let ligne = t.lignes.back()?;
    ligne.find('/').map(|i| ligne[i..].trim().to_owned())
}

fn suivi<'a>(app: &'a Centre, t: &'a Travail) -> Element<'a, Message> {
    let e = theme::spacing();
    let (marque, titre, detail): (Element<'a, Message>, &str, String) = match &t.fin {
        None => (
            widget::indeterminate_circular().size(22.).into(),
            &t.action.titre,
            match (t.etape.as_str(), app.ferme_a_la_fin()) {
                (_, true) => "La fenêtre se fermera à la fin.".into(),
                ("", _) => "En cours…".into(),
                (etape, _) => etape.to_owned(),
            },
        ),
        Some(Fin::Reussite(s)) => (pastille(Niveau::Ok), &t.action.titre, s.clone()),
        Some(Fin::Echec(s)) => (pastille(Niveau::Erreur), &t.action.titre, s.clone()),
    };
    let en_cours = t.fin.is_none();
    let mut ligne = row::with_capacity(6)
        .push(marque)
        .push(
            column::with_capacity(2)
                .push(text::heading(titre))
                .push(text::body(detail))
                .width(Length::Fill),
        )
        .spacing(e.space_s)
        .align_y(Alignment::Center);
    if let (true, Some(p)) = (en_cours, t.part) {
        ligne = ligne.push(text::heading(format!("{:.0} %", p * 100.)));
    }
    if let (Some(Fin::Reussite(_)), Some(c)) = (&t.fin, chemin(t)) {
        ligne = ligne.push(button::suggested("Ouvrir").on_press(Message::OuvrirFichier(c)));
    }
    ligne = ligne.push(
        button::text(if app.details { "Masquer" } else { "Détails" }).on_press(Message::Details),
    );
    if !en_cours {
        ligne = ligne.push(button::standard("Fermer").on_press(Message::FermerBarre));
    }

    let mut c = column::with_capacity(3).push(ligne).spacing(e.space_xs);
    if let (true, Some(p)) = (en_cours, t.part) {
        c = c.push(widget::determinate_linear(p).width(Length::Fill));
    }
    if app.details {
        c = c.push(details(t));
    }
    c.into()
}

fn details(t: &Travail) -> Element<'_, Message> {
    let e = theme::spacing();
    let texte = if t.lignes.is_empty() {
        "Rien à montrer pour l'instant.".to_owned()
    } else {
        let lignes: Vec<&str> = t.lignes.iter().map(String::as_str).collect();
        lignes.join("\n")
    };
    column::with_capacity(2)
        .push(
            widget::scrollable(container(text::monotext(texte)).width(Length::Fill))
                .anchor_bottom()
                .width(Length::Fill)
                .height(Length::Fixed(150.)),
        )
        .push(
            container(button::text("Copier").on_press(Message::CopierDetails))
                .align_right(Length::Fill),
        )
        .spacing(e.space_xxs)
        .into()
}

// ---------------------------------------------------------------- dialogues

pub fn dialogue(d: &Dialogue) -> Element<'_, Message> {
    match d {
        Dialogue::Question(q) => widget::dialog()
            .title(&q.titre)
            .body(&q.texte)
            .primary_action(
                if q.destructeur {
                    button::destructive(q.bouton)
                } else {
                    button::suggested(q.bouton)
                }
                .on_press(Message::Valider),
            )
            .secondary_action(button::standard("Annuler").on_press(Message::AnnulerDialogue)),
        Dialogue::Fermeture => widget::dialog()
            .title("Un travail est en cours")
            .body(
                "L'interrompre pourrait abîmer le système. \
                 La fenêtre peut se fermer toute seule dès que c'est fini.",
            )
            .primary_action(button::suggested("Fermer à la fin").on_press(Message::FermerALaFin))
            .secondary_action(button::standard("Garder ouvert").on_press(Message::AnnulerDialogue)),
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installe_plusieurs_logiciels() {
        let l = |id: &str| Logiciel {
            id: id.into(),
            nom: id.into(),
            ..Default::default()
        };
        let (a, b) = (l("steam"), l("heroic"));
        assert_eq!(installer(&[&a]).titre, "Installation de steam");
        assert_eq!(
            installer(&[&a, &b]).arguments,
            ["installe", "steam", "heroic"]
        );
    }

    #[test]
    fn cherche_sans_accents_ni_majuscules() {
        let l = |id: &str, nom: &str, description: &str| Logiciel {
            id: id.into(),
            nom: nom.into(),
            description: description.into(),
            ..Default::default()
        };
        let liste = [
            l("epic", "Epic Games", "La boutique d'Epic Games, celle de Fortnite."),
            l("numeriser", "Numériser", "Numériser des feuilles avec ton scanner."),
            l("spotify", "Spotify", "Ta musique."),
            l("obs", "OBS Studio", "Enregistrer tes parties et diffuser en direct."),
            l("gimp", "GIMP", "Retoucher des photos et des images."),
            l("foliate", "Foliate", "Lire tes livres numériques, les fichiers .epub."),
        ];
        let noms = |r: &str| -> Vec<&str> {
            chercher(&liste, r).iter().map(|l| l.id.as_str()).collect()
        };
        assert_eq!(noms("num"), ["numeriser", "foliate"]);
        assert_eq!(noms("NUMÉ"), ["numeriser", "foliate"]);
        assert_eq!(noms("nume\u{301}r"), ["numeriser", "foliate"]);
        assert_eq!(noms("fort"), ["epic"]);
        assert_eq!(noms("  games   epic "), ["epic"]);
        assert_eq!(noms("Photoshop"), ["gimp"]);
        assert_eq!(noms("epub"), ["foliate"]);
        // au milieu d'un nom, à partir de trois lettres
        assert_eq!(noms("tif"), ["spotify"]);
        assert!(noms("ti").is_empty() && noms("xyz").is_empty());
    }
}
