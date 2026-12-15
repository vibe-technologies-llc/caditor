use caditor_document::{
    BodyOperation, Document, Extrude, ExtrudeExtent, FeatureId, FeatureKind, ProjectionSource,
    RegionChoice, SolidFeature, edge_outline,
};
use caditor_expression::{Expression, Unit};
use caditor_geometry::{Plane, Point2, Point3, Vector3};
use caditor_kernel::EdgeReference;
use caditor_sketch::{Entity, EntityId, Sketch};
use egui::{Key, Modifiers};

use super::{CAMERA_SETTLE, Harness, extruded_plate, run_from_palette};
use crate::{
    app::Workspace, bodies::Hold, editing::Tool, model::Action, outlining, selection::Pickable,
};

#[test]
fn the_project_tool_brings_a_face_outline_into_the_sketch_and_follows_the_keyboard() {
    let mut harness = Harness::new();

    let (extrude, _) = extruded_plate(&mut harness);
    let sketch = harness.draw_on_new_sketch();

    harness.use_tool_with(Key::P, Modifiers::ALT);

    let top = harness
        .built()
        .picks
        .pickables()
        .find(|pickable| {
            matches!(pickable, Pickable::Face { body, .. } if *body == extrude)
                && pickable.describe(harness.document(), harness.model.evaluation())
                    == "Extrude 1 › Extrude 1 end face"
        })
        .expect("the top face is pickable while projecting");

    assert_eq!(harness.tool(), Some(Tool::Project));
    assert!(harness.shows(
        "Click an edge, corner or face of a body, a curve or point of another sketch, an axis, a \
         datum point or the origin, to project it"
    ));

    harness.click_pickable(Plane::XY, Point2::new(20.0, 20.0), top);
    harness.settle();

    let projected: Vec<EntityId> = harness.sketch(sketch).projected().collect();
    let shown = harness.shown(sketch);

    let lines: Vec<EntityId> = projected
        .iter()
        .copied()
        .filter(|id| matches!(shown.entity(*id), Some(Entity::Line { .. })))
        .collect();

    assert_eq!(lines.len(), 4);
    assert!(
        harness
            .model
            .undo_label()
            .is_some_and(|label| label.starts_with("Project the edges of"))
    );

    for line in &lines {
        let (start, end) = shown.line_endpoints(*line).unwrap();

        for end in [start, end] {
            assert!(
                [0.0, 40.0].iter().any(|edge| (end.x - edge).abs() < 1e-9)
                    && [0.0, 40.0].iter().any(|edge| (end.y - edge).abs() < 1e-9),
                "{end} is not a corner of the plate"
            );
        }
    }

    harness.click_pickable(Plane::XY, Point2::new(20.0, 20.0), top);
    harness.settle();

    assert!(harness.shows_containing("already projected into it"));
    assert_eq!(harness.sketch(sketch).projected().count(), projected.len());

    harness.key(Key::N, Modifiers::NONE);
    harness.frame();

    assert!(harness.shows_containing("Project "));
}

#[test]
fn the_intersect_tool_draws_where_the_sketch_cuts_a_face_the_whole_body_or_a_datum_plane() {
    let mut harness = Harness::new();

    let (_, top) = extruded_plate(&mut harness);
    let mut transaction = harness.document().transaction("Datum");

    let datum = transaction.add_feature(
        "Plane 1",
        FeatureKind::Datum(caditor_document::Datum::Plane(
            caditor_document::DatumPlane {
                base: caditor_document::PlaneReference::Principal(
                    caditor_document::PrincipalPlane::Yz,
                ),
                rotation: None,
                offset: Expression::Measure(10.0, Unit::Millimetre),
            },
        )),
    );

    harness.perform(Action::Apply(transaction.finish()));
    harness.settle();

    let across = Plane::from_frame(Point3::new(0.0, 20.0, 0.0), -Vector3::Y, Vector3::X).unwrap();
    let sketch = harness.add_sketch(Sketch::new(across));

    harness.edit(sketch);
    harness.workspace.viewport.advance(CAMERA_SETTLE);
    harness.frame();

    let lines = |harness: &Harness| {
        let shown = harness.shown(sketch);
        harness
            .sketch(sketch)
            .projected()
            .filter(|id| matches!(shown.entity(*id), Some(Entity::Line { .. })))
            .count()
    };

    harness.use_tool_with(Key::I, Modifiers::ALT);

    assert_eq!(harness.tool(), Some(Tool::Intersect));
    assert!(harness.shows_containing("Shift-click for its whole body"));
    assert!(
        harness
            .built()
            .picks
            .pickables()
            .any(|pickable| pickable == Pickable::Datum(datum))
    );

    harness.click_pickable(across, Point2::new(20.0, 5.0), top);
    harness.settle();

    assert_eq!(lines(&harness), 1);
    assert_eq!(
        harness.model.undo_label(),
        Some("Intersect Extrude 1 end face")
    );

    harness.click_pickable(across, Point2::new(20.0, 5.0), top);
    harness.settle();

    assert!(harness.shows_containing(crate::projecting::ALREADY_INTERSECTED));

    for _ in 0..20 {
        if harness.workspace.viewport.keyboard_highlight() == Some(top) {
            break;
        }

        harness.key(Key::N, Modifiers::NONE);
        harness.frame();
    }

    assert_eq!(harness.workspace.viewport.keyboard_highlight(), Some(top));

    harness.key(Key::Space, Modifiers::SHIFT);
    harness.frame();
    harness.settle();

    assert_eq!(lines(&harness), 4);
    assert_eq!(harness.model.undo_label(), Some("Intersect Extrude 1"));

    harness.click_pickable(across, Point2::new(10.0, 5.0), Pickable::Datum(datum));
    harness.settle();

    let along = harness
        .sketch(sketch)
        .projected()
        .find(|id| harness.sketch(sketch).is_construction(*id))
        .expect("the datum plane's cut is a construction line");
    let (start, end) = harness.shown(sketch).line_endpoints(along).unwrap();

    assert_eq!(lines(&harness), 5);
    assert!((across.to_world(start).x - 10.0).abs() < 1e-9);
    assert!((across.to_world(end).x - 10.0).abs() < 1e-9);
}

#[test]
fn the_intersect_tool_draws_where_a_principal_plane_crosses_the_sketch() {
    let mut harness = Harness::new();
    let across = Plane::from_frame(Point3::new(0.0, 20.0, 0.0), -Vector3::Y, Vector3::X).unwrap();

    let sketch = harness.add_sketch(Sketch::new(across));

    harness.edit(sketch);
    harness.workspace.viewport.advance(CAMERA_SETTLE);
    harness.frame();

    let principal = |harness: &mut Harness, plane: caditor_document::PrincipalPlane| {
        harness
            .built()
            .picks
            .pickables()
            .any(|pickable| pickable == Pickable::Plane(plane))
    };

    assert!(!principal(
        &mut harness,
        caditor_document::PrincipalPlane::Xy
    ));

    harness.use_tool_with(Key::I, Modifiers::ALT);

    assert!(principal(
        &mut harness,
        caditor_document::PrincipalPlane::Xy
    ));
    assert!(principal(
        &mut harness,
        caditor_document::PrincipalPlane::Yz
    ));
    assert!(!principal(
        &mut harness,
        caditor_document::PrincipalPlane::Xz
    ));

    let level = Pickable::Plane(caditor_document::PrincipalPlane::Xy);

    harness.click_pickable(across, Point2::new(5.0, 0.0), level);
    harness.settle();

    let along = harness
        .sketch(sketch)
        .projected()
        .find(|id| harness.sketch(sketch).is_construction(*id))
        .expect("the principal plane's cut is a construction line");
    let (start, end) = harness.shown(sketch).line_endpoints(along).unwrap();

    assert_eq!(harness.model.undo_label(), Some("Intersect the XY plane"));
    assert!(across.to_world(start).z.abs() < 1e-9 && across.to_world(end).z.abs() < 1e-9);

    harness.click_pickable(across, Point2::new(5.0, 0.0), level);
    harness.settle();

    assert!(harness.shows_containing(crate::projecting::ALREADY_INTERSECTED));
}

#[test]
fn the_project_tool_brings_in_the_principal_axes_the_origin_and_datum_points() {
    let mut harness = Harness::new();

    let mut transaction = harness.document().transaction("Spot");
    let offset = ["7 mm", "3 mm", "4 mm"].map(|text| harness.document().parse(text).unwrap());

    let spot = transaction.add_feature(
        "Spot",
        FeatureKind::Datum(caditor_document::Datum::Point(
            caditor_document::DatumPoint {
                base: caditor_document::PointReference::Origin,
                offset,
            },
        )),
    );

    harness.perform(Action::Apply(transaction.finish()));
    harness.settle();

    let across = Plane::from_frame(Point3::new(0.0, 20.0, 0.0), -Vector3::Y, Vector3::X).unwrap();
    let sketch = harness.add_sketch(Sketch::new(across));

    harness.edit(sketch);
    harness.workspace.viewport.advance(CAMERA_SETTLE);
    harness.frame();

    let offered = |harness: &mut Harness, wanted: Pickable| {
        harness
            .built()
            .picks
            .pickables()
            .any(|pickable| pickable == wanted)
    };
    let x_axis = Pickable::Axis(crate::selection::Axis::X);

    assert!(!offered(&mut harness, x_axis));

    harness.use_tool_with(Key::P, Modifiers::ALT);

    assert!(offered(&mut harness, x_axis));
    assert!(offered(&mut harness, Pickable::Origin));
    assert!(offered(&mut harness, Pickable::Datum(spot)));

    harness.click_pickable(across, Point2::new(5.0, 0.0), x_axis);
    harness.settle();

    let line = harness
        .sketch(sketch)
        .projected()
        .find(|id| matches!(harness.shown(sketch).entity(*id), Some(Entity::Line { .. })))
        .expect("the X axis is projected as a line");
    let (start, end) = harness.shown(sketch).line_endpoints(line).unwrap();

    assert_eq!(harness.model.undo_label(), Some("Project the X axis"));
    assert!(across.to_world(start).z.abs() < 1e-9 && across.to_world(end).z.abs() < 1e-9);
    assert!((across.to_world(start).x - across.to_world(end).x).abs() > 1.0);

    harness.click_pickable(across, Point2::ZERO, Pickable::Origin);
    harness.settle();

    assert_eq!(harness.model.undo_label(), Some("Project the origin"));

    harness.click_pickable(across, Point2::new(7.0, 4.0), Pickable::Datum(spot));
    harness.settle();

    let shown = harness.shown(sketch);
    let points: Vec<Point3> = harness
        .sketch(sketch)
        .projected()
        .filter(|id| shown.entities_using(*id).is_empty())
        .filter_map(|id| shown.point(id))
        .map(|at| across.to_world(at))
        .collect();

    assert_eq!(harness.model.undo_label(), Some("Project Spot"));
    assert!(
        points
            .iter()
            .any(|point| point.distance(Point3::new(0.0, 20.0, 0.0)) < 1e-9)
    );
    assert!(
        points
            .iter()
            .any(|point| point.distance(Point3::new(7.0, 20.0, 4.0)) < 1e-9)
    );

    harness.click_pickable(across, Point2::new(5.0, 0.0), x_axis);
    harness.settle();

    assert!(harness.shows_containing(crate::projecting::ALREADY_PROJECTED));
}

#[test]
fn shift_click_or_the_palette_projects_a_whole_earlier_sketch_in_one_step() {
    let mut harness = Harness::new();
    let mut outline = Sketch::new(Plane::XY);
    let corners = [
        Point2::new(0.0, 0.0),
        Point2::new(40.0, 0.0),
        Point2::new(40.0, 40.0),
        Point2::new(0.0, 40.0),
    ];

    let first_side = outline.add_line(corners[0], corners[1]);

    for (start, end) in corners.iter().zip(corners.iter().cycle().skip(1)).skip(1) {
        outline.add_line(*start, *end);
    }

    outline.add_point(Point2::new(20.0, 20.0));

    let source = harness.add_sketch(outline);
    let above = Plane::from_frame(Point3::new(0.0, 0.0, 10.0), Vector3::Z, Vector3::X).unwrap();
    let sketch = harness.add_sketch(Sketch::new(above));

    harness.edit(sketch);
    harness.workspace.viewport.advance(CAMERA_SETTLE);
    harness.frame();

    let side = Pickable::SketchEntity {
        feature: source,
        entity: first_side,
    };
    let shift_click = |harness: &mut Harness| {
        let position = harness.hover_pickable(above, Point2::new(20.0, 0.0), side);

        harness
            .events
            .push(egui::Event::ModifiersChanged(Modifiers::SHIFT));
        harness.frame();

        for pressed in [true, false] {
            harness.events.push(egui::Event::PointerButton {
                pos: position,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::SHIFT,
            });
            harness.frame();
        }

        harness
            .events
            .push(egui::Event::ModifiersChanged(Modifiers::NONE));
        harness.frame();
        harness.settle();
    };
    let counts = |harness: &Harness| {
        let shown = harness.shown(sketch);
        let projected: Vec<EntityId> = harness.sketch(sketch).projected().collect();

        let lines = projected
            .iter()
            .filter(|id| matches!(shown.entity(**id), Some(Entity::Line { .. })))
            .count();
        let lone = projected
            .iter()
            .filter(|id| matches!(shown.entity(**id), Some(Entity::Point(_))))
            .filter(|id| shown.entities_using(**id).is_empty())
            .count();
        (lines, lone)
    };

    harness.use_tool_with(Key::P, Modifiers::ALT);
    harness.hover_pickable(above, Point2::new(20.0, 0.0), side);
    harness.frame();

    assert!(harness.shows_containing("or with Shift all of Plate"));

    shift_click(&mut harness);

    assert_eq!(counts(&harness), (4, 1));
    assert_eq!(
        harness.model.undo_label(),
        Some("Project 4 curves and 1 point of Plate")
    );

    harness.perform(Action::Undo);
    harness.settle();
    harness.click_pickable(above, Point2::new(20.0, 0.0), side);
    harness.settle();

    assert_eq!(counts(&harness), (1, 0));
    assert!(
        harness
            .model
            .undo_label()
            .is_some_and(|label| label.starts_with("Project Line") && label.ends_with("of Plate"))
    );

    shift_click(&mut harness);

    assert_eq!(counts(&harness), (4, 1));
    assert_eq!(
        harness.model.undo_label(),
        Some("Project 3 curves and 1 point of Plate")
    );
    assert!(harness.shows_containing("1 curve of Plate was already projected, so it was left out"));

    shift_click(&mut harness);

    assert!(harness.shows_containing("Every curve and point of Plate is already projected"));

    harness.perform(Action::Undo);
    harness.perform(Action::Undo);
    harness.settle();

    assert_eq!(counts(&harness), (0, 0));

    for _ in 0..40 {
        if matches!(
            harness.workspace.viewport.keyboard_highlight(),
            Some(Pickable::SketchEntity { feature, .. }) if feature == source
        ) {
            break;
        }

        harness.key(Key::N, Modifiers::NONE);
        harness.frame();
    }

    run_from_palette(&mut harness, "project every curve of another sketch");
    harness.settle();

    assert_eq!(counts(&harness), (4, 1));
    assert_eq!(
        harness.model.undo_label(),
        Some("Project 4 curves and 1 point of Plate")
    );
}

#[test]
fn an_unlinked_projection_stays_where_it_is_while_the_rest_follow_the_face() {
    let mut harness = Harness::new();

    let (_, top) = extruded_plate(&mut harness);
    let plate = harness
        .document()
        .features()
        .find(|feature| feature.name == "Plate")
        .map(caditor_document::Feature::id)
        .expect("the plate's sketch");
    let sketch = harness.draw_on_new_sketch();

    harness.use_tool_with(Key::P, Modifiers::ALT);
    harness.click_pickable(Plane::XY, Point2::new(20.0, 20.0), top);
    harness.settle();

    let side_at = |harness: &Harness, level: f64| {
        let shown = harness.shown(sketch);
        shown
            .entities()
            .map(|(id, _)| id)
            .find(|id| {
                shown.line_endpoints(*id).is_some_and(|(start, end)| {
                    (start.y - level).abs() < 1e-9 && (end.y - level).abs() < 1e-9
                })
            })
            .expect("a side of the plate at that level")
    };
    let bottom = side_at(&harness, 0.0);
    let reach = |harness: &Harness, line: EntityId| {
        let (start, end) = harness.shown(sketch).line_endpoints(line).unwrap();
        start.x.max(end.x)
    };

    harness.use_tool(Key::Escape);
    harness.select([Pickable::SketchEntity {
        feature: sketch,
        entity: bottom,
    }]);
    run_from_palette(&mut harness, "keep the selected projections");
    harness.settle();

    assert_eq!(
        harness.model.undo_label(),
        Some(format!("Unlink {}", harness.sketch(sketch).entity_label(bottom)).as_str())
    );
    assert!(harness.shows_containing("no longer follows Extrude 1"));
    assert!(!harness.sketch(sketch).is_projected(bottom));
    assert_eq!(harness.sketch(sketch).projected().count(), 9);

    let widened: Vec<(EntityId, Entity)> = harness
        .sketch(plate)
        .entities()
        .filter_map(|(id, entity)| match entity {
            Entity::Point(at) if (at.x - 40.0).abs() < 1e-9 => {
                Some((id, Entity::Point(Point2::new(60.0, at.y))))
            }

            _ => None,
        })
        .collect();
    let mut transaction = harness.document().transaction("Widen the plate");

    for (id, entity) in widened {
        transaction.edit(caditor_document::Edit::SetSketchEntity {
            feature: plate,
            id,
            entity,
        });
    }

    harness.perform(Action::Apply(transaction.finish()));
    harness.settle();

    let top_side = side_at(&harness, 40.0);

    assert!((reach(&harness, top_side) - 60.0).abs() < 1e-9);
    assert!((reach(&harness, bottom) - 40.0).abs() < 1e-9);

    harness.perform(Action::Undo);
    harness.perform(Action::Undo);
    harness.settle();

    assert!(harness.sketch(sketch).is_projected(bottom));
}

#[test]
fn the_palette_projects_the_outline_of_the_highlighted_body_as_one_undoable_step() {
    let mut harness = Harness::new();

    let (extrude, _) = extruded_plate(&mut harness);
    let sketch = harness.draw_on_new_sketch();

    harness.use_tool_with(Key::P, Modifiers::ALT);
    harness.settle();

    let projected = |harness: &Harness| harness.sketch(sketch).projected().count();

    highlight_body(&mut harness, extrude);
    run_from_palette(&mut harness, "project the outline of a body");
    harness.settle();

    let shown = harness.shown(sketch);
    let lines = harness
        .sketch(sketch)
        .projected()
        .filter(|id| matches!(shown.entity(*id), Some(Entity::Line { .. })))
        .count();

    assert_eq!(lines, 4, "the plate seen square is a rectangle");
    assert!(
        harness
            .model
            .undo_label()
            .is_some_and(|label| label.starts_with("Project the outline of"))
    );

    run_from_palette(&mut harness, "project the outline of a body");
    harness.settle();

    assert!(harness.shows_containing("is already projected into this sketch"));

    harness.perform(Action::Undo);
    harness.settle();

    assert_eq!(projected(&harness), 0);
}

fn highlight_body(harness: &mut Harness, body: FeatureId) {
    for _ in 0..80 {
        if matches!(
            harness.workspace.viewport.keyboard_highlight(),
            Some(Pickable::Face { body: found, .. } | Pickable::Edge { body: found, .. } | Pickable::Vertex { body: found, .. })
                if found == body
        ) {
            return;
        }

        harness.key(Key::N, Modifiers::NONE);
        harness.frame();
    }
}

fn outline_lines(harness: &Harness, sketch: FeatureId) -> usize {
    let shown = harness.shown(sketch);
    harness
        .sketch(sketch)
        .projected()
        .filter(|id| matches!(shown.entity(*id), Some(Entity::Line { .. })))
        .count()
}

#[test]
fn the_outline_of_a_body_is_worked_out_off_the_window_thread_and_projected_when_it_arrives() {
    let mut harness = Harness::new();

    let (extrude, _) = extruded_plate(&mut harness);
    let sketch = harness.draw_on_new_sketch();

    harness.use_tool_with(Key::P, Modifiers::ALT);
    harness.settle();
    highlight_body(&mut harness, extrude);

    let hold = Hold::holding();

    harness.model.hold_outlines(hold.clone());

    let label = harness.model.undo_label().map(str::to_owned);

    run_from_palette(&mut harness, "project the outline of a body");
    harness.frame();
    harness.frame();

    let working = harness.model.is_outlining();
    let progress = harness.shows_containing("Working out the outline of");
    let waiting = harness.sketch(sketch).projected().count();
    let unchanged = harness.model.undo_label().map(str::to_owned);

    run_from_palette(&mut harness, "project the outline of a body");
    harness.frame();

    let refused = harness.shows_containing(outlining::STILL_OUTLINING);

    hold.release();
    harness.wait_until("the outline is projected", |harness| {
        !harness.model.is_outlining()
    });
    harness.settle();

    assert!(working);
    assert!(
        progress,
        "the status bar says which outline is being worked out"
    );
    assert_eq!(waiting, 0);
    assert_eq!(unchanged, label);
    assert!(refused, "a second outline waits for the first");
    assert_eq!(outline_lines(&harness, sketch), 4);
    assert!(
        harness
            .model
            .undo_label()
            .is_some_and(|label| label.starts_with("Project the outline of"))
    );
}

#[test]
fn cancelling_the_outline_from_the_palette_or_with_escape_leaves_the_sketch_unchanged() {
    let mut harness = Harness::new();

    let (extrude, _) = extruded_plate(&mut harness);
    let sketch = harness.draw_on_new_sketch();

    harness.use_tool_with(Key::P, Modifiers::ALT);
    harness.settle();
    highlight_body(&mut harness, extrude);

    let hold = Hold::holding();

    harness.model.hold_outlines(hold.clone());

    let revision = harness.model.revision();

    run_from_palette(&mut harness, "project the outline of a body");
    harness.frame();

    let working = harness.model.is_outlining();

    run_from_palette(&mut harness, "cancel projecting the outline");
    harness.frame();

    let stopped = harness.shows(outlining::STOPPED);
    let idle = !harness.model.is_outlining();

    run_from_palette(&mut harness, "project the outline of a body");
    harness.frame();

    let working_again = harness.model.is_outlining();

    harness.key(Key::Escape, Modifiers::NONE);
    harness.frame();

    let escaped = !harness.model.is_outlining();

    hold.release();
    harness.settle();

    assert!(working && working_again);
    assert!(stopped && idle && escaped);
    assert!(harness.shows(outlining::STOPPED));
    assert_eq!(outline_lines(&harness, sketch), 0);
    assert_eq!(harness.sketch(sketch).projected().count(), 0);
    assert_eq!(harness.model.revision(), revision);
}

fn projected_block() -> (Document, FeatureId, FeatureId) {
    let mut outline = Sketch::new(Plane::XY);
    let corners = [(0.0, 0.0), (40.0, 0.0), (40.0, 30.0), (0.0, 30.0)];

    for index in 0..4 {
        let (from, to) = (corners[index], corners[(index + 1) % 4]);

        outline.add_line(Point2::new(from.0, from.1), Point2::new(to.0, to.1));
    }

    let mut document = Document::default();

    let mut transaction = document.transaction("Build");

    let sketch = transaction.add_feature("Outline", FeatureKind::from(outline));
    let base = transaction.add_feature(
        "Base",
        FeatureKind::Solid(SolidFeature::Extrude(Extrude {
            sketch,
            regions: RegionChoice::All,
            extent: ExtrudeExtent::one_side(Expression::Measure(5.0, Unit::Millimetre), false),
            operation: BodyOperation::NewBody,
            start: None,
            other_bodies: Vec::new(),
            taper: None,
            wall: None,
            direction: None,
        })),
    );

    document.apply(transaction.finish()).unwrap();
    (document, sketch, base)
}

fn project_front_top(harness: &mut Harness, base: FeatureId) -> FeatureId {
    let solid = harness.model.evaluation().body(base).unwrap();
    let (edge, _) = solid
        .edges()
        .find(|(_, edge)| {
            let middle = edge.curve().point(edge.interval().middle());
            middle.distance(Point3::new(20.0, 0.0, 5.0)) < 1e-9
        })
        .unwrap();

    let reference = EdgeReference::capture(solid, edge).unwrap();
    let outline = edge_outline(solid, edge, &Plane::XZ).unwrap();

    let mut transaction = harness.document().transaction("Project");

    let side = transaction.add_feature("Side", FeatureKind::from(Sketch::new(Plane::XZ)));

    transaction.add_projection(
        side,
        ProjectionSource::Edge {
            body: base,
            edge: reference,
        },
        &outline,
    );
    harness.perform(Action::Apply(transaction.finish()));
    harness.settle();
    side
}

fn notch_front(harness: &mut Harness, outline: FeatureId) {
    let before = harness.sketch(outline).clone();
    let mut after = before.clone();

    after.add_line(Point2::new(15.0, 0.0), Point2::new(15.0, 5.0));
    after.add_line(Point2::new(15.0, 5.0), Point2::new(25.0, 5.0));
    after.add_line(Point2::new(25.0, 5.0), Point2::new(25.0, 0.0));

    let front = after
        .entities()
        .map(|(id, _)| id)
        .find(|id| {
            after
                .line_endpoints(*id)
                .is_some_and(|(start, end)| start.y.abs() < 1e-9 && end.y.abs() < 1e-9)
        })
        .unwrap();

    after.trim(front, Point2::new(20.0, 0.0)).unwrap();

    let mut transaction = harness.document().transaction("Notch");

    transaction.reshape_sketch(outline, &before, &after);
    harness.perform(Action::Apply(transaction.finish()));
    harness.settle();
}

#[test]
fn a_projected_edge_a_notch_cut_in_two_projects_both_pieces_from_its_failure_or_the_palette() {
    let (document, outline, base) = projected_block();
    let mut harness = Harness::starting(None, document, Workspace::new());

    harness.settle();

    let side = project_front_top(&mut harness, base);

    notch_front(&mut harness, outline);

    let failed = harness.model.evaluation().failed_count();
    let offered = harness.shows("Project both pieces");

    harness.click("Project both pieces");
    harness.settle();

    let label = harness.model.undo_label().map(str::to_owned);
    let repaired = harness.model.evaluation().failed_count();
    let projected = harness.sketch(side).projected().count();

    harness.perform(Action::Undo);
    harness.settle();

    let failed_again = harness.model.evaluation().failed_count();

    harness.click("Side");
    run_from_palette(&mut harness, "update references");
    harness.settle();

    assert_eq!(failed, 1);
    assert!(offered);
    assert!(
        label
            .as_deref()
            .is_some_and(|label| label.starts_with("Project both pieces of ")),
        "{label:?}"
    );
    assert_eq!(repaired, 0);
    assert_eq!(projected, 6);
    assert_eq!(failed_again, 1);
    assert_eq!(harness.model.undo_label(), label.as_deref());
    assert_eq!(harness.model.evaluation().failed_count(), 0);
    assert!(!harness.shows("Project both pieces"));
}
