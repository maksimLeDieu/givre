//! Dialogue avec la commande `givre`, sans jamais bloquer la fenêtre.

use crate::modele::MisesAJour;
use cosmic::iced::stream;
use futures::{SinkExt, Stream};
use std::io::ErrorKind;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;
use tokio::sync::mpsc;
use tokio::time::timeout;

const LECTURE_MAX: Duration = Duration::from_secs(90);
/// Cadence d'envoi des lignes à la fenêtre : lisible, et léger à dessiner.
const CADENCE: Duration = Duration::from_millis(80);

fn givre() -> Command {
    let mut c = Command::new(std::env::var_os("GIVRE_COMMANDE").unwrap_or_else(|| "givre".into()));
    c.stdin(Stdio::null());
    c
}

fn echec_lancement(e: &std::io::Error) -> String {
    match e.kind() {
        ErrorKind::NotFound => {
            "La commande « givre » est introuvable. Centre Givre en a besoin pour lire et régler ton PC."
                .into()
        }
        ErrorKind::PermissionDenied => "La commande « givre » ne peut pas être exécutée.".into(),
        _ => format!("La commande « givre » n'a pas démarré ({e})."),
    }
}

/// Lit une réponse JSON courte.
pub async fn lire<T>(
    arguments: &'static [&'static str],
    analyse: fn(&[u8]) -> Result<T, serde_json::Error>,
) -> Result<T, String> {
    let sortie = givre().args(arguments).kill_on_drop(true).output();
    let sortie = timeout(LECTURE_MAX, sortie)
        .await
        .map_err(|_| "La commande « givre » met trop de temps à répondre.".to_owned())?
        .map_err(|e| echec_lancement(&e))?;
    analyse(&sortie.stdout).map_err(|e| {
        eprintln!(
            "givre {}: {e}\n{}",
            arguments.join(" "),
            String::from_utf8_lossy(&sortie.stderr)
        );
        "La commande « givre » a donné une réponse illisible.".to_owned()
    })
}

/// Nombre de mises à jour déjà téléchargées, à installer au prochain arrêt.
pub async fn mises_a_jour_pretes() -> u32 {
    let chemin = std::env::var_os("GIVRE_MAJ").unwrap_or_else(|| "/var/lib/givre/maj.json".into());
    // Le fichier manque tant que rien n'a été préparé : ce n'est pas une panne.
    std::fs::read(chemin)
        .ok()
        .and_then(|b| serde_json::from_slice::<MisesAJour>(&b).ok())
        .filter(|m| m.pret)
        .map_or(0, |m| m.nombre)
}

/// Ouvre un logiciel. Il vit sa vie : seul un échec rapide est signalé.
pub async fn ouvrir(arguments: Vec<String>) -> Result<(), String> {
    detacher(givre().args(arguments)).await
}

/// Ouvre un fichier avec le logiciel prévu pour lui.
pub async fn ouvrir_fichier(chemin: String) -> Result<(), String> {
    detacher(Command::new("xdg-open").arg(chemin).stdin(Stdio::null())).await
}

async fn detacher(commande: &mut Command) -> Result<(), String> {
    let mut enfant = commande
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|e| echec_lancement(&e))?;
    match timeout(Duration::from_secs(8), enfant.wait()).await {
        Ok(Ok(code)) if !code.success() => Err("L'ouverture n'a pas marché.".into()),
        _ => Ok(()),
    }
}

#[derive(Clone, Debug)]
pub enum Evenement {
    Lignes(Vec<String>),
    /// Code de sortie, ou la raison pour laquelle rien n'a démarré.
    Fin(Result<Option<i32>, String>),
}

/// Exécute une commande longue et envoie ses lignes au fil de l'eau.
pub fn executer(arguments: Vec<String>) -> impl Stream<Item = Evenement> {
    stream::channel(16, async move |mut vers_fenetre| {
        let enfant = givre()
            .args(&arguments)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // Son propre groupe : fermer un terminal n'interrompt pas une installation.
            .process_group(0)
            .spawn();
        let mut enfant = match enfant {
            Ok(e) => e,
            Err(e) => {
                let _ = vers_fenetre
                    .send(Evenement::Fin(Err(echec_lancement(&e))))
                    .await;
                return;
            }
        };

        let (tx, mut rx) = mpsc::unbounded_channel();
        if let Some(s) = enfant.stdout.take() {
            tokio::spawn(suivre(s, tx.clone()));
        }
        if let Some(s) = enfant.stderr.take() {
            tokio::spawn(suivre(s, tx.clone()));
        }
        drop(tx);

        let mut code = None;
        let mut ouvert = true;
        while ouvert {
            let mut lignes = Vec::new();
            tokio::select! {
                biased;
                ligne = rx.recv() => match ligne {
                    Some(l) => {
                        lignes.push(l);
                        tokio::time::sleep(CADENCE).await;
                    }
                    None => ouvert = false,
                },
                fin = enfant.wait(), if code.is_none() => {
                    code = Some(fin);
                    continue;
                }
                // Un programme resté en arrière-plan garde la sortie ouverte : on ne l'attend pas.
                () = tokio::time::sleep(Duration::from_millis(500)), if code.is_some() => {
                    ouvert = false;
                }
            }
            while let Ok(l) = rx.try_recv() {
                lignes.push(l);
            }
            if !lignes.is_empty() {
                let _ = vers_fenetre.send(Evenement::Lignes(lignes)).await;
            }
        }
        let fin = match code {
            Some(f) => f,
            None => enfant.wait().await,
        };
        let fin = fin.map(|c| c.code()).map_err(|e| e.to_string());
        let _ = vers_fenetre.send(Evenement::Fin(fin)).await;
    })
}

async fn suivre(mut source: impl AsyncRead + Unpin, vers: mpsc::UnboundedSender<String>) {
    let mut tampon = [0u8; 4096];
    let mut decoupe = Decoupe::default();
    loop {
        match source.read(&mut tampon).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                for ligne in decoupe.ajoute(&tampon[..n]) {
                    let _ = vers.send(ligne);
                }
            }
        }
    }
    if let Some(ligne) = decoupe.reste() {
        let _ = vers.send(ligne);
    }
}

/// Coupe un flux en lignes propres (retours chariot et couleurs de terminal compris).
#[derive(Default)]
struct Decoupe {
    ligne: Vec<u8>,
}

impl Decoupe {
    fn ajoute(&mut self, octets: &[u8]) -> Vec<String> {
        let mut sortie = Vec::new();
        for &o in octets {
            if o == b'\n' || o == b'\r' {
                sortie.extend(self.reste());
            } else {
                self.ligne.push(o);
                if self.ligne.len() >= 8192 {
                    sortie.extend(self.reste());
                }
            }
        }
        sortie
    }

    fn reste(&mut self) -> Option<String> {
        let brut = std::mem::take(&mut self.ligne);
        let ligne = sans_couleurs(&String::from_utf8_lossy(&brut));
        let ligne = ligne.trim_end();
        (!ligne.is_empty()).then(|| ligne.to_owned())
    }
}

fn sans_couleurs(texte: &str) -> String {
    let mut sortie = String::with_capacity(texte.len());
    let mut car = texte.chars().peekable();
    while let Some(c) = car.next() {
        match c {
            '\u{1b}' => match car.next() {
                Some('[') => {
                    for c in car.by_ref() {
                        if ('@'..='~').contains(&c) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    while let Some(c) = car.next() {
                        if c == '\u{7}' || (c == '\u{1b}' && car.next_if_eq(&'\\').is_some()) {
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\t' => sortie.push_str("    "),
            c if c.is_control() => {}
            c => sortie.push(c),
        }
    }
    sortie
}

/// « %% 40 Téléchargement » donne (0.4, "Téléchargement").
pub fn progression(ligne: &str) -> Option<(f32, String)> {
    let reste = ligne.strip_prefix("%%")?.trim_start();
    let (nombre, nom) = reste.split_once(char::is_whitespace).unwrap_or((reste, ""));
    let n: f32 = nombre
        .trim_end_matches('%')
        .replace(',', ".")
        .parse()
        .ok()?;
    n.is_finite()
        .then(|| (n.clamp(0.0, 100.0) / 100.0, nom.trim().to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::StreamExt;

    #[test]
    fn lignes_coupees_au_milieu() {
        let mut d = Decoupe::default();
        assert!(d.ajoute("T\u{e9}".as_bytes()[..2].as_ref()).is_empty());
        let mut suite = "T\u{e9}".as_bytes()[2..].to_vec();
        suite.extend(b"l\x1b[1;32m ok\x1b[0m\r10%\r\n\nfin");
        assert_eq!(d.ajoute(&suite), ["Tél ok", "10%"]);
        assert_eq!(d.reste().as_deref(), Some("fin"));
    }

    #[test]
    fn lit_la_progression() {
        assert_eq!(
            progression("%% 40 Téléchargement"),
            Some((0.4, "Téléchargement".into()))
        );
        assert_eq!(progression("%% 250"), Some((1.0, String::new())));
        assert_eq!(progression("%% NaN x"), None);
        assert_eq!(progression("40 %% x"), None);
    }

    // Un seul test : la variable d'environnement est commune à tout le processus.
    #[tokio::test]
    async fn execute_de_bout_en_bout() {
        let dossier = std::env::temp_dir().join(format!("centre-givre-{}", std::process::id()));
        std::fs::create_dir_all(&dossier).unwrap();
        let faux = dossier.join("givre");
        std::fs::write(
            &faux,
            "#!/bin/sh\ncase $1 in\nok) echo '%% 10 Début'; echo erreur >&2; echo fin;;\nnon) echo raté; exit 3;;\nfond) sleep 20 & echo parti;;\njson) echo '[]';;\n*) echo '<html>';;\nesac\n",
        )
        .unwrap();
        std::fs::set_permissions(&faux, std::os::unix::fs::PermissionsExt::from_mode(0o755))
            .unwrap();
        unsafe { std::env::set_var("GIVRE_COMMANDE", &faux) };

        let jouer = async |mot: &str| {
            let mut lignes = Vec::new();
            let mut fin = None;
            let mut flux = Box::pin(executer(vec![mot.into()]));
            while let Some(e) = flux.next().await {
                match e {
                    Evenement::Lignes(l) => lignes.extend(l),
                    Evenement::Fin(f) => fin = Some(f),
                }
            }
            lignes.sort();
            (lignes, fin.unwrap())
        };
        let (l, f) = jouer("ok").await;
        assert_eq!(l, ["%% 10 Début", "erreur", "fin"]);
        assert_eq!(f, Ok(Some(0)));
        assert_eq!(jouer("non").await, (vec!["raté".to_owned()], Ok(Some(3))));
        let fond = timeout(Duration::from_secs(5), jouer("fond")).await;
        assert_eq!(
            fond.expect("n'attend pas le programme resté ouvert").1,
            Ok(Some(0))
        );

        let brut = |b: &[u8]| crate::modele::liste::<crate::modele::Logiciel>(b);
        assert!(lire(&["json"], brut).await.unwrap().is_empty());
        assert!(
            lire(&["autre"], brut)
                .await
                .unwrap_err()
                .contains("illisible")
        );
        unsafe { std::env::set_var("GIVRE_COMMANDE", dossier.join("absent")) };
        assert!(
            lire(&["json"], brut)
                .await
                .unwrap_err()
                .contains("introuvable")
        );
        assert!(jouer("ok").await.1.unwrap_err().contains("introuvable"));
        std::fs::remove_dir_all(dossier).unwrap();
    }
}
