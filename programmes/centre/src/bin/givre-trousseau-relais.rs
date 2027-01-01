//! Lancé par Firefox pour l'extension KeePassXC-Browser : passe les messages au trousseau, sans les lire.
//!
//! Les deux côtés parlent pareil (quatre octets de longueur, puis le texte) : il n'y a qu'à recopier. Sans trousseau
//! sur ce PC, il attend qu'il y en ait un, sans réveiller le processeur.

use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio, exit};
use std::time::Duration;

/// Le trousseau, à côté de nous ou dans le PATH.
fn trousseau() -> Command {
    let a_cote = std::env::current_exe().ok().map(|p| p.with_file_name("givre-trousseau")).filter(|p| p.exists());
    Command::new(a_cote.unwrap_or_else(|| "givre-trousseau".into()))
}

fn recopie(mut de: impl Read, mut vers: impl Write) {
    let mut t = [0; 16384];
    while let Ok(n @ 1..) = de.read(&mut t) {
        if vers.write_all(&t[..n]).and_then(|()| vers.flush()).is_err() {
            break;
        }
    }
    // L'un des deux est parti : Firefox relancera au besoin.
    exit(0);
}

/// Attend que la prise apparaisse, ou que Firefox parte.
fn attend(dossier: &Path, prise: &Path) -> io::Result<UnixStream> {
    std::fs::create_dir_all(dossier)?;
    let c = std::ffi::CString::new(dossier.as_os_str().as_encoded_bytes())?;
    // SAFETY : des appels du système, avec un chemin et des tampons à nous.
    unsafe {
        let n = libc::inotify_init1(libc::IN_CLOEXEC);
        if n < 0 || libc::inotify_add_watch(n, c.as_ptr(), libc::IN_CREATE | libc::IN_MOVED_TO) < 0 {
            return Err(io::Error::last_os_error());
        }
        loop {
            if let Ok(s) = UnixStream::connect(prise) {
                libc::close(n);
                return Ok(s);
            }
            let mut p = [libc::pollfd { fd: n, events: libc::POLLIN, revents: 0 }, libc::pollfd { fd: io::stdin().as_raw_fd(), events: 0, revents: 0 }];
            if libc::poll(p.as_mut_ptr(), 2, -1) < 0 || p[1].revents & (libc::POLLHUP | libc::POLLERR) != 0 {
                exit(0);
            }
            let mut t = [0_u8; 4096];
            libc::read(n, t.as_mut_ptr().cast(), t.len());
        }
    }
}

fn main() {
    let Some(d) = std::env::var_os("XDG_RUNTIME_DIR").map(|d| PathBuf::from(d).join("givre-trousseau")) else { exit(1) };
    let prise = d.join("prise");
    let s = UnixStream::connect(&prise).or_else(|_| {
        let muet = |c: &mut Command| c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
        if muet(trousseau().arg("--chemin")).is_ok_and(|s| s.success()) {
            // Dans une session à lui : fermer Firefox ne doit pas l'emporter.
            let mut c = Command::new("setsid");
            c.arg("-f").arg(trousseau().get_program()).arg("--fond");
            muet(&mut c)?;
            for _ in 0..50 {
                if let Ok(s) = UnixStream::connect(&prise) {
                    return Ok(s);
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        attend(&d, &prise)
    });
    let Ok(s) = s else { exit(1) };
    let Ok(lit) = s.try_clone() else { exit(1) };
    std::thread::spawn(move || recopie(lit, io::stdout()));
    recopie(io::stdin(), s);
}
