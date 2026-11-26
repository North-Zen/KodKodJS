use clap::Parser;
use kod_core::{Runtime, RuntimeConfig};
use std::fs;
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(
    name = "kod",
    author = "North-Zen",
    version,
    about = "A JavaScript runtime built in Rust using SpiderMonkey (Firefox)"
)]
struct Cli {
    /// JavaScript file to execute
    #[arg(value_name = "SCRIPT")]
    script: Option<PathBuf>,

    /// Display live auto-tuning metrics
    #[arg(long, default_value_t = false)]
    stats: bool,

    /// Self-tuning concurrency mode: on | off
    #[arg(long, default_value = "on")]
    tune: String,

    /// Number of worker threads (default: auto based on available cores/cgroup)
    #[arg(long)]
    workers: Option<usize>,
}

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt::init();

    let args = Cli::parse();

    tracing::debug!("Starting KodKodJS runtime (pid: {})", std::process::id());

    let config = RuntimeConfig::default();
    let mut runtime = Runtime::new(config)?;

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
        println!("KodKodJS (SpiderMonkey engine)");
        println!("Usage: kod <script.js>");
    }

    Ok(())
}
