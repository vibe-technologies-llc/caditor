use std::collections::{BTreeMap, BTreeSet};

use caditor_geometry::Point2;

use super::Walked;
use crate::{build::plan::Plan, curve::Curve, shell::OFFSET_TOLERANCE, surface::Surface};

type Side = [usize; 2];

fn turn(a: Point2, b: Point2, c: Point2) -> f64 {
    (b - a).perp_dot(c - a)
}

fn distance(point: Point2, [a, b]: [Point2; 2]) -> f64 {
    let along = b - a;
    let length = along.length_squared();

    if length <= 0.0 {
        return point.distance(a);
    }

    let foot = ((point - a).dot(along) / length).clamp(0.0, 1.0);
    point.distance(a + along * foot)
}

fn cross([a, b]: [Point2; 2], [c, d]: [Point2; 2]) -> bool {
    turn(a, b, c) * turn(a, b, d) < 0.0 && turn(c, d, a) * turn(c, d, b) < 0.0
}

fn apart(first: [Point2; 2], second: [Point2; 2]) -> bool {
    let [a, b] = first;
    let [c, d] = second;
    !cross(first, second)
        && [
            distance(a, second),
            distance(b, second),
            distance(c, first),
            distance(d, first),
        ]
        .iter()
        .all(|gap| *gap > OFFSET_TOLERANCE)
}

struct Outline {
    points: BTreeMap<usize, Point2>,
    rings: Vec<Vec<Point2>>,
    sides: Vec<(Side, [Point2; 2])>,
}

impl Outline {
    fn of(
        plan: &Plan,
        surface: &Surface,
        loops: &[Vec<Walked>],
        seams: &[[usize; 2]],
    ) -> Option<Self> {
        let mut points = BTreeMap::new();

        let mut at = |vertex: usize| {
            let point = surface.project(plan.point(vertex)?, None);

            points.insert(vertex, point);
            Some(point)
        };
        let mut rings = Vec::with_capacity(loops.len());
        let mut sides = Vec::new();

        for chain in loops {
            let mut ring = Vec::with_capacity(chain.len());
            let mut from = chain.last()?.to;

            for walked in chain {
                if !matches!(plan.planned_edge(walked.edge)?.curve, Curve::Line(_)) {
                    return None;
                }

                let (start, end) = (at(from)?, at(walked.to)?);

                ring.push(end);
                sides.push(([from, walked.to], [start, end]));
                from = walked.to;
            }

            rings.push(ring);
        }

        for [tip, cut] in seams {
            sides.push(([*tip, *cut], [at(*tip)?, at(*cut)?]));
        }
        Some(Self {
            points,
            rings,
            sides,
        })
    }

    fn encloses(&self, point: Point2) -> bool {
        let crossings: usize = self
            .rings
            .iter()
            .map(|ring| {
                ring.iter()
                    .zip(ring.iter().cycle().skip(1))
                    .filter(|(a, b)| {
                        (a.y > point.y) != (b.y > point.y)
                            && point.x < a.x + (point.y - a.y) * (b.x - a.x) / (b.y - a.y)
                    })
                    .count()
            })
            .sum();
        crossings % 2 == 1
    }

    fn clear(&self, bridge: Side, ends: [Point2; 2]) -> bool {
        let [from, to] = ends;
        let [leaving, _] = bridge;

        self.encloses(from.lerp(to, 0.5))
            && self.sides.iter().all(|([start, end], [first, second])| {
                let side = [*first, *second];
                match (bridge.contains(start), bridge.contains(end)) {
                    (false, false) => apart(ends, side),
                    (true, true) => false,

                    (shares_start, _) => {
                        let (shared, other) = if shares_start {
                            (*start, *second)
                        } else {
                            (*end, *first)
                        };
                        let away = if shared == leaving { to } else { from };
                        distance(other, ends) > OFFSET_TOLERANCE
                            && distance(away, side) > OFFSET_TOLERANCE
                    }
                }
            })
    }
}

pub(super) fn bridge(
    plan: &Plan,
    surface: &Surface,
    loops: &[Vec<Walked>],
    seams: &[[usize; 2]],
) -> Option<Side> {
    let [outer, hole] = loops else {
        return None;
    };
    let outline = Outline::of(plan, surface, loops, seams)?;
    let taken: BTreeSet<usize> = seams.iter().flatten().copied().collect();
    let free = |chain: &[Walked]| -> Vec<usize> {
        chain
            .iter()
            .map(|walked| walked.to)
            .filter(|vertex| !taken.contains(vertex))
            .collect()
    };
    let mut best: Option<(f64, Side)> = None;

    for from in free(hole) {
        for to in free(outer) {
            let (start, end) = (*outline.points.get(&from)?, *outline.points.get(&to)?);

            let length = start.distance(end);

            if best.is_some_and(|(known, _)| known <= length)
                || !outline.clear([from, to], [start, end])
            {
                continue;
            }

            best = Some((length, [from, to]));
        }
    }
    best.map(|(_, side)| side)
}
