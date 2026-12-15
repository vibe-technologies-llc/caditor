use std::{cmp::Ordering, collections::BTreeSet, f64::consts::TAU};

use caditor_geometry::{Point2, Vector2};

pub(crate) mod spline;

use crate::{
    constraint::Constraint,
    curve::{ArcGeometry, BSpline, EllipseGeometry, Faceting, direction_angle},
    entity::Entity,
    id::{ConstraintId, EntityId, Reference},
    intersect::{self, Carrier, Shape},
    keeping::MidpointOn,
    sketch::{DetachedConstraint, Sketch, SketchError},
    trim::spline::{Reshape, SplineCourse},
};

const TOLERANCE: f64 = 1e-7;

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum TrimError {
    #[error("the curve to trim no longer exists")]
    NoSuchCurve(EntityId),
    #[error("{label} is not a curve, so it cannot be trimmed")]
    NotACurve { entity: EntityId, label: String },
    #[error("the piece of {label} this trim would leave cannot be drawn as a spline")]
    NoPiece { entity: EntityId, label: String },
    #[error("{label} has no length to trim")]
    NoLength { entity: EntityId, label: String },
    #[error("{label} is built into the sketch, so it cannot be trimmed")]
    Reference { entity: EntityId, label: String },
    #[error("{label} follows the geometry it was projected from, so it cannot be trimmed")]
    Projected { entity: EntityId, label: String },
    #[error(transparent)]
    Edit(#[from] SketchError),
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum ExtendError {
    #[error("the curve to extend no longer exists")]
    NoSuchCurve(EntityId),
    #[error("{label} is not a curve, so it has no end to extend")]
    NotACurve { entity: EntityId, label: String },
    #[error("{label} is closed, so it has no end to extend")]
    Closed { entity: EntityId, label: String },
    #[error("{label} has no length to extend")]
    NoLength { entity: EntityId, label: String },
    #[error("{label} is built into the sketch, so it cannot be extended")]
    Reference { entity: EntityId, label: String },
    #[error("nothing lies beyond this end of {label} to extend it to")]
    NothingToReach { entity: EntityId, label: String },
    #[error("this end of {label} is joined to {other}, so it cannot move")]
    Joined {
        entity: EntityId,
        label: String,
        other: String,
    },
    #[error("this end of {label} is fixed, so it cannot move")]
    Fixed { entity: EntityId, label: String },
    #[error("this end of {label} is held by {constraint}, so it cannot move; delete that first")]
    Held {
        entity: EntityId,
        label: String,
        constraint: String,
    },
    #[error("{label} follows the geometry it was projected from, so it cannot be extended")]
    Projected { entity: EntityId, label: String },
    #[error(transparent)]
    Edit(SketchError),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cut {
    pub position: Point2,
    pub cutter: EntityId,
    pub point: Option<EntityId>,
    pub(crate) parameter: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub curve: EntityId,
    pub start: Option<Cut>,
    pub end: Option<Cut>,
    course: Course,
    from: f64,
    to: f64,
}

impl Piece {
    pub fn is_whole(&self) -> bool {
        self.start.is_none() && self.end.is_none()
    }

    pub fn cutters(&self) -> Vec<EntityId> {
        let mut cutters: Vec<EntityId> = [self.start, self.end]
            .into_iter()
            .flatten()
            .map(|cut| cut.cutter)
            .collect();

        cutters.dedup();
        cutters
    }

    pub fn faceted(&self, faceting: Faceting) -> Vec<Point2> {
        self.course.faceted(self.from, self.to, faceting)
    }

    pub fn middle(&self) -> Point2 {
        self.course.at((self.from + self.to) / 2.0)
    }

    pub fn contains(&self, point: Point2) -> bool {
        let parameter = self.course.parameter(point);
        let slack = self.course.slack(self.course.extent() * TOLERANCE);
        let within = |value: f64| value >= self.from - slack && value <= self.to + slack;
        within(parameter) || (self.course.is_closed() && within(parameter + self.course.period()))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trimmed {
    Deleted,
    Shortened,
    Opened,
    Split { piece: EntityId },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Extension {
    pub curve: EntityId,
    pub end: EntityId,
    pub from: Point2,
    pub to: Point2,
    pub target: EntityId,
    pub target_point: Option<EntityId>,
    reach: Reach,
}

#[derive(Clone, Debug, PartialEq)]
enum Reach {
    Straight,
    Around(ArcGeometry),
    AroundEllipse(EllipseGeometry),
    Spline {
        continuation: BSpline,
        shape: Reshape,
    },
}

impl Extension {
    pub fn faceted(&self, faceting: Faceting) -> Vec<Point2> {
        match &self.reach {
            Reach::Straight => vec![self.from, self.to],
            Reach::Around(arc) => arc.faceted(faceting),
            Reach::AroundEllipse(ellipse) => ellipse.faceted(faceting),
            Reach::Spline { continuation, .. } => continuation.faceted(faceting),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Around {
    Circle(ArcGeometry, bool),
    Ellipse(EllipseGeometry, bool),
    Spline(bool),
}

#[derive(Clone, Debug, PartialEq)]
enum Course {
    Line { start: Point2, end: Point2 },
    Circle { center: Point2, radius: f64 },
    Arc(ArcGeometry),
    Ellipse(EllipseGeometry),
    Spline(SplineCourse),
}

impl Course {
    fn carrier(&self) -> Option<Carrier> {
        match *self {
            Self::Line { start, end } => Some(Carrier::Line {
                through: start,
                direction: (end - start).try_normalize()?,
            }),
            Self::Circle { center, radius } => Some(Carrier::Circle { center, radius }),
            Self::Arc(arc) => Some(Carrier::Circle {
                center: arc.center,
                radius: arc.radius,
            }),
            Self::Ellipse(_) | Self::Spline(_) => None,
        }
    }

    fn has_length(&self) -> bool {
        match self {
            Self::Ellipse(ellipse) => ellipse.major_radius() > 0.0 && ellipse.minor_radius > 0.0,
            Self::Spline(spline) => spline.length > 0.0,

            Self::Line { .. } | Self::Circle { .. } | Self::Arc(_) => {
                self.slack(1.0) > 0.0 && self.carrier().is_some()
            }
        }
    }

    fn extent(&self) -> f64 {
        let reach = match *self {
            Self::Line { start, end } => Shape::Segment { start, end }.extent(),
            Self::Circle { center, radius } => Shape::Circle { center, radius }.extent(),
            Self::Arc(arc) => Shape::Arc(arc).extent(),
            Self::Ellipse(ellipse) => Shape::Ellipse(ellipse).extent(),
            Self::Spline(ref spline) => spline.extent(),
        };
        reach.max(1.0)
    }

    fn is_closed(&self) -> bool {
        match self {
            Self::Circle { .. } => true,
            Self::Ellipse(ellipse) => ellipse.is_full(),
            Self::Spline(spline) => spline.closed,
            Self::Line { .. } | Self::Arc(_) => false,
        }
    }

    fn span(&self) -> f64 {
        match self {
            Self::Line { .. } | Self::Spline(_) => 1.0,
            Self::Circle { .. } => TAU,
            Self::Arc(arc) => arc.sweep,
            Self::Ellipse(ellipse) => ellipse.sweep,
        }
    }

    fn period(&self) -> f64 {
        match self {
            Self::Spline(_) => 1.0,
            Self::Line { .. } | Self::Circle { .. } | Self::Arc(_) | Self::Ellipse(_) => TAU,
        }
    }

    fn parameter(&self, point: Point2) -> f64 {
        match *self {
            Self::Line { start, end } => {
                let edge = end - start;
                let length_squared = edge.length_squared();
                if length_squared > 0.0 {
                    (point - start).dot(edge) / length_squared
                } else {
                    0.0
                }
            }

            Self::Circle { center, .. } => direction_angle(point - center).rem_euclid(TAU),
            Self::Arc(arc) => within_span(
                (direction_angle(point - arc.center) - arc.start_angle).rem_euclid(TAU),
                arc.sweep,
            ),

            Self::Ellipse(ellipse) => {
                let offset = (ellipse.parameter_of(point) - ellipse.start).rem_euclid(TAU);
                if ellipse.is_full() {
                    offset
                } else {
                    within_span(offset, ellipse.sweep)
                }
            }

            Self::Spline(ref spline) => spline.parameter(point),
        }
    }

    fn at(&self, parameter: f64) -> Point2 {
        match *self {
            Self::Line { start, end } => start + (end - start) * parameter,
            Self::Circle { center, radius } => center + Vector2::from_angle(parameter) * radius,
            Self::Arc(arc) => arc.point_at(arc.start_angle + parameter),
            Self::Ellipse(ellipse) => ellipse.point_at(ellipse.start + parameter),
            Self::Spline(ref spline) => spline.at(parameter),
        }
    }

    fn slack(&self, tolerance: f64) -> f64 {
        let size = match *self {
            Self::Line { start, end } => start.distance(end),
            Self::Circle { radius, .. } => radius,
            Self::Arc(arc) => arc.radius,
            Self::Ellipse(ellipse) => ellipse.major_radius().max(ellipse.minor_radius),
            Self::Spline(ref spline) => spline.length,
        };
        if size > 0.0 { tolerance / size } else { 0.0 }
    }

    fn faceted(&self, from: f64, to: f64, faceting: Faceting) -> Vec<Point2> {
        match *self {
            Self::Line { .. } => vec![self.at(from), self.at(to)],
            Self::Circle { center, radius } => ArcGeometry {
                center,
                radius,
                start_angle: from,
                sweep: to - from,
            }
            .faceted(faceting),
            Self::Arc(arc) => ArcGeometry {
                start_angle: arc.start_angle + from,
                sweep: to - from,
                ..arc
            }
            .faceted(faceting),
            Self::Ellipse(ellipse) => EllipseGeometry {
                start: ellipse.start + from,
                sweep: to - from,
                ..ellipse
            }
            .faceted(faceting),
            Self::Spline(ref spline) => spline.faceted(from, to, faceting),
        }
    }
}

fn within_span(offset: f64, span: f64) -> f64 {
    if offset <= span {
        offset
    } else if offset - span < TAU - offset {
        span
    } else {
        0.0
    }
}

enum Joint {
    Point(EntityId),
    Curve(EntityId),
}

enum Cutter {
    Shape(Shape),
    Axis(Vector2),
}

impl Cutter {
    fn extent(&self) -> f64 {
        match self {
            Self::Shape(shape) => shape.extent(),
            Self::Axis(_) => 0.0,
        }
    }

    fn crossings(&self, carrier: Carrier, tolerance: f64) -> Vec<Point2> {
        match self {
            Self::Shape(shape) => intersect::crossings(carrier, shape, tolerance),

            Self::Axis(direction) => {
                intersect::line_crossings(carrier, Point2::ZERO, *direction, tolerance)
            }
        }
    }

    fn cut_positions(&self, course: &Course, tolerance: f64) -> Vec<Point2> {
        match course {
            Course::Ellipse(ellipse) => return self.ellipse_cut_positions(ellipse, tolerance),

            Course::Spline(spline) => {
                return self.spline_cut_positions(&spline.spline, tolerance);
            }

            Course::Line { .. } | Course::Circle { .. } | Course::Arc(_) => {}
        }

        let Some(carrier) = course.carrier() else {
            return Vec::new();
        };
        match self {
            Self::Shape(shape) => overlap_ends(course, shape, tolerance)
                .unwrap_or_else(|| intersect::crossings(carrier, shape, tolerance)),
            Self::Axis(_) => self.crossings(carrier, tolerance),
        }
    }

    fn spline_cut_positions(&self, own: &BSpline, tolerance: f64) -> Vec<Point2> {
        let along = |through: Point2, direction: Vector2| {
            intersect::spline_meeting(own, |point| direction.perp_dot(point - through), tolerance)
        };
        let around = |center: Point2, radius: f64| {
            intersect::spline_meeting(own, |point| point.distance(center) - radius, tolerance)
        };
        match self {
            Self::Axis(direction) => along(Point2::ZERO, *direction).points,

            Self::Shape(Shape::Segment { start, end }) => {
                let Some(direction) = (*end - *start).try_normalize() else {
                    return Vec::new();
                };
                let length = start.distance(*end);

                let within = |point: Point2| {
                    let reach = (point - *start).dot(direction);
                    reach >= -tolerance && reach <= length + tolerance
                };
                along(*start, direction).bounded_by(own, [*start, *end], within, tolerance)
            }

            Self::Shape(Shape::Circle { center, radius }) => around(*center, *radius).points,
            Self::Shape(Shape::Arc(arc)) => around(arc.center, arc.radius).bounded_by(
                own,
                [arc.point_at(arc.start_angle), arc.point_at(arc.end_angle())],
                |point| intersect::on_arc(arc, point, tolerance),
                tolerance,
            ),
            Self::Shape(Shape::Spline(other)) => intersect::spline_spline(own, other, tolerance),
            Self::Shape(Shape::Ellipse(ellipse)) => intersect::spline_roots(
                own,
                |point| intersect::ellipse_level(ellipse, point),
                tolerance,
            )
            .into_iter()
            .filter(|point| intersect::on_ellipse_sweep(ellipse, *point, tolerance))
            .collect(),
        }
    }

    fn ellipse_cut_positions(&self, own: &EllipseGeometry, tolerance: f64) -> Vec<Point2> {
        let full = EllipseGeometry {
            start: 0.0,
            sweep: TAU,
            ..*own
        };
        let along = |through: Point2, direction: Vector2| {
            intersect::crossings(
                Carrier::Line { through, direction },
                &Shape::Ellipse(full),
                tolerance,
            )
        };
        let around = |center: Point2, radius: f64| {
            intersect::crossings(
                Carrier::Circle { center, radius },
                &Shape::Ellipse(full),
                tolerance,
            )
        };
        match self {
            Self::Axis(direction) => along(Point2::ZERO, *direction),

            Self::Shape(Shape::Segment { start, end }) => {
                let Some(direction) = (*end - *start).try_normalize() else {
                    return Vec::new();
                };
                let length = start.distance(*end);
                along(*start, direction)
                    .into_iter()
                    .filter(|point| {
                        let reach = (*point - *start).dot(direction);
                        reach >= -tolerance && reach <= length + tolerance
                    })
                    .collect()
            }

            Self::Shape(Shape::Circle { center, radius }) => around(*center, *radius),
            Self::Shape(Shape::Arc(arc)) => around(arc.center, arc.radius)
                .into_iter()
                .filter(|point| intersect::on_arc(arc, *point, tolerance))
                .collect(),
            Self::Shape(Shape::Spline(spline)) => intersect::spline_roots(
                spline,
                |point| intersect::ellipse_level(&full, point),
                tolerance,
            ),

            Self::Shape(Shape::Ellipse(other)) if same_ellipse(&full, other, tolerance) => {
                Shape::Ellipse(*other)
                    .ends()
                    .map(|(start, end)| vec![start, end])
                    .unwrap_or_default()
            }

            Self::Shape(Shape::Ellipse(other)) => {
                intersect::ellipse_ellipse(other, &full, tolerance)
            }
        }
    }

    fn end_point_near(
        &self,
        sketch: &Sketch,
        cutter: EntityId,
        position: Point2,
        tolerance: f64,
    ) -> Option<EntityId> {
        match self {
            Self::Shape(shape) => end_point_near(sketch, cutter, shape, position, tolerance),
            Self::Axis(_) => None,
        }
    }
}

impl Sketch {
    pub fn closest_on_curve(&self, curve: EntityId, to: Point2) -> Option<Point2> {
        Some(self.shape_of(curve)?.closest(to))
    }

    pub fn curve_crossings(&self, spline: EntityId, other: EntityId) -> Vec<Point2> {
        let own = match self.shape_of(spline) {
            Some(Shape::Spline(own)) => own,

            Some(Shape::Ellipse(ellipse)) => {
                return self.ellipse_crossings(spline, &ellipse, other);
            }

            _ => return Vec::new(),
        };
        let tolerance = TOLERANCE * SplineCourse::reach_of(&own).max(1.0);
        let cutter = match other.reference() {
            Some(Reference::HorizontalAxis) => Cutter::Axis(Vector2::X),
            Some(Reference::VerticalAxis) => Cutter::Axis(Vector2::Y),
            Some(Reference::Origin) => return Vec::new(),
            None => match self.shape_of(other) {
                Some(shape) => Cutter::Shape(shape),
                None => return Vec::new(),
            },
        };
        cutter.spline_cut_positions(&own, tolerance)
    }

    pub(crate) fn spline_touching(
        &self,
        spline: EntityId,
        closest_on_other: impl Fn(Point2) -> Point2,
    ) -> Option<Point2> {
        let Some(Shape::Spline(own)) = self.shape_of(spline) else {
            return None;
        };
        let tolerance = TOLERANCE * SplineCourse::reach_of(&own).max(1.0);
        intersect::spline_touching(&own, closest_on_other, tolerance)
    }

    fn ellipse_crossings(
        &self,
        curve: EntityId,
        ellipse: &EllipseGeometry,
        other: EntityId,
    ) -> Vec<Point2> {
        let own = Shape::Ellipse(*ellipse);
        let tolerance = TOLERANCE * own.extent().max(1.0);

        let along = |through: Point2, direction: Vector2| {
            intersect::crossings(Carrier::Line { through, direction }, &own, tolerance)
        };
        let around = |center: Point2, radius: f64| {
            intersect::crossings(Carrier::Circle { center, radius }, &own, tolerance)
        };

        match other.reference() {
            Some(Reference::HorizontalAxis) => return along(Point2::ZERO, Vector2::X),
            Some(Reference::VerticalAxis) => return along(Point2::ZERO, Vector2::Y),
            Some(Reference::Origin) => return Vec::new(),
            None => {}
        }
        match self.shape_of(other) {
            Some(Shape::Segment { start, end }) => self.segment_crossings(curve, start, end),
            Some(Shape::Circle { center, radius }) => around(center, radius),
            Some(Shape::Arc(arc)) => around(arc.center, arc.radius)
                .into_iter()
                .filter(|point| intersect::on_arc(&arc, *point, tolerance))
                .collect(),
            Some(Shape::Spline(spline)) => intersect::spline_roots(
                &spline,
                |point| intersect::ellipse_level(ellipse, point),
                tolerance,
            )
            .into_iter()
            .filter(|point| intersect::on_ellipse_sweep(ellipse, *point, tolerance))
            .collect(),

            Some(Shape::Ellipse(other)) if !same_ellipse(ellipse, &other, tolerance) => {
                intersect::ellipse_ellipse(&other, ellipse, tolerance)
                    .into_iter()
                    .filter(|point| intersect::on_ellipse_sweep(ellipse, *point, tolerance))
                    .collect()
            }

            Some(Shape::Ellipse(_)) | None => Vec::new(),
        }
    }

    pub fn circle_crossings(&self, curve: EntityId, center: Point2, radius: f64) -> Vec<Point2> {
        let Some(shape) = self.shape_of(curve) else {
            return Vec::new();
        };
        let tolerance = TOLERANCE * shape.extent().max(1.0);
        intersect::crossings(Carrier::Circle { center, radius }, &shape, tolerance)
    }

    pub fn segment_crossings(&self, curve: EntityId, from: Point2, to: Point2) -> Vec<Point2> {
        let (Some(shape), Some(direction)) = (self.shape_of(curve), (to - from).try_normalize())
        else {
            return Vec::new();
        };
        let length = from.distance(to);
        let carrier = Carrier::Line {
            through: from,
            direction,
        };
        let tolerance = TOLERANCE * shape.extent().max(1.0);
        intersect::crossings(carrier, &shape, tolerance)
            .into_iter()
            .filter(|point| {
                let along = (*point - from).dot(direction);
                (0.0..=length).contains(&along)
            })
            .collect()
    }

    pub fn trim_pieces(&self, curve: EntityId) -> Result<Vec<Piece>, TrimError> {
        let course = self.trim_course(curve)?;
        let cuts = self.cuts(curve, &course);
        let period = course.period();
        let piece = |start: Option<Cut>, end: Option<Cut>, from: f64, to: f64| Piece {
            curve,
            start,
            end,
            course: course.clone(),
            from,
            to,
        };

        if course.is_closed() {
            if cuts.len() < 2 {
                return Ok(vec![piece(None, None, 0.0, period)]);
            }

            let following = cuts.iter().skip(1).chain(cuts.first());

            return Ok(cuts
                .iter()
                .zip(following)
                .map(|(start, end)| {
                    let to = if end.parameter > start.parameter {
                        end.parameter
                    } else {
                        end.parameter + period
                    };
                    piece(Some(*start), Some(*end), start.parameter, to)
                })
                .collect());
        }

        let starts = std::iter::once(None).chain(cuts.iter().copied().map(Some));
        let ends = cuts.iter().copied().map(Some).chain(std::iter::once(None));
        let span = course.span();
        Ok(starts
            .zip(ends)
            .map(|(start, end)| {
                let from = start.map_or(0.0, |cut| cut.parameter);
                let to = end.map_or(span, |cut| cut.parameter);
                piece(start, end, from, to)
            })
            .collect())
    }

    pub fn trim_piece(&self, curve: EntityId, near: Point2) -> Result<Piece, TrimError> {
        let pieces = self.trim_pieces(curve)?;
        let course = self.trim_course(curve)?;
        let parameter = match course {
            Course::Line { .. } => course.parameter(near).clamp(0.0, 1.0),

            Course::Circle { .. } | Course::Arc(_) | Course::Ellipse(_) | Course::Spline(_) => {
                course.parameter(near)
            }
        };

        let inside = |piece: &Piece| {
            (parameter >= piece.from && parameter <= piece.to)
                || (course.is_closed() && parameter + course.period() <= piece.to)
        };
        pieces
            .iter()
            .find(|piece| inside(piece))
            .or(pieces.last())
            .cloned()
            .ok_or(TrimError::NoSuchCurve(curve))
    }

    pub(crate) fn open_cuts(&self, curve: EntityId) -> Result<Option<Vec<Cut>>, TrimError> {
        let course = self.trim_course(curve)?;
        Ok((!course.is_closed()).then(|| self.cuts(curve, &course)))
    }

    pub fn trim(&mut self, curve: EntityId, near: Point2) -> Result<Trimmed, TrimError> {
        let piece = self.trim_piece(curve, near)?;
        let mut working = self.clone();

        let trimmed = match self.entity(curve) {
            Some(Entity::Spline { .. }) => working.trim_spline(&piece)?,
            _ => working.remove_piece(&piece)?,
        };

        *self = working;
        Ok(trimmed)
    }

    pub fn extension(&self, curve: EntityId, near: Point2) -> Result<Extension, ExtendError> {
        let label = || self.entity_label(curve);

        if curve.is_reference() {
            return Err(ExtendError::Reference {
                entity: curve,
                label: label(),
            });
        }

        let entity = self.entity(curve).ok_or(ExtendError::NoSuchCurve(curve))?;
        let no_length = || ExtendError::NoLength {
            entity: curve,
            label: label(),
        };

        if self.is_projected(curve) {
            return Err(ExtendError::Projected {
                entity: curve,
                label: label(),
            });
        }

        let (end, from, direction, reach) = match *entity {
            Entity::Point(_) => {
                return Err(ExtendError::NotACurve {
                    entity: curve,
                    label: label(),
                });
            }

            Entity::Circle { .. } | Entity::Ellipse { .. } => {
                return Err(ExtendError::Closed {
                    entity: curve,
                    label: label(),
                });
            }

            Entity::Spline { ref kind, .. } if kind.is_closed() => {
                return Err(ExtendError::Closed {
                    entity: curve,
                    label: label(),
                });
            }

            ref spline @ Entity::Spline { .. } => {
                let (start, end) = spline.spline_ends().ok_or_else(no_length)?;
                let own = self.spline(curve).ok_or_else(no_length)?;

                if own.length().partial_cmp(&0.0) != Some(Ordering::Greater) {
                    return Err(no_length());
                }

                let at_end = self.spline_end_is_last(curve, near).ok_or_else(no_length)?;
                let (moving, from) = if at_end {
                    (end, own.point_at(1.0))
                } else {
                    (start, own.point_at(0.0))
                };
                (moving, from, Vector2::ZERO, Some(Around::Spline(at_end)))
            }

            Entity::Line { start, end } => {
                let (start_at, end_at) = self.line_endpoints(curve).ok_or_else(no_length)?;

                let course = Course::Line {
                    start: start_at,
                    end: end_at,
                };
                let at_end = course.parameter(near) >= 0.5;
                let (moving, from, direction) = if at_end {
                    (end, end_at, end_at - start_at)
                } else {
                    (start, start_at, start_at - end_at)
                };
                let direction = direction.try_normalize().ok_or_else(no_length)?;
                (moving, from, direction, None)
            }

            Entity::Arc { start, end, .. } => {
                let arc = self.arc(curve).ok_or_else(no_length)?;

                if arc.radius <= 0.0 {
                    return Err(no_length());
                }

                let at_end = Course::Arc(arc).parameter(near) > arc.sweep / 2.0;
                let (moving, from) = if at_end {
                    (end, arc.point_at(arc.end_angle()))
                } else {
                    (start, arc.point_at(arc.start_angle))
                };
                (
                    moving,
                    from,
                    Vector2::ZERO,
                    Some(Around::Circle(arc, at_end)),
                )
            }

            Entity::EllipticalArc { start, end, .. } => {
                let ellipse = self.ellipse(curve).ok_or_else(no_length)?;

                if !Course::Ellipse(ellipse).has_length() {
                    return Err(no_length());
                }

                let at_end = Course::Ellipse(ellipse).parameter(near) > ellipse.sweep / 2.0;
                let (moving, from) = if at_end {
                    (end, ellipse.point_at(ellipse.end()))
                } else {
                    (start, ellipse.point_at(ellipse.start))
                };
                (
                    moving,
                    from,
                    Vector2::ZERO,
                    Some(Around::Ellipse(ellipse, at_end)),
                )
            }
        };

        self.check_free_end(curve, end)?;

        let reached = match reach {
            None => self.reach_straight(curve, from, direction),
            Some(Around::Circle(arc, at_end)) => self.reach_around(curve, arc, at_end),

            Some(Around::Ellipse(ellipse, at_end)) => {
                self.reach_around_ellipse(curve, ellipse, at_end)
            }

            Some(Around::Spline(at_end)) => self.reach_along_spline(curve, end, at_end),
        };
        let (to, target, reach) = reached.ok_or_else(|| ExtendError::NothingToReach {
            entity: curve,
            label: label(),
        })?;

        let target_point = self.end_point_at(target, to);
        Ok(Extension {
            curve,
            end,
            from,
            to,
            target,
            target_point,
            reach,
        })
    }

    pub fn extend(&mut self, curve: EntityId, near: Point2) -> Result<Extension, ExtendError> {
        let extension = self.extension(curve, near)?;
        let mut working = self.clone();

        working
            .apply_extension(&extension)
            .map_err(ExtendError::Edit)?;
        *self = working;
        Ok(extension)
    }

    pub(crate) fn shape_of(&self, curve: EntityId) -> Option<Shape> {
        match self.entity(curve)? {
            Entity::Point(_) => None,

            Entity::Line { .. } => {
                let (start, end) = self.line_endpoints(curve)?;
                Some(Shape::Segment { start, end })
            }

            Entity::Circle { .. } => {
                let (center, radius) = self.circle(curve)?;
                Some(Shape::Circle { center, radius })
            }

            Entity::Arc { .. } => self.arc(curve).map(Shape::Arc),
            Entity::Spline { .. } => self.spline(curve).map(Shape::Spline),

            Entity::Ellipse { .. } | Entity::EllipticalArc { .. } => {
                self.ellipse(curve).map(Shape::Ellipse)
            }
        }
    }

    fn shape_cutters(&self, excluding: EntityId) -> impl Iterator<Item = (EntityId, Cutter)> + '_ {
        let handles = self.handle_lines(excluding);

        self.entities()
            .filter(move |(id, _)| *id != excluding && !handles.contains(id))
            .filter_map(|(id, _)| Some((id, Cutter::Shape(self.shape_of(id)?))))
    }

    fn axis_cutters() -> [(EntityId, Cutter); 2] {
        [
            (EntityId::HORIZONTAL_AXIS, Cutter::Axis(Vector2::X)),
            (EntityId::VERTICAL_AXIS, Cutter::Axis(Vector2::Y)),
        ]
    }

    fn cutters(&self, excluding: EntityId) -> impl Iterator<Item = (EntityId, Cutter)> + '_ {
        self.shape_cutters(excluding).chain(Self::axis_cutters())
    }

    fn trim_course(&self, curve: EntityId) -> Result<Course, TrimError> {
        let label = || self.entity_label(curve);

        if curve.is_reference() {
            return Err(TrimError::Reference {
                entity: curve,
                label: label(),
            });
        }

        let no_length = || TrimError::NoLength {
            entity: curve,
            label: label(),
        };
        let entity = self.entity(curve).ok_or(TrimError::NoSuchCurve(curve))?;

        if self.is_projected(curve) {
            return Err(TrimError::Projected {
                entity: curve,
                label: label(),
            });
        }

        let course = match entity {
            Entity::Point(_) => {
                return Err(TrimError::NotACurve {
                    entity: curve,
                    label: label(),
                });
            }

            Entity::Spline { kind, .. } => Course::Spline(SplineCourse::new(
                self.spline(curve).ok_or_else(no_length)?,
                kind.is_closed(),
            )),

            Entity::Line { .. } => {
                let (start, end) = self.line_endpoints(curve).ok_or_else(no_length)?;
                Course::Line { start, end }
            }

            Entity::Circle { .. } => {
                let (center, radius) = self.circle(curve).ok_or_else(no_length)?;
                Course::Circle { center, radius }
            }

            Entity::Arc { .. } => Course::Arc(self.arc(curve).ok_or_else(no_length)?),

            Entity::Ellipse { .. } | Entity::EllipticalArc { .. } => {
                Course::Ellipse(self.ellipse(curve).ok_or_else(no_length)?)
            }
        };

        if !course.has_length() {
            return Err(no_length());
        }
        Ok(course)
    }

    fn collect_cuts(
        &self,
        course: &Course,
        cutters: impl Iterator<Item = (EntityId, Cutter)>,
    ) -> Vec<Cut> {
        let span = course.span();
        let mut cuts: Vec<Cut> = Vec::new();

        for (cutter, shape) in cutters {
            let tolerance = TOLERANCE * course.extent().max(shape.extent());
            let slack = course.slack(tolerance);

            for position in shape.cut_positions(course, tolerance) {
                let parameter = course.parameter(position);
                let interior =
                    course.is_closed() || (parameter > slack && parameter < span - slack);

                if interior {
                    cuts.push(Cut {
                        position: course.at(parameter),
                        cutter,
                        point: shape.end_point_near(self, cutter, position, tolerance),
                        parameter,
                    });
                }
            }
        }
        cuts
    }

    fn cuts(&self, curve: EntityId, course: &Course) -> Vec<Cut> {
        let mut cuts = self.collect_cuts(course, self.shape_cutters(curve));

        if cuts.is_empty() {
            cuts = self.collect_cuts(course, Self::axis_cutters().into_iter());
        }

        cuts.sort_by(|a, b| a.parameter.total_cmp(&b.parameter));

        let slack = course.slack(TOLERANCE * course.extent());
        let mut merged: Vec<Cut> = Vec::new();

        for cut in cuts {
            match merged.last_mut() {
                Some(last) if cut.parameter - last.parameter <= slack => {
                    if last.point.is_none() && cut.point.is_some() {
                        *last = cut;
                    }
                }

                _ => merged.push(cut),
            }
        }

        let wraps = course.is_closed()
            && merged.len() > 1
            && matches!(
                (merged.first(), merged.last()),
                (Some(first), Some(last))
                    if first.parameter + course.period() - last.parameter <= slack
            );

        if wraps {
            merged.pop();
        }
        merged
    }

    fn remove_piece(&mut self, piece: &Piece) -> Result<Trimmed, SketchError> {
        let curve = piece.curve;
        let entity = self
            .entity(curve)
            .cloned()
            .ok_or(SketchError::NoSuchEntity(curve))?;
        Ok(match (entity, piece.start, piece.end) {
            (Entity::Line { start, end }, None, Some(cut)) => {
                let kept = self.try_add_point(cut.position)?;

                self.drop_length_dimensions(start, end)?;
                self.restructure(curve, Entity::Line { start: kept, end }, &[], keeps_length)?;
                self.join(kept, &cut, curve)?;
                self.drop_if_unused(start)?;
                Trimmed::Shortened
            }

            (Entity::Line { start, end }, Some(cut), None) => {
                let kept = self.try_add_point(cut.position)?;

                self.drop_length_dimensions(start, end)?;
                self.restructure(curve, Entity::Line { start, end: kept }, &[], keeps_length)?;
                self.join(kept, &cut, curve)?;
                self.drop_if_unused(end)?;
                Trimmed::Shortened
            }

            (Entity::Line { start, end }, Some(first), Some(second)) => {
                let near_end = self.try_add_point(first.position)?;
                let far_start = self.try_add_point(second.position)?;
                let moved = self.far_constraints(curve, start, end);
                let moved_ids: Vec<ConstraintId> = moved.iter().map(|(id, _)| *id).collect();
                let directions: Vec<Constraint> = self
                    .constraints_using(curve)
                    .into_iter()
                    .filter_map(|id| match self.constraint(id)? {
                        Constraint::Horizontal(_) => Some(Constraint::Horizontal(curve)),
                        Constraint::Vertical(_) => Some(Constraint::Vertical(curve)),
                        _ => None,
                    })
                    .collect();

                let far_midpoints = self.restructure_leaving(
                    curve,
                    Entity::Line {
                        start,
                        end: near_end,
                    },
                    &moved_ids,
                    keeps_length,
                )?;
                let split = self.add_piece(
                    curve,
                    Entity::Line {
                        start: far_start,
                        end,
                    },
                )?;

                self.move_constraints(moved, curve, split)?;
                self.settle_midpoints(&[split], far_midpoints)?;

                if directions.is_empty() {
                    self.add_constraint(Constraint::Collinear(curve, split))?;
                } else {
                    for direction in directions {
                        self.add_constraint(direction.with_entity_replaced(curve, split))?;
                    }

                    self.add_constraint(Constraint::Coincident(far_start, curve))?;
                }

                self.join(near_end, &first, curve)?;
                self.join(far_start, &second, curve)?;
                Trimmed::Split { piece: split }
            }

            (Entity::Circle { center, .. }, Some(first), Some(second)) => {
                let start = self.try_add_point(second.position)?;
                let end = self.try_add_point(first.position)?;

                self.restructure(curve, Entity::Arc { center, start, end }, &[], |_| true)?;
                self.join(start, &second, curve)?;
                self.join(end, &first, curve)?;
                Trimmed::Opened
            }

            (Entity::Arc { center, start, end }, None, Some(cut)) => {
                let kept = self.try_add_point(cut.position)?;
                let arc = Entity::Arc {
                    center,
                    start: kept,
                    end,
                };

                self.restructure(curve, arc, &[], keeps_sweep)?;
                self.join(kept, &cut, curve)?;
                self.drop_if_unused(start)?;
                Trimmed::Shortened
            }

            (Entity::Arc { center, start, end }, Some(cut), None) => {
                let kept = self.try_add_point(cut.position)?;
                let arc = Entity::Arc {
                    center,
                    start,
                    end: kept,
                };

                self.restructure(curve, arc, &[], keeps_sweep)?;
                self.join(kept, &cut, curve)?;
                self.drop_if_unused(end)?;
                Trimmed::Shortened
            }

            (Entity::Arc { center, start, end }, Some(first), Some(second)) => {
                let near_end = self.try_add_point(first.position)?;
                let far_start = self.try_add_point(second.position)?;
                let center_at = self.point(center).ok_or(SketchError::NotAPoint(center))?;
                let moved = self.far_constraints(curve, start, end);
                let moved_ids: Vec<ConstraintId> = moved.iter().map(|(id, _)| *id).collect();
                let arc = Entity::Arc {
                    center,
                    start,
                    end: near_end,
                };

                let far_midpoints =
                    self.restructure_leaving(curve, arc, &moved_ids, keeps_sweep)?;
                let split_center = self.try_add_point(center_at)?;
                let split = self.add_piece(
                    curve,
                    Entity::Arc {
                        center: split_center,
                        start: far_start,
                        end,
                    },
                )?;

                self.move_constraints(moved, curve, split)?;
                self.settle_midpoints(&[split], far_midpoints)?;
                self.add_constraint(Constraint::Concentric(curve, split))?;
                self.add_constraint(Constraint::Equal(curve, split))?;
                self.join(near_end, &first, curve)?;
                self.join(far_start, &second, curve)?;
                Trimmed::Split { piece: split }
            }

            (
                Entity::Ellipse {
                    center,
                    major,
                    minor_radius,
                },
                Some(first),
                Some(second),
            ) => {
                let start = self.try_add_point(second.position)?;
                let end = self.try_add_point(first.position)?;

                let arc = Entity::EllipticalArc {
                    center,
                    major,
                    minor_radius,
                    start,
                    end,
                };

                self.restructure(curve, arc, &[], |_| true)?;
                self.join(start, &second, curve)?;
                self.join(end, &first, curve)?;
                Trimmed::Opened
            }

            (
                Entity::EllipticalArc {
                    center,
                    major,
                    minor_radius,
                    start,
                    end,
                },
                None,
                Some(cut),
            ) => {
                let kept = self.try_add_point(cut.position)?;
                let arc = Entity::EllipticalArc {
                    center,
                    major,
                    minor_radius,
                    start: kept,
                    end,
                };

                self.restructure(curve, arc, &[], keeps_sweep)?;
                self.join(kept, &cut, curve)?;
                self.drop_if_unused(start)?;
                Trimmed::Shortened
            }

            (
                Entity::EllipticalArc {
                    center,
                    major,
                    minor_radius,
                    start,
                    end,
                },
                Some(cut),
                None,
            ) => {
                let kept = self.try_add_point(cut.position)?;
                let arc = Entity::EllipticalArc {
                    center,
                    major,
                    minor_radius,
                    start,
                    end: kept,
                };

                self.restructure(curve, arc, &[], keeps_sweep)?;
                self.join(kept, &cut, curve)?;
                self.drop_if_unused(end)?;
                Trimmed::Shortened
            }

            (
                Entity::EllipticalArc {
                    center,
                    major,
                    minor_radius,
                    start,
                    end,
                },
                Some(first),
                Some(second),
            ) => {
                let near_end = self.try_add_point(first.position)?;
                let far_start = self.try_add_point(second.position)?;
                let moved = self.far_constraints(curve, start, end);
                let moved_ids: Vec<ConstraintId> = moved.iter().map(|(id, _)| *id).collect();
                let arc = Entity::EllipticalArc {
                    center,
                    major,
                    minor_radius,
                    start,
                    end: near_end,
                };

                self.restructure(curve, arc, &moved_ids, keeps_sweep)?;

                let split = self.add_piece(
                    curve,
                    Entity::EllipticalArc {
                        center,
                        major,
                        minor_radius,
                        start: far_start,
                        end,
                    },
                )?;

                self.move_constraints(moved, curve, split)?;
                self.add_constraint(Constraint::Equal(curve, split))?;
                self.join(near_end, &first, curve)?;
                self.join(far_start, &second, curve)?;
                Trimmed::Split { piece: split }
            }

            (
                Entity::Line { .. }
                | Entity::Circle { .. }
                | Entity::Arc { .. }
                | Entity::Ellipse { .. }
                | Entity::EllipticalArc { .. },
                None,
                None,
            )
            | (Entity::Circle { .. } | Entity::Ellipse { .. }, _, _) => {
                self.delete_curve(curve)?;
                Trimmed::Deleted
            }

            (Entity::Point(_) | Entity::Spline { .. }, _, _) => {
                return Err(SketchError::WrongKind {
                    entity: curve,
                    found: self.entity_label(curve),
                    needed: "a line, a circle, an arc or an ellipse",
                });
            }
        })
    }

    pub(crate) fn restructure(
        &mut self,
        curve: EntityId,
        entity: Entity,
        moved: &[ConstraintId],
        keeps: impl Fn(&Constraint) -> bool,
    ) -> Result<(), SketchError> {
        self.restructure_leaving(curve, entity, moved, keeps)?;
        Ok(())
    }

    pub(crate) fn restructure_leaving(
        &mut self,
        curve: EntityId,
        entity: Entity,
        moved: &[ConstraintId],
        keeps: impl Fn(&Constraint) -> bool,
    ) -> Result<Vec<MidpointOn>, SketchError> {
        let construction = self.is_construction(curve);
        let split_from = self.split_from(curve);
        let mut kept = Vec::new();
        let mut midpoints = Vec::new();

        for id in self.constraints_using(curve) {
            let detached = self.detach_constraint(id)?;

            if moved.contains(&id) {
                continue;
            }
            if keeps(&detached.constraint) {
                kept.push((id, detached));
            } else if let Some(midpoint) = MidpointOn::of(id, &detached, curve) {
                midpoints.push(midpoint);
            }
        }

        self.remove_unused_entity(curve)?;
        self.insert_entity(curve, entity)?;

        if construction {
            self.set_construction(curve, true)?;
        }

        self.set_split_from(curve, split_from)?;

        for (id, detached) in kept {
            self.attach_constraint(id, detached)?;
        }
        self.settle_midpoints(&[curve], midpoints)
    }

    pub(crate) fn drop_length_dimensions(
        &mut self,
        a: EntityId,
        b: EntityId,
    ) -> Result<(), SketchError> {
        let at_a = self.joined_points(a);
        let at_b = self.joined_points(b);

        let between: BTreeSet<ConstraintId> = at_a
            .iter()
            .flat_map(|point| self.constraints_using(*point))
            .filter(|id| match self.constraint(*id) {
                Some(
                    Constraint::Distance { from, to, .. }
                    | Constraint::HorizontalDistance { from, to, .. }
                    | Constraint::VerticalDistance { from, to, .. },
                ) => {
                    (at_a.contains(from) && at_b.contains(to))
                        || (at_b.contains(from) && at_a.contains(to))
                }

                _ => false,
            })
            .collect();

        for id in between {
            self.remove_constraint(id)?;
        }
        Ok(())
    }

    fn joined_points(&self, point: EntityId) -> BTreeSet<EntityId> {
        let mut joined = BTreeSet::from([point]);
        let mut pending = vec![point];

        while let Some(current) = pending.pop() {
            for id in self.constraints_using(current) {
                let Some(Constraint::Coincident(first, second)) = self.constraint(id) else {
                    continue;
                };

                for other in [*first, *second] {
                    let is_point = matches!(self.entity(other), Some(Entity::Point(_)));

                    if is_point && joined.insert(other) {
                        pending.push(other);
                    }
                }
            }
        }
        joined
    }

    pub(crate) fn add_piece(
        &mut self,
        curve: EntityId,
        entity: Entity,
    ) -> Result<EntityId, SketchError> {
        let piece = EntityId::from_raw(self.next_id());

        self.insert_entity(piece, entity)?;

        if self.is_construction(curve) {
            self.set_construction(piece, true)?;
        }

        let original = self.split_from(curve).unwrap_or(curve);

        self.set_split_from(piece, Some(original))?;
        Ok(piece)
    }

    pub(crate) fn move_constraints(
        &mut self,
        moved: Vec<(ConstraintId, DetachedConstraint)>,
        from: EntityId,
        to: EntityId,
    ) -> Result<(), SketchError> {
        for (id, detached) in moved {
            self.attach_constraint(id, detached.with_entity_replaced(from, to))?;
        }
        Ok(())
    }

    pub(crate) fn far_constraints(
        &self,
        curve: EntityId,
        near: EntityId,
        far: EntityId,
    ) -> Vec<(ConstraintId, DetachedConstraint)> {
        self.constraints_using(curve)
            .into_iter()
            .filter_map(|id| Some((id, self.copy_constraint(id)?)))
            .filter(|(_, detached)| {
                let other = match &detached.constraint {
                    Constraint::Tangent(a, b)
                    | Constraint::Curvature(a, b)
                    | Constraint::Parallel(a, b)
                    | Constraint::Perpendicular(a, b)
                    | Constraint::Angle { from: a, to: b, .. } => {
                        if *a == curve {
                            *b
                        } else {
                            *a
                        }
                    }

                    _ => return false,
                };
                self.joined(far, other) && !self.joined(near, other)
            })
            .collect()
    }

    fn joined(&self, point: EntityId, other: EntityId) -> bool {
        let points = self.entity(other).map(Entity::points).unwrap_or_default();

        if points.contains(&point) {
            return true;
        }

        let touches = |candidate: EntityId| candidate == other || points.contains(&candidate);
        self.constraints_using(point)
            .into_iter()
            .any(|id| match self.constraint(id) {
                Some(Constraint::Coincident(a, b)) => {
                    (*a == point && touches(*b)) || (*b == point && touches(*a))
                }

                _ => false,
            })
    }

    fn join(&mut self, end: EntityId, cut: &Cut, trimmed: EntityId) -> Result<(), SketchError> {
        let joint = match cut.point {
            Some(point) if self.entity(point).is_some() => Joint::Point(point),
            _ => Joint::Curve(cut.cutter),
        };
        self.attach(end, joint, trimmed)
    }

    fn attach(&mut self, end: EntityId, joint: Joint, curve: EntityId) -> Result<(), SketchError> {
        match joint {
            Joint::Point(point) => {
                let implied: Vec<ConstraintId> = self
                    .constraints_using(point)
                    .into_iter()
                    .filter(|id| {
                        matches!(
                            self.constraint(*id),
                            Some(Constraint::Coincident(a, b))
                                if (*a == point && *b == curve) || (*b == point && *a == curve)
                        )
                    })
                    .collect();

                for id in implied {
                    self.remove_constraint(id)?;
                }

                self.add_constraint(Constraint::Coincident(end, point))?;
            }

            Joint::Curve(cutter) => {
                self.add_constraint(Constraint::Coincident(end, cutter))?;
            }
        }
        Ok(())
    }

    pub(crate) fn drop_if_unused(&mut self, point: EntityId) -> Result<(), SketchError> {
        if self.entity(point).is_none() || !self.entities_using(point).is_empty() {
            return Ok(());
        }

        for id in self.constraints_using(point) {
            self.remove_constraint(id)?;
        }

        self.remove_unused_entity(point)?;
        Ok(())
    }

    fn delete_curve(&mut self, curve: EntityId) -> Result<(), SketchError> {
        for id in self.constraints_using(curve) {
            self.remove_constraint(id)?;
        }

        let removed = self.remove_unused_entity(curve)?;
        let mut points = removed.points();

        points.dedup();

        for point in points {
            self.drop_if_unused(point)?;
        }
        Ok(())
    }

    pub(crate) fn check_free_end(&self, curve: EntityId, end: EntityId) -> Result<(), ExtendError> {
        let label = || self.entity_label(curve);

        if let Some(other) = self
            .entities_using(end)
            .into_iter()
            .find(|user| *user != curve)
        {
            return Err(ExtendError::Joined {
                entity: curve,
                label: label(),
                other: self.entity_label(other),
            });
        }

        for id in self.active_constraints_using(end) {
            match self.constraint(id) {
                Some(Constraint::Fix { .. }) => {
                    return Err(ExtendError::Fixed {
                        entity: curve,
                        label: label(),
                    });
                }

                Some(Constraint::Coincident(a, b)) => {
                    let other = if *a == end { *b } else { *a };
                    let other_is_point = other == EntityId::ORIGIN
                        || matches!(self.entity(other), Some(Entity::Point(_)));

                    if other_is_point {
                        let owner = self
                            .entities()
                            .find(|(_, entity)| entity.points().contains(&other))
                            .map_or(other, |(owner, _)| owner);

                        return Err(ExtendError::Joined {
                            entity: curve,
                            label: label(),
                            other: self.entity_label(owner),
                        });
                    }
                }

                Some(_) => return Err(self.held_end(curve, id)),
                None => {}
            }
        }
        Ok(())
    }

    fn held_end(&self, curve: EntityId, held_by: ConstraintId) -> ExtendError {
        ExtendError::Held {
            entity: curve,
            label: self.entity_label(curve),
            constraint: self.describe_constraint(held_by),
        }
    }

    fn reach_straight(
        &self,
        curve: EntityId,
        from: Point2,
        direction: Vector2,
    ) -> Option<(Point2, EntityId, Reach)> {
        let carrier = Carrier::Line {
            through: from,
            direction,
        };
        let reach = from.x.abs().max(from.y.abs()).max(1.0);
        self.cutters(curve)
            .flat_map(|(target, shape)| {
                let tolerance = TOLERANCE * reach.max(shape.extent());
                shape
                    .crossings(carrier, tolerance)
                    .into_iter()
                    .map(move |point| (point, target, tolerance))
            })
            .map(|(point, target, tolerance)| ((point - from).dot(direction), target, tolerance))
            .filter(|(along, _, tolerance)| *along > *tolerance)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(along, target, _)| (from + direction * along, target, Reach::Straight))
    }

    fn reach_around(
        &self,
        curve: EntityId,
        arc: ArcGeometry,
        at_end: bool,
    ) -> Option<(Point2, EntityId, Reach)> {
        let carrier = Carrier::Circle {
            center: arc.center,
            radius: arc.radius,
        };
        let course = Course::Arc(arc);
        let room = TAU - arc.sweep;
        self.cutters(curve)
            .flat_map(|(target, shape)| {
                let tolerance = TOLERANCE * course.extent().max(shape.extent());
                let slack = course.slack(tolerance);
                shape
                    .crossings(carrier, tolerance)
                    .into_iter()
                    .map(move |point| (point, target, slack))
            })
            .filter_map(|(point, target, slack)| {
                let angle = direction_angle(point - arc.center);
                let turn = if at_end {
                    (angle - arc.end_angle()).rem_euclid(TAU)
                } else {
                    (arc.start_angle - angle).rem_euclid(TAU)
                };
                (turn > slack && turn < room - slack).then_some((turn, target))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(turn, target)| {
                let (start_angle, angle) = if at_end {
                    (arc.end_angle(), arc.end_angle() + turn)
                } else {
                    (arc.start_angle - turn, arc.start_angle - turn)
                };
                let reached = ArcGeometry {
                    start_angle,
                    sweep: turn,
                    ..arc
                };
                (arc.point_at(angle), target, Reach::Around(reached))
            })
    }

    fn reach_around_ellipse(
        &self,
        curve: EntityId,
        ellipse: EllipseGeometry,
        at_end: bool,
    ) -> Option<(Point2, EntityId, Reach)> {
        let course = Course::Ellipse(ellipse);
        let room = TAU - ellipse.sweep;
        self.cutters(curve)
            .flat_map(|(target, cutter)| {
                let tolerance = TOLERANCE * course.extent().max(cutter.extent());
                let slack = course.slack(tolerance);
                cutter
                    .ellipse_cut_positions(&ellipse, tolerance)
                    .into_iter()
                    .map(move |point| (point, target, slack))
            })
            .filter_map(|(point, target, slack)| {
                let angle = ellipse.parameter_of(point);
                let turn = if at_end {
                    (angle - ellipse.end()).rem_euclid(TAU)
                } else {
                    (ellipse.start - angle).rem_euclid(TAU)
                };
                (turn > slack && turn < room - slack).then_some((turn, target))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(turn, target)| {
                let start = if at_end {
                    ellipse.end()
                } else {
                    ellipse.start - turn
                };
                let reached = EllipseGeometry {
                    start,
                    sweep: turn,
                    ..ellipse
                };
                let angle = if at_end { start + turn } else { start };
                (
                    ellipse.point_at(angle),
                    target,
                    Reach::AroundEllipse(reached),
                )
            })
    }

    fn end_point_at(&self, curve: EntityId, position: Point2) -> Option<EntityId> {
        let shape = self.shape_of(curve)?;
        let tolerance = TOLERANCE * shape.extent().max(1.0);
        end_point_near(self, curve, &shape, position, tolerance)
    }

    fn apply_extension(&mut self, extension: &Extension) -> Result<(), SketchError> {
        let curve = extension.curve;

        for id in self.constraints_using(extension.end) {
            self.remove_constraint(id)?;
        }

        let keeps: fn(&Constraint) -> bool = match self.entity(curve) {
            Some(Entity::Line { .. }) => keeps_length,
            Some(Entity::Spline { .. }) => keeps_spline_shape,
            _ => keeps_sweep,
        };
        let changed: Vec<ConstraintId> = self
            .constraints_using(curve)
            .into_iter()
            .filter(|id| self.constraint(*id).is_some_and(|c| !keeps(c)))
            .collect();
        let mut midpoints = Vec::new();

        for id in changed {
            let detached = self.detach_constraint(id)?;

            if let Some(midpoint) = MidpointOn::of(id, &detached, curve) {
                midpoints.push(midpoint);
            }
        }

        self.replace_entity(extension.end, Entity::Point(extension.to))?;

        if let Reach::Spline { shape, .. } = &extension.reach {
            self.extend_spline(curve, shape)?;
        }

        let joint = match extension.target_point {
            Some(point) => Joint::Point(point),
            None => Joint::Curve(extension.target),
        };

        self.attach(extension.end, joint, curve)?;
        self.settle_midpoints(&[curve], midpoints)?;
        Ok(())
    }
}

pub(crate) fn keeps_length(constraint: &Constraint) -> bool {
    !matches!(
        constraint,
        Constraint::Midpoint { .. } | Constraint::Equal(..)
    ) && !constraint.follows_a_middle()
}

fn keeps_spline_shape(constraint: &Constraint) -> bool {
    !matches!(constraint, Constraint::Equal(..) | Constraint::Rho { .. })
}

pub(crate) fn keeps_sweep(constraint: &Constraint) -> bool {
    !matches!(
        constraint,
        Constraint::Midpoint { .. }
            | Constraint::ArcLength { .. }
            | Constraint::Sweep { .. }
            | Constraint::Angle { .. }
    ) && !constraint.follows_a_middle()
}

fn overlap_ends(course: &Course, cutter: &Shape, tolerance: f64) -> Option<Vec<Point2>> {
    match (course, cutter) {
        (
            Course::Line { start, end },
            Shape::Segment {
                start: from,
                end: to,
            },
        ) => {
            let direction = (*end - *start).try_normalize()?;
            let on_line = |point: &Point2| direction.perp_dot(*point - *start).abs() <= tolerance;
            (on_line(from) && on_line(to)).then(|| vec![*from, *to])
        }

        (
            Course::Circle { center, radius },
            Shape::Circle {
                center: other,
                radius: size,
            },
        ) => same_circle(*center, *radius, *other, *size, tolerance).then(Vec::new),

        (Course::Arc(arc), Shape::Circle { center, radius }) => {
            same_circle(arc.center, arc.radius, *center, *radius, tolerance).then(Vec::new)
        }

        (Course::Circle { center, radius }, Shape::Arc(arc)) => {
            same_circle(*center, *radius, arc.center, arc.radius, tolerance).then(|| arc_ends(arc))
        }

        (Course::Arc(own), Shape::Arc(arc)) => {
            same_circle(own.center, own.radius, arc.center, arc.radius, tolerance)
                .then(|| arc_ends(arc))
        }

        _ => None,
    }
}

fn arc_ends(arc: &ArcGeometry) -> Vec<Point2> {
    vec![arc.point_at(arc.start_angle), arc.point_at(arc.end_angle())]
}

pub(crate) fn same_ellipse(own: &EllipseGeometry, other: &EllipseGeometry, tolerance: f64) -> bool {
    let axis_matches = own.major.distance(other.major) <= tolerance
        || own.major.distance(-other.major) <= tolerance;
    own.center.distance(other.center) <= tolerance
        && axis_matches
        && (own.minor_radius - other.minor_radius).abs() <= tolerance
}

fn same_circle(center: Point2, radius: f64, other: Point2, size: f64, tolerance: f64) -> bool {
    center.distance(other) <= tolerance && (radius - size).abs() <= tolerance
}

fn end_point_near(
    sketch: &Sketch,
    curve: EntityId,
    shape: &Shape,
    position: Point2,
    tolerance: f64,
) -> Option<EntityId> {
    let (start_at, end_at) = shape.ends()?;
    let (start, end) = match sketch.entity(curve)? {
        Entity::Line { start, end }
        | Entity::Arc { start, end, .. }
        | Entity::EllipticalArc { start, end, .. } => (*start, *end),
        spline @ Entity::Spline { .. } => spline.spline_ends()?,
        Entity::Point(_) | Entity::Circle { .. } | Entity::Ellipse { .. } => return None,
    };
    if start_at.distance(position) <= tolerance {
        Some(start)
    } else if end_at.distance(position) <= tolerance {
        Some(end)
    } else {
        None
    }
}

#[cfg(test)]
mod tests;
