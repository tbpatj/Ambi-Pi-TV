fn main() {
    // Rebuild when the embedded frontend (web/, see src/web.rs) changes. Vite's
    // output has content-hashed file names, so new files must trigger a
    // rebuild too, not only edits to files that were already embedded.
    println!("cargo:rerun-if-changed=web");
    println!("cargo:rerun-if-changed=build.rs");
}
