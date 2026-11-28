fn main() {
    // Build time shown in Settings → Version and the panel; set by rust/build.sh, empty in dev builds.
    println!("cargo:rerun-if-env-changed=MOLECP_BUILD_TIME");
    let build_time = std::env::var("MOLECP_BUILD_TIME").unwrap_or_default();
    println!("cargo:rustc-env=MOLECP_BUILD_TIME={build_time}");
    tauri_build::build();
}
