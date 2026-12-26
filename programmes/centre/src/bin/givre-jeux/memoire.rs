//! Partage de la mémoire entre les jeux et le reste.

use super::programmes::chez_soi;
use serde::Deserialize;
use std::fs;
use std::path::PathBuf;

/// Une quantité en octets, lue et montrée en Go.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Go(pub u64);

const UN: u64 = 1 << 30;

impl Go {
    pub fn arrondi(self) -> f64 {
        (self.0 as f64 / UN as f64 * 10.).round() / 10.
    }
}

/// La mémoire du PC en ce moment.
#[derive(Clone, Copy, Debug, Default)]
pub struct Memoire {
    pub total: Go,
    /// Ce qu'un nouveau programme peut prendre sans gêner les autres.
    pub disponible: Go,
}

impl Memoire {
    pub fn lis() -> Self {
        Self::depuis(&fs::read_to_string("/proc/meminfo").unwrap_or_default())
    }

    fn depuis(texte: &str) -> Self {
        let champ = |nom: &str| Go(1024 * nombre(texte, nom));
        Self {
            total: champ("MemTotal:"),
            disponible: champ("MemAvailable:"),
        }
    }

    /// Ce que l'arrière-plan peut occuper sans toucher à la réserve, avec ce qu'il occupe déjà.
    fn part_du_fond(&self, fond: Fond, reserve: Go) -> Go {
        Go((self.disponible.0 + fond.vive.0).saturating_sub(reserve.0).max(UN))
    }

    /// Sans jeu : au-delà, le plus gros programme de l'arrière-plan est arrêté. Ce qu'il occupe
    /// déjà ne l'arrête jamais, même si d'autres programmes ont pris sa place depuis.
    pub fn borne_au_repos(&self, fond: Fond, reserve: Go) -> Go {
        self.part_du_fond(fond, reserve).max(Go(fond.vive.0 + fond.vive.0 / 16))
    }

    /// Pendant un jeu l'arrière-plan ne grossit plus : celui qui en veut plus attend la fin.
    pub fn borne_en_jeu(&self, fond: Fond, jeu: Go) -> Go {
        self.part_du_fond(fond, jeu).max(fond.vive)
    }

    /// Le jeu est près de manquer de mémoire : ce que l'arrière-plan peut garder. Mieux vaut
    /// arrêter tout de suite son plus gros programme que laisser le PC se figer.
    pub fn place_au_jeu(&self, fond: Fond) -> Option<Go> {
        let secours = (self.total.0 / 16).max(UN);
        let manque = (2 * secours).saturating_sub(self.disponible.0);
        (self.disponible.0 < secours && fond.lourd())
            .then(|| Go(fond.vive.0.saturating_sub(manque).max(UN / 2)))
    }
}

/// Le nombre qui suit `nom` au début d'une ligne.
fn nombre(texte: &str, nom: &str) -> u64 {
    texte
        .lines()
        .filter_map(|l| l.strip_prefix(nom))
        .filter_map(|l| l.split_whitespace().next()?.parse().ok())
        .next()
        .unwrap_or(0)
}

/// Mémoire que l'arrière-plan occupe pour de bon : les fichiers gardés en mémoire ne comptent pas,
/// le noyau les rend dès qu'il le faut.
#[derive(Clone, Copy, Debug, Default)]
pub struct Fond {
    pub vive: Go,
    /// Programmes arrêtés par le noyau, faute de place.
    pub arretes: u64,
}

impl Fond {
    pub fn lourd(&self) -> bool {
        self.vive.0 > UN
    }
}

pub fn fond() -> Fond {
    let lis = |f: &str| {
        moi().and_then(|g| fs::read_to_string(g.join("background.slice").join(f)).ok()).unwrap_or_default()
    };
    let texte = lis("memory.stat");
    Fond {
        vive: Go(nombre(&texte, "anon ") + nombre(&texte, "shmem ")),
        arretes: nombre(&lis("memory.events"), "oom_kill "),
    }
}

/// Fait rendre à l'arrière-plan ce qui dépasse `reste`, tout de suite. systemd pose les limites sans
/// attendre : le noyau n'agirait qu'à la prochaine demande de mémoire de ces programmes.
pub fn reprends(reste: Go) {
    if let Some(g) = moi() {
        let _ = fs::write(g.join("background.slice/memory.max"), reste.0.to_string());
    }
}

/// Le groupe des programmes de cette personne.
pub fn moi() -> Option<PathBuf> {
    groupe(&fs::read_to_string("/proc/self/cgroup").ok()?)
}

/// …/user@1000.service
fn groupe(cgroup: &str) -> Option<PathBuf> {
    let chemin = cgroup.lines().find_map(|l| l.strip_prefix("0::"))?;
    let fin = chemin.find("/user@")?;
    let fin = chemin[fin + 1..].find('/').map_or(chemin.len(), |n| fin + 1 + n);
    Some(PathBuf::from(format!("/sys/fs/cgroup{}", &chemin[..fin])))
}

/// ~/.config/givre/jeux.json, en Go. Ce qui manque suit la taille du PC.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Fichier {
    auto: Option<bool>,
    reserve_go: Option<u64>,
    jeu_go: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reglages {
    pub auto: bool,
    /// Gardé pour lancer un jeu, même quand l'IA travaille.
    pub reserve: Go,
    /// Jusqu'où un jeu ouvert est protégé.
    pub jeu: Go,
}

impl Reglages {
    pub fn lis(total: Go) -> Self {
        let chemin = std::env::var_os("XDG_CONFIG_HOME")
            .map_or_else(|| chez_soi().join(".config"), PathBuf::from)
            .join("givre/jeux.json");
        let f = fs::read_to_string(chemin).ok();
        Self::depuis(&f.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default(), total)
    }

    fn depuis(f: &Fichier, total: Go) -> Self {
        // « 64 Go » de barrettes font 62 Go pour le système : on compte en barrettes.
        let quart = Go(total.0.next_multiple_of(4 * UN) / 4);
        let choisi = |go: Option<u64>, sinon: Go, au_plus: u64| {
            go.map_or(sinon, |g| Go(g.saturating_mul(UN))).min(Go(au_plus))
        };
        Self {
            auto: f.auto.unwrap_or(true),
            reserve: choisi(f.reserve_go, quart.min(Go(16 * UN)), total.0 / 2),
            jeu: choisi(f.jeu_go, Go(2 * quart.0).min(Go(32 * UN)), total.0 / 4 * 3),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PC: &str = "MemTotal:       64658716 kB\nMemFree:  900 kB\nMemAvailable:   52428800 kB\n";

    #[test]
    fn soixante_quatre_go() {
        let m = Memoire::depuis(PC);
        let r = Reglages::depuis(&Fichier::default(), m.total);
        assert_eq!((r.auto, r.reserve, r.jeu), (true, Go(16 * UN), Go(32 * UN)));
        let fond = |vive| Fond { vive: Go(vive * UN), arretes: 0 };
        // 50 Go libres : l'arrière-plan en prend 34, il en reste 16.
        assert_eq!(m.borne_au_repos(fond(0), r.reserve), Go(34 * UN));
        // Il en occupe déjà 10 : même total.
        let m = Memoire { disponible: Go(40 * UN), ..m };
        assert_eq!(m.borne_au_repos(fond(10), r.reserve), Go(34 * UN));
        // Un jeu s'ouvre : il ne grossit plus, mais n'est pas chassé d'un coup.
        let m = Memoire { disponible: Go(16 * UN), ..m };
        assert_eq!(m.borne_en_jeu(fond(34), r.jeu), Go(34 * UN));
        assert_eq!(m.place_au_jeu(fond(34)), None);
        // Le jeu a presque tout pris : l'arrière-plan lui rend de quoi continuer.
        let presque = Memoire { total: Go(64 * UN), disponible: Go(3 * UN) };
        assert_eq!(presque.place_au_jeu(fond(20)), Some(Go(15 * UN)));
        // Il n'a presque rien : l'arrêter ne donnerait rien au jeu.
        assert_eq!(presque.place_au_jeu(fond(1)), None);
        // D'autres programmes ont pris sa place : jamais arrêté pour ce qu'il a déjà.
        let m = Memoire { disponible: Go(3 * UN), ..m };
        assert_eq!(m.borne_au_repos(fond(16), r.reserve), Go(17 * UN));
        // Plein à craquer : jamais zéro, un petit programme doit pouvoir tourner.
        assert_eq!(m.borne_au_repos(fond(0), r.reserve), Go(UN));
    }

    #[test]
    fn petit_pc_et_choix() {
        let huit = Go(8 * UN - 300_000_000);
        let r = Reglages::depuis(&Fichier::default(), huit);
        assert_eq!((r.reserve, r.jeu), (Go(2 * UN), Go(4 * UN)));
        let f: Fichier = serde_json::from_str(r#"{"auto": false, "reserve_go": 900, "jeu_go": 3}"#).unwrap();
        let r = Reglages::depuis(&f, huit);
        assert_eq!((r.auto, r.reserve, r.jeu), (false, Go(huit.0 / 2), Go(3 * UN)));
    }

    #[test]
    fn groupe_de_la_session() {
        let g = |t| groupe(t).map(|g| g.display().to_string());
        let attendu = Some("/sys/fs/cgroup/user.slice/user-1000.slice/user@1000.service".to_owned());
        assert_eq!(g("0::/user.slice/user-1000.slice/user@1000.service/app.slice/x.service\n"), attendu);
        assert_eq!(g("0::/user.slice/user-1000.slice/user@1000.service\n"), attendu);
        assert_eq!(g("0::/user.slice/user-1000.slice/session-2.scope\n"), None);
    }
}
