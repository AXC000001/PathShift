use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64};

use crate::core::{LinkKind, safe_fs};
use crate::core::cause::Cause;
use crate::core::place::{self, Drive, Plug};
use crate::core::safe_fs::test_util::{precious_dir, TempDir};
use crate::core::sys::links::USUAL;
use crate::core::sys::paths::drive_label;
use super::{build_plan, Level, Options, Plan, Scan, SpaceForecast};
use super::paths::{clean_path, dest_in_folder, free_dest, is_inside, same_path, with_suffix};
use super::places::{Protected, protected_hit};
use super::source::{check_cloud, scan_source};
use super::target::{check_copy, check_drives};

fn plan(src: &Path, dst: &Path, kind: LinkKind) -> Plan {
    build_plan(src, dst, kind, Options::default(), &AtomicU64::new(0))
}

#[test]
#[cfg_attr(not(windows), ignore = "etapa 4 (docs/linux.md)")]
fn space_forecast_and_drive_labels() {
    let f = SpaceForecast {
        source_drive: "C:".into(),
        source_free: 10,
        dest_drive: "D:".into(),
        dest_free: 100,
        bytes: 30,
    };
    assert_eq!((f.source_after(), f.dest_after()), (40, 70));
    assert_eq!(SpaceForecast { dest_free: 5, ..f }.dest_after(), 0);
    assert_eq!(drive_label(Path::new(r"c:\Users\X")), "C:");
    assert_eq!(drive_label(Path::new(r"\\?\D:\datos")), "D:");
    assert_eq!(drive_label(Path::new("relativa")), "");
    // Mismo disco: no se libera nada, no hay previsión.
    let tmp = TempDir::new();
    let (src, _) = precious_dir(tmp.path());
    assert!(plan(&src, &tmp.path().join("nuevo"), USUAL).space.is_none());
}

fn expert_plan(src: &Path, dst: &Path) -> Plan {
    let opts = Options {
        allow_program_dirs: true,
        ..Default::default()
    };
    build_plan(src, dst, USUAL, opts, &AtomicU64::new(0))
}

#[test]
#[cfg_attr(not(windows), ignore = "comprueba cosas de Windows")]
fn program_dirs_need_expert_option_and_windows_parts_never_move() {
    let pf = PathBuf::from(std::env::var_os("ProgramFiles").unwrap());
    let pd = PathBuf::from(std::env::var_os("ProgramData").unwrap());
    let game = pf.join("UnJuegoQueNoExiste");
    let dst = Path::new(r"D:\Juegos\UnJuegoQueNoExiste");

    // Sin la opción: bloqueado.
    assert!(blocked_with(&plan(&game, dst, USUAL), "protegida"));
    // Con la opción: ya no está protegido (falla solo porque no existe) y avisa.
    let pl = expert_plan(&game, dst);
    assert!(!blocked_with(&pl, "protegida"), "{:?}", pl.checks);
    assert!(blocked_with(&pl, "no existe"));
    assert!(pl.checks.iter().any(|c| c.level == Level::Warn && c.msg.contains("programas")));

    // Nunca: la raíz, ni componentes de Windows, ni Windows mismo.
    for never in [
        pf.clone(),
        pd.clone(),
        pf.join("WindowsApps"),
        pf.join("Common Files").join("algo"),
        pf.join("Windows Defender"),
        pd.join("Microsoft").join("Windows"),
        PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("Fonts"),
    ] {
        let pl = expert_plan(&never, dst);
        assert!(
            blocked_with(&pl, "protegida") || blocked_with(&pl, "componente de Windows"),
            "{}: {:?}",
            never.display(),
            pl.checks
        );
    }
}

fn blocked_with(plan: &Plan, needle: &str) -> bool {
    plan.checks
        .iter()
        .any(|c| c.level == Level::Block && c.msg.contains(needle))
}

#[test]
fn what_a_drive_does_not_take_is_said_before_moving() {
    let drive = |system: &str, plug| Drive { name: "E:".into(), system: system.into(), links: system == "NTFS", plug };
    let run = |from: &Drive, to: Option<&Drive>, kind, scan: &Scan, battery| {
        let mut plan = Plan::default();
        check_drives(&mut plan, Some(from), to, kind);
        check_copy(&mut plan, scan, to, battery);
        plan
    };
    let (ntfs, fat) = (drive("NTFS", Plug::Inside), drive("FAT32", Plug::External));
    let small = Scan { largest: (10, "a".into()), ..Default::default() };
    let warned = |p: &Plan, s: &str| p.checks.iter().any(|c| c.level == Level::Warn && c.msg.contains(s));
    // Todo normal: ni una palabra.
    assert!(run(&ntfs, Some(&ntfs), USUAL, &small, None).checks.is_empty());
    assert!(run(&ntfs, None, USUAL, &small, Some(90)).checks.is_empty());
    assert!(blocked_with(&run(&fat, None, USUAL, &small, None), "no se pueden crear enlaces"));
    let usb = run(&ntfs, Some(&fat), USUAL, &small, Some(20));
    assert!(usb.can_execute() && warned(&usb, "desconectar") && warned(&usb, "no NTFS") && warned(&usb, "20 %"), "{:?}", usb.checks);
    let huge = Scan { largest: (place::FAT32_LIMIT, "peli.mkv".into()), links: 1, online: 3, ..Default::default() };
    let p = run(&ntfs, Some(&fat), USUAL, &huge, None);
    assert!(blocked_with(&p, "peli.mkv") && blocked_with(&p, "Dentro hay enlaces") && warned(&p, "solo están en la nube: 3"));
    let net = drive("NTFS", Plug::Network);
    assert!(blocked_with(&run(&ntfs, Some(&net), LinkKind::Junction, &small, None), "unidad de red"));
    assert!(warned(&run(&ntfs, Some(&net), LinkKind::Symlink, &small, None), "unidad de red"));
}

#[test]
#[cfg_attr(not(windows), ignore = "comprueba cosas de Windows")]
fn the_cloud_does_not_follow_links() {
    let clouds = [PathBuf::from(r"C:\Users\X\OneDrive")];
    let said = |from: &str, to: &str| {
        let mut plan = Plan::default();
        check_cloud(&mut plan, Path::new(from), Path::new(to), &clouds);
        plan.checks.into_iter().map(|c| c.msg).collect::<String>()
    };
    assert!(said(r"C:\Users\X\OneDrive\Fotos", r"D:\Fotos").contains("Esta carpeta está en OneDrive"));
    assert!(said(r"C:\Fotos", r"C:\Users\X\OneDrive\Fotos").contains("El destino está en OneDrive"));
    assert!(said(r"C:\Fotos", r"D:\Fotos").is_empty());
}

#[test]
#[cfg_attr(not(windows), ignore = "comprueba cosas de Windows")]
fn inside_is_by_component_and_case_insensitive() {
    assert!(is_inside(Path::new(r"C:\Users\X\AppData"), Path::new(r"c:\users")));
    assert!(!is_inside(Path::new(r"C:\ab"), Path::new(r"C:\a")));
    assert!(!is_inside(Path::new(r"C:\a"), Path::new(r"C:\a\")));
    assert!(same_path(Path::new(r"C:\a\"), Path::new(r"c:\A")));
}

#[test]
#[cfg_attr(not(windows), ignore = "comprueba cosas de Windows")]
fn protected_blocks_exact_ancestor_and_tree() {
    let list = vec![
        Protected {
            path: r"C:\Users\X".into(),
            tree: false,
        },
        Protected {
            path: r"C:\Windows".into(),
            tree: true,
        },
    ];
    assert!(protected_hit(Path::new(r"C:\Users\X"), &list).is_some());
    assert!(protected_hit(Path::new(r"C:\Users"), &list).is_some());
    assert!(protected_hit(Path::new(r"C:\Windows\System32"), &list).is_some());
    assert!(protected_hit(Path::new(r"C:\Users\X\AppData\Roaming\Discord"), &list).is_none());
    assert!(protected_hit(Path::new(r"D:\Juegos"), &list).is_none());
}

#[test]
#[cfg_attr(not(windows), ignore = "comprueba cosas de Windows")]
fn real_user_profile_is_blocked() {
    let profile = PathBuf::from(std::env::var_os("USERPROFILE").unwrap());
    let pl = plan(&profile, Path::new(r"D:\perfil-movido"), USUAL);
    assert!(blocked_with(&pl, "protegida"), "{:?}", pl.checks);
}

#[test]
fn relative_paths_are_blocked() {
    let pl = plan(Path::new("carpeta"), Path::new(r"D:\x"), USUAL);
    assert!(blocked_with(&pl, "completas"));
}

#[test]
fn blocked_plan_does_not_walk_the_folder() {
    let tmp = TempDir::new();
    let (src, _) = precious_dir(tmp.path());
    fs::create_dir(tmp.path().join("ocupado")).unwrap();
    let (taken, _) = precious_dir(&tmp.path().join("ocupado"));
    // El destino ya existe: bloquea, así que no hace falta recorrer el origen.
    let pl = plan(&src, &taken, USUAL);
    assert!(blocked_with(&pl, "ya existe"));
    assert!(pl.scan.is_none(), "no se recorrió la carpeta");
    // Con un destino libre sí se recorre.
    let ok = plan(&src, &tmp.path().join("libre"), USUAL);
    assert_eq!(ok.scan.unwrap().files, 1);
}

#[test]
fn blocks_missing_source_and_existing_dest() {
    let tmp = TempDir::new();
    let (existing, _) = precious_dir(tmp.path());
    let pl = plan(&tmp.path().join("no-existe"), &existing, USUAL);
    assert!(blocked_with(&pl, "no existe"));
    assert!(blocked_with(&pl, "ya existe"));
    assert!(pl.steps.is_empty());
}

#[test]
fn warns_about_browsers_and_anticheat_but_does_not_block() {
    let tmp = TempDir::new();
    let src = tmp.path().join("Google");
    fs::create_dir_all(src.join("Chrome").join("Application")).unwrap();
    fs::write(src.join("Chrome").join("Application").join("Chrome.EXE"), b"x").unwrap();
    fs::create_dir_all(src.join("Juego").join("EasyAntiCheat")).unwrap();

    let pl = plan(&src, &tmp.path().join("nuevo"), USUAL);
    assert!(pl.can_execute(), "solo avisa: {:?}", pl.checks);
    let warned = |needle: &str| {
        pl.checks.iter().filter(|c| c.level == Level::Warn && c.msg.contains(needle)).count()
    };
    assert_eq!(warned("navegador"), 1);
    assert_eq!(warned("antitrampas"), 1);

    // Una carpeta normal no avisa de nada de eso.
    fs::create_dir(tmp.path().join("otra")).unwrap();
    let (normal, _) = precious_dir(&tmp.path().join("otra"));
    let pl = plan(&normal, &tmp.path().join("nuevo2"), USUAL);
    assert!(!pl.checks.iter().any(|c| c.msg.contains("navegador") || c.msg.contains("antitrampas")));
}

#[test]
#[cfg_attr(not(windows), ignore = "etapa 4 (docs/linux.md)")]
fn pasting_the_parent_folder_adds_the_name() {
    let tmp = TempDir::new();
    let (src, _) = precious_dir(tmp.path());
    let apps = tmp.path().join("Apps");
    fs::create_dir(&apps).unwrap();
    let inside = apps.join("datos-reales");
    assert_eq!(dest_in_folder(&src, &apps), inside);
    assert!(plan(&src, &inside, USUAL).can_execute());
    // Ruta nueva: se respeta tal cual.
    assert_eq!(dest_in_folder(&src, &inside), inside);
    // Ya ocupada con ese nombre (sin importar mayúsculas): no se mete dentro.
    let taken = apps.join("DATOS-reales");
    fs::create_dir(&taken).unwrap();
    assert_eq!(dest_in_folder(&src, &taken), taken);
    assert_eq!(dest_in_folder(&src, Path::new(r"C:\")), Path::new(r"C:\datos-reales"));
    assert_eq!(clean_path(" \"D:\\Mis datos\" "), r"D:\Mis datos");
}

#[test]
#[cfg_attr(not(windows), ignore = "etapa 4 (docs/linux.md)")]
fn existing_dest_suggests_a_free_name() {
    let tmp = TempDir::new();
    let (src, _) = precious_dir(tmp.path());
    let taken = tmp.path().join("Google");
    fs::create_dir(&taken).unwrap();
    // «Google (2)» está ocupado y de «Google (3)» queda una copia parcial.
    fs::create_dir(tmp.path().join("Google (2)")).unwrap();
    fs::create_dir(with_suffix(&tmp.path().join("Google (3)"), safe_fs::STAGING_SUFFIX))
        .unwrap();

    let pl = plan(&src, &taken, USUAL);
    assert!(blocked_with(&pl, "ya existe"));
    let free = pl.free_dest.expect("propone un nombre");
    assert_eq!(free, tmp.path().join("Google (4)"));
    // El nombre propuesto pasa la comprobación del destino.
    let ok = plan(&src, &free, USUAL);
    assert!(ok.can_execute(), "{:?}", ok.checks);
    assert!(ok.free_dest.is_none());

    // Sin nombre (raíz de disco) no hay propuesta.
    assert!(free_dest(&src, Path::new(r"C:\")).is_none());
}

#[test]
#[cfg_attr(not(windows), ignore = "etapa 4 (docs/linux.md)")]
fn free_name_tells_where_the_folder_came_from() {
    let tmp = TempDir::new();
    let dest = tmp.path().join("Google");
    let free = |src: &str| free_dest(Path::new(src), &dest).unwrap();
    let named = |n: &str| tmp.path().join(n);
    assert_eq!(free(r"C:\Program Files (x86)\Google"), named("Google (x86)"));
    assert_eq!(free(r"C:\Users\X\AppData\Roaming\Google"), named("Google (Roaming)"));
    assert_eq!(free(r"C:\Google"), named("Google (2)")); // sin carpeta padre con nombre
    // Ese nombre también está ocupado: se pasa a los números.
    fs::create_dir(named("Google (x86)")).unwrap();
    assert_eq!(free(r"C:\Program Files (x86)\Google"), named("Google (2)"));
}

#[test]
fn blocks_source_that_is_already_a_link() {
    let tmp = TempDir::new();
    let (dir, _) = precious_dir(tmp.path());
    let link = tmp.path().join("enlace");
    crate::core::safe_fs::test_util::link(&dir, &link).unwrap();
    let pl = plan(&link, &tmp.path().join("nuevo"), USUAL);
    assert!(blocked_with(&pl, "ya es un enlace"));
}

#[test]
fn blocks_nested_paths() {
    let tmp = TempDir::new();
    let (dir, _) = precious_dir(tmp.path());
    let pl = plan(&dir, &dir.join("dentro"), USUAL);
    assert!(blocked_with(&pl, "uno dentro del otro"));
}

#[test]
fn blocks_hardlink_for_folders() {
    let tmp = TempDir::new();
    let (dir, _) = precious_dir(tmp.path());
    let pl = plan(&dir, &tmp.path().join("nuevo"), LinkKind::Hardlink);
    assert!(blocked_with(&pl, "Hardlink"));
}

#[test]
fn valid_plan_is_read_only_and_complete() {
    let tmp = TempDir::new();
    let (outside, _) = precious_dir(tmp.path());
    let src = tmp.path().join("App");
    fs::create_dir_all(src.join("sub")).unwrap();
    fs::write(src.join("a.txt"), b"12345").unwrap();
    fs::write(src.join("sub").join("b.bin"), b"678").unwrap();
    crate::core::safe_fs::test_util::link(&outside, src.join("sub").join("enlace")).unwrap();
    let dst = tmp.path().join("nuevo").join("App");

    let pl = plan(&src, &dst, USUAL);

    assert!(pl.can_execute(), "{:?}", pl.checks);
    let scan = pl.scan.as_ref().unwrap();
    assert_eq!((scan.files, scan.dirs, scan.bytes), (2, 1, 8));
    let warns: Vec<_> = pl.checks.iter().filter(|c| c.level == Level::Warn).collect();
    assert!(warns.iter().any(|c| c.msg.contains("1 enlace interno")));
    assert!(pl.checks.iter().any(|c| c.msg.contains("2 archivos")));
    assert!(warns.iter().any(|c| c.msg.contains("mismo disco")));
    assert!(pl.steps[0].title.contains("Crear la carpeta"));
    assert!(pl.steps.iter().any(|s| s.title.contains("sin copiar")));
    // Solo lectura: nada cambió en disco.
    assert!(src.join("a.txt").exists());
    assert!(fs::symlink_metadata(&dst).is_err());
    assert!(fs::symlink_metadata(dst.parent().unwrap()).is_err());
}

/// Quita permisos a todos (también al administrador) y los devuelve al soltarse.
struct Denied(PathBuf);
impl Denied {
    fn new(path: &Path, rights: &str) -> Self {
        icacls(path, &["/deny", &format!("*S-1-1-0:({rights})")]);
        Self(path.to_path_buf())
    }
}
impl Drop for Denied {
    fn drop(&mut self) {
        icacls(&self.0, &["/remove:d", "*S-1-1-0"]);
    }
}
fn icacls(path: &Path, args: &[&str]) {
    let done = std::process::Command::new("icacls").arg(path).args(args).output().unwrap();
    assert!(done.status.success(), "{done:?}");
}

/// Como la carpeta del actualizador de Google: antes solo se sabía a media copia.
#[test]
#[cfg_attr(not(windows), ignore = "comprueba cosas de Windows")]
fn what_windows_does_not_let_read_is_known_before_copying() {
    let tmp = TempDir::new();
    let (src, file) = precious_dir(tmp.path());
    let scan = |same_volume| {
        let mut plan = Plan::default();
        scan_source(&mut plan, &src, same_volume, &AtomicU64::new(0), &AtomicBool::new(false));
        plan
    };
    assert!(scan(false).can_execute());
    let denied = Denied::new(&file, "RD");
    let plan = scan(false);
    assert!(blocked_with(&plan, "no deja leer 1 elemento"), "{:?}", plan.checks);
    assert!(blocked_with(&plan, &file.display().to_string()), "dice cuál");
    assert!(scan(true).can_execute(), "en el mismo disco no se copia: no hace falta leerlo");
    // Y si pasa durante la copia, el error también dice qué archivo fue.
    let e = super::super::copier::copy_tree(&src, &tmp.path().join("copia"), &AtomicU64::new(0), &Default::default()).unwrap_err();
    assert!(e.to_string().contains(&file.display().to_string()) && !e.to_string().contains("os error"), "{e}");
    assert_eq!(super::super::copier::cause(&e), Some(Cause::Denied));
    drop(denied);
    assert!(scan(false).can_execute());
}

#[test]
#[cfg_attr(not(windows), ignore = "comprueba cosas de Windows")]
fn a_folder_that_cannot_be_renamed_or_a_closed_destination_block() {
    let tmp = TempDir::new();
    let parent = tmp.path().join("programas");
    fs::create_dir(&parent).unwrap();
    let (src, _) = precious_dir(&parent);
    let dst = tmp.path().join("nuevo");
    assert!(plan(&src, &dst, USUAL).can_execute());
    {
        let _denied = Denied::new(&parent, "AD");
        assert!(blocked_with(&plan(&src, &dst, USUAL), "cambiar el nombre"));
        assert!(blocked_with(&plan(&src, &parent.join("otra"), USUAL), "no te deja guardar"));
    }
    assert!(plan(&src, &dst, USUAL).can_execute());
}
