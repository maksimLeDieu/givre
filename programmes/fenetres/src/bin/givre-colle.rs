//! givre-colle: writes a text (standard input) or a picture (--fichier x.png --type image/png) where the person is typing, by pasting it.
//!   --attendre <app-id>  first waits, 2 s at most, until that window is no longer the active one (the assistant, the window of the copies)
//!   --garde              leaves what was pasted in the clipboard, instead of giving the old one back
//! Leaves with 0: pasted. 1: impossible. 2: wrong use. 3: no window to paste into, the text waits in the clipboard. 4: keys sent, the program asked for nothing.
//!
//! How the window manager merges two keyboards (smithay, input/keyboard): all of them feed ONE state. So Super still held by the person would
//! turn our Ctrl+V into Super+Ctrl+V. But it also counts our keys and theirs as the same source: when we let Super go, it is let go for good, and
//! their own release is then ignored. That is what `touches` does first. And a keyboard with its own keymap makes it build that state again from
//! nothing: NumLock, CapsLock and the second layout would be lost after each paste. So we borrow the keymap of the person (`no_keymap`)
//! and look for the V in it, whatever the layout is; ours serves only when the layout has no V (Greek, Russian).
use cosmic_protocols::keyboard_layout::v1::client::{zcosmic_keyboard_layout_manager_v1::ZcosmicKeyboardLayoutManagerV1, zcosmic_keyboard_layout_v1::{self as groupe, ZcosmicKeyboardLayoutV1}};
use fenetres::{Res, attends, dossier, monde::Monde};
use std::{
    collections::HashMap,
    fs::File,
    io::{self, Read, Write},
    os::fd::{AsFd, AsRawFd, OwnedFd},
    process::exit,
    sync::{Arc, atomic::{AtomicUsize, Ordering}},
    time::{Duration, Instant},
};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, backend::ObjectId, delegate_noop, event_created_child,
    protocol::{wl_keyboard::{self, WlKeyboard}, wl_seat::{self, WlSeat}},
};
use wayland_protocols::ext::data_control::v1::client::{
    ext_data_control_device_v1::{self as prise, ExtDataControlDeviceV1}, ext_data_control_manager_v1::ExtDataControlManagerV1,
    ext_data_control_offer_v1::{self as offre, ExtDataControlOfferV1}, ext_data_control_source_v1::{self as source, ExtDataControlSourceV1},
};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::{zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1, zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1};
use xkbcommon::xkb;

/// The mark of the password managers: `givre-copies --garde` (wl-paste, cliphist) leaves out a copy that has it.
const SECRET: &str = "x-kde-passwordManagerHint";
const TEXTE: [&str; 5] = ["text/plain;charset=utf-8", "text/plain", "UTF8_STRING", "STRING", "TEXT"];
/// Where Ctrl+V means something else and Ctrl+Shift+V pastes (compared without capitals).
const TERMINAUX: [&str; 26] = [
    "com.system76.cosmicterm", "org.givre.claudecode", "kitty", "alacritty", "org.wezfurlong.wezterm", "com.mitchellh.ghostty", "foot", "footclient", "org.kde.konsole", "konsole", "org.gnome.terminal",
    "gnome-terminal-server", "org.gnome.console", "org.gnome.ptyxis", "app.devsuite.ptyxis", "xfce4-terminal", "io.elementary.terminal", "com.gexperts.tilix", "tilix", "terminator", "com.raggesilver.blackbox", "org.kde.yakuake", "yakuake", "guake", "rio", "dev.warp.warp",
];
/// The window manager says at most every 150 ms who is active, and gives the keyboard back at the same rhythm.
const CALME: Duration = Duration::from_millis(170);
const LIMITE: usize = 256 << 20;

type Donnees = Arc<Vec<(String, Arc<Vec<u8>>)>>;

/// The clipboard and the keyboard.
struct Presse {
    offres: HashMap<ObjectId, (ExtDataControlOfferV1, Vec<String>)>,
    choisie: Option<ObjectId>,
    recue: bool,
    clavier: Option<String>,
    groupe: u32,
    /// What the clipboard of ours holds now, by source.
    donnees: HashMap<ObjectId, Donnees>,
    /// The moment of the last demand that is not the one of a clipboard watcher.
    demande: Option<Instant>,
    remplacee: Option<ObjectId>,
    ecritures: Arc<AtomicUsize>,
}

impl Dispatch<ExtDataControlDeviceV1, ()> for Presse {
    fn event(p: &mut Self, _: &ExtDataControlDeviceV1, e: prise::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match e {
            prise::Event::DataOffer { id } => { p.offres.insert(id.id(), (id, vec![])); }
            prise::Event::Selection { id } => {
                let n = id.map(|o| o.id());
                if let Some(v) = std::mem::replace(&mut p.choisie, n.clone()) && Some(&v) != n.as_ref() && let Some((o, _)) = p.offres.remove(&v) { o.destroy() }
                p.recue = true;
            }
            prise::Event::PrimarySelection { id: Some(o) } => { if let Some((o, _)) = p.offres.remove(&o.id()) { o.destroy() } }
            _ => {}
        }
    }
    event_created_child!(Presse, ExtDataControlDeviceV1, [prise::EVT_DATA_OFFER_OPCODE => (ExtDataControlOfferV1, ())]);
}
impl Dispatch<ExtDataControlOfferV1, ()> for Presse {
    fn event(p: &mut Self, o: &ExtDataControlOfferV1, e: offre::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let offre::Event::Offer { mime_type } = e && let Some((_, l)) = p.offres.get_mut(&o.id()) && !l.contains(&mime_type) { l.push(mime_type) }
    }
}
impl Dispatch<ExtDataControlSourceV1, ()> for Presse {
    fn event(p: &mut Self, o: &ExtDataControlSourceV1, e: source::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match e {
            source::Event::Send { mime_type, fd } => {
                if mime_type != SECRET { p.demande = Some(Instant::now()) }
                let Some(d) = p.donnees.get(&o.id()).and_then(|d| d.iter().find(|(m, _)| *m == mime_type)).map(|(_, d)| d.clone()) else { return };
                let n = p.ecritures.clone();
                n.fetch_add(1, Ordering::SeqCst);
                // a program may read slowly: never in the loop that talks to the window manager
                std::thread::spawn(move || { let _ = File::from(fd).write_all(&d); n.fetch_sub(1, Ordering::SeqCst); });
            }
            source::Event::Cancelled => { p.remplacee = Some(o.id()); p.donnees.remove(&o.id()); o.destroy() }
            _ => {}
        }
    }
}
impl Dispatch<WlKeyboard, ()> for Presse {
    fn event(p: &mut Self, _: &WlKeyboard, e: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_keyboard::Event::Keymap { format: WEnum::Value(wl_keyboard::KeymapFormat::XkbV1), fd, size } = e { p.clavier = lis_clavier(fd, size as usize) }
    }
}
impl Dispatch<ZcosmicKeyboardLayoutV1, ()> for Presse {
    fn event(p: &mut Self, _: &ZcosmicKeyboardLayoutV1, e: groupe::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) { if let groupe::Event::Group { group } = e { p.groupe = group } }
}
impl Dispatch<WlSeat, ()> for Presse { fn event(_: &mut Self, _: &WlSeat, _: wl_seat::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {} }
delegate_noop!(Presse: ExtDataControlManagerV1);
delegate_noop!(Presse: ZwpVirtualKeyboardManagerV1);
delegate_noop!(Presse: ZwpVirtualKeyboardV1);
delegate_noop!(Presse: ZcosmicKeyboardLayoutManagerV1);

/// The keymap comes in a file that must be mapped, not read (its place in the file is shared).
fn lis_clavier(fd: OwnedFd, n: usize) -> Option<String> {
    let p = unsafe { libc::mmap(std::ptr::null_mut(), n, libc::PROT_READ, libc::MAP_PRIVATE, fd.as_raw_fd(), 0) };
    if n == 0 || p == libc::MAP_FAILED { return None }
    let t = String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(p as *const u8, n) }).trim_end_matches('\0').to_owned();
    unsafe { libc::munmap(p, n) };
    Some(t)
}

/// The keys (as the kernel counts them) that give Ctrl, Shift and V in this layout, and all those that the person may be holding.
struct Touches { ctrl: u32, maj: u32, v: u32, tenues: Vec<u32> }
fn cherche(texte: &str, groupe: u32) -> Option<Touches> {
    let c = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
    let k = xkb::Keymap::new_from_string(&c, texte.to_owned(), xkb::KEYMAP_FORMAT_TEXT_V1, xkb::KEYMAP_COMPILE_NO_FLAGS)?;
    let code = |s: xkb::Keysym| (k.min_keycode().raw().max(8)..=k.max_keycode().raw().min(255)).find(|&c| {
        let n = k.num_layouts_for_key(c.into());
        n > 0 && k.key_get_syms_by_level(c.into(), if groupe < n { groupe } else { 0 }, 0).first() == Some(&s)
    }).map(|c| c - 8);
    use xkb::Keysym as S;
    let tenues = [S::Control_L, S::Control_R, S::Shift_L, S::Shift_R, S::Alt_L, S::Alt_R, S::Meta_L, S::Super_L, S::Super_R, S::Hyper_L, S::ISO_Level3_Shift, S::ISO_Level5_Shift];
    Some(Touches { ctrl: code(S::Control_L)?, maj: code(S::Shift_L)?, v: code(S::v)?, tenues: tenues.into_iter().filter_map(code).collect() })
}
/// Three keys that no real keyboard has at these places: the V may still be down on the real one.
const CLAVIER: &str = "xkb_keymap {\nxkb_keycodes \"g\" { minimum = 8; maximum = 255; <CTL> = 246; <MAJ> = 247; <V> = 248; };\nxkb_types \"g\" { include \"complete\" };\nxkb_compatibility \"g\" { include \"complete\" };\nxkb_symbols \"g\" { key <CTL> { [ Control_L ] }; key <MAJ> { [ Shift_L ] }; key <V> { [ v, V ] }; modifier_map Control { <CTL> }; modifier_map Shift { <MAJ> }; };\n};\n\0";

fn memoire(b: &[u8]) -> io::Result<File> {
    let fd = unsafe { libc::memfd_create(c"givre-colle".as_ptr(), libc::MFD_CLOEXEC) };
    if fd < 0 { return Err(io::Error::last_os_error()) }
    let mut f: File = unsafe { <OwnedFd as std::os::fd::FromRawFd>::from_raw_fd(fd) }.into();
    f.write_all(b)?;
    Ok(f)
}

struct Colle { conn: Connection, qm: EventQueue<Monde>, monde: Monde, qp: EventQueue<Presse>, presse: Presse, gerant: ExtDataControlManagerV1, prise: ExtDataControlDeviceV1, claviers: ZwpVirtualKeyboardManagerV1, siege: WlSeat }

impl Colle {
    fn ouvre() -> Res<Colle> {
        let conn = Connection::connect_to_env()?;
        let (g, qm, monde) = Monde::ouvre(&conn)?;
        let qp = conn.new_event_queue::<Presse>();
        let h = qp.handle();
        let siege: WlSeat = g.bind(&h, 1..=7, ())?;
        let gerant: ExtDataControlManagerV1 = g.bind(&h, 1..=1, ())?;
        let claviers: ZwpVirtualKeyboardManagerV1 = g.bind(&h, 1..=1, ())?;
        let k = siege.get_keyboard(&h, ());
        if let Ok(l) = g.bind::<ZcosmicKeyboardLayoutManagerV1, _, _>(&h, 1..=1, ()) { l.get_keyboard_layout(&k, &h, ()); }
        let prise = gerant.get_data_device(&siege, &h, ());
        let presse = Presse { offres: HashMap::new(), choisie: None, recue: false, clavier: None, groupe: 0, donnees: HashMap::new(), demande: None, remplacee: None, ecritures: Arc::default() };
        Ok(Colle { conn, qm, monde, qp, presse, gerant, prise, claviers, siege })
    }
    fn tour(&mut self, autres: &[(i32, i16)], fin: Option<Instant>) -> Res<Vec<bool>> {
        let r = attends(&self.conn, autres, fin)?;
        self.qm.dispatch_pending(&mut self.monde)?;
        self.qp.dispatch_pending(&mut self.presse)?;
        Ok(r)
    }
    /// Listens until `ok`, or until `fin`. True: `ok` came.
    fn jusque(&mut self, fin: Instant, mut ok: impl FnMut(&mut Colle) -> bool) -> Res<bool> {
        loop {
            if ok(self) { return Ok(true) }
            let t = Instant::now();
            if t >= fin { return Ok(false) }
            // `ok` may wait for a silence, that no event announces
            self.tour(&[], Some(fin.min(t + Duration::from_millis(25))))?;
        }
    }
    fn synchro(&mut self) -> Res<()> {
        self.qm.roundtrip(&mut self.monde)?;
        self.qp.roundtrip(&mut self.presse)?;
        Ok(())
    }

    /// Everything the clipboard holds now, in all its types. Must be read before we take its place. A type that does not come in time is left out.
    fn ancien(&mut self) -> Res<Vec<(String, Arc<Vec<u8>>)>> {
        let fin = Instant::now() + Duration::from_millis(1500);
        self.jusque(fin, |c| c.presse.recue)?;
        self.synchro()?; // the types of the offer
        let Some((o, types)) = self.presse.choisie.as_ref().and_then(|i| self.presse.offres.get(i)).cloned() else { return Ok(vec![]) };
        let mut tubes: Vec<(String, Option<io::PipeReader>, Vec<u8>)> = vec![];
        for t in types {
            let (l, e) = io::pipe()?;
            unsafe { libc::fcntl(l.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) };
            o.receive(t.clone(), e.as_fd());
            self.conn.flush()?; // our end is closed after this line: the end of the data is seen
            tubes.push((t, Some(l), vec![]));
        }
        let mut fini = vec![false; tubes.len()];
        while fini.iter().any(|f| !f) && Instant::now() < fin {
            let i: Vec<usize> = (0..tubes.len()).filter(|&i| !fini[i]).collect();
            let fds: Vec<(i32, i16)> = i.iter().map(|&i| (tubes[i].1.as_ref().unwrap().as_raw_fd(), libc::POLLIN)).collect();
            for (n, pret) in self.tour(&fds, Some(fin))?.into_iter().enumerate() {
                let (_, l, d) = &mut tubes[i[n]];
                if !pret { continue }
                let mut b = [0u8; 65536];
                loop {
                    match l.as_mut().unwrap().read(&mut b) {
                        Ok(0) => { fini[i[n]] = true; break }
                        Ok(k) => { d.extend_from_slice(&b[..k]); if d.len() > LIMITE { break } }
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                        Err(_) => { d.clear(); fini[i[n]] = true; break }
                    }
                }
            }
        }
        Ok(tubes.into_iter().zip(fini).filter(|((_, _, d), f)| *f && !d.is_empty() && d.len() <= LIMITE).map(|((t, _, d), _)| (t, Arc::new(d))).collect())
    }
    fn offre(&mut self, d: Vec<(String, Arc<Vec<u8>>)>) -> ObjectId {
        let s = self.gerant.create_data_source(&self.qp.handle(), ());
        for (t, _) in &d { s.offer(t.clone()) }
        self.presse.donnees.insert(s.id(), Arc::new(d));
        self.prise.set_selection(Some(&s));
        s.id()
    }
    /// Ctrl+V, or Ctrl+Shift+V.
    fn touches(&mut self, terminal: bool) -> Res<()> {
        let trouve = self.presse.clavier.as_deref().and_then(|t| cherche(t, self.presse.groupe));
        let k = self.claviers.create_virtual_keyboard(&self.siege, &self.qp.handle(), ());
        let t0 = Instant::now();
        let ms = |t: Instant| (t - t0).as_millis() as u32;
        let t = match trouve {
            Some(t) => { let f = memoire(b"\0")?; k.keymap(0, f.as_fd(), 1); t }
            None => { let f = memoire(CLAVIER.as_bytes())?; k.keymap(1, f.as_fd(), CLAVIER.len() as u32); Touches { ctrl: 238, maj: 239, v: 240, tenues: vec![] } }
        };
        for c in &t.tenues { k.key(0, *c, 0) }
        let frappe = |c: u32, e: u32, attente: u64| -> Res<()> { k.key(ms(Instant::now()), c, e); self.conn.flush()?; std::thread::sleep(Duration::from_millis(attente)); Ok(()) };
        frappe(t.ctrl, 1, 4)?;
        if terminal { frappe(t.maj, 1, 4)? }
        frappe(t.v, 1, 12)?;
        frappe(t.v, 0, 4)?;
        if terminal { frappe(t.maj, 0, 2)? }
        frappe(t.ctrl, 0, 0)?;
        k.destroy();
        if t.tenues.is_empty() {
            // our own keymap stays in place until the next key of another keyboard: a release of nothing on a borrowed one puts theirs back now
            let k = self.claviers.create_virtual_keyboard(&self.siege, &self.qp.handle(), ());
            let f = memoire(b"\0")?;
            k.keymap(0, f.as_fd(), 1);
            k.key(0, 238, 0);
            k.destroy();
        }
        self.synchro()
    }

    fn travaille(&mut self, a: &Demande, contenu: Arc<Vec<u8>>, dit: &mut Option<io::PipeWriter>) -> Res<()> {
        let mut fini = |c: u8| if let Some(mut d) = dit.take() { let _ = d.write_all(&[c]); };
        self.synchro()?;
        let vieux = if a.garde { vec![] } else { self.ancien()? };
        self.jusque(Instant::now() + Duration::from_secs(3), |c| c.monde.pret())?;
        // the right window: not the one that hides itself, and the same one long enough for the keyboard to have followed
        let mut vue: Option<(String, Instant)> = None;
        let la = self.jusque_calme(Instant::now() + Duration::from_secs(2) + CALME, a, &mut vue)?;
        let mut d: Vec<(String, Arc<Vec<u8>>)> = match &a.genre { Some(g) => vec![(g.clone(), contenu)], None => TEXTE.iter().map(|t| (t.to_string(), contenu.clone())).collect() };
        if !a.garde && la { d.push((SECRET.into(), Arc::new(b"secret".to_vec()))) }
        let nous = self.offre(d);
        self.synchro()?;
        if !la { fini(3); return self.sert() }
        let terminal = self.monde.active().is_some_and(|f| TERMINAUX.contains(&f.app.to_lowercase().as_str()));
        // the watchers of the clipboard ask first: what is asked after the keys comes from the window
        let t = Instant::now() + Duration::from_millis(30);
        self.jusque(t, |_| false)?;
        self.presse.demande = None;
        self.touches(terminal)?;
        let pris = self.jusque(Instant::now() + Duration::from_secs(2), |c| c.presse.demande.is_some() || c.presse.remplacee.is_some())?;
        fini(if pris { 0 } else { 4 });
        if a.garde { return self.sert() }
        // some programs ask several times, for several types
        self.jusque(Instant::now() + Duration::from_secs(3), |c| c.presse.remplacee.is_some() || c.presse.demande.is_none_or(|d| d.elapsed() > Duration::from_millis(300)))?;
        // the person copied something else meanwhile: that is the clipboard now
        if self.presse.remplacee.as_ref() == Some(&nous) { return Ok(()) }
        if vieux.is_empty() { self.prise.set_selection(None); self.synchro()?; return Ok(()) }
        let mut v = vieux;
        // it is in the history already: marked, it does not enter it a second time (nor again after "Tout effacer")
        if !v.iter().any(|(t, _)| t == SECRET) { v.push((SECRET.into(), Arc::new(b"secret".to_vec()))) }
        self.offre(v);
        self.synchro()?;
        self.presse.remplacee = None;
        self.sert()
    }
    fn jusque_calme(&mut self, fin: Instant, a: &Demande, vue: &mut Option<(String, Instant)>) -> Res<bool> {
        loop {
            let n = self.monde.active().filter(|f| a.attendre.as_ref().is_none_or(|p| !f.app.eq_ignore_ascii_case(p)) && a.dans.as_ref().is_none_or(|d| *d == f.id)).map(|f| f.id.clone());
            let now = Instant::now();
            match (n, &vue) {
                (Some(n), Some((v, t))) if n == *v => if now - *t >= CALME { return Ok(true) },
                (Some(n), _) => *vue = Some((n, now)),
                (None, _) => *vue = None,
            }
            if now >= fin { return Ok(false) }
            let reveil = vue.as_ref().map_or(fin, |(_, t)| (*t + CALME).min(fin));
            self.tour(&[], Some(reveil))?;
        }
    }
    /// The clipboard belongs to a living program: we stay, asleep, until something else is copied.
    fn sert(&mut self) -> Res<()> {
        VERROU.with(|v| v.borrow_mut().take());
        while self.presse.remplacee.is_none() { self.tour(&[], None)?; }
        let fin = Instant::now() + Duration::from_secs(10);
        while self.presse.ecritures.load(Ordering::SeqCst) > 0 && Instant::now() < fin { std::thread::sleep(Duration::from_millis(20)) }
        Ok(())
    }
}

thread_local!(static VERROU: std::cell::RefCell<Option<File>> = const { std::cell::RefCell::new(None) });
/// One paste at a time: the next one waits until the old clipboard is back, or it would take our text for it.
fn verrou() -> Option<File> {
    let f = std::fs::OpenOptions::new().write(true).create(true).truncate(false).open(dossier().join("givre-colle.verrou")).ok()?;
    let fin = Instant::now() + Duration::from_secs(8);
    while unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        if Instant::now() > fin { return None }
        std::thread::sleep(Duration::from_millis(10));
    }
    Some(f)
}

struct Demande { fichier: Option<String>, genre: Option<String>, attendre: Option<String>, dans: Option<String>, garde: bool }
fn aide(e: &str) -> ! { eprintln!("givre-colle: {e}\nusage: givre-colle [--fichier <path> --type <mime>] [--attendre <app-id>] [--dans <window>] [--garde] < text\n       givre-colle --active: the name of the window that has the keyboard, for --dans"); exit(2) }
fn rate(e: impl std::fmt::Display) -> ! { eprintln!("givre-colle: {e}"); exit(1) }

/// The window that has the keyboard: the same name for every program, as long as it lives.
fn active() -> Res<Option<String>> {
    let conn = Connection::connect_to_env()?;
    let (_, mut file, mut monde) = Monde::ouvre(&conn)?;
    let fin = Instant::now() + Duration::from_secs(1);
    file.roundtrip(&mut monde)?;
    file.roundtrip(&mut monde)?;
    while !monde.pret() && Instant::now() < fin { attends(&conn, &[], Some(fin))?; file.dispatch_pending(&mut monde)?; }
    Ok(monde.active().map(|f| f.id.clone()))
}

fn main() {
    let mut a = Demande { fichier: None, genre: None, attendre: None, dans: None, garde: false };
    let mut l = std::env::args().skip(1);
    while let Some(x) = l.next() {
        let mut suite = || l.next().filter(|x| !x.is_empty()).unwrap_or_else(|| aide(&format!("{x}: il manque la suite")));
        match x.as_str() {
            "--fichier" => a.fichier = Some(suite()),
            "--type" => a.genre = Some(suite()),
            "--attendre" => a.attendre = Some(suite()),
            "--dans" => a.dans = Some(suite()),
            "--garde" => a.garde = true,
            "--active" => match active() { Ok(Some(f)) => { println!("{f}"); exit(0) } Ok(None) => exit(3), Err(e) => rate(e) },
            _ => aide(&format!("{x} ?")),
        }
    }
    if a.genre.as_deref().is_some_and(|g| g.starts_with("text/plain")) { a.genre = None }
    let mut contenu = vec![];
    let lu = match &a.fichier { Some(f) => File::open(f).and_then(|f| f.take(LIMITE as u64 + 1).read_to_end(&mut contenu)), None => io::stdin().take(LIMITE as u64 + 1).read_to_end(&mut contenu) };
    if let Err(e) = lu { rate(format!("{}: {e}", a.fichier.as_deref().unwrap_or("texte"))) }
    if contenu.is_empty() { aide("rien à coller") }
    if contenu.len() > LIMITE { aide("plus de 256 Mo") }
    if a.genre.is_none() && std::str::from_utf8(&contenu).is_err() { aide("ce n'est pas du texte UTF-8 : dis son type avec --type") }
    // the child pastes, then keeps the clipboard alive; the parent leaves as soon as it is pasted
    let (mut lit, dit) = io::pipe().unwrap_or_else(|e| rate(e));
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
            let Some(v) = verrou() else { rate("un autre collage ne finit pas") };
            VERROU.with(|x| *x.borrow_mut() = Some(v));
            let mut c = Colle::ouvre().unwrap_or_else(|e| rate(e));
            let mut dit = Some(dit);
            if let Err(e) = c.travaille(&a, Arc::new(contenu), &mut dit) && dit.is_some() { rate(e) }
        }
        _ => { drop(dit); let mut r = [1u8]; let _ = lit.read_exact(&mut r); exit(r[0] as i32) }
    }
}

#[cfg(test)]
mod essais {
    use super::*;
    fn clavier(l: &str, v: &str) -> String {
        let c = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        xkb::Keymap::new_from_names(&c, "", "", l, v, None, xkb::KEYMAP_COMPILE_NO_FLAGS).unwrap().get_as_string(xkb::KEYMAP_FORMAT_TEXT_V1)
    }
    #[test]
    fn le_v_de_chaque_clavier() {
        let v = |l, var, g| cherche(&clavier(l, var), g).map(|t| (t.ctrl, t.maj, t.v));
        assert_eq!(v("fr", "", 0), Some((29, 42, 47)));
        assert_eq!(v("us", "", 0), Some((29, 42, 47)));
        assert_eq!(v("fr", "bepo", 0), Some((29, 42, 22)));
        assert_eq!(v("us", "dvorak", 0), Some((29, 42, 52)));
        assert_eq!(v("fr,us", ",dvorak", 1), Some((29, 42, 52)));
        assert_eq!(v("ru", "", 0), None); // our own keymap then
    }
    #[test]
    fn super_et_maj_sont_relaches() { let t = cherche(&clavier("fr", ""), 0).unwrap(); for c in [29, 97, 42, 54, 56, 100, 125, 126] { assert!(t.tenues.contains(&c), "{c}") } assert!(!t.tenues.contains(&47)) }
    #[test]
    fn notre_clavier_se_compile() {
        let t = cherche(CLAVIER.trim_end_matches('\0'), 0).unwrap();
        assert_eq!((t.ctrl, t.maj, t.v), (238, 239, 240));
    }
    #[test]
    fn terminaux_en_minuscules() { for t in TERMINAUX { assert_eq!(t, t.to_lowercase()) } }
}
