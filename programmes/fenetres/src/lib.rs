//! What givre-bureau and givre-colle share: the list of windows, the state file, the wait on the Wayland socket.
pub mod etat;
pub mod monde;

use std::{io, os::fd::{AsRawFd, RawFd}, path::PathBuf, time::Instant};
use wayland_client::Connection;

pub type Res<T> = Result<T, Box<dyn std::error::Error>>;

/// The private folder of the session, gone when the PC stops.
pub fn dossier() -> PathBuf { std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(|| "/tmp".into()) }

/// Sends what is waiting, then sleeps until the window manager or one of `autres` has something to say, or until `fin`.
/// Gives back which of `autres` can be read (or written, for the ones asked with POLLOUT). The caller dispatches its queues.
pub fn attends(conn: &Connection, autres: &[(RawFd, i16)], fin: Option<Instant>) -> Res<Vec<bool>> {
    conn.flush()?;
    let garde = conn.prepare_read();
    let mut p: Vec<libc::pollfd> = vec![];
    if let Some(g) = &garde { p.push(libc::pollfd { fd: g.connection_fd().as_raw_fd(), events: libc::POLLIN, revents: 0 }) }
    let debut = p.len();
    p.extend(autres.iter().map(|(fd, e)| libc::pollfd { fd: *fd, events: *e, revents: 0 }));
    // no guard: events are already waiting in a queue, do not sleep
    let ms = if garde.is_none() { 0 } else { fin.map_or(-1, |f| f.saturating_duration_since(Instant::now()).as_micros().div_ceil(1000).min(60_000) as i32) };
    if unsafe { libc::poll(p.as_mut_ptr(), p.len() as _, ms) } < 0 {
        let e = io::Error::last_os_error();
        if e.kind() != io::ErrorKind::Interrupted { return Err(e.into()) }
        return Ok(vec![false; autres.len()]);
    }
    if let Some(g) = garde && p[0].revents != 0 {
        match g.read() {
            Ok(_) => {}
            Err(wayland_client::backend::WaylandError::Io(e)) if e.kind() == io::ErrorKind::WouldBlock => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(p[debut..].iter().map(|x| x.revents != 0).collect())
}
