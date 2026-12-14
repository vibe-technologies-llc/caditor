use caditor_document::{
    Annotation, AnnotationId, DimensionSetKind, EdgeSpot, SetAxis, SheetPlan, StandardView,
};
use caditor_geometry::{Point2, Vector2};
use egui::{Event, Key, Modifiers};

use super::{
    Harness, Wheel,
    drawing_marks::{HOLE_CENTRE, drilled_plate_in_view, on_view},
    drawings::{click_sheet, drawn, on_screen, plan},
    run_from_palette,
};
use crate::{
    commands::Command,
    drawings_panel::SHEET_IN_VIEW_NOTE,
    sheet_tools::{SET_FIRST_POINT, SET_MORE_POINTS, SET_ORIGIN, SheetTool},
};

const RIM: Vector2 = Vector2::new(3.3, 0.0);

fn set_values(plan: &SheetPlan, id: AnnotationId) -> Vec<String> {
    plan.annotations
        .iter()
        .filter(|laid| laid.annotation == Annotation::DimensionSet(id))
        .map(|laid| {
            assert_eq!(laid.problem, None);
            laid.content()
        })
        .collect()
}

fn click_in_top(harness: &mut Harness, point: Point2) {
    let at = on_view(harness, StandardView::Top, point);

    click_sheet(harness, at);
}

fn point_in_top(harness: &mut Harness, point: Point2) {
    let on = on_screen(harness, on_view(harness, StandardView::Top, point));

    harness.events.push(Event::PointerMoved(on));
    harness.frame();
}

fn picked_points(harness: &Harness) -> usize {
    match harness.workspace.drawings.canvas().tool() {
        Some(SheetTool::Set { members, .. }) => members.len(),
        _ => 0,
    }
}

#[test]
fn a_baseline_set_is_built_from_an_origin_and_points_then_placed_with_enter_and_undone() {
    let (mut harness, _) = drilled_plate_in_view();

    run_from_palette(&mut harness, Command::DrawingBaseline.title().as_str());
    harness.frame();

    assert!(harness.shows(SET_ORIGIN));

    click_in_top(&mut harness, Point2::new(0.0, 1.0));

    assert!(harness.shows(SET_FIRST_POINT));

    click_in_top(&mut harness, HOLE_CENTRE + RIM);
    click_in_top(&mut harness, Point2::new(40.0, 1.0));

    assert!(harness.shows(SET_MORE_POINTS));
    assert_eq!(picked_points(&harness), 2);

    harness.key(Key::Escape, Modifiers::NONE);
    harness.frame();

    assert_eq!(picked_points(&harness), 1);

    click_in_top(&mut harness, Point2::new(40.0, 1.0));
    point_in_top(&mut harness, Point2::new(20.0, -15.0));
    harness.key(Key::Enter, Modifiers::NONE);
    harness.frame();
    harness.frame();

    let sets = drawn(&harness).dimension_sets;

    assert_eq!(sets.len(), 1);
    assert_eq!(sets[0].kind, DimensionSetKind::Baseline);
    assert_eq!(sets[0].axis, SetAxis::Horizontal);
    assert_eq!(sets[0].members.len(), 2);
    assert_eq!(sets[0].members[0].spot, EdgeSpot::Centre);
    assert_eq!(set_values(&plan(&harness), sets[0].id), ["20", "40"]);
    assert_eq!(
        harness.workspace.drawings.canvas().picked_annotation(),
        Some(Annotation::DimensionSet(sets[0].id))
    );

    harness.key(Key::Escape, Modifiers::NONE);
    harness.frame();

    assert!(harness.workspace.drawings.canvas().tool().is_none());

    harness.key(Key::Z, Modifiers::COMMAND);
    harness.frame();
    harness.frame();

    assert!(drawn(&harness).dimension_sets.is_empty());
}

#[test]
fn an_ordinate_set_is_placed_by_a_click_given_more_points_from_the_panel_and_deleted() {
    let (mut harness, _) = drilled_plate_in_view();

    run_from_palette(&mut harness, Command::DrawingOrdinate.title().as_str());
    harness.frame();
    click_in_top(&mut harness, Point2::new(0.0, 1.0));
    click_in_top(&mut harness, HOLE_CENTRE + RIM);
    click_in_top(&mut harness, Point2::new(20.0, -12.0));
    harness.frame();
    harness.frame();

    let sets = drawn(&harness).dimension_sets;

    assert_eq!(sets.len(), 1);
    assert_eq!(sets[0].kind, DimensionSetKind::Ordinate);
    assert_eq!(set_values(&plan(&harness), sets[0].id), ["0", "20"]);
    assert!(
        harness
            .workspace
            .drawings
            .canvas()
            .tool()
            .is_some_and(|tool| tool.same_kind(&SheetTool::set(DimensionSetKind::Ordinate)))
    );

    harness.key(Key::Escape, Modifiers::NONE);
    harness.frame();

    let over_the_panel = harness.position_of(SHEET_IN_VIEW_NOTE);

    harness.wheel_until_shown(over_the_panel, "Point 1: 20", Wheel::Down);
    harness.click_button("Add points to ordinate dimensions 1");
    harness.frame();

    assert!(matches!(
        harness.workspace.drawings.canvas().tool(),
        Some(SheetTool::Set {
            extending: Some(_),
            ..
        })
    ));

    click_in_top(&mut harness, Point2::new(40.0, 1.0));

    assert_eq!(picked_points(&harness), 1);

    harness.key(Key::Enter, Modifiers::NONE);
    harness.frame();
    harness.frame();

    let sets = drawn(&harness).dimension_sets;

    assert_eq!(sets.len(), 1);
    assert_eq!(sets[0].members.len(), 2);
    assert_eq!(set_values(&plan(&harness), sets[0].id), ["0", "20", "40"]);
    assert!(harness.workspace.drawings.canvas().tool().is_none());

    let zero = plan(&harness)
        .annotations
        .iter()
        .find(|laid| laid.annotation == Annotation::DimensionSet(sets[0].id))
        .and_then(|laid| laid.text().map(|text| text.at))
        .unwrap();

    click_sheet(&mut harness, zero);

    assert_eq!(
        harness.workspace.drawings.canvas().picked_annotation(),
        Some(Annotation::DimensionSet(sets[0].id))
    );

    harness.key(Key::Delete, Modifiers::NONE);
    harness.frame();
    harness.frame();

    assert!(drawn(&harness).dimension_sets.is_empty());

    harness.key(Key::Z, Modifiers::COMMAND);
    harness.frame();
    harness.frame();

    assert_eq!(drawn(&harness).dimension_sets.len(), 1);
}
