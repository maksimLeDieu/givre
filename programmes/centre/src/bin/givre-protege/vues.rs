//! Ce que la fenêtre dessine.

use crate::dates::{capitale, dite};
use crate::effaces::Efface;
use crate::fenetre::{CHAMP, Etape, Fenetre, Message};
use crate::moteur::{Cours, Copie, Disque, Version, nombre, taille};
use crate::{Ouverture, effaces};
use cosmic::Element;
use cosmic::iced::core::Border;
use cosmic::iced::{Alignment, Background, Color, Length};
use cosmic::theme::{self, Container};
use cosmic::widget::{self, button, column, container, icon, list, row, settings, text};
use std::borrow::Cow;
use std::path::Path;

/// En attendant ce que Givre garde sur ce PC. Le mot de passe n'est demandé que si des fichiers sont verrouillés.
pub const GARDE: Etape = Etape::Attente("Je regarde ce que Givre a gardé", "Si tu as verrouillé des fichiers, il te demande ton mot de passe avant de montrer leurs anciennes versions.");
/// Au-delà, on cherche par le nom.
const LIGNES: usize = 80;

pub fn retour<'a>() -> Element<'a, Message> {
    button::icon(icon::from_name("go-previous-symbolic")).tooltip("Retour").on_press(Message::Retour).into()
}

pub fn page(f: &Fenetre) -> Element<'_, Message> {
    let corps = match &f.etape {
        Etape::Accueil => accueil(f),
        Etape::Disques(l) => disques(f, l.as_deref()),
        Etape::Saisie(d) => saisie(f, d),
        Etape::Attente(titre, texte) => milieu(vec![widget::indeterminate_circular().size(48.).into(), title(*titre), phrase(*texte)]),
        Etape::NouvelleCle(c) => cle(&c.cle, !c.assez_de_place),
        Etape::Cle(c) => cle(c, false),
        Etape::Copie => travail(f, true),
        Etape::Retour => travail(f, false),
        Etape::Dates(l) => dates(l),
        Etape::Contenu(c, l) => contenu(c, l),
        Etape::Fini(titre, texte, _) => milieu(vec![rond("object-select-symbolic", Teinte::Reussite), title(*titre), phrase(texte)]),
        Etape::Arret => milieu(vec![
            rond("dialog-warning-symbolic", Teinte::Attention),
            title("Arrêter les copies ?"),
            phrase("Celle qui est sur le disque y reste, mais elle ne suivra plus tes fichiers. Pour l'ouvrir un jour, il faudra sa clé de secours : l'as-tu notée ?"),
        ]),
        Etape::Versions(l) => versions(f, l),
        Etape::Effaces => liste_effaces(f),
        Etape::Etats(l) => etats(l),
        Etape::Rate(raison) => milieu(vec![rond("dialog-warning-symbolic", Teinte::Attention), title("Ça n'a pas marché"), phrase(raison)]),
    };
    container(corps).width(Length::Fill).height(Length::Fill).padding([0, theme::spacing().space_s]).into()
}

pub fn pied(f: &Fenetre) -> Option<Element<'_, Message>> {
    let texte = |t, m| Some(button::text(t).on_press(m).into());
    let (gauche, droite): (Option<Element<'_, Message>>, Element<'_, Message>) = match &f.etape {
        Etape::Saisie(_) => (None, button::suggested("Ouvrir la copie").on_press_maybe(cle_entiere(&f.saisie).then_some(Message::Saisi)).into()),
        Etape::NouvelleCle(_) => (texte("Copier plus tard", Message::Retour), button::suggested("Je l'ai notée, copier maintenant").on_press(Message::Copier).into()),
        Etape::Cle(_) => (None, button::suggested("Je l'ai notée").on_press(Message::Retour).into()),
        Etape::Copie | Etape::Retour => {
            // la fin ne s'arrête plus : quelques secondes, et la copie est sûre
            let possible = f.cours.as_ref().is_some_and(|c| c.quoi != "verifie") && !f.arret;
            let b = button::standard(if f.arret { "Arrêt…" } else { "Arrêter" }).on_press_maybe(possible.then_some(Message::Arreter));
            return Some(container(b).center_x(Length::Fill).padding([0, 0, 8, 0]).into());
        }
        Etape::Fini(_, _, p) => (texte("Fermer", Message::Fermer), button::suggested(if p.is_dir() { "Ouvrir le dossier" } else { "Montrer le fichier" }).on_press(Message::Montrer(p.clone())).into()),
        Etape::Arret => (texte("Annuler", Message::Retour), button::destructive("Arrêter les copies").on_press(Message::Couper).into()),
        Etape::Rate(_) => (None, button::suggested("D'accord").on_press(Message::Retour).into()),
        Etape::Effaces if !f.effaces.is_empty() => (texte("Voir mon dossier comme il était…", Message::Etats), widget::space::horizontal().width(0).into()),
        _ => return None,
    };
    let barre = row::with_capacity(3).push_maybe(gauche).push(widget::space::horizontal()).push(droite).align_y(Alignment::Center);
    Some(container(barre).padding([0, 16, 8, 16]).width(Length::Fill).into())
}

// ------------------------------------------------------------ la copie sur un autre disque

fn accueil(f: &Fenetre) -> Element<'_, Message> {
    let e = &f.etat;
    let sur = format!("« {} »", e.disque);
    let (icone, teinte, titre, texte): (_, _, Cow<'_, str>, Cow<'_, str>) = if let Some(c) = &f.cours {
        ("security-high-symbolic", Teinte::Accent, "Une copie est en cours".into(), avance(c).into())
    } else if !e.actif {
        ("security-medium-symbolic", Teinte::Attention, "Tes fichiers ne sont que sur ce PC".into(), "Si son disque lâche ou si on te le vole, ils sont perdus. Givre peut les copier tout seul sur un autre disque, une fois par jour.".into())
    } else if e.reussie == Some(false) {
        ("security-low-symbolic", Teinte::Attention, "La dernière copie n'est pas finie".into(), e.message.as_str().into())
    } else if e.derniere == 0 && e.retrouvee {
        ("security-medium-symbolic", Teinte::Accent, "Ta copie est retrouvée".into(), format!("Elle est sur {sur}. Tes fichiers reviennent dans un nouveau dossier de ce PC.").into())
    } else if e.derniere == 0 {
        ("security-medium-symbolic", Teinte::Accent, "Tout est prêt".into(), format!("Il reste à faire la première copie sur {sur}. C'est la plus longue.").into())
    } else if f.age() >= 8 {
        ("security-medium-symbolic", Teinte::Attention, format!("La dernière copie a {} jours", f.age()).into(), format!("Branche {sur} : la suivante se fera toute seule.").into())
    } else {
        let manque = if e.partielle { " Quelques fichiers n'ont pas pu être lus." } else { "" };
        ("security-high-symbolic", Teinte::Reussite, "Tes fichiers sont protégés".into(), format!("Dernière copie {}, sur {sur}.{manque}", f.quand()).into())
    };
    // après une réinstallation, on revient d'abord chercher ses fichiers ; avant la toute première copie, il n'y a rien à rapporter
    let a_rapporter = e.derniere == 0 && e.retrouvee;
    let vide = e.derniere == 0 && !e.retrouvee;
    let action: Element<'_, Message> = if f.cours.is_some() {
        widget::determinate_linear(f.cours.as_ref().map_or(0., |c| c.part / 100.).clamp(0., 1.)).width(Length::Fixed(280.)).into()
    } else if !e.actif {
        button::suggested("Choisir un disque").on_press(Message::Disques { reprise: false }).into()
    } else if f.branche() && !a_rapporter {
        button::suggested("Copier maintenant").on_press(Message::Copier).into()
    } else if f.branche() {
        button::suggested("Rapporter mes fichiers").on_press(Message::Dates).into()
    } else {
        discret(format!("{sur} n'est pas branché."))
    };
    let tete = column::with_capacity(4).push(rond(icone, teinte)).push(title(titre)).push(phrase(texte)).push(container(action).padding([8, 0, 0, 0])).spacing(theme::spacing().space_xs).align_x(Alignment::Center).max_width(440.);

    let efface = || ligne("user-trash-symbolic", "Retrouver un fichier effacé", "Parmi ce que Givre garde sur ce PC, un mois au plus", Message::Perdus);
    let liste = if e.actif {
        settings::section()
            .add_maybe(if a_rapporter {
                Some(ligne("security-high-symbolic", "Copier ce PC", "À côté de l'ancienne copie, qui reste", Message::Copier))
            } else {
                (!vide).then(|| ligne("folder-download-symbolic", "Rapporter mes fichiers", "Depuis la copie, à la date de ton choix", Message::Dates))
            })
            .add(efface())
            .add(ligne("dialog-password-symbolic", "Clé de secours", "Elle ouvre la copie sur n'importe quel autre PC", Message::VoirCle))
            .add(ligne("drive-harddisk-usb-symbolic", "Changer de disque", "L'ancienne copie reste sur l'ancien", Message::Disques { reprise: false }))
            .add(ligne("process-stop-symbolic", "Arrêter les copies", "Celle qui est faite reste sur le disque", Message::Arret))
    } else {
        settings::section().add(efface()).add(ligne("dialog-password-symbolic", "J'ai déjà une copie de Givre", "Sur un disque, avec sa clé de secours", Message::Disques { reprise: true }))
    };
    defile(vec![container(tete).center_x(Length::Fill).padding([8, 0, 16, 0]).into(), liste.into()])
}

fn disques<'a>(f: &'a Fenetre, l: Option<&'a [Disque]>) -> Element<'a, Message> {
    let (reprise, l) = (f.reprise, l.unwrap_or_default());
    if l.is_empty() {
        let texte = if reprise { "Branche celui qui contient ta copie : il apparaît ici tout seul." } else { "Ou une grande clé USB : il apparaît ici tout seul. Rien n'y sera effacé." };
        return milieu(vec![rond("drive-harddisk-usb-symbolic", Teinte::Accent), title("Branche un disque externe"), phrase(texte), container(widget::indeterminate_circular().size(24.)).padding([12, 0, 0, 0]).into()]);
    }
    let mut liste = settings::section();
    for d in l {
        let place = match d.libre {
            Some(n) => format!("{}, dont {} libres", taille(d.taille), taille(n)),
            None => taille(d.taille),
        };
        let (icone, ou) = if d.amovible { ("drive-harddisk-usb-symbolic", "Disque branché") } else { ("drive-harddisk-symbolic", "Disque dans le PC") };
        liste = if f.actuel(d) {
            liste.add(settings::item::builder(d.nom.as_str()).description(format!("{ou}, {place}")).icon(pastille(icone)).control(discret("C'est lui en ce moment")))
        } else {
            liste.add(ligne(icone, d.nom.as_str(), format!("{ou}, {place}"), Message::Choisir(d.clone())))
        };
    }
    let (titre, texte) = if reprise { ("Où est ta copie ?", "Choisis le disque, puis tape la clé que tu avais notée.") } else { ("Où copier tes fichiers ?", "Rien n'est effacé sur le disque : la copie est un dossier de plus, illisible sans ta clé.") };
    defile(vec![entete(titre, texte), liste.into(), discret("Un disque que tu branches apparaît ici tout seul.")])
}

/// Quatre groupes de quatre par ligne : facile à recopier et à relire.
fn cle(c: &str, juste: bool) -> Element<'_, Message> {
    let groupes: Vec<_> = c.trim().split('-').collect();
    let lignes = groupes.chunks(4).map(|l| text::monotext(l.join("  ")).size(24).into()).collect::<Vec<_>>();
    let carte = container(column::with_children(lignes).spacing(10).align_x(Alignment::Center)).center_x(Length::Fill).padding([20, 12]).class(Container::List);
    let mut l = vec![
        rond("dialog-password-symbolic", Teinte::Accent),
        title("Ta clé de secours"),
        container(carte).padding([8, 0]).width(Length::Fill).into(),
        phrase("Note-la sur papier, ou prends-la en photo avec ton téléphone. Si ce PC tombe en panne ou si on te le vole, elle seule ouvre la copie."),
    ];
    if juste {
        l.push(discret("Ce disque a moins de place libre que ce que prennent tes fichiers. Les jeux et ce qui se retélécharge restent de côté, donc ça peut suffire. Sinon, Givre te le dira."));
    }
    milieu(l)
}

fn saisie<'a>(f: &'a Fenetre, d: &'a Disque) -> Element<'a, Message> {
    let champ = widget::text_input("XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX", &f.saisie).id(CHAMP.clone()).on_input(Message::Saisie).on_submit(|_| Message::Saisi).width(Length::Fill);
    let reste = SIGNES.saturating_sub(signes(&f.saisie));
    let dit = match (&f.refus, reste) {
        (Some(r), _) => capitale(r),
        (None, 0) => "La clé est entière.".into(),
        (None, SIGNES) => "32 signes, avec ou sans les tirets. Il n'y a ni zéro, ni un, ni O, ni I.".into(),
        (None, n) => format!("Encore {}.", nombre(n as u64, "signe")),
    };
    milieu(vec![rond("dialog-password-symbolic", if f.refus.is_some() { Teinte::Attention } else { Teinte::Accent }), title("Ta clé de secours"), phrase(format!("Celle que tu as notée quand la copie a été faite sur « {} ».", d.nom)), container(champ).padding([8, 0, 0, 0]).into(), discret(dit)])
}

const SIGNES: usize = 32;

fn signe(c: char) -> bool {
    c.is_ascii_uppercase() && !matches!(c, 'I' | 'O') || ('2'..='9').contains(&c)
}

fn signes(t: &str) -> usize {
    t.chars().filter(|c| signe(*c)).count()
}

/// Ce que la personne tape, en capitales, sans les signes qu'une clé n'a jamais.
pub fn cle_propre(t: &str) -> String {
    let mut n = 0;
    let garde = |c: &char| {
        n += usize::from(signe(*c));
        (signe(*c) && n <= SIGNES) || matches!(c, '-' | ' ')
    };
    t.to_uppercase().chars().filter(garde).take(2 * SIGNES).collect()
}

pub fn cle_entiere(t: &str) -> bool {
    signes(t) == SIGNES
}

/// « 1,2 Go sur 3,4 Go. Encore 2 min environ. »
fn avance(c: &Cours) -> String {
    if c.quoi == "verifie" {
        return "Givre relit une partie de ce qui est sur le disque.".into();
    }
    if c.total == 0 {
        return "Je compte tes fichiers.".into();
    }
    let reste = match c.reste {
        0 => String::new(),
        s @ 1..=7 => format!(" Encore {s} s."),
        s @ 8..=55 => format!(" Encore {} s environ.", s.div_ceil(5) * 5),
        s @ 56..=3599 => format!(" Encore {} min environ.", s.div_ceil(60)),
        s => format!(" Encore {} h {:02} environ.", s / 3600, s % 3600 / 60),
    };
    format!("{} sur {}.{reste}", taille(c.fait), taille(c.total))
}

fn travail(f: &Fenetre, copie: bool) -> Element<'_, Message> {
    let c = f.cours.as_ref();
    let part = c.filter(|c| c.total > 0 && c.quoi != "verifie").map(|c| (c.part / 100.).clamp(0., 1.));
    let cercle: Element<'_, Message> = match part {
        Some(p) => widget::determinate_circular(p).size(132.).bar_height(8.).into(),
        None => widget::indeterminate_circular().size(132.).bar_height(8.).into(),
    };
    let dedans = container(text::title3(part.map(|p| format!("{:.0} %", (p * 100.).min(99.))).unwrap_or_default())).center(Length::Fixed(132.));
    let titre = match c {
        None => "Un instant",
        Some(c) if c.quoi == "verifie" => "Dernière vérification",
        Some(_) if copie => "Je copie tes fichiers",
        Some(_) => "Tes fichiers reviennent",
    };
    let texte = match c {
        _ if f.arret && copie => "J'arrête. Ce qui est déjà copié servira la prochaine fois.".to_owned(),
        _ if f.arret => "J'arrête.".into(),
        None => format!("Givre te demande ton mot de passe pour {} sur le disque.", if copie { "écrire" } else { "lire ce qui est" }),
        Some(c) => avance(c),
    };
    let suite = if c.is_some() { "Tu peux fermer cette fenêtre : ça continue, et Givre te dira quand c'est fini." } else { "" };
    milieu(vec![cosmic::iced::widget::stack([cercle, dedans.into()]).into(), title(titre), phrase(texte), discret(suite)])
}

fn dates(l: &[Copie]) -> Element<'_, Message> {
    let mut liste = settings::section();
    for c in l {
        liste = liste.add(ligne("document-open-recent-symbolic", capitale(&c.quand()), c.octets.map(taille).unwrap_or_default(), Message::Contenu(c.clone())));
    }
    defile(vec![entete("Tes fichiers, à quelle date ?", "Ils reviennent dans un nouveau dossier. Ceux que tu as maintenant ne changent pas."), liste.into()])
}

fn contenu<'a>(c: &'a Copie, l: &'a [String]) -> Element<'a, Message> {
    let tout = settings::section().add(ligne("folder-download-symbolic", "Tout rapporter", c.octets.map(taille).unwrap_or_default(), Message::Rapporter(c.clone(), None)));
    let mut liste = settings::section().title("Ou un seul dossier");
    for d in l {
        liste = liste.add(ligne("folder-symbolic", d.as_str(), "", Message::Rapporter(c.clone(), Some(d.clone()))));
    }
    let mut corps = vec![entete(capitale(&c.quand()), "Que veux-tu retrouver ?"), tout.into()];
    if !l.is_empty() {
        corps.push(liste.into());
    }
    defile(corps)
}

// ------------------------------------------------------------ ce que Givre garde sur ce PC

fn versions<'a>(f: &'a Fenetre, l: &'a [Version]) -> Element<'a, Message> {
    let Ouverture::Versions(chemin) = &f.ouverture else { return widget::Space::new().into() };
    let nom = nom(chemin);
    if l.is_empty() {
        return milieu(vec![
            rond("document-open-recent-symbolic", Teinte::Accent),
            title("Pas d'autre version"),
            phrase(format!("« {nom} » n'a pas changé depuis que Givre regarde. Il garde tes fichiers toutes les heures, et les versions un mois au plus.")),
        ]);
    }
    let mut liste = settings::section();
    for v in l {
        let boutons = row::with_capacity(2)
            .push(button::icon(icon::from_name("view-reveal-symbolic")).tooltip("Regarder").on_press(Message::Regarder(v.garde.clone())))
            .push(button::standard("Reprendre").on_press(Message::Reprendre(v.clone())))
            .spacing(theme::spacing().space_xxs)
            .align_y(Alignment::Center);
        let detail = v.octets.map_or_else(|| "Le dossier comme il était".to_owned(), taille);
        liste = liste.add(settings::item::builder(capitale(&dite(v.date))).description(detail).icon(pastille("document-open-recent-symbolic")).control(boutons));
    }
    defile(vec![entete(court(&nom, 36), "La version que tu reprends se pose à côté : ton fichier d'aujourd'hui ne change pas."), liste.into()])
}

fn liste_effaces(f: &Fenetre) -> Element<'_, Message> {
    if f.effaces.is_empty() {
        return if f.cherche {
            milieu(vec![widget::indeterminate_circular().size(48.).into(), title("Je cherche ce qui a disparu"), phrase("Je compare tes dossiers à ce que Givre a gardé.")])
        } else {
            milieu(vec![rond("object-select-symbolic", Teinte::Reussite), title("Rien n'a disparu"), phrase("Aucun fichier effacé parmi ce que Givre garde. Regarde aussi dans la corbeille.")])
        };
    }
    let mots: Vec<_> = f.filtre.split_whitespace().map(simple).collect();
    let garde = |e: &&Efface| {
        let p = simple(&e.place.to_string_lossy());
        mots.iter().all(|m| p.contains(m))
    };
    let trouves: Vec<_> = f.effaces.iter().filter(garde).collect();
    let champ = widget::search_input("Chercher par le nom", &f.filtre).id(CHAMP.clone()).on_input(Message::Filtre).width(Length::Fill);
    let champ = if f.filtre.is_empty() { champ } else { champ.on_clear(Message::Filtre(String::new())) };
    let mut liste = settings::section();
    for e in trouves.iter().take(LIGNES) {
        liste = liste.add(efface(f, e));
    }
    let suite = match trouves.len() {
        0 => "Aucun fichier effacé ne porte ce nom.".to_owned(),
        n if n > LIGNES => format!("Et {} : cherche par le nom.", nombre((n - LIGNES) as u64, "autre")),
        _ if f.cherche => "Je cherche encore…".into(),
        _ => String::new(),
    };
    let mut corps = vec![entete("Retrouver un fichier effacé", "Voici ce qui n'est plus dans tes dossiers, mais que Givre garde encore. Il le remet à sa place."), champ.into()];
    if !trouves.is_empty() {
        corps.push(liste.into());
    }
    corps.push(discret(suite));
    defile(corps)
}

fn efface<'a>(f: &'a Fenetre, e: &'a Efface) -> Element<'a, Message> {
    let ou = e.place.parent().filter(|p| !p.as_os_str().is_empty()).map(|p| court(&p.to_string_lossy().replace('/', " › "), 40));
    let quoi = e.dossier.map_or_else(|| taille(e.octets), |n| format!("{}, {}", nombre(n, "fichier"), taille(e.octets)));
    let bouton: Element<'_, Message> = match f.remis.get(&e.place) {
        Some(None) => widget::indeterminate_circular().size(24.).into(),
        Some(Some(p)) => row::with_capacity(2)
            .push(icon::from_name("object-select-symbolic").size(16).icon())
            .push(button::text("Montrer").on_press(Message::Montrer(p.clone())))
            .spacing(theme::spacing().space_xxs)
            .align_y(Alignment::Center)
            .into(),
        None => button::standard("Remettre").on_press(Message::Remettre(e.clone())).into(),
    };
    // la dernière fois que Givre l'a vu : il a disparu entre cette heure et la suivante
    let detail = match (f.remis.get(&e.place), ou) {
        (Some(Some(_)), ou) => format!("Remis dans {}", ou.as_deref().unwrap_or("ton dossier personnel")),
        (_, ou) => format!("{}{quoi} · effacé {}", ou.map_or_else(String::new, |o| o + " · "), dite(e.date).replacen(" à ", " après ", 1)),
    };
    settings::item::builder(court(&nom(&e.place), 40)).description(detail).icon(pastille(if e.dossier.is_some() { "folder-symbolic" } else { symbole(&e.place) })).control(bouton).into()
}

fn etats(l: &[effaces::Etat]) -> Element<'_, Message> {
    let mut liste = settings::section();
    for e in l {
        liste = liste.add(ligne("folder-open-symbolic", capitale(&dite(e.date)), "", Message::Regarder(e.dossier.clone())));
    }
    defile(vec![entete("Ton dossier comme il était", "Il s'ouvre dans Fichiers, en lecture seulement. Copie ce que tu cherches et colle-le où tu veux."), liste.into()])
}

fn nom(p: &Path) -> String {
    p.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

fn symbole(p: &Path) -> &'static str {
    match p.extension().unwrap_or_default().to_string_lossy().to_lowercase().as_str() {
        "jpg" | "jpeg" | "png" | "webp" | "gif" | "heic" | "avif" | "svg" | "raw" | "cr2" | "dng" => "image-x-generic-symbolic",
        "mp4" | "mkv" | "mov" | "webm" | "avi" => "video-x-generic-symbolic",
        "mp3" | "flac" | "wav" | "ogg" | "m4a" | "opus" => "audio-x-generic-symbolic",
        _ => "x-office-document-symbolic",
    }
}

/// Sans majuscules ni accents : « Été » se trouve en tapant « ete ».
fn simple(t: &str) -> String {
    let lettre = |c: char| match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
        'è' | 'é' | 'ê' | 'ë' => 'e',
        'ì' | 'í' | 'î' | 'ï' => 'i',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' => 'o',
        'ù' | 'ú' | 'û' | 'ü' => 'u',
        'ç' => 'c',
        c => c,
    };
    // un accent écrit à part de sa lettre s'en va
    t.to_lowercase().chars().filter(|c| !('\u{300}'..='\u{36f}').contains(c)).map(lettre).collect()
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

// ------------------------------------------------------------ les pièces

fn title<'a>(t: impl Into<Cow<'a, str>> + 'a) -> Element<'a, Message> {
    text::title3(t).align_x(Alignment::Center).into()
}

fn phrase<'a>(t: impl Into<Cow<'a, str>> + 'a) -> Element<'a, Message> {
    text::body(t).align_x(Alignment::Center).into()
}

fn discret<'a>(t: impl Into<Cow<'a, str>> + 'a) -> Element<'a, Message> {
    let gris = |t: &cosmic::Theme| {
        let c: Color = t.current_container().component.on.into();
        cosmic::iced::core::widget::text::Style { color: Some(Color { a: 0.76, ..c }), ..Default::default() }
    };
    text::caption(t).align_x(Alignment::Center).class(theme::Text::Custom(gris)).into()
}

fn entete<'a>(titre: impl Into<Cow<'a, str>> + 'a, texte: &'a str) -> Element<'a, Message> {
    let c = column::with_capacity(2).push(title(titre)).push(phrase(texte)).spacing(theme::spacing().space_xxs).align_x(Alignment::Center).max_width(460.);
    container(c).center_x(Length::Fill).into()
}

fn milieu(l: Vec<Element<'_, Message>>) -> Element<'_, Message> {
    let c = column::with_children(l).spacing(theme::spacing().space_xs).align_x(Alignment::Center).max_width(440.);
    container(c).center(Length::Fill).into()
}

/// Une page qui défile, avec la même marge des deux côtés.
fn defile(l: Vec<Element<'_, Message>>) -> Element<'_, Message> {
    let e = theme::spacing();
    let c = column::with_children(l).spacing(e.space_s).align_x(Alignment::Center).max_width(560.);
    widget::scrollable(container(c).center_x(Length::Fill).padding([e.space_xxs, e.space_xs, e.space_m, e.space_xs])).height(Length::Fill).into()
}

/// Une ligne à cliquer.
fn ligne<'a>(icone: &'static str, titre: impl Into<Cow<'a, str>>, detail: impl Into<Cow<'a, str>>, m: Message) -> list::ListButton<'a, Message> {
    let (detail, suite) = (detail.into(), icon::from_name("go-next-symbolic").size(16).icon());
    let i = settings::item::builder(titre).icon(pastille(icone));
    let i = if detail.is_empty() { i } else { i.description(detail) };
    list::button(i.control(suite)).on_press(m)
}

fn pastille<'a>(nom: &'static str) -> Element<'a, Message> {
    verre(nom, 18, 36., Teinte::Accent, 0.16)
}

#[derive(Clone, Copy)]
enum Teinte {
    Accent,
    Reussite,
    Attention,
}

/// Un dessin dans un rond de verre teinté.
fn rond<'a>(nom: &'static str, teinte: Teinte) -> Element<'a, Message> {
    verre(nom, 36, 76., teinte, 0.18)
}

fn verre<'a>(nom: &'static str, dessin: u16, cote: f32, teinte: Teinte, force: f32) -> Element<'a, Message> {
    container(icon::from_name(nom).size(dessin).icon())
        .center(Length::Fixed(cote))
        .class(Container::custom(move |t| {
            let c = t.cosmic();
            let (fond, trait_): (Color, Color) = match teinte {
                Teinte::Accent => (c.accent_color().into(), c.accent_text_color().into()),
                Teinte::Reussite => (c.success_color().into(), c.success_text_color().into()),
                Teinte::Attention => (c.warning_color().into(), c.warning_text_color().into()),
            };
            container::Style {
                background: Some(Background::Color(Color { a: force, ..fond })),
                icon_color: Some(trait_),
                border: Border { radius: (cote / 2.).into(), ..Border::default() },
                ..container::Style::default()
            }
        }))
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cles_tapees_sans_soin() {
        let c = cle_propre("abcd efgh-jkmn 2345 6789 pqrs tuvw xyz2 trop");
        assert_eq!(c.trim(), "ABCD EFGH-JKMN 2345 6789 PQRS TUVW XYZ2");
        assert!(cle_entiere(&c) && !cle_entiere("ABCD"));
        assert_eq!(cle_propre("o0i1é/x"), "X");
    }

    #[test]
    fn progression_et_noms() {
        let c = |fait, total, reste| serde_json::from_value::<Cours>(serde_json::json!({"quoi": "copie", "fait": fait, "total": total, "reste": reste})).unwrap();
        assert_eq!(avance(&c(1_200_000_000u64, 3_400_000_000u64, 130)), "1,2 Go sur 3,4 Go. Encore 3 min environ.");
        assert_eq!(avance(&c(0, 0, 0)), "Je compte tes fichiers.");
        assert_eq!(avance(&c(1000, 2000, 0)), "1 ko sur 2 ko.");
        assert_eq!(simple("L'Été e\u{301}tendu"), "l'ete etendu");
        assert!(court(&"é".repeat(90), 40).chars().count() <= 40);
    }
}
