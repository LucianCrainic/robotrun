//! RobotRun's engine: discovery, filters, planning, execution, results, and the
//! UI-agnostic `Session` state machine with its `Engine` (ADR 0001).
pub mod config;
pub mod discovery;
pub mod engine;
pub mod execution;
pub mod filter;
pub mod model;
pub mod protocol;
pub mod session;
pub mod startup;
pub mod syntax;
pub mod tree;
