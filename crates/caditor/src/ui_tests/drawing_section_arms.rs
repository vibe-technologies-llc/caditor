use caditor_document::{AlignedSection, DrawnView, SectionExtent, SectionLines, SectionView};
use egui::{Key, Modifiers, Pos2, Rect, accesskit::Role};

use super::{Harness, drawings::wait_for_views, extruded_plate, run_from_palette};
use crate::{
    drawing_section_arms::{ALIGNED, ARM_ANGLE, AXIS_THROUGH, arm_angle_field_id},
    drawing_section_steps::STEPPED,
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

fn checkbox_rect(harness: &Harness, name: &str) -> Rect {
    let bounds = harness
        .accessible
        .iter()
        .find(|(_, node)| node.role() == Role::CheckBox && node.label() == Some(name))
        .and_then(|(_, node)| node.bounds())
        .unwrap();
    Rect::from_min_max(
        Pos2::new(bounds.x0 as f32, bounds.y0 as f32),
        Pos2::new(bounds.x1 as f32, bounds.y1 as f32),
    )
}

fn arm_angle(harness: &Harness) -> Option<f64> {
    section(harness)
        .resolve(
            harness.document(),
            harness.model.evaluation(),
            harness.model.parameters(),
        )
        .unwrap()
        .arm
}

#[test]
fn a_section_is_aligned_in_the_panel_its_angle_turned_refused_past_a_half_turn_and_undone() {
    let mut harness = Harness::new();

    extruded_plate(&mut harness);
    run_from_palette(&mut harness, "New drawing");
    harness.frame();
    wait_for_views(&mut harness);
    harness.click(ADD_SECTION);
    harness.frame();
    wait_for_views(&mut harness);
    harness.read_screen();

    let drawing = harness.document().drawings().drawings[0].id;

    let panel = harness.panel_rect("drawings");
    let aligned = checkbox_rect(&harness, ALIGNED);
    let stepped = checkbox_rect(&harness, STEPPED);
    let delete = harness.button_rect("Delete section A\u{2013}A");

    assert_eq!(section(&harness).extent, SectionExtent::Full);
    assert!(!harness.shows(AXIS_THROUGH));
    assert_eq!(checkbox_enabled(&harness, ALIGNED), Some(true));
    assert!(panel.contains_rect(aligned) && panel.contains_rect(delete));
    assert!((aligned.center().y - stepped.center().y).abs() < 1.0);
    assert!((aligned.center().y - delete.center().y).abs() < 1.0);

    harness.click(ALIGNED);
    harness.frame();
    wait_for_views(&mut harness);
    harness.read_screen();

    let plan = harness.workspace.drawings.plan(&harness.model).unwrap();

    assert_eq!(
        section(&harness).extent,
        SectionExtent::Aligned(AlignedSection::default())
    );
    assert_eq!(harness.model.undo_label(), Some("Make an aligned section"));
    assert!(harness.shows(AXIS_THROUGH) && harness.shows(ARM_ANGLE));
    assert!(cut(&harness).arm.is_some());
    assert!(!cut(&harness).hatching.is_empty());
    assert_eq!(plan.cutting[0].chain.len(), 3);
    assert_eq!(checkbox_enabled(&harness, HALF_SECTION), Some(false));
    assert_eq!(checkbox_enabled(&harness, STEPPED), Some(false));

    harness.type_into_field(arm_angle_field_id(drawing, 'A'), "30 deg");
    harness.frame();
    wait_for_views(&mut harness);

    let turned = cut(&harness).arm.unwrap();

    assert_eq!(arm_angle(&harness), Some(30.0));
    assert!((turned.arm.dot(turned.leg) + 30f64.to_radians().cos()).abs() < 1e-9);

    harness.type_into_field(arm_angle_field_id(drawing, 'A'), "200 deg");
    harness.frame();

    let notice = harness.model.notice().expect("the refusal is told");

    assert_eq!(arm_angle(&harness), Some(30.0));
    assert!(
        notice.text.contains("between 0° and 180°"),
        "{}",
        notice.text
    );

    harness.click(ALIGNED);
    harness.frame();
    harness.read_screen();

    assert_eq!(section(&harness).extent, SectionExtent::Full);
    assert!(!harness.shows(AXIS_THROUGH));
    assert_eq!(checkbox_enabled(&harness, HALF_SECTION), Some(true));

    harness.key(Key::Z, Modifiers::COMMAND);
    harness.frame();

    assert_eq!(arm_angle(&harness), Some(30.0));
}
