use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI};

use caditor_geometry::{Maths, Plane, Point2, Point3, RigidTransform, Rotation3, Vector2, Vector3};

use super::{
    collapse::{coedge_faces, loop_edges},
    *,
};
use crate::{
    blend::{BlendShape, blend},
    build::{AngularExtent, Axis2, LinearExtent, extrude, revolve},
    fixtures::{Fixture, cone, cuboid, cylinder, frustum, hollow_cuboid},
    profile::{Profile, ProfileCurve, Selection},
    test_support::{arc, assert_cancelled_anywhere, assert_watertight, line},
    tolerance::SamplingTolerance,
    topology::Face,
};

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

pub(super) fn swept(curves: &[ProfileCurve], height: f64) -> Solid {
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

pub(super) fn face_facing(solid: &Solid, normal: Vector3, through: Point3) -> FaceId {
    solid
        .faces()
        .find(|(_, face)| match face.surface() {
            Surface::Plane(plane) => {
                let outward = plane.frame().normal() * face.sense().sign();
                outward.dot(normal) > 0.999 && plane.frame().signed_distance(through).abs() < 1e-9
            }

            _ => false,
        })
        .map(|(id, _)| id)
        .expect("the face exists")
}

fn run(solid: &Solid, open: &[FaceId], thickness: f64) -> Solid {
    match shell(solid, open, thickness, 70) {
        Ok(result) => result,
        Err(error) => panic!("shell failed: {error}"),
    }
}

#[test]
fn an_open_box_keeps_walls_of_the_thickness_and_names_its_inner_faces() {
    let solid = cuboid(Vector3::splat(10.0));
    let top = face_facing(&solid, Vector3::Z, Point3::new(5.0, 5.0, 10.0));

    let result = run(&solid, &[top], 1.0);

    check("open box", &result, 1000.0 - 8.0 * 8.0 * 9.0);

    assert_eq!(result.faces().count(), 11);
    assert_eq!(result.shells().count(), 1);

    let bottom = face_facing(&solid, Vector3::NEG_Z, Point3::ZERO);
    let bottom_name = solid.face(bottom).unwrap().name();
    let inner = result
        .faces()
        .find(|(_, face)| face.name() == FaceName::shell(70, bottom_name))
        .expect("the floor of the cavity is named after the bottom");

    assert_eq!(inner.1.origin(), Some(FaceOrigin::Shell { feature: 70 }));

    let closed = run(&solid, &[], 1.0);

    check("hollow box", &closed, 1000.0 - 512.0);

    assert_eq!(closed.shells().count(), 2);
}

#[test]
fn curved_walls_are_offset_around_their_axis() {
    let cup = cylinder(5.0, 10.0);
    let top = face_facing(&cup, Vector3::Z, Point3::new(0.0, 0.0, 10.0));

    check("cup", &run(&cup, &[top], 1.0), 250.0 * PI - 16.0 * PI * 9.0);

    let plate = cuboid(Vector3::new(10.0, 10.0, 4.0));
    let transform = RigidTransform::translation(Vector3::new(5.0, 5.0, -1.0)).unwrap();
    let drill = cylinder(2.0, 6.0).transformed(&transform).unwrap();

    let holed = boolean(&plate, &drill, BooleanOperation::Difference).unwrap();
    let top = face_facing(&holed, Vector3::Z, Point3::new(1.0, 1.0, 4.0));
    let outer = (100.0 - 4.0 * PI) * 4.0;
    let cavity = (81.0 - 6.25 * PI) * 3.5;

    check("holed plate", &run(&holed, &[top], 0.5), outer - cavity);
}

#[test]
fn prisms_with_inside_corners_and_smooth_sides_are_shelled() {
    let l_shape = swept(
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
    let top = face_facing(&l_shape, Vector3::Z, Point3::new(1.0, 1.0, 5.0));
    let cavity_area = 8.0 * 2.0 + 2.0 * 6.0;

    check(
        "l shape",
        &run(&l_shape, &[top], 1.0),
        64.0 * 5.0 - cavity_area * 4.0,
    );

    let slot = swept(
        &[
            line(1, (0.0, 0.0), (10.0, 0.0)),
            arc(2, (10.0, 2.0), (10.0, 0.0), (10.0, 4.0)),
            line(3, (10.0, 4.0), (0.0, 4.0)),
            arc(4, (0.0, 2.0), (0.0, 4.0), (0.0, 0.0)),
        ],
        3.0,
    );
    let top = face_facing(&slot, Vector3::Z, Point3::new(5.0, 2.0, 3.0));
    let outer = 40.0 + 4.0 * PI;
    let cavity = 10.0 * 2.0 + PI;

    check("slot", &run(&slot, &[top], 1.0), 3.0 * outer - 2.0 * cavity);
}

#[test]
fn rounded_and_turned_bodies_are_shelled() {
    let solid = cuboid(Vector3::splat(10.0));
    let every: Vec<EdgeId> = solid.edges().map(|(id, _)| id).collect();

    let rounded = blend(&solid, &every, BlendShape::Fillet { radius: 2.0 }, 5).unwrap();
    let top = face_facing(&rounded, Vector3::Z, Point3::new(5.0, 5.0, 10.0));

    let result = run(&rounded, &[top], 0.5);
    let steiner = |side: f64, radius: f64| {
        let flat = side - 2.0 * radius;
        flat.powi(3)
            + 6.0 * radius * flat * flat
            + 3.0 * PI * radius * radius * flat
            + 4.0 / 3.0 * PI * radius.powi(3)
    };
    let lip = 6.0 * 6.0 * 0.5;

    check(
        "rounded box",
        &result,
        steiner(10.0, 2.0) - steiner(9.0, 1.5) - lip,
    );

    let regions = Profile::new(&polygon(&[
        (0.0, 0.0),
        (5.0, 0.0),
        (5.0, 4.0),
        (3.0, 4.0),
        (3.0, 10.0),
        (0.0, 10.0),
    ]))
    .unwrap()
    .select(&Selection::EvenDepth)
    .unwrap();
    let shaft = revolve(
        &Plane::XZ,
        &regions,
        Axis2::new(Point2::ZERO, Vector2::Y).unwrap(),
        AngularExtent::full(),
        1,
    )
    .unwrap();
    let end = face_facing(&shaft, Vector3::Z, Point3::new(0.0, 0.0, 10.0));
    let outer = PI * (25.0 * 4.0 + 9.0 * 6.0);
    let cavity = PI * (16.0 * 2.0 + 4.0 * 7.0);

    check("shaft", &run(&shaft, &[end], 1.0), outer - cavity);
}

#[test]
fn opened_faces_move_outward_so_the_body_only_needs_room_across_its_walls() {
    let plate = cuboid(Vector3::new(10.0, 10.0, 2.0));
    let top = face_facing(&plate, Vector3::Z, Point3::new(5.0, 5.0, 2.0));

    let tray = run(&plate, &[top], 1.5);

    check("thin tray", &tray, 200.0 - 7.0 * 7.0 * 0.5);

    assert_eq!(tray.faces().count(), 11);
    assert_eq!(shell(&plate, &[top], 2.5, 1), Err(ShellError::TooThick));

    let solid = cuboid(Vector3::splat(10.0));
    let top = face_facing(&solid, Vector3::Z, Point3::new(5.0, 5.0, 10.0));
    let bottom = face_facing(&solid, Vector3::NEG_Z, Point3::ZERO);
    let front = face_facing(&solid, Vector3::NEG_Y, Point3::ZERO);

    check(
        "tube",
        &run(&solid, &[top, bottom], 1.0),
        1000.0 - 8.0 * 8.0 * 10.0,
    );
    check(
        "open corner",
        &run(&solid, &[top, front], 1.0),
        1000.0 - 8.0 * 9.0 * 9.0,
    );
}

fn convex_volume(planes: &[(Vector3, f64)]) -> f64 {
    let (centre, areas) = convex_facets(planes);
    planes
        .iter()
        .zip(areas)
        .map(|((normal, offset), area)| area * (offset - normal.dot(centre)) / 3.0)
        .sum()
}

fn convex_facets(planes: &[(Vector3, f64)]) -> (Point3, Vec<f64>) {
    let mut corners: Vec<Point3> = Vec::new();

    for (i, a) in planes.iter().enumerate() {
        for (j, b) in planes.iter().enumerate().skip(i + 1) {
            for c in planes.iter().skip(j + 1) {
                let determinant = a.0.dot(b.0.cross(c.0));

                if determinant.abs() < 1e-12 {
                    continue;
                }

                let point = (b.0.cross(c.0) * a.1 + c.0.cross(a.0) * b.1 + a.0.cross(b.0) * c.1)
                    / determinant;
                let inside = planes
                    .iter()
                    .all(|(normal, offset)| normal.dot(point) <= offset + 1e-9);

                if inside && corners.iter().all(|other| other.distance(point) > 1e-9) {
                    corners.push(point);
                }
            }
        }
    }

    let centre =
        corners.iter().fold(Point3::ZERO, |sum, point| sum + *point) / corners.len() as f64;
    let areas = planes
        .iter()
        .map(|(normal, offset)| {
            let mut on: Vec<Point3> = corners
                .iter()
                .copied()
                .filter(|point| (normal.dot(*point) - offset).abs() < 1e-9)
                .collect();

            if on.len() < 3 {
                return 0.0;
            }

            let middle = on.iter().fold(Point3::ZERO, |sum, point| sum + *point) / on.len() as f64;
            let u = (on[0] - middle).normalize();
            let v = normal.cross(u);

            on.sort_by(|a, b| {
                let angle = |p: &Point3| (*p - middle).dot(v).atan2_libm((*p - middle).dot(u));
                angle(a).total_cmp(&angle(b))
            });

            let area: Vector3 = (0..on.len())
                .map(|index| (on[index] - middle).cross(on[(index + 1) % on.len()] - middle) / 2.0)
                .sum();
            area.length()
        })
        .collect();
    (centre, areas)
}

fn bevelled_planes(size: Vector3, chamfer: f64) -> Vec<(Vector3, f64)> {
    let sides = [
        (Vector3::X, size.x),
        (Vector3::NEG_X, 0.0),
        (Vector3::Y, size.y),
        (Vector3::NEG_Y, 0.0),
        (Vector3::Z, size.z),
        (Vector3::NEG_Z, 0.0),
    ];
    let mut planes = sides.to_vec();

    for (index, (first, first_offset)) in sides.iter().enumerate() {
        for (second, second_offset) in sides.iter().skip(index + 1) {
            if first.dot(*second) == 0.0 {
                planes.push((
                    (*first + *second) / 2.0_f64.sqrt(),
                    (first_offset + second_offset - chamfer) / 2.0_f64.sqrt(),
                ));
            }
        }
    }

    for (x, x_offset) in sides.iter().filter(|(normal, _)| normal.x != 0.0) {
        for (y, y_offset) in sides.iter().filter(|(normal, _)| normal.y != 0.0) {
            for (z, z_offset) in sides.iter().filter(|(normal, _)| normal.z != 0.0) {
                planes.push((
                    (*x + *y + *z) / 3.0_f64.sqrt(),
                    (x_offset + y_offset + z_offset - 2.0 * chamfer) / 3.0_f64.sqrt(),
                ));
            }
        }
    }
    planes
}

#[test]
fn an_opened_face_between_converging_walls_shrinks_away_and_still_opens() {
    for size in [Vector3::splat(10.0), Vector3::new(10.0, 14.0, 10.0)] {
        let solid = cuboid(size);
        let every: Vec<EdgeId> = solid.edges().map(|(id, _)| id).collect();

        let bevelled = blend(&solid, &every, BlendShape::Chamfer { distance: 1.0 }, 5).unwrap();
        let top = face_facing(&bevelled, Vector3::Z, Point3::new(5.0, 5.0, size.z));
        let outer = bevelled_planes(size, 1.0);
        let thickness = 2.0;

        let cavity = cavity_planes(&outer, thickness, true);

        check(
            &format!("bevelled {size}"),
            &run(&bevelled, &[top], thickness),
            convex_volume(&outer) - convex_volume(&cavity),
        );
    }
}

#[test]
fn a_corner_of_four_faces_whose_walls_do_not_meet_becomes_an_edge() {
    let mut fixture = crate::fixtures::Fixture::new();

    let base = [(0.0, 0.0), (0.0, 10.0), (10.0, 10.0), (10.0, 0.0)]
        .map(|(x, y)| fixture.vertex(Point3::new(x, y, 0.0)));
    let apex = fixture.vertex(Point3::new(2.0, 3.0, 6.0));

    fixture.polygon(&base, &[]);

    for index in 0..4 {
        fixture.polygon(&[base[(index + 1) % 4], base[index], apex], &[]);
    }

    let pyramid = fixture.build();
    let floor = face_facing(&pyramid, Vector3::NEG_Z, Point3::ZERO);

    let sides: Vec<(Vector3, f64)> = pyramid
        .faces()
        .filter(|(id, _)| *id != floor)
        .map(|(_, face)| {
            let Surface::Plane(plane) = face.surface() else {
                panic!("the pyramid is flat")
            };
            let normal = plane.frame().normal() * face.sense().sign();
            (normal, normal.dot(plane.frame().origin()))
        })
        .collect();
    let thickness = 0.5;

    let mut cavity: Vec<(Vector3, f64)> = sides
        .iter()
        .map(|(normal, offset)| (*normal, offset - thickness))
        .collect();

    cavity.push((Vector3::NEG_Z, 0.0));

    let mut outer = sides.clone();

    outer.push((Vector3::NEG_Z, 0.0));

    let result = run(&pyramid, &[floor], thickness);

    check(
        "pyramid",
        &result,
        convex_volume(&outer) - convex_volume(&cavity),
    );

    let apex_point = Point3::new(2.0, 3.0, 6.0);
    let ridge = result
        .edges()
        .filter(|(_, edge)| {
            let middle = edge.curve().point(edge.interval().middle());
            middle.distance(apex_point) < 1.0 && middle.distance(apex_point) > 0.1
        })
        .count();

    assert_eq!(ridge, 1, "the cavity's apex is a short ridge");
}

#[test]
fn fillets_tighter_than_the_thickness_disappear_from_the_cavity() {
    let solid = cuboid(Vector3::splat(10.0));
    let every: Vec<EdgeId> = solid.edges().map(|(id, _)| id).collect();

    let rounded = blend(&solid, &every, BlendShape::Fillet { radius: 1.0 }, 5).unwrap();
    let top = face_facing(&rounded, Vector3::Z, Point3::new(5.0, 5.0, 10.0));
    let flat: f64 = 8.0;
    let rounded_volume = flat.powi(3) + 6.0 * flat * flat + 3.0 * PI * flat + 4.0 / 3.0 * PI;

    let result = run(&rounded, &[top], 2.0);

    check("rounded box", &result, rounded_volume - 6.0 * 6.0 * 8.0);

    let cavity_faces = result
        .faces()
        .filter(|(_, face)| face.origin() == Some(FaceOrigin::Shell { feature: 70 }))
        .count();

    assert_eq!(cavity_faces, 5, "the cavity is a plain box open at the top");

    let drum = cylinder(5.0, 10.0);
    let rim = drum
        .edges()
        .find(|(_, edge)| edge.curve().point(0.0).z > 5.0)
        .map(|(id, _)| id)
        .unwrap();

    let rounded_drum = blend(&drum, &[rim], BlendShape::Fillet { radius: 1.0 }, 5).unwrap();
    let bottom = face_facing(&rounded_drum, Vector3::NEG_Z, Point3::ZERO);
    let ring = 2.0 * PI * (25.0 / 6.0 - PI);

    check(
        "rounded drum",
        &run(&rounded_drum, &[bottom], 2.0),
        250.0 * PI - ring - 9.0 * PI * 8.0,
    );
}

pub(super) fn lowered(from: (f64, f64), to: (f64, f64), by: f64) -> [Point2; 2] {
    let (a, b) = (Point2::new(from.0, from.1), Point2::new(to.0, to.1));

    let along = (b - a).normalize();
    let up = Vector2::new(-along.y, along.x) * along.x.signum();
    [a - up * by, b - up * by]
}

pub(super) fn height_at([a, b]: [Point2; 2], x: f64) -> f64 {
    a.y + (b.y - a.y) * (x - a.x) / (b.x - a.x)
}

pub(super) fn meeting([a, b]: [Point2; 2], [c, d]: [Point2; 2]) -> Point2 {
    let (r, s) = (b - a, d - c);
    a + r * ((c - a).perp_dot(s) / r.perp_dot(s))
}

fn gable(roof: [(f64, f64); 3], entity: u64) -> Solid {
    let [left, ridge, right] = roof;

    let regions = Profile::new(&polygon(&[(-1.0, -1.0), (11.0, -1.0), right, ridge, left]))
        .unwrap()
        .select(&Selection::EvenDepth)
        .unwrap();
    extrude(
        &Plane::YZ,
        &regions,
        LinearExtent::one_side(12.0).unwrap(),
        entity,
    )
    .unwrap()
    .transformed(&RigidTransform::translation(Vector3::new(-1.0, 0.0, 0.0)).unwrap())
    .unwrap()
}

fn l_shape(inset: f64, height: f64) -> Solid {
    let (near, far, corner) = (inset, 10.0 - inset, 4.0 - inset);
    swept(
        &polygon(&[
            (near, near),
            (far, near),
            (far, corner),
            (corner, corner),
            (corner, far),
            (near, far),
        ]),
        height,
    )
}

#[test]
fn a_saddle_corner_whose_walls_do_not_meet_becomes_an_edge() {
    let roof = [(-1.0, 5.0), (4.0, 8.0), (11.0, 5.0)];
    let roofed = boolean(
        &l_shape(0.0, 10.0),
        &gable(roof, 2),
        BooleanOperation::Intersection,
    )
    .unwrap();
    let saddle = roofed
        .vertices()
        .find(|(_, vertex)| vertex.point().distance(Point3::new(4.0, 4.0, 8.0)) < 1e-9)
        .map(|(id, _)| id);

    assert!(saddle.is_some(), "the ridge meets the inside corner");

    let floor = face_facing(&roofed, Vector3::NEG_Z, Point3::ZERO);

    let thickness = 0.5;
    let result = run(&roofed, &[floor], thickness);

    let [left, ridge, right] = roof;

    let (up_left, up_right) = (
        lowered(left, ridge, thickness),
        lowered(ridge, right, thickness),
    );

    let top = meeting(up_left, up_right);
    let lowered_roof = [
        (-1.0, height_at(up_left, -1.0)),
        (top.x, top.y),
        (11.0, height_at(up_right, 11.0)),
    ];
    let cavity = boolean(
        &l_shape(thickness, 20.0),
        &gable(lowered_roof, 3),
        BooleanOperation::Intersection,
    )
    .unwrap();

    check("saddle", &result, volume(&roofed) - volume(&cavity));
}

pub(super) fn walls_lie_at_the_thickness(
    original: &Solid,
    result: &Solid,
    open: &[FaceId],
    thickness: f64,
) {
    let opened: Vec<FaceName> = open
        .iter()
        .map(|face| FaceName::shell(70, original.face(*face).unwrap().name()))
        .collect();

    for (_, wall) in result.faces() {
        if wall.origin() != Some(FaceOrigin::Shell { feature: 70 }) || opened.contains(&wall.name())
        {
            continue;
        }

        let Surface::Plane(made) = wall.surface() else {
            panic!("the walls are flat")
        };
        let gap = original
            .faces()
            .filter(|(_, source)| FaceName::shell(70, source.name()) == wall.name())
            .filter_map(|(_, source)| {
                let Surface::Plane(plane) = source.surface() else {
                    return None;
                };
                let outward = plane.frame().normal() * source.sense().sign();
                (made.frame().normal().cross(outward).length() < 1e-9)
                    .then(|| (made.frame().origin() - plane.frame().origin()).dot(outward))
            })
            .min_by(|a, b| (a + thickness).abs().total_cmp(&(b + thickness).abs()))
            .expect("every wall comes from a face of the body parallel to it");

        assert!(
            (gap + thickness).abs() < 1e-9,
            "a wall lies {gap} from its face"
        );
    }
}

pub(super) fn runs_through(solid: &Solid, points: [Point3; 2]) -> bool {
    solid.edges().any(|(_, edge)| {
        points.iter().all(|point| {
            let curve = edge.curve();
            let foot = curve.point(curve.closest_parameter(*point, edge.interval()));
            foot.distance(*point) < 1e-6
        })
    })
}

#[test]
fn a_cavity_whose_ridge_runs_over_its_inside_corner_carries_the_ridge_past_it() {
    let roof = [(-1.0, 5.0), (4.0, 8.0), (11.0, 5.0)];
    let roofed = boolean(
        &l_shape(0.0, 10.0),
        &gable(roof, 2),
        BooleanOperation::Intersection,
    )
    .unwrap();
    let inside = RigidTransform::translation(Vector3::splat(10.0)).unwrap();

    let hollow = boolean(
        &cuboid(Vector3::splat(30.0)),
        &roofed.transformed(&inside).unwrap(),
        BooleanOperation::Difference,
    )
    .unwrap();

    assert!(
        hollow
            .vertices()
            .any(|(_, vertex)| vertex.point().distance(Point3::new(14.0, 14.0, 18.0)) < 1e-9),
        "the cavity's ridge meets its inside corner"
    );

    let thickness = 0.5;
    let result = run(&hollow, &[], thickness);

    let [left, ridge, right] = roof;

    let (up_left, up_right) = (
        lowered(left, ridge, -thickness),
        lowered(ridge, right, -thickness),
    );

    let top = meeting(up_left, up_right);
    let raised_roof = [
        (-1.0, height_at(up_left, -1.0)),
        (top.x, top.y),
        (11.0, height_at(up_right, 11.0)),
    ];
    let below = RigidTransform::translation(Vector3::new(0.0, 0.0, -thickness)).unwrap();

    let grown = boolean(
        &l_shape(-thickness, 20.0).transformed(&below).unwrap(),
        &gable(raised_roof, 3),
        BooleanOperation::Intersection,
    )
    .unwrap();
    let inner = 29.0_f64.powi(3) - volume(&grown);

    check("cavity", &result, volume(&hollow) - inner);
    walls_lie_at_the_thickness(&hollow, &result, &[], thickness);

    let along_ridge = |x: f64| Point3::new(x, 10.0 + top.x, 10.0 + top.y);

    assert!(
        top.x < 4.0,
        "the grown ridge lies in front of the wall below it"
    );
    assert!(
        runs_through(&result, [along_ridge(12.0), along_ridge(19.0)]),
        "the ridge runs on past the inside corner"
    );
}

fn crossed_gable(plane: Plane, shoulder: f64, entity: u64) -> Solid {
    crossed_profile(
        plane,
        [(0.0, shoulder), (5.0, 9.0), (10.0, shoulder)],
        20.0,
        entity,
    )
}

fn crossed_profile(plane: Plane, roof: [(f64, f64); 3], length: f64, entity: u64) -> Solid {
    let [left, ridge, right] = roof;

    let regions = Profile::new(&polygon(&[
        (left.0, 0.0),
        (right.0, 0.0),
        right,
        ridge,
        left,
    ]))
    .unwrap()
    .select(&Selection::EvenDepth)
    .unwrap();
    extrude(
        &plane,
        &regions,
        LinearExtent::one_side(length).unwrap(),
        entity,
    )
    .unwrap()
}

fn shrunk(shoulder: f64, thickness: f64) -> [(f64, f64); 3] {
    let (left, right) = (
        lowered((0.0, shoulder), (5.0, 9.0), thickness),
        lowered((5.0, 9.0), (10.0, shoulder), thickness),
    );

    let top = meeting(left, right);
    let (near, far) = (thickness, 10.0 - thickness);
    [
        (near, height_at(left, near)),
        (top.x, top.y),
        (far, height_at(right, far)),
    ]
}

#[test]
fn crossing_ridges_shell_with_the_lower_ridge_stopping_on_the_higher_roof() {
    let moved = |solid: Solid, offset: Vector3| {
        solid
            .transformed(&RigidTransform::translation(offset).unwrap())
            .unwrap()
    };
    let crossed = boolean(
        &moved(
            crossed_gable(Plane::XZ, 6.0, 2),
            Vector3::new(0.0, 15.0, 0.0),
        ),
        &moved(
            crossed_gable(Plane::YZ, 5.0, 3),
            Vector3::new(-5.0, 0.0, 0.0),
        ),
        BooleanOperation::Union,
    )
    .unwrap();

    assert!(
        crossed
            .vertices()
            .any(|(_, vertex)| vertex.point().distance(Point3::new(5.0, 5.0, 9.0)) < 1e-9),
        "the ridges cross"
    );

    let floor = face_facing(&crossed, Vector3::NEG_Z, Point3::ZERO);
    let thickness = 0.5;

    let result = run(&crossed, &[floor], thickness);

    let (along, across) = (shrunk(6.0, thickness), shrunk(5.0, thickness));

    let cavity = boolean(
        &moved(
            crossed_profile(Plane::XZ, along, 19.0, 4),
            Vector3::new(0.0, 14.5, 0.0),
        ),
        &moved(
            crossed_profile(Plane::YZ, across, 19.0, 5),
            Vector3::new(-4.5, 0.0, 0.0),
        ),
        BooleanOperation::Union,
    )
    .unwrap();

    check("crossed", &result, volume(&crossed) - volume(&cavity));
    walls_lie_at_the_thickness(&crossed, &result, &[floor], thickness);

    let [_, higher, _] = along;
    let [_, lower, _] = across;

    assert!(lower.1 < higher.1, "the steeper roofs' ridge sinks further");

    let on_ridge = |y: f64| Point3::new(5.0, y, higher.1);

    assert!(
        runs_through(&result, [on_ridge(3.0), on_ridge(7.0)]),
        "the higher ridge runs on through the crossing"
    );

    let slope = Vector3::new(0.6, 0.0, 1.0).normalize();
    let roof = face_facing(&crossed, slope, Point3::new(5.0, 5.0, 9.0));
    let name = FaceName::shell(70, crossed.face(roof).unwrap().name());

    let walls = result
        .faces()
        .filter(|(_, face)| face.name() == name)
        .count();

    assert_eq!(
        walls, 1,
        "the higher roof's faces beside the crossing become one"
    );
}

fn bar(min: (f64, f64, f64), max: (f64, f64, f64)) -> Solid {
    let size = Vector3::new(max.0 - min.0, max.1 - min.1, max.2 - min.2);
    let corner = RigidTransform::translation(Vector3::new(min.0, min.1, min.2)).unwrap();

    cuboid(size).transformed(&corner).unwrap()
}

fn united(parts: &[Solid]) -> Solid {
    let (first, rest) = parts.split_first().unwrap();

    rest.iter().fold(first.clone(), |sum, part| {
        boolean(&sum, part, BooleanOperation::Union).unwrap()
    })
}

struct FrameCorner {
    turn: RigidTransform,
    reach: f64,
}

impl FrameCorner {
    fn bars(&self, inset: f64, beyond: f64) -> Vec<Solid> {
        let (near, far, side) = (-1.0 + inset, self.reach + beyond, -inset);
        vec![
            bar((near, near, near), (far, side, side))
                .transformed(&self.turn)
                .unwrap(),
            bar((near, near, near), (side, far, side)),
            bar((near, near, near), (side, side, far)),
        ]
    }

    fn ends(&self, solid: &Solid) -> Vec<FaceId> {
        let along = self.turn.rotation() * Vector3::X;
        let tip = self.turn.apply_point(Point3::new(self.reach, -0.5, -0.5));
        vec![
            face_facing(solid, along, tip),
            face_facing(solid, Vector3::Y, Point3::new(-0.5, self.reach, -0.5)),
            face_facing(solid, Vector3::Z, Point3::new(-0.5, -0.5, self.reach)),
        ]
    }
}

#[test]
fn a_frame_corner_whose_bars_do_not_line_up_shells_into_hollow_bars() {
    let pitch = PI / 12.0;
    let corners = [
        (
            "rising",
            RigidTransform::rotation_about(Point3::ZERO, Vector3::Y, -pitch).unwrap(),
        ),
        (
            "splayed",
            RigidTransform::rotation_about(Point3::ZERO, Vector3::Z, pitch).unwrap(),
        ),
    ];
    let thickness = 0.2;

    for (kind, turn) in corners {
        let corner = FrameCorner { turn, reach: 6.0 };
        let frame = united(&corner.bars(0.0, 0.0));

        assert!(
            frame
                .vertices()
                .any(|(_, vertex)| vertex.point().distance(Point3::ZERO) < 1e-9),
            "{kind}: the bars' inner edges meet at one corner"
        );

        for opened in [false, true] {
            let name = format!("{kind} corner opened {opened}");
            let open = if opened {
                corner.ends(&frame)
            } else {
                Vec::new()
            };
            let beyond = if opened { 1.0 } else { -thickness };

            let result = run(&frame, &open, thickness);
            let cavity = united(&corner.bars(thickness, beyond));
            let expected = boolean(&frame, &cavity, BooleanOperation::Difference).unwrap();

            check(&name, &result, volume(&expected));
            walls_lie_at_the_thickness(&frame, &result, &open, thickness);

            assert_eq!(result.find_crossing(), Ok(CrossingCheck::Clear), "{name}");
        }
    }
}

fn faceted_cone(sides: usize, apex: Point3) -> (Solid, Vec<(Vector3, f64)>) {
    let rim: Vec<Point3> = (0..sides)
        .map(|index| {
            let angle = 2.0 * PI * index as f64 / sides as f64;
            Point3::new(10.0 * angle.cos_libm(), 6.0 * angle.sin_libm(), 0.0)
        })
        .collect();
    let mut planes = vec![(Vector3::NEG_Z, 0.0)];
    let mut fixture = Fixture::new();

    let base: Vec<VertexId> = rim.iter().map(|point| fixture.vertex(*point)).collect();
    let top = fixture.vertex(apex);
    let under: Vec<VertexId> = base.iter().rev().copied().collect();

    fixture.polygon(&under, &[]);

    for index in 0..sides {
        let (from, to) = (index, (index + 1) % sides);

        let normal = (rim[to] - rim[from]).cross(apex - rim[from]).normalize();

        fixture.polygon(&[base[from], base[to], top], &[]);
        planes.push((normal, normal.dot(apex)));
    }
    (fixture.build(), planes)
}

#[test]
fn an_oblique_cone_of_many_flat_sides_splits_its_apex() {
    let sides = 48;
    let (spire, outer) = faceted_cone(sides, Point3::new(1.5, 0.5, 8.0));
    let base = face_facing(&spire, Vector3::NEG_Z, Point3::ZERO);
    let thickness = 0.5;

    for opened in [false, true] {
        let name = format!("{sides} sides opened {opened}");
        let open = if opened { vec![base] } else { Vec::new() };
        let cavity: Vec<(Vector3, f64)> = outer
            .iter()
            .map(|(normal, offset)| {
                let kept = opened && *normal == Vector3::NEG_Z;
                (*normal, if kept { *offset } else { offset - thickness })
            })
            .collect();

        let result = run(&spire, &open, thickness);

        check(
            &name,
            &result,
            convex_volume(&outer) - convex_volume(&cavity),
        );
        walls_lie_at_the_thickness(&spire, &result, &open, thickness);

        assert_eq!(result.find_crossing(), Ok(CrossingCheck::Clear), "{name}");

        let (_, areas) = convex_facets(&cavity);
        let walls = areas.iter().filter(|area| **area > 1e-9).count();
        let cavity_faces = result
            .faces()
            .filter(|(_, face)| face.origin() == Some(FaceOrigin::Shell { feature: 70 }))
            .count();

        assert_eq!(cavity_faces, walls - usize::from(opened), "{name}");
    }
}

#[test]
fn a_narrow_face_between_converging_walls_closes_into_a_ridge() {
    let ridge = swept(
        &polygon(&[(0.0, 0.0), (10.0, 0.0), (5.25, 4.75), (4.75, 4.75)]),
        10.0,
    );
    let result = run(&ridge, &[], 1.0);
    let outer = 10.0 * (10.0 + 0.5) / 2.0 * 4.75;
    let cavity = 8.0 * (4.0 - 2.0_f64.sqrt()).powi(2);

    check("ridge", &result, outer - cavity);

    let cavity_faces = result
        .faces()
        .filter(|(_, face)| face.origin() == Some(FaceOrigin::Shell { feature: 70 }))
        .count();

    assert_eq!(cavity_faces, 5, "the cavity is a triangular prism");
}

#[test]
fn an_edge_whose_wall_shrinks_past_nothing_is_named() {
    let plate = cuboid(Vector3::new(10.0, 10.0, 1.5));
    let upright = |edge: EdgeId| {
        let definition = plate.edge(edge).unwrap();
        let direction = definition
            .curve()
            .evaluate(definition.interval().start())
            .first;
        direction.normalize().z.abs() > 0.999
    };
    match shell(&plate, &[], 1.0, 1) {
        Err(ShellError::EdgeCollapses(edge)) => assert!(upright(edge), "{edge:?}"),
        other => panic!("expected the walls across the plate to cross, got {other:?}"),
    }
}

#[test]
fn an_opening_missing_from_the_offset_body_is_named() {
    let solid = cuboid(Vector3::splat(10.0));
    let top = face_facing(&solid, Vector3::Z, Point3::new(5.0, 5.0, 10.0));
    let offsets = Offsets::walls(&solid, &Walls::inside(1.0), &BTreeSet::new());
    let unrelated = cylinder(2.0, 3.0);

    assert!(matches!(
        opening(&unrelated, &offsets, top, 1),
        Err(ShellError::Opening(face)) if face == top
    ));
}

#[test]
fn walls_thicker_than_the_body_are_refused() {
    let solid = cuboid(Vector3::splat(10.0));
    let top = face_facing(&solid, Vector3::Z, Point3::new(5.0, 5.0, 10.0));

    assert!(matches!(
        shell(&solid, &[top], 6.0, 1),
        Err(ShellError::EdgeCollapses(_))
    ));
    assert_eq!(
        shell(&solid, &[top], 0.0, 1),
        Err(ShellError::InvalidThickness)
    );
}

#[test]
fn a_round_face_tighter_than_the_thickness_is_named() {
    let solid = crate::fixtures::cylinder(1.0, 10.0);
    let (top, _) = solid
        .faces()
        .find(|(_, face)| {
            matches!(face.surface(), Surface::Plane(plane)
                if plane.frame().origin().z > 5.0)
        })
        .unwrap();
    let (round, _) = solid
        .faces()
        .find(|(_, face)| matches!(face.surface(), Surface::Cylinder(_)))
        .unwrap();
    match shell(&solid, &[top], 1.5, 70) {
        Err(ShellError::TooCurved(face)) => assert_eq!(face, round),
        other => panic!("expected the round face to be named, got {other:?}"),
    }
}

#[test]
fn every_refusal_names_what_cannot_be_shelled() {
    let block = cuboid(Vector3::new(10.0, 10.0, 4.0));
    let top = face_facing(&block, Vector3::Z, Point3::new(0.0, 0.0, 4.0));

    for thickness in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert_eq!(
            shell(&block, &[top], thickness, 1),
            Err(ShellError::InvalidThickness)
        );
    }

    let gone = FaceId::from_index(999).unwrap();

    assert_eq!(
        shell(&block, &[gone], 1.0, 1),
        Err(ShellError::MissingFace(gone))
    );

    let bulged = crate::fixtures::spline_topped_block(10.0, 4.0, 3.0);
    let bottom = face_facing(&bulged, Vector3::NEG_Z, Point3::ZERO);
    let spline = bulged
        .faces()
        .find(|(_, face)| matches!(face.surface(), Surface::BSpline(_)))
        .map(|(id, _)| id)
        .unwrap();

    assert_eq!(
        shell(&bulged, &[bottom], 1.0, 1),
        Err(ShellError::UnsupportedFace(spline))
    );
    assert_eq!(
        shell(&bulged, &[spline], 1.0, 1),
        Err(ShellError::UnsupportedFace(spline))
    );
}

fn slanted_cylinder() -> Solid {
    let regions = Profile::new(&polygon(&[
        (-10.0, -1.0),
        (10.0, -1.0),
        (10.0, 6.0),
        (-10.0, 2.0),
    ]))
    .unwrap()
    .select(&Selection::EvenDepth)
    .unwrap();
    let wedge = extrude(
        &Plane::XZ,
        &regions,
        LinearExtent::one_side(20.0).unwrap(),
        2,
    )
    .unwrap()
    .transformed(&RigidTransform::translation(Vector3::new(0.0, 10.0, 0.0)).unwrap())
    .unwrap();
    boolean(&cylinder(3.0, 10.0), &wedge, BooleanOperation::Intersection).unwrap()
}

#[test]
fn round_sides_cut_by_a_slanted_face_are_offset_along_their_ellipse() {
    let slanted = slanted_cylinder();

    assert!(
        slanted
            .edges()
            .any(|(_, edge)| matches!(edge.curve(), Curve::Ellipse(_))),
        "the slanted lid meets the side along an ellipse"
    );

    let lid = slanted
        .faces()
        .find(|(_, face)| match face.surface() {
            Surface::Plane(plane) => plane.frame().normal().z.abs() < 0.999,
            _ => false,
        })
        .map(|(id, _)| id)
        .unwrap();
    let floor = face_facing(&slanted, Vector3::NEG_Z, Point3::ZERO);
    let column = |radius: f64, from: f64, to: f64| PI * radius * radius * (to - from);
    let outer = column(3.0, 0.0, 4.0);
    let lowered_lid = 4.0 - 0.5 * 1.04_f64.sqrt();

    check(
        "open lid",
        &run(&slanted, &[lid], 0.5),
        outer - column(2.5, 0.5, 4.0),
    );
    check(
        "open floor",
        &run(&slanted, &[floor], 0.5),
        outer - column(2.5, 0.0, lowered_lid),
    );

    let closed = run(&slanted, &[], 0.5);

    check("closed", &closed, outer - column(2.5, 0.5, lowered_lid));

    assert_eq!(closed.shells().count(), 2);
    assert!(
        closed.edges().any(|(_, edge)| matches!(
            edge.curve(),
            Curve::Ellipse(ellipse) if (ellipse.minor_radius() - 2.5).abs() < 1e-9
        )),
        "the cavity's rim is an ellipse on the inner side"
    );
}

fn turned(profile: &[(f64, f64)]) -> Solid {
    let regions = Profile::new(&polygon(profile))
        .unwrap()
        .select(&Selection::EvenDepth)
        .unwrap();
    revolve(
        &Plane::XZ,
        &regions,
        Axis2::new(Point2::ZERO, Vector2::Y).unwrap(),
        AngularExtent::full(),
        1,
    )
    .unwrap()
}

fn frustum_volume(bottom: f64, top: f64, height: f64) -> f64 {
    PI * height * (bottom * bottom + bottom * top + top * top) / 3.0
}

#[test]
fn a_cone_crossed_by_a_hole_is_offset_along_their_intersection() {
    let drill = |radius: f64| {
        let across = RigidTransform::new(
            Rotation3::from_rotation_x(FRAC_PI_2),
            Vector3::new(0.0, 10.0, 3.0),
        )
        .unwrap();
        cylinder(radius, 20.0).transformed(&across).unwrap()
    };
    let crossed = boolean(
        &turned(&[(0.0, 0.0), (5.0, 0.0), (1.0, 8.0), (0.0, 8.0)]),
        &drill(1.0),
        BooleanOperation::Difference,
    )
    .unwrap();
    let base = face_facing(&crossed, Vector3::NEG_Z, Point3::ZERO);

    let thickness = 0.5;
    let result = run(&crossed, &[base], thickness);

    let inset = thickness * 5.0_f64.sqrt() / 2.0;
    let top = 8.0 - thickness;

    let cavity = boolean(
        &turned(&[
            (0.0, 0.0),
            (5.0 - inset, 0.0),
            (5.0 - inset - top / 2.0, top),
            (0.0, top),
        ]),
        &drill(1.0 + thickness),
        BooleanOperation::Difference,
    )
    .unwrap();

    check("crossed cone", &result, volume(&crossed) - volume(&cavity));

    let crossings = result
        .edges()
        .filter(|(_, edge)| matches!(edge.curve(), Curve::Intersection(_)))
        .count();

    assert_eq!(
        crossings, 4,
        "both holes cross the outer and the inner cone"
    );
}

#[test]
fn chamfers_narrower_than_the_thickness_disappear_from_the_cavity() {
    let cavity_faces = |solid: &Solid| {
        solid
            .faces()
            .filter(|(_, face)| face.origin() == Some(FaceOrigin::Shell { feature: 70 }))
            .count()
    };
    let solid = cuboid(Vector3::splat(10.0));
    let back = solid
        .edges()
        .find(|(_, edge)| {
            let middle = edge.curve().point(edge.interval().middle());
            middle.z > 9.0 && middle.y > 9.0
        })
        .map(|(id, _)| id)
        .unwrap();

    let chamfered = blend(&solid, &[back], BlendShape::Chamfer { distance: 1.0 }, 5).unwrap();
    let floor = face_facing(&chamfered, Vector3::NEG_Z, Point3::ZERO);

    let open = run(&chamfered, &[floor], 2.0);

    check("chamfered box", &open, 995.0 - 6.0 * 6.0 * 8.0);

    assert_eq!(cavity_faces(&open), 5, "the cavity is a box open below");

    let every: Vec<EdgeId> = solid.edges().map(|(id, _)| id).collect();
    let bevelled = blend(&solid, &every, BlendShape::Chamfer { distance: 1.0 }, 5).unwrap();
    let closed = run(&bevelled, &[], 2.0);

    check("bevelled box", &closed, volume(&bevelled) - 6.0_f64.powi(3));

    assert_eq!(cavity_faces(&closed), 6, "the void is a plain cube");

    let drum = cylinder(5.0, 10.0);
    let rim = drum
        .edges()
        .find(|(_, edge)| edge.curve().point(0.0).z > 5.0)
        .map(|(id, _)| id)
        .unwrap();

    let chamfered_drum = blend(&drum, &[rim], BlendShape::Chamfer { distance: 1.0 }, 5).unwrap();
    let bottom = face_facing(&chamfered_drum, Vector3::NEG_Z, Point3::ZERO);

    let cup = run(&chamfered_drum, &[bottom], 2.0);
    let ring = PI * (5.0 - 1.0 / 3.0);

    check("chamfered drum", &cup, 250.0 * PI - ring - 9.0 * PI * 8.0);

    assert_eq!(cavity_faces(&cup), 2, "the cavity is a plain cylinder");
}

#[test]
fn cones_whose_offset_passes_their_apex_keep_their_walls() {
    let tapered = turned(&[(0.0, 0.0), (5.0, 0.0), (1.0, 8.0), (0.0, 8.0)]);
    let base = face_facing(&tapered, Vector3::NEG_Z, Point3::ZERO);
    let outer = frustum_volume(5.0, 1.0, 8.0);
    let slant = 5.0_f64.sqrt() / 2.0;

    for thickness in [1.5, 2.0] {
        let radius_at = |z: f64| 5.0 - z / 2.0 - thickness * slant;
        let apex = 2.0 * radius_at(0.0);
        let height = (8.0 - thickness).min(apex);

        check(
            &format!("tapered {thickness}"),
            &run(&tapered, &[base], thickness),
            outer - frustum_volume(radius_at(0.0), radius_at(height), height),
        );
    }

    let spire = frustum(3.0, 0.5, 10.0);
    let slant = (1.0 + 0.25_f64 * 0.25).sqrt();
    let radius_at = |z: f64| 3.0 - z / 4.0 - slant;
    let apex = 4.0 * radius_at(0.0);
    let hollow_spire = run(&spire, &[], 1.0);

    check(
        "spire",
        &hollow_spire,
        frustum_volume(3.0, 0.5, 10.0) - frustum_volume(radius_at(1.0), 0.0, apex - 1.0),
    );

    assert_eq!(
        hollow_spire.faces().count(),
        5,
        "the void is a pointed cone"
    );

    let pointed = cone(5.0, 10.0);
    let base = face_facing(&pointed, Vector3::NEG_Z, Point3::ZERO);
    let slant = 5.0_f64.sqrt() / 2.0;
    let radius_at = |z: f64| 5.0 - z / 2.0 - 0.5 * slant;
    let apex = 2.0 * radius_at(0.0);
    let outer = frustum_volume(5.0, 0.0, 10.0);

    check(
        "open cone",
        &run(&pointed, &[base], 0.5),
        outer - frustum_volume(radius_at(0.0), 0.0, apex),
    );
    check(
        "closed cone",
        &run(&pointed, &[], 0.5),
        outer - frustum_volume(radius_at(0.5), 0.0, apex - 0.5),
    );
}

#[test]
fn a_fillet_ending_on_a_slanted_face_disappears_when_tighter_than_the_thickness() {
    let regions = Profile::new(&polygon(&[
        (0.0, 0.0),
        (10.0, 0.0),
        (10.0, 4.0),
        (0.0, 8.0),
    ]))
    .unwrap()
    .select(&Selection::EvenDepth)
    .unwrap();
    let ramp = extrude(
        &Plane::XZ,
        &regions,
        LinearExtent::one_side(10.0).unwrap(),
        2,
    )
    .unwrap()
    .transformed(&RigidTransform::translation(Vector3::new(0.0, 10.0, 0.0)).unwrap())
    .unwrap();
    let upright = ramp
        .edges()
        .find(|(_, edge)| {
            let middle = edge.curve().point(edge.interval().middle());
            (middle.x - 10.0).abs() < 1e-9 && middle.y.abs() < 1e-9
        })
        .map(|(id, _)| id)
        .unwrap();

    let rounded = blend(&ramp, &[upright], BlendShape::Fillet { radius: 1.0 }, 5).unwrap();

    assert!(
        rounded
            .edges()
            .any(|(_, edge)| matches!(edge.curve(), Curve::Ellipse(_))),
        "the fillet meets the slanted top along an ellipse"
    );

    let slope = 1.16_f64.sqrt();
    let prism = |thickness: f64| {
        let (near, far) = (thickness, 10.0 - thickness);
        let top = |x: f64| 8.0 - 0.4 * x - thickness * slope - thickness;
        (far - near) * (far - near) * (top(near) + top(far)) / 2.0
    };

    let thin = run(&rounded, &[], 0.5);
    let corner = 9.5 - 0.5 * (10.0 - 3.0 * PI) / (12.0 - 3.0 * PI);
    let spandrel = (1.0 - PI / 4.0) * 0.25 * (8.0 - 0.4 * corner - 0.5 * slope - 0.5);

    check("thin", &thin, volume(&rounded) - (prism(0.5) - spandrel));

    let thick = run(&rounded, &[], 2.0);

    check("thick", &thick, volume(&rounded) - prism(2.0));

    let round_walls = thick
        .faces()
        .filter(|(_, face)| matches!(face.surface(), Surface::Cylinder(_)))
        .count();

    assert_eq!(round_walls, 1, "only the outer fillet is round");
}

fn two_blocks() -> Solid {
    let mut curves = polygon(&[(0.0, 0.0), (4.0, 0.0), (4.0, 4.0), (0.0, 4.0)]);

    curves.extend(
        polygon(&[(6.0, 0.0), (10.0, 0.0), (10.0, 4.0), (6.0, 4.0)])
            .into_iter()
            .map(|mut curve| {
                curve.entity += 10;
                curve
            }),
    );
    swept(&curves, 4.0)
}

fn faces_facing(solid: &Solid, normal: Vector3) -> Vec<FaceId> {
    solid
        .faces()
        .filter(|(_, face)| match face.surface() {
            Surface::Plane(plane) => {
                (plane.frame().normal() * face.sense().sign()).dot(normal) > 0.999
            }

            _ => false,
        })
        .map(|(id, _)| id)
        .collect()
}

#[test]
fn every_lump_of_a_body_is_shelled() {
    let blocks = two_blocks();
    let tops = faces_facing(&blocks, Vector3::Z);

    assert_eq!(tops.len(), 2);

    let closed = run(&blocks, &[], 1.0);

    check("closed blocks", &closed, 2.0 * (64.0 - 8.0));

    assert_eq!(closed.shells().count(), 4);

    let open = run(&blocks, &tops, 1.0);

    check("open blocks", &open, 2.0 * (64.0 - 12.0));

    assert_eq!(open.shells().count(), 2);

    let one_open = run(&blocks, &tops[..1], 1.0);

    check("one open block", &one_open, 128.0 - 12.0 - 8.0);

    assert_eq!(one_open.shells().count(), 3);
}

#[test]
fn a_body_with_a_void_keeps_a_wall_around_it() {
    let hollow = hollow_cuboid(10.0, 2.0);
    let material = 1000.0 - 8.0;
    let around_void = 4.0 * 4.0 * 4.0;

    let closed = run(&hollow, &[], 1.0);

    check("closed hollow", &closed, material - (512.0 - around_void));

    assert_eq!(closed.shells().count(), 4);

    let top = face_facing(&hollow, Vector3::Z, Point3::new(5.0, 5.0, 10.0));
    let open = run(&hollow, &[top], 1.0);

    check(
        "open hollow",
        &open,
        material - (8.0 * 8.0 * 9.0 - around_void),
    );

    assert_eq!(open.shells().count(), 3);
}

#[test]
fn opening_a_face_of_a_void_keeps_the_walls_beside_it_down_to_the_cavity() {
    let hollow = hollow_cuboid(10.0, 4.0);
    let outer_walls = 1000.0 - 8.0 * 8.0 * 8.0;
    let around_void = 6.0 * 6.0 * 6.0 - 4.0 * 4.0 * 4.0;
    let behind_floor = 4.0 * 4.0 * 1.0;

    let floor = face_facing(&hollow, Vector3::Z, Point3::new(5.0, 5.0, 3.0));
    let open = run(&hollow, &[floor], 1.0);

    check(
        "void open below",
        &open,
        outer_walls + around_void - behind_floor,
    );

    assert_eq!(open.shells().count(), 3);

    let top = face_facing(&hollow, Vector3::Z, Point3::new(5.0, 5.0, 10.0));
    let both = run(&hollow, &[top, floor], 1.0);

    check(
        "void and top open",
        &both,
        outer_walls - 8.0 * 8.0 + around_void - behind_floor,
    );

    assert_eq!(both.shells().count(), 2);
}

#[test]
fn a_shell_cancelled_anywhere_stops_with_cancelled() {
    let cup = cylinder(5.0, 10.0);
    let top = face_facing(&cup, Vector3::Z, Point3::new(0.0, 0.0, 10.0));

    assert_cancelled_anywhere(
        "cup",
        || shell(&cup, &[top], 1.0, 70),
        |error| matches!(error, ShellError::Cancelled(_)),
    );

    let slanted = slanted_cylinder();

    assert_cancelled_anywhere(
        "slanted",
        || shell(&slanted, &[], 0.5, 70),
        |error| matches!(error, ShellError::Cancelled(_)),
    );

    let rim = cup
        .edges()
        .find(|(_, edge)| edge.curve().point(0.0).z > 5.0)
        .map(|(id, _)| id)
        .unwrap();
    let chamfered = blend(&cup, &[rim], BlendShape::Chamfer { distance: 1.0 }, 5).unwrap();

    assert_cancelled_anywhere(
        "chamfered",
        || shell(&chamfered, &[], 2.0, 70),
        |error| matches!(error, ShellError::Cancelled(_)),
    );
}

#[test]
fn only_a_specific_inward_error_replaces_too_thick() {
    let face = FaceId::from_index(0).unwrap();
    let edge = EdgeId::from_index(0).unwrap();

    assert!(ShellError::TooCurved(face).names_the_cause());
    assert!(ShellError::UnsupportedFace(face).names_the_cause());
    assert!(!ShellError::EdgeCollapses(edge).names_the_cause());
    assert!(
        !ShellError::Walls {
            faces: Vec::new(),
            edge: None
        }
        .names_the_cause()
    );
    assert!(
        ShellError::Walls {
            faces: vec![face],
            edge: None
        }
        .names_the_cause()
    );
    assert!(
        ShellError::Walls {
            faces: Vec::new(),
            edge: Some(edge)
        }
        .names_the_cause()
    );
    assert!(!ShellError::TooThick.names_the_cause());
}

#[test]
fn a_thickness_of_a_nanometre_is_refused_in_words() {
    let block = cuboid(Vector3::new(10.0, 10.0, 4.0));
    let top = face_facing(&block, Vector3::Z, Point3::new(0.0, 0.0, 4.0));

    let refusal = shell(&block, &[top], 5e-7, 1).unwrap_err();

    assert_eq!(refusal, ShellError::InvalidThickness);
    assert!(refusal.to_string().contains("0.000001 mm"));
}

#[test]
fn walls_name_a_few_faces_and_not_a_whole_body() {
    let faces: Vec<FaceId> = (0..NAMED_WALL_FACES + 1)
        .map(|index| FaceId::from_index(index).unwrap())
        .collect();

    assert_eq!(
        ShellError::walls_at(faces[..2].iter().copied()),
        ShellError::Walls {
            faces: faces[..2].to_vec(),
            edge: None
        }
    );
    assert!(ShellError::walls_at(faces[..NAMED_WALL_FACES].iter().copied()).names_the_cause());
    assert!(!ShellError::walls_at(faces).names_the_cause());
    assert!(!ShellError::walls_at([]).names_the_cause());
}

fn seam_split_rim() -> Solid {
    let drum = cylinder(5.0, 9.0);
    let turn = RigidTransform::rotation_about(Point3::ZERO, Vector3::Z, PI / 4.0).unwrap();
    let lift = RigidTransform::translation(Vector3::new(0.0, 0.0, 9.0)).unwrap();

    let cap = frustum(5.0, 4.0, 1.0)
        .transformed(&turn)
        .unwrap()
        .transformed(&lift)
        .unwrap();
    boolean(&drum, &cap, BooleanOperation::Union).unwrap()
}

#[test]
fn a_rim_split_by_a_seam_closes_up_where_the_walls_meet() {
    let solid = seam_split_rim();
    let cone_face = solid
        .faces()
        .find(|(_, face)| matches!(face.surface(), Surface::Cone(_)))
        .map(|(id, _)| id)
        .unwrap();

    let split_side = loop_edges(&solid, cone_face)
        .into_iter()
        .filter(|edge| coedge_faces(&solid, *edge).contains(&cone_face))
        .filter(|edge| {
            coedge_faces(&solid, *edge)
                .iter()
                .any(|face| matches!(solid.face(*face).unwrap().surface(), Surface::Cylinder(_)))
        })
        .count();

    assert_eq!(split_side, 2, "the cylinder's seam splits the rim");

    let bottom = face_facing(&solid, Vector3::NEG_Z, Point3::ZERO);
    let cup = run(&solid, &[bottom], 2.0);
    let outer = 225.0 * PI + frustum_volume(5.0, 4.0, 1.0);

    check("seam split rim", &cup, outer - 9.0 * PI * 8.0);

    let cavity: Vec<&Surface> = cup
        .faces()
        .filter(|(_, face)| face.origin() == Some(FaceOrigin::Shell { feature: 70 }))
        .map(|(_, face)| face.surface())
        .collect();

    assert_eq!(cavity.len(), 2, "the cavity is a plain cylinder");
    assert!(
        cavity
            .iter()
            .all(|surface| !matches!(surface, Surface::Cone(_)))
    );

    let closed = run(&solid, &[], 2.0);

    check("hollow seam split rim", &closed, outer - 9.0 * PI * 6.0);
}

#[test]
fn a_chamfered_box_keeps_every_face_its_walls_leave_room_for() {
    for size in [Vector3::splat(10.0), Vector3::new(10.0, 14.0, 10.0)] {
        let solid = cuboid(size);
        let every: Vec<EdgeId> = solid.edges().map(|(id, _)| id).collect();

        let bevelled = blend(&solid, &every, BlendShape::Chamfer { distance: 1.0 }, 5).unwrap();
        let top = face_facing(&bevelled, Vector3::Z, Point3::new(5.0, 5.0, size.z));
        let outer = bevelled_planes(size, 1.0);

        for thickness in [0.5, 1.5, 2.0, 2.5] {
            let cavity = cavity_planes(&outer, thickness, true);
            let name = format!("bevelled {size} at {thickness}");
            let result = run(&bevelled, &[top], thickness);

            check(
                &name,
                &result,
                convex_volume(&outer) - convex_volume(&cavity),
            );

            let (_, areas) = convex_facets(&cavity);
            let walls = areas.iter().filter(|area| **area > 1e-9).count() - 1;
            let cavity_faces = result
                .faces()
                .filter(|(_, face)| face.origin() == Some(FaceOrigin::Shell { feature: 70 }))
                .count();

            assert_eq!(cavity_faces, walls, "{name}");
        }
    }
}

fn cavity_planes(outer: &[(Vector3, f64)], thickness: f64, opened: bool) -> Vec<(Vector3, f64)> {
    outer
        .iter()
        .map(|(normal, offset)| {
            if opened && *normal == Vector3::Z {
                (*normal, *offset)
            } else {
                (*normal, offset - thickness)
            }
        })
        .collect()
}

#[test]
fn boxes_with_triangle_corners_shell_open_and_closed_or_refuse_cleanly() {
    let sizes = [
        Vector3::splat(10.0),
        Vector3::new(40.0, 30.0, 20.0),
        Vector3::new(100.0, 60.0, 40.0),
    ];

    for size in sizes {
        let solid = cuboid(size);
        let every: Vec<EdgeId> = solid.edges().map(|(id, _)| id).collect();

        for chamfer in [1.0, 3.0] {
            let bevelled =
                blend(&solid, &every, BlendShape::Chamfer { distance: chamfer }, 5).unwrap();
            let top = face_facing(&bevelled, Vector3::Z, Point3::new(5.0, 5.0, size.z));
            let outer = bevelled_planes(size, chamfer);

            for thickness in [0.5, 1.0, 1.5, 2.0, 3.0, 4.0, 6.0] {
                for opened in [true, false] {
                    let open: &[FaceId] = if opened { &[top] } else { &[] };
                    let name = format!("{size} chamfer {chamfer} at {thickness} opened {opened}");
                    let cavity = cavity_planes(&outer, thickness, opened);
                    let (_, areas) = convex_facets(&cavity);
                    let opening = areas.get(4).copied().unwrap_or(0.0);
                    let walls = areas.iter().filter(|area| **area > 1e-9).count();

                    let result = shell(&bevelled, open, thickness, 70);

                    let room = if opened { opening > 1e-9 } else { walls > 3 };

                    if !room {
                        assert!(result.is_err(), "{name}: shelled without room");

                        continue;
                    }

                    let result = result.unwrap_or_else(|error| panic!("{name}: {error}"));

                    check(
                        &name,
                        &result,
                        convex_volume(&outer) - convex_volume(&cavity),
                    );

                    let cavity_faces = result
                        .faces()
                        .filter(|(_, face)| {
                            face.origin() == Some(FaceOrigin::Shell { feature: 70 })
                        })
                        .count();

                    assert_eq!(cavity_faces, walls - usize::from(opened), "{name}");
                }
            }
        }
    }
}

fn chamfered_box(size: Vector3, chamfer: f64, bottom: bool) -> (Solid, Vec<(Vector3, f64)>) {
    let solid = cuboid(size);
    let above_floor = |vertex: VertexId| solid.vertex(vertex).is_some_and(|at| at.point().z > 0.0);

    let edges: Vec<EdgeId> = solid
        .edges()
        .filter(|(_, edge)| bottom || above_floor(edge.start()) || above_floor(edge.end()))
        .map(|(id, _)| id)
        .collect();
    let bevelled = blend(&solid, &edges, BlendShape::Chamfer { distance: chamfer }, 5).unwrap();

    let mut planes = bevelled_planes(size, chamfer);

    if !bottom {
        planes.retain(|(normal, _)| normal.z >= 0.0 || *normal == Vector3::NEG_Z);
    }
    (bevelled, planes)
}

#[test]
fn walls_closing_up_chamfers_sides_and_the_top_still_open_the_body() {
    let cases = [
        (Vector3::new(100.0, 100.0, 60.0), 15.0, true, 20.625),
        (Vector3::new(150.0, 150.0, 60.0), 5.0, false, 40.0),
        (Vector3::new(150.0, 150.0, 40.0), 10.0, false, 33.0),
        (Vector3::new(150.0, 150.0, 40.0), 15.0, false, 25.0),
        (Vector3::new(150.0, 150.0, 40.0), 5.0, true, 25.0),
    ];

    for (size, chamfer, bottom, thickness) in cases {
        let (bevelled, outer) = chamfered_box(size, chamfer, bottom);
        let top = face_facing(
            &bevelled,
            Vector3::Z,
            Point3::new(size.x / 2.0, size.y / 2.0, size.z),
        );
        let cavity = cavity_planes(&outer, thickness, true);
        let name = format!("{size} chamfer {chamfer} bottom {bottom} at {thickness}");

        let result = run(&bevelled, &[top], thickness);

        check(
            &name,
            &result,
            convex_volume(&outer) - convex_volume(&cavity),
        );
    }
}

#[test]
fn an_opening_under_leaning_walls_is_refused_rather_than_cut_straight() {
    let solid = cuboid(Vector3::new(10.0, 14.0, 10.0));
    let every: Vec<EdgeId> = solid.edges().map(|(id, _)| id).collect();

    let bevelled = blend(&solid, &every, BlendShape::Chamfer { distance: 1.0 }, 5).unwrap();
    let top = face_facing(&bevelled, Vector3::Z, Point3::new(5.0, 5.0, 10.0));

    let closed_over = shell(&bevelled, &[top], 3.0, 70);
    let inward = Offsets::walls(&bevelled, &Walls::inside(2.5), &BTreeSet::new());
    let no_voids = BTreeSet::new();
    let hollowing = Hollowing {
        body: &bevelled,
        open: &[top],
        voids: &no_voids,
        beyond: 0.0,
        feature: 70,
    };

    let swept = hollowing.hollow(&inward);

    assert!(
        closed_over.is_err(),
        "{:?}",
        closed_over.map(|result| volume(&result))
    );
    assert!(
        matches!(swept, Err(ShellError::Overhang { open, .. }) if open == top),
        "{:?}",
        swept.map(|hollowed| volume(&hollowed.solid))
    );
}

fn stacked(solid: Solid, turn: f64, lift: f64) -> Solid {
    let turn = RigidTransform::rotation_about(Point3::ZERO, Vector3::Z, turn).unwrap();
    let lift = RigidTransform::translation(Vector3::new(0.0, 0.0, lift)).unwrap();
    solid
        .transformed(&turn)
        .unwrap()
        .transformed(&lift)
        .unwrap()
}

fn seams_on_both_rims(lid_turn: f64) -> Solid {
    let drum = cylinder(5.0, 9.0);
    let band = stacked(frustum(5.0, 4.5, 0.5), FRAC_PI_4, 9.0);
    let lid = stacked(frustum(4.5, 1.0, 0.5), lid_turn, 9.5);

    let banded = boolean(&drum, &band, BooleanOperation::Union).unwrap();
    boolean(&banded, &lid, BooleanOperation::Union).unwrap()
}

fn revolved_volume(profile: &[Point2]) -> f64 {
    (0..profile.len())
        .map(|index| {
            let (a, b) = (profile[index], profile[(index + 1) % profile.len()]);
            PI / 3.0 * (a.x * a.x + a.x * b.x + b.x * b.x) * (b.y - a.y)
        })
        .sum::<f64>()
        .abs()
}

fn is_band(face: &Face) -> bool {
    matches!(face.surface(), Surface::Cone(cone) if (cone.half_angle().abs() - FRAC_PI_4).abs() < 1e-9)
}

#[test]
fn a_band_split_by_seams_on_both_rims_closes_into_a_ridge() {
    let thickness = 2.0;
    let lid = lowered((4.5, 9.5), (1.0, 10.0), thickness);
    let wall = 5.0 - thickness;

    let ridge = Point2::new(wall, height_at(lid, wall));
    let top = 10.0 - thickness;
    let crown = meeting(lid, [Point2::new(0.0, top), Point2::new(1.0, top)]);
    let outer = 225.0 * PI + frustum_volume(5.0, 4.5, 0.5) + frustum_volume(4.5, 1.0, 0.5);

    for lid_turn in [FRAC_PI_2, PI / 9.0] {
        let solid = seams_on_both_rims(lid_turn);
        let band = solid
            .faces()
            .find(|(_, face)| is_band(face))
            .map(|(id, _)| id)
            .unwrap();

        let rims = loop_edges(&solid, band)
            .into_iter()
            .filter(|edge| coedge_faces(&solid, *edge) != [band, band])
            .count();

        assert_eq!(rims, 4, "seams split both rims of the band");

        for (open, floor) in [(false, thickness), (true, 0.0)] {
            let opened: Vec<FaceId> = if open {
                vec![face_facing(&solid, Vector3::NEG_Z, Point3::ZERO)]
            } else {
                Vec::new()
            };
            let cavity = revolved_volume(&[
                Point2::new(0.0, floor),
                Point2::new(wall, floor),
                ridge,
                crown,
                Point2::new(0.0, top),
            ]);
            let name = format!("seams on both rims, lid turned {lid_turn}, open {open}");
            let result = run(&solid, &opened, thickness);

            check(&name, &result, outer - cavity);

            let walls: Vec<&Face> = result
                .faces()
                .filter(|(_, face)| face.origin() == Some(FaceOrigin::Shell { feature: 70 }))
                .map(|(_, face)| face)
                .collect();

            assert_eq!(walls.len(), if open { 3 } else { 4 }, "{name}");
            assert!(!walls.iter().any(|face| is_band(face)), "{name}");
        }
    }
}

#[test]
fn bands_closing_beside_each_other_close_into_one_ridge() {
    let drum = cylinder(5.0, 9.0);
    let band = stacked(frustum(5.0, 4.5, 0.5), FRAC_PI_4, 9.0);
    let lid = stacked(frustum(4.5, 4.2, 0.1), FRAC_PI_2, 9.5);

    let banded = boolean(&drum, &band, BooleanOperation::Union).unwrap();
    let solid = boolean(&banded, &lid, BooleanOperation::Union).unwrap();
    let outer = 225.0 * PI + frustum_volume(5.0, 4.5, 0.5) + frustum_volume(4.5, 4.2, 0.1);

    for (open, floor) in [(false, 2.0), (true, 0.0)] {
        let opened: Vec<FaceId> = if open {
            vec![face_facing(&solid, Vector3::NEG_Z, Point3::ZERO)]
        } else {
            Vec::new()
        };
        let name = format!("stacked bands, open {open}");

        let result = run(&solid, &opened, 2.0);

        check(&name, &result, outer - PI * 9.0 * (7.6 - floor));

        let walls = result
            .faces()
            .filter(|(_, face)| face.origin() == Some(FaceOrigin::Shell { feature: 70 }))
            .count();

        assert_eq!(walls, if open { 2 } else { 3 }, "{name}");
    }
}

#[test]
fn sides_closing_beside_vertical_chamfers_close_first_and_leave_them_as_rhombi() {
    let size = Vector3::new(150.0, 150.0, 40.0);
    let solid = cuboid(size);
    let every: Vec<EdgeId> = solid.edges().map(|(id, _)| id).collect();

    let bevelled = blend(&solid, &every, BlendShape::Chamfer { distance: 15.0 }, 5).unwrap();
    let top = face_facing(&bevelled, Vector3::Z, Point3::new(75.0, 75.0, size.z));
    let outer = bevelled_planes(size, 15.0);

    for thickness in [14.5, 15.0] {
        let cavity = cavity_planes(&outer, thickness, true);
        let name = format!("chamfered box opened at {thickness}");

        let result = run(&bevelled, &[top], thickness);

        check(
            &name,
            &result,
            convex_volume(&outer) - convex_volume(&cavity),
        );
    }
}

fn cavity_facing(solid: &Solid, normal: Vector3) -> bool {
    solid.faces().any(|(_, face)| {
        face.origin() == Some(FaceOrigin::Shell { feature: 70 })
            && matches!(face.surface(), Surface::Plane(plane)
                if (plane.frame().normal() * face.sense().sign()).dot(normal) > 0.999)
    })
}

#[test]
fn corners_keeping_a_rhombus_or_closing_their_bottom_chamfers_shell() {
    let cases = [
        (
            Vector3::new(150.0, 150.0, 40.0),
            15.0,
            true,
            [20.0, 21.0, 22.0],
        ),
        (
            Vector3::new(100.0, 100.0, 30.0),
            10.0,
            true,
            [13.0, 14.0, 15.0],
        ),
        (
            Vector3::new(80.0, 80.0, 60.0),
            20.0,
            false,
            [26.0, 27.0, 28.0],
        ),
        (Vector3::new(60.0, 60.0, 20.0), 8.0, true, [9.5, 10.5, 11.5]),
    ];
    let vertical_chamfer = Vector3::new(1.0, 1.0, 0.0).normalize();

    for (size, chamfer, opened, thicknesses) in cases {
        let solid = cuboid(size);
        let every: Vec<EdgeId> = solid.edges().map(|(id, _)| id).collect();

        let bevelled = blend(&solid, &every, BlendShape::Chamfer { distance: chamfer }, 5).unwrap();
        let middle = Point3::new(size.x / 2.0, size.y / 2.0, size.z);

        let top = face_facing(&bevelled, Vector3::Z, middle);
        let open: &[FaceId] = if opened { &[top] } else { &[] };
        let outer = bevelled_planes(size, chamfer);

        for thickness in thicknesses {
            let name = format!("{size} chamfer {chamfer} at {thickness} opened {opened}");
            let cavity = cavity_planes(&outer, thickness, opened);
            let (_, areas) = convex_facets(&cavity);
            let walls = areas.iter().filter(|area| **area > 1e-9).count();

            let rhombus = cavity
                .iter()
                .zip(&areas)
                .any(|((normal, _), area)| *area > 1e-9 && normal.dot(vertical_chamfer) > 0.999);

            let result = run(&bevelled, open, thickness);

            check(
                &name,
                &result,
                convex_volume(&outer) - convex_volume(&cavity),
            );

            let cavity_faces = result
                .faces()
                .filter(|(_, face)| face.origin() == Some(FaceOrigin::Shell { feature: 70 }))
                .count();

            assert_eq!(cavity_faces, walls - usize::from(opened), "{name}");
            assert_eq!(cavity_facing(&result, -vertical_chamfer), rhombus, "{name}");
        }
    }
}
