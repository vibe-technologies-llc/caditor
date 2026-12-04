use std::{
    collections::{BTreeMap, BTreeSet},
    f64::consts::PI,
};

use caditor_geometry::{Maths, Plane, Point3, Vector3};

use super::*;
use crate::{
    blend::{BlendShape, blend},
    build::{LinearExtent, extrude},
    profile::{Profile, ProfileCurve, Selection},
    test_support::line,
    topology::{EdgeId, FaceId, Solid},
};

const FEATURE: u64 = 7;
const FILLET: u64 = 9;
const HEIGHT: f64 = 4.0;

fn extruded(curves: &[ProfileCurve], plane: &Plane) -> Solid {
    let regions = Profile::new(curves)
        .unwrap()
        .select(&Selection::EvenDepth)
        .unwrap();
    extrude(
        plane,
        &regions,
        LinearExtent::one_side(HEIGHT).unwrap(),
        FEATURE,
    )
    .unwrap()
}

fn side_names(solid: &Solid) -> BTreeMap<u64, FaceName> {
    solid
        .faces()
        .filter_map(|(_, face)| match face.origin()? {
            FaceOrigin::Side { entity, .. } => Some((entity, face.name())),
            _ => None,
        })
        .collect()
}

fn sharing_names(solid: Solid, merged: &[(u64, u64)]) -> Solid {
    let sides = side_names(&solid);
    let renames: BTreeMap<FaceName, FaceName> = merged
        .iter()
        .map(|(entity, into)| (sides[entity], sides[into]))
        .collect();

    solid.with_face_names(|name| renames.get(&name).copied().unwrap_or(name))
}

fn plain_diamond(plane: &Plane, bottom: f64) -> Solid {
    let corners = [(0.0, 6.0), (10.0, 3.0), (bottom, 0.0), (-10.0, 3.0)];
    let curves: Vec<ProfileCurve> = (0..4)
        .map(|index| line(index as u64 + 1, corners[index], corners[(index + 1) % 4]))
        .collect();

    extruded(&curves, plane)
}

fn diamond(plane: &Plane, bottom: f64) -> Solid {
    sharing_names(plain_diamond(plane, bottom), &[(3, 1), (4, 2)])
}

fn split_bar(plane: &Plane) -> Solid {
    let curves = [
        line(1, (0.0, 0.0), (5.0, 0.0)),
        line(2, (5.0, 0.0), (10.0, 0.0)),
        line(3, (10.0, 0.0), (15.0, 0.0)),
        line(4, (15.0, 0.0), (20.0, 0.0)),
        line(5, (20.0, 0.0), (20.0, 6.0)),
        line(6, (20.0, 6.0), (0.0, 6.0)),
        line(7, (0.0, 6.0), (0.0, 0.0)),
    ];

    sharing_names(extruded(&curves, plane), &[(2, 1), (3, 1), (4, 1)])
}

fn solid_face_named_by(solid: &Solid, origin: FaceOrigin) -> FaceName {
    let names: BTreeSet<FaceName> = solid
        .faces()
        .filter(|(_, face)| face.origin() == Some(origin))
        .map(|(_, face)| face.name())
        .collect();

    assert_eq!(names.len(), 1);
    names.into_iter().next().unwrap()
}

fn in_sketch(plane: &Plane, point: Point3) -> Point3 {
    let local = plane.to_local(point);

    Point3::new(local.x, local.y, plane.signed_distance(point))
}

fn middle(solid: &Solid, edge: EdgeId) -> Point3 {
    let edge = solid.edge(edge).unwrap();

    edge.curve().point(edge.interval().middle())
}

fn edge_at(solid: &Solid, plane: &Plane, sketched: Point3) -> EdgeId {
    let found: Vec<EdgeId> = solid
        .edges()
        .map(|(id, _)| id)
        .filter(|id| in_sketch(plane, middle(solid, *id)).distance(sketched) < 1e-6)
        .collect();

    assert_eq!(found.len(), 1, "{sketched:?}");
    found[0]
}

fn sketched_middle_of_fillet(solid: &Solid, plane: &Plane) -> Point3 {
    let faces: Vec<FaceId> = solid
        .faces()
        .filter(|(_, face)| face.origin() == Some(FaceOrigin::Fillet { feature: FILLET }))
        .map(|(id, _)| id)
        .collect();

    assert_eq!(faces.len(), 1);

    let face = solid.face(faces[0]).unwrap();
    let middles: Vec<Point3> = face
        .loops()
        .iter()
        .flat_map(|id| solid.face_loop(*id).unwrap().coedges())
        .map(|coedge| middle(solid, solid.coedge(*coedge).unwrap().edge()))
        .collect();
    let sum = middles
        .iter()
        .fold(Point3::ZERO, |sum, point| sum + in_sketch(plane, *point));

    sum / middles.len() as f64
}

fn filleted(solid: &Solid, edge: EdgeId) -> Solid {
    blend(solid, &[edge], BlendShape::Fillet { radius: 0.5 }, FILLET).unwrap()
}

fn turned_planes() -> Vec<Plane> {
    let about_z = |angle: f64| {
        Plane::from_frame(
            Point3::new(3.0, -2.0, 1.0),
            Vector3::Z,
            Vector3::new(angle.cos_libm(), angle.sin_libm(), 0.0),
        )
        .unwrap()
    };

    vec![
        about_z(PI),
        about_z(0.5 * PI),
        about_z(0.3),
        Plane::from_frame(Point3::new(0.0, 5.0, 0.0), Vector3::NEG_Y, Vector3::X).unwrap(),
        Plane::from_frame(
            Point3::new(-4.0, 2.0, 7.0),
            Vector3::new(1.0, 1.0, 1.0).normalize(),
            Vector3::new(1.0, -1.0, 0.0).normalize(),
        )
        .unwrap(),
    ]
}

#[test]
fn edges_alike_but_for_their_number_are_captured_with_a_rank() {
    let solid = diamond(&Plane::XY, 0.0);
    let naming = EdgeNaming::new(&solid);

    let bottom = edge_at(&solid, &Plane::XY, Point3::new(0.0, 0.0, 2.0));
    let top = edge_at(&solid, &Plane::XY, Point3::new(0.0, 6.0, 2.0));

    let [bottom_reference, top_reference] =
        [bottom, top].map(|edge| EdgeReference::capture_in(&naming, edge).unwrap());

    assert_eq!(bottom_reference.faces(), top_reference.faces());
    assert_eq!(bottom_reference.ends(), top_reference.ends());
    assert_ne!(bottom_reference.rank(), None);
    assert_ne!(top_reference.rank(), None);
    assert_ne!(bottom_reference.rank(), top_reference.rank());

    let vertex_names = vertex_names(&solid);
    let quick =
        EdgeReference::capture_with_vertices(&solid, bottom, |vertex| vertex_names[&vertex])
            .unwrap();

    assert_eq!(quick, bottom_reference);

    let plain = plain_diamond(&Plane::XY, 0.0);

    assert!(
        plain
            .edges()
            .all(|(id, _)| EdgeReference::capture(&plain, id).unwrap().rank().is_none())
    );
}

#[test]
fn turning_the_sketch_plane_keeps_a_fillet_on_the_ranked_edge() {
    let sketched = Point3::new(0.0, 0.0, 0.5 * HEIGHT);
    let flat = diamond(&Plane::XY, 0.0);

    let reference = EdgeReference::capture(&flat, edge_at(&flat, &Plane::XY, sketched)).unwrap();
    let unranked = reference.with_rank(None);
    let before = sketched_middle_of_fillet(
        &filleted(&flat, reference.resolve(&flat).unwrap()),
        &Plane::XY,
    );
    let mut names_moved = 0;

    for plane in turned_planes() {
        let turned = diamond(&plane, 0.0);
        let found = reference.resolve(&turned).unwrap();

        let after = sketched_middle_of_fillet(&filleted(&turned, found), &plane);

        assert_eq!(found, edge_at(&turned, &plane, sketched), "{plane:?}");
        assert!(
            after.distance(before) < 1e-6,
            "{plane:?}: {after:?} {before:?}"
        );

        if unranked.resolve(&turned).unwrap() != found {
            names_moved += 1;
        }
    }

    assert!(names_moved > 0);
}

#[test]
fn a_middle_an_ulp_either_side_of_a_grid_boundary_keeps_a_fillet_on_the_ranked_edge() {
    let at = |solid: &Solid, x: f64| edge_at(solid, &Plane::XY, Point3::new(x, 0.0, 2.0));
    let cell = |sketched: f64| {
        let solid = diamond(&Plane::XY, sketched);
        let x = middle(&solid, at(&solid, sketched)).x;

        (occurrence_order(Point3::new(x, 0.0, 0.0))[0], x)
    };
    let (mut below, mut above) = (0.0, OCCURRENCE_GRID);

    assert_eq!(cell(below).0, 0);
    assert_eq!(cell(above).0, 1);

    while below.next_up() < above {
        let between = 0.5 * (below + above);

        if cell(between).0 == 0 {
            below = between;
        } else {
            above = between;
        }
    }

    let ulp_of_the_outline = 10.0_f64.next_up() - 10.0;

    for sketched in [below, above] {
        let off_the_boundary = cell(sketched).1 - 0.5 * OCCURRENCE_GRID;

        assert!(
            off_the_boundary.abs() <= ulp_of_the_outline,
            "{off_the_boundary}"
        );
    }

    let low = diamond(&Plane::XY, below);
    let high = diamond(&Plane::XY, above);

    let reference = EdgeReference::capture(&low, at(&low, below)).unwrap();

    assert_ne!(reference.rank(), None);
    assert_ne!(
        reference.with_rank(None).resolve(&high).unwrap(),
        at(&high, above)
    );

    let found = reference.resolve(&high).unwrap();
    let fillet = sketched_middle_of_fillet(&filleted(&high, found), &Plane::XY);

    assert_eq!(found, at(&high, above));
    assert!(fillet.y < 1.0 && fillet.x.abs() < 1.0, "{fillet:?}");
}

#[test]
fn pieces_of_a_split_edge_are_ranked_along_their_chain() {
    let sketched = Point3::new(7.5, 0.0, HEIGHT);
    let flat = split_bar(&Plane::XY);

    let piece = edge_at(&flat, &Plane::XY, sketched);
    let other = edge_at(&flat, &Plane::XY, Point3::new(12.5, 0.0, HEIGHT));
    let naming = EdgeNaming::new(&flat);

    let reference = EdgeReference::capture_in(&naming, piece).unwrap();
    let other_reference = EdgeReference::capture_in(&naming, other).unwrap();

    assert_eq!(reference.ends(), other_reference.ends());
    assert_eq!(
        [reference.rank(), other_reference.rank()]
            .into_iter()
            .flatten()
            .collect::<BTreeSet<_>>()
            .len(),
        2
    );

    let sides = side_names(&flat);
    let top = solid_face_named_by(&flat, FaceOrigin::EndCap { feature: FEATURE });

    let chain_end = |closing: u64| VertexName::of_faces([sides[&1], sides[&closing], top]);
    let walked_from_the_start = chain_end(7) < chain_end(5);

    assert_eq!(
        reference.rank() < other_reference.rank(),
        walked_from_the_start
    );

    let mut names_moved = 0;

    for plane in turned_planes() {
        let turned = split_bar(&plane);
        let found = reference.resolve(&turned).unwrap();

        assert_eq!(found, edge_at(&turned, &plane, sketched), "{plane:?}");

        if reference.with_rank(None).resolve(&turned).unwrap() != found {
            names_moved += 1;
        }
    }

    assert!(names_moved > 0);
}

#[test]
fn a_reference_without_a_rank_resolves_by_its_name_as_before() {
    let solid = diamond(&Plane::XY, 0.0);
    let naming = EdgeNaming::new(&solid);

    for (id, _) in solid.edges() {
        let reference = EdgeReference::capture_in(&naming, id).unwrap();
        let unranked = reference.with_rank(None);

        assert_eq!(unranked.rank(), None);
        assert_eq!(unranked.resolve_in(&naming), Ok(id));
        assert_eq!(
            solid
                .edges()
                .filter(|(_, edge)| edge.name() == reference.name())
                .count(),
            1
        );
    }
}
