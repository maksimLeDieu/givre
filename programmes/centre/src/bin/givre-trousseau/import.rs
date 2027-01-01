//! Lire les mots de passe sortis d'un navigateur ou d'un autre gestionnaire (CSV).

use crate::code;
use crate::coffre::Fiche;
use crate::moteur::Resultat;
use std::collections::HashSet;

/// Les lignes d'un CSV, guillemets et retours à la ligne compris.
fn lignes(t: &str, separateur: char) -> Vec<Vec<String>> {
    let (mut tout, mut ligne, mut case) = (Vec::new(), Vec::new(), String::new());
    let mut dedans = false;
    let mut c = t.chars().peekable();
    while let Some(x) = c.next() {
        match x {
            '"' if dedans && c.peek() == Some(&'"') => {
                c.next();
                case.push('"');
            }
            '"' if dedans => dedans = false,
            '"' if case.is_empty() => dedans = true,
            '\r' if !dedans && c.peek() == Some(&'\n') => {}
            '\n' if !dedans => {
                ligne.push(std::mem::take(&mut case));
                tout.push(std::mem::take(&mut ligne));
            }
            x if x == separateur && !dedans => ligne.push(std::mem::take(&mut case)),
            x => case.push(x),
        }
    }
    if !case.is_empty() || !ligne.is_empty() {
        ligne.push(case);
        tout.push(ligne);
    }
    tout.retain(|l| l.iter().any(|c| !c.is_empty()));
    tout
}

/// Les noms des colonnes chez Firefox, Chrome, Edge, Brave, Opera, Apple, Bitwarden, 1Password, LastPass,
/// Dashlane, Proton Pass et KeePassXC, du plus précis au plus vague.
const TITRE: &[&str] = &["title", "name", "titre", "nom"];
const ADRESSE: &[&str] = &["url", "login_uri", "website", "adresse"];
const NOM: &[&str] = &["username", "login_username", "user name", "login", "identifiant", "nom d'utilisateur", "email"];
const MOT: &[&str] = &["password", "login_password", "mot de passe"];
const NOTE: &[&str] = &["notes", "note", "extra", "comments"];
const OTP: &[&str] = &["otpauth", "totp", "login_totp", "otpsecret", "otp"];

pub fn lit(t: &str) -> Resultat<Vec<Fiche>> {
    const PAS_BON: &str = "Je ne reconnais pas ce fichier. Il me faut un fichier CSV avec une colonne pour les mots de passe.";
    let t = t.trim_start_matches('\u{feff}');
    let separateur = if t.lines().next().is_some_and(|l| l.matches(';').count() > l.matches(',').count()) { ';' } else { ',' };
    let mut l = lignes(t, separateur).into_iter();
    let entete: Vec<String> = l.next().ok_or(PAS_BON)?.iter().map(|c| c.trim().to_lowercase()).collect();
    let colonne = |noms: &[&str]| noms.iter().find_map(|n| entete.iter().position(|e| e == n));
    let mot = colonne(MOT).ok_or(PAS_BON)?;
    let (titre, adresse, nom, note, otp) = (colonne(TITRE), colonne(ADRESSE), colonne(NOM), colonne(NOTE), colonne(OTP));
    // Proton Pass : « username » souvent vide, l'adresse de courrier à côté.
    let secours = entete.iter().position(|e| e == "email");
    let mut vus = HashSet::new();
    Ok(l.filter_map(|l| {
        let prend = |i: Option<usize>| i.and_then(|i| l.get(i)).map(|c| c.trim().to_owned()).unwrap_or_default();
        let mut e = Fiche {
            titre: prend(titre),
            adresse: prend(adresse),
            nom: prend(nom),
            // Un espace au bout peut faire partie du mot de passe.
            mot: l.get(mot).cloned().unwrap_or_default().into(),
            note: prend(note).into(),
            ..Fiche::default()
        };
        if e.nom.is_empty() {
            e.nom = prend(secours);
        }
        // Le compte de synchronisation de Firefox n'est pas un site.
        if e.mot.is_empty() || e.adresse.starts_with("chrome://") {
            return None;
        }
        if e.titre.is_empty() {
            let h = crate::sites::hote(&e.adresse);
            e.titre = if h.is_empty() { "Sans nom".into() } else { h };
        }
        // Un code illisible n'est pas perdu : il va dans la note.
        let o = prend(otp);
        match code::adresse(&o, &e.titre) {
            Some(o) => e.otp = o,
            None if !o.is_empty() => e.note = format!("{}\nCode : {o}", &*e.note).trim().into(),
            None => {}
        }
        vus.insert((e.adresse.clone(), e.titre.clone(), e.nom.clone(), e.mot.clone())).then_some(e)
    })
    .collect())
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn firefox() {
        let t = "\"url\",\"username\",\"password\",\"httpRealm\",\"formActionOrigin\",\"guid\",\"timeCreated\",\"timeLastUsed\",\"timePasswordChanged\"\r\n\
                 \"https://www.exemple.fr\",\"moi\",\"a\"\"b,c é\",,\"\",\"{1}\",\"1\",\"1\",\"1\"\r\n\
                 \"chrome://FirefoxAccounts\",\"x\",\"y\",,,,,,\r\n";
        let e = lit(t).unwrap();
        assert_eq!(e.len(), 1);
        assert_eq!((e[0].titre.as_str(), e[0].nom.as_str(), &*e[0].mot), ("exemple.fr", "moi", "a\"b,c é"));
    }

    #[test]
    fn chrome_et_doubles() {
        let t = "name,url,username,password,note\nJeu,https://jeu.fr/,moi,secret ,\nJeu,https://jeu.fr/,moi,secret ,\nJeu,https://jeu.fr/,moi,autre,\"deux\nlignes\"\n";
        let e = lit(t).unwrap();
        assert_eq!(e.len(), 2);
        assert_eq!(&*e[0].mot, "secret ");
        assert_eq!(&*e[1].note, "deux\nlignes");
    }

    #[test]
    fn apple_bitwarden_et_codes() {
        let e = lit("Title,URL,Username,Password,Notes,OTPAuth\nA,https://a.fr,m,p,,otpauth://totp/A?secret=JBSWY3DPEHPK\n").unwrap();
        assert_eq!(&*e[0].otp, "otpauth://totp/A?secret=JBSWY3DPEHPK");
        let e = lit("folder,favorite,type,name,notes,fields,reprompt,login_uri,login_username,login_password,login_totp\n,,login,B,n,,0,https://b.fr,m,p,JBSW Y3DP EHPK\n").unwrap();
        assert_eq!((e[0].adresse.as_str(), &*e[0].otp), ("https://b.fr", "otpauth://totp/B?secret=JBSWY3DPEHPK&period=30&digits=6"));
    }

    #[test]
    fn autre_fichier() {
        assert!(lit("a,b\n1,2\n").is_err());
        assert!(lit("").is_err());
        assert!(lit("url,password").unwrap().is_empty());
    }
}
