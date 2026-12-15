use std::{
    cell::OnceCell,
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet},
    f64::consts::TAU,
};

use caditor_geometry::{Aabb, Aabb2, Maths, Point2, Point3, Vector2, Vector3, larger};

use crate::{
    boolean::{BooleanError, imprint::Arrangement, untangle::settle_winding},
    box_tree::BoxTree,
    interrupt::Interrupted,
    sense::Sense,
    surface::Surface,
    topology::{Pcurve, PolygonIndex, continues, fit_pcurve, signed_area},
};

const ANGLE_TIE: f64 = 1e-5;
const CHORD_FRACTION: f64 = 0.01;
const SCAN_LEVELS: usize = 24;
const PERIOD_SHIFTS: [f64; 3] = [0.0, -1.0, 1.0];
const JOINT_MATCH: f64 = 1e-6;
const INTERIOR_POINTS: usize = 3;
const SPAN_OFFSETS: [f64; 3] = [0.5, 0.37, 0.61];
const DEEPEST_POINTS: usize = 6;
const POLE_RING: usize = 8;
const POLE_OFFSET: f64 = 1e-3;
const GROUP_SLACK: f64 = 1e-9;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct HalfEdge {
    pub piece: usize,
    pub sense: Sense,
    pub hint: Option<Point2>,
}

impl HalfEdge {
    pub fn new(piece: usize, sense: Sense, hint: Option<Point2>) -> Self {
        Self { piece, sense, hint }
    }

    pub(super) fn is_reverse_of(&self, other: &Self) -> bool {
        self.piece == other.piece && self.sense != other.sense
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Chart<'a> {
    pub surface: &'a Surface,
    pub sense: Sense,
    pub center: Point2,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Coedge {
    pub half_edge: HalfEdge,
    pub pcurve: Pcurve,
}

impl Coedge {
    #[must_use]
    pub fn reversed(&self) -> Self {
        Self {
            half_edge: HalfEdge {
                piece: self.half_edge.piece,
                sense: self.half_edge.sense.reversed(),
                hint: Some(self.pcurve.end()),
            },
            pcurve: self.pcurve.reversed(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct TracedLoop {
    pub coedges: Vec<Coedge>,
    pub area: f64,
}

impl TracedLoop {
    pub fn polygon(&self) -> Vec<Point2> {
        self.coedges
            .iter()
            .flat_map(|coedge| coedge.pcurve.samples().iter().map(|sample| sample.uv))
            .collect()
    }

    pub fn uv_bounds(&self) -> Option<Aabb2> {
        self.coedges
            .iter()
            .map(|coedge| coedge.pcurve.uv_bounds())
            .reduce(Aabb2::union)
    }

    fn joins(&self) -> impl Iterator<Item = (Point2, Point2)> + '_ {
        let following = self.coedges.iter().cycle().skip(1);

        self.coedges
            .iter()
            .zip(following)
            .map(|(coedge, next)| (coedge.pcurve.end(), next.pcurve.start()))
    }

    pub fn perimeter(&self) -> f64 {
        let along: f64 = self
            .coedges
            .iter()
            .map(|coedge| coedge.pcurve.polyline_length())
            .sum();
        let across: f64 = self.joins().map(|(end, start)| end.distance(start)).sum();
        along + across
    }

    pub fn swept_area(&self) -> f64 {
        let along: f64 = self
            .coedges
            .iter()
            .map(|coedge| coedge.pcurve.swept())
            .sum();
        let across: f64 = self.joins().map(|(end, start)| end.perp_dot(start)).sum();
        0.5 * (along + across)
    }

    fn point_on(&self, surface: &Surface) -> Option<Point3> {
        let first = self.coedges.first()?;
        Some(surface.point_at(first.pcurve.start()))
    }

    #[must_use]
    pub fn reversed(&self) -> Self {
        Self {
            coedges: self.coedges.iter().rev().map(Coedge::reversed).collect(),
            area: -self.area,
        }
    }

    fn shifted(self, offset: Vector2) -> Self {
        Self {
            coedges: self
                .coedges
                .into_iter()
                .map(|coedge| Coedge {
                    half_edge: HalfEdge {
                        hint: coedge.half_edge.hint.map(|hint| hint + offset),
                        ..coedge.half_edge
                    },
                    pcurve: coedge.pcurve.shifted(offset),
                })
                .collect(),
            area: self.area,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Fragment {
    pub loops: Vec<TracedLoop>,
}

impl Fragment {
    #[must_use]
    pub fn reversed(&self) -> Self {
        Self {
            loops: self.loops.iter().map(TracedLoop::reversed).collect(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Travel {
    start: usize,
    end: usize,
    leaving: Vector3,
    arriving: Vector3,
    piece: usize,
    sense: Sense,
}

fn travel(arrangement: &Arrangement, half_edge: &HalfEdge) -> Option<Travel> {
    let (curve, piece) = arrangement.curve(half_edge.piece)?;
    let sign = half_edge.sense.sign();
    let (from, to) = if half_edge.sense.is_same() {
        (piece.interval.start(), piece.interval.end())
    } else {
        (piece.interval.end(), piece.interval.start())
    };
    Some(Travel {
        start: piece.start_of(half_edge.sense),
        end: piece.end_of(half_edge.sense),
        leaving: curve.evaluate(from).first * sign,
        arriving: curve.evaluate(to).first * sign,
        piece: half_edge.piece,
        sense: half_edge.sense,
    })
}

fn shortest_travel<'a>(
    arrangement: &Arrangement,
    travels: impl Iterator<Item = &'a Travel>,
) -> Result<f64, Interrupted> {
    let chord = |travel: &Travel| {
        arrangement
            .point(travel.start)
            .zip(arrangement.point(travel.end))
            .map_or(0.0, |(start, end)| start.distance(end))
    };
    let mut by_chord: Vec<(f64, &Travel)> = travels.map(|travel| (chord(travel), travel)).collect();

    by_chord.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut shortest = f64::INFINITY;

    for (chord, travel) in by_chord {
        if chord >= shortest {
            break;
        }

        if let Some((curve, piece)) = arrangement.curve(travel.piece) {
            shortest = curve
                .polyline_length_up_to(piece.interval, shortest)?
                .min(shortest);
        }
    }
    Ok(shortest)
}

fn point_along(
    arrangement: &Arrangement,
    travel: &Travel,
    from_start: bool,
    distance: f64,
) -> Option<Point3> {
    let (curve, piece) = arrangement.curve(travel.piece)?;
    let forward = travel.sense.is_same() == from_start;

    let (origin, direction) = if forward {
        (piece.interval.start(), 1.0)
    } else {
        (piece.interval.end(), -1.0)
    };
    let speed = curve.evaluate(origin).first.length();
    let step = if speed > 0.0 {
        (distance / speed).min(piece.interval.length())
    } else {
        0.5 * piece.interval.length()
    };
    Some(curve.point(origin + direction * step))
}

struct Frame {
    x: Vector3,
    y: Vector3,
}

impl Frame {
    fn new(normal: Vector3, reference: Vector3) -> Option<Self> {
        let x = (reference - normal * normal.dot(reference)).try_normalize()?;
        Some(Self {
            x,
            y: normal.cross(x),
        })
    }

    fn signed_angle(&self, direction: Vector3) -> f64 {
        direction.dot(self.y).atan2_libm(direction.dot(self.x))
    }

    fn angle(&self, direction: Vector3) -> f64 {
        let angle = self.signed_angle(direction);
        if angle < 0.0 { angle + TAU } else { angle }
    }
}

struct Turn {
    primary: f64,
    chord: f64,
}

impl Turn {
    fn new(frame: &Frame, leaving: Vector3, chord: Vector3, reference: f64) -> Self {
        let tangent = frame.angle(leaving);
        let chord_angle = frame.signed_angle(chord);

        let primary = if tangent < ANGLE_TIE || tangent > TAU - ANGLE_TIE {
            let turn = chord_angle - reference;
            if turn > 0.0 { turn } else { TAU + turn }
        } else {
            tangent
        };
        Self {
            primary,
            chord: if chord_angle < 0.0 {
                chord_angle + TAU
            } else {
                chord_angle
            },
        }
    }

    fn compare(&self, other: &Self) -> Ordering {
        if (self.primary - other.primary).abs() > ANGLE_TIE {
            self.primary.total_cmp(&other.primary)
        } else {
            self.chord.total_cmp(&other.chord)
        }
    }
}

fn vertex_normal(
    arrangement: &Arrangement,
    chart: &Chart,
    vertex: usize,
    hint: Option<Point2>,
) -> Option<Vector3> {
    let point = arrangement.point(vertex)?;
    let surface = chart.surface;

    let uv = surface.project(point, Some(hint.unwrap_or(chart.center)));
    let normal = match surface.pole_at(uv) {
        Some(pole) => pole_normal(surface, pole.v)?,
        None => surface.normal(uv.x, uv.y)?,
    };
    Some(normal * chart.sense.sign())
}

fn pole_normal(surface: &Surface, pole: f64) -> Option<Vector3> {
    let domain = surface.v_domain();
    let span = domain.end() - domain.start();
    let offset = if span.is_finite() {
        POLE_OFFSET.min(span * POLE_OFFSET)
    } else {
        POLE_OFFSET
    };

    let inward = if (pole - domain.start()).abs() <= (pole - domain.end()).abs() {
        offset
    } else {
        -offset
    };
    let period = surface.u_period().unwrap_or(TAU);
    let start = surface.u_domain().start();
    let start = if start.is_finite() { start } else { 0.0 };

    let sum = (0..POLE_RING)
        .filter_map(|index| {
            let u = start + period * index as f64 / POLE_RING as f64;
            surface.normal(u, pole + inward)
        })
        .fold(Vector3::ZERO, |sum, normal| sum + normal);
    sum.try_normalize()
}

fn first_clockwise(
    arrangement: &Arrangement,
    travels: &[Travel],
    travel: &Travel,
    forward: &[usize],
    normal: Vector3,
    reach: f64,
) -> Option<usize> {
    let frame = Frame::new(normal, -travel.arriving)?;
    let point = arrangement.point(travel.end)?;
    let back = point_along(arrangement, travel, false, reach)? - point;

    let reference = frame.signed_angle(back);
    let turns: Vec<(usize, Turn)> = forward
        .iter()
        .filter_map(|index| {
            let candidate = travels.get(*index)?;
            let chord = point_along(arrangement, candidate, true, reach)? - point;
            Some((
                *index,
                Turn::new(&frame, candidate.leaving, chord, reference),
            ))
        })
        .collect();
    turns
        .iter()
        .max_by(|a, b| a.1.compare(&b.1))
        .map(|(index, _)| *index)
}

fn without_spikes(
    arrangement: &Arrangement,
    chart: &Chart,
    half_edges: &[HalfEdge],
) -> Vec<HalfEdge> {
    let mut kept = half_edges.to_vec();
    loop {
        let ends: Vec<Option<(usize, usize)>> = kept
            .iter()
            .map(|half_edge| {
                let piece = arrangement.piece(half_edge.piece)?;
                Some((
                    piece.start_of(half_edge.sense),
                    piece.end_of(half_edge.sense),
                ))
            })
            .collect();
        let mut leaving: BTreeMap<usize, Vec<usize>> = BTreeMap::new();

        for (index, (start, _)) in ends
            .iter()
            .enumerate()
            .filter_map(|(index, ends)| Some((index, (*ends)?)))
        {
            leaving.entry(start).or_default().push(index);
        }

        let spike = kept.iter().zip(&ends).find_map(|(half_edge, ends)| {
            let (_, end) = (*ends)?;
            let only_back = match leaving.get(&end).map(Vec::as_slice) {
                Some([only]) => kept
                    .get(*only)
                    .is_some_and(|other| other.is_reverse_of(half_edge)),
                _ => false,
            };
            (only_back && !at_pole(arrangement, chart, end, half_edge.hint))
                .then_some(half_edge.piece)
        });
        let Some(spike) = spike else {
            return kept;
        };

        kept.retain(|half_edge| half_edge.piece != spike);
    }
}

fn at_pole(arrangement: &Arrangement, chart: &Chart, vertex: usize, hint: Option<Point2>) -> bool {
    arrangement.point(vertex).is_some_and(|point| {
        let uv = chart
            .surface
            .project(point, Some(hint.unwrap_or(chart.center)));
        chart.surface.pole_at(uv).is_some()
    })
}

pub(super) fn trace(
    arrangement: &Arrangement,
    chart: &Chart,
    half_edges: &[HalfEdge],
) -> Result<Vec<Vec<HalfEdge>>, BooleanError> {
    let half_edges = &without_spikes(arrangement, chart, half_edges);
    let travels = half_edges
        .iter()
        .map(|half_edge| travel(arrangement, half_edge))
        .collect::<Option<Vec<Travel>>>()
        .ok_or_else(BooleanError::split)?;
    let mut leaving: BTreeMap<usize, Vec<usize>> = BTreeMap::new();

    for (index, travel) in travels.iter().enumerate() {
        leaving.entry(travel.start).or_default().push(index);
    }

    let mut normals: BTreeMap<usize, Vector3> = BTreeMap::new();

    for (vertex, members) in &leaving {
        let hint = members
            .iter()
            .find_map(|index| half_edges.get(*index).and_then(|half_edge| half_edge.hint));

        if let Some(normal) = vertex_normal(arrangement, chart, *vertex, hint) {
            normals.insert(*vertex, normal);
        }
    }

    let next = |arriving: usize| -> Result<Option<usize>, Interrupted> {
        let Some((travel, current)) = travels.get(arriving).zip(half_edges.get(arriving)) else {
            return Ok(None);
        };
        let Some(candidates) = leaving.get(&travel.end) else {
            return Ok(None);
        };

        let forward: Vec<usize> = candidates
            .iter()
            .copied()
            .filter(|index| {
                half_edges
                    .get(*index)
                    .is_some_and(|candidate| !candidate.is_reverse_of(current))
            })
            .collect();

        match forward.as_slice() {
            [] => return Ok(candidates.first().copied()),
            [only] => return Ok(Some(*only)),
            _ => {}
        }

        let reach = CHORD_FRACTION
            * shortest_travel(
                arrangement,
                forward
                    .iter()
                    .filter_map(|index| travels.get(*index))
                    .chain([travel]),
            )?;
        Ok(normals.get(&travel.end).and_then(|normal| {
            first_clockwise(arrangement, &travels, travel, &forward, *normal, reach)
        }))
    };
    let mut used = vec![false; half_edges.len()];
    let mut loops = Vec::new();

    for start in 0..half_edges.len() {
        if used.get(start).copied().unwrap_or(true) {
            continue;
        }

        let mut members = Vec::new();
        let mut current = start;
        let stuck_at = |index: usize, at_end: bool| {
            let travel = travels.get(index)?;
            arrangement.point(if at_end { travel.end } else { travel.start })
        };

        loop {
            match used.get_mut(current) {
                Some(flag) if !*flag => *flag = true,
                _ => return Err(BooleanError::split().or_point(|| stuck_at(current, false))),
            }

            members.push(*half_edges.get(current).ok_or_else(BooleanError::split)?);
            current = next(current)?
                .ok_or_else(|| BooleanError::split().or_point(|| stuck_at(current, true)))?;

            if current == start {
                break;
            }
        }

        loops.push(members);
    }
    Ok(loops)
}

pub(super) fn fit_loop(
    arrangement: &Arrangement,
    chart: &Chart,
    mut members: Vec<HalfEdge>,
) -> Result<TracedLoop, BooleanError> {
    let first_hinted = members
        .iter()
        .position(|half_edge| half_edge.hint.is_some())
        .unwrap_or(0);

    members.rotate_left(first_hinted);

    let hinted: Vec<bool> = members
        .iter()
        .map(|half_edge| half_edge.hint.is_some())
        .collect();
    let mut coedges: Vec<Coedge> = Vec::with_capacity(members.len());

    for half_edge in members {
        let (curve, piece) = arrangement
            .curve(half_edge.piece)
            .ok_or_else(BooleanError::split)?;
        let previous = coedges.last().map(|coedge| coedge.pcurve.end());
        let hint = half_edge.hint.or(previous).unwrap_or(chart.center);

        let pcurve = fit_pcurve(
            chart.surface,
            curve,
            piece.interval,
            half_edge.sense,
            Some(hint),
        )
        .map_err(|error| {
            BooleanError::unfitted(error).or_point(|| Some(curve.point(piece.interval.middle())))
        })?;

        coedges.push(Coedge {
            half_edge: HalfEdge {
                hint: Some(pcurve.start()),
                ..half_edge
            },
            pcurve,
        });
    }

    place_runs_from_poles(chart, &hinted, &mut coedges);
    snap_ends(arrangement, chart.surface, &mut coedges);

    let count = coedges.len();

    for (index, coedge) in coedges.iter().enumerate() {
        let next = coedges
            .get((index + 1) % count)
            .ok_or_else(BooleanError::split)?;

        if !continues(chart.surface, coedge.pcurve.end(), next.pcurve.start()) {
            return Err(BooleanError::split()
                .or_point(|| Some(chart.surface.point_at(coedge.pcurve.end()))));
        }
    }

    let mut traced = TracedLoop { coedges, area: 0.0 };

    traced.area = signed_area(&traced.polygon());
    settle_winding(arrangement, chart, &mut traced)?;

    if !traced.area.is_finite() || traced.area == 0.0 {
        return Err(BooleanError::split().or_point(|| traced.point_on(chart.surface)));
    }
    Ok(traced)
}

fn vertex_uv(
    arrangement: &Arrangement,
    surface: &Surface,
    vertex: Option<usize>,
    near: Point2,
) -> Point2 {
    if surface.pole_at(near).is_some() {
        return near;
    }
    vertex
        .and_then(|vertex| arrangement.point(vertex))
        .map_or(near, |point| surface.project(point, Some(near)))
}

pub(super) fn snap_ends(arrangement: &Arrangement, surface: &Surface, coedges: &mut [Coedge]) {
    for coedge in coedges.iter_mut() {
        let piece = arrangement.piece(coedge.half_edge.piece);
        let start = vertex_uv(
            arrangement,
            surface,
            piece.map(|piece| piece.start_of(coedge.half_edge.sense)),
            coedge.pcurve.start(),
        );
        let end = vertex_uv(
            arrangement,
            surface,
            piece.map(|piece| piece.end_of(coedge.half_edge.sense)),
            coedge.pcurve.end(),
        );

        coedge.pcurve = coedge.pcurve.with_ends(start, end);
        coedge.half_edge.hint = Some(start);
    }

    let count = coedges.len();

    for index in 0..count {
        let Some(end) = coedges.get(index).map(|coedge| coedge.pcurve.end()) else {
            continue;
        };

        if let Some(next) = coedges.get_mut((index + 1) % count)
            && next.pcurve.start() != end
            && (next.pcurve.start() - end).abs().max_element() <= JOINT_MATCH
        {
            next.pcurve = next.pcurve.with_ends(end, next.pcurve.end());
            next.half_edge.hint = Some(end);
        }
    }
}

fn place_runs_from_poles(chart: &Chart, hinted: &[bool], coedges: &mut [Coedge]) {
    let Some(period) = chart.surface.u_period() else {
        return;
    };
    let surface = chart.surface;
    let at_pole = |coedge: &Coedge| surface.pole_at(coedge.pcurve.start()).is_some();
    let count = coedges.len();
    let mut index = 0;

    while index < count {
        let free =
            !hinted.get(index).copied().unwrap_or(true) && coedges.get(index).is_some_and(at_pole);

        if !free {
            index += 1;
            continue;
        }

        let mut end = index + 1;

        while end < count
            && !hinted.get(end).copied().unwrap_or(true)
            && !coedges.get(end).is_some_and(at_pole)
        {
            end += 1;
        }

        let following = coedges
            .get(end % count)
            .filter(|coedge| hinted.get(end % count).copied().unwrap_or(false) && !at_pole(coedge));
        let (reference, target) = match (following, coedges.get(end - 1)) {
            (Some(following), Some(last)) => (last.pcurve.end().x, following.pcurve.start().x),
            (_, Some(last)) => (
                0.5 * (last.pcurve.end().x
                    + coedges.get(index).map_or(0.0, |c| c.pcurve.start().x)),
                chart.center.x,
            ),
            _ => break,
        };

        let offset = Vector2::new(((target - reference) / period).round() * period, 0.0);

        if offset.x != 0.0 {
            for coedge in coedges.iter_mut().take(end).skip(index) {
                coedge.pcurve = coedge.pcurve.shifted(offset);
                coedge.half_edge.hint = Some(coedge.pcurve.start());
            }
        }

        index = end;
    }
}

fn shifts(surface: &Surface) -> Vec<Vector2> {
    let along = |period: Option<f64>| match period {
        Some(period) => PERIOD_SHIFTS.iter().map(|shift| shift * period).collect(),
        None => vec![0.0],
    };
    let (u, v) = (along(surface.u_period()), along(surface.v_period()));
    u.iter()
        .flat_map(|du| v.iter().map(move |dv| Vector2::new(*du, *dv)))
        .collect()
}

fn probe_outside(hole: &TracedLoop, pieces: &BTreeSet<usize>) -> Option<Point2> {
    hole.coedges
        .iter()
        .find(|coedge| !pieces.contains(&coedge.half_edge.piece))
        .map(|coedge| coedge.pcurve.middle())
}

struct Outer<'a> {
    traced: &'a TracedLoop,
    polygon: OnceCell<PolygonIndex>,
    pieces: BTreeSet<usize>,
    area: f64,
}

impl<'a> Outer<'a> {
    fn new(traced: &'a TracedLoop) -> Self {
        Self {
            traced,
            polygon: OnceCell::new(),
            pieces: traced
                .coedges
                .iter()
                .map(|coedge| coedge.half_edge.piece)
                .collect(),
            area: traced.area.abs(),
        }
    }

    fn contains(&self, point: Point2) -> bool {
        self.polygon
            .get_or_init(|| {
                PolygonIndex::new([self
                    .traced
                    .coedges
                    .iter()
                    .map(|coedge| coedge.pcurve.clone())
                    .collect()])
            })
            .contains(point)
    }
}

fn flat_box(bounds: Aabb2, offset: Vector2) -> Aabb {
    let (low, high) = (bounds.min() + offset, bounds.max() + offset);
    Aabb::from_point(Point3::new(low.x, low.y, 0.0)).including(Point3::new(high.x, high.y, 0.0))
}

pub(super) fn group(chart: &Chart, loops: Vec<TracedLoop>) -> Result<Vec<Fragment>, BooleanError> {
    let sign = chart.sense.sign();
    let (outers, holes): (Vec<TracedLoop>, Vec<TracedLoop>) = loops
        .into_iter()
        .partition(|traced| traced.area * sign > 0.0);
    let indexed: Vec<Outer> = outers.iter().map(Outer::new).collect();
    let boxes: Vec<Aabb2> = outers
        .iter()
        .map(|outer| {
            outer
                .uv_bounds()
                .unwrap_or_else(|| Aabb2::from_point(Point2::ZERO))
        })
        .collect();
    let tree = BoxTree::new(boxes.iter().map(|bounds| flat_box(*bounds, Vector2::ZERO)));
    let offsets = shifts(chart.surface);
    let mut placed: Vec<(usize, TracedLoop)> = Vec::new();

    for hole in holes {
        let candidates: BTreeSet<usize> = hole
            .uv_bounds()
            .into_iter()
            .flat_map(|bounds| {
                let slack = GROUP_SLACK * (1.0 + bounds.size().max_element());
                offsets
                    .iter()
                    .flat_map(|offset| tree.overlapping(&flat_box(bounds, *offset), slack))
                    .collect::<Vec<usize>>()
            })
            .collect();
        let mut best: Option<(usize, f64, Vector2)> = None;

        for index in candidates {
            let Some(outer) = indexed.get(index) else {
                continue;
            };
            let Some(probe) = probe_outside(&hole, &outer.pieces) else {
                continue;
            };

            let Some(offset) = offsets
                .iter()
                .copied()
                .find(|offset| outer.contains(probe + *offset))
            else {
                continue;
            };

            if best.is_none_or(|(_, smallest, _)| outer.area < smallest) {
                best = Some((index, outer.area, offset));
            }
        }

        let (index, _, offset) =
            best.ok_or_else(|| BooleanError::split().or_point(|| hole.point_on(chart.surface)))?;

        placed.push((index, hole.shifted(offset)));
    }

    let mut fragments: Vec<Fragment> = outers
        .into_iter()
        .map(|outer| Fragment { loops: vec![outer] })
        .collect();

    for (index, hole) in placed {
        if let Some(fragment) = fragments.get_mut(index) {
            fragment.loops.push(hole);
        }
    }
    Ok(fragments)
}

fn scan(polygons: &[Vec<Point2>], level: f64, across: bool) -> Vec<f64> {
    let along = |point: Point2| if across { point.y } else { point.x };
    let height = |point: Point2| if across { point.x } else { point.y };
    let mut crossings = Vec::new();

    for polygon in polygons {
        let count = polygon.len();

        for (index, a) in polygon.iter().enumerate() {
            let Some(b) = polygon.get((index + 1) % count) else {
                continue;
            };
            let (ha, hb) = (height(*a), height(*b));

            if (ha > level) != (hb > level) {
                let fraction = (level - ha) / (hb - ha);

                crossings.push(along(*a) + fraction * (along(*b) - along(*a)));
            }
        }
    }

    crossings.sort_by(f64::total_cmp);
    crossings
}

fn spans(fragment: &Fragment, surface: &Surface) -> Vec<(f64, Point2)> {
    let polygons: Vec<Vec<Point2>> = fragment.loops.iter().map(TracedLoop::polygon).collect();
    let Some(bounds) = polygons
        .first()
        .and_then(|outer| Aabb2::from_points(outer.iter().copied()))
    else {
        return Vec::new();
    };
    let mut spans: Vec<(f64, Point2)> = Vec::new();

    for across in [false, true] {
        let (low, high) = if across {
            (bounds.min().x, bounds.max().x)
        } else {
            (bounds.min().y, bounds.max().y)
        };

        for step in 0..SCAN_LEVELS {
            let fraction = (step as f64 + 0.5 + 0.1 * (step % 3) as f64) / SCAN_LEVELS as f64;
            let level = low + (high - low) * fraction;
            let crossings = scan(&polygons, level, across);
            let offset = SPAN_OFFSETS
                .get(step % SPAN_OFFSETS.len())
                .copied()
                .unwrap_or(0.5);

            for [a, b] in crossings.as_chunks::<2>().0 {
                let along = a + (b - a) * offset;
                let uv = if across {
                    Point2::new(level, along)
                } else {
                    Point2::new(along, level)
                };
                let derivatives = surface.evaluate(uv.x, uv.y);
                let speed = if across {
                    derivatives.dv.length()
                } else {
                    derivatives.du.length()
                };
                let width = (b - a) * speed;

                if width.is_finite() && width > 0.0 {
                    spans.push((width, uv));
                }
            }
        }
    }

    spans.sort_by(|a, b| b.0.total_cmp(&a.0));
    spans
}

pub(super) fn interior_points(fragment: &Fragment, surface: &Surface) -> Vec<Point2> {
    let spans: Vec<Point2> = spans(fragment, surface)
        .into_iter()
        .map(|(_, uv)| uv)
        .collect();
    let polygons: Vec<Vec<Point2>> = fragment.loops.iter().map(TracedLoop::polygon).collect();
    let coarsest = fragment
        .loops
        .iter()
        .flat_map(|traced| &traced.coedges)
        .map(|coedge| coedge.pcurve.tolerance())
        .fold(0.0, larger);

    let clear: Vec<Point2> = spans
        .iter()
        .copied()
        .filter(|uv| depth_at(&polygons, surface, *uv) > coarsest)
        .take(INTERIOR_POINTS)
        .collect();
    if clear.is_empty() {
        spans.into_iter().take(INTERIOR_POINTS).collect()
    } else {
        clear
    }
}

fn reach(polygons: &[Vec<Point2>], surface: &Surface, uv: Point2, across: bool) -> f64 {
    let (level, along) = if across { (uv.x, uv.y) } else { (uv.y, uv.x) };
    let crossings = scan(polygons, level, across);
    let derivatives = surface.evaluate(uv.x, uv.y);
    let speed = if across {
        derivatives.dv.length()
    } else {
        derivatives.du.length()
    };
    crossings
        .as_chunks::<2>()
        .0
        .iter()
        .find(|[a, b]| (*a..=*b).contains(&along))
        .map_or(0.0, |[a, b]| (along - a).min(b - along) * speed)
}

fn depth_at(polygons: &[Vec<Point2>], surface: &Surface, uv: Point2) -> f64 {
    reach(polygons, surface, uv, true).min(reach(polygons, surface, uv, false))
}

fn depths(fragment: &Fragment, surface: &Surface) -> Vec<(f64, Point2)> {
    let polygons: Vec<Vec<Point2>> = fragment.loops.iter().map(TracedLoop::polygon).collect();
    let Some(bounds) = polygons
        .first()
        .and_then(|outer| Aabb2::from_points(outer.iter().copied()))
    else {
        return Vec::new();
    };
    let mut candidates: Vec<(f64, Point2)> = Vec::new();

    for across in [false, true] {
        let (low, high) = if across {
            (bounds.min().x, bounds.max().x)
        } else {
            (bounds.min().y, bounds.max().y)
        };

        for step in 0..SCAN_LEVELS {
            let level = low + (high - low) * (step as f64 + 0.5) / SCAN_LEVELS as f64;

            for [a, b] in scan(&polygons, level, across).as_chunks::<2>().0 {
                let middle = 0.5 * (a + b);
                let uv = if across {
                    Point2::new(level, middle)
                } else {
                    Point2::new(middle, level)
                };
                let depth = depth_at(&polygons, surface, uv);

                if depth.is_finite() && depth > 0.0 {
                    candidates.push((depth, uv));
                }
            }
        }
    }

    candidates.sort_by(|a, b| b.0.total_cmp(&a.0));
    candidates
}

pub(super) fn deepest_points(fragment: &Fragment, surface: &Surface) -> Vec<Point2> {
    depths(fragment, surface)
        .into_iter()
        .take(DEEPEST_POINTS)
        .map(|(_, uv)| uv)
        .collect()
}

pub(super) fn depth(fragment: &Fragment, surface: &Surface) -> f64 {
    depths(fragment, surface)
        .first()
        .map_or(0.0, |(depth, _)| *depth)
}
