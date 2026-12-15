use std::{
    collections::BTreeMap,
    f64::consts::{FRAC_PI_2, PI, TAU},
};

use caditor_expression::format_decimals;
use caditor_geometry::{Aabb2, Point2, Vector2};
use caditor_kernel::{Curve2, EdgeId, EdgeName, FaceName, Interval, ViewSource};
use caditor_sketch::annotation::{
    ARROW_LENGTH, ARROW_STUB, CIRCLE_LEADER_DIRECTION, DEGREE_SIGN, DIAMETER_SIGN, EXTENSION_GAP,
    EXTENSION_OVERSHOOT, LEADER_OVERSHOOT, LEADER_TEXT_GAP, RADIUS_PREFIX, SpanEnd, SpanLayout,
    TEXT_LIFT, arrow_fits, arrowhead, extension_line, readable_angle,
};
use thiserror::Error;

use crate::{
    drawing_callouts::{CalloutTexts, sheet_callout},
    drawing_centres::{cylinder_axis, sheet_centre},
    drawing_clearance::{Clash, Clearance, LABEL_CLEARANCE},
    drawing_sets::sheet_set,
    drawing_sheet::{
        PlacedView, SheetMark, SheetPlan, SheetText, TextAnchor, line_pitch, text_width,
    },
    drawing_views::ViewLines,
    drawings::{
        Annotation, AnnotationId, DetailParent, DimensionDirection, DimensionMeasure,
        DimensionTolerance, Drawing, DrawingDimension, DrawingNote, DrawnView, EdgePoint, EdgeSpot,
        StandardView,
    },
};

pub const DIMENSION_TEXT_HEIGHT: f64 = 3.5;
pub const NOTE_TEXT_HEIGHT: f64 = 3.5;
pub const DEVIATION_TEXT_HEIGHT: f64 = 2.5;
pub const MINUS_SIGN: char = '\u{2212}';
pub const PLUS_MINUS_SIGN: char = '\u{b1}';
const DEVIATION_DECIMALS: usize = 4;
const STACK_GAP: f64 = 0.5;
const DEGENERATE: f64 = 1e-9;
const PARALLEL_SINE: f64 = 1e-6;
const ROUND_SHARE: f64 = 1e-6;
const FULL_TURN_SLACK: f64 = 1e-6;
const BROKEN_REACH: f64 = 2.0;
const LEADER_SHOULDER: f64 = 1.0;
const SLIDES: [f64; 4] = [0.5, -0.5, 1.0, -1.0];
const LEADER_TURN: f64 = PI / 12.0;
const LEADER_TURNS: usize = 12;
pub(crate) const UNKNOWN_VALUE: &str = "?";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum AnnotationProblem {
    #[error("the view it is drawn in is no longer on the drawing")]
    ViewGone,
    #[error("the isometric view is not drawn true to size, so nothing is measured in it")]
    Isometric,
    #[error("an edge it refers to is no longer in this view")]
    EdgeGone,
    #[error("two edges in this view now carry the name of an edge it refers to")]
    EdgeAmbiguous,
    #[error("the edge it measures is no longer an arc or a circle seen round in this view")]
    NotRound,
    #[error("an edge it measures is no longer straight")]
    NotStraight,
    #[error("an edge it measures from no longer has an end there")]
    NoEnd,
    #[error("its edges are no longer parallel")]
    NotParallel,
    #[error("its edges are parallel, so they make no angle")]
    NoAngle,
    #[error("what it measures has shrunk to nothing")]
    Degenerate,
    #[error("the outline it refers to is no longer in this view")]
    OutlineGone,
    #[error("the face it refers to no longer shows as a cylinder seen from the side in this view")]
    NotCylinder,
    #[error("the hole or thread it reads is no longer in the model")]
    FeatureGone,
    #[error("a size of the hole or thread it reads could not be worked out")]
    CalloutValue,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum DimensionRefusal {
    #[error("both edges must be in the same view")]
    DifferentViews,
    #[error(
        "the isometric view is not drawn true to size, so nothing is measured in it; dimension \
         another view"
    )]
    Isometric,
    #[error(
        "only straight edges, arcs, circles seen round and the outlines of cylinders seen from \
         the side are measured"
    )]
    Unmeasurable,
    #[error(
        "only a cylinder seen from the side, between two parallel outline lines, is measured \
         across its outline"
    )]
    NotCylinder,
    #[error(
        "a cylinder's outline is measured only across to its own other outline line, for its \
         diameter"
    )]
    OutlineAcross,
    #[error("{0}")]
    Problem(#[from] AnnotationProblem),
}

#[derive(Clone, Debug, PartialEq)]
pub struct SeenEdge {
    pub curve: Curve2,
    pub range: Interval,
}

impl SeenEdge {
    pub fn middle(&self) -> Point2 {
        self.curve.point(self.range.middle())
    }

    fn is_full_turn(&self) -> bool {
        self.curve
            .period()
            .is_some_and(|period| self.range.length() >= period - FULL_TURN_SLACK)
    }

    pub fn straight(&self) -> Option<(Point2, Point2)> {
        match self.curve {
            Curve2::Line(_) => Some((
                self.curve.point(self.range.start()),
                self.curve.point(self.range.end()),
            )),
            _ => None,
        }
    }

    pub fn round(&self) -> Option<(Point2, f64)> {
        match &self.curve {
            Curve2::Circle(circle) => Some((circle.center(), circle.radius())),

            Curve2::Ellipse(ellipse) => {
                let (major, minor) = (ellipse.major_radius(), ellipse.minor_radius());
                ((major - minor).abs() <= ROUND_SHARE * major)
                    .then(|| (ellipse.center(), 0.5 * (major + minor)))
            }

            _ => None,
        }
    }

    pub fn is_whole_circle(&self) -> bool {
        self.round().is_some() && self.is_full_turn()
    }

    pub(crate) fn seen_arc(&self, centre: Point2) -> Option<ArcSpan> {
        if self.is_full_turn() {
            return None;
        }

        let angle_at = |parameter: f64| {
            let toward = self.curve.point(parameter) - centre;
            toward.y.atan2(toward.x)
        };
        let start = angle_at(self.range.start());
        let middle = angle_at(self.range.middle());
        let end = angle_at(self.range.end());

        let sweep = (end - start).rem_euclid(TAU);
        Some(if (middle - start).rem_euclid(TAU) <= sweep {
            ArcSpan { start, sweep }
        } else {
            ArcSpan {
                start: end,
                sweep: TAU - sweep,
            }
        })
    }

    pub(crate) fn spot(&self, spot: EdgeSpot) -> Result<Point2, AnnotationProblem> {
        match spot {
            EdgeSpot::Centre => self
                .round()
                .map(|(centre, _)| centre)
                .ok_or(AnnotationProblem::NotRound),
            EdgeSpot::Start | EdgeSpot::End if self.is_full_turn() => Err(AnnotationProblem::NoEnd),
            EdgeSpot::Start => Ok(self.curve.point(self.range.start())),
            EdgeSpot::End => Ok(self.curve.point(self.range.end())),
        }
    }

    pub(crate) fn nearest_spot(&self, at: Point2) -> EdgeSpot {
        if self.round().is_some() {
            return EdgeSpot::Centre;
        }

        let start = self.curve.point(self.range.start());
        let end = self.curve.point(self.range.end());
        if at.distance(start) <= at.distance(end) {
            EdgeSpot::Start
        } else {
            EdgeSpot::End
        }
    }
}

pub fn seen_edge(lines: &ViewLines, name: EdgeName) -> Result<SeenEdge, AnnotationProblem> {
    let mut found: Option<(usize, EdgeId, &Curve2, f64, f64)> = None;

    for piece in &lines.pieces {
        let ViewSource::Edge {
            solid,
            edge,
            name: piece_name,
            ..
        } = piece.source
        else {
            continue;
        };

        if piece_name != name {
            continue;
        }

        let (start, end) = (piece.range.start(), piece.range.end());
        match &mut found {
            None => found = Some((solid, edge, &piece.curve, start, end)),

            Some((kept_solid, kept_edge, _, low, high))
                if *kept_solid == solid && *kept_edge == edge =>
            {
                *low = low.min(start);
                *high = high.max(end);
            }

            Some(_) => return Err(AnnotationProblem::EdgeAmbiguous),
        }
    }

    let (_, _, curve, low, high) = found.ok_or(AnnotationProblem::EdgeGone)?;

    let range = Interval::new(low, high).ok_or(AnnotationProblem::Degenerate)?;
    Ok(SeenEdge {
        curve: curve.clone(),
        range,
    })
}

pub fn is_measured_view(drawing: &Drawing, view: DrawnView) -> bool {
    match view {
        DrawnView::Standard(standard) => standard != StandardView::Isometric,
        DrawnView::Section(_) | DrawnView::Auxiliary(_) => true,
        DrawnView::Detail(letter) => drawing
            .detail(letter)
            .is_none_or(|detail| detail.parent != DetailParent::Standard(StandardView::Isometric)),
    }
}

pub fn measured_lines_of(drawing: &Drawing, view: DrawnView) -> DrawnView {
    match view {
        DrawnView::Detail(letter) => drawing
            .detail(letter)
            .map_or(view, |detail| detail.parent.drawn()),
        DrawnView::Standard(_) | DrawnView::Section(_) | DrawnView::Auxiliary(_) => view,
    }
}

pub(crate) fn measured_lines<'a>(
    drawing: &Drawing,
    lines: &DrawnLines<'a>,
    view: DrawnView,
) -> Option<&'a ViewLines> {
    lines
        .get(&measured_lines_of(drawing, view))
        .copied()
        .map(ViewLines::measured)
}

pub(crate) fn cropped_away(
    lines: &DrawnLines<'_>,
    view: DrawnView,
    referred: impl IntoIterator<Item = SeenLine>,
) -> Option<AnnotationProblem> {
    let own = lines.get(&view).filter(|own| own.uncropped.is_some())?;

    referred
        .into_iter()
        .find(|line| {
            !own.pieces
                .iter()
                .any(|piece| SeenLine::of(piece.source) == Some(*line))
        })
        .map(|line| match line {
            SeenLine::Edge(_) => AnnotationProblem::EdgeGone,
            SeenLine::Outline(_) => AnnotationProblem::OutlineGone,
        })
}

fn lines_measured(measure: &DimensionMeasure) -> Vec<SeenLine> {
    match measure {
        DimensionMeasure::CylinderDiameter(face) => vec![SeenLine::Outline(*face)],
        other => other.edges().into_iter().map(SeenLine::Edge).collect(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AngleRay {
    pub direction: Vector2,
    pub reach: (f64, f64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArcSpan {
    pub start: f64,
    pub sweep: f64,
}

impl ArcSpan {
    pub fn holds(&self, angle: f64) -> bool {
        (angle - self.start).rem_euclid(TAU) <= self.sweep
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DimensionGeometry {
    Linear {
        first: Point2,
        second: Point2,
        along: Vector2,
        value: f64,
    },
    Radial {
        centre: Point2,
        radius: f64,
        diameter: bool,
        arc: Option<ArcSpan>,
    },
    Angle {
        vertex: Point2,
        first: AngleRay,
        second: AngleRay,
        sweep: f64,
    },
}

impl DimensionGeometry {
    pub fn value(&self) -> f64 {
        match *self {
            Self::Linear { value, .. } => value,

            Self::Radial {
                radius, diameter, ..
            } => {
                if diameter {
                    2.0 * radius
                } else {
                    radius
                }
            }

            Self::Angle { sweep, .. } => sweep.to_degrees(),
        }
    }
}

fn straight_of(traced: &SeenEdge) -> Result<(Point2, Point2), AnnotationProblem> {
    traced.straight().ok_or(AnnotationProblem::NotStraight)
}

fn clamped_on(segment: (Point2, Point2), point: Point2) -> Point2 {
    let along = segment.1 - segment.0;
    let length = along.length_squared();

    if length <= DEGENERATE {
        return segment.0;
    }
    segment.0 + along * ((point - segment.0).dot(along) / length).clamp(0.0, 1.0)
}

fn parallel(
    first: (Point2, Point2),
    second: (Point2, Point2),
    place: Point2,
) -> Result<DimensionGeometry, AnnotationProblem> {
    let along_first = (first.1 - first.0)
        .try_normalize()
        .ok_or(AnnotationProblem::Degenerate)?;
    let along_second = (second.1 - second.0)
        .try_normalize()
        .ok_or(AnnotationProblem::Degenerate)?;

    if along_first.perp_dot(along_second).abs() > PARALLEL_SINE {
        return Err(AnnotationProblem::NotParallel);
    }

    let normal = along_first.perp();
    let value = (second.0 - first.0).dot(normal).abs();

    if value <= DEGENERATE {
        return Err(AnnotationProblem::Degenerate);
    }
    Ok(DimensionGeometry::Linear {
        first: clamped_on(first, place),
        second: clamped_on(second, place),
        along: normal,
        value,
    })
}

fn contains_between(from: Vector2, to: Vector2, toward: Vector2) -> bool {
    let turn = from.perp_dot(to);
    turn.abs() > DEGENERATE
        && from.perp_dot(toward) * turn >= 0.0
        && toward.perp_dot(to) * turn >= 0.0
}

fn angle(
    first: (Point2, Point2),
    second: (Point2, Point2),
    place: Point2,
) -> Result<DimensionGeometry, AnnotationProblem> {
    let along_first = (first.1 - first.0)
        .try_normalize()
        .ok_or(AnnotationProblem::Degenerate)?;
    let along_second = (second.1 - second.0)
        .try_normalize()
        .ok_or(AnnotationProblem::Degenerate)?;

    let turn = along_first.perp_dot(along_second);

    if turn.abs() <= PARALLEL_SINE {
        return Err(AnnotationProblem::NoAngle);
    }

    let vertex = first.0 + along_first * (second.0 - first.0).perp_dot(along_second) / turn;
    let toward = (place - vertex).try_normalize().unwrap_or(along_first);

    let (from, to) = [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)]
        .into_iter()
        .map(|(one, other)| (along_first * one, along_second * other))
        .find(|(from, to)| contains_between(*from, *to, toward))
        .unwrap_or((along_first, along_second));

    let reach = |segment: (Point2, Point2), direction: Vector2| {
        let ends = [segment.0, segment.1].map(|end| (end - vertex).dot(direction));
        (ends[0].min(ends[1]), ends[0].max(ends[1]))
    };
    let first_ray = AngleRay {
        direction: from,
        reach: reach(first, from),
    };
    let second_ray = AngleRay {
        direction: to,
        reach: reach(second, to),
    };

    let (first, second) = if from.perp_dot(to) >= 0.0 {
        (first_ray, second_ray)
    } else {
        (second_ray, first_ray)
    };
    Ok(DimensionGeometry::Angle {
        vertex,
        first,
        second,
        sweep: from.dot(to).clamp(-1.0, 1.0).acos(),
    })
}

pub fn dimension_geometry(
    measure: &DimensionMeasure,
    place: Point2,
    lines: &ViewLines,
) -> Result<DimensionGeometry, AnnotationProblem> {
    match *measure {
        DimensionMeasure::Linear {
            from,
            to,
            direction,
        } => {
            let first = seen_edge(lines, from.edge)?.spot(from.spot)?;
            let second = seen_edge(lines, to.edge)?.spot(to.spot)?;

            let along = direction
                .along(first, second)
                .ok_or(AnnotationProblem::Degenerate)?;
            let value = (second - first).dot(along).abs();

            if value <= DEGENERATE {
                return Err(AnnotationProblem::Degenerate);
            }
            Ok(DimensionGeometry::Linear {
                first,
                second,
                along,
                value,
            })
        }

        DimensionMeasure::Parallel { first, second } => parallel(
            straight_of(&seen_edge(lines, first)?)?,
            straight_of(&seen_edge(lines, second)?)?,
            place,
        ),

        DimensionMeasure::Radius(edge) | DimensionMeasure::Diameter(edge) => {
            let seen = seen_edge(lines, edge)?;
            let (centre, radius) = seen.round().ok_or(AnnotationProblem::NotRound)?;
            Ok(DimensionGeometry::Radial {
                centre,
                radius,
                diameter: matches!(measure, DimensionMeasure::Diameter(_)),
                arc: seen.seen_arc(centre),
            })
        }

        DimensionMeasure::Angle { first, second } => angle(
            straight_of(&seen_edge(lines, first)?)?,
            straight_of(&seen_edge(lines, second)?)?,
            place,
        ),
        DimensionMeasure::CylinderDiameter(face) => outline_diameter(lines, face, place),
    }
}

fn outline_diameter(
    lines: &ViewLines,
    face: FaceName,
    place: Point2,
) -> Result<DimensionGeometry, AnnotationProblem> {
    let axis = cylinder_axis(lines, face)?;
    let radius = lines
        .cylinder_radii
        .get(&face)
        .copied()
        .ok_or(AnnotationProblem::NotCylinder)?;

    let at = clamped_on((axis.from, axis.to), place);
    let across = axis.along.perp();
    Ok(DimensionGeometry::Linear {
        first: at - across * radius,
        second: at + across * radius,
        along: across,
        value: 2.0 * radius,
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EdgePick {
    pub view: DrawnView,
    pub edge: EdgeName,
    pub at: Point2,
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum SeenLine {
    Edge(EdgeName),
    Outline(FaceName),
}

impl SeenLine {
    fn of(source: ViewSource) -> Option<Self> {
        match source {
            ViewSource::Edge { name, .. } => Some(Self::Edge(name)),
            ViewSource::Silhouette { name, .. } => Some(Self::Outline(name)),
            ViewSource::Crossing { .. } => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LinePick {
    pub view: DrawnView,
    pub line: SeenLine,
    pub at: Point2,
}

impl From<EdgePick> for LinePick {
    fn from(pick: EdgePick) -> Self {
        Self {
            view: pick.view,
            line: SeenLine::Edge(pick.edge),
            at: pick.at,
        }
    }
}

pub fn seen_line(lines: &ViewLines, line: SeenLine) -> Vec<SeenEdge> {
    match line {
        SeenLine::Edge(name) => seen_edge(lines, name).into_iter().collect(),
        SeenLine::Outline(_) => lines
            .pieces
            .iter()
            .filter(|piece| SeenLine::of(piece.source) == Some(line))
            .map(|piece| SeenEdge {
                curve: piece.curve.clone(),
                range: piece.range,
            })
            .collect(),
    }
}

pub type DrawnLines<'a> = BTreeMap<DrawnView, &'a ViewLines>;

pub(crate) fn nearest_piece(
    plan: &SheetPlan,
    lines: &DrawnLines<'_>,
    hidden: bool,
    (point, reach): (Point2, f64),
    wanted: impl Fn(&ViewSource) -> bool,
) -> Option<(DrawnView, ViewSource, Point2)> {
    let mut best: Option<(f64, (DrawnView, ViewSource, Point2))> = None;

    for placed in &plan.views {
        if !placed.extent.expanded(reach).contains(point) {
            continue;
        }

        let Some(view_lines) = lines.get(&placed.view) else {
            continue;
        };
        let scale = placed.scale.max(f64::MIN_POSITIVE);
        let local = (point - placed.origin) / scale;

        for piece in view_lines.drawn_pieces(hidden) {
            if !wanted(&piece.source) {
                continue;
            }

            let on = piece
                .curve
                .point(piece.curve.closest_parameter(local, piece.range));
            let distance = on.distance(local) * scale;

            if distance <= reach && best.is_none_or(|(nearest, _)| distance < nearest) {
                best = Some((distance, (placed.view, piece.source, on)));
            }
        }
    }
    best.map(|(_, found)| found)
}

pub fn pick_edge(
    plan: &SheetPlan,
    lines: &DrawnLines<'_>,
    hidden: bool,
    point: Point2,
    reach: f64,
) -> Option<EdgePick> {
    let (view, source, at) = nearest_piece(plan, lines, hidden, (point, reach), |source| {
        matches!(source, ViewSource::Edge { .. })
    })?;
    let ViewSource::Edge { name, .. } = source else {
        return None;
    };
    Some(EdgePick {
        view,
        edge: name,
        at,
    })
}

pub fn pick_line(
    plan: &SheetPlan,
    lines: &DrawnLines<'_>,
    hidden: bool,
    point: Point2,
    reach: f64,
) -> Option<LinePick> {
    let (view, source, at) = nearest_piece(plan, lines, hidden, (point, reach), |source| {
        SeenLine::of(*source).is_some()
    })?;
    Some(LinePick {
        view,
        line: SeenLine::of(source)?,
        at,
    })
}

fn across_outline(
    measured: &ViewLines,
    first: SeenLine,
    second: SeenLine,
) -> Result<DimensionMeasure, DimensionRefusal> {
    let (SeenLine::Outline(face), true) = (first, first == second) else {
        return Err(DimensionRefusal::OutlineAcross);
    };

    match outline_diameter(measured, face, Point2::ZERO) {
        Ok(_) => Ok(DimensionMeasure::CylinderDiameter(face)),
        Err(AnnotationProblem::NotCylinder) => Err(DimensionRefusal::NotCylinder),
        Err(problem) => Err(problem.into()),
    }
}

pub fn dimension_from_picks(
    drawing: &Drawing,
    lines: &DrawnLines<'_>,
    first: LinePick,
    second: LinePick,
    place: Point2,
) -> Result<DimensionMeasure, DimensionRefusal> {
    if first.view != second.view {
        return Err(DimensionRefusal::DifferentViews);
    }

    if !is_measured_view(drawing, first.view) {
        return Err(DimensionRefusal::Isometric);
    }

    let measured = measured_lines(drawing, lines, first.view).ok_or(AnnotationProblem::EdgeGone)?;

    let (SeenLine::Edge(first_edge), SeenLine::Edge(second_edge)) = (first.line, second.line)
    else {
        return across_outline(measured, first.line, second.line);
    };
    let first = EdgePick {
        view: first.view,
        edge: first_edge,
        at: first.at,
    };
    let second = EdgePick {
        view: second.view,
        edge: second_edge,
        at: second.at,
    };
    let one = seen_edge(measured, first.edge)?;
    let other = seen_edge(measured, second.edge)?;

    if first.edge == second.edge {
        return match (one.straight(), one.round()) {
            (Some((start, end)), _) => Ok(DimensionMeasure::Linear {
                from: EdgePoint {
                    edge: first.edge,
                    spot: EdgeSpot::Start,
                },
                to: EdgePoint {
                    edge: first.edge,
                    spot: EdgeSpot::End,
                },
                direction: DimensionDirection::from_place(start, end, place),
            }),
            (None, Some(_)) if one.is_whole_circle() => Ok(DimensionMeasure::Diameter(first.edge)),
            (None, Some(_)) => Ok(DimensionMeasure::Radius(first.edge)),
            (None, None) => Err(DimensionRefusal::Unmeasurable),
        };
    }

    if let (Some(a), Some(b)) = (one.straight(), other.straight()) {
        let measure = match parallel(a, b, place) {
            Ok(_) => DimensionMeasure::Parallel {
                first: first.edge,
                second: second.edge,
            },
            Err(AnnotationProblem::NotParallel) => DimensionMeasure::Angle {
                first: first.edge,
                second: second.edge,
            },
            Err(problem) => return Err(problem.into()),
        };

        return Ok(measure);
    }

    let usable = |traced: &SeenEdge| traced.straight().is_some() || traced.round().is_some();

    if !usable(&one) || !usable(&other) {
        return Err(DimensionRefusal::Unmeasurable);
    }

    let from = EdgePoint {
        edge: first.edge,
        spot: one.nearest_spot(first.at),
    };
    let to = EdgePoint {
        edge: second.edge,
        spot: other.nearest_spot(second.at),
    };
    let start = one.spot(from.spot)?;
    let end = other.spot(to.spot)?;

    if start.distance(end) <= DEGENERATE {
        return Err(AnnotationProblem::Degenerate.into());
    }
    Ok(DimensionMeasure::Linear {
        from,
        to,
        direction: DimensionDirection::from_place(start, end, place),
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SheetMeasure {
    Linear {
        first: Point2,
        second: Point2,
        line: Point2,
        angle: f64,
    },
    Angular {
        vertex: Point2,
        first: Point2,
        second: Point2,
        arc: Point2,
    },
    Radius {
        center: Point2,
        on_curve: Point2,
    },
    Diameter {
        near: Point2,
        far: Point2,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct SheetAnnotation {
    pub annotation: Annotation,
    pub marks: Vec<SheetMark>,
    pub texts: Vec<SheetText>,
    pub measure: Option<SheetMeasure>,
    pub problem: Option<AnnotationProblem>,
}

pub fn text_corners(text: &SheetText) -> [Point2; 4] {
    let along = Vector2::from_angle(text.angle);
    let up = along.perp();
    let width = text_width(&text.content, text.height);

    let (low, high) = match text.anchor {
        TextAnchor::Middle => (
            text.at - along * (width / 2.0) - up * (text.height / 2.0),
            text.at + along * (width / 2.0) + up * (text.height / 2.0),
        ),
        TextAnchor::Start => (text.at, text.at + along * width + up * text.height),
    };

    let across = (high - low).dot(along);

    [low, low + along * across, high, high - along * across]
}

fn text_distance(text: &SheetText, point: Point2) -> f64 {
    let [low, _, high, _] = text_corners(text);
    let along = Vector2::from_angle(text.angle);
    let up = along.perp();

    let centre = (low + high) / 2.0;
    let half = Vector2::new(
        (high - low).dot(along).abs() / 2.0,
        (high - low).dot(up).abs() / 2.0,
    );
    let offset = point - centre;

    Vector2::new(
        (offset.dot(along).abs() - half.x).max(0.0),
        (offset.dot(up).abs() - half.y).max(0.0),
    )
    .length()
}

impl SheetAnnotation {
    pub fn text(&self) -> Option<&SheetText> {
        self.texts.first()
    }

    pub fn content(&self) -> String {
        self.texts
            .iter()
            .map(|text| text.content.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub fn distance_to(&self, point: Point2) -> f64 {
        let texts = self.texts.iter().map(|text| text_distance(text, point));

        self.marks
            .iter()
            .map(|mark| mark_distance(mark, point))
            .chain(texts)
            .fold(f64::INFINITY, f64::min)
    }

    pub fn bounds(&self) -> Option<Aabb2> {
        let points = self
            .texts
            .iter()
            .flat_map(text_corners)
            .chain(self.marks.iter().flat_map(mark_points));

        Aabb2::from_points(points)
    }
}

fn segment_distance(from: Point2, to: Point2, point: Point2) -> f64 {
    clamped_on((from, to), point).distance(point)
}

pub(crate) fn arc_point(center: Point2, radius: f64, angle: f64) -> Point2 {
    center + Vector2::from_angle(angle) * radius
}

fn mark_distance(mark: &SheetMark, point: Point2) -> f64 {
    match *mark {
        SheetMark::Line(from, to) => segment_distance(from, to, point),
        SheetMark::Circle { center, radius } => ((point - center).length() - radius).abs(),

        SheetMark::Arc {
            center,
            radius,
            start,
            end,
        } => {
            let toward = point - center;
            let angle = toward.y.atan2(toward.x);
            let inside = (angle - start).rem_euclid(2.0 * PI) <= end - start;

            if inside {
                (toward.length() - radius).abs()
            } else {
                arc_point(center, radius, start)
                    .distance(point)
                    .min(arc_point(center, radius, end).distance(point))
            }
        }
    }
}

fn mark_points(mark: &SheetMark) -> Vec<Point2> {
    match *mark {
        SheetMark::Line(from, to) => vec![from, to],

        SheetMark::Circle { center, radius } => {
            vec![
                center - Vector2::splat(radius),
                center + Vector2::splat(radius),
            ]
        }

        SheetMark::Arc {
            center,
            radius,
            start,
            end,
        } => (0..=8)
            .map(|step| {
                arc_point(
                    center,
                    radius,
                    start + (end - start) * f64::from(step) / 8.0,
                )
            })
            .collect(),
    }
}

pub(crate) fn lines_of(pairs: impl IntoIterator<Item = (Point2, Point2)>) -> Vec<SheetMark> {
    pairs
        .into_iter()
        .map(|(from, to)| SheetMark::Line(from, to))
        .collect()
}

fn dimension_text(at: Point2, angle: f64, content: String) -> SheetText {
    sheet_text(at, DIMENSION_TEXT_HEIGHT, angle, content)
}

fn sheet_text(at: Point2, height: f64, angle: f64, content: String) -> SheetText {
    SheetText {
        at,
        height,
        content,
        anchor: TextAnchor::Middle,
        angle,
    }
}

fn affixes(measure: &DimensionMeasure) -> (String, String) {
    match measure {
        DimensionMeasure::Linear { .. } | DimensionMeasure::Parallel { .. } => {
            (String::new(), String::new())
        }

        DimensionMeasure::Radius(_) => (RADIUS_PREFIX.to_string(), String::new()),

        DimensionMeasure::Diameter(_) | DimensionMeasure::CylinderDiameter(_) => {
            (DIAMETER_SIGN.to_string(), String::new())
        }

        DimensionMeasure::Angle { .. } => (String::new(), DEGREE_SIGN.to_string()),
    }
}

pub fn deviation_text(deviation: f64, suffix: &str) -> String {
    let magnitude = format_decimals(deviation.abs(), DEVIATION_DECIMALS);

    if magnitude == "0" {
        return "0".to_owned();
    }

    let sign = if deviation > 0.0 { '+' } else { MINUS_SIGN };
    format!("{sign}{magnitude}{suffix}")
}

#[derive(Clone, Debug, PartialEq)]
pub enum ValueLines {
    One(String),
    Stacked {
        main: String,
        upper: String,
        lower: String,
    },
    Limits {
        upper: String,
        lower: String,
    },
}

pub fn value_lines(
    measure: &DimensionMeasure,
    value: Option<f64>,
    decimals: u8,
    tolerance: Option<DimensionTolerance>,
) -> ValueLines {
    let (prefix, suffix) = affixes(measure);
    let written = |value: f64, decimals: usize| {
        format!("{prefix}{}{suffix}", format_decimals(value, decimals))
    };
    let Some(value) = value else {
        return ValueLines::One(format!("{prefix}{UNKNOWN_VALUE}{suffix}"));
    };

    let main = written(value, usize::from(decimals));

    match tolerance {
        None => ValueLines::One(main),
        Some(DimensionTolerance::Symmetric(deviation)) => ValueLines::One(format!(
            "{main} {PLUS_MINUS_SIGN}{}{suffix}",
            format_decimals(deviation, DEVIATION_DECIMALS)
        )),
        Some(DimensionTolerance::Deviations { upper, lower }) => ValueLines::Stacked {
            main,
            upper: deviation_text(upper, &suffix),
            lower: deviation_text(lower, &suffix),
        },

        Some(DimensionTolerance::Limits { upper, lower }) => {
            let places = usize::from(decimals).max(DEVIATION_DECIMALS);
            ValueLines::Limits {
                upper: written(value + upper, places),
                lower: written(value + lower, places),
            }
        }

        Some(DimensionTolerance::Fit { fit, deviations }) => {
            let main = format!("{main} {}", fit.code());

            match fit.deviations(value).filter(|_| deviations) {
                Some((upper, lower)) => ValueLines::Stacked {
                    main,
                    upper: deviation_text(upper, &suffix),
                    lower: deviation_text(lower, &suffix),
                },
                None => ValueLines::One(main),
            }
        }
    }
}

impl ValueLines {
    fn width(&self) -> f64 {
        let height = DIMENSION_TEXT_HEIGHT;
        match self {
            Self::One(main) => text_width(main, height),

            Self::Stacked { main, upper, lower } => {
                text_width(main, height)
                    + STACK_GAP
                    + text_width(upper, DEVIATION_TEXT_HEIGHT)
                        .max(text_width(lower, DEVIATION_TEXT_HEIGHT))
            }

            Self::Limits { upper, lower } => {
                text_width(upper, height).max(text_width(lower, height))
            }
        }
    }

    fn texts(&self, at: Point2, angle: f64) -> Vec<SheetText> {
        let height = DIMENSION_TEXT_HEIGHT;
        let along = Vector2::from_angle(angle);
        let up = along.perp();

        match self {
            Self::One(main) => vec![dimension_text(at, angle, main.clone())],

            Self::Stacked { main, upper, lower } => {
                let main_width = text_width(main, height);
                let left = at - along * (self.width() / 2.0);

                let stack_left = left + along * (main_width + STACK_GAP);
                let small = DEVIATION_TEXT_HEIGHT;
                let lower_middle = up * ((small - height) / 2.0);

                let upper_middle = lower_middle + up * (small + STACK_GAP);
                let stacked = |content: &String, lifted: Vector2| {
                    let half = text_width(content, small) / 2.0;
                    sheet_text(
                        stack_left + along * half + lifted,
                        small,
                        angle,
                        content.clone(),
                    )
                };

                vec![
                    dimension_text(left + along * (main_width / 2.0), angle, main.clone()),
                    stacked(upper, upper_middle),
                    stacked(lower, lower_middle),
                ]
            }

            Self::Limits { upper, lower } => vec![
                dimension_text(at + up * (height + STACK_GAP), angle, upper.clone()),
                dimension_text(at, angle, lower.clone()),
            ],
        }
    }
}

pub(crate) struct Laid {
    pub(crate) lines: Vec<SheetMark>,
    pub(crate) arrows: Vec<SheetMark>,
    pub(crate) texts: Vec<SheetText>,
    pub(crate) measure: SheetMeasure,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Dodge {
    Kept,
    Slid(f64),
    OtherEnd,
    Turned(f64),
}

impl Dodge {
    fn tried(geometry: &DimensionGeometry) -> Vec<Self> {
        match geometry {
            DimensionGeometry::Linear { .. } | DimensionGeometry::Angle { .. } => SLIDES
                .into_iter()
                .map(Self::Slid)
                .chain([Self::OtherEnd])
                .collect(),
            DimensionGeometry::Radial { .. } => (1..=LEADER_TURNS)
                .flat_map(|step| {
                    let turn = step as f64 * LEADER_TURN;
                    [Self::Turned(turn), Self::Turned(-turn)]
                })
                .collect(),
        }
    }

    fn slide(self) -> f64 {
        match self {
            Self::Slid(slide) => slide,
            Self::Kept | Self::OtherEnd | Self::Turned(_) => 0.0,
        }
    }

    fn turn(self) -> f64 {
        match self {
            Self::Turned(turn) => turn,
            Self::Kept | Self::Slid(_) | Self::OtherEnd => 0.0,
        }
    }

    fn value_end(self, toward: SpanEnd) -> SpanEnd {
        match (self, toward) {
            (Self::OtherEnd, SpanEnd::Start) => SpanEnd::End,
            (Self::OtherEnd, SpanEnd::End) => SpanEnd::Start,
            (Self::Kept | Self::Slid(_) | Self::Turned(_), _) => toward,
        }
    }

    fn along_span(self, layout: &SpanLayout, value_width: f64, height: f64) -> f64 {
        let room = match layout.value_outside {
            Some(_) => 0.0,
            None => ((layout.length - value_width) / 2.0 - LABEL_CLEARANCE * height).max(0.0),
        };
        layout.value + room * self.slide()
    }
}

pub(crate) fn linear_on_sheet(
    (first, second): (Point2, Point2),
    along: Vector2,
    place: Point2,
    value: &ValueLines,
    (text_offset, dodge): (f64, Dodge),
) -> Option<Laid> {
    let height = DIMENSION_TEXT_HEIGHT;
    let normal = along.perp();
    let level = place.dot(normal);

    let foot = |point: Point2| point + normal * (level - point.dot(normal));
    let (start, end) = (foot(first), foot(second));

    let span = (end - start).try_normalize()?;
    let mut lines = Vec::new();

    for (point, on_line) in [(first, start), (second, end)] {
        let reach = level - point.dot(normal);

        if reach.abs() > EXTENSION_GAP * height {
            let outward = if reach >= 0.0 { normal } else { -normal };
            let (from, to) = extension_line(point, on_line, outward, height);

            lines.push(SheetMark::Line(from, to));
        }
    }

    let angle = readable_angle(span.y.atan2(span.x));
    let text_along = Vector2::from_angle(angle);

    let rightward = (place - (start + end) / 2.0).dot(text_along) > -DEGENERATE;
    let width = value.width();

    let layout = SpanLayout::new(
        start.distance(end),
        width,
        height,
        dodge.value_end(SpanEnd::reading(span, rightward)),
    );

    let straight = layout.straight(start, span, height);
    let (line, arrows) = straight.split_first()?;

    lines.push(SheetMark::Line(line.0, line.1));

    let at = start
        + span * dodge.along_span(&layout, width, height)
        + text_along * text_offset
        + text_along.perp() * TEXT_LIFT * height;
    Some(Laid {
        lines,
        arrows: lines_of(arrows.iter().copied()),
        texts: value.texts(at, angle),
        measure: SheetMeasure::Linear {
            first,
            second,
            line: end,
            angle: span.y.atan2(span.x),
        },
    })
}

fn radial_on_sheet(
    (centre, radius, arc): (Point2, f64, Option<ArcSpan>),
    diameter: bool,
    place: Point2,
    value: &ValueLines,
    (text_offset, dodge): (f64, Dodge),
) -> Option<Laid> {
    let height = DIMENSION_TEXT_HEIGHT;
    let placed_toward = (place - centre)
        .try_normalize()
        .unwrap_or(CIRCLE_LEADER_DIRECTION);
    let toward = Vector2::from_angle(dodge.turn()).rotate(placed_toward);

    let off_the_arc = arc.is_some_and(|arc| !arc.holds(toward.y.atan2(toward.x)));

    if dodge != Dodge::Kept && off_the_arc {
        return None;
    }

    let on_curve = centre + toward * radius;
    let out = (place - centre)
        .length()
        .max(radius + LEADER_OVERSHOOT * height);

    let reach = centre + toward * out;
    let width = value.width();

    let at = reach + toward * (LEADER_TEXT_GAP * height + width / 2.0 + text_offset);

    let (outward, stub) = if arrow_fits(radius, height) {
        (toward, 0.0)
    } else {
        (-toward, (ARROW_LENGTH + ARROW_STUB) * height)
    };
    let mut lines = Vec::new();
    let mut arrows = Vec::new();

    let measure = if diameter {
        let far = centre - toward * radius;

        lines.push(SheetMark::Line(far - toward * stub, reach));
        arrows.extend(lines_of(arrowhead(far, -outward, height)));
        SheetMeasure::Diameter {
            near: on_curve,
            far,
        }
    } else {
        lines.push(SheetMark::Line(centre, reach));
        SheetMeasure::Radius {
            center: centre,
            on_curve,
        }
    };

    arrows.extend(lines_of(arrowhead(on_curve, outward, height)));
    Some(Laid {
        lines,
        arrows,
        texts: value.texts(at, 0.0),
        measure,
    })
}

fn angle_on_sheet(
    vertex: Point2,
    (first, second): (AngleRay, AngleRay),
    sweep: f64,
    place: Point2,
    value: &ValueLines,
    (text_offset, dodge): (f64, Dodge),
) -> Laid {
    let height = DIMENSION_TEXT_HEIGHT;
    let radius = vertex.distance(place).max(2.0 * height);
    let start = first.direction.y.atan2(first.direction.x);
    let end = start + sweep;

    let towards_end = (place - vertex).dot(Vector2::from_angle(start + sweep / 2.0).perp());
    let width = value.width();

    let layout = SpanLayout::new(
        radius * sweep,
        width,
        height,
        dodge.value_end(if towards_end > -DEGENERATE {
            SpanEnd::End
        } else {
            SpanEnd::Start
        }),
    );

    let middle = start + (dodge.along_span(&layout, width, height) + text_offset) / radius;
    let (from_angle, to_angle) = layout.swept(radius, start);

    let mut lines = vec![SheetMark::Arc {
        center: vertex,
        radius,
        start: from_angle,
        end: to_angle,
    }];

    for ray in [first, second] {
        let (low, high) = ray.reach;
        let at = |distance: f64| vertex + ray.direction * distance;

        if radius > high + EXTENSION_GAP * height {
            lines.push(SheetMark::Line(
                at(high + EXTENSION_GAP * height),
                at(radius + EXTENSION_OVERSHOOT * height),
            ));
        } else if radius < low - EXTENSION_GAP * height {
            lines.push(SheetMark::Line(
                at(radius - EXTENSION_OVERSHOOT * height),
                at(low - EXTENSION_GAP * height),
            ));
        }
    }

    let from = arc_point(vertex, radius, start);
    let to = arc_point(vertex, radius, end);

    Laid {
        lines,
        arrows: lines_of(layout.arc_arrows(vertex, radius, start, height)),
        texts: value.texts(
            arc_point(vertex, radius + TEXT_LIFT * height, middle),
            readable_angle(middle - FRAC_PI_2),
        ),
        measure: SheetMeasure::Angular {
            vertex,
            first: from,
            second: to,
            arc: arc_point(vertex, radius, start + sweep / 2.0),
        },
    }
}

fn on_sheet_of(placed: &PlacedView, geometry: DimensionGeometry) -> DimensionGeometry {
    let scale = placed.scale;
    match geometry {
        DimensionGeometry::Linear {
            first,
            second,
            along,
            value,
        } => DimensionGeometry::Linear {
            first: placed.on_sheet(first),
            second: placed.on_sheet(second),
            along,
            value,
        },
        DimensionGeometry::Radial {
            centre,
            radius,
            diameter,
            arc,
        } => DimensionGeometry::Radial {
            centre: placed.on_sheet(centre),
            radius: radius * scale,
            diameter,
            arc,
        },

        DimensionGeometry::Angle {
            vertex,
            first,
            second,
            sweep,
        } => {
            let scaled = |ray: AngleRay| AngleRay {
                reach: (ray.reach.0 * scale, ray.reach.1 * scale),
                ..ray
            };
            DimensionGeometry::Angle {
                vertex: placed.on_sheet(vertex),
                first: scaled(first),
                second: scaled(second),
                sweep,
            }
        }
    }
}

fn laid_dimension(
    dimension: &DrawingDimension,
    geometry: DimensionGeometry,
    placed: &PlacedView,
    dodge: Dodge,
) -> Option<Laid> {
    let value = value_lines(
        &dimension.measure,
        Some(geometry.value()),
        dimension.decimals,
        dimension.tolerance,
    );
    let place = placed.on_sheet(dimension.place);
    let offset = (dimension.text_offset, dodge);

    match on_sheet_of(placed, geometry) {
        DimensionGeometry::Linear {
            first,
            second,
            along,
            ..
        } => linear_on_sheet((first, second), along, place, &value, offset),
        DimensionGeometry::Radial {
            centre,
            radius,
            diameter,
            arc,
        } => radial_on_sheet((centre, radius, arc), diameter, place, &value, offset),
        DimensionGeometry::Angle {
            vertex,
            first,
            second,
            sweep,
        } => Some(angle_on_sheet(
            vertex,
            (first, second),
            sweep,
            place,
            &value,
            offset,
        )),
    }
}

fn value_placed_by_hand(dimension: &DrawingDimension) -> bool {
    dimension.text_offset != 0.0
}

fn arrows_move(dimension: &DrawingDimension, geometry: &DimensionGeometry) -> bool {
    matches!(geometry, DimensionGeometry::Radial { .. }) && !value_placed_by_hand(dimension)
}

fn dodged(
    dimension: &DrawingDimension,
    geometry: DimensionGeometry,
    placed: &PlacedView,
    (clearance, held): (&Clearance, Option<Dodge>),
) -> Option<(Laid, Dodge)> {
    let kept = laid_dimension(dimension, geometry, placed, Dodge::Kept)?;

    if value_placed_by_hand(dimension) {
        return Some((kept, Dodge::Kept));
    }

    let owner = Annotation::Dimension(dimension.id);
    let moves = arrows_move(dimension, &geometry);

    let clash_of = |laid: &Laid| {
        let moving: &[SheetMark] = if moves { &laid.arrows } else { &[] };
        clearance.clash(owner, &laid.texts, moving)
    };

    let mut best = (clash_of(&kept), kept, Dodge::Kept);
    let tries = held
        .filter(|held| *held != Dodge::Kept)
        .into_iter()
        .chain(Dodge::tried(&geometry));

    for dodge in tries {
        if best.0 == Clash::Clear {
            break;
        }

        let Some(laid) = laid_dimension(dimension, geometry, placed, dodge) else {
            continue;
        };
        let clash = clash_of(&laid);

        if clash < best.0 {
            best = (clash, laid, dodge);
        }
    }

    let (_, laid, dodge) = best;
    Some((laid, dodge))
}

fn broken_dimension(
    dimension: &DrawingDimension,
    placed: &PlacedView,
    problem: AnnotationProblem,
) -> SheetAnnotation {
    let at = placed.on_sheet(dimension.place);
    let content = match value_lines(&dimension.measure, None, dimension.decimals, None) {
        ValueLines::One(content) => content,
        ValueLines::Stacked { main, .. } => main,
        ValueLines::Limits { lower, .. } => lower,
    };
    let reach = Vector2::new(
        text_width(&content, DIMENSION_TEXT_HEIGHT) / 2.0 + BROKEN_REACH * DIMENSION_TEXT_HEIGHT,
        0.0,
    );
    SheetAnnotation {
        annotation: Annotation::Dimension(dimension.id),
        marks: vec![SheetMark::Line(at - reach, at + reach)],
        texts: vec![dimension_text(
            at + Vector2::new(0.0, TEXT_LIFT * DIMENSION_TEXT_HEIGHT),
            0.0,
            content,
        )],
        measure: None,
        problem: Some(problem),
    }
}

pub fn dimension_problem(
    drawing: &Drawing,
    dimension: &DrawingDimension,
    lines: &DrawnLines<'_>,
) -> Option<Result<DimensionGeometry, AnnotationProblem>> {
    if !drawing.has_view(dimension.view) {
        return Some(Err(AnnotationProblem::ViewGone));
    }

    if !is_measured_view(drawing, dimension.view) {
        return Some(Err(AnnotationProblem::Isometric));
    }

    let measured = measured_lines(drawing, lines, dimension.view)?;

    if let Some(problem) = cropped_away(lines, dimension.view, lines_measured(&dimension.measure)) {
        return Some(Err(problem));
    }
    Some(dimension_geometry(
        &dimension.measure,
        dimension.place,
        measured,
    ))
}

struct LaidDimension {
    laid: SheetAnnotation,
    dodge: Dodge,
    lines: usize,
}

struct MeasuredDimension<'a> {
    dimension: &'a DrawingDimension,
    placed: PlacedView,
    outcome: Result<DimensionGeometry, AnnotationProblem>,
}

impl<'a> MeasuredDimension<'a> {
    fn of(
        drawing: &Drawing,
        dimension: &'a DrawingDimension,
        (plan, lines): (&SheetPlan, &DrawnLines<'_>),
    ) -> Option<Self> {
        Some(Self {
            dimension,
            placed: *plan.placed(dimension.view)?,
            outcome: dimension_problem(drawing, dimension, lines)?,
        })
    }

    fn owner(&self) -> Annotation {
        Annotation::Dimension(self.dimension.id)
    }

    fn arrows_move(&self) -> bool {
        self.outcome
            .is_ok_and(|geometry| arrows_move(self.dimension, &geometry))
    }

    fn standing_arrows(&self) -> Vec<SheetMark> {
        match self.outcome {
            Ok(geometry) if !arrows_move(self.dimension, &geometry) => {
                laid_dimension(self.dimension, geometry, &self.placed, Dodge::Kept)
                    .map(|laid| laid.arrows)
                    .unwrap_or_default()
            }

            Ok(_) | Err(_) => Vec::new(),
        }
    }
}

fn sheet_dimension(
    measured: &MeasuredDimension<'_>,
    keeping: (&Clearance, Option<Dodge>),
) -> LaidDimension {
    let MeasuredDimension {
        dimension,
        placed,
        outcome,
    } = measured;

    let laid = outcome.and_then(|geometry| {
        dodged(dimension, geometry, placed, keeping).ok_or(AnnotationProblem::Degenerate)
    });

    match laid {
        Ok((laid, dodge)) => LaidDimension {
            lines: laid.lines.len(),
            laid: SheetAnnotation {
                annotation: Annotation::Dimension(dimension.id),
                marks: laid.lines.into_iter().chain(laid.arrows).collect(),
                texts: laid.texts,
                measure: Some(laid.measure),
                problem: None,
            },
            dodge,
        },

        Err(problem) => {
            let laid = broken_dimension(dimension, placed, problem);
            LaidDimension {
                lines: laid.marks.len(),
                laid,
                dodge: Dodge::Kept,
            }
        }
    }
}

pub fn note_on_sheet(plan: &SheetPlan, at: Point2) -> Point2 {
    let half = plan.view_area.size() / 2.0;
    plan.view_area.center() + at.clamp(-half, half)
}

pub fn note_place(plan: &SheetPlan, on_sheet: Point2) -> Point2 {
    let half = plan.view_area.size() / 2.0;
    (on_sheet - plan.view_area.center()).clamp(-half, half)
}

fn leader_target(
    note: &DrawingNote,
    plan: &SheetPlan,
    lines: &DrawnLines<'_>,
) -> Option<Result<Point2, AnnotationProblem>> {
    let leader = note.leader?;
    let Some(placed) = plan.placed(leader.view) else {
        return Some(Err(AnnotationProblem::ViewGone));
    };
    let view_lines = lines.get(&leader.view)?;
    Some(seen_edge(view_lines, leader.edge).map(|traced| placed.on_sheet(traced.middle())))
}

fn note_lines(note: &DrawingNote, at: Point2, height: f64) -> Vec<SheetText> {
    let pitch = line_pitch(height);

    note.text
        .split('\n')
        .enumerate()
        .filter(|(_, line)| !line.is_empty())
        .map(|(index, line)| SheetText {
            at: at - Vector2::new(0.0, pitch * index as f64),
            height,
            content: line.to_owned(),
            anchor: TextAnchor::Middle,
            angle: 0.0,
        })
        .collect()
}

fn sheet_note(note: &DrawingNote, plan: &SheetPlan, lines: &DrawnLines<'_>) -> SheetAnnotation {
    let height = NOTE_TEXT_HEIGHT;
    let at = note_on_sheet(plan, note.at);

    let texts = note_lines(note, at, height);
    let mut marks = Vec::new();
    let mut problem = None;

    match leader_target(note, plan, lines) {
        Some(Ok(target)) => {
            let half = text_width(&note.text, height) / 2.0 + LEADER_SHOULDER * height / 2.0;
            let side = if target.x >= at.x { 1.0 } else { -1.0 };

            let shoulder = at + Vector2::new(side * half, 0.0);
            let elbow = shoulder + Vector2::new(side * LEADER_SHOULDER * height, 0.0);

            marks.push(SheetMark::Line(shoulder, elbow));

            if let Some(pointing) = (target - elbow).try_normalize() {
                marks.push(SheetMark::Line(elbow, target));
                marks.extend(lines_of(arrowhead(target, pointing, height)));
            }
        }

        Some(Err(found)) => problem = Some(found),
        None => {}
    }
    SheetAnnotation {
        annotation: Annotation::Note(note.id),
        marks,
        texts,
        measure: None,
        problem,
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ValuePlaces(BTreeMap<AnnotationId, Dodge>);

impl ValuePlaces {
    fn held(&self, dimension: AnnotationId) -> Option<Dodge> {
        self.0.get(&dimension).copied()
    }
}

impl SheetPlan {
    pub fn annotate(&mut self, drawing: &Drawing, lines: &DrawnLines<'_>, callouts: &CalloutTexts) {
        self.annotate_holding(drawing, lines, callouts, &ValuePlaces::default());
    }

    pub fn annotate_holding(
        &mut self,
        drawing: &Drawing,
        lines: &DrawnLines<'_>,
        callouts: &CalloutTexts,
        held: &ValuePlaces,
    ) -> ValuePlaces {
        let centres: Vec<SheetAnnotation> = drawing
            .centres
            .iter()
            .filter_map(|centre| sheet_centre(drawing, centre, self, lines))
            .collect();
        let notes: Vec<SheetAnnotation> = drawing
            .notes
            .iter()
            .map(|note| sheet_note(note, self, lines))
            .collect();
        let laid_callouts: Vec<SheetAnnotation> = drawing
            .callouts
            .iter()
            .map(|callout| sheet_callout(drawing, callout, self, lines, callouts))
            .collect();

        let mut clearance = Clearance::of_sheet(self, lines, drawing.hidden_lines);

        for laid in centres.iter().chain(&notes).chain(&laid_callouts) {
            clearance.add(laid);
        }

        let sets: Vec<SheetAnnotation> = drawing
            .dimension_sets
            .iter()
            .flat_map(|set| sheet_set(drawing, set, self, lines))
            .collect();

        for laid in &sets {
            clearance.add(laid);
        }

        let mut by_id: Vec<&DrawingDimension> = drawing.dimensions.iter().collect();

        by_id.sort_by_key(|dimension| dimension.id);

        let measured: Vec<MeasuredDimension<'_>> = by_id
            .into_iter()
            .filter_map(|dimension| MeasuredDimension::of(drawing, dimension, (&*self, lines)))
            .collect();

        for dimension in &measured {
            clearance.add_arrows(dimension.owner(), &dimension.standing_arrows());
        }

        let mut laid_dimensions = BTreeMap::new();
        let mut breakable = BTreeMap::new();
        let mut chosen = ValuePlaces::default();

        for dimension in &measured {
            let id = dimension.dimension.id;
            let LaidDimension { laid, dodge, lines } =
                sheet_dimension(dimension, (&clearance, held.held(id)));

            clearance.add_dimension(&laid, lines);

            if dimension.arrows_move() {
                clearance.add_arrows(laid.annotation, laid.marks.get(lines..).unwrap_or_default());
            }

            if dodge != Dodge::Kept {
                chosen.0.insert(id, dodge);
            }

            breakable.insert(id, lines);
            laid_dimensions.insert(id, laid);
        }

        let dimensions: Vec<SheetAnnotation> = drawing
            .dimensions
            .iter()
            .filter_map(|dimension| laid_dimensions.remove(&dimension.id))
            .collect();

        self.annotations = centres
            .into_iter()
            .chain(dimensions)
            .chain(sets)
            .chain(notes)
            .chain(laid_callouts)
            .collect();
        self.break_lines_at_values(&breakable);
        chosen
    }

    fn break_lines_at_values(&mut self, breakable: &BTreeMap<AnnotationId, usize>) {
        let gaps = self.value_gaps();

        for laid in &mut self.annotations {
            let Annotation::Dimension(id) = laid.annotation else {
                continue;
            };
            let Some(lines) = breakable.get(&id).filter(|_| laid.problem.is_none()) else {
                continue;
            };

            let arrows = laid.marks.split_off((*lines).min(laid.marks.len()));
            let broken = laid
                .marks
                .iter()
                .flat_map(|mark| gaps.broken(*mark, Some(laid.annotation)))
                .chain(arrows)
                .collect();

            laid.marks = broken;
        }
    }

    pub fn annotation(&self, annotation: Annotation) -> Option<&SheetAnnotation> {
        self.annotations
            .iter()
            .find(|laid| laid.annotation == annotation)
    }

    pub fn annotation_bounds(&self, annotation: Annotation) -> Option<Aabb2> {
        self.annotations
            .iter()
            .filter(|laid| laid.annotation == annotation)
            .filter_map(SheetAnnotation::bounds)
            .reduce(Aabb2::union)
    }

    pub fn annotation_at(&self, point: Point2, reach: f64) -> Option<Annotation> {
        self.annotations
            .iter()
            .map(|laid| (laid.distance_to(point), laid.annotation))
            .filter(|(distance, _)| *distance <= reach)
            .min_by(|left, right| left.0.total_cmp(&right.0))
            .map(|(_, annotation)| annotation)
    }

    pub fn moved_annotation(&self, drawing: &mut Drawing, annotation: Annotation, by: Vector2) {
        match annotation {
            Annotation::Dimension(id) => {
                let Some(dimension) = drawing.dimension(id).copied() else {
                    return;
                };
                let Some(placed) = self.placed(dimension.view) else {
                    return;
                };

                let moved = dimension.place + by / placed.scale.max(f64::MIN_POSITIVE);

                if let Some(dimension) = drawing.dimension_mut(id) {
                    dimension.place = moved;
                }
            }

            Annotation::Note(id) => {
                let Some(note) = drawing.note(id) else {
                    return;
                };
                let moved = note_place(self, note_on_sheet(self, note.at) + by);

                if let Some(note) = drawing.note_mut(id) {
                    note.at = moved;
                }
            }

            Annotation::Callout(id) => {
                let Some(callout) = drawing.callout(id) else {
                    return;
                };
                let moved = note_place(self, note_on_sheet(self, callout.at) + by);

                if let Some(callout) = drawing.callout_mut(id) {
                    callout.at = moved;
                }
            }

            Annotation::DimensionSet(id) => {
                let Some(set) = drawing.dimension_set(id) else {
                    return;
                };
                let Some(placed) = self.placed(set.view) else {
                    return;
                };

                let moved = set.place + by / placed.scale.max(f64::MIN_POSITIVE);

                if let Some(set) = drawing.dimension_set_mut(id) {
                    set.place = moved;
                }
            }

            Annotation::Centre(_) => {}
        }
    }
}

pub fn view_place(placed: &PlacedView, on_sheet: Point2) -> Point2 {
    (on_sheet - placed.origin) / placed.scale.max(f64::MIN_POSITIVE)
}
