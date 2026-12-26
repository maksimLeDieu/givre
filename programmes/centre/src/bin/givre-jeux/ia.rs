//! Demande à l'IA locale de rendre la mémoire, sans la couper : elle finit ce qu'elle fait, et
//! recharge son modèle à la question suivante.

use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::Duration;

const OLLAMA: u16 = 11434;
const COMFYUI: u16 = 8188;

pub fn libere() {
    if let Some(l) = demande(OLLAMA, "GET", "/api/ps", None) {
        for m in l["models"].as_array().into_iter().flatten() {
            demande(OLLAMA, "POST", "/api/generate", Some(json!({"model": m["name"], "keep_alive": 0})));
        }
    }
    demande(COMFYUI, "POST", "/free", Some(json!({"unload_models": true, "free_memory": true})));
}

/// Une demande à un programme de ce PC. Rien s'il n'est pas ouvert.
fn demande(port: u16, methode: &str, chemin: &str, corps: Option<Value>) -> Option<Value> {
    let ici = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut c = TcpStream::connect_timeout(&ici, Duration::from_millis(300)).ok()?;
    let attente = Some(Duration::from_secs(5));
    c.set_read_timeout(attente).ok()?;
    c.set_write_timeout(attente).ok()?;
    let corps = corps.map(|v| v.to_string()).unwrap_or_default();
    write!(
        c,
        "{methode} {chemin} HTTP/1.0\r\nHost: {ici}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{corps}",
        corps.len()
    )
    .ok()?;
    let mut r = String::new();
    c.take(1 << 20).read_to_string(&mut r).ok()?;
    let (_, corps) = r.split_once("\r\n\r\n")?;
    Some(serde_json::from_str(corps).unwrap_or(Value::Null))
}
