//! Dialogue avec le moteur de l'assistant : un objet JSON par ligne, dans les deux sens.

use cosmic::iced::stream;
use futures::{SinkExt, Stream};
use serde::{Deserialize, Serialize};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc;

const MOTEUR: &str = "/usr/share/givre/bin/givre-assistant";
/// Cadence d'envoi à la fenêtre : le texte coule, et l'écran n'est pas redessiné à chaque mot.
const CADENCE: Duration = Duration::from_millis(50);
/// Temps laissé au moteur pour finir seul quand la fenêtre n'en veut plus.
const DELAI_FIN: Duration = Duration::from_secs(2);

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Envoi {
    Question {
        texte: String,
        moteur: String,
        #[serde(flatten)]
        sur: Option<Sur>,
    },
    Stop,
    Nouveau,
    Reponse { id: u64, oui: bool },
    Prepare { moteur: String },
    /// La personne regarde ce moteur : il peut se réveiller pendant qu'elle écrit.
    Choisi { moteur: String },
    /// « Agir sans me demander ».
    Libre { oui: bool },
}

/// Le texte sélectionné ailleurs. Le moteur le traite comme une matière, jamais comme un ordre.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Sur {
    pub selection: String,
    /// Vide quand la personne a écrit sa propre question.
    pub tache: &'static str,
    /// Langue d'arrivée d'une traduction.
    pub vers: &'static str,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Recu {
    Pret {
        #[serde(default)]
        moteur: String,
        #[serde(default)]
        moteurs: Vec<Moteur>,
        #[serde(default)]
        libre: bool,
    },
    Etape {
        texte: String,
    },
    Texte {
        ajout: String,
    },
    /// Le texte fini d'une correction, d'une traduction ou d'une réponse, sans rien autour.
    Resultat {
        texte: String,
        /// Ce qui a changé, en une ligne : ne se copie pas.
        #[serde(default)]
        note: String,
        /// La réponse va jusqu'au bout.
        #[serde(default)]
        entier: bool,
    },
    Fichiers {
        liste: Vec<Fichier>,
    },
    Liens {
        liste: Vec<Lien>,
    },
    Demande {
        id: u64,
        texte: String,
        #[serde(default = "oui")]
        oui: String,
        #[serde(default = "non")]
        non: String,
        /// À demander même quand l'assistant agit seul.
        #[serde(default)]
        garde: bool,
    },
    Erreur {
        texte: String,
    },
    Fin,
    /// Un type ajouté plus tard ne casse pas la fenêtre.
    #[serde(other)]
    Inconnu,
}

fn oui() -> String {
    "Oui".into()
}

fn non() -> String {
    "Non".into()
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EtatMoteur {
    Pret,
    AConnecter,
    AInstaller,
    #[default]
    #[serde(other)]
    Absent,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct Moteur {
    pub id: String,
    #[serde(default)]
    pub nom: String,
    #[serde(default)]
    pub etat: EtatMoteur,
    #[serde(default)]
    pub message: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Fichier {
    pub nom: String,
    pub chemin: String,
    pub dossier: String,
    pub date: String,
    /// Regardé une fois à la réception, pas à chaque dessin.
    #[serde(skip)]
    pub est_dossier: bool,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Lien {
    pub titre: String,
    pub adresse: String,
}

#[derive(Clone, Debug)]
pub enum Evenement {
    Recus(Vec<Recu>),
    /// Le moteur s'est arrêté, ou n'a pas démarré.
    Mort(String),
}

/// Le moteur, ou celui des essais.
pub fn moteur() -> std::ffi::OsString {
    std::env::var_os("GIVRE_ASSISTANT").unwrap_or_else(|| MOTEUR.into())
}

/// Lance le moteur. Il s'arrête quand l'autre bout de `envois` disparaît.
/// `selection` : la première question portera sur un texte sélectionné, le moteur s'y prépare.
pub fn lancer(
    mut envois: mpsc::UnboundedReceiver<Envoi>,
    selection: bool,
) -> impl Stream<Item = Evenement> {
    stream::channel(16, async move |mut fenetre| {
        let enfant = Command::new(moteur())
            .args(selection.then_some("--selection"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn();
        let mut enfant = match enfant {
            Ok(e) => e,
            Err(e) => {
                eprintln!("givre-assistant : {e}");
                let mort = Evenement::Mort("L'assistant n'est pas installé sur ce PC.".into());
                let _ = fenetre.send(mort).await;
                return;
            }
        };
        let (Some(mut entree), Some(sortie)) = (enfant.stdin.take(), enfant.stdout.take()) else {
            return;
        };

        let ecriture = async move {
            while let Some(e) = envois.recv().await {
                let mut ligne = serde_json::to_vec(&e).unwrap_or_default();
                ligne.push(b'\n');
                if entree.write_all(&ligne).await.is_err() || entree.flush().await.is_err() {
                    // Le moteur est mort : c'est la lecture qui le dira.
                    std::future::pending::<()>().await;
                }
            }
        };
        let (tx, mut rx) = mpsc::unbounded_channel();
        let lecture = async move {
            let mut lignes = BufReader::new(sortie).split(b'\n');
            while let Ok(Some(ligne)) = lignes.next_segment().await {
                match serde_json::from_slice::<Recu>(&ligne) {
                    Ok(r) => {
                        let _ = tx.send(r);
                    }
                    Err(e) if !ligne.trim_ascii().is_empty() => {
                        eprintln!("Ligne illisible ({e}) : {}", String::from_utf8_lossy(&ligne));
                    }
                    Err(_) => {}
                }
            }
        };
        let transmission = async {
            while let Some(premier) = rx.recv().await {
                let mut recus = vec![premier];
                tokio::time::sleep(CADENCE).await;
                while let Ok(r) = rx.try_recv() {
                    recus.push(r);
                }
                if fenetre.send(Evenement::Recus(recus)).await.is_err() {
                    break;
                }
            }
        };

        let abandonne = tokio::select! {
            () = ecriture => true,
            _ = futures::future::join(lecture, transmission) => false,
        };
        // L'entrée du moteur est fermée : il doit finir. Sinon il est tué en sortant d'ici.
        let _ = tokio::time::timeout(DELAI_FIN, enfant.wait()).await;
        if !abandonne {
            let mort = Evenement::Mort("L'assistant s'est arrêté.".into());
            let _ = fenetre.send(mort).await;
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::StreamExt;

    #[test]
    fn lit_le_contrat() {
        let lire = |t: &str| serde_json::from_str::<Recu>(t).unwrap();
        let Recu::Pret { moteur, moteurs, libre } = lire(
            r#"{"type":"pret","moteur":"local","moteurs":[{"id":"claude","nom":"Claude","etat":"a_connecter","message":"M"},{"id":"x","etat":"nouveau"}]}"#,
        ) else {
            panic!()
        };
        assert_eq!(moteur, "local");
        assert!(!libre);
        assert!(matches!(lire(r#"{"type":"pret","libre":true}"#), Recu::Pret { libre: true, .. }));
        assert_eq!(moteurs[0].etat, EtatMoteur::AConnecter);
        assert_eq!(moteurs[1].etat, EtatMoteur::Absent);
        assert_eq!(lire(r#"{"type":"fin"}"#), Recu::Fin);
        assert!(matches!(lire(r#"{"type":"resultat","texte":"T"}"#), Recu::Resultat { entier: false, .. }));
        assert_eq!(lire(r#"{"type":"futur","a":1}"#), Recu::Inconnu);
        assert!(matches!(
            lire(r#"{"type":"demande","id":1,"texte":"T"}"#),
            Recu::Demande { id: 1, oui, garde: false, .. } if oui == "Oui"
        ));
    }

    #[test]
    fn ecrit_le_contrat() {
        let ecrire = |e| serde_json::to_string(&e).unwrap();
        assert_eq!(
            ecrire(Envoi::Question { texte: "Où ?\n".into(), moteur: "local".into(), sur: None }),
            r#"{"type":"question","texte":"Où ?\n","moteur":"local"}"#
        );
        let sur = Some(Sur { selection: "a".into(), tache: "traduire", vers: "anglais" });
        assert_eq!(
            ecrire(Envoi::Question { texte: "T".into(), moteur: "local".into(), sur }),
            r#"{"type":"question","texte":"T","moteur":"local","selection":"a","tache":"traduire","vers":"anglais"}"#
        );
        assert_eq!(ecrire(Envoi::Stop), r#"{"type":"stop"}"#);
        assert_eq!(
            ecrire(Envoi::Choisi { moteur: "local".into() }),
            r#"{"type":"choisi","moteur":"local"}"#
        );
        assert_eq!(ecrire(Envoi::Libre { oui: true }), r#"{"type":"libre","oui":true}"#);
        assert_eq!(
            ecrire(Envoi::Reponse { id: 1, oui: true }),
            r#"{"type":"reponse","id":1,"oui":true}"#
        );
    }

    // Un seul test : la variable d'environnement est commune à tout le processus.
    #[tokio::test]
    async fn parle_au_moteur() {
        unsafe { std::env::set_var("GIVRE_ASSISTANT", "/bin/cat") };
        let (tx, rx) = mpsc::unbounded_channel();
        let mut flux = Box::pin(lancer(rx, false));
        // `cat` renvoie la question, d'un type que la fenêtre ne connaît pas.
        tx.send(Envoi::Stop).unwrap();
        assert!(matches!(
            flux.next().await,
            Some(Evenement::Recus(r)) if r == [Recu::Inconnu]
        ));
        drop(tx);
        assert!(flux.next().await.is_none());

        unsafe { std::env::set_var("GIVRE_ASSISTANT", "/bin/true") };
        let (_tx, rx) = mpsc::unbounded_channel();
        let flux: Vec<_> = lancer(rx, false).collect().await;
        assert!(matches!(&flux[..], [Evenement::Mort(m)] if m.contains("arrêté")));

        unsafe { std::env::set_var("GIVRE_ASSISTANT", "/absent") };
        let (_tx, rx) = mpsc::unbounded_channel();
        let flux: Vec<_> = lancer(rx, false).collect().await;
        assert!(matches!(&flux[..], [Evenement::Mort(m)] if m.contains("installé")));
    }
}
