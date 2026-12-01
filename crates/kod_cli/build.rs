fn main() {
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();

    if target_os == "linux" {
        println!("cargo:rustc-link-arg=-Wl,--export-dynamic");
    } else if target_os == "windows" && target_env == "msvc" {
        let napi_path = "../kod_core/src/napi.rs";
        println!("cargo:rerun-if-changed={}", napi_path);
        let src = std::fs::read_to_string(napi_path)
            .expect("failed to read ../kod_core/src/napi.rs for N-API exports");
        for line in src.lines() {
            if let Some(rest) = line
                .trim_start()
                .strip_prefix("pub unsafe extern \"C\" fn ")
            {
                if let Some(sym) = rest.split('(').next().map(str::trim) {
                    if sym.starts_with("napi_") {
                        println!("cargo:rustc-link-arg=/EXPORT:{}", sym);
                    }
                }
            }
        }
    }
}
