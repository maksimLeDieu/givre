//! Demander au système si c'est bien le mot de passe de la session (PAM).

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::Path;

const SERVICE: &CStr = c"givre-trousseau";

#[repr(C)]
struct Question {
    style: c_int,
    texte: *const c_char,
}
#[repr(C)]
struct Reponse {
    texte: *mut c_char,
    code: c_int,
}
#[repr(C)]
struct Conversation {
    parle: extern "C" fn(c_int, *const *const Question, *mut *mut Reponse, *mut c_void) -> c_int,
    donnee: *mut c_void,
}
#[link(name = "pam")]
unsafe extern "C" {
    fn pam_start(service: *const c_char, qui: *const c_char, c: *const Conversation, h: *mut *mut c_void) -> c_int;
    fn pam_authenticate(h: *mut c_void, options: c_int) -> c_int;
    fn pam_end(h: *mut c_void, etat: c_int) -> c_int;
}

extern "C" fn parle(n: c_int, questions: *const *const Question, reponses: *mut *mut Reponse, mot: *mut c_void) -> c_int {
    let Ok(n) = usize::try_from(n) else { return 19 };
    // SAFETY : PAM donne `n` questions et libère lui-même des réponses faites avec calloc et strdup.
    unsafe {
        let r: *mut Reponse = libc::calloc(n, size_of::<Reponse>()).cast();
        if r.is_null() {
            return 5;
        }
        for i in 0..n {
            // 1 : une réponse à ne pas montrer, donc le mot de passe.
            if (**questions.add(i)).style == 1 {
                (*r.add(i)).texte = libc::strdup(mot.cast());
            }
        }
        *reponses = r;
    }
    0
}

const PAM_AUTH_ERR: i32 = 7;

fn moi() -> Option<CString> {
    // SAFETY : la chaîne rendue est copiée tout de suite.
    unsafe {
        let p = libc::getpwuid(libc::getuid());
        (!p.is_null()).then(|| CStr::from_ptr((*p).pw_name).to_owned())
    }
}

/// Rien : ce PC n'a pas la règle qu'il faut pour répondre.
pub fn est_celui_de_la_session(mot: &str) -> Option<bool> {
    let regle = SERVICE.to_str().ok()?;
    if !["/etc/pam.d", "/usr/lib/pam.d"].iter().any(|d| Path::new(d).join(regle).exists()) {
        return None;
    }
    let (qui, mot) = (moi()?, CString::new(mot).ok()?);
    let c = Conversation { parle, donnee: mot.as_ptr().cast_mut().cast() };
    let mut h = std::ptr::null_mut();
    // SAFETY : les chaînes et la conversation vivent jusqu'à pam_end.
    let bon = unsafe {
        if pam_start(SERVICE.as_ptr(), qui.as_ptr(), &c, &mut h) != 0 {
            return None;
        }
        let r = pam_authenticate(h, 0);
        pam_end(h, r);
        match r {
            0 => Some(true),
            PAM_AUTH_ERR => Some(false),
            // La vérification elle-même est en panne : ce n'est pas une réponse, et ça ne doit enfermer personne.
            _ => None,
        }
    };
    let mut o = mot.into_bytes();
    // SAFETY : le tampon est à nous.
    unsafe { libc::explicit_bzero(o.as_mut_ptr().cast(), o.len()) };
    bon
}
