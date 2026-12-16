//! Embeds the icon and version metadata into the Windows executable.
//!
//! The icon is stored as resource ordinal 1, which Explorer shows for the exe
//! and `src/platform.rs` loads at runtime for the window/taskbar icon.
//! Regenerate the icon with `python tools/make_icon.py`.

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=build.rs");

    // Build scripts run on the host; check the *target* OS.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let mut res = winresource::WindowsResource::new();
    res.set_icon_with_id("assets/icon.ico", "1")
        .set("ProductName", "Aether-Foundry")
        .set("FileDescription", "Aether-Foundry")
        .set("InternalName", "aether-foundry")
        .set("OriginalFilename", "AetherFoundry.exe");
    // Only the game binary, not test harnesses: endpoint-security tools
    // (Bitdefender, seen here) quarantine freshly linked, unsigned test exes
    // that carry product metadata, which breaks `cargo test`.
    if let Err(e) = res.compile_for("aether-foundry") {
        // Don't break dev builds on machines without the Windows SDK's rc.exe;
        // the game runs fine, just without an embedded icon.
        println!("cargo:warning=could not embed Windows resources (icon/version): {e}");
    }
}
