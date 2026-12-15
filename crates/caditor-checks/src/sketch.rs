use arbitrary::{Result, Unstructured};
use caditor_expression::{EvalError, Expression, ParameterId, Quantity, Unit};
use caditor_geometry::{Plane, Point2};
use caditor_sketch::{
    Constraint, Drag, EllipseEnd, Entity, EntityId, FitSpacing, PointTarget, Quadrant, Sketch,
    SplineKind,
};

use crate::{angle, length, point};

const MOST_SHAPES: usize = 8;
const MOST_CONSTRAINTS: usize = 12;
const MOST_SPLINE_POINTS: usize = 5;
const MOST_CORNERS: usize = 5;
pub(crate) const STRANGE_LENGTHS: [f64; 4] = [0.0, -1.0, 1e-9, 2e6];
const SPAN_BINADES: u64 = 53;
const EXPONENT_BIAS: u64 = 1023;
const EXPONENT_SHIFT: u32 = 52;
const MANTISSA: u64 = (1 << EXPONENT_SHIFT) - 1;

pub fn no_parameters(_: ParameterId) -> std::result::Result<Quantity, EvalError> {
    Err(EvalError::ParameterMissing)
}

pub(crate) fn points(sketch: &Sketch) -> Vec<EntityId> {
    sketch
        .entities()
        .filter(|(_, entity)| matches!(entity, Entity::Point(_)))
        .map(|(id, _)| id)
        .collect()
}

fn point_id(input: &mut Unstructured, sketch: &mut Sketch) -> Result<EntityId> {
    let existing = points(sketch);
    match input.int_in_range(0u8..=3)? {
        0 if !existing.is_empty() => Ok(*input.choose(&existing)?),
        1 => Ok(EntityId::ORIGIN),
        _ => Ok(sketch.add_point(point(input)?)),
    }
}

fn insert(sketch: &mut Sketch, entity: Entity) -> Option<EntityId> {
    let id = EntityId::from_raw(sketch.next_id());
    sketch.insert_entity(id, entity).ok().map(|()| id)
}

fn knot_span(input: &mut Unstructured) -> Result<f64> {
    let bits: u64 = input.arbitrary()?;
    let drawn = f64::from_bits(bits);

    if !(drawn.is_finite() && drawn > 0.0) {
        return Ok(drawn);
    }

    let binade = (bits >> EXPONENT_SHIFT) % SPAN_BINADES;
    Ok(f64::from_bits(
        (bits & MANTISSA) | ((EXPONENT_BIAS - binade) << EXPONENT_SHIFT),
    ))
}

fn shape(input: &mut Unstructured, sketch: &mut Sketch) -> Result<Option<EntityId>> {
    Ok(match input.int_in_range(0u8..=5)? {
        0 => Some(sketch.add_point(point(input)?)),

        1 => {
            let (start, end) = (point_id(input, sketch)?, point_id(input, sketch)?);
            insert(sketch, Entity::Line { start, end })
        }

        2 => {
            let center = point_id(input, sketch)?;
            insert(
                sketch,
                Entity::Circle {
                    center,
                    radius: length(input)?,
                },
            )
        }

        3 => {
            let center = point_id(input, sketch)?;
            let start = point_id(input, sketch)?;
            let end = point_id(input, sketch)?;
            insert(sketch, Entity::Arc { center, start, end })
        }

        4 => {
            let count = input.int_in_range(2..=MOST_SPLINE_POINTS)?;
            let points = (0..count)
                .map(|_| point_id(input, sketch))
                .collect::<Result<Vec<_>>>()?;
            let kind = match input.int_in_range(0u8..=4)? {
                0 => SplineKind::Control {
                    closed: input.arbitrary()?,
                },
                1 => SplineKind::Fit {
                    closed: input.arbitrary()?,
                    spacing: if input.arbitrary()? {
                        FitSpacing::Centripetal
                    } else {
                        FitSpacing::Even
                    },
                },
                2 => SplineKind::Conic {
                    rho: input.arbitrary()?,
                },
                3 => SplineKind::Piece {
                    lead: input.arbitrary()?,
                    trail: input.arbitrary()?,
                },

                _ => {
                    let closed: bool = input.arbitrary()?;
                    let spans = if closed {
                        count
                    } else {
                        count.saturating_sub(3)
                    };
                    SplineKind::Knotted {
                        spans: (0..spans)
                            .map(|_| knot_span(input))
                            .collect::<Result<_>>()?,
                        closed,
                    }
                }
            };
            insert(sketch, Entity::Spline { points, kind })
        }

        _ => {
            let corner = point(input)?;
            let far = Point2::new(corner.x + length(input)?, corner.y + length(input)?);

            let corners = [
                corner,
                Point2::new(far.x, corner.y),
                far,
                Point2::new(corner.x, far.y),
            ]
            .map(|position| sketch.add_point(position));
            let mut last = None;

            for (start, end) in corners.iter().zip(corners.iter().cycle().skip(1)) {
                last = insert(
                    sketch,
                    Entity::Line {
                        start: *start,
                        end: *end,
                    },
                )
                .or(last);
            }
            last
        }
    })
}

pub(crate) fn any_entity(input: &mut Unstructured, sketch: &Sketch) -> Result<EntityId> {
    let mut candidates: Vec<EntityId> = sketch.entities().map(|(id, _)| id).collect();

    candidates.extend(EntityId::REFERENCES);

    if input.ratio(1u8, 32)? {
        return Ok(EntityId::from_raw(input.arbitrary()?));
    }
    Ok(*input.choose(&candidates)?)
}

pub fn length_value(input: &mut Unstructured) -> Result<Expression> {
    let value = if input.ratio(1u8, 16)? {
        *input.choose(&STRANGE_LENGTHS)?
    } else {
        length(input)?
    };
    Ok(Expression::measure(value, Unit::Millimetre))
}

pub fn angle_value(input: &mut Unstructured) -> Result<Expression> {
    Ok(Expression::measure(
        angle(input)?.to_degrees(),
        Unit::Degree,
    ))
}

fn some_entities(input: &mut Unstructured, sketch: &Sketch) -> Result<Vec<EntityId>> {
    (0..input.int_in_range(0..=MOST_CORNERS)?)
        .map(|_| any_entity(input, sketch))
        .collect()
}

fn point_target(input: &mut Unstructured, sketch: &Sketch) -> Result<PointTarget> {
    let entity = |input: &mut Unstructured| any_entity(input, sketch);
    Ok(match input.int_in_range(0u8..=5)? {
        0 => PointTarget::Point(entity(input)?),
        1 => PointTarget::Middle(entity(input)?),
        2 => PointTarget::Crossing(entity(input)?, entity(input)?),
        3 => PointTarget::Centroid(some_entities(input, sketch)?),
        4 => PointTarget::Quadrant {
            curve: entity(input)?,
            side: *input.choose(&Quadrant::ALL)?,
        },
        _ => PointTarget::EllipseEnd {
            ellipse: entity(input)?,
            end: *input.choose(&EllipseEnd::ALL)?,
        },
    })
}

pub fn constraint(input: &mut Unstructured, sketch: &Sketch) -> Result<Constraint> {
    let entity = |input: &mut Unstructured| any_entity(input, sketch);
    Ok(match input.int_in_range(0u8..=19)? {
        0 => Constraint::Coincident(entity(input)?, entity(input)?),
        1 => Constraint::Horizontal(entity(input)?),
        2 => Constraint::Vertical(entity(input)?),
        3 => Constraint::HorizontalPoints(entity(input)?, point_target(input, sketch)?),
        4 => Constraint::VerticalPoints(entity(input)?, point_target(input, sketch)?),
        5 => Constraint::Parallel(entity(input)?, entity(input)?),
        6 => Constraint::Perpendicular(entity(input)?, entity(input)?),
        7 => Constraint::Tangent(entity(input)?, entity(input)?),
        8 => Constraint::Equal(entity(input)?, entity(input)?),
        9 => Constraint::Midpoint {
            point: entity(input)?,
            curve: entity(input)?,
        },
        10 => Constraint::Concentric(entity(input)?, entity(input)?),
        11 => Constraint::Collinear(entity(input)?, entity(input)?),
        12 => Constraint::Symmetric {
            first: entity(input)?,
            second: entity(input)?,
            about: entity(input)?,
        },
        13 => Constraint::Fix {
            point: entity(input)?,
            at: point(input)?,
        },
        14 => Constraint::Distance {
            from: entity(input)?,
            to: entity(input)?,
            value: length_value(input)?,
        },

        15 => {
            let (from, to) = (entity(input)?, entity(input)?);
            let value = length_value(input)?;
            if input.arbitrary::<bool>()? {
                Constraint::HorizontalDistance { from, to, value }
            } else {
                Constraint::VerticalDistance { from, to, value }
            }
        }

        16 => Constraint::Angle {
            from: entity(input)?,
            to: entity(input)?,
            reversed: input.arbitrary()?,
            value: angle_value(input)?,
        },
        17 => Constraint::OnDirection {
            point: entity(input)?,
            through: point_target(input, sketch)?,
            line: entity(input)?,
            square: input.arbitrary()?,
        },
        18 => Constraint::Centroid {
            point: entity(input)?,
            corners: some_entities(input, sketch)?,
        },

        _ => {
            let circle = entity(input)?;
            let value = length_value(input)?;
            if input.arbitrary::<bool>()? {
                Constraint::Radius {
                    entity: circle,
                    value,
                }
            } else {
                Constraint::Diameter {
                    entity: circle,
                    value,
                }
            }
        }
    })
}

pub fn sketch(input: &mut Unstructured, plane: Plane) -> Result<Sketch> {
    let mut sketch = Sketch::new(plane);

    for _ in 0..input.int_in_range(1..=MOST_SHAPES)? {
        if let Some(curve) = shape(input, &mut sketch)?
            && input.ratio(1u8, 6)?
        {
            let _ = sketch.set_construction(curve, true);
        }
    }

    for _ in 0..input.int_in_range(0..=MOST_CONSTRAINTS)? {
        let constraint = constraint(input, &sketch)?;
        let _ = sketch.add_constraint(constraint);
    }
    Ok(sketch)
}

pub fn regraded(input: &mut Unstructured, sketch: &Sketch) -> Result<Sketch> {
    let mut graded = sketch.clone();
    let splines: Vec<(EntityId, usize, usize)> = sketch
        .entities()
        .filter_map(|(id, entity)| match entity {
            Entity::Spline {
                points,
                kind: SplineKind::Control { closed: false },
            } if points.len() > 2 => Some((id, 1, points.len() - 1)),
            Entity::Spline {
                points,
                kind: SplineKind::Control { closed: true },
            } => Some((id, 1, SplineKind::most_looped_degree(points.len()))),
            _ => None,
        })
        .collect();

    for (spline, fewest, most) in splines {
        let degree = input.int_in_range(fewest..=most)?;
        let _ = graded.set_spline_degree(spline, degree);
    }
    Ok(graded)
}

pub fn drag(input: &mut Unstructured, sketch: &Sketch) -> Result<Option<Drag>> {
    let existing = points(sketch);

    if existing.is_empty() {
        return Ok(None);
    }
    Ok(Some(Drag::Point {
        point: *input.choose(&existing)?,
        to: point(input)?,
    }))
}
