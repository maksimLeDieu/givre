//! La fenêtre : la page qu'elle montre, et ce que fait chaque geste.

use crate::dates::{Moment, maintenant};
use crate::effaces::{self, Efface};
use crate::moteur::{self, Cle, Copie, Cours, Disque, Etat, Frein, Histoire, Souci, Version};
use crate::quitter::quitter;
use crate::{Ouverture, vues};
use cosmic::app::{Core, Settings, Task};
use cosmic::iced::core::layout::Limits;
use cosmic::iced::keyboard::{self, Key, key::Named};
use cosmic::iced::{Event, Size, Subscription, event, time, window};
use cosmic::widget;
use cosmic::{Application, ApplicationExt, Element};
use futures::StreamExt;
use futures::channel::mpsc;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

pub static CHAMP: LazyLock<widget::Id> = LazyLock::new(widget::Id::unique);

pub fn ouvre(quoi: Ouverture) -> cosmic::iced::Result {
    let reglages = Settings::default()
        .size(Size::new(620., 700.))
        .size_limits(Limits::NONE.min_width(400.).min_height(420.))
        // la fermeture passe par nous : une copie en cours continue, et quelqu'un en dira la fin
        .exit_on_close(false);
    cosmic::app::run::<Fenetre>(reglages, quoi)
}

pub enum Etape {
    Accueil,
    Disques(Option<Vec<Disque>>),
    Saisie(Disque),
    /// Ce qui se passe, et pourquoi.
    Attente(&'static str, &'static str),
    NouvelleCle(Cle),
    Cle(String),
    Copie,
    Dates(Vec<Copie>),
    Contenu(Copie, Vec<String>),
    Retour,
    Fini(&'static str, String, PathBuf),
    Arret,
    Versions(Vec<Version>),
    Effaces,
    Etats(Vec<effaces::Etat>),
    Rate(String),
}

#[derive(Clone, Debug)]
pub enum Message {
    Bat,
    Retour,
    Fermer,
    Entree,
    Bouge(bool),

    Disques { reprise: bool },
    DisquesVus(Vec<Disque>),
    Choisir(Disque),
    Reglee(Result<Cle, Souci>),
    Saisie(String),
    Saisi,
    Reprise(Result<String, Souci>),
    Copier,
    Copiee(Result<String, Souci>),
    Arreter,
    VoirCle,
    CleVue(Result<String, Souci>),
    Arret,
    Couper,
    Coupee(Result<String, Souci>),

    Dates,
    DatesVues(Result<Vec<Copie>, Souci>),
    Contenu(Copie),
    ContenuVu(Copie, Result<Vec<String>, Souci>),
    Rapporter(Copie, Option<String>),
    Rapporte(Result<PathBuf, Souci>),

    VersionsVues(Result<Vec<Version>, Souci>),
    Reprendre(Version),
    Reposee(Result<PathBuf, Souci>),
    Perdus,
    Histoire(Result<Histoire, Souci>),
    Trouve(Vec<Efface>),
    Cherche,
    Filtre(String),
    Remettre(Efface),
    Remis(PathBuf, Result<PathBuf, Souci>),
    Etats,

    Regarder(PathBuf),
    Montrer(PathBuf),
}

pub struct Fenetre {
    core: Core,
    pub ouverture: Ouverture,
    pub etape: Etape,
    /// Les pages d'avant, pour revenir.
    avant: Vec<Etape>,
    pub etat: Etat,
    pub cours: Option<Cours>,
    /// Le disque choisi porte déjà une copie, que sa clé rouvre.
    pub reprise: bool,
    regarde: bool,
    pub saisie: String,
    /// Pourquoi la clé tapée n'a pas marché.
    pub refus: Option<String>,
    frein: Frein,
    pub arret: bool,
    histoire: Option<Histoire>,
    pub effaces: Vec<Efface>,
    /// Ce qui est remis à sa place, et où ; rien tant que la copie se fait.
    pub remis: HashMap<PathBuf, Option<PathBuf>>,
    pub cherche: bool,
    pub filtre: String,
    stop: Arc<AtomicBool>,
}

/// Un travail long, jamais sur le fil de la fenêtre.
fn apres<T: Send + 'static>(travail: impl FnOnce() -> T + Send + 'static, message: impl FnOnce(T) -> Message + Send + 'static) -> Task<Message> {
    let (tx, rx) = mpsc::unbounded();
    std::thread::spawn(move || {
        let _ = tx.unbounded_send(message(travail()));
    });
    cosmic::task::stream(rx.map(cosmic::Action::from))
}

impl Application for Fenetre {
    type Executor = cosmic::executor::Default;
    type Flags = Ouverture;
    type Message = Message;
    const APP_ID: &'static str = "org.givre.Protege";

    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn init(mut core: Core, ouverture: Ouverture) -> (Self, Task<Message>) {
        core.window.show_maximize = false;
        let titre = match &ouverture {
            Ouverture::Versions(_) | Ouverture::Trop => "Versions précédentes",
            Ouverture::Perdus => "Fichiers effacés",
            Ouverture::Copie => "Protéger mes fichiers",
        };
        let mut f = Self {
            core,
            ouverture,
            etape: Etape::Accueil,
            avant: Vec::new(),
            etat: Etat::lit(),
            cours: Cours::lit(),
            reprise: false,
            regarde: false,
            saisie: String::new(),
            refus: None,
            frein: Frein::default(),
            arret: false,
            histoire: None,
            effaces: Vec::new(),
            remis: HashMap::new(),
            cherche: false,
            filtre: String::new(),
            stop: Arc::default(),
        };
        f.set_header_title(titre.into());
        let nom = f.core.main_window_id().map_or_else(Task::none, |id| f.set_window_title(titre.into(), id));
        let debut = match f.ouverture.clone() {
            Ouverture::Copie => Task::none(),
            Ouverture::Trop => {
                f.etape = Etape::Rate("Choisis un seul fichier, ou un seul dossier, puis recommence.".into());
                Task::none()
            }
            Ouverture::Versions(p) => {
                f.etape = vues::GARDE;
                apres(move || Histoire::ouvre()?.versions(&p), Message::VersionsVues)
            }
            Ouverture::Perdus => {
                f.etape = vues::GARDE;
                apres(Histoire::ouvre, Message::Histoire)
            }
        };
        (f, Task::batch([nom, debut]))
    }

    fn on_app_exit(&mut self) -> Option<Message> {
        Some(Message::Fermer)
    }

    fn on_escape(&mut self) -> Task<Message> {
        self.update(Message::Retour)
    }

    fn subscription(&self) -> Subscription<Message> {
        let gestes = event::listen_with(|e, statut, _| match e {
            Event::Window(window::Event::CloseRequested) => Some(Message::Fermer),
            Event::Keyboard(keyboard::Event::KeyPressed { key: Key::Named(k), .. }) if statut == event::Status::Ignored => match k {
                Named::Enter => Some(Message::Entree),
                Named::ArrowDown => Some(Message::Bouge(true)),
                Named::ArrowUp => Some(Message::Bouge(false)),
                _ => None,
            },
            _ => None,
        });
        let pas = match self.etape {
            Etape::Copie | Etape::Retour => 400,
            Etape::Accueil if self.cours.is_some() => 400,
            Etape::Accueil | Etape::Disques(_) => 1500,
            _ => return gestes,
        };
        Subscription::batch([gestes, time::every(Duration::from_millis(pas)).map(|_| Message::Bat)])
    }

    fn header_start(&self) -> Vec<Element<'_, Message>> {
        let ici = self.avant.is_empty() || matches!(self.etape, Etape::Attente(..) | Etape::Copie | Etape::Retour);
        if ici { Vec::new() } else { vec![vues::retour()] }
    }

    fn view(&self) -> Element<'_, Message> {
        vues::page(self)
    }

    fn footer(&self) -> Option<Element<'_, Message>> {
        vues::pied(self)
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Bat => return self.bat(),
            Message::Retour => return self.revient(),
            Message::Fermer => self.ferme(),
            Message::Entree => return self.entree(),
            Message::Bouge(suivant) => {
                return if suivant { cosmic::iced::widget::operation::focus_next() } else { cosmic::iced::widget::operation::focus_previous() };
            }

            Message::Disques { reprise } => {
                self.reprise = reprise;
                self.va(Etape::Disques(None));
                return self.bat();
            }
            Message::DisquesVus(l) => {
                self.regarde = false;
                if let Etape::Disques(vus) = &mut self.etape {
                    *vus = Some(l);
                }
            }
            Message::Choisir(d) if self.reprise => {
                self.saisie.clear();
                self.refus = None;
                self.va(Etape::Saisie(d));
                return widget::text_input::focus(CHAMP.clone());
            }
            Message::Choisir(d) => {
                self.va(Etape::Attente("Je prépare le disque", "Givre te demande ton mot de passe pour y écrire. Rien n'y est effacé."));
                return apres(move || moteur::regle(&d.uuid), Message::Reglee);
            }
            Message::Reglee(r) => {
                if let Some(cle) = self.recu(r) {
                    self.etat = Etat::lit();
                    self.avant.truncate(1);
                    self.etape = Etape::NouvelleCle(cle);
                }
            }
            Message::Saisie(t) => {
                self.saisie = vues::cle_propre(&t);
                self.refus = None;
            }
            Message::Saisi => {
                if let Etape::Saisie(d) = &self.etape
                    && vues::cle_entiere(&self.saisie)
                {
                    let (uuid, cle) = (d.uuid.clone(), self.saisie.clone());
                    self.va(Etape::Attente("J'ouvre ta copie", "Givre te demande ton mot de passe pour lire le disque."));
                    return apres(move || moteur::admin(&["sauve-reprend", &uuid], Some(&cle), None), Message::Reprise);
                }
            }
            Message::Reprise(Err(Souci::Dit(raison))) if raison.contains("clé") => {
                self.refus = Some(raison);
                self.remonte();
                return widget::text_input::focus(CHAMP.clone());
            }
            Message::Reprise(r) => {
                if self.recu(r).is_some() {
                    self.accueil();
                }
            }

            Message::Copier => {
                if !matches!(self.etape, Etape::Accueil) {
                    self.accueil();
                }
                self.travaille(Etape::Copie);
                let frein = self.frein.clone();
                return apres(move || moteur::admin(&["sauve-maintenant"], None, Some(&frein)), Message::Copiee);
            }
            Message::Copiee(r) => {
                if self.recu(r).is_some() {
                    self.accueil();
                }
                self.etat = Etat::lit();
            }
            Message::Arreter => {
                self.arret = true;
                self.frein.serre();
            }

            Message::VoirCle => {
                self.va(Etape::Attente("Un instant", "Givre te demande ton mot de passe avant de montrer la clé."));
                return apres(|| moteur::admin(&["sauve-cle"], None, None), Message::CleVue);
            }
            Message::CleVue(r) => {
                if let Some(cle) = self.recu(r) {
                    self.etape = Etape::Cle(cle);
                }
            }
            Message::Arret => self.va(Etape::Arret),
            Message::Couper => {
                self.va(Etape::Attente("Un instant", "Givre te demande ton mot de passe avant d'arrêter les copies."));
                return apres(|| moteur::admin(&["sauve-coupe"], None, None), Message::Coupee);
            }
            Message::Coupee(r) => {
                if self.recu(r).is_some() {
                    self.accueil();
                }
            }

            Message::Dates => {
                self.va(Etape::Attente("Je regarde le disque", "Givre te demande ton mot de passe pour lire la copie."));
                return apres(moteur::copies, Message::DatesVues);
            }
            Message::DatesVues(r) => {
                if let Some(l) = self.recu(r) {
                    self.etape = Etape::Dates(l);
                }
            }
            Message::Contenu(c) => {
                self.va(Etape::Attente("J'ouvre cette copie", "Un instant."));
                let id = c.id.clone();
                return apres(move || moteur::contenu(&id), move |r| Message::ContenuVu(c, r));
            }
            Message::ContenuVu(c, r) => {
                if let Some(l) = self.recu(r) {
                    self.etape = Etape::Contenu(c, l);
                }
            }
            Message::Rapporter(c, dossier) => {
                self.travaille(Etape::Retour);
                let frein = self.frein.clone();
                return apres(move || moteur::rends(&c.id, dossier.as_deref(), &frein), Message::Rapporte);
            }
            Message::Rapporte(r) => {
                if let Some(p) = self.recu(r) {
                    let nom = p.file_name().unwrap_or_default().to_string_lossy();
                    let texte = format!("Ils sont dans « {nom} », dans ton dossier personnel. Ceux que tu avais n'ont pas changé.");
                    self.accueil();
                    self.va(Etape::Fini("Tes fichiers sont revenus", texte, p));
                }
            }

            Message::VersionsVues(r) => match r {
                Ok(l) => self.etape = Etape::Versions(l),
                Err(Souci::Annule) => quitter(0),
                Err(Souci::Dit(t)) => self.etape = Etape::Rate(t),
            },
            Message::Reprendre(v) => {
                if let Ouverture::Versions(p) = self.ouverture.clone() {
                    self.va(Etape::Attente("Je la pose à côté", "Ton fichier d'aujourd'hui ne change pas."));
                    return apres(move || moteur::reprend(&v, &p), Message::Reposee);
                }
            }
            Message::Reposee(r) => {
                if let Some(p) = self.recu(r) {
                    let nom = p.file_name().unwrap_or_default().to_string_lossy();
                    let texte = format!("« {nom} » est à côté de l'autre, qui n'a pas changé.");
                    self.etape = Etape::Fini("La version est là", texte, p);
                }
            }
            Message::Perdus => {
                self.va(vues::GARDE);
                return apres(Histoire::ouvre, Message::Histoire);
            }
            Message::Histoire(r) => match r {
                Err(Souci::Annule) if self.avant.is_empty() => quitter(0),
                r => {
                    if let Some(h) = self.recu(r) {
                        return self.cherche(h);
                    }
                }
            },
            Message::Trouve(l) => {
                let premiers = self.effaces.is_empty() && !l.is_empty();
                self.effaces.extend(l);
                self.effaces.sort_by(|a, b| b.date.cmp(&a.date).then_with(|| a.place.cmp(&b.place)));
                // le champ de recherche apparaît avec eux : on peut taper tout de suite
                if premiers {
                    return widget::text_input::focus(CHAMP.clone());
                }
            }
            Message::Cherche => self.cherche = false,
            Message::Filtre(t) => self.filtre = t,
            Message::Remettre(e) => {
                let place = e.place.clone();
                self.remis.insert(place.clone(), None);
                return apres(move || moteur::remet(&e), move |r| Message::Remis(place, r));
            }
            Message::Remis(place, r) => {
                self.remis.remove(&place);
                match r {
                    Ok(p) => {
                        self.remis.insert(place, Some(p));
                    }
                    Err(Souci::Dit(t)) => self.va(Etape::Rate(t)),
                    Err(Souci::Annule) => {}
                }
            }
            Message::Etats => {
                if let Some(h) = &self.histoire {
                    let l = h.etats();
                    self.va(Etape::Etats(l));
                }
            }

            Message::Regarder(p) => moteur::ouvre(&p),
            Message::Montrer(p) => {
                if p.is_dir() { moteur::ouvre(&p) } else { moteur::montre(&p) }
                if matches!(self.etape, Etape::Fini(..)) {
                    quitter(0);
                }
            }
        }
        Task::none()
    }
}

impl Fenetre {
    /// Passe à une autre page, et garde celle-ci pour revenir. Une attente ou un travail n'y restent pas.
    fn va(&mut self, e: Etape) {
        let avant = std::mem::replace(&mut self.etape, e);
        if !matches!(avant, Etape::Attente(..) | Etape::Copie | Etape::Retour | Etape::Rate(_)) {
            self.avant.push(avant);
        }
    }

    /// Reprend la page d'avant ; il n'y en a pas : la première.
    fn remonte(&mut self) {
        self.etape = self.avant.pop().unwrap_or(Etape::Accueil);
    }

    fn accueil(&mut self) {
        self.avant.clear();
        self.etape = Etape::Accueil;
        self.etat = Etat::lit();
        self.cours = Cours::lit();
    }

    fn revient(&mut self) -> Task<Message> {
        match self.etape {
            Etape::Attente(..) | Etape::Copie | Etape::Retour => {}
            _ if self.avant.is_empty() => self.ferme(),
            _ => {
                if matches!(self.etape, Etape::Effaces) {
                    self.stop.store(true, Ordering::Relaxed);
                }
                self.remonte();
                self.etat = Etat::lit();
                return self.bat();
            }
        }
        Task::none()
    }

    /// Un résultat, ou la page qui dit ce qui n'a pas marché. Une demande annulée ramène à la page d'avant.
    fn recu<T>(&mut self, r: Result<T, Souci>) -> Option<T> {
        match r {
            Ok(t) => return Some(t),
            Err(Souci::Annule) => self.remonte(),
            Err(Souci::Dit(t)) => self.etape = Etape::Rate(t),
        }
        None
    }

    fn travaille(&mut self, e: Etape) {
        self.frein = Frein::default();
        self.arret = false;
        self.cours = None;
        self.va(e);
    }

    fn bat(&mut self) -> Task<Message> {
        match self.etape {
            Etape::Accueil => {
                self.etat = Etat::lit();
                self.cours = Cours::lit();
            }
            // une lecture ratée entre deux écritures ne fait pas reculer ce qu'on voit
            Etape::Copie | Etape::Retour => self.cours = Cours::lit().or(self.cours.take()),
            Etape::Disques(_) if !self.regarde => {
                self.regarde = true;
                return apres(moteur::disques, Message::DisquesVus);
            }
            _ => {}
        }
        Task::none()
    }

    fn cherche(&mut self, h: Histoire) -> Task<Message> {
        let etats = h.etats();
        self.histoire = Some(h);
        self.effaces.clear();
        self.cherche = true;
        self.stop = Arc::default();
        self.etape = Etape::Effaces;
        let stop = Arc::clone(&self.stop);
        let (tx, rx) = mpsc::unbounded();
        std::thread::spawn(move || {
            let (mut l, mut dernier) = (Vec::new(), Instant::now());
            effaces::cherche(&moteur::chez(), &etats, &stop, &mut |e| {
                l.push(e);
                if dernier.elapsed() > Duration::from_millis(120) {
                    dernier = Instant::now();
                    let _ = tx.unbounded_send(Message::Trouve(std::mem::take(&mut l)));
                }
            });
            if !stop.load(Ordering::Relaxed) {
                let _ = tx.unbounded_send(Message::Trouve(l));
                let _ = tx.unbounded_send(Message::Cherche);
            }
        });
        cosmic::task::stream(rx.map(cosmic::Action::from))
    }

    /// La touche Entrée fait ce que fait le bouton coloré.
    fn entree(&mut self) -> Task<Message> {
        let m = match &self.etape {
            Etape::Accueil if !self.etat.actif => Message::Disques { reprise: false },
            Etape::Accueil if self.cours.is_none() && self.branche() => Message::Copier,
            Etape::Disques(Some(l)) if l.len() == 1 && !self.actuel(&l[0]) => Message::Choisir(l[0].clone()),
            Etape::Saisie(_) => Message::Saisi,
            Etape::NouvelleCle(_) => Message::Copier,
            Etape::Cle(_) | Etape::Rate(_) => Message::Retour,
            Etape::Fini(_, _, p) => Message::Montrer(p.clone()),
            _ => return Task::none(),
        };
        self.update(m)
    }

    fn ferme(&mut self) {
        match self.etape {
            Etape::Copie => moteur::suis("copie"),
            Etape::Retour => moteur::suis("retour"),
            _ => {}
        }
        quitter(0)
    }

    /// Le disque de la copie est là, maintenant.
    pub fn branche(&self) -> bool {
        self.etat.uuid.is_empty() || Path::new("/dev/disk/by-uuid").join(&self.etat.uuid).exists()
    }

    /// Ce disque est celui de la copie : le choisir encore y commencerait une deuxième copie.
    pub fn actuel(&self, d: &Disque) -> bool {
        !self.reprise && self.etat.actif && self.etat.uuid == d.uuid
    }

    /// Depuis combien de jours la dernière copie est faite.
    pub fn age(&self) -> i64 {
        (maintenant() - self.etat.derniere) / 86400
    }

    pub fn quand(&self) -> String {
        Moment::de(self.etat.derniere).dit(Moment::de(maintenant()))
    }
}
