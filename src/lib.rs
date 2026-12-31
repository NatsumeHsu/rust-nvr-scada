pub mod config;
pub mod core;
pub mod scada;
pub mod storage;
pub mod web;
pub type Failure = Box<dyn std::error::Error + Send + Sync>;

#[cfg(feature = "nvr")]
pub mod nvr;
