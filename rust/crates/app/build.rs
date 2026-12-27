fn main() {
    // Build time shown in Settings → Version and the panel; set by rust/build.sh, empty in dev builds.
    println!("cargo:rerun-if-env-changed=MOLECP_BUILD_TIME");
    let build_time = std::env::var("MOLECP_BUILD_TIME").unwrap_or_default();
    println!("cargo:rustc-env=MOLECP_BUILD_TIME={build_time}");
    // Builds of organizations that hand out versions themselves (ADR 0057 addendum): `off` leaves the update check out.
    // Anything unknown stops the build – a typo must not ship a build that still suggests the public releases.
    println!("cargo:rerun-if-env-changed=MOLECP_UPDATE_CHECK");
    let update_check = match std::env::var("MOLECP_UPDATE_CHECK").unwrap_or_default().as_str() {
        "" | "on" => "on",
        "off" => "off",
        other => {
            println!("cargo:error=MOLECP_UPDATE_CHECK: expected on or off, got \"{other}\"");
            std::process::exit(1);
        }
    };
    println!("cargo:rustc-env=MOLECP_UPDATE_CHECK={update_check}");
    tauri_build::build();
}
