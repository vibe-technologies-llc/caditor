use caditor_geometry::{Point3, Vector3};

use super::{
    tests::{edge_through, fillet, run, spandrel},
    *,
};
use crate::{
    boolean::{BooleanOperation, boolean},
    fixtures::cuboid,
    measure::mass_properties_tessellating,
    naming::FaceOrigin,
    test_support::assert_watertight,
    tolerance::SamplingTolerance,
};

const EARLIER: f64 = 2.0;
const HEIGHT: f64 = 20.0;
const RISE: f64 = HEIGHT - EARLIER;
const QUADRATURE_CELLS: usize = 600;
const ROLLING_CELLS: usize = 160;
const PEAK_STEPS: usize = 24;
const VOLUME_TOLERANCE: f64 = 0.02;

fn rim_edges(solid: &Solid, (x, y): (f64, f64), z: f64) -> Vec<EdgeId> {
    vec![
        edge_through(solid, (x + 20.0, y, z)),
        edge_through(solid, (x + 40.0, y + 15.0, z)),
        edge_through(solid, (x + 20.0, y + 30.0, z)),
        edge_through(solid, (x, y + 15.0, z)),
    ]
}

fn uprights(solid: &Solid, (x, y): (f64, f64), z: f64) -> Vec<EdgeId> {
    [(0.0, 0.0), (40.0, 0.0), (40.0, 30.0), (0.0, 30.0)]
        .map(|(dx, dy)| edge_through(solid, (x + dx, y + dy, z)))
        .to_vec()
}

fn top_rounded_box() -> Solid {
    let solid = cuboid(Vector3::new(40.0, 30.0, HEIGHT));
    let top = rim_edges(&solid, (0.0, 0.0), HEIGHT);
    run(&solid, &top, fillet(EARLIER))
}

fn under_the_rounds(x: f64) -> f64 {
    if x < EARLIER {
        (EARLIER * EARLIER - (x - EARLIER).powi(2)).max(0.0).sqrt()
    } else {
        EARLIER
    }
}

fn corner_removed(limit: f64, upper: impl Fn(f64) -> f64) -> f64 {
    let step = limit / QUADRATURE_CELLS as f64;
    let half: f64 = (0..QUADRATURE_CELLS)
        .map(|index| {
            let x = (index as f64 + 0.5) * step;
            under_the_rounds(x) * (upper(x) - x).max(0.0) * step
        })
        .sum();
    2.0 * half
}

fn rounded_off(size: f64) -> f64 {
    let limit = size * (1.0 - std::f64::consts::FRAC_1_SQRT_2);
    let corner = corner_removed(limit, |x| {
        size - (size * size - (size - x).powi(2)).max(0.0).sqrt()
    });
    4.0 * (spandrel(size) * RISE + corner)
}

fn concave_peak(low: f64, high: f64, value: impl Fn(f64) -> f64) -> f64 {
    let (mut low, mut high) = (low, high);

    for _ in 0..PEAK_STEPS {
        let third = (high - low) / 3.0;

        if value(low + third) < value(high - third) {
            low += third;
        } else {
            high -= third;
        }
    }
    value(0.5 * (low + high))
}

fn under_the_rolling_ball(size: f64, (x, y): (f64, f64)) -> f64 {
    let inner = EARLIER - size;
    let lift = |at: f64| {
        if at >= EARLIER {
            inner
        } else {
            (inner * inner - (at - EARLIER).powi(2)).max(0.0).sqrt()
        }
    };
    let short = (size - y).max(0.0);
    let across = (size * size - short * short).max(0.0).sqrt();
    let (low, high) = ((x - across).max(size), x + across);

    if low > high {
        return 0.0;
    }
    concave_peak(low, high, |center_x| {
        let left = size * size - (center_x - x).powi(2);
        let half = left.max(0.0).sqrt();
        concave_peak((y - half).max(size), y + half, |center_y| {
            lift(center_x).min(lift(center_y)) + (left - (center_y - y).powi(2)).max(0.0).sqrt()
        })
    })
}

fn rolled_off(size: f64) -> f64 {
    let cell = EARLIER / ROLLING_CELLS as f64;
    let at = |index: usize| (index as f64 + 0.5) * cell;

    let corner: f64 = (0..ROLLING_CELLS)
        .flat_map(|across| (across..ROLLING_CELLS).map(move |along| (across, along)))
        .map(|(across, along)| {
            let top = under_the_rounds(at(across));
            let kept = under_the_rolling_ball(size, (at(across), at(along))).clamp(0.0, top);
            let mirrored = if across == along { 1.0 } else { 2.0 };
            mirrored * (top - kept) * cell * cell
        })
        .sum();
    4.0 * (spandrel(size) * RISE + corner)
}

fn bevelled_off(size: f64) -> f64 {
    let corner = corner_removed(size / 2.0, |x| size - x);
    4.0 * (size * size / 2.0 * RISE + corner)
}

fn ball_corner_off() -> f64 {
    let under_the_mitre = 16.0 / 3.0;
    let ball_octant = std::f64::consts::PI * EARLIER.powi(3) / 6.0;
    4.0 * (spandrel(EARLIER) * RISE + under_the_mitre - ball_octant)
}

fn volume(solid: &Solid) -> f64 {
    mass_properties_tessellating(solid, &SamplingTolerance::new(1e-4, 0.02).unwrap())
        .unwrap()
        .properties
        .volume
}

fn assert_valid(name: &str, solid: &Solid) {
    assert_eq!(solid.validate(), Ok(()), "{name}");

    assert_watertight(name, &solid.tessellate(&solid.default_tolerance()).unwrap());
}

fn assert_change(name: &str, before: f64, after: &Solid, expected: f64) {
    let found = (before - volume(after)).abs();

    assert!(
        (found - expected).abs() <= VOLUME_TOLERANCE,
        "{name}: changed by {found} instead of {expected}"
    );
}

fn sphere_corners(solid: &Solid) -> usize {
    solid
        .faces()
        .filter(|(_, face)| {
            matches!(face.surface(), Surface::Sphere(_))
                && face.origin() == Some(FaceOrigin::Fillet { feature: 60 })
        })
        .count()
}

#[test]
fn the_uprights_of_a_box_rounded_on_top_are_filleted_and_chamfered() {
    let topped = top_rounded_box();
    let before = volume(&topped);

    let verticals = uprights(&topped, (0.0, 0.0), RISE / 2.0);

    for size in [1.0, 2.0, 3.0] {
        let filleted = blend(&topped, &verticals, fillet(size), 60).unwrap();
        let chamfered = blend(
            &topped,
            &verticals,
            BlendShape::Chamfer { distance: size },
            60,
        )
        .unwrap();

        let rounded_name = format!("{size} mm fillet");
        let bevelled_name = format!("{size} mm chamfer");
        let expected = if size == EARLIER {
            ball_corner_off()
        } else if size < EARLIER {
            rolled_off(size)
        } else {
            rounded_off(size)
        };

        assert_valid(&rounded_name, &filleted);
        assert_change(&rounded_name, before, &filleted, expected);
        assert_valid(&bevelled_name, &chamfered);
        assert_change(&bevelled_name, before, &chamfered, bevelled_off(size));
    }
}

#[test]
fn uprights_filleted_as_the_top_was_end_in_the_ball_corners_of_a_box_filleted_at_once() {
    let solid = cuboid(Vector3::new(40.0, 30.0, HEIGHT));
    let topped = top_rounded_box();

    let mut every = rim_edges(&solid, (0.0, 0.0), HEIGHT);

    every.extend(uprights(&solid, (0.0, 0.0), HEIGHT / 2.0));

    let at_once = run(&solid, &every, fillet(EARLIER));
    let verticals = uprights(&topped, (0.0, 0.0), RISE / 2.0);
    let after = blend(&topped, &verticals, fillet(EARLIER), 60).unwrap();

    assert_valid("after", &after);

    assert_eq!(sphere_corners(&after), 4);
    assert_eq!(after.faces().count(), at_once.faces().count());
    assert!((volume(&after) - volume(&at_once)).abs() <= VOLUME_TOLERANCE);
}

fn pocket_with_rounded_floor() -> Solid {
    let block = cuboid(Vector3::new(60.0, 50.0, 30.0));
    let cavity = cuboid(Vector3::new(40.0, 30.0, 25.0))
        .transformed(&RigidTransform::translation(Vector3::new(10.0, 10.0, 10.0)).unwrap())
        .unwrap();

    let pocketed = boolean(&block, &cavity, BooleanOperation::Difference).unwrap();
    let floor = rim_edges(&pocketed, (10.0, 10.0), 10.0);

    run(&pocketed, &floor, fillet(EARLIER))
}

#[test]
fn the_corners_of_a_pocket_rounded_at_the_floor_are_filled() {
    let rounded = pocket_with_rounded_floor();
    let before = volume(&rounded);

    let corners = uprights(&rounded, (10.0, 10.0), 20.0);

    for size in [1.0, 3.0] {
        let filleted = blend(&rounded, &corners, fillet(size), 60).unwrap();
        let chamfered = blend(
            &rounded,
            &corners,
            BlendShape::Chamfer { distance: size },
            60,
        )
        .unwrap();

        let rounded_name = format!("{size} mm pocket fillet");
        let bevelled_name = format!("{size} mm pocket chamfer");
        let expected = if size < EARLIER {
            rolled_off(size)
        } else {
            rounded_off(size)
        };

        assert_valid(&rounded_name, &filleted);
        assert_change(&rounded_name, before, &filleted, expected);
        assert_valid(&bevelled_name, &chamfered);
        assert_change(&bevelled_name, before, &chamfered, bevelled_off(size));
    }
}

#[test]
fn a_pocket_s_corners_filleted_as_its_floor_was_end_in_the_ball_corners_of_a_pocket_filleted_at_once()
 {
    let block = cuboid(Vector3::new(60.0, 50.0, 30.0));
    let cavity = cuboid(Vector3::new(40.0, 30.0, 25.0))
        .transformed(&RigidTransform::translation(Vector3::new(10.0, 10.0, 10.0)).unwrap())
        .unwrap();

    let pocketed = boolean(&block, &cavity, BooleanOperation::Difference).unwrap();
    let floor = rim_edges(&pocketed, (10.0, 10.0), 10.0);

    let rounded = run(&pocketed, &floor, fillet(EARLIER));

    let mut every = floor.clone();

    every.extend(uprights(&pocketed, (10.0, 10.0), 20.0));

    let at_once = blend(&pocketed, &every, fillet(EARLIER), 60).unwrap();
    let corners = uprights(&rounded, (10.0, 10.0), 20.0);
    let after = blend(&rounded, &corners, fillet(EARLIER), 60).unwrap();

    assert_valid("at once", &at_once);

    assert_eq!(sphere_corners(&at_once), 4);

    assert_valid("after", &after);

    assert_eq!(sphere_corners(&after), 4);
    assert_eq!(after.faces().count(), at_once.faces().count());
    assert!((volume(&after) - volume(&at_once)).abs() <= VOLUME_TOLERANCE);
}

#[test]
fn a_pocket_s_corners_filleted_smaller_than_its_floor_roll_on_between_the_floor_fills() {
    let rounded = pocket_with_rounded_floor();
    let before = volume(&rounded);

    let corners = uprights(&rounded, (10.0, 10.0), 20.0);

    for size in [0.5, 1.0, 1.5] {
        let name = format!("{size} mm pocket fillet");
        let filleted = blend(&rounded, &corners, fillet(size), 60).unwrap();

        assert_valid(&name, &filleted);

        assert_eq!(rolled_faces(&filleted), 4, "{name}");
        assert_eq!(creases_between_fillets(&filleted), Vec::new(), "{name}");

        assert_change(&name, before, &filleted, rolled_off(size));
    }
}

#[test]
fn an_upright_under_one_rounded_edge_rounds_over_its_end_unless_larger() {
    let solid = cuboid(Vector3::new(40.0, 30.0, HEIGHT));
    let rounded = run(
        &solid,
        &[edge_through(&solid, (20.0, 0.0, HEIGHT))],
        fillet(EARLIER),
    );
    let upright = edge_through(&rounded, (0.0, 0.0, RISE / 2.0));
    let end = rounded
        .edges()
        .find(|(_, edge)| {
            matches!(edge.curve(), Curve::Circle(_))
                && edge.curve().point(edge.interval().start()).x.abs() < 1e-9
        })
        .map(|(id, _)| id)
        .unwrap();

    let smaller = blend(&rounded, &[upright], fillet(1.0), 60).unwrap();
    let larger = blend(&rounded, &[upright], fillet(3.0), 60);

    assert_valid("smaller", &smaller);

    assert!(
        smaller
            .vertices()
            .all(|(_, vertex)| vertex.point().distance(Point3::new(0.0, 0.0, RISE)) > 0.5)
    );
    assert_eq!(larger, Err(BlendError::TooLarge(end)));
}

fn boss_with_rounded_foot() -> Solid {
    let plate = cuboid(Vector3::new(60.0, 50.0, 10.0));
    let boss = cuboid(Vector3::new(40.0, 30.0, HEIGHT))
        .transformed(&RigidTransform::translation(Vector3::new(10.0, 10.0, 10.0)).unwrap())
        .unwrap();

    let bossed = boolean(&plate, &boss, BooleanOperation::Union).unwrap();
    let foot = rim_edges(&bossed, (10.0, 10.0), 10.0);

    run(&bossed, &foot, fillet(EARLIER))
}

#[test]
fn an_upright_of_a_boss_filleted_smaller_than_its_foot_rolls_down_between_the_foot_fills() {
    let rounded = boss_with_rounded_foot();
    let before = volume(&rounded);

    let verticals = uprights(&rounded, (10.0, 10.0), 20.0);

    for size in [0.5, 1.0, 1.5, 3.0] {
        let name = format!("{size} mm fillet");
        let filleted = blend(&rounded, &verticals, fillet(size), 60).unwrap();

        let straight = 4.0 * spandrel(size) * (HEIGHT - EARLIER);
        let removed = before - volume(&filleted);

        assert_valid(&name, &filleted);

        assert_eq!(rolled_faces(&filleted), 4, "{name}");
        assert_eq!(creases_between_fillets(&filleted), Vec::new(), "{name}");
        assert!(
            removed > straight && removed < straight + 4.0 * spandrel(size) * EARLIER,
            "{name}: removed {removed}, the straight uprights alone {straight}"
        );
    }
}

fn bevelled_down(size: f64) -> f64 {
    4.0 * size * size * (RISE / 2.0 + EARLIER / 3.0)
}

#[test]
fn an_upright_of_a_boss_chamfered_runs_its_chamfer_down_between_the_foot_fills() {
    let rounded = boss_with_rounded_foot();
    let before = volume(&rounded);

    let verticals = uprights(&rounded, (10.0, 10.0), 20.0);

    for size in [0.25, 1.0, 2.0, 3.0, 5.0] {
        let name = format!("{size} mm chamfer");
        let chamfered = blend(
            &rounded,
            &verticals,
            BlendShape::Chamfer { distance: size },
            60,
        )
        .unwrap();

        assert_valid(&name, &chamfered);

        assert_eq!(run_down_faces(&chamfered), 4, "{name}");
        assert_eq!(creases_down_the_chamfers(&chamfered), Vec::new(), "{name}");
        assert_eq!(
            chamfered.find_crossing(),
            Ok(crate::CrossingCheck::Clear),
            "{name}"
        );

        assert_change(&name, before, &chamfered, bevelled_down(size));
    }
}

#[test]
fn an_upright_of_a_boss_whose_foot_was_rounded_is_refused_an_uneven_chamfer_at_its_foot() {
    let rounded = boss_with_rounded_foot();

    let verticals = uprights(&rounded, (10.0, 10.0), 20.0);
    let refused = blend(
        &rounded,
        &verticals,
        BlendShape::TwoDistanceChamfer {
            first: 1.0,
            second: 1.5,
            flipped: false,
        },
        60,
    );

    let Err(BlendError::UnsupportedEnd {
        vertex: Some(at_the_foot),
        ..
    }) = refused
    else {
        panic!("{refused:?}");
    };

    assert!((rounded.vertex(at_the_foot).unwrap().point().z - 10.0 - EARLIER).abs() < 1e-9);
}

fn chamfered_by(solid: &Solid, face: FaceId, feature: u64) -> bool {
    solid.face(face).and_then(|face| face.origin()) == Some(FaceOrigin::Chamfer { feature })
}

fn run_down_faces(solid: &Solid) -> usize {
    solid
        .faces()
        .filter(|(id, face)| {
            chamfered_by(solid, *id, 60) && matches!(face.surface(), Surface::BSpline(_))
        })
        .count()
}

fn creases_down_the_chamfers(solid: &Solid) -> Vec<EdgeId> {
    solid
        .edges()
        .map(|(id, _)| id)
        .filter(|edge| {
            let faces = face_set(solid, *edge);
            let bevelled = faces.iter().all(|face| chamfered_by(solid, *face, 60));
            bevelled && !meets_smoothly(solid, *edge)
        })
        .collect()
}

fn made_by(solid: &Solid, face: FaceId, feature: u64) -> bool {
    solid.face(face).and_then(|face| face.origin()) == Some(FaceOrigin::Fillet { feature })
}

fn rolled_faces(solid: &Solid) -> usize {
    solid
        .faces()
        .filter(|(id, face)| {
            made_by(solid, *id, 60) && matches!(face.surface(), Surface::BSpline(_))
        })
        .count()
}

fn creases_between_fillets(solid: &Solid) -> Vec<EdgeId> {
    solid
        .edges()
        .map(|(id, _)| id)
        .filter(|edge| {
            let faces = face_set(solid, *edge);
            let rounded = faces
                .iter()
                .all(|face| made_by(solid, *face, 60) || made_by(solid, *face, 50));
            rounded && !meets_smoothly(solid, *edge)
        })
        .collect()
}

#[test]
fn uprights_filleted_smaller_than_the_top_roll_on_between_the_top_fillets() {
    let topped = top_rounded_box();
    let before = volume(&topped);

    let verticals = uprights(&topped, (0.0, 0.0), RISE / 2.0);

    for size in [0.5, 1.0, 1.5] {
        let name = format!("{size} mm fillet");
        let filleted = blend(&topped, &verticals, fillet(size), 60).unwrap();

        assert_valid(&name, &filleted);

        assert_eq!(rolled_faces(&filleted), 4, "{name}");
        assert_eq!(creases_between_fillets(&filleted), Vec::new(), "{name}");

        assert_change(&name, before, &filleted, rolled_off(size));
    }
}
