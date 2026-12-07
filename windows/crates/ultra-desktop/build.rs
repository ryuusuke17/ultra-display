fn main() {
    println!("cargo:rerun-if-changed=app.manifest");
    println!("cargo:rerun-if-changed=assets/ultra.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        // Icon id 1: exe icon (Explorer, taskbar, shortcuts) and the tray icon (tray.rs).
        res.set_icon_with_id("assets/ultra.ico", "1")
            .set_manifest_file("app.manifest")
            .set("ProductName", "Ultra Display")
            .set("FileDescription", "Ultra Display")
            .set("CompanyName", "Ultra Display");
        res.compile().expect("compiling Windows resources (exe icon + manifest)");
    }
}
