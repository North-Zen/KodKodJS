use clap::Parser;
use kod_core::{Runtime, RuntimeConfig};
use std::fs;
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

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt::init();

    let args = Cli::parse();

    tracing::debug!("Starting KodKodJS runtime (pid: {})", std::process::id());

    let config = RuntimeConfig::default();
    let mut runtime = Runtime::new(config)?;

    if let Some(script_path) = &args.script {
        let filename = script_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("script.js");

        let source = fs::read_to_string(script_path)?;
        let result = runtime.execute_script(&source, filename)?;

        tracing::debug!("Execution finished with result: {:?}", result);
    } else {
        println!("KodKodJS (SpiderMonkey engine)");
        println!("Usage: kod <script.js>");
    }

    Ok(())
}
