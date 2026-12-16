// gfn-webos: the AES-GCM routine for the TV's processor. Nothing to build anywhere else.
fn main() {
    println!("cargo:rerun-if-changed=src/gcm_armv8.c");
    let target = |name: &str| std::env::var(name).unwrap_or_default();
    if target("CARGO_CFG_TARGET_ARCH") == "arm" && target("CARGO_CFG_TARGET_OS") == "linux" {
        cc::Build::new()
            .file("src/gcm_armv8.c")
            // scripts/arm-webos-gcc gives every file the processor the app is built for, whatever
            // the flags say, except one that defines this.
            .define("GFN_ARMV8_CRYPTO", None)
            .warnings(false)
            .opt_level(3)
            .compile("gcm_armv8");
    }
}
