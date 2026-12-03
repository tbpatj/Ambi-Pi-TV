//! macOS only: tell the linker where Swift's static compatibility libraries
//! live. screencapturekit's Swift bridge needs `libswiftCompatibility56` and
//! friends, and its own build script only adds the path an Xcode install
//! has, so linking fails on a Mac with just the Command Line Tools. Swift
//! reports the real location in `-print-target-info`, for either install.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let Ok(output) = std::process::Command::new("xcrun")
        .args(["swift", "-print-target-info"])
        .output()
    else {
        return;
    };
    let info = String::from_utf8_lossy(&output.stdout);
    // The JSON has `"runtimeResourcePath": "<dir>"`; the static libraries
    // are in `<dir>/macosx`. A tiny scan avoids a JSON build-dependency.
    let Some(dir) = info
        .lines()
        .find(|line| line.contains("\"runtimeResourcePath\""))
        .and_then(|line| line.split('"').nth(3))
    else {
        return;
    };
    println!("cargo:rustc-link-search=native={dir}/macosx");
}
