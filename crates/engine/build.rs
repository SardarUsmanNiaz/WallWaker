fn main() {
    println!("cargo:rerun-if-changed=engine.rc");
    println!("cargo:rerun-if-changed=engine.manifest");
    embed_resource::compile("engine.rc", embed_resource::NONE).manifest_required().unwrap();
}
