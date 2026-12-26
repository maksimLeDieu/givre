//! givre-bureau (Super+D): puts every window that is seen away, one more press brings exactly those back.
//!   (nothing)  one press         --garde  stays in the session, knows the order of the windows, answers a press at once
//!   --etat     prints the windows, from the bottom one to the top one (for a test)
//! The window manager needs up to 300 ms to describe the windows to a program that has just started. So the first press leaves a small
//! resident behind it (no window, asleep until something changes) and the next ones only have to wake it: under 5 ms.
use fenetres::{Res, attends, dossier, etat::{Geste, Liste, presse}, monde::Monde};
use std::{
    io::{self, Read, Write},
    os::{fd::{AsRawFd, OwnedFd}, unix::{fs::PermissionsExt, net::{UnixListener, UnixStream}}},
    path::PathBuf,
    process::exit,
    time::{Duration, Instant},
};
use wayland_client::{Connection, EventQueue};

fn prise() -> PathBuf { dossier().join("givre-bureau.prise") }

/// Asks the resident for one press. None: nobody is there.
fn demande() -> Option<bool> {
    let mut s = UnixStream::connect(prise()).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    s.write_all(b"d").ok()?;
    let mut r = [0u8; 1];
    Some(s.read_exact(&mut r).is_ok() && r[0] == b'1')
}

struct Resident { conn: Connection, file: EventQueue<Monde>, monde: Monde, liste: PathBuf }

impl Resident {
    fn ouvre() -> Res<Resident> {
        let conn = Connection::connect_to_env()?;
        let (_, file, monde) = Monde::ouvre(&conn)?;
        let mut r = Resident { conn, file, monde, liste: dossier().join("givre-bureau.liste") };
        // the names come at once, the states with the next refresh of the window manager
        r.file.roundtrip(&mut r.monde)?;
        let fin = Instant::now() + Duration::from_secs(1);
        while !r.monde.pret() && Instant::now() < fin { attends(&r.conn, &[], Some(fin))?; r.file.dispatch_pending(&mut r.monde)?; }
        Ok(r)
    }
    fn appui(&mut self) -> Res<()> {
        self.file.dispatch_pending(&mut self.monde)?;
        let (geste, reste) = presse(&self.monde.vues(), &Liste::lis(&self.liste));
        // the list first: if the power goes between the two, a list too many does no harm
        if let Err(e) = reste.ecris(&self.liste) { eprintln!("givre-bureau: {}: {e}", self.liste.display()) }
        match &geste {
            Geste::Range(ids) => self.monde.range(ids),
            Geste::Remet { ids, active } => self.monde.remet(ids, active.as_deref()),
            Geste::Rien => {}
        }
        self.conn.flush()?;
        Ok(())
    }
    /// Until the session ends.
    fn garde(mut self, l: UnixListener) -> Res<()> {
        l.set_nonblocking(true)?;
        loop {
            self.file.dispatch_pending(&mut self.monde)?;
            if attends(&self.conn, &[(l.as_raw_fd(), libc::POLLIN)], None)?[0] && let Ok((mut s, _)) = l.accept() {
                let _ = s.set_read_timeout(Some(Duration::from_millis(200)));
                let mut c = [0u8; 1];
                if s.read_exact(&mut c).is_ok() && c[0] == b'd' {
                    // what the window manager has already said counts for this press
                    while attends(&self.conn, &[], Some(Instant::now())).is_ok() && self.file.dispatch_pending(&mut self.monde)? > 0 {}
                    self.appui()?;
                    let _ = s.write_all(b"1");
                }
            }
        }
    }
}

/// One resident for a session: the lock is held as long as it lives.
fn verrou() -> Option<OwnedFd> {
    let f = std::fs::OpenOptions::new().write(true).create(true).truncate(false).open(dossier().join("givre-bureau.verrou")).ok()?;
    (unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0).then(|| f.into())
}
fn ecoute() -> io::Result<UnixListener> {
    let p = prise();
    let _ = std::fs::remove_file(&p);
    let l = UnixListener::bind(&p)?;
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600))?;
    Ok(l)
}
fn rate(e: impl std::fmt::Display) -> ! { eprintln!("givre-bureau: {e}"); exit(1) }

fn main() {
    let a = std::env::args().nth(1).unwrap_or_default();
    match a.as_str() {
        "" => {
            if let Some(ok) = demande() { exit(!ok as i32) }
            let Some(v) = verrou() else {
                // another first press is starting the resident at this moment
                for _ in 0..40 { std::thread::sleep(Duration::from_millis(25)); if let Some(ok) = demande() { exit(!ok as i32) } }
                rate("pas de réponse")
            };
            // the child does the press and stays; the parent leaves when the press is done
            let (mut lit, mut dit) = io::pipe().unwrap_or_else(|e| rate(e));
            match unsafe { libc::fork() } {
                -1 => rate(io::Error::last_os_error()),
                0 => {
                    drop(lit);
                    unsafe {
                        libc::setsid();
                        let n = libc::open(c"/dev/null".as_ptr(), libc::O_RDWR);
                        for i in 0..2 { libc::dup2(n, i); }
                    }
                    let _ = std::env::set_current_dir("/");
                    let mut r = Resident::ouvre().unwrap_or_else(|e| rate(e));
                    let l = ecoute().unwrap_or_else(|e| rate(e));
                    r.appui().unwrap_or_else(|e| rate(e));
                    let _ = dit.write_all(b"1");
                    drop(dit);
                    unsafe { libc::dup2(0, 2) };
                    let _ = r.garde(l);
                    drop(v);
                }
                _ => { drop(dit); let mut r = [0u8; 1]; exit(lit.read_exact(&mut r).is_err() as i32) }
            }
        }
        "--garde" => {
            let Some(_v) = verrou() else { return };
            let r = Resident::ouvre().unwrap_or_else(|e| rate(e));
            let l = ecoute().unwrap_or_else(|e| rate(e));
            // the end of the session is not an error
            let _ = r.garde(l);
        }
        "--etat" => {
            let mut r = Resident::ouvre().unwrap_or_else(|e| rate(e));
            r.file.roundtrip(&mut r.monde).unwrap_or_else(|e| rate(e));
            let v = r.monde.vues();
            for f in &r.monde.fenetres {
                let ici = v.iter().any(|v| v.id == f.id && v.ici);
                let e: Vec<&str> = [(f.active, "active"), (f.reduite, "réduite"), (f.grande, "agrandie"), (f.plein, "plein écran"), (f.collee, "collée"), (!ici, "autre bureau")].iter().filter(|x| x.0).map(|x| x.1).collect();
                println!("{}\t{}\t{}\t{}", f.id, f.app, f.titre, e.join(", "));
            }
        }
        _ => { eprintln!("givre-bureau [--garde | --etat]"); exit(2) }
    }
}
