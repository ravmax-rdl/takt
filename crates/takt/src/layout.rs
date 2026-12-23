//! Where overlapping events go: stacked cards in a time grid, and lanes for
//! bars that run across days. Pure: no GPUI types.

/// One timed item's extent on a day, in minutes from local midnight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: u32,
    pub end: u32,
}

impl Span {
    fn overlaps(&self, other: &Span) -> bool {
        self.start < other.end && other.start < self.end
    }
}

/// An item's place among the ones it overlaps: `column` of `columns`, wide
/// enough to cover `span` of them, on top of `level` layers of others.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot {
    pub level: usize,
    pub column: usize,
    pub columns: usize,
    pub span: usize,
}

/// How much of an event has to stay uncovered for its title to be read, in
/// minutes.
const TITLE_MINUTES: u32 = 30;

/// Lays out one day's timed items like a hand of cards. An item that starts
/// once the titles of the ones it overlaps can be read lies on top of them,
/// one level up. Items that start too close together for that share the width.
/// The result is in input order.
pub fn stack(spans: &[Span]) -> Vec<Slot> {
    let mut order: Vec<usize> = (0..spans.len()).collect();
    order.sort_by_key(|&i| (spans[i].start, std::cmp::Reverse(spans[i].end), i));

    // Runs of items that cannot lie on each other.
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for &i in &order {
        let covers_a_title = |&j: &usize| {
            spans[j].overlaps(&spans[i]) && spans[i].start < spans[j].start + TITLE_MINUTES
        };
        match groups.last_mut() {
            Some(group) if group.iter().any(covers_a_title) => group.push(i),
            _ => groups.push(vec![i]),
        }
    }

    let mut slots = vec![
        Slot {
            level: 0,
            column: 0,
            columns: 1,
            span: 1,
        };
        spans.len()
    ];
    let mut below: Vec<usize> = Vec::new();
    for group in groups {
        let of_group: Vec<Span> = group.iter().map(|&i| spans[i]).collect();
        for (&i, slot) in group.iter().zip(pack_columns(&of_group)) {
            let level = below
                .iter()
                .filter(|&&j| spans[j].overlaps(&spans[i]))
                .map(|&j| slots[j].level + 1)
                .max()
                .unwrap_or(0);
            slots[i] = Slot { level, ..slot };
        }
        // Items that share the width have to start from the same indent.
        loop {
            let raised = group.iter().find_map(|&i| {
                group
                    .iter()
                    .filter(|&&j| spans[j].overlaps(&spans[i]))
                    .map(|&j| slots[j].level)
                    .max()
                    .filter(|level| *level > slots[i].level)
                    .map(|level| (i, level))
            });
            let Some((i, level)) = raised else { break };
            slots[i].level = level;
        }
        below.extend(group);
    }
    slots
}

/// Lays out items side by side. Items that overlap, directly or through others, form a cluster and share its width
/// equally; each takes the leftmost free column, and then widens to the right
/// over columns it has to itself. The result is in input order.
fn pack_columns(spans: &[Span]) -> Vec<Slot> {
    let mut order: Vec<usize> = (0..spans.len()).collect();
    // Earlier first; among equal starts the longer one goes left.
    order.sort_by_key(|&i| (spans[i].start, std::cmp::Reverse(spans[i].end), i));

    let mut slots = vec![
        Slot {
            level: 0,
            column: 0,
            columns: 1,
            span: 1,
        };
        spans.len()
    ];
    let mut cluster: Vec<usize> = Vec::new();
    // The end of the last item in each column of the open cluster.
    let mut column_ends: Vec<u32> = Vec::new();
    let mut cluster_end = 0;

    for &i in &order {
        if !cluster.is_empty() && spans[i].start >= cluster_end {
            close_cluster(&cluster, column_ends.len(), spans, &mut slots);
            cluster.clear();
            column_ends.clear();
        }
        let column = column_ends
            .iter()
            .position(|&end| end <= spans[i].start)
            .unwrap_or(column_ends.len());
        if column == column_ends.len() {
            column_ends.push(spans[i].end);
        } else {
            column_ends[column] = spans[i].end;
        }
        slots[i].column = column;
        cluster_end = if cluster.is_empty() {
            spans[i].end
        } else {
            cluster_end.max(spans[i].end)
        };
        cluster.push(i);
    }
    close_cluster(&cluster, column_ends.len(), spans, &mut slots);
    slots
}

fn close_cluster(cluster: &[usize], columns: usize, spans: &[Span], slots: &mut [Slot]) {
    for &i in cluster {
        let free = |column: usize| {
            !cluster
                .iter()
                .any(|&j| j != i && slots[j].column == column && spans[j].overlaps(&spans[i]))
        };
        let span = 1
            + (slots[i].column + 1..columns)
                .take_while(|&c| free(c))
                .count();
        slots[i].columns = columns;
        slots[i].span = span;
    }
}

/// A bar over the day columns `first..first + len` of one row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BarSpan {
    pub first: usize,
    pub len: usize,
}

impl BarSpan {
    fn covers(&self, column: usize) -> bool {
        (self.first..self.first + self.len).contains(&column)
    }
}

/// Gives each bar the topmost lane that is free on all its days. Bars are
/// placed in input order, so the caller sorts the ones that should sit higher
/// first. Returns one lane per bar.
pub fn pack_lanes(bars: &[BarSpan], columns: usize) -> Vec<usize> {
    // lanes[l][c]: lane `l` is taken on column `c`.
    let mut lanes: Vec<Vec<bool>> = Vec::new();
    bars.iter()
        .map(|bar| {
            let cells = bar.first.min(columns)..(bar.first + bar.len).min(columns);
            let lane = lanes
                .iter()
                .position(|taken| !taken[cells.clone()].iter().any(|t| *t))
                .unwrap_or_else(|| {
                    lanes.push(vec![false; columns]);
                    lanes.len() - 1
                });
            lanes[lane][cells].fill(true);
            lane
        })
        .collect()
}

/// What a row with room for `cap` lanes shows: which bars, and per column how
/// many are left out. A column that leaves any out keeps its last lane for
/// the "+N more" line, so a bar in that lane is hidden if any of its days
/// overflows.
pub fn fit_lanes(bars: &[(BarSpan, usize)], columns: usize, cap: usize) -> (Vec<bool>, Vec<usize>) {
    let overflows: Vec<bool> = (0..columns)
        .map(|c| bars.iter().any(|(bar, lane)| bar.covers(c) && *lane >= cap))
        .collect();
    let shown: Vec<bool> = bars
        .iter()
        .map(|(bar, lane)| {
            *lane + 1 < cap
                || (*lane + 1 == cap && !(0..columns).any(|c| bar.covers(c) && overflows[c]))
        })
        .collect();
    let more = (0..columns)
        .map(|c| {
            bars.iter()
                .zip(&shown)
                .filter(|((bar, _), shown)| bar.covers(c) && !**shown)
                .count()
        })
        .collect();
    (shown, more)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(start: u32, end: u32) -> Span {
        Span { start, end }
    }

    fn places(spans: &[Span]) -> Vec<(usize, usize, usize)> {
        pack_columns(spans)
            .into_iter()
            .map(|s| (s.column, s.columns, s.span))
            .collect()
    }

    /// Level, column and columns of each.
    fn stacked(spans: &[Span]) -> Vec<(usize, usize, usize)> {
        stack(spans)
            .into_iter()
            .map(|s| (s.level, s.column, s.columns))
            .collect()
    }

    #[test]
    fn a_later_event_lies_on_the_one_it_overlaps() {
        assert_eq!(
            stacked(&[span(540, 660), span(570, 630), span(700, 760)]),
            [(0, 0, 1), (1, 0, 1), (0, 0, 1)]
        );
    }

    #[test]
    fn events_too_close_to_read_share_the_width() {
        assert_eq!(
            stacked(&[span(540, 660), span(569, 630)]),
            [(0, 0, 2), (0, 1, 2)]
        );
        // The third is far enough from the first, but would cover the
        // second's title.
        assert_eq!(
            stacked(&[span(540, 700), span(560, 700), span(575, 700)]),
            [(0, 0, 3), (0, 1, 3), (0, 2, 3)]
        );
    }

    #[test]
    fn levels_add_up_and_come_down_again() {
        assert_eq!(
            stacked(&[
                span(540, 780),
                span(600, 660),
                span(630, 660),
                span(700, 760),
                span(800, 830),
            ]),
            [(0, 0, 1), (1, 0, 1), (2, 0, 1), (1, 0, 1), (0, 0, 1)]
        );
    }

    #[test]
    fn events_side_by_side_start_from_one_indent() {
        // The second and third start together; only the second overlaps the
        // first, yet both sit at its level.
        let slots = stacked(&[span(540, 605), span(600, 700), span(610, 700)]);
        assert_eq!(slots, [(0, 0, 1), (1, 0, 2), (1, 1, 2)]);
    }

    #[test]
    fn nothing_to_stack() {
        assert!(stack(&[]).is_empty());
    }

    #[test]
    fn separate_events_take_the_full_width() {
        assert_eq!(
            places(&[span(540, 600), span(600, 660), span(720, 780)]),
            [(0, 1, 1), (0, 1, 1), (0, 1, 1)]
        );
    }

    #[test]
    fn two_overlapping_events_split_the_width() {
        assert_eq!(
            places(&[span(540, 600), span(570, 630)]),
            [(0, 2, 1), (1, 2, 1)]
        );
    }

    #[test]
    fn the_longer_of_two_simultaneous_events_goes_left() {
        assert_eq!(
            places(&[span(540, 570), span(540, 660)]),
            [(1, 2, 1), (0, 2, 1)]
        );
    }

    #[test]
    fn a_chain_shares_one_cluster_and_reuses_columns() {
        // A overlaps B, B overlaps C, A and C do not: two columns, C back in column 0.
        assert_eq!(
            places(&[span(540, 600), span(570, 660), span(600, 690)]),
            [(0, 2, 1), (1, 2, 1), (0, 2, 1)]
        );
    }

    #[test]
    fn an_event_widens_over_columns_it_has_to_itself() {
        // Three at once make three columns; the later one only meets the long
        // first event, so it takes the two columns on the right.
        assert_eq!(
            places(&[
                span(540, 720),
                span(540, 600),
                span(540, 600),
                span(630, 700)
            ]),
            [(0, 3, 1), (1, 3, 1), (2, 3, 1), (1, 3, 2)]
        );
    }

    #[test]
    fn clusters_are_independent() {
        assert_eq!(
            places(&[
                span(540, 600),
                span(540, 600),
                span(540, 600),
                span(700, 760)
            ]),
            [(0, 3, 1), (1, 3, 1), (2, 3, 1), (0, 1, 1)]
        );
    }

    #[test]
    fn empty_day() {
        assert!(pack_columns(&[]).is_empty());
    }

    fn bar(first: usize, len: usize) -> BarSpan {
        BarSpan { first, len }
    }

    #[test]
    fn bars_stack_only_where_they_meet() {
        assert_eq!(
            pack_lanes(&[bar(0, 3), bar(2, 2), bar(3, 1), bar(4, 3)], 7),
            [0, 1, 0, 0]
        );
    }

    #[test]
    fn a_bar_past_the_row_is_clipped() {
        assert_eq!(pack_lanes(&[bar(5, 9), bar(6, 1)], 7), [0, 1]);
    }

    #[test]
    fn everything_fits_under_the_cap() {
        let bars = [(bar(0, 2), 0), (bar(1, 1), 1)];
        let (shown, more) = fit_lanes(&bars, 3, 2);
        assert_eq!(shown, [true, true]);
        assert_eq!(more, [0, 0, 0]);
    }

    #[test]
    fn an_overflowing_day_gives_up_its_last_lane() {
        // Column 1 has three bars but room for two lanes: it shows one bar and
        // "+2 more". The lane-1 bar also covers column 0, where it stays
        // hidden and counted.
        let bars = [(bar(0, 3), 0), (bar(0, 2), 1), (bar(1, 1), 2)];
        let (shown, more) = fit_lanes(&bars, 3, 2);
        assert_eq!(shown, [true, false, false]);
        assert_eq!(more, [1, 2, 0]);
    }

    #[test]
    fn no_room_hides_everything() {
        let bars = [(bar(0, 1), 0)];
        let (shown, more) = fit_lanes(&bars, 2, 0);
        assert_eq!(shown, [false]);
        assert_eq!(more, [1, 0]);
    }
}
