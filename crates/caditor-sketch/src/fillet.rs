use std::f64::consts::{PI, TAU};

use caditor_expression::Expression;
use caditor_geometry::{Point2, Vector2};

use crate::{
    constraint::Constraint,
    curve::{ArcGeometry, BSpline, EllipseGeometry, Faceting, direction_angle},
    entity::Entity,
    id::EntityId,
    intersect::{self, Carrier, Shape},
    pattern::Dimensioned,
    sketch::{Sketch, SketchError},
    trim::{ExtendError, keeps_length, keeps_sweep},
};

mod crossing;
mod spline;

pub use crossing::{CrossingPlan, Pick};

const TOLERANCE: f64 = 1e-7;
const SMOOTH_ANGLE: f64 = 1e-6;
const ANGLE_TOLERANCE: f64 = 1e-6;
const ELLIPSE_SAMPLES: usize = 256;
const BISECTIONS: usize = 60;
const RADIUS_SLACK: f64 = 1e-6;

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum FilletError {
    #[error("{label} is not where two lines, arcs, elliptical arcs or splines meet")]
    NotACorner { point: EntityId, label: String },
    #[error("only {curve} ends at {label}, so there is no corner to round")]
    OneCurve {
        point: EntityId,
        label: String,
        curve: String,
    },
    #[error("{count} curves meet at {label}; only a corner between two can be rounded or cut")]
    TooManyCurves {
        point: EntityId,
        label: String,
        count: usize,
    },
    #[error("{first} and {second} do not meet at their ends")]
    NotJoined { first: String, second: String },
    #[error("{label} cannot be filleted; only lines, arcs, elliptical arcs and open splines can")]
    NotLineOrArc { entity: EntityId, label: String },
    #[error("{first} and {second} meet without a corner to round")]
    NoCorner { first: String, second: String },
    #[error("the radius must be greater than zero")]
    NotPositive,
    #[error("the radius is too large for {label}")]
    TooLarge { entity: EntityId, label: String },
    #[error("the chamfer distance must be greater than zero")]
    DistanceNotPositive,
    #[error("the chamfer distance is too large for {label}")]
    TooFar { entity: EntityId, label: String },
    #[error("the chamfer angle must be greater than 0° and less than 180°")]
    AngleOutOfRange,
    #[error("a cut at this angle from {first} does not meet {second}")]
    AngleMisses { first: String, second: String },
    #[error("the angle between the cut and {label} cannot be held as a dimension")]
    AngleNotHeld { curve: EntityId, label: String },
    #[error("no arc of this radius touches both {first} and {second} near their corner")]
    NoFit { first: String, second: String },
    #[error("{label} follows the geometry it was projected from, so its corner cannot be rounded")]
    Projected { entity: EntityId, label: String },
    #[error("{label} is picked twice; pick two different curves")]
    SameCurve { entity: EntityId, label: String },
    #[error("{first} and {second} never meet, even extended")]
    NeverMeet { first: String, second: String },
    #[error("{circle} is a whole circle, which cannot be joined to {spline}; make it an arc first")]
    CircleToSpline { circle: String, spline: String },
    #[error(transparent)]
    Held(ExtendError),
    #[error(transparent)]
    Edit(SketchError),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Corner {
    pub point: EntityId,
    pub position: Point2,
    pub curves: [EntityId; 2],
    ends: [EntityId; 2],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rounding {
    pub center: Point2,
    pub radius: f64,
    pub touches: [Point2; 2],
    arc: ArcGeometry,
    starts_on_first: bool,
}

impl Rounding {
    pub fn faceted(&self, faceting: Faceting) -> Vec<Point2> {
        self.arc.faceted(faceting)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bevel {
    pub distances: [f64; 2],
    pub touches: [Point2; 2],
}

#[derive(Clone, Debug, PartialEq)]
pub enum ChamferSize {
    Equal(Dimensioned),
    Distances {
        first: Dimensioned,
        second: Dimensioned,
    },
    DistanceAndAngle {
        distance: Dimensioned,
        angle: Dimensioned,
    },
}

#[derive(Clone, Debug, PartialEq)]
enum Leg {
    Line {
        far: Point2,
    },
    Arc {
        arc: ArcGeometry,
        corner_at_start: bool,
    },
    Ellipse {
        ellipse: EllipseGeometry,
        corner_at_start: bool,
    },
    Spline {
        spline: BSpline,
        corner_at_start: bool,
    },
}

fn whole(ellipse: &EllipseGeometry) -> EllipseGeometry {
    EllipseGeometry {
        start: 0.0,
        sweep: TAU,
        ..*ellipse
    }
}

fn along_ellipse(ellipse: &EllipseGeometry, corner_at_start: bool, turned: f64) -> f64 {
    if corner_at_start {
        ellipse.start + turned
    } else {
        ellipse.end() - turned
    }
}

fn first_root(span: f64, level: impl Fn(f64) -> f64) -> Option<f64> {
    let step = span / ELLIPSE_SAMPLES as f64;
    let mut low = 0.0;

    let mut at_low = level(low);

    for index in 1..=ELLIPSE_SAMPLES {
        let high = step * index as f64;
        let at_high = level(high);

        if at_low * at_high < 0.0 {
            let (mut low, mut high, mut at_low) = (low, high, at_low);

            for _ in 0..BISECTIONS {
                let middle = 0.5 * (low + high);
                let at_middle = level(middle);
                if at_middle * at_low <= 0.0 {
                    high = middle;
                } else {
                    (low, at_low) = (middle, at_middle);
                }
            }

            return Some(0.5 * (low + high));
        }

        (low, at_low) = (high, at_high);
    }
    None
}

#[derive(Clone, Debug, PartialEq)]
struct Side {
    curve: EntityId,
    leg: Leg,
    leaving: Vector2,
}

impl Side {
    fn carrier_toward(&self, corner: Point2, inside: Vector2, radius: f64) -> Option<Carrier> {
        match &self.leg {
            &Leg::Line { .. } => Some(Carrier::Line {
                through: corner + inside * radius,
                direction: self.leaving,
            }),

            &Leg::Arc { arc, .. } => {
                let toward_center = inside.dot(arc.center - corner) > 0.0;
                let offset = if toward_center {
                    arc.radius - radius
                } else {
                    arc.radius + radius
                };
                (offset > 0.0).then_some(Carrier::Circle {
                    center: arc.center,
                    radius: offset,
                })
            }

            &Leg::Ellipse { .. } | Leg::Spline { .. } => None,
        }
    }

    fn inward(&self, corner: Point2, inside: Vector2, at: Point2) -> Vector2 {
        match &self.leg {
            &Leg::Line { .. } => inside,

            &Leg::Arc { arc, .. } => {
                let outward = (at - arc.center).try_normalize().unwrap_or(Vector2::X);
                if inside.dot(arc.center - corner) > 0.0 {
                    -outward
                } else {
                    outward
                }
            }

            &Leg::Ellipse { ellipse, .. } => {
                let normal = |point: Point2| {
                    ellipse
                        .tangent_at(ellipse.parameter_of(point))
                        .try_normalize()
                        .unwrap_or(Vector2::X)
                        .perp()
                };
                if normal(corner).dot(inside) < 0.0 {
                    -normal(at)
                } else {
                    normal(at)
                }
            }

            Leg::Spline { spline, .. } => {
                let normal = |point: Point2| {
                    spline::tangent_at(spline, spline::parameter_of(spline, point))
                        .unwrap_or(Vector2::X)
                        .perp()
                };
                if normal(corner).dot(inside) < 0.0 {
                    -normal(at)
                } else {
                    normal(at)
                }
            }
        }
    }

    fn level(&self, corner: Point2, inside: Vector2, point: Point2) -> f64 {
        let on = self.touch(corner, point);
        (point - on).dot(self.inward(corner, inside, on))
    }

    fn ray_crossings(&self, corner: Point2, ray: Carrier, tolerance: f64) -> Vec<Point2> {
        match &self.leg {
            &Leg::Ellipse { ellipse, .. } => {
                intersect::crossings(ray, &Shape::Ellipse(whole(&ellipse)), tolerance)
            }

            Leg::Spline { spline, .. } => {
                intersect::crossings(ray, &Shape::Spline(spline.clone()), tolerance)
            }

            &Leg::Line { .. } | &Leg::Arc { .. } => {
                centers(ray, self.carrier_through(corner), tolerance)
            }
        }
    }

    fn touch(&self, corner: Point2, center: Point2) -> Point2 {
        match &self.leg {
            &Leg::Line { .. } => corner + self.leaving * (center - corner).dot(self.leaving),

            &Leg::Arc { arc, .. } => {
                arc.center
                    + (center - arc.center).try_normalize().unwrap_or(Vector2::X) * arc.radius
            }

            &Leg::Ellipse { ellipse, .. } => whole(&ellipse).closest_point(center),
            Leg::Spline { spline, .. } => spline::touch(spline, center),
        }
    }

    fn at_distance(&self, corner: Point2, distance: f64) -> Option<Point2> {
        match &self.leg {
            &Leg::Line { .. } => Some(corner + self.leaving * distance),

            &Leg::Arc {
                arc,
                corner_at_start,
            } => {
                let half_chord = distance / (2.0 * arc.radius);

                if !(half_chord.is_finite() && half_chord < 1.0) {
                    return None;
                }

                let turn = 2.0 * half_chord.asin();
                let from = direction_angle(corner - arc.center);
                let along = if corner_at_start { turn } else { -turn };
                Some(arc.point_at(from + along))
            }

            &Leg::Ellipse {
                ellipse,
                corner_at_start,
            } => {
                let at = |turned: f64| {
                    ellipse.point_at(along_ellipse(&ellipse, corner_at_start, turned))
                };
                let turned = first_root(ellipse.sweep, |turned| {
                    at(turned).distance(corner) - distance
                })?;
                Some(at(turned))
            }

            Leg::Spline {
                spline,
                corner_at_start,
            } => {
                let at = |turned: f64| spline::point_after(spline, *corner_at_start, turned);
                let turned = first_root(1.0, |turned| at(turned).distance(corner) - distance)?;
                Some(at(turned))
            }
        }
    }

    fn heading_back(&self, at: Point2) -> Vector2 {
        match &self.leg {
            &Leg::Line { .. } => -self.leaving,

            &Leg::Arc {
                arc,
                corner_at_start,
            } => {
                let radial = (at - arc.center).try_normalize().unwrap_or(Vector2::X);
                if corner_at_start {
                    -radial.perp()
                } else {
                    radial.perp()
                }
            }

            &Leg::Ellipse {
                ellipse,
                corner_at_start,
            } => {
                let tangent = ellipse
                    .tangent_at(ellipse.parameter_of(at))
                    .try_normalize()
                    .unwrap_or(Vector2::X);
                if corner_at_start { -tangent } else { tangent }
            }

            Leg::Spline {
                spline,
                corner_at_start,
            } => {
                let tangent = spline::tangent_at(spline, spline::parameter_of(spline, at))
                    .unwrap_or(Vector2::X);
                if *corner_at_start { -tangent } else { tangent }
            }
        }
    }

    fn carrier_through(&self, corner: Point2) -> Carrier {
        match &self.leg {
            &Leg::Line { .. } => Carrier::Line {
                through: corner,
                direction: self.leaving,
            },
            &Leg::Arc { arc, .. } => Carrier::Circle {
                center: arc.center,
                radius: arc.radius,
            },
            &Leg::Ellipse { .. } | Leg::Spline { .. } => Carrier::Line {
                through: corner,
                direction: self.leaving,
            },
        }
    }

    fn reaches(&self, corner: Point2, touch: Point2, tolerance: f64) -> bool {
        match &self.leg {
            &Leg::Line { far } => {
                let along = (touch - corner).dot(self.leaving);
                along > tolerance && along < (far - corner).dot(self.leaving) - tolerance
            }

            &Leg::Arc {
                arc,
                corner_at_start,
            } => {
                let at = direction_angle(touch - arc.center);
                let from = direction_angle(corner - arc.center);

                let turned = if corner_at_start {
                    (at - from).rem_euclid(TAU)
                } else {
                    (from - at).rem_euclid(TAU)
                };
                let slack = if arc.radius > 0.0 {
                    tolerance / arc.radius
                } else {
                    0.0
                };
                turned > slack && turned < arc.sweep - slack
            }

            &Leg::Ellipse {
                ellipse,
                corner_at_start,
            } => {
                let at = ellipse.parameter_of(touch);
                let turned = if corner_at_start {
                    (at - ellipse.start).rem_euclid(TAU)
                } else {
                    (ellipse.end() - at).rem_euclid(TAU)
                };
                let reach = ellipse.major_radius().max(ellipse.minor_radius);
                let slack = if reach > 0.0 { tolerance / reach } else { 0.0 };
                turned > slack && turned < ellipse.sweep - slack
            }

            Leg::Spline {
                spline,
                corner_at_start,
            } => {
                let turned =
                    spline::turned_to(*corner_at_start, spline::parameter_of(spline, touch));
                let length = spline.length();
                let slack = if length > 0.0 {
                    tolerance / length
                } else {
                    0.0
                };
                turned > slack && turned < 1.0 - slack
            }
        }
    }

    fn rolls(&self) -> bool {
        matches!(self.leg, Leg::Ellipse { .. } | Leg::Spline { .. })
    }

    fn span(&self) -> f64 {
        match &self.leg {
            &Leg::Ellipse { ellipse, .. } => ellipse.sweep,
            Leg::Spline { .. } => 1.0,
            &Leg::Line { .. } | &Leg::Arc { .. } => 0.0,
        }
    }

    fn along(&self, turned: f64) -> Option<Point2> {
        match &self.leg {
            &Leg::Ellipse {
                ellipse,
                corner_at_start,
            } => Some(ellipse.point_at(along_ellipse(&ellipse, corner_at_start, turned))),
            Leg::Spline {
                spline,
                corner_at_start,
            } => Some(spline::point_after(spline, *corner_at_start, turned)),
            &Leg::Line { .. } | &Leg::Arc { .. } => None,
        }
    }

    fn holds_radius(&self, center: Point2, radius: f64, tolerance: f64) -> bool {
        match &self.leg {
            Leg::Spline { spline, .. } => {
                (spline::touch(spline, center).distance(center) - radius).abs() <= tolerance
            }

            &Leg::Line { .. } | &Leg::Arc { .. } | &Leg::Ellipse { .. } => true,
        }
    }
}

impl Sketch {
    pub fn fillet_corners(&self) -> Vec<Corner> {
        let mut ends = self.curve_ends();

        ends.sort_by(|a, b| a.2.x.total_cmp(&b.2.x));

        let mut taken = vec![false; ends.len()];
        let mut corners = Vec::new();

        for (index, (_, _, position)) in ends.iter().enumerate() {
            if taken.get(index).copied().unwrap_or(true) {
                continue;
            }

            let tolerance = tolerance_at(*position);
            let near: Vec<usize> = (index..ends.len())
                .take_while(|other| {
                    ends.get(*other)
                        .is_some_and(|(_, _, at)| at.x - position.x <= tolerance)
                })
                .filter(|other| {
                    ends.get(*other)
                        .is_some_and(|(_, _, at)| at.distance(*position) <= tolerance)
                })
                .collect();

            for other in &near {
                if let Some(flag) = taken.get_mut(*other) {
                    *flag = true;
                }
            }

            let here: Vec<&(EntityId, EntityId, Point2)> =
                near.iter().filter_map(|other| ends.get(*other)).collect();
            let (Some(first), Some(second), 2) = (here.first(), here.get(1), here.len()) else {
                continue;
            };

            if first.0 == second.0 {
                continue;
            }

            let ([first, second], point) = if first.0 < second.0 {
                ([first, second], first.1)
            } else {
                ([second, first], second.1)
            };

            let corner = Corner {
                point,
                position: *position,
                curves: [first.0, second.0],
                ends: [first.1, second.1],
            };

            if self.corner_sides(&corner).is_ok() {
                corners.push(corner);
            }
        }

        corners.sort_by_key(|corner| corner.curves);
        corners
    }

    pub fn corner_at(&self, point: EntityId) -> Result<Corner, FilletError> {
        let label = || self.entity_label(point);
        let position = self.point(point).ok_or_else(|| FilletError::NotACorner {
            point,
            label: label(),
        })?;
        let tolerance = tolerance_at(position);

        let mut here: Vec<(EntityId, EntityId)> = self
            .curve_ends()
            .into_iter()
            .filter(|(_, _, at)| at.distance(position) <= tolerance)
            .map(|(curve, end, _)| (curve, end))
            .collect();

        here.sort_by_key(|(curve, end)| (*end != point, *curve));

        let curves: std::collections::BTreeSet<EntityId> =
            here.iter().map(|(curve, _)| *curve).collect();
        let (first, second) = match (here.as_slice(), curves.len()) {
            ([], _) => {
                return Err(FilletError::NotACorner {
                    point,
                    label: label(),
                });
            }

            ([(curve, _)], _) => {
                return Err(FilletError::OneCurve {
                    point,
                    label: label(),
                    curve: self.entity_label(*curve),
                });
            }

            ([first, second], 2) => (*first, *second),

            (_, count) => {
                return Err(FilletError::TooManyCurves {
                    point,
                    label: label(),
                    count: count.max(3),
                });
            }
        };

        for (curve, _) in [first, second] {
            if self.is_projected(curve) {
                return Err(FilletError::Projected {
                    entity: curve,
                    label: self.entity_label(curve),
                });
            }
        }
        Ok(Corner {
            point: first.1,
            position,
            curves: [first.0, second.0],
            ends: [first.1, second.1],
        })
    }

    pub fn corner_between(&self, first: EntityId, second: EntityId) -> Result<Corner, FilletError> {
        let not_joined = || FilletError::NotJoined {
            first: self.entity_label(first),
            second: self.entity_label(second),
        };

        for curve in [first, second] {
            if !matches!(
                self.entity(curve),
                Some(
                    Entity::Line { .. }
                        | Entity::Arc { .. }
                        | Entity::EllipticalArc { .. }
                        | Entity::Spline { .. }
                )
            ) {
                return Err(FilletError::NotLineOrArc {
                    entity: curve,
                    label: self.entity_label(curve),
                });
            }
        }

        let ends = self.curve_ends();
        let of = |curve: EntityId| {
            ends.iter()
                .filter(move |(owner, _, _)| *owner == curve)
                .map(|(_, point, position)| (*point, *position))
        };
        let shared = of(first).find(|(_, position)| {
            of(second).any(|(_, other)| other.distance(*position) <= tolerance_at(*position))
        });
        let (point, _) = shared.ok_or_else(not_joined)?;
        let corner = self.corner_at(point)?;
        if corner.curves.contains(&first) && corner.curves.contains(&second) {
            Ok(corner)
        } else {
            Err(not_joined())
        }
    }

    pub fn rounding(&self, corner: &Corner, radius: f64) -> Result<Rounding, FilletError> {
        if !(radius.is_finite() && radius > 0.0) {
            return Err(FilletError::NotPositive);
        }

        let [first, second] = self.corner_sides(corner)?;
        let at = corner.position;

        let turn = first.leaving.perp_dot(second.leaving);
        let first_inside = first.leaving.perp() * turn.signum();
        let second_inside = second.leaving.perp() * -turn.signum();
        let too_large = |side: &Side| FilletError::TooLarge {
            entity: side.curve,
            label: self.entity_label(side.curve),
        };
        let no_fit = || FilletError::NoFit {
            first: self.entity_label(first.curve),
            second: self.entity_label(second.curve),
        };
        let tolerance = TOLERANCE * at.abs().max_element().max(radius).max(1.0);

        let center = match (first.rolls(), second.rolls()) {
            (true, _) => {
                rolled_center((&first, first_inside), (&second, second_inside), at, radius)
                    .ok_or_else(|| too_large(&first))?
            }

            (_, true) => {
                rolled_center((&second, second_inside), (&first, first_inside), at, radius)
                    .ok_or_else(|| too_large(&second))?
            }

            _ => {
                let first_carrier = first
                    .carrier_toward(at, first_inside, radius)
                    .ok_or_else(|| too_large(&first))?;
                let second_carrier = second
                    .carrier_toward(at, second_inside, radius)
                    .ok_or_else(|| too_large(&second))?;
                centers(first_carrier, second_carrier, tolerance)
                    .into_iter()
                    .min_by(|a, b| a.distance(at).total_cmp(&b.distance(at)))
                    .ok_or_else(no_fit)?
            }
        };
        let touches = [first.touch(at, center), second.touch(at, center)];

        for (side, touch) in [&first, &second].into_iter().zip(touches) {
            if !side.reaches(at, touch, tolerance)
                || !side.holds_radius(center, radius, tolerance.max(RADIUS_SLACK * radius))
            {
                return Err(too_large(side));
            }
        }

        let [a, b] = touches;
        let from = direction_angle(a - center);

        let sweep = (direction_angle(b - center) - from).rem_euclid(TAU);
        let (arc, starts_on_first) = if sweep <= PI {
            (
                ArcGeometry {
                    center,
                    radius,
                    start_angle: from,
                    sweep,
                },
                true,
            )
        } else {
            (
                ArcGeometry {
                    center,
                    radius,
                    start_angle: direction_angle(b - center),
                    sweep: TAU - sweep,
                },
                false,
            )
        };
        Ok(Rounding {
            center,
            radius,
            touches,
            arc,
            starts_on_first,
        })
    }

    pub fn bevel(&self, corner: &Corner, size: &ChamferSize) -> Result<Bevel, FilletError> {
        let sides = self.corner_sides(corner)?;
        match size {
            ChamferSize::Equal(distance) => {
                self.bevel_by_distances(corner, &sides, [distance.value; 2])
            }

            ChamferSize::Distances { first, second } => {
                self.bevel_by_distances(corner, &sides, [first.value, second.value])
            }

            ChamferSize::DistanceAndAngle { distance, angle } => {
                self.bevel_by_angle(corner, &sides, distance.value, angle.value)
            }
        }
    }

    fn bevel_by_distances(
        &self,
        corner: &Corner,
        sides: &[Side; 2],
        distances: [f64; 2],
    ) -> Result<Bevel, FilletError> {
        let at = corner.position;
        let mut touches = [at; 2];

        for ((touch, side), distance) in touches.iter_mut().zip(sides).zip(distances) {
            *touch = self.touch_at(side, at, distance)?;
        }
        Ok(Bevel { distances, touches })
    }

    fn touch_at(&self, side: &Side, at: Point2, distance: f64) -> Result<Point2, FilletError> {
        if !(distance.is_finite() && distance > 0.0) {
            return Err(FilletError::DistanceNotPositive);
        }

        let tolerance = TOLERANCE * at.abs().max_element().max(distance).max(1.0);
        let too_far = || FilletError::TooFar {
            entity: side.curve,
            label: self.entity_label(side.curve),
        };
        let reached = side.at_distance(at, distance).ok_or_else(too_far)?;
        if side.reaches(at, reached, tolerance) {
            Ok(reached)
        } else {
            Err(too_far())
        }
    }

    fn bevel_by_angle(
        &self,
        corner: &Corner,
        sides: &[Side; 2],
        distance: f64,
        degrees: f64,
    ) -> Result<Bevel, FilletError> {
        if !(degrees.is_finite() && degrees > 0.0 && degrees < 180.0) {
            return Err(FilletError::AngleOutOfRange);
        }

        let [first, second] = sides;
        let at = corner.position;

        let first_touch = self.touch_at(first, at, distance)?;
        let toward_corner = first.heading_back(first_touch);
        let side = (at - first_touch).perp_dot(second.leaving);
        let turn = degrees.to_radians() * if side < 0.0 { -1.0 } else { 1.0 };

        let direction = Vector2::from_angle(turn).rotate(toward_corner);
        let tolerance = TOLERANCE * at.abs().max_element().max(distance).max(1.0);
        let misses = || FilletError::AngleMisses {
            first: self.entity_label(first.curve),
            second: self.entity_label(second.curve),
        };
        let ray = Carrier::Line {
            through: first_touch,
            direction,
        };

        let second_touch = second
            .ray_crossings(at, ray, tolerance)
            .into_iter()
            .filter(|found| (*found - first_touch).dot(direction) > tolerance)
            .min_by(|a, b| a.distance(first_touch).total_cmp(&b.distance(first_touch)))
            .ok_or_else(misses)?;

        if !second.reaches(at, second_touch, tolerance) {
            return Err(FilletError::TooFar {
                entity: second.curve,
                label: self.entity_label(second.curve),
            });
        }
        Ok(Bevel {
            distances: [distance, second_touch.distance(at)],
            touches: [first_touch, second_touch],
        })
    }

    pub fn distance_through(&self, corner: &Corner, point: Point2) -> Option<f64> {
        let [first, second] = self.corner_sides(corner).ok()?;

        let middle = (first.leaving + second.leaving) / 2.0;
        let reach = middle.length();
        let along = (point - corner.position).dot(middle.try_normalize()?);

        let distance = along / reach;
        (distance.is_finite() && distance > 0.0).then_some(distance)
    }

    pub fn chamfer(
        &mut self,
        corner: &Corner,
        size: &ChamferSize,
    ) -> Result<EntityId, FilletError> {
        let current = self.corner_at(corner.point)?;

        if current.curves != corner.curves {
            return Err(FilletError::NotJoined {
                first: self.entity_label(corner.curves[0]),
                second: self.entity_label(corner.curves[1]),
            });
        }

        let bevel = self.bevel(&current, size)?;
        let mut working = self.clone();

        let line = working.cut_corner(&current, &bevel, size)?;

        *self = working;
        Ok(line)
    }

    pub fn radius_through(&self, corner: &Corner, point: Point2) -> Option<f64> {
        let [first, second] = self.corner_sides(corner).ok()?;

        let half = first.leaving.angle_to(second.leaving).abs() / 2.0;
        let sine = half.sin();

        if !(sine > 0.0 && sine < 1.0) {
            return None;
        }

        let radius = point.distance(corner.position) * sine / (1.0 - sine);
        (radius.is_finite() && radius > 0.0).then_some(radius)
    }

    pub fn fillet(
        &mut self,
        corner: &Corner,
        radius: f64,
        value: Expression,
    ) -> Result<EntityId, FilletError> {
        let current = self.corner_at(corner.point)?;

        if current.curves != corner.curves {
            return Err(FilletError::NotJoined {
                first: self.entity_label(corner.curves[0]),
                second: self.entity_label(corner.curves[1]),
            });
        }

        let rounding = self.rounding(&current, radius)?;
        let mut working = self.clone();

        let arc = working
            .round_corner(&current, &rounding, value)
            .map_err(FilletError::Edit)?;

        *self = working;
        Ok(arc)
    }

    fn curve_ends(&self) -> Vec<(EntityId, EntityId, Point2)> {
        self.entities()
            .flat_map(|(curve, entity)| {
                let ends = match entity {
                    Entity::Line { start, end }
                    | Entity::Arc { start, end, .. }
                    | Entity::EllipticalArc { start, end, .. } => vec![*start, *end],
                    spline @ Entity::Spline { .. } => spline
                        .spline_ends()
                        .map_or_else(Vec::new, |(first, last)| vec![first, last]),
                    Entity::Point(_) | Entity::Circle { .. } | Entity::Ellipse { .. } => Vec::new(),
                };
                ends.into_iter()
                    .filter_map(move |end| Some((curve, end, self.point(end)?)))
            })
            .collect()
    }

    fn corner_sides(&self, corner: &Corner) -> Result<[Side; 2], FilletError> {
        let side = |curve: EntityId, end: EntityId| -> Result<Side, FilletError> {
            let not_line_or_arc = || FilletError::NotLineOrArc {
                entity: curve,
                label: self.entity_label(curve),
            };
            match self.entity(curve).ok_or_else(not_line_or_arc)? {
                Entity::Line { start, end: last } => {
                    let far = if *start == end { *last } else { *start };
                    let far = self.point(far).ok_or_else(not_line_or_arc)?;
                    let leaving = (far - corner.position)
                        .try_normalize()
                        .ok_or_else(not_line_or_arc)?;
                    Ok(Side {
                        curve,
                        leg: Leg::Line { far },
                        leaving,
                    })
                }

                Entity::Arc { start, .. } => {
                    let arc = self.arc(curve).ok_or_else(not_line_or_arc)?;
                    let corner_at_start = *start == end;
                    let radial = (corner.position - arc.center)
                        .try_normalize()
                        .ok_or_else(not_line_or_arc)?;

                    let leaving = if corner_at_start {
                        radial.perp()
                    } else {
                        -radial.perp()
                    };
                    Ok(Side {
                        curve,
                        leg: Leg::Arc {
                            arc,
                            corner_at_start,
                        },
                        leaving,
                    })
                }

                Entity::EllipticalArc { start, .. } => {
                    let ellipse = self.ellipse(curve).ok_or_else(not_line_or_arc)?;
                    let corner_at_start = *start == end;

                    let tangent = if corner_at_start {
                        ellipse.tangent_at(ellipse.start)
                    } else {
                        -ellipse.tangent_at(ellipse.end())
                    };
                    Ok(Side {
                        curve,
                        leg: Leg::Ellipse {
                            ellipse,
                            corner_at_start,
                        },
                        leaving: tangent.try_normalize().ok_or_else(not_line_or_arc)?,
                    })
                }

                Entity::Spline { .. } => {
                    let spline = self.spline(curve).ok_or_else(not_line_or_arc)?;
                    let (first, _) = self
                        .entity(curve)
                        .and_then(Entity::spline_ends)
                        .ok_or_else(not_line_or_arc)?;
                    let corner_at_start = first == end;

                    let leaving =
                        spline::leaving(&spline, corner_at_start).ok_or_else(not_line_or_arc)?;
                    Ok(Side {
                        curve,
                        leg: Leg::Spline {
                            spline,
                            corner_at_start,
                        },
                        leaving,
                    })
                }

                Entity::Point(_) | Entity::Circle { .. } | Entity::Ellipse { .. } => {
                    Err(not_line_or_arc())
                }
            }
        };
        let first = side(corner.curves[0], corner.ends[0])?;
        let second = side(corner.curves[1], corner.ends[1])?;

        if first.leaving.perp_dot(second.leaving).abs() <= SMOOTH_ANGLE {
            return Err(FilletError::NoCorner {
                first: self.entity_label(first.curve),
                second: self.entity_label(second.curve),
            });
        }
        Ok([first, second])
    }

    fn cut_corner(
        &mut self,
        corner: &Corner,
        bevel: &Bevel,
        size: &ChamferSize,
    ) -> Result<EntityId, FilletError> {
        let kept = corner.point;
        let construction = corner
            .curves
            .iter()
            .all(|curve| self.is_construction(*curve));
        let [first_touch, second_touch] = self
            .shorten_to(corner, bevel.touches)
            .map_err(FilletError::Edit)?;
        let line = EntityId::from_raw(self.next_id());

        self.insert_entity(
            line,
            Entity::Line {
                start: first_touch,
                end: second_touch,
            },
        )
        .map_err(FilletError::Edit)?;

        if construction {
            self.set_construction(line, true)
                .map_err(FilletError::Edit)?;
        }

        for curve in self.carried_curves(corner) {
            self.add_constraint(Constraint::Coincident(kept, curve))
                .map_err(FilletError::Edit)?;
        }

        let held = |touch: EntityId, value: &Dimensioned| Constraint::Distance {
            from: kept,
            to: touch,
            value: value.expression.clone(),
        };
        let mut dimensions = Vec::new();

        match size {
            ChamferSize::Equal(distance) => {
                dimensions.push(held(first_touch, distance));
                dimensions.push(held(second_touch, distance));
            }

            ChamferSize::Distances { first, second } => {
                dimensions.push(held(first_touch, first));
                dimensions.push(held(second_touch, second));
            }

            ChamferSize::DistanceAndAngle { distance, angle } => {
                dimensions.push(held(first_touch, distance));
                dimensions.push(self.cut_angle(corner.curves[0], line, angle)?);
            }
        }

        for dimension in dimensions {
            self.add_constraint(dimension).map_err(FilletError::Edit)?;
        }
        Ok(line)
    }

    fn cut_angle(
        &self,
        curve: EntityId,
        line: EntityId,
        angle: &Dimensioned,
    ) -> Result<Constraint, FilletError> {
        let holds = |candidate: &Constraint| {
            self.check_constraint(candidate).is_ok()
                && self
                    .measured(candidate)
                    .is_some_and(|found| (found - angle.value).abs() <= ANGLE_TOLERANCE)
        };
        [false, true]
            .into_iter()
            .flat_map(|reversed| {
                [(curve, line), (line, curve)]
                    .into_iter()
                    .map(move |(from, to)| (from, to, reversed))
            })
            .map(|(from, to, reversed)| Constraint::Angle {
                from,
                to,
                reversed,
                value: angle.expression.clone(),
            })
            .find(holds)
            .ok_or_else(|| FilletError::AngleNotHeld {
                curve,
                label: self.entity_label(curve),
            })
    }

    fn shorten_to(
        &mut self,
        corner: &Corner,
        touches: [Point2; 2],
    ) -> Result<[EntityId; 2], SketchError> {
        let kept = corner.point;
        let [first, second] = corner.curves;

        let equal = self.detach_equal_lines(first, second)?;
        let mut shortened = [kept; 2];

        for (((curve, end), touch), slot) in corner
            .curves
            .iter()
            .zip(corner.ends)
            .zip(touches)
            .zip(shortened.iter_mut())
        {
            let moved = self.try_add_point(touch)?;
            let entity = self
                .entity(*curve)
                .cloned()
                .ok_or(SketchError::NoSuchEntity(*curve))?;

            if matches!(entity, Entity::Spline { .. }) {
                self.cut_spline_end(*curve, end, moved)?;
                *slot = moved;
                continue;
            }

            let is_line = matches!(entity, Entity::Line { .. });
            let reshaped = match entity {
                Entity::Line { start, end: last } if start == end => Entity::Line {
                    start: moved,
                    end: last,
                },
                Entity::Line { start, .. } => Entity::Line { start, end: moved },
                Entity::Arc {
                    center,
                    start,
                    end: last,
                } if start == end => Entity::Arc {
                    center,
                    start: moved,
                    end: last,
                },
                Entity::Arc { center, start, .. } => Entity::Arc {
                    center,
                    start,
                    end: moved,
                },
                Entity::EllipticalArc {
                    center,
                    major,
                    minor_radius,
                    start,
                    end: last,
                } if start == end => Entity::EllipticalArc {
                    center,
                    major,
                    minor_radius,
                    start: moved,
                    end: last,
                },
                Entity::EllipticalArc {
                    center,
                    major,
                    minor_radius,
                    start,
                    ..
                } => Entity::EllipticalArc {
                    center,
                    major,
                    minor_radius,
                    start,
                    end: moved,
                },
                other => other,
            };

            self.restructure(*curve, reshaped, &[], |constraint| {
                if is_line {
                    keeps_length(constraint)
                } else {
                    keeps_sweep(constraint)
                }
            })?;
            *slot = moved;
        }

        for end in corner.ends {
            if end != kept {
                self.merge_point(end, kept)?;
            }
        }

        self.restore_equal_lines(first, second, equal)?;
        Ok(shortened)
    }

    fn round_corner(
        &mut self,
        corner: &Corner,
        rounding: &Rounding,
        value: Expression,
    ) -> Result<EntityId, SketchError> {
        let kept = corner.point;
        let construction = corner
            .curves
            .iter()
            .all(|curve| self.is_construction(*curve));
        let shortened = self.shorten_to(corner, rounding.touches)?;
        let center = self.try_add_point(rounding.center)?;
        let first_end = self.try_add_point(rounding.arc.point_at(rounding.arc.start_angle))?;
        let last_end = self.try_add_point(rounding.arc.point_at(rounding.arc.end_angle()))?;
        let arc = EntityId::from_raw(self.next_id());

        self.insert_entity(
            arc,
            Entity::Arc {
                center,
                start: first_end,
                end: last_end,
            },
        )?;

        if construction {
            self.set_construction(arc, true)?;
        }

        let (on_first, on_second) = if rounding.starts_on_first {
            (first_end, last_end)
        } else {
            (last_end, first_end)
        };
        let [first_touch, second_touch] = shortened;

        self.add_constraint(Constraint::Coincident(first_touch, on_first))?;
        self.add_constraint(Constraint::Coincident(second_touch, on_second))?;

        for curve in corner.curves {
            self.add_constraint(Constraint::Tangent(curve, arc))?;
        }

        self.add_constraint(Constraint::Radius { entity: arc, value })?;

        let carried = self.carried_curves(corner);
        let sharp_is_unheld = carried.len() < corner.curves.len()
            && self.constraints_using(kept).is_empty()
            && self.entities_using(kept).is_empty();

        if sharp_is_unheld {
            self.remove_unused_entity(kept)?;
            return Ok(arc);
        }

        for curve in carried {
            self.add_constraint(Constraint::Coincident(kept, curve))?;
        }
        Ok(arc)
    }

    fn carried_curves(&self, corner: &Corner) -> Vec<EntityId> {
        corner
            .curves
            .into_iter()
            .filter(|curve| !matches!(self.entity(*curve), Some(Entity::Spline { .. })))
            .collect()
    }

    fn merge_point(&mut self, from: EntityId, into: EntityId) -> Result<(), SketchError> {
        for id in self.constraints_using(from) {
            let moved = self.detach_constraint(id)?.with_entity_replaced(from, into);
            let duplicate = self
                .active_constraints()
                .any(|(_, existing)| *existing == moved.constraint);

            if !duplicate && self.check_constraint(&moved.constraint).is_ok() {
                self.attach_constraint(id, moved)?;
            }
        }

        if self.entities_using(from).is_empty() {
            self.remove_unused_entity(from)?;
        }
        Ok(())
    }
}

fn rolled_center(
    (rolling, rolling_inside): (&Side, Vector2),
    (other, other_inside): (&Side, Vector2),
    corner: Point2,
    radius: f64,
) -> Option<Point2> {
    let center_at = |turned: f64| {
        let on = rolling.along(turned)?;
        Some(on + rolling.inward(corner, rolling_inside, on) * radius)
    };
    let turned = first_root(rolling.span(), |turned| {
        center_at(turned).map_or(f64::NAN, |center| {
            other.level(corner, other_inside, center) - radius
        })
    })?;
    center_at(turned)
}

fn tolerance_at(position: Point2) -> f64 {
    TOLERANCE * position.abs().max_element().max(1.0)
}

pub(crate) fn centers(first: Carrier, second: Carrier, tolerance: f64) -> Vec<Point2> {
    match (first, second) {
        (
            Carrier::Line { through, direction },
            Carrier::Line {
                through: other,
                direction: other_direction,
            },
        ) => {
            let turn = direction.perp_dot(other_direction);

            if turn.abs() <= SMOOTH_ANGLE {
                return Vec::new();
            }
            vec![through + direction * ((other - through).perp_dot(other_direction) / turn)]
        }

        (line @ Carrier::Line { .. }, Carrier::Circle { center, radius })
        | (Carrier::Circle { center, radius }, line @ Carrier::Line { .. }) => {
            intersect::crossings(line, &Shape::Circle { center, radius }, tolerance)
        }

        (circle @ Carrier::Circle { .. }, Carrier::Circle { center, radius }) => {
            intersect::crossings(circle, &Shape::Circle { center, radius }, tolerance)
        }
    }
}

#[cfg(test)]
mod tests;
