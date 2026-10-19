use std::env;

fn main() {
    println!("cargo:rerun-if-changed=../../resources/windows/dome.rc");
    println!("cargo:rerun-if-changed=../../resources/windows/dome.manifest");
    println!("cargo:rerun-if-changed=../../resources/windows/Dome.ico");

    let target_os =
        env::var("CARGO_CFG_TARGET_OS").expect("CARGO_CFG_TARGET_OS must be set by cargo");
    if target_os != "windows" {
        return;
    }

    // Cross-compiling from macOS to x86_64-pc-windows-gnu needs
    // `x86_64-w64-mingw32-windres` on PATH, from `brew install mingw-w64`.
    embed_resource::compile("../../resources/windows/dome.rc", embed_resource::NONE)
        .manifest_required()
        .unwrap();
}
