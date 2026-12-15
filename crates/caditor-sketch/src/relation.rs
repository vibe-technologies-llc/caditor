use std::collections::BTreeMap;

use crate::{
    constraint::Constraint,
    entity::Entity,
    id::{ConstraintId, EntityId},
    sketch::Sketch,
    target::PointTarget,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Direction {
    Level,
    Plumb,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Subject {
    Direction(Direction, [EntityId; 2]),
    Size(EntityId),
    Spacing([EntityId; 2]),
    Pair(&'static str, [EntityId; 2]),
    Single(&'static str, EntityId),
    Triple(&'static str, EntityId, [EntityId; 2]),
    Through(Direction, EntityId, PointTarget),
    Along {
        point: EntityId,
        through: PointTarget,
        line: EntityId,
        square: bool,
    },
    Centre(EntityId, Vec<EntityId>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Opposed {
    Level([EntityId; 2]),
    Plumb([EntityId; 2]),
    Parallel([EntityId; 2]),
    Perpendicular([EntityId; 2]),
}

impl Opposed {
    fn of(sketch: &Sketch, constraint: &Constraint) -> Option<Self> {
        Some(match *constraint {
            Constraint::Horizontal(_)
            | Constraint::Vertical(_)
            | Constraint::HorizontalPoints(..)
            | Constraint::VerticalPoints(..) => match sketch.subject(constraint) {
                Subject::Direction(Direction::Level, ends) => Self::Level(ends),
                Subject::Direction(Direction::Plumb, ends) => Self::Plumb(ends),
                _ => return None,
            },
            Constraint::Parallel(a, b) => Self::Parallel(ordered(a, b)),
            Constraint::Perpendicular(a, b) => Self::Perpendicular(ordered(a, b)),
            _ => return None,
        })
    }

    fn opposite(self) -> Self {
        match self {
            Self::Level(ends) => Self::Plumb(ends),
            Self::Plumb(ends) => Self::Level(ends),
            Self::Parallel(pair) => Self::Perpendicular(pair),
            Self::Perpendicular(pair) => Self::Parallel(pair),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Relations {
    subjects: BTreeMap<Subject, ConstraintId>,
    opposed: BTreeMap<Opposed, ConstraintId>,
}

impl Relations {
    pub fn restating(&self, sketch: &Sketch, constraint: &Constraint) -> Option<ConstraintId> {
        self.subjects.get(&sketch.subject(constraint)).copied()
    }

    pub fn contradicting(&self, sketch: &Sketch, constraint: &Constraint) -> Option<ConstraintId> {
        let opposed = Opposed::of(sketch, constraint)?.opposite();
        self.opposed.get(&opposed).copied()
    }

    pub(crate) fn record(&mut self, sketch: &Sketch, id: ConstraintId, constraint: &Constraint) {
        self.subjects
            .entry(sketch.subject(constraint))
            .or_insert(id);

        if let Some(opposed) = Opposed::of(sketch, constraint) {
            self.opposed.entry(opposed).or_insert(id);
        }
    }
}

impl Sketch {
    pub fn relations(&self) -> Relations {
        let mut relations = Relations::default();

        for (id, constraint) in self.active_constraints() {
            relations.record(self, id, constraint);
        }
        relations
    }

    pub fn restating(&self, constraint: &Constraint) -> Option<ConstraintId> {
        let subject = self.subject(constraint);
        self.active_constraints()
            .find(|(_, existing)| self.subject(existing) == subject)
            .map(|(id, _)| id)
    }

    pub fn contradicting(&self, constraint: &Constraint) -> Option<ConstraintId> {
        let opposed = Opposed::of(self, constraint)?.opposite();
        self.active_constraints()
            .find(|(_, existing)| Opposed::of(self, existing) == Some(opposed))
            .map(|(id, _)| id)
    }

    fn subject(&self, constraint: &Constraint) -> Subject {
        let kind = constraint.kind_name();
        match *constraint {
            Constraint::Horizontal(line) => Subject::Direction(Direction::Level, self.ends(line)),
            Constraint::Vertical(line) => Subject::Direction(Direction::Plumb, self.ends(line)),

            Constraint::HorizontalPoints(point, ref through) => {
                level_subject(Direction::Level, point, through)
            }

            Constraint::VerticalPoints(point, ref through) => {
                level_subject(Direction::Plumb, point, through)
            }

            Constraint::OnDirection {
                point,
                ref through,
                line,
                square,
            } => Subject::Along {
                point,
                through: canonical(through),
                line,
                square,
            },

            Constraint::Centroid { point, ref corners } => {
                let mut corners = corners.clone();

                corners.sort_unstable();
                Subject::Centre(point, corners)
            }

            Constraint::Coincident(a, b)
            | Constraint::Parallel(a, b)
            | Constraint::Perpendicular(a, b)
            | Constraint::Tangent(a, b)
            | Constraint::Curvature(a, b)
            | Constraint::SplineHandle { spline: a, line: b }
            | Constraint::Equal(a, b)
            | Constraint::Concentric(a, b)
            | Constraint::Collinear(a, b)
            | Constraint::HorizontalDistance { from: a, to: b, .. }
            | Constraint::VerticalDistance { from: a, to: b, .. }
            | Constraint::Angle { from: a, to: b, .. } => Subject::Pair(kind, ordered(a, b)),
            Constraint::Distance { from: a, to: b, .. }
            | Constraint::AxisDiameter {
                point: a, axis: b, ..
            } => Subject::Spacing(ordered(a, b)),
            Constraint::Midpoint { point, curve }
            | Constraint::OnMinorAxis {
                point,
                ellipse: curve,
            } => Subject::Pair(kind, [point, curve]),
            Constraint::Symmetric {
                first,
                second,
                about,
            } => Subject::Triple(kind, about, ordered(first, second)),
            Constraint::MajorRadius { ellipse, .. } => Subject::Spacing(self.ends(ellipse)),
            Constraint::Fix { point, .. }
            | Constraint::ArcLength { arc: point, .. }
            | Constraint::Sweep { arc: point, .. }
            | Constraint::MinorRadius { ellipse: point, .. }
            | Constraint::Rho { conic: point, .. } => Subject::Single(kind, point),

            Constraint::Radius { entity, .. } | Constraint::Diameter { entity, .. } => {
                Subject::Size(entity)
            }
        }
    }

    fn ends(&self, line: EntityId) -> [EntityId; 2] {
        match self.entity(line) {
            Some(
                &Entity::Line { start, end }
                | &Entity::Ellipse {
                    center: start,
                    major: end,
                    ..
                }
                | &Entity::EllipticalArc {
                    center: start,
                    major: end,
                    ..
                },
            ) => ordered(start, end),
            _ => [line, line],
        }
    }
}

fn level_subject(direction: Direction, point: EntityId, through: &PointTarget) -> Subject {
    match through.point() {
        Some(other) => Subject::Direction(direction, ordered(point, other)),
        None => Subject::Through(direction, point, canonical(through)),
    }
}

fn canonical(target: &PointTarget) -> PointTarget {
    match target {
        PointTarget::Crossing(first, second) => {
            let [first, second] = ordered(*first, *second);
            PointTarget::Crossing(first, second)
        }

        PointTarget::Centroid(corners) => {
            let mut corners = corners.clone();

            corners.sort_unstable();
            PointTarget::Centroid(corners)
        }

        other => other.clone(),
    }
}

fn ordered(a: EntityId, b: EntityId) -> [EntityId; 2] {
    if a <= b { [a, b] } else { [b, a] }
}

#[cfg(test)]
mod tests {
    use caditor_expression::{Expression, Unit};
    use caditor_geometry::{Plane, Point2};

    use super::*;

    fn mm(value: f64) -> Expression {
        Expression::Measure(value, Unit::Millimetre)
    }

    fn line_with_ends(sketch: &mut Sketch) -> (EntityId, EntityId, EntityId) {
        let line = sketch.add_line(Point2::ZERO, Point2::new(10.0, 1.0));
        let Some(&Entity::Line { start, end }) = sketch.entity(line) else {
            panic!("expected a line");
        };
        (line, start, end)
    }

    #[test]
    fn the_same_relation_on_the_same_items_is_found_in_either_order() {
        let mut sketch = Sketch::new(Plane::XY);

        let (line, start, end) = line_with_ends(&mut sketch);
        let other = sketch.add_line(Point2::new(0.0, 5.0), Point2::new(10.0, 7.0));
        let level = sketch.add_constraint(Constraint::Horizontal(line)).unwrap();

        let parallel = sketch
            .add_constraint(Constraint::Parallel(line, other))
            .unwrap();
        let across = sketch
            .add_constraint(Constraint::HorizontalDistance {
                from: start,
                to: end,
                value: mm(10.0),
            })
            .unwrap();

        assert_eq!(sketch.restating(&Constraint::Horizontal(line)), Some(level));
        assert_eq!(
            sketch.restating(&Constraint::HorizontalPoints(end, start.into())),
            Some(level)
        );
        assert_eq!(
            sketch.restating(&Constraint::Parallel(other, line)),
            Some(parallel)
        );
        assert_eq!(
            sketch.restating(&Constraint::HorizontalDistance {
                from: end,
                to: start,
                value: mm(4.0),
            }),
            Some(across)
        );

        assert_eq!(sketch.restating(&Constraint::Vertical(line)), None);
        assert_eq!(sketch.restating(&Constraint::Horizontal(other)), None);
        assert_eq!(
            sketch.restating(&Constraint::VerticalDistance {
                from: start,
                to: end,
                value: mm(1.0),
            }),
            None
        );
        assert_eq!(sketch.restating(&Constraint::Equal(line, other)), None);
    }

    #[test]
    fn a_radius_and_a_diameter_of_one_circle_restate_each_other() {
        let mut sketch = Sketch::new(Plane::XY);

        let circle = sketch.add_circle(Point2::ZERO, 2.0);
        let other = sketch.add_circle(Point2::X, 2.0);
        let radius = sketch
            .add_constraint(Constraint::Radius {
                entity: circle,
                value: mm(2.0),
            })
            .unwrap();

        assert_eq!(
            sketch.restating(&Constraint::Diameter {
                entity: circle,
                value: mm(4.0),
            }),
            Some(radius)
        );
        assert_eq!(
            sketch.restating(&Constraint::Diameter {
                entity: other,
                value: mm(4.0),
            }),
            None
        );
    }

    #[test]
    fn a_line_cannot_be_level_and_upright_nor_parallel_and_perpendicular() {
        let mut sketch = Sketch::new(Plane::XY);

        let (line, ..) = line_with_ends(&mut sketch);
        let other = sketch.add_line(Point2::new(0.0, 5.0), Point2::new(10.0, 7.0));
        let level = sketch.add_constraint(Constraint::Horizontal(line)).unwrap();

        let parallel = sketch
            .add_constraint(Constraint::Parallel(line, other))
            .unwrap();

        assert_eq!(
            sketch.contradicting(&Constraint::Vertical(line)),
            Some(level)
        );
        assert_eq!(
            sketch.contradicting(&Constraint::Perpendicular(other, line)),
            Some(parallel)
        );
        assert_eq!(sketch.contradicting(&Constraint::Vertical(other)), None);
        assert_eq!(sketch.contradicting(&Constraint::Horizontal(line)), None);

        let relations = sketch.relations();

        assert_eq!(
            relations.contradicting(&sketch, &Constraint::Vertical(line)),
            Some(level)
        );
        assert_eq!(
            relations.contradicting(&sketch, &Constraint::Perpendicular(other, line)),
            Some(parallel)
        );
        assert_eq!(
            relations.contradicting(&sketch, &Constraint::Vertical(other)),
            None
        );
        assert_eq!(
            relations.restating(&sketch, &Constraint::Parallel(other, line)),
            Some(parallel)
        );
        assert_eq!(
            relations.restating(&sketch, &Constraint::Horizontal(other)),
            None
        );
    }

    #[test]
    fn a_line_and_the_points_at_its_ends_oppose_each_other_either_way() {
        let mut sketch = Sketch::new(Plane::XY);

        let (line, start, end) = line_with_ends(&mut sketch);
        let level = sketch.add_constraint(Constraint::Horizontal(line)).unwrap();

        let upright_points = Constraint::VerticalPoints(end, start.into());
        let level_points = Constraint::HorizontalPoints(end, start.into());

        assert_eq!(sketch.contradicting(&upright_points), Some(level));
        assert_eq!(
            sketch.relations().contradicting(&sketch, &upright_points),
            Some(level)
        );
        assert_eq!(sketch.contradicting(&level_points), None);
        assert_eq!(sketch.contradicting(&Constraint::Horizontal(line)), None);

        let mut upright = Sketch::new(Plane::XY);

        let (line, start, end) = line_with_ends(&mut upright);

        let plumb = upright
            .add_constraint(Constraint::VerticalPoints(end, start.into()))
            .unwrap();

        assert_eq!(
            upright.contradicting(&Constraint::Horizontal(line)),
            Some(plumb)
        );
        assert_eq!(
            upright
                .relations()
                .contradicting(&upright, &Constraint::Horizontal(line)),
            Some(plumb)
        );
        assert_eq!(
            upright.contradicting(&Constraint::HorizontalPoints(start, end.into())),
            Some(plumb)
        );
    }
}
