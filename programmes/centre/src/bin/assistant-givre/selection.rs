//! Le texte sélectionné dans un autre programme : le lire, le reconnaître, mettre la réponse à sa place.

use serde::{Deserialize, Serialize};
use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Au-delà, le texte est coupé, et la fenêtre le dit.
pub const MAXI: usize = 20_000;
/// Un programme bloqué ne doit pas retenir la fenêtre.
const DELAI: Duration = Duration::from_millis(2500);
/// Marque ce que transmet `--selection` à la fenêtre déjà ouverte, pour le distinguer d'une question.
const SIGNE: &str = "givre-selection:";
/// Du texte simple seulement, le plus sûr d'abord : jamais une image, ni le code d'une page web.
const GENRES: [&str; 5] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "TEXT", "STRING"];

/// Ce que la personne avait sous la main en appuyant sur les touches.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct Prise {
    pub choisi: Option<Extrait>,
    /// Le dernier texte copié, quand c'en est un autre : des programmes ne disent pas ce qui est sélectionné chez eux
    /// (l'éditeur de texte de COSMIC par exemple), là il faut copier.
    pub copie: Option<Extrait>,
    /// La fenêtre de cette sélection : la réponse n'est collée que dans celle-là.
    #[serde(default)]
    pub fenetre: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct Extrait {
    pub texte: String,
    /// La suite du texte n'est pas là.
    pub coupe: bool,
}

impl Prise {
    pub fn lire() -> Self {
        let fin = Instant::now() + DELAI;
        let fenetre = colleur()
            .and_then(|c| commande(Command::new(c).arg("--active"), fin))
            .map(|n| String::from_utf8_lossy(&n).trim().to_owned())
            .filter(|n| !n.is_empty());
        // Le programme actif d'abord : la sélection partagée peut dater d'un autre programme, une heure plus tôt.
        let choisi = Extrait::demander(fin).or_else(|| Extrait::lire(&["--primary"], fin));
        let copie = Extrait::lire(&[], fin).filter(|c| choisi.as_ref().is_none_or(|x| x.texte.trim() != c.texte.trim()));
        Self { choisi, copie, fenetre }
    }

    pub fn emballer(&self) -> String {
        format!("{SIGNE}{}", serde_json::to_string(self).unwrap_or_default())
    }

    pub fn deballer(t: &str) -> Option<Self> {
        serde_json::from_str(t.strip_prefix(SIGNE)?).ok()
    }
}

impl Extrait {
    fn lire(source: &[&str], fin: Instant) -> Option<Self> {
        let types = wl_paste(source, &["--list-types"], fin)?;
        let types = String::from_utf8_lossy(&types).into_owned();
        // Un gestionnaire de mots de passe demande de ne pas montrer ce qu'il copie.
        if types.contains("passwordManagerHint") {
            return None;
        }
        let genre = GENRES.iter().find(|g| types.lines().any(|t| t.trim() == **g))?;
        let octets = wl_paste(source, &["--no-newline", "--type", genre], fin)?;
        Self::nouveau(&String::from_utf8_lossy(&octets))
    }

    /// Demande au programme actif de copier ce qu'il a de sélectionné. Notre fenêtre n'est pas encore ouverte.
    fn demander(fin: Instant) -> Option<Self> {
        let octets = commande(Command::new(crate::dialogue::moteur()).arg("--copie"), fin)?;
        Self::nouveau(&String::from_utf8_lossy(&octets))
    }

    pub fn nouveau(texte: &str) -> Option<Self> {
        let texte = texte.replace("\r\n", "\n").replace('\0', "");
        if texte.trim().is_empty() {
            return None;
        }
        let fin = texte.char_indices().nth(MAXI).map(|(i, _)| i);
        Some(Self { coupe: fin.is_some(), texte: texte[..fin.unwrap_or(texte.len())].to_owned() })
    }

    /// Le début, pour trois lignes au plus : d'un seul tenant, ou ligne par ligne pour du code.
    pub fn apercu(&self) -> String {
        if !self.code() {
            return self.texte.split_whitespace().take(120).collect::<Vec<_>>().join(" ");
        }
        let mut lignes = self.texte.lines().filter(|l| !l.trim().is_empty());
        let debut = lignes.by_ref().take(3).map(|l| {
            let court = l.trim_end().chars().take(72).collect::<String>();
            if court.len() < l.trim_end().len() { court + "…" } else { court }
        });
        let debut = debut.collect::<Vec<_>>().join("\n");
        if lignes.next().is_some() { debut + " …" } else { debut }
    }

    pub fn compte(&self) -> String {
        let n = self.texte.split_whitespace().count();
        let mots = match n {
            0 | 1 => "1 mot".to_owned(),
            n if n < 1000 => format!("{n} mots"),
            n => format!("{} {:03} mots", n / 1000, n % 1000),
        };
        if self.coupe {
            return format!("{mots} · Texte trop long : seulement les 20 000 premiers caractères");
        }
        mots
    }

    /// Une ligne pour la discussion.
    pub fn citation(&self) -> String {
        let ligne = self.texte.split_whitespace().collect::<Vec<_>>().join(" ");
        if ligne.chars().count() <= 140 {
            return ligne;
        }
        ligne.chars().take(139).collect::<String>().trim_end().to_owned() + "…"
    }

    /// Les blancs autour du texte : sans eux, la ligne suivante se collerait à la réponse.
    pub fn autour(&self) -> (String, String) {
        let t = &self.texte;
        let debut = t.len() - t.trim_start().len();
        (t[..debut].to_owned(), t[t.trim_end().len()..].to_owned())
    }

    /// Compte les petits mots propres à chaque langue. Dans le doute, la traduction va vers le français.
    pub fn francais(&self) -> bool {
        const FR: &str = " les des du une et est dans pour pas avec nous vous je tu il elle ils elles ce cette ces sur au aux qui mais ou où être leur mes ton ta mon ma nos vos merci bonjour bonsoir salut très plus fait tout tous bien oui non si comme quand donc ça moi toi lui sont suis ai as ont avait ";
        const AUTRES: [&str; 4] = [
            " the of and to is that for it you with are this be was have not by from we your they will can has i my hello thanks please what how in at ",
            " el los las una y es por con para del no su al lo como más pero muy hola gracias está esta son ",
            " il di che è per non sono della gli con un una si ma come anche ciao grazie questo questa ",
            " der die und das ist nicht ein eine zu den mit auf für von ich sie wir hallo danke bitte ",
        ];
        const ELISIONS: [&str; 9] = ["l", "d", "j", "n", "c", "s", "m", "t", "qu"];
        let bas = self.texte.to_lowercase().replace('’', "'");
        let mut fr = 0;
        let mut autres = [0; 4];
        for mot in bas.split(|c: char| !c.is_alphanumeric() && c != '\'').take(2000) {
            if mot.split_once('\'').is_some_and(|(a, b)| ELISIONS.contains(&a) && b.len() > 1) {
                fr += 1;
            }
            let cherche = format!(" {} ", mot.trim_matches('\''));
            if cherche.len() > 2 {
                fr += usize::from(FR.contains(&cherche));
                for (n, l) in autres.iter_mut().zip(AUTRES) {
                    *n += usize::from(l.contains(&cherche));
                }
            }
        }
        let plus = autres.into_iter().max().unwrap_or(0);
        fr > plus || (fr == plus && bas.contains(['ç', 'œ', 'ê', 'è', 'à', 'ù']))
    }

    /// Du code, ou un message d'erreur.
    pub fn code(&self) -> bool {
        const ERREURS: [&str; 25] = [
            "error:", "erreur :", "erreur:", "error[", "exception", "traceback", "segmentation fault",
            "panicked at", "fatal:", "failed to", "cannot find", "is not defined", "undefined reference",
            "command not found", "commande introuvable", "no such file", "aucun fichier ou dossier",
            "permission denied", "permission non accordée", "syntaxerror", "typeerror", "errno",
            "code d'erreur", "error code", "unexpected token",
        ];
        const SIGNES: [&str; 26] = [
            "();", ");\n", "{\n", "}\n", "=>", "->", " == ", " != ", "&&", "||", "::", "</", "/>", "def ",
            "fn ", "#include", "function ", "const ", "print(", "println", "console.log", "return ",
            "import ", "self.", "sudo ", " = ",
        ];
        let bas = self.texte.to_lowercase() + "\n";
        ERREURS.iter().any(|e| bas.contains(e)) || SIGNES.iter().filter(|s| bas.contains(**s)).count() > 2
    }
}

fn wl_paste(source: &[&str], suite: &[&str], fin: Instant) -> Option<Vec<u8>> {
    commande(Command::new("wl-paste").args(source).args(suite), fin)
}

/// Le temps est compté, et un très long texte n'est pas lu jusqu'au bout.
fn commande(commande: &mut Command, fin: Instant) -> Option<Vec<u8>> {
    let mut enfant = commande
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let sortie = enfant.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut lu = Vec::new();
        let _ = sortie.take(MAXI as u64 * 4 + 4).read_to_end(&mut lu);
        let _ = tx.send(lu);
    });
    let lu = rx.recv_timeout(fin.saturating_duration_since(Instant::now())).ok();
    let _ = enfant.kill();
    let _ = enfant.wait();
    lu.filter(|l| !l.is_empty())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tache {
    Expliquer,
    Traduire,
    Resumer,
    Corriger,
    Repondre,
    Erreur,
}

impl Tache {
    pub const TOUTES: [Self; 6] =
        [Self::Expliquer, Self::Traduire, Self::Resumer, Self::Corriger, Self::Repondre, Self::Erreur];

    /// Le nom que connaît le moteur.
    pub fn cle(self) -> &'static str {
        match self {
            Self::Expliquer => "expliquer",
            Self::Traduire => "traduire",
            Self::Resumer => "resumer",
            Self::Corriger => "corriger",
            Self::Repondre => "repondre",
            Self::Erreur => "erreur",
        }
    }

    pub fn nom(self) -> &'static str {
        match self {
            Self::Expliquer => "Expliquer",
            Self::Traduire => "Traduire",
            Self::Resumer => "Résumer",
            Self::Corriger => "Corriger",
            Self::Repondre => "Répondre",
            Self::Erreur => "Trouver l'erreur",
        }
    }

    pub fn aide(self, francais: bool) -> &'static str {
        match self {
            Self::Expliquer => "Dire ce que ça veut dire, avec des mots simples",
            Self::Traduire if francais => "Traduire en anglais",
            Self::Traduire => "Traduire en français",
            Self::Resumer => "Garder l'essentiel, en français",
            Self::Corriger => "Corriger les fautes, sans changer tes mots",
            Self::Repondre => "Écrire une réponse polie, dans la langue du texte",
            Self::Erreur => "Trouver ce qui ne va pas, et comment le réparer",
        }
    }

    /// Ce que la personne demande, dans la discussion.
    pub fn phrase(self, francais: bool) -> &'static str {
        match self {
            Self::Expliquer => "Explique-moi ce texte",
            Self::Traduire if francais => "Traduis ce texte en anglais",
            Self::Traduire => "Traduis ce texte en français",
            Self::Resumer => "Résume ce texte",
            Self::Corriger => "Corrige ce texte",
            Self::Repondre => "Écris une réponse à ce texte",
            Self::Erreur => "Trouve l'erreur",
        }
    }

    /// La réponse est un texte qui peut prendre la place de la sélection.
    pub fn remet(self) -> bool {
        matches!(self, Self::Traduire | Self::Corriger | Self::Repondre)
    }

    /// La touche 1 à 6. Sur un clavier français, la même touche sans Maj écrit un signe : il compte aussi, sauf « é »,
    /// qui commence trop de questions.
    pub fn touche(saisie: &str, nombre: usize) -> Option<Self> {
        let rang = match saisie {
            "1" | "&" => 0,
            "2" => 1,
            "3" | "\"" => 2,
            "4" | "'" => 3,
            "5" | "(" => 4,
            "6" | "-" => 5,
            _ => return None,
        };
        Self::TOUTES[..nombre].get(rang).copied()
    }
}

/// Le programme qui colle dans la fenêtre active. Il est cherché avant de cacher la nôtre.
pub fn colleur() -> Option<std::path::PathBuf> {
    let chemin = std::env::var_os("PATH")?;
    std::env::split_paths(&chemin)
        .chain([std::path::PathBuf::from("/usr/share/givre/bin")])
        .map(|d| d.join("givre-colle"))
        .find(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(t: &str) -> Extrait {
        Extrait::nouveau(t).unwrap()
    }

    #[test]
    fn coupe_les_longs_textes_sans_casser_une_lettre() {
        assert!(Extrait::nouveau(" \n\t").is_none());
        let long = e(&"é".repeat(MAXI + 1));
        assert!(long.coupe && long.texte.chars().count() == MAXI);
        assert!(long.compte().contains("20 000"));
        let juste = e(&"é".repeat(MAXI));
        assert!(!juste.coupe);
        assert_eq!(e(&"mot ".repeat(1204)).compte(), "1 204 mots");
        assert_eq!(e("a\r\nb").texte, "a\nb");
    }

    #[test]
    fn garde_les_blancs_autour() {
        assert_eq!(e("  Salut.\n\n").autour(), ("  ".into(), "\n\n".into()));
        assert_eq!(e("Salut").autour(), (String::new(), String::new()));
    }

    #[test]
    fn reconnait_le_francais() {
        for t in ["Bonjour, je vous écris pour la réunion.", "L'erreur vient d'ici", "C’est où ?", "Reçu", "Merci !"] {
            assert!(e(t).francais(), "{t}");
        }
        for t in ["The cat is on the table.", "I don't know", "Hola, el gato es de la casa", "Hallo, wie geht es dir? Das ist gut.", "Ciao, come stai? Non lo so.", "x = 3", "Meeting"] {
            assert!(!e(t).francais(), "{t}");
        }
    }

    #[test]
    fn reconnait_le_code_et_les_erreurs() {
        for t in ["error: could not compile `a`", "def f(x):\n    return x == 1\nprint(f(2))", "bash: foo: command not found", "fn main() {\n    println!(\"a\");\n}"] {
            assert!(e(t).code(), "{t}");
        }
        for t in ["J'ai fait une erreur hier, désolé.", "Bonjour, voici la liste -> pain, lait.", "The function of the heart is to pump blood."] {
            assert!(!e(t).code(), "{t}");
        }
    }

    #[test]
    fn touches_des_deux_claviers() {
        assert_eq!(Tache::touche("1", 5), Some(Tache::Expliquer));
        assert_eq!(Tache::touche("&", 5), Some(Tache::Expliquer));
        assert_eq!(Tache::touche("6", 6), Some(Tache::Erreur));
        for non in ["6", "-", "é", "12", "q", ""] {
            assert_eq!(Tache::touche(non, 5), None, "{non}");
        }
    }

    #[test]
    fn passe_d_une_fenetre_a_l_autre() {
        let p = Prise { choisi: Some(e("« a »\n\"b\"")), copie: None, fenetre: Some("f3".into()) };
        assert_eq!(Prise::deballer(&p.emballer()), Some(p));
        assert_eq!(Prise::deballer("Quelle heure est-il ?"), None);
    }
}
