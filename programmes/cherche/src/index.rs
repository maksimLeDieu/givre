//! The names of the files, in memory. A first walk reads everything; the next ones only ask each folder whether it changed.
use crate::texte::{Demande, plie_dans};
use memchr::memmem::Finder;
use std::cmp::Reverse;
use std::collections::{HashMap, VecDeque};
use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

const FICHIER: u32 = u32::MAX; // `sous` of a file
const FERME: u32 = u32::MAX - 1; // a folder that is shown but not entered
const AUCUN: u32 = u32::MAX;
const MAXIMUM: usize = 600_000;

#[derive(Clone, Copy)]
struct Entree { nom: u32, pli: u32, date: u32, dossier: u32, sous: u32 }
struct Dossier { parent: u32, entree: u32, debut: u32, fin: u32, prof: u32, vu: i64 }
#[derive(Default)]
pub struct Index {
    pub racine: PathBuf, noms: Vec<u8>,
    plis: Vec<u8>, // the same names, folded, one per line
    debuts: Vec<u64>, // one bit for each byte of `plis`: a word begins here
    entrees: Vec<Entree>, dossiers: Vec<Dossier>,
}
/// (kind of match, age, depth, date): the smallest comes first.
pub type Rang = (u8, u8, u32, Reverse<u32>);
#[derive(Debug, Clone)]
pub struct Trouve { pub rang: Rang, pub chemin: PathBuf, pub nom: String, pub dossier: bool, pub date: i64 }

/// Which places a walk stays out of.
#[derive(Default, Clone)]
pub struct Regle { pub windows: bool, pub montes: Vec<PathBuf> }

fn est(nom: &[u8], liste: &[&str]) -> bool { liste.iter().any(|l| nom.eq_ignore_ascii_case(l.as_bytes())) }
/// Folders where games live: their names are kept, what is inside is not.
fn jeux(nom: &[u8]) -> bool { est(nom, &["games", "jeux", "steamapps", "common", "steamlibrary", "steam", "heroic", "epic games", "xboxgames", "gog games", "riot games", "battle.net", "ubisoft", "lutris"]) }
fn jamais(nom: &[u8], windows: bool) -> bool {
    nom.starts_with(b".") || nom.starts_with(b"~$") || nom.ends_with(b"~") || nom.contains(&b'\n')
        || est(nom, &["node_modules", "__pycache__", "site-packages", "cache", "caches", "gpucache", "compatdata", "shadercache", "drive_c", "appdata", "$recycle.bin", "system volume information", "lost+found", "desktop.ini", "thumbs.db"])
        || [&b".part"[..], b".crdownload", b".tmp"].iter().any(|f| nom.ends_with(f))
        || windows && (nom.starts_with(b"$") || est(nom, &["windows", "program files", "program files (x86)", "programdata", "recovery", "perflogs", "msocache", "application data", "local settings", "windows.old", "pagefile.sys", "hiberfil.sys", "swapfile.sys", "ntuser.dat", "all users", "default user", "default"]))
}

impl Index {
    pub fn len(&self) -> usize { self.entrees.len() }
    fn bornes(&self, i: usize) -> (usize, usize) { (self.entrees[i].pli as usize, self.entrees.get(i + 1).map_or(self.plis.len(), |e| e.pli as usize) - 1) }
    fn nom(&self, i: usize) -> &[u8] { &self.noms[self.entrees[i].nom as usize..self.entrees.get(i + 1).map_or(self.noms.len(), |e| e.nom as usize)] }
    fn debut(&self, p: usize) -> bool { self.debuts.get(p / 64).is_some_and(|m| m >> (p % 64) & 1 == 1) }
    fn marque(&mut self, p: usize) { let m = p / 64; if self.debuts.len() <= m { self.debuts.resize(m + 1, 0); } self.debuts[m] |= 1 << (p % 64); }
    pub fn chemin_dossier(&self, mut d: u32) -> PathBuf {
        let mut noms = vec![];
        while let Some(x) = self.dossiers.get(d as usize).filter(|x| x.entree != AUCUN) { noms.push(self.nom(x.entree as usize)); d = x.parent; }
        let mut c = self.racine.clone(); noms.iter().rev().for_each(|n| c.push(OsStr::from_bytes(n))); c
    }
    fn chemin(&self, i: usize) -> PathBuf { self.chemin_dossier(self.entrees[i].dossier).join(OsStr::from_bytes(self.nom(i))) }

    fn ajoute(&mut self, nom: &[u8], date: u32, dossier: u32, sous: u32, tampon: &mut String) {
        let base = self.plis.len();
        self.entrees.push(Entree { nom: self.noms.len() as u32, pli: base as u32, date, dossier, sous });
        self.noms.extend_from_slice(nom);
        tampon.clear(); plie_dans(&String::from_utf8_lossy(nom), tampon, |i| self.marque(base + i));
        self.plis.extend_from_slice(tampon.as_bytes()); self.plis.push(b'\n');
    }
    /// Reads one folder. Folders to enter get `sous` = 0 until they have a number.
    fn lit(&mut self, chemin: &Path, d: u32, regle: &Regle, tampon: &mut String) {
        let Ok(liste) = fs::read_dir(chemin) else { return };
        let (debut, noms, plis) = (self.entrees.len(), self.noms.len(), self.plis.len());
        let dans_jeux = d != 0 && chemin.file_name().is_some_and(|n| jeux(n.as_bytes()));
        let partage = regle.windows && self.dossiers[d as usize].prof == 0; // the shares themselves may be links
        for e in liste.flatten() {
            let n = e.file_name().into_vec();
            if n == b"CACHEDIR.TAG" || n == b"pyvenv.cfg" { // a cache says so itself: forget the whole folder
                self.entrees.truncate(debut); self.noms.truncate(noms); self.plis.truncate(plis); self.debuts.truncate(plis / 64 + 1);
                if let Some(m) = self.debuts.get_mut(plis / 64) { *m &= (1u64 << (plis % 64)) - 1; }
                return;
            }
            if jamais(&n, regle.windows) { continue; }
            let Ok(genre) = e.file_type() else { continue };
            if !regle.montes.is_empty() && !genre.is_file() && regle.montes.contains(&e.path()) { self.ajoute(&n, 0, d, FERME, tampon); continue; } // another disk: never asked anything here
            let suivi = partage && genre.is_symlink();
            let Ok(m) = (if suivi { fs::metadata(e.path()) } else { e.metadata() }) else { continue };
            let sous = if !m.is_dir() { FICHIER } else if dans_jeux || n.ends_with(b".verrou") { FERME } else { 0 };
            self.ajoute(&n, m.mtime().clamp(0, u32::MAX as i64) as u32, d, sous, tampon);
        }
    }
    /// Takes one folder that did not change from the walk before.
    fn copie(&mut self, a: &Index, vieux: &Dossier, d: u32) {
        let (de, fin) = (vieux.debut as usize, vieux.fin as usize);
        if de == fin { return; }
        let (n0, p0) = (a.entrees[de].nom as usize, a.entrees[de].pli as usize);
        let (n1, p1) = (a.entrees.get(fin).map_or(a.noms.len(), |e| e.nom as usize), a.entrees.get(fin).map_or(a.plis.len(), |e| e.pli as usize));
        let (n, p) = (self.noms.len(), self.plis.len());
        self.noms.extend_from_slice(&a.noms[n0..n1]); self.plis.extend_from_slice(&a.plis[p0..p1]);
        for i in p0..p1 { if a.debut(i) { self.marque(p + i - p0); } }
        for e in &a.entrees[de..fin] { self.entrees.push(Entree { nom: (n + e.nom as usize - n0) as u32, pli: (p + e.pli as usize - p0) as u32, date: e.date, dossier: d, sous: if e.sous < FERME { 0 } else { e.sous } }); }
    }
    /// Walks through `racine`, the folders near the top first. `ancien`: the walk before, to only read what changed.
    pub fn parcourt(racine: &Path, ancien: Option<&Index>, regle: &Regle, arret: &dyn Fn(usize) -> bool) -> Index {
        let mut x = Index { racine: racine.into(), ..Default::default() };
        let maintenant = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as i64);
        x.dossiers.push(Dossier { parent: AUCUN, entree: AUCUN, debut: 0, fin: 0, prof: 0, vu: 0 });
        let (mut file, mut tampon) = (VecDeque::from([(0u32, 0u32)]), String::new());
        while let Some((d, v)) = file.pop_front() {
            if x.entrees.len() >= MAXIMUM || arret(x.entrees.len()) { break; }
            let chemin = x.chemin_dossier(d);
            let Ok(m) = fs::metadata(&chemin) else { continue };
            let vu = m.mtime() * 1_000_000_000 + m.mtime_nsec();
            let vieux = ancien.and_then(|a| Some((a, a.dossiers.get(v as usize)?)));
            let debut = x.entrees.len();
            let pareil = vieux.filter(|(_, o)| o.vu == vu && maintenant - vu > 2_000_000_000); // changed a moment ago: it may change again at the same date
            let mut connus: HashMap<&[u8], u32> = HashMap::new();
            match (pareil, vieux) {
                (Some((a, o)), _) => x.copie(a, o, d),
                (_, o) => {
                    if let Some((a, o)) = o { for i in o.debut..o.fin { let s = a.entrees[i as usize].sous; if s < FERME { connus.insert(a.nom(i as usize), s); } } }
                    x.lit(&chemin, d, regle, &mut tampon);
                }
            }
            let fin = x.entrees.len();
            let prof = x.dossiers[d as usize].prof + 1;
            for i in debut..fin {
                if x.entrees[i].sous != 0 { continue; }
                let n = x.dossiers.len() as u32;
                let o = match pareil { Some((a, o)) => a.entrees[o.debut as usize + i - debut].sous, None => connus.get(x.nom(i)).copied().unwrap_or(AUCUN) };
                x.dossiers.push(Dossier { parent: d, entree: i as u32, debut: 0, fin: 0, prof, vu: 0 });
                x.entrees[i].sous = n; file.push_back((n, o));
            }
            let y = &mut x.dossiers[d as usize]; (y.debut, y.fin, y.vu) = (debut as u32, fin as u32, vu);
        }
        x.noms.shrink_to_fit(); x.plis.shrink_to_fit(); x.debuts.shrink_to_fit(); x.entrees.shrink_to_fit(); x.dossiers.shrink_to_fit();
        x
    }

    /// The best `combien` names, or nothing when a newer question arrives (`stop`).
    pub fn cherche(&self, d: &Demande, maintenant: i64, combien: usize, stop: &dyn Fn() -> bool) -> Option<Vec<Trouve>> {
        let tous = ((1u32 << d.mots.len()) - 1) as u8;
        let chercheurs: Vec<Finder> = d.mots.iter().map(|m| Finder::new(m.as_bytes())).collect();
        let en_debut = |f: &Finder, a: usize, b: usize| { // (begins a word, is somewhere, begins the name)
            let mut q = a;
            while let Some(r) = f.find(&self.plis[q..b]) { if self.debut(q + r) { return (true, true, q + r == a); } q += r + 1; }
            (false, q != a, false)
        };
        // the words that the folders above already say: « vacances 2024 » finds 2024/Vacances.jpg
        let mut dans: Vec<u8> = vec![];
        if d.mots.len() > 1 {
            for x in &self.dossiers {
                let mut m = dans.get(x.parent as usize).copied().unwrap_or(0);
                if x.entree != AUCUN { let (a, b) = self.bornes(x.entree as usize); for (j, f) in chercheurs.iter().enumerate() { if m >> j & 1 == 0 && en_debut(f, a, b).0 { m |= 1 << j; } } }
                dans.push(m);
            }
        }
        let (texte, n) = (d.texte.as_bytes(), self.entrees.len());
        let mut haut: Vec<(Rang, u32)> = Vec::with_capacity(combien + 1);
        for (k, f) in chercheurs.iter().enumerate() {
            if stop() { return None; }
            let (mut i, mut depuis, mut tour) = (0usize, 0usize, 0u32);
            while let Some(p) = f.find(&self.plis[depuis..]).map(|p| p + depuis) {
                tour += 1; if tour & 4095 == 0 && stop() { return None; }
                let mut pas = 1; while i + pas < n && self.entrees[i + pas].pli as usize <= p { i += pas; pas *= 2; }
                while pas > 0 { if i + pas < n && self.entrees[i + pas].pli as usize <= p { i += pas; } pas /= 2; }
                let (a, b) = self.bornes(i); depuis = b + 1;
                let (mut eus, mut premier, mut dedans) = (0u8, false, false);
                for (j, g) in chercheurs.iter().enumerate() { let (o, q, z) = en_debut(g, a, b); if o { eus |= 1 << j; } premier |= z; dedans |= q; }
                if eus != 0 && eus.trailing_zeros() as usize != k { continue; } // already seen with another word
                let (e, nom) = (&self.entrees[i], &self.plis[a..b]);
                let genre = if eus == tous {
                    let tige = nom.iter().rposition(|&c| c == b'.').filter(|&t| t > 0 && nom.len() - t <= 6 && e.sous == FICHIER).unwrap_or(nom.len());
                    if &nom[..tige] == texte || nom == texte { 0 } else if nom.starts_with(texte) { 1 } else if premier { 2 } else { 3 }
                } else if eus != 0 && eus | dans[e.dossier as usize] == tous { 4 }
                else if tous == 1 && dedans && texte.len() >= 4 { 5 } else { continue };
                let age = match (maintenant - e.date as i64) / 86400 { ..=1 => 0, 2..=7 => 1, 8..=31 => 2, 32..=365 => 3, _ => 4 };
                let rang = (genre, age, self.dossiers[e.dossier as usize].prof, Reverse(e.date));
                if haut.len() < combien || rang < haut[haut.len() - 1].0 { haut.insert(haut.partition_point(|h| h.0 <= rang), (rang, i as u32)); haut.truncate(combien); }
            }
        }
        Some(haut.into_iter().map(|(rang, i)| { let e = self.entrees[i as usize]; Trouve { rang, chemin: self.chemin(i as usize), nom: String::from_utf8_lossy(self.nom(i as usize)).into_owned(), dossier: e.sous != FICHIER, date: e.date as i64 } }).collect())
    }
}

#[cfg(test)]
mod essais {
    use super::*;
    use std::time::{Duration, SystemTime};
    struct Coin(PathBuf);
    impl Coin {
        fn new(n: &str) -> Self { let c = std::env::temp_dir().join(format!("cherche-{n}-{}", std::process::id())); let _ = fs::remove_dir_all(&c); fs::create_dir_all(&c).unwrap(); Self(c) }
        fn met(&self, nom: &str, jours: u64) { let c = self.0.join(nom); fs::create_dir_all(c.parent().unwrap()).unwrap(); fs::write(&c, "x").unwrap(); fs::File::open(&c).unwrap().set_modified(SystemTime::now() - Duration::from_secs(jours * 86400)).unwrap(); }
    }
    impl Drop for Coin { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }
    fn maintenant() -> i64 { SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs() as i64 }
    fn noms(x: &Index, q: &str) -> Vec<String> { x.cherche(&Demande::new(q).unwrap(), maintenant(), 5, &|| false).unwrap().iter().map(|t| t.chemin.strip_prefix(&x.racine).unwrap().display().to_string()).collect() }
    fn va(c: &Coin, a: Option<&Index>) -> Index { Index::parcourt(&c.0, a, &Regle::default(), &|_| false) }

    #[test] fn ordre() {
        let c = Coin::new("ordre");
        for (n, j) in [("Images/Photo de vacances.jpg", 3), ("Documents/vacances.odt", 400), ("Vacances 2019/a.txt", 900), ("Documents/Vacances budget.ods", 2), ("Documents/x/y/Vacances budget.ods", 2), ("notes/mesvacances.txt", 1), ("Documents/Facture.pdf", 1)] { c.met(n, j); }
        let x = va(&c, None);
        // the exact name, then what begins like it (recent, then near the top), then inside the name, then inside a word
        assert_eq!(noms(&x, "vacances"), ["Documents/vacances.odt", "Vacances 2019", "Documents/Vacances budget.ods", "Documents/x/y/Vacances budget.ods", "Images/Photo de vacances.jpg"]);
        assert_eq!(noms(&x, "vac")[..2], ["Vacances 2019", "Documents/Vacances budget.ods"]);
        assert_eq!(noms(&x, "VACANCES photo"), ["Images/Photo de vacances.jpg"]);
        assert_eq!(noms(&x, "budg vac"), ["Documents/Vacances budget.ods", "Documents/x/y/Vacances budget.ods"]);
        assert_eq!(noms(&x, "images vacances"), ["Images/Photo de vacances.jpg"]); // a word said by the folder
        assert_eq!(noms(&x, "facture"), ["Documents/Facture.pdf"]);
        assert!(noms(&x, "cta").is_empty() && noms(&x, "zzz").is_empty() && noms(&x, "vacances zzz").is_empty());
    }
    #[test] fn laisse_de_cote() {
        let c = Coin::new("cote");
        for n in [".cache/budget.txt", ".budget", "projet/node_modules/budget.js", "projet/target/CACHEDIR.TAG", "projet/target/budget.o", "Games/Skyrim/budget.pak", "coffre.verrou/budget.txt", "~$budget.docx", "ok/budget.txt"] { c.met(n, 1); }
        let x = va(&c, None);
        assert_eq!(noms(&x, "budget"), ["ok/budget.txt"]);
        assert_eq!(noms(&x, "skyrim"), ["Games/Skyrim"]);
        assert_eq!(noms(&x, "coffre"), ["coffre.verrou"]);
        let r = Regle { windows: false, montes: vec![c.0.join("ok")] };
        assert!(noms(&Index::parcourt(&c.0, None, &r, &|_| false), "budget").is_empty());
    }
    #[test] fn deuxieme_passage() {
        let c = Coin::new("passage");
        for n in ["a/un.txt", "a/b/deux.txt", "a/b/c/Été trois.txt", "d/quatre.txt"] { c.met(n, 1); }
        for d in ["a/b/c", "a/b", "a", "d", ""] { fs::File::open(c.0.join(d)).unwrap().set_modified(SystemTime::now() - Duration::from_secs(60)).unwrap(); }
        let x = va(&c, None);
        fs::remove_file(c.0.join("d/quatre.txt")).unwrap(); fs::rename(c.0.join("a/b/deux.txt"), c.0.join("a/b/NouveauNom.txt")).unwrap(); c.met("e/f/cinq.txt", 1);
        let y = va(&c, Some(&x)); let z = va(&c, None);
        for q in ["un", "deux", "ete", "trois", "quatre", "nom", "cinq", "txt"] { let (mut a, mut b) = (noms(&y, q), noms(&z, q)); a.sort(); b.sort(); assert_eq!(a, b, "{q}"); }
        assert!(noms(&y, "quatre").is_empty() && noms(&y, "deux").is_empty());
        assert_eq!((noms(&y, "nom"), noms(&y, "cinq"), noms(&y, "ete")), (vec!["a/b/NouveauNom.txt".into()], vec!["e/f/cinq.txt".into()], vec!["a/b/c/Été trois.txt".into()]));
        assert_eq!(y.len(), z.len());
    }
    #[test] fn liens_et_noms_etranges() {
        let c = Coin::new("liens"); c.met("vrai/carte.txt", 1);
        std::os::unix::fs::symlink(&c.0, c.0.join("vrai/boucle")).unwrap();
        fs::write(c.0.join(OsStr::from_bytes(b"carte \xff\xe9.txt")), "").unwrap();
        let x = va(&c, None);
        assert_eq!(noms(&x, "carte").len(), 2); assert_eq!(noms(&x, "boucle"), ["vrai/boucle"]);
        assert!(x.cherche(&Demande::new("carte").unwrap(), 0, 5, &|| true).is_none());
    }
}
