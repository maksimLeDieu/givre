//! La fenêtre du trousseau : ce qu'elle sait, et ce qu'elle fait quand on la touche.

use crate::cle::{self, Support};
use crate::coffre::{self, Coffre, Fiche, Genre, Refus};
use crate::code::{self, Totp};
use crate::hasards::{self, Recette};
use crate::moteur::{self, Resultat, Secret};
use crate::navigateur::{self, Appel};
use crate::{pam, presse, qr, reglages, sites, vues};
use cosmic::app::{Core, Settings, Task};
use cosmic::dialog::file_chooser;
use cosmic::iced::keyboard::{self, Key, key::Named};
use cosmic::iced::widget::operation::scroll_to;
use cosmic::iced::widget::scrollable::AbsoluteOffset;
use cosmic::iced::{Color, Event, Size, Subscription, event, time, window};
use cosmic::widget::{self, Id, text_input};
use cosmic::{Application, ApplicationExt, Element};
use futures::StreamExt;
use futures::channel::mpsc::UnboundedReceiver;
use std::collections::{HashMap, HashSet};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex, mpsc};
use std::time::{Duration, Instant};

pub const TAILLE: Size = Size::new(1040., 670.);
pub static SAISIE: LazyLock<Id> = LazyLock::new(|| Id::new("saisie"));
pub static RECHERCHE: LazyLock<Id> = LazyLock::new(|| Id::new("recherche"));
pub static LISTE: LazyLock<Id> = LazyLock::new(|| Id::new("liste"));
pub static SECONDE: LazyLock<Id> = LazyLock::new(|| Id::new("seconde"));

/// Ce que la fenêtre montre quand le trousseau n'est pas ouvert, et quand il l'est.
#[derive(Clone, Debug, PartialEq)]
pub enum Vue {
    Creer,
    /// Le code de secours, à écrire sur papier.
    Code,
    Verrou,
    /// Mot de passe de session changé ou oublié, clé USB perdue, copie retrouvée.
    Secours(Option<PathBuf>),
    Perdu,
    Ouvert,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Page {
    Tous,
    Favoris,
    Codes,
    Genre(Genre),
    Sante,
    Corbeille,
    Reglages,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Champ {
    Titre,
    Nom,
    Mot,
    Adresse,
    Note,
    Otp,
    Numero,
    Expire,
    Cryptogramme,
    Pin,
}

impl Champ {
    /// Le nom du champ dans le fichier, pour ceux qui ne sont pas prévus par KeePass.
    pub fn a_part(self) -> Option<&'static str> {
        match self {
            Self::Numero => Some("Numéro"),
            Self::Expire => Some("Expiration"),
            Self::Cryptogramme => Some("Cryptogramme"),
            Self::Pin => Some("Code secret"),
            _ => None,
        }
    }
}

/// Une question posée par-dessus la fenêtre.
pub enum Dialogue {
    Relier(mpsc::Sender<bool>),
    ViderCorbeille,
    /// Le CSV vient d'être rangé : il montre encore tout en clair.
    EffacerImport(PathBuf, String),
    /// Un autre fichier KeePass à lire, avec son mot de passe.
    AutreKeepass(PathBuf),
    /// Demander aussi une clé USB : les clés branchées.
    AjouterUsb(Vec<Support>),
    RetirerUsb,
    /// Le mot de passe de la session, avant de montrer le code de secours.
    DemanderCode,
    Code,
}

pub struct Edition {
    pub fiche: Fiche,
    /// Ce que la personne colle, avant de devenir une adresse otpauth://
    pub otp: String,
    pub recette: Recette,
    pub fabrique: bool,
}

#[derive(Clone, Debug)]
pub enum Message {
    Appel(Appel),
    Ferme(window::Id),
    Ouverte(window::Id),
    Clavier,
    Glisse,
    Agrandit,
    Rien,
    Echap,
    Entree,
    Suivante(isize),
    CtrlF,
    Seconde,
    Repos,
    Verrouille,

    Mot(String),
    Autre(String),
    Voit,
    Cree,
    CreeFini(Resultat<Secret>),
    Note(bool),
    CodeEcrit,
    Ouvre,
    Ouvert(Result<Vec<Fiche>, Refus>),
    VersSecours,
    VersVerrou,
    Secourt,
    Secouru(Resultat<Vec<Fiche>>),

    Page(Page),
    Cherche(String),
    Choisit(String),
    Montre(String),
    Copie(String, Secret),
    Colle(Secret),
    Visite(String),
    Avis(Resultat<String>),
    Eteint(Instant),

    Nouvelle(Genre),
    Modifie,
    Annule,
    Ecrit(Champ, String),
    Fabrique,
    Tire(Recette),
    LitQr,
    QrLu(Resultat<Option<Secret>>),
    Garde,
    Change(Resultat<(Vec<Fiche>, Option<String>, String)>),
    Favori(String),
    Jette(String),
    Reprend(String),
    ViderCorbeille,

    Force(HashMap<Secret, f64>),

    Importe,
    ChoisitCopie,
    Fichier(bool, Option<PathBuf>),
    Importee(Option<PathBuf>, Resultat<(Vec<Fiche>, usize, usize)>),
    Repond(bool),
    AjouteUsb,
    RetireUsb,
    Usb(Support),
    Partout(bool),
    /// Le mot de passe de la session ne protégerait pas la clé : une phrase est proposée.
    Phrase(Support, Resultat<Secret>),
    /// Avec le mot de passe de la session, vérifié : il protège aussi la copie.
    Preparee(Secret, Resultat<String>),
    RegardeCle,
    Synchronise,
    Synchro(cle::Bilan),
    MontreCode,
    CodeDemande(bool),
    Attend(reglages::Attente),
}

pub struct Appli {
    core: Core,
    pub fenetre: Option<window::Id>,
    pub agrandie: bool,
    pub vue: Vue,
    pub page: Page,
    pub fiches: Vec<Fiche>,
    pub choisie: Option<String>,
    pub edition: Option<Edition>,
    pub montres: HashSet<String>,
    pub recherche: String,
    pub mot: String,
    pub autre: String,
    pub voit: bool,
    pub note: bool,
    pub code: Option<Secret>,
    pub souci: Option<String>,
    pub avis: Option<(Resultat<String>, Instant)>,
    pub occupe: bool,
    pub dialogue: Option<Dialogue>,
    pub forces: HashMap<Secret, f64>,
    pub attente: reglages::Attente,
    pub usb: bool,
    pub cle_la: bool,
    /// La clé doit aussi marcher sur un autre PC.
    pub partout: bool,
    pub phrase: bool,
    /// Une clé qui démarre Givre est branchée.
    pub cle_prise: bool,
    /// Où en est la copie sur la clé. Rien : il n'y en a pas.
    pub copie: Option<Resultat<bool>>,
    /// Gardé le temps que le trousseau est ouvert, pour refaire la copie de la clé.
    mot_ouvert: Option<Secret>,
    /// L'ancien mot de passe de la session, juste après un changement : la clé l'attend encore.
    ancien: Option<Secret>,
    /// La fenêtre ne s'est ouverte que pour déverrouiller : elle repart ensuite.
    pour_firefox: bool,
    touche: Instant,
}

pub struct Entrees {
    pub appels: UnboundedReceiver<Appel>,
    pub montre: bool,
}

pub fn ouvre(e: Entrees) -> cosmic::iced::Result {
    let r = Settings::default().no_main_window(true).client_decorations(true).exit_on_close(false);
    cosmic::app::run::<Appli>(r, e)
}

fn tache(f: impl FnOnce() -> Message + Send + 'static) -> Task<Message> {
    cosmic::task::future(async move { tokio::task::spawn_blocking(f).await.unwrap_or(Message::Rien) })
}

fn apres(d: Duration, m: Message) -> Task<Message> {
    cosmic::task::future(async move {
        tokio::time::sleep(d).await;
        m
    })
}

fn prend(c: Coffre) -> Vec<Fiche> {
    let f = c.fiches.clone();
    navigateur::note_relie(c.lien("Firefox").is_some());
    *navigateur::coffre() = Some(c);
    navigateur::annonce(true);
    f
}

/// Une modification du trousseau, faite à côté pour que la fenêtre reste vive.
fn change(avis: &str, f: impl FnOnce(&mut crate::arbre::Noeud) -> Resultat<Option<String>> + Send + 'static) -> Task<Message> {
    let avis = avis.to_owned();
    tache(move || {
        let mut c = navigateur::coffre();
        let Some(c) = c.as_mut() else { return Message::Change(Err("Ton trousseau s'est verrouillé entre-temps.".into())) };
        Message::Change(c.change(f).map(|id| (c.fiches.clone(), id, avis)))
    })
}

impl Application for Appli {
    type Executor = cosmic::executor::Default;
    type Flags = Entrees;
    type Message = Message;
    const APP_ID: &'static str = "org.givre.Trousseau";

    fn core(&self) -> &Core {
        &self.core
    }
    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn init(core: Core, e: Entrees) -> (Self, Task<Message>) {
        let mut a = Self {
            core,
            fenetre: None,
            agrandie: false,
            vue: Vue::Verrou,
            page: Page::Tous,
            fiches: vec![],
            choisie: None,
            edition: None,
            montres: HashSet::new(),
            recherche: String::new(),
            mot: String::new(),
            autre: String::new(),
            voit: false,
            note: false,
            code: None,
            souci: None,
            avis: None,
            occupe: false,
            dialogue: None,
            forces: HashMap::new(),
            attente: reglages::attente(),
            usb: cle::demandee(),
            cle_la: false,
            partout: true,
            phrase: false,
            cle_prise: false,
            copie: None,
            mot_ouvert: None,
            ancien: None,
            pour_firefox: false,
            touche: Instant::now(),
        };
        let appels = Task::stream(e.appels.map(|m| cosmic::Action::App(Message::Appel(m))));
        // Lancé par Firefox, qui n'est finalement pas resté.
        let mut t = vec![appels, apres(Duration::from_secs(30), Message::Repos)];
        if e.montre {
            t.push(a.montre());
        }
        (a, Task::batch(t))
    }

    fn view(&self) -> Element<'_, Message> {
        widget::Space::new().into()
    }

    fn view_window(&self, id: window::Id) -> Element<'_, Message> {
        if self.fenetre == Some(id) { vues::fenetre(self) } else { widget::Space::new().into() }
    }

    fn style(&self) -> Option<cosmic::iced::theme::Style> {
        let encre = cosmic::theme::active().cosmic().on_bg_color().into();
        Some(cosmic::iced::theme::Style { background_color: Color::TRANSPARENT, text_color: encre, icon_color: encre })
    }

    fn subscription(&self) -> Subscription<Message> {
        let mut s = vec![Subscription::run(crate::veille::session)];
        if self.fenetre.is_some() {
            s.push(event::listen_with(|e, etat, id| match e {
                Event::Window(window::Event::CloseRequested | window::Event::Closed) => Some(Message::Ferme(id)),
                Event::Window(window::Event::Opened { .. }) => Some(Message::Ouverte(id)),
                Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) => match key.as_ref() {
                    Key::Named(Named::Escape) => Some(Message::Echap),
                    Key::Named(Named::Enter) if etat == event::Status::Ignored => Some(Message::Entree),
                    Key::Named(Named::ArrowDown) => Some(Message::Suivante(1)),
                    Key::Named(Named::ArrowUp) => Some(Message::Suivante(-1)),
                    Key::Character("f") if modifiers.control() => Some(Message::CtrlF),
                    Key::Character("l") if modifiers.control() => Some(Message::Verrouille),
                    Key::Character("n") if modifiers.control() => Some(Message::Nouvelle(Genre::Compte)),
                    _ => None,
                },
                _ => None,
            }));
            // Les codes à six chiffres tournent ; rien d'autre ne réveille le PC.
            if self.vue == Vue::Ouvert && self.edition.is_none() && self.codes_a_l_ecran() {
                s.push(time::every(Duration::from_secs(1)).map(|_| Message::Seconde));
            }
        }
        if let (Vue::Ouvert, Some(d)) = (&self.vue, self.attente.duree()) {
            s.push(time::every(d / 5).map(|_| Message::Repos));
        }
        Subscription::batch(s)
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        if !matches!(message, Message::Seconde | Message::Repos | Message::Eteint(_) | Message::Rien) {
            self.touche = Instant::now();
        }
        match message {
            Message::Rien | Message::Seconde => {}
            Message::Appel(a) => return self.appel(a),
            Message::Ferme(id) if self.fenetre == Some(id) => return self.ferme(),
            Message::Ferme(_) => {}
            // Il faut que la fenêtre soit dessinée pour y mettre le clavier.
            Message::Ouverte(id) => {
                let clavier = apres(Duration::from_millis(60), Message::Clavier);
                return Task::batch([window::enable_blur(id), clavier]);
            }
            Message::Clavier => {
                let ouvert = self.vue == Vue::Ouvert && self.edition.is_none() && self.dialogue.is_none();
                return text_input::focus(if ouvert { RECHERCHE.clone() } else { SAISIE.clone() });
            }
            Message::Glisse => return self.fenetre.map_or_else(Task::none, window::drag),
            Message::Agrandit => {
                self.agrandie = !self.agrandie;
                return self.fenetre.map_or_else(Task::none, window::toggle_maximize);
            }
            Message::Echap => {
                if self.dialogue.is_some() {
                    return self.update(Message::Repond(false));
                } else if self.edition.is_some() {
                    self.edition = None;
                } else if !self.recherche.is_empty() {
                    self.recherche.clear();
                } else {
                    return self.ferme();
                }
            }
            Message::Entree => return self.entree(),
            Message::Suivante(pas) if self.vue == Vue::Ouvert && self.edition.is_none() && self.dialogue.is_none() => {
                let v = self.visibles();
                if !v.is_empty() {
                    let ici = v.iter().position(|f| Some(&f.id) == self.choisie.as_ref());
                    let n = ici.map_or(0, |i| (i as isize + pas).clamp(0, v.len() as isize - 1) as usize);
                    self.choisie = Some(v[n].id.clone());
                    self.montres.clear();
                    // La ligne choisie reste vers le milieu de la liste.
                    let y = (n as f32 * vues::PAS - 240.).max(0.);
                    return scroll_to(LISTE.clone(), AbsoluteOffset { x: None, y: Some(y) });
                }
            }
            Message::Suivante(_) => {}
            Message::CtrlF if self.vue == Vue::Ouvert && self.edition.is_none() => return text_input::focus(RECHERCHE.clone()),
            Message::CtrlF => {}
            Message::Repos => {
                let trop = self.attente.duree().is_some_and(|d| self.touche.elapsed().min(navigateur::repos()) >= d);
                if self.vue == Vue::Ouvert && trop && self.edition.is_none() {
                    return self.verrouille();
                }
                self.sort_si_seul();
            }
            Message::Verrouille => return self.verrouille(),

            // --- créer, ouvrir, secourir
            Message::Mot(m) => {
                moteur::efface(&mut self.mot);
                self.mot = m;
                self.souci = None;
            }
            Message::Autre(m) => {
                moteur::efface(&mut self.autre);
                self.autre = m;
                self.souci = None;
            }
            Message::Voit => self.voit = !self.voit,
            Message::Note(n) => self.note = n,
            Message::Cree if !self.occupe && !self.mot.is_empty() => {
                self.occupe = true;
                let mot = Secret(self.mot.clone());
                return tache(move || Message::CreeFini(cree(&mot)));
            }
            Message::Cree => {}
            Message::CreeFini(r) => {
                self.occupe = false;
                match r {
                    Ok(code) => {
                        self.oublie_la_saisie();
                        self.code = Some(code);
                        self.note = false;
                        self.vue = Vue::Code;
                    }
                    Err(e) => self.souci = Some(e),
                }
            }
            Message::CodeEcrit => {
                self.code = None;
                self.vue = Vue::Ouvert;
                self.page = Page::Tous;
            }
            Message::Ouvre if !self.occupe && !self.mot.is_empty() => {
                self.occupe = true;
                let mot = Secret(self.mot.clone());
                return tache(move || {
                    let lit = || {
                        let cle = coffre::ouvre_serrure(&mot)?;
                        let c = Coffre::ouvre(&cle)?.ok_or_else(|| Refus::Panne("Ce trousseau n'est pas celui de ce PC. Ouvre-le avec ton code de secours.".into()))?;
                        Ok(prend(c))
                    };
                    Message::Ouvert(lit())
                });
            }
            Message::Ouvre => {}
            Message::Ouvert(r) => {
                self.occupe = false;
                match r {
                    Ok(f) => return self.entre(f),
                    Err(Refus::Mot) => {
                        self.souci = Some("Ce n'est pas le mot de passe de ta session.".into());
                        moteur::efface(&mut self.mot);
                        return text_input::focus(SAISIE.clone());
                    }
                    Err(Refus::Usb) => {
                        self.usb = true;
                        self.cle_la = false;
                        self.souci = Some("Je ne vois plus ta clé USB. Rebranche-la, puis réessaie.".into());
                    }
                    Err(Refus::Change) => {
                        self.vue = Vue::Secours(None);
                        self.souci = Some("Tu as changé le mot de passe de ta session. Dis-le une fois à ton trousseau, et c'est réglé.".into());
                        return text_input::focus(SECONDE.clone());
                    }
                    Err(Refus::Ancien) => {
                        self.vue = Vue::Secours(None);
                        self.autre = std::mem::take(&mut self.mot);
                        self.souci = Some("C'est l'ancien mot de passe de ta session. Tape celui d'aujourd'hui, et ton trousseau le retient.".into());
                        return text_input::focus(SAISIE.clone());
                    }
                    Err(Refus::Panne(e)) => self.souci = Some(e),
                }
            }
            Message::VersSecours => {
                self.vue = Vue::Secours(None);
                self.souci = None;
                return text_input::focus(SAISIE.clone());
            }
            Message::VersVerrou => {
                self.oublie_la_saisie();
                self.vue = premiere_vue();
                return text_input::focus(SAISIE.clone());
            }
            Message::Secourt if !self.occupe && !self.mot.is_empty() && !self.autre.is_empty() => {
                self.occupe = true;
                let (mot, autre) = (Secret(self.mot.clone()), Secret(self.autre.clone()));
                let ou = if let Vue::Secours(Some(p)) = &self.vue { p.clone() } else { coffre::chemin() };
                return tache(move || Message::Secouru(secourt(&ou, &mot, &autre).map(prend)));
            }
            Message::Secourt => {}
            Message::Secouru(r) => {
                self.occupe = false;
                match r {
                    Ok(f) => {
                        self.ancien = (!self.autre.is_empty()).then(|| Secret(self.autre.clone()));
                        let avant = std::mem::replace(&mut self.usb, cle::demandee());
                        let t = self.entre(f);
                        let bien = if avant && !self.usb {
                            "C'est réglé. L'ancienne clé USB n'ouvre plus rien ici : prépares-en une neuve dans Réglages."
                        } else {
                            "C'est réglé : ton trousseau s'ouvre avec le mot de passe de ta session."
                        };
                        return Task::batch([t, self.dis(Ok(bien.into()))]);
                    }
                    Err(e) => self.souci = Some(e),
                }
            }

            // --- regarder
            Message::Page(p) => {
                self.page = p;
                self.edition = None;
                self.recherche.clear();
                self.montres.clear();
                self.choisie = None;
                self.choisit_la_premiere();
                if p == Page::Sante {
                    return self.mesure();
                }
            }
            Message::Cherche(t) => {
                self.recherche = t;
                self.edition = None;
                if matches!(self.page, Page::Sante | Page::Reglages) {
                    self.page = Page::Tous;
                }
                self.choisie = None;
                self.montres.clear();
                self.choisit_la_premiere();
            }
            Message::Choisit(id) => {
                if self.page == Page::Sante {
                    self.page = Page::Tous;
                }
                self.choisie = Some(id);
                self.edition = None;
                self.montres.clear();
            }
            Message::Montre(k) => {
                if !self.montres.remove(&k) {
                    self.montres.insert(k);
                }
            }
            Message::Copie(quoi, s) => {
                let secret = presse::copie(&s);
                return self.dis(secret.map(|()| format!("{quoi} copié. Il s'efface du presse-papiers dans {} secondes.", presse::DUREE.as_secs())));
            }
            Message::Colle(s) => {
                let t = self.ferme();
                return Task::batch([t, tache(move || Message::Avis(presse::colle(&s)))]);
            }
            Message::Visite(a) => {
                if let Some(a) = sites::a_ouvrir(&a) {
                    let _ = std::process::Command::new("xdg-open").arg(a).spawn();
                }
            }
            Message::Avis(r) => {
                if r.as_ref().is_err_and(|e| e == PAS_LA_SESSION) {
                    moteur::efface(&mut self.mot);
                    return Task::batch([self.dis(r), text_input::focus(SAISIE.clone())]);
                }
                if r != Ok(String::new()) {
                    return self.dis(r);
                }
            }
            Message::Eteint(quand) => {
                if self.avis.as_ref().is_some_and(|a| a.1 == quand) {
                    self.avis = None;
                }
            }

            // --- modifier
            Message::Nouvelle(genre) if self.vue == Vue::Ouvert && self.dialogue.is_none() => {
                if self.page == Page::Reglages || self.page == Page::Sante || self.page == Page::Corbeille {
                    self.page = Page::Tous;
                }
                self.edition = Some(Edition { fiche: Fiche { genre, ..Fiche::default() }, otp: String::new(), recette: Recette::default(), fabrique: false });
                self.voit = false;
                return text_input::focus(SAISIE.clone());
            }
            Message::Nouvelle(_) => {}
            Message::Modifie => {
                if let Some(f) = self.fiche() {
                    self.edition = Some(Edition { otp: f.otp.0.clone(), fiche: f.clone(), recette: Recette::default(), fabrique: false });
                    self.voit = false;
                }
            }
            Message::Annule => self.edition = None,
            Message::Ecrit(c, t) => {
                if let Some(e) = &mut self.edition {
                    let f = &mut e.fiche;
                    match c {
                        Champ::Titre => f.titre = t,
                        Champ::Nom => f.nom = t,
                        Champ::Mot => f.mot = t.into(),
                        Champ::Adresse => f.adresse = t,
                        Champ::Note => f.note = t.into(),
                        Champ::Otp => e.otp = t,
                        c => {
                            let nom = c.a_part().unwrap_or_default();
                            f.autres.retain(|a| a.nom != nom);
                            f.autres.push(coffre::Autre { nom: nom.into(), valeur: t.into(), cache: c != Champ::Expire });
                        }
                    }
                }
            }
            Message::Fabrique => {
                if let Some(e) = &mut self.edition {
                    e.fabrique = !e.fabrique;
                    if e.fabrique {
                        let r = e.recette;
                        self.voit = true;
                        return self.update(Message::Tire(r));
                    }
                }
            }
            Message::Tire(r) => {
                let m = r.fabrique();
                if let Some(e) = &mut self.edition {
                    e.recette = r;
                    match m {
                        Ok(m) => e.fiche.mot = m,
                        Err(e) => return self.dis(Err(e)),
                    }
                }
            }
            Message::LitQr => {
                // La fenêtre cacherait le code : elle s'en va le temps de la capture, la fiche en cours reste ici.
                let cache = self.fenetre.take().map_or_else(Task::none, window::close);
                let lit = tache(|| {
                    std::thread::sleep(Duration::from_millis(450));
                    Message::QrLu(qr::lit_l_ecran())
                });
                return Task::batch([cache, lit]);
            }
            Message::QrLu(r) => {
                let releve = self.montre();
                let avis = match r {
                    Ok(Some(a)) => {
                        if let Some(e) = &mut self.edition {
                            e.otp = a.0.clone();
                        }
                        Ok("Le code du site est lu. Enregistre la fiche.".into())
                    }
                    Ok(None) => Ok(String::new()),
                    Err(e) => Err(e),
                };
                return Task::batch([releve, self.update(Message::Avis(avis))]);
            }
            Message::Garde if !self.occupe => return self.garde(),
            Message::Garde => {}
            Message::Change(r) => {
                self.occupe = false;
                match r {
                    Ok((f, id, avis)) if self.vue == Vue::Ouvert => {
                        self.fiches = f;
                        self.edition = None;
                        if id.is_some() {
                            self.choisie = id;
                        }
                        self.choisit_la_premiere();
                        return Task::batch([self.update(Message::Avis(Ok(avis))), apres(cle::ATTEND, Message::Synchronise)]);
                    }
                    Ok(_) => {}
                    Err(e) => return self.dis(Err(e)),
                }
            }
            Message::Favori(id) => {
                if let Some(f) = self.fiches.iter_mut().find(|f| f.id == id) {
                    f.favori = !f.favori;
                    let f = f.clone();
                    return change("", move |a| coffre::garde(a, &f).map(Some));
                }
            }
            Message::Jette(id) => {
                self.choisie = None;
                return change("C'est dans la corbeille.", move |a| coffre::jette(a, &id).map(|()| None));
            }
            Message::Reprend(id) => {
                self.choisie = None;
                return change("C'est revenu dans ton trousseau.", move |a| coffre::reprend(a, &id).map(|()| None));
            }
            Message::ViderCorbeille => self.dialogue = Some(Dialogue::ViderCorbeille),

            Message::Force(f) => self.forces = f,

            // --- importer
            Message::Importe => return choisit(false),
            Message::ChoisitCopie => return choisit(true),
            Message::Fichier(_, None) => {}
            Message::Fichier(true, Some(p)) => {
                self.vue = Vue::Secours(Some(p));
                self.souci = Some("Ton code de secours ouvre cette copie. Elle redeviendra ton trousseau.".into());
                return text_input::focus(SAISIE.clone());
            }
            Message::Fichier(false, Some(p)) => {
                if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("kdbx")) {
                    self.autre.clear();
                    self.dialogue = Some(Dialogue::AutreKeepass(p));
                    return text_input::focus(SAISIE.clone());
                }
                self.occupe = true;
                return tache(move || {
                    let r = std::fs::read(&p)
                        .map_err(|e| moteur::dit("Je n'ai pas pu lire ce fichier", e))
                        .and_then(|o| crate::import::lit(&Secret(String::from_utf8_lossy(&o).into_owned())))
                        .and_then(|v| importe(&v));
                    Message::Importee(Some(p), r)
                });
            }
            Message::Importee(p, r) => {
                self.occupe = false;
                match r {
                    Ok((f, ajoutes, completes)) => {
                        self.fiches = f;
                        self.page = Page::Tous;
                        self.choisie = None;
                        self.choisit_la_premiere();
                        let bilan = match (ajoutes, completes) {
                            (0, 0) => "Tout était déjà dans ton trousseau.".into(),
                            (1, _) => "1 mot de passe rangé dans ton trousseau.".into(),
                            (0, n) => format!("{n} fiche(s) complétée(s)."),
                            (n, _) => format!("{n} mots de passe rangés dans ton trousseau."),
                        };
                        match p {
                            Some(p) => self.dialogue = Some(Dialogue::EffacerImport(p, bilan)),
                            None => return self.dis(Ok(bilan)),
                        }
                    }
                    Err(e) => return self.dis(Err(e)),
                }
            }

            // --- les questions
            Message::Repond(oui) => return self.repond(oui),
            Message::AjouteUsb => {
                self.oublie_la_saisie();
                self.phrase = false;
                self.cle_prise = cle::demarre_givre();
                self.dialogue = Some(Dialogue::AjouterUsb(cle::supports()));
                return text_input::focus(SAISIE.clone());
            }
            Message::Usb(p) if !self.mot.is_empty() && !self.occupe => {
                self.occupe = true;
                let mot = Secret(self.mot.clone());
                let (partout, phrase) = (self.partout, self.phrase.then(|| Secret(self.autre.trim().to_owned())));
                return tache(move || prepare_cle(&p, mot, partout, phrase));
            }
            Message::Preparee(mot, r) => {
                if self.vue == Vue::Ouvert {
                    self.mot_ouvert = Some(mot);
                }
                // La copie a pu se faire même si la suite a manqué : ce qui s'affiche vient de la clé elle-même.
                return Task::batch([self.dis(r), self.update(Message::Synchronise)]);
            }
            Message::Partout(x) => {
                self.partout = x;
                self.phrase &= x;
            }
            Message::Phrase(s, r) => {
                self.occupe = false;
                match r {
                    Ok(p) => {
                        self.autre = p.0.clone();
                        self.phrase = true;
                        self.dialogue = Some(Dialogue::AjouterUsb(vec![s]));
                    }
                    Err(e) => return self.dis(Err(e)),
                }
            }
            Message::RegardeCle => {
                self.regarde_cle();
                return apres(Duration::from_millis(60), Message::Clavier);
            }
            Message::Synchronise => {
                let Some(mot) = self.mot_ouvert.clone() else { return Task::none() };
                if self.vue == Vue::Ouvert && cle::connues().iter().any(|c| c.copie) {
                    self.copie = Some(Ok(false));
                    let ancien = self.ancien.clone();
                    return tache(move || Message::Synchro(cle::synchronise(&mot, ancien.as_deref())));
                }
            }
            Message::Synchro(b) => {
                if self.vue != Vue::Ouvert || !self.usb {
                    return Task::none();
                }
                self.copie = Some(b.souci.clone().map_or(Ok(true), Err));
                if b.venues {
                    self.relit();
                    return self.avertit(Ok("Ce que tu as changé sur l'autre PC est arrivé ici.".into()));
                }
                if let Some(e) = b.souci {
                    return self.avertit(Err(e));
                }
            }
            Message::Usb(_) => self.souci = Some("Tape d'abord le mot de passe de ta session.".into()),
            Message::RetireUsb => {
                self.oublie_la_saisie();
                self.dialogue = Some(Dialogue::RetirerUsb);
                return text_input::focus(SAISIE.clone());
            }
            Message::MontreCode => {
                self.oublie_la_saisie();
                self.dialogue = Some(Dialogue::DemanderCode);
                return text_input::focus(SAISIE.clone());
            }
            Message::CodeDemande(bon) => {
                self.occupe = false;
                self.oublie_la_saisie();
                if !matches!(self.dialogue, Some(Dialogue::DemanderCode)) {
                    return Task::none();
                }
                if !bon {
                    self.souci = Some(PAS_LA_SESSION.into());
                    return text_input::focus(SAISIE.clone());
                }
                self.code = navigateur::coffre().as_ref().map(|c| c.cle.clone());
                self.dialogue = Some(Dialogue::Code);
            }
            Message::Attend(a) => {
                self.attente = a;
                reglages::garde(a);
            }
        }
        Task::none()
    }
}

fn premiere_vue() -> Vue {
    if coffre::perdu() {
        Vue::Perdu
    } else if !coffre::chemin().exists() {
        Vue::Creer
    } else if coffre::serrure_posee() {
        Vue::Verrou
    } else {
        Vue::Secours(None)
    }
}

const PAS_LA_SESSION: &str = "Ce n'est pas le mot de passe de ta session, celui que tu tapes en allumant ton PC.";

fn cree(mot: &str) -> Resultat<Secret> {
    if pam::est_celui_de_la_session(mot) == Some(false) {
        return Err(PAS_LA_SESSION.into());
    }
    let c = coffre::cree()?;
    let cle = c.cle.clone();
    if let Err(e) = coffre::pose_serrure(mot, None, &cle) {
        // Personne ne connaît encore son code : un trousseau sans serrure ne s'ouvrirait plus.
        c.defait();
        return Err(e);
    }
    prend(c);
    Ok(cle)
}

/// Ouvre avec le code de secours ou l'ancien mot de passe, et refait la serrure avec le mot de passe d'aujourd'hui.
fn secourt(ou: &std::path::Path, mot: &str, autre: &str) -> Resultat<Coffre> {
    if pam::est_celui_de_la_session(mot) == Some(false) {
        return Err(PAS_LA_SESSION.into());
    }
    let mut cle = hasards::code_relu(autre);
    let ancien = cle.is_none();
    if ancien {
        cle = coffre::essaie_serrure(autre).ok().flatten();
    }
    let _seul = cle::un_seul();
    // L'ancien mot de passe ouvre encore : la clé USB est là, et elle reste demandée.
    let usb = (ancien && cle.is_some()).then(cle::branchees).and_then(|v| v.into_iter().next());
    let cle = cle.ok_or("Ce n'est ni ton code de secours, ni ton ancien mot de passe. Le code a huit groupes de quatre signes.")?;
    let c = Coffre::ouvre_a(ou, &cle)?.ok_or("Ce code n'ouvre pas ce trousseau. Relis ton papier : 0 et D, 8 et B se ressemblent.")?;
    coffre::pose_serrure(mot, usb.map(|u| (u.fichier(), u)).as_ref().map(|u| &*u.0), &cle)?;
    c.adopte()?;
    Ok(c)
}

fn sans_cle(mot: &str) -> Resultat<()> {
    if pam::est_celui_de_la_session(mot) == Some(false) {
        return Err(PAS_LA_SESSION.into());
    }
    let cle = navigateur::coffre().as_ref().map(|c| c.cle.clone()).ok_or("Ton trousseau s'est verrouillé entre-temps.")?;
    let _seul = cle::un_seul();
    coffre::pose_serrure(mot, None, &cle)
}

fn prepare_cle(s: &Support, mot: Secret, partout: bool, phrase: Option<Secret>) -> Message {
    let fait = || {
        if pam::est_celui_de_la_session(&mot) == Some(false) {
            return Err(PAS_LA_SESSION.into());
        }
        if partout {
            let mut g = navigateur::coffre();
            let c = g.as_mut().ok_or("Ton trousseau s'est verrouillé entre-temps.")?;
            let deja = c.fiches.iter().find(|f| !f.jete && f.titre == cle::FICHE).cloned();
            match phrase {
                None if deja.is_none() && moteur::force(&mot) < cle::FORCE => {
                    let p = Recette { mots: true, ..Recette::default() }.fabrique();
                    return Ok(Message::Phrase(s.clone(), p));
                }
                Some(p) if moteur::force(&p) < cle::FORCE => return Err("Cette phrase est trop facile à deviner. Rallonge-la.".into()),
                Some(p) => {
                    let note = "C'est elle qu'il faut taper pour ouvrir ton trousseau depuis ta clé USB, sur un autre PC. Sur Givre, c'est toujours le mot de passe de ta session.";
                    let f = Fiche { titre: cle::FICHE.into(), mot: p, note: note.into(), ..deja.unwrap_or_default() };
                    c.change(|a| coffre::garde(a, &f))?;
                }
                None => {}
            }
        }
        let cle = navigateur::coffre().as_ref().map(|c| c.cle.clone()).ok_or("Ton trousseau s'est verrouillé entre-temps.")?;
        Ok(Message::Preparee(mot.clone(), cle::prepare(s, &mot, &cle, partout)))
    };
    fait().unwrap_or_else(|e| Message::Avis(Err(e)))
}

fn importe(v: &[Fiche]) -> Resultat<(Vec<Fiche>, usize, usize)> {
    let mut c = navigateur::coffre();
    let c = c.as_mut().ok_or("Ton trousseau s'est verrouillé entre-temps.")?;
    let (a, m) = c.importe(v)?;
    Ok((c.fiches.clone(), a, m))
}

/// Le choix d'un fichier se fait dans un programme à part : le portail du bureau refuse ceux dont la mémoire est
/// fermée aux autres, comme le nôtre.
fn choisit(copie: bool) -> Task<Message> {
    tache(move || {
        let moi = std::env::current_exe().unwrap_or_else(|_| "givre-trousseau".into());
        let s = std::process::Command::new(moi).args(["--choisit", if copie { "kdbx" } else { "tout" }]).output();
        match s {
            Ok(s) if s.status.success() => {
                let p = PathBuf::from(std::ffi::OsString::from_vec(s.stdout));
                Message::Fichier(copie, (!p.as_os_str().is_empty()).then_some(p))
            }
            Ok(s) => Message::Avis(Err(moteur::dit("La fenêtre pour choisir un fichier ne s'est pas ouverte", String::from_utf8_lossy(&s.stderr).trim()))),
            Err(e) => Message::Avis(Err(moteur::dit("La fenêtre pour choisir un fichier ne s'est pas ouverte", e))),
        }
    })
}

/// Ce programme à part : montre la fenêtre du bureau, écrit le chemin choisi (rien si la personne renonce).
pub fn choisit_ici(copie: bool) -> Result<(), String> {
    let r = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    r.block_on(async move {
        let d = file_chooser::open::Dialog::new().title(if copie { "Choisis ton trousseau (.kdbx)" } else { "Choisis le fichier à ranger (.csv ou .kdbx)" });
        let f = file_chooser::FileFilter::new(if copie { "Trousseau" } else { "Mots de passe" }).glob("*.kdbx");
        match d.filter(if copie { f } else { f.glob("*.csv").glob("*.CSV") }).open_file().await {
            Ok(r) => {
                let p = r.url().to_file_path().map_err(|()| "ce n'est pas un fichier de ce PC".to_owned())?;
                std::io::Write::write_all(&mut std::io::stdout(), p.as_os_str().as_bytes()).map_err(|e| e.to_string())
            }
            Err(file_chooser::Error::Cancelled) => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    })
}

impl Appli {
    pub fn fiche(&self) -> Option<&Fiche> {
        self.fiches.iter().find(|f| Some(&f.id) == self.choisie.as_ref())
    }

    pub fn dans(&self, p: Page, f: &Fiche) -> bool {
        f.jete == (p == Page::Corbeille)
            && match p {
                Page::Favoris => f.favori,
                Page::Codes => !f.otp.is_empty(),
                Page::Genre(g) => f.genre == g,
                _ => true,
            }
    }

    /// Les fiches de la page, dans l'ordre. Une recherche regarde partout.
    pub fn visibles(&self) -> Vec<&Fiche> {
        let mots: Vec<String> = self.recherche.split_whitespace().map(simple).collect();
        let page = if mots.is_empty() || self.page == Page::Corbeille { self.page } else { Page::Tous };
        let mut v: Vec<(u8, String, &Fiche)> = self
            .fiches
            .iter()
            .filter(|f| self.dans(page, f))
            .filter_map(|f| {
                let t = simple(&f.titre);
                let tout = format!("{t} {} {} {}", simple(&f.nom), simple(&f.adresse), simple(f.genre.groupe()));
                let rang = u8::from(!mots.first().is_none_or(|m| t.starts_with(m.as_str())));
                mots.iter().all(|m| tout.contains(m.as_str())).then_some((rang, t, f))
            })
            .collect();
        v.sort_by(|a, b| (a.0, &a.1, &a.2.nom).cmp(&(b.0, &b.1, &b.2.nom)));
        v.into_iter().map(|x| x.2).collect()
    }

    fn codes_a_l_ecran(&self) -> bool {
        self.page == Page::Codes || self.fiche().is_some_and(|f| !f.otp.is_empty())
    }

    fn choisit_la_premiere(&mut self) {
        let id = {
            let v = self.visibles();
            if v.iter().any(|f| Some(&f.id) == self.choisie.as_ref()) {
                return;
            }
            v.first().map(|f| f.id.clone())
        };
        self.choisie = id;
    }

    fn montre(&mut self) -> Task<Message> {
        if self.fenetre.is_some() {
            return Task::none();
        }
        if self.vue != Vue::Ouvert && self.vue != Vue::Code {
            self.vue = premiere_vue();
            self.regarde_cle();
        }
        let mut r = window::Settings { size: TAILLE, min_size: Some(TAILLE), decorations: false, transparent: true, exit_on_close_request: false, resizable: true, ..Default::default() };
        r.platform_specific.application_id = Self::APP_ID.into();
        let (id, t) = window::open(r);
        self.fenetre = Some(id);
        self.agrandie = false;
        let titre = self.set_window_title("Trousseau".into(), id);
        let t = t.map(|_| cosmic::Action::App(Message::Rien));
        Task::batch([t, titre])
    }

    /// La montre devant les autres : sans jeton du bureau, seule une fenêtre neuve passe devant.
    fn devant(&mut self) -> Task<Message> {
        let ancienne = self.fenetre.take().map_or_else(Task::none, window::close);
        Task::batch([self.montre(), ancienne])
    }

    fn ferme(&mut self) -> Task<Message> {
        // Le code de secours n'est montré qu'ici : on ne le ferme pas par mégarde.
        if self.vue == Vue::Code {
            return self.dis(Err("Écris d'abord ton code sur papier, puis coche la case.".into()));
        }
        if matches!(self.dialogue, Some(Dialogue::Relier(_))) {
            self.dialogue = None;
        }
        self.pour_firefox = false;
        self.edition = None;
        self.recherche.clear();
        self.montres.clear();
        self.oublie_la_saisie();
        let t = self.fenetre.take().map_or_else(Task::none, window::close);
        Task::batch([t, apres(Duration::from_millis(300), Message::Repos)])
    }

    /// Verrouillé, sans fenêtre ni Firefox : le programme n'a plus rien à faire.
    fn sort_si_seul(&self) {
        if self.fenetre.is_none() && self.vue != Vue::Ouvert && navigateur::relies() == 0 {
            presse::oublie();
            crate::quitte();
        }
    }

    fn oublie_la_saisie(&mut self) {
        moteur::efface(&mut self.mot);
        moteur::efface(&mut self.autre);
        self.souci = None;
        self.voit = false;
    }

    fn verrouille(&mut self) -> Task<Message> {
        if self.vue != Vue::Ouvert {
            return Task::none();
        }
        self.mot_ouvert = None;
        self.ancien = None;
        self.copie = None;
        self.phrase = false;
        self.regarde_cle();
        self.fiches.clear();
        self.forces.clear();
        self.edition = None;
        self.dialogue = None;
        self.code = None;
        self.avis = None;
        self.choisie = None;
        self.recherche.clear();
        self.oublie_la_saisie();
        self.vue = Vue::Verrou;
        let ferme = tache(|| {
            // Attend la fin d'un enregistrement en cours.
            *navigateur::coffre() = None;
            navigateur::annonce(false);
            presse::oublie();
            // SAFETY : rend au système la mémoire libérée.
            unsafe { libc::malloc_trim(0) };
            Message::Repos
        });
        Task::batch([ferme, text_input::focus(SAISIE.clone())])
    }

    fn regarde_cle(&mut self) {
        self.usb = cle::demandee();
        self.cle_la = !self.usb || cle::connue_branchee();
        if self.cle_la {
            self.souci = None;
        }
    }

    fn entre(&mut self, f: Vec<Fiche>) -> Task<Message> {
        self.mot_ouvert = self.usb.then(|| Secret(self.mot.clone()));
        let t = self.entre_ici(f);
        Task::batch([t, self.update(Message::Synchronise)])
    }

    fn entre_ici(&mut self, f: Vec<Fiche>) -> Task<Message> {
        self.oublie_la_saisie();
        self.fiches = f;
        self.vue = Vue::Ouvert;
        self.page = Page::Tous;
        self.choisit_la_premiere();
        if std::mem::take(&mut self.pour_firefox) {
            return self.ferme();
        }
        text_input::focus(RECHERCHE.clone())
    }

    /// Ce qui a été demandé est fini.
    fn dis(&mut self, r: Resultat<String>) -> Task<Message> {
        self.occupe = false;
        if matches!(self.dialogue, Some(Dialogue::AjouterUsb(_) | Dialogue::RetirerUsb | Dialogue::DemanderCode)) {
            self.usb = cle::demandee();
            self.cle_la = true;
            self.relit();
            if !self.usb || !cle::connues().iter().any(|c| c.copie) {
                self.copie = None;
            }
            if let Err(e) = r {
                // Tant que la question est là, ce qui cloche y reste écrit.
                self.souci = Some(e);
                return Task::none();
            }
            self.dialogue = None;
            self.oublie_la_saisie();
        }
        self.avertit(r)
    }

    fn avertit(&mut self, r: Resultat<String>) -> Task<Message> {
        let ici = Instant::now();
        // Le temps de lire : une phrase longue reste plus longtemps.
        let lettres = r.as_ref().map_or_else(|e| e.chars().count(), |t| t.chars().count()) as u64;
        let duree = (2 + lettres / 16).max(if r.is_ok() { 4 } else { 9 });
        self.avis = Some((r, ici));
        apres(Duration::from_secs(duree), Message::Eteint(ici))
    }

    fn appel(&mut self, a: Appel) -> Task<Message> {
        match a {
            Appel::Montre(jeton) => match self.fenetre {
                // Le même raccourci ferme la fenêtre qu'il a ouverte.
                Some(_) if jeton == "bascule" => self.ferme(),
                Some(_) if jeton.is_empty() => self.devant(),
                Some(id) => cosmic::iced::platform_specific::shell::commands::activation::activate(id, jeton),
                None => {
                    self.pour_firefox = false;
                    self.montre()
                }
            },
            Appel::Cle => {
                if self.vue == Vue::Ouvert {
                    return if self.fenetre.is_some() { self.update(Message::Synchronise) } else { self.montre() };
                }
                self.pour_firefox &= self.fenetre.is_some();
                if self.fenetre.is_some() { self.update(Message::RegardeCle) } else { self.montre() }
            }
            Appel::Ouvre => {
                if self.vue == Vue::Ouvert {
                    return Task::none();
                }
                let etait_fermee = self.fenetre.is_none();
                let t = self.devant();
                self.pour_firefox = self.vue == Vue::Verrou && etait_fermee;
                t
            }
            Appel::Relie(dit) => {
                let t = self.devant();
                self.dialogue = Some(Dialogue::Relier(dit));
                t
            }
            Appel::Garde(titre) => {
                self.relit();
                presse::avertit("Rangé dans ton trousseau", &titre);
                apres(cle::ATTEND, Message::Synchronise)
            }
            Appel::Verrouille => self.verrouille(),
            Appel::Seul => {
                self.sort_si_seul();
                Task::none()
            }
        }
    }

    /// Firefox a changé le trousseau : la liste suit.
    fn relit(&mut self) {
        if let Some(c) = navigateur::coffre().as_ref() {
            self.fiches = c.fiches.clone();
        }
        self.choisit_la_premiere();
    }

    fn entree(&mut self) -> Task<Message> {
        match (&self.vue, &self.dialogue) {
            // Relier Firefox demande un vrai clic : une touche Entrée déjà partie ne donne pas d'accès.
            (_, Some(Dialogue::AutreKeepass(_) | Dialogue::RetirerUsb | Dialogue::DemanderCode)) => self.update(Message::Repond(true)),
            (_, Some(Dialogue::AjouterUsb(l))) if l.len() == 1 => {
                let m = Message::Usb(l[0].clone());
                self.update(m)
            }
            (_, Some(_)) => Task::none(),
            (Vue::Creer, _) => self.update(Message::Cree),
            (Vue::Verrou, _) => self.update(Message::Ouvre),
            (Vue::Secours(_), _) => self.update(Message::Secourt),
            (Vue::Ouvert, _) if self.edition.is_some() => self.update(Message::Garde),
            // Chercher, Entrée : le mot de passe est copié, la fenêtre s'en va.
            (Vue::Ouvert, _) if !self.recherche.is_empty() => {
                let Some(f) = self.fiche().filter(|f| !f.mot.is_empty()) else { return Task::none() };
                let (titre, mot) = (f.titre.clone(), f.mot.clone());
                match presse::copie(&mot) {
                    Ok(()) => {
                        presse::avertit("Mot de passe copié", &format!("{titre} : colle-le avec Ctrl+V. Il s'efface dans {} secondes.", presse::DUREE.as_secs()));
                        self.ferme()
                    }
                    Err(e) => self.dis(Err(e)),
                }
            }
            _ => Task::none(),
        }
    }

    fn garde(&mut self) -> Task<Message> {
        let Some(e) = &self.edition else { return Task::none() };
        let mut f = e.fiche.clone();
        if f.titre.trim().is_empty() {
            f.titre = if f.adresse.trim().is_empty() { f.nom.clone() } else { sites::hote(&f.adresse) };
        }
        if f.titre.trim().is_empty() {
            return self.dis(Err("Donne un nom à cette fiche, pour la retrouver.".into()));
        }
        if e.otp.trim().is_empty() {
            f.otp = Secret::default();
        } else if e.otp != *f.otp {
            match code::adresse(&e.otp, &f.titre) {
                Some(o) if Totp::lit(&o).is_some() => f.otp = o,
                _ => return self.dis(Err("Le secret des codes à six chiffres n'est pas complet : recopie-le en entier depuis le site, ou lis son QR code.".into())),
            }
        }
        self.occupe = true;
        change("C'est enregistré.", move |a| coffre::garde(a, &f).map(Some))
    }

    fn repond(&mut self, oui: bool) -> Task<Message> {
        if !oui {
            self.code = None;
            self.oublie_la_saisie();
        }
        match self.dialogue.take() {
            Some(Dialogue::Relier(dit)) => {
                let _ = dit.send(oui);
                if oui {
                    presse::avertit("Firefox est relié à ton trousseau", "Sur une page de connexion, clique sur l'icône verte dans la case : ton mot de passe se remplit.");
                }
                // Le travail continue dans Firefox.
                return self.ferme();
            }
            Some(Dialogue::ViderCorbeille) if oui => return change("La corbeille est vide.", |a| coffre::vide_corbeille(a).map(|()| None)),
            Some(Dialogue::EffacerImport(p, bilan)) => {
                if oui && let Err(e) = std::fs::remove_file(&p) {
                    return self.dis(Err(moteur::dit("Je n'ai pas pu effacer ce fichier", e)));
                }
                return self.dis(Ok(bilan));
            }
            Some(Dialogue::AutreKeepass(p)) if oui => {
                let mot = Secret(self.autre.clone());
                self.oublie_la_saisie();
                self.occupe = true;
                return tache(move || {
                    let r = coffre::lit_autre(&p, &mot).and_then(|v| v.ok_or_else(|| "Ce mot de passe n'ouvre pas ce fichier.".into())).and_then(|v| importe(&v));
                    Message::Importee(None, r)
                });
            }
            Some(Dialogue::RetirerUsb) if oui && !self.mot.is_empty() => {
                self.dialogue = Some(Dialogue::RetirerUsb);
                self.occupe = true;
                let mot = Secret(self.mot.clone());
                return tache(move || Message::Avis(sans_cle(&mot).map(|()| "La clé USB n'est plus demandée.".into())));
            }
            Some(Dialogue::DemanderCode) if oui && !self.mot.is_empty() => {
                self.dialogue = Some(Dialogue::DemanderCode);
                self.occupe = true;
                let mot = Secret(self.mot.clone());
                return tache(move || Message::CodeDemande(pam::est_celui_de_la_session(&mot) != Some(false)));
            }
            _ => self.code = None,
        }
        Task::none()
    }

    /// Mesure chaque mot de passe, quatre à la fois : le moteur met un instant pour chacun.
    fn mesure(&self) -> Task<Message> {
        let mots: Vec<Secret> = self.fiches.iter().filter(|f| !f.jete && !f.mot.is_empty()).map(|f| f.mot.clone()).collect::<HashSet<_>>().into_iter().filter(|m| !self.forces.contains_key(m)).collect();
        if mots.is_empty() {
            return Task::none();
        }
        let deja = self.forces.clone();
        tache(move || {
            let faits = Mutex::new(deja);
            let file = Mutex::new(mots.into_iter());
            std::thread::scope(|s| {
                for _ in 0..4 {
                    s.spawn(|| {
                        loop {
                            let Some(m) = file.lock().ok().and_then(|mut f| f.next()) else { return };
                            let f = moteur::force(&m);
                            if let Ok(mut l) = faits.lock() {
                                l.insert(m, f);
                            }
                        }
                    });
                }
            });
            Message::Force(faits.into_inner().unwrap_or_default())
        })
    }
}

/// Sans accents ni majuscules, pour chercher.
pub fn simple(t: &str) -> String {
    t.to_lowercase()
        .chars()
        .map(|c| match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            c => c,
        })
        .collect()
}
