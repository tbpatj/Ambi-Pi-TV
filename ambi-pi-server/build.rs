use std::fs;

fn main() {
    // Rebuild when the embedded frontend (web/, see src/web.rs) changes. Vite's
    // output has content-hashed file names, so new files must trigger a
    // rebuild too, not only edits to files that were already embedded.
    println!("cargo:rerun-if-changed=web");
    println!("cargo:rerun-if-changed=build.rs");

    // For the updater (src/update.rs): which release asset this binary uses.
    let target = std::env::var("TARGET").expect("cargo sets TARGET");
    println!("cargo:rustc-env=AMBI_PI_TARGET={target}");

    // Where releases come from. Set by the release workflow to the GitHub
    // repository; builds without it report updates as not configured.
    println!("cargo:rerun-if-env-changed=AMBI_PI_UPDATE_REPO");

    // Public half of the minisign key the release workflow signs with. The
    // directory (not the file) is watched so a missing key doesn't force a
    // rebuild every time.
    println!("cargo:rerun-if-changed=keys");
    if let Ok(text) = fs::read_to_string("keys/update.pub") {
        // minisign .pub files: an "untrusted comment:" line, then the key.
        if let Some(key) = text
            .lines()
            .map(str::trim)
            .rfind(|line| !line.is_empty() && !line.starts_with("untrusted comment:"))
        {
            println!("cargo:rustc-env=AMBI_PI_UPDATE_PUBKEY={key}");
        }
    }
}
