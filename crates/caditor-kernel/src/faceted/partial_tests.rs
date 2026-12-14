use std::f64::consts::{FRAC_PI_4, PI};

use caditor_geometry::{Plane, Point2, Point3, Vector3};

use super::{
    cylinder_tests::{only, rebuilt, volume},
    *,
};
use crate::{
    BlendShape, LinearExtent, Profile, ProfileCurve, Selection, blend, extrude, fixtures::cuboid,
    tolerance::SamplingTolerance,
};

const BOX: Vector3 = Vector3::new(30.0, 20.0, 10.0);
const FILLET: f64 = 2.0;

fn exported(solid: &Solid) -> TriangleMesh {
    let extent = solid.bounding_box().unwrap().diagonal();
    let mesh = solid
        .tessellate(&SamplingTolerance::new(extent * 1e-4, 5f64.to_radians()).unwrap())
        .unwrap();
    let single = |value: f64| f64::from(value as f32);

    TriangleMesh {
        positions: mesh
            .positions()
            .iter()
            .map(|point| Point3::new(single(point.x), single(point.y), single(point.z)))
            .collect(),
        triangles: mesh
            .position_triangles()
            .map(|[a, b, c]| [a as usize, b as usize, c as usize])
            .filter(|[a, b, c]| a != b && b != c && c != a)
            .collect(),
    }
}

fn filleted_box() -> Solid {
    let block = cuboid(BOX);
    let edges: Vec<_> = block.edges().map(|(id, _)| id).collect();

    blend(&block, &edges, BlendShape::Fillet { radius: FILLET }, 7).unwrap()
}

fn filleted_box_volume() -> f64 {
    let inner = BOX - Vector3::splat(2.0 * FILLET);

    inner.x * inner.y * inner.z
        + 2.0 * FILLET * (inner.x * inner.y + inner.y * inner.z + inner.x * inner.z)
        + PI * FILLET * FILLET * (inner.x + inner.y + inner.z)
        + 4.0 / 3.0 * PI * FILLET.powi(3)
}

fn rounded_plate(shape: BlendShape) -> Solid {
    let (width, depth, corner, height) = (40.0, 30.0, 6.0, 8.0);
    let point = Point2::new;

    let curves = [
        ProfileCurve::line(0, point(corner, 0.0), point(width - corner, 0.0)),
        ProfileCurve::arc(
            1,
            point(width - corner, corner),
            point(width - corner, 0.0),
            point(width, corner),
        ),
        ProfileCurve::line(2, point(width, corner), point(width, depth - corner)),
        ProfileCurve::arc(
            3,
            point(width - corner, depth - corner),
            point(width, depth - corner),
            point(width - corner, depth),
        ),
        ProfileCurve::line(4, point(width - corner, depth), point(corner, depth)),
        ProfileCurve::arc(
            5,
            point(corner, depth - corner),
            point(corner, depth),
            point(0.0, depth - corner),
        ),
        ProfileCurve::line(6, point(0.0, depth - corner), point(0.0, corner)),
        ProfileCurve::arc(
            7,
            point(corner, corner),
            point(0.0, corner),
            point(corner, 0.0),
        ),
    ];
    let regions = Profile::new(&curves)
        .unwrap()
        .select(&Selection::EvenDepth)
        .unwrap();
    let plate = extrude(
        &Plane::XY,
        &regions,
        LinearExtent::one_side(height).unwrap(),
        1,
    )
    .unwrap();

    let top: Vec<_> = plate
        .edges()
        .filter(|(_, edge)| (edge.curve().point(edge.interval().middle()).z - height).abs() < 1e-9)
        .map(|(id, _)| id)
        .collect();

    blend(&plate, &top, shape, 9).unwrap()
}

fn radii(solid: &Solid) -> Vec<f64> {
    solid
        .faces()
        .filter_map(|(_, face)| match face.surface() {
            Surface::Cylinder(cylinder) => Some(cylinder.radius()),
            Surface::Sphere(sphere) => Some(sphere.radius()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_box_with_every_edge_filleted_gets_a_cylinder_per_edge_and_a_sphere_per_corner() {
    let built = rebuilt(&exported(&filleted_box()));
    let solid = only(&built);

    let rounds = radii(solid);

    assert_eq!(built.cylinders, 12);
    assert_eq!(built.spheres, 8);
    assert_eq!(built.unbuilt_rounds, 0);
    assert_eq!(solid.faces().count(), 26);
    assert_eq!(rounds.len(), 20);
    assert!(
        rounds.iter().all(|radius| (radius - FILLET).abs() < 1e-5),
        "{rounds:?}"
    );
    assert!((volume(solid) - filleted_box_volume()).abs() < 1e-3);
}

#[test]
fn a_rounded_plate_with_filleted_top_edges_gets_a_quarter_torus_round_each_corner() {
    let part = rounded_plate(BlendShape::Fillet { radius: FILLET });

    let built = rebuilt(&exported(&part));
    let solid = only(&built);

    let fillets: Vec<(f64, f64)> = solid
        .faces()
        .filter_map(|(_, face)| match face.surface() {
            Surface::Torus(torus) => Some((torus.major_radius(), torus.minor_radius())),
            _ => None,
        })
        .collect();

    assert_eq!(built.tori, 4);
    assert_eq!(built.cylinders, 8);
    assert_eq!(built.unbuilt_rounds, 0);
    assert_eq!(solid.faces().count(), 18);
    assert!(
        fillets
            .iter()
            .all(|(ring, tube)| (ring - 4.0).abs() < 1e-5 && (tube - FILLET).abs() < 1e-5),
        "{fillets:?}"
    );
    assert!((volume(solid) - volume(&part)).abs() < 1e-3);
}

#[test]
fn a_rounded_plate_with_chamfered_top_edges_gets_a_partial_cone_round_each_corner() {
    let part = rounded_plate(BlendShape::Chamfer { distance: FILLET });

    let built = rebuilt(&exported(&part));
    let solid = only(&built);

    let cones: Vec<f64> = solid
        .faces()
        .filter_map(|(_, face)| match face.surface() {
            Surface::Cone(cone) => Some(cone.half_angle().abs()),
            _ => None,
        })
        .collect();

    assert_eq!(built.cones, 4);
    assert_eq!(built.cylinders, 4);
    assert_eq!(built.unbuilt_rounds, 0);
    assert_eq!(solid.faces().count(), 18);
    assert!(
        cones.iter().all(|angle| (angle - FRAC_PI_4).abs() < 1e-5),
        "{cones:?}"
    );
    assert!((volume(solid) - volume(&part)).abs() < 1e-3);
}

fn filleted_box_with_noise(amplitude: f64) -> TriangleMesh {
    let mut mesh = exported(&filleted_box());
    let inner = (Vector3::splat(FILLET), BOX - Vector3::splat(FILLET));
    let mut state = 0x2545_f491_4f6c_dd1d_u64;

    for point in &mut mesh.positions {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);

        let unit = (state >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0;
        let flat = (0..3).any(|axis| point[axis] == 0.0 || point[axis] == BOX[axis]);

        if !flat {
            let outward = (*point - point.clamp(inner.0, inner.1)).normalize();

            *point += outward * unit * amplitude;
        }
    }
    mesh
}

#[test]
fn noise_within_the_tolerance_still_rounds_a_filleted_box_and_beyond_it_facets() {
    let tolerance = rebuilt(&filleted_box_with_noise(0.0)).fit_tolerance;

    let within = rebuilt(&filleted_box_with_noise(0.25 * tolerance));
    let solid = only(&within);

    assert_eq!(within.cylinders, 12);
    assert_eq!(within.spheres, 8);
    assert_eq!(solid.faces().count(), 26);
    assert!((volume(solid) - filleted_box_volume()).abs() < 0.05);

    let beyond = rebuilt(&filleted_box_with_noise(4.0 * tolerance));

    assert_eq!(beyond.cylinders + beyond.spheres, 0);
    assert!(only(&beyond).faces().count() > 1000);
}
