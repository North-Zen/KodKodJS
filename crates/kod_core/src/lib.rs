//! KodkodJS Core Runtime
//!
//! Provides SpiderMonkey isolate lifecycle management, JS execution context,
//! and event loop abstractions.

use thiserror::Error;

#[derive(Error, Debug)]
pub enum CoreError {
    #[error("JS execution error: {0}")]
    ExecutionFailed(String),

    #[error("Engine initialization error: {0}")]
    EngineInit(String),
}

pub struct RuntimeConfig {
    pub max_heap_bytes: Option<usize>,
    pub enable_jit: bool,
}

impl Default for RuntimeConfig {
    fn default() -> Self {
        Self {
            max_heap_bytes: None,
            enable_jit: true,
        }
    }
}

pub struct Runtime {
    config: RuntimeConfig,
}

impl Runtime {
    pub fn new(config: RuntimeConfig) -> Result<Self, CoreError> {
        tracing::debug!("Initializing SpiderMonkey runtime context");
        Ok(Self { config })
    }

    pub fn execute_script(&mut self, _source: &str, filename: &str) -> Result<(), CoreError> {
        tracing::debug!("Executing script '{}'", filename);
        // P0 Gate: SpiderMonkey JS context evaluation
        Ok(())
    }

    pub fn config(&self) -> &RuntimeConfig {
        &self.config
    }
}
