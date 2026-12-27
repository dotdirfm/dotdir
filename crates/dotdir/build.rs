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
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        configure_debug_unwind();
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

fn configure_debug_unwind() {
    // Unoptimized builds exceed the compact table's 24-bit DWARF offset.
    // Keep unwind data intact and silence only Apple's debug-size diagnostic.
    if std::env::var("PROFILE").as_deref() != Ok("debug")
        || std::env::var("OPT_LEVEL").as_deref() != Ok("0")
        || std::env::var_os("RUSTC_LINKER").is_some()
    {
        return;
    }

    // Older Xcode linkers don't recognize this option.
    const FLAG: &str = "-no_warn_eh_frame_too_large";
    println!("cargo:rerun-if-env-changed=DEVELOPER_DIR");
    if std::process::Command::new("xcrun")
        .args(["ld", FLAG, "-v"])
        .output()
        .is_ok_and(|output| output.status.success())
    {
        println!("cargo:rustc-link-arg=-Wl,{FLAG}");
    }
}
