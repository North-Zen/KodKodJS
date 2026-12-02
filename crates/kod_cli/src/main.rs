use clap::{Parser, Subcommand, ValueEnum};
use kod_core::{Runtime, RuntimeConfig};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

#[derive(Subcommand, Debug)]
enum Commands {
    /// Discover and run test files
    Test {
        /// Files or directories to search for tests (defaults to ".")
        #[arg(value_name = "PATH")]
        paths: Vec<PathBuf>,
        /// Watch for file changes and re-run tests automatically
        #[arg(long, default_value_t = false)]
        watch: bool,
    },
    /// Bundle a JS/TS entry file and its dependencies into a single file
    Build {
        /// Entry JavaScript or TypeScript file
        #[arg(value_name = "ENTRY")]
        entry: PathBuf,
        /// Write bundled output to a file (defaults to stdout)
        #[arg(long, value_name = "FILE")]
        outfile: Option<PathBuf>,
        /// Write bundled output to a directory
        #[arg(long, value_name = "DIR")]
        outdir: Option<PathBuf>,
        /// Minify the output bundle
        #[arg(long, default_value_t = false)]
        minify: bool,
    },
    /// Install dependencies from package.json
    #[command(alias = "i")]
    Install,
    /// Add and install one or more npm packages
    Add {
        /// Package names (optionally with @version range)
        #[arg(value_name = "PKG", required = true)]
        packages: Vec<String>,
        /// Save to devDependencies instead of dependencies
        #[arg(long = "dev", short = 'D', default_value_t = false)]
        dev: bool,
    },
}

#[derive(Parser, Debug)]
#[command(
    name = "kod",
    author = "North-Zen",
    version,
    about = "A JavaScript runtime built in Rust using SpiderMonkey (Firefox)"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,

    /// JavaScript or TypeScript file to execute
    #[arg(value_name = "SCRIPT")]
    script: Option<PathBuf>,

    /// Evaluate inline JavaScript code
    #[arg(short = 'e', long = "eval", value_name = "CODE")]
    eval: Option<String>,

    /// Path to an environment file to load
    #[arg(long = "env-file", value_name = "FILE")]
    env_file: Option<PathBuf>,

    /// Display live auto-tuning metrics
    #[arg(long, default_value_t = false)]
    stats: bool,

    /// Self-tuning concurrency mode: on | off
    #[arg(long, value_enum, default_value_t = TuneMode::On)]
    tune: TuneMode,

    /// Number of worker processes (e.g. --workers 4 or --workers auto)
    #[arg(
        long,
        value_name = "COUNT",
        num_args = 0..=1,
        default_missing_value = "auto",
        value_parser = parse_workers_arg
    )]
    workers: Option<WorkersArg>,

    /// Watch for file changes and restart automatically
    #[arg(long, default_value_t = false)]
    watch: bool,
}

#[derive(ValueEnum, Debug, Clone, Copy, PartialEq, Eq)]
enum TuneMode {
    On,
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WorkersArg {
    Auto,
    Count(usize),
}

fn parse_workers_arg(raw: &str) -> Result<WorkersArg, String> {
    if raw.eq_ignore_ascii_case("auto") {
        return Ok(WorkersArg::Auto);
    }
    let count: usize = raw.parse().map_err(|_| {
        format!(
            "invalid value '{}' for '--workers <COUNT>': expected a positive integer or 'auto'",
            raw
        )
    })?;
    if count == 0 {
        return Err("invalid value '0' for '--workers <COUNT>': must be >= 1".to_string());
    }
    Ok(WorkersArg::Count(count))
}

fn script_path_to_utf8_str(path: &Path) -> anyhow::Result<&str> {
    path.to_str()
        .ok_or_else(|| anyhow::anyhow!("Script path '{}' is not valid UTF-8", path.display()))
}

fn load_env_file(path: &Path) -> std::io::Result<()> {
    let content = fs::read_to_string(path)?;
    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((key, val)) = line.split_once('=') {
            let key = key.trim();
            let mut val = val.trim();
            if val.len() >= 2
                && ((val.starts_with('"') && val.ends_with('"'))
                    || (val.starts_with('\'') && val.ends_with('\'')))
            {
                val = &val[1..val.len() - 1];
            }
            if !key.is_empty() {
                std::env::set_var(key, val);
            }
        }
    }
    Ok(())
}

fn finish_cli_script(
    runtime: Runtime,
    res: Result<kod_core::JsResult, kod_core::CoreError>,
) -> anyhow::Result<kod_core::JsResult> {
    drop(runtime);
    match res {
        Ok(val) => Ok(val),
        Err(kod_core::CoreError::ProcessExit(code)) => std::process::exit(code),
        Err(e) => Err(e.into()),
    }
}

fn run_repl(mut runtime: Runtime) -> anyhow::Result<()> {
    const REPL_JS: &str = include_str!("../../../js/repl.js");
    let res = runtime.execute_script(REPL_JS, "<repl>");
    let _ = finish_cli_script(runtime, res)?;
    Ok(())
}

fn get_worker_count(workers_opt: Option<WorkersArg>) -> usize {
    match workers_opt {
        None => 1,
        Some(WorkersArg::Auto) => std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1),
        Some(WorkersArg::Count(n)) => n.max(1),
    }
}

fn configured_shutdown_timeout() -> std::time::Duration {
    let ms = std::env::var("KOD_SHUTDOWN_TIMEOUT_MS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(5000);
    std::time::Duration::from_millis(ms)
}

async fn terminate_child_gracefully(
    child: &mut tokio::process::Child,
    grace: std::time::Duration,
) -> std::io::Result<std::process::ExitStatus> {
    #[cfg(unix)]
    {
        const SIGTERM: i32 = 15;
        if let Some(pid) = child.id() {
            extern "C" {
                fn kill(pid: i32, sig: i32) -> i32;
            }
            // SAFETY: `child` has not been reaped yet by this supervisor task, so `pid` is live.
            let _ = unsafe { kill(pid as i32, SIGTERM) };
        }
        match tokio::time::timeout(grace, child.wait()).await {
            Ok(res) => res,
            Err(_) => {
                let _ = child.kill().await;
                child.wait().await
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = grace;
        let _ = child.kill().await;
        child.wait().await
    }
}

fn run_master(worker_count: usize) -> anyhow::Result<()> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;

    rt.block_on(async move {
        let current_exe = std::env::current_exe()?;
        let args: Vec<String> = std::env::args().skip(1).collect();
        let shutdown_timeout = configured_shutdown_timeout();

        tracing::info!(
            "KodKodJS Master (pid: {}) clustering {} worker processes",
            std::process::id(),
            worker_count
        );

        let (stop_tx, stop_rx) = tokio::sync::watch::channel::<Option<std::time::Duration>>(None);
        let (exit_tx, mut exit_rx) = tokio::sync::mpsc::channel::<(
            usize,
            std::io::Result<std::process::ExitStatus>,
        )>(worker_count.max(1));

        let mut handles = Vec::with_capacity(worker_count);
        for id in 0..worker_count {
            let mut child = tokio::process::Command::new(&current_exe)
                .args(&args)
                .env("KOD_WORKER_CHILD", "1")
                .env("KOD_WORKER_ID", id.to_string())
                .spawn()?;
            let mut worker_stop_rx = stop_rx.clone();
            let worker_exit_tx = exit_tx.clone();
            let handle = tokio::spawn(async move {
                let wait_stop = async {
                    let _ = worker_stop_rx.wait_for(|v| v.is_some()).await;
                    *worker_stop_rx.borrow()
                };
                let res = tokio::select! {
                    res = child.wait() => res,
                    grace = wait_stop => {
                        terminate_child_gracefully(
                            &mut child,
                            grace.unwrap_or(std::time::Duration::from_millis(5000)),
                        ).await
                    }
                };
                let _ = worker_exit_tx.send((id, res)).await;
            });
            handles.push(handle);
        }
        drop(exit_tx);

        #[cfg(unix)]
        let mut term_signal =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;

        let mut remaining = worker_count;
        let mut first_failure: Option<i32> = None;

        while remaining > 0 {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {
                    tracing::debug!("Received SIGINT (Ctrl+C), stopping workers...");
                    let _ = stop_tx.send(Some(shutdown_timeout));
                    break;
                }
                _ = async {
                    #[cfg(unix)]
                    {
                        term_signal.recv().await;
                    }
                    #[cfg(not(unix))]
                    {
                        std::future::pending::<()>().await;
                    }
                } => {
                    tracing::debug!("Received termination signal, stopping workers...");
                    let _ = stop_tx.send(Some(shutdown_timeout));
                    break;
                }
                maybe_exit = exit_rx.recv() => {
                    let Some((id, res)) = maybe_exit else {
                        break;
                    };
                    remaining -= 1;
                    match res {
                        Ok(status) if status.success() => {}
                        Ok(status) => {
                            let code = status.code().unwrap_or(1);
                            tracing::error!("Worker {} exited with status {}", id, code);
                            first_failure = Some(code);
                            let _ = stop_tx.send(Some(shutdown_timeout));
                            break;
                        }
                        Err(err) => {
                            tracing::error!("Failed waiting for worker {}: {}", id, err);
                            first_failure = Some(1);
                            let _ = stop_tx.send(Some(shutdown_timeout));
                            break;
                        }
                    }
                }
            }
        }

        for handle in handles {
            let _ = handle.await;
        }

        if let Some(code) = first_failure {
            anyhow::bail!("Worker process exited with non-zero status ({})", code);
        }
        tracing::debug!("All workers exited cleanly.");
        Ok(())
    })
}

fn is_test_file(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    const EXTS: &[&str] = &[".js", ".mjs", ".cjs", ".ts", ".mts", ".tsx"];
    EXTS.iter().any(|ext| {
        if let Some(stem) = name.strip_suffix(ext) {
            stem.ends_with(".test") || stem.ends_with(".spec")
        } else {
            false
        }
    })
}

fn collect_test_files(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let file_name = entry.file_name();
        let name = file_name.to_string_lossy();
        if path.is_dir() {
            if name == "node_modules" || name == "target" || name.starts_with('.') {
                continue;
            }
            collect_test_files(&path, out)?;
        } else if path.is_file() && is_test_file(&path) {
            out.push(path);
        }
    }
    Ok(())
}

fn run_tests(paths: &[PathBuf]) -> anyhow::Result<()> {
    let search_paths = if paths.is_empty() {
        vec![PathBuf::from(".")]
    } else {
        paths.to_vec()
    };

    let mut test_files = Vec::new();
    for p in &search_paths {
        if p.is_file() {
            test_files.push(p.clone());
        } else if p.is_dir() {
            collect_test_files(p, &mut test_files)?;
        } else {
            eprintln!("Test path not found: {}", p.display());
            std::process::exit(1);
        }
    }
    test_files.sort();
    test_files.dedup();

    if test_files.is_empty() {
        println!("No test files found.");
        return Ok(());
    }

    std::env::set_var("KOD_TEST_RUNNER", "1");
    let mut runtime = Runtime::new(RuntimeConfig::default())?;

    let suite_start = Instant::now();
    let mut total_passed = 0usize;
    let mut total_failed = 0usize;
    let mut total_skipped = 0usize;
    let mut file_errors = 0usize;

    for file in &test_files {
        let filename = file.to_string_lossy().into_owned();
        println!("\n{}:", filename);
        let _ = kod_core::take_last_test_counts();

        let source = match fs::read_to_string(file) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("  ✗ Failed to read {}: {}", filename, e);
                file_errors += 1;
                continue;
            }
        };

        if let Err(e) = runtime.execute_script(&source, &filename) {
            if let kod_core::CoreError::ProcessExit(code) = e {
                drop(runtime);
                std::process::exit(code);
            }
            eprintln!("  ✗ Execution error in {}: {}", filename, e);
            file_errors += 1;
            continue;
        }

        if let Some((passed, failed, skipped)) = kod_core::take_last_test_counts() {
            total_passed += passed;
            total_failed += failed;
            total_skipped += skipped;
        }
    }

    let elapsed_ms = suite_start.elapsed().as_secs_f64() * 1000.0;
    let total_tests = total_passed + total_failed + total_skipped;
    println!(
        "\nRan {} test(s) across {} file(s): {} passed, {} failed, {} skipped ({:.2}ms)",
        total_tests,
        test_files.len(),
        total_passed,
        total_failed,
        total_skipped,
        elapsed_ms
    );

    drop(runtime);
    if total_failed > 0 || file_errors > 0 {
        std::process::exit(1);
    }
    Ok(())
}

const WATCH_EXTENSIONS: &[&str] = &["js", "ts", "tsx", "mts", "cts", "mjs", "cjs", "json"];
const WATCH_SKIP_DIRS: &[&str] = &["node_modules", "target", ".git", "dist"];

fn is_watched_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| {
            let lower = e.to_ascii_lowercase();
            WATCH_EXTENSIONS.contains(&lower.as_str())
        })
        .unwrap_or(false)
}

fn collect_dir_mtimes(dir: &Path, out: &mut HashMap<PathBuf, SystemTime>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if path.is_dir() {
            if WATCH_SKIP_DIRS.contains(&name_str.as_ref()) || name_str.starts_with('.') {
                continue;
            }
            collect_dir_mtimes(&path, out);
        } else if path.is_file() && is_watched_file(&path) {
            if let Ok(mtime) = entry.metadata().and_then(|m| m.modified()) {
                out.insert(path, mtime);
            }
        }
    }
}

fn collect_watched_mtimes(roots: &[PathBuf]) -> HashMap<PathBuf, SystemTime> {
    let mut out = HashMap::new();
    for root in roots {
        if root.is_file() {
            if let Ok(mtime) = fs::metadata(root).and_then(|m| m.modified()) {
                out.insert(root.clone(), mtime);
            }
        } else if root.is_dir() {
            collect_dir_mtimes(root, &mut out);
        }
    }
    out
}

fn detect_mtime_change(
    prev: &HashMap<PathBuf, SystemTime>,
    curr: &HashMap<PathBuf, SystemTime>,
) -> Option<PathBuf> {
    for (path, mtime) in curr {
        match prev.get(path) {
            Some(old_mtime) if old_mtime == mtime => {}
            _ => return Some(path.clone()),
        }
    }
    for path in prev.keys() {
        if !curr.contains_key(path) {
            return Some(path.clone());
        }
    }
    None
}

fn run_watch_loop(watch_roots: Vec<PathBuf>, child_args: Vec<String>) -> anyhow::Result<()> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;

    rt.block_on(async move {
        let exe = std::env::current_exe()?;
        let mut mtimes = collect_watched_mtimes(&watch_roots);

        let mut child = tokio::process::Command::new(&exe)
            .args(&child_args)
            .spawn()?;
        let mut child_exited = false;

        let mut ticker = tokio::time::interval(Duration::from_millis(250));
        ticker.tick().await;

        #[cfg(unix)]
        let mut term_signal =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;

        loop {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {
                    if !child_exited {
                        let _ = child.kill().await;
                        let _ = child.wait().await;
                    }
                    break;
                }
                _ = async {
                    #[cfg(unix)]
                    {
                        term_signal.recv().await;
                    }
                    #[cfg(not(unix))]
                    {
                        std::future::pending::<()>().await;
                    }
                } => {
                    if !child_exited {
                        let _ = child.kill().await;
                        let _ = child.wait().await;
                    }
                    break;
                }
                _ = child.wait(), if !child_exited => {
                    child_exited = true;
                }
                _ = ticker.tick() => {
                    let new_mtimes = collect_watched_mtimes(&watch_roots);
                    if let Some(changed) = detect_mtime_change(&mtimes, &new_mtimes) {
                        mtimes = new_mtimes;
                        println!("[kod] File changed: {}, restarting...", changed.display());
                        if !child_exited {
                            let _ = child.kill().await;
                            let _ = child.wait().await;
                        }
                        child = tokio::process::Command::new(&exe)
                            .args(&child_args)
                            .spawn()?;
                        child_exited = false;
                    }
                }
            }
        }

        Ok(())
    })
}

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt::init();

    let args = Cli::parse();

    if let Some(Commands::Test { paths, watch: true }) = &args.command {
        let watch_roots = if paths.is_empty() {
            vec![PathBuf::from(".")]
        } else {
            paths.clone()
        };
        let child_args: Vec<String> = std::env::args()
            .skip(1)
            .filter(|a| a != "--watch")
            .collect();
        return run_watch_loop(watch_roots, child_args);
    }

    if args.watch && args.command.is_none() {
        let Some(script_path) = &args.script else {
            eprintln!("--watch requires a script path (e.g. `kod --watch app.ts`)");
            std::process::exit(1);
        };
        let watch_dir = script_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();
        let watch_roots = vec![watch_dir, script_path.clone()];
        let child_args: Vec<String> = std::env::args()
            .skip(1)
            .filter(|a| a != "--watch")
            .collect();
        return run_watch_loop(watch_roots, child_args);
    }

    // 1. Handle .env loading
    if let Some(env_path) = &args.env_file {
        load_env_file(env_path).map_err(|e| {
            anyhow::anyhow!("Failed to load env file '{}': {}", env_path.display(), e)
        })?;
    } else {
        let default_env = Path::new(".env");
        if default_env.exists() {
            load_env_file(default_env).map_err(|e| {
                anyhow::anyhow!(
                    "Failed to load default env file '{}': {}",
                    default_env.display(),
                    e
                )
            })?;
        }
    }

    let worker_count = get_worker_count(args.workers);
    let is_child = std::env::var("KOD_WORKER_CHILD").is_ok();

    if worker_count > 1 && !is_child {
        return run_master(worker_count);
    }

    match &args.command {
        Some(Commands::Test { paths, .. }) => {
            return run_tests(paths);
        }
        Some(Commands::Build {
            entry,
            outfile,
            outdir,
            minify,
        }) => {
            let start = Instant::now();
            let opts = kod_core::bundler::BundleOptions {
                entry: entry.clone(),
                outfile: outfile.clone(),
                outdir: outdir.clone(),
                minify: *minify,
            };
            match kod_core::bundler::build(&opts) {
                Ok((code, Some(out_path))) => {
                    eprintln!(
                        "Bundled {} ({} bytes) in {:.2}ms",
                        out_path.display(),
                        code.len(),
                        start.elapsed().as_secs_f64() * 1000.0
                    );
                }
                Ok((code, None)) => {
                    print!("{}", code);
                }
                Err(e) => {
                    eprintln!("Build failed: {}", e);
                    std::process::exit(1);
                }
            }
            return Ok(());
        }
        Some(Commands::Install) => {
            let cwd = std::env::current_dir()?;
            let start = Instant::now();
            match kod_core::pkg::install_from_package_json(&cwd) {
                Ok(installed) => {
                    println!(
                        "Installed {} package(s) in {:.2}ms",
                        installed.len(),
                        start.elapsed().as_secs_f64() * 1000.0
                    );
                    for (name, ver) in installed {
                        println!("  + {}@{}", name, ver);
                    }
                }
                Err(e) => {
                    eprintln!("Install failed: {}", e);
                    std::process::exit(1);
                }
            }
            return Ok(());
        }
        Some(Commands::Add { packages, dev }) => {
            let cwd = std::env::current_dir()?;
            let start = Instant::now();
            match kod_core::pkg::add_packages(&cwd, packages, *dev) {
                Ok(installed) => {
                    println!(
                        "Added {} package(s) in {:.2}ms",
                        installed.len(),
                        start.elapsed().as_secs_f64() * 1000.0
                    );
                    for (name, ver) in installed {
                        println!("  + {}@{}", name, ver);
                    }
                }
                Err(e) => {
                    eprintln!("Add failed: {}", e);
                    std::process::exit(1);
                }
            }
            return Ok(());
        }
        None => {}
    }

    tracing::debug!("Starting KodKodJS runtime (pid: {})", std::process::id());

    let config = RuntimeConfig {
        enable_tuner: args.tune == TuneMode::On,
        ..RuntimeConfig::default()
    };
    let mut runtime = Runtime::new(config)?;

    if let Some(eval_code) = &args.eval {
        let res = runtime.execute_script(eval_code, "[eval]");
        let result = finish_cli_script(runtime, res)?;
        tracing::debug!("Eval finished with result: {:?}", result);
        return Ok(());
    }

    if let Some(script_path) = &args.script {
        let filename = script_path_to_utf8_str(script_path)?;

        let source = fs::read_to_string(script_path)?;
        let res = runtime.execute_script(&source, filename);
        if args.stats {
            let result = match res {
                Ok(result) => result,
                Err(kod_core::CoreError::ProcessExit(code)) => {
                    drop(runtime);
                    std::process::exit(code);
                }
                Err(e) => {
                    drop(runtime);
                    return Err(e.into());
                }
            };
            tracing::debug!("Execution finished with result: {:?}", result);
            let metrics = runtime.tuner_metrics();
            println!("\n==================================================");
            println!("  KodKodJS Auto-Tuning Concurrency Telemetry");
            println!("==================================================");
            println!("Total HTTP Requests:       {}", metrics.total_requests);
            println!("Active Concurrent Sockets: {}", metrics.active_requests);
            println!("Rejected (Load Shedding):  {}", metrics.rejected_requests);
            println!(
                "Event Loop Lag (EMA):      {:.2} ms",
                metrics.event_loop_lag_ms
            );
            println!("Event Loop Total Ticks:    {}", metrics.event_loop_ticks);
            println!(
                "Container Heap Limit:      {} MB",
                metrics.heap_limit_bytes / (1024 * 1024)
            );
            println!("==================================================");
        } else {
            let result = finish_cli_script(runtime, res)?;
            tracing::debug!("Execution finished with result: {:?}", result);
        }
    } else {
        run_repl(runtime)?;
    }

    Ok(())
}
