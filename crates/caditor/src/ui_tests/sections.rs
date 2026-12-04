use caditor_document::FeatureId;
use caditor_geometry::{Plane, Point2, Vector3};
use caditor_sketch::Sketch;
use egui::{Id, Key, Modifiers};

use super::{
    CAMERA_SETTLE, Harness, drag_screen, edit_base_sketch, extruded_plate, plate_on_screen,
    rectangle, run_from_palette,
};
use crate::{
    section_panel,
    selection::{Pickable, SelectionFilter},
};

fn shown_normals(harness: &mut Harness) -> Vec<Vector3> {
    harness
        .built()
        .scene
        .section
        .iter()
        .map(|section| section.plane.normal())
        .collect()
}

fn close(normals: &[Vector3], expected: &[Vector3]) -> bool {
    normals.len() == expected.len()
        && normals
            .iter()
            .zip(expected)
            .all(|(normal, expected)| normal.distance(*expected) < 1e-9)
}

fn run(harness: &mut Harness, query: &str) {
    run_from_palette(harness, query);
    harness.frame();
    harness.frame();
}

#[test]
fn a_section_view_cuts_from_the_palette_follows_a_selected_face_and_never_changes_the_model() {
    let mut harness = Harness::new();

    let (_, top) = extruded_plate(&mut harness);
    let revision = harness.model.revision();

    run(&mut harness, "show or hide the section view");

    assert!(harness.workspace.section.open);
    assert!(harness.shows(section_panel::TITLE));
    assert!(close(&shown_normals(&mut harness), &[Vector3::NEG_Y]));
    assert!((harness.built().scene.section[0].plane.origin().y - 20.0).abs() < 1e-9);

    harness.select([top]);
    harness.frame();
    run(
        &mut harness,
        "put the current section plane on the selected",
    );

    assert_eq!(harness.workspace.section.cuts[0].base, top);
    assert!(close(&shown_normals(&mut harness), &[Vector3::Z]));

    let lid = harness.built().scene.section[0].plane.origin().z;

    run(&mut harness, "flip the side the current section plane");

    assert!(close(&shown_normals(&mut harness), &[Vector3::NEG_Z]));
    assert!((harness.built().scene.section[0].plane.origin().z - lid).abs() < 1e-9);

    run(&mut harness, "add a section plane");

    assert_eq!(harness.workspace.section.current, 1);
    assert!(close(
        &shown_normals(&mut harness),
        &[Vector3::NEG_Z, Vector3::NEG_Y]
    ));

    run(&mut harness, "remove the current section plane");

    assert_eq!(harness.workspace.section.cuts.len(), 1);

    run(&mut harness, "show or hide the section view");

    assert!(!harness.workspace.section.open);
    assert!(harness.built().scene.section.is_empty());
    assert_eq!(harness.model.revision(), revision);
}

#[test]
fn slicing_while_sketching_cuts_the_bodies_in_front_of_the_sketch_plane_only_while_it_is_edited() {
    let mut harness = Harness::new();

    extruded_plate(&mut harness);
    edit_base_sketch(&mut harness);

    assert!(harness.built().scene.section.is_empty());

    run(&mut harness, "slice the bodies at the sketch plane");

    let section = harness.built().scene.section;

    assert_eq!(section.len(), 1);
    assert!(section[0].plane.normal().distance(Vector3::Z) < 1e-9);
    assert!(section[0].plane.origin().z.abs() < 1e-9);

    harness.click("Finish sketch");
    harness.workspace.viewport.advance(CAMERA_SETTLE);
    harness.frame();
    harness.frame();

    assert!(harness.built().scene.section.is_empty());
    assert!(harness.workspace.viewport.sketch_slice());
}

fn selected_curves(harness: &Harness, sketch: FeatureId) -> usize {
    harness
        .workspace
        .viewport
        .selection()
        .iter()
        .filter(|pickable| matches!(pickable, Pickable::SketchEntity { feature, .. } if *feature == sketch))
        .count()
}

#[test]
fn a_box_over_sketch_curves_leaves_out_what_a_section_plane_cuts_away() {
    let mut harness = Harness::new();
    let mut sketch = Sketch::new(Plane::XY);

    rectangle(&mut sketch, Point2::new(0.0, 0.0), Point2::new(40.0, 40.0));

    let plate = harness.add_sketch(sketch);

    harness.select([]);
    run_from_palette(&mut harness, "fit view");
    harness.workspace.viewport.advance(CAMERA_SETTLE);
    harness.frame();
    harness.frame();

    let (low, high) = plate_on_screen(&harness);
    let margin = egui::vec2(12.0, 12.0);

    harness
        .workspace
        .viewport
        .set_filter(SelectionFilter::SketchGeometry);

    drag_screen(&mut harness, low - margin, high + margin);

    let whole = selected_curves(&harness, plate);

    run(&mut harness, "show or hide the section view");

    let (low, high) = plate_on_screen(&harness);

    drag_screen(&mut harness, low - margin, high + margin);

    let cut = selected_curves(&harness, plate);

    assert_eq!(whole, 4);
    assert_eq!(cut, 3);
}

#[test]
fn a_section_offset_moves_the_plane_while_typed_and_goes_back_when_left_unentered() {
    let mut harness = Harness::new();

    extruded_plate(&mut harness);
    run(&mut harness, "show or hide the section view");

    let offset = Id::unique(("section", harness.workspace.section.cuts[0].id, "offset"));
    let stored = harness.workspace.section.cuts[0].offset.clone();
    let origin = |harness: &mut Harness| harness.built().scene.section[0].plane.origin().y;
    let before = origin(&mut harness);

    harness.focus_field(offset);
    harness.key(Key::A, Modifiers::COMMAND);
    harness.type_text("5 mm");
    harness.frame();
    harness.frame();

    let while_typed = origin(&mut harness);

    harness.key(Key::Escape, Modifiers::NONE);
    harness.frame();
    harness.frame();

    assert!((while_typed - before).abs() > 1e-6);
    assert_eq!(harness.workspace.section.cuts[0].offset, stored);
    assert!((origin(&mut harness) - before).abs() < 1e-9);
}

#[test]
fn clicking_a_plane_card_makes_it_current_and_reset_puts_it_back_through_its_base() {
    let mut harness = Harness::new();

    extruded_plate(&mut harness);
    run(&mut harness, "show or hide the section view");
    run(&mut harness, "add a section plane");

    let base = harness.workspace.section.cuts[0].base;

    harness.workspace.section.cuts[0].tilt =
        caditor_expression::Expression::measure(30.0, caditor_expression::Unit::Degree);
    harness.workspace.section.cuts[0].flipped = true;
    harness.frame();

    let current_before = harness.workspace.section.current;

    harness.click("Plane 1");
    harness.frame();

    let current_after = harness.workspace.section.current;

    harness.click_topmost_button(section_panel::RESET_PLANE);
    harness.frame();

    assert_eq!(current_before, 1);
    assert_eq!(current_after, 0);
    assert_eq!(
        harness.workspace.section.cuts[0],
        crate::section::Cut {
            id: harness.workspace.section.cuts[0].id,
            ..crate::section::Cut::through(base)
        }
    );
}

#[test]
fn two_lines_of_one_sketch_put_the_section_on_that_sketch() {
    let mut harness = Harness::new();
    let mut sketch = Sketch::new(Plane::XY);

    let first = sketch.add_line(Point2::new(0.0, 0.0), Point2::new(10.0, 0.0));
    let second = sketch.add_line(Point2::new(10.0, 0.0), Point2::new(10.0, 10.0));
    let feature = harness.add_sketch(sketch);

    run(&mut harness, "show or hide the section view");

    harness.select([first, second].map(|entity| Pickable::SketchEntity { feature, entity }));
    harness.frame();
    run(
        &mut harness,
        "put the current section plane on the selected",
    );

    assert!(matches!(
        harness.workspace.section.cuts[0].base,
        Pickable::SketchEntity { feature: base, .. } if base == feature
    ));
    assert!(close(&shown_normals(&mut harness), &[Vector3::Z]));
}

#[test]
fn a_flipped_plane_still_moves_into_the_side_it_keeps() {
    let mut harness = Harness::new();

    extruded_plate(&mut harness);
    run(&mut harness, "show or hide the section view");
    run(&mut harness, "flip the side the current section plane");

    let flipped_normal = harness.built().scene.section[0].plane.normal();
    let flipped_origin = harness.built().scene.section[0].plane.origin();

    harness.workspace.section.cuts[0].offset =
        caditor_expression::Expression::measure(5.0, caditor_expression::Unit::Millimetre);
    harness.frame();

    let moved = harness.built().scene.section[0].plane.origin();

    assert!(flipped_normal.dot(moved - flipped_origin) < -4.9);
}

#[test]
fn removing_a_plane_leaves_the_next_plane_without_the_removed_planes_invalid_draft() {
    let mut harness = Harness::new();

    extruded_plate(&mut harness);
    run(&mut harness, "show or hide the section view");
    run(&mut harness, "add a section plane");

    let first = harness.workspace.section.cuts[0].id;
    let second = harness.workspace.section.cuts[1].id;

    harness.type_into_field(Id::unique(("section", first, "offset")), "zz here");
    harness.frame();

    assert!(harness.shows("zz here"));

    harness.click_topmost_button("Remove this section plane");
    harness.frame();
    harness.frame();

    assert_eq!(harness.workspace.section.cuts.len(), 1);
    assert_eq!(harness.workspace.section.cuts[0].id, second);
    assert!(!harness.shows("zz here"));
}
