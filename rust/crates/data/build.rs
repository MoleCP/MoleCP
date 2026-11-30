fn main() {
    // Build time of this build (set by rust/build.sh, empty in dev builds) – part of `mcp_sessions::BUILD`, which the
    // MCP process sends with every control request so the app can tell MCP processes of a former build.
    println!("cargo:rerun-if-env-changed=MOLECP_BUILD_TIME");
    let build_time = std::env::var("MOLECP_BUILD_TIME").unwrap_or_default();
    println!("cargo:rustc-env=MOLECP_BUILD_TIME={build_time}");
}
