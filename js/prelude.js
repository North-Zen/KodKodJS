// Core JS runtime prelude for KodKodJS (console, timers, event-loop dispatch, built-in sources).
(function () {
  const formatArg = (a) => {
    if (a instanceof Error) {
      return (a.name || 'Error') + ': ' + (a.message || '') + '\n' + (a.stack || '');
    }
    if (typeof a === 'object' && a !== null) {
      try {
        return JSON.stringify(a);
      } catch (_) {
        return String(a);
      }
    }
    return a;
  };

  globalThis.console = {
    log: (...args) => print(...args.map(formatArg)),
    error: (...args) => __kod_stderr_write(args.map((a) => String(formatArg(a))).join(' ') + '\n'),
    warn: (...args) => __kod_stderr_write(args.map((a) => String(formatArg(a))).join(' ') + '\n'),
    info: (...args) => print(...args.map(formatArg)),
  };
  globalThis.performance = { now: () => __kod_now() };

  // Helpers used by transpiled TypeScript decorators (`experimentalDecorators` and
  // `emitDecoratorMetadata`). The transpiler emits `babelHelpers.<name>(...)` calls.
  if (typeof globalThis.babelHelpers === 'undefined') {
    Object.defineProperty(globalThis, 'babelHelpers', {
      value: {
        decorate(decorators, target, key, desc) {
          const argc = arguments.length;
          let r = argc < 3 ? target : desc === null ? (desc = Object.getOwnPropertyDescriptor(target, key)) : desc;
          if (typeof Reflect === 'object' && typeof Reflect.decorate === 'function') {
            r = Reflect.decorate(decorators, target, key, desc);
          } else {
            for (let i = decorators.length - 1; i >= 0; i--) {
              const d = decorators[i];
              if (d) r = (argc < 3 ? d(r) : argc > 3 ? d(target, key, r) : d(target, key)) || r;
            }
          }
          return argc > 3 && r && Object.defineProperty(target, key, r), r;
        },
        decorateParam(paramIndex, decorator) {
          return function (target, key) { decorator(target, key, paramIndex); };
        },
        decorateMetadata(metadataKey, metadataValue) {
          if (typeof Reflect === 'object' && typeof Reflect.metadata === 'function') {
            return Reflect.metadata(metadataKey, metadataValue);
          }
        },
      },
      writable: true,
      configurable: true,
      enumerable: false,
    });
  }

  let __timer_counter = 0;
  const __active_timers = new Map();
  globalThis.__kod_active_http_servers = new Map();

  globalThis.__kod_register_http_server = (id, server) => {
    globalThis.__kod_active_http_servers.set(id, server);
  };

  globalThis.__kod_unregister_http_server = (id) => {
    globalThis.__kod_active_http_servers.delete(id);
  };

  globalThis.__kod_dispatch_unhandled_rejection = (reason, promise) => {
    if (
      globalThis.process &&
      typeof globalThis.process.listenerCount === 'function' &&
      globalThis.process.listenerCount('unhandledRejection') > 0
    ) {
      globalThis.process.emit('unhandledRejection', reason, promise);
      return true;
    }
    return false;
  };

  const __alsBind = (fn) =>
    typeof globalThis.__kod_als_wrap === 'function' ? globalThis.__kod_als_wrap(fn) : fn;

  const __resolveTimerId = (handle) =>
    handle && typeof handle === 'object' && handle._id !== undefined ? handle._id : handle;

  const __makeTimerHandle = (id, entry) => ({
    _id: id,
    ref() {
      entry.refed = true;
      return this;
    },
    unref() {
      entry.refed = false;
      return this;
    },
    hasRef() {
      return entry.refed !== false;
    },
    [Symbol.toPrimitive]() {
      return this._id;
    },
  });

  const __clearTimer = (handle) => {
    const id = __resolveTimerId(handle);
    const entry = __active_timers.get(id);
    if (entry) {
      entry.cleared = true;
      __active_timers.delete(id);
    }
  };

  globalThis.setTimeout = (callback, delay = 0, ...args) => {
    const id = ++__timer_counter;
    const ms = Math.max(0, Number(delay) || 0);
    const targetTime = __kod_now() + ms;
    const entry = {
      callback: __alsBind(() => callback(...args)),
      targetTime,
      interval: null,
      refed: true,
      cleared: false,
    };
    __active_timers.set(id, entry);
    return __makeTimerHandle(id, entry);
  };

  globalThis.clearTimeout = __clearTimer;

  globalThis.setImmediate = (callback, ...args) => {
    const id = ++__timer_counter;
    const entry = {
      callback: __alsBind(() => callback(...args)),
      targetTime: 0,
      interval: null,
      refed: true,
      cleared: false,
    };
    __active_timers.set(id, entry);
    return __makeTimerHandle(id, entry);
  };

  globalThis.clearImmediate = __clearTimer;

  globalThis.setInterval = (callback, delay = 0, ...args) => {
    const id = ++__timer_counter;
    const interval = Math.max(1, Number(delay) || 0);
    const entry = {
      callback: __alsBind(() => callback(...args)),
      targetTime: __kod_now() + interval,
      interval,
      refed: true,
      cleared: false,
    };
    __active_timers.set(id, entry);
    return __makeTimerHandle(id, entry);
  };

  globalThis.clearInterval = __clearTimer;

  globalThis.__kod_step_event_loop = () => {
    const dispatchUncaught = (err) => {
      if (
        globalThis.process &&
        typeof globalThis.process.listenerCount === 'function' &&
        globalThis.process.listenerCount('uncaughtException') > 0
      ) {
        globalThis.process.emit('uncaughtException', err, 'uncaughtException');
      } else {
        throw err;
      }
    };

    const now = __kod_now();
    const ready = [];
    for (const [id, entry] of __active_timers.entries()) {
      if (now >= entry.targetTime) {
        ready.push([id, entry]);
      }
    }
    for (const [id, entry] of ready) {
      if (entry.cleared || __active_timers.get(id) !== entry) {
        continue;
      }
      if (entry.interval === null) {
        entry.cleared = true;
        __active_timers.delete(id);
      }
      try {
        entry.callback();
      } catch (err) {
        dispatchUncaught(err);
      }
      if (entry.interval !== null && !entry.cleared && __active_timers.get(id) === entry) {
        entry.targetTime = __kod_now() + entry.interval;
      }
    }

    if (
      globalThis.process &&
      globalThis.process._kodSignalCount > 0 &&
      typeof __kod_signal_poll === 'function'
    ) {
      const rawSig = __kod_signal_poll();
      if (rawSig && rawSig !== '[]') {
        const sigEvents = JSON.parse(rawSig);
        for (const sig of sigEvents) {
          try {
            globalThis.process.emit(sig.name, sig.name, sig.code);
          } catch (err) {
            dispatchUncaught(err);
          }
        }
      }
    }

    if (typeof __kod_napi_poll_async_work === 'function') {
      try {
        __kod_napi_poll_async_work();
      } catch (err) {
        dispatchUncaught(err);
      }
    }

    if (typeof __kod_fs_poll_events === 'function' && globalThis.__kod_fs_callbacks && globalThis.__kod_fs_callbacks.size > 0) {
      const rawFs = __kod_fs_poll_events();
      if (rawFs && rawFs !== '[]') {
        const fsEvents = JSON.parse(rawFs);
        for (const ev of fsEvents) {
          const cb = globalThis.__kod_fs_callbacks.get(ev.id);
          globalThis.__kod_fs_callbacks.delete(ev.id);
          if (cb) {
            try {
              cb(ev);
            } catch (err) {
              dispatchUncaught(err);
            }
          }
        }
      }
    }

    const hasActiveHttpReqs = Boolean(
      globalThis.__kod_active_http_requests && globalThis.__kod_active_http_requests.size > 0
    );
    if (
      typeof __kod_http_poll_requests === 'function' &&
      (globalThis.__kod_active_http_servers.size > 0 || hasActiveHttpReqs)
    ) {
      const raw = __kod_http_poll_requests();
      if (raw && raw !== '[]') {
        try {
          const events = JSON.parse(raw);
          for (const item of events) {
            if (item.type === 'request' || !item.type) {
              const server = globalThis.__kod_active_http_servers.get(item.server_id);
              if (server) {
                if (typeof server._handleEvent === 'function') {
                  server._handleEvent(item);
                } else {
                  server._handleRequest(item);
                }
              }
            } else {
              const active = globalThis.__kod_active_http_requests && globalThis.__kod_active_http_requests.get(item.id);
              if (active && active.server && typeof active.server._handleEvent === 'function') {
                active.server._handleEvent(item);
              } else if (item.chunk_id && typeof __kod_http_take_bytes === 'function') {
                __kod_http_take_bytes(item.chunk_id);
              }
            }
          }
        } catch (err) {
          console.error('HTTP dispatch error:', err);
        }
      }
    }

    if (typeof __kod_http_poll_client_responses === 'function' && globalThis.__pending_client_requests && globalThis.__pending_client_requests.size > 0) {
      const rawClient = __kod_http_poll_client_responses();
      if (rawClient && rawClient !== '[]') {
        try {
          const clientItems = JSON.parse(rawClient);
          for (const item of clientItems) {
            globalThis.__kod_dispatch_client_response(item);
          }
        } catch (e) {
          console.error('HTTP client dispatch error:', e);
        }
      }
    }

    if (typeof __kod_h2_poll_requests === 'function' && globalThis.__active_h2_servers && globalThis.__active_h2_servers.size > 0) {
      const rawH2Req = __kod_h2_poll_requests();
      if (rawH2Req && rawH2Req !== '[]') {
        try {
          const h2Requests = JSON.parse(rawH2Req);
          for (const item of h2Requests) {
            const server = globalThis.__active_h2_servers.get(item.server_id);
            if (server) {
              server._handleRequest(item);
            }
          }
        } catch (e) {
          console.error('HTTP/2 server dispatch error:', e);
        }
      }
    }

    if (typeof __kod_h2_poll_client_events === 'function' && globalThis.__active_h2_sessions && globalThis.__active_h2_sessions.size > 0) {
      const rawH2Ev = __kod_h2_poll_client_events();
      if (rawH2Ev && rawH2Ev !== '[]') {
        try {
          const h2Events = JSON.parse(rawH2Ev);
          for (const ev of h2Events) {
            const sess = globalThis.__active_h2_sessions.get(ev.session_id);
            if (sess) {
              sess._handleEvent(ev);
            }
          }
        } catch (e) {
          console.error('HTTP/2 client dispatch error:', e);
        }
      }
    }

    if (typeof __kod_net_poll_events === 'function' && ((globalThis.__active_net_servers && globalThis.__active_net_servers.size > 0) || (globalThis.__active_net_sockets && globalThis.__active_net_sockets.size > 0))) {
      const rawNet = __kod_net_poll_events();
      if (rawNet && rawNet !== '[]') {
        try {
          const netEvents = JSON.parse(rawNet);
          for (const ev of netEvents) {
            if (ev.type === 'connection') {
              const server = globalThis.__active_net_servers.get(ev.server_id);
              if (server) {
                const netMod = globalThis.require ? globalThis.require('net') : null;
                if (netMod) {
                  const sock = new netMod.Socket({
                    socketId: ev.socket_id,
                    remoteAddress: ev.remote_addr,
                    remotePort: ev.remote_port,
                  });
                  server.emit('connection', sock);
                }
              }
            } else if (ev.type === 'connect') {
              const sock = globalThis.__active_net_sockets.get(ev.socket_id);
              if (sock) {
                sock.connecting = false;
                sock.emit('connect');
              }
            } else if (ev.type === 'data') {
              const sock = globalThis.__active_net_sockets.get(ev.socket_id);
              if (sock) {
                const buf = typeof Buffer !== 'undefined' ? Buffer.from(ev.data_hex, 'hex') : ev.data_hex;
                sock.bytesRead += buf.length;
                sock.emit('data', buf);
              }
            } else if (ev.type === 'drain') {
              const sock = globalThis.__active_net_sockets.get(ev.socket_id);
              if (sock) {
                sock.emit('drain');
              }
            } else if (ev.type === 'close') {
              const sock = globalThis.__active_net_sockets.get(ev.socket_id);
              if (sock) {
                globalThis.__active_net_sockets.delete(ev.socket_id);
                sock.emit('close');
              }
            } else if (ev.type === 'error') {
              const sock = globalThis.__active_net_sockets.get(ev.socket_id);
              if (sock) {
                sock.emit('error', new Error(ev.error));
              }
            }
          }
        } catch (e) {
          console.error('Net dispatch error:', e);
        }
      }
    }

    if (typeof __kod_dgram_poll_events === 'function' && globalThis.__active_dgram_sockets && globalThis.__active_dgram_sockets.size > 0) {
      const rawDgram = __kod_dgram_poll_events();
      if (rawDgram && rawDgram !== '[]') {
        try {
          const dgramEvents = JSON.parse(rawDgram);
          for (const ev of dgramEvents) {
            if (ev.type === 'message') {
              const sock = globalThis.__active_dgram_sockets.get(ev.id);
              if (sock && !sock._closed) {
                const buf = typeof Buffer !== 'undefined' ? Buffer.from(ev.data_hex, 'hex') : ev.data_hex;
                sock.emit('message', buf, ev.rinfo);
              }
            } else if (ev.type === 'error') {
              const sock = globalThis.__active_dgram_sockets.get(ev.id);
              if (sock && !sock._closed) {
                sock.emit('error', new Error(ev.error));
              }
            }
          }
        } catch (e) {
          console.error('Dgram dispatch error:', e);
        }
      }
    }

    if (typeof __kod_tls_poll_events === 'function' && ((globalThis.__active_tls_servers && globalThis.__active_tls_servers.size > 0) || (globalThis.__active_tls_sockets && globalThis.__active_tls_sockets.size > 0))) {
      const rawTls = __kod_tls_poll_events();
      if (rawTls && rawTls !== '[]') {
        try {
          const tlsEvents = JSON.parse(rawTls);
          for (const ev of tlsEvents) {
            if (ev.type === 'secureConnection') {
              const server = globalThis.__active_tls_servers.get(ev.server_id);
              if (server) {
                const tlsMod = globalThis.require ? globalThis.require('tls') : null;
                if (tlsMod) {
                  const sock = new tlsMod.TLSSocket({
                    socketId: ev.socket_id,
                    remoteAddress: ev.remote_addr,
                    remotePort: ev.remote_port,
                    authorized: true,
                  });
                  server.emit('secureConnection', sock);
                }
              }
            } else if (ev.type === 'secureConnect') {
              const sock = globalThis.__active_tls_sockets.get(ev.socket_id);
              if (sock) {
                sock.connecting = false;
                sock.authorized = true;
                sock.emit('secureConnect');
              }
            } else if (ev.type === 'data') {
              const sock = globalThis.__active_tls_sockets.get(ev.socket_id);
              if (sock) {
                const buf = typeof Buffer !== 'undefined' ? Buffer.from(ev.data_hex, 'hex') : ev.data_hex;
                sock.bytesRead += buf.length;
                sock.emit('data', buf);
              }
            } else if (ev.type === 'drain') {
              const sock = globalThis.__active_tls_sockets.get(ev.socket_id);
              if (sock) {
                sock.emit('drain');
              }
            } else if (ev.type === 'end') {
              const sock = globalThis.__active_tls_sockets.get(ev.socket_id);
              if (sock) {
                sock.emit('end');
              }
            } else if (ev.type === 'close') {
              const sock = globalThis.__active_tls_sockets.get(ev.socket_id);
              if (sock) {
                globalThis.__active_tls_sockets.delete(ev.socket_id);
                sock.emit('close');
              }
            } else if (ev.type === 'error') {
              const sock = globalThis.__active_tls_sockets.get(ev.socket_id);
              if (sock) {
                sock.emit('error', new Error(ev.error));
              }
            }
          }
        } catch (e) {
          console.error('TLS dispatch error:', e);
        }
      }
    }

    if (typeof __kod_child_poll_events === 'function' && globalThis.__active_child_processes && globalThis.__active_child_processes.size > 0) {
      const rawChild = __kod_child_poll_events();
      if (rawChild && rawChild !== '[]') {
        try {
          const childEvents = JSON.parse(rawChild);
          for (const ev of childEvents) {
            const child = globalThis.__active_child_processes.get(ev.id);
            if (!child) continue;
            if (ev.type === 'stdout') {
              const buf = typeof Buffer !== 'undefined' ? Buffer.from(ev.data_hex, 'hex') : ev.data_hex;
              child.stdout.push(buf);
            } else if (ev.type === 'stdout_end') {
              child.stdout.push(null);
            } else if (ev.type === 'stderr') {
              const buf = typeof Buffer !== 'undefined' ? Buffer.from(ev.data_hex, 'hex') : ev.data_hex;
              child.stderr.push(buf);
            } else if (ev.type === 'stderr_end') {
              child.stderr.push(null);
            } else if (ev.type === 'error') {
              child.emit('error', new Error(ev.error));
            } else if (ev.type === 'exit') {
              child.exitCode = ev.code;
              child.signalCode = ev.signal;
              child.emit('exit', ev.code, ev.signal);
            } else if (ev.type === 'close') {
              globalThis.__active_child_processes.delete(ev.id);
              child.emit('close', ev.code, ev.signal);
            }
          }
        } catch (e) {
          console.error('Child process dispatch error:', e);
        }
      }
    }

    if (typeof __kod_ws_poll_events === 'function' && ((globalThis.__active_ws_sockets && globalThis.__active_ws_sockets.size > 0) || (globalThis.__active_ws_servers && globalThis.__active_ws_servers.size > 0))) {
      const rawWs = __kod_ws_poll_events();
      if (rawWs && rawWs !== '[]') {
        try {
          const wsEvents = JSON.parse(rawWs);
          for (const ev of wsEvents) {
            if (ev.type === 'server_connection') {
              const server = globalThis.__active_ws_servers.get(ev.server_id);
              if (server) {
                server._handleConnection(ev.socket_id, ev.remote_addr);
              }
            } else if (ev.type === 'open') {
              const ws = globalThis.__active_ws_sockets.get(ev.id);
              if (ws) ws._handleOpen(ev.protocol);
            } else if (ev.type === 'message') {
              const ws = globalThis.__active_ws_sockets.get(ev.id);
              if (ws) ws._handleMessage(ev.is_binary, ev.data);
            } else if (ev.type === 'error') {
              const ws = globalThis.__active_ws_sockets.get(ev.id);
              if (ws) ws._handleError(ev.error);
            } else if (ev.type === 'close') {
              const ws = globalThis.__active_ws_sockets.get(ev.id);
              if (ws) ws._handleClose(ev.code, ev.reason, ev.was_clean);
            }
          }
        } catch (e) {
          console.error('WebSocket dispatch error:', e);
        }
      }
    }

    if (typeof __kod_dns_poll_results === 'function' && globalThis.__kod_pending_dns_lookups && globalThis.__kod_pending_dns_lookups.size > 0) {
      const rawDns = __kod_dns_poll_results();
      if (rawDns && rawDns !== '[]') {
        try {
          const dnsEvents = JSON.parse(rawDns);
          for (const ev of dnsEvents) {
            if (typeof globalThis.__kod_dispatch_dns_result === 'function') {
              globalThis.__kod_dispatch_dns_result(ev);
            }
          }
        } catch (e) {
          console.error('DNS dispatch error:', e);
        }
      }
    }

    if (typeof __kod_worker_is_terminated === 'function' && __kod_worker_is_terminated()) {
      return -1;
    }

    if (typeof __kod_worker_poll_inbox === 'function' && globalThis.__kod_worker_parent_port && !globalThis.__kod_worker_parent_port._closed) {
      const rawInbox = __kod_worker_poll_inbox();
      if (rawInbox && rawInbox !== '[]') {
        try {
          const msgs = JSON.parse(rawInbox);
          for (const msg of msgs) {
            globalThis.__kod_worker_parent_port.emit('message', msg);
          }
        } catch (e) {
          console.error('Worker inbox dispatch error:', e);
        }
      }
    }

    if (typeof __kod_worker_poll_events === 'function' && globalThis.__active_workers && globalThis.__active_workers.size > 0) {
      const rawWorkers = __kod_worker_poll_events();
      if (rawWorkers && rawWorkers !== '[]') {
        try {
          const workerEvents = JSON.parse(rawWorkers);
          for (const ev of workerEvents) {
            const w = globalThis.__active_workers.get(ev.id);
            if (!w) continue;
            if (ev.type === 'online') {
              w.emit('online');
            } else if (ev.type === 'message') {
              let parsed = null;
              try {
                parsed = JSON.parse(ev.data_json);
              } catch (_) {
                parsed = ev.data_json;
              }
              w.emit('message', parsed);
            } else if (ev.type === 'error') {
              w.emit('error', new Error(ev.error));
            } else if (ev.type === 'exit') {
              w._exited = true;
              w._exitCode = ev.code;
              globalThis.__active_workers.delete(ev.id);
              w.emit('exit', ev.code);
              if (Array.isArray(w._exitResolvers)) {
                while (w._exitResolvers.length > 0) {
                  w._exitResolvers.shift()(ev.code);
                }
              }
            }
          }
        } catch (e) {
          console.error('Worker event dispatch error:', e);
        }
      }
    }

    return globalThis.__kod_next_delay_ms();
  };

  function __hasRefedTimers() {
    for (const timer of __active_timers.values()) {
      if (timer.refed !== false) return true;
    }
    return false;
  }

  globalThis.__kod_next_delay_ms = () => {
    const now = __kod_now();
    const hasWork = __kod_has_async_work();
    const hasTimers = __active_timers.size > 0;
    const hasRefTimers = __hasRefedTimers();
    const hasDgram = Boolean(globalThis.__active_dgram_sockets && globalThis.__active_dgram_sockets.size > 0);

    if (!hasRefTimers && !hasWork) return -1;
    if (!hasTimers && hasWork) return hasDgram ? 2 : 5000;

    let minDelay = Infinity;
    for (const timer of __active_timers.values()) {
      if (!hasWork && timer.refed === false) continue;
      const d = timer.targetTime - now;
      if (d < minDelay) minDelay = d;
    }
    if (minDelay === Infinity) return hasWork ? (hasDgram ? 2 : 5000) : -1;
    const cappedDelay = hasDgram ? Math.min(minDelay, 2) : minDelay;
    return Math.max(0, cappedDelay);
  };

  // Signed delay (ms) until earliest user timer deadline, or NaN if no timers are armed.
  // Negative values mean a timer is already overdue (scheduling lag).
  globalThis.__kod_next_timer_offset_ms = () => {
    if (__active_timers.size === 0) return NaN;
    const now = __kod_now();
    let minDelay = Infinity;
    for (const timer of __active_timers.values()) {
      const d = timer.targetTime - now;
      if (d < minDelay) minDelay = d;
    }
    return minDelay;
  };

  function __kod_has_async_work() {
    const hasServers = globalThis.__kod_active_http_servers.size > 0;
    const hasActiveHttpReqs = Boolean(
      globalThis.__kod_active_http_requests && globalThis.__kod_active_http_requests.size > 0
    );
    const hasClients = globalThis.__pending_client_requests && globalThis.__pending_client_requests.size > 0;
    const hasH2Servers = globalThis.__active_h2_servers && globalThis.__active_h2_servers.size > 0;
    const hasH2Sessions = globalThis.__active_h2_sessions && globalThis.__active_h2_sessions.size > 0;
    const hasNetServers = globalThis.__active_net_servers && globalThis.__active_net_servers.size > 0;
    const hasNetSockets = globalThis.__active_net_sockets && globalThis.__active_net_sockets.size > 0;
    const hasTlsServers = globalThis.__active_tls_servers && globalThis.__active_tls_servers.size > 0;
    const hasTlsSockets = globalThis.__active_tls_sockets && globalThis.__active_tls_sockets.size > 0;
    const hasWsSockets = globalThis.__active_ws_sockets && globalThis.__active_ws_sockets.size > 0;
    const hasWsServers = globalThis.__active_ws_servers && globalThis.__active_ws_servers.size > 0;
    let hasChildren = false;
    if (globalThis.__active_child_processes && globalThis.__active_child_processes.size > 0) {
      for (const ch of globalThis.__active_child_processes.values()) {
        if (ch._ref !== false) {
          hasChildren = true;
          break;
        }
      }
    }
    let hasWorkers = false;
    if (globalThis.__active_workers && globalThis.__active_workers.size > 0) {
      for (const w of globalThis.__active_workers.values()) {
        if (w._ref !== false && !w._exited) {
          hasWorkers = true;
          break;
        }
      }
    }
    const hasParentPort = Boolean(
      globalThis.__kod_worker_parent_port &&
      !globalThis.__kod_worker_parent_port._closed &&
      globalThis.__kod_worker_parent_port.listenerCount('message') > 0 &&
      !(typeof __kod_worker_is_terminated === 'function' && __kod_worker_is_terminated())
    );
    let hasDgramSockets = false;
    if (globalThis.__active_dgram_sockets && globalThis.__active_dgram_sockets.size > 0) {
      for (const d of globalThis.__active_dgram_sockets.values()) {
        if (d._ref !== false && !d._closed) {
          hasDgramSockets = true;
          break;
        }
      }
    }
    const hasNapiAsync = typeof __kod_napi_has_async_work === 'function' && __kod_napi_has_async_work();
    const hasFsAsync =
      (globalThis.__kod_fs_callbacks && globalThis.__kod_fs_callbacks.size > 0) ||
      (typeof __kod_fs_has_pending === 'function' && __kod_fs_has_pending());
    const hasDnsAsync =
      (globalThis.__kod_pending_dns_lookups && globalThis.__kod_pending_dns_lookups.size > 0) ||
      (typeof __kod_dns_has_pending === 'function' && __kod_dns_has_pending());
    return (
      hasServers ||
      hasActiveHttpReqs ||
      hasClients ||
      hasH2Servers ||
      hasH2Sessions ||
      hasNetServers ||
      hasNetSockets ||
      hasDgramSockets ||
      hasTlsServers ||
      hasTlsSockets ||
      hasWsSockets ||
      hasWsServers ||
      hasChildren ||
      hasWorkers ||
      hasParentPort ||
      hasNapiAsync ||
      hasFsAsync ||
      hasDnsAsync
    );
  }

  globalThis.__kod_has_pending_work = () =>
    !(typeof __kod_worker_is_terminated === 'function' && __kod_worker_is_terminated()) &&
    ((typeof __kod_has_pending_next_ticks === 'function' && __kod_has_pending_next_ticks()) ||
      __hasRefedTimers() ||
      __kod_has_async_work());

  if (typeof __kod_get_builtin_source === 'function') {
    const builtinNames = [
      'path', 'events', 'fs', 'buffer', 'util', 'os', 'http', 'https',
      'crypto', 'zlib', 'net', 'dgram', 'tls', 'stream', 'dns', 'url',
      'string_decoder', 'querystring', 'tty', 'assert', 'diagnostics_channel',
      'child_process', 'async_hooks', 'test', 'streams_web', 'web',
      'websocket', 'worker_threads', 'sqlite', 'perf_hooks', 'readline',
      'vm', 'cluster', 'http2',
    ];
    for (const name of builtinNames) {
      globalThis['__kod_builtin_' + name] = __kod_get_builtin_source(name);
    }
  }

  globalThis.__kod_esm_cache = Object.create(null);
  globalThis.__kod_get_cjs_export_keys = function (id) {
    const m = globalThis.require(id);
    if (m === null || (typeof m !== 'object' && typeof m !== 'function')) return '[]';
    const identRe = /^[A-Za-z_$][A-Za-z0-9_$]*$/;
    const reserved = new Set([
      'await', 'break', 'case', 'catch', 'class', 'const', 'continue', 'debugger',
      'default', 'delete', 'do', 'else', 'enum', 'export', 'extends', 'false',
      'finally', 'for', 'function', 'if', 'implements', 'import', 'in',
      'instanceof', 'interface', 'let', 'new', 'null', 'package', 'private',
      'protected', 'public', 'return', 'static', 'super', 'switch', 'this',
      'throw', 'true', 'try', 'typeof', 'var', 'void', 'while', 'with', 'yield',
    ]);
    const keys = Object.keys(m).filter((k) => identRe.test(k) && !reserved.has(k));
    return JSON.stringify(keys);
  };
})();
