//! Reproducible benchmarks: warm filesystem, fresh parser caches, isolated CLI processes.
use anyhow::Result;
use ratatui::{Terminal, backend::TestBackend};
use robotrun::app::App;
use robotrun_core::{config::Config, discovery::DiscoveryCache, filter::Filter, session::Session};
use std::{
    fs,
    path::PathBuf,
    process::{Command, Stdio},
    time::Instant,
};
fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}
fn main() -> Result<()> {
    let binary = std::env::args().nth(1).map(PathBuf::from);
    println!(
        "tests,discovery_ms,cached_refresh_ms,filter_us_per_query,first_frame_ms,startup_ms,peak_rss_bytes"
    );
    for count in [100, 1000, 10000] {
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("benchmark");
        fs::create_dir(&root)?;
        for suite in 0..count / 100 {
            let mut source =
                String::from("*** Settings ***\nTest Tags    benchmark\n*** Test Cases ***\n");
            for test in 0..100 {
                source.push_str(&format!(
                    "Case {test}\n    [Tags]    {}\n    Log    hello\n",
                    if test % 2 == 0 { "smoke" } else { "regression" }
                ));
            }
            fs::write(root.join(format!("suite_{suite:04}.robot")), source)?;
        }
        let mut discoveries = vec![];
        let mut refreshes = vec![];
        for _ in 0..7 {
            let mut cache = DiscoveryCache::default();
            let start = Instant::now();
            std::hint::black_box(cache.discover(&root, true)?);
            discoveries.push(start.elapsed().as_secs_f64() * 1000.0);
            let start = Instant::now();
            std::hint::black_box(cache.discover(&root, true)?);
            refreshes.push(start.elapsed().as_secs_f64() * 1000.0);
        }
        let project = DiscoveryCache::default().discover(&root, true)?;
        let filter = Filter {
            expression: "(smoke OR regression) AND NOT unstable".into(),
            ..Default::default()
        }
        .compile()?;
        let start = Instant::now();
        for _ in 0..200 {
            std::hint::black_box(filter.matching(&project));
        }
        let filtering = start.elapsed().as_secs_f64() * 1_000_000.0 / 200.0;
        let start = Instant::now();
        let mut app = App::new(Session::new(project, Config::default(), true));
        let mut terminal = Terminal::new(TestBackend::new(120, 40))?;
        terminal.draw(|frame| robotrun::ui::render(frame, &mut app))?;
        let first_frame = start.elapsed().as_secs_f64() * 1000.0;
        let (startup, rss) = if let Some(binary) = &binary {
            let mut startups = vec![];
            let mut peak_rss = 0;
            // One untimed warmup avoids binary first-launch/code-signing effects.
            anyhow::ensure!(
                Command::new(binary)
                    .arg("--list")
                    .arg(&root)
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()?
                    .success(),
                "startup failed"
            );
            for _ in 0..7 {
                let start = Instant::now();
                let mut command = Command::new("/usr/bin/time");
                #[cfg(target_os = "macos")]
                command.arg("-l");
                #[cfg(not(target_os = "macos"))]
                command.arg("-v");
                let output = command
                    .arg(binary)
                    .arg("--list")
                    .arg(&root)
                    .stdout(Stdio::null())
                    .output()?;
                anyhow::ensure!(
                    output.status.success(),
                    "startup failed: {}",
                    String::from_utf8_lossy(&output.stderr)
                );
                startups.push(start.elapsed().as_secs_f64() * 1000.0);
                let stderr = String::from_utf8_lossy(&output.stderr);
                let rss = stderr
                    .lines()
                    .find(|line| line.to_lowercase().contains("maximum resident set size"))
                    .and_then(|line| {
                        #[cfg(target_os = "macos")]
                        let number = line.split_whitespace().next();
                        #[cfg(not(target_os = "macos"))]
                        let number = line.split(':').nth(1).map(str::trim);
                        number.and_then(|number| number.parse::<u64>().ok())
                    })
                    .unwrap_or(0);
                #[cfg(not(target_os = "macos"))]
                let rss = rss * 1024;
                peak_rss = peak_rss.max(rss);
            }
            (median(startups), peak_rss)
        } else {
            (0.0, 0)
        };
        println!(
            "{count},{:.3},{:.3},{filtering:.3},{first_frame:.3},{startup:.3},{rss}",
            median(discoveries),
            median(refreshes)
        );
    }
    Ok(())
}
