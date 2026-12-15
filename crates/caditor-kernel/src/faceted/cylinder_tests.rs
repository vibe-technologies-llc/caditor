use std::f64::consts::{PI, TAU};

use caditor_geometry::{Maths, Point2, Point3, Rotation3, Vector3};

use super::*;
use crate::{Curve, measure::mass_properties_tessellating};

pub(super) fn volume(solid: &Solid) -> f64 {
    mass_properties_tessellating(solid, &solid.default_tolerance())
        .unwrap()
        .properties
        .volume
}

pub(super) fn around(sides: usize, side: usize) -> (f64, f64) {
    (TAU * side as f64 / sides as f64).sin_cos_libm()
}

pub(super) fn lathe(profile: &[(f64, f64)], sides: usize) -> TriangleMesh {
    let mut positions = Vec::new();
    let mut rings = Vec::new();

    for (radius, height) in profile {
        if *radius == 0.0 {
            positions.push(Point3::new(0.0, 0.0, *height));
            rings.push(vec![positions.len() - 1; sides]);
            continue;
        }

        let start = positions.len();

        for side in 0..sides {
            let (sin, cos) = around(sides, side);

            positions.push(Point3::new(radius * cos, radius * sin, *height));
        }

        rings.push((start..start + sides).collect());
    }

    let mut triangles = Vec::new();

    for (index, low) in rings.iter().enumerate() {
        let high = &rings[(index + 1) % rings.len()];

        for side in 0..sides {
            let next = (side + 1) % sides;
            let (a, b, c, d) = (low[side], low[next], high[next], high[side]);

            if a != b {
                triangles.push([a, b, c]);
            }

            if c != d {
                triangles.push([a, c, d]);
            }
        }
    }
    TriangleMesh {
        positions,
        triangles,
    }
}

fn extruded(outline: &[Point2], height: f64) -> TriangleMesh {
    let count = outline.len();
    let mut positions: Vec<Point3> = outline
        .iter()
        .map(|point| Point3::new(point.x, point.y, 0.0))
        .collect();

    positions.extend(
        outline
            .iter()
            .map(|point| Point3::new(point.x, point.y, height)),
    );

    let mut triangles = Vec::new();

    for index in 1..count - 1 {
        triangles.push([0, index + 1, index]);
        triangles.push([count, count + index, count + index + 1]);
    }

    for index in 0..count {
        let next = (index + 1) % count;

        triangles.push([index, next, count + next]);
        triangles.push([index, count + next, count + index]);
    }
    TriangleMesh {
        positions,
        triangles,
    }
}

fn plate_with_hole(side: f64, thickness: f64, radius: f64, sides: usize) -> TriangleMesh {
    let mut positions = Vec::new();

    for height in [0.0, thickness] {
        for side_index in 0..sides {
            let (sin, cos) = around(sides, side_index);

            positions.push(Point3::new(radius * cos, radius * sin, height));
        }

        for side_index in 0..sides {
            let (sin, cos) = around(sides, side_index);

            let reach = 0.5 * side / cos.abs().max(sin.abs());

            positions.push(Point3::new(reach * cos, reach * sin, height));
        }
    }

    let hole = |level: usize, index: usize| level * 2 * sides + index % sides;
    let rim = |level: usize, index: usize| level * 2 * sides + sides + index % sides;
    let mut triangles = Vec::new();

    for index in 0..sides {
        let next = index + 1;

        triangles.push([hole(1, index), rim(1, index), rim(1, next)]);
        triangles.push([hole(1, index), rim(1, next), hole(1, next)]);
        triangles.push([hole(0, index), rim(0, next), rim(0, index)]);
        triangles.push([hole(0, index), hole(0, next), rim(0, next)]);
        triangles.push([rim(0, index), rim(0, next), rim(1, next)]);
        triangles.push([rim(0, index), rim(1, next), rim(1, index)]);
        triangles.push([hole(0, index), hole(1, index), hole(1, next)]);
        triangles.push([hole(0, index), hole(1, next), hole(0, next)]);
    }
    TriangleMesh {
        positions,
        triangles,
    }
}

fn arc(center: Point2, radius: f64, from: f64, to: f64, pieces: usize) -> Vec<Point2> {
    (0..=pieces)
        .map(|piece| {
            let angle = from + (to - from) * piece as f64 / pieces as f64;
            let (sin, cos) = angle.sin_cos_libm();
            center + Point2::new(cos, sin) * radius
        })
        .collect()
}

pub(super) fn only(built: &FacetedSolids) -> &Solid {
    let [solid] = built.solids.as_slice() else {
        panic!("expected one solid, found {}", built.solids.len());
    };
    solid
}

pub(super) fn cylinders(solid: &Solid) -> Vec<(f64, Sense)> {
    solid
        .faces()
        .filter_map(|(_, face)| match face.surface() {
            Surface::Cylinder(cylinder) => Some((cylinder.radius(), face.sense())),
            _ => None,
        })
        .collect()
}

pub(super) fn circle_radii(solid: &Solid) -> Vec<f64> {
    solid
        .edges()
        .filter_map(|(_, edge)| match edge.curve() {
            Curve::Circle(circle) => Some(circle.radius()),
            _ => None,
        })
        .collect()
}

pub(super) fn rebuilt(mesh: &TriangleMesh) -> FacetedSolids {
    faceted_solids(mesh, FaceFitting::Rounds).unwrap()
}

#[test]
fn a_plate_with_a_drilled_hole_gets_one_round_wall_with_circular_rims() {
    let built = rebuilt(&plate_with_hole(40.0, 6.0, 5.0, 32));
    let solid = only(&built);

    assert_eq!(built.cylinders, 1);
    assert_eq!(built.unbuilt_rounds, 0);
    assert_eq!(solid.faces().count(), 7);
    assert_eq!(solid.edges().count(), 15);
    assert_eq!(cylinders(solid), vec![(5.0, Sense::Reversed)]);

    let radii = circle_radii(solid);

    assert_eq!(radii.len(), 2);
    assert!(radii.iter().all(|radius| (radius - 5.0).abs() < 1e-9));
    assert!((volume(solid) - (1600.0 - 25.0 * PI) * 6.0).abs() < 1e-6);

    let flat = faceted_solids(&plate_with_hole(40.0, 6.0, 5.0, 32), FaceFitting::Flat).unwrap();

    assert_eq!(flat.cylinders, 0);
    assert_eq!(only(&flat).faces().count(), 38);
}

#[test]
fn a_stepped_boss_gets_a_round_face_per_step_sharing_one_axis() {
    let profile = [
        (0.0, 0.0),
        (10.0, 0.0),
        (10.0, 5.0),
        (5.0, 5.0),
        (5.0, 12.0),
        (0.0, 12.0),
    ];
    let built = rebuilt(&lathe(&profile, 48));
    let solid = only(&built);

    let mut walls = cylinders(solid);

    walls.sort_by(|a, b| a.0.total_cmp(&b.0));

    assert_eq!(built.cylinders, 2);
    assert_eq!(solid.faces().count(), 5);
    assert_eq!(walls.len(), 2);
    assert!((walls[0].0 - 5.0).abs() < 1e-9 && (walls[1].0 - 10.0).abs() < 1e-9);
    assert!(walls.iter().all(|(_, sense)| *sense == Sense::Same));
    assert_eq!(circle_radii(solid).len(), 4);
    assert!((volume(solid) - PI * (100.0 * 5.0 + 25.0 * 7.0)).abs() < 1e-6);
}

#[test]
fn a_rod_lying_on_a_slant_becomes_one_round_face_between_two_flat_caps() {
    let rod = lathe(&[(0.0, 0.0), (3.0, 0.0), (3.0, 30.0), (0.0, 30.0)], 40);
    let turn = Rotation3::from_axis_angle(Vector3::new(1.0, -2.0, 0.5).normalize(), 1.1);

    let moved = TriangleMesh {
        positions: rod
            .positions
            .iter()
            .map(|point| turn * *point + Vector3::new(12.0, -7.0, 31.0))
            .collect(),
        triangles: rod.triangles,
    };

    let built = rebuilt(&moved);
    let flat = faceted_solids(&moved, FaceFitting::Flat).unwrap();
    let solid = only(&built);

    assert_eq!(built.cylinders, 1);
    assert_eq!(solid.faces().count(), 3);
    assert_eq!(solid.edges().count(), 3);
    assert_eq!(cylinders(solid).len(), 1);
    assert!((volume(solid) - PI * 9.0 * 30.0).abs() < 1e-6);
    assert_eq!(flat.faces, 42);
    assert_eq!(flat.repairs.kept_triangles, 0);
}

#[test]
fn a_slot_gets_two_round_ends_meeting_its_flat_sides_tangentially() {
    let mut outline = arc(Point2::new(20.0, 0.0), 4.0, -0.5 * PI, 0.5 * PI, 16);

    outline.extend(arc(Point2::ZERO, 4.0, 0.5 * PI, 1.5 * PI, 16));

    let built = rebuilt(&extruded(&outline, 3.0));
    let solid = only(&built);

    assert_eq!(built.cylinders, 2);
    assert_eq!(solid.faces().count(), 6);
    assert_eq!(solid.edges().count(), 12);
    assert!((volume(solid) - (20.0 * 8.0 + 16.0 * PI) * 3.0).abs() < 1e-6);
}

fn rod_with_noise(amplitude: f64) -> TriangleMesh {
    let mut rod = lathe(
        &[
            (0.0, 0.0),
            (5.0, 0.0),
            (5.0, 7.0),
            (5.0, 14.0),
            (5.0, 20.0),
            (0.0, 20.0),
        ],
        48,
    );
    let mut state = 0x2545_f491_4f6c_dd1d_u64;

    for point in &mut rod.positions {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);

        let unit = (state >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0;
        let radial = Vector3::new(point.x, point.y, 0.0);

        if radial.length() > 1.0 {
            *point += radial.normalize() * unit * amplitude;
        }
    }
    rod
}

#[test]
fn noise_within_the_chosen_tolerance_still_gives_a_round_face_and_beyond_it_facets() {
    let tolerance = rebuilt(&rod_with_noise(0.0)).fit_tolerance;

    assert!(tolerance > 1e-4 && tolerance < 0.05, "{tolerance}");

    let within = rebuilt(&rod_with_noise(0.25 * tolerance));
    let solid = only(&within);

    assert_eq!(within.cylinders, 1);
    assert_eq!(solid.faces().count(), 3);
    assert!((volume(solid) - PI * 25.0 * 20.0).abs() < 20.0 * TAU * 5.0 * 0.25 * tolerance);

    let beyond = rebuilt(&rod_with_noise(4.0 * tolerance));

    assert_eq!(beyond.cylinders, 0);
    assert!(only(&beyond).faces().count() > 100);
}

#[test]
fn a_round_strip_of_thirty_degrees_stays_faceted() {
    let mut outline = vec![Point2::new(0.0, -5.0)];

    outline.extend(arc(
        Point2::new(20.0 - 10.0 * (PI / 12.0).cos_libm(), 0.0),
        10.0,
        -PI / 12.0,
        PI / 12.0,
        6,
    ));
    outline.push(Point2::new(0.0, 5.0));

    let built = rebuilt(&extruded(&outline, 4.0));

    assert_eq!(built.cylinders, 0);
    assert_eq!(built.unbuilt_rounds, 0);
    assert_eq!(only(&built).faces().count(), 11);
}

#[test]
fn an_eight_sided_prism_turning_wider_than_facets_may_is_not_mistaken_for_a_rod() {
    let built = rebuilt(&lathe(&[(0.0, 0.0), (5.0, 0.0), (5.0, 8.0), (0.0, 8.0)], 8));

    assert_eq!(built.cylinders, 0);
    assert_eq!(only(&built).faces().count(), 10);
}

#[test]
fn a_rod_cut_on_a_slant_keeps_its_facets_and_counts_the_round_face_left_unbuilt() {
    let mut rod = lathe(&[(0.0, 0.0), (4.0, 0.0), (4.0, 10.0), (0.0, 10.0)], 40);

    for point in &mut rod.positions {
        if point.z > 5.0 {
            point.z += 0.3 * point.x;
        }
    }

    let built = rebuilt(&rod);

    assert_eq!(built.cylinders, 0);
    assert_eq!(built.unbuilt_rounds, 1);
    assert_eq!(only(&built).faces().count(), 42);
}

#[test]
fn a_rod_of_fifteen_hundred_facets_turning_a_quarter_degree_each_becomes_one_round_face() {
    let built = rebuilt(&lathe(
        &[(0.0, 0.0), (40.0, 0.0), (40.0, 10.0), (0.0, 10.0)],
        1500,
    ));
    let solid = only(&built);

    assert_eq!(built.cylinders, 1);
    assert_eq!(built.faces, 3);
    assert!((volume(solid) - PI * 1600.0 * 10.0).abs() < 1e-4);
}
