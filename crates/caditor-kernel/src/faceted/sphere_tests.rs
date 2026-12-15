use std::f64::consts::{FRAC_PI_2, PI};

use caditor_geometry::{Maths, Point3, Vector3};

use super::{
    cylinder_tests::{cylinders, lathe, only, rebuilt, volume},
    *,
};

fn arc(
    center: (f64, f64),
    radius: f64,
    from: f64,
    to: f64,
    pieces: usize,
) -> impl Iterator<Item = (f64, f64)> {
    (0..=pieces).map(move |piece| {
        let (sin, cos) = (from + (to - from) * piece as f64 / pieces as f64).sin_cos_libm();

        let point = (center.0 + radius * cos, center.1 + radius * sin);

        (if point.0.abs() < 1e-12 { 0.0 } else { point.0 }, point.1)
    })
}

fn spheres(solid: &Solid) -> Vec<f64> {
    solid
        .faces()
        .filter_map(|(_, face)| match face.surface() {
            Surface::Sphere(sphere) => Some(sphere.radius()),
            _ => None,
        })
        .collect()
}

fn tori(solid: &Solid) -> Vec<(f64, f64)> {
    solid
        .faces()
        .filter_map(|(_, face)| match face.surface() {
            Surface::Torus(torus) => Some((torus.major_radius(), torus.minor_radius())),
            _ => None,
        })
        .collect()
}

fn spandrel(corner_radius: f64, fillet: f64) -> f64 {
    let area = fillet * fillet * (1.0 - PI / 4.0);
    let reach = fillet * (10.0 - 3.0 * PI) / (3.0 * (4.0 - PI));

    2.0 * PI * (corner_radius + reach) * area
}

fn filleted_boss(pieces: usize, sides: usize) -> TriangleMesh {
    let mut profile = vec![(0.0, 0.0), (20.0, 0.0), (20.0, 3.0)];

    profile.extend(arc((7.0, 5.0), 2.0, -FRAC_PI_2, -PI, pieces));
    profile.extend([(5.0, 12.0), (0.0, 12.0)]);
    lathe(&profile, sides)
}

#[test]
fn a_boss_filleted_onto_its_plate_gets_one_torus_meeting_both_on_circles() {
    let built = rebuilt(&filleted_boss(6, 48));
    let solid = only(&built);

    let fillets = tori(solid);

    assert_eq!(built.tori, 1);
    assert_eq!(built.cylinders, 2);
    assert_eq!(built.unbuilt_rounds, 0);
    assert_eq!(solid.faces().count(), 6);
    assert_eq!(fillets.len(), 1);
    assert!((fillets[0].0 - 7.0).abs() < 1e-9 && (fillets[0].1 - 2.0).abs() < 1e-9);
    assert!(
        (volume(solid) - (PI * 400.0 * 3.0 + PI * 25.0 * 9.0 + spandrel(5.0, 2.0))).abs() < 1e-6
    );
}

#[test]
fn a_pin_with_a_round_end_gets_a_sphere_closing_at_a_pole_on_its_axis() {
    let mut profile = vec![(0.0, 0.0), (3.0, 0.0)];

    profile.extend(arc((0.0, 20.0), 3.0, 0.0, FRAC_PI_2, 8));

    let built = rebuilt(&lathe(&profile, 40));
    let solid = only(&built);

    assert_eq!(built.spheres, 1);
    assert_eq!(built.cylinders, 1);
    assert_eq!(built.unbuilt_rounds, 0);
    assert_eq!(solid.faces().count(), 3);
    assert_eq!(spheres(solid).len(), 1);
    assert!((spheres(solid)[0] - 3.0).abs() < 1e-9);
    assert!((volume(solid) - (PI * 9.0 * 20.0 + 2.0 / 3.0 * PI * 27.0)).abs() < 1e-6);
}

fn ball(radius: f64, rows: usize, sides: usize) -> TriangleMesh {
    let profile: Vec<(f64, f64)> = arc((0.0, 0.0), radius, -FRAC_PI_2, FRAC_PI_2, rows).collect();

    lathe(&profile, sides)
}

#[test]
fn a_whole_ball_becomes_one_spherical_face() {
    let built = rebuilt(&ball(5.0, 16, 32));
    let solid = only(&built);

    assert_eq!(built.spheres, 1);
    assert_eq!(solid.faces().count(), 1);
    assert_eq!(spheres(solid), vec![5.0]);
    assert!((volume(solid) - 4.0 / 3.0 * PI * 125.0).abs() < 1e-6);
}

#[test]
fn a_dome_on_a_plate_gets_a_sphere_meeting_the_plate_on_a_circle() {
    let mut profile = vec![(0.0, 0.0), (20.0, 0.0), (20.0, 3.0)];

    profile.extend(arc((0.0, -3.0), 10.0, 0.6f64.asin_libm(), FRAC_PI_2, 10));

    let built = rebuilt(&lathe(&profile, 48));
    let solid = only(&built);

    let cap = PI * 4.0 * 4.0 / 3.0 * (30.0 - 4.0);

    assert_eq!(built.spheres, 1);
    assert_eq!(built.cylinders, 1);
    assert_eq!(solid.faces().count(), 4);
    assert!((spheres(solid)[0] - 10.0).abs() < 1e-9);
    assert!((volume(solid) - (PI * 400.0 * 3.0 + cap)).abs() < 1e-6);
}

#[test]
fn a_boss_with_a_rounded_top_edge_gets_a_torus_between_its_side_and_its_top() {
    let mut profile = vec![(0.0, 0.0), (10.0, 0.0), (10.0, 6.0)];

    profile.extend(arc((8.5, 6.0), 1.5, 0.0, FRAC_PI_2, 6).skip(1));
    profile.push((0.0, 7.5));

    let built = rebuilt(&lathe(&profile, 48));
    let solid = only(&built);

    let quarter = PI * 1.5 * 1.5 / 4.0;
    let reach = 8.5 + 4.0 * 1.5 / (3.0 * PI);

    assert_eq!(built.tori, 1);
    assert_eq!(built.cylinders, 1);
    assert_eq!(solid.faces().count(), 4);
    assert_eq!(cylinders(solid).len(), 1);
    assert!(
        (volume(solid) - (PI * 100.0 * 6.0 + PI * 72.25 * 1.5 + 2.0 * PI * reach * quarter)).abs()
            < 1e-6
    );
}

fn ball_with_noise(amplitude: f64) -> TriangleMesh {
    let mut ball = ball(6.0, 18, 36);
    let mut state = 0x2545_f491_4f6c_dd1d_u64;

    for point in &mut ball.positions {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);

        let unit = (state >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0;
        let outward = Vector3::new(point.x, point.y, point.z).normalize();

        *point += outward * unit * amplitude;
    }
    ball
}

#[test]
fn noise_within_the_chosen_tolerance_still_gives_a_sphere_and_beyond_it_facets() {
    let tolerance = rebuilt(&ball_with_noise(0.0)).fit_tolerance;

    assert!(tolerance > 1e-4 && tolerance < 0.05, "{tolerance}");

    let within = rebuilt(&ball_with_noise(0.25 * tolerance));
    let solid = only(&within);

    assert_eq!(within.spheres, 1);
    assert_eq!(solid.faces().count(), 1);
    assert!((volume(solid) - 4.0 / 3.0 * PI * 216.0).abs() < 4.0 * PI * 36.0 * 0.25 * tolerance);

    let beyond = rebuilt(&ball_with_noise(4.0 * tolerance));

    assert_eq!(beyond.spheres, 0);
    assert!(only(&beyond).faces().count() > 100);
}

#[test]
fn a_ball_of_coarse_facets_turning_wider_than_facets_may_is_not_mistaken_for_a_sphere() {
    let built = rebuilt(&ball(5.0, 4, 8));

    assert_eq!(built.spheres, 0);
    assert_eq!(built.unbuilt_rounds, 0);
}

#[test]
fn a_torus_sweeping_a_quarter_turn_round_its_axis_stays_faceted() {
    let mut positions = Vec::new();
    let mut triangles = Vec::new();
    let tube: Vec<(f64, f64)> = arc((10.0, 0.0), 3.0, 0.0, 2.0 * PI, 24).take(24).collect();
    let pieces = 12;

    for piece in 0..=pieces {
        let (sin, cos) = (FRAC_PI_2 * piece as f64 / pieces as f64).sin_cos_libm();

        for (radius, height) in &tube {
            positions.push(Point3::new(radius * cos, radius * sin, *height));
        }
    }

    let at = |piece: usize, step: usize| piece * 24 + step % 24;

    for piece in 0..pieces {
        for step in 0..24 {
            triangles.push([
                at(piece, step),
                at(piece + 1, step),
                at(piece + 1, step + 1),
            ]);
            triangles.push([
                at(piece, step),
                at(piece + 1, step + 1),
                at(piece, step + 1),
            ]);
        }
    }

    for end in [0, pieces] {
        let center = positions.len();

        positions.push((0..24).map(|step| positions[at(end, step)]).sum::<Point3>() / 24.0);

        for step in 0..24 {
            if end == 0 {
                triangles.push([center, at(end, step + 1), at(end, step)]);
            } else {
                triangles.push([center, at(end, step), at(end, step + 1)]);
            }
        }
    }

    let built = rebuilt(&TriangleMesh {
        positions,
        triangles,
    });

    assert_eq!(built.tori, 0);
    assert_eq!(built.spheres, 0);
}

fn revolved_volume(polygon: &[(f64, f64)]) -> f64 {
    let moment: f64 = polygon
        .iter()
        .zip(polygon.iter().cycle().skip(1))
        .map(|((r0, h0), (r1, h1))| (r0 + r1) * (r0 * h1 - r1 * h0))
        .sum::<f64>()
        / 6.0;

    2.0 * PI * moment
}

#[test]
fn a_round_between_a_cylinder_and_a_cone_gets_a_torus_tangent_to_both() {
    let turn = PI / 4.0;
    let tangent = (8.0 + 2.0 * turn.cos_libm(), 5.0 + 2.0 * turn.sin_libm());
    let rise = tangent.0 - 4.0;

    let top = tangent.1 + rise;
    let mut profile = vec![(0.0, 0.0), (10.0, 0.0)];

    profile.extend(arc((8.0, 5.0), 2.0, 0.0, turn, 4));
    profile.extend([(4.0, top), (0.0, top)]);

    let built = rebuilt(&lathe(&profile, 48));
    let solid = only(&built);

    let fillets = tori(solid);
    let chord = [
        (0.0, 0.0),
        (10.0, 0.0),
        (10.0, 5.0),
        tangent,
        (4.0, top),
        (0.0, top),
    ];
    let segment = 2.0 * (turn - turn.sin_libm());
    let reach = 4.0 * 2.0 * (0.5 * turn).sin_libm().powi(3) / (3.0 * (turn - turn.sin_libm()));

    let exact =
        revolved_volume(&chord) + 2.0 * PI * (8.0 + reach * (0.5 * turn).cos_libm()) * segment;

    assert_eq!(built.tori, 1);
    assert_eq!(built.cylinders, 1);
    assert_eq!(built.cones, 1);
    assert_eq!(built.unbuilt_rounds, 0);
    assert_eq!(solid.faces().count(), 5);
    assert!((fillets[0].0 - 8.0).abs() < 1e-9 && (fillets[0].1 - 2.0).abs() < 1e-9);
    assert!((volume(solid) - exact).abs() < 1e-6);
}

#[test]
fn a_shallow_dome_turning_nine_degrees_still_gets_its_sphere() {
    let rise = 50.0 - (2500.0f64 - 64.0).sqrt();
    let mut profile = vec![(0.0, 0.0), (20.0, 0.0), (20.0, 3.0)];

    profile.extend(arc(
        (0.0, 3.0 + rise - 50.0),
        50.0,
        (1.0 - rise / 50.0).acos_libm().mul_add(-1.0, FRAC_PI_2),
        FRAC_PI_2,
        6,
    ));

    let built = rebuilt(&lathe(&profile, 48));
    let solid = only(&built);

    let cap = PI * rise * rise / 3.0 * (150.0 - rise);

    assert_eq!(built.spheres, 1);
    assert_eq!(solid.faces().count(), 4);
    assert!((volume(solid) - (PI * 400.0 * 3.0 + cap)).abs() < 1e-6);
}
