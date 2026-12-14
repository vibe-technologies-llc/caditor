use std::f64::consts::{PI, TAU};

use caditor_geometry::{Point3, Vector3};
use caditor_kernel::{Curve, Solid, Surface};

use crate::import::{MeshFormat, ModelImport, parse_mesh};

const PLACED: Vector3 = Vector3::new(120.0, 80.0, 15.0);

fn around(sides: usize, side: usize) -> (f64, f64) {
    (TAU * side as f64 / sides as f64).sin_cos()
}

fn binary_stl(positions: &[Point3], triangles: &[[usize; 3]]) -> Vec<u8> {
    let mut bytes = vec![0u8; 80];

    bytes.extend((triangles.len() as u32).to_le_bytes());
    for triangle in triangles {
        bytes.extend([0u8; 12]);
        for corner in triangle {
            let placed = positions[*corner] + PLACED;
            for value in placed.to_array() {
                bytes.extend((value as f32).to_le_bytes());
            }
        }
        bytes.extend([0u8; 2]);
    }
    bytes
}

fn plate_with_hole(side: f64, thickness: f64, radius: f64, sides: usize) -> Vec<u8> {
    let mut positions = Vec::new();

    for height in [0.0, thickness] {
        for index in 0..sides {
            let (sin, cos) = around(sides, index);

            positions.push(Point3::new(radius * cos, radius * sin, height));
        }
        for index in 0..sides {
            let (sin, cos) = around(sides, index);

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
    binary_stl(&positions, &triangles)
}

fn lathe(profile: &[(f64, f64)], sides: usize) -> Vec<u8> {
    let mut positions = Vec::new();
    let mut rings = Vec::new();

    for (radius, height) in profile {
        if *radius == 0.0 {
            positions.push(Point3::new(0.0, 0.0, *height));
            rings.push(vec![positions.len() - 1; sides]);
            continue;
        }

        let start = positions.len();

        for index in 0..sides {
            let (sin, cos) = around(sides, index);

            positions.push(Point3::new(radius * cos, radius * sin, *height));
        }
        rings.push((start..start + sides).collect::<Vec<_>>());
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
    binary_stl(&positions, &triangles)
}

fn only(imported: &ModelImport) -> &Solid {
    let [body] = imported.bodies.as_slice() else {
        panic!("expected one body, found {}", imported.bodies.len());
    };
    &body.import.solid
}

fn volume(solid: &Solid) -> f64 {
    caditor_kernel::mass_properties_tessellating(solid, &solid.default_tolerance())
        .unwrap()
        .properties
        .volume
}

fn round_faces(solid: &Solid) -> Vec<f64> {
    let mut radii: Vec<f64> = solid
        .faces()
        .filter_map(|(_, face)| match face.surface() {
            Surface::Cylinder(cylinder) => Some(cylinder.radius()),
            _ => None,
        })
        .collect();

    radii.sort_by(f64::total_cmp);
    radii
}

fn circles(solid: &Solid) -> usize {
    solid
        .edges()
        .filter(|(_, edge)| matches!(edge.curve(), Curve::Circle(_)))
        .count()
}

#[test]
fn an_stl_plate_with_a_drilled_hole_comes_in_with_a_round_wall_and_says_so() {
    let imported = parse_mesh(
        &plate_with_hole(40.0, 6.0, 5.0, 40),
        MeshFormat::Stl,
        "plate.stl",
        "plate",
    )
    .unwrap();
    let solid = only(&imported);

    let radii = round_faces(solid);

    assert_eq!(solid.faces().count(), 7);
    assert_eq!(radii.len(), 1);
    assert!((radii[0] - 5.0).abs() < 1e-4, "{radii:?}");
    assert_eq!(circles(solid), 2);
    assert!((volume(solid) - (1600.0 - 25.0 * PI) * 6.0).abs() < 0.05);
    assert!(
        imported
            .notes
            .iter()
            .any(|note| note.starts_with("1 round face was rebuilt as an exact cylinder")),
        "{:?}",
        imported.notes
    );
}

#[test]
fn an_stl_stepped_boss_comes_in_with_a_round_face_per_step() {
    let profile = [
        (0.0, 0.0),
        (12.0, 0.0),
        (12.0, 4.0),
        (6.0, 4.0),
        (6.0, 15.0),
        (0.0, 15.0),
    ];
    let imported = parse_mesh(&lathe(&profile, 64), MeshFormat::Stl, "boss.stl", "boss").unwrap();
    let solid = only(&imported);

    let radii = round_faces(solid);

    assert_eq!(solid.faces().count(), 5);
    assert_eq!(radii.len(), 2);
    assert!((radii[0] - 6.0).abs() < 1e-4 && (radii[1] - 12.0).abs() < 1e-4);
    assert_eq!(circles(solid), 4);
    assert!((volume(solid) - PI * (144.0 * 4.0 + 36.0 * 11.0)).abs() < 0.05);
    assert!(
        imported
            .notes
            .iter()
            .any(|note| note.starts_with("2 round faces were rebuilt as exact cylinders"))
    );
}

#[test]
fn an_stl_rod_too_coarse_to_be_round_keeps_its_flat_sides_and_reports_nothing_round() {
    let imported = parse_mesh(
        &lathe(&[(0.0, 0.0), (5.0, 0.0), (5.0, 20.0), (0.0, 20.0)], 8),
        MeshFormat::Stl,
        "octagon.stl",
        "octagon",
    )
    .unwrap();

    assert_eq!(only(&imported).faces().count(), 10);
    assert!(round_faces(only(&imported)).is_empty());
    assert!(
        !imported
            .notes
            .iter()
            .any(|note| note.contains("round face"))
    );
}
