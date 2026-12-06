//! RobotRun's experimental GPUI desktop front-end (ADR 0001 §7, §9).
//! Product logic lives in `robotrun-core`; this crate maps clicks to core
//! `Command`s, routes `Effect`s and renders the `Session`.
pub mod app;
pub mod bridge;
pub mod input;
pub mod view_model;
