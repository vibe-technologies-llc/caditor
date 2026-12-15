use std::collections::{BTreeMap, BTreeSet};

use caditor_geometry::{Aabb, Point2, Point3};

use crate::{
    boolean::{BooleanError, FaceBounds, FaceKey, Input, Operand, OverlapCuts, TOLERANCE},
    curve::Curve,
    interrupt::{self, Interrupted},
    intersect::{
        CurveSurfaceOverlap, IntersectionBranch, IntersectionError, Subdivision,
        SurfaceIntersection, SurfacePatch, boxes_overlap, intersect_curve_surface,
        intersect_curves, intersect_surfaces_sharing,
    },
    interval::Interval,
    naming::EdgeName,
    sense::Sense,
    surface::Surface,
    tally,
    topology::{EdgeId, FaceContainment, FaceId, Solid},
};

const SAME_EDGE: f64 = TOLERANCE;
const MIDDLE: f64 = 0.5;
const EDGE_SAMPLES: [f64; 3] = [0.25, 0.5, 0.75];
const INSIDE_SAMPLES: [f64; 5] = [0.5, 0.25, 0.75, 0.05, 0.95];
const RANGE_SLACK: f64 = 1e-9;
const CELLS_ACROSS: f64 = 256.0;
const CELL_TOLERANCES: f64 = 4.0;
const CELLS_PER_PIECE: f64 = 2.0;
const MAX_CURVE_PIECES: f64 = 256.0;
const UNJUDGED_PIECE: f64 = 2.0 * TOLERANCE;
const PINCHED_PIECE: f64 = 4.0 * TOLERANCE;
const CROSSING_SAMPLES: usize = 16;
const CROSSING_SIDE: f64 = 0.5 * TOLERANCE;
const CROSSING_FLOOR: f64 = 0.1 * TOLERANCE;
const CROSSING_BISECTIONS: usize = 60;
const ALONG_SINE: f64 = 1e-2;
const END_REACH: f64 = 8.0 * TOLERANCE;
const CENTRING_ROUNDS: usize = 8;
const SPLITTING_REACH: f64 = 2.0 * TOLERANCE;

type Mark = (f64, Option<usize>);

#[derive(Clone, Debug)]
pub(super) struct Source {
    pub curve: Curve,
    pub name: EdgeName,
    pub edge: Option<(Operand, EdgeId)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Piece {
    pub source: usize,
    pub interval: Interval,
    pub start: usize,
    pub end: usize,
}

impl Piece {
    pub fn is_closed(&self) -> bool {
        self.start == self.end
    }

    pub fn start_of(&self, sense: Sense) -> usize {
        if sense.is_same() {
            self.start
        } else {
            self.end
        }
    }

    pub fn end_of(&self, sense: Sense) -> usize {
        self.start_of(sense.reversed())
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Arrangement {
    points: Vec<Point3>,
    sources: Vec<Source>,
    pieces: Vec<Piece>,
    representatives: Vec<(usize, Sense)>,
    edge_pieces: BTreeMap<(Operand, EdgeId), Vec<usize>>,
    cuts: BTreeMap<FaceKey, Vec<usize>>,
}

impl Arrangement {
    pub fn point(&self, vertex: usize) -> Option<Point3> {
        self.points.get(vertex).copied()
    }

    pub fn piece(&self, piece: usize) -> Option<&Piece> {
        self.pieces.get(piece)
    }

    pub fn source(&self, source: usize) -> Option<&Source> {
        self.sources.get(source)
    }

    pub fn curve(&self, piece: usize) -> Option<(&Curve, &Piece)> {
        let data = self.pieces.get(piece)?;
        Some((&self.sources.get(data.source)?.curve, data))
    }

    pub fn representative(&self, piece: usize) -> (usize, Sense) {
        self.representatives
            .get(piece)
            .copied()
            .unwrap_or((piece, Sense::Same))
    }

    pub fn edge_operand(&self, piece: usize) -> Option<Operand> {
        let data = self.pieces.get(piece)?;
        let (operand, _) = self.sources.get(data.source)?.edge?;
        Some(operand)
    }

    pub fn own_piece(&self, piece: usize, operand: Operand) -> Option<(usize, Sense)> {
        if self.edge_operand(piece) == Some(operand) {
            return None;
        }
        self.representatives
            .iter()
            .enumerate()
            .find(|(member, (representative, _))| {
                *member != piece
                    && *representative == piece
                    && self.edge_operand(*member) == Some(operand)
            })
            .map(|(member, (_, relation))| (member, *relation))
    }

    pub fn edge_pieces(&self, operand: Operand, edge: EdgeId) -> &[usize] {
        self.edge_pieces
            .get(&(operand, edge))
            .map_or(&[], Vec::as_slice)
    }

    pub fn cuts(&self, face: FaceKey) -> &[usize] {
        self.cuts.get(&face).map_or(&[], Vec::as_slice)
    }

    pub fn shared_pieces(&self) -> BTreeSet<usize> {
        let cut = self
            .cuts
            .values()
            .flatten()
            .map(|piece| self.representative(*piece).0);
        let merged = self
            .representatives
            .iter()
            .enumerate()
            .filter(|(piece, (representative, _))| piece != representative)
            .flat_map(|(piece, (representative, _))| [piece, *representative]);
        cut.chain(merged).collect()
    }

    pub fn add_source(&mut self, source: Source) -> usize {
        self.sources.push(source);
        self.sources.len() - 1
    }

    fn close_pinches(&mut self, pinches: &[Pinch]) {
        for pinch in pinches {
            let Some(pinched) = self.pieces.get(pinch.piece).copied() else {
                continue;
            };

            for piece in &mut self.pieces {
                if piece.source != pinched.source {
                    continue;
                }

                let interval = if piece.interval.end() == pinched.interval.start() {
                    Interval::new(piece.interval.start(), pinch.meeting)
                } else if piece.interval.start() == pinched.interval.end() {
                    Interval::new(pinch.meeting, piece.interval.end())
                } else {
                    None
                };

                if let Some(interval) = interval {
                    piece.interval = interval;
                }
            }
        }

        let dropped: BTreeSet<usize> = pinches.iter().map(|pinch| pinch.piece).collect();

        for pieces in self.edge_pieces.values_mut().chain(self.cuts.values_mut()) {
            pieces.retain(|piece| !dropped.contains(piece));
        }
    }

    fn bring_ends_to_vertices(&mut self) {
        let mut centred = BTreeSet::new();

        self.bring_ends_nearer(&centred);

        for _ in 0..CENTRING_ROUNDS {
            let strays = self.vertices_off_their_ends();

            if strays.is_empty() {
                return;
            }

            for (vertex, ends) in strays {
                let middle = Aabb::from_points(ends).map(|bounds| bounds.center());

                if let (Some(middle), Some(point)) = (middle, self.points.get_mut(vertex)) {
                    *point = middle;
                    centred.insert(vertex);
                }
            }

            self.bring_ends_nearer(&centred);
        }
    }

    fn vertices_off_their_ends(&self) -> BTreeMap<usize, Vec<Point3>> {
        let mut ends: BTreeMap<usize, Vec<Point3>> = BTreeMap::new();
        let mut strays = BTreeSet::new();

        for index in 0..self.pieces.len() {
            let Some((curve, piece)) = self.curve(index) else {
                continue;
            };

            for (vertex, parameter) in [
                (piece.start, piece.interval.start()),
                (piece.end, piece.interval.end()),
            ] {
                let end = curve.point(parameter);

                ends.entry(vertex).or_default().push(end);

                if self
                    .point(vertex)
                    .is_some_and(|point| point.distance(end) > TOLERANCE)
                {
                    strays.insert(vertex);
                }
            }
        }

        ends.retain(|vertex, _| strays.contains(vertex));
        ends
    }

    fn bring_ends_nearer(&mut self, centred: &BTreeSet<usize>) {
        let settled: Vec<(usize, Interval)> = (0..self.pieces.len())
            .filter_map(|index| {
                let (curve, piece) = self.curve(index)?;
                let end_nearest = |parameter: f64, vertex: usize| {
                    let point = self.point(vertex)?;
                    Some(if centred.contains(&vertex) {
                        nearest_parameter(curve, parameter, point)
                    } else {
                        nearest_end(curve, parameter, point)
                    })
                };

                let start = end_nearest(piece.interval.start(), piece.start)?;
                let end = end_nearest(piece.interval.end(), piece.end)?;
                (start != piece.interval.start() || end != piece.interval.end())
                    .then(|| Some((index, Interval::new(start, end)?)))
                    .flatten()
            })
            .collect();

        for (index, interval) in settled {
            if let Some(piece) = self.pieces.get_mut(index) {
                piece.interval = interval;
            }
        }
    }

    pub fn add_piece(&mut self, piece: Piece) -> usize {
        self.pieces.push(piece);
        self.representatives
            .push((self.pieces.len() - 1, Sense::Same));
        self.pieces.len() - 1
    }
}

fn nearest_end(curve: &Curve, parameter: f64, vertex: Point3) -> f64 {
    if curve.point(parameter).distance(vertex) <= TOLERANCE {
        return parameter;
    }
    nearest_parameter(curve, parameter, vertex)
}

fn nearest_parameter(curve: &Curve, parameter: f64, vertex: Point3) -> f64 {
    let reach = END_REACH
        / curve
            .evaluate(parameter)
            .first
            .length()
            .max(f64::MIN_POSITIVE);
    let domain = curve.domain();

    let window = Interval::new(
        domain.clamp(parameter - reach),
        domain.clamp(parameter + reach),
    );
    window.map_or(parameter, |window| {
        let nearest = curve.closest_parameter(vertex, window);
        if curve.point(nearest).distance(vertex) < curve.point(parameter).distance(vertex) {
            nearest
        } else {
            parameter
        }
    })
}

type Cell = (i64, i64, i64);

#[derive(Clone, Copy, Debug)]
enum Splitters {
    Anywhere,
    Within(Aabb),
    Nowhere,
}

impl Splitters {
    fn may_reach(&self, bounds: Option<&Aabb>) -> bool {
        match (self, bounds) {
            (Self::Anywhere, _) | (Self::Within(_), None) => true,

            (Self::Within(splitters), Some(bounds)) => {
                boxes_overlap(bounds, splitters, SPLITTING_REACH)
            }

            (Self::Nowhere, _) => false,
        }
    }
}

struct EdgeBoxes(Vec<Option<Aabb>>);

impl EdgeBoxes {
    fn of(solid: &Solid) -> Self {
        let mut boxes = Vec::new();

        for (id, edge) in solid.edges() {
            if boxes.len() <= id.index() {
                boxes.resize(id.index() + 1, None);
            }

            if let Some(slot) = boxes.get_mut(id.index()) {
                *slot = Some(edge.bounds());
            }
        }
        Self(boxes)
    }

    fn get(&self, edge: EdgeId) -> Option<&Aabb> {
        self.0.get(edge.index())?.as_ref()
    }
}

#[derive(Clone, Debug)]
struct Pool {
    points: Vec<Point3>,
    owners: Vec<[bool; 2]>,
    cell: f64,
    cells: BTreeMap<Cell, Vec<usize>>,
}

fn owner_index(operand: Operand) -> usize {
    match operand {
        Operand::First => 0,
        Operand::Second => 1,
    }
}

impl Pool {
    fn new(extent: f64) -> Self {
        Self {
            points: Vec::new(),
            owners: Vec::new(),
            cell: (extent / CELLS_ACROSS).max(CELL_TOLERANCES * TOLERANCE),
            cells: BTreeMap::new(),
        }
    }

    fn cell_of(&self, point: Point3) -> Cell {
        let index = |value: f64| (value / self.cell).floor() as i64;
        (index(point.x), index(point.y), index(point.z))
    }

    fn in_box(&self, bounds: &Aabb) -> Vec<usize> {
        let (low, high) = (self.cell_of(bounds.min()), self.cell_of(bounds.max()));
        let span = |from: i64, to: i64| u128::from(to.abs_diff(from)) + 1;

        let cells = span(low.0, high.0) * span(low.1, high.1) * span(low.2, high.2);
        let inside = |cell: &Cell| {
            (low.0..=high.0).contains(&cell.0)
                && (low.1..=high.1).contains(&cell.1)
                && (low.2..=high.2).contains(&cell.2)
        };

        let mut found: Vec<usize> = if cells > self.cells.len() as u128 {
            self.cells
                .iter()
                .filter(|(cell, _)| inside(cell))
                .flat_map(|(_, members)| members.iter().copied())
                .collect()
        } else {
            let mut found = Vec::new();

            for x in low.0..=high.0 {
                for y in low.1..=high.1 {
                    for (_, members) in self.cells.range((x, y, low.2)..=(x, y, high.2)) {
                        found.extend(members.iter().copied());
                    }
                }
            }
            found
        };

        found.retain(|index| {
            self.points.get(*index).is_some_and(|point| {
                point.cmpge(bounds.min()).all() && point.cmple(bounds.max()).all()
            })
        });
        found
    }

    fn insert(&mut self, point: Point3, owner: Option<Operand>) -> usize {
        let existing = self
            .in_box(&Aabb::from_point(point).expanded(TOLERANCE))
            .into_iter()
            .filter_map(|index| {
                let known = self.points.get(index)?;
                Some((index, known.distance_squared(point)))
            })
            .filter(|(_, distance)| *distance <= TOLERANCE * TOLERANCE)
            .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)))
            .map(|(index, _)| index);
        let index = existing.unwrap_or_else(|| {
            self.points.push(point);
            self.owners.push([false; 2]);

            let index = self.points.len() - 1;

            self.cells
                .entry(self.cell_of(point))
                .or_default()
                .push(index);
            index
        });

        if let Some(owner) = owner
            && let Some(flags) = self.owners.get_mut(index)
            && let Some(flag) = flags.get_mut(owner_index(owner))
        {
            *flag = true;
        }
        index
    }

    fn insert_vertices(&mut self, solid: &Solid, owner: Operand) -> Vec<usize> {
        solid
            .vertices()
            .map(|(_, vertex)| self.insert(vertex.point(), Some(owner)))
            .collect()
    }

    fn added_from(&self, first: usize) -> Splitters {
        self.points
            .get(first..)
            .and_then(|points| Aabb::from_points(points.iter().copied()))
            .map_or(Splitters::Nowhere, Splitters::Within)
    }

    fn owned_by(&self, vertex: usize, operand: Operand) -> bool {
        self.owners
            .get(vertex)
            .and_then(|flags| flags.get(owner_index(operand)))
            .copied()
            .unwrap_or(false)
    }

    fn near(&self, curve: &Curve, interval: Interval) -> Vec<(usize, Point3)> {
        let whole = curve.bounding_box(interval);
        let pieces = (whole.diagonal() / (CELLS_PER_PIECE * self.cell))
            .ceil()
            .clamp(1.0, MAX_CURVE_PIECES) as usize;
        let mut found: Vec<usize> = interval
            .split(pieces)
            .collect::<Vec<f64>>()
            .windows(2)
            .filter_map(|pair| Interval::new(*pair.first()?, *pair.get(1)?))
            .flat_map(|piece| self.in_box(&curve.bounding_box(piece).expanded(TOLERANCE)))
            .collect();

        found.sort_unstable();
        found.dedup();
        found
            .into_iter()
            .filter_map(|index| Some((index, *self.points.get(index)?)))
            .collect()
    }
}

#[derive(Clone, Copy, Debug)]
struct Overlap {
    edge: (Operand, EdgeId),
    face: FaceKey,
    range: Interval,
}

#[derive(Clone, Debug)]
struct Branch {
    faces: [FaceKey; 2],
    branch: IntersectionBranch,
}

fn touches(containment: Option<FaceContainment>) -> bool {
    matches!(
        containment,
        Some(FaceContainment::Inside | FaceContainment::OnBoundary)
    )
}

fn boundary_edges(solid: &Solid, face: FaceId) -> Vec<EdgeId> {
    let mut edges: Vec<EdgeId> = solid
        .face(face)
        .into_iter()
        .flat_map(|face| face.loops().iter())
        .filter_map(|loop_id| solid.face_loop(*loop_id))
        .flat_map(|face_loop| face_loop.coedges().iter())
        .filter_map(|coedge| solid.coedge(*coedge).map(|coedge| coedge.edge()))
        .collect();

    edges.sort_unstable();
    edges.dedup();
    edges
}

pub(super) fn imprint(input: &Input) -> Result<Arrangement, BooleanError> {
    let extent = Operand::BOTH
        .iter()
        .flat_map(|operand| input.faces(*operand))
        .map(|face| face.bounds)
        .reduce(Aabb::union)
        .map_or(1.0, |bounds| bounds.diagonal());
    let mut pool = Pool::new(extent);

    let first_ids = pool.insert_vertices(input.solid(Operand::First), Operand::First);
    let first_owned = pool.points.len();
    let second_ids = pool.insert_vertices(input.solid(Operand::Second), Operand::Second);
    let edge_boxes = Operand::BOTH.map(|operand| EdgeBoxes::of(input.solid(operand)));
    let mut overlaps = Vec::new();

    for (operand, boxes) in Operand::BOTH.into_iter().zip(&edge_boxes) {
        edge_hits(input, operand, boxes, &mut pool, &mut overlaps)?;
    }

    let branches = face_branches(input, &mut pool)?;

    overlaps_crossing_branches(input, &overlaps, &branches, &mut pool)?;

    let mut arrangement = Arrangement::default();
    let mut merged = Merged::default();

    let splitters = [
        if input.carrying {
            pool.added_from(first_owned)
        } else {
            Splitters::Anywhere
        },
        Splitters::Anywhere,
    ];

    for (((operand, ids), boxes), splitters) in Operand::BOTH
        .into_iter()
        .zip([&first_ids, &second_ids])
        .zip(&edge_boxes)
        .zip(splitters)
    {
        let reach = EdgeReach { boxes, splitters };

        split_edges(
            input,
            operand,
            ids,
            reach,
            &pool,
            &mut arrangement,
            &mut merged,
        )?;
    }

    for (first, second) in crossing_edges(&arrangement, &merged) {
        merged.join(first, second);
    }

    for overlap in &overlaps {
        add_overlap_cuts(input, overlap, &branches, &mut arrangement);
    }

    for branch in &branches {
        interrupt::check()?;
        clip_branch(input, branch, &mut pool, &mut arrangement, &merged)?;
    }

    let pinched = pinched_pieces(&arrangement, &merged);

    for piece in &mut arrangement.pieces {
        piece.start = merged.find(piece.start);
        piece.end = merged.find(piece.end);
    }

    arrangement.close_pinches(&pinched);
    arrangement.points = pool.points;
    arrangement.bring_ends_to_vertices();
    arrangement.representatives = deduplicate(&arrangement)?;
    Ok(arrangement)
}

fn edge_hits(
    input: &Input,
    operand: Operand,
    boxes: &EdgeBoxes,
    pool: &mut Pool,
    overlaps: &mut Vec<Overlap>,
) -> Result<(), BooleanError> {
    let other = operand.other();
    let solid = input.solid(operand);
    let target = input.solid(other);
    let classifier = input.classifier(other);

    for (edge_id, edge) in solid.edges() {
        interrupt::check()?;

        if operand == Operand::First && !input.splits_edge(operand, edge_id) {
            continue;
        }

        let curve = edge.curve();
        let bounds = boxes
            .get(edge_id)
            .copied()
            .unwrap_or_else(|| curve.bounding_box(edge.interval()));

        for face in input.faces_near(other, &bounds) {
            let target_key = FaceKey {
                operand: other,
                face: face.id,
            };

            if other == Operand::First && !input.imprints_on(target_key) {
                continue;
            }

            let Some(surface) = target.face(face.id).map(|face| face.surface()) else {
                continue;
            };
            let located = |error: IntersectionError| {
                BooleanError::from(error)
                    .or_faces(
                        edge_face_keys(solid, operand, edge_id)
                            .into_iter()
                            .chain([target_key]),
                    )
                    .or_point(|| {
                        let nearest =
                            curve.closest_parameter(face.bounds.center(), edge.interval());
                        Some(curve.point(nearest))
                    })
            };

            let found = intersect_curve_surface(curve, edge.interval(), surface, Some(face.uv))
                .map_err(located)?;

            for hit in &found.points {
                if touches(classifier.point_in_face(face.id, hit.uv)) {
                    pool.insert(hit.point, None);
                }
            }

            for overlap in &found.overlaps {
                if let Some(parameter) = shallow_crossing(curve, overlap, surface) {
                    let point = curve.point(parameter);
                    let uv = surface.project(point, Some(overlap.start_uv));

                    if touches(classifier.point_in_face(face.id, uv)) {
                        pool.insert(point, None);
                    }

                    continue;
                }

                for (parameter, uv) in [
                    (overlap.range.start(), overlap.start_uv),
                    (overlap.range.end(), overlap.end_uv),
                ] {
                    if touches(classifier.point_in_face(face.id, uv)) {
                        pool.insert(curve.point(parameter), None);
                    }
                }

                for boundary in boundary_edges(target, face.id) {
                    let Some(boundary) = target.edge(boundary) else {
                        continue;
                    };
                    let crossings = intersect_curves(
                        curve,
                        overlap.range,
                        boundary.curve(),
                        boundary.interval(),
                    )
                    .map_err(located)?;

                    for crossing in crossings.points {
                        pool.insert(crossing.point, None);
                    }
                }

                overlaps.push(Overlap {
                    edge: (operand, edge_id),
                    face: target_key,
                    range: overlap.range,
                });
            }
        }
    }
    Ok(())
}

fn signed_offset(surface: &Surface, point: Point3, hint: Point2) -> Option<f64> {
    let uv = surface.project(point, Some(hint));
    let normal = surface.normal(uv.x, uv.y)?;
    Some((point - surface.point_at(uv)).dot(normal))
}

fn shallow_crossing(
    curve: &Curve,
    overlap: &CurveSurfaceOverlap,
    surface: &Surface,
) -> Option<f64> {
    let range = overlap.range;
    let offsets: Vec<f64> = range
        .split(CROSSING_SAMPLES)
        .map(|parameter| signed_offset(surface, curve.point(parameter), overlap.start_uv))
        .collect::<Option<_>>()?;
    let (first, last) = (*offsets.first()?, *offsets.last()?);
    let sides = offsets
        .windows(2)
        .filter(|pair| matches!(pair, [a, b] if a.signum() != b.signum()))
        .count();

    let crosses = first.signum() != last.signum()
        && first.abs().max(last.abs()) >= CROSSING_SIDE
        && first.abs().min(last.abs()) >= CROSSING_FLOOR
        && sides == 1;

    if !crosses {
        return None;
    }

    let (mut low, mut high) = (range.start(), range.end());

    for _ in 0..CROSSING_BISECTIONS {
        let middle = 0.5 * (low + high);
        let offset = signed_offset(surface, curve.point(middle), overlap.start_uv)?;
        if offset.signum() == first.signum() {
            low = middle;
        } else {
            high = middle;
        }
    }
    Some(0.5 * (low + high))
}

fn edge_face_keys(solid: &Solid, operand: Operand, edge: EdgeId) -> Vec<FaceKey> {
    solid
        .edge(edge)
        .into_iter()
        .flat_map(|edge| edge.coedges().iter())
        .filter_map(|coedge| solid.coedge_face(*coedge))
        .map(|face| FaceKey { operand, face })
        .collect()
}

fn meeting_point(first: &FaceBounds, second: &FaceBounds, surface: &Surface) -> Point3 {
    let (low, high) = (
        first.bounds.min().max(second.bounds.min()),
        first.bounds.max().min(second.bounds.max()),
    );

    let middle = (low + high) * 0.5;
    surface.point_at(surface.project(middle, Some(first.uv.center())))
}

fn shared_points(pool: &Pool, faces: [&FaceBounds; 2], surfaces: [&Surface; 2]) -> Vec<Point3> {
    let [first, second] = faces;

    let low = first.bounds.min().max(second.bounds.min());
    let high = first.bounds.max().min(second.bounds.max());

    if low.cmpgt(high).any() {
        return Vec::new();
    }

    let shared = Aabb::from_point(low).including(high);
    pool.in_box(&shared)
        .into_iter()
        .filter_map(|index| pool.points.get(index).copied())
        .filter(|point| {
            surfaces
                .iter()
                .all(|surface| surface.distance(*point) <= SAME_EDGE)
        })
        .collect()
}

fn face_branches(input: &Input, pool: &mut Pool) -> Result<Vec<Branch>, BooleanError> {
    let mut branches = Vec::new();
    let mut kept_subdivisions: BTreeMap<FaceId, Subdivision<'_>> = BTreeMap::new();

    for first in input.faces(Operand::First) {
        let key = FaceKey {
            operand: Operand::First,
            face: first.id,
        };

        if !input.imprints_on(key) {
            continue;
        }

        let mut first_subdivision: Option<Subdivision<'_>> = None;

        for second in input.faces_near(Operand::Second, &first.bounds) {
            interrupt::check()?;

            let (Some(first_face), Some(second_face)) =
                (input.first.face(first.id), input.second.face(second.id))
            else {
                continue;
            };
            let faces = [
                key,
                FaceKey {
                    operand: Operand::Second,
                    face: second.id,
                },
            ];

            let hints = shared_points(
                pool,
                [first, second],
                [first_face.surface(), second_face.surface()],
            );
            let found = SurfacePatch::new(first_face.surface(), first.uv)
                .and_then(|first_patch| {
                    let second_patch = SurfacePatch::new(second_face.surface(), second.uv)?;

                    let first_subdivision =
                        first_subdivision.get_or_insert_with(|| Subdivision::new(first_patch));
                    let mut passing;

                    let second_subdivision = if Subdivision::worth_keeping(second_face.surface()) {
                        kept_subdivisions
                            .entry(second.id)
                            .or_insert_with(|| Subdivision::new(second_patch))
                    } else {
                        passing = Subdivision::new(second_patch);
                        &mut passing
                    };

                    intersect_surfaces_sharing(
                        &first_patch,
                        &second_patch,
                        &hints,
                        [first_subdivision, second_subdivision],
                    )
                })
                .map_err(|error| {
                    BooleanError::from(error)
                        .or_faces(faces)
                        .or_point(|| Some(meeting_point(first, second, first_face.surface())))
                })?;
            let SurfaceIntersection::Branches {
                branches: found,
                points,
            } = found
            else {
                continue;
            };
            let crossings = branch_crossings(&found)
                .map_err(|error| BooleanError::from(error).or_faces(faces))?
                .into_iter()
                .map(|point| {
                    let uv = [first_face.surface(), second_face.surface()]
                        .map(|surface| surface.project(point, None));
                    (point, uv)
                });
            let isolated = points.iter().map(|point| (point.point, point.uv));

            for (point, [first_uv, second_uv]) in isolated.chain(crossings) {
                let inside = touches(
                    input
                        .classifier(Operand::First)
                        .point_in_face(first.id, first_uv),
                ) && touches(
                    input
                        .classifier(Operand::Second)
                        .point_in_face(second.id, second_uv),
                );

                if inside {
                    pool.insert(point, None);
                }
            }

            branches.extend(found.into_iter().map(|branch| Branch { faces, branch }));
        }
    }
    Ok(branches)
}

fn overlaps_crossing_branches(
    input: &Input,
    overlaps: &[Overlap],
    branches: &[Branch],
    pool: &mut Pool,
) -> Result<(), BooleanError> {
    for overlap in overlaps {
        interrupt::check()?;

        let (operand, edge_id) = overlap.edge;
        let solid = input.solid(operand);

        let (Some(edge), Some(face)) = (solid.edge(edge_id), input.face(overlap.face)) else {
            continue;
        };
        let own_faces = edge_face_keys(solid, operand, edge_id);
        let meeting = branches.iter().filter(|branch| {
            branch.faces.contains(&overlap.face)
                && own_faces.iter().any(|own| branch.faces.contains(own))
        });

        for branch in meeting {
            let found = intersect_curves(
                edge.curve(),
                overlap.range,
                &branch.branch.curve,
                branch.branch.range,
            )
            .map_err(|error| BooleanError::from(error).or_faces(branch.faces))?;

            for crossing in found.points.iter().filter(|crossing| !crossing.tangent) {
                let uv = face.surface().project(crossing.point, None);
                let inside = input
                    .classifier(overlap.face.operand)
                    .point_in_face(overlap.face.face, uv);

                if touches(inside) {
                    pool.insert(crossing.point, None);
                }
            }
        }
    }
    Ok(())
}

fn branch_crossings(branches: &[IntersectionBranch]) -> Result<Vec<Point3>, IntersectionError> {
    let mut crossings = Vec::new();

    for (index, first) in branches.iter().enumerate() {
        for second in branches.iter().skip(index + 1) {
            let found = intersect_curves(&first.curve, first.range, &second.curve, second.range)?;

            crossings.extend(found.points.into_iter().map(|crossing| crossing.point));
        }
    }
    Ok(crossings)
}

#[derive(Clone, Debug, Default)]
struct Merged {
    parents: BTreeMap<usize, usize>,
}

impl Merged {
    fn find(&self, vertex: usize) -> usize {
        let mut current = vertex;
        let mut steps = 0;

        while let Some(parent) = self.parents.get(&current)
            && *parent != current
            && steps <= self.parents.len()
        {
            current = *parent;
            steps += 1;
        }
        current
    }

    fn join(&mut self, first: usize, second: usize) {
        let (first, second) = (self.find(first), self.find(second));

        if first != second {
            self.parents.insert(first.max(second), first.min(second));
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Pinch {
    piece: usize,
    meeting: f64,
}

fn pinched_pieces(arrangement: &Arrangement, merged: &Merged) -> Vec<Pinch> {
    arrangement
        .pieces
        .iter()
        .enumerate()
        .filter(|(_, piece)| {
            piece.start != piece.end && merged.find(piece.start) == merged.find(piece.end)
        })
        .filter(|(index, _)| {
            arrangement
                .curve(*index)
                .is_some_and(|(curve, piece)| !curve.is_longer_than(piece.interval, PINCHED_PIECE))
        })
        .map(|(index, piece)| {
            let kept = merged.find(piece.start);
            let meeting = if piece.start == kept {
                piece.interval.start()
            } else if piece.end == kept {
                piece.interval.end()
            } else {
                piece.interval.middle()
            };
            Pinch {
                piece: index,
                meeting,
            }
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ShortPiece {
    ends: (usize, usize),
    beyond: (usize, usize),
}

impl ShortPiece {
    fn crosses(&self, other: &Self) -> bool {
        self.ends == other.ends
            && self.beyond.0 != other.beyond.0
            && self.beyond.1 != other.beyond.1
    }
}

fn crossing_edges(arrangement: &Arrangement, merged: &Merged) -> Vec<(usize, usize)> {
    let [first, second] =
        Operand::BOTH.map(|operand| short_edge_pieces(arrangement, merged, operand));

    first
        .iter()
        .filter(|piece| second.iter().any(|other| piece.crosses(other)))
        .map(|piece| piece.ends)
        .collect()
}

fn short_edge_pieces(
    arrangement: &Arrangement,
    merged: &Merged,
    operand: Operand,
) -> Vec<ShortPiece> {
    let mut short = Vec::new();

    for ((owner, _), pieces) in &arrangement.edge_pieces {
        if *owner != operand {
            continue;
        }

        for piece in pieces {
            let Some((curve, data)) = arrangement.curve(*piece) else {
                continue;
            };
            let (start, end) = (merged.find(data.start), merged.find(data.end));

            if start == end || curve.is_longer_than(data.interval, PINCHED_PIECE) {
                continue;
            }

            let (low, high) = (start.min(end), start.max(end));
            let beyond = |vertex: usize| far_end(arrangement, merged, pieces, *piece, vertex);

            if let Some(beyond) = beyond(low).zip(beyond(high)) {
                short.push(ShortPiece {
                    ends: (low, high),
                    beyond,
                });
            }
        }
    }
    short
}

fn far_end(
    arrangement: &Arrangement,
    merged: &Merged,
    pieces: &[usize],
    piece: usize,
    vertex: usize,
) -> Option<usize> {
    pieces
        .iter()
        .filter(|other| **other != piece)
        .filter_map(|other| arrangement.piece(*other))
        .find_map(|other| {
            let (start, end) = (merged.find(other.start), merged.find(other.end));
            if start == vertex {
                Some(end)
            } else if end == vertex {
                Some(start)
            } else {
                None
            }
        })
}

#[derive(Clone, Copy)]
struct EdgeReach<'a> {
    boxes: &'a EdgeBoxes,
    splitters: Splitters,
}

impl EdgeReach<'_> {
    fn may_split(&self, edge: EdgeId) -> bool {
        self.splitters.may_reach(self.boxes.get(edge))
    }
}

fn split_edges(
    input: &Input,
    operand: Operand,
    vertex_ids: &[usize],
    reach: EdgeReach,
    pool: &Pool,
    arrangement: &mut Arrangement,
    merged: &mut Merged,
) -> Result<(), BooleanError> {
    let solid = input.solid(operand);

    for (edge_id, edge) in solid.edges() {
        interrupt::check()?;

        let curve = edge.curve();
        let interval = edge.interval();
        let (Some(start), Some(end)) = (
            vertex_ids.get(edge.start().index()).copied(),
            vertex_ids.get(edge.end().index()).copied(),
        ) else {
            return Err(BooleanError::split()
                .or_faces(edge_face_keys(solid, operand, edge_id))
                .or_point(|| Some(curve.point(interval.middle()))));
        };

        let mut stops = vec![(interval.start(), start), (interval.end(), end)];
        let near = if input.splits_edge(operand, edge_id) && reach.may_split(edge_id) {
            tally::add_searched_edge();
            pool.near(curve, interval)
        } else {
            Vec::new()
        };

        for (vertex, point) in near {
            if pool.owned_by(vertex, operand) {
                continue;
            }

            let parameter = curve.closest_parameter(point, interval);
            let inside = parameter > interval.start() && parameter < interval.end();

            if inside && curve.point(parameter).distance(point) <= TOLERANCE {
                stops.push((parameter, vertex));
            }
        }

        stops.sort_by(|a, b| a.0.total_cmp(&b.0));

        let source = arrangement.add_source(Source {
            curve: curve.clone(),
            name: edge.name(),
            edge: Some((operand, edge_id)),
        });
        let mut pieces = Vec::with_capacity(stops.len());

        for pair in stops.windows(2) {
            let [(from, start), (to, end)] = pair else {
                continue;
            };

            let Some(range) = Interval::new(*from, *to) else {
                merged.join(*start, *end);
                continue;
            };

            if !curve.is_longer_than(range, TOLERANCE) {
                merged.join(*start, *end);
                continue;
            }

            pieces.push(arrangement.add_piece(Piece {
                source,
                interval: range,
                start: *start,
                end: *end,
            }));
        }

        arrangement.edge_pieces.insert((operand, edge_id), pieces);
    }
    Ok(())
}

fn lies_on(surface: &Surface, curve: &Curve, range: Interval) -> bool {
    EDGE_SAMPLES
        .iter()
        .all(|fraction| surface.distance(curve.point(range.at(*fraction))) <= TOLERANCE)
}

fn add_overlap_cuts(
    input: &Input,
    overlap: &Overlap,
    branches: &[Branch],
    arrangement: &mut Arrangement,
) {
    let (Some(face), Some(bounds)) = (input.face(overlap.face), input.bounds(overlap.face)) else {
        return;
    };
    let surface = face.surface();
    let classifier = input.classifier(overlap.face.operand);
    let slack = RANGE_SLACK * (1.0 + overlap.range.end().abs());
    let mut cuts = Vec::new();

    for piece in arrangement.edge_pieces(overlap.edge.0, overlap.edge.1) {
        let Some((curve, data)) = arrangement.curve(*piece) else {
            continue;
        };
        let middle = data.interval.middle();

        if middle < overlap.range.start() - slack || middle > overlap.range.end() + slack {
            continue;
        }

        let ends = [data.interval.start(), data.interval.end()].map(|end| curve.point(end));

        if !lies_on(surface, curve, data.interval)
            || met_elsewhere(input, overlap, branches, curve.point(middle), ends)
        {
            continue;
        }

        let containment = |fraction: f64| {
            let point = curve.point(data.interval.at(fraction));
            let uv = surface.project(point, Some(bounds.uv.center()));
            classifier.point_in_face(overlap.face.face, uv)
        };
        let samples: &[f64] = match input.overlap_cuts {
            OverlapCuts::AtMiddle => &[MIDDLE],
            OverlapCuts::WhereverInside => &INSIDE_SAMPLES,
        };

        let found: Vec<Option<FaceContainment>> =
            samples.iter().copied().map(containment).collect();
        let outside = found
            .iter()
            .any(|class| matches!(class, Some(FaceContainment::Outside) | None));

        if !outside && found.contains(&Some(FaceContainment::Inside)) {
            cuts.push(*piece);
        }
    }

    arrangement
        .cuts
        .entry(overlap.face)
        .or_default()
        .extend(cuts);
}

fn met_elsewhere(
    input: &Input,
    overlap: &Overlap,
    branches: &[Branch],
    middle: Point3,
    ends: [Point3; 2],
) -> bool {
    let (operand, edge) = overlap.edge;
    let Some(surface) = input.face(overlap.face).map(|face| face.surface()) else {
        return false;
    };

    let faces = edge_face_keys(input.solid(operand), operand, edge);
    !faces.is_empty()
        && faces.iter().all(|key| {
            let Some(own) = input.face(*key) else {
                return false;
            };

            if own.surface().same_surface(surface).is_some()
                || !along_each_other(own.surface(), surface, middle)
            {
                return false;
            }

            let meeting: Vec<&Branch> = branches
                .iter()
                .filter(|branch| branch.faces.contains(key) && branch.faces.contains(&overlap.face))
                .collect();
            meeting
                .iter()
                .any(|branch| ends.iter().any(|end| on_branch(branch, *end)))
                && meeting.iter().all(|branch| !on_branch(branch, middle))
        })
}

fn on_branch(branch: &Branch, point: Point3) -> bool {
    let curve = &branch.branch.curve;
    let range = branch.branch.range;
    curve
        .point(curve.closest_parameter(point, range))
        .distance(point)
        <= TOLERANCE
}

fn along_each_other(first: &Surface, second: &Surface, point: Point3) -> bool {
    let [first, second] = [first, second].map(|surface| {
        let uv = surface.project(point, None);
        surface.normal(uv.x, uv.y)
    });
    first
        .zip(second)
        .is_some_and(|(first, second)| first.cross(second).length() <= ALONG_SINE)
}

fn face_uvs(
    input: &Input,
    branch: &Branch,
    parameter: f64,
    point: Point3,
) -> Option<[(FaceKey, Point2); 2]> {
    let hints = match &branch.branch.curve {
        Curve::Intersection(curve) => curve.uv_at(parameter).map(Some),
        _ => [None, None],
    };
    let mut located = [(branch.faces[0], Point2::ZERO); 2];

    for ((slot, key), hint) in located.iter_mut().zip(branch.faces).zip(hints) {
        let surface = input.face(key)?.surface();
        let hint = hint.or_else(|| input.bounds(key).map(|bounds| bounds.uv.center()));

        *slot = (key, surface.project(point, hint));
    }
    Some(located)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Placement {
    Inside,
    Touching,
    Outside,
}

fn placement(input: &Input, branch: &Branch, interval: Interval) -> Placement {
    let mut inside = [false; 2];

    for fraction in INSIDE_SAMPLES {
        let parameter = interval.at(fraction);
        let point = branch.branch.curve.point(parameter);

        let Some(located) = face_uvs(input, branch, parameter, point) else {
            return Placement::Outside;
        };

        for (seen, (key, uv)) in inside.iter_mut().zip(located) {
            match input.classifier(key.operand).point_in_face(key.face, uv) {
                Some(FaceContainment::Inside) => *seen = true,
                Some(FaceContainment::OnBoundary) => {}
                Some(FaceContainment::Outside) | None => return Placement::Outside,
            }
        }

        if inside.iter().all(|seen| *seen) {
            return Placement::Inside;
        }
    }
    Placement::Touching
}

fn edge_bounds(input: &Input, (operand, edge): (Operand, EdgeId), face: FaceKey) -> bool {
    let solid = input.solid(operand);
    face.operand == operand
        && solid.edge(edge).is_some_and(|edge| {
            edge.coedges()
                .iter()
                .any(|coedge| solid.coedge_face(*coedge) == Some(face.face))
        })
}

fn edges_along(
    arrangement: &Arrangement,
    merged: &Merged,
    curve: &Curve,
    interval: Interval,
    ends: [usize; 2],
) -> Vec<(Operand, EdgeId)> {
    let unordered = |[a, b]: [usize; 2]| {
        let [a, b] = [merged.find(a), merged.find(b)];
        [a.min(b), a.max(b)]
    };
    let ends = unordered(ends);
    arrangement
        .pieces
        .iter()
        .filter_map(|piece| {
            let source = arrangement.source(piece.source)?;
            let edge = source.edge?;
            let along = unordered([piece.start, piece.end]) == ends
                && EDGE_SAMPLES.iter().all(|fraction| {
                    let point = curve.point(interval.at(*fraction));
                    let along = source.curve.closest_parameter(point, piece.interval);
                    source.curve.point(along).distance(point) <= SAME_EDGE
                });
            along.then_some(edge)
        })
        .collect()
}

fn cuts_beside_edge(
    input: &Input,
    branch: &Branch,
    arrangement: &Arrangement,
    merged: &Merged,
    interval: Interval,
    ends: [usize; 2],
) -> bool {
    let edges = edges_along(arrangement, merged, &branch.branch.curve, interval, ends);
    !edges.is_empty()
        && branch
            .faces
            .iter()
            .any(|face| !edges.iter().any(|edge| edge_bounds(input, *edge, *face)))
}

fn kept_piece(
    input: &Input,
    branch: &Branch,
    arrangement: &Arrangement,
    merged: &Merged,
    interval: Interval,
    ends: [Option<usize>; 2],
) -> bool {
    let curve = &branch.branch.curve;
    match placement(input, branch, interval) {
        Placement::Inside => true,
        Placement::Outside => false,

        Placement::Touching => {
            !curve.is_longer_than(interval, UNJUDGED_PIECE)
                || matches!(ends, [Some(start), Some(end)]
                    if cuts_beside_edge(input, branch, arrangement, merged, interval, [start, end]))
                || branch
                    .faces
                    .iter()
                    .all(|key| cuts_within(input, branch, *key, interval))
        }
    }
}

fn cuts_within(input: &Input, branch: &Branch, key: FaceKey, interval: Interval) -> bool {
    let Some(face) = input.face(key) else {
        return false;
    };
    let classifier = input.classifier(key.operand);
    let surface = face.surface();
    let hint = input.bounds(key).map(|bounds| bounds.uv.center());
    let curve = &branch.branch.curve;
    let points = INSIDE_SAMPLES.map(|fraction| curve.point(interval.at(fraction)));

    let containment = points.map(|point| {
        let uv = surface.project(point, hint);
        classifier.point_in_face(key.face, uv)
    });

    if containment.contains(&Some(FaceContainment::Inside)) {
        return true;
    }

    let along_one_edge = boundary_edges(input.solid(key.operand), key.face)
        .into_iter()
        .filter_map(|edge| input.solid(key.operand).edge(edge))
        .any(|edge| {
            points.iter().all(|point| {
                let along = edge.curve().closest_parameter(*point, edge.interval());
                edge.curve().point(along).distance(*point) <= TOLERANCE
            })
        });
    let middle = surface.project(curve.point(interval.middle()), hint);
    !along_one_edge && classifier.exactly_inside_face(key.face, middle) == Some(true)
}

fn branch_stops(
    curve: &Curve,
    range: Interval,
    closed: bool,
    pool: &Pool,
) -> Result<Vec<(f64, usize)>, Interrupted> {
    let mut stops: Vec<(f64, usize)> = Vec::new();

    for (vertex, point) in pool.near(curve, range) {
        interrupt::check()?;

        let parameter = curve.closest_parameter(point, range);

        if curve.point(parameter).distance(point) > TOLERANCE {
            continue;
        }

        let parameter = if closed && curve.point(range.start()).distance(point) <= TOLERANCE {
            range.start()
        } else {
            parameter
        };

        stops.push((parameter, vertex));
    }

    stops.sort_by(|a, b| a.0.total_cmp(&b.0));
    stops.dedup_by_key(|stop| stop.1);
    Ok(stops)
}

fn clip_branch(
    input: &Input,
    branch: &Branch,
    pool: &mut Pool,
    arrangement: &mut Arrangement,
    merged: &Merged,
) -> Result<(), Interrupted> {
    let curve = &branch.branch.curve;
    let range = branch.branch.range;
    let closed = branch.branch.closed;

    let mut stops = branch_stops(curve, range, closed, pool)?;

    let segments: Vec<(Mark, Mark)> = if closed {
        if stops.is_empty() {
            let vertex = pool.insert(curve.point(range.start()), None);

            stops.push((range.start(), vertex));
        }

        let period = range.length();
        let wrap = stops
            .first()
            .map(|(parameter, vertex)| (parameter + period, Some(*vertex)));
        stops
            .iter()
            .map(|(parameter, vertex)| (*parameter, Some(*vertex)))
            .chain(wrap)
            .collect::<Vec<_>>()
            .windows(2)
            .filter_map(|pair| match pair {
                [a, b] => Some((*a, *b)),
                _ => None,
            })
            .collect()
    } else {
        let mut marks: Vec<Mark> = Vec::with_capacity(stops.len() + 2);
        let covered = |parameter: f64| {
            let point = curve.point(parameter);
            stops.iter().any(|(_, vertex)| {
                pool.points
                    .get(*vertex)
                    .is_some_and(|known| known.distance(point) <= TOLERANCE)
            })
        };

        if !covered(range.start()) {
            marks.push((range.start(), None));
        }

        marks.extend(
            stops
                .iter()
                .map(|(parameter, vertex)| (*parameter, Some(*vertex))),
        );

        if !covered(range.end()) {
            marks.push((range.end(), None));
        }
        marks
            .windows(2)
            .filter_map(|pair| match pair {
                [a, b] => Some((*a, *b)),
                _ => None,
            })
            .collect()
    };
    let mut source = None;

    for ((from, start), (to, end)) in segments {
        interrupt::check()?;

        let Some(interval) = Interval::new(from, to) else {
            continue;
        };

        if !curve.is_longer_than(interval, TOLERANCE)
            || !kept_piece(input, branch, arrangement, merged, interval, [start, end])
        {
            continue;
        }

        let start = start.unwrap_or_else(|| pool.insert(curve.point(from), None));
        let end = end.unwrap_or_else(|| pool.insert(curve.point(to), None));
        let source = *source.get_or_insert_with(|| {
            let names = branch
                .faces
                .map(|key| input.face(key).map(|face| face.name()).unwrap_or_default());
            arrangement.add_source(Source {
                curve: curve.clone(),
                name: EdgeName::between(names[0], names[1]),
                edge: None,
            })
        });

        let piece = arrangement.add_piece(Piece {
            source,
            interval,
            start,
            end,
        });

        for key in branch.faces {
            arrangement.cuts.entry(key).or_default().push(piece);
        }
    }
    Ok(())
}

fn same_piece(arrangement: &Arrangement, first: usize, second: usize) -> Option<Sense> {
    let (first_curve, first_piece) = arrangement.curve(first)?;
    let (second_curve, second_piece) = arrangement.curve(second)?;
    let mut relation = None;

    for fraction in EDGE_SAMPLES {
        let parameter = first_piece.interval.at(fraction);
        let point = first_curve.point(parameter);
        let on_second = second_curve.closest_parameter(point, second_piece.interval);

        if second_curve.point(on_second).distance(point) > SAME_EDGE {
            return None;
        }

        if relation.is_none() {
            let along = first_curve
                .evaluate(parameter)
                .first
                .dot(second_curve.evaluate(on_second).first);

            relation = Some(Sense::from_sign(along));
        }
    }

    let relation = relation?;

    if first_piece.is_closed() {
        return Some(relation);
    }

    let expected = if relation.is_same() {
        (second_piece.start, second_piece.end)
    } else {
        (second_piece.end, second_piece.start)
    };
    (expected == (first_piece.start, first_piece.end)).then_some(relation)
}

fn pinched_apart(arrangement: &Arrangement, first: usize, second: usize) -> bool {
    let edge_of = |piece: usize| {
        arrangement
            .piece(piece)
            .and_then(|data| arrangement.source(data.source))
            .and_then(|source| source.edge)
    };
    match (edge_of(first), edge_of(second)) {
        (Some((first_operand, first_edge)), Some((second_operand, second_edge))) => {
            first_operand == second_operand && first_edge != second_edge
        }

        _ => false,
    }
}

fn deduplicate(arrangement: &Arrangement) -> Result<Vec<(usize, Sense)>, Interrupted> {
    let count = arrangement.pieces.len();
    let mut representatives: Vec<(usize, Sense)> =
        (0..count).map(|index| (index, Sense::Same)).collect();
    let mut groups: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();

    for (index, piece) in arrangement.pieces.iter().enumerate() {
        let key = (piece.start.min(piece.end), piece.start.max(piece.end));

        groups.entry(key).or_default().push(index);
    }

    for members in groups.values() {
        for (position, first) in members.iter().enumerate() {
            if representatives
                .get(*first)
                .is_none_or(|(rep, _)| rep != first)
            {
                continue;
            }

            for second in members.iter().skip(position + 1) {
                interrupt::check()?;

                if representatives
                    .get(*second)
                    .is_none_or(|(rep, _)| rep != second)
                {
                    continue;
                }

                if !pinched_apart(arrangement, *first, *second)
                    && let Some(relation) = same_piece(arrangement, *second, *first)
                    && let Some(slot) = representatives.get_mut(*second)
                {
                    *slot = (*first, relation);
                }
            }
        }
    }
    Ok(representatives)
}
