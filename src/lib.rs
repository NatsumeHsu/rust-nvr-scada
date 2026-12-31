pub mod config;
pub mod core;
pub mod storage;
pub mod web;
pub type Failure = Box<dyn std::error::Error + Send + Sync>;
