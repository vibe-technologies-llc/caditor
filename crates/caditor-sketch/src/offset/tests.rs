use caditor_expression::{EvalError, Expression, ParameterId, Quantity, Unit};
use caditor_geometry::{Plane, Point2};

use crate::{
    Caps, Constraint, ConstraintId, Entity, EntityId, FitSpacing, OffsetError, Side, Sketch,
    Solved, SplineKind, solve::tally,
};

const EXACT: f64 = 1e-7;
const FRAME_OF_WORK: usize = 100_000;

fn no_parameters(_: ParameterId) -> Result<Quantity, EvalError> {
    Ok(Quantity::plain(0.0))
}

fn solve(sketch: &Sketch) -> Solved {
    match sketch.solve(&no_parameters, &|| false) {
        Ok(solved) => solved,
        Err(error) => panic!("the sketch does not solve: {error:?}"),
    }
}

fn mm(value: f64) -> Expression {
    Expression::Measure(value, Unit::Millimetre)
}

fn ends(sketch: &Sketch, curve: EntityId) -> (EntityId, EntityId) {
    match sketch.entity(curve) {
        Some(Entity::Line { start, end } | Entity::Arc { start, end, .. }) => (*start, *end),
        other => panic!("expected a line or an arc, found {other:?}"),
    }
}

fn line_at(sketch: &Sketch, line: EntityId) -> (Point2, Point2) {
    sketch.line_endpoints(line).unwrap()
}

fn assert_corners(found: &[Point2], expected: &[(f64, f64)]) {
    assert_eq!(found.len(), expected.len());

    for (x, y) in expected {
        let expected = Point2::new(*x, *y);

        assert!(
            found.iter().any(|point| point.distance(expected) < EXACT),
            "{expected} is not among {found:?}"
        );
    }
}

fn has(sketch: &Sketch, constraint: &Constraint) -> bool {
    sketch
        .constraints()
        .any(|(_, existing)| existing == constraint)
}

fn count_of(sketch: &Sketch, kind: &str) -> usize {
    sketch
        .constraints()
        .filter(|(_, constraint)| constraint.kind_name() == kind)
        .count()
}

fn assert_clean(solved: &Solved) {
    assert!(
        solved.solution.redundancies().is_empty(),
        "redundant: {:?}",
        solved.solution.redundancies()
    );
}

fn distance_to_line(sketch: &Sketch, point: Point2, line: EntityId) -> f64 {
    let (start, end) = line_at(sketch, line);
    (end - start).normalize().perp_dot(point - start).abs()
}

struct Rectangle {
    sketch: Sketch,
    sides: [EntityId; 4],
    width: ConstraintId,
}

fn rectangle(width: f64, height: f64) -> Rectangle {
    let mut sketch = Sketch::new(Plane::XY);
    let corners = [
        Point2::ZERO,
        Point2::new(width, 0.0),
        Point2::new(width, height),
        Point2::new(0.0, height),
    ];

    let sides: Vec<EntityId> = (0..4)
        .map(|index| sketch.add_line(corners[index], corners[(index + 1) % 4]))
        .collect();

    for index in 0..4 {
        let (_, end) = ends(&sketch, sides[index]);
        let (start, _) = ends(&sketch, sides[(index + 1) % 4]);

        sketch
            .add_constraint(Constraint::Coincident(end, start))
            .unwrap();
        sketch
            .add_constraint(if index % 2 == 0 {
                Constraint::Horizontal(sides[index])
            } else {
                Constraint::Vertical(sides[index])
            })
            .unwrap();
    }

    let (origin_corner, right_corner) = ends(&sketch, sides[0]);

    sketch
        .add_constraint(Constraint::Coincident(origin_corner, EntityId::ORIGIN))
        .unwrap();

    let width = sketch
        .add_constraint(Constraint::Distance {
            from: origin_corner,
            to: right_corner,
            value: mm(width),
        })
        .unwrap();
    let (bottom, top) = ends(&sketch, sides[1]);

    sketch
        .add_constraint(Constraint::Distance {
            from: bottom,
            to: top,
            value: mm(height),
        })
        .unwrap();
    Rectangle {
        sketch,
        sides: [sides[0], sides[1], sides[2], sides[3]],
        width,
    }
}

fn corner_positions(sketch: &Sketch, lines: &[EntityId]) -> Vec<Point2> {
    lines.iter().map(|line| line_at(sketch, *line).0).collect()
}

#[test]
fn a_rectangle_offset_outwards_stays_a_rectangle_its_distance_away_when_it_widens() {
    let Rectangle {
        mut sketch,
        sides,
        width,
    } = rectangle(40.0, 20.0);
    let freedom = solve(&sketch).solution.degrees_of_freedom();

    let chain = sketch.offset_chain(&sides).unwrap();

    assert!(chain.is_closed());

    let outside = chain.default_side();

    assert_eq!(chain.side_of(Point2::new(50.0, 10.0)), outside);
    assert_eq!(chain.side_of(Point2::new(20.0, 10.0)), outside.other());

    let copies = sketch.offset(&sides, outside, 5.0, mm(5.0)).unwrap();

    assert_eq!(copies.len(), 4);

    assert_corners(
        &corner_positions(&sketch, &copies),
        &[(-5.0, -5.0), (45.0, -5.0), (45.0, 25.0), (-5.0, 25.0)],
    );

    assert_eq!(count_of(&sketch, "Distance"), 2 + 4);

    let solved = solve(&sketch);

    assert_clean(&solved);

    assert_eq!(solved.solution.degrees_of_freedom(), freedom);

    sketch.set_dimension(width, mm(60.0)).unwrap();

    let wider = solve(&sketch).geometry;

    for (copy, side) in copies.iter().zip(sides) {
        let (start, end) = line_at(&wider, *copy);

        assert!((distance_to_line(&wider, start, side) - 5.0).abs() < EXACT);
        assert!((distance_to_line(&wider, end, side) - 5.0).abs() < EXACT);
    }

    assert_corners(
        &corner_positions(&wider, &copies),
        &[(-5.0, -5.0), (65.0, -5.0), (65.0, 25.0), (-5.0, 25.0)],
    );
}

#[test]
fn a_side_split_into_two_lines_running_on_offsets_into_two_lines_meeting_on_one_line() {
    let corners = [
        Point2::ZERO,
        Point2::new(40.0, 0.0),
        Point2::new(40.0, 10.0),
        Point2::new(40.0, 20.0),
        Point2::new(0.0, 20.0),
    ];

    for first in 0..corners.len() {
        let mut turned = corners;

        turned.rotate_left(first);
        assert_split_side_offsets_cleanly(&turned);
    }
}

fn assert_split_side_offsets_cleanly(corners: &[Point2; 5]) {
    let mut sketch = Sketch::new(Plane::XY);

    let sides: Vec<EntityId> = (0..corners.len())
        .map(|index| sketch.add_line(corners[index], corners[(index + 1) % corners.len()]))
        .collect();

    for index in 0..sides.len() {
        let (_, end) = ends(&sketch, sides[index]);
        let (start, _) = ends(&sketch, sides[(index + 1) % sides.len()]);

        sketch
            .add_constraint(Constraint::Coincident(end, start))
            .unwrap();
    }

    let freedom = solve(&sketch).solution.degrees_of_freedom();
    let inside = sketch.offset_chain(&sides).unwrap().default_side().other();

    let copies = sketch.offset(&sides, inside, 2.0, mm(2.0)).unwrap();

    assert_eq!(copies.len(), 5);
    assert_eq!(count_of(&sketch, "Tangent"), 0);

    assert_corners(
        &corner_positions(&sketch, &copies),
        &[
            (2.0, 2.0),
            (38.0, 2.0),
            (38.0, 10.0),
            (38.0, 18.0),
            (2.0, 18.0),
        ],
    );

    let solved = solve(&sketch);

    assert_clean(&solved);

    assert_eq!(solved.solution.degrees_of_freedom(), freedom);

    for (copy, side) in copies.iter().zip(&sides) {
        let (start, end) = line_at(&solved.geometry, *copy);

        assert!((distance_to_line(&solved.geometry, start, *side) - 2.0).abs() < EXACT);
        assert!((distance_to_line(&solved.geometry, end, *side) - 2.0).abs() < EXACT);
    }
}

#[test]
fn a_rounded_top_over_split_sides_offsets_without_freedom_or_redundancy() {
    let mut sketch = Sketch::new(Plane::XY);

    let top = sketch.add_line(Point2::new(-5.0, 20.0), Point2::new(5.0, 20.0));
    let right = sketch.add_line(Point2::new(15.0, 10.0), Point2::new(15.0, 0.0));
    let left = sketch.add_line(Point2::new(-15.0, 0.0), Point2::new(-15.0, 10.0));
    let right_round = sketch.add_arc(
        Point2::new(5.0, 10.0),
        Point2::new(15.0, 10.0),
        Point2::new(5.0, 20.0),
    );
    let left_round = sketch.add_arc(
        Point2::new(-5.0, 10.0),
        Point2::new(-5.0, 20.0),
        Point2::new(-15.0, 10.0),
    );
    let right_below = sketch.add_line(Point2::new(15.0, 0.0), Point2::new(15.0, -20.0));
    let bottom = sketch.add_line(Point2::new(15.0, -20.0), Point2::new(-15.0, -20.0));
    let left_below = sketch.add_line(Point2::new(-15.0, -20.0), Point2::new(-15.0, 0.0));

    let joins = [
        (ends(&sketch, right).0, ends(&sketch, right_round).0),
        (ends(&sketch, top).1, ends(&sketch, right_round).1),
        (ends(&sketch, left).1, ends(&sketch, left_round).1),
        (ends(&sketch, top).0, ends(&sketch, left_round).0),
        (ends(&sketch, right_below).1, ends(&sketch, bottom).0),
        (ends(&sketch, bottom).1, ends(&sketch, left_below).0),
    ];
    let held = [
        Constraint::Horizontal(top),
        Constraint::Vertical(right),
        Constraint::Vertical(left),
        Constraint::Tangent(right, right_round),
        Constraint::Tangent(top, right_round),
        Constraint::Tangent(left, left_round),
        Constraint::Tangent(top, left_round),
        Constraint::Vertical(right_below),
        Constraint::Horizontal(bottom),
        Constraint::Vertical(left_below),
    ];

    for (a, b) in joins {
        sketch.add_constraint(Constraint::Coincident(a, b)).unwrap();
    }

    for constraint in held {
        sketch.add_constraint(constraint).unwrap();
    }

    let freedom = solve(&sketch).solution.degrees_of_freedom();
    let curves = sketch.offset_chain_through(top);
    let inside = sketch.offset_chain(&curves).unwrap().default_side().other();

    assert_eq!(curves.len(), 8);

    sketch.offset(&curves, inside, 2.5, mm(2.5)).unwrap();

    let solved = solve(&sketch);

    assert_clean(&solved);

    assert_eq!(solved.solution.degrees_of_freedom(), freedom);
}

#[test]
fn an_offset_by_an_expression_keeps_it_in_every_dimension_it_adds() {
    let Rectangle {
        mut sketch, sides, ..
    } = rectangle(40.0, 20.0);
    let wall = Expression::Parameter(ParameterId::from_raw(3));

    let inside = sketch.offset_chain(&sides).unwrap().default_side().other();

    sketch.offset(&sides, inside, 2.0, wall.clone()).unwrap();

    let distances: Vec<&Expression> = sketch
        .constraints()
        .filter_map(|(_, constraint)| match constraint {
            Constraint::Distance { from, value, .. } if sides.contains(from) => Some(value),
            _ => None,
        })
        .collect();

    assert_eq!(distances, vec![&wall; 4]);
}

fn slot(sketch: &mut Sketch) -> (Vec<EntityId>, ConstraintId) {
    let top = sketch.add_line(Point2::new(0.0, 10.0), Point2::new(40.0, 10.0));
    let bottom = sketch.add_line(Point2::new(40.0, -10.0), Point2::new(0.0, -10.0));
    let right = sketch.add_arc(
        Point2::new(40.0, 0.0),
        Point2::new(40.0, -10.0),
        Point2::new(40.0, 10.0),
    );
    let left = sketch.add_arc(
        Point2::ZERO,
        Point2::new(0.0, 10.0),
        Point2::new(0.0, -10.0),
    );

    let joins = [
        (ends(sketch, top).1, ends(sketch, right).1),
        (ends(sketch, right).0, ends(sketch, bottom).0),
        (ends(sketch, bottom).1, ends(sketch, left).1),
        (ends(sketch, left).0, ends(sketch, top).0),
    ];

    for (a, b) in joins {
        sketch.add_constraint(Constraint::Coincident(a, b)).unwrap();
    }

    for (line, arc) in [(top, right), (bottom, right), (bottom, left), (top, left)] {
        sketch
            .add_constraint(Constraint::Tangent(line, arc))
            .unwrap();
    }

    sketch
        .add_constraint(Constraint::Equal(left, right))
        .unwrap();
    sketch.add_constraint(Constraint::Horizontal(top)).unwrap();

    let Some(Entity::Arc { center, .. }) = sketch.entity(left).cloned() else {
        panic!("an arc");
    };

    sketch
        .add_constraint(Constraint::Coincident(center, EntityId::ORIGIN))
        .unwrap();

    let radius = sketch
        .add_constraint(Constraint::Radius {
            entity: left,
            value: mm(10.0),
        })
        .unwrap();
    let Some(Entity::Arc {
        center: right_center,
        ..
    }) = sketch.entity(right).cloned()
    else {
        panic!("an arc");
    };

    sketch
        .add_constraint(Constraint::Distance {
            from: center,
            to: right_center,
            value: mm(40.0),
        })
        .unwrap();
    (vec![top, bottom, right, left], radius)
}

#[test]
fn a_slot_offset_inside_keeps_round_ends_tangent_to_its_sides_as_its_radius_changes() {
    let mut sketch = Sketch::new(Plane::XY);

    let (curves, radius) = slot(&mut sketch);
    let freedom = solve(&sketch).solution.degrees_of_freedom();
    let chain = sketch.offset_chain(&curves).unwrap();
    let inside = chain.side_of(Point2::new(20.0, 0.0));

    assert_eq!(inside, chain.default_side().other());

    let copies = sketch.offset(&curves, inside, 3.0, mm(3.0)).unwrap();

    assert_eq!(copies.len(), 4);

    let arcs: Vec<EntityId> = copies
        .iter()
        .copied()
        .filter(|copy| matches!(sketch.entity(*copy), Some(Entity::Arc { .. })))
        .collect();

    assert_eq!(arcs.len(), 2);

    for arc in &arcs {
        assert!((sketch.circle(*arc).unwrap().1 - 7.0).abs() < EXACT);
    }

    assert_eq!(count_of(&sketch, "Tangent"), 4 + 4);

    let solved = solve(&sketch);

    assert_clean(&solved);

    assert_eq!(solved.solution.degrees_of_freedom(), freedom);

    sketch.set_dimension(radius, mm(15.0)).unwrap();

    let wider = solve(&sketch).geometry;

    for arc in &arcs {
        assert!((wider.circle(*arc).unwrap().1 - 12.0).abs() < EXACT);
    }

    for copy in copies
        .iter()
        .filter(|copy| matches!(wider.entity(**copy), Some(Entity::Line { .. })))
    {
        let (start, end) = line_at(&wider, *copy);

        assert!((start.y.abs() - 12.0).abs() < EXACT && (end.y.abs() - 12.0).abs() < EXACT);
    }
}

fn half_disc(sketch: &mut Sketch) -> (EntityId, EntityId, ConstraintId) {
    let diameter = sketch.add_line(Point2::new(-10.0, 0.0), Point2::new(10.0, 0.0));
    let arc = sketch.add_arc(
        Point2::ZERO,
        Point2::new(10.0, 0.0),
        Point2::new(-10.0, 0.0),
    );
    let (left, right) = ends(sketch, diameter);
    let (arc_start, arc_end) = ends(sketch, arc);

    sketch
        .add_constraint(Constraint::Coincident(right, arc_start))
        .unwrap();
    sketch
        .add_constraint(Constraint::Coincident(arc_end, left))
        .unwrap();

    let Some(Entity::Arc { center, .. }) = sketch.entity(arc).cloned() else {
        panic!("an arc");
    };

    sketch
        .add_constraint(Constraint::Midpoint {
            point: center,
            curve: diameter,
        })
        .unwrap();
    sketch
        .add_constraint(Constraint::Coincident(center, EntityId::ORIGIN))
        .unwrap();
    sketch
        .add_constraint(Constraint::Horizontal(diameter))
        .unwrap();

    let radius = sketch
        .add_constraint(Constraint::Radius {
            entity: arc,
            value: mm(10.0),
        })
        .unwrap();
    (diameter, arc, radius)
}

#[test]
fn convex_corners_at_an_arc_are_rounded_about_the_corner_and_follow_it() {
    let mut sketch = Sketch::new(Plane::XY);

    let (diameter, arc, radius) = half_disc(&mut sketch);
    let freedom = solve(&sketch).solution.degrees_of_freedom();

    let outside = sketch
        .offset_chain(&[diameter, arc])
        .unwrap()
        .side_of(Point2::new(0.0, -5.0));

    let copies = sketch
        .offset(&[diameter, arc], outside, 2.0, mm(2.0))
        .unwrap();

    assert_eq!(copies.len(), 4);

    let corners: Vec<EntityId> = copies
        .iter()
        .copied()
        .filter(|copy| {
            sketch
                .circle(*copy)
                .is_some_and(|(_, radius)| (radius - 2.0).abs() < EXACT)
        })
        .collect();

    assert_eq!(corners.len(), 2);

    let (left, right) = ends(&sketch, diameter);
    let centres: Vec<EntityId> = corners
        .iter()
        .filter_map(|corner| sketch.center_of(*corner))
        .collect();

    assert!(centres.contains(&left) || centres.contains(&right));

    let solved = solve(&sketch);

    assert_clean(&solved);

    assert_eq!(solved.solution.degrees_of_freedom(), freedom);

    sketch.set_dimension(radius, mm(20.0)).unwrap();

    let wider = solve(&sketch).geometry;
    let grown = copies
        .iter()
        .filter_map(|copy| wider.circle(*copy))
        .map(|(_, radius)| radius)
        .fold(0.0, f64::max);

    assert!((grown - 22.0).abs() < EXACT, "{grown}");

    for corner in &corners {
        let (centre, radius) = wider.circle(*corner).unwrap();

        assert!((radius - 2.0).abs() < EXACT);
        assert!((centre.x.abs() - 20.0).abs() < EXACT && centre.y.abs() < EXACT);
    }
}

#[test]
fn concave_corners_at_an_arc_are_trimmed_to_where_the_offsets_cross() {
    let mut sketch = Sketch::new(Plane::XY);

    let (diameter, arc, _) = half_disc(&mut sketch);

    let inside = sketch
        .offset_chain(&[diameter, arc])
        .unwrap()
        .side_of(Point2::new(0.0, 5.0));

    let copies = sketch
        .offset(&[diameter, arc], inside, 2.0, mm(2.0))
        .unwrap();

    assert_eq!(copies.len(), 2);

    let reach = 60.0_f64.sqrt();
    let line = copies
        .iter()
        .copied()
        .find(|copy| matches!(sketch.entity(*copy), Some(Entity::Line { .. })))
        .unwrap();
    let (start, end) = line_at(&sketch, line);

    let mut xs = [start.x, end.x];

    xs.sort_by(f64::total_cmp);

    assert!((xs[0] + reach).abs() < EXACT && (xs[1] - reach).abs() < EXACT);
    assert!((start.y - 2.0).abs() < EXACT && (end.y - 2.0).abs() < EXACT);

    let solved = solve(&sketch);

    assert_clean(&solved);
}

#[test]
fn a_circle_offset_is_a_circle_on_its_centre_that_keeps_its_distance() {
    let mut sketch = Sketch::new(Plane::XY);

    let circle = sketch.add_circle(Point2::new(5.0, 5.0), 10.0);
    let radius = sketch
        .add_constraint(Constraint::Radius {
            entity: circle,
            value: mm(10.0),
        })
        .unwrap();
    let freedom = solve(&sketch).solution.degrees_of_freedom();
    let outside = sketch
        .offset_chain(&[circle])
        .unwrap()
        .side_of(Point2::new(30.0, 5.0));

    let copies = sketch.offset(&[circle], outside, 3.0, mm(3.0)).unwrap();

    let [copy] = copies.as_slice() else {
        panic!("one circle");
    };

    assert_eq!(sketch.center_of(*copy), sketch.center_of(circle));
    assert!((sketch.circle(*copy).unwrap().1 - 13.0).abs() < EXACT);

    let solved = solve(&sketch);

    assert_clean(&solved);

    assert_eq!(solved.solution.degrees_of_freedom(), freedom);

    sketch.set_dimension(radius, mm(20.0)).unwrap();

    assert!((solve(&sketch).geometry.circle(*copy).unwrap().1 - 23.0).abs() < EXACT);
}

#[test]
fn an_open_chain_is_offset_to_the_side_asked_for_with_its_ends_left_free() {
    let mut sketch = Sketch::new(Plane::XY);

    let first = sketch.add_line(Point2::ZERO, Point2::new(20.0, 0.0));
    let second = sketch.add_line(Point2::new(20.0, 0.0), Point2::new(20.0, 20.0));
    let (_, corner) = ends(&sketch, first);
    let (start, _) = ends(&sketch, second);

    sketch
        .add_constraint(Constraint::Coincident(corner, start))
        .unwrap();

    let chain = sketch.offset_chain(&[second, first]).unwrap();

    assert!(!chain.is_closed());

    let below = chain.side_of(Point2::new(10.0, -3.0));

    assert_eq!(chain.side_of(Point2::new(10.0, 3.0)), below.other());
    assert!((chain.distance_to(Point2::new(10.0, -3.0)) - 3.0).abs() < EXACT);

    let copies = sketch
        .offset(&[first, second], below, 4.0, mm(4.0))
        .unwrap();

    let points: Vec<Point2> = copies
        .iter()
        .flat_map(|copy| {
            let (a, b) = line_at(&sketch, *copy);
            [a, b]
        })
        .collect();

    assert!(
        points
            .iter()
            .any(|point| point.distance(Point2::new(24.0, -4.0)) < EXACT)
    );
    assert!(has(
        &sketch,
        &Constraint::Distance {
            from: first,
            to: copies[0],
            value: mm(4.0)
        }
    ));

    assert_clean(&solve(&sketch));
}

#[test]
fn an_offset_that_shrinks_an_arc_to_nothing_or_crosses_itself_is_refused() {
    let mut sketch = Sketch::new(Plane::XY);

    let circle = sketch.add_circle(Point2::ZERO, 5.0);
    let label = sketch.entity_label(circle);
    let inside = sketch
        .offset_chain(&[circle])
        .unwrap()
        .side_of(Point2::ZERO);

    assert_eq!(
        sketch.offset(&[circle], inside, 5.0, mm(5.0)),
        Err(OffsetError::Collapses {
            entity: circle,
            label: label.clone(),
        })
    );
    assert_eq!(
        sketch
            .offset(&[circle], inside, 6.0, mm(6.0))
            .unwrap_err()
            .to_string(),
        format!("offsetting {label} this far would shrink it to nothing")
    );
    assert_eq!(
        sketch.offset(&[circle], inside, 0.0, mm(0.0)),
        Err(OffsetError::NotPositive)
    );

    let Rectangle { sketch, sides, .. } = rectangle(40.0, 4.0);

    let inside = sketch.offset_chain(&sides).unwrap().default_side().other();
    let refused = sketch.clone().offset(&sides, inside, 3.0, mm(3.0));

    assert!(
        matches!(
            refused,
            Err(OffsetError::UsedUp { .. } | OffsetError::CrossesItself)
        ),
        "{refused:?}"
    );
}

#[test]
fn offset_chain_takes_exactly_one_chain_and_offset_chains_any_number() {
    let mut sketch = Sketch::new(Plane::XY);

    let line = sketch.add_line(Point2::ZERO, Point2::new(10.0, 0.0));
    let other = sketch.add_line(Point2::new(0.0, 5.0), Point2::new(10.0, 5.0));
    let circle = sketch.add_circle(Point2::new(30.0, 0.0), 3.0);
    let spline = sketch.add_spline(&[Point2::new(0.0, 20.0), Point2::new(5.0, 25.0)]);
    let branch = sketch.add_line(Point2::new(10.0, 0.0), Point2::new(10.0, 10.0));
    let fork = sketch.add_line(Point2::new(10.0, 0.0), Point2::new(20.0, -10.0));

    assert_eq!(
        sketch.offset_chain(&[line, other]),
        Err(OffsetError::SeveralChains { count: 2 })
    );
    assert_eq!(
        sketch.offset_chain(&[line, circle]),
        Err(OffsetError::SeveralChains { count: 2 })
    );
    assert!(sketch.offset_chain(&[spline]).is_ok());
    assert_eq!(
        sketch
            .offset_chains(&[line, other, circle, spline])
            .unwrap()
            .len(),
        4
    );
    assert_eq!(
        sketch.offset_chain(&[line, branch, fork]),
        Err(OffsetError::Branches)
    );
    assert_eq!(
        sketch.offset_chain(&[EntityId::HORIZONTAL_AXIS]),
        Err(OffsetError::NothingSelected)
    );
    assert!(matches!(
        sketch.offset_chain(&[line, branch]),
        Ok(chain) if chain.curves().len() == 2
    ));
}

#[test]
fn clicking_one_curve_takes_the_chain_it_belongs_to_up_to_a_branch() {
    let Rectangle { sketch, sides, .. } = rectangle(40.0, 20.0);

    let mut chain = sketch.offset_chain_through(sides[2]);

    chain.sort();

    assert_eq!(chain, sides.to_vec());

    let mut sketch = Sketch::new(Plane::XY);

    let first = sketch.add_line(Point2::ZERO, Point2::new(10.0, 0.0));
    let second = sketch.add_line(Point2::new(10.0, 0.0), Point2::new(10.0, 10.0));
    let third = sketch.add_line(Point2::new(10.0, 10.0), Point2::new(20.0, 10.0));
    let spur = sketch.add_line(Point2::new(10.0, 10.0), Point2::new(10.0, 20.0));
    let mut chain = sketch.offset_chain_through(first);

    chain.sort();

    assert_eq!(chain, vec![first, second]);
    assert_eq!(sketch.offset_chain_through(third), vec![third]);
    assert_eq!(sketch.offset_chain_through(spur), vec![spur]);
}

#[test]
fn a_failed_offset_leaves_the_sketch_as_it_was() {
    let mut sketch = Sketch::new(Plane::XY);

    let circle = sketch.add_circle(Point2::ZERO, 5.0);
    let before = sketch.clone();

    let refused = sketch.offset(&[circle], Side::Left, 10.0, mm(10.0));

    assert!(matches!(refused, Err(OffsetError::Collapses { .. })));
    assert_eq!(sketch, before);
}

#[test]
fn a_lens_of_two_arcs_offset_outwards_closes_without_a_redundant_constraint() {
    let mut sketch = Sketch::new(Plane::XY);
    let left = Point2::new(-10.0, 0.0);
    let right = Point2::new(10.0, 0.0);

    let upper = sketch.add_arc(Point2::new(0.0, -5.0), right, left);
    let lower = sketch.add_arc(Point2::new(0.0, 5.0), left, right);
    let (upper_start, upper_end) = ends(&sketch, upper);
    let (lower_start, lower_end) = ends(&sketch, lower);

    sketch
        .add_constraint(Constraint::Coincident(upper_end, lower_start))
        .unwrap();
    sketch
        .add_constraint(Constraint::Coincident(lower_end, upper_start))
        .unwrap();

    let radius = sketch
        .add_constraint(Constraint::Radius {
            entity: upper,
            value: mm(125.0_f64.sqrt()),
        })
        .unwrap();
    let freedom = solve(&sketch).solution.degrees_of_freedom();
    let outside = sketch.offset_chain(&[upper, lower]).unwrap().default_side();

    let copies = sketch
        .offset(&[upper, lower], outside, 2.0, mm(2.0))
        .unwrap();

    assert_eq!(copies.len(), 4);

    let solved = solve(&sketch);

    assert_clean(&solved);

    assert_eq!(solved.solution.degrees_of_freedom(), freedom);

    sketch.set_dimension(radius, mm(12.0)).unwrap();

    let changed = solve(&sketch);

    assert_clean(&changed);

    let original = changed.geometry.circle(upper).unwrap().1;
    let grown = copies
        .iter()
        .filter_map(|copy| changed.geometry.circle(*copy))
        .map(|(_, radius)| radius)
        .fold(0.0, f64::max);

    assert!((original - 12.0).abs() < EXACT);
    assert!(grown > 12.0, "{grown}");
}

fn rounded_rectangle() -> (Sketch, Vec<EntityId>) {
    let mut sketch = Sketch::new(Plane::XY);

    let sides = [
        sketch.add_line(Point2::new(5.0, 0.0), Point2::new(35.0, 0.0)),
        sketch.add_line(Point2::new(40.0, 5.0), Point2::new(40.0, 15.0)),
        sketch.add_line(Point2::new(35.0, 20.0), Point2::new(5.0, 20.0)),
        sketch.add_line(Point2::new(0.0, 15.0), Point2::new(0.0, 5.0)),
    ];
    let corners = [
        sketch.add_arc(
            Point2::new(35.0, 5.0),
            Point2::new(35.0, 0.0),
            Point2::new(40.0, 5.0),
        ),
        sketch.add_arc(
            Point2::new(35.0, 15.0),
            Point2::new(40.0, 15.0),
            Point2::new(35.0, 20.0),
        ),
        sketch.add_arc(
            Point2::new(5.0, 15.0),
            Point2::new(5.0, 20.0),
            Point2::new(0.0, 15.0),
        ),
        sketch.add_arc(
            Point2::new(5.0, 5.0),
            Point2::new(0.0, 5.0),
            Point2::new(5.0, 0.0),
        ),
    ];

    for index in 0..4 {
        let (_, side_end) = ends(&sketch, sides[index]);
        let (arc_start, arc_end) = ends(&sketch, corners[index]);
        let (next_start, _) = ends(&sketch, sides[(index + 1) % 4]);

        sketch
            .add_constraint(Constraint::Coincident(side_end, arc_start))
            .unwrap();
        sketch
            .add_constraint(Constraint::Coincident(arc_end, next_start))
            .unwrap();
        sketch
            .add_constraint(Constraint::Tangent(sides[index], corners[index]))
            .unwrap();
        sketch
            .add_constraint(Constraint::Tangent(corners[index], sides[(index + 1) % 4]))
            .unwrap();
    }

    let curves = sides.iter().chain(&corners).copied().collect();
    (sketch, curves)
}

#[test]
fn a_rounded_rectangle_offset_inwards_keeps_every_corner_concentric() {
    let (mut sketch, curves) = rounded_rectangle();
    let freedom = solve(&sketch).solution.degrees_of_freedom();

    let inside = sketch
        .offset_chain(&curves)
        .unwrap()
        .side_of(Point2::new(20.0, 10.0));

    let copies = sketch.offset(&curves, inside, 2.0, mm(2.0)).unwrap();

    assert_eq!(copies.len(), 8);

    for copy in &copies {
        if let Some((_, radius)) = sketch.circle(*copy) {
            assert!((radius - 3.0).abs() < EXACT);
        }
    }

    let solved = solve(&sketch);

    assert_clean(&solved);

    assert_eq!(solved.solution.degrees_of_freedom(), freedom);
    assert_eq!(count_of(&sketch, "Distance"), 1);
}

#[test]
fn corners_an_inward_offset_shrinks_to_nothing_are_left_sharp() {
    let (mut sketch, curves) = rounded_rectangle();
    let freedom = solve(&sketch).solution.degrees_of_freedom();

    let inside = sketch
        .offset_chain(&curves)
        .unwrap()
        .side_of(Point2::new(20.0, 10.0));

    let copies = sketch.offset(&curves, inside, 6.0, mm(6.0)).unwrap();

    assert_eq!(copies.len(), 4);
    assert!(copies.iter().all(|copy| sketch.circle(*copy).is_none()));

    let solved = solve(&sketch);

    assert_clean(&solved);

    assert_eq!(solved.solution.degrees_of_freedom(), freedom);
    assert_eq!(count_of(&sketch, "Distance"), 4);

    let corners: Vec<Point2> = copies
        .iter()
        .filter_map(|copy| solved.geometry.line_endpoints(*copy))
        .map(|(start, _)| start)
        .collect();

    for expected in [(6.0, 6.0), (34.0, 6.0), (34.0, 14.0), (6.0, 14.0)] {
        let expected = Point2::new(expected.0, expected.1);

        assert!(
            corners
                .iter()
                .any(|corner| corner.distance(expected) < EXACT),
            "{expected} not among {corners:?}"
        );
    }
}

#[test]
fn a_slot_whose_round_ends_vanish_still_refuses() {
    let mut sketch = Sketch::new(Plane::XY);

    let bottom = sketch.add_line(Point2::new(0.0, -2.0), Point2::new(10.0, -2.0));
    let right = sketch.add_arc(
        Point2::new(10.0, 0.0),
        Point2::new(10.0, -2.0),
        Point2::new(10.0, 2.0),
    );
    let top = sketch.add_line(Point2::new(10.0, 2.0), Point2::new(0.0, 2.0));
    let left = sketch.add_arc(
        Point2::new(0.0, 0.0),
        Point2::new(0.0, 2.0),
        Point2::new(0.0, -2.0),
    );

    let curves = [bottom, right, top, left];

    for (index, curve) in curves.iter().enumerate() {
        let (_, end) = ends(&sketch, *curve);
        let (start, _) = ends(&sketch, curves[(index + 1) % 4]);

        sketch
            .add_constraint(Constraint::Coincident(end, start))
            .unwrap();
    }

    let inside = sketch
        .offset_chain(&curves)
        .unwrap()
        .side_of(Point2::new(5.0, 0.0));

    let refused = sketch.offset(&curves, inside, 3.0, mm(3.0));

    assert!(
        matches!(refused, Err(OffsetError::Collapses { .. })),
        "{refused:?}"
    );
}

fn gap_to(sketch: &Sketch, ellipse: EntityId, point: Point2) -> f64 {
    sketch
        .closest_on_ellipse(ellipse, point)
        .unwrap()
        .distance(point)
}

fn assert_spline_at_distance(sketch: &Sketch, spline: EntityId, ellipse: EntityId, distance: f64) {
    let curve = sketch.spline(spline).unwrap();

    for index in 0..=200 {
        let point = curve.point_at(f64::from(index) / 200.0);
        let gap = gap_to(sketch, ellipse, point);

        assert!((gap - distance).abs() < 1e-3, "{gap} at {point}");
    }
}

#[test]
fn an_ellipse_is_offset_either_way_as_a_closed_fit_point_spline_within_tolerance() {
    let mut sketch = Sketch::new(Plane::XY);

    let ellipse = sketch.add_ellipse(Point2::ZERO, Point2::new(10.0, 0.0), 4.0);
    let chain = sketch.offset_chain(&[ellipse]).unwrap();

    assert!(!chain.follows());
    assert!(chain.is_closed());
    assert_eq!(chain.side_of(Point2::new(0.0, 6.0)), Side::Right);
    assert_eq!(chain.side_of(Point2::new(0.0, 3.0)), Side::Left);
    assert_eq!(chain.default_side(), Side::Right);
    assert_eq!(chain.outline(Side::Right, 2.0).unwrap().curve_count(), 1);
    assert!(matches!(
        chain.outline(Side::Left, 1.7),
        Err(OffsetError::Collapses { .. })
    ));

    for (side, distance) in [(Side::Right, 2.0), (Side::Left, 1.0)] {
        let mut copy = sketch.clone();

        let made = copy
            .offset(&[ellipse], side, distance, mm(distance))
            .unwrap();
        let [spline] = made.as_slice() else {
            panic!("expected one spline, found {made:?}");
        };

        assert!(matches!(
            copy.entity(*spline),
            Some(Entity::Spline { kind, .. }) if kind.is_closed()
        ));

        assert_spline_at_distance(&copy, *spline, ellipse, distance);

        let solved = solve(&copy);

        assert!(solved.solution.redundancies().is_empty());
    }
}

#[test]
fn an_elliptical_arc_is_offset_as_an_open_spline_and_refused_in_a_chain() {
    let mut sketch = Sketch::new(Plane::XY);

    let arc = sketch.add_elliptical_arc(
        Point2::ZERO,
        Point2::new(10.0, 0.0),
        4.0,
        Point2::new(10.0, 0.0),
        Point2::new(0.0, 4.0),
    );
    let line = sketch.add_line(Point2::new(10.0, 0.0), Point2::new(20.0, 0.0));

    assert_eq!(sketch.offset_chain_through(arc), vec![arc]);

    let refused = sketch.offset_chain(&[arc, line]).unwrap_err();

    assert!(matches!(refused, OffsetError::NotInChain { .. }));
    assert!(
        refused.to_string().contains("on its own or beside"),
        "{refused}"
    );

    let made = sketch.offset(&[arc], Side::Right, 1.5, mm(1.5)).unwrap();
    let [spline] = made.as_slice() else {
        panic!("expected one spline, found {made:?}");
    };
    let Some(Entity::Spline { points, kind }) = sketch.entity(*spline) else {
        panic!("expected a spline");
    };

    assert!(!kind.is_closed());

    let first = sketch.point(points[0]).unwrap();

    assert!(first.distance(Point2::new(11.5, 0.0)) < EXACT, "{first}");

    assert_spline_at_distance(&sketch, *spline, arc, 1.5);
}

fn centreline(sketch: &mut Sketch) -> (EntityId, ConstraintId) {
    let line = sketch.add_line(Point2::ZERO, Point2::new(30.0, 0.0));
    let (start, end) = ends(sketch, line);

    sketch
        .add_constraint(Constraint::Coincident(start, EntityId::ORIGIN))
        .unwrap();
    sketch.add_constraint(Constraint::Horizontal(line)).unwrap();
    sketch.set_construction(line, true).unwrap();

    let length = sketch
        .add_constraint(Constraint::Distance {
            from: start,
            to: end,
            value: mm(30.0),
        })
        .unwrap();
    (line, length)
}

fn kinds(sketch: &Sketch, curves: &[EntityId]) -> (usize, usize) {
    let lines = curves
        .iter()
        .filter(|curve| matches!(sketch.entity(**curve), Some(Entity::Line { .. })))
        .count();
    let arcs = curves
        .iter()
        .filter(|curve| matches!(sketch.entity(**curve), Some(Entity::Arc { .. })))
        .count();
    (lines, arcs)
}

#[test]
fn a_line_offset_both_ways_with_round_ends_becomes_a_slot_that_follows_its_length() {
    let mut sketch = Sketch::new(Plane::XY);

    let (line, length) = centreline(&mut sketch);
    let freedom = solve(&sketch).solution.degrees_of_freedom();

    let made = sketch
        .offset_both_sides(&[line], 5.0, mm(5.0), Caps::Round)
        .unwrap();

    assert_eq!(kinds(&sketch, &made), (2, 2));

    for curve in &made {
        if let Some((center, radius)) = sketch.circle(*curve) {
            assert!((radius - 5.0).abs() < EXACT);
            assert!(
                center.distance(Point2::ZERO) < EXACT
                    || center.distance(Point2::new(30.0, 0.0)) < EXACT
            );
        }
    }

    let solved = solve(&sketch);

    assert_clean(&solved);

    assert_eq!(solved.solution.degrees_of_freedom(), freedom);
    assert!(sketch.open_ends().is_empty(), "{:?}", sketch.open_ends());
    assert!(made.iter().all(|curve| !sketch.is_construction(*curve)));

    sketch.set_dimension(length, mm(50.0)).unwrap();

    let longer = solve(&sketch).geometry;
    let mut corners: Vec<Point2> = made
        .iter()
        .filter(|curve| matches!(longer.entity(**curve), Some(Entity::Line { .. })))
        .flat_map(|curve| {
            let (a, b) = line_at(&longer, *curve);
            [a, b]
        })
        .collect();

    corners.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    assert_corners(
        &corners,
        &[(0.0, -5.0), (0.0, 5.0), (50.0, -5.0), (50.0, 5.0)],
    );
}

#[test]
fn a_line_offset_both_ways_with_flat_ends_becomes_a_rectangle_square_to_it() {
    let mut sketch = Sketch::new(Plane::XY);

    let (line, length) = centreline(&mut sketch);
    let freedom = solve(&sketch).solution.degrees_of_freedom();

    let made = sketch
        .offset_both_sides(&[line], 4.0, mm(4.0), Caps::Flat)
        .unwrap();

    assert_eq!(kinds(&sketch, &made), (4, 0));
    assert_eq!(count_of(&sketch, "Perpendicular"), 2);

    assert_corners(
        &corner_positions(&sketch, &made),
        &[(0.0, 4.0), (30.0, 4.0), (30.0, -4.0), (0.0, -4.0)],
    );

    let solved = solve(&sketch);

    assert_clean(&solved);

    assert_eq!(solved.solution.degrees_of_freedom(), freedom);

    sketch.set_dimension(length, mm(40.0)).unwrap();

    let longer = solve(&sketch).geometry;

    assert_corners(
        &corner_positions(&longer, &made),
        &[(0.0, 4.0), (40.0, 4.0), (40.0, -4.0), (0.0, -4.0)],
    );
}

fn bent_path(sketch: &mut Sketch) -> Vec<EntityId> {
    let first = sketch.add_line(Point2::ZERO, Point2::new(20.0, 0.0));
    let bend = sketch.add_arc(
        Point2::new(20.0, 10.0),
        Point2::new(20.0, 0.0),
        Point2::new(30.0, 10.0),
    );
    let second = sketch.add_line(Point2::new(30.0, 10.0), Point2::new(30.0, 30.0));
    let third = sketch.add_line(Point2::new(30.0, 30.0), Point2::new(10.0, 40.0));

    let joins = [
        (ends(sketch, first).1, ends(sketch, bend).0),
        (ends(sketch, bend).1, ends(sketch, second).0),
        (ends(sketch, second).1, ends(sketch, third).0),
    ];

    for (a, b) in joins {
        sketch.add_constraint(Constraint::Coincident(a, b)).unwrap();
    }

    for (line, arc) in [(first, bend), (second, bend)] {
        sketch
            .add_constraint(Constraint::Tangent(line, arc))
            .unwrap();
    }
    vec![first, bend, second, third]
}

#[test]
fn a_bent_open_path_offset_both_ways_closes_without_freedom_or_redundancy_either_way() {
    for caps in [Caps::Round, Caps::Flat] {
        let mut sketch = Sketch::new(Plane::XY);

        let path = bent_path(&mut sketch);
        let freedom = solve(&sketch).solution.degrees_of_freedom();

        let made = sketch.offset_both_sides(&path, 2.0, mm(2.0), caps).unwrap();

        let solved = solve(&sketch);

        assert_clean(&solved);

        assert_eq!(solved.solution.degrees_of_freedom(), freedom, "{caps:?}");

        let open: Vec<EntityId> = sketch
            .open_ends()
            .into_iter()
            .filter(|point| {
                made.iter().any(|curve| {
                    let (start, end) = ends(&sketch, *curve);
                    *point == start || *point == end
                })
            })
            .collect();

        assert!(open.is_empty(), "{caps:?}: {open:?}");

        let expected = match caps {
            Caps::Round => (6, 4),
            Caps::Flat => (8, 2),
        };

        assert_eq!(kinds(&sketch, &made), expected, "{caps:?}");
    }
}

#[test]
fn a_closed_outline_offset_both_ways_gets_one_copy_inside_and_one_outside() {
    let Rectangle {
        mut sketch, sides, ..
    } = rectangle(40.0, 20.0);
    let freedom = solve(&sketch).solution.degrees_of_freedom();

    let made = sketch
        .offset_both_sides(&sides, 2.0, mm(2.0), Caps::Round)
        .unwrap();

    assert_eq!(kinds(&sketch, &made), (8, 0));

    let corners = corner_positions(&sketch, &made);

    assert!(
        corners
            .iter()
            .any(|corner| corner.distance(Point2::new(-2.0, -2.0)) < EXACT)
    );
    assert!(
        corners
            .iter()
            .any(|corner| corner.distance(Point2::new(2.0, 2.0)) < EXACT)
    );

    let solved = solve(&sketch);

    assert_clean(&solved);

    assert_eq!(solved.solution.degrees_of_freedom(), freedom);
}

#[test]
fn both_ways_refuses_ends_too_close_together_and_capping_an_elliptical_arc() {
    let mut sketch = Sketch::new(Plane::XY);

    let path = [
        sketch.add_line(Point2::ZERO, Point2::new(30.0, 0.0)),
        sketch.add_line(Point2::new(30.0, 0.0), Point2::new(15.0, 20.0)),
        sketch.add_line(Point2::new(15.0, 20.0), Point2::new(0.0, 3.0)),
    ];

    for pair in path.windows(2) {
        let (_, end) = ends(&sketch, pair[0]);
        let (start, _) = ends(&sketch, pair[1]);

        sketch
            .add_constraint(Constraint::Coincident(end, start))
            .unwrap();
    }

    let arc = sketch.add_elliptical_arc(
        Point2::new(0.0, 20.0),
        Point2::new(10.0, 20.0),
        4.0,
        Point2::new(10.0, 20.0),
        Point2::new(0.0, 24.0),
    );
    let ellipse = sketch.add_ellipse(Point2::new(0.0, 50.0), Point2::new(10.0, 50.0), 4.0);
    let before = sketch.clone();

    assert_eq!(
        sketch.offset_both_sides(&path, 2.0, mm(2.0), Caps::Round),
        Err(OffsetError::CrossesItself)
    );

    let refused = sketch
        .offset_both_sides(&[arc], 1.0, mm(1.0), Caps::Flat)
        .unwrap_err();

    assert!(matches!(refused, OffsetError::CapsOnSpline { .. }));
    assert!(
        refused.to_string().contains("one side at a time"),
        "{refused}"
    );
    assert_eq!(sketch, before);

    let made = sketch
        .offset_both_sides(&[ellipse], 1.0, mm(1.0), Caps::Round)
        .unwrap();

    assert_eq!(made.len(), 2);
}

struct Polygon {
    sketch: Sketch,
    sides: Vec<EntityId>,
    width: ConstraintId,
}

fn outline_through(corners: &[(f64, f64)]) -> Polygon {
    let mut sketch = Sketch::new(Plane::XY);
    let corners: Vec<Point2> = corners.iter().map(|(x, y)| Point2::new(*x, *y)).collect();
    let count = corners.len();

    let sides: Vec<EntityId> = (0..count)
        .map(|index| sketch.add_line(corners[index], corners[(index + 1) % count]))
        .collect();

    for index in 0..count {
        let (_, end) = ends(&sketch, sides[index]);
        let (start, _) = ends(&sketch, sides[(index + 1) % count]);

        sketch
            .add_constraint(Constraint::Coincident(end, start))
            .unwrap();

        let (from, to) = (corners[index], corners[(index + 1) % count]);
        if (from.y - to.y).abs() < EXACT {
            sketch
                .add_constraint(Constraint::Horizontal(sides[index]))
                .unwrap();
        } else if (from.x - to.x).abs() < EXACT {
            sketch
                .add_constraint(Constraint::Vertical(sides[index]))
                .unwrap();
        }
    }

    let (origin_corner, right_corner) = ends(&sketch, sides[0]);

    sketch
        .add_constraint(Constraint::Coincident(origin_corner, EntityId::ORIGIN))
        .unwrap();

    let width = sketch
        .add_constraint(Constraint::Distance {
            from: origin_corner,
            to: right_corner,
            value: mm(corners[0].distance(corners[1])),
        })
        .unwrap();
    let (bottom, top) = ends(&sketch, sides[1]);

    sketch
        .add_constraint(Constraint::Distance {
            from: bottom,
            to: top,
            value: mm(corners[1].distance(corners[2])),
        })
        .unwrap();
    Polygon {
        sketch,
        sides,
        width,
    }
}

fn constraints_on(sketch: &Sketch, curves: &[EntityId]) -> Vec<usize> {
    curves
        .iter()
        .map(|curve| sketch.constraints_using(*curve).len())
        .collect()
}

#[test]
fn a_notch_narrower_than_twice_the_distance_closes_and_its_neighbours_become_one_line() {
    let Polygon {
        mut sketch,
        sides,
        width,
    } = outline_through(&[
        (0.0, 0.0),
        (30.0, 0.0),
        (30.0, 20.0),
        (16.0, 20.0),
        (16.0, 18.0),
        (14.0, 18.0),
        (14.0, 20.0),
        (0.0, 20.0),
    ]);
    let freedom = solve(&sketch).solution.degrees_of_freedom();
    let closed = &sides[3..=6];

    let held_before = constraints_on(&sketch, closed);
    let outside = sketch
        .offset_chain(&sides)
        .unwrap()
        .side_of(Point2::new(15.0, 30.0));

    let copies = sketch.offset(&sides, outside, 1.5, mm(1.5)).unwrap();

    assert_eq!(copies.len(), 4);

    assert_corners(
        &corner_positions(&sketch, &copies),
        &[(-1.5, -1.5), (31.5, -1.5), (31.5, 21.5), (-1.5, 21.5)],
    );

    assert_eq!(constraints_on(&sketch, closed), held_before);
    assert_eq!(count_of(&sketch, "Distance"), 2 + 4);

    let solved = solve(&sketch);

    assert_clean(&solved);

    assert_eq!(solved.solution.degrees_of_freedom(), freedom);

    sketch.set_dimension(width, mm(40.0)).unwrap();

    let wider = solve(&sketch).geometry;

    assert_corners(
        &corner_positions(&wider, &copies),
        &[(-1.5, -1.5), (41.5, -1.5), (41.5, 21.5), (-1.5, 21.5)],
    );
}

#[test]
fn an_inward_offset_closes_a_tab_narrower_than_twice_the_distance() {
    let Polygon {
        mut sketch, sides, ..
    } = outline_through(&[
        (0.0, 0.0),
        (30.0, 0.0),
        (30.0, 20.0),
        (16.0, 20.0),
        (16.0, 22.0),
        (14.0, 22.0),
        (14.0, 20.0),
        (0.0, 20.0),
    ]);
    let freedom = solve(&sketch).solution.degrees_of_freedom();

    let inside = sketch
        .offset_chain(&sides)
        .unwrap()
        .side_of(Point2::new(15.0, 10.0));

    let copies = sketch.offset(&sides, inside, 1.5, mm(1.5)).unwrap();

    assert_eq!(copies.len(), 4);

    assert_corners(
        &corner_positions(&sketch, &copies),
        &[(1.5, 1.5), (28.5, 1.5), (28.5, 18.5), (1.5, 18.5)],
    );

    let solved = solve(&sketch);

    assert_clean(&solved);

    assert_eq!(solved.solution.degrees_of_freedom(), freedom);
}

#[test]
fn a_notch_exactly_twice_the_distance_wide_closes_and_a_wider_one_stays_open() {
    let notch = |left: f64, right: f64| {
        outline_through(&[
            (0.0, 0.0),
            (30.0, 0.0),
            (30.0, 20.0),
            (right, 20.0),
            (right, 18.0),
            (left, 18.0),
            (left, 20.0),
            (0.0, 20.0),
        ])
    };
    let Polygon {
        mut sketch, sides, ..
    } = notch(13.5, 16.5);
    let freedom = solve(&sketch).solution.degrees_of_freedom();

    let outside = sketch
        .offset_chain(&sides)
        .unwrap()
        .side_of(Point2::new(15.0, 30.0));

    let copies = sketch.offset(&sides, outside, 1.5, mm(1.5)).unwrap();

    assert_eq!(copies.len(), 4);

    assert_corners(
        &corner_positions(&sketch, &copies),
        &[(-1.5, -1.5), (31.5, -1.5), (31.5, 21.5), (-1.5, 21.5)],
    );

    let solved = solve(&sketch);

    assert_clean(&solved);

    assert_eq!(solved.solution.degrees_of_freedom(), freedom);

    let Polygon {
        mut sketch, sides, ..
    } = notch(13.4, 16.6);

    let copies = sketch.offset(&sides, outside, 1.5, mm(1.5)).unwrap();

    assert_eq!(copies.len(), 8);

    assert_corners(
        &corner_positions(&sketch, &copies),
        &[
            (-1.5, -1.5),
            (31.5, -1.5),
            (31.5, 21.5),
            (15.1, 21.5),
            (15.1, 19.5),
            (14.9, 19.5),
            (14.9, 21.5),
            (-1.5, 21.5),
        ],
    );
}

#[test]
fn a_closing_notch_bottom_drops_alone_and_its_slanted_walls_meet_where_their_offsets_cross() {
    let Polygon {
        mut sketch, sides, ..
    } = outline_through(&[
        (0.0, 0.0),
        (30.0, 0.0),
        (30.0, 20.0),
        (17.0, 20.0),
        (16.0, 18.0),
        (14.0, 18.0),
        (13.0, 20.0),
        (0.0, 20.0),
    ]);
    let freedom = solve(&sketch).solution.degrees_of_freedom();

    let held_before = constraints_on(&sketch, &sides[4..=4]);
    let outside = sketch
        .offset_chain(&sides)
        .unwrap()
        .side_of(Point2::new(15.0, 30.0));

    let copies = sketch.offset(&sides, outside, 2.0, mm(2.0)).unwrap();

    assert_eq!(copies.len(), 7);
    assert_eq!(constraints_on(&sketch, &sides[4..=4]), held_before);

    let solved = solve(&sketch);

    assert_clean(&solved);

    assert_eq!(solved.solution.degrees_of_freedom(), freedom);

    let (_, meeting) = line_at(&solved.geometry, copies[3]);
    let (from_left, _) = line_at(&solved.geometry, copies[4]);

    assert!(meeting.distance(from_left) < EXACT);
    assert!((meeting.x - 15.0).abs() < EXACT, "{meeting}");
    assert!(meeting.y > 20.0, "{meeting}");
    assert!((distance_to_line(&solved.geometry, meeting, sides[3]) - 2.0).abs() < EXACT);
    assert!((distance_to_line(&solved.geometry, meeting, sides[5]) - 2.0).abs() < EXACT);
}

#[test]
fn only_the_narrow_slot_inside_a_wide_notch_closes_and_the_notch_floor_becomes_one_line() {
    let Polygon {
        mut sketch, sides, ..
    } = outline_through(&[
        (0.0, 0.0),
        (30.0, 0.0),
        (30.0, 20.0),
        (20.0, 20.0),
        (20.0, 17.0),
        (16.0, 17.0),
        (16.0, 14.0),
        (14.0, 14.0),
        (14.0, 17.0),
        (10.0, 17.0),
        (10.0, 20.0),
        (0.0, 20.0),
    ]);
    let freedom = solve(&sketch).solution.degrees_of_freedom();

    let outside = sketch
        .offset_chain(&sides)
        .unwrap()
        .side_of(Point2::new(15.0, 30.0));

    let copies = sketch.offset(&sides, outside, 1.5, mm(1.5)).unwrap();

    assert_eq!(copies.len(), 8);

    assert_corners(
        &corner_positions(&sketch, &copies),
        &[
            (-1.5, -1.5),
            (31.5, -1.5),
            (31.5, 21.5),
            (18.5, 21.5),
            (18.5, 18.5),
            (11.5, 18.5),
            (11.5, 21.5),
            (-1.5, 21.5),
        ],
    );

    let solved = solve(&sketch);

    assert_clean(&solved);

    assert_eq!(solved.solution.degrees_of_freedom(), freedom);
}

#[test]
fn a_round_bottomed_notch_closes_once_its_bottom_vanishes_and_its_walls_pass_each_other() {
    let mut sketch = Sketch::new(Plane::XY);
    let corners = [
        (0.0, 0.0),
        (30.0, 0.0),
        (30.0, 20.0),
        (16.0, 20.0),
        (16.0, 18.0),
    ]
    .map(|(x, y)| Point2::new(x, y));
    let after =
        [(14.0, 18.0), (14.0, 20.0), (0.0, 20.0), (0.0, 0.0)].map(|(x, y)| Point2::new(x, y));

    let mut curves: Vec<EntityId> = corners
        .windows(2)
        .map(|pair| sketch.add_line(pair[0], pair[1]))
        .collect();

    curves.push(sketch.add_arc(Point2::new(15.0, 18.0), after[0], corners[4]));
    curves.extend(
        after
            .windows(2)
            .map(|pair| sketch.add_line(pair[0], pair[1])),
    );

    let points: Vec<(EntityId, Point2)> = curves
        .iter()
        .flat_map(|curve| {
            let (start, end) = ends(&sketch, *curve);
            [start, end]
        })
        .map(|point| (point, sketch.point(point).unwrap()))
        .collect();

    for (index, (first, at)) in points.iter().enumerate() {
        if let Some((second, _)) = points
            .iter()
            .skip(index + 1)
            .find(|(_, other)| other.distance(*at) < EXACT)
        {
            sketch
                .add_constraint(Constraint::Coincident(*first, *second))
                .unwrap();
        }
    }

    let freedom = solve(&sketch).solution.degrees_of_freedom();
    let outside = sketch
        .offset_chain(&curves)
        .unwrap()
        .side_of(Point2::new(15.0, 30.0));

    let copies = sketch.offset(&curves, outside, 1.5, mm(1.5)).unwrap();

    assert_eq!(copies.len(), 4);
    assert!(
        copies
            .iter()
            .all(|copy| sketch.line_endpoints(*copy).is_some())
    );

    assert_corners(
        &corner_positions(&sketch, &copies),
        &[(-1.5, -1.5), (31.5, -1.5), (31.5, 21.5), (-1.5, 21.5)],
    );

    let solved = solve(&sketch);

    assert_clean(&solved);

    assert_eq!(solved.solution.degrees_of_freedom(), freedom);
}

struct Stepped {
    sketch: Sketch,
    sides: Vec<EntityId>,
    copies: Vec<EntityId>,
    freedom: usize,
}

fn offset_stepped(corners: &[(f64, f64)], toward: (f64, f64)) -> Stepped {
    let Polygon {
        mut sketch, sides, ..
    } = outline_through(corners);
    let freedom = solve(&sketch).solution.degrees_of_freedom();

    let side = sketch
        .offset_chain(&sides)
        .unwrap()
        .side_of(Point2::new(toward.0, toward.1));

    let copies = sketch.offset(&sides, side, 1.5, mm(1.5)).unwrap();

    Stepped {
        sketch,
        sides,
        copies,
        freedom,
    }
}

fn assert_step_held(stepped: &Stepped, step: EntityId, corner: Point2, square_to: EntityId) {
    let Stepped {
        sketch, freedom, ..
    } = stepped;
    let solved = solve(sketch);
    let (start, end) = line_at(&solved.geometry, step);
    let (from, to) = line_at(&solved.geometry, square_to);

    assert_clean(&solved);

    assert_eq!(solved.solution.degrees_of_freedom(), *freedom);
    assert!((end - start).dot(to - from).abs() < EXACT);
    assert!((distance_to_line(&solved.geometry, corner, step) - 1.5).abs() < EXACT);
    assert_eq!(count_of(sketch, "Distance"), 2 + 6);
    assert_eq!(count_of(sketch, "Perpendicular"), 1);
}

#[test]
fn a_closing_notch_between_edges_at_different_heights_steps_down_square_beside_the_higher_corner() {
    let corners = [
        (0.0, 0.0),
        (30.0, 0.0),
        (30.0, 20.0),
        (16.0, 20.0),
        (16.0, 18.0),
        (14.0, 18.0),
        (14.0, 19.0),
        (0.0, 19.0),
    ];
    let drawn = outline_through(&corners);

    let stepped = offset_stepped(&corners, (15.0, 30.0));
    let Stepped {
        sketch,
        sides,
        copies,
        ..
    } = &stepped;
    let closed = &sides[3..=5];

    assert_eq!(copies.len(), 6);

    assert_corners(
        &corner_positions(sketch, copies),
        &[
            (-1.5, -1.5),
            (31.5, -1.5),
            (31.5, 21.5),
            (14.5, 21.5),
            (14.5, 20.5),
            (-1.5, 20.5),
        ],
    );

    assert_eq!(
        constraints_on(sketch, closed),
        constraints_on(&drawn.sketch, closed)
    );

    assert_step_held(&stepped, copies[3], Point2::new(16.0, 20.0), sides[2]);

    let mut moved = stepped.sketch.clone();

    let (_, corner) = ends(&moved, sides[2]);

    moved
        .add_constraint(Constraint::HorizontalDistance {
            from: EntityId::ORIGIN,
            to: corner,
            value: mm(20.0),
        })
        .unwrap();

    let followed = solve(&moved).geometry;
    let (top, bottom) = line_at(&followed, copies[3]);

    assert!(top.distance(Point2::new(18.5, 21.5)) < EXACT, "{top}");
    assert!(bottom.distance(Point2::new(18.5, 20.5)) < EXACT, "{bottom}");
}

#[test]
fn a_mirrored_notch_steps_up_square_beside_the_higher_corner_either_way_round() {
    let mirrored = [
        (0.0, 0.0),
        (30.0, 0.0),
        (30.0, 19.0),
        (16.0, 19.0),
        (16.0, 18.0),
        (14.0, 18.0),
        (14.0, 20.0),
        (0.0, 20.0),
    ];
    let expected = [
        (-1.5, -1.5),
        (31.5, -1.5),
        (31.5, 20.5),
        (15.5, 20.5),
        (15.5, 21.5),
        (-1.5, 21.5),
    ];

    let stepped = offset_stepped(&mirrored, (15.0, 30.0));

    assert_eq!(stepped.copies.len(), 6);

    assert_corners(
        &corner_positions(&stepped.sketch, &stepped.copies),
        &expected,
    );
    assert_step_held(
        &stepped,
        stepped.copies[3],
        Point2::new(14.0, 20.0),
        stepped.sides[6],
    );

    let clockwise: Vec<(f64, f64)> = mirrored
        .iter()
        .rev()
        .copied()
        .cycle()
        .skip(7)
        .take(8)
        .collect();
    let stepped = offset_stepped(&clockwise, (15.0, 30.0));
    let step = stepped
        .copies
        .iter()
        .copied()
        .find(|copy| {
            let (start, end) = line_at(&stepped.sketch, *copy);
            (start.x - 15.5).abs() < EXACT && (end.x - 15.5).abs() < EXACT
        })
        .unwrap();
    let ends: Vec<Point2> = stepped
        .copies
        .iter()
        .flat_map(|copy| {
            let (start, end) = line_at(&stepped.sketch, *copy);
            [start, end]
        })
        .collect();

    assert_eq!(stepped.copies.len(), 6);
    assert!(expected.iter().all(|(x, y)| {
        ends.iter()
            .any(|end| end.distance(Point2::new(*x, *y)) < EXACT)
    }));

    assert_step_held(&stepped, step, Point2::new(14.0, 20.0), stepped.sides[1]);
}

#[test]
fn an_inward_offset_closing_a_tab_between_edges_at_different_heights_steps_beside_its_corner() {
    let stepped = offset_stepped(
        &[
            (0.0, 0.0),
            (30.0, 0.0),
            (30.0, 20.0),
            (16.0, 20.0),
            (16.0, 22.0),
            (14.0, 22.0),
            (14.0, 21.0),
            (0.0, 21.0),
        ],
        (15.0, 10.0),
    );

    assert_eq!(stepped.copies.len(), 6);

    assert_corners(
        &corner_positions(&stepped.sketch, &stepped.copies),
        &[
            (1.5, 1.5),
            (28.5, 1.5),
            (28.5, 18.5),
            (14.5, 18.5),
            (14.5, 19.5),
            (1.5, 19.5),
        ],
    );
    assert_step_held(
        &stepped,
        stepped.copies[3],
        Point2::new(16.0, 20.0),
        stepped.sides[2],
    );

    let stepped = offset_stepped(
        &[
            (0.0, 0.0),
            (30.0, 0.0),
            (30.0, 21.0),
            (16.0, 21.0),
            (16.0, 22.0),
            (14.0, 22.0),
            (14.0, 20.0),
            (0.0, 20.0),
        ],
        (15.0, 10.0),
    );

    assert_eq!(stepped.copies.len(), 6);

    assert_corners(
        &corner_positions(&stepped.sketch, &stepped.copies),
        &[
            (1.5, 1.5),
            (28.5, 1.5),
            (28.5, 19.5),
            (15.5, 19.5),
            (15.5, 18.5),
            (1.5, 18.5),
        ],
    );
    assert_step_held(
        &stepped,
        stepped.copies[3],
        Point2::new(14.0, 20.0),
        stepped.sides[6],
    );
}

fn distance_to_spline(sketch: &Sketch, spline: EntityId, point: Point2) -> f64 {
    let curve = sketch.spline(spline).unwrap();
    (0..=4000)
        .map(|index| curve.point_at(f64::from(index) / 4000.0).distance(point))
        .fold(f64::INFINITY, f64::min)
}

fn assert_spline_beside_spline(sketch: &Sketch, copy: EntityId, original: EntityId, distance: f64) {
    let curve = sketch.spline(copy).unwrap();

    for index in 0..=100 {
        let point = curve.point_at(f64::from(index) / 100.0);
        let gap = distance_to_spline(sketch, original, point);

        assert!((gap - distance).abs() < 2e-3, "{gap} at {point}");
    }
}

fn arch(sketch: &mut Sketch) -> EntityId {
    sketch.add_spline_of(
        &[
            Point2::new(0.0, 0.0),
            Point2::new(10.0, 12.0),
            Point2::new(25.0, 14.0),
            Point2::new(40.0, 4.0),
            Point2::new(50.0, 0.0),
        ],
        SplineKind::fit(false),
    )
}

#[test]
fn an_open_spline_is_offset_to_either_side_as_a_fit_point_spline_within_tolerance() {
    let mut sketch = Sketch::new(Plane::XY);

    let spline = arch(&mut sketch);
    let chain = sketch.offset_chain(&[spline]).unwrap();

    assert!(!chain.follows());
    assert!(!chain.is_closed());
    assert_eq!(chain.default_side(), Side::Left);
    assert_eq!(chain.side_of(Point2::new(25.0, 30.0)), Side::Left);
    assert_eq!(chain.side_of(Point2::new(25.0, 2.0)), Side::Right);

    for (side, distance) in [(Side::Left, 2.0), (Side::Right, 1.5)] {
        let mut copy = sketch.clone();

        let freedom = solve(&copy).solution.degrees_of_freedom();

        let made = copy
            .offset(&[spline], side, distance, mm(distance))
            .unwrap();

        let [offset] = made.as_slice() else {
            panic!("expected one spline, found {made:?}");
        };

        assert!(matches!(
            copy.entity(*offset),
            Some(Entity::Spline { kind, .. }) if !kind.is_closed()
        ));

        assert_spline_beside_spline(&copy, *offset, spline, distance);
        assert_clean(&solve(&copy));

        assert!(solve(&copy).solution.degrees_of_freedom() > freedom);
    }
}

#[test]
fn a_spline_whose_control_points_all_lie_on_one_point_has_no_length_to_offset() {
    let mut sketch = Sketch::new(Plane::XY);

    let point = sketch.add_point(Point2::new(-12.0, -12.0));
    let spline = sketch
        .add_entity(Entity::Spline {
            points: vec![point, point],
            kind: SplineKind::Control { closed: false },
        })
        .unwrap();
    let before = sketch.clone();

    let refused = sketch
        .offset(&[spline], Side::Left, 2.0, mm(2.0))
        .unwrap_err();

    assert!(matches!(refused, OffsetError::NoLength { entity, .. } if entity == spline));
    assert_eq!(sketch, before);
}

#[test]
fn a_closed_spline_is_offset_as_a_closed_spline_and_a_tight_bend_refuses() {
    let mut sketch = Sketch::new(Plane::XY);

    let spline = sketch.add_spline_of(
        &[
            Point2::new(0.0, 0.0),
            Point2::new(20.0, -4.0),
            Point2::new(30.0, 10.0),
            Point2::new(10.0, 20.0),
            Point2::new(-5.0, 10.0),
        ],
        SplineKind::fit(true),
    );
    let chain = sketch.offset_chain(&[spline]).unwrap();

    assert!(chain.is_closed());

    let outside = chain.side_of(Point2::new(60.0, 60.0));
    let inside = outside.other();

    let made = sketch.offset(&[spline], outside, 3.0, mm(3.0)).unwrap();

    let [offset] = made.as_slice() else {
        panic!("expected one spline, found {made:?}");
    };

    assert!(matches!(
        sketch.entity(*offset),
        Some(Entity::Spline { kind, .. }) if kind.is_closed()
    ));

    assert_spline_beside_spline(&sketch, *offset, spline, 3.0);

    let before = sketch.clone();
    let refused = sketch.offset(&[spline], inside, 12.0, mm(12.0));

    assert!(
        matches!(
            refused,
            Err(OffsetError::Collapses { .. } | OffsetError::CrossesItself)
        ),
        "{refused:?}"
    );
    assert_eq!(sketch, before);
}

#[test]
fn a_spline_beside_other_chains_is_offset_with_them_but_not_when_it_touches_one() {
    let mut sketch = Sketch::new(Plane::XY);

    let spline = arch(&mut sketch);
    let line = sketch.add_line(Point2::new(0.0, -10.0), Point2::new(50.0, -10.0));
    let touching = sketch.add_line(Point2::new(50.0, 0.0), Point2::new(60.0, 0.0));
    let spline_end = match sketch.entity(spline) {
        Some(Entity::Spline { points, .. }) => points[4],
        other => panic!("expected a spline, found {other:?}"),
    };
    let (touch_start, _) = ends(&sketch, touching);

    let chains = sketch.offset_chains(&[spline, line]).unwrap();

    assert_eq!(chains.len(), 2);

    sketch
        .add_constraint(Constraint::Coincident(spline_end, touch_start))
        .unwrap();

    let refused = sketch.offset_chains(&[spline, touching]).unwrap_err();

    assert!(matches!(refused, OffsetError::NotInChain { entity, .. } if entity == spline));
    assert!(
        refused
            .to_string()
            .contains("beside curves it does not touch")
    );
}

#[test]
fn a_spline_that_would_cross_itself_when_offset_is_refused() {
    let mut sketch = Sketch::new(Plane::XY);

    let spline = sketch.add_spline_of(
        &[
            Point2::new(0.0, 0.0),
            Point2::new(10.0, 1.0),
            Point2::new(20.0, 0.0),
            Point2::new(10.0, -0.5),
            Point2::new(0.0, 0.5),
        ],
        SplineKind::fit(false),
    );
    let chain = sketch.offset_chain(&[spline]).unwrap();

    let refused = [Side::Left, Side::Right]
        .into_iter()
        .map(|side| chain.outline(side, 3.0))
        .find(Result::is_err);

    assert!(refused.is_some());
}

#[test]
fn several_chains_are_offset_in_one_step_each_to_its_own_side_keeping_every_freedom() {
    let mut sketch = Sketch::new(Plane::XY);

    let path = bent_path(&mut sketch);
    let circle = sketch.add_circle(Point2::new(-30.0, 0.0), 5.0);
    let lone = sketch.add_line(Point2::new(60.0, 0.0), Point2::new(60.0, 20.0));
    let spline = sketch.add_spline_of(
        &[
            Point2::new(70.0, 0.0),
            Point2::new(80.0, 10.0),
            Point2::new(90.0, 0.0),
        ],
        SplineKind::fit(false),
    );
    let freedom = solve(&sketch).solution.degrees_of_freedom();

    let curves: Vec<EntityId> = path.iter().copied().chain([circle, lone, spline]).collect();

    let chains = sketch.offset_chains(&curves).unwrap();

    assert_eq!(chains.len(), 4);

    let made = sketch
        .offset_each(&curves, 2.0, mm(2.0), |chain| chain.default_side())
        .unwrap();

    assert_eq!(made.len(), 4 + 1 + 1 + 1);

    let solved = solve(&sketch);

    assert_clean(&solved);

    let fitted = made
        .iter()
        .find_map(|copy| match sketch.entity(*copy) {
            Some(Entity::Spline { points, .. }) => Some(points.len()),
            _ => None,
        })
        .unwrap();

    assert_eq!(solved.solution.degrees_of_freedom(), freedom + 2 * fitted);

    let copy = made
        .iter()
        .find(|copy| {
            matches!(sketch.entity(**copy), Some(Entity::Line { .. }))
                && distance_to_line(&sketch, line_at(&sketch, **copy).0, lone) > 1.0
        })
        .copied();

    assert!(copy.is_some());
}

#[test]
fn offsetting_several_chains_that_fail_leaves_the_sketch_as_it_was() {
    let mut sketch = Sketch::new(Plane::XY);

    let line = sketch.add_line(Point2::ZERO, Point2::new(10.0, 0.0));
    let circle = sketch.add_circle(Point2::new(30.0, 0.0), 3.0);
    let inside = sketch
        .offset_chain(&[circle])
        .unwrap()
        .side_of(Point2::new(30.0, 0.0));
    let before = sketch.clone();

    let refused = sketch.offset_each(&[line, circle], 4.0, mm(4.0), |chain| {
        if chain.is_closed() {
            inside
        } else {
            Side::Left
        }
    });

    assert!(matches!(refused, Err(OffsetError::Collapses { .. })));
    assert_eq!(sketch, before);
}

#[test]
fn the_free_ends_of_an_open_chain_stay_on_the_normals_of_its_ends() {
    let mut sketch = Sketch::new(Plane::XY);

    let path = bent_path(&mut sketch);
    let freedom = solve(&sketch).solution.degrees_of_freedom();
    let chain = sketch.offset_chain(&path).unwrap();
    let side = chain.side_of(Point2::new(10.0, 10.0));

    let copies = sketch.offset(&path, side, 3.0, mm(3.0)).unwrap();

    let solved = solve(&sketch);

    assert_clean(&solved);

    assert_eq!(solved.solution.degrees_of_freedom(), freedom);

    let first = &copies[0];
    let last = &copies[copies.len() - 1];
    let (first_start, _) = line_at(&sketch, *first);
    let (_, last_end) = line_at(&sketch, *last);

    assert!(first_start.x.abs() < EXACT, "{first_start}");
    assert!((first_start.y.abs() - 3.0).abs() < EXACT, "{first_start}");

    let (original_start, original_end) = line_at(&sketch, path[3]);

    let direction = (original_end - original_start).normalize();

    assert!(
        (last_end - original_end).normalize().dot(direction).abs() < EXACT,
        "{last_end}"
    );
    assert!((last_end.distance(original_end) - 3.0).abs() < EXACT);
}

#[test]
fn an_open_chain_ending_in_an_arc_holds_that_end_on_the_arcs_radius() {
    let mut sketch = Sketch::new(Plane::XY);

    let line = sketch.add_line(Point2::new(-20.0, 0.0), Point2::new(0.0, 0.0));
    let arc = sketch.add_arc(
        Point2::new(0.0, 10.0),
        Point2::new(0.0, 0.0),
        Point2::new(10.0, 10.0),
    );
    let (_, line_end) = ends(&sketch, line);
    let (arc_start, arc_end) = ends(&sketch, arc);

    sketch
        .add_constraint(Constraint::Coincident(line_end, arc_start))
        .unwrap();
    sketch
        .add_constraint(Constraint::Tangent(line, arc))
        .unwrap();

    let freedom = solve(&sketch).solution.degrees_of_freedom();
    let outside = sketch
        .offset_chain(&[line, arc])
        .unwrap()
        .side_of(Point2::new(20.0, 0.0));

    let copies = sketch.offset(&[line, arc], outside, 2.0, mm(2.0)).unwrap();

    let solved = solve(&sketch);

    assert_clean(&solved);

    assert_eq!(solved.solution.degrees_of_freedom(), freedom);

    let copy_end = match sketch.entity(copies[1]) {
        Some(Entity::Arc { end, .. }) => *end,
        other => panic!("expected an arc, found {other:?}"),
    };
    let found = solved.geometry.point(copy_end).unwrap();
    let source = solved.geometry.point(arc_end).unwrap();

    assert!(
        (found.distance(Point2::new(10.0, 10.0)) - 2.0).abs() < EXACT,
        "{found}"
    );
    assert!(found.distance(source) > 1.9);

    let center = Point2::new(0.0, 10.0);

    assert!((source - center).normalize().perp_dot(found - center).abs() < EXACT);
}

fn closed_control_spline(sketch: &mut Sketch, points: &[(f64, f64)]) -> EntityId {
    let points: Vec<Point2> = points.iter().map(|(x, y)| Point2::new(*x, *y)).collect();
    sketch.add_spline_of(&points, SplineKind::Control { closed: true })
}

fn fit_points(sketch: &Sketch, spline: EntityId) -> usize {
    match sketch.entity(spline) {
        Some(Entity::Spline { points, .. }) => points.len(),
        other => panic!("expected a spline, found {other:?}"),
    }
}

fn wavy_ring(sketch: &mut Sketch, count: usize) -> EntityId {
    let points: Vec<Point2> = (0..count)
        .map(|index| {
            let turn = index as f64 / count as f64 * std::f64::consts::TAU;
            let radius = 40.0 + 0.4 * (turn * 12.0).sin();
            Point2::new(radius * turn.cos(), radius * turn.sin())
        })
        .collect();
    sketch.add_spline_of(&points, SplineKind::fit(true))
}

#[test]
fn a_closed_spline_with_repeated_points_offsets_and_offsets_again_in_well_under_a_frame_of_work() {
    let mut sketch = Sketch::new(Plane::XY);

    let spline = closed_control_spline(
        &mut sketch,
        &[
            (0.0, 0.0),
            (0.0, 0.0),
            (10.0, 0.0),
            (10.0, 10.0),
            (10.0, 10.0),
        ],
    );

    let (made, once) =
        tally::measure(|| sketch.offset(&[spline], Side::Right, 1.0, mm(1.0)).unwrap());
    let [first] = made.as_slice() else {
        panic!("expected one spline, found {made:?}");
    };
    let first = *first;

    let (made, twice) =
        tally::measure(|| sketch.offset(&[first], Side::Right, 1.0, mm(1.0)).unwrap());
    let [second] = made.as_slice() else {
        panic!("expected one spline, found {made:?}");
    };

    assert_eq!(fit_points(&sketch, first), 256);
    assert_eq!(fit_points(&sketch, *second), 512);
    assert!(once < FRAME_OF_WORK / 3, "{once} units to offset once");
    assert!(twice < FRAME_OF_WORK / 3, "{twice} units to offset again");

    assert_spline_beside_spline(&sketch, first, spline, 1.0);
    assert_spline_beside_spline(&sketch, *second, first, 1.0);
}

#[test]
fn a_closed_spline_folded_back_along_a_line_is_refused_in_well_under_a_frame_of_work() {
    let mut sketch = Sketch::new(Plane::XY);

    let folded = closed_control_spline(
        &mut sketch,
        &[(0.0, 0.0), (10.0, 0.0), (0.0, 0.0), (10.0, 0.0)],
    );
    let before = sketch.clone();

    for side in [Side::Left, Side::Right] {
        let (refused, work) =
            tally::measure(|| sketch.offset(&[folded], side, 1.0, mm(1.0)).unwrap_err());

        assert_eq!(refused, OffsetError::CrossesItself);
        assert!(work < FRAME_OF_WORK / 3, "{work} units to refuse");
        assert_eq!(sketch, before);
    }
}

#[test]
fn a_spline_ending_on_one_point_four_times_is_refused_in_well_under_a_frame_of_work() {
    let mut sketch = Sketch::new(Plane::XY);

    let spline = sketch.add_spline_of(
        &[
            Point2::new(-8.5, -3.5),
            Point2::new(-7.500001, 11.49998),
            Point2::new(-7.500001, 11.49998),
            Point2::new(-7.500001, 11.49998),
            Point2::new(-7.500001, 11.49998),
        ],
        SplineKind::Fit {
            closed: false,
            spacing: FitSpacing::Even,
        },
    );
    let before = sketch.clone();

    let (both, both_work) = tally::measure(|| {
        sketch
            .offset_both_sides(&[spline], 11.5, mm(11.5), Caps::Flat)
            .unwrap_err()
    });

    assert_eq!(both, OffsetError::CrossesItself);
    assert!(
        both_work < FRAME_OF_WORK / 3,
        "{both_work} units to refuse both sides"
    );
    assert_eq!(sketch, before);

    for (side, distance) in [(Side::Left, 7.5), (Side::Right, 2.5)] {
        let (refused, work) = tally::measure(|| {
            sketch
                .offset(&[spline], side, distance, mm(distance))
                .unwrap_err()
        });

        assert_eq!(refused, OffsetError::CrossesItself);
        assert!(work < FRAME_OF_WORK / 3, "{work} units to refuse");
        assert_eq!(sketch, before);
    }
}

#[test]
fn offsetting_a_spline_of_sixteen_times_the_control_points_takes_no_more_work() {
    let work = |count: usize| {
        let mut sketch = Sketch::new(Plane::XY);

        let ring = wavy_ring(&mut sketch, count);
        let chain = sketch.offset_chain(&[ring]).unwrap();
        let outside = chain.side_of(Point2::new(100.0, 0.0));

        let (outline, work) = tally::measure(|| chain.outline(outside, 0.5));

        assert!(outline.is_ok(), "{outline:?}");
        work
    };

    let (few, many) = (work(128), work(2_048));

    assert!(
        many <= few + few / 4,
        "{many} units for 2,048 control points against {few} for 128"
    );
    assert!(many < FRAME_OF_WORK / 3, "{many} units");
}
