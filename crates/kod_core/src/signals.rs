//! OS signal subscriptions (`process.on('SIGINT'/'SIGTERM'/...)`) and `process.kill`.

use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex};

use crate::runtime_state::{self, RuntimeId, ScopedEventQueue};

#[derive(serde::Serialize, Clone, Debug)]
pub struct SignalEvent {
    pub name: String,
    pub code: i32,
}

static SUBSCRIBERS: LazyLock<Mutex<HashMap<&'static str, HashSet<RuntimeId>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static INSTALLED_WATCHERS: LazyLock<Mutex<HashSet<&'static str>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));
static PENDING_SIGNALS: ScopedEventQueue<SignalEvent> = ScopedEventQueue::new();

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly"
))]
const SIGUSR1_NUM: i32 = 30;
#[cfg(not(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly"
)))]
const SIGUSR1_NUM: i32 = 10;

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly"
))]
const SIGUSR2_NUM: i32 = 31;
#[cfg(not(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly"
)))]
const SIGUSR2_NUM: i32 = 12;

/// Resolve a catchable POSIX/Node signal name into `(canonical_name, signal_number)`.
pub fn resolve_catchable_signal(name: &str) -> Option<(&'static str, i32)> {
    match name {
        "SIGHUP" => Some(("SIGHUP", 1)),
        "SIGINT" => Some(("SIGINT", 2)),
        "SIGQUIT" => Some(("SIGQUIT", 3)),
        "SIGTERM" => Some(("SIGTERM", 15)),
        "SIGUSR1" => Some(("SIGUSR1", SIGUSR1_NUM)),
        "SIGUSR2" => Some(("SIGUSR2", SIGUSR2_NUM)),
        _ => None,
    }
}

/// Resolve any signal name or number accepted by `process.kill(pid, signal)`.
pub fn resolve_kill_signal(raw: &str) -> Option<i32> {
    if raw == "0" {
        return Some(0);
    }
    if let Ok(num) = raw.parse::<i32>() {
        return (0..=64).contains(&num).then_some(num);
    }
    match raw {
        "SIGHUP" => Some(1),
        "SIGINT" => Some(2),
        "SIGQUIT" => Some(3),
        "SIGILL" => Some(4),
        "SIGTRAP" => Some(5),
        "SIGABRT" => Some(6),
        "SIGKILL" => Some(9),
        "SIGUSR1" => Some(SIGUSR1_NUM),
        "SIGUSR2" => Some(SIGUSR2_NUM),
        "SIGPIPE" => Some(13),
        "SIGALRM" => Some(14),
        "SIGTERM" => Some(15),
        _ => None,
    }
}

/// Subscribe the current JS runtime to OS signal `signal_name`.
pub fn subscribe(signal_name: &str) -> bool {
    let Some((canonical, sig_num)) = resolve_catchable_signal(signal_name) else {
        return false;
    };
    let runtime_id = runtime_state::current_runtime_id();
    {
        let mut subs = SUBSCRIBERS.lock().unwrap();
        subs.entry(canonical).or_default().insert(runtime_id);
    }
    ensure_watcher(canonical, sig_num);
    true
}

/// Unsubscribe the current JS runtime from OS signal `signal_name`.
pub fn unsubscribe(signal_name: &str) {
    let Some((canonical, _)) = resolve_catchable_signal(signal_name) else {
        return;
    };
    let runtime_id = runtime_state::current_runtime_id();
    let mut subs = SUBSCRIBERS.lock().unwrap();
    if let Some(set) = subs.get_mut(canonical) {
        set.remove(&runtime_id);
        if set.is_empty() {
            subs.remove(canonical);
        }
    }
}

/// Poll pending signal events for the current JS runtime as a JSON array string.
pub fn poll_signals() -> String {
    PENDING_SIGNALS.drain_json(runtime_state::current_runtime_id())
}

/// Clean up all signal subscriptions and queued events for `runtime_id`.
pub(crate) fn cleanup_runtime(runtime_id: RuntimeId) {
    {
        let mut subs = SUBSCRIBERS.lock().unwrap();
        subs.retain(|_, set| {
            set.remove(&runtime_id);
            !set.is_empty()
        });
    }
    PENDING_SIGNALS.remove_runtime(runtime_id);
}

fn dispatch_or_restore(canonical: &'static str, sig_num: i32) {
    let targets: Vec<RuntimeId> = {
        let subs = SUBSCRIBERS.lock().unwrap();
        subs.get(canonical)
            .map(|set| set.iter().copied().collect())
            .unwrap_or_default()
    };

    if targets.is_empty() {
        restore_default_and_reraise(sig_num);
        return;
    }

    for runtime_id in targets {
        PENDING_SIGNALS.push(
            runtime_id,
            SignalEvent {
                name: canonical.to_string(),
                code: sig_num,
            },
        );
    }
}

fn ensure_watcher(canonical: &'static str, sig_num: i32) {
    let mut installed = INSTALLED_WATCHERS.lock().unwrap();
    if installed.contains(canonical) {
        return;
    }

    let rt = crate::http::get_runtime();
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let kind = match canonical {
            "SIGHUP" => SignalKind::hangup(),
            "SIGINT" => SignalKind::interrupt(),
            "SIGQUIT" => SignalKind::quit(),
            "SIGTERM" => SignalKind::terminate(),
            "SIGUSR1" => SignalKind::user_defined1(),
            "SIGUSR2" => SignalKind::user_defined2(),
            _ => return,
        };
        // Register the OS handler synchronously inside `subscribe()` before returning to JS
        // so an immediate `process.kill(process.pid, ...)` cannot beat watcher startup.
        let _guard = rt.enter();
        match signal(kind) {
            Ok(mut stream) => {
                installed.insert(canonical);
                drop(installed);
                rt.spawn(async move {
                    while stream.recv().await.is_some() {
                        dispatch_or_restore(canonical, sig_num);
                    }
                });
            }
            Err(e) => {
                tracing::warn!("Failed to install handler for {}: {}", canonical, e);
            }
        }
    }

    #[cfg(not(unix))]
    {
        let _ = sig_num;
        if canonical == "SIGINT" {
            installed.insert(canonical);
            drop(installed);
            rt.spawn(async move {
                loop {
                    if tokio::signal::ctrl_c().await.is_err() {
                        break;
                    }
                    dispatch_or_restore("SIGINT", 2);
                }
            });
        }
    }
}

fn restore_default_and_reraise(sig_num: i32) {
    #[cfg(unix)]
    {
        extern "C" {
            fn signal(sig: i32, handler: usize) -> usize;
            fn raise(sig: i32) -> i32;
        }
        // SAFETY: `0` is POSIX `SIG_DFL`, restoring default OS disposition for `sig_num`
        // when zero JS listeners remain before re-raising the signal synchronously.
        unsafe {
            signal(sig_num, 0);
            raise(sig_num);
        }
    }
    #[cfg(not(unix))]
    {
        if sig_num == 2 {
            std::process::exit(130);
        }
    }
}

/// Send a signal to `pid` (or check process existence when signal is `0`), matching `process.kill`.
pub fn kill_process(pid: i32, signal_str: &str) -> Result<(), (&'static str, String)> {
    let Some(sig_num) = resolve_kill_signal(signal_str) else {
        return Err((
            "ERR_UNKNOWN_SIGNAL",
            format!("Unknown signal: {}", signal_str),
        ));
    };

    #[cfg(unix)]
    {
        extern "C" {
            fn kill(pid: i32, sig: i32) -> i32;
        }
        // SAFETY: Standard POSIX `kill(2)` call passing caller-supplied `pid` and validated `sig_num`.
        let rc = unsafe { kill(pid, sig_num) };
        if rc == 0 {
            return Ok(());
        }
        let err = std::io::Error::last_os_error();
        let code = match err.raw_os_error() {
            Some(1) => "EPERM",
            Some(3) => "ESRCH",
            Some(22) => "EINVAL",
            _ if err.kind() == std::io::ErrorKind::PermissionDenied => "EPERM",
            _ => "ESRCH",
        };
        Err((code, format!("kill {}", code)))
    }

    #[cfg(windows)]
    {
        let _ = (pid, sig_num);
        Err((
            "ENOSYS",
            "process.kill is not implemented on Windows".to_string(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_known_signals_and_rejects_unknown() {
        assert_eq!(resolve_catchable_signal("SIGINT"), Some(("SIGINT", 2)));
        assert_eq!(resolve_catchable_signal("SIGTERM"), Some(("SIGTERM", 15)));
        assert_eq!(resolve_catchable_signal("SIGKILL"), None);
        assert_eq!(resolve_kill_signal("SIGKILL"), Some(9));
        assert_eq!(resolve_kill_signal("0"), Some(0));
        assert_eq!(resolve_kill_signal("SIGBOGUS"), None);
    }

    #[test]
    fn queued_signal_events_are_isolated_per_runtime_and_cleaned_up() {
        let rt_a = runtime_state::alloc_runtime_id();
        let rt_b = runtime_state::alloc_runtime_id();

        {
            let mut subs = SUBSCRIBERS.lock().unwrap();
            subs.entry("SIGTERM").or_default().insert(rt_a);
            subs.entry("SIGTERM").or_default().insert(rt_b);
        }

        dispatch_or_restore("SIGTERM", 15);
        assert!(!PENDING_SIGNALS.is_empty(rt_a));
        assert!(!PENDING_SIGNALS.is_empty(rt_b));

        cleanup_runtime(rt_a);
        assert!(PENDING_SIGNALS.is_empty(rt_a));
        assert!(!PENDING_SIGNALS.is_empty(rt_b));

        let drained_b = PENDING_SIGNALS.drain_vec(rt_b);
        assert_eq!(drained_b.len(), 1);
        assert_eq!(drained_b[0].name, "SIGTERM");
        assert_eq!(drained_b[0].code, 15);

        cleanup_runtime(rt_b);
    }

    #[test]
    fn kill_process_errors_for_unknown_signal_and_nonexistent_pid() {
        let err_sig = kill_process(std::process::id() as i32, "SIGBOGUS").unwrap_err();
        assert_eq!(err_sig.0, "ERR_UNKNOWN_SIGNAL");

        let ok_zero = kill_process(std::process::id() as i32, "0");
        assert!(ok_zero.is_ok());

        #[cfg(unix)]
        {
            let err_pid = kill_process(999_999_999, "0").unwrap_err();
            assert_eq!(err_pid.0, "ESRCH");
        }
    }
}
