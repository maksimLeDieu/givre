//! Fabriquer un mot de passe.

use crate::moteur::{Resultat, Secret, hasard, tire};

const MOTS: &str = include_str!("mots.txt");
const MINUSCULES: &str = "abcdefghijkmnopqrstuvwxyz";
const MAJUSCULES: &str = "ABCDEFGHJKLMNPQRSTUVWXYZ";
const CHIFFRES: &str = "23456789";
const SIGNES: &str = "!#$%&*+-=?@_";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Recette {
    /// Des mots français plutôt que des signes au hasard : à choisir quand il faudra le taper.
    pub mots: bool,
    pub longueur: usize,
    pub nombre: usize,
    pub chiffres: bool,
    pub signes: bool,
}

impl Default for Recette {
    fn default() -> Self {
        Self { mots: false, longueur: 20, nombre: 5, chiffres: true, signes: true }
    }
}

impl Recette {
    fn sortes(&self) -> Vec<&'static str> {
        let mut s = vec![MINUSCULES, MAJUSCULES];
        s.extend(self.chiffres.then_some(CHIFFRES));
        s.extend(self.signes.then_some(SIGNES));
        s
    }

    pub fn fabrique(&self) -> Resultat<Secret> {
        if self.mots {
            let mots: Vec<&str> = MOTS.lines().collect();
            let mut v = Vec::new();
            for _ in 0..self.nombre {
                v.push(mots[tire(mots.len())?]);
            }
            return Ok(v.join("-").into());
        }
        let sortes = self.sortes();
        let tous: Vec<char> = sortes.iter().flat_map(|s| s.chars()).collect();
        // Beaucoup de sites veulent un signe de chaque sorte : on retire jusqu'à ce qu'il y soit.
        loop {
            let mut s = Secret(String::with_capacity(self.longueur));
            for _ in 0..self.longueur {
                s.0.push(tous[tire(tous.len())?]);
            }
            if sortes.iter().all(|x| s.contains(|c| x.contains(c))) {
                return Ok(s);
            }
        }
    }

    /// Combien d'essais il faudrait, en bits : on connaît la recette, donc le compte est exact.
    pub fn force(&self) -> f64 {
        if self.mots {
            return self.nombre as f64 * (MOTS.lines().count() as f64).log2();
        }
        self.longueur as f64 * (self.sortes().iter().map(|s| s.len()).sum::<usize>() as f64).log2()
    }
}

/// Le code de secours : 128 bits, en huit groupes de quatre signes, à écrire sur papier.
pub fn code_de_secours() -> Resultat<Secret> {
    let h: String = hasard::<16>()?.iter().map(|b| format!("{b:02X}")).collect();
    let groupes: Vec<&str> = (0..8).map(|i| &h[4 * i..4 * i + 4]).collect();
    Ok(groupes.join("-").into())
}

/// Le code recopié du papier, espaces et confusions courantes compris.
pub fn code_relu(t: &str) -> Option<Secret> {
    let h: String = t
        .chars()
        .filter(|c| c.is_alphanumeric())
        .map(|c| match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            'S' => '5',
            c => c,
        })
        .collect();
    if h.len() != 32 || !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    Some((0..8).map(|i| &h[4 * i..4 * i + 4]).collect::<Vec<_>>().join("-").into())
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn recettes() {
        for longueur in [8, 20, 64] {
            let m = Recette { longueur, ..Recette::default() }.fabrique().unwrap();
            assert_eq!(m.len(), longueur);
            assert!([MINUSCULES, MAJUSCULES, CHIFFRES, SIGNES].iter().all(|s| m.contains(|c| s.contains(c))));
        }
        let m = Recette { chiffres: false, signes: false, ..Recette::default() }.fabrique().unwrap();
        assert!(m.chars().all(|c| c.is_ascii_alphabetic()));
        let m = Recette { mots: true, ..Recette::default() };
        assert_eq!(m.fabrique().unwrap().split('-').count(), 5);
        assert!(m.force() > 53. && Recette::default().force() > 120.);
    }

    #[test]
    fn papier() {
        let c = code_de_secours().unwrap();
        assert_eq!(c.len(), 39);
        assert_eq!(code_relu(&c.to_lowercase().replace('-', " ")).unwrap(), c);
        assert_eq!(&*code_relu("oooo 1111 llll 5555 ssss 6666 7777 8888").unwrap(), "0000-1111-1111-5555-5555-6666-7777-8888");
        assert!(code_relu("1234").is_none());
        assert!(code_relu(&"é".repeat(32)).is_none());
    }
}
