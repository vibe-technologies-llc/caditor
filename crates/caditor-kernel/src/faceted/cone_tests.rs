use std::f64::consts::{FRAC_PI_4, PI};

use caditor_geometry::{Maths, Point3, Vector3};

use super::{
    cylinder_tests::{around, circle_radii, cylinders, lathe, only, rebuilt, volume},
    *,
};

fn cones(solid: &Solid) -> Vec<f64> {
    solid
        .faces()
        .filter_map(|(_, face)| match face.surface() {
            Surface::Cone(cone) => Some(cone.half_angle().abs()),
            _ => None,
        })
        .collect()
}

fn plate_with_bore(side: f64, bore: &[(f64, f64)], sides: usize) -> TriangleMesh {
    let mut positions = Vec::new();
    let mut rings = Vec::new();

    for (radius, height) in bore {
        rings.push(positions.len());

        for index in 0..sides {
            let (sin, cos) = around(sides, index);

            positions.push(Point3::new(radius * cos, radius * sin, *height));
        }
    }

    let mut outer = Vec::new();

    for height in [bore[0].1, bore[bore.len() - 1].1] {
        outer.push(positions.len());

        for index in 0..sides {
            let (sin, cos) = around(sides, index);

            let reach = 0.5 * side / cos.abs().max(sin.abs());

            positions.push(Point3::new(reach * cos, reach * sin, height));
        }
    }

    let at = |start: usize, index: usize| start + index % sides;
    let (first, last) = (rings[0], rings[rings.len() - 1]);
    let (under, over) = (outer[0], outer[1]);
    let mut triangles = Vec::new();

    for index in 0..sides {
        let next = index + 1;

        triangles.push([at(last, index), at(over, index), at(over, next)]);
        triangles.push([at(last, index), at(over, next), at(last, next)]);
        triangles.push([at(first, index), at(under, next), at(under, index)]);
        triangles.push([at(first, index), at(first, next), at(under, next)]);
        triangles.push([at(under, index), at(under, next), at(over, next)]);
        triangles.push([at(under, index), at(over, next), at(over, index)]);

        for pair in rings.windows(2) {
            let (low, high) = (pair[0], pair[1]);

            triangles.push([at(low, index), at(high, index), at(high, next)]);
            triangles.push([at(low, index), at(high, next), at(low, next)]);
        }
    }
    TriangleMesh {
        positions,
        triangles,
    }
}

fn frustum(height: f64, low: f64, high: f64) -> f64 {
    PI * height / 3.0 * (low * low + low * high + high * high)
}

fn wedge(low: f64, high: f64, height: f64, angle: f64, pieces: usize) -> TriangleMesh {
    let mut positions = vec![Point3::ZERO, Point3::new(0.0, 0.0, height)];

    for piece in 0..=pieces {
        let (sin, cos) = (angle * piece as f64 / pieces as f64).sin_cos_libm();

        positions.push(Point3::new(low * cos, low * sin, 0.0));
        positions.push(Point3::new(high * cos, high * sin, height));
    }

    let bottom = |piece: usize| 2 + 2 * piece;
    let top = |piece: usize| 3 + 2 * piece;

    let mut triangles = vec![
        [0, bottom(0), top(0)],
        [0, top(0), 1],
        [0, top(pieces), bottom(pieces)],
        [0, 1, top(pieces)],
    ];

    for piece in 0..pieces {
        let next = piece + 1;

        triangles.push([0, bottom(next), bottom(piece)]);
        triangles.push([1, top(piece), top(next)]);
        triangles.push([bottom(piece), bottom(next), top(next)]);
        triangles.push([bottom(piece), top(next), top(piece)]);
    }
    TriangleMesh {
        positions,
        triangles,
    }
}

#[test]
fn a_countersunk_hole_gets_a_round_wall_below_a_conical_seat_meeting_it_on_one_circle() {
    let mesh = plate_with_bore(40.0, &[(3.0, 0.0), (3.0, 4.0), (5.0, 6.0)], 32);

    let built = rebuilt(&mesh);
    let solid = only(&built);

    let mut radii = circle_radii(solid);

    radii.sort_by(f64::total_cmp);

    assert_eq!(built.cylinders, 1);
    assert_eq!(built.cones, 1);
    assert_eq!(built.unbuilt_rounds, 0);
    assert_eq!(solid.faces().count(), 8);
    assert_eq!(solid.edges().count(), 17);
    assert_eq!(cylinders(solid).len(), 1);
    assert!((cylinders(solid)[0].0 - 3.0).abs() < 1e-9);
    assert!((cones(solid)[0] - FRAC_PI_4).abs() < 1e-9);
    assert_eq!(radii.len(), 3);
    assert!((radii[0] - 3.0).abs() < 1e-9 && (radii[1] - 3.0).abs() < 1e-9);
    assert!((radii[2] - 5.0).abs() < 1e-9);
    assert!(
        (volume(solid) - (1600.0 * 6.0 - PI * 9.0 * 4.0 - frustum(2.0, 3.0, 5.0))).abs() < 1e-6
    );
}

#[test]
fn a_chamfered_boss_rim_gets_a_conical_chamfer_between_its_round_side_and_its_top() {
    let built = rebuilt(&lathe(
        &[(0.0, 0.0), (10.0, 0.0), (10.0, 8.0), (9.0, 9.0), (0.0, 9.0)],
        48,
    ));
    let solid = only(&built);

    assert_eq!(built.cylinders, 1);
    assert_eq!(built.cones, 1);
    assert_eq!(solid.faces().count(), 4);
    assert_eq!(solid.edges().count(), 5);
    assert_eq!(circle_radii(solid).len(), 3);
    assert!((cones(solid)[0] - FRAC_PI_4).abs() < 1e-9);
    assert!((volume(solid) - (PI * 100.0 * 8.0 + frustum(1.0, 10.0, 9.0))).abs() < 1e-6);
}

#[test]
fn a_tapered_pin_gets_a_cone_between_its_shank_and_its_flat_tip() {
    let built = rebuilt(&lathe(
        &[
            (0.0, 0.0),
            (4.0, 0.0),
            (4.0, 20.0),
            (2.5, 30.0),
            (0.0, 30.0),
        ],
        40,
    ));
    let solid = only(&built);

    assert_eq!(built.cylinders, 1);
    assert_eq!(built.cones, 1);
    assert_eq!(solid.faces().count(), 4);
    assert!((cones(solid)[0] - 0.15f64.atan_libm()).abs() < 1e-9);
    assert!((volume(solid) - (PI * 16.0 * 20.0 + frustum(10.0, 4.0, 2.5))).abs() < 1e-6);
}

#[test]
fn two_cones_meeting_at_their_wide_ends_share_one_circle() {
    let built = rebuilt(&lathe(
        &[(0.0, 0.0), (5.0, 0.0), (8.0, 4.0), (5.0, 8.0), (0.0, 8.0)],
        48,
    ));
    let solid = only(&built);

    assert_eq!(built.cylinders, 0);
    assert_eq!(built.cones, 2);
    assert_eq!(solid.faces().count(), 4);
    assert_eq!(solid.edges().count(), 5);
    assert!((volume(solid) - 2.0 * frustum(4.0, 5.0, 8.0)).abs() < 1e-6);
}

#[test]
fn a_cone_spanning_less_than_sixty_degrees_stays_faceted_and_a_wider_patch_is_counted_unbuilt() {
    let narrow = rebuilt(&wedge(6.0, 4.0, 3.0, PI / 4.0, 6));

    assert_eq!(narrow.cones, 0);
    assert_eq!(narrow.unbuilt_rounds, 0);
    assert_eq!(only(&narrow).faces().count(), 10);

    let wide = rebuilt(&wedge(6.0, 4.0, 3.0, PI / 2.0, 12));

    assert_eq!(wide.cones, 0);
    assert_eq!(wide.unbuilt_rounds, 1);
    assert_eq!(only(&wide).faces().count(), 16);
}

fn frustum_with_noise(amplitude: f64) -> TriangleMesh {
    let mut frustum = lathe(
        &[
            (0.0, 0.0),
            (8.0, 0.0),
            (7.0, 2.0),
            (6.0, 4.0),
            (5.0, 6.0),
            (0.0, 6.0),
        ],
        48,
    );
    let mut state = 0x2545_f491_4f6c_dd1d_u64;

    for point in &mut frustum.positions {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);

        let unit = (state >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0;
        let radial = Vector3::new(point.x, point.y, 0.0);

        if radial.length() > 1.0 {
            *point += radial.normalize() * unit * amplitude;
        }
    }
    frustum
}

#[test]
fn noise_within_the_chosen_tolerance_still_gives_a_cone_and_beyond_it_facets() {
    let tolerance = rebuilt(&frustum_with_noise(0.0)).fit_tolerance;

    assert!(tolerance > 1e-4 && tolerance < 0.05, "{tolerance}");

    let within = rebuilt(&frustum_with_noise(0.25 * tolerance));
    let solid = only(&within);

    assert_eq!(within.cones, 1);
    assert_eq!(within.cylinders, 0);
    assert_eq!(solid.faces().count(), 3);
    assert!(
        (volume(solid) - frustum(6.0, 8.0, 5.0)).abs()
            < PI * 13.0 * 45f64.sqrt() * 0.25 * tolerance
    );

    let beyond = rebuilt(&frustum_with_noise(4.0 * tolerance));

    assert_eq!(beyond.cones, 0);
    assert!(only(&beyond).faces().count() > 100);
}

#[test]
fn an_eight_sided_frustum_turning_wider_than_facets_may_is_not_mistaken_for_a_cone() {
    let built = rebuilt(&lathe(&[(0.0, 0.0), (8.0, 0.0), (3.0, 3.0), (0.0, 3.0)], 8));

    assert_eq!(built.cones, 0);
    assert_eq!(only(&built).faces().count(), 10);
}
