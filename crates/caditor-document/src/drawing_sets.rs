use std::iter;

use caditor_expression::format_decimals;
use caditor_geometry::{Aabb2, Point2, Vector2};
use caditor_sketch::annotation::{EXTENSION_GAP, LEADER_TEXT_GAP, TEXT_LIFT, readable_angle};

use crate::{
    drawing_dimensions::{
        AnnotationProblem, DIMENSION_TEXT_HEIGHT, DimensionRefusal, Dodge, DrawnLines, EdgePick,
        MINUS_SIGN, SeenLine, SheetAnnotation, UNKNOWN_VALUE, ValueLines, cropped_away,
        is_measured_view, linear_on_sheet, measured_lines, seen_edge,
    },
    drawing_sheet::{PlacedView, SheetMark, SheetPlan, SheetText, TextAnchor, text_width},
    drawing_views::ViewLines,
    drawings::{
        Annotation, AnnotationId, Drawing, DrawnView, EdgePoint, MAX_DETAIL_EXTENT,
        MAX_DIMENSION_DECIMALS,
    },
    edit::EditError,
};

pub const MAX_DIMENSION_SET_MEMBERS: usize = 40;
pub const BASELINE_SPACING: f64 = 7.0;
pub const ORDINATE_PITCH: f64 = 5.0;
pub const SET_STANDOFF: f64 = 10.0;
pub const JOG_LEG: f64 = 1.0;
pub const JOG_RUN: f64 = 1.0;
const LOST_REACH: f64 = 1.5;
const SAME_PLACE: f64 = 1e-9;

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum DimensionSetKind {
    #[default]
    Baseline,
    Ordinate,
}

impl DimensionSetKind {
    pub const ALL: [Self; 2] = [Self::Baseline, Self::Ordinate];

    pub fn name(self) -> &'static str {
        match self {
            Self::Baseline => "Baseline dimensions",
            Self::Ordinate => "Ordinate dimensions",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Baseline => "baseline",
            Self::Ordinate => "ordinate",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.key() == key)
    }
}

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum SetAxis {
    #[default]
    Horizontal,
    Vertical,
}

impl SetAxis {
    pub const ALL: [Self; 2] = [Self::Horizontal, Self::Vertical];

    pub fn name(self) -> &'static str {
        match self {
            Self::Horizontal => "Horizontal",
            Self::Vertical => "Vertical",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Horizontal => "horizontal",
            Self::Vertical => "vertical",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|axis| axis.key() == key)
    }

    pub fn along(self) -> Vector2 {
        match self {
            Self::Horizontal => Vector2::X,
            Self::Vertical => Vector2::Y,
        }
    }

    pub fn from_place(points: &[Point2], place: Point2) -> Self {
        let Some(bounds) = Aabb2::from_points(points.iter().copied()) else {
            return Self::default();
        };
        let (low, high) = (bounds.min(), bounds.max());

        let across = low.x <= place.x && place.x <= high.x;
        let up = low.y <= place.y && place.y <= high.y;

        match (across, up) {
            (true, false) => Self::Horizontal,
            (false, true) => Self::Vertical,
            _ if bounds.size().y > bounds.size().x => Self::Vertical,
            _ => Self::Horizontal,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DimensionSet {
    pub id: AnnotationId,
    pub view: DrawnView,
    pub kind: DimensionSetKind,
    pub axis: SetAxis,
    pub origin: EdgePoint,
    pub members: Vec<EdgePoint>,
    pub place: Point2,
    pub decimals: u8,
}

impl DimensionSet {
    pub fn points(&self) -> impl Iterator<Item = EdgePoint> + '_ {
        iter::once(self.origin).chain(self.members.iter().copied())
    }

    pub fn holds(&self, point: EdgePoint) -> bool {
        self.points().any(|held| held == point)
    }

    pub fn heap_size(&self) -> usize {
        size_of_val(self.members.as_slice())
    }

    pub(crate) fn checked(&self) -> Result<(), EditError> {
        let reach = MAX_DETAIL_EXTENT;

        if !(self.place.is_finite() && self.place.x.abs() <= reach && self.place.y.abs() <= reach) {
            return Err(EditError::DimensionPlaceOutOfRange);
        }

        if self.decimals > MAX_DIMENSION_DECIMALS {
            return Err(EditError::DimensionDecimals(self.decimals));
        }

        if self.members.is_empty() {
            return Err(EditError::DimensionSetEmpty);
        }

        if self.members.len() > MAX_DIMENSION_SET_MEMBERS {
            return Err(EditError::DimensionSetTooLarge {
                members: self.members.len(),
            });
        }

        let points: Vec<EdgePoint> = self.points().collect();

        for (index, point) in points.iter().enumerate() {
            if points.iter().take(index).any(|other| other == point) {
                return Err(EditError::DimensionSetPointRepeated);
            }
        }
        Ok(())
    }
}

pub fn set_value_text(kind: DimensionSetKind, value: f64, decimals: u8) -> String {
    let places = usize::from(decimals);
    let magnitude = format_decimals(value.abs(), places);

    match kind {
        DimensionSetKind::Ordinate if value < 0.0 && magnitude != "0" => {
            format!("{MINUS_SIGN}{magnitude}")
        }

        DimensionSetKind::Baseline | DimensionSetKind::Ordinate => magnitude,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SetGeometry {
    pub origin: Point2,
    pub members: Vec<Result<Point2, AnnotationProblem>>,
}

impl SetGeometry {
    pub fn values(&self, set: &DimensionSet) -> Vec<Result<f64, AnnotationProblem>> {
        let along = set.axis.along();

        self.members
            .iter()
            .map(|member| {
                let reach = ((*member)? - self.origin).dot(along);

                match set.kind {
                    DimensionSetKind::Baseline if reach.abs() <= SAME_PLACE => {
                        Err(AnnotationProblem::Degenerate)
                    }

                    DimensionSetKind::Baseline => Ok(reach.abs()),
                    DimensionSetKind::Ordinate => Ok(reach),
                }
            })
            .collect()
    }
}

fn point_in(
    measured: &ViewLines,
    lines: &DrawnLines<'_>,
    view: DrawnView,
    point: EdgePoint,
) -> Result<Point2, AnnotationProblem> {
    if let Some(problem) = cropped_away(lines, view, [SeenLine::Edge(point.edge)]) {
        return Err(problem);
    }
    seen_edge(measured, point.edge)?.spot(point.spot)
}

pub fn set_geometry(
    drawing: &Drawing,
    set: &DimensionSet,
    lines: &DrawnLines<'_>,
) -> Option<Result<SetGeometry, AnnotationProblem>> {
    if !drawing.has_view(set.view) {
        return Some(Err(AnnotationProblem::ViewGone));
    }

    if !is_measured_view(drawing, set.view) {
        return Some(Err(AnnotationProblem::Isometric));
    }

    let measured = measured_lines(drawing, lines, set.view)?;
    let origin = match point_in(measured, lines, set.view, set.origin) {
        Ok(origin) => origin,
        Err(problem) => return Some(Err(problem)),
    };
    Some(Ok(SetGeometry {
        origin,
        members: set
            .members
            .iter()
            .map(|member| point_in(measured, lines, set.view, *member))
            .collect(),
    }))
}

pub fn set_point_at(
    drawing: &Drawing,
    lines: &DrawnLines<'_>,
    pick: EdgePick,
) -> Result<(EdgePoint, Point2), DimensionRefusal> {
    if !is_measured_view(drawing, pick.view) {
        return Err(DimensionRefusal::Isometric);
    }

    let measured = measured_lines(drawing, lines, pick.view).ok_or(AnnotationProblem::EdgeGone)?;
    let seen = seen_edge(measured, pick.edge)?;

    if seen.straight().is_none() && seen.round().is_none() {
        return Err(DimensionRefusal::Unmeasurable);
    }

    let point = EdgePoint {
        edge: pick.edge,
        spot: seen.nearest_spot(pick.at),
    };
    Ok((point, seen.spot(point.spot)?))
}

pub fn default_set_place(points: &[Point2], axis: SetAxis, scale: f64) -> Point2 {
    let Some(bounds) = Aabb2::from_points(points.iter().copied()) else {
        return Point2::ZERO;
    };
    let standoff = SET_STANDOFF / scale.max(f64::MIN_POSITIVE);
    let centre = bounds.center();

    match axis {
        SetAxis::Horizontal => Point2::new(centre.x, bounds.min().y - standoff),
        SetAxis::Vertical => Point2::new(bounds.min().x - standoff, centre.y),
    }
}

pub fn spread_apart(ideal: &[f64], pitch: f64) -> Vec<f64> {
    let mut pools: Vec<(f64, usize)> = Vec::new();

    for (index, at) in ideal.iter().enumerate() {
        pools.push((at - index as f64 * pitch, 1));

        while let [.., (low_sum, low_count), (high_sum, high_count)] = pools.as_slice() {
            let (low_sum, low_count, high_sum, high_count) =
                (*low_sum, *low_count, *high_sum, *high_count);

            if low_sum / low_count as f64 <= high_sum / high_count as f64 {
                break;
            }

            pools.pop();
            pools.pop();
            pools.push((low_sum + high_sum, low_count + high_count));
        }
    }
    pools
        .into_iter()
        .flat_map(|(sum, count)| iter::repeat_n(sum / count as f64, count))
        .enumerate()
        .map(|(index, shifted)| shifted + index as f64 * pitch)
        .collect()
}

struct Frame {
    along: Vector2,
    normal: Vector2,
}

impl Frame {
    fn of(axis: SetAxis) -> Self {
        let along = axis.along();
        Self {
            along,
            normal: along.perp(),
        }
    }

    fn at(&self, along: f64, across: f64) -> Point2 {
        self.along * along + self.normal * across
    }
}

fn lost_mark(
    owner: Annotation,
    at: Point2,
    along: Vector2,
    problem: AnnotationProblem,
) -> SheetAnnotation {
    let height = DIMENSION_TEXT_HEIGHT;
    let reach = along * (text_width(UNKNOWN_VALUE, height) / 2.0 + LOST_REACH * height);
    let angle = readable_angle(along.y.atan2(along.x));

    SheetAnnotation {
        annotation: owner,
        marks: vec![SheetMark::Line(at - reach, at + reach)],
        texts: vec![SheetText {
            at: at + Vector2::from_angle(angle).perp() * TEXT_LIFT * height,
            height,
            content: UNKNOWN_VALUE.to_owned(),
            anchor: TextAnchor::Middle,
            angle,
        }],
        measure: None,
        problem: Some(problem),
    }
}

fn outward(level: f64, points: &[f64]) -> f64 {
    let middle = points.iter().sum::<f64>() / points.len().max(1) as f64;

    if level >= middle { 1.0 } else { -1.0 }
}

struct Sorted {
    found: Vec<(Point2, f64)>,
    lost: Vec<AnnotationProblem>,
}

fn sorted(set: &DimensionSet, geometry: &SetGeometry, placed: &PlacedView) -> Sorted {
    let mut found = Vec::new();
    let mut lost = Vec::new();

    for (point, value) in geometry.members.iter().zip(geometry.values(set)) {
        match (point, value) {
            (Ok(point), Ok(value)) => found.push((placed.on_sheet(*point), value)),
            (Err(problem), _) => lost.push(*problem),
            (_, Err(problem)) => lost.push(problem),
        }
    }
    Sorted { found, lost }
}

fn baseline_on_sheet(
    set: &DimensionSet,
    geometry: &SetGeometry,
    placed: &PlacedView,
) -> Vec<SheetAnnotation> {
    let owner = Annotation::DimensionSet(set.id);
    let frame = Frame::of(set.axis);
    let origin = placed.on_sheet(geometry.origin);
    let place = placed.on_sheet(set.place);
    let Sorted { mut found, lost } = sorted(set, geometry, placed);

    found.sort_by(|left, right| left.1.total_cmp(&right.1));

    let base = place.dot(frame.normal);
    let heights: Vec<f64> = found
        .iter()
        .map(|(point, _)| point.dot(frame.normal))
        .chain([origin.dot(frame.normal)])
        .collect();

    let away = outward(base, &heights);
    let level = |rank: usize| base + away * rank as f64 * BASELINE_SPACING;
    let mut laid = Vec::new();

    for (rank, (point, value)) in found.iter().enumerate() {
        let on_level = origin + frame.normal * (level(rank) - origin.dot(frame.normal));
        let text = set_value_text(set.kind, *value, set.decimals);

        laid.push(
            match linear_on_sheet(
                (origin, *point),
                frame.along,
                on_level,
                &ValueLines::One(text),
                (0.0, Dodge::Kept),
            ) {
                Some(dimension) => SheetAnnotation {
                    annotation: owner,
                    marks: dimension
                        .lines
                        .into_iter()
                        .chain(dimension.arrows)
                        .collect(),
                    texts: dimension.texts,
                    measure: Some(dimension.measure),
                    problem: None,
                },
                None => lost_mark(owner, on_level, frame.along, AnnotationProblem::Degenerate),
            },
        );
    }

    for (index, problem) in lost.into_iter().enumerate() {
        let at = place + frame.normal * (level(found.len() + index) - base);

        laid.push(lost_mark(owner, at, frame.along, problem));
    }
    laid
}

fn ordinate_leader(frame: &Frame, point: Point2, end: (f64, f64), away: f64) -> Vec<SheetMark> {
    let height = DIMENSION_TEXT_HEIGHT;
    let (spot, level) = end;
    let (start_along, start_across) = (point.dot(frame.along), point.dot(frame.normal));

    let toward = if (level - start_across).abs() <= SAME_PLACE {
        away
    } else {
        (level - start_across).signum()
    };
    let start = start_across + toward * EXTENSION_GAP * height;

    if (level - start) * toward <= 0.0 {
        return Vec::new();
    }

    if (spot - start_along).abs() <= SAME_PLACE {
        return vec![SheetMark::Line(
            frame.at(start_along, start),
            frame.at(start_along, level),
        )];
    }

    let ahead = |at: f64| {
        if (at - start) * toward < 0.0 {
            start
        } else {
            at
        }
    };
    let bend = ahead(level - toward * (JOG_LEG + JOG_RUN) * height);
    let knee = ahead(level - toward * JOG_LEG * height);
    let mut marks = Vec::new();

    if (bend - start).abs() > SAME_PLACE {
        marks.push(SheetMark::Line(
            frame.at(start_along, start),
            frame.at(start_along, bend),
        ));
    }

    marks.push(SheetMark::Line(
        frame.at(start_along, bend),
        frame.at(spot, knee),
    ));

    if (level - knee).abs() > SAME_PLACE {
        marks.push(SheetMark::Line(frame.at(spot, knee), frame.at(spot, level)));
    }
    marks
}

fn ordinate_text(frame: &Frame, spot: f64, level: f64, away: f64, content: String) -> SheetText {
    let height = DIMENSION_TEXT_HEIGHT;
    let outward = frame.normal * away;
    let reach = LEADER_TEXT_GAP * height + text_width(&content, height) / 2.0;

    SheetText {
        at: frame.at(spot, level + away * reach),
        height,
        content,
        anchor: TextAnchor::Middle,
        angle: readable_angle(outward.y.atan2(outward.x)),
    }
}

fn ordinate_on_sheet(
    set: &DimensionSet,
    geometry: &SetGeometry,
    placed: &PlacedView,
) -> Vec<SheetAnnotation> {
    let owner = Annotation::DimensionSet(set.id);
    let frame = Frame::of(set.axis);
    let origin = placed.on_sheet(geometry.origin);
    let place = placed.on_sheet(set.place);
    let Sorted { found, lost } = sorted(set, geometry, placed);

    let mut standing: Vec<(Point2, String)> =
        iter::once((origin, set_value_text(set.kind, 0.0, 0)))
            .chain(
                found
                    .iter()
                    .map(|(point, value)| (*point, set_value_text(set.kind, *value, set.decimals))),
            )
            .collect();

    standing.sort_by(|left, right| left.0.dot(frame.along).total_cmp(&right.0.dot(frame.along)));

    let level = place.dot(frame.normal);
    let heights: Vec<f64> = standing
        .iter()
        .map(|(point, _)| point.dot(frame.normal))
        .collect();

    let away = outward(level, &heights);
    let ideal: Vec<f64> = standing
        .iter()
        .map(|(point, _)| point.dot(frame.along))
        .collect();
    let spots = spread_apart(&ideal, ORDINATE_PITCH);
    let mut laid = Vec::new();

    for ((point, content), spot) in standing.into_iter().zip(&spots) {
        laid.push(SheetAnnotation {
            annotation: owner,
            marks: ordinate_leader(&frame, point, (*spot, level), away),
            texts: vec![ordinate_text(&frame, *spot, level, away, content)],
            measure: None,
            problem: None,
        });
    }

    let last = spots.last().copied().unwrap_or(place.dot(frame.along));

    for (index, problem) in lost.into_iter().enumerate() {
        let spot = last + (index + 1) as f64 * ORDINATE_PITCH;

        laid.push(lost_mark(
            owner,
            frame.at(spot, level),
            frame.normal,
            problem,
        ));
    }
    laid
}

fn lost_set(
    set: &DimensionSet,
    placed: &PlacedView,
    problem: AnnotationProblem,
) -> Vec<SheetAnnotation> {
    let owner = Annotation::DimensionSet(set.id);
    let frame = Frame::of(set.axis);
    let place = placed.on_sheet(set.place);
    let standing = match set.kind {
        DimensionSetKind::Baseline => set.members.len(),
        DimensionSetKind::Ordinate => set.members.len() + 1,
    };

    (0..standing)
        .map(|index| match set.kind {
            DimensionSetKind::Baseline => lost_mark(
                owner,
                place + frame.normal * (index as f64 * BASELINE_SPACING),
                frame.along,
                problem,
            ),
            DimensionSetKind::Ordinate => lost_mark(
                owner,
                place + frame.along * (index as f64 * ORDINATE_PITCH),
                frame.normal,
                problem,
            ),
        })
        .collect()
}

pub(crate) fn sheet_set(
    drawing: &Drawing,
    set: &DimensionSet,
    plan: &SheetPlan,
    lines: &DrawnLines<'_>,
) -> Vec<SheetAnnotation> {
    let Some(placed) = plan.placed(set.view) else {
        return Vec::new();
    };

    match set_geometry(drawing, set, lines) {
        None => Vec::new(),
        Some(Err(problem)) => lost_set(set, placed, problem),
        Some(Ok(geometry)) => match set.kind {
            DimensionSetKind::Baseline => baseline_on_sheet(set, &geometry, placed),
            DimensionSetKind::Ordinate => ordinate_on_sheet(set, &geometry, placed),
        },
    }
}
