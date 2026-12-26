//! Une photo posée sur une page A4, sans perdre un point : le JPEG entre tel quel dans le PDF.

use std::fmt::Write as _;
use std::io;
use std::path::Path;

/// Une page A4, en points, et une marge d'un centimètre.
const A4: (f64, f64) = (595.28, 841.89);
const MARGE: f64 = 28.35;

/// Largeur, hauteur et nombre de couleurs, lus dans l'en-tête du JPEG.
fn mesure(j: &[u8]) -> Option<(u32, u32, u8)> {
    let mut i = 2;
    while i + 9 < j.len() {
        if j[i] != 0xff {
            return None;
        }
        let (marque, long) = (j[i + 1], usize::from(u16::from_be_bytes([j[i + 2], j[i + 3]])));
        if marque == 0xff {
            i += 1;
            continue;
        }
        if matches!(marque, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf) {
            let n = |a: usize| u32::from(u16::from_be_bytes([j[a], j[a + 1]]));
            return Some((n(i + 7), n(i + 5), j[i + 9]));
        }
        i += 2 + long;
    }
    None
}

fn page(jpeg: &[u8]) -> Option<Vec<u8>> {
    let (l, h, couleurs) = mesure(jpeg)?;
    let espace = match couleurs {
        1 => "/DeviceGray",
        3 => "/DeviceRGB",
        _ => return None,
    };
    // la page tourne avec la photo
    let (pl, ph) = if l > h { (A4.1, A4.0) } else { A4 };
    let (il, ih) = (f64::from(l), f64::from(h));
    let r = ((pl - 2. * MARGE) / il).min((ph - 2. * MARGE) / ih);
    let (dl, dh) = (il * r, ih * r);
    let dessin = format!("q {dl:.2} 0 0 {dh:.2} {:.2} {:.2} cm /I Do Q", (pl - dl) / 2., (ph - dh) / 2.);

    let mut o = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut places = Vec::new();
    let mut objet = |o: &mut Vec<u8>, tete: &str, flux: Option<&[u8]>| {
        places.push(o.len());
        o.extend_from_slice(format!("{} 0 obj\n{tete}\n", places.len()).as_bytes());
        if let Some(f) = flux {
            o.extend_from_slice(b"stream\n");
            o.extend_from_slice(f);
            o.extend_from_slice(b"\nendstream\n");
        }
        o.extend_from_slice(b"endobj\n");
    };
    objet(&mut o, "<< /Type /Catalog /Pages 2 0 R >>", None);
    objet(&mut o, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>", None);
    objet(&mut o, &format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {pl:.2} {ph:.2}] /Contents 4 0 R /Resources << /XObject << /I 5 0 R >> >> >>"), None);
    objet(&mut o, &format!("<< /Length {} >>", dessin.len()), Some(dessin.as_bytes()));
    objet(&mut o, &format!("<< /Type /XObject /Subtype /Image /Width {l} /Height {h} /ColorSpace {espace} /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>", jpeg.len()), Some(jpeg));
    let table = o.len();
    let mut fin = format!("xref\n0 {}\n0000000000 65535 f \n", places.len() + 1);
    for p in &places {
        let _ = writeln!(fin, "{p:010} 00000 n ");
    }
    let _ = write!(fin, "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n", places.len() + 1);
    o.extend_from_slice(fin.as_bytes());
    Some(o)
}

pub fn une_page(jpeg: &[u8], vers: &Path) -> io::Result<()> {
    std::fs::write(vers, page(jpeg).ok_or(io::ErrorKind::InvalidData)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un en-tête de JPEG suffit : 40 de large, 30 de haut, trois couleurs.
    const TETE: &[u8] = &[0xff, 0xd8, 0xff, 0xe0, 0, 4, 1, 2, 0xff, 0xc0, 0, 17, 8, 0, 30, 0, 40, 3, 1, 0x22, 0, 2, 0x11, 1];

    #[test]
    fn page_bien_formee() {
        assert_eq!(mesure(TETE), Some((40, 30, 3)));
        assert_eq!(mesure(b"pas un jpeg du tout"), None);
        let p = page(TETE).unwrap();
        let t = String::from_utf8_lossy(&p);
        // paysage : la page est couchée
        assert!(t.contains("/MediaBox [0 0 841.89 595.28]") && t.contains("/Width 40 /Height 30"));
        // la table dit vrai : chaque objet commence là où elle l'annonce
        let debut: usize = t.rsplit("startxref\n").next().unwrap().lines().next().unwrap().parse().unwrap();
        assert!(p[debut..].starts_with(b"xref"));
        let table = String::from_utf8_lossy(&p[debut..]).into_owned();
        for (i, l) in table.lines().skip(3).take(5).enumerate() {
            let place: usize = l[..10].parse().unwrap();
            assert!(p[place..].starts_with(format!("{} 0 obj", i + 1).as_bytes()));
        }
    }
}
