use std::{collections::BTreeSet, f64::consts::PI};

use caditor_geometry::{Maths, Plane, Point3, RigidTransform, Vector3};

use super::{
    MoveError, ReplaceError,
    collapse::loop_edges,
    replace_faces, replace_faces_onto_round,
    tests::{check, face_facing, polygon, swept},
};
use crate::{
    blend::{BlendShape, blend},
    boolean::{BooleanOperation, boolean},
    fixtures::{cuboid, cylinder, frustum, sphere, torus},
    naming::{EdgeName, FaceName},
    surface::Surface,
    test_support::assert_cancelled_anywhere,
    topology::{CrossingCheck, FaceId, Solid},
};

fn names(solid: &Solid) -> BTreeSet<FaceName> {
    solid.faces().map(|(_, face)| face.name()).collect()
}

fn edge_names(solid: &Solid) -> BTreeSet<EdgeName> {
    solid.edges().map(|(_, edge)| edge.name()).collect()
}

fn plane(origin: (f64, f64, f64), normal: Vector3) -> Plane {
    Plane::new(Point3::new(origin.0, origin.1, origin.2), normal).unwrap()
}

fn replaced(solid: &Solid, faces: &[FaceId], target: &Plane) -> Solid {
    match replace_faces(solid, faces, target) {
        Ok(result) => result,
        Err(error) => panic!("replacing failed: {error}"),
    }
}

fn block_top(block: &Solid) -> FaceId {
    face_facing(block, Vector3::Z, Point3::new(5.0, 5.0, 10.0))
}

fn lies_on(solid: &Solid, target: &Plane) -> bool {
    solid.faces().any(|(_, face)| match face.surface() {
        Surface::Plane(surface) => {
            let frame = surface.frame();
            frame.normal().cross(target.normal()).length() < 1e-9
                && target.signed_distance(frame.origin()).abs() < 1e-9
        }

        _ => false,
    })
}

fn bevelled_block() -> Solid {
    swept(
        &polygon(&[
            (0.0, 0.0),
            (10.0, 0.0),
            (10.0, 8.0),
            (8.0, 10.0),
            (0.0, 10.0),
        ]),
        10.0,
    )
}

#[test]
fn a_top_replaced_by_a_higher_plane_raises_the_sides_with_it() {
    let block = cuboid(Vector3::splat(10.0));
    let top = block_top(&block);
    let target = plane((0.0, 0.0, 15.0), Vector3::Z);

    let result = replaced(&block, &[top], &target);

    check("result", &result, 10.0 * 10.0 * 15.0);

    assert_eq!(names(&result), names(&block));
    assert!(lies_on(&result, &target));
}

#[test]
fn a_top_replaced_by_a_tilted_plane_slopes_and_trims_the_sides() {
    let block = cuboid(Vector3::splat(10.0));
    let top = block_top(&block);
    let slope = 20f64.to_radians();
    let target = plane(
        (0.0, 0.0, 8.0),
        Vector3::new(-slope.sin_libm(), 0.0, slope.cos_libm()),
    );

    let result = replaced(&block, &[top], &target);

    check(
        "result",
        &result,
        10.0 * 10.0 * (8.0 + 5.0 * slope.tan_libm()),
    );

    assert_eq!(result.faces().count(), 6);
    assert!(lies_on(&result, &target));
}

#[test]
fn the_target_s_own_facing_does_not_turn_the_face_over() {
    let block = cuboid(Vector3::splat(10.0));
    let top = block_top(&block);

    let up = replaced(&block, &[top], &plane((0.0, 0.0, 6.0), Vector3::Z));
    let down = replaced(&block, &[top], &plane((0.0, 0.0, 6.0), Vector3::NEG_Z));

    check("up", &up, 600.0);
    check("down", &down, 600.0);
}

#[test]
fn a_cylinder_s_top_replaced_by_a_slanted_plane_meets_its_side_in_an_ellipse() {
    let drum = cylinder(5.0, 10.0);
    let top = face_facing(&drum, Vector3::Z, Point3::new(0.0, 0.0, 10.0));
    let slope = 15f64.to_radians();
    let target = plane(
        (0.0, 0.0, 12.0),
        Vector3::new(slope.sin_libm(), 0.0, slope.cos_libm()),
    );

    let result = replaced(&drum, &[top], &target);

    check("result", &result, PI * 25.0 * 12.0);
}

#[test]
fn tops_of_separate_bosses_land_on_one_plane() {
    let plate = swept(
        &polygon(&[(0.0, 0.0), (30.0, 0.0), (30.0, 10.0), (0.0, 10.0)]),
        5.0,
    );
    let low = swept(
        &polygon(&[(2.0, 2.0), (8.0, 2.0), (8.0, 8.0), (2.0, 8.0)]),
        9.0,
    );
    let high = swept(
        &polygon(&[(20.0, 2.0), (26.0, 2.0), (26.0, 8.0), (20.0, 8.0)]),
        12.0,
    );

    let body = boolean(&plate, &low, BooleanOperation::Union).unwrap();
    let body = boolean(&body, &high, BooleanOperation::Union).unwrap();
    let tops = [
        face_facing(&body, Vector3::Z, Point3::new(5.0, 5.0, 9.0)),
        face_facing(&body, Vector3::Z, Point3::new(23.0, 5.0, 12.0)),
    ];

    let result = replaced(&body, &tops, &plane((0.0, 0.0, 15.0), Vector3::Z));

    check("result", &result, 30.0 * 10.0 * 5.0 + 2.0 * 36.0 * 10.0);
}

#[test]
fn a_bevel_replaced_by_a_plane_of_its_own_body_takes_the_square_corner() {
    let block = bevelled_block();
    let side = face_facing(&block, Vector3::X, Point3::new(10.0, 4.0, 5.0));
    let bevel = face_facing(
        &block,
        Vector3::new(1.0, 1.0, 0.0).normalize(),
        Point3::new(9.0, 9.0, 5.0),
    );

    let merged = replaced(&block, &[bevel], &plane((0.0, 10.0, 0.0), Vector3::Y));
    let widened = replaced(&block, &[side], &plane((12.0, 0.0, 0.0), Vector3::X));

    check("merged", &merged, 100.0 * 10.0);

    assert_eq!(merged.faces().count(), 6);
    assert_eq!(merged.edges().count(), 12);

    check("widened", &widened, (120.0 - 8.0) * 10.0);
}

#[test]
fn refusals_name_the_face_that_cannot_be_replaced() {
    let block = cuboid(Vector3::splat(10.0));
    let top = block_top(&block);
    let drum = cylinder(5.0, 10.0);
    let round = drum
        .faces()
        .find(|(_, face)| matches!(face.surface(), Surface::Cylinder(_)))
        .map(|(id, _)| id)
        .unwrap();

    let nothing = replace_faces(&block, &[], &plane((0.0, 0.0, 5.0), Vector3::Z));
    let square = replace_faces(&block, &[top], &plane((5.0, 0.0, 0.0), Vector3::X));
    let beyond = replace_faces(&block, &[top], &plane((0.0, 0.0, -2.0), Vector3::Z));
    let flat = replace_faces(&block, &[top], &plane((0.0, 0.0, 0.0), Vector3::Z));
    let still = replace_faces(&block, &[top], &plane((0.0, 0.0, 10.0), Vector3::NEG_Z));
    let curved = replace_faces(&drum, &[round], &plane((0.0, 0.0, 5.0), Vector3::Z));
    let gone = replace_faces(
        &block,
        &[FaceId::from_index(999).unwrap()],
        &plane((0.0, 0.0, 5.0), Vector3::Z),
    );

    assert_eq!(nothing, Err(ReplaceError::NothingToReplace));
    assert_eq!(square, Err(ReplaceError::SquareToTarget(top)));
    assert_eq!(beyond, Err(ReplaceError::BeyondBody(top)));
    assert_eq!(flat, Err(ReplaceError::BeyondBody(top)));
    assert_eq!(still, Err(ReplaceError::AlreadyOnTarget));
    assert_eq!(curved, Err(ReplaceError::NotFlat(round)));
    assert!(matches!(gone, Err(ReplaceError::MissingFace(_))));
}

fn stepped() -> Solid {
    swept(
        &polygon(&[
            (0.0, 0.0),
            (20.0, 0.0),
            (20.0, 5.0),
            (10.0, 5.0),
            (10.0, 10.0),
            (0.0, 10.0),
        ]),
        10.0,
    )
}

#[test]
fn a_step_levelled_up_merges_the_tops_and_drops_the_riser() {
    let step = stepped();
    let lower = face_facing(&step, Vector3::Y, Point3::new(15.0, 5.0, 5.0));

    let lower_name = step.face(lower).unwrap().name();

    let result = replaced(&step, &[lower], &plane((0.0, 10.0, 0.0), Vector3::Y));

    check("result", &result, 20.0 * 10.0 * 10.0);

    assert_eq!(result.faces().count(), 6);
    assert_eq!(result.edges().count(), 12);
    assert!(result.faces().any(|(_, face)| face.name() == lower_name));
}

#[test]
fn a_step_levelled_down_merges_the_tops_and_drops_the_riser() {
    let step = stepped();
    let upper = face_facing(&step, Vector3::Y, Point3::new(5.0, 10.0, 5.0));

    let result = replaced(&step, &[upper], &plane((0.0, 5.0, 0.0), Vector3::Y));

    check("result", &result, 20.0 * 5.0 * 10.0);

    assert_eq!(result.faces().count(), 6);
    assert_eq!(result.edges().count(), 12);
}

#[test]
fn two_slopes_of_a_roof_land_as_one_flat_top() {
    let roof = swept(
        &polygon(&[
            (0.0, 0.0),
            (20.0, 0.0),
            (20.0, 10.0),
            (10.0, 14.0),
            (0.0, 10.0),
        ]),
        8.0,
    );
    let slopes = [
        face_facing(
            &roof,
            Vector3::new(4.0, 10.0, 0.0).normalize(),
            Point3::new(15.0, 12.0, 4.0),
        ),
        face_facing(
            &roof,
            Vector3::new(-4.0, 10.0, 0.0).normalize(),
            Point3::new(5.0, 12.0, 4.0),
        ),
    ];

    let result = replaced(&roof, &slopes, &plane((0.0, 12.0, 0.0), Vector3::Y));

    check("result", &result, 20.0 * 12.0 * 8.0);

    assert_eq!(result.faces().count(), 6);
    assert_eq!(result.edges().count(), 12);
}

#[test]
fn a_pocket_s_floor_levelled_with_the_top_fills_it() {
    let base = cuboid(Vector3::new(20.0, 20.0, 10.0));
    let tool = swept(
        &polygon(&[(5.0, 5.0), (15.0, 5.0), (15.0, 15.0), (5.0, 15.0)]),
        30.0,
    );
    let tool_mapped = tool
        .transformed(&RigidTransform::translation(Vector3::new(0.0, 0.0, 5.0)).unwrap())
        .unwrap();

    let pocketed = boolean(&base, &tool_mapped, BooleanOperation::Difference).unwrap();
    let floor = face_facing(&pocketed, Vector3::Z, Point3::new(10.0, 10.0, 5.0));

    let result = replaced(&pocketed, &[floor], &plane((0.0, 0.0, 10.0), Vector3::Z));

    check("result", &result, 4000.0);

    assert_eq!(result.faces().count(), 6);
    assert!(result.faces().all(|(_, face)| face.loops().len() == 1));
}

#[test]
fn a_blind_hole_s_floor_levelled_with_the_top_fills_it() {
    let base = cuboid(Vector3::new(20.0, 20.0, 10.0));
    let bore = cylinder(3.0, 30.0)
        .transformed(&RigidTransform::translation(Vector3::new(10.0, 10.0, 4.0)).unwrap())
        .unwrap();

    let holed = boolean(&base, &bore, BooleanOperation::Difference).unwrap();
    let floor = face_facing(&holed, Vector3::Z, Point3::new(10.0, 10.0, 4.0));

    let result = replaced(&holed, &[floor], &plane((0.0, 0.0, 10.0), Vector3::Z));

    check("result", &result, 4000.0);

    assert_eq!(result.faces().count(), 6);
}

#[test]
fn levelling_a_tab_in_a_notch_drops_three_risers() {
    let body = swept(
        &polygon(&[
            (0.0, 0.0),
            (30.0, 0.0),
            (30.0, 10.0),
            (20.0, 10.0),
            (20.0, 5.0),
            (10.0, 5.0),
            (10.0, 10.0),
            (0.0, 10.0),
        ]),
        10.0,
    );
    let notch = face_facing(&body, Vector3::Y, Point3::new(15.0, 5.0, 5.0));

    let result = replaced(&body, &[notch], &plane((0.0, 10.0, 0.0), Vector3::Y));

    check("result", &result, 30.0 * 10.0 * 10.0);

    assert_eq!(result.faces().count(), 6);
    assert_eq!(result.edges().count(), 12);
}

#[test]
fn a_target_beyond_the_step_above_still_leaves_the_riser_folded_and_refused() {
    let step = stepped();
    let lower = face_facing(&step, Vector3::Y, Point3::new(15.0, 5.0, 5.0));

    let past = replace_faces(&step, &[lower], &plane((0.0, 12.0, 0.0), Vector3::Y));

    assert!(past.is_err(), "{past:?}");
}

fn wall_of(solid: &Solid) -> FaceId {
    solid
        .faces()
        .find(|(_, face)| matches!(face.surface(), Surface::Cylinder(_)))
        .map(|(id, _)| id)
        .unwrap()
}

fn round_surface(radius: f64, x: f64) -> Surface {
    let frame = Plane::from_frame(Point3::new(x, 0.0, 0.0), Vector3::Z, Vector3::X).unwrap();
    crate::surface::Cylinder::new(frame, radius).unwrap().into()
}

#[test]
fn a_drum_s_wall_onto_a_coaxial_cylinder_takes_its_radius() {
    let drum = cylinder(5.0, 10.0);
    let wall = wall_of(&drum);

    let wider = replace_faces_onto_round(&drum, &[wall], &round_surface(7.0, 0.0)).unwrap();
    let narrower = replace_faces_onto_round(&drum, &[wall], &round_surface(3.0, 0.0)).unwrap();

    check("wider", &wider, PI * 49.0 * 10.0);
    check("narrower", &narrower, PI * 9.0 * 10.0);

    assert_eq!(names(&wider), names(&drum));
}

#[test]
fn a_bore_onto_a_coaxial_cylinder_takes_its_radius() {
    let base = cuboid(Vector3::new(20.0, 20.0, 10.0));
    let bore = cylinder(3.0, 30.0)
        .transformed(&RigidTransform::translation(Vector3::new(10.0, 10.0, -5.0)).unwrap())
        .unwrap();

    let plate = boolean(&base, &bore, BooleanOperation::Difference).unwrap();
    let wall = wall_of(&plate);
    let frame = Plane::from_frame(Point3::new(10.0, 10.0, 0.0), Vector3::Z, Vector3::X).unwrap();
    let target: Surface = crate::surface::Cylinder::new(frame, 5.0).unwrap().into();

    let result = replace_faces_onto_round(&plate, &[wall], &target).unwrap();

    check("result", &result, 4000.0 - PI * 25.0 * 10.0);
}

#[test]
fn a_drum_s_wall_onto_a_parallel_cylinder_of_its_radius_shifts_it() {
    let base = cuboid(Vector3::new(20.0, 20.0, 5.0));
    let boss = cylinder(3.0, 9.0)
        .transformed(&RigidTransform::translation(Vector3::new(10.0, 10.0, 0.0)).unwrap())
        .unwrap();

    let body = boolean(&base, &boss, BooleanOperation::Union).unwrap();
    let wall = wall_of(&body);
    let frame =
        Plane::from_frame(Point3::new(13.0, 10.0, 0.0), Vector3::NEG_Z, Vector3::X).unwrap();
    let target: Surface = crate::surface::Cylinder::new(frame, 3.0).unwrap().into();

    let result = replace_faces_onto_round(&body, &[wall], &target).unwrap();

    check("result", &result, 2000.0 + PI * 9.0 * 4.0);
}

fn leaning_round(radius: f64) -> Surface {
    let axis = Vector3::new(0.3, 0.0, 1.0).normalize();
    let frame = Plane::from_frame(Point3::ZERO, axis, Vector3::Y).unwrap();
    crate::surface::Cylinder::new(frame, radius).unwrap().into()
}

fn upright_round(radius: f64, x: f64, y: f64) -> Surface {
    let frame = Plane::from_frame(Point3::new(x, y, 0.0), Vector3::Z, Vector3::X).unwrap();
    crate::surface::Cylinder::new(frame, radius).unwrap().into()
}

fn bossed_plate() -> Solid {
    let base = cuboid(Vector3::new(20.0, 20.0, 5.0));
    let boss = cylinder(3.0, 9.0)
        .transformed(&RigidTransform::translation(Vector3::new(10.0, 10.0, 0.0)).unwrap())
        .unwrap();
    boolean(&base, &boss, BooleanOperation::Union).unwrap()
}

fn bored_plate() -> Solid {
    let base = cuboid(Vector3::new(20.0, 20.0, 10.0));
    let bore = cylinder(3.0, 30.0)
        .transformed(&RigidTransform::translation(Vector3::new(10.0, 10.0, -5.0)).unwrap())
        .unwrap();
    boolean(&base, &bore, BooleanOperation::Difference).unwrap()
}

fn rounded(solid: &Solid, faces: &[FaceId], target: &Surface) -> Solid {
    match replace_faces_onto_round(solid, faces, target) {
        Ok(result) => result,
        Err(error) => panic!("replacing onto the round target failed: {error}"),
    }
}

fn lies_on_round(solid: &Solid, target: &Surface) -> bool {
    let Surface::Cylinder(wanted) = target else {
        return false;
    };
    let axis = wanted.frame().normal();

    solid.faces().any(|(_, face)| match face.surface() {
        Surface::Cylinder(found) => {
            let apart = (found.frame().origin() - wanted.frame().origin()).reject_from(axis);
            found.frame().normal().cross(axis).length() < 1e-9
                && apart.length() < 1e-9
                && (found.radius() - wanted.radius()).abs() < 1e-9
        }

        _ => false,
    })
}

#[test]
fn a_drum_s_wall_onto_a_parallel_cylinder_off_its_axis_takes_its_place_and_radius() {
    let drum = cylinder(5.0, 10.0);
    let wall = wall_of(&drum);
    let target = round_surface(7.0, 3.0);

    let result = rounded(&drum, &[wall], &target);

    check("result", &result, PI * 49.0 * 10.0);

    assert_eq!(names(&result), names(&drum));
    assert!(lies_on_round(&result, &target));
}

#[test]
fn a_boss_onto_a_larger_or_smaller_parallel_cylinder_off_its_axis_moves_and_resizes() {
    let body = bossed_plate();
    let wall = wall_of(&body);
    let larger = upright_round(4.0, 12.0, 10.0);
    let smaller = upright_round(2.0, 8.0, 11.0);

    let grown = rounded(&body, &[wall], &larger);
    let shrunk = rounded(&body, &[wall], &smaller);

    check("grown", &grown, 2000.0 + PI * 16.0 * 4.0);
    check("shrunk", &shrunk, 2000.0 + PI * 4.0 * 4.0);

    assert_eq!(names(&grown), names(&body));
    assert_eq!(names(&shrunk), names(&body));
    assert_eq!(edge_names(&grown), edge_names(&body));
    assert_eq!(edge_names(&shrunk), edge_names(&body));
    assert!(lies_on_round(&grown, &larger));
    assert!(lies_on_round(&shrunk, &smaller));
}

#[test]
fn a_bore_onto_a_larger_or_smaller_parallel_cylinder_off_its_axis_moves_and_resizes() {
    let plate = bored_plate();
    let wall = wall_of(&plate);
    let larger = upright_round(4.0, 12.0, 9.0);
    let smaller = upright_round(2.0, 7.0, 10.0);

    let widened = rounded(&plate, &[wall], &larger);
    let narrowed = rounded(&plate, &[wall], &smaller);

    check("widened", &widened, 4000.0 - PI * 16.0 * 10.0);
    check("narrowed", &narrowed, 4000.0 - PI * 4.0 * 10.0);

    assert_eq!(names(&widened), names(&plate));
    assert_eq!(names(&narrowed), names(&plate));
    assert_eq!(edge_names(&widened), edge_names(&plate));
    assert!(lies_on_round(&widened, &larger));
}

#[test]
fn a_parallel_cylinder_reaching_past_the_body_is_refused_naming_a_face() {
    let bossed = bossed_plate();
    let boss = wall_of(&bossed);
    let bored = bored_plate();
    let bore = wall_of(&bored);
    let past_the_edge = upright_round(4.0, 17.0, 10.0);

    let overhanging = replace_faces_onto_round(&bossed, &[boss], &past_the_edge);
    let breaking_out = replace_faces_onto_round(&bored, &[bore], &past_the_edge);

    let named = |result: &Result<Solid, ReplaceError>| match result {
        Err(ReplaceError::Move(MoveError::Invalid { faces, .. })) => faces.clone(),
        other => panic!("not refused as invalid: {other:?}"),
    };

    assert_eq!(
        named(&overhanging),
        [face_facing(&bossed, Vector3::Z, Point3::new(5.0, 5.0, 5.0))]
    );
    assert_eq!(
        named(&breaking_out),
        [face_facing(
            &bored,
            Vector3::NEG_Z,
            Point3::new(5.0, 5.0, 0.0)
        )]
    );
}

fn frame_at(x: f64, y: f64, z: f64) -> Plane {
    Plane::from_frame(Point3::new(x, y, z), Vector3::Z, Vector3::X).unwrap()
}

fn placed(solid: Solid, x: f64, y: f64, z: f64) -> Solid {
    solid
        .transformed(&RigidTransform::translation(Vector3::new(x, y, z)).unwrap())
        .unwrap()
}

fn plate_with(feature: Solid, height: f64, operation: BooleanOperation) -> Solid {
    boolean(
        &cuboid(Vector3::new(20.0, 20.0, height)),
        &feature,
        operation,
    )
    .unwrap()
}

fn round_face(solid: &Solid, kind: fn(&Surface) -> bool) -> FaceId {
    solid
        .faces()
        .find(|(_, face)| kind(face.surface()))
        .map(|(id, _)| id)
        .unwrap()
}

fn is_cone(surface: &Surface) -> bool {
    matches!(surface, Surface::Cone(_))
}

fn is_sphere(surface: &Surface) -> bool {
    matches!(surface, Surface::Sphere(_))
}

fn is_torus(surface: &Surface) -> bool {
    matches!(surface, Surface::Torus(_))
}

fn frustum_volume(height: f64, bottom: f64, top: f64) -> f64 {
    PI * height / 3.0 * (bottom * bottom + bottom * top + top * top)
}

fn sphere_cap(radius: f64, height: f64) -> f64 {
    PI * height * height * (3.0 * radius - height) / 3.0
}

fn torus_above(major: f64, minor: f64, centre_below: f64) -> f64 {
    let segment = minor * minor * (centre_below / minor).acos_libm()
        - centre_below * (minor * minor - centre_below * centre_below).sqrt();
    2.0 * PI * major * segment
}

fn round_check(name: &str, result: &Solid, before: &Solid, target: &Surface, expected: f64) {
    check(name, result, expected);

    assert_eq!(result.find_crossing(), Ok(CrossingCheck::Clear), "{name}");
    assert_eq!(names(result), names(before), "{name}");
    assert_eq!(edge_names(result), edge_names(before), "{name}");
    assert!(
        result
            .faces()
            .any(|(id, _)| face_lies_on(result, id, target)),
        "{name}: no face lies on the target"
    );
}

fn face_lies_on(solid: &Solid, face: FaceId, target: &Surface) -> bool {
    let definition = solid.face(face).unwrap();
    let points: Vec<Point3> = loop_edges(solid, face)
        .into_iter()
        .filter_map(|edge| solid.edge(edge))
        .flat_map(|edge| {
            edge.interval()
                .split(8)
                .map(|parameter| edge.curve().point(parameter))
                .collect::<Vec<_>>()
        })
        .collect();

    std::mem::discriminant(definition.surface()) == std::mem::discriminant(target)
        && !points.is_empty()
        && points.iter().all(|point| {
            let on = target.point_at(target.project(*point, None));
            on.distance(*point) < 1e-7
        })
}

fn tapered_cone(x: f64, y: f64, z: f64, radius: f64) -> Surface {
    let half_angle = (-2.0_f64).atan2_libm(9.0);
    crate::surface::Cone::new(frame_at(x, y, z), radius, half_angle)
        .unwrap()
        .into()
}

#[test]
fn a_tapered_boss_onto_a_cone_of_its_angle_beside_its_axis_moves_and_resizes() {
    let body = plate_with(
        placed(frustum(4.0, 2.0, 9.0), 10.0, 10.0, 0.0),
        5.0,
        BooleanOperation::Union,
    );
    let side = round_face(&body, is_cone);
    let slope = 2.0 / 9.0;
    let at = |radius: f64, z: f64| radius - slope * z;

    for (x, y, z, radius) in [
        (12.0, 10.0, 0.0, 4.0),
        (8.0, 11.0, 0.0, 4.5),
        (11.0, 9.0, 1.0, 3.5),
        (13.0, 12.0, -2.0, 3.6),
    ] {
        let target = tapered_cone(x, y, z, radius);
        let name = format!("cone at ({x}, {y}, {z}) of {radius}");

        let result = rounded(&body, &[side], &target);

        let expected = 2000.0 + frustum_volume(4.0, at(radius, 5.0 - z), at(radius, 9.0 - z));

        round_check(&name, &result, &body, &target, expected);
    }
}

#[test]
fn a_tapered_bore_onto_a_cone_of_its_angle_beside_its_axis_moves_and_resizes() {
    let tool = placed(frustum(4.0, 2.0, 9.0), 10.0, 10.0, -1.0);
    let plate = plate_with(tool, 5.0, BooleanOperation::Difference);
    let side = round_face(&plate, is_cone);
    let slope = 2.0 / 9.0;
    let at = |radius: f64, z: f64| radius - slope * z;

    for (x, y, z, radius) in [(12.0, 10.0, -1.0, 4.0), (9.0, 8.0, -2.0, 4.5)] {
        let target = tapered_cone(x, y, z, radius);
        let name = format!("bore at ({x}, {y}, {z}) of {radius}");

        let result = rounded(&plate, &[side], &target);

        let expected = 2000.0 - frustum_volume(5.0, at(radius, -z), at(radius, 5.0 - z));

        round_check(&name, &result, &plate, &target, expected);
    }
}

fn ball(x: f64, y: f64, z: f64, radius: f64) -> Surface {
    crate::surface::Sphere::new(frame_at(x, y, z), radius)
        .unwrap()
        .into()
}

#[test]
fn a_dome_onto_a_sphere_of_another_centre_moves_and_resizes() {
    let body = plate_with(
        placed(sphere(3.0), 10.0, 10.0, 5.0),
        5.0,
        BooleanOperation::Union,
    );
    let dome = round_face(&body, is_sphere);

    for (x, y, z, radius) in [
        (12.0, 9.0, 5.0, 4.0),
        (8.0, 10.0, 5.0, 2.0),
        (11.0, 10.0, 4.0, 3.0),
        (10.0, 12.0, 6.0, 2.5),
    ] {
        let target = ball(x, y, z, radius);
        let name = format!("dome at ({x}, {y}, {z}) of {radius}");

        let result = rounded(&body, &[dome], &target);

        let expected = 2000.0 + sphere_cap(radius, radius + z - 5.0);

        round_check(&name, &result, &body, &target, expected);
    }
}

#[test]
fn a_dimple_onto_a_sphere_of_another_centre_moves_and_resizes() {
    let plate = plate_with(
        placed(sphere(3.0), 10.0, 10.0, 5.0),
        5.0,
        BooleanOperation::Difference,
    );
    let dimple = round_face(&plate, is_sphere);

    for (x, y, z, radius) in [(12.0, 10.0, 5.0, 4.0), (9.0, 11.0, 6.0, 2.5)] {
        let target = ball(x, y, z, radius);
        let name = format!("dimple at ({x}, {y}, {z}) of {radius}");

        let result = rounded(&plate, &[dimple], &target);

        let expected = 2000.0 - sphere_cap(radius, radius - z + 5.0);

        round_check(&name, &result, &plate, &target, expected);
    }
}

fn ring(x: f64, y: f64, z: f64, major: f64, minor: f64) -> Surface {
    crate::surface::Torus::new(frame_at(x, y, z), major, minor)
        .unwrap()
        .into()
}

#[test]
fn a_ring_onto_a_torus_of_its_ring_on_a_parallel_axis_moves_and_takes_its_tube() {
    let body = plate_with(
        placed(torus(4.0, 1.5), 10.0, 10.0, 5.0),
        5.0,
        BooleanOperation::Union,
    );
    let tube = round_face(&body, is_torus);

    for (x, y, z, minor) in [
        (11.0, 9.0, 5.0, 2.0),
        (9.0, 10.0, 5.0, 1.0),
        (11.0, 10.0, 4.5, 1.5),
        (10.0, 11.0, 5.5, 1.2),
    ] {
        let target = ring(x, y, z, 4.0, minor);
        let name = format!("ring at ({x}, {y}, {z}) of {minor}");

        let result = rounded(&body, &[tube], &target);

        let expected = 2000.0 + torus_above(4.0, minor, 5.0 - z);

        round_check(&name, &result, &body, &target, expected);
    }
}

struct Shifting<'a> {
    kind: &'static str,
    solid: &'a Solid,
    face: FaceId,
    target_at: fn(f64) -> Surface,
    widest: f64,
    raised: f64,
}

#[test]
fn round_faces_shifted_across_stay_valid_until_they_pass_the_body_s_edge() {
    let domed = plate_with(
        placed(sphere(3.0), 10.0, 10.0, 5.0),
        5.0,
        BooleanOperation::Union,
    );
    let dome = round_face(&domed, is_sphere);
    let ringed = plate_with(
        placed(torus(4.0, 1.5), 10.0, 10.0, 5.0),
        5.0,
        BooleanOperation::Union,
    );
    let tube = round_face(&ringed, is_torus);
    let tapered = plate_with(
        placed(frustum(4.0, 2.0, 9.0), 10.0, 10.0, 0.0),
        5.0,
        BooleanOperation::Union,
    );
    let side = round_face(&tapered, is_cone);
    let foot = 4.0 - 10.0 / 9.0;

    let cases = [
        Shifting {
            kind: "dome",
            solid: &domed,
            face: dome,
            target_at: |x| ball(x, 10.0, 5.0, 3.0),
            widest: 3.0,
            raised: sphere_cap(3.0, 3.0),
        },
        Shifting {
            kind: "ring",
            solid: &ringed,
            face: tube,
            target_at: |x| ring(x, 10.0, 5.0, 4.0, 1.5),
            widest: 5.5,
            raised: torus_above(4.0, 1.5, 0.0),
        },
        Shifting {
            kind: "cone",
            solid: &tapered,
            face: side,
            target_at: |x| tapered_cone(x, 10.0, 0.0, 4.0),
            widest: foot,
            raised: frustum_volume(4.0, foot, 2.0),
        },
    ];

    for Shifting {
        kind,
        solid,
        face,
        target_at,
        widest,
        raised,
    } in cases
    {
        for shift in [-8.5, -6.5, -4.25, -1.5, 1.5, 3.5, 4.25, 6.5, 7.5, 8.5] {
            let target = target_at(10.0 + shift);
            let name = format!("{kind} shifted by {shift}");
            let clears = shift.abs() + widest < 9.9;

            let result = replace_faces_onto_round(solid, &[face], &target);

            match result {
                Ok(result) if clears => {
                    round_check(&name, &result, solid, &target, 2000.0 + raised);
                }

                Err(ReplaceError::Move(MoveError::Invalid { faces, .. })) if !clears => {
                    assert_eq!(faces.len(), 1, "{name}");
                }

                other => panic!("{name}: {:?}", other.map(|_| "a body")),
            }
        }
    }
}

#[test]
fn round_faces_shifting_unlike_each_other_are_refused() {
    let twice = plate_with(
        placed(sphere(2.0), 15.0, 10.0, 5.0),
        5.0,
        BooleanOperation::Union,
    );
    let twice = boolean(
        &twice,
        &placed(sphere(2.0), 5.0, 10.0, 5.0),
        BooleanOperation::Union,
    )
    .unwrap();
    let domes: Vec<FaceId> = twice
        .faces()
        .filter(|(_, face)| is_sphere(face.surface()))
        .map(|(id, _)| id)
        .collect();

    assert_eq!(domes.len(), 2);
    assert!(matches!(
        replace_faces_onto_round(&twice, &domes, &ball(10.0, 10.0, 5.0, 2.0)),
        Err(ReplaceError::ShiftsUnlike(_))
    ));
}

fn sloped_cone(frame: Plane, radius: f64, slope: f64) -> Surface {
    crate::surface::Cone::new(frame, radius, slope.atan_libm())
        .unwrap()
        .into()
}

fn tapered_plate() -> Solid {
    plate_with(
        placed(frustum(4.0, 2.0, 9.0), 10.0, 10.0, 0.0),
        5.0,
        BooleanOperation::Union,
    )
}

#[test]
fn a_boss_onto_a_coaxial_cone_tapers_to_its_angle() {
    let body = bossed_plate();
    let wall = wall_of(&body);
    let downward =
        Plane::from_frame(Point3::new(10.0, 10.0, 9.0), Vector3::NEG_Z, Vector3::X).unwrap();

    for (name, target, foot, top) in [
        (
            "narrowing",
            sloped_cone(frame_at(10.0, 10.0, 5.0), 3.5, -0.25),
            3.5,
            2.5,
        ),
        (
            "widening",
            sloped_cone(frame_at(10.0, 10.0, 5.0), 2.5, 0.2),
            2.5,
            3.3,
        ),
        ("facing down", sloped_cone(downward, 2.5, 0.25), 3.5, 2.5),
        (
            "through its own radius",
            sloped_cone(frame_at(10.0, 10.0, 7.0), 3.0, 0.3),
            2.4,
            3.6,
        ),
    ] {
        let result = rounded(&body, &[wall], &target);

        round_check(
            name,
            &result,
            &body,
            &target,
            2000.0 + frustum_volume(4.0, foot, top),
        );
    }
}

#[test]
fn a_bore_onto_a_coaxial_cone_tapers_to_its_angle() {
    let plate = bored_plate();
    let wall = wall_of(&plate);

    for (name, target, bottom, top) in [
        (
            "widening up",
            sloped_cone(frame_at(10.0, 10.0, 0.0), 2.5, 0.1),
            2.5,
            3.5,
        ),
        (
            "narrowing up",
            sloped_cone(frame_at(10.0, 10.0, 0.0), 4.0, -0.15),
            4.0,
            2.5,
        ),
    ] {
        let result = rounded(&plate, &[wall], &target);

        round_check(
            name,
            &result,
            &plate,
            &target,
            4000.0 - frustum_volume(10.0, bottom, top),
        );
    }
}

#[test]
fn round_faces_tapered_across_a_range_of_angles_stay_valid_or_are_refused() {
    let bossed = bossed_plate();
    let boss = wall_of(&bossed);
    let bored = bored_plate();
    let bore = wall_of(&bored);

    for slope in [-0.8, -0.7, -0.5, -0.3, -0.1, 0.1, 0.3, 0.6, 1.0] {
        let target = sloped_cone(frame_at(10.0, 10.0, 5.0), 3.0, slope);
        let name = format!("boss at a slope of {slope}");
        let top = 3.0 + 4.0 * slope;

        let result = replace_faces_onto_round(&bossed, &[boss], &target);

        match result {
            Ok(result) if top > 0.0 => {
                round_check(
                    &name,
                    &result,
                    &bossed,
                    &target,
                    2000.0 + frustum_volume(4.0, 3.0, top),
                );
            }

            Err(ReplaceError::PastApex(face)) if top <= 0.0 => assert_eq!(face, boss),
            other => panic!("{name}: {:?}", other.map(|_| "a body")),
        }
    }

    for slope in [-0.35, -0.25, -0.1, 0.1, 0.4, 0.6, 0.8] {
        let target = sloped_cone(frame_at(10.0, 10.0, 0.0), 3.0, slope);
        let name = format!("bore at a slope of {slope}");
        let (bottom, top) = (3.0, 3.0 + 10.0 * slope);

        let result = replace_faces_onto_round(&bored, &[bore], &target);

        match result {
            Ok(result) if top > 0.0 && top < 10.0 => {
                round_check(
                    &name,
                    &result,
                    &bored,
                    &target,
                    4000.0 - frustum_volume(10.0, bottom, top),
                );
            }

            Err(ReplaceError::PastApex(face)) if top <= 0.0 => assert_eq!(face, bore),
            Err(ReplaceError::Move(_)) if top >= 10.0 => {}
            other => panic!("{name}: {:?}", other.map(|_| "a body")),
        }
    }
}

#[test]
fn a_tapered_boss_onto_a_coaxial_cylinder_or_cone_of_another_angle_takes_its_angle() {
    let body = tapered_plate();
    let side = round_face(&body, is_cone);
    let square = upright_round(2.5, 10.0, 10.0);
    let gentler = sloped_cone(frame_at(10.0, 10.0, 5.0), 3.0, -0.1);
    let steeper = sloped_cone(frame_at(10.0, 10.0, 5.0), 3.2, -0.3);

    let stood = rounded(&body, &[side], &square);
    let eased = rounded(&body, &[side], &gentler);
    let sharpened = rounded(&body, &[side], &steeper);

    round_check("square", &stood, &body, &square, 2000.0 + PI * 6.25 * 4.0);
    round_check(
        "gentler",
        &eased,
        &body,
        &gentler,
        2000.0 + frustum_volume(4.0, 3.0, 2.6),
    );
    round_check(
        "steeper",
        &sharpened,
        &body,
        &steeper,
        2000.0 + frustum_volume(4.0, 3.2, 2.0),
    );
}

fn tapered_bored_plate() -> Solid {
    plate_with(
        placed(frustum(4.0, 2.0, 9.0), 10.0, 10.0, -1.0),
        5.0,
        BooleanOperation::Difference,
    )
}

#[test]
fn a_boss_onto_a_cone_beside_its_axis_moves_and_tapers_to_its_angle() {
    let body = bossed_plate();
    let wall = wall_of(&body);

    for (name, target, foot, top) in [
        (
            "narrowing aside",
            sloped_cone(frame_at(12.0, 10.0, 5.0), 3.5, -0.25),
            3.5,
            2.5,
        ),
        (
            "widening aside",
            sloped_cone(frame_at(8.0, 11.5, 5.0), 2.5, 0.2),
            2.5,
            3.3,
        ),
        (
            "anchored above",
            sloped_cone(frame_at(9.0, 10.0, 7.0), 3.0, 0.3),
            2.4,
            3.6,
        ),
    ] {
        let result = rounded(&body, &[wall], &target);

        round_check(
            name,
            &result,
            &body,
            &target,
            2000.0 + frustum_volume(4.0, foot, top),
        );
    }
}

#[test]
fn a_bore_onto_a_cone_beside_its_axis_moves_and_tapers_to_its_angle() {
    let plate = bored_plate();
    let wall = wall_of(&plate);

    for (name, target, bottom, top) in [
        (
            "widening up aside",
            sloped_cone(frame_at(11.0, 9.0, 0.0), 2.5, 0.1),
            2.5,
            3.5,
        ),
        (
            "narrowing up aside",
            sloped_cone(frame_at(8.5, 10.0, 0.0), 4.0, -0.15),
            4.0,
            2.5,
        ),
    ] {
        let result = rounded(&plate, &[wall], &target);

        round_check(
            name,
            &result,
            &plate,
            &target,
            4000.0 - frustum_volume(10.0, bottom, top),
        );
    }
}

#[test]
fn a_tapered_boss_onto_a_cylinder_or_cone_of_another_angle_beside_its_axis_takes_both() {
    let body = tapered_plate();
    let side = round_face(&body, is_cone);
    let square = upright_round(2.5, 11.0, 9.0);
    let steeper = sloped_cone(frame_at(11.0, 10.0, 5.0), 3.0, -0.4);
    let gentler = sloped_cone(frame_at(8.0, 10.0, 5.0), 2.5, -0.1);

    let stood = rounded(&body, &[side], &square);
    let sharpened = rounded(&body, &[side], &steeper);
    let eased = rounded(&body, &[side], &gentler);

    round_check("square", &stood, &body, &square, 2000.0 + PI * 6.25 * 4.0);
    round_check(
        "steeper",
        &sharpened,
        &body,
        &steeper,
        2000.0 + frustum_volume(4.0, 3.0, 1.4),
    );
    round_check(
        "gentler",
        &eased,
        &body,
        &gentler,
        2000.0 + frustum_volume(4.0, 2.5, 2.1),
    );
}

#[test]
fn a_tapered_bore_onto_a_cylinder_or_cone_of_another_angle_beside_its_axis_takes_both() {
    let plate = tapered_bored_plate();
    let side = round_face(&plate, is_cone);
    let square = upright_round(3.0, 9.0, 11.0);
    let gentler = sloped_cone(frame_at(11.5, 10.0, 0.0), 3.5, -0.1);

    let stood = rounded(&plate, &[side], &square);
    let eased = rounded(&plate, &[side], &gentler);

    round_check("square", &stood, &plate, &square, 2000.0 - PI * 9.0 * 5.0);
    round_check(
        "gentler",
        &eased,
        &plate,
        &gentler,
        2000.0 - frustum_volume(5.0, 3.5, 3.0),
    );
}

#[test]
fn round_faces_shifted_and_tapered_at_once_stay_valid_or_are_refused() {
    let bossed = bossed_plate();
    let boss = wall_of(&bossed);
    let bored = bored_plate();
    let bore = wall_of(&bored);
    let shifts = [-6.25, -4.0, -1.5, 2.5, 5.25, 7.5];

    for slope in [-0.8, -0.5, -0.25, 0.1, 0.3, 0.6] {
        for shift in shifts {
            let target = sloped_cone(frame_at(10.0 + shift, 10.0, 5.0), 3.0, slope);
            let name = format!("boss at a slope of {slope} shifted by {shift}");
            let top = 3.0 + 4.0 * slope;
            let clears = shift.abs() + 3.0 < 9.9;

            let result = replace_faces_onto_round(&bossed, &[boss], &target);

            match result {
                Ok(result) if top > 0.0 && clears => {
                    round_check(
                        &name,
                        &result,
                        &bossed,
                        &target,
                        2000.0 + frustum_volume(4.0, 3.0, top),
                    );
                }

                Err(ReplaceError::PastApex(face)) if top <= 0.0 => assert_eq!(face, boss),
                Err(ReplaceError::Move(_)) if !clears => {}
                other => panic!("{name}: {:?}", other.map(|_| "a body")),
            }
        }
    }

    for slope in [-0.35, -0.2, -0.1, 0.1, 0.25] {
        for shift in shifts {
            let target = sloped_cone(frame_at(10.0 + shift, 10.0, 0.0), 3.0, slope);
            let name = format!("bore at a slope of {slope} shifted by {shift}");
            let top = 3.0 + 10.0 * slope;
            let clears = shift.abs() + top.max(3.0) < 9.9;

            let result = replace_faces_onto_round(&bored, &[bore], &target);

            match result {
                Ok(result) if top > 0.0 && clears => {
                    round_check(
                        &name,
                        &result,
                        &bored,
                        &target,
                        4000.0 - frustum_volume(10.0, 3.0, top),
                    );
                }

                Err(ReplaceError::PastApex(face)) if top <= 0.0 => assert_eq!(face, bore),
                Err(ReplaceError::Move(_)) if !clears => {}
                other => panic!("{name}: {:?}", other.map(|_| "a body")),
            }
        }
    }
}

#[test]
fn round_targets_no_shift_offset_or_taper_reaches_are_refused_by_what_differs() {
    let tapered = tapered_plate();
    let side = round_face(&tapered, is_cone);
    let leaning: Surface = crate::surface::Cone::new(
        Plane::from_frame(
            Point3::new(10.0, 10.0, 0.0),
            Vector3::new(0.2, 0.0, 1.0).normalize(),
            Vector3::Y,
        )
        .unwrap(),
        4.0,
        (-2.0_f64).atan2_libm(9.0),
    )
    .unwrap()
    .into();
    let pointed = sloped_cone(frame_at(10.0, 10.0, 5.0), 2.0, -1.0);
    let flaring = sloped_cone(frame_at(10.0, 10.0, 5.0), 2.0, 0.15);
    let ringed = plate_with(
        placed(torus(4.0, 1.5), 10.0, 10.0, 5.0),
        5.0,
        BooleanOperation::Union,
    );
    let tube = round_face(&ringed, is_torus);
    let bossed = bossed_plate();
    let boss = wall_of(&bossed);

    assert_eq!(
        replace_faces_onto_round(&tapered, &[side], &leaning),
        Err(ReplaceError::NotParallel(side))
    );
    assert_eq!(
        replace_faces_onto_round(&tapered, &[side], &pointed),
        Err(ReplaceError::PastApex(side))
    );
    assert_eq!(
        replace_faces_onto_round(&tapered, &[side], &flaring),
        Err(ReplaceError::OpensOtherWay(side))
    );
    assert_eq!(
        replace_faces_onto_round(&ringed, &[tube], &ring(10.0, 10.0, 5.0, 5.0, 1.5)),
        Err(ReplaceError::OtherRing(tube))
    );
    assert_eq!(
        replace_faces_onto_round(&bossed, &[boss], &ball(10.0, 10.0, 5.0, 3.0)),
        Err(ReplaceError::OtherKind(boss))
    );
    assert_eq!(
        replace_faces_onto_round(&ringed, &[tube], &tapered_cone(10.0, 10.0, 0.0, 4.0)),
        Err(ReplaceError::OtherKind(tube))
    );
}

#[test]
fn round_targets_refuse_what_no_motion_can_hold() {
    let drum = cylinder(5.0, 10.0);
    let wall = wall_of(&drum);
    let top = face_facing(&drum, Vector3::Z, Point3::new(0.0, 0.0, 10.0));

    assert_eq!(
        replace_faces_onto_round(&drum, &[wall], &leaning_round(5.0)),
        Err(ReplaceError::NotParallel(wall))
    );
    assert_eq!(
        replace_faces_onto_round(&drum, &[top], &round_surface(7.0, 0.0)),
        Err(ReplaceError::FlatOntoRound(top))
    );
    assert_eq!(
        replace_faces_onto_round(&drum, &[wall], &round_surface(5.0, 0.0)),
        Err(ReplaceError::AlreadyOnTarget)
    );
}

#[test]
fn the_body_of_a_levelled_step_can_be_blended_along_its_joined_edges() {
    let step = stepped();
    let lower = face_facing(&step, Vector3::Y, Point3::new(15.0, 5.0, 5.0));

    let level = replaced(&step, &[lower], &plane((0.0, 10.0, 0.0), Vector3::Y));
    let joined_edge = level
        .edges()
        .find(|(_, edge)| {
            let middle = edge.curve().point(edge.interval().middle());
            (middle.y - 10.0).abs() < 1e-9
                && (middle.z - 10.0).abs() < 1e-9
                && (middle.x - 10.0).abs() < 1e-9
        })
        .map(|(id, _)| id)
        .unwrap();

    let rounded = blend(
        &level,
        &[joined_edge],
        BlendShape::Fillet { radius: 1.0 },
        9,
    )
    .unwrap();

    assert_eq!(rounded.faces().count(), 7);
}

#[test]
fn replacing_can_be_cancelled() {
    let block = cuboid(Vector3::splat(10.0));
    let top = block_top(&block);
    let target = plane((0.0, 0.0, 14.0), Vector3::new(0.1, 0.0, 1.0));

    let step = stepped();
    let lower = face_facing(&step, Vector3::Y, Point3::new(15.0, 5.0, 5.0));
    let level = plane((0.0, 10.0, 0.0), Vector3::Y);
    let drum = cylinder(5.0, 10.0);
    let wall = wall_of(&drum);
    let wider = round_surface(7.0, 0.0);
    let aside = round_surface(7.0, 3.0);
    let bossed = bossed_plate();
    let boss = wall_of(&bossed);
    let tapered_aside = sloped_cone(frame_at(12.0, 10.0, 5.0), 3.5, -0.25);

    assert_cancelled_anywhere(
        "replace",
        || replace_faces(&block, &[top], &target),
        |error| matches!(error, ReplaceError::Move(MoveError::Cancelled(_))),
    );
    assert_cancelled_anywhere(
        "level",
        || replace_faces(&step, &[lower], &level),
        |error| matches!(error, ReplaceError::Move(MoveError::Cancelled(_))),
    );
    assert_cancelled_anywhere(
        "round",
        || replace_faces_onto_round(&drum, &[wall], &wider),
        |error| matches!(error, ReplaceError::Move(MoveError::Cancelled(_))),
    );
    assert_cancelled_anywhere(
        "aside",
        || replace_faces_onto_round(&drum, &[wall], &aside),
        |error| matches!(error, ReplaceError::Move(MoveError::Cancelled(_))),
    );
    assert_cancelled_anywhere(
        "tapered aside",
        || replace_faces_onto_round(&bossed, &[boss], &tapered_aside),
        |error| matches!(error, ReplaceError::Move(MoveError::Cancelled(_))),
    );
}
