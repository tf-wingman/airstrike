fn main() {
    println!("cargo:rerun-if-changed=backend/db/migrations");
}
