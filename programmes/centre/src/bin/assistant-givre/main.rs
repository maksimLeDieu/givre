//! Assistant Givre : la fenêtre de discussion avec l'IA du PC.
//!
//! Le moteur (`givre-assistant`) réfléchit, cherche et agit. Ici, on affiche et on demande.

mod dialogue;
#[path = "../../quitter.rs"]
mod quitter;
mod selection;
mod vues;

use cosmic::app::{Core, CosmicFlags, Settings, Task};
use cosmic::iced::widget::operation::snap_to_end;
use cosmic::iced::widget::scrollable::Viewport;
use cosmic::iced::{Event, Limits, Size, Subscription, event, window};
use cosmic::widget::{Id, markdown, text_input};
use cosmic::{Application, ApplicationExt, Element, dbus_activation};
use dialogue::{Envoi, EtatMoteur, Evenement, Fichier, Lien, Moteur, Recu, Sur};
use selection::{Extrait, Prise, Tache};
use std::process::Stdio;
use std::sync::LazyLock;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc;

const AIDE: &str = "Assistant Givre : parle avec l'IA de ton PC.

Utilisation : assistant-givre [--question TEXTE | --selection]

  --question TEXTE   pose tout de suite cette question
  --selection        montre le texte sélectionné à l'écran et propose quoi en faire
  --version          affiche la version";

static SAISIE: LazyLock<Id> = LazyLock::new(|| Id::new("saisie"));
static FIL: LazyLock<Id> = LazyLock::new(|| Id::new("fil"));

fn main() -> cosmic::iced::Result {
    let mut question = None;
    let mut selection = false;
    let mut arguments = std::env::args().skip(1);
    while let Some(a) = arguments.next() {
        match a.as_str() {
            "--version" | "-V" => {
                let version = std::fs::read_to_string("/usr/share/givre/version").unwrap_or_default();
                println!("assistant-givre {}", version.trim());
                return Ok(());
            }
            "--help" | "-h" => {
                println!("{AIDE}");
                return Ok(());
            }
            "--question" => question = arguments.next(),
            "--selection" => selection = true,
            autre => match autre.strip_prefix("--question=") {
                Some(q) => question = Some(q.to_owned()),
                None => eprintln!("Option inconnue : {autre}\n\n{AIDE}"),
            },
        }
    }
    let question = question.filter(|q| !q.trim().is_empty());
    // Lue avant d'ouvrir la fenêtre : la sélection est encore celle que la personne regarde.
    let prise = selection.then(Prise::lire);
    let action = prise.as_ref().map(Prise::emballer).or_else(|| question.clone());
    let reglages = Settings::default()
        .size(Size::new(760., 720.))
        .size_limits(Limits::NONE.min_width(360.).min_height(320.));
    // Une seule fenêtre : la relancer ramène la discussion en cours.
    cosmic::app::run_single_instance::<Assistant>(reglages, Demarrage { question, prise, action })?;
    quitter::quitter(0)
}

#[derive(Clone, Debug)]
struct Demarrage {
    question: Option<String>,
    prise: Option<Prise>,
    /// La même chose, sous la forme qui passe à la fenêtre déjà ouverte.
    action: Option<String>,
}

/// Transmis à la fenêtre déjà ouverte quand on relance l'application.
impl CosmicFlags for Demarrage {
    type SubCommand = String;
    type Args = Vec<String>;
    fn action(&self) -> Option<&String> {
        self.action.as_ref()
    }
}

/// Un élément du fil de discussion.
enum Bloc {
    Question {
        texte: String,
        /// Le début du texte sélectionné dont parle la question.
        citation: Option<String>,
    },
    /// Un texte tiré de la sélection : il se copie, ou prend sa place.
    Resultat {
        texte: String,
        note: String,
        entier: bool,
        place: Place,
    },
    Reponse {
        brut: String,
        contenu: markdown::Content,
    },
    Fichiers(Vec<Fichier>),
    Liens(Vec<Lien>),
    Demande {
        id: u64,
        texte: String,
        oui: String,
        non: String,
        choix: Choix,
    },
    Erreur(String),
}

/// Où remettre un résultat.
#[derive(Clone, Debug)]
struct Place {
    /// La sélection d'où il vient : une autre l'a peut-être remplacée depuis.
    numero: u32,
    /// Les blancs qui l'entouraient.
    autour: (String, String),
    /// La sélection avait été coupée : la remplacer effacerait la suite.
    coupee: bool,
    /// Sa fenêtre, quand elle est connue : une autre a peut-être le clavier depuis.
    fenetre: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Choix {
    Attendu,
    Oui,
    Non,
    /// « Agir sans me demander » a répondu oui.
    Seul,
    /// La réponse n'est plus attendue.
    Aucun,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Travail {
    Libre,
    Repond,
    /// « Arrêter » a été demandé, le moteur n'a pas encore fini.
    Arret,
    /// Nouvelle discussion : la fin de l'ancienne réponse est à ignorer.
    Oubli,
}

#[derive(Clone, Debug)]
enum Message {
    Moteur(u32, Evenement),
    Saisie(String),
    Demander(String),
    Dicter,
    Stop,
    Nouveau,
    Choisir(String),
    Libre(bool),
    Preparer(String),
    Repondre(u64, bool),
    Copier(String),
    Ouvrir(String),
    Lien(String),
    Ouvert(Result<(), String>),
    FermerAvis,
    Defile(bool),
    Relancer,
    /// La fenêtre vient de recevoir le clavier.
    Devant,
    Tache(Tache),
    /// Une touche seule, qui peut aussi commencer une question.
    Patience(u32),
    OterSelection,
    PrendreCopie,
    Remettre(usize),
    Reduire(String, Option<String>),
    Remis(Result<(), String>),
}

struct Assistant {
    core: Core,
    envois: Option<mpsc::UnboundedSender<Envoi>>,
    /// Numéro du moteur lancé : ce que dit encore un ancien moteur est ignoré.
    numero: u32,
    /// Le moteur a dit « pret ».
    pret: bool,
    mort: Option<String>,
    moteurs: Vec<Moteur>,
    moteur: String,
    /// « Agir sans me demander ».
    libre: bool,
    fil: Vec<Bloc>,
    etape: Option<String>,
    travail: Travail,
    saisie: String,
    /// Question à poser dès que le moteur est prêt.
    en_attente: Option<(String, Option<Tache>)>,
    avis: Option<String>,
    en_bas: bool,
    /// Ce qui était sélectionné quand les touches ont été pressées. Montré en haut, envoyé seulement avec une question.
    prise: Option<Prise>,
    /// Change à chaque nouvelle sélection.
    numero_prise: u32,
    /// La dernière sélection partie avec une question.
    partie: Option<u32>,
    /// La réponse en cours est un texte à remettre à cette place.
    place: Option<Place>,
    /// Compte les lettres tapées.
    frappes: u32,
}

impl Application for Assistant {
    type Executor = cosmic::executor::Default;
    type Flags = Demarrage;
    type Message = Message;
    const APP_ID: &'static str = "org.givre.Assistant";

    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn init(core: Core, demarrage: Demarrage) -> (Self, Task<Message>) {
        let mut a = Self {
            core,
            envois: None,
            numero: 0,
            pret: false,
            mort: None,
            moteurs: Vec::new(),
            moteur: String::new(),
            libre: false,
            fil: Vec::new(),
            etape: None,
            travail: Travail::Libre,
            saisie: demarrage.question.clone().unwrap_or_default(),
            en_attente: demarrage.question.map(|q| (q, None)),
            avis: None,
            en_bas: true,
            prise: demarrage.prise,
            partie: None,
            numero_prise: 0,
            place: None,
            frappes: 0,
        };
        let titre = match a.core.main_window_id() {
            Some(id) => a.set_window_title("Assistant Givre".into(), id),
            None => Task::none(),
        };
        let lancement = a.lancer();
        let saisie = text_input::focus(SAISIE.clone());
        (a, Task::batch([titre, lancement, saisie]))
    }

    fn header_start(&self) -> Vec<Element<'_, Message>> {
        if self.fil.is_empty() || self.mort.is_some() {
            return Vec::new();
        }
        vec![vues::nouvelle_discussion()]
    }

    fn header_end(&self) -> Vec<Element<'_, Message>> {
        vues::choix_moteur(self).into_iter().collect()
    }

    fn view(&self) -> Element<'_, Message> {
        vues::page(self)
    }

    fn dbus_activation(&mut self, m: dbus_activation::Message) -> Task<Message> {
        let question = match m.msg {
            dbus_activation::Details::ActivateAction { action, .. } => match Prise::deballer(&action) {
                Some(prise) => {
                    self.prise = Some(prise);
                    self.numero_prise += 1;
                    self.avis = None;
                    Task::none()
                }
                None => self.poser(action, None),
            },
            _ => Task::none(),
        };
        // Le jeton prouve au bureau que la personne vient d'appuyer sur les touches : sans lui, la fenêtre reste derrière.
        let devant = match (self.core.main_window_id(), m.activation_token) {
            (Some(id), Some(jeton)) => cosmic::iced::platform_specific::shell::commands::activation::activate(id, jeton),
            (Some(id), None) => window::gain_focus(id),
            _ => Task::none(),
        };
        Task::batch([question, devant, text_input::focus(SAISIE.clone())])
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Moteur(n, e) if n == self.numero => return self.evenement(e),
            Message::Moteur(..) => {}
            Message::Saisie(s) => {
                self.frappes += 1;
                if self.saisie.is_empty() && self.extrait().is_some() {
                    if let Some(t) = Tache::touche(&s, self.taches().len()) {
                        return self.update(Message::Tache(t));
                    }
                    if s == "é" {
                        // La touche 2 d'un clavier français, ou le début de « écris » : la suite le dira.
                        self.saisie = s;
                        let n = self.frappes;
                        return cosmic::task::future(async move {
                            tokio::time::sleep(Duration::from_millis(700)).await;
                            Message::Patience(n)
                        });
                    }
                }
                self.saisie = s;
            }
            Message::Patience(n) => {
                if n == self.frappes && self.saisie == "é" {
                    self.saisie.clear();
                    return self.update(Message::Tache(Tache::Traduire));
                }
            }
            Message::Demander(q) => return self.poser(q, None),
            Message::Tache(t) => {
                if let Some(e) = self.extrait() {
                    return self.poser(t.phrase(e.francais()).into(), Some(t));
                }
            }
            Message::OterSelection => {
                self.prise = None;
                return text_input::focus(SAISIE.clone());
            }
            Message::PrendreCopie => {
                if let Some(p) = &mut self.prise {
                    p.choisi = p.copie.take();
                    self.numero_prise += 1;
                }
                return text_input::focus(SAISIE.clone());
            }
            Message::Remettre(i) => {
                let Some(Bloc::Resultat { texte, place, .. }) = self.fil.get(i) else {
                    return Task::none();
                };
                let texte = format!("{}{texte}{}", place.autour.0, place.autour.1);
                let fenetre = place.fenetre.clone();
                let copie = cosmic::iced::clipboard::write(texte.clone());
                // Sans fenêtre connue, rien n'est collé : le texte irait n'importe où.
                if fenetre.is_none() || selection::colleur().is_none() {
                    self.avis = Some("C'est copié : colle-le avec Ctrl+V.".into());
                    return copie;
                }
                // Le presse-papiers n'est donné qu'à la fenêtre qui a le clavier : elle ne part qu'ensuite.
                let suite = cosmic::task::future(async move {
                    tokio::time::sleep(Duration::from_millis(120)).await;
                    Message::Reduire(texte, fenetre)
                });
                return Task::batch([copie, suite]);
            }
            Message::Reduire(texte, fenetre) => {
                let cache = self.core.main_window_id().map_or_else(Task::none, |id| window::minimize(id, true));
                return Task::batch([cache, cosmic::task::future(remettre(texte, fenetre))]);
            }
            Message::Remis(r) => {
                self.avis = Some(match r {
                    Ok(()) => "C'est à la place de ton texte. Pour revenir en arrière : Ctrl+Z dans ce programme.".into(),
                    Err(e) => e,
                });
            }
            // Ce que la personne dit s'écrit dans la question. Un deuxième clic termine, comme Windows+H.
            Message::Dicter => {
                let dictee = tokio::process::Command::new("givre-dicte")
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn();
                if let Err(e) = dictee {
                    eprintln!("givre-dicte: {e}");
                }
                return text_input::focus(SAISIE.clone());
            }
            Message::Stop => match self.travail {
                Travail::Repond => {
                    self.envoyer(Envoi::Stop);
                    self.travail = Travail::Arret;
                    self.etape = Some("J'arrête…".into());
                }
                // Le moteur ne s'arrête pas : un deuxième clic le relance.
                Travail::Arret | Travail::Oubli => {
                    return self.relancer();
                }
                Travail::Libre => {}
            },
            Message::Nouveau => {
                if self.travail == Travail::Repond {
                    self.envoyer(Envoi::Stop);
                }
                if self.travail != Travail::Libre {
                    self.travail = Travail::Oubli;
                }
                self.envoyer(Envoi::Nouveau);
                self.fil.clear();
                self.place = None;
                self.etape = None;
                self.en_attente = None;
                return text_input::focus(SAISIE.clone());
            }
            Message::Choisir(id) => {
                self.envoyer(Envoi::Choisi { moteur: id.clone() });
                self.moteur = id;
            }
            Message::Libre(oui) => {
                self.envoyer(Envoi::Libre { oui });
                self.libre = oui;
            }
            Message::Preparer(moteur) => {
                if self.travail == Travail::Libre {
                    self.envoyer(Envoi::Prepare { moteur });
                    self.travail = Travail::Repond;
                    self.etape = Some("Je prépare…".into());
                }
            }
            Message::Repondre(numero, oui) => {
                for b in &mut self.fil {
                    if let Bloc::Demande { id, choix, .. } = b
                        && *id == numero
                        && *choix == Choix::Attendu
                    {
                        *choix = if oui { Choix::Oui } else { Choix::Non };
                        self.envoyer(Envoi::Reponse { id: numero, oui });
                        break;
                    }
                }
            }
            Message::Copier(t) => {
                self.avis = Some("C'est copié.".into());
                return cosmic::iced::clipboard::write(t);
            }
            Message::Ouvrir(chemin) => return cosmic::task::future(ouvrir(chemin)),
            Message::Lien(adresse) => {
                if adresse_sure(&adresse) {
                    return cosmic::task::future(ouvrir(adresse));
                }
                self.avis = Some("Ce lien n'est pas une page web, je ne l'ouvre pas.".into());
            }
            Message::Ouvert(r) => {
                if let Err(e) = r {
                    self.avis = Some(e);
                }
            }
            Message::FermerAvis => self.avis = None,
            Message::Defile(en_bas) => {
                // Revenir en bas à la main reprend le suivi du texte qui arrive.
                if en_bas && !self.en_bas {
                    self.en_bas = true;
                    return snap_to_end(FIL.clone());
                }
                self.en_bas = en_bas;
            }
            Message::Relancer => return self.relancer(),
            Message::Devant => return text_input::focus(SAISIE.clone()),
        }
        Task::none()
    }

    /// Dès que la fenêtre a le clavier, ce qu'on tape va dans la zone de saisie : une touche de 1 à 6 suffit.
    fn subscription(&self) -> Subscription<Message> {
        event::listen_with(|e, _, _| {
            matches!(e, Event::Window(window::Event::Focused)).then_some(Message::Devant)
        })
    }

    /// Échap arrête la réponse en cours, sinon ferme la fenêtre.
    fn on_escape(&mut self) -> Task<Message> {
        if self.travail == Travail::Repond {
            return Task::batch([self.update(Message::Stop), text_input::focus(SAISIE.clone())]);
        }
        cosmic::task::message(cosmic::Action::Cosmic(cosmic::app::Action::Close))
    }
}

impl Assistant {
    fn lancer(&mut self) -> Task<Message> {
        let (tx, rx) = mpsc::unbounded_channel();
        // Remplacer l'ancien canal ferme l'entrée de l'ancien moteur, qui s'arrête.
        self.envois = Some(tx);
        self.numero += 1;
        self.pret = false;
        self.mort = None;
        self.etape = None;
        self.travail = Travail::Libre;
        self.oublier_demandes();
        let numero = self.numero;
        self.place = None;
        cosmic::task::stream(dialogue::lancer(rx, self.extrait().is_some())).map(move |e| {
            cosmic::Action::App(Message::Moteur(numero, e))
        })
    }

    fn relancer(&mut self) -> Task<Message> {
        let tache = self.lancer();
        if !self.fil.is_empty() {
            self.fil.push(Bloc::Erreur(
                "L'assistant a été relancé. Il a oublié le début de cette discussion.".into(),
            ));
        }
        tache
    }

    fn envoyer(&self, e: Envoi) {
        if let Some(tx) = &self.envois {
            let _ = tx.send(e);
        }
    }

    fn occupe(&self) -> bool {
        self.travail != Travail::Libre
    }

    fn choisi(&self) -> Option<&Moteur> {
        self.moteurs.iter().find(|m| m.id == self.moteur)
    }

    fn utilisable(&self) -> bool {
        self.mort.is_none()
            && self.pret
            && self.choisi().is_some_and(|m| m.etat == EtatMoteur::Pret)
    }

    /// Le texte sélectionné dont parlera la prochaine question.
    fn extrait(&self) -> Option<&Extrait> {
        self.prise.as_ref()?.choisi.as_ref()
    }

    /// Ce texte est déjà parti avec une question.
    fn texte_parti(&self) -> bool {
        self.partie == Some(self.numero_prise)
    }

    /// Les boutons proposés : le dernier seulement pour du code ou une erreur.
    fn taches(&self) -> &'static [Tache] {
        let code = self.extrait().is_some_and(Extrait::code);
        &Tache::TOUTES[..if code { 6 } else { 5 }]
    }

    /// Pose la question, ou la garde dans la zone de saisie si ce n'est pas le moment.
    fn poser(&mut self, question: String, tache: Option<Tache>) -> Task<Message> {
        let texte = question.trim().to_owned();
        if texte.is_empty() {
            return Task::none();
        }
        if self.mort.is_none() && !self.pret {
            if tache.is_none() {
                self.saisie.clone_from(&texte);
            }
            self.en_attente = Some((texte, tache));
            return Task::none();
        }
        if self.occupe() || !self.utilisable() {
            if tache.is_none() {
                self.saisie = texte;
            }
            return Task::none();
        }
        let extrait = self.extrait().cloned();
        self.place = tache.filter(|t| t.remet()).and(extrait.as_ref()).map(|e| Place {
            numero: self.numero_prise,
            autour: e.autour(),
            coupee: e.coupe,
            fenetre: self.prise.as_ref().and_then(|p| p.fenetre.clone()),
        });
        if extrait.is_some() && self.moteur == "claude" {
            self.partie = Some(self.numero_prise);
        }
        self.saisie.clear();
        self.avis = None;
        self.oublier_demandes();
        self.fil.push(Bloc::Question {
            texte: texte.clone(),
            citation: extrait.as_ref().map(Extrait::citation),
        });
        self.envoyer(Envoi::Question {
            texte,
            moteur: self.moteur.clone(),
            sur: extrait.map(|e| Sur {
                tache: tache.map_or("", Tache::cle),
                vers: if e.francais() { "anglais" } else { "francais" },
                selection: e.texte,
            }),
        });
        self.travail = Travail::Repond;
        self.etape = Some("Je réfléchis…".into());
        self.en_bas = true;
        snap_to_end(FIL.clone())
    }

    /// Une demande restée sans réponse n'attend plus : ses boutons disparaissent.
    fn oublier_demandes(&mut self) {
        for b in &mut self.fil {
            if let Bloc::Demande { choix, .. } = b
                && *choix == Choix::Attendu
            {
                *choix = Choix::Aucun;
            }
        }
    }

    fn evenement(&mut self, e: Evenement) -> Task<Message> {
        match e {
            Evenement::Recus(recus) => {
                let mut taches = Vec::new();
                for r in recus {
                    taches.push(self.recoit(r));
                }
                Task::batch(taches)
            }
            Evenement::Mort(raison) => {
                self.envois = None;
                self.pret = false;
                self.travail = Travail::Libre;
                self.etape = None;
                if let Some((q, None)) = self.en_attente.take() {
                    self.saisie = q;
                }
                self.oublier_demandes();
                self.mort = Some(raison);
                Task::none()
            }
        }
    }

    fn recoit(&mut self, r: Recu) -> Task<Message> {
        if self.travail == Travail::Oubli && !matches!(r, Recu::Fin | Recu::Pret { .. }) {
            return Task::none();
        }
        match r {
            Recu::Pret { moteur, moteurs, libre } => {
                self.pret = true;
                self.libre = libre;
                self.moteurs = moteurs;
                // Le choix fait à la main reste, tant qu'il existe.
                if self.choisi().is_none() {
                    self.moteur = moteur;
                }
                if self.choisi().is_none()
                    && let Some(m) = self.moteurs.first()
                {
                    self.moteur.clone_from(&m.id);
                }
                if let Some((q, tache)) = self.en_attente.take() {
                    return self.poser(q, tache);
                }
            }
            Recu::Etape { texte } => {
                if self.travail != Travail::Arret {
                    self.etape = Some(texte);
                }
            }
            Recu::Texte { ajout } => {
                if self.travail != Travail::Arret {
                    self.etape = None;
                }
                if let Some(place) = &self.place {
                    if let Some(Bloc::Resultat { texte, .. }) = self.fil.last_mut() {
                        texte.push_str(&ajout);
                    } else if !ajout.trim().is_empty() {
                        self.fil.push(Bloc::Resultat {
                            texte: ajout.trim_start().to_owned(),
                            note: String::new(),
                            entier: false,
                            place: place.clone(),
                        });
                    }
                } else if let Some(Bloc::Reponse { brut, contenu }) = self.fil.last_mut() {
                    brut.push_str(&ajout);
                    contenu.push_str(&ajout);
                } else if !ajout.trim().is_empty() {
                    let ajout = ajout.trim_start();
                    self.fil.push(Bloc::Reponse {
                        brut: ajout.to_owned(),
                        contenu: markdown::Content::parse(ajout),
                    });
                }
            }
            Recu::Resultat { texte: propre, note: ligne, entier: tout } => {
                if let Some(Bloc::Resultat { texte, note, entier, .. }) = self.fil.last_mut() {
                    *texte = propre;
                    *note = ligne;
                    *entier = tout;
                }
            }
            Recu::Fichiers { mut liste } => {
                for f in &mut liste {
                    f.est_dossier = std::path::Path::new(&f.chemin).is_dir();
                }
                if !liste.is_empty() {
                    self.fil.push(Bloc::Fichiers(liste));
                }
            }
            Recu::Liens { mut liste } => {
                liste.retain(|l| adresse_sure(&l.adresse));
                if !liste.is_empty() {
                    self.fil.push(Bloc::Liens(liste));
                }
            }
            Recu::Demande {
                id,
                texte,
                oui,
                non,
                garde,
            } => {
                let seul = self.libre && !garde;
                if seul {
                    self.envoyer(Envoi::Reponse { id, oui: true });
                } else {
                    self.etape = None;
                }
                self.fil.push(Bloc::Demande {
                    id,
                    texte,
                    oui,
                    non,
                    choix: if seul { Choix::Seul } else { Choix::Attendu },
                });
            }
            Recu::Erreur { texte } => self.fil.push(Bloc::Erreur(texte)),
            Recu::Fin => {
                self.travail = Travail::Libre;
                self.etape = None;
                self.place = None;
                self.oublier_demandes();
                // Un clic sur un bouton avait pris le curseur.
                return text_input::focus(SAISIE.clone());
            }
            Recu::Inconnu => {}
        }
        Task::none()
    }
}

fn en_bas(v: &Viewport) -> bool {
    let reste = v.content_bounds().height - v.bounds().height - v.absolute_offset().y;
    reste < 24.
}

/// Une réponse peut contenir n'importe quelle adresse : seules les pages web s'ouvrent.
fn adresse_sure(adresse: &str) -> bool {
    let debut = adresse.trim_start().to_ascii_lowercase();
    debut.starts_with("https://") || debut.starts_with("http://")
}

/// Ouvre un fichier, un dossier ou une page avec le logiciel prévu pour lui.
async fn ouvrir(cible: String) -> Message {
    let enfant = tokio::process::Command::new("xdg-open")
        .arg(&cible)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn();
    let mut enfant = match enfant {
        Ok(e) => e,
        Err(e) => return Message::Ouvert(Err(format!("L'ouverture n'a pas marché ({e})."))),
    };
    let attente = std::time::Duration::from_secs(8);
    Message::Ouvert(match tokio::time::timeout(attente, enfant.wait()).await {
        Ok(Ok(code)) if !code.success() => Err(format!("Je n'arrive pas à ouvrir {cible}.")),
        _ => Ok(()),
    })
}

/// Colle le texte à la place de la sélection, une fois le clavier rendu à l'autre fenêtre.
async fn remettre(texte: String, fenetre: Option<String>) -> Message {
    const ECHEC: &str = "C'est copié : colle-le avec Ctrl+V.";
    let colle = async {
        // Il attend que notre fenêtre ne soit plus la fenêtre active.
        let mut enfant = tokio::process::Command::new(selection::colleur()?)
            .args(["--attendre", <Assistant as Application>::APP_ID])
            .args(fenetre.iter().flat_map(|f| ["--dans", f]))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .ok()?;
        let mut entree = enfant.stdin.take()?;
        entree.write_all(texte.as_bytes()).await.ok()?;
        drop(entree);
        enfant.wait().await.ok().filter(std::process::ExitStatus::success)
    };
    if let Ok(Some(_)) = tokio::time::timeout(Duration::from_secs(8), colle).await {
        return Message::Remis(Ok(()));
    }
    // La fenêtre est cachée : c'est une notification qui le dit.
    let _ = tokio::process::Command::new("notify-send")
        .args(["-c", "x-givre.direct", "-a", "Assistant Givre", "-i", "org.givre.Assistant", "Ton texte est prêt", ECHEC])
        .stdin(Stdio::null())
        .spawn();
    Message::Remis(Err(ECHEC.into()))
}

#[cfg(test)]
mod tests {
    use super::adresse_sure;

    #[test]
    fn seulement_des_pages_web() {
        assert!(adresse_sure("https://givre.org") && adresse_sure("HTTP://a.b"));
        for non in ["file:///etc/passwd", "javascript:1", "steam://run/1", "/etc", "-h"] {
            assert!(!adresse_sure(non), "{non}");
        }
    }
}
