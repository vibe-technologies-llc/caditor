use std::f64::consts::PI;

use caditor_geometry::{Maths, Plane, Point3, RigidTransform, Vector3};

use super::{
    tests::{fillet, polygon, run},
    *,
};
use crate::{
    boolean::{BooleanOperation, boolean},
    build::{LinearExtent, extrude_tapered},
    fixtures::cuboid,
    measure::mass_properties_tessellating,
    naming::FaceOrigin,
    profile::{Profile, Selection},
    test_support::assert_watertight,
};

const EARLIER: f64 = 2.0;
const HEIGHT: f64 = 20.0;
const PLATE: f64 = 10.0;
const BLOCK: f64 = 30.0;
const SPACING: f64 = 0.02;
const BISECTIONS: usize = 26;
const PROJECTIONS: usize = 400;
const SETTLED: f64 = 1e-10;
const VOLUME_TOLERANCE: f64 = 0.02;
const FOLD_SAMPLES: usize = 16;
const FOLDED_AT_MOST: f64 = 20.0;

fn tapered_box(angle: f64, (x, y, z): (f64, f64, f64), height: f64) -> Solid {
    let regions = Profile::new(&polygon(&[
        (0.0, 0.0),
        (40.0, 0.0),
        (40.0, 30.0),
        (0.0, 30.0),
    ]))
    .unwrap()
    .select(&Selection::EvenDepth)
    .unwrap();
    extrude_tapered(
        &Plane::XY,
        &regions,
        LinearExtent::one_side(height).unwrap(),
        angle.to_radians(),
        1,
    )
    .unwrap()
    .transformed(&RigidTransform::translation(Vector3::new(x, y, z)).unwrap())
    .unwrap()
}

fn level_edges(body: &Solid, height: f64, inside: Option<(f64, f64)>) -> Vec<EdgeId> {
    body.edges()
        .filter(|(_, edge)| {
            let start = edge.curve().point(edge.interval().start());
            let end = edge.curve().point(edge.interval().end());
            let middle = edge.curve().point(edge.interval().middle());

            let level = (start.z - height).abs() < 1e-6 && (end.z - height).abs() < 1e-6;
            let within = inside.is_none_or(|(low, high)| {
                [middle.x, middle.y]
                    .iter()
                    .all(|at| *at > low && *at < high)
            });
            level && within
        })
        .map(|(id, _)| id)
        .collect()
}

fn rising_edges(body: &Solid, (low, high): (f64, f64)) -> Vec<EdgeId> {
    body.edges()
        .filter(|(_, edge)| {
            let start = edge.curve().point(edge.interval().start());
            let end = edge.curve().point(edge.interval().end());

            let (bottom, top) = (start.z.min(end.z), start.z.max(end.z));
            matches!(edge.curve(), Curve::Line(_))
                && top - bottom > 5.0
                && bottom > low - 1e-6
                && top < high + 1e-6
        })
        .map(|(id, _)| id)
        .collect()
}

fn top_rounded(angle: f64) -> Solid {
    let body = tapered_box(angle, (0.0, 0.0, 0.0), HEIGHT);
    let top = level_edges(&body, HEIGHT, None);
    run(&body, &top, fillet(EARLIER))
}

fn bossed(angle: f64) -> Solid {
    let plate = cuboid(Vector3::new(60.0, 50.0, PLATE));
    let boss = tapered_box(angle, (10.0, 10.0, PLATE), HEIGHT);

    boolean(&plate, &boss, BooleanOperation::Union).unwrap()
}

fn foot_rounded(angle: f64) -> Solid {
    let bossed = bossed(angle);
    let foot = level_edges(&bossed, PLATE, Some((5.0, 55.0)));
    run(&bossed, &foot, fillet(EARLIER))
}

fn floor_rounded(angle: f64) -> Solid {
    let block = cuboid(Vector3::new(60.0, 50.0, BLOCK));
    let cavity = tapered_box(angle, (10.0, 10.0, PLATE), BLOCK);

    let pocketed = boolean(&block, &cavity, BooleanOperation::Difference).unwrap();
    let floor = level_edges(&pocketed, PLATE, None);
    run(&pocketed, &floor, fillet(EARLIER))
}

fn volume(solid: &Solid) -> f64 {
    mass_properties_tessellating(solid, &solid.default_tolerance())
        .unwrap()
        .properties
        .volume
}

fn made_by(solid: &Solid, face: FaceId, feature: u64) -> bool {
    solid.face(face).and_then(|face| face.origin()) == Some(FaceOrigin::Fillet { feature })
}

fn rolled_faces(solid: &Solid) -> usize {
    solid
        .faces()
        .filter(|(id, face)| {
            made_by(solid, *id, 60) && matches!(face.surface(), Surface::BSpline(_))
        })
        .count()
}

fn creases_between_fillets(solid: &Solid) -> Vec<EdgeId> {
    solid
        .edges()
        .map(|(id, _)| id)
        .filter(|edge| {
            let faces = face_set(solid, *edge);
            let rounded = faces
                .iter()
                .all(|face| made_by(solid, *face, 60) || made_by(solid, *face, 50));
            rounded && !meets_smoothly(solid, *edge)
        })
        .collect()
}

fn creased_feet(solid: &Solid) -> Vec<EdgeId> {
    solid
        .edges()
        .map(|(id, _)| id)
        .filter(|edge| {
            let faces = face_set(solid, *edge);
            let on_a_side = faces.iter().any(|face| {
                solid.face(*face).is_some_and(|face| {
                    face.origin()
                        .is_none_or(|origin| !origin.features().contains(&60))
                        && matches!(face.surface(), Surface::Plane(plane)
                            if plane.frame().normal().z.abs() < 0.5)
                })
            });
            let beside_the_upright = faces.iter().any(|face| made_by(solid, *face, 60));
            on_a_side && beside_the_upright && !meets_smoothly(solid, *edge)
        })
        .collect()
}

fn assert_rolled(name: &str, before_volume: f64, after: &Solid, after_volume: f64) {
    assert_eq!(after.validate(), Ok(()), "{name}");

    assert_watertight(name, &after.tessellate(&after.default_tolerance()).unwrap());

    assert_eq!(rolled_faces(after), 4, "{name}");
    assert_eq!(creases_between_fillets(after), Vec::new(), "{name}");
    assert_eq!(creased_feet(after), Vec::new(), "{name}");
    assert_eq!(
        after.find_crossing(),
        Ok(crate::CrossingCheck::Clear),
        "{name}"
    );
    assert!(after_volume != before_volume, "{name}");
}

#[derive(Clone, Copy)]
struct Half {
    normal: Vector3,
    offset: f64,
}

impl Half {
    fn over(&self, point: Point3) -> f64 {
        self.normal.dot(point) - self.offset
    }

    fn sunk(&self, depth: f64) -> Self {
        Self {
            normal: self.normal,
            offset: self.offset - depth,
        }
    }
}

struct Rounded {
    side: Half,
    cap: Half,
    radius: f64,
}

impl Rounded {
    fn nearest_in_core(&self, point: Point3) -> Point3 {
        let (side, cap) = (self.side.sunk(self.radius), self.cap.sunk(self.radius));

        let (over_side, over_cap) = (side.over(point), cap.over(point));

        if over_side <= 0.0 && over_cap <= 0.0 {
            return point;
        }

        let on_side = point - side.normal * over_side;

        if over_side > 0.0 && cap.over(on_side) <= 0.0 {
            return on_side;
        }

        let on_cap = point - cap.normal * over_cap;

        if over_cap > 0.0 && side.over(on_cap) <= 0.0 {
            return on_cap;
        }

        let between = side.normal.dot(cap.normal);
        let determinant = 1.0 - between * between;

        let along_side = (over_side - between * over_cap) / determinant;
        let along_cap = (over_cap - between * over_side) / determinant;
        point - side.normal * along_side - cap.normal * along_cap
    }

    fn holds(&self, point: Point3) -> bool {
        point.distance(self.nearest_in_core(point)) <= self.radius
    }

    fn nearest_in_eroded(&self, point: Point3, by: f64) -> Point3 {
        let core = self.nearest_in_core(point);
        let reach = self.radius - by;
        let away = point - core;
        let length = away.length();

        if length <= reach {
            point
        } else {
            core + away * (reach / length)
        }
    }
}

struct Corner {
    sides: [Rounded; 2],
    out: Vector3,
    across: Vector3,
}

impl Corner {
    fn of(solid: &Solid, edge: EdgeId, cap: Half, region_is_material: bool) -> Self {
        let definition = solid.edge(edge).unwrap();
        let middle = definition.curve().point(definition.interval().middle());
        let faces = edge_faces(solid, edge);

        let sides = [0, 1].map(|index| {
            let (face, _) = faces[index];
            let outward = face_normal(solid, face, middle).unwrap();
            let normal = if region_is_material {
                outward
            } else {
                -outward
            };
            Rounded {
                side: Half {
                    normal,
                    offset: normal.dot(middle),
                },
                cap,
                radius: EARLIER,
            }
        });
        let sum = sides[0].side.normal + sides[1].side.normal;
        let out = Vector3::new(sum.x, sum.y, 0.0).normalize();
        Self {
            sides,
            out,
            across: Vector3::Z.cross(out),
        }
    }

    fn edge_at(&self, height: f64) -> Point3 {
        let [first, second] = &self.sides;

        let (a, b) = (first.side.normal, second.side.normal);

        let right = [
            first.side.offset - a.z * height,
            second.side.offset - b.z * height,
        ];
        let determinant = a.x * b.y - a.y * b.x;
        Point3::new(
            (right[0] * b.y - right[1] * a.y) / determinant,
            (a.x * right[1] - b.x * right[0]) / determinant,
            height,
        )
    }

    fn holds(&self, point: Point3) -> bool {
        self.sides.iter().all(|side| side.holds(point))
    }

    fn reached_by_ball(&self, point: Point3, radius: f64) -> bool {
        let mut nearest = point;
        let mut fixes = [Vector3::ZERO; 2];

        for _ in 0..PROJECTIONS {
            let before = nearest;

            for (side, fix) in self.sides.iter().zip(&mut fixes) {
                let moved = side.nearest_in_eroded(nearest + *fix, radius);

                *fix = nearest + *fix - moved;
                nearest = moved;
            }

            if nearest.distance(before) <= SETTLED {
                break;
            }
        }
        nearest.distance(point) <= radius
    }

    fn farthest(&self, from: Point3, reach: f64, holds: impl Fn(Point3) -> bool) -> f64 {
        let (mut inside, mut outside) = (0.0, reach);

        for _ in 0..BISECTIONS {
            let middle = 0.5 * (inside + outside);

            if holds(from + self.out * middle) {
                inside = middle;
            } else {
                outside = middle;
            }
        }
        0.5 * (inside + outside)
    }

    fn is_symmetric(&self) -> bool {
        (self.sides[0].side.normal.z - self.sides[1].side.normal.z).abs() <= 1e-12
            && (self.sides[0].cap.normal - self.sides[1].cap.normal).length() <= 1e-12
            && (self.sides[0].cap.offset - self.sides[1].cap.offset).abs() <= 1e-12
    }

    fn opened(&self, radius: f64, (low, high): (f64, f64)) -> f64 {
        let reach = 3.0 * EARLIER;
        let width = EARLIER + radius;
        let cells = |length: f64| {
            let count = (length / SPACING).ceil() as usize;
            (count, length / count as f64)
        };

        let symmetric = self.is_symmetric();
        let (levels, rise) = cells(high - low);
        let (rows, step, start, weight) = if symmetric {
            let (half, step) = cells(width);
            (half, step, 0.0, 2.0)
        } else {
            let (rows, step) = cells(2.0 * width);
            (rows, step, -width, 1.0)
        };

        let mut removed = 0.0;

        for level in 0..levels {
            let height = low + (level as f64 + 0.5) * rise;
            let corner = self.edge_at(height);

            for row in 0..rows {
                let sideways = start + (row as f64 + 0.5) * step;
                let from = corner + self.across * sideways - self.out * reach;
                let held = self.farthest(from, 2.0 * reach, |point| self.holds(point));

                if self.reached_by_ball(from + self.out * held, radius) {
                    continue;
                }

                let reached =
                    self.farthest(from, held, |point| self.reached_by_ball(point, radius));

                removed += weight * (held - reached) * rise * step;
            }
        }
        removed
    }

    fn spandrel_slice(&self, radius: f64) -> f64 {
        let [first, second] = &self.sides;

        let turn = first.side.normal.angle_between(second.side.normal);
        let along = first.side.normal.cross(second.side.normal).normalize();
        let inner = PI - turn;

        let section = radius * radius * (1.0 / (0.5 * inner).tan_libm() - 0.5 * turn);
        section / along.z.abs()
    }
}

fn box_corner(solid: &Solid, upright: EdgeId) -> Corner {
    let top = Half {
        normal: Vector3::Z,
        offset: HEIGHT,
    };
    Corner::of(solid, upright, top, true)
}

fn pocket_corner(solid: &Solid, upright: EdgeId) -> Corner {
    let floor = Half {
        normal: -Vector3::Z,
        offset: -PLATE,
    };
    Corner::of(solid, upright, floor, false)
}

fn assert_opened(name: &str, found: f64, expected: f64) {
    assert!(
        (found - expected).abs() <= VOLUME_TOLERANCE,
        "{name}: changed by {found} where the ball's opening changes {expected}"
    );
}

type Leanings<'a> = &'a [(f64, &'a [f64])];

#[test]
fn the_steeply_widening_uprights_of_a_tapered_box_roll_on_between_its_top_fillets() {
    assert_box_uprights_roll(&[(-24.0, &[1.0]), (-15.0, &[0.5, 1.9])]);
}

#[test]
fn the_slightly_widening_uprights_of_a_tapered_box_roll_on_between_its_top_fillets() {
    assert_box_uprights_roll(&[(-4.0, &[1.0]), (-1.0, &[0.5, 1.9])]);
}

#[test]
fn the_slightly_narrowing_uprights_of_a_tapered_box_roll_on_between_its_top_fillets() {
    assert_box_uprights_roll(&[(1.0, &[1.0]), (4.0, &[0.5, 1.9])]);
}

#[test]
fn the_steeply_narrowing_uprights_of_a_tapered_box_roll_on_between_its_top_fillets() {
    assert_box_uprights_roll(&[(15.0, &[1.0]), (28.0, &[1.0])]);
}

fn assert_box_uprights_roll(leanings: Leanings<'_>) {
    for &(angle, sizes) in leanings {
        let topped = top_rounded(angle);
        let before = volume(&topped);

        let uprights = rising_edges(&topped, (0.0, HEIGHT));
        let corner = box_corner(&topped, uprights[0]);

        for size in sizes {
            let name = format!("{angle} degrees, {size} mm fillet");
            let filleted = blend(&topped, &uprights, fillet(*size), 60).unwrap();
            let after = volume(&filleted);

            let low = HEIGHT - 3.0 * EARLIER - 2.0 * size;
            let expected =
                4.0 * (corner.opened(*size, (low, HEIGHT)) + low * corner.spandrel_slice(*size));

            assert_eq!(uprights.len(), 4, "{name}");

            assert_rolled(&name, before, &filleted, after);
            assert_opened(&name, before - after, expected);
        }
    }
}

#[test]
fn the_steeply_widening_corners_of_a_tapered_pocket_roll_on_between_its_floor_fills() {
    assert_pocket_corners_roll(&[(-24.0, &[1.0]), (-15.0, &[1.0])]);
}

#[test]
fn the_slightly_widening_corners_of_a_tapered_pocket_roll_on_between_its_floor_fills() {
    assert_pocket_corners_roll(&[(-4.0, &[0.5, 1.9]), (-1.0, &[1.0])]);
}

#[test]
fn the_slightly_narrowing_corners_of_a_tapered_pocket_roll_on_between_its_floor_fills() {
    assert_pocket_corners_roll(&[(1.0, &[0.5, 1.9]), (4.0, &[1.0])]);
}

#[test]
fn the_steeply_narrowing_corners_of_a_tapered_pocket_roll_on_between_its_floor_fills() {
    assert_pocket_corners_roll(&[(15.0, &[0.5, 1.9]), (24.0, &[1.0])]);
}

fn assert_pocket_corners_roll(leanings: Leanings<'_>) {
    for &(angle, sizes) in leanings {
        let floored = floor_rounded(angle);
        let before = volume(&floored);

        let corners = rising_edges(&floored, (PLATE, BLOCK));
        let corner = pocket_corner(&floored, corners[0]);

        for size in sizes {
            let name = format!("{angle} degrees, {size} mm fillet");
            let filleted = blend(&floored, &corners, fillet(*size), 60).unwrap();
            let after = volume(&filleted);

            let high = PLATE + 3.0 * EARLIER + 2.0 * size;
            let expected = 4.0
                * (corner.opened(*size, (PLATE, high))
                    + (BLOCK - high) * corner.spandrel_slice(*size));

            assert_eq!(corners.len(), 4, "{name}");

            assert_rolled(&name, before, &filleted, after);
            assert_opened(&name, after - before, expected);
        }
    }
}

fn upright_span(solid: &Solid, upright: EdgeId) -> (f64, f64) {
    let edge = solid.edge(upright).unwrap();
    let (start, end) = (
        edge.curve().point(edge.interval().start()).z,
        edge.curve().point(edge.interval().end()).z,
    );
    (start.min(end), start.max(end))
}

#[test]
fn the_overhanging_uprights_of_a_tapered_boss_roll_down_between_its_foot_fills() {
    assert_boss_uprights_roll_down(&[(-15.0, &[0.5, 3.0]), (-4.0, &[1.5])]);
}

#[test]
fn the_slightly_narrowing_uprights_of_a_tapered_boss_roll_down_between_its_foot_fills() {
    assert_boss_uprights_roll_down(&[(1.0, &[0.5, 3.0]), (8.0, &[1.5])]);
}

#[test]
fn the_steeply_narrowing_uprights_of_a_tapered_boss_roll_down_between_its_foot_fills() {
    assert_boss_uprights_roll_down(&[(30.0, &[0.5, 3.0])]);
}

fn assert_boss_uprights_roll_down(leanings: Leanings<'_>) {
    for &(angle, sizes) in leanings {
        let footed = foot_rounded(angle);
        let before = volume(&footed);

        let uprights = rising_edges(&footed, (PLATE, PLATE + HEIGHT));
        let corner = box_corner(&footed, uprights[0]);
        let (bottom, top) = upright_span(&footed, uprights[0]);

        for size in sizes {
            let name = format!("{angle} degrees, {size} mm fillet");
            let filleted = blend(&footed, &uprights, fillet(*size), 60).unwrap();
            let after = volume(&filleted);

            let slice = 4.0 * corner.spandrel_slice(*size);
            let straight = slice * (top - bottom);
            let down_to_the_plate = slice * (top - PLATE);
            let removed = before - after;

            assert_eq!(uprights.len(), 4, "{name}");

            assert_rolled(&name, before, &filleted, after);

            assert!(
                removed > straight && removed < down_to_the_plate,
                "{name}: removed {removed}, the straight uprights alone {straight}, down to the \
                 plate {down_to_the_plate}"
            );
        }
    }
}

#[test]
fn past_the_rolled_range_a_leaning_upright_keeps_the_crease_or_is_refused_in_words() {
    let widening = top_rounded(-28.0);
    let larger = top_rounded(4.0);
    let thin_walled = floor_rounded(-26.0);

    let widening_uprights = rising_edges(&widening, (0.0, HEIGHT));
    let larger_uprights = rising_edges(&larger, (0.0, HEIGHT));
    let thin_corners = rising_edges(&thin_walled, (PLATE, BLOCK));

    let creased = blend(&widening, &widening_uprights, fillet(1.0), 60).unwrap();
    let above_the_top = blend(&larger, &larger_uprights, fillet(2.5), 60).unwrap();
    let thinner = blend(&thin_walled, &thin_corners, fillet(0.25), 60).unwrap();
    let refused = blend(&thin_walled, &thin_corners, fillet(1.0), 60);

    for (name, solid) in [
        ("widening", &creased),
        ("larger", &above_the_top),
        ("thinner", &thinner),
    ] {
        assert_eq!(solid.validate(), Ok(()), "{name}");
        assert_eq!(
            solid.find_crossing(),
            Ok(crate::CrossingCheck::Clear),
            "{name}"
        );
    }

    assert_eq!(rolled_faces(&creased), 0);
    assert_eq!(creases_between_fillets(&creased).len(), 12);
    assert_eq!(rolled_faces(&above_the_top), 0);
    assert_eq!(creases_between_fillets(&above_the_top).len(), 12);
    assert_eq!(rolled_faces(&thinner), 4);
    assert_eq!(creases_between_fillets(&thinner), Vec::new());

    let Err(BlendError::UnsupportedEnd {
        vertex: Some(at_the_floor),
        ..
    }) = refused
    else {
        panic!("{refused:?}");
    };

    assert!(thin_walled.vertex(at_the_floor).unwrap().point().z < PLATE + EARLIER);
}

fn chamfered_by(solid: &Solid, face: FaceId, feature: u64) -> bool {
    solid.face(face).and_then(|face| face.origin()) == Some(FaceOrigin::Chamfer { feature })
}

fn run_down_faces(solid: &Solid) -> usize {
    solid
        .faces()
        .filter(|(id, face)| {
            chamfered_by(solid, *id, 60) && matches!(face.surface(), Surface::BSpline(_))
        })
        .count()
}

fn steepest_fold_down_the_chamfers(solid: &Solid) -> f64 {
    solid
        .edges()
        .filter(|(id, _)| {
            let faces = face_set(solid, *id);
            let running_down = faces.iter().any(|face| {
                solid
                    .face(*face)
                    .is_some_and(|face| matches!(face.surface(), Surface::BSpline(_)))
            });
            faces.len() == 2
                && running_down
                && faces.iter().all(|face| chamfered_by(solid, *face, 60))
        })
        .flat_map(|(id, edge)| {
            let faces: Vec<FaceId> = face_set(solid, id).into_iter().collect();
            (1..FOLD_SAMPLES).map(move |step| {
                let at = edge
                    .curve()
                    .point(edge.interval().at(step as f64 / FOLD_SAMPLES as f64));
                face_normal(solid, faces[0], at)
                    .unwrap()
                    .angle_between(face_normal(solid, faces[1], at).unwrap())
                    .to_degrees()
            })
        })
        .fold(0.0, f64::max)
}

fn bevel_slice(corner: &Corner, size: f64) -> f64 {
    let [first, second] = &corner.sides;

    let turn = first.side.normal.angle_between(second.side.normal);
    let along = first.side.normal.cross(second.side.normal).normalize();
    0.5 * size * size * turn.sin_libm() / along.z.abs()
}

#[test]
fn the_overhanging_uprights_of_a_tapered_boss_run_their_chamfers_down_between_its_foot_fills() {
    assert_boss_chamfers_run_down(&[(-20.0, &[0.5, 3.0]), (-15.0, &[1.5]), (-4.0, &[1.5])]);
}

#[test]
fn the_narrowing_uprights_of_a_tapered_boss_run_their_chamfers_down_between_its_foot_fills() {
    assert_boss_chamfers_run_down(&[(1.0, &[0.5, 3.0]), (8.0, &[1.5]), (30.0, &[0.5, 3.0])]);
}

fn assert_boss_chamfers_run_down(leanings: Leanings<'_>) {
    for &(angle, sizes) in leanings {
        let footed = foot_rounded(angle);
        let before = volume(&footed);

        let uprights = rising_edges(&footed, (PLATE, PLATE + HEIGHT));
        let corner = box_corner(&footed, uprights[0]);
        let (bottom, top) = upright_span(&footed, uprights[0]);

        for size in sizes {
            let name = format!("{angle} degrees, {size} mm chamfer");
            let chamfered = blend(
                &footed,
                &uprights,
                BlendShape::Chamfer { distance: *size },
                60,
            )
            .unwrap();

            let slice = 4.0 * bevel_slice(&corner, *size);
            let straight = slice * (top - bottom);
            let down_to_the_plate = slice * (top - PLATE);
            let removed = before - volume(&chamfered);

            assert_eq!(uprights.len(), 4, "{name}");
            assert_eq!(chamfered.validate(), Ok(()), "{name}");

            assert_watertight(
                &name,
                &chamfered
                    .tessellate(&chamfered.default_tolerance())
                    .unwrap(),
            );

            assert_eq!(run_down_faces(&chamfered), 4, "{name}");
            assert!(
                steepest_fold_down_the_chamfers(&chamfered) < FOLDED_AT_MOST,
                "{name}"
            );
            assert_eq!(
                chamfered.find_crossing(),
                Ok(crate::CrossingCheck::Clear),
                "{name}"
            );
            assert!(
                removed > straight && removed < down_to_the_plate,
                "{name}: removed {removed}, the straight uprights alone {straight}, down to the \
                 plate {down_to_the_plate}"
            );
        }
    }
}

#[test]
fn past_the_run_down_range_a_chamfer_at_a_rounded_foot_is_refused_at_the_foot() {
    for (angle, size) in [(-30.0, 1.0), (-24.0, 3.0), (-20.0, 5.0)] {
        let footed = foot_rounded(angle);

        let uprights = rising_edges(&footed, (PLATE, PLATE + HEIGHT));
        let refused = blend(
            &footed,
            &uprights,
            BlendShape::Chamfer { distance: size },
            60,
        );

        let Err(BlendError::UnsupportedEnd {
            vertex: Some(at_the_foot),
            ..
        }) = refused
        else {
            panic!("{angle} degrees, {size} mm chamfer: {refused:?}");
        };

        assert!(footed.vertex(at_the_foot).unwrap().point().z < PLATE + 2.0 * EARLIER);
    }
}

#[test]
fn fillets_of_uprights_whose_feet_cross_near_the_narrow_top_of_a_tapered_boss_are_refused() {
    for (name, body) in [
        ("bare foot", bossed(30.0)),
        ("rounded foot", foot_rounded(30.0)),
    ] {
        let uprights = rising_edges(&body, (PLATE, PLATE + HEIGHT));

        let refused = blend(&body, &uprights, fillet(5.0), 60);
        let short_of_the_top = blend(&body, &uprights, fillet(3.5), 60).unwrap();

        assert_eq!(uprights.len(), 4, "{name}");
        assert!(
            matches!(refused, Err(BlendError::TooLarge(edge)) if uprights.contains(&edge)),
            "{name}: {refused:?}"
        );
        assert_eq!(short_of_the_top.validate(), Ok(()), "{name}");
    }
}
