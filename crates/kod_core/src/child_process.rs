//! Child process execution (`node:child_process`) for KodKodJS

use std::collections::HashMap;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{mpsc, Notify};

const DEFAULT_MAX_BUFFER_BYTES: usize = 1024 * 1024; // 1 MiB matching Node default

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
    runtime_id: crate::runtime_state::RuntimeId,
    stdin_tx: Option<mpsc::UnboundedSender<StdinMsg>>,
    kill_tx: Option<mpsc::UnboundedSender<String>>,
}

static NEXT_CHILD_ID: AtomicU64 = AtomicU64::new(1);
static CHILD_EVENTS_QUEUE: crate::runtime_state::ScopedEventQueue<ChildEvent> =
    crate::runtime_state::ScopedEventQueue::new();
static CHILD_HANDLES: LazyLock<Mutex<HashMap<u64, ChildControl>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn push_event(runtime_id: crate::runtime_state::RuntimeId, event: ChildEvent) {
    CHILD_EVENTS_QUEUE.push(runtime_id, event);
}

pub fn poll_child_events() -> String {
    CHILD_EVENTS_QUEUE.drain_json(crate::runtime_state::current_runtime_id())
}

pub(crate) fn cleanup_runtime(runtime_id: crate::runtime_state::RuntimeId) {
    CHILD_EVENTS_QUEUE.remove_runtime(runtime_id);
    CHILD_HANDLES
        .lock()
        .unwrap()
        .retain(|_, ctrl| ctrl.runtime_id != runtime_id);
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

#[cfg(unix)]
fn parse_unix_signal(signal: &str) -> i32 {
    let norm = signal.trim().to_ascii_uppercase();
    if let Ok(num) = norm.parse::<i32>() {
        return num;
    }
    match norm.as_str() {
        "" | "SIGTERM" | "TERM" => 15,
        "SIGINT" | "INT" => 2,
        "SIGHUP" | "HUP" => 1,
        "SIGQUIT" | "QUIT" => 3,
        "SIGKILL" | "KILL" => 9,
        _ => 15,
    }
}

fn kill_child_via_handle(child: &mut tokio::process::Child, signal: &str) -> bool {
    #[cfg(unix)]
    {
        let sig = parse_unix_signal(signal);
        if sig == 9 {
            return child.start_kill().is_ok();
        }
        // Check `child.id()` right before signaling; Tokio clears it once reaped,
        // so the child PID is guaranteed live and owned by this handle.
        if let Some(pid) = child.id() {
            extern "C" {
                fn kill(pid: i32, sig: i32) -> i32;
            }
            // SAFETY: `pid` belongs to the un-reaped `child` owned by this task.
            let rc = unsafe { kill(pid as i32, sig) };
            return rc == 0;
        }
        false
    }
    #[cfg(not(unix))]
    {
        let _ = signal;
        child.start_kill().is_ok()
    }
}

async fn read_pipe_bounded<R: tokio::io::AsyncRead + Unpin>(
    mut reader: R,
    max_buffer: usize,
    overflow_flag: Arc<AtomicBool>,
    overflow_notify: Arc<Notify>,
) -> Vec<u8> {
    let mut out = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        match reader.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if max_buffer > 0 && out.len().saturating_add(n) > max_buffer {
                    overflow_flag.store(true, Ordering::SeqCst);
                    overflow_notify.notify_waiters();
                    break;
                }
                out.extend_from_slice(&chunk[..n]);
            }
        }
    }
    out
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
                "error_code": "EINVAL",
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

    let timeout_ms = opts
        .get("timeout")
        .and_then(|v| v.as_u64())
        .filter(|&ms| ms > 0);
    let max_buffer = opts
        .get("maxBuffer")
        .and_then(|v| v.as_u64())
        .map(|n| n as usize)
        .unwrap_or(DEFAULT_MAX_BUFFER_BYTES);
    let kill_signal = opts
        .get("killSignal")
        .and_then(|v| v.as_str())
        .unwrap_or("SIGTERM")
        .to_string();

    crate::http::get_runtime().block_on(async move {
        let mut tokio_cmd = tokio::process::Command::from(command);
        let mut child = match tokio_cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                let code = match e.kind() {
                    std::io::ErrorKind::NotFound => "ENOENT",
                    std::io::ErrorKind::PermissionDenied => "EACCES",
                    _ => "ERR_SPAWN",
                };
                return serde_json::json!({
                    "pid": 0,
                    "status": null,
                    "signal": null,
                    "stdout_hex": "",
                    "stderr_hex": "",
                    "error": e.to_string(),
                    "error_code": code,
                })
                .to_string();
            }
        };

        let pid = child.id().unwrap_or(0);
        let stdin_pipe = child.stdin.take();
        let stdout_pipe = child.stdout.take();
        let stderr_pipe = child.stderr.take();

        let stdin_task = stdin_pipe.map(|mut stdin| {
            let bytes = input_bytes.unwrap_or_default();
            tokio::spawn(async move {
                let _ = stdin.write_all(&bytes).await;
                let _ = stdin.shutdown().await;
            })
        });

        let overflow_flag = Arc::new(AtomicBool::new(false));
        let overflow_notify = Arc::new(Notify::new());

        let stdout_task = stdout_pipe.map(|out| {
            let flag = Arc::clone(&overflow_flag);
            let notify = Arc::clone(&overflow_notify);
            tokio::spawn(read_pipe_bounded(out, max_buffer, flag, notify))
        });

        let stderr_task = stderr_pipe.map(|err| {
            let flag = Arc::clone(&overflow_flag);
            let notify = Arc::clone(&overflow_notify);
            tokio::spawn(read_pipe_bounded(err, max_buffer, flag, notify))
        });

        let mut timed_out = false;
        let mut buffer_exceeded = false;

        let wait_status = if let Some(ms) = timeout_ms {
            let deadline = tokio::time::sleep(Duration::from_millis(ms));
            tokio::pin!(deadline);
            tokio::select! {
                res = child.wait() => Some(res),
                _ = overflow_notify.notified() => {
                    buffer_exceeded = true;
                    let _ = kill_child_via_handle(&mut child, &kill_signal);
                    Some(child.wait().await)
                }
                _ = &mut deadline => {
                    timed_out = true;
                    let _ = kill_child_via_handle(&mut child, &kill_signal);
                    Some(child.wait().await)
                }
            }
        } else {
            tokio::select! {
                res = child.wait() => Some(res),
                _ = overflow_notify.notified() => {
                    buffer_exceeded = true;
                    let _ = kill_child_via_handle(&mut child, &kill_signal);
                    Some(child.wait().await)
                }
            }
        };

        if !buffer_exceeded && overflow_flag.load(Ordering::SeqCst) {
            buffer_exceeded = true;
        }

        if let Some(t) = stdin_task {
            t.abort();
        }
        let stdout_bytes = match stdout_task {
            Some(t) => t.await.unwrap_or_default(),
            None => Vec::new(),
        };
        let stderr_bytes = match stderr_task {
            Some(t) => t.await.unwrap_or_default(),
            None => Vec::new(),
        };

        let stdout_hex = crate::zlib::bytes_to_hex(&stdout_bytes);
        let stderr_hex = crate::zlib::bytes_to_hex(&stderr_bytes);

        match wait_status {
            Some(Ok(exit_status)) => {
                let (mut code, mut signal) = status_code_and_signal(&exit_status);
                let (error, error_code): (Option<String>, Option<&str>) = if timed_out {
                    code = None;
                    if signal.is_none() {
                        signal = Some(kill_signal);
                    }
                    (
                        Some(format!("spawnSync {} ETIMEDOUT", cmd)),
                        Some("ETIMEDOUT"),
                    )
                } else if buffer_exceeded {
                    code = None;
                    (Some(format!("spawnSync {} ENOBUFS", cmd)), Some("ENOBUFS"))
                } else {
                    (None, None)
                };
                serde_json::json!({
                    "pid": pid,
                    "status": code,
                    "signal": signal,
                    "stdout_hex": stdout_hex,
                    "stderr_hex": stderr_hex,
                    "error": error,
                    "error_code": error_code,
                })
                .to_string()
            }
            Some(Err(e)) => serde_json::json!({
                "pid": pid,
                "status": null,
                "signal": null,
                "stdout_hex": stdout_hex,
                "stderr_hex": stderr_hex,
                "error": e.to_string(),
                "error_code": "ERR_SPAWN",
            })
            .to_string(),
            None => serde_json::json!({
                "pid": pid,
                "status": null,
                "signal": null,
                "stdout_hex": stdout_hex,
                "stderr_hex": stderr_hex,
                "error": "spawnSync failed",
                "error_code": "ERR_SPAWN",
            })
            .to_string(),
        }
    })
}

pub fn spawn_async(cmd: &str, args_json: &str, options_json: &str) -> String {
    let id = NEXT_CHILD_ID.fetch_add(1, Ordering::SeqCst);
    let runtime_id = crate::runtime_state::current_runtime_id();
    let args: Vec<String> = serde_json::from_str(args_json).unwrap_or_default();
    let opts: serde_json::Value =
        serde_json::from_str(options_json).unwrap_or(serde_json::Value::Null);

    let mut command = match build_command(cmd, &args, &opts) {
        Ok(c) => c,
        Err(e) => {
            push_event(
                runtime_id,
                ChildEvent::Error {
                    id,
                    error: e.to_string(),
                },
            );
            push_event(
                runtime_id,
                ChildEvent::Close {
                    id,
                    code: None,
                    signal: None,
                },
            );
            return serde_json::json!({ "id": id, "pid": 0 }).to_string();
        }
    };
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let (tx_spawn_info, rx_spawn_info) = std::sync::mpsc::channel::<Result<u32, String>>();

    crate::http::get_runtime().spawn(async move {
        let mut tokio_cmd = tokio::process::Command::from(command);
        let mut child = match tokio_cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                let err_str = e.to_string();
                let _ = tx_spawn_info.send(Err(err_str.clone()));
                push_event(runtime_id, ChildEvent::Error { id, error: err_str });
                push_event(
                    runtime_id,
                    ChildEvent::Close {
                        id,
                        code: None,
                        signal: None,
                    },
                );
                return;
            }
        };

        let pid = child.id().unwrap_or(0);
        let stdin = child.stdin.take();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();

        let (stdin_tx, mut stdin_rx) = mpsc::unbounded_channel::<StdinMsg>();
        let (kill_tx, mut kill_rx) = mpsc::unbounded_channel::<String>();
        CHILD_HANDLES.lock().unwrap().insert(
            id,
            ChildControl {
                runtime_id,
                stdin_tx: Some(stdin_tx),
                kill_tx: Some(kill_tx),
            },
        );
        let _ = tx_spawn_info.send(Ok(pid));

        if let Some(mut stdin_pipe) = stdin {
            tokio::spawn(async move {
                while let Some(msg) = stdin_rx.recv().await {
                    match msg {
                        StdinMsg::Write(bytes) => {
                            if stdin_pipe.write_all(&bytes).await.is_err() {
                                break;
                            }
                            let _ = stdin_pipe.flush().await;
                        }
                        StdinMsg::End => break,
                    }
                }
                let _ = stdin_pipe.shutdown().await;
            });
        }

        let stdout_task = stdout.map(|mut out| {
            tokio::spawn(async move {
                let mut buf = [0u8; 8192];
                loop {
                    match out.read(&mut buf).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            let data_hex = crate::zlib::bytes_to_hex(&buf[..n]);
                            push_event(runtime_id, ChildEvent::Stdout { id, data_hex });
                        }
                    }
                }
                push_event(runtime_id, ChildEvent::StdoutEnd { id });
            })
        });

        let stderr_task = stderr.map(|mut err_pipe| {
            tokio::spawn(async move {
                let mut buf = [0u8; 8192];
                loop {
                    match err_pipe.read(&mut buf).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            let data_hex = crate::zlib::bytes_to_hex(&buf[..n]);
                            push_event(runtime_id, ChildEvent::Stderr { id, data_hex });
                        }
                    }
                }
                push_event(runtime_id, ChildEvent::StderrEnd { id });
            })
        });

        let status = loop {
            tokio::select! {
                res = child.wait() => {
                    match res {
                        Ok(st) => break Some(st),
                        Err(e) => {
                            push_event(
                                runtime_id,
                                ChildEvent::Error {
                                    id,
                                    error: e.to_string(),
                                },
                            );
                            break None;
                        }
                    }
                }
                Some(sig) = kill_rx.recv() => {
                    let _ = kill_child_via_handle(&mut child, &sig);
                }
            }
        };

        if let Some(t) = stdout_task {
            let _ = t.await;
        }
        if let Some(t) = stderr_task {
            let _ = t.await;
        }

        CHILD_HANDLES.lock().unwrap().remove(&id);

        let (code, signal) = match status {
            Some(ref st) => status_code_and_signal(st),
            None => (None, None),
        };
        push_event(
            runtime_id,
            ChildEvent::Exit {
                id,
                code,
                signal: signal.clone(),
            },
        );
        push_event(runtime_id, ChildEvent::Close { id, code, signal });
    });

    match rx_spawn_info.recv() {
        Ok(Ok(pid)) => serde_json::json!({ "id": id, "pid": pid }).to_string(),
        Ok(Err(_)) | Err(_) => serde_json::json!({ "id": id, "pid": null }).to_string(),
    }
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
    let handles = CHILD_HANDLES.lock().unwrap();
    if let Some(ctrl) = handles.get(&id) {
        if let Some(ref tx) = ctrl.kill_tx {
            return tx.send(signal.to_string()).is_ok();
        }
    }
    false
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

    #[cfg(unix)]
    #[test]
    fn spawn_sync_concurrent_io_timeout_and_max_buffer() {
        let payload = vec![b'z'; 160 * 1024];
        let hex = crate::zlib::bytes_to_hex(&payload);
        let res_str = spawn_sync(
            "cat",
            "[]",
            &serde_json::json!({ "input_hex": hex, "maxBuffer": 1024 * 1024 }).to_string(),
        );
        let parsed: serde_json::Value = serde_json::from_str(&res_str).unwrap();
        assert_eq!(parsed["status"], 0);
        assert_eq!(parsed["stdout_hex"].as_str().unwrap().len(), hex.len());

        let timed_str = spawn_sync(
            "sleep",
            r#"["2"]"#,
            &serde_json::json!({ "timeout": 40 }).to_string(),
        );
        let timed: serde_json::Value = serde_json::from_str(&timed_str).unwrap();
        assert_eq!(timed["error_code"], "ETIMEDOUT");

        let maxbuf_str = spawn_sync(
            "sh",
            r#"["-c", "yes a | head -c 4096"]"#,
            &serde_json::json!({ "maxBuffer": 256 }).to_string(),
        );
        let maxbuf: serde_json::Value = serde_json::from_str(&maxbuf_str).unwrap();
        assert_eq!(maxbuf["error_code"], "ENOBUFS");
    }
}
