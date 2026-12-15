use std::f64::consts::{FRAC_PI_2, PI};

use caditor_geometry::{Maths, Plane, Point2, Point3, larger};
use caditor_kernel::{BSplineSurface, Interval, LINEAR_RESOLUTION, Surface};

const MOST_TURN: f64 = PI;
const SMALLEST_RADIUS: f64 = 1e3 * LINEAR_RESOLUTION;
const CHECK_STATIONS: usize = 4;
const SAME_SURFACE: f64 = 1e-3 * LINEAR_RESOLUTION;

pub(crate) fn round_as_spline(surface: &Surface, outline: &[Point3]) -> Option<BSplineSurface> {
    let frame = match surface {
        Surface::Cylinder(cylinder) => *cylinder.frame(),
        Surface::Cone(cone) => *cone.frame(),
        _ => return None,
    };
    let reference = surface.project(*outline.first()?, None);
    let feet: Vec<Point2> = outline
        .iter()
        .map(|point| surface.project(*point, Some(reference)))
        .collect();

    let turn = range(feet.iter().map(|uv| uv.x))?;
    let along = range(feet.iter().map(|uv| uv.y))?;

    if !(turn.length() > 0.0 && turn.length() < MOST_TURN && along.length() > 0.0) {
        return None;
    }

    let pieces = (turn.length() / FRAC_PI_2).ceil().max(1.0) as usize;
    let step = turn.length() / pieces as f64;
    let weight = (0.5 * step).cos_libm();
    let columns = 2 * pieces + 1;

    let mut points = Vec::with_capacity(2 * columns);
    let mut weights = Vec::with_capacity(2 * columns);

    for height in [along.start(), along.end()] {
        for column in 0..columns {
            let angle = turn.start() + 0.5 * step * column as f64;
            let point = surface.point_at(Point2::new(angle, height));
            let centre = on_axis(&frame, point);

            if centre.distance(point) < SMALLEST_RADIUS {
                return None;
            }
            if column % 2 == 1 {
                points.push(centre + (point - centre) / weight);
                weights.push(weight);
            } else {
                points.push(point);
                weights.push(1.0);
            }
        }
    }

    let mut u_knots = vec![turn.start(); 3];

    for piece in 1..pieces {
        let knot = turn.start() + step * piece as f64;

        u_knots.extend([knot, knot]);
    }

    u_knots.extend([turn.end(); 3]);

    let v_knots = vec![along.start(), along.start(), along.end(), along.end()];
    let spline =
        BSplineSurface::new(2, 1, u_knots, v_knots, columns, points, Some(weights)).ok()?;
    let lies_on = |uv: Point2| surface.distance(spline.extended_evaluate(uv.x, uv.y).point);

    let worst = (0..=CHECK_STATIONS)
        .flat_map(|across| (0..=CHECK_STATIONS).map(move |up| (across, up)))
        .map(|(across, up)| {
            let fraction = |index: usize| index as f64 / CHECK_STATIONS as f64;
            lies_on(Point2::new(
                spline.u_domain().at(fraction(across)),
                spline.v_domain().at(fraction(up)),
            ))
        })
        .fold(0.0, larger);
    (worst <= SAME_SURFACE).then_some(spline)
}

fn range(values: impl Iterator<Item = f64>) -> Option<Interval> {
    let (low, high) = values.fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), value| {
        (low.min(value), high.max(value))
    });
    Interval::new(low, high)
}

fn on_axis(frame: &Plane, point: Point3) -> Point3 {
    frame.origin() + frame.normal() * (point - frame.origin()).dot(frame.normal())
}

#[cfg(test)]
mod tests {
    use caditor_geometry::{Plane, Point2, Point3};
    use caditor_kernel::{Cone, Cylinder, Surface};

    use super::round_as_spline;

    fn outline(surface: &Surface, turn: [f64; 2], along: [f64; 2]) -> Vec<Point3> {
        let mut points = Vec::new();

        for step in 0..=8 {
            let angle = turn[0] + (turn[1] - turn[0]) * f64::from(step) / 8.0;

            points.extend(along.map(|height| surface.point_at(Point2::new(angle, height))));
        }
        points
    }

    fn same_surface_and_sides(surface: &Surface, turn: [f64; 2], along: [f64; 2]) {
        let spline = round_as_spline(surface, &outline(surface, turn, along)).unwrap();
        let resplined = Surface::from(spline.clone());

        for (u, v) in [(0.1, 0.2), (0.5, 0.5), (0.9, 0.7)] {
            let uv = Point2::new(spline.u_domain().at(u), spline.v_domain().at(v));
            let point = resplined.point_at(uv);
            let foot = surface.project(point, None);

            let normals = (
                resplined.normal(uv.x, uv.y).unwrap(),
                surface.normal(foot.x, foot.y).unwrap(),
            );

            assert!(surface.distance(point) < 1e-12, "{point:?}");
            assert!(normals.0.distance(normals.1) < 1e-9, "{normals:?}");
        }

        for (corner, angle, height) in [
            (
                Point2::new(spline.u_domain().start(), spline.v_domain().start()),
                turn[0],
                along[0],
            ),
            (
                Point2::new(spline.u_domain().end(), spline.v_domain().end()),
                turn[1],
                along[1],
            ),
        ] {
            let expected = surface.point_at(Point2::new(angle, height));

            assert!(resplined.point_at(corner).distance(expected) < 1e-12);
        }
    }

    #[test]
    fn a_cylinder_or_cone_face_under_half_a_turn_is_the_same_surface_as_a_spline() {
        let cylinder = Surface::from(Cylinder::new(Plane::XY, 2.0).unwrap());
        let cone = Surface::from(Cone::new(Plane::XY, 3.0, 0.3).unwrap());

        same_surface_and_sides(&cylinder, [0.2, 0.9], [0.0, 3.0]);
        same_surface_and_sides(&cylinder, [-1.0, 2.0], [-1.0, 4.0]);
        same_surface_and_sides(&cone, [1.0, 2.5], [0.5, 2.0]);
    }

    #[test]
    fn a_face_turning_half_way_round_or_reaching_the_apex_keeps_its_surface() {
        let cylinder = Surface::from(Cylinder::new(Plane::XY, 2.0).unwrap());
        let cone = Cone::new(Plane::XY, 1.0, 0.5).unwrap();

        let apex = cone.apex_parameter();
        let cone = Surface::from(cone);

        assert!(round_as_spline(&cylinder, &outline(&cylinder, [0.0, 3.2], [0.0, 1.0])).is_none());
        assert!(round_as_spline(&cone, &outline(&cone, [0.0, 1.0], [apex, 1.0])).is_none());
    }
}
