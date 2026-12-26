//! Fin du programme.

/// Quitte sans lancer le ménage des bibliothèques C : fait pendant que d'autres fils
/// tournent encore, il plante une fois sur deux. Le noyau rend tout de toute façon.
pub fn quitter(code: i32) -> ! {
    use std::io::Write;
    let _ = std::io::stdout().flush();
    unsafe { libc::_exit(code) }
}
