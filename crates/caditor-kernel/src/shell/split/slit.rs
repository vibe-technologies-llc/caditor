use std::collections::BTreeSet;

use crate::{
    build::plan::{Plan, PlanCoedge},
    sense::Sense,
    surface::Surface,
};

const AREA_SAMPLES: usize = 8;

fn opened(coedges: Vec<PlanCoedge>, slits: &BTreeSet<usize>) -> Vec<Vec<PlanCoedge>> {
    let twice = coedges.iter().enumerate().find_map(|(first, coedge)| {
        if !slits.contains(&coedge.edge) {
            return None;
        }

        let later = coedges
            .iter()
            .skip(first + 1)
            .position(|other| other.edge == coedge.edge && other.sense != coedge.sense)?;
        Some((first, first + 1 + later))
    });
    let Some((first, second)) = twice else {
        return vec![coedges];
    };

    let between: Vec<PlanCoedge> = coedges
        .get(first + 1..second)
        .map(<[PlanCoedge]>::to_vec)
        .unwrap_or_default();
    let around: Vec<PlanCoedge> = coedges
        .iter()
        .skip(second + 1)
        .chain(coedges.iter().take(first))
        .cloned()
        .collect();

    [around, between]
        .into_iter()
        .filter(|piece| !piece.is_empty())
        .flat_map(|piece| opened(piece, slits))
        .collect()
}

fn enclosed_area(
    plan: &Plan,
    surface: &Surface,
    sense: Sense,
    coedges: &[PlanCoedge],
) -> Option<f64> {
    let mut outline = Vec::new();

    for coedge in coedges {
        let edge = plan.planned_edge(coedge.edge)?;
        let mut stations: Vec<f64> = edge.interval.split(AREA_SAMPLES).collect();

        if !coedge.sense.is_same() {
            stations.reverse();
        }

        outline.extend(
            stations
                .into_iter()
                .map(|parameter| surface.project(edge.curve.point(parameter), None)),
        );
    }

    let turning: f64 = outline
        .iter()
        .zip(outline.iter().cycle().skip(1))
        .map(|(from, to)| from.x * to.y - to.x * from.y)
        .sum();
    Some(turning / 2.0 * sense.sign())
}

pub(in crate::shell) fn parted(
    plan: &Plan,
    surface: &Surface,
    sense: Sense,
    loops: Vec<Vec<PlanCoedge>>,
    slits: &BTreeSet<usize>,
) -> Option<Vec<Vec<PlanCoedge>>> {
    let count = loops.len();
    let mut parted: Vec<Vec<PlanCoedge>> = loops
        .into_iter()
        .flat_map(|coedges| opened(coedges, slits))
        .collect();

    if parted.len() == count {
        return Some(parted);
    }

    if !matches!(surface, Surface::Plane(_)) {
        return None;
    }

    let mut outer = None;

    for (index, coedges) in parted.iter().enumerate() {
        if enclosed_area(plan, surface, sense, coedges)? > 0.0 {
            if outer.is_some() {
                return None;
            }

            outer = Some(index);
        }
    }

    let only = parted.remove(outer?);

    parted.insert(0, only);
    Some(parted)
}
