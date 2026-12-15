use std::collections::BTreeSet;

use caditor_geometry::{Aabb2, Maths, Point2, Point3, Vector3, larger};

use crate::{
    interrupt::Interrupted,
    surface::Surface,
    tessellation::refinement::{self, RefinedPoint},
    tolerance::SamplingTolerance,
};

const LATTICE: usize = 8;
const MAX_SEGMENTS: usize = 1024;
const MAX_GRID_POINTS: f64 = (1 << 19) as f64;
const FLAT_CURVATURE: f64 = 1e-12;
const FLAT_SEGMENTS: usize = 2;
const SPAN_SAMPLES: usize = 4;
const MAX_LATTICE: usize = 64;
const REFINEMENTS: usize = 4;
const REFINEMENT_MARGIN: f64 = 1.05;
const GRID_SHARE: f64 = 0.7;
const MIN_GROWTH: f64 = 1.1;
const CHECKED_CELLS: usize = 16;
const PLACED_CHECKS: usize = 8;
const COLLAPSED_EDGE: f64 = 1e-9;
const ROUNDING_SLACK: f64 = 1e-9;
const LOCAL_OVERSHOOT: f64 = 1.5;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Spacing {
    lines: Vec<f64>,
    speed: f64,
}

impl Spacing {
    fn uniform(low: f64, high: f64, segments: usize, speed: f64) -> Self {
        let segments = segments.max(1);
        let lines = (0..=segments)
            .map(|line| {
                if line == segments {
                    high
                } else {
                    low + (high - low) * line as f64 / segments as f64
                }
            })
            .collect();
        Self { lines, speed }
    }

    pub(crate) fn segments(&self) -> usize {
        self.lines.len().saturating_sub(1)
    }

    pub(crate) fn line(&self, index: usize) -> Option<f64> {
        self.lines.get(index).copied()
    }

    pub(crate) fn speed(&self) -> f64 {
        self.speed
    }

    pub(super) fn has_extent(&self) -> bool {
        matches!((self.lines.first(), self.lines.last()), (Some(low), Some(high)) if high > low)
    }

    fn cell(&self, index: usize) -> Option<(f64, f64)> {
        Some((self.line(index)?, self.line(index + 1)?))
    }

    pub(crate) fn index(&self, value: f64) -> f64 {
        let last = self.segments();

        if last == 0 {
            return 0.0;
        }

        let span = self
            .lines
            .partition_point(|line| *line <= value)
            .clamp(1, last)
            - 1;
        let Some((low, high)) = self.cell(span) else {
            return 0.0;
        };

        let width = high - low;
        if width > 0.0 {
            span as f64 + (value - low) / width
        } else {
            span as f64
        }
    }

    pub(super) fn at(&self, index: f64) -> f64 {
        let last = self.segments().max(1);
        let span = index.floor().clamp(0.0, (last - 1) as f64) as usize;
        match self.cell(span) {
            Some((low, high)) => low + (high - low) * (index - span as f64),
            None => self.line(0).unwrap_or(0.0),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Density {
    pub u: Spacing,
    pub v: Spacing,
    refined: Vec<RefinedPoint>,
}

impl Density {
    pub(crate) fn index(&self, uv: Point2) -> Point2 {
        Point2::new(self.u.index(uv.x), self.v.index(uv.y))
    }

    pub(crate) fn at(&self, cell: Point2) -> Point2 {
        Point2::new(self.u.at(cell.x), self.v.at(cell.y))
    }

    pub(crate) fn gridded(&self) -> bool {
        self.u.segments() >= 2
            && self.v.segments() >= 2
            && self.u.has_extent()
            && self.v.has_extent()
    }

    pub(crate) fn heap_size(&self) -> usize {
        size_of_val(self.u.lines.as_slice())
            + size_of_val(self.v.lines.as_slice())
            + size_of_val(self.refined.as_slice())
    }

    pub(crate) fn refined(&self) -> &[RefinedPoint] {
        &self.refined
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Grading {
    lattice: Vec<f64>,
    needs: Vec<f64>,
    speed: f64,
}

impl Grading {
    fn new(lattice: Vec<f64>, needs_at_points: &[f64], speed: f64) -> Self {
        let needs = needs_at_points
            .windows(2)
            .map(|pair| match pair {
                [low, high] => low.max(*high),
                _ => 0.0,
            })
            .collect();
        let mut grading = Self {
            lattice,
            needs,
            speed,
        };

        grading.bound_needs();
        grading
    }

    fn bound_needs(&mut self) {
        let (low, high) = self.bounds();

        let most = MAX_SEGMENTS as f64 / (high - low);

        for need in &mut self.needs {
            *need = if need.is_nan() { most } else { need.min(most) };
        }
    }

    fn spans(&self) -> impl Iterator<Item = ((f64, f64), f64)> + '_ {
        self.lattice
            .windows(2)
            .filter_map(|pair| match pair {
                [low, high] => Some((*low, *high)),
                _ => None,
            })
            .zip(self.needs.iter().copied())
    }

    fn needed(&self) -> f64 {
        self.spans()
            .map(|((low, high), need)| need * (high - low))
            .sum()
    }

    fn is_flat(&self) -> bool {
        self.needed() <= 0.0
    }

    fn bounds(&self) -> (f64, f64) {
        let low = self.lattice.first().copied().unwrap_or(0.0);
        (low, self.lattice.last().copied().unwrap_or(low))
    }

    fn spacing(&self, segments: usize) -> Spacing {
        let (low, high) = self.bounds();
        let total = self.needed();

        if !total.is_finite() || total <= 0.0 || segments < 2 {
            return Spacing::uniform(low, high, segments, self.speed);
        }

        let mut lines = Vec::with_capacity(segments + 1);

        lines.push(low);

        let mut spans = self.spans().peekable();
        let mut reached = 0.0;

        for line in 1..segments {
            let target = total * line as f64 / segments as f64;

            while let Some(((start, end), need)) = spans.peek().copied() {
                let measure = need * (end - start);

                if reached + measure >= target && need > 0.0 {
                    let at = start + (target - reached) / need;

                    lines.push(at.clamp(start, end));
                    break;
                }

                reached += measure;
                spans.next();
            }
        }

        lines.push(high);
        lines.dedup();

        if lines.len() < 2 {
            return Spacing::uniform(low, high, 1, self.speed);
        }
        Spacing {
            lines,
            speed: self.speed,
        }
    }

    fn refine(&mut self, current: &Spacing, factor: f64) {
        let spans: Vec<(f64, f64)> = self.spans().map(|(span, _)| span).collect();

        for ((low, high), need) in spans.into_iter().zip(self.needs.iter_mut()) {
            let width = high - low;

            if width > 0.0 {
                let present = (current.index(high) - current.index(low)) / width;

                *need = need.max(present) * factor;
            }
        }

        self.bound_needs();
    }
}

fn lattice(low: f64, high: f64, knots: &[f64]) -> Vec<f64> {
    let mut breaks: Vec<f64> = std::iter::once(low)
        .chain(
            knots
                .iter()
                .copied()
                .filter(|knot| *knot > low && *knot < high),
        )
        .chain(std::iter::once(high))
        .collect();

    breaks.dedup();

    let stride = breaks.len().saturating_sub(1).div_ceil(MAX_LATTICE).max(1);
    let mut kept: Vec<f64> = breaks.iter().copied().step_by(stride).collect();

    kept.push(high);
    kept.dedup();

    let spans = kept.len().saturating_sub(1).max(1);
    let per_span = (MAX_LATTICE / spans).clamp(1, SPAN_SAMPLES);
    let mut values: Vec<f64> = (0..=LATTICE)
        .map(|index| low + (high - low) * index as f64 / LATTICE as f64)
        .collect();

    for pair in kept.windows(2) {
        if let [start, end] = pair {
            values.extend(
                (0..per_span).map(|index| start + (end - start) * index as f64 / per_span as f64),
            );
        }
    }

    values.push(high);
    values.sort_by(f64::total_cmp);
    values.dedup();
    values
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Needs {
    us: Vec<f64>,
    vs: Vec<f64>,
    u: Vec<f64>,
    v: Vec<f64>,
}

impl Needs {
    fn new(us: Vec<f64>, vs: Vec<f64>, least_u_need: f64) -> Self {
        let nodes = us.len() * vs.len();
        Self {
            us,
            vs,
            u: vec![least_u_need; nodes],
            v: vec![0.0; nodes],
        }
    }

    fn node(&self, column: usize, row: usize) -> usize {
        row * self.us.len() + column
    }

    fn bound(&mut self) {
        let most = |lattice: &[f64]| match (lattice.first(), lattice.last()) {
            (Some(low), Some(high)) => MAX_SEGMENTS as f64 / (high - low),
            _ => 0.0,
        };
        let bounded = |need: &mut f64, most: f64| {
            *need = if need.is_nan() { most } else { need.min(most) };
        };
        let (u_most, v_most) = (most(&self.us), most(&self.vs));

        self.u.iter_mut().for_each(|need| bounded(need, u_most));
        self.v.iter_mut().for_each(|need| bounded(need, v_most));
    }

    fn column_needs(&self, column: usize) -> Vec<f64> {
        (0..self.vs.len())
            .filter_map(|row| self.u.get(self.node(column, row)).copied())
            .collect()
    }

    fn row_needs(&self, row: usize) -> Vec<f64> {
        (0..self.us.len())
            .filter_map(|column| self.v.get(self.node(column, row)).copied())
            .collect()
    }

    fn coarse(&self, local: bool) -> (Vec<f64>, Vec<f64>) {
        let pick = |mut needs: Vec<f64>, lattice: &[f64]| {
            if local {
                let floor = match (lattice.first(), lattice.last()) {
                    (Some(low), Some(high)) if high > low => FLAT_SEGMENTS as f64 / (high - low),
                    _ => 0.0,
                };
                cheapest_level(&mut needs, floor)
            } else {
                needs.into_iter().fold(0.0, larger)
            }
        };
        (
            (0..self.us.len())
                .map(|column| pick(self.column_needs(column), &self.us))
                .collect(),
            (0..self.vs.len())
                .map(|row| pick(self.row_needs(row), &self.vs))
                .collect(),
        )
    }

    fn cheaper_coarse(&self) -> (Vec<f64>, Vec<f64>) {
        let tensor = self.coarse(false);
        let local = self.coarse(true);

        if self.estimated_cells(&local) < self.estimated_cells(&tensor) {
            local
        } else {
            tensor
        }
    }

    fn lines(lattice: &[f64], coarse: &[f64]) -> Vec<f64> {
        let floor = match (lattice.first(), lattice.last()) {
            (Some(low), Some(high)) if high > low => FLAT_SEGMENTS as f64 / (high - low),
            _ => 0.0,
        };
        lattice
            .windows(2)
            .zip(coarse.windows(2))
            .map(|pair| match pair {
                ([low, high], [first, second]) => (high - low) * first.max(*second).max(floor),
                _ => 0.0,
            })
            .collect()
    }

    fn estimated_cells(&self, (u_coarse, v_coarse): &(Vec<f64>, Vec<f64>)) -> f64 {
        let columns = Self::lines(&self.us, u_coarse);
        let rows = Self::lines(&self.vs, v_coarse);
        let widths: Vec<f64> = self
            .us
            .windows(2)
            .map(|pair| match pair {
                [low, high] => high - low,
                _ => 0.0,
            })
            .collect();
        let heights: Vec<f64> = self
            .vs
            .windows(2)
            .map(|pair| match pair {
                [low, high] => high - low,
                _ => 0.0,
            })
            .collect();

        let mut total = 0.0;

        for (row, (across, height)) in rows.iter().zip(&heights).enumerate() {
            for (column, (along, width)) in columns.iter().zip(&widths).enumerate() {
                let coarse = along * across;
                let ratio = (self.span_need(&self.u, column, row) * width / along)
                    .max(self.span_need(&self.v, column, row) * height / across);

                total += if ratio > 1.0 {
                    coarse * (2.0 * ratio.log2_libm().ceil()).exp2_libm()
                } else {
                    coarse
                };
            }
        }
        total
    }

    fn spans(lattice: &[f64], low: f64, high: f64) -> impl Iterator<Item = (usize, f64)> + '_ {
        let last = lattice.len().saturating_sub(2);
        let first = lattice
            .partition_point(|node| *node <= low)
            .saturating_sub(1)
            .min(last);
        let final_span = lattice
            .partition_point(|node| *node < high)
            .saturating_sub(1)
            .min(last);

        (first..=final_span).filter_map(move |span| {
            let (start, end) = (*lattice.get(span)?, *lattice.get(span + 1)?);
            Some((span, (end.min(high) - start.max(low)).max(0.0)))
        })
    }

    fn span_need(&self, needs: &[f64], column: usize, row: usize) -> f64 {
        [(0, 0), (1, 0), (0, 1), (1, 1)]
            .into_iter()
            .filter_map(|(right, up)| needs.get(self.node(column + right, row + up)).copied())
            .fold(0.0, larger)
    }

    pub(super) fn cells_needed(&self, low: Point2, high: Point2) -> [f64; 2] {
        let columns: Vec<(usize, f64)> = Self::spans(&self.us, low.x, high.x).collect();
        let rows: Vec<(usize, f64)> = Self::spans(&self.vs, low.y, high.y).collect();

        let along_u = columns
            .iter()
            .map(|(column, width)| {
                width
                    * rows
                        .iter()
                        .map(|(row, _)| self.span_need(&self.u, *column, *row))
                        .fold(0.0, larger)
            })
            .sum();
        let along_v = rows
            .iter()
            .map(|(row, height)| {
                height
                    * columns
                        .iter()
                        .map(|(column, _)| self.span_need(&self.v, *column, *row))
                        .fold(0.0, larger)
            })
            .sum();
        [along_u, along_v]
    }
}

fn cheapest_level(values: &mut [f64], floor: f64) -> f64 {
    values.sort_by(|first, second| second.total_cmp(first));

    let share = 1.0 / values.len().max(1) as f64;
    let local = |value: f64, base: f64| {
        if base > 0.0 {
            let halvings = (value / base).log2_libm().ceil();
            base * ((2.0 * halvings).exp2_libm() - 1.0)
        } else {
            value * LOCAL_OVERSHOOT
        }
    };

    let cost = |level: f64| {
        let base = level.max(floor);
        base + values
            .iter()
            .take_while(|value| **value > level)
            .map(|value| share * local(*value, base))
            .sum::<f64>()
    };

    values
        .iter()
        .copied()
        .chain([0.0])
        .filter(|value| value.is_finite())
        .map(|level| (cost(level), level))
        .min_by(|first, second| first.0.total_cmp(&second.0))
        .map_or(0.0, |(_, level)| level)
}

fn measured(surface: &Surface) -> bool {
    matches!(
        surface,
        Surface::BSpline(_)
            | Surface::Revolution(_)
            | Surface::Extrusion(_)
            | Surface::Cone(_)
            | Surface::Sphere(_)
            | Surface::Torus(_)
    )
}

struct Sampled {
    needs: Needs,
    u_speed: f64,
    v_speed: f64,
}

fn sampled(surface: &Surface, bounds: Aabb2, tolerance: &SamplingTolerance) -> Sampled {
    let (u_knots, v_knots): (&[f64], &[f64]) = match surface {
        Surface::BSpline(spline) => (spline.u_knots(), spline.v_knots()),
        _ => (&[], &[]),
    };
    let us = lattice(bounds.min().x, bounds.max().x, u_knots);
    let vs = lattice(bounds.min().y, bounds.max().y, v_knots);
    let least_u_need = if turns_with_u(surface) {
        1.0 / tolerance.angle()
    } else {
        0.0
    };

    let mut needs = Needs::new(us.clone(), vs.clone(), least_u_need);
    let (mut u_speeds, mut v_speeds, mut count) = (0.0, 0.0, 0.0);

    for (row, v) in vs.iter().enumerate() {
        for (column, u) in us.iter().enumerate() {
            let node = needs.node(column, row);
            let derivatives = surface.evaluate(*u, *v);
            let (u_speed, v_speed) = (derivatives.du.length(), derivatives.dv.length());

            if !u_speed.is_finite() || !v_speed.is_finite() {
                continue;
            }

            u_speeds += u_speed;
            v_speeds += v_speed;
            count += 1.0;

            let Some(normal) = derivatives.normal().or_else(|| surface.normal(*u, *v)) else {
                continue;
            };
            let twist = if u_speed > 0.0 && v_speed > 0.0 {
                derivatives.duv.dot(normal).abs() / (u_speed * v_speed)
            } else {
                0.0
            };

            if u_speed > 0.0
                && let Some(u_need) = needs.u.get_mut(node)
            {
                let curvature = derivatives.duu.dot(normal).abs() / (u_speed * u_speed);

                *u_need = u_need.max(u_speed / step_for(curvature.max(twist), tolerance));
            }

            if v_speed > 0.0
                && let Some(v_need) = needs.v.get_mut(node)
            {
                let curvature = derivatives.dvv.dot(normal).abs() / (v_speed * v_speed);

                *v_need = v_need.max(v_speed / step_for(curvature.max(twist), tolerance));
            }
        }
    }

    needs.bound();
    Sampled {
        needs,
        u_speed: scale(u_speeds, count),
        v_speed: scale(v_speeds, count),
    }
}

pub(crate) fn density(
    surface: &Surface,
    bounds: Aabb2,
    tolerance: &SamplingTolerance,
) -> Result<Density, Interrupted> {
    let Sampled {
        needs,
        u_speed,
        v_speed,
    } = sampled(surface, bounds, tolerance);

    let measured = measured(surface);
    let coarse = if measured {
        needs.cheaper_coarse()
    } else {
        needs.coarse(false)
    };
    planned(surface, &needs, (u_speed, v_speed), coarse, tolerance)
}

fn planned(
    surface: &Surface,
    needs: &Needs,
    (u_speed, v_speed): (f64, f64),
    (u_needs, v_needs): (Vec<f64>, Vec<f64>),
    tolerance: &SamplingTolerance,
) -> Result<Density, Interrupted> {
    let measured = measured(surface);
    let mut u = Grading::new(needs.us.clone(), &u_needs, u_speed);
    let mut v = Grading::new(needs.vs.clone(), &v_needs, v_speed);
    let mut u_segments = segments(u.needed());
    let mut v_segments = segments(v.needed());

    if u.is_flat() && v_segments > 1 {
        u_segments = FLAT_SEGMENTS;
    }

    if v.is_flat() && u_segments > 1 {
        v_segments = FLAT_SEGMENTS;
    }

    let mut found = Density {
        u: u.spacing(u_segments),
        v: v.spacing(v_segments),
        refined: Vec::new(),
    };
    let allowed = tolerance.chord() * GRID_SHARE;

    for _ in 0..if measured { REFINEMENTS } else { 0 } {
        let growth = growth(surface, &found, allowed);

        if growth.u <= 1.0 && growth.v <= 1.0 {
            break;
        }

        u.refine(&found.u, growth.u);
        v.refine(&found.v, growth.v);
        found = Density {
            u: u.spacing(segments(u.needed())),
            v: v.spacing(segments(v.needed())),
            refined: Vec::new(),
        };
    }

    let total = found.u.segments() as f64 * found.v.segments() as f64;

    if total > MAX_GRID_POINTS {
        let shrink = (MAX_GRID_POINTS / total).sqrt();

        return Ok(Density {
            u: u.spacing(segments(found.u.segments() as f64 * shrink)),
            v: v.spacing(segments(found.v.segments() as f64 * shrink)),
            refined: Vec::new(),
        });
    }

    if !measured || !found.u.has_extent() || !found.v.has_extent() {
        return Ok(found);
    }

    if found.gridded() {
        found.refined = refinement::refine(surface, &found, needs, allowed)?;
        return Ok(found);
    }

    let mut gridded = Density {
        u: u.spacing(found.u.segments().max(FLAT_SEGMENTS)),
        v: v.spacing(found.v.segments().max(FLAT_SEGMENTS)),
        refined: Vec::new(),
    };

    gridded.refined = refinement::refine(surface, &gridded, needs, allowed)?;
    Ok(if gridded.refined.is_empty() {
        found
    } else {
        gridded
    })
}

#[cfg(test)]
pub(super) fn uniform(bounds: Aabb2, segments: usize) -> Density {
    Density {
        u: Spacing::uniform(bounds.min().x, bounds.max().x, segments, 1.0),
        v: Spacing::uniform(bounds.min().y, bounds.max().y, segments, 1.0),
        refined: Vec::new(),
    }
}

#[cfg(test)]
pub(super) fn with_needs(
    surface: &Surface,
    bounds: Aabb2,
    tolerance: &SamplingTolerance,
) -> (Density, Needs, f64) {
    (
        density(surface, bounds, tolerance).unwrap(),
        sampled(surface, bounds, tolerance).needs,
        tolerance.chord() * GRID_SHARE,
    )
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Growth {
    u: f64,
    v: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct CellDeviation {
    along_u: f64,
    along_v: f64,
    across: f64,
}

impl CellDeviation {
    pub(super) fn worst(&self) -> f64 {
        self.along_u.max(self.along_v).max(self.across)
    }

    pub(super) fn bows(&self, allowed: f64) -> (f64, f64) {
        let twisted = self.across > allowed
            && self.across > REFINEMENT_MARGIN * self.along_u.max(self.along_v);
        let across = if twisted { self.across } else { 0.0 };
        (self.along_u.max(across), self.along_v.max(across))
    }
}

fn checked_cells(spacing: &Spacing) -> BTreeSet<usize> {
    let count = spacing.segments();
    let stride = (count / CHECKED_CELLS).max(1);

    let mut cells: BTreeSet<usize> = (0..count).step_by(stride).collect();

    if let (Some(low), Some(high)) = (spacing.line(0), spacing.line(count)) {
        for place in 0..PLACED_CHECKS {
            let at = low + (high - low) * (place as f64 + 0.5) / PLACED_CHECKS as f64;
            let index = spacing.index(at).floor();

            if index.is_finite() && index >= 0.0 {
                cells.insert((index as usize).min(count.saturating_sub(1)));
            }
        }
    }
    cells
}

fn cells_of(density: &Density) -> impl Iterator<Item = ((f64, f64), (f64, f64))> + '_ {
    let columns = checked_cells(&density.u);
    let rows = checked_cells(&density.v);
    rows.into_iter()
        .filter_map(|row| density.v.cell(row))
        .flat_map(move |v| {
            columns
                .clone()
                .into_iter()
                .filter_map(|column| density.u.cell(column))
                .map(move |u| (u, v))
        })
}

fn growth(surface: &Surface, density: &Density, allowed: f64) -> Growth {
    let factor =
        |deviation: f64| ((deviation / allowed).sqrt() * REFINEMENT_MARGIN).max(MIN_GROWTH);
    let (mut u_factors, mut v_factors) = (Vec::new(), Vec::new());

    for ((u_low, u_high), (v_low, v_high)) in cells_of(density) {
        let deviation = cell_deviation(
            surface,
            Point2::new(u_low, v_low),
            Point2::new(u_high, v_high),
        );

        if !deviation.worst().is_finite() {
            continue;
        }

        let (along_u, along_v) = deviation.bows(allowed);

        u_factors.push(if along_u > allowed {
            factor(along_u)
        } else {
            1.0
        });
        v_factors.push(if along_v > allowed {
            factor(along_v)
        } else {
            1.0
        });
    }
    Growth {
        u: cheapest_level(&mut u_factors, 1.0).max(1.0),
        v: cheapest_level(&mut v_factors, 1.0).max(1.0),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Sample {
    point: Point3,
    normal: Option<Vector3>,
}

impl Sample {
    pub(super) fn at(surface: &Surface, uv: Point2) -> Self {
        let derivatives = surface.evaluate(uv.x, uv.y);
        Self {
            point: derivatives.point,
            normal: surface.normal_evaluated(uv.x, uv.y, &derivatives),
        }
    }

    pub(super) fn point(&self) -> Point3 {
        self.point
    }

    fn bow(&self, chords: &[(Point3, Point3)]) -> f64 {
        chords
            .iter()
            .map(|(from, to)| {
                let offset = self.point - (*from + *to) * 0.5;
                self.normal
                    .map_or(offset.length(), |normal| offset.dot(normal).abs())
            })
            .fold(0.0, larger)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Middle {
    Low,
    High,
    Left,
    Right,
    Centre,
}

impl Middle {
    pub(super) fn halves(self) -> (u32, u32) {
        match self {
            Self::Low => (1, 0),
            Self::High => (1, 2),
            Self::Left => (0, 1),
            Self::Right => (2, 1),
            Self::Centre => (1, 1),
        }
    }

    fn place(self) -> (f64, f64) {
        let (right, up) = self.halves();
        (f64::from(right) / 2.0, f64::from(up) / 2.0)
    }
}

pub(super) fn deviation_from(
    [a, b, c, d]: [Point3; 4],
    mut middle: impl FnMut(Middle) -> Sample,
) -> CellDeviation {
    let span = a.distance(d).max(b.distance(c));
    let collapsed = |p: Point3, q: Point3| p.distance(q) <= COLLAPSED_EDGE * span;
    let (low_collapsed, high_collapsed) = (collapsed(a, b), collapsed(c, d));

    let mut along_u: f64 = 0.0;

    if !low_collapsed {
        along_u = along_u.max(middle(Middle::Low).bow(&[(a, b)]));
    }

    if !high_collapsed {
        along_u = along_u.max(middle(Middle::High).bow(&[(c, d)]));
    }

    let along_v = middle(Middle::Left)
        .bow(&[(a, c)])
        .max(middle(Middle::Right).bow(&[(b, d)]));
    let across = if low_collapsed || high_collapsed {
        0.0
    } else {
        middle(Middle::Centre).bow(&[(a, d), (b, c)])
    };
    CellDeviation {
        along_u,
        along_v,
        across,
    }
}

pub(super) fn cell_deviation(surface: &Surface, low: Point2, high: Point2) -> CellDeviation {
    let uv = |(u, v): (f64, f64)| low + (high - low) * Point2::new(u, v);
    let corners =
        [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)].map(|place| surface.point_at(uv(place)));

    deviation_from(corners, |middle| Sample::at(surface, uv(middle.place())))
}

fn scale(sum: f64, count: f64) -> f64 {
    let mean = if count > 0.0 { sum / count } else { 0.0 };
    if mean.is_finite() && mean > 0.0 {
        mean
    } else {
        1.0
    }
}

fn turns_with_u(surface: &Surface) -> bool {
    matches!(
        surface,
        Surface::Cylinder(_)
            | Surface::Cone(_)
            | Surface::Sphere(_)
            | Surface::Torus(_)
            | Surface::Revolution(_)
    )
}

fn step_for(curvature: f64, tolerance: &SamplingTolerance) -> f64 {
    if curvature.is_finite() && curvature > FLAT_CURVATURE {
        tolerance.step_on_radius(1.0 / curvature)
    } else {
        f64::INFINITY
    }
}

fn segments(count: f64) -> usize {
    let count = (count * (1.0 - ROUNDING_SLACK)).ceil();
    if count.is_finite() && count >= 1.0 {
        (count as usize).min(MAX_SEGMENTS)
    } else {
        1
    }
}

#[cfg(test)]
mod tests {
    use caditor_geometry::Plane;

    use super::*;
    use crate::{
        fixtures,
        surface::{BSplineSurface, Cylinder},
    };

    fn unit_square() -> Aabb2 {
        Aabb2::from_points([Point2::ZERO, Point2::new(1.0, 1.0)]).unwrap()
    }

    fn worst_cell(surface: &Surface, density: &Density, tolerance: &SamplingTolerance) -> f64 {
        let needs = sampled(surface, unit_square(), tolerance).needs;

        refinement::leaves(surface, density, &needs, tolerance.chord() * GRID_SHARE)
            .into_iter()
            .map(|(low, high)| cell_deviation(surface, low, high).worst())
            .fold(0.0, f64::max)
    }

    #[test]
    fn a_twisted_patch_is_divided_until_its_triangles_follow_it() {
        let saddle = BSplineSurface::new(
            1,
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
            2,
            vec![
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(10.0, 0.0, 0.0),
                Point3::new(0.0, 10.0, 0.0),
                Point3::new(10.0, 10.0, 10.0),
            ],
            None,
        )
        .unwrap();
        let surface = Surface::from(saddle);
        let tolerance = SamplingTolerance::new(0.01, 0.2).unwrap();

        let found = density(&surface, unit_square(), &tolerance).unwrap();

        assert!(
            found.u.segments() > 4 && found.v.segments() > 4,
            "{found:?}"
        );
        assert!(worst_cell(&surface, &found, &tolerance) <= tolerance.chord());
    }

    #[test]
    fn a_small_bump_divides_only_the_rows_and_columns_through_it() {
        let surface = Surface::from(fixtures::bumped_sheet(100.0, 0.0, 41, 2.0));
        let tolerance = SamplingTolerance::new(0.01, 0.2).unwrap();

        let found = density(&surface, unit_square(), &tolerance).unwrap();
        let width = |spacing: &Spacing, index: usize| {
            let (low, high) = spacing.cell(index).unwrap();
            high - low
        };

        let narrowest = (0..found.u.segments())
            .map(|index| width(&found.u, index))
            .fold(f64::INFINITY, f64::min);
        let widest = (0..found.u.segments())
            .map(|index| width(&found.u, index))
            .fold(0.0, f64::max);

        assert!(worst_cell(&surface, &found, &tolerance) <= tolerance.chord());
        assert!(widest > 10.0 * narrowest, "{found:?}");
        assert!(
            found.u.segments() < 150 && found.v.segments() < 150,
            "{} by {}",
            found.u.segments(),
            found.v.segments()
        );
    }

    #[test]
    fn a_bump_between_lattice_nodes_is_found_by_checking_every_cell() {
        let sheet = fixtures::pillow_sheet(100.0, 10.0, 201, 10.0, (55, 103, 1.0));
        let knots = sheet.u_knots().to_vec();
        let surface = Surface::from(sheet);
        let tolerance = SamplingTolerance::new(0.02, 1.0).unwrap();
        let (low, high) = (
            Point2::new(100.0, 52.0) / 198.0,
            Point2::new(104.0, 56.0) / 198.0,
        );

        let inside = |point: Point2| point.cmpgt(low).all() && point.cmplt(high).all();

        let nodes = lattice(0.0, 1.0, &knots);
        let found = density(&surface, unit_square(), &tolerance).unwrap();
        let refined_on_bump = found
            .refined()
            .iter()
            .filter(|point| inside(found.at(point.cell())))
            .count();

        assert!(
            nodes
                .iter()
                .all(|node| (*node <= low.x || *node >= high.x)
                    && (*node <= low.y || *node >= high.y))
        );
        assert!(refined_on_bump > 16, "{refined_on_bump} points on the bump");
        assert!(worst_cell(&surface, &found, &tolerance) <= tolerance.chord());
    }

    #[test]
    fn a_direction_without_curvature_gets_two_cells_whatever_its_length() {
        let cylinder = Surface::Cylinder(Cylinder::new(Plane::XY, 0.5).unwrap());
        let bounds =
            Aabb2::from_points([Point2::ZERO, Point2::new(std::f64::consts::TAU, 1000.0)]).unwrap();
        let tolerance = SamplingTolerance::new(0.25, 0.1).unwrap();

        let found = density(&cylinder, bounds, &tolerance).unwrap();

        assert_eq!(found.v.segments(), FLAT_SEGMENTS);
        assert!(found.u.segments() >= 60, "{found:?}");
        assert!(found.gridded());
    }

    #[test]
    fn a_degenerate_need_at_a_pole_leaves_every_other_span_its_cells() {
        let grading = Grading::new(vec![0.0, 1.0, 2.0, 3.0], &[2e16, 10.0, 10.0, 10.0], 1.0);

        let spacing = grading.spacing(segments(grading.needed()));
        let cells_in = |low: f64, high: f64| spacing.index(high) - spacing.index(low);

        assert!(spacing.segments() <= MAX_SEGMENTS);
        assert!(cells_in(1.0, 2.0) >= 10.0 && cells_in(2.0, 3.0) >= 10.0);
    }

    #[test]
    fn grid_lines_map_to_whole_cell_indices_in_order() {
        let grading = Grading::new(vec![0.0, 1.0, 2.0, 10.0], &[0.0, 8.0, 0.0, 0.0], 1.0);

        let spacing = grading.spacing(segments(grading.needed()));
        let indices: Vec<f64> = (0..=spacing.segments())
            .map(|line| spacing.index(spacing.line(line).unwrap()))
            .collect();

        assert_eq!(spacing.segments(), 16);
        assert_eq!(
            indices,
            (0..=16).map(|line| line as f64).collect::<Vec<_>>()
        );
        assert!(spacing.cell(15).unwrap().1 - spacing.cell(15).unwrap().0 > 4.0);
        assert!(spacing.index(-1.0) < 0.0 && spacing.index(11.0) > 16.0);

        for value in [-1.0, 0.3, 1.5, 1.9, 7.0, 11.0] {
            assert!((spacing.at(spacing.index(value)) - value).abs() < 1e-12);
        }
    }
}
