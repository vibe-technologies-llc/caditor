use std::{
    collections::{BTreeMap, BTreeSet},
    f64::consts::TAU,
};

use ahash::{AHashMap, AHashSet};
use caditor_expression::{EvalError, Expression, ParameterId, Quantity};
use caditor_geometry::{Plane, Point2, Vector2};

use crate::{
    constraint::{Constraint, DimensionError},
    curve::{ArcGeometry, BSpline, EllipseGeometry, Faceting, MAX_SPLINE_DEGREE},
    entity::{Entity, FitSpacing, MAX_DEGREE, MIN_DEGREE, MIN_PIECE_POINTS, Role, SplineKind},
    gear::{
        Gear, GearOutline, GearValueError, GearValues, ToothedOutline, gear_curve_gear,
        same_gear_bits,
    },
    id::{ConstraintId, EntityId, FIRST_UNSTORABLE_ID, Reference},
    solve::{
        arc_joint, curve_pair_gap, ellipse_gap, joined_at_end, joined_ends, not_joined, spline_gap,
        straight_spline, tally,
    },
    target::{PointTarget, listed},
    text::{Text, TextError, TextSize, is_body_edge_curve, letter_curve_text, same_text_bits},
};

pub(crate) fn spline_through(positions: &[Point2], kind: &SplineKind) -> Option<BSpline> {
    match (kind, positions) {
        (SplineKind::Control { closed: false }, _) => BSpline::clamped(positions.to_vec()),
        (SplineKind::Control { closed: true }, _) => BSpline::periodic(positions),

        (
            &SplineKind::Fit {
                closed,
                spacing: FitSpacing::Even,
            },
            _,
        ) => {
            if closed {
                BSpline::interpolate_closed(positions)
            } else {
                BSpline::interpolate(positions)
            }
        }

        (
            &SplineKind::Fit {
                closed,
                spacing: FitSpacing::Centripetal,
            },
            _,
        ) => {
            if closed {
                BSpline::interpolate_closed_centripetal(positions)
            } else {
                BSpline::interpolate_centripetal(positions)
            }
        }

        (&SplineKind::Conic { rho }, &[start, apex, end]) => BSpline::conic(start, apex, end, rho),
        (SplineKind::Conic { .. }, _) => None,
        (&SplineKind::Piece { lead, trail }, _) => BSpline::piece(positions.to_vec(), lead, trail),
        (
            SplineKind::Knotted {
                spans,
                closed: false,
            },
            _,
        ) => BSpline::knotted(positions.to_vec(), spans),
        (
            SplineKind::Knotted {
                spans,
                closed: true,
            },
            _,
        ) => BSpline::looped(positions, MAX_SPLINE_DEGREE, spans),
        (
            SplineKind::Graded {
                degree,
                spans,
                closed: false,
            },
            _,
        ) => BSpline::graded(positions.to_vec(), *degree, spans),
        (
            SplineKind::Graded {
                degree,
                spans,
                closed: true,
            },
            _,
        ) => BSpline::looped(positions, *degree, spans),
    }
}

impl SplineKind {
    pub fn curve(&self, points: &[Point2]) -> Option<BSpline> {
        spline_through(points, self)
    }
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum SketchError {
    #[error("the constraint no longer exists")]
    MissingConstraint(ConstraintId),
    #[error("the geometry it changes no longer exists")]
    NoSuchEntity(EntityId),
    #[error("{label} is reference geometry, which cannot be removed or changed")]
    ReferenceGeometry { entity: EntityId, label: String },
    #[error("{label} is still used by other geometry or constraints")]
    InUse { entity: EntityId, label: String },
    #[error("only the position or size of {label} can change, not its kind or the points it uses")]
    ChangesStructure { entity: EntityId, label: String },
    #[error("it uses an entity that does not exist")]
    MissingEntity(EntityId),
    #[error("it needs a point where the sketch has other geometry")]
    NotAPoint(EntityId),
    #[error("it would replace geometry or a constraint that already exists")]
    DuplicateId(u64),
    #[error("it would replace the sketch's origin or axes")]
    ReservedId(u64),
    #[error("the sketch has used every number it can name geometry and constraints with")]
    IdsExhausted,
    #[error("a point must have finite coordinates")]
    NotFinite,
    #[error("a circle's radius must be a finite number greater than zero")]
    InvalidRadius,
    #[error("an ellipse's minor radius must be a finite number greater than zero")]
    InvalidMinorRadius,
    #[error("a spline needs at least two control points")]
    TooFewControlPoints,
    #[error("a conic's rho must lie between 0.01 and 0.99")]
    InvalidRho,
    #[error(
        "a closed spline needs at least three points, and above degree three one more than its \
         degree"
    )]
    TooFewClosedPoints,
    #[error("a conic needs exactly its start, apex and end")]
    ConicPoints,
    #[error("a piece of a spline needs at least five control points")]
    TooFewPiecePoints,
    #[error("the end spans of a piece of a spline must be finite and longer than nothing")]
    InvalidEndSpans,
    #[error("the knot spans of a spline must be at least two, finite and longer than nothing")]
    InvalidKnotSpans,
    #[error("a spline with knot spans of its own has three control points more than it has spans")]
    KnotSpanCount,
    #[error("a closed spline with knot spans of its own has one span for each control point")]
    LoopedKnotSpanCount,
    #[error("a spline's degree must be a whole number from {MIN_DEGREE} to {MAX_DEGREE}")]
    InvalidDegree,
    #[error("the knot spans of a spline of a chosen degree must be finite and longer than nothing")]
    InvalidGradedSpans,
    #[error("a spline of a chosen degree has as many control points as spans plus its degree")]
    GradedSpanCount,
    #[error(
        "the knot spans of a spline differ so much in length that the shortest vanish beside the \
         longest"
    )]
    CollapsingKnotSpans,
    #[error("{label} cannot be cut at that point into pieces that keep its shape")]
    NoExactPiece { entity: EntityId, label: String },
    #[error("it uses {label} twice")]
    SameEntity { entity: EntityId, label: String },
    #[error("it needs {needed}, but {found} is not one")]
    WrongKind {
        entity: EntityId,
        found: String,
        needed: &'static str,
    },
    #[error("{constraint} does not apply to {first} and {second}")]
    NotApplicable {
        constraint: &'static str,
        first: String,
        second: String,
    },
    #[error("{constraint} needs {first} and {second} to share an end")]
    NotJoined {
        constraint: &'static str,
        first: String,
        second: String,
    },
    #[error("it only uses reference or projected geometry, which never moves")]
    OnlyReference,
    #[error("a centre needs at least two corners")]
    TooFewCorners,
    #[error("{point} is part of {curve}")]
    OwnPoint { point: String, curve: String },
    #[error("{first} and {second} already share their centre")]
    SharedCentre { first: String, second: String },
    #[error("the constraint has no value to set")]
    NotADimension(ConstraintId),
    #[error("{reason}")]
    Dimension {
        constraint: ConstraintId,
        reason: DimensionError,
    },
    #[error("solving was cancelled")]
    Cancelled,
    #[error("some constraints conflict with each other")]
    Conflict { constraints: Vec<ConstraintId> },
    #[error("{reason}")]
    DimensionValue { reason: DimensionError },
    #[error("the sketch has {} separate problems", .0.len())]
    Several(Vec<SketchError>),
    #[error("the sketch could not be solved from its current shape")]
    Unsolvable {
        entities: Vec<EntityId>,
        newest: Option<ConstraintId>,
    },
    #[error("{label} has no length")]
    NoLength { entity: EntityId, label: String },
    #[error("{label} is not a fit point of {spline}")]
    NotAFitPoint {
        point: EntityId,
        label: String,
        spline: String,
    },
    #[error("the spline has no direction at {label} to start a tangent handle from")]
    NoTangent { point: EntityId, label: String },
    #[error("{label} already has a tangent handle")]
    AlreadyHandled { point: EntityId, label: String },
    #[error("{label} is a point, and only curves can be construction geometry")]
    PointAsConstruction { entity: EntityId, label: String },
    #[error("{label} cannot be a piece split from itself")]
    SplitFromItself { entity: EntityId, label: String },
    #[error("{label} cannot be drawn: {reason}")]
    Text {
        text: EntityId,
        label: String,
        reason: TextError,
    },
    #[error("{0}")]
    InvalidText(TextError),
    #[error("{label} cannot be drawn: {reason}")]
    Gear {
        gear: EntityId,
        label: String,
        reason: GearValueError,
    },
    #[error("{label} is {level}, so a {kind} cannot be measured from it")]
    RunsAlong {
        entity: EntityId,
        label: String,
        level: &'static str,
        kind: &'static str,
    },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DimensionValues {
    values: BTreeMap<ConstraintId, f64>,
    texts: BTreeMap<EntityId, TextSize>,
    gears: BTreeMap<EntityId, GearValues>,
}

impl DimensionValues {
    pub fn gear(&self, gear: EntityId) -> Option<GearValues> {
        self.gears.get(&gear).copied()
    }

    pub(crate) fn gears(&self) -> &BTreeMap<EntityId, GearValues> {
        &self.gears
    }

    pub fn text(&self, text: EntityId) -> Option<TextSize> {
        self.texts.get(&text).copied()
    }

    pub(crate) fn texts(&self) -> &BTreeMap<EntityId, TextSize> {
        &self.texts
    }

    pub fn dimension(&self, constraint: ConstraintId) -> Option<f64> {
        self.values.get(&constraint).copied()
    }

    pub(crate) fn with_dimension(mut self, constraint: ConstraintId, value: f64) -> Self {
        self.values.insert(constraint, value);
        self
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = (ConstraintId, f64)> + '_ {
        self.values.iter().map(|(id, value)| (*id, *value))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DetachedConstraint {
    pub(crate) constraint: Constraint,
    active: bool,
    label: Option<Vector2>,
}

impl DetachedConstraint {
    pub(crate) fn with_constraint(self, constraint: Constraint) -> Self {
        Self { constraint, ..self }
    }

    pub(crate) fn with_entity_replaced(self, from: EntityId, to: EntityId) -> Self {
        Self {
            constraint: self.constraint.with_entity_replaced(from, to),
            ..self
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sketch {
    plane: Plane,
    entities: BTreeMap<EntityId, Entity>,
    constraints: BTreeMap<ConstraintId, Constraint>,
    inactive: BTreeSet<ConstraintId>,
    labels: BTreeMap<ConstraintId, Vector2>,
    construction: BTreeSet<EntityId>,
    projected: BTreeSet<EntityId>,
    split_from: BTreeMap<EntityId, EntityId>,
    texts: BTreeMap<EntityId, Text>,
    text_sizes: BTreeMap<EntityId, TextSize>,
    gears: BTreeMap<EntityId, Gear>,
    gear_values: BTreeMap<EntityId, GearValues>,
    uses: BTreeMap<EntityId, usize>,
    next_id: u64,
}

impl Sketch {
    pub fn new(plane: Plane) -> Self {
        Self {
            plane,
            entities: BTreeMap::new(),
            constraints: BTreeMap::new(),
            inactive: BTreeSet::new(),
            labels: BTreeMap::new(),
            construction: BTreeSet::new(),
            projected: BTreeSet::new(),
            split_from: BTreeMap::new(),
            texts: BTreeMap::new(),
            text_sizes: BTreeMap::new(),
            gears: BTreeMap::new(),
            gear_values: BTreeMap::new(),
            uses: BTreeMap::new(),
            next_id: 0,
        }
    }

    pub fn with_point(plane: Plane, position: Point2) -> Self {
        let mut sketch = Self::new(plane);

        sketch.put_point(position);
        sketch
    }

    pub fn heap_size(&self) -> usize {
        let Self {
            plane: _,
            entities,
            constraints,
            inactive,
            labels,
            construction,
            projected,
            split_from,
            texts,
            text_sizes,
            gears,
            gear_values,
            uses,
            next_id: _,
        } = self;

        entities.len() * (size_of::<EntityId>() + size_of::<Entity>())
            + entities.values().map(Entity::heap_size).sum::<usize>()
            + constraints.len() * (size_of::<ConstraintId>() + size_of::<Constraint>())
            + constraints
                .values()
                .map(Constraint::heap_size)
                .sum::<usize>()
            + inactive.len() * size_of::<ConstraintId>()
            + labels.len() * (size_of::<ConstraintId>() + size_of::<Vector2>())
            + construction.len() * size_of::<EntityId>()
            + projected.len() * size_of::<EntityId>()
            + split_from.len() * 2 * size_of::<EntityId>()
            + texts.len() * (size_of::<EntityId>() + size_of::<Text>())
            + texts.values().map(Text::heap_size).sum::<usize>()
            + text_sizes.len() * (size_of::<EntityId>() + size_of::<TextSize>())
            + gears.len() * (size_of::<EntityId>() + size_of::<Gear>())
            + gears.values().map(Gear::heap_size).sum::<usize>()
            + gear_values.len() * (size_of::<EntityId>() + size_of::<GearValues>())
            + uses.len() * (size_of::<EntityId>() + size_of::<usize>())
    }

    pub fn plane(&self) -> Plane {
        self.plane
    }

    pub fn set_plane(&mut self, plane: Plane) {
        self.plane = plane;
    }

    pub fn entities(&self) -> impl ExactSizeIterator<Item = (EntityId, &Entity)> {
        self.entities.iter().map(|(id, entity)| (*id, entity))
    }

    pub fn entity(&self, id: EntityId) -> Option<&Entity> {
        self.entities.get(&id)
    }

    pub fn contains(&self, id: EntityId) -> bool {
        id.is_reference() || self.entities.contains_key(&id)
    }

    pub fn entity_label(&self, id: EntityId) -> String {
        if let Some(reference) = id.reference() {
            return reference.label().to_owned();
        }
        match self.entities.get(&id) {
            Some(entity) => format!("{} {id}", entity.kind_name()),
            None if self.texts.contains_key(&id) => format!("Text {id}"),
            None if self.gears.contains_key(&id) => self.gear_label(id),
            None if is_body_edge_curve(id.raw()) => "Body edge".to_owned(),
            None => match (
                self.text_of_letter_curve(id.raw()),
                self.gear_of_curve(id.raw()),
            ) {
                (Some(text), _) => format!("Text {text}"),
                (None, Some(gear)) => self.gear_label(gear),
                (None, None) => format!("Missing entity {id}"),
            },
        }
    }

    fn gear_label(&self, id: EntityId) -> String {
        let kind = match self.gears.get(&id) {
            Some(gear) if gear.is_sprocket() => "Sprocket",
            _ => "Gear",
        };
        format!("{kind} {id}")
    }

    pub fn point(&self, id: EntityId) -> Option<Point2> {
        if id == EntityId::ORIGIN {
            return Some(Point2::ZERO);
        }
        match self.entities.get(&id)? {
            Entity::Point(position) => Some(*position),
            _ => None,
        }
    }

    pub fn line_endpoints(&self, id: EntityId) -> Option<(Point2, Point2)> {
        match self.entities.get(&id)? {
            Entity::Line { start, end } => Some((self.point(*start)?, self.point(*end)?)),
            _ => None,
        }
    }

    pub fn line_direction(&self, id: EntityId) -> Option<Vector2> {
        match id.reference() {
            Some(Reference::HorizontalAxis) => Some(Vector2::X),
            Some(Reference::VerticalAxis) => Some(Vector2::Y),
            Some(Reference::Origin) => None,
            None => self.line_endpoints(id).map(|(start, end)| end - start),
        }
    }

    pub fn circle(&self, id: EntityId) -> Option<(Point2, f64)> {
        match *self.entities.get(&id)? {
            Entity::Circle { center, radius } => Some((self.point(center)?, radius)),

            Entity::Arc { center, start, .. } => {
                let center = self.point(center)?;
                Some((center, self.point(start)?.distance(center)))
            }

            _ => None,
        }
    }

    pub fn arc(&self, id: EntityId) -> Option<ArcGeometry> {
        match *self.entities.get(&id)? {
            Entity::Arc { center, start, end } => Some(ArcGeometry::from_points(
                self.point(center)?,
                self.point(start)?,
                self.point(end)?,
            )),
            _ => None,
        }
    }

    pub fn ellipse(&self, id: EntityId) -> Option<EllipseGeometry> {
        match *self.entities.get(&id)? {
            Entity::Ellipse {
                center,
                major,
                minor_radius,
            } => Some(EllipseGeometry::full(
                self.point(center)?,
                self.point(major)?,
                minor_radius,
            )),
            Entity::EllipticalArc {
                center,
                major,
                minor_radius,
                start,
                end,
            } => Some(EllipseGeometry::from_points(
                self.point(center)?,
                self.point(major)?,
                minor_radius,
                self.point(start)?,
                self.point(end)?,
            )),
            _ => None,
        }
    }

    pub fn spline(&self, id: EntityId) -> Option<BSpline> {
        let Entity::Spline { points, kind } = self.entities.get(&id)? else {
            return None;
        };
        let positions = points
            .iter()
            .map(|point| self.point(*point))
            .collect::<Option<Vec<_>>>()?;

        if let SplineKind::Fit { closed, spacing } = *kind {
            let handles = self.spline_handles(id);

            if !handles.is_empty()
                && let Some(curve) = self.handled_curve(&positions, (closed, spacing), &handles)
            {
                return Some(curve);
            }
        }
        spline_through(&positions, kind)
    }

    pub fn spline_control_points(&self, id: EntityId) -> Option<Vec<Point2>> {
        let Entity::Spline { points, kind } = self.entities.get(&id)? else {
            return None;
        };
        let positions = points
            .iter()
            .map(|point| self.point(*point))
            .collect::<Option<Vec<_>>>()?;
        match kind {
            SplineKind::Control { closed: false }
            | SplineKind::Conic { .. }
            | SplineKind::Piece { .. }
            | SplineKind::Graded { closed: false, .. }
            | SplineKind::Knotted { closed: false, .. } => Some(positions),

            SplineKind::Control { closed: true }
            | SplineKind::Knotted { closed: true, .. }
            | SplineKind::Graded { closed: true, .. } => {
                Some(positions.iter().chain(positions.first()).copied().collect())
            }

            SplineKind::Fit { .. } => self
                .spline(id)
                .map(|spline| spline.control_points().to_vec()),
        }
    }

    pub fn polyline(&self, id: EntityId, max_segment_angle: f64) -> Option<Vec<Point2>> {
        match self.entities.get(&id)? {
            Entity::Point(_) => None,
            Entity::Line { .. } => self.line_endpoints(id).map(|(start, end)| vec![start, end]),
            Entity::Circle { .. } => self.circle(id).map(|(center, radius)| {
                ArcGeometry::full_circle(center, radius).polyline(max_segment_angle)
            }),
            Entity::Arc { .. } => self.arc(id).map(|arc| arc.polyline(max_segment_angle)),
            Entity::Spline { .. } => self
                .spline(id)
                .map(|spline| spline.polyline(max_segment_angle)),
            Entity::Ellipse { .. } | Entity::EllipticalArc { .. } => self
                .ellipse(id)
                .map(|ellipse| ellipse.polyline(max_segment_angle)),
        }
    }

    pub fn faceted(&self, id: EntityId, faceting: Faceting) -> Option<Vec<Point2>> {
        match self.entities.get(&id)? {
            Entity::Point(_) => None,
            Entity::Line { .. } => self.line_endpoints(id).map(|(start, end)| vec![start, end]),
            Entity::Circle { .. } => self
                .circle(id)
                .map(|(center, radius)| ArcGeometry::full_circle(center, radius).faceted(faceting)),
            Entity::Arc { .. } => self.arc(id).map(|arc| arc.faceted(faceting)),
            Entity::Spline { .. } => self.spline(id).map(|spline| spline.faceted(faceting)),

            Entity::Ellipse { .. } | Entity::EllipticalArc { .. } => {
                self.ellipse(id).map(|ellipse| ellipse.faceted(faceting))
            }
        }
    }

    pub fn facet_segments(&self, id: EntityId, faceting: Faceting) -> Option<usize> {
        match self.entities.get(&id)? {
            Entity::Point(_) => None,
            Entity::Line { .. } => Some(1),
            Entity::Circle { .. } => self
                .circle(id)
                .map(|(_, radius)| faceting.arc_segments(radius, TAU)),
            Entity::Arc { .. } => self
                .arc(id)
                .map(|arc| faceting.arc_segments(arc.radius, arc.sweep)),
            Entity::Spline { .. } => self
                .spline(id)
                .map(|spline| faceting.spline_segments(&spline)),

            Entity::Ellipse { .. } | Entity::EllipticalArc { .. } => {
                self.ellipse(id).map(|ellipse| ellipse.segments(faceting))
            }
        }
    }

    pub fn constraints(&self) -> impl ExactSizeIterator<Item = (ConstraintId, &Constraint)> {
        self.constraints
            .iter()
            .map(|(id, constraint)| (*id, constraint))
    }

    pub fn constraint(&self, id: ConstraintId) -> Option<&Constraint> {
        self.constraints.get(&id)
    }

    pub fn describe_constraint(&self, id: ConstraintId) -> String {
        match self.constraints.get(&id) {
            Some(constraint) if self.is_active(id) => self.describe(constraint),
            Some(constraint) => format!("{} (disabled)", self.describe(constraint)),
            None => format!("Missing constraint {id}"),
        }
    }

    pub fn describe(&self, constraint: &Constraint) -> String {
        let label = |entity: EntityId| self.entity_label(entity);
        let kind = constraint.kind_name();
        match *constraint {
            Constraint::Horizontal(entity)
            | Constraint::Vertical(entity)
            | Constraint::Fix { point: entity, .. } => {
                format!("{kind} {}", label(entity))
            }

            Constraint::HorizontalPoints(point, ref through)
            | Constraint::VerticalPoints(point, ref through) => {
                format!(
                    "{kind} {} and {}",
                    label(point),
                    self.describe_target(through)
                )
            }

            Constraint::OnDirection {
                point,
                through: PointTarget::Middle(middle),
                line,
                square: true,
            } if middle == line => {
                format!(
                    "Perpendicular bisector of {} at {}",
                    label(line),
                    label(point)
                )
            }

            Constraint::OnDirection {
                point,
                ref through,
                line,
                square,
            } => format!(
                "{} {} through {} at {}",
                if square {
                    "Perpendicular to"
                } else {
                    "Parallel to"
                },
                label(line),
                self.describe_target(through),
                label(point)
            ),
            Constraint::Centroid { point, ref corners } => format!(
                "{kind} of {} at {}",
                listed(corners.iter().map(|corner| label(*corner)).collect()),
                label(point)
            ),
            Constraint::Coincident(a, b)
            | Constraint::Parallel(a, b)
            | Constraint::Perpendicular(a, b)
            | Constraint::Tangent(a, b)
            | Constraint::Curvature(a, b)
            | Constraint::SplineHandle { spline: a, line: b }
            | Constraint::Equal(a, b)
            | Constraint::Concentric(a, b)
            | Constraint::Collinear(a, b) => format!("{kind} {} and {}", label(a), label(b)),

            Constraint::Midpoint { point, curve }
            | Constraint::OnMinorAxis {
                point,
                ellipse: curve,
            } => {
                format!("{kind} of {} at {}", label(curve), label(point))
            }

            Constraint::AxisDiameter { point, axis, .. } => {
                format!("{kind} {} at {}", label(axis), label(point))
            }

            Constraint::Symmetric {
                first,
                second,
                about,
            } => format!(
                "{kind} {} and {} about {}",
                label(first),
                label(second),
                label(about)
            ),

            Constraint::Distance { from, to, .. }
            | Constraint::HorizontalDistance { from, to, .. }
            | Constraint::VerticalDistance { from, to, .. }
            | Constraint::Angle { from, to, .. } => {
                format!("{kind} between {} and {}", label(from), label(to))
            }

            Constraint::Radius { entity, .. }
            | Constraint::Diameter { entity, .. }
            | Constraint::ArcLength { arc: entity, .. }
            | Constraint::Sweep { arc: entity, .. }
            | Constraint::MajorRadius {
                ellipse: entity, ..
            }
            | Constraint::MinorRadius {
                ellipse: entity, ..
            }
            | Constraint::Rho { conic: entity, .. } => {
                format!("{kind} of {}", label(entity))
            }
        }
    }

    pub fn measured(&self, constraint: &Constraint) -> Option<f64> {
        let value = match *constraint {
            Constraint::Distance { from, to, .. } => self.distance_between(from, to)?,

            Constraint::AxisDiameter { point, axis, .. } => {
                2.0 * self.distance_to_line(self.point(point)?, axis)?
            }

            Constraint::HorizontalDistance { .. } | Constraint::VerticalDistance { .. } => {
                let (from, to, along) = self.axis_offset_ends(constraint)?;
                along.dot(to - from).abs()
            }

            Constraint::Angle {
                from, to, reversed, ..
            } => {
                let (from, to) = (
                    self.angle_direction(from, to)?,
                    self.angle_direction(to, from)?,
                );
                let from = if reversed { -from } else { from };
                from.perp_dot(to).atan2(from.dot(to)).to_degrees()
            }

            Constraint::Radius { entity, .. } => self.circle(entity)?.1,
            Constraint::Diameter { entity, .. } => 2.0 * self.circle(entity)?.1,

            Constraint::ArcLength { arc, .. } => {
                let arc = self.arc(arc)?;
                arc.radius * arc.sweep
            }

            Constraint::Sweep { arc, .. } => self.arc(arc)?.sweep.to_degrees(),
            Constraint::MajorRadius { ellipse, .. } => self.ellipse(ellipse)?.major_radius(),
            Constraint::MinorRadius { ellipse, .. } => self.ellipse(ellipse)?.minor_radius,
            Constraint::Rho { conic, .. } => match self.entity(conic)?.spline_kind()? {
                SplineKind::Conic { rho } => rho,

                SplineKind::Control { .. }
                | SplineKind::Fit { .. }
                | SplineKind::Piece { .. }
                | SplineKind::Graded { .. }
                | SplineKind::Knotted { .. } => {
                    return None;
                }
            },
            Constraint::Coincident(..)
            | Constraint::Horizontal(_)
            | Constraint::Vertical(_)
            | Constraint::HorizontalPoints(..)
            | Constraint::VerticalPoints(..)
            | Constraint::Parallel(..)
            | Constraint::Perpendicular(..)
            | Constraint::Tangent(..)
            | Constraint::Curvature(..)
            | Constraint::SplineHandle { .. }
            | Constraint::Equal(..)
            | Constraint::Midpoint { .. }
            | Constraint::Concentric(..)
            | Constraint::Collinear(..)
            | Constraint::Symmetric { .. }
            | Constraint::OnMinorAxis { .. }
            | Constraint::OnDirection { .. }
            | Constraint::Centroid { .. }
            | Constraint::Fix { .. } => return None,
        };
        value.is_finite().then_some(value)
    }

    fn distance_between(&self, from: EntityId, to: EntityId) -> Option<f64> {
        match (self.role(from)?, self.role(to)?) {
            (Role::Point, Role::Point) => Some(self.point(from)?.distance(self.point(to)?)),
            (Role::Point, Role::Line) => self.distance_to_line(self.point(from)?, to),
            (Role::Line, Role::Point) => self.distance_to_line(self.point(to)?, from),
            (Role::Point, Role::Spline) => self.distance_to_spline(self.point(from)?, to),
            (Role::Spline, Role::Point) => self.distance_to_spline(self.point(to)?, from),

            (Role::Spline, Role::Line | Role::Circular) => {
                let (on_spline, on_other) = self.spline_gap(from, to)?;
                Some(on_spline.distance(on_other))
            }

            (Role::Line | Role::Circular, Role::Spline) => {
                let (on_spline, on_other) = self.spline_gap(to, from)?;
                Some(on_spline.distance(on_other))
            }

            (Role::Elliptic, Role::Elliptic | Role::Spline) | (Role::Spline, Role::Elliptic) => {
                let (on_one, on_other) = curve_pair_gap(self, from, to)?;
                Some(on_one.distance(on_other))
            }

            (Role::Elliptic, Role::Point | Role::Line | Role::Circular) => {
                let (on_ellipse, on_other) = self.ellipse_gap(from, to)?;
                Some(on_ellipse.distance(on_other))
            }

            (Role::Point | Role::Line | Role::Circular, Role::Elliptic) => {
                let (on_ellipse, on_other) = self.ellipse_gap(to, from)?;
                Some(on_ellipse.distance(on_other))
            }

            (Role::Point, Role::Circular) => self.distance_to_circle(self.point(from)?, to),
            (Role::Circular, Role::Point) => self.distance_to_circle(self.point(to)?, from),

            (Role::Line, Role::Line) => {
                let (anchor, other) = if to.is_reference() {
                    (to, from)
                } else {
                    (from, to)
                };
                let (start, end) = self.line_endpoints(other)?;
                self.distance_to_line((start + end) / 2.0, anchor)
            }

            (Role::Line, Role::Circular) => self.line_to_circle(from, to),
            (Role::Circular, Role::Line) => self.line_to_circle(to, from),

            (Role::Circular, Role::Circular) => {
                let ((first, first_radius), (second, second_radius)) =
                    (self.circle(from)?, self.circle(to)?);

                let between = first.distance(second);
                let apart = between - first_radius - second_radius;
                let within = (first_radius - second_radius).abs() - between;
                Some(apart.max(within).max(0.0))
            }

            _ => None,
        }
    }

    fn line_to_circle(&self, line: EntityId, circle: EntityId) -> Option<f64> {
        let (center, radius) = self.circle(circle)?;
        Some((self.distance_to_line(center, line)? - radius).max(0.0))
    }

    fn distance_to_line(&self, point: Point2, line: EntityId) -> Option<f64> {
        let direction = self.line_direction(line)?.try_normalize()?;
        let anchor = match self.line_endpoints(line) {
            Some((start, _)) => start,
            None => Point2::ZERO,
        };
        Some(direction.perp_dot(point - anchor).abs())
    }

    pub fn is_elliptic(&self, id: EntityId) -> bool {
        matches!(
            self.entity(id),
            Some(Entity::Ellipse { .. } | Entity::EllipticalArc { .. })
        )
    }

    fn is_arc(&self, id: EntityId) -> bool {
        matches!(
            self.entity(id),
            Some(Entity::Arc { .. } | Entity::EllipticalArc { .. })
        )
    }

    pub fn angle_direction(&self, entity: EntityId, other: EntityId) -> Option<Vector2> {
        let center = match self.entity(entity) {
            Some(&Entity::Arc { center, .. }) => center,

            Some(Entity::EllipticalArc { .. }) => {
                let joint = arc_joint(self, entity, other)?;
                let shape = self.ellipse(entity)?;

                let tangent = shape.tangent_at(shape.parameter_of(self.point(joint.end)?));

                return Some(if joint.at_start { tangent } else { -tangent });
            }

            Some(Entity::Spline { .. }) => return self.spline_leaving(entity, other),
            _ => return self.line_direction(entity),
        };
        let joint = arc_joint(self, entity, other)?;

        let radius = self.point(joint.end)? - self.point(center)?;
        Some(Vector2::from_angle(joint.turn()).rotate(radius))
    }

    fn spline_leaving(&self, spline: EntityId, line: EntityId) -> Option<Vector2> {
        let (joint, _) = joined_ends(self, spline, line)?;
        let (first, _) = self.entity(spline)?.spline_ends()?;

        let at_start = joint == first;
        let [tangent, _] = self
            .spline(spline)?
            .derivatives(if at_start { 0.0 } else { 1.0 });
        Some(if at_start { tangent } else { -tangent })
    }

    pub fn angle_vertex(&self, entity: EntityId, other: EntityId) -> Option<Point2> {
        [(entity, other), (other, entity)]
            .into_iter()
            .find_map(|(curve, line)| {
                let joint = match self.role(curve)? {
                    Role::Spline if self.role(line) == Some(Role::Line) => {
                        joined_ends(self, curve, line)?.0
                    }

                    _ => arc_joint(self, curve, line)?.end,
                };
                self.point(joint)
            })
    }

    pub fn spline_gap(&self, spline: EntityId, other: EntityId) -> Option<(Point2, Point2)> {
        spline_gap(self, spline, other)
    }

    pub fn ellipse_gap(&self, ellipse: EntityId, other: EntityId) -> Option<(Point2, Point2)> {
        ellipse_gap(self, ellipse, other)
    }

    pub fn closest_on_ellipse(&self, ellipse: EntityId, to: Point2) -> Option<Point2> {
        let drawn = self.ellipse(ellipse)?;
        let whole =
            EllipseGeometry::full(drawn.center, drawn.center + drawn.major, drawn.minor_radius);
        Some(whole.closest_point(to))
    }

    fn distance_to_spline(&self, point: Point2, spline: EntityId) -> Option<f64> {
        Some(point.distance(self.closest_on_curve(spline, point)?))
    }

    fn distance_to_circle(&self, point: Point2, circle: EntityId) -> Option<f64> {
        let (center, radius) = self.circle(circle)?;
        Some((point.distance(center) - radius).abs())
    }

    pub fn parameters(&self) -> BTreeSet<ParameterId> {
        self.constraints
            .values()
            .filter_map(Constraint::dimension)
            .flat_map(Expression::parameters)
            .chain(self.texts.values().flat_map(Text::parameters))
            .chain(self.gears.values().flat_map(Gear::parameters))
            .collect()
    }

    pub fn uses_parameter(&self, parameter: ParameterId) -> bool {
        self.constraints
            .values()
            .filter_map(Constraint::dimension)
            .any(|expression| expression.uses(parameter))
            || self.texts.values().any(|text| text.uses(parameter))
            || self.gears.values().any(|gear| gear.uses(parameter))
    }

    pub fn same_geometry(&self, other: &Self) -> bool {
        self.plane == other.plane
            && self.entities == other.entities
            && self.construction == other.construction
            && self.projected == other.projected
            && self.split_from == other.split_from
            && self.texts == other.texts
            && self.text_sizes == other.text_sizes
            && self.gears == other.gears
            && self.gear_values == other.gear_values
    }

    pub fn texts(&self) -> impl ExactSizeIterator<Item = (EntityId, &Text)> {
        self.texts.iter().map(|(id, text)| (*id, text))
    }

    pub fn text(&self, id: EntityId) -> Option<&Text> {
        self.texts.get(&id)
    }

    pub fn texts_using(&self, point: EntityId) -> Vec<EntityId> {
        self.texts
            .iter()
            .filter(|(_, text)| text.anchor == point)
            .map(|(id, _)| *id)
            .collect()
    }

    pub fn text_size(&self, id: EntityId) -> Option<TextSize> {
        self.text_sizes
            .get(&id)
            .copied()
            .or_else(|| self.texts.get(&id)?.literal_size())
    }

    pub fn gears(&self) -> impl ExactSizeIterator<Item = (EntityId, &Gear)> {
        self.gears.iter().map(|(id, gear)| (*id, gear))
    }

    pub fn gear(&self, id: EntityId) -> Option<&Gear> {
        self.gears.get(&id)
    }

    pub fn gears_using(&self, point: EntityId) -> Vec<EntityId> {
        self.gears
            .iter()
            .filter(|(_, gear)| gear.centre == point)
            .map(|(id, _)| *id)
            .collect()
    }

    pub fn gear_values(&self, id: EntityId) -> Option<GearValues> {
        self.gear_values
            .get(&id)
            .copied()
            .or_else(|| self.literal_gear_values(id))
    }

    fn literal_gear_values(&self, id: EntityId) -> Option<GearValues> {
        let gear = self.gears.get(&id)?;
        match gear.driver() {
            None => gear.literal_values(),

            Some(driver) => {
                let driver = self.gears.get(&driver)?.literal_values()?;
                gear.literal_meshed_values(&driver)
            }
        }
    }

    pub fn partners_of(&self, driver: EntityId) -> Vec<EntityId> {
        self.gears
            .iter()
            .filter(|(_, gear)| gear.driver() == Some(driver))
            .map(|(id, _)| *id)
            .collect()
    }

    pub fn toothed_outline(&self, id: EntityId) -> Option<ToothedOutline> {
        let centre = self.point(self.gears.get(&id)?.centre)?;
        let values = self.gear_values(id)?;
        values
            .shape
            .outline_turned(centre, values.turn.to_radians())
            .ok()
    }

    pub fn gear_outline(&self, id: EntityId) -> Option<GearOutline> {
        match self.toothed_outline(id)? {
            ToothedOutline::Gear(outline) => Some(outline),
            ToothedOutline::Sprocket(_) => None,
        }
    }

    pub fn gear_of_curve(&self, raw: u64) -> Option<EntityId> {
        let bits = gear_curve_gear(raw)?;
        self.gears
            .keys()
            .copied()
            .find(|gear| same_gear_bits(*gear, bits))
    }

    pub fn add_parametric_gear(&mut self, gear: Gear) -> Result<EntityId, SketchError> {
        self.check_gear(None, &gear)?;

        let id = EntityId::from_raw(self.allocate()?);

        self.count_uses(&[gear.centre], true);
        self.gears.insert(id, gear);
        Ok(id)
    }

    pub fn insert_gear(&mut self, id: EntityId, gear: Gear) -> Result<(), SketchError> {
        self.check_new_id(id.raw())?;
        self.check_gear(Some(id), &gear)?;
        self.count_uses(&[gear.centre], true);
        self.gears.insert(id, gear);
        self.reserve_ids_below(id.raw().saturating_add(1));
        Ok(())
    }

    pub fn remove_gear(&mut self, id: EntityId) -> Result<Gear, SketchError> {
        if !self.partners_of(id).is_empty() {
            return Err(SketchError::InUse {
                entity: id,
                label: self.entity_label(id),
            });
        }

        let removed = self
            .gears
            .remove(&id)
            .ok_or(SketchError::NoSuchEntity(id))?;

        self.gear_values.remove(&id);
        self.count_uses(&[removed.centre], false);
        Ok(removed)
    }

    pub fn replace_gear(&mut self, id: EntityId, gear: Gear) -> Result<Gear, SketchError> {
        let current = self.gears.get(&id).ok_or(SketchError::NoSuchEntity(id))?;

        if current.centre != gear.centre
            || current.driver() != gear.driver()
            || current.is_sprocket() != gear.is_sprocket()
        {
            return Err(SketchError::ChangesStructure {
                entity: id,
                label: self.entity_label(id),
            });
        }

        self.check_gear(Some(id), &gear)?;
        self.gear_values.remove(&id);
        self.gears
            .insert(id, gear)
            .ok_or(SketchError::NoSuchEntity(id))
    }

    fn check_gear(&self, id: Option<EntityId>, gear: &Gear) -> Result<(), SketchError> {
        match self.entities.get(&gear.centre) {
            Some(Entity::Point(_)) => {}
            Some(_) => return Err(SketchError::NotAPoint(gear.centre)),
            None => return Err(SketchError::MissingEntity(gear.centre)),
        }

        if let Some(driver) = gear.driver() {
            let held = self
                .gears
                .get(&driver)
                .ok_or(SketchError::MissingEntity(driver))?;

            if Some(driver) == id {
                return Err(SketchError::SameEntity {
                    entity: driver,
                    label: self.entity_label(driver),
                });
            }

            if held.meshing.is_some() || held.is_sprocket() {
                return Err(SketchError::WrongKind {
                    entity: driver,
                    found: self.entity_label(driver),
                    needed: "a spur gear that does not mesh with another",
                });
            }

            if held.centre == gear.centre {
                return Err(SketchError::SameEntity {
                    entity: gear.centre,
                    label: self.entity_label(gear.centre),
                });
            }
        }
        Ok(())
    }

    pub(crate) fn keep_gear_values(&mut self, id: EntityId, values: GearValues) {
        if self.gears.contains_key(&id) {
            self.gear_values.insert(id, values);
        }
    }

    pub(crate) fn set_gear_values(&mut self, values: &BTreeMap<EntityId, GearValues>) {
        self.gear_values = values
            .iter()
            .filter(|(id, _)| self.gears.contains_key(id))
            .map(|(id, values)| (*id, *values))
            .collect();
    }

    pub fn text_of_letter_curve(&self, raw: u64) -> Option<EntityId> {
        let bits = letter_curve_text(raw)?;
        self.texts
            .keys()
            .copied()
            .find(|text| same_text_bits(*text, bits))
    }

    pub fn add_text(&mut self, text: Text) -> Result<EntityId, SketchError> {
        self.check_text(&text)?;

        let id = EntityId::from_raw(self.allocate()?);

        self.count_uses(&[text.anchor], true);
        self.texts.insert(id, text);
        Ok(id)
    }

    pub fn insert_text(&mut self, id: EntityId, text: Text) -> Result<(), SketchError> {
        self.check_new_id(id.raw())?;
        self.check_text(&text)?;
        self.count_uses(&[text.anchor], true);
        self.texts.insert(id, text);
        self.reserve_ids_below(id.raw().saturating_add(1));
        Ok(())
    }

    pub fn remove_text(&mut self, id: EntityId) -> Result<Text, SketchError> {
        let removed = self
            .texts
            .remove(&id)
            .ok_or(SketchError::NoSuchEntity(id))?;

        self.text_sizes.remove(&id);
        self.count_uses(&[removed.anchor], false);
        Ok(removed)
    }

    pub fn replace_text(&mut self, id: EntityId, text: Text) -> Result<Text, SketchError> {
        let current = self.texts.get(&id).ok_or(SketchError::NoSuchEntity(id))?;

        if current.anchor != text.anchor {
            return Err(SketchError::ChangesStructure {
                entity: id,
                label: self.entity_label(id),
            });
        }

        self.check_text(&text)?;
        self.text_sizes.remove(&id);
        self.texts
            .insert(id, text)
            .ok_or(SketchError::NoSuchEntity(id))
    }

    fn check_text(&self, text: &Text) -> Result<(), SketchError> {
        match self.entities.get(&text.anchor) {
            Some(Entity::Point(_)) => {}
            Some(_) => return Err(SketchError::NotAPoint(text.anchor)),
            None => return Err(SketchError::MissingEntity(text.anchor)),
        }
        Text::check_content(&text.content).map_err(SketchError::InvalidText)
    }

    pub(crate) fn keep_text_size(&mut self, id: EntityId, size: TextSize) {
        if self.texts.contains_key(&id) {
            self.text_sizes.insert(id, size);
        }
    }

    pub(crate) fn set_text_sizes(&mut self, sizes: &BTreeMap<EntityId, TextSize>) {
        self.text_sizes = sizes
            .iter()
            .filter(|(id, _)| self.texts.contains_key(id))
            .map(|(id, size)| (*id, *size))
            .collect();
    }

    pub fn same_content(&self, other: &Self) -> bool {
        self.same_geometry(other)
            && self.constraints == other.constraints
            && self.inactive == other.inactive
            && self.labels == other.labels
    }

    pub fn is_active(&self, id: ConstraintId) -> bool {
        !self.inactive.contains(&id)
    }

    pub fn inactive(&self) -> impl ExactSizeIterator<Item = ConstraintId> + '_ {
        self.inactive.iter().copied()
    }

    pub fn active_constraints(&self) -> impl Iterator<Item = (ConstraintId, &Constraint)> {
        self.constraints
            .iter()
            .filter(|(id, _)| !self.inactive.contains(id))
            .map(|(id, constraint)| (*id, constraint))
    }

    pub fn set_active(&mut self, id: ConstraintId, active: bool) -> Result<bool, SketchError> {
        if !self.constraints.contains_key(&id) {
            return Err(SketchError::MissingConstraint(id));
        }

        let was = !self.inactive.contains(&id);

        if active {
            self.inactive.remove(&id);
        } else {
            self.inactive.insert(id);
        }
        Ok(was)
    }

    pub fn label_offset(&self, id: ConstraintId) -> Option<Vector2> {
        self.labels.get(&id).copied()
    }

    pub fn label_offsets(&self) -> impl ExactSizeIterator<Item = (ConstraintId, Vector2)> + '_ {
        self.labels.iter().map(|(id, offset)| (*id, *offset))
    }

    pub fn set_label_offset(
        &mut self,
        id: ConstraintId,
        offset: Option<Vector2>,
    ) -> Result<Option<Vector2>, SketchError> {
        let constraint = self
            .constraints
            .get(&id)
            .ok_or(SketchError::MissingConstraint(id))?;

        if constraint.dimension().is_none() {
            return Err(SketchError::NotADimension(id));
        }
        match offset {
            Some(offset) if !offset.is_finite() => Err(SketchError::NotFinite),
            Some(offset) => Ok(self.labels.insert(id, offset)),
            None => Ok(self.labels.remove(&id)),
        }
    }

    pub fn is_construction(&self, id: EntityId) -> bool {
        self.construction.contains(&id)
    }

    pub fn construction(&self) -> impl ExactSizeIterator<Item = EntityId> + '_ {
        self.construction.iter().copied()
    }

    pub fn set_construction(
        &mut self,
        id: EntityId,
        construction: bool,
    ) -> Result<bool, SketchError> {
        self.check_editable(id)?;

        if matches!(self.entities.get(&id), Some(Entity::Point(_))) {
            return Err(SketchError::PointAsConstruction {
                entity: id,
                label: self.entity_label(id),
            });
        }

        let was = if construction {
            !self.construction.insert(id)
        } else {
            self.construction.remove(&id)
        };
        Ok(was)
    }

    pub fn is_projected(&self, id: EntityId) -> bool {
        self.projected.contains(&id)
    }

    pub fn projected(&self) -> impl ExactSizeIterator<Item = EntityId> + '_ {
        self.projected.iter().copied()
    }

    pub fn is_fixed(&self, id: EntityId) -> bool {
        id.is_reference() || self.projected.contains(&id)
    }

    pub fn set_projected(&mut self, id: EntityId, projected: bool) -> Result<bool, SketchError> {
        self.check_editable(id)?;

        let was = if projected {
            !self.projected.insert(id)
        } else {
            self.projected.remove(&id)
        };
        Ok(was)
    }

    pub fn split_from(&self, id: EntityId) -> Option<EntityId> {
        self.split_from.get(&id).copied()
    }

    pub fn set_split_from(
        &mut self,
        id: EntityId,
        original: Option<EntityId>,
    ) -> Result<Option<EntityId>, SketchError> {
        self.check_editable(id)?;

        if original == Some(id) {
            return Err(SketchError::SplitFromItself {
                entity: id,
                label: self.entity_label(id),
            });
        }
        Ok(match original {
            Some(original) => self.split_from.insert(id, original),
            None => self.split_from.remove(&id),
        })
    }

    pub fn pieces_of(&self, id: EntityId) -> BTreeSet<EntityId> {
        let original = self.split_from(id).unwrap_or(id);
        self.split_from
            .iter()
            .filter(|(_, from)| **from == original)
            .map(|(piece, _)| *piece)
            .chain([original])
            .filter(|piece| self.entities.contains_key(piece))
            .collect()
    }

    pub fn next_id(&self) -> u64 {
        self.next_id
    }

    pub fn reserve_ids_below(&mut self, next_id: u64) {
        self.next_id = self.next_id.max(next_id.min(FIRST_UNSTORABLE_ID));
    }

    pub fn insert_entity(&mut self, id: EntityId, entity: Entity) -> Result<(), SketchError> {
        self.check_new_id(id.raw())?;
        self.check_entity(&entity)?;
        self.count_uses(&entity.points(), true);
        self.entities.insert(id, entity);
        self.reserve_ids_below(id.raw().saturating_add(1));
        Ok(())
    }

    pub fn insert_constraint(
        &mut self,
        id: ConstraintId,
        constraint: Constraint,
    ) -> Result<(), SketchError> {
        self.check_new_id(id.raw())?;
        self.check_constraint_against(&constraint, Unmoving::ReferenceGeometry)?;
        self.count_uses(&constraint.entities(), true);
        self.constraints.insert(id, constraint);
        self.reserve_ids_below(id.raw().saturating_add(1));
        Ok(())
    }

    pub fn try_add_point(&mut self, position: Point2) -> Result<EntityId, SketchError> {
        self.check_room(1)?;
        Ok(self.put_point(position))
    }

    pub fn try_add_line(&mut self, start: Point2, end: Point2) -> Result<EntityId, SketchError> {
        self.check_room(3)?;
        Ok(self.put_line(start, end))
    }

    pub fn try_add_circle(&mut self, center: Point2, radius: f64) -> Result<EntityId, SketchError> {
        self.check_room(2)?;
        Ok(self.put_circle(center, radius))
    }

    pub fn try_add_arc(
        &mut self,
        center: Point2,
        start: Point2,
        end: Point2,
    ) -> Result<EntityId, SketchError> {
        self.check_room(4)?;
        Ok(self.put_arc(center, start, end))
    }

    pub fn try_add_ellipse(
        &mut self,
        center: Point2,
        major_end: Point2,
        minor_radius: f64,
    ) -> Result<EntityId, SketchError> {
        self.check_room(3)?;
        Ok(self.put_ellipse(center, major_end, minor_radius))
    }

    pub fn try_add_elliptical_arc(
        &mut self,
        center: Point2,
        major_end: Point2,
        minor_radius: f64,
        start: Point2,
        end: Point2,
    ) -> Result<EntityId, SketchError> {
        self.check_room(5)?;
        Ok(self.put_elliptical_arc(center, major_end, minor_radius, start, end))
    }

    pub fn try_add_spline(&mut self, control_points: &[Point2]) -> Result<EntityId, SketchError> {
        self.try_add_spline_of(control_points, SplineKind::OPEN)
    }

    pub fn try_add_spline_of(
        &mut self,
        points: &[Point2],
        kind: SplineKind,
    ) -> Result<EntityId, SketchError> {
        self.check_room(points.len().saturating_add(1))?;
        Ok(self.put_spline(points, kind))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn add_point(&mut self, position: Point2) -> EntityId {
        self.put_point(position)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn add_line(&mut self, start: Point2, end: Point2) -> EntityId {
        self.put_line(start, end)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn add_circle(&mut self, center: Point2, radius: f64) -> EntityId {
        self.put_circle(center, radius)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn add_arc(&mut self, center: Point2, start: Point2, end: Point2) -> EntityId {
        self.put_arc(center, start, end)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn add_ellipse(
        &mut self,
        center: Point2,
        major_end: Point2,
        minor_radius: f64,
    ) -> EntityId {
        self.put_ellipse(center, major_end, minor_radius)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn add_elliptical_arc(
        &mut self,
        center: Point2,
        major_end: Point2,
        minor_radius: f64,
        start: Point2,
        end: Point2,
    ) -> EntityId {
        self.put_elliptical_arc(center, major_end, minor_radius, start, end)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn add_spline(&mut self, control_points: &[Point2]) -> EntityId {
        self.put_spline(control_points, SplineKind::OPEN)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn add_spline_of(&mut self, points: &[Point2], kind: SplineKind) -> EntityId {
        self.put_spline(points, kind)
    }

    fn put_point(&mut self, position: Point2) -> EntityId {
        self.put(Entity::Point(position))
    }

    fn put_line(&mut self, start: Point2, end: Point2) -> EntityId {
        let start = self.put_point(start);
        let end = self.put_point(end);
        self.put(Entity::Line { start, end })
    }

    fn put_circle(&mut self, center: Point2, radius: f64) -> EntityId {
        let center = self.put_point(center);
        self.put(Entity::Circle { center, radius })
    }

    fn put_arc(&mut self, center: Point2, start: Point2, end: Point2) -> EntityId {
        let center = self.put_point(center);
        let start = self.put_point(start);
        let end = self.put_point(end);
        self.put(Entity::Arc { center, start, end })
    }

    fn put_ellipse(&mut self, center: Point2, major_end: Point2, minor_radius: f64) -> EntityId {
        let center = self.put_point(center);
        let major = self.put_point(major_end);
        self.put(Entity::Ellipse {
            center,
            major,
            minor_radius,
        })
    }

    fn put_elliptical_arc(
        &mut self,
        center: Point2,
        major_end: Point2,
        minor_radius: f64,
        start: Point2,
        end: Point2,
    ) -> EntityId {
        let center = self.put_point(center);
        let major = self.put_point(major_end);
        let start = self.put_point(start);
        let end = self.put_point(end);
        self.put(Entity::EllipticalArc {
            center,
            major,
            minor_radius,
            start,
            end,
        })
    }

    fn put_spline(&mut self, points: &[Point2], kind: SplineKind) -> EntityId {
        let points = points.iter().map(|point| self.put_point(*point)).collect();
        self.put(Entity::Spline { points, kind })
    }

    pub fn add_constraint(&mut self, constraint: Constraint) -> Result<ConstraintId, SketchError> {
        self.check_constraint(&constraint)?;
        self.check_literal_dimension(&constraint)?;

        let id = ConstraintId::from_raw(self.allocate()?);

        self.count_uses(&constraint.entities(), true);
        self.constraints.insert(id, constraint);
        Ok(id)
    }

    fn check_literal_dimension(&self, constraint: &Constraint) -> Result<(), SketchError> {
        let (Some(expression), Some(kind)) = (constraint.dimension(), constraint.dimension_kind())
        else {
            return Ok(());
        };

        if !expression.parameters().is_empty() {
            return Ok(());
        }

        let no_parameters = |_| Err(EvalError::ParameterMissing);
        let Ok(value) = expression.evaluate_as(kind, &no_parameters) else {
            return Ok(());
        };
        constraint
            .check_dimension_value(value)
            .map_err(|reason| SketchError::DimensionValue { reason })
    }

    pub fn check_constraint(&self, constraint: &Constraint) -> Result<(), SketchError> {
        self.check_constraint_against(constraint, Unmoving::FixedGeometry)
    }

    fn check_constraint_against(
        &self,
        constraint: &Constraint,
        unmoving: Unmoving,
    ) -> Result<(), SketchError> {
        let entities = constraint.entities();

        if let Some(missing) = entities.iter().find(|entity| !self.contains(**entity)) {
            return Err(SketchError::MissingEntity(*missing));
        }

        let mut seen = BTreeSet::new();

        if let Some(repeated) = entities.iter().find(|entity| !seen.insert(**entity)) {
            return Err(SketchError::SameEntity {
                entity: *repeated,
                label: self.entity_label(*repeated),
            });
        }
        match *constraint {
            Constraint::Coincident(a, b) => {
                let spline = match (self.role(a), self.role(b)) {
                    (Some(Role::Point), Some(Role::Spline)) => Some((a, b)),
                    (Some(Role::Spline), Some(Role::Point)) => Some((b, a)),
                    _ => None,
                };
                let ellipse = match (self.role(a), self.role(b)) {
                    (Some(Role::Point), Some(Role::Elliptic)) => Some((a, b)),
                    (Some(Role::Elliptic), Some(Role::Point)) => Some((b, a)),
                    _ => None,
                };
                match (spline, ellipse) {
                    (Some((point, curve)), _) => self.check_not_own_point(point, curve),

                    (None, Some((point, curve))) => {
                        self.check_not_only_reference(&entities, unmoving)?;
                        self.check_not_own_point(point, curve)
                    }

                    (None, None) => self.check_point_on_curve(constraint, a, b, unmoving),
                }
            }

            Constraint::Horizontal(line) | Constraint::Vertical(line) => {
                self.expect(line, &[Role::Line, Role::Elliptic], "a line or an ellipse")?;
                self.check_not_only_reference(&entities, unmoving)
            }

            Constraint::HorizontalPoints(point, ref through)
            | Constraint::VerticalPoints(point, ref through) => {
                self.expect(point, &[Role::Point], "a point")?;
                self.check_target(through, point)?;
                self.check_not_only_reference(&entities, unmoving)
            }

            Constraint::OnDirection {
                point,
                ref through,
                line,
                ..
            } => {
                self.expect(point, &[Role::Point], "a point")?;
                self.check_target(through, point)?;
                self.expect(line, &[Role::Line], "a line")?;
                self.check_not_own_point(point, line)?;
                self.check_not_only_reference(&entities, unmoving)
            }

            Constraint::Centroid { point, ref corners } => {
                self.expect(point, &[Role::Point], "a point")?;
                self.check_target(&PointTarget::Centroid(corners.clone()), point)?;
                self.check_not_only_reference(&entities, unmoving)
            }

            Constraint::HorizontalDistance { from: a, to: b, .. }
            | Constraint::VerticalDistance { from: a, to: b, .. } => {
                self.check_axis_offset(constraint, a, b)?;
                self.check_not_only_reference(&entities, unmoving)
            }

            Constraint::Perpendicular(a, b)
                if matches!(
                    (self.role(a), self.role(b)),
                    (Some(Role::Line), Some(Role::Circular))
                        | (Some(Role::Circular), Some(Role::Line))
                ) =>
            {
                self.check_not_only_reference(&entities, unmoving)
            }

            Constraint::Angle { from: a, to: b, .. } if self.is_arc(a) || self.is_arc(b) => {
                let (arc, line) = if self.is_arc(a) { (a, b) } else { (b, a) };

                self.expect(line, &[Role::Line], "a line")?;

                if arc_joint(self, arc, line).is_none() {
                    return Err(not_joined(self, constraint, a, b));
                }
                self.check_not_only_reference(&entities, unmoving)
            }

            Constraint::Angle { from: a, to: b, .. }
                if self.role(a) == Some(Role::Spline) || self.role(b) == Some(Role::Spline) =>
            {
                let (spline, line) = if self.role(a) == Some(Role::Spline) {
                    (a, b)
                } else {
                    (b, a)
                };

                self.expect(line, &[Role::Line], "a line")?;

                if joined_ends(self, spline, line).is_none() {
                    return Err(not_joined(self, constraint, a, b));
                }
                self.check_not_only_reference(&entities, unmoving)
            }

            Constraint::Parallel(a, b)
            | Constraint::Perpendicular(a, b)
            | Constraint::Collinear(a, b)
            | Constraint::Angle { from: a, to: b, .. } => {
                self.expect(a, &[Role::Line], "a line")?;
                self.expect(b, &[Role::Line], "a line")?;
                self.check_not_only_reference(&entities, unmoving)
            }

            Constraint::Tangent(a, b) => {
                let needed = "a line, a circle, an arc, a spline or an ellipse";
                let kinds = [Role::Line, Role::Circular, Role::Spline, Role::Elliptic];

                let first = self.expect(a, &kinds, needed)?;
                let second = self.expect(b, &kinds, needed)?;
                match (first, second) {
                    (Role::Line, Role::Line) => Err(self.not_applicable(constraint, a, b)),

                    (Role::Elliptic, _) | (_, Role::Elliptic) => {
                        self.check_not_only_reference(&entities, unmoving)
                    }

                    _ => Ok(()),
                }
            }

            Constraint::SplineHandle { spline, line } => {
                self.check_spline_handle(
                    constraint,
                    spline,
                    line,
                    unmoving == Unmoving::FixedGeometry,
                )?;
                self.check_not_only_reference(&entities, unmoving)
            }

            Constraint::Curvature(a, b) => {
                let needed = "a line, a circle, an arc or a spline";
                let kinds = [Role::Line, Role::Circular, Role::Spline];

                let first = self.expect(a, &kinds, needed)?;
                let second = self.expect(b, &kinds, needed)?;

                if first != Role::Spline && second != Role::Spline {
                    return Err(self.not_applicable(constraint, a, b));
                }

                for (entity, role) in [(a, first), (b, second)] {
                    let straight = matches!(
                        self.entity(entity),
                        Some(Entity::Spline { points, kind })
                            if points.len() < 3 || kind.degree_of(points.len()) == Some(1)
                    );

                    if role == Role::Spline && straight {
                        return Err(straight_spline(self, entity));
                    }
                }

                if !joined_at_end(self, a, b) {
                    return Err(not_joined(self, constraint, a, b));
                }
                self.check_not_only_reference(&entities, unmoving)
            }

            Constraint::Equal(a, b) => {
                let needed = "a line, a circle, an arc, a spline or an ellipse";
                let kinds = [Role::Line, Role::Circular, Role::Spline, Role::Elliptic];

                let first = self.expect(a, &kinds, needed)?;
                let second = self.expect(b, &kinds, needed)?;

                let lengths = matches!(
                    (first, second),
                    (Role::Line | Role::Spline, Role::Line | Role::Spline)
                );
                let fits = first == second || lengths;

                if !fits || a.is_reference() || b.is_reference() {
                    return Err(self.not_applicable(constraint, a, b));
                }
                Ok(())
            }

            Constraint::Midpoint { point, curve } => {
                let needed = "a line, an arc or an elliptical arc";

                self.expect(point, &[Role::Point], "a point")?;
                self.expect(curve, &[Role::Line, Role::Circular, Role::Elliptic], needed)?;

                if let Some(Entity::Circle { .. } | Entity::Ellipse { .. }) = self.entity(curve) {
                    return Err(SketchError::WrongKind {
                        entity: curve,
                        found: self.entity_label(curve),
                        needed,
                    });
                }

                if curve.is_reference() {
                    return Err(self.not_applicable(constraint, point, curve));
                }
                self.check_not_own_point(point, curve)
            }

            Constraint::Concentric(a, b) => self.check_concentric(constraint, a, b),

            Constraint::OnMinorAxis { point, ellipse } => {
                self.expect(point, &[Role::Point], "a point")?;
                self.expect(
                    ellipse,
                    &[Role::Elliptic],
                    "an ellipse or an elliptical arc",
                )?;
                self.check_not_only_reference(&entities, unmoving)?;
                self.check_not_own_point(point, ellipse)
            }

            Constraint::Symmetric {
                first,
                second,
                about,
            } => {
                self.expect(first, &[Role::Point], "a point")?;
                self.expect(second, &[Role::Point], "a point")?;
                self.expect(about, &[Role::Point, Role::Line], "a point or a line")?;
                self.check_not_only_reference(&entities, unmoving)?;
                self.check_not_own_point(first, about)?;
                self.check_not_own_point(second, about)
            }

            Constraint::Fix { point, at } => {
                self.expect(point, &[Role::Point], "a point")?;
                self.check_not_only_reference(&entities, unmoving)?;
                if at.is_finite() {
                    Ok(())
                } else {
                    Err(SketchError::NotFinite)
                }
            }

            Constraint::Distance { from, to, .. } => match (self.role(from), self.role(to)) {
                (Some(Role::Line | Role::Circular), Some(Role::Line | Role::Circular)) => {
                    self.check_not_only_reference(&entities, unmoving)
                }

                (Some(Role::Point), Some(Role::Spline)) => {
                    self.check_not_only_reference(&entities, unmoving)?;
                    self.check_not_own_point(from, to)
                }

                (Some(Role::Spline), Some(Role::Point)) => {
                    self.check_not_only_reference(&entities, unmoving)?;
                    self.check_not_own_point(to, from)
                }

                (Some(Role::Spline), Some(Role::Line | Role::Circular))
                | (Some(Role::Line | Role::Circular), Some(Role::Spline))
                | (
                    Some(Role::Elliptic),
                    Some(Role::Line | Role::Circular | Role::Elliptic | Role::Spline),
                )
                | (Some(Role::Line | Role::Circular | Role::Spline), Some(Role::Elliptic)) => {
                    self.check_not_only_reference(&entities, unmoving)
                }

                (Some(Role::Point), Some(Role::Elliptic)) => {
                    self.check_not_only_reference(&entities, unmoving)?;
                    self.check_not_own_point(from, to)
                }

                (Some(Role::Elliptic), Some(Role::Point)) => {
                    self.check_not_only_reference(&entities, unmoving)?;
                    self.check_not_own_point(to, from)
                }

                _ => self.check_point_on_curve(constraint, from, to, unmoving),
            },

            Constraint::AxisDiameter { point, axis, .. } => {
                self.expect(point, &[Role::Point], "a point")?;
                self.expect(axis, &[Role::Line], "a line")?;
                self.check_not_only_reference(&entities, unmoving)?;
                self.check_not_own_point(point, axis)
            }

            Constraint::Radius { entity, .. } | Constraint::Diameter { entity, .. } => self
                .expect(entity, &[Role::Circular], "a circle or an arc")
                .map(|_| ()),

            Constraint::MajorRadius { ellipse, .. } | Constraint::MinorRadius { ellipse, .. } => {
                self.expect(
                    ellipse,
                    &[Role::Elliptic],
                    "an ellipse or an elliptical arc",
                )
                .map(|_| ())
            }

            Constraint::ArcLength { arc, .. } | Constraint::Sweep { arc, .. } => {
                match self.entity(arc) {
                    Some(Entity::Arc { .. }) => Ok(()),
                    _ => Err(SketchError::WrongKind {
                        entity: arc,
                        found: self.entity_label(arc),
                        needed: "an arc",
                    }),
                }
            }

            Constraint::Rho { conic, .. } => match self.entity(conic) {
                Some(Entity::Spline {
                    kind: SplineKind::Conic { .. },
                    ..
                }) => self.check_not_only_reference(&entities, unmoving),
                _ => Err(SketchError::WrongKind {
                    entity: conic,
                    found: self.entity_label(conic),
                    needed: "a conic",
                }),
            },
        }
    }

    pub fn set_dimension(
        &mut self,
        id: ConstraintId,
        value: Expression,
    ) -> Result<Expression, SketchError> {
        let dimension = self
            .constraints
            .get_mut(&id)
            .ok_or(SketchError::MissingConstraint(id))?
            .dimension_mut()
            .ok_or(SketchError::NotADimension(id))?;
        Ok(std::mem::replace(dimension, value))
    }

    pub fn free_points(&self) -> Vec<EntityId> {
        let referenced: BTreeSet<EntityId> = self
            .entities
            .values()
            .flat_map(Entity::points)
            .chain(self.texts.values().map(|text| text.anchor))
            .chain(self.gears.values().map(|gear| gear.centre))
            .collect();
        self.entities
            .iter()
            .filter(|(id, entity)| {
                matches!(entity, Entity::Point(_))
                    && !referenced.contains(id)
                    && !self.construction.contains(id)
            })
            .map(|(id, _)| *id)
            .collect()
    }

    pub fn layout_points(&self) -> Vec<EntityId> {
        let rays = self.layout_rays();
        let mut users: BTreeMap<EntityId, Vec<EntityId>> = BTreeMap::new();

        for (curve, entity) in &self.entities {
            for point in entity.points() {
                users.entry(point).or_default().push(*curve);
            }
        }

        let ends_a_ray = |point: EntityId, curve: &EntityId| {
            rays.contains(curve)
                && matches!(self.entities.get(curve), Some(Entity::Line { end, .. }) if *end == point)
        };
        let anchors: BTreeSet<EntityId> = self
            .texts
            .values()
            .map(|text| text.anchor)
            .chain(self.gears.values().map(|gear| gear.centre))
            .collect();
        self.entities
            .iter()
            .filter(|(id, entity)| {
                matches!(entity, Entity::Point(_))
                    && !self.construction.contains(id)
                    && !anchors.contains(id)
                    && users
                        .get(id)
                        .is_none_or(|curves| curves.iter().all(|curve| ends_a_ray(**id, curve)))
            })
            .map(|(id, _)| *id)
            .collect()
    }

    fn layout_rays(&self) -> BTreeSet<EntityId> {
        let hub_of = |line: EntityId| match self.entities.get(&line) {
            Some(Entity::Line { start, end })
                if start != end
                    && self.construction.contains(&line)
                    && !self.projected.contains(&line) =>
            {
                Some(*start)
            }

            _ => None,
        };
        self.active_constraints()
            .filter_map(|(_, constraint)| match constraint {
                Constraint::Equal(first, second)
                | Constraint::Angle {
                    from: first,
                    to: second,
                    ..
                } => Some((*first, *second)),
                _ => None,
            })
            .filter(|(first, second)| {
                first != second && hub_of(*first).is_some_and(|hub| hub_of(*second) == Some(hub))
            })
            .flat_map(|(first, second)| [first, second])
            .collect()
    }

    pub fn entities_using(&self, id: EntityId) -> Vec<EntityId> {
        tally::add(self.entities.len());
        self.entities
            .iter()
            .filter(|(_, entity)| entity.references(id))
            .map(|(user, _)| *user)
            .collect()
    }

    pub fn constraints_using(&self, id: EntityId) -> Vec<ConstraintId> {
        tally::add(self.constraints.len());
        self.constraints
            .iter()
            .filter(|(_, constraint)| constraint.references(id))
            .map(|(user, _)| *user)
            .collect()
    }

    pub(crate) fn points_on_entities(&self, excluded: Option<EntityId>) -> AHashSet<EntityId> {
        tally::add(self.entities.len());
        self.entities
            .iter()
            .filter(|(id, _)| Some(**id) != excluded)
            .flat_map(|(_, entity)| entity.points())
            .collect()
    }

    pub(crate) fn constrained_entities(&self) -> AHashSet<EntityId> {
        tally::add(self.constraints.len());
        self.constraints
            .values()
            .flat_map(Constraint::entities)
            .collect()
    }

    pub(crate) fn constraints_using_each(
        &self,
        among: &AHashSet<EntityId>,
    ) -> AHashMap<EntityId, Vec<ConstraintId>> {
        let mut using: AHashMap<EntityId, Vec<ConstraintId>> = AHashMap::new();

        tally::add(self.constraints.len());

        for (id, constraint) in &self.constraints {
            for entity in constraint.entities() {
                if among.contains(&entity) {
                    let users = using.entry(entity).or_default();

                    if users.last() != Some(id) {
                        users.push(*id);
                    }
                }
            }
        }
        using
    }

    pub fn active_constraints_using(&self, id: EntityId) -> Vec<ConstraintId> {
        self.active_constraints()
            .filter(|(_, constraint)| constraint.references(id))
            .map(|(user, _)| user)
            .collect()
    }

    pub fn remove_unused_entity(&mut self, id: EntityId) -> Result<Entity, SketchError> {
        self.check_editable(id)?;

        if self.uses.contains_key(&id) {
            return Err(SketchError::InUse {
                entity: id,
                label: self.entity_label(id),
            });
        }

        let removed = self
            .entities
            .remove(&id)
            .ok_or(SketchError::NoSuchEntity(id))?;

        self.construction.remove(&id);
        self.projected.remove(&id);
        self.split_from.remove(&id);
        self.count_uses(&removed.points(), false);
        Ok(removed)
    }

    pub fn replace_entity(&mut self, id: EntityId, entity: Entity) -> Result<Entity, SketchError> {
        self.check_editable(id)?;

        let unchanged_structure = self
            .entities
            .get(&id)
            .is_some_and(|current| current.same_structure(&entity));

        if !unchanged_structure {
            return Err(SketchError::ChangesStructure {
                entity: id,
                label: self.entity_label(id),
            });
        }

        self.check_entity(&entity)?;
        self.entities
            .insert(id, entity)
            .ok_or(SketchError::NoSuchEntity(id))
    }

    pub fn respace_fit_spline(&mut self, id: EntityId) -> Result<bool, SketchError> {
        self.check_editable(id)?;

        let label = self.entity_label(id);
        match self.entities.get_mut(&id) {
            Some(Entity::Spline {
                kind: SplineKind::Fit { spacing, .. },
                ..
            }) => {
                Ok(std::mem::replace(spacing, FitSpacing::Centripetal) != FitSpacing::Centripetal)
            }

            Some(_) => Err(SketchError::WrongKind {
                entity: id,
                found: label,
                needed: "a fit-point spline",
            }),
            None => Err(SketchError::NoSuchEntity(id)),
        }
    }

    pub fn remove_constraint(&mut self, id: ConstraintId) -> Result<Constraint, SketchError> {
        let removed = self
            .constraints
            .remove(&id)
            .ok_or(SketchError::MissingConstraint(id))?;

        self.inactive.remove(&id);
        self.labels.remove(&id);
        self.count_uses(&removed.entities(), false);
        Ok(removed)
    }

    pub(crate) fn copy_constraint(&self, id: ConstraintId) -> Option<DetachedConstraint> {
        Some(DetachedConstraint {
            constraint: self.constraint(id)?.clone(),
            active: self.is_active(id),
            label: self.label_offset(id),
        })
    }

    pub(crate) fn detach_constraint(
        &mut self,
        id: ConstraintId,
    ) -> Result<DetachedConstraint, SketchError> {
        let active = self.is_active(id);
        let label = self.label_offset(id);
        let constraint = self.remove_constraint(id)?;
        Ok(DetachedConstraint {
            constraint,
            active,
            label,
        })
    }

    pub(crate) fn attach_constraint(
        &mut self,
        id: ConstraintId,
        detached: DetachedConstraint,
    ) -> Result<(), SketchError> {
        let DetachedConstraint {
            constraint,
            active,
            label,
        } = detached;

        self.insert_constraint(id, constraint)?;
        self.carry_constraint_state(id, active, label)
    }

    fn carry_constraint_state(
        &mut self,
        id: ConstraintId,
        active: bool,
        label: Option<Vector2>,
    ) -> Result<(), SketchError> {
        if !active {
            self.set_active(id, false)?;
        }

        if label.is_some() {
            self.set_label_offset(id, label)?;
        }
        Ok(())
    }

    fn count_uses(&mut self, used: &[EntityId], add: bool) {
        for id in used {
            if add {
                *self.uses.entry(*id).or_default() += 1;
            } else if let Some(count) = self.uses.get_mut(id) {
                *count = count.saturating_sub(1);

                if *count == 0 {
                    self.uses.remove(id);
                }
            }
        }
    }

    #[cfg(feature = "fuzzing")]
    pub(crate) fn kept_uses(&self) -> &BTreeMap<EntityId, usize> {
        &self.uses
    }

    #[cfg(any(test, feature = "fuzzing"))]
    pub(crate) fn counted_from_scratch(&self) -> BTreeMap<EntityId, usize> {
        let mut fresh = Self::new(self.plane);
        let used: Vec<EntityId> = self
            .entities
            .values()
            .flat_map(Entity::points)
            .chain(self.constraints.values().flat_map(Constraint::entities))
            .chain(self.texts.values().map(|text| text.anchor))
            .chain(self.gears.values().map(|gear| gear.centre))
            .collect();

        fresh.count_uses(&used, true);
        fresh.uses
    }

    pub fn evaluate<F>(&self, value_of: &F) -> Result<DimensionValues, SketchError>
    where
        F: Fn(ParameterId) -> Result<Quantity, EvalError>,
    {
        let mut values = BTreeMap::new();

        for (id, constraint) in self.active_constraints() {
            let (Some(expression), Some(kind)) =
                (constraint.dimension(), constraint.dimension_kind())
            else {
                continue;
            };
            let failed = |reason| SketchError::Dimension {
                constraint: id,
                reason,
            };

            let value = expression
                .evaluate_as(kind, value_of)
                .map_err(|error| failed(DimensionError::Evaluation(error)))?;

            constraint.check_dimension_value(value).map_err(failed)?;
            values.insert(id, value);
        }

        let mut texts = BTreeMap::new();

        for (id, text) in &self.texts {
            let size = text.size(value_of).map_err(|reason| SketchError::Text {
                text: *id,
                label: self.entity_label(*id),
                reason,
            })?;

            texts.insert(*id, size);
        }

        let mut gears = BTreeMap::new();

        for (id, gear) in self.gears.iter().filter(|(_, gear)| gear.meshing.is_none()) {
            let failed = |reason| SketchError::Gear {
                gear: *id,
                label: self.entity_label(*id),
                reason,
            };

            gears.insert(*id, gear.values(value_of).map_err(failed)?);
        }

        for (id, gear) in self.gears.iter().filter(|(_, gear)| gear.meshing.is_some()) {
            let failed = |reason| SketchError::Gear {
                gear: *id,
                label: self.entity_label(*id),
                reason,
            };
            let driver = gear
                .driver()
                .and_then(|driver| gears.get(&driver))
                .ok_or_else(|| failed(GearValueError::DriverUnknown))?;

            let values = gear.meshed_values(driver, value_of).map_err(failed)?;

            gears.insert(*id, values);
        }
        Ok(DimensionValues {
            values,
            texts,
            gears,
        })
    }

    pub(crate) fn role(&self, id: EntityId) -> Option<Role> {
        match id.reference() {
            Some(Reference::Origin) => Some(Role::Point),
            Some(Reference::HorizontalAxis | Reference::VerticalAxis) => Some(Role::Line),
            None => self.entities.get(&id).map(Entity::role),
        }
    }

    pub(crate) fn set_point(&mut self, id: EntityId, position: Point2) {
        if let Some(Entity::Point(stored)) = self.entities.get_mut(&id) {
            *stored = position;
        }
    }

    pub(crate) fn set_radius(&mut self, id: EntityId, value: f64) {
        if let Some(
            Entity::Circle { radius, .. }
            | Entity::Ellipse {
                minor_radius: radius,
                ..
            }
            | Entity::EllipticalArc {
                minor_radius: radius,
                ..
            },
        ) = self.entities.get_mut(&id)
        {
            *radius = value;
        }
    }

    pub(crate) fn set_rho(&mut self, id: EntityId, value: f64) {
        if let Some(Entity::Spline {
            kind: SplineKind::Conic { rho },
            ..
        }) = self.entities.get_mut(&id)
        {
            *rho = value;
        }
    }

    fn check_editable(&self, id: EntityId) -> Result<(), SketchError> {
        if id.is_reference() {
            return Err(SketchError::ReferenceGeometry {
                entity: id,
                label: self.entity_label(id),
            });
        }

        if !self.entities.contains_key(&id) {
            return Err(SketchError::NoSuchEntity(id));
        }
        Ok(())
    }

    fn check_new_id(&self, raw: u64) -> Result<(), SketchError> {
        if EntityId::from_raw(raw).is_reference() {
            return Err(SketchError::ReservedId(raw));
        }

        if raw >= FIRST_UNSTORABLE_ID {
            return Err(SketchError::IdsExhausted);
        }

        let taken = self.entities.contains_key(&EntityId::from_raw(raw))
            || self.texts.contains_key(&EntityId::from_raw(raw))
            || self.gears.contains_key(&EntityId::from_raw(raw))
            || self.constraints.contains_key(&ConstraintId::from_raw(raw));

        if taken {
            return Err(SketchError::DuplicateId(raw));
        }
        Ok(())
    }

    fn check_entity(&self, entity: &Entity) -> Result<(), SketchError> {
        match *entity {
            Entity::Point(position) if !position.is_finite() => return Err(SketchError::NotFinite),

            Entity::Circle { radius, .. } if !(radius.is_finite() && radius > 0.0) => {
                return Err(SketchError::InvalidRadius);
            }

            Entity::Spline { ref points, .. } if points.len() < 2 => {
                return Err(SketchError::TooFewControlPoints);
            }

            Entity::Spline {
                ref points,
                kind: SplineKind::Conic { .. },
            } if points.len() != 3 => {
                return Err(SketchError::ConicPoints);
            }

            Entity::Spline {
                ref points,
                kind: SplineKind::Piece { .. },
            } if points.len() < MIN_PIECE_POINTS => {
                return Err(SketchError::TooFewPiecePoints);
            }

            Entity::Spline {
                kind: SplineKind::Piece { lead, trail },
                ..
            } if !(SplineKind::end_span_is_valid(lead) && SplineKind::end_span_is_valid(trail)) => {
                return Err(SketchError::InvalidEndSpans);
            }

            Entity::Spline {
                kind: SplineKind::Knotted { ref spans, .. },
                ..
            } if !SplineKind::spans_are_valid(spans) => {
                return Err(SketchError::InvalidKnotSpans);
            }

            Entity::Spline {
                ref points,
                kind:
                    SplineKind::Knotted {
                        ref spans,
                        closed: false,
                    },
            } if points.len() != spans.len() + MAX_SPLINE_DEGREE => {
                return Err(SketchError::KnotSpanCount);
            }

            Entity::Spline {
                ref points,
                kind:
                    SplineKind::Knotted {
                        ref spans,
                        closed: true,
                    },
            } if points.len() != spans.len() => {
                return Err(SketchError::LoopedKnotSpanCount);
            }

            Entity::Spline {
                kind: SplineKind::Graded { degree, .. },
                ..
            } if !SplineKind::degree_is_valid(degree) => {
                return Err(SketchError::InvalidDegree);
            }

            Entity::Spline {
                kind: SplineKind::Graded { ref spans, .. },
                ..
            } if spans.is_empty()
                || !spans
                    .iter()
                    .all(|span| SplineKind::end_span_is_valid(*span)) =>
            {
                return Err(SketchError::InvalidGradedSpans);
            }

            Entity::Spline {
                ref points,
                kind:
                    SplineKind::Graded {
                        degree,
                        ref spans,
                        closed: false,
                    },
            } if points.len() != spans.len() + degree => {
                return Err(SketchError::GradedSpanCount);
            }

            Entity::Spline {
                ref points,
                kind:
                    SplineKind::Graded {
                        ref spans,
                        closed: true,
                        ..
                    },
            } if points.len() != spans.len() => {
                return Err(SketchError::LoopedKnotSpanCount);
            }

            Entity::Spline {
                ref points,
                ref kind,
            } if points.len() < kind.fewest_points() => {
                return Err(SketchError::TooFewClosedPoints);
            }

            Entity::Spline {
                ref points,
                ref kind,
            } if !kind.knots_stay_apart(points.len()) => {
                return Err(SketchError::CollapsingKnotSpans);
            }

            Entity::Spline {
                kind: SplineKind::Conic { rho },
                ..
            } if !SplineKind::rho_is_valid(rho) => {
                return Err(SketchError::InvalidRho);
            }

            Entity::Ellipse { minor_radius, .. } | Entity::EllipticalArc { minor_radius, .. }
                if !(minor_radius.is_finite() && minor_radius > 0.0) =>
            {
                return Err(SketchError::InvalidMinorRadius);
            }

            _ => {}
        }

        let points = entity.points();

        for point in &points {
            match self.entities.get(point) {
                Some(Entity::Point(_)) => {}
                Some(_) => return Err(SketchError::NotAPoint(*point)),
                None => return Err(SketchError::MissingEntity(*point)),
            }
        }

        let distinct_points_needed = matches!(
            entity,
            Entity::Line { .. }
                | Entity::Arc { .. }
                | Entity::Ellipse { .. }
                | Entity::EllipticalArc { .. }
        );
        let mut seen = BTreeSet::new();
        match points.into_iter().find(|point| !seen.insert(*point)) {
            Some(repeated) if distinct_points_needed => Err(SketchError::SameEntity {
                entity: repeated,
                label: self.entity_label(repeated),
            }),
            _ => Ok(()),
        }
    }

    fn expect(
        &self,
        entity: EntityId,
        roles: &[Role],
        needed: &'static str,
    ) -> Result<Role, SketchError> {
        let role = self
            .role(entity)
            .ok_or(SketchError::MissingEntity(entity))?;
        if roles.contains(&role) {
            Ok(role)
        } else {
            Err(SketchError::WrongKind {
                entity,
                found: self.entity_label(entity),
                needed,
            })
        }
    }

    fn check_axis_offset(
        &self,
        constraint: &Constraint,
        a: EntityId,
        b: EntityId,
    ) -> Result<(), SketchError> {
        const MEASURED: [Role; 3] = [Role::Point, Role::Line, Role::Circular];
        const NEEDED: &str = "a point, a line, a circle or an arc";

        let first = self.expect(a, &MEASURED, NEEDED)?;
        let second = self.expect(b, &MEASURED, NEEDED)?;

        if first == Role::Line && second == Role::Line {
            return Err(SketchError::NotApplicable {
                constraint: constraint.kind_name(),
                first: self.entity_label(a),
                second: self.entity_label(b),
            });
        }

        let Some(along) = constraint.measuring_axis() else {
            return Ok(());
        };
        let (level, kind) = if along == Vector2::X {
            ("horizontal", "horizontal distance")
        } else {
            ("vertical", "vertical distance")
        };
        match [(a, first), (b, second)]
            .into_iter()
            .find(|(line, role)| *role == Role::Line && self.runs_along(*line, along))
        {
            Some((line, _)) => Err(SketchError::RunsAlong {
                entity: line,
                label: self.entity_label(line),
                level,
                kind,
            }),
            None => Ok(()),
        }
    }

    fn check_not_only_reference(
        &self,
        entities: &[EntityId],
        unmoving: Unmoving,
    ) -> Result<(), SketchError> {
        let never_moves = |entity: &EntityId| match unmoving {
            Unmoving::FixedGeometry => self.is_fixed(*entity),
            Unmoving::ReferenceGeometry => entity.is_reference(),
        };
        if entities.iter().all(never_moves) {
            Err(SketchError::OnlyReference)
        } else {
            Ok(())
        }
    }

    fn check_point_on_curve(
        &self,
        constraint: &Constraint,
        a: EntityId,
        b: EntityId,
        unmoving: Unmoving,
    ) -> Result<(), SketchError> {
        let roles = (self.role(a), self.role(b));
        let (point, curve) = match roles {
            (Some(Role::Point), Some(Role::Point)) => {
                return self.check_not_only_reference(&[a, b], unmoving);
            }

            (Some(Role::Point), Some(Role::Line | Role::Circular)) => (a, b),
            (Some(Role::Line | Role::Circular), Some(Role::Point)) => (b, a),
            _ => return Err(self.not_applicable(constraint, a, b)),
        };

        self.check_not_only_reference(&[a, b], unmoving)?;
        self.check_not_own_point(point, curve)
    }

    fn check_not_own_point(&self, point: EntityId, curve: EntityId) -> Result<(), SketchError> {
        if self
            .entities
            .get(&curve)
            .is_some_and(|entity| entity.references(point))
        {
            return Err(SketchError::OwnPoint {
                point: self.entity_label(point),
                curve: self.entity_label(curve),
            });
        }
        Ok(())
    }

    fn check_concentric(
        &self,
        constraint: &Constraint,
        a: EntityId,
        b: EntityId,
    ) -> Result<(), SketchError> {
        let needed = "a circle, an arc, an ellipse or a point";
        let kinds = [Role::Circular, Role::Elliptic, Role::Point];

        let first = self.expect(a, &kinds, needed)?;
        let second = self.expect(b, &kinds, needed)?;
        match (first, second) {
            (Role::Circular | Role::Elliptic, Role::Circular | Role::Elliptic) => {
                if self.center_of(a).is_some() && self.center_of(a) == self.center_of(b) {
                    return Err(SketchError::SharedCentre {
                        first: self.entity_label(a),
                        second: self.entity_label(b),
                    });
                }
                Ok(())
            }

            (Role::Point, Role::Circular | Role::Elliptic) => self.check_not_own_point(a, b),
            (Role::Circular | Role::Elliptic, Role::Point) => self.check_not_own_point(b, a),
            _ => Err(self.not_applicable(constraint, a, b)),
        }
    }

    pub fn center_of(&self, curve: EntityId) -> Option<EntityId> {
        match self.entities.get(&curve)? {
            Entity::Circle { center, .. }
            | Entity::Arc { center, .. }
            | Entity::Ellipse { center, .. }
            | Entity::EllipticalArc { center, .. } => Some(*center),
            Entity::Point(_) | Entity::Line { .. } | Entity::Spline { .. } => None,
        }
    }

    fn not_applicable(&self, constraint: &Constraint, a: EntityId, b: EntityId) -> SketchError {
        SketchError::NotApplicable {
            constraint: constraint.kind_name(),
            first: self.entity_label(a),
            second: self.entity_label(b),
        }
    }

    pub(crate) fn insert(&mut self, entity: Entity) -> Result<EntityId, SketchError> {
        self.check_room(1)?;
        Ok(self.put(entity))
    }

    fn put(&mut self, entity: Entity) -> EntityId {
        let id = EntityId::from_raw(self.allocate_past_the_limit());

        self.count_uses(&entity.points(), true);
        self.entities.insert(id, entity);
        id
    }

    pub(crate) fn check_room(&self, ids: usize) -> Result<(), SketchError> {
        let needed = u64::try_from(ids).unwrap_or(u64::MAX);
        let room = FIRST_UNSTORABLE_ID.saturating_sub(self.next_id);

        if needed > room {
            return Err(SketchError::IdsExhausted);
        }
        Ok(())
    }

    fn allocate(&mut self) -> Result<u64, SketchError> {
        self.check_room(1)?;
        Ok(self.allocate_past_the_limit())
    }

    fn allocate_past_the_limit(&mut self) -> u64 {
        let id = self.next_id;

        self.next_id = self.next_id.saturating_add(1);
        id
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unmoving {
    FixedGeometry,
    ReferenceGeometry,
}

#[cfg(test)]
mod tests {
    use caditor_expression::Dimension;

    use super::*;
    use crate::clip::ClipError;

    const WIDTH: ParameterId = ParameterId::from_raw(0);

    fn endpoints(sketch: &Sketch, line: EntityId) -> (EntityId, EntityId) {
        let Some(Entity::Line { start, end }) = sketch.entity(line).cloned() else {
            panic!("expected a line");
        };
        (start, end)
    }

    fn distance(value: Expression) -> (Sketch, ConstraintId) {
        let mut sketch = Sketch::new(Plane::XY);

        let line = sketch.add_line(Point2::ZERO, Point2::X);
        let (start, end) = endpoints(&sketch, line);

        let constraint = sketch
            .add_constraint(Constraint::Distance {
                from: start,
                to: end,
                value,
            })
            .unwrap();
        (sketch, constraint)
    }

    fn width_is(value: Quantity) -> impl Fn(ParameterId) -> Result<Quantity, EvalError> {
        move |_| Ok(value)
    }

    #[test]
    fn line_adds_its_endpoints_as_points() {
        let mut sketch = Sketch::new(Plane::XY);

        let line = sketch.add_line(Point2::ZERO, Point2::X);

        sketch.add_constraint(Constraint::Horizontal(line)).unwrap();

        assert_eq!(sketch.entities().len(), 3);

        let (start, end) = endpoints(&sketch, line);

        assert_eq!(sketch.entity(start), Some(&Entity::Point(Point2::ZERO)));
        assert_eq!(sketch.entity(end), Some(&Entity::Point(Point2::X)));
        assert_eq!(sketch.line_endpoints(line), Some((Point2::ZERO, Point2::X)));
        assert_eq!(sketch.point(end), Some(Point2::X));
        assert_eq!(sketch.point(line), None);
        assert_eq!(sketch.line_endpoints(start), None);
    }

    #[test]
    fn removal_keeps_other_ids_stable_and_never_reuses_them() {
        let mut sketch = Sketch::new(Plane::XY);

        let first = sketch.add_point(Point2::ZERO);
        let second = sketch.add_point(Point2::X);

        sketch.remove_unused_entity(first).unwrap();

        let third = sketch.add_point(Point2::Y);

        assert_eq!(sketch.entity(second), Some(&Entity::Point(Point2::X)));
        assert_ne!(third, first);
        assert_eq!(sketch.entity(first), None);
    }

    #[test]
    fn a_used_entity_is_refused_until_its_users_are_removed_and_counts_stay_exact() {
        let mut sketch = Sketch::new(Plane::XY);

        let line = sketch.add_line(Point2::ZERO, Point2::X);
        let horizontal = sketch.add_constraint(Constraint::Horizontal(line)).unwrap();
        let (start, end) = endpoints(&sketch, line);
        let circle = sketch.add_circle(Point2::ZERO, 2.0);

        let tangent = sketch
            .add_constraint(Constraint::Tangent(line, circle))
            .unwrap();

        assert!(matches!(
            sketch.remove_unused_entity(start),
            Err(SketchError::InUse { entity, .. }) if entity == start
        ));
        assert_eq!(sketch.uses, sketch.counted_from_scratch());

        sketch.remove_constraint(horizontal).unwrap();
        sketch.remove_constraint(tangent).unwrap();

        assert_eq!(sketch.uses, sketch.counted_from_scratch());

        sketch.remove_unused_entity(line).unwrap();
        sketch.remove_unused_entity(start).unwrap();
        sketch.remove_unused_entity(circle).unwrap();

        assert_eq!(sketch.uses, sketch.counted_from_scratch());

        assert_eq!(sketch.entity(line), None);
        assert_eq!(sketch.entity(start), None);
        assert!(sketch.entity(end).is_some());
        assert!(matches!(
            sketch.remove_unused_entity(EntityId::ORIGIN),
            Err(SketchError::ReferenceGeometry { .. })
        ));
    }

    #[test]
    fn inserting_with_explicit_ids_checks_references_and_keeps_ids_unique() {
        let mut original = Sketch::new(Plane::XY);

        let line = original.add_line(Point2::ZERO, Point2::X);
        let horizontal = original
            .add_constraint(Constraint::Horizontal(line))
            .unwrap();

        original.reserve_ids_below(10);

        let mut rebuilt = Sketch::new(Plane::XY);
        let mut entities: Vec<_> = original
            .entities()
            .map(|(id, entity)| (id, entity.clone()))
            .collect();

        entities.reverse();

        let (lines, points): (Vec<_>, Vec<_>) = entities
            .into_iter()
            .partition(|(_, entity)| matches!(entity, Entity::Line { .. }));

        assert_eq!(
            rebuilt.insert_entity(lines[0].0, lines[0].1.clone()),
            Err(SketchError::MissingEntity(EntityId::from_raw(0)))
        );

        for (id, entity) in points.into_iter().chain(lines) {
            rebuilt.insert_entity(id, entity).unwrap();
        }

        assert_eq!(
            rebuilt.insert_constraint(
                ConstraintId::from_raw(line.raw()),
                Constraint::Vertical(line)
            ),
            Err(SketchError::DuplicateId(line.raw()))
        );
        assert_eq!(
            rebuilt.insert_constraint(
                ConstraintId::from_raw(8),
                Constraint::Vertical(EntityId::from_raw(7))
            ),
            Err(SketchError::MissingEntity(EntityId::from_raw(7)))
        );

        rebuilt
            .insert_constraint(horizontal, Constraint::Horizontal(line))
            .unwrap();
        rebuilt.reserve_ids_below(original.next_id());

        assert_eq!(rebuilt, original);
        assert_eq!(
            rebuilt.insert_entity(
                EntityId::from_raw(5),
                Entity::Line {
                    start: line,
                    end: EntityId::from_raw(0)
                }
            ),
            Err(SketchError::NotAPoint(line))
        );
        assert_eq!(
            rebuilt.insert_entity(
                EntityId::from_raw(6),
                Entity::Point(Point2::new(f64::INFINITY, 0.0))
            ),
            Err(SketchError::NotFinite)
        );
        assert_eq!(rebuilt.add_point(Point2::Y), EntityId::from_raw(10));
    }

    #[test]
    fn new_entity_kinds_check_their_points_and_values() {
        let mut sketch = Sketch::new(Plane::XY);

        let a = sketch.add_point(Point2::ZERO);
        let b = sketch.add_point(Point2::X);
        let insert = |sketch: &mut Sketch, raw: u64, entity: Entity| {
            sketch.insert_entity(EntityId::from_raw(raw), entity)
        };

        assert_eq!(
            insert(
                &mut sketch,
                10,
                Entity::Circle {
                    center: a,
                    radius: 0.0
                }
            ),
            Err(SketchError::InvalidRadius)
        );
        assert_eq!(
            insert(
                &mut sketch,
                10,
                Entity::Circle {
                    center: EntityId::ORIGIN,
                    radius: 1.0
                }
            ),
            Err(SketchError::MissingEntity(EntityId::ORIGIN))
        );
        assert_eq!(
            insert(
                &mut sketch,
                10,
                Entity::Arc {
                    center: a,
                    start: b,
                    end: b
                }
            )
            .unwrap_err()
            .to_string(),
            "it uses Point 1 twice"
        );
        assert_eq!(
            insert(&mut sketch, 10, Entity::spline(vec![a])),
            Err(SketchError::TooFewControlPoints)
        );
        assert_eq!(
            insert(&mut sketch, u64::MAX - 1, Entity::Point(Point2::ZERO)),
            Err(SketchError::ReservedId(u64::MAX - 1))
        );

        insert(
            &mut sketch,
            10,
            Entity::Circle {
                center: a,
                radius: 2.0,
            },
        )
        .unwrap();
        insert(&mut sketch, 11, Entity::spline(vec![a, b, a])).unwrap();

        assert_eq!(
            insert(
                &mut sketch,
                FIRST_UNSTORABLE_ID,
                Entity::Point(Point2::ZERO)
            ),
            Err(SketchError::IdsExhausted)
        );

        sketch.reserve_ids_below(u64::MAX);

        assert_eq!(sketch.next_id(), FIRST_UNSTORABLE_ID);
        assert_eq!(
            sketch.try_add_point(Point2::ZERO),
            Err(SketchError::IdsExhausted)
        );
    }

    #[test]
    fn an_entity_add_needing_more_ids_than_are_left_refuses_and_changes_nothing() {
        let mut sketch = Sketch::new(Plane::XY);

        let line = sketch.add_line(Point2::ZERO, Point2::X);

        sketch.reserve_ids_below(FIRST_UNSTORABLE_ID - 1);

        let before = sketch.clone();

        assert_eq!(
            sketch.try_add_line(Point2::Y, Point2::ONE),
            Err(SketchError::IdsExhausted)
        );
        assert_eq!(
            sketch.try_add_circle(Point2::Y, 1.0),
            Err(SketchError::IdsExhausted)
        );
        assert_eq!(
            sketch.try_add_arc(Point2::ZERO, Point2::X, Point2::Y),
            Err(SketchError::IdsExhausted)
        );
        assert_eq!(
            sketch.try_add_ellipse(Point2::ZERO, Point2::X, 0.5),
            Err(SketchError::IdsExhausted)
        );
        assert_eq!(
            sketch.try_add_elliptical_arc(Point2::ZERO, Point2::X, 0.5, Point2::X, Point2::Y),
            Err(SketchError::IdsExhausted)
        );
        assert_eq!(
            sketch.try_add_spline(&[Point2::ZERO, Point2::X, Point2::ONE]),
            Err(SketchError::IdsExhausted)
        );
        assert!(matches!(
            sketch.paste(&sketch.clip(&[line]).unwrap(), Vector2::Y),
            Err(ClipError::Edit(SketchError::IdsExhausted))
        ));
        assert_eq!(sketch, before);

        let last = sketch.try_add_point(Point2::Y).unwrap();

        assert_eq!(last, EntityId::from_raw(FIRST_UNSTORABLE_ID - 1));
        assert_eq!(sketch.next_id(), FIRST_UNSTORABLE_ID);

        let full = sketch.clone();

        assert_eq!(
            sketch.try_add_point(Point2::X),
            Err(SketchError::IdsExhausted)
        );
        assert_eq!(sketch, full);
        assert_eq!(
            SketchError::IdsExhausted.to_string(),
            "the sketch has used every number it can name geometry and constraints with"
        );
    }

    #[test]
    fn a_counter_that_reached_the_unstorable_range_names_nothing_more() {
        let mut sketch = Sketch::new(Plane::XY);

        let line = sketch.add_line(Point2::ZERO, Point2::X);
        let (start, end) = endpoints(&sketch, line);

        sketch
            .insert_entity(
                EntityId::from_raw(FIRST_UNSTORABLE_ID - 1),
                Entity::Point(Point2::Y),
            )
            .unwrap();

        assert_eq!(sketch.next_id(), FIRST_UNSTORABLE_ID);
        assert_eq!(
            sketch.add_constraint(Constraint::Horizontal(line)),
            Err(SketchError::IdsExhausted)
        );
        assert_eq!(
            sketch.add_constraint(Constraint::Distance {
                from: start,
                to: end,
                value: Expression::Number(1.0),
            }),
            Err(SketchError::IdsExhausted)
        );
        assert_eq!(sketch.constraints().len(), 0);
        assert_eq!(sketch.next_id(), FIRST_UNSTORABLE_ID);
    }

    #[test]
    fn reference_geometry_is_built_in_and_named() {
        let mut sketch = Sketch::new(Plane::XY);

        assert_eq!(sketch.entity_label(EntityId::ORIGIN), "Origin");
        assert_eq!(
            sketch.entity_label(EntityId::HORIZONTAL_AXIS),
            "Horizontal axis"
        );
        assert_eq!(
            sketch.entity_label(EntityId::VERTICAL_AXIS),
            "Vertical axis"
        );
        assert_eq!(sketch.point(EntityId::ORIGIN), Some(Point2::ZERO));
        assert_eq!(
            sketch.line_direction(EntityId::VERTICAL_AXIS),
            Some(Vector2::Y)
        );
        assert!(EntityId::REFERENCES.iter().all(|id| id.is_reference()));
        assert_eq!(sketch.entities().len(), 0);

        let point = sketch.add_point(Point2::X);
        let coincident = sketch
            .add_constraint(Constraint::Coincident(point, EntityId::HORIZONTAL_AXIS))
            .unwrap();

        assert_eq!(
            sketch.describe_constraint(coincident),
            "Coincident Point 0 and Horizontal axis"
        );
        assert_eq!(
            sketch.check_constraint(&Constraint::Perpendicular(
                EntityId::HORIZONTAL_AXIS,
                EntityId::VERTICAL_AXIS
            )),
            Err(SketchError::OnlyReference)
        );
    }

    #[test]
    fn constraints_refuse_the_wrong_kinds_of_entity() {
        let mut sketch = Sketch::new(Plane::XY);

        let line = sketch.add_line(Point2::ZERO, Point2::X);
        let (start, _) = endpoints(&sketch, line);
        let other = sketch.add_line(Point2::Y, Point2::new(1.0, 2.0));
        let circle = sketch.add_circle(Point2::new(5.0, 5.0), 1.0);
        let arc = sketch.add_arc(Point2::ZERO, Point2::X, Point2::Y);
        let spline = sketch.add_spline(&[Point2::ZERO, Point2::Y]);
        let refused = |constraint: Constraint| {
            sketch
                .check_constraint(&constraint)
                .unwrap_err()
                .to_string()
        };

        assert_eq!(
            refused(Constraint::Horizontal(start)),
            "it needs a line or an ellipse, but Point 0 is not one"
        );
        assert_eq!(
            refused(Constraint::Radius {
                entity: line,
                value: Expression::Number(1.0)
            }),
            "it needs a circle or an arc, but Line 2 is not one"
        );
        assert_eq!(
            refused(Constraint::Parallel(line, line)),
            "it uses Line 2 twice"
        );
        assert_eq!(
            refused(Constraint::Tangent(line, other)),
            "Tangent does not apply to Line 2 and Line 5"
        );
        assert_eq!(
            refused(Constraint::Equal(line, circle)),
            "Equal does not apply to Line 2 and Circle 7"
        );
        assert_eq!(
            refused(Constraint::Coincident(start, line)),
            "Point 0 is part of Line 2"
        );
        assert_eq!(
            refused(Constraint::Coincident(spline, EntityId::HORIZONTAL_AXIS)),
            "Coincident does not apply to Spline 14 and Horizontal axis"
        );

        let Some(Entity::Spline {
            points: control_points,
            ..
        }) = sketch.entity(spline).cloned()
        else {
            panic!("expected a spline");
        };

        assert_eq!(
            refused(Constraint::Coincident(control_points[1], spline)),
            "Point 13 is part of Spline 14"
        );
        assert_eq!(
            refused(Constraint::Tangent(spline, spline)),
            "it uses Spline 14 twice"
        );

        let other_spline = Entity::spline(vec![start, endpoints(&sketch, other).0]);
        let mut two_splines = sketch.clone();

        two_splines
            .insert_entity(EntityId::from_raw(30), other_spline)
            .unwrap();

        assert_eq!(
            two_splines.check_constraint(&Constraint::Tangent(spline, EntityId::from_raw(30))),
            Ok(())
        );
        assert_eq!(
            refused(Constraint::Horizontal(EntityId::HORIZONTAL_AXIS)),
            "it only uses reference or projected geometry, which never moves"
        );
        assert_eq!(
            refused(Constraint::Angle {
                from: line,
                to: arc,
                reversed: false,
                value: Expression::Number(1.0)
            }),
            "Angle needs Line 2 and Arc 11 to share an end"
        );
        assert_eq!(
            refused(Constraint::Angle {
                from: line,
                to: circle,
                reversed: false,
                value: Expression::Number(1.0)
            }),
            "it needs a line, but Circle 7 is not one"
        );

        for allowed in [
            Constraint::Coincident(start, circle),
            Constraint::Coincident(EntityId::ORIGIN, start),
            Constraint::Parallel(line, EntityId::VERTICAL_AXIS),
            Constraint::Tangent(arc, line),
            Constraint::Tangent(circle, arc),
            Constraint::Tangent(EntityId::HORIZONTAL_AXIS, circle),
            Constraint::Coincident(spline, start),
            Constraint::Tangent(line, spline),
            Constraint::Tangent(spline, arc),
            Constraint::Equal(arc, circle),
            Constraint::Equal(line, other),
            Constraint::Distance {
                from: other,
                to: start,
                value: Expression::Number(1.0),
            },
            Constraint::Distance {
                from: circle,
                to: line,
                value: Expression::Number(1.0),
            },
            Constraint::Distance {
                from: arc,
                to: circle,
                value: Expression::Number(1.0),
            },
            Constraint::Distance {
                from: EntityId::HORIZONTAL_AXIS,
                to: circle,
                value: Expression::Number(1.0),
            },
        ] {
            assert_eq!(sketch.check_constraint(&allowed), Ok(()), "{allowed:?}");
        }
    }

    #[test]
    fn every_constraint_kind_has_a_plain_label() {
        let mut sketch = Sketch::new(Plane::XY);

        let line = sketch.add_line(Point2::ZERO, Point2::X);
        let other = sketch.add_line(Point2::Y, Point2::new(1.0, 2.0));
        let circle = sketch.add_circle(Point2::new(5.0, 5.0), 1.0);
        let arc = sketch.add_arc(Point2::ZERO, Point2::X, Point2::Y);
        let value = Expression::Number(1.0);

        let labels = [
            (Constraint::Tangent(line, arc), "Tangent Line 2 and Arc 11"),
            (
                Constraint::Angle {
                    from: line,
                    to: other,
                    reversed: false,
                    value: value.clone(),
                },
                "Angle between Line 2 and Line 5",
            ),
            (
                Constraint::Radius {
                    entity: circle,
                    value: value.clone(),
                },
                "Radius of Circle 7",
            ),
            (
                Constraint::Perpendicular(line, EntityId::VERTICAL_AXIS),
                "Perpendicular Line 2 and Vertical axis",
            ),
            (Constraint::Equal(circle, arc), "Equal Circle 7 and Arc 11"),
            (
                Constraint::Parallel(line, other),
                "Parallel Line 2 and Line 5",
            ),
        ];

        for (constraint, label) in labels {
            let id = sketch.add_constraint(constraint).unwrap();

            assert_eq!(sketch.describe_constraint(id), label);
        }
    }

    #[test]
    fn added_constraint_kinds_check_their_entities_and_have_plain_labels() {
        let mut sketch = Sketch::new(Plane::XY);

        let line = sketch.add_line(Point2::ZERO, Point2::X);
        let (start, end) = endpoints(&sketch, line);
        let other = sketch.add_line(Point2::Y, Point2::new(1.0, 2.0));
        let circle = sketch.add_circle(Point2::new(5.0, 5.0), 1.0);
        let arc = sketch.add_arc(Point2::new(5.0, 5.0), Point2::new(6.0, 5.0), Point2::Y);
        let lone = sketch.add_point(Point2::new(3.0, 4.0));
        let center = sketch.center_of(circle).unwrap();
        let spline = sketch.add_spline(&[Point2::ZERO, Point2::new(1.0, 3.0), Point2::X]);
        let value = Expression::Number(1.0);
        let refused = |constraint: Constraint| {
            sketch
                .check_constraint(&constraint)
                .unwrap_err()
                .to_string()
        };

        assert_eq!(
            refused(Constraint::Midpoint {
                point: start,
                curve: line
            }),
            "Point 0 is part of Line 2"
        );
        assert_eq!(
            refused(Constraint::Midpoint {
                point: lone,
                curve: EntityId::HORIZONTAL_AXIS
            }),
            "Midpoint does not apply to Point 12 and Horizontal axis"
        );
        assert_eq!(
            refused(Constraint::Concentric(circle, center)),
            "Point 6 is part of Circle 7"
        );
        assert_eq!(
            refused(Constraint::Concentric(lone, start)),
            "Concentric does not apply to Point 12 and Point 0"
        );

        let arc_center = sketch.center_of(arc).unwrap();
        let mut shared = sketch.clone();

        let shared_arc = shared.insert_entity(
            EntityId::from_raw(40),
            Entity::Arc {
                center,
                start: arc_center,
                end: lone,
            },
        );

        assert_eq!(shared_arc, Ok(()));
        assert_eq!(
            shared
                .check_constraint(&Constraint::Concentric(circle, EntityId::from_raw(40)))
                .unwrap_err()
                .to_string(),
            "Circle 7 and Arc 40 already share their centre"
        );
        assert_eq!(
            refused(Constraint::Collinear(line, circle)),
            "it needs a line, but Circle 7 is not one"
        );
        assert_eq!(
            refused(Constraint::Symmetric {
                first: start,
                second: lone,
                about: start
            }),
            "it uses Point 0 twice"
        );
        assert_eq!(
            refused(Constraint::Symmetric {
                first: start,
                second: lone,
                about: line
            }),
            "Point 0 is part of Line 2"
        );
        assert_eq!(
            refused(Constraint::Fix {
                point: EntityId::ORIGIN,
                at: Point2::ZERO
            }),
            "it only uses reference or projected geometry, which never moves"
        );
        assert_eq!(
            refused(Constraint::Fix {
                point: lone,
                at: Point2::new(f64::NAN, 0.0)
            }),
            "a point must have finite coordinates"
        );
        assert_eq!(
            refused(Constraint::HorizontalPoints(line, lone.into())),
            "it needs a point, but Line 2 is not one"
        );
        assert_eq!(
            sketch.check_constraint(&Constraint::Distance {
                from: spline,
                to: line,
                value: value.clone()
            }),
            Ok(())
        );
        assert_eq!(
            refused(Constraint::Diameter {
                entity: line,
                value: value.clone()
            }),
            "it needs a circle or an arc, but Line 2 is not one"
        );

        let labels = [
            (
                Constraint::Midpoint {
                    point: lone,
                    curve: line,
                },
                "Midpoint of Line 2 at Point 12",
            ),
            (
                Constraint::Concentric(arc, circle),
                "Concentric Arc 11 and Circle 7",
            ),
            (
                Constraint::Collinear(line, EntityId::HORIZONTAL_AXIS),
                "Collinear Line 2 and Horizontal axis",
            ),
            (
                Constraint::Symmetric {
                    first: start,
                    second: end,
                    about: EntityId::VERTICAL_AXIS,
                },
                "Symmetric Point 0 and Point 1 about Vertical axis",
            ),
            (
                Constraint::Fix {
                    point: lone,
                    at: Point2::new(3.0, 4.0),
                },
                "Fix Point 12",
            ),
            (
                Constraint::HorizontalPoints(lone, EntityId::ORIGIN.into()),
                "Horizontal Point 12 and Origin",
            ),
            (
                Constraint::VerticalPoints(lone, start.into()),
                "Vertical Point 12 and Point 0",
            ),
            (
                Constraint::HorizontalDistance {
                    from: start,
                    to: lone,
                    value: value.clone(),
                },
                "Horizontal distance between Point 0 and Point 12",
            ),
            (
                Constraint::VerticalDistance {
                    from: start,
                    to: lone,
                    value: value.clone(),
                },
                "Vertical distance between Point 0 and Point 12",
            ),
            (
                Constraint::Diameter {
                    entity: circle,
                    value: value.clone(),
                },
                "Diameter of Circle 7",
            ),
            (
                Constraint::Distance {
                    from: lone,
                    to: circle,
                    value: value.clone(),
                },
                "Distance between Point 12 and Circle 7",
            ),
            (
                Constraint::Distance {
                    from: line,
                    to: other,
                    value,
                },
                "Distance between Line 2 and Line 5",
            ),
        ];

        for (constraint, label) in labels {
            let id = sketch.add_constraint(constraint).unwrap();

            assert_eq!(sketch.describe_constraint(id), label);
        }

        assert_eq!(sketch.uses, sketch.counted_from_scratch());
    }

    #[test]
    fn dimensions_evaluate_their_expressions_as_lengths() {
        let (sketch, constraint) = distance(Expression::Parameter(WIDTH));

        assert!(sketch.uses_parameter(WIDTH));
        assert_eq!(
            sketch.parameters().into_iter().collect::<Vec<_>>(),
            vec![WIDTH]
        );
        assert_eq!(
            sketch.describe_constraint(constraint),
            "Distance between Point 0 and Point 1"
        );

        let solution = sketch.evaluate(&width_is(Quantity::length(40.0))).unwrap();

        assert_eq!(solution.dimension(constraint), Some(40.0));
    }

    #[test]
    fn a_disabled_dimension_that_cannot_evaluate_does_not_fail_the_sketch() {
        let (mut sketch, constraint) = distance(Expression::Parameter(WIDTH));

        sketch.set_active(constraint, false).unwrap();

        let values = sketch.evaluate(&width_is(Quantity::angle(10.0))).unwrap();

        assert_eq!(values.dimension(constraint), None);
    }

    #[test]
    fn a_failing_dimension_names_its_constraint() {
        let (sketch, constraint) = distance(Expression::Parameter(WIDTH));

        let error = sketch
            .evaluate(&width_is(Quantity::angle(10.0)))
            .unwrap_err();

        assert_eq!(
            error,
            SketchError::Dimension {
                constraint,
                reason: DimensionError::Evaluation(EvalError::WrongKind {
                    expected: Dimension::LENGTH,
                    found: Dimension::ANGLE,
                    divides_by_unit: false,
                }),
            }
        );
        assert_eq!(
            error.to_string(),
            "it gives an angle, but a length is needed"
        );

        let error = sketch
            .evaluate(&width_is(Quantity::length(-1.0)))
            .unwrap_err();

        assert_eq!(error.to_string(), "a distance cannot be negative");
    }

    #[test]
    fn angles_take_any_value_and_radii_must_be_positive() {
        let mut sketch = Sketch::new(Plane::XY);

        let line = sketch.add_line(Point2::ZERO, Point2::X);
        let circle = sketch.add_circle(Point2::ZERO, 1.0);
        let angle = sketch
            .add_constraint(Constraint::Angle {
                from: line,
                to: EntityId::HORIZONTAL_AXIS,
                reversed: false,
                value: Expression::Parameter(WIDTH),
            })
            .unwrap();

        sketch.remove_unused_entity(circle).unwrap();

        let evaluated = sketch.evaluate(&width_is(Quantity::angle(-30.0))).unwrap();

        assert_eq!(evaluated.dimension(angle), Some(-30.0));

        let circle = sketch.add_circle(Point2::ZERO, 1.0);
        let radius = ConstraintId::from_raw(sketch.next_id());

        sketch
            .insert_constraint(
                radius,
                Constraint::Radius {
                    entity: circle,
                    value: Expression::Number(0.0),
                },
            )
            .unwrap();

        let error = sketch
            .evaluate(&width_is(Quantity::angle(1.0)))
            .unwrap_err();

        assert_eq!(
            error,
            SketchError::Dimension {
                constraint: radius,
                reason: DimensionError::NotPositive
            }
        );
        assert_eq!(error.to_string(), "a radius must be greater than zero");

        sketch
            .set_dimension(
                radius,
                Expression::Measure(2e6, caditor_expression::Unit::Millimetre),
            )
            .unwrap();

        let error = sketch
            .evaluate(&width_is(Quantity::angle(1.0)))
            .unwrap_err();

        assert_eq!(error.to_string(), "a length cannot be more than 1000 m");
    }

    #[test]
    fn setting_a_dimension_returns_the_previous_expression() {
        let (mut sketch, constraint) = distance(Expression::Number(5.0));

        let previous = sketch
            .set_dimension(constraint, Expression::Parameter(WIDTH))
            .unwrap();

        assert_eq!(previous, Expression::Number(5.0));
        assert!(sketch.uses_parameter(WIDTH));

        let line = sketch.add_line(Point2::ZERO, Point2::Y);
        let horizontal = sketch.add_constraint(Constraint::Horizontal(line)).unwrap();

        assert_eq!(
            sketch.set_dimension(horizontal, Expression::Number(1.0)),
            Err(SketchError::NotADimension(horizontal))
        );
    }

    #[test]
    fn curves_turn_into_polylines() {
        let mut sketch = Sketch::new(Plane::XY);

        let line = sketch.add_line(Point2::ZERO, Point2::X);
        let circle = sketch.add_circle(Point2::new(1.0, 1.0), 2.0);
        let arc = sketch.add_arc(Point2::ZERO, Point2::X, Point2::new(-1.0, 0.0));
        let spline = sketch.add_spline(&[Point2::ZERO, Point2::Y, Point2::X]);
        let segment_angle = std::f64::consts::PI / 8.0;

        assert_eq!(
            sketch.polyline(line, segment_angle),
            Some(vec![Point2::ZERO, Point2::X])
        );

        let circle_points = sketch.polyline(circle, segment_angle).unwrap();

        assert_eq!(circle_points.len(), 17);
        assert!(circle_points[0].distance(circle_points[16]) < 1e-12);

        let arc_points = sketch.polyline(arc, segment_angle).unwrap();

        assert_eq!(arc_points.len(), 9);
        assert!(arc_points[8].distance(Point2::new(-1.0, 0.0)) < 1e-12);

        let spline_points = sketch.polyline(spline, segment_angle).unwrap();

        assert_eq!(spline_points.first(), Some(&Point2::ZERO));
        assert!(spline_points.last().unwrap().distance(Point2::X) < 1e-12);
        assert_eq!(sketch.circle(arc), Some((Point2::ZERO, 1.0)));
        assert_eq!(
            sketch.polyline(EntityId::HORIZONTAL_AXIS, segment_angle),
            None
        );
    }

    #[test]
    fn curves_become_construction_geometry_and_points_never_do() {
        let mut sketch = Sketch::new(Plane::XY);

        let line = sketch.add_line(Point2::ZERO, Point2::X);
        let circle = sketch.add_circle(Point2::Y, 1.0);
        let plain = sketch.clone();
        let (start, _) = endpoints(&sketch, line);

        assert_eq!(sketch.set_construction(line, true), Ok(false));
        assert_eq!(sketch.set_construction(line, true), Ok(true));
        assert!(sketch.is_construction(line));
        assert!(!sketch.is_construction(circle));
        assert!(!sketch.same_geometry(&plain));
        assert!(!sketch.same_content(&plain));
        assert!(matches!(
            sketch.set_construction(start, true),
            Err(SketchError::PointAsConstruction { .. })
        ));
        assert!(matches!(
            sketch.set_construction(EntityId::HORIZONTAL_AXIS, true),
            Err(SketchError::ReferenceGeometry { .. })
        ));

        assert_eq!(sketch.set_construction(line, false), Ok(true));
        assert!(sketch.same_content(&plain));
    }

    #[test]
    fn removing_a_construction_curve_forgets_it() {
        let mut sketch = Sketch::new(Plane::XY);

        let line = sketch.add_line(Point2::ZERO, Point2::X);
        let circle = sketch.add_circle(Point2::Y, 1.0);

        sketch.set_construction(line, true).unwrap();
        sketch.set_construction(circle, true).unwrap();
        sketch.remove_unused_entity(circle).unwrap();
        sketch.remove_unused_entity(line).unwrap();

        assert_eq!(sketch.construction().len(), 0);
    }

    #[test]
    fn a_dimension_keeps_its_label_offset_until_it_is_removed() {
        let mut sketch = Sketch::new(Plane::XY);

        let line = sketch.add_line(Point2::ZERO, Point2::new(10.0, 0.0));
        let (start, end) = endpoints(&sketch, line);

        let length = sketch
            .add_constraint(Constraint::Distance {
                from: start,
                to: end,
                value: Expression::Measure(10.0, caditor_expression::Unit::Millimetre),
            })
            .unwrap();
        let level = sketch.add_constraint(Constraint::Horizontal(line)).unwrap();
        let before = sketch.clone();

        let first = sketch.set_label_offset(length, Some(Vector2::new(2.0, 8.0)));

        assert_eq!(first, Ok(None));
        assert_eq!(sketch.label_offset(length), Some(Vector2::new(2.0, 8.0)));
        assert!(!sketch.same_content(&before));
        assert!(sketch.same_geometry(&before));
        assert_eq!(
            sketch.set_label_offset(level, Some(Vector2::X)),
            Err(SketchError::NotADimension(level))
        );
        assert_eq!(
            sketch.set_label_offset(length, Some(Vector2::new(f64::NAN, 0.0))),
            Err(SketchError::NotFinite)
        );

        sketch.remove_constraint(length).unwrap();

        assert_eq!(sketch.label_offsets().len(), 0);
    }

    const MANY: usize = 100;

    fn dimensioned_lines() -> (Sketch, Vec<EntityId>, Vec<ConstraintId>) {
        let mut sketch = Sketch::new(Plane::XY);
        let mut lines = Vec::new();
        let mut dimensions = Vec::new();

        for index in 0..MANY {
            let y = index as f64;
            let line = sketch.add_line(Point2::new(0.0, y), Point2::new(10.0, y));
            let (start, end) = endpoints(&sketch, line);

            let dimension = sketch
                .add_constraint(Constraint::Distance {
                    from: start,
                    to: end,
                    value: Expression::number(10.0),
                })
                .unwrap();

            lines.push(line);
            dimensions.push(dimension);
        }
        (sketch, lines, dimensions)
    }

    #[test]
    fn the_heap_size_of_a_sketch_counts_the_use_counts_of_its_entities() {
        let (sketch, ..) = dimensioned_lines();

        let entities = sketch.entities.len() * (size_of::<EntityId>() + size_of::<Entity>());
        let constraints =
            sketch.constraints.len() * (size_of::<ConstraintId>() + size_of::<Constraint>());
        let uses = sketch.uses.len() * (size_of::<EntityId>() + size_of::<usize>());

        assert!(sketch.uses.len() >= 2 * MANY);
        assert!(sketch.heap_size() >= entities + constraints + uses);
    }

    #[test]
    fn the_heap_size_of_a_sketch_grows_with_its_flags_and_label_offsets() {
        let (mut sketch, lines, dimensions) = dimensioned_lines();

        let plain = sketch.heap_size();

        for line in &lines {
            sketch.set_construction(*line, true).unwrap();
        }

        let constructed = sketch.heap_size();

        for dimension in &dimensions {
            sketch.set_active(*dimension, false).unwrap();
        }

        let inactive = sketch.heap_size();

        for dimension in &dimensions {
            sketch
                .set_label_offset(*dimension, Some(Vector2::X))
                .unwrap();
        }

        let labelled = sketch.heap_size();

        for line in &lines {
            sketch.set_projected(*line, true).unwrap();
        }

        let projected = sketch.heap_size();

        assert!(constructed >= plain + MANY * size_of::<EntityId>());
        assert!(inactive >= constructed + MANY * size_of::<ConstraintId>());
        assert!(labelled >= inactive + MANY * size_of::<Vector2>());
        assert!(projected >= labelled + MANY * size_of::<EntityId>());
    }

    #[test]
    fn an_inserted_constraint_may_rest_on_geometry_projected_since_but_not_on_references_alone() {
        let mut sketch = Sketch::new(Plane::XY);

        let circle = sketch.add_circle(Point2::new(4.0, 2.0), 3.0);
        let centre = EntityId::from_raw(0);
        let offset = Constraint::HorizontalDistance {
            from: centre,
            to: EntityId::VERTICAL_AXIS,
            value: Expression::Number(4.0),
        };
        let axes = Constraint::Perpendicular(EntityId::HORIZONTAL_AXIS, EntityId::VERTICAL_AXIS);

        sketch.set_projected(circle, true).unwrap();
        sketch.set_projected(centre, true).unwrap();

        assert_eq!(
            sketch.check_constraint(&offset),
            Err(SketchError::OnlyReference)
        );
        assert_eq!(
            sketch.insert_constraint(ConstraintId::from_raw(10), offset),
            Ok(())
        );
        assert_eq!(
            sketch.insert_constraint(ConstraintId::from_raw(11), axes),
            Err(SketchError::OnlyReference)
        );
        assert_eq!(sketch.constraints().len(), 1);
    }
}
