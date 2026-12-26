//! La météo vient d'Open-Meteo : gratuit, sans compte. Seule la ville choisie est envoyée.

use crate::modele::Ville;
use serde::Deserialize;
use serde::de::DeserializeOwned;

pub const SOURCE: &str = "Open-Meteo";

#[derive(Clone, Debug)]
pub struct Meteo {
    pub degres: f32,
    pub ressenti: f32,
    pub vent: f32,
    pub code: u8,
    pub jour: bool,
    /// (heure, degrés, code, fait-il jour)
    pub heures: Vec<(u8, f32, u8, bool)>,
    /// (date « 2026-12-25 », code, maximum, minimum)
    pub jours: Vec<(String, u8, f32, f32)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ciel {
    Clair,
    PeuNuageux,
    Couvert,
    Brouillard,
    Pluie,
    Neige,
    Orage,
}

pub fn ciel(code: u8) -> (Ciel, &'static str) {
    match code {
        0 => (Ciel::Clair, "Ciel clair"),
        1 => (Ciel::Clair, "Plutôt clair"),
        2 => (Ciel::PeuNuageux, "Quelques nuages"),
        3 => (Ciel::Couvert, "Couvert"),
        45 | 48 => (Ciel::Brouillard, "Brouillard"),
        51..=57 => (Ciel::Pluie, "Bruine"),
        61 | 80 => (Ciel::Pluie, "Pluie faible"),
        62..=64 | 81 => (Ciel::Pluie, "Pluie"),
        65 | 82 => (Ciel::Pluie, "Forte pluie"),
        66 | 67 => (Ciel::Pluie, "Pluie verglaçante"),
        71..=77 | 85 | 86 => (Ciel::Neige, "Neige"),
        95..=99 => (Ciel::Orage, "Orage"),
        _ => (Ciel::Couvert, "Nuageux"),
    }
}

#[derive(Deserialize)]
struct Reponse {
    current: Maintenant,
    hourly: Heures,
    daily: Jours,
}
#[derive(Deserialize)]
struct Maintenant {
    time: String,
    temperature_2m: f32,
    apparent_temperature: f32,
    wind_speed_10m: f32,
    weather_code: u8,
    is_day: u8,
}
#[derive(Deserialize)]
struct Heures {
    time: Vec<String>,
    temperature_2m: Vec<Option<f32>>,
    weather_code: Vec<Option<u8>>,
    is_day: Vec<Option<u8>>,
}
#[derive(Deserialize)]
struct Jours {
    time: Vec<String>,
    weather_code: Vec<Option<u8>>,
    temperature_2m_max: Vec<Option<f32>>,
    temperature_2m_min: Vec<Option<f32>>,
}

/// curl est toujours là (pacman s'en sert) et suit les réglages réseau du système.
pub async fn curl(arguments: &[&str]) -> Option<Vec<u8>> {
    let s = tokio::process::Command::new("curl")
        .args(["-sfL", "--max-time", "20", "--proto", "=https,http"])
        .args(arguments)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .ok()?;
    s.status.success().then_some(s.stdout)
}

async fn json<T: DeserializeOwned>(adresse: &str, champs: &[(&str, String)]) -> Option<T> {
    let champs: Vec<String> = champs.iter().map(|(n, v)| format!("{n}={v}")).collect();
    let mut a = vec!["--get"];
    for c in &champs {
        a.extend(["--data-urlencode", c]);
    }
    a.extend(["--", adresse]);
    serde_json::from_slice(&curl(&a).await?).ok()
}

/// Pour les essais sans réseau.
fn adresse(essai: &str, vraie: &str) -> String {
    std::env::var(essai).unwrap_or_else(|_| vraie.into())
}

pub async fn chercher(v: Ville) -> Option<Meteo> {
    let r: Reponse = json(
        &adresse("GIVRE_METEO", "https://api.open-meteo.com/v1/forecast"),
        &[
            ("latitude", v.latitude.to_string()),
            ("longitude", v.longitude.to_string()),
            ("current", "temperature_2m,apparent_temperature,wind_speed_10m,weather_code,is_day".into()),
            ("hourly", "temperature_2m,weather_code,is_day".into()),
            ("daily", "weather_code,temperature_2m_max,temperature_2m_min".into()),
            ("timezone", "auto".into()),
            ("forecast_days", "6".into()),
        ],
    )
    .await?;
    Some(ranger(r))
}

/// Pour la galerie, avant le choix d'une ville.
pub fn exemple() -> (Ville, Meteo) {
    let ville = Ville { nom: "Ta ville".into(), region: String::new(), latitude: 0., longitude: 0. };
    let heures = [(15, 5., 2), (16, 5., 3), (17, 4., 61), (18, 3., 61), (19, 1., 71), (20, 0., 0)];
    let meteo = Meteo {
        degres: 5.,
        ressenti: 2.,
        vent: 12.,
        code: 2,
        jour: true,
        heures: heures.map(|(h, d, c)| (h, d, c, h < 17)).to_vec(),
        jours: vec![(String::new(), 2, 7., 1.)],
    };
    (ville, meteo)
}

fn ranger(r: Reponse) -> Meteo {
    let h = r.hourly;
    // Les dates s'écrivent « 2026-12-25T14:00 » : l'ordre des lettres est celui du temps.
    let heures = h
        .time
        .iter()
        .zip(h.temperature_2m)
        .zip(h.weather_code)
        .zip(h.is_day)
        .filter(|(((t, _), _), _)| t.as_str() > r.current.time.as_str())
        .filter_map(|(((t, d), c), j)| Some((t.get(11..13)?.parse().ok()?, d?, c?, j? == 1)))
        .take(6)
        .collect();
    let j = r.daily;
    let jours = j
        .time
        .into_iter()
        .zip(j.weather_code)
        .zip(j.temperature_2m_max)
        .zip(j.temperature_2m_min)
        .filter_map(|(((t, c), max), min)| Some((t, c?, max?, min?)))
        .collect();
    Meteo {
        degres: r.current.temperature_2m,
        ressenti: r.current.apparent_temperature,
        vent: r.current.wind_speed_10m,
        code: r.current.weather_code,
        jour: r.current.is_day == 1,
        heures,
        jours,
    }
}

#[derive(Deserialize)]
struct Villes {
    #[serde(default)]
    results: Vec<Trouvee>,
}
#[derive(Deserialize)]
struct Trouvee {
    name: String,
    latitude: f64,
    longitude: f64,
    admin1: Option<String>,
    country: Option<String>,
}

pub async fn villes(nom: String) -> Option<Vec<Ville>> {
    let r: Villes = json(
        &adresse("GIVRE_VILLES", "https://geocoding-api.open-meteo.com/v1/search"),
        &[
            ("name", nom),
            ("count", "4".into()),
            ("language", "fr".into()),
            ("format", "json".into()),
        ],
    )
    .await?;
    let v = r.results.into_iter().map(|t| Ville {
        region: [t.admin1, t.country]
            .into_iter()
            .flatten()
            .filter(|r| *r != t.name)
            .collect::<Vec<_>>()
            .join(", "),
        nom: t.name,
        latitude: t.latitude,
        longitude: t.longitude,
    });
    Some(v.collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_une_reponse() {
        let t = include_str!("../tests/meteo.json");
        let m = ranger(serde_json::from_str(t).unwrap());
        assert_eq!(m.heures.len(), 6);
        assert_eq!(m.heures[0].0, 15);
        assert_eq!(m.jours.len(), 6);
        assert!(m.jour);
    }

    #[test]
    fn une_ville_inconnue_rend_une_liste_vide() {
        let v: Villes = serde_json::from_str(r#"{"generationtime_ms":0.5}"#).unwrap();
        assert!(v.results.is_empty());
    }

    #[test]
    fn tous_les_codes_ont_un_nom() {
        for c in 0..=255 {
            assert!(!ciel(c).1.is_empty());
        }
    }
}
