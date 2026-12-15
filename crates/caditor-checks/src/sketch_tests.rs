use std::{
    fs,
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

use arbitrary::Unstructured;
use caditor_geometry::Plane;
use caditor_sketch::{Constraint, Entity, FitSpacing, Sketch, SplineKind, fuzzing::measure_work};

use crate::{
    seeded::{cases, for_each_case, replay_case},
    sketch::{no_parameters, regraded, sketch},
    sketch_edit::{EditKind, Tally, edited_sketch},
};

const POLL_LIMIT: u64 = 5_000_000;
const SOLVING_CASES: u64 = 3000;
const FEWEST_SOLVED: usize = 300;
const LARGEST_SHIFT: f64 = 1e-3;
const REPEATED_POINT_GAP: f64 = 1e-3;
const EDITING_CASES: u64 = 1500;
const FEWEST_EDITS_APPLIED: usize = 20;
const SPLIT_SEARCH_WORK: usize = 4_000_000;
const OFFSET_CROSSINGS_WORK: usize = 4_000_000;
const MOST_SPAN_RATIO: f64 = 9_007_199_254_740_992.0;
const KNOT_SPAN_CASES: u64 = 30_000;
const FEWEST_KNOTTED: u64 = 30;

fn has_a_closed_spaced_spline_through_one_point_twice(sketch: &Sketch) -> bool {
    sketch.entities().any(|(_, entity)| match entity {
        Entity::Spline {
            points,
            kind:
                SplineKind::Fit {
                    closed: true,
                    spacing: FitSpacing::Centripetal,
                },
        } => points.iter().enumerate().any(|(index, point)| {
            points
                .iter()
                .skip(index + 1)
                .any(|other| other == point || near(sketch, *point, *other))
        }),
        _ => false,
    })
}

fn near(
    sketch: &Sketch,
    first: caditor_sketch::EntityId,
    second: caditor_sketch::EntityId,
) -> bool {
    match (sketch.point(first), sketch.point(second)) {
        (Some(first), Some(second)) => first.distance(second) < REPEATED_POINT_GAP,
        _ => false,
    }
}

pub(crate) fn largest_shift(first: &Sketch, second: &Sketch) -> f64 {
    if first.entities().len() != second.entities().len() {
        return f64::INFINITY;
    }
    first
        .entities()
        .zip(second.entities())
        .map(|((own_id, own), (their_id, theirs))| {
            if own_id != their_id {
                return f64::INFINITY;
            }
            match (own, theirs) {
                (Entity::Point(own), Entity::Point(theirs)) => own.distance(*theirs),

                (Entity::Circle { radius: own, .. }, Entity::Circle { radius: theirs, .. }) => {
                    (own - theirs).abs()
                }

                (
                    Entity::Ellipse {
                        minor_radius: own, ..
                    },
                    Entity::Ellipse {
                        minor_radius: theirs,
                        ..
                    },
                ) => (own - theirs).abs(),
                _ => 0.0,
            }
        })
        .fold(0.0, f64::max)
}

fn solve(sketch: &Sketch) -> Option<caditor_sketch::Solved> {
    let polls = AtomicU64::new(0);
    let cancelled = || polls.fetch_add(1, Ordering::Relaxed) >= POLL_LIMIT;
    sketch.solve(&no_parameters, &cancelled).ok()
}

#[test]
fn solving_the_same_sketch_twice_gives_the_same_geometry() {
    let mut solved = 0;

    for_each_case("deterministic solving", SOLVING_CASES, |_, input| {
        let Ok(drawn) = sketch(input, Plane::XY) else {
            return;
        };
        let (Some(first), Some(second)) = (solve(&drawn), solve(&drawn)) else {
            return;
        };

        assert!(
            first.geometry.same_geometry(&second.geometry),
            "two solves of one sketch gave different geometry"
        );
        assert_eq!(
            first.solution.degrees_of_freedom(),
            second.solution.degrees_of_freedom()
        );

        solved += 1;
    });

    assert!(
        solved >= FEWEST_SOLVED,
        "only {solved} sketches solved, so the generators no longer reach enough"
    );
}

fn solve_again(
    first: &caditor_sketch::Solved,
) -> Result<caditor_sketch::Solved, caditor_sketch::SketchError> {
    let polls = AtomicU64::new(0);
    let cancelled = || polls.fetch_add(1, Ordering::Relaxed) >= POLL_LIMIT;
    first
        .geometry
        .solve_from(&no_parameters, &cancelled, &[], Some(&first.memo))
}

fn solves_again(input: &mut Unstructured) {
    let Ok(drawn) = sketch(input, Plane::XY) else {
        return;
    };
    let Some(first) = solve(&drawn) else {
        return;
    };

    if let Err(error) = solve_again(&first) {
        panic!("a solved sketch could not be solved again: {error:?}");
    }
}

fn stays_put(input: &mut Unstructured) {
    let Ok(drawn) = sketch(input, Plane::XY) else {
        return;
    };

    solved_stays_put(&drawn);
}

fn solved_stays_put(drawn: &Sketch) {
    let Some(first) = solve(drawn) else {
        return;
    };
    let Ok(again) = solve_again(&first) else {
        return;
    };

    let shift = largest_shift(&first.geometry, &again.geometry);

    assert!(
        shift <= LARGEST_SHIFT,
        "a solved sketch moved by {shift} when solved again"
    );
}

#[test]
fn a_solved_sketch_solves_again_from_its_own_result() {
    for_each_case("solving again", SOLVING_CASES, |_, input| {
        solves_again(input)
    });
}

#[test]
fn a_conflict_of_a_nanometre_is_never_solved_once_and_refused_the_next_time() {
    replay_case(53733, |_, input| solves_again(input));
}

#[test]
fn a_solved_sketch_does_not_move_when_solved_again() {
    for_each_case("staying put", SOLVING_CASES, |_, input| stays_put(input));
}

fn graded_stays_put(input: &mut Unstructured) {
    let Ok(drawn) = sketch(input, Plane::XY) else {
        return;
    };
    let Ok(graded) = regraded(input, &drawn) else {
        return;
    };

    solved_stays_put(&graded);
}

#[test]
fn a_solved_sketch_of_splines_of_chosen_degrees_does_not_move_when_solved_again() {
    for_each_case("staying put with degrees", SOLVING_CASES, |_, input| {
        graded_stays_put(input)
    });
}

fn knot_spans(sketch: &Sketch) -> Vec<(bool, Vec<f64>)> {
    sketch
        .entities()
        .filter_map(|(_, entity)| match entity {
            Entity::Spline {
                kind: SplineKind::Knotted { spans, closed },
                ..
            } => Some((*closed, spans.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn every_knotted_spline_drawn_has_spans_a_sketch_can_hold() {
    let fewest = FEWEST_KNOTTED.saturating_mul(cases(KNOT_SPAN_CASES)) / KNOT_SPAN_CASES;
    let mut knotted: u64 = 0;

    for_each_case("knot spans", KNOT_SPAN_CASES, |_, input| {
        let Ok(drawn) = sketch(input, Plane::XY) else {
            return;
        };

        for (_, spans) in knot_spans(&drawn) {
            let shortest = spans.iter().copied().fold(f64::INFINITY, f64::min);
            let longest = spans.iter().copied().fold(0.0, f64::max);

            assert!(
                longest / shortest < MOST_SPAN_RATIO,
                "knot spans {spans:?} differ more than a sketch's ever do"
            );

            knotted += 1;
        }
    });

    assert!(
        knotted >= fewest,
        "only {knotted} knotted splines drawn, so the generators no longer reach enough"
    );
}

#[test]
fn a_closed_knotted_spline_held_from_a_corner_of_a_polygon_stays_put_when_solved_again() {
    replay_case(9747, |_, input| {
        let drawn = sketch(input, Plane::XY).unwrap();

        assert!(knot_spans(&drawn).iter().any(|(closed, _)| *closed));

        let graded = regraded(input, &drawn).unwrap();

        solved_stays_put(&graded);
    });
}

#[test]
fn a_point_level_with_a_crossing_at_a_splines_end_keeps_it_when_solved_again() {
    replay_case(22192, |_, input| stays_put(input));
}

#[test]
fn an_open_spline_of_four_fit_points_two_on_one_point_stays_put_when_solved_again() {
    replay_case(301558, |_, input| stays_put(input));
}

#[test]
fn a_spline_resting_its_tip_on_another_keeps_that_crossing_when_solved_again() {
    replay_case(352728, |_, input| stays_put(input));
}

#[test]
fn a_crossing_of_a_spline_with_a_line_beyond_its_end_stays_put_when_solved_again() {
    replay_case(254339, |_, input| {
        closed_spline_through_one_point_twice_stays_put(input)
    });
}

fn closed_spline_through_one_point_twice_stays_put(input: &mut Unstructured) {
    let drawn = sketch(input, Plane::XY).unwrap();

    assert!(has_a_closed_spaced_spline_through_one_point_twice(&drawn));

    solved_stays_put(&drawn);
}

#[test]
fn a_distance_held_at_the_tip_a_closed_spline_turns_back_at_stays_put_when_solved_again() {
    replay_case(269470, |_, input| {
        closed_spline_through_one_point_twice_stays_put(input)
    });
}

#[test]
fn a_closed_spline_doubling_back_along_a_segment_keeps_its_contacts_when_solved_again() {
    for seed in [173746, 257788] {
        replay_case(seed, |_, input| {
            closed_spline_through_one_point_twice_stays_put(input)
        });
    }
}

#[test]
fn a_closed_spline_tangent_to_a_line_at_a_fit_point_held_on_it_stays_put_when_solved_again() {
    replay_case(306204, |_, input| {
        closed_spline_through_one_point_twice_stays_put(input)
    });
}

#[test]
fn a_point_held_on_an_open_centripetal_spline_through_three_points_stays_put_when_solved_again() {
    replay_case(55494, |_, input| stays_put(input));
}

#[test]
fn a_spacing_round_failing_with_its_fit_points_held_solves_from_the_round_start() {
    replay_case(290879, |_, input| {
        let drawn = sketch(input, Plane::XY).unwrap();

        let first = solve(&drawn).unwrap();
        let again = solve_again(&first).unwrap();

        assert!(largest_shift(&first.geometry, &again.geometry) <= LARGEST_SHIFT);
    });
}

#[test]
fn a_closed_spline_of_one_point_solves_again_from_its_own_result() {
    replay_case(407588, |_, input| solves_again(input));
}

#[test]
fn a_line_left_just_over_the_collapse_length_is_refused_the_first_time() {
    replay_case(246355, |_, input| solves_again(input));
}

#[test]
fn a_point_level_with_the_crossing_of_circles_solved_onto_one_another_stays_put() {
    for seed in [12821, 48899, 53753] {
        replay_case(seed, |_, input| stays_put(input));
    }
}

#[test]
fn a_point_on_a_direction_through_the_crossing_of_circles_solved_onto_one_another_stays_put() {
    replay_case(62097, |_, input| stays_put(input));
}

#[test]
fn a_point_on_a_direction_through_the_crossing_of_collinear_lines_stays_put() {
    replay_case(49857, |_, input| stays_put(input));
}

#[test]
fn a_centre_taking_the_middle_of_an_arc_closed_on_itself_stays_put() {
    replay_case(35380, |_, input| stays_put(input));
}

#[test]
fn a_spline_square_to_a_distance_at_its_end_keeps_that_end_when_solved_again() {
    replay_case(42213, |_, input| stays_put(input));
}

fn holds_every_spline_distance(input: &mut Unstructured) {
    let Ok(drawn) = sketch(input, Plane::XY) else {
        return;
    };
    let Some(solved) = solve(&drawn) else {
        return;
    };

    for (id, constraint) in solved.geometry.constraints() {
        let Constraint::Distance { from, to, .. } = constraint else {
            continue;
        };

        if solved.geometry.spline(*from).is_none() && solved.geometry.spline(*to).is_none() {
            continue;
        }

        let (Some(wanted), Some(measured)) = (
            solved.solution.dimension(id),
            solved.geometry.measured(constraint),
        ) else {
            continue;
        };

        assert!(
            (measured - wanted).abs() <= LARGEST_SHIFT,
            "{id:?} was solved at {measured} mm instead of {wanted} mm"
        );
    }
}

#[test]
fn a_distance_from_a_spline_to_a_line_it_crosses_is_never_solved_short_of_its_value() {
    replay_case(22573, |_, input| holds_every_spline_distance(input));
    replay_case(22573, |_, input| stays_put(input));
}

#[test]
fn a_sketch_spline_degree_is_never_one_the_kernel_cannot_hold() {
    assert_eq!(
        caditor_sketch::MAX_DEGREE,
        caditor_kernel::MAX_SPLINE_DEGREE
    );
}

#[test]
fn every_sketch_edit_keeps_its_use_counts_or_refuses_without_a_change() {
    let mut tally = Tally::default();

    for_each_case("sketch edits", EDITING_CASES, |_, input| {
        if let Ok(case) = edited_sketch(input, Plane::XY) {
            tally.add(&case);
        }
    });

    for kind in EditKind::ALL {
        let applied = tally.applied.get(&kind).copied().unwrap_or_default();

        assert!(
            applied >= FEWEST_EDITS_APPLIED,
            "only {applied} edits of kind {kind:?} were applied, so the generators no longer reach enough"
        );
    }
}

#[test]
fn every_sketch_edit_input_kept_in_the_regression_folder_still_holds() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("regressions/sketch_edit");
    let mut replayed = 0;

    for entry in fs::read_dir(&folder).unwrap() {
        let path = entry.unwrap().path();
        let bytes = fs::read(&path).unwrap();

        let edited = edited_sketch(&mut Unstructured::new(&bytes), Plane::XY);

        assert!(edited.is_ok(), "{} ran out of input", path.display());

        replayed += 1;
    }

    assert!(replayed > 0, "{} holds no input", folder.display());
}

#[test]
fn a_split_looks_for_its_point_among_the_fit_points_of_long_offsets_in_bounded_work() {
    let bytes = fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("regressions/sketch_edit/split-search-among-offsets-of-a-fit-spline.bin"),
    )
    .unwrap();

    let (edited, work) = measure_work(|| edited_sketch(&mut Unstructured::new(&bytes), Plane::XY));

    assert!(
        edited.is_ok_and(|tally| {
            tally.applied.contains_key(&EditKind::Split)
                || tally.refused.contains_key(&EditKind::Split)
        }),
        "the input no longer reaches a split"
    );
    assert!(work < SPLIT_SEARCH_WORK, "{work} units to replay the edits");
}

#[test]
fn a_break_and_trims_among_offsets_of_offsets_of_a_fit_spline_replay_in_bounded_work() {
    let bytes = fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join(
        "regressions/sketch_edit/break-and-trims-among-offsets-of-offsets-of-a-fit-spline.bin",
    ))
    .unwrap();

    let (edited, work) = measure_work(|| edited_sketch(&mut Unstructured::new(&bytes), Plane::XY));

    assert!(
        edited.is_ok_and(|tally| {
            tally.applied.get(&EditKind::Offset) == Some(&4)
                && tally.applied.contains_key(&EditKind::Break)
                && tally.applied.get(&EditKind::Trim) == Some(&2)
        }),
        "the input no longer offsets four times, then breaks and trims"
    );
    assert!(
        work < OFFSET_CROSSINGS_WORK,
        "{work} units to replay the edits"
    );
}

#[test]
fn a_point_held_on_a_closed_spline_retracing_itself_stays_put_when_solved_again() {
    replay_case(58798, |_, input| stays_put(input));
    replay_case(58798, |_, input| graded_stays_put(input));
}

#[test]
fn a_point_held_level_with_or_in_line_with_the_crossing_of_lines_sharing_an_end_stays_put() {
    for seed in [136950, 156554] {
        replay_case(seed, |_, input| stays_put(input));
    }
}

#[test]
fn a_distance_held_at_the_end_of_a_spline_through_a_repeated_last_point_stays_put() {
    replay_case(28472, |_, input| stays_put(input));
}

#[test]
fn a_point_held_on_the_tip_an_open_control_spline_turns_back_at_stays_put_when_solved_again() {
    replay_case(255652, |_, input| stays_put(input));
}

#[test]
fn a_polygon_with_a_side_of_no_length_tangent_to_a_circle_stays_put_when_solved_again() {
    replay_case(303229, |_, input| graded_stays_put(input));
}

#[test]
fn a_fit_spline_tangent_to_a_control_spline_collapsed_onto_its_point_stays_put_when_solved_again() {
    replay_case(169038, |_, input| stays_put(input));
    replay_case(169038, |_, input| graded_stays_put(input));
}
