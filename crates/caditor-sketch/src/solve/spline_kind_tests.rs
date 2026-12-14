use std::f64::consts::TAU;

use caditor_expression::{EvalError, Expression, ParameterId, Quantity, Unit};
use caditor_geometry::{Plane, Point2, Vector2};

use crate::{
    BSpline, Constraint, Drag, Entity, EntityId, EntityState, FitSpacing, Sketch, SketchError,
    Solved, SplineKind,
};

const EXACT: f64 = 1e-7;
const MICROMETRE: f64 = 1e-3;
const NUDGED_INPUTS: u64 = 64;

fn no_parameters(_: ParameterId) -> Result<Quantity, EvalError> {
    Ok(Quantity::plain(0.0))
}

fn solve(sketch: &Sketch) -> Result<Solved, SketchError> {
    sketch.solve(&no_parameters, &|| false)
}

fn points_of(sketch: &Sketch, spline: EntityId) -> Vec<EntityId> {
    match sketch.entity(spline) {
        Some(Entity::Spline { points, .. }) => points.clone(),
        other => panic!("expected a spline, found {other:?}"),
    }
}

fn fit_points() -> Vec<Point2> {
    vec![
        Point2::new(0.0, 0.0),
        Point2::new(10.0, 6.0),
        Point2::new(25.0, -3.0),
        Point2::new(32.0, 8.0),
        Point2::new(45.0, 2.0),
    ]
}

fn passes_through(sketch: &Sketch, spline: EntityId) -> bool {
    points_of(sketch, spline).iter().all(|point| {
        let at = sketch.point(*point).unwrap();
        sketch.closest_on_curve(spline, at).unwrap().distance(at) < 1e-6
    })
}

#[test]
fn a_fit_point_spline_passes_its_points_and_frees_two_per_point() {
    let mut sketch = Sketch::new(Plane::XY);

    let spline = sketch.add_spline_of(&fit_points(), SplineKind::fit(false));

    let solved = solve(&sketch).unwrap();

    assert_eq!(solved.solution.degrees_of_freedom(), 10);
    assert!(passes_through(&solved.geometry, spline));
    for (point, expected) in points_of(&sketch, spline).iter().zip(fit_points()) {
        assert!(solved.geometry.point(*point).unwrap().distance(expected) < EXACT);
    }
}

#[test]
fn fixing_every_fit_point_constrains_the_spline_fully() {
    let mut sketch = Sketch::new(Plane::XY);

    let spline = sketch.add_spline_of(&fit_points(), SplineKind::fit(true));

    for point in points_of(&sketch, spline) {
        let at = sketch.point(point).unwrap();

        sketch
            .add_constraint(Constraint::Fix { point, at })
            .unwrap();
    }

    let solved = solve(&sketch).unwrap();

    assert_eq!(solved.solution.degrees_of_freedom(), 0);
    assert_eq!(
        solved.solution.entity_state(spline),
        Some(EntityState::FullyConstrained)
    );
    assert!(passes_through(&solved.geometry, spline));
}

#[test]
fn dragging_a_fit_point_keeps_the_curve_through_all_of_them() {
    let mut sketch = Sketch::new(Plane::XY);

    let spline = sketch.add_spline_of(&fit_points(), SplineKind::fit(false));
    let points = points_of(&sketch, spline);
    let to = Point2::new(24.0, 12.0);

    let solved = sketch
        .solve_dragging(
            &no_parameters,
            &|| false,
            &[Drag::Point {
                point: points[2],
                to,
            }],
        )
        .unwrap();

    assert!(solved.geometry.point(points[2]).unwrap().distance(to) < 1e-6);
    assert!(passes_through(&solved.geometry, spline));
}

#[test]
fn a_point_dimensioned_on_a_closed_fit_spline_holds() {
    let mut sketch = Sketch::new(Plane::XY);

    let spline = sketch.add_spline_of(&fit_points(), SplineKind::fit(true));
    let points = points_of(&sketch, spline);

    sketch
        .add_constraint(Constraint::Distance {
            from: points[0],
            to: points[3],
            value: Expression::Measure(40.0, Unit::Millimetre),
        })
        .unwrap();

    let solved = solve(&sketch).unwrap();
    let (first, fourth) = (
        solved.geometry.point(points[0]).unwrap(),
        solved.geometry.point(points[3]).unwrap(),
    );

    assert!((first.distance(fourth) - 40.0).abs() < EXACT);
    assert!(passes_through(&solved.geometry, spline));
    assert_eq!(solved.solution.degrees_of_freedom(), 9);
}

#[test]
fn a_closed_control_spline_closes_smoothly() {
    let mut sketch = Sketch::new(Plane::XY);

    let spline = sketch.add_spline_of(&fit_points(), SplineKind::Control { closed: true });

    let solved = solve(&sketch).unwrap();
    let curve = solved.geometry.spline(spline).unwrap();
    let [start_tangent, _] = curve.derivatives(0.0);
    let [end_tangent, _] = curve.derivatives(1.0);

    assert_eq!(solved.solution.degrees_of_freedom(), 10);
    assert!(curve.point_at(0.0).distance(curve.point_at(1.0)) < EXACT);
    assert!(start_tangent.distance(end_tangent) < 1e-6 * start_tangent.length());
    assert!(
        solved
            .geometry
            .entity(spline)
            .unwrap()
            .spline_ends()
            .is_none()
    );
}

#[test]
fn a_line_tangent_to_a_conic_end_follows_its_apex() {
    let mut sketch = Sketch::new(Plane::XY);

    let conic = sketch.add_spline_of(
        &[
            Point2::new(0.0, 0.0),
            Point2::new(10.0, 10.0),
            Point2::new(20.0, 0.0),
        ],
        SplineKind::Conic { rho: 0.7 },
    );
    let [start, apex, _] = points_of(&sketch, conic)[..] else {
        panic!("a conic has three points");
    };
    let line = sketch.add_line(Point2::new(-10.0, -8.0), Point2::new(0.0, 0.0));
    let Some(&Entity::Line { start: away, end }) = sketch.entity(line) else {
        panic!("a line has two ends");
    };

    sketch
        .add_constraint(Constraint::Coincident(end, start))
        .unwrap();
    sketch
        .add_constraint(Constraint::Tangent(line, conic))
        .unwrap();

    let solved = solve(&sketch).unwrap();
    let geometry = &solved.geometry;
    let leg = geometry.point(apex).unwrap() - geometry.point(start).unwrap();
    let along = geometry.point(start).unwrap() - geometry.point(away).unwrap();

    assert!(leg.perp_dot(along).abs() < 1e-6 * leg.length() * along.length());
}

#[test]
fn a_conic_passes_its_shoulder_at_rho_of_the_way_to_its_apex() {
    let (start, apex, end) = (
        Point2::new(0.0, 0.0),
        Point2::new(10.0, 10.0),
        Point2::new(20.0, 0.0),
    );

    for rho in [0.2, 0.5, 0.8] {
        let mut sketch = Sketch::new(Plane::XY);

        let conic = sketch.add_spline_of(&[start, apex, end], SplineKind::Conic { rho });
        let curve = sketch.spline(conic).unwrap();
        let middle = start.lerp(end, 0.5);

        assert!(curve.point_at(0.5).distance(middle.lerp(apex, rho)) < EXACT);
        assert!(curve.point_at(0.0).distance(start) < EXACT);
        assert!(curve.point_at(1.0).distance(end) < EXACT);
    }

    let mut sketch = Sketch::new(Plane::XY);

    let start = sketch.add_point(start);
    let apex = sketch.add_point(apex);
    let end = sketch.add_point(end);

    assert_eq!(
        sketch.insert_entity(
            EntityId::from_raw(100),
            Entity::Spline {
                points: vec![start, apex, end],
                kind: SplineKind::Conic { rho: 1.5 },
            },
        ),
        Err(SketchError::InvalidRho)
    );
    assert_eq!(
        sketch.insert_entity(
            EntityId::from_raw(100),
            Entity::Spline {
                points: vec![start, end],
                kind: SplineKind::Control { closed: true },
            },
        ),
        Err(SketchError::TooFewClosedPoints)
    );
}

#[test]
fn a_rho_dimension_drives_the_conic_without_taking_a_degree_of_freedom() {
    let (start, apex, end) = (
        Point2::new(0.0, 0.0),
        Point2::new(10.0, 10.0),
        Point2::new(20.0, 0.0),
    );
    let mut sketch = Sketch::new(Plane::XY);

    let conic = sketch.add_spline_of(&[start, apex, end], SplineKind::Conic { rho: 0.7 });
    let rho = |value: f64| Constraint::Rho {
        conic,
        value: Expression::Number(value),
    };

    assert!(matches!(
        sketch.add_constraint(rho(1.5)),
        Err(SketchError::DimensionValue { .. })
    ));

    sketch.add_constraint(rho(0.3)).unwrap();

    let solved = solve(&sketch).unwrap();
    let shoulder = start.lerp(end, 0.5).lerp(apex, 0.3);

    assert_eq!(solved.solution.degrees_of_freedom(), 6);
    assert!(
        solved
            .geometry
            .spline(conic)
            .unwrap()
            .point_at(0.5)
            .distance(shoulder)
            < EXACT
    );
    assert_eq!(solved.geometry.measured(&rho(0.3)), Some(0.3));
}

fn uneven_points() -> Vec<Point2> {
    vec![
        Point2::new(0.0, 0.0),
        Point2::new(2.0, 3.0),
        Point2::new(4.0, 0.0),
        Point2::new(40.0, 6.0),
        Point2::new(43.0, 2.0),
    ]
}

#[test]
fn an_evenly_spaced_fit_spline_keeps_the_shape_it_was_stored_with() {
    let mut sketch = Sketch::new(Plane::XY);

    let open = sketch.add_spline_of(
        &uneven_points(),
        SplineKind::Fit {
            closed: false,
            spacing: FitSpacing::Even,
        },
    );
    let closed = sketch.add_spline_of(
        &uneven_points(),
        SplineKind::Fit {
            closed: true,
            spacing: FitSpacing::Even,
        },
    );

    let solved = solve(&sketch).unwrap();

    assert_eq!(
        solved.geometry.spline(open),
        BSpline::interpolate(&uneven_points())
    );
    assert_eq!(
        solved.geometry.spline(closed),
        BSpline::interpolate_closed(&uneven_points())
    );
    assert_ne!(
        sketch.spline(open),
        SplineKind::fit(false).curve(&uneven_points())
    );
}

#[test]
fn a_point_on_a_centripetal_spline_stays_on_the_curve_as_its_fit_points_move() {
    for closed in [false, true] {
        let mut sketch = Sketch::new(Plane::XY);

        let spline = sketch.add_spline_of(&uneven_points(), SplineKind::fit(closed));
        let points = points_of(&sketch, spline);
        let on = sketch.spline(spline).unwrap().point_at(0.3);
        let point = sketch.add_point(on);

        sketch
            .add_constraint(Constraint::Coincident(point, spline))
            .unwrap();
        sketch
            .add_constraint(Constraint::Distance {
                from: points[0],
                to: points[4],
                value: Expression::Measure(60.0, Unit::Millimetre),
            })
            .unwrap();

        let solved = solve(&sketch).unwrap();
        let geometry = &solved.geometry;
        let at = geometry.point(point).unwrap();
        let (first, last) = (
            geometry.point(points[0]).unwrap(),
            geometry.point(points[4]).unwrap(),
        );

        assert!(
            (first.distance(last) - 60.0).abs() < EXACT,
            "{closed} {}",
            first.distance(last)
        );
        assert!(
            geometry.closest_on_curve(spline, at).unwrap().distance(at) < 1e-7,
            "{closed} {}",
            geometry.closest_on_curve(spline, at).unwrap().distance(at)
        );
        assert!(passes_through(geometry, spline), "{closed}");
    }
}

#[test]
fn a_point_held_on_a_closed_spline_moves_across_its_seam() {
    for kind in [SplineKind::Control { closed: true }, SplineKind::fit(true)] {
        let mut sketch = Sketch::new(Plane::XY);
        let ring: Vec<Point2> = (0..6)
            .map(|step| Point2::from_angle(f64::from(step) * TAU / 6.0) * 20.0)
            .collect();

        let spline = sketch.add_spline_of(&ring, kind.clone());

        for point in points_of(&sketch, spline) {
            let at = sketch.point(point).unwrap();

            sketch
                .add_constraint(Constraint::Fix { point, at })
                .unwrap();
        }

        let curve = sketch.spline(spline).unwrap();
        let point = sketch.add_point(curve.point_at(0.97));

        sketch
            .add_constraint(Constraint::Coincident(point, spline))
            .unwrap();

        let to = curve.point_at(0.03);

        let solved = sketch
            .solve_dragging(&no_parameters, &|| false, &[Drag::Point { point, to }])
            .unwrap();

        assert!(
            solved.geometry.point(point).unwrap().distance(to) < 1e-6,
            "{kind:?}"
        );
    }
}

#[test]
fn a_point_on_a_spline_with_knots_of_its_own_stays_on_the_curve_as_its_points_move() {
    let mut sketch = Sketch::new(Plane::XY);
    let wave: Vec<Point2> = (0..7)
        .map(|index| Point2::new(index as f64 * 10.0, if index % 2 == 0 { 0.0 } else { 12.0 }))
        .collect();

    let spline = sketch.add_spline(&wave);

    for parameter in [0.2, 0.55] {
        let near = sketch.spline(spline).unwrap().point_at(parameter);

        sketch.insert_control_point(spline, Some(near)).unwrap();
    }

    let points = points_of(&sketch, spline);
    let on = sketch.spline(spline).unwrap().point_at(0.45);
    let point = sketch.add_point(on);

    sketch
        .add_constraint(Constraint::Coincident(point, spline))
        .unwrap();
    sketch
        .add_constraint(Constraint::Distance {
            from: points[0],
            to: points[8],
            value: Expression::Measure(70.0, Unit::Millimetre),
        })
        .unwrap();

    let solved = solve(&sketch).unwrap();
    let geometry = &solved.geometry;
    let at = geometry.point(point).unwrap();
    let (first, last) = (
        geometry.point(points[0]).unwrap(),
        geometry.point(points[8]).unwrap(),
    );

    assert!(matches!(
        sketch.entity(spline).and_then(Entity::spline_kind),
        Some(SplineKind::Knotted { .. })
    ));
    assert!((first.distance(last) - 70.0).abs() < EXACT);
    assert!(geometry.closest_on_curve(spline, at).unwrap().distance(at) < 1e-7);
}

fn shift_between(first: &Sketch, second: &Sketch) -> f64 {
    first
        .entities()
        .zip(second.entities())
        .filter_map(|((_, own), (_, theirs))| match (own, theirs) {
            (Entity::Point(own), Entity::Point(theirs)) => Some(own.distance(*theirs)),
            _ => None,
        })
        .fold(0.0, f64::max)
}

fn closed_spline_held_from_a_line(degree: Option<usize>) -> (Sketch, Constraint) {
    let mut sketch = Sketch::new(Plane::XY);

    let spline = sketch.add_spline_of(
        &[
            Point2::new(-5.00002, 9.0),
            Point2::new(4.0, 11.5),
            Point2::new(-12.0, -7.4999),
            Point2::new(2.000001, 10.49998),
        ],
        SplineKind::Control { closed: true },
    );
    let anchor = points_of(&sketch, spline)[0];

    sketch
        .add_constraint(Constraint::Fix {
            point: anchor,
            at: Point2::new(5.499999, -2.0),
        })
        .unwrap();

    let corners: Vec<EntityId> = [
        Point2::new(7.000001, 0.5),
        Point2::new(17.0, 0.5),
        Point2::new(17.0, 2.5),
        Point2::new(7.000001, 2.5),
    ]
    .into_iter()
    .map(|corner| sketch.add_point(corner))
    .collect();
    let sides: Vec<EntityId> = (0..corners.len())
        .map(|index| {
            let start = corners[index];
            let end = corners[(index + 1) % corners.len()];
            let line = EntityId::from_raw(sketch.next_id());

            sketch
                .insert_entity(line, Entity::Line { start, end })
                .unwrap();
            line
        })
        .collect();
    let line = sides[3];

    sketch
        .add_constraint(Constraint::Coincident(
            corners[2],
            points_of(&sketch, spline)[1],
        ))
        .unwrap();

    let gap = sketch
        .add_constraint(Constraint::Distance {
            from: spline,
            to: line,
            value: Expression::Measure(8.5001, Unit::Millimetre),
        })
        .unwrap();
    let constraint = sketch.constraint(gap).unwrap().clone();

    if let Some(degree) = degree {
        sketch.set_spline_degree(spline, degree).unwrap();
    }
    (sketch, constraint)
}

fn held_gap_stays_when_solved_again(sketch: &Sketch, constraint: &Constraint, largest: f64) {
    let solved = solve(sketch).unwrap();
    let again = solved
        .geometry
        .solve_from(&no_parameters, &|| false, &[], Some(&solved.memo))
        .unwrap();

    assert!((solved.geometry.measured(constraint).unwrap() - 8.5001).abs() < 1e-5);
    assert!(shift_between(&solved.geometry, &again.geometry) < largest);
}

#[test]
fn a_dimensioned_gap_from_a_closed_spline_to_a_line_is_the_one_measured_and_stays_when_solved_again()
 {
    let (sketch, constraint) = closed_spline_held_from_a_line(None);

    held_gap_stays_when_solved_again(&sketch, &constraint, 1e-5);
}

#[test]
fn a_gap_from_a_closed_polygon_spline_to_a_line_it_crosses_stays_when_solved_again() {
    let (sketch, constraint) = closed_spline_held_from_a_line(Some(1));

    held_gap_stays_when_solved_again(&sketch, &constraint, MICROMETRE);
}

type AddedEntity = fn(&mut Sketch) -> EntityId;

fn polygon_kinds() -> [SplineKind; 3] {
    [
        SplineKind::Graded {
            degree: 1,
            spans: vec![0.25; 4],
            closed: true,
        },
        SplineKind::Graded {
            degree: 1,
            spans: vec![1.0, 2.0, 3.0, 5.0],
            closed: true,
        },
        SplineKind::Graded {
            degree: 1,
            spans: vec![1.0, 4.0, 2.0],
            closed: false,
        },
    ]
}

fn polygon_corners() -> [Point2; 4] {
    [
        Point2::new(10.0, 5.0),
        Point2::new(12.0, 15.0),
        Point2::new(0.0, 14.0),
        Point2::new(0.0, 5.0),
    ]
}

fn polygon_of(kind: SplineKind) -> (Sketch, EntityId) {
    let mut sketch = Sketch::new(Plane::XY);

    let points = polygon_corners()
        .map(|position| sketch.add_point(position))
        .to_vec();
    let spline = sketch.insert(Entity::Spline { points, kind }).unwrap();
    (sketch, spline)
}

fn polygon_sides(kind: &SplineKind) -> Vec<(Point2, Point2)> {
    let corners = polygon_corners();
    let closed = matches!(kind, SplineKind::Graded { closed: true, .. });

    let count = if closed {
        corners.len()
    } else {
        corners.len() - 1
    };
    (0..count)
        .map(|index| (corners[index], corners[(index + 1) % corners.len()]))
        .collect()
}

fn outward_of_polygon(from: Point2, to: Point2) -> Vector2 {
    let corners = polygon_corners();
    let centre = corners.iter().sum::<Point2>() / corners.len() as f64;

    let normal = (to - from).normalize().perp();
    if normal.dot(from - centre) < 0.0 {
        -normal
    } else {
        normal
    }
}

fn distance_from_line(sketch: &Sketch, line: EntityId, at: Point2) -> f64 {
    let (start, end) = sketch.line_endpoints(line).unwrap();

    (end - start).normalize().perp_dot(at - start).abs()
}

fn solved_twice(sketch: &Sketch) -> (Solved, Solved) {
    let solved = solve(sketch).unwrap();
    let again = solved
        .geometry
        .solve_from(&no_parameters, &|| false, &[], Some(&solved.memo))
        .unwrap();
    (solved, again)
}

fn polygon_dimensioned_from(
    kind: SplineKind,
    other: impl FnOnce(&mut Sketch) -> EntityId,
    value: f64,
) -> (Sketch, Constraint) {
    let (mut sketch, spline) = polygon_of(kind);

    let other = other(&mut sketch);

    let gap = sketch
        .add_constraint(Constraint::Distance {
            from: spline,
            to: other,
            value: millimetres(value),
        })
        .unwrap();

    let constraint = sketch.constraint(gap).unwrap().clone();
    (sketch, constraint)
}

fn add_circle(sketch: &mut Sketch) -> EntityId {
    let center = sketch.add_point(Point2::new(13.0, 1.0));

    sketch
        .insert(Entity::Circle {
            center,
            radius: 1.0,
        })
        .unwrap()
}

#[test]
fn a_polygon_spline_at_its_distance_from_a_corner_is_not_moved_by_solving() {
    for kind in polygon_kinds() {
        let others: [(AddedEntity, f64); 3] = [
            (|sketch| sketch.add_point(Point2::new(13.0, 1.0)), 5.0),
            (add_circle, 4.0),
            (
                |sketch| sketch.add_line(Point2::new(-5.0, 0.0), Point2::new(20.0, 0.0)),
                5.0,
            ),
        ];

        for (other, value) in others {
            let (sketch, constraint) = polygon_dimensioned_from(kind.clone(), other, value);

            let solved = solve(&sketch).unwrap();
            let again = solved
                .geometry
                .solve_from(&no_parameters, &|| false, &[], Some(&solved.memo))
                .unwrap();

            assert!((sketch.measured(&constraint).unwrap() - value).abs() < EXACT);
            assert!(shift_between(&sketch, &solved.geometry) < EXACT);
            assert!(shift_between(&solved.geometry, &again.geometry) < EXACT);
        }
    }
}

#[test]
fn a_polygon_spline_short_of_its_distance_from_a_line_moves_its_corner_out_alone() {
    for kind in polygon_kinds() {
        let (sketch, constraint) = polygon_dimensioned_from(
            kind,
            |sketch| sketch.add_line(Point2::new(-5.0, 0.0), Point2::new(20.0, 2.0)),
            4.0,
        );

        let short = 4.0 - sketch.measured(&constraint).unwrap();

        let solved = solve(&sketch).unwrap();
        let again = solved
            .geometry
            .solve_from(&no_parameters, &|| false, &[], Some(&solved.memo))
            .unwrap();

        assert!((solved.geometry.measured(&constraint).unwrap() - 4.0).abs() < EXACT);
        assert!(shift_between(&sketch, &solved.geometry) <= short);
        assert!(shift_between(&solved.geometry, &again.geometry) < EXACT);
    }
}

#[test]
fn a_polygon_spline_tangent_to_a_line_along_a_side_is_not_moved_by_solving() {
    for kind in polygon_kinds() {
        for (from, to) in polygon_sides(&kind) {
            for flipped in [false, true] {
                let (mut sketch, spline) = polygon_of(kind.clone());

                let (start, end) = if flipped { (to, from) } else { (from, to) };

                let line = sketch.add_line(start - (end - start) * 0.5, end + (end - start) * 0.5);
                let untouched = solve(&sketch).unwrap().solution.degrees_of_freedom();

                sketch
                    .add_constraint(if flipped {
                        Constraint::Tangent(line, spline)
                    } else {
                        Constraint::Tangent(spline, line)
                    })
                    .unwrap();

                let (solved, again) = solved_twice(&sketch);

                assert_eq!(solved.solution.degrees_of_freedom() + 2, untouched);
                assert!(solved.solution.redundancies().is_empty());
                assert!(shift_between(&sketch, &solved.geometry) < EXACT);
                assert!(shift_between(&solved.geometry, &again.geometry) < EXACT);
            }
        }
    }
}

#[test]
fn a_polygon_spline_nearly_along_a_line_lays_that_side_on_it_and_stays_put() {
    for kind in polygon_kinds() {
        for (index, (from, to)) in polygon_sides(&kind).into_iter().enumerate() {
            let (mut sketch, spline) = polygon_of(kind.clone());

            let middle = from.midpoint(to);
            let along = Vector2::from_angle(0.03).rotate(to - from);

            let line = sketch.add_line(middle - along, middle + along);
            let ends = [index, (index + 1) % polygon_corners().len()]
                .map(|corner| points_of(&sketch, spline)[corner]);

            sketch
                .add_constraint(Constraint::Tangent(spline, line))
                .unwrap();

            let (solved, again) = solved_twice(&sketch);

            for end in ends {
                let at = solved.geometry.point(end).unwrap();

                assert!(distance_from_line(&solved.geometry, line, at) < EXACT);
            }

            assert!(shift_between(&sketch, &solved.geometry) < 1.0);
            assert!(shift_between(&solved.geometry, &again.geometry) < EXACT);
        }
    }
}

#[test]
fn a_polygon_spline_tangent_to_a_circle_on_a_side_is_not_moved_by_solving() {
    for kind in polygon_kinds() {
        for (from, to) in polygon_sides(&kind) {
            for share in [0.2, 0.5, 0.9] {
                let (mut sketch, spline) = polygon_of(kind.clone());

                let touching = from + (to - from) * share;
                let center = sketch.add_point(touching + outward_of_polygon(from, to) * 1.5);
                let circle = sketch
                    .insert(Entity::Circle {
                        center,
                        radius: 1.5,
                    })
                    .unwrap();

                sketch
                    .add_constraint(Constraint::Tangent(spline, circle))
                    .unwrap();

                let (solved, again) = solved_twice(&sketch);

                assert!(solved.solution.redundancies().is_empty());
                assert!(shift_between(&sketch, &solved.geometry) < EXACT);
                assert!(shift_between(&solved.geometry, &again.geometry) < EXACT);
            }
        }
    }
}

#[test]
fn a_polygon_spline_with_a_side_of_no_length_touches_a_circle_inside_a_side_and_stays_put() {
    let mut sketch = Sketch::new(Plane::XY);

    let center = sketch.add_point(Point2::new(-5.000001, -7.499999));
    let circle = sketch
        .insert(Entity::Circle {
            center,
            radius: 2.0,
        })
        .unwrap();
    let [doubled, first, second, last] = [
        Point2::new(12.0, -9.9999),
        Point2::new(4.49998, 5.5),
        Point2::new(1.0, -6.5),
        Point2::new(10.0, -8.5),
    ]
    .map(|position| sketch.add_point(position));

    let spline = sketch
        .insert(Entity::Spline {
            points: vec![first, second, doubled, doubled, last],
            kind: SplineKind::Graded {
                degree: 1,
                spans: vec![0.25; 4],
                closed: false,
            },
        })
        .unwrap();

    sketch
        .add_constraint(Constraint::Tangent(circle, spline))
        .unwrap();

    let (solved, again) = solved_twice(&sketch);

    let geometry = &solved.geometry;
    let (centre, radius) = geometry.circle(circle).unwrap();
    let corners = [first, second, doubled, last].map(|corner| geometry.point(corner).unwrap());

    let touches_inside_a_side = corners.windows(2).any(|side| {
        let (from, to) = (side[0], side[1]);

        let along = (to - from).normalize();

        let share = along.dot(centre - from) / from.distance(to);
        let gap = along.perp_dot(centre - from).abs() - radius;

        gap.abs() < EXACT && share > 0.0 && share < 1.0
    });

    assert!(touches_inside_a_side);
    assert!(shift_between(geometry, &again.geometry) < EXACT);
}

#[test]
fn a_fit_spline_twice_on_a_collapsed_control_spline_stays_tangent_where_it_was_turned() {
    let mut sketch = Sketch::new(Plane::XY);

    let collapsed_at = sketch.add_point(Point2::new(-9.4999, -1.499999));
    let collapsed = sketch
        .insert(Entity::Spline {
            points: vec![collapsed_at, collapsed_at],
            kind: SplineKind::Control { closed: false },
        })
        .unwrap();
    let [held, middle, last] = [
        Point2::new(-1.50002, -12.0),
        Point2::new(8.500001, 11.499999),
        Point2::new(9.0, -5.000001),
    ]
    .map(|position| sketch.add_point(position));

    let fit = sketch
        .insert(Entity::Spline {
            points: vec![held, collapsed_at, middle, last],
            kind: SplineKind::Fit {
                closed: false,
                spacing: FitSpacing::Even,
            },
        })
        .unwrap();

    for constraint in [
        Constraint::Symmetric {
            first: EntityId::ORIGIN,
            second: last,
            about: EntityId::VERTICAL_AXIS,
        },
        Constraint::Coincident(held, collapsed),
        Constraint::Tangent(fit, collapsed),
    ] {
        sketch.add_constraint(constraint).unwrap();
    }

    let (solved, again) = solved_twice(&sketch);

    let geometry = &solved.geometry;
    let contact = geometry.point(collapsed_at).unwrap();
    let [turned, _] = geometry.spline(fit).unwrap().derivatives(1.0 / 3.0);

    assert!(geometry.point(held).unwrap().distance(contact) < EXACT);
    assert!(turned.normalize().y.abs() < EXACT);
    assert!(shift_between(geometry, &again.geometry) < EXACT);
}

#[test]
fn a_point_held_on_the_tip_of_a_control_spline_running_out_and_back_stays_put_when_solved_again() {
    let mut sketch = Sketch::new(Plane::XY);

    let [tip_side, far] = [
        Point2::new(11.5, -4.50002),
        Point2::new(-8.499999, 3.000001),
    ]
    .map(|position| sketch.add_point(position));

    let spline = sketch
        .insert(Entity::Spline {
            points: vec![tip_side, far, tip_side, tip_side],
            kind: SplineKind::OPEN,
        })
        .unwrap();
    let point = sketch.add_point(Point2::new(3.0, 3.5));

    sketch
        .add_constraint(Constraint::Coincident(spline, point))
        .unwrap();

    let (solved, again) = solved_twice(&sketch);

    assert!(shift_between(&solved.geometry, &again.geometry) < EXACT);
}

#[test]
fn a_polygon_spline_at_its_distance_from_a_line_beside_a_slanted_side_is_not_moved_by_solving() {
    for kind in polygon_kinds() {
        for (from, to) in polygon_sides(&kind) {
            let offset = outward_of_polygon(from, to) * 5.0;

            let (sketch, constraint) = polygon_dimensioned_from(
                kind.clone(),
                |sketch| sketch.add_line(from + offset, to + offset),
                5.0,
            );

            let (solved, again) = solved_twice(&sketch);

            assert!((sketch.measured(&constraint).unwrap() - 5.0).abs() < EXACT);
            assert!(shift_between(&sketch, &solved.geometry) < EXACT);
            assert!(shift_between(&solved.geometry, &again.geometry) < EXACT);
        }
    }
}

#[test]
fn constraints_only_a_collapsed_line_satisfies_are_a_conflict_not_a_solution() {
    let mut sketch = Sketch::new(Plane::XY);

    let line = sketch.add_line(Point2::new(-9.5, 7.5), Point2::new(2.0, -8.0));

    sketch
        .add_constraint(Constraint::Distance {
            from: EntityId::HORIZONTAL_AXIS,
            to: line,
            value: Expression::Measure(10.0, Unit::Millimetre),
        })
        .unwrap();
    sketch
        .add_constraint(Constraint::Collinear(EntityId::VERTICAL_AXIS, line))
        .unwrap();

    assert!(matches!(
        solve(&sketch),
        Err(SketchError::Conflict { .. } | SketchError::NoLength { .. })
    ));
}

fn millimetres(value: f64) -> Expression {
    Expression::Measure(value, Unit::Millimetre)
}

fn solves_again_in_place(sketch: &Sketch) {
    let first = solve(sketch).unwrap();
    let again = first
        .geometry
        .solve_from(&no_parameters, &|| false, &[], Some(&first.memo))
        .unwrap();

    assert!(stayed_put(&first, &again));
}

fn stayed_put(first: &Solved, again: &Solved) -> bool {
    first
        .geometry
        .entities()
        .zip(again.geometry.entities())
        .all(|((_, own), (_, theirs))| match (own, theirs) {
            (Entity::Point(own), Entity::Point(theirs)) => own.distance(*theirs) <= EXACT,
            _ => true,
        })
}

#[test]
fn a_closed_spline_of_one_point_solves_again_from_its_own_result() {
    for kind in [SplineKind::fit(true), SplineKind::Control { closed: true }] {
        let mut sketch = Sketch::new(Plane::XY);

        let point = sketch.add_point(Point2::new(-9.00002, -8.50002));
        let spline = sketch
            .insert(Entity::Spline {
                points: vec![point, point, point],
                kind,
            })
            .unwrap();
        let away = sketch.add_point(Point2::new(3.5, -7.0));

        sketch
            .add_constraint(Constraint::Distance {
                from: away,
                to: spline,
                value: millimetres(3.0),
            })
            .unwrap();

        solves_again_in_place(&sketch);
    }
}

#[test]
fn a_spline_with_three_of_four_points_coincident_solves_again_from_its_own_result() {
    for kind in [
        SplineKind::OPEN,
        SplineKind::fit(false),
        SplineKind::fit(true),
    ] {
        let mut sketch = Sketch::new(Plane::XY);

        let spline = sketch.add_spline_of(
            &[
                Point2::new(9.5001, 10.499999),
                Point2::new(9.5, 10.5),
                Point2::new(9.4999, 10.500001),
                Point2::new(14.0, 3.0),
            ],
            kind,
        );
        let points = points_of(&sketch, spline);

        for pair in points.windows(2).take(2) {
            if let [one, other] = *pair {
                sketch
                    .add_constraint(Constraint::Coincident(one, other))
                    .unwrap();
            }
        }

        let line = sketch.add_line(Point2::new(-4.0, -6.0), Point2::new(-4.0, 6.0));

        sketch
            .add_constraint(Constraint::Distance {
                from: line,
                to: spline,
                value: millimetres(5.49998),
            })
            .unwrap();

        solves_again_in_place(&sketch);
    }
}

fn ulps_off(value: f64, ulps: i64) -> f64 {
    f64::from_bits(value.to_bits().wrapping_add_signed(ulps))
}

#[test]
fn a_spline_ending_in_a_cusp_solves_again_whatever_its_inputs_round_to() {
    let base = [
        Point2::new(9.5001, 10.499999),
        Point2::new(9.5, 10.5),
        Point2::new(9.4999, 10.500001),
        Point2::new(14.0, 3.0),
    ];
    for (first_y, value) in [(3, 0), (0, -1)] {
        let mut points = base;

        if let Some(first) = points.first_mut() {
            first.y = ulps_off(first.y, first_y);
        }

        let mut sketch = Sketch::new(Plane::XY);

        let spline = sketch.add_spline_of(&points, SplineKind::OPEN);
        let ends = points_of(&sketch, spline);

        for pair in ends.windows(2).take(2) {
            if let [one, other] = *pair {
                sketch
                    .add_constraint(Constraint::Coincident(one, other))
                    .unwrap();
            }
        }

        let line = sketch.add_line(Point2::new(-4.0, -6.0), Point2::new(-4.0, 6.0));

        sketch
            .add_constraint(Constraint::Distance {
                from: line,
                to: spline,
                value: millimetres(ulps_off(5.49998, value)),
            })
            .unwrap();

        solves_again_in_place(&sketch);
    }
}

#[test]
fn a_distance_from_a_closed_fit_spline_to_a_line_it_crosses_is_held_though_a_nearer_bulge_alternates()
 {
    let mut sketch = Sketch::new(Plane::XY);

    let side = sketch.add_line(
        Point2::new(2.000099, -2.500001),
        Point2::new(-5.000001, -2.500001),
    );
    let Some(Entity::Line { end: corner, .. }) = sketch.entity(side).cloned() else {
        panic!("expected a line");
    };
    let right = sketch.add_point(Point2::new(8.500001, -0.5));
    let top = sketch.add_point(Point2::new(8.0, 8.500001));

    let spline = sketch
        .insert(Entity::Spline {
            points: vec![right, corner, top],
            kind: SplineKind::Fit {
                closed: true,
                spacing: FitSpacing::Even,
            },
        })
        .unwrap();
    let distance = Constraint::Distance {
        from: spline,
        to: side,
        value: Expression::Measure(7.000001, Unit::Millimetre),
    };

    sketch.add_constraint(distance.clone()).unwrap();

    let solved = solve(&sketch).unwrap();

    let measured = solved.geometry.measured(&distance).unwrap();

    assert!((measured - 7.000001).abs() < 1e-5, "{measured}");
    assert!(passes_through(&solved.geometry, spline));
}

#[test]
fn a_closed_fit_spline_through_one_point_twice_holds_a_distance_at_the_tip_it_turns_back_at() {
    let mut sketch = Sketch::new(Plane::XY);

    let twice = sketch.add_point(Point2::new(-6.5, 8.0));
    let tip = sketch.add_point(Point2::new(6.5, 2.0));
    let far = sketch.add_point(Point2::new(12.000001, -11.4999));

    let spline = sketch
        .insert(Entity::Spline {
            points: vec![twice, tip, twice, far],
            kind: SplineKind::fit(true),
        })
        .unwrap();

    sketch
        .add_constraint(Constraint::Distance {
            from: EntityId::HORIZONTAL_AXIS,
            to: spline,
            value: millimetres(6.499999),
        })
        .unwrap();

    solves_again_in_place(&sketch);
}

fn nudges(seed: u64, count: usize) -> Vec<i64> {
    let mut state = seed;
    (0..count)
        .map(|_| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            i64::try_from((state >> 33) % 7).unwrap() - 3
        })
        .collect()
}

fn largest_move(first: &Solved, again: &Solved) -> f64 {
    first
        .geometry
        .entities()
        .zip(again.geometry.entities())
        .map(|((_, own), (_, theirs))| match (own, theirs) {
            (Entity::Point(own), Entity::Point(theirs)) => own.distance(*theirs),
            _ => 0.0,
        })
        .fold(0.0, f64::max)
}

#[test]
fn a_spline_with_three_of_four_points_coincident_stays_within_a_micrometre_however_its_inputs_round()
 {
    let base = [
        Point2::new(9.5001, 10.499999),
        Point2::new(9.5, 10.5),
        Point2::new(9.4999, 10.500001),
        Point2::new(14.0, 3.0),
    ];

    for seed in 0..NUDGED_INPUTS {
        for kind in [
            SplineKind::OPEN,
            SplineKind::fit(false),
            SplineKind::fit(true),
        ] {
            let nudge = nudges(seed, 2 * base.len() + 1);
            let mut points = base;

            for (point, pair) in points.iter_mut().zip(nudge.chunks(2)) {
                point.x = ulps_off(point.x, pair[0]);
                point.y = ulps_off(point.y, pair[1]);
            }

            let mut sketch = Sketch::new(Plane::XY);

            let spline = sketch.add_spline_of(&points, kind.clone());
            let ends = points_of(&sketch, spline);

            for pair in ends.windows(2).take(2) {
                sketch
                    .add_constraint(Constraint::Coincident(pair[0], pair[1]))
                    .unwrap();
            }

            let line = sketch.add_line(Point2::new(-4.0, -6.0), Point2::new(-4.0, 6.0));

            sketch
                .add_constraint(Constraint::Distance {
                    from: line,
                    to: spline,
                    value: millimetres(ulps_off(5.49998, nudge[2 * base.len()])),
                })
                .unwrap();

            let first = solve(&sketch).unwrap();
            let again = first
                .geometry
                .solve_from(&no_parameters, &|| false, &[], Some(&first.memo))
                .unwrap();

            let moved = largest_move(&first, &again);

            assert!(moved <= MICROMETRE, "seed {seed}, {kind:?}: moved {moved}");
        }
    }
}

#[test]
fn a_line_tangent_where_it_ends_on_a_point_held_on_a_spline_takes_one_freedom_and_stays_put() {
    let mut sketch = Sketch::new(Plane::XY);

    let spline = sketch.add_spline(&[
        Point2::new(0.0, 0.0),
        Point2::new(10.0, 20.0),
        Point2::new(25.0, -15.0),
        Point2::new(40.0, 10.0),
        Point2::new(55.0, 0.0),
    ]);
    let curve = sketch.spline(spline).unwrap();
    let [direction, _] = curve.derivatives(0.4);
    let anchor = curve.point_at(0.4);

    let line = sketch.add_line(anchor, anchor + direction.normalize() * 12.0);
    let (held, other) = match sketch.entity(line) {
        Some(Entity::Line { start, end }) => (*start, *end),
        found => panic!("expected a line, found {found:?}"),
    };

    sketch
        .add_constraint(Constraint::Coincident(held, spline))
        .unwrap();

    let untouched = solve(&sketch).unwrap().solution.degrees_of_freedom();

    sketch
        .add_constraint(Constraint::Tangent(line, spline))
        .unwrap();

    let solved = solve(&sketch).unwrap();

    assert_eq!(solved.solution.degrees_of_freedom() + 1, untouched);
    assert!(solved.solution.redundancies().is_empty());

    for point in [held, other] {
        let moved = solved
            .geometry
            .point(point)
            .unwrap()
            .distance(sketch.point(point).unwrap());

        assert!(moved < EXACT, "{point:?} moved by {moved}");
    }
}

fn closed_spline_through_the_origin(lowest: f64) -> (Sketch, EntityId) {
    let mut sketch = Sketch::new(Plane::XY);

    let spline = sketch.add_spline_of(
        &[
            Point2::new(0.0, 0.0),
            Point2::new(12.0, 7.0),
            Point2::new(20.0, 0.0),
            Point2::new(12.0, lowest),
        ],
        SplineKind::fit(true),
    );
    let on_origin = points_of(&sketch, spline)[0];

    sketch
        .add_constraint(Constraint::Coincident(on_origin, EntityId::ORIGIN))
        .unwrap();
    (sketch, spline)
}

fn sine_to_the_vertical_axis_at_the_origin(solved: &Solved, spline: EntityId) -> f64 {
    let curve = solved.geometry.spline(spline).unwrap();
    let [tangent, _] = curve.derivatives(0.0);

    tangent.normalize().x
}

#[test]
fn a_closed_spline_tangent_to_an_axis_at_its_fit_point_on_the_origin_takes_one_freedom() {
    let (mut sketch, spline) = closed_spline_through_the_origin(-7.0);

    let untouched = solve(&sketch).unwrap().solution.degrees_of_freedom();

    sketch
        .add_constraint(Constraint::Tangent(spline, EntityId::VERTICAL_AXIS))
        .unwrap();

    let solved = solve(&sketch).unwrap();

    assert_eq!(solved.solution.degrees_of_freedom() + 1, untouched);
    assert!(solved.solution.redundancies().is_empty());
    assert!(sine_to_the_vertical_axis_at_the_origin(&solved, spline).abs() < EXACT);

    for point in points_of(&sketch, spline) {
        let moved = solved
            .geometry
            .point(point)
            .unwrap()
            .distance(sketch.point(point).unwrap());

        assert!(moved < EXACT, "{point:?} moved by {moved}");
    }

    solves_again_in_place(&sketch);
}

#[test]
fn a_closed_spline_nearly_tangent_at_its_fit_point_on_an_axis_turns_tangent_there_and_stays_put() {
    let (mut sketch, spline) = closed_spline_through_the_origin(-7.05);

    sketch
        .add_constraint(Constraint::Tangent(spline, EntityId::VERTICAL_AXIS))
        .unwrap();

    let solved = solve(&sketch).unwrap();
    let sine = sine_to_the_vertical_axis_at_the_origin(&solved, spline);

    assert!(solved.solution.redundancies().is_empty());
    assert!(sine.abs() < EXACT, "{sine}");

    solves_again_in_place(&sketch);
}

#[test]
fn a_spline_added_with_knot_spans_that_vanish_beside_each_other_is_refused_by_solving() {
    let mut sketch = Sketch::new(Plane::XY);

    sketch.add_spline_of(
        &[
            Point2::new(0.0, 0.0),
            Point2::new(30.0, -10.0),
            Point2::new(60.0, 10.0),
            Point2::new(40.0, 40.0),
            Point2::new(5.0, 30.0),
        ],
        SplineKind::Knotted {
            spans: vec![5.7e192, 2.5e-60, 1.3e109, 9e-111, 1.0],
            closed: true,
        },
    );

    assert_eq!(
        solve(&sketch).map(|_| ()),
        Err(SketchError::CollapsingKnotSpans)
    );
}

#[test]
fn a_point_held_on_a_closed_spline_retracing_itself_stays_put_when_solved_again() {
    let mut sketch = Sketch::new(Plane::XY);

    let start = sketch.add_point(Point2::new(11.999999, -4.50002));
    let tip = sketch.add_point(Point2::new(10.5, -8.0));
    let middle = sketch.add_point(Point2::new(-8.499999, -6.999999));
    let centre = sketch.add_point(Point2::new(12.0, -11.999999));

    let spline = sketch
        .insert(Entity::Spline {
            points: vec![middle, centre, middle, tip, tip],
            kind: SplineKind::Fit {
                closed: true,
                spacing: FitSpacing::Even,
            },
        })
        .unwrap();
    let held = sketch.add_point(Point2::new(10.999999, 1.49998));
    let end = sketch.add_point(Point2::new(-7.9999, 8.500001));
    let arc = sketch
        .insert(Entity::Arc {
            center: centre,
            start,
            end,
        })
        .unwrap();

    for constraint in [
        Constraint::Coincident(held, spline),
        Constraint::Fix {
            point: held,
            at: Point2::new(-8.9999, -1.5),
        },
        Constraint::VerticalDistance {
            from: arc,
            to: tip,
            value: millimetres(0.99998),
        },
    ] {
        sketch.add_constraint(constraint).unwrap();
    }

    let first = solve(&sketch).unwrap();
    let again = first
        .geometry
        .solve_from(&no_parameters, &|| false, &[], Some(&first.memo))
        .unwrap();

    let shift = shift_between(&first.geometry, &again.geometry);

    assert!(shift < EXACT, "moved by {shift} when solved again");
}
