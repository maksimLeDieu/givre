//! What is not a file: settings pages, actions, games. A fixed table with the words that people really type.
use crate::texte::{Demande, plie, poids};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub enum Faire { Ouvre(PathBuf), Lance(Vec<String>), Appli(PathBuf), Mode(bool), DemandeCorbeille, VideCorbeille, Rien }
#[derive(Debug, Clone)]
pub struct Fixe { pub nom: String, pub detail: String, pub icone: String, pub faire: Faire, plis: String, mots: Vec<String>, jumeau: Option<usize> }
impl Fixe {
    pub fn new(nom: &str, detail: &str, icone: &str, mots: &str, faire: Faire) -> Self {
        Self { nom: nom.into(), detail: detail.into(), icone: icone.into(), faire, plis: plie(nom), mots: mots.split('|').map(plie).filter(|m| !m.is_empty()).collect(), jumeau: None }
    }
    /// 0: the name begins like this, 1: another name for it does, 2 and 3: every word begins one of their words.
    pub fn note(&self, d: &Demande) -> Option<u8> {
        if self.plis.starts_with(&d.texte) { return Some(0); }
        if self.mots.iter().any(|m| m.starts_with(&d.texte)) { return Some(1); }
        if d.texte.len() < 3 { return None; }
        if d.dans(&self.plis) { return Some(2); }
        (d.dans(&format!("{} {}", self.plis, self.mots.join(" ")))).then_some(3)
    }
}
fn lance(c: &[&str]) -> Faire { Faire::Lance(c.iter().map(|m| m.to_string()).collect()) }

/// An application of the menu, as the other plugin of the search box shows it.
#[derive(Debug, Default, Clone)]
pub struct Appli { pub id: String, pub chemin: PathBuf, pub nom: String, detail: String, icone: String, mots: Vec<String>, exec: String, plis: String }
impl Appli {
    #[cfg(test)]
    pub fn essai(id: &str, nom: &str) -> Self { Self { id: id.into(), nom: nom.into(), plis: plie(nom), ..Default::default() } }
    /// Its weight in the list for these words.
    pub fn poids(&self, q: &str) -> f64 { poids(&self.nom, &self.detail, &self.mots, &self.exec, q) }
    /// Its name begins with what was typed. The search box knows it too, but it stumbles on accents and gives « Écrans » a low weight for « ecran ».
    pub fn commence(&self, d: &Demande) -> bool { self.plis.starts_with(&d.texte) }
    /// It is really what was asked, not something that only looks alike.
    pub fn convient(&self, d: &Demande) -> bool { d.dans(&self.plis) || self.poids(&d.brut) >= 0.93 || d.texte.chars().count() >= 3 && self.mots.iter().any(|m| plie(m).starts_with(&d.texte)) }
}
fn lit_appli(chemin: &Path, id: String) -> Option<Appli> {
    let t = fs::read_to_string(chemin).ok()?;
    let mut a = Appli { id, chemin: chemin.into(), ..Default::default() };
    let (mut cache, mut cosmic, mut fr) = (false, false, [false; 3]);
    for l in t.lines().skip_while(|l| l.trim() != "[Desktop Entry]").skip(1).take_while(|l| !l.starts_with('[')) {
        let Some((c, v)) = l.split_once('=') else { continue };
        let v = v.trim();
        match c.trim() {
            "Name" if !fr[0] => a.nom = v.into(), "Name[fr]" => { a.nom = v.into(); fr[0] = true; }
            "Comment" if !fr[1] => a.detail = v.into(), "Comment[fr]" => { a.detail = v.into(); fr[1] = true; } // as our pop-launcher shows it, without "System - "
            "Keywords" if !fr[2] => a.mots = v.split(';').map(String::from).collect(), "Keywords[fr]" => { a.mots = v.split(';').map(String::from).collect(); fr[2] = true; }
            "Exec" => a.exec = v.into(), "Icon" => a.icone = v.into(), "NoDisplay" | "Hidden" => cache |= v == "true", "OnlyShowIn" => cosmic = v.split(';').any(|b| b == "COSMIC"), _ => {}
        }
    }
    a.plis = plie(&a.nom);
    (!a.nom.is_empty() && !a.exec.is_empty() && (!cache || cosmic)).then_some(a) // like pop-launcher: OnlyShowIn=COSMIC counts more than NoDisplay
}
pub fn applis() -> Vec<Appli> {
    let maison = std::env::var("XDG_DATA_HOME").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| format!("{}/.local/share", std::env::var("HOME").unwrap_or_default()));
    let reste = std::env::var("XDG_DATA_DIRS").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let (mut vus, mut l) = (HashSet::new(), vec![]);
    for d in std::iter::once(maison.as_str()).chain(reste.split(':')) {
        for e in fs::read_dir(Path::new(d).join("applications")).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            let Some(id) = n.strip_suffix(".desktop") else { continue };
            if vus.contains(id) { continue; }
            if let Some(a) = lit_appli(&e.path(), id.into()) { vus.insert(id.to_string()); l.push(a); }
        }
    }
    l
}

/// Words for the pages of COSMIC Settings that their own files do not have.
const PAGES: &[(&str, &str)] = &[
    ("Displays", "luminosité|résolution|moniteur|deuxième écran|hertz|fréquence|rafraîchissement|180 hz|échelle|taille du texte|zoom|lumière bleue|affichage|vrr"),
    ("Sound", "volume|micro|microphone|casque|écouteurs|haut-parleur|enceintes|audio|sortie audio|bruit"),
    ("Wired", "internet|ethernet|câble|connexion|adresse ip|dns"),
    ("Network", "internet|connexion|réseau"),
    ("Wireless", "wifi|sans fil"),
    ("Bluetooth", "manette|casque sans fil|appairer"),
    ("Keyboard", "raccourcis|touches|azerty|qwerty|disposition|langue du clavier|accents"),
    ("Mouse", "curseur|pointeur|molette|sensibilité|vitesse de la souris|clic gauche"),
    ("Wallpaper", "image de fond|arrière-plan|papier peint|fond du bureau|diaporama"),
    ("Appearance", "thème|couleurs|accent|police|arrondis|icônes|verre|transparence"),
    ("Power", "batterie|économie d'énergie|mise en veille automatique|éteindre l'écran|alimentation"),
    ("DateTime", "horloge|heure|date|fuseau horaire"),
    ("RegionLanguage", "langue|français|pays|format des dates"),
    ("Users", "compte|mot de passe|photo de profil|avatar|connexion automatique|utilisateur"),
    ("Notifications", "ne pas déranger|alertes|messages"),
    ("DefaultApps", "navigateur par défaut|ouvrir avec|logiciel par défaut"),
    ("StartupApps", "démarrage|au démarrage|lancement automatique|ouvrir au démarrage"),
    ("About", "version|nom du pc|informations du système|à propos|matériel"),
    ("Accessibility", "loupe|contraste|lecteur d'écran|daltonien|accessibilité|malvoyant"),
    ("Panel", "barre du haut|barre des tâches|barre"),
    ("Dock", "barre du bas|barre des tâches|icônes du bas"),
    ("Workspaces", "bureaux virtuels|espaces"),
    ("WindowManagement", "fenêtres|bordures|bouton réduire|touche windows"),
    ("LegacyApplications", "jeux flous|x11"),
    ("Vpn", "réseau privé"),
    ("Touchpad", "pavé tactile|gestes"),
];
/// Pages of Centre Givre (centre-givre --help).
const CENTRE: &[(&str, &str, &str)] = &[
    ("accueil", "État du PC", "vérifier le pc|santé du pc|problème|diagnostic|réparer"),
    ("pilotes", "Pilotes", "carte graphique|nvidia|amd|driver|drivers|gpu"),
    ("jeux", "Jeux et logiciels de jeu", "installer un jeu|fortnite|mode jeu"),
    ("bureautique", "Logiciels de bureautique", "suite bureautique|mail|e-mail|gmail|outlook|messagerie électronique|paint|photoshop"),
    ("developpement", "Logiciels de programmation", "programmer|développement|installer python"),
    ("ia", "Intelligence artificielle", "ia locale|modèles d'ia|ollama|chatbot"),
    ("internet", "Logiciels pour Internet", "installer un navigateur|chrome|messagerie"),
    ("outils", "Outils du système", "utilitaires"),
    ("performances", "Performances", "vitesse|accélérer|silence|ventilateur|mémoire|ram|optimiser|profil"),
    ("apropos", "À propos de Givre", "version de givre|nouveautés"),
];

/// Where the look of the desktop is kept: dark or light.
pub fn fichier_mode() -> PathBuf {
    let c = std::env::var("XDG_CONFIG_HOME").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| format!("{}/.config", std::env::var("HOME").unwrap_or_default()));
    PathBuf::from(c).join("cosmic/com.system76.CosmicTheme.Mode/v1/is_dark")
}
fn sombre() -> bool {
    [fichier_mode(), "/usr/share/cosmic/com.system76.CosmicTheme.Mode/v1/is_dark".into()].iter().find_map(|f| fs::read_to_string(f).ok()).is_none_or(|t| t.trim() != "false")
}
pub fn corbeille() -> usize {
    let c = std::env::var("XDG_DATA_HOME").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| format!("{}/.local/share", std::env::var("HOME").unwrap_or_default()));
    fs::read_dir(Path::new(&c).join("Trash/files")).map_or(0, |l| l.count())
}
pub fn elements(n: usize) -> String { match n { 0 => "Elle est déjà vide".into(), 1 => "1 élément dedans".into(), n => format!("{n} éléments dedans") } }

/// Settings and actions. `applis`: the applications that the search box already shows.
pub fn table(applis: &[Appli]) -> Vec<Fixe> {
    let mut l = vec![];
    let jumeau = |id: &str| applis.iter().position(|a| a.id == id);
    let mut action = |nom: &str, detail: &str, icone: &str, mots: &str, faire: Faire, appli: &str| { let mut f = Fixe::new(nom, detail, icone, mots, faire); f.jumeau = jumeau(appli); l.push(f); };
    // the window with the countdown of COSMIC asks before these three
    action("Éteindre le PC", "Une fenêtre demande de confirmer", "system-shutdown", "éteindre l'ordinateur|arrêter le pc|arrêt|extinction|shutdown|couper le pc|fermer le pc", lance(&["cosmic-osd", "shutdown"]), "");
    action("Redémarrer le PC", "Une fenêtre demande de confirmer", "system-reboot", "relancer le pc|reboot|restart|redémarrage", lance(&["cosmic-osd", "restart"]), "");
    action("Se déconnecter", "Une fenêtre demande de confirmer", "system-log-out", "déconnexion|fermer la session|quitter la session|changer d'utilisateur|logout", lance(&["cosmic-osd", "log-out"]), "");
    action("Verrouiller l'écran", "Il faudra ton mot de passe pour revenir", "system-lock-screen", "bloquer le pc|verrouillage|lock|cadenas", lance(&["loginctl", "lock-session"]), "");
    action("Mettre en veille", "Tout reste ouvert, le PC dort", "system-suspend", "veille|dormir|suspendre|sleep", lance(&["systemctl", "suspend"]), "");
    action("Chercher les mises à jour", "Centre Givre", "system-software-update", "mises à jour|mettre à jour|maj|update|mise à jour de givre", lance(&["centre-givre", "--page", "maj"]), "");
    let s = sombre();
    action(if s { "Passer en mode clair" } else { "Passer en mode sombre" }, "Change les couleurs de tout le bureau", "preferences-desktop-theme", "mode sombre|mode clair|mode nuit|mode jour|sombre|clair|thème sombre|thème clair|dark|light", Faire::Mode(!s), "");
    action("Couper ou remettre le son", "Pour tout le PC", "multimedia-volume-control", "muet|mute|silence|plus de son|remettre le son|couper le volume", lance(&["wpctl", "set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"]), "");
    action("Faire une capture d'écran", "Toute l'image, une fenêtre ou une zone", "com.system76.CosmicScreenshot", "screenshot|photo de l'écran|capturer|imprimer l'écran|impr écran", lance(&["cosmic-screenshot"]), "com.system76.CosmicScreenshot");
    action("Filmer l'écran", "Avec le son du PC", "media-record", "enregistrer une vidéo|vidéo de l'écran|enregistrer l'écran|clip|record", lance(&["/usr/share/givre/bin/givre-enregistre"]), "org.givre.Enregistre");
    action("Vider la corbeille", "", "user-trash-full", "corbeille|poubelle|supprimer pour toujours|trash", Faire::DemandeCorbeille, "");
    action("Importer de Windows", "Tes documents, photos et vidéos", "org.givre.Importe", "récupérer mes fichiers|transférer|copier depuis windows|migrer|fichiers windows", lance(&["givre-importe"]), "org.givre.Importe");
    for (page, nom, mots) in CENTRE { l.push(Fixe::new(nom, "Centre Givre", "org.givre.Centre", mots, lance(&["centre-givre", "--page", page]))); }
    for (i, a) in applis.iter().enumerate() {
        let Some(page) = a.id.strip_prefix("com.system76.CosmicSettings.") else { continue };
        let Some((_, mots)) = PAGES.iter().find(|p| p.0 == page) else { continue };
        let mut f = Fixe::new(if page == "Accessibility" { "Accessibilité" } else { &a.nom }, "Paramètres", &a.icone, mots, Faire::Appli(a.chemin.clone()));
        f.jumeau = Some(i); l.push(f);
    }
    l
}
/// The lines of this table that fit, best first. What the search box already shows near the top is not said twice.
pub fn cherche<'a>(liste: &'a [Fixe], applis: &[Appli], d: &Demande) -> Vec<(u8, &'a Fixe)> {
    let double = |f: &Fixe| f.jumeau.is_some_and(|a| applis[a].commence(d) || applis[a].poids(&d.brut) >= 0.84);
    let mut l: Vec<_> = liste.iter().filter_map(|f| Some((f.note(d)?, f))).filter(|(_, f)| !double(f)).collect();
    l.sort_by_key(|(n, _)| *n); l
}

/// What Steam, Prism Launcher and Heroic have installed.
pub fn jeux(maison: &Path) -> Vec<Fixe> {
    let mut l = vec![]; let mut vus = HashSet::new();
    let mut steams = vec![];
    for s in [".local/share/Steam", ".steam/steam", ".var/app/com.valvesoftware.Steam/.local/share/Steam"] {
        let Ok(s) = fs::canonicalize(maison.join(s)) else { continue };
        if steams.contains(&s) { continue; }
        let mut dossiers = vec![s.clone()];
        if let Ok(t) = fs::read_to_string(s.join("steamapps/libraryfolders.vdf")) { for c in valeurs(&t, "path") { let c = PathBuf::from(c); if !dossiers.contains(&c) { dossiers.push(c); } } }
        for d in dossiers {
            for e in fs::read_dir(d.join("steamapps")).into_iter().flatten().flatten() {
                let n = e.file_name(); let n = n.to_string_lossy();
                if !(n.starts_with("appmanifest_") && n.ends_with(".acf")) { continue; }
                let Some((id, nom)) = fs::read_to_string(e.path()).ok().and_then(|t| jeu_steam(&t)) else { continue };
                if !vus.insert(format!("steam{id}")) { continue; }
                let icone = [format!("appcache/librarycache/{id}_icon.jpg"), format!("appcache/librarycache/{id}/icon.jpg")].iter().map(|i| s.join(i)).find(|i| i.exists()).map_or("steam".into(), |i| i.display().to_string());
                l.push(Fixe::new(&nom, "Jeu Steam", &icone, "", lance(&["steam", &format!("steam://rungameid/{id}")])));
            }
        }
        steams.push(s);
    }
    for p in [".local/share/PrismLauncher", ".var/app/org.prismlauncher.PrismLauncher/data/PrismLauncher"] {
        let p = maison.join(p);
        let ailleurs = fs::read_to_string(p.join("prismlauncher.cfg")).ok().and_then(|t| cle(&t, "InstanceDir")).unwrap_or("instances".into());
        for e in fs::read_dir(p.join(ailleurs)).into_iter().flatten().flatten() {
            let Ok(t) = fs::read_to_string(e.path().join("instance.cfg")) else { continue };
            let id = e.file_name().to_string_lossy().into_owned();
            let nom = cle(&t, "name").unwrap_or_else(|| id.clone());
            if !vus.insert(format!("prism{id}")) { continue; }
            l.push(Fixe::new(&nom, "Minecraft, Prism Launcher", "org.prismlauncher.PrismLauncher", "minecraft", lance(&["prismlauncher", "--launch", &id])));
        }
    }
    for h in [".config/heroic/legendaryConfig/legendary/installed.json", ".var/app/com.heroicgameslauncher.hgl/config/heroic/legendaryConfig/legendary/installed.json"] {
        let Some(serde_json::Value::Object(t)) = fs::read_to_string(maison.join(h)).ok().and_then(|t| serde_json::from_str(&t).ok()) else { continue };
        for (id, j) in t {
            let Some(nom) = j["title"].as_str() else { continue };
            if j["is_dlc"].as_bool() == Some(true) || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') || !vus.insert(format!("epic{id}")) { continue; }
            l.push(Fixe::new(nom, "Jeu Epic, avec Heroic", "com.heroicgameslauncher.hgl", "", lance(&["xdg-open", &format!("heroic://launch/legendary/{id}")])));
        }
    }
    l
}
/// The values of a key in a file of Valve: "path"  "/mnt/jeux"
fn valeurs(t: &str, cle: &str) -> Vec<String> {
    t.lines().filter_map(|l| { let mut m = l.trim().split('"'); (m.next()? == "" && m.next()?.eq_ignore_ascii_case(cle)).then_some(())?; m.next()?; let r = m.collect::<Vec<_>>().join("\""); Some(r.strip_suffix('"')?.replace("\\\\", "\\").replace("\\\"", "\"")) }).collect()
}
fn jeu_steam(t: &str) -> Option<(u32, String)> {
    let id: u32 = valeurs(t, "appid").first()?.parse().ok()?;
    let nom = valeurs(t, "name").into_iter().next().filter(|n| !n.is_empty())?;
    let outil = ["Proton ", "Proton-", "Steam Linux Runtime", "Steamworks Common", "SteamVR"].iter().any(|o| nom.starts_with(o));
    let installe = valeurs(t, "StateFlags").first().and_then(|f| f.parse::<u32>().ok()).is_none_or(|f| f & 4 != 0);
    (!outil && installe).then_some((id, nom))
}
fn cle(t: &str, c: &str) -> Option<String> { t.lines().find_map(|l| l.split_once('=').filter(|(k, _)| k.trim() == c).map(|(_, v)| v.trim().trim_matches('"').to_string())).filter(|v| !v.is_empty()) }

#[cfg(test)]
mod essais {
    use super::*;
    fn trouve(q: &str) -> Vec<String> { let d = Demande::new(q).unwrap(); cherche(&table(&[]), &[], &d).iter().map(|(_, f)| f.nom.clone()).collect() }
    #[test] fn mots_de_tous_les_jours() {
        for (q, n) in [("eteindre", "Éteindre le PC"), ("ÉTEINDRE", "Éteindre le PC"), ("arreter", "Éteindre le PC"), ("reboot", "Redémarrer le PC"), ("redem", "Redémarrer le PC"), ("veille", "Mettre en veille"),
            ("mettre en veille", "Mettre en veille"), ("deconnecter", "Se déconnecter"), ("verrouiller", "Verrouiller l'écran"), ("maj", "Chercher les mises à jour"), ("mise a jour", "Chercher les mises à jour"), ("couper son", "Couper ou remettre le son"), ("muet", "Couper ou remettre le son"),
            ("filmer", "Filmer l'écran"), ("corbeille", "Vider la corbeille"), ("vider", "Vider la corbeille"), ("importer", "Importer de Windows"), ("pilote", "Pilotes"), ("carte graphique", "Pilotes"), ("screenshot", "Faire une capture d'écran"), ("dark", trouve("dark").first().unwrap())] {
            assert_eq!(trouve(q).first().map(String::as_str), Some(n), "{q}");
        }
        assert!(trouve("vac").is_empty() && trouve("facture").is_empty() && trouve("zzz").is_empty() && trouve("eteindre zzz").is_empty());
    }
    #[test] fn steam() {
        let t = "\"AppState\"\n{\n\t\"appid\"\t\t\"570\"\n\t\"universe\"\t\t\"1\"\n\t\"name\"\t\t\"Le Jeu \\\"d'Hiver\\\"\"\n\t\"StateFlags\"\t\t\"4\"\n}\n";
        assert_eq!(jeu_steam(t), Some((570, "Le Jeu \"d'Hiver\"".into())));
        assert_eq!(jeu_steam(&t.replace("\"4\"", "\"1026\"")), None); // still coming
        assert_eq!(jeu_steam(&t.replace("Le Jeu", "Proton 10.0 Le Jeu")), None);
        assert_eq!(jeu_steam("\"name\" \"x\""), None); assert_eq!(jeu_steam("rien"), None);
        assert_eq!(valeurs("\"libraryfolders\"\n{\n \"0\"\n {\n  \"path\"  \"/mnt/Mes jeux\"\n", "path"), ["/mnt/Mes jeux"]);
        assert_eq!(cle("[General]\nname=Mon monde = le meilleur\niconKey=x", "name").as_deref(), Some("Mon monde = le meilleur"));
    }
    #[test] fn bibliotheques() {
        let m = std::env::temp_dir().join(format!("cherche-jeux-{}", std::process::id())); let _ = fs::remove_dir_all(&m);
        let ecrit = |c: &str, t: &str| { let c = m.join(c); fs::create_dir_all(c.parent().unwrap()).unwrap(); fs::write(c, t).unwrap(); };
        ecrit(".local/share/Steam/steamapps/libraryfolders.vdf", &format!("\"0\"\n{{\n\"path\" \"{}\"\n}}\n", m.join("disque").display()));
        ecrit(".local/share/Steam/steamapps/appmanifest_10.acf", "\"appid\" \"10\"\n\"name\" \"Neige\"\n\"StateFlags\" \"4\"");
        ecrit("disque/steamapps/appmanifest_20.acf", "\"appid\" \"20\"\n\"name\" \"Glace\"\n\"StateFlags\" \"4\"");
        ecrit(".local/share/PrismLauncher/instances/1.21 (2)/instance.cfg", "[General]\nname=Survie à deux\n");
        ecrit(".config/heroic/legendaryConfig/legendary/installed.json", "{\"Fjord\":{\"title\":\"Le Fjord\"},\"a;b\":{\"title\":\"non\"}}");
        std::os::unix::fs::symlink(m.join(".local/share/Steam"), { fs::create_dir_all(m.join(".steam")).unwrap(); m.join(".steam/steam") }).unwrap();
        let mut l: Vec<_> = jeux(&m).into_iter().map(|j| (j.nom, match j.faire { Faire::Lance(c) => c.join(" "), _ => panic!() })).collect(); l.sort();
        let _ = fs::remove_dir_all(&m);
        assert_eq!(l, [("Glace", "steam steam://rungameid/20"), ("Le Fjord", "xdg-open heroic://launch/legendary/Fjord"), ("Neige", "steam steam://rungameid/10"), ("Survie à deux", "prismlauncher --launch 1.21 (2)")].map(|(a, b)| (a.to_string(), b.to_string())));
    }
}
