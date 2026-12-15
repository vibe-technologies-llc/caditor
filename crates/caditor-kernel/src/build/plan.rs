use std::collections::{BTreeMap, BTreeSet};

use caditor_geometry::{Aabb, Point2, Point3, Vector3};
use thiserror::Error;

use crate::{
    build::SweepError,
    curve::{Curve, Line},
    error::GeometryError,
    interrupt,
    interval::Interval,
    naming::{EdgeName, FaceName, FaceOrigin, VertexName, occurrence_order},
    sense::Sense,
    surface::Surface,
    tolerance::{LINEAR_RESOLUTION, PCURVE_TOLERANCE},
    topology::{
        BuildError, EdgeId, FaceId, Pcurve, PcurveError, PcurveSample, Solid, SolidBuilder,
        fit_pcurve,
    },
};

type VertexCell = (i64, i64, i64);
type Users = Vec<Vec<(usize, Sense)>>;

fn vertex_cell(point: Point3) -> VertexCell {
    let index = |value: f64| (value / LINEAR_RESOLUTION).floor() as i64;
    (index(point.x), index(point.y), index(point.z))
}

fn neighbour_columns((x, y, z): VertexCell) -> impl Iterator<Item = (VertexCell, VertexCell)> {
    let steps = [-1_i64, 0, 1];
    steps.into_iter().flat_map(move |dx| {
        steps.into_iter().map(move |dy| {
            let (column_x, column_y) = (x.saturating_add(dx), y.saturating_add(dy));
            (
                (column_x, column_y, z.saturating_sub(1)),
                (column_x, column_y, z.saturating_add(1)),
            )
        })
    })
}

struct CellIndex {
    sorted: Vec<(VertexCell, usize, Point3)>,
}

impl CellIndex {
    fn new(vertices: impl IntoIterator<Item = (usize, Point3)>) -> Self {
        let mut sorted: Vec<(VertexCell, usize, Point3)> = vertices
            .into_iter()
            .map(|(vertex, point)| (vertex_cell(point), vertex, point))
            .collect();

        sorted.sort_unstable_by_key(|(cell, vertex, _)| (*cell, *vertex));
        Self { sorted }
    }

    fn nearby(&self, point: Point3) -> impl Iterator<Item = (usize, Point3)> + '_ {
        neighbour_columns(vertex_cell(point)).flat_map(move |(low, high)| {
            let from = self.sorted.partition_point(|(cell, _, _)| *cell < low);
            let to = self.sorted.partition_point(|(cell, _, _)| *cell <= high);
            self.sorted
                .get(from..to.max(from))
                .unwrap_or_default()
                .iter()
                .map(|(_, vertex, point)| (*vertex, *point))
        })
    }
}

fn root_of(parents: &mut [usize], mut item: usize) -> usize {
    while let Some(parent) = parents.get(item).copied() {
        if parent == item {
            break;
        }

        let grandparent = parents.get(parent).copied().unwrap_or(parent);

        if let Some(slot) = parents.get_mut(item) {
            *slot = grandparent;
        }

        item = grandparent;
    }
    item
}

fn join_under_lowest(parents: &mut [usize], a: usize, b: usize) {
    let (a, b) = (root_of(parents, a), root_of(parents, b));

    let (low, high) = (a.min(b), a.max(b));

    if let Some(slot) = parents.get_mut(high) {
        *slot = low;
    }
}

#[derive(Clone, Debug, PartialEq, Error)]
pub(crate) enum PlanError {
    #[error("the planned solid refers to a vertex, edge or face it does not contain")]
    Unassembled,
    #[error(transparent)]
    Build(#[from] BuildError),
    #[error("{error}")]
    Labelled { error: BuildError, labels: Vec<u64> },
}

#[derive(Debug)]
struct Culprit {
    error: PlanError,
    faces: Vec<usize>,
}

impl Culprit {
    fn at(error: impl Into<PlanError>, faces: Vec<usize>) -> Self {
        Self {
            error: error.into(),
            faces,
        }
    }
}

impl From<PlanError> for Culprit {
    fn from(error: PlanError) -> Self {
        Self::at(error, Vec::new())
    }
}

impl From<BuildError> for Culprit {
    fn from(error: BuildError) -> Self {
        Self::at(error, Vec::new())
    }
}

impl From<GeometryError> for Culprit {
    fn from(error: GeometryError) -> Self {
        Self::at(error, Vec::new())
    }
}

impl From<GeometryError> for PlanError {
    fn from(error: GeometryError) -> Self {
        Self::Build(BuildError::Geometry(error))
    }
}

impl From<PlanError> for SweepError {
    fn from(error: PlanError) -> Self {
        match error {
            PlanError::Unassembled => Self::Unassembled,
            PlanError::Build(error) => error.into(),
            PlanError::Labelled { error, labels } => match error.interrupted() {
                Some(interrupted) => Self::Cancelled(interrupted),
                None => Self::Invalid {
                    error,
                    entities: labels,
                },
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PlanEdge {
    pub curve: Curve,
    pub interval: Interval,
    pub start: usize,
    pub end: usize,
    pub name: EdgeName,
    pub bounds: Option<Aabb>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PlanPcurve {
    Fitted,
    Straight(Point2, Point2),
    Given(Pcurve),
    Settled(Pcurve),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PlanCoedge {
    pub edge: usize,
    pub sense: Sense,
    pub pcurve: PlanPcurve,
}

impl PlanCoedge {
    pub fn new(edge: usize, sense: Sense) -> Self {
        Self {
            edge,
            sense,
            pcurve: PlanPcurve::Fitted,
        }
    }

    pub fn mapped(edge: usize, sense: Sense, at_start: Point2, at_end: Point2) -> Self {
        Self {
            edge,
            sense,
            pcurve: PlanPcurve::Straight(at_start, at_end),
        }
    }

    pub fn given(edge: usize, sense: Sense, pcurve: Pcurve) -> Self {
        Self {
            edge,
            sense,
            pcurve: PlanPcurve::Given(pcurve),
        }
    }

    pub fn settled(edge: usize, sense: Sense, pcurve: Pcurve) -> Self {
        Self {
            edge,
            sense,
            pcurve: PlanPcurve::Settled(pcurve),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PlanFace {
    pub surface: Surface,
    pub sense: Sense,
    pub name: FaceName,
    pub origin: Option<FaceOrigin>,
    pub loops: Vec<Vec<PlanCoedge>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Plan {
    vertices: Vec<Point3>,
    edges: Vec<PlanEdge>,
    faces: Vec<PlanFace>,
    labels: Vec<(usize, Vec<u64>)>,
    provenance: BTreeMap<usize, Provenance>,
    retired: BTreeSet<usize>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Provenance {
    pub keeps_side: bool,
    pub carried_loops: BTreeSet<usize>,
}

impl Plan {
    pub fn label(&mut self, labels: Vec<u64>) {
        self.labels.push((self.faces.len(), labels));
    }

    pub fn vertex(&mut self, point: Point3) -> usize {
        self.vertices.push(point);
        self.vertices.len() - 1
    }

    pub fn point(&self, vertex: usize) -> Option<Point3> {
        self.vertices.get(vertex).copied()
    }

    pub fn planned_edge(&self, edge: usize) -> Option<&PlanEdge> {
        self.edges.get(edge)
    }

    pub fn retire(&mut self, edge: usize) {
        self.retired.insert(edge);
    }

    fn kept_edges(&self) -> impl Iterator<Item = (usize, &PlanEdge)> {
        self.edges
            .iter()
            .enumerate()
            .filter(|(index, _)| !self.retired.contains(index))
    }

    pub fn edge(
        &mut self,
        curve: Curve,
        interval: Interval,
        (start, end): (usize, usize),
        name: EdgeName,
    ) -> usize {
        self.edges.push(PlanEdge {
            curve,
            interval,
            start,
            end,
            name,
            bounds: None,
        });
        self.edges.len() - 1
    }

    pub fn bounded_edge(
        &mut self,
        curve: Curve,
        interval: Interval,
        ends: (usize, usize),
        name: EdgeName,
        bounds: Option<Aabb>,
    ) -> usize {
        let edge = self.edge(curve, interval, ends, name);

        if let Some(planned) = self.edges.get_mut(edge) {
            planned.bounds = bounds;
        }
        edge
    }

    pub fn line(&mut self, start: usize, end: usize, name: EdgeName) -> Result<usize, SweepError> {
        let (Some(from), Some(to)) = (self.point(start), self.point(end)) else {
            return Err(SweepError::Unassembled);
        };

        let line = Line::through(from, to)?;
        let interval = Interval::new(0.0, from.distance(to)).ok_or(SweepError::Unassembled)?;
        Ok(self.edge(line.into(), interval, (start, end), name))
    }

    pub fn face(&mut self, face: PlanFace) {
        self.faces.push(face);
    }

    pub fn face_from(&mut self, face: PlanFace, provenance: Provenance) {
        self.provenance.insert(self.faces.len(), provenance);
        self.faces.push(face);
    }

    pub fn edge_names(&self) -> impl Iterator<Item = EdgeName> + '_ {
        self.edges.iter().map(|edge| edge.name)
    }

    fn users(&self) -> Users {
        let mut users = vec![Vec::new(); self.edges.len()];

        for (index, face) in self.faces.iter().enumerate() {
            for coedge in face.loops.iter().flatten() {
                if let Some(list) = users.get_mut(coedge.edge) {
                    list.push((index, coedge.sense));
                }
            }
        }
        users
    }

    fn disambiguate(&mut self, users: &Users) {
        let mut groups: BTreeMap<EdgeName, Vec<usize>> = BTreeMap::new();

        for (index, edge) in self.edges.iter().enumerate() {
            groups.entry(edge.name).or_default().push(index);
        }

        groups.retain(|_, members| members.len() > 1);

        if groups.is_empty() {
            return;
        }

        let mut named = vec![false; self.vertices.len()];

        for edge in groups
            .values()
            .flatten()
            .filter_map(|index| self.edges.get(*index))
        {
            for vertex in [edge.start, edge.end] {
                if let Some(slot) = named.get_mut(vertex) {
                    *slot = true;
                }
            }
        }

        let mut around: Vec<BTreeSet<FaceName>> = vec![BTreeSet::new(); self.vertices.len()];

        for (edge, list) in self.edges.iter().zip(users) {
            for (face, _) in list {
                let Some(face) = self.faces.get(*face) else {
                    continue;
                };

                for vertex in [edge.start, edge.end] {
                    if named.get(vertex).copied().unwrap_or(false)
                        && let Some(set) = around.get_mut(vertex)
                    {
                        set.insert(face.name);
                    }
                }
            }
        }

        let vertex_names: Vec<VertexName> = around.into_iter().map(VertexName::of_faces).collect();

        let face_name = |face: Option<&(usize, Sense)>| {
            face.and_then(|(face, _)| self.faces.get(*face))
                .map_or(FaceName::NONE, |face| face.name)
        };
        let mut renamed: Vec<(usize, EdgeName)> = Vec::new();

        for members in groups.values() {
            let mut named: Vec<(usize, EdgeName)> = members
                .iter()
                .filter_map(|index| {
                    let edge = self.edges.get(*index)?;
                    let list = users.get(*index)?;
                    let left = face_name(list.iter().find(|(_, sense)| sense.is_same()));
                    let right = face_name(list.iter().find(|(_, sense)| !sense.is_same()));
                    let from = vertex_names.get(edge.start).copied().unwrap_or_default();
                    let to = vertex_names.get(edge.end).copied().unwrap_or_default();
                    Some((*index, EdgeName::between_at(left, right, from, to)))
                })
                .collect();
            let mut counts: BTreeMap<EdgeName, usize> = BTreeMap::new();

            for (_, name) in &named {
                *counts.entry(*name).or_default() += 1;
            }

            let midpoint = |index: usize| {
                self.edges.get(index).map_or(Vector3::ZERO, |edge| {
                    edge.curve.point(edge.interval.middle())
                })
            };

            named.sort_by_key(|(index, _)| occurrence_order(midpoint(*index)));

            let mut occurrences: BTreeMap<EdgeName, u32> = BTreeMap::new();

            for (index, name) in named {
                if counts.get(&name).copied().unwrap_or(0) > 1 {
                    let occurrence = occurrences.entry(name).or_insert(0);

                    renamed.push((index, EdgeName::occurrence(name, *occurrence)));
                    *occurrence += 1;
                } else {
                    renamed.push((index, name));
                }
            }
        }

        for (index, name) in renamed {
            if let Some(edge) = self.edges.get_mut(index) {
                edge.name = name;
            }
        }
    }

    fn shells(&self, users: &Users) -> Vec<Vec<usize>> {
        let mut root: Vec<usize> = (0..self.faces.len()).collect();

        for list in users {
            let mut faces = list.iter().map(|(face, _)| *face);

            let Some(first) = faces.next() else {
                continue;
            };

            for other in faces {
                join_under_lowest(&mut root, first, other);
            }
        }

        let mut shells: BTreeMap<usize, Vec<usize>> = BTreeMap::new();

        for face in 0..self.faces.len() {
            shells
                .entry(root_of(&mut root, face))
                .or_default()
                .push(face);
        }
        shells.into_values().collect()
    }

    #[cfg(test)]
    pub(super) fn merge_coincident_vertices(&mut self) {
        let users = self.users();
        let shells = self.shells(&users);

        self.merge_vertices_within_shells(&users, &shells);
    }

    fn merge_vertices_within_shells(&mut self, users: &Users, shells: &[Vec<usize>]) {
        let mut shell_of_face = vec![usize::MAX; self.faces.len()];

        for (shell, faces) in shells.iter().enumerate() {
            for face in faces {
                if let Some(slot) = shell_of_face.get_mut(*face) {
                    *slot = shell;
                }
            }
        }

        let mut members: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); shells.len()];

        for (edge, list) in self.edges.iter().zip(users) {
            for (face, _) in list {
                if let Some(set) = shell_of_face
                    .get(*face)
                    .and_then(|shell| members.get_mut(*shell))
                {
                    set.extend([edge.start, edge.end]);
                }
            }
        }

        let mut representative: Vec<usize> = (0..self.vertices.len()).collect();

        for members in members {
            let placed: Vec<(usize, Point3)> = members
                .iter()
                .filter_map(|vertex| Some((*vertex, self.point(*vertex)?)))
                .collect();
            let cells = CellIndex::new(placed.iter().copied());

            for (vertex, point) in placed {
                let earlier = cells
                    .nearby(point)
                    .filter(|(other, at)| {
                        *other < vertex && at.distance(point) <= LINEAR_RESOLUTION
                    })
                    .map(|(other, _)| other)
                    .min();

                if let Some(earlier) = earlier {
                    join_under_lowest(&mut representative, vertex, earlier);
                }
            }
        }

        for edge in &mut self.edges {
            edge.start = root_of(&mut representative, edge.start);
            edge.end = root_of(&mut representative, edge.end);
        }
    }

    #[cfg(test)]
    pub(super) fn edge_ends(&self) -> Vec<(usize, usize)> {
        self.edges
            .iter()
            .map(|edge| (edge.start, edge.end))
            .collect()
    }

    fn labels_of(&self, faces: &[usize]) -> Vec<u64> {
        let mut labels = BTreeSet::new();

        for face in faces {
            let reached = self.labels.partition_point(|(first, _)| first <= face);

            if let Some((_, own)) = reached.checked_sub(1).and_then(|at| self.labels.get(at)) {
                labels.extend(own.iter().copied());
            }
        }
        labels.into_iter().collect()
    }

    fn blame(&self, culprit: Culprit) -> PlanError {
        let labels = self.labels_of(&culprit.faces);
        match culprit.error {
            PlanError::Build(error) if !labels.is_empty() => PlanError::Labelled { error, labels },
            other => other,
        }
    }

    pub fn build(self) -> Result<Solid, PlanError> {
        self.build_placed().map(|(solid, _)| solid)
    }

    pub fn build_placed(mut self) -> Result<(Solid, BTreeMap<FaceId, usize>), PlanError> {
        let users = self.users();
        let shells = self.shells(&users);

        self.merge_vertices_within_shells(&users, &shells);
        self.disambiguate(&users);
        self.assemble(&users, shells)
            .map_err(|culprit| self.blame(culprit))
    }

    fn assemble(
        &self,
        users: &Users,
        shells: Vec<Vec<usize>>,
    ) -> Result<(Solid, BTreeMap<FaceId, usize>), Culprit> {
        let mut builder = SolidBuilder::new();
        let used: BTreeSet<usize> = self
            .kept_edges()
            .flat_map(|(_, edge)| [edge.start, edge.end])
            .collect();
        let mut vertices = BTreeMap::new();

        for index in used {
            let point = self
                .vertices
                .get(index)
                .copied()
                .ok_or(PlanError::Unassembled)?;

            vertices.insert(index, builder.vertex(point)?);
        }

        let vertex = |index: usize| vertices.get(&index).copied().ok_or(PlanError::Unassembled);
        let mut edges: BTreeMap<usize, EdgeId> = BTreeMap::new();

        for (index, edge) in self.kept_edges() {
            let users_of_edge = || {
                users
                    .get(index)
                    .into_iter()
                    .flatten()
                    .map(|(face, _)| *face)
                    .collect::<Vec<_>>()
            };
            let id = builder
                .bounded_edge(
                    edge.curve.clone(),
                    edge.interval,
                    (vertex(edge.start)?, vertex(edge.end)?),
                    edge.bounds,
                )
                .map_err(|error| Culprit::at(error, users_of_edge()))?;

            builder
                .set_edge_name(id, edge.name)
                .map_err(|error| Culprit::at(error, users_of_edge()))?;
            edges.insert(index, id);
        }

        let mut placed: BTreeMap<FaceId, usize> = BTreeMap::new();

        for shell_faces in shells {
            let shell = builder.shell()?;

            for index in shell_faces {
                interrupt::check().map_err(BuildError::from)?;

                let Some(face) = self.faces.get(index) else {
                    continue;
                };
                let blame = |error: BuildError| Culprit::at(error, vec![index]);

                let id = builder
                    .face(shell, face.surface.clone(), face.sense)
                    .map_err(blame)?;

                let provenance = self.provenance.get(&index);

                placed.insert(id, index);

                if provenance.is_some_and(|provenance| provenance.keeps_side) {
                    builder.keeps_side(id);
                }

                builder.set_face_name(id, face.name).map_err(blame)?;

                if let Some(origin) = face.origin {
                    builder.set_face_origin(id, origin).map_err(blame)?;
                }

                for (position, coedges) in face.loops.iter().enumerate() {
                    let carried = provenance
                        .is_some_and(|provenance| provenance.carried_loops.contains(&position));

                    self.add_loop(&mut builder, id, face, coedges, &edges, carried)
                        .map_err(|error| Culprit::at(error, vec![index]))?;
                }
            }
        }
        match builder.build_blamed() {
            Ok(solid) => Ok((solid, placed)),

            Err(blamed) => {
                let faces = blamed
                    .faces
                    .iter()
                    .filter_map(|face| placed.get(face).copied())
                    .collect();
                Err(Culprit::at(blamed.error, faces))
            }
        }
    }

    fn add_loop(
        &self,
        builder: &mut SolidBuilder,
        face_id: FaceId,
        face: &PlanFace,
        coedges: &[PlanCoedge],
        edges: &BTreeMap<usize, EdgeId>,
        carried: bool,
    ) -> Result<(), PlanError> {
        let resolved = coedges
            .iter()
            .map(|coedge| {
                edges
                    .get(&coedge.edge)
                    .copied()
                    .map(|id| (id, coedge))
                    .ok_or(PlanError::Unassembled)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let given = resolved.iter().any(|(_, coedge)| {
            matches!(coedge.pcurve, PlanPcurve::Given(_) | PlanPcurve::Settled(_))
        });
        let straight = resolved
            .iter()
            .all(|(_, coedge)| matches!(coedge.pcurve, PlanPcurve::Straight(..)));

        if !given && !straight {
            let plain: Vec<(EdgeId, Sense)> = resolved
                .iter()
                .map(|(id, coedge)| (*id, coedge.sense))
                .collect();

            builder.add_loop(face_id, &plain)?;
            return Ok(());
        }

        let mut with_pcurves: Vec<(EdgeId, Sense, Pcurve)> = Vec::with_capacity(resolved.len());

        for (id, coedge) in resolved {
            let edge = self.edges.get(coedge.edge).ok_or(PlanError::Unassembled)?;
            let hint = with_pcurves.last().map(|(_, _, pcurve)| pcurve.end());

            let pcurve = match &coedge.pcurve {
                PlanPcurve::Given(pcurve) | PlanPcurve::Settled(pcurve) => Ok(pcurve.clone()),

                PlanPcurve::Straight(at_start, at_end) => {
                    straight_pcurve(edge.interval, coedge.sense, *at_start, *at_end)
                }

                PlanPcurve::Fitted => fit_pcurve(
                    &face.surface,
                    &edge.curve,
                    edge.interval,
                    coedge.sense,
                    hint,
                ),
            }
            .map_err(|error| BuildError::pcurve(id, error))?;

            with_pcurves.push((id, coedge.sense, pcurve));
        }

        let settled: Vec<bool> = coedges
            .iter()
            .map(|coedge| matches!(coedge.pcurve, PlanPcurve::Settled(_)))
            .collect();
        let face_loop = builder.add_loop_with_pcurves(face_id, with_pcurves)?;

        if carried && settled.iter().all(|settled| *settled) {
            builder.vouch_loop(face_loop);
        }

        builder.settle(face_loop, &settled);
        Ok(())
    }
}

pub(crate) fn outward_sense(
    surface: &Surface,
    point: Point3,
    outward: Vector3,
    near: Option<Point2>,
) -> Sense {
    let uv = surface.project(point, near);
    let normal = surface.normal(uv.x, uv.y).unwrap_or(Vector3::ZERO);
    Sense::from_sign(normal.dot(outward))
}

fn straight_pcurve(
    interval: Interval,
    sense: Sense,
    at_start: Point2,
    at_end: Point2,
) -> Result<Pcurve, PcurveError> {
    let first = PcurveSample {
        parameter: interval.start(),
        uv: at_start,
    };
    let last = PcurveSample {
        parameter: interval.end(),
        uv: at_end,
    };

    let samples = if sense.is_same() {
        vec![first, last]
    } else {
        vec![last, first]
    };
    Pcurve::new(samples, PCURVE_TOLERANCE)
}
