use std::collections::{BTreeMap, BTreeSet};

use caditor_geometry::{Plane, Point3};

use super::{EdgeName, FaceName, VertexName};
use crate::{
    surface::Surface,
    tolerance::LINEAR_RESOLUTION,
    topology::{EdgeId, Solid, VertexId},
};

const AXES: usize = 3;

type Coordinates = [f64; AXES];

pub(super) struct Group<'a> {
    pub members: &'a [EdgeId],
    pub between: &'a [EdgeId],
    pub framing_face: FaceName,
}

pub(super) fn ranks(
    solid: &Solid,
    group: &Group<'_>,
    vertex_name: &dyn Fn(VertexId) -> VertexName,
) -> Vec<(EdgeId, u32)> {
    let mut classes: BTreeMap<EdgeName, Vec<EdgeId>> = BTreeMap::new();

    for member in group.members {
        classes
            .entry(oriented_name(solid, *member, vertex_name))
            .or_default()
            .push(*member);
    }

    let mut ranked = Vec::with_capacity(group.members.len());
    let mut position: u32 = 0;

    for class in classes.into_values() {
        for tie in class_order(solid, &class, group, vertex_name) {
            let size = u32::try_from(tie.len()).unwrap_or(u32::MAX);

            ranked.extend(tie.into_iter().map(|member| (member, position)));
            position = position.saturating_add(size);
        }
    }
    ranked
}

fn class_order(
    solid: &Solid,
    class: &[EdgeId],
    group: &Group<'_>,
    vertex_name: &dyn Fn(VertexId) -> VertexName,
) -> Vec<Vec<EdgeId>> {
    if class.len() < 2 {
        return vec![class.to_vec()];
    }

    if let Some(walked) = chain_order(solid, class, group.between, vertex_name) {
        return walked.into_iter().map(|member| vec![member]).collect();
    }
    frame_order(solid, class, group.framing_face).unwrap_or_else(|| vec![class.to_vec()])
}

fn oriented_name(
    solid: &Solid,
    edge: EdgeId,
    vertex_name: &dyn Fn(VertexId) -> VertexName,
) -> EdgeName {
    let Some(definition) = solid.edge(edge) else {
        return EdgeName::NONE;
    };
    let side = |same: bool| {
        definition
            .coedges()
            .iter()
            .filter_map(|coedge| Some((solid.coedge(*coedge)?, *coedge)))
            .find(|(coedge, _)| coedge.sense().is_same() == same)
            .and_then(|(_, id)| solid.face(solid.coedge_face(id)?))
            .map_or(FaceName::NONE, |face| face.name())
    };
    EdgeName::between_at(
        side(true),
        side(false),
        vertex_name(definition.start()),
        vertex_name(definition.end()),
    )
}

fn chain_order(
    solid: &Solid,
    class: &[EdgeId],
    between: &[EdgeId],
    vertex_name: &dyn Fn(VertexId) -> VertexName,
) -> Option<Vec<EdgeId>> {
    let mut incident: BTreeMap<VertexId, Vec<EdgeId>> = BTreeMap::new();

    for id in between {
        let edge = solid.edge(*id)?;

        incident.entry(edge.start()).or_default().push(*id);
        incident.entry(edge.end()).or_default().push(*id);
    }

    let first = solid.edge(*class.first()?)?;
    let mut ends = Vec::new();
    let mut reached = vec![first.start(), first.end()];
    let mut seen: BTreeSet<VertexId> = BTreeSet::new();

    while let Some(vertex) = reached.pop() {
        if !seen.insert(vertex) {
            continue;
        }

        let touching = incident.get(&vertex)?;

        match touching.len() {
            1 => ends.push(vertex),
            2 => {}
            _ => return None,
        }

        for id in touching {
            let edge = solid.edge(*id)?;

            reached.extend([edge.start(), edge.end()]);
        }
    }

    let [one, other] = ends.as_slice() else {
        return None;
    };

    let (one_name, other_name) = (vertex_name(*one), vertex_name(*other));

    if one_name == other_name {
        return None;
    }

    let mut vertex = if one_name < other_name { *one } else { *other };
    let mut previous: Option<EdgeId> = None;
    let mut walked = Vec::with_capacity(class.len());

    while let Some(next) = incident
        .get(&vertex)?
        .iter()
        .copied()
        .find(|id| Some(*id) != previous)
    {
        if class.contains(&next) {
            walked.push(next);
        }

        let edge = solid.edge(next)?;

        vertex = if edge.start() == vertex {
            edge.end()
        } else {
            edge.start()
        };
        previous = Some(next);
    }
    (walked.len() == class.len()).then_some(walked)
}

fn frame_order(
    solid: &Solid,
    class: &[EdgeId],
    framing_face: FaceName,
) -> Option<Vec<Vec<EdgeId>>> {
    let first = solid.edge(*class.first()?)?;
    let surface = first
        .coedges()
        .iter()
        .filter_map(|coedge| solid.face(solid.coedge_face(*coedge)?))
        .find(|face| face.name() == framing_face)?
        .surface();
    let frame = surface_frame(surface)?;
    let placed: Vec<(EdgeId, Coordinates)> = class
        .iter()
        .map(|id| {
            let edge = solid.edge(*id)?;
            let middle = edge.curve().point(edge.interval().middle());
            let local = in_frame(&frame, middle);

            local
                .iter()
                .all(|coordinate| coordinate.is_finite())
                .then_some((*id, local))
        })
        .collect::<Option<_>>()?;

    Some(tie_classes(placed, 0))
}

fn surface_frame(surface: &Surface) -> Option<Plane> {
    match surface {
        Surface::Plane(plane) => Some(*plane.frame()),
        Surface::Cylinder(cylinder) => Some(*cylinder.frame()),
        Surface::Cone(cone) => Some(*cone.frame()),
        Surface::Sphere(sphere) => Some(*sphere.frame()),
        Surface::Torus(torus) => Some(*torus.frame()),

        Surface::Extrusion(_) | Surface::Revolution(_) | Surface::BSpline(_) => {
            let derivatives =
                surface.evaluate(surface.u_domain().clamp(0.0), surface.v_domain().clamp(0.0));

            Plane::with_x_axis(derivatives.point, derivatives.normal()?, derivatives.du)
        }
    }
}

fn in_frame(frame: &Plane, point: Point3) -> Coordinates {
    let offset = point - frame.origin();

    [
        offset.dot(frame.x_axis()),
        offset.dot(frame.y_axis()),
        offset.dot(frame.normal()),
    ]
}

fn tie_classes(mut placed: Vec<(EdgeId, Coordinates)>, axis: usize) -> Vec<Vec<EdgeId>> {
    let coordinate = |coordinates: &Coordinates| coordinates.get(axis).copied().unwrap_or_default();

    if placed.len() < 2 || axis >= AXES {
        return vec![placed.into_iter().map(|(id, _)| id).collect()];
    }

    placed.sort_by(|(_, one), (_, other)| coordinate(one).total_cmp(&coordinate(other)));

    let mut clusters: Vec<Vec<(EdgeId, Coordinates)>> = Vec::new();
    let mut last: Option<f64> = None;

    for (id, coordinates) in placed {
        let value = coordinate(&coordinates);
        let apart = last.is_none_or(|last| value - last > LINEAR_RESOLUTION);

        match clusters.last_mut() {
            Some(cluster) if !apart => cluster.push((id, coordinates)),
            _ => clusters.push(vec![(id, coordinates)]),
        }

        last = Some(value);
    }
    clusters
        .into_iter()
        .flat_map(|cluster| tie_classes(cluster, axis + 1))
        .collect()
}
