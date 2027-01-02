//! RobotRun's engine: discovery, filters, planning, execution, results, and the
//! UI-agnostic `Session` state machine with its `Engine` (ADR 0001).
//!
//! It runs on Linux and macOS, and on Windows for the desktop app. What differs
//! between them is in `sys` (ADR 0004).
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
mod sys;
pub mod tree;

// The unit tests share the integration tests' fake programs.
#[cfg(test)]
extern crate self as robotrun_core;
#[cfg(test)]
#[path = "../tests/common/mod.rs"]
mod fakes;
