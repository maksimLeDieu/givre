//! Les images de l'écran, demandées au gestionnaire de fenêtres (ext-image-copy-capture), dans la mémoire ordinaire :
//! cela marche partout, même sans carte graphique, comme dans une machine virtuelle.

use std::fs::File;
use std::os::fd::{AsFd, AsRawFd, FromRawFd};
use wayland_client::globals::{GlobalList, GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_buffer::WlBuffer,
    wl_output::{self, Transform, WlOutput},
    wl_registry::WlRegistry,
    wl_shm::{Format, WlShm},
    wl_shm_pool::WlShmPool,
};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop, event_created_child};
use wayland_protocols::ext::{
    foreign_toplevel_list::v1::client::{
        ext_foreign_toplevel_handle_v1::{self as fen, ExtForeignToplevelHandleV1},
        ext_foreign_toplevel_list_v1::{self as liste, ExtForeignToplevelListV1},
    },
    image_capture_source::v1::client::{
        ext_foreign_toplevel_image_capture_source_manager_v1::ExtForeignToplevelImageCaptureSourceManagerV1, ext_image_capture_source_v1::ExtImageCaptureSourceV1,
        ext_output_image_capture_source_manager_v1::ExtOutputImageCaptureSourceManagerV1,
    },
    image_copy_capture::v1::client::{
        ext_image_copy_capture_frame_v1::{self as trame, ExtImageCopyCaptureFrameV1, FailureReason},
        ext_image_copy_capture_manager_v1::{ExtImageCopyCaptureManagerV1, Options},
        ext_image_copy_capture_session_v1::{self as seance, ExtImageCopyCaptureSessionV1},
    },
};

pub type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fenetre {
    pub id: String,
    pub app: String,
    pub titre: String,
}

/// Ce que l'on filme.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Ecran(String),
    /// Le nom que le gestionnaire de fenêtres lui donne, le même pour tous les programmes.
    Fenetre(String),
}

/// L'ordre des couleurs dans la mémoire, dit comme ffmpeg le dit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ordre {
    Bgr0,
    Rgb0,
}

impl Ordre {
    pub fn mot(self) -> &'static str {
        match self {
            Self::Bgr0 => "bgr0",
            Self::Rgb0 => "rgb0",
        }
    }
    fn du_format(f: Format) -> Option<Self> {
        match f {
            Format::Xrgb8888 | Format::Argb8888 => Some(Self::Bgr0),
            Format::Xbgr8888 | Format::Abgr8888 => Some(Self::Rgb0),
            _ => None,
        }
    }
}

/// Une image entière, quatre octets par point, sans trou au bout des lignes.
#[derive(Clone, Debug)]
pub struct Image {
    pub large: u32,
    pub haut: u32,
    pub ordre: Ordre,
    pub points: Vec<u8>,
}

struct Etat {
    ecrans: Vec<(WlOutput, String)>,
    fenetres: Vec<(ExtForeignToplevelHandleV1, Fenetre)>,
    taille: (u32, u32),
    formats: Vec<Format>,
    /// Le gestionnaire de fenêtres a (re)dit la taille et les formats.
    dit: bool,
    finie: bool,
    prete: Option<Result<(), FailureReason>>,
    /// Comment l'image est tournée dans la mémoire : un écran debout, ou l'écran d'une machine virtuelle.
    tour: Transform,
}

struct Tampon {
    large: u32,
    haut: u32,
    format: Format,
    fichier: File,
    carte: *mut libc::c_void,
    pool: WlShmPool,
    tampon: WlBuffer,
}

// la mémoire partagée n'est lue que par le fil qui tient la prise
unsafe impl Send for Tampon {}

impl Tampon {
    fn octets(&self) -> usize {
        self.large as usize * self.haut as usize * 4
    }
    fn nouveau(shm: &WlShm, h: &QueueHandle<Etat>, (large, haut): (u32, u32), format: Format) -> Res<Self> {
        let octets = large as usize * haut as usize * 4;
        let taille = i32::try_from(octets)?;
        let fd = unsafe { libc::memfd_create(c"givre-film".as_ptr(), libc::MFD_CLOEXEC) };
        if fd < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        let fichier = unsafe { File::from_raw_fd(fd) };
        fichier.set_len(octets as u64)?;
        let carte = unsafe { libc::mmap(std::ptr::null_mut(), octets, libc::PROT_READ, libc::MAP_SHARED, fichier.as_raw_fd(), 0) };
        if carte == libc::MAP_FAILED {
            return Err(std::io::Error::last_os_error().into());
        }
        let pool = shm.create_pool(fichier.as_fd(), taille, h, ());
        let tampon = pool.create_buffer(0, large as i32, haut as i32, large as i32 * 4, format, h, ());
        Ok(Self { large, haut, format, fichier, carte, pool, tampon })
    }
    fn copie(&self, tour: Transform, dans: &mut Image) {
        dans.ordre = Ordre::du_format(self.format).unwrap_or(Ordre::Bgr0);
        // le gestionnaire de fenêtres a dit « prête » : il n'écrit plus dedans
        let points = unsafe { std::slice::from_raw_parts(self.carte.cast::<u8>(), self.octets()) };
        (dans.large, dans.haut) = redresse(points, (self.large, self.haut), tour, &mut dans.points);
    }
}

/// Remet l'image à l'endroit et donne sa taille : couchée dans la mémoire, elle change de largeur et de hauteur.
fn redresse(points: &[u8], (l, h): (u32, u32), tour: Transform, vers: &mut Vec<u8>) -> (u32, u32) {
    let (tl, th) = (l as usize, h as usize);
    vers.clear();
    match tour {
        Transform::Flipped180 => points.chunks_exact(tl * 4).rev().for_each(|ligne| vers.extend_from_slice(ligne)),
        Transform::_90 | Transform::_270 | Transform::Flipped90 | Transform::Flipped270 => {
            for y in 0..tl {
                for x in 0..th {
                    let (bx, by) = match tour {
                        Transform::_90 => (y, th - 1 - x),
                        Transform::_270 => (tl - 1 - y, x),
                        Transform::Flipped90 => (y, x),
                        _ => (tl - 1 - y, th - 1 - x),
                    };
                    let i = (by * tl + bx) * 4;
                    vers.extend_from_slice(&points[i..i + 4]);
                }
            }
            return (h, l);
        }
        Transform::_180 => points.as_chunks::<4>().0.iter().rev().for_each(|p| vers.extend_from_slice(p)),
        Transform::Flipped => points.chunks_exact(tl * 4).for_each(|ligne| ligne.as_chunks::<4>().0.iter().rev().for_each(|p| vers.extend_from_slice(p))),
        _ => vers.extend_from_slice(points),
    }
    (l, h)
}

impl Drop for Tampon {
    fn drop(&mut self) {
        self.tampon.destroy();
        self.pool.destroy();
        unsafe { libc::munmap(self.carte, self.octets()) };
        let _ = &self.fichier;
    }
}

pub struct Prise {
    file: EventQueue<Etat>,
    etat: Etat,
    shm: WlShm,
    seance: ExtImageCopyCaptureSessionV1,
    tampon: Option<Tampon>,
}

fn ouvre() -> Res<(GlobalList, EventQueue<Etat>, Etat)> {
    let conn = Connection::connect_to_env()?;
    let (g, mut file) = registry_queue_init::<Etat>(&conn)?;
    let h = file.handle();
    let mut etat = Etat { ecrans: vec![], fenetres: vec![], taille: (0, 0), formats: vec![], dit: false, finie: false, prete: None, tour: Transform::Normal };
    for o in g.contents().clone_list().iter().filter(|o| o.interface == WlOutput::interface().name && o.version >= 4) {
        let ecran = g.registry().bind(o.name, 4, &h, ());
        etat.ecrans.push((ecran, String::new()));
    }
    let _: ExtForeignToplevelListV1 = g.bind(&h, 1..=1, ())?;
    // un tour pour les objets, un tour pour ce qu'ils disent d'eux
    file.roundtrip(&mut etat)?;
    file.roundtrip(&mut etat)?;
    Ok((g, file, etat))
}

/// Les fenêtres ouvertes, la dernière ouverte d'abord.
pub fn fenetres() -> Res<Vec<Fenetre>> {
    let (_, _, etat) = ouvre()?;
    Ok(etat.fenetres.into_iter().map(|(_, f)| f).filter(|f| !f.id.is_empty() && !f.titre.is_empty()).rev().collect())
}

impl Prise {
    pub fn nouvelle(source: &Source) -> Res<Self> {
        let (g, mut file, mut etat) = ouvre()?;
        let h = file.handle();
        let image: ExtImageCaptureSourceV1 = match source {
            Source::Ecran(nom) => {
                let (e, _) = etat.ecrans.iter().find(|(_, n)| n == nom).or(etat.ecrans.first()).ok_or("aucun écran")?;
                g.bind::<ExtOutputImageCaptureSourceManagerV1, _, _>(&h, 1..=1, ())?.create_source(e, &h, ())
            }
            Source::Fenetre(id) => {
                let (f, _) = etat.fenetres.iter().find(|(_, f)| &f.id == id).ok_or("cette fenêtre n'est plus là")?;
                g.bind::<ExtForeignToplevelImageCaptureSourceManagerV1, _, _>(&h, 1..=1, ())?.create_source(f, &h, ())
            }
        };
        let seance = g.bind::<ExtImageCopyCaptureManagerV1, _, _>(&h, 1..=1, ())?.create_session(&image, Options::PaintCursors, &h, ());
        while !etat.dit && !etat.finie {
            file.blocking_dispatch(&mut etat)?;
        }
        let shm = g.bind(&h, 1..=1, ())?;
        Ok(Self { file, etat, shm, seance, tampon: None })
    }

    /// Attend la prochaine image. Faux : il n'y en aura plus, la fenêtre est fermée ou l'écran débranché.
    /// Tant que rien ne bouge, elle ne vient pas : filmer un écran immobile ne coûte presque rien.
    pub fn suivante(&mut self, dans: &mut Image) -> Res<bool> {
        loop {
            if self.etat.finie {
                return Ok(false);
            }
            let format = self.etat.formats.iter().copied().find(|f| Ordre::du_format(*f).is_some()).ok_or("aucun format d'image connu")?;
            let taille = self.etat.taille;
            if self.tampon.as_ref().is_none_or(|t| (t.large, t.haut) != taille || t.format != format) {
                self.tampon = Some(Tampon::nouveau(&self.shm, &self.file.handle(), taille, format)?);
            }
            let Some(t) = &self.tampon else { continue };
            let f = self.seance.create_frame(&self.file.handle(), ());
            f.attach_buffer(&t.tampon);
            f.damage_buffer(0, 0, t.large as i32, t.haut as i32);
            f.capture();
            self.etat.prete = None;
            while self.etat.prete.is_none() && !self.etat.finie {
                self.file.blocking_dispatch(&mut self.etat)?;
            }
            f.destroy();
            match self.etat.prete.take() {
                Some(Ok(())) => {
                    t.copie(self.etat.tour, dans);
                    return Ok(true);
                }
                Some(Err(FailureReason::Stopped)) | None => return Ok(false),
                // la taille a changé entre-temps : la nouvelle est dite, on recommence
                Some(Err(_)) => {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    self.file.roundtrip(&mut self.etat)?;
                }
            }
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Etat {
    fn event(_: &mut Self, _: &WlRegistry, _: <WlRegistry as Proxy>::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<WlOutput, ()> for Etat {
    fn event(e: &mut Self, o: &WlOutput, dit: wl_output::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_output::Event::Name { name } = dit
            && let Some(x) = e.ecrans.iter_mut().find(|x| &x.0 == o)
        {
            x.1 = name;
        }
    }
}

impl Dispatch<ExtForeignToplevelListV1, ()> for Etat {
    fn event(e: &mut Self, _: &ExtForeignToplevelListV1, dit: liste::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let liste::Event::Toplevel { toplevel } = dit {
            e.fenetres.push((toplevel, Fenetre::default()));
        }
    }
    event_created_child!(Etat, ExtForeignToplevelListV1, [liste::EVT_TOPLEVEL_OPCODE => (ExtForeignToplevelHandleV1, ())]);
}

impl Dispatch<ExtForeignToplevelHandleV1, ()> for Etat {
    fn event(e: &mut Self, o: &ExtForeignToplevelHandleV1, dit: fen::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        let Some(i) = e.fenetres.iter().position(|x| &x.0 == o) else { return };
        let f = &mut e.fenetres[i].1;
        match dit {
            fen::Event::Identifier { identifier } => f.id = identifier,
            fen::Event::AppId { app_id } => f.app = app_id,
            fen::Event::Title { title } => f.titre = title,
            fen::Event::Closed => _ = e.fenetres.remove(i),
            _ => {}
        }
    }
}

impl Dispatch<ExtImageCopyCaptureSessionV1, ()> for Etat {
    fn event(e: &mut Self, _: &ExtImageCopyCaptureSessionV1, dit: seance::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        // une nouvelle annonce remplace toute l'ancienne
        if e.dit && matches!(dit, seance::Event::BufferSize { .. } | seance::Event::ShmFormat { .. }) {
            e.dit = false;
            e.formats.clear();
        }
        match dit {
            seance::Event::BufferSize { width, height } => e.taille = (width, height),
            seance::Event::ShmFormat { format: WEnum::Value(f) } => e.formats.push(f),
            seance::Event::Done => e.dit = true,
            seance::Event::Stopped => e.finie = true,
            _ => {}
        }
    }
}

impl Dispatch<ExtImageCopyCaptureFrameV1, ()> for Etat {
    fn event(e: &mut Self, _: &ExtImageCopyCaptureFrameV1, dit: trame::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match dit {
            trame::Event::Transform { transform } => e.tour = transform.into_result().unwrap_or(Transform::Normal),
            trame::Event::Ready => e.prete = Some(Ok(())),
            trame::Event::Failed { reason } => e.prete = Some(Err(reason.into_result().unwrap_or(FailureReason::Unknown))),
            _ => {}
        }
    }
}

delegate_noop!(Etat: ignore WlShm);
delegate_noop!(Etat: ignore WlShmPool);
delegate_noop!(Etat: ignore WlBuffer);
delegate_noop!(Etat: ExtImageCaptureSourceV1);
delegate_noop!(Etat: ExtOutputImageCaptureSourceManagerV1);
delegate_noop!(Etat: ExtForeignToplevelImageCaptureSourceManagerV1);
delegate_noop!(Etat: ExtImageCopyCaptureManagerV1);

#[cfg(test)]
mod tests {
    use super::*;

    /// Ce que fait le gestionnaire de fenêtres : retourner d'abord, puis tourner vers la gauche.
    fn tourne(im: &[u8], (l, h): (usize, usize), miroir: bool, quarts: usize) -> (Vec<u8>, (usize, usize)) {
        let point = |im: &[u8], l: usize, x: usize, y: usize| im[(y * l + x) * 4..][..4].to_vec();
        let mut r = im.to_vec();
        let (mut l, mut h) = (l, h);
        if miroir {
            r = (0..h).flat_map(|y| (0..l).rev().map(move |x| (x, y))).flat_map(|(x, y)| point(im, l, x, y)).collect();
        }
        for _ in 0..quarts {
            let avant = r.clone();
            r = (0..l).rev().flat_map(|x| (0..h).map(move |y| (x, y))).flat_map(|(x, y)| point(&avant, l, x, y)).collect();
            (l, h) = (h, l);
        }
        (r, (l, h))
    }

    #[test]
    fn l_image_revient_a_l_endroit() {
        let im: Vec<u8> = (0..6u8).flat_map(|i| [i; 4]).collect();
        let tours = [Transform::Normal, Transform::_90, Transform::_180, Transform::_270, Transform::Flipped, Transform::Flipped90, Transform::Flipped180, Transform::Flipped270];
        for (i, t) in tours.into_iter().enumerate() {
            let (memoire, (l, h)) = tourne(&im, (3, 2), i > 3, i % 4);
            let mut r = vec![];
            assert_eq!(redresse(&memoire, (l as u32, h as u32), t, &mut r), (3, 2), "{t:?}");
            assert_eq!(r, im, "{t:?}");
        }
    }
}
