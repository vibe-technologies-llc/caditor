use caditor_document::FeatureId;
use caditor_expression::{Expression, Unit};
use caditor_geometry::{Plane, Point2, Vector2};
use caditor_sketch::{Constraint, EntityId, Sketch};
use egui::{Event, Id, Key, Modifiers, PointerButton};

use super::{
    CAMERA_SETTLE, Harness, constraint_of_kind, constraints_of_kind, edit_base_sketch,
    edit_free_sketch, entities_of_kind, entity_pickables, line_ends, near, only_constraint,
    run_from_palette, sketch_entity, type_point,
};
use crate::{
    annotations, dimensioning, editing::Tool, selection::Pickable,
    sketch_tools::MEASURED_IN_PLACE_ITEMS,
};

fn add_distance_to_a_line(harness: &mut Harness) -> (FeatureId, EntityId, Id) {
    let mut sketch = Sketch::new(Plane::XY);

    let line = sketch.add_line(Point2::new(0.0, 0.0), Point2::new(30.0, 40.0));
    let feature = harness.add_sketch(sketch);

    harness.edit(feature);
    harness.workspace.viewport.advance(CAMERA_SETTLE);
    harness.select([Pickable::SketchEntity {
        feature,
        entity: line,
    }]);

    harness.key(Key::D, Modifiers::SHIFT);
    harness.frame();
    harness.frame();

    let (constraint, _) = only_constraint(harness.sketch(feature));

    harness.frame();
    (feature, line, annotations::field_id(feature, constraint))
}

fn dimension_text(harness: &Harness, feature: FeatureId) -> String {
    let (_, constraint) = only_constraint(harness.sketch(feature));
    harness
        .document()
        .expression_text(constraint.dimension().unwrap())
}

#[test]
fn a_new_distance_opens_its_field_on_the_canvas_with_the_measured_value_selected() {
    let mut harness = Harness::new();

    let (feature, line, field) = add_distance_to_a_line(&mut harness);

    let (start, end) = line_ends(harness.sketch(feature), line);

    assert_eq!(
        only_constraint(harness.sketch(feature)).1,
        Constraint::Distance {
            from: start,
            to: end,
            value: Expression::Measure(50.0, Unit::Millimetre),
        }
    );
    assert_eq!(harness.focused(), Some(field));

    harness.events.push(Event::Text("width / 2".to_owned()));
    harness.frame();
    harness.key(Key::Enter, Modifiers::NONE);
    harness.frame();

    assert_eq!(dimension_text(&harness, feature), "width / 2");
    assert_eq!(harness.model.undo_label(), Some("Edit dimension in Plate"));

    harness.settle();

    assert!(harness.shows("width / 2 = 20 mm"));
    assert_ne!(harness.focused(), Some(field));

    let (start, end) = harness.shown(feature).line_endpoints(line).unwrap();

    assert!((start.distance(end) - 20.0).abs() < 1e-6);
    assert_eq!(harness.editing(), Some(feature));
}

#[test]
fn an_invalid_dimension_keeps_its_text_and_escape_reverts_it() {
    let mut harness = Harness::new();

    let (feature, line, field) = add_distance_to_a_line(&mut harness);

    harness.events.push(Event::Text("5 deg".to_owned()));
    harness.frame();
    harness.key(Key::Enter, Modifiers::NONE);
    harness.frame();
    harness.frame();

    assert!(harness.shows("It gives an angle, but a length is needed"));
    assert!(harness.shows("5 deg"));
    assert_eq!(harness.focused(), Some(field));
    assert_eq!(dimension_text(&harness, feature), "50 mm");

    harness.key(Key::Escape, Modifiers::NONE);
    harness.frame();
    harness.frame();

    assert!(!harness.shows("It gives an angle, but a length is needed"));
    assert!(!harness.shows("5 deg"));
    assert!(harness.shows("50 mm"));
    assert_eq!(dimension_text(&harness, feature), "50 mm");
    assert_eq!(harness.editing(), Some(feature));
    assert!(
        harness
            .workspace
            .viewport
            .selection()
            .contains(Pickable::SketchEntity {
                feature,
                entity: line
            })
    );
}

#[test]
fn double_clicking_a_dimension_label_selects_it_and_opens_its_field() {
    let mut harness = Harness::new();

    let base = edit_base_sketch(&mut harness);
    let distance = constraint_of_kind(harness.sketch(base), "Distance");

    assert!(harness.shows("width = 40 mm"));

    harness.double_click("width = 40 mm");

    let pickable = Pickable::SketchConstraint {
        feature: base,
        constraint: distance,
    };

    assert_eq!(
        harness
            .workspace
            .viewport
            .selection()
            .iter()
            .collect::<Vec<_>>(),
        vec![pickable]
    );

    harness.frame();

    assert_eq!(
        harness.focused(),
        Some(annotations::field_id(base, distance))
    );

    harness.events.push(Event::Text("width / 4".to_owned()));
    harness.frame();
    harness.key(Key::Enter, Modifiers::NONE);
    harness.frame();
    harness.settle();

    assert!(harness.shows("width / 4 = 10 mm"));
}

#[test]
fn a_distance_too_short_for_its_arrows_shows_its_value_beyond_them_and_a_double_click_there_opens_its_field()
 {
    let mut harness = Harness::new();
    let mut sketch = Sketch::new(Plane::XY);

    let short = sketch.add_line(Point2::ZERO, Point2::new(1.0, 0.0));
    let [start, end] = sketch.entity(short).unwrap().points()[..] else {
        panic!("line has two endpoints");
    };

    let distance = sketch
        .add_constraint(Constraint::Distance {
            from: start,
            to: end,
            value: Expression::Measure(1.0, Unit::Millimetre),
        })
        .unwrap();

    sketch.add_line(Point2::new(0.0, 5.0), Point2::new(120.0, 5.0));

    let feature = edit_free_sketch(&mut harness, sketch);

    harness.frame();
    harness.frame();

    let near = harness.on_screen(Point2::ZERO);
    let far = harness.on_screen(Point2::new(1.0, 0.0));

    assert!(far.x - near.x > 5.0 && far.x - near.x < 20.0);
    assert!(harness.shows("1 mm"));

    let viewport = harness.workspace.viewport.rect().unwrap();
    let rect = harness
        .texts
        .iter()
        .find(|(text, rect)| text == "1 mm" && viewport.contains(rect.center()))
        .map(|(_, rect)| *rect)
        .unwrap();
    let label = rect.center();

    assert!(rect.min.x > far.x + 9.0);
    assert_eq!(harness.sketch(feature).label_offset(distance), None);

    harness.click_screen(label);
    harness.press(label);
    harness.frame();

    assert_eq!(
        harness
            .workspace
            .viewport
            .selection()
            .iter()
            .collect::<Vec<_>>(),
        vec![Pickable::SketchConstraint {
            feature,
            constraint: distance,
        }]
    );
    assert_eq!(
        harness.focused(),
        Some(annotations::field_id(feature, distance))
    );

    harness.frame();

    let field = harness
        .context
        .memory(|memory| memory.area_rect(annotations::field_id(feature, distance).with("area")))
        .unwrap();

    assert!((field.center().x - label.x).abs() < 2.0);
}

#[test]
fn a_horizontal_distance_between_two_points_is_a_dimension_edited_on_the_canvas() {
    let mut harness = Harness::new();
    let mut sketch = Sketch::new(Plane::XY);

    let left = sketch.add_point(Point2::new(0.0, 0.0));
    let right = sketch.add_point(Point2::new(30.0, 12.0));
    let feature = harness.add_sketch(sketch);

    harness.edit(feature);
    harness.workspace.viewport.advance(CAMERA_SETTLE);
    harness.select(entity_pickables(feature, &[left, right]));

    harness.key(Key::X, Modifiers::SHIFT);
    harness.frame();
    harness.frame();

    let (constraint, added) = only_constraint(harness.sketch(feature));

    assert_eq!(
        added,
        Constraint::HorizontalDistance {
            from: left,
            to: right,
            value: Expression::Measure(30.0, Unit::Millimetre),
        }
    );
    assert_eq!(harness.model.undo_label(), Some("Add Horizontal distance"));

    harness.frame();

    assert_eq!(
        harness.focused(),
        Some(annotations::field_id(feature, constraint))
    );

    harness.events.push(Event::Text("width / 2".to_owned()));
    harness.frame();
    harness.key(Key::Enter, Modifiers::NONE);
    harness.frame();
    harness.settle();

    assert!(harness.shows("width / 2 = 20 mm"));

    let shown = harness.shown(feature);
    let (from, to) = (shown.point(left).unwrap(), shown.point(right).unwrap());

    assert!(((to.x - from.x) - 20.0).abs() < 1e-6, "{from} {to}");
    assert!(((to.y - from.y) - 12.0).abs() < 1e-6, "{from} {to}");
    assert!(harness.shows("Horizontal distance between Point 0 and Point 1"));
}

#[test]
fn the_smart_dimension_takes_a_line_clicked_after_it_and_enter_dimensions_its_length() {
    let mut harness = Harness::new();
    let mut sketch = Sketch::new(Plane::XY);

    let line = sketch.add_line(Point2::new(0.0, 0.0), Point2::new(30.0, 40.0));
    let feature = edit_free_sketch(&mut harness, sketch);

    let (start, end) = line_ends(harness.sketch(feature), line);
    let label = harness.sketch(feature).entity_label(line);

    harness.use_tool(Key::D);

    assert_eq!(harness.tool(), Some(Tool::Dimension));
    assert!(harness.workspace.viewport.selection().is_empty());
    assert!(harness.shows(&dimensioning::Unfit::PickFirst.to_string()));

    harness.hover_pickable(
        Plane::XY,
        Point2::new(15.0, 20.0),
        sketch_entity(feature, line),
    );
    harness.frame();

    assert!(harness.shows(&format!(
        "Click to pick {label}, then press Enter for the length of {label} or click a second item"
    )));

    harness.click_pickable(
        Plane::XY,
        Point2::new(15.0, 20.0),
        sketch_entity(feature, line),
    );
    harness.frame();

    assert!(
        harness
            .workspace
            .viewport
            .selection()
            .contains(sketch_entity(feature, line))
    );
    assert!(harness.shows(&format!(
        "Click a second item to dimension against it, or press Enter for the length of {label}"
    )));
    assert_eq!(harness.sketch(feature).constraints().count(), 0);

    harness.key(Key::Enter, Modifiers::NONE);
    harness.frame();
    harness.frame();

    let (constraint, added) = only_constraint(harness.sketch(feature));

    assert_eq!(
        added,
        Constraint::Distance {
            from: start,
            to: end,
            value: Expression::Measure(50.0, Unit::Millimetre),
        }
    );
    assert_eq!(harness.model.undo_label(), Some("Add Distance"));
    assert!(harness.workspace.viewport.selection().is_empty());
    assert_eq!(harness.tool(), Some(Tool::Dimension));

    harness.frame();

    let field = annotations::field_id(feature, constraint);

    assert_eq!(harness.focused(), Some(field));

    harness.type_into_field(field, "25");
    harness.settle();

    let (from, to) = harness.shown(feature).line_endpoints(line).unwrap();

    assert!((from.distance(to) - 25.0).abs() < 1e-6);
}

#[test]
fn the_smart_dimension_starts_from_what_is_selected() {
    let mut harness = Harness::new();
    let mut sketch = Sketch::new(Plane::XY);

    let level = sketch.add_line(Point2::new(0.0, 0.0), Point2::new(40.0, 0.0));
    let slanted = sketch.add_line(Point2::new(0.0, 5.0), Point2::new(20.0, 25.0));
    let feature = edit_free_sketch(&mut harness, sketch);

    let label = harness.sketch(feature).entity_label(level);

    harness.select([sketch_entity(feature, level)]);

    harness.use_tool(Key::D);
    harness.frame();

    let kept = harness
        .workspace
        .viewport
        .selection()
        .contains(sketch_entity(feature, level));
    let waiting = harness.shows(&format!(
        "Click a second item to dimension against it, or press Enter for the length of {label}"
    ));
    let before = harness.sketch(feature).constraints().count();

    harness.use_tool(Key::Escape);
    harness.use_tool(Key::Escape);

    let left = harness.tool();

    harness.select([
        sketch_entity(feature, level),
        sketch_entity(feature, slanted),
    ]);
    harness.use_tool(Key::D);
    harness.frame();
    harness.frame();

    assert_eq!(left, Some(Tool::Select));
    assert!(kept);
    assert!(waiting);
    assert_eq!(before, 0);
    assert_eq!(harness.sketch(feature).constraints().count(), 1);
    assert_eq!(harness.model.undo_label(), Some("Add Angle"));
    assert!(harness.workspace.viewport.selection().is_empty());
    assert_eq!(harness.tool(), Some(Tool::Dimension));
}

#[test]
fn the_smart_dimension_adds_a_size_the_constraints_already_hold_as_a_reference() {
    let mut harness = Harness::new();
    let mut sketch = Sketch::new(Plane::XY);
    let corners = [
        Point2::new(5.0, 5.0),
        Point2::new(45.0, 5.0),
        Point2::new(45.0, 25.0),
        Point2::new(5.0, 25.0),
    ];

    let sides = [0, 1, 2, 3].map(|index| sketch.add_line(corners[index], corners[(index + 1) % 4]));
    let [bottom, right, top, left] = sides;

    for (index, side) in sides.iter().enumerate() {
        let (_, end) = line_ends(&sketch, *side);
        let (next, _) = line_ends(&sketch, sides[(index + 1) % 4]);

        sketch
            .add_constraint(Constraint::Coincident(end, next))
            .unwrap();
    }

    let (start, end) = line_ends(&sketch, bottom);

    for constraint in [
        Constraint::Horizontal(bottom),
        Constraint::Vertical(right),
        Constraint::Horizontal(top),
        Constraint::Vertical(left),
        Constraint::Distance {
            from: start,
            to: end,
            value: Expression::Measure(40.0, Unit::Millimetre),
        },
    ] {
        sketch.add_constraint(constraint).unwrap();
    }

    let feature = edit_free_sketch(&mut harness, sketch);

    harness.settle();

    let before = harness.sketch(feature).constraints().count();
    let (top_start, top_end) = line_ends(harness.sketch(feature), top);

    harness.use_tool(Key::D);
    harness.click_pickable(
        Plane::XY,
        Point2::new(25.0, 25.0),
        sketch_entity(feature, top),
    );
    harness.frame();
    harness.key(Key::Enter, Modifiers::NONE);
    harness.frame();
    harness.frame();

    assert!(
        harness
            .model
            .notice()
            .is_some_and(|notice| notice.text.contains("already determined"))
    );

    let sketch = harness.sketch(feature);

    assert_eq!(sketch.constraints().count(), before + 1);

    let (added, constraint) = sketch
        .constraints()
        .last()
        .map(|(id, constraint)| (id, constraint.clone()))
        .unwrap();

    assert_eq!(
        constraint,
        Constraint::Distance {
            from: top_start,
            to: top_end,
            value: Expression::Measure(40.0, Unit::Millimetre),
        }
    );
    assert!(!sketch.is_active(added));
    assert_eq!(harness.model.undo_label(), Some("Add reference Distance"));
    assert_ne!(
        harness.focused(),
        Some(annotations::field_id(feature, added))
    );

    harness.settle();

    assert!(
        harness
            .model
            .settled_solution(feature)
            .is_some_and(
                |solution| solution.redundancies().is_empty() && solution.degrees_of_freedom() == 3
            )
    );
}

#[test]
fn the_smart_dimension_dimensions_two_lines_by_their_angle_and_a_circle_by_a_click_on_nothing() {
    let mut harness = Harness::new();
    let mut sketch = Sketch::new(Plane::XY);

    let level = sketch.add_line(Point2::new(0.0, 0.0), Point2::new(40.0, 0.0));
    let slanted = sketch.add_line(Point2::new(0.0, 5.0), Point2::new(20.0, 25.0));
    let circle = sketch.add_circle(Point2::new(50.0, 25.0), 6.0);
    let spline = sketch.add_spline(&[Point2::new(0.0, 30.0), Point2::new(10.0, 35.0)]);
    let feature = edit_free_sketch(&mut harness, sketch);

    harness.use_tool(Key::D);

    harness.click_pickable(
        Plane::XY,
        Point2::new(20.0, 0.0),
        sketch_entity(feature, level),
    );
    harness.frame();

    let level_label = harness.sketch(feature).entity_label(level);
    let slanted_label = harness.sketch(feature).entity_label(slanted);

    harness.hover_pickable(
        Plane::XY,
        Point2::new(10.0, 15.0),
        sketch_entity(feature, slanted),
    );
    harness.frame();

    assert!(harness.shows(&format!(
        "Click to dimension the angle between {level_label} and {slanted_label}"
    )));

    harness.click_pickable(
        Plane::XY,
        Point2::new(10.0, 15.0),
        sketch_entity(feature, slanted),
    );
    harness.frame();
    harness.frame();

    let angles = constraints_of_kind(harness.sketch(feature), "Angle");
    let [Constraint::Angle { value, .. }] = &angles[..] else {
        panic!("one angle is added: {angles:?}");
    };

    assert_eq!(*value, Expression::Measure(45.0, Unit::Degree));

    harness.frame();
    harness.key(Key::Escape, Modifiers::NONE);
    harness.frame();

    assert_eq!(harness.tool(), Some(Tool::Dimension));

    harness.click_pickable(
        Plane::XY,
        Point2::new(10.0, 32.5),
        sketch_entity(feature, spline),
    );
    harness.frame();

    assert_eq!(harness.workspace.viewport.selection().iter().count(), 1);

    harness.key(Key::Escape, Modifiers::NONE);
    harness.frame();

    assert!(harness.workspace.viewport.selection().is_empty());
    assert_eq!(harness.tool(), Some(Tool::Dimension));

    harness.click_pickable(
        Plane::XY,
        Point2::new(56.0, 25.0),
        sketch_entity(feature, circle),
    );
    harness.frame();
    harness.click_at(Point2::new(30.0, 15.0));
    harness.frame();
    harness.frame();

    let diameters = constraints_of_kind(harness.sketch(feature), "Diameter");

    assert!(
        matches!(
            &diameters[..],
            [Constraint::Diameter { entity, value }]
                if *entity == circle && *value == Expression::Measure(12.0, Unit::Millimetre)
        ),
        "{diameters:?}"
    );
}

#[test]
fn the_smart_dimension_places_two_points_horizontally_and_an_arc_by_its_length() {
    let mut harness = Harness::new();
    let mut sketch = Sketch::new(Plane::XY);

    let first = sketch.add_point(Point2::new(0.0, 0.0));
    let second = sketch.add_point(Point2::new(30.0, 20.0));
    let arc = sketch.add_arc(
        Point2::new(60.0, 0.0),
        Point2::new(70.0, 0.0),
        Point2::new(60.0, 10.0),
    );
    let feature = edit_free_sketch(&mut harness, sketch);

    harness.use_tool(Key::D);

    harness.click_pickable(Plane::XY, Point2::ZERO, sketch_entity(feature, first));
    harness.frame();
    harness.click_pickable(
        Plane::XY,
        Point2::new(30.0, 20.0),
        sketch_entity(feature, second),
    );
    harness.frame();

    let waiting = harness.sketch(feature).constraints().count();

    harness.point_at(Point2::new(15.0, 35.0));

    let horizontal_prompt = harness.shows_containing("here the horizontal distance between");

    harness.click_at(Point2::new(15.0, 35.0));
    harness.frame();
    harness.frame();

    let horizontal = constraints_of_kind(harness.sketch(feature), "Horizontal distance");

    harness.key(Key::Escape, Modifiers::NONE);
    harness.frame();
    harness.click_pickable(
        Plane::XY,
        Point2::new(67.07, 7.07),
        sketch_entity(feature, arc),
    );
    harness.frame();
    harness.click_at(Point2::new(72.0, 12.0));
    harness.frame();
    harness.frame();

    let lengths = constraints_of_kind(harness.sketch(feature), "Arc length");

    assert_eq!(waiting, 0);
    assert!(horizontal_prompt);

    let [Constraint::HorizontalDistance { value, .. }] = &horizontal[..] else {
        panic!("one horizontal distance is added: {horizontal:?}");
    };

    assert_eq!(*value, Expression::Measure(30.0, Unit::Millimetre));
    assert_eq!(lengths.len(), 1, "{lengths:?}");
}

#[test]
fn the_smart_dimension_gives_a_wide_arc_its_diameter_or_radius_by_how_far_in_the_click_is() {
    let mut harness = Harness::new();
    let mut sketch = Sketch::new(Plane::XY);
    let wide = |centre: Point2| {
        let at = |degrees: f64| {
            let angle = degrees.to_radians();
            centre + Vector2::new(angle.cos(), angle.sin()) * 10.0
        };
        (centre, at(0.0), at(300.0))
    };
    let (centre, start, end) = wide(Point2::ZERO);

    let diametered = sketch.add_arc(centre, start, end);
    let (centre, start, end) = wide(Point2::new(60.0, 0.0));

    let radiused = sketch.add_arc(centre, start, end);
    let feature = edit_free_sketch(&mut harness, sketch);

    harness.use_tool(Key::D);

    let inside = |centre: Point2, depth: f64| {
        let angle = 150f64.to_radians();
        centre + Vector2::new(angle.cos(), angle.sin()) * 10.0 * depth
    };
    let label = |harness: &Harness, arc: EntityId| harness.sketch(feature).entity_label(arc);

    harness.click_pickable(
        Plane::XY,
        inside(Point2::ZERO, 1.0),
        sketch_entity(feature, diametered),
    );
    harness.frame();

    let name = label(&harness, diametered);

    harness.point_at(inside(Point2::ZERO, 0.9));

    assert!(harness.shows_containing(&format!("here the radius of {name}")));

    harness.point_at(inside(Point2::ZERO, 0.6));

    assert!(harness.shows_containing(&format!("here the diameter of {name}")));

    harness.point_at(inside(Point2::ZERO, 0.2));

    assert!(harness.shows_containing(&format!("here the sweep of {name}")));

    harness.click_at(inside(Point2::ZERO, 0.6));
    harness.frame();
    harness.frame();

    let diameters = constraints_of_kind(harness.sketch(feature), "Diameter");

    assert!(
        matches!(
            &diameters[..],
            [Constraint::Diameter { entity, value }]
                if *entity == diametered && *value == Expression::Measure(20.0, Unit::Millimetre)
        ),
        "{diameters:?}"
    );

    harness.key(Key::Escape, Modifiers::NONE);
    harness.frame();

    let centre = Point2::new(60.0, 0.0);

    harness.click_pickable(
        Plane::XY,
        inside(centre, 1.0),
        sketch_entity(feature, radiused),
    );
    harness.frame();
    harness.click_at(inside(centre, 0.9));
    harness.frame();
    harness.frame();

    let radii = constraints_of_kind(harness.sketch(feature), "Radius");

    assert!(
        matches!(
            &radii[..],
            [Constraint::Radius { entity, value }]
                if *entity == radiused && *value == Expression::Measure(10.0, Unit::Millimetre)
        ),
        "{radii:?}"
    );
}

#[test]
fn the_smart_dimension_works_from_the_keyboard_and_escape_lets_go_before_leaving() {
    let mut harness = Harness::new();
    let mut sketch = Sketch::new(Plane::XY);

    let first = sketch.add_point(Point2::new(0.0, 0.0));
    let second = sketch.add_point(Point2::new(30.0, 40.0));
    let feature = edit_free_sketch(&mut harness, sketch);

    harness.use_tool(Key::D);

    let highlight = |harness: &mut Harness, entity: EntityId| {
        let wanted = sketch_entity(feature, entity);

        for _ in 0..20 {
            if harness.workspace.viewport.keyboard_highlight() == Some(wanted) {
                break;
            }

            harness.key(Key::N, Modifiers::NONE);
            harness.frame();
        }

        assert_eq!(
            harness.workspace.viewport.keyboard_highlight(),
            Some(wanted)
        );

        harness.key(Key::Space, Modifiers::NONE);
        harness.frame();
        harness.frame();
    };

    highlight(&mut harness, first);

    let first_label = harness.sketch(feature).entity_label(first);

    assert!(harness.shows(&format!(
        "Click a second point, a line or a circle for its distance from {first_label}"
    )));

    harness.key(Key::Escape, Modifiers::NONE);
    harness.frame();
    harness.key(Key::Escape, Modifiers::NONE);
    harness.frame();

    assert!(harness.workspace.viewport.selection().is_empty());
    assert_eq!(harness.tool(), Some(Tool::Dimension));

    highlight(&mut harness, first);
    highlight(&mut harness, second);

    let placing = harness.shows_containing("Click above or below for the horizontal distance");
    let waiting = harness.sketch(feature).constraints().count();

    harness.key(Key::Enter, Modifiers::NONE);
    harness.frame();
    harness.frame();

    assert!(placing);
    assert_eq!(waiting, 0);

    let (_, added) = only_constraint(harness.sketch(feature));

    assert_eq!(
        added,
        Constraint::Distance {
            from: first,
            to: second,
            value: Expression::Measure(50.0, Unit::Millimetre),
        }
    );

    harness.key(Key::Escape, Modifiers::NONE);
    harness.frame();
    run_from_palette(&mut harness, "smart dimension");
    harness.frame();

    assert_eq!(harness.tool(), Some(Tool::Dimension));

    for _ in 0..2 {
        harness.key(Key::Escape, Modifiers::NONE);
        harness.frame();
    }

    harness.frame();

    assert_eq!(harness.workspace.viewport.keyboard_highlight(), None);
    assert_eq!(harness.tool(), Some(Tool::Select));
}

#[test]
fn a_diameter_is_labelled_with_its_sign_and_sets_the_circle() {
    let mut harness = Harness::new();
    let mut sketch = Sketch::new(Plane::XY);

    let circle = sketch.add_circle(Point2::new(10.0, 10.0), 5.0);
    let feature = harness.add_sketch(sketch);

    harness.edit(feature);
    harness.workspace.viewport.advance(CAMERA_SETTLE);
    harness.select(entity_pickables(feature, &[circle]));

    harness.click_button("Diameter");
    harness.frame();

    let (constraint, _) = only_constraint(harness.sketch(feature));

    harness.frame();
    harness.type_into_field(annotations::field_id(feature, constraint), "14");
    harness.settle();

    assert!(harness.shows("Ø 14"));
    assert!(harness.shows("Diameter of Circle 1"));

    let (_, radius) = harness.shown(feature).circle(circle).unwrap();

    assert!((radius - 7.0).abs() < 1e-9, "{radius}");
}

#[test]
fn the_smart_dimension_placed_across_a_construction_axis_holds_the_diameter_as_a_lathe_drawing_shows_it()
 {
    let mut harness = Harness::new();
    let mut sketch = Sketch::new(Plane::XY);

    let axis = sketch.add_line(Point2::new(0.0, -20.0), Point2::new(0.0, 20.0));

    sketch.set_construction(axis, true).unwrap();

    let (start, end) = line_ends(&sketch, axis);

    for (point, at) in [
        (start, Point2::new(0.0, -20.0)),
        (end, Point2::new(0.0, 20.0)),
    ] {
        sketch
            .add_constraint(Constraint::Fix { point, at })
            .unwrap();
    }

    let rim = sketch.add_point(Point2::new(10.0, 5.0));
    let feature = edit_free_sketch(&mut harness, sketch);

    harness.use_tool(Key::D);

    harness.click_pickable(
        Plane::XY,
        Point2::new(10.0, 5.0),
        sketch_entity(feature, rim),
    );
    harness.frame();
    harness.click_pickable(
        Plane::XY,
        Point2::new(0.0, 15.0),
        sketch_entity(feature, axis),
    );
    harness.frame();

    let waiting = harness.sketch(feature).constraints().count();

    harness.point_at(Point2::new(-8.0, 10.0));

    let prompted = harness.shows_containing("here the diameter of");

    harness.click_at(Point2::new(-8.0, 10.0));
    harness.frame();
    harness.frame();

    let added = constraints_of_kind(harness.sketch(feature), "Diameter across");
    let (constraint, _) = harness
        .sketch(feature)
        .constraints()
        .last()
        .map(|(id, constraint)| (id, constraint.clone()))
        .unwrap();

    harness.type_into_field(annotations::field_id(feature, constraint), "30");
    harness.settle();

    assert_eq!(waiting, 2);
    assert!(prompted);
    assert!(
        matches!(added[..], [Constraint::AxisDiameter { point, axis: across, .. }] if point == rim && across == axis),
        "{added:?}"
    );
    assert!(harness.shows("Ø 30"));

    let moved = harness.shown(feature).point(rim).unwrap();

    assert!((moved.x - 15.0).abs() < 1e-9, "{moved}");
}

#[test]
fn typed_values_are_kept_as_dimensions_unless_turned_off() {
    let mut harness = Harness::new();

    let feature = harness.draw_on_new_sketch();

    harness.use_tool(Key::L);
    type_point(&mut harness, "10, 0");
    type_point(&mut harness, "@30 < 45");
    type_point(&mut harness, "@-5, 8");
    harness.key(Key::Escape, Modifiers::NONE);
    harness.frame();

    let kept: Vec<String> = harness
        .sketch(feature)
        .constraints()
        .filter(|(_, constraint)| constraint.dimension().is_some())
        .map(|(id, _)| harness.sketch(feature).describe_constraint(id))
        .collect();

    run_from_palette(&mut harness, "Keep typed values as dimensions");
    harness.frame();

    let before = harness.sketch(feature).constraints().len();

    type_point(&mut harness, "50, 50");
    type_point(&mut harness, "@10, 0");
    harness.key(Key::Escape, Modifiers::NONE);
    harness.frame();

    let dimensions = harness
        .sketch(feature)
        .constraints()
        .filter(|(_, constraint)| constraint.dimension().is_some())
        .count();

    assert_eq!(
        kept,
        [
            "Horizontal distance between Origin and Point 0",
            "Distance between Point 0 and Point 1",
            "Angle between Horizontal axis and Line 2",
            "Horizontal distance between Point 6 and Point 8",
            "Vertical distance between Point 6 and Point 8",
        ]
    );
    assert!(harness.sketch(feature).constraints().len() >= before);
    assert_eq!(dimensions, 5);

    let lines = entities_of_kind(harness.sketch(feature), "Line");
    let ends: Vec<Point2> = lines
        .iter()
        .take(2)
        .map(|line| harness.sketch(feature).line_endpoints(*line).unwrap().1)
        .collect();
    let corner = Point2::new(10.0, 0.0) + Vector2::from_angle(45f64.to_radians()) * 30.0;

    assert!(near(ends[0], corner), "{}", ends[0]);
    assert!(
        near(ends[1], corner + Vector2::new(-5.0, 8.0)),
        "{}",
        ends[1]
    );
}

#[test]
fn smart_dimension_previews_and_keeps_the_clicked_label_place_and_circle_radius_inside() {
    let mut harness = Harness::new();
    let mut sketch = Sketch::new(Plane::XY);

    let circle = sketch.add_circle(Point2::new(0.0, 0.0), 15.0);
    let feature = edit_free_sketch(&mut harness, sketch);

    harness.use_tool(Key::D);
    harness.click_pickable(
        Plane::XY,
        Point2::new(15.0, 0.0),
        sketch_entity(feature, circle),
    );
    harness.frame();
    harness.point_at(Point2::new(5.0, 4.0));
    harness.frame();

    assert!(harness.shows("R 15 mm"));

    harness.click_at(Point2::new(5.0, 4.0));
    harness.frame();
    harness.key(Key::Escape, Modifiers::NONE);
    harness.settle();

    let sketch = harness.sketch(feature);
    let placed: Vec<_> = sketch
        .constraints()
        .filter(|(_, constraint)| matches!(constraint, Constraint::Radius { .. }))
        .collect();

    assert_eq!(placed.len(), 1);
    assert!(sketch.label_offset(placed[0].0).is_some());
}

#[test]
fn right_clicking_a_dimension_label_toggles_reference_and_the_stacked_pill_lists_hidden_constraints()
 {
    let mut harness = Harness::new();
    let mut sketch = Sketch::new(Plane::XY);

    let line = sketch.add_line(Point2::new(0.0, 0.0), Point2::new(30.0, 0.0));
    let [start, end] = sketch.entity(line).unwrap().points()[..] else {
        panic!("line has two endpoints");
    };

    let distance = sketch
        .add_constraint(Constraint::Distance {
            from: start,
            to: end,
            value: Expression::Number(30.0),
        })
        .unwrap();
    let other_a = sketch.add_line(Point2::new(0.0, 20.0), Point2::new(30.0, 20.0));
    let other_b = sketch.add_line(Point2::new(0.0, 30.0), Point2::new(30.0, 30.0));
    let other_c = sketch.add_line(Point2::new(0.0, 40.0), Point2::new(30.0, 40.0));

    sketch.add_constraint(Constraint::Horizontal(line)).unwrap();
    sketch
        .add_constraint(Constraint::Parallel(line, other_a))
        .unwrap();
    sketch
        .add_constraint(Constraint::Parallel(line, other_b))
        .unwrap();
    sketch
        .add_constraint(Constraint::Parallel(line, other_c))
        .unwrap();
    sketch
        .add_constraint(Constraint::Equal(line, other_a))
        .unwrap();

    let feature = edit_free_sketch(&mut harness, sketch);

    harness.frame();
    harness.frame();

    let viewport = harness.workspace.viewport.rect().unwrap();
    let label = harness
        .texts
        .iter()
        .find(|(text, rect)| text == "30" && viewport.contains(rect.center()))
        .map(|(_, rect)| rect.center())
        .expect("dimension label is shown in the viewport");

    harness.events.push(Event::PointerMoved(label));
    harness.frame();

    for pressed in [true, false] {
        harness.events.push(Event::PointerButton {
            pos: label,
            button: PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        harness.frame();
    }

    harness.frame();
    harness.frame();

    assert!(harness.shows("Make reference"));

    harness.click("Make reference");
    harness.settle();

    assert!(!harness.sketch(feature).is_active(distance));

    let more = harness
        .texts
        .iter()
        .find(|(text, rect)| text == "+2" && viewport.contains(rect.center()))
        .map(|(_, rect)| rect.center())
        .expect("stacked +2 pill is shown in the viewport");

    harness.events.push(Event::PointerMoved(more));
    harness.frame();
    harness.click_screen(more);
    harness.frame();
    harness.frame();

    assert!(harness.shows("More constraints"));

    let hidden_label = harness
        .texts
        .iter()
        .find(|(text, rect)| {
            viewport.contains(rect.center())
                && (text.starts_with("Parallel ") || text.starts_with("Equal "))
        })
        .map(|(_, rect)| rect.center())
        .expect("hidden constraint is listed in the popover");

    harness.click_screen(hidden_label);
    harness.frame();

    assert_eq!(harness.workspace.viewport.selection().iter().count(), 1);
}

struct Crowded {
    sketch: Sketch,
    right: EntityId,
    top: EntityId,
}

fn crowded_rectangle() -> Crowded {
    let mut sketch = Sketch::new(Plane::XY);
    let corners = [
        Point2::new(5.0, 5.0),
        Point2::new(45.0, 5.0),
        Point2::new(45.0, 25.0),
        Point2::new(5.0, 25.0),
    ];

    let sides = [0, 1, 2, 3].map(|index| sketch.add_line(corners[index], corners[(index + 1) % 4]));
    let [bottom, right, top, left] = sides;

    for (index, side) in sides.iter().enumerate() {
        let (_, end) = line_ends(&sketch, *side);
        let (next, _) = line_ends(&sketch, sides[(index + 1) % 4]);

        sketch
            .add_constraint(Constraint::Coincident(end, next))
            .unwrap();
    }

    let (start, end) = line_ends(&sketch, bottom);

    for constraint in [
        Constraint::Horizontal(bottom),
        Constraint::Vertical(right),
        Constraint::Horizontal(top),
        Constraint::Vertical(left),
        Constraint::Distance {
            from: start,
            to: end,
            value: Expression::Measure(40.0, Unit::Millimetre),
        },
    ] {
        sketch.add_constraint(constraint).unwrap();
    }

    for index in 0..=MEASURED_IN_PLACE_ITEMS {
        sketch.add_point(Point2::new(
            10.0 + (index % 50) as f64 * 0.6,
            10.0 + (index / 50) as f64 * 0.5,
        ));
    }
    Crowded { sketch, right, top }
}

#[test]
fn a_dimension_on_a_large_sketch_is_judged_off_the_interface_and_held_as_a_reference_when_determined()
 {
    let mut harness = Harness::new();
    let Crowded { sketch, top, .. } = crowded_rectangle();

    let feature = edit_free_sketch(&mut harness, sketch);

    harness.settle();

    let before = harness.sketch(feature).constraints().count();

    harness.select([sketch_entity(feature, top)]);
    harness.use_tool(Key::D);
    harness.frame();
    harness.model.hold_sketch_results(true);
    harness.key(Key::Enter, Modifiers::NONE);
    harness.frame();

    let measuring = harness.model.is_checking_constraints();
    let unchanged = harness.sketch(feature).constraints().count();

    harness.model.hold_sketch_results(false);
    harness.frame();
    harness.frame();

    let sketch = harness.sketch(feature);
    let (added, _) = sketch.constraints().last().unwrap();

    assert!(measuring);
    assert_eq!(unchanged, before);
    assert_eq!(sketch.constraints().count(), before + 1);
    assert!(!sketch.is_active(added));
    assert_eq!(harness.model.undo_label(), Some("Add reference Distance"));
    assert!(
        harness
            .model
            .notice()
            .is_some_and(|notice| notice.text.contains("already determined"))
    );
    assert_ne!(
        harness.focused(),
        Some(annotations::field_id(feature, added))
    );
}

#[test]
fn a_driving_dimension_on_a_large_sketch_opens_its_field_once_judged() {
    let mut harness = Harness::new();
    let Crowded { sketch, right, .. } = crowded_rectangle();

    let feature = edit_free_sketch(&mut harness, sketch);

    harness.settle();
    harness.select([sketch_entity(feature, right)]);
    harness.use_tool(Key::D);
    harness.frame();
    harness.key(Key::Enter, Modifiers::NONE);
    harness.frame();
    harness.frame();
    harness.frame();

    let sketch = harness.sketch(feature);
    let (added, _) = sketch.constraints().last().unwrap();

    assert!(sketch.is_active(added));
    assert_eq!(harness.model.undo_label(), Some("Add Distance"));
    assert_eq!(
        harness.focused(),
        Some(annotations::field_id(feature, added))
    );
}

#[test]
fn a_dimension_button_on_a_large_sketch_focuses_its_driving_value_once_judged() {
    let mut harness = Harness::new();
    let Crowded { sketch, right, .. } = crowded_rectangle();

    let feature = edit_free_sketch(&mut harness, sketch);

    harness.settle();
    harness.select([sketch_entity(feature, right)]);
    harness.key(Key::D, Modifiers::SHIFT);
    harness.frame();
    harness.frame();
    harness.frame();

    let sketch = harness.sketch(feature);
    let (added, _) = sketch.constraints().last().unwrap();

    assert!(sketch.is_active(added));
    assert_eq!(harness.model.undo_label(), Some("Add Distance"));
    assert_eq!(
        harness.focused(),
        Some(annotations::field_id(feature, added))
    );
}

fn levelled_and_upright_with_a_distance() -> (Sketch, EntityId, caditor_sketch::ConstraintId) {
    let mut sketch = Sketch::new(Plane::XY);

    let measured = sketch.add_line(Point2::ZERO, Point2::new(40.0, 0.0));
    let upright = sketch.add_line(Point2::new(0.0, 20.0), Point2::new(10.0, 50.0));
    let (start, end) = line_ends(&sketch, measured);

    let distance = sketch
        .add_constraint(Constraint::Distance {
            from: start,
            to: end,
            value: Expression::Measure(40.0, Unit::Millimetre),
        })
        .unwrap();

    (sketch, upright, distance)
}

#[test]
fn a_dimension_entered_while_a_constraint_is_checked_waits_for_it_and_both_apply() {
    let mut harness = Harness::new();
    let (sketch, upright, distance) = levelled_and_upright_with_a_distance();

    let feature = edit_free_sketch(&mut harness, sketch);

    harness.settle();
    harness.model.hold_sketch_results(true);
    harness.select([sketch_entity(feature, upright)]);
    harness.click_button("Vertical");

    assert!(harness.model.is_checking_constraints());

    harness.workspace.viewport.edit_dimension(feature, distance);
    harness.frame();
    harness.frame();
    harness.type_into_field(annotations::field_id(feature, distance), "60");

    assert!(harness.model.queued().is_some());
    assert!(constraints_of_kind(harness.sketch(feature), "Vertical").is_empty());
    assert!(!harness.shows("60 mm"));

    harness.model.hold_sketch_results(false);
    harness.settle();

    let sketch = harness.sketch(feature);

    assert_eq!(constraints_of_kind(sketch, "Vertical").len(), 1);
    assert_eq!(
        harness
            .document()
            .expression_text(sketch.constraint(distance).unwrap().dimension().unwrap()),
        "60"
    );
    assert!(harness.model.queued().is_none());
}

#[test]
fn an_outdated_dimension_edit_says_to_enter_the_value_again() {
    let mut harness = Harness::new();
    let (sketch, upright, distance) = levelled_and_upright_with_a_distance();

    let feature = edit_free_sketch(&mut harness, sketch);

    harness.settle();
    harness.select([sketch_entity(feature, upright)]);
    harness.click_button("Vertical");
    harness.settle();
    harness.model.hold_sketch_results(true);
    harness.workspace.viewport.edit_dimension(feature, distance);
    harness.frame();
    harness.frame();
    harness.type_into_field(annotations::field_id(feature, distance), "60");

    assert!(harness.model.is_checking_constraints());

    harness.key(Key::Z, Modifiers::COMMAND);
    harness.frame();
    harness.model.hold_sketch_results(false);
    harness.settle();

    assert!(
        harness
            .model
            .notice()
            .is_some_and(|notice| notice.text.contains("enter the value again"))
    );
}
