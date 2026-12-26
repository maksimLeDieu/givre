//! Les dates comme on les dit : « aujourd'hui à 21h18 », « mardi à 9h05 », « lundi 7 décembre à 14h00 ».

use std::time::{SystemTime, UNIX_EPOCH};

const JOURS: [&str; 7] = ["dimanche", "lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi"];
const MOIS: [&str; 12] = ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"];

/// Un moment à l'heure du PC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moment {
    an: i64,
    mois: i64,
    jour: i64,
    heure: i64,
    minute: i64,
}

pub fn maintenant() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs().cast_signed())
}

/// Une date en secondes, dite par rapport à aujourd'hui.
pub fn dite(secondes: i64) -> String {
    Moment::de(secondes).dit(Moment::de(maintenant()))
}

impl Moment {
    pub fn de(secondes: i64) -> Self {
        let mut t = unsafe { std::mem::zeroed::<libc::tm>() };
        unsafe { libc::localtime_r(&raw const secondes, &raw mut t) };
        let [an, mois, jour, heure, minute] = [t.tm_year + 1900, t.tm_mon + 1, t.tm_mday, t.tm_hour, t.tm_min].map(i64::from);
        Self { an, mois, jour, heure, minute }
    }

    /// `2026-12-26T21:18:09`, l'heure du PC qui a fait la copie.
    pub fn lit(t: &str) -> Option<Self> {
        let mut n = t.split(['-', 'T', ':']).map(str::parse::<i64>);
        let mut suivant = || n.next()?.ok();
        let m = Self { an: suivant()?, mois: suivant()?, jour: suivant()?, heure: suivant()?, minute: suivant()? };
        ((1..=12).contains(&m.mois) && (1..=31).contains(&m.jour)).then_some(m)
    }

    /// Le nombre de jours depuis le 1er janvier 1970.
    fn rang(self) -> i64 {
        let an = if self.mois <= 2 { self.an - 1 } else { self.an };
        let siecles = an.div_euclid(400);
        let a = an.rem_euclid(400);
        let j = (153 * ((self.mois + 9) % 12) + 2) / 5 + self.jour - 1;
        siecles * 146_097 + a * 365 + a / 4 - a / 100 + j - 719_468
    }

    pub fn dit(self, aujourdhui: Self) -> String {
        let semaine = JOURS[usize::try_from((self.rang() + 4).rem_euclid(7)).unwrap_or(0)];
        let jour = match aujourdhui.rang() - self.rang() {
            0 => "aujourd'hui".to_owned(),
            1 => "hier".to_owned(),
            2..=6 => semaine.to_owned(),
            _ => {
                let mois = MOIS[usize::try_from(self.mois - 1).unwrap_or(0).min(11)];
                let an = if self.an == aujourdhui.an { String::new() } else { format!(" {}", self.an) };
                let premier = if self.jour == 1 { "er" } else { "" };
                format!("{semaine} {}{premier} {mois}{an}", self.jour)
            }
        };
        format!("{jour} à {}h{:02}", self.heure, self.minute)
    }

    /// Pour un nom de fichier : `2026-12-26 21h18`.
    pub fn nom(self) -> String {
        format!("{:04}-{:02}-{:02} {:02}h{:02}", self.an, self.mois, self.jour, self.heure, self.minute)
    }
}

/// La première lettre en capitale, pour le début d'une ligne.
pub fn capitale(t: &str) -> String {
    let mut c = t.chars();
    c.next().map_or_else(String::new, |p| p.to_uppercase().chain(c).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dit_comme_une_personne() {
        let la = Moment::lit("2026-12-26T21:30:00").unwrap();
        let dit = |t: &str| Moment::lit(t).unwrap().dit(la);
        assert_eq!(dit("2026-12-26T09:05:59"), "aujourd'hui à 9h05");
        assert_eq!(dit("2026-12-25T23:59:00"), "hier à 23h59");
        assert_eq!(dit("2026-12-22T14:00:00"), "mardi à 14h00");
        assert_eq!(dit("2026-12-01T08:00:00"), "mardi 1er décembre à 8h00");
        assert_eq!(dit("2025-02-28T08:00:00"), "vendredi 28 février 2025 à 8h00");
        assert_eq!(Moment::lit("2026-12-26T21:30:00").unwrap().nom(), "2026-12-26 21h30");
        assert_eq!(Moment::lit("n'importe quoi"), None);
        assert_eq!(capitale("été"), "Été");
    }

    #[test]
    fn jours_du_calendrier() {
        assert_eq!(Moment::lit("1970-01-01T00:00").unwrap().rang(), 0);
        assert_eq!(Moment::lit("2000-03-01T00:00").unwrap().rang(), 11_017);
        assert_eq!(Moment::lit("2026-12-26T00:00").unwrap().rang(), 20_813);
    }
}
