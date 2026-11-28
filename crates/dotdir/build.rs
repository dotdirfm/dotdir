fn main() {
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
    let source = format!("src/mnemonics/{layout_source}");
    println!("cargo:rerun-if-changed={source}");
    cc::Build::new()
        .file(source)
        .compile("dotdir_keyboard_layouts");
    for lib in libraries {
        println!("cargo:rustc-link-lib={lib}");
    }

    embed_resource::compile_for("windows.rc", ["dotdir"], embed_resource::NONE)
        .manifest_required()
        .expect("compile the DotDir Windows icon resource");
}
