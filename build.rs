// Incrusta el icono y los datos de versión en el .exe de Windows.
fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // Para que RTSS la encuentre (está en main.rs).
        println!("cargo:rustc-link-arg-bins=/EXPORT:RTSSHooksCompatibility,DATA");
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("ProductName", "PathShift");
        res.set("FileDescription", "PathShift");
        if let Err(e) = res.compile() {
            panic!("no se pudo incrustar el icono: {e}");
        }
    }
}
