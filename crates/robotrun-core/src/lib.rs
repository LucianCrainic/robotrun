//! RobotRun's engine: discovery, filters, planning, execution, results, and the
//! UI-agnostic `Session` state machine with its `Engine` (ADR 0001).
//!
//! RobotRun runs on macOS and Linux only: process groups, signals and the
//! password database are used directly.
#[cfg(not(unix))]
compile_error!("RobotRun supports macOS and Linux only");
pub mod build;
pub mod child_env;
pub mod config;
pub mod dirs;
pub mod discovery;
pub mod engine;
pub mod environments;
pub mod execution;
pub mod filter;
pub mod history;
pub mod model;
pub mod overrides;
pub mod protocol;
pub mod robot_options;
pub mod session;
pub mod startup;
pub mod state;
pub mod syntax;
pub mod tree;
