use std::{collections::BTreeMap, f64::consts::PI};

use caditor_geometry::{Maths, Point2, Point3, Vector3};

use super::{
    HiddenLineError,
    bernstein::{Bernstein, Quadrants},
    contour::{facing, turning_points},
};
use crate::{
    bspline::BSpline,
    curve::Curve,
    interrupt,
    interval::Interval,
    surface::{BSplineSurface, Revolution, Surface},
    tally,
};

pub(super) const FLAT_FACING: f64 = 1e-10;
pub(super) const SAME_LINE: f64 = 1e-9;
const BOUND_SLACK: f64 = FLAT_FACING;
const MAX_SEARCH_DEPTH: usize = 6;
const MAX_SEARCH_POINTS: usize = 4096;
const MAX_BOUNDED_SPANS: usize = 4096;
const MAX_FOUND: usize = 32;
const SEEN_ALONG_AXIS: f64 = 1e-9;
const ON_AXIS: f64 = 1e-9;
const NET_WORK: usize = 2;
const SPAN_WORK: usize = 10;
const RESTRICTION_WORK: usize = 2;
const LINE_WORK: usize = 1;
const CRITICAL_STEP_WORK: usize = 2;
const MAX_CRITICAL_DEPTH: usize = 4;
const MAX_ISOLATION_DEPTH: usize = 2 * MAX_SEARCH_DEPTH;
const MAX_CONIC_TURNS: usize = 4;
const CRITICAL_STEPS: usize = 12;
const CRITICAL_REACH: f64 = 1e-12;
const CRITICAL_EDGE: f64 = 1e-9;
const CRITICAL_APART: f64 = 1e-9;
const BOX_OVERLAP: f64 = 0.125;

pub(super) fn is_positive(surface: &Surface, uv: Point2, toward: Vector3) -> bool {
    facing(surface, uv, toward) >= -FLAT_FACING
}

pub(super) struct Lattice<'a> {
    pub surface: &'a Surface,
    pub toward: Vector3,
    pub us: &'a [f64],
    pub vs: &'a [f64],
    pub positive: &'a [bool],
    pub wraps_u: bool,
}

impl Lattice<'_> {
    fn sign(&self, column: usize, row: usize) -> Option<bool> {
        self.positive.get(row * self.us.len() + column).copied()
    }

    fn node(&self, column: usize, row: usize) -> Option<Point2> {
        Some(Point2::new(*self.us.get(column)?, *self.vs.get(row)?))
    }

    fn settled(&self, column: usize, row: usize) -> Option<bool> {
        let first = self.sign(column, row)?;
        let columns = column.saturating_sub(1)..=(column + 2).min(self.us.len().saturating_sub(1));
        let rows = row.saturating_sub(1)..=(row + 2).min(self.vs.len().saturating_sub(1));

        rows.flat_map(|row| columns.clone().map(move |column| (column, row)))
            .all(|(column, row)| self.sign(column, row) == Some(first))
            .then_some(first)
    }
}

struct Budget {
    points: usize,
}

impl Budget {
    fn spend(&mut self) -> bool {
        match self.points.checked_sub(1) {
            Some(left) => {
                self.points = left;
                tally::add_searched(1);
                true
            }

            None => false,
        }
    }
}

pub(super) fn missed(lattice: &Lattice<'_>) -> Result<Vec<Point2>, HiddenLineError> {
    let mut budget = Budget {
        points: MAX_SEARCH_POINTS,
    };
    match lattice.surface {
        Surface::BSpline(spline) => spline_missed(lattice, spline, &mut budget),
        Surface::Revolution(revolution) => revolution_missed(lattice, revolution, &mut budget),
        _ => Ok(Vec::new()),
    }
}

fn breaks_of(knots: &[f64], domain: Interval) -> Vec<f64> {
    let mut breaks: Vec<f64> = std::iter::once(domain.start())
        .chain(
            knots
                .iter()
                .copied()
                .filter(|knot| *knot > domain.start() && *knot < domain.end()),
        )
        .chain(std::iter::once(domain.end()))
        .collect();

    breaks.dedup();
    breaks
}

fn pieces(low: f64, high: f64, domain: Interval, period: Option<f64>) -> Vec<(f64, f64, f64)> {
    match period {
        Some(period) if period > 0.0 => {
            let shift = ((low - domain.start()) / period).floor() * period;
            let (low, high) = (low - shift, high - shift);

            if high <= domain.end() {
                vec![(low, high, shift)]
            } else {
                vec![
                    (low, domain.end(), shift),
                    (
                        domain.start(),
                        (high - period).min(domain.end()),
                        shift + period,
                    ),
                ]
            }
        }

        _ => vec![(domain.clamp(low), domain.clamp(high), 0.0)],
    }
}

fn spans_over(breaks: &[f64], low: f64, high: f64) -> Vec<(usize, f64, f64)> {
    let first = breaks
        .partition_point(|value| *value <= low)
        .saturating_sub(1);

    breaks
        .windows(2)
        .enumerate()
        .skip(first)
        .take_while(|(_, pair)| pair.first().is_some_and(|start| *start < high))
        .filter_map(|(index, pair)| match pair {
            [start, end] if end > start => {
                let (from, to) = (low.max(*start), high.min(*end));
                (to > from).then(|| {
                    (
                        index,
                        (from - start) / (end - start),
                        (to - start) / (end - start),
                    )
                })
            }

            _ => None,
        })
        .collect()
}

fn crossed(vector: &[Bernstein; 3], toward: Vector3) -> Option<[Bernstein; 3]> {
    let [x, y, z] = vector;
    Some([
        y.scaled(toward.z).plus(&z.scaled(-toward.y))?,
        z.scaled(toward.x).plus(&x.scaled(-toward.z))?,
        x.scaled(toward.y).plus(&y.scaled(-toward.x))?,
    ])
}

fn dot(first: &[Bernstein; 3], second: &[Bernstein; 3]) -> Option<Bernstein> {
    let [a, b, c] = first;
    let [d, e, f] = second;
    a.product(d).plus(&b.product(e))?.plus(&c.product(f))
}

fn spline_facing(
    net: &[[f64; 4]],
    width: usize,
    toward: Vector3,
    rational: bool,
) -> Option<Bernstein> {
    let height = net.len().checked_div(width)?;
    let [x, y, z, w] = net.first()?;

    let origin = (*w > 0.0).then(|| Point3::new(x / w, y / w, z / w))?;

    if !rational {
        let at = |column: usize, row: usize| {
            net.get(column * height + row)
                .map(|[x, y, z, _]| Vector3::new(*x, *y, *z))
        };
        let along_u = (0..height)
            .flat_map(|row| (0..width.saturating_sub(1)).map(move |column| (column, row)))
            .map(|(column, row)| Some(at(column + 1, row)? - at(column, row)?))
            .collect::<Option<Vec<Vector3>>>()?;
        let across_v = (0..height.saturating_sub(1))
            .flat_map(|row| (0..width).map(move |column| (column, row)))
            .map(|(column, row)| Some((at(column, row + 1)? - at(column, row)?).cross(toward)))
            .collect::<Option<Vec<Vector3>>>()?;

        return Bernstein::dot_of(&along_u, width.checked_sub(1)?, &across_v, width);
    }

    let component = |index: usize| {
        let coefficients = (0..height)
            .flat_map(|row| (0..width).map(move |column| (column, row)))
            .map(|(column, row)| {
                let [x, y, z, w] = net.get(column * height + row).copied()?;
                Some(match index {
                    0 => x - w * origin.x,
                    1 => y - w * origin.y,
                    2 => z - w * origin.z,
                    _ => w,
                })
            })
            .collect::<Option<Vec<f64>>>()?;
        Bernstein::new(width, coefficients)
    };
    let point = [component(0)?, component(1)?, component(2)?];
    let along_u = [
        point[0].along_u()?,
        point[1].along_u()?,
        point[2].along_u()?,
    ];
    let along_v = [
        point[0].along_v()?,
        point[1].along_v()?,
        point[2].along_v()?,
    ];

    let across_v = crossed(&along_v, toward)?;
    let turning = dot(&along_u, &across_v)?;
    let weight = component(3)?;
    let across_u = crossed(&along_u, toward)?;
    let leaning_v = dot(&point, &across_v)?;
    let leaning_u = dot(&point, &across_u)?;

    weight
        .product(&turning)
        .plus(&weight.along_u()?.product(&leaning_v).scaled(-1.0))?
        .plus(&weight.along_v()?.product(&leaning_u))
}

fn knot_index(knots: &[f64], degree: usize, count: usize, span: Interval) -> Option<usize> {
    let index = knots
        .partition_point(|knot| *knot <= span.middle())
        .checked_sub(1)?;
    Some(index.clamp(degree, count.checked_sub(1)?))
}

fn hodograph(
    knots: &[f64],
    degree: usize,
    index: usize,
    from: Point3,
    to: Point3,
) -> Option<Vector3> {
    let gap = knots.get(index + degree + 1)? - knots.get(index + 1)?;
    (gap > 0.0).then(|| (to - from) / gap)
}

fn net_bound(spline: &BSplineSurface, u: Interval, v: Interval, toward: Vector3) -> Option<Reach> {
    if spline.weights().is_some() {
        return None;
    }

    let (u_degree, v_degree) = (spline.u_degree(), spline.v_degree());
    let (u_knots, v_knots) = (spline.u_knots(), spline.v_knots());

    let column = knot_index(u_knots, u_degree, spline.columns(), u)?;
    let row = knot_index(v_knots, v_degree, spline.rows(), v)?;

    let (first_column, first_row) = (column.checked_sub(u_degree)?, row.checked_sub(v_degree)?);
    let point = |column: usize, row: usize| spline.control_point(column, row);

    let mut along_u = Vec::with_capacity(u_degree * (v_degree + 1));

    for net_row in first_row..=row {
        for net_column in first_column..column {
            along_u.extend(hodograph(
                u_knots,
                u_degree,
                net_column,
                point(net_column, net_row)?,
                point(net_column + 1, net_row)?,
            ));
        }
    }

    let mut across_v = Vec::with_capacity((u_degree + 1) * v_degree);

    for net_row in first_row..row {
        for net_column in first_column..=column {
            across_v.extend(
                hodograph(
                    v_knots,
                    v_degree,
                    net_row,
                    point(net_column, net_row)?,
                    point(net_column, net_row + 1)?,
                )
                .map(|along| along.cross(toward)),
            );
        }
    }

    if along_u.is_empty() || across_v.is_empty() {
        return None;
    }

    let longest = |vectors: &[Vector3]| {
        vectors
            .iter()
            .fold(0.0_f64, |most, vector| most.max(vector.length()))
    };
    let floor = -BOUND_SLACK * longest(&along_u) * longest(&across_v);
    let mut reach = Reach {
        positive: false,
        negative: false,
    };

    for along in &along_u {
        for across in &across_v {
            let value = along.dot(*across);

            reach.positive |= value > floor;
            reach.negative |= value < floor;
        }
    }
    Some(reach)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Reach {
    positive: bool,
    negative: bool,
}

impl Reach {
    fn holds(self, positive: bool) -> bool {
        if positive {
            self.positive
        } else {
            self.negative
        }
    }
}

struct SpanBound {
    reach: Reach,
    quadrants: Option<Option<Quadrants>>,
    critical: Option<Vec<Critical>>,
}

struct SplineFacing<'a> {
    spline: &'a BSplineSurface,
    toward: Vector3,
    u_breaks: Vec<f64>,
    v_breaks: Vec<f64>,
    spans: BTreeMap<(usize, usize), SpanBound>,
}

impl<'a> SplineFacing<'a> {
    fn new(spline: &'a BSplineSurface, toward: Vector3, low: Point2, high: Point2) -> Option<Self> {
        let u_breaks = breaks_of(spline.u_knots(), spline.u_domain());
        let v_breaks = breaks_of(spline.v_knots(), spline.v_domain());

        let count = |breaks: &[f64], low: f64, high: f64, domain: Interval, period| {
            pieces(low, high, domain, period)
                .iter()
                .map(|(low, high, _)| spans_over(breaks, *low, *high).len())
                .sum::<usize>()
        };
        let spans = count(
            &u_breaks,
            low.x,
            high.x,
            spline.u_domain(),
            spline.u_period(),
        ) * count(
            &v_breaks,
            low.y,
            high.y,
            spline.v_domain(),
            spline.v_period(),
        );

        (spans <= MAX_BOUNDED_SPANS).then_some(Self {
            spline,
            toward,
            u_breaks,
            v_breaks,
            spans: BTreeMap::new(),
        })
    }

    fn span(&self, column: usize, row: usize) -> Option<(Interval, Interval)> {
        let span = |breaks: &[f64], index: usize| {
            Interval::new(*breaks.get(index)?, *breaks.get(index + 1)?)
        };
        Some((span(&self.u_breaks, column)?, span(&self.v_breaks, row)?))
    }

    fn bound(&mut self, column: usize, row: usize) -> &mut SpanBound {
        let (spline, toward) = (self.spline, self.toward);
        let span = self.span(column, row);

        self.spans.entry((column, row)).or_insert_with(|| {
            tally::add_searched(NET_WORK);
            SpanBound {
                reach: span
                    .and_then(|(u, v)| net_bound(spline, u, v, toward))
                    .unwrap_or(Reach {
                        positive: true,
                        negative: true,
                    }),
                quadrants: None,
                critical: None,
            }
        })
    }

    fn quadrants(
        &mut self,
        column: usize,
        row: usize,
        wanted: Option<bool>,
    ) -> Option<&mut Quadrants> {
        let (spline, toward) = (self.spline, self.toward);
        let span = self.span(column, row);
        let bound = self.bound(column, row);

        if wanted.is_some_and(|positive| !bound.reach.holds(positive)) {
            return None;
        }
        bound
            .quadrants
            .get_or_insert_with(|| {
                tally::add_searched(SPAN_WORK);

                let (u, v) = span?;
                spline_facing(
                    &spline.bezier_net(u, v)?,
                    spline.u_degree() + 1,
                    toward,
                    spline.weights().is_some(),
                )
                .map(Quadrants::new)
            })
            .as_mut()
    }

    fn may_hold(&mut self, low: Point2, high: Point2, positive: bool) -> bool {
        let spline = self.spline;
        let u_pieces = pieces(low.x, high.x, spline.u_domain(), spline.u_period());
        let v_pieces = pieces(low.y, high.y, spline.v_domain(), spline.v_period());

        for (u_low, u_high, _) in u_pieces {
            for (v_low, v_high, _) in &v_pieces {
                let columns = spans_over(&self.u_breaks, u_low, u_high);
                let rows = spans_over(&self.v_breaks, *v_low, *v_high);

                for (row, row_low, row_high) in &rows {
                    for (column, column_low, column_high) in &columns {
                        let Some(quadrants) = self.quadrants(*column, *row, Some(positive)) else {
                            continue;
                        };

                        if quadrants.may_hold(
                            (*column_low, *column_high),
                            (*row_low, *row_high),
                            positive,
                            BOUND_SLACK,
                        ) {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    fn reaches_both(&mut self, low: Point2, high: Point2) -> bool {
        let spline = self.spline;
        let mut reach = Reach {
            positive: false,
            negative: false,
        };

        for (u_low, u_high, _) in pieces(low.x, high.x, spline.u_domain(), spline.u_period()) {
            for (v_low, v_high, _) in pieces(low.y, high.y, spline.v_domain(), spline.v_period()) {
                let columns = spans_over(&self.u_breaks, u_low, u_high);

                for (row, _, _) in spans_over(&self.v_breaks, v_low, v_high) {
                    for (column, _, _) in &columns {
                        let span = self.bound(*column, row).reach;

                        reach.positive |= span.positive;
                        reach.negative |= span.negative;
                    }
                }
            }
        }
        reach.positive && reach.negative
    }

    fn critical(
        &mut self,
        column: usize,
        row: usize,
        budget: &mut Budget,
    ) -> Result<&[Critical], HiddenLineError> {
        let found = match self.spans.get(&(column, row)) {
            Some(SpanBound {
                critical: Some(_), ..
            }) => None,

            _ => {
                let polynomial = self
                    .quadrants(column, row, None)
                    .and_then(|quadrants| quadrants.polynomial())
                    .cloned();
                Some(match polynomial {
                    Some(polynomial) => critical_points(&polynomial, budget)?,
                    None => Vec::new(),
                })
            }
        };

        let Some(bound) = self.spans.get_mut(&(column, row)) else {
            return Ok(&[]);
        };

        if let Some(found) = found {
            bound.critical = Some(found);
        }
        Ok(bound.critical.as_deref().unwrap_or(&[]))
    }

    fn extrema(
        &mut self,
        low: Point2,
        high: Point2,
        wanted: Option<bool>,
        budget: &mut Budget,
    ) -> Result<Vec<Point2>, HiddenLineError> {
        let spline = self.spline;
        let u_pieces = pieces(low.x, high.x, spline.u_domain(), spline.u_period());
        let v_pieces = pieces(low.y, high.y, spline.v_domain(), spline.v_period());
        let mut found = Vec::new();

        for (u_low, u_high, u_shift) in u_pieces {
            for (v_low, v_high, v_shift) in &v_pieces {
                let columns = spans_over(&self.u_breaks, u_low, u_high);
                let rows = spans_over(&self.v_breaks, *v_low, *v_high);

                for (row, row_low, row_high) in &rows {
                    for (column, column_low, column_high) in &columns {
                        let Some((u_span, v_span)) = self.span(*column, *row) else {
                            continue;
                        };
                        let within = |at: f64, low: f64, high: f64| {
                            at >= low - CRITICAL_EDGE && at <= high + CRITICAL_EDGE
                        };

                        found.extend(
                            self.critical(*column, *row, budget)?
                                .iter()
                                .filter(|critical| {
                                    within(critical.point.x, *column_low, *column_high)
                                        && within(critical.point.y, *row_low, *row_high)
                                        && (!critical.turning
                                            || wanted.is_none_or(|positive| {
                                                (critical.value > 0.0) == positive
                                            }))
                                })
                                .map(|critical| {
                                    Point2::new(
                                        u_span.at(critical.point.x) + u_shift,
                                        v_span.at(critical.point.y) + v_shift,
                                    )
                                }),
                        );
                    }
                }
            }
        }
        Ok(found)
    }
}

struct Slopes {
    facing: Bernstein,
    along_u: Bernstein,
    along_v: Bernstein,
    along_uu: Option<Bernstein>,
    along_uv: Option<Bernstein>,
    along_vv: Option<Bernstein>,
}

impl Slopes {
    fn of(facing: &Bernstein) -> Option<Self> {
        let along_u = facing.slope_u()?;
        let along_v = facing.slope_v()?;
        Some(Self {
            facing: facing.clone(),
            along_uu: along_u.slope_u(),
            along_uv: along_u.slope_v(),
            along_vv: along_v.slope_v(),
            along_u,
            along_v,
        })
    }

    fn critical_point(&self, start: Point2) -> Option<Critical> {
        let at = |polynomial: &Option<Bernstein>, point: Point2| {
            polynomial
                .as_ref()
                .map_or(0.0, |polynomial| polynomial.value(point.x, point.y))
        };
        let mut point = start;

        for _ in 0..CRITICAL_STEPS {
            tally::add_searched(CRITICAL_STEP_WORK);

            let (slope_u, slope_v) = (
                self.along_u.value(point.x, point.y),
                self.along_v.value(point.x, point.y),
            );
            let (bend_uu, bend_uv, bend_vv) = (
                at(&self.along_uu, point),
                at(&self.along_uv, point),
                at(&self.along_vv, point),
            );

            let determinant = bend_uu * bend_vv - bend_uv * bend_uv;

            if determinant == 0.0 || !determinant.is_finite() {
                return None;
            }

            let step = Point2::new(
                (bend_vv * slope_u - bend_uv * slope_v) / determinant,
                (bend_uu * slope_v - bend_uv * slope_u) / determinant,
            );

            point -= step;

            if !point.is_finite() {
                return None;
            }

            if step.length() <= CRITICAL_REACH {
                return Some(Critical {
                    point,
                    turning: determinant > 0.0,
                    value: self.facing.value(point.x, point.y),
                });
            }
        }
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Critical {
    point: Point2,
    turning: bool,
    value: f64,
}

fn within_span(point: Point2) -> bool {
    let inside = |at: f64| (-CRITICAL_EDGE..=1.0 + CRITICAL_EDGE).contains(&at);
    inside(point.x) && inside(point.y)
}

fn critical_points(
    facing: &Bernstein,
    budget: &mut Budget,
) -> Result<Vec<Critical>, HiddenLineError> {
    let Some(slopes) = Slopes::of(facing) else {
        return Ok(Vec::new());
    };
    let (u_degree, v_degree) = facing.degrees();
    let floor = BOUND_SLACK * facing.magnitude();

    let (floor_u, floor_v) = (floor * u_degree as f64, floor * v_degree as f64);

    let mut found: Vec<Critical> = Vec::new();
    let keep = |critical: Critical, found: &mut Vec<Critical>| {
        let kept = critical.value.abs() > floor
            && within_span(critical.point)
            && found
                .iter()
                .all(|known| known.point.distance(critical.point) > CRITICAL_APART);

        if kept {
            found.push(critical);
        }
    };

    for (edge, across) in [(0.0, true), (1.0, true), (0.0, false), (1.0, false)] {
        tally::add_searched(2 * LINE_WORK);

        let (crossing, line) = if across {
            (slopes.along_u.at_u(edge), slopes.along_v.at_u(edge))
        } else {
            (slopes.along_v.at_v(edge), slopes.along_u.at_v(edge))
        };

        let (Some(crossing), Some(line)) = (crossing, line) else {
            continue;
        };
        let crossing_floor = if across { floor_u } else { floor_v };

        if !crossing.may_vanish(crossing_floor) {
            continue;
        }

        for root in isolated(&line, budget)? {
            let middle = 0.5 * (root.low + root.high);
            let start = if across {
                Point2::new(edge, middle)
            } else {
                Point2::new(middle, edge)
            };

            if let Some(critical) = slopes.critical_point(start) {
                keep(critical, &mut found);
            }
        }
    }

    let mut pending = vec![((0.0, 1.0), (0.0, 1.0), 0_usize)];

    while let Some((across, along, depth)) = pending.pop() {
        if !budget.spend() {
            break;
        }

        interrupt::check()?;
        tally::add_searched(2 * RESTRICTION_WORK);

        let widened = |(low, high): (f64, f64)| {
            let margin = BOX_OVERLAP * (high - low);
            ((low - margin).max(0.0), (high + margin).min(1.0))
        };
        let slope_u = slopes.along_u.restricted(widened(across), widened(along));
        let slope_v = slopes.along_v.restricted(widened(across), widened(along));

        if !slope_u.may_change_sign(floor_u) || !slope_v.may_change_sign(floor_v) {
            continue;
        }

        if depth < MAX_CRITICAL_DEPTH {
            let (u_middle, v_middle) = (0.5 * (across.0 + across.1), 0.5 * (along.0 + along.1));

            for (across, along) in [
                ((across.0, u_middle), (along.0, v_middle)),
                ((u_middle, across.1), (along.0, v_middle)),
                ((across.0, u_middle), (v_middle, along.1)),
                ((u_middle, across.1), (v_middle, along.1)),
            ] {
                pending.push((across, along, depth + 1));
            }

            continue;
        }

        let start = Point2::new(0.5 * (across.0 + across.1), 0.5 * (along.0 + along.1));

        if let Some(critical) = slopes.critical_point(start) {
            keep(critical, &mut found);
        }
    }
    Ok(found)
}

fn spline_missed(
    lattice: &Lattice<'_>,
    spline: &BSplineSurface,
    budget: &mut Budget,
) -> Result<Vec<Point2>, HiddenLineError> {
    let (Some(low), Some(high)) = (
        lattice.node(0, 0),
        lattice.node(
            lattice.us.len().saturating_sub(1),
            lattice.vs.len().saturating_sub(1),
        ),
    ) else {
        return Ok(Vec::new());
    };

    let Some(mut bound) = SplineFacing::new(spline, lattice.toward, low, high) else {
        return Ok(Vec::new());
    };
    let apart = SAME_LINE * low.distance(high);
    let mut found: Vec<Point2> = Vec::new();

    for row in 0..lattice.vs.len().saturating_sub(1) {
        interrupt::check()?;

        for column in 0..lattice.us.len().saturating_sub(1) {
            if found.len() >= MAX_FOUND || budget.points == 0 {
                return Ok(found);
            }

            let (Some(low), Some(high)) =
                (lattice.node(column, row), lattice.node(column + 1, row + 1))
            else {
                continue;
            };

            let points = match lattice.settled(column, row) {
                Some(class) => match cell_search(lattice, &mut bound, low, high, !class, budget)? {
                    Some(point) => {
                        let extrema = bound.extrema(low, high, Some(!class), budget)?;
                        if extrema.is_empty() {
                            vec![point]
                        } else {
                            extrema
                        }
                    }

                    None => Vec::new(),
                },
                None if bound.reaches_both(low, high) => bound.extrema(low, high, None, budget)?,
                None => Vec::new(),
            };

            for point in points {
                if found.iter().all(|known| known.distance(point) > apart) {
                    found.push(point);
                }
            }
        }
    }

    found.truncate(MAX_FOUND);
    Ok(found)
}

fn cell_search(
    lattice: &Lattice<'_>,
    bound: &mut SplineFacing<'_>,
    low: Point2,
    high: Point2,
    wanted: bool,
    budget: &mut Budget,
) -> Result<Option<Point2>, HiddenLineError> {
    let mut pending = vec![(low, high, 0_usize)];

    while let Some((low, high, depth)) = pending.pop() {
        if !bound.may_hold(low, high, wanted) {
            continue;
        }

        if !budget.spend() {
            return Ok(None);
        }

        interrupt::check()?;

        let middle = low.lerp(high, 0.5);

        if is_positive(lattice.surface, middle, lattice.toward) == wanted {
            return Ok(Some(middle));
        }

        if depth < MAX_SEARCH_DEPTH {
            for (from, to) in [
                (low, middle),
                (Point2::new(middle.x, low.y), Point2::new(high.x, middle.y)),
                (Point2::new(low.x, middle.y), Point2::new(middle.x, high.y)),
                (middle, high),
            ] {
                pending.push((from, to, depth + 1));
            }
        }
    }
    Ok(None)
}

struct Meridian {
    radial: Vector3,
    turned: Vector3,
}

fn meridian_of(revolution: &Revolution, v_low: f64, v_high: f64) -> Option<Meridian> {
    let axis = revolution.axis_direction();

    [0.5, 0.0, 1.0, 0.25, 0.75]
        .into_iter()
        .map(|share| v_low + (v_high - v_low) * share)
        .find_map(|v| {
            let point = revolution.evaluate(0.0, v).point;
            let offset = point - revolution.axis_point(point);

            let radial = (offset.length() > ON_AXIS * (1.0 + point.length()))
                .then(|| offset.try_normalize())
                .flatten()?;
            Some(Meridian {
                radial,
                turned: axis.cross(radial),
            })
        })
}

pub(super) fn meridians(
    surface: &Surface,
    toward: Vector3,
    (u_low, u_high): (f64, f64),
    (v_low, v_high): (f64, f64),
) -> Vec<f64> {
    let Surface::Revolution(revolution) = surface else {
        return Vec::new();
    };
    let axis = revolution.axis_direction();
    let across = toward - axis * toward.dot(axis);

    if across.length() <= SEEN_ALONG_AXIS {
        return Vec::new();
    }

    let Some(meridian) = meridian_of(revolution, v_low, v_high) else {
        return Vec::new();
    };
    let facing_most = toward
        .dot(meridian.turned)
        .atan2_libm(toward.dot(meridian.radial));
    [facing_most, facing_most + PI]
        .into_iter()
        .map(|angle| u_low + (angle - u_low).rem_euclid(2.0 * PI))
        .filter(|angle| *angle < u_high)
        .collect()
}

struct ProfileFacing<'a> {
    profile: &'a BSpline<Point3>,
    origin: Point3,
    meridian: Meridian,
    axis: Vector3,
    breaks: Vec<f64>,
    spans: BTreeMap<usize, Option<[Bernstein; 4]>>,
}

fn profile_terms(
    span: &BSpline<Point3>,
    origin: Point3,
    meridian: &Meridian,
    axis: Vector3,
) -> Option<[Bernstein; 4]> {
    let weights = span.weights();
    let weight = |index: usize| weights.and_then(|weights| weights.get(index)).copied();
    let line = |measure: &dyn Fn(Point3, f64) -> f64| {
        Bernstein::line(
            span.control_points()
                .iter()
                .enumerate()
                .map(|(index, point)| measure(*point, weight(index).unwrap_or(1.0)))
                .collect(),
        )
    };
    let radius = line(&|point, weight| weight * (point - origin).dot(meridian.radial))?;
    let height = line(&|point, weight| weight * (point - origin).dot(axis))?;

    let (rising, widening) = if weights.is_some() {
        let weight = line(&|_, weight| weight)?;
        let weight_slope = weight.along_u()?;
        (
            height
                .along_u()?
                .product(&weight)
                .plus(&height.product(&weight_slope).scaled(-1.0))?,
            radius
                .along_u()?
                .product(&weight)
                .plus(&radius.product(&weight_slope).scaled(-1.0))?,
        )
    } else {
        (height.along_u()?, radius.along_u()?)
    };
    Some([radius, rising, widening, height])
}

impl<'a> ProfileFacing<'a> {
    fn new(revolution: &'a Revolution, meridian: Meridian) -> Option<Self> {
        let Curve::BSpline(profile) = revolution.profile() else {
            return None;
        };
        Some(Self {
            profile,
            origin: revolution.axis_origin(),
            meridian,
            axis: revolution.axis_direction(),
            breaks: breaks_of(profile.knots(), profile.domain()),
            spans: BTreeMap::new(),
        })
    }

    fn roots(
        &mut self,
        rows: &[f64],
        along: f64,
        up: f64,
        budget: &mut Budget,
    ) -> Result<Vec<Root>, HiddenLineError> {
        let (profile, origin, axis) = (self.profile, self.origin, self.axis);
        let mut roots = Vec::new();

        for pair in rows.windows(2) {
            let [low, high] = pair else {
                continue;
            };
            let low = profile.domain().clamp(*low);
            let high = profile.domain().clamp(*high);

            for (index, from, to) in spans_over(&self.breaks, low, high) {
                let breaks = &self.breaks;
                let meridian = &self.meridian;

                let terms = self.spans.entry(index).or_insert_with(|| {
                    tally::add_searched(SPAN_WORK);

                    let span = Interval::new(*breaks.get(index)?, *breaks.get(index + 1)?)?;
                    profile_terms(&profile.restricted(span)?, origin, meridian, axis)
                });
                let Some([radius, rising, widening, _]) = terms.as_ref() else {
                    continue;
                };
                let Some(span) = breaks
                    .get(index)
                    .zip(breaks.get(index + 1))
                    .and_then(|(start, end)| Interval::new(*start, *end))
                else {
                    continue;
                };

                let Some(facing) = rising
                    .scaled(along)
                    .plus(&widening.scaled(-up))
                    .map(|slope| radius.product(&slope).restricted((from, to), (0.0, 1.0)))
                else {
                    continue;
                };

                roots.extend(isolated(&facing, budget)?.into_iter().map(|root| Root {
                    low: span.at(from + (to - from) * root.low),
                    high: span.at(from + (to - from) * root.high),
                    unclear: root.unclear,
                }));
            }
        }
        Ok(roots)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Root {
    low: f64,
    high: f64,
    unclear: bool,
}

fn isolated(facing: &Bernstein, budget: &mut Budget) -> Result<Vec<Root>, HiddenLineError> {
    let floor = BOUND_SLACK * facing.magnitude();
    let mut roots = Vec::new();
    let mut pending = vec![(0.0, 1.0, 0_usize)];

    while let Some((low, high, depth)) = pending.pop() {
        if !budget.spend() {
            break;
        }

        interrupt::check()?;
        tally::add_searched(LINE_WORK);

        match facing
            .restricted((low, high), (0.0, 1.0))
            .sign_changes(floor)
        {
            0 => {}
            1 => roots.push(Root {
                low,
                high,
                unclear: false,
            }),

            _ if depth < MAX_ISOLATION_DEPTH => {
                let middle = 0.5 * (low + high);

                pending.push((middle, high, depth + 1));
                pending.push((low, middle, depth + 1));
            }

            _ => roots.push(Root {
                low,
                high,
                unclear: true,
            }),
        }
    }
    Ok(roots)
}

struct ConicFacing {
    centre: f64,
    radial: [f64; 2],
    rising: [f64; 2],
}

impl ConicFacing {
    fn new(revolution: &Revolution, meridian: &Meridian) -> Option<Self> {
        let (centre, along_x, along_y) = match revolution.profile() {
            Curve::Circle(circle) => {
                let frame = circle.frame();
                (
                    circle.center(),
                    frame.x_axis() * circle.radius(),
                    frame.y_axis() * circle.radius(),
                )
            }

            Curve::Ellipse(ellipse) => {
                let frame = ellipse.frame();
                (
                    ellipse.center(),
                    frame.x_axis() * ellipse.major_radius(),
                    frame.y_axis() * ellipse.minor_radius(),
                )
            }

            _ => return None,
        };
        let axis = revolution.axis_direction();
        Some(Self {
            centre: (centre - revolution.axis_origin()).dot(meridian.radial),
            radial: [along_x.dot(meridian.radial), along_y.dot(meridian.radial)],
            rising: [along_x.dot(axis), along_y.dot(axis)],
        })
    }

    fn roots(&self, (low, high): (f64, f64), along: f64, up: f64) -> Vec<Root> {
        let [radial_cos, radial_sin] = self.radial;
        let [rising_cos, rising_sin] = self.rising;

        let reach = radial_cos.hypot_libm(radial_sin) + rising_cos.hypot_libm(rising_sin);

        let floor = BOUND_SLACK * reach * (along.abs() + up.abs());
        let (sine, cosine) = (
            up * radial_cos - along * rising_cos,
            along * rising_sin - up * radial_sin,
        );
        let mut starts = Vec::new();

        if sine.hypot_libm(cosine) > floor {
            starts.push(((-cosine).atan2_libm(sine), PI));
        }

        let spread = radial_cos.hypot_libm(radial_sin);

        if spread > self.centre.abs() + BOUND_SLACK * reach {
            let turn = radial_sin.atan2_libm(radial_cos);
            let apart = (-self.centre / spread).acos_libm();

            starts.extend([(turn - apart, 2.0 * PI), (turn + apart, 2.0 * PI)]);
        }

        let mut roots: Vec<Root> = starts
            .into_iter()
            .flat_map(|(start, period)| {
                let first = ((low - start) / period).ceil();
                (0..MAX_CONIC_TURNS)
                    .map(move |turn| start + (first + turn as f64) * period)
                    .take_while(move |at| *at < high)
            })
            .filter(|at| *at > low)
            .map(|at| Root {
                low: at,
                high: at,
                unclear: false,
            })
            .collect();

        roots.sort_by(|a, b| a.low.total_cmp(&b.low));
        roots
    }
}

enum MeridianFacing<'a> {
    Spline(ProfileFacing<'a>),
    Conic(ConicFacing),
    Sampled,
}

fn separating(rows: &[f64], roots: &[Root]) -> Vec<f64> {
    let row_within = |low: f64, high: f64| {
        let first = rows.partition_point(|row| *row < low);
        rows.get(first).is_some_and(|row| *row <= high)
    };
    let unclear = roots
        .iter()
        .filter(|root| root.unclear)
        .map(|root| 0.5 * (root.low + root.high));
    let between = roots.windows(2).filter_map(|pair| match pair {
        [before, after] if !row_within(before.high, after.low) => {
            Some(0.5 * (before.high + after.low))
        }

        _ => None,
    });
    unclear.chain(between).collect()
}

fn revolution_missed(
    lattice: &Lattice<'_>,
    revolution: &Revolution,
    budget: &mut Budget,
) -> Result<Vec<Point2>, HiddenLineError> {
    let (Some(first), Some(last)) = (lattice.us.first(), lattice.us.last()) else {
        return Ok(Vec::new());
    };
    let (Some(v_low), Some(v_high)) = (lattice.vs.first(), lattice.vs.last()) else {
        return Ok(Vec::new());
    };

    let Some(meridian) = meridian_of(revolution, *v_low, *v_high) else {
        return Ok(Vec::new());
    };
    let axis = revolution.axis_direction();
    let up = lattice.toward.dot(axis);
    let radial = meridian.radial;

    let mut facing = match revolution.profile() {
        Curve::Line(_) => return Ok(Vec::new()),
        Curve::Circle(_) | Curve::Ellipse(_) => match ConicFacing::new(revolution, &meridian) {
            Some(conic) => MeridianFacing::Conic(conic),
            None => return Ok(Vec::new()),
        },
        Curve::BSpline(_) => match ProfileFacing::new(revolution, meridian) {
            Some(spline) => MeridianFacing::Spline(spline),
            None => return Ok(Vec::new()),
        },
        Curve::Intersection(_) => MeridianFacing::Sampled,
    };

    let mut searched = meridians(
        lattice.surface,
        lattice.toward,
        (*first, *last),
        (*v_low, *v_high),
    );

    if !lattice.wraps_u || searched.is_empty() {
        searched.extend([*first, *last]);
    }

    searched.sort_by(f64::total_cmp);
    searched.dedup();

    let mut found = Vec::new();

    for u in searched {
        interrupt::check()?;

        let reach = SAME_LINE * (last - first).abs();
        let Some((column, u)) = lattice
            .us
            .iter()
            .copied()
            .enumerate()
            .min_by(|(_, a), (_, b)| (a - u).abs().total_cmp(&(b - u).abs()))
            .filter(|(_, nearest)| (nearest - u).abs() <= reach)
        else {
            continue;
        };
        let along = revolution.rotate(radial, u).dot(lattice.toward);

        let roots = match &mut facing {
            MeridianFacing::Spline(spline) => spline.roots(lattice.vs, along, up, budget)?,
            MeridianFacing::Conic(conic) => conic.roots((*v_low, *v_high), along, up),

            MeridianFacing::Sampled => {
                found.extend(meridian_turns(lattice, column, budget));
                continue;
            }
        };

        found.extend(
            separating(lattice.vs, &roots)
                .into_iter()
                .map(|v| Point2::new(u, v)),
        );

        if found.len() >= MAX_FOUND {
            break;
        }
    }

    found.truncate(MAX_FOUND);
    Ok(found)
}

fn meridian_turns(lattice: &Lattice<'_>, column: usize, budget: &mut Budget) -> Vec<Point2> {
    let Some(u) = lattice.us.get(column).copied() else {
        return Vec::new();
    };
    let mut value = |v: f64| {
        if budget.spend() {
            facing(lattice.surface, Point2::new(u, v), lattice.toward) + FLAT_FACING
        } else {
            f64::NAN
        }
    };

    let values: Vec<(f64, f64)> = lattice.vs.iter().map(|v| (*v, value(*v))).collect();
    turning_points(&values, &mut value)
        .into_iter()
        .filter(|turn| {
            values
                .get(turn.after)
                .is_some_and(|(_, at)| (turn.value >= 0.0) != (*at >= 0.0))
        })
        .map(|turn| Point2::new(u, turn.parameter))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::f64::consts::TAU;

    use super::*;
    use crate::{
        curve::{Circle, Ellipse},
        fixtures::bumped_sheet,
        test_support::Random,
    };

    const REACH: f64 = 1e-7;
    const CLEAR: f64 = 1e-3;

    fn weighted(spline: &BSplineSurface) -> BSplineSurface {
        let weights = (0..spline.control_points().len())
            .map(|index| 1.0 + 0.5 * ((index * 7) % 5) as f64 / 4.0)
            .collect();
        BSplineSurface::new(
            spline.u_degree(),
            spline.v_degree(),
            spline.u_knots().to_vec(),
            spline.v_knots().to_vec(),
            spline.columns(),
            spline.control_points().to_vec(),
            Some(weights),
        )
        .unwrap()
    }

    fn direction(random: &mut Random) -> Vector3 {
        random.point(1.0).try_normalize().unwrap_or(Vector3::Z)
    }

    #[test]
    fn span_polynomials_take_the_sign_of_the_facing() {
        let plain = bumped_sheet(10.0, 4.0, 7, 3.0);
        let mut random = Random::new(7);

        for spline in [weighted(&plain), plain] {
            let surface = Surface::from(spline.clone());

            for _ in 0..8 {
                let toward = direction(&mut random);
                let mut bound = SplineFacing::new(
                    &spline,
                    toward,
                    Point2::new(0.0, 0.0),
                    Point2::new(1.0, 1.0),
                )
                .unwrap();

                for _ in 0..200 {
                    let uv = Point2::new(random.between(0.01, 0.99), random.between(0.01, 0.99));
                    let seen = facing(&surface, uv, toward);

                    if seen.abs() < CLEAR {
                        continue;
                    }

                    let (low, high) = (uv - Point2::splat(REACH), uv + Point2::splat(REACH));

                    assert!(bound.may_hold(low, high, seen > 0.0), "{uv:?} {toward:?}");
                    assert!(!bound.may_hold(low, high, seen < 0.0), "{uv:?} {toward:?}");
                }
            }
        }
    }

    fn roots_follow_the_facing(
        surface: &Surface,
        (low, high): (f64, f64),
        roots: &[Root],
        u: f64,
        toward: Vector3,
    ) {
        let seen = |v: f64| facing(surface, Point2::new(u, v), toward);
        let samples: Vec<(f64, f64)> = (0..=4000)
            .map(|step| {
                let v = low + (high - low) * step as f64 / 4000.0;
                (v, seen(v))
            })
            .collect();

        for pair in samples.windows(2) {
            let [(start, at_start), (end, at_end)] = pair else {
                continue;
            };

            if at_start.abs() > CLEAR
                && at_end.abs() > CLEAR
                && (*at_start > 0.0) != (*at_end > 0.0)
            {
                assert!(
                    roots
                        .iter()
                        .any(|root| root.low <= end + REACH && root.high >= start - REACH),
                    "no root between {start} and {end} at {u}: {roots:?}"
                );
            }
        }

        for root in roots
            .iter()
            .filter(|root| !root.unclear && root.high > root.low)
        {
            let (before, after) = (seen(root.low), seen(root.high));

            if before.abs() > CLEAR && after.abs() > CLEAR {
                assert!((before > 0.0) != (after > 0.0), "{root:?} at {u}");
            }
        }
    }

    #[test]
    fn profile_polynomials_find_every_change_of_the_facing_along_a_meridian() {
        let points = vec![
            Point3::new(2.0, 0.0, -1.0),
            Point3::new(4.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 1.0),
            Point3::new(3.0, 0.0, 2.0),
            Point3::new(2.5, 0.0, 3.0),
        ];
        let knots = vec![0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0, 1.0];

        let profiles = [
            BSpline::new(3, knots.clone(), points.clone()).unwrap(),
            BSpline::rational(3, knots, points, vec![1.0, 2.0, 0.5, 1.5, 1.0]).unwrap(),
        ];
        let mut random = Random::new(11);

        for profile in profiles {
            let revolution =
                Revolution::new(Curve::BSpline(profile), Point3::ZERO, Vector3::Z).unwrap();
            let surface = Surface::from(revolution.clone());
            let meridian = meridian_of(&revolution, 0.0, 1.0).unwrap();
            let radial = meridian.radial;

            let mut bound = ProfileFacing::new(&revolution, meridian).unwrap();

            for _ in 0..24 {
                let toward = direction(&mut random);
                let u = random.between(0.0, 6.0);

                let along = revolution.rotate(radial, u).dot(toward);
                let up = toward.dot(Vector3::Z);
                let mut budget = Budget {
                    points: MAX_SEARCH_POINTS,
                };

                let roots = bound.roots(&[0.0, 1.0], along, up, &mut budget).unwrap();

                roots_follow_the_facing(&surface, (0.0, 1.0), &roots, u, toward);
            }
        }
    }

    #[test]
    fn conic_profiles_find_every_change_of_the_facing_along_a_meridian() {
        let meridian_plane = |centre: Point3| {
            caditor_geometry::Plane::from_frame(centre, Vector3::NEG_Y, Vector3::new(1.0, 0.0, 0.4))
                .unwrap()
        };
        let profiles = [
            Curve::Circle(Circle::new(meridian_plane(Point3::new(3.0, 0.0, 0.5)), 1.0).unwrap()),
            Curve::Circle(Circle::new(meridian_plane(Point3::new(0.5, 0.0, 0.0)), 1.0).unwrap()),
            Curve::Ellipse(
                Ellipse::new(meridian_plane(Point3::new(2.0, 0.0, -1.0)), 1.5, 0.5).unwrap(),
            ),
        ];
        let mut random = Random::new(5);

        for profile in profiles {
            let revolution = Revolution::new(profile, Point3::ZERO, Vector3::Z).unwrap();
            let surface = Surface::from(revolution.clone());
            let meridian = meridian_of(&revolution, 0.0, 1.0).unwrap();

            let conic = ConicFacing::new(&revolution, &meridian).unwrap();

            for _ in 0..24 {
                let toward = direction(&mut random);
                let u = random.between(0.0, 6.0);

                let along = revolution.rotate(meridian.radial, u).dot(toward);
                let roots = conic.roots((0.0, TAU), along, toward.dot(Vector3::Z));

                roots_follow_the_facing(&surface, (0.0, TAU), &roots, u, toward);
            }
        }
    }
}
