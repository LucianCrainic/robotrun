//! What build of RobotRun this is, so every front-end can show it: the
//! version, and whether it is a release or a development build of a checkout
//! (set by `build.rs` from `ROBOTRUN_CHANNEL` and git).

/// A release, or a development build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    Release,
    Dev,
}

impl Channel {
    pub const fn as_str(self) -> &'static str {
        match self {
            Channel::Release => "release",
            Channel::Dev => "dev",
        }
    }
}

/// The workspace version, e.g. `0.2.0`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The channel this binary was built for.
pub const CHANNEL: Channel = match env!("ROBOTRUN_CHANNEL").as_bytes() {
    b"release" => Channel::Release,
    _ => Channel::Dev,
};

/// The short commit a build of a checkout was made from; empty otherwise.
pub const COMMIT: &str = env!("ROBOTRUN_COMMIT");

/// The version as shown to people: `0.2.0` for a release, `0.2.0-dev+1411dd7`
/// for a development build, so a report names the exact build.
pub const VERSION_LABEL: &str = env!("ROBOTRUN_VERSION_LABEL");

pub const fn is_dev() -> bool {
    matches!(CHANNEL, Channel::Dev)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_label_starts_with_the_version_and_names_a_dev_build() {
        assert!(VERSION_LABEL.starts_with(VERSION));
        assert_eq!(VERSION_LABEL.contains("-dev"), is_dev());
        if is_dev() && !COMMIT.is_empty() {
            assert!(VERSION_LABEL.ends_with(&format!("+{COMMIT}")));
        }
        if !is_dev() {
            assert_eq!(VERSION_LABEL, VERSION);
        }
    }
}
