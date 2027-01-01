//! The icon and version resource (`rustypad.rc`), on Windows. The .rc says 0.1.0 as a placeholder: the crate's version is
//! written into a copy in OUT_DIR (with the icon next to it, so the relative path in the .rc still works).

fn main() {
    println!("cargo:rerun-if-changed=rustypad.rc");
    println!("cargo:rerun-if-changed=assets/rustypad.ico");
    if std::env::var("CARGO_CFG_TARGET_FAMILY").as_deref() == Ok("wasm") {
        let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
        let fonts = std::path::PathBuf::from(std::env::var("WINDIR").expect("the preview is built on Windows")).join("Fonts");
        for name in ["CascadiaMono.ttf", "consola.ttf", "cour.ttf", "arial.ttf"] {
            std::fs::copy(fonts.join(name), out.join(name)).expect("copy a Windows font for the preview");
        }
        return;
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let ver = std::env::var("CARGO_PKG_VERSION").unwrap();
    let commas = format!("{},0", ver.replace('.', ","));
    let assets = out.join("assets");
    std::fs::create_dir_all(&assets).expect("create the assets folder");
    std::fs::copy(dir.join("assets/rustypad.ico"), assets.join("rustypad.ico")).expect("copy the icon");
    let text = std::fs::read_to_string(dir.join("rustypad.rc"))
        .expect("read rustypad.rc")
        .replace("0,1,0,0", &commas)
        .replace("\"0.1.0\"", &format!("\"{ver}\""));
    let copy = out.join("rustypad.rc");
    std::fs::write(&copy, text).expect("write rustypad.rc");
    embed_resource::compile(&copy, embed_resource::NONE).manifest_optional().expect("embed the resources");
}
