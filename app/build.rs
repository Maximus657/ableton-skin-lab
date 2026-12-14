// The exe's icon and version information, for Explorer, the taskbar and the file's properties.

fn main() {
    println!("cargo:rerun-if-changed=assets/app.ico");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/app.ico")
        .set("ProductName", "Ableton Skin Lab")
        .set("FileDescription", "Ableton Skin Lab")
        .set("CompanyName", "blueberry")
        .set("LegalCopyright", "© 2026 blueberry")
        .set("OriginalFilename", "AbletonSkinLab.exe")
        .set("InternalName", "AbletonSkinLab");
    res.compile().expect("resources");
}
