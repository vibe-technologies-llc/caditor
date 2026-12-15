use caditor_document::{
    DrawnView, FaceAttachment, FeatureId, ResolvedPlace, SectionLines, SectionPlane, SectionView,
    StandardView,
};
use caditor_geometry::{Plane, Point2, Vector3};
use caditor_sketch::Sketch;
use egui::{Key, Modifiers};

use super::{Harness, drawings::wait_for_views, run_from_palette};
use crate::{
    bodies,
    drawing_section_faces::{CUT_ALONG, THROUGH_FACE, USE_SELECTED_FACE},
    drawings_panel::ADD_SECTION,
    selection::Pickable,
};

fn extruded_step(harness: &mut Harness) -> FeatureId {
    let mut sketch = Sketch::new(Plane::XZ);
    let corners = [
        Point2::new(0.0, 0.0),
        Point2::new(40.0, 0.0),
        Point2::new(40.0, 10.0),
        Point2::new(20.0, 10.0),
        Point2::new(20.0, 20.0),
        Point2::new(0.0, 20.0),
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

fn step_face(harness: &Harness, body: FeatureId, normal: Vector3) -> Pickable {
    let shown = bodies::shown(harness.model.evaluation(), body).unwrap();

    bodies::face_keys(&shown.solid)
        .into_iter()
        .find(|(id, _)| {
            FaceAttachment::capture(body, &shown.solid, *id).is_some_and(|(_, plane)| {
                (plane.normal() - normal).length() < 1e-9
                    && (10.0..=20.0).contains(&plane.origin().dot(normal).round())
            })
        })
        .map(|(_, face)| Pickable::Face { body, face })
        .unwrap()
}

fn sections(harness: &Harness) -> Vec<SectionView> {
    harness.document().drawings().drawings[0].sections.clone()
}

fn cut(harness: &Harness) -> SectionLines {
    let job = harness.workspace.drawings.job(&harness.model).unwrap();
    let (_, outcome) = job
        .views
        .iter()
        .find(|(placed, _)| placed.view == DrawnView::Section('A'))
        .unwrap();
    outcome.as_ref().as_ref().unwrap().section.clone().unwrap()
}

#[test]
fn a_section_is_cut_through_the_selected_face_in_the_panel_and_undone() {
    let mut harness = Harness::new();

    let step = extruded_step(&mut harness);

    run_from_palette(&mut harness, "New drawing");
    harness.frame();
    wait_for_views(&mut harness);
    harness.click(ADD_SECTION);
    harness.frame();
    wait_for_views(&mut harness);
    harness.read_screen();

    let riser = step_face(&harness, step, Vector3::X);
    let tread = step_face(&harness, step, Vector3::Z);

    assert_eq!(sections(&harness)[0].parent, StandardView::Front);
    assert!(!harness.shows(THROUGH_FACE));
    assert!(!harness.shows_containing(CUT_ALONG));

    harness.select([riser]);
    harness.read_screen();

    assert_eq!(harness.button_enabled(THROUGH_FACE), Some(true));

    harness.click(THROUGH_FACE);
    harness.frame();
    wait_for_views(&mut harness);
    harness.read_screen();

    let section = sections(&harness)[0].clone();
    let lines = cut(&harness);

    assert!(matches!(section.plane, SectionPlane::Face(ref face) if face.body == step));
    assert_eq!(
        section.place.resolve(harness.model.parameters()),
        Ok(ResolvedPlace::Offset(0.0))
    );
    assert!((lines.cutting.origin().x - 20.0).abs() < 1e-6);
    assert!((lines.cutting.normal() + Vector3::X).length() < 1e-9);
    assert!(!lines.hatching.is_empty());
    assert!(harness.shows_containing(CUT_ALONG));
    assert_eq!(harness.model.undo_label(), Some("Cut through a face"));
    assert_eq!(harness.button_enabled(USE_SELECTED_FACE), Some(false));

    harness.click("Front view");
    harness.frame();
    harness.click("Top view");
    harness.frame();
    wait_for_views(&mut harness);

    assert_eq!(sections(&harness)[0].parent, StandardView::Top);
    assert_eq!(sections(&harness)[0].plane, section.plane);

    harness.select([tread]);
    harness.read_screen();

    assert_eq!(harness.button_enabled(USE_SELECTED_FACE), Some(false));

    harness.key(Key::Z, Modifiers::COMMAND);
    harness.frame();
    harness.key(Key::Z, Modifiers::COMMAND);
    harness.frame();
    harness.frame();

    assert_eq!(sections(&harness)[0].plane, SectionPlane::Yz);
    assert!(!harness.shows_containing(CUT_ALONG));
}
