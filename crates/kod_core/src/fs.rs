//! Native filesystem backend with shared sync/async execution, FD table,
//! structured errno reporting, and raw binary byte buffers (no hex transport).

use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::fs::{File, Metadata, OpenOptions};
use std::io::{Read, Write};
#[cfg(not(unix))]
use std::io::{Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicI32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::UNIX_EPOCH;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatInfo {
    pub is_file: bool,
    pub is_directory: bool,
    pub is_symlink: bool,
    pub size: u64,
    pub mtime_ms: f64,
    pub ctime_ms: f64,
    pub birthtime_ms: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DirEntryInfo {
    pub name: String,
    pub is_file: bool,
    pub is_directory: bool,
    pub is_symlink: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FsEvent {
    pub id: u64,
    #[serde(skip)]
    pub cx_id: usize,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub err_code: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub err_message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    pub has_bytes: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stat: Option<StatInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entries: Option<Vec<DirEntryInfo>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fd: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes_count: Option<usize>,
}

pub enum FsOp {
    ReadFile {
        path: String,
        utf8: bool,
    },
    WriteFile {
        path: String,
        bytes: Vec<u8>,
    },
    AppendFile {
        path: String,
        bytes: Vec<u8>,
    },
    Stat {
        path: String,
        follow_symlinks: bool,
    },
    Fstat {
        fd: i32,
    },
    Readdir {
        path: String,
    },
    Mkdir {
        path: String,
        recursive: bool,
    },
    Rm {
        path: String,
        recursive: bool,
        force: bool,
    },
    Rmdir {
        path: String,
    },
    Unlink {
        path: String,
    },
    Rename {
        old_path: String,
        new_path: String,
    },
    Open {
        path: String,
        flags: String,
    },
    Close {
        fd: i32,
    },
    ReadFd {
        fd: i32,
        len: usize,
        position: Option<u64>,
    },
    WriteFd {
        fd: i32,
        bytes: Vec<u8>,
        position: Option<u64>,
    },
}

#[derive(Default)]
struct FsRegistry {
    in_flight_by_cx: HashMap<usize, usize>,
    events: VecDeque<FsEvent>,
    bytes: HashMap<u64, Vec<u8>>,
}

static NEXT_REQ_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_FD: AtomicI32 = AtomicI32::new(3);
static FS_REGISTRY: OnceLock<Mutex<FsRegistry>> = OnceLock::new();
static FD_TABLE: OnceLock<Mutex<HashMap<i32, Arc<Mutex<File>>>>> = OnceLock::new();

fn registry() -> &'static Mutex<FsRegistry> {
    FS_REGISTRY.get_or_init(|| Mutex::new(FsRegistry::default()))
}

fn fd_table() -> &'static Mutex<HashMap<i32, Arc<Mutex<File>>>> {
    FD_TABLE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn io_error_to_code(err: &std::io::Error) -> &'static str {
    use std::io::ErrorKind;
    match err.kind() {
        ErrorKind::NotFound => "ENOENT",
        ErrorKind::PermissionDenied => "EACCES",
        ErrorKind::AlreadyExists => "EEXIST",
        ErrorKind::IsADirectory => "EISDIR",
        ErrorKind::NotADirectory => "ENOTDIR",
        ErrorKind::DirectoryNotEmpty => "ENOTEMPTY",
        ErrorKind::InvalidInput => "EINVAL",
        ErrorKind::BrokenPipe => "EPIPE",
        _ => "EIO",
    }
}

fn system_time_ms(t: std::io::Result<std::time::SystemTime>) -> f64 {
    t.ok()
        .and_then(|st| st.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or(0.0)
}

pub fn metadata_to_stat(meta: &Metadata) -> StatInfo {
    let ft = meta.file_type();
    let mtime_ms = system_time_ms(meta.modified());
    let birthtime_ms = system_time_ms(meta.created());
    let ctime_ms = if mtime_ms > 0.0 {
        mtime_ms
    } else {
        birthtime_ms
    };
    StatInfo {
        is_file: ft.is_file(),
        is_directory: ft.is_dir(),
        is_symlink: ft.is_symlink(),
        size: meta.len(),
        mtime_ms,
        ctime_ms,
        birthtime_ms,
    }
}

pub fn stat_sync(path: &str, follow_symlinks: bool) -> Result<StatInfo, std::io::Error> {
    let meta = if follow_symlinks {
        std::fs::metadata(path)?
    } else {
        std::fs::symlink_metadata(path)?
    };
    Ok(metadata_to_stat(&meta))
}

pub fn readdir_sync(path: &str) -> Result<Vec<DirEntryInfo>, std::io::Error> {
    let mut entries = Vec::new();
    for item in std::fs::read_dir(path)? {
        let entry = item?;
        let ft = entry.file_type()?;
        entries.push(DirEntryInfo {
            name: entry.file_name().to_string_lossy().into_owned(),
            is_file: ft.is_file(),
            is_directory: ft.is_dir(),
            is_symlink: ft.is_symlink(),
        });
    }
    Ok(entries)
}

fn build_open_options(flags: &str) -> Result<OpenOptions, std::io::Error> {
    let mut opts = OpenOptions::new();
    match flags {
        "r" | "rs" | "sr" => {
            opts.read(true);
        }
        "r+" | "rs+" | "sr+" => {
            opts.read(true).write(true);
        }
        "w" => {
            opts.write(true).create(true).truncate(true);
        }
        "wx" | "xw" => {
            opts.write(true).create_new(true);
        }
        "w+" => {
            opts.read(true).write(true).create(true).truncate(true);
        }
        "wx+" | "xw+" => {
            opts.read(true).write(true).create_new(true);
        }
        "a" => {
            opts.write(true).create(true).append(true);
        }
        "ax" | "xa" => {
            opts.write(true).create_new(true).append(true);
        }
        "a+" => {
            opts.read(true).write(true).create(true).append(true);
        }
        "ax+" | "xa+" => {
            opts.read(true).write(true).create_new(true).append(true);
        }
        _ => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("Unknown file open flag: {flags}"),
            ));
        }
    }
    Ok(opts)
}

pub fn open_sync(path: &str, flags: &str) -> Result<i32, std::io::Error> {
    let file = build_open_options(flags)?.open(path)?;
    let fd = NEXT_FD.fetch_add(1, Ordering::SeqCst);
    fd_table()
        .lock()
        .unwrap()
        .insert(fd, Arc::new(Mutex::new(file)));
    Ok(fd)
}

fn get_fd(fd: i32) -> Result<Arc<Mutex<File>>, std::io::Error> {
    fd_table().lock().unwrap().get(&fd).cloned().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("EBADF: bad file descriptor, fd {fd}"),
        )
    })
}

pub fn close_sync(fd: i32) -> Result<(), std::io::Error> {
    fd_table()
        .lock()
        .unwrap()
        .remove(&fd)
        .map(|_| ())
        .ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("EBADF: bad file descriptor, close {fd}"),
            )
        })
}

pub fn fstat_sync(fd: i32) -> Result<StatInfo, std::io::Error> {
    let file_arc = get_fd(fd)?;
    let file = file_arc.lock().unwrap();
    let meta = file.metadata()?;
    Ok(metadata_to_stat(&meta))
}

pub fn read_fd_sync(fd: i32, len: usize, position: Option<u64>) -> Result<Vec<u8>, std::io::Error> {
    let file_arc = get_fd(fd)?;
    let mut file = file_arc.lock().unwrap();
    let mut buf = vec![0u8; len];
    #[cfg(unix)]
    let n = if let Some(pos) = position {
        use std::os::unix::fs::FileExt;
        file.read_at(&mut buf, pos)?
    } else {
        file.read(&mut buf)?
    };
    #[cfg(not(unix))]
    let n = {
        if let Some(pos) = position {
            file.seek(SeekFrom::Start(pos))?;
        }
        file.read(&mut buf)?
    };
    buf.truncate(n);
    Ok(buf)
}

pub fn write_fd_sync(
    fd: i32,
    bytes: &[u8],
    position: Option<u64>,
) -> Result<usize, std::io::Error> {
    let file_arc = get_fd(fd)?;
    let mut file = file_arc.lock().unwrap();
    #[cfg(unix)]
    let n = if let Some(pos) = position {
        use std::os::unix::fs::FileExt;
        file.write_at(bytes, pos)?
    } else {
        file.write(bytes)?
    };
    #[cfg(not(unix))]
    let n = {
        if let Some(pos) = position {
            file.seek(SeekFrom::Start(pos))?;
        }
        file.write(bytes)?
    };
    let _ = &mut *file;
    Ok(n)
}

pub fn rm_sync(path: &str, recursive: bool, force: bool) -> Result<(), std::io::Error> {
    let p = Path::new(path);
    match std::fs::symlink_metadata(p) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && force => return Ok(()),
        Err(e) => return Err(e),
        Ok(meta) => {
            if meta.is_dir() {
                if recursive {
                    std::fs::remove_dir_all(p)?;
                } else {
                    std::fs::remove_dir(p)?;
                }
            } else {
                std::fs::remove_file(p)?;
            }
        }
    }
    Ok(())
}

pub fn append_file_sync(path: &str, bytes: &[u8]) -> Result<(), std::io::Error> {
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(bytes)
}

fn ok_event(id: u64, cx_id: usize) -> FsEvent {
    FsEvent {
        id,
        cx_id,
        ok: true,
        err_code: None,
        err_message: None,
        text: None,
        has_bytes: false,
        stat: None,
        entries: None,
        fd: None,
        bytes_count: None,
    }
}

fn err_event(id: u64, cx_id: usize, err: std::io::Error) -> FsEvent {
    let code = if err.to_string().starts_with("EBADF") {
        "EBADF"
    } else {
        io_error_to_code(&err)
    };
    FsEvent {
        id,
        cx_id,
        ok: false,
        err_code: Some(code),
        err_message: Some(err.to_string()),
        text: None,
        has_bytes: false,
        stat: None,
        entries: None,
        fd: None,
        bytes_count: None,
    }
}

fn execute_async_op(id: u64, cx_id: usize, op: FsOp) -> (FsEvent, Option<Vec<u8>>) {
    match op {
        FsOp::ReadFile { path, utf8 } => {
            if utf8 {
                match std::fs::read_to_string(&path) {
                    Ok(s) => {
                        let mut ev = ok_event(id, cx_id);
                        ev.text = Some(s);
                        (ev, None)
                    }
                    Err(e) => (err_event(id, cx_id, e), None),
                }
            } else {
                match std::fs::read(&path) {
                    Ok(bytes) => {
                        let mut ev = ok_event(id, cx_id);
                        ev.has_bytes = true;
                        (ev, Some(bytes))
                    }
                    Err(e) => (err_event(id, cx_id, e), None),
                }
            }
        }
        FsOp::WriteFile { path, bytes } => match std::fs::write(&path, &bytes) {
            Ok(()) => (ok_event(id, cx_id), None),
            Err(e) => (err_event(id, cx_id, e), None),
        },
        FsOp::AppendFile { path, bytes } => match append_file_sync(&path, &bytes) {
            Ok(()) => (ok_event(id, cx_id), None),
            Err(e) => (err_event(id, cx_id, e), None),
        },
        FsOp::Stat {
            path,
            follow_symlinks,
        } => match stat_sync(&path, follow_symlinks) {
            Ok(st) => {
                let mut ev = ok_event(id, cx_id);
                ev.stat = Some(st);
                (ev, None)
            }
            Err(e) => (err_event(id, cx_id, e), None),
        },
        FsOp::Fstat { fd } => match fstat_sync(fd) {
            Ok(st) => {
                let mut ev = ok_event(id, cx_id);
                ev.stat = Some(st);
                (ev, None)
            }
            Err(e) => (err_event(id, cx_id, e), None),
        },
        FsOp::Readdir { path } => match readdir_sync(&path) {
            Ok(entries) => {
                let mut ev = ok_event(id, cx_id);
                ev.entries = Some(entries);
                (ev, None)
            }
            Err(e) => (err_event(id, cx_id, e), None),
        },
        FsOp::Mkdir { path, recursive } => {
            let res = if recursive {
                std::fs::create_dir_all(&path)
            } else {
                std::fs::create_dir(&path)
            };
            match res {
                Ok(()) => (ok_event(id, cx_id), None),
                Err(e) => (err_event(id, cx_id, e), None),
            }
        }
        FsOp::Rm {
            path,
            recursive,
            force,
        } => match rm_sync(&path, recursive, force) {
            Ok(()) => (ok_event(id, cx_id), None),
            Err(e) => (err_event(id, cx_id, e), None),
        },
        FsOp::Rmdir { path } => match std::fs::remove_dir(&path) {
            Ok(()) => (ok_event(id, cx_id), None),
            Err(e) => (err_event(id, cx_id, e), None),
        },
        FsOp::Unlink { path } => match std::fs::remove_file(&path) {
            Ok(()) => (ok_event(id, cx_id), None),
            Err(e) => (err_event(id, cx_id, e), None),
        },
        FsOp::Rename { old_path, new_path } => match std::fs::rename(&old_path, &new_path) {
            Ok(()) => (ok_event(id, cx_id), None),
            Err(e) => (err_event(id, cx_id, e), None),
        },
        FsOp::Open { path, flags } => match open_sync(&path, &flags) {
            Ok(fd) => {
                let mut ev = ok_event(id, cx_id);
                ev.fd = Some(fd);
                (ev, None)
            }
            Err(e) => (err_event(id, cx_id, e), None),
        },
        FsOp::Close { fd } => match close_sync(fd) {
            Ok(()) => (ok_event(id, cx_id), None),
            Err(e) => (err_event(id, cx_id, e), None),
        },
        FsOp::ReadFd { fd, len, position } => match read_fd_sync(fd, len, position) {
            Ok(bytes) => {
                let n = bytes.len();
                let mut ev = ok_event(id, cx_id);
                ev.has_bytes = true;
                ev.bytes_count = Some(n);
                (ev, Some(bytes))
            }
            Err(e) => (err_event(id, cx_id, e), None),
        },
        FsOp::WriteFd {
            fd,
            bytes,
            position,
        } => match write_fd_sync(fd, &bytes, position) {
            Ok(n) => {
                let mut ev = ok_event(id, cx_id);
                ev.bytes_count = Some(n);
                (ev, None)
            }
            Err(e) => (err_event(id, cx_id, e), None),
        },
    }
}

pub fn enqueue_op(cx_id: usize, op: FsOp) -> u64 {
    let runtime_id = crate::runtime_state::current_runtime_id();
    let id = NEXT_REQ_ID.fetch_add(1, Ordering::SeqCst);
    {
        let mut reg = registry().lock().unwrap();
        *reg.in_flight_by_cx.entry(cx_id).or_insert(0) += 1;
    }
    crate::http::get_runtime().spawn_blocking(move || {
        let (ev, bytes) = execute_async_op(id, cx_id, op);
        {
            let mut reg = registry().lock().unwrap();
            if let Some(buf) = bytes {
                reg.bytes.insert(id, buf);
            }
            reg.events.push_back(ev);
        }
        crate::runtime_state::notify_runtime(runtime_id);
    });
    id
}

pub fn has_pending_for_cx(cx_id: usize) -> bool {
    registry()
        .lock()
        .unwrap()
        .in_flight_by_cx
        .get(&cx_id)
        .copied()
        .unwrap_or(0)
        > 0
}

pub fn poll_events_for_cx(cx_id: usize) -> Vec<FsEvent> {
    let mut reg = registry().lock().unwrap();
    let mut mine = Vec::new();
    let mut remaining = VecDeque::with_capacity(reg.events.len());
    while let Some(ev) = reg.events.pop_front() {
        if ev.cx_id == cx_id {
            mine.push(ev);
        } else {
            remaining.push_back(ev);
        }
    }
    reg.events = remaining;
    if !mine.is_empty() {
        if let Some(count) = reg.in_flight_by_cx.get_mut(&cx_id) {
            *count = count.saturating_sub(mine.len());
            if *count == 0 {
                reg.in_flight_by_cx.remove(&cx_id);
            }
        }
    }
    mine
}

pub fn take_bytes(id: u64) -> Option<Vec<u8>> {
    registry().lock().unwrap().bytes.remove(&id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn async_ops_run_on_rust_threadpool_without_hex_and_preserve_binary() {
        let dir = std::env::temp_dir().join(format!(
            "kod_fs_test_{}_{}",
            std::process::id(),
            NEXT_REQ_ID.load(Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("bin.dat");
        let file_str = file.to_string_lossy().into_owned();
        let payload: Vec<u8> = vec![0x00, 0xff, 0x10, 0x80, b'k', b'o', b'd'];

        let cx_id = 0xDEAD_1234usize;
        let _w_id = enqueue_op(
            cx_id,
            FsOp::WriteFile {
                path: file_str.clone(),
                bytes: payload.clone(),
            },
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while has_pending_for_cx(cx_id) && std::time::Instant::now() < deadline {
            let evs = poll_events_for_cx(cx_id);
            for ev in evs {
                assert!(ev.ok);
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }

        let r_id = enqueue_op(
            cx_id,
            FsOp::ReadFile {
                path: file_str.clone(),
                utf8: false,
            },
        );
        let mut read_ok = false;
        while std::time::Instant::now() < deadline {
            let evs = poll_events_for_cx(cx_id);
            if let Some(ev) = evs.into_iter().find(|e| e.id == r_id) {
                assert!(ev.ok && ev.has_bytes);
                let got = take_bytes(r_id).unwrap();
                assert_eq!(got, payload);
                read_ok = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(read_ok);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
