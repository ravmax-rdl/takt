//! Embeds the app icon in the Windows exe, so Explorer and the taskbar show it.

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut resource = winresource::WindowsResource::new();
    resource.set_icon("assets/icon.ico");
    resource.set("ProductName", "takt");
    resource.set("FileDescription", "takt");
    // A missing resource compiler must not stop the build; the exe just has no icon.
    if let Err(error) = resource.compile() {
        println!("cargo:warning=cannot embed the icon: {error}");
    }
}
