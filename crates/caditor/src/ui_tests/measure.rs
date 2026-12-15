use std::time::Instant;

use caditor_document::{
    BodyOperation, Datum, ExtrudeExtent, FeatureId, FeatureKind, PointBy, RegionChoice,
    SolidFeature,
};
use caditor_expression::Expression;
use caditor_geometry::{Plane, Point2, Point3, Vector3};
use caditor_kernel::{Curve, EdgeName};
use caditor_sketch::Sketch;
use egui::{Key, Modifiers};

use super::{
    CAMERA_SETTLE, FILE_TIMEOUT, Harness, add_block, add_peg, extruded_plate, pickable_described,
    run_from_palette, vertex_at,
};
use crate::{
    measure::MIDPOINT,
    measure_panel,
    model::Action,
    selection::{Pickable, PrincipalPlane},
    units::Units,
};

#[test]
fn two_picked_vertices_are_measured_in_the_panel_and_the_view() {
    let mut harness = Harness::new();

    let (body, _) = extruded_plate(&mut harness);
    let revision = harness.model.revision();
    let corner_point = caditor_geometry::Point3::ZERO;
    let far_point = caditor_geometry::Point3::new(40.0, 40.0, 10.0);

    let corner = vertex_at(&harness, body, corner_point);
    let far = vertex_at(&harness, body, far_point);

    harness.key(Key::I, Modifiers::NONE);
    harness.frame();

    assert!(harness.workspace.measure.open);
    assert!(harness.shows(crate::measure_panel::TITLE));

    harness.click_pickable(Plane::XY, Point2::ZERO, corner);

    assert_eq!(
        harness
            .workspace
            .viewport
            .selection()
            .iter()
            .collect::<Vec<_>>(),
        vec![corner]
    );

    let Pickable::Vertex { vertex: key, .. } = corner else {
        panic!("a vertex was picked");
    };
    let shown = crate::bodies::shown(harness.model.evaluation(), body).unwrap();

    let id = crate::bodies::find_vertex(shown, key).expect("the name resolves");

    assert_eq!(shown.names().vertex_name(id), Some(key.name));
    assert_eq!(shown.solid.vertex(id).unwrap().point(), corner_point);

    harness.wait_until("the vertex is measured", |harness| {
        harness.shows("0.000, 0.000, 0.000 mm")
    });

    harness.select([corner, far]);

    let expected = Units::default().measured_length(corner_point.distance(far_point));

    harness.wait_until("the distance is measured", |harness| {
        harness.shows(&expected)
    });

    assert!(
        harness.count_shown(&expected) >= 2,
        "the panel and the view"
    );
    assert!(harness.shows("Between them"));
    assert!(harness.shows("Along X"));
    assert_eq!(harness.count_shown("40.000 mm"), 2);
    assert!(harness.shows("10.000 mm"));
    assert_eq!(harness.model.revision(), revision);

    harness.key(Key::I, Modifiers::NONE);
    harness.frame();

    assert!(!harness.workspace.measure.open);
    assert!(!harness.shows(&expected));
}

fn drill_two_holes(harness: &mut Harness, plate: FeatureId, centres: [Point2; 2]) {
    let top = Plane::from_frame(Point3::new(0.0, 0.0, 10.0), Vector3::Z, Vector3::X).unwrap();
    let mut holes = Sketch::new(top);

    for centre in centres {
        holes.add_circle(centre, 3.0);
    }

    let mut transaction = harness.document().transaction("Drill two holes");

    let sketch = transaction.add_feature("Holes sketch", FeatureKind::from(holes));

    transaction.add_feature(
        "Holes",
        FeatureKind::Solid(SolidFeature::Extrude(caditor_document::Extrude {
            sketch,
            regions: RegionChoice::All,
            extent: ExtrudeExtent::one_side(Expression::parse_stored("10 mm").unwrap(), true),
            operation: BodyOperation::Remove(plate),
            start: None,
            other_bodies: Vec::new(),
            taper: None,
            wall: None,
            direction: None,
        })),
    );
    harness.perform(Action::Apply(transaction.finish()));
    harness.settle();
}

fn top_rims(harness: &Harness, plate: FeatureId) -> Vec<EdgeName> {
    let solid = harness.model.evaluation().body(plate).unwrap();
    solid
        .edges()
        .filter(|(_, edge)| match edge.curve() {
            Curve::Circle(circle) => (circle.center().z - 10.0).abs() < 1e-9,
            _ => false,
        })
        .map(|(_, edge)| edge.name())
        .collect()
}

fn markers_at(harness: &mut Harness, position: Point3) -> usize {
    harness
        .built()
        .scene
        .batches
        .iter()
        .flat_map(|batch| batch.markers.iter())
        .filter(|marker| marker.position.distance(position) < 1e-9)
        .count()
}

#[test]
fn two_hole_edges_selected_show_the_midpoint_of_their_centres_in_the_panel_and_the_view() {
    let mut harness = Harness::new();

    let plate = add_block(
        &mut harness,
        "Plate",
        [Point2::new(0.0, 0.0), Point2::new(40.0, 90.0)],
        "10 mm",
    );

    drill_two_holes(
        &mut harness,
        plate,
        [Point2::new(20.0, 10.0), Point2::new(20.0, 69.0)],
    );

    let rims: Vec<Pickable> = top_rims(&harness, plate)
        .into_iter()
        .map(|edge| Pickable::Edge { body: plate, edge })
        .collect();
    let middle = Point3::new(20.0, 39.5, 10.0);
    let shown_middle = Units::default().measured_position([middle.x, middle.y, middle.z]);
    let unmarked = markers_at(&mut harness, middle);

    harness.select(rims.iter().copied());

    let deadline = Instant::now() + FILE_TIMEOUT;

    while markers_at(&mut harness, middle) == 0 {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for the marker"
        );

        std::thread::sleep(std::time::Duration::from_millis(2));
        harness.frame();
    }

    let marked_with_the_panel_closed = markers_at(&mut harness, middle);
    let panel_shut = !harness.shows(MIDPOINT);

    harness.key(Key::I, Modifiers::NONE);
    harness.wait_until("the midpoint is read", |harness| {
        harness.shows(MIDPOINT) && harness.shows(&shown_middle)
    });

    let marked_with_the_panel_open = markers_at(&mut harness, middle);

    harness.select([]);
    harness.frame();
    harness.frame();

    assert_eq!(rims.len(), 2);
    assert_eq!(unmarked, 0);
    assert_eq!(marked_with_the_panel_closed, 2);
    assert!(panel_shut);
    assert_eq!(marked_with_the_panel_open, 2);
    assert!(harness.shows(measure_panel::TITLE));
    assert_eq!(markers_at(&mut harness, middle), 0);
}

#[test]
fn a_point_made_from_two_selected_hole_edges_is_kept_midway_between_their_centres() {
    let mut harness = Harness::new();

    let plate = add_block(
        &mut harness,
        "Plate",
        [Point2::new(0.0, 0.0), Point2::new(40.0, 90.0)],
        "10 mm",
    );

    drill_two_holes(
        &mut harness,
        plate,
        [Point2::new(20.0, 10.0), Point2::new(20.0, 69.0)],
    );

    let rims: Vec<Pickable> = top_rims(&harness, plate)
        .into_iter()
        .map(|edge| Pickable::Edge { body: plate, edge })
        .collect();

    harness.select(rims);
    harness.click("Point");
    harness.settle();

    let point = harness
        .workspace
        .editing
        .solid()
        .expect("the point is open");
    let datum = harness
        .document()
        .feature(point)
        .and_then(|feature| feature.kind.datum())
        .cloned();
    let placed = crate::datum_tools::result(harness.model.evaluation(), point)
        .and_then(|result| result.point());

    assert!(matches!(datum, Some(Datum::PointBy(PointBy::Midway(..)))));
    assert_eq!(placed, Some(Point3::new(20.0, 39.5, 10.0)));

    let described: Vec<&str> = harness
        .texts
        .iter()
        .map(|(text, _)| text.as_str())
        .filter(|text| text.starts_with("Midway between"))
        .collect();

    assert_eq!(
        described,
        ["Midway between the centres of two round edges of Plate"]
    );
}

#[test]
fn centres_of_mass_are_markers_in_the_view_that_can_be_picked_and_measured() {
    let mut harness = Harness::new();

    let (body, _) = extruded_plate(&mut harness);
    let marker = Pickable::CentreOfMass(body);
    let marked = |harness: &mut Harness| {
        harness
            .built()
            .picks
            .pickables()
            .any(|pickable| pickable == marker)
    };

    assert!(!marked(&mut harness));

    run_from_palette(&mut harness, "show or hide centres of mass");
    harness.settle();

    assert!(marked(&mut harness));

    harness.key(Key::I, Modifiers::NONE);
    harness.select([marker]);
    harness.wait_until("the centre of mass is measured", |harness| {
        harness.shows("Centre of mass of Extrude 1") && harness.shows("Position")
    });

    run_from_palette(&mut harness, "show or hide centres of mass");
    harness.frame();
    harness.frame();

    assert!(!marked(&mut harness));
    assert!(harness.workspace.viewport.selection().is_empty());
}

#[test]
fn the_interference_panel_lists_a_report_once_however_many_frames_draw_it() {
    let mut harness = Harness::new();

    extruded_plate(&mut harness);
    add_peg(&mut harness);

    harness.select([]);
    harness.click(crate::toolbar::INTERFERENCE_LABEL);
    harness.wait_until("the pair is checked", |harness| {
        harness.shows("1 pair overlaps.")
    });

    let built = harness.workspace.interference.listings_built;

    for _ in 0..5 {
        harness.frame();
    }

    assert!(built > 0);
    assert_eq!(harness.workspace.interference.listings_built, built);
    assert!(harness.shows("Extrude 1 and Peg"));
}

#[test]
fn the_interference_panel_finds_bodies_that_overlap_or_touch_and_shows_where() {
    let mut harness = Harness::new();

    let (_, top) = extruded_plate(&mut harness);

    add_peg(&mut harness);
    add_block(
        &mut harness,
        "Block",
        [Point2::new(-20.0, 0.0), Point2::new(0.0, 10.0)],
        "5 mm",
    );

    let block_side = pickable_described(&mut harness, "Block › Block end face");
    let revision = harness.model.revision();

    harness.select([]);
    harness.click(crate::toolbar::INTERFERENCE_LABEL);
    harness.wait_until("every pair is checked", |harness| {
        harness.shows("1 pair overlaps and 1 pair touches.")
    });

    assert!(harness.workspace.interference.open);
    assert!(harness.shows(crate::interference_panel::EVERYTHING));
    assert!(harness.shows("Extrude 1 and Peg"));
    assert!(harness.shows("1000.0 mm³"));
    assert!(harness.shows("35.000, 20.000, 2.500 mm"));
    assert!(harness.shows("Extrude 1 and Block"));
    assert!(harness.shows("0.000, 5.000, 2.500 mm"));
    assert!(harness.shows("Extrude 1 and Block touch"));
    assert!(!harness.shows("Peg and Block"));
    assert_eq!(harness.model.revision(), revision);

    harness.click(crate::interference_panel::SHOW_PLACE);
    harness.frame();
    harness.workspace.viewport.advance(CAMERA_SETTLE);
    harness.frame();

    let target = harness.workspace.viewport.viewpoint().target;

    assert!(
        target.distance(caditor_geometry::Point3::new(35.0, 20.0, 2.5)) < 1e-6,
        "{target:?}"
    );
    assert!(harness.shows("Extrude 1 and Peg overlap"));

    harness.select([block_side]);
    harness.wait_until("the block is checked against the rest", |harness| {
        harness.shows("1 pair touches.")
    });

    assert!(harness.shows_containing("Block against every other body shown"));
    assert!(!harness.shows("Extrude 1 and Peg"));

    harness.select([top, block_side]);
    harness.wait_until("the two chosen bodies are checked", |harness| {
        harness.shows(crate::interference_panel::CHOSEN)
    });

    assert!(harness.shows("1 pair touches."));

    harness.click_button(crate::interference_panel::CLOSE);

    assert!(!harness.workspace.interference.open);
    assert!(!harness.shows("Extrude 1 and Peg overlap"));
}

#[test]
fn planes_axes_and_sketch_curves_are_measured() {
    let mut harness = Harness::new();

    let (_, top) = extruded_plate(&mut harness);
    let mut sketch = Sketch::new(Plane::XY);

    let circle = sketch.add_circle(Point2::new(10.0, 10.0), 5.0);
    let circle_sketch = harness.add_sketch(sketch);

    harness.key(Key::Escape, Modifiers::NONE);
    harness.frame();
    harness.key(Key::I, Modifiers::NONE);
    harness.frame();

    harness.select([Pickable::Plane(PrincipalPlane::Xy), top]);
    harness.wait_until("the gap between the planes is measured", |harness| {
        harness.shows("Gap between the planes")
    });

    let normal_shown = harness.shows("(0, 0, 1)");
    let gap_shown = harness.count_shown("10.000 mm") >= 1;

    harness.select([Pickable::Axis(crate::selection::Axis::Z), top]);
    harness.wait_until("the axis is measured against the face", |harness| {
        harness.shows("Angle to the plane")
    });
    harness.select([Pickable::SketchEntity {
        feature: circle_sketch,
        entity: circle,
    }]);
    harness.wait_until("the circle is measured", |harness| {
        harness.shows("Radius") && harness.shows("Diameter")
    });

    let radius_shown = harness.shows("5.000 mm") && harness.shows("10.000 mm");

    assert!(normal_shown);
    assert!(gap_shown);
    assert!(radius_shown);
    assert!(!harness.shows(crate::measure::UNMEASURABLE));
}

#[test]
fn the_measure_panel_shows_the_mass_properties_of_a_body_and_the_area_of_a_face() {
    let mut harness = Harness::new();

    let (_, top) = extruded_plate(&mut harness);
    let revision = harness.model.revision();

    harness.select([]);
    harness.click(crate::toolbar::MEASURE_LABEL);

    assert!(harness.workspace.measure.open);

    harness.wait_until("the mass properties are shown", |harness| {
        harness.shows("16000.0 mm³")
    });

    assert!(harness.shows(crate::measure_panel::MASS_TITLE));
    assert!(harness.shows("4800.00 mm²"));
    assert!(harness.shows("20.000, 20.000, 5.000 mm"));
    assert!(harness.shows("Extrude 1"));

    harness.select([top]);
    harness.wait_until("the face is measured", |harness| {
        harness.shows("1600.00 mm²")
    });

    assert!(harness.shows("Extrude 1 › Extrude 1 end face"));
    assert!(harness.shows("16000.0 mm³"));
    assert_eq!(harness.model.revision(), revision);

    harness.click_button(crate::measure_panel::CLOSE);

    assert!(!harness.workspace.measure.open);
}

#[test]
fn the_measure_panel_gives_exact_mass_properties_of_a_round_body() {
    let mut harness = Harness::new();
    let mut sketch = Sketch::new(Plane::XY);

    sketch.add_circle(Point2::ZERO, 10.0);
    harness.add_sketch(sketch);
    harness.select([]);
    harness.click("Extrude");
    harness.settle();
    harness.key(Key::Escape, Modifiers::NONE);
    harness.frame();

    harness.click(crate::toolbar::MEASURE_LABEL);
    harness.wait_until("the mass properties are shown", |harness| {
        harness.shows("3141.6 mm³")
    });

    assert!(harness.shows("1256.64 mm²"));
    assert!(harness.shows("20.000 × 20.000 × 10.000 mm"));
    assert!(harness.shows("0.000, 0.000, 5.000 mm"));
    assert!(!harness.shows_containing("display mesh"));
    assert!(!harness.shows_containing("≈"));
}

#[test]
fn the_measure_panel_keeps_the_last_readout_until_the_next_one_arrives() {
    let mut harness = Harness::new();

    let (body, _) = extruded_plate(&mut harness);
    let corner = vertex_at(&harness, body, caditor_geometry::Point3::ZERO);
    let far = vertex_at(
        &harness,
        body,
        caditor_geometry::Point3::new(40.0, 40.0, 10.0),
    );

    harness.key(Key::I, Modifiers::NONE);
    harness.frame();
    harness.select([far]);
    harness.wait_until("the far corner is measured", |harness| {
        harness.shows("40.000, 40.000, 10.000 mm")
    });

    let mut blank_frames = 0;

    harness.select([corner]);

    let deadline = Instant::now() + FILE_TIMEOUT;

    while !harness.shows("0.000, 0.000, 0.000 mm") {
        assert!(Instant::now() < deadline, "the corner is never measured");

        if !harness.shows("40.000, 40.000, 10.000 mm") {
            blank_frames += 1;
        }

        harness.frame();
    }

    assert_eq!(blank_frames, 0);
    assert!(!harness.shows(crate::measure_panel::MEASURING));
}

#[test]
fn working_out_mass_properties_can_be_cancelled_and_asked_for_again() {
    use crate::{
        bodies::{Hold, Holds},
        measure_panel,
    };

    let mut harness = Harness::new();

    extruded_plate(&mut harness);

    let holds = Holds {
        measures: Hold::holding(),
        ..Holds::default()
    };

    harness.model.hold_body_work(&holds);
    harness.select([]);

    harness.click(crate::toolbar::MEASURE_LABEL);
    harness.wait_until("the mass properties are being worked out", |harness| {
        harness.shows(measure_panel::WORKING_OUT_MASSES)
    });

    let working = harness.shows("Working out this body's mass properties.");

    harness.click("Cancel");
    harness.wait_until("the mass properties stopped", |harness| {
        harness.shows(&measure_panel::stopped_masses_text(1)) && !harness.model.masses_pending()
    });

    assert!(working);
    assert!(harness.shows("Stopped before this body's mass properties were worked out."));
    assert!(!harness.shows(measure_panel::WORKING_OUT_MASSES));
    assert!(!harness.shows("16000.0 mm³"));

    holds.measures.release();
    harness.click(measure_panel::WORK_OUT_MASSES);
    harness.wait_until("the mass properties are shown", |harness| {
        harness.shows("16000.0 mm³")
    });

    assert!(!harness.shows(&measure_panel::stopped_masses_text(1)));
    assert!(!harness.shows(measure_panel::WORKING_OUT_MASSES));
}

#[test]
fn copy_all_is_disabled_with_nothing_to_copy_and_copies_the_total_card_with_a_notice() {
    let mut harness = Harness::new();

    harness.key(Key::I, Modifiers::NONE);
    harness.frame();
    harness.read_screen();

    let enabled_when_empty = harness.button_enabled(measure_panel::COPY_ALL);

    add_block(
        &mut harness,
        "first",
        [Point2::new(0.0, 0.0), Point2::new(10.0, 10.0)],
        "10 mm",
    );
    add_block(
        &mut harness,
        "second",
        [Point2::new(20.0, 0.0), Point2::new(30.0, 10.0)],
        "10 mm",
    );
    harness.settle();
    harness.read_screen();

    let enabled_with_bodies = harness.button_enabled(measure_panel::COPY_ALL);

    harness.click_button(measure_panel::COPY_ALL);
    harness.frame();

    let copied = harness.clipboard.clone().unwrap_or_default();
    let notice = harness
        .model
        .notice()
        .map(|notice| notice.text.clone())
        .unwrap_or_default();

    assert_eq!(enabled_when_empty, Some(false));
    assert_eq!(enabled_with_bodies, Some(true));
    assert!(copied.contains("All 2 bodies"), "{copied}");
    assert_eq!(notice, measure_panel::copied_cards(3));
}

#[test]
fn bodies_whose_preparation_was_stopped_say_so_and_leave_the_total_with_a_note() {
    use caditor_geometry::Point2;

    use super::block_into;
    use crate::bodies::{Hold, Holds};

    let mut harness = Harness::new();
    let holds = Holds {
        converts: Hold::holding(),
        ..Holds::default()
    };

    harness.model.hold_body_work(&holds);

    let mut transaction = harness.document().transaction("Add two blocks");

    block_into(
        &mut transaction,
        "Left",
        [Point2::new(0.0, 0.0), Point2::new(10.0, 10.0)],
        "5 mm",
    );
    block_into(
        &mut transaction,
        "Right",
        [Point2::new(20.0, 0.0), Point2::new(30.0, 10.0)],
        "5 mm",
    );
    harness.perform(crate::model::Action::Apply(transaction.finish()));
    harness.select([]);
    harness.click(crate::toolbar::MEASURE_LABEL);
    harness.wait_until("the bodies are being prepared", |harness| {
        harness.model.bodies_preparing().is_some()
    });

    let queued = harness.shows_containing("Waiting for this body to be prepared for display");

    harness.perform(crate::model::Action::StopPreparingBodies);
    harness.frame();
    harness.frame();

    assert!(queued);
    assert!(harness.shows_containing("Preparing this body for display was stopped"));
    assert!(harness.shows_containing("No total for all 2 bodies yet: 2 bodies were stopped"));
    assert!(!harness.shows("Working out this body's mass properties."));
}

#[test]
fn a_readout_behind_the_evaluation_is_dimmed_and_offers_no_menu() {
    use crate::measure::Freshness;

    let mut harness = Harness::new();

    let (body, _) = extruded_plate(&mut harness);
    let corner = vertex_at(&harness, body, caditor_geometry::Point3::ZERO);

    harness.key(Key::I, Modifiers::NONE);
    harness.frame();
    harness.select([corner]);
    harness.wait_until("the corner is measured", |harness| {
        harness.shows("0.000, 0.000, 0.000 mm")
    });
    harness.read_screen();

    let freshness = |harness: &Harness| {
        harness
            .workspace
            .measure
            .measurements
            .shown()
            .map(|(_, freshness)| freshness)
    };
    let live = freshness(&harness);
    let enabled = harness.button_enabled("More for Position");

    harness.model.hold_evaluations(true);

    let mut transaction = harness.document().transaction("Add a block");

    super::block_into(
        &mut transaction,
        "Beside",
        [Point2::new(60.0, 0.0), Point2::new(70.0, 10.0)],
        "5 mm",
    );
    harness.perform(crate::model::Action::Apply(transaction.finish()));
    harness.frame();
    harness.frame();
    harness.read_screen();

    let behind = freshness(&harness);
    let disabled = harness.button_enabled("More for Position");

    harness.model.hold_evaluations(false);
    harness.settle();
    harness.read_screen();

    assert_eq!(live, Some(Freshness::Current));
    assert_eq!(enabled, Some(true));
    assert_eq!(behind, Some(Freshness::Stale));
    assert_eq!(disabled, Some(false));
    assert_eq!(freshness(&harness), Some(Freshness::Current));
    assert_eq!(harness.button_enabled("More for Position"), Some(true));
}
