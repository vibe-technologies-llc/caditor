use caditor_document::{DrawingRevision, RevisionField};
use egui::{Key, Modifiers};

use super::{
    Harness, Wheel,
    drawings::{drawn, plan, wait_for_views},
    extruded_plate, run_from_palette,
};
use crate::drawing_revisions::{
    ADD_REVISION, ADD_THE_REVISION, KEEP_THE_REVISION, NO_REVISIONS, field_id, today,
};

fn marks_and_descriptions(harness: &Harness) -> Vec<(String, String)> {
    drawn(harness)
        .revisions
        .iter()
        .map(|revision| (revision.mark.clone(), revision.description.clone()))
        .collect()
}

fn pair(mark: &str, description: &str) -> (String, String) {
    (mark.to_owned(), description.to_owned())
}

fn scroll_to_the_revisions(harness: &mut Harness) {
    let over_the_panel = harness.panel_rect("drawings").center();

    harness.wheel_until_shown(over_the_panel, ADD_REVISION, Wheel::Down);
}

fn add_revision(harness: &mut Harness) {
    scroll_to_the_revisions(harness);
    harness.read_screen();
    harness.click_button(ADD_REVISION);
    harness.frame();
    harness.read_screen();
}

fn undo(harness: &mut Harness) {
    harness.key(Key::Z, Modifiers::COMMAND);
    harness.frame();
    harness.frame();
}

#[test]
fn revisions_are_added_changed_and_deleted_in_the_panel_drawn_on_the_sheet_and_undone() {
    let mut harness = Harness::new();

    extruded_plate(&mut harness);
    run_from_palette(&mut harness, "New drawing");
    harness.frame();
    wait_for_views(&mut harness);

    let id = drawn(&harness).id;
    let date = today();

    scroll_to_the_revisions(&mut harness);

    assert!(harness.shows(NO_REVISIONS));

    add_revision(&mut harness);

    assert!(harness.has_button(ADD_THE_REVISION));
    assert!(!harness.has_button(ADD_REVISION));

    harness.type_into_field(field_id(id, RevisionField::Description), "First issue");
    harness.frame();

    assert_eq!(
        drawn(&harness).revisions,
        [DrawingRevision {
            mark: "A".to_owned(),
            description: "First issue".to_owned(),
            date: date.clone(),
            approved: String::new(),
        }]
    );

    add_revision(&mut harness);
    harness.focus_field(field_id(id, RevisionField::Approved));
    harness.type_text("Workshop lead");
    harness.type_into_field(field_id(id, RevisionField::Description), "Bore widened");
    harness.frame();
    harness.read_screen();

    let revisions = drawn(&harness).revisions;
    let sheet = plan(&harness);
    let written: Vec<&str> = sheet
        .texts
        .iter()
        .map(|text| text.content.as_str())
        .collect();

    assert_eq!(revisions.len(), 2);
    assert_eq!(revisions[1].mark, "B");
    assert_eq!(revisions[1].approved, "Workshop lead");
    assert!(harness.shows_containing(&format!("Revision B, {date}: Bore widened")));
    assert!(sheet.revision_table.is_some());
    assert!(written.contains(&"Bore widened"));
    assert!(written.contains(&"Workshop lead"));
    assert_eq!(written.iter().filter(|text| **text == "B").count(), 2);

    harness.click_button("Change revision A");
    harness.frame();
    harness.read_screen();

    assert!(harness.has_button(KEEP_THE_REVISION));

    harness.type_into_field(field_id(id, RevisionField::Description), "First release");
    harness.frame();

    assert_eq!(
        marks_and_descriptions(&harness),
        [pair("A", "First release"), pair("B", "Bore widened")]
    );

    harness.read_screen();
    harness.click_button("Delete revision B");
    harness.frame();

    assert_eq!(
        marks_and_descriptions(&harness),
        [pair("A", "First release")]
    );

    add_revision(&mut harness);
    harness.key(Key::Escape, Modifiers::NONE);
    harness.frame();
    harness.frame();
    harness.read_screen();

    assert!(!harness.has_button(ADD_THE_REVISION));
    assert_eq!(drawn(&harness).revisions.len(), 1);

    undo(&mut harness);

    assert_eq!(
        marks_and_descriptions(&harness),
        [pair("A", "First release"), pair("B", "Bore widened")]
    );

    undo(&mut harness);

    assert_eq!(
        marks_and_descriptions(&harness),
        [pair("A", "First issue"), pair("B", "Bore widened")]
    );

    undo(&mut harness);
    undo(&mut harness);

    assert!(drawn(&harness).revisions.is_empty());
    assert_eq!(plan(&harness).revision_table, None);
}
