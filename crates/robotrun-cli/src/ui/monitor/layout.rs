//! Where the monitor's parts go. Heights come from the terminal and the
//! planned tests alone, so no card moves or resizes during a run.
use super::{Data, map};
use crate::app::Card;
use ratatui::layout::Rect;

/// The least rows a card is worth drawing in, borders included: three rows
/// of a list, or bars with their axis.
const LIST: u16 = 5;
const PACE: u16 = 7;
/// Bars get no more readable above this.
const PACE_MOST: u16 = 12;
/// From this width the cards sit in two columns beside each other.
const WIDE: u16 = 100;
/// From this width two lists fit side by side below the map.
const PAIR: u16 = 72;

/// The summary band, whether it is the compact one, and the cards' area.
pub(super) fn bands(body: Rect) -> (Rect, bool, Rect) {
    let compact = body.height < 18 || body.width < 60;
    let rows = if compact { 4 } else { 5 };
    // Blank rows when there is room: first one below the header, which the
    // big digits would touch, then one above the cards.
    let above = u16::from(!compact && body.height >= 20);
    let under = u16::from(!compact && body.height >= 26);
    let band = below(body, above);
    let band = Rect {
        height: rows.min(band.height),
        ..band
    };
    (band, compact, below(body, above + rows + under))
}

/// `area` without its first `rows`.
fn below(area: Rect, rows: u16) -> Rect {
    let rows = rows.min(area.height);
    Rect {
        y: area.y + rows,
        height: area.height - rows,
        ..area
    }
}
/// The first `width` columns of `area`, and the others.
fn columns(area: Rect, width: u16) -> (Rect, Rect) {
    let right = Rect {
        x: area.x + width,
        width: area.width - width,
        ..area
    };
    (Rect { width, ..area }, right)
}
/// Cards one above the other, filling `area` when the heights add up to it.
fn stack(area: Rect, cards: &[(Card, u16)]) -> Vec<(Card, Rect)> {
    let mut rest = area;
    (cards.iter())
        .map(|&(card, height)| {
            let rect = Rect { height, ..rest };
            rest = below(rest, height);
            (card, rect)
        })
        .collect()
}
/// The failures above the latest results, half each; the failures alone when
/// halves would be too small.
fn news(area: Rect) -> Vec<(Card, Rect)> {
    if area.height < 2 * LIST {
        return vec![(Card::Failures, area)];
    }
    let latest = area.height / 2;
    stack(
        area,
        &[
            (Card::Failures, area.height - latest),
            (Card::Latest, latest),
        ],
    )
}

/// Which cards go where in `area`.
pub(super) fn arrange(data: &Data, area: Rect) -> Vec<(Card, Rect)> {
    if area.width >= WIDE {
        // The map takes the width it needs, between a half and three fifths.
        let wanted = u16::try_from(map::wanted_width(data)).unwrap_or(u16::MAX);
        let width = wanted.clamp(area.width / 2, area.width * 3 / 5);
        let (left, right) = columns(area, width);
        let mut cards = progress(data, left);
        cards.extend(news(right));
        return cards;
    }
    let height = area.height;
    if height < 8 {
        return vec![(Card::Map, area)];
    }
    let most = (height * 45 / 100).max(4);
    let map = map::height(data, area.width, most);
    let mut cards = stack(area, &[(Card::Map, map)]);
    let mut rest = below(area, map);
    let pair = area.width >= PAIR;
    let lists = if pair { LIST + 2 } else { 2 * LIST + 1 };
    if rest.height >= PACE + lists {
        cards.extend(stack(rest, &[(Card::Pace, PACE)]));
        rest = below(rest, PACE);
    }
    if pair {
        let (left, right) = columns(rest, rest.width / 2);
        cards.extend([(Card::Failures, left), (Card::Latest, right)]);
    } else {
        cards.extend(news(rest));
    }
    cards
}

/// The left column: the map, then the pace, then a list, as many as leave
/// the map a readable height.
fn progress(data: &Data, area: Rect) -> Vec<(Card, Rect)> {
    let height = area.height;
    let whole = map::height(data, area.width, u16::MAX);
    let least = whole.min((height * 45 / 100).max(LIST));
    let room = if height >= least + PACE + LIST {
        height - PACE - LIST
    } else if height >= least + PACE {
        height - PACE
    } else {
        return vec![(Card::Map, area)];
    };
    let map = map::height(data, area.width, room);
    let rest = height - map;
    if rest < PACE + LIST {
        return stack(area, &[(Card::Map, map), (Card::Pace, rest)]);
    }
    let pace = (PACE + (rest - PACE - LIST) / 2).min(PACE_MOST);
    // The map says how each suite is doing unless it had to drop them.
    let list = if map::names_suites(data, area.width, map) {
        Card::Slowest
    } else {
        Card::Suites
    };
    stack(
        area,
        &[(Card::Map, map), (Card::Pace, pace), (list, rest - pace)],
    )
}
