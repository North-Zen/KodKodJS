use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;

fn kod_bin() -> &'static str {
    env!("CARGO_BIN_EXE_kod")
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .to_path_buf()
}

fn pick_free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    listener.local_addr().expect("local addr").port()
}

#[test]
fn integration_https_and_tls_roundtrip() {
    let dir = std::env::temp_dir().join(format!("kod_https_tls_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create cert temp dir");

    let cert_path = dir.join("cert.pem");
    let key_path = dir.join("key.pem");
    let openssl_out = Command::new("openssl")
        .args([
            "req",
            "-x509",
            "-newkey",
            "rsa:2048",
            "-keyout",
            key_path.to_str().unwrap(),
            "-out",
            cert_path.to_str().unwrap(),
            "-days",
            "1",
            "-nodes",
            "-subj",
            "/CN=127.0.0.1",
            "-addext",
            "subjectAltName=IP:127.0.0.1",
        ])
        .output()
        .expect("run openssl to generate test certificate");
    assert!(
        openssl_out.status.success(),
        "openssl failed: {}",
        String::from_utf8_lossy(&openssl_out.stderr)
    );

    let https_port = pick_free_port();
    let tls_port = pick_free_port();
    let script = repo_root()
        .join("tests")
        .join("integration")
        .join("https_tls_test.js");

    let out = Command::new(kod_bin())
        .arg(&script)
        .current_dir(repo_root())
        .env("KOD_TEST_CERT", &cert_path)
        .env("KOD_TEST_KEY", &key_path)
        .env("KOD_HTTPS_PORT", https_port.to_string())
        .env("KOD_TLS_PORT", tls_port.to_string())
        .output()
        .expect("run kod https_tls_test.js");

    let _ = std::fs::remove_dir_all(&dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "https_tls_test.js failed (code {:?}):\nstdout:\n{}\nstderr:\n{}",
        out.status.code(),
        stdout,
        stderr
    );
    assert!(
        stdout.contains("ALL_HTTPS_TLS_TESTS_PASSED"),
        "missing pass marker in stdout:\n{}",
        stdout
    );
}

#[test]
fn integration_esm_and_typescript_scripts() {
    let root = repo_root();
    let scripts = [
        root.join("tests")
            .join("integration")
            .join("esm_test")
            .join("main.mjs"),
        root.join("tests")
            .join("integration")
            .join("esm_test")
            .join("pkg_esm")
            .join("index.js"),
        root.join("tests")
            .join("integration")
            .join("parity_smoke_test.js"),
    ];

    for script in scripts {
        let out = Command::new(kod_bin())
            .arg(&script)
            .current_dir(&root)
            .output()
            .unwrap_or_else(|e| panic!("failed to run {}: {}", script.display(), e));
        assert!(
            out.status.success(),
            "script {} failed (code {:?}):\nstdout:\n{}\nstderr:\n{}",
            script.display(),
            out.status.code(),
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    let ts_test = root
        .join("tests")
        .join("integration")
        .join("ts_test")
        .join("sample.test.ts");
    let ts_out = Command::new(kod_bin())
        .arg("test")
        .arg(&ts_test)
        .current_dir(&root)
        .output()
        .expect("run kod test sample.test.ts");
    assert!(
        ts_out.status.success(),
        "ts_test failed (code {:?}):\nstdout:\n{}\nstderr:\n{}",
        ts_out.status.code(),
        String::from_utf8_lossy(&ts_out.stdout),
        String::from_utf8_lossy(&ts_out.stderr)
    );
}

#[test]
fn integration_mutant_framework_suite() {
    // Mutant (decorator-based DI + HTTP framework) exercises TS decorators, metadata,
    // streams and the HTTP server/client end to end.
    let root = repo_root();
    let out = Command::new(kod_bin())
        .arg("test")
        .arg(root.join("packages").join("mutant"))
        .current_dir(&root)
        .output()
        .expect("run kod test packages/mutant");
    assert!(
        out.status.success(),
        "mutant suite failed (code {:?}):\nstdout:\n{}\nstderr:\n{}",
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn integration_napi_official_headers() {
    let root = repo_root();
    let napi_script = root.join("tests").join("napi").join("test_napi.js");
    let out = Command::new(kod_bin())
        .arg(&napi_script)
        .current_dir(&root)
        .output()
        .expect("run kod test_napi.js");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "N-API suite failed (code {:?}):\nstdout:\n{}\nstderr:\n{}",
        out.status.code(),
        stdout,
        stderr
    );
    assert!(
        stdout.contains("N-API addon tests passed!"),
        "missing pass marker in stdout:\n{}",
        stdout
    );
}
