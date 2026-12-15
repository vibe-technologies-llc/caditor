use std::f64::consts::{FRAC_1_SQRT_2, PI, SQRT_2};

use caditor_geometry::{Maths, Plane, Point3, RigidTransform, Vector3};

use super::*;
use crate::{
    build::{LinearExtent, extrude},
    fixtures::{cuboid, cylinder, hollow_cuboid},
    naming::FaceOrigin,
    profile::{Profile, ProfileCurve, Selection},
    test_support::{
        arc, assert_cancelled_anywhere, assert_watertight, cancelled_after, circle, line, rectangle,
    },
    tolerance::SamplingTolerance,
};

pub(super) const SPANDREL_CENTROID: f64 = (10.0 - 3.0 * PI) / (12.0 - 3.0 * PI);

pub(super) fn spandrel(radius: f64) -> f64 {
    (1.0 - PI / 4.0) * radius * radius
}

fn moved(solid: Solid, offset: (f64, f64, f64)) -> Solid {
    let transform =
        RigidTransform::translation(Vector3::new(offset.0, offset.1, offset.2)).unwrap();
    solid.transformed(&transform).unwrap()
}

pub(super) fn swept(plane: Plane, curves: &[ProfileCurve], height: f64) -> Solid {
    let regions = Profile::new(curves)
        .unwrap()
        .select(&Selection::EvenDepth)
        .unwrap();
    extrude(&plane, &regions, LinearExtent::one_side(height).unwrap(), 1).unwrap()
}

pub(super) fn polygon(points: &[(f64, f64)]) -> Vec<ProfileCurve> {
    (0..points.len())
        .map(|index| {
            line(
                index as u64 + 1,
                points[index],
                points[(index + 1) % points.len()],
            )
        })
        .collect()
}

pub(super) fn volume(solid: &Solid) -> f64 {
    solid
        .tessellate(&SamplingTolerance::new(1e-3, 0.05).unwrap())
        .unwrap()
        .mass_properties()
        .volume
}

pub(super) fn check(name: &str, solid: &Solid, expected: f64) {
    assert_eq!(solid.validate(), Ok(()), "{name}");

    assert_watertight(name, &solid.tessellate(&solid.default_tolerance()).unwrap());

    let found = volume(solid);

    assert!(
        (found - expected).abs() <= 2e-3 * expected.abs().max(1.0),
        "{name}: volume {found} instead of {expected}"
    );
}

pub(super) fn edge_through(solid: &Solid, point: (f64, f64, f64)) -> EdgeId {
    let point = Point3::new(point.0, point.1, point.2);
    solid
        .edges()
        .find(|(_, edge)| {
            let parameter = edge.curve().closest_parameter(point, edge.interval());
            edge.curve().point(parameter).distance(point) < 1e-6
        })
        .map(|(id, _)| id)
        .unwrap_or_else(|| panic!("no edge passes through {point}"))
}

pub(super) fn run(solid: &Solid, edges: &[EdgeId], shape: BlendShape) -> Solid {
    match blend(solid, edges, shape, 50) {
        Ok(result) => result,
        Err(error) => panic!("blend failed: {error}"),
    }
}

pub(super) fn fillet(radius: f64) -> BlendShape {
    BlendShape::Fillet { radius }
}

fn blend_faces(solid: &Solid) -> Vec<FaceId> {
    solid
        .faces()
        .filter(|(_, face)| {
            matches!(
                face.origin(),
                Some(FaceOrigin::Fillet { .. } | FaceOrigin::Chamfer { .. })
            )
        })
        .map(|(id, _)| id)
        .collect()
}

#[test]
fn a_box_edge_is_rounded_and_the_face_is_named_after_the_edge() {
    let solid = cuboid(Vector3::splat(10.0));
    let edge = edge_through(&solid, (5.0, 0.0, 10.0));

    let name = solid.edge(edge).unwrap().name();
    let result = run(&solid, &[edge], fillet(2.0));

    check("fillet", &result, 1000.0 - 10.0 * spandrel(2.0));

    assert_eq!(result.faces().count(), 7);

    let faces = blend_faces(&result);

    assert_eq!(faces.len(), 1);

    let face = result.face(faces[0]).unwrap();

    assert_eq!(face.name(), FaceName::blend(50, name));
    assert_eq!(face.origin(), Some(FaceOrigin::Fillet { feature: 50 }));
    assert!(matches!(face.surface(), Surface::Cylinder(_)));
}

#[test]
fn a_box_edge_is_chamfered_by_a_flat_face() {
    let solid = cuboid(Vector3::splat(10.0));
    let edge = edge_through(&solid, (10.0, 5.0, 10.0));

    let result = run(&solid, &[edge], BlendShape::Chamfer { distance: 3.0 });

    check("chamfer", &result, 1000.0 - 10.0 * 4.5);

    let faces = blend_faces(&result);

    assert_eq!(faces.len(), 1);
    assert!(matches!(
        result.face(faces[0]).unwrap().surface(),
        Surface::Plane(_)
    ));
}

#[test]
fn edges_meeting_at_corners_are_mitred_or_rounded() {
    let solid = cuboid(Vector3::splat(10.0));
    let two = [
        edge_through(&solid, (5.0, 0.0, 10.0)),
        edge_through(&solid, (0.0, 5.0, 10.0)),
    ];

    let result = run(&solid, &two, fillet(2.0));

    assert_eq!(result.validate(), Ok(()));
    assert_eq!(result.faces().count(), 8);

    let every: Vec<EdgeId> = solid.edges().map(|(id, _)| id).collect();
    let result = run(&solid, &every, BlendShape::Chamfer { distance: 1.0 });

    assert_eq!(result.validate(), Ok(()));

    assert_watertight(
        "all",
        &result.tessellate(&result.default_tolerance()).unwrap(),
    );

    assert_eq!(blend_faces(&result).len(), 20);

    let result = run(&solid, &every, fillet(1.0));
    let inner: f64 = 8.0;
    let rounded = inner.powi(3) + 6.0 * inner * inner + 3.0 * PI * inner + 4.0 / 3.0 * PI;

    check("rounded box", &result, rounded);

    assert_eq!(blend_faces(&result).len(), 20);
    assert_eq!(result.faces().count(), 26);
}

fn corner_faces(solid: &Solid) -> Vec<FaceId> {
    solid
        .faces()
        .filter(|(_, face)| {
            face.origin() == Some(FaceOrigin::Chamfer { feature: 50 })
                && face.loops().iter().all(|id| {
                    solid
                        .face_loop(*id)
                        .is_some_and(|face_loop| face_loop.coedges().len() == 3)
                })
        })
        .map(|(id, _)| id)
        .collect()
}

#[test]
fn three_chamfers_meeting_at_a_box_corner_end_on_a_triangle() {
    let solid = cuboid(Vector3::splat(10.0));

    let every: Vec<EdgeId> = solid.edges().map(|(id, _)| id).collect();
    let corner = [
        edge_through(&solid, (5.0, 10.0, 10.0)),
        edge_through(&solid, (10.0, 5.0, 10.0)),
        edge_through(&solid, (10.0, 10.0, 5.0)),
    ];
    let all = run(&solid, &every, BlendShape::Chamfer { distance: 1.0 });
    let one = run(&solid, &corner, BlendShape::Chamfer { distance: 1.0 });
    let uneven = run(
        &solid,
        &corner,
        BlendShape::TwoDistanceChamfer {
            first: 1.0,
            second: 2.0,
            flipped: false,
        },
    );

    check("every edge", &all, 1000.0 - 164.0 / 3.0);

    assert_eq!(all.faces().count(), 26);
    assert_eq!(corner_faces(&all).len(), 8);

    check("one corner", &one, 1000.0 - 43.0 / 3.0);

    assert_eq!(corner_faces(&one).len(), 1);
    assert_eq!(uneven.validate(), Ok(()));
    assert_eq!(corner_faces(&uneven).len(), 1);
}

#[test]
fn circular_edges_are_rounded_around_their_axis() {
    let solid = cylinder(5.0, 10.0);
    let rim = edge_through(&solid, (5.0, 0.0, 10.0));

    let result = run(&solid, &[rim], fillet(1.0));
    let ring = 2.0 * PI * (5.0 - SPANDREL_CENTROID) * spandrel(1.0);

    check("rim", &result, 250.0 * PI - ring);

    assert!(matches!(
        result.face(blend_faces(&result)[0]).unwrap().surface(),
        Surface::Torus(_)
    ));

    let chamfered = run(&solid, &[rim], BlendShape::Chamfer { distance: 1.0 });
    let cone = 2.0 * PI * (5.0 - 1.0 / 3.0) * 0.5;

    check("rim chamfer", &chamfered, 250.0 * PI - cone);

    assert!(matches!(
        chamfered
            .face(blend_faces(&chamfered)[0])
            .unwrap()
            .surface(),
        Surface::Cone(_)
    ));

    let plate = cuboid(Vector3::new(10.0, 10.0, 4.0));
    let drill = moved(cylinder(2.0, 6.0), (5.0, 5.0, -1.0));

    let holed = boolean(&plate, &drill, BooleanOperation::Difference).unwrap();
    let hole_rim = edge_through(&holed, (7.0, 5.0, 4.0));

    let result = run(&holed, &[hole_rim], fillet(0.5));
    let ring = 2.0 * PI * (2.0 + 0.5 * SPANDREL_CENTROID) * spandrel(0.5);

    check("hole rim", &result, 400.0 - 16.0 * PI - ring);
}

#[test]
fn inside_corners_are_filled() {
    let l_shape = swept(
        Plane::XY,
        &polygon(&[
            (0.0, 0.0),
            (10.0, 0.0),
            (10.0, 4.0),
            (4.0, 4.0),
            (4.0, 10.0),
            (0.0, 10.0),
        ]),
        5.0,
    );
    let inner = edge_through(&l_shape, (4.0, 4.0, 2.5));

    let result = run(&l_shape, &[inner], fillet(1.0));

    check("inner corner", &result, 5.0 * 64.0 + 5.0 * spandrel(1.0));

    assert_eq!(result.faces().count(), 9);

    let plate = cuboid(Vector3::new(10.0, 10.0, 2.0));
    let boss = moved(cylinder(2.0, 3.0), (5.0, 5.0, 1.0));

    let joined = boolean(&plate, &boss, BooleanOperation::Union).unwrap();
    let foot = edge_through(&joined, (7.0, 5.0, 2.0));

    let result = run(&joined, &[foot], fillet(0.5));
    let ring = 2.0 * PI * (2.0 + 0.5 * SPANDREL_CENTROID) * spandrel(0.5);

    check("boss foot", &result, 200.0 + 8.0 * PI + ring);
}

#[test]
fn smooth_chains_are_followed_from_one_edge() {
    let stadium = [
        line(1, (0.0, 0.0), (10.0, 0.0)),
        arc(2, (10.0, 2.0), (10.0, 0.0), (10.0, 4.0)),
        line(3, (10.0, 4.0), (0.0, 4.0)),
        arc(4, (0.0, 2.0), (0.0, 4.0), (0.0, 0.0)),
    ];
    let slot = swept(Plane::XY, &stadium, 3.0);
    let edge = edge_through(&slot, (5.0, 0.0, 3.0));

    let result = run(&slot, &[edge], fillet(0.5));
    let area = spandrel(0.5);
    let removed = 20.0 * area + 2.0 * PI * (2.0 - 0.5 * SPANDREL_CENTROID) * area;

    check("slot", &result, 3.0 * (40.0 + 4.0 * PI) - removed);

    assert_eq!(blend_faces(&result).len(), 4);
}

fn face_through(solid: &Solid, point: (f64, f64, f64)) -> FaceId {
    let point = Point3::new(point.0, point.1, point.2);
    solid
        .faces()
        .find(|(_, face)| {
            let uv = face.surface().project(point, None);
            face.surface().point(uv.x, uv.y).distance(point) < 1e-6
        })
        .map(|(id, _)| id)
        .unwrap_or_else(|| panic!("no face passes through {point}"))
}

#[test]
fn tangent_faces_spread_across_smooth_edges_only() {
    let stadium = [
        line(1, (0.0, 0.0), (10.0, 0.0)),
        arc(2, (10.0, 2.0), (10.0, 0.0), (10.0, 4.0)),
        line(3, (10.0, 4.0), (0.0, 4.0)),
        arc(4, (0.0, 2.0), (0.0, 4.0), (0.0, 0.0)),
    ];
    let slot = swept(Plane::XY, &stadium, 3.0);
    let side = face_through(&slot, (5.0, 0.0, 1.5));
    let top = face_through(&slot, (5.0, 2.0, 3.0));
    let block = cuboid(Vector3::splat(10.0));
    let rounded = run(
        &block,
        &[edge_through(&block, (5.0, 0.0, 10.0))],
        fillet(2.0),
    );
    let round = blend_faces(&rounded);

    let around = tangent_faces(&slot, &[side]);
    let alone = tangent_faces(&slot, &[top]);
    let beside_round = tangent_faces(&rounded, &round);

    assert_eq!(around.len(), 4);
    assert!(!around.contains(&top));
    assert_eq!(alone, [top]);
    assert_eq!(beside_round.len(), 3);
    assert_eq!(tangent_faces(&block, &[]), []);
}

#[test]
fn slanted_ends_follow_the_face_they_meet() {
    let wedge = swept(
        Plane::XY,
        &polygon(&[(0.0, 0.0), (10.0, 0.0), (8.0, 6.0), (0.0, 6.0)]),
        4.0,
    );
    let edge = edge_through(&wedge, (5.0, 0.0, 4.0));

    let result = run(&wedge, &[edge], fillet(1.0));
    let area = spandrel(1.0);

    check(
        "open end",
        &result,
        4.0 * 54.0 - area * (10.0 - SPANDREL_CENTROID / 3.0),
    );

    let step = swept(
        Plane::XZ,
        &polygon(&[
            (0.0, 0.0),
            (10.0, 0.0),
            (10.0, 3.0),
            (4.0, 3.0),
            (3.0, 6.0),
            (0.0, 6.0),
        ]),
        5.0,
    );
    let edge = edge_through(&step, (7.0, 0.0, 3.0));

    let result = run(&step, &[edge], fillet(1.0));
    let full = 5.0 * 40.5;

    check(
        "wall end",
        &result,
        full - area * (6.0 - SPANDREL_CENTROID / 3.0),
    );
}

#[test]
fn impossible_blends_are_refused_with_the_edge() {
    let solid = cuboid(Vector3::new(10.0, 10.0, 2.0));
    let edge = edge_through(&solid, (5.0, 0.0, 2.0));

    assert_eq!(
        blend(&solid, &[edge], fillet(3.0), 1),
        Err(BlendError::TooLarge(edge))
    );
    assert_eq!(
        blend(&solid, &[edge], fillet(0.0), 1),
        Err(BlendError::InvalidSize)
    );
    assert_eq!(blend(&solid, &[], fillet(1.0), 1), Err(BlendError::NoEdges));

    let stadium = [
        line(1, (0.0, 0.0), (10.0, 0.0)),
        arc(2, (10.0, 2.0), (10.0, 0.0), (10.0, 4.0)),
        line(3, (10.0, 4.0), (0.0, 4.0)),
        arc(4, (0.0, 2.0), (0.0, 4.0), (0.0, 0.0)),
    ];
    let slot = swept(Plane::XY, &stadium, 3.0);
    let seam = edge_through(&slot, (10.0, 0.0, 1.5));

    assert_eq!(
        blend(&slot, &[seam], fillet(0.5), 1),
        Err(BlendError::Smooth(seam))
    );
}

fn blend_every_edge(name: &str, curves: &[ProfileCurve]) {
    let solid = swept(Plane::XY, curves, 3.0);
    let every: Vec<EdgeId> = solid.edges().map(|(id, _)| id).collect();
    let before = volume(&solid);

    for shape in [fillet(0.5), BlendShape::Chamfer { distance: 0.5 }] {
        let result = match blend(&solid, &every, shape, 50) {
            Ok(result) => result,
            Err(error) => panic!("{name} {shape:?}: {error}"),
        };
        let mesh = result.tessellate(&result.default_tolerance()).unwrap();
        let after = mesh.mass_properties().volume;

        assert_eq!(result.validate(), Ok(()), "{name} {shape:?}");

        assert_watertight(name, &mesh);

        assert!(
            after < before && after > 0.8 * before,
            "{name} {shape:?}: {after}"
        );

        for edge in blend_chain(&solid, &every) {
            let edge = solid.edge(edge).unwrap();
            let expected = crate::naming::FaceName::blend(50, edge.name());

            assert!(
                result.faces().any(|(_, face)| face.name() == expected),
                "{name} {shape:?}: an edge was left without its blend face"
            );
        }
    }
}

#[test]
fn every_edge_of_a_wedge() {
    blend_every_edge(
        "wedge",
        &polygon(&[(0.0, 0.0), (10.0, 0.0), (8.0, 6.0), (0.0, 6.0)]),
    );
}

#[test]
fn every_edge_of_a_hexagonal_prism() {
    let hexagon: Vec<(f64, f64)> = (0..6)
        .map(|index| {
            let angle = PI / 3.0 * index as f64;
            (5.0 * angle.cos_libm(), 5.0 * angle.sin_libm())
        })
        .collect();

    blend_every_edge("hexagon", &polygon(&hexagon));
}

#[test]
fn every_edge_of_an_l_shaped_prism() {
    blend_every_edge(
        "l shape",
        &polygon(&[
            (0.0, 0.0),
            (10.0, 0.0),
            (10.0, 4.0),
            (4.0, 4.0),
            (4.0, 10.0),
            (0.0, 10.0),
        ]),
    );
}

#[test]
fn every_edge_of_a_stadium_prism() {
    blend_every_edge(
        "stadium",
        &[
            line(1, (0.0, 0.0), (10.0, 0.0)),
            arc(2, (10.0, 2.0), (10.0, 0.0), (10.0, 4.0)),
            line(3, (10.0, 4.0), (0.0, 4.0)),
            arc(4, (0.0, 2.0), (0.0, 4.0), (0.0, 0.0)),
        ],
    );
}

#[test]
fn turned_parts_are_rounded_on_every_edge() {
    let axis =
        crate::build::Axis2::new(caditor_geometry::Point2::ZERO, caditor_geometry::Vector2::Y)
            .unwrap();
    let turned = |curves: &[ProfileCurve]| {
        let regions = Profile::new(curves)
            .unwrap()
            .select(&Selection::EvenDepth)
            .unwrap();
        crate::build::revolve(
            &Plane::XZ,
            &regions,
            axis,
            crate::build::AngularExtent::full(),
            1,
        )
        .unwrap()
    };
    let shaft = turned(&polygon(&[
        (0.0, 0.0),
        (5.0, 0.0),
        (5.0, 4.0),
        (3.0, 4.0),
        (3.0, 10.0),
        (0.0, 10.0),
    ]));
    let dome = turned(&[
        line(1, (0.0, 0.0), (5.0, 0.0)),
        arc(2, (0.0, 0.0), (5.0, 0.0), (0.0, 5.0)),
        line(3, (0.0, 5.0), (0.0, 0.0)),
    ]);

    for (name, solid) in [("shaft", shaft), ("dome", dome)] {
        let every: Vec<EdgeId> = solid.edges().map(|(id, _)| id).collect();
        let before = volume(&solid);

        for shape in [fillet(0.5), BlendShape::Chamfer { distance: 0.5 }] {
            let result = match blend(&solid, &every, shape, 50) {
                Ok(result) => result,
                Err(error) => panic!("{name} {shape:?}: {error}"),
            };

            assert_eq!(result.validate(), Ok(()), "{name} {shape:?}");

            assert_watertight(
                name,
                &result.tessellate(&result.default_tolerance()).unwrap(),
            );

            let after = volume(&result);

            assert!(
                (after - before).abs() < 0.1 * before,
                "{name} {shape:?}: {after}"
            );
            assert!(!blend_faces(&result).is_empty());
        }
    }
}

#[test]
fn a_face_that_narrows_away_from_the_middle_of_the_edge_is_too_small() {
    let notched = swept(
        Plane::XY,
        &polygon(&[
            (0.0, 0.0),
            (10.0, 0.0),
            (10.0, 4.0),
            (3.0, 4.0),
            (3.0, 0.2),
            (2.0, 0.2),
            (2.0, 4.0),
            (0.0, 4.0),
        ]),
        3.0,
    );
    let (front, _) = notched
        .edges()
        .find(|(_, edge)| {
            let middle = edge.curve().point(edge.interval().middle());
            (middle - caditor_geometry::Point3::new(5.0, 0.0, 3.0)).length() < 1e-9
        })
        .unwrap();

    assert!(matches!(
        blend(&notched, &[front], fillet(0.5), 60),
        Err(BlendError::TooLarge(edge)) if edge == front
    ));
    assert!(blend(&notched, &[front], fillet(0.1), 60).is_ok());
}

#[test]
fn every_refusal_names_what_cannot_be_blended() {
    let block = cuboid(Vector3::new(10.0, 10.0, 2.0));
    let gone = EdgeId::from_index(999).unwrap();

    assert_eq!(
        blend(&block, &[gone], fillet(1.0), 1),
        Err(BlendError::MissingEdge(gone))
    );

    let sheared = swept(
        Plane::XY,
        &polygon(&[(0.0, 0.0), (10.0, 0.0), (10.0, 5.0), (-60.0, 5.0)]),
        2.0,
    );
    let long = edge_through(&sheared, (5.0, 0.0, 2.0));

    assert!(
        matches!(
            blend(&sheared, &[long], fillet(0.2), 1),
            Err(BlendError::UnsupportedEnd { edge, vertex: Some(_) }) if edge == long
        ),
        "a blend along an edge that meets its end face at a glancing angle is refused"
    );
}

#[test]
fn an_edge_the_fill_swallowed_is_named_as_lost() {
    let block = swept(
        Plane::XY,
        &polygon(&[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)]),
        10.0,
    );
    let edge = edge_through(&block, (5.0, 0.0, 10.0));

    let reference = EdgeReference::capture(&block, edge).unwrap();
    let filled = swept(
        Plane::XY,
        &polygon(&[(0.0, 0.0), (10.0, 0.0), (0.0, 10.0)]),
        10.0,
    );

    assert_eq!(
        find_again(&filled, &[(edge, reference)], |reference| {
            carried_onto_bevels(&filled, reference, &[], FaceOrigin::Chamfer { feature: 50 })
        }),
        Err(BlendError::Lost(edge))
    );
    assert_eq!(
        find_again(
            &block,
            &[(edge, EdgeReference::capture(&block, edge).unwrap())],
            |_| Vec::new()
        )
        .unwrap()
        .get(&edge),
        Some(&edge)
    );
}

#[test]
fn an_error_on_an_edge_the_fill_made_is_reported_after_the_fill() {
    let chosen = EdgeId::from_index(3).unwrap();
    let made = EdgeId::from_index(40).unwrap();

    let original = |edge: EdgeId| if edge == made { None } else { Some(chosen) };

    assert_eq!(
        BlendError::TooLarge(made).remapped(original),
        BlendError::AfterFill(Box::new(BlendError::TooLarge(made)))
    );
    assert_eq!(
        BlendError::Smooth(EdgeId::from_index(7).unwrap()).remapped(original),
        BlendError::Smooth(chosen)
    );
    assert_eq!(
        BlendError::InvalidSize.remapped(original),
        BlendError::InvalidSize
    );
}

#[test]
fn every_rim_of_a_perforated_plate_is_rounded_at_once() {
    let mut curves = polygon(&[(0.0, 0.0), (44.0, 0.0), (44.0, 32.0), (0.0, 32.0)]);

    for row in 0..3 {
        for column in 0..2 {
            curves.push(crate::test_support::circle(
                100 + row * 2 + column,
                (10.0 + 12.0 * row as f64, 10.0 + 12.0 * column as f64),
                3.0,
            ));
        }
    }

    let plate = swept(Plane::XY, &curves, 5.0);
    let rims: Vec<EdgeId> = plate
        .edges()
        .filter(|(_, edge)| {
            matches!(edge.curve(), Curve::Circle(_))
                && edge.curve().point(edge.interval().start()).z > 4.0
        })
        .map(|(id, _)| id)
        .collect();

    assert_eq!(rims.len(), 6);

    let result = run(&plate, &rims, fillet(1.0));
    let hole = PI * 9.0 * 5.0;
    let rounded = 2.0 * PI * (3.0 + SPANDREL_CENTROID) * spandrel(1.0);

    check(
        "perforated",
        &result,
        44.0 * 32.0 * 5.0 - 6.0 * (hole + rounded),
    );

    assert_eq!(blend_faces(&result).len(), 6);
}

#[test]
fn a_blend_around_an_almost_full_circle_with_slanted_ends_names_the_edge() {
    let slot = moved(cuboid(Vector3::new(10.0, 0.4, 7.0)), (5.0, -0.2, -1.0));
    let solid = boolean(&cylinder(10.0, 5.0), &slot, BooleanOperation::Difference).unwrap();
    let edge = edge_through(&solid, (-10.0, 0.0, 5.0));

    assert_eq!(
        blend(&solid, &[edge], fillet(1.0), 50),
        Err(BlendError::WrapsAround(edge))
    );
}

#[test]
fn a_hole_between_the_sampled_points_of_a_foot_refuses_the_blend() {
    let block = cuboid(Vector3::splat(10.0));
    let near = moved(cylinder(0.3, 3.0), (1.5, 2.0, 8.0));

    let pierced = boolean(&block, &near, BooleanOperation::Difference).unwrap();
    let edge = edge_through(&pierced, (5.0, 0.0, 10.0));

    assert_eq!(
        blend(&pierced, &[edge], fillet(2.0), 50),
        Err(BlendError::TooLarge(edge))
    );

    let far = moved(cylinder(0.3, 3.0), (1.5, 5.0, 8.0));
    let clear = boolean(&block, &far, BooleanOperation::Difference).unwrap();
    let edge = edge_through(&clear, (5.0, 0.0, 10.0));
    let hole = PI * 0.3 * 0.3 * 2.0;

    check(
        "clear of the hole",
        &run(&clear, &[edge], fillet(2.0)),
        1000.0 - hole - 10.0 * spandrel(2.0),
    );
}

#[test]
fn edges_of_one_lump_are_blended_without_disturbing_the_others() {
    let mut curves = polygon(&[(0.0, 0.0), (4.0, 0.0), (4.0, 4.0), (0.0, 4.0)]);

    curves.extend(
        polygon(&[(6.0, 0.0), (10.0, 0.0), (10.0, 4.0), (6.0, 4.0)])
            .into_iter()
            .map(|mut curve| {
                curve.entity += 10;
                curve
            }),
    );

    let blocks = swept(Plane::XY, &curves, 4.0);
    let right = edge_through(&blocks, (10.0, 4.0, 2.0));
    let left = edge_through(&blocks, (0.0, 0.0, 2.0));

    let one = run(&blocks, &[right], fillet(1.0));

    check("one lump rounded", &one, 128.0 - 4.0 * spandrel(1.0));

    assert_eq!(one.shells().count(), 2);

    let both = run(&blocks, &[right, left], fillet(1.0));

    check("both lumps rounded", &both, 128.0 - 8.0 * spandrel(1.0));

    assert_eq!(both.shells().count(), 2);
}

#[test]
fn edges_of_a_body_and_of_its_void_are_blended() {
    let hollow = hollow_cuboid(10.0, 2.0);
    let material = 1000.0 - 8.0;
    let outer = edge_through(&hollow, (10.0, 10.0, 5.0));
    let inner = edge_through(&hollow, (6.0, 6.0, 5.0));

    let rounded = run(&hollow, &[outer], fillet(1.0));

    check("outer edge", &rounded, material - 10.0 * spandrel(1.0));

    assert_eq!(rounded.shells().count(), 2);

    let filled = run(&hollow, &[inner], fillet(0.5));

    check("void edge", &filled, material + 2.0 * spandrel(0.5));

    assert_eq!(filled.shells().count(), 2);

    let bevelled = run(&hollow, &[inner], BlendShape::Chamfer { distance: 0.5 });

    check("void edge chamfer", &bevelled, material + 2.0 * 0.125);
}

#[test]
fn a_blend_cancelled_anywhere_stops_with_cancelled() {
    let block = cuboid(Vector3::new(10.0, 8.0, 6.0));
    let edges = [
        edge_through(&block, (10.0, 8.0, 3.0)),
        edge_through(&block, (5.0, 8.0, 6.0)),
    ];

    assert_cancelled_anywhere(
        "rounded block",
        || blend(&block, &edges, fillet(1.0), 50),
        |error| matches!(error, BlendError::Cancelled(_)),
    );
}

fn is_too_large(result: Result<Solid, BlendError>) -> bool {
    matches!(result, Err(BlendError::TooLarge(_)))
}

#[test]
fn feet_that_cross_on_a_cylinder_wall_are_refused() {
    let solid = cylinder(5.0, 10.0);
    let rims = [
        edge_through(&solid, (5.0, 0.0, 0.0)),
        edge_through(&solid, (5.0, 0.0, 10.0)),
    ];

    assert!(is_too_large(blend(&solid, &rims, fillet(5.5), 50)));
    assert!(is_too_large(blend(
        &solid,
        &rims,
        BlendShape::Chamfer { distance: 5.5 },
        50
    )));

    for radius in [3.0, 4.0, 4.9] {
        let result = run(&solid, &rims, fillet(radius));
        let ring = 2.0 * PI * (5.0 - radius * SPANDREL_CENTROID) * spandrel(radius);

        check("both rims", &result, 250.0 * PI - 2.0 * ring);

        assert_eq!(blend_faces(&result).len(), 2);
    }
}

#[test]
fn a_blend_whose_tool_cannot_be_applied_names_that_tools_edge() {
    let solid = cuboid(Vector3::splat(10.0));
    let edge = edge_through(&solid, (5.0, 0.0, 10.0));
    let along_the_edge = moved(cuboid(Vector3::splat(10.0)), (0.0, -10.0, 10.0));

    let error = applied(
        &solid,
        &[along_the_edge],
        &[Some(edge)],
        BooleanOperation::Union,
    )
    .unwrap_err();

    assert!(
        matches!(
            error,
            BlendError::Boolean {
                error: BooleanError::NonManifold(_),
                edge: Some(named),
            } if named == edge
        ),
        "{error:?}"
    );
}

#[test]
fn feet_that_cross_on_the_side_of_a_box_are_refused() {
    let solid = cuboid(Vector3::new(40.0, 40.0, 10.0));
    let horizontal: Vec<EdgeId> = solid
        .edges()
        .filter(|(_, edge)| {
            let start = edge.curve().point(edge.interval().start());
            let end = edge.curve().point(edge.interval().end());
            (start.z - end.z).abs() < 1e-9
        })
        .map(|(id, _)| id)
        .collect();

    assert_eq!(horizontal.len(), 8);

    assert!(is_too_large(blend(&solid, &horizontal, fillet(6.0), 50)));

    let result = run(&solid, &horizontal, fillet(4.0));

    assert_eq!(result.validate(), Ok(()));
}

fn tab_narrowing_to_an_arc() -> (Solid, [EdgeId; 2]) {
    let shoulder = 10.0 * SQRT_2;
    let heel = 10.0 * 3.0_f64.sqrt();

    let tab = swept(
        Plane::XY,
        &[
            line(1, (6.0, -10.0), (heel, -10.0)),
            arc(2, (0.0, 0.0), (heel, -10.0), (shoulder, shoulder)),
            line(3, (shoulder, shoulder), (6.0, shoulder)),
            line(4, (6.0, shoulder), (6.0, -10.0)),
        ],
        10.0,
    );

    let rim = edge_through(&tab, (20.0, 0.0, 10.0));
    let side = edge_through(&tab, (6.0, 0.0, 10.0));
    (tab, [rim, side])
}

#[test]
fn feet_crossing_past_the_end_of_an_arc_edge_are_refused() {
    let (tab, edges) = tab_narrowing_to_an_arc();

    let refused = blend(&tab, &edges, fillet(4.0), 50);
    let short_of_the_side = run(&tab, &edges, fillet(2.0));

    assert!(
        matches!(refused, Err(BlendError::TooLarge(edge)) if edges.contains(&edge)),
        "{refused:?}"
    );
    assert_eq!(short_of_the_side.validate(), Ok(()));

    for edge in edges {
        assert_eq!(run(&tab, &[edge], fillet(4.0)).validate(), Ok(()));
    }
}

#[test]
fn feet_that_meet_exactly_are_not_a_crossing() {
    let solid = cylinder(5.0, 10.0);
    let rims = [
        edge_through(&solid, (5.0, 0.0, 0.0)),
        edge_through(&solid, (5.0, 0.0, 10.0)),
    ];

    assert!(!is_too_large(blend(&solid, &rims, fillet(4.9), 50)));
}

#[test]
fn a_knife_edge_between_antiparallel_faces_is_not_smooth() {
    let up = Vector3::Z;

    assert!(smooth_within(up, up));
    assert!(!smooth_within(up, -up));
    assert!(knife_within(up, -up));
    assert!(!knife_within(up, up));
    assert!(!knife_within(up, Vector3::X));
    assert!(parallel_within(up, -up, SMOOTH_TOLERANCE));
}

#[test]
fn a_size_within_the_resolution_is_refused_in_words() {
    let solid = cuboid(Vector3::new(10.0, 10.0, 2.0));
    let edge = edge_through(&solid, (5.0, 0.0, 2.0));

    let refusal = blend(&solid, &[edge], fillet(5e-7), 1).unwrap_err();

    assert_eq!(refusal, BlendError::InvalidSize);
    assert!(refusal.to_string().contains("0.000001 mm"));
}

#[test]
fn a_tangent_chain_runs_along_smooth_joins_and_stops_at_corners() {
    let stadium = [
        line(1, (0.0, 0.0), (10.0, 0.0)),
        arc(2, (10.0, 2.0), (10.0, 0.0), (10.0, 4.0)),
        line(3, (10.0, 4.0), (0.0, 4.0)),
        arc(4, (0.0, 2.0), (0.0, 4.0), (0.0, 0.0)),
    ];
    let slot = swept(Plane::XY, &stadium, 3.0);
    let top = edge_through(&slot, (5.0, 0.0, 3.0));
    let upright = edge_through(&slot, (10.0, 0.0, 1.5));

    assert_eq!(tangent_chain(&slot, &[top]).len(), 4);
    assert_eq!(tangent_chain(&slot, &[upright]), vec![upright]);
    assert_eq!(tangent_chain(&slot, &[]), Vec::new());

    let block = cuboid(Vector3::new(4.0, 4.0, 4.0));
    let edge = edge_through(&block, (2.0, 0.0, 4.0));

    assert_eq!(tangent_chain(&block, &[edge]), vec![edge]);
}

#[test]
fn tools_apart_are_joined_as_lumps_without_a_boolean() {
    let apart: Vec<Solid> = (0..4)
        .map(|index| moved(cylinder(1.0, 2.0), (5.0 * f64::from(index), 0.0, 0.0)))
        .collect();
    let overlapping = [
        cylinder(1.0, 2.0),
        moved(cylinder(1.0, 2.0), (1.0, 0.0, 0.0)),
    ];

    let (groups, polls) = cancelled_after(0, || grouped(&apart));
    let (stopped, _) = cancelled_after(0, || grouped(&overlapping));
    let groups = groups.unwrap();
    let [group] = groups.as_slice() else {
        panic!("{} groups", groups.len());
    };
    let mut members = group.members.clone();

    members.sort_unstable();

    assert_eq!(polls, 0);
    assert_eq!(members, vec![0, 1, 2, 3]);
    assert_eq!(group.solid.shells().count(), 4);

    check("four cylinders apart", &group.solid, 4.0 * 2.0 * PI);

    assert!(matches!(stopped, Err(BooleanError::Cancelled(_))));
}

pub(super) fn block_at(min: (f64, f64, f64), size: (f64, f64, f64), feature: u64) -> Solid {
    let (x, y, z) = min;
    let (width, depth, height) = size;

    let curves = polygon(&[
        (x, y),
        (x + width, y),
        (x + width, y + depth),
        (x, y + depth),
    ]);
    let regions = Profile::new(&curves)
        .unwrap()
        .select(&Selection::EvenDepth)
        .unwrap();
    let plane = Plane::from_frame(Point3::new(0.0, 0.0, z), Vector3::Z, Vector3::X).unwrap();
    extrude(
        &plane,
        &regions,
        LinearExtent::one_side(height).unwrap(),
        feature,
    )
    .unwrap()
}

fn bossed_block() -> Solid {
    let block = block_at((0.0, 0.0, 0.0), (10.0, 10.0, 10.0), 1);
    let boss = block_at((3.0, 3.0, 10.0), (4.0, 4.0, 4.0), 2);
    boolean(&block, &boss, BooleanOperation::Union).unwrap()
}

#[test]
fn a_chamfer_runs_off_an_acute_end_onto_the_face_it_meets() {
    let acute = swept(
        Plane::XY,
        &polygon(&[(0.0, 0.0), (10.0, 0.0), (0.0, 5.0)]),
        4.0,
    );
    let edge = edge_through(&acute, (5.0, 0.0, 0.0));
    let along_the_whole_edge = 10.0 * 1.125;
    let beyond_where_the_face_narrows = 2.0 * (1.5 * 1.125 - 1.5f64.powi(3) / 6.0);

    let result = run(&acute, &[edge], BlendShape::Chamfer { distance: 1.5 });

    check(
        "acute end",
        &result,
        100.0 - (along_the_whole_edge - 3.0 * 1.125 + beyond_where_the_face_narrows),
    );

    assert!(blend(&acute, &[edge], fillet(1.5), 50).is_ok());
}

#[test]
fn chosen_edges_meeting_at_a_corner_of_the_other_kind_are_mitred() {
    let l_shape = swept(
        Plane::XY,
        &polygon(&[
            (0.0, 0.0),
            (10.0, 0.0),
            (10.0, 4.0),
            (4.0, 4.0),
            (4.0, 10.0),
            (0.0, 10.0),
        ]),
        5.0,
    );
    let inside = [
        edge_through(&l_shape, (4.0, 7.0, 5.0)),
        edge_through(&l_shape, (7.0, 4.0, 5.0)),
    ];
    let boss = bossed_block();
    let base: Vec<EdgeId> = [
        (5.0, 3.0, 10.0),
        (3.0, 5.0, 10.0),
        (5.0, 7.0, 10.0),
        (7.0, 5.0, 10.0),
    ]
    .into_iter()
    .map(|point| edge_through(&boss, point))
    .collect();
    let mitred_corner = 1.0 / 3.0;

    let bevelled = run(&l_shape, &inside, BlendShape::Chamfer { distance: 1.0 });
    let skirted = run(&boss, &base, BlendShape::Chamfer { distance: 1.0 });

    check(
        "inside corner",
        &bevelled,
        320.0 - 2.0 * 3.0 - mitred_corner,
    );

    assert_eq!(bevelled.faces().count(), 10);

    check(
        "boss base",
        &skirted,
        1064.0 + 4.0 * 2.0 + 4.0 * mitred_corner,
    );

    assert_eq!(skirted.faces().count(), 15);
}

#[test]
fn a_convex_edge_rising_from_bevelled_concave_edges_carries_their_bevel_round_its_own() {
    let boss = bossed_block();
    let rising = edge_through(&boss, (3.0, 3.0, 12.0));

    let corner = [
        edge_through(&boss, (5.0, 3.0, 10.0)),
        edge_through(&boss, (3.0, 5.0, 10.0)),
        rising,
    ];
    let section = 0.5 * 0.5 * 0.5;
    let along_base = 3.5 + 3.5 + 0.5 * 2f64.sqrt();
    let mitred_corner = section * 2.0 * (0.5 / 3.0) * (PI / 8.0).tan_libm();
    let upright = section * 4.0;

    let chamfered = run(&boss, &corner, BlendShape::Chamfer { distance: 0.5 });
    let filleted = run(&boss, &corner, fillet(0.5));

    check(
        "bevel round the upright's bevel",
        &chamfered,
        1064.0 - upright + section * along_base + 2.0 * mitred_corner,
    );

    assert!(!has_edge_through(&chamfered, (3.25, 3.25, 10.0)));

    check(
        "round the upright's round",
        &filleted,
        1064.0 - 4.0 * spandrel(0.5)
            + spandrel(0.5) * (7.0 + PI / 2.0 * 0.5 * (1.0 + SPANDREL_CENTROID)),
    );
}

#[test]
fn a_convex_edge_rising_from_one_bevelled_concave_edge_keeps_the_bevel_s_end_sharp() {
    let boss = bossed_block();
    let base_and_upright = [
        edge_through(&boss, (5.0, 3.0, 10.0)),
        edge_through(&boss, (7.0, 3.0, 12.0)),
    ];

    let chamfered = run(
        &boss,
        &base_and_upright,
        BlendShape::Chamfer { distance: 0.5 },
    );
    let filleted = run(&boss, &base_and_upright, fillet(0.5));

    assert_eq!(chamfered.validate(), Ok(()));
    assert_eq!(filleted.validate(), Ok(()));
    assert!(has_edge_through(&chamfered, (7.0, 2.75, 10.25)));
}

fn edges_where(solid: &Solid, keep: impl Fn(Point3) -> bool) -> Vec<EdgeId> {
    solid
        .edges()
        .filter(|(_, edge)| keep(edge.curve().point(edge.interval().middle())))
        .map(|(id, _)| id)
        .collect()
}

#[test]
fn feet_meeting_exactly_on_a_face_use_it_up() {
    let boss = bossed_block();
    let skirt_and_rim = edges_where(&boss, |middle| (middle.z - 10.0).abs() < 1e-9);
    let block = block_at((0.0, 0.0, 0.0), (10.0, 4.0, 10.0), 1);
    let long_top_edges = edges_where(&block, |middle| {
        (middle.z - 10.0).abs() < 1e-9 && (middle.x - 5.0).abs() < 1e-9
    });
    let section = |distance: f64| distance * distance / 2.0;
    let skirt = section(1.5) * (4.0 * 4.0 + 4.0 * 1.0);
    let rim = section(1.5) * 4.0 * (10.0 - 2.0 * 0.5);

    let touching = run(&boss, &skirt_and_rim, BlendShape::Chamfer { distance: 1.5 });
    let ridged = run(
        &block,
        &long_top_edges,
        BlendShape::Chamfer { distance: 2.0 },
    );

    assert_eq!(skirt_and_rim.len(), 8);

    check(
        "skirt meeting the rim chamfer",
        &touching,
        1064.0 + skirt - rim,
    );

    assert!(!has_edge_through(&touching, (0.75, 5.0, 10.0)));
    assert_eq!(long_top_edges.len(), 2);

    check("ridge", &ridged, 400.0 - 2.0 * 10.0 * section(2.0));

    assert!(has_edge_through(&ridged, (5.0, 2.0, 10.0)));
}

#[test]
fn round_feet_meeting_exactly_on_a_face_use_it_up() {
    let boss = bossed_block();
    let skirt_and_rim = edges_where(&boss, |middle| (middle.z - 10.0).abs() < 1e-9);
    let block = block_at((0.0, 0.0, 0.0), (10.0, 4.0, 10.0), 1);
    let long_top_edges = edges_where(&block, |middle| {
        (middle.z - 10.0).abs() < 1e-9 && (middle.x - 5.0).abs() < 1e-9
    });
    let inset = 1.5 * SPANDREL_CENTROID;
    let skirt = spandrel(1.5) * (4.0 * 4.0 + 4.0 * 2.0 * inset);
    let rim = spandrel(1.5) * 4.0 * (10.0 - 2.0 * inset);

    let touching = run(&boss, &skirt_and_rim, fillet(1.5));
    let half_round = run(&block, &long_top_edges, fillet(2.0));

    check(
        "skirt meeting the rim fillet",
        &touching,
        1064.0 + skirt - rim,
    );
    check(
        "half round",
        &half_round,
        400.0 - 2.0 * 10.0 * spandrel(2.0),
    );
}

fn pocket_of_width(width: f64) -> Solid {
    let start = 5.0 - width / 2.0;
    boolean(
        &block_at((0.0, 0.0, 0.0), (10.0, 10.0, 10.0), 1),
        &block_at((start, start, 6.0), (width, width, 4.0), 2),
        BooleanOperation::Difference,
    )
    .unwrap()
}

fn pocketed_block() -> Solid {
    pocket_of_width(4.0)
}

#[test]
fn fills_using_up_a_pocket_s_walls_carry_its_rim_onto_the_corner_bevels() {
    let pocketed = pocketed_block();
    let inside =
        |middle: Point3| (3.0..=7.0).contains(&middle.x) && (3.0..=7.0).contains(&middle.y);

    let pocket = edges_where(&pocketed, inside);
    let above_floor = edges_where(&pocketed, |middle| inside(middle) && middle.z > 6.0 + 1e-9);
    let corners = edges_where(&pocketed, |middle| {
        inside(middle) && (middle.z - 8.0).abs() < 1e-9
    });
    let below_rim = edges_where(&pocketed, |middle| inside(middle) && middle.z < 10.0 - 1e-9);
    let one_rim: Vec<EdgeId> = [edge_through(&pocketed, (5.0, 3.0, 10.0))]
        .into_iter()
        .chain(corners.iter().copied())
        .collect();
    let chamfer = |distance| BlendShape::Chamfer { distance };
    let pocketed_volume = 1000.0 - 4.0 * 4.0 * 4.0;
    let corner_bevels = 4.0 * (2.0 * 2.0 / 2.0) * 4.0;
    let diamond = 2.0 * 2.0 * 2.0;
    let funnel_under_the_diamond = 8.0;
    let rim_bevel = (2.0 * 2.0 / 2.0) * 2.0 * 2f64.sqrt();
    let rim_bevel_mitre = 4.0 / 3.0;
    let cut_off_by_the_next_wall = 2.0 * 2.0 * 2.0 / 6.0;
    let rim_round_the_bore = spandrel(2.0) * 2.0 * PI * (2.0 + 2.0 * SPANDREL_CENTROID);
    let bore_over_the_ball = PI * 2.0 * 2.0 * 2.0;
    let ball_under_the_bore = 2.0 / 3.0 * PI * 2.0 * 2.0 * 2.0;

    let every_edge = run(&pocketed, &pocket, chamfer(2.0));
    let without_floor = run(&pocketed, &above_floor, chamfer(2.0));
    let one_wall = run(&pocketed, &one_rim, chamfer(2.0));
    let rounded = run(&pocketed, &above_floor, fillet(2.0));
    let filled_round = run(&pocketed, &below_rim, fillet(2.0));
    let every_edge_rounded = run(&pocketed, &pocket, fillet(2.0));

    assert_eq!(pocket.len(), 12);
    assert_eq!(above_floor.len(), 8);
    assert_eq!(corners.len(), 4);
    assert_eq!(below_rim.len(), 8);

    check(
        "every edge",
        &every_edge,
        1000.0
            - diamond * 2.0
            - funnel_under_the_diamond
            - 4.0 * (rim_bevel + 2.0 * rim_bevel_mitre),
    );
    check(
        "rim and corners",
        &without_floor,
        pocketed_volume + corner_bevels - 4.0 * (rim_bevel + 2.0 * rim_bevel_mitre),
    );
    check(
        "one rim edge and the corners",
        &one_wall,
        pocketed_volume + corner_bevels
            - 2.0 * (rim_bevel + rim_bevel_mitre - cut_off_by_the_next_wall),
    );
    check(
        "rim and corners rounded",
        &rounded,
        1000.0 - PI * 2.0 * 2.0 * 4.0 - rim_round_the_bore,
    );
    check(
        "corners and floor rounded",
        &filled_round,
        1000.0 - bore_over_the_ball - ball_under_the_bore,
    );
    check(
        "every edge rounded",
        &every_edge_rounded,
        1000.0 - bore_over_the_ball - ball_under_the_bore - rim_round_the_bore,
    );

    assert!(!has_edge_through(&every_edge, (4.0, 4.0, 10.0)));
    assert!(has_edge_through(&every_edge, (4.0, 4.0, 8.0)));
    assert!(has_edge_through(
        &every_edge,
        (4.0 - 2f64.sqrt(), 4.0 - 2f64.sqrt(), 10.0)
    ));
    assert!(has_edge_through(&one_wall, (4.0, 6.0, 10.0)));
    assert!(blend(&pocketed, &pocket, chamfer(1.9), 50).is_ok());
    assert!(!has_edge_through(&every_edge_rounded, (5.0, 3.0, 9.0)));
    assert!(has_edge_through(&every_edge_rounded, (5.0, 3.0, 8.0)));
    assert!(has_edge_through(&every_edge_rounded, (5.0, 1.0, 10.0)));
}

#[test]
fn a_pocket_a_sliver_wider_than_two_chamfers_bevels_its_rim_round_the_corner_bevels() {
    let chamfered = |width: f64| {
        let pocketed = pocket_of_width(width);
        let reach = width / 2.0 + 1e-6;

        let pocket = edges_where(&pocketed, |middle| {
            (middle.x - 5.0).abs() <= reach && (middle.y - 5.0).abs() <= reach
        });

        assert_eq!(pocket.len(), 12, "{width} mm pocket");

        run(&pocketed, &pocket, BlendShape::Chamfer { distance: 2.0 })
    };
    let widths = [4.005, 4.01, 4.05, 4.2];
    let mitred_beyond_the_facet = (2.0 - 2f64.sqrt()).powi(2) / 2.0 * 2f64.powi(3) / 3.0;

    let exact = chamfered(4.0);
    let slivered: Vec<Solid> = widths.iter().map(|width| chamfered(*width)).collect();
    let volumes: Vec<f64> = slivered.iter().map(volume).collect();
    let back_to_four = 2.0 * volumes[0] - volumes[1];
    let corner = 5.0 - 4.01 / 2.0 + 1.0;
    let wall = 5.0 - 4.01 / 2.0;

    for (width, solid) in widths.iter().zip(&slivered) {
        assert_eq!(solid.validate(), Ok(()), "{width} mm pocket");

        assert_watertight(
            &format!("{width} mm pocket"),
            &solid.tessellate(&solid.default_tolerance()).unwrap(),
        );
    }

    assert!(
        volumes.windows(2).all(|pair| pair[0] > pair[1]),
        "volumes {volumes:?} do not shrink as the pocket widens"
    );
    assert!(
        (back_to_four - volume(&exact) - 4.0 * mitred_beyond_the_facet).abs() <= 1e-2,
        "the slivered pockets lead back to {back_to_four} instead of the 4 mm pocket's {} and its \
         four mitred corners",
        volume(&exact)
    );
    assert!(!has_edge_through(&slivered[1], (corner, corner, 10.0)));
    assert!(has_edge_through(
        &slivered[1],
        (corner - 2f64.sqrt(), corner - 2f64.sqrt(), 10.0)
    ));
    assert!(has_edge_through(&slivered[1], (corner, corner, 8.0)));
    assert!(!has_edge_through(&slivered[1], (5.0, wall, 10.0)));
    assert!(has_edge_through(&slivered[1], (5.0, wall - 2.0, 10.0)));
}

#[test]
fn one_rim_edge_of_a_pocket_with_chamfered_corners_follows_the_width_onto_the_next_walls() {
    let chamfered = |width: f64| {
        let pocketed = pocket_of_width(width);
        let reach = width / 2.0 + 1e-6;

        let corners = edges_where(&pocketed, |middle| {
            (middle.x - 5.0).abs() <= reach
                && (middle.y - 5.0).abs() <= reach
                && (middle.z - 8.0).abs() < 1e-9
        });
        let rim = edge_through(&pocketed, (5.0, 5.0 - width / 2.0, 10.0));

        let chosen: Vec<EdgeId> = [rim].into_iter().chain(corners).collect();

        assert_eq!(chosen.len(), 5, "{width} mm pocket");

        run(&pocketed, &chosen, BlendShape::Chamfer { distance: 2.0 })
    };
    let step = 0.005;
    let widths = [4.0 + step, 4.0 + 2.0 * step];
    let pocketed_volume = 1000.0 - 4.0 * 4.0 * 4.0;
    let corner_bevels = 4.0 * (2.0 * 2.0 / 2.0) * 4.0;
    let along_two_corner_bevels = 2.0 * (2.0 * 2.0 / 2.0) * 2.0 * 2f64.sqrt();
    let mitre = 2.0 * 2.0 * 2.0 / 3.0;
    let cut_off_by_the_next_walls = 2.0 * (2.0 * 2.0 * 2.0 / 6.0);

    let by_hand = pocketed_volume + corner_bevels - along_two_corner_bevels - mitre
        + cut_off_by_the_next_walls;
    let mitred_beyond_the_facet = (2.0 - 2f64.sqrt()).powi(2) / 2.0 * 2f64.powi(3) / 3.0;

    let exact = chamfered(4.0);
    let slivered: Vec<Solid> = widths.iter().map(|width| chamfered(*width)).collect();
    let volumes: Vec<f64> = slivered.iter().map(volume).collect();

    let first_step = volumes[0] - volume(&exact) - mitred_beyond_the_facet;
    let second_step = volumes[1] - volumes[0];
    let wall = 5.0 + (4.0 + step) / 2.0;

    check("4 mm pocket", &exact, by_hand);

    for (width, solid) in widths.iter().zip(&slivered) {
        assert_eq!(solid.validate(), Ok(()), "{width} mm pocket");

        assert_watertight(
            &format!("{width} mm pocket"),
            &solid.tessellate(&solid.default_tolerance()).unwrap(),
        );
    }

    assert!(
        (volume(&exact) - by_hand).abs() <= 1e-6,
        "the 4 mm pocket keeps {} instead of {by_hand}",
        volume(&exact)
    );
    assert!(
        second_step < 0.0 && (first_step - second_step).abs() <= step,
        "widening the pocket from 4 mm by {step} mm changes its volume by {first_step} beside its \
         mitred corner, and by {second_step} the next {step} mm"
    );
    assert!(has_edge_through(&exact, (7.0, 4.0, 10.0)));
    assert!(has_edge_through(&exact, (3.0, 4.0, 10.0)));
    assert!(has_edge_through(&slivered[0], (wall, 4.0, 10.0)));
    assert!(!has_edge_through(
        &exact,
        (7.0 + FRAC_1_SQRT_2, 5.0 - FRAC_1_SQRT_2, 10.0)
    ));
}

fn has_edge_through(solid: &Solid, point: (f64, f64, f64)) -> bool {
    let point = Point3::new(point.0, point.1, point.2);
    solid.edges().any(|(_, edge)| {
        let parameter = edge.curve().closest_parameter(point, edge.interval());
        edge.curve().point(parameter).distance(point) < 1e-6
    })
}

#[test]
fn a_two_distance_chamfer_measures_the_first_on_the_face_its_edges_share() {
    let solid = block_at((0.0, 0.0, 0.0), (10.0, 10.0, 10.0), 1);
    let rim = edges_where(&solid, |middle| (middle.z - 10.0).abs() < 1e-9);
    let edge = edge_through(&solid, (5.0, 0.0, 10.0));
    let shape = |flipped| BlendShape::TwoDistanceChamfer {
        first: 3.0,
        second: 1.0,
        flipped,
    };

    let top_first = run(&solid, &rim, shape(false));
    let side_first = run(&solid, &rim, shape(true));
    let one = run(&solid, &[edge], shape(false));
    let other = run(&solid, &[edge], shape(true));

    assert_eq!(rim.len(), 4);
    assert_eq!(top_first.validate(), Ok(()));
    assert!(has_edge_through(&top_first, (5.0, 3.0, 10.0)));
    assert!(has_edge_through(&top_first, (7.0, 5.0, 10.0)));
    assert!(has_edge_through(&top_first, (5.0, 0.0, 9.0)));
    assert!(has_edge_through(&side_first, (5.0, 1.0, 10.0)));
    assert!(has_edge_through(&side_first, (5.0, 0.0, 7.0)));

    check("one edge", &one, 1000.0 - 15.0);
    check("one edge flipped", &other, 1000.0 - 15.0);

    assert_ne!(
        has_edge_through(&one, (5.0, 3.0, 10.0)),
        has_edge_through(&other, (5.0, 3.0, 10.0))
    );
    assert_eq!(
        blend(
            &solid,
            &[edge],
            BlendShape::TwoDistanceChamfer {
                first: 2.0,
                second: 0.0,
                flipped: false
            },
            50
        ),
        Err(BlendError::InvalidSize)
    );
}

#[test]
fn the_measured_face_is_the_one_more_of_the_chosen_edges_share() {
    let solid = block_at((0.0, 0.0, 0.0), (10.0, 10.0, 10.0), 1);
    let rim = edges_where(&solid, |middle| (middle.z - 10.0).abs() < 1e-9);
    let edge = edge_through(&solid, (5.0, 0.0, 10.0));
    let at = Point3::new(5.0, 0.0, 10.0);

    let normal_of = |face: Option<FaceId>| face_normal(&solid, face.unwrap(), at).unwrap();

    let shared = normal_of(measured_face(&solid, &rim, edge, false));
    let other = normal_of(measured_face(&solid, &rim, edge, true));
    let alone = measured_face(&solid, &[edge], edge, false);
    let flipped_alone = measured_face(&solid, &[edge], edge, true);

    assert!((shared - Vector3::Z).length() < 1e-9);
    assert!((other + Vector3::Y).length() < 1e-9);
    assert!(alone.is_some());
    assert_ne!(alone, flipped_alone);
    assert_eq!(
        measured_face(&solid, &rim, EdgeId::from_index(10_000).unwrap(), false),
        None
    );
}

#[test]
fn a_distance_angle_chamfer_turns_its_cut_from_the_measured_face() {
    let solid = block_at((0.0, 0.0, 0.0), (10.0, 10.0, 10.0), 1);
    let rim = edges_where(&solid, |middle| (middle.z - 10.0).abs() < 1e-9);
    let edge = edge_through(&solid, (5.0, 0.0, 10.0));
    let angled = |angle: f64| BlendShape::AngledChamfer {
        distance: 2.0,
        angle: angle.to_radians(),
        flipped: false,
    };
    let across = 2.0 * 30f64.to_radians().tan_libm();
    let l_shape = swept(
        Plane::XY,
        &polygon(&[
            (0.0, 0.0),
            (10.0, 0.0),
            (10.0, 4.0),
            (4.0, 4.0),
            (4.0, 10.0),
            (0.0, 10.0),
        ]),
        5.0,
    );
    let inside = edge_through(&l_shape, (4.0, 4.0, 2.5));

    let thirty = run(&solid, &rim, angled(30.0));
    let filled = run(
        &l_shape,
        &[inside],
        BlendShape::AngledChamfer {
            distance: 1.0,
            angle: 30f64.to_radians(),
            flipped: false,
        },
    );

    check(
        "thirty",
        &run(&solid, &[edge], angled(30.0)),
        1000.0 - 10.0 * across,
    );
    check(
        "forty-five",
        &run(&solid, &[edge], angled(45.0)),
        1000.0 - 20.0,
    );

    assert!(has_edge_through(&thirty, (5.0, 2.0, 10.0)));
    assert!(has_edge_through(&thirty, (5.0, 0.0, 10.0 - across)));

    check(
        "inside",
        &filled,
        320.0 + 5.0 * 0.5 * 30f64.to_radians().tan_libm(),
    );

    assert_eq!(
        blend(&solid, &[edge], angled(90.0), 50),
        Err(BlendError::AngleMisses(edge))
    );
    assert_eq!(
        blend(&solid, &[edge], angled(0.0), 50),
        Err(BlendError::InvalidAngle)
    );
    assert_eq!(
        blend(&solid, &[edge], angled(180.0), 50),
        Err(BlendError::InvalidAngle)
    );
    assert_eq!(
        blend(
            &solid,
            &[edge],
            BlendShape::AngledChamfer {
                distance: 12.0,
                angle: 0.5,
                flipped: false
            },
            50
        ),
        Err(BlendError::TooLarge(edge))
    );
}

fn notched_puck() -> Solid {
    let puck = swept(
        Plane::XY,
        &[ProfileCurve::circle(1, Point2::new(0.0, 0.0), 40.0)],
        15.0,
    );
    let notch = block_at((-10.0, 30.0, 8.0), (20.0, 20.0, 10.0), 2);
    boolean(&puck, &notch, BooleanOperation::Difference).unwrap()
}

#[test]
fn a_notch_edge_running_out_through_a_round_wall_is_rounded_up_to_the_wall() {
    let puck = notched_puck();
    let before = volume(&puck);
    let edge = edge_through(&puck, (-10.0, 34.0, 8.0));

    let rounded = run(&puck, &[edge], fillet(1.5));
    let added = volume(&rounded) - before;
    let length = (40.0_f64.powi(2) - 100.0).sqrt() - 30.0;

    check("notch", &rounded, before + added);

    assert!(
        (added - spandrel(1.5) * length).abs() < 0.02 * spandrel(1.5) * length,
        "added {added}"
    );
}

#[test]
fn a_notch_through_a_rounded_rim_has_its_floor_edges_rounded_up_to_the_wall() {
    let puck = swept(
        Plane::XY,
        &[ProfileCurve::circle(1, Point2::new(0.0, 0.0), 40.0)],
        15.0,
    );
    let rim = edge_through(&puck, (-40.0, 0.0, 15.0));

    let rounded_rim = run(&puck, &[rim], fillet(3.0));
    let notch = block_at((-10.0, 30.0, 11.0), (20.0, 20.0, 10.0), 2);

    let notched = boolean(&rounded_rim, &notch, BooleanOperation::Difference).unwrap();
    let before = volume(&notched);
    let sides = [
        edge_through(&notched, (-10.0, 34.0, 11.0)),
        edge_through(&notched, (10.0, 34.0, 11.0)),
    ];

    let rounded = run(&notched, &sides, fillet(1.5));
    let added = volume(&rounded) - before;
    let length = (40.0_f64.powi(2) - 100.0).sqrt() - 30.0;

    check("notch through the rim", &rounded, before + added);

    assert!(
        (added - 2.0 * spandrel(1.5) * length).abs() < 0.02 * spandrel(1.5) * length,
        "added {added}"
    );
}

fn farthest_from_axis(solid: &Solid) -> f64 {
    solid
        .tessellate(&SamplingTolerance::new(1e-3, 0.05).unwrap())
        .unwrap()
        .positions()
        .iter()
        .map(|point| (point.x * point.x + point.y * point.y).sqrt())
        .fold(0.0, f64::max)
}

#[test]
fn a_notch_fillet_climbing_onto_a_rounded_rim_stays_inside_the_puck() {
    for (radius, floor) in [
        (3.0, 11.5),
        (3.0, 11.8),
        (2.8, 11.6),
        (3.0, 11.2),
        (2.5, 11.0),
        (1.5, 12.5),
        (2.0, 10.5),
    ] {
        let puck = swept(
            Plane::XY,
            &[ProfileCurve::circle(1, Point2::new(0.0, 0.0), 40.0)],
            15.0,
        );
        let rim = edge_through(&puck, (-40.0, 0.0, 15.0));

        let rounded_rim = run(&puck, &[rim], fillet(3.0));
        let notch = block_at((-10.0, 30.0, floor), (20.0, 20.0, 10.0), 2);

        let notched = boolean(&rounded_rim, &notch, BooleanOperation::Difference).unwrap();
        let before = volume(&notched);
        let sides = [
            edge_through(&notched, (-10.0, 34.0, floor)),
            edge_through(&notched, (10.0, 34.0, floor)),
        ];

        let rounded = blend(&notched, &sides, fillet(radius), 50)
            .unwrap_or_else(|error| panic!("radius {radius} floor {floor}: {error}"));
        let added = volume(&rounded) - before;
        let length = (40.0_f64.powi(2) - 100.0).sqrt() - 30.0;
        let expected = 2.0 * spandrel(radius) * length;

        check(
            &format!("radius {radius} floor {floor}"),
            &rounded,
            before + added,
        );

        assert!(
            farthest_from_axis(&rounded) <= 40.0 + 1e-3,
            "radius {radius} floor {floor}: reaches {}",
            farthest_from_axis(&rounded)
        );
        assert!(
            (added - expected).abs() < 0.05 * expected,
            "radius {radius} floor {floor}: added {added} instead of about {expected}"
        );
    }
}

#[test]
fn a_notch_chamfer_running_out_under_a_rounded_rim_stays_inside_the_puck() {
    for (size, floor) in [(1.5, 11.0), (2.5, 11.0), (1.5, 12.5), (2.0, 10.5)] {
        let puck = swept(
            Plane::XY,
            &[ProfileCurve::circle(1, Point2::new(0.0, 0.0), 40.0)],
            15.0,
        );
        let rim = edge_through(&puck, (-40.0, 0.0, 15.0));

        let rounded_rim = run(&puck, &[rim], fillet(3.0));
        let notch = block_at((-10.0, 30.0, floor), (20.0, 20.0, 10.0), 2);

        let notched = boolean(&rounded_rim, &notch, BooleanOperation::Difference).unwrap();
        let before = volume(&notched);
        let sides = [
            edge_through(&notched, (-10.0, 34.0, floor)),
            edge_through(&notched, (10.0, 34.0, floor)),
        ];

        let bevelled = blend(&notched, &sides, BlendShape::Chamfer { distance: size }, 50)
            .unwrap_or_else(|error| panic!("size {size} floor {floor}: {error}"));
        let added = volume(&bevelled) - before;
        let length = (40.0_f64.powi(2) - 100.0).sqrt() - 30.0;
        let expected = size * size * length;

        check(
            &format!("size {size} floor {floor}"),
            &bevelled,
            before + added,
        );

        assert!(
            farthest_from_axis(&bevelled) <= 40.0 + 1e-3,
            "size {size} floor {floor}: reaches {}",
            farthest_from_axis(&bevelled)
        );
        assert!(
            (added - expected).abs() < 0.05 * expected,
            "size {size} floor {floor}: added {added} instead of about {expected}"
        );
    }
}

fn rimmed_notch(floor: f64) -> Solid {
    let puck = swept(
        Plane::XY,
        &[ProfileCurve::circle(1, Point2::new(0.0, 0.0), 40.0)],
        15.0,
    );
    let rim = edge_through(&puck, (-40.0, 0.0, 15.0));

    let rounded_rim = run(&puck, &[rim], fillet(3.0));
    let notch = block_at((-10.0, 30.0, floor), (20.0, 20.0, 10.0), 2);
    boolean(&rounded_rim, &notch, BooleanOperation::Difference).unwrap()
}

#[test]
fn a_notch_s_back_edge_is_rounded_after_or_with_its_rounded_sides() {
    let notched = rimmed_notch(11.0);
    let sides = [
        edge_through(&notched, (-10.0, 34.0, 11.0)),
        edge_through(&notched, (10.0, 34.0, 11.0)),
    ];
    let back = edge_through(&notched, (0.0, 30.0, 11.0));

    let all_at_once = blend(&notched, &[sides[0], sides[1], back], fillet(1.5), 50)
        .unwrap_or_else(|error| panic!("all three at once: {error}"));
    let sides_first = run(&notched, &sides, fillet(1.5));
    let back_after = edge_through(&sides_first, (0.0, 30.0, 11.0));

    let then_back = blend(&sides_first, &[back_after], fillet(1.5), 60)
        .unwrap_or_else(|error| panic!("the back after the sides: {error}"));

    check("all three at once", &all_at_once, volume(&all_at_once));
    check("the back after the sides", &then_back, volume(&then_back));

    assert!(volume(&then_back) > volume(&sides_first) + spandrel(1.5) * 15.0);

    let added = volume(&then_back) - volume(&sides_first);

    assert!(
        added < spandrel(1.5) * (17.0 + 2.0 * 2.5) * 1.5,
        "added {added}"
    );
    assert!(volume(&all_at_once) > volume(&notched) + spandrel(1.5) * (15.0 + 2.0 * 8.0));
    assert!(farthest_from_axis(&then_back) <= 40.0 + 1e-3);
}

fn box_with_rounded_corners() -> Solid {
    let body = cuboid(Vector3::new(40.0, 30.0, 20.0));
    let corners: Vec<EdgeId> = [(0.0, 0.0), (40.0, 0.0), (40.0, 30.0), (0.0, 30.0)]
        .into_iter()
        .map(|(x, y)| edge_through(&body, (x, y, 10.0)))
        .collect();
    run(&body, &corners, fillet(5.0))
}

#[test]
fn a_tray_whose_rim_fillet_passes_half_its_corner_radius_still_shells() {
    let rounded = box_with_rounded_corners();

    let rim = edges_where(&rounded, |middle| middle.z.abs() < 1e-9);
    let tray = run(&rounded, &rim, fillet(3.0));
    let top = face_through(&tray, (20.0, 15.0, 20.0));
    let across = (2.0 + 3.0 * FRAC_1_SQRT_2) * FRAC_1_SQRT_2;

    let corner = face_through(
        &tray,
        (5.0 - across, 5.0 - across, 3.0 - 3.0 * FRAC_1_SQRT_2),
    );
    let shelled = crate::shell::shell(&tray, &[top], 1.0, 60)
        .unwrap_or_else(|error| panic!("the tray: {error}"));

    assert!(matches!(
        tray.face(corner).map(|face| face.surface()),
        Some(Surface::Torus(_))
    ));

    check(
        "the tray",
        &tray,
        rounded_tray_volume([40.0, 30.0, 20.0], 5.0, 3.0),
    );
    check(
        "the shelled tray",
        &shelled,
        rounded_tray_volume([40.0, 30.0, 20.0], 5.0, 3.0)
            - rounded_tray_volume([38.0, 28.0, 19.0], 4.0, 2.0),
    );
}

fn rounded_tray_volume([length, width, height]: [f64; 3], corner: f64, rim: f64) -> f64 {
    let centroid_in = rim * (5.0 / 6.0 - PI / 4.0) / (1.0 - PI / 4.0);
    let rim_path = 2.0 * (length - 2.0 * corner)
        + 2.0 * (width - 2.0 * corner)
        + 2.0 * PI * (corner - centroid_in);
    (length * width - (4.0 - PI) * corner * corner) * height - spandrel(rim) * rim_path
}

fn removed_by_corner_chamfer(height: f64, rim: f64, corner: f64) -> f64 {
    let within_rim = rim.min(corner / 2.0);
    (height - rim) * corner * corner / 2.0
        + (corner.powi(3) - (corner - 2.0 * within_rim).powi(3)) / 12.0
}

fn assert_volume(name: &str, solid: &Solid, expected: f64) {
    assert_eq!(solid.validate(), Ok(()), "{name}");

    assert_watertight(name, &solid.tessellate(&solid.default_tolerance()).unwrap());

    let found = volume(solid);

    assert!(
        (found - expected).abs() <= 1e-6 * expected,
        "{name}: volume {found} instead of {expected}"
    );
}

#[test]
fn an_edge_ending_where_two_earlier_chamfers_meet_is_chamfered_up_to_them() {
    let body = cuboid(Vector3::new(10.0, 8.0, 6.0));
    let top_edges = [
        edge_through(&body, (5.0, 0.0, 6.0)),
        edge_through(&body, (10.0, 4.0, 6.0)),
    ];

    let chamfered = run(&body, &top_edges, BlendShape::Chamfer { distance: 1.0 });
    let corner = edge_through(&chamfered, (10.0, 0.0, 3.0));
    let before = volume(&chamfered);

    for distance in [0.5, 1.5, 3.0] {
        let result = run(&chamfered, &[corner], BlendShape::Chamfer { distance });
        let name = format!("corner chamfer {distance}");

        assert_volume(
            &name,
            &result,
            before - removed_by_corner_chamfer(6.0, 1.0, distance),
        );

        assert_eq!(blend_faces(&result).len(), 3, "{name}");
    }
}

#[test]
fn vertical_edges_are_blended_after_the_top_rim_is_chamfered() {
    let body = cuboid(Vector3::new(40.0, 30.0, 20.0));
    let rim = edges_where(&body, |middle| (middle.z - 20.0).abs() < 1e-9);

    let chamfered = run(&body, &rim, BlendShape::Chamfer { distance: 1.0 });
    let corners: Vec<EdgeId> = [(0.0, 0.0), (40.0, 0.0), (40.0, 30.0), (0.0, 30.0)]
        .into_iter()
        .map(|(x, y)| edge_through(&chamfered, (x, y, 10.0)))
        .collect();
    let before = volume(&chamfered);
    let below_rim = before - 4.0 * 19.0 * spandrel(3.0);

    let bevelled = run(&chamfered, &corners, BlendShape::Chamfer { distance: 1.5 });
    let rounded = run(&chamfered, &corners, fillet(3.0));
    let rounded_volume = volume(&rounded);

    assert_volume(
        "bevelled",
        &bevelled,
        before - 4.0 * removed_by_corner_chamfer(20.0, 1.0, 1.5),
    );

    assert_eq!(rounded.validate(), Ok(()));
    assert!(
        rounded_volume < below_rim && rounded_volume > below_rim - 4.0 * spandrel(3.0),
        "rounded: volume {rounded_volume} beside {below_rim}"
    );
}

#[test]
fn an_inside_corner_whose_floor_edges_were_chamfered_is_chamfered_down_to_them() {
    let pocketed = boolean(
        &block_at((0.0, 0.0, 0.0), (10.0, 10.0, 10.0), 1),
        &block_at((3.0, 3.0, 6.0), (4.0, 4.0, 4.0), 2),
        BooleanOperation::Difference,
    )
    .unwrap();
    let floor = edges_where(&pocketed, |middle| {
        (middle.z - 6.0).abs() < 1e-9 && (3.0..=7.0).contains(&middle.x)
    });

    let filled = run(&pocketed, &floor, BlendShape::Chamfer { distance: 0.5 });
    let walls: Vec<EdgeId> = [(3.0, 3.0), (7.0, 3.0), (7.0, 7.0), (3.0, 7.0)]
        .into_iter()
        .map(|(x, y)| edge_through(&filled, (x, y, 8.0)))
        .collect();
    let before = volume(&filled);

    let result = run(&filled, &walls, BlendShape::Chamfer { distance: 0.75 });

    assert_eq!(floor.len(), 4);

    assert_volume(
        "inside corners",
        &result,
        before + 4.0 * removed_by_corner_chamfer(4.0, 0.5, 0.75),
    );
}

fn convexities(solid: &Solid) -> Vec<Option<EdgeConvexity>> {
    solid
        .edges()
        .map(|(edge, _)| edge_convexity(solid, edge))
        .collect()
}

#[test]
fn every_edge_of_a_box_is_convex() {
    let solid = cuboid(Vector3::new(10.0, 10.0, 10.0));

    let found = convexities(&solid);

    assert_eq!(found.len(), 12);
    assert!(
        found
            .iter()
            .all(|found| *found == Some(EdgeConvexity::Convex))
    );
}

#[test]
fn a_hollow_box_has_twelve_convex_and_twelve_concave_edges() {
    let solid = hollow_cuboid(10.0, 4.0);

    let found = convexities(&solid);

    let convex = found
        .iter()
        .filter(|found| **found == Some(EdgeConvexity::Convex))
        .count();
    let concave = found
        .iter()
        .filter(|found| **found == Some(EdgeConvexity::Concave))
        .count();

    assert_eq!(convex, 12);
    assert_eq!(concave, 12);
}

#[test]
fn where_two_bores_touch_the_walls_meet_back_to_back_with_no_convexity() {
    let mut profile = rectangle(1, (-10.0, -30.0), (0.0, -20.0));

    profile.push(circle(5, (-5.0, -27.0), 2.0));
    profile.push(circle(6, (-5.0, -23.0), 2.0));

    let solid = swept(Plane::XY, &profile, 16.0);

    let touching: Vec<EdgeId> = solid
        .edges()
        .filter(|(_, edge)| {
            let middle = edge.curve().point(edge.interval().middle());
            middle.distance(Point3::new(-5.0, -25.0, 8.0)) < 1e-6
        })
        .map(|(edge, _)| edge)
        .collect();

    assert_eq!(touching.len(), 2);

    for edge in touching {
        assert!(meets_back_to_back(&solid, edge));
        assert_eq!(edge_convexity(&solid, edge), None);
    }

    let convex = convexities(&solid)
        .iter()
        .filter(|found| **found == Some(EdgeConvexity::Convex))
        .count();

    assert_eq!(convex, 4 + 8 + 4);
}

#[test]
fn a_cylinder_has_convex_rims_and_a_seam_with_no_convexity() {
    let solid = cylinder(3.0, 5.0);

    let found = convexities(&solid);

    let convex = found
        .iter()
        .filter(|found| **found == Some(EdgeConvexity::Convex))
        .count();

    assert_eq!(convex, 2);
    assert!(found.contains(&None));
}

#[test]
fn a_filleted_edge_meets_its_neighbours_smoothly() {
    let solid = cuboid(Vector3::new(10.0, 10.0, 10.0));
    let top = edges_where(&solid, |middle| {
        (middle.z - 10.0).abs() < 1e-9 && (middle.x - 5.0).abs() < 1e-9
    });

    let rounded = run(&solid, &top, BlendShape::Fillet { radius: 2.0 });

    let found = convexities(&rounded);

    let smooth = found
        .iter()
        .filter(|found| **found == Some(EdgeConvexity::Smooth))
        .count();

    assert!(smooth >= 2);
}

#[test]
fn every_straight_edge_of_a_boss_fillets_together() {
    let boss = bossed_block();
    let every_edge: Vec<EdgeId> = boss.edges().map(|(id, _)| id).collect();

    let rounded = run(&boss, &every_edge, fillet(0.5));

    assert_eq!(every_edge.len(), 24);
    assert_eq!(rounded.validate(), Ok(()));

    assert_watertight(
        "every edge",
        &rounded.tessellate(&rounded.default_tolerance()).unwrap(),
    );
}
