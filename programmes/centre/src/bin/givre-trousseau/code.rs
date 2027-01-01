//! Les codes à six chiffres (TOTP, RFC 6238). Le calcul d'empreinte vient de RustCrypto.

use crate::moteur::Secret;
use hmac::{Hmac, KeyInit, Mac};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hache {
    Sha1,
    Sha256,
    Sha512,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Totp {
    cle: Vec<u8>,
    chiffres: u32,
    pub periode: u64,
    hache: Hache,
}

/// Le contenu d'un « %3D » et compagnie.
fn clair(t: &str) -> String {
    let (mut o, mut c) = (Vec::new(), t.bytes());
    while let Some(b) = c.next() {
        if b == b'%' {
            let h: Vec<u8> = c.clone().take(2).collect();
            if let Some(v) = std::str::from_utf8(&h).ok().filter(|h| h.len() == 2).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                o.push(v);
                c.nth(1);
                continue;
            }
        }
        o.push(if b == b'+' { b' ' } else { b });
    }
    String::from_utf8_lossy(&o).into_owned()
}

fn base32(t: &str) -> Option<Vec<u8>> {
    let (mut o, mut n, mut bits) = (Vec::new(), 0_u32, 0);
    for c in t.chars().filter(|c| !matches!(c, ' ' | '-' | '=')) {
        let v = match c.to_ascii_uppercase() {
            c @ 'A'..='Z' => c as u32 - 'A' as u32,
            c @ '2'..='7' => c as u32 - '2' as u32 + 26,
            _ => return None,
        };
        n = (n << 5 | v) & 0xfff;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            o.push((n >> bits) as u8);
        }
    }
    // Un secret plus court n'en est pas un : sûrement une faute de frappe.
    (o.len() >= 5).then_some(o)
}

/// Ce que la personne colle : une adresse otpauth://, ou le secret seul. Rend l'adresse à garder.
pub fn adresse(t: &str, titre: &str) -> Option<Secret> {
    let t = t.trim();
    if t.starts_with("otpauth://") {
        return Totp::lit(t).map(|_| t.into());
    }
    base32(t)?;
    let secret: String = t.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_uppercase();
    let titre: String = titre.chars().filter(char::is_ascii_alphanumeric).collect();
    Some(format!("otpauth://totp/{}?secret={secret}&period=30&digits=6", if titre.is_empty() { "Trousseau" } else { &titre }).into())
}

impl Totp {
    pub fn lit(t: &str) -> Option<Self> {
        let (_, suite) = t.trim().strip_prefix("otpauth://totp/")?.split_once('?')?;
        let valeur = |nom: &str| suite.split('&').filter_map(|p| p.split_once('=')).find(|(n, _)| n.eq_ignore_ascii_case(nom)).map(|(_, v)| clair(v));
        let nombre = |nom, defaut| valeur(nom).map_or(Some(defaut), |v| v.parse::<u32>().ok());
        Some(Self {
            cle: base32(&valeur("secret")?)?,
            chiffres: nombre("digits", 6).filter(|n| (6..=8).contains(n))?,
            periode: u64::from(nombre("period", 30).filter(|n| (1..=3600).contains(n))?),
            hache: match valeur("algorithm").unwrap_or_default().to_uppercase().replace('-', "").trim_start_matches("HMAC") {
                "" | "SHA1" => Hache::Sha1,
                "SHA256" => Hache::Sha256,
                "SHA512" => Hache::Sha512,
                _ => return None,
            },
        })
    }

    fn a(&self, quand: u64) -> String {
        fn calcule<M: Mac + KeyInit>(cle: &[u8], n: u64) -> Vec<u8> {
            let mut m = <M as KeyInit>::new_from_slice(cle).expect("toute longueur convient");
            m.update(&n.to_be_bytes());
            m.finalize().into_bytes().to_vec()
        }
        let n = quand / self.periode;
        let h = match self.hache {
            Hache::Sha1 => calcule::<Hmac<sha1::Sha1>>(&self.cle, n),
            Hache::Sha256 => calcule::<Hmac<sha2::Sha256>>(&self.cle, n),
            Hache::Sha512 => calcule::<Hmac<sha2::Sha512>>(&self.cle, n),
        };
        let i = usize::from(h[h.len() - 1] & 15);
        let v = u32::from_be_bytes([h[i] & 0x7f, h[i + 1], h[i + 2], h[i + 3]]) % 10_u32.pow(self.chiffres);
        format!("{v:0l$}", l = self.chiffres as usize)
    }

    pub fn maintenant(&self) -> String {
        self.a(heure().as_secs())
    }

    /// Ce qui reste avant le code suivant, de 1 à 0, et en secondes.
    pub fn reste(&self) -> (f32, u64) {
        let p = self.periode as f32;
        let r = p - (heure().as_secs_f64() % self.periode as f64) as f32;
        (r / p, r.ceil() as u64)
    }
}

pub fn heure() -> std::time::Duration {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default()
}

#[cfg(test)]
mod essais {
    use super::*;

    /// Les exemples de la norme.
    #[test]
    fn rfc_6238() {
        let t = |c: &str, a: &str| Totp::lit(&format!("otpauth://totp/x?secret={c}&digits=8&algorithm={a}")).unwrap();
        let s1 = t("GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ", "SHA1");
        assert_eq!((s1.a(59).as_str(), s1.a(1_111_111_109).as_str(), s1.a(20_000_000_000).as_str()), ("94287082", "07081804", "65353130"));
        let s2 = t("GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZA%3D%3D%3D%3D", "SHA256");
        assert_eq!(s2.a(59), "46119246");
        let s5 = t("GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNA", "SHA512");
        assert_eq!(s5.a(59), "90693936");
    }

    #[test]
    fn ce_que_la_personne_colle() {
        assert_eq!(&*adresse("jbsw y3dp ehpk 3pxp", "Mon site").unwrap(), "otpauth://totp/Monsite?secret=JBSWY3DPEHPK3PXP&period=30&digits=6");
        assert!(adresse("bonjour1", "").is_none());
        assert!(adresse("otpauth://hotp/x?secret=JBSWY3DPEHPK3PXP", "").is_none());
        assert!(adresse("otpauth://totp/Site:moi?secret=JBSWY3DPEHPK3PXP&issuer=Site", "").is_some());
        assert!(adresse("", "").is_none());
    }
}
