use std::f64::consts::FRAC_PI_3;

use caditor_geometry::{Plane, Point3, RigidTransform, Vector3};

use super::{
    collapse::coedge_faces,
    pinch_tests::{gable_outline, inset_roof, moved, prism},
    tests::{check, face_facing, runs_through, volume, walls_lie_at_the_thickness},
    *,
};
use crate::{fixtures::cuboid, topology::Face};

const RIDGE: Point3 = Point3::new(5.0, 5.0, 9.0);

fn unite(parts: &[Solid]) -> Solid {
    let (first, rest) = parts.split_first().unwrap();

    rest.iter().fold(first.clone(), |sum, part| {
        boolean(&sum, part, BooleanOperation::Union).unwrap()
    })
}

fn above(solid: &Solid, floor: f64) -> Solid {
    let slab = moved(
        cuboid(Vector3::new(40.0, 40.0, 20.0)),
        Vector3::new(-15.0, -15.0, floor),
    );
    boolean(solid, &slab, BooleanOperation::Intersection).unwrap()
}

fn roof_normal(shoulder: f64, ridge: f64, leaning: f64) -> Vector3 {
    Vector3::new(leaning * (ridge - shoulder), 0.0, 5.0).normalize()
}

fn outward(solid: &Solid, face: FaceId) -> Vector3 {
    let face = solid.face(face).unwrap();
    let Surface::Plane(plane) = face.surface() else {
        panic!("the roofs are flat")
    };
    plane.frame().normal() * face.sense().sign()
}

fn collapsing_between(solid: &Solid, error: &ShellError, normals: [Vector3; 2]) -> bool {
    let ShellError::EdgeCollapses(edge) = error else {
        return false;
    };
    let faces: Vec<Vector3> = coedge_faces(solid, *edge)
        .into_iter()
        .map(|face| outward(solid, face))
        .collect();
    normals
        .iter()
        .all(|normal| faces.iter().any(|face| face.dot(*normal) > 1.0 - 1e-9))
}

struct Star {
    shoulders: [f64; 3],
}

impl Star {
    fn turn(index: usize) -> RigidTransform {
        let angle = [0.0, FRAC_PI_3, -FRAC_PI_3][index];
        RigidTransform::rotation_about(Point3::new(5.0, 5.0, 0.0), Vector3::Z, angle).unwrap()
    }

    fn gables(&self, thickness: f64) -> Solid {
        let parts: Vec<Solid> = self
            .shoulders
            .iter()
            .enumerate()
            .map(|(index, shoulder)| {
                let roof = inset_roof(*shoulder, 9.0, thickness);
                let length = 20.0 - 2.0 * thickness;

                moved(
                    prism(
                        Plane::XZ,
                        &gable_outline(0.0, roof),
                        length,
                        2 + index as u64,
                    ),
                    Vector3::new(0.0, 15.0 - thickness, 0.0),
                )
                .transformed(&Self::turn(index))
                .unwrap()
            })
            .collect();
        unite(&parts)
    }

    fn roof(&self, index: usize, leaning: f64) -> Vector3 {
        Self::turn(index).apply_vector(roof_normal(self.shoulders[index], 9.0, leaning))
    }
}

#[test]
fn three_gables_crossing_at_one_point_shell_as_the_union_of_their_hollows() {
    let star = Star {
        shoulders: [6.0, 5.0, 4.0],
    };
    let body = star.gables(0.0);
    let floor = face_facing(&body, Vector3::NEG_Z, Point3::ZERO);

    assert!(
        body.vertices()
            .any(|(_, vertex)| vertex.point().distance(RIDGE) < 1e-9),
        "the three ridges cross at one point"
    );

    for thickness in [0.3, 0.5, 1.0, 1.5, 2.0, 2.5, 2.9] {
        for opened in [true, false] {
            let name = format!("thickness {thickness}, floor opened {opened}");
            let open: &[FaceId] = if opened { &[floor] } else { &[] };

            let result = match shell(&body, open, thickness, 70) {
                Ok(result) => result,
                Err(error) => panic!("{name}: {error}"),
            };

            let cavity = if opened {
                star.gables(thickness)
            } else {
                above(&star.gables(thickness), thickness)
            };

            check(&name, &result, volume(&body) - volume(&cavity));
            walls_lie_at_the_thickness(&body, &result, open, thickness);

            assert_eq!(result.find_crossing(), Ok(CrossingCheck::Clear), "{name}");

            let [_, highest, _] = inset_roof(6.0, 9.0, thickness);
            let on_ridge = |y: f64| Point3::new(highest.0, y, highest.1);

            assert!(
                runs_through(&result, [on_ridge(3.0), on_ridge(7.0)]),
                "{name}: the ridge of the gentlest roofs, highest inside, runs on through the crossing"
            );
        }
    }

    let error = shell(&body, &[floor], 3.0, 70).unwrap_err();

    assert!(
        collapsing_between(&body, &error, [star.roof(1, 1.0), star.roof(2, 1.0)]),
        "the valley between the two steeper gables shrinks to nothing: {error:?}"
    );
}

struct Tee {
    main: (f64, f64),
    cross: (f64, f64),
}

impl Tee {
    fn gables(&self, base: f64, thickness: f64) -> Solid {
        let (main_shoulder, main_ridge) = self.main;
        let (cross_shoulder, cross_ridge) = self.cross;

        let main = moved(
            prism(
                Plane::XZ,
                &gable_outline(base, inset_roof(main_shoulder, main_ridge, thickness)),
                20.0 - 2.0 * thickness,
                2,
            ),
            Vector3::new(0.0, 15.0 - thickness, 0.0),
        );
        let cross = moved(
            prism(
                Plane::YZ,
                &gable_outline(base, inset_roof(cross_shoulder, cross_ridge, thickness)),
                12.0 - 2.0 * thickness,
                3,
            ),
            Vector3::new(3.0 + thickness, 0.0, 0.0),
        );
        unite(&[main, cross])
    }

    fn shells(&self, thicknesses: &[f64]) -> Solid {
        let body = self.gables(0.0, 0.0);
        let floor = face_facing(&body, Vector3::NEG_Z, Point3::ZERO);

        for thickness in thicknesses {
            for opened in [true, false] {
                let name = format!(
                    "{:?}, thickness {thickness}, floor opened {opened}",
                    self.cross
                );
                let open: &[FaceId] = if opened { &[floor] } else { &[] };

                let result = match shell(&body, open, *thickness, 70) {
                    Ok(result) => result,
                    Err(error) => panic!("{name}: {error}"),
                };

                let base = if opened { 0.0 } else { *thickness };
                let cavity = self.gables(base, *thickness);

                check(&name, &result, volume(&body) - volume(&cavity));
                walls_lie_at_the_thickness(&body, &result, open, *thickness);

                assert_eq!(result.find_crossing(), Ok(CrossingCheck::Clear), "{name}");
            }
        }
        body
    }
}

#[test]
fn a_cross_gable_ending_just_past_the_main_ridge_at_its_height_keeps_its_stub_as_an_island() {
    let tee = Tee {
        main: (6.0, 9.0),
        cross: (5.0, 9.0),
    };
    let thicknesses = [0.3, 0.5, 1.0, 1.5, 1.65];

    let body = tee.shells(&thicknesses);

    let back_roof = face_facing(&body, roof_normal(6.0, 9.0, -1.0), RIDGE);
    let wall_name = FaceName::shell(70, body.face(back_roof).unwrap().name());

    assert!(
        body.vertices()
            .any(|(_, vertex)| vertex.point().distance(RIDGE) < 1e-9),
        "the stub's ridge meets the main ridge"
    );

    for thickness in thicknesses {
        let result = shell(&body, &[], thickness, 70).unwrap();

        let walls: Vec<&Face> = result
            .faces()
            .filter(|(_, face)| face.name() == wall_name)
            .map(|(_, face)| face)
            .collect();

        assert_eq!(walls.len(), 1, "thickness {thickness}");
        assert_eq!(
            walls[0].loops().len(),
            2,
            "thickness {thickness}: the stub stands clear of the main ridge inside, an island on the roof behind it"
        );

        let [_, ridge, _] = inset_roof(6.0, 9.0, thickness);
        let on_ridge = |y: f64| Point3::new(ridge.0, y, ridge.1);

        assert!(
            runs_through(&result, [on_ridge(3.0), on_ridge(7.0)]),
            "thickness {thickness}: the main ridge runs on through the crossing"
        );
    }

    let back = roof_normal(6.0, 9.0, -1.0);
    let stub_roofs = [1.0, -1.0].map(|side| Vector3::new(0.0, 4.0 * side, 5.0).normalize());

    for thickness in [1.7, 2.0, 3.0] {
        let error = shell(&body, &[], thickness, 70).unwrap_err();

        assert!(
            stub_roofs.iter().any(|stub_roof| collapsing_between(
                &body,
                &error,
                [back, *stub_roof]
            )),
            "thickness {thickness}: the stub sinks under the main roof inside: {error:?}"
        );
    }
}

#[test]
fn a_cross_gable_ending_past_the_main_ridge_and_above_it_shells_where_its_walls_pass_the_main_roofs()
 {
    let tee = Tee {
        main: (6.0, 9.0),
        cross: (5.0, 9.2),
    };

    tee.shells(&[0.3, 0.5, 1.0, 1.5, 1.8]);
}

#[test]
fn a_cross_gable_ending_inside_the_main_roof_below_its_ridge_runs_on_through_it_once_higher_inside()
{
    let tee = Tee {
        main: (5.0, 9.0),
        cross: (6.0, 8.9),
    };
    let thicknesses = [0.3, 0.5, 0.9, 1.0, 1.3, 1.5, 1.8, 1.99];

    let body = tee.shells(&thicknesses);

    let back_roof = face_facing(&body, roof_normal(5.0, 9.0, -1.0), RIDGE);
    let front_roof = face_facing(&body, roof_normal(5.0, 9.0, 1.0), RIDGE);

    let [back_name, front_name] =
        [back_roof, front_roof].map(|face| FaceName::shell(70, body.face(face).unwrap().name()));

    assert_eq!(
        body.face(back_roof).unwrap().loops().len(),
        2,
        "the cross gable's end pokes out of the back roof, a hole in it"
    );

    for thickness in thicknesses {
        let result = shell(&body, &[], thickness, 70).unwrap();

        let walls = |name: FaceName| -> Vec<&Face> {
            result
                .faces()
                .filter(|(_, face)| face.name() == name)
                .map(|(_, face)| face)
                .collect()
        };
        let (back, front) = (walls(back_name), walls(front_name));

        let [_, main_ridge, _] = inset_roof(5.0, 9.0, thickness);
        let [_, cross_ridge, _] = inset_roof(6.0, 8.9, thickness);

        let crossed_over = cross_ridge.1 > main_ridge.1;

        assert_eq!(crossed_over, thickness > 0.5, "thickness {thickness}");
        assert_eq!(
            back.len(),
            1,
            "thickness {thickness}: the back roof's wall is one face"
        );
        assert_eq!(
            back[0].loops().len(),
            if crossed_over { 1 } else { 2 },
            "thickness {thickness}: the hole opens into the notch once the cross ridge passes over the main one"
        );
        assert_eq!(
            front.len(),
            if crossed_over { 2 } else { 1 },
            "thickness {thickness}: the front roof is parted by the cross ridge running on"
        );

        let ridge_through = if crossed_over {
            let on_ridge = |x: f64| Point3::new(x, cross_ridge.0, cross_ridge.1);
            [on_ridge(4.0 + thickness / 2.0), on_ridge(6.0)]
        } else {
            let on_ridge = |y: f64| Point3::new(main_ridge.0, y, main_ridge.1);
            [on_ridge(3.0), on_ridge(7.0)]
        };

        assert!(
            runs_through(&result, ridge_through),
            "thickness {thickness}: the ridge higher inside runs on through the crossing"
        );
    }
}

#[test]
fn a_cross_gable_ending_inside_the_main_roof_below_its_ridge_never_shells_into_crossing_walls() {
    let tee = Tee {
        main: (5.0, 9.0),
        cross: (6.0, 8.9),
    };
    let body = tee.gables(0.0, 0.0);
    let floor = face_facing(&body, Vector3::NEG_Z, Point3::ZERO);
    let thicknesses = (1..=30)
        .map(|step| f64::from(step) / 10.0)
        .chain([1.95, 1.99, 2.01]);

    for thickness in thicknesses {
        for opened in [true, false] {
            let name = format!("thickness {thickness}, floor opened {opened}");
            let open: &[FaceId] = if opened { &[floor] } else { &[] };

            match shell(&body, open, thickness, 70) {
                Ok(result) => {
                    assert_eq!(result.validate(), Ok(()), "{name}");
                    assert_eq!(result.find_crossing(), Ok(CrossingCheck::Clear), "{name}");
                    assert!(thickness < 2.0, "{name}: shelled past the bridged range");
                }

                Err(error) => assert!(
                    thickness >= 2.0
                        && matches!(
                            error,
                            ShellError::Walls { .. } | ShellError::EdgeCollapses(_)
                        ),
                    "{name}: {error:?}"
                ),
            }
        }
    }
}
