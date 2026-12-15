use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU};

use caditor_document::{CancelToken, ModelProperties};
use caditor_geometry::{Plane, Point2, Point3, Vector2, Vector3};
use caditor_kernel::{
    AngularExtent, Axis2, BlendShape, Curve, LinearExtent, Profile, ProfileCurve, Selection, Solid,
    Surface, blend, extrude, revolve,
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

fn revolved(curves: &[ProfileCurve]) -> Solid {
    let regions = Profile::new(curves)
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

    revolved(&lines)
}

fn exported_and_read_back(part: &Solid) -> ModelImport {
    exported_at(part, MeshResolution::Fine)
}

fn exported_at(part: &Solid, resolution: MeshResolution) -> ModelImport {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("turned.stl");
    let options = MeshOptions {
        resolution,
        ..MeshOptions::default()
    };

    export_bodies(
        &path,
        ExportFormat::Stl,
        &options,
        &[ExportBody {
            name: "Turned",
            solid: part,
            look: None,
            group: None,
            threads: &[],
            faces: &[],
        }],
        &ModelProperties::default(),
        &CancelToken::never(),
    )
    .unwrap();

    parse_mesh(
        &std::fs::read(&path).unwrap(),
        MeshFormat::Stl,
        "turned.stl",
        "turned",
    )
    .unwrap()
}

#[test]
fn a_turned_part_with_a_chamfer_exported_as_stl_comes_back_with_its_cylinder_and_cone() {
    let imported = exported_and_read_back(&turned(&[
        (0.0, 0.0),
        (10.0, 0.0),
        (10.0, 8.0),
        (9.0, 9.0),
        (6.0, 9.0),
        (4.0, 11.0),
        (4.0, 20.0),
        (0.0, 20.0),
    ]));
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

fn sphere_faces(solid: &Solid) -> Vec<f64> {
    solid
        .faces()
        .filter_map(|(_, face)| match face.surface() {
            Surface::Sphere(sphere) => Some(sphere.radius()),
            _ => None,
        })
        .collect()
}

fn torus_faces(solid: &Solid) -> Vec<(f64, f64)> {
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

#[test]
fn a_turned_part_with_a_fillet_and_a_ball_end_exported_as_stl_comes_back_with_a_torus_and_a_sphere()
{
    let point = Point2::new;
    let part = revolved(&[
        ProfileCurve::line(0, point(0.0, 0.0), point(10.0, 0.0)),
        ProfileCurve::line(1, point(10.0, 0.0), point(10.0, 6.0)),
        ProfileCurve::line(2, point(10.0, 6.0), point(6.0, 6.0)),
        ProfileCurve::arc(3, point(6.0, 8.0), point(4.0, 8.0), point(6.0, 6.0)),
        ProfileCurve::line(4, point(4.0, 8.0), point(4.0, 16.0)),
        ProfileCurve::arc(5, point(0.0, 16.0), point(4.0, 16.0), point(0.0, 20.0)),
        ProfileCurve::line(6, point(0.0, 20.0), point(0.0, 0.0)),
    ]);

    let imported = exported_and_read_back(&part);
    let solid = only(&imported);

    let radii = round_faces(solid);
    let balls = sphere_faces(solid);
    let fillets = torus_faces(solid);
    let exact = PI * 100.0 * 6.0 + PI * 16.0 * 10.0 + spandrel(4.0, 2.0) + 2.0 / 3.0 * PI * 64.0;

    assert_eq!(solid.faces().count(), 6, "{:?}", imported.notes);
    assert_eq!(radii.len(), 2);
    assert!((radii[0] - 4.0).abs() < 1e-3 && (radii[1] - 10.0).abs() < 1e-3);
    assert_eq!(balls.len(), 1);
    assert!((balls[0] - 4.0).abs() < 1e-3, "{balls:?}");
    assert_eq!(fillets.len(), 1);
    assert!(
        (fillets[0].0 - 6.0).abs() < 1e-3 && (fillets[0].1 - 2.0).abs() < 1e-3,
        "{fillets:?}"
    );
    assert!((volume(solid) - exact).abs() < 0.05);
    assert!(
        imported.notes.iter().any(|note| note.starts_with(
            "4 round faces were rebuilt as 2 exact cylinders, 1 exact sphere and 1 exact torus"
        )),
        "{:?}",
        imported.notes
    );
}

#[test]
fn an_stl_pin_with_a_round_end_comes_in_with_an_exact_sphere_and_says_so() {
    let mut profile = vec![(0.0, 0.0), (3.0, 0.0)];

    profile.extend((0..=8).map(|piece| {
        let (sin, cos) = (FRAC_PI_2 * f64::from(piece) / 8.0).sin_cos();

        (if piece == 8 { 0.0 } else { 3.0 * cos }, 20.0 + 3.0 * sin)
    }));

    let imported = parse_mesh(&lathe(&profile, 48), MeshFormat::Stl, "pin.stl", "pin").unwrap();
    let solid = only(&imported);

    assert_eq!(solid.faces().count(), 3);
    assert_eq!(round_faces(solid).len(), 1);
    assert_eq!(sphere_faces(solid).len(), 1);
    assert!((volume(solid) - (PI * 9.0 * 20.0 + 2.0 / 3.0 * PI * 27.0)).abs() < 0.05);
    assert!(
        imported.notes.iter().any(|note| note
            .starts_with("2 round faces were rebuilt as 1 exact cylinder and 1 exact sphere")),
        "{:?}",
        imported.notes
    );
}

fn extruded(curves: &[ProfileCurve], height: f64) -> Solid {
    let regions = Profile::new(curves)
        .unwrap()
        .select(&Selection::EvenDepth)
        .unwrap();

    extrude(
        &Plane::XY,
        &regions,
        LinearExtent::one_side(height).unwrap(),
        1,
    )
    .unwrap()
}

fn noted(imported: &ModelImport, start: &str) -> bool {
    imported.notes.iter().any(|note| note.starts_with(start))
}

#[test]
fn a_filleted_box_exported_as_stl_comes_back_with_a_cylinder_per_edge_and_a_sphere_per_corner() {
    let point = Point2::new;
    let corners = [
        point(0.0, 0.0),
        point(30.0, 0.0),
        point(30.0, 20.0),
        point(0.0, 20.0),
    ];
    let sides: Vec<ProfileCurve> = (0..4)
        .map(|side| ProfileCurve::line(side as u64, corners[side], corners[(side + 1) % 4]))
        .collect();
    let block = extruded(&sides, 10.0);
    let edges: Vec<_> = block.edges().map(|(id, _)| id).collect();

    let part = blend(&block, &edges, BlendShape::Fillet { radius: 2.0 }, 2).unwrap();

    let imported = exported_at(&part, MeshResolution::Standard);
    let solid = only(&imported);

    let radii = round_faces(solid);
    let balls = sphere_faces(solid);
    let exact = 5168.0 + 608.0 * PI / 3.0;

    assert_eq!(solid.faces().count(), 26, "{:?}", imported.notes);
    assert_eq!(radii.len(), 12);
    assert!(radii.iter().all(|radius| (radius - 2.0).abs() < 1e-3));
    assert_eq!(balls.len(), 8);
    assert!(balls.iter().all(|radius| (radius - 2.0).abs() < 1e-3));
    assert!((volume(solid) - exact).abs() < 0.05);
    assert!(
        noted(
            &imported,
            "20 round faces were rebuilt as 12 exact cylinders and 8 exact spheres"
        ),
        "{:?}",
        imported.notes
    );
}

fn rounded_plate(shape: BlendShape) -> Solid {
    let point = Point2::new;
    let plate = extruded(
        &[
            ProfileCurve::line(0, point(6.0, 0.0), point(34.0, 0.0)),
            ProfileCurve::arc(1, point(34.0, 6.0), point(34.0, 0.0), point(40.0, 6.0)),
            ProfileCurve::line(2, point(40.0, 6.0), point(40.0, 24.0)),
            ProfileCurve::arc(3, point(34.0, 24.0), point(40.0, 24.0), point(34.0, 30.0)),
            ProfileCurve::line(4, point(34.0, 30.0), point(6.0, 30.0)),
            ProfileCurve::arc(5, point(6.0, 24.0), point(6.0, 30.0), point(0.0, 24.0)),
            ProfileCurve::line(6, point(0.0, 24.0), point(0.0, 6.0)),
            ProfileCurve::arc(7, point(6.0, 6.0), point(0.0, 6.0), point(6.0, 0.0)),
        ],
        8.0,
    );
    let top: Vec<_> = plate
        .edges()
        .filter(|(_, edge)| (edge.curve().point(edge.interval().middle()).z - 8.0).abs() < 1e-9)
        .map(|(id, _)| id)
        .collect();

    blend(&plate, &top, shape, 2).unwrap()
}

#[test]
fn a_rounded_plate_with_filleted_top_edges_exported_as_stl_comes_back_with_a_quarter_torus_per_corner()
 {
    let part = rounded_plate(BlendShape::Fillet { radius: 2.0 });

    let imported = exported_and_read_back(&part);
    let solid = only(&imported);

    let fillets = torus_faces(solid);

    assert_eq!(solid.faces().count(), 18, "{:?}", imported.notes);
    assert_eq!(round_faces(solid).len(), 8);
    assert_eq!(fillets.len(), 4);
    assert!(
        fillets
            .iter()
            .all(|(ring, tube)| (ring - 4.0).abs() < 1e-3 && (tube - 2.0).abs() < 1e-3),
        "{fillets:?}"
    );
    assert!((volume(solid) - volume(&part)).abs() < 0.05);
    assert!(
        noted(
            &imported,
            "12 round faces were rebuilt as 8 exact cylinders and 4 exact tori"
        ),
        "{:?}",
        imported.notes
    );
}

#[test]
fn a_rounded_plate_with_chamfered_top_edges_exported_as_stl_comes_back_with_a_partial_cone_per_corner()
 {
    let part = rounded_plate(BlendShape::Chamfer { distance: 2.0 });

    let imported = exported_at(&part, MeshResolution::Standard);
    let solid = only(&imported);

    let cones = cone_faces(solid);

    assert_eq!(solid.faces().count(), 18, "{:?}", imported.notes);
    assert_eq!(round_faces(solid).len(), 4);
    assert_eq!(cones.len(), 4);
    assert!(cones.iter().all(|angle| (angle - FRAC_PI_4).abs() < 1e-3));
    assert!((volume(solid) - volume(&part)).abs() < 0.05);
    assert!(
        noted(
            &imported,
            "8 round faces were rebuilt as 4 exact cylinders and 4 exact cones"
        ),
        "{:?}",
        imported.notes
    );
}
