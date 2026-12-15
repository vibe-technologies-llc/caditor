use std::sync::OnceLock;

use caditor_geometry::{Aabb, Aabb2, Point2, Point3};

use crate::{box_tree::BoxTree, topology::Pcurve};

const RELATIVE_SLACK: f64 = 1e-9;
const SCANNED_SEGMENTS: usize = 32;

#[derive(Clone, Debug)]
struct Ring {
    pieces: Vec<Pcurve>,
    bounds: Aabb,
    segments: OnceLock<Vec<[Point2; 2]>>,
    tree: OnceLock<BoxTree>,
}

impl Ring {
    fn of(pieces: Vec<Pcurve>) -> Option<Self> {
        let bounds = pieces.iter().map(Pcurve::uv_bounds).reduce(Aabb2::union)?;
        Some(Self {
            pieces,
            bounds: flat_box(bounds.min(), bounds.max()),
            segments: OnceLock::new(),
            tree: OnceLock::new(),
        })
    }

    fn segments(&self) -> &[[Point2; 2]] {
        self.segments.get_or_init(|| {
            let points: Vec<Point2> = self
                .pieces
                .iter()
                .flat_map(|piece| piece.samples().iter().map(|sample| sample.uv))
                .collect();
            points
                .iter()
                .zip(points.iter().cycle().skip(1))
                .map(|(a, b)| [*a, *b])
                .collect()
        })
    }

    fn crossings(&self, point: Point2, toward: &Aabb, slack: f64) -> usize {
        let segments = self.segments();

        if segments.len() <= SCANNED_SEGMENTS {
            return segments
                .iter()
                .filter(|[a, b]| crosses(*a, *b, point))
                .count();
        }
        self.tree
            .get_or_init(|| BoxTree::new(segments.iter().map(|[a, b]| flat_box(*a, *b))))
            .overlapping(toward, slack)
            .into_iter()
            .filter_map(|index| segments.get(index))
            .filter(|[a, b]| crosses(*a, *b, point))
            .count()
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct PolygonIndex {
    rings: Vec<Ring>,
    tree: BoxTree,
    reach: f64,
    slack: f64,
}

fn flat_box(a: Point2, b: Point2) -> Aabb {
    Aabb::from_point(Point3::new(a.x, a.y, 0.0)).including(Point3::new(b.x, b.y, 0.0))
}

pub(crate) fn crosses(a: Point2, b: Point2, point: Point2) -> bool {
    (a.y > point.y) != (b.y > point.y)
        && point.x < a.x + (point.y - a.y) / (b.y - a.y) * (b.x - a.x)
}

impl PolygonIndex {
    pub fn new(loops: impl IntoIterator<Item = Vec<Pcurve>>) -> Self {
        let rings: Vec<Ring> = loops.into_iter().filter_map(Ring::of).collect();
        let extent = rings.iter().map(|ring| ring.bounds).reduce(Aabb::union);
        let reach = extent.map_or(0.0, |extent| extent.max().x);
        let slack = extent.map_or(0.0, |extent| {
            let size = (extent.max() - extent.min()).max_element();
            let magnitude = extent.max().abs().max(extent.min().abs()).max_element();
            RELATIVE_SLACK * (1.0 + size + magnitude)
        });
        Self {
            tree: BoxTree::new(rings.iter().map(|ring| ring.bounds)),
            rings,
            reach,
            slack,
        }
    }

    pub fn contains(&self, point: Point2) -> bool {
        let toward = flat_box(point, Point2::new(self.reach.max(point.x), point.y));
        self.tree
            .overlapping(&toward, self.slack)
            .into_iter()
            .filter_map(|index| self.rings.get(index))
            .map(|ring| ring.crossings(point, &toward, self.slack))
            .sum::<usize>()
            % 2
            == 1
    }
}

#[cfg(test)]
mod tests {
    use caditor_geometry::Maths;

    use super::*;
    use crate::{
        test_support::Random,
        topology::{PcurveSample, validate::inside_polygon},
    };

    fn piece(points: &[Point2]) -> Pcurve {
        let samples = points
            .iter()
            .enumerate()
            .map(|(index, uv)| PcurveSample {
                parameter: index as f64,
                uv: *uv,
            })
            .collect();
        Pcurve::new(samples, 0.0).unwrap()
    }

    fn ring(points: &[Point2], pieces: usize) -> Vec<Pcurve> {
        let step = points.len().div_ceil(pieces);

        (0..points.len())
            .step_by(step)
            .map(|start| piece(&points[start..(start + step + 1).min(points.len())]))
            .collect()
    }

    #[test]
    fn agrees_with_a_scan_of_every_segment() {
        let mut random = Random::new(7);
        let star = |random: &mut Random, center: Point2, count: usize| -> Vec<Point2> {
            (0..count)
                .map(|index| {
                    let angle = std::f64::consts::TAU * index as f64 / count as f64;
                    let radius = random.between(1.0, 5.0);
                    center + radius * Point2::new(angle.cos_libm(), angle.sin_libm())
                })
                .collect()
        };

        let outer = star(&mut random, Point2::ZERO, 300);
        let small = star(&mut random, Point2::ZERO, 12);
        let hole = star(&mut random, Point2::new(0.5, -0.25), 40)
            .into_iter()
            .map(|point| Point2::new(0.5, -0.25) + 0.15 * (point - Point2::new(0.5, -0.25)))
            .collect::<Vec<_>>();

        let index = PolygonIndex::new([ring(&outer, 1), ring(&hole, 1)]);
        let in_pieces = PolygonIndex::new([ring(&outer, 7), ring(&hole, 3)]);

        let mut probes: Vec<Point2> = (0..2000)
            .map(|_| Point2::new(random.between(-6.0, 6.0), random.between(-6.0, 6.0)))
            .collect();

        probes.extend(outer.iter().chain(&hole).copied());

        let scanned = PolygonIndex::new([ring(&small, 1)]);

        for probe in probes {
            let expected = inside_polygon(&outer, probe) != inside_polygon(&hole, probe);

            assert_eq!(index.contains(probe), expected, "{probe:?}");
            assert_eq!(in_pieces.contains(probe), expected, "{probe:?}");
            assert_eq!(
                scanned.contains(probe),
                inside_polygon(&small, probe),
                "{probe:?}"
            );
        }
    }

    #[test]
    fn nothing_is_inside_no_polygon() {
        let index = PolygonIndex::new(std::iter::empty::<Vec<Pcurve>>());

        assert!(!index.contains(Point2::ZERO));
    }
}
