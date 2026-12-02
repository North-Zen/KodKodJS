//! Shared TCP listener binding, accept loop, and broadcast shutdown helpers
//! for `http`, `http2`, `net`, `tls`, and `ws`.

use socket2::{Domain, Protocol, Socket, Type};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;

pub struct ServerShutdown {
    tx: broadcast::Sender<()>,
    closed: Arc<(Mutex<bool>, Condvar)>,
}

pub type ServerShutdownMap = Mutex<HashMap<u64, ServerShutdown>>;

/// Parse a host and port into a `SocketAddr`, mapping empty/`localhost` to `127.0.0.1`.
pub fn parse_bind_addr(host: &str, port: u16) -> Result<SocketAddr, String> {
    let bind_host = if host.is_empty() || host == "localhost" {
        "127.0.0.1"
    } else {
        host
    };
    let addr_str = format!("{}:{}", bind_host, port);
    addr_str
        .parse()
        .map_err(|e| format!("Invalid address {}: {}", addr_str, e))
}

/// Bind a non-blocking TCP listener with platform-appropriate reuse options.
pub fn bind_reuseport_listener(addr: SocketAddr) -> std::io::Result<std::net::TcpListener> {
    let domain = if addr.is_ipv6() {
        Domain::IPV6
    } else {
        Domain::IPV4
    };
    let socket = Socket::new(domain, Type::STREAM, Some(Protocol::TCP))?;
    #[cfg(unix)]
    {
        socket.set_reuse_address(true)?;
        let _ = socket.set_reuse_port(true);
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawSocket;
        const SOL_SOCKET: i32 = 0xffff;
        const SO_EXCLUSIVEADDRUSE: i32 = !0x0004;
        #[link(name = "ws2_32")]
        extern "system" {
            fn setsockopt(
                s: usize,
                level: i32,
                optname: i32,
                optval: *const std::ffi::c_char,
                optlen: i32,
            ) -> i32;
        }
        let val: i32 = 1;
        // SAFETY: `socket.as_raw_socket()` is a live WinSock2 SOCKET owned by `socket`,
        // and `val` points to a valid initialized 4-byte `i32` for the duration of the call.
        let rc = unsafe {
            setsockopt(
                socket.as_raw_socket() as usize,
                SOL_SOCKET,
                SO_EXCLUSIVEADDRUSE,
                (&val as *const i32).cast::<std::ffi::c_char>(),
                std::mem::size_of::<i32>() as i32,
            )
        };
        if rc != 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    socket.set_nonblocking(true)?;
    socket.bind(&socket2::SockAddr::from(addr))?;
    socket.listen(1024)?;
    Ok(socket.into())
}

/// Prepared server listener and shutdown receiver ready to enter the accept loop.
pub struct BoundServer {
    pub std_listener: std::net::TcpListener,
    pub bound_addr: SocketAddr,
    pub shutdown_rx: broadcast::Receiver<()>,
    pub closed: Arc<(Mutex<bool>, Condvar)>,
}

/// Bind a TCP server socket, record its shutdown handle under `server_id`, and return `BoundServer`.
pub fn prepare_tcp_server(
    port: u16,
    host: &str,
    server_id: u64,
    shutdowns: &ServerShutdownMap,
) -> Result<BoundServer, String> {
    let socket_addr = parse_bind_addr(host, port)?;
    let std_listener = bind_reuseport_listener(socket_addr).map_err(|e| e.to_string())?;
    let bound_addr = std_listener.local_addr().map_err(|e| e.to_string())?;
    let (shutdown_tx, shutdown_rx) = broadcast::channel(1);
    let closed = Arc::new((Mutex::new(false), Condvar::new()));
    shutdowns.lock().unwrap().insert(
        server_id,
        ServerShutdown {
            tx: shutdown_tx,
            closed: Arc::clone(&closed),
        },
    );
    Ok(BoundServer {
        std_listener,
        bound_addr,
        shutdown_rx,
        closed,
    })
}

fn mark_listener_closed(closed: &(Mutex<bool>, Condvar)) {
    let (lock, cv) = closed;
    *lock.lock().unwrap() = true;
    cv.notify_all();
}

/// Spawn a shared async accept + shutdown loop on `rt`.
pub fn spawn_tcp_accept_loop<F, E>(
    rt: &tokio::runtime::Runtime,
    label: &'static str,
    bound: BoundServer,
    break_on_accept_error: bool,
    mut on_accept: F,
    on_exit: E,
) where
    F: FnMut(TcpStream, SocketAddr) + Send + 'static,
    E: FnOnce() + Send + 'static,
{
    let BoundServer {
        std_listener,
        mut shutdown_rx,
        closed,
        ..
    } = bound;
    rt.spawn(async move {
        let listener = match TcpListener::from_std(std_listener) {
            Ok(l) => l,
            Err(e) => {
                tracing::error!("Failed to convert {} std listener to tokio: {}", label, e);
                on_exit();
                mark_listener_closed(&closed);
                return;
            }
        };

        loop {
            tokio::select! {
                _ = shutdown_rx.recv() => {
                    break;
                }
                res = listener.accept() => {
                    match res {
                        Ok((stream, addr)) => on_accept(stream, addr),
                        Err(e) => {
                            if break_on_accept_error {
                                tracing::error!("{} listener accept error: {}", label, e);
                                break;
                            }
                        }
                    }
                }
            }
        }
        drop(listener);
        on_exit();
        mark_listener_closed(&closed);
    });
}

/// Remove `server_id` from `shutdowns`, notify its accept loop to terminate,
/// and wait briefly until the listening socket has been dropped.
pub fn shutdown_server(shutdowns: &ServerShutdownMap, server_id: u64) -> bool {
    let Some(handle) = shutdowns.lock().unwrap().remove(&server_id) else {
        return false;
    };
    let _ = handle.tx.send(());
    if tokio::runtime::Handle::try_current().is_err() {
        let (lock, cv) = &*handle.closed;
        let guard = lock.lock().unwrap();
        let _ = cv.wait_timeout_while(guard, Duration::from_millis(200), |&mut done| !done);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    #[test]
    fn prepare_accept_and_shutdown_tcp_server() {
        let rt = crate::http::get_runtime();
        let shutdowns: ServerShutdownMap = Mutex::new(HashMap::new());
        let bound = prepare_tcp_server(0, "localhost", 42, &shutdowns).unwrap();
        let port = bound.bound_addr.port();
        assert_eq!(bound.bound_addr.ip().to_string(), "127.0.0.1");

        let accepted = Arc::new(AtomicBool::new(false));
        let exited = Arc::new(AtomicBool::new(false));
        let accepted_c = Arc::clone(&accepted);
        let exited_c = Arc::clone(&exited);

        spawn_tcp_accept_loop(
            rt,
            "Test",
            bound,
            true,
            move |_stream, _addr| {
                accepted_c.store(true, Ordering::SeqCst);
            },
            move || {
                exited_c.store(true, Ordering::SeqCst);
            },
        );

        rt.block_on(async {
            let _client = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        });
        assert!(accepted.load(Ordering::SeqCst));
        assert!(shutdown_server(&shutdowns, 42));
        assert!(!shutdown_server(&shutdowns, 42));
        assert!(exited.load(Ordering::SeqCst));
        rt.block_on(async {
            let err = TcpStream::connect(("127.0.0.1", port)).await.unwrap_err();
            assert_eq!(err.kind(), std::io::ErrorKind::ConnectionRefused);
        });
    }
}
