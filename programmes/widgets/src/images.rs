//! Photos et pochettes : lues une fois, à la bonne taille, avec les coins déjà arrondis.
//! (L'arrondi du moteur laisse un liseré clair, et il est refait à chaque image.)

use cosmic::widget::image::Handle;
use image::{DynamicImage, ImageDecoder, ImageReader, RgbaImage, imageops::FilterType};
use std::path::PathBuf;

/// Les images sont préparées pour un écran à 200 %.
const NET: f32 = 2.;

pub async fn charger(chemin: PathBuf, large: f32, haut: f32, rayon: f32) -> Option<Handle> {
    tokio::task::spawn_blocking(move || {
        let mut d = ImageReader::open(chemin).ok()?.with_guessed_format().ok()?.into_decoder().ok()?;
        let sens = d.orientation().ok();
        let mut i = DynamicImage::from_decoder(d).ok()?;
        if let Some(s) = sens {
            i.apply_orientation(s);
        }
        let (l, h) = ((large * NET) as u32, (haut * NET) as u32);
        // Une photo d'appareil est énorme : on la réduit d'abord d'un coup, puis finement.
        let trop = (i.width() as f32 / l as f32).min(i.height() as f32 / h as f32) / 2.;
        if trop > 1.5 {
            i = i.thumbnail_exact((i.width() as f32 / trop) as u32, (i.height() as f32 / trop) as u32);
        }
        let mut i = i.resize_to_fill(l, h, FilterType::Triangle).into_rgba8();
        arrondir(&mut i, rayon * NET);
        Some(Handle::from_rgba(l, h, i.into_raw()))
    })
    .await
    .ok()
    .flatten()
}

/// Coins ronds et fin reflet au bord, comme les autres cartes.
fn arrondir(i: &mut RgbaImage, rayon: f32) {
    let (l, h) = (i.width() as f32 / 2., i.height() as f32 / 2.);
    for (x, y, p) in i.enumerate_pixels_mut() {
        // Distance au bord du rectangle arrondi, positive dehors.
        let dx = (x as f32 + 0.5 - l).abs() - (l - rayon);
        let dy = (y as f32 + 0.5 - h).abs() - (h - rayon);
        let d = dx.max(0.).hypot(dy.max(0.)) + dx.max(dy).min(0.) - rayon;
        if d < -NET - 1. {
            continue;
        }
        let reflet = 0.16 * (d + NET + 0.5).clamp(0., 1.);
        for c in &mut p.0[..3] {
            *c = (f32::from(*c) + (255. - f32::from(*c)) * reflet) as u8;
        }
        p.0[3] = (f32::from(p.0[3]) * (0.5 - d).clamp(0., 1.)) as u8;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn les_coins_sont_vides_et_le_centre_intact() {
        let mut i = RgbaImage::from_pixel(80, 40, image::Rgba([10, 20, 30, 255]));
        arrondir(&mut i, 12.);
        assert_eq!(i.get_pixel(0, 0).0[3], 0);
        assert_eq!(i.get_pixel(79, 39).0[3], 0);
        assert_eq!(i.get_pixel(40, 20).0, [10, 20, 30, 255]);
        assert_eq!(i.get_pixel(40, 0).0[3], 255);
        assert!(i.get_pixel(40, 0).0[0] > 10);
    }
}
