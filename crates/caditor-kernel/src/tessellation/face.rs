use std::collections::{BTreeMap, BTreeSet};

use caditor_geometry::{Aabb, Aabb2, Point2, Point3, Vector3, larger};
use spade::Point2 as PlanePoint;

use crate::{
    box_tree::BoxTree,
    coordinates::distance_to_segment,
    curve::Curve,
    interrupt::{self, Interrupted},
    sense::Sense,
    surface::Surface,
    tessellation::{
        EdgeSampling, MeshNormal, POLL_EVERY, TessellationError, constrained,
        density::{Density, density},
        insertion::scatter,
        patch::{FacePatch, PatchPosition, PatchShape, PatchVertex},
        pieces,
        refinement::{FINE, RefinedPoint},
    },
    tolerance::{LINEAR_RESOLUTION, SamplingTolerance},
    topology::{CoedgeId, EdgeId, Face, FaceId, LoopId, Solid, signed_area},
};

const UV_MERGE: f64 = 1e-9;
const JOINT_PARAMETER_GAP: f64 = 1e-6;
const OFF_POLE_JOINT_PARAMETER_GAP: f64 = 1e-3;
const GRID_CLEARANCE: f64 = 0.3;
const GRID_NUDGE: f64 = 1e-6;
const GRID_BAND_MARGIN: f64 = 1e-9;
const BESIDE_SHARE: f64 = 1e-6;
const TINY_COORDINATE: f64 = 1e-30;
const MAX_GAP_PIECES: f64 = 4096.0;
const NORMAL_NUDGE: f64 = 1e-3;
const MAX_POLE_EDGE_PIECES: usize = 1024;
const PARALLEL_ENDS: f64 = 1e-6;
const CUSP_ENDS: f64 = 0.1;
const CUSP_SEGMENTS: usize = 16;
const SHALLOW_CROSSING: f64 = 0.5;
const INVERTED_BOW_SHARE: f64 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BoundaryPoint {
    pub uv: Point2,
    pub position: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum EdgeEnd {
    Start,
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct EndPiece {
    pub edge: EdgeId,
    pub end: EdgeEnd,
    pub from_end: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct SegmentPiece {
    pub edge: EdgeId,
    pub after: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct BoundarySegment {
    piece: SegmentPiece,
    ends: [Point2; 2],
    length: f64,
}

impl BoundarySegment {
    fn crosses_shallowly(&self, other: &Self) -> bool {
        let [along, beside] = [self, other].map(|segment| segment.ends[1] - segment.ends[0]);
        along.perp_dot(beside).abs() <= SHALLOW_CROSSING * along.length() * beside.length()
    }

    fn uv_box(&self) -> Aabb {
        let [start, end] = self.ends.map(|uv| Point3::new(uv.x, uv.y, 0.0));
        Aabb::from_point(start).including(end)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct EndSegment {
    edge: EdgeId,
    end: EdgeEnd,
    coedge: CoedgeId,
    at: BoundaryPoint,
    toward: Point2,
    length: f64,
}

impl EndSegment {
    fn runs_along(&self, other: &Self) -> bool {
        let (along, beside) = (self.toward - self.at.uv, other.toward - other.at.uv);
        along.dot(beside) > 0.0
            && along.perp_dot(beside).abs() <= PARALLEL_ENDS * along.length() * beside.length()
    }

    fn leaves_with(&self, other: &Self) -> bool {
        let (along, beside) = (self.toward - self.at.uv, other.toward - other.at.uv);
        along.dot(beside) > 0.0
            && along.perp_dot(beside).abs() <= CUSP_ENDS * along.length() * beside.length()
    }

    fn piece(&self, from_end: usize) -> EndPiece {
        EndPiece {
            edge: self.edge,
            end: self.end,
            from_end,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct LocalPoint {
    uv: Point2,
    position: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Scaled<'a> {
    Cells(&'a Density),
    Speeds {
        origin: Point2,
        u_scale: f64,
        v_scale: f64,
    },
}

impl<'a> Scaled<'a> {
    fn of(bounds: Aabb2, density: &'a Density) -> Self {
        if density.gridded() {
            Self::Cells(density)
        } else {
            Self::Speeds {
                origin: bounds.min(),
                u_scale: density.u.speed(),
                v_scale: density.v.speed(),
            }
        }
    }

    fn map(&self, uv: Point2) -> Point2 {
        let mapped = match self {
            Self::Cells(density) => density.index(uv),

            Self::Speeds {
                origin,
                u_scale,
                v_scale,
            } => {
                let offset = uv - *origin;
                Point2::new(offset.x * u_scale, offset.y * v_scale)
            }
        };
        Point2::new(snap(mapped.x), snap(mapped.y))
    }
}

fn snap(value: f64) -> f64 {
    if value.abs() < TINY_COORDINATE {
        0.0
    } else {
        value
    }
}

pub(crate) struct Budget {
    pub limit: usize,
    pub placed: usize,
    pub tolerance: SamplingTolerance,
    pub density: Option<Density>,
    pub threads: usize,
}

pub(crate) fn triangulate(
    face: &Face,
    face_id: FaceId,
    loops: Vec<Vec<BoundaryPoint>>,
    budget: &Budget,
) -> Result<FacePatch, TessellationError> {
    let tolerance = &budget.tolerance;
    let surface = face.surface();
    let Some(bounds) = Aabb2::from_points(loops.iter().flatten().map(|point| point.uv)) else {
        return Ok(FacePatch::default());
    };

    let density = match &budget.density {
        Some(density) => density.clone(),
        None => density(surface, bounds, tolerance)?,
    };
    let loops: Vec<Vec<BoundaryPoint>> = loops
        .into_iter()
        .map(|points| close_gaps(points, &density))
        .collect();
    let scaled = Scaled::of(bounds, &density);
    let mut points = FacePoints::new(face_id, scaled);

    for boundary in &loops {
        points.add_loop(boundary)?;
    }

    let grid = grid_points(&loops, &scaled)?;
    let grid_size = grid.len();

    if budget.placed.saturating_add(grid_size) > budget.limit {
        return Err(TessellationError::TooLarge);
    }

    for (index, (uv, nudge)) in grid.into_iter().enumerate() {
        if index.is_multiple_of(POLL_EVERY) {
            interrupt::check()?;
        }

        points.add_interior(uv, nudge)?;
    }

    let shape = PatchShape {
        grid: grid_size,
        points: points.points.len(),
        in_pieces: pieces::allowed(points.points.len(), budget.placed),
    };
    points
        .triangulate(shape, budget.threads)?
        .emit(surface, face.sense(), shape)
}

pub(crate) struct PoleSampling {
    pub density: Density,
    pub edges: Vec<(EdgeId, usize)>,
}

pub(crate) fn pole_sampling(
    solid: &Solid,
    face_id: FaceId,
    tolerance: &SamplingTolerance,
) -> Result<Option<PoleSampling>, TessellationError> {
    let face = solid
        .face(face_id)
        .ok_or(TessellationError::MissingEntity)?;
    let surface = face.surface();
    let poles = surface.poles();

    if poles.is_empty() {
        return Ok(None);
    }

    let mut coedges = Vec::new();

    for loop_id in face.loops() {
        let face_loop = solid
            .face_loop(*loop_id)
            .ok_or(TessellationError::MissingEntity)?;

        for coedge_id in face_loop.coedges() {
            coedges.push(
                solid
                    .coedge(*coedge_id)
                    .ok_or(TessellationError::MissingEntity)?,
            );
        }
    }

    let uvs = coedges
        .iter()
        .flat_map(|coedge| coedge.pcurve().samples().iter().map(|sample| sample.uv));
    let Some(bounds) = Aabb2::from_points(uvs) else {
        return Ok(None);
    };
    let density = density(surface, bounds, tolerance)?;
    let mut segments = Vec::new();

    for coedge in coedges {
        let edge = solid
            .edge(coedge.edge())
            .ok_or(TessellationError::MissingEntity)?;

        if !matches!(edge.curve(), Curve::Line(_)) {
            continue;
        }

        let at_pole = [edge.start(), edge.end()].into_iter().any(|vertex| {
            solid.vertex(vertex).is_some_and(|vertex| {
                poles
                    .iter()
                    .any(|pole| pole.point.distance(vertex.point()) <= LINEAR_RESOLUTION)
            })
        });

        if !at_pole {
            continue;
        }

        let pcurve = coedge.pcurve();
        let rows = density.v.index(pcurve.end().y) - density.v.index(pcurve.start().y);
        let pieces = rows.abs().round();

        if pieces.is_finite() && pieces >= 2.0 {
            segments.push((coedge.edge(), (pieces as usize).min(MAX_POLE_EDGE_PIECES)));
        }
    }
    Ok(Some(PoleSampling {
        density,
        edges: segments,
    }))
}

pub(crate) fn boundary_loops(
    solid: &Solid,
    face: &Face,
    samplings: &[EdgeSampling],
    joint_reach: f64,
) -> Result<Vec<Vec<BoundaryPoint>>, TessellationError> {
    let surface = face.surface();
    let mut loops = Vec::with_capacity(face.loops().len());

    for loop_id in face.loops() {
        let face_loop = solid
            .face_loop(*loop_id)
            .ok_or(TessellationError::MissingEntity)?;
        let mut points: Vec<BoundaryPoint> = Vec::new();

        for coedge_id in face_loop.coedges() {
            let coedge = solid
                .coedge(*coedge_id)
                .ok_or(TessellationError::MissingEntity)?;
            let sampling = samplings
                .get(coedge.edge().index())
                .ok_or(TessellationError::MissingEntity)?;
            let count = sampling.parameters.len();
            let mut order: Vec<usize> = (0..count).collect();

            if coedge.sense() == Sense::Reversed {
                order.reverse();
            }

            let pcurve = coedge.pcurve();

            for (step, index) in order.into_iter().enumerate() {
                if step.is_multiple_of(POLL_EVERY) {
                    interrupt::check()?;
                }

                let (Some(parameter), Some(point), Some(position)) = (
                    sampling.parameters.get(index),
                    sampling.points.get(index),
                    sampling.positions.get(index),
                ) else {
                    return Err(TessellationError::MissingEntity);
                };

                let uv = if step == 0 {
                    pcurve.start()
                } else if step + 1 == count {
                    pcurve.end()
                } else {
                    surface.project(*point, Some(pcurve.uv_at(*parameter)))
                };

                push_distinct(
                    surface,
                    joint_reach,
                    &mut points,
                    BoundaryPoint {
                        uv,
                        position: *position,
                    },
                );
            }
        }

        if points.len() > 1
            && let (Some(first), Some(last)) = (points.first(), points.last())
            && (coincide(first, last) || joined(surface, last, first, joint_reach))
        {
            points.pop();
        }

        loops.push(points);
    }

    share_revisited_vertices(surface, joint_reach, &mut loops);
    Ok(loops)
}

pub(crate) fn overlapping_ends(
    solid: &Solid,
    face_id: FaceId,
    samplings: &[EdgeSampling],
) -> Result<BTreeSet<EndPiece>, TessellationError> {
    let face = solid
        .face(face_id)
        .ok_or(TessellationError::MissingEntity)?;
    let surface = face.surface();
    let mut at_vertex: BTreeMap<u32, Vec<EndSegment>> = BTreeMap::new();

    for loop_id in face.loops() {
        let face_loop = solid
            .face_loop(*loop_id)
            .ok_or(TessellationError::MissingEntity)?;

        for coedge_id in face_loop.coedges() {
            let coedge = solid
                .coedge(*coedge_id)
                .ok_or(TessellationError::MissingEntity)?;
            let sampling = samplings
                .get(coedge.edge().index())
                .ok_or(TessellationError::MissingEntity)?;
            let pcurve = coedge.pcurve();
            let last = sampling.parameters.len().saturating_sub(1);

            for (end, index, neighbour) in [
                (EdgeEnd::Start, 0, 1),
                (EdgeEnd::End, last, last.saturating_sub(1)),
            ] {
                let (Some(point), Some(position), Some(next), Some(parameter)) = (
                    sampling.points.get(index),
                    sampling.positions.get(index),
                    sampling.points.get(neighbour),
                    sampling.parameters.get(neighbour),
                ) else {
                    return Err(TessellationError::MissingEntity);
                };
                let uv = if (end == EdgeEnd::Start) == coedge.sense().is_same() {
                    pcurve.start()
                } else {
                    pcurve.end()
                };

                at_vertex.entry(*position).or_default().push(EndSegment {
                    edge: coedge.edge(),
                    end,
                    coedge: *coedge_id,
                    at: BoundaryPoint {
                        uv,
                        position: *position,
                    },
                    toward: surface.project(*next, Some(pcurve.uv_at(*parameter))),
                    length: point.distance(*next),
                });
            }
        }
    }

    let mut longer = BTreeSet::new();

    for ends in at_vertex.values() {
        for (index, first) in ends.iter().enumerate() {
            for second in ends.iter().skip(index + 1) {
                let distinct = (first.edge, first.end) != (second.edge, second.end);
                let together = coincide(&first.at, &second.at)
                    || joined(surface, &first.at, &second.at, LINEAR_RESOLUTION);

                if !(distinct && together) {
                    continue;
                }
                if first.runs_along(second) {
                    let split = if second.length > first.length {
                        second
                    } else {
                        first
                    };

                    longer.insert(split.piece(0));
                } else if first.leaves_with(second) {
                    longer.extend(crossings(solid, surface, samplings, [first, second])?);
                }
            }
        }
    }
    Ok(longer)
}

pub(crate) fn crossing_segments(
    solid: &Solid,
    face_id: FaceId,
    samplings: &[EdgeSampling],
) -> Result<BTreeSet<SegmentPiece>, TessellationError> {
    let face = solid
        .face(face_id)
        .ok_or(TessellationError::MissingEntity)?;
    let segments = boundary_segments(solid, face, samplings)?;
    let tree = BoxTree::new(segments.iter().map(BoundarySegment::uv_box));
    let mut parted = BTreeSet::new();

    for (index, segment) in segments.iter().enumerate() {
        if index.is_multiple_of(POLL_EVERY) {
            interrupt::check()?;
        }

        for other_index in tree.overlapping(&segment.uv_box(), 0.0) {
            let Some(other) = segments.get(other_index) else {
                return Err(TessellationError::MissingEntity);
            };

            if other_index <= index || !segments_cross(segment.ends, other.ends) {
                continue;
            }
            if segment.crosses_shallowly(other) {
                parted.insert(if other.length > segment.length {
                    other.piece
                } else {
                    segment.piece
                });
            } else {
                parted.extend(more_bowed(solid, samplings, [segment.piece, other.piece])?);
            }
        }
    }
    Ok(parted)
}

fn more_bowed(
    solid: &Solid,
    samplings: &[EdgeSampling],
    pieces: [SegmentPiece; 2],
) -> Result<Option<SegmentPiece>, TessellationError> {
    let [first, second] = pieces.map(|piece| bow(solid, samplings, piece));

    let (piece, bow) = if second? > first? {
        (pieces[1], second?)
    } else {
        (pieces[0], first?)
    };
    Ok((bow > LINEAR_RESOLUTION).then_some(piece))
}

fn bow(
    solid: &Solid,
    samplings: &[EdgeSampling],
    piece: SegmentPiece,
) -> Result<f64, TessellationError> {
    let edge = solid
        .edge(piece.edge)
        .ok_or(TessellationError::MissingEntity)?;
    let sampling = samplings
        .get(piece.edge.index())
        .ok_or(TessellationError::MissingEntity)?;
    let before = piece.after.wrapping_sub(1);

    let (Some(low), Some(high), Some(from), Some(to)) = (
        sampling.parameters.get(before),
        sampling.parameters.get(piece.after),
        sampling.points.get(before),
        sampling.points.get(piece.after),
    ) else {
        return Err(TessellationError::MissingEntity);
    };

    let middle = edge.curve().point(0.5 * (low + high));
    Ok(middle.distance(from.midpoint(*to)))
}

fn boundary_segments(
    solid: &Solid,
    face: &Face,
    samplings: &[EdgeSampling],
) -> Result<Vec<BoundarySegment>, TessellationError> {
    let mut segments = Vec::new();

    for loop_id in face.loops() {
        segments.extend(loop_segments(solid, face.surface(), *loop_id, samplings)?);
    }
    Ok(segments)
}

fn loop_segments(
    solid: &Solid,
    surface: &Surface,
    loop_id: LoopId,
    samplings: &[EdgeSampling],
) -> Result<Vec<BoundarySegment>, TessellationError> {
    let face_loop = solid
        .face_loop(loop_id)
        .ok_or(TessellationError::MissingEntity)?;
    let mut segments = Vec::new();

    for coedge_id in face_loop.coedges() {
        interrupt::check()?;

        let coedge = solid
            .coedge(*coedge_id)
            .ok_or(TessellationError::MissingEntity)?;
        let sampling = samplings
            .get(coedge.edge().index())
            .ok_or(TessellationError::MissingEntity)?;
        let pcurve = coedge.pcurve();

        let (first, last) = if coedge.sense().is_same() {
            (pcurve.start(), pcurve.end())
        } else {
            (pcurve.end(), pcurve.start())
        };
        let count = sampling.parameters.len();

        let uvs: Vec<Point2> = sampling
            .parameters
            .iter()
            .zip(&sampling.points)
            .enumerate()
            .map(|(index, (parameter, point))| match index {
                0 => first,
                _ if index + 1 == count => last,
                _ => surface.project(*point, Some(pcurve.uv_at(*parameter))),
            })
            .collect();

        let mut pieces: Vec<BoundarySegment> = uvs
            .windows(2)
            .zip(sampling.points.windows(2))
            .enumerate()
            .filter_map(|(index, (uv, point))| match (uv, point) {
                ([start, end], [from, to]) => Some(BoundarySegment {
                    piece: SegmentPiece {
                        edge: coedge.edge(),
                        after: index + 1,
                    },
                    ends: [*start, *end],
                    length: from.distance(*to),
                }),
                _ => None,
            })
            .collect();

        if !coedge.sense().is_same() {
            pieces.reverse();

            for segment in &mut pieces {
                segment.ends.reverse();
            }
        }

        segments.extend(pieces);
    }
    Ok(segments)
}

pub(crate) fn inverted_segments(
    solid: &Solid,
    face_id: FaceId,
    samplings: &[EdgeSampling],
) -> Result<BTreeSet<SegmentPiece>, TessellationError> {
    let face = solid
        .face(face_id)
        .ok_or(TessellationError::MissingEntity)?;
    let mut parted = BTreeSet::new();

    for loop_id in face.loops() {
        let segments = loop_segments(solid, face.surface(), *loop_id, samplings)?;
        let sampled: Vec<Point2> = segments.iter().map(|segment| segment.ends[0]).collect();

        if !winds_against(signed_area(&sampled), pcurve_area(solid, *loop_id)?) {
            continue;
        }

        let bows = segments
            .iter()
            .map(|segment| Ok((segment.piece, bow(solid, samplings, segment.piece)?)))
            .collect::<Result<Vec<_>, TessellationError>>()?;
        let most = bows.iter().map(|(_, bow)| *bow).fold(0.0, larger);

        parted.extend(
            bows.into_iter()
                .filter(|(_, bow)| *bow > LINEAR_RESOLUTION && *bow >= INVERTED_BOW_SHARE * most)
                .map(|(piece, _)| piece),
        );
    }
    Ok(parted)
}

pub(crate) fn inverted_loop(
    solid: &Solid,
    face: &Face,
    loops: &[Vec<BoundaryPoint>],
) -> Result<bool, TessellationError> {
    for (loop_id, points) in face.loops().iter().zip(loops) {
        let sampled: Vec<Point2> = points.iter().map(|point| point.uv).collect();

        if winds_against(signed_area(&sampled), pcurve_area(solid, *loop_id)?) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn winds_against(sampled: f64, exact: f64) -> bool {
    sampled * exact < 0.0
}

fn pcurve_area(solid: &Solid, loop_id: LoopId) -> Result<f64, TessellationError> {
    let face_loop = solid
        .face_loop(loop_id)
        .ok_or(TessellationError::MissingEntity)?;
    let mut polygon = Vec::new();

    for coedge_id in face_loop.coedges() {
        let coedge = solid
            .coedge(*coedge_id)
            .ok_or(TessellationError::MissingEntity)?;

        polygon.extend(coedge.pcurve().samples().iter().map(|sample| sample.uv));
    }
    Ok(signed_area(&polygon))
}

struct EndPath {
    points: Vec<Point2>,
    lengths: Vec<f64>,
}

fn end_path(
    solid: &Solid,
    surface: &Surface,
    samplings: &[EdgeSampling],
    end: &EndSegment,
) -> Result<EndPath, TessellationError> {
    let coedge = solid
        .coedge(end.coedge)
        .ok_or(TessellationError::MissingEntity)?;
    let sampling = samplings
        .get(end.edge.index())
        .ok_or(TessellationError::MissingEntity)?;
    let count = sampling.parameters.len();
    let reach = count.min(CUSP_SEGMENTS + 1);

    let indices: Vec<usize> = match end.end {
        EdgeEnd::Start => (0..reach).collect(),
        EdgeEnd::End => (0..reach).map(|step| count - 1 - step).collect(),
    };
    let pcurve = coedge.pcurve();
    let mut points = Vec::with_capacity(indices.len());
    let mut lengths = Vec::with_capacity(indices.len());
    let mut previous = None;

    for (step, index) in indices.into_iter().enumerate() {
        let (Some(parameter), Some(point)) =
            (sampling.parameters.get(index), sampling.points.get(index))
        else {
            return Err(TessellationError::MissingEntity);
        };

        points.push(if step == 0 {
            end.at.uv
        } else {
            surface.project(*point, Some(pcurve.uv_at(*parameter)))
        });

        if let Some(before) = previous {
            lengths.push(point.distance(before));
        }

        previous = Some(*point);
    }
    Ok(EndPath { points, lengths })
}

fn crossings(
    solid: &Solid,
    surface: &Surface,
    samplings: &[EdgeSampling],
    [first, second]: [&EndSegment; 2],
) -> Result<BTreeSet<EndPiece>, TessellationError> {
    let one = end_path(solid, surface, samplings, first)?;
    let mut other = end_path(solid, surface, samplings, second)?;

    if let Some(tip) = other.points.first_mut() {
        *tip = first.at.uv;
    }

    let mut longer = BTreeSet::new();

    for (index, (a, b)) in one.points.iter().zip(one.points.iter().skip(1)).enumerate() {
        for (other_index, (c, d)) in other
            .points
            .iter()
            .zip(other.points.iter().skip(1))
            .enumerate()
        {
            if !segments_cross([*a, *b], [*c, *d]) {
                continue;
            }

            let length = one.lengths.get(index).copied().unwrap_or(0.0);
            let other_length = other.lengths.get(other_index).copied().unwrap_or(0.0);

            longer.insert(if other_length > length {
                second.piece(other_index)
            } else {
                first.piece(index)
            });
        }
    }
    Ok(longer)
}

fn segments_cross([a, b]: [Point2; 2], [c, d]: [Point2; 2]) -> bool {
    let side = |from: Point2, to: Point2, point: Point2| (to - from).perp_dot(point - from);
    side(a, b, c) * side(a, b, d) < 0.0 && side(c, d, a) * side(c, d, b) < 0.0
}

fn share_revisited_vertices(surface: &Surface, joint_reach: f64, loops: &mut [Vec<BoundaryPoint>]) {
    let mut seen: BTreeMap<u32, Vec<Point2>> = BTreeMap::new();

    for point in loops.iter_mut().flatten() {
        let earlier = seen.entry(point.position).or_default();
        let same = earlier.iter().copied().find(|uv| {
            let first = BoundaryPoint {
                uv: *uv,
                position: point.position,
            };
            coincide(&first, point) || joined(surface, &first, point, joint_reach)
        });
        match same {
            Some(uv) => point.uv = uv,
            None => earlier.push(point.uv),
        }
    }
}

fn coincide(a: &BoundaryPoint, b: &BoundaryPoint) -> bool {
    a.position == b.position
        && (a.uv - b.uv).abs().max_element() <= UV_MERGE * (1.0 + a.uv.abs().max_element())
}

fn joined(surface: &Surface, a: &BoundaryPoint, b: &BoundaryPoint, reach: f64) -> bool {
    if a.position != b.position {
        return false;
    }

    let gap = b.uv - a.uv;
    let scale = 1.0 + a.uv.abs().max_element();
    let parameter_gap = gap.abs().max_element();
    let off_poles = || surface.pole_at(a.uv).is_none() && surface.pole_at(b.uv).is_none();

    let close_in_parameters = parameter_gap <= JOINT_PARAMETER_GAP * scale
        || (parameter_gap <= OFF_POLE_JOINT_PARAMETER_GAP * scale && off_poles());

    if !close_in_parameters {
        return false;
    }

    let derivatives = surface.evaluate(a.uv.x, a.uv.y);
    gap.x.abs() * derivatives.du.length() + gap.y.abs() * derivatives.dv.length()
        <= reach.max(LINEAR_RESOLUTION)
}

fn push_distinct(
    surface: &Surface,
    joint_reach: f64,
    points: &mut Vec<BoundaryPoint>,
    point: BoundaryPoint,
) {
    if points
        .last()
        .is_none_or(|last| !coincide(last, &point) && !joined(surface, last, &point, joint_reach))
    {
        points.push(point);
    }
}

fn close_gaps(points: Vec<BoundaryPoint>, density: &Density) -> Vec<BoundaryPoint> {
    let count = points.len();
    let mut closed = Vec::with_capacity(count);

    for (index, point) in points.iter().enumerate() {
        closed.push(*point);

        let Some(next) = points.get((index + 1) % count.max(1)) else {
            continue;
        };

        if next.position != point.position || coincide(point, next) {
            continue;
        }

        let (from, to) = (density.index(point.uv), density.index(next.uv));

        let pieces = [to.x - from.x, to.y - from.y]
            .into_iter()
            .filter(|cells| cells.is_finite())
            .map(|cells| cells.abs().ceil())
            .fold(1.0, larger)
            .min(MAX_GAP_PIECES) as usize;

        for piece in 1..pieces {
            closed.push(BoundaryPoint {
                uv: density.at(from.lerp(to, piece as f64 / pieces as f64)),
                position: point.position,
            });
        }
    }
    closed
}

fn clamp_cell(value: f64, cells: usize) -> usize {
    let index = value.floor();
    if index.is_finite() && index > 0.0 {
        (index as usize).min(cells.saturating_sub(1))
    } else {
        0
    }
}

fn crossed_buckets(start: Point2, end: Point2, columns: usize, rows: usize) -> Vec<usize> {
    let (low, high) = (start.min(end), start.max(end));

    let (first_row, last_row) = (clamp_cell(low.y, rows), clamp_cell(high.y, rows));
    let rise = end.y - start.y;
    let slope = (end.x - start.x) / rise;
    let rasterised = [start.x, start.y, end.x, end.y, slope]
        .iter()
        .all(|value| value.is_finite());
    let x_at = |y: f64| start.x + (y - start.y) * slope;
    let mut buckets = Vec::new();

    for row in first_row..=last_row {
        let (from, to) = if rasterised {
            let band_low = if row == first_row {
                low.y
            } else {
                (row as f64 - GRID_BAND_MARGIN).max(low.y)
            };
            let band_high = if row == last_row {
                high.y
            } else {
                (row as f64 + 1.0 + GRID_BAND_MARGIN).min(high.y)
            };

            let (a, b) = (x_at(band_low), x_at(band_high));

            (a.min(b) - GRID_BAND_MARGIN, a.max(b) + GRID_BAND_MARGIN)
        } else {
            (low.x, high.x)
        };

        for column in clamp_cell(from, columns)..=clamp_cell(to, columns) {
            buckets.push(row * columns + column);
        }
    }
    buckets
}

fn grid_points(
    loops: &[Vec<BoundaryPoint>],
    scaled: &Scaled,
) -> Result<Vec<(Point2, [f64; 2])>, Interrupted> {
    let Scaled::Cells(density) = scaled else {
        return Ok(Vec::new());
    };
    let (columns, rows) = (density.u.segments(), density.v.segments());
    let segments: Vec<(Point2, Point2)> = loops
        .iter()
        .flat_map(|points| {
            let count = points.len();
            points.iter().enumerate().filter_map(move |(index, point)| {
                let next = points.get((index + 1) % count)?;
                Some((scaled.map(point.uv), scaled.map(next.uv)))
            })
        })
        .collect();

    let mut buckets: Vec<Vec<usize>> = vec![Vec::new(); columns * rows];

    for (index, (start, end)) in segments.iter().enumerate() {
        for bucket in crossed_buckets(*start, *end, columns, rows) {
            if let Some(bucket) = buckets.get_mut(bucket) {
                bucket.push(index);
            }
        }
    }

    let clear = |at: Point2, reach: f64| {
        let clearance = GRID_CLEARANCE * reach;
        let (first_column, last_column) = (
            clamp_cell(at.x - clearance, columns),
            clamp_cell(at.x + clearance, columns),
        );
        let (first_row, last_row) = (
            clamp_cell(at.y - clearance, rows),
            clamp_cell(at.y + clearance, rows),
        );
        !(first_column..=last_column)
            .flat_map(|column| (first_row..=last_row).map(move |row| row * columns + column))
            .filter_map(|bucket| buckets.get(bucket))
            .flatten()
            .filter_map(|segment| segments.get(*segment))
            .any(|(start, end)| distance_to_segment(at, *start, *end) < clearance)
    };
    let refined = density.refined();
    let reach_at = |column: usize, row: usize| {
        let (Ok(x), Ok(y)) = (
            u32::try_from(column).map(|column| column.saturating_mul(FINE)),
            u32::try_from(row).map(|row| row.saturating_mul(FINE)),
        ) else {
            return 1.0;
        };
        refined
            .binary_search_by(|point| (point.y, point.x).cmp(&(y, x)))
            .ok()
            .and_then(|index| refined.get(index))
            .map_or(1.0, RefinedPoint::reach)
    };
    let mut points = Vec::new();

    for row in 1..rows {
        interrupt::check()?;

        let Some(v) = density.v.line(row) else {
            continue;
        };

        for column in 1..columns {
            let local = Point2::new(column as f64, row as f64);

            if clear(local, reach_at(column, row))
                && let Some(u) = density.u.line(column)
            {
                let [x, y] = scatter(((row as u64) << 32) | column as u64);

                points.push((Point2::new(u, v), [x * GRID_NUDGE, y * GRID_NUDGE]));
            }
        }
    }

    let (width, height) = (columns as f64, rows as f64);

    for (step, point) in refined.iter().enumerate() {
        if step.is_multiple_of(POLL_EVERY) {
            interrupt::check()?;
        }

        let at = point.cell();
        let inside = at.x > 0.0 && at.y > 0.0 && at.x < width && at.y < height;

        if inside && !point.on_coarse_node() && clear(at, point.reach()) {
            let [x, y] = scatter(point.key());
            let nudge = GRID_NUDGE * point.reach();

            points.push((density.at(at), [x * nudge, y * nudge]));
        }
    }
    Ok(points)
}

struct FacePoints<'a> {
    face: FaceId,
    scaled: Scaled<'a>,
    points: Vec<LocalPoint>,
    mapped: Vec<PlanePoint<f64>>,
    by_place: BTreeMap<[u64; 2], usize>,
    loops: Vec<Vec<usize>>,
}

impl<'a> FacePoints<'a> {
    fn new(face: FaceId, scaled: Scaled<'a>) -> Self {
        Self {
            face,
            scaled,
            points: Vec::new(),
            mapped: Vec::new(),
            by_place: BTreeMap::new(),
            loops: Vec::new(),
        }
    }

    fn insert(&mut self, point: LocalPoint, nudge: [f64; 2]) -> Result<usize, TessellationError> {
        let mapped = self.scaled.map(point.uv);
        let place = [mapped.x.to_bits(), mapped.y.to_bits()];

        if let Some(&index) = self.by_place.get(&place) {
            let existing = self
                .points
                .get(index)
                .ok_or(TessellationError::Triangulation(self.face))?;

            if existing.position != point.position {
                return Err(TessellationError::DuplicateBoundaryPoint(self.face));
            }

            return Ok(index);
        }

        let index = self.points.len();

        self.by_place.insert(place, index);
        self.points.push(point);
        self.mapped
            .push(PlanePoint::new(mapped.x + nudge[0], mapped.y + nudge[1]));
        Ok(index)
    }

    fn add_loop(&mut self, points: &[BoundaryPoint]) -> Result<(), TessellationError> {
        let mut indices = Vec::with_capacity(points.len());

        for (index, point) in points.iter().enumerate() {
            if index.is_multiple_of(POLL_EVERY) {
                interrupt::check()?;
            }

            let local = LocalPoint {
                uv: point.uv,
                position: Some(point.position),
            };
            let inserted = match self.insert(local, [0.0, 0.0]) {
                Err(TessellationError::DuplicateBoundaryPoint(_)) => {
                    let toward = self.away_from_collision(points, index, local.uv);
                    self.insert_beside(local, toward)?
                }

                inserted => inserted?,
            };

            indices.push(inserted);
        }

        self.loops.push(indices);
        Ok(())
    }

    fn away_from_collision(
        &self,
        points: &[BoundaryPoint],
        index: usize,
        uv: Point2,
    ) -> Option<Point2> {
        let mapped = self.scaled.map(uv);
        let collided = self
            .by_place
            .get(&[mapped.x.to_bits(), mapped.y.to_bits()])
            .and_then(|existing| self.points.get(*existing))
            .and_then(|existing| existing.position);
        let count = points.len();
        let next = points.get((index + 1) % count.max(1))?;

        let backwards = Some(next.position) == collided;
        let steps = (1..count).map(|step| {
            if backwards {
                (index + count - step) % count
            } else {
                (index + step) % count
            }
        });
        steps
            .filter_map(|at| points.get(at))
            .map(|point| point.uv)
            .find(|other| *other != uv)
    }

    fn insert_beside(
        &mut self,
        point: LocalPoint,
        toward: Option<Point2>,
    ) -> Result<usize, TessellationError> {
        let duplicate = TessellationError::DuplicateBoundaryPoint(self.face);
        let toward = toward.ok_or(duplicate)?;
        let (at, to) = (self.scaled.map(point.uv), self.scaled.map(toward));

        let beside = at + (to - at) * BESIDE_SHARE;
        let place = [beside.x.to_bits(), beside.y.to_bits()];

        if beside == at || self.by_place.contains_key(&place) {
            return Err(duplicate);
        }

        let index = self.points.len();

        self.by_place.insert(place, index);
        self.points.push(point);
        self.mapped.push(PlanePoint::new(beside.x, beside.y));
        Ok(index)
    }

    fn add_interior(&mut self, uv: Point2, nudge: [f64; 2]) -> Result<(), TessellationError> {
        self.insert(LocalPoint { uv, position: None }, nudge)
            .map(|_| ())
    }

    fn triangulate(
        self,
        shape: PatchShape,
        threads: usize,
    ) -> Result<FaceTriangulation, TessellationError> {
        let outline = constrained::outline(&self.mapped, &self.loops);
        let pieced = if shape.in_pieces {
            pieces::triangles(self.face, &self.mapped, &outline, threads)?
        } else {
            None
        };

        let triangles = match pieced {
            Some(triangles) => triangles,
            None => constrained::whole(self.face, &self.mapped, &outline)?,
        };
        Ok(FaceTriangulation {
            face: self.face,
            points: self.points,
            triangles,
        })
    }
}

struct FaceTriangulation {
    face: FaceId,
    points: Vec<LocalPoint>,
    triangles: Vec<[usize; 3]>,
}

impl FaceTriangulation {
    fn emit(
        self,
        surface: &Surface,
        sense: Sense,
        shape: PatchShape,
    ) -> Result<FacePatch, TessellationError> {
        let mut corners: Vec<Option<u32>> = vec![None; self.points.len()];
        let mut patch = FacePatch {
            shape,
            ..FacePatch::default()
        };

        for (step, [a, b, c]) in self.triangles.iter().copied().enumerate() {
            if step.is_multiple_of(POLL_EVERY) {
                interrupt::check()?;
            }

            let triangle = match sense {
                Sense::Same => [a, b, c],
                Sense::Reversed => [a, c, b],
            };

            if self.collapses(&triangle) {
                continue;
            }

            let mut indices = [0u32; 3];

            for (slot, index) in indices.iter_mut().zip(triangle) {
                *slot = self.corner(index, &triangle, &mut corners, surface, sense, &mut patch)?;
            }

            patch.triangles.push(indices);
        }
        Ok(patch)
    }

    fn collapses(&self, triangle: &[usize; 3]) -> bool {
        let [a, b, c] =
            triangle.map(|index| self.points.get(index).and_then(|point| point.position));
        let shared = |first: Option<u32>, second: Option<u32>| first.is_some() && first == second;
        shared(a, b) || shared(b, c) || shared(a, c)
    }

    fn corner(
        &self,
        index: usize,
        triangle: &[usize; 3],
        corners: &mut [Option<u32>],
        surface: &Surface,
        sense: Sense,
        patch: &mut FacePatch,
    ) -> Result<u32, TessellationError> {
        if let Some(corner) = corners.get(index).copied().flatten() {
            return Ok(corner);
        }

        let point = self
            .points
            .get(index)
            .ok_or(TessellationError::Triangulation(self.face))?;
        let position = match point.position {
            Some(position) => PatchPosition::Boundary(position),
            None => patch.push_interior(surface.point_at(point.uv))?,
        };

        let corner = patch.push_vertex(PatchVertex {
            position,
            normal: MeshNormal::new(vertex_normal(
                surface,
                point.uv,
                sense,
                &self.points,
                triangle,
            )),
        })?;
        let shared_normal = surface.normal(point.uv.x, point.uv.y).is_some();

        if shared_normal && let Some(entry) = corners.get_mut(index) {
            *entry = Some(corner);
        }
        Ok(corner)
    }
}

fn vertex_normal(
    surface: &Surface,
    uv: Point2,
    sense: Sense,
    points: &[LocalPoint],
    triangle: &[usize; 3],
) -> Vector3 {
    let flip = sense.sign();

    if let Some(normal) = surface.normal(uv.x, uv.y) {
        return normal * flip;
    }

    let centroid = triangle
        .iter()
        .filter_map(|index| points.get(*index))
        .fold(Point2::ZERO, |sum, point| sum + point.uv)
        / 3.0;
    let nudged = uv.lerp(centroid, NORMAL_NUDGE);
    surface
        .normal(nudged.x, nudged.y)
        .map_or(Vector3::ZERO, |normal| normal * flip)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    fn crossed(start: (f64, f64), end: (f64, f64), columns: usize, rows: usize) -> BTreeSet<usize> {
        crossed_buckets(
            Point2::new(start.0, start.1),
            Point2::new(end.0, end.1),
            columns,
            rows,
        )
        .into_iter()
        .collect()
    }

    #[test]
    fn long_diagonal_fills_cells_it_crosses_not_its_box() {
        let size = 1024;
        let buckets = crossed((0.5, 0.5), (1023.5, 1023.5), size, size);

        assert!(buckets.len() <= 3 * size, "{}", buckets.len());

        for cell in 0..size {
            assert!(buckets.contains(&(cell * size + cell)));
        }
    }

    #[test]
    fn shallow_slope_holds_every_cell_sampled_along_it() {
        let (columns, rows) = (64, 64);
        let (start, end) = ((0.2, 3.7), (63.9, 40.3));

        let buckets = crossed(start, end, columns, rows);

        for step in 0..=20_000 {
            let t = f64::from(step) / 20_000.0;
            let x = start.0 + (end.0 - start.0) * t;
            let y = start.1 + (end.1 - start.1) * t;

            assert!(buckets.contains(&(y.floor() as usize * columns + x.floor() as usize)));
        }
    }

    #[test]
    fn passing_through_a_cell_corner_holds_every_touching_cell() {
        let buckets = crossed((1.0, 1.0), (4.0, 4.0), 6, 6);

        for corner in 1..=4_usize {
            assert!(buckets.contains(&(corner * 6 + corner)));
        }

        for corner in 2..=4_usize {
            assert!(buckets.contains(&((corner - 1) * 6 + corner - 1)));
        }
    }

    #[test]
    fn segments_along_grid_lines_stay_in_their_cells() {
        let along_row = crossed((0.5, 3.0), (5.5, 3.0), 8, 8);
        let along_column = crossed((3.0, 0.5), (3.0, 5.5), 8, 8);

        for column in 0..=5 {
            assert!(along_row.contains(&(3 * 8 + column)));
        }

        for row in 0..=5 {
            assert!(along_column.contains(&(row * 8 + 3)));
        }
    }

    #[test]
    fn segments_outside_the_grid_clamp_to_its_cells() {
        let buckets = crossed((-3.0, 2.5), (20.0, 2.5), 8, 8);

        assert_eq!(buckets, (0..8).map(|column| 2 * 8 + column).collect());
    }
}
