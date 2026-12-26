//! The program that COSMIC starts as its window manager (/usr/lib/givre/comp/cosmic-comp). It starts our build
//! (coeur/cosmic-comp) and stays beside it. When ours stops by accident, the one of COSMIC takes the place, so that nobody
//! is left in front of a black screen:
//! - in its first minute: at once, in the same session. The session does not start again by itself when it has not heard
//!   from its window manager yet: it waits for ever;
//! - later: the session hears of the error and starts again by itself, as it always does;
//! - after two accidents of the same build in seven days: the one of COSMIC is used straight away.
//!
//! In ~/.local/state/givre: "composeur" has a line "time build" for each accident; "composeur.essai" is there while a start
//! has not proved itself (givre-demarrage removes it after 25 seconds): found after a restart of the PC, it means that the
//! person switched off a black screen, and counts as an accident; "composeur.normal" tells givre-demarrage what to say.

use std::ffi::OsString;
use std::os::unix::{fs::MetadataExt, process::CommandExt, process::ExitStatusExt};
use std::sync::atomic::{AtomicI32, Ordering::SeqCst};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use std::{env, fs, path::{Path, PathBuf}, process::{Command, exit}, thread};

const NORMAL: &str = "/usr/bin/cosmic-comp";
const DEBUT: Duration = Duration::from_secs(60);
const OUBLI: u64 = 7 * 24 * 3600;

static ENFANT: AtomicI32 = AtomicI32::new(0);
static DEMANDE: AtomicI32 = AtomicI32::new(0);

/// the session asks to stop: our window manager hears it too
extern "C" fn transmet(s: libc::c_int) {
    unsafe {
        let e = *libc::__errno_location();
        DEMANDE.store(s, SeqCst);
        let p = ENFANT.load(SeqCst);
        if p > 0 { libc::kill(p, s); }
        *libc::__errno_location() = e;
    }
}

struct Etat { dossier: PathBuf, version: String, demarrage: String }

impl Etat {
    fn new(programme: &Path) -> Self {
        let h = |v: &str| env::var_os(v).filter(|x| !x.is_empty()).map(PathBuf::from);
        let dossier = h("XDG_STATE_HOME").unwrap_or_else(|| h("HOME").unwrap_or_else(|| "/tmp".into()).join(".local/state")).join("givre");
        let version = fs::metadata(programme).map(|m| format!("{}-{}", m.len(), m.mtime())).unwrap_or_default();
        let demarrage = fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap_or_default().trim().to_string();
        let _ = fs::create_dir_all(&dossier);
        Etat { dossier, version, demarrage }
    }
    fn f(&self, n: &str) -> PathBuf { self.dossier.join(n) }
    fn recents(&self) -> Vec<u64> {
        let m = maintenant();
        fs::read_to_string(self.f("composeur")).unwrap_or_default().lines()
            .filter_map(|l| { let (t, v) = l.split_once(' ')?; (v == self.version).then_some(())?; t.parse().ok() })
            .filter(|t: &u64| *t <= m + 86400 && t + OUBLI > m).collect()
    }
    fn accident(&self) {
        let mut l = self.recents(); l.push(maintenant());
        let t: String = l.iter().map(|t| format!("{t} {}\n", self.version)).collect();
        let _ = fs::write(self.f("composeur"), t);
        self.prouve();
    }
    fn commence(&self) {
        if let Ok(t) = fs::read_to_string(self.f("composeur.essai")) {
            let mut m = t.split_whitespace();
            if m.next() == Some(&self.version) && m.next().is_some_and(|d| d != self.demarrage) {
                eprintln!("givre: the last start did not hold and the PC was switched off");
                self.accident();
            }
        }
        let _ = fs::write(self.f("composeur.essai"), format!("{} {}\n", self.version, self.demarrage));
    }
    fn prouve(&self) { let _ = fs::remove_file(self.f("composeur.essai")); }
}

fn maintenant() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) }

/// the window manager of COSMIC in our place, with the same session
fn normal(e: &Etat, args: &[OsString], raison: &str) -> ! {
    let p = env::var_os("GIVRE_COMP_NORMAL").unwrap_or_else(|| NORMAL.into());      // to try all this with false programs
    eprintln!("givre: {raison}: the window manager of COSMIC takes the place");
    let _ = fs::write(e.f("composeur.normal"), format!("{}\n", e.recents().len()));
    e.prouve();
    let err = Command::new(&p).args(args).exec();
    eprintln!("givre: {}: {err}", p.to_string_lossy());
    exit(127)
}

fn main() {
    let args: Vec<OsString> = env::args_os().skip(1).collect();
    let programme = env::current_exe().ok().and_then(|p| Some(p.parent()?.join("coeur/cosmic-comp"))).unwrap_or_default();
    let e = Etat::new(&programme);
    e.commence();
    if e.recents().len() >= 2 { normal(&e, &args, "two accidents with our build"); }

    for s in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
        unsafe {
            let mut a: libc::sigaction = std::mem::zeroed();
            a.sa_sigaction = transmet as extern "C" fn(libc::c_int) as usize;
            libc::sigaction(s, &a, std::ptr::null_mut());
        }
    }
    let mut c = Command::new(&programme);
    c.args(&args);
    // killed at once by the session: ours goes with it, as if it had been killed itself
    unsafe { c.pre_exec(|| { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL); Ok(()) }); }
    let debut = Instant::now();
    let mut enfant = match c.spawn() {
        Ok(p) => p,
        Err(x) => { e.accident(); normal(&e, &args, &format!("{}: {x}", programme.display())) }
    };
    ENFANT.store(enfant.id() as i32, SeqCst);
    let d = DEMANDE.load(SeqCst);
    if d != 0 { unsafe { libc::kill(enfant.id() as i32, d); } }                       // asked before the line above
    let fin = enfant.wait();
    ENFANT.store(0, SeqCst);

    let (bon, code) = match &fin { Ok(s) => (s.success(), s.code().unwrap_or(1)), Err(_) => (false, 1) };
    if bon || DEMANDE.load(SeqCst) != 0 { e.prouve(); exit(code); }
    e.accident();
    let raison = match &fin {
        Ok(s) => match s.signal() { Some(n) => format!("our build stopped by accident (signal {n})"), None => format!("our build stopped by accident (code {code})") },
        Err(x) => format!("our build is lost ({x})"),
    };
    if debut.elapsed() >= DEBUT { eprintln!("givre: {raison} after {} s: the session starts again", debut.elapsed().as_secs()); exit(code.max(1)); }
    thread::sleep(Duration::from_millis(800));                                        // the time to give back the screens and X11
    if DEMANDE.load(SeqCst) != 0 { exit(code); }
    normal(&e, &args, &raison)
}
