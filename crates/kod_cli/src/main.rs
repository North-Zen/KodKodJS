use clap::{Parser, Subcommand};
use kod_core::{Runtime, RuntimeConfig};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Subcommand, Debug)]
enum Commands {
    /// Discover and run test files
    Test {
        /// Files or directories to search for tests (defaults to ".")
        #[arg(value_name = "PATH")]
        paths: Vec<PathBuf>,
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
    #[arg(long, default_value = "on")]
    tune: String,

    /// Number of worker processes (e.g. --workers 4 or --workers auto)
    #[arg(long, value_name = "COUNT", num_args = 0..=1, default_missing_value = "auto")]
    workers: Option<String>,
}

fn load_env_file(path: &Path) -> std::io::Result<()> {
    if !path.exists() {
        return Ok(());
    }
    let content = fs::read_to_string(path)?;
    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((key, val)) = line.split_once('=') {
            let key = key.trim();
            let mut val = val.trim();
            if (val.starts_with('"') && val.ends_with('"'))
                || (val.starts_with('\'') && val.ends_with('\''))
            {
                if val.len() >= 2 {
                    val = &val[1..val.len() - 1];
                }
            }
            if !key.is_empty() {
                std::env::set_var(key, val);
            }
        }
    }
    Ok(())
}

fn run_repl(mut runtime: Runtime) -> anyhow::Result<()> {
    const REPL_JS: &str = include_str!("../../../js/repl.js");
    let _ = runtime.execute_script(REPL_JS, "<repl>")?;
    Ok(())
}

fn get_worker_count(workers_opt: &Option<String>) -> usize {
    match workers_opt {
        None => 1,
        Some(val) if val.is_empty() || val == "auto" => {
            std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(1)
        }
        Some(val) => val.parse::<usize>().unwrap_or(1).max(1),
    }
}

fn run_master(worker_count: usize) -> anyhow::Result<()> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;

    rt.block_on(async move {
        let current_exe = std::env::current_exe()?;
        let args: Vec<String> = std::env::args().skip(1).collect();

        tracing::info!(
            "KodKodJS Master (pid: {}) clustering {} worker processes",
            std::process::id(),
            worker_count
        );

        let mut children = Vec::with_capacity(worker_count);
        for id in 0..worker_count {
            let child = tokio::process::Command::new(&current_exe)
                .args(&args)
                .env("KOD_WORKER_CHILD", "1")
                .env("KOD_WORKER_ID", id.to_string())
                .spawn()?;
            children.push(child);
        }

        #[cfg(unix)]
        let mut term_signal =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;

        tokio::select! {
            _ = tokio::signal::ctrl_c() => {
                tracing::debug!("Received SIGINT (Ctrl+C), stopping workers...");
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
            }
            _ = async {
                for child in &mut children {
                    let _ = child.wait().await;
                }
            } => {
                tracing::debug!("All workers have exited.");
                return Ok(());
            }
        }

        for mut child in children {
            let _ = child.kill().await;
            let _ = child.wait().await;
        }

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

    if total_failed > 0 || file_errors > 0 {
        std::process::exit(1);
    }
    Ok(())
}

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt::init();

    let args = Cli::parse();

    // 1. Handle .env loading
    if let Some(env_path) = &args.env_file {
        let _ = load_env_file(env_path);
    } else {
        let default_env = Path::new(".env");
        if default_env.exists() {
            let _ = load_env_file(default_env);
        }
    }

    let worker_count = get_worker_count(&args.workers);
    let is_child = std::env::var("KOD_WORKER_CHILD").is_ok();

    if worker_count > 1 && !is_child {
        return run_master(worker_count);
    }

    if let Some(Commands::Test { paths }) = &args.command {
        return run_tests(paths);
    }

    tracing::debug!("Starting KodKodJS runtime (pid: {})", std::process::id());

    let config = RuntimeConfig::default();
    let mut runtime = Runtime::new(config)?;

    if let Some(eval_code) = &args.eval {
        let result = runtime.execute_script(eval_code, "[eval]")?;
        tracing::debug!("Eval finished with result: {:?}", result);
        return Ok(());
    }

    if let Some(script_path) = &args.script {
        let filename = script_path.to_str().unwrap_or("script.js");

        let source = fs::read_to_string(script_path)?;
        let result = runtime.execute_script(&source, filename)?;

        tracing::debug!("Execution finished with result: {:?}", result);

        if args.stats {
            let metrics = kod_core::http::SUPERVISOR.metrics();
            println!("\n==================================================");
            println!("  KodKodJS Auto-Tuning Concurrency Telemetry");
            println!("==================================================");
            println!("Total HTTP Requests:       {}", metrics.total_requests);
            println!("Active Concurrent Sockets: {}", metrics.active_requests);
            println!("Rejected (Load Shedding):  {}", metrics.rejected_requests);
            println!("Event Loop Lag (EMA):      {:.2} ms", metrics.event_loop_lag_ms);
            println!("Event Loop Total Ticks:    {}", metrics.event_loop_ticks);
            println!("Container Heap Limit:      {} MB", metrics.heap_limit_bytes / (1024 * 1024));
            println!("==================================================");
        }
    } else {
        run_repl(runtime)?;
    }

    Ok(())
}
