#[allow(dead_code)]
#[path = "../../extensions/embedded/vscode-adapter/vscode_bundle.rs"]
mod adapter;
fn main() {
    use sha2::{Digest, Sha256};
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let dir = out.join("vscode-adapter");
    adapter::stage(&dir).unwrap();
    println!("cargo:rerun-if-changed=../../extensions/embedded/vscode-adapter");
    std::fs::write(
        out.join("adapter.sha256"),
        Sha256::digest(adapter::HOST.as_bytes()),
    )
    .unwrap();
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=windows.rc");
    println!("cargo:rerun-if-changed=../../packaging/windows/dotdir.ico");

    let (layout_source, libraries): (&str, &[&str]) =
        match std::env::var("CARGO_CFG_TARGET_OS").as_deref() {
            Ok("macos") => ("keyboard_layouts.c", &["framework=Carbon"]),
            Ok("windows") => ("keyboard_layouts_windows.c", &["user32"]),
            Ok("linux") => (
                "keyboard_layouts_linux.c",
                &["xkbcommon-x11", "xkbcommon", "xcb"],
            ),
            _ => return,
        };
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rerun-if-changed=src/network_cost.c");
        println!("cargo:rustc-link-lib=framework=Network");
        cc::Build::new()
            .file("src/network_cost.c")
            .flag("-fblocks")
            .compile("dotdir_network_cost");
    }
    let source = format!("src/mnemonics/{layout_source}");
    println!("cargo:rerun-if-changed={source}");
    cc::Build::new()
        .file(source)
        .compile("dotdir_keyboard_layouts");
    for lib in libraries {
        println!("cargo:rustc-link-lib={lib}");
    }

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let source = "src/file_drag_windows.c";
        println!("cargo:rerun-if-changed={source}");
        cc::Build::new().file(source).compile("dotdir_file_drag");
        for lib in ["shell32", "ole32", "uuid", "user32"] {
            println!("cargo:rustc-link-lib={lib}");
        }
        embed_resource::compile_for("windows.rc", ["dotdir"], embed_resource::NONE)
            .manifest_required()
            .expect("compile the DotDir Windows icon resource");
    }
}
