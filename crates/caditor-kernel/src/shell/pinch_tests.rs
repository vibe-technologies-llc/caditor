use caditor_geometry::{Plane, Point2, Point3, RigidTransform, Vector3};

use super::{
    tests::{
        check, face_facing, height_at, lowered, meeting, polygon, runs_through, volume,
        walls_lie_at_the_thickness,
    },
    *,
};
use crate::{
    build::{LinearExtent, extrude},
    fixtures::cuboid,
    profile::{Profile, Selection},
};

pub(super) fn prism(plane: Plane, outline: &[(f64, f64)], length: f64, entity: u64) -> Solid {
    let regions = Profile::new(&polygon(outline))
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

pub(super) fn moved(solid: Solid, offset: Vector3) -> Solid {
    solid
        .transformed(&RigidTransform::translation(offset).unwrap())
        .unwrap()
}

fn combined(first: &Solid, second: &Solid, operation: BooleanOperation) -> Solid {
    boolean(first, second, operation).unwrap()
}

pub(super) fn gable_outline(base: f64, [left, ridge, right]: [(f64, f64); 3]) -> Vec<(f64, f64)> {
    vec![(left.0, base), (right.0, base), right, ridge, left]
}

pub(super) fn inset_roof(shoulder: f64, ridge: f64, thickness: f64) -> [(f64, f64); 3] {
    let (left, right) = (
        lowered((0.0, shoulder), (5.0, ridge), thickness),
        lowered((5.0, ridge), (10.0, shoulder), thickness),
    );

    let top = meeting(left, right);
    let (near, far) = (thickness, 10.0 - thickness);
    [
        (near, height_at(left, near)),
        (top.x, top.y),
        (far, height_at(right, far)),
    ]
}

struct Crossing {
    along_y: (f64, f64),
    along_x: (f64, f64),
}

impl Crossing {
    fn gables(&self, base: f64, roofs: [[(f64, f64); 3]; 2], inset: f64) -> Solid {
        let [along_y, along_x] = roofs;
        let length = 20.0 - 2.0 * inset;

        combined(
            &moved(
                prism(Plane::XZ, &gable_outline(base, along_y), length, 2),
                Vector3::new(0.0, 15.0 - inset, 0.0),
            ),
            &moved(
                prism(Plane::YZ, &gable_outline(base, along_x), length, 3),
                Vector3::new(inset - 5.0, 0.0, 0.0),
            ),
            BooleanOperation::Union,
        )
    }

    fn roofs(&self, thickness: f64) -> [[(f64, f64); 3]; 2] {
        let roof = |(shoulder, ridge): (f64, f64)| inset_roof(shoulder, ridge, thickness);
        [roof(self.along_y), roof(self.along_x)]
    }
}

#[test]
fn crossing_gables_whose_ridges_almost_meet_swap_them_inside_where_the_walls_cross_over() {
    let crossing = Crossing {
        along_y: (5.0, 9.0),
        along_x: (6.0, 8.9),
    };
    let body = crossing.gables(0.0, crossing.roofs(0.0), 0.0);
    let floor = face_facing(&body, Vector3::NEG_Z, Point3::ZERO);
    let higher_roof = face_facing(
        &body,
        Vector3::new(-0.8, 0.0, 1.0).normalize(),
        Point3::new(5.0, 5.0, 9.0),
    );

    let roof_name = FaceName::shell(70, body.face(higher_roof).unwrap().name());

    for thickness in [0.5, 1.0, 2.0, 3.0] {
        for opened in [true, false] {
            let name = format!("thickness {thickness}, floor opened {opened}");
            let open: &[FaceId] = if opened { &[floor] } else { &[] };

            let result = match shell(&body, open, thickness, 70) {
                Ok(result) => result,
                Err(error) => panic!("{name}: {error}"),
            };

            let base = if opened { 0.0 } else { thickness };
            let roofs = crossing.roofs(thickness);

            let cavity = crossing.gables(base, roofs, thickness);

            check(&name, &result, volume(&body) - volume(&cavity));
            walls_lie_at_the_thickness(&body, &result, open, thickness);

            assert_eq!(result.find_crossing(), Ok(CrossingCheck::Clear), "{name}");

            let [[_, along_y, _], [_, along_x, _]] = roofs;

            let crossed_over = along_x.1 > along_y.1;
            let ridge_through = if crossed_over {
                [
                    Point3::new(3.0, 5.0, along_x.1),
                    Point3::new(7.0, 5.0, along_x.1),
                ]
            } else {
                [
                    Point3::new(5.0, 3.0, along_y.1),
                    Point3::new(5.0, 7.0, along_y.1),
                ]
            };

            assert_eq!(crossed_over, thickness > 0.5, "{name}");
            assert!(
                runs_through(&result, ridge_through),
                "{name}: the ridge higher inside runs on through the crossing"
            );

            let roof_walls = result
                .faces()
                .filter(|(_, face)| face.name() == roof_name)
                .count();

            assert_eq!(
                roof_walls,
                if crossed_over { 2 } else { 1 },
                "{name}: the roof whose ridge sinks below the other is parted by it"
            );
        }
    }
}

fn widened([left, apex, right]: [(f64, f64); 3], thickness: f64) -> Vec<(f64, f64)> {
    let (left, right) = (
        lowered(left, apex, thickness),
        lowered(apex, right, thickness),
    );
    let at_height = |[a, b]: [Point2; 2], z: f64| a.x + (b.x - a.x) * (z - a.y) / (b.y - a.y);

    let bottom = meeting(left, right);
    let top = 12.0;
    vec![
        (at_height(left, top), top),
        (bottom.x, bottom.y),
        (at_height(right, top), top),
    ]
}

const ALONG_X: [(f64, f64); 3] = [(7.0, 11.0), (10.0, 7.0), (13.0, 11.0)];
const ALONG_Y: [(f64, f64); 3] = [(8.0, 11.0), (10.0, 7.2), (12.0, 11.0)];

fn grooved(block: Solid, along_x: &[(f64, f64)], along_y: &[(f64, f64)]) -> Solid {
    let first = moved(
        prism(Plane::YZ, along_x, 22.0, 2),
        Vector3::new(-1.0, 0.0, 0.0),
    );
    let second = moved(
        prism(Plane::XZ, along_y, 22.0, 3),
        Vector3::new(0.0, 21.0, 0.0),
    );
    combined(
        &combined(&block, &first, BooleanOperation::Difference),
        &second,
        BooleanOperation::Difference,
    )
}

#[test]
fn grooves_crossing_at_slightly_different_depths_shell_open_and_closed() {
    let body = grooved(cuboid(Vector3::new(20.0, 20.0, 10.0)), &ALONG_X, &ALONG_Y);
    let floor = face_facing(&body, Vector3::NEG_Z, Point3::ZERO);

    for (thickness, cavities) in [(0.5, 1), (1.0, 1), (2.0, 1), (2.5, 2), (3.0, 4)] {
        for opened in [true, false] {
            let name = format!("thickness {thickness}, floor opened {opened}");
            let open: &[FaceId] = if opened { &[floor] } else { &[] };

            let result = match shell(&body, open, thickness, 70) {
                Ok(result) => result,
                Err(error) => panic!("{name}: {error}"),
            };

            let base = if opened { 0.0 } else { thickness };
            let inner_block = moved(
                cuboid(Vector3::new(
                    20.0 - 2.0 * thickness,
                    20.0 - 2.0 * thickness,
                    10.0 - thickness - base,
                )),
                Vector3::new(thickness, thickness, base),
            );
            let cavity = grooved(
                inner_block,
                &widened(ALONG_X, thickness),
                &widened(ALONG_Y, thickness),
            );

            check(&name, &result, volume(&body) - volume(&cavity));
            walls_lie_at_the_thickness(&body, &result, open, thickness);

            assert_eq!(result.find_crossing(), Ok(CrossingCheck::Clear), "{name}");

            if !opened {
                assert_eq!(
                    result.void_shells().unwrap().len(),
                    cavities,
                    "{name}: the grooves' walls divide the cavity where they reach the floor's"
                );
            }
        }
    }
}

#[test]
fn walls_passing_each_other_where_they_cannot_be_rebuilt_are_named() {
    let ridge_runs_on = moved(
        prism(
            Plane::XZ,
            &gable_outline(0.0, [(0.0, 5.0), (5.0, 9.0), (10.0, 5.0)]),
            20.0,
            2,
        ),
        Vector3::new(0.0, 15.0, 0.0),
    );
    let ridge_ends = moved(
        prism(
            Plane::YZ,
            &gable_outline(0.0, [(0.0, 6.0), (5.0, 8.9), (10.0, 6.0)]),
            12.0,
            3,
        ),
        Vector3::new(3.0, 0.0, 0.0),
    );

    let tee = combined(&ridge_runs_on, &ridge_ends, BooleanOperation::Union);
    let roof = |leaning: f64| {
        face_facing(
            &tee,
            Vector3::new(leaning, 0.0, 1.0).normalize(),
            Point3::new(5.0, 5.0, 9.0),
        )
    };

    let error = shell(&tee, &[], 2.1, 70).unwrap_err();

    let ShellError::Walls { faces, .. } = &error else {
        panic!("refused as {error:?}");
    };

    assert!(faces.len() <= NAMED_WALL_FACES, "{faces:?}");

    for face in [roof(-0.8), roof(0.8)] {
        assert!(
            faces.contains(&face),
            "the roofs whose ridge the walls pass are named: {faces:?}"
        );
    }
}
