use caditor_geometry::{Maths, Plane, Point2, Point3, Vector3};

use super::meridian::Meridian;
use crate::intersect::solve_dense;

const FITTING_STEPS: usize = 16;
const SETTLED_STEP: f64 = 1e-12;
const SPREAD_FLOOR: f64 = 1e-4;
const DAMPING: f64 = 1e-12;
const AXIS_STEPS: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Form {
    Cylinder,
    Cone,
    Torus,
    Sphere,
}

impl Form {
    pub fn is_arc(self) -> bool {
        matches!(self, Self::Torus | Self::Sphere)
    }

    fn columns(self) -> usize {
        match self {
            Self::Cylinder => 1,
            Self::Cone | Self::Sphere => 2,
            Self::Torus => 3,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct RoundFit {
    pub origin: Point3,
    pub axis: Vector3,
    pub radius: f64,
    pub slope: f64,
    pub tube: f64,
}

impl RoundFit {
    pub fn line(origin: Point3, axis: Vector3, radius: f64, slope: f64) -> Self {
        Self {
            origin,
            axis,
            radius,
            slope,
            tube: 0.0,
        }
    }

    pub fn is_arc(&self) -> bool {
        self.tube > 0.0
    }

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

        if self.is_arc() {
            return ((radial.length() - self.radius).hypot_libm(along) - self.tube).abs();
        }
        (radial.length() - self.radius_at(along)).abs() / (1.0 + self.slope * self.slope).sqrt()
    }

    pub fn normal_at(&self, point: Point3) -> Vector3 {
        let radial = self.radial(point);

        if !self.is_arc() {
            return radial.normalize_or_zero();
        }

        let tube_center = self.origin + radial.normalize_or_zero() * self.radius;
        (point - tube_center).normalize_or_zero()
    }

    pub fn meridian(&self, frame: &Plane) -> Meridian {
        let fit = self.along(frame.normal());
        let height = frame.signed_distance(fit.origin);

        if fit.is_arc() {
            Meridian::Arc {
                center: Point2::new(fit.radius, height),
                radius: fit.tube,
            }
        } else {
            Meridian::Line {
                radius: fit.radius_at(-height),
                slope: fit.slope,
            }
        }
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Held {
    pub round: usize,
    pub value: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Touching {
    pub round: usize,
    pub line: TangentLine,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Bounds<'a> {
    pub tangencies: &'a [Tangency],
    pub lines: &'a [Touching],
    pub held: &'a [Held],
}

impl Bounds<'_> {
    pub fn is_empty(&self) -> bool {
        self.tangencies.is_empty() && self.lines.is_empty() && self.held.is_empty()
    }
}

pub(super) struct Coaxial<'a> {
    pub points: &'a [Point3],
    pub form: Form,
    pub start: Meridian,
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

            RoundFit::line(frame.to_world(center), frame.normal(), radius, 0.0)
        }

        Form::Cone => {
            let heights: Vec<f64> = points
                .iter()
                .map(|point| frame.signed_distance(*point))
                .collect();
            let center = cone_center(&flat, &heights)?;

            let (radius, slope) = radius_line(&flat, &heights, center)?;

            RoundFit::line(frame.to_world(center), frame.normal(), radius, slope)
        }

        Form::Torus | Form::Sphere => return None,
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
        Form::Torus | Form::Sphere => return refined_arc(points, start, form),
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

        fit = RoundFit::line(
            fit.origin + across * dx + up * dy,
            (fit.axis + across * da + up * db).try_normalize()?,
            fit.radius + dr,
            fit.slope + dt,
        );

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

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct FacetLine {
    pub at: Point3,
    pub normal: Vector3,
    pub weight: f64,
}

pub(super) fn axis_of_lines(lines: &[FacetLine]) -> Option<Vector3> {
    let total: f64 = lines.iter().map(|line| line.weight).sum();

    if total <= f64::MIN_POSITIVE {
        return None;
    }

    let middle = lines
        .iter()
        .map(|line| line.at * line.weight)
        .sum::<Point3>()
        / total;
    let mut normal = vec![0.0; 36];

    for line in lines {
        let unit = line.normal.try_normalize()?;
        let moment = (line.at - middle).cross(unit);

        let row: Vec<f64> = moment
            .to_array()
            .into_iter()
            .chain(unit.to_array())
            .collect();

        for (i, a) in row.iter().enumerate() {
            for (j, b) in row.iter().enumerate() {
                if let Some(slot) = normal.get_mut(i * 6 + j) {
                    *slot += a * b * line.weight;
                }
            }
        }
    }

    let trace: f64 = (0..6).filter_map(|index| normal.get(index * 7)).sum();

    for index in 0..6 {
        if let Some(slot) = normal.get_mut(index * 7) {
            *slot += DAMPING * trace.max(f64::MIN_POSITIVE);
        }
    }

    let mut guess: Vec<f64> = (0..6).map(|index| 1.0 + 0.1 * index as f64).collect();

    for _ in 0..AXIS_STEPS {
        let solved = solve_dense(6, normal.clone(), guess)?;
        let length = solved.iter().map(|value| value * value).sum::<f64>().sqrt();

        if !length.is_finite() || length <= f64::MIN_POSITIVE {
            return None;
        }

        guess = solved.iter().map(|value| value / length).collect();
    }

    Vector3::new(
        guess.first().copied()?,
        guess.get(1).copied()?,
        guess.get(2).copied()?,
    )
    .try_normalize()
}

pub(super) fn off_one_circle(normals: &[(Vector3, f64)]) -> f64 {
    let Some(axis) = cone_axis_of_normals(normals) else {
        return 0.0;
    };
    let Some(frame) = Plane::new(Point3::ZERO, axis) else {
        return 0.0;
    };

    let flat: Vec<Point2> = normals
        .iter()
        .map(|(normal, _)| frame.to_local(*normal))
        .collect();
    let level = normals
        .iter()
        .map(|(normal, _)| normal.dot(axis))
        .sum::<f64>()
        / normals.len().max(1) as f64;
    let Some((center, radius)) = circle_through(&flat) else {
        return 0.0;
    };

    normals
        .iter()
        .zip(&flat)
        .map(|((normal, _), at)| {
            ((*at - center).length() - radius).hypot_libm(normal.dot(axis) - level)
        })
        .fold(0.0, f64::max)
}

pub(super) fn plane_normal(points: &[Point3]) -> Option<Vector3> {
    let middle = centroid(points)?;
    let centred: Vec<(Vector3, f64)> = points.iter().map(|point| (*point - middle, 1.0)).collect();

    least_spread(&centred)
}

pub(super) fn fit_sphere(points: &[Point3], lines: &[FacetLine]) -> Option<RoundFit> {
    let mut normal = vec![0.0; 9];
    let mut gradient = vec![0.0; 3];

    for line in lines {
        let unit = line.normal.try_normalize()?;

        for (row, axis) in [Vector3::X, Vector3::Y, Vector3::Z].into_iter().enumerate() {
            let projected = (axis - unit * unit.dot(axis)) * line.weight;

            for (column, value) in projected.to_array().into_iter().enumerate() {
                if let Some(slot) = normal.get_mut(row * 3 + column) {
                    *slot += value;
                }
            }

            if let Some(slot) = gradient.get_mut(row) {
                *slot -= projected.dot(line.at);
            }
        }
    }

    let solved = damped_solve(3, normal, gradient)?;
    let center = Point3::new(
        solved.first().copied()?,
        solved.get(1).copied()?,
        solved.get(2).copied()?,
    );
    let tube = points
        .iter()
        .map(|point| point.distance(center))
        .sum::<f64>()
        / points.len().max(1) as f64;

    refined_arc(
        points,
        RoundFit {
            origin: center,
            axis: Vector3::Z,
            radius: 0.0,
            slope: 0.0,
            tube,
        },
        Form::Sphere,
    )
}

pub(super) fn fit_torus(
    points: &[Point3],
    lines: &[FacetLine],
    direction: Vector3,
) -> Option<RoundFit> {
    let frame = Plane::new(centroid(points)?, direction)?;
    let mut normal = [0.0; 4];
    let mut gradient = [0.0; 2];

    for line in lines {
        let at = frame.to_local(line.at);
        let across = Point2::new(
            line.normal.dot(frame.x_axis()),
            line.normal.dot(frame.y_axis()),
        );
        let length = across.length();

        if length <= SPREAD_FLOOR {
            continue;
        }

        let unit = across / length;
        let weight = line.weight * length * length;
        let rows = [
            Point2::new(1.0 - unit.x * unit.x, -unit.x * unit.y),
            Point2::new(-unit.x * unit.y, 1.0 - unit.y * unit.y),
        ];

        for (row, projected) in rows.into_iter().enumerate() {
            for (column, value) in [projected.x, projected.y].into_iter().enumerate() {
                if let Some(slot) = normal.get_mut(row * 2 + column) {
                    *slot += value * weight;
                }
            }

            if let Some(slot) = gradient.get_mut(row) {
                *slot -= projected.dot(at) * weight;
            }
        }
    }

    let solved = solve_dense(
        2,
        normal.to_vec(),
        gradient.iter().map(|value| -value).collect(),
    )?;
    let center = Point2::new(solved.first().copied()?, solved.get(1).copied()?);
    let meridian: Vec<Point2> = points
        .iter()
        .map(|point| {
            Point2::new(
                (frame.to_local(*point) - center).length(),
                frame.signed_distance(*point),
            )
        })
        .collect();

    let (tube_center, tube) = circle_through(&meridian)?;

    refined_arc(
        points,
        RoundFit {
            origin: frame.to_world(center) + direction * tube_center.y,
            axis: direction,
            radius: tube_center.x,
            slope: 0.0,
            tube,
        },
        Form::Torus,
    )
}

fn refined_arc(points: &[Point3], start: RoundFit, form: Form) -> Option<RoundFit> {
    let torus = form == Form::Torus;
    let size = if torus { 7 } else { 4 };
    let mut fit = start;

    for _ in 0..FITTING_STEPS {
        let frame = Plane::new(fit.origin, fit.axis)?;
        let (across, up) = (frame.x_axis(), frame.y_axis());
        let mut normal = vec![0.0; size * size];
        let mut gradient = vec![0.0; size];

        for point in points {
            let offset = *point - fit.origin;
            let (x, y, along) = (offset.dot(across), offset.dot(up), offset.dot(fit.axis));

            if !torus {
                let length = offset.length();

                if length <= f64::MIN_POSITIVE {
                    continue;
                }

                accumulate(
                    &mut normal,
                    &mut gradient,
                    &[-x / length, -y / length, -along / length, -1.0],
                    length - fit.tube,
                );
                continue;
            }

            let reach = x.hypot_libm(y);
            let outward = reach - fit.radius;
            let length = outward.hypot_libm(along);

            if reach <= f64::MIN_POSITIVE || length <= f64::MIN_POSITIVE {
                continue;
            }

            let (spread, lift) = (outward / length, along / length);

            let row = [
                -spread * x / reach,
                -spread * y / reach,
                -lift,
                -spread * x * along / reach + lift * x,
                -spread * y * along / reach + lift * y,
                -spread,
                -1.0,
            ];

            accumulate(&mut normal, &mut gradient, &row, length - fit.tube);
        }

        let step = damped_solve(size, normal, gradient)?;
        let (dx, dy, dz) = (
            step.first().copied()?,
            step.get(1).copied()?,
            step.get(2).copied()?,
        );
        let (da, db, dr, dt) = if torus {
            (
                step.get(3).copied()?,
                step.get(4).copied()?,
                step.get(5).copied()?,
                step.get(6).copied()?,
            )
        } else {
            (0.0, 0.0, 0.0, step.get(3).copied()?)
        };

        fit = RoundFit {
            origin: fit.origin + across * dx + up * dy + fit.axis * dz,
            axis: (fit.axis + across * da + up * db).try_normalize()?,
            radius: fit.radius + dr,
            tube: fit.tube + dt,
            ..fit
        };

        let scale = fit.radius.abs().max(fit.tube.abs()).max(1.0);

        if [dx, dy, dz, dr, dt]
            .iter()
            .all(|value| value.abs() <= SETTLED_STEP * scale)
            && da.abs().max(db.abs()) <= SETTLED_STEP
        {
            break;
        }
    }

    let sound = fit.origin.is_finite()
        && fit.tube.is_finite()
        && fit.tube > 0.0
        && fit.radius.is_finite()
        && (!torus || fit.radius > 0.0);

    sound.then_some(fit)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Toward {
    Level(f64),
    Round(usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Tangency {
    pub arc: usize,
    pub toward: Toward,
    pub side: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Profile {
    radius: f64,
    slope: f64,
    height: f64,
    tube: f64,
}

impl Profile {
    fn of(meridian: Meridian) -> Self {
        match meridian {
            Meridian::Line { radius, slope } => Self {
                radius,
                slope,
                height: 0.0,
                tube: 0.0,
            },
            Meridian::Level(height) => Self {
                radius: 0.0,
                slope: 0.0,
                height,
                tube: 0.0,
            },
            Meridian::Arc { center, radius } => Self {
                radius: center.x,
                slope: 0.0,
                height: center.y,
                tube: radius,
            },
        }
    }

    fn meridian(&self, form: Form) -> Meridian {
        if form.is_arc() {
            Meridian::Arc {
                center: Point2::new(self.radius, self.height),
                radius: self.tube,
            }
        } else {
            Meridian::Line {
                radius: self.radius,
                slope: self.slope,
            }
        }
    }

    fn values(&self, form: Form) -> Vec<f64> {
        match form {
            Form::Cylinder => vec![self.radius],
            Form::Cone => vec![self.radius, self.slope],
            Form::Sphere => vec![self.height, self.tube],
            Form::Torus => vec![self.radius, self.height, self.tube],
        }
    }

    fn moved(&mut self, form: Form, step: &[f64]) {
        let at = |index: usize| step.get(index).copied().unwrap_or(0.0);

        match form {
            Form::Cylinder => self.radius += at(0),

            Form::Cone => {
                self.radius += at(0);
                self.slope += at(1);
            }

            Form::Sphere => {
                self.height += at(0);
                self.tube += at(1);
            }

            Form::Torus => {
                self.radius += at(0);
                self.height += at(1);
                self.tube += at(2);
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Unknown {
    Radius,
    Slope,
    Height,
    Tube,
}

fn column(form: Form, start: usize, unknown: Unknown) -> Option<usize> {
    let offset = match (form, unknown) {
        (Form::Cylinder | Form::Cone | Form::Torus, Unknown::Radius)
        | (Form::Sphere, Unknown::Height) => 0,
        (Form::Cone, Unknown::Slope)
        | (Form::Sphere, Unknown::Tube)
        | (Form::Torus, Unknown::Height) => 1,
        (Form::Torus, Unknown::Tube) => 2,
        _ => return None,
    };

    Some(start + offset)
}

fn point_row(
    form: Form,
    profile: &Profile,
    offset: Point2,
    height: f64,
    column: usize,
    size: usize,
) -> Option<(Vec<f64>, f64)> {
    let mut row = vec![0.0; size];

    let mut set = |index: usize, value: f64| {
        if let Some(slot) = row.get_mut(index) {
            *slot = value;
        }
    };
    let length = offset.length();

    let residual = match form {
        Form::Cylinder | Form::Cone => {
            if length <= f64::MIN_POSITIVE {
                return None;
            }

            set(0, -offset.x / length);
            set(1, -offset.y / length);
            set(column, -1.0);

            if form == Form::Cone {
                set(column + 1, -height);
            }
            length - profile.radius - profile.slope * height
        }

        Form::Sphere => {
            let rise = height - profile.height;
            let distance = length.hypot_libm(rise);

            if distance <= f64::MIN_POSITIVE {
                return None;
            }

            set(0, -offset.x / distance);
            set(1, -offset.y / distance);
            set(column, -rise / distance);
            set(column + 1, -1.0);
            distance - profile.tube
        }

        Form::Torus => {
            let outward = length - profile.radius;
            let rise = height - profile.height;

            let distance = outward.hypot_libm(rise);

            if length <= f64::MIN_POSITIVE || distance <= f64::MIN_POSITIVE {
                return None;
            }

            let spread = outward / distance;

            set(0, -spread * offset.x / length);
            set(1, -spread * offset.y / length);
            set(column, -spread);
            set(column + 1, -rise / distance);
            set(column + 2, -1.0);
            distance - profile.tube
        }
    };

    Some((row, residual))
}

fn tangency_row(
    tangency: &Tangency,
    rounds: &[Coaxial],
    columns: &[usize],
    profiles: &[Profile],
    size: usize,
) -> Option<(Vec<f64>, f64)> {
    let mut row = vec![0.0; size];
    let arc_form = rounds.get(tangency.arc)?.form;
    let arc_column = *columns.get(tangency.arc)?;
    let arc = profiles.get(tangency.arc)?;
    let mut set = |form: Form, start: usize, unknown: Unknown, value: f64| {
        if let Some(slot) = column(form, start, unknown).and_then(|index| row.get_mut(index)) {
            *slot += value;
        }
    };

    set(arc_form, arc_column, Unknown::Tube, -tangency.side);

    let value = match tangency.toward {
        Toward::Level(height) => {
            set(arc_form, arc_column, Unknown::Height, 1.0);
            arc.height - height - tangency.side * arc.tube
        }

        Toward::Round(other) => {
            let line_form = rounds.get(other)?.form;
            let line_column = *columns.get(other)?;
            let line = profiles.get(other)?;

            if line_form.is_arc() {
                return None;
            }

            let stretch = (1.0 + line.slope * line.slope).sqrt();
            let apart = (arc.radius - line.radius - line.slope * arc.height) / stretch;

            set(arc_form, arc_column, Unknown::Radius, stretch.recip());
            set(arc_form, arc_column, Unknown::Height, -line.slope / stretch);
            set(line_form, line_column, Unknown::Radius, -stretch.recip());
            set(
                line_form,
                line_column,
                Unknown::Slope,
                -arc.height / stretch - apart * line.slope / (stretch * stretch),
            );
            apart - tangency.side * arc.tube
        }
    };

    Some((row, value))
}

fn line_row(
    touching: &Touching,
    rounds: &[Coaxial],
    columns: &[usize],
    profiles: &[Profile],
    center: Point2,
    size: usize,
) -> Option<(Vec<f64>, f64)> {
    let form = rounds.get(touching.round)?.form;
    let start = *columns.get(touching.round)?;
    let profile = profiles.get(touching.round)?;
    let line = touching.line;

    if form != Form::Cylinder {
        return None;
    }

    let mut row = vec![0.0; size];

    *row.get_mut(0)? = line.normal.x;
    *row.get_mut(1)? = line.normal.y;
    *row.get_mut(column(form, start, Unknown::Radius)?)? = line.side;

    Some((
        row,
        line.normal.dot(center) + line.side * profile.radius - line.offset,
    ))
}

fn held_row(
    held: &Held,
    rounds: &[Coaxial],
    columns: &[usize],
    profiles: &[Profile],
    size: usize,
) -> Option<(Vec<f64>, f64)> {
    let form = rounds.get(held.round)?.form;
    let start = *columns.get(held.round)?;
    let profile = profiles.get(held.round)?;

    let (unknown, current) = match form {
        Form::Cylinder => (Unknown::Radius, profile.radius),
        Form::Torus | Form::Sphere => (Unknown::Tube, profile.tube),
        Form::Cone => return None,
    };
    let mut row = vec![0.0; size];

    *row.get_mut(column(form, start, unknown)?)? = 1.0;
    Some((row, current - held.value))
}

pub(super) fn coaxial_within(
    frame: &Plane,
    start: Point2,
    rounds: &[Coaxial],
    bounds: Bounds,
) -> Option<(Point2, Vec<Meridian>)> {
    let mut columns = Vec::with_capacity(rounds.len());
    let mut size = 2;

    for round in rounds {
        columns.push(size);
        size += round.form.columns();
    }

    let mut center = start;
    let mut profiles: Vec<Profile> = rounds
        .iter()
        .map(|round| Profile::of(round.start))
        .collect();

    for _ in 0..FITTING_STEPS {
        let mut normal = vec![0.0; size * size];
        let mut gradient = vec![0.0; size];

        for ((round, column), profile) in rounds.iter().zip(&columns).zip(&profiles) {
            for point in round.points {
                let offset = frame.to_local(*point) - center;
                let height = frame.signed_distance(*point);

                if let Some((row, residual)) =
                    point_row(round.form, profile, offset, height, *column, size)
                {
                    accumulate(&mut normal, &mut gradient, &row, residual);
                }
            }
        }

        let step = if bounds.is_empty() {
            damped_solve(size, normal, gradient)?
        } else {
            let tangent = bounds
                .tangencies
                .iter()
                .map(|tangency| tangency_row(tangency, rounds, &columns, &profiles, size));
            let lines = bounds
                .lines
                .iter()
                .map(|line| line_row(line, rounds, &columns, &profiles, center, size));
            let held = bounds
                .held
                .iter()
                .map(|held| held_row(held, rounds, &columns, &profiles, size));

            let constraints = tangent
                .chain(lines)
                .chain(held)
                .collect::<Option<Vec<_>>>()?;

            constrained_solve(size, normal, gradient, &constraints)?
        };
        let moved = Point2::new(step.first().copied()?, step.get(1).copied()?);
        let mut largest = moved.x.abs().max(moved.y.abs());

        center += moved;

        for ((round, column), profile) in rounds.iter().zip(&columns).zip(&mut profiles) {
            let taken = step.get(*column..*column + round.form.columns())?;

            profile.moved(round.form, taken);
            largest = taken
                .iter()
                .fold(largest, |largest, value| largest.max(value.abs()));
        }

        let scale = profiles
            .iter()
            .map(|profile| profile.radius.abs().max(profile.tube.abs()))
            .fold(1.0, f64::max);

        if largest <= SETTLED_STEP * scale {
            break;
        }
    }

    let finite = center.is_finite()
        && rounds.iter().zip(&profiles).all(|(round, profile)| {
            profile
                .values(round.form)
                .iter()
                .all(|value| value.is_finite())
        });

    finite.then(|| {
        (
            center,
            rounds
                .iter()
                .zip(&profiles)
                .map(|(round, profile)| profile.meridian(round.form))
                .collect(),
        )
    })
}

fn constrained_solve(
    size: usize,
    normal: Vec<f64>,
    gradient: Vec<f64>,
    constraints: &[(Vec<f64>, f64)],
) -> Option<Vec<f64>> {
    let total = size + constraints.len();
    let trace: f64 = (0..size)
        .filter_map(|index| normal.get(index * size + index))
        .sum();
    let mut system = vec![0.0; total * total];
    let mut right = vec![0.0; total];

    for row in 0..size {
        for column in 0..size {
            if let (Some(slot), Some(value)) = (
                system.get_mut(row * total + column),
                normal.get(row * size + column),
            ) {
                *slot = *value;
            }
        }

        if let Some(slot) = system.get_mut(row * total + row) {
            *slot += DAMPING * trace.max(f64::MIN_POSITIVE);
        }

        if let (Some(slot), Some(value)) = (right.get_mut(row), gradient.get(row)) {
            *slot = -*value;
        }
    }

    for (index, (coefficients, value)) in constraints.iter().enumerate() {
        let row = size + index;

        for (column, coefficient) in coefficients.iter().enumerate() {
            if let Some(slot) = system.get_mut(row * total + column) {
                *slot = *coefficient;
            }

            if let Some(slot) = system.get_mut(column * total + row) {
                *slot = *coefficient;
            }
        }

        if let Some(slot) = right.get_mut(row) {
            *slot = -value;
        }
    }

    let solved = solve_dense(total, system, right)?;
    Some(solved.into_iter().take(size).collect())
}

pub(super) fn circle_within(
    points: &[Point2],
    tangents: &[TangentLine],
    start: (Point2, f64),
    held: Option<f64>,
) -> Option<(Point2, f64)> {
    let holding = usize::from(held.is_some());

    if tangents.len() + holding > 3 {
        return None;
    }

    let size = 3 + tangents.len() + holding;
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

        if let Some(value) = held {
            let row = 3 + tangents.len();

            if let Some(slot) = system.get_mut(row * size + 2) {
                *slot = 1.0;
            }

            if let Some(slot) = system.get_mut(2 * size + row) {
                *slot = 1.0;
            }

            if let Some(slot) = right.get_mut(row) {
                *slot = value - radius;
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
