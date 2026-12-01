use std::path::Path;
use std::process::Command;

fn kod_bin() -> &'static str {
    env!("CARGO_BIN_EXE_kod")
}

fn write_temp_script(name: &str, contents: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join("kod_cli_exit_code_tests");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(format!("{}_{}.js", std::process::id(), name));
    std::fs::write(&path, contents).expect("write temp script");
    path
}

#[test]
fn cli_exit_codes_match_node_for_errors_and_success() {
    // 1. Clean exit -> 0
    let ok_script = write_temp_script("ok", "console.log('ok');");
    let kod_ok = Command::new(kod_bin())
        .arg(&ok_script)
        .output()
        .expect("run kod");
    assert_eq!(kod_ok.status.code(), Some(0));

    // 2. Sync throw -> non-zero (1)
    let sync_throw = write_temp_script("sync_throw", "throw new Error('sync_fail');");
    let kod_sync = Command::new(kod_bin())
        .arg(&sync_throw)
        .output()
        .expect("run kod");
    assert_ne!(kod_sync.status.code(), Some(0));

    // 3. Throw inside timer -> non-zero (1)
    let timer_throw = write_temp_script(
        "timer_throw",
        "setTimeout(() => { throw new Error('timer_fail'); }, 1);",
    );
    let kod_timer = Command::new(kod_bin())
        .arg(&timer_throw)
        .output()
        .expect("run kod");
    assert_ne!(kod_timer.status.code(), Some(0));

    // 4. Unhandled promise rejection -> non-zero (1)
    let rejection = write_temp_script("rejection", "Promise.reject(new Error('unhandled_fail'));");
    let kod_rej = Command::new(kod_bin())
        .arg(&rejection)
        .output()
        .expect("run kod");
    assert_ne!(kod_rej.status.code(), Some(0));

    // 5. Missing script file -> non-zero
    let kod_missing = Command::new(kod_bin())
        .arg("/tmp/definitely_nonexistent_kod_script_12345.js")
        .output()
        .expect("run kod");
    assert_ne!(kod_missing.status.code(), Some(0));

    // Compare against node if available in PATH
    if let Ok(node_ok) = Command::new("node").arg(&ok_script).output() {
        assert_eq!(kod_ok.status.code(), node_ok.status.code());
        let node_sync = Command::new("node").arg(&sync_throw).output().unwrap();
        assert_eq!(kod_sync.status.code(), node_sync.status.code());
        let node_timer = Command::new("node").arg(&timer_throw).output().unwrap();
        assert_eq!(kod_timer.status.code(), node_timer.status.code());
        let node_rej = Command::new("node").arg(&rejection).output().unwrap();
        assert_eq!(kod_rej.status.code(), node_rej.status.code());
        let node_missing = Command::new("node")
            .arg("/tmp/definitely_nonexistent_kod_script_12345.js")
            .output()
            .unwrap();
        assert_eq!(kod_missing.status.code(), node_missing.status.code());
    }

    let _ = std::fs::remove_file(&ok_script);
    let _ = std::fs::remove_file(&sync_throw);
    let _ = std::fs::remove_file(&timer_throw);
    let _ = std::fs::remove_file(&rejection);
}

#[test]
fn cli_missing_env_file_fails_explicitly() {
    let script = write_temp_script("env_missing", "console.log('hi');");
    let out = Command::new(kod_bin())
        .arg("--env-file")
        .arg("/tmp/missing_kod_env_file_999.env")
        .arg(&script)
        .output()
        .expect("run kod");
    let _ = std::fs::remove_file(&script);
    assert!(!out.status.success(), "missing --env-file must fail");
}

#[test]
fn cli_invalid_workers_flag_fails_clap_validation() {
    let out = Command::new(kod_bin())
        .arg("--workers")
        .arg("abc")
        .arg("--eval")
        .arg("1")
        .output()
        .expect("run kod");
    assert!(!out.status.success(), "invalid --workers abc must fail");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("workers") || stderr.contains("invalid"),
        "unexpected stderr: {}",
        stderr
    );
}

#[test]
fn cli_workers_propagates_child_non_zero_exit() {
    let fail_script = write_temp_script("worker_fail", "throw new Error('worker_boom');");
    let out = Command::new(kod_bin())
        .arg("--workers")
        .arg("2")
        .arg(&fail_script)
        .output()
        .expect("run kod");
    let _ = std::fs::remove_file(&fail_script);
    assert!(
        !out.status.success(),
        "master should exit non-zero when worker scripts fail"
    );
}

#[test]
fn cli_tune_flag_validates_and_controls_tuner() {
    let invalid = Command::new(kod_bin())
        .arg("--tune")
        .arg("bogus")
        .arg("--eval")
        .arg("1")
        .output()
        .expect("run kod");
    assert!(!invalid.status.success(), "--tune bogus must fail");

    let script = write_temp_script(
        "tune_off",
        "const m = process.tuner.getMetrics(); if (m.event_loop_ticks !== 0) throw new Error('expected 0 ticks when tune=off, got ' + m.event_loop_ticks);",
    );
    let out = Command::new(kod_bin())
        .arg("--tune")
        .arg("off")
        .arg(&script)
        .output()
        .expect("run kod");
    let _ = std::fs::remove_file(&script);
    assert!(
        out.status.success(),
        "--tune off should disable event loop tuner ticks, stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[cfg(unix)]
#[test]
fn cli_rejects_non_utf8_script_path_explicitly() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let bad_path = Path::new(OsStr::from_bytes(b"/tmp/bad_\xff_script.mjs"));

    let out = Command::new(kod_bin())
        .arg(bad_path)
        .output()
        .expect("run kod");
    assert!(
        !out.status.success(),
        "non-UTF-8 path should return explicit error instead of rewriting to script.js"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("UTF-8") || stderr.contains("utf-8"),
        "expected UTF-8 error, got: {}",
        stderr
    );
}
