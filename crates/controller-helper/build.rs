fn main() {
    println!("cargo:rerun-if-changed=windows/controller-helper.rc");
    println!("cargo:rerun-if-changed=windows/controller-helper.manifest");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("windows/controller-helper.rc", embed_resource::NONE)
            .manifest_required()
            .expect("Windows helper resources must compile");
    }
}
