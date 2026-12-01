use std::path::{Path, PathBuf};
use std::process::Command;

fn kod_bin() -> &'static str {
    env!("CARGO_BIN_EXE_kod")
}

fn node_bin() -> String {
    std::env::var("NODE_BIN").unwrap_or_else(|_| "node".to_string())
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .to_path_buf()
}

fn collect_compat_tests(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            collect_compat_tests(&path, out);
        } else if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            if matches!(ext, "js" | "mjs" | "cjs") {
                out.push(path);
            }
        }
    }
}

fn normalize_newlines(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace("\r\n", "\n")
}

#[test]
fn differential_compat_suite_matches_node() {
    let compat_root = repo_root().join("tests").join("compat");
    let mut test_files = Vec::new();
    collect_compat_tests(&compat_root, &mut test_files);
    assert!(
        !test_files.is_empty(),
        "expected differential test files under {}",
        compat_root.display()
    );

    let node = node_bin();
    let node_check = Command::new(&node)
        .arg("--version")
        .output()
        .unwrap_or_else(|e| {
            panic!(
                "Node.js executable '{}' is required for differential compat tests: {}",
                node, e
            )
        });
    assert!(
        node_check.status.success(),
        "Node.js executable '{}' failed --version",
        node
    );

    let mut failures = Vec::new();
    for file in &test_files {
        let rel = file.strip_prefix(&compat_root).unwrap_or(file);
        let node_out = Command::new(&node)
            .arg(file)
            .output()
            .unwrap_or_else(|e| panic!("failed to run node on {}: {}", rel.display(), e));
        let kod_out = Command::new(kod_bin())
            .arg(file)
            .output()
            .unwrap_or_else(|e| panic!("failed to run kod on {}: {}", rel.display(), e));

        let node_code = node_out.status.code();
        let kod_code = kod_out.status.code();
        let node_stdout = normalize_newlines(&node_out.stdout);
        let kod_stdout = normalize_newlines(&kod_out.stdout);
        let node_stderr = normalize_newlines(&node_out.stderr);
        let kod_stderr = normalize_newlines(&kod_out.stderr);

        if node_code != kod_code {
            failures.push(format!(
                "[{}] exit code mismatch: node={:?}, kod={:?}\nnode stderr:\n{}\nkod stderr:\n{}",
                rel.display(),
                node_code,
                kod_code,
                node_stderr,
                kod_stderr
            ));
            continue;
        }

        if node_stdout != kod_stdout {
            failures.push(format!(
                "[{}] stdout mismatch:\n--- node ---\n{}\n--- kod ---\n{}",
                rel.display(),
                node_stdout,
                kod_stdout
            ));
            continue;
        }

        // For passing scripts (exit 0), stderr must also match identically.
        // For failing scripts (exit != 0), both must emit non-empty diagnostic stderr.
        if node_code == Some(0) {
            if node_stderr != kod_stderr {
                failures.push(format!(
                    "[{}] stderr mismatch:\n--- node ---\n{}\n--- kod ---\n{}",
                    rel.display(),
                    node_stderr,
                    kod_stderr
                ));
            }
        } else if kod_stderr.trim().is_empty() && !node_stderr.trim().is_empty() {
            failures.push(format!(
                "[{}] expected non-empty stderr on failure, got empty stderr",
                rel.display()
            ));
        }
    }

    assert!(
        failures.is_empty(),
        "Differential compat failures ({} / {}):\n\n{}",
        failures.len(),
        test_files.len(),
        failures.join("\n\n")
    );
}
