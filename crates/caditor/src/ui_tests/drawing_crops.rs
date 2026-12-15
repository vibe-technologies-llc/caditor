use caditor_document::{DrawnView, MIN_CROP_SIZE, StandardView, ViewCrop};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Vec2, vec2};

use super::{
    Harness,
    drawings::{click_sheet, drawn, drawn_plate_in_view, on_screen, plan, wait_for_views},
    run_from_palette,
};
use crate::{
    commands::Command,
    drawings_panel::CHANGE_CROP,
    model::NoticeKind,
    sheet_crops::{CropHandle, CropLimit},
};

const TOP: DrawnView = DrawnView::Standard(StandardView::Top);

pub(super) fn cropped_top_view_picked() -> Harness {
    let mut harness = drawn_plate_in_view();

    let middle = plan(&harness).placed(TOP).unwrap().extent.center();

    click_sheet(&mut harness, middle);
    run_from_palette(&mut harness, Command::DrawingCrop.title().as_str());
    harness.frame();
    wait_for_views(&mut harness);
    harness.frame();

    assert_eq!(harness.workspace.drawings.canvas().picked(), Some(TOP));
    harness
}

fn crop(harness: &Harness) -> ViewCrop {
    drawn(harness).crop(TOP).expect("the top view is cropped")
}

fn handle_on_screen(harness: &Harness, handle: CropHandle) -> Pos2 {
    let placed = *plan(harness).placed(TOP).unwrap();

    on_screen(harness, placed.on_sheet(handle.at(crop(harness))))
}

fn points_per_model_mm(harness: &Harness) -> f64 {
    let placed = *plan(harness).placed(TOP).unwrap();

    let origin = on_screen(harness, placed.on_sheet(caditor_geometry::Point2::ZERO));
    let along = on_screen(harness, placed.on_sheet(caditor_geometry::Point2::X));
    f64::from(along.x - origin.x)
}

fn press_and_move(harness: &mut Harness, from: Pos2, to: Pos2) {
    harness.events.push(Event::PointerMoved(from));
    harness.frame();
    harness.events.push(Event::PointerButton {
        pos: from,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    harness.frame();

    for step in 1..=4 {
        let position = from + (to - from) * (step as f32 / 4.0);

        harness.events.push(Event::PointerMoved(position));
        harness.frame();
    }
}

fn release(harness: &mut Harness, at: Pos2) {
    harness.events.push(Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    harness.frame();
    harness.frame();
}

fn drag_handle(harness: &mut Harness, handle: CropHandle, by: Vec2) {
    let from = handle_on_screen(harness, handle);

    press_and_move(harness, from, from + by);
    release(harness, from + by);
}

fn undo(harness: &mut Harness) {
    harness.key(Key::Z, Modifiers::COMMAND);
    harness.frame();
    harness.frame();
}

#[test]
fn a_crop_side_and_corner_are_dragged_on_the_sheet_each_one_undoable_change() {
    let mut harness = cropped_top_view_picked();

    let start = crop(&harness);
    let steps = harness.model.undo_steps().count();
    let scale = points_per_model_mm(&harness);

    drag_handle(&mut harness, CropHandle::Right, vec2(-20.0, 7.0));

    let narrowed = crop(&harness);

    assert_eq!(harness.model.undo_steps().count(), steps + 1);
    assert_eq!(harness.model.undo_label(), Some(CHANGE_CROP));
    assert!(
        (start.max.x - narrowed.max.x - 20.0 / scale).abs() < 1e-3,
        "{start:?} {narrowed:?}"
    );
    assert_eq!(narrowed.min, start.min);
    assert_eq!(narrowed.max.y, start.max.y);

    undo(&mut harness);

    assert_eq!(crop(&harness), start);

    wait_for_views(&mut harness);
    harness.frame();
    drag_handle(&mut harness, CropHandle::TopLeft, vec2(10.0, 15.0));

    let cornered = crop(&harness);

    assert_eq!(harness.model.undo_steps().count(), steps + 1);
    assert!((cornered.min.x - start.min.x - 10.0 / scale).abs() < 1e-3);
    assert!((start.max.y - cornered.max.y - 15.0 / scale).abs() < 1e-3);
    assert_eq!(cornered.min.y, start.min.y);
    assert_eq!(cornered.max.x, start.max.x);

    undo(&mut harness);

    assert_eq!(crop(&harness), start);
}

#[test]
fn a_crop_handle_shows_its_crop_live_while_dragged_and_escape_puts_it_back() {
    let mut harness = cropped_top_view_picked();

    let start = crop(&harness);
    let steps = harness.model.undo_steps().count();
    let from = handle_on_screen(&harness, CropHandle::Bottom);
    let to = from + vec2(0.0, -25.0);

    press_and_move(&mut harness, from, to);

    let previewed = harness.workspace.drawings.canvas().previewed_crop();

    assert!(harness.workspace.drawings.canvas().is_dragging());
    assert_eq!(crop(&harness), start);
    assert!(previewed.is_some_and(|shown| shown.min.y > start.min.y && shown.max == start.max));

    harness.key(Key::Escape, Modifiers::NONE);
    harness.frame();

    assert!(!harness.workspace.drawings.canvas().is_dragging());
    assert_eq!(harness.workspace.drawings.canvas().previewed_crop(), None);

    harness
        .events
        .push(Event::PointerMoved(to + vec2(0.0, -10.0)));
    harness.frame();
    release(&mut harness, to + vec2(0.0, -10.0));

    assert_eq!(crop(&harness), start);
    assert_eq!(harness.model.undo_steps().count(), steps);
    assert!(harness.workspace.drawings.sheet_in_view());
    assert_eq!(harness.workspace.drawings.canvas().picked(), Some(TOP));
}

#[test]
fn a_crop_side_dragged_past_the_other_is_held_at_the_smallest_crop_and_says_so() {
    let mut harness = cropped_top_view_picked();

    let start = crop(&harness);
    let words = CropLimit::Smallest.words();
    let from = handle_on_screen(&harness, CropHandle::Right);
    let left = handle_on_screen(&harness, CropHandle::Left);

    let to = Pos2::new(left.x - 40.0, from.y);

    press_and_move(&mut harness, from, to);

    let previewed = harness
        .workspace
        .drawings
        .canvas()
        .previewed_crop()
        .expect("the crop is previewed");

    assert!(harness.shows(&words));
    assert!(previewed.max.x - previewed.min.x >= MIN_CROP_SIZE);
    assert!(previewed.max.x - previewed.min.x < 2.0 * MIN_CROP_SIZE);

    release(&mut harness, to);

    let held = crop(&harness);
    let notice = harness.model.notice().expect("the hold is told");

    assert!(!harness.workspace.drawings.canvas().is_dragging());
    assert_eq!(notice.kind, NoticeKind::Warning);
    assert_eq!(notice.text, words);
    assert_eq!(held.min, start.min);
    assert!(held.is_usable());
    assert!(held.max.x - held.min.x < 2.0 * MIN_CROP_SIZE);
    assert_eq!(held.max.y, start.max.y);
}

#[test]
fn crop_handles_show_only_on_the_picked_cropped_view_and_take_the_drag_from_it() {
    let mut harness = cropped_top_view_picked();

    let start = crop(&harness);
    let middle = plan(&harness).placed(TOP).unwrap().extent.center();
    let off_the_views = plan(&harness).view_area.min() + caditor_geometry::Vector2::splat(1.0);

    click_sheet(&mut harness, off_the_views);

    assert_eq!(harness.workspace.drawings.canvas().picked(), None);

    let corner = handle_on_screen(&harness, CropHandle::BottomRight);

    drag_handle(&mut harness, CropHandle::BottomRight, vec2(-10.0, -10.0));

    assert_eq!(crop(&harness), start);
    assert!(drawn(&harness).positions.contains_key(&TOP));

    undo(&mut harness);
    click_sheet(&mut harness, middle);

    assert_eq!(harness.workspace.drawings.canvas().picked(), Some(TOP));
    assert_eq!(handle_on_screen(&harness, CropHandle::BottomRight), corner);
}
