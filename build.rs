fn main() {
    // the target triple, used by `gianni update` to pick the right release asset
    println!("cargo:rustc-env=GIANNI_TARGET={}", std::env::var("TARGET").unwrap_or_default());
    println!("cargo:rerun-if-changed=build.rs");
}
