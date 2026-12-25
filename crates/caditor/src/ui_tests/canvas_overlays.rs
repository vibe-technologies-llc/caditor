use caditor_document::FeatureId;
use caditor_expression::{Expression, Unit};
use caditor_geometry::{Plane, Point2, Vector2, Vector3};
use caditor_sketch::{Constraint, Entity, Sketch};
use egui::{
    Event, Key, Modifiers, Rect,
    accesskit::{NodeId, Role},
};

use super::{CAMERA_SETTLE, Harness, edit_free_sketch, run_from_palette, with_type_hint};
use crate::{
    canvas,
    commands::Command,
    files::FileCommand,
    model::Action,
    preferences::{PreferenceChange, PreferencesCommand},
    view_cube,
};

#[test]
fn the_canvas_says_how_far_apart_the_grid_lines_are_and_names_it_for_screen_readers() {
    let mut harness = Harness::new();

    harness.context.enable_accesskit();
    harness.frame();
    harness.frame();

    let shown: Vec<&str> = harness
        .texts
        .iter()
        .map(|(text, _)| text.as_str())
        .filter(|text| text.starts_with("Grid "))
        .collect();
    let [label] = shown.as_slice() else {
        panic!("the grid spacing should show once: {shown:?}");
    };

    assert!(label.ends_with(" mm"), "{label}");
    assert!(
        harness
            .accessible
            .iter()
            .any(|(_, node)| { node.role() == Role::Label && node.value() == Some(label) })
    );
}

fn view_cube_node(harness: &Harness) -> Option<(NodeId, String)> {
    harness
        .accessible
        .iter()
        .find(|(_, node)| {
            node.role() == Role::Button
                && node
                    .label()
                    .is_some_and(|label| label.starts_with(view_cube::NAME))
        })
        .and_then(|(id, node)| Some((*id, node.label()?.to_owned())))
}

#[test]
fn the_view_cube_names_its_view_and_steps_to_a_neighbour_from_the_keyboard() {
    let mut harness = Harness::new();

    harness.context.enable_accesskit();
    harness.workspace.viewport.advance(CAMERA_SETTLE);
    harness.let_animations_finish();

    let (cube, name) = view_cube_node(&harness).expect("the view cube is named");

    assert_eq!(name, "View cube: View from top, front and right");
    assert!(harness.accessible_named(Role::Button, "Fit all"));
    assert!(harness.shows("Fit all"));

    harness.events.push(Event::AccessKitActionRequest(
        egui::accesskit::ActionRequest {
            action: egui::accesskit::Action::Focus,
            target_node: cube,
            target_tree: egui::accesskit::TreeId::ROOT,
            data: None,
        },
    ));
    harness.frame();
    harness.frame();
    harness.key(Key::ArrowRight, Modifiers::NONE);
    harness.frame();
    harness.workspace.viewport.advance(CAMERA_SETTLE);
    harness.let_animations_finish();

    let looking_from = harness.workspace.viewport.viewpoint().orientation * Vector3::Z;
    let expected = Vector3::new(1.0, 0.0, 1.0).normalize();

    assert!(looking_from.distance(expected) < 1e-6, "{looking_from}");

    let (_, name) = view_cube_node(&harness).expect("the view cube is named");

    assert_eq!(name, "View cube: View from top and right");
}

fn bracket_profile(harness: &mut Harness) -> FeatureId {
    let session = harness.model.session();

    harness.command(FileCommand::OpenSample(crate::samples::Sample::Bracket));

    if harness.shows("Continue Without Saving") {
        harness.click("Continue Without Saving");
    }

    harness.wait_until("the sample opens", |harness| {
        harness.model.session() != session
    });
    harness.settle();

    let profile = harness
        .document()
        .features()
        .find(|feature| feature.name == "Bracket profile")
        .map(|feature| feature.id())
        .expect("the bracket has its profile sketch");

    harness.edit(profile);
    harness.workspace.viewport.advance(CAMERA_SETTLE);
    harness.let_animations_finish();
    profile
}

#[test]
fn constraint_glyphs_keep_clear_of_dimension_labels_in_the_bracket_profile() {
    let mut harness = Harness::new();

    bracket_profile(&mut harness);

    let view = harness.workspace.viewport.rect().unwrap();
    let in_view = |rect: &Rect| view.contains_rect(*rect);

    let labels: Vec<Rect> = harness
        .texts
        .iter()
        .filter(|(text, rect)| text.contains(" = ") && in_view(rect))
        .map(|(_, rect)| rect.expand2(canvas::PADDING))
        .collect();
    let glyphs: Vec<Rect> = harness
        .texts
        .iter()
        .filter(|(text, rect)| (text == "H" || text == "V") && in_view(rect))
        .map(|(_, rect)| Rect::from_center_size(rect.center(), egui::Vec2::splat(15.0)))
        .collect();

    assert_eq!(labels.len(), 4);
    assert!(glyphs.len() >= 5);

    for glyph in &glyphs {
        for label in &labels {
            assert!(!glyph.intersects(*label), "{glyph:?} overlaps {label:?}");
        }
    }
}

#[test]
fn the_prompt_and_key_hints_wrap_clear_of_the_view_cube_in_a_small_view() {
    let mut harness = Harness::new();

    harness.perform(Action::Preferences(PreferencesCommand::Change(
        PreferenceChange::Scale(1.5),
    )));
    harness.frame();
    harness.draw_on_new_sketch();
    harness.use_tool(Key::R);
    harness.frame();

    let view = harness.workspace.viewport.rect().unwrap();
    let cube = view_cube::area(view);
    let prompt = "Click the rectangle's first corner";
    let keys = with_type_hint(
        "Rectangle from two corners   R: from its centre",
        "Esc: back to Select",
    );

    assert!(harness.shows(prompt));
    assert!(harness.shows_hint(&keys));

    let hinted: Vec<&str> = std::iter::once(prompt)
        .chain(canvas::hint_texts(&keys))
        .collect();
    let rows: Vec<f32> = harness
        .texts
        .iter()
        .filter(|(text, _)| hinted.contains(&text.as_str()))
        .map(|(text, rect)| {
            assert!(!rect.intersects(cube), "'{text}' runs under the view cube");
            assert!(
                view.contains_rect(*rect),
                "'{text}' leaves the view {view:?} at {rect:?}"
            );
            rect.top()
        })
        .collect();
    let first = rows.iter().copied().fold(f32::INFINITY, f32::min);

    assert!(rows.iter().any(|top| *top > first + 30.0), "{rows:?}");
}

#[test]
fn the_cursor_readout_keeps_clear_of_dimension_labels_and_inside_the_view_at_twice_the_size() {
    let mut harness = Harness::new();

    harness.perform(Action::Preferences(PreferencesCommand::Change(
        PreferenceChange::Scale(2.0),
    )));
    harness.frame();
    bracket_profile(&mut harness);
    harness.use_tool(Key::R);

    let view = harness.workspace.viewport.rect().unwrap();

    harness
        .events
        .push(Event::PointerMoved(view.lerp_inside(egui::vec2(0.45, 0.6))));
    harness.frame();
    harness.frame();

    let labels: Vec<Rect> = harness
        .texts
        .iter()
        .filter(|(text, rect)| text.contains(" = ") && view.intersects(*rect))
        .map(|(_, rect)| *rect)
        .collect();
    let readouts: Vec<Rect> = harness
        .texts
        .iter()
        .filter(|(text, _)| text.starts_with("x ") && text.contains("   y "))
        .map(|(_, rect)| *rect)
        .collect();

    assert!(!labels.is_empty());

    for readout in &readouts {
        assert!(view.contains_rect(*readout), "{readout:?} leaves {view:?}");

        for label in &labels {
            assert!(!readout.intersects(*label), "{readout:?} covers {label:?}");
        }
    }
}

#[test]
fn crowded_sketch_marks_show_a_canvas_button_that_reveals_them_and_toggles_back() {
    let mut harness = Harness::roomy();
    let mut sketch = Sketch::new(Plane::XY);
    let mut lines = Vec::new();

    for row in 0..10 {
        for column in 0..10 {
            let at = Point2::new(f64::from(column) * 20.0, f64::from(row) * 20.0);

            lines.push(sketch.add_line(at, at + Vector2::new(10.0, 0.0)));
        }
    }

    for [first, second] in lines.as_chunks::<2>().0 {
        sketch
            .add_constraint(Constraint::Parallel(*first, *second))
            .unwrap();
    }

    for line in &lines {
        let Some(&Entity::Line { start, end }) = sketch.entity(*line) else {
            panic!("expected a line");
        };

        sketch
            .add_constraint(Constraint::HorizontalDistance {
                from: start,
                to: end,
                value: Expression::Measure(10.0, Unit::Millimetre),
            })
            .unwrap();
    }

    edit_free_sketch(&mut harness, sketch);
    harness.workspace.viewport.advance(CAMERA_SETTLE);
    harness.let_animations_finish();

    let view = harness.workspace.viewport.rect().unwrap();
    let shown_dimensions = |harness: &Harness| {
        harness
            .texts
            .iter()
            .filter(|(text, rect)| text == "10 mm" && view.intersects(*rect))
            .count()
    };

    assert!(harness.workspace.viewport.auto_hide_marks());
    assert!(harness.shows("Crowded marks hidden"));
    assert_eq!(shown_dimensions(&harness), 0);

    harness.click("Crowded marks hidden");
    harness.frame();

    assert!(!harness.workspace.viewport.auto_hide_marks());
    assert!(!harness.shows("Crowded marks hidden"));
    assert!(shown_dimensions(&harness) > 0);

    run_from_palette(&mut harness, &Command::ToggleAutoHideMarks.title());
    harness.frame();

    assert!(harness.workspace.viewport.auto_hide_marks());
    assert!(harness.shows("Crowded marks hidden"));
    assert_eq!(shown_dimensions(&harness), 0);
}

fn framed_circle_with_a_radius() -> Sketch {
    let mut sketch = Sketch::new(Plane::XY);

    let circle = sketch.add_circle(Point2::ZERO, 8.0);

    for corner in [
        Point2::new(-40.0, -40.0),
        Point2::new(40.0, -40.0),
        Point2::new(40.0, 40.0),
        Point2::new(-40.0, 40.0),
    ] {
        sketch.add_point(corner);
    }

    sketch
        .add_constraint(Constraint::Radius {
            entity: circle,
            value: Expression::Measure(8.0, Unit::Millimetre),
        })
        .unwrap();
    sketch
}

#[test]
fn a_circle_s_radius_leader_turns_away_from_a_dimension_its_label_would_cover() {
    let mut alone = Harness::new();

    edit_free_sketch(&mut alone, framed_circle_with_a_radius());
    alone.workspace.viewport.advance(CAMERA_SETTLE);
    alone.let_animations_finish();
    alone.frame();

    let centre = alone.on_screen(Point2::ZERO);
    let usual = alone.position_of("R 8 mm");
    let per_point = 1.0 / f64::from(alone.on_screen(Point2::X).x - centre.x);

    let covered = Point2::new(
        f64::from(usual.x - centre.x) * per_point,
        f64::from(centre.y - usual.y) * per_point,
    );

    assert!(usual.x > centre.x && usual.y < centre.y, "{usual:?}");

    let mut crowded = Harness::new();
    let mut sketch = framed_circle_with_a_radius();

    let reach = Vector2::new(30.0 * per_point, 0.0);
    let under = Vector2::new(0.0, 28.0 * per_point);

    let from = sketch.add_point(covered - reach - under);
    let to = sketch.add_point(covered + reach - under);

    sketch
        .add_constraint(Constraint::HorizontalDistance {
            from,
            to,
            value: Expression::Measure(reach.x * 2.0, Unit::Millimetre),
        })
        .unwrap();
    edit_free_sketch(&mut crowded, sketch);
    crowded.workspace.viewport.advance(CAMERA_SETTLE);
    crowded.let_animations_finish();
    crowded.frame();

    let turned = crowded.position_of("R 8 mm");

    assert_eq!(crowded.on_screen(Point2::ZERO), centre);
    assert!(
        turned.distance(usual) > 40.0,
        "{turned:?} against {usual:?}"
    );
    assert!(
        (f64::from(turned.distance(centre)) - f64::from(usual.distance(centre))).abs() < 12.0,
        "{turned:?}"
    );
}
