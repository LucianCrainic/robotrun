# Releasing

The terminal UI and the desktop app are released separately, each with
robotrun-core linked in. Both read the version from `[workspace.package]` in
`Cargo.toml`, and their tags must match it.

| Product | Tag | Workflow | Assets |
|---|---|---|---|
| Terminal UI (`robotrun`) | `tui-vX.Y.Z` | `.github/workflows/release-tui.yml` | static Linux (musl) and macOS binaries for x86_64 and aarch64 |
| Desktop app (`robotrun-gui`) | `gui-vX.Y.Z` | `.github/workflows/release-gui.yml` | universal macOS `.dmg` and `.app` archive, Linux x86_64 and aarch64 archives |

Every release also carries `install.sh` and `SHA256SUMS`. A tag with a `-`
(`tui-v0.3.0-rc.1`) becomes a pre-release, which `install.sh` skips unless
asked for with `--version`.

## Cutting a release

1. Work on a `release/X.Y.Z` branch. Every push to `release/**` runs both
   release workflows as a dry run: they build every package and keep them as
   workflow artifacts, and publish nothing. Download them from the run to try
   them.
2. Set `version` in `[workspace.package]` and the `robotrun-core` dependency
   version in `crates/robotrun-cli/Cargo.toml`.
3. Tag the commit and push the tag:

   ```sh
   git tag tui-v0.2.0 && git push origin tui-v0.2.0
   git tag gui-v0.2.0 && git push origin gui-v0.2.0
   ```

   The workflow runs CI first, checks the tag against `Cargo.toml`, builds,
   and creates the GitHub release with notes since the previous tag of the
   same product.
4. Merge the release branch into `develop`; README's install command fetches
   `install.sh` from there.

## Optional settings

| Setting | Kind | Effect |
|---|---|---|
| `PUBLISH_CRATES` = `true` | variable | the TUI release also publishes `robotrun-core` and `robotrun` to crates.io (versions already there are skipped) |
| `CARGO_REGISTRY_TOKEN` | secret | crates.io token for the above |
| `MACOS_CERTIFICATE_P12`, `MACOS_CERTIFICATE_PASSWORD`, `MACOS_SIGNING_IDENTITY` | secrets | sign RobotRun.app with a Developer ID (base64 `.p12`); without them it is signed ad-hoc |
| `APPLE_ID`, `APPLE_TEAM_ID`, `APPLE_APP_PASSWORD` | secrets | notarize and staple the `.dmg` and the app (needs the signing secrets) |

Without a Developer ID, macOS refuses to open a `.dmg` copy downloaded with a
browser until the user clears the quarantine flag. `install.sh` downloads with
curl, which sets no such flag, so it works either way.

## Building packages locally

```sh
cargo build --release -p robotrun-gui
packaging/macos/package.sh target/release/robotrun-gui 0.2.0 dist
```

Windows builds and tests are paused: CI runs on Linux and macOS only.
