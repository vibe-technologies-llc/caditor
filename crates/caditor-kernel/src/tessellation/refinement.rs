use std::collections::BTreeMap;

use caditor_geometry::Point2;

use crate::{
    interrupt::{self, Interrupted},
    surface::Surface,
    tessellation::{
        POLL_EVERY,
        density::{Density, Needs, Sample, deviation_from},
    },
};

const DEPTH: u32 = 16;
pub(crate) const FINE: u32 = 1 << DEPTH;
const MAX_LEAVES: usize = 1 << 19;
const NEED_SLACK: f64 = 1e-6;
const REFINED_KEY: u64 = 1 << 63;
const BALANCED_NODES: usize = 4 * MAX_LEAVES;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct RefinedPoint {
    pub y: u32,
    pub x: u32,
    pub reach: u32,
}

impl RefinedPoint {
    pub(crate) fn cell(&self) -> Point2 {
        Point2::new(
            f64::from(self.x) / f64::from(FINE),
            f64::from(self.y) / f64::from(FINE),
        )
    }

    pub(crate) fn reach(&self) -> f64 {
        f64::from(self.reach) / f64::from(FINE)
    }

    pub(crate) fn on_coarse_node(&self) -> bool {
        self.x.is_multiple_of(FINE) && self.y.is_multiple_of(FINE)
    }

    pub(crate) fn key(&self) -> u64 {
        REFINED_KEY | (u64::from(self.y) << 32) | u64::from(self.x)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rect {
    x0: u32,
    y0: u32,
    side: u32,
}

impl Rect {
    fn x1(&self) -> u32 {
        self.x0 + self.side
    }

    fn y1(&self) -> u32 {
        self.y0 + self.side
    }

    fn quarters(&self) -> [Self; 4] {
        let side = self.side / 2;
        let (x0, y0) = (self.x0, self.y0);
        [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(right, up)| Self {
            x0: x0 + right * side,
            y0: y0 + up * side,
            side,
        })
    }

    fn quarter_of(&self, x: u32, y: u32) -> usize {
        let half = self.side / 2;
        usize::from(x >= self.x0 + half) + 2 * usize::from(y >= self.y0 + half)
    }

    fn outside(&self) -> [Option<(u32, u32)>; 8] {
        let (x0, y0, x1, y1) = (self.x0, self.y0, self.x1(), self.y1());

        let (left, below) = (x0.checked_sub(1), y0.checked_sub(1));
        let (right, top) = (x1 - 1, y1 - 1);
        [
            left.map(|x| (x, y0)),
            left.map(|x| (x, top)),
            Some((x1, y0)),
            Some((x1, top)),
            below.map(|y| (x0, y)),
            below.map(|y| (right, y)),
            Some((x0, y1)),
            Some((right, y1)),
        ]
    }

    fn nine(&self) -> impl Iterator<Item = (u32, u32)> {
        let (x0, y0, half) = (self.x0, self.y0, self.side / 2);
        (0..3).flat_map(move |up| (0..3).map(move |right| (x0 + right * half, y0 + up * half)))
    }

    fn corners(&self) -> [(u32, u32); 4] {
        let (x0, y0, x1, y1) = (self.x0, self.y0, self.x1(), self.y1());
        [(x0, y0), (x1, y0), (x0, y1), (x1, y1)]
    }
}

#[derive(Default)]
struct Samples {
    known: BTreeMap<(u32, u32), Sample>,
}

impl Samples {
    fn get(&mut self, forest: &Forest, x: u32, y: u32) -> Sample {
        *self
            .known
            .entry((y, x))
            .or_insert_with(|| Sample::at(forest.surface, forest.uv(x, y)))
    }

    fn forget_below(&mut self, y: u32) {
        self.known = self.known.split_off(&(y, 0));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Node {
    rect: Rect,
    quarters: Option<usize>,
}

struct Forest<'a> {
    surface: &'a Surface,
    density: &'a Density,
    needs: &'a Needs,
    allowed: f64,
    columns: u32,
    rows: u32,
    nodes: Vec<Node>,
}

impl<'a> Forest<'a> {
    fn new(
        surface: &'a Surface,
        density: &'a Density,
        needs: &'a Needs,
        allowed: f64,
    ) -> Option<Self> {
        let columns = u32::try_from(density.u.segments()).ok()?;
        let rows = u32::try_from(density.v.segments()).ok()?;

        columns.checked_add(1)?.checked_mul(FINE)?;
        rows.checked_add(1)?.checked_mul(FINE)?;
        columns.checked_mul(rows)?;

        Some(Self {
            surface,
            density,
            needs,
            allowed,
            columns,
            rows,
            nodes: (0..rows)
                .flat_map(|row| (0..columns).map(move |column| (column, row)))
                .map(|(column, row)| Node {
                    rect: Rect {
                        x0: column * FINE,
                        y0: row * FINE,
                        side: FINE,
                    },
                    quarters: None,
                })
                .collect(),
        })
    }

    fn refined(&mut self) -> Result<bool, Interrupted> {
        if !self.refine()? {
            return Ok(false);
        }

        self.balance()?;
        Ok(true)
    }

    fn uv(&self, x: u32, y: u32) -> Point2 {
        self.density.at(Point2::new(
            f64::from(x) / f64::from(FINE),
            f64::from(y) / f64::from(FINE),
        ))
    }

    fn bows(&self, rect: &Rect, samples: &mut Samples) -> bool {
        if rect.side < 2 {
            return false;
        }

        let (low, high) = (self.uv(rect.x0, rect.y0), self.uv(rect.x1(), rect.y1()));

        let [cells_u, cells_v] = self.needs.cells_needed(low, high);

        if cells_u.max(cells_v) > 1.0 + NEED_SLACK {
            return true;
        }

        let half = rect.side / 2;
        let corners = rect.corners().map(|(x, y)| samples.get(self, x, y).point());

        let deviation = deviation_from(corners, |middle| {
            let (right, up) = middle.halves();
            samples.get(self, rect.x0 + right * half, rect.y0 + up * half)
        })
        .worst();

        deviation.is_finite() && deviation > self.allowed
    }

    fn split(&mut self, index: usize) -> Option<usize> {
        let first = self.nodes.len();
        let node = self.nodes.get_mut(index)?;
        let quarters = node.rect.quarters();

        node.quarters = Some(first);
        self.nodes.extend(quarters.map(|rect| Node {
            rect,
            quarters: None,
        }));
        Some(first)
    }

    fn locate(&self, x: u32, y: u32) -> Option<usize> {
        let (column, row) = (x / FINE, y / FINE);

        if column >= self.columns || row >= self.rows {
            return None;
        }

        let mut index = usize::try_from(row * self.columns + column).ok()?;

        while let Some(node) = self.nodes.get(index)
            && let Some(first) = node.quarters
        {
            index = first + node.rect.quarter_of(x, y);
        }
        Some(index)
    }

    fn leaves(&self) -> impl Iterator<Item = Rect> + '_ {
        self.nodes
            .iter()
            .filter(|node| node.quarters.is_none())
            .map(|node| node.rect)
    }

    fn refine(&mut self) -> Result<bool, Interrupted> {
        let roots = self.nodes.len();
        let mut pending: Vec<usize> = (0..roots).collect();
        let mut samples = Samples::default();
        let mut leaves = roots;

        while !pending.is_empty() {
            let mut next = Vec::new();
            let mut kept = BTreeMap::new();
            let mut band = 0;

            pending.sort_by_key(|index| {
                self.nodes
                    .get(*index)
                    .map(|node| (node.rect.y0, node.rect.x0))
            });

            for (step, index) in pending.into_iter().enumerate() {
                if step.is_multiple_of(POLL_EVERY) {
                    interrupt::check()?;
                }

                let Some(rect) = self.nodes.get(index).map(|node| node.rect) else {
                    continue;
                };

                if rect.y0 > band {
                    samples.forget_below(rect.y0);
                    band = rect.y0;
                }

                if !self.bows(&rect, &mut samples) {
                    continue;
                }

                if let Some(first) = self.split(index) {
                    for (x, y) in rect.nine() {
                        kept.insert((y, x), samples.get(self, x, y));
                    }

                    leaves += 3;
                    next.extend(first..first + 4);
                }

                if leaves >= MAX_LEAVES {
                    return Ok(true);
                }
            }

            samples = Samples { known: kept };
            pending = next;
        }
        Ok(leaves > roots)
    }

    fn balance(&mut self) -> Result<(), Interrupted> {
        loop {
            let leaves: Vec<Rect> = self.leaves().collect();
            let mut changed = false;

            for (step, rect) in leaves.into_iter().enumerate() {
                if step.is_multiple_of(POLL_EVERY) {
                    interrupt::check()?;
                }

                for (x, y) in rect.outside().into_iter().flatten() {
                    let coarser = self.locate(x, y).filter(|other| {
                        self.nodes
                            .get(*other)
                            .is_some_and(|node| node.rect.side > 2 * rect.side)
                    });

                    if let Some(other) = coarser {
                        self.split(other);
                        changed = true;
                    }
                }
            }

            if !changed || self.nodes.len() >= BALANCED_NODES {
                return Ok(());
            }
        }
    }

    fn points(&self) -> Vec<RefinedPoint> {
        let mut reaches: BTreeMap<(u32, u32), u32> = BTreeMap::new();

        for rect in self.leaves().filter(|rect| rect.side < FINE) {
            for (x, y) in rect.corners() {
                reaches
                    .entry((y, x))
                    .and_modify(|kept| *kept = (*kept).min(rect.side))
                    .or_insert(rect.side);
            }
        }
        reaches
            .into_iter()
            .map(|((y, x), reach)| RefinedPoint { y, x, reach })
            .collect()
    }
}

pub(super) fn refine(
    surface: &Surface,
    density: &Density,
    needs: &Needs,
    allowed: f64,
) -> Result<Vec<RefinedPoint>, Interrupted> {
    let Some(mut forest) = Forest::new(surface, density, needs, allowed) else {
        return Ok(Vec::new());
    };

    if !forest.refined()? {
        return Ok(Vec::new());
    }
    Ok(forest.points())
}

#[cfg(test)]
pub(super) fn leaves(
    surface: &Surface,
    density: &Density,
    needs: &Needs,
    allowed: f64,
) -> Vec<(Point2, Point2)> {
    let mut forest = Forest::new(surface, density, needs, allowed).unwrap();

    forest.refined().unwrap();
    forest
        .leaves()
        .map(|rect| (forest.uv(rect.x0, rect.y0), forest.uv(rect.x1(), rect.y1())))
        .collect()
}

#[cfg(test)]
mod tests {
    use caditor_geometry::Aabb2;

    use super::*;
    use crate::{
        fixtures,
        tessellation::density::{uniform, with_needs},
        tolerance::SamplingTolerance,
    };

    #[test]
    fn quadtree_cells_are_at_most_twice_the_size_of_their_side_neighbours() {
        let surface = Surface::from(fixtures::bumped_sheet(100.0, 10.0, 41, 2.0));
        let bounds = Aabb2::from_points([Point2::ZERO, Point2::new(1.0, 1.0)]).unwrap();
        let tolerance = SamplingTolerance::new(0.01, 0.5).unwrap();

        let (_, needs, allowed) = with_needs(&surface, bounds, &tolerance);
        let coarse = uniform(bounds, 3);

        let mut forest = Forest::new(&surface, &coarse, &needs, allowed).unwrap();

        assert!(forest.refined().unwrap());

        let leaves: Vec<Rect> = forest.leaves().collect();
        let smallest = leaves.iter().map(|rect| rect.side).min().unwrap();

        assert!(smallest <= FINE / 8, "{smallest}");

        for rect in &leaves {
            for (x, y) in rect.outside().into_iter().flatten() {
                if let Some(other) = forest.locate(x, y) {
                    assert!(forest.nodes[other].rect.side <= 2 * rect.side);
                }
            }
        }
    }

    #[test]
    fn refined_points_are_the_corners_of_refined_cells_with_their_smallest_side() {
        let surface = Surface::from(fixtures::pillow_sheet(100.0, 10.0, 41, 10.0, (12, 27, 4.0)));
        let bounds = Aabb2::from_points([Point2::ZERO, Point2::new(1.0, 1.0)]).unwrap();
        let tolerance = SamplingTolerance::new(0.035, 0.1).unwrap();

        let (density, needs, allowed) = with_needs(&surface, bounds, &tolerance);

        let mut forest = Forest::new(&surface, &density, &needs, allowed).unwrap();

        forest.refined().unwrap();

        let points = forest.points();

        assert_eq!(points, *density.refined());

        for point in &points {
            let touching: Vec<u32> = forest
                .leaves()
                .filter(|rect| {
                    (rect.x0..=rect.x1()).contains(&point.x)
                        && (rect.y0..=rect.y1()).contains(&point.y)
                })
                .map(|rect| rect.side)
                .collect();

            assert_eq!(touching.iter().min(), Some(&point.reach));
            assert!(point.reach < FINE);
        }
    }
}
