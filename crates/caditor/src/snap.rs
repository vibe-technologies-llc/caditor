use std::{
    cell::LazyCell,
    collections::{BTreeMap, BTreeSet},
    f64::consts::TAU,
};

use caditor_geometry::{Point2, Vector2, larger};
use caditor_sketch::{
    ArcGeometry, Constraint, EllipseEnd, EllipseGeometry, Entity, EntityId, PointTarget, Quadrant,
    Sketch,
};

use crate::{
    body_snap::{BodySnaps, BodyTarget},
    inference::{Inference, Inferences},
    snap_index::{Scope, SnapIndex},
};

pub const POINT_TOLERANCE: f64 = 8.0;
pub const CURVE_TOLERANCE: f64 = 6.0;
pub const HELD_POINT_PULL: f64 = 3.0 * POINT_TOLERANCE;
pub const HELD_CURVE_PULL: f64 = 3.0 * CURVE_TOLERANCE;
pub const POINT_PULL_ALONG_CURVE: f64 = 2.0 * POINT_TOLERANCE;
const LYING_ON_CURVE: f64 = 0.5;
pub const ON_THE_GRID: &str = "On the grid";
pub const NOT_KEPT_THERE: &str = ", not kept there";
const ON_CIRCLE_TOLERANCE: f64 = 1e-9;
const ON_GRID_TOLERANCE: f64 = 1e-9;
const PARALLEL_TOLERANCE: f64 = 1e-12;

pub trait Screen {
    fn to_screen(&self, point: Point2) -> Option<Vector2>;

    fn to_sketch(&self, _point: Vector2) -> Option<Point2> {
        None
    }

    fn is_shown(&self, _point: Point2) -> bool {
        true
    }

    fn kept(&self, from: Point2, to: Point2) -> Option<(Point2, Point2)> {
        Some((from, to))
    }

    fn reach_on_sketch(&self, _centre: Vector2, _radius: f64) -> Option<(Point2, Point2)> {
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Right,
    Top,
    Left,
    Bottom,
}

impl Side {
    const ALL: [Self; 4] = [Self::Right, Self::Top, Self::Left, Self::Bottom];

    fn outward(self) -> Vector2 {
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
            Self::Right => "Right",
            Self::Top => "Top",
            Self::Left => "Left",
            Self::Bottom => "Bottom",
        }
    }

    fn quadrant(self) -> Quadrant {
        match self {
            Self::Right => Quadrant::Right,
            Self::Top => Quadrant::Top,
            Self::Left => Quadrant::Left,
            Self::Bottom => Quadrant::Bottom,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Pending(usize),
    Point(EntityId),
    Curve(EntityId),
    Extension(EntityId),
    Midpoint(EntityId),
    Quadrant {
        curve: EntityId,
        centre: EntityId,
        side: Side,
    },
    AxisEnd {
        curve: EntityId,
        centre: EntityId,
        major: EntityId,
        end: EllipseEnd,
    },
    Tangent(EntityId),
    Intersection(EntityId, EntityId),
    Centre {
        outline: EntityId,
        corners: (EntityId, EntityId),
    },
    Centroid(EntityId),
    Body(BodyTarget),
    BodyMidway(BodyTarget, BodyTarget),
}

impl Target {
    #[cfg(test)]
    pub fn min_ordered(self) -> Self {
        match self {
            Self::Intersection(a, b) => Self::Intersection(a.min(b), a.max(b)),
            other => other,
        }
    }

    pub fn label(self, sketch: &Sketch) -> String {
        match self {
            Self::Pending(_) => "Stop here".to_owned(),
            Self::Point(EntityId::ORIGIN) => "Origin".to_owned(),
            Self::Midpoint(line) => format!("Midpoint of {}", sketch.entity_label(line)),

            Self::Quadrant { curve, side, .. } => {
                format!("{} of {}", side.name(), sketch.entity_label(curve))
            }

            Self::AxisEnd { curve, end, .. } => {
                let label = sketch.entity_label(curve);
                match end {
                    EllipseEnd::Major => format!("End of the major axis of {label}"),
                    EllipseEnd::FarMajor => format!("Far end of the major axis of {label}"),

                    EllipseEnd::Minor | EllipseEnd::FarMinor => {
                        format!("End of the minor axis of {label}")
                    }
                }
            }

            Self::Tangent(curve) => format!("Tangent to {}", sketch.entity_label(curve)),

            Self::Centre { outline, .. } => {
                format!("Centre of the outline of {}", sketch.entity_label(outline))
            }

            Self::Centroid(outline) => {
                format!("Centre of the outline of {}", sketch.entity_label(outline))
            }

            Self::Intersection(first, second) => format!(
                "Crossing of {} and {}",
                sketch.entity_label(first),
                sketch.entity_label(second)
            ),

            Self::Point(entity) | Self::Curve(entity) => {
                format!("On {}", sketch.entity_label(entity))
            }

            Self::Extension(line) => {
                format!("On the extension of {}", sketch.entity_label(line))
            }

            Self::Body(_) => "On a body".to_owned(),
            Self::BodyMidway(..) => "Midway between two points of a body".to_owned(),
        }
    }

    pub fn point_target(self, sketch: &Sketch) -> Option<PointTarget> {
        match self {
            Self::Point(point) => Some(PointTarget::Point(point)),
            Self::Midpoint(curve) => Some(PointTarget::Middle(curve)),
            Self::Quadrant { curve, side, .. } => Some(PointTarget::Quadrant {
                curve,
                side: side.quadrant(),
            }),
            Self::AxisEnd { curve, end, .. } => Some(PointTarget::EllipseEnd {
                ellipse: curve,
                end,
            }),
            Self::Intersection(first, second) => Some(PointTarget::Crossing(first, second)),
            Self::Centre {
                corners: (first, second),
                ..
            } => Some(PointTarget::Centroid(vec![first, second])),
            Self::Centroid(outline) => centroid_members(sketch, outline).map(PointTarget::Centroid),
            Self::Pending(_)
            | Self::Curve(_)
            | Self::Extension(_)
            | Self::Tangent(_)
            | Self::Body(_)
            | Self::BodyMidway(..) => None,
        }
    }

    pub fn joins(self, sketch: &Sketch, point: EntityId) -> Vec<Constraint> {
        match self {
            Self::Pending(_) | Self::Body(_) | Self::BodyMidway(..) => Vec::new(),
            Self::Centroid(outline) => centroid_members(sketch, outline)
                .map(|corners| Constraint::Centroid { point, corners })
                .into_iter()
                .collect(),
            Self::Midpoint(curve) => vec![Constraint::Midpoint { point, curve }],
            Self::Quadrant {
                curve,
                centre,
                side,
            } => vec![
                Constraint::Coincident(point, curve),
                if side.is_level() {
                    Constraint::HorizontalPoints(point, centre.into())
                } else {
                    Constraint::VerticalPoints(point, centre.into())
                },
            ],
            Self::AxisEnd {
                curve,
                centre,
                major,
                end,
            } => match end {
                EllipseEnd::Major => vec![Constraint::Coincident(point, major)],
                EllipseEnd::FarMajor => vec![Constraint::Symmetric {
                    first: major,
                    second: point,
                    about: centre,
                }],
                EllipseEnd::Minor | EllipseEnd::FarMinor => vec![
                    Constraint::Coincident(point, curve),
                    Constraint::OnMinorAxis {
                        point,
                        ellipse: curve,
                    },
                ],
            },
            Self::Centre {
                corners: (first, second),
                ..
            } => vec![Constraint::Symmetric {
                first,
                second,
                about: point,
            }],
            Self::Intersection(first, second) => vec![
                Constraint::Coincident(point, first),
                Constraint::Coincident(point, second),
            ],
            Self::Point(entity)
            | Self::Curve(entity)
            | Self::Extension(entity)
            | Self::Tangent(entity) => vec![Constraint::Coincident(point, entity)],
        }
    }

    pub fn involved(self) -> impl Iterator<Item = EntityId> {
        let involved = match self {
            Self::Pending(_) | Self::Body(_) | Self::BodyMidway(..) => [None, None, None],
            Self::Quadrant { curve, centre, .. } => [Some(curve), Some(centre), None],
            Self::AxisEnd {
                curve,
                centre,
                major,
                ..
            } => [Some(curve), Some(centre), Some(major)],
            Self::Centre {
                outline,
                corners: (first, second),
            } => [Some(outline), Some(first), Some(second)],
            Self::Intersection(first, second) => [Some(first), Some(second), None],
            Self::Point(entity)
            | Self::Curve(entity)
            | Self::Extension(entity)
            | Self::Midpoint(entity)
            | Self::Tangent(entity)
            | Self::Centroid(entity) => [Some(entity), None, None],
        };
        involved.into_iter().flatten()
    }

    pub fn touches(self, ignored: &[EntityId]) -> bool {
        self.involved().any(|entity| ignored.contains(&entity))
    }

    pub fn has_several_places(self) -> bool {
        matches!(self, Self::Intersection(..))
    }

    pub fn is_point_like(self) -> bool {
        match self {
            Self::Curve(_) | Self::Extension(_) => false,
            Self::Body(body) => body.part.is_point_like(),
            Self::Pending(_)
            | Self::Point(_)
            | Self::Midpoint(_)
            | Self::Quadrant { .. }
            | Self::AxisEnd { .. }
            | Self::Tangent(_)
            | Self::Intersection(..)
            | Self::Centre { .. }
            | Self::Centroid(_)
            | Self::BodyMidway(..) => true,
        }
    }

    pub fn second_entity(self) -> Option<EntityId> {
        match self {
            Self::Intersection(_, second) => Some(second),
            Self::Pending(_)
            | Self::Point(_)
            | Self::Curve(_)
            | Self::Extension(_)
            | Self::Midpoint(_)
            | Self::Quadrant { .. }
            | Self::AxisEnd { .. }
            | Self::Tangent(_)
            | Self::Centre { .. }
            | Self::Centroid(_)
            | Self::Body(_)
            | Self::BodyMidway(..) => None,
        }
    }

    pub fn entity(self) -> Option<EntityId> {
        match self {
            Self::Pending(_) | Self::Body(_) | Self::BodyMidway(..) => None,
            Self::Point(entity)
            | Self::Curve(entity)
            | Self::Extension(entity)
            | Self::Midpoint(entity)
            | Self::Quadrant { curve: entity, .. }
            | Self::AxisEnd { curve: entity, .. }
            | Self::Tangent(entity)
            | Self::Intersection(entity, _)
            | Self::Centroid(entity)
            | Self::Centre {
                outline: entity, ..
            } => Some(entity),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Snapped {
    pub position: Point2,
    pub target: Target,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pointer {
    pub screen: Vector2,
    pub sketch: Point2,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Accept {
    Anything,
    Points,
    OnCircle { center: Point2, radius: f64 },
}

impl Accept {
    fn at(self, position: Point2) -> bool {
        match self {
            Self::Anything | Self::Points => true,
            Self::OnCircle { center, radius } => on_circle(center, radius, position),
        }
    }
}

#[cfg(test)]
pub fn resolve(
    sketch: &Sketch,
    screen: &impl Screen,
    pointer: Pointer,
    pending: &[(usize, Point2)],
    accept: Accept,
    extended: &[EntityId],
    ignored: &[EntityId],
) -> Option<Snapped> {
    let lookup = Lookup {
        pending,
        accept,
        extended,
        ignored,
        bodies: None,
        index: None,
        inferred: Inferences::default(),
    };
    resolve_inferring(sketch, screen, pointer, lookup)
}

pub fn resolve_inferring(
    sketch: &Sketch,
    screen: &impl Screen,
    pointer: Pointer,
    lookup: Lookup,
) -> Option<Snapped> {
    let Lookup {
        pending,
        accept,
        extended,
        ignored,
        index,
        inferred,
        ..
    } = lookup;
    let scope = Scope::around(index, sketch, screen, [(pointer.screen, SCOPE_REACH)]);

    let nearest = |candidates: Vec<Snapped>, tolerance: f64| {
        nearest_within(candidates, screen, pointer, ignored, inferred, tolerance)
            .map(|(_, candidate)| candidate)
    };
    let near_curves = LazyCell::new(|| curves(sketch, &scope, pointer.sketch));
    let crossings_near = LazyCell::new(|| {
        if inferred.allows(Inference::Intersection) {
            intersections(sketch, near_curves.as_slice(), screen, pointer, ignored)
        } else {
            Vec::new()
        }
    });
    nearest(pending_snaps(pending), POINT_TOLERANCE)
        .or_else(|| nearest(accepted_points(sketch, &scope, accept), POINT_TOLERANCE))
        .or_else(|| match accept {
            Accept::Anything => nearest(midpoints(sketch, &scope), POINT_TOLERANCE)
                .or_else(|| {
                    nearest(
                        scope.centres(sketch, &|id| ignored.contains(&id)),
                        POINT_TOLERANCE,
                    )
                })
                .or_else(|| nearest(crossings_near.to_vec(), POINT_TOLERANCE))
                .or_else(|| nearest(quadrants(sketch, &scope), POINT_TOLERANCE))
                .or_else(|| nearest(axis_ends(sketch, &scope), POINT_TOLERANCE)),
            Accept::Points | Accept::OnCircle { .. } => None,
        })
        .or_else(|| match accept {
            Accept::Anything => nearest(near_curves.to_vec(), CURVE_TOLERANCE)
                .map(|on_curve| {
                    let along = |candidates: Vec<Snapped>| {
                        candidates
                            .into_iter()
                            .filter(|candidate| {
                                screen.to_screen(candidate.position).is_some_and(|at| {
                                    at.distance(pointer.screen) <= POINT_PULL_ALONG_CURVE
                                }) && lies_on(sketch, screen, on_curve.target, candidate.position)
                            })
                            .collect::<Vec<_>>()
                    };
                    nearest(
                        along(accepted_points(sketch, &scope, accept)),
                        POINT_PULL_ALONG_CURVE,
                    )
                    .or_else(|| nearest(along(midpoints(sketch, &scope)), POINT_PULL_ALONG_CURVE))
                    .or_else(|| nearest(along(crossings_near.to_vec()), POINT_PULL_ALONG_CURVE))
                    .or_else(|| nearest(along(quadrants(sketch, &scope)), POINT_PULL_ALONG_CURVE))
                    .unwrap_or(on_curve)
                })
                .or_else(|| {
                    nearest(
                        extensions(sketch, extended, pointer.sketch),
                        CURVE_TOLERANCE,
                    )
                }),
            Accept::Points => None,

            Accept::OnCircle { center, radius } => {
                nearest(crossings(sketch, &scope, center, radius), CURVE_TOLERANCE)
            }
        })
}

#[derive(Clone, Copy, Debug)]
pub struct Lookup<'a> {
    pub pending: &'a [(usize, Point2)],
    pub accept: Accept,
    pub extended: &'a [EntityId],
    pub ignored: &'a [EntityId],
    pub bodies: Option<&'a BodySnaps>,
    pub index: Option<&'a SnapIndex>,
    pub inferred: Inferences,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hold {
    pub grid: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Held {
    Target(Snapped),
    Grid(Point2),
}

pub fn held(
    sketch: &Sketch,
    screen: &impl Screen,
    pointer: Pointer,
    lookup: Lookup,
    grid: Option<f64>,
) -> Option<Held> {
    let crossing = grid.and_then(|spacing| grid_crossing(spacing, screen, pointer));
    let scope = Scope::around(
        lookup.index,
        sketch,
        screen,
        [(pointer.screen, SCOPE_REACH)],
    );
    let pull = |widest: f64| crossing.map_or(widest, |(offset, _)| widest.min(offset));
    let nearest = |candidates: Vec<Snapped>, tolerance: f64| {
        nearest_within(
            candidates,
            screen,
            pointer,
            lookup.ignored,
            lookup.inferred,
            tolerance,
        )
        .map(|(_, candidate)| candidate)
    };
    let mut point_like = pending_snaps(lookup.pending);

    point_like.extend(accepted_points(sketch, &scope, lookup.accept));

    let curve_like = match lookup.accept {
        Accept::Anything => {
            point_like.extend(midpoints(sketch, &scope));
            point_like.extend(scope.centres(sketch, &|id| lookup.ignored.contains(&id)));

            let mut curve_like = curves(sketch, &scope, pointer.sketch);

            if lookup.inferred.allows(Inference::Intersection) {
                point_like.extend(intersections(
                    sketch,
                    &curve_like,
                    screen,
                    pointer,
                    lookup.ignored,
                ));
            }

            point_like.extend(quadrants(sketch, &scope));
            point_like.extend(axis_ends(sketch, &scope));
            curve_like.extend(extensions(sketch, lookup.extended, pointer.sketch));
            curve_like
        }

        Accept::Points => Vec::new(),
        Accept::OnCircle { center, radius } => crossings(sketch, &scope, center, radius),
    };
    let on_grid = |snapped: Snapped| {
        let combined = grid
            .and_then(|spacing| grid_crossing_on(sketch, lookup.bodies, snapped, spacing))
            .filter(|candidate| lookup.accept.at(candidate.position))
            .filter(|candidate| {
                crossing.is_some_and(|(offset, _)| {
                    screen
                        .to_screen(candidate.position)
                        .is_some_and(|at| at.distance(pointer.screen) <= offset)
                })
            });
        combined.unwrap_or(snapped)
    };

    let on_curve = || nearest(curve_like, pull(HELD_CURVE_PULL)).map(on_grid);
    let body_point = || {
        lookup.bodies?.point_within(
            screen,
            pointer,
            lookup.accept,
            lookup.inferred,
            pull(HELD_POINT_PULL),
        )
    };
    let body_edge = || {
        lookup
            .bodies?
            .edge_within(
                screen,
                pointer,
                lookup.accept,
                lookup.inferred,
                pull(HELD_CURVE_PULL),
            )
            .map(on_grid)
    };
    nearest(point_like, pull(HELD_POINT_PULL))
        .or_else(body_point)
        .or_else(on_curve)
        .or_else(body_edge)
        .map(Held::Target)
        .or(crossing.map(|(_, position)| Held::Grid(position)))
}

fn grid_crossing_on(
    sketch: &Sketch,
    bodies: Option<&BodySnaps>,
    snapped: Snapped,
    spacing: f64,
) -> Option<Snapped> {
    let crossing = (snapped.position / spacing).round() * spacing;
    let foot = match snapped.target {
        Target::Curve(axis) if axis == EntityId::HORIZONTAL_AXIS => Point2::new(crossing.x, 0.0),
        Target::Curve(axis) if axis == EntityId::VERTICAL_AXIS => Point2::new(0.0, crossing.y),
        Target::Curve(curve) => closest_on(sketch, curve, sketch.entity(curve)?, crossing)?,

        Target::Extension(line) => {
            let (start, end) = sketch.line_endpoints(line)?;

            let along = end - start;
            let length_squared = along.length_squared();

            if length_squared == 0.0 {
                return None;
            }
            start + along * ((crossing - start).dot(along) / length_squared)
        }

        Target::Pending(_)
        | Target::Point(_)
        | Target::Midpoint(_)
        | Target::Quadrant { .. }
        | Target::AxisEnd { .. }
        | Target::Tangent(_)
        | Target::Intersection(..)
        | Target::Centre { .. }
        | Target::Centroid(_)
        | Target::BodyMidway(..) => return None,
        Target::Body(target) => bodies?.foot(target, crossing)?,
    };

    let on = foot.distance(crossing) <= ON_GRID_TOLERANCE * (1.0 + crossing.abs().max_element());
    on.then_some(Snapped {
        position: crossing,
        target: snapped.target,
    })
}

pub fn grid_crossing(
    spacing: f64,
    screen: &impl Screen,
    pointer: Pointer,
) -> Option<(f64, Point2)> {
    let crossing = (pointer.sketch / spacing).round() * spacing;
    let offset = screen.to_screen(crossing)?.distance(pointer.screen);
    Some((offset, crossing))
}

pub fn nearby_grid_crossing(
    spacing: f64,
    screen: &impl Screen,
    pointer: Pointer,
) -> Option<Point2> {
    let (offset, crossing) = grid_crossing(spacing, screen, pointer)?;
    (offset <= POINT_TOLERANCE).then_some(crossing)
}

fn pending_snaps(pending: &[(usize, Point2)]) -> Vec<Snapped> {
    pending
        .iter()
        .map(|(index, position)| Snapped {
            position: *position,
            target: Target::Pending(*index),
        })
        .collect()
}

fn accepted_points(sketch: &Sketch, scope: &Scope, accept: Accept) -> Vec<Snapped> {
    points_where(sketch, scope, &|position| accept.at(position))
}

pub fn point_within(
    (sketch, index): (&Sketch, Option<&SnapIndex>),
    screen: &impl Screen,
    pointer: Pointer,
    ignored: &[EntityId],
    inferred: Inferences,
    tolerance: f64,
    wanted: &impl Fn(Point2) -> bool,
) -> Option<Snapped> {
    let scope = Scope::around(index, sketch, screen, [(pointer.screen, tolerance)]);
    nearest_within(
        points_where(sketch, &scope, wanted),
        screen,
        pointer,
        ignored,
        inferred,
        tolerance,
    )
    .map(|(_, candidate)| candidate)
}

fn nearest_within(
    candidates: Vec<Snapped>,
    screen: &impl Screen,
    pointer: Pointer,
    ignored: &[EntityId],
    inferred: Inferences,
    tolerance: f64,
) -> Option<(f64, Snapped)> {
    candidates
        .into_iter()
        .filter(|candidate| inferred.allows_target(candidate.target))
        .filter(|candidate| !candidate.target.touches(ignored))
        .filter_map(|candidate| {
            let offset = screen
                .to_screen(candidate.position)?
                .distance(pointer.screen);
            (offset <= tolerance).then_some((offset, candidate))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
}

pub fn on_circle(center: Point2, radius: f64, point: Point2) -> bool {
    (point.distance(center) - radius).abs() <= ON_CIRCLE_TOLERANCE * radius.max(1.0)
}

pub fn points(sketch: &Sketch) -> Vec<Snapped> {
    points_where(sketch, &Scope::whole(), &|_| true)
}

fn points_where(sketch: &Sketch, scope: &Scope, wanted: &impl Fn(Point2) -> bool) -> Vec<Snapped> {
    let origin = Snapped {
        position: Point2::ZERO,
        target: Target::Point(EntityId::ORIGIN),
    };
    let drawn = scope
        .entities(sketch)
        .filter_map(|(id, entity)| match entity {
            Entity::Point(position) => Some(Snapped {
                position: *position,
                target: Target::Point(id),
            }),
            Entity::Line { .. }
            | Entity::Circle { .. }
            | Entity::Arc { .. }
            | Entity::Spline { .. }
            | Entity::Ellipse { .. }
            | Entity::EllipticalArc { .. } => None,
        });
    std::iter::once(origin)
        .chain(drawn)
        .filter(|snapped| wanted(snapped.position))
        .collect()
}

const NEAR_CURVE_PIXELS: f64 = 4.0 * POINT_TOLERANCE;
const MAX_CROSSING_CURVES: usize = 12;
pub const SCOPE_REACH: f64 = NEAR_CURVE_PIXELS;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Geometry {
    Infinite(Point2, Vector2),
    Segment(Point2, Point2),
    Circle(Point2, f64),
    Arc(ArcGeometry),
}

fn geometry(sketch: &Sketch, id: EntityId) -> Option<Geometry> {
    if id == EntityId::HORIZONTAL_AXIS {
        return Some(Geometry::Infinite(Point2::ZERO, Vector2::X));
    }

    if id == EntityId::VERTICAL_AXIS {
        return Some(Geometry::Infinite(Point2::ZERO, Vector2::Y));
    }
    match sketch.entity(id)? {
        Entity::Line { .. } => sketch
            .line_endpoints(id)
            .map(|(start, end)| Geometry::Segment(start, end)),
        Entity::Circle { .. } => sketch
            .circle(id)
            .map(|(center, radius)| Geometry::Circle(center, radius)),
        Entity::Arc { .. } => sketch.arc(id).map(Geometry::Arc),
        Entity::Point(_)
        | Entity::Spline { .. }
        | Entity::Ellipse { .. }
        | Entity::EllipticalArc { .. } => None,
    }
}

fn straight(geometry: Geometry) -> Option<(Point2, Vector2, bool)> {
    match geometry {
        Geometry::Infinite(through, along) => Some((through, along, false)),
        Geometry::Segment(start, end) => Some((start, end - start, true)),
        Geometry::Circle(..) | Geometry::Arc(_) => None,
    }
}

fn round(geometry: Geometry) -> Option<(Point2, f64, Option<ArcGeometry>)> {
    match geometry {
        Geometry::Circle(center, radius) => Some((center, radius, None)),
        Geometry::Arc(arc) => Some((arc.center, arc.radius, Some(arc))),
        Geometry::Infinite(..) | Geometry::Segment(..) => None,
    }
}

fn hits(first: Geometry, second: Geometry) -> Vec<Point2> {
    let on_arc = |arc: Option<ArcGeometry>, position: &Point2| {
        arc.is_none_or(|arc| within_sweep(&arc, *position))
    };
    match (
        straight(first),
        straight(second),
        round(first),
        round(second),
    ) {
        (Some((through, along, bounded)), Some((origin, direction, other_bounded)), _, _) => {
            let Some((fraction, position)) = straight_crossing(through, along, origin, direction)
            else {
                return Vec::new();
            };
            let own = (position - through).dot(along) / along.length_squared();
            let inside = |bounded: bool, fraction: f64| !bounded || (0.0..=1.0).contains(&fraction);
            (inside(bounded, own) && inside(other_bounded, fraction))
                .then_some(position)
                .into_iter()
                .collect()
        }

        (Some((through, along, bounded)), None, None, Some((center, radius, arc)))
        | (None, Some((through, along, bounded)), Some((center, radius, arc)), None) => {
            line_crossings(through, along, center, radius)
                .into_iter()
                .filter(|(fraction, _)| !bounded || (0.0..=1.0).contains(fraction))
                .map(|(_, position)| position)
                .filter(|position| on_arc(arc, position))
                .collect()
        }

        (None, None, Some((center, radius, arc)), Some((other, other_radius, other_arc))) => {
            circle_crossings(center, radius, other, other_radius)
                .into_iter()
                .filter(|position| on_arc(arc, position) && on_arc(other_arc, position))
                .collect()
        }

        _ => Vec::new(),
    }
}

fn intersections(
    sketch: &Sketch,
    curves: &[Snapped],
    screen: &impl Screen,
    pointer: Pointer,
    ignored: &[EntityId],
) -> Vec<Snapped> {
    let mut near: Vec<(f64, EntityId, Option<Geometry>)> = curves
        .iter()
        .filter_map(|candidate| {
            let Target::Curve(id) = candidate.target else {
                return None;
            };

            if ignored.contains(&id) {
                return None;
            }

            let distance = screen
                .to_screen(candidate.position)?
                .distance(pointer.screen);
            (distance <= NEAR_CURVE_PIXELS).then_some((distance, id, geometry(sketch, id)))
        })
        .collect();

    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    near.truncate(MAX_CROSSING_CURVES);

    let mut found = Vec::new();

    for (index, first) in near.iter().enumerate() {
        for second in near.iter().skip(index + 1) {
            let (low, high) = if first.1 <= second.1 {
                (first.1, second.1)
            } else {
                (second.1, first.1)
            };

            found.extend(
                crossed(sketch, (first.1, first.2), (second.1, second.2))
                    .into_iter()
                    .map(|position| Snapped {
                        position,
                        target: Target::Intersection(low, high),
                    }),
            );
        }
    }
    found
}

fn crossed(
    sketch: &Sketch,
    (first, first_geometry): (EntityId, Option<Geometry>),
    (second, second_geometry): (EntityId, Option<Geometry>),
) -> Vec<Point2> {
    match (first_geometry, second_geometry) {
        (Some(first_geometry), Some(second_geometry)) => hits(first_geometry, second_geometry),
        (None, Some(_)) => sketch.curve_crossings(first, second),
        (Some(_), None) | (None, None) => sketch.curve_crossings(second, first),
    }
}

fn middle(sketch: &Sketch, id: EntityId, entity: &Entity) -> Option<Point2> {
    match entity {
        Entity::Line { .. } => {
            let (start, end) = sketch.line_endpoints(id)?;
            Some(start.midpoint(end))
        }

        Entity::Arc { .. } => {
            let arc = sketch.arc(id)?;
            Some(arc.point_at(arc.start_angle + arc.sweep / 2.0))
        }

        Entity::EllipticalArc { .. } => {
            let ellipse = sketch.ellipse(id)?;
            Some(ellipse.point_at(ellipse.start + ellipse.sweep / 2.0))
        }

        Entity::Point(_)
        | Entity::Circle { .. }
        | Entity::Spline { .. }
        | Entity::Ellipse { .. } => None,
    }
}

fn midpoints(sketch: &Sketch, scope: &Scope) -> Vec<Snapped> {
    midpoints_where(sketch, scope, &|_| true)
}

fn midpoints_where(
    sketch: &Sketch,
    scope: &Scope,
    wanted: &impl Fn(Point2) -> bool,
) -> Vec<Snapped> {
    scope
        .entities(sketch)
        .filter_map(|(id, entity)| {
            let position = middle(sketch, id, entity).filter(|position| wanted(*position))?;
            Some(Snapped {
                position,
                target: Target::Midpoint(id),
            })
        })
        .collect()
}

fn quadrant_points(sketch: &Sketch, curve: EntityId) -> Vec<(Side, Point2)> {
    let arc = match sketch.entity(curve) {
        Some(Entity::Circle { .. }) => None,
        Some(Entity::Arc { .. }) => sketch.arc(curve),
        Some(
            Entity::Point(_)
            | Entity::Line { .. }
            | Entity::Spline { .. }
            | Entity::Ellipse { .. }
            | Entity::EllipticalArc { .. },
        )
        | None => return Vec::new(),
    };
    let Some((position, radius)) = sketch.circle(curve) else {
        return Vec::new();
    };
    Side::ALL
        .into_iter()
        .map(|side| (side, position + side.outward() * radius))
        .filter(|(_, at)| arc.is_none_or(|arc| within_sweep(&arc, *at)))
        .collect()
}

fn quadrants(sketch: &Sketch, scope: &Scope) -> Vec<Snapped> {
    quadrants_where(sketch, scope, &|_| true)
}

fn quadrants_where(
    sketch: &Sketch,
    scope: &Scope,
    wanted: &impl Fn(Point2) -> bool,
) -> Vec<Snapped> {
    scope
        .entities(sketch)
        .flat_map(|(curve, entity)| {
            let (Entity::Circle { center, .. } | Entity::Arc { center, .. }) = *entity else {
                return Vec::new();
            };
            quadrant_points(sketch, curve)
                .into_iter()
                .filter(|(_, at)| wanted(*at))
                .map(|(side, at)| Snapped {
                    position: at,
                    target: Target::Quadrant {
                        curve,
                        centre: center,
                        side,
                    },
                })
                .collect()
        })
        .collect()
}

fn axis_end_points(sketch: &Sketch, curve: EntityId) -> Vec<(EllipseEnd, Point2)> {
    let Some(ellipse) = sketch.ellipse(curve) else {
        return Vec::new();
    };
    let across = ellipse.axis().perp() * ellipse.minor_radius;
    [
        (EllipseEnd::FarMajor, ellipse.center - ellipse.major),
        (EllipseEnd::Minor, ellipse.center + across),
        (EllipseEnd::FarMinor, ellipse.center - across),
    ]
    .into_iter()
    .filter(|(_, at)| ellipse.within_sweep(ellipse.parameter_of(*at)).is_some())
    .collect()
}

fn axis_ends(sketch: &Sketch, scope: &Scope) -> Vec<Snapped> {
    axis_ends_where(sketch, scope, &|_| true)
}

fn axis_ends_where(
    sketch: &Sketch,
    scope: &Scope,
    wanted: &impl Fn(Point2) -> bool,
) -> Vec<Snapped> {
    scope
        .entities(sketch)
        .flat_map(|(curve, entity)| {
            let (Entity::Ellipse { center, major, .. }
            | Entity::EllipticalArc { center, major, .. }) = *entity
            else {
                return Vec::new();
            };
            axis_end_points(sketch, curve)
                .into_iter()
                .filter(|(_, position)| wanted(*position))
                .map(|(end, position)| Snapped {
                    position,
                    target: Target::AxisEnd {
                        curve,
                        centre: center,
                        major,
                        end,
                    },
                })
                .collect()
        })
        .collect()
}

pub fn position_of(
    sketch: &Sketch,
    target: Target,
    near: Point2,
    ignored: &[EntityId],
) -> Option<Point2> {
    if target.touches(ignored) {
        return None;
    }

    let nearest = |places: Vec<Point2>| {
        places.into_iter().min_by(|a, b| {
            a.distance_squared(near)
                .total_cmp(&b.distance_squared(near))
        })
    };
    match target {
        Target::Point(point) => sketch.point(point),
        Target::Midpoint(curve) => middle(sketch, curve, sketch.entity(curve)?),
        Target::Quadrant { curve, side, .. } => quadrant_points(sketch, curve)
            .into_iter()
            .find(|(at, _)| *at == side)
            .map(|(_, position)| position),
        Target::AxisEnd { curve, end, .. } => axis_end_points(sketch, curve)
            .into_iter()
            .find(|(at, _)| *at == end)
            .map(|(_, position)| position),
        Target::Intersection(first, second) => nearest(crossed(
            sketch,
            (first, geometry(sketch, first)),
            (second, geometry(sketch, second)),
        )),
        Target::Centre {
            corners: (first, second),
            ..
        } => Some(sketch.point(first)?.midpoint(sketch.point(second)?)),

        Target::Centroid(outline) => {
            let (lines, steps) = loop_through(sketch, outline)?;

            if moves(&lines, &steps, &|id| ignored.contains(&id)) {
                return None;
            }
            centroid(&lines, &steps)
        }

        Target::Pending(_)
        | Target::Curve(_)
        | Target::Extension(_)
        | Target::Tangent(_)
        | Target::Body(_)
        | Target::BodyMidway(..) => None,
    }
}

pub fn tangents_from(
    (sketch, index): (&Sketch, Option<&SnapIndex>),
    screen: &impl Screen,
    pointer: Pointer,
    from: Point2,
) -> Option<Snapped> {
    let scope = Scope::around(index, sketch, screen, [(pointer.screen, POINT_TOLERANCE)]);
    let pointed = |at: Point2| Some(screen.to_screen(at)?.distance(pointer.screen));
    let round = scope
        .entities(sketch)
        .filter_map(|(curve, entity)| {
            let arc = match entity {
                Entity::Circle { .. } => None,
                Entity::Arc { .. } => Some(sketch.arc(curve)?),
                Entity::Point(_)
                | Entity::Line { .. }
                | Entity::Spline { .. }
                | Entity::Ellipse { .. }
                | Entity::EllipticalArc { .. } => return None,
            };
            let (centre, radius) = sketch.circle(curve)?;
            Some((curve, centre, radius, arc))
        })
        .flat_map(|(curve, centre, radius, arc)| {
            touching(from, centre, radius)
                .into_iter()
                .filter(move |at| arc.is_none_or(|arc| within_sweep(&arc, *at)))
                .map(move |position| Snapped {
                    position,
                    target: Target::Tangent(curve),
                })
        });
    let elliptic = scope
        .entities(sketch)
        .filter_map(|(curve, _)| Some((curve, sketch.ellipse(curve)?)))
        .flat_map(|(curve, ellipse)| {
            touching_ellipse(from, &ellipse)
                .into_iter()
                .map(move |position| Snapped {
                    position,
                    target: Target::Tangent(curve),
                })
        });
    round
        .chain(elliptic)
        .filter_map(|candidate| {
            let offset = pointed(candidate.position)?;
            (offset <= POINT_TOLERANCE).then_some((offset, candidate))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, candidate)| candidate)
}

fn touching_ellipse(from: Point2, ellipse: &EllipseGeometry) -> Vec<Point2> {
    let (axis, across) = (ellipse.axis(), ellipse.axis().perp());
    let (major, minor) = (ellipse.major_radius(), ellipse.minor_radius);

    if major <= 0.0 || minor <= 0.0 {
        return Vec::new();
    }

    let offset = from - ellipse.center;
    let scaled = Point2::new(offset.dot(axis) / major, offset.dot(across) / minor);
    touching(scaled, Point2::ZERO, 1.0)
        .into_iter()
        .map(|unit| ellipse.center + axis * (unit.x * major) + across * (unit.y * minor))
        .filter(|at| ellipse.within_sweep(ellipse.parameter_of(*at)).is_some())
        .collect()
}

fn touching(from: Point2, centre: Point2, radius: f64) -> Vec<Point2> {
    let away = from - centre;
    let distance = away.length();

    if radius <= 0.0 || distance <= radius * (1.0 + TANGENT_CLEARANCE) {
        return Vec::new();
    }

    let toward = away / distance;
    let along = radius * radius / distance;
    let across = radius * (1.0 - (radius / distance).powi(2)).sqrt();
    [1.0, -1.0]
        .into_iter()
        .map(|sign| centre + toward * along + toward.perp() * across * sign)
        .collect()
}

const TANGENT_CLEARANCE: f64 = 1e-6;
const MIN_TANGENT_RADIUS: f64 = 1e-6;

pub fn circle_tangents_from(
    (sketch, index): (&Sketch, Option<&SnapIndex>),
    screen: &impl Screen,
    pointer: Pointer,
    center: Point2,
    tolerance: f64,
) -> Option<Snapped> {
    let scope = Scope::around(index, sketch, screen, [(pointer.screen, tolerance)]);
    curves(sketch, &scope, pointer.sketch)
        .into_iter()
        .filter_map(|candidate| {
            let Target::Curve(curve) = candidate.target else {
                return None;
            };
            let offset = screen
                .to_screen(candidate.position)?
                .distance(pointer.screen);

            if offset > tolerance {
                return None;
            }

            let touch = circle_tangent_on(sketch, curve, center, pointer.sketch)?;
            Some((
                offset,
                Snapped {
                    position: touch,
                    target: Target::Tangent(curve),
                },
            ))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, snapped)| snapped)
}

fn circle_tangent_on(
    sketch: &Sketch,
    curve: EntityId,
    center: Point2,
    near: Point2,
) -> Option<Point2> {
    if curve == EntityId::HORIZONTAL_AXIS {
        let foot = Point2::new(center.x, 0.0);

        return (center.distance(foot) > MIN_TANGENT_RADIUS).then_some(foot);
    }

    if curve == EntityId::VERTICAL_AXIS {
        let foot = Point2::new(0.0, center.y);

        return (center.distance(foot) > MIN_TANGENT_RADIUS).then_some(foot);
    }
    match sketch.entity(curve)? {
        Entity::Line { .. } => {
            let (start, end) = sketch.line_endpoints(curve)?;

            let along = end - start;
            let length_squared = along.length_squared();

            if length_squared == 0.0 {
                return None;
            }

            let foot = start + along * ((center - start).dot(along) / length_squared);
            (center.distance(foot) > MIN_TANGENT_RADIUS).then_some(foot)
        }

        Entity::Circle { .. } => {
            let (other, radius) = sketch.circle(curve)?;
            round_circle_tangent(other, radius, None, center, near)
        }

        Entity::Arc { .. } => {
            let arc = sketch.arc(curve)?;
            round_circle_tangent(arc.center, arc.radius, Some(arc), center, near)
        }

        Entity::Spline { .. } | Entity::Ellipse { .. } | Entity::EllipticalArc { .. } => {
            let foot = sketch.closest_on_curve(curve, center)?;
            (center.distance(foot) > MIN_TANGENT_RADIUS).then_some(foot)
        }

        Entity::Point(_) => None,
    }
}

fn round_circle_tangent(
    other: Point2,
    radius: f64,
    arc: Option<ArcGeometry>,
    center: Point2,
    near: Point2,
) -> Option<Point2> {
    let offset = center - other;
    let distance = offset.length();

    if radius <= 0.0 || distance <= MIN_TANGENT_RADIUS {
        return None;
    }

    let toward = offset / distance;
    [other + toward * radius, other - toward * radius]
        .into_iter()
        .filter(|at| center.distance(*at) > MIN_TANGENT_RADIUS)
        .filter(|at| arc.is_none_or(|arc| within_sweep(&arc, *at)))
        .min_by(|a, b| {
            a.distance_squared(near)
                .total_cmp(&b.distance_squared(near))
        })
}

struct Corner {
    position: Point2,
    line: usize,
    at_end: bool,
}

struct OutlineLine {
    id: EntityId,
    start: (EntityId, Point2),
    end: (EntityId, Point2),
    middle: Point2,
    round: Option<(Point2, f64)>,
}

fn outline_pieces(sketch: &Sketch) -> Vec<OutlineLine> {
    sketch
        .entities()
        .filter_map(|(id, entity)| match *entity {
            Entity::Line { start, end } => {
                let (from, to) = sketch.line_endpoints(id)?;
                Some(OutlineLine {
                    id,
                    start: (start, from),
                    end: (end, to),
                    middle: from.midpoint(to),
                    round: None,
                })
            }

            Entity::Arc { start, end, .. } => {
                let arc = sketch.arc(id)?;
                Some(OutlineLine {
                    id,
                    start: (start, sketch.point(start)?),
                    end: (end, sketch.point(end)?),
                    middle: sketch.middle_of(id)?,
                    round: Some((arc.center, arc.radius)),
                })
            }

            Entity::Point(_)
            | Entity::Circle { .. }
            | Entity::Spline { .. }
            | Entity::Ellipse { .. }
            | Entity::EllipticalArc { .. } => None,
        })
        .collect()
}

fn joined_tolerance(lines: &[OutlineLine]) -> f64 {
    let extent = lines
        .iter()
        .flat_map(|line| [line.start.1, line.end.1])
        .fold(1.0_f64, |most, point| {
            larger(most, point.abs().max_element())
        });
    JOINED_CORNER_TOLERANCE * extent
}

fn loop_through(sketch: &Sketch, piece: EntityId) -> Option<(Vec<OutlineLine>, Vec<OutlineStep>)> {
    let lines = outline_pieces(sketch);
    let first = lines.iter().position(|line| line.id == piece)?;
    let partners = corner_partners(&lines, joined_tolerance(&lines));
    let mut visited = vec![false; lines.len()];

    let steps = closed_outline(&lines, &partners, first, &mut visited)?;
    Some((lines, steps))
}

pub fn centroid_members(sketch: &Sketch, piece: EntityId) -> Option<Vec<EntityId>> {
    let (lines, steps) = loop_through(sketch, piece)?;

    let pieces = pieces_of(&lines, &steps)?;
    Some(if is_straight(&pieces) {
        steps.iter().map(|step| step.corner.0).collect()
    } else {
        pieces.iter().map(|piece| piece.id).collect()
    })
}

pub fn outline_through(sketch: &Sketch, piece: EntityId) -> Option<Vec<EntityId>> {
    let (lines, steps) = loop_through(sketch, piece)?;
    Some(
        steps
            .iter()
            .filter_map(|step| lines.get(step.piece).map(|line| line.id))
            .collect(),
    )
}

#[derive(Clone, Debug, PartialEq)]
pub struct OutlineCentre {
    pub snapped: Snapped,
    members: Vec<EntityId>,
}

impl OutlineCentre {
    pub fn moves(&self, moving: &impl Fn(EntityId) -> bool) -> bool {
        self.members.iter().copied().any(moving)
    }
}

pub fn centres(sketch: &Sketch, moving: &impl Fn(EntityId) -> bool) -> Vec<Snapped> {
    outline_centres(sketch)
        .into_iter()
        .filter(|centre| !centre.moves(moving))
        .map(|centre| centre.snapped)
        .collect()
}

pub fn outline_centres(sketch: &Sketch) -> Vec<OutlineCentre> {
    let lines = outline_pieces(sketch);
    let tolerance = joined_tolerance(&lines);

    let partners = corner_partners(&lines, tolerance);
    let mut visited = vec![false; lines.len()];
    let mut found = Vec::new();

    for first in 0..lines.len() {
        if visited.get(first).copied().unwrap_or(true) {
            continue;
        }

        let Some(outline) = closed_outline(&lines, &partners, first, &mut visited) else {
            continue;
        };
        let Some(id) = lines.get(first).map(|line| line.id) else {
            continue;
        };

        let snapped = if outline.len().is_multiple_of(2) {
            symmetric_centre(&lines, &outline, tolerance).map(|(position, corners)| Snapped {
                position,
                target: Target::Centre {
                    outline: id,
                    corners,
                },
            })
        } else {
            centroid(&lines, &outline).map(|position| Snapped {
                position,
                target: Target::Centroid(id),
            })
        };

        found.extend(snapped.map(|snapped| OutlineCentre {
            snapped,
            members: members(&lines, &outline),
        }));
    }
    found
}

fn members(lines: &[OutlineLine], steps: &[OutlineStep]) -> Vec<EntityId> {
    steps
        .iter()
        .filter_map(|step| lines.get(step.piece))
        .flat_map(|piece| [piece.id, piece.start.0, piece.end.0])
        .collect()
}

fn moves(lines: &[OutlineLine], steps: &[OutlineStep], moving: &impl Fn(EntityId) -> bool) -> bool {
    members(lines, steps).into_iter().any(moving)
}

pub fn nearest_moved(
    (sketch, index): (&Sketch, Option<&SnapIndex>),
    screen: &impl Screen,
    moved: &[(EntityId, Pointer)],
    moving: &BTreeSet<EntityId>,
    reach: f64,
    hold: Option<Hold>,
    inferred: Inferences,
) -> Option<(EntityId, Snapped)> {
    if moved.is_empty() || reach <= 0.0 {
        return None;
    }

    let cell = |at: Vector2| {
        let index = (at / reach).floor().as_i64vec2();
        (index.x, index.y)
    };
    let mut cells: BTreeMap<_, Vec<_>> = BTreeMap::new();
    let mut window = (Vector2::INFINITY, Vector2::NEG_INFINITY);
    let mut discs = Vec::with_capacity(moved.len());
    let grid = hold.and_then(|hold| hold.grid);

    for (point, pointer) in moved {
        let at = pointer.screen;
        let within = grid
            .and_then(|spacing| grid_crossing(spacing, screen, *pointer))
            .map_or(reach, |(offset, _)| reach.min(offset));

        cells
            .entry(cell(at))
            .or_default()
            .push((*point, at, within));
        window = (window.0.min(at - within), window.1.max(at + within));
        discs.push((at, within));
    }

    let is_moving = |id: EntityId| moving.contains(&id);
    let on_screen = |position: Point2| {
        screen
            .to_screen(position)
            .is_some_and(|at| !at.cmplt(window.0).any() && !at.cmpgt(window.1).any())
    };

    let scope = Scope::around(index, sketch, screen, discs);
    let targets = points_where(sketch, &scope, &on_screen)
        .into_iter()
        .chain(midpoints_where(sketch, &scope, &on_screen))
        .chain(scope.centres(sketch, &is_moving))
        .chain(quadrants_where(sketch, &scope, &on_screen))
        .chain(axis_ends_where(sketch, &scope, &on_screen))
        .filter(|candidate| inferred.allows_target(candidate.target))
        .filter(|candidate| !candidate.target.involved().any(is_moving));
    let mut nearest: Option<(f64, EntityId, Snapped)> = None;

    for target in targets {
        let Some(at) = screen.to_screen(target.position) else {
            continue;
        };

        if at.cmplt(window.0).any() || at.cmpgt(window.1).any() {
            continue;
        }

        let (column, row) = cell(at);

        let near = (column.saturating_sub(1)..=column.saturating_add(1))
            .flat_map(|column| {
                (row.saturating_sub(1)..=row.saturating_add(1)).map(move |row| (column, row))
            })
            .filter_map(|key| cells.get(&key))
            .flatten();

        for (point, moved_at, within) in near {
            let offset = moved_at.distance(at);
            let nearer = nearest.is_none_or(|(least, _, _)| offset < least);

            if offset <= *within && nearer {
                nearest = Some((offset, *point, target));
            }
        }
    }
    nearest.map(|(_, point, target)| (point, target))
}

fn pieces_of<'a>(lines: &'a [OutlineLine], steps: &[OutlineStep]) -> Option<Vec<&'a OutlineLine>> {
    steps.iter().map(|step| lines.get(step.piece)).collect()
}

fn is_straight(pieces: &[&OutlineLine]) -> bool {
    pieces.iter().all(|piece| piece.round.is_none())
}

fn centroid(lines: &[OutlineLine], steps: &[OutlineStep]) -> Option<Point2> {
    if steps.len() < 3 {
        return None;
    }

    let pieces = pieces_of(lines, steps)?;
    let boundary: Vec<Point2> = pieces
        .iter()
        .zip(steps)
        .flat_map(|(piece, step)| [piece.middle, step.corner.1])
        .collect();
    let anchor = *boundary.first()?;

    let twice_area: f64 = boundary
        .iter()
        .zip(boundary.iter().cycle().skip(1))
        .map(|(from, to)| (*from - anchor).perp_dot(*to - anchor))
        .sum();
    let span = boundary
        .iter()
        .map(|place| place.distance(anchor))
        .fold(0.0, larger);

    if twice_area.abs() <= DEGENERATE_AREA * span * span {
        return None;
    }

    let places: Vec<Point2> = if is_straight(&pieces) {
        steps.iter().map(|step| step.corner.1).collect()
    } else {
        pieces.iter().map(|piece| piece.middle).collect()
    };
    let sum = places.iter().fold(Vector2::ZERO, |sum, place| sum + *place);
    Some(sum / places.len() as f64)
}

const DEGENERATE_AREA: f64 = 1e-9;

const JOINED_CORNER_TOLERANCE: f64 = 1e-7;
const MAX_OUTLINE_LINES: usize = 64;

fn corner_partners(lines: &[OutlineLine], tolerance: f64) -> Vec<Option<(usize, bool)>> {
    let mut corners: Vec<Corner> = lines
        .iter()
        .enumerate()
        .flat_map(|(index, line)| {
            [(line.start.1, false), (line.end.1, true)].map(|(position, at_end)| Corner {
                position,
                line: index,
                at_end,
            })
        })
        .collect();

    corners.sort_by(|a, b| a.position.x.total_cmp(&b.position.x));

    let mut meeting: Vec<Vec<usize>> = vec![Vec::new(); corners.len()];

    for (index, corner) in corners.iter().enumerate() {
        for (offset, other) in corners.iter().enumerate().skip(index + 1) {
            if other.position.x - corner.position.x > tolerance {
                break;
            }

            if other.position.distance(corner.position) <= tolerance {
                if let Some(list) = meeting.get_mut(index) {
                    list.push(offset);
                }

                if let Some(list) = meeting.get_mut(offset) {
                    list.push(index);
                }
            }
        }
    }

    let mut partners = vec![None; 2 * lines.len()];

    for (corner, others) in corners.iter().zip(&meeting) {
        let [other] = others.as_slice() else {
            continue;
        };
        let Some(other) = corners.get(*other) else {
            continue;
        };

        if other.line != corner.line
            && let Some(partner) = partners.get_mut(2 * corner.line + usize::from(corner.at_end))
        {
            *partner = Some((other.line, other.at_end));
        }
    }
    partners
}

fn closed_outline(
    lines: &[OutlineLine],
    partners: &[Option<(usize, bool)>],
    first: usize,
    visited: &mut [bool],
) -> Option<Vec<OutlineStep>> {
    let mut steps = Vec::new();
    let (mut line, mut leaving_end) = (first, true);
    loop {
        if let Some(seen) = visited.get_mut(line) {
            *seen = true;
        }

        let current = lines.get(line)?;

        steps.push(OutlineStep {
            corner: if leaving_end {
                current.end
            } else {
                current.start
            },
            piece: line,
        });

        if steps.len() > MAX_OUTLINE_LINES {
            return None;
        }

        let (next, arriving_end) = (*partners.get(2 * line + usize::from(leaving_end))?)?;

        if next == first {
            return (!arriving_end).then_some(steps);
        }

        if visited.get(next).copied().unwrap_or(true) {
            return None;
        }

        (line, leaving_end) = (next, !arriving_end);
    }
}

struct OutlineStep {
    corner: (EntityId, Point2),
    piece: usize,
}

fn symmetric_centre(
    lines: &[OutlineLine],
    steps: &[OutlineStep],
    tolerance: f64,
) -> Option<(Point2, (EntityId, EntityId))> {
    let count = steps.len();

    if count < 4 || !count.is_multiple_of(2) {
        return None;
    }

    let half = count / 2;
    let (first, opposite) = (steps.first()?.corner, steps.get(half)?.corner);

    let centre = first.1.midpoint(opposite.1);
    let mirrored = |a: Point2, b: Point2| a.midpoint(b).distance(centre) <= tolerance;
    let symmetric = steps
        .iter()
        .zip(steps.iter().skip(half))
        .all(|(step, across)| {
            let pieces = lines.get(step.piece).zip(lines.get(across.piece));
            let rounds_match =
                pieces.is_some_and(|(piece, other)| match (piece.round, other.round) {
                    (None, None) => true,

                    (Some((centre_a, radius_a)), Some((centre_b, radius_b))) => {
                        mirrored(centre_a, centre_b) && (radius_a - radius_b).abs() <= tolerance
                    }

                    (Some(_), None) | (None, Some(_)) => false,
                });
            mirrored(step.corner.1, across.corner.1) && rounds_match
        });
    let spread = first.1.distance(opposite.1) > tolerance;
    (symmetric && spread).then_some((centre, (first.0, opposite.0)))
}

fn curves(sketch: &Sketch, scope: &Scope, at: Point2) -> Vec<Snapped> {
    let axes = [
        Snapped {
            position: Point2::new(at.x, 0.0),
            target: Target::Curve(EntityId::HORIZONTAL_AXIS),
        },
        Snapped {
            position: Point2::new(0.0, at.y),
            target: Target::Curve(EntityId::VERTICAL_AXIS),
        },
    ];
    let drawn = scope.entities(sketch).filter_map(|(id, entity)| {
        Some(Snapped {
            position: closest_on(sketch, id, entity, at)?,
            target: Target::Curve(id),
        })
    });
    drawn.chain(axes).collect()
}

fn extensions(sketch: &Sketch, lines: &[EntityId], at: Point2) -> Vec<Snapped> {
    lines
        .iter()
        .filter_map(|line| {
            let (start, end) = sketch.line_endpoints(*line)?;

            let along = end - start;
            let length_squared = along.length_squared();

            if length_squared == 0.0 {
                return None;
            }

            let fraction = (at - start).dot(along) / length_squared;
            (!(0.0..=1.0).contains(&fraction)).then(|| Snapped {
                position: start + along * fraction,
                target: Target::Extension(*line),
            })
        })
        .collect()
}

pub fn extension_guide(sketch: &Sketch, line: EntityId, to: Point2) -> Option<[Point2; 2]> {
    let (start, end) = sketch.line_endpoints(line)?;

    let nearer = if start.distance_squared(to) <= end.distance_squared(to) {
        start
    } else {
        end
    };
    Some([nearer, to])
}

fn lies_on(sketch: &Sketch, screen: &impl Screen, curve: Target, at: Point2) -> bool {
    let Target::Curve(id) = curve else {
        return false;
    };
    let foot = if id == EntityId::HORIZONTAL_AXIS {
        Some(Point2::new(at.x, 0.0))
    } else if id == EntityId::VERTICAL_AXIS {
        Some(Point2::new(0.0, at.y))
    } else {
        sketch
            .entity(id)
            .and_then(|entity| closest_on(sketch, id, entity, at))
    };
    foot.and_then(|foot| Some(screen.to_screen(foot)?.distance(screen.to_screen(at)?)))
        .is_some_and(|gap| gap <= LYING_ON_CURVE)
}

fn closest_on(sketch: &Sketch, id: EntityId, entity: &Entity, at: Point2) -> Option<Point2> {
    match entity {
        Entity::Line { .. } => {
            let (start, end) = sketch.line_endpoints(id)?;
            Some(closest_on_segment(start, end, at))
        }

        Entity::Circle { .. } => {
            let (center, radius) = sketch.circle(id)?;
            closest_on_circle(center, radius, at)
        }

        Entity::Arc { .. } => {
            let arc = sketch.arc(id)?;
            let position = closest_on_circle(arc.center, arc.radius, at)?;
            within_sweep(&arc, position).then_some(position)
        }

        Entity::Spline { .. } | Entity::Ellipse { .. } | Entity::EllipticalArc { .. } => {
            sketch.closest_on_curve(id, at)
        }

        Entity::Point(_) => None,
    }
}

fn crossings(sketch: &Sketch, scope: &Scope, center: Point2, radius: f64) -> Vec<Snapped> {
    let axes = [
        (EntityId::HORIZONTAL_AXIS, Point2::ZERO, Point2::X),
        (EntityId::VERTICAL_AXIS, Point2::ZERO, Point2::Y),
    ]
    .into_iter()
    .flat_map(|(axis, through, along)| {
        line_crossings(through, along, center, radius)
            .into_iter()
            .map(move |(_, position)| Snapped {
                position,
                target: Target::Curve(axis),
            })
    });
    let drawn = scope.entities(sketch).flat_map(|(id, entity)| {
        crossings_with(sketch, id, entity, center, radius)
            .into_iter()
            .map(move |position| Snapped {
                position,
                target: Target::Curve(id),
            })
    });
    axes.chain(drawn).collect()
}

fn crossings_with(
    sketch: &Sketch,
    id: EntityId,
    entity: &Entity,
    center: Point2,
    radius: f64,
) -> Vec<Point2> {
    match entity {
        Entity::Line { .. } => sketch
            .line_endpoints(id)
            .map(|(start, end)| {
                line_crossings(start, end - start, center, radius)
                    .into_iter()
                    .filter(|(along, _)| (0.0..=1.0).contains(along))
                    .map(|(_, position)| position)
                    .collect()
            })
            .unwrap_or_default(),
        Entity::Circle { .. } => sketch
            .circle(id)
            .map(|(other, other_radius)| circle_crossings(center, radius, other, other_radius))
            .unwrap_or_default(),
        Entity::Arc { .. } => sketch
            .arc(id)
            .map(|arc| {
                circle_crossings(center, radius, arc.center, arc.radius)
                    .into_iter()
                    .filter(|position| within_sweep(&arc, *position))
                    .collect()
            })
            .unwrap_or_default(),

        Entity::Spline { .. } | Entity::Ellipse { .. } | Entity::EllipticalArc { .. } => {
            sketch.circle_crossings(id, center, radius)
        }

        Entity::Point(_) => Vec::new(),
    }
}

pub fn line_crossings(
    through: Point2,
    along: Vector2,
    center: Point2,
    radius: f64,
) -> Vec<(f64, Point2)> {
    let length_squared = along.length_squared();

    if length_squared == 0.0 {
        return Vec::new();
    }

    let foot = (center - through).dot(along) / length_squared;
    let closest = through + along * foot;
    let half_chord_squared = radius * radius - closest.distance_squared(center);

    if half_chord_squared < 0.0 {
        return Vec::new();
    }

    let half = half_chord_squared.sqrt() / length_squared.sqrt();
    [foot - half, foot + half]
        .into_iter()
        .map(|parameter| (parameter, through + along * parameter))
        .collect()
}

fn circle_crossings(center: Point2, radius: f64, other: Point2, other_radius: f64) -> Vec<Point2> {
    let between = other - center;
    let distance = between.length();

    if distance == 0.0
        || distance > radius + other_radius
        || distance < (radius - other_radius).abs()
    {
        return Vec::new();
    }

    let along =
        (radius * radius - other_radius * other_radius + distance * distance) / (2.0 * distance);
    let half_chord = (radius * radius - along * along).max(0.0).sqrt();
    let direction = between / distance;

    let middle = center + direction * along;
    let across = direction.perp() * half_chord;
    vec![middle + across, middle - across]
}

pub fn crossing_along(
    sketch: &Sketch,
    target: Target,
    through: Point2,
    along: Vector2,
    near: Point2,
) -> Option<Point2> {
    let (curve, extended) = match target {
        Target::Curve(curve) => (curve, false),
        Target::Extension(line) => (line, true),
        Target::Pending(_)
        | Target::Point(_)
        | Target::Midpoint(_)
        | Target::Quadrant { .. }
        | Target::AxisEnd { .. }
        | Target::Tangent(_)
        | Target::Intersection(..)
        | Target::Centre { .. }
        | Target::Centroid(_)
        | Target::Body(_)
        | Target::BodyMidway(..) => return None,
    };
    let on_part = |fraction: f64| (0.0..=1.0).contains(&fraction) != extended;

    let crossings: Vec<Point2> = if curve == EntityId::HORIZONTAL_AXIS {
        straight_crossing(through, along, Point2::ZERO, Vector2::X)
            .map(|(_, position)| position)
            .into_iter()
            .collect()
    } else if curve == EntityId::VERTICAL_AXIS {
        straight_crossing(through, along, Point2::ZERO, Vector2::Y)
            .map(|(_, position)| position)
            .into_iter()
            .collect()
    } else {
        match sketch.entity(curve)? {
            Entity::Line { .. } => {
                let (start, end) = sketch.line_endpoints(curve)?;
                straight_crossing(through, along, start, end - start)
                    .filter(|(fraction, _)| on_part(*fraction))
                    .map(|(_, position)| position)
                    .into_iter()
                    .collect()
            }

            Entity::Circle { .. } => {
                let (center, radius) = sketch.circle(curve)?;
                line_crossings(through, along, center, radius)
                    .into_iter()
                    .map(|(_, position)| position)
                    .collect()
            }

            Entity::Arc { .. } => {
                let arc = sketch.arc(curve)?;
                line_crossings(through, along, arc.center, arc.radius)
                    .into_iter()
                    .map(|(_, position)| position)
                    .filter(|position| within_sweep(&arc, *position))
                    .collect()
            }

            Entity::Spline { .. } | Entity::Ellipse { .. } | Entity::EllipticalArc { .. } => {
                let reach = match (sketch.spline(curve), sketch.ellipse(curve)) {
                    (Some(spline), _) => spline
                        .control_points()
                        .iter()
                        .map(|point| point.distance(through))
                        .fold(0.0, larger),

                    (None, Some(ellipse)) => {
                        ellipse.center.distance(through)
                            + ellipse.major_radius().max(ellipse.minor_radius)
                    }

                    (None, None) => 0.0,
                };
                let along = along.try_normalize()?;
                sketch.segment_crossings(
                    curve,
                    through - along * 2.0 * reach,
                    through + along * 2.0 * reach,
                )
            }

            Entity::Point(_) => Vec::new(),
        }
    };
    crossings.into_iter().min_by(|a, b| {
        a.distance_squared(near)
            .total_cmp(&b.distance_squared(near))
    })
}

pub fn straight_crossing(
    through: Point2,
    along: Vector2,
    origin: Point2,
    direction: Vector2,
) -> Option<(f64, Point2)> {
    let denominator = along.perp_dot(direction);

    if denominator.abs() <= PARALLEL_TOLERANCE * along.length() * direction.length() {
        return None;
    }

    let fraction = along.perp_dot(through - origin) / denominator;
    Some((fraction, origin + direction * fraction))
}

fn within_sweep(arc: &ArcGeometry, position: Point2) -> bool {
    let offset = position - arc.center;
    let turned = (offset.y.atan2(offset.x) - arc.start_angle).rem_euclid(TAU);
    turned <= arc.sweep
}

pub fn closest_on_segment(start: Point2, end: Point2, at: Point2) -> Point2 {
    let along = end - start;
    let length_squared = along.length_squared();

    if length_squared == 0.0 {
        return start;
    }

    let fraction = ((at - start).dot(along) / length_squared).clamp(0.0, 1.0);
    start + along * fraction
}

pub fn closest_on_circle(center: Point2, radius: f64, at: Point2) -> Option<Point2> {
    let direction = (at - center).try_normalize()?;
    Some(center + direction * radius)
}

#[cfg(test)]
pub mod tests {
    use std::f64::consts::PI;

    use caditor_geometry::Plane;

    use super::*;
    use crate::inference::Inference;

    pub struct Scaled(pub f64);

    impl Screen for Scaled {
        fn to_screen(&self, point: Point2) -> Option<Vector2> {
            Some(Vector2::new(point.x, -point.y) * self.0)
        }
    }

    fn pointer_at(sketch: Point2) -> Pointer {
        Pointer {
            screen: Scaled(10.0).to_screen(sketch).unwrap(),
            sketch,
        }
    }

    fn resolve_at(sketch: &Sketch, at: Point2) -> Option<Snapped> {
        resolve(
            sketch,
            &Scaled(10.0),
            pointer_at(at),
            &[],
            Accept::Anything,
            &[],
            &[],
        )
    }

    fn point_of(sketch: &Sketch, curve: EntityId, index: usize) -> EntityId {
        sketch.entity(curve).unwrap().points()[index]
    }

    fn held_at(sketch: &Sketch, at: Point2, grid: Option<f64>) -> Option<Held> {
        let lookup = Lookup {
            pending: &[],
            accept: Accept::Anything,
            extended: &[],
            ignored: &[],
            bodies: None,
            index: None,
            inferred: Inferences::default(),
        };
        held(sketch, &Scaled(10.0), pointer_at(at), lookup, grid)
    }

    #[test]
    fn a_point_on_the_curve_under_the_pointer_pulls_from_twice_as_far_as_a_point_alone() {
        let mut sketch = Sketch::new(Plane::XY);

        let line = sketch.add_line(Point2::new(0.0, 10.0), Point2::new(20.0, 10.0));
        let lone = sketch.add_point(Point2::new(5.0, 11.1));
        let end = point_of(&sketch, line, 1);

        assert_eq!(
            resolve_at(&sketch, Point2::new(1.2, 0.3)),
            Some(Snapped {
                position: Point2::ZERO,
                target: Target::Point(EntityId::ORIGIN),
            })
        );
        assert_eq!(
            resolve_at(&sketch, Point2::new(2.0, 0.3)).map(|snapped| snapped.target),
            Some(Target::Curve(EntityId::HORIZONTAL_AXIS))
        );
        assert_eq!(
            resolve_at(&sketch, Point2::new(18.8, 10.2)).map(|snapped| snapped.target),
            Some(Target::Point(end))
        );

        let beside = resolve_at(&sketch, Point2::new(5.5, 10.2)).map(|snapped| snapped.target);

        assert_eq!(beside, Some(Target::Curve(line)));
        assert_ne!(beside, Some(Target::Point(lone)));
    }

    #[test]
    fn a_held_snap_pulls_from_further_and_takes_a_grid_crossing_when_it_is_nearer() {
        let mut sketch = Sketch::new(Plane::XY);

        let lone = sketch.add_point(Point2::new(21.0, 21.0));
        let line = sketch.add_line(Point2::new(0.0, 30.0), Point2::new(40.0, 30.0));
        let on_point = Held::Target(Snapped {
            position: Point2::new(21.0, 21.0),
            target: Target::Point(lone),
        });

        assert_eq!(resolve_at(&sketch, Point2::new(22.5, 21.0)), None);
        assert_eq!(
            held_at(&sketch, Point2::new(22.5, 21.0), Some(5.0)),
            Some(on_point)
        );
        assert_eq!(
            held_at(&sketch, Point2::new(21.0, 22.8), Some(5.0)),
            Some(on_point)
        );
        assert_eq!(
            held_at(&sketch, Point2::new(22.5, 21.0), None),
            Some(on_point)
        );

        assert_eq!(
            held_at(&sketch, Point2::new(20.5, 20.2), Some(5.0)),
            Some(Held::Grid(Point2::new(20.0, 20.0)))
        );
        assert_eq!(
            held_at(&sketch, Point2::new(24.5, 20.5), Some(5.0)),
            Some(Held::Grid(Point2::new(25.0, 20.0)))
        );
        assert_eq!(held_at(&sketch, Point2::new(24.5, 20.5), None), None);

        let on_line_at_a_crossing = Held::Target(Snapped {
            position: Point2::new(10.0, 30.0),
            target: Target::Curve(line),
        });

        assert_eq!(
            held_at(&sketch, Point2::new(12.0, 31.2), Some(5.0)),
            Some(on_line_at_a_crossing)
        );
        assert_eq!(
            held_at(&sketch, Point2::new(10.3, 30.4), Some(5.0)),
            Some(on_line_at_a_crossing)
        );
        assert_eq!(
            held_at(&sketch, Point2::new(12.0, 31.2), None),
            Some(Held::Target(Snapped {
                position: Point2::new(12.0, 30.0),
                target: Target::Curve(line),
            }))
        );
        assert_eq!(
            held_at(&sketch, Point2::new(31.0, 0.4), Some(5.0)),
            Some(Held::Target(Snapped {
                position: Point2::new(30.0, 0.0),
                target: Target::Curve(EntityId::HORIZONTAL_AXIS),
            }))
        );

        let slanted = sketch.add_line(Point2::new(0.0, 50.0), Point2::new(40.0, 53.0));
        let Some(Held::Target(off_the_grid)) = held_at(&sketch, Point2::new(12.0, 51.9), Some(5.0))
        else {
            panic!("the slanted line should take the point");
        };

        assert_eq!(off_the_grid.target, Target::Curve(slanted));
        assert!((off_the_grid.position.y - (50.0 + 0.075 * off_the_grid.position.x)).abs() < 1e-9);
    }

    #[test]
    fn a_held_curve_snap_stays_nearer_than_the_grid_fallback() {
        let mut sketch = Sketch::new(Plane::XY);

        let line = sketch.add_line(Point2::splat(10.0), Point2::splat(90.0));
        let Some(Held::Target(snapped)) = held_at(&sketch, Point2::new(24.9, 26.9), Some(10.0))
        else {
            panic!("the line should win over the grid");
        };

        assert_eq!(snapped.target, Target::Curve(line));
        assert!(snapped.position.distance(Point2::splat(25.9)) < 1e-9);
    }

    #[test]
    fn a_held_arc_end_stays_on_its_circle_at_a_curve_crossing() {
        let mut sketch = Sketch::new(Plane::XY);

        let line = sketch.add_line(Point2::new(10.0, 20.0), Point2::new(70.0, 20.0));
        let lookup = Lookup {
            pending: &[],
            accept: Accept::OnCircle {
                center: Point2::splat(20.0),
                radius: 5.1,
            },
            extended: &[],
            ignored: &[],
            bodies: None,
            index: None,
            inferred: Inferences::default(),
        };
        let Some(Held::Target(snapped)) = held(
            &sketch,
            &Scaled(10.0),
            pointer_at(Point2::new(25.6, 20.2)),
            lookup,
            Some(10.0),
        ) else {
            panic!("the arc should end on the line");
        };

        assert_eq!(snapped.target, Target::Curve(line));
        assert!(snapped.position.distance(Point2::new(25.1, 20.0)) < 1e-9);
    }

    #[test]
    fn ignored_curves_do_not_displace_crossings_of_stationary_curves() {
        let mut sketch = Sketch::new(Plane::XY);

        let ignored: Vec<_> = (0..MAX_CROSSING_CURVES)
            .map(|index| {
                let y = 100.0 + index as f64 * 0.01;
                sketch.add_line(Point2::new(80.0, y), Point2::new(160.0, y))
            })
            .collect();
        let horizontal = sketch.add_line(Point2::new(80.0, 100.4), Point2::new(160.0, 100.4));
        let vertical = sketch.add_line(Point2::new(100.6, 80.0), Point2::new(100.6, 160.0));
        let pointer = pointer_at(Point2::splat(100.0));
        let lookup = Lookup {
            pending: &[],
            accept: Accept::Anything,
            extended: &[],
            ignored: &ignored,
            bodies: None,
            index: None,
            inferred: Inferences::default(),
        };
        let screen = Scaled(10.0);

        let snapped = resolve_inferring(&sketch, &screen, pointer, lookup).unwrap();

        assert_eq!(snapped.target, Target::Intersection(horizontal, vertical));
        assert_eq!(
            held(&sketch, &screen, pointer, lookup, None),
            Some(Held::Target(snapped))
        );
    }

    #[test]
    fn points_win_over_curves_within_their_tolerance() {
        let mut sketch = Sketch::new(Plane::XY);

        let line = sketch.add_line(Point2::new(10.0, 10.0), Point2::new(30.0, 10.0));
        let start = point_of(&sketch, line, 0);

        let near_start = resolve_at(&sketch, Point2::new(10.7, 10.1)).unwrap();

        assert_eq!(near_start.target, Target::Point(start));
        assert_eq!(near_start.position, Point2::new(10.0, 10.0));

        let on_line = resolve_at(&sketch, Point2::new(16.0, 10.5)).unwrap();

        assert_eq!(on_line.target, Target::Curve(line));
        assert_eq!(on_line.position, Point2::new(16.0, 10.0));

        assert_eq!(resolve_at(&sketch, Point2::new(16.0, 10.7)), None);
        assert_eq!(resolve_at(&sketch, Point2::new(10.0, 10.9)), None);
    }

    #[test]
    fn the_middle_of_a_line_is_a_snap_target_ahead_of_the_line_but_not_of_points_or_circles() {
        let mut sketch = Sketch::new(Plane::XY);

        let line = sketch.add_line(Point2::new(10.0, 10.0), Point2::new(30.0, 10.0));

        let middle = resolve_at(&sketch, Point2::new(20.4, 10.6)).unwrap();

        assert_eq!(middle.target, Target::Midpoint(line));
        assert_eq!(middle.position, Point2::new(20.0, 10.0));
        assert_eq!(middle.target.entity(), Some(line));

        let only_points = resolve(
            &sketch,
            &Scaled(10.0),
            pointer_at(Point2::new(20.4, 10.6)),
            &[],
            Accept::Points,
            &[],
            &[],
        );

        assert_eq!(only_points, None);

        let on_circle = resolve(
            &sketch,
            &Scaled(10.0),
            pointer_at(Point2::new(20.4, 10.6)),
            &[],
            Accept::OnCircle {
                center: Point2::new(20.0, 10.0),
                radius: 50.0,
            },
            &[],
            &[],
        );

        assert_eq!(on_circle, None);
    }

    #[test]
    fn a_kind_turned_off_is_never_a_snap_target_and_the_next_one_takes_over() {
        let mut sketch = Sketch::new(Plane::XY);

        let line = sketch.add_line(Point2::new(10.0, 10.0), Point2::new(30.0, 10.0));
        let ends = sketch.line_endpoints(line).unwrap();
        let near_middle = Point2::new(20.4, 10.6);
        let near_end = Point2::new(ends.0.x + 0.3, ends.0.y + 0.2);
        let resolving = |inferred: Inferences, at: Point2| {
            let lookup = Lookup {
                pending: &[],
                accept: Accept::Anything,
                extended: &[],
                ignored: &[],
                bodies: None,
                index: None,
                inferred,
            };
            resolve_inferring(&sketch, &Scaled(10.0), pointer_at(at), lookup)
                .map(|snapped| snapped.target)
        };
        let mut without_middles = Inferences::default();

        without_middles.set(Inference::Midpoint, false);

        let mut without_points = Inferences::default();

        without_points.set(Inference::Coincident, false);

        let mut without_either = without_points;

        without_either.set(Inference::OnCurve, false);

        assert_eq!(
            resolving(Inferences::default(), near_middle),
            Some(Target::Midpoint(line))
        );
        assert_eq!(
            resolving(without_middles, near_middle),
            Some(Target::Curve(line))
        );
        assert!(matches!(
            resolving(Inferences::default(), near_end),
            Some(Target::Point(_))
        ));
        assert_eq!(
            resolving(without_points, near_end),
            Some(Target::Curve(line))
        );
        assert_eq!(resolving(without_either, near_end), None);
    }

    #[test]
    fn the_middle_of_an_arc_is_a_snap_target_however_far_it_sweeps() {
        let mut sketch = Sketch::new(Plane::XY);

        let quarter = sketch.add_arc(
            Point2::new(0.0, 0.0),
            Point2::new(10.0, 0.0),
            Point2::new(0.0, 10.0),
        );
        let most = sketch.add_arc(
            Point2::new(50.0, 0.0),
            Point2::new(60.0, 0.0),
            Point2::new(50.0, -10.0),
        );
        let diagonal = 10.0 / 2f64.sqrt();

        let middle = resolve_at(&sketch, Point2::new(diagonal + 0.3, diagonal - 0.2)).unwrap();
        let far_middle = resolve_at(&sketch, Point2::new(50.0 - diagonal, diagonal + 0.4)).unwrap();

        assert_eq!(middle.target, Target::Midpoint(quarter));
        assert!(middle.position.distance(Point2::new(diagonal, diagonal)) < 1e-9);
        assert_eq!(far_middle.target, Target::Midpoint(most));
        assert!(
            far_middle
                .position
                .distance(Point2::new(50.0 - diagonal, diagonal))
                < 1e-9
        );
    }

    fn outline(sketch: &mut Sketch, corners: &[Point2]) -> Vec<EntityId> {
        corners
            .iter()
            .zip(corners.iter().cycle().skip(1))
            .map(|(from, to)| sketch.add_line(*from, *to))
            .collect()
    }

    #[test]
    fn a_point_like_target_is_found_again_where_it_lies_now() {
        let mut sketch = Sketch::new(Plane::XY);

        let line = sketch.add_line(Point2::new(-20.0, 0.0), Point2::new(20.0, 0.0));
        let circle = sketch.add_circle(Point2::ZERO, 10.0);
        let triangle = outline(
            &mut sketch,
            &[
                Point2::new(30.0, 0.0),
                Point2::new(60.0, 0.0),
                Point2::new(30.0, 30.0),
            ],
        );

        let crossing = Target::Intersection(line.min(circle), line.max(circle));
        let centroid = Target::Centroid(triangle[0]);
        let corner = point_of(&sketch, triangle[1], 1);

        let left = position_of(&sketch, crossing, Point2::new(-8.0, 1.0), &[]);
        let right = position_of(&sketch, crossing, Point2::new(8.0, 1.0), &[]);
        let middle = position_of(&sketch, Target::Midpoint(line), Point2::ZERO, &[]);
        let centre = position_of(&sketch, centroid, Point2::ZERO, &[]).unwrap();

        assert_eq!(left, Some(Point2::new(-10.0, 0.0)));
        assert_eq!(right, Some(Point2::new(10.0, 0.0)));
        assert_eq!(middle, Some(Point2::ZERO));
        assert!(centre.distance(Point2::new(40.0, 10.0)) < 1e-9);
        assert_eq!(
            position_of(&sketch, centroid, Point2::ZERO, &[corner]),
            None
        );
        assert_eq!(
            position_of(&sketch, Target::Midpoint(line), Point2::ZERO, &[line]),
            None
        );
        assert_eq!(
            position_of(&sketch, Target::Curve(line), Point2::ZERO, &[]),
            None
        );
    }

    #[test]
    fn the_centre_of_a_closed_outline_symmetric_about_it_is_a_snap_target() {
        let mut sketch = Sketch::new(Plane::XY);

        let square = outline(
            &mut sketch,
            &[
                Point2::new(10.0, 10.0),
                Point2::new(30.0, 10.0),
                Point2::new(30.0, 30.0),
                Point2::new(10.0, 30.0),
            ],
        );
        let hexagon: Vec<Point2> = (0..6)
            .map(|step| {
                Point2::new(80.0, 20.0) + Vector2::from_angle(f64::from(step) * TAU / 6.0) * 10.0
            })
            .collect();

        outline(&mut sketch, &hexagon);
        outline(
            &mut sketch,
            &[
                Point2::new(10.0, -40.0),
                Point2::new(40.0, -40.0),
                Point2::new(30.0, -20.0),
                Point2::new(20.0, -20.0),
            ],
        );

        let corner = |line: EntityId, index: usize| sketch.entity(line).unwrap().points()[index];

        let centre = resolve_at(&sketch, Point2::new(20.4, 19.7)).unwrap();
        let hexagon_centre = resolve_at(&sketch, Point2::new(80.3, 20.2)).unwrap();
        let trapezoid_middle = resolve_at(&sketch, Point2::new(25.0, -30.0));

        assert_eq!(
            centre.target,
            Target::Centre {
                outline: square[0],
                corners: (corner(square[0], 1), corner(square[2], 1)),
            }
        );
        assert!(centre.position.distance(Point2::new(20.0, 20.0)) < 1e-9);
        assert!(matches!(hexagon_centre.target, Target::Centre { .. }));
        assert!(hexagon_centre.position.distance(Point2::new(80.0, 20.0)) < 1e-9);
        assert_eq!(trapezoid_middle, None);
    }

    #[test]
    fn an_outline_of_odd_sides_snaps_to_the_centre_of_its_corners_and_holds_a_point_there() {
        let mut sketch = Sketch::new(Plane::XY);

        let triangle = outline(
            &mut sketch,
            &[
                Point2::new(0.0, 0.0),
                Point2::new(30.0, 0.0),
                Point2::new(0.0, 30.0),
            ],
        );
        let pentagon: Vec<Point2> = (0..5)
            .map(|step| {
                Point2::new(80.0, 20.0) + Vector2::from_angle(f64::from(step) * TAU / 5.0) * 10.0
            })
            .collect();

        outline(&mut sketch, &pentagon);

        let corner = sketch.entity(triangle[1]).unwrap().points()[0];

        let centre = resolve_at(&sketch, Point2::new(10.3, 9.8)).unwrap();
        let pentagon_centre = resolve_at(&sketch, Point2::new(80.2, 19.7)).unwrap();
        let moving = resolve(
            &sketch,
            &Scaled(10.0),
            pointer_at(Point2::new(10.3, 9.8)),
            &[],
            Accept::Anything,
            &[],
            &[corner],
        );

        let corners = centroid_members(&sketch, triangle[0]).unwrap();
        let mut sorted = corners.clone();

        sorted.sort_unstable();

        let mut expected: Vec<EntityId> = triangle
            .iter()
            .map(|line| sketch.entity(*line).unwrap().points()[1])
            .collect();

        expected.sort_unstable();

        assert_eq!(centre.target, Target::Centroid(triangle[0]));
        assert!(centre.position.distance(Point2::new(10.0, 10.0)) < 1e-9);
        assert_eq!(sorted, expected);
        assert_eq!(
            centre.target.joins(&sketch, EntityId::from_raw(99)),
            vec![Constraint::Centroid {
                point: EntityId::from_raw(99),
                corners,
            }]
        );
        assert!(!centre.target.label(&sketch).ends_with("not kept there"));
        assert!(matches!(pentagon_centre.target, Target::Centroid(_)));
        assert!(pentagon_centre.position.distance(Point2::new(80.0, 20.0)) < 1e-9);
        assert_eq!(moving, None);
    }

    #[test]
    fn an_outline_of_odd_sides_with_an_arc_snaps_to_the_middle_of_its_sides() {
        let mut sketch = Sketch::new(Plane::XY);

        let pieces = [
            sketch.add_line(Point2::new(0.0, 0.0), Point2::new(30.0, 0.0)),
            sketch.add_arc(
                Point2::new(-10.0, -10.0),
                Point2::new(30.0, 0.0),
                Point2::new(0.0, 30.0),
            ),
            sketch.add_line(Point2::new(0.0, 30.0), Point2::new(0.0, 0.0)),
        ];
        let middle = Point2::new(-10.0, -10.0)
            + Vector2::from_angle(std::f64::consts::FRAC_PI_4) * 1700f64.sqrt();
        let expected = (Point2::new(15.0, 0.0) + middle + Point2::new(0.0, 15.0)) / 3.0;
        let corner = sketch.entity(pieces[1]).unwrap().points()[1];

        let centre = resolve_at(&sketch, expected + Vector2::new(0.03, -0.02)).unwrap();
        let members = centroid_members(&sketch, pieces[0]).unwrap();
        let mut sorted = members.clone();

        sorted.sort_unstable();

        assert_eq!(centre.target, Target::Centroid(pieces[0]));
        assert!(centre.position.distance(expected) < 1e-9);
        assert_eq!(sorted, pieces.to_vec());
        assert_eq!(
            centre.target.joins(&sketch, EntityId::from_raw(99)),
            vec![Constraint::Centroid {
                point: EntityId::from_raw(99),
                corners: members.clone(),
            }]
        );
        assert!(
            sketch
                .target_places(&PointTarget::Centroid(members))
                .first()
                .is_some_and(|place| place.distance(expected) < 1e-9)
        );
        assert!(
            position_of(&sketch, centre.target, Point2::ZERO, &[])
                .is_some_and(|place| place.distance(expected) < 1e-9)
        );
        assert_eq!(
            position_of(&sketch, centre.target, Point2::ZERO, &[corner]),
            None
        );
    }

    #[test]
    fn the_moving_point_nearest_a_point_target_is_found_without_the_moving_ones() {
        let mut sketch = Sketch::new(Plane::XY);

        let line = sketch.add_line(Point2::ZERO, Point2::new(10.0, 0.0));
        let [start, end] = sketch.entity(line).unwrap().points()[..] else {
            panic!("a line has two ends");
        };
        let lone = sketch.add_point(Point2::new(30.0, 20.0));
        let screen = Scaled(10.0);

        let moving = BTreeSet::from([start, end, line]);

        let found = nearest_moved(
            (&sketch, None),
            &screen,
            &[
                (start, pointer_at(Point2::new(0.3, 0.0))),
                (end, pointer_at(Point2::new(30.05, 20.0))),
            ],
            &moving,
            POINT_TOLERANCE,
            None,
            Inferences::default(),
        );
        let far = nearest_moved(
            (&sketch, None),
            &screen,
            &[(end, pointer_at(Point2::new(31.0, 20.0)))],
            &moving,
            POINT_TOLERANCE,
            None,
            Inferences::default(),
        );
        let only_itself = nearest_moved(
            (&sketch, None),
            &screen,
            &[(lone, pointer_at(Point2::new(30.05, 20.0)))],
            &BTreeSet::from([lone]),
            POINT_TOLERANCE,
            None,
            Inferences::default(),
        );

        assert_eq!(
            found,
            Some((
                end,
                Snapped {
                    position: Point2::new(30.0, 20.0),
                    target: Target::Point(lone),
                }
            ))
        );
        assert_eq!(far, None);
        assert_eq!(only_itself, None);
    }

    #[test]
    fn the_moving_point_nearest_a_target_matches_a_scan_of_every_moved_point_against_every_target()
    {
        let mut sketch = Sketch::new(Plane::XY);
        let mut seed = 99u64;

        let mut next = |span: f64| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 11) as f64 / (1u64 << 53) as f64 * span
        };

        for _ in 0..200 {
            let at = Point2::new(next(100.0), next(100.0));

            sketch.add_point(at);
        }

        for _ in 0..60 {
            let from = Point2::new(next(100.0), next(100.0));

            sketch.add_line(from, from + Vector2::new(next(10.0), next(10.0)));
        }

        let screen = Scaled(10.0);
        let moving = BTreeSet::new();
        let mut found = 0;

        for _ in 0..300 {
            let moved: Vec<(EntityId, Pointer)> = (0..3)
                .map(|index| {
                    let at = Point2::new(next(100.0), next(100.0));
                    (EntityId::from_raw(1000 + index), pointer_at(at))
                })
                .collect();
            let reach = POINT_TOLERANCE;

            let indexed = nearest_moved(
                (&sketch, None),
                &screen,
                &moved,
                &moving,
                reach,
                None,
                Inferences::default(),
            );
            let scanned = points(&sketch)
                .into_iter()
                .chain(midpoints(&sketch, &Scope::whole()))
                .chain(centres(&sketch, &|_| false))
                .chain(quadrants(&sketch, &Scope::whole()))
                .chain(axis_ends(&sketch, &Scope::whole()))
                .flat_map(|target| {
                    let at = screen.to_screen(target.position).unwrap();
                    moved.iter().map(move |(point, pointer)| {
                        (pointer.screen.distance(at), (*point, target))
                    })
                })
                .filter(|(offset, _)| *offset <= reach)
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .map(|(_, pair)| pair);

            found += usize::from(indexed.is_some());

            assert_eq!(indexed, scanned);
        }

        assert!(found > 20);
    }

    #[test]
    fn an_open_chain_or_a_branching_corner_has_no_centre() {
        let mut sketch = Sketch::new(Plane::XY);
        let corners = [
            Point2::new(10.0, 10.0),
            Point2::new(30.0, 10.0),
            Point2::new(30.0, 30.0),
            Point2::new(10.0, 30.0),
        ];

        let open: Vec<EntityId> = corners
            .windows(2)
            .map(|pair| sketch.add_line(pair[0], pair[1]))
            .collect();

        assert_eq!(open.len(), 3);
        assert_eq!(resolve_at(&sketch, Point2::new(20.0, 20.0)), None);

        sketch.add_line(corners[3], corners[0]);
        sketch.add_line(corners[0], Point2::new(0.0, 0.0));

        assert_eq!(resolve_at(&sketch, Point2::new(20.0, 20.0)), None);
    }

    #[test]
    fn where_two_curves_cross_is_a_snap_target_ahead_of_either_curve() {
        let mut sketch = Sketch::new(Plane::XY);

        let across = sketch.add_line(Point2::new(10.0, 10.0), Point2::new(40.0, 40.0));
        let level = sketch.add_line(Point2::new(5.0, 20.0), Point2::new(55.0, 20.0));
        let circle = sketch.add_circle(Point2::new(60.0, 20.0), 10.0);

        let crossing = resolve_at(&sketch, Point2::new(20.4, 20.6)).unwrap();

        assert_eq!(crossing.target, Target::Intersection(across, level));
        assert!(crossing.position.distance(Point2::new(20.0, 20.0)) < 1e-9);
        assert_eq!(crossing.target.second_entity(), Some(level));

        let on_rim = resolve_at(&sketch, Point2::new(50.3, 20.4)).unwrap();

        assert_eq!(
            on_rim.target,
            Target::Intersection(level, circle).min_ordered()
        );
        assert!(on_rim.position.distance(Point2::new(50.0, 20.0)) < 1e-9);
    }

    #[test]
    fn curves_that_do_not_reach_each_other_have_no_crossing_to_snap_to() {
        let mut sketch = Sketch::new(Plane::XY);

        sketch.add_line(Point2::new(10.0, 10.0), Point2::new(18.0, 18.0));

        let level = sketch.add_line(Point2::new(5.0, 20.0), Point2::new(45.0, 20.0));

        let near_the_gap = resolve_at(&sketch, Point2::new(20.0, 20.3)).unwrap();

        assert_eq!(near_the_gap.target, Target::Curve(level));
    }

    #[test]
    fn the_axes_cross_other_curves_where_they_are_snapped() {
        let mut sketch = Sketch::new(Plane::XY);

        let line = sketch.add_line(Point2::new(10.0, -6.0), Point2::new(10.0, 14.0));

        let crossing = resolve_at(&sketch, Point2::new(10.3, 0.4)).unwrap();

        assert_eq!(
            crossing.target,
            Target::Intersection(
                EntityId::HORIZONTAL_AXIS.min(line),
                EntityId::HORIZONTAL_AXIS.max(line)
            )
        );
        assert!(crossing.position.distance(Point2::new(10.0, 0.0)) < 1e-9);
    }

    #[test]
    fn a_line_drawn_along_an_axis_is_snapped_to_rather_than_the_axis() {
        let mut sketch = Sketch::new(Plane::XY);

        let along = sketch.add_line(Point2::new(-12.0, 0.0), Point2::new(12.0, 0.0));

        let on_the_line = resolve_at(&sketch, Point2::new(-8.0, 0.4)).unwrap();
        let past_its_end = resolve_at(&sketch, Point2::new(25.0, 0.4)).unwrap();

        assert_eq!(on_the_line.target, Target::Curve(along));
        assert_eq!(on_the_line.position, Point2::new(-8.0, 0.0));
        assert_eq!(
            past_its_end.target,
            Target::Curve(EntityId::HORIZONTAL_AXIS)
        );
    }

    #[test]
    fn the_origin_and_the_axes_are_snap_targets() {
        let sketch = Sketch::new(Plane::XY);

        assert_eq!(
            resolve_at(&sketch, Point2::new(0.3, -0.4)).map(|snapped| snapped.target),
            Some(Target::Point(EntityId::ORIGIN))
        );

        let on_axis = resolve_at(&sketch, Point2::new(25.0, 0.4)).unwrap();

        assert_eq!(on_axis.target, Target::Curve(EntityId::HORIZONTAL_AXIS));
        assert_eq!(on_axis.position, Point2::new(25.0, 0.0));

        let on_axis = resolve_at(&sketch, Point2::new(-0.5, -12.0)).unwrap();

        assert_eq!(on_axis.target, Target::Curve(EntityId::VERTICAL_AXIS));
        assert_eq!(on_axis.position, Point2::new(0.0, -12.0));
    }

    #[test]
    fn curves_project_the_pointer_onto_themselves() {
        let mut sketch = Sketch::new(Plane::XY);

        let circle = sketch.add_circle(Point2::new(40.0, 40.0), 10.0);
        let arc = sketch.add_arc(
            Point2::new(-40.0, 40.0),
            Point2::new(-30.0, 40.0),
            Point2::new(-40.0, 50.0),
        );

        let rim = Point2::new(40.0, 40.0) + Vector2::from_angle(1.0) * 10.0;
        let on_circle = resolve_at(
            &sketch,
            Point2::new(40.0, 40.0) + Vector2::from_angle(1.0) * 9.6,
        )
        .unwrap();

        assert_eq!(on_circle.target, Target::Curve(circle));
        assert!(on_circle.position.distance(rim) < 1e-12);

        let off_middle = Point2::new(-40.0, 40.0) + Vector2::from_angle(0.2) * 10.3;
        let on_arc = resolve_at(&sketch, off_middle).unwrap();

        assert_eq!(on_arc.target, Target::Curve(arc));
        assert!((on_arc.position.distance(Point2::new(-40.0, 40.0)) - 10.0).abs() < 1e-12);

        assert_eq!(resolve_at(&sketch, Point2::new(-40.0, 29.7)), None);
    }

    #[test]
    fn pending_points_come_first_and_the_nearest_point_wins() {
        let mut sketch = Sketch::new(Plane::XY);

        let near = sketch.add_point(Point2::new(20.0, 0.3));

        sketch.add_point(Point2::new(20.6, 0.0));

        let snapped = resolve_at(&sketch, Point2::new(20.0, 0.2)).unwrap();

        assert_eq!(snapped.target, Target::Point(near));

        let pending = resolve(
            &sketch,
            &Scaled(10.0),
            pointer_at(Point2::new(20.0, 0.2)),
            &[(3, Point2::new(20.5, 0.5))],
            Accept::Anything,
            &[],
            &[],
        );

        assert_eq!(
            pending.map(|snapped| snapped.target),
            Some(Target::Pending(3))
        );
    }
    #[test]
    fn a_point_on_a_circle_snaps_where_a_spline_crosses_it() {
        let mut sketch = Sketch::new(Plane::XY);

        let spline = sketch.add_spline(&[
            Point2::new(20.0, 30.0),
            Point2::new(32.0, 52.0),
            Point2::new(60.0, 44.0),
        ]);
        let center = Point2::new(40.0, 40.0);

        let [crossing, ..] = sketch.circle_crossings(spline, center, 10.0)[..] else {
            panic!("the spline crosses the circle");
        };

        let snapped = resolve(
            &sketch,
            &Scaled(10.0),
            pointer_at(crossing + Vector2::new(0.2, 0.1)),
            &[],
            Accept::OnCircle {
                center,
                radius: 10.0,
            },
            &[],
            &[],
        )
        .unwrap();

        assert_eq!(snapped.target, Target::Curve(spline));
        assert!(snapped.position.distance(crossing) < 1e-9);
        assert!((snapped.position.distance(center) - 10.0).abs() < 1e-6);
    }

    #[test]
    fn a_point_on_a_circle_snaps_only_to_its_points_and_crossings() {
        let mut sketch = Sketch::new(Plane::XY);

        let on = sketch.add_point(Point2::new(40.0, 50.0));

        sketch.add_point(Point2::new(47.5, 47.0));

        let line = sketch.add_line(Point2::new(46.0, 20.0), Point2::new(46.0, 60.0));
        let arc = sketch.add_arc(
            Point2::new(60.0, 40.0),
            Point2::new(75.0, 40.0),
            Point2::new(45.0, 40.0),
        );
        let circle = Accept::OnCircle {
            center: Point2::new(40.0, 40.0),
            radius: 10.0,
        };
        let at = |point| {
            resolve(
                &sketch,
                &Scaled(10.0),
                pointer_at(point),
                &[],
                circle,
                &[],
                &[],
            )
        };
        let upper = Point2::new(46.875, 40.0 + (100.0f64 - 6.875 * 6.875).sqrt());
        let lower = Point2::new(upper.x, 80.0 - upper.y);

        let point = at(Point2::new(40.3, 50.2)).unwrap();
        let crossing = at(Point2::new(46.1, 48.3)).unwrap();
        let around = Accept::OnCircle {
            center: Point2::new(5.0, 3.0),
            radius: 5.0,
        };
        let axis_crossing = resolve(
            &sketch,
            &Scaled(10.0),
            pointer_at(Point2::new(9.2, 0.3)),
            &[],
            around,
            &[],
            &[],
        )
        .unwrap();

        assert_eq!(point.target, Target::Point(on));
        assert_eq!(at(Point2::new(47.5, 47.0)), None);
        assert_eq!(crossing.target, Target::Curve(line));
        assert!(crossing.position.distance(Point2::new(46.0, 48.0)) < 1e-12);
        assert_eq!(
            at(upper).map(|snapped| snapped.target),
            Some(Target::Curve(arc))
        );
        assert!(at(upper).unwrap().position.distance(upper) < 1e-9);
        assert_eq!(at(lower), None);
        assert_eq!(
            axis_crossing.target,
            Target::Curve(EntityId::HORIZONTAL_AXIS)
        );
        assert!(axis_crossing.position.distance(Point2::new(9.0, 0.0)) < 1e-12);
    }

    #[test]
    fn a_rim_snaps_to_points_but_not_to_curves() {
        let mut sketch = Sketch::new(Plane::XY);

        let point = sketch.add_point(Point2::new(30.0, 30.0));

        sketch.add_line(Point2::new(10.0, 10.0), Point2::new(10.0, 50.0));

        let rim = |at| {
            resolve(
                &sketch,
                &Scaled(10.0),
                pointer_at(at),
                &[],
                Accept::Points,
                &[],
                &[],
            )
        };

        assert_eq!(
            rim(Point2::new(30.2, 30.1)).map(|snapped| snapped.target),
            Some(Target::Point(point))
        );
        assert_eq!(rim(Point2::new(10.2, 30.0)), None);
    }

    #[test]
    fn a_ray_crosses_a_curve_nearest_the_pointer() {
        let mut sketch = Sketch::new(Plane::XY);

        let line = sketch.add_line(Point2::new(0.0, 10.0), Point2::new(20.0, 10.0));
        let circle = sketch.add_circle(Point2::new(50.0, 0.0), 10.0);
        let arc = sketch.add_arc(
            Point2::new(-50.0, 0.0),
            Point2::new(-40.0, 0.0),
            Point2::new(-60.0, 0.0),
        );
        let upward = |x: f64, curve, near| {
            crossing_along(
                &sketch,
                Target::Curve(curve),
                Point2::new(x, -30.0),
                Vector2::Y,
                near,
            )
        };

        assert_eq!(
            upward(5.0, line, Point2::new(5.0, 12.0)),
            Some(Point2::new(5.0, 10.0))
        );
        assert_eq!(upward(25.0, line, Point2::new(25.0, 10.0)), None);
        assert_eq!(
            upward(50.0, circle, Point2::new(50.0, -8.0)),
            Some(Point2::new(50.0, -10.0))
        );
        assert_eq!(
            upward(50.0, circle, Point2::new(50.0, 8.0)),
            Some(Point2::new(50.0, 10.0))
        );
        assert_eq!(
            upward(-50.0, arc, Point2::new(-50.0, -8.0)),
            Some(Point2::new(-50.0, 10.0))
        );
        assert_eq!(
            upward(7.0, EntityId::HORIZONTAL_AXIS, Point2::ZERO),
            Some(Point2::new(7.0, 0.0))
        );
        assert_eq!(upward(7.0, EntityId::VERTICAL_AXIS, Point2::ZERO), None);
    }

    #[test]
    fn an_acquired_line_extends_past_its_ends_for_snapping() {
        let mut sketch = Sketch::new(Plane::XY);

        let line = sketch.add_line(Point2::new(0.0, 0.0), Point2::new(10.0, 10.0));
        let beyond = Point2::new(30.2, 29.8);

        assert_eq!(resolve_at(&sketch, beyond), None);

        let extended = resolve(
            &sketch,
            &Scaled(10.0),
            pointer_at(beyond),
            &[],
            Accept::Anything,
            &[line],
            &[],
        )
        .unwrap();

        assert_eq!(extended.target, Target::Extension(line));
        assert!(extended.position.distance(Point2::new(30.0, 30.0)) < 1e-12);
        assert_eq!(
            extension_guide(&sketch, line, extended.position),
            Some([Point2::new(10.0, 10.0), extended.position])
        );

        let on_it = resolve(
            &sketch,
            &Scaled(10.0),
            pointer_at(Point2::new(3.2, 2.8)),
            &[],
            Accept::Anything,
            &[line],
            &[],
        )
        .unwrap();

        assert_eq!(on_it.target, Target::Curve(line));

        let across = crossing_along(
            &sketch,
            Target::Extension(line),
            Point2::new(20.0, 0.0),
            Vector2::Y,
            beyond,
        );

        assert_eq!(across, Some(Point2::new(20.0, 20.0)));

        let inside = crossing_along(
            &sketch,
            Target::Extension(line),
            Point2::new(5.0, 0.0),
            Vector2::Y,
            beyond,
        );

        assert_eq!(inside, None);
    }

    #[test]
    fn the_four_sides_of_a_circle_are_snap_targets_and_an_arc_keeps_those_it_sweeps() {
        let mut sketch = Sketch::new(Plane::XY);

        let circle = sketch.add_circle(Point2::new(50.0, 0.0), 10.0);
        let centre = point_of(&sketch, circle, 0);
        let arc_centre = Point2::new(-50.0, 30.0);

        sketch.add_arc(
            arc_centre,
            arc_centre + Vector2::from_angle(-PI / 4.0) * 10.0,
            arc_centre + Vector2::from_angle(3.0 * PI / 4.0) * 10.0,
        );

        let top = resolve_at(&sketch, Point2::new(50.4, 10.3)).unwrap();

        assert_eq!(
            top.target,
            Target::Quadrant {
                curve: circle,
                centre,
                side: Side::Top,
            }
        );
        assert_eq!(top.position, Point2::new(50.0, 10.0));
        assert!(matches!(
            resolve_at(&sketch, Point2::new(-50.3, 39.8)).map(|snapped| snapped.target),
            Some(Target::Quadrant {
                side: Side::Top,
                ..
            })
        ));
        assert_eq!(
            resolve_at(&sketch, Point2::new(-50.3, 20.2)).map(|snapped| snapped.target),
            None
        );
        assert!(matches!(
            resolve_at(&sketch, Point2::new(-39.8, 30.1)).map(|snapped| snapped.target),
            Some(Target::Quadrant {
                side: Side::Right,
                ..
            })
        ));
        assert_eq!(
            resolve_at(&sketch, Point2::new(-60.3, 30.1)).map(|snapped| snapped.target),
            None
        );
        assert_eq!(
            resolve(
                &sketch,
                &Scaled(10.0),
                pointer_at(Point2::new(50.4, 10.3)),
                &[],
                Accept::Points,
                &[],
                &[],
            ),
            None
        );
    }

    #[test]
    fn the_other_ends_of_an_ellipse_axes_and_the_middle_of_an_elliptical_arc_are_snap_targets() {
        let mut sketch = Sketch::new(Plane::XY);

        let ellipse = sketch.add_ellipse(Point2::new(50.0, 20.0), Point2::new(60.0, 20.0), 4.0);
        let (centre, major) = (point_of(&sketch, ellipse, 0), point_of(&sketch, ellipse, 1));
        let slanted = sketch.add_ellipse(Point2::new(0.0, 50.0), Point2::new(6.0, 58.0), 3.0);
        let arc_centre = Point2::new(-50.0, 30.0);
        let arc = sketch.add_elliptical_arc(
            arc_centre,
            arc_centre + Vector2::new(10.0, 0.0),
            4.0,
            arc_centre + Vector2::new(10.0, 0.0),
            arc_centre + Vector2::new(-10.0, 0.0),
        );

        let far = resolve_at(&sketch, Point2::new(40.3, 20.2)).unwrap();
        let below = resolve_at(&sketch, Point2::new(50.2, 16.2)).unwrap();
        let across = resolve_at(&sketch, Point2::new(0.0 - 2.4, 50.0 + 1.8)).unwrap();
        let middle = resolve_at(&sketch, arc_centre + Vector2::new(0.2, 4.1)).unwrap();

        assert_eq!(far.position, Point2::new(40.0, 20.0));
        assert_eq!(
            far.target,
            Target::AxisEnd {
                curve: ellipse,
                centre,
                major,
                end: EllipseEnd::FarMajor,
            }
        );
        assert_eq!(
            far.target.joins(&sketch, EntityId::from_raw(99)),
            vec![Constraint::Symmetric {
                first: major,
                second: EntityId::from_raw(99),
                about: centre,
            }]
        );
        assert!((below.position - Point2::new(50.0, 16.0)).length() < 1e-9);
        assert_eq!(
            below.target.joins(&sketch, EntityId::from_raw(99)),
            vec![
                Constraint::Coincident(EntityId::from_raw(99), ellipse),
                Constraint::OnMinorAxis {
                    point: EntityId::from_raw(99),
                    ellipse,
                },
            ]
        );
        assert!(matches!(
            across.target,
            Target::AxisEnd {
                curve,
                end: EllipseEnd::Minor,
                ..
            } if curve == slanted
        ));
        assert_eq!(
            across.target.joins(&sketch, EntityId::from_raw(99)),
            vec![
                Constraint::Coincident(EntityId::from_raw(99), slanted),
                Constraint::OnMinorAxis {
                    point: EntityId::from_raw(99),
                    ellipse: slanted,
                },
            ]
        );
        assert_eq!(middle.target, Target::Midpoint(arc));
        assert!((middle.position - (arc_centre + Vector2::new(0.0, 4.0))).length() < 1e-9);
        assert_eq!(
            resolve_at(&sketch, arc_centre + Vector2::new(0.2, -3.9)).map(|snapped| snapped.target),
            None
        );
    }

    #[test]
    fn a_line_from_outside_a_circle_finds_where_it_would_touch_it() {
        let mut sketch = Sketch::new(Plane::XY);

        let circle = sketch.add_circle(Point2::ZERO, 10.0);
        let from = Point2::new(20.0, 0.0);
        let expected = Point2::new(5.0, 75.0_f64.sqrt());

        let touch = tangents_from(
            (&sketch, None),
            &Scaled(10.0),
            pointer_at(expected + Vector2::new(0.3, 0.2)),
            from,
        )
        .unwrap();

        assert_eq!(touch.target, Target::Tangent(circle));
        assert!(touch.position.distance(expected) < 1e-12);
        assert!((touch.position - from).dot(touch.position).abs() < 1e-9);

        let inside = tangents_from(
            (&sketch, None),
            &Scaled(10.0),
            pointer_at(expected),
            Point2::new(1.0, 0.0),
        );

        assert_eq!(inside, None);

        let far = tangents_from(
            (&sketch, None),
            &Scaled(10.0),
            pointer_at(Point2::new(5.0, 6.0)),
            from,
        );

        assert_eq!(far, None);
    }

    #[test]
    fn a_slot_and_a_rounded_rectangle_have_centres_but_a_lopsided_one_does_not() {
        let mut sketch = Sketch::new(Plane::XY);
        let joined = |sketch: &mut Sketch, pieces: &[(Point2, Point2, Option<Point2>)]| {
            let ids: Vec<EntityId> = pieces
                .iter()
                .map(|(from, to, centre)| match centre {
                    Some(centre) => sketch.add_arc(*centre, *from, *to),
                    None => sketch.add_line(*from, *to),
                })
                .collect();
            ids
        };

        let slot = joined(
            &mut sketch,
            &[
                (Point2::new(0.0, -5.0), Point2::new(20.0, -5.0), None),
                (
                    Point2::new(20.0, -5.0),
                    Point2::new(20.0, 5.0),
                    Some(Point2::new(20.0, 0.0)),
                ),
                (Point2::new(20.0, 5.0), Point2::new(0.0, 5.0), None),
                (
                    Point2::new(0.0, 5.0),
                    Point2::new(0.0, -5.0),
                    Some(Point2::new(0.0, 0.0)),
                ),
            ],
        );

        let centre = resolve_at(&sketch, Point2::new(10.2, 0.3)).unwrap();

        assert!(matches!(centre.target, Target::Centre { outline, .. } if outline == slot[0]));
        assert!(centre.position.distance(Point2::new(10.0, 0.0)) < 1e-12);

        let mut lopsided = Sketch::new(Plane::XY);

        joined(
            &mut lopsided,
            &[
                (Point2::new(0.0, -5.0), Point2::new(20.0, -5.0), None),
                (
                    Point2::new(20.0, -5.0),
                    Point2::new(20.0, 5.0),
                    Some(Point2::new(20.0, 0.0)),
                ),
                (Point2::new(20.0, 5.0), Point2::new(0.0, 5.0), None),
                (Point2::new(0.0, 5.0), Point2::new(0.0, -5.0), None),
            ],
        );

        assert!(!matches!(
            resolve_at(&lopsided, Point2::new(10.2, 0.3)).map(|snapped| snapped.target),
            Some(Target::Centre { .. })
        ));
    }

    #[test]
    fn splines_take_points_and_cross_other_curves() {
        let mut sketch = Sketch::new(Plane::XY);

        let spline = sketch.add_spline(&[
            Point2::new(0.0, -20.0),
            Point2::new(10.0, 0.0),
            Point2::new(20.0, 20.0),
        ]);
        let line = sketch.add_line(Point2::new(-10.0, 5.0), Point2::new(30.0, 5.0));
        let on = sketch
            .closest_on_curve(spline, Point2::new(5.0, -9.0))
            .unwrap();

        let snapped = resolve_at(&sketch, on + Vector2::new(0.2, -0.2)).unwrap();

        assert_eq!(snapped.target, Target::Curve(spline));

        let resnapped = sketch.closest_on_curve(spline, snapped.position).unwrap();

        assert!(snapped.position.distance(resnapped) < 1e-9);
        assert!(snapped.position.distance(on) < 0.5);

        let crossing = sketch.curve_crossings(spline, line);
        let [crossing] = crossing[..] else {
            panic!("the line crosses the spline once");
        };
        let at = resolve_at(&sketch, crossing + Vector2::new(0.3, 0.2)).unwrap();

        assert_eq!(
            at.target.min_ordered(),
            Target::Intersection(spline, line).min_ordered()
        );
        assert!(at.position.distance(crossing) < 1e-9);

        let upward = crossing_along(
            &sketch,
            Target::Curve(spline),
            Point2::new(crossing.x, -40.0),
            Vector2::Y,
            crossing,
        )
        .unwrap();

        assert!(upward.distance(crossing) < 1e-6);
    }

    #[test]
    fn two_splines_snap_where_they_cross() {
        let mut sketch = Sketch::new(Plane::XY);

        let first = sketch.add_spline(&[
            Point2::new(0.0, -20.0),
            Point2::new(10.0, 0.0),
            Point2::new(20.0, 20.0),
        ]);
        let second = sketch.add_spline(&[
            Point2::new(0.0, 10.0),
            Point2::new(15.0, 20.0),
            Point2::new(30.0, 0.0),
        ]);

        let [crossing] = sketch.curve_crossings(first, second)[..] else {
            panic!("the splines cross once");
        };

        let at = resolve_at(&sketch, crossing + Vector2::new(0.3, -0.2)).unwrap();

        assert_eq!(
            at.target.min_ordered(),
            Target::Intersection(first, second).min_ordered()
        );
        assert!(at.position.distance(crossing) < 1e-9);
    }

    #[test]
    #[ignore = "a timing benchmark: cargo test --release -p caditor snap_costs -- --ignored --nocapture"]
    fn snap_costs_of_a_drag_of_several_points_on_a_large_sketch() {
        const REPEATS: u32 = 50;

        let sketch = crate::viewport::timing::large_sketch();
        let screen = Scaled(1.0);
        let moving = BTreeSet::new();
        let ends: Vec<(EntityId, Point2)> = sketch
            .entities()
            .filter_map(|(id, entity)| match entity {
                Entity::Point(at) => Some((id, *at)),
                _ => None,
            })
            .take(40)
            .collect();

        let moved: Vec<(EntityId, Pointer)> = ends
            .iter()
            .filter_map(|(id, at)| {
                let sketch = *at + Vector2::new(0.2, 0.1);
                Some((
                    *id,
                    Pointer {
                        screen: screen.to_screen(sketch)?,
                        sketch,
                    },
                ))
            })
            .collect();

        let started = std::time::Instant::now();
        let mut found = 0;

        for _ in 0..REPEATS {
            found += usize::from(
                nearest_moved(
                    (&sketch, None),
                    &screen,
                    &moved,
                    &moving,
                    POINT_TOLERANCE,
                    None,
                    Inferences::default(),
                )
                .is_some(),
            );
        }

        eprintln!(
            "nearest_moved, {} moved points: {:?} per call ({found} found)",
            moved.len(),
            started.elapsed() / REPEATS
        );

        let few = &moved[..3];
        let started = std::time::Instant::now();

        for _ in 0..REPEATS {
            nearest_moved(
                (&sketch, None),
                &screen,
                few,
                &moving,
                POINT_TOLERANCE,
                None,
                Inferences::default(),
            );
        }

        eprintln!(
            "nearest_moved, 3 moved points: {:?} per call",
            started.elapsed() / REPEATS
        );
    }
}
