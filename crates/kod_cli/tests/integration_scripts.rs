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

#[test]
fn integration_http_keepalive_abort_and_graceful_soak() {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpStream;

    let port = pick_free_port();
    let dir = std::env::temp_dir().join(format!("kod_soak_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create soak temp dir");
    let script_path = dir.join("soak_server.js");
    std::fs::write(
        &script_path,
        r#"
        const http = require('node:http');
        const zlib = require('node:zlib');
        let ticks = 0;
        const timer = setInterval(() => { ticks += 1; }, 10).unref();
        const server = http.createServer((req, res) => {
          const chunks = [];
          req.on('data', (c) => chunks.push(c));
          req.on('end', () => {
            const payload = Buffer.concat(chunks).toString('utf8');
            const out = zlib.gunzipSync(zlib.gzipSync(payload || 'ping')).toString('utf8');
            const body = JSON.stringify({ ok: true, out, ticks });
            res.writeHead(200, {
              'Content-Type': 'application/json',
              'Content-Length': String(Buffer.byteLength(body)),
            });
            res.end(body);
          });
        });
        process.once('SIGTERM', () => {
          clearInterval(timer);
          server.close(() => process.exit(0));
        });
        server.listen(Number(process.env.PORT), '127.0.0.1', () => {
          console.log('SOAK_READY:' + server.address().port);
        });
        "#,
    )
    .expect("write soak script");

    let mut child = Command::new(kod_bin())
        .env("PORT", port.to_string())
        .arg(&script_path)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn soak server");

    let stdout = child.stdout.take().expect("piped stdout");
    let mut reader = BufReader::new(stdout);
    let mut ready_line = String::new();
    reader.read_line(&mut ready_line).expect("read READY line");
    assert!(
        ready_line.starts_with("SOAK_READY:"),
        "unexpected startup output: {}",
        ready_line
    );

    // 250 persistent keep-alive requests on one socket
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect keepalive");
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .expect("set timeout");
    let mut last_ticks = 0u64;
    for i in 0..250 {
        let req = format!(
            "POST /echo HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {}\r\n\r\nmsg-{}",
            4 + i.to_string().len(),
            i
        );
        stream
            .write_all(req.as_bytes())
            .expect("write keepalive req");
        stream.flush().expect("flush");

        let mut head = Vec::new();
        let mut byte = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            stream.read_exact(&mut byte).expect("read header byte");
            head.push(byte[0]);
        }
        let head_str = String::from_utf8_lossy(&head);
        let len: usize = head_str
            .lines()
            .find_map(|l| {
                let (k, v) = l.split_once(':')?;
                k.trim()
                    .eq_ignore_ascii_case("content-length")
                    .then(|| v.trim().parse().ok())
                    .flatten()
            })
            .expect("Content-Length header");
        let mut body = vec![0u8; len];
        stream.read_exact(&mut body).expect("read body");
        let body_str = String::from_utf8_lossy(&body);
        assert!(body_str.contains(&format!("\"out\":\"msg-{}\"", i)));
        if let Some(pos) = body_str.find("\"ticks\":") {
            let num: String = body_str[pos + 8..]
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            last_ticks = num.parse().unwrap_or(0);
        }
    }
    drop(stream);
    assert!(last_ticks >= 1, "expected interval timer to run");

    // Abrupt partial-body disconnects must not destabilize the server
    for _ in 0..10 {
        let mut partial = TcpStream::connect(("127.0.0.1", port)).expect("connect partial");
        let _ = partial
            .write_all(b"POST /echo HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 100\r\n\r\nhi");
    }

    #[cfg(unix)]
    {
        extern "C" {
            fn kill(pid: i32, sig: i32) -> i32;
        }
        // SAFETY: `child` has not been reaped yet so `child.id()` is live.
        unsafe { kill(child.id() as i32, 15) };
    }
    #[cfg(not(unix))]
    {
        let _ = child.kill();
    }

    let status = child.wait().expect("wait soak server");
    let _ = std::fs::remove_dir_all(&dir);
    #[cfg(unix)]
    assert!(
        status.success(),
        "expected graceful exit 0, got {:?}",
        status
    );
}
