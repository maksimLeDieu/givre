//! Reconnaître un site : un mot de passe ne part que vers l'adresse où il a été rangé.

/// Une adresse découpée : chiffrée ou non, hôte, port.
#[derive(Debug, PartialEq, Eq)]
struct Adresse {
    https: bool,
    hote: String,
    port: Option<u16>,
}

fn lit(a: &str) -> Option<Adresse> {
    let a = a.trim();
    let complete = if a.contains("://") { a.to_owned() } else { format!("https://{a}") };
    let u = url::Url::parse(&complete).ok()?;
    let https = match u.scheme() {
        "https" => true,
        "http" => false,
        _ => return None,
    };
    let hote = u.host_str()?.trim_end_matches('.').to_lowercase();
    Some(Adresse { https, hote: hote.strip_prefix("www.").unwrap_or(&hote).to_owned(), port: u.port() })
}

/// L'hôte à montrer.
pub fn hote(a: &str) -> String {
    lit(a).map_or_else(|| a.trim().to_lowercase(), |a| a.hote)
}

/// Une adresse à ouvrir dans le navigateur, ou rien si ce n'en est pas une.
pub fn a_ouvrir(a: &str) -> Option<String> {
    let l = lit(a)?;
    l.hote.contains('.').then(|| if a.contains("://") { a.trim().to_owned() } else { format!("https://{}", a.trim()) })
}

/// Cette fiche convient-elle à cette page ? La note dit la meilleure : 2 = même hôte, 1 = sous-domaine.
pub fn convient(fiche: &str, page: &str) -> Option<u8> {
    let (f, p) = (lit(fiche)?, lit(page)?);
    // Un mot de passe rangé pour une page chiffrée ne part jamais sur une page qui ne l'est pas.
    if (f.https && !p.https) || (f.port.is_some() && f.port != p.port) {
        return None;
    }
    if f.hote == p.hote {
        return Some(2);
    }
    // « jeu.fr » convient à « compte.jeu.fr », jamais l'inverse. Un hôte sans point ou une adresse IP : exact seulement.
    let domaine = f.hote.contains('.') && !f.hote.starts_with('[') && f.hote.parse::<std::net::Ipv4Addr>().is_err();
    (domaine && p.hote.strip_suffix(&f.hote).is_some_and(|d| d.ends_with('.'))).then_some(1)
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn sites() {
        assert_eq!(convient("https://jeu.fr/connexion", "https://www.jeu.fr/x"), Some(2));
        assert_eq!(convient("jeu.fr", "https://compte.jeu.fr/"), Some(1));
        assert_eq!(convient("https://www.jeu.fr", "https://compte.jeu.fr/"), Some(1));
        // Les pièges d'hameçonnage.
        for faux in ["https://jeu.fr.voleur.com/", "https://fauxjeu.fr/", "https://jeu.fr@voleur.com/", "http://jeu.fr/", "https://voleur.com/?jeu.fr", "https://jeu.com/", "https://xn--jeu-xyz.fr/"] {
            assert_eq!(convient("https://jeu.fr", faux), None, "{faux}");
        }
        assert_eq!(convient("https://compte.jeu.fr", "https://jeu.fr/"), None);
        assert_eq!(convient("http://192.168.1.1", "http://9.192.168.1.1/"), None);
        assert_eq!(convient("http://192.168.1.1", "http://192.168.1.1/"), Some(2));
        assert_eq!(convient("http://localhost:3000", "http://localhost:8080/"), None);
        assert_eq!(convient("fr", "https://jeu.fr"), None);
        assert_eq!(convient("", "https://jeu.fr"), None);
        assert_eq!(convient("Mon jeu", "https://jeu.fr"), None);
        assert_eq!(hote("https://www.Jeu.fr/a"), "jeu.fr");
        assert_eq!(a_ouvrir("jeu.fr").as_deref(), Some("https://jeu.fr"));
        assert_eq!(a_ouvrir("javascript:alert(1)"), None);
    }
}
