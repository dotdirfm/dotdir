pub(crate) fn target_platform() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Some("darwin-arm64"),
        ("macos", "x86_64") => Some("darwin-x64"),
        ("windows", "aarch64") => Some("win32-arm64"),
        ("windows", "x86_64") => Some("win32-x64"),
        ("windows", "x86") => Some("win32-ia32"),
        ("linux", "aarch64") if cfg!(target_env = "musl") => Some("alpine-arm64"),
        ("linux", "x86_64") if cfg!(target_env = "musl") => Some("alpine-x64"),
        ("linux", "aarch64") => Some("linux-arm64"),
        ("linux", "x86_64") => Some("linux-x64"),
        ("linux", "arm") => Some("linux-armhf"),
        _ => None,
    }
}
