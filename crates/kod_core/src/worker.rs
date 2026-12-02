//! OS-thread isolated SpiderMonkey workers (`node:worker_threads`) for KodKodJS.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

#[derive(serde::Serialize, Clone, Debug)]
#[serde(tag = "type")]
pub enum WorkerEvent {
    #[serde(rename = "message")]
    Message { id: u64, data_json: String },
    #[serde(rename = "error")]
    Error { id: u64, error: String },
    #[serde(rename = "exit")]
    Exit { id: u64, code: i32 },
}

struct WorkerHandle {
    inbox: Arc<Mutex<VecDeque<String>>>,
    terminated: Arc<AtomicBool>,
    cx_ptr: Option<usize>,
}

struct WorkerThreadContext {
    is_main_thread: bool,
    thread_id: u64,
    parent_id: u64,
    worker_data_json: Option<String>,
    inbox: Option<Arc<Mutex<VecDeque<String>>>>,
    terminated: Option<Arc<AtomicBool>>,
}

impl WorkerThreadContext {
    fn main() -> Self {
        Self {
            is_main_thread: true,
            thread_id: 0,
            parent_id: 0,
            worker_data_json: None,
            inbox: None,
            terminated: None,
        }
    }
}

thread_local! {
    static WORKER_CONTEXT: RefCell<WorkerThreadContext> = RefCell::new(WorkerThreadContext::main());
}

static NEXT_WORKER_ID: AtomicU64 = AtomicU64::new(1);
static WORKER_HANDLES: LazyLock<Mutex<HashMap<u64, WorkerHandle>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static PARENT_EVENT_QUEUES: LazyLock<Mutex<HashMap<u64, Vec<WorkerEvent>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn push_parent_event(parent_id: u64, ev: WorkerEvent) {
    let mut map = PARENT_EVENT_QUEUES.lock().unwrap();
    map.entry(parent_id).or_default().push(ev);
}

/// Returns JSON describing the current thread's worker context.
pub fn get_worker_context_json() -> String {
    WORKER_CONTEXT.with(|ctx| {
        let c = ctx.borrow();
        serde_json::json!({
            "isMainThread": c.is_main_thread,
            "threadId": c.thread_id,
            "workerDataJson": c.worker_data_json,
        })
        .to_string()
    })
}

/// Spawns a new OS thread running an isolated SpiderMonkey `Runtime`.
pub fn spawn_worker(script_or_code: &str, options_json: &str) -> Result<u64, String> {
    let opts: serde_json::Value =
        serde_json::from_str(options_json).unwrap_or(serde_json::Value::Null);
    let is_eval = opts.get("eval").and_then(|v| v.as_bool()).unwrap_or(false);
    let worker_data_json = opts
        .get("workerDataJson")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    let worker_id = NEXT_WORKER_ID.fetch_add(1, Ordering::SeqCst);
    let parent_id = WORKER_CONTEXT.with(|c| c.borrow().thread_id);

    let inbox = Arc::new(Mutex::new(VecDeque::new()));
    let terminated = Arc::new(AtomicBool::new(false));

    {
        let mut handles = WORKER_HANDLES.lock().unwrap();
        handles.insert(
            worker_id,
            WorkerHandle {
                inbox: Arc::clone(&inbox),
                terminated: Arc::clone(&terminated),
                cx_ptr: None,
            },
        );
    }

    let script_owned = script_or_code.to_string();
    let inbox_clone = Arc::clone(&inbox);
    let terminated_clone = Arc::clone(&terminated);

    std::thread::Builder::new()
        .name(format!("kod-worker-{}", worker_id))
        .spawn(move || {
            WORKER_CONTEXT.with(|ctx| {
                *ctx.borrow_mut() = WorkerThreadContext {
                    is_main_thread: false,
                    thread_id: worker_id,
                    parent_id,
                    worker_data_json,
                    inbox: Some(inbox_clone),
                    terminated: Some(terminated_clone.clone()),
                };
            });

            let exit_code = match crate::Runtime::new(crate::RuntimeConfig::default()) {
                Ok(mut rt) => {
                    let (source, filename) = if is_eval {
                        (Ok(script_owned), "[worker eval]".to_string())
                    } else {
                        let res = std::fs::read_to_string(&script_owned).map_err(|e| {
                            format!("Failed to read worker script '{}': {}", script_owned, e)
                        });
                        (res, script_owned)
                    };

                    match source {
                        Ok(code) => match rt.execute_script(&code, &filename) {
                            Ok(_) => {
                                if terminated_clone.load(Ordering::SeqCst) {
                                    1
                                } else {
                                    0
                                }
                            }
                            Err(e) => {
                                if !terminated_clone.load(Ordering::SeqCst) {
                                    push_parent_event(
                                        parent_id,
                                        WorkerEvent::Error {
                                            id: worker_id,
                                            error: e.to_string(),
                                        },
                                    );
                                }
                                1
                            }
                        },
                        Err(e) => {
                            push_parent_event(
                                parent_id,
                                WorkerEvent::Error {
                                    id: worker_id,
                                    error: e,
                                },
                            );
                            1
                        }
                    }
                }
                Err(e) => {
                    push_parent_event(
                        parent_id,
                        WorkerEvent::Error {
                            id: worker_id,
                            error: format!("Worker runtime init failed: {}", e),
                        },
                    );
                    1
                }
            };

            WORKER_HANDLES.lock().unwrap().remove(&worker_id);
            push_parent_event(
                parent_id,
                WorkerEvent::Exit {
                    id: worker_id,
                    code: exit_code,
                },
            );
        })
        .map_err(|e| format!("Failed to spawn worker thread: {}", e))?;

    Ok(worker_id)
}

/// Sends a JSON-serialized message from the parent thread to a worker's inbox.
pub fn post_to_worker(worker_id: u64, msg_json: &str) -> bool {
    let handles = WORKER_HANDLES.lock().unwrap();
    if let Some(handle) = handles.get(&worker_id) {
        handle.inbox.lock().unwrap().push_back(msg_json.to_string());
        true
    } else {
        false
    }
}

/// Sends a JSON-serialized message from a worker thread to its parent's event queue.
pub fn post_to_parent(msg_json: &str) -> bool {
    WORKER_CONTEXT.with(|ctx| {
        let c = ctx.borrow();
        if c.is_main_thread {
            return false;
        }
        push_parent_event(
            c.parent_id,
            WorkerEvent::Message {
                id: c.thread_id,
                data_json: msg_json.to_string(),
            },
        );
        true
    })
}

/// Polls worker lifecycle and message events targeting the current thread.
pub fn poll_worker_events() -> String {
    let my_id = WORKER_CONTEXT.with(|c| c.borrow().thread_id);
    let mut map = PARENT_EVENT_QUEUES.lock().unwrap();
    if let Some(q) = map.get_mut(&my_id) {
        if q.is_empty() {
            "[]".to_string()
        } else {
            let drained: Vec<WorkerEvent> = std::mem::take(q);
            serde_json::to_string(&drained).unwrap_or_else(|_| "[]".to_string())
        }
    } else {
        "[]".to_string()
    }
}

/// Polls incoming messages in the current worker thread's inbox as a JSON array.
pub fn poll_worker_inbox() -> String {
    WORKER_CONTEXT.with(|ctx| {
        let c = ctx.borrow();
        if let Some(ref inbox) = c.inbox {
            let mut q = inbox.lock().unwrap();
            if q.is_empty() {
                "[]".to_string()
            } else {
                let items: Vec<String> = q.drain(..).collect();
                format!("[{}]", items.join(","))
            }
        } else {
            "[]".to_string()
        }
    })
}

/// Registers the active SpiderMonkey JSContext pointer for the current worker thread.
pub fn register_worker_cx(raw_cx: *mut mozjs::jsapi::JSContext) {
    let my_id = WORKER_CONTEXT.with(|c| {
        let ctx = c.borrow();
        if ctx.is_main_thread {
            None
        } else {
            Some(ctx.thread_id)
        }
    });
    if let Some(id) = my_id {
        let mut handles = WORKER_HANDLES.lock().unwrap();
        if let Some(handle) = handles.get_mut(&id) {
            handle.cx_ptr = Some(raw_cx as usize);
        }
    }
}

/// Clears the active SpiderMonkey JSContext pointer for the current worker thread before drop.
pub fn clear_worker_cx() {
    let my_id = WORKER_CONTEXT.with(|c| {
        let ctx = c.borrow();
        if ctx.is_main_thread {
            None
        } else {
            Some(ctx.thread_id)
        }
    });
    if let Some(id) = my_id {
        let mut handles = WORKER_HANDLES.lock().unwrap();
        if let Some(handle) = handles.get_mut(&id) {
            handle.cx_ptr = None;
        }
    }
}

/// Signals a worker thread to terminate (and interrupts any busy JS loop via SpiderMonkey interrupt).
pub fn terminate_worker(worker_id: u64) -> bool {
    let handles = WORKER_HANDLES.lock().unwrap();
    if let Some(handle) = handles.get(&worker_id) {
        handle.terminated.store(true, Ordering::SeqCst);
        if let Some(ptr_val) = handle.cx_ptr {
            // SAFETY: `cx_ptr` is cleared under `WORKER_HANDLES` before `MozRuntime` drops.
            unsafe {
                mozjs::jsapi::JS_RequestInterruptCallback(ptr_val as *mut mozjs::jsapi::JSContext);
            }
        }
        true
    } else {
        false
    }
}

/// Returns `true` if the current worker thread has been signaled to terminate.
pub fn is_worker_terminated() -> bool {
    WORKER_CONTEXT.with(|ctx| {
        let c = ctx.borrow();
        c.terminated
            .as_ref()
            .map(|t| t.load(Ordering::SeqCst))
            .unwrap_or(false)
    })
}
