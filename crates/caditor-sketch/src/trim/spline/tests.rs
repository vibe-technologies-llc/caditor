use caditor_expression::{EvalError, Expression, ParameterId, Quantity, Unit};
use caditor_geometry::{Plane, Point2};

use crate::{
    BSpline, BreakError, Constraint, Entity, EntityId, ExtendError, FitSpacing, Side, Sketch,
    Solved, SplineKind, TrimError, Trimmed,
    intersect::{closest_spline_parameter, spline_samples, spline_spline},
    solve::tally,
};

const EXACT: f64 = 1e-9;
const COINCIDENT_TRIM_WORK: usize = 500_000;
const SPREAD_OFFSETS_WORK: usize = 2_000_000;
const WORK_PER_SAMPLE: usize = 32;
const SAMPLES: usize = 64;
const AWAY: f64 = 100.0;

fn no_parameters(_: ParameterId) -> Result<Quantity, EvalError> {
    Ok(Quantity::plain(0.0))
}

fn solve(sketch: &Sketch) -> Solved {
    sketch.solve(&no_parameters, &|| false).unwrap()
}

fn assert_solves_in_place(sketch: &Sketch) {
    let solved = solve(sketch);

    for (id, entity) in sketch.entities() {
        if let Entity::Point(position) = entity {
            let moved = solved.geometry.point(id).unwrap().distance(*position);

            assert!(moved < 1e-7, "point {id:?} moved by {moved}");
        }
    }

    assert!(solved.solution.redundancies().is_empty());
}

fn points_of(sketch: &Sketch, spline: EntityId) -> Vec<EntityId> {
    match sketch.entity(spline) {
        Some(Entity::Spline { points, .. }) => points.clone(),
        other => panic!("expected a spline, found {other:?}"),
    }
}

fn kind_of(sketch: &Sketch, spline: EntityId) -> SplineKind {
    sketch.entity(spline).and_then(Entity::spline_kind).unwrap()
}

fn ends(sketch: &Sketch, spline: EntityId) -> (EntityId, EntityId) {
    sketch.entity(spline).and_then(Entity::spline_ends).unwrap()
}

fn has(sketch: &Sketch, constraint: &Constraint) -> bool {
    sketch
        .constraints()
        .any(|(_, existing)| existing == constraint)
}

fn samples(spline: &BSpline) -> impl Iterator<Item = Point2> + '_ {
    (0..=SAMPLES).map(|index| spline.point_at(index as f64 / SAMPLES as f64))
}

fn distance_from(spline: &BSpline, point: Point2) -> f64 {
    spline
        .point_at(closest_spline_parameter(spline, point))
        .distance(point)
}

fn assert_lies_on(piece: &BSpline, whole: &BSpline) {
    for point in samples(piece) {
        let off = distance_from(whole, point);

        assert!(off < EXACT, "{point} lies {off} off the original spline");
    }
}

fn at(x: f64, y: f64) -> Point2 {
    Point2::new(x + AWAY, y + AWAY)
}

fn wavy() -> [Point2; 4] {
    [at(0.0, 0.0), at(10.0, 20.0), at(30.0, -20.0), at(40.0, 0.0)]
}

fn long_wave() -> [Point2; 7] {
    [
        at(0.0, 0.0),
        at(10.0, 15.0),
        at(20.0, -10.0),
        at(30.0, 12.0),
        at(40.0, -14.0),
        at(50.0, 8.0),
        at(60.0, 0.0),
    ]
}

fn upright(sketch: &mut Sketch, x: f64) -> EntityId {
    sketch.add_line(at(x, -40.0), at(x, 40.0))
}

#[test]
fn trimming_the_middle_of_a_spline_leaves_two_splines_on_the_same_curve() {
    let mut sketch = Sketch::new(Plane::XY);

    let spline = sketch.add_spline(&wavy());
    let left = upright(&mut sketch, 12.0);
    let right = upright(&mut sketch, 28.0);
    let whole = sketch.spline(spline).unwrap();
    let (start, end) = ends(&sketch, spline);

    let trimmed = sketch.trim(spline, at(20.0, 0.0)).unwrap();

    let Trimmed::Split { piece } = trimmed else {
        panic!("expected a split, found {trimmed:?}");
    };
    let (near_start, near_end) = ends(&sketch, spline);
    let (far_start, far_end) = ends(&sketch, piece);

    assert_eq!((near_start, far_end), (start, end));
    assert_eq!(kind_of(&sketch, spline), SplineKind::OPEN);
    assert_eq!(kind_of(&sketch, piece), SplineKind::OPEN);
    assert_eq!(points_of(&sketch, spline).len(), 4);
    assert_eq!(sketch.split_from(piece), Some(spline));
    assert!((sketch.point(near_end).unwrap().x - at(12.0, 0.0).x).abs() < 1e-7);
    assert!((sketch.point(far_start).unwrap().x - at(28.0, 0.0).x).abs() < 1e-7);
    assert!(has(&sketch, &Constraint::Coincident(near_end, left)));
    assert!(has(&sketch, &Constraint::Coincident(far_start, right)));

    for kept in [spline, piece] {
        assert_lies_on(&sketch.spline(kept).unwrap(), &whole);
    }

    assert_solves_in_place(&sketch);
}

#[test]
fn trimming_an_end_piece_shortens_the_spline_and_keeps_its_far_end() {
    let mut sketch = Sketch::new(Plane::XY);

    let spline = sketch.add_spline(&wavy());
    let post = upright(&mut sketch, 30.0);
    let whole = sketch.spline(spline).unwrap();
    let (start, end) = ends(&sketch, spline);
    let old_points = points_of(&sketch, spline);

    assert_eq!(sketch.trim(spline, at(38.0, 0.0)), Ok(Trimmed::Shortened));

    let (kept_start, cut_end) = ends(&sketch, spline);

    assert_eq!(kept_start, start);
    assert_ne!(cut_end, end);
    assert!(sketch.entity(end).is_none());
    assert!(
        old_points
            .iter()
            .skip(1)
            .all(|point| sketch.entity(*point).is_none())
    );
    assert!((sketch.point(cut_end).unwrap().x - at(30.0, 0.0).x).abs() < 1e-7);
    assert!(has(&sketch, &Constraint::Coincident(cut_end, post)));

    assert_lies_on(&sketch.spline(spline).unwrap(), &whole);
    assert_solves_in_place(&sketch);
}

#[test]
fn trimming_both_ends_of_a_long_spline_leaves_its_middle_exactly() {
    let mut sketch = Sketch::new(Plane::XY);

    let spline = sketch.add_spline(&long_wave());

    upright(&mut sketch, 13.0);
    upright(&mut sketch, 47.0);

    let whole = sketch.spline(spline).unwrap();
    let inner = points_of(&sketch, spline)[3];

    assert_eq!(sketch.trim(spline, at(2.0, 0.0)), Ok(Trimmed::Shortened));
    assert_eq!(sketch.trim(spline, at(58.0, 0.0)), Ok(Trimmed::Shortened));

    let SplineKind::Piece { lead, trail } = kind_of(&sketch, spline) else {
        panic!("expected a piece, found {:?}", kind_of(&sketch, spline));
    };

    assert!(lead > 0.0 && lead < 1.0 && trail > 0.0 && trail < 1.0);
    assert!(points_of(&sketch, spline).contains(&inner));
    assert!(kind_of(&sketch, spline).knots_stay_apart(points_of(&sketch, spline).len()));

    let piece = sketch.spline(spline).unwrap();

    assert!((piece.point_at(0.0).x - at(13.0, 0.0).x).abs() < 1e-7);
    assert!((piece.point_at(1.0).x - at(47.0, 0.0).x).abs() < 1e-7);

    assert_lies_on(&piece, &whole);
    assert_solves_in_place(&sketch);
}

#[test]
fn a_conic_is_trimmed_into_a_conic_of_the_same_curve() {
    let mut sketch = Sketch::new(Plane::XY);

    let conic = sketch.add_spline_of(
        &[at(0.0, 0.0), at(20.0, 30.0), at(40.0, 0.0)],
        SplineKind::Conic { rho: 0.7 },
    );
    let rho = sketch
        .add_constraint(Constraint::Rho {
            conic,
            value: Expression::Number(0.7),
        })
        .unwrap();

    upright(&mut sketch, 30.0);

    let whole = sketch.spline(conic).unwrap();

    assert_eq!(sketch.trim(conic, at(39.0, 1.0)), Ok(Trimmed::Shortened));

    let SplineKind::Conic { rho: trimmed } = kind_of(&sketch, conic) else {
        panic!("expected a conic");
    };

    assert!(SplineKind::rho_is_valid(trimmed));
    assert!(sketch.constraint(rho).is_none());

    assert_lies_on(&sketch.spline(conic).unwrap(), &whole);
    assert_solves_in_place(&sketch);
}

#[test]
fn a_closed_spline_cut_twice_opens_into_the_rest_of_its_loop() {
    let mut sketch = Sketch::new(Plane::XY);

    let loop_spline = sketch.add_spline_of(
        &[
            at(-20.0, -20.0),
            at(20.0, -20.0),
            at(20.0, 20.0),
            at(-20.0, 20.0),
        ],
        SplineKind::Control { closed: true },
    );
    let post = upright(&mut sketch, 5.0);
    let whole = sketch.spline(loop_spline).unwrap();

    assert_eq!(sketch.trim(loop_spline, at(10.0, 0.0)), Ok(Trimmed::Opened));

    assert!(!kind_of(&sketch, loop_spline).is_closed());

    let (start, end) = ends(&sketch, loop_spline);

    for point in [start, end] {
        assert!((sketch.point(point).unwrap().x - at(5.0, 0.0).x).abs() < 1e-7);
        assert!(has(&sketch, &Constraint::Coincident(point, post)));
    }

    let opened = sketch.spline(loop_spline).unwrap();

    assert!(opened.point_at(0.5).x < AWAY);

    assert_lies_on(&opened, &whole);
    assert_solves_in_place(&sketch);
}

#[test]
fn a_fit_spline_is_trimmed_exactly_into_a_control_spline() {
    let mut sketch = Sketch::new(Plane::XY);
    let through = [
        at(0.0, 0.0),
        at(10.0, 8.0),
        at(20.0, -4.0),
        at(30.0, 6.0),
        at(40.0, 0.0),
    ];

    let fit = sketch.add_spline_of(&through, SplineKind::fit(false));
    let kept = points_of(&sketch, fit);
    let post = upright(&mut sketch, 25.0);
    let whole = sketch.spline(fit).unwrap();

    assert_eq!(sketch.trim(fit, at(39.0, 0.0)), Ok(Trimmed::Shortened));

    let points = points_of(&sketch, fit);
    let trimmed = sketch.spline(fit).unwrap();

    assert_eq!(points[0], kept[0]);
    assert!(!kind_of(&sketch, fit).passes_its_points());

    assert_lies_on(&trimmed, &whole);

    assert!((trimmed.point_at(1.0).x - at(25.0, 0.0).x).abs() < 1e-7);
    assert!(has(
        &sketch,
        &Constraint::Coincident(points[points.len() - 1], post)
    ));

    assert_solves_in_place(&sketch);
}

#[test]
fn a_fit_spline_with_a_fixed_point_is_trimmed_exactly_with_the_point_held_on_it() {
    let mut sketch = Sketch::new(Plane::XY);

    let fit = five_point_fit(&mut sketch);
    let kept = points_of(&sketch, fit);
    let held = sketch.point(kept[1]).unwrap();

    let fix = Constraint::Fix {
        point: kept[1],
        at: held,
    };

    sketch.add_constraint(fix.clone()).unwrap();

    let post = upright(&mut sketch, 25.0);
    let whole = sketch.spline(fit).unwrap();

    assert_eq!(sketch.trim(fit, at(39.0, 0.0)), Ok(Trimmed::Shortened));

    let points = points_of(&sketch, fit);
    let cut = points[points.len() - 1];

    assert_eq!(points[0], kept[0]);
    assert!(!points.contains(&kept[1]));
    assert!(!kind_of(&sketch, fit).passes_its_points());
    assert!(has(&sketch, &fix));
    assert!(has(&sketch, &Constraint::Coincident(kept[1], fit)));
    assert!(sketch.entity(kept[2]).is_none());

    assert_lies_on(&sketch.spline(fit).unwrap(), &whole);

    assert!((sketch.point(cut).unwrap().x - at(25.0, 0.0).x).abs() < 1e-7);
    assert!(has(&sketch, &Constraint::Coincident(cut, post)));

    assert_solves_in_place(&sketch);
}

#[test]
fn a_fit_spline_shaped_by_a_handle_in_the_part_cut_away_is_trimmed_exactly() {
    let mut sketch = Sketch::new(Plane::XY);
    let through = [
        at(0.0, 0.0),
        at(10.0, 8.0),
        at(20.0, -4.0),
        at(30.0, 6.0),
        at(40.0, 0.0),
    ];

    let fit = sketch.add_spline_of(&through, SplineKind::fit(false));
    let points = points_of(&sketch, fit);

    let (handle, _) = sketch.add_spline_handle(fit, points[4]).unwrap();
    let post = upright(&mut sketch, 25.0);
    let whole = sketch.spline(fit).unwrap();

    assert_eq!(sketch.trim(fit, at(39.0, 0.0)), Ok(Trimmed::Shortened));

    assert!(!kind_of(&sketch, fit).passes_its_points());

    assert_lies_on(&sketch.spline(fit).unwrap(), &whole);

    assert!(!has(
        &sketch,
        &Constraint::SplineHandle {
            spline: fit,
            line: handle
        }
    ));
    assert!(sketch.entity(post).is_some());

    assert_solves_in_place(&sketch);
}

#[test]
fn a_spline_joined_at_its_trimmed_end_loses_the_tangent_there_and_keeps_the_other() {
    let mut sketch = Sketch::new(Plane::XY);

    let spline = sketch.add_spline(&wavy());
    let (start, end) = ends(&sketch, spline);
    let before = sketch.add_line(at(-10.0, -20.0), at(0.0, 0.0));
    let after = sketch.add_line(at(40.0, 0.0), at(50.0, 20.0));

    let (before_end, after_start) = match (sketch.entity(before), sketch.entity(after)) {
        (Some(Entity::Line { end, .. }), Some(Entity::Line { start, .. })) => (*end, *start),
        _ => panic!("expected lines"),
    };

    sketch
        .add_constraint(Constraint::Coincident(before_end, start))
        .unwrap();
    sketch
        .add_constraint(Constraint::Coincident(after_start, end))
        .unwrap();

    let kept = sketch
        .add_constraint(Constraint::Tangent(before, spline))
        .unwrap();
    let lost = sketch
        .add_constraint(Constraint::Tangent(spline, after))
        .unwrap();

    upright(&mut sketch, 30.0);

    assert_eq!(sketch.trim(spline, at(38.0, 0.0)), Ok(Trimmed::Shortened));

    assert!(sketch.constraint(kept).is_some());
    assert!(sketch.constraint(lost).is_none());
}

#[test]
fn an_angle_to_a_spline_joined_at_its_trimmed_end_goes_and_the_one_at_the_other_end_stays() {
    let mut sketch = Sketch::new(Plane::XY);

    let spline = sketch.add_spline(&wavy());
    let (start, end) = ends(&sketch, spline);
    let before = sketch.add_line(at(-10.0, -20.0), at(0.0, 0.0));
    let after = sketch.add_line(at(40.0, 0.0), at(50.0, 20.0));

    let (before_end, after_start) = match (sketch.entity(before), sketch.entity(after)) {
        (Some(Entity::Line { end, .. }), Some(Entity::Line { start, .. })) => (*end, *start),
        _ => panic!("expected lines"),
    };

    sketch
        .add_constraint(Constraint::Coincident(before_end, start))
        .unwrap();
    sketch
        .add_constraint(Constraint::Coincident(after_start, end))
        .unwrap();

    let angle = |line: EntityId, degrees: f64| Constraint::Angle {
        from: spline,
        to: line,
        reversed: false,
        value: Expression::Measure(degrees, Unit::Degree),
    };
    let before_value = sketch.measured(&angle(before, 0.0)).unwrap();
    let after_value = sketch.measured(&angle(after, 0.0)).unwrap();

    let kept = sketch.add_constraint(angle(before, before_value)).unwrap();
    let lost = sketch.add_constraint(angle(after, after_value)).unwrap();

    upright(&mut sketch, 30.0);

    assert_eq!(sketch.trim(spline, at(38.0, 0.0)), Ok(Trimmed::Shortened));

    assert!(sketch.constraint(kept).is_some());
    assert!(sketch.constraint(lost).is_none());

    assert_solves_in_place(&sketch);
}

#[test]
fn a_spline_end_extends_along_its_own_curve_to_the_line_in_its_way() {
    let mut sketch = Sketch::new(Plane::XY);

    let spline = sketch.add_spline(&wavy());
    let wall = upright(&mut sketch, 44.0);
    let whole = sketch.spline(spline).unwrap();
    let (start, end) = ends(&sketch, spline);

    let extension = sketch.extend(spline, at(39.0, 0.0)).unwrap();

    assert_eq!(extension.end, end);
    assert_eq!(extension.target, wall);
    assert_eq!(ends(&sketch, spline), (start, end));
    assert!((sketch.point(end).unwrap().x - at(44.0, 0.0).x).abs() < 1e-7);
    assert!(has(&sketch, &Constraint::Coincident(end, wall)));

    let longer = sketch.spline(spline).unwrap();

    assert_lies_on(&whole, &longer);

    assert_eq!(kind_of(&sketch, spline), SplineKind::OPEN);

    assert_solves_in_place(&sketch);
}

#[test]
fn a_long_spline_extends_its_last_span_exactly() {
    let mut sketch = Sketch::new(Plane::XY);

    let spline = sketch.add_spline(&long_wave());
    let wall = upright(&mut sketch, 66.0);
    let whole = sketch.spline(spline).unwrap();
    let inner = points_of(&sketch, spline)[2];

    let extension = sketch.extend(spline, at(59.0, 0.0)).unwrap();

    assert_eq!(extension.target, wall);

    let SplineKind::Piece { lead, trail } = kind_of(&sketch, spline) else {
        panic!("expected a piece, found {:?}", kind_of(&sketch, spline));
    };

    assert!((lead - 1.0).abs() < 1e-12 && trail > 1.0, "{lead} {trail}");
    assert!(points_of(&sketch, spline).contains(&inner));
    assert!(kind_of(&sketch, spline).knots_stay_apart(points_of(&sketch, spline).len()));

    assert_lies_on(&whole, &sketch.spline(spline).unwrap());
    assert_solves_in_place(&sketch);
}

#[test]
fn a_fit_spline_extends_through_its_old_end() {
    let mut sketch = Sketch::new(Plane::XY);
    let through = [at(0.0, 0.0), at(10.0, 8.0), at(20.0, -4.0), at(30.0, 0.0)];

    let fit = sketch.add_spline_of(&through, SplineKind::fit(false));
    let wall = upright(&mut sketch, 40.0);
    let (_, end) = ends(&sketch, fit);

    sketch.extend(fit, at(29.0, 0.0)).unwrap();

    let points = points_of(&sketch, fit);

    assert_eq!(points.len(), 5);
    assert_eq!(points.last(), Some(&end));

    let old_end = sketch.point(points[3]).unwrap();

    assert!(old_end.distance(at(30.0, 0.0)) < EXACT);
    assert!((sketch.point(end).unwrap().x - at(40.0, 0.0).x).abs() < 1e-7);
    assert!(has(&sketch, &Constraint::Coincident(end, wall)));

    assert_solves_in_place(&sketch);
}

#[test]
fn an_end_running_on_past_every_curve_is_not_extended() {
    let mut sketch = Sketch::new(Plane::XY);

    let spline = sketch.add_spline(&wavy());

    upright(&mut sketch, 50.0);

    assert!(matches!(
        sketch.extend(spline, at(39.0, 0.0)),
        Err(ExtendError::NothingToReach { .. })
    ));
}

#[test]
fn a_closed_spline_is_not_extended() {
    let mut sketch = Sketch::new(Plane::XY);

    let closed = sketch.add_spline_of(
        &[at(0.0, 0.0), at(10.0, 0.0), at(5.0, 10.0)],
        SplineKind::Control { closed: true },
    );

    upright(&mut sketch, 30.0);

    assert!(matches!(
        sketch.extend(closed, at(10.0, 0.0)),
        Err(ExtendError::Closed { .. })
    ));
}

#[test]
fn a_spline_crossing_nothing_is_deleted_with_its_points() {
    let mut sketch = Sketch::new(Plane::XY);

    let spline = sketch.add_spline(&wavy());
    let points = points_of(&sketch, spline);

    assert_eq!(sketch.trim(spline, at(20.0, 0.0)), Ok(Trimmed::Deleted));

    assert!(sketch.entity(spline).is_none());
    assert!(points.iter().all(|point| sketch.entity(*point).is_none()));
    assert!(matches!(
        sketch.trim(spline, at(20.0, 0.0)),
        Err(TrimError::NoSuchCurve(_))
    ));
}

#[test]
fn a_point_on_a_trimmed_spline_follows_the_piece_it_lies_on() {
    let mut sketch = Sketch::new(Plane::XY);

    let spline = sketch.add_spline(&wavy());

    upright(&mut sketch, 12.0);
    upright(&mut sketch, 28.0);

    let whole = sketch.spline(spline).unwrap();
    let [middle, far] = [0.5, 0.9].map(|parameter| sketch.add_point(whole.point_at(parameter)));
    let on_middle = sketch
        .add_constraint(Constraint::Coincident(middle, spline))
        .unwrap();

    sketch
        .add_constraint(Constraint::Coincident(far, spline))
        .unwrap();

    let Ok(Trimmed::Split { piece }) = sketch.trim(spline, whole.point_at(0.5)) else {
        panic!("expected a split");
    };

    assert!(sketch.constraint(on_middle).is_none());
    assert!(has(&sketch, &Constraint::Coincident(far, piece)));
    assert!(!has(&sketch, &Constraint::Coincident(far, spline)));

    assert_solves_in_place(&sketch);
}

fn closed_fit_loop(sketch: &mut Sketch, spacing: FitSpacing) -> EntityId {
    sketch.add_spline_of(
        &[
            at(-20.0, 0.0),
            at(0.0, -20.0),
            at(20.0, 0.0),
            at(5.0, 15.0),
            at(-10.0, 18.0),
        ],
        SplineKind::Fit {
            closed: true,
            spacing,
        },
    )
}

fn assert_cut_exactly_from(sketch: &Sketch, opened: EntityId, whole: &BSpline, case: &str) {
    let piece = sketch.spline(opened).unwrap();
    let (start, end) = ends(sketch, opened);

    let (start, end) = (sketch.point(start).unwrap(), sketch.point(end).unwrap());
    let size = whole
        .control_points()
        .iter()
        .map(|point| point.abs().max_element())
        .fold(0.0, f64::max);

    let from = closest_spline_parameter(whole, start);
    let to = closest_spline_parameter(whole, end);

    let to = if to <= from { to + 1.0 } else { to };

    assert!(distance_from(whole, start) < EXACT * size, "{case}");
    assert!(distance_from(whole, end) < EXACT * size, "{case}");
    assert!(piece.point_at(0.0).distance(start) < EXACT * size, "{case}");
    assert!(piece.point_at(1.0).distance(end) < EXACT * size, "{case}");

    for index in 0..=SAMPLES {
        let share = index as f64 / SAMPLES as f64;
        let along = (from + (to - from) * share).rem_euclid(1.0);

        let off = piece.point_at(share).distance(whole.point_at(along));

        assert!(off < EXACT * size, "{case}: {off} off at {share}");
    }
}

#[test]
fn a_closed_fit_spline_trimmed_open_keeps_exactly_the_curve_left_across_its_seam_or_not() {
    for spacing in [FitSpacing::Centripetal, FitSpacing::Even] {
        for (post_x, removed, across_seam) in
            [(10.0, at(20.0, 0.0), true), (-10.0, at(-20.0, 0.0), false)]
        {
            let mut sketch = Sketch::new(Plane::XY);

            let fit = closed_fit_loop(&mut sketch, spacing);
            let points = points_of(&sketch, fit);
            let post = upright(&mut sketch, post_x);
            let whole = sketch.spline(fit).unwrap();

            assert_eq!(sketch.trim(fit, removed), Ok(Trimmed::Opened));

            let case = format!("{spacing:?} spline cut at x = {post_x}");
            let (start, end) = ends(&sketch, fit);
            let opened = sketch.spline(fit).unwrap();

            assert!(!kind_of(&sketch, fit).is_closed(), "{case}");
            assert!(!kind_of(&sketch, fit).passes_its_points(), "{case}");
            assert_eq!(
                distance_from(&opened, at(-20.0, 0.0)) < EXACT,
                across_seam,
                "{case}"
            );

            for point in [start, end] {
                assert!(
                    (sketch.point(point).unwrap().x - at(post_x, 0.0).x).abs() < 1e-7,
                    "{case}"
                );
                assert!(has(&sketch, &Constraint::Coincident(point, post)), "{case}");
            }

            for point in points {
                assert!(sketch.entity(point).is_none(), "{case}");
            }

            assert_cut_exactly_from(&sketch, fit, &whole, &case);
            assert_solves_in_place(&sketch);
        }
    }
}

#[test]
fn a_closed_fit_spline_opened_across_its_seam_turns_the_handles_left_on_it_into_tangents() {
    let mut sketch = Sketch::new(Plane::XY);

    let fit = closed_fit_loop(&mut sketch, FitSpacing::Centripetal);
    let points = points_of(&sketch, fit);

    let (kept, _) = sketch.add_spline_handle(fit, points[0]).unwrap();
    let (cut, _) = sketch.add_spline_handle(fit, points[2]).unwrap();
    let held = sketch.point(points[0]).unwrap();

    upright(&mut sketch, 10.0);

    let whole = sketch.spline(fit).unwrap();

    assert_eq!(sketch.trim(fit, at(20.0, 0.0)), Ok(Trimmed::Opened));

    assert!(!kind_of(&sketch, fit).passes_its_points());
    assert!(sketch.spline_handles(fit).is_empty());
    assert!(!points_of(&sketch, fit).contains(&points[0]));
    assert_eq!(sketch.point(points[0]), Some(held));
    assert!(has(&sketch, &Constraint::Coincident(points[0], fit)));
    assert!(has(&sketch, &Constraint::Tangent(kept, fit)));
    assert!(!has(&sketch, &Constraint::Tangent(cut, fit)));
    assert!(!has(
        &sketch,
        &Constraint::SplineHandle {
            spline: fit,
            line: cut
        }
    ));
    assert!(tangent_off(&sketch, fit, kept, points[0]) < EXACT);

    assert_cut_exactly_from(&sketch, fit, &whole, "handled");
    assert_solves_in_place(&sketch);
}

#[test]
fn a_conic_extends_along_its_own_curve() {
    let mut sketch = Sketch::new(Plane::XY);

    let conic = sketch.add_spline_of(
        &[at(0.0, 0.0), at(20.0, 30.0), at(40.0, 0.0)],
        SplineKind::Conic { rho: 0.4 },
    );
    let floor = sketch.add_line(at(-20.0, -10.0), at(80.0, -10.0));
    let whole = sketch.spline(conic).unwrap();
    let (_, end) = ends(&sketch, conic);

    let extension = sketch.extend(conic, at(39.0, 1.0)).unwrap();

    assert_eq!(extension.target, floor);
    assert!((sketch.point(end).unwrap().y - at(0.0, -10.0).y).abs() < 1e-7);

    let SplineKind::Conic { rho } = kind_of(&sketch, conic) else {
        panic!("expected a conic");
    };

    assert!(SplineKind::rho_is_valid(rho) && rho != 0.4);

    assert_lies_on(&whole, &sketch.spline(conic).unwrap());
    assert_solves_in_place(&sketch);
}

fn offset_once(sketch: &mut Sketch, curve: EntityId, by: f64) -> EntityId {
    let made = sketch
        .offset(
            &[curve],
            Side::Left,
            by,
            Expression::Measure(by, Unit::Millimetre),
        )
        .unwrap();
    let [offset] = made.as_slice() else {
        panic!("expected one spline, found {made:?}");
    };
    *offset
}

#[test]
fn a_closed_spline_lying_all_along_another_is_cut_by_the_axes_alone_in_bounded_work() {
    let mut sketch = Sketch::new(Plane::XY);

    let drawn = sketch.add_spline_of(
        &[
            Point2::new(-3.999999, 7.0),
            Point2::new(5.5, 5.5),
            Point2::new(-6.9999, -11.5),
        ],
        SplineKind::Control { closed: true },
    );
    let first = offset_once(&mut sketch, drawn, 10.999999);
    let second = offset_once(&mut sketch, drawn, 10.999999);

    let (pieces, work) = tally::measure(|| sketch.trim_pieces(first).unwrap());
    let (trimmed, trim_work) = tally::measure(|| sketch.trim(second, Point2::new(12.7, 1.2)));

    assert_eq!(pieces.len(), 4);
    assert!(
        pieces
            .iter()
            .filter_map(|piece| piece.start)
            .all(|cut| cut.cutter.is_reference()),
        "{pieces:?}"
    );
    assert!(
        work < COINCIDENT_TRIM_WORK,
        "{work} units to find the pieces"
    );

    assert_eq!(trimmed, Ok(Trimmed::Opened));
    assert!(
        trim_work < COINCIDENT_TRIM_WORK,
        "{trim_work} units to trim"
    );
}

#[test]
fn offsets_of_offsets_of_a_folded_fit_spline_are_broken_and_trimmed_in_bounded_work() {
    let mut sketch = Sketch::new(Plane::XY);

    let folded = sketch.add_spline_of(
        &[
            Point2::new(0.0, 8.0),
            Point2::new(-8.000001, -8.5),
            Point2::new(0.0, 8.0),
            Point2::new(2.5, -12.000001),
        ],
        SplineKind::Fit {
            closed: false,
            spacing: FitSpacing::Even,
        },
    );
    let first = offset_once(&mut sketch, folded, 7.99998);

    offset_once(&mut sketch, first, 7.99998);

    let again = offset_once(&mut sketch, folded, 7.99998);

    offset_once(&mut sketch, again, 7.99998);

    let (broken, break_work) = tally::measure(|| sketch.break_curve(first));
    let (trimmed, trim_work) = tally::measure(|| sketch.trim(again, Point2::new(8.0, 9.499999)));

    assert!(broken.is_ok_and(|pieces| pieces.len() > 1));
    assert!(trimmed.is_ok());
    assert!(
        break_work < SPREAD_OFFSETS_WORK,
        "{break_work} units to break"
    );
    assert!(trim_work < SPREAD_OFFSETS_WORK, "{trim_work} units to trim");
}

#[test]
fn an_open_spline_lying_along_part_of_another_cuts_it_where_they_part() {
    let mut sketch = Sketch::new(Plane::XY);

    let points = wavy();
    let long = sketch.add_spline_of(&points, SplineKind::Control { closed: false });
    let short = sketch.add_spline_of(&points, SplineKind::Control { closed: false });
    let across = sketch.add_line(at(10.0, -30.0), at(10.0, 30.0));

    sketch.trim(short, at(1.0, 1.0)).unwrap();

    let on_the_line: Vec<_> = sketch
        .constraints()
        .filter(|(_, constraint)| constraint.entities().contains(&across))
        .map(|(id, _)| id)
        .collect();

    for constraint in on_the_line {
        sketch.remove_constraint(constraint).unwrap();
    }

    sketch.remove_unused_entity(across).unwrap();

    let parted = sketch.spline(short).unwrap().point_at(0.0);
    let pieces = sketch.trim_pieces(long).unwrap();

    let [kept, beyond] = pieces.as_slice() else {
        panic!("expected two pieces, found {pieces:?}");
    };
    let cut = kept.end.unwrap();

    assert_eq!(beyond.start, Some(cut));
    assert_eq!(cut.cutter, short);
    assert!(
        cut.position.distance(parted) < 1e-6,
        "cut at {} instead of {parted}",
        cut.position
    );
}

fn bump() -> [Point2; 4] {
    [
        at(0.0, 0.0),
        at(30.0, 60.0),
        at(170.0, 20.0),
        at(200.0, 0.0),
    ]
}

const SHORT_PIECE: (f64, f64) = (0.4, 0.4 + 1.0 / 300.0);

fn bezier_piece(points: [Point2; 4], (from, to): (f64, f64)) -> Vec<Point2> {
    let blossom = |arguments: [f64; 3]| {
        let mut level = points.to_vec();

        for argument in arguments {
            level = level
                .windows(2)
                .map(|pair| pair[0] + (pair[1] - pair[0]) * argument)
                .collect();
        }
        level[0]
    };
    vec![
        blossom([from, from, from]),
        blossom([from, from, to]),
        blossom([from, to, to]),
        blossom([to, to, to]),
    ]
}

#[test]
fn a_copy_of_a_piece_of_a_spline_meets_it_only_at_the_ends_of_the_copy() {
    let long = BSpline::clamped(bump().to_vec()).unwrap();
    let tolerance = 1e-7 * 300.0;

    for piece in [SHORT_PIECE, (0.2, 0.7)] {
        let copy = BSpline::clamped(bezier_piece(bump(), piece)).unwrap();

        let on_long = spline_spline(&long, &copy, tolerance);
        let on_copy = spline_spline(&copy, &long, tolerance);

        assert_eq!(on_long.len(), 2, "{piece:?}: {on_long:?}");

        for end in [copy.point_at(0.0), copy.point_at(1.0)] {
            assert!(
                on_long.iter().any(|point| point.distance(end) < EXACT),
                "{piece:?}: {end} not in {on_long:?}"
            );
        }

        assert!(on_copy.is_empty(), "{piece:?}: {on_copy:?}");
    }
}

#[test]
fn a_short_copy_lying_on_a_spline_costs_work_linear_in_the_samples_of_both() {
    let long = BSpline::clamped(bump().to_vec()).unwrap();
    let copy = BSpline::clamped(bezier_piece(bump(), SHORT_PIECE)).unwrap();
    let across = BSpline::clamped(vec![at(100.0, -10.0), at(90.0, 30.0), at(110.0, 60.0)]).unwrap();
    let tolerance = 1e-7 * 300.0;

    let (_, along_work) = tally::measure(|| spline_spline(&long, &copy, tolerance));
    let (crossed, across_work) = tally::measure(|| spline_spline(&long, &across, tolerance));

    let along_bound = (spline_samples(&long) + spline_samples(&copy)) * WORK_PER_SAMPLE;
    let across_bound = (spline_samples(&long) + spline_samples(&across)) * WORK_PER_SAMPLE;

    assert_eq!(crossed.len(), 1);
    assert!(
        along_work < along_bound,
        "{along_work} units along against {along_bound}"
    );
    assert!(
        across_work < across_bound,
        "{across_work} units across against {across_bound}"
    );
}

#[test]
fn a_short_copy_of_a_piece_of_a_spline_trims_and_breaks_it_only_at_the_ends_of_the_copy() {
    let mut sketch = Sketch::new(Plane::XY);

    let long = sketch.add_spline_of(&bump(), SplineKind::Control { closed: false });
    let copy = sketch.add_spline_of(
        &bezier_piece(bump(), SHORT_PIECE),
        SplineKind::Control { closed: false },
    );
    let copied = sketch.spline(copy).unwrap();
    let (start, end) = (copied.point_at(0.0), copied.point_at(1.0));

    let pieces = sketch.trim_pieces(long).unwrap();
    let copy_pieces = sketch.trim_pieces(copy).unwrap();

    assert_eq!(pieces.len(), 3, "{pieces:?}");
    assert_eq!(pieces[1].cutters(), vec![copy]);
    assert!(pieces[1].start.unwrap().position.distance(start) < 1e-6);
    assert!(pieces[1].end.unwrap().position.distance(end) < 1e-6);

    assert_eq!(copy_pieces.len(), 1);
    assert!(copy_pieces[0].is_whole());

    assert!(matches!(
        sketch.break_curve(copy),
        Err(BreakError::NoCrossing { .. })
    ));

    let broken = sketch.break_curve(long).unwrap();

    assert_eq!(broken.len(), 2, "{broken:?}");

    let ends_of = |spline: EntityId| {
        let curve = sketch.spline(spline).unwrap();
        (curve.point_at(0.0), curve.point_at(1.0))
    };
    let (first_start, first_end) = ends_of(long);
    let (middle_start, middle_end) = ends_of(broken[0]);
    let (last_start, last_end) = ends_of(broken[1]);

    assert!(first_start.distance(bump()[0]) < EXACT);
    assert!(first_end.distance(start) < 1e-6);
    assert!(middle_start.distance(start) < 1e-6);
    assert!(middle_end.distance(end) < 1e-6);
    assert!(last_start.distance(end) < 1e-6);
    assert!(last_end.distance(bump()[3]) < EXACT);
}

const SHORT_SPANS: [f64; 5] = [1.0, 1.0, 0.01, 1.0, 1.0];

fn parting_from_a_short_span(sketch: &mut Sketch, side: f64) -> EntityId {
    sketch.add_spline_of(
        &[
            at(0.0, 40.0 * side),
            at(10.0, 30.0 * side),
            at(20.0, 0.0),
            at(30.0, -2.0),
            at(40.0, -2.0),
            at(50.0, 0.0),
            at(60.0, 30.0 * side),
            at(70.0, 40.0 * side),
        ],
        SplineKind::Knotted {
            spans: SHORT_SPANS.to_vec(),
            closed: false,
        },
    )
}

#[test]
fn splines_sharing_one_short_span_trim_and_break_each_other_at_its_ends() {
    let mut sketch = Sketch::new(Plane::XY);

    let above = parting_from_a_short_span(&mut sketch, 1.0);
    let below = parting_from_a_short_span(&mut sketch, -1.0);
    let curve = sketch.spline(above).unwrap();
    let [start, end] = [curve.knots()[5], curve.knots()[6]].map(|knot| curve.point_at(knot));

    for (spline, other) in [(above, below), (below, above)] {
        let pieces = sketch.trim_pieces(spline).unwrap();

        assert_eq!(pieces.len(), 3, "{pieces:?}");
        assert_eq!(pieces[1].cutters(), vec![other]);
        assert!(pieces[1].start.unwrap().position.distance(start) < 1e-6);
        assert!(pieces[1].end.unwrap().position.distance(end) < 1e-6);
    }

    let broken = sketch.break_curve(above).unwrap();

    assert_eq!(broken.len(), 2, "{broken:?}");

    let ends_of = |spline: EntityId| {
        let curve = sketch.spline(spline).unwrap();
        (curve.point_at(0.0), curve.point_at(1.0))
    };
    let (first_start, first_end) = ends_of(above);
    let (middle_start, middle_end) = ends_of(broken[0]);
    let (last_start, last_end) = ends_of(broken[1]);

    assert!(first_start.distance(at(0.0, 40.0)) < EXACT);
    assert!(first_end.distance(start) < 1e-6);
    assert!(middle_start.distance(start) < 1e-6);
    assert!(middle_end.distance(end) < 1e-6);
    assert!(last_start.distance(end) < 1e-6);
    assert!(last_end.distance(at(70.0, 40.0)) < EXACT);
}

fn parting_slowly_from_a_long_stretch(sketch: &mut Sketch, side: f64) -> EntityId {
    sketch.add_spline_of(
        &[
            at(0.0, 6.0 * side),
            at(10.0, side),
            at(20.0, 0.0),
            at(30.0, -2.0),
            at(40.0, -2.0),
            at(50.0, 0.0),
            at(60.0, 2.0),
            at(70.0, 2.0),
            at(80.0, 0.0),
            at(90.0, side),
            at(100.0, 6.0 * side),
        ],
        SplineKind::Knotted {
            spans: vec![1.0; 8],
            closed: false,
        },
    )
}

#[test]
fn splines_parting_slowly_from_a_long_shared_stretch_trim_and_break_each_other_at_its_knots() {
    let mut sketch = Sketch::new(Plane::XY);

    let above = parting_slowly_from_a_long_stretch(&mut sketch, 1.0);
    let below = parting_slowly_from_a_long_stretch(&mut sketch, -1.0);
    let curve = sketch.spline(above).unwrap();
    let [start, end] = [curve.knots()[5], curve.knots()[9]].map(|knot| curve.point_at(knot));

    assert_eq!((curve.knots()[5], curve.knots()[9]), (0.25, 0.75));

    for (spline, other) in [(above, below), (below, above)] {
        let pieces = sketch.trim_pieces(spline).unwrap();

        assert_eq!(pieces.len(), 3, "{pieces:?}");
        assert_eq!(pieces[1].cutters(), vec![other]);
        assert!(pieces[1].start.unwrap().position.distance(start) < 1e-6);
        assert!(pieces[1].end.unwrap().position.distance(end) < 1e-6);
    }

    let broken = sketch.break_curve(above).unwrap();

    assert_eq!(broken.len(), 2, "{broken:?}");

    let ends_of = |spline: EntityId| {
        let curve = sketch.spline(spline).unwrap();
        (curve.point_at(0.0), curve.point_at(1.0))
    };
    let (first_start, first_end) = ends_of(above);
    let (middle_start, middle_end) = ends_of(broken[0]);
    let (last_start, last_end) = ends_of(broken[1]);

    assert!(first_start.distance(at(0.0, 6.0)) < EXACT);
    assert!(first_end.distance(start) < 1e-6);
    assert!(middle_start.distance(start) < 1e-6);
    assert!(middle_end.distance(end) < 1e-6);
    assert!(last_start.distance(end) < 1e-6);
    assert!(last_end.distance(at(100.0, 6.0)) < EXACT);
}

#[derive(Clone, Copy, Debug)]
enum Cutting {
    Trim,
    Split,
    Break,
}

#[derive(Clone, Copy, Debug)]
enum ThirdPoint {
    Coincident,
    Handle,
}

fn five_point_fit(sketch: &mut Sketch) -> EntityId {
    sketch.add_spline_of(
        &[
            at(0.0, 0.0),
            at(10.0, 8.0),
            at(20.0, -4.0),
            at(30.0, 6.0),
            at(40.0, 0.0),
        ],
        SplineKind::fit(false),
    )
}

fn cut_fit(sketch: &mut Sketch, fit: EntityId, cutting: Cutting) {
    match cutting {
        Cutting::Trim => {
            upright(sketch, 25.0);

            assert_eq!(sketch.trim(fit, at(39.0, 0.0)), Ok(Trimmed::Shortened));
        }

        Cutting::Split => {
            let curve = sketch.spline(fit).unwrap();
            let cut = sketch.add_point(curve.point_at(0.8));

            sketch
                .add_constraint(Constraint::Coincident(cut, fit))
                .unwrap();
            sketch.split_at(fit, cut).unwrap();
        }

        Cutting::Break => {
            upright(sketch, 25.0);

            assert_eq!(sketch.break_curve(fit).unwrap().len(), 1);
        }
    }
}

fn tangent_off(sketch: &Sketch, spline: EntityId, line: EntityId, anchor: EntityId) -> f64 {
    let curve = sketch.spline(spline).unwrap();
    let (start, end) = sketch.line_endpoints(line).unwrap();
    let anchor = sketch.point(anchor).unwrap();

    let [tangent, _] = curve.derivatives(closest_spline_parameter(&curve, anchor));
    let along = (end - start).normalize();
    along.perp_dot(tangent.normalize()).abs()
}

#[test]
fn a_fit_spline_cut_with_its_third_point_held_keeps_its_shape_and_the_hold() {
    for cutting in [Cutting::Trim, Cutting::Split, Cutting::Break] {
        for third in [ThirdPoint::Coincident, ThirdPoint::Handle] {
            let mut sketch = Sketch::new(Plane::XY);

            let fit = five_point_fit(&mut sketch);
            let held = points_of(&sketch, fit)[2];
            let position = sketch.point(held).unwrap();

            let holding = match third {
                ThirdPoint::Coincident => {
                    let lone = sketch.add_point(position);

                    sketch
                        .add_constraint(Constraint::Coincident(held, lone))
                        .unwrap();
                    lone
                }

                ThirdPoint::Handle => sketch.add_spline_handle(fit, held).unwrap().0,
            };
            let whole = sketch.spline(fit).unwrap();

            cut_fit(&mut sketch, fit, cutting);

            let case = format!("{cutting:?} with a {third:?} on the third point");

            assert!(!kind_of(&sketch, fit).passes_its_points(), "{case}");
            assert!(!points_of(&sketch, fit).contains(&held), "{case}");
            assert!(has(&sketch, &Constraint::Coincident(held, fit)), "{case}");
            assert_eq!(sketch.point(held), Some(position), "{case}");

            assert_lies_on(&sketch.spline(fit).unwrap(), &whole);

            match third {
                ThirdPoint::Coincident => {
                    assert!(
                        has(&sketch, &Constraint::Coincident(held, holding)),
                        "{case}"
                    );
                }

                ThirdPoint::Handle => {
                    assert!(sketch.spline_handles(fit).is_empty(), "{case}");
                    assert!(has(&sketch, &Constraint::Tangent(holding, fit)), "{case}");
                    assert!(tangent_off(&sketch, fit, holding, held) < EXACT, "{case}");

                    let tangent = sketch
                        .constraints()
                        .find(|(_, constraint)| **constraint == Constraint::Tangent(holding, fit))
                        .map(|(id, _)| id)
                        .unwrap();
                    let mut untouched = sketch.clone();

                    untouched.remove_constraint(tangent).unwrap();

                    let freedom = |sketch: &Sketch| solve(sketch).solution.degrees_of_freedom();

                    assert_eq!(freedom(&sketch) + 1, freedom(&untouched), "{case}");
                }
            }

            let solved = solve(&sketch).geometry;

            assert!(
                distance_from(&solved.spline(fit).unwrap(), solved.point(held).unwrap()) < EXACT,
                "{case}"
            );

            match third {
                ThirdPoint::Coincident => {
                    let apart = solved
                        .point(held)
                        .unwrap()
                        .distance(solved.point(holding).unwrap());

                    assert!(apart < EXACT, "{case}");
                }

                ThirdPoint::Handle => {
                    assert!(tangent_off(&solved, fit, holding, held) < EXACT, "{case}");
                }
            }

            assert_solves_in_place(&sketch);
            assert_solves_in_place(&solved);
        }
    }
}
