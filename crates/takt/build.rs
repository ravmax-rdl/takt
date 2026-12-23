//! Windows only: gives the main thread a larger stack, and embeds the app icon
//! in the exe, so Explorer and the taskbar show it.

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    // Laying out and painting nested elements happens on the main thread. Its
    // 1 MiB default overflowed when the event editor opened in a debug build;
    // Linux and macOS give 8 MiB.
    let stack = 8 * 1024 * 1024;
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg=/STACK:{stack}");
    } else {
        println!("cargo:rustc-link-arg=-Wl,--stack,{stack}");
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
