//! Child process execution (`node:child_process`) for KodKodJS

use std::collections::HashMap;
use std::io::{Read, Write};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, LazyLock, Mutex};
use std::time::Duration;

#[derive(serde::Serialize, Clone, Debug)]
#[serde(tag = "type")]
pub enum ChildEvent {
    #[serde(rename = "stdout")]
    Stdout { id: u64, data_hex: String },
    #[serde(rename = "stdout_end")]
    StdoutEnd { id: u64 },
    #[serde(rename = "stderr")]
    Stderr { id: u64, data_hex: String },
    #[serde(rename = "stderr_end")]
    StderrEnd { id: u64 },
    #[serde(rename = "error")]
    Error { id: u64, error: String },
    #[serde(rename = "exit")]
    Exit {
        id: u64,
        code: Option<i32>,
        signal: Option<String>,
    },
    #[serde(rename = "close")]
    Close {
        id: u64,
        code: Option<i32>,
        signal: Option<String>,
    },
}

enum StdinMsg {
    Write(Vec<u8>),
    End,
}

struct ChildControl {
    pid: u32,
    stdin_tx: Option<mpsc::Sender<StdinMsg>>,
}

static NEXT_CHILD_ID: AtomicU64 = AtomicU64::new(1);
static CHILD_EVENTS_QUEUE: LazyLock<Mutex<Vec<ChildEvent>>> =
    LazyLock::new(|| Mutex::new(Vec::new()));
static CHILD_HANDLES: LazyLock<Mutex<HashMap<u64, ChildControl>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn push_event(event: ChildEvent) {
    CHILD_EVENTS_QUEUE.lock().unwrap().push(event);
}

pub fn poll_child_events() -> String {
    let mut q = CHILD_EVENTS_QUEUE.lock().unwrap();
    if q.is_empty() {
        "[]".to_string()
    } else {
        let drained: Vec<ChildEvent> = q.drain(..).collect();
        serde_json::to_string(&drained).unwrap_or_else(|_| "[]".to_string())
    }
}

fn is_windows_batch_target(cmd: &str, opts: &serde_json::Value) -> bool {
    let lower = cmd.to_ascii_lowercase();
    if lower.ends_with(".cmd") || lower.ends_with(".bat") {
        return true;
    }
    if cmd.contains('/') || cmd.contains('\\') || lower.ends_with(".exe") {
        return false;
    }
    let path_var = opts
        .get("env")
        .and_then(|v| v.as_object())
        .and_then(|env| env.get("PATH").or_else(|| env.get("Path")))
        .and_then(|v| v.as_str())
        .map(std::ffi::OsString::from)
        .or_else(|| std::env::var_os("PATH"));
    if let Some(paths) = path_var {
        for dir in std::env::split_paths(&paths) {
            if dir.join(format!("{}.exe", cmd)).is_file() {
                return false;
            }
            if dir.join(format!("{}.cmd", cmd)).is_file()
                || dir.join(format!("{}.bat", cmd)).is_file()
            {
                return true;
            }
        }
    }
    false
}

fn build_command(
    cmd: &str,
    args: &[String],
    opts: &serde_json::Value,
) -> Result<Command, std::io::Error> {
    build_command_for_platform(cmd, args, opts, cfg!(windows))
}

fn build_command_for_platform(
    cmd: &str,
    args: &[String],
    opts: &serde_json::Value,
    is_windows: bool,
) -> Result<Command, std::io::Error> {
    let use_shell = match opts.get("shell") {
        Some(serde_json::Value::Bool(b)) => *b,
        Some(serde_json::Value::String(s)) => !s.is_empty(),
        _ => false,
    };

    // CVE-2024-27980: On Windows, refuse executing .cmd/.bat targets when shell: false.
    if !use_shell && is_windows && is_windows_batch_target(cmd, opts) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("EINVAL: spawn {} EINVAL", cmd),
        ));
    }

    let mut command = if use_shell {
        let shell_bin = opts
            .get("shell")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(if is_windows { "cmd" } else { "sh" });
        let full_cmd = if args.is_empty() {
            cmd.to_string()
        } else {
            format!("{} {}", cmd, args.join(" "))
        };
        let mut c = Command::new(shell_bin);
        if is_windows {
            c.arg("/C").arg(full_cmd);
        } else {
            c.arg("-c").arg(full_cmd);
        }
        c
    } else {
        let mut c = Command::new(cmd);
        c.args(args);
        c
    };

    if let Some(cwd) = opts.get("cwd").and_then(|v| v.as_str()) {
        if !cwd.is_empty() {
            command.current_dir(cwd);
        }
    }

    if let Some(env_map) = opts.get("env").and_then(|v| v.as_object()) {
        command.env_clear();
        for (k, v) in env_map {
            if let Some(val_str) = v.as_str() {
                command.env(k, val_str);
            }
        }
    }

    Ok(command)
}

fn status_code_and_signal(status: &ExitStatus) -> (Option<i32>, Option<String>) {
    let code = status.code();
    #[cfg(unix)]
    let signal = {
        use std::os::unix::process::ExitStatusExt;
        status.signal().map(|sig| match sig {
            1 => "SIGHUP".to_string(),
            2 => "SIGINT".to_string(),
            3 => "SIGQUIT".to_string(),
            9 => "SIGKILL".to_string(),
            15 => "SIGTERM".to_string(),
            other => format!("SIG{}", other),
        })
    };
    #[cfg(not(unix))]
    let signal: Option<String> = None;
    (code, signal)
}

pub fn spawn_sync(cmd: &str, args_json: &str, options_json: &str) -> String {
    let args: Vec<String> = serde_json::from_str(args_json).unwrap_or_default();
    let opts: serde_json::Value =
        serde_json::from_str(options_json).unwrap_or(serde_json::Value::Null);

    let mut command = match build_command(cmd, &args, &opts) {
        Ok(c) => c,
        Err(e) => {
            return serde_json::json!({
                "pid": 0,
                "status": null,
                "signal": null,
                "stdout_hex": "",
                "stderr_hex": "",
                "error": e.to_string(),
            })
            .to_string();
        }
    };
    command.stdout(Stdio::piped()).stderr(Stdio::piped());

    let input_bytes = opts
        .get("input_hex")
        .and_then(|v| v.as_str())
        .and_then(crate::zlib::hex_to_bytes);

    if input_bytes.is_some() {
        command.stdin(Stdio::piped());
    } else {
        command.stdin(Stdio::null());
    }

    let mut child = match command.spawn() {
        Ok(c) => c,
        Err(e) => {
            return serde_json::json!({
                "pid": 0,
                "status": null,
                "signal": null,
                "stdout_hex": "",
                "stderr_hex": "",
                "error": e.to_string(),
            })
            .to_string();
        }
    };

    let pid = child.id();

    if let Some(bytes) = input_bytes {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(&bytes);
        }
    }

    match child.wait_with_output() {
        Ok(output) => {
            let (status, signal) = status_code_and_signal(&output.status);
            let stdout_hex = crate::zlib::bytes_to_hex(&output.stdout);
            let stderr_hex = crate::zlib::bytes_to_hex(&output.stderr);
            serde_json::json!({
                "pid": pid,
                "status": status,
                "signal": signal,
                "stdout_hex": stdout_hex,
                "stderr_hex": stderr_hex,
                "error": null,
            })
            .to_string()
        }
        Err(e) => serde_json::json!({
            "pid": pid,
            "status": null,
            "signal": null,
            "stdout_hex": "",
            "stderr_hex": "",
            "error": e.to_string(),
        })
        .to_string(),
    }
}

pub fn spawn_async(cmd: &str, args_json: &str, options_json: &str) -> String {
    let id = NEXT_CHILD_ID.fetch_add(1, Ordering::SeqCst);
    let args: Vec<String> = serde_json::from_str(args_json).unwrap_or_default();
    let opts: serde_json::Value =
        serde_json::from_str(options_json).unwrap_or(serde_json::Value::Null);

    let mut command = match build_command(cmd, &args, &opts) {
        Ok(c) => c,
        Err(e) => {
            push_event(ChildEvent::Error {
                id,
                error: e.to_string(),
            });
            push_event(ChildEvent::Close {
                id,
                code: None,
                signal: None,
            });
            return serde_json::json!({ "id": id, "pid": 0 }).to_string();
        }
    };
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = match command.spawn() {
        Ok(c) => c,
        Err(e) => {
            push_event(ChildEvent::Error {
                id,
                error: e.to_string(),
            });
            push_event(ChildEvent::Close {
                id,
                code: None,
                signal: None,
            });
            return serde_json::json!({ "id": id, "pid": null }).to_string();
        }
    };

    let pid = child.id();
    let stdin = child.stdin.take();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let (stdin_tx, stdin_rx) = mpsc::channel::<StdinMsg>();
    CHILD_HANDLES.lock().unwrap().insert(
        id,
        ChildControl {
            pid,
            stdin_tx: Some(stdin_tx),
        },
    );

    if let Some(mut stdin_pipe) = stdin {
        std::thread::spawn(move || {
            while let Ok(msg) = stdin_rx.recv() {
                match msg {
                    StdinMsg::Write(bytes) => {
                        if stdin_pipe.write_all(&bytes).is_err() {
                            break;
                        }
                        let _ = stdin_pipe.flush();
                    }
                    StdinMsg::End => break,
                }
            }
            drop(stdin_pipe);
        });
    }

    let stdout_handle = stdout.map(|mut out| {
        std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            loop {
                match out.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        let data_hex = crate::zlib::bytes_to_hex(&buf[..n]);
                        push_event(ChildEvent::Stdout { id, data_hex });
                    }
                    Err(_) => break,
                }
            }
            push_event(ChildEvent::StdoutEnd { id });
        })
    });

    let stderr_handle = stderr.map(|mut err_pipe| {
        std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            loop {
                match err_pipe.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        let data_hex = crate::zlib::bytes_to_hex(&buf[..n]);
                        push_event(ChildEvent::Stderr { id, data_hex });
                    }
                    Err(_) => break,
                }
            }
            push_event(ChildEvent::StderrEnd { id });
        })
    });

    std::thread::spawn(move || {
        let status = loop {
            match child.try_wait() {
                Ok(Some(st)) => break Some(st),
                Ok(None) => std::thread::sleep(Duration::from_millis(5)),
                Err(e) => {
                    push_event(ChildEvent::Error {
                        id,
                        error: e.to_string(),
                    });
                    break None;
                }
            }
        };

        if let Some(h) = stdout_handle {
            let _ = h.join();
        }
        if let Some(h) = stderr_handle {
            let _ = h.join();
        }

        CHILD_HANDLES.lock().unwrap().remove(&id);

        let (code, signal) = match status {
            Some(ref st) => status_code_and_signal(st),
            None => (None, None),
        };
        push_event(ChildEvent::Exit {
            id,
            code,
            signal: signal.clone(),
        });
        push_event(ChildEvent::Close { id, code, signal });
    });

    serde_json::json!({ "id": id, "pid": pid }).to_string()
}

pub fn child_write_stdin(id: u64, data_hex: &str) -> bool {
    let handles = CHILD_HANDLES.lock().unwrap();
    if let Some(ctrl) = handles.get(&id) {
        if let Some(ref tx) = ctrl.stdin_tx {
            if let Some(bytes) = crate::zlib::hex_to_bytes(data_hex) {
                return tx.send(StdinMsg::Write(bytes)).is_ok();
            }
        }
    }
    false
}

pub fn child_end_stdin(id: u64) -> bool {
    let mut handles = CHILD_HANDLES.lock().unwrap();
    if let Some(ctrl) = handles.get_mut(&id) {
        if let Some(tx) = ctrl.stdin_tx.take() {
            return tx.send(StdinMsg::End).is_ok();
        }
    }
    false
}

pub fn child_kill(id: u64, signal: &str) -> bool {
    let pid = {
        let handles = CHILD_HANDLES.lock().unwrap();
        handles.get(&id).map(|c| c.pid)
    };
    let Some(pid) = pid else {
        return false;
    };

    #[cfg(unix)]
    {
        let sig_arg = if signal.is_empty() {
            "-TERM".to_string()
        } else if let Some(stripped) = signal.strip_prefix("SIG") {
            format!("-{}", stripped)
        } else {
            format!("-{}", signal)
        };
        Command::new("kill")
            .arg(sig_arg)
            .arg(pid.to_string())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        let _ = signal;
        Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/F"])
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_rejects_cmd_and_bat_when_shell_false() {
        let opts = serde_json::json!({ "shell": false });
        for target in ["build.cmd", "RUN.BAT", "C:\\tools\\script.cmd"] {
            let err = build_command_for_platform(target, &["--arg".to_string()], &opts, true)
                .unwrap_err();
            assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
            assert!(err.to_string().contains("EINVAL"));
        }

        // PATH lookup resolving to a .cmd file must also be rejected when shell: false
        let tmp = std::env::temp_dir().join(format!("kod_cp_cmd_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        std::fs::write(tmp.join("mytool.cmd"), "@echo off\n").unwrap();
        let path_opts = serde_json::json!({
            "shell": false,
            "env": { "PATH": tmp.to_string_lossy() }
        });
        let err = build_command_for_platform("mytool", &[], &path_opts, true).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
        let _ = std::fs::remove_dir_all(&tmp);

        // Allowed when shell: true
        let shell_opts = serde_json::json!({ "shell": true });
        assert!(build_command_for_platform("build.cmd", &[], &shell_opts, true).is_ok());
    }
}
