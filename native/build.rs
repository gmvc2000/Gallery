fn main() {
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    // On Windows GNU, napi-sys resolves all Node-API symbols dynamically via libloading
    // from the host runtime (node.exe or electron.exe), so linking libnode.dll is unnecessary.
    if !(target_os == "windows" && target_env == "gnu") {
        napi_build::setup();
    }
}
