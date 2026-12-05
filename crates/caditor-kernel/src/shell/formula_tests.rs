use std::collections::{BTreeMap, BTreeSet};

use super::formula::{Formula, Join, Readings, Side};

fn cycle(planes: &[usize], convex: &[bool]) -> Vec<Join> {
    planes
        .iter()
        .zip(planes.iter().cycle().skip(1))
        .zip(convex)
        .map(|((a, b), convex)| Join {
            planes: [*a, *b],
            convex: *convex,
        })
        .collect()
}

fn every(count: usize) -> BTreeSet<usize> {
    (0..count).collect()
}

#[test]
fn crossing_ridges_unite_the_two_ridges() {
    let joins = cycle(
        &[3, 0, 1, 3, 2, 1, 0, 2],
        &[false, true, false, true, false, true, false, true],
    );

    assert_eq!(
        Readings::new(every(4), joins).next(),
        Some(Formula::Any(vec![
            Formula::All(vec![Formula::Plane(0), Formula::Plane(1)]),
            Formula::All(vec![Formula::Plane(2), Formula::Plane(3)]),
        ]))
    );
}

#[test]
fn one_concave_edge_unites_its_faces_within_the_rest() {
    let joins = cycle(&[0, 1, 2, 3, 4], &[true, true, true, false, true]);

    assert_eq!(
        Readings::new(every(5), joins).next(),
        Some(Formula::All(vec![
            Formula::Plane(0),
            Formula::Plane(1),
            Formula::Plane(2),
            Formula::Any(vec![Formula::Plane(3), Formula::Plane(4)]),
        ]))
    );
}

#[test]
fn a_frame_corner_unites_its_bars_though_two_planes_come_round_twice() {
    let joins = cycle(
        &[0, 1, 2, 3, 1, 2],
        &[false, true, false, true, false, true],
    );
    let bars = Formula::Any(vec![
        Formula::All(vec![Formula::Plane(0), Formula::Plane(2)]),
        Formula::All(vec![Formula::Plane(1), Formula::Plane(2)]),
        Formula::All(vec![Formula::Plane(1), Formula::Plane(3)]),
    ]);

    assert_eq!(Readings::new(every(4), joins).next(), Some(bars));
}

#[test]
fn a_cycle_whose_convex_and_concave_edges_both_join_every_plane_is_read_by_no_formula() {
    let tangled = cycle(
        &[0, 1, 2, 3, 1, 0, 2, 3],
        &[true, true, true, false, true, false, true, false],
    );
    let both_ways = cycle(&[0, 1, 2, 1], &[true, true, false, false]);

    assert_eq!(Readings::new(every(4), tangled).next(), None);
    assert_eq!(Readings::new(every(3), both_ways).next(), None);
}

#[test]
fn a_seam_lies_inside_one_face_only_where_the_formula_turns_on_its_plane_alone() {
    let bars = Formula::Any(vec![
        Formula::All(vec![Formula::Plane(0), Formula::Plane(2)]),
        Formula::All(vec![Formula::Plane(1), Formula::Plane(2)]),
        Formula::All(vec![Formula::Plane(1), Formula::Plane(3)]),
    ]);
    let along = |seam: usize, other: usize, rest: [(usize, Side); 2]| {
        let mut sides = BTreeMap::from(rest);

        sides.insert(other, Side::Undecided);
        bars.alone(seam, &sides)
    };

    assert!(along(1, 2, [(0, Side::Outside), (3, Side::Inside)]));
    assert!(!along(2, 1, [(0, Side::Outside), (3, Side::Inside)]));
}

#[test]
fn a_corner_point_needs_the_formula_to_turn_on_each_of_its_planes() {
    let crossing = Formula::Any(vec![
        Formula::All(vec![Formula::Plane(0), Formula::Plane(1)]),
        Formula::All(vec![Formula::Plane(2), Formula::Plane(3)]),
    ]);
    let inside = BTreeMap::from([(1, Side::Inside)]);
    let outside = BTreeMap::from([(1, Side::Outside)]);
    let undecided = BTreeMap::from([(1, Side::Undecided)]);

    assert!(crossing.bounded_by(&[0, 2, 3], &inside));
    assert!(!crossing.bounded_by(&[0, 2, 3], &outside));
    assert!(crossing.bounded_by(&[0, 2, 3], &undecided));
}

#[test]
fn three_crossing_ridges_are_read_as_their_union_once_concave_edges_part_them_first() {
    let joins = cycle(
        &[0, 1, 2, 3, 4, 0, 5, 2, 1, 4, 3, 5],
        &[
            false, true, false, true, false, true, false, true, false, true, false, true,
        ],
    );
    let across = Formula::All(vec![
        Formula::Any(vec![
            Formula::Plane(0),
            Formula::Plane(1),
            Formula::Plane(4),
        ]),
        Formula::Any(vec![
            Formula::Plane(2),
            Formula::Plane(3),
            Formula::Plane(5),
        ]),
    ]);
    let ridges = Formula::Any(vec![
        Formula::All(vec![Formula::Plane(0), Formula::Plane(5)]),
        Formula::All(vec![Formula::Plane(1), Formula::Plane(2)]),
        Formula::All(vec![Formula::Plane(3), Formula::Plane(4)]),
    ]);

    let readings: Vec<Formula> = Readings::new(every(6), joins).collect();

    assert_eq!(readings, vec![across, ridges]);
}
