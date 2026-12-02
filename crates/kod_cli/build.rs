include!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../kod_core/src/napi_exports.rs"
));

macro_rules! define_napi_export_names {
    ($($sym:ident),+ $(,)?) => {
        const NAPI_EXPORTS: &[&str] = &[$(stringify!($sym)),+];
    };
}

for_each_napi_export!(define_napi_export_names);

fn main() {
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();

    if target_os == "linux" {
        println!("cargo:rustc-link-arg=-Wl,--export-dynamic");
    } else if target_os == "windows" && target_env == "msvc" {
        println!("cargo:rerun-if-changed=../kod_core/src/napi_exports.rs");
        for sym in NAPI_EXPORTS {
            println!("cargo:rustc-link-arg=/EXPORT:{}", sym);
        }
    }
}
