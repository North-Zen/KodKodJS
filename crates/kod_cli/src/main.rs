use clap::Parser;
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(
    name = "kod",
    author = "North-Zen",
    version,
    about = "Self-Tuning JavaScript Runtime powered by SpiderMonkey and Rust"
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

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt::init();

    let args = Cli::parse();

    tracing::info!("Starting KodkodJS runtime (pid: {})", std::process::id());

    if let Some(script) = &args.script {
        println!("Running: {}", script.display());
        // Core initialization & script execution will be hooked here
    } else {
        println!("KodkodJS REPL (interactive mode)");
        println!("Type .exit to quit");
    }

    Ok(())
}
