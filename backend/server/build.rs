fn main() {
    // SQLx embeds migrations at compile time, including newly added files.
    println!("cargo:rerun-if-changed=../db/migrations");
}
