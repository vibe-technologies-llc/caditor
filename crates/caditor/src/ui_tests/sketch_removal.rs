use std::collections::BTreeMap;

use caditor_document::{
    BodyOperation, Edit, FeatureKind, ProjectionSource, RegionChoice, Revolve, RevolveAxis,
    RevolveExtent, SketchFeature, SolidFeature, sketch_outline,
};
use caditor_expression::{Expression, Unit};
use caditor_geometry::{Plane, Point2};
use caditor_sketch::{Constraint, Entity, EntityId, Sketch, Text, TextAlign};
use egui::{Event, Key, Modifiers};

use super::{Harness, constraints_of_kind, edit_free_sketch, line_ends, rectangle, sketch_entity};
use crate::{
    constraint_remedies::{RESOLVE, Remedy},
    model::Action,
};

struct Projecting {
    work: caditor_document::FeatureId,
    projected: EntityId,
}

fn projecting_a_point(harness: &mut Harness) -> Projecting {
    let mut marks = Sketch::new(Plane::XY);

    let mark = marks.add_point(Point2::new(10.0, 10.0));
    let mut transaction = harness.document().transaction("Sketches");

    let below = transaction.add_feature("Marks", FeatureKind::from(marks.clone()));
    let work = transaction.add_feature("Work", FeatureKind::from(Sketch::new(Plane::XY)));

    let projected = transaction.add_projection(
        work,
        ProjectionSource::SketchEntity {
            sketch: below,
            entity: mark,
        },
        &sketch_outline(&marks, mark, &Plane::XY).unwrap(),
    );

    harness.perform(Action::Apply(transaction.finish()));
    harness.settle();
    Projecting { work, projected }
}

fn text_at(anchor: EntityId) -> Text {
    Text {
        anchor,
        content: "A".to_owned(),
        height: Expression::Measure(5.0, Unit::Millimetre),
        angle: Expression::Measure(0.0, Unit::Degree),
        bold: false,
        italic: false,
        align: TextAlign::Left,
    }
}

#[test]
fn deleting_a_line_drawn_from_a_projected_point_keeps_the_point_and_its_dimension() {
    let mut harness = Harness::new();

    let Projecting { work, projected } = projecting_a_point(&mut harness);

    let mut transaction = harness.document().transaction("Draw");

    let end = transaction.add_sketch_entity(work, Entity::Point(Point2::new(30.0, 10.0)));
    let line = transaction.add_sketch_entity(
        work,
        Entity::Line {
            start: projected,
            end,
        },
    );
    let other = transaction.add_sketch_entity(work, Entity::Point(Point2::new(10.0, 40.0)));

    transaction.add_sketch_constraint(
        work,
        Constraint::Distance {
            from: projected,
            to: other,
            value: Expression::Measure(30.0, Unit::Millimetre),
        },
    );
    harness.perform(Action::Apply(transaction.finish()));
    harness.settle();
    harness.edit(work);

    harness.select([sketch_entity(work, line)]);
    harness.key(Key::Delete, Modifiers::NONE);
    harness.settle();

    let sketch = harness.sketch(work);

    assert!(sketch.entity(line).is_none());
    assert!(sketch.entity(end).is_none());
    assert!(sketch.entity(projected).is_some());
    assert!(sketch.is_projected(projected));
    assert!(sketch.entity(other).is_some());
    assert_eq!(constraints_of_kind(sketch, "Distance").len(), 1);
}

#[test]
fn deleting_a_line_keeps_an_end_another_feature_names() {
    let mut harness = Harness::new();
    let mut sketch = Sketch::new(Plane::XY);

    let line = sketch.add_line(Point2::new(0.0, 0.0), Point2::new(20.0, 0.0));
    let (start, end) = line_ends(&sketch, line);

    let feature = harness.add_sketch(sketch);
    let mut transaction = harness.document().transaction("Name the end");

    transaction.add_feature(
        "Over",
        FeatureKind::Sketch(SketchFeature {
            sketch: Sketch::new(Plane::XY),
            attachment: None,
            projections: BTreeMap::from([(
                EntityId::from_raw(0),
                ProjectionSource::SketchEntity {
                    sketch: feature,
                    entity: end,
                },
            )]),
        }),
    );
    harness.perform(Action::Apply(transaction.finish()));
    harness.settle();
    harness.edit(feature);

    harness.select([sketch_entity(feature, line)]);
    harness.key(Key::Delete, Modifiers::NONE);
    harness.settle();

    let sketch = harness.sketch(feature);

    assert!(sketch.entity(line).is_none());
    assert!(sketch.entity(start).is_none());
    assert!(sketch.entity(end).is_some());
}

#[test]
fn a_cut_the_document_refuses_keeps_the_selection_and_the_clipboard() {
    let mut harness = Harness::new();
    let mut section = Sketch::new(Plane::XZ);

    rectangle(
        &mut section,
        Point2::new(15.0, 0.0),
        Point2::new(25.0, 10.0),
    );

    let axis = section.add_line(Point2::new(0.0, 0.0), Point2::new(0.0, 10.0));
    let sketch = harness.add_sketch(section);
    let mut transaction = harness.document().transaction("Revolve");

    transaction.add_feature(
        "Revolve 1",
        FeatureKind::Solid(SolidFeature::Revolve(Revolve {
            sketch,
            regions: RegionChoice::All,
            axis: RevolveAxis::Sketch(axis),
            extent: RevolveExtent::OneSide {
                angle: Expression::measure(90.0, Unit::Degree),
                reversed: false,
            },
            operation: BodyOperation::NewBody,
            start: None,
            side: None,
            other_bodies: Vec::new(),
            wall: None,
        })),
    );
    harness.perform(Action::Apply(transaction.finish()));
    harness.settle();
    harness.edit(sketch);
    harness.frame();

    let revision = harness.model.revision();

    harness.select([sketch_entity(sketch, axis)]);
    harness.events.push(Event::Cut);
    harness.settle();

    assert!(harness.sketch(sketch).entity(axis).is_some());
    assert_eq!(harness.model.revision(), revision);
    assert!(harness.clipboard.is_none());
    assert!(
        harness
            .workspace
            .viewport
            .selection()
            .contains(sketch_entity(sketch, axis))
    );
    assert!(harness.model.notice().is_some());
}

#[test]
fn cutting_under_a_failing_solve_keeps_a_texts_anchor_and_copies_the_new_constraints() {
    let mut harness = Harness::new();
    let mut sketch = Sketch::new(Plane::XY);

    let line = sketch.add_line(Point2::new(0.0, 0.0), Point2::new(20.0, 0.0));
    let (start, end) = line_ends(&sketch, line);

    let feature = edit_free_sketch(&mut harness, sketch);

    harness.model.hold_evaluations(true);

    let mut transaction = harness.document().transaction("Label the end");

    transaction.add_sketch_text(feature, text_at(end));
    transaction.add_sketch_constraint(feature, Constraint::Horizontal(line));
    harness.perform(Action::Apply(transaction.finish()));
    harness.frame();

    harness.select([sketch_entity(feature, line)]);
    harness.events.push(Event::Cut);
    harness.frame();
    harness.frame();

    let sketch = harness.sketch(feature);

    assert!(sketch.entity(line).is_none());
    assert!(sketch.entity(start).is_none());
    assert!(sketch.entity(end).is_some());
    assert_eq!(sketch.texts().count(), 1);
    assert!(
        harness
            .clipboard
            .as_deref()
            .is_some_and(|copied| copied.contains("\"horizontal\""))
    );
}

#[test]
fn fix_with_everything_selected_locks_what_moves_and_skips_projected_geometry() {
    let mut harness = Harness::new();

    let Projecting { work, projected } = projecting_a_point(&mut harness);

    let mut transaction = harness.document().transaction("Draw");

    let anchor = transaction.add_sketch_entity(work, Entity::Point(Point2::new(60.0, 5.0)));
    let free = transaction.add_sketch_entity(work, Entity::Point(Point2::new(40.0, 5.0)));
    let other = transaction.add_sketch_entity(work, Entity::Point(Point2::new(40.0, 25.0)));

    transaction.add_sketch_entity(
        work,
        Entity::Line {
            start: free,
            end: other,
        },
    );

    transaction.add_sketch_text(work, text_at(anchor));
    harness.perform(Action::Apply(transaction.finish()));
    harness.settle();
    harness.edit(work);

    harness.key(Key::A, Modifiers::COMMAND);
    harness.frame();

    assert!(
        harness
            .workspace
            .viewport
            .selection()
            .contains(sketch_entity(work, projected))
    );

    harness.click_button("Fix");
    harness.settle();

    let fixed: Vec<EntityId> = constraints_of_kind(harness.sketch(work), "Fix")
        .into_iter()
        .filter_map(|constraint| match constraint {
            Constraint::Fix { point, .. } => Some(point),
            _ => None,
        })
        .collect();

    assert_eq!(fixed, vec![free, other]);
}

#[test]
fn a_constraint_added_after_resolve_while_the_recompute_is_held_is_still_tried() {
    let mut harness = Harness::new();
    let mut sketch = Sketch::new(Plane::XY);

    let line = sketch.add_line(Point2::new(0.0, 0.0), Point2::new(30.0, 10.0));
    let (start, end) = line_ends(&sketch, line);

    for (point, at) in [(start, Point2::ZERO), (end, Point2::new(30.0, 10.0))] {
        sketch
            .add_constraint(Constraint::Fix { point, at })
            .unwrap();
    }

    let feature = harness.add_sketch(sketch);

    harness.edit(feature);
    harness.add_stored_constraint(feature, Constraint::Horizontal(line));

    assert!(harness.shows("Conflicting constraints"));

    let horizontal = harness
        .sketch(feature)
        .constraints()
        .find_map(|(id, constraint)| matches!(constraint, Constraint::Horizontal(_)).then_some(id))
        .unwrap();
    let name = harness.sketch(feature).describe_constraint(horizontal);

    harness.click_button(RESOLVE);
    harness.model.hold_evaluations(true);
    harness.click_button(&Remedy::Delete.label(&name));
    harness.frame();

    assert!(harness.sketch(feature).constraint(horizontal).is_none());

    harness.model.hold_sketch_results(true);
    harness.select([sketch_entity(feature, line)]);
    harness.click_button("Horizontal");

    let tried = harness.model.is_checking_constraints();

    harness.model.hold_sketch_results(false);
    harness.model.hold_evaluations(false);
    harness.settle();

    assert!(tried);
    assert!(constraints_of_kind(harness.sketch(feature), "Horizontal").is_empty());
}

#[test]
fn a_dimension_added_while_the_sketch_recomputes_waits_and_is_measured_once_it_settles() {
    let mut harness = Harness::new();
    let mut sketch = Sketch::new(Plane::XY);
    let corners = [
        Point2::new(5.0, 5.0),
        Point2::new(45.0, 5.0),
        Point2::new(45.0, 25.0),
        Point2::new(5.0, 25.0),
    ];

    let sides = [0, 1, 2, 3].map(|index| sketch.add_line(corners[index], corners[(index + 1) % 4]));
    let [bottom, right, top, left] = sides;

    for (index, side) in sides.iter().enumerate() {
        let (_, end) = line_ends(&sketch, *side);
        let (next, _) = line_ends(&sketch, sides[(index + 1) % 4]);

        sketch
            .add_constraint(Constraint::Coincident(end, next))
            .unwrap();
    }

    let (start, end) = line_ends(&sketch, bottom);

    for constraint in [
        Constraint::Horizontal(bottom),
        Constraint::Vertical(right),
        Constraint::Horizontal(top),
        Constraint::Vertical(left),
    ] {
        sketch.add_constraint(constraint).unwrap();
    }

    let width = sketch
        .add_constraint(Constraint::Distance {
            from: start,
            to: end,
            value: Expression::Measure(40.0, Unit::Millimetre),
        })
        .unwrap();

    let feature = edit_free_sketch(&mut harness, sketch);

    harness.settle();

    let before = harness.sketch(feature).constraints().count();
    let (top_start, top_end) = line_ends(harness.sketch(feature), top);

    harness.model.hold_evaluations(true);

    let mut transaction = harness.document().transaction("Widen");

    transaction.edit(Edit::SetDimension {
        feature,
        constraint: width,
        value: Expression::Measure(30.0, Unit::Millimetre),
    });
    harness.perform(Action::Apply(transaction.finish()));
    harness.frame();

    harness.use_tool(Key::D);
    harness.click_pickable(
        Plane::XY,
        Point2::new(25.0, 25.0),
        sketch_entity(feature, top),
    );
    harness.frame();
    harness.key(Key::Enter, Modifiers::NONE);
    harness.frame();
    harness.frame();

    let waiting = harness.model.queued().is_some();
    let meanwhile = harness.sketch(feature).constraints().count();

    harness.model.hold_evaluations(false);
    harness.settle();

    let sketch = harness.sketch(feature);

    assert!(waiting);
    assert_eq!(meanwhile, before);
    assert_eq!(sketch.constraints().count(), before + 1);

    let (added, constraint) = sketch
        .constraints()
        .last()
        .map(|(id, constraint)| (id, constraint.clone()))
        .unwrap();

    assert_eq!(
        constraint,
        Constraint::Distance {
            from: top_start,
            to: top_end,
            value: Expression::Measure(30.0, Unit::Millimetre),
        }
    );
    assert!(!sketch.is_active(added));
    assert_eq!(harness.model.undo_label(), Some("Add reference Distance"));
}

#[test]
fn a_dimension_asked_for_while_the_recompute_is_stopped_is_refused_in_words() {
    let mut harness = Harness::new();
    let mut sketch = Sketch::new(Plane::XY);

    let line = sketch.add_line(Point2::new(0.0, 0.0), Point2::new(20.0, 0.0));

    let feature = edit_free_sketch(&mut harness, sketch);

    harness.settle();
    harness
        .model
        .set_status(crate::model::RecomputeStatus::Stopped);
    harness.select([sketch_entity(feature, line)]);
    harness.use_tool(Key::D);
    harness.frame();
    harness.key(Key::Enter, Modifiers::NONE);
    harness.frame();
    harness.frame();

    assert!(harness.model.queued().is_none());
    assert_eq!(harness.sketch(feature).constraints().count(), 0);
    assert!(
        harness
            .model
            .notice()
            .is_some_and(|notice| notice.text.contains("The sketch is being recalculated"))
    );
}
