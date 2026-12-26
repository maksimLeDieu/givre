//! Les fichiers qui ne sont plus dans les dossiers de la personne, mais que Givre garde encore.
//!
//! Chaque état gardé, du plus récent au plus ancien, est comparé au dossier de maintenant. Un fichier
//! déplacé ou renommé garde son numéro sur le disque : il n'est pas effacé. Un dossier qui n'a pas
//! changé d'un état à l'autre n'est lu qu'une fois.

use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Efface {
    /// Sa place d'avant, depuis le dossier personnel.
    pub place: PathBuf,
    /// Là où Givre le garde.
    pub garde: PathBuf,
    /// La date de l'état qui le contient.
    pub date: i64,
    pub octets: u64,
    /// Le nombre de fichiers dedans, quand c'est un dossier.
    pub dossier: Option<u64>,
}

/// Un état gardé : sa date et le dossier de la personne comme il était.
#[derive(Clone, Debug)]
pub struct Etat {
    pub date: i64,
    pub dossier: PathBuf,
}

/// Un dossier de dossiers de dossiers… s'arrête là.
const FOND: usize = 48;

pub fn cherche(chez: &Path, etats: &[Etat], stop: &AtomicBool, trouve: &mut dyn FnMut(Efface)) {
    let Ok(disque) = fs::symlink_metadata(chez).map(|m| m.dev()) else { return };
    let mut r = Recherche { chez, stop, trouve, vivants: HashSet::new(), dits: HashSet::new(), vus: HashMap::new() };
    r.numerote(chez, disque, 0);
    for e in etats {
        r.compare(e, Path::new(""), 0);
    }
}

struct Recherche<'a> {
    chez: &'a Path,
    stop: &'a AtomicBool,
    trouve: &'a mut dyn FnMut(Efface),
    /// Les numéros de tout ce qui est encore là.
    vivants: HashSet<u64>,
    dits: HashSet<PathBuf>,
    /// Pour chaque dossier déjà lu : ce qui dit s'il a changé, et ses dossiers.
    vus: HashMap<PathBuf, ((u64, i64, i64), Vec<OsString>)>,
}

impl Recherche<'_> {
    fn arrete(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    fn numerote(&mut self, dossier: &Path, disque: u64, fond: usize) {
        if fond > FOND || self.arrete() {
            return;
        }
        for e in fs::read_dir(dossier).into_iter().flatten().flatten() {
            let Ok(m) = e.metadata() else { continue };
            if ignore(&e.file_name()) || m.dev() != disque {
                continue;
            }
            self.vivants.insert(m.ino());
            if m.is_dir() {
                self.numerote(&e.path(), disque, fond + 1);
            }
        }
    }

    fn compare(&mut self, etat: &Etat, place: &Path, fond: usize) {
        let ici = etat.dossier.join(place);
        let Ok(m) = fs::symlink_metadata(&ici) else { return };
        if fond > FOND || self.arrete() {
            return;
        }
        let marque = (m.ino(), m.mtime(), m.mtime_nsec());
        let dossiers = match self.vus.get(place) {
            Some((avant, dossiers)) if *avant == marque => dossiers.clone(),
            _ => {
                let dossiers = self.lit(etat, &ici, place);
                self.vus.insert(place.to_owned(), (marque, dossiers.clone()));
                dossiers
            }
        };
        for d in dossiers {
            self.compare(etat, &place.join(d), fond + 1);
        }
    }

    /// Dit ce qui manque dans ce dossier, et rend les dossiers où il faut encore regarder.
    fn lit(&mut self, etat: &Etat, ici: &Path, place: &Path) -> Vec<OsString> {
        let mut dossiers = Vec::new();
        for e in fs::read_dir(ici).into_iter().flatten().flatten() {
            let (nom, Ok(genre)) = (e.file_name(), e.file_type()) else { continue };
            if ignore(&nom) || !(genre.is_dir() || genre.is_file()) {
                continue;
            }
            let p = place.join(&nom);
            if fs::symlink_metadata(self.chez.join(&p)).is_ok() {
                if genre.is_dir() {
                    dossiers.push(nom);
                }
                continue;
            }
            let Ok(m) = e.metadata() else { continue };
            if self.dits.contains(&p) || self.verrouille(&p) {
                continue;
            }
            if self.vivants.contains(&m.ino()) {
                // déplacé ou renommé : seul ce qu'il a perdu depuis compte
                if genre.is_dir() {
                    dossiers.push(nom);
                }
                continue;
            }
            let (octets, dossier) = if genre.is_dir() {
                let (mut n, mut octets) = (0, 0);
                self.pese(&e.path(), 0, &mut n, &mut octets);
                (octets, Some(n))
            } else {
                (m.len(), None)
            };
            if octets > 0 {
                self.dits.insert(p.clone());
                (self.trouve)(Efface { place: p, garde: e.path(), date: etat.date, octets, dossier });
            }
        }
        dossiers
    }

    /// Rangé derrière un code (« nom.verrou » a pris sa place) : il n'est pas perdu, et le remettre en
    /// poserait une copie en clair à côté.
    fn verrouille(&self, place: &Path) -> bool {
        let mut nom = self.chez.join(place).into_os_string();
        nom.push(".verrou");
        fs::symlink_metadata(nom).is_ok_and(|m| m.is_file())
    }

    /// Ce qu'un dossier effacé contenait et qui n'est plus nulle part.
    fn pese(&self, dossier: &Path, fond: usize, nombre: &mut u64, octets: &mut u64) {
        if fond > FOND || self.arrete() {
            return;
        }
        for e in fs::read_dir(dossier).into_iter().flatten().flatten() {
            let Ok(m) = e.metadata() else { continue };
            if ignore(&e.file_name()) {
                continue;
            }
            if m.is_dir() {
                self.pese(&e.path(), fond + 1, nombre, octets);
            } else if m.is_file() && !self.vivants.contains(&m.ino()) {
                *nombre += 1;
                *octets += m.len();
            }
        }
    }
}

/// Ce que personne ne cherche : caché, refait tout seul, ou commencé par un programme et jamais fini.
fn ignore(nom: &OsStr) -> bool {
    let n = nom.to_string_lossy();
    let fin = Path::new(&*n).extension().map(OsStr::to_ascii_lowercase);
    n.starts_with(['.', '~'])
        || n.ends_with('~')
        || matches!(&*n, "node_modules" | "__pycache__")
        || fin.is_some_and(|f| ["part", "crdownload", "tmp", "partial", "swp", "lock"].iter().any(|x| f == *x))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    /// Des liens durs gardent le numéro d'un fichier, comme le fait un état gardé.
    fn etat(racine: &Path, n: u32) -> Etat {
        let dossier = racine.join(n.to_string());
        assert!(Command::new("cp").args(["-al", "--"]).arg(racine.join("chez")).arg(&dossier).status().unwrap().success());
        Etat { date: i64::from(n), dossier }
    }

    #[test]
    fn dit_ce_qui_manque_et_rien_d_autre() {
        let racine = std::env::temp_dir().join(format!("givre-effaces-{}", std::process::id()));
        let _ = fs::remove_dir_all(&racine);
        let chez = racine.join("chez");
        let ecrit = |p: &str, t: &str| {
            let p = chez.join(p);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, t).unwrap();
        };
        ecrit("Documents/lettre.txt", "bonjour");
        ecrit("Documents/reste.txt", "là");
        ecrit("Documents/vide.txt", "");
        ecrit("Documents/.cache", "caché");
        ecrit("Images/été/a.jpg", "aaaa");
        ecrit("Images/été/b.jpg", "bb");
        ecrit("Vidéos/film.mp4.part", "pas fini");
        ecrit("Vidéos/film.mp4", "film");
        let e1 = etat(&racine, 1);
        // effacé après le premier état : la dernière version gardée est celle du premier
        fs::remove_file(chez.join("Documents/lettre.txt")).unwrap();
        fs::remove_file(chez.join("Documents/vide.txt")).unwrap();
        // deux choses rangées derrière un code : elles ne sont pas perdues
        ecrit("Documents/secret.txt", "secret");
        ecrit("Privé/a.txt", "a");
        let e2 = etat(&racine, 2);
        fs::remove_file(chez.join("Documents/secret.txt")).unwrap();
        fs::write(chez.join("Documents/secret.txt.verrou"), "{}").unwrap();
        fs::remove_dir_all(chez.join("Privé")).unwrap();
        fs::write(chez.join("Privé.verrou"), "{}").unwrap();
        // un dossier entier parti, un fichier rangé ailleurs, un dossier renommé avec un fichier en moins
        fs::rename(chez.join("Images/été/b.jpg"), chez.join("b renommé.jpg")).unwrap();
        fs::remove_dir_all(chez.join("Images/été")).unwrap();
        fs::rename(chez.join("Vidéos"), chez.join("Films")).unwrap();
        fs::remove_file(chez.join("Documents/.cache")).unwrap();

        let mut l = Vec::new();
        cherche(&chez, &[e2.clone(), e1.clone()], &AtomicBool::new(false), &mut |e| l.push(e));
        l.sort_by(|a, b| a.place.cmp(&b.place));
        let dit: Vec<_> = l.iter().map(|e| (e.place.to_str().unwrap(), e.date, e.octets, e.dossier)).collect();
        assert_eq!(dit, [("Documents/lettre.txt", 1, 7, None), ("Images/été", 2, 4, Some(1))]);
        assert_eq!(fs::read_to_string(&l[0].garde).unwrap(), "bonjour");

        let mut rien = 0;
        cherche(&chez, &[e2, e1], &AtomicBool::new(true), &mut |_| rien += 1);
        assert_eq!(rien, 0, "arrêtée, elle ne dit plus rien");
        fs::remove_dir_all(&racine).unwrap();
    }
}
