//! Le contenu d'un trousseau, tel que KeePassXC le donne (XML). Ce qu'on ne connaît pas est gardé tel quel.

use crate::moteur::{Resultat, Secret, dit};
use std::fmt::Write;

#[derive(Clone, Default)]
pub struct Noeud {
    pub nom: String,
    pub marques: Vec<(String, String)>,
    pub texte: Secret,
    pub fils: Vec<Noeud>,
}

impl Noeud {
    pub fn neuf(nom: &str) -> Self {
        Self { nom: nom.into(), ..Self::default() }
    }

    #[cfg(test)]
    pub fn avec(nom: &str, texte: &str) -> Self {
        Self { nom: nom.into(), texte: texte.into(), ..Self::default() }
    }

    pub fn lit(t: &str) -> Resultat<Self> {
        fn copie(n: roxmltree::Node) -> Noeud {
            Noeud {
                nom: n.tag_name().name().into(),
                marques: n.attributes().map(|a| (a.name().into(), a.value().into())).collect(),
                texte: if n.children().any(|f| f.is_element()) { Secret::default() } else { n.text().unwrap_or_default().into() },
                fils: n.children().filter(roxmltree::Node::is_element).map(copie).collect(),
            }
        }
        let d = roxmltree::Document::parse(t).map_err(|e| dit("Je n'ai pas pu lire le contenu du trousseau", e))?;
        Ok(copie(d.root_element()))
    }

    pub fn ecrit(&self) -> String {
        let mut s = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n");
        self.ecrit_dans(&mut s);
        s
    }

    fn ecrit_dans(&self, s: &mut String) {
        let _ = write!(s, "<{}", self.nom);
        for (n, v) in &self.marques {
            let _ = write!(s, " {n}=\"{}\"", echappe(v));
        }
        s.push('>');
        s.push_str(&echappe(&self.texte));
        for f in &self.fils {
            f.ecrit_dans(s);
        }
        let _ = write!(s, "</{}>", self.nom);
    }

    pub fn a(&self, nom: &str) -> Option<&Noeud> {
        self.fils.iter().find(|f| f.nom == nom)
    }

    pub fn dit(&self, nom: &str) -> &str {
        self.a(nom).map_or("", |f| &f.texte)
    }

    /// Le fils de ce nom, créé s'il manque.
    pub fn fils(&mut self, nom: &str) -> &mut Noeud {
        let i = self.fils.iter().position(|f| f.nom == nom).unwrap_or_else(|| {
            self.fils.push(Self::neuf(nom));
            self.fils.len() - 1
        });
        &mut self.fils[i]
    }

    pub fn pose(&mut self, nom: &str, texte: &str) {
        self.fils(nom).change(texte);
    }

    pub fn change(&mut self, texte: &str) {
        self.texte = texte.into();
    }
}

fn echappe(t: &str) -> String {
    let mut s = String::with_capacity(t.len());
    // KeePassXC ne garde pas les retours de chariot.
    for c in t.replace("\r\n", "\n").chars() {
        match c {
            '&' => s.push_str("&amp;"),
            '<' => s.push_str("&lt;"),
            '>' => s.push_str("&gt;"),
            '"' => s.push_str("&quot;"),
            '\t' | '\n' => s.push(c),
            // Interdits en XML : KeePassXC refuserait tout le fichier.
            c if c < ' ' || matches!(c, '\u{fffe}' | '\u{ffff}') => {}
            c => s.push(c),
        }
    }
    s
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn aller_retour() {
        let mut n = Noeud::avec("V", "  a<&\u{1}\"é\r\n]]> ");
        n.marques.push(("P".into(), "\"x\"".into()));
        let mut r = Noeud::neuf("R");
        r.fils.push(n);
        let relu = Noeud::lit(&r.ecrit()).unwrap();
        assert_eq!(relu.dit("V"), "  a<&\"é\n]]> ");
        assert_eq!(relu.a("V").unwrap().marques[0].1, "\"x\"");
        assert_eq!(relu.ecrit(), r.ecrit());
    }
}
