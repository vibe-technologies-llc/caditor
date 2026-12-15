mod bridge;

use std::collections::{BTreeMap, BTreeSet};

use caditor_geometry::{Point3, Vector3};

use super::{
    OFFSET_TOLERANCE, Offsets,
    collapse::{Collapses, coedge_faces},
};
use crate::{
    build::plan::{Plan, PlanCoedge, PlanFace},
    curve::Curve,
    naming::EdgeName,
    sense::Sense,
    surface::Surface,
    tolerance::LINEAR_RESOLUTION,
    topology::{EdgeId, FaceId, LoopId, Pcurve, Solid, VertexId},
};

pub(super) trait OffsetCorners {
    fn corner(&self, vertex: VertexId) -> Option<Point3>;
    fn end(&self, vertex: VertexId, edge: EdgeId) -> Option<Point3>;
    fn vanishes(&self, edge: EdgeId) -> bool;
}

pub(super) struct Pinch {
    edge: EdgeId,
    tips: BTreeSet<(FaceId, VertexId)>,
}

fn holed(solid: &Solid, face: FaceId) -> bool {
    solid
        .face(face)
        .is_some_and(|face| !face.inner_loops().is_empty())
}

impl Pinch {
    pub(super) fn faces(&self, solid: &Solid) -> Vec<FaceId> {
        if self.tips.iter().all(|(face, _)| holed(solid, *face)) {
            let holes: BTreeSet<FaceId> = self.tips.iter().map(|(face, _)| *face).collect();

            return holes.into_iter().collect();
        }

        let mut faces = coedge_faces(solid, self.edge);

        if let Some((_, tip)) = self.tips.first() {
            for (edge, definition) in solid.edges() {
                if [definition.start(), definition.end()].contains(tip) {
                    faces.extend(coedge_faces(solid, edge));
                }
            }
        }

        let mut named = Vec::with_capacity(faces.len());

        for face in faces {
            if !named.contains(&face) {
                named.push(face);
            }
        }
        named
    }

    pub(super) fn through(&self, solid: &Solid) -> Option<FaceId> {
        let (tip_face, _) = self.tips.first()?;

        if holed(solid, *tip_face) || self.tips.iter().any(|(face, _)| face != tip_face) {
            return None;
        }
        coedge_faces(solid, self.edge)
            .into_iter()
            .find(|face| face != tip_face)
    }
}

pub(super) struct Seamed {
    pub solid: Solid,
    pub source: BTreeMap<FaceId, FaceId>,
    pub seams: BTreeSet<EdgeId>,
    pub bridged: Vec<[FaceId; 2]>,
}

impl Seamed {
    pub(super) fn dropped(&self, pieces: &BTreeSet<FaceId>) -> BTreeSet<FaceId> {
        let mut kept = BTreeSet::new();
        let mut gone = BTreeSet::new();

        for (piece, original) in &self.source {
            if pieces.contains(piece) {
                gone.insert(*original);
            } else {
                kept.insert(*original);
            }
        }
        gone.difference(&kept).copied().collect()
    }
}

struct Segment {
    from: Point3,
    along: Vector3,
}

impl Segment {
    fn between(from: Point3, to: Point3) -> Self {
        Self {
            from,
            along: to - from,
        }
    }

    fn side(&self, normal: Vector3, point: Point3) -> f64 {
        normal.dot(self.along.cross(point - self.from)) / self.along.length()
    }

    fn foot(&self, point: Point3) -> f64 {
        (point - self.from).dot(self.along) / self.along.length_squared()
    }

    fn spans(&self, point: Point3) -> bool {
        let foot = self.foot(point);
        foot > 0.0 && foot < 1.0
    }
}

fn crosses(normal: Vector3, [original, offset]: [&Segment; 2], [tip, moved]: [Point3; 2]) -> bool {
    let (before, after) = (original.side(normal, tip), offset.side(normal, moved));
    original.along.dot(offset.along) > 0.0
        && before * after < 0.0
        && before.abs() > OFFSET_TOLERANCE
        && after.abs() > OFFSET_TOLERANCE
        && original.spans(tip)
        && offset.spans(moved)
}

fn loop_corners(solid: &Solid, face_loop: LoopId) -> Option<Vec<(VertexId, [EdgeId; 2])>> {
    let coedges = solid.face_loop(face_loop)?.coedges();
    let mut corners = Vec::with_capacity(coedges.len());

    for (index, coedge) in coedges.iter().enumerate() {
        let next = coedges.get((index + 1) % coedges.len())?;
        let (_, end) = solid.coedge_vertices(*coedge)?;

        corners.push((
            end,
            [solid.coedge(*coedge)?.edge(), solid.coedge(*next)?.edge()],
        ));
    }
    Some(corners)
}

fn tips_across(
    offsets: &Offsets<'_>,
    collapses: &Collapses,
    placed: &impl OffsetCorners,
    face: FaceId,
) -> Option<Vec<(EdgeId, VertexId)>> {
    let solid = offsets.solid;
    let definition = solid.face(face)?;
    let Surface::Plane(plane) = definition.surface() else {
        return None;
    };
    let normal = plane.frame().normal();

    let outline = loop_corners(solid, definition.outer_loop()?)?;
    let corners = match definition.inner_loops() {
        [] => outline.clone(),
        holes => holes
            .iter()
            .map(|hole| loop_corners(solid, *hole))
            .collect::<Option<Vec<_>>>()?
            .concat(),
    };
    let mut tips = Vec::new();

    for (_, [edge, _]) in &outline {
        let definition = solid.edge(*edge)?;
        let beyond = coedge_faces(solid, *edge)
            .into_iter()
            .find(|other| *other != face);

        if placed.vanishes(*edge)
            || !matches!(definition.curve(), Curve::Line(_))
            || beyond.is_none_or(|beyond| collapses.contains(beyond))
        {
            continue;
        }

        let (start, end) = (definition.start(), definition.end());
        let point = |vertex: VertexId| Some(solid.vertex(vertex)?.point());

        let original = Segment::between(point(start)?, point(end)?);
        let offset = Segment::between(placed.end(start, *edge)?, placed.end(end, *edge)?);

        for (tip, edges) in &corners {
            if [start, end].contains(tip) || edges.iter().any(|edge| placed.vanishes(*edge)) {
                continue;
            }

            let Some(moved) = placed.corner(*tip) else {
                continue;
            };

            if crosses(normal, [&original, &offset], [point(*tip)?, moved]) {
                tips.push((*edge, *tip));
            }
        }
    }
    Some(tips)
}

fn gathered(
    offsets: &Offsets<'_>,
    collapses: &Collapses,
    placed: &impl OffsetCorners,
    holed_only: bool,
) -> Vec<Pinch> {
    let mut tips: BTreeMap<EdgeId, BTreeSet<(FaceId, VertexId)>> = BTreeMap::new();

    for (face, definition) in offsets.solid.faces() {
        if collapses.contains(face) || (holed_only && definition.inner_loops().is_empty()) {
            continue;
        }

        for (edge, tip) in tips_across(offsets, collapses, placed, face).unwrap_or_default() {
            tips.entry(edge).or_default().insert((face, tip));
        }
    }
    tips.into_iter()
        .map(|(edge, tips)| Pinch { edge, tips })
        .collect()
}

pub(super) fn pinches(
    offsets: &Offsets<'_>,
    collapses: &Collapses,
    placed: &impl OffsetCorners,
) -> Vec<Pinch> {
    gathered(offsets, collapses, placed, false)
}

pub(super) fn pinched_holes(
    offsets: &Offsets<'_>,
    collapses: &Collapses,
    placed: &impl OffsetCorners,
) -> Vec<Pinch> {
    gathered(offsets, collapses, placed, true)
}

#[derive(Clone)]
struct Walked {
    edge: usize,
    sense: Sense,
    to: usize,
    pcurve: Option<Pcurve>,
}

impl Walked {
    fn seam(edge: usize, sense: Sense, to: usize) -> Self {
        Self {
            edge,
            sense,
            to,
            pcurve: None,
        }
    }
}

fn cut_point(solid: &Solid, pinch: &Pinch) -> Option<Point3> {
    let edge = solid.edge(pinch.edge)?;
    let point = |vertex: VertexId| Some(solid.vertex(vertex)?.point());

    let segment = Segment::between(point(edge.start())?, point(edge.end())?);
    let mut feet = Vec::with_capacity(pinch.tips.len());

    for (_, tip) in &pinch.tips {
        feet.push(segment.foot(point(*tip)?));
    }

    let foot = feet.iter().sum::<f64>() / feet.len().max(1) as f64;
    (foot > 0.0 && foot < 1.0).then(|| segment.from + segment.along * foot)
}

fn following(chain: &[Walked], after: usize, until: usize) -> Vec<Walked> {
    let count = chain.len();
    let steps = (until + count - after) % count;
    (1..=steps)
        .filter_map(|step| chain.get((after + step) % count).cloned())
        .collect()
}

fn ending(chain: &[Walked], vertex: usize) -> Option<usize> {
    chain.iter().position(|walked| walked.to == vertex)
}

fn cut_along(loops: &mut Vec<Vec<Walked>>, seam: usize, [tip, at]: [usize; 2]) -> Option<()> {
    let index = loops
        .iter()
        .position(|chain| ending(chain, tip).is_some() && ending(chain, at).is_some())?;
    let chain = loops.swap_remove(index);

    let (into_tip, into_at) = (ending(&chain, tip)?, ending(&chain, at)?);

    let mut towards_at = following(&chain, into_tip, into_at);
    let mut towards_tip = following(&chain, into_at, into_tip);

    towards_at.push(Walked::seam(seam, Sense::Reversed, tip));
    towards_tip.push(Walked::seam(seam, Sense::Same, at));
    loops.push(towards_at);
    loops.push(towards_tip);
    Some(())
}

fn rotated(chain: &[Walked], last: usize) -> Vec<Walked> {
    chain
        .iter()
        .skip(last + 1)
        .chain(chain.iter().take(last + 1))
        .cloned()
        .collect()
}

fn joined(loops: &mut Vec<Vec<Walked>>, seam: usize, [tip, at]: [usize; 2]) -> Option<()> {
    let hole = loops
        .iter()
        .position(|chain| ending(chain, tip).is_some())?;
    let outer = loops.iter().position(|chain| ending(chain, at).is_some())?;

    if hole == outer {
        return None;
    }

    let (around, within) = (loops.get(outer)?, loops.get(hole)?);
    let mut chain = rotated(around, ending(around, at)?);

    chain.push(Walked::seam(seam, Sense::Reversed, tip));
    chain.extend(rotated(within, ending(within, tip)?));
    chain.push(Walked::seam(seam, Sense::Same, at));
    loops.swap_remove(hole.max(outer));
    loops.swap_remove(hole.min(outer));
    loops.insert(0, chain);
    Some(())
}

fn bridged(
    plan: &mut Plan,
    surface: &Surface,
    loops: &mut Vec<Vec<Walked>>,
    cut: &mut Vec<[usize; 2]>,
    name: EdgeName,
) -> Option<[Point3; 2]> {
    let across = bridge::bridge(plan, surface, loops, cut)?;
    let first = cut.iter().position(|[tip, _]| {
        loops
            .get(1)
            .is_some_and(|hole| ending(hole, *tip).is_some())
    })?;
    let [tip, at] = cut.remove(first);

    let seam = plan.line(tip, at, name).ok()?;

    joined(loops, seam, [tip, at])?;

    let [from, to] = across;

    let kept = plan.line(from, to, name).ok()?;

    cut_along(loops, kept, across)?;
    Some([plan.point(from)?, plan.point(to)?])
}

fn planned(chain: &[Walked]) -> Vec<PlanCoedge> {
    let carried = chain.iter().all(|walked| walked.pcurve.is_some());
    chain
        .iter()
        .map(|walked| match (&walked.pcurve, carried) {
            (Some(pcurve), true) => PlanCoedge::settled(walked.edge, walked.sense, pcurve.clone()),
            _ => PlanCoedge::new(walked.edge, walked.sense),
        })
        .collect()
}

pub(super) fn seamed(solid: &Solid, pinches: &[Pinch]) -> Option<Seamed> {
    let mut plan = Plan::default();
    let mut vertices = BTreeMap::new();

    for (id, vertex) in solid.vertices() {
        vertices.insert(id, plan.vertex(vertex.point()));
    }

    let mut cuts: BTreeMap<EdgeId, usize> = BTreeMap::new();
    let mut seams: BTreeMap<FaceId, Vec<[usize; 2]>> = BTreeMap::new();

    for pinch in pinches {
        let at = plan.vertex(cut_point(solid, pinch)?);

        cuts.insert(pinch.edge, at);

        for (face, tip) in &pinch.tips {
            seams
                .entry(*face)
                .or_default()
                .push([*vertices.get(tip)?, at]);
        }
    }

    let mut pieces: BTreeMap<EdgeId, Vec<(usize, usize)>> = BTreeMap::new();

    for (id, edge) in solid.edges() {
        let (start, end) = (*vertices.get(&edge.start())?, *vertices.get(&edge.end())?);

        let made = match cuts.get(&id) {
            Some(at) => vec![
                (plan.line(start, *at, edge.name()).ok()?, *at),
                (plan.line(*at, end, edge.name()).ok()?, end),
            ],
            None => vec![(
                plan.edge(
                    edge.curve().clone(),
                    edge.interval(),
                    (start, end),
                    edge.name(),
                ),
                end,
            )],
        };

        pieces.insert(id, made);
    }

    let mut origins = Vec::new();
    let mut bridges: Vec<[Point3; 2]> = Vec::new();

    for (id, face) in solid.faces() {
        let mut loops: Vec<Vec<Walked>> = Vec::with_capacity(face.loops().len());

        for face_loop in face.loops().iter().filter_map(|id| solid.face_loop(*id)) {
            let cut = face_loop.coedges().iter().any(|coedge| {
                solid
                    .coedge(*coedge)
                    .is_some_and(|coedge| cuts.contains_key(&coedge.edge()))
            });
            let mut chain = Vec::new();

            for coedge_id in face_loop.coedges() {
                let coedge = solid.coedge(*coedge_id)?;
                let made = pieces.get(&coedge.edge())?;
                let (_, end) = solid.coedge_vertices(*coedge_id)?;
                let pcurve = (!cut).then(|| coedge.pcurve().clone());

                if coedge.sense().is_same() {
                    chain.extend(made.iter().map(|(edge, to)| Walked {
                        edge: *edge,
                        sense: Sense::Same,
                        to: *to,
                        pcurve: pcurve.clone(),
                    }));
                } else {
                    let mut ends: Vec<usize> =
                        made.iter().rev().skip(1).map(|(_, to)| *to).collect();

                    ends.push(*vertices.get(&end)?);
                    chain.extend(made.iter().rev().zip(ends).map(|((edge, _), to)| Walked {
                        edge: *edge,
                        sense: Sense::Reversed,
                        to,
                        pcurve: pcurve.clone(),
                    }));
                }
            }

            loops.push(chain);
        }

        let faces = match seams.get(&id) {
            Some(cut) => {
                if !matches!(face.surface(), Surface::Plane(_)) {
                    return None;
                }

                let name = EdgeName::seam(face.name());
                let mut cut = cut.clone();

                match loops.len() {
                    1 => {}
                    2 => bridges.push(bridged(
                        &mut plan,
                        face.surface(),
                        &mut loops,
                        &mut cut,
                        name,
                    )?),
                    _ => return None,
                }

                for [tip, at] in cut {
                    let seam = plan.line(tip, at, name).ok()?;

                    cut_along(&mut loops, seam, [tip, at])?;
                }
                loops.into_iter().map(|chain| vec![chain]).collect()
            }

            None => vec![loops],
        };

        for face_loops in faces {
            origins.push(id);
            plan.face(PlanFace {
                surface: face.surface().clone(),
                sense: face.sense(),
                name: face.name(),
                origin: face.origin(),
                loops: face_loops.iter().map(|chain| planned(chain)).collect(),
            });
        }
    }

    let (built, placed) = plan.build_placed().ok()?;
    let source: BTreeMap<FaceId, FaceId> = placed
        .into_iter()
        .filter_map(|(piece, index)| Some((piece, *origins.get(index)?)))
        .collect();

    let mut seams = BTreeSet::new();
    let mut bridged = Vec::new();

    for (edge, definition) in built.edges() {
        let [first, second] = coedge_faces(&built, edge)[..] else {
            continue;
        };

        if first == second || source.get(&first) != source.get(&second) {
            continue;
        }

        let ends = [definition.start(), definition.end()]
            .map(|vertex| built.vertex(vertex).map(|vertex| vertex.point()));
        let bridging = bridges.iter().any(|bridge| match ends {
            [Some(start), Some(end)] => {
                let near = |a: Point3, b: Point3| a.distance(b) <= LINEAR_RESOLUTION;
                let [from, to] = *bridge;
                (near(start, from) && near(end, to)) || (near(start, to) && near(end, from))
            }

            _ => false,
        });

        if bridging {
            bridged.push([first, second]);
        } else {
            seams.insert(edge);
        }
    }
    Some(Seamed {
        solid: built,
        source,
        seams,
        bridged,
    })
}
