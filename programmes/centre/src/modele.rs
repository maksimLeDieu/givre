//! Données lues auprès de la commande `givre`.
//!
//! Tout est facultatif : un champ absent ou nul prend sa valeur par défaut,
//! pour que l'application reste utilisable si `givre` évolue.

use serde::{Deserialize, Deserializer};

fn souple<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Niveau {
    Ok,
    Attention,
    Erreur,
    #[default]
    Info,
}

impl<'de> Deserialize<'de> for Niveau {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let texte: Option<String> = Option::deserialize(d)?;
        Ok(match texte.as_deref() {
            Some("ok") => Self::Ok,
            Some("attention") => Self::Attention,
            Some("erreur" | "absent") => Self::Erreur,
            _ => Self::Info,
        })
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Etat {
    #[serde(deserialize_with = "souple")]
    pub systeme: Systeme,
    #[serde(deserialize_with = "souple")]
    pub processeur: Processeur,
    #[serde(deserialize_with = "souple")]
    pub graphique: Vec<Graphique>,
    #[serde(deserialize_with = "souple")]
    pub memoire: Memoire,
    #[serde(deserialize_with = "souple")]
    pub disque: Disque,
    #[serde(deserialize_with = "souple")]
    pub verifications: Vec<Verification>,
    #[serde(deserialize_with = "souple")]
    pub profil: String,
    #[serde(deserialize_with = "souple")]
    pub mises_a_jour: MisesAJour,
    /// Un jeu tourne en ce moment.
    #[serde(deserialize_with = "souple")]
    pub jeu: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Systeme {
    #[serde(deserialize_with = "souple")]
    pub nom: String,
    #[serde(deserialize_with = "souple")]
    pub version: String,
    #[serde(deserialize_with = "souple")]
    pub noyau: String,
    #[serde(deserialize_with = "souple")]
    pub mode: String,
    #[serde(deserialize_with = "souple")]
    pub nom_machine: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Processeur {
    #[serde(deserialize_with = "souple")]
    pub nom: String,
    #[serde(deserialize_with = "souple")]
    pub coeurs: u32,
    #[serde(deserialize_with = "souple")]
    pub fils: u32,
    #[serde(deserialize_with = "souple")]
    pub niveau: String,
    #[serde(deserialize_with = "souple")]
    pub paquets: String,
    #[serde(deserialize_with = "souple")]
    pub pilote_frequence: String,
    pub microcode: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Optimisation {
    /// Des paquets plus rapides existent pour ce processeur.
    Possible,
    Faite,
    /// Le processeur ne gagne rien aux paquets spéciaux.
    Inutile,
}

impl Processeur {
    pub fn optimisation(&self) -> Optimisation {
        let v4 = self.niveau.ends_with("v4");
        let v3 = self.niveau.ends_with("v3");
        match self.paquets.as_str() {
            "v4" | "znver4" => Optimisation::Faite,
            "v3" if !v4 => Optimisation::Faite,
            _ if v3 || v4 => Optimisation::Possible,
            _ => Optimisation::Inutile,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Graphique {
    #[serde(deserialize_with = "souple")]
    pub nom: String,
    #[serde(deserialize_with = "souple")]
    pub fabricant: String,
    #[serde(deserialize_with = "souple")]
    pub pilote: String,
    #[serde(deserialize_with = "souple")]
    pub version: String,
    pub etat: Niveau,
    #[serde(deserialize_with = "souple")]
    pub message: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Memoire {
    #[serde(deserialize_with = "souple")]
    pub total_mo: f64,
    #[serde(deserialize_with = "souple")]
    pub utilise_mo: f64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Disque {
    #[serde(deserialize_with = "souple")]
    pub total_go: f64,
    #[serde(deserialize_with = "souple")]
    pub libre_go: f64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Verification {
    #[serde(deserialize_with = "souple")]
    pub titre: String,
    pub etat: Niveau,
    #[serde(deserialize_with = "souple")]
    pub message: String,
    pub action: Option<String>,
    pub action_nom: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct MisesAJour {
    #[serde(deserialize_with = "souple")]
    pub nombre: u32,
    /// Téléchargées, il ne reste qu'à les installer à l'arrêt.
    #[serde(deserialize_with = "souple")]
    pub pret: bool,
    pub verifie_le: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Logiciel {
    #[serde(deserialize_with = "souple")]
    pub id: String,
    #[serde(deserialize_with = "souple")]
    pub categorie: String,
    #[serde(deserialize_with = "souple")]
    pub nom: String,
    #[serde(deserialize_with = "souple")]
    pub description: String,
    #[serde(deserialize_with = "souple")]
    pub taille_mo: f64,
    #[serde(deserialize_with = "souple")]
    pub installe: bool,
    #[serde(deserialize_with = "souple")]
    pub recommande: bool,
    #[serde(deserialize_with = "souple")]
    pub icone: String,
    pub lancer: Option<String>,
    pub note: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Sauvegarde {
    pub id: serde_json::Value,
    #[serde(deserialize_with = "souple")]
    pub date: String,
    #[serde(deserialize_with = "souple")]
    pub description: String,
}

impl Sauvegarde {
    pub fn numero(&self) -> String {
        match &self.id {
            serde_json::Value::String(s) => s.clone(),
            autre => autre.to_string(),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Fortnite {
    #[serde(deserialize_with = "souple")]
    pub possible: bool,
    #[serde(deserialize_with = "souple")]
    pub etapes: Vec<Verification>,
    pub action: Option<String>,
    pub action_nom: Option<String>,
}

/// Lit une liste en ignorant les éléments illisibles.
pub fn liste<T: for<'a> Deserialize<'a>>(texte: &[u8]) -> Result<Vec<T>, serde_json::Error> {
    let brut: Vec<serde_json::Value> = serde_json::from_slice(texte)?;
    Ok(brut
        .into_iter()
        .filter_map(|v| serde_json::from_value(v).ok())
        .collect())
}

fn decimal(v: f64) -> String {
    if v < 10.0 && (v - v.round()).abs() > 0.05 {
        format!("{v:.1}").replace('.', ",")
    } else {
        format!("{v:.0}")
    }
}

/// « 40 Mo », « 4,2 Go ».
pub fn taille(mo: f64) -> String {
    if mo < 1000.0 {
        format!("{} Mo", decimal(mo.max(1.0).round()))
    } else {
        format!("{} Go", decimal(mo / 1024.0))
    }
}

/// « 2026-12-24T19:00:00 » devient « 24 décembre 2026 à 19:00 ».
pub fn date(iso: &str) -> String {
    const MOIS: [&str; 12] = [
        "janvier",
        "février",
        "mars",
        "avril",
        "mai",
        "juin",
        "juillet",
        "août",
        "septembre",
        "octobre",
        "novembre",
        "décembre",
    ];
    let lire = || -> Option<String> {
        let annee = iso.get(0..4)?.parse::<u32>().ok()?;
        let mois = MOIS.get(iso.get(5..7)?.parse::<usize>().ok()?.checked_sub(1)?)?;
        let jour = match iso.get(8..10)?.parse::<u32>().ok()? {
            1 => "1er".to_owned(),
            n => n.to_string(),
        };
        let heure = iso
            .get(11..16)
            .map(|h| format!(" à {h}"))
            .unwrap_or_default();
        Some(format!("{jour} {mois} {annee}{heure}"))
    };
    lire().unwrap_or_else(|| iso.to_owned())
}

/// Découpe une action comme un terminal, avec les guillemets mais sans rien interpréter.
pub fn arguments(action: &str) -> Vec<String> {
    let mut sortie = Vec::new();
    let mut mot = String::new();
    let mut dans_mot = false;
    let mut guillemet = None;
    for c in action.chars() {
        match (guillemet, c) {
            (Some(g), c) if c == g => guillemet = None,
            (None, '"' | '\'') => {
                guillemet = Some(c);
                dans_mot = true;
            }
            (None, c) if c.is_whitespace() => {
                if dans_mot {
                    sortie.push(std::mem::take(&mut mot));
                    dans_mot = false;
                }
            }
            (_, c) => {
                mot.push(c);
                dans_mot = true;
            }
        }
    }
    if dans_mot {
        sortie.push(mot);
    }
    if sortie.first().is_some_and(|m| m == "givre") {
        sortie.remove(0);
    }
    sortie
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn etat_incomplet_ou_nul() {
        let e: Etat = serde_json::from_str(
            r#"{"systeme":null,"memoire":{"total_mo":64000},"graphique":[{"etat":"bizarre","version":null}],"inconnu":1}"#,
        )
        .unwrap();
        assert_eq!(e.memoire.total_mo, 64000.0);
        assert_eq!(e.graphique[0].etat, Niveau::Info);
    }

    #[test]
    fn liste_ignore_les_elements_illisibles() {
        let l: Vec<Logiciel> = liste(br#"[{"id":"a","note":null},{"id":3},{"id":"b"}]"#).unwrap();
        assert_eq!(
            l.iter().map(|x| x.id.as_str()).collect::<Vec<_>>(),
            ["a", "b"]
        );
        assert!(liste::<Logiciel>(b"pas du json").is_err());
    }

    #[test]
    fn textes() {
        assert_eq!(date("2026-12-24T19:00:00"), "24 décembre 2026 à 19:00");
        assert_eq!(date("2026-01-01"), "1er janvier 2026");
        assert_eq!(date("hier"), "hier");
        assert_eq!(date("é026-é2"), "é026-é2");
        assert_eq!(taille(40.0), "40 Mo");
        assert_eq!(taille(4300.0), "4,2 Go");
        assert_eq!(taille(64000.0), "62 Go");
    }

    #[test]
    fn decoupe_les_actions() {
        assert_eq!(arguments("pilotes --repare"), ["pilotes", "--repare"]);
        assert_eq!(
            arguments("givre sauvegarde --cree \"Avant les jeux\""),
            ["sauvegarde", "--cree", "Avant les jeux"]
        );
        assert!(arguments("  ").is_empty());
    }

    #[test]
    fn optimisation() {
        let p = |niveau: &str, paquets: &str| {
            Processeur {
                niveau: niveau.into(),
                paquets: paquets.into(),
                ..Default::default()
            }
            .optimisation()
        };
        assert_eq!(p("x86-64-v4", "generique"), Optimisation::Possible);
        assert_eq!(p("x86-64-v4", "v3"), Optimisation::Possible);
        assert_eq!(p("x86-64-v4", "znver4"), Optimisation::Faite);
        assert_eq!(p("x86-64-v3", "v3"), Optimisation::Faite);
        assert_eq!(p("x86-64-v2", "generique"), Optimisation::Inutile);
    }
}
