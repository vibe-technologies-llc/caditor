use caditor_geometry::Point2;
use caditor_sketch::{Entity, EntityId, Sketch, SketchError};

use crate::{
    inference::Inferences,
    snap::{self, Accept, Lookup, Pointer, Screen, Snapped, Target},
    snap_index::SnapIndex,
};

#[derive(Clone, Copy, Debug, Default)]
pub struct CentreSnapping<'a> {
    pub index: Option<&'a SnapIndex>,
    pub inferred: Inferences,
    pub points_only: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Aim {
    Point(EntityId, Point2),
    Snapped(Snapped),
    Free(Point2),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Placed {
    Point(EntityId),
    Free(Point2),
}

impl Aim {
    pub fn under(
        sketch: &Sketch,
        screen: &impl Screen,
        pointer: Pointer,
        snapping: CentreSnapping,
    ) -> Self {
        let snapped = (!snapping.points_only)
            .then(|| {
                let lookup = Lookup {
                    pending: &[],
                    accept: Accept::Anything,
                    extended: &[],
                    ignored: &[],
                    bodies: None,
                    index: snapping.index,
                    inferred: snapping.inferred,
                };
                snap::resolve_inferring(sketch, screen, pointer, lookup)
            })
            .flatten();

        match snapped {
            Some(Snapped {
                target: Target::Point(point),
                position,
            }) => Self::Point(point, position),
            Some(
                snapped @ Snapped {
                    target:
                        Target::Curve(_)
                        | Target::Extension(_)
                        | Target::Midpoint(_)
                        | Target::Quadrant { .. }
                        | Target::AxisEnd { .. }
                        | Target::Tangent(_)
                        | Target::Intersection(..)
                        | Target::Centre { .. }
                        | Target::Centroid(_),
                    ..
                },
            ) => Self::Snapped(snapped),
            Some(Snapped {
                target: Target::Pending(_) | Target::Body(_) | Target::BodyMidway(..),
                ..
            })
            | None => match point_under(sketch, screen, pointer) {
                Some(point) => Self::Point(point, sketch.point(point).unwrap_or(pointer.sketch)),
                None => Self::Free(pointer.sketch),
            },
        }
    }

    pub fn at(self) -> Point2 {
        match self {
            Self::Point(_, at) | Self::Free(at) => at,
            Self::Snapped(snapped) => snapped.position,
        }
    }

    pub fn entities(self) -> Vec<EntityId> {
        match self {
            Self::Point(point, _) => vec![point],
            Self::Snapped(snapped) => snapped.target.involved().collect(),
            Self::Free(_) => Vec::new(),
        }
    }

    pub fn on_words(self, sketch: &Sketch) -> Option<String> {
        match self {
            Self::Point(point, _) => Some(format!("on {}", sketch.entity_label(point))),

            Self::Snapped(snapped) => {
                let label = snapped.target.label(sketch);

                Some(match label.strip_prefix("On ") {
                    Some(on) => format!("on {on}"),
                    None => format!("on the {}", lowercase_first(&label)),
                })
            }

            Self::Free(_) => None,
        }
    }

    pub fn placed_in(self, sketch: &mut Sketch) -> Result<Placed, SketchError> {
        match self {
            Self::Point(point, _) => Ok(Placed::Point(point)),
            Self::Free(at) => Ok(Placed::Free(at)),

            Self::Snapped(Snapped { position, target }) => {
                let point = sketch.try_add_point(position)?;

                for join in target.joins(sketch, point) {
                    sketch.add_constraint(join)?;
                }
                Ok(Placed::Point(point))
            }
        }
    }
}

fn lowercase_first(text: &str) -> String {
    let mut letters = text.chars();

    match letters.next() {
        Some(first) => first.to_lowercase().chain(letters).collect(),
        None => String::new(),
    }
}

pub fn point_under(sketch: &Sketch, screen: &impl Screen, pointer: Pointer) -> Option<EntityId> {
    sketch
        .entities()
        .filter_map(|(id, entity)| match entity {
            Entity::Point(position) => Some((id, *position)),
            Entity::Line { .. }
            | Entity::Circle { .. }
            | Entity::Arc { .. }
            | Entity::Spline { .. }
            | Entity::Ellipse { .. }
            | Entity::EllipticalArc { .. } => None,
        })
        .chain([(EntityId::ORIGIN, Point2::ZERO)])
        .filter_map(|(id, position)| {
            let offset = screen.to_screen(position)?.distance(pointer.screen);
            (offset <= snap::POINT_TOLERANCE).then_some((offset, id))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, id)| id)
}
