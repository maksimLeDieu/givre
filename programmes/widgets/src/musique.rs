//! Ce qui joue en ce moment, quel que soit le lecteur : Spotify, Firefox, VLC… (norme MPRIS).
//! Rien n'est demandé en boucle : le lecteur prévient quand quelque chose change.

use futures::{SinkExt, Stream, StreamExt};
use std::collections::HashMap;
use std::path::PathBuf;
use cosmic::widget::image::Handle;
use std::time::{Duration, Instant};
use zbus::{OwnedVariant, Variant};
use zbus::{Connection, MatchRule, MessageStream, message, names::BusName};

const PREFIXE: &str = "org.mpris.MediaPlayer2.";
const CHEMIN: &str = "/org/mpris/MediaPlayer2";
const LECTEUR: &str = "org.mpris.MediaPlayer2.Player";

#[derive(Clone, Debug, PartialEq)]
pub struct Morceau {
    pub lecteur: String,
    pub titre: String,
    pub artiste: String,
    pub pochette: Option<Handle>,
    adresse: String,
    pub joue: bool,
    pub precedent: bool,
    pub suivant: bool,
    /// En secondes. Zéro quand le lecteur ne la donne pas (radio, direct).
    pub duree: f32,
    position: f32,
    lu: Instant,
}

impl Morceau {
    pub fn position(&self) -> f32 {
        let depuis = if self.joue { self.lu.elapsed().as_secs_f32() } else { 0. };
        (self.position + depuis).min(self.duree)
    }

    pub fn exemple() -> Self {
        Self {
            lecteur: String::new(),
            titre: "Titre du morceau".into(),
            artiste: "Artiste".into(),
            pochette: None,
            adresse: String::new(),
            joue: false,
            precedent: true,
            suivant: true,
            duree: 200.,
            position: 74.,
            lu: Instant::now(),
        }
    }
}

pub fn flux() -> impl Stream<Item = Option<Morceau>> {
    cosmic::iced::stream::channel(4, async move |mut sortie| {
        loop {
            if let Err(e) = suivre(&mut sortie).await {
                eprintln!("givre-widgets : musique : {e}");
            }
            tokio::time::sleep(Duration::from_secs(10)).await;
        }
    })
}

async fn suivre(
    sortie: &mut futures::channel::mpsc::Sender<Option<Morceau>>,
) -> zbus::Result<()> {
    let c = Connection::session().await?;
    let lecteurs = MatchRule::builder()
        .msg_type(message::Type::Signal)
        .path(CHEMIN)
        .build()?;
    let noms = MatchRule::builder()
        .msg_type(message::Type::Signal)
        .sender("org.freedesktop.DBus")
        .member("NameOwnerChanged")
        .arg0ns("org.mpris.MediaPlayer2")
        .build()?;
    let lecteurs = MessageStream::for_match_rule(lecteurs, &c, None).await?;
    let noms = MessageStream::for_match_rule(noms, &c, None).await?;
    let mut signaux = futures::stream::select(lecteurs, noms);
    let mut dernier: Option<Morceau> = None;
    loop {
        let m = choisir(&c, dernier.as_ref()).await;
        if sortie.send(m.clone()).await.is_err() {
            return Ok(());
        }
        dernier = m;
        if signaux.next().await.is_none() {
            return Ok(());
        }
        // Un changement de morceau envoie plusieurs signaux : on les prend tous d'un coup.
        while let Ok(Some(_)) =
            tokio::time::timeout(Duration::from_millis(60), signaux.next()).await
        {}
    }
}

/// Celui qui joue, sinon le dernier entendu, sinon le premier venu.
async fn choisir(c: &Connection, dernier: Option<&Morceau>) -> Option<Morceau> {
    let bus = zbus::fdo::DBusProxy::new(c).await.ok()?;
    let mut tous = Vec::new();
    for nom in bus.list_names().await.ok()? {
        if nom.starts_with(PREFIXE)
            && let Some(m) = lire(c, nom.as_str(), dernier).await
        {
            tous.push(m);
        }
    }
    let i = tous
        .iter()
        .position(|m| m.joue)
        .or_else(|| tous.iter().position(|m| dernier.is_some_and(|d| d.lecteur == m.lecteur)))
        .unwrap_or(0);
    (i < tous.len()).then(|| tous.swap_remove(i))
}

async fn lire(c: &Connection, nom: &str, dernier: Option<&Morceau>) -> Option<Morceau> {
    let demande = c.call_method(
        Some(BusName::try_from(nom).ok()?),
        CHEMIN,
        Some("org.freedesktop.DBus.Properties"),
        "GetAll",
        &(LECTEUR,),
    );
    // Un lecteur bloqué ne doit pas bloquer la carte.
    let r = tokio::time::timeout(Duration::from_secs(2), demande).await.ok()?.ok()?;
    let p: HashMap<String, OwnedVariant> = r.body().deserialize().ok()?;
    let etat = texte(p.get("PlaybackStatus")?)?;
    if etat == "Stopped" {
        return None;
    }
    let vrai = |n: &str| matches!(p.get(n).map(|v| &**v), Some(Variant::Bool(true)));
    let meta: HashMap<String, OwnedVariant> =
        p.get("Metadata")?.try_clone().ok()?.try_into().ok()?;
    let titre = meta.get("xesam:title").and_then(|v| texte(v)).filter(|t| !t.is_empty())?;
    let artiste = match meta.get("xesam:artist").map(|v| &**v) {
        Some(Variant::Array(a)) => a.iter().filter_map(texte).collect::<Vec<_>>().join(", "),
        Some(v) => texte(v).unwrap_or_default(),
        None => String::new(),
    };
    let adresse = meta.get("mpris:artUrl").and_then(|v| texte(v)).unwrap_or_default();
    let pochette = match dernier.filter(|d| d.adresse == adresse && d.pochette.is_some()) {
        Some(d) => d.pochette.clone(),
        None => match pochette(&adresse).await {
            Some(f) => crate::images::charger(f, 128., 128., 14.).await,
            None => None,
        },
    };
    Some(Morceau {
        lecteur: nom.into(),
        titre,
        artiste,
        pochette,
        adresse,
        joue: etat == "Playing",
        precedent: vrai("CanGoPrevious"),
        suivant: vrai("CanGoNext"),
        duree: meta.get("mpris:length").map_or(0., |v| microsecondes(v)),
        position: p.get("Position").map_or(0., |v| microsecondes(v)),
        lu: Instant::now(),
    })
}

fn texte(v: &Variant<'_>) -> Option<String> {
    match v {
        Variant::Str(s) => Some(s.to_string()),
        _ => None,
    }
}

/// La norme demande un entier signé, mais certains lecteurs font autrement.
fn microsecondes(v: &Variant<'_>) -> f32 {
    let us = match v {
        Variant::I64(n) => *n as f64,
        Variant::U64(n) => *n as f64,
        Variant::I32(n) => f64::from(*n),
        Variant::F64(n) => *n,
        _ => 0.,
    };
    (us / 1e6).max(0.) as f32
}

async fn pochette(adresse: &str) -> Option<PathBuf> {
    if let Some(chemin) = adresse.strip_prefix("file://") {
        let f = PathBuf::from(decoder(chemin));
        return f.exists().then_some(f);
    }
    if !adresse.starts_with("https://") {
        return None;
    }
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    adresse.hash(&mut h);
    let dossier = dirs::runtime_dir()?.join("givre-pochettes");
    let f = dossier.join(format!("{:x}", h.finish()));
    if !f.exists() {
        let image = crate::meteo::curl(&["--max-filesize", "5000000", "--", adresse]).await?;
        menage(&dossier);
        crate::modele::ecrire(&f, &image);
    }
    Some(f)
}

/// Le dossier est en mémoire vive : il ne garde que les dernières images.
fn menage(dossier: &std::path::Path) {
    let Ok(d) = std::fs::read_dir(dossier) else { return };
    let mut v: Vec<_> = d
        .flatten()
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    v.sort();
    for (_, f) in v.iter().rev().skip(20) {
        _ = std::fs::remove_file(f);
    }
}

fn decoder(t: &str) -> String {
    let o = t.as_bytes();
    let (mut s, mut i) = (Vec::with_capacity(o.len()), 0);
    while i < o.len() {
        let hexa = (o[i] == b'%')
            .then(|| std::str::from_utf8(o.get(i + 1..i + 3)?).ok())
            .flatten()
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        s.push(hexa.unwrap_or(o[i]));
        i += if hexa.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&s).into_owned()
}

pub async fn commander(lecteur: String, ordre: &'static str) {
    let essai = async {
        Connection::session()
            .await?
            .call_method(Some(BusName::try_from(lecteur)?), CHEMIN, Some(LECTEUR), ordre, &())
            .await
    };
    if let Err(e) = essai.await {
        eprintln!("givre-widgets : {ordre} : {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_les_chemins() {
        assert_eq!(decoder("/a%20b/%C3%A9t%C3%A9.png"), "/a b/été.png");
        assert_eq!(decoder("100%"), "100%");
        assert_eq!(decoder("%é%2"), "%é%2");
    }

    #[test]
    fn la_position_ne_depasse_pas_la_fin() {
        let mut m = Morceau::exemple();
        m.joue = true;
        m.position = 500.;
        assert_eq!(m.position(), m.duree);
    }
}
