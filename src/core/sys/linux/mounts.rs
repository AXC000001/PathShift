//! Qué está conectado a cada carpeta. En Linux los discos no tienen letra: cada uno aparece dentro de una carpeta, y
//! `/proc/self/mountinfo` dice cuál. Leerlo no despierta a ningún disco ni espera a la red.

use std::ffi::OsString;
use std::fs;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::places::is_system;

/// Algo conectado a una carpeta.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mount {
    /// Los dos números del disco para el sistema. En btrfs son inventados: los de verdad, en `source`.
    pub device: (u32, u32),
    /// La carpeta donde está.
    pub at: PathBuf,
    pub read_only: bool,
    /// El formato: ext4, btrfs, vfat…
    pub system: String,
    /// De dónde sale: `/dev/sda1`, `servidor:/carpeta`…
    pub source: String,
}

/// Lo que hay ahora mismo. Para decidir.
pub fn now() -> Vec<Mount> {
    fs::read("/proc/self/mountinfo").map(|text| parse(&text)).unwrap_or_default()
}

/// Lo de hace dos segundos como mucho. Para dibujar, que pregunta muchas veces seguidas.
pub fn recent() -> Arc<Vec<Mount>> {
    static LAST: Mutex<Option<(Instant, Arc<Vec<Mount>>)>> = Mutex::new(None);
    const EVERY: Duration = Duration::from_secs(2);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    match &*last {
        Some((when, mounts)) if when.elapsed() < EVERY => mounts.clone(),
        _ => {
            let mounts = Arc::new(now());
            *last = Some((Instant::now(), mounts.clone()));
            mounts
        }
    }
}

pub fn parse(text: &[u8]) -> Vec<Mount> {
    text.split(|b| *b == b'\n').filter_map(line).collect()
}

/// `36 35 98:0 /raíz /donde rw,noatime master:1 - ext4 /dev/sda1 rw`
fn line(line: &[u8]) -> Option<Mount> {
    let mut words = line.split(|b| *b == b' ');
    let (major, minor) = std::str::from_utf8(words.nth(2)?).ok()?.split_once(':')?;
    let at = unescape(words.nth(1)?);
    let read_only = words.next()?.split(|b| *b == b',').any(|o| o == b"ro");
    // Entre medias hay un número variable de datos, hasta el guion.
    let mut rest = words.skip_while(|w| *w != b"-").skip(1);
    let text = |w: &[u8]| unescape(w).to_string_lossy().into_owned();
    Some(Mount { device: (major.parse().ok()?, minor.parse().ok()?), at: at.into(), read_only, system: text(rest.next()?), source: text(rest.next()?) })
}

/// Los espacios y otros signos vienen como `\040`.
pub fn unescape(word: &[u8]) -> OsString {
    let mut out = Vec::with_capacity(word.len());
    let mut rest = word;
    while let Some((&first, after)) = rest.split_first() {
        match after {
            [a @ b'0'..=b'3', b @ b'0'..=b'7', c @ b'0'..=b'7', after @ ..] if first == b'\\' => {
                out.push((a - b'0') << 6 | (b - b'0') << 3 | (c - b'0'));
                rest = after;
            }
            _ => {
                out.push(first);
                rest = after;
            }
        }
    }
    OsString::from_vec(out)
}

fn depth(path: &Path) -> usize {
    path.components().count()
}

/// En cuál está `path`: el de la carpeta más honda que lo contiene y, si hay varios en la misma, el último, que tapa a
/// los otros.
pub fn holder<'a>(mounts: &'a [Mount], path: &Path) -> Option<&'a Mount> {
    mounts.iter().filter(|m| path.starts_with(&m.at)).max_by_key(|m| depth(&m.at))
}

impl Mount {
    /// Un disco de esta PC, no de la red ni inventado por el sistema.
    pub fn is_disk(&self) -> bool {
        self.source.starts_with("/dev/") || matches!(self.system.as_str(), "zfs" | "btrfs" | "bcachefs")
    }

    /// Está en otra máquina.
    pub fn is_network(&self) -> bool {
        const NETWORK: [&str; 14] = [
            "nfs", "nfs4", "cifs", "smb3", "smbfs", "9p", "afs", "ceph", "ncpfs", "fuse.sshfs", "fuse.rclone", "fuse.davfs2", "davfs", "fuse.glusterfs",
        ];
        NETWORK.contains(&self.system.as_str())
    }
}

/// Un disco puede estar en varias carpetas a la vez (en btrfs es lo normal: `/`, `/home`, `/var/log`…), y todas gastan
/// el mismo espacio. Se le llama por la más corta que no sea del sistema.
pub fn main_of<'a>(mounts: &'a [Mount], one: &'a Mount) -> &'a Mount {
    if !one.source.starts_with("/dev/") {
        return one;
    }
    mounts.iter().filter(|m| m.source == one.source).min_by_key(|m| (is_system(&m.at), depth(&m.at))).unwrap_or(one)
}

/// Los discos que se le enseñan al usuario: cada uno una vez, sin los de arranque, los programas Snap ni los CD.
pub fn shown(mounts: &[Mount]) -> Vec<&Mount> {
    let usual = |m: &Mount| m.is_disk() && !m.read_only && !is_system(&m.at) && !matches!(m.system.as_str(), "squashfs" | "iso9660" | "udf");
    let mut seen: Vec<&Mount> = Vec::new();
    for mount in mounts {
        let main = main_of(mounts, mount);
        if (main.at == Path::new("/") || usual(main)) && !seen.iter().any(|m| m.at == main.at) {
            seen.push(main);
        }
    }
    seen
}

#[cfg(test)]
pub mod test_util {
    /// Una PC como la de muchos: btrfs repartido en partes, arranque aparte, un disco cifrado, un USB con espacios en el
    /// nombre, una carpeta de red y un programa Snap.
    pub const PC: &str = "\
22 1 0:20 / /proc rw,nosuid shared:5 - proc proc rw
23 1 0:6 / /dev rw,nosuid shared:2 - devtmpfs udev rw,size=1k
30 1 0:28 /@ / rw,noatime shared:1 - btrfs /dev/nvme0n1p2 rw,subvol=/@
41 30 0:28 /@home /home rw,noatime shared:20 - btrfs /dev/nvme0n1p2 rw,subvol=/@home
42 30 0:28 /@log /var/log rw,noatime shared:21 - btrfs /dev/nvme0n1p2 rw,subvol=/@log
43 30 0:35 / /tmp rw,nosuid shared:22 - tmpfs tmpfs rw
44 30 259:1 / /boot rw,relatime shared:23 - vfat /dev/nvme0n1p1 rw
45 30 254:0 / /mnt/datos rw,relatime shared:24 - ext4 /dev/mapper/datos rw
46 30 8:17 / /run/media/ana/Mi\\040disco rw,nosuid shared:25 - exfat /dev/sdb1 rw
47 30 0:60 / /mnt/red rw,relatime shared:26 - nfs4 servidor:/fotos rw
48 30 7:0 / /snap/core/1 ro,nodev shared:27 - squashfs /dev/loop0 ro
";
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pc() -> Vec<Mount> {
        parse(test_util::PC.as_bytes())
    }

    #[test]
    fn every_line_is_read() {
        let pc = pc();
        assert_eq!(pc.len(), 11);
        let usb = &pc[8];
        assert_eq!((usb.device, usb.at.as_path(), usb.system.as_str()), ((8, 17), Path::new("/run/media/ana/Mi disco"), "exfat"));
        assert!(pc[10].read_only && !usb.read_only);
        assert!(parse(b"algo raro\n\n").is_empty());
        assert_eq!(unescape(br"a\134b\0"), r"a\b\0");
    }

    #[test]
    fn a_path_belongs_to_the_deepest_one() {
        let pc = pc();
        let at = |p: &str| holder(&pc, Path::new(p)).unwrap().at.clone();
        assert_eq!(at("/home/ana/x"), Path::new("/home"));
        assert_eq!(at("/homero"), Path::new("/"), "se comparan carpetas, no letras");
        assert_eq!(at("/mnt/datos"), Path::new("/mnt/datos"));
        assert_eq!(at("/mnt/otra"), Path::new("/"));
        // Uno conectado encima de otro lo tapa.
        let mut two = pc.clone();
        two.push(Mount { system: "xfs".into(), ..pc[7].clone() });
        assert_eq!(holder(&two, Path::new("/mnt/datos/x")).unwrap().system, "xfs");
    }

    #[test]
    fn each_drive_is_shown_once_and_only_the_users() {
        let pc = pc();
        let names: Vec<_> = shown(&pc).iter().map(|m| m.at.to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["/", "/mnt/datos", "/run/media/ana/Mi disco"]);
        assert_eq!(main_of(&pc, &pc[3]).at, Path::new("/"), "/home gasta el mismo disco que /");
    }

    #[test]
    fn this_computer_has_something_at_the_root() {
        assert!(holder(&now(), Path::new("/")).is_some());
        assert_eq!(recent().len(), recent().len());
    }
}
