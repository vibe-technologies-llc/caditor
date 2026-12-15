use std::{collections::hash_map::Entry, iter, ops::Range};

use ahash::AHashMap;
use caditor_geometry::Point3;

use crate::{
    gpu::{self, Pack},
    mesh::pack_color,
    scene::{Line, PickId, StrokeKind},
    styles::StyleTexel,
    viewport::relative_to_eye,
};

pub(crate) const LINE_POINT_BYTES: usize = 24;
pub(crate) const LINE_POINT_STRIDE: u64 = LINE_POINT_BYTES as u64;
pub(crate) const LINE_POINT_SLOTS: u32 = 4;
const DRAWN: u32 = 1 << 31;
const LINKED: u32 = 1 << 30;
const RESTYLED: u32 = 1 << 29;
const STYLE_INDEX_LIMIT: usize = RESTYLED as usize;
const PADDING_POINTS: u64 = 2;
const CLOSED_STRIP_EXTRA_POINTS: u64 = 3;
const OPEN_STRIP_EXTRA_POINTS: u64 = 1;
const MIN_CLOSED_SEGMENTS: usize = 3;
const UNPICKED: u32 = 0;

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
struct LineStyle {
    color: u32,
    width: u32,
    flags: u32,
    kind: StrokeKind,
}

impl LineStyle {
    fn of(line: &Line) -> Self {
        Self {
            color: pack_color(line.color),
            width: line.width.to_bits(),
            flags: line.layer.flags() | line.stroke.flags(),
            kind: StrokeKind::of(line.stroke),
        }
    }

    fn texel(self) -> StyleTexel {
        [self.color, self.width, self.flags, 0]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rows {
    Shared,
    PerPick,
}

impl Rows {
    pub(crate) fn of(lit_by_pick: bool) -> Self {
        match lit_by_pick {
            true => Self::PerPick,
            false => Self::Shared,
        }
    }

    fn key(self, line: &Line) -> RowKey {
        let pick = match self {
            Self::PerPick if line.color.alpha > 0.0 => PickId::raw(line.pick),
            Self::PerPick | Self::Shared => UNPICKED,
        };
        RowKey {
            style: LineStyle::of(line),
            pick,
        }
    }

    fn bits(self) -> u32 {
        match self {
            Self::PerPick => RESTYLED,
            Self::Shared => 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
struct RowKey {
    style: LineStyle,
    pick: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Row {
    index: u32,
    look: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PickedRow {
    pub pick: u32,
    pub row: u32,
    pub texel: StyleTexel,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Strip {
    lines: Range<usize>,
    closed: bool,
}

impl Strip {
    fn points(&self) -> u64 {
        let segments = self.lines.len() as u64;
        segments
            + if self.closed {
                CLOSED_STRIP_EXTRA_POINTS
            } else {
                OPEN_STRIP_EXTRA_POINTS
            }
    }

    fn drawn_from(&self) -> u64 {
        u64::from(self.closed)
    }
}

pub(crate) struct LineStrips<'a> {
    lines: Vec<&'a Line>,
    rows: Rows,
    keys: Vec<RowKey>,
    indices: AHashMap<RowKey, u32>,
    row_of: Vec<Row>,
    strips: Vec<Strip>,
    shown_strips: usize,
}

impl<'a> LineStrips<'a> {
    pub(crate) fn of(lines: &'a [Line], largest_side: u32, rows: Rows) -> Self {
        let side = u64::from(largest_side.max(1));
        let capacity = usize::try_from(side.saturating_mul(side))
            .unwrap_or(usize::MAX)
            .min(STYLE_INDEX_LIMIT);

        let mut kept = Vec::with_capacity(lines.len());
        let mut keys = Vec::new();
        let mut row_of = Vec::with_capacity(lines.len());
        let mut indices: AHashMap<RowKey, u32> = AHashMap::new();
        let mut looks = Looks::of(rows);

        for line in shown_first(lines) {
            let key = rows.key(line);
            let next = keys.len();

            let index = match indices.entry(key) {
                Entry::Occupied(entry) => *entry.get(),
                Entry::Vacant(_) if next >= capacity => break,

                Entry::Vacant(entry) => {
                    keys.push(key);
                    *entry.insert(u32::try_from(next).unwrap_or(u32::MAX))
                }
            };

            kept.push(line);
            row_of.push(Row {
                index,
                look: looks.of_row(key, index),
            });
        }

        Self::laid_out(kept, (rows, keys, indices), row_of)
    }

    pub(crate) fn coarser<'b>(&self, lines: &'b [Line]) -> LineStrips<'b> {
        let mut kept = Vec::with_capacity(lines.len());
        let mut row_of = Vec::with_capacity(lines.len());
        let mut looks = Looks::of(self.rows);

        for line in shown_first(lines) {
            let key = self.rows.key(line);
            let Some(index) = self.indices.get(&key).copied() else {
                continue;
            };

            kept.push(line);
            row_of.push(Row {
                index,
                look: looks.of_row(key, index),
            });
        }

        LineStrips::laid_out(kept, (self.rows, Vec::new(), AHashMap::new()), row_of)
    }

    fn laid_out(
        lines: Vec<&'a Line>,
        (rows, keys, indices): (Rows, Vec<RowKey>, AHashMap<RowKey, u32>),
        row_of: Vec<Row>,
    ) -> Self {
        let shown_lines = lines.iter().filter(|line| is_shown(line)).count();
        let strips = strips(&lines, &row_of, shown_lines);

        let shown_strips = strips
            .iter()
            .take_while(|strip| strip.lines.start < shown_lines)
            .count();
        Self {
            lines,
            rows,
            keys,
            indices,
            row_of,
            strips,
            shown_strips,
        }
    }

    pub(crate) fn point_count(&self) -> u64 {
        PADDING_POINTS + self.strips.iter().map(Strip::points).sum::<u64>()
    }

    pub(crate) fn shown_instances(&self) -> u64 {
        self.strips
            .iter()
            .take(self.shown_strips)
            .map(Strip::points)
            .sum()
    }

    #[cfg(test)]
    pub(crate) fn segments(&self) -> (u64, u64) {
        let shown = self.lines.iter().filter(|line| is_shown(line));
        (shown.count() as u64, self.lines.len() as u64)
    }

    pub(crate) fn hidden_runs(&self) -> Vec<Range<u32>> {
        let mut runs: Vec<Range<u32>> = Vec::new();
        let mut extendable = false;
        let mut first_point = 1_u64;

        for strip in self.strips.iter().take(self.shown_strips) {
            let first_instance = first_point - 1 + strip.drawn_from();
            let drawn = first_instance..first_instance + strip.lines.len() as u64;

            first_point += strip.points();

            let flagged = self
                .lines
                .get(strip.lines.start)
                .is_some_and(|line| line.stroke.dashes_where_hidden());

            if !flagged {
                extendable = false;
                continue;
            }

            let drawn = instance(drawn.start)..instance(drawn.end);

            match runs.last_mut() {
                Some(run) if extendable => run.end = drawn.end,
                _ => runs.push(drawn),
            }

            extendable = true;
        }
        runs
    }

    pub(crate) fn points(
        &self,
        anchor: Point3,
        style_base: u32,
    ) -> impl Iterator<Item = [u8; LINE_POINT_BYTES]> + '_ {
        let padding = || [0; LINE_POINT_BYTES];
        iter::once_with(padding)
            .chain(
                self.strips
                    .iter()
                    .flat_map(move |strip| self.strip_points(strip, anchor, style_base)),
            )
            .chain(iter::once_with(padding))
    }

    fn strip_points(
        &self,
        strip: &Strip,
        anchor: Point3,
        style_base: u32,
    ) -> impl Iterator<Item = [u8; LINE_POINT_BYTES]> + '_ {
        let at = |index: usize| {
            self.lines
                .get(index)
                .zip(self.row_of.get(index))
                .map(|(line, row)| (*line, row.index))
        };
        let restyled = self.rows.bits();
        let first = at(strip.lines.start);
        let last = strip.lines.end.checked_sub(1).and_then(at);
        let point = move |(line, row): (&Line, u32), position: Point3, bits: u32| {
            point_record(
                line,
                position,
                anchor,
                row.saturating_add(style_base) | restyled | bits,
            )
        };
        let leading = last
            .filter(|_| strip.closed)
            .map(|last| point(last, last.0.start, LINKED));

        let starts = strip
            .lines
            .clone()
            .filter_map(at)
            .map(move |line| point(line, line.0.start, DRAWN | LINKED));
        let closing = last
            .zip(first)
            .filter(|_| strip.closed)
            .map(|(last, first)| point((last.0, first.1), last.0.end, LINKED));
        let trailing = if strip.closed {
            first.map(|first| point(first, first.0.end, 0))
        } else {
            last.map(|last| point(last, last.0.end, 0))
        };
        leading
            .into_iter()
            .chain(starts)
            .chain(closing)
            .chain(trailing)
    }

    pub(crate) fn shown_segments(&self) -> usize {
        self.strips
            .iter()
            .take(self.shown_strips)
            .map(|strip| strip.lines.len())
            .sum()
    }

    pub(crate) fn simplified(&self, tolerance: f64) -> Vec<Line> {
        let mut simplified = Vec::new();

        for strip in self.strips.iter().take(self.shown_strips) {
            let Some(lines) = self.lines.get(strip.lines.clone()) else {
                continue;
            };

            if is_within(lines, tolerance) {
                continue;
            }

            let kept = kept_corners(lines, tolerance);

            for pair in kept.windows(2) {
                let &[from, to] = pair else {
                    continue;
                };

                let (Some(first), Some(end)) = (lines.get(from), corner(lines, to)) else {
                    continue;
                };

                simplified.push(Line {
                    end,
                    ..Line::clone(first)
                });
            }
        }
        simplified
    }

    pub(crate) fn texels(&self) -> impl ExactSizeIterator<Item = StyleTexel> + '_ {
        self.keys.iter().map(|key| key.style.texel())
    }

    pub(crate) fn picked_rows(&self) -> Vec<PickedRow> {
        let mut picked: Vec<PickedRow> = self
            .keys
            .iter()
            .zip(0_u32..)
            .filter(|(key, _)| key.pick != UNPICKED)
            .map(|(key, row)| PickedRow {
                pick: key.pick,
                row,
                texel: key.style.texel(),
            })
            .collect();

        picked.sort_unstable_by_key(|picked| (picked.pick, picked.row));
        picked
    }
}

struct Looks {
    rows: Rows,
    looks: AHashMap<LineStyle, u32>,
}

impl Looks {
    fn of(rows: Rows) -> Self {
        Self {
            rows,
            looks: AHashMap::new(),
        }
    }

    fn of_row(&mut self, key: RowKey, index: u32) -> u32 {
        match self.rows {
            Rows::Shared => index,

            Rows::PerPick => {
                let next = u32::try_from(self.looks.len()).unwrap_or(u32::MAX);
                *self.looks.entry(key.style).or_insert(next)
            }
        }
    }
}

fn is_shown(line: &Line) -> bool {
    line.color.alpha > 0.0
}

fn shown_first(lines: &[Line]) -> impl Iterator<Item = &Line> {
    lines
        .iter()
        .filter(|line| is_shown(line))
        .chain(lines.iter().filter(|line| !is_shown(line)))
}

pub(crate) fn line_instances(uploaded_points: u64) -> u32 {
    instance(uploaded_points.saturating_sub(u64::from(LINE_POINT_SLOTS) - 1))
}

fn instance(index: u64) -> u32 {
    u32::try_from(index).unwrap_or(u32::MAX)
}

fn point_record(
    line: &Line,
    position: Point3,
    anchor: Point3,
    word: u32,
) -> [u8; LINE_POINT_BYTES] {
    gpu::record(|record| {
        record
            .vec3(relative_to_eye(position, anchor))
            .f32(line.stroke.along())
            .u32(PickId::raw(line.pick))
            .u32(word);
    })
}

fn corner(lines: &[&Line], index: usize) -> Option<Point3> {
    match lines.get(index) {
        Some(line) => Some(line.start),
        None if index == lines.len() => lines.last().map(|line| line.end),
        None => None,
    }
}

fn is_within(lines: &[&Line], tolerance: f64) -> bool {
    let Some(first) = lines.first() else {
        return true;
    };
    lines.iter().all(|line| {
        first.start.distance(line.start) <= tolerance && first.start.distance(line.end) <= tolerance
    })
}

fn kept_corners(lines: &[&Line], tolerance: f64) -> Vec<usize> {
    let count = lines.len();
    let mut kept = vec![false; count + 1];

    for (index, pair) in lines.windows(2).enumerate() {
        if let ([before, after], Some(keep)) = (pair, kept.get_mut(index + 1)) {
            *keep = before.pick != after.pick;
        }
    }

    for end in [0, count] {
        if let Some(keep) = kept.get_mut(end) {
            *keep = true;
        }
    }

    let anchors: Vec<usize> = (0..=count)
        .filter(|index| kept.get(*index).copied().unwrap_or(false))
        .collect();
    let mut pending: Vec<(usize, usize)> = anchors
        .windows(2)
        .filter_map(|pair| match *pair {
            [from, to] => Some((from, to)),
            _ => None,
        })
        .collect();

    while let Some((from, to)) = pending.pop() {
        let (Some(start), Some(end)) = (corner(lines, from), corner(lines, to)) else {
            continue;
        };

        let farthest = (from + 1..to)
            .filter_map(|index| {
                let point = corner(lines, index)?;
                Some((index, distance_to_segment(point, start, end)))
            })
            .max_by(|a, b| a.1.total_cmp(&b.1));

        if let Some((index, distance)) = farthest
            && distance > tolerance
            && let Some(keep) = kept.get_mut(index)
        {
            *keep = true;
            pending.push((from, index));
            pending.push((index, to));
        }
    }
    (0..=count)
        .filter(|index| kept.get(*index).copied().unwrap_or(false))
        .collect()
}

fn distance_to_segment(point: Point3, start: Point3, end: Point3) -> f64 {
    let along = end - start;
    let length_squared = along.length_squared();

    let share = if length_squared > 0.0 {
        ((point - start).dot(along) / length_squared).clamp(0.0, 1.0)
    } else {
        0.0
    };
    point.distance(start + along * share)
}

fn joins(before: (&Line, u32), after: (&Line, u32)) -> bool {
    before.1 == after.1
        && before.0.end == after.0.start
        && before.0.start != before.0.end
        && after.0.start != after.0.end
}

fn strips(lines: &[&Line], row_of: &[Row], shown_lines: usize) -> Vec<Strip> {
    let at = |index: usize| {
        lines
            .get(index)
            .copied()
            .zip(row_of.get(index).map(|row| row.look))
    };
    let mut strips: Vec<Strip> = Vec::new();

    for index in 0..lines.len() {
        let continues = index != shown_lines
            && strips.last().is_some_and(|strip| strip.lines.end == index)
            && index
                .checked_sub(1)
                .and_then(at)
                .zip(at(index))
                .is_some_and(|(before, after)| joins(before, after));
        match strips.last_mut() {
            Some(strip) if continues => strip.lines.end = index + 1,
            _ => strips.push(Strip {
                lines: index..index + 1,
                closed: false,
            }),
        }
    }

    for strip in &mut strips {
        let ends = strip
            .lines
            .end
            .checked_sub(1)
            .and_then(at)
            .zip(at(strip.lines.start));

        strip.closed = strip.lines.len() >= MIN_CLOSED_SEGMENTS
            && ends.is_some_and(|(last, first)| joins(last, first));
    }
    strips
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{Color, Layer, Stroke};

    fn line(start: [f64; 2], end: [f64; 2], alpha: u8, stroke: Stroke) -> Line {
        Line {
            start: Point3::new(start[0], start[1], 0.0),
            end: Point3::new(end[0], end[1], 0.0),
            color: Color::from_rgba8(200, 10, 10, alpha),
            width: 2.0,
            layer: Layer::Model,
            pick: None,
            stroke,
        }
    }

    fn solid(start: [f64; 2], end: [f64; 2]) -> Line {
        line(start, end, 255, Stroke::Solid)
    }

    fn words(strips: &LineStrips<'_>) -> Vec<(f32, f32, u32)> {
        strips
            .points(Point3::ZERO, 0)
            .map(|record| {
                let float = |at: usize| f32::from_le_bytes(record[at..at + 4].try_into().unwrap());
                let word = u32::from_le_bytes(record[20..24].try_into().unwrap());
                (float(0), float(4), word & (DRAWN | LINKED))
            })
            .collect()
    }

    #[test]
    fn a_polyline_shares_its_inner_points_and_a_lone_segment_costs_what_it_did() {
        let lines = [
            solid([0.0, 0.0], [1.0, 0.0]),
            solid([1.0, 0.0], [1.0, 1.0]),
            solid([1.0, 1.0], [2.0, 1.0]),
            solid([5.0, 5.0], [6.0, 5.0]),
        ];

        let strips = LineStrips::of(&lines, 64, Rows::Shared);

        assert_eq!(strips.strips.len(), 2);
        assert_eq!(strips.point_count(), 2 + 4 + 2);
        assert_eq!(line_instances(strips.point_count()), 5);
        assert_eq!(strips.keys.len(), 1);
        assert_eq!(
            words(&strips),
            vec![
                (0.0, 0.0, 0),
                (0.0, 0.0, DRAWN | LINKED),
                (1.0, 0.0, DRAWN | LINKED),
                (1.0, 1.0, DRAWN | LINKED),
                (2.0, 1.0, 0),
                (5.0, 5.0, DRAWN | LINKED),
                (6.0, 5.0, 0),
                (0.0, 0.0, 0),
            ]
        );
    }

    #[test]
    fn a_closed_loop_carries_its_closing_neighbours_on_both_sides() {
        let lines = [
            solid([0.0, 0.0], [1.0, 0.0]),
            solid([1.0, 0.0], [1.0, 1.0]),
            solid([1.0, 1.0], [0.0, 0.0]),
        ];

        let strips = LineStrips::of(&lines, 64, Rows::Shared);

        assert_eq!(
            strips.strips,
            vec![Strip {
                lines: 0..3,
                closed: true
            }]
        );
        assert_eq!(
            words(&strips),
            vec![
                (0.0, 0.0, 0),
                (1.0, 1.0, LINKED),
                (0.0, 0.0, DRAWN | LINKED),
                (1.0, 0.0, DRAWN | LINKED),
                (1.0, 1.0, DRAWN | LINKED),
                (0.0, 0.0, LINKED),
                (1.0, 0.0, 0),
                (0.0, 0.0, 0),
            ]
        );
    }

    #[test]
    fn only_touching_segments_of_one_style_and_stroke_join() {
        let dashed = Stroke::Dashed { along: 0.0 };
        let wider = Line {
            width: 3.0,
            ..solid([2.0, 0.0], [3.0, 0.0])
        };

        let lines = [
            solid([0.0, 0.0], [1.0, 0.0]),
            solid([1.0, 0.0], [2.0, 0.0]),
            wider,
            line([3.0, 0.0], [4.0, 0.0], 255, dashed),
            solid([4.0, 0.0], [5.0, 0.0]),
            solid([5.5, 0.0], [6.0, 0.0]),
            solid([6.0, 0.0], [6.0, 0.0]),
            solid([6.0, 0.0], [7.0, 0.0]),
        ];

        let strips = LineStrips::of(&lines, 64, Rows::Shared);

        assert_eq!(
            strips
                .strips
                .iter()
                .map(|strip| strip.lines.clone())
                .collect::<Vec<_>>(),
            vec![0..2, 2..3, 3..4, 4..5, 5..6, 6..7, 7..8]
        );
    }

    #[test]
    fn invisible_segments_follow_the_shown_ones_and_never_join_them() {
        let lines = [
            line([0.0, 0.0], [1.0, 0.0], 0, Stroke::Solid),
            solid([1.0, 0.0], [2.0, 0.0]),
            solid([2.0, 0.0], [3.0, 0.0]),
        ];

        let strips = LineStrips::of(&lines, 64, Rows::Shared);

        assert_eq!(strips.segments(), (2, 3));
        assert_eq!(strips.shown_instances(), 3);
        assert_eq!(
            strips
                .strips
                .iter()
                .map(|strip| strip.lines.clone())
                .collect::<Vec<_>>(),
            vec![0..2, 2..3]
        );
    }

    #[test]
    fn hidden_runs_cover_the_shown_strips_dashed_where_hidden_across_their_undrawn_ends() {
        let hidden = Stroke::DashedWhereHidden {
            along: 0.0,
            seen_dashed: false,
        };
        let lines = [
            line([0.0, 0.0], [0.0, 1.0], 255, hidden),
            line([0.0, 1.0], [0.0, 2.0], 255, hidden),
            line([1.0, 0.0], [1.0, 1.0], 0, hidden),
            line([2.0, 0.0], [2.0, 1.0], 255, hidden),
            solid([3.0, 0.0], [3.0, 1.0]),
            line([4.0, 0.0], [4.0, 1.0], 255, hidden),
            line([5.0, 0.0], [5.0, 1.0], 255, Stroke::Dashed { along: 0.0 }),
        ];

        let strips = LineStrips::of(&lines, 64, Rows::Shared);

        assert_eq!(strips.hidden_runs(), vec![0..4, 7..8]);
        assert!(
            LineStrips::of(&lines[4..5], 64, Rows::Shared)
                .hidden_runs()
                .is_empty()
        );
    }

    #[test]
    fn simplified_strips_stay_within_the_tolerance_keep_where_the_pick_changes_and_drop_specks() {
        let segments = 256;
        let corner = |index: usize| {
            let angle = std::f64::consts::TAU * (index % segments) as f64 / segments as f64;
            [10.0 * angle.cos(), 10.0 * angle.sin()]
        };

        let lines: Vec<Line> = (0..segments)
            .map(|index| Line {
                pick: PickId::from_index(index / 128),
                ..solid(corner(index), corner(index + 1))
            })
            .collect();
        let speck = [
            solid([20.0, 20.0], [20.03, 20.0]),
            solid([20.03, 20.0], [20.03, 20.03]),
        ];

        let with_speck: Vec<Line> = lines.iter().chain(&speck).cloned().collect();
        let strips = LineStrips::of(&with_speck, 64, Rows::Shared);
        let tolerance = 0.05;

        let simplified = strips.simplified(tolerance);
        let kept: Vec<Point3> = simplified.iter().map(|line| line.start).collect();
        let distance_to_kept = |point: Point3| {
            simplified
                .iter()
                .map(|line| distance_to_segment(point, line.start, line.end))
                .fold(f64::INFINITY, f64::min)
        };

        assert_eq!(strips.shown_segments(), segments + speck.len());
        assert!(simplified.iter().all(|line| line.start.x < 15.0));
        assert!(simplified.len() < segments / 4, "{} kept", simplified.len());
        assert!(simplified.len() > 8);
        assert!(
            lines
                .iter()
                .all(|line| distance_to_kept(line.start) <= tolerance)
        );
        assert!(kept.contains(&lines[128].start));
        assert!(simplified.iter().all(|line| {
            line.pick
                == lines
                    .iter()
                    .find(|original| original.start == line.start)
                    .unwrap()
                    .pick
        }));
        assert_eq!(simplified.last().unwrap().end, lines[0].start);
        assert_eq!(
            LineStrips::of(&simplified, 64, Rows::Shared).strips,
            vec![Strip {
                lines: 0..simplified.len(),
                closed: true
            }]
        );
    }

    fn rows(strips: &LineStrips<'_>) -> Vec<u32> {
        strips
            .points(Point3::ZERO, 0)
            .map(|record| u32::from_le_bytes(record[20..24].try_into().unwrap()))
            .collect()
    }

    #[test]
    fn per_pick_rows_give_each_picked_line_its_own_row_and_keep_the_strips_of_one_look() {
        let picked = |index: usize, line: Line| Line {
            pick: PickId::from_index(index),
            ..line
        };
        let lines = [
            picked(0, solid([0.0, 0.0], [1.0, 0.0])),
            picked(1, solid([1.0, 0.0], [1.0, 1.0])),
            picked(1, solid([1.0, 1.0], [0.0, 1.0])),
            picked(2, solid([0.0, 1.0], [0.0, 0.0])),
            solid([3.0, 0.0], [4.0, 0.0]),
            solid([5.0, 0.0], [6.0, 0.0]),
            picked(3, line([7.0, 0.0], [8.0, 0.0], 0, Stroke::Solid)),
        ];

        let shared = LineStrips::of(&lines, 64, Rows::Shared);
        let per_pick = LineStrips::of(&lines, 64, Rows::PerPick);

        assert_eq!(per_pick.strips, shared.strips);
        assert_eq!(
            per_pick.strips.first(),
            Some(&Strip {
                lines: 0..4,
                closed: true
            })
        );
        assert_eq!(shared.keys.len(), 2);
        assert_eq!(per_pick.keys.len(), 5);
        assert_eq!(
            per_pick
                .picked_rows()
                .iter()
                .map(|row| (row.pick, row.row))
                .collect::<Vec<_>>(),
            vec![(1, 0), (2, 1), (3, 2)]
        );
        assert!(
            per_pick
                .picked_rows()
                .iter()
                .all(|row| row.texel == LineStyle::of(&lines[0]).texel())
        );
        assert_eq!(
            rows(&per_pick)
                .iter()
                .map(|word| word & !(DRAWN | LINKED))
                .collect::<Vec<_>>(),
            vec![
                0,
                2 | RESTYLED,
                RESTYLED,
                1 | RESTYLED,
                1 | RESTYLED,
                2 | RESTYLED,
                RESTYLED,
                RESTYLED,
                3 | RESTYLED,
                3 | RESTYLED,
                3 | RESTYLED,
                3 | RESTYLED,
                4 | RESTYLED,
                4 | RESTYLED,
                0,
            ]
        );
    }

    #[test]
    fn coarser_levels_draw_with_the_rows_of_the_full_level() {
        let speck = Line {
            width: 5.0,
            ..solid([20.0, 20.0], [20.001, 20.0])
        };
        let corner = |index: usize| {
            let angle = std::f64::consts::TAU * index as f64 / 64.0;
            [10.0 * angle.cos(), 10.0 * angle.sin()]
        };

        let lines: Vec<Line> = std::iter::once(speck)
            .chain((0..64).map(|index| solid(corner(index), corner(index + 1))))
            .collect();

        let full = LineStrips::of(&lines, 64, Rows::Shared);
        let simplified = full.simplified(0.5);

        let coarser = full.coarser(&simplified);

        assert!(simplified.iter().all(|line| line.width == 2.0));
        assert_eq!(full.keys.len(), 2);
        assert!(
            rows(&coarser)
                .iter()
                .filter(|word| *word & DRAWN != 0)
                .all(|word| word & (RESTYLED - 1) == 1)
        );
        assert!(
            rows(&LineStrips::of(&simplified, 64, Rows::Shared))
                .iter()
                .filter(|word| *word & DRAWN != 0)
                .all(|word| word & (RESTYLED - 1) == 0)
        );
    }

    #[test]
    fn styles_past_what_the_texture_holds_are_left_out_with_their_lines() {
        let lines: Vec<Line> = (0..6)
            .map(|index| Line {
                width: 1.0 + index as f32,
                ..solid([index as f64, 0.0], [index as f64, 1.0])
            })
            .collect();

        let strips = LineStrips::of(&lines, 2, Rows::Shared);

        assert_eq!(strips.keys.len(), 4);
        assert_eq!(strips.segments(), (4, 4));
        assert_eq!(strips.texels().len(), 4);
    }
}
