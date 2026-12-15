use std::collections::BTreeSet;

use caditor_geometry::{Point2, Vector2, larger};

use crate::{
    entity::{Entity, Role},
    id::{EntityId, Reference},
    intersect::{Carrier, Shape, crossings, line_crossings},
    sketch::{Sketch, SketchError},
};

const CROSSING_TOLERANCE: f64 = 1e-9;
const TIED_CHOICE: f64 = 1e-9;
const CLOSED_ARC_GAP: f64 = 1e-12;
const FEWEST_CORNERS: usize = 2;

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum Quadrant {
    Right,
    Top,
    Left,
    Bottom,
}

impl Quadrant {
    pub const ALL: [Self; 4] = [Self::Right, Self::Top, Self::Left, Self::Bottom];

    pub fn outward(self) -> Vector2 {
        match self {
            Self::Right => Vector2::X,
            Self::Top => Vector2::Y,
            Self::Left => -Vector2::X,
            Self::Bottom => -Vector2::Y,
        }
    }

    pub fn is_level(self) -> bool {
        matches!(self, Self::Right | Self::Left)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Right => "right",
            Self::Top => "top",
            Self::Left => "left",
            Self::Bottom => "bottom",
        }
    }
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum EllipseEnd {
    Major,
    FarMajor,
    Minor,
    FarMinor,
}

impl EllipseEnd {
    pub const ALL: [Self; 4] = [Self::Major, Self::FarMajor, Self::Minor, Self::FarMinor];

    pub fn turn(self) -> (f64, f64) {
        match self {
            Self::Major => (1.0, 0.0),
            Self::FarMajor => (-1.0, 0.0),
            Self::Minor => (0.0, 1.0),
            Self::FarMinor => (0.0, -1.0),
        }
    }

    pub fn nearest(sketch: &Sketch, ellipse: EntityId, to: Point2) -> Option<Self> {
        Self::ALL
            .into_iter()
            .filter_map(|end| Some((end, end_of(sketch, ellipse, end)?.distance(to))))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(end, _)| end)
    }

    fn words(self) -> &'static str {
        match self {
            Self::Major => "the end of the major axis",
            Self::FarMajor => "the far end of the major axis",
            Self::Minor => "the end of the minor axis",
            Self::FarMinor => "the far end of the minor axis",
        }
    }
}

#[derive(Clone, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum PointTarget {
    Point(EntityId),
    Middle(EntityId),
    Crossing(EntityId, EntityId),
    Centroid(Vec<EntityId>),
    Quadrant { curve: EntityId, side: Quadrant },
    EllipseEnd { ellipse: EntityId, end: EllipseEnd },
}

impl From<EntityId> for PointTarget {
    fn from(point: EntityId) -> Self {
        Self::Point(point)
    }
}

impl PointTarget {
    pub fn entities(&self) -> Vec<EntityId> {
        match self {
            Self::Point(entity)
            | Self::Middle(entity)
            | Self::Quadrant { curve: entity, .. }
            | Self::EllipseEnd {
                ellipse: entity, ..
            } => vec![*entity],
            Self::Crossing(first, second) => vec![*first, *second],
            Self::Centroid(corners) => corners.clone(),
        }
    }

    pub fn point(&self) -> Option<EntityId> {
        match self {
            Self::Point(point) => Some(*point),
            Self::Middle(_)
            | Self::Crossing(..)
            | Self::Centroid(_)
            | Self::Quadrant { .. }
            | Self::EllipseEnd { .. } => None,
        }
    }

    pub fn follows_length(&self) -> bool {
        matches!(self, Self::Middle(_))
    }

    pub(crate) fn map_entities(&mut self, swap: &impl Fn(EntityId) -> EntityId) {
        match self {
            Self::Point(entity)
            | Self::Middle(entity)
            | Self::Quadrant { curve: entity, .. }
            | Self::EllipseEnd {
                ellipse: entity, ..
            } => *entity = swap(*entity),

            Self::Crossing(first, second) => {
                *first = swap(*first);
                *second = swap(*second);
            }

            Self::Centroid(corners) => {
                for corner in corners {
                    *corner = swap(*corner);
                }
            }
        }
    }
}

impl Sketch {
    pub fn target_places(&self, target: &PointTarget) -> Vec<Point2> {
        match target {
            PointTarget::Point(point) => self.point(*point).into_iter().collect(),
            PointTarget::Middle(curve) => self.middle_of(*curve).into_iter().collect(),
            PointTarget::Crossing(first, second) => crossing_places(self, *first, *second),
            PointTarget::Centroid(corners) => centroid_of(self, corners).into_iter().collect(),
            PointTarget::Quadrant { curve, side } => self
                .circle(*curve)
                .map(|(center, radius)| center + side.outward() * radius)
                .into_iter()
                .collect(),

            PointTarget::EllipseEnd { ellipse, end } => {
                end_of(self, *ellipse, *end).into_iter().collect()
            }
        }
    }

    pub fn target_position(
        &self,
        target: &PointTarget,
        held: Point2,
        across: Vector2,
    ) -> Option<Point2> {
        let places = match target {
            PointTarget::Crossing(first, second) => match shared_carrier(self, *first, *second) {
                Some(carrier) => level_places(carrier, held, across),
                None => crossing_places(self, *first, *second),
            },
            _ => self.target_places(target),
        };
        let miss = |place: &Point2| across.dot(held - *place).abs();

        let least = places.iter().map(miss).fold(f64::INFINITY, f64::min);
        let slack = TIED_CHOICE * (1.0 + least + held.abs().max_element());
        places
            .into_iter()
            .filter(|place| miss(place) <= least + slack)
            .min_by(|a, b| a.distance(held).total_cmp(&b.distance(held)))
    }

    pub(crate) fn joint_of_crossing(&self, first: EntityId, second: EntityId) -> Option<EntityId> {
        let ends = |line: EntityId| match self.entity(line)? {
            Entity::Line { start, end } => Some([*start, *end]),
            _ => None,
        };

        let (own, other) = (ends(first)?, ends(second)?);

        let joint = own.into_iter().find(|end| other.contains(end))?;
        let apart = carrier_of(self, first).is_some()
            && carrier_of(self, second).is_some()
            && shared_carrier(self, first, second).is_none();
        apart.then_some(joint)
    }

    pub fn middle_of(&self, curve: EntityId) -> Option<Point2> {
        match self.entity(curve)? {
            Entity::Line { .. } => {
                let (start, end) = self.line_endpoints(curve)?;
                Some(start.midpoint(end))
            }

            &Entity::Arc { center, start, end } => {
                let (center, start, end) =
                    (self.point(center)?, self.point(start)?, self.point(end)?);

                let reach = center.abs().max_element().max(start.abs().max_element());

                if start.distance(end) <= CLOSED_ARC_GAP * reach.max(1.0) {
                    return Some(center * 2.0 - start);
                }

                let arc = self.arc(curve)?;
                Some(arc.point_at(arc.start_angle + arc.sweep / 2.0))
            }

            Entity::EllipticalArc { .. } => {
                let ellipse = self.ellipse(curve)?;
                Some(ellipse.point_at(ellipse.start + ellipse.sweep / 2.0))
            }

            Entity::Point(_)
            | Entity::Circle { .. }
            | Entity::Spline { .. }
            | Entity::Ellipse { .. } => None,
        }
    }

    pub fn place_in_centroid(&self, member: EntityId) -> Option<Point2> {
        match self.entity(member) {
            Some(Entity::Line { .. } | Entity::Arc { .. }) => self.middle_of(member),
            _ => self.point(member),
        }
    }

    pub fn describe_target(&self, target: &PointTarget) -> String {
        let label = |entity: EntityId| self.entity_label(entity);
        match target {
            PointTarget::Point(point) => label(*point),
            PointTarget::Middle(curve) => format!("the midpoint of {}", label(*curve)),

            PointTarget::Crossing(first, second) => {
                format!("the crossing of {} and {}", label(*first), label(*second))
            }

            PointTarget::Centroid(corners) => format!(
                "the centre of {}",
                listed(corners.iter().map(|corner| label(*corner)).collect())
            ),

            PointTarget::Quadrant { curve, side } => {
                format!("the {} of {}", side.name(), label(*curve))
            }

            PointTarget::EllipseEnd { ellipse, end } => {
                format!("{} of {}", end.words(), label(*ellipse))
            }
        }
    }

    pub(crate) fn check_target(
        &self,
        target: &PointTarget,
        held: EntityId,
    ) -> Result<(), SketchError> {
        let entities = target.entities();

        if let Some(missing) = entities.iter().find(|entity| !self.contains(**entity)) {
            return Err(SketchError::MissingEntity(*missing));
        }

        let mut seen = BTreeSet::from([held]);

        if let Some(repeated) = entities.iter().find(|entity| !seen.insert(**entity)) {
            return Err(SketchError::SameEntity {
                entity: *repeated,
                label: self.entity_label(*repeated),
            });
        }

        let wrong = |entity: EntityId, needed: &'static str| SketchError::WrongKind {
            entity,
            found: self.entity_label(entity),
            needed,
        };
        match target {
            PointTarget::Point(point) => self.expect_role(*point, &[Role::Point], "a point"),

            PointTarget::Middle(curve) => {
                let needed = "a line, an arc or an elliptical arc";
                match self.entity(*curve) {
                    Some(
                        Entity::Line { .. } | Entity::Arc { .. } | Entity::EllipticalArc { .. },
                    ) => Ok(()),
                    _ => Err(wrong(*curve, needed)),
                }
            }

            PointTarget::Crossing(first, second) => {
                let needed = "a line, a circle, an arc, a spline or an ellipse";
                let curves = [Role::Line, Role::Circular, Role::Spline, Role::Elliptic];

                self.expect_role(*first, &curves, needed)?;
                self.expect_role(*second, &curves, needed)
            }

            PointTarget::Centroid(corners) => {
                if corners.len() < FEWEST_CORNERS {
                    return Err(SketchError::TooFewCorners);
                }
                corners.iter().try_for_each(|corner| {
                    match (self.role(*corner), self.entity(*corner)) {
                        (Some(Role::Point), _)
                        | (_, Some(Entity::Line { .. } | Entity::Arc { .. })) => Ok(()),
                        _ => Err(wrong(*corner, "a point, a line or an arc")),
                    }
                })
            }

            PointTarget::Quadrant { curve, .. } => {
                self.expect_role(*curve, &[Role::Circular], "a circle or an arc")
            }

            PointTarget::EllipseEnd { ellipse, .. } => self.expect_role(
                *ellipse,
                &[Role::Elliptic],
                "an ellipse or an elliptical arc",
            ),
        }
    }

    fn expect_role(
        &self,
        entity: EntityId,
        roles: &[Role],
        needed: &'static str,
    ) -> Result<(), SketchError> {
        match self.role(entity) {
            Some(role) if roles.contains(&role) => Ok(()),
            Some(_) => Err(SketchError::WrongKind {
                entity,
                found: self.entity_label(entity),
                needed,
            }),
            None => Err(SketchError::MissingEntity(entity)),
        }
    }
}

pub(crate) fn listed(mut names: Vec<String>) -> String {
    let Some(last) = names.pop() else {
        return String::new();
    };
    if names.is_empty() {
        last
    } else {
        format!("{} and {last}", names.join(", "))
    }
}

fn end_of(sketch: &Sketch, ellipse: EntityId, end: EllipseEnd) -> Option<Point2> {
    let shape = sketch.ellipse(ellipse)?;
    let (along, across) = end.turn();
    Some(shape.center + shape.major * along + shape.axis().perp() * (shape.minor_radius * across))
}

fn centroid_of(sketch: &Sketch, corners: &[EntityId]) -> Option<Point2> {
    let mut sum = Vector2::ZERO;

    for corner in corners {
        sum += sketch.place_in_centroid(*corner)?;
    }
    (!corners.is_empty()).then(|| sum / corners.len() as f64)
}

fn carrier_of(sketch: &Sketch, curve: EntityId) -> Option<Carrier> {
    match curve.reference() {
        Some(Reference::HorizontalAxis) => {
            return Some(Carrier::Line {
                through: Point2::ZERO,
                direction: Vector2::X,
            });
        }

        Some(Reference::VerticalAxis) => {
            return Some(Carrier::Line {
                through: Point2::ZERO,
                direction: Vector2::Y,
            });
        }

        Some(Reference::Origin) => return None,
        None => {}
    }
    match sketch.entity(curve)? {
        Entity::Line { .. } => {
            let (start, end) = sketch.line_endpoints(curve)?;
            Some(Carrier::Line {
                through: start,
                direction: (end - start).try_normalize()?,
            })
        }

        Entity::Circle { .. } | Entity::Arc { .. } => {
            let (center, radius) = sketch.circle(curve)?;
            Some(Carrier::Circle { center, radius })
        }

        Entity::Point(_)
        | Entity::Spline { .. }
        | Entity::Ellipse { .. }
        | Entity::EllipticalArc { .. } => None,
    }
}

fn crossing_places(sketch: &Sketch, first: EntityId, second: EntityId) -> Vec<Point2> {
    let tolerance = CROSSING_TOLERANCE * crossing_scale(sketch, first, second);
    let crossed = match (carrier_of(sketch, first), carrier_of(sketch, second)) {
        (Some(carrier), Some(Carrier::Line { through, direction }))
        | (Some(Carrier::Line { through, direction }), Some(carrier)) => {
            line_crossings(carrier, through, direction, tolerance)
        }

        (Some(carrier), Some(Carrier::Circle { center, radius })) => {
            crossings(carrier, &Shape::Circle { center, radius }, tolerance)
        }

        (Some(carrier), None) => carried_crossings(sketch, carrier, second, tolerance),
        (None, Some(carrier)) => carried_crossings(sketch, carrier, first, tolerance),
        (None, None) => sketch.curve_crossings(first, second),
    };
    if crossed.is_empty() {
        touching_places(sketch, first, second)
    } else {
        crossed
    }
}

fn crossing_scale(sketch: &Sketch, first: EntityId, second: EntityId) -> f64 {
    [first, second]
        .into_iter()
        .filter_map(|curve| sketch.entity(curve))
        .flat_map(Entity::points)
        .filter_map(|point| sketch.point(point))
        .fold(1.0_f64, |most, point| {
            larger(most, point.abs().max_element())
        })
}

fn shared_carrier(sketch: &Sketch, first: EntityId, second: EntityId) -> Option<Carrier> {
    let tolerance = CROSSING_TOLERANCE * crossing_scale(sketch, first, second);
    let (own, other) = (carrier_of(sketch, first)?, carrier_of(sketch, second)?);

    let shared = match (own, other) {
        (
            Carrier::Line { through, direction },
            Carrier::Line {
                through: other_through,
                direction: other_direction,
            },
        ) => {
            direction.perp_dot(other_direction).abs() <= CROSSING_TOLERANCE
                && direction.perp_dot(other_through - through).abs() <= tolerance
        }

        (
            Carrier::Circle { center, radius },
            Carrier::Circle {
                center: other_center,
                radius: other_radius,
            },
        ) => {
            center.distance(other_center) <= tolerance && (radius - other_radius).abs() <= tolerance
        }

        _ => false,
    };
    shared.then_some(own)
}

fn level_places(carrier: Carrier, held: Point2, across: Vector2) -> Vec<Point2> {
    let Some(across) = across.try_normalize() else {
        return vec![carrier.closest(held)];
    };
    let level = line_crossings(carrier, held, across.perp(), 0.0);

    if !level.is_empty() {
        return level;
    }
    match carrier {
        Carrier::Line { .. } => vec![carrier.closest(held)],

        Carrier::Circle { center, radius } => {
            let toward = if across.dot(held - center) < 0.0 {
                -1.0
            } else {
                1.0
            };
            vec![center + across * (radius * toward)]
        }
    }
}

fn carried_crossings(
    sketch: &Sketch,
    carrier: Carrier,
    curve: EntityId,
    tolerance: f64,
) -> Vec<Point2> {
    sketch
        .shape_of(curve)
        .map(|shape| crossings(carrier, &shape, tolerance))
        .unwrap_or_default()
}

fn touching_places(sketch: &Sketch, first: EntityId, second: EntityId) -> Vec<Point2> {
    [(first, second), (second, first)]
        .into_iter()
        .find_map(|(spline, other)| match carrier_of(sketch, other) {
            Some(carrier) => sketch.spline_touching(spline, |point| carrier.closest(point)),

            None => {
                let shape = sketch.shape_of(other)?;
                sketch.spline_touching(spline, |point| shape.closest(point))
            }
        })
        .into_iter()
        .collect()
}
