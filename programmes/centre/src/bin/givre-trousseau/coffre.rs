//! Le trousseau : un fichier KeePass (.kdbx), lisible aussi par KeePassXC et par les applis de téléphone.
//!
//! Deux fichiers. Le trousseau est chiffré avec une clé de 128 bits tirée au hasard : c'est le code de secours,
//! écrit sur papier. La serrure, à part, garde cette clé, chiffrée avec le mot de passe de la session (Argon2id)
//! et, si la personne veut, une clé USB. Une copie du trousseau ne s'ouvre donc qu'avec le code.

use crate::arbre::Noeud;
use crate::cle;
use crate::hasards;
use crate::moteur::*;
use base64::{Engine, prelude::BASE64_STANDARD};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Une serrure vide : Argon2id, 32 Mo, 48 passages. `keepassxc-cli` ne sait créer que de l'AES-KDF, bien plus
/// facile à attaquer avec des cartes graphiques. Fait par modele.py ; son mot de passe est « modele ».
const MODELE: &[u8] = include_bytes!("modele.kdbx");
const CORBEILLE: &str = "Corbeille";
/// La même dans la copie sur la clé USB (modele-cle.py), pour qu'une fusion remette chaque chose à sa place.
const CORBEILLE_ID: &str = "R2l2cmVDb3JiZWlsbGUwMQ==";
const RACINE: &str = "F69os494TDK6douojK65vQ==";
const AUCUN: &str = "AAAAAAAAAAAAAAAAAAAAAA==";
/// Les mots de passe d'avant qu'on garde pour chaque fiche.
const ANCIENS: usize = 10;

// ---------------------------------------------------------------- les endroits

fn memoire() -> PathBuf {
    dossier("XDG_CONFIG_HOME", ".config").join("givre/trousseau")
}

pub fn chemin_habituel() -> PathBuf {
    dossier_personnel("DOCUMENTS", "Documents").join("Trousseau/Trousseau.kdbx")
}

/// Où le trousseau devrait être.
pub fn chemin() -> PathBuf {
    fs::read_to_string(memoire())
        .ok()
        .map(|t| PathBuf::from(t.trim_end_matches('\n')))
        .filter(|p| p.is_absolute())
        .unwrap_or_else(chemin_habituel)
}

/// Un trousseau a déjà servi, mais son fichier n'est plus là.
pub fn perdu() -> bool {
    memoire().exists() && !chemin().exists()
}

fn retient(p: &Path) -> Resultat<()> {
    let m = memoire();
    fs::create_dir_all(m.parent().unwrap_or(Path::new("/")))
        .and_then(|()| fs::write(&m, format!("{}\n", p.display())))
        .map_err(|e| dit("Je n'ai pas pu retenir où est ton trousseau", e))
}

/// Ce qui ne quitte pas ce PC : la serrure, et la version d'avant du trousseau.
pub fn coulisses() -> PathBuf {
    dossier("XDG_DATA_HOME", ".local/share").join("givre/trousseau")
}

fn serrure() -> PathBuf {
    coulisses().join("serrure.kdbx")
}

pub fn serrure_posee() -> bool {
    serrure().exists()
}

// ---------------------------------------------------------------- la serrure

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refus {
    /// Ce n'est pas le bon mot de passe.
    Mot,
    /// C'est bien celui de la session, mais la serrure en attend un autre : il a changé.
    Change,
    /// La serrure s'ouvre, mais la session a un autre mot de passe depuis.
    Ancien,
    /// La clé USB n'est pas branchée.
    Usb,
    Panne(String),
}

impl From<String> for Refus {
    fn from(e: String) -> Self {
        Self::Panne(e)
    }
}

/// Garde la clé du trousseau derrière ce mot de passe, et ce fichier de clé USB s'il y en a un.
pub fn pose_serrure(mot: &str, usb: Option<&Path>, cle: &str) -> Resultat<()> {
    dossier_prive(&coulisses())?;
    let place = serrure();
    let b = Brouillon(place.with_extension("nouvelle"));
    neuf(&b.0, MODELE).map_err(|e| dit("Je n'ai pas pu écrire la serrure", e))?;
    let f = texte(&b.0)?;
    let s = commande(&["add", "-q", "-p", f, "cle"], &["modele", cle], None)?;
    if !s.bon {
        return Err(dit("La serrure n'a pas pu se fermer", s.erreur));
    }
    let mut a = vec!["db-edit", "-q", "-p"];
    if let Some(u) = usb {
        a.extend(["--set-key-file", texte(u)?]);
    }
    a.push(f);
    let s = commande(&a, &["modele", mot, mot], None)?;
    if !s.bon {
        return Err(dit("La serrure n'a pas pu se fermer", s.erreur));
    }
    // Avant de s'en servir : elle s'ouvre comme prévu, et plus avec le mot de passe du modèle ni sans la clé USB.
    let bonne = lit_serrure(&b.0, mot, usb)?.is_some_and(|c| &*c == cle);
    if !bonne || lit_serrure(&b.0, "modele", None)?.is_some() || (usb.is_some() && lit_serrure(&b.0, mot, None)?.is_some()) {
        return Err("La serrure ne s'est pas relue comme prévu. Rien n'a changé, réessaie.".into());
    }
    remplace(&b.0, &place).map_err(|e| dit("Je n'ai pas pu ranger la serrure", e))?;
    if usb.is_none() {
        cle::oublie();
    }
    Ok(())
}

fn lit_serrure(fichier: &Path, mot: &str, usb: Option<&Path>) -> Resultat<Option<Secret>> {
    let mut a = vec!["show", "-q", "-s", "-a", "Password"];
    if let Some(u) = usb {
        a.extend(["-k", texte(u)?]);
    }
    a.extend([texte(fichier)?, "cle"]);
    let s = commande(&a, &[mot], None)?;
    Ok(s.bon.then(|| s.dit.trim_end_matches('\n').into()))
}

/// La clé du trousseau, avec le mot de passe de la session.
pub fn ouvre_serrure(mot: &str) -> Result<Secret, Refus> {
    let cle = essaie_serrure(mot)?;
    match (cle, crate::pam::est_celui_de_la_session(mot)) {
        (Some(_), Some(false)) => Err(Refus::Ancien),
        (Some(c), _) => Ok(c),
        (None, Some(true)) => Err(Refus::Change),
        (None, _) => Err(Refus::Mot),
    }
}

/// Ce que ce mot de passe ouvre, qu'il soit encore celui de la session ou non.
pub fn essaie_serrure(mot: &str) -> Result<Option<Secret>, Refus> {
    let s = serrure();
    if cle::demandee() {
        let cles = cle::branchees();
        if cles.is_empty() {
            return Err(Refus::Usb);
        }
        for c in &cles {
            if let Some(c) = lit_serrure(&s, mot, Some(&c.fichier()))? {
                return Ok(Some(c));
            }
        }
        return Ok(None);
    }
    Ok(lit_serrure(&s, mot, None)?)
}

// ---------------------------------------------------------------- les fiches

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Genre {
    #[default]
    Compte,
    Wifi,
    Carte,
    Note,
}

impl Genre {
    pub const TOUS: [Self; 4] = [Self::Compte, Self::Wifi, Self::Carte, Self::Note];

    pub fn groupe(self) -> &'static str {
        match self {
            Self::Compte => "Comptes",
            Self::Wifi => "Wi-Fi",
            Self::Carte => "Cartes",
            Self::Note => "Notes",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Autre {
    pub nom: String,
    pub valeur: Secret,
    pub cache: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fiche {
    /// Vide tant que la fiche n'est pas dans le trousseau.
    pub id: String,
    pub genre: Genre,
    pub titre: String,
    pub nom: String,
    pub mot: Secret,
    pub adresse: String,
    pub note: Secret,
    /// Une adresse otpauth://
    pub otp: Secret,
    pub favori: bool,
    pub autres: Vec<Autre>,
    pub pieces: Vec<String>,
    /// En secondes depuis 1970.
    pub modifie: i64,
    pub jete: bool,
    pub anciens: Vec<(i64, Secret)>,
}

impl Fiche {
    pub fn autre(&self, nom: &str) -> &str {
        self.autres.iter().find(|a| a.nom == nom).map_or("", |a| &a.valeur)
    }

    /// Le même compte : même endroit, même nom.
    pub fn meme(&self, autre: &Self) -> bool {
        let ou = |f: &Self| if f.adresse.is_empty() { f.titre.to_lowercase() } else { crate::sites::hote(&f.adresse) };
        self.nom == autre.nom && ou(self) == ou(autre)
    }

    /// Les adresses de cette fiche, celles d'autres applis KeePass comprises.
    pub fn adresses(&self) -> impl Iterator<Item = &str> {
        let plus = self.autres.iter().filter(|a| a.nom.starts_with("KP2A_URL")).map(|a| &*a.valeur);
        std::iter::once(self.adresse.as_str()).chain(plus).filter(|a| !a.is_empty())
    }
}

/// Les secondes entre l'an 1 (KeePass) et 1970.
const DEPUIS_AN_1: i64 = 62_135_596_800;

/// Les anciens fichiers KeePass écrivent « 2026-12-26T20:35:14Z », les nouveaux un nombre en base64.
fn lit_date(t: &str) -> i64 {
    if t.len() == 20 && t.ends_with('Z') {
        let n = |de: usize, a: usize| t.get(de..a).and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
        let (a, m) = if n(5, 7) > 2 { (n(0, 4), n(5, 7) - 3) } else { (n(0, 4) - 1, n(5, 7) + 9) };
        let jours = 365 * a + a / 4 - a / 100 + a / 400 + (153 * m + 2) / 5 + n(8, 10) - 1 - 719_468;
        return jours * 86400 + n(11, 13) * 3600 + n(14, 16) * 60 + n(17, 19);
    }
    BASE64_STANDARD.decode(t).ok().and_then(|o| <[u8; 8]>::try_from(o).ok()).map_or(0, |o| i64::from_le_bytes(o) - DEPUIS_AN_1)
}

fn date(quand: i64) -> String {
    BASE64_STANDARD.encode((quand + DEPUIS_AN_1).to_le_bytes())
}

fn maintenant() -> i64 {
    crate::code::heure().as_secs() as i64
}

fn numero() -> Resultat<String> {
    Ok(BASE64_STANDARD.encode(hasard::<16>()?))
}

/// La valeur d'un champ.
fn champ<'a>(e: &'a Noeud, nom: &str) -> &'a str {
    e.fils.iter().find(|s| s.nom == "String" && s.dit("Key") == nom).map_or("", |s| s.dit("Value"))
}

fn pose_champ(e: &mut Noeud, nom: &str, valeur: &str, cache: bool) {
    let i = e.fils.iter().position(|s| s.nom == "String" && s.dit("Key") == nom).unwrap_or_else(|| {
        let mut s = Noeud::neuf("String");
        s.pose("Key", nom);
        e.fils.push(s);
        e.fils.len() - 1
    });
    let v = e.fils[i].fils("Value");
    v.change(valeur);
    v.marques.retain(|m| m.0 != "ProtectInMemory");
    if cache {
        v.marques.push(("ProtectInMemory".into(), "True".into()));
    }
}

const CONNUS: [&str; 6] = ["Title", "UserName", "Password", "URL", "Notes", "otp"];

fn lit_fiche(e: &Noeud, genre: Genre, jete: bool) -> Fiche {
    let temps = |e: &Noeud| lit_date(e.a("Times").map_or("", |t| t.dit("LastModificationTime")));
    let mot = champ(e, "Password");
    let mut anciens: Vec<(i64, Secret)> = Vec::new();
    for h in e.a("History").map_or(&[][..], |h| &h.fils) {
        let m = champ(h, "Password");
        if !m.is_empty() && m != mot && !anciens.iter().any(|a| &*a.1 == m) {
            anciens.push((temps(h), m.into()));
        }
    }
    anciens.sort_by_key(|a| -a.0);
    Fiche {
        id: e.dit("UUID").into(),
        genre,
        titre: champ(e, "Title").into(),
        nom: champ(e, "UserName").into(),
        mot: mot.into(),
        adresse: champ(e, "URL").into(),
        note: champ(e, "Notes").into(),
        otp: champ(e, "otp").into(),
        favori: e.dit("Tags").split([';', ',']).any(|t| t.trim() == "Favori"),
        autres: e
            .fils
            .iter()
            .filter(|s| s.nom == "String" && !CONNUS.contains(&s.dit("Key")))
            .map(|s| Autre {
                nom: s.dit("Key").into(),
                valeur: s.dit("Value").into(),
                cache: s.a("Value").is_some_and(|v| v.marques.iter().any(|m| m.0 == "ProtectInMemory" && m.1 == "True")),
            })
            .collect(),
        pieces: e.fils.iter().filter(|b| b.nom == "Binary").map(|b| b.dit("Key").into()).collect(),
        modifie: temps(e),
        jete,
        anciens,
    }
}

fn ecrit_fiche(e: &mut Noeud, f: &Fiche) {
    pose_champ(e, "Title", &f.titre, false);
    pose_champ(e, "UserName", &f.nom, false);
    pose_champ(e, "Password", &f.mot, true);
    pose_champ(e, "URL", &f.adresse, false);
    pose_champ(e, "Notes", &f.note, false);
    e.fils.retain(|s| {
        let k = s.dit("Key");
        s.nom != "String" || CONNUS[..5].contains(&k) || (k == "otp" && !f.otp.is_empty()) || f.autres.iter().any(|a| a.nom == k && !a.valeur.is_empty())
    });
    if !f.otp.is_empty() {
        pose_champ(e, "otp", &f.otp, true);
    }
    for a in f.autres.iter().filter(|a| !a.valeur.is_empty() && !a.nom.is_empty() && !CONNUS.contains(&a.nom.as_str())) {
        pose_champ(e, &a.nom, &a.valeur, a.cache);
    }
    let mut marques: Vec<String> =
        e.dit("Tags").split([';', ',']).map(str::trim).filter(|t| !t.is_empty() && *t != "Favori").map(str::to_owned).collect();
    marques.extend(f.favori.then(|| "Favori".into()));
    e.pose("Tags", &marques.join(";"));
}

// ---------------------------------------------------------------- l'arbre des groupes

fn racine(a: &mut Noeud) -> &mut Noeud {
    a.fils("Root").fils("Group")
}

/// Passe sur tous les groupes ; dit si on est dans la corbeille.
fn parcours<'a>(g: &'a Noeud, corbeille: &str, jete: bool, genre: Genre, f: &mut impl FnMut(&'a Noeud, Genre, bool)) {
    for x in &g.fils {
        match x.nom.as_str() {
            "Entry" => f(x, genre, jete),
            "Group" => {
                let genre = Genre::TOUS.into_iter().find(|n| n.groupe().eq_ignore_ascii_case(x.dit("Name"))).unwrap_or(genre);
                parcours(x, corbeille, jete || x.dit("UUID") == corbeille, genre, f);
            }
            _ => {}
        }
    }
}

pub fn fiches(a: &Noeud) -> Vec<Fiche> {
    let corbeille = a.a("Meta").map_or("", |m| m.dit("RecycleBinUUID"));
    let mut v = Vec::new();
    if let Some(g) = a.a("Root").and_then(|r| r.a("Group")) {
        parcours(g, if corbeille == AUCUN { "" } else { corbeille }, false, Genre::Compte, &mut |e, genre, jete| v.push(lit_fiche(e, genre, jete)));
    }
    v
}

fn a_des_pieces(n: &Noeud) -> bool {
    n.nom == "Binary" || n.fils.iter().any(a_des_pieces)
}

/// Enlève une fiche de l'endroit où elle est ; rend aussi le numéro de son groupe.
fn prend(g: &mut Noeud, id: &str) -> Option<(Noeud, String)> {
    if let Some(i) = g.fils.iter().position(|e| e.nom == "Entry" && e.dit("UUID") == id) {
        return Some((g.fils.remove(i), g.dit("UUID").into()));
    }
    g.fils.iter_mut().filter(|f| f.nom == "Group").find_map(|g| prend(g, id))
}

fn trouve<'a>(g: &'a mut Noeud, id: &str) -> Option<&'a mut Noeud> {
    g.fils.iter_mut().find_map(|f| match f.nom.as_str() {
        "Entry" if f.dit("UUID") == id => Some(f),
        "Group" => trouve(f, id),
        _ => None,
    })
}

fn temps(n: &mut Noeud, noms: &[&str]) {
    let d = date(maintenant());
    for t in noms {
        n.fils("Times").pose(t, &d);
    }
}

fn groupe_neuf(nom: &str) -> Resultat<Noeud> {
    let mut g = Noeud::neuf("Group");
    g.pose("UUID", &numero()?);
    g.pose("Name", nom);
    temps(&mut g, &["CreationTime", "LastModificationTime", "LastAccessTime", "LocationChanged"]);
    Ok(g)
}

/// Le groupe de ce nom sous la racine, créé s'il manque.
fn groupe<'a>(a: &'a mut Noeud, nom: &str) -> Resultat<&'a mut Noeud> {
    let r = racine(a);
    let i = match r.fils.iter().position(|g| g.nom == "Group" && g.dit("Name").eq_ignore_ascii_case(nom)) {
        Some(i) => i,
        None => {
            r.fils.push(groupe_neuf(nom)?);
            r.fils.len() - 1
        }
    };
    Ok(&mut r.fils[i])
}

/// Une fiche nouvelle ou changée ; rend son numéro.
pub fn garde(a: &mut Noeud, f: &Fiche) -> Resultat<String> {
    let id = if f.id.is_empty() { numero()? } else { f.id.clone() };
    if let Some(e) = trouve(racine(a), &id) {
        let mut avant = e.clone();
        avant.fils.retain(|x| x.nom != "History");
        ecrit_fiche(e, f);
        temps(e, &["LastModificationTime", "LastAccessTime"]);
        let h = &mut e.fils("History").fils;
        h.push(avant);
        let trop = h.len().saturating_sub(ANCIENS);
        h.drain(..trop);
        let avant = fiches(a).into_iter().find(|x| x.id == id).map(|x| x.genre);
        if avant != Some(f.genre)
            && let Some((mut e, _)) = prend(racine(a), &id)
        {
            temps(&mut e, &["LocationChanged"]);
            groupe(a, f.genre.groupe())?.fils.push(e);
        }
        return Ok(id);
    }
    let mut e = Noeud::neuf("Entry");
    e.pose("UUID", &id);
    temps(&mut e, &["CreationTime", "LastModificationTime", "LastAccessTime", "LocationChanged"]);
    ecrit_fiche(&mut e, f);
    groupe(a, f.genre.groupe())?.fils.push(e);
    Ok(id)
}

pub fn jette(a: &mut Noeud, id: &str) -> Resultat<()> {
    let Some((mut e, dou)) = prend(racine(a), id) else { return Ok(()) };
    e.pose("PreviousParentGroup", &dou);
    temps(&mut e, &["LocationChanged"]);
    let connue = a.a("Meta").map_or("", |m| m.dit("RecycleBinUUID")).to_owned();
    let r = racine(a);
    if let Some(g) = r.fils.iter_mut().find(|g| g.nom == "Group" && g.dit("UUID") == connue) {
        g.fils.push(e);
        return Ok(());
    }
    let g = groupe(a, CORBEILLE)?;
    g.fils.push(e);
    g.pose("UUID", CORBEILLE_ID);
    let id = CORBEILLE_ID;
    let m = a.fils("Meta");
    m.pose("RecycleBinEnabled", "True");
    m.pose("RecycleBinUUID", id);
    m.pose("RecycleBinChanged", &date(maintenant()));
    Ok(())
}

/// Sort une fiche de la corbeille, et la remet d'où elle vient.
pub fn reprend(a: &mut Noeud, id: &str) -> Resultat<()> {
    fn va(g: &mut Noeud, ou: &str, e: &mut Option<Noeud>) {
        if g.dit("UUID") == ou {
            g.fils.extend(e.take());
        } else {
            g.fils.iter_mut().filter(|f| f.nom == "Group").for_each(|g| va(g, ou, e));
        }
    }
    let Some((mut e, corbeille)) = prend(racine(a), id) else { return Ok(()) };
    temps(&mut e, &["LocationChanged"]);
    let ou = e.dit("PreviousParentGroup").to_owned();
    let mut e = Some(e);
    if ou != corbeille {
        va(racine(a), &ou, &mut e);
    }
    if let Some(e) = e {
        groupe(a, Genre::Compte.groupe())?.fils.push(e);
    }
    Ok(())
}

/// Efface pour de bon ce qui est dans la corbeille.
pub fn vide_corbeille(a: &mut Noeud) -> Resultat<()> {
    let d = date(maintenant());
    for f in fiches(a).iter().filter(|f| f.jete) {
        prend(racine(a), &f.id);
        let mut o = Noeud::neuf("DeletedObject");
        o.pose("UUID", &f.id);
        o.pose("DeletionTime", &d);
        a.fils("Root").fils("DeletedObjects").fils.push(o);
    }
    Ok(())
}

/// Les liens avec les navigateurs : un nom et une clé publique, au même endroit que KeePassXC.
pub fn lien(a: &Noeud, nom: &str) -> Option<String> {
    let c = a.a("Meta")?.a("CustomData")?;
    c.fils.iter().find(|i| i.dit("Key") == format!("KPXC_BROWSER_{nom}")).map(|i| i.dit("Value").into())
}

pub fn pose_lien(a: &mut Noeud, nom: &str, cle: &str) {
    let c = a.fils("Meta").fils("CustomData");
    let mut i = Noeud::neuf("Item");
    i.pose("Key", &format!("KPXC_BROWSER_{nom}"));
    i.pose("Value", cle);
    c.fils.push(i);
}

// ---------------------------------------------------------------- le trousseau ouvert

type Empreinte = Option<(SystemTime, u64)>;

fn empreinte(p: &Path) -> Empreinte {
    let m = fs::metadata(p).ok()?;
    Some((m.modified().ok()?, m.len()))
}

pub struct Coffre {
    pub cle: Secret,
    ou: PathBuf,
    arbre: Noeud,
    pub fiches: Vec<Fiche>,
    vu: Empreinte,
}

fn lit_fichier(p: &Path, mot: &str) -> Resultat<Option<Noeud>> {
    let s = commande(&["export", "-f", "xml", texte(p)?], &[mot], None)?;
    if s.bon {
        return Noeud::lit(&s.dit).map(Some);
    }
    if s.erreur.contains("Invalid credentials") || s.erreur.contains("HMAC mismatch") { Ok(None) } else { Err(dit("Je n'ai pas pu lire ton trousseau", s.erreur)) }
}

/// Écrit tout le trousseau dans un fichier neuf, le relit, puis seulement le met à sa place.
fn ecrit_fichier(p: &Path, a: &Noeud, cle: &str) -> Resultat<Vec<Fiche>> {
    let b = Brouillon(p.with_file_name(".Trousseau.nouveau.kdbx"));
    let _ = fs::remove_file(&b.0);
    let x = Secret(a.ecrit());
    let m = en_memoire(&x)?;
    let depuis = format!("/proc/self/fd/{}", std::os::fd::AsRawFd::as_raw_fd(&m));
    let s = commande(&["import", "-q", "-p", &depuis, texte(&b.0)?], &[cle, cle], Some(&m))?;
    if !s.bon {
        return Err(dit("Le trousseau n'a pas pu s'enregistrer", s.erreur));
    }
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&b.0, fs::Permissions::from_mode(0o600)).map_err(|e| dit("Le trousseau n'a pas pu s'enregistrer", e))?;
    let relu = lit_fichier(&b.0, cle)?.map(|a| fiches(&a)).unwrap_or_default();
    // Ce qui est attendu est lu dans ce qui a été écrit, là où les signes interdits sont déjà partis.
    let attendu = fiches(&Noeud::lit(&x)?);
    let range = |v: &[Fiche]| {
        let mut v = v.to_vec();
        v.sort_by(|a, b| a.id.cmp(&b.id));
        v.iter_mut().for_each(|f| {
            f.autres.sort_by(|a, b| a.nom.cmp(&b.nom));
            f.pieces.sort();
        });
        v
    };
    if range(&relu) != range(&attendu) {
        #[cfg(test)]
        for (a, b) in range(&relu).iter().zip(&range(&attendu)).filter(|(a, b)| a != b) {
            eprintln!("{a:?}\n{b:?}\n{:?} {:?} {:?} {:?}", &*a.mot, &*b.mot, &*a.note, &*b.note);
        }
        return Err("Le trousseau ne s'est pas relu comme prévu. L'ancien est toujours là, rien n'est perdu.".into());
    }
    if p.exists() {
        // La version d'avant reste à portée, sur ce PC seulement.
        dossier_prive(&coulisses())?;
        fs::read(p).and_then(|o| neuf(&coulisses().join("avant.kdbx"), &o)).map_err(|e| dit("Je n'ai pas pu garder la version d'avant", e))?;
    }
    remplace(&b.0, p).map_err(|e| dit("Je n'ai pas pu ranger le trousseau", e))?;
    Ok(relu)
}

/// Un trousseau vide, avec un code de secours neuf. N'écrase jamais un fichier qui existe.
pub fn cree() -> Resultat<Coffre> {
    let ou = chemin_habituel();
    let d = ou.parent().unwrap_or(Path::new("/"));
    if ou.exists() {
        return Err(format!("Il y a déjà un trousseau dans {}. Ouvre-le avec « J'ai déjà un trousseau ».", d.display()));
    }
    dossier_prive(d)?;
    let mut a = Noeud::neuf("KeePassFile");
    let m = a.fils("Meta");
    m.pose("Generator", "Givre");
    m.pose("DatabaseName", "Trousseau");
    m.pose("RecycleBinEnabled", "True");
    m.pose("HistoryMaxItems", &ANCIENS.to_string());
    let mut r = groupe_neuf("Trousseau")?;
    r.pose("UUID", RACINE);
    // Une donnée à nous sur la racine : KeePassXC écrit alors toujours la version 4 du format, la plus sûre.
    let mut i = Noeud::neuf("Item");
    i.pose("Key", "Givre");
    i.pose("Value", "1");
    r.fils("CustomData").fils.push(i);
    for g in Genre::TOUS {
        r.fils.push(groupe_neuf(g.groupe())?);
    }
    a.fils("Root").fils.push(r);
    let cle = hasards::code_de_secours()?;
    ecrit_fichier(&ou, &a, &cle)?;
    retient(&ou)?;
    Coffre::ouvre_a(&ou, &cle)?.ok_or_else(|| "Le trousseau ne s'est pas relu".into())
}

impl Coffre {
    /// Rien : ce n'est pas la bonne clé.
    pub fn ouvre_a(ou: &Path, cle: &str) -> Resultat<Option<Self>> {
        let vu = empreinte(ou);
        if vu.is_none() {
            return Err(format!("Je ne trouve plus ton trousseau. Il devrait être ici : {}", ou.display()));
        }
        Ok(lit_fichier(ou, cle)?.map(|arbre| Self { cle: cle.into(), ou: ou.into(), fiches: fiches(&arbre), arbre, vu }))
    }

    pub fn ouvre(cle: &str) -> Resultat<Option<Self>> {
        Self::ouvre_a(&chemin(), cle)
    }

    /// Prend ce fichier comme trousseau (une copie retrouvée, par exemple).
    pub fn adopte(&self) -> Resultat<()> {
        retient(&self.ou)
    }

    /// Efface ce trousseau tout neuf, qui n'a pas pu recevoir sa serrure.
    pub fn defait(self) {
        if self.fiches.is_empty() {
            let _ = fs::remove_file(&self.ou);
            let _ = fs::remove_file(memoire());
        }
    }

    /// Prêt pour une copie sur une clé USB.
    pub fn pour_la_cle(&mut self) -> Resultat<()> {
        let mut a = self.arbre.clone();
        corbeille_commune(&mut a);
        let id = |a: &Noeud| a.a("Meta").map_or(String::new(), |m| m.dit("RecycleBinUUID").to_owned());
        if id(&a) == id(&self.arbre) { Ok(()) } else { self.change(|_| Ok(())) }
    }

    pub fn fichier(&self) -> &Path {
        &self.ou
    }

    pub fn lien(&self, nom: &str) -> Option<String> {
        lien(&self.arbre, nom)
    }

    /// Change le trousseau, sur le disque puis ici. En cas d'erreur, rien n'a bougé.
    pub fn change<T>(&mut self, f: impl FnOnce(&mut Noeud) -> Resultat<T>) -> Resultat<T> {
        // KeePassXC ou une copie remise en place a pu y toucher : on part toujours de ce qui est sur le disque.
        if empreinte(&self.ou) != self.vu {
            let lu = Self::ouvre_a(&self.ou, &self.cle)?;
            *self = lu.ok_or("Ton trousseau a été remplacé par un autre, qui ne s'ouvre pas avec le même code.")?;
        }
        // `keepassxc-cli export` ne sort pas le contenu des pièces jointes : tout réécrire les perdrait.
        if a_des_pieces(&self.arbre) {
            return Err("Ton trousseau contient des fichiers joints, mis avec KeePassXC. Pour ne pas les perdre, change-le avec KeePassXC, ou enlève-les d'abord.".into());
        }
        let mut a = self.arbre.clone();
        let r = f(&mut a)?;
        corbeille_commune(&mut a);
        self.fiches = ecrit_fichier(&self.ou, &a, &self.cle)?;
        self.arbre = a;
        self.vu = empreinte(&self.ou);
        Ok(r)
    }

    /// Ajoute ce qui manque ; rend le nombre de fiches ajoutées, et celui des mots de passe mis à jour.
    pub fn importe(&mut self, nouvelles: &[Fiche]) -> Resultat<(usize, usize)> {
        let la = self.fiches.clone();
        let mut compte = (0, 0);
        let mut a_garder: Vec<Fiche> = Vec::new();
        for n in nouvelles {
            let pareille = |f: &&mut Fiche| f.meme(n);
            if let Some(f) = la.iter().find(|f| !f.jete && f.meme(n) && f.mot == n.mot) {
                // Déjà là : seul un code à six chiffres peut manquer.
                if f.otp.is_empty() && !n.otp.is_empty() {
                    a_garder.push(Fiche { otp: n.otp.clone(), ..f.clone() });
                    compte.1 += 1;
                }
            } else if a_garder.iter_mut().find(pareille).is_some_and(|f| f.mot == n.mot) {
            } else {
                a_garder.push(n.clone());
                compte.0 += 1;
            }
        }
        if a_garder.is_empty() {
            return Ok(compte);
        }
        self.change(|a| a_garder.iter().try_for_each(|f| garde(a, f).map(drop)))?;
        Ok(compte)
    }
}

/// Rien : ce n'est pas le bon mot de passe.
pub fn arbre_de(p: &Path, mot: &str) -> Resultat<Option<Noeud>> {
    lit_fichier(p, mot)
}

/// Ce qui a été effacé pour de bon dans cet arbre.
pub fn effacees(a: &Noeud) -> Vec<String> {
    a.a("Root").and_then(|r| r.a("DeletedObjects")).map_or(vec![], |d| d.fils.iter().map(|o| o.dit("UUID").to_owned()).collect())
}

pub fn fiches_de(p: &Path, mot: &str) -> Resultat<Option<Vec<Fiche>>> {
    Ok(lit_fichier(p, mot)?.map(|a| fiches(&a)))
}

/// La corbeille de tous nos fichiers porte le même numéro : une fusion ne la prend pas pour un groupe ordinaire.
fn corbeille_commune(a: &mut Noeud) {
    let ici = a.a("Meta").map_or("", |m| m.dit("RecycleBinUUID")).to_owned();
    if ici == CORBEILLE_ID {
        return;
    }
    let r = racine(a);
    if !r.fils.iter().any(|g| g.nom == "Group" && g.dit("UUID") == CORBEILLE_ID) {
        let Some(g) = r.fils.iter_mut().find(|g| g.nom == "Group" && g.dit("UUID") == ici) else { return };
        g.pose("UUID", CORBEILLE_ID);
    }
    let m = a.fils("Meta");
    m.pose("RecycleBinEnabled", "True");
    m.pose("RecycleBinUUID", CORBEILLE_ID);
}

/// Remplace les fiches par celles de cet arbre. Celles qui y manquent vont dans la corbeille.
pub fn reprend_racine(a: &mut Noeud, mut neuf: Noeud, perdues: &[String]) -> Resultat<()> {
    let mut sauvees: Vec<Noeud> = Vec::new();
    for id in perdues {
        sauvees.extend(prend(racine(a), id).map(|x| x.0));
    }
    if a_des_pieces(&neuf) {
        return Err("des fichiers ont été joints sur l'autre PC. Ouvre ton trousseau avec KeePassXC pour les reprendre".into());
    }
    if let Some(i) = neuf.a("Meta").and_then(|m| m.a("CustomIcons")).cloned() {
        *a.fils("Meta").fils("CustomIcons") = i;
    }
    *a.fils("Root") = std::mem::take(neuf.fils("Root"));
    for e in sauvees {
        let id = e.dit("UUID").to_owned();
        while prend(racine(a), &id).is_some() {}
        a.fils("Root").fils("DeletedObjects").fils.retain(|o| o.dit("UUID") != id);
        racine(a).fils.push(e);
        jette(a, &id)?;
    }
    Ok(())
}

/// Les fiches d'un autre fichier KeePass.
pub fn lit_autre(p: &Path, mot: &str) -> Resultat<Option<Vec<Fiche>>> {
    Ok(lit_fichier(p, mot)?.map(|a| fiches(&a).into_iter().filter(|f| !f.jete).map(|f| Fiche { id: String::new(), ..f }).collect()))
}

#[cfg(test)]
mod essais {
    use super::*;
    use std::sync::Mutex;

    /// Ces essais changent HOME : un à la fois.
    static SEUL: Mutex<()> = Mutex::new(());

    fn maison_neuve(nom: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("trousseau-{nom}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        // SAFETY : un seul essai à la fois touche à l'environnement.
        unsafe {
            std::env::set_var("HOME", &d);
            for v in ["XDG_CONFIG_HOME", "XDG_DATA_HOME"] {
                std::env::remove_var(v);
            }
        }
        d
    }

    fn compte(titre: &str, mot: &str) -> Fiche {
        Fiche { titre: titre.into(), nom: "moi".into(), mot: mot.into(), adresse: format!("https://{titre}.fr/"), ..Fiche::default() }
    }

    #[test]
    fn vie_d_un_trousseau() {
        let _s = SEUL.lock().unwrap_or_else(|e| e.into_inner());
        let d = maison_neuve("vie");
        let mut c = cree().unwrap();
        assert!(cree().is_err());
        let ou = chemin();
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&ou).unwrap().permissions().mode() & 0o777, 0o600);

        assert_eq!(fs::read(&ou).unwrap()[10], 4, "version du format");
        assert_eq!(lit_date("2026-12-26T20:35:14Z"), 1_798_317_314);
        assert_eq!(lit_date(&date(1_798_317_314)), 1_798_317_314);

        let bizarre = " é<&>\"'\\ ]]>\u{1F511} ";
        let mut f = compte("jeu", bizarre);
        f.note = "deux\nlignes\r\nfin".into();
        f.autres.push(Autre { nom: "Code PIN".into(), valeur: "1234".into(), cache: true });
        let id = c.change(|a| garde(a, &f)).unwrap();
        // Change le mot de passe : l'ancien reste dans l'historique.
        let mut f = c.fiches[0].clone();
        assert_eq!(&*f.mot, bizarre);
        f.mot = "nouveau".into();
        f.favori = true;
        f.genre = Genre::Wifi;
        c.change(|a| garde(a, &f)).unwrap();
        let mut r = Coffre::ouvre(&c.cle).unwrap().unwrap();
        assert_eq!(r.fiches, c.fiches);
        let f = &r.fiches[0];
        assert_eq!((f.id.as_str(), f.genre, &*f.mot, f.favori, f.anciens.len(), f.autre("Code PIN")), (id.as_str(), Genre::Wifi, "nouveau", true, 1, "1234"));
        assert_eq!(&*f.anciens[0].1, bizarre);

        // Un fichier joint avec KeePassXC n'est jamais perdu : on refuse de réécrire.
        fs::write(d.join("p.txt"), "pièce").unwrap();
        let o = texte(&ou).unwrap();
        assert!(commande(&["attachment-import", "-q", o, "Wi-Fi/jeu", "p.txt", d.join("p.txt").to_str().unwrap()], &[&c.cle], None).unwrap().bon);
        assert!(r.change(|a| garde(a, &compte("banque", "x"))).unwrap_err().contains("joints"));
        assert_eq!(r.fiches[0].pieces, ["p.txt"]);
        assert!(commande(&["attachment-rm", "-q", o, "Wi-Fi/jeu", "p.txt"], &[&c.cle], None).unwrap().bon);
        let mut r = Coffre::ouvre(&c.cle).unwrap().unwrap();
        // L'historique la porte encore ; on repart d'un trousseau sans elle.
        if a_des_pieces(&r.arbre) {
            fs::copy(coulisses().join("avant.kdbx"), &ou).unwrap();
            r = Coffre::ouvre(&c.cle).unwrap().unwrap();
        }
        // `c` a lu avant : il repart de ce qui est sur le disque.
        r.change(|a| garde(a, &compte("banque", "x"))).unwrap();
        c.change(|a| garde(a, &compte("quatre", "x"))).unwrap();
        assert!(c.fiches.iter().any(|f| f.titre == "banque"));
        let mut r = c;
        let id = r.fiches.iter().find(|f| f.titre == "jeu").unwrap().id.clone();

        // Corbeille, reprise, effacement.
        r.change(|a| jette(a, &id)).unwrap();
        assert!(r.fiches.iter().find(|f| f.id == id).unwrap().jete);
        r.change(|a| reprend(a, &id)).unwrap();
        let f = r.fiches.iter().find(|f| f.id == id).unwrap();
        assert!(!f.jete);
        r.change(|a| jette(a, &id)).unwrap();
        r.change(vide_corbeille).unwrap();
        assert_eq!(r.fiches.len(), 2);

        // Import : rien en double, un mot de passe différent n'est jamais perdu.
        let v = [compte("banque", "x"), compte("banque", "y"), compte("autre", "z"), compte("autre", "z")];
        assert_eq!(r.importe(&v).unwrap(), (2, 0));
        assert_eq!(r.importe(&v).unwrap(), (0, 0));

        // Le fichier ne montre rien, et un mauvais code n'ouvre pas.
        let brut = fs::read(&ou).unwrap();
        assert!(!brut.windows(6).any(|w| w == b"banque"));
        assert!(Coffre::ouvre("0000-0000-0000-0000-0000-0000-0000-0000").unwrap().is_none());
        pose_lien(&mut r.arbre, "Firefox", "abc");
        assert_eq!(lien(&r.arbre, "Firefox").as_deref(), Some("abc"));
        fs::remove_file(&ou).unwrap();
        assert!(perdu());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn serrures() {
        let _s = SEUL.lock().unwrap_or_else(|e| e.into_inner());
        let d = maison_neuve("serrure");
        let cle = "AAAA-BBBB-CCCC-DDDD-0000-1111-2222-3333";
        pose_serrure("mot é de session", None, cle).unwrap();
        assert_eq!(&*essaie_serrure("mot é de session").unwrap().unwrap(), cle);
        // Là où PAM sait répondre, ce mot n'est pas celui de la session : il ne suffit plus.
        match crate::pam::est_celui_de_la_session("mot é de session") {
            Some(false) => assert_eq!(ouvre_serrure("mot é de session"), Err(Refus::Ancien)),
            _ => assert_eq!(&*ouvre_serrure("mot é de session").unwrap(), cle),
        }
        assert_eq!(ouvre_serrure("faux"), Err(Refus::Mot));
        assert_eq!(ouvre_serrure("modele"), Err(Refus::Mot));
        // Avec une clé USB : le bon mot de passe ne suffit plus.
        let usb = d.join("cle");
        fs::write(&usb, "contenu au hasard").unwrap();
        pose_serrure("mot", Some(&usb), cle).unwrap();
        // Le registre des clés est écrit par la préparation ; ici, une clé connue qui n'est pas branchée.
        fs::write(coulisses().join("cle-usb"), r#"[{"uuid":"absente","nom":"X","copie":false,"sur_cle":"","du_pc":""}]"#).unwrap();
        assert!(cle::demandee());
        assert_eq!(lit_serrure(&serrure(), "mot", None).unwrap(), None);
        assert_eq!(&*lit_serrure(&serrure(), "mot", Some(&usb)).unwrap().unwrap(), cle);
        assert_eq!(ouvre_serrure("mot"), Err(Refus::Usb));
        pose_serrure("mot2", None, cle).unwrap();
        assert!(!cle::demandee());
        assert_eq!(&*essaie_serrure("mot2").unwrap().unwrap(), cle);
        fs::remove_dir_all(d).unwrap();
    }
}
