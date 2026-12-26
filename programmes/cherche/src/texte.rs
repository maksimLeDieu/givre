//! Words: without accents and capitals, where they begin, how old a file is, and how the search box weighs a line.
use std::fmt::Write;

/// Adds one letter in lower case, without its accent.
fn plie_lettre(c: char, s: &mut String) {
    if c.is_ascii() { return s.push(c.to_ascii_lowercase()); }
    for c in c.to_lowercase() {
        s.push_str(match c {
            'à'..='å' | 'ā' | 'ă' | 'ą' => "a", 'æ' => "ae", 'ç' | 'ć'..='č' => "c", 'ď' | 'đ' | 'ð' => "d", 'è'..='ë' | 'ē'..='ě' => "e",
            'ĝ'..='ģ' => "g", 'ĥ'..='ħ' => "h", 'ì'..='ï' | 'ĩ'..='ı' => "i", 'ĵ' => "j", 'ķ' => "k", 'ĺ'..='ł' => "l", 'ñ' | 'ń'..='ŉ' => "n",
            'ò'..='ö' | 'ø' | 'ō'..='ő' => "o", 'œ' => "oe", 'ŕ'..='ř' => "r", 'ś'..='š' => "s", 'ß' => "ss", 'ţ'..='ŧ' => "t",
            'ù'..='ü' | 'ũ'..='ų' => "u", 'ŵ' => "w", 'ý' | 'ÿ' | 'ŷ' => "y", 'ź'..='ž' => "z",
            '\u{300}'..='\u{36f}' => "", '’' | '‘' => "'", '–' | '—' => "-", '…' => "...", '\u{a0}' | '\u{202f}' => " ",
            _ => { s.push(c); continue; }
        });
    }
}
/// Adds `nom` folded to `s`. `debut` gets the place of each beginning of a word: after a space or a dash, at a capital, between letters and digits.
pub fn plie_dans(nom: &str, s: &mut String, mut debut: impl FnMut(usize)) {
    let (mut avant, mut suite) = (' ', nom.chars().peekable());
    while let Some(c) = suite.next() {
        if matches!(c, '\u{300}'..='\u{36f}') { continue; } // an accent written apart (files from a Mac)
        let capitale = c.is_uppercase() && (avant.is_lowercase() || suite.peek().is_some_and(|n| n.is_lowercase()));
        if c.is_alphanumeric() && (!avant.is_alphanumeric() || capitale || c.is_numeric() != avant.is_numeric()) { debut(s.len()); }
        plie_lettre(c, s);
        avant = c;
    }
}
pub fn plie(t: &str) -> String { let mut s = String::with_capacity(t.len()); plie_dans(t, &mut s, |_| ()); s }
/// The words of a folded text.
pub fn mots(t: &str) -> impl Iterator<Item = &str> { t.split(|c: char| !c.is_alphanumeric()).filter(|m| !m.is_empty()) }

/// What was typed.
#[derive(Debug, Default)]
pub struct Demande { pub brut: String, pub texte: String, pub mots: Vec<String> }
const VIDES: &[&str] = &["de", "du", "des", "le", "la", "les", "un", "une", "et", "a", "au", "l", "d", "en", "mon", "ma", "mes", "the", "of"];
impl Demande {
    /// Nothing under two letters. « photo de vacances » does not ask for the word « de ».
    pub fn new(q: &str) -> Option<Self> {
        let brut = q.split_whitespace().collect::<Vec<_>>().join(" ");
        let texte = plie(&brut);
        if texte.chars().filter(|c| c.is_alphanumeric()).count() < 2 { return None; }
        let tous: Vec<String> = mots(&texte).map(String::from).collect();
        let utiles: Vec<String> = tous.iter().filter(|m| !VIDES.contains(&m.as_str())).cloned().collect();
        let mut mots = if utiles.iter().any(|m| m.len() > 1) { utiles } else { tous };
        mots.sort(); mots.dedup(); mots.sort_by_key(|m| std::cmp::Reverse(m.len())); mots.truncate(8);
        Some(Self { brut, texte, mots })
    }
    /// Every word begins a word of `phrase` (already folded).
    pub fn dans(&self, phrase: &str) -> bool { self.mots.iter().all(|m| mots(phrase).any(|p| p.starts_with(m.as_str()))) }
}

fn jour(t: i64) -> i64 {
    // SAFETY: localtime_r only writes into `tm`, which lives here.
    unsafe { let mut tm: libc::tm = std::mem::zeroed(); libc::localtime_r(&t, &mut tm); (t + tm.tm_gmtoff).div_euclid(86400) }
}
/// « hier », « il y a 3 semaines »
pub fn quand(date: i64, maintenant: i64) -> String {
    let n = jour(maintenant) - jour(date);
    let il = |n: i64, un: &str, plusieurs: &str| if n == 1 { format!("il y a {un}") } else { format!("il y a {n} {plusieurs}") };
    match n {
        ..=0 => "aujourd'hui".into(), 1 => "hier".into(), 2..=6 => il(n, "", "jours"), 7..=30 => il(n / 7, "une semaine", "semaines"),
        31..=364 => il(n / 30, "un mois", "mois").replace("12 mois", "11 mois"), _ => il(n / 365, "un an", "ans"),
    }
}

/// The weight that pop-launcher gives to a line (calculate_weight in its service/src/lib.rs), from 0 to 1. It decides the order of the whole list.
pub fn poids(nom: &str, detail: &str, cles: &[String], exec: &str, q: &str) -> f64 {
    let (nom, detail, exec, q) = (nom.to_ascii_lowercase(), detail.to_ascii_lowercase(), exec.to_ascii_lowercase(), q.to_ascii_lowercase());
    let net = |m: &str| m.trim_start_matches(|c: char| !c.is_alphanumeric()).to_string();
    if nom.split_ascii_whitespace().flat_map(|m| m.split('_')).any(|m| net(m).starts_with(&q)) { return 1.0; }
    let mut p = 0.0f64;
    if exec.contains(&q) { if exec.starts_with(&q) { return 1.0; } p = strsim::jaro_winkler(&q, &exec) - 0.1; }
    p = p.max(strsim::jaro_winkler(&nom, &q));
    for (i, m) in cles.iter().flat_map(|c| c.split_ascii_whitespace()).enumerate() {
        p = p.max((90 + 10usize.saturating_sub(i)) as f64 / 100. * (strsim::jaro_winkler(&q, &net(&m.to_ascii_lowercase())) - 0.1));
    }
    p.max(strsim::jaro_winkler(&detail, &q) * 0.9 - 0.1)
}
/// An invisible mark after the first letter of each word: without it any file that begins like what was typed would weigh as much as the application of that name.
pub fn discret(nom: &str) -> String {
    let (mut s, mut debut) = (String::with_capacity(nom.len() + 12), true);
    for c in nom.chars() {
        s.push(c);
        if c.is_ascii_whitespace() || c == '_' { debut = true; } else if debut && c.is_alphanumeric() { s.push('\u{2060}'); debut = false; }
    }
    s
}
/// Keywords that give our line number `rang` its weight: `haut` for the first one, a little less for each next. They are the only thing that pop-launcher lets a plugin choose.
pub fn cles(q: &str, haut: f64, rang: usize) -> Vec<String> {
    let mot = q.trim().replace(' ', "\u{a0}"); // it would cut the words apart
    let poids = |c: &[String]| poids("", "", c, "", q);
    let but = haut.min(poids(std::slice::from_ref(&mot))) - rang as f64 * 0.008;
    let mut meilleur = (0.0, vec![mot.clone()]);
    for longueur in 0..12 { // letters too many: the word looks less alike
        for avant in 0..=10 { // each word before it takes 1 % off
            let mut c = vec!["-".to_string(); avant]; c.push(format!("{mot}{}", "\u{2060}".repeat(longueur)));
            let p = poids(&c); if p <= but + 1e-9 && p > meilleur.0 { meilleur = (p, c); }
        }
        if but - meilleur.0 < 0.004 { break; }
    }
    meilleur.1
}
/// An address for a search engine.
pub fn adresse(q: &str) -> String {
    let mut s = String::from("https://duckduckgo.com/?q=");
    for b in q.bytes() { if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { s.push(b as char) } else { let _ = write!(s, "%{b:02X}"); } }
    s
}

#[cfg(test)]
mod essais {
    use super::*;
    fn debuts(t: &str) -> Vec<String> { let (mut s, mut d) = (String::new(), vec![]); plie_dans(t, &mut s, |i| d.push(i)); d.iter().map(|&i| mots(&s[i..]).next().unwrap().to_string()).collect() }
    #[test] fn sans_accents() {
        assert_eq!(plie("Éteindre l’ÉCRAN Œuvre à Noël ÇA"), "eteindre l'ecran oeuvre a noel ca");
        assert_eq!(plie("e\u{301}te\u{301}"), "ete"); // written apart
        assert_eq!(plie("Straße Łódź İstanbul"), "strasse lodz istanbul");
        assert_eq!(plie("Привет.txt"), "привет.txt");
    }
    #[test] fn debuts_de_mots() {
        assert_eq!(debuts("Photo de vacances.jpg"), ["photo", "de", "vacances", "jpg"]);
        assert_eq!(debuts("MaPhoto-de_Vacances"), ["maphoto", "photo", "de", "vacances"]);
        assert_eq!(debuts("PDFFactures"), ["pdffactures", "factures"]);
        assert_eq!(debuts("IMG2024"), ["img2024", "2024"]);
        assert_eq!(debuts("l'été"), ["l", "ete"]);
    }
    #[test] fn demandes() {
        assert!(Demande::new("a").is_none() && Demande::new("  é ").is_none() && Demande::new("?!").is_none());
        let d = Demande::new("  Photo de  VACANCES ").unwrap();
        assert_eq!((d.brut.as_str(), d.texte.as_str()), ("Photo de VACANCES", "photo de vacances"));
        assert_eq!(d.mots, ["vacances", "photo"]);
        assert_eq!(Demande::new("de").unwrap().mots, ["de"]);
        assert!(d.dans("mes vacances, photos") && !d.dans("vacances"));
    }
    #[test] fn ages() {
        let t = 1_800_000_000; let j = 86400;
        for (n, a) in [(0, "aujourd'hui"), (1, "hier"), (2, "il y a 2 jours"), (6, "il y a 6 jours"), (7, "il y a une semaine"), (15, "il y a 2 semaines"), (30, "il y a 4 semaines"),
            (31, "il y a un mois"), (75, "il y a 2 mois"), (364, "il y a 11 mois"), (365, "il y a un an"), (800, "il y a 2 ans"), (-3, "aujourd'hui")] { assert_eq!(quand(t - n * j, t), a, "{n}"); }
    }
    #[test] fn place_dans_la_liste() {
        let nous = |nom: &str, q: &str, r| poids(&discret(nom), "Documents, hier", &cles(q, 0.9, r), "\u{2060}", q);
        // before what only looks alike, after an application of that name
        assert!(nous("vacances.odt", "vac", 0) > poids("Vulkan Cube PP", "System - Vulkan cube rendering demo", &[], "vkcubepp", "vac"));
        assert_eq!(poids("Firefox", "", &[], "firefox %u", "fire"), 1.0);
        for (nom, q) in [("firefox.txt", "firefox"), ("Firefox", "firefox"), ("Photo de vacances.jpg", "vac"), ("ma_photo.png", "photo"), ("steam", "ste")] { let p = nous(nom, q, 0); assert!(p < 1.0 && p > 0.88, "{nom} {q} {p}"); }
        // our own order holds
        for q in ["vac", "ecran", "photo vac", "éteindre"] { for r in 0..4 { assert!(nous("zz.txt", q, r) > nous("yy.txt", q, r + 1) + 0.0005, "{q} {r}"); } }
        assert!(nous("zz.txt", "photo vac", 0) > 0.8);
        for but in [0.89, 0.85, 0.818, 0.79, 0.75] { for q in ["ecran", "te", "photo vac"] { let p = poids("", "", &cles(q, but, 0), "", q); assert!(p <= but + 1e-6 && p > but - 0.05, "{q} {but} {p}"); } }
    }
    #[test] fn adresses() { assert_eq!(adresse("été & hiver"), "https://duckduckgo.com/?q=%C3%A9t%C3%A9%20%26%20hiver"); }
}
