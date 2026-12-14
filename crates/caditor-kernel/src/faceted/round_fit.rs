use caditor_geometry::{Plane, Point2, Point3, Vector3};

use crate::intersect::solve_dense;

const FITTING_STEPS: usize = 16;
const SETTLED_STEP: f64 = 1e-12;
const SPREAD_FLOOR: f64 = 1e-4;
const DAMPING: f64 = 1e-12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Form {
    Cylinder,
    Cone,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct RoundFit {
    pub origin: Point3,
    pub axis: Vector3,
    pub radius: f64,
    pub slope: f64,
}

impl RoundFit {
    pub fn radial(&self, point: Point3) -> Vector3 {
        let offset = point - self.origin;
        offset - self.axis * offset.dot(self.axis)
    }

    pub fn height(&self, point: Point3) -> f64 {
        (point - self.origin).dot(self.axis)
    }

    pub fn radius_at(&self, height: f64) -> f64 {
        self.radius + self.slope * height
    }

    pub fn sine(&self) -> f64 {
        self.slope / (1.0 + self.slope * self.slope).sqrt()
    }

    pub fn deviation(&self, point: Point3) -> f64 {
        let offset = point - self.origin;
        let along = offset.dot(self.axis);

        let radial = offset - self.axis * along;

        (radial.length() - self.radius_at(along)).abs() / (1.0 + self.slope * self.slope).sqrt()
    }

    pub fn holds(&self, points: &[Point3], tolerance: f64) -> bool {
        points
            .iter()
            .all(|point| self.deviation(*point) <= tolerance)
    }

    pub fn along(&self, direction: Vector3) -> Self {
        if self.axis.dot(direction) < 0.0 {
            Self {
                axis: -self.axis,
                slope: -self.slope,
                ..*self
            }
        } else {
            *self
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct TangentLine {
    pub normal: Point2,
    pub side: f64,
    pub offset: f64,
}

pub(super) struct Coaxial<'a> {
    pub points: &'a [Point3],
    pub form: Form,
    pub radius: f64,
    pub slope: f64,
}

pub(super) fn axis_of_normals(normals: &[(Vector3, f64)]) -> Option<Vector3> {
    least_spread(normals)
}

pub(super) fn cone_axis_of_normals(normals: &[(Vector3, f64)]) -> Option<Vector3> {
    let total: f64 = normals.iter().map(|(_, weight)| weight).sum();

    if total <= f64::MIN_POSITIVE {
        return None;
    }

    let mean = normals
        .iter()
        .map(|(normal, weight)| *normal * *weight)
        .sum::<Vector3>()
        / total;
    let centred: Vec<(Vector3, f64)> = normals
        .iter()
        .map(|(normal, weight)| (*normal - mean, *weight))
        .collect();

    least_spread(&centred)
}

fn least_spread(vectors: &[(Vector3, f64)]) -> Option<Vector3> {
    let mut rows = [Vector3::ZERO; 3];

    for (vector, weight) in vectors {
        rows[0] += *vector * (vector.x * weight);
        rows[1] += *vector * (vector.y * weight);
        rows[2] += *vector * (vector.z * weight);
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

pub(super) fn fit_round(points: &[Point3], axis: Vector3, form: Form) -> Option<RoundFit> {
    let centroid = centroid(points)?;
    let frame = Plane::new(centroid, axis)?;
    let flat: Vec<Point2> = points.iter().map(|point| frame.to_local(*point)).collect();

    let start = match form {
        Form::Cylinder => {
            let (center, radius) = circle_through(&flat)?;

            RoundFit {
                origin: frame.to_world(center),
                axis: frame.normal(),
                radius,
                slope: 0.0,
            }
        }
        Form::Cone => {
            let heights: Vec<f64> = points
                .iter()
                .map(|point| frame.signed_distance(*point))
                .collect();
            let center = cone_center(&flat, &heights)?;

            let (radius, slope) = radius_line(&flat, &heights, center)?;

            RoundFit {
                origin: frame.to_world(center),
                axis: frame.normal(),
                radius,
                slope,
            }
        }
    };

    refined(points, start, form)
}

fn cone_center(flat: &[Point2], heights: &[f64]) -> Option<Point2> {
    let mut normal = vec![0.0; 25];
    let mut gradient = vec![0.0; 5];

    for (point, height) in flat.iter().zip(heights) {
        let row = [point.x, point.y, 1.0, *height, height * height];

        accumulate(&mut normal, &mut gradient, &row, point.length_squared());
    }

    let solved = damped_solve(5, normal, gradient)?;

    Some(Point2::new(
        -0.5 * solved.first().copied()?,
        -0.5 * solved.get(1).copied()?,
    ))
}

fn radius_line(flat: &[Point2], heights: &[f64], center: Point2) -> Option<(f64, f64)> {
    let mut normal = vec![0.0; 4];
    let mut gradient = vec![0.0; 2];

    for (point, height) in flat.iter().zip(heights) {
        accumulate(
            &mut normal,
            &mut gradient,
            &[1.0, *height],
            -(*point - center).length(),
        );
    }

    let solved = solve_dense(2, normal, gradient.iter().map(|value| -value).collect())?;

    Some((solved.first().copied()?, solved.get(1).copied()?))
}

pub(super) fn refined(points: &[Point3], start: RoundFit, form: Form) -> Option<RoundFit> {
    let size = match form {
        Form::Cylinder => 5,
        Form::Cone => 6,
    };
    let mut fit = start;

    for _ in 0..FITTING_STEPS {
        let frame = Plane::new(fit.origin, fit.axis)?;
        let (across, up) = (frame.x_axis(), frame.y_axis());
        let mut normal = vec![0.0; size * size];
        let mut gradient = vec![0.0; size];

        for point in points {
            let offset = *point - fit.origin;
            let along = offset.dot(fit.axis);

            let radial = offset - fit.axis * along;
            let length = radial.length();

            if length <= f64::MIN_POSITIVE {
                continue;
            }

            let residual = length - fit.radius_at(along);
            let (x, y) = (offset.dot(across), offset.dot(up));

            let row = [
                -x / length,
                -y / length,
                -along * x / length - fit.slope * x,
                -along * y / length - fit.slope * y,
                -1.0,
                -along,
            ];

            accumulate(&mut normal, &mut gradient, row.get(..size)?, residual);
        }

        let step = damped_solve(size, normal, gradient)?;
        let (dx, dy, da, db, dr) = (
            step.first().copied()?,
            step.get(1).copied()?,
            step.get(2).copied()?,
            step.get(3).copied()?,
            step.get(4).copied()?,
        );
        let dt = step.get(5).copied().unwrap_or(0.0);

        fit = RoundFit {
            origin: fit.origin + across * dx + up * dy,
            axis: (fit.axis + across * da + up * db).try_normalize()?,
            radius: fit.radius + dr,
            slope: fit.slope + dt,
        };

        let scale = fit.radius.abs().max(1.0);
        if [dx, dy, dr]
            .iter()
            .all(|value| value.abs() <= SETTLED_STEP * scale)
            && da.abs().max(db.abs()).max(dt.abs()) <= SETTLED_STEP
        {
            break;
        }
    }

    let centroid = centroid(points)?;
    let shift = (centroid - fit.origin).dot(fit.axis);
    let origin = fit.origin + fit.axis * shift;
    let radius = fit.radius_at(shift);

    (radius.is_finite() && radius > 0.0 && fit.slope.is_finite() && origin.is_finite()).then_some(
        RoundFit {
            origin,
            radius,
            ..fit
        },
    )
}

pub(super) fn coaxial_within(
    frame: &Plane,
    start: Point2,
    rounds: &[Coaxial],
) -> Option<(Point2, Vec<(f64, f64)>)> {
    let mut columns = Vec::with_capacity(rounds.len());
    let mut size = 2;

    for round in rounds {
        columns.push(size);
        size += match round.form {
            Form::Cylinder => 1,
            Form::Cone => 2,
        };
    }

    let mut center = start;
    let mut shapes: Vec<(f64, f64)> = rounds
        .iter()
        .map(|round| (round.radius, round.slope))
        .collect();

    for _ in 0..FITTING_STEPS {
        let mut normal = vec![0.0; size * size];
        let mut gradient = vec![0.0; size];

        for ((round, column), (radius, slope)) in rounds.iter().zip(&columns).zip(&shapes) {
            for point in round.points {
                let offset = frame.to_local(*point) - center;
                let height = frame.signed_distance(*point);
                let length = offset.length();

                if length <= f64::MIN_POSITIVE {
                    continue;
                }

                let mut row = vec![0.0; size];
                let entries = [
                    (0, -offset.x / length),
                    (1, -offset.y / length),
                    (*column, -1.0),
                    (column + 1, -height),
                ];
                let used = match round.form {
                    Form::Cylinder => 3,
                    Form::Cone => 4,
                };

                for (index, value) in entries.into_iter().take(used) {
                    if let Some(slot) = row.get_mut(index) {
                        *slot = value;
                    }
                }
                accumulate(
                    &mut normal,
                    &mut gradient,
                    &row,
                    length - radius - slope * height,
                );
            }
        }

        let step = damped_solve(size, normal, gradient)?;
        let moved = Point2::new(step.first().copied()?, step.get(1).copied()?);
        let mut largest = moved.x.abs().max(moved.y.abs());

        center += moved;
        for ((round, column), (radius, slope)) in rounds.iter().zip(&columns).zip(&mut shapes) {
            let dr = step.get(*column).copied()?;

            *radius += dr;
            largest = largest.max(dr.abs());
            if round.form == Form::Cone {
                let dt = step.get(column + 1).copied()?;

                *slope += dt;
                largest = largest.max(dt.abs());
            }
        }

        let scale = shapes
            .iter()
            .map(|(radius, _)| radius.abs())
            .fold(1.0, f64::max);

        if largest <= SETTLED_STEP * scale {
            break;
        }
    }

    (center.is_finite()
        && shapes
            .iter()
            .all(|(radius, slope)| radius.is_finite() && slope.is_finite()))
    .then_some((center, shapes))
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
