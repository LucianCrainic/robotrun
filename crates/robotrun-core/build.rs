//! Which build this is (`robotrun_core::build`): a release, or a development
//! build of a checkout.
//!
//! `ROBOTRUN_CHANNEL=release` or `=dev` says so; the release workflow sets
//! `release`. Unset, a build inside RobotRun's own git checkout is `dev` and
//! any other (a crates.io source, an unpacked tarball) is `release`. A dev
//! build also records the commit it was built from.
use std::{
    env,
    path::{Path, PathBuf},
    process::Command,
};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=ROBOTRUN_CHANNEL");
    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("set by cargo"));
    // crates/robotrun-core → the workspace root, when this is the checkout.
    let root = manifest.join("../..");
    let checkout = root.join(".git").exists() && root.join("crates/robotrun-core").is_dir();

    let channel = match env::var("ROBOTRUN_CHANNEL").as_deref() {
        Ok("release") => "release",
        Ok("dev") => "dev",
        Ok(other) => panic!("ROBOTRUN_CHANNEL must be 'release' or 'dev', not {other:?}"),
        Err(_) if checkout => "dev",
        Err(_) => "release",
    };
    let commit = if checkout { commit(&root) } else { None };

    let version = env::var("CARGO_PKG_VERSION").expect("set by cargo");
    let label = match (channel, &commit) {
        ("release", _) => version,
        (_, Some(commit)) => format!("{version}-dev+{commit}"),
        (_, None) => format!("{version}-dev"),
    };
    println!("cargo:rustc-env=ROBOTRUN_CHANNEL={channel}");
    println!(
        "cargo:rustc-env=ROBOTRUN_COMMIT={}",
        commit.unwrap_or_default()
    );
    println!("cargo:rustc-env=ROBOTRUN_VERSION_LABEL={label}");
}

/// The short hash of `HEAD`, and the files to watch so a new commit or a
/// checkout of another branch rebuilds with the new hash.
fn commit(root: &Path) -> Option<String> {
    let git = |args: &[&str]| -> Option<String> {
        let output = Command::new("git")
            .arg("-C")
            .arg(root)
            .args(args)
            .output()
            .ok()?;
        let text = String::from_utf8(output.stdout).ok()?;
        (output.status.success() && !text.trim().is_empty()).then(|| text.trim().to_owned())
    };
    // A linked worktree has its own HEAD but shares the refs.
    let git_dir = root.join(git(&["rev-parse", "--git-dir"])?);
    let common_dir = root.join(git(&["rev-parse", "--git-common-dir"])?);
    println!("cargo:rerun-if-changed={}", git_dir.join("HEAD").display());
    println!(
        "cargo:rerun-if-changed={}",
        common_dir.join("packed-refs").display()
    );
    if let Some(branch) = git(&["symbolic-ref", "-q", "HEAD"]) {
        println!(
            "cargo:rerun-if-changed={}",
            common_dir.join(branch).display()
        );
    }
    git(&["rev-parse", "--short=7", "HEAD"])
}
