use caditor_geometry::{Plane, Point2, Point3, Vector3};

use crate::intersect::solve_dense;

const FITTING_STEPS: usize = 16;
const SETTLED_STEP: f64 = 1e-12;
const SPREAD_FLOOR: f64 = 1e-4;
const DAMPING: f64 = 1e-12;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct CylinderFit {
    pub origin: Point3,
    pub axis: Vector3,
    pub radius: f64,
}

impl CylinderFit {
    pub fn radial(&self, point: Point3) -> Vector3 {
        let offset = point - self.origin;
        offset - self.axis * offset.dot(self.axis)
    }

    pub fn deviation(&self, point: Point3) -> f64 {
        (self.radial(point).length() - self.radius).abs()
    }

    pub fn holds(&self, points: &[Point3], tolerance: f64) -> bool {
        points
            .iter()
            .all(|point| self.deviation(*point) <= tolerance)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct TangentLine {
    pub normal: Point2,
    pub side: f64,
    pub offset: f64,
}

pub(super) fn axis_of_normals(normals: &[(Vector3, f64)]) -> Option<Vector3> {
    let mut rows = [Vector3::ZERO; 3];

    for (normal, weight) in normals {
        rows[0] += *normal * (normal.x * weight);
        rows[1] += *normal * (normal.y * weight);
        rows[2] += *normal * (normal.z * weight);
    }

    let [r0, r1, r2] = rows;

    let trace = r0.x + r1.y + r2.z;
    let best = [r0.cross(r1), r1.cross(r2), r2.cross(r0)]
        .into_iter()
        .max_by(|a, b| a.length_squared().total_cmp(&b.length_squared()))?;

    (best.length() >= SPREAD_FLOOR * trace * trace)
        .then(|| best.try_normalize())
        .flatten()
}

pub(super) fn fit_cylinder(points: &[Point3], axis: Vector3) -> Option<CylinderFit> {
    let centroid = centroid(points)?;
    let frame = Plane::new(centroid, axis)?;
    let flat: Vec<Point2> = points.iter().map(|point| frame.to_local(*point)).collect();
    let (center, radius) = circle_through(&flat)?;

    refined(
        points,
        CylinderFit {
            origin: frame.to_world(center),
            axis: frame.normal(),
            radius,
        },
    )
}

pub(super) fn refined(points: &[Point3], start: CylinderFit) -> Option<CylinderFit> {
    let mut fit = start;

    for _ in 0..FITTING_STEPS {
        let frame = Plane::new(fit.origin, fit.axis)?;
        let (across, up) = (frame.x_axis(), frame.y_axis());
        let mut normal = vec![0.0; 25];
        let mut gradient = vec![0.0; 5];

        for point in points {
            let offset = *point - fit.origin;
            let along = offset.dot(fit.axis);

            let radial = offset - fit.axis * along;
            let length = radial.length();

            if length <= f64::MIN_POSITIVE {
                continue;
            }

            let residual = length - fit.radius;
            let (x, y) = (offset.dot(across), offset.dot(up));

            let row = [
                -x / length,
                -y / length,
                -along * x / length,
                -along * y / length,
                -1.0,
            ];

            accumulate(&mut normal, &mut gradient, &row, residual);
        }

        let step = damped_solve(5, normal, gradient)?;
        let [dx, dy, da, db, dr] = <[f64; 5]>::try_from(step).ok()?;

        fit = CylinderFit {
            origin: fit.origin + across * dx + up * dy,
            axis: (fit.axis + across * da + up * db).try_normalize()?,
            radius: fit.radius + dr,
        };

        let scale = fit.radius.abs().max(1.0);
        if [dx, dy, dr]
            .iter()
            .all(|value| value.abs() <= SETTLED_STEP * scale)
            && da.abs().max(db.abs()) <= SETTLED_STEP
        {
            break;
        }
    }

    let centroid = centroid(points)?;
    let origin = fit.origin + fit.axis * (centroid - fit.origin).dot(fit.axis);

    (fit.radius.is_finite() && fit.radius > 0.0 && origin.is_finite())
        .then_some(CylinderFit { origin, ..fit })
}

pub(super) fn circle_within(
    points: &[Point2],
    tangents: &[TangentLine],
    start: (Point2, f64),
) -> Option<(Point2, f64)> {
    if tangents.len() > 3 {
        return None;
    }

    let size = 3 + tangents.len();
    let (mut center, mut radius) = start;

    for _ in 0..FITTING_STEPS {
        let mut normal = vec![0.0; 9];
        let mut gradient = vec![0.0; 3];

        for point in points {
            let offset = *point - center;
            let length = offset.length();

            if length <= f64::MIN_POSITIVE {
                continue;
            }

            let row = [-offset.x / length, -offset.y / length, -1.0];

            accumulate(&mut normal, &mut gradient, &row, length - radius);
        }

        let mut system = vec![0.0; size * size];
        let mut right = vec![0.0; size];

        for row in 0..3 {
            for column in 0..3 {
                if let (Some(slot), Some(value)) = (
                    system.get_mut(row * size + column),
                    normal.get(row * 3 + column),
                ) {
                    *slot = *value;
                }
            }
            if let (Some(slot), Some(value)) = (right.get_mut(row), gradient.get(row)) {
                *slot = -*value;
            }
        }
        for (index, tangent) in tangents.iter().enumerate() {
            let row = 3 + index;
            let coefficients = [tangent.normal.x, tangent.normal.y, tangent.side];
            let missing = tangent.offset - tangent.normal.dot(center) - tangent.side * radius;

            for (column, value) in coefficients.into_iter().enumerate() {
                if let Some(slot) = system.get_mut(row * size + column) {
                    *slot = value;
                }
                if let Some(slot) = system.get_mut(column * size + row) {
                    *slot = value;
                }
            }
            if let Some(slot) = right.get_mut(row) {
                *slot = missing;
            }
        }

        let step = solve_dense(size, system, right)?;
        let (dx, dy, dr) = (
            step.first().copied()?,
            step.get(1).copied()?,
            step.get(2).copied()?,
        );

        center += Point2::new(dx, dy);
        radius += dr;
        if dx.abs().max(dy.abs()).max(dr.abs()) <= SETTLED_STEP * radius.abs().max(1.0) {
            break;
        }
    }
    (radius.is_finite() && radius > 0.0 && center.is_finite()).then_some((center, radius))
}

pub(super) fn circle_through(points: &[Point2]) -> Option<(Point2, f64)> {
    let count = points.len() as f64;
    let mean = points.iter().copied().sum::<Point2>() / count;
    let mut normal = vec![0.0; 9];
    let mut gradient = vec![0.0; 3];

    for point in points {
        let local = *point - mean;
        let row = [local.x, local.y, 1.0];

        accumulate(&mut normal, &mut gradient, &row, local.length_squared());
    }

    let solved = damped_solve(3, normal, gradient)?;
    let (d, e, f) = (
        solved.first().copied()?,
        solved.get(1).copied()?,
        solved.get(2).copied()?,
    );

    let center = Point2::new(-0.5 * d, -0.5 * e);
    let squared = center.length_squared() - f;

    (squared > 0.0).then(|| (mean + center, squared.sqrt()))
}

fn centroid(points: &[Point3]) -> Option<Point3> {
    (!points.is_empty()).then(|| points.iter().copied().sum::<Point3>() / points.len() as f64)
}

fn accumulate(normal: &mut [f64], gradient: &mut [f64], row: &[f64], residual: f64) {
    let size = row.len();

    for (i, a) in row.iter().enumerate() {
        for (j, b) in row.iter().enumerate() {
            if let Some(slot) = normal.get_mut(i * size + j) {
                *slot += a * b;
            }
        }
        if let Some(slot) = gradient.get_mut(i) {
            *slot += a * residual;
        }
    }
}

fn damped_solve(size: usize, mut normal: Vec<f64>, gradient: Vec<f64>) -> Option<Vec<f64>> {
    let trace: f64 = (0..size)
        .filter_map(|index| normal.get(index * size + index))
        .sum();

    for index in 0..size {
        if let Some(slot) = normal.get_mut(index * size + index) {
            *slot += DAMPING * trace.max(f64::MIN_POSITIVE);
        }
    }
    solve_dense(size, normal, gradient.iter().map(|value| -value).collect())
}
