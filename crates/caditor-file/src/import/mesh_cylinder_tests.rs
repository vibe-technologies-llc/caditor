use std::f64::consts::{FRAC_PI_4, PI, TAU};

use caditor_document::{CancelToken, ModelProperties};
use caditor_geometry::{Plane, Point2, Point3, Vector2, Vector3};
use caditor_kernel::{
    AngularExtent, Axis2, Curve, Profile, ProfileCurve, Selection, Solid, Surface, revolve,
};
use tempfile::TempDir;

use crate::{
    ExportBody, ExportFormat, MeshOptions, MeshResolution, export_bodies,
    import::{MeshFormat, ModelImport, parse_mesh},
};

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

fn plate_with_bore(side: f64, bore: &[(f64, f64)], sides: usize) -> Vec<u8> {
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

fn cone_faces(solid: &Solid) -> Vec<f64> {
    solid
        .faces()
        .filter_map(|(_, face)| match face.surface() {
            Surface::Cone(cone) => Some(cone.half_angle().abs()),
            _ => None,
        })
        .collect()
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

#[test]
fn an_stl_plate_with_a_countersunk_hole_comes_in_with_a_round_wall_and_a_conical_seat() {
    let imported = parse_mesh(
        &plate_with_bore(40.0, &[(3.0, 0.0), (3.0, 4.0), (5.0, 6.0)], 40),
        MeshFormat::Stl,
        "countersunk.stl",
        "countersunk",
    )
    .unwrap();
    let solid = only(&imported);

    let radii = round_faces(solid);
    let cones = cone_faces(solid);
    let seat = PI * 2.0 / 3.0 * (9.0 + 15.0 + 25.0);

    assert_eq!(solid.faces().count(), 8);
    assert_eq!(radii.len(), 1);
    assert!((radii[0] - 3.0).abs() < 1e-4, "{radii:?}");
    assert_eq!(cones.len(), 1);
    assert!((cones[0] - FRAC_PI_4).abs() < 1e-4, "{cones:?}");
    assert_eq!(circles(solid), 3);
    assert!((volume(solid) - (1600.0 * 6.0 - PI * 9.0 * 4.0 - seat)).abs() < 0.05);
    assert!(
        imported.notes.iter().any(|note| note
            .starts_with("2 round faces were rebuilt as 1 exact cylinder and 1 exact cone")),
        "{:?}",
        imported.notes
    );
}

#[test]
fn an_stl_chamfered_boss_comes_in_with_a_conical_chamfer_and_says_so() {
    let imported = parse_mesh(
        &lathe(
            &[(0.0, 0.0), (10.0, 0.0), (10.0, 8.0), (9.0, 9.0), (0.0, 9.0)],
            64,
        ),
        MeshFormat::Stl,
        "chamfered.stl",
        "chamfered",
    )
    .unwrap();
    let solid = only(&imported);

    assert_eq!(solid.faces().count(), 4);
    assert_eq!(round_faces(solid).len(), 1);
    assert_eq!(cone_faces(solid).len(), 1);
    assert_eq!(circles(solid), 3);
    assert!(
        imported.notes.iter().any(|note| note
            .starts_with("2 round faces were rebuilt as 1 exact cylinder and 1 exact cone")),
        "{:?}",
        imported.notes
    );
}

fn turned(outline: &[(f64, f64)]) -> Solid {
    let corners: Vec<Point2> = outline
        .iter()
        .map(|(radius, height)| Point2::new(*radius, *height))
        .collect();
    let lines: Vec<ProfileCurve> = (0..corners.len())
        .map(|index| {
            ProfileCurve::line(
                index as u64,
                corners[index],
                corners[(index + 1) % corners.len()],
            )
        })
        .collect();
    let regions = Profile::new(&lines)
        .unwrap()
        .select(&Selection::EvenDepth)
        .unwrap();

    revolve(
        &Plane::XY,
        &regions,
        Axis2::new(Point2::ZERO, Vector2::Y).unwrap(),
        AngularExtent::full(),
        1,
    )
    .unwrap()
}

#[test]
fn a_turned_part_with_a_chamfer_exported_as_stl_comes_back_with_its_cylinder_and_cone() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("turned.stl");
    let part = turned(&[
        (0.0, 0.0),
        (10.0, 0.0),
        (10.0, 8.0),
        (9.0, 9.0),
        (6.0, 9.0),
        (4.0, 11.0),
        (4.0, 20.0),
        (0.0, 20.0),
    ]);
    let options = MeshOptions {
        resolution: MeshResolution::Fine,
        ..MeshOptions::default()
    };

    export_bodies(
        &path,
        ExportFormat::Stl,
        &options,
        &[ExportBody {
            name: "Turned",
            solid: &part,
            look: None,
            group: None,
            threads: &[],
            faces: &[],
        }],
        &ModelProperties::default(),
        &CancelToken::never(),
    )
    .unwrap();

    let imported = parse_mesh(
        &std::fs::read(&path).unwrap(),
        MeshFormat::Stl,
        "turned.stl",
        "turned",
    )
    .unwrap();
    let solid = only(&imported);

    let radii = round_faces(solid);
    let cones = cone_faces(solid);
    let exact = PI * 100.0 * 8.0
        + PI / 3.0 * (100.0 + 90.0 + 81.0)
        + PI * 2.0 / 3.0 * (36.0 + 24.0 + 16.0)
        + PI * 16.0 * 9.0;

    assert_eq!(solid.faces().count(), 7, "{:?}", imported.notes);
    assert_eq!(radii.len(), 2);
    assert!((radii[0] - 4.0).abs() < 1e-3 && (radii[1] - 10.0).abs() < 1e-3);
    assert_eq!(cones.len(), 2);
    assert!(cones.iter().all(|angle| (angle - FRAC_PI_4).abs() < 1e-3));
    assert!((volume(solid) - exact).abs() < 0.05);
}
