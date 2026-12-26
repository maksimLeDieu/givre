//! givre-cherche: files, settings, actions and games in the search box. pop-launcher starts it (plugin.ron) and talks to it with one JSON per line.
mod fixe;
mod index;
mod texte;
use fixe::{Appli, Faire, Fixe};
use index::{Index, Regle, Trouve};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::ffi::OsString;
use std::io::{BufRead, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::time::{Duration, Instant, SystemTime};
use std::{fs, thread};
use texte::{Demande, plie};

const LIGNES: usize = 5; // of ours for one question
const QUESTION: &str = "Vider la corbeille ?";

#[derive(Default)]
struct Savoir { applis: Vec<Appli>, table: Vec<Fixe>, jeux: Vec<Fixe> }
#[derive(Default)]
struct Partage {
    maison: PathBuf, index: Mutex<Arc<Index>>, ailleurs: Mutex<Vec<Arc<Index>>>, savoir: Mutex<Arc<Savoir>>,
    tour: AtomicU64, // goes up at each new question: the search that runs for an older one stops
    marche: AtomicBool, marche_ailleurs: AtomicBool, quand: Mutex<[Option<Instant>; 3]>,
}
/// A thread that panicked must not lock the others out.
fn pris<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }
struct Occupe<'a>(&'a AtomicBool);
impl Drop for Occupe<'_> { fn drop(&mut self) { self.0.store(false, SeqCst); } }

/// The calling thread only takes what nobody else wants, processor and disk.
fn doucement() {
    // SAFETY: plain system calls on the calling thread.
    unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, 19); libc::syscall(libc::SYS_ioprio_set, 1, 0, 3 << 13); }
}
/// Other disks and shares mounted inside the home folder. They may be slow or gone, so they are read apart. An open lock (gocryptfs) is nobody's business.
fn montages(maison: &Path) -> Vec<PathBuf> {
    fs::read_to_string("/proc/self/mountinfo").unwrap_or_default().lines().filter_map(|l| {
        let c = PathBuf::from(sans_octal(l.split(' ').nth(4)?));
        let d = c.strip_prefix(maison).ok()?;
        (c != maison && !d.components().any(|p| p.as_os_str().as_encoded_bytes().starts_with(b".")) && !l.contains("gocryptfs")).then_some(c)
    }).collect()
}
fn sans_octal(t: &str) -> String { t.replace("\\040", " ").replace("\\011", "\t").replace("\\134", "\\") }

/// Brings what we know up to date in the background: at the start, then when the search box is used again.
fn rafraichit(p: &Arc<Partage>) {
    let mut q = pris(&p.quand);
    let vieux = |t: Option<Instant>, s: u64| t.is_none_or(|t| t.elapsed() > Duration::from_secs(s));
    if vieux(q[0], 15) && !p.marche.swap(true, SeqCst) {
        q[0] = Some(Instant::now());
        let entier = vieux(q[1], 3600); // a file that is only rewritten does not change its folder: every hour, all the dates are read again
        if entier { q[1] = q[0]; }
        let p = p.clone();
        thread::spawn(move || {
            let _fin = Occupe(&p.marche); doucement();
            let applis = fixe::applis(); let table = fixe::table(&applis); let jeux = fixe::jeux(&p.maison);
            *pris(&p.savoir) = Arc::new(Savoir { applis, table, jeux });
            let mut montes = montages(&p.maison); montes.push(p.maison.join("Fichiers Windows"));
            let avant = pris(&p.index).clone();
            let x = Index::parcourt(&p.maison, (!entier && avant.len() > 0).then_some(&*avant), &Regle { windows: false, montes }, &|_| false);
            *pris(&p.index) = Arc::new(x);
            drop(avant);
            // SAFETY: gives the memory of the old list back to the system.
            unsafe { libc::malloc_trim(0); }
        });
    }
    if vieux(q[2], 600) && !p.marche_ailleurs.swap(true, SeqCst) { // still set when a share does not answer: then it is left alone
        q[2] = Some(Instant::now());
        let p = p.clone();
        thread::spawn(move || {
            let _fin = Occupe(&p.marche_ailleurs); doucement();
            let w = p.maison.join("Fichiers Windows");
            let mut lieux: Vec<_> = montages(&p.maison).into_iter().filter(|m| !m.starts_with(&w)).collect(); lieux.push(w);
            let avant = pris(&p.ailleurs).clone(); let mut l = vec![];
            for lieu in lieux {
                let debut = Instant::now();
                let x = Index::parcourt(&lieu, avant.iter().find(|a| a.racine == lieu).map(|a| &**a), &Regle { windows: true, montes: vec![] }, &|n| n > 200_000 || debut.elapsed() > Duration::from_secs(120));
                if x.len() > 0 { l.push(Arc::new(x)); }
            }
            *pris(&p.ailleurs) = l;
        });
    }
}

/// One line of the list. `dossier`: where a file is, for « Ouvrir le dossier ».
#[derive(Debug, Clone)]
struct Ligne { nom: String, detail: String, icone: String, faire: Faire, dossier: Option<PathBuf> }
impl From<&Fixe> for Ligne { fn from(f: &Fixe) -> Self { let detail = if f.faire == Faire::DemandeCorbeille { fixe::elements(fixe::corbeille()) } else { f.detail.clone() }; Ligne { nom: f.nom.clone(), detail, icone: f.icone.clone(), faire: f.faire.clone(), dossier: None } } }
fn ligne(nom: String, detail: &str, icone: &str, faire: Faire) -> Ligne { Ligne { nom, detail: detail.into(), icone: icone.into(), faire, dossier: None } }
fn court(t: &str) -> String { if t.chars().count() > 48 { t.chars().take(47).collect::<String>() + "…" } else { t.into() } }
fn ia(q: &str) -> Ligne { ligne(format!("Demander à l'IA : « {} »", court(q)), "Assistant Givre", "org.givre.Assistant", Faire::Lance(vec!["assistant-givre".into(), "--question".into(), q.into()])) }
fn web(q: &str) -> Ligne { ligne(format!("Chercher « {} » sur le web", court(q)), "Dans ton navigateur", "web-browser", Faire::Ouvre(texte::adresse(q).into())) }

/// The icon of a kind of file, with the names of the Givre theme.
fn icone(nom: &str, dossier: bool) -> &'static str {
    let n = plie(nom);
    if dossier {
        return match n.as_str() { "images" | "photos" | "pictures" => "folder-pictures", "documents" => "folder-documents", "musique" | "music" => "folder-music", "videos" => "folder-videos", "telechargements" | "downloads" => "folder-download",
            "bureau" | "desktop" => "user-desktop", "jeux" | "games" => "folder-games", "projets" | "projects" => "folder-projects", _ if n.ends_with(".verrou") => "application-x-givre-verrou", _ => "folder" };
    }
    match n.rsplit_once('.').map_or("", |(_, e)| e) {
        "jpg" | "jpeg" | "jpe" => "image-jpeg", "png" => "image-png", "gif" => "image-gif", "webp" => "image-webp", "svg" => "image-svg+xml", "psd" => "image-vnd.adobe.photoshop", "heic" | "heif" | "avif" | "bmp" | "tif" | "tiff" | "ico" | "raw" | "dng" | "cr2" | "nef" | "arw" | "xcf" | "kra" => "image-x-generic",
        "mp4" | "mkv" | "webm" | "avi" | "mov" | "m4v" | "wmv" | "mpg" | "mpeg" | "flv" | "ts" => "video-x-generic", "mp3" | "flac" | "ogg" | "opus" | "wav" | "m4a" | "aac" | "wma" | "mid" => "audio-x-generic",
        "pdf" => "application-pdf", "doc" | "docx" | "odt" | "rtf" | "pages" | "dotx" => "x-office-document", "xls" | "xlsx" | "xlsm" | "ods" | "csv" | "numbers" => "x-office-spreadsheet", "ppt" | "pptx" | "odp" | "key" | "ppsx" => "x-office-presentation", "odg" => "x-office-drawing", "epub" | "mobi" | "azw3" | "cbz" | "cbr" => "application-epub+zip",
        "zip" | "7z" | "rar" | "tar" | "gz" | "xz" | "zst" | "bz2" | "tgz" => "package-x-generic", "iso" | "img" => "application-x-iso", "exe" | "msi" | "bat" => "application-x-ms-dos-executable", "appimage" => "application-vnd.appimage", "deb" => "application-x-deb", "jar" => "application-x-java-archive", "torrent" => "application-x-bittorrent", "verrou" => "application-x-givre-verrou",
        "html" | "htm" => "text-html", "rs" => "text-rust", "py" => "text-x-python", "js" | "mjs" => "text-x-javascript", "java" => "text-x-java", "ttf" | "otf" | "woff" | "woff2" => "font-x-generic", "" => "text-x-generic", _ => "text-x-generic",
    }
}
/// « Documents, hier »
fn ou(chemin: &Path, maison: &Path) -> String {
    let p = chemin.parent().unwrap_or(chemin);
    let Ok(r) = p.strip_prefix(maison) else { return p.display().to_string() };
    let m: Vec<_> = r.iter().map(|c| c.to_string_lossy()).collect();
    match m.len() { 0 => "Dossier personnel".into(), 1..=3 if r.as_os_str().len() < 48 => m.join(" › "), n => format!("{} › … › {}", m[0], m[n - 1]) }
}
/// « ia recette de crêpes »: what comes after the first words, when they are one of `debuts`.
fn apres<'a>(q: &'a str, debuts: &[&str]) -> Option<&'a str> {
    debuts.iter().find_map(|d| { let n = d.split(' ').count(); let fin = q.match_indices(' ').nth(n - 1)?.0; (plie(&q[..fin]) == *d).then(|| q[fin..].trim_start_matches([' ', ':'])) }).filter(|r| !r.is_empty())
}
fn question(d: &Demande) -> bool {
    let m: Vec<_> = texte::mots(&d.texte).collect();
    d.brut.ends_with('?') || m.len() >= 3 && ["comment", "pourquoi", "quel", "quelle", "quels", "quelles", "qui", "ou", "quand", "combien", "est", "c", "que", "qu", "peux", "explique", "ecris", "traduis", "resume", "aide", "raconte"].contains(&m[0])
}
fn maintenant() -> i64 { SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64) }

/// Where our lines go: `haut` is the weight of the first one. `seul`: no application has this name.
#[derive(Clone, Copy)]
struct Place { haut: f64, seul: bool }
impl Place {
    /// Keywords and `exec` of our line number `i`.
    fn de(&self, q: &str, i: usize) -> (Vec<String>, String) {
        // several words: only the whole question in `exec` weighs enough. It would also beat an application of that name, so not then.
        (texte::cles(q, self.haut, i), if i == 0 && self.seul && q.trim().contains(' ') { q.into() } else { "\u{2060}".into() })
    }
}
/// Our lines for a question, best first. None: a newer question arrived.
fn repond(p: &Partage, q: &str, stop: &dyn Fn() -> bool) -> Option<(Vec<Ligne>, Place)> {
    if q == QUESTION {
        let n = fixe::corbeille();
        return Some((vec![ligne("Non, garder ce qu'il y a dedans".into(), "Rien ne change", "user-trash-full", Faire::Rien), ligne("Oui, vider la corbeille".into(), &format!("{}, effacé{} pour toujours", if n == 1 { "1 élément".into() } else { format!("{n} éléments") }, if n > 1 { "s" } else { "" }), "user-trash", Faire::VideCorbeille)], Place { haut: 0.9, seul: true }));
    }
    let Some(d) = Demande::new(q) else { return Some((vec![], Place { haut: 0.9, seul: true })) };
    let s = pris(&p.savoir).clone();
    let appli = s.applis.iter().any(|a| a.convient(&d));
    let haut = s.applis.iter().filter(|a| a.commence(&d)).map(|a| a.poids(&d.brut) - 0.004).fold(0.9, f64::min); // right after the application or page of that name
    let mut l: Vec<Ligne> = vec![];
    l.extend(apres(&d.brut, &["ia", "demander a l'ia", "demande a l'ia", "demander", "assistant"]).map(ia));
    l.extend(apres(&d.brut, &["web", "internet", "chercher sur le web", "chercher sur internet", "recherche web", "recherche internet"]).map(web));
    let demande = !l.is_empty();

    let mut fixes: Vec<(u8, &Fixe)> = s.jeux.iter().filter_map(|j| Some((j.note(&d)?, j))).collect();
    fixes.extend(fixe::cherche(&s.table, &s.applis, &d)); fixes.sort_by_key(|f| f.0);
    let mut trouves: Vec<Trouve> = pris(&p.index).clone().cherche(&d, maintenant(), LIGNES + 3, stop)?;
    trouves.retain_mut(|t| fs::symlink_metadata(&t.chemin).map(|m| t.date = std::os::unix::fs::MetadataExt::mtime(&m)).is_ok()); // gone since the last walk
    for a in pris(&p.ailleurs).clone() { trouves.extend(a.cherche(&d, maintenant(), LIGNES, stop)?); } // on a share nothing is asked now: it could wait for ever
    trouves.sort_by_key(|t| t.rang);
    if trouves.iter().filter(|t| t.rang.0 < 4).count() >= 2 { trouves.retain(|t| t.rang.0 < 4); }

    let sur = if trouves.is_empty() { 3 } else { 2 };
    let mut rangs: Vec<(u8, Ligne)> = fixes.into_iter().take(sur).map(|(n, f)| (if n < 2 { 0 } else { 3 }, f.into())).collect();
    rangs.extend(trouves.into_iter().take(LIGNES - 1).map(|t| (match t.rang.0 { 0 => 1, 1 => 2, 2 | 3 => 4, _ => 5 }, Ligne {
        detail: format!("{}, {}", ou(&t.chemin, &p.maison), texte::quand(t.date, maintenant())), icone: icone(&t.nom, t.dossier).into(), dossier: t.chemin.parent().map(Path::to_path_buf), nom: t.nom, faire: Faire::Ouvre(t.chemin) })));
    rangs.sort_by_key(|r| r.0); rangs.truncate(LIGNES - 1);
    l.extend(rangs.into_iter().map(|r| r.1));

    // words for somebody else: a sentence, or nothing here by that name
    let phrase = question(&d) || texte::mots(&d.texte).count() >= 4;
    if !demande && (phrase || l.is_empty() && !appli && d.texte.chars().count() >= 3) {
        l.truncate(LIGNES - 2);
        if phrase { l.push(ia(&d.brut)); }
        l.push(web(&d.brut));
    }
    l.truncate(LIGNES);
    Some((l, Place { haut, seul: !appli }))
}

/// Starts a program that lives on without us.
fn lance(c: Vec<OsString>) {
    thread::spawn(move || {
        let r = Command::new(&c[0]).args(&c[1..]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0).spawn();
        match r { Ok(mut e) => { let _ = e.wait(); } Err(_) => previens("Impossible d'ouvrir", &format!("Le programme « {} » n'est pas installé.", c[0].to_string_lossy())) }
    });
}
fn previens(titre: &str, texte: &str) { let _ = Command::new("notify-send").args(["-a", "Recherche", "-i", "system-search", titre, texte]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status(); }
fn ouvre(c: PathBuf) {
    thread::spawn(move || { // here, not before: a share that is gone makes this wait
        if c.starts_with("/") && fs::symlink_metadata(&c).is_err() { return previens("Ce fichier n'est plus là", "Il a été déplacé ou supprimé."); }
        lance(vec!["xdg-open".into(), c.into()]);
    });
}
/// Does what a line says. Gives the answer for the search box.
fn fait(f: Faire) -> Value {
    match f {
        Faire::Ouvre(c) => ouvre(c),
        Faire::Lance(c) => lance(c.into_iter().map(OsString::from).collect()),
        Faire::Appli(c) => return json!({"DesktopEntry": {"path": c, "gpu_preference": "Default"}}),
        Faire::Mode(sombre) => {
            let f = fixe::fichier_mode(); let neuf = f.with_extension("givre");
            if f.parent().map(fs::create_dir_all).is_none_or(|r| r.is_err()) || fs::write(&neuf, sombre.to_string()).and_then(|_| fs::rename(&neuf, &f)).is_err() { previens("Les couleurs n'ont pas changé", "Essaie dans Paramètres, Apparence."); }
        }
        Faire::DemandeCorbeille if fixe::corbeille() > 0 => return json!({"Fill": QUESTION}),
        Faire::VideCorbeille => { thread::spawn(|| {
            let ok = Command::new("gio").args(["trash", "--empty"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success());
            if ok && fixe::corbeille() == 0 { previens("La corbeille est vide", "") } else { previens("La corbeille n'est pas vide", "Certains fichiers résistent. Ouvre-la dans Fichiers pour les voir.") }
        }); }
        Faire::DemandeCorbeille | Faire::Rien => (),
    }
    json!("Close")
}

fn main() {
    if std::env::args().nth(1).is_some() { println!("givre-cherche {}\nLes fichiers, réglages, actions et jeux de la recherche. pop-launcher le démarre tout seul.", env!("CARGO_PKG_VERSION")); return; }
    // SAFETY: one heap for all the threads, so that the memory of a walk really goes back.
    unsafe { libc::mallopt(libc::M_ARENA_MAX, 1); }
    let p = Arc::new(Partage { maison: PathBuf::from(std::env::var_os("HOME").unwrap_or_default()), ..Default::default() });
    rafraichit(&p);
    let (tx, rx) = mpsc::channel::<(u64, Value)>();
    let lecteur = p.clone();
    thread::spawn(move || {
        for l in std::io::stdin().lock().lines().map_while(Result::ok) {
            let Ok(r) = serde_json::from_str::<Value>(&l) else { continue };
            let neuf = r == "Interrupt" || r.get("Search").is_some();
            let t = if neuf { lecteur.tour.fetch_add(1, SeqCst) + 1 } else { lecteur.tour.load(SeqCst) };
            if tx.send((t, r)).is_err() { break; }
        }
        let _ = tx.send((0, json!("Exit"))); // the search box is gone
    });
    let mut lignes: VecDeque<(u32, Ligne)> = VecDeque::new();
    let mut numero = 0x4000_0000u32; // far from the numbers of the other plugins: pop-launcher mixes them up for the menu of a line
    let dis = |v: &[Value]| { let mut s = String::new(); for v in v { s += &v.to_string(); s.push('\n'); } let mut o = std::io::stdout().lock(); if o.write_all(s.as_bytes()).and_then(|_| o.flush()).is_err() { std::process::exit(0); } };
    while let Ok((tour, r)) = rx.recv() {
        let de = |c: &str| r.get(c).and_then(Value::as_u64).map(|n| n as u32);
        let la = |n: u32| lignes.iter().find(|l| l.0 == n).map(|l| l.1.clone());
        if r == "Exit" { break; }
        if let Some(q) = r.get("Search").and_then(Value::as_str) {
            rafraichit(&p);
            let mut v = vec![];
            if let Some((l, place)) = repond(&p, q, &|| p.tour.load(SeqCst) != tour) {
                for (i, l) in l.into_iter().enumerate() {
                    numero = numero.wrapping_add(1).max(0x4000_0000);
                    let (cles, exec) = place.de(q, i);
                    v.push(json!({"Append": {"id": numero, "name": texte::discret(&l.nom), "description": l.detail, "keywords": cles, "icon": {"Name": l.icone}, "exec": exec, "window": null}}));
                    lignes.push_back((numero, l));
                }
                while lignes.len() > 4 * LIGNES { lignes.pop_front(); }
            }
            v.push(json!("Finished")); // always one for each question, or the search box waits for ever
            dis(&v);
        } else if let Some(l) = de("Activate").and_then(la) { dis(&[fait(l.faire)]); }
        else if let Some(n) = de("Context") { if la(n).is_some_and(|l| l.dossier.is_some()) { dis(&[json!({"Context": {"id": n, "options": [{"id": 0, "name": "Ouvrir le dossier"}]}})]); } }
        else if let Some(d) = r.get("ActivateContext").and_then(|c| c["id"].as_u64()).and_then(|n| la(n as u32)).and_then(|l| l.dossier) { ouvre(d); dis(&[json!("Close")]); }
    }
    std::process::exit(0); // even when a walk waits for a share
}

#[cfg(test)]
mod essais {
    use super::*;
    fn monde(n: &str) -> (Partage, PathBuf) {
        let m = std::env::temp_dir().join(format!("cherche-monde-{n}-{}", std::process::id())); let _ = fs::remove_dir_all(&m);
        for f in ["Images/Photo de vacances.jpg", "Documents/Facture EDF.pdf", "Documents/firefox astuces.txt", "Documents/pilote.txt"] { let c = m.join(f); fs::create_dir_all(c.parent().unwrap()).unwrap(); fs::write(c, "x").unwrap(); }
        let applis: Vec<_> = [("firefox", "Firefox"), ("com.system76.CosmicSettings.Displays", "Écrans")].iter().map(|(id, nom)| Appli::essai(id, nom)).collect();
        let p = Partage { maison: m.clone(), ..Default::default() };
        *pris(&p.index) = Arc::new(Index::parcourt(&m, None, &Regle::default(), &|_| false));
        *pris(&p.savoir) = Arc::new(Savoir { table: fixe::table(&applis), applis, jeux: vec![] });
        (p, m)
    }
    fn noms(p: &Partage, q: &str) -> Vec<String> { repond(p, q, &|| false).unwrap().0.into_iter().map(|l| l.nom).collect() }
    #[test] fn reponses() {
        let (p, m) = monde("reponses");
        let r = repond(&p, "vac", &|| false).unwrap().0;
        assert_eq!((r.len(), r[0].nom.as_str(), r[0].detail.as_str(), r[0].icone.as_str()), (1, "Photo de vacances.jpg", "Images, aujourd'hui", "image-jpeg"));
        assert_eq!(r[0].faire, Faire::Ouvre(m.join("Images/Photo de vacances.jpg")));
        assert_eq!(noms(&p, "facture"), ["Facture EDF.pdf"]);
        assert_eq!(noms(&p, "eteindre"), ["Éteindre le PC"]);
        assert_eq!(noms(&p, "pilote"), ["Pilotes", "pilote.txt"]);
        assert!(noms(&p, "v").is_empty() && noms(&p, "").is_empty() && noms(&p, "zq").is_empty());
        assert_eq!(noms(&p, "crepes"), ["Chercher « crepes » sur le web"]);
        assert_eq!(noms(&p, "comment faire des crêpes"), ["Demander à l'IA : « comment faire des crêpes »", "Chercher « comment faire des crêpes » sur le web"]);
        assert_eq!(noms(&p, "ia écris un poème")[0], "Demander à l'IA : « écris un poème »");
        assert_eq!(noms(&p, "web météo")[0], "Chercher « météo » sur le web");
        assert_eq!(noms(&p, QUESTION)[0], "Non, garder ce qu'il y a dedans"); // two times Enter must not erase anything
        fs::remove_file(m.join("Images/Photo de vacances.jpg")).unwrap();
        assert!(!noms(&p, "vacances").contains(&"Photo de vacances.jpg".to_string())); // gone since the walk
        assert!(repond(&p, "facture", &|| true).is_none());
        let _ = fs::remove_dir_all(m);
    }
    /// The whole list, sorted like pop-launcher does it: weight first, then the longest name.
    #[test] fn dans_la_liste() {
        let (p, m) = monde("liste");
        let liste = |q: &str| {
            let (l, place) = repond(&p, q, &|| false).unwrap();
            let mut v: Vec<(f64, String)> = l.iter().enumerate().map(|(i, l)| { let (c, e) = place.de(q, i); (texte::poids(&texte::discret(&l.nom), &l.detail, &c, &e, q), l.nom.clone()) }).collect();
            for a in ["Écrans", "Firefox", "Vulkan Cube PP", "Lecteur vidéo et musique", "Photos"] { v.push((texte::poids(a, "", &[], "", q), a.into())); }
            v.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.len().cmp(&a.1.len()))); v.into_iter().map(|v| v.1).collect::<Vec<_>>()
        };
        assert_eq!(liste("firefox")[..2], ["Firefox", "firefox astuces.txt"]);
        assert_eq!(liste("fire")[..2], ["Firefox", "firefox astuces.txt"]);
        assert_eq!(liste("vac")[0], "Photo de vacances.jpg");
        assert_eq!(liste("photo vac")[0], "Photo de vacances.jpg");
        assert_eq!(liste("firefix")[0], "Firefox"); // a slip of the finger
        assert_eq!(liste("ecran")[..2], ["Écrans", "Verrouiller l'écran"]); // the page once, first, in spite of its accent
        assert_eq!(liste("luminosite")[0], "Écrans");
        let _ = fs::remove_dir_all(m);
    }
    #[test] fn endroits() {
        let m = Path::new("/home/x");
        for (c, t) in [("/home/x/a.txt", "Dossier personnel"), ("/home/x/Documents/a.txt", "Documents"), ("/home/x/Documents/Impôts/2025/a.txt", "Documents › Impôts › 2025"), ("/home/x/a/b/c/d/e/f.txt", "a › … › e"), ("/mnt/x/y", "/mnt/x")] { assert_eq!(ou(Path::new(c), m), t); }
        assert_eq!(sans_octal("/home/x/Fichiers\\040Windows"), "/home/x/Fichiers Windows");
        assert_eq!((apres("ia bonjour", &["ia"]), apres("iapetus x", &["ia"]), apres("ia", &["ia"]), apres("ia ", &["ia"])), (Some("bonjour"), None, None, None));
    }
}
