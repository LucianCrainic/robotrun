//! The pace: tests finished per slice of time, a bar per slice, stacked by
//! status. A slice is a round length counted from the start of the run, so
//! the bars already drawn stay as they are and new ones join on the right.
use super::Data;
use crate::ui::{chrome, theme};
use ratatui::text::{Line, Span};
use robotrun_core::execution::results::Status;
use std::time::Duration;

/// Eighths of a cell, bottom up.
const BARS: [&str; 9] = [" ", "▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"];
/// The lengths a slice can have, in milliseconds.
const SLICES: [u64; 16] = [
    100, 200, 500, 1_000, 2_000, 5_000, 10_000, 15_000, 30_000, 60_000, 120_000, 300_000, 600_000,
    900_000, 1_800_000, 3_600_000,
];

/// How the finishes are cut into bars.
struct Chart {
    /// Milliseconds of a slice.
    slice: u64,
    /// Per slice: failures, skips, passes.
    bars: Vec<[usize; 3]>,
    /// Columns per bar, its gap included.
    step: usize,
    most: usize,
}

fn chart(data: &Data, width: usize) -> Option<Chart> {
    if data.finishes.is_empty() || width < 2 {
        return None;
    }
    let span = u64::try_from(data.span.as_millis())
        .unwrap_or(u64::MAX)
        .max(1);
    // Bars of two columns at least, and more than one test in most of them.
    let least = (span / (width as u64 / 2)).max(span * 3 / 2 / data.finishes.len() as u64);
    let slice = (SLICES.into_iter())
        .find(|slice| *slice > least)
        .unwrap_or_else(|| least.div_ceil(3_600_000).max(1) * 3_600_000);
    let count = usize::try_from(span.div_ceil(slice)).unwrap_or(1).max(1);
    let mut bars = vec![[0; 3]; count];
    for (_, status, at) in &data.finishes {
        let bar = usize::try_from(at.as_millis() / u128::from(slice)).unwrap_or(usize::MAX);
        bars[bar.min(count - 1)][match status {
            Status::Fail => 0,
            Status::Skip => 1,
            Status::Pass => 2,
        }] += 1;
    }
    let most = (bars.iter().map(|bar| bar.iter().sum::<usize>()))
        .max()
        .unwrap_or(1)
        .max(1);
    Some(Chart {
        slice,
        // Wider while they are few: the width halves when their number doubles.
        step: (width / count.next_power_of_two())
            .clamp(2, 12)
            .min((width / count).max(1)),
        bars,
        most,
    })
}

/// The bars, bottom aligned, with the time axis below them.
pub(super) fn lines(data: &Data, width: usize, height: usize) -> Vec<Line<'static>> {
    let Some(chart) = chart(data, width) else {
        return vec![];
    };
    let rows = height.saturating_sub(1).max(1);
    // Per bar: where each status's part ends, in eighths from the bottom.
    let ends: Vec<[usize; 3]> = (chart.bars.iter())
        .map(|bar| {
            let total: usize = bar.iter().sum();
            let height = (total * rows * 8).div_ceil(chart.most);
            let mut sum = 0;
            let mut ends = [0; 3];
            for (end, count) in ends.iter_mut().zip(bar) {
                sum += count;
                *end = (sum * height).checked_div(total).unwrap_or(0);
            }
            ends
        })
        .collect();
    let colors = [theme::FAIL, theme::SKIP, theme::PASS];
    // A gap between bars that are wide enough to spare it.
    let gap = usize::from(chart.step > 2);
    let mut lines: Vec<Line> = (0..rows)
        .rev()
        .map(|row| {
            let bottom = row * 8;
            let mut spans = vec![];
            for ends in &ends {
                let filled = ends[2].saturating_sub(bottom).min(8);
                let part = ends.iter().position(|end| bottom < *end).unwrap_or(2);
                spans.push(Span::styled(
                    BARS[filled].repeat(chart.step - gap),
                    theme::fg(colors[part]),
                ));
                spans.push(Span::raw(" ".repeat(gap)));
            }
            Line::from(spans)
        })
        .collect();
    if height > 1 {
        // The run's time so far, below the newest bar.
        let end = chrome::duration(data.span);
        let drawn = chart.bars.len() * chart.step - gap;
        let pad = drawn.saturating_sub("0s".len() + end.len()).max(2);
        lines.push(Line::styled(
            format!("0s{}{end}", " ".repeat(pad)),
            theme::muted(),
        ));
    }
    lines
}

/// ` a bar is 2s · most 14 tests `: the axes, in the bottom border.
pub(super) fn caption(data: &Data, width: usize, room: usize) -> Option<Line<'static>> {
    let chart = chart(data, width)?;
    let slice = if chart.slice < 1_000 {
        chrome::duration(Duration::from_millis(chart.slice))
    } else {
        super::summary::whole(Duration::from_millis(chart.slice))
    };
    let plural = crate::app::plural(chart.most);
    let line = Line::styled(
        format!(" a bar is {slice} · most {} test{plural} ", chart.most),
        theme::muted(),
    );
    (line.width() <= room).then_some(line)
}
