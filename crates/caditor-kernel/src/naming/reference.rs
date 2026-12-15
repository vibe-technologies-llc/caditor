use std::collections::{BTreeMap, BTreeSet};

use thiserror::Error;

use super::{
    EdgeName, FaceName, FaceOrigin, VertexName,
    rank::{Group, ranks},
};
use crate::topology::{EdgeId, FaceId, Solid, VertexId};

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum ReferenceError<Id> {
    #[error("the referenced topology no longer exists")]
    Missing,
    #[error("the reference matches several candidates equally well")]
    Ambiguous(Vec<Id>),
}

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub struct FaceReference {
    name: FaceName,
    origin: Option<FaceOrigin>,
    neighbours: BTreeSet<FaceName>,
}

impl FaceReference {
    pub fn heap_size(&self) -> usize {
        self.neighbours.len() * size_of::<FaceName>()
    }

    pub fn new(
        name: FaceName,
        origin: Option<FaceOrigin>,
        neighbours: impl IntoIterator<Item = FaceName>,
    ) -> Self {
        Self {
            name,
            origin,
            neighbours: neighbours.into_iter().collect(),
        }
    }

    pub fn capture(solid: &Solid, face: FaceId) -> Option<Self> {
        let definition = solid.face(face)?;
        Some(Self {
            name: definition.name(),
            origin: definition.origin(),
            neighbours: neighbour_names(solid, face),
        })
    }

    pub fn name(&self) -> FaceName {
        self.name
    }

    pub fn origin(&self) -> Option<FaceOrigin> {
        self.origin
    }

    pub fn neighbours(&self) -> &BTreeSet<FaceName> {
        &self.neighbours
    }

    pub fn resolve(&self, solid: &Solid) -> Result<FaceId, ReferenceError<FaceId>> {
        let named: Vec<FaceId> = solid
            .faces()
            .filter(|(_, face)| face.name() == self.name)
            .map(|(id, _)| id)
            .collect();

        if let [only] = named.as_slice() {
            let found = neighbour_names(solid, *only);

            if self.neighbours.is_empty() || !self.neighbours.is_disjoint(&found) {
                return Ok(*only);
            }
        } else if !named.is_empty() {
            return self.best_by_neighbours(solid, &named, 0);
        }

        let Some(origin) = self.origin else {
            return Err(ReferenceError::Missing);
        };
        let same_origin: Vec<FaceId> = solid
            .faces()
            .filter(|(_, face)| face.origin() == Some(origin))
            .map(|(id, _)| id)
            .collect();
        self.best_by_neighbours(solid, &same_origin, 1)
    }

    pub fn resolve_named(
        &self,
        solid: &Solid,
        named: &[FaceId],
    ) -> Result<FaceId, ReferenceError<FaceId>> {
        match named {
            [] => Err(ReferenceError::Missing),

            [only] => {
                let found = neighbour_names(solid, *only);
                if self.neighbours.is_empty() || !self.neighbours.is_disjoint(&found) {
                    Ok(*only)
                } else {
                    Err(ReferenceError::Missing)
                }
            }

            many => self.best_by_neighbours(solid, many, 0),
        }
    }

    fn best_by_neighbours(
        &self,
        solid: &Solid,
        candidates: &[FaceId],
        least_shared: usize,
    ) -> Result<FaceId, ReferenceError<FaceId>> {
        let scored: Vec<(FaceId, Match)> = candidates
            .iter()
            .map(|face| {
                let found = neighbour_names(solid, *face);
                (*face, Match::between(&self.neighbours, &found))
            })
            .filter(|(_, score)| score.shared >= least_shared)
            .collect();
        let Some(best) = scored.iter().map(|(_, score)| *score).max() else {
            return Err(ReferenceError::Missing);
        };
        match scored
            .iter()
            .filter(|(_, score)| *score == best)
            .map(|(face, _)| *face)
            .collect::<Vec<FaceId>>()
            .as_slice()
        {
            [only] => Ok(*only),
            tied => Err(ReferenceError::Ambiguous(tied.to_vec())),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Match {
    shared: usize,
    fewer_differences: std::cmp::Reverse<usize>,
}

impl Match {
    fn between(expected: &BTreeSet<FaceName>, found: &BTreeSet<FaceName>) -> Self {
        let shared = expected.intersection(found).count();
        Self {
            shared,
            fewer_differences: std::cmp::Reverse(expected.len() + found.len() - 2 * shared),
        }
    }
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub struct EdgeReference {
    name: EdgeName,
    faces: [FaceName; 2],
    origins: [Option<FaceOrigin>; 2],
    ends: [VertexName; 2],
    rank: Option<u32>,
}

impl EdgeReference {
    pub fn new(name: EdgeName, faces: [FaceName; 2], ends: [VertexName; 2]) -> Self {
        Self {
            name,
            faces: sorted(faces),
            origins: [None, None],
            ends: sorted(ends),
            rank: None,
        }
    }

    pub fn with_origins(self, origins: [Option<FaceOrigin>; 2]) -> Self {
        Self { origins, ..self }
    }

    pub fn with_rank(self, rank: Option<u32>) -> Self {
        Self { rank, ..self }
    }

    pub fn capture(solid: &Solid, edge: EdgeId) -> Option<Self> {
        Self::capture_in(&EdgeNaming::new(solid), edge)
    }

    pub fn capture_with_vertices(
        solid: &Solid,
        edge: EdgeId,
        vertex_name: impl Fn(VertexId) -> VertexName,
    ) -> Option<Self> {
        let definition = solid.edge(edge)?;
        let sides = edge_sides(solid, edge)?;
        let ends = [
            vertex_name(definition.start()),
            vertex_name(definition.end()),
        ];
        let faces = sides.map(|side| side.name);
        let between: Vec<EdgeId> = solid
            .edges()
            .filter(|(id, _)| {
                edge_sides(solid, *id).is_some_and(|other| other.map(|side| side.name) == faces)
            })
            .map(|(id, _)| id)
            .collect();

        let members: Vec<EdgeId> = between
            .iter()
            .copied()
            .filter(|id| {
                solid.edge(*id).is_some_and(|other| {
                    sorted([vertex_name(other.start()), vertex_name(other.end())]) == sorted(ends)
                })
            })
            .collect();
        let rank = rank_of(solid, &members, &between, faces, &vertex_name, edge);

        Some(
            Self::new(definition.name(), faces, ends)
                .with_origins(sides.map(|side| side.origin))
                .with_rank(rank),
        )
    }

    pub fn capture_in(naming: &EdgeNaming, edge: EdgeId) -> Option<Self> {
        let entry = naming.edges.get(&edge)?;
        let sides = entry.sides?;
        Some(
            Self::new(entry.name, sides.map(|side| side.name), entry.ends)
                .with_origins(sides.map(|side| side.origin))
                .with_rank(entry.rank),
        )
    }

    pub fn name(&self) -> EdgeName {
        self.name
    }

    pub fn rank(&self) -> Option<u32> {
        self.rank
    }

    pub fn faces(&self) -> [FaceName; 2] {
        self.faces
    }

    pub fn origins(&self) -> [Option<FaceOrigin>; 2] {
        self.origins
    }

    pub fn ends(&self) -> [VertexName; 2] {
        self.ends
    }

    pub fn resolve(&self, solid: &Solid) -> Result<EdgeId, ReferenceError<EdgeId>> {
        self.resolve_in(&EdgeNaming::new(solid))
    }

    pub fn resolve_in(&self, naming: &EdgeNaming) -> Result<EdgeId, ReferenceError<EdgeId>> {
        self.resolve_with(naming, Fallback::Origins)
    }

    pub fn resolve_by_names_in(
        &self,
        naming: &EdgeNaming,
    ) -> Result<EdgeId, ReferenceError<EdgeId>> {
        self.resolve_with(naming, Fallback::None)
    }

    pub fn resolve_named(
        &self,
        solid: &Solid,
        named: &[EdgeId],
        vertex_name: impl Fn(VertexId) -> VertexName,
    ) -> Result<EdgeId, ReferenceError<EdgeId>> {
        match named {
            [] => Err(ReferenceError::Missing),
            [only] => Ok(*only),

            many => {
                let scored: Vec<(EdgeId, usize)> = many
                    .iter()
                    .filter_map(|id| {
                        let edge = solid.edge(*id)?;
                        let ends = [vertex_name(edge.start()), vertex_name(edge.end())];
                        let matching = ends.iter().filter(|end| self.ends.contains(end)).count();
                        (matching > 0).then_some((*id, matching))
                    })
                    .collect();
                best_of(scored)
            }
        }
    }

    fn resolve_with(
        &self,
        naming: &EdgeNaming,
        fallback: Fallback,
    ) -> Result<EdgeId, ReferenceError<EdgeId>> {
        if let Some(ranked) = self.resolve_by_rank(naming) {
            return Ok(ranked);
        }

        let named = naming.named(self.name);

        if let [only] = named {
            return Ok(*only);
        }

        let candidates = if named.is_empty() {
            naming.between(self.faces)
        } else {
            named
        };

        if let [only] = candidates {
            return Ok(*only);
        }

        if candidates.is_empty() {
            return match fallback {
                Fallback::Origins => self.resolve_by_origins(naming),
                Fallback::None => Err(ReferenceError::Missing),
            };
        }

        let scored: Vec<(EdgeId, usize)> = candidates
            .iter()
            .filter_map(|id| Some((*id, self.matching_ends(naming.edges.get(id)?))))
            .filter(|(_, matching)| *matching > 0)
            .collect();
        best_of(scored)
    }

    fn resolve_by_rank(&self, naming: &EdgeNaming) -> Option<EdgeId> {
        let rank = self.rank?;
        let group: Vec<(EdgeId, Option<u32>)> = naming
            .between(self.faces)
            .iter()
            .filter_map(|id| Some((*id, naming.edges.get(id)?)))
            .filter(|(_, edge)| sorted(edge.ends) == self.ends)
            .map(|(id, edge)| (id, edge.rank))
            .collect();

        if group.len() < 2 {
            return None;
        }
        match group
            .iter()
            .filter(|(_, found)| *found == Some(rank))
            .collect::<Vec<_>>()
            .as_slice()
        {
            [(only, _)] => Some(*only),
            _ => None,
        }
    }

    fn resolve_by_origins(&self, naming: &EdgeNaming) -> Result<EdgeId, ReferenceError<EdgeId>> {
        let scored: Vec<(EdgeId, (usize, usize))> = naming
            .edges
            .iter()
            .filter_map(|(id, edge)| {
                let kept = self.kept_sides(edge.sides?)?;
                Some((*id, (kept, self.matching_ends(edge))))
            })
            .collect();
        best_of(scored)
    }

    fn kept_sides(&self, sides: [NamedSide; 2]) -> Option<usize> {
        let [first, second] = sides;
        let [expected_first, expected_second] = self.expected_sides();

        let paired = |a: &ExpectedSide, b: &ExpectedSide| Some(a.kept(&first)? + b.kept(&second)?);
        paired(&expected_first, &expected_second)
            .into_iter()
            .chain(paired(&expected_second, &expected_first))
            .max()
    }

    fn expected_sides(&self) -> [ExpectedSide; 2] {
        let [first_name, second_name] = self.faces;
        let [first_origin, second_origin] = self.origins;
        [
            ExpectedSide {
                name: first_name,
                origin: first_origin,
            },
            ExpectedSide {
                name: second_name,
                origin: second_origin,
            },
        ]
    }

    fn matching_ends(&self, edge: &NamedEdge) -> usize {
        edge.ends
            .iter()
            .filter(|end| self.ends.contains(end))
            .count()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fallback {
    Origins,
    None,
}

struct ExpectedSide {
    name: FaceName,
    origin: Option<FaceOrigin>,
}

impl ExpectedSide {
    fn kept(&self, side: &NamedSide) -> Option<usize> {
        if side.name == self.name {
            Some(1)
        } else if self.origin.is_some() && side.origin == self.origin {
            Some(0)
        } else {
            None
        }
    }
}

fn best_of<Score: Ord + Copy>(
    scored: Vec<(EdgeId, Score)>,
) -> Result<EdgeId, ReferenceError<EdgeId>> {
    let Some(best) = scored.iter().map(|(_, score)| *score).max() else {
        return Err(ReferenceError::Missing);
    };
    match scored
        .iter()
        .filter(|(_, score)| *score == best)
        .map(|(id, _)| *id)
        .collect::<Vec<EdgeId>>()
        .as_slice()
    {
        [only] => Ok(*only),
        tied => Err(ReferenceError::Ambiguous(tied.to_vec())),
    }
}

#[derive(Clone, Copy, Debug)]
struct NamedEdge {
    name: EdgeName,
    sides: Option<[NamedSide; 2]>,
    ends: [VertexName; 2],
    rank: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct NamedSide {
    name: FaceName,
    origin: Option<FaceOrigin>,
}

#[derive(Clone, Debug, Default)]
pub struct EdgeNaming {
    edges: BTreeMap<EdgeId, NamedEdge>,
    by_name: BTreeMap<EdgeName, Vec<EdgeId>>,
    by_faces: BTreeMap<[FaceName; 2], Vec<EdgeId>>,
}

impl EdgeNaming {
    pub fn new(solid: &Solid) -> Self {
        let vertex_names = vertex_names(solid);
        let vertex_name = |vertex: VertexId| {
            vertex_names
                .get(&vertex)
                .copied()
                .unwrap_or_else(|| VertexName::of_faces([]))
        };
        let mut naming = Self::default();

        for (id, edge) in solid.edges() {
            let sides = edge_sides(solid, id);

            naming.edges.insert(
                id,
                NamedEdge {
                    name: edge.name(),
                    sides,
                    ends: [vertex_name(edge.start()), vertex_name(edge.end())],
                    rank: None,
                },
            );
            naming.by_name.entry(edge.name()).or_default().push(id);

            if let Some(sides) = sides {
                naming
                    .by_faces
                    .entry(sides.map(|side| side.name))
                    .or_default()
                    .push(id);
            }
        }

        naming.rank_alike(solid, &vertex_name);
        naming
    }

    fn rank_alike(&mut self, solid: &Solid, vertex_name: &dyn Fn(VertexId) -> VertexName) {
        let mut ranked: Vec<(EdgeId, u32)> = Vec::new();

        for (faces, between) in self
            .by_faces
            .iter()
            .filter(|(_, between)| between.len() > 1)
        {
            let mut alike: BTreeMap<[VertexName; 2], Vec<EdgeId>> = BTreeMap::new();

            for id in between {
                if let Some(edge) = self.edges.get(id) {
                    alike.entry(sorted(edge.ends)).or_default().push(*id);
                }
            }

            let [framing_face, _] = *faces;

            for members in alike.values().filter(|members| members.len() > 1) {
                let group = Group {
                    members,
                    between,
                    framing_face,
                };

                ranked.extend(ranks(solid, &group, vertex_name));
            }
        }

        for (id, rank) in ranked {
            if let Some(edge) = self.edges.get_mut(&id) {
                edge.rank = Some(rank);
            }
        }
    }

    fn named(&self, name: EdgeName) -> &[EdgeId] {
        self.by_name.get(&name).map_or(&[], Vec::as_slice)
    }

    fn between(&self, faces: [FaceName; 2]) -> &[EdgeId] {
        self.by_faces.get(&faces).map_or(&[], Vec::as_slice)
    }
}

fn rank_of(
    solid: &Solid,
    members: &[EdgeId],
    between: &[EdgeId],
    [framing_face, _]: [FaceName; 2],
    vertex_name: &dyn Fn(VertexId) -> VertexName,
    edge: EdgeId,
) -> Option<u32> {
    if members.len() < 2 {
        return None;
    }

    let group = Group {
        members,
        between,
        framing_face,
    };
    ranks(solid, &group, vertex_name)
        .into_iter()
        .find_map(|(id, rank)| (id == edge).then_some(rank))
}

fn sorted<T: Ord + Copy>([first, second]: [T; 2]) -> [T; 2] {
    if first <= second {
        [first, second]
    } else {
        [second, first]
    }
}

fn edge_faces(solid: &Solid, edge: EdgeId) -> Vec<FaceId> {
    solid
        .edge(edge)
        .into_iter()
        .flat_map(|edge| edge.coedges())
        .filter_map(|coedge| solid.coedge_face(*coedge))
        .collect()
}

fn edge_sides(solid: &Solid, edge: EdgeId) -> Option<[NamedSide; 2]> {
    let sides: Vec<NamedSide> = edge_faces(solid, edge)
        .into_iter()
        .filter_map(|face| solid.face(face))
        .map(|face| NamedSide {
            name: face.name(),
            origin: face.origin(),
        })
        .collect();
    match sides.as_slice() {
        [first, second] => Some(sorted([*first, *second])),
        _ => None,
    }
}

pub(crate) fn neighbour_names(solid: &Solid, face: FaceId) -> BTreeSet<FaceName> {
    let Some(definition) = solid.face(face) else {
        return BTreeSet::new();
    };
    definition
        .loops()
        .iter()
        .filter_map(|id| solid.face_loop(*id))
        .flat_map(|face_loop| face_loop.coedges())
        .filter_map(|coedge| solid.coedge(*coedge))
        .flat_map(|coedge| edge_faces(solid, coedge.edge()))
        .filter(|other| *other != face)
        .filter_map(|other| solid.face(other).map(|other| other.name()))
        .collect()
}

pub fn vertex_names(solid: &Solid) -> BTreeMap<VertexId, VertexName> {
    faces_around_vertices(solid)
        .into_iter()
        .map(|(vertex, faces)| (vertex, VertexName::of_faces(faces)))
        .collect()
}

pub fn faces_around_vertices(solid: &Solid) -> BTreeMap<VertexId, BTreeSet<FaceName>> {
    let mut around: BTreeMap<VertexId, BTreeSet<FaceName>> = BTreeMap::new();

    for (id, edge) in solid.edges() {
        let names: Vec<FaceName> = edge_faces(solid, id)
            .into_iter()
            .filter_map(|face| solid.face(face).map(|face| face.name()))
            .collect();

        for vertex in [edge.start(), edge.end()] {
            around
                .entry(vertex)
                .or_default()
                .extend(names.iter().copied());
        }
    }
    around
}
