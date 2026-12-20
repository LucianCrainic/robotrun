# Releasing

The terminal UI (`robotrun`, with robotrun-core linked in) is released by
`.github/workflows/release-tui.yml`. It reads the version from
`[workspace.package]` in `Cargo.toml`, and its `tui-vX.Y.Z` tag must match it.
The release has static Linux (musl) and macOS binaries for x86_64 and
aarch64, plus `install.sh` and `SHA256SUMS`. A tag with a `-`
(`tui-v0.3.0-rc.1`) becomes a pre-release, which `install.sh` skips unless
asked for with `--version`.

The desktop app (`robotrun-desktop`) has no release workflow yet; build it
locally with `packaging/desktop/build.sh` (see its
[README](../crates/robotrun-desktop/README.md)).

## Cutting a release

1. Work on a `release/X.Y.Z` branch. Every push to `release/**` runs the
   release workflow as a dry run: it builds every package and keeps them as
   workflow artifacts, and publishes nothing. Download them from the run to
   try them.
2. Set `version` in `[workspace.package]` and the `robotrun-core` dependency
   version in `crates/robotrun-cli/Cargo.toml`.
3. Tag the commit and push the tag:

   ```sh
   git tag tui-v0.2.0 && git push origin tui-v0.2.0
   ```

   The workflow runs CI first, checks the tag against `Cargo.toml`, builds,
   and creates the GitHub release with notes since the previous tag.
4. Merge the release branch into `develop`; the install command fetches
   `install.sh` from there.

## Optional settings

| Setting | Kind | Effect |
|---|---|---|
| `PUBLISH_CRATES` = `true` | variable | the release also publishes `robotrun-core` and `robotrun` to crates.io (versions already there are skipped) |
| `CARGO_REGISTRY_TOKEN` | secret | crates.io token for the above |

Windows builds and tests are paused: CI runs on Linux and macOS only.
