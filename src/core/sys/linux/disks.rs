//! Qué discos hay, cuáles son, cuánto les cabe y qué admiten.

use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::{Path, PathBuf};

use rustix::fs::{access, major, minor, statvfs, Access};

use super::mounts::{self, holder, main_of, Mount};
use super::paths::real;
use crate::core::place::{Drive, Plug};
use crate::core::volume::{Disk, VolumeId};

/// Identidad del disco donde está `path`.
pub fn volume_of(path: &Path) -> Option<VolumeId> {
    identity(holder(&mounts::now(), &real(path))?)
}

/// Los discos conectados ahora mismo, y dónde, con su identidad si se puede leer.
pub fn mounted() -> Vec<(PathBuf, Option<VolumeId>)> {
    mounts::now().iter().filter(|m| m.is_disk() || m.is_network()).map(|m| (m.at.clone(), identity(m))).collect()
}

/// ¿Está conectado el disco de `path`? Con uno desconectado la carpeta donde estaba puede seguir ahí, vacía y en otro
/// disco: hay que ver que sea el mismo. Sin saber cuál era, al menos tiene que estar la carpeta que lo contiene.
pub fn is_here(path: &Path, disk: Option<&VolumeId>) -> bool {
    match disk {
        Some(want) => volume_of(path).is_some_and(|now| now.serial == want.serial && (want.root.is_none() || now.root == want.root)),
        None => path.parent().is_some_and(Path::exists),
    }
}

/// Un disco conectado en `path` o más adentro: moverla se llevaría también lo del otro disco.
pub fn mounted_inside(path: &Path) -> Option<PathBuf> {
    let path = real(path);
    mounts::now().into_iter().map(|m| m.at).find(|at| at.starts_with(&path))
}

/// Discos internos y externos con su espacio. No se miran los de red: si no responden, se queda esperando.
pub fn disks() -> Vec<Disk> {
    let mounts = mounts::now();
    let size = |m: &Mount| {
        let s = statvfs(&m.at).ok().filter(|s| s.f_blocks > 0)?;
        let open = access(&m.at, Access::WRITE_OK).is_ok();
        Some(Disk { label: m.at.display().to_string(), root: m.at.clone(), open, free: s.f_bavail * s.f_frsize, total: s.f_blocks * s.f_frsize })
    };
    mounts::shown(&mounts).into_iter().filter_map(size).collect()
}

/// Lo que queda libre donde está `path`.
pub fn free_space(path: &Path) -> Option<u64> {
    statvfs(path).ok().map(|s| s.f_bavail * s.f_frsize)
}

/// Qué admite el disco de `path` y cómo está conectado.
pub fn drive(path: &Path) -> Option<Drive> {
    if !path.is_absolute() {
        return None;
    }
    let mounts = mounts::now();
    let mount = holder(&mounts, &real(path))?;
    let (system, links) = format(&mount.system);
    let plug = if mount.is_network() {
        Plug::Network
    } else if opened_by_hand(&mount.at, &fs::read("/etc/fstab").unwrap_or_default()) {
        Plug::ByHand
    } else if unplugs(block(mount)) {
        Plug::External
    } else {
        Plug::Inside
    };
    Some(Drive { name: main_of(&mounts, mount).at.display().to_string(), system, links, plug })
}

/// El nombre de siempre de un formato, y si guarda los enlaces y los permisos de Linux. Los de Windows no: en NTFS se
/// puede hacer un enlace, pero Windows no lo entendería y los permisos se pierden.
fn format(system: &str) -> (String, bool) {
    match system {
        "vfat" | "msdos" => ("FAT32".to_owned(), false),
        "exfat" | "fuse.exfat" => ("exFAT".to_owned(), false),
        "ntfs" | "ntfs3" | "fuseblk" | "fuse.ntfs-3g" => ("NTFS".to_owned(), false),
        other => (other.to_owned(), true),
    }
}

/// Los discos que abre el gestor de archivos van aquí. Si no están en `fstab`, tras reiniciar no se conectan solos.
fn opened_by_hand(at: &Path, fstab: &[u8]) -> bool {
    let places = ["/run/media", "/media"].iter().any(|p| at.starts_with(p));
    let written = fstab.split(|b| *b == b'\n').filter(|l| !l.trim_ascii_start().starts_with(b"#")).any(|line| {
        line.split(u8::is_ascii_whitespace).filter(|w| !w.is_empty()).nth(1).is_some_and(|w| Path::new(&mounts::unescape(w)) == at)
    });
    places && !written
}

/// Los números del disco de verdad: en btrfs los de `mountinfo` son inventados.
fn block(mount: &Mount) -> (u32, u32) {
    match fs::metadata(&mount.source) {
        Ok(m) if mount.source.starts_with("/dev/") && m.file_type().is_block_device() => (major(m.rdev()), minor(m.rdev())),
        _ => mount.device,
    }
}

/// ¿Se puede desenchufar? USB, tarjeta o disquete; en uno cifrado o repartido, si lo es alguno de los de debajo.
fn unplugs((major, minor): (u32, u32)) -> bool {
    let Ok(dir) = fs::canonicalize(format!("/sys/dev/block/{major}:{minor}")) else { return false };
    let usb = dir.components().any(|c| c.as_os_str().as_bytes().strip_prefix(b"usb").is_some_and(|n| !n.is_empty() && n.iter().all(u8::is_ascii_digit)));
    let whole = if dir.join("partition").exists() { dir.parent().unwrap_or(&dir) } else { &dir };
    let says = |file: &str, what: &str| fs::read_to_string(whole.join(file)).is_ok_and(|text| text.trim() == what);
    let under = || {
        let numbers = |e: fs::DirEntry| {
            let text = fs::read_to_string(e.path().join("dev")).ok()?;
            let (major, minor) = text.trim().split_once(':')?;
            Some((major.parse().ok()?, minor.parse().ok()?))
        };
        fs::read_dir(dir.join("slaves")).is_ok_and(|all| all.flatten().filter_map(numbers).any(unplugs))
    };
    usb || says("removable", "1") || says("device/type", "SD") || under()
}

/// Quién es: el identificador que el disco lleva dentro o, en la red, su dirección. `None`: no se sabe.
fn identity(mount: &Mount) -> Option<VolumeId> {
    let root = Some(mount.at.clone());
    if mount.is_network() {
        return Some(VolumeId { serial: fold(&mount.source), label: mount.source.clone(), root });
    }
    let block = block(mount);
    let label = listed("/dev/disk/by-label", block).map(|l| plain(&l)).unwrap_or_default();
    Some(VolumeId { serial: fold(&listed("/dev/disk/by-uuid", block)?), label, root })
}

/// Con qué nombre está ese disco en una de las listas de `/dev/disk`.
fn listed(list: &str, block: (u32, u32)) -> Option<String> {
    let same = |e: &fs::DirEntry| fs::metadata(e.path()).is_ok_and(|m| (major(m.rdev()), minor(m.rdev())) == block);
    fs::read_dir(list).ok()?.flatten().find(same).map(|e| e.file_name().to_string_lossy().into_owned())
}

/// Los signos de un nombre vienen como `\x20`.
fn plain(label: &str) -> String {
    let mut parts = label.split("\\x");
    let mut out = parts.next().unwrap_or_default().as_bytes().to_vec();
    for part in parts {
        match part.get(..2).and_then(|n| u8::from_str_radix(n, 16).ok()) {
            Some(byte) => {
                out.push(byte);
                out.extend(&part.as_bytes()[2..]);
            }
            None => out.extend([b"\\x", part.as_bytes()].concat()),
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// El identificador en un número, como el nº de serie de Windows (FNV-1a). Se guarda en el historial: no cambiarlo.
fn fold(id: &str) -> u32 {
    id.bytes().fold(0x811c_9dc5, |hash, b| (hash ^ u32::from(b)).wrapping_mul(0x0100_0193))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::place::FAT32_LIMIT;
    use crate::core::safe_fs::test_util::TempDir;

    #[test]
    fn the_root_is_there_with_its_space() {
        let disks = disks();
        let root = disks.iter().find(|d| d.label == "/").expect("siempre hay algo en /");
        assert!(root.free <= root.total);
        assert!(free_space(Path::new("/")).is_some() && free_space(Path::new("/no/existe")).is_none());
    }

    #[test]
    fn formats_say_what_they_keep() {
        assert!(format("ext4").1 && format("btrfs").1 && !format("ntfs3").1);
        let (system, links) = format("vfat");
        assert!(Drive { name: "/x".into(), system, links, plug: Plug::External }.too_big(FAT32_LIMIT));
        assert!(Drive::of(Path::new("relativa")).is_none());
        assert_eq!(Drive::of(Path::new("/")).unwrap().name, "/");
    }

    #[test]
    fn a_drive_opened_by_hand_is_recognised() {
        let fstab = b"# /dev/x /run/media/ana/Otro ext4\nUUID=1 / ext4 defaults 0 1\nUUID=2\t/run/media/ana/Mi\\040disco  ext4 nofail\n";
        let by_hand = |at: &str| opened_by_hand(Path::new(at), fstab);
        assert!(by_hand("/run/media/ana/USB") && by_hand("/media/ana/USB") && by_hand("/run/media/ana/Otro"));
        assert!(!by_hand("/run/media/ana/Mi disco") && !by_hand("/mnt/datos") && !by_hand("/"));
    }

    #[test]
    fn a_drive_inside_a_folder_is_found() {
        let tmp = TempDir::new();
        assert_eq!(mounted_inside(tmp.path()), None);
        assert!(mounted_inside(Path::new("/")).is_some() && mounted_inside(Path::new("/proc")).is_some());
    }

    #[test]
    fn an_unplugged_drive_is_not_mistaken_for_the_one_below() {
        let tmp = TempDir::new();
        let path = tmp.path().join("datos");
        let gone = VolumeId { serial: 1, label: "USB".into(), root: Some(tmp.path().to_path_buf()) };
        assert!(!is_here(&path, Some(&gone)), "la carpeta sigue, el disco no");
        assert!(is_here(&path, None) && !is_here(&path.join("x"), None));
        if let Some(now) = volume_of(&path) {
            assert!(is_here(&path, Some(&now)));
            assert!(!is_here(&path, Some(&VolumeId { root: Some("/otro".into()), ..now })));
        }
    }

    #[test]
    fn names_and_numbers_are_stable() {
        assert_eq!(fold(""), 0x811c_9dc5);
        assert_eq!(fold("a"), 0xe40c_292c);
        assert_eq!(plain(r"Mi\x20disco\xc3\xb1"), "Mi discoñ");
        assert_eq!(plain(r"a\xzz"), r"a\xzz");
    }
}
