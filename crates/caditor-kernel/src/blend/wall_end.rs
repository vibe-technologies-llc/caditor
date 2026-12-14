use std::collections::{BTreeMap, BTreeSet};

use caditor_geometry::{Plane, Point3, Vector3};

use super::{
    Bevel, Blended, END_MARGIN, End, SHALLOWEST_END, Topology, face_normal, face_set, faces_at,
    holds_all, is_straight,
};
use crate::{
    naming::{FaceName, FaceOrigin},
    surface::Surface,
    tolerance::LINEAR_RESOLUTION,
    topology::{EdgeId, FaceId, Solid, VertexId},
};

#[derive(Clone, Debug, Default)]
pub(super) struct WallEnds(BTreeMap<(EdgeId, VertexId), Plane>);

pub(super) struct Filled<'a> {
    pub solid: &'a Solid,
    pub bevels: &'a [Bevel],
    pub made: FaceOrigin,
}

impl WallEnds {
    pub(super) fn found(unfilled: &Solid, filled: &Filled<'_>, pieces: &BTreeSet<EdgeId>) -> Self {
        let solid = filled.solid;
        let topology = Topology::new(solid);
        let mut ends = BTreeMap::new();

        for piece in pieces {
            let Some(edge) = solid.edge(*piece).filter(|_| is_straight(solid, *piece)) else {
                continue;
            };
            let own = face_set(solid, *piece);
            let along: BTreeSet<FaceName> = own
                .iter()
                .flat_map(|face| filled.walls_beside(*face))
                .collect();

            if along.is_empty() {
                continue;
            }

            for vertex in [edge.start(), edge.end()] {
                let met_by_another = topology
                    .edges_at(vertex)
                    .iter()
                    .any(|other| other != piece && pieces.contains(other));
                let others: Vec<FaceId> = faces_at(solid, &topology, vertex)
                    .difference(&own)
                    .copied()
                    .collect();

                let ([end_face], false) = (others.as_slice(), met_by_another) else {
                    continue;
                };
                let Some(point) = solid.vertex(vertex).map(|vertex| vertex.point()) else {
                    continue;
                };

                if let Some(plane) = filled.wall_at(unfilled, *end_face, &along, point) {
                    ends.insert((*piece, vertex), plane);
                }
            }
        }
        Self(ends)
    }

    pub(super) fn end(
        &self,
        solid: &Solid,
        geometry: &Blended,
        (vertex, point): (VertexId, Point3),
        out: Vector3,
        reach: f64,
    ) -> Option<End> {
        let wall = self.0.get(&(geometry.edge, vertex))?;

        if !geometry.convex {
            return None;
        }

        let normal = wall.normal() * wall.normal().dot(out).signum();
        let rate = normal.dot(out);

        if rate < SHALLOWEST_END {
            return None;
        }

        let [first, second] = geometry.faces.map(|face| face_normal(solid, face, point));

        let (first, second) = (first?, second?);

        let past = [(first, second), (second, first)]
            .iter()
            .filter_map(|(own, other)| inward(*own, *other, out))
            .map(|inward| -normal.dot(inward))
            .fold(0.0, f64::max)
            * reach
            / rate;
        let extension = if past > LINEAR_RESOLUTION {
            past + END_MARGIN * reach
        } else {
            0.0
        };
        Some(End::Clipped {
            extension,
            plane: Plane::new(point, normal)?,
        })
    }
}

fn inward(own: Vector3, other: Vector3, out: Vector3) -> Option<Vector3> {
    let across = out.cross(own).try_normalize()?;
    Some(if across.dot(other) > 0.0 {
        -across
    } else {
        across
    })
}

impl Filled<'_> {
    fn walls_beside(&self, face: FaceId) -> BTreeSet<FaceName> {
        let Some(definition) = self.solid.face(face) else {
            return BTreeSet::new();
        };

        if definition.origin() != Some(self.made) {
            return BTreeSet::new();
        }

        let name = definition.name();
        let present = |wanted: FaceName| self.solid.faces().any(|(_, face)| face.name() == wanted);
        self.bevels
            .iter()
            .filter(|bevel| {
                bevel.name == name
                    || (!present(bevel.name) && holds_all(definition.surface(), &bevel.feet))
            })
            .flat_map(|bevel| bevel.between.iter().copied())
            .collect()
    }

    fn wall_at(
        &self,
        unfilled: &Solid,
        end_face: FaceId,
        along: &BTreeSet<FaceName>,
        point: Point3,
    ) -> Option<Plane> {
        let end_name = self.solid.face(end_face)?.name();
        let used_up = self
            .walls_beside(end_face)
            .into_iter()
            .filter(|wall| !self.solid.faces().any(|(_, face)| face.name() == *wall));

        let met: Vec<FaceName> = used_up
            .chain([end_name])
            .filter(|wall| along.contains(wall))
            .collect();
        let [wall] = met.as_slice() else {
            return None;
        };
        let plane = unfilled
            .faces()
            .filter(|(_, face)| face.name() == *wall)
            .find_map(|(_, face)| match face.surface() {
                Surface::Plane(plane) => Some(*plane.frame()),
                _ => None,
            })?;

        (plane.signed_distance(point).abs() <= LINEAR_RESOLUTION).then_some(plane)
    }
}
