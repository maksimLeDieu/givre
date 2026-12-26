//! Pendant un film : le point rouge dans la barre, et l'écran qui ne s'éteint pas.

use crate::fenetre::Message;
use cosmic::iced::stream;
use futures::channel::mpsc::Sender;
use futures::{SinkExt, Stream};
use zbus::{Connection, interface};

struct Point(Sender<Message>);

#[interface(name = "org.kde.StatusNotifierItem")]
impl Point {
    /// Un clic montre la pastille : pause, micro, arrêter.
    async fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.0.send(Message::Montre).await;
    }
    async fn secondary_activate(&mut self, _x: i32, _y: i32) {
        let _ = self.0.send(Message::Montre).await;
    }
    #[zbus(property)]
    fn id(&self) -> &str {
        "org.givre.Film"
    }
    #[zbus(property)]
    fn title(&self) -> &str {
        "Film en cours"
    }
    #[zbus(property)]
    fn category(&self) -> &str {
        "ApplicationStatus"
    }
    #[zbus(property)]
    fn status(&self) -> &str {
        "Active"
    }
    #[zbus(property)]
    fn icon_name(&self) -> &str {
        ""
    }
    #[zbus(property)]
    fn icon_pixmap(&self) -> Vec<(i32, i32, Vec<u8>)> {
        vec![(COTE, COTE, rond())]
    }
    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }
}

const COTE: i32 = 48;

/// Un rond rouge dans un cercle blanc, comme sur une caméra : alpha, rouge, vert, bleu.
fn rond() -> Vec<u8> {
    let c = COTE as f32 / 2.;
    // la part d'un point couverte par un disque de ce rayon
    let part = |d: f32, r: f32| (r - d + 0.5).clamp(0., 1.);
    let points = (0..COTE * COTE).map(|i| {
        let d = ((i % COTE) as f32 + 0.5 - c).hypot((i / COTE) as f32 + 0.5 - c);
        let (rouge, cercle) = (part(d, 12.5), part(d, 21.) - part(d, 17.5));
        if rouge > 0. { [(rouge * 255.) as u8, 255, 82, 92] } else { [(cercle * 235.) as u8, 255, 255, 255] }
    });
    points.flatten().collect()
}

/// Tout s'en va avec la connexion, à la fin du film.
pub fn point() -> impl Stream<Item = Message> {
    stream::channel(4, async |dit| {
        let essai = async {
            let c = Connection::session().await?;
            // le PC ne se met pas en veille au milieu d'un long film que personne ne touche
            let veille = c
                .call_method(Some("org.freedesktop.ScreenSaver"), "/org/freedesktop/ScreenSaver", Some("org.freedesktop.ScreenSaver"), "Inhibit", &("Filmer l'écran", "Un film est en cours"))
                .await;
            if let Err(e) = veille {
                eprintln!("veille : {e}");
            }
            c.object_server().at("/StatusNotifierItem", Point(dit)).await?;
            let nom = c.unique_name().map(ToString::to_string).unwrap_or_default();
            c.call_method(Some("org.kde.StatusNotifierWatcher"), "/StatusNotifierWatcher", Some("org.kde.StatusNotifierWatcher"), "RegisterStatusNotifierItem", &nom.as_str()).await?;
            zbus::Result::Ok(c)
        };
        match essai.await {
            Ok(_connexion) => std::future::pending::<()>().await,
            Err(e) => {
                eprintln!("barre : {e}");
                std::future::pending::<()>().await
            }
        }
    })
}
