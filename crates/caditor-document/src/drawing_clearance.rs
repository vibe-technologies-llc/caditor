use std::f64::consts::{PI, TAU};

use ahash::AHashMap;
use caditor_geometry::{Point2, Vector2};
use caditor_kernel::{Curve2, SamplingTolerance, ViewPiece};
use caditor_sketch::annotation::{Footprint, Obstacles};

use crate::{
    drawing_auxiliaries::drawn_break_lines,
    drawing_dimensions::{
        DIMENSION_TEXT_HEIGHT, DrawnLines, SheetAnnotation, arc_point, text_corners,
    },
    drawing_sections::drawn_symmetry_line,
    drawing_sheet::{PlacedView, SheetMark, SheetPlan, SheetText},
    drawings::Annotation,
    tally,
};

pub(crate) const LABEL_CLEARANCE: f64 = 0.5;
const LABEL_CELL: f64 = 4.0;
const LINE_CELL: f64 = 2.0;
const LINE_CHORD: f64 = 0.1;
const LINE_ANGLE: f64 = PI / 18.0;
const MARK_STEP: f64 = PI / 16.0;
const DEGENERATE: f64 = 1e-9;
const SHORTEST_PIECE: f64 = 1e-6;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Clash {
    Clear,
    OnLine,
    OnText,
}

pub(crate) type Segment = (Point2, Point2);
type CellKey = (i64, i64);

struct SheetLines {
    reach: (Point2, Point2),
    segments: Vec<(Segment, Option<Annotation>)>,
    cells: AHashMap<CellKey, Vec<usize>>,
}

impl SheetLines {
    fn new(reach: (Point2, Point2)) -> Self {
        Self {
            reach,
            segments: Vec::new(),
            cells: AHashMap::new(),
        }
    }

    fn cell_size() -> f64 {
        LINE_CELL * DIMENSION_TEXT_HEIGHT
    }

    fn cell_of(at: f64) -> i64 {
        (at / Self::cell_size()).floor() as i64
    }

    fn add(&mut self, (from, to): Segment, owner: Option<Annotation>) {
        if !(from.is_finite() && to.is_finite()) {
            return;
        }

        let Some((from, to)) = clipped((from, to), self.reach) else {
            return;
        };
        let index = self.segments.len();

        self.segments.push(((from, to), owner));

        for cell in cells_along((from, to)) {
            self.cells.entry(cell).or_default().push(index);
        }
    }

    fn crossed_by(&self, around: &TextBox, except: Option<Annotation>) -> bool {
        let (low, high) = around.reach();

        let (low, high) = (low.max(self.reach.0), high.min(self.reach.1));

        if low.x > high.x || low.y > high.y {
            return false;
        }

        let columns = Self::cell_of(low.x)..=Self::cell_of(high.x);
        let rows = Self::cell_of(low.y)..=Self::cell_of(high.y);

        columns
            .flat_map(|column| rows.clone().map(move |row| (column, row)))
            .filter_map(|cell| self.cells.get(&cell))
            .flatten()
            .filter_map(|index| self.segments.get(*index))
            .filter(|(_, owner)| !excluded(*owner, except))
            .any(|(segment, _)| {
                tally::add(1);
                around.crossed(*segment)
            })
    }
}

fn excluded(owner: Option<Annotation>, except: Option<Annotation>) -> bool {
    owner.is_some() && owner == except
}

fn cells_along((from, to): Segment) -> Vec<CellKey> {
    let size = SheetLines::cell_size();
    let (left, right) = if from.x <= to.x {
        (from, to)
    } else {
        (to, from)
    };

    let run = right.x - left.x;
    let height_at = |x: f64| {
        if run <= DEGENERATE {
            left.y
        } else {
            left.y + (right.y - left.y) * ((x - left.x) / run)
        }
    };

    let mut cells = Vec::new();

    for column in SheetLines::cell_of(left.x)..=SheetLines::cell_of(right.x) {
        let (enter, leave) = if run <= DEGENERATE {
            (left.y, right.y)
        } else {
            let start = (column as f64 * size).max(left.x);
            let end = ((column as f64 + 1.0) * size).min(right.x);
            (height_at(start), height_at(end))
        };

        let rows = SheetLines::cell_of(enter.min(leave))..=SheetLines::cell_of(enter.max(leave));

        cells.extend(rows.map(|row| (column, row)));
    }
    cells
}

fn clipped((from, to): Segment, reach: (Point2, Point2)) -> Option<Segment> {
    let along = to - from;

    clip_span((from, to), reach).map(|(enter, leave)| (from + along * enter, from + along * leave))
}

pub(crate) fn clip_span((from, to): Segment, (low, high): (Point2, Point2)) -> Option<(f64, f64)> {
    let along = to - from;
    let mut enter: f64 = 0.0;
    let mut leave: f64 = 1.0;

    for (start, step, (least, most)) in [
        (from.x, along.x, (low.x, high.x)),
        (from.y, along.y, (low.y, high.y)),
    ] {
        if step.abs() <= DEGENERATE {
            if start < least || start > most {
                return None;
            }

            continue;
        }

        let first = (least - start) / step;
        let second = (most - start) / step;

        enter = enter.max(first.min(second));
        leave = leave.min(first.max(second));

        if enter > leave {
            return None;
        }
    }
    Some((enter, leave))
}

#[derive(Clone, Copy, Debug)]
struct TextBox {
    centre: Point2,
    along: Vector2,
    half: Vector2,
}

impl TextBox {
    fn of(text: &SheetText) -> Self {
        let [low, _, high, _] = text_corners(text);
        let along = Vector2::from_angle(text.angle);
        let up = along.perp();

        let span = high - low;
        Self {
            centre: (low + high) / 2.0,
            along,
            half: Vector2::new(span.dot(along).abs(), span.dot(up).abs()) / 2.0
                + Vector2::splat(label_margin()),
        }
    }

    fn local(&self, point: Point2) -> Vector2 {
        let offset = point - self.centre;
        Vector2::new(offset.dot(self.along), offset.dot(self.along.perp()))
    }

    fn reach(&self) -> (Point2, Point2) {
        let up = self.along.perp();
        let extent = Vector2::new(
            (self.along.x * self.half.x).abs() + (up.x * self.half.y).abs(),
            (self.along.y * self.half.x).abs() + (up.y * self.half.y).abs(),
        );
        (self.centre - extent, self.centre + extent)
    }

    fn crossed(&self, segment: Segment) -> bool {
        self.span_inside(segment).is_some()
    }

    fn span_inside(&self, (from, to): Segment) -> Option<(f64, f64)> {
        clip_span((self.local(from), self.local(to)), (-self.half, self.half))
    }

    fn holds(&self, point: Point2) -> bool {
        let local = self.local(point);
        local.x.abs() <= self.half.x && local.y.abs() <= self.half.y
    }

    fn arc_inside(
        &self,
        center: Point2,
        radius: f64,
        (start, sweep): (f64, f64),
    ) -> Vec<(f64, f64)> {
        let centre = self.local(center);
        let turn = self.along.y.atan2(self.along.x);

        let across = [-self.half.x, self.half.x]
            .into_iter()
            .map(|side| (side - centre.x) / radius)
            .filter(|share| share.abs() <= 1.0)
            .flat_map(|share| {
                let angle = share.acos();
                [angle, -angle]
            });
        let up = [-self.half.y, self.half.y]
            .into_iter()
            .map(|side| (side - centre.y) / radius)
            .filter(|share| share.abs() <= 1.0)
            .flat_map(|share| {
                let angle = share.asin();
                [angle, PI - angle]
            });

        let mut breaks: Vec<f64> = across
            .chain(up)
            .map(|angle| (angle + turn - start).rem_euclid(TAU))
            .filter(|along| *along > 0.0 && *along < sweep)
            .chain([0.0, sweep])
            .collect();

        breaks.sort_by(f64::total_cmp);
        breaks
            .windows(2)
            .filter_map(|pair| match pair {
                [from, to] if to > from => Some((*from, *to)),
                _ => None,
            })
            .filter(|(from, to)| self.holds(arc_point(center, radius, start + (from + to) / 2.0)))
            .collect()
    }
}

fn label_margin() -> f64 {
    LABEL_CLEARANCE * DIMENSION_TEXT_HEIGHT / 2.0
}

fn label_footprint(text: &SheetText) -> Footprint {
    let [first, others @ ..] = text_corners(text);

    let (low, high) = others
        .into_iter()
        .fold((first, first), |(low, high), corner| {
            (low.min(corner), high.max(corner))
        });
    Footprint {
        center: (low + high) / 2.0,
        half: (high - low) / 2.0 + Vector2::splat(label_margin()),
    }
}

fn polyline(points: Vec<Point2>) -> Vec<Segment> {
    points
        .windows(2)
        .filter_map(|pair| match pair {
            [from, to] => Some((*from, *to)),
            _ => None,
        })
        .collect()
}

fn arc_segments(center: Point2, radius: f64, (start, end): (f64, f64)) -> Vec<Segment> {
    let sweep = end - start;
    let steps = (sweep.abs() / MARK_STEP).ceil().clamp(1.0, TAU / MARK_STEP) as usize;

    polyline(
        (0..=steps)
            .map(|step| arc_point(center, radius, start + sweep * step as f64 / steps as f64))
            .collect(),
    )
}

fn mark_segments(mark: &SheetMark) -> Vec<Segment> {
    match *mark {
        SheetMark::Line(from, to) => vec![(from, to)],
        SheetMark::Circle { center, radius } => arc_segments(center, radius, (0.0, TAU)),
        SheetMark::Arc {
            center,
            radius,
            start,
            end,
        } => arc_segments(center, radius, (start, end)),
    }
}

fn piece_segments(piece: &ViewPiece, placed: &PlacedView) -> Vec<Segment> {
    match piece.curve {
        Curve2::Line(_) => vec![(
            placed.on_sheet(piece.curve.point(piece.range.start())),
            placed.on_sheet(piece.curve.point(piece.range.end())),
        )],

        _ => {
            let chord = LINE_CHORD / placed.scale.max(f64::MIN_POSITIVE);
            let tolerance = SamplingTolerance::new(chord, LINE_ANGLE)
                .unwrap_or_else(|| SamplingTolerance::for_extent(1.0));

            polyline(
                piece
                    .curve
                    .sample(piece.range, &tolerance)
                    .into_iter()
                    .map(|sample| placed.on_sheet(sample.point))
                    .collect(),
            )
        }
    }
}

fn outside(mut inside: Vec<(f64, f64)>, total: f64) -> Vec<(f64, f64)> {
    inside.sort_by(|left, right| left.0.total_cmp(&right.0));

    let mut kept = Vec::new();
    let mut from: f64 = 0.0;

    for (enter, leave) in inside {
        if enter > from {
            kept.push((from, enter));
        }

        from = from.max(leave);
    }

    if total > from {
        kept.push((from, total));
    }
    kept
}

fn overlapping((low, high): (Point2, Point2), (least, most): (Point2, Point2)) -> bool {
    low.x <= most.x && least.x <= high.x && low.y <= most.y && least.y <= high.y
}

fn sheet_reach(plan: &SheetPlan) -> (Point2, Point2) {
    let margin = Vector2::splat(SheetLines::cell_size());
    (
        Point2::ZERO - margin,
        Point2::new(plan.width, plan.height) + margin,
    )
}

fn stands(laid: &SheetAnnotation) -> bool {
    laid.problem.is_none() || matches!(laid.annotation, Annotation::Note(_))
}

#[derive(Clone, Debug, Default)]
pub struct ValueGaps {
    reach: Option<(Point2, Point2)>,
    boxes: Vec<(Option<Annotation>, TextBox)>,
    cells: AHashMap<CellKey, Vec<usize>>,
}

impl ValueGaps {
    pub(crate) fn of(annotations: &[SheetAnnotation], sheet: (Point2, Point2)) -> Self {
        let mut gaps = Self::default();

        for laid in annotations.iter().filter(|laid| stands(laid)) {
            for text in &laid.texts {
                gaps.add(Some(laid.annotation), TextBox::of(text), sheet);
            }
        }
        gaps
    }

    fn add(&mut self, owner: Option<Annotation>, around: TextBox, sheet: (Point2, Point2)) {
        let (low, high) = around.reach();

        if !(low.is_finite() && high.is_finite()) {
            return;
        }

        let (low, high) = (low.max(sheet.0), high.min(sheet.1));

        if low.x > high.x || low.y > high.y {
            return;
        }

        let index = self.boxes.len();
        let rows = SheetLines::cell_of(low.y)..=SheetLines::cell_of(high.y);

        for column in SheetLines::cell_of(low.x)..=SheetLines::cell_of(high.x) {
            for row in rows.clone() {
                self.cells.entry((column, row)).or_default().push(index);
            }
        }

        self.reach = Some(match self.reach {
            Some((least, most)) => (least.min(low), most.max(high)),
            None => (low, high),
        });
        self.boxes.push((owner, around));
    }

    fn near(&self, (from, to): Segment) -> Vec<usize> {
        let Some(reach) = self.reach else {
            return Vec::new();
        };

        if !(from.is_finite() && to.is_finite()) {
            return Vec::new();
        }

        let Some(inside) = clipped((from, to), reach) else {
            return Vec::new();
        };

        let mut near: Vec<usize> = cells_along(inside)
            .into_iter()
            .filter_map(|cell| self.cells.get(&cell))
            .flatten()
            .copied()
            .collect();

        near.sort_unstable();
        near.dedup();
        near
    }

    fn crossed(&self, segment: Segment) -> bool {
        self.near(segment)
            .into_iter()
            .filter_map(|index| self.boxes.get(index))
            .any(|(_, around)| {
                tally::add(1);
                around.crossed(segment)
            })
    }

    pub(crate) fn segment_pieces(
        &self,
        (from, to): Segment,
        except: Option<Annotation>,
    ) -> Vec<Segment> {
        let length = from.distance(to);

        let inside: Vec<(f64, f64)> = self
            .near((from, to))
            .into_iter()
            .filter_map(|index| self.boxes.get(index))
            .filter(|(owner, _)| !excluded(*owner, except))
            .filter_map(|(_, around)| {
                tally::add(1);
                around.span_inside((from, to))
            })
            .filter(|(enter, leave)| (leave - enter) * length > SHORTEST_PIECE)
            .collect();

        if inside.is_empty() {
            return vec![(from, to)];
        }

        let at = |share: f64| {
            if share <= 0.0 {
                from
            } else if share >= 1.0 {
                to
            } else {
                from + (to - from) * share
            }
        };
        outside(inside, 1.0)
            .into_iter()
            .filter(|(enter, leave)| (leave - enter) * length > SHORTEST_PIECE)
            .map(|(enter, leave)| (at(enter), at(leave)))
            .collect()
    }

    fn arc_pieces(
        &self,
        center: Point2,
        radius: f64,
        (start, end): (f64, f64),
        except: Option<Annotation>,
    ) -> Vec<(f64, f64)> {
        let sweep = end - start;
        let whole = vec![(start, end)];

        if !(center.is_finite() && radius > 0.0 && sweep > 0.0 && sweep.is_finite()) {
            return whole;
        }

        let circle = (
            center - Vector2::splat(radius),
            center + Vector2::splat(radius),
        );
        let inside: Vec<(f64, f64)> = self
            .boxes
            .iter()
            .filter(|(owner, around)| {
                !excluded(*owner, except) && overlapping(around.reach(), circle)
            })
            .flat_map(|(_, around)| {
                tally::add(1);
                around.arc_inside(center, radius, (start, sweep))
            })
            .filter(|(enter, leave)| (leave - enter) * radius > SHORTEST_PIECE)
            .collect();

        if inside.is_empty() {
            return whole;
        }
        outside(inside, sweep)
            .into_iter()
            .filter(|(enter, leave)| (leave - enter) * radius > SHORTEST_PIECE)
            .map(|(enter, leave)| {
                let last = if leave >= sweep { end } else { start + leave };
                (start + enter, last)
            })
            .collect()
    }

    pub(crate) fn broken(&self, mark: SheetMark, except: Option<Annotation>) -> Vec<SheetMark> {
        match mark {
            SheetMark::Line(from, to) => self
                .segment_pieces((from, to), except)
                .into_iter()
                .map(|(from, to)| SheetMark::Line(from, to))
                .collect(),
            SheetMark::Arc {
                center,
                radius,
                start,
                end,
            } => self
                .arc_pieces(center, radius, (start, end), except)
                .into_iter()
                .map(|(start, end)| SheetMark::Arc {
                    center,
                    radius,
                    start,
                    end,
                })
                .collect(),
            SheetMark::Circle { .. } => vec![mark],
        }
    }
}

impl SheetPlan {
    pub fn value_gaps(&self) -> ValueGaps {
        ValueGaps::of(&self.annotations, sheet_reach(self))
    }
}

pub(crate) struct Clearance {
    sheet: (Point2, Point2),
    labels: Obstacles,
    texts: ValueGaps,
    lines: SheetLines,
    arrows: SheetLines,
}

impl Clearance {
    pub(crate) fn of_sheet(plan: &SheetPlan, lines: &DrawnLines<'_>, hidden: bool) -> Self {
        let sheet = sheet_reach(plan);
        let mut clearance = Self {
            sheet,
            labels: Obstacles::new(LABEL_CELL * DIMENSION_TEXT_HEIGHT),
            texts: ValueGaps::default(),
            lines: SheetLines::new(sheet),
            arrows: SheetLines::new(sheet),
        };

        for placed in &plan.views {
            let Some(view_lines) = lines.get(&placed.view) else {
                continue;
            };

            for piece in view_lines.drawn_pieces(hidden) {
                for segment in piece_segments(piece, placed) {
                    clearance.lines.add(segment, None);
                }
            }

            if let Some(segment) = drawn_symmetry_line(view_lines, placed) {
                clearance.lines.add(segment, None);
            }

            for line in drawn_break_lines(view_lines, placed) {
                for segment in line.iter().copied().zip(line.iter().skip(1).copied()) {
                    clearance.lines.add(segment, None);
                }
            }
        }

        for cutting in &plan.cutting {
            for segment in cutting.chain_segments() {
                clearance.lines.add(segment, None);
            }

            for end in &cutting.ends {
                clearance.lines.add(*end, None);
            }
        }

        clearance.add_drawn(&plan.marks, &plan.texts);
        clearance
    }

    pub(crate) fn add(&mut self, laid: &SheetAnnotation) {
        self.add_drawn(&laid.marks, &laid.texts);
    }

    pub(crate) fn add_dimension(&mut self, laid: &SheetAnnotation, lines: usize) {
        self.add_drawn(laid.marks.get(..lines).unwrap_or(&laid.marks), &laid.texts);
    }

    pub(crate) fn add_arrows(&mut self, owner: Annotation, arrows: &[SheetMark]) {
        for segment in arrows.iter().flat_map(mark_segments) {
            self.arrows.add(segment, Some(owner));
        }
    }

    fn add_drawn(&mut self, marks: &[SheetMark], texts: &[SheetText]) {
        for text in texts {
            self.labels.add(label_footprint(text));
            self.texts.add(None, TextBox::of(text), self.sheet);
        }

        for segment in marks.iter().flat_map(mark_segments) {
            self.lines.add(segment, None);
        }
    }

    pub(crate) fn clash(
        &self,
        owner: Annotation,
        texts: &[SheetText],
        moving_arrows: &[SheetMark],
    ) -> Clash {
        let boxes: Vec<TextBox> = texts.iter().map(TextBox::of).collect();

        let on_text = texts
            .iter()
            .any(|text| self.labels.overlap(&label_footprint(text)) > 0.0)
            || boxes
                .iter()
                .any(|around| self.arrows.crossed_by(around, Some(owner)))
            || moving_arrows
                .iter()
                .flat_map(mark_segments)
                .any(|segment| self.texts.crossed(segment));

        if on_text {
            Clash::OnText
        } else if boxes
            .iter()
            .any(|around| self.lines.crossed_by(around, None))
        {
            Clash::OnLine
        } else {
            Clash::Clear
        }
    }
}
