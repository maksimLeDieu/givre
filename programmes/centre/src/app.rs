//! État de l'application et réactions aux évènements.

use crate::commande::{self, Evenement};
use crate::modele::{self, Etat, Fortnite, Logiciel, Sauvegarde, arguments};
use crate::vues;
use cosmic::app::{Core, CosmicFlags, Task};
use cosmic::iced::{Event, Subscription, event, keyboard, window};
use cosmic::widget::{self, icon, nav_bar, text_input};
use cosmic::{Application, ApplicationExt, Element, dbus_activation};
use std::collections::{HashMap, HashSet, VecDeque};
use std::str::FromStr;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

const ICONES: &str = "/usr/share/centre-givre/icones";
const INSTALLATEUR: &str = "/usr/share/applications/org.givre.Installateur.desktop";
const LIGNES_GARDEES: usize = 400;
/// En dessous de cet âge, l'état lu est encore bon quand la fenêtre revient devant.
const FRAICHEUR: Duration = Duration::from_secs(60);

/// Le champ de recherche des logiciels.
pub static RECHERCHE: LazyLock<widget::Id> = LazyLock::new(|| widget::Id::new("recherche"));

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Page {
    Bienvenue,
    Accueil,
    Pilotes,
    Jeux,
    Bureautique,
    Developpement,
    Ia,
    Internet,
    Outils,
    Performances,
    MisesAJour,
    APropos,
    /// Un livre .epub sans lecteur pour l'ouvrir : la recherche montre celui à installer.
    Livres,
}

impl Page {
    const MENU: [Self; 11] = [
        Self::Accueil,
        Self::Pilotes,
        Self::Jeux,
        Self::Bureautique,
        Self::Developpement,
        Self::Ia,
        Self::Internet,
        Self::Outils,
        Self::Performances,
        Self::MisesAJour,
        Self::APropos,
    ];

    pub const fn titre(self) -> &'static str {
        match self {
            Self::Bienvenue => "Bienvenue",
            Self::Accueil => "Accueil",
            Self::Pilotes => "Pilotes",
            Self::Jeux => "Jeux",
            Self::Bureautique | Self::Livres => "Bureautique",
            Self::Developpement => "Développement",
            Self::Ia => "IA",
            Self::Internet => "Internet",
            Self::Outils => "Outils",
            Self::Performances => "Performances",
            Self::MisesAJour => "Mises à jour",
            Self::APropos => "À propos",
        }
    }

    pub const fn icone(self) -> &'static str {
        match self {
            Self::Bienvenue | Self::Accueil => "go-home-symbolic",
            Self::Pilotes => "application-x-firmware-symbolic",
            Self::Jeux => "input-gaming-symbolic",
            Self::Bureautique | Self::Livres => "applications-office-symbolic",
            Self::Developpement => "utilities-terminal-symbolic",
            Self::Ia => "applications-science-symbolic",
            Self::Internet => "web-browser-symbolic",
            Self::Outils => "applications-utilities-symbolic",
            Self::Performances => "utilities-system-monitor-symbolic",
            Self::MisesAJour => "software-update-available-symbolic",
            Self::APropos => "help-about-symbolic",
        }
    }

    /// Catégorie de `givre liste` montrée par la page.
    pub const fn categorie(self) -> Option<&'static str> {
        match self {
            Self::Jeux => Some("jeux"),
            Self::Bureautique | Self::Livres => Some("bureautique"),
            Self::Developpement => Some("developpement"),
            Self::Ia => Some("ia"),
            Self::Internet => Some("internet"),
            Self::Outils => Some("systeme"),
            _ => None,
        }
    }

    /// Les pages qui ont le champ de recherche : l'accueil et celles qui montrent des logiciels.
    pub const fn cherche(self) -> bool {
        matches!(self, Self::Accueil) || self.categorie().is_some()
    }
}

impl FromStr for Page {
    type Err = ();
    fn from_str(s: &str) -> Result<Self, ()> {
        Ok(match s.to_lowercase().as_str() {
            "bienvenue" => Self::Bienvenue,
            "accueil" => Self::Accueil,
            "pilotes" => Self::Pilotes,
            "jeux" => Self::Jeux,
            "bureautique" => Self::Bureautique,
            "developpement" | "développement" => Self::Developpement,
            "ia" => Self::Ia,
            "internet" => Self::Internet,
            "outils" | "systeme" => Self::Outils,
            "performances" => Self::Performances,
            "maj" | "mises-a-jour" => Self::MisesAJour,
            "apropos" | "a-propos" => Self::APropos,
            "livres" => Self::Livres,
            _ => return Err(()),
        })
    }
}

/// Ce que demande la ligne de commande.
#[derive(Clone, Debug)]
pub struct Demarrage {
    pub page: Option<Page>,
}

/// Transmis à la fenêtre déjà ouverte quand on relance l'application.
impl CosmicFlags for Demarrage {
    type SubCommand = Page;
    type Args = Vec<String>;
    fn action(&self) -> Option<&Page> {
        self.page.as_ref()
    }
}

impl std::fmt::Display for Page {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Bienvenue => "bienvenue",
            Self::Accueil => "accueil",
            Self::Pilotes => "pilotes",
            Self::Jeux => "jeux",
            Self::Bureautique => "bureautique",
            Self::Developpement => "developpement",
            Self::Ia => "ia",
            Self::Internet => "internet",
            Self::Outils => "outils",
            Self::Performances => "performances",
            Self::MisesAJour => "maj",
            Self::APropos => "apropos",
            Self::Livres => "livres",
        })
    }
}

/// Donnée lue auprès de `givre`.
#[derive(Clone, Debug)]
pub enum Charge<T> {
    Attente,
    Pret(T),
    Erreur(String),
}

impl<T> Charge<T> {
    pub const fn pret(&self) -> Option<&T> {
        match self {
            Self::Pret(t) => Some(t),
            _ => None,
        }
    }

    fn recoit(&mut self, r: Result<T, String>) {
        *self = match r {
            Ok(t) => Self::Pret(t),
            Err(e) => Self::Erreur(e),
        };
    }
}

pub const A_JOUR: &str = "Ton PC est à jour.";

/// Une commande `givre` et les mots pour en parler.
#[derive(Clone, Debug)]
pub struct Action {
    pub arguments: Vec<String>,
    /// Pendant : « Installation de Steam ».
    pub titre: String,
    /// Après : « Steam est installé. ».
    pub reussite: String,
}

impl Action {
    pub fn new(arguments: &[&str], titre: impl Into<String>, reussite: impl Into<String>) -> Self {
        Self {
            arguments: arguments.iter().map(|&a| a.to_owned()).collect(),
            titre: titre.into(),
            reussite: reussite.into(),
        }
    }

    /// Action proposée par `givre` lui-même.
    pub fn proposee(action: &str, nom: &str) -> Option<Self> {
        let arguments = arguments(action);
        let reussite = match arguments.first()?.as_str() {
            // La préparation est guidée dans un terminal que `givre` ouvre.
            "fortnite" => "La suite se passe dans la fenêtre qui vient de s'ouvrir.",
            "maj" => A_JOUR,
            "rapport" => "Le rapport est écrit.",
            _ => "C'est fait.",
        };
        Some(Self {
            arguments,
            titre: nom.to_owned(),
            reussite: reussite.into(),
        })
    }
}

/// Question posée avant une action qui change beaucoup de choses.
#[derive(Clone, Debug)]
pub struct Question {
    pub titre: String,
    pub texte: String,
    pub bouton: &'static str,
    pub destructeur: bool,
    pub action: Action,
}

pub enum Dialogue {
    Question(Question),
    /// On veut fermer la fenêtre pendant une commande.
    Fermeture,
}

pub enum Fin {
    Reussite(String),
    Echec(String),
}

/// La commande en cours, ou la dernière finie.
pub struct Travail {
    pub action: Action,
    pub part: Option<f32>,
    pub etape: String,
    pub lignes: VecDeque<String>,
    pub fin: Option<Fin>,
}

#[derive(Clone, Debug)]
pub enum Message {
    Etat(Result<Box<Etat>, String>),
    Liste(Result<Vec<Logiciel>, String>),
    Sauvegardes(Result<Vec<Sauvegarde>, String>),
    Fortnite(Result<Fortnite, String>),
    Pretes(u32),
    Relire,
    /// La fenêtre revient devant : l'état a pu changer ailleurs.
    Retour,
    Aller(Page),
    /// Le texte du champ de recherche.
    Recherche(String),
    /// Une lettre tapée sans avoir cliqué dans le champ.
    Frappe(String),
    Boutique,
    Faire(Action),
    Demander(Question),
    Valider,
    AnnulerDialogue,
    Suivi(Evenement),
    Details,
    CopierDetails,
    FermerBarre,
    OuvrirFichier(String),
    Ouvert(Result<(), String>),
    Usage(Page, bool),
    ToutPreparer,
    Fermer,
    FermerALaFin,
}

pub struct Centre {
    core: Core,
    menu: nav_bar::Model,
    pub page: Page,
    largeur: f32,
    pub etat: Charge<Box<Etat>>,
    pub liste: Charge<Vec<Logiciel>>,
    pub sauvegardes: Charge<Vec<Sauvegarde>>,
    pub fortnite: Charge<Fortnite>,
    /// Mises à jour téléchargées qui attendent un arrêt.
    pub pretes: u32,
    pub icones: HashMap<String, Option<icon::Handle>>,
    pub travail: Option<Travail>,
    pub details: bool,
    pub avis: Option<String>,
    pub usages: HashSet<Page>,
    pub recherche: String,
    dialogue: Option<Dialogue>,
    fermer_a_la_fin: bool,
    lu_a: Instant,
    /// L'installateur n'est présent que sur l'image d'essai.
    installateur: bool,
    /// Un Windows est sur ce PC : « À propos » propose de l'ouvrir au prochain démarrage.
    pub windows: bool,
}

impl Application for Centre {
    type Executor = cosmic::executor::Default;
    type Flags = Demarrage;
    type Message = Message;
    const APP_ID: &'static str = "org.givre.Centre";

    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn init(core: Core, demarrage: Demarrage) -> (Self, Task<Message>) {
        let mut menu = nav_bar::Model::default();
        for p in Page::MENU {
            menu.insert()
                .text(p.titre())
                .icon(icon::from_name(p.icone()).size(16).icon())
                .data(p);
        }
        let mut app = Self {
            core,
            menu,
            page: Page::Accueil,
            largeur: 1040.,
            etat: Charge::Attente,
            liste: Charge::Attente,
            sauvegardes: Charge::Attente,
            fortnite: Charge::Attente,
            pretes: 0,
            icones: HashMap::new(),
            travail: None,
            details: false,
            avis: None,
            usages: HashSet::from([Page::Jeux, Page::Bureautique]),
            recherche: String::new(),
            dialogue: None,
            fermer_a_la_fin: false,
            lu_a: Instant::now(),
            windows: std::process::Command::new("/usr/share/givre/bin/givre-windows")
                .arg("--present")
                .status()
                .is_ok_and(|s| s.success()),
            installateur: std::env::var_os("GIVRE_INSTALLATEUR")
                .map_or_else(|| INSTALLATEUR.into(), std::path::PathBuf::from)
                .exists(),
        };
        let titre = app.aller(demarrage.page.unwrap_or(Page::Accueil));
        let lecture = app.relire();
        (app, Task::batch([titre, lecture]))
    }

    fn nav_model(&self) -> Option<&nav_bar::Model> {
        (self.page != Page::Bienvenue).then_some(&self.menu)
    }

    fn on_nav_select(&mut self, id: nav_bar::Id) -> Task<Message> {
        match self.menu.data::<Page>(id) {
            Some(&p) => self.aller(p),
            None => Task::none(),
        }
    }

    fn on_window_resize(&mut self, id: window::Id, largeur: f32, _: f32) {
        if self.core.main_window_is(id) {
            self.largeur = largeur;
        }
    }

    fn on_app_exit(&mut self) -> Option<Message> {
        Some(Message::Fermer)
    }

    /// Fermeture demandée par le bureau (raccourci clavier, vue des fenêtres) :
    /// libcosmic ne la transmet pas quand `exit_on_close` est faux.
    fn subscription(&self) -> Subscription<Message> {
        event::listen_with(|e, statut, _| match e {
            Event::Window(window::Event::CloseRequested) => Some(Message::Fermer),
            Event::Window(window::Event::Focused) => Some(Message::Retour),
            // Aucun bouton ni champ n'attendait cette touche.
            Event::Keyboard(keyboard::Event::KeyPressed {
                text: Some(t),
                modifiers,
                ..
            }) if statut == event::Status::Ignored
                && !(modifiers.control() || modifiers.alt() || modifiers.logo())
                && !t.chars().any(char::is_control) =>
            {
                Some(Message::Frappe(t.to_string()))
            }
            _ => None,
        })
    }

    fn on_escape(&mut self) -> Task<Message> {
        if self.dialogue.take().is_none() {
            self.recherche.clear();
        }
        Task::none()
    }

    /// Ctrl + F.
    fn on_search(&mut self) -> Task<Message> {
        let aller = if self.page.cherche() || self.page == Page::Bienvenue {
            Task::none()
        } else {
            self.aller(Page::Accueil)
        };
        Task::batch([aller, text_input::focus(RECHERCHE.clone())])
    }

    fn dbus_activation(&mut self, m: dbus_activation::Message) -> Task<Message> {
        let page = match m.msg {
            dbus_activation::Details::ActivateAction { action, .. } => action.parse().ok(),
            _ => None,
        };
        let aller = page.map_or_else(Task::none, |p| self.aller(p));
        let devant = self
            .core
            .main_window_id()
            .map_or_else(Task::none, window::gain_focus);
        Task::batch([aller, devant])
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Etat(r) => {
                self.etat.recoit(r);
                self.compter_mises_a_jour();
            }
            Message::Liste(r) => {
                self.liste.recoit(r);
                self.chercher_icones();
            }
            Message::Sauvegardes(r) => self.sauvegardes.recoit(r),
            Message::Fortnite(r) => self.fortnite.recoit(r),
            Message::Pretes(n) => self.pretes = n,
            Message::Relire => return self.relire(),
            Message::Retour => {
                if !self.occupe() && self.lu_a.elapsed() > FRAICHEUR {
                    return self.relire();
                }
            }
            Message::Aller(p) => return self.aller(p),
            Message::Recherche(t) => self.recherche = t,
            Message::Frappe(t) => {
                let espace = self.recherche.is_empty() && t.trim().is_empty();
                if self.page.cherche() && self.dialogue.is_none() && !espace {
                    self.recherche.push_str(&t);
                    return text_input::focus(RECHERCHE.clone());
                }
            }
            Message::Boutique => match std::process::Command::new("cosmic-store").spawn() {
                Ok(mut b) => drop(std::thread::spawn(move || b.wait())),
                Err(_) => self.avis = Some("La Boutique d'applications ne s'ouvre pas.".into()),
            },
            Message::Faire(action) => return self.faire(action),
            Message::Demander(q) => {
                if !self.occupe() {
                    self.dialogue = Some(Dialogue::Question(q));
                }
            }
            Message::Valider => {
                if let Some(Dialogue::Question(q)) = self.dialogue.take() {
                    return self.faire(q.action);
                }
            }
            Message::AnnulerDialogue => self.dialogue = None,
            Message::Suivi(e) => return self.suivre(e),
            Message::Details => self.details = !self.details,
            Message::CopierDetails => {
                if let Some(t) = &self.travail {
                    let texte: Vec<&str> = t.lignes.iter().map(String::as_str).collect();
                    return cosmic::iced::clipboard::write(texte.join("\n"));
                }
            }
            Message::FermerBarre => {
                self.avis = None;
                if !self.occupe() {
                    self.travail = None;
                }
            }
            Message::OuvrirFichier(chemin) => {
                return cosmic::task::future(async move {
                    Message::Ouvert(commande::ouvrir_fichier(chemin).await)
                });
            }
            Message::Ouvert(r) => self.avis = r.err(),
            Message::Usage(p, oui) => {
                if oui {
                    self.usages.insert(p);
                } else {
                    self.usages.remove(&p);
                }
            }
            Message::ToutPreparer => {
                let choisis = vues::a_preparer(self);
                let action = (!choisis.is_empty()).then(|| vues::installer(&choisis));
                let aller = self.aller(Page::Accueil);
                let faire = action.map_or_else(Task::none, |a| self.faire(a));
                return Task::batch([aller, faire]);
            }
            Message::Fermer => {
                if !self.occupe() {
                    return cosmic::iced::exit();
                }
                self.dialogue = Some(Dialogue::Fermeture);
            }
            Message::FermerALaFin => {
                self.dialogue = None;
                self.fermer_a_la_fin = true;
                if !self.occupe() {
                    return cosmic::iced::exit();
                }
            }
        }
        Task::none()
    }

    fn view(&self) -> Element<'_, Message> {
        vues::page(self)
    }

    fn footer(&self) -> Option<Element<'_, Message>> {
        vues::barre(self)
    }

    fn dialog(&self) -> Option<Element<'_, Message>> {
        self.dialogue.as_ref().map(vues::dialogue)
    }
}

impl Centre {
    pub fn occupe(&self) -> bool {
        self.travail.as_ref().is_some_and(|t| t.fin.is_none())
    }

    /// Trop peu de place pour mettre un bouton à côté d'un texte.
    pub fn etroit(&self) -> bool {
        self.place() < 560.
    }

    /// Le titre et le champ de recherche tiennent sur une ligne à partir de cette largeur.
    pub fn entete_large(&self) -> bool {
        self.place() >= 680.
    }

    /// La largeur de la page, sans le menu.
    fn place(&self) -> f32 {
        let menu = if self.page != Page::Bienvenue && self.core.nav_bar_active() {
            290.
        } else {
            0.
        };
        self.largeur - menu
    }

    pub const fn ferme_a_la_fin(&self) -> bool {
        self.fermer_a_la_fin
    }

    fn aller(&mut self, page: Page) -> Task<Message> {
        let (page, recherche) = match page {
            Page::Livres => (Page::Bureautique, "epub"),
            p => (p, ""),
        };
        self.page = page;
        self.recherche = recherche.to_owned();
        let id = self
            .menu
            .iter()
            .find(|&id| self.menu.data::<Page>(id) == Some(&page));
        if let Some(id) = id {
            self.menu.activate(id);
        }
        // Sur une petite fenêtre, le menu cacherait la page choisie.
        if self.core.is_condensed() && self.core.nav_bar_active() {
            self.core.nav_bar_toggle_condensed();
        }
        self.set_header_title(String::new());
        self.core.main_window_id().map_or_else(Task::none, |id| {
            self.set_window_title(format!("{} – Centre Givre", page.titre()), id)
        })
    }

    fn relire(&mut self) -> Task<Message> {
        self.lu_a = Instant::now();
        Task::batch([
            cosmic::task::future(async { Message::Pretes(commande::mises_a_jour_pretes().await) }),
            cosmic::task::future(async {
                Message::Etat(
                    commande::lire(&["etat", "--json"], |b| serde_json::from_slice(b)).await,
                )
            }),
            cosmic::task::future(async {
                Message::Liste(commande::lire(&["liste", "--json"], modele::liste).await)
            }),
            cosmic::task::future(async {
                Message::Sauvegardes(
                    commande::lire(&["sauvegardes", "--json"], modele::liste).await,
                )
            }),
            cosmic::task::future(async {
                Message::Fortnite(
                    commande::lire(&["fortnite", "--json"], |b| serde_json::from_slice(b)).await,
                )
            }),
        ])
    }

    /// L'image d'essai, d'où Givre peut s'installer.
    pub fn essai(&self) -> bool {
        self.installateur || self.etat.pret().is_some_and(|e| e.systeme.mode == "essai")
    }

    fn faire(&mut self, action: Action) -> Task<Message> {
        // Ouvrir un logiciel ne change rien au système : pas besoin d'attendre son tour.
        if action.arguments.first().is_some_and(|a| a == "lance") {
            self.avis = None;
            return cosmic::task::future(async move {
                let r = commande::ouvrir(action.arguments).await;
                Message::Ouvert(r.map_err(|e| format!("{} : {e}", action.titre)))
            });
        }
        if self.occupe() {
            return Task::none();
        }
        let flux = commande::executer(action.arguments.clone());
        self.avis = None;
        self.details = false;
        self.travail = Some(Travail {
            action,
            part: None,
            etape: String::new(),
            lignes: VecDeque::new(),
            fin: None,
        });
        cosmic::task::stream(futures::StreamExt::map(flux, Message::Suivi))
    }

    fn suivre(&mut self, evenement: Evenement) -> Task<Message> {
        let Some(t) = &mut self.travail else {
            return Task::none();
        };
        match evenement {
            Evenement::Lignes(lignes) => {
                for l in lignes {
                    if let Some((part, nom)) = commande::progression(&l) {
                        t.part = Some(part);
                        if !nom.is_empty() {
                            t.etape = nom;
                        }
                    } else {
                        if t.lignes.len() == LIGNES_GARDEES {
                            t.lignes.pop_front();
                        }
                        t.lignes.push_back(l);
                    }
                }
                Task::none()
            }
            Evenement::Fin(fin) => {
                t.fin = Some(match fin {
                    Ok(Some(0)) => {
                        // « Redémarre le PC pour utiliser le nouveau noyau. »
                        let suite = t.lignes.iter().rfind(|l| l.starts_with("Redémarre"));
                        Fin::Reussite(match suite {
                            Some(l) => format!("{} {l}", t.action.reussite),
                            None => t.action.reussite.clone(),
                        })
                    }
                    // Codes de pkexec : fenêtre du mot de passe fermée, ou refus.
                    Ok(Some(126 | 127)) => {
                        Fin::Echec("Le mot de passe n'a pas été donné : rien n'a changé.".into())
                    }
                    Ok(_) => Fin::Echec(match t.lignes.back() {
                        Some(l) => format!(
                            "Ça n'a pas marché : {}",
                            l.strip_prefix("Erreur : ").unwrap_or(l)
                        ),
                        None => "Ça n'a pas marché, sans explication.".into(),
                    }),
                    Err(e) => Fin::Echec(e),
                });
                let reussi = matches!(t.fin, Some(Fin::Reussite(_)));
                if matches!(self.dialogue, Some(Dialogue::Fermeture)) {
                    self.dialogue = None;
                }
                if self.fermer_a_la_fin {
                    if reussi {
                        return cosmic::iced::exit();
                    }
                    // Un échec mérite d'être vu.
                    self.fermer_a_la_fin = false;
                }
                self.relire()
            }
        }
    }

    fn compter_mises_a_jour(&mut self) {
        let n = self.etat.pret().map_or(0, |e| e.mises_a_jour.nombre);
        let id = self
            .menu
            .iter()
            .find(|&id| self.menu.data::<Page>(id) == Some(&Page::MisesAJour));
        if let Some(id) = id {
            let titre = Page::MisesAJour.titre();
            let texte = if n > 0 {
                format!("{titre} ({n})")
            } else {
                titre.to_owned()
            };
            self.menu.text_set(id, texte);
        }
    }

    /// Cherche une fois les icônes des logiciels : c'est trop lent à refaire à chaque dessin.
    fn chercher_icones(&mut self) {
        let Charge::Pret(liste) = &self.liste else {
            return;
        };
        for l in liste {
            let trouvee = self.icones.get(&l.icone).is_some_and(Option::is_some);
            if !trouvee && !l.icone.is_empty() {
                let du_theme = icon::from_name(l.icone.as_str())
                    .size(64)
                    .fallback(None)
                    .path();
                // Un logiciel pas encore installé n'a pas d'icône dans le thème : on a la nôtre.
                let icone = du_theme
                    .or_else(|| {
                        let nom = std::path::Path::new(&l.icone).file_name()?.to_str()?;
                        let fichier = std::path::Path::new(ICONES).join(format!("{nom}.svg"));
                        fichier.exists().then_some(fichier)
                    })
                    .map(icon::from_path);
                self.icones.insert(l.icone.clone(), icone);
            }
        }
    }
}
