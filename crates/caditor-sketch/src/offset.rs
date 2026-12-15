use std::{
    collections::BTreeSet,
    f64::consts::{PI, TAU},
};

use caditor_expression::Expression;
use caditor_geometry::{Point2, Vector2, larger};

use crate::{
    constraint::Constraint,
    curve::{ArcGeometry, Faceting, direction_angle},
    entity::{Entity, SplineKind},
    id::EntityId,
    intersect::{self, Carrier, Shape},
    offset::around::Around,
    sketch::{Sketch, SketchError},
    target::PointTarget,
};

const TOLERANCE: f64 = 1e-7;
const SMOOTH_ANGLE: f64 = 1e-6;
const COLLAPSE_FRACTION: f64 = 1e-6;
const SIDE_SEGMENT_ANGLE: f64 = PI / 90.0;

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum OffsetError {
    #[error("select the lines, arcs or circles to offset")]
    NothingSelected,
    #[error(
        "{label} can only be offset on its own or beside curves it does not touch: its offset is \
         a spline, which does not join a chain"
    )]
    NotInChain { entity: EntityId, label: String },
    #[error("{label} has no length to offset")]
    NoLength { entity: EntityId, label: String },
    #[error(
        "three or more of the selected curves meet at one point; select chains that do not branch"
    )]
    Branches,
    #[error("the selected curves form {count} separate chains; offset one chain at a time")]
    SeveralChains { count: usize },
    #[error("the distance must be greater than zero")]
    NotPositive,
    #[error("offsetting {label} this far would shrink it to nothing")]
    Collapses { entity: EntityId, label: String },
    #[error("offsetting this far leaves nothing of {label}")]
    UsedUp { entity: EntityId, label: String },
    #[error("the offsets of {first} and {second} would not meet at their corner")]
    Apart { first: String, second: String },
    #[error("the offset would cross itself at this distance")]
    CrossesItself,
    #[error(
        "the ends of {label}'s offsets cannot be closed: they are splines that do not follow it; \
         offset it to one side at a time"
    )]
    CapsOnSpline { entity: EntityId, label: String },
    #[error(transparent)]
    Edit(SketchError),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

impl Side {
    pub fn other(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }

    pub(crate) fn sign(self) -> f64 {
        match self {
            Self::Left => 1.0,
            Self::Right => -1.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caps {
    Round,
    Flat,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ChainEnd {
    Start,
    End,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Course {
    Line {
        start: Point2,
        end: Point2,
    },
    Arc {
        center: Point2,
        radius: f64,
        from: f64,
        sweep: f64,
    },
    Circle {
        center: Point2,
        radius: f64,
    },
}

impl Course {
    fn start(&self) -> Point2 {
        match *self {
            Self::Line { start, .. } => start,
            Self::Arc {
                center,
                radius,
                from,
                ..
            } => center + Vector2::from_angle(from) * radius,
            Self::Circle { center, radius } => center + Vector2::X * radius,
        }
    }

    fn end(&self) -> Point2 {
        match *self {
            Self::Line { end, .. } => end,
            Self::Arc {
                center,
                radius,
                from,
                sweep,
            } => center + Vector2::from_angle(from + sweep) * radius,
            Self::Circle { .. } => self.start(),
        }
    }

    fn start_tangent(&self) -> Vector2 {
        match *self {
            Self::Line { start, end } => (end - start).normalize_or_zero(),
            Self::Arc { from, sweep, .. } => Vector2::from_angle(from).perp() * sweep.signum(),
            Self::Circle { .. } => Vector2::Y,
        }
    }

    fn end_tangent(&self) -> Vector2 {
        match *self {
            Self::Line { .. } | Self::Circle { .. } => self.start_tangent(),

            Self::Arc { from, sweep, .. } => {
                Vector2::from_angle(from + sweep).perp() * sweep.signum()
            }
        }
    }

    fn center(&self) -> Option<Point2> {
        match *self {
            Self::Line { .. } => None,
            Self::Arc { center, .. } | Self::Circle { center, .. } => Some(center),
        }
    }

    fn is_line(&self) -> bool {
        matches!(self, Self::Line { .. })
    }

    fn offset(&self, by: f64) -> Option<Self> {
        let shrunk = |radius: f64, towards_center: f64| {
            let offset = radius - towards_center;
            (offset > radius * COLLAPSE_FRACTION).then_some(offset)
        };
        match *self {
            Self::Line { start, end } => {
                let normal = self.start_tangent().perp() * by;
                Some(Self::Line {
                    start: start + normal,
                    end: end + normal,
                })
            }

            Self::Arc {
                center,
                radius,
                from,
                sweep,
            } => Some(Self::Arc {
                center,
                radius: shrunk(radius, by * sweep.signum())?,
                from,
                sweep,
            }),
            Self::Circle { center, radius } => Some(Self::Circle {
                center,
                radius: shrunk(radius, by)?,
            }),
        }
    }

    fn reversed(self) -> Self {
        match self {
            Self::Line { start, end } => Self::Line {
                start: end,
                end: start,
            },
            Self::Arc {
                center,
                radius,
                from,
                sweep,
            } => Self::Arc {
                center,
                radius,
                from: from + sweep,
                sweep: -sweep,
            },
            Self::Circle { .. } => self,
        }
    }

    fn with_start(self, point: Point2) -> Self {
        match self {
            Self::Line { end, .. } => Self::Line { start: point, end },

            Self::Arc {
                center,
                radius,
                from,
                sweep,
            } => {
                let moved = from + wrapped(direction_angle(point - center) - from);
                Self::Arc {
                    center,
                    radius,
                    from: moved,
                    sweep: from + sweep - moved,
                }
            }

            Self::Circle { .. } => self,
        }
    }

    fn with_end(self, point: Point2) -> Self {
        match self {
            Self::Line { start, .. } => Self::Line { start, end: point },

            Self::Arc {
                center,
                radius,
                from,
                sweep,
            } => {
                let end = from + sweep;
                let moved = end + wrapped(direction_angle(point - center) - end);
                Self::Arc {
                    center,
                    radius,
                    from,
                    sweep: moved - from,
                }
            }

            Self::Circle { .. } => self,
        }
    }

    fn run_along(&self, untrimmed: &Self) -> f64 {
        match (*self, *untrimmed) {
            (Self::Line { start, end }, Self::Line { .. }) => {
                (end - start).dot(untrimmed.start_tangent())
            }

            (Self::Arc { radius, sweep, .. }, Self::Arc { sweep: whole, .. }) => {
                sweep * whole.signum() * radius
            }

            _ => f64::INFINITY,
        }
    }

    fn carrier(&self) -> Option<Carrier> {
        match *self {
            Self::Line { start, end } => Some(Carrier::Line {
                through: start,
                direction: (end - start).try_normalize()?,
            }),

            Self::Arc { center, radius, .. } | Self::Circle { center, radius } => {
                Some(Carrier::Circle { center, radius })
            }
        }
    }

    fn arc_geometry(&self) -> Option<ArcGeometry> {
        match *self {
            Self::Arc {
                center,
                radius,
                from,
                sweep,
            } => Some(if sweep >= 0.0 {
                ArcGeometry {
                    center,
                    radius,
                    start_angle: from,
                    sweep,
                }
            } else {
                ArcGeometry {
                    center,
                    radius,
                    start_angle: from + sweep,
                    sweep: -sweep,
                }
            }),
            Self::Line { .. } | Self::Circle { .. } => None,
        }
    }

    fn shape(&self) -> Shape {
        match *self {
            Self::Line { start, end } => Shape::Segment { start, end },
            Self::Circle { center, radius } => Shape::Circle { center, radius },
            Self::Arc { center, radius, .. } => match self.arc_geometry() {
                Some(arc) => Shape::Arc(arc),
                None => Shape::Circle { center, radius },
            },
        }
    }

    fn contains(&self, point: Point2, tolerance: f64) -> bool {
        match *self {
            Self::Line { start, end } => {
                let edge = end - start;
                let length = edge.length();

                if length <= 0.0 {
                    return false;
                }

                let along = (point - start).dot(edge) / (length * length);
                let slack = tolerance / length;
                along >= -slack && along <= 1.0 + slack
            }

            Self::Arc { .. } => self
                .arc_geometry()
                .is_some_and(|arc| intersect::on_arc(&arc, point, tolerance)),
            Self::Circle { .. } => true,
        }
    }

    fn closest(&self, point: Point2) -> Point2 {
        match *self {
            Self::Line { start, end } => intersect::closest_on_segment(start, end, point),

            Self::Circle { center, radius } => {
                center + (point - center).try_normalize().unwrap_or(Vector2::X) * radius
            }

            Self::Arc { center, radius, .. } => {
                let on_circle =
                    center + (point - center).try_normalize().unwrap_or(Vector2::X) * radius;

                if self.contains(on_circle, 0.0) {
                    return on_circle;
                }

                let (start, end) = (self.start(), self.end());
                if start.distance(point) <= end.distance(point) {
                    start
                } else {
                    end
                }
            }
        }
    }

    fn tangent_at(&self, point: Point2) -> Vector2 {
        match *self {
            Self::Line { .. } => self.start_tangent(),

            Self::Arc { center, sweep, .. } => {
                (point - center).normalize_or_zero().perp() * sweep.signum()
            }

            Self::Circle { center, .. } => (point - center).normalize_or_zero().perp(),
        }
    }

    fn points(&self, max_segment_angle: f64) -> Vec<Point2> {
        match *self {
            Self::Line { start, end } => vec![start, end],

            Self::Circle { center, radius } => {
                ArcGeometry::full_circle(center, radius).polyline(max_segment_angle)
            }

            Self::Arc {
                center,
                radius,
                from,
                sweep,
            } => {
                let segments = (sweep.abs() / max_segment_angle.max(1e-3)).ceil().max(1.0) as usize;
                (0..=segments)
                    .map(|index| {
                        let angle = from + sweep * index as f64 / segments as f64;
                        center + Vector2::from_angle(angle) * radius
                    })
                    .collect()
            }
        }
    }

    fn faceted(&self, faceting: Faceting) -> Vec<Point2> {
        match *self {
            Self::Line { start, end } => vec![start, end],

            Self::Circle { center, radius } => {
                ArcGeometry::full_circle(center, radius).faceted(faceting)
            }

            Self::Arc { .. } => self
                .arc_geometry()
                .map(|arc| arc.faceted(faceting))
                .unwrap_or_default(),
        }
    }

    fn bounds(&self) -> (Point2, Point2) {
        match *self {
            Self::Line { start, end } => (start.min(end), start.max(end)),
            Self::Arc { center, radius, .. } | Self::Circle { center, radius } => (
                center - Vector2::splat(radius),
                center + Vector2::splat(radius),
            ),
        }
    }

    fn extent(&self) -> f64 {
        let (low, high) = self.bounds();
        low.abs().max(high.abs()).max_element().max(1.0)
    }
}

fn wrapped(angle: f64) -> f64 {
    (angle + PI).rem_euclid(TAU) - PI
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Element {
    curve: EntityId,
    start: EntityId,
    end: EntityId,
    center: Option<EntityId>,
    course: Course,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Chain {
    elements: Vec<Element>,
    labels: Vec<String>,
    closed: bool,
    around: Option<Around>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Made {
    Offset(usize),
    Corner(usize),
    Cap(ChainEnd),
    Step(Step),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Step {
    before: usize,
    after: usize,
    outer: Neighbour,
}

impl Step {
    fn corner(self, elements: &[Element]) -> Option<(EntityId, &Element)> {
        match self.outer {
            Neighbour::Before => elements
                .get(self.before)
                .map(|element| (element.end, element)),
            Neighbour::After => elements
                .get(self.after)
                .map(|element| (element.start, element)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Neighbour {
    Before,
    After,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Joint {
    Sharp,
    Tangent,
    Concentric,
    Straight,
}

impl Joint {
    fn carries_distance(self) -> bool {
        matches!(self, Self::Tangent | Self::Concentric | Self::Straight)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Part {
    made: Made,
    course: Course,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Outline {
    parts: Vec<Part>,
    joints: Vec<Joint>,
    closed: bool,
    fitted: Option<Vec<Point2>>,
}

impl Outline {
    fn held_start(&self) -> usize {
        let Some(closing) = self.joints.last().filter(|_| self.closed) else {
            return 0;
        };
        let sharp = self.joints.iter().position(|joint| *joint == Joint::Sharp);
        let held = match sharp {
            Some(_) if *closing == Joint::Sharp => return 0,
            Some(sharp) => sharp,
            None if *closing != Joint::Straight => return 0,
            None => match self
                .joints
                .iter()
                .position(|joint| *joint != Joint::Straight)
            {
                Some(held) => held,
                None => return 0,
            },
        };

        (held + 1) % self.parts.len().max(1)
    }

    fn started_at(&self, first: usize) -> Self {
        let mut parts = self.parts.clone();
        let mut joints = self.joints.clone();

        if first < parts.len() && first < joints.len() {
            parts.rotate_left(first);
            joints.rotate_left(first);
        }
        Self {
            parts,
            joints,
            ..self.clone()
        }
    }

    pub fn faceted(&self, faceting: Faceting) -> Vec<Vec<Point2>> {
        if let Some(points) = &self.fitted {
            return SplineKind::fit(self.closed)
                .curve(points)
                .map(|curve| curve.faceted(faceting))
                .into_iter()
                .collect();
        }
        self.parts
            .iter()
            .map(|part| part.course.faceted(faceting))
            .collect()
    }

    pub fn curve_count(&self) -> usize {
        if self.fitted.is_some() {
            return 1;
        }
        self.parts.len()
    }
}

impl Chain {
    pub fn curves(&self) -> Vec<EntityId> {
        if let Some(around) = &self.around {
            return vec![around.curve];
        }
        self.elements.iter().map(|element| element.curve).collect()
    }

    pub fn is_closed(&self) -> bool {
        self.closed
    }

    pub fn follows(&self) -> bool {
        self.around.is_none()
    }

    pub fn distance_to(&self, point: Point2) -> f64 {
        if let Some(around) = &self.around {
            return around.distance_to(point);
        }
        self.elements
            .iter()
            .map(|element| element.course.closest(point).distance(point))
            .fold(f64::INFINITY, f64::min)
    }

    pub fn default_side(&self) -> Side {
        if self.closed && self.signed_area() > 0.0 {
            Side::Right
        } else {
            Side::Left
        }
    }

    pub fn side_of(&self, point: Point2) -> Side {
        if self.closed {
            let inside = self.winds_around(point);

            return if inside == (self.signed_area() > 0.0) {
                Side::Left
            } else {
                Side::Right
            };
        }

        if let Some(around) = &self.around {
            let (on, normal) = around.left_normal_near(point);

            return if (point - on).dot(normal) >= 0.0 {
                Side::Left
            } else {
                Side::Right
            };
        }

        let nearest = self
            .elements
            .iter()
            .enumerate()
            .map(|(index, element)| {
                let on = element.course.closest(point);
                (index, on, on.distance(point))
            })
            .min_by(|a, b| a.2.total_cmp(&b.2));
        let Some((index, on, _)) = nearest else {
            return Side::Left;
        };
        let Some(element) = self.elements.get(index) else {
            return Side::Left;
        };
        let course = element.course;
        let tolerance = TOLERANCE * course.extent();

        let normal = if on.distance(course.end()) <= tolerance
            && let Some(next) = self.elements.get(index + 1)
        {
            course.end_tangent().perp() + next.course.start_tangent().perp()
        } else if on.distance(course.start()) <= tolerance
            && let Some(previous) = index
                .checked_sub(1)
                .and_then(|previous| self.elements.get(previous))
        {
            course.start_tangent().perp() + previous.course.end_tangent().perp()
        } else {
            course.tangent_at(on).perp()
        };
        if (point - on).dot(normal) >= 0.0 {
            Side::Left
        } else {
            Side::Right
        }
    }

    fn outline_points(&self) -> Vec<Point2> {
        if let Some(around) = &self.around {
            return around.polyline(SIDE_SEGMENT_ANGLE);
        }

        let mut points = Vec::new();

        for element in &self.elements {
            let mut course = element.course.points(SIDE_SEGMENT_ANGLE);

            if !points.is_empty() && !course.is_empty() {
                course.remove(0);
            }

            points.extend(course);
        }
        points
    }

    fn signed_area(&self) -> f64 {
        let points = self.outline_points();
        let following = points.iter().skip(1).chain(points.first());
        points
            .iter()
            .zip(following)
            .map(|(a, b)| a.perp_dot(*b))
            .sum::<f64>()
            / 2.0
    }

    fn winds_around(&self, point: Point2) -> bool {
        let points = self.outline_points();
        let following = points.iter().skip(1).chain(points.first());
        let mut inside = false;

        for (a, b) in points.iter().zip(following) {
            if (a.y > point.y) != (b.y > point.y) {
                let crossing = a.x + (point.y - a.y) / (b.y - a.y) * (b.x - a.x);

                if point.x < crossing {
                    inside = !inside;
                }
            }
        }
        inside
    }

    fn label(&self, index: usize) -> String {
        self.labels.get(index).cloned().unwrap_or_default()
    }

    fn scale(&self) -> f64 {
        self.elements
            .iter()
            .map(|element| element.course.extent())
            .fold(1.0, larger)
    }

    pub fn outline(&self, side: Side, distance: f64) -> Result<Outline, OffsetError> {
        if let Some(around) = &self.around {
            let points = around.fit_points(&self.label(0), side, distance)?;

            return Ok(Outline {
                parts: Vec::new(),
                joints: Vec::new(),
                closed: self.closed,
                fitted: Some(points),
            });
        }

        if !(distance.is_finite() && distance > 0.0) {
            return Err(OffsetError::NotPositive);
        }

        let by = side.sign() * distance;
        let tolerance = TOLERANCE * self.scale().max(distance);
        let offsets: Vec<Option<Course>> = self
            .elements
            .iter()
            .map(|element| element.course.offset(by))
            .collect();
        let whole: Vec<Course> = self
            .elements
            .iter()
            .zip(&offsets)
            .map(|(element, offset)| offset.unwrap_or(element.course))
            .collect();

        let mut losses: Vec<Loss> = offsets
            .iter()
            .enumerate()
            .filter(|(_, offset)| offset.is_none())
            .map(|(element, _)| Loss {
                element,
                kind: LossKind::Vanished,
            })
            .collect();

        for _ in 0..=self.elements.len() {
            match self.settle(&whole, &losses, by, tolerance)? {
                Settled::Outline(outline) => {
                    if outline.crosses_itself(tolerance) {
                        return Err(OffsetError::CrossesItself);
                    }

                    return Ok(outline);
                }

                Settled::Closes(elements) => {
                    losses.extend(elements.into_iter().map(|element| Loss {
                        element,
                        kind: LossKind::UsedUp,
                    }))
                }
            }
        }
        Err(self.first_refusal(&losses))
    }

    fn refusal(&self, loss: Loss) -> OffsetError {
        let entity = self
            .elements
            .get(loss.element)
            .map_or(EntityId::ORIGIN, |element| element.curve);
        let label = self.label(loss.element);
        match loss.kind {
            LossKind::Vanished => OffsetError::Collapses { entity, label },
            LossKind::UsedUp => OffsetError::UsedUp { entity, label },
        }
    }

    fn first_refusal(&self, losses: &[Loss]) -> OffsetError {
        losses
            .first()
            .map_or(OffsetError::NothingSelected, |loss| self.refusal(*loss))
    }

    fn settle(
        &self,
        whole: &[Course],
        losses: &[Loss],
        by: f64,
        tolerance: f64,
    ) -> Result<Settled, OffsetError> {
        let count = self.elements.len();
        let loss_of = |element: usize| losses.iter().find(|loss| loss.element == element);
        let open_ends = if self.closed {
            Vec::new()
        } else {
            vec![0, count.saturating_sub(1)]
        };

        if let Some(loss) = open_ends.into_iter().find_map(loss_of) {
            return Err(self.refusal(*loss));
        }

        let kept: Vec<usize> = (0..count)
            .filter(|element| loss_of(*element).is_none())
            .collect();

        if kept.is_empty() || (count > 1 && kept.len() < 2) {
            return Err(self.first_refusal(losses));
        }

        let mut courses = whole.to_vec();
        let joint_count = if self.closed && kept.len() > 1 {
            kept.len()
        } else {
            kept.len() - 1
        };
        let mut junctions: Vec<Junction> = Vec::with_capacity(joint_count);

        for position in 0..joint_count {
            let (Some(&index), Some(&next)) =
                (kept.get(position), kept.get((position + 1) % kept.len()))
            else {
                return Err(self.first_refusal(losses));
            };

            let junction = if (index + 1) % count == next {
                self.join(&mut courses, index, next, by, tolerance)?
            } else {
                match self.bridge(whole, &mut courses, index, next, by, tolerance) {
                    Bridge::Meets(junction) => junction,
                    Bridge::Closes => return Ok(Settled::Closes(vec![index, next])),
                    Bridge::Apart => return Err(self.first_refusal(losses)),
                }
            };

            junctions.push(junction);
        }

        let stretches =
            stretches(&kept, &courses, &junctions).ok_or_else(|| self.first_refusal(losses))?;
        let used_up = stretches
            .iter()
            .filter_map(|stretch| {
                let first = stretch.elements.first()?;
                let run = stretch.course.run_along(whole.get(*first)?);
                (run <= tolerance).then_some((run, stretch))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));

        if let Some((_, stretch)) = used_up {
            return Ok(Settled::Closes(stretch.elements.clone()));
        }

        let mut parts = Vec::with_capacity(stretches.len() + joint_count);
        let mut joints = Vec::with_capacity(stretches.len() + joint_count);

        for stretch in &stretches {
            let (Some(&first), Some(&last)) = (stretch.elements.first(), stretch.elements.last())
            else {
                continue;
            };

            parts.push(Part {
                made: Made::Offset(first),
                course: stretch.course,
            });
            match stretch.after {
                Some(Junction::Round(corner)) => {
                    joints.push(Joint::Tangent);
                    parts.push(Part {
                        made: Made::Corner(last),
                        course: corner,
                    });
                    joints.push(Joint::Tangent);
                }

                Some(Junction::Step(step, course)) => {
                    joints.push(Joint::Sharp);
                    parts.push(Part {
                        made: Made::Step(step),
                        course,
                    });
                    joints.push(Joint::Sharp);
                }

                Some(Junction::Meet(joint)) => joints.push(joint),
                Some(Junction::Merge) | None => {}
            }
        }
        Ok(Settled::Outline(Outline {
            parts,
            joints,
            closed: self.closed && kept.len() > 1,
            fitted: None,
        }))
    }

    pub fn both_sides(&self, distance: f64, caps: Caps) -> Result<Vec<Outline>, OffsetError> {
        let sides = [
            self.outline(Side::Left, distance)?,
            self.outline(Side::Right, distance)?,
        ];

        if self.closed {
            return Ok(sides.into());
        }

        if let Some(around) = &self.around {
            return Err(OffsetError::CapsOnSpline {
                entity: around.curve,
                label: self.label(0),
            });
        }

        let [left, right] = sides;

        let capped = self.capped(left, right, distance, caps)?;
        let tolerance = TOLERANCE * self.scale().max(distance);

        if capped.crosses_itself(tolerance) {
            return Err(OffsetError::CrossesItself);
        }
        Ok(vec![capped])
    }

    fn end_point(&self, end: ChainEnd) -> Option<(EntityId, &Element)> {
        match end {
            ChainEnd::Start => self
                .elements
                .first()
                .map(|element| (element.start, element)),
            ChainEnd::End => self.elements.last().map(|element| (element.end, element)),
        }
    }

    fn capped(
        &self,
        left: Outline,
        right: Outline,
        distance: f64,
        caps: Caps,
    ) -> Result<Outline, OffsetError> {
        let (Some(first), Some(last)) = (self.elements.first(), self.elements.last()) else {
            return Err(OffsetError::NothingSelected);
        };
        let (Some(left_first), Some(left_last), Some(right_first), Some(right_last)) = (
            left.parts.first(),
            left.parts.last(),
            right.parts.first(),
            right.parts.last(),
        ) else {
            return Err(OffsetError::NothingSelected);
        };
        let cap = |end: ChainEnd, from: Point2, to: Point2, center: Point2| {
            let (course, joint) = match caps {
                Caps::Flat => (
                    Course::Line {
                        start: from,
                        end: to,
                    },
                    Joint::Sharp,
                ),
                Caps::Round => (
                    Course::Arc {
                        center,
                        radius: distance,
                        from: direction_angle(from - center),
                        sweep: -PI,
                    },
                    Joint::Tangent,
                ),
            };
            (
                Part {
                    made: Made::Cap(end),
                    course,
                },
                joint,
            )
        };

        let (end_cap, end_joint) = cap(
            ChainEnd::End,
            left_last.course.end(),
            right_last.course.end(),
            last.course.end(),
        );
        let (start_cap, start_joint) = cap(
            ChainEnd::Start,
            right_first.course.start(),
            left_first.course.start(),
            first.course.start(),
        );
        let mut parts = left.parts.clone();
        let mut joints = left.joints.clone();

        parts.push(end_cap);
        joints.extend([end_joint, end_joint]);
        parts.extend(right.parts.iter().rev().map(|part| Part {
            made: part.made,
            course: part.course.reversed(),
        }));
        joints.extend(right.joints.iter().rev().copied());
        parts.push(start_cap);
        joints.extend([start_joint, start_joint]);
        Ok(Outline {
            parts,
            joints,
            closed: true,
            fitted: None,
        })
    }

    fn join(
        &self,
        courses: &mut [Course],
        index: usize,
        next: usize,
        by: f64,
        tolerance: f64,
    ) -> Result<Junction, OffsetError> {
        let (Some(element), Some(following)) = (self.elements.get(index), self.elements.get(next))
        else {
            return Ok(Junction::Meet(Joint::Sharp));
        };
        let (Some(before), Some(after)) = (courses.get(index).copied(), courses.get(next).copied())
        else {
            return Ok(Junction::Meet(Joint::Sharp));
        };
        let leaving = element.course.end_tangent();
        let entering = following.course.start_tangent();

        let turn = leaving.perp_dot(entering);
        let along = leaving.dot(entering);
        let corner = element.course.end();

        if turn.abs() <= SMOOTH_ANGLE && along > 0.0 {
            meet_at(courses, index, next, before.end().midpoint(after.start()));

            let concentric = match (element.course.center(), following.course.center()) {
                (Some(a), Some(b)) => a.distance(b) <= tolerance,
                _ => false,
            };

            return Ok(Junction::Meet(if concentric {
                Joint::Concentric
            } else if before.is_line() && after.is_line() {
                Joint::Straight
            } else {
                Joint::Tangent
            }));
        }

        let convex = turn.abs() <= SMOOTH_ANGLE || by * turn < 0.0;

        if before.is_line() && after.is_line() && turn.abs() > SMOOTH_ANGLE {
            let crossing = before.start()
                + leaving * ((after.start() - before.start()).perp_dot(entering) / turn);

            meet_at(courses, index, next, crossing);
            return Ok(Junction::Meet(Joint::Sharp));
        }

        if convex {
            let from = direction_angle(before.end() - corner);
            let to = direction_angle(after.start() - corner);

            let sweep = if by > 0.0 {
                -(from - to).rem_euclid(TAU)
            } else {
                (to - from).rem_euclid(TAU)
            };

            return Ok(Junction::Round(Course::Arc {
                center: corner,
                radius: by.abs(),
                from,
                sweep,
            }));
        }

        let crossing =
            meeting_point(&before, &after, tolerance).ok_or_else(|| OffsetError::Apart {
                first: self.label(index),
                second: self.label(next),
            })?;

        meet_at(courses, index, next, crossing);
        Ok(Junction::Meet(Joint::Sharp))
    }

    fn bridge(
        &self,
        whole: &[Course],
        courses: &mut [Course],
        index: usize,
        next: usize,
        by: f64,
        tolerance: f64,
    ) -> Bridge {
        let (Some(before), Some(after)) = (whole.get(index).copied(), whole.get(next).copied())
        else {
            return Bridge::Apart;
        };

        if !(before.is_line() && after.is_line()) {
            return match meeting_point(&before, &after, tolerance) {
                Some(crossing) => {
                    meet_at(courses, index, next, crossing);
                    Bridge::Meets(Junction::Meet(Joint::Sharp))
                }

                None => Bridge::Apart,
            };
        }

        let leaving = before.end_tangent();
        let entering = after.start_tangent();

        let turn = leaving.perp_dot(entering);
        let across = after.start() - before.start();

        if turn.abs() > SMOOTH_ANGLE {
            let crossing = before.start() + leaving * (across.perp_dot(entering) / turn);

            meet_at(courses, index, next, crossing);
            return Bridge::Meets(Junction::Meet(Joint::Sharp));
        }

        let moved_toward = leaving.perp() * by.signum();

        if leaving.dot(entering) > 0.0 {
            if leaving.perp_dot(across).abs() <= tolerance {
                return Bridge::Meets(Junction::Merge);
            }

            let outer = if across.dot(moved_toward) < 0.0 {
                Neighbour::Before
            } else {
                Neighbour::After
            };

            return self.step(courses, (index, next), (before, after), outer, by.abs());
        }
        if across.dot(moved_toward) <= tolerance {
            Bridge::Closes
        } else {
            Bridge::Apart
        }
    }

    fn step(
        &self,
        courses: &mut [Course],
        (index, next): (usize, usize),
        (before, after): (Course, Course),
        outer: Neighbour,
        distance: f64,
    ) -> Bridge {
        let along = before.end_tangent();
        let step = Step {
            before: index,
            after: next,
            outer,
        };
        let Some((_, element)) = step.corner(&self.elements) else {
            return Bridge::Apart;
        };

        let through = match outer {
            Neighbour::Before => element.course.end() + along * distance,
            Neighbour::After => element.course.start() - along * distance,
        };
        let foot = |on: Course| on.start() + along * (through - on.start()).dot(along);
        let (top, bottom) = (foot(before), foot(after));

        if let Some(course) = courses.get_mut(index) {
            *course = course.with_end(top);
        }

        if let Some(course) = courses.get_mut(next) {
            *course = course.with_start(bottom);
        }
        Bridge::Meets(Junction::Step(
            step,
            Course::Line {
                start: top,
                end: bottom,
            },
        ))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Junction {
    Meet(Joint),
    Round(Course),
    Step(Step, Course),
    Merge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LossKind {
    Vanished,
    UsedUp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Loss {
    element: usize,
    kind: LossKind,
}

#[derive(Clone, Debug, PartialEq)]
enum Settled {
    Outline(Outline),
    Closes(Vec<usize>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Bridge {
    Meets(Junction),
    Closes,
    Apart,
}

#[derive(Clone, Debug, PartialEq)]
struct Stretch {
    elements: Vec<usize>,
    course: Course,
    after: Option<Junction>,
}

fn meet_at(courses: &mut [Course], index: usize, next: usize, point: Point2) {
    if let Some(course) = courses.get_mut(index) {
        *course = course.with_end(point);
    }

    if let Some(course) = courses.get_mut(next) {
        *course = course.with_start(point);
    }
}

fn stretches(kept: &[usize], courses: &[Course], junctions: &[Junction]) -> Option<Vec<Stretch>> {
    let count = kept.len();
    let closed = junctions.len() == count;

    let first = if closed {
        (0..count).find(|position| {
            junctions.get((position + count - 1) % count) != Some(&Junction::Merge)
        })?
    } else {
        0
    };
    let mut stretches: Vec<Stretch> = Vec::new();
    let mut continuing = false;

    for step in 0..count {
        let position = (first + step) % count;
        let element = *kept.get(position)?;
        let course = *courses.get(element)?;
        let junction = junctions.get(position).copied();

        match stretches.last_mut() {
            Some(stretch) if continuing => {
                stretch.elements.push(element);
                stretch.course = Course::Line {
                    start: stretch.course.start(),
                    end: course.end(),
                };
            }

            _ => stretches.push(Stretch {
                elements: vec![element],
                course,
                after: None,
            }),
        }

        continuing = junction == Some(Junction::Merge);

        if let Some(stretch) = stretches.last_mut()
            && !continuing
        {
            stretch.after = junction;
        }
    }
    Some(stretches)
}

fn meeting_point(before: &Course, after: &Course, tolerance: f64) -> Option<Point2> {
    let aim = before.end().midpoint(after.start());
    let candidates = match (before.carrier()?, after.carrier()?) {
        (line @ Carrier::Line { .. }, Carrier::Circle { center, radius })
        | (Carrier::Circle { center, radius }, line @ Carrier::Line { .. }) => {
            intersect::crossings(line, &Shape::Circle { center, radius }, tolerance)
        }

        (circle @ Carrier::Circle { .. }, Carrier::Circle { center, radius }) => {
            intersect::crossings(circle, &Shape::Circle { center, radius }, tolerance)
        }

        (Carrier::Line { .. }, Carrier::Line { .. }) => Vec::new(),
    };
    candidates
        .into_iter()
        .min_by(|a, b| a.distance(aim).total_cmp(&b.distance(aim)))
}

impl Outline {
    fn adjacent(&self, first: usize, second: usize) -> bool {
        let count = self.parts.len();
        let (low, high) = (first.min(second), first.max(second));
        high - low == 1 || (self.closed && low == 0 && high + 1 == count)
    }

    fn crosses_itself(&self, tolerance: f64) -> bool {
        let mut order: Vec<(usize, (Point2, Point2))> = self
            .parts
            .iter()
            .map(|part| part.course.bounds())
            .enumerate()
            .collect();

        order.sort_by(|a, b| a.1.0.x.total_cmp(&b.1.0.x));

        for (position, (first, (low, high))) in order.iter().enumerate() {
            for (second, (other_low, other_high)) in order.iter().skip(position + 1) {
                if other_low.x > high.x + tolerance {
                    break;
                }

                let overlapping =
                    other_low.y <= high.y + tolerance && other_high.y >= low.y - tolerance;

                if !overlapping || self.adjacent(*first, *second) {
                    continue;
                }

                let (Some(a), Some(b)) = (self.parts.get(*first), self.parts.get(*second)) else {
                    continue;
                };

                if touches(&a.course, &b.course, tolerance) {
                    return true;
                }
            }
        }
        false
    }
}

fn touches(a: &Course, b: &Course, tolerance: f64) -> bool {
    let Some(carrier) = a.carrier() else {
        return false;
    };
    intersect::crossings(carrier, &b.shape(), tolerance)
        .into_iter()
        .any(|point| a.contains(point, tolerance))
}

#[derive(Clone, Copy, Debug)]
struct End {
    position: Point2,
    element: usize,
}

impl Sketch {
    pub fn offset_chain(&self, curves: &[EntityId]) -> Result<Chain, OffsetError> {
        let mut chains = self.offset_chains(curves)?;

        if chains.len() > 1 {
            return Err(OffsetError::SeveralChains {
                count: chains.len(),
            });
        }
        chains.pop().ok_or(OffsetError::NothingSelected)
    }

    pub fn offset_chains(&self, curves: &[EntityId]) -> Result<Vec<Chain>, OffsetError> {
        let picked: BTreeSet<EntityId> = curves
            .iter()
            .copied()
            .filter(|id| {
                !id.is_reference()
                    && self
                        .entity(*id)
                        .is_some_and(|entity| !matches!(entity, Entity::Point(_)))
            })
            .collect();

        if picked.is_empty() {
            return Err(OffsetError::NothingSelected);
        }

        let mut free = Vec::new();
        let mut elements = Vec::new();

        for curve in &picked {
            match self.around(*curve) {
                Some(around) => free.push(around),
                None => elements.push(self.offset_element(*curve)?),
            }
        }

        self.refuse_joined(&elements, &free)?;

        let mut chains: Vec<Chain> = free
            .into_iter()
            .map(|around| Chain {
                elements: Vec::new(),
                labels: vec![self.entity_label(around.curve)],
                closed: around.closed(),
                around: Some(around),
            })
            .collect();
        let (circles, others): (Vec<Element>, Vec<Element>) = elements
            .into_iter()
            .partition(|element| matches!(element.course, Course::Circle { .. }));

        chains.extend(
            circles
                .into_iter()
                .map(|circle| self.chain_of(vec![circle], true)),
        );

        let links = linked_ends(&element_ends(&others), scale_of(&others))?;

        for group in groups(others.len(), &links) {
            let members: Vec<Element> = group
                .into_iter()
                .filter_map(|index| others.get(index).copied())
                .collect();
            let member_links = linked_ends(&element_ends(&members), scale_of(&members))?;

            chains.push(self.walk(members, &member_links)?);
        }

        chains.sort_by_key(|chain| chain.curves().into_iter().min());
        Ok(chains)
    }

    fn refuse_joined(&self, elements: &[Element], free: &[Around]) -> Result<(), OffsetError> {
        let tolerance = TOLERANCE * scale_of(elements);
        let element_ends: Vec<Point2> = elements
            .iter()
            .filter(|element| !matches!(element.course, Course::Circle { .. }))
            .flat_map(|element| [element.course.start(), element.course.end()])
            .collect();

        for (index, around) in free.iter().enumerate() {
            let other_ends = free
                .iter()
                .enumerate()
                .filter(|(other, _)| *other != index)
                .flat_map(|(_, other)| other.ends());
            let others: Vec<Point2> = element_ends.iter().copied().chain(other_ends).collect();
            let joined = around
                .ends()
                .into_iter()
                .any(|end| others.iter().any(|other| other.distance(end) <= tolerance));

            if joined {
                return Err(OffsetError::NotInChain {
                    entity: around.curve,
                    label: self.entity_label(around.curve),
                });
            }
        }
        Ok(())
    }

    pub fn offset_chain_through(&self, curve: EntityId) -> Vec<EntityId> {
        if self.around(curve).is_some() {
            return vec![curve];
        }

        let Ok(start) = self.offset_element(curve) else {
            return Vec::new();
        };

        if matches!(start.course, Course::Circle { .. }) {
            return vec![curve];
        }

        let candidates: Vec<Element> = self
            .entities()
            .filter(|(id, entity)| {
                *id != curve && matches!(entity, Entity::Line { .. } | Entity::Arc { .. })
            })
            .filter_map(|(id, _)| self.offset_element(id).ok())
            .collect();
        let elements: Vec<Element> = std::iter::once(start).chain(candidates).collect();
        let ends = element_ends(&elements);

        let partners = all_links(&ends, scale_of(&elements));
        let mut taken = BTreeSet::from([0_usize]);
        let mut pending = vec![0_usize];

        while let Some(element) = pending.pop() {
            for at_start in [true, false] {
                let slot = 2 * element + usize::from(!at_start);
                let Some(partners) = partners.get(slot) else {
                    continue;
                };

                if let [only] = partners.as_slice()
                    && let Some(end) = ends.get(*only)
                    && taken.insert(end.element)
                {
                    pending.push(end.element);
                }
            }
        }
        taken
            .into_iter()
            .filter_map(|index| elements.get(index).map(|element| element.curve))
            .collect()
    }

    pub fn offset(
        &mut self,
        curves: &[EntityId],
        side: Side,
        distance: f64,
        value: Expression,
    ) -> Result<Vec<EntityId>, OffsetError> {
        self.offset_each(curves, distance, value, |_| side)
    }

    pub fn offset_each(
        &mut self,
        curves: &[EntityId],
        distance: f64,
        value: Expression,
        side: impl Fn(&Chain) -> Side,
    ) -> Result<Vec<EntityId>, OffsetError> {
        let chains = self.offset_chains(curves)?;
        let mut working = self.clone();
        let mut added = Vec::new();

        for chain in &chains {
            let outline = chain.outline(side(chain), distance)?;
            let made = working
                .add_outline(chain, &outline, value.clone())
                .map_err(OffsetError::Edit)?;

            added.extend(made);
        }

        *self = working;
        Ok(added)
    }

    pub fn offset_both_sides(
        &mut self,
        curves: &[EntityId],
        distance: f64,
        value: Expression,
        caps: Caps,
    ) -> Result<Vec<EntityId>, OffsetError> {
        let chains = self.offset_chains(curves)?;
        let mut working = self.clone();
        let mut added = Vec::new();

        for chain in &chains {
            for outline in &chain.both_sides(distance, caps)? {
                let made = working
                    .add_outline(chain, outline, value.clone())
                    .map_err(OffsetError::Edit)?;

                added.extend(made);
            }
        }

        for curve in &added {
            working
                .set_construction(*curve, false)
                .map_err(OffsetError::Edit)?;
        }

        *self = working;
        Ok(added)
    }

    fn add_outline(
        &mut self,
        chain: &Chain,
        outline: &Outline,
        value: Expression,
    ) -> Result<Vec<EntityId>, SketchError> {
        match &outline.fitted {
            Some(points) => self.add_fitted(chain, points),
            None => self.add_offset(chain, outline, value),
        }
    }

    fn offset_element(&self, curve: EntityId) -> Result<Element, OffsetError> {
        let label = || self.entity_label(curve);
        let no_length = || OffsetError::NoLength {
            entity: curve,
            label: label(),
        };
        let entity = self.entity(curve).ok_or_else(no_length)?;

        let (start, end, center, course) = match *entity {
            Entity::Line { start, end } => {
                let (start_at, end_at) = self.line_endpoints(curve).ok_or_else(no_length)?;

                if start_at.distance(end_at) <= TOLERANCE * start_at.abs().max_element().max(1.0) {
                    return Err(no_length());
                }
                (
                    start,
                    end,
                    None,
                    Course::Line {
                        start: start_at,
                        end: end_at,
                    },
                )
            }

            Entity::Arc { center, start, end } => {
                let arc = self.arc(curve).ok_or_else(no_length)?;

                if arc.radius <= 0.0 {
                    return Err(no_length());
                }
                (
                    start,
                    end,
                    Some(center),
                    Course::Arc {
                        center: arc.center,
                        radius: arc.radius,
                        from: arc.start_angle,
                        sweep: arc.sweep,
                    },
                )
            }

            Entity::Circle { center, .. } => {
                let (at, radius) = self.circle(curve).ok_or_else(no_length)?;
                (
                    center,
                    center,
                    Some(center),
                    Course::Circle { center: at, radius },
                )
            }

            Entity::Spline { .. } | Entity::Ellipse { .. } | Entity::EllipticalArc { .. } => {
                return Err(OffsetError::NotInChain {
                    entity: curve,
                    label: label(),
                });
            }

            Entity::Point(_) => return Err(no_length()),
        };
        Ok(Element {
            curve,
            start,
            end,
            center,
            course,
        })
    }

    fn chain_of(&self, elements: Vec<Element>, closed: bool) -> Chain {
        let labels = elements
            .iter()
            .map(|element| self.entity_label(element.curve))
            .collect();
        Chain {
            elements,
            labels,
            closed,
            around: None,
        }
    }

    fn walk(&self, elements: Vec<Element>, links: &[Option<usize>]) -> Result<Chain, OffsetError> {
        let count = elements.len();
        let partner = |element: usize, at_start: bool| {
            links
                .get(2 * element + usize::from(!at_start))
                .copied()
                .flatten()
        };
        let components = groups(count, links).len();

        if components > 1 {
            return Err(OffsetError::SeveralChains { count: components });
        }

        let open_end = (0..count)
            .flat_map(|element| [(element, true), (element, false)])
            .find(|(element, at_start)| partner(*element, *at_start).is_none());
        let (mut element, mut entered_at_start) = open_end.unwrap_or((0, true));
        let mut ordered = Vec::with_capacity(count);
        let mut seen = BTreeSet::new();

        while seen.insert(element) {
            let Some(original) = elements.get(element) else {
                break;
            };

            ordered.push(Self::oriented(*original, !entered_at_start));

            let exit = 2 * element + usize::from(entered_at_start);
            let Some(next) = links.get(exit).copied().flatten() else {
                break;
            };

            element = next / 2;
            entered_at_start = next % 2 == 0;
        }

        let closed = open_end.is_none();
        Ok(self.chain_of(ordered, closed))
    }

    fn oriented(element: Element, reversed: bool) -> Element {
        if !reversed {
            return element;
        }
        Element {
            start: element.end,
            end: element.start,
            course: element.course.reversed(),
            ..element
        }
    }

    fn add_offset(
        &mut self,
        chain: &Chain,
        outline: &Outline,
        value: Expression,
    ) -> Result<Vec<EntityId>, SketchError> {
        let turn = outline.held_start();
        let outline = &outline.started_at(turn);
        let mut made = Vec::with_capacity(outline.parts.len());

        for part in &outline.parts {
            made.push(self.add_offset_part(chain, part)?);
        }

        for (index, (part, piece)) in outline.parts.iter().zip(&made).enumerate() {
            let Made::Offset(element) = part.made else {
                continue;
            };
            let Some(original) = chain.elements.get(element) else {
                continue;
            };
            let joint_before = index
                .checked_sub(1)
                .and_then(|previous| outline.joints.get(previous))
                .copied();

            if joint_before.is_some_and(Joint::carries_distance) {
                if original.course.is_line() {
                    self.add_constraint(Constraint::Parallel(original.curve, piece.curve))?;
                }

                if joint_before == Some(Joint::Straight)
                    && let Some(start) = piece.first
                {
                    self.hold_end_on_normal(original, original.start, start)?;
                }
            } else {
                self.hold_offset(original, piece, value.clone())?;
            }
        }

        for (part, piece) in outline.parts.iter().zip(&made) {
            if let Made::Cap(end) = part.made
                && part.course.is_line()
                && let Some((point, element)) = chain.end_point(end)
            {
                self.add_constraint(Constraint::Coincident(point, piece.curve))?;
                self.add_constraint(Constraint::Perpendicular(piece.curve, element.curve))?;
            }

            if let Made::Step(step) = part.made
                && let Some((corner, element)) = step.corner(&chain.elements)
            {
                self.add_constraint(Constraint::Perpendicular(piece.curve, element.curve))?;
                self.add_constraint(Constraint::Distance {
                    from: corner,
                    to: piece.curve,
                    value: value.clone(),
                })?;
            }
        }

        if !chain.closed && !outline.closed {
            self.hold_free_ends(chain, &made)?;
        }

        let count = made.len();
        let closing = outline.closed.then(|| count.saturating_sub(1));

        for (index, joint) in outline.joints.iter().enumerate() {
            if Some(index) == closing {
                continue;
            }

            self.join_offset_parts(&made, index, (index + 1) % count, *joint)?;
        }

        if let Some(index) = closing
            && let Some(joint) = outline.joints.get(index)
        {
            self.join_offset_parts(&made, index, 0, *joint)?;
        }

        let mut curves: Vec<EntityId> = made.iter().map(|piece| piece.curve).collect();

        curves.rotate_right(turn);
        Ok(curves)
    }

    fn add_offset_part(&mut self, chain: &Chain, part: &Part) -> Result<Piece, SketchError> {
        let (center, construction) = match part.made {
            Made::Offset(index) => {
                let element = chain.elements.get(index);
                (
                    element.and_then(|element| element.center),
                    element.is_some_and(|element| self.is_construction(element.curve)),
                )
            }

            Made::Corner(index) => {
                let element = chain.elements.get(index);
                let next = chain.elements.get((index + 1) % chain.elements.len());
                let construction = [element, next]
                    .into_iter()
                    .flatten()
                    .all(|element| self.is_construction(element.curve));
                (element.map(|element| element.end), construction)
            }

            Made::Cap(end) => {
                let point = chain.end_point(end);
                (
                    point.map(|(point, _)| point),
                    point.is_some_and(|(_, element)| self.is_construction(element.curve)),
                )
            }

            Made::Step(step) => {
                let construction = [step.before, step.after]
                    .into_iter()
                    .filter_map(|index| chain.elements.get(index))
                    .all(|element| self.is_construction(element.curve));
                (None, construction)
            }
        };
        let piece = match part.course {
            Course::Line { start, end } => {
                let start = self.try_add_point(start)?;
                let end = self.try_add_point(end)?;

                let curve = self.add_entity(Entity::Line { start, end })?;
                Piece {
                    curve,
                    first: Some(start),
                    last: Some(end),
                }
            }

            Course::Arc { sweep, .. } => {
                let center = center.ok_or(SketchError::MissingEntity(EntityId::ORIGIN))?;
                let first = self.try_add_point(part.course.start())?;
                let last = self.try_add_point(part.course.end())?;

                let (start, end) = if sweep >= 0.0 {
                    (first, last)
                } else {
                    (last, first)
                };

                let curve = self.add_entity(Entity::Arc { center, start, end })?;
                Piece {
                    curve,
                    first: Some(first),
                    last: Some(last),
                }
            }

            Course::Circle { radius, .. } => {
                let center = center.ok_or(SketchError::MissingEntity(EntityId::ORIGIN))?;
                let curve = self.add_entity(Entity::Circle { center, radius })?;
                Piece {
                    curve,
                    first: None,
                    last: None,
                }
            }
        };

        if construction {
            self.set_construction(piece.curve, true)?;
        }
        Ok(piece)
    }

    fn add_entity(&mut self, entity: Entity) -> Result<EntityId, SketchError> {
        let id = EntityId::from_raw(self.next_id());

        self.insert_entity(id, entity)?;
        Ok(id)
    }

    fn hold_offset(
        &mut self,
        original: &Element,
        piece: &Piece,
        value: Expression,
    ) -> Result<(), SketchError> {
        match original.course {
            Course::Line { .. } => {
                self.add_constraint(Constraint::Distance {
                    from: original.curve,
                    to: piece.curve,
                    value,
                })?;
            }

            Course::Arc { .. } => {
                let start = match self.entity(piece.curve) {
                    Some(Entity::Arc { start, .. }) => *start,
                    _ => return Err(SketchError::NoSuchEntity(piece.curve)),
                };

                self.add_constraint(Constraint::Distance {
                    from: start,
                    to: original.curve,
                    value,
                })?;
            }

            Course::Circle { .. } => {
                let (center, radius) = self
                    .circle(piece.curve)
                    .ok_or(SketchError::NoSuchEntity(piece.curve))?;
                let center_point = self
                    .center_of(piece.curve)
                    .ok_or(SketchError::NoSuchEntity(piece.curve))?;

                let rim = self.try_add_point(center + Vector2::X * radius)?;

                self.add_constraint(Constraint::Coincident(rim, piece.curve))?;
                self.add_constraint(Constraint::HorizontalPoints(rim, center_point.into()))?;
                self.add_constraint(Constraint::Distance {
                    from: rim,
                    to: original.curve,
                    value,
                })?;
            }
        }
        Ok(())
    }

    fn hold_free_ends(&mut self, chain: &Chain, made: &[Piece]) -> Result<(), SketchError> {
        let ends = [
            (ChainEnd::Start, made.first().and_then(|piece| piece.first)),
            (ChainEnd::End, made.last().and_then(|piece| piece.last)),
        ];

        for (end, free) in ends {
            if let (Some((source, element)), Some(free)) = (chain.end_point(end), free) {
                self.hold_end_on_normal(element, source, free)?;
            }
        }
        Ok(())
    }

    fn hold_end_on_normal(
        &mut self,
        element: &Element,
        source: EntityId,
        free: EntityId,
    ) -> Result<(), SketchError> {
        match element.course {
            Course::Line { .. } => {
                self.add_constraint(Constraint::OnDirection {
                    point: free,
                    through: PointTarget::Point(source),
                    line: element.curve,
                    square: true,
                })?;
            }

            Course::Arc { .. } => {
                let center = element
                    .center
                    .ok_or(SketchError::NoSuchEntity(element.curve))?;
                let radius = self.add_entity(Entity::Line {
                    start: center,
                    end: source,
                })?;

                self.set_construction(radius, true)?;
                self.add_constraint(Constraint::OnDirection {
                    point: free,
                    through: PointTarget::Point(center),
                    line: radius,
                    square: false,
                })?;
            }

            Course::Circle { .. } => {}
        }
        Ok(())
    }

    fn join_offset_parts(
        &mut self,
        made: &[Piece],
        index: usize,
        next: usize,
        joint: Joint,
    ) -> Result<(), SketchError> {
        let (Some(before), Some(after)) = (made.get(index), made.get(next)) else {
            return Ok(());
        };

        if joint == Joint::Tangent {
            self.add_constraint(Constraint::Tangent(before.curve, after.curve))?;
        }

        if let (Some(end), Some(start)) = (before.last, after.first) {
            self.add_constraint(Constraint::Coincident(end, start))?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Piece {
    curve: EntityId,
    first: Option<EntityId>,
    last: Option<EntityId>,
}

fn scale_of(elements: &[Element]) -> f64 {
    elements
        .iter()
        .map(|element| element.course.extent())
        .fold(1.0, larger)
}

fn element_ends(elements: &[Element]) -> Vec<End> {
    elements
        .iter()
        .enumerate()
        .flat_map(|(element, entry)| {
            [
                End {
                    position: entry.course.start(),
                    element,
                },
                End {
                    position: entry.course.end(),
                    element,
                },
            ]
        })
        .collect()
}

fn all_links(ends: &[End], scale: f64) -> Vec<Vec<usize>> {
    let tolerance = TOLERANCE * scale;
    let mut order: Vec<usize> = (0..ends.len()).collect();

    order.sort_by(|a, b| {
        let x = |index: &usize| ends.get(*index).map_or(0.0, |end| end.position.x);
        x(a).total_cmp(&x(b))
    });

    let mut partners = vec![Vec::new(); ends.len()];

    for (position, first) in order.iter().enumerate() {
        let Some(a) = ends.get(*first) else {
            continue;
        };

        for second in order.iter().skip(position + 1) {
            let Some(b) = ends.get(*second) else {
                continue;
            };

            if b.position.x - a.position.x > tolerance {
                break;
            }

            if a.element != b.element && a.position.distance(b.position) <= tolerance {
                if let Some(list) = partners.get_mut(*first) {
                    list.push(*second);
                }

                if let Some(list) = partners.get_mut(*second) {
                    list.push(*first);
                }
            }
        }
    }

    for list in &mut partners {
        list.sort_unstable();
    }
    partners
}

fn linked_ends(ends: &[End], scale: f64) -> Result<Vec<Option<usize>>, OffsetError> {
    all_links(ends, scale)
        .into_iter()
        .map(|partners| match partners.as_slice() {
            [] => Ok(None),
            [only] => Ok(Some(*only)),
            _ => Err(OffsetError::Branches),
        })
        .collect()
}

fn groups(count: usize, links: &[Option<usize>]) -> Vec<Vec<usize>> {
    let mut seen = vec![false; count];
    let mut groups = Vec::new();

    for first in 0..count {
        if seen.get(first).copied().unwrap_or(true) {
            continue;
        }

        let mut group = Vec::new();
        let mut pending = vec![first];

        while let Some(element) = pending.pop() {
            match seen.get_mut(element) {
                Some(visited) if !*visited => *visited = true,
                _ => continue,
            }

            group.push(element);

            for slot in [2 * element, 2 * element + 1] {
                if let Some(Some(partner)) = links.get(slot) {
                    pending.push(partner / 2);
                }
            }
        }

        group.sort_unstable();
        groups.push(group);
    }
    groups
}

mod around;
#[cfg(test)]
mod tests;
