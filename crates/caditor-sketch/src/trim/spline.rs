use std::cmp::Ordering;

use ahash::AHashSet;
use caditor_geometry::{Point2, Vector3, larger};

use crate::{
    constraint::Constraint,
    curve::{BSpline, Faceting, MAX_SPLINE_DEGREE, MIN_CLOSED_POINTS, Periodic, conic_weight},
    entity::{Entity, MIN_PIECE_POINTS, Role, SplineKind},
    id::{ConstraintId, EntityId},
    intersect::closest_spline_parameter,
    sketch::{DetachedConstraint, Sketch, SketchError},
    trim::{Cut, Piece, Reach, TOLERANCE, TrimError, Trimmed, keeps_spline_shape},
};

const KNOT_SNAP: f64 = 1e-9;
const SAME_POINT: f64 = 1e-9;
const UNIFORM_SLACK: f64 = 1e-9;
const CLOSED_TURNS: usize = 2;
const END_SAMPLES: usize = 256;
const MAX_DOUBLINGS: i32 = 40;
const WINDOW_SAMPLES: usize = 64;
const REACH_MARGIN: f64 = 2.0;

mod carrier;

pub(crate) use carrier::SplineCarrier;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct SplineCourse {
    pub(super) spline: BSpline,
    pub(super) closed: bool,
    pub(super) length: f64,
}

impl SplineCourse {
    pub(super) fn new(spline: BSpline, closed: bool) -> Self {
        let length = spline.length();
        Self {
            spline,
            closed,
            length,
        }
    }

    pub(super) fn reach_of(spline: &BSpline) -> f64 {
        spline
            .control_points()
            .iter()
            .map(|point| point.x.abs().max(point.y.abs()))
            .fold(0.0, larger)
    }

    pub(super) fn extent(&self) -> f64 {
        Self::reach_of(&self.spline)
    }

    pub(super) fn parameter(&self, point: Point2) -> f64 {
        let parameter = closest_spline_parameter(&self.spline, point);
        if self.closed && parameter >= 1.0 {
            0.0
        } else {
            parameter
        }
    }

    pub(super) fn at(&self, parameter: f64) -> Point2 {
        let parameter = if self.closed {
            parameter.rem_euclid(1.0)
        } else {
            parameter
        };
        self.spline.point_at(parameter)
    }

    pub(super) fn faceted(&self, from: f64, to: f64, faceting: Faceting) -> Vec<Point2> {
        let share = (to - from).abs();
        let segments = (faceting.spline_segments(&self.spline) as f64 * share)
            .ceil()
            .max(1.0) as usize;
        (0..=segments)
            .map(|index| self.at(from + (to - from) * index as f64 / segments as f64))
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Knotted {
    degree: usize,
    knots: Vec<f64>,
    points: Vec<Vector3>,
}

impl Knotted {
    pub(crate) fn of(spline: &BSpline) -> Self {
        let weights = spline.weights();
        let points = spline
            .control_points()
            .iter()
            .enumerate()
            .map(|(index, point)| {
                let weight = weights
                    .and_then(|weights| weights.get(index))
                    .copied()
                    .unwrap_or(1.0);
                (*point * weight).extend(weight)
            })
            .collect();
        Self {
            degree: spline.degree(),
            knots: spline.knots().to_vec(),
            points,
        }
    }

    fn periodic(points: &[Point2], degree: usize, spans: &[f64], turns: usize) -> Option<Self> {
        let count = points.len();

        if count < MIN_CLOSED_POINTS || spans.len() != count || count < degree {
            return None;
        }

        let total_span: f64 = spans.iter().sum();
        let starts: Vec<f64> = spans
            .iter()
            .scan(0.0, |reached, span| {
                let start = *reached / total_span;

                *reached += span;
                Some(start)
            })
            .collect();
        let total = count * turns + degree;
        let wrapped = (0..total)
            .map(|index| points.get(index % count).map(|point| point.extend(1.0)))
            .collect::<Option<Vec<_>>>()?;

        let knots = (0..=total + degree)
            .map(|index| {
                let looped = index + count - degree;
                Some(starts.get(looped % count)? + (looped / count) as f64 - 1.0)
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            degree,
            knots,
            points: wrapped,
        })
    }

    fn unrolled(periodic: &Periodic, turns: usize) -> Option<Self> {
        let period = periodic.controls.len();
        let width = periodic.width()?;
        let added = period * turns.checked_sub(1)?;

        if period == 0 || periodic.knots.len() < period {
            return None;
        }

        let mut knots = periodic.knots.clone();

        for index in knots.len()..knots.len() + added {
            let turned = *knots.get(index - period)? + 1.0;

            knots.push(turned);
        }

        let points = (0..width + added)
            .map(|index| {
                periodic
                    .controls
                    .get(index % period)
                    .map(|point| point.extend(1.0))
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            degree: periodic.degree,
            knots,
            points,
        })
    }

    pub(crate) fn domain(&self) -> Option<(f64, f64)> {
        Some((
            *self.knots.get(self.degree)?,
            *self.knots.get(self.points.len())?,
        ))
    }

    pub(crate) fn end_span(&self, at_end: bool) -> Option<f64> {
        let (low, high) = self.domain()?;

        let inner = self
            .knots
            .iter()
            .copied()
            .filter(|knot| *knot > low && *knot < high);
        let width = if at_end {
            high - inner.fold(low, larger)
        } else {
            inner.fold(high, f64::min) - low
        };
        (width > 0.0).then_some(width)
    }

    fn span_at(&self, parameter: f64) -> Option<usize> {
        let last = self.points.len().checked_sub(1)?;
        let above = self.knots.partition_point(|knot| *knot <= parameter);
        Some(above.saturating_sub(1).clamp(self.degree.min(last), last))
    }

    pub(crate) fn homogeneous_at(&self, parameter: f64) -> Option<Vector3> {
        self.blossom(self.span_at(parameter)?, &vec![parameter; self.degree])
    }

    fn blossom(&self, span: usize, arguments: &[f64]) -> Option<Vector3> {
        let degree = self.degree;
        let first = span.checked_sub(degree)?;
        let mut points = self.points.get(first..=span)?.to_vec();

        for level in 1..=degree {
            let argument = *arguments.get(level - 1)?;

            for local in (level..=degree).rev() {
                let index = first + local;
                let low = *self.knots.get(index)?;
                let high = *self.knots.get(index + degree + 1 - level)?;

                let share = if high > low {
                    (argument - low) / (high - low)
                } else {
                    0.0
                };
                let previous = *points.get(local - 1)?;
                let current = points.get_mut(local)?;

                *current = previous.lerp(*current, share);
            }
        }
        points.get(degree).copied()
    }

    pub(crate) fn inserted(&self, parameter: f64) -> Option<Inserted> {
        let degree = self.degree;
        let span = self.span_at(parameter)?;

        let first = (span + 1).checked_sub(degree)?;
        let mut knots = self.knots.clone();

        knots.insert(span + 1, parameter);

        let points = (0..=self.points.len())
            .map(|index| {
                if index < first {
                    return self.points.get(index).copied();
                }

                if index > span {
                    return self.points.get(index.checked_sub(1)?).copied();
                }

                let low = *self.knots.get(index)?;
                let high = *self.knots.get(index + degree)?;

                let share = (parameter - low) / (high - low);
                let previous = *self.points.get(index.checked_sub(1)?)?;
                let current = *self.points.get(index)?;
                share.is_finite().then_some(previous.lerp(current, share))
            })
            .collect::<Option<Vec<_>>>()?;
        let part = Part {
            degree,
            sources: vec![None; points.len()],
            knots,
            points,
        };
        Some(Inserted {
            kind: part.kind(None, false)?,
            positions: part
                .points
                .iter()
                .map(|point| Part::position(*point))
                .collect::<Option<_>>()?,
            first,
            span,
        })
    }

    fn snapped(&self, parameter: f64) -> f64 {
        let Some((low, high)) = self.domain() else {
            return parameter;
        };

        let reach = KNOT_SNAP * (high - low);
        self.knots
            .iter()
            .copied()
            .filter(|knot| (*knot - parameter).abs() <= reach)
            .min_by(|a, b| (a - parameter).abs().total_cmp(&(b - parameter).abs()))
            .unwrap_or(parameter)
    }

    pub(crate) fn between(&self, from: f64, to: f64) -> Option<Part> {
        let (from, to) = (self.snapped(from), self.snapped(to));
        let (low, high) = self.domain()?;

        if from.partial_cmp(&to) != Some(Ordering::Less) {
            return None;
        }

        let degree = self.degree;
        let inner = |knot: &f64| *knot > from.max(low) && *knot < to.min(high);

        let knots: Vec<f64> = std::iter::repeat_n(from, degree + 1)
            .chain(self.knots.iter().copied().filter(inner))
            .chain(std::iter::repeat_n(to, degree + 1))
            .collect();
        let count = knots.len().checked_sub(degree + 1)?;
        let mut points = Vec::with_capacity(count);
        let mut sources = Vec::with_capacity(count);

        for index in 0..count {
            let window = knots.get(index + 1..=index + degree)?;
            let span = (index..=index + degree).find(
                |span| matches!(knots.get(*span..=*span + 1), Some([low, high]) if low < high),
            )?;
            let middle = (knots.get(span)? + knots.get(span + 1)?) / 2.0;

            let point = self.blossom(self.span_at(middle)?, window)?;
            let source = (0..self.points.len()).find(|old| {
                self.knots.get(old + 1..=old + degree) == Some(window)
                    && self.points.get(*old).is_some_and(|known| {
                        known.distance(point) <= SAME_POINT * known.length().max(1.0)
                    })
            });

            points.push(
                source
                    .and_then(|old| self.points.get(old))
                    .copied()
                    .unwrap_or(point),
            );
            sources.push(source);
        }
        Some(Part {
            degree,
            knots,
            points,
            sources,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Inserted {
    pub(crate) kind: SplineKind,
    pub(crate) positions: Vec<Point2>,
    pub(crate) first: usize,
    pub(crate) span: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Part {
    degree: usize,
    knots: Vec<f64>,
    points: Vec<Vector3>,
    sources: Vec<Option<usize>>,
}

impl Part {
    fn position(point: Vector3) -> Option<Point2> {
        let position = point.truncate() / point.z;
        (point.z > 0.0 && position.is_finite()).then_some(position)
    }

    pub(crate) fn spline(&self, rational: bool) -> Option<BSpline> {
        let (low, high) = (*self.knots.first()?, *self.knots.last()?);

        let width = high - low;

        if width.partial_cmp(&0.0) != Some(Ordering::Greater) {
            return None;
        }

        let positions = self
            .points
            .iter()
            .map(|point| Self::position(*point))
            .collect::<Option<Vec<_>>>()?;
        let weights = rational.then(|| self.points.iter().map(|point| point.z).collect());
        Some(BSpline::from_parts(
            positions,
            self.degree,
            self.knots.iter().map(|knot| (knot - low) / width).collect(),
            weights,
        ))
    }

    fn graded_kind(&self) -> Option<SplineKind> {
        let count = self.points.len();
        let spans: Vec<f64> = (self.degree..count)
            .map(|index| Some(self.knots.get(index + 1)? - self.knots.get(index)?))
            .collect::<Option<_>>()?;
        let total: f64 = spans.iter().sum();

        let spans: Vec<f64> = spans.iter().map(|span| span / total).collect();
        let uniform = spans
            .iter()
            .all(|span| (span * spans.len() as f64 - 1.0).abs() <= UNIFORM_SLACK);
        let canonical = SplineKind::graded(self.degree, count)?;

        if uniform {
            return Some(canonical);
        }
        (SplineKind::degree_is_valid(self.degree)
            && spans
                .iter()
                .all(|span| SplineKind::end_span_is_valid(*span)))
        .then_some(SplineKind::Graded {
            degree: self.degree,
            spans,
            closed: false,
        })
        .filter(|kind| kind.knots_stay_apart(count))
    }

    fn kind(&self, width: Option<f64>, rational: bool) -> Option<SplineKind> {
        let count = self.points.len();

        if rational {
            let [first, apex, last] = self.points.as_slice() else {
                return None;
            };

            let weight = apex.z / (first.z * last.z).sqrt();
            let rho = weight / (1.0 + weight);

            return (SplineKind::rho_is_valid(rho) && conic_weight(rho).is_some())
                .then_some(SplineKind::Conic { rho });
        }

        if count == self.degree + 1 && self.degree == MAX_SPLINE_DEGREE.min(count - 1) {
            return Some(SplineKind::OPEN);
        }

        if self.degree != MAX_SPLINE_DEGREE {
            return self.graded_kind();
        }

        if count < MIN_PIECE_POINTS {
            return None;
        }

        let spans: Vec<f64> = (self.degree..count)
            .map(|index| Some(self.knots.get(index + 1)? - self.knots.get(index)?))
            .collect::<Option<_>>()?;

        if !SplineKind::spans_are_valid(&spans) {
            return None;
        }

        let (lead, inner, trail) = match spans.as_slice() {
            [lead, inner @ .., trail] => (*lead, inner, *trail),
            _ => return None,
        };

        let unit = inner
            .first()
            .copied()
            .or(width.filter(|width| *width > 0.0))
            .unwrap_or(trail);
        let uniform = inner
            .iter()
            .all(|span| (span / unit - 1.0).abs() <= UNIFORM_SLACK);

        if !uniform {
            let total: f64 = spans.iter().sum();

            return Some(SplineKind::Knotted {
                spans: spans.iter().map(|span| span / total).collect(),
                closed: false,
            })
            .filter(|kind| kind.knots_stay_apart(count));
        }

        let (lead, trail) = (lead / unit, trail / unit);

        if (lead - 1.0).abs() <= UNIFORM_SLACK && (trail - 1.0).abs() <= UNIFORM_SLACK {
            return Some(SplineKind::OPEN);
        }
        (SplineKind::end_span_is_valid(lead) && SplineKind::end_span_is_valid(trail))
            .then_some(SplineKind::Piece { lead, trail })
            .filter(|kind| kind.knots_stay_apart(count))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Slot {
    Kept(EntityId),
    At(Point2),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hold {
    On(EntityId),
    Tangent(EntityId),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Reshape {
    pub(crate) kind: SplineKind,
    pub(crate) slots: Vec<Slot>,
    pub(crate) holds: Vec<Hold>,
}

impl Reshape {
    pub(crate) fn unheld(kind: SplineKind, slots: Vec<Slot>) -> Self {
        Self {
            kind,
            slots,
            holds: Vec::new(),
        }
    }

    fn held_points(&self) -> impl Iterator<Item = EntityId> + '_ {
        self.holds.iter().filter_map(|hold| match *hold {
            Hold::On(point) => Some(point),
            Hold::Tangent(_) => None,
        })
    }

    pub(crate) fn set_end(&mut self, at_end: bool, slot: Slot) {
        let end = if at_end {
            self.slots.last_mut()
        } else {
            self.slots.first_mut()
        };

        if let Some(end) = end {
            *end = slot;
        }
    }
}

pub(crate) struct SplineSource {
    pub(crate) knotted: Knotted,
    pub(crate) rational: bool,
    width: Option<f64>,
    pub(crate) points: Vec<EntityId>,
    pub(crate) kind: SplineKind,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Stretch {
    from: f64,
    to: f64,
}

struct Halves {
    near: Stretch,
    far: Stretch,
    near_shape: Reshape,
    far_shape: Reshape,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fate {
    Kept,
    Moved,
    Dropped,
}

#[derive(Default)]
struct Fates {
    dropped: Vec<ConstraintId>,
    moved: Vec<(ConstraintId, DetachedConstraint)>,
}

impl Fates {
    fn leaving(&self) -> Vec<ConstraintId> {
        self.dropped
            .iter()
            .copied()
            .chain(self.moved.iter().map(|(id, _)| *id))
            .collect()
    }
}

impl Sketch {
    pub(crate) fn spline_source(&self, curve: EntityId) -> Option<SplineSource> {
        let Entity::Spline { points, kind } = self.entity(curve)?.clone() else {
            return None;
        };
        let positions = points
            .iter()
            .map(|point| self.point(*point))
            .collect::<Option<Vec<_>>>()?;
        let count = positions.len();

        let (knotted, width) = match kind {
            SplineKind::Control { closed: true } => (
                Knotted::periodic(
                    &positions,
                    MAX_SPLINE_DEGREE,
                    &vec![1.0; count],
                    CLOSED_TURNS,
                )?,
                Some(1.0 / count as f64),
            ),
            SplineKind::Knotted {
                ref spans,
                closed: true,
            } => (
                Knotted::periodic(&positions, MAX_SPLINE_DEGREE, spans, CLOSED_TURNS)?,
                None,
            ),
            SplineKind::Graded {
                degree,
                ref spans,
                closed: true,
            } => (
                Knotted::periodic(&positions, degree, spans, CLOSED_TURNS)?,
                None,
            ),

            SplineKind::Control { closed: false } => {
                let spline = BSpline::clamped(positions)?;
                let spans = count.saturating_sub(spline.degree()).max(1);
                (Knotted::of(&spline), Some(1.0 / spans as f64))
            }

            SplineKind::Piece { lead, trail } => {
                let spans = lead + count.checked_sub(MIN_PIECE_POINTS)? as f64 + trail;
                (
                    Knotted::of(&BSpline::piece(positions, lead, trail)?),
                    Some(1.0 / spans),
                )
            }

            SplineKind::Fit { closed: true, .. } => (
                Knotted::unrolled(&self.closed_fit_periodic(curve)?, CLOSED_TURNS)?,
                None,
            ),
            SplineKind::Knotted { closed: false, .. }
            | SplineKind::Graded { closed: false, .. }
            | SplineKind::Conic { .. }
            | SplineKind::Fit { closed: false, .. } => (Knotted::of(&self.spline(curve)?), None),
        };
        Some(SplineSource {
            knotted,
            rational: matches!(kind, SplineKind::Conic { .. }),
            width,
            points,
            kind,
        })
    }

    pub(crate) fn spline_reshape(&self, curve: EntityId, from: f64, to: f64) -> Option<Reshape> {
        let source = self.spline_source(curve)?;

        if let SplineKind::Fit { closed, spacing } = source.kind {
            let kept = Stretch { from, to };

            if let Some(exact) = self.exact_fit_piece(curve, &source, closed, kept) {
                return Some(exact);
            }

            let kind = SplineKind::Fit {
                closed: false,
                spacing,
            };

            return Some(Reshape::unheld(
                kind,
                self.fit_slots(curve, &source.points, closed, kept)?,
            ));
        }

        let part = source.knotted.between(from, to)?;
        let kind = part.kind(source.width, source.rational)?;
        Some(Reshape::unheld(kind, source.slots(&part)?))
    }

    fn exact_fit_piece(
        &self,
        curve: EntityId,
        source: &SplineSource,
        closed: bool,
        kept: Stretch,
    ) -> Option<Reshape> {
        let holds = self.fit_holds(curve, &source.points, closed, kept)?;
        let part = source.knotted.between(kept.from, kept.to)?;
        let kind = part.kind(None, false)?;
        let slots = part
            .points
            .iter()
            .map(|point| Part::position(*point).map(Slot::At))
            .collect::<Option<Vec<_>>>()?;

        let mut reshape = Reshape { kind, slots, holds };

        if !closed && kept.from <= 0.0 {
            reshape.set_end(false, Slot::Kept(*source.points.first()?));
        }

        if !closed && kept.to >= 1.0 {
            reshape.set_end(true, Slot::Kept(*source.points.last()?));
        }
        Some(reshape)
    }

    fn fit_holds(
        &self,
        curve: EntityId,
        points: &[EntityId],
        closed: bool,
        kept: Stretch,
    ) -> Option<Vec<Hold>> {
        let layout = self.fit_layout(curve)?;
        let spline = self.spline(curve)?;
        let tolerance = TOLERANCE * SplineCourse::reach_of(&spline).max(1.0);
        let at = |parameter: f64| {
            spline.point_at(if closed {
                parameter.rem_euclid(1.0)
            } else {
                parameter
            })
        };
        let cuts = [
            (closed || kept.from > 0.0).then(|| at(kept.from)),
            (closed || kept.to < 1.0).then(|| at(kept.to)),
        ];

        let clear_of_cuts = |position: Point2| {
            cuts.iter()
                .flatten()
                .all(|cut| cut.distance(position) > tolerance)
        };
        let handles: Vec<(EntityId, EntityId)> = self
            .constraints_using(curve)
            .into_iter()
            .filter_map(|id| match self.constraint(id) {
                Some(Constraint::SplineHandle { line, .. }) => {
                    Some((*line, self.handle_anchor(curve, *line)?))
                }

                _ => None,
            })
            .collect();
        let on_other_entities = self.points_on_entities(Some(curve));
        let constrained = self.constrained_entities();
        let last = points.len().checked_sub(1)?;
        let kept_end = |index: usize| {
            !closed && ((index == 0 && kept.from <= 0.0) || (index == last && kept.to >= 1.0))
        };
        let mut holds = Vec::new();

        for (index, (point, parameter)) in points.iter().zip(&layout.parameters).enumerate() {
            let position = self.point(*point)?;
            let along = if closed && *parameter <= kept.from {
                parameter + 1.0
            } else {
                *parameter
            };

            let inside = along > kept.from && along < kept.to && clear_of_cuts(position);
            let lines: Vec<EntityId> = handles
                .iter()
                .filter(|(_, anchor)| anchor == point)
                .map(|(line, _)| *line)
                .collect();

            if !inside && !kept_end(index) {
                continue;
            }

            let held = !lines.is_empty()
                || on_other_entities.contains(point)
                || constrained.contains(point);

            if inside && held {
                holds.push(Hold::On(*point));
            }

            holds.extend(lines.into_iter().map(Hold::Tangent));
        }
        Some(holds)
    }

    fn fit_slots(
        &self,
        curve: EntityId,
        points: &[EntityId],
        closed: bool,
        kept: Stretch,
    ) -> Option<Vec<Slot>> {
        let layout = self.fit_layout(curve)?;
        let spline = self.spline(curve)?;
        let at = |parameter: f64| {
            let parameter = if closed {
                parameter.rem_euclid(1.0)
            } else {
                parameter
            };
            spline.point_at(parameter)
        };
        let (start, end) = (at(kept.from), at(kept.to));
        let tolerance = TOLERANCE * SplineCourse::reach_of(&spline).max(1.0);
        let start_slot = match points.first() {
            Some(first) if !closed && kept.from <= 0.0 => Slot::Kept(*first),
            _ => Slot::At(start),
        };
        let end_slot = match points.last() {
            Some(last) if !closed && kept.to >= 1.0 => Slot::Kept(*last),
            _ => Slot::At(end),
        };

        let mut inside: Vec<(f64, EntityId)> = points
            .iter()
            .zip(&layout.parameters)
            .filter_map(|(point, parameter)| {
                let along = if closed && *parameter <= kept.from {
                    parameter + 1.0
                } else {
                    *parameter
                };
                let position = self.point(*point)?;
                let clear =
                    position.distance(start) > tolerance && position.distance(end) > tolerance;
                (along > kept.from && along < kept.to && clear).then_some((along, *point))
            })
            .collect();

        inside.sort_by(|a, b| a.0.total_cmp(&b.0));
        Some(
            std::iter::once(start_slot)
                .chain(inside.into_iter().map(|(_, point)| Slot::Kept(point)))
                .chain(std::iter::once(end_slot))
                .collect(),
        )
    }

    pub(crate) fn trim_spline(&mut self, piece: &Piece) -> Result<Trimmed, TrimError> {
        let curve = piece.curve;
        let Some(Entity::Spline { points, kind }) = self.entity(curve).cloned() else {
            return Err(TrimError::NoSuchCurve(curve));
        };
        let label = self.entity_label(curve);

        let no_piece = || TrimError::NoPiece {
            entity: curve,
            label: label.clone(),
        };
        let reshape = |stretch: Stretch| {
            self.spline_reshape(curve, stretch.from, stretch.to)
                .ok_or_else(no_piece)
        };
        match (piece.start, piece.end) {
            (Some(first), Some(second)) if kind.is_closed() => {
                let to = if first.parameter > second.parameter {
                    first.parameter
                } else {
                    first.parameter + 1.0
                };
                let kept = Stretch {
                    from: second.parameter,
                    to,
                };
                let shape = reshape(kept)?;
                let fates = self.spline_fates(curve, kept, None);
                let held: Vec<EntityId> = shape.held_points().collect();

                let (start, end) = self.place_spline(curve, shape, &fates.leaving())?;

                self.join(start, &second, curve)?;
                self.join(end, &first, curve)?;
                self.drop_released(&points, &held)?;
                Ok(Trimmed::Opened)
            }

            (None, Some(cut)) => self.shorten_spline(curve, &points, cut, false),
            (Some(cut), None) => self.shorten_spline(curve, &points, cut, true),

            (Some(first), Some(second)) => {
                let near = Stretch {
                    from: 0.0,
                    to: first.parameter,
                };
                let far = Stretch {
                    from: second.parameter,
                    to: 1.0,
                };

                let (near_shape, far_shape) = (reshape(near)?, reshape(far)?);
                let fates = self.spline_fates(curve, near, Some(far));

                let held: Vec<EntityId> = near_shape
                    .held_points()
                    .chain(far_shape.held_points())
                    .collect();

                let (_, near_end) = self.place_spline(curve, near_shape, &fates.leaving())?;
                let (split, far_start) = self.add_spline_piece(curve, far_shape)?;

                self.move_constraints(fates.moved, curve, split)?;
                self.join(near_end, &first, curve)?;
                self.join(far_start, &second, curve)?;
                self.drop_released(&points, &held)?;
                Ok(Trimmed::Split { piece: split })
            }

            (None, None) => {
                self.delete_curve(curve)?;
                Ok(Trimmed::Deleted)
            }
        }
    }

    pub(crate) fn spline_split_is_inside(
        &self,
        curve: EntityId,
        at: Point2,
        tolerance: f64,
    ) -> Result<bool, SketchError> {
        let spline = self.spline(curve).ok_or(SketchError::NoSuchEntity(curve))?;
        let length = spline.length();

        if length.partial_cmp(&0.0) != Some(Ordering::Greater) {
            return Ok(false);
        }

        let parameter = closest_spline_parameter(&spline, at);
        let slack = tolerance / length;

        let inside = spline.point_at(parameter).distance(at) <= tolerance
            && parameter > slack
            && parameter < 1.0 - slack;

        if inside {
            self.spline_halves(curve, parameter)?;
        }
        Ok(inside)
    }

    fn spline_halves(&self, curve: EntityId, parameter: f64) -> Result<Halves, SketchError> {
        let no_piece = || SketchError::NoExactPiece {
            entity: curve,
            label: self.entity_label(curve),
        };
        let near = Stretch {
            from: 0.0,
            to: parameter,
        };
        let far = Stretch {
            from: parameter,
            to: 1.0,
        };
        Ok(Halves {
            near,
            far,
            near_shape: self
                .spline_reshape(curve, near.from, near.to)
                .ok_or_else(no_piece)?,
            far_shape: self
                .spline_reshape(curve, far.from, far.to)
                .ok_or_else(no_piece)?,
        })
    }

    pub(crate) fn split_spline(
        &mut self,
        curve: EntityId,
        point: EntityId,
    ) -> Result<EntityId, SketchError> {
        let Some(Entity::Spline { points, .. }) = self.entity(curve).cloned() else {
            return Err(SketchError::NoSuchEntity(curve));
        };
        let at = self.point(point).ok_or(SketchError::NoSuchEntity(point))?;
        let spline = self.spline(curve).ok_or(SketchError::NoSuchEntity(curve))?;

        let mut halves = self.spline_halves(curve, closest_spline_parameter(&spline, at))?;

        let fates = self.spline_fates(curve, halves.near, Some(halves.far));

        halves.near_shape.set_end(true, Slot::Kept(point));
        halves.far_shape.set_end(false, Slot::Kept(point));

        let held: Vec<EntityId> = halves
            .near_shape
            .held_points()
            .chain(halves.far_shape.held_points())
            .collect();

        self.place_spline(curve, halves.near_shape, &fates.leaving())?;

        let (piece, _) = self.add_spline_piece(curve, halves.far_shape)?;

        self.move_constraints(fates.moved, curve, piece)?;
        self.drop_released(&points, &held)?;
        Ok(piece)
    }

    pub(crate) fn cut_spline_end(
        &mut self,
        curve: EntityId,
        corner_end: EntityId,
        moved: EntityId,
    ) -> Result<(), SketchError> {
        let Some(Entity::Spline { points, .. }) = self.entity(curve).cloned() else {
            return Err(SketchError::NoSuchEntity(curve));
        };
        let (first, _) = self
            .entity(curve)
            .and_then(Entity::spline_ends)
            .ok_or(SketchError::NoSuchEntity(curve))?;
        let keeps_start = first != corner_end;
        let at = self.point(moved).ok_or(SketchError::NoSuchEntity(moved))?;
        let spline = self.spline(curve).ok_or(SketchError::NoSuchEntity(curve))?;

        let parameter = closest_spline_parameter(&spline, at);
        let kept = if keeps_start {
            Stretch {
                from: 0.0,
                to: parameter,
            }
        } else {
            Stretch {
                from: parameter,
                to: 1.0,
            }
        };
        let mut shape = self
            .spline_reshape(curve, kept.from, kept.to)
            .ok_or_else(|| SketchError::NoExactPiece {
                entity: curve,
                label: self.entity_label(curve),
            })?;
        let fates = self.spline_fates(curve, kept, None);

        shape.set_end(keeps_start, Slot::Kept(moved));

        let held: Vec<EntityId> = shape.held_points().collect();

        self.place_spline(curve, shape, &fates.leaving())?;

        let left: Vec<EntityId> = points
            .into_iter()
            .filter(|point| *point != corner_end)
            .collect();
        self.drop_released(&left, &held)
    }

    fn shorten_spline(
        &mut self,
        curve: EntityId,
        points: &[EntityId],
        cut: Cut,
        keeps_start: bool,
    ) -> Result<Trimmed, TrimError> {
        let kept = if keeps_start {
            Stretch {
                from: 0.0,
                to: cut.parameter,
            }
        } else {
            Stretch {
                from: cut.parameter,
                to: 1.0,
            }
        };
        let shape = self
            .spline_reshape(curve, kept.from, kept.to)
            .ok_or_else(|| TrimError::NoPiece {
                entity: curve,
                label: self.entity_label(curve),
            })?;
        let fates = self.spline_fates(curve, kept, None);
        let held: Vec<EntityId> = shape.held_points().collect();

        let (start, end) = self.place_spline(curve, shape, &fates.leaving())?;

        let cut_end = if keeps_start { end } else { start };

        self.join(cut_end, &cut, curve)?;
        self.drop_released(points, &held)?;
        Ok(Trimmed::Shortened)
    }

    pub(crate) fn slot_points(&mut self, slots: &[Slot]) -> Result<Vec<EntityId>, SketchError> {
        let mut placed: Vec<EntityId> = Vec::with_capacity(slots.len());

        for slot in slots {
            let point = match *slot {
                Slot::Kept(point) if !placed.contains(&point) => point,

                Slot::Kept(point) => {
                    let position = self.point(point).unwrap_or(Point2::ZERO);
                    self.try_add_point(position)?
                }

                Slot::At(position) => self.try_add_point(position)?,
            };

            placed.push(point);
        }
        Ok(placed)
    }

    pub(crate) fn place_spline(
        &mut self,
        curve: EntityId,
        shape: Reshape,
        leaving: &[ConstraintId],
    ) -> Result<(EntityId, EntityId), SketchError> {
        let Reshape { kind, slots, holds } = shape;
        let points = self.slot_points(&slots)?;
        let ends = (points.first().copied(), points.last().copied());
        let takes_handles = kind.passes_its_points();

        self.restructure(
            curve,
            Entity::Spline { points, kind },
            leaving,
            |constraint| takes_handles || !matches!(constraint, Constraint::SplineHandle { .. }),
        )?;
        self.hold_on(curve, &holds)?;
        match ends {
            (Some(start), Some(end)) => Ok((start, end)),
            _ => Err(SketchError::TooFewControlPoints),
        }
    }

    fn add_spline_piece(
        &mut self,
        curve: EntityId,
        shape: Reshape,
    ) -> Result<(EntityId, EntityId), SketchError> {
        let Reshape { kind, slots, holds } = shape;
        let points = self.slot_points(&slots)?;
        let start = *points.first().ok_or(SketchError::TooFewControlPoints)?;

        let piece = self.add_piece(curve, Entity::Spline { points, kind })?;

        self.hold_on(piece, &holds)?;
        Ok((piece, start))
    }

    fn hold_on(&mut self, piece: EntityId, holds: &[Hold]) -> Result<(), SketchError> {
        let own = self.entity(piece).map(Entity::points).unwrap_or_default();

        for hold in holds {
            let constraint = match *hold {
                Hold::On(point) if own.contains(&point) => continue,
                Hold::On(point) => Constraint::Coincident(point, piece),
                Hold::Tangent(line) => Constraint::Tangent(line, piece),
            };

            self.add_constraint(constraint)?;
        }
        Ok(())
    }

    fn drop_released(&mut self, points: &[EntityId], held: &[EntityId]) -> Result<(), SketchError> {
        let released: Vec<EntityId> = points
            .iter()
            .copied()
            .filter(|point| !held.contains(point))
            .collect();
        self.drop_unused(&released)
    }

    pub(crate) fn drop_unused(&mut self, points: &[EntityId]) -> Result<(), SketchError> {
        let on_entities = self.points_on_entities(None);
        let loose: AHashSet<EntityId> = points
            .iter()
            .copied()
            .filter(|point| !on_entities.contains(point))
            .collect();
        let constraints_on = self.constraints_using_each(&loose);
        let mut seen = AHashSet::with_capacity(points.len());

        for point in points {
            if !seen.insert(*point) || !loose.contains(point) || self.entity(*point).is_none() {
                continue;
            }

            for id in constraints_on.get(point).into_iter().flatten() {
                if self.constraint(*id).is_some() {
                    self.remove_constraint(*id)?;
                }
            }

            self.remove_unused_entity(*point)?;
        }
        Ok(())
    }

    fn spline_fates(&self, curve: EntityId, near: Stretch, far: Option<Stretch>) -> Fates {
        let mut fates = Fates::default();
        let Some(spline) = self.spline(curve) else {
            return fates;
        };
        let closed = self
            .entity(curve)
            .and_then(Entity::spline_kind)
            .is_some_and(|kind| kind.is_closed());
        let length = spline.length();

        let slack = if length > 0.0 {
            TOLERANCE * SplineCourse::reach_of(&spline).max(1.0) / length
        } else {
            0.0
        };
        let on = |stretch: Stretch, parameter: f64| {
            let within = |value: f64| value >= stretch.from - slack && value <= stretch.to + slack;
            within(parameter) || (closed && within(parameter + 1.0))
        };
        let fate_at = |position: Point2| {
            let parameter = closest_spline_parameter(&spline, position);
            if on(near, parameter) {
                Fate::Kept
            } else if far.is_some_and(|far| on(far, parameter)) {
                Fate::Moved
            } else {
                Fate::Dropped
            }
        };
        let cut_at = |parameter: f64| {
            spline.point_at(if closed {
                parameter.rem_euclid(1.0)
            } else {
                parameter
            })
        };
        let cuts = [
            (near.from > 0.0 || closed).then(|| cut_at(near.from)),
            (near.to < 1.0 || closed).then(|| cut_at(near.to)),
        ];
        let reach = TOLERANCE * SplineCourse::reach_of(&spline).max(1.0);

        let clear_of_cuts = |position: Point2| {
            cuts.iter()
                .flatten()
                .all(|cut| cut.distance(position) > reach)
        };
        let ends = self.entity(curve).and_then(Entity::spline_ends);
        let keeps_start = near.from <= 0.0;
        let keeps_end = near.to >= 1.0;
        let far_keeps_end = far.is_some_and(|far| far.to >= 1.0);

        for id in self.constraints_using(curve) {
            let Some(constraint) = self.constraint(id) else {
                continue;
            };
            let other = |a: EntityId, b: EntityId| if a == curve { b } else { a };
            let fate = match *constraint {
                Constraint::Equal(..) | Constraint::Rho { .. } => Fate::Dropped,
                Constraint::Coincident(a, b) => self.point(other(a, b)).map_or(Fate::Kept, fate_at),
                Constraint::Distance { from, to, .. } => self
                    .measured_on_spline(curve, &spline, other(from, to))
                    .map_or(Fate::Kept, fate_at),

                Constraint::Tangent(a, b)
                | Constraint::Curvature(a, b)
                | Constraint::Angle { from: a, to: b, .. } => {
                    let other = other(a, b);
                    match ends {
                        Some((start, end)) => {
                            let at_start = self.joined(start, other);
                            let at_end = self.joined(end, other);

                            let held = (at_start && keeps_start) || (at_end && keeps_end);
                            if held || !(at_start || at_end) {
                                Fate::Kept
                            } else if at_end && far_keeps_end {
                                Fate::Moved
                            } else {
                                Fate::Dropped
                            }
                        }

                        None => Fate::Kept,
                    }
                }

                Constraint::SplineHandle { line, .. } => self
                    .handle_anchor(curve, line)
                    .and_then(|anchor| self.point(anchor))
                    .map_or(Fate::Dropped, |position| {
                        match (fate_at(position), clear_of_cuts(position)) {
                            (Fate::Kept, true) => Fate::Kept,
                            _ => Fate::Dropped,
                        }
                    }),
                _ => Fate::Kept,
            };
            match fate {
                Fate::Kept => {}
                Fate::Dropped => fates.dropped.push(id),
                Fate::Moved => match self.copy_constraint(id) {
                    Some(detached) => fates.moved.push((id, detached)),
                    None => fates.dropped.push(id),
                },
            }
        }
        fates
    }

    fn measured_on_spline(
        &self,
        curve: EntityId,
        spline: &BSpline,
        other: EntityId,
    ) -> Option<Point2> {
        if self.role(other) == Some(Role::Point) {
            return self.point(other);
        }

        let (one, two) = self
            .spline_gap(curve, other)
            .or_else(|| self.ellipse_gap(other, curve))?;
        let distance = |point: Point2| {
            spline
                .point_at(closest_spline_parameter(spline, point))
                .distance(point)
        };
        Some(if distance(one) <= distance(two) {
            one
        } else {
            two
        })
    }

    pub(crate) fn spline_end_is_last(&self, curve: EntityId, near: Point2) -> Option<bool> {
        let spline = self.spline(curve)?;
        let parameter = closest_spline_parameter(&spline, near);
        let samples: Vec<Point2> = (0..=END_SAMPLES)
            .map(|index| spline.point_at(index as f64 / END_SAMPLES as f64))
            .collect();
        let (mut before, mut after) = (0.0, 0.0);

        for (index, pair) in samples.windows(2).enumerate() {
            let [low, high] = pair else {
                continue;
            };
            let middle = (index as f64 + 0.5) / END_SAMPLES as f64;
            if middle < parameter {
                before += low.distance(*high);
            } else {
                after += low.distance(*high);
            }
        }
        Some(before >= after)
    }
}

impl SplineSource {
    fn slots(&self, part: &Part) -> Option<Vec<Slot>> {
        let count = self.points.len().max(1);
        part.points
            .iter()
            .zip(&part.sources)
            .map(|(point, source)| match source {
                Some(old) => self.points.get(old % count).copied().map(Slot::Kept),
                None => Part::position(*point).map(Slot::At),
            })
            .collect()
    }

    pub(crate) fn extended(
        &self,
        at_end: bool,
        reached: f64,
        end: EntityId,
        old_end: Point2,
    ) -> Option<Reshape> {
        let (low, high) = self.knotted.domain()?;

        if let SplineKind::Fit { .. } = self.kind {
            let mut slots: Vec<Slot> = self.points.iter().copied().map(Slot::Kept).collect();
            let inner = Slot::At(old_end);

            if at_end {
                slots.insert(slots.len().saturating_sub(1), inner);
            } else {
                slots.insert(1.min(slots.len()), inner);
            }

            return Some(Reshape::unheld(self.kind.clone(), slots));
        }

        let part = if at_end {
            self.knotted.between(low, reached)?
        } else {
            self.knotted.between(reached, high)?
        };
        let mut shape = Reshape::unheld(part.kind(self.width, self.rational)?, self.slots(&part)?);

        shape.set_end(at_end, Slot::Kept(end));
        Some(shape)
    }
}

impl Sketch {
    pub(super) fn reach_along_spline(
        &self,
        curve: EntityId,
        end: EntityId,
        at_end: bool,
    ) -> Option<(Point2, EntityId, Reach)> {
        let source = self.spline_source(curve)?;
        let own = self.spline(curve)?;
        let (low, high) = source.knotted.domain()?;
        let span = source.knotted.end_span(at_end)?;
        let end_parameter = if at_end { 1.0 } else { 0.0 };

        let from = own.point_at(end_parameter);
        let [tangent, _] = own.derivatives(end_parameter);
        let outward = (if at_end { tangent } else { -tangent }).try_normalize()?;
        let bound = REACH_MARGIN
            * self
                .cutters(curve)
                .map(|(_, cutter)| cutter.extent())
                .chain([SplineCourse::reach_of(&own)])
                .fold(1.0, larger);
        let tolerance = TOLERANCE * bound;
        let beyond = |along: f64| if at_end { high + along } else { low - along };
        let window_of = |near: f64, far: f64| {
            let part = if at_end {
                source.knotted.between(beyond(near), beyond(far))?
            } else {
                source.knotted.between(beyond(far), beyond(near))?
            };
            part.spline(source.rational)
        };
        let mut reached = 0.0;
        let mut previous = from;

        for doubling in 0..MAX_DOUBLINGS {
            let length = span * 2f64.powi(doubling);
            let step = (length - reached) / WINDOW_SAMPLES as f64;
            let mut limit = length;
            let mut last = false;

            for index in 1..=WINDOW_SAMPLES {
                let along = reached + step * index as f64;
                let onward = source
                    .knotted
                    .homogeneous_at(beyond(along))
                    .and_then(Part::position)
                    .filter(|point| {
                        point.x.abs().max(point.y.abs()) <= bound
                            && (*point - previous).dot(outward) > 0.0
                    });
                match onward {
                    Some(point) => previous = point,

                    None => {
                        limit = reached + step * (index - 1) as f64;
                        last = true;
                        break;
                    }
                }
            }

            if limit > reached {
                let window = window_of(reached, limit)?;
                let nearest = self
                    .cutters(curve)
                    .flat_map(|(target, cutter)| {
                        cutter
                            .spline_cut_positions(&window, tolerance)
                            .into_iter()
                            .map(move |point| (point, target))
                    })
                    .filter(|(point, _)| point.distance(from) > tolerance)
                    .map(|(point, target)| {
                        let parameter = closest_spline_parameter(&window, point);
                        let share = if at_end { parameter } else { 1.0 - parameter };
                        (reached + (limit - reached) * share, point, target)
                    })
                    .min_by(|a, b| a.0.total_cmp(&b.0));

                if let Some((along, to, target)) = nearest {
                    let shape = source.extended(at_end, beyond(along), end, from)?;
                    let continuation = window_of(0.0, along)?;

                    return Some((
                        to,
                        target,
                        Reach::Spline {
                            continuation,
                            shape,
                        },
                    ));
                }
            }

            if last {
                return None;
            }

            reached = limit;
        }
        None
    }

    pub(crate) fn extend_spline_to(
        &mut self,
        curve: EntityId,
        replaced: EntityId,
        at_end: bool,
        reached: f64,
        shared: EntityId,
    ) -> Result<(), SketchError> {
        let no_piece = || SketchError::NoExactPiece {
            entity: curve,
            label: self.entity_label(curve),
        };
        let source = self.spline_source(curve).ok_or_else(no_piece)?;
        let old = self
            .point(replaced)
            .ok_or(SketchError::NoSuchEntity(replaced))?;

        let mut shape = source
            .extended(at_end, reached, replaced, old)
            .ok_or_else(no_piece)?;

        shape.set_end(at_end, Slot::Kept(shared));

        for id in self.constraints_using(replaced) {
            self.remove_constraint(id)?;
        }

        let changed: Vec<ConstraintId> = self
            .constraints_using(curve)
            .into_iter()
            .filter(|id| {
                self.constraint(*id)
                    .is_some_and(|constraint| !keeps_spline_shape(constraint))
            })
            .collect();

        for id in changed {
            self.detach_constraint(id)?;
        }
        self.extend_spline(curve, &shape)
    }

    pub(super) fn extend_spline(
        &mut self,
        curve: EntityId,
        shape: &Reshape,
    ) -> Result<(), SketchError> {
        let old = self
            .entity(curve)
            .map(Entity::points)
            .ok_or(SketchError::NoSuchEntity(curve))?;

        self.place_spline(curve, shape.clone(), &[])?;
        self.drop_unused(&old)
    }
}

#[cfg(test)]
mod tests;
