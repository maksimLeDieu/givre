//! La clé USB. Elle sert deux fois.
//!
//! Sur Givre, un fichier au hasard posé dessus (`Trousseau/Givre.cle`) est demandé en plus du mot de passe.
//! Ailleurs, elle porte une copie du trousseau, chiffrée avec un mot de passe (Argon2id, 256 Mo), et de quoi
//! l'ouvrir sous Windows sans rien installer : le programme officiel KeePassXC, vérifié par son empreinte.
//!
//! Givre ne lance jamais rien de ce qui est sur la clé : un autre PC a pu y toucher.

use crate::arbre::Noeud;
use crate::coffre::{self, Coffre, Fiche};
use crate::moteur::*;
use crate::navigateur;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

/// Un trousseau vide : Argon2id, 256 Mo, 12 passages. Fait par modele-cle.py ; son mot de passe est « modele ».
const MODELE: &[u8] = include_bytes!("modele-cle.kdbx");
const DOSSIER: &str = "Trousseau";
const FICHIER: &str = "Givre.cle";
const COPIE: &str = "Trousseau.kdbx";
/// La fiche qui garde le mot de passe de la copie, quand ce n'est pas celui de la session.
pub const FICHE: &str = "Ma clé USB, sur un autre PC";
/// En dessous (en bits), quelqu'un qui trouve la clé pourrait finir par deviner le mot de passe.
pub const FORCE: f64 = 50.;

const VERSION: &str = "2.8.0";
const ADRESSE: &str = "https://github.com/keepassxreboot/keepassxc/releases/download/2.8.0/KeePassXC-2.8.0-x64.zip";
const SOMME: &str = "48ff4f088e9ce70e241da1270e5081528dba77c38b17dae4aa6690ffc50fc828";

// ---------------------------------------------------------------- les clés connues

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Connue {
    pub uuid: String,
    pub nom: String,
    /// Une copie du trousseau est dessus.
    pub copie: bool,
    /// Les empreintes des deux fichiers la dernière fois qu'ils étaient pareils.
    sur_cle: String,
    du_pc: String,
}

fn registre() -> PathBuf {
    coffre::coulisses().join("cle-usb")
}

pub fn demandee() -> bool {
    registre().exists()
}

pub fn connues() -> Vec<Connue> {
    fs::read(registre()).ok().and_then(|o| serde_json::from_slice(&o).ok()).unwrap_or_default()
}

fn retient(v: &[Connue]) -> Resultat<()> {
    let e = |e: &dyn std::fmt::Display| dit("Je n'ai pas pu retenir ta clé USB", e);
    let b = registre().with_extension("nouvelle");
    let t = serde_json::to_vec_pretty(v).map_err(|x| e(&x))?;
    neuf(&b, &t).and_then(|()| remplace(&b, &registre())).map_err(|x| e(&x))
}

fn note(c: &Connue) -> Resultat<()> {
    let mut v = connues();
    v.retain(|x| x.uuid != c.uuid);
    v.push(c.clone());
    retient(&v)
}

pub fn oublie() {
    let _ = fs::remove_file(registre());
}

/// Préparer une clé, l'oublier et la mettre à jour écrivent le même registre, les mêmes brouillons et la même clé : jamais
/// deux à la fois. Le système nous appelle dès qu'une clé est préparée, pendant que sa copie se fait encore.
pub fn un_seul() -> MutexGuard<'static, ()> {
    static UN_SEUL: Mutex<()> = Mutex::new(());
    UN_SEUL.lock().unwrap_or_else(|e| e.into_inner())
}

// ---------------------------------------------------------------- ce qui est branché

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Support {
    /// Comme `/dev/sdb1`.
    pub chemin: String,
    pub noyau: String,
    pub uuid: String,
    pub nom: String,
    pub taille: String,
    pub format: String,
    ou: Option<PathBuf>,
}

impl Support {
    /// Windows sait lire ce format.
    pub fn pour_windows(&self) -> bool {
        ["vfat", "exfat", "ntfs"].contains(&self.format.as_str())
    }
}

/// Avec NAME, lsblk range les partitions sous leur disque. Sans lui, tout est à plat, et rien ne dit plus qu'une partition est sur une clé USB.
const COLONNES: &str = "NAME,PATH,KNAME,UUID,LABEL,SIZE,FSTYPE,MOUNTPOINTS,TRAN";

/// La partition qui démarre Givre, sur une clé faite avec son image. Cette clé est prise : on ne la propose pas.
const DEMARRAGE: &str = "ARCHISO_EFI";

/// Tout ce qui est branché en USB et porte des fichiers, ouvert ou non.
pub fn supports() -> Vec<Support> {
    let mut l = tout();
    l.retain(|s| s.nom != DEMARRAGE);
    l
}

pub fn demarre_givre() -> bool {
    tout().iter().any(|s| s.nom == DEMARRAGE)
}

fn tout() -> Vec<Support> {
    let s = Command::new("lsblk").args(["-J", "-o", COLONNES]).stderr(Stdio::null()).output();
    s.ok().and_then(|s| serde_json::from_slice(&s.stdout).ok()).map(|v: Value| lit_supports(&v)).unwrap_or_default()
}

fn lit_supports(v: &Value) -> Vec<Support> {
    fn va(d: &Value, usb: bool, l: &mut Vec<Support>) {
        let t = |k: &str| d[k].as_str().unwrap_or_default().to_owned();
        let usb = usb || t("tran") == "usb";
        let (uuid, format) = (t("uuid"), t("fstype"));
        if usb && !uuid.is_empty() && ["vfat", "exfat", "ntfs", "ext4", "ext3", "ext2", "btrfs", "xfs", "f2fs"].contains(&format.as_str()) {
            let nom = Some(t("label")).filter(|n| !n.is_empty()).unwrap_or_else(|| "Clé USB".into());
            let ou = d["mountpoints"].as_array().and_then(|m| m.iter().find_map(Value::as_str)).map(PathBuf::from);
            l.push(Support { chemin: t("path"), noyau: t("kname"), uuid, nom, taille: t("size"), format, ou });
        }
        for e in d["children"].as_array().into_iter().flatten() {
            va(e, usb, l);
        }
    }
    let mut l = vec![];
    for d in v["blockdevices"].as_array().into_iter().flatten() {
        va(d, false, &mut l);
    }
    l
}

pub fn connue_branchee() -> bool {
    let c = connues();
    supports().iter().any(|s| c.iter().any(|c| c.uuid == s.uuid))
}

/// Vient d'être branchée (`sdb1`) : est-ce une de nos clés ?
pub fn est_a_nous(noyau: &str) -> bool {
    let c = connues();
    supports().iter().any(|s| s.noyau == noyau && c.iter().any(|c| c.uuid == s.uuid))
}

/// Une clé ouverte. Si c'est nous qui l'avons ouverte, elle est refermée ensuite : on peut la retirer sans rien abîmer.
pub struct Ouverte {
    pub ou: PathBuf,
    a_nous: Option<String>,
}

impl Drop for Ouverte {
    fn drop(&mut self) {
        if let Some(c) = &self.a_nous {
            let _ = Command::new("udisksctl").args(["unmount", "--no-user-interaction", "-b", c]).stdout(Stdio::null()).stderr(Stdio::null()).status();
        }
    }
}

pub fn ouvre(s: &Support) -> Resultat<Ouverte> {
    let o = ouvre_telle_quelle(s)?;
    if mene_ailleurs(&o.ou) {
        return Err("Un dossier de ta clé USB mène ailleurs que sur elle : un autre PC a pu y toucher. Je ne m'en sers pas.".into());
    }
    Ok(o)
}

/// Un lien posé par un autre PC ferait lire ou écrire ailleurs que sur la clé.
fn mene_ailleurs(ou: &Path) -> bool {
    let d = ou.join(DOSSIER);
    [d.clone(), d.join(FICHIER), d.join(COPIE), d.join("Programme")].iter().any(|p| fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink()))
}

fn ouvre_telle_quelle(s: &Support) -> Resultat<Ouverte> {
    let deja = |u: &str| supports().into_iter().find(|x| x.uuid == u).and_then(|x| x.ou);
    if let Some(ou) = s.ou.clone().filter(|o| o.is_dir()).or_else(|| deja(&s.uuid)) {
        return Ok(Ouverte { ou, a_nous: None });
    }
    let r = Command::new("udisksctl").args(["mount", "--no-user-interaction", "-b", &s.chemin]).env("LC_ALL", "C").output().map_err(|e| dit("Je n'ai pas pu ouvrir ta clé USB", e))?;
    let ou = deja(&s.uuid).ok_or_else(|| dit("Je n'ai pas pu ouvrir ta clé USB", String::from_utf8_lossy(&r.stderr).trim()))?;
    // Le bureau a pu l'ouvrir juste avant nous : elle reste alors ouverte.
    Ok(Ouverte { ou, a_nous: r.status.success().then(|| s.chemin.clone()) })
}

/// Nos clés branchées, ouvertes.
pub fn branchees() -> Vec<Ouverte> {
    let c = connues();
    supports().iter().filter(|s| c.iter().any(|c| c.uuid == s.uuid)).filter_map(|s| ouvre(s).ok()).filter(|o| o.fichier().is_file()).collect()
}

impl Ouverte {
    pub fn fichier(&self) -> PathBuf {
        self.ou.join(DOSSIER).join(FICHIER)
    }
    fn copie(&self) -> PathBuf {
        self.ou.join(DOSSIER).join(COPIE)
    }
}

// ---------------------------------------------------------------- préparer une clé

/// Rend une clé capable d'ouvrir le trousseau. `partout` : elle marchera aussi sur un autre PC.
pub fn prepare(s: &Support, mot: &str, cle: &str, partout: bool) -> Resultat<String> {
    let _seul = un_seul();
    let o = ouvre(s)?;
    let d = o.ou.join(DOSSIER);
    let e = |e: std::io::Error| dit("Je n'ai pas pu écrire sur cette clé USB", e);
    fs::create_dir_all(&d).map_err(e)?;
    let deja = connues();
    if !deja.iter().any(|c| c.uuid == s.uuid) || !o.fichier().is_file() {
        // Une clé de rechange porte le même fichier que la première : il faut donc que la première soit là.
        let contenu = if deja.is_empty() {
            Secret(hasard::<64>()?.iter().map(|b| format!("{b:02x}")).collect())
        } else {
            let autre = branchees().into_iter().find(|b| b.ou != o.ou).ok_or("Branche aussi la clé que tu as déjà : je la recopie sur la nouvelle. Si tu l'as perdue, choisis d'abord « Ne plus demander ».")?;
            Secret(fs::read_to_string(autre.fichier()).map_err(e)?)
        };
        neuf(&o.fichier(), contenu.as_bytes()).map_err(e)?;
    }
    coffre::pose_serrure(mot, Some(&o.fichier()), cle)?;
    let mut c = Connue { uuid: s.uuid.clone(), nom: s.nom.clone(), copie: partout, ..Connue::default() };
    note(&c)?;
    // La première fois, le système n'avait encore rien à surveiller : dès maintenant, la retirer verrouille.
    let _ = Command::new("systemctl").args(["--user", "--quiet", "--no-block", "start"]).arg(format!("givre-trousseau-cle@{}.service", s.noyau)).stderr(Stdio::null()).status();
    let bien = "Ta clé est prête. Branche-la, et ton trousseau apparaît.".to_owned();
    if !partout {
        return Ok(bien);
    }
    let suite = met_la_copie(&o, &mut c, mot).and_then(|()| if s.pour_windows() { programme(&o.ou) } else { Err("cette clé a un format que Windows ne lit pas".into()) });
    lis_moi(&o.ou, s.pour_windows() && suite.is_ok()).map_err(e)?;
    ferme_bien(&o.ou);
    match suite {
        Ok(()) => Ok(format!("{bien} Sur un PC Windows, ouvre-la et double-clique sur « Ouvrir mon trousseau ».")),
        // Le plus important est fait : le reste se rattrape avec « Préparer ».
        Err(e) => Err(format!("Ta clé marche avec Givre, mais pas encore sur un autre PC : {e}")),
    }
}

fn ferme_bien(ou: &Path) {
    if let Ok(f) = File::open(ou) {
        // SAFETY : un appel sans pointeur, sur un descripteur ouvert.
        unsafe { libc::syncfs(f.as_raw_fd()) };
    }
}

fn lis_moi(ou: &Path, windows: bool) -> std::io::Result<()> {
    let w = if windows {
        "SUR UN PC WINDOWS\nDouble-clique sur « Ouvrir mon trousseau », puis tape ton mot de passe.\nRien ne s'installe sur ce PC. Quand tu as fini, ferme la fenêtre et retire la clé.\n\n"
    } else {
        ""
    };
    let t = format!(
        "MA CLÉ DE TROUSSEAU\n\n{w}SUR GIVRE\nBranche la clé : ton trousseau apparaît.\n\nSUR UN MAC OU UN AUTRE LINUX\nInstalle KeePassXC (keepassxc.org), puis ouvre Trousseau/Trousseau.kdbx.\n\nBON À SAVOIR\nNe tape ton mot de passe que sur un PC en qui tu as confiance : un PC infecté peut lire ce que tu tapes.\nSi tu perds cette clé, ton trousseau reste sur ton PC, et ton code de secours l'ouvre.\n"
    );
    // Le Bloc-notes des vieux Windows veut cette marque et ces fins de ligne.
    neuf(&ou.join("Lis-moi.txt"), format!("\u{feff}{}", t.replace('\n', "\r\n")).as_bytes())
}

/// KeePassXC pour Windows, dans sa version qui ne s'installe pas.
fn programme(ou: &Path) -> Resultat<()> {
    let p = ou.join(DOSSIER).join("Programme");
    let marque = p.join("version.txt");
    if fs::read_to_string(&marque).is_ok_and(|v| v == VERSION) && p.join("msvcp140.dll").is_file() {
        return lanceur(ou);
    }
    let cache = dossier("XDG_CACHE_HOME", ".cache").join("givre");
    dossier_prive(&cache)?;
    let z = Brouillon(cache.join("trousseau-windows.zip"));
    let f = texte(&z.0)?;
    let s = Command::new("curl").args(["-fsSL", "--proto", "=https", "--retry", "2", "--connect-timeout", "20", "-o", f, ADRESSE]).stderr(Stdio::null()).status();
    if !s.is_ok_and(|s| s.success()) {
        return Err("le programme pour Windows (70 Mo) ne s'est pas téléchargé. Vérifie Internet, puis réessaie.".into());
    }
    let o = fs::read(&z.0).map_err(|e| e.to_string())?;
    if empreinte(&o) != SOMME {
        return Err("le programme téléchargé n'est pas celui attendu. Je ne l'ai pas mis sur ta clé.".into());
    }
    drop(o);
    let b = ou.join(DOSSIER).join("Programme.nouveau");
    let _ = fs::remove_dir_all(&b);
    fs::create_dir_all(b.join("config")).map_err(|e| dit("la clé ne se laisse pas écrire", e))?;
    let plein = |e: String| format!("il faut 120 Mo libres sur la clé ({e})");
    // Sans la documentation, ni les bibliothèques 3D dont il ne se sert pas.
    let sans = ["*/share/docs", "*/vc_redist.x64.exe", "*/opengl32sw.dll", "*/dxcompiler.dll", "*/d3dcompiler_47.dll", "*/dxil.dll"];
    let mut a = vec!["-xmf", f, "--no-same-owner", "--no-same-permissions", "--strip-components", "1", "-C", texte(&b)?];
    sans.iter().for_each(|s| a.extend(["--exclude", s]));
    bsdtar(&a).map_err(plein)?;
    // Les bibliothèques de Microsoft sont dans son installateur : posées à côté du programme, il n'y a rien à installer.
    let r = bsdtar(&["-xOf", f, "*/vc_redist.x64.exe"])?;
    let c = Brouillon(cache.join("trousseau-vc.cab"));
    neuf(&c.0, archive(&r).ok_or("l'installateur de Microsoft a changé")?).map_err(|e| e.to_string())?;
    let c2 = Brouillon(cache.join("trousseau-vc2.cab"));
    neuf(&c2.0, &bsdtar(&["-xOf", texte(&c.0)?, "a4"])?).map_err(|e| e.to_string())?;
    for d in ["msvcp140", "msvcp140_1", "msvcp140_2", "vcruntime140", "vcruntime140_1"] {
        let o = bsdtar(&["-xOf", texte(&c2.0)?, &format!("{d}.dll_amd64")])?;
        neuf(&b.join(format!("{d}.dll")), &o).map_err(|e| plein(e.to_string()))?;
    }
    let ini = "[General]\r\nUpdateCheckMessageShown=true\r\nOpenPreviousDatabasesOnStartup=false\r\nRememberLastDatabases=false\r\n\r\n[GUI]\r\nCheckForUpdates=false\r\n\r\n[Security]\r\nLockDatabaseIdle=true\r\nLockDatabaseIdleSeconds=300\r\n";
    neuf(&b.join("config/keepassxc.ini"), ini.as_bytes()).and_then(|()| neuf(&b.join("version.txt"), VERSION.as_bytes())).map_err(|e| plein(e.to_string()))?;
    let _ = fs::remove_dir_all(&p);
    fs::rename(&b, &p).map_err(|e| dit("la clé ne se laisse pas écrire", e))?;
    lanceur(ou)
}

fn lanceur(ou: &Path) -> Resultat<()> {
    let t = "@echo off\r\nstart \"\" \"%~dp0Trousseau\\Programme\\KeePassXC.exe\" \"%~dp0Trousseau\\Trousseau.kdbx\"\r\n";
    neuf(&ou.join("Ouvrir mon trousseau.cmd"), t.as_bytes()).map_err(|e| dit("la clé ne se laisse pas écrire", e))
}

fn bsdtar(a: &[&str]) -> Resultat<Vec<u8>> {
    let s = Command::new("bsdtar").args(a).env("LC_ALL", "C.UTF-8").output().map_err(|e| e.to_string())?;
    if s.status.success() { Ok(s.stdout) } else { Err(String::from_utf8_lossy(&s.stderr).lines().next().unwrap_or("bsdtar").to_owned()) }
}

/// La plus grosse archive CAB collée dans ce programme.
fn archive(o: &[u8]) -> Option<&[u8]> {
    o.windows(8)
        .enumerate()
        .filter(|(_, m)| m == b"MSCF\0\0\0\0")
        .filter_map(|(i, _)| {
            let n = u32::from_le_bytes(o.get(i + 8..i + 12)?.try_into().ok()?) as usize;
            o.get(i..i.checked_add(n)?)
        })
        .max_by_key(|c| c.len())
}

// ---------------------------------------------------------------- la copie

fn empreinte(o: &[u8]) -> String {
    Sha256::digest(o).iter().map(|b| format!("{b:02x}")).collect()
}

/// Le mot de passe de la copie : celui de la fiche faite pour ça, sinon celui de la session.
fn mot_de_la_copie(fiches: &[Fiche], mot: &str) -> Resultat<Secret> {
    if let Some(f) = fiches.iter().find(|f| !f.jete && f.titre == FICHE && !f.mot.is_empty()) {
        return Ok(f.mot.clone());
    }
    if force(mot) < FORCE {
        return Err("le mot de passe de ta session est trop simple pour la protéger si tu la perds. Dans Réglages, choisis « Préparer » : je te propose une phrase.".into());
    }
    Ok(mot.into())
}

/// Écrit la copie dans la mémoire du PC, la relit, puis la pose sur la clé d'un coup.
fn met_la_copie(o: &Ouverte, c: &mut Connue, mot: &str) -> Resultat<()> {
    let (cle, fiches, octets) = {
        let mut g = navigateur::coffre();
        let k = g.as_mut().ok_or("ton trousseau s'est verrouillé entre-temps")?;
        k.pour_la_cle()?;
        (k.cle.clone(), k.fiches.clone(), fs::read(k.fichier()).map_err(|e| e.to_string())?)
    };
    let pour = mot_de_la_copie(&fiches, mot)?;
    let d = session()?;
    let (b, pc) = (Brouillon(d.join("copie.kdbx")), Brouillon(d.join("pc.kdbx")));
    neuf(&b.0, MODELE).and_then(|()| neuf(&pc.0, &octets)).map_err(|e| e.to_string())?;
    let f = texte(&b.0)?;
    let s = commande(&["merge", "-q", f, texte(&pc.0)?], &["modele", &cle], None)?;
    if !s.bon {
        return Err(dit("la copie ne s'est pas faite", s.erreur));
    }
    let s = commande(&["db-edit", "-q", "-p", f], &["modele", &pour, &pour], None)?;
    if !s.bon {
        return Err(dit("la copie ne s'est pas fermée", s.erreur));
    }
    let relu = coffre::fiches_de(&b.0, &pour)?.ok_or("la copie ne s'est pas relue")?;
    if !memes(&relu, &fiches) {
        return Err("la copie ne s'est pas relue comme prévu, je ne l'ai pas mise sur la clé".into());
    }
    let n = fs::read(&b.0).map_err(|e| e.to_string())?;
    let t = o.copie().with_extension("nouveau");
    let e = |e: std::io::Error| dit("la clé ne se laisse pas écrire", e);
    neuf(&t, &n).map_err(e)?;
    fs::rename(&t, o.copie()).map_err(e)?;
    ferme_bien(&o.ou);
    c.sur_cle = empreinte(&n);
    c.du_pc = empreinte(&octets);
    note(c)
}

fn memes(a: &[Fiche], b: &[Fiche]) -> bool {
    let v = |v: &[Fiche]| {
        let mut v: Vec<_> = v.iter().map(|f| (f.id.clone(), f.titre.clone(), f.nom.clone(), f.mot.clone(), f.adresse.clone(), f.note.clone(), f.otp.clone(), f.jete)).collect();
        v.sort();
        v
    };
    v(a) == v(b)
}

#[derive(Clone, Debug, Default)]
pub struct Bilan {
    /// Des fiches changées sur un autre PC sont arrivées ici.
    pub venues: bool,
    pub ecrite: bool,
    pub souci: Option<String>,
}

/// Met le PC et les clés branchées au même point, dans les deux sens.
pub fn synchronise(mot: &str, ancien: Option<&str>) -> Bilan {
    let _seul = un_seul();
    let mut b = Bilan::default();
    let l = supports();
    for mut c in connues().into_iter().filter(|c| c.copie) {
        let Some(s) = l.iter().find(|s| s.uuid == c.uuid) else { continue };
        if let Err(e) = une(s, &mut c, mot, ancien, &mut b) {
            b.souci = Some(format!("Ta clé USB n'est pas à jour : {e}"));
        }
    }
    b
}

fn une(s: &Support, c: &mut Connue, mot: &str, ancien: Option<&str>, b: &mut Bilan) -> Resultat<()> {
    let o = ouvre(s)?;
    let la = fs::read(o.copie()).ok();
    let sur = la.as_deref().map(empreinte);
    // Sans mot de passe assez solide pour en refaire une, la copie d'avant reste telle quelle.
    let fiches = navigateur::coffre().as_ref().map(|k| k.fiches.clone()).ok_or("ton trousseau s'est verrouillé entre-temps")?;
    mot_de_la_copie(&fiches, mot)?;
    if let Some(la) = la.filter(|_| sur.as_ref() != Some(&c.sur_cle)) {
        match rapporte(&la, mot, ancien)? {
            Some(venues) => b.venues |= venues,
            // Personne ici n'a son mot de passe : elle est gardée à côté, jamais effacée.
            None => {
                let n = (1..).map(|n| o.ou.join(DOSSIER).join(format!("Trousseau d'avant {n}.kdbx"))).find(|p| !p.exists()).unwrap_or_default();
                neuf(&n, &la).map_err(|e| dit("la clé ne se laisse pas écrire", e))?;
                b.souci = Some("La copie sur ta clé avait un autre mot de passe. Je l'ai gardée à côté, et j'en ai fait une neuve.".into());
            }
        }
    }
    let ici = navigateur::coffre().as_ref().and_then(|k| fs::read(k.fichier()).ok()).map(|o| empreinte(&o)).ok_or("ton trousseau s'est verrouillé entre-temps")?;
    if ici != c.du_pc || sur.as_ref() != Some(&c.sur_cle) {
        met_la_copie(&o, c, mot)?;
        b.ecrite = true;
    }
    Ok(())
}

/// Ramène dans le trousseau ce qui a été changé sur la clé. Rien : le mot de passe ne va pas.
fn rapporte(copie: &[u8], mot: &str, ancien: Option<&str>) -> Resultat<Option<bool>> {
    let mut g = navigateur::coffre();
    let k = g.as_mut().ok_or("ton trousseau s'est verrouillé entre-temps")?;
    let d = session()?;
    let (b, x) = (Brouillon(d.join("fusion.kdbx")), Brouillon(d.join("de-la-cle.kdbx")));
    neuf(&x.0, copie).map_err(|e| e.to_string())?;
    let mut pour = None;
    for m in k.fiches.iter().filter(|f| f.titre == FICHE).flat_map(|f| std::iter::once(&f.mot).chain(f.anciens.iter().map(|a| &a.1))).map(|m| &**m).chain([mot]).chain(ancien) {
        if m.is_empty() {
            continue;
        }
        if let Some(a) = coffre::arbre_de(&x.0, m)? {
            pour = Some((Secret::from(m), coffre::effacees(&a)));
            break;
        }
    }
    let Some((pour, effacees)) = pour else { return Ok(None) };
    neuf(&b.0, &fs::read(k.fichier()).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let s = commande(&["merge", "-q", texte(&b.0)?, texte(&x.0)?], &[&k.cle, &pour], None)?;
    if !s.bon {
        return Err(dit("ce qui a changé sur la clé n'a pas pu revenir ici", s.erreur));
    }
    let fondu = coffre::arbre_de(&b.0, &k.cle)?.ok_or("la fusion ne s'est pas relue")?;
    absorbe(k, fondu, &effacees).map(Some)
}

/// Prend les fiches fondues. Ce qu'un autre PC a effacé pour de bon va dans la corbeille : il ne peut rien détruire ici.
fn absorbe(k: &mut Coffre, fondu: Noeud, effacees: &[String]) -> Resultat<bool> {
    let nouvelles = coffre::fiches(&fondu);
    let perdues: Vec<String> = k.fiches.iter().filter(|f| !nouvelles.iter().any(|n| n.id == f.id) || !f.jete && effacees.contains(&f.id)).map(|f| f.id.clone()).collect();
    if perdues.is_empty() && memes(&nouvelles, &k.fiches) {
        return Ok(false);
    }
    k.change(|a| coffre::reprend_racine(a, fondu, &perdues))?;
    Ok(true)
}

/// Le temps que plusieurs changements d'affilée n'en fassent qu'un.
pub const ATTEND: Duration = Duration::from_millis(1200);

#[cfg(test)]
mod essais {
    use super::*;

    /// Avec une vraie clé, dans une machine d'essai : `ESSAI_CLE=sdb1 … vraie_cle --ignored`.
    #[test]
    #[ignore = "demande une vraie clé USB"]
    fn vraie_cle() {
        let noyau = std::env::var("ESSAI_CLE").unwrap();
        let s = supports().into_iter().find(|s| s.noyau == noyau).expect("clé vue");
        assert!(s.ou.is_none() && s.pour_windows());
        let mot = "un long mot de passe d'essai 42 !";
        println!("prépare : {:?}", prepare(&s, mot, "AAAA-BBBB-CCCC-DDDD-0000-1111-2222-3333", false));
        assert!(est_a_nous(&noyau) && connue_branchee());
        assert!(supports().iter().all(|x| x.noyau != noyau || x.ou.is_none()), "refermée");
        let o = ouvre(&s).unwrap();
        println!("programme : {:?}", programme(&o.ou));
        lis_moi(&o.ou, true).unwrap();
        ferme_bien(&o.ou);
        drop(o);
        assert!(coffre::essaie_serrure(mot).unwrap().is_some());
        assert!(coffre::essaie_serrure("autre").unwrap().is_none());
    }

    #[test]
    fn lit_lsblk() {
        let v: Value = serde_json::from_str(
            r#"{"blockdevices":[
            {"path":"/dev/nvme0n1","kname":"nvme0n1","uuid":null,"label":null,"size":"1T","fstype":null,"mountpoints":[null],"tran":"nvme","children":[
              {"path":"/dev/nvme0n1p2","kname":"nvme0n1p2","uuid":"aa","label":"systeme","size":"1T","fstype":"btrfs","mountpoints":["/"],"tran":"nvme"}]},
            {"path":"/dev/sdb","kname":"sdb","uuid":null,"label":null,"size":"8G","fstype":null,"mountpoints":[null],"tran":"usb","children":[
              {"path":"/dev/sdb1","kname":"sdb1","uuid":"1234-ABCD","label":null,"size":"8G","fstype":"exfat","mountpoints":[null],"tran":null}]},
            {"path":"/dev/sdc","kname":"sdc","uuid":"X","label":"Photos","size":"4G","fstype":"vfat","mountpoints":["/run/media/a/Photos"],"tran":"usb"}]}"#,
        )
        .unwrap();
        let l = lit_supports(&v);
        assert_eq!(l.iter().map(|s| (s.noyau.as_str(), s.nom.as_str(), s.ou.is_some())).collect::<Vec<_>>(), [("sdb1", "Clé USB", false), ("sdc", "Photos", true)]);
        assert!(l[0].pour_windows());
    }

    #[test]
    fn cle_qui_demarre_givre() {
        let v: Value = serde_json::from_str(
            r#"{"blockdevices":[{"path":"/dev/sdb","kname":"sdb","uuid":"2026-12-27-13-34-00-00","label":"GIVRE","size":"14.8G","fstype":"iso9660","mountpoints":[null],"tran":"usb","children":[
              {"path":"/dev/sdb1","kname":"sdb1","uuid":"2026-12-27-13-34-00-00","label":"GIVRE","size":"4G","fstype":"iso9660","mountpoints":[null],"tran":null},
              {"path":"/dev/sdb2","kname":"sdb2","uuid":"69CF-2D1A","label":"ARCHISO_EFI","size":"76M","fstype":"vfat","mountpoints":[null],"tran":null}]}]}"#,
        )
        .unwrap();
        assert_eq!(lit_supports(&v).iter().map(|s| s.nom.as_str()).collect::<Vec<_>>(), [DEMARRAGE]);
    }

    /// Une vraie clé a une partition : lsblk doit la mettre sous son disque, sinon elle passe pour un disque du PC.
    #[test]
    fn partitions_sous_leur_disque() {
        assert!(COLONNES.split(',').any(|c| c == "NAME"));
        let s = Command::new("lsblk").args(["-J", "-o", COLONNES]).output().unwrap();
        let v: Value = serde_json::from_slice(&s.stdout).unwrap();
        for d in v["blockdevices"].as_array().unwrap() {
            let k = d["kname"].as_str().unwrap();
            assert!(!Path::new("/sys/class/block").join(k).join("partition").exists(), "{k} est à plat");
        }
    }

    #[test]
    fn liens_d_un_autre_pc() {
        let d = std::env::temp_dir().join(format!("trousseau-liens-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("bonne").join(DOSSIER)).unwrap();
        fs::write(d.join("bonne").join(DOSSIER).join(COPIE), "x").unwrap();
        fs::create_dir_all(d.join("fichier").join(DOSSIER)).unwrap();
        std::os::unix::fs::symlink("/etc/hostname", d.join("fichier").join(DOSSIER).join(COPIE)).unwrap();
        fs::create_dir_all(d.join("dossier")).unwrap();
        std::os::unix::fs::symlink(d.join("bonne"), d.join("dossier").join(DOSSIER)).unwrap();
        assert!(!mene_ailleurs(&d.join("bonne")) && !mene_ailleurs(&d.join("vide")));
        assert!(mene_ailleurs(&d.join("fichier")) && mene_ailleurs(&d.join("dossier")));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn cabinets() {
        let mut o = b"xxMSCF\0\0\0\0\x0e\0\0\0zz".to_vec();
        o.extend(b"MSCF\0\0\0\0\xff\xff\0\0");
        assert_eq!(archive(&o).map(<[u8]>::len), Some(14));
    }
}
