fn main() {
    println!("cargo:rerun-if-changed=launcher.rc");
    println!("cargo:rerun-if-changed=assets/launcher.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // The first GPUI frame can exhaust MSVC's 1 MiB main stack. Reserve
        // address space for this executable only, keeping the default commit.
        let stack = match std::env::var("CARGO_CFG_TARGET_ENV").as_deref() {
            Ok("msvc") => "/STACK:8388608",
            Ok("gnu") => "-Wl,--stack,8388608",
            _ => panic!("Unsupported Windows linker for launcher-gpui"),
        };
        println!("cargo:rustc-link-arg-bin=launcher-gpui={stack}");

        embed_resource::compile_for("launcher.rc", &["launcher-gpui"], embed_resource::NONE)
            .manifest_required()
            .expect("Cannot embed the Windows launcher icon");
    }
}
