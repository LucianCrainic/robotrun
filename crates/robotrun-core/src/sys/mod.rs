//! What differs between operating systems (ADR 0004): processes, file
//! protection, the account's home and the console's encoding. Each system's
//! file offers the same functions; nothing else in core calls one directly.
//! Differences in names and places only (`bin` or `Scripts`) stay where they
//! are used, behind `cfg!`.
#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub(crate) use unix::*;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::*;

#[cfg(not(any(unix, windows)))]
compile_error!("RobotRun supports Linux, macOS and Windows only");
