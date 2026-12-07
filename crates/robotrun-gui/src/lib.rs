//! RobotRun's experimental GPUI desktop front-end (ADR 0001 §7, §9).
//! Product logic lives in `robotrun-core`; this crate maps clicks to core
//! `Command`s, routes `Effect`s and renders the `Session` with GPUI Kit
//! (`gpui-component`) widgets in a light or dark theme.
pub mod app;
pub mod assets;
pub mod bridge;
pub mod config;
pub mod console;
pub mod input;
pub mod log_view;
pub mod profiles;
pub mod project;
pub mod theme;
pub mod view_model;
