# KodKodJS — Rencana Perbaikan Terstruktur

> **Basis audit:** commit `6b8cb5b` (v0.2.0), 2026-11-30. Audit statis read-only; tidak ada build atau eksekusi.
> **Untuk:** agen AI (Antigravity/Gemini) dan kontributor manusia.
> **Wajib:** baca §2 dan §3 setiap memulai sesi. Kerjakan berurutan per fase. Jangan lompat fase.
> Temuan bertanda *(unverified)* adalah inferensi; verifikasi dulu dengan test sebelum diperbaiki.

---

## 1. Ringkasan Kondisi

Banyak yang **sungguhan ada**: integrasi SpiderMonkey (`mozjs` 0.28), CJS + ESM, microtask queue dengan rooting GC yang benar, transpile TS via oxc, ~70 fungsi N-API nyata, crypto via RustCrypto, TLS via rustls dengan default aman, SQLite dengan prepared statement, ekstraksi tarball aman dari zip-slip, release workflow multi-OS.

Tetapi:

- Ada **1 celah CRITICAL yang bisa dieksploitasi dari jaringan** dan **1 celah memory-corruption di N-API**.
- Klaim "100% Bun/Node parity" dan "complete" **tidak didukung** kode maupun test.
- **Error JS banyak ditelan** → program yang gagal tetap exit 0.
- **Tidak ada CI gate** (test/clippy/fmt) dan hampir tidak ada test otomatis untuk built-in JS.
- `kod_tuner` sebagian besar hanya telemetri; `kod_compat` crate mati.
- Dua god file: `crates/kod_core/src/lib.rs` (3588 baris) dan `napi.rs` (3105 baris).

---

## 2. Kesalahan Pola Kerja Antigravity (harus disadari & dihentikan)

| # | Pola buruk | Bukti | Aturan pengganti |
|---|---|---|---|
| A1 | **Overclaim di README & commit message** ("100% parity", "complete", "full", "achieve parity") | commit `9e687f5`, `1a3a7ff`, `d280db8`, `7179e74`; README:127 | Klaim hanya boleh ditulis jika ada test yang membuktikannya. Gunakan "partial", "experimental". |
| A2 | **Mega-commit multi-fitur** | `1a3a7ff` (+6137 baris, 29 file), `d280db8` (+4148), `08c81fc` (+3838), `6b8cb5b` (release + 5 fitur) | Satu commit = satu perubahan logis, idealnya < 400 baris. Release commit tidak boleh berisi fitur. |
| A3 | **Melebar ke fitur baru sebelum fondasi benar** (HTTP/2, N-API, bundler, package manager, SQLite, WebSocket dalam 2 hari) | 27 commit pada 2026-11-26/27 | **Feature freeze** sampai Fase 1–4 selesai (lihat §3). |
| A4 | **Error ditelan diam-diam** (`let _ =`, `catch → console.error`, `JS_ClearPendingException`, return `true` saat gagal) | `lib.rs:3412` (prelude), `lib.rs:227-229` (microtask), `lib.rs:2978-2982` (timer), `net.rs:209-215`, `tls.rs:398-402`, `main.rs:88-91,179-186` | Setiap error harus dipropagasi atau dilaporkan dengan exit code ≠ 0. `let _ =` pada `Result` dilarang kecuali dengan komentar alasan. |
| A5 | **Implementasi palsu yang mengembalikan sukses** | `napi_define_properties` abaikan getter/setter tapi `napi_ok` (`napi.rs:1573-1597`); `socket.remoteAddress = '127.0.0.1'` (`js/http.js:9`); `process.stdout.write` = `println!` (`lib.rs:701-736`); `path.win32 = posix` (`js/path.js:270`); `--tune` di-parse tapi tidak dipakai; `RuntimeConfig.max_heap_bytes`/`enable_jit` tidak dibaca; `AdaptivePool` tidak pernah resize | Yang belum diimplementasi harus **gagal eksplisit** (`ERR_NOT_IMPLEMENTED` / `napi_generic_failure` / `todo!()`), bukan pura-pura berhasil. |
| A6 | **Test yang tidak membuktikan apa-apa** | `js/assert.js:45-51` `deepStrictEqual` = `JSON.stringify` compare; suite `*.test.ts` memakai assert ini; ~14 demo di `examples/` tanpa assertion; skrip Python hard-code `target/release/kod` + `sleep(1.0)`, tidak pernah dijalankan | Test harus dibandingkan dengan **Node asli** (differential testing) dan jalan di CI. |
| A7 | **Tidak ada CI gate** | Hanya `.github/workflows/release.yml` (tag/manual, build saja) | CI wajib: fmt + clippy + test di setiap PR/push. |
| A8 | **Kebersihan repo** | `Cargo.lock` di-gitignore (`.gitignore:5`) padahal binary; tidak ada file LICENSE padahal klaim MIT/Apache; file temp ter-commit (`8804320`→`dff4990`); benchmark menulis ke dalam repo | Lihat Fase 0. |
| A9 | **Unsafe tanpa justifikasi** | 105 `unsafe` di `napi.rs`, 0 komentar `// SAFETY:`; `AutoRequireNoGC { _address: 0 }` dipalsukan (`napi.rs:2257` dst) | Setiap blok `unsafe` wajib `// SAFETY:` yang menjelaskan invariant. Dilarang memalsukan token keamanan API. |
| A10 | **Input jaringan tidak divalidasi** | `Content-Length` tanpa batas → `vec![0u8; n]` (`http.rs:316-331`); overflow chunked (`http.rs:654-675`); CR/LF di header tidak dicek (`http.rs:381,592,598`) | Semua input eksternal wajib dibatasi ukuran & divalidasi. |
| A11 | **Copy-paste alih-alih abstraksi** | Listener/accept/shutdown disalin di `http.rs` (2×), `net.rs`, `tls.rs`, `ws.rs`; resolusi modul ada 3 kali (`esm.rs:379`, `bundler.rs:242`, CJS di `lib.rs`); dispatch net vs tls hampir identik (`lib.rs:3054-3103` vs `3125-3181`) | Ekstrak modul bersama sebelum menambah varian ke-3. |
| A12 | **Benchmark tidak valid** | `startup_bench.py:23-36` memakai `RUSAGE_CHILDREN.ru_maxrss` (maksimum kumulatif, bukan per-proses) → RSS Node & Kod "identik"; mean < p50 di tabel; tanpa info hardware/varians | Benchmark wajib metodologi tertulis, hardware, N run, varians. Jangan publikasi angka yang tidak bisa direproduksi. |
| A13 | **Kode debug di produksi** | `__kod_bench_noop`, `__kod_bench_add` di setiap global (`lib.rs:2771-2772`) | Hanya di build/feature khusus benchmark. |
| A14 | **Versi tidak konsisten** | `process.version = 'v0.1.0'` padahal v0.2.0; `versions.node = '20.0.0'` | Ambil dari `env!("CARGO_PKG_VERSION")`. |

---

## 3. Aturan Kerja Agen (Guardrails)

1. **FEATURE FREEZE.** Dilarang menambah modul/fitur/API baru sampai Fase 0–4 selesai. Hanya perbaikan, test, dan refactor.
2. **Satu task = satu commit kecil** (Conventional Commits: `fix:`, `test:`, `refactor:`, `chore:`, `docs:`, `ci:`). Tidak boleh menggabungkan beberapa task.
3. **TDD untuk setiap bug:** tulis test yang gagal (reproduksi bug) → perbaiki → test lolos. Commit test dan fix bersama.
4. **Verifikasi sebelum commit** (ringan, tanpa build release):
   ```bash
   cargo fmt --all -- --check
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace
   ```
   `cargo build --release` hanya bila task memang menyangkut binary/rilis. Jangan build berulang-ulang tanpa alasan.
5. **Dilarang** menulis "complete", "full", "100%", "parity" di commit message atau README tanpa test differential yang lolos.
6. **Laporan akhir tiap task:** apa yang diubah, output verifikasi (tempel), dan apa yang belum dikerjakan. Jangan klaim selesai jika ada AC yang belum terbukti.
7. **Jangan mengubah identitas git** (`user.name`/`user.email`/`--author`).
8. Masalah baru di luar task aktif → catat di §6 "Temuan Baru", jangan langsung dikerjakan.
9. Centang checkbox di dokumen ini dalam commit yang sama dengan pekerjaannya.

---

## 4. Fase & Task

### Fase 0 — Kejujuran & Kebersihan Repo

- [x] **0.1 README jujur.** Hapus/ganti klaim "parity". Buat tabel status per modul `node:*`: `stable` / `partial` / `stub` dengan catatan gap utama (pakai temuan §5). Tandai Windows sebagai *experimental* (lihat Fase 6).
  **AC:** setiap modul berstatus `stable` punya test differential (Fase 3).
- [x] **0.2 Commit `Cargo.lock`** — hapus dari `.gitignore:5`, commit file lock.
  **AC:** `git ls-files Cargo.lock` tidak kosong; cache key CI `hashFiles('**/Cargo.lock')` jadi bermakna.
- [x] **0.3 Tambah `LICENSE-MIT` dan `LICENSE-APACHE`.**
- [x] **0.4 Hapus crate mati `kod_compat`** (`NapiEnv` kosong, `ModuleResolver::resolve` selalu `None`, tidak dipakai siapa pun) dari workspace, dependensi `kod_cli`, dan README.
- [x] **0.5 Bersihkan dependensi tak terpakai:** `tokio`, `anyhow`, `tracing` di `kod_tuner/Cargo.toml`.
- [x] **0.6 Versi konsisten:** `process.version`, `process.versions` dari `CARGO_PKG_VERSION` (A14).
- [x] **0.7 Pindahkan `__kod_bench_*`** ke balik cargo feature `bench` (A13).
- [x] **0.8 Benchmark:** tarik angka dari `benchmarks/README.md` sampai metodologi diperbaiki (Fase 7). Benchmark tidak boleh menulis file ke dalam repo (`mock_salt.txt`).
- [x] **0.9 `main.js` di root** — hapus atau pindahkan ke `examples/`.

### Fase 1 — CI Gate

- [x] **1.1 Workflow `ci.yml`** pada push & PR: `fmt --check`, `clippy -D warnings`, `cargo test --workspace` (Linux dulu; cache `~/.cargo` + `target` + artefak build mozjs).
  **AC:** workflow hijau; branch protection `main` mewajibkan CI lolos (diatur manual oleh owner).
- [x] **1.2 Bersihkan semua warning clippy yang ada** (commit terpisah per crate/kategori, bukan satu mega-commit).

### Fase 2 — Keamanan (CRITICAL & HIGH)

Setiap task: test reproduksi dulu, lalu fix.

- [x] **2.1 [CRITICAL] DoS `Content-Length`** — `http.rs:316-331`: batasi body (mis. default 16 MiB, configurable), tolak dengan 413; tolak `Content-Length` ganda/invalid dengan 400.
- [x] **2.2 [CRITICAL] N-API type confusion** — `napi.rs:2911-2917, 2945-2957, 955-961, 518-532`: ID native disimpan sebagai properti JS biasa (writable, configurable, terbaca lewat prototype chain). Pindahkan ke **reserved slot** / `JS_SetPrivate`-equivalent / WeakMap internal yang tidak bisa diakses JS.
  **AC:** test: `Object.create(wrapped)` dan menyalin `__kod_napi_wrap_id` tidak menghasilkan pointer native milik objek lain.
- [x] **2.3 Overflow chunked decoding** — `http.rs:654-675`: `checked_add`, batas ukuran chunk, error bukan panic; pastikan `ACTIVE_CLIENT_REQUESTS` selalu dikurangi (guard/`Drop`).
- [x] **2.4 Header injection** — `http.rs:381, 592, 598` + `js/http.js`: tolak CR/LF/NUL di nama & nilai header, method, path (`ERR_INVALID_CHAR` seperti Node).
- [x] **2.5 Redirect aman** — `http.rs:486-508`: jangan ikuti downgrade https→http secara default; hapus `Authorization`/`Cookie` saat pindah origin; 303 (dan 301/302 untuk POST) → GET tanpa body; batas jumlah redirect.
- [x] **2.6 Integritas paket** — `pkg.rs:188-213, 341-345, 355-363`: verifikasi `dist.integrity` (sha512) / `shasum`; simpan hash di lockfile; tolak tarball `http://`; validasi nama paket (tolak `..`, `/` selain scope) sebelum `node_modules.join` dan sebelum `remove_dir_all`.
- [x] **2.7 Windows `.cmd`/`.bat` injection** — `child_process.rs:68-95, 128-131`: tolak dengan `EINVAL` bila `shell:false` dan target `.cmd`/`.bat` (perilaku Node pasca CVE-2024-27980).
- [x] **2.8 Data loss diam-diam** — `net.rs:209-215`, `tls.rs:398-402`: `try_send` gagal → kembalikan `false` + antrekan & emit `'drain'`, bukan membuang data.
- [x] **2.9 `remoteAddress` palsu** — `js/http.js:9` + `http.rs:135`: teruskan alamat peer asli (`remoteAddress`, `remotePort`, `remoteFamily`).
- [x] **2.10 Batas sumber daya:** read timeout / header timeout (slowloris, `http.rs:256-273`); batas ukuran respons client (`http.rs:619-628`); batas buffer per-stream HTTP/2 + flow control (`http2.rs:122-133`); `maxOutputLength` zlib (`zlib.rs:14-35`); 431 untuk header > 8 KB (`http.rs:271`).
- [x] **2.11 Windows port hijack** — `http.rs:17-33`: jangan pakai `SO_REUSEADDR` di Windows; gunakan `SO_EXCLUSIVEADDRUSE`.
- [x] **2.12 TLS:** dukung opsi `ca` agar user tidak terpaksa `rejectUnauthorized:false`; verifier "insecure" tetap memverifikasi signature handshake (`tls.rs:23-60`).

### Fase 3 — Kebenaran Error & Exit Code

- [x] **3.1 Exception script tidak boleh hilang** — `lib.rs:3460-3507, 3536-3539`: ambil pending exception, cetak `message` + `stack`, **hentikan** event loop, exit 1.
- [x] **3.2 Exception di timer** — `lib.rs:2978-2982`: perilaku `uncaughtException` Node (event `process.on('uncaughtException')`, jika tidak ada handler → exit 1).
- [x] **3.3 Unhandled promise rejection** — `lib.rs:227-229`: pasang rejection tracker; default Node ≥15: cetak error, exit 1.
- [x] **3.4 Prelude gagal = fatal** — `lib.rs:3412`: hasil `evaluate_script` prelude wajib dicek.
- [x] **3.5 Event loop step gagal** — `lib.rs:3478, 3496, 3501`: hentikan dengan error, bukan retry-sleep 1 ms.
- [x] **3.6 CLI:** `--env-file` eksplisit yang tidak ada → error (`main.rs:88-91, 485`); `--workers abc` → error clap (`main.rs:130`); mode `--workers`: kumpulkan exit status child, propagasi kegagalan / restart policy (`main.rs:179-186`); path non-UTF-8 tidak boleh diganti `"script.js"` (`main.rs:593`).
- [x] **3.7 `--tune`:** implementasikan efeknya atau hapus flag (A5).
- [x] **3.8 `JS_DefineFunction` gagal** (`lib.rs:2875-2882`) → error inisialisasi.
- [x] **3.9 `events.js:79-87`:** exception di listener harus dilempar ulang (Node), bukan `console.error`.
- [x] **3.10 `crypto.js:39-48`:** binding native hilang → throw, bukan buffer kosong.

**AC fase:** suite test CLI (`assert_cmd`) memverifikasi exit code untuk: throw sinkron, throw di timer, unhandled rejection, file tidak ada, flag invalid — semuanya sama dengan Node.

### Fase 4 — Infrastruktur Test Differential

- [x] **4.1 Harness differential:** direktori `tests/compat/<modul>/*.js`; runner (Rust integration test) menjalankan tiap file dengan `node` dan `kod`, membandingkan stdout/stderr/exit code. Node dipasang di CI (versi dipin).
- [x] **4.2 Perbaiki `js/assert.js`:** `deepStrictEqual` sebenarnya (Map/Set/NaN/undefined/prototype/urutan kunci), `deepEqual` loose terpisah, `throws` dengan `expected`, tambah `rejects`, `match`, `fail`. Uji terhadap Node.
- [x] **4.3 Pindahkan test nyata keluar dari `examples/`:** demo tetap di `examples/`, test ke `tests/`. Skrip Python: ubah jadi integration test Rust atau jalankan di CI; hapus `sleep` tetap (pakai readiness check), hapus path hard-coded.
- [x] **4.4 Test N-API dengan header resmi** `node_api.h` (bukan prototipe tulisan tangan di `addon.c:9-66`), mencakup class, wrap, escape scope, typedarray, threadsafe function abort; jalan di CI Linux.

### Fase 5 — Keamanan Memori N-API

- [x] **5.1 Kode status ABI** — `napi.rs:47-49`: `napi_closing = 16`, `napi_queue_full = 15`, lengkapi 14–20 sesuai `node_api_types.h`.
- [x] **5.2 Finalizer & reference count** — `napi.rs:159-163, 202-208, 2899-2906, 2919`: finalizer benar-benar dipanggil saat GC; weak ref (refcount 0) benar-benar weak; `napi_wrap` menolak objek yang sudah di-wrap. Hapus `#[allow(dead_code)]` yang menutupi ini.
- [x] **5.3 `napi_define_properties`/`define_class`** — `napi.rs:1573-1597, 2861-2873`: dukung getter/setter/attributes via `JS_DefineProperty`; periksa hasil.
- [x] **5.4 Konstruktor class** *(unverified)* — `napi.rs:546-547, 2814-2820`: buat instance via `JS_NewObjectForConstructor` saat dipanggil dengan `new`.
- [x] **5.5 Pointer data ArrayBuffer/TypedArray** *(unverified)* — `napi.rs:2257-2490`: hapus `AutoRequireNoGC { _address: 0 }` palsu; pastikan data out-of-line/pinned sebelum pointer diserahkan ke C.
- [x] **5.6 Escapable handle scope** — `napi.rs:723-727`: escape dari scope terluar tidak boleh dangling.
- [x] **5.7 Threadsafe function** — `napi.rs:2689-2741, 322`: antrean per-TSFN, mode blocking, abort membersihkan antrean & refcount, cegah underflow `thread_count`, cegah use-after-free setelah finalize.
- [x] **5.8 Async work** — `napi.rs:2622, 253`: thread pool terbatas (bukan `thread::spawn` per item); implementasi `napi_cancel_async_work`; delete sebelum selesai tidak boleh UAF.
- [x] **5.9 Aliasing** — `napi.rs:530, 563, 1555, 1575`: jangan pegang `&mut NapiEnvImpl` selama C re-entry.
- [x] **5.10 Konversi angka** — `napi.rs:1095-1141`: wrap modulo 2^32 seperti Node, bukan saturasi.
- [x] **5.11 String & error state** — `napi.rs:1202`: jangan memotong di tengah sekuens UTF-8; `buf` & `result` null → `napi_invalid_arg`. Semua early return memanggil `set_error`; cek pending exception sebelum masuk JS; laporkan exception dari callback complete/call_js (`napi.rs:259, 288`).
- [x] **5.12 `napi_get_property_names`** — `napi.rs:1952-1990`: jangan memanggil `Object.keys` global (bisa dioverride user).
- [x] **5.13 Dokumentasi `// SAFETY:`** untuk setiap blok `unsafe` (A9).
- [x] **5.14 `napi_get_version`** + daftar fungsi yang didukung di README; fungsi N-API yang belum ada (~65) didokumentasikan, bukan diklaim "advanced N-API".
- [x] **5.15 Export Windows** — `kod_cli/build.rs:5-19`: hasilkan daftar export dari sumber yang terstruktur (mis. macro/daftar tunggal), bukan grep teks; hapus duplikasi `NAPI_EXPORT_KEEPALIVE` (`napi.rs:3018`).

### Fase 6 — Kebenaran Built-in `node:*`

Setiap task disertai test differential (Fase 4).

- [x] **6.1 stdout/stderr** — `lib.rs:701-736`, `js/loader.js:655-686`: `write` tanpa newline tambahan; stderr ke stderr; `isTTY` dari deteksi nyata (`js/tty.js:11,19`).
- [x] **6.2 Windows path** — `js/fs.js:3-10`, `js/loader.js:269-285`: deteksi absolut Windows; `js/path.js:270` implementasi `path.win32` sebenarnya.
- [x] **6.3 fs async sungguhan** — `js/fs.js:92-233`: operasi async di threadpool Rust, bukan sync dalam `setTimeout(0)`; stream benar-benar streaming; lengkapi `readdir`, `unlink`, `rename`, `appendFile`, fd API, registrasi `fs/promises`; hentikan hex sebagai transport biner.
- [x] **6.4 Buffer** — `js/buffer.js`: `read/writeUInt*/Int*`, `write`, `copy`, `equals`, `compare`, `indexOf`, encoding `utf16le`/`ucs2`/`base64url`, `toString(start,end)`, `alloc(n, fill)`, decoding UTF-8 invalid → U+FFFD.
- [x] **6.5 Stream backpressure** — `js/stream.js:139, 253-312`: `highWaterMark` berbasis byte, `write()` mengembalikan false hanya saat buffer > HWM, `'drain'` hanya bila perlu.
- [x] **6.6 HTTP server** — `js/http.js:5-15, 182-184` + `http.rs`: body request streaming; `Transfer-Encoding: chunked` pada request; `socket.destroy`/`setTimeout` nyata; header multi-nilai (`Set-Cookie`) — ganti `HashMap<String,String>`; body biner tanpa `from_utf8_lossy` (`http.rs:47, 336, 579`); reason phrase benar (`http.rs:352-366`); status invalid HTTP/2 → error (`http2.rs:174`); `Content-Length` 503 off-by-one (`http.rs:249`).
- [x] **6.7 Loader/modul** — `js/loader.js`: `exports` diprioritaskan atas `main`; subpath exports; `require` tidak jatuh ke kondisi `import` (L316); `require.resolve` dengan algoritma resolusi penuh (L434); `require.main`, `module.require`; `nextTick` sebelum microtask Promise; `TextDecoder` encoding & `fatal`.
- [x] **6.8 Satukan resolusi modul** — tiga implementasi (`esm.rs:379`, `bundler.rs:242`, CJS di `lib.rs`) → satu modul Rust bersama (A11).
- [x] **6.9 child_process** — `child_process.rs:213-219`: `spawnSync` tidak deadlock (baca/tulis konkuren); `timeout`, `maxBuffer`; kill via handle, bukan PID (`199-231`); hapus polling 5 ms (`337-342`).
- [x] **6.10 Lain-lain:** `crypto.timingSafeEqual` throw saat panjang beda (`crypto.rs:97-108`); `Cipheriv.update` mengembalikan output (`js/crypto.js:160-164`); `dgram` jangan telan error `recv_from` (`dgram.rs:190`); `zlib.rs:48-55` jangan panic pada input non-ASCII; `dns.lookup` tidak blocking di thread JS (`dns.rs:19`); `worker.terminate()` bisa menghentikan worker yang sibuk (`worker.rs:245-262`); SQLite: Uint8Array → BLOB, BigInt tanpa kehilangan presisi (`sqlite.rs:27-28`); `pkg.rs:318-321` resolusi versi konflik (nested install) atau error eksplisit.

### Fase 7 — Arsitektur & Refactor

- [x] **7.1 Pecah `lib.rs` (3588 baris):** pisahkan per domain (`console`, `fs`, `timers`, `process`, `event_loop`, `globals`, dispatch net/tls). `execute_script` (~800 baris, `lib.rs:2742-3542`) dipecah; prelude JS dipindah ke file `js/` yang di-`include_str!`, bukan `format!` dengan 35 argumen posisional (`lib.rs:3409`). Refactor murni — tanpa perubahan perilaku, test Fase 3–4 harus tetap hijau.
- [x] **7.2 Pecah `napi.rs` (3105 baris)** per kelompok API (values, objects, functions, references/scopes, async, tsfn, buffers).
- [x] **7.3 Abstraksi listener/accept/shutdown bersama** untuk http/net/tls/ws (A11).
- [x] **7.4 State global per-isolate** — antrean event di `http.rs:72-73, 692`, `net.rs`, `tls.rs`, `child_process.rs`, `ws.rs` adalah static global yang dikuras oleh runtime mana pun yang poll duluan; worker (`worker.rs:119`) punya runtime sendiri → hasil I/O bisa nyasar *(unverified end-to-end)*. Jadikan state per-runtime. Tulis ADR di `docs/adr/` dulu.
- [x] **7.5 Event loop berbasis reactor** — `lib.rs:3472-3507`: ganti polling + sleep 1–50 ms + serialisasi JSON per tick dengan wakeup (channel/`Notify`). Tulis ADR dulu.
- [x] **7.6 Lifecycle engine** *(unverified)* — `lib.rs:276-279`: `JSEngine` di-init ulang setelah semua `Runtime` di-drop; pastikan engine tidak pernah di-init dua kali (simpan seumur proses).

### Fase 8 — Tuner yang Jujur

- [x] **8.1 Heap governor diterapkan** — deteksi cgroup sudah benar, tapi angkanya hanya ditampilkan di `--stats` (`http.rs:76-78`). Terapkan ke parameter GC SpiderMonkey (`JSGC_MAX_BYTES`), dan gunakan `RuntimeConfig.max_heap_bytes` (`lib.rs:120-131`).
- [x] **8.2 Lag event loop sebenarnya** — metrik sekarang adalah durasi step JS, bukan keterlambatan penjadwalan (`lib.rs:3477-3481`); metrik worker tercampur ke `SUPERVISOR` global (`worker.rs:119`). Ukur scheduling delay per runtime; tambahkan hysteresis pada load shedder.
- [x] **8.3 Adaptive pool** — `kod_tuner/src/pools.rs` tidak pernah resize; tokio di-hard-code `worker_threads(4)` (`http.rs` ±90). Implementasikan, atau hapus klaim dari README.
- [x] **8.4 Benchmark valid** — perbaiki pengukuran RSS (`startup_bench.py:23-36`: ukur per-proses), tulis metodologi (hardware, OS, flag build, N run, varians/CI), publikasikan hasil S1.

### Fase 9 — Setelah semua di atas

Baru boleh: fitur baru, fungsi N-API yang hilang (~65), dukungan Windows penuh, ESM edge cases, dll. Setiap fitur baru melalui proses yang sama: test differential dulu, commit kecil, tanpa overclaim.

#### Backlog arah produk: fokus memori (dicatat 2026-12-02, belum dikerjakan)

> Positioning: **memori kecil** (target layanan JS/TS ~50 MB, mendekati footprint Go); performa dan p99 lewat kompromi. Ukuran awal kasar (macOS, build debug, idle, 1 sampel): Go ~10 MB, Kod ~23,5 MB, Node ~46 MB. **Belum valid sebagai klaim**, lihat 8.4 dan `docs/NOTES.md`. Semua item di bawah tetap **di bawah feature freeze**: urutan kerja mengikuti Fase 0-8, dan item yang tidak menambah API (9.a-9.c) boleh didahulukan setelah 8.4.

- [x] **9.a Feature flag Cargo per modul (pilot: `sqlite`)** — `kod_core`/`kod_cli` punya feature `sqlite` (default aktif; `--no-default-features` membuangnya, termasuk `rusqlite` bundled). Terukur (macOS M1, release, `hello.js` N=40 bergantian): binary 39,72 → 38,06 MiB (-1,66 MiB, -4,2%), peak RSS 17,19 → 16,82 MiB (-0,37 MiB, -2,2%), startup sama. Tanpa fitur ini `require('node:sqlite')` gagal dengan `Cannot find module`. CI menambah langkah clippy `--no-default-features`. **Sengaja tidak diperluas** ke `http2`/`ws`/`tls`/`zlib`/dll: manfaat per modul diperkirakan ~0,4 MiB RSS (RSS didominasi engine), sementara kopling antar modul (mis. `https` ke `tls`) membuat refactor besar dan berisiko. Ulangi hanya jika ada kebutuhan ukuran image nyata.
- [x] **9.b Allocator** — **diuji, tidak diadopsi.** `mimalloc` sebagai global allocator Rust (macOS M1, release, `hello.js` N=40 + server HTTP setelah 10 ribu request): startup tidak berubah, peak RSS `hello.js` 17,13 → 17,94 MiB (lebih buruk), idle server 18,7 → 19,9 MiB, setelah beban sama (63,0 vs 63,0 MiB). Penyebab: alokasi SpiderMonkey memakai `malloc` sistem, bukan allocator global Rust. Perubahan dibatalkan; jangan diulang kecuali allocator C ikut diganti.
- [x] **9.c Profil build kecil** — `[profile.release]`: `lto="thin"`, `codegen-units=1`, `strip=true`. Terukur (macOS M1, `hello.js`, N=40 bergantian, `wait4`): binary 51,1 MB → 41,6 MB (-18,5%), startup 33,84 → 33,48 ms (selisih di dalam noise), peak RSS 17,49 → 17,11 MiB (-2,2%). Kesimpulan: manfaat utama ke ukuran binary, RSS nyaris tidak berubah karena didominasi heap/engine SpiderMonkey. **`panic="abort"` sengaja tidak dipakai**: panic di satu task Tokio akan mematikan seluruh proses; butuh keputusan terpisah.
- [x] **9.j GC & heap tuning untuk memori** — **koreksi catatan awal:** klaim "RSS 97 MiB tidak turun / high-water heap" sebagian besar **artefak macOS** (halaman `malloc` yang sudah bebas tetap dihitung resident via `MADV_FREE`; `Physical footprint` dari `vmmap` hanya 33 MiB). Metrik yang dipakai sekarang: **RSS puncak (sampel 50 ms) + footprint**, bukan RSS akhir. Heap GC JS sendiri kecil (5,4 MiB saat RSS 97 MiB); penyebab puncak adalah memori `malloc` milik string/buffer JS yang menumpuk karena ambang GC terpicu-malloc (`JSGC_MALLOC_THRESHOLD_BASE`) default engine terlalu tinggi (hanya 1 major GC dalam 40 ribu request). Perbaikan: dengan tuner aktif (default) ambang diset **4 MiB** (`kod_tuner::DEFAULT_GC_MALLOC_THRESHOLD_MB`); `--tune off` membiarkan default engine; override via `RuntimeConfig.gc_malloc_threshold_mb` atau env `KOD_GC_MALLOC_THRESHOLD_MB`. Terukur (macOS M1, release, server HTTP POST 512 B/respons ~2 KB, concurrency 25, 15 ribu req x 3 run): beban ringan RSS puncak **75,5 → 40,4 MiB (-46%)**, throughput 7324 → 7329 req/s, p99 8,8 → 8,5 ms; heap hidup 400 ribu objek 141,5 → 107,1 MiB (-24%), throughput sama. Trade-off yang diketahui: churn buffer ekstrem (256 KB/req) dengan ambang 2 MiB turun 12% throughput dan ambang 1 MiB turun 49%, karena itu default 4 MiB (~-6% pada churn ekstrem tsb). Ukuran nursery maksimum (4 MiB) dan `mimalloc` (9.b) tidak berpengaruh. Diagnostik `__kod_gc`/`__kod_heap_stats` tersedia di balik feature `bench`. **Terverifikasi di Linux/cgroup (9.h):** puncak 78-82 -> 27-32 MiB.
- [x] **9.d Zero-copy & arena** — **dievaluasi, tidak diadopsi.** Percobaan: serahkan `Vec<u8>` Rust ke JS sebagai `ArrayBuffer` eksternal (`glue::NewExternalArrayBuffer`) tanpa `memcpy`, untuk body HTTP dan `fs.readFileSync` biner. Hasil (macOS M1, release, puncak RSS dari `wait4`): `readFileSync` 3x64 MiB **273,4 → 209,3 MiB (-23%)** — tetapi server HTTP dengan body POST 256 KiB x3000 **36,9 → 805,2 MiB** dan 4 MiB x500 **145,4 → 1265,2 MiB** (regresi 20x). Penyebab: memori ArrayBuffer eksternal **tidak dihitung sebagai tekanan GC**, sehingga sampah menumpuk sampai GC terpicu karena hal lain. `JS::AddAssociatedMemory` butuh pasangan `RemoveAssociatedMemory(obj, ...)` saat finalisasi, sedangkan callback free hanya menerima pointer data, jadi tidak ada cara yang sehat. Dibatalkan. **Jangan ulangi** memakai `NewExternalArrayBuffer` tanpa solusi akuntansi memori. Arena (`bumpalo`) tidak dikerjakan: alokasi per-request didominasi sisi JS, bukan Rust. Peluang kecil yang tersisa (tidak dikerjakan): baca file sinkron langsung ke `ArrayBuffer` milik JS (`NewArrayBuffer` lalu `read_exact`) agar tetap terhitung GC dan melewatkan `Vec` perantara.
- [ ] **9.e Ekstensi native: napi-rs first, N-API tetap didukung** — ekstensi resmi ditulis dengan **napi-rs** (keamanan memori Rust). Target kompatibilitas: addon napi-rs dan addon N-API C/C++ (`.node`) tetap bisa dimuat. Prasyarat: Fase 5 (keamanan memori N-API) selesai, dan tambahkan test yang memuat addon napi-rs sungguhan. Tidak ada ABI ekstensi baru khusus Kod.
- [ ] **9.f Single binary** — `kod compile app.ts` menghasilkan satu executable (runtime + aplikasi via `include_bytes!`) untuk image container `scratch`.
- [ ] **9.g Ekosistem crate** — evaluasi `tracing` (telemetri/log terstruktur), `simd-json`, I/O `io_uring` (`monoio`/`tokio-uring`, Linux), `rayon`. Hanya adopsi jika ada ukuran yang membuktikan manfaatnya.
- [x] **9.h Benchmark skenario container** (S2 selesai untuk Kod vs Node, 128 MiB/2 CPU/2000 rps, lihat `benchmarks/README.md` §2b; **temuan:** ambang GC 4 MiB memotong puncak 78-82 -> 27-47 MiB di Linux, tetapi di bawah beban Kod tidak lebih hemat dari Node (~26-27 MiB) dan p99 ~2x lebih tinggi; hanya menang saat idle 7,1 vs 10,8 MiB. Go/Bun belum diukur; tindak lanjut: variansi 47 MiB, gap p99, workload lain) — limit memori (mis. 128 MB), laju request tetap 2-5 ribu req/s (`wrk2`/`oha`, hindari coordinated omission), beberapa menit. Catat RSS puncak (VmHWM), p50/p99/p99.9, rasio error/503. Pembanding: Go, Node, Bun, Kod. Perpanjangan dari 8.4.
- [x] **9.i Framework Mutant (MVP)** — paket userland di `packages/mutant/` (bukan bagian `kod_core`), langsung di atas `node:http`, struktur `core/` (metadata, DI), `common/` (decorator, error), `http/` (router, aplikasi). Fitur: modul + DI berskop modul (`exports`), singleton, deteksi dependensi sirkular, controller + route + decorator parameter, guard, middleware, `@HttpCode`, error JSON, batas ukuran body. Dijaga 10 test (`kod test packages/mutant`, juga dijalankan dari `cargo test`). **Belum ada:** pipe/validasi, interceptor, exception filter, provider request-scoped/async, lifecycle hook, OpenAPI. Prasyarat yang dikerjakan sekaligus: dukungan decorator + `emitDecoratorMetadata` di transpiler TS (sebelumnya `@` adalah syntax error) dan perbaikan dua bug `Readable` yang membuat request menggantung bila listener `data`/`end` dipasang setelah `await` (kasus regresi dibandingkan dengan Node di `tests/compat/stream/late_listeners.js`).

---

## 5. Ringkasan Status Modul (untuk tabel README di 0.1)

| Area | Status jujur | Gap utama |
|---|---|---|
| Eksekusi JS/ESM/CJS/TS | partial | error ditelan, exit code salah (Fase 3) |
| `events`, `path` (POSIX) | mostly OK | listener exception, `path.win32` |
| `fs` | partial | async palsu, API hilang, Windows path |
| `buffer` | partial | banyak method & encoding hilang |
| `stream` | partial | backpressure salah |
| `http`/`https` | partial, **tidak aman** | DoS, injection, remoteAddress palsu |
| `http2` | experimental | tanpa batas buffer/flow control |
| `crypto` / WebCrypto | partial | sign/verify, keygen, scrypt, ECDH hilang |
| `child_process` | partial | injection Windows, deadlock spawnSync |
| `assert` | **tidak andal** | deepStrictEqual via JSON |
| N-API | experimental, **tidak aman** | type confusion, finalizer, ~65 fungsi hilang |
| package manager | experimental, **tidak aman** | tanpa verifikasi integritas |
| tuner | telemetri saja | heap limit & pool tidak diterapkan |
| Windows | experimental | path, `.cmd` injection, SO_REUSEADDR |

## Yang sudah baik (pertahankan)

Rooting GC di microtask/ESM; handle scope N-API benar-benar rooted; deteksi cgroup v1/v2; load shedder HTTP/1 benar-benar mengirim 503; transpile TS & bundler via AST oxc; crypto via RustCrypto (tanpa crypto buatan sendiri); TLS default aman (webpki roots, `rejectUnauthorized` true); SQLite prepared statement; tarball aman dari zip-slip dan lifecycle script tidak dijalankan; `path` POSIX port yang rapi; release workflow dengan checksum SHA-256 dan permission minimal; tidak ada secret ter-hardcode.

---

## 6. Temuan Baru

> Agen mencatat di sini masalah di luar task aktif. Jangan langsung dikerjakan.

- _(kosong)_
