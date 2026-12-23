//! Standalone observer projection; the native player uses ordinary app presentation.
mod client;
mod watch_art;
mod watch_gpu;
pub use client::run as run_observer;
