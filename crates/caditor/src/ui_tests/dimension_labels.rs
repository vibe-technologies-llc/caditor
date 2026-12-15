use caditor_expression::{Expression, Unit};
use caditor_geometry::{Plane, Point2, Vector2};
use caditor_sketch::{Constraint, Sketch};
use egui::{Event, Key, Modifiers, Pos2, Rect, Shape, vec2};

use super::{
    CAMERA_SETTLE, Harness, Painted, constraint_of_kind, edit_base_sketch, edit_free_sketch,
    endpoints, hold_drag, release_drag, type_point,
};
use crate::{annotations, typed_point};

const WIDTH_LABEL: &str = "width = 40 mm";

#[test]
fn a_dragged_dimension_label_stays_where_it_was_dropped_in_one_undoable_step() {
    let mut harness = Harness::new();

    let base = edit_base_sketch(&mut harness);
    let distance = constraint_of_kind(harness.sketch(base), "Distance");
    let before = harness.sketch(base).clone();

    let from = harness.position_of(WIDTH_LABEL);
    let to = from + vec2(60.0, -50.0);

    hold_drag(&mut harness, from, to);
    release_drag(&mut harness, to);

    let sketch = harness.sketch(base);

    assert!(sketch.label_offset(distance).is_some());
    assert!(sketch.same_geometry(&before));
    assert!(harness.position_of(WIDTH_LABEL).distance(to) < 2.0);
    assert_eq!(
        harness.model.undo_label(),
        Some(annotations::MOVE_LABEL_TRANSACTION)
    );

    harness.key(Key::Z, Modifiers::COMMAND);
    harness.frame();
    harness.settle();

    assert_eq!(harness.sketch(base).label_offset(distance), None);
    assert!(harness.position_of(WIDTH_LABEL).distance(from) < 2.0);
}

#[test]
fn the_move_command_types_a_selected_dimensions_label_to_a_new_place() {
    let mut harness = Harness::new();

    let base = edit_base_sketch(&mut harness);
    let distance = constraint_of_kind(harness.sketch(base), "Distance");
    let from = harness.position_of(WIDTH_LABEL);

    harness.click(WIDTH_LABEL);
    harness.key(Key::M, Modifiers::NONE);
    harness.frame();
    harness.frame();
    type_point(&mut harness, "@0, 10");

    let offset = harness.sketch(base).label_offset(distance).unwrap();
    let moved = harness.position_of(WIDTH_LABEL);

    assert!(offset.length() > 0.0);
    assert!((moved.x - from.x).abs() < 2.0);
    assert!(moved.y < from.y - 5.0);
}

#[test]
fn a_click_in_the_view_closes_the_label_move_field() {
    let mut harness = Harness::new();

    let base = edit_base_sketch(&mut harness);
    let distance = constraint_of_kind(harness.sketch(base), "Distance");

    harness.click(WIDTH_LABEL);
    harness.key(Key::M, Modifiers::NONE);
    harness.frame();
    harness.frame();

    assert!(harness.shows(typed_point::MOVE_LABEL));

    let empty = harness.position_of(WIDTH_LABEL) + vec2(0.0, 150.0);

    harness.click_screen(empty);
    harness.frame();
    harness.frame();

    assert!(!harness.shows(typed_point::MOVE_LABEL));

    harness.key(Key::Enter, Modifiers::NONE);
    harness.settle();

    assert_eq!(harness.sketch(base).label_offset(distance), None);
}

const RADIUS_LABEL: &str = "R 52 / 2 = 26 mm";

fn circle_with_a_placed_radius() -> Sketch {
    let mut sketch = Sketch::new(Plane::XY);

    let circle = sketch.add_circle(Point2::ZERO, 26.0);

    for corner in [
        Point2::new(-90.0, -60.0),
        Point2::new(60.0, -60.0),
        Point2::new(60.0, 60.0),
        Point2::new(-90.0, 60.0),
    ] {
        sketch.add_point(corner);
    }

    let radius = sketch
        .add_constraint(Constraint::Radius {
            entity: circle,
            value: Expression::parse_stored("52/2").unwrap(),
        })
        .unwrap();

    sketch
        .set_label_offset(radius, Some(Vector2::new(-45.0, 20.0)))
        .unwrap();
    sketch
}

fn shown_sketch(sketch: Sketch) -> Harness {
    let mut harness = Harness::new();

    harness.painted = Some(Painted {
        shapes: Vec::new(),
        pixels_per_point: 1.0,
    });
    edit_free_sketch(&mut harness, sketch);
    harness.workspace.viewport.advance(CAMERA_SETTLE);
    harness.let_animations_finish();
    harness.frame();
    harness
}

fn label_rect(harness: &Harness, label: &str) -> Rect {
    harness
        .texts
        .iter()
        .find(|(shown, _)| shown == label)
        .map(|(_, rect)| *rect)
        .unwrap_or_else(|| panic!("'{label}' is not shown"))
}

fn on_sketch(harness: &Harness, at: Pos2) -> Point2 {
    let centre = harness.on_screen(Point2::ZERO);
    let per_point = 1.0 / f64::from(harness.on_screen(Point2::X).x - centre.x);

    Point2::new(
        f64::from(at.x - centre.x) * per_point,
        f64::from(centre.y - at.y) * per_point,
    )
}

fn flattened(shape: &Shape, shapes: &mut Vec<Shape>) {
    match shape {
        Shape::Vec(inner) => {
            for shape in inner {
                flattened(shape, shapes);
            }
        }

        shape => shapes.push(shape.clone()),
    }
}

fn reaches_into(shape: &Shape, inside: Rect) -> bool {
    match shape {
        Shape::Rect(rect) if rect.fill.a() == 0 && rect.rect.contains_rect(inside.expand(2.0)) => {
            false
        }

        shape => shape.visual_bounding_rect().intersects(inside),
    }
}

fn painted_under_and_over_label(harness: &Harness, label: &str) -> (Vec<Shape>, Vec<Shape>) {
    let mut shapes = Vec::new();

    for clipped in harness.painted.iter().flat_map(|painted| &painted.shapes) {
        flattened(&clipped.shape, &mut shapes);
    }

    let text = shapes
        .iter()
        .position(|shape| matches!(shape, Shape::Text(text) if text.galley.text() == label))
        .unwrap_or_else(|| panic!("'{label}' is painted"));
    let text_rect = label_rect(harness, label);

    let (backdrop, chip) = shapes
        .iter()
        .enumerate()
        .take(text)
        .rev()
        .find_map(|(index, shape)| match shape {
            Shape::Rect(rect) if rect.rect.contains_rect(text_rect) && rect.fill.a() > 0 => {
                Some((index, rect.rect))
            }

            _ => None,
        })
        .expect("the label is painted on a backdrop");
    let inside = chip.shrink(1.0);

    let (under, over): (Vec<_>, Vec<_>) = shapes
        .into_iter()
        .enumerate()
        .filter(|(index, shape)| {
            *index != backdrop && *index != text && reaches_into(shape, inside)
        })
        .partition(|(index, _)| *index < backdrop);

    (
        under.into_iter().map(|(_, shape)| shape).collect(),
        over.into_iter().map(|(_, shape)| shape).collect(),
    )
}

pub(super) fn crowded_round_the_radius_label() -> (Sketch, Point2) {
    let alone = shown_sketch(circle_with_a_placed_radius());

    let label = label_rect(&alone, RADIUS_LABEL);
    let middle = on_sketch(&alone, label.center());
    let right = on_sketch(&alone, label.center() + vec2(label.width() / 4.0, 0.0));

    let mut sketch = circle_with_a_placed_radius();

    let top = Point2::new(right.x, middle.y);
    let upright = sketch.add_line(top - Vector2::new(0.0, 30.0), top);
    let (from, to) = endpoints(&sketch, upright).unwrap();

    sketch
        .add_constraint(Constraint::Vertical(upright))
        .unwrap();
    sketch
        .add_constraint(Constraint::Distance {
            from,
            to,
            value: Expression::Measure(30.0, Unit::Millimetre),
        })
        .unwrap();
    sketch.add_line(middle - Vector2::new(12.0, 25.0), middle);
    (sketch, middle)
}

#[test]
fn nothing_is_painted_over_a_dimension_label_lying_across_lines_open_ends_and_another_dimension() {
    let (sketch, _) = crowded_round_the_radius_label();

    let harness = shown_sketch(sketch);

    let (under, over) = painted_under_and_over_label(&harness, RADIUS_LABEL);

    assert!(harness.shows("30 mm"));
    assert!(
        under
            .iter()
            .filter(|shape| matches!(shape, Shape::Circle(_)))
            .count()
            >= 2
    );
    assert!(under.iter().any(|shape| matches!(shape, Shape::Path(_))));
    assert!(over.is_empty(), "{over:#?}");
}

#[test]
fn a_label_steps_aside_while_a_drawing_tool_aims_at_what_lies_under_it() {
    let (sketch, middle) = crowded_round_the_radius_label();

    let mut harness = shown_sketch(sketch);

    harness.use_tool(Key::L);
    harness.point_at(middle);
    harness.frame();

    assert!(!harness.shows(RADIUS_LABEL));
    assert!(!harness.workspace.viewport.snap_highlight().is_empty());

    let away = harness.on_screen(Point2::new(40.0, -40.0));

    harness.events.push(Event::PointerMoved(away));
    harness.frame();
    harness.frame();

    assert!(harness.shows(RADIUS_LABEL));
}
