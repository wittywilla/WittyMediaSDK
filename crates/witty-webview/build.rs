//! Says which compiler this is, for `library::BUILD`.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let said = std::process::Command::new(rustc).arg("-V").output().map(|said| said.stdout).unwrap_or_default();
    println!("cargo::rustc-env=WITTY_RUSTC={}", String::from_utf8_lossy(&said).trim());
}
