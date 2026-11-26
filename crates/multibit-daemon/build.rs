// On macOS the daemon runs from inside MultiBit.app, so any AppKit/ApplicationServices use makes
// the system treat it as a second foreground app (extra Dock icon). Embed an LSUIElement plist.
fn main() {
    println!("cargo:rerun-if-changed=Info.plist");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
        println!("cargo:rustc-link-arg-bins=-Wl,-sectcreate,__TEXT,__info_plist,{dir}/Info.plist");
    }
}
