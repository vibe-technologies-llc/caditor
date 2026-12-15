use caditor_geometry::{Point3, Vector3};

use crate::{
    curve::Curve,
    intersect::{
        SurfacePatch,
        surface_surface::{Raw, RawCurve},
    },
    surface::{BSplineSurface, Cylinder},
    tolerance::LINEAR_RESOLUTION,
};

const TOLERANCE: f64 = LINEAR_RESOLUTION;
const NET_MATCH: f64 = 1e-3 * LINEAR_RESOLUTION;
const ON_CYLINDER: f64 = 0.1 * LINEAR_RESOLUTION;
const WEIGHT_MATCH: f64 = 1e-12;
const QUADRATIC: usize = 2;
const CHECKS_PER_SPAN: [f64; 3] = [0.25, 0.5, 0.75];

struct Axis {
    origin: Point3,
    direction: Vector3,
}

impl Axis {
    fn of(cylinder: &Cylinder) -> Self {
        Self {
            origin: cylinder.frame().origin(),
            direction: cylinder.frame().normal(),
        }
    }

    fn radial(&self, point: Point3) -> Vector3 {
        let offset = point - self.origin;
        offset - self.direction * offset.dot(self.direction)
    }
}

struct Ruling {
    radius: f64,
    stretch: f64,
}

impl Ruling {
    fn of(flank: &BSplineSurface, axis: &Axis) -> Option<Self> {
        let columns = flank.columns();

        if flank.v_degree() != 1
            || flank.rows() != 2
            || flank.u_degree() != QUADRATIC
            || flank.u_period().is_some()
            || !bezier_spans(flank.u_knots(), columns)
        {
            return None;
        }

        let row = |row: usize| -> Option<Vec<Vector3>> {
            (0..columns)
                .map(|column| Some(axis.radial(flank.control_point(column, row)?)))
                .collect()
        };
        let weights = |row: usize| -> Option<Vec<f64>> {
            (0..columns)
                .map(|column| match flank.weights() {
                    Some(weights) => weights.get(row * columns + column).copied(),
                    None => Some(1.0),
                })
                .collect()
        };
        let (near, far) = (row(0)?, row(1)?);
        let (near_weights, far_weights) = (weights(0)?, weights(1)?);

        let first = *near.first()?;
        let radius = first.length();

        if radius <= TOLERANCE {
            return None;
        }

        let stretch = far.first()?.dot(first) / (radius * radius);

        if stretch <= 0.0 || (stretch - 1.0).abs() * radius <= TOLERANCE {
            return None;
        }

        let same_weights = near_weights
            .iter()
            .zip(&far_weights)
            .all(|(near, far)| (near - far).abs() <= WEIGHT_MATCH * near.max(*far));
        let scaled = near
            .iter()
            .zip(&far)
            .all(|(near, far)| (*far - *near * stretch).length() <= NET_MATCH);
        let circular = (0..columns / 2).all(|span| {
            let at = |offset: usize| {
                let index = 2 * span + offset;
                near.get(index).copied().zip(near_weights.get(index).copied())
            };
            matches!(
                (at(0), at(1), at(2)),
                (Some(start), Some(middle), Some(end)) if circular_span([start, middle, end], radius)
            )
        });

        (same_weights && scaled && circular).then_some(Self { radius, stretch })
    }

    fn reach(&self) -> f64 {
        self.radius * (self.stretch - 1.0).abs()
    }

    fn fraction_at(&self, radius: f64) -> f64 {
        (radius / self.radius - 1.0) / (self.stretch - 1.0)
    }
}

fn bezier_spans(knots: &[f64], columns: usize) -> bool {
    let (Some(first), Some(last)) = (knots.first(), knots.last()) else {
        return false;
    };
    let Some(inner) = knots.get(1..knots.len() - 1) else {
        return false;
    };
    let (pairs, unpaired) = inner.as_chunks::<2>();

    knots.len() == columns + QUADRATIC + 1
        && unpaired.is_empty()
        && inner.first() == Some(first)
        && inner.last() == Some(last)
        && pairs.iter().all(|[low, high]| low == high)
        && pairs
            .windows(2)
            .all(|pair| matches!(pair, [[low, _], [high, _]] if low < high))
}

fn circular_span(points: [(Vector3, f64); 3], radius: f64) -> bool {
    let [
        (start, start_weight),
        (middle, middle_weight),
        (end, end_weight),
    ] = points;

    let weight = middle_weight / (start_weight * end_weight).sqrt();
    let half_turn_cosine = (0.5 * (1.0 + start.dot(end) / (radius * radius)))
        .max(0.0)
        .sqrt();

    let on_circle = [start, end]
        .iter()
        .all(|point| (point.length() - radius).abs() <= NET_MATCH);
    let arc_weight = (weight - half_turn_cosine).abs() * radius <= NET_MATCH;
    let tangents_meet = (middle - (start + end) / (2.0 * weight * weight)).length() <= NET_MATCH;

    half_turn_cosine > 0.0 && on_circle && arc_weight && tangents_meet
}

pub(super) fn cylinder_flank(
    cylinder: &Cylinder,
    flank: &BSplineSurface,
    patch: &SurfacePatch,
) -> Option<Raw> {
    let axis = Axis::of(cylinder);
    let ruling = Ruling::of(flank, &axis)?;
    let fraction = ruling.fraction_at(cylinder.radius());

    let v_domain = flank.v_domain();
    let v = v_domain.at(fraction);
    let margin = TOLERANCE * v_domain.length() / ruling.reach();
    let range = patch.v_range();

    if v < range.start() - margin || v > range.end() + margin {
        return Some(Raw::default());
    }

    if v < range.start() + margin || v > range.end() - margin {
        return None;
    }

    let row = flank.ruled_row(fraction)?;
    let on_cylinder = row.breakpoints().windows(2).all(|pair| {
        let [start, end] = pair else {
            return false;
        };
        CHECKS_PER_SPAN.iter().all(|share| {
            let point = row.point(start + share * (end - start));
            (axis.radial(point).length() - cylinder.radius()).abs() <= ON_CYLINDER
        })
    });

    on_cylinder.then(|| Raw {
        curves: vec![RawCurve {
            curve: Curve::BSpline(row),
            range: patch.u_range(),
            tangent: false,
        }],
        points: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use std::f64::consts::TAU;

    use caditor_geometry::{Aabb2, Plane, Point2};

    use super::*;
    use crate::{
        intersect::{
            IntersectionBranch, SurfaceIntersection, intersect_surfaces,
            surface_surface::{Subdivision, finish, march, shared_window},
        },
        surface::Surface,
        thread::{Handedness, ThreadEnd, ThreadForm, ThreadSpec, ThreadedFace, thread_tools},
    };

    const SAMPLES: usize = 64;

    fn spec(major: f64, pitch: f64, face: ThreadedFace, hand: Handedness) -> ThreadSpec {
        let height = 3.0_f64.sqrt() / 2.0 * pitch;
        let (root_radius, crest_radius, face_radius, root_width) = match face {
            ThreadedFace::Shaft => (
                major / 2.0 - 5.0 / 8.0 * height,
                major / 2.0,
                major / 2.0,
                pitch / 4.0,
            ),

            ThreadedFace::Bore => {
                let minor = major / 2.0 - 5.0 / 8.0 * height;
                (major / 2.0, minor, minor, pitch / 8.0)
            }
        };
        ThreadSpec {
            frame: Plane::from_frame(Point3::new(1.0, -2.0, 6.0), -Vector3::Z, Vector3::X).unwrap(),
            face,
            face_radius,
            form: ThreadForm {
                pitch,
                flank_angle: 30.0_f64.to_radians(),
                root_radius,
                root_width,
                crest_radius,
            },
            hand,
            length: 6.0,
            start: ThreadEnd::RunsOut,
            end: ThreadEnd::Stops,
        }
    }

    fn flanks(spec: &ThreadSpec) -> Vec<Surface> {
        let tools = thread_tools(spec, 1).unwrap();
        let groove = tools.last().unwrap();
        groove
            .faces()
            .filter_map(|(_, face)| match face.surface() {
                Surface::BSpline(_) => Some(face.surface().clone()),
                _ => None,
            })
            .collect()
    }

    fn face_cylinder(spec: &ThreadSpec, shift: Vector3) -> Surface {
        let frame = spec.frame;
        let axis =
            Plane::from_frame(frame.origin() + shift, frame.normal(), frame.x_axis()).unwrap();
        Surface::Cylinder(Cylinder::new(axis, spec.face_radius).unwrap())
    }

    fn whole(surface: &Surface) -> SurfacePatch<'_> {
        let bounds = match surface {
            Surface::BSpline(flank) => Aabb2::from_point(Point2::new(
                flank.u_domain().start(),
                flank.v_domain().start(),
            ))
            .including(Point2::new(flank.u_domain().end(), flank.v_domain().end())),
            _ => Aabb2::from_point(Point2::new(0.0, -1.0)).including(Point2::new(TAU, 8.0)),
        };
        SurfacePatch::new(surface, bounds).unwrap()
    }

    fn marched(first: &SurfacePatch, second: &SurfacePatch) -> SurfaceIntersection {
        let [mut first_pieces, mut second_pieces] =
            [Subdivision::new(*first), Subdivision::new(*second)];

        let window = shared_window(
            &first_pieces.of(first).root_bounds(),
            &second_pieces.of(second).root_bounds(),
        );
        let raw = march::intersect(
            first,
            second,
            &[],
            Vec::new(),
            [&mut first_pieces, &mut second_pieces],
        )
        .unwrap();
        finish(first, second, &window, raw).unwrap()
    }

    fn samples(branch: &IntersectionBranch) -> impl Iterator<Item = Point3> + '_ {
        (0..=SAMPLES).map(|step| {
            branch
                .curve
                .point(branch.range.at(step as f64 / SAMPLES as f64))
        })
    }

    fn distance_to(branches: &[IntersectionBranch], point: Point3) -> f64 {
        branches
            .iter()
            .map(|branch| {
                let curve = &branch.curve;
                curve
                    .point(curve.closest_parameter(point, branch.range))
                    .distance(point)
            })
            .fold(f64::INFINITY, f64::min)
    }

    fn length(branches: &[IntersectionBranch]) -> f64 {
        branches
            .iter()
            .map(|branch| branch.curve.length(branch.range))
            .sum()
    }

    #[test]
    fn a_crest_found_on_the_flank_s_row_is_where_marching_finds_it() {
        let mut compared = 0;

        for (major, pitch, face, hand) in [
            (3.0, 0.5, ThreadedFace::Shaft, Handedness::Right),
            (4.0, 0.7, ThreadedFace::Shaft, Handedness::Left),
            (8.0, 1.25, ThreadedFace::Bore, Handedness::Right),
            (12.0, 1.75, ThreadedFace::Bore, Handedness::Left),
        ] {
            let spec = spec(major, pitch, face, hand);
            let cylinder = face_cylinder(&spec, Vector3::ZERO);
            let cylinder_patch = whole(&cylinder);

            for flank in flanks(&spec).iter().step_by(3) {
                let flank_patch = whole(flank);

                let found = intersect_surfaces(&flank_patch, &cylinder_patch).unwrap();
                let reference = marched(&flank_patch, &cylinder_patch);

                let (rows, traced) = (found.branches(), reference.branches());

                assert!(!rows.is_empty(), "M{major} {face:?}");
                assert_eq!(rows.len(), traced.len(), "M{major} {face:?}");

                for branch in rows {
                    assert!(matches!(branch.curve, Curve::BSpline(_)), "{branch:?}");

                    for point in samples(branch) {
                        assert!(distance_to(traced, point) <= TOLERANCE, "{point}");
                        assert!(
                            flank.point_at(flank.project(point, None)).distance(point) <= 1e-9,
                            "{point}"
                        );
                        assert!(
                            cylinder
                                .point_at(cylinder.project(point, None))
                                .distance(point)
                                <= 1e-9,
                            "{point}"
                        );
                    }
                }

                for point in traced.iter().flat_map(samples) {
                    assert!(distance_to(rows, point) <= TOLERANCE, "{point}");
                }

                assert!((length(rows) - length(traced)).abs() <= 2.0 * TOLERANCE);

                compared += 1;
            }
        }

        assert!(compared >= 20, "{compared}");
    }

    #[test]
    fn a_flank_off_the_cylinder_s_axis_or_past_its_reach_is_not_taken_as_a_row() {
        let spec = spec(4.0, 0.7, ThreadedFace::Shaft, Handedness::Right);
        let flanks = flanks(&spec);
        let flank = flanks.get(4).unwrap();
        let flank_patch = whole(flank);

        let shifted = face_cylinder(&spec, Vector3::new(1e-5, 0.0, 0.0));
        let found = intersect_surfaces(&flank_patch, &whole(&shifted)).unwrap();

        assert!(!found.branches().is_empty());
        assert!(
            found
                .branches()
                .iter()
                .all(|branch| matches!(branch.curve, Curve::Intersection(_)))
        );

        let frame = spec.frame;
        let axis = Plane::from_frame(frame.origin(), frame.normal(), frame.x_axis()).unwrap();
        let beyond = Surface::Cylinder(Cylinder::new(axis, 2.5).unwrap());
        let found = intersect_surfaces(&flank_patch, &whole(&beyond)).unwrap();

        assert!(found.is_empty(), "{found:?}");
    }
}
