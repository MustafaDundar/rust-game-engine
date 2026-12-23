//! Gives the program a bigger main stack on Windows, where it is 1 MB instead
//! of 8 MB: reading scenes inside scenes needs more in debug builds.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    if var("CARGO_CFG_TARGET_OS") == "windows" {
        let size = 32 << 20;
        match &*var("CARGO_CFG_TARGET_ENV") {
            "msvc" => println!("cargo::rustc-link-arg-bins=/STACK:{size}"),
            _ => println!("cargo::rustc-link-arg-bins=-Wl,--stack,{size}"),
        }
    }
}
