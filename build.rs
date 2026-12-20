fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    #[cfg(feature = "desktop")]
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        println!("cargo::rerun-if-changed=assets/objectwatch.rc");
        println!("cargo::rerun-if-changed=assets/objectwatch.ico");
        embed_resource::compile(
            "assets/objectwatch.rc",
            embed_resource::ParamsIncludeDirs(["assets"]),
        )
        .manifest_required()
        .expect("Failed to embed the ObjectWatch icon");
    }
}
