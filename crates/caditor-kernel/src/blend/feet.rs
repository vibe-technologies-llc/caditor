use std::{
    collections::BTreeMap,
    f64::consts::{PI, TAU},
};

use caditor_geometry::{Maths, Point2, Point3};

use super::{
    EdgeGeometry, Sweep,
    section::{Blend, SectionCurve},
};
use crate::{
    tolerance::LINEAR_RESOLUTION,
    topology::{EdgeId, FaceContainment, FaceId, Solid, SolidClassifier},
};

const FOOT_SAMPLES: usize = 64;
const CLEARANCE: f64 = 10.0 * LINEAR_RESOLUTION;

pub(super) struct Placed<'a> {
    pub geometry: &'a EdgeGeometry,
    pub blend: &'a Blend,
    pub extensions: [f64; 2],
}

impl Placed<'_> {
    fn reached(&self) -> (f64, f64) {
        let [start, end] = self.extensions;
        match self.geometry.sweep {
            Sweep::Along { length } if length > LINEAR_RESOLUTION => {
                (-start / length, 1.0 + end / length)
            }
            Sweep::Along { .. } | Sweep::Around { .. } => (0.0, 1.0),
        }
    }

    fn foot_points(&self, foot: Point2) -> impl Iterator<Item = Point3> + '_ {
        let (from, to) = self.reached();
        (1..FOOT_SAMPLES).filter_map(move |step| {
            let fraction = from + (to - from) * step as f64 / FOOT_SAMPLES as f64;
            self.geometry.place(foot, fraction)
        })
    }

    fn section_point(&self, point: Point3) -> Point2 {
        let frame = &self.geometry.frame;
        match self.geometry.sweep {
            Sweep::Along { .. } => frame.to_local(point),
            Sweep::Around { .. } => {
                let offset = point - frame.origin();
                Point2::new(
                    offset
                        .dot(frame.x_axis())
                        .hypot_libm(offset.dot(frame.normal())),
                    offset.dot(frame.y_axis()),
                )
            }
        }
    }

    fn within_extent(&self, point: Point3) -> bool {
        let frame = &self.geometry.frame;
        match self.geometry.sweep {
            Sweep::Along { length } => {
                let [start, end] = self.extensions;
                let along = frame.signed_distance(point);
                along >= -start - CLEARANCE && along <= length + end + CLEARANCE
            }
            Sweep::Around { angle, closed } => {
                let offset = point - frame.origin();
                let turned = (-offset.dot(frame.normal()))
                    .atan2_libm(offset.dot(frame.x_axis()))
                    .rem_euclid(TAU);
                closed || turned <= angle + CLEARANCE || turned >= TAU - CLEARANCE
            }
        }
    }

    fn covers(&self, side: usize, point: Point3) -> bool {
        let (Some(section_side), Some(foot)) = (
            self.geometry.section.sides.get(side),
            self.blend.feet.get(side),
        ) else {
            return false;
        };

        if !self.within_extent(point) {
            return false;
        }

        let corner = self.geometry.section.corner;
        let at = self.section_point(point);

        let (travelled, total) = match section_side.curve {
            SectionCurve::Line => {
                let reach = *foot - corner;
                let length = reach.length();

                if length <= CLEARANCE {
                    return false;
                }
                ((at - corner).dot(reach) / length, length)
            }
            SectionCurve::Circle { center, radius } => {
                let angle_to = |target: Point2| (corner - center).angle_to(target - center);
                let total = angle_to(*foot);
                let travelled = angle_to(at);

                if total * travelled <= 0.0 || travelled.abs() > PI {
                    return false;
                }
                (travelled * radius, total.abs() * radius)
            }
        };
        let travelled = travelled.abs();
        travelled > CLEARANCE && travelled < total - CLEARANCE
    }
}

fn share_a_vertex(solid: &Solid, first: EdgeId, second: EdgeId) -> bool {
    let (Some(first), Some(second)) = (solid.edge(first), solid.edge(second)) else {
        return false;
    };
    [first.start(), first.end()]
        .iter()
        .any(|vertex| *vertex == second.start() || *vertex == second.end())
}

fn on_face(solid: &Solid, classifier: &SolidClassifier<'_>, face: FaceId, point: Point3) -> bool {
    let Some(surface) = solid.face(face).map(|face| face.surface()) else {
        return false;
    };
    let uv = surface.project(point, None);
    surface.point_at(uv).distance(point) <= CLEARANCE
        && classifier.point_in_face(face, uv) == Some(FaceContainment::Inside)
}

fn one_chain(chains: &BTreeMap<EdgeId, usize>, first: EdgeId, second: EdgeId) -> bool {
    chains
        .get(&first)
        .is_some_and(|chain| chains.get(&second) == Some(chain))
}

pub(super) fn crossing(
    solid: &Solid,
    classifier: &SolidClassifier<'_>,
    chains: &BTreeMap<EdgeId, usize>,
    planned: &[Placed<'_>],
) -> Option<EdgeId> {
    for (index, placed) in planned.iter().enumerate() {
        let geometry = placed.geometry;
        for (other, neighbour) in planned.iter().enumerate() {
            let (edge, other_edge) = (geometry.edge, neighbour.geometry.edge);

            if other == index
                || share_a_vertex(solid, edge, other_edge)
                || one_chain(chains, edge, other_edge)
            {
                continue;
            }

            for (side, face) in geometry.faces.iter().enumerate() {
                let Some(other_side) = neighbour
                    .geometry
                    .faces
                    .iter()
                    .position(|candidate| candidate == face)
                else {
                    continue;
                };
                let Some(foot) = placed.blend.feet.get(side) else {
                    continue;
                };

                let crosses = placed.foot_points(*foot).any(|point| {
                    neighbour.covers(other_side, point) && on_face(solid, classifier, *face, point)
                });
                if crosses {
                    return Some(geometry.edge);
                }
            }
        }
    }
    None
}
