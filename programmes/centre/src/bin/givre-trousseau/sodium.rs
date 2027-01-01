//! La boîte chiffrée de l'extension KeePassXC-Browser : `crypto_box` de libsodium, sans rien réinventer.

use base64::{Engine, prelude::BASE64_STANDARD};

#[link(name = "sodium")]
unsafe extern "C" {
    fn sodium_init() -> i32;
    fn crypto_box_keypair(publique: *mut u8, secrete: *mut u8) -> i32;
    fn crypto_box_easy(c: *mut u8, m: *const u8, n: u64, unique: *const u8, a: *const u8, de: *const u8) -> i32;
    fn crypto_box_open_easy(m: *mut u8, c: *const u8, n: u64, unique: *const u8, de: *const u8, a: *const u8) -> i32;
}

const SCEAU: usize = 16;

fn octets<const N: usize>(t: &str) -> Option<[u8; N]> {
    BASE64_STANDARD.decode(t).ok()?.try_into().ok()
}

/// Les clés d'une conversation : la nôtre, neuve, et celle d'en face.
pub struct Boite {
    pub publique: String,
    secrete: [u8; 32],
    pub en_face: String,
    autre: [u8; 32],
}

impl Drop for Boite {
    fn drop(&mut self) {
        // SAFETY : le tampon est à nous.
        unsafe { libc::explicit_bzero(self.secrete.as_mut_ptr().cast(), 32) };
    }
}

impl Boite {
    pub fn avec(en_face: &str) -> Option<Self> {
        let autre = octets(en_face)?;
        let (mut p, mut s) = ([0; 32], [0; 32]);
        // SAFETY : deux tampons de 32 octets, la taille de ces clés.
        let bon = unsafe { sodium_init() >= 0 && crypto_box_keypair(p.as_mut_ptr(), s.as_mut_ptr()) == 0 };
        bon.then(|| Self { publique: BASE64_STANDARD.encode(p), secrete: s, en_face: en_face.into(), autre })
    }

    pub fn ferme(&self, clair: &[u8], unique: &str) -> Option<String> {
        let u: [u8; 24] = octets(unique)?;
        let mut c = vec![0; clair.len() + SCEAU];
        // SAFETY : `c` a la place du message et de son sceau ; les clés et le numéro ont la bonne taille.
        let r = unsafe { crypto_box_easy(c.as_mut_ptr(), clair.as_ptr(), clair.len() as u64, u.as_ptr(), self.autre.as_ptr(), self.secrete.as_ptr()) };
        (r == 0).then(|| BASE64_STANDARD.encode(c))
    }

    pub fn ouvre(&self, ferme: &str, unique: &str) -> Option<Vec<u8>> {
        let u: [u8; 24] = octets(unique)?;
        let c = BASE64_STANDARD.decode(ferme).ok()?;
        let mut m = vec![0; c.len().checked_sub(SCEAU)?];
        // SAFETY : `m` a la place du message sans son sceau.
        let r = unsafe { crypto_box_open_easy(m.as_mut_ptr(), c.as_ptr(), c.len() as u64, u.as_ptr(), self.autre.as_ptr(), self.secrete.as_ptr()) };
        (r == 0).then_some(m)
    }
}

/// Le numéro suivant, comme `sodium_increment` : l'extension vérifie que la réponse le porte.
pub fn suivant(unique: &str) -> Option<String> {
    let mut u: [u8; 24] = octets(unique)?;
    for o in &mut u {
        let (v, plein) = o.overflowing_add(1);
        *o = v;
        if !plein {
            break;
        }
    }
    Some(BASE64_STANDARD.encode(u))
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn aller_retour() {
        let a = Boite::avec(&BASE64_STANDARD.encode([9_u8; 32])).unwrap();
        let b = Boite::avec(&a.publique).unwrap();
        let a = Boite { autre: octets(&b.publique).unwrap(), en_face: b.publique.clone(), publique: a.publique.clone(), secrete: a.secrete };
        let u = BASE64_STANDARD.encode([255_u8; 24]);
        let c = a.ferme(b"bonjour", &u).unwrap();
        assert_eq!(b.ouvre(&c, &u).unwrap(), b"bonjour");
        assert!(b.ouvre(&c, &suivant(&u).unwrap()).is_none());
        assert_eq!(suivant(&u).unwrap(), BASE64_STANDARD.encode([0_u8; 24]));
        assert!(b.ouvre("AAAA", &u).is_none() && Boite::avec("AAAA").is_none());
    }
}
