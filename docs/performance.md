# Measured performance

Measured on 2026-12-02 with an Apple M4, macOS arm64, Rust 1.93.1 and the optimized release profile. The generated dataset has 100 tests per suite, static tags and one BuiltIn keyword per test. These are local measurements, not guarantees for other projects or filesystems.

| Tests | Discovery | Cached refresh | Boolean query | App + first frame | Headless startup | Peak CLI RSS |
|---:|---:|---:|---:|---:|---:|---:|
| 100 | 1.20 ms | 0.82 ms | 1.85 μs | 0.55 ms | 5.07 ms | 5.45 MiB |
| 1,000 | 3.76 ms | 1.95 ms | 3.28 μs | 0.30 ms | 7.64 ms | 7.98 MiB |
| 10,000 | 35.06 ms | 18.22 ms | 24.80 μs | 1.03 ms | 45.70 ms | 31.02 MiB |

Discovery and refresh are medians of seven iterations on a warm filesystem. Discovery uses a new parser cache each iteration; refresh reuses it. The Boolean query is `(smoke OR regression) AND NOT unstable`, averaged over 200 indexed queries. It includes construction of the matching index list.

The first-frame measurement includes application/tree initialization and a 120×40 Ratatui TestBackend render after discovery, measured once. It excludes terminal I/O and engine probing. Smaller samples are affected by initialization and timing noise.

Headless startup is median wall time over seven isolated `robotrun --list` processes, including `/usr/bin/time` launch overhead and stdout formatting redirected to a null sink. An untimed warmup excludes binary first-launch/code-signing effects. Peak RSS is the largest child process reading from `/usr/bin/time -l` (bytes on macOS, converted from KiB on Linux). This memory measurement covers the headless discovery path, not a long-running TUI or Robot engine.

Interactive startup additionally probes the configured engine (`--version`) before opening the terminal. That environment-dependent probe is excluded from the reproducible startup measurement. During runs, output uses a 256-event channel, line-length limits and a 5,000-line UI tail. Test progress is not guessed from console text.

Reproduce on Linux/macOS:

```sh
cargo build --release --examples --bin robotrun
cargo run --release --example benchmark -- "$PWD/target/release/robotrun"
```

The benchmark creates temporary projects and removes them afterward. It prints CSV and uses the platform's `/usr/bin/time`; it does not execute tests. Actual native execution of a 1,000-test large selection is separately covered by integration tests to exercise argument-file limits and exact-selection reconciliation.
