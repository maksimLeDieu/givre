//! Quand la session se verrouille ou que le PC s'endort, le trousseau se ferme.

use crate::fenetre::Message;
use cosmic::iced::stream;
use futures::{SinkExt, Stream, StreamExt};
use zbus::{Connection, MatchRule, MessageStream};

pub fn session() -> impl Stream<Item = Message> {
    stream::channel(4, async |mut dit| {
        let ecoute = async {
            let bus = Connection::system().await?;
            let suit = async |regle: &'static str| MessageStream::for_match_rule(MatchRule::try_from(regle)?, &bus, None).await;
            let verrou = suit("type='signal',sender='org.freedesktop.login1',interface='org.freedesktop.login1.Session',member='Lock'").await?;
            let veille = suit("type='signal',sender='org.freedesktop.login1',interface='org.freedesktop.login1.Manager',member='PrepareForSleep'").await?;
            zbus::Result::Ok(futures::stream::select(verrou, veille))
        };
        let mut s = match ecoute.await {
            Ok(s) => s,
            Err(e) => {
                eprintln!("Le verrouillage avec la session ne marchera pas : {e}");
                return;
            }
        };
        while let Some(m) = s.next().await {
            let Ok(m) = m else { return };
            // « PrepareForSleep(false) » : le PC se réveille.
            let reveil = m.body().deserialize::<bool>().is_ok_and(|dort| !dort);
            if !reveil && dit.send(Message::Verrouille).await.is_err() {
                return;
            }
        }
    })
}
