//! Parler à l'extension KeePassXC-Browser (Firefox) : la page demande, le trousseau répond.
//!
//! Le protocole est celui de KeePassXC. Les messages passent par une prise du dossier de la session, que les autres
//! comptes du PC ne voient pas, et sont chiffrés entre l'extension et nous.

use crate::coffre::{self, Coffre, Fiche};
use crate::code::Totp;
use crate::hasards::Recette;
use crate::moteur::{Resultat, Secret, dit, session};
use crate::sites;
use crate::sodium::{Boite, suivant};
use base64::{Engine, prelude::BASE64_STANDARD};
use futures::channel::mpsc::UnboundedSender;
use serde_json::{Map, Value, json};
use std::io::{self, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, mpsc};
use std::time::{Duration, Instant};

/// Le trousseau ouvert, partagé entre la fenêtre et Firefox. Rien : il est verrouillé.
static COFFRE: Mutex<Option<Coffre>> = Mutex::new(None);
/// Les conversations ouvertes, pour leur dire quand le trousseau s'ouvre ou se ferme.
static AMIS: Mutex<Vec<(usize, UnixStream)>> = Mutex::new(Vec::new());
/// Une demande de lien est à l'écran.
static DEMANDE: AtomicBool = AtomicBool::new(false);

/// La version de KeePassXC dont on parle la langue.
const VERSION: &str = "2.8.0";
/// Un message plus long n'en est pas un.
const TROP: usize = 1 << 20;

/// Ce que Firefox ou un second lancement demande à la fenêtre.
#[derive(Clone, Debug)]
pub enum Appel {
    /// Montre la fenêtre, avec le jeton du bureau s'il y en a un.
    Montre(String),
    /// Une page a besoin d'un mot de passe, et le trousseau est verrouillé.
    Ouvre,
    /// Un navigateur demande à se relier.
    Relie(mpsc::Sender<bool>),
    /// Une fiche a été gardée depuis une page.
    Garde(String),
    Verrouille,
    /// La clé USB vient d'être branchée.
    Cle,
    /// Le dernier navigateur est parti.
    Seul,
}

/// La dernière fois qu'une page a eu un mot de passe.
static SERVI: Mutex<Option<Instant>> = Mutex::new(None);

pub fn repos() -> Duration {
    SERVI.lock().unwrap_or_else(|e| e.into_inner()).map_or(Duration::MAX, |i| i.elapsed())
}

pub fn coffre() -> MutexGuard<'static, Option<Coffre>> {
    COFFRE.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn prise() -> Resultat<PathBuf> {
    Ok(session()?.join("prise"))
}

pub fn relies() -> usize {
    AMIS.lock().unwrap_or_else(|e| e.into_inner()).len()
}

/// Un navigateur a déjà été accepté dans ce trousseau.
pub fn relie() -> bool {
    RELIE.load(Ordering::Relaxed)
}

pub fn note_relie(oui: bool) {
    RELIE.store(oui, Ordering::Relaxed);
}
static RELIE: AtomicBool = AtomicBool::new(false);

/// Dit à Firefox que le trousseau vient de s'ouvrir ou de se fermer.
pub fn annonce(ouvert: bool) {
    let m = json!({ "action": if ouvert { "database-unlocked" } else { "database-locked" } });
    for (_, s) in AMIS.lock().unwrap_or_else(|e| e.into_inner()).iter_mut() {
        let _ = envoie(s, &m);
    }
}

fn envoie(s: &mut UnixStream, m: &Value) -> io::Result<()> {
    let t = Secret(m.to_string());
    let mut o = (t.len() as u32).to_le_bytes().to_vec();
    o.extend(t.as_bytes());
    s.write_all(&o)
}

fn recoit(s: &mut impl Read) -> io::Result<Value> {
    let mut n = [0; 4];
    s.read_exact(&mut n)?;
    let n = u32::from_le_bytes(n) as usize;
    if n > TROP {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut t = vec![0; n];
    s.read_exact(&mut t)?;
    Ok(serde_json::from_slice(&t)?)
}

/// Demande à celui qui tourne déjà de se montrer. Non : personne ne tourne.
pub fn demande_ailleurs(quoi: &str) -> bool {
    let jeton = std::env::var("XDG_ACTIVATION_TOKEN").unwrap_or_default();
    prise()
        .ok()
        .and_then(|p| UnixStream::connect(p).ok())
        .and_then(|mut s| {
            envoie(&mut s, &json!({ "givre": quoi, "jeton": jeton })).ok()?;
            recoit(&mut s).ok()
        })
        .is_some()
}

pub fn ecoute(appels: UnboundedSender<Appel>) -> Resultat<()> {
    let p = prise()?;
    let _ = std::fs::remove_file(&p);
    // Posée ailleurs puis déplacée : celui qui la voit apparaître peut s'y brancher aussitôt.
    let b = p.with_extension("neuve");
    let _ = std::fs::remove_file(&b);
    let l = UnixListener::bind(&b).and_then(|l| std::fs::rename(&b, &p).map(|()| l)).map_err(|e| dit("Firefox ne pourra pas me joindre", e))?;
    std::thread::spawn(move || {
        static NUMERO: AtomicUsize = AtomicUsize::new(0);
        for s in l.incoming().flatten() {
            let a = appels.clone();
            let n = NUMERO.fetch_add(1, Ordering::Relaxed);
            std::thread::spawn(move || {
                let _ = parle(s, n, &a);
                let mut amis = AMIS.lock().unwrap_or_else(|e| e.into_inner());
                let avant = amis.len();
                amis.retain(|x| x.0 != n);
                if avant > 0 && amis.is_empty() {
                    let _ = a.unbounded_send(Appel::Seul);
                }
            });
        }
    });
    Ok(())
}

fn parle(mut s: UnixStream, n: usize, appels: &UnboundedSender<Appel>) -> io::Result<()> {
    let mut c = Conversation { boite: None, reliee: false, appels };
    let mut connu = false;
    loop {
        let m = recoit(&mut s)?;
        if let Some(q) = m["givre"].as_str() {
            let jeton = m["jeton"].as_str().unwrap_or_default().to_owned();
            let _ = match q {
                "fond" => Ok(()),
                "verrouille" => appels.unbounded_send(Appel::Verrouille),
                "cle" => appels.unbounded_send(Appel::Cle),
                "bascule" => appels.unbounded_send(Appel::Montre("bascule".into())),
                _ => appels.unbounded_send(Appel::Montre(jeton)),
            };
            return envoie(&mut s, &json!({}));
        }
        let r = c.repond(&m);
        // Les annonces et les réponses partent du même endroit, l'une après l'autre.
        let mut amis = AMIS.lock().unwrap_or_else(|e| e.into_inner());
        if !connu {
            amis.push((n, s.try_clone()?));
            connu = true;
        }
        envoie(&mut s, &r)?;
    }
}

/// Les refus que l'extension connaît.
#[derive(Clone, Copy)]
enum Non {
    Verrouille = 1,
    PasDeCle = 3,
    Illisible = 4,
    Refuse = 6,
    PasRelie = 8,
    Inconnu = 12,
    PasDAdresse = 14,
    Rien = 15,
    MauvaisNumero = 18,
}

struct Conversation<'a> {
    boite: Option<Boite>,
    reliee: bool,
    appels: &'a UnboundedSender<Appel>,
}

impl Conversation<'_> {
    fn repond(&mut self, m: &Value) -> Value {
        let action = m["action"].as_str().unwrap_or_default();
        let mut requete = None;
        match self.traite(action, m, &mut requete) {
            Ok(r) => r,
            Err(non) => {
                let mot = match non {
                    Non::Verrouille => "Ton trousseau est verrouillé",
                    Non::Refuse => "C'est refusé",
                    Non::PasRelie => "Ce navigateur n'est pas relié à ton trousseau",
                    Non::Rien => "Rien pour cette page dans ton trousseau",
                    _ => "Le trousseau n'a pas compris",
                };
                let mut r = json!({ "action": action, "errorCode": (non as u32).to_string(), "error": mot });
                if let Some(q) = requete {
                    r["requestID"] = q;
                }
                r
            }
        }
    }

    fn traite(&mut self, action: &str, m: &Value, requete: &mut Option<Value>) -> Result<Value, Non> {
        let unique = m["nonce"].as_str().and_then(suivant);
        if action == "change-public-keys" {
            let unique = unique.ok_or(Non::PasDeCle)?;
            let b = m["publicKey"].as_str().and_then(Boite::avec).ok_or(Non::PasDeCle)?;
            let r = json!({ "action": action, "version": VERSION, "success": "true", "nonce": unique, "publicKey": b.publique });
            self.reliee = false;
            self.boite = Some(b);
            return Ok(r);
        }
        let boite = self.boite.as_ref().ok_or(Non::PasDeCle)?;
        if coffre().is_none() {
            if m["triggerUnlock"].as_str() == Some("true") {
                let _ = self.appels.unbounded_send(Appel::Ouvre);
            }
            return Err(Non::Verrouille);
        }
        let unique = unique.ok_or(Non::Illisible)?;
        let clair = boite.ouvre(m["message"].as_str().unwrap_or_default(), m["nonce"].as_str().unwrap_or_default()).ok_or(Non::Illisible)?;
        let q: Value = serde_json::from_slice(&clair).map_err(|_| Non::Illisible)?;
        // L'action en clair peut être changée en route : seule celle du message chiffré compte.
        if q["action"].as_str() != Some(action) {
            return Err(Non::Inconnu);
        }
        *requete = q.get("requestID").cloned();
        let mut r = Map::new();
        r.insert("hash".into(), EMPREINTE.into());
        let cle = boite.en_face.clone();
        self.action(action, &q, &cle, &mut r)?;
        for (k, v) in [("version", VERSION), ("success", "true"), ("nonce", &unique)] {
            r.entry(k).or_insert_with(|| v.into());
        }
        if let Some(q) = requete {
            r.insert("requestID".into(), q.clone());
        }
        let clair = Secret(Value::Object(r).to_string());
        let ferme = self.boite.as_ref().and_then(|b| b.ferme(clair.as_bytes(), &unique)).ok_or(Non::Illisible)?;
        Ok(json!({ "action": action, "message": ferme, "nonce": unique }))
    }

    fn action(&mut self, action: &str, q: &Value, en_face: &str, r: &mut Map<String, Value>) -> Result<(), Non> {
        let mot = |k: &str| q[k].as_str().unwrap_or_default();
        let mut met = |k: &str, v: Value| drop(r.insert(k.into(), v));
        match action {
            "get-databasehash" => {}
            "test-associate" => {
                let connue = coffre().as_ref().and_then(|c| c.lien(mot("id")));
                if connue.is_none_or(|c| c != mot("key")) {
                    return Err(Non::PasRelie);
                }
                self.reliee = true;
                RELIE.store(true, Ordering::Relaxed);
                met("id", mot("id").into());
            }
            "associate" => {
                let cle = [mot("idKey"), mot("key")].into_iter().find(|k| !k.is_empty()).ok_or(Non::PasRelie)?;
                if mot("key") != en_face {
                    return Err(Non::PasRelie);
                }
                let nom = self.relie(cle)?;
                self.reliee = true;
                RELIE.store(true, Ordering::Relaxed);
                met("id", nom.into());
            }
            "lock-database" => {
                let _ = self.appels.unbounded_send(Appel::Verrouille);
            }
            _ if !self.reliee => return Err(Non::PasRelie),
            "get-logins" => {
                let page = mot("url");
                if page.is_empty() {
                    return Err(Non::PasDAdresse);
                }
                if mot("httpAuth") == "true" {
                    return Err(Non::Rien);
                }
                let c = coffre();
                let v = convenables(&c.as_ref().ok_or(Non::Verrouille)?.fiches, page);
                if v.is_empty() {
                    return Err(Non::Rien);
                }
                *SERVI.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
                met("count", v.len().into());
                met("id", mot("id").into());
                met("entries", v.into_iter().map(entree).collect());
            }
            "get-totp" => {
                let id = numero(mot("uuid")).ok_or(Non::MauvaisNumero)?;
                let c = coffre();
                let f = c.as_ref().and_then(|c| c.fiches.iter().find(|f| f.id == id)).ok_or(Non::MauvaisNumero)?;
                met("totp", Totp::lit(&f.otp).map(|t| t.maintenant()).unwrap_or_default().into());
            }
            "set-login" => {
                if mot("url").is_empty() {
                    return Err(Non::PasDAdresse);
                }
                let fait = self.garde(mot("url"), mot("login"), mot("password"), mot("uuid"));
                met("count", Value::Null);
                met("entries", Value::Null);
                met("error", if fait.is_ok() { "success" } else { "error" }.into());
            }
            "generate-password" => {
                let m = Recette::default().fabrique().map_err(|_| Non::Refuse)?;
                met("password", m.0.as_str().into());
            }
            // Tout se range dans « Comptes » : pas de dossier à choisir.
            "get-database-groups" => {
                let g = json!({ "name": "Comptes", "uuid": "00000000000000000000000000000000", "children": [] });
                met("defaultGroup", "".into());
                met("groups", json!({ "groups": [g] }));
            }
            _ => return Err(Non::Inconnu),
        }
        Ok(())
    }

    /// Demande à la personne si elle veut relier ce navigateur, et retient sa clé.
    fn relie(&self, cle: &str) -> Result<String, Non> {
        if DEMANDE.swap(true, Ordering::SeqCst) {
            return Err(Non::Refuse);
        }
        let (dit, oui) = mpsc::channel();
        let _ = self.appels.unbounded_send(Appel::Relie(dit));
        // Sans réponse, la fenêtre laisse tomber la question, et `recv` rend une erreur.
        let oui = oui.recv().unwrap_or(false);
        DEMANDE.store(false, Ordering::SeqCst);
        if !oui {
            return Err(Non::Refuse);
        }
        let mut c = coffre();
        let c = c.as_mut().ok_or(Non::Verrouille)?;
        let nom = (1..).map(|n| if n == 1 { "Firefox".into() } else { format!("Firefox {n}") }).find(|n| c.lien(n).is_none()).unwrap_or_default();
        c.change(|a| {
            coffre::pose_lien(a, &nom, cle);
            Ok(())
        })
        .map_err(|_| Non::Refuse)?;
        // Une fois la réponse partie : les pages déjà ouvertes se réveillent, sans les recharger.
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(700));
            annonce(true);
        });
        Ok(nom)
    }

    fn garde(&self, page: &str, nom: &str, mot: &str, uuid: &str) -> Resultat<()> {
        let mut c = coffre();
        let c = c.as_mut().ok_or("verrouillé")?;
        let titre = sites::hote(page);
        let ancienne = match numero(uuid) {
            Some(id) => Some(c.fiches.iter().find(|f| f.id == id).ok_or("inconnue")?.clone()),
            // Le même compte existe déjà : on le met à jour au lieu d'en faire un double.
            None => convenables(&c.fiches, page).into_iter().find(|f| f.nom == nom).cloned(),
        };
        let f = match ancienne {
            Some(f) => Fiche { nom: if nom.is_empty() { f.nom.clone() } else { nom.into() }, mot: mot.into(), ..f },
            None => Fiche { titre: titre.clone(), nom: nom.into(), mot: mot.into(), adresse: origine(page), ..Fiche::default() },
        };
        let titre = f.titre.clone();
        c.change(|a| coffre::garde(a, &f))?;
        let _ = self.appels.unbounded_send(Appel::Garde(titre));
        Ok(())
    }
}

/// Une valeur fixe : elle dit seulement à l'extension que c'est toujours le même trousseau.
const EMPREINTE: &str = "6769767265000000000000000000000000000000000000000000000000000001";

/// Sans le chemin ni ce qui suit : une adresse de connexion peut porter des jetons.
fn origine(page: &str) -> String {
    url::Url::parse(page).map_or_else(|_| page.into(), |u| u.origin().ascii_serialization())
}

fn convenables<'a>(fiches: &'a [Fiche], page: &str) -> Vec<&'a Fiche> {
    let mut v: Vec<(u8, &Fiche)> = fiches
        .iter()
        .filter(|f| !f.jete && !f.mot.is_empty())
        .filter_map(|f| Some((f.adresses().filter_map(|a| sites::convient(a, page)).max()?, f)))
        .collect();
    // Un compte rangé pour cet hôte exact passe avant ceux du domaine.
    let mieux = v.iter().map(|x| x.0).max();
    v.retain(|x| Some(x.0) == mieux);
    v.sort_by_key(|x| (!x.1.favori, x.1.nom.to_lowercase()));
    v.into_iter().map(|x| x.1).collect()
}

fn entree(f: &Fiche) -> Value {
    let uuid: String = BASE64_STANDARD.decode(&f.id).unwrap_or_default().iter().map(|b| format!("{b:02x}")).collect();
    let mut e = json!({ "login": f.nom, "name": f.titre, "password": &*f.mot, "uuid": uuid, "group": f.genre.groupe() });
    if let Some(t) = Totp::lit(&f.otp) {
        e["totp"] = t.maintenant().into();
    }
    e
}

/// Le numéro d'une fiche, de l'écriture de l'extension à la nôtre.
fn numero(hexa: &str) -> Option<String> {
    let h: Vec<char> = hexa.chars().filter(|c| *c != '-').collect();
    if h.len() != 32 {
        return None;
    }
    let o: Option<Vec<u8>> = h.chunks(2).map(|p| Some((p[0].to_digit(16)? * 16 + p[1].to_digit(16)?) as u8)).collect();
    o.map(|o| BASE64_STANDARD.encode(o))
}

#[cfg(test)]
mod essais {
    use super::*;

    fn f(titre: &str, adresse: &str) -> Fiche {
        Fiche { titre: titre.into(), adresse: adresse.into(), mot: "x".into(), id: "AAECAwQFBgcICQoLDA0ODw==".into(), ..Fiche::default() }
    }

    #[test]
    fn choix() {
        let v = [f("a", "https://jeu.fr"), f("b", "https://compte.jeu.fr/"), f("c", "https://autre.fr")];
        let noms = |p| convenables(&v, p).iter().map(|f| f.titre.clone()).collect::<String>();
        assert_eq!((noms("https://compte.jeu.fr/x"), noms("https://jeu.fr/"), noms("https://jeu.fr.vol.com/")), ("b".into(), "a".into(), String::new()));
        let e = entree(&v[0]);
        assert_eq!(e["uuid"], "000102030405060708090a0b0c0d0e0f");
        assert_eq!(numero("000102030405060708090a0b0c0d0e0f").as_deref(), Some(v[0].id.as_str()));
        assert_eq!(numero("zz"), None);
        assert_eq!(origine("https://jeu.fr:8443/login?jeton=abc"), "https://jeu.fr:8443");
    }

    #[test]
    fn verrouille_ou_sans_cle() {
        let (a, _r) = futures::channel::mpsc::unbounded();
        let mut c = Conversation { boite: None, reliee: false, appels: &a };
        assert_eq!(c.repond(&json!({ "action": "get-logins" }))["errorCode"], "3");
        let n = BASE64_STANDARD.encode([1_u8; 24]);
        let k = BASE64_STANDARD.encode([9_u8; 32]);
        assert_eq!(c.repond(&json!({ "action": "change-public-keys", "nonce": n, "publicKey": k }))["success"], "true");
        assert_eq!(c.repond(&json!({ "action": "get-logins", "nonce": n, "message": "AAAA" }))["errorCode"], "1");
    }
}
