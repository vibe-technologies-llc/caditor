use std::collections::{BTreeMap, BTreeSet};

use caditor_geometry::{Aabb, Aabb2, Point2, Point3};
use caditor_kernel::{
    Curve, Domain, Interval, LINEAR_RESOLUTION, Surface, SurfacePatch, intersect_surfaces,
};

use crate::read::{
    geometry::Geometry,
    graph::{Graph, Problem, Read},
    topology::{SolidShells, parameter_range, shell_faces},
};

const MOST_TURNED_EDGES: usize = 4;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct UnreadableEdge {
    pub shell: u64,
    pub edge: u64,
    pub faces: Vec<u64>,
    pub problem: Problem,
}

pub(crate) fn unreadable_edges(
    geometry: &Geometry<'_>,
    shells: &SolidShells,
) -> Vec<UnreadableEdge> {
    let graph = geometry.graph;
    let mut found: BTreeMap<u64, UnreadableEdge> = BTreeMap::new();

    for shell in shells.all() {
        for face in shell_faces(graph, shell).unwrap_or_default() {
            for edge in face_edges(graph, face).unwrap_or_default() {
                let Ok(fields) = graph
                    .entity(edge)
                    .and_then(|entity| entity.record("EDGE_CURVE"))
                else {
                    continue;
                };
                let Err(problem) = fields.reference(3).and_then(|curve| geometry.curve(curve))
                else {
                    continue;
                };
                let unreadable = found.entry(edge).or_insert_with(|| UnreadableEdge {
                    shell,
                    edge,
                    faces: Vec::new(),
                    problem,
                });

                if !unreadable.faces.contains(&face) {
                    unreadable.faces.push(face);
                }
            }
        }
    }
    found.into_values().collect()
}

pub(crate) fn turnings(geometry: &Geometry<'_>, shells: &SolidShells) -> Vec<BTreeSet<u64>> {
    let edges: Vec<u64> = unreadable_edges(geometry, shells)
        .into_iter()
        .map(|unreadable| unreadable.edge)
        .collect();

    if edges.is_empty() || edges.len() > MOST_TURNED_EDGES {
        return Vec::new();
    }
    (1..1_usize << edges.len())
        .map(|mask| {
            edges
                .iter()
                .enumerate()
                .filter(|(bit, _)| mask & (1 << bit) != 0)
                .map(|(_, edge)| *edge)
                .collect()
        })
        .collect()
}

fn face_edges(graph: Graph<'_>, face: u64) -> Read<Vec<u64>> {
    let mut edges = Vec::new();

    for bound in graph.entity(face)?.fields()?.references(1)? {
        let loop_entity = graph.entity(graph.entity(bound)?.fields()?.reference(1)?)?;

        if loop_entity.kind() != "EDGE_LOOP" {
            continue;
        }

        for oriented in loop_entity.fields()?.references(1)? {
            edges.push(
                graph
                    .entity(oriented)?
                    .record("ORIENTED_EDGE")?
                    .reference(3)?,
            );
        }
    }
    Ok(edges)
}

pub(crate) fn arcs_between(
    surfaces: [&Surface; 2],
    [from, to]: [Point3; 2],
    closed: bool,
    around: &[Point3],
) -> Vec<(Curve, Interval)> {
    let Some(known) = Aabb::from_points(around.iter().copied().chain([from, to])) else {
        return Vec::new();
    };
    let bounds = known.expanded(known.diagonal());
    let [first, second] = surfaces;

    let patches = window(first, &bounds)
        .zip(window(second, &bounds))
        .and_then(|(first_window, second_window)| {
            SurfacePatch::new(first, first_window)
                .ok()
                .zip(SurfacePatch::new(second, second_window).ok())
        });
    let Some((first_patch, second_patch)) = patches else {
        return Vec::new();
    };

    let Ok(found) = intersect_surfaces(&first_patch, &second_patch) else {
        return Vec::new();
    };

    let mut arcs: Vec<(Curve, Interval)> = found
        .branches()
        .iter()
        .flat_map(|branch| [branch.curve.clone(), branch.curve.reversed()])
        .filter_map(|curve| {
            let interval = parameter_range(&curve, from, to, closed)?;

            let lands = curve.point(interval.start()).distance(from) <= LINEAR_RESOLUTION
                && curve.point(interval.end()).distance(to) <= LINEAR_RESOLUTION
                && curve.length(interval) > LINEAR_RESOLUTION;
            lands.then_some((curve, interval))
        })
        .collect();

    arcs.sort_by(|(first, first_range), (second, second_range)| {
        first
            .length(*first_range)
            .total_cmp(&second.length(*second_range))
    });
    arcs
}

fn window(surface: &Surface, bounds: &Aabb) -> Option<Aabb2> {
    let feet: Vec<Point2> = bounds
        .corners()
        .into_iter()
        .map(|corner| surface.project(corner, None))
        .collect();
    let [low_u, high_u] = span(
        surface.u_period(),
        surface.u_domain(),
        feet.iter().map(|foot| foot.x),
    )?;
    let [low_v, high_v] = span(
        surface.v_period(),
        surface.v_domain(),
        feet.iter().map(|foot| foot.y),
    )?;
    Some(Aabb2::from_point(Point2::new(low_u, low_v)).including(Point2::new(high_u, high_v)))
}

fn span(period: Option<f64>, domain: Domain, feet: impl Iterator<Item = f64>) -> Option<[f64; 2]> {
    match (period, domain.bounded()) {
        (Some(period), _) => {
            let start = if domain.start().is_finite() {
                domain.start()
            } else {
                0.0
            };
            Some([start, start + period])
        }

        (None, Some(interval)) => Some([interval.start(), interval.end()]),

        (None, None) => {
            feet.filter(|foot| foot.is_finite())
                .fold(None, |span: Option<[f64; 2]>, foot| match span {
                    Some([low, high]) => Some([low.min(foot), high.max(foot)]),
                    None => Some([foot, foot]),
                })
        }
    }
}
