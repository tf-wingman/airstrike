fn main() {
    // Include newly added migrations even when no Rust source files changed.
    println!("cargo::rerun-if-changed=../db/migrations");
}
