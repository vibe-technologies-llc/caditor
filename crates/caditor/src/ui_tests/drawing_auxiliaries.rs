use std::f64::consts::SQRT_2;

use caditor_document::{DrawnView, FaceAttachment, FeatureId, StandardView};
use caditor_geometry::{Plane, Point2, Vector3};
use caditor_sketch::Sketch;
use egui::{Key, Modifiers};

use super::{Harness, Wheel, drawings::wait_for_views, run_from_palette};
use crate::{
    bodies,
    drawing_auxiliaries::{ADD_AUXILIARY, NO_AUXILIARIES, PARTIAL},
    drawings_panel::ADD_DETAIL,
    selection::Pickable,
};

const SLOPE: Vector3 = Vector3::new(SQRT_2 / 2.0, 0.0, SQRT_2 / 2.0);

fn extruded_wedge(harness: &mut Harness) -> FeatureId {
    let mut sketch = Sketch::new(Plane::XZ);
    let corners = [
        Point2::new(30.0, 20.0),
        Point2::new(0.0, 20.0),
        Point2::new(0.0, 0.0),
        Point2::new(40.0, 0.0),
        Point2::new(40.0, 10.0),
    ];

    for (index, corner) in corners.iter().enumerate() {
        sketch.add_line(*corner, corners[(index + 1) % corners.len()]);
    }

    harness.add_sketch(sketch);
    harness.select([]);
    harness.click_tool("Extrude");
    harness.settle();

    let extrude = harness
        .workspace
        .editing
        .solid()
        .expect("the extrusion is open");

    harness.key(Key::Escape, Modifiers::NONE);
    harness.frame();
    harness.frame();
    extrude
}

fn slope(harness: &Harness, body: FeatureId) -> Pickable {
    let shown = bodies::shown(harness.model.evaluation(), body).unwrap();

    bodies::face_keys(&shown.solid)
        .into_iter()
        .find(|(id, _)| {
            FaceAttachment::capture(body, &shown.solid, *id)
                .is_some_and(|(_, plane)| (plane.normal() - SLOPE).length() < 1e-9)
        })
        .map(|(_, face)| Pickable::Face { body, face })
        .unwrap()
}

#[test]
fn an_auxiliary_view_of_the_selected_face_is_added_in_the_panel_drawn_in_projection_and_undone() {
    let mut harness = Harness::new();

    let wedge = extruded_wedge(&mut harness);

    run_from_palette(&mut harness, "New drawing");
    harness.frame();
    wait_for_views(&mut harness);

    let drawing = harness.document().drawings().drawings[0].id;
    let over_the_panel = harness.position_of(ADD_DETAIL);

    harness.wheel_until_shown(over_the_panel, ADD_AUXILIARY, Wheel::Down);
    harness.read_screen();

    assert!(harness.shows(NO_AUXILIARIES));
    assert_eq!(harness.button_enabled(ADD_AUXILIARY), Some(false));

    let face = slope(&harness, wedge);

    harness.select([face]);
    harness.read_screen();

    assert_eq!(harness.button_enabled(ADD_AUXILIARY), Some(true));

    harness.click(ADD_AUXILIARY);
    harness.frame();
    wait_for_views(&mut harness);

    let auxiliaries = harness
        .document()
        .drawing(drawing)
        .unwrap()
        .auxiliaries
        .clone();
    let job = harness.workspace.drawings.job(&harness.model).unwrap();
    let (placed, outcome) = job
        .views
        .iter()
        .find(|(placed, _)| placed.view == DrawnView::Auxiliary('A'))
        .unwrap();
    let front = job
        .plan
        .placed(DrawnView::Standard(StandardView::Front))
        .unwrap();
    let projected = job.plan.projection('A').unwrap();

    assert_eq!(auxiliaries.len(), 1);
    assert_eq!(auxiliaries[0].letter, 'A');
    assert_eq!(auxiliaries[0].parent, StandardView::Front);
    assert_eq!(auxiliaries[0].face.body, wedge);
    assert!(outcome.as_ref().as_ref().is_ok());
    assert!(projected.aligned);
    assert!((placed.extent.center() - front.extent.center()).dot(projected.along) > 0.0);
    assert!(projected.along.x < 0.0 && projected.along.y < 0.0);
    assert!(harness.shows("Auxiliary view A"));
    assert!(harness.shows("It stands in projection from the front view."));
    assert!(!harness.shows(NO_AUXILIARIES));

    harness.key(Key::Z, Modifiers::COMMAND);
    harness.frame();
    harness.frame();

    assert!(
        harness
            .document()
            .drawing(drawing)
            .unwrap()
            .auxiliaries
            .is_empty()
    );
    assert!(harness.shows(NO_AUXILIARIES));
}

#[test]
fn an_auxiliary_view_is_made_partial_in_the_panel_broken_off_and_undone() {
    let mut harness = Harness::new();

    let wedge = extruded_wedge(&mut harness);

    run_from_palette(&mut harness, "New drawing");
    harness.frame();
    wait_for_views(&mut harness);

    let drawing = harness.document().drawings().drawings[0].id;
    let over_the_panel = harness.position_of(ADD_DETAIL);
    let face = slope(&harness, wedge);

    harness.wheel_until_shown(over_the_panel, ADD_AUXILIARY, Wheel::Down);
    harness.select([face]);
    harness.read_screen();
    harness.click(ADD_AUXILIARY);
    harness.frame();
    wait_for_views(&mut harness);
    harness.read_screen();

    let partial =
        |harness: &Harness| harness.document().drawing(drawing).unwrap().auxiliaries[0].partial;
    let breaks = |harness: &Harness| {
        let job = harness.workspace.drawings.job(&harness.model).unwrap();
        let (_, outcome) = job
            .views
            .iter()
            .find(|(placed, _)| placed.view == DrawnView::Auxiliary('A'))
            .unwrap();
        outcome.as_ref().as_ref().unwrap().breaks.len()
    };
    let below = harness.position_of(ADD_AUXILIARY);

    assert!(!partial(&harness));
    assert_eq!(breaks(&harness), 0);

    harness.click(PARTIAL);
    harness.frame();
    wait_for_views(&mut harness);
    harness.read_screen();

    assert!(partial(&harness));
    assert_eq!(breaks(&harness), 2);
    assert_eq!(harness.position_of(ADD_AUXILIARY), below);
    assert_eq!(
        harness.model.undo_label(),
        Some("Make a partial auxiliary view")
    );

    harness.key(Key::Z, Modifiers::COMMAND);
    harness.frame();
    wait_for_views(&mut harness);

    assert!(!partial(&harness));
    assert_eq!(breaks(&harness), 0);
}
