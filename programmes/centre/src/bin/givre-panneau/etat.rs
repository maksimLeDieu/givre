//! Ce que le panneau montre : lu quand il s'ouvre, et suivi tant qu'il est ouvert.

use cosmic::cosmic_config::{Config, ConfigGet, ConfigSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Les réglages de COSMIC : (le nom du réglage, sa clé).
pub const SOMBRE: (&str, &str) = ("com.system76.CosmicTheme.Mode", "is_dark");
pub const CALME: (&str, &str) = ("com.system76.CosmicNotifications", "do_not_disturb");

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Son {
    /// 0 à 100, et plus quand le son est poussé au-delà.
    pub volume: u32,
    pub coupe: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profil {
    Silence,
    Equilibre,
    Performance,
}

impl Profil {
    pub const TOUS: [Self; 3] = [Self::Silence, Self::Equilibre, Self::Performance];

    /// Le mot que `givre profil` attend.
    pub fn mot(self) -> &'static str {
        match self {
            Self::Silence => "silence",
            Self::Equilibre => "equilibre",
            Self::Performance => "performance",
        }
    }
    pub fn nom(self) -> &'static str {
        match self {
            Self::Silence => "Silence",
            Self::Equilibre => "Équilibre",
            Self::Performance => "Performance",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Jeu {
    pub auto: bool,
    pub reserve: u32,
    pub maximum: u32,
    /// Le jeu ouvert en ce moment.
    pub nom: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lumiere {
    pub valeur: u32,
    pub max: u32,
}

impl Lumiere {
    pub fn pour_cent(self) -> u32 {
        (self.valeur * 100 + self.max / 2) / self.max.max(1)
    }
}

// --- lire les réponses

/// `wpctl get-volume` : « Volume: 0.45 » ou « Volume: 0.45 [MUTED] ». Rien quand il n'y a pas de prise.
pub fn son(reponse: &str) -> Option<Son> {
    let suite = reponse.trim().strip_prefix("Volume:")?;
    let volume: f64 = suite.split_whitespace().next()?.replace(',', ".").parse().ok()?;
    let volume = (volume.is_finite() && volume >= 0.).then(|| (volume * 100.).round() as u32)?;
    Some(Son { volume, coupe: suite.contains("[MUTED]") })
}

/// Le champ « profil » de `givre etat --json`, ou la phrase de `givre profil`. Rien : ce PC n'en change pas.
pub fn profil(reponse: &str) -> Option<Profil> {
    let mot = match serde_json::from_str::<serde_json::Value>(reponse) {
        Ok(v) => v["profil"].as_str()?.to_owned(),
        Err(_) => reponse.trim().strip_prefix("Profil :")?.trim().to_owned(),
    };
    Some(match mot.as_str() {
        "silence" => Profil::Silence,
        "equilibre" | "équilibre" => Profil::Equilibre,
        "performance" => Profil::Performance,
        _ => return None,
    })
}

/// `givre-jeux --etat`.
pub fn jeu(reponse: &str) -> Option<Jeu> {
    let v: serde_json::Value = serde_json::from_str(reponse).ok()?;
    let go = |c: &str| v[c].as_f64().unwrap_or(0.).round() as u32;
    Some(Jeu {
        auto: v["auto"].as_bool()?,
        reserve: go("reserve_go"),
        maximum: go("jeu_go"),
        nom: v["partie"]["nom"].as_str().filter(|n| !n.is_empty()).map(str::to_owned),
    })
}

/// Le film en cours : le numéro de `givre-film`, qu'il écrit lui-même quand il commence à filmer.
pub fn filme(dossier: &Path, proc: &Path) -> bool {
    let lis = |p: PathBuf| std::fs::read_to_string(p).unwrap_or_default();
    let numero = lis(dossier.join("givre-enregistre.pid"));
    match numero.trim().parse::<u32>() {
        Ok(n) => lis(proc.join(n.to_string()).join("comm")).trim() == "givre-film",
        Err(_) => false,
    }
}

/// Le premier écran dont la lumière se règle : aucun sur un PC de bureau.
pub fn lumiere(classe: &Path) -> Option<(String, Lumiere)> {
    let mut ecrans: Vec<_> = std::fs::read_dir(classe).ok()?.flatten().collect();
    ecrans.sort_by_key(std::fs::DirEntry::file_name);
    ecrans.into_iter().find_map(|e| {
        let nombre = |f| std::fs::read_to_string(e.path().join(f)).ok()?.trim().parse::<u32>().ok();
        let (valeur, max) = (nombre("brightness")?, nombre("max_brightness")?);
        (max > 0).then(|| (e.file_name().to_string_lossy().into_owned(), Lumiere { valeur: valeur.min(max), max }))
    })
}

// --- demander

pub fn reglage((nom, cle): (&str, &str)) -> bool {
    Config::new(nom, 1).ok().and_then(|c| c.get(cle).ok()).unwrap_or(false)
}

pub fn regle((nom, cle): (&str, &str), oui: bool) -> Result<(), String> {
    let c = Config::new(nom, 1).map_err(|e| e.to_string())?;
    c.set(cle, oui).map_err(|e| e.to_string())
}

/// La réponse d'un programme, ou rien s'il se plaint.
fn demande(programme: impl AsRef<std::ffi::OsStr>, mots: &[&str]) -> Option<String> {
    let r = Command::new(programme).args(mots).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    r.status.success().then(|| String::from_utf8_lossy(&r.stdout).into_owned())
}

pub const SORTIE: &str = "@DEFAULT_AUDIO_SINK@";
pub const MICRO: &str = "@DEFAULT_AUDIO_SOURCE@";

pub fn lis_son(prise: &str) -> Option<Son> {
    son(&demande("wpctl", &["get-volume", prise])?)
}

pub fn lis_profil() -> Option<Profil> {
    // la phrase vient bien plus vite que tout l'état du PC
    demande("givre", &["profil"]).as_deref().and_then(profil)
}

pub fn lis_jeu() -> Option<Jeu> {
    jeu(&demande("givre-jeux", &["--etat"])?)
}

pub fn dossier_session() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map_or_else(|| "/tmp".into(), PathBuf::from)
}

pub fn lis_film() -> bool {
    filme(&dossier_session(), Path::new("/proc"))
}

pub fn lis_lumiere() -> Option<(String, Lumiere)> {
    lumiere(Path::new("/sys/class/backlight"))
}

/// Un de nos outils : dans le chemin, sinon à côté des autres.
pub fn outil(nom: &str) -> Option<PathBuf> {
    let chemin = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&chemin).chain(["/usr/share/givre/bin".into()]).map(|d| d.join(nom)).find(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_son() {
        assert_eq!(son("Volume: 0.45\n"), Some(Son { volume: 45, coupe: false }));
        assert_eq!(son("Volume: 0.45 [MUTED]\n"), Some(Son { volume: 45, coupe: true }));
        assert_eq!(son("Volume: 1.50\n"), Some(Son { volume: 150, coupe: false }));
        assert_eq!(son("Volume: 0.00\n"), Some(Son { volume: 0, coupe: false }));
        // 0.29 * 100 vaut 28,999 pour un ordinateur
        assert_eq!(son("Volume: 0.29"), Some(Son { volume: 29, coupe: false }));
        for rien in ["", "Translate ID error: '@DEFAULT_AUDIO_SOURCE@' is not a valid ID\n", "Volume:", "Volume: nan", "Volume: -1"] {
            assert_eq!(son(rien), None, "{rien:?}");
        }
    }

    #[test]
    fn le_profil() {
        assert_eq!(profil(r#"{"systeme":{"nom":"Givre"},"profil":"equilibre"}"#), Some(Profil::Equilibre));
        assert_eq!(profil(r#"{"profil":"indisponible"}"#), None);
        assert_eq!(profil(r#"{"autre":1}"#), None);
        assert_eq!(profil("Profil : équilibre\n"), Some(Profil::Equilibre));
        assert_eq!(profil("Profil : silence\n"), Some(Profil::Silence));
        assert_eq!(profil("Profil : performance\n"), Some(Profil::Performance));
        assert_eq!(profil("Erreur : ce PC ne permet pas de changer de profil."), None);
        assert_eq!(profil(""), None);
        // ce que nous envoyons se relit
        for p in Profil::TOUS {
            assert_eq!(profil(&format!("Profil : {}", p.mot())), Some(p));
        }
    }

    #[test]
    fn le_jeu() {
        let seul = jeu(r#"{"auto":true,"total_go":62.0,"reserve_go":16.0,"jeu_go":31.6,"partie":null,"derniere":null}"#).unwrap();
        assert_eq!(seul, Jeu { auto: true, reserve: 16, maximum: 32, nom: None });
        let joue = jeu(r#"{"auto":true,"reserve_go":16,"jeu_go":32,"partie":{"nom":"Minecraft","debut":1}}"#).unwrap();
        assert_eq!(joue.nom.as_deref(), Some("Minecraft"));
        assert_eq!(jeu("Erreur"), None);
        assert_eq!(jeu("{}"), None);
    }

    fn essai(nom: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("givre-panneau-{nom}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn le_film() {
        let d = essai("film");
        assert!(!filme(&d, &d), "pas de fichier");
        std::fs::write(d.join("givre-enregistre.pid"), "42\n").unwrap();
        assert!(!filme(&d, &d), "le programme est parti");
        std::fs::create_dir_all(d.join("42")).unwrap();
        std::fs::write(d.join("42/comm"), "bash\n").unwrap();
        assert!(!filme(&d, &d), "son numéro sert à un autre");
        std::fs::write(d.join("42/comm"), "givre-film\n").unwrap();
        assert!(filme(&d, &d));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn la_lumiere() {
        let d = essai("lumiere");
        assert_eq!(lumiere(&d.join("absent")), None);
        assert_eq!(lumiere(&d), None);
        std::fs::create_dir_all(d.join("amdgpu_bl1")).unwrap();
        std::fs::write(d.join("amdgpu_bl1/brightness"), "128\n").unwrap();
        assert_eq!(lumiere(&d), None, "sans maximum");
        std::fs::write(d.join("amdgpu_bl1/max_brightness"), "255\n").unwrap();
        let (nom, l) = lumiere(&d).unwrap();
        assert_eq!((nom.as_str(), l.pour_cent()), ("amdgpu_bl1", 50));
        std::fs::remove_dir_all(d).unwrap();
    }
}
