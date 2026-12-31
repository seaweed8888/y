fn main() {
    let manifest = std::path::Path::new("assets").join("Y.manifest");
    println!("cargo:rerun-if-changed={}", manifest.display());
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        let manifest = std::fs::canonicalize(manifest).expect("Windows manifest");
        println!("cargo:rustc-link-arg-bin=y-desktop=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-bin=y-desktop=/MANIFESTINPUT:{}",
            manifest.display()
        );
    }
}
