# Measured performance

Measured on 2026-12-06, after the workspace split (ADR 0001), with an Apple M4, macOS arm64, Rust 1.93.1 and the optimized release profile. The generated dataset has 100 tests per suite, static tags and one BuiltIn keyword per test. These are local measurements, not guarantees for other projects or filesystems.

| Tests | Discovery | Cached refresh | Boolean query | App + first frame | Headless startup | Peak CLI RSS |
|---:|---:|---:|---:|---:|---:|---:|
| 100 | 1.17 ms | 0.69 ms | 2.29 μs | 0.78 ms | 5.57 ms | 5.42 MiB |
| 1,000 | 3.91 ms | 1.95 ms | 3.56 μs | 0.35 ms | 7.78 ms | 7.97 MiB |
| 10,000 | 35.88 ms | 18.22 ms | 25.85 μs | 1.40 ms | 46.92 ms | 30.92 MiB |

Discovery and refresh are medians of seven iterations on a warm filesystem. Discovery uses a new parser cache each iteration; refresh reuses it. The Boolean query is `(smoke OR regression) AND NOT unstable`, averaged over 200 indexed queries. It includes construction of the matching index list.

The first-frame measurement includes `Session`/tree and TUI `App` initialization and a 120×40 Ratatui TestBackend render after discovery, measured once. It excludes terminal I/O and engine probing. Smaller samples are affected by initialization and timing noise: the 100-test first frame moves between about 0.3 and 0.9 ms from run to run. Before and after the split the figures are within this noise (`docs/adr/baseline-benchmark.txt`).

Headless startup is median wall time over seven isolated `robotrun --list` processes, including `/usr/bin/time` launch overhead and stdout formatting redirected to a null sink. An untimed warmup excludes binary first-launch/code-signing effects. Peak RSS is the largest child process reading from `/usr/bin/time -l` (bytes on macOS, converted from KiB on Linux). This memory measurement covers the headless discovery path, not a long-running TUI or Robot engine.

Interactive startup additionally probes the configured engine (`--version`) before opening the terminal. That environment-dependent probe is excluded from the reproducible startup measurement. During runs, output uses a 256-event channel, line-length limits and a 5,000-line UI tail. Test progress is not guessed from console text.

## TUI v2 (ADR 0002)

Measured on 2026-12-06 on the same machine, release profile, `develop` (before) and `feature/tui-v2` (after) built side by side and run alternately three times each on an idle machine; the table shows medians. The 10% budget applies to first frame, startup and peak RSS.

| Tests | First frame before → after | Headless startup before → after | Peak CLI RSS before → after |
|---:|---:|---:|---:|
| 100 | 0.34 → 0.29 ms (−15%) | 4.48 → 4.38 ms (−2%) | 5.50 → 5.75 MiB (+4.5%) |
| 1,000 | 0.35 → 0.33 ms (−7%) | 8.29 → 8.06 ms (−3%) | 7.98 → 8.33 MiB (+4.3%) |
| 10,000 | 1.50 → 1.37 ms (−8%) | 48.3 → 48.3 ms (0%) | 31.0 → 31.5 MiB (+1.3%) |

Discovery, cached refresh and the Boolean query are unchanged within noise (10,000 tests: 36.4 → 36.5 ms, 18.5 → 18.7 ms, 25.9 → 25.9 μs; the 100-test query moved 1.17 → 1.31 μs, at the timer's resolution). The first frame got slightly faster because the tree caches its group totals in one pass over the nodes instead of reading statuses per row, so a visible suite row costs O(1) whatever its size. The extra memory is the global configuration, the environment and history modules and the larger render code; headless `--list` does not discover environments or scan history.

Reproduce on Linux/macOS:

```sh
cargo build --release -p robotrun --examples --bin robotrun
cargo run --release -p robotrun --example benchmark -- "$PWD/target/release/robotrun"
```

The benchmark creates temporary projects and removes them afterward. It prints CSV and uses the platform's `/usr/bin/time`; it does not execute tests. Actual native execution of a 1,000-test large selection is separately covered by integration tests to exercise argument-file limits and exact-selection reconciliation.
