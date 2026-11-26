//! Node.js API Compatibility Layer
//!
//! Exposes built-in modules (`node:*`) and implements Node-API (N-API)
//! for ABI-compatible native addons.

pub mod napi;
pub mod node_modules;

pub use napi::NapiEnv;
