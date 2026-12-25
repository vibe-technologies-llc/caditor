use std::collections::BTreeMap;

use caditor_document::FeatureId;
use caditor_sketch::{Constraint, Entity, EntityId, Sketch};

use crate::{icons, sketch_tools::ConstraintTool};

#[derive(Clone, Debug, Default)]
pub struct LineEnds {
    basis: Option<(FeatureId, u64)>,
    lines: BTreeMap<[EntityId; 2], EntityId>,
}

impl LineEnds {
    pub fn refresh(&mut self, feature: FeatureId, revision: u64, sketch: &Sketch) {
        let basis = Some((feature, revision));

        if self.basis == basis {
            return;
        }

        self.basis = basis;
        self.lines = sketch
            .entities()
            .filter_map(|(id, entity)| match entity {
                Entity::Line { start, end } => Some((ordered(*start, *end), id)),
                _ => None,
            })
            .collect();
    }

    fn joining(&self, from: EntityId, to: EntityId) -> Option<EntityId> {
        self.lines.get(&ordered(from, to)).copied()
    }
}

fn ordered(a: EntityId, b: EntityId) -> [EntityId; 2] {
    if a <= b { [a, b] } else { [b, a] }
}

pub fn measured(sketch: &Sketch, ends: &LineEnds, constraint: &Constraint) -> String {
    let entities = constraint.entities();
    let spanned = match entities.as_slice() {
        [from, to] => ends.joining(*from, *to),
        _ => None,
    };
    match spanned {
        Some(line) => sketch.entity_label(line),

        None => together(
            entities
                .into_iter()
                .map(|entity| sketch.entity_label(entity))
                .collect(),
        ),
    }
}

fn together(labels: Vec<String>) -> String {
    let mut kind = String::new();
    let mut words = String::new();

    for label in labels {
        let (own, number) = match label.rsplit_once(' ') {
            Some((own, number)) if number.parse::<u64>().is_ok() => (own, number),
            _ => ("", label.as_str()),
        };

        if !words.is_empty() {
            words.push_str(", ");
        }

        if !own.is_empty() && own != kind {
            words.push_str(own);
            words.push(' ');
        }

        words.push_str(number);
        own.clone_into(&mut kind);
    }
    words
}

pub fn glyph(constraint: &Constraint) -> &'static str {
    let tool = match constraint {
        Constraint::Coincident(..) => ConstraintTool::Coincident,
        Constraint::Horizontal(_) | Constraint::HorizontalPoints(..) => ConstraintTool::Horizontal,
        Constraint::Vertical(_) | Constraint::VerticalPoints(..) => ConstraintTool::Vertical,

        Constraint::Parallel(..) | Constraint::OnDirection { square: false, .. } => {
            ConstraintTool::Parallel
        }

        Constraint::Perpendicular(..)
        | Constraint::OnMinorAxis { .. }
        | Constraint::OnDirection { square: true, .. } => ConstraintTool::Perpendicular,
        Constraint::Tangent(..) | Constraint::SplineHandle { .. } => ConstraintTool::Tangent,
        Constraint::Curvature(..) | Constraint::Rho { .. } => ConstraintTool::Curvature,
        Constraint::Equal(..) => ConstraintTool::Equal,
        Constraint::Midpoint { .. } => ConstraintTool::Midpoint,
        Constraint::Concentric(..) | Constraint::Centroid { .. } => ConstraintTool::Concentric,
        Constraint::Collinear(..) => ConstraintTool::Collinear,
        Constraint::Symmetric { .. } => ConstraintTool::Symmetric,
        Constraint::Fix { .. } => ConstraintTool::Fix,
        Constraint::Distance { .. } | Constraint::ArcLength { .. } => ConstraintTool::Distance,
        Constraint::HorizontalDistance { .. } => ConstraintTool::HorizontalDistance,
        Constraint::VerticalDistance { .. } => ConstraintTool::VerticalDistance,
        Constraint::Angle { .. } | Constraint::Sweep { .. } => ConstraintTool::Angle,
        Constraint::Radius { .. }
        | Constraint::MajorRadius { .. }
        | Constraint::MinorRadius { .. } => ConstraintTool::Radius,
        Constraint::Diameter { .. } | Constraint::AxisDiameter { .. } => ConstraintTool::Diameter,
    };
    icons::constraint(tool)
}

#[cfg(test)]
mod tests {
    use caditor_expression::{Expression, Unit};
    use caditor_geometry::{Plane, Point2};

    use super::*;

    fn distance(from: EntityId, to: EntityId) -> Constraint {
        Constraint::Distance {
            from,
            to,
            value: Expression::Measure(10.0, Unit::Millimetre),
        }
    }

    #[test]
    fn a_distance_between_the_ends_of_a_line_is_named_after_the_line_either_way_round() {
        let mut sketch = Sketch::new(Plane::XY);
        let mut ends = LineEnds::default();

        let line = sketch.add_line(Point2::ZERO, Point2::new(10.0, 0.0));
        let Some(Entity::Line { start, end }) = sketch.entity(line).cloned() else {
            panic!("a line was added");
        };

        ends.refresh(FeatureId::from_raw(1), 1, &sketch);

        for constraint in [distance(start, end), distance(end, start)] {
            assert_eq!(
                measured(&sketch, &ends, &constraint),
                sketch.entity_label(line)
            );
        }
    }

    #[test]
    fn entities_of_one_kind_share_its_name_and_references_keep_theirs() {
        let words =
            |labels: &[&str]| together(labels.iter().map(|label| (*label).to_owned()).collect());

        assert_eq!(words(&["Point 1", "Point 5"]), "Point 1, 5");
        assert_eq!(words(&["Line 3", "Arc 4"]), "Line 3, Arc 4");
        assert_eq!(words(&["Point 1", "Origin"]), "Point 1, Origin");
        assert_eq!(words(&["Origin", "Point 1"]), "Origin, Point 1");
    }

    #[test]
    fn a_line_drawn_later_is_found_once_the_revision_moves() {
        let mut sketch = Sketch::new(Plane::XY);
        let mut ends = LineEnds::default();
        let feature = FeatureId::from_raw(1);

        ends.refresh(feature, 1, &sketch);

        let line = sketch.add_line(Point2::ZERO, Point2::new(10.0, 0.0));
        let Some(Entity::Line { start, end }) = sketch.entity(line).cloned() else {
            panic!("a line was added");
        };

        ends.refresh(feature, 2, &sketch);

        assert_eq!(ends.joining(start, end), Some(line));
    }
}
