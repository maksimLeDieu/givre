//! The list of the windows that Super+D put away, and what one more press must do. No Wayland here: all of it is tested below.
use std::{fs, io::{self, Write}, os::unix::fs::OpenOptionsExt, path::Path};

const TETE: &str = "givre-bureau 1";

/// One window put away. `active`: it had the keyboard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rangee { pub id: String, pub active: bool }

/// From the bottom one to the top one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Liste(pub Vec<Rangee>);

/// A window as it is now. `ici`: on a workspace that is on a screen now (or on all of them).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vue { pub id: String, pub ici: bool, pub reduite: bool, pub active: bool }

#[derive(Debug, PartialEq, Eq)]
pub enum Geste { Range(Vec<String>), Remet { ids: Vec<String>, active: Option<String> }, Rien }

impl Liste {
    /// A missing, cut or foreign file is an empty list: at worst a window stays in the dock.
    pub fn lis(f: &Path) -> Liste {
        let t = fs::read(f).ok().and_then(|b| String::from_utf8(b).ok()).unwrap_or_default();
        let mut l = t.split('\n');
        if l.next() != Some(TETE) || !t.ends_with('\n') { return Liste::default() }
        let mut v: Vec<Rangee> = vec![];
        for x in l.filter(|x| !x.is_empty()) {
            let (active, id) = match x.split_once(' ') { Some(("a", i)) => (true, i), Some(("-", i)) => (false, i), _ => return Liste::default() };
            if !v.iter().any(|r| r.id == id) { v.push(Rangee { id: id.into(), active }) }
        }
        Liste(v)
    }
    /// Written beside, then renamed: the old list or the new one, never a half. An empty list removes the file.
    pub fn ecris(&self, f: &Path) -> io::Result<()> {
        if self.0.is_empty() { return match fs::remove_file(f) { Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e), _ => Ok(()) } }
        let n = f.with_extension(format!("{}", std::process::id()));
        let mut o = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&n)?;
        let mut t = format!("{TETE}\n");
        for r in &self.0 { t += &format!("{} {}\n", if r.active { "a" } else { "-" }, r.id.replace(['\n', '\r'], "")) }
        o.write_all(t.as_bytes()).and_then(|_| fs::rename(&n, f)).inspect_err(|_| { let _ = fs::remove_file(&n); })
    }
}

/// One press. `vues` goes from the bottom window to the top one. Like Windows: something is seen, everything is put away (and the older
/// list of this workspace is forgotten); nothing is seen, exactly what the last press put away comes back. The other workspaces keep their list.
pub fn presse(vues: &[Vue], liste: &Liste) -> (Geste, Liste) {
    let vue = |id: &str| vues.iter().find(|v| v.id == id);
    // of the old list, only the windows that still exist and that nobody brought back
    let (ici, ailleurs): (Vec<Rangee>, Vec<Rangee>) = liste.0.iter().filter(|r| vue(&r.id).is_some_and(|v| v.reduite)).cloned().partition(|r| vue(&r.id).is_some_and(|v| v.ici));
    let devant: Vec<&Vue> = vues.iter().filter(|v| v.ici && !v.reduite).collect();
    if !devant.is_empty() {
        let mut n = ailleurs;
        n.extend(devant.iter().map(|v| Rangee { id: v.id.clone(), active: v.active }));
        return (Geste::Range(devant.iter().map(|v| v.id.clone()).collect()), Liste(n));
    }
    if ici.is_empty() { return (Geste::Rien, Liste(ailleurs)) }
    let active = ici.iter().rev().find(|r| r.active).map(|r| r.id.clone());
    (Geste::Remet { ids: ici.into_iter().map(|r| r.id).collect(), active }, Liste(ailleurs))
}

#[cfg(test)]
mod essais {
    use super::*;
    fn v(id: &str, ici: bool, reduite: bool, active: bool) -> Vue { Vue { id: id.into(), ici, reduite, active } }
    fn r(id: &str, active: bool) -> Rangee { Rangee { id: id.into(), active } }
    fn s(x: &[&str]) -> Vec<String> { x.iter().map(|x| x.to_string()).collect() }
    fn dossier(n: &str) -> std::path::PathBuf { let d = std::env::temp_dir().join(format!("fenetres-{}-{n}", std::process::id())); fs::create_dir_all(&d).unwrap(); d }

    #[test]
    fn aller_retour() {
        // c was already in the dock: it must stay there
        let avant = [v("a", true, false, false), v("c", true, true, false), v("b", true, false, true)];
        let (g, l) = presse(&avant, &Liste::default());
        assert_eq!(g, Geste::Range(s(&["a", "b"])));
        assert_eq!(l, Liste(vec![r("a", false), r("b", true)]));
        let range = [v("a", true, true, false), v("c", true, true, false), v("b", true, true, false)];
        assert_eq!(presse(&range, &l), (Geste::Remet { ids: s(&["a", "b"]), active: Some("b".into()) }, Liste::default()));
    }
    #[test]
    fn une_fenetre_ouverte_entre_temps() {
        let l = Liste(vec![r("a", false), r("b", true)]);
        // d was opened: a new press puts it away, and the next one brings only d back
        let (g, n) = presse(&[v("a", true, true, false), v("b", true, true, false), v("d", true, false, true)], &l);
        assert_eq!((g, &n), (Geste::Range(s(&["d"])), &Liste(vec![r("d", true)])));
        // b was brought back by hand
        let (g, n) = presse(&[v("a", true, true, false), v("b", true, false, true)], &l);
        assert_eq!((g, n), (Geste::Range(s(&["b"])), Liste(vec![r("b", true)])));
    }
    #[test]
    fn une_fenetre_fermee_entre_temps() {
        let l = Liste(vec![r("a", false), r("b", true)]);
        assert_eq!(presse(&[v("a", true, true, false)], &l), (Geste::Remet { ids: s(&["a"]), active: None }, Liste::default()));
        assert_eq!(presse(&[], &l), (Geste::Rien, Liste::default()));
    }
    #[test]
    fn chaque_bureau_garde_sa_liste() {
        let l = Liste(vec![r("a", true)]); // put away on workspace 1, the person is on 2 now
        assert_eq!(presse(&[v("a", false, true, false)], &l), (Geste::Rien, l.clone()));
        let (g, n) = presse(&[v("a", false, true, false), v("z", true, false, true)], &l);
        assert_eq!((g, &n), (Geste::Range(s(&["z"])), &Liste(vec![r("a", true), r("z", true)])));
        let (g, n) = presse(&[v("a", false, true, false), v("z", true, true, false)], &n);
        assert_eq!((g, n), (Geste::Remet { ids: s(&["z"]), active: Some("z".into()) }, l));
    }
    #[test]
    fn rien_a_faire() { assert_eq!(presse(&[v("a", true, true, false)], &Liste::default()), (Geste::Rien, Liste::default())) }

    #[test]
    fn fichier_ecrit_et_relu() {
        let d = dossier("relu"); let f = d.join("bureau");
        let l = Liste(vec![r("f0a1", false), r("77 é", true)]);
        l.ecris(&f).unwrap();
        assert_eq!(Liste::lis(&f), l);
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&fs::metadata(&f).unwrap().permissions()) & 0o777, 0o600);
        Liste::default().ecris(&f).unwrap(); // nothing left: no file, twice without an error
        Liste::default().ecris(&f).unwrap();
        assert_eq!(fs::read_dir(&d).unwrap().count(), 0);
        fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn fichier_abime() {
        let d = dossier("abime"); let f = d.join("bureau");
        assert_eq!(Liste::lis(&f), Liste::default());
        for t in [&b""[..], b"autre chose\n- a\n", b"givre-bureau 1\n- a\n- coup", b"givre-bureau 1\nx a\n", b"givre-bureau 2\n- a\n", b"givre-bureau 1\n- \xff\xfe\n"] {
            fs::write(&f, t).unwrap();
            assert_eq!(Liste::lis(&f), Liste::default(), "{t:?}");
        }
        fs::write(&f, "givre-bureau 1\n- a\na b\n- a\n").unwrap(); // the same window twice counts once
        assert_eq!(Liste::lis(&f), Liste(vec![r("a", false), r("b", true)]));
        fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn disque_plein_ou_dossier_absent() {
        let f = Path::new("/nulle/part/bureau");
        assert!(Liste(vec![r("a", false)]).ecris(f).is_err());
        assert_eq!(Liste::lis(f), Liste::default());
    }
}
