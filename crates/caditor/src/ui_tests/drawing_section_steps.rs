use caditor_document::{DrawnView, ResolvedStep, SectionExtent, SectionLines, SectionView};
use egui::{Key, Modifiers, accesskit::Role};

use super::{Harness, drawings::wait_for_views, extruded_plate, run_from_palette};
use crate::{
    drawing_section_steps::{
        ADD_STEP, PLANE_AT, STEP_AT, STEPPED, step_at_field_id, step_plane_field_id,
    },
    drawings_panel::{ADD_SECTION, HALF_SECTION},
};

fn section(harness: &Harness) -> SectionView {
    harness.document().drawings().drawings[0].sections[0].clone()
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

fn checkbox_enabled(harness: &Harness, name: &str) -> Option<bool> {
    harness
        .accessible
        .iter()
        .find(|(_, node)| node.role() == Role::CheckBox && node.label() == Some(name))
        .map(|(_, node)| !node.is_disabled())
}

fn resolved_steps(harness: &Harness) -> Vec<ResolvedStep> {
    section(harness)
        .resolve(
            harness.document(),
            harness.model.evaluation(),
            harness.model.parameters(),
        )
        .unwrap()
        .steps
}

#[test]
fn a_section_is_stepped_in_the_panel_its_steps_moved_added_removed_and_undone() {
    let mut harness = Harness::new();

    extruded_plate(&mut harness);
    run_from_palette(&mut harness, "New drawing");
    harness.frame();
    wait_for_views(&mut harness);
    harness.click(ADD_SECTION);
    harness.frame();
    wait_for_views(&mut harness);

    let drawing = harness.document().drawings().drawings[0].id;

    assert_eq!(section(&harness).extent, SectionExtent::Full);
    assert!(!harness.shows(STEP_AT));

    harness.click(STEPPED);
    harness.frame();
    wait_for_views(&mut harness);
    harness.read_screen();

    let first = resolved_steps(&harness);
    let bounds = harness
        .workspace
        .drawings
        .job(&harness.model)
        .unwrap()
        .views
        .iter()
        .find(|(placed, _)| placed.view == DrawnView::Section('A'))
        .and_then(|(_, outcome)| outcome.as_ref().as_ref().ok()?.bounds)
        .unwrap();

    assert_eq!(first.len(), 1);
    assert!((first[0].offset - 20.0).abs() < 1e-6);
    assert!(first[0].at > bounds.min().y && first[0].at < bounds.max().y);
    assert!(harness.shows(STEP_AT) && harness.shows(PLANE_AT));
    assert_eq!(harness.model.undo_label(), Some("Make a stepped section"));
    assert_eq!(cut(&harness).steps.len(), 1);
    assert_eq!(checkbox_enabled(&harness, HALF_SECTION), Some(false));

    harness.type_into_field(step_plane_field_id(drawing, 'A', 0), "30 mm");
    harness.type_into_field(step_at_field_id(drawing, 'A', 0), "2 mm");
    harness.frame();
    wait_for_views(&mut harness);

    let moved = resolved_steps(&harness);
    let lines = cut(&harness);
    let plan = harness.workspace.drawings.plan(&harness.model).unwrap();

    assert_eq!(
        moved,
        vec![ResolvedStep {
            at: 2.0,
            offset: 30.0
        }]
    );
    assert!((lines.steps[0].cutting.origin().x - 30.0).abs() < 1e-6);
    assert!((lines.cutting.origin().x - 20.0).abs() < 1e-6);
    assert!(!lines.hatching.is_empty());
    assert_eq!(plan.cutting[0].chain.len(), 4);

    harness.click(ADD_STEP);
    harness.frame();

    let added = resolved_steps(&harness);

    assert_eq!(added.len(), 2);
    assert!(added[1].at > 2.0 && (added[1].offset - 30.0).abs() < 1e-6);

    harness.click_button("Remove step 1");
    harness.frame();

    assert_eq!(resolved_steps(&harness), vec![added[1]]);

    harness.key(Key::Z, Modifiers::COMMAND);
    harness.frame();

    assert_eq!(resolved_steps(&harness), added);

    harness.click(STEPPED);
    harness.frame();
    harness.read_screen();

    assert_eq!(section(&harness).extent, SectionExtent::Full);
    assert!(!harness.shows(STEP_AT));
    assert_eq!(checkbox_enabled(&harness, HALF_SECTION), Some(true));
}
