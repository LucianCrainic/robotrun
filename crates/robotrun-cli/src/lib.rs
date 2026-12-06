pub mod app;
pub mod cli;
pub mod ui;
// Transitional (ADR 0001 §5): keeps `crate::config` etc. resolving until Phase 4.
pub use robotrun_core::{config, discovery, execution, filter, model};
