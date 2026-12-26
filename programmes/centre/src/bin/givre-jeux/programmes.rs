//! Reconnaître un jeu parmi les programmes ouverts.

use std::collections::HashMap;
use std::fs::{self, File};
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// Un programme change de nom juste après son départ : on le relit plusieurs fois.
const LECTURES: u8 = 4;

/// Ce qui trahit un jeu dans la ligne de commande : Steam, Proton (Epic, Heroic, Lutris), Minecraft.
const INDICES: [&str; 12] = [
    "SteamLaunch AppId=",
    "/proton waitforexitandrun ",
    "/proton run ",
    "umu-run ",
    "FortniteClient",
    "lutris-wrapper",
    "com.moonsworth.lunar",
    "net.minecraft.client",
    "net.minecraft.launchwrapper",
    "net.fabricmc.loader",
    "cpw.mods.bootstraplauncher",
    "net.neoforged.fml.startup",
];
const PRISM: &str = "org.prismlauncher.EntryPoint";

/// Les jeux qui sont leur propre programme.
const PROGRAMMES: [(&str, &str); 4] = [
    ("sober", "Roblox"),
    ("gamescope", "Un jeu"),
    ("gamescope-wl", "Un jeu"),
    ("horizon-client", "Minecraft (Horizon)"),
];

#[derive(Clone, Debug, PartialEq)]
pub struct Jeu {
    pub nom: String,
    /// Le groupe systemd du jeu, à protéger.
    pub unite: Option<String>,
}

pub fn chez_soi() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| "/".into(), PathBuf::from)
}

/// Un seul mode jeu par session.
pub fn seul(chemin: &Path) -> Option<File> {
    let f = File::create(chemin).ok()?;
    (unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0).then_some(f)
}

#[derive(Default)]
pub struct Programmes {
    vus: HashMap<u32, (u8, Option<Jeu>)>,
}

impl Programmes {
    /// Le jeu ouvert, s'il y en a un.
    pub fn jeu(&mut self) -> Option<Jeu> {
        let moi = unsafe { libc::getuid() };
        let mut vus = HashMap::with_capacity(self.vus.len());
        for e in fs::read_dir("/proc").ok()?.flatten() {
            let Some(pid) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else {
                continue;
            };
            let connu = self.vus.remove(&pid);
            let vu = match connu {
                Some((fois, jeu)) if jeu.is_some() || fois >= LECTURES => (fois, jeu),
                _ => {
                    if e.metadata().map_or(true, |m| m.uid() != moi) {
                        continue;
                    }
                    (connu.map_or(0, |(fois, _)| fois) + 1, lis(&e.path()))
                }
            };
            vus.insert(pid, vu);
        }
        self.vus = vus;
        // Toujours le même s'il y en a plusieurs : le plus ancien.
        let jeux = self.vus.iter().filter_map(|(pid, (_, jeu))| Some((pid, jeu.as_ref()?)));
        jeux.min_by_key(|(pid, _)| **pid).map(|(_, jeu)| jeu.clone())
    }
}

fn lis(proc: &Path) -> Option<Jeu> {
    let ligne = fs::read(proc.join("cmdline")).ok()?;
    let nom = nom_du_jeu(&String::from_utf8_lossy(&ligne).replace('\0', " "))?;
    let cgroup = fs::read_to_string(proc.join("cgroup")).unwrap_or_default();
    Some(Jeu { nom, unite: unite(&cgroup) })
}

/// Reconnaît un jeu à sa ligne de commande, et lui donne un nom.
fn nom_du_jeu(ligne: &str) -> Option<String> {
    let programme = ligne.split(' ').next().unwrap_or_default();
    let programme = programme.rsplit('/').next().unwrap_or_default();
    if let Some((_, nom)) = PROGRAMMES.iter().find(|(p, _)| *p == programme) {
        return Some((*nom).into());
    }
    if ligne.contains(PRISM) {
        return Some("Minecraft".into());
    }
    let indice = INDICES.iter().find(|i| ligne.contains(**i))?;
    if let Some(id) = ligne.split("AppId=").nth(1).filter(|_| indice.starts_with("Steam")) {
        let id: String = id.chars().take_while(char::is_ascii_digit).collect();
        return Some(nom_steam(&id).unwrap_or_else(|| "Un jeu Steam".into()));
    }
    if indice.contains("minecraft") || indice.contains("lunar") || indice.contains("loader") || indice.contains("fml") || indice.contains("cpw") {
        return Some("Minecraft".into());
    }
    if ligne.contains("FortniteClient") {
        return Some("Fortnite".into());
    }
    let exe = ligne.split(['/', '\\']).find_map(|m| m.split_once(".exe").map(|(nom, _)| nom));
    Some(exe.filter(|n| !n.is_empty()).unwrap_or("Un jeu").into())
}

/// Le nom écrit par Steam à côté du jeu installé.
fn nom_steam(id: &str) -> Option<String> {
    let steam = chez_soi().join(".local/share/Steam/steamapps");
    let texte = fs::read_to_string(steam.join(format!("appmanifest_{id}.acf"))).ok()?;
    let nom = texte.lines().find_map(|l| l.trim().strip_prefix("\"name\""))?;
    Some(nom.trim().trim_matches('"').to_owned())
}

/// Le groupe systemd d'un programme : « app-steam@aB3.service » sous app.slice.
fn unite(cgroup: &str) -> Option<String> {
    let (_, suite) = cgroup.split_once("/app.slice/")?;
    let nom = suite.lines().next()?.split('/').find(|m| !m.ends_with(".slice"))?;
    Some(nom.to_owned())
}

/// Ce groupe est-il encore ouvert ?
pub fn existe(unite: &str) -> bool {
    let moi = unsafe { libc::getuid() };
    Path::new(&format!(
        "/sys/fs/cgroup/user.slice/user-{moi}.slice/user@{moi}.service/app.slice/{unite}"
    ))
    .exists()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconnait_les_jeux() {
        let n = |l: &str| nom_du_jeu(l);
        assert_eq!(n("/home/a/.local/share/Steam/ubuntu12_32/reaper SteamLaunch AppId=291550 -- x").as_deref(), Some("Un jeu Steam"));
        assert_eq!(n("/usr/bin/java -cp a.jar net.minecraft.client.main.Main --username x").as_deref(), Some("Minecraft"));
        assert_eq!(n("/usr/lib/jvm/bin/java -Xmx4096m org.prismlauncher.EntryPoint").as_deref(), Some("Minecraft"));
        assert_eq!(n("/usr/bin/sober").as_deref(), Some("Roblox"));
        assert_eq!(n("python3 /home/a/proton waitforexitandrun /jeux/Rocket League/RocketLeague.exe -x").as_deref(), Some("RocketLeague"));
        for l in ["/usr/bin/steam -silent", "cosmic-files", "/usr/bin/prismlauncher", "firefox sober", "/usr/bin/gamescope-session", ""] {
            assert_eq!(n(l), None, "{l}");
        }
    }

    #[test]
    fn trouve_le_groupe() {
        let u = |l: &str| unite(l);
        let app = "0::/user.slice/user-1000.slice/user@1000.service/app.slice";
        assert_eq!(u(&format!("{app}/app-steam@aB3.service\n")).as_deref(), Some("app-steam@aB3.service"));
        assert_eq!(u(&format!("{app}/app-flatpak.slice/app-x-12.scope/sous\n")).as_deref(), Some("app-x-12.scope"));
        assert_eq!(u("0::/user.slice/user-1000.slice/session-2.scope\n"), None);
    }

    #[test]
    fn voit_un_programme_qui_change_de_nom() {
        // Un faux jeu : « sleep » qui s'appelle « gamescope ».
        let mut p = Programmes::default();
        let avant = p.jeu();
        let mut faux = std::process::Command::new("bash")
            .args(["-c", "sleep 0.4; exec -a gamescope sleep 20"])
            .spawn()
            .unwrap();
        p.jeu();
        std::thread::sleep(std::time::Duration::from_millis(900));
        let pendant = p.jeu();
        faux.kill().unwrap();
        faux.wait().unwrap();
        assert_eq!((avant, pendant.map(|j| j.nom), p.jeu()), (None, Some("Un jeu".into()), None));
    }
}
