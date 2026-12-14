use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    f64::consts::{PI, TAU},
};

use caditor_geometry::{Maths, Plane, Point2, Point3, Vector3};

use super::{
    Fit, Layout, Region, area_vector,
    cylinder_fit::{
        CylinderFit, TangentLine, axis_of_normals, circle_within, fit_cylinder, refined,
    },
    edge_users, half_edges, point,
};
use crate::{
    interrupt::{self, Interrupted},
    sense::Sense,
};

const FIT_FRACTION: f64 = 1e-3;
const MAX_FIT_TOLERANCE: f64 = 0.05;
const FACET_TURN_COSINE: f64 = 0.861_629_160_441_526;
const TILT_SINE: f64 = 0.087_155_742_747_658_17;
const RIM_COSINE: f64 = 0.996_194_698_091_745_5;
const MIN_SPAN: f64 = PI / 3.0;
const MAX_UNDETERMINED: usize = 8;
const REFIT_BELOW: usize = 16;
const PERPENDICULAR_SLACK: f64 = 1e-12;
const TANGENT_SLACK: f64 = 1e-9;
const MEMBER: usize = usize::MAX;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Round {
    pub frame: Plane,
    pub radius: f64,
    pub sense: Sense,
    pub seam: Option<[usize; 2]>,
}

pub(super) struct Rounded {
    pub layout: Layout,
    pub unbuilt: usize,
}

pub(super) fn fit_tolerance(positions: &[Point3], triangles: &[[usize; 3]], noise: f64) -> f64 {
    let mut lengths: Vec<f64> = edge_users(triangles)
        .keys()
        .map(|(a, b)| point(positions, *a).distance(point(positions, *b)))
        .collect();

    let middle = lengths.len() / 2;
    let median = if lengths.is_empty() {
        0.0
    } else {
        *lengths.select_nth_unstable_by(middle, f64::total_cmp).1
    };

    (median * FIT_FRACTION).min(MAX_FIT_TOLERANCE).max(noise)
}

struct Graph {
    neighbours: Vec<BTreeSet<usize>>,
    corners: Vec<Vec<usize>>,
    normals: Vec<Vector3>,
    areas: Vec<f64>,
}

struct Context<'a> {
    positions: &'a [Point3],
    triangles: &'a [[usize; 3]],
    layout: &'a Layout,
    graph: Graph,
    owner: BTreeMap<(usize, usize), usize>,
    incident: BTreeMap<usize, Vec<usize>>,
    tolerance: f64,
}

impl Context<'_> {
    fn region_at(&self, triangle: usize) -> usize {
        self.layout
            .region_of
            .get(triangle)
            .copied()
            .unwrap_or(usize::MAX)
    }

    fn normal(&self, region: usize) -> Vector3 {
        self.graph
            .normals
            .get(region)
            .copied()
            .unwrap_or(Vector3::ZERO)
    }

    fn corners(&self, region: usize) -> &[usize] {
        self.graph.corners.get(region).map_or(&[], Vec::as_slice)
    }

    fn corner_points(&self, region: usize) -> Vec<Point3> {
        self.corners(region)
            .iter()
            .map(|corner| point(self.positions, *corner))
            .collect()
    }

    fn plane(&self, region: usize) -> Option<(Vector3, f64)> {
        match self.layout.regions.get(region)?.fit {
            Fit::Plane { normal, offset } => Some((normal, offset)),
            Fit::Cylinder(_) => None,
        }
    }
}

struct Grown {
    members: Vec<usize>,
    fit: CylinderFit,
}

struct Corner {
    vertex: usize,
    rim: usize,
    line: usize,
}

enum Boundary {
    Ring {
        loops: [(Vec<usize>, usize); 2],
    },
    Patch {
        corners: Vec<Corner>,
        vertices: Vec<usize>,
    },
}

struct Shape {
    members: Vec<usize>,
    fit: CylinderFit,
    rims: BTreeSet<usize>,
    lines: BTreeSet<usize>,
    boundary: Boundary,
    sense: Sense,
    points: Vec<Point3>,
}

pub(super) fn rounded(
    positions: &[Point3],
    triangles: &[[usize; 3]],
    planar: Layout,
    rejected: &BTreeSet<usize>,
    tolerance: f64,
) -> Result<Rounded, Interrupted> {
    let graph = graph(positions, triangles, &planar);
    let mut owner = BTreeMap::new();
    let mut incident: BTreeMap<usize, Vec<usize>> = BTreeMap::new();

    for (index, triangle) in triangles.iter().enumerate() {
        for edge in half_edges(*triangle) {
            owner.insert(edge, index);
        }
        for corner in triangle {
            incident.entry(*corner).or_default().push(index);
        }
    }

    let context = Context {
        positions,
        triangles,
        layout: &planar,
        graph,
        owner,
        incident,
        tolerance,
    };
    let grown = recognised(&context, rejected)?;

    if grown.is_empty() {
        return Ok(Rounded {
            layout: planar,
            unbuilt: 0,
        });
    }

    let mut taken = vec![None; planar.regions.len()];

    for (index, found) in grown.iter().enumerate() {
        for member in &found.members {
            if let Some(slot) = taken.get_mut(*member) {
                *slot = Some(index);
            }
        }
    }

    let shapes: Vec<Shape> = grown
        .into_iter()
        .filter_map(|found| shape(&context, found, &taken))
        .collect();
    let classified_away = taken.iter().flatten().collect::<BTreeSet<_>>().len() - shapes.len();
    let planned = plan(&context, shapes);

    let unbuilt = classified_away + planned.refused;
    let layout = relaid(&context, planned);

    Ok(Rounded { layout, unbuilt })
}

fn graph(positions: &[Point3], triangles: &[[usize; 3]], layout: &Layout) -> Graph {
    let count = layout.regions.len();
    let mut neighbours = vec![BTreeSet::new(); count];
    let region_at = |triangle: usize| {
        layout
            .region_of
            .get(triangle)
            .copied()
            .unwrap_or(usize::MAX)
    };

    for sharing in edge_users(triangles).values() {
        if let [first, second] = sharing.as_slice() {
            let (a, b) = (region_at(*first), region_at(*second));
            if a != b {
                if let Some(set) = neighbours.get_mut(a) {
                    set.insert(b);
                }
                if let Some(set) = neighbours.get_mut(b) {
                    set.insert(a);
                }
            }
        }
    }

    let corners = layout
        .regions
        .iter()
        .map(|region| {
            region
                .triangles
                .iter()
                .filter_map(|triangle| triangles.get(*triangle))
                .flatten()
                .copied()
                .collect::<BTreeSet<usize>>()
                .into_iter()
                .collect()
        })
        .collect();
    let normals = layout
        .regions
        .iter()
        .map(|region| match region.fit {
            Fit::Plane { normal, .. } => normal,
            Fit::Cylinder(_) => Vector3::ZERO,
        })
        .collect();
    let areas = layout
        .regions
        .iter()
        .map(|region| {
            region
                .triangles
                .iter()
                .filter_map(|triangle| triangles.get(*triangle))
                .map(|triangle| 0.5 * area_vector(positions, *triangle).length())
                .sum()
        })
        .collect();
    Graph {
        neighbours,
        corners,
        normals,
        areas,
    }
}

fn recognised(context: &Context, rejected: &BTreeSet<usize>) -> Result<Vec<Grown>, Interrupted> {
    let count = context.layout.regions.len();
    let blocked: Vec<bool> = context
        .layout
        .regions
        .iter()
        .map(|region| {
            region
                .triangles
                .iter()
                .any(|triangle| rejected.contains(triangle))
        })
        .collect();
    let mut claimed = vec![false; count];
    let mut found = Vec::new();

    for seed in 0..count {
        let free = |region: usize| {
            !claimed.get(region).copied().unwrap_or(true)
                && !blocked.get(region).copied().unwrap_or(true)
        };

        if !free(seed) {
            continue;
        }
        interrupt::check()?;

        if let Some(grown) = grow(context, seed, &free)? {
            for member in &grown.members {
                if let Some(slot) = claimed.get_mut(*member) {
                    *slot = true;
                }
            }
            found.push(grown);
        }
    }
    Ok(found)
}

fn upright(normal: Vector3, axis: Vector3) -> bool {
    normal.dot(axis).abs() <= TILT_SINE
}

fn grow(
    context: &Context,
    seed: usize,
    free: &dyn Fn(usize) -> bool,
) -> Result<Option<Grown>, Interrupted> {
    let tolerance = context.tolerance;
    let mut members = vec![seed];
    let mut joined = BTreeSet::from([seed]);
    let mut vertices: BTreeSet<usize> = context.corners(seed).iter().copied().collect();
    let mut points = context.corner_points(seed);
    let mut fit: Option<CylinderFit> = None;
    let mut fitted_members = 0usize;
    let mut refused = BTreeSet::new();
    let neighbours = |region: usize| {
        context
            .graph
            .neighbours
            .get(region)
            .into_iter()
            .flatten()
            .map(move |other| (region, *other))
    };
    let mut frontier: VecDeque<(usize, usize)> = neighbours(seed).collect();

    while let Some((from, candidate)) = frontier.pop_front() {
        if joined.contains(&candidate) || refused.contains(&candidate) || !free(candidate) {
            continue;
        }
        interrupt::check()?;

        let normal = context.normal(candidate);

        if context.normal(from).dot(normal) < FACET_TURN_COSINE {
            continue;
        }

        let added: Vec<Point3> = context
            .corners(candidate)
            .iter()
            .filter(|corner| !vertices.contains(corner))
            .map(|corner| point(context.positions, *corner))
            .collect();
        let mut all = points.clone();

        all.extend(added.iter().copied());

        let members_upright = |axis: Vector3| {
            members
                .iter()
                .chain([&candidate])
                .all(|member| upright(context.normal(*member), axis))
        };
        let accepted = match fit {
            None => {
                let weighted: Vec<(Vector3, f64)> = members
                    .iter()
                    .chain([&candidate])
                    .map(|member| {
                        (
                            context.normal(*member),
                            context.graph.areas.get(*member).copied().unwrap_or(0.0),
                        )
                    })
                    .collect();
                match axis_of_normals(&weighted) {
                    Some(axis) => {
                        let tried = fit_cylinder(&all, axis).filter(|fitted| {
                            fitted.holds(&all, tolerance) && members_upright(fitted.axis)
                        });

                        if tried.is_some() {
                            fit = tried;
                            fitted_members = members.len() + 1;
                        }
                        tried.is_some()
                    }
                    None => members.len() < MAX_UNDETERMINED,
                }
            }
            Some(current) if members.len() < REFIT_BELOW => {
                let tried = refined(&all, current)
                    .filter(|fitted| fitted.holds(&all, tolerance) && members_upright(fitted.axis));

                if tried.is_some() {
                    fit = tried;
                    fitted_members = members.len() + 1;
                }
                tried.is_some()
            }
            Some(current) => current.holds(&added, tolerance) && upright(normal, current.axis),
        };

        if !accepted {
            refused.insert(candidate);
            continue;
        }
        members.push(candidate);
        joined.insert(candidate);
        vertices.extend(context.corners(candidate).iter().copied());
        points = all;
        frontier.extend(neighbours(candidate));

        if let Some(current) = fit
            && members.len() >= REFIT_BELOW
            && members.len() * 4 >= fitted_members * 5
        {
            fit = refined(&points, current);
            fitted_members = members.len();
        }
    }

    let Some(fit) = fit.and_then(|fit| refined(&points, fit)) else {
        return Ok(None);
    };
    let whole = members.len() >= 2
        && fit.holds(&points, tolerance)
        && members
            .iter()
            .all(|member| upright(context.normal(*member), fit.axis))
        && span(&points, &fit) >= MIN_SPAN;

    Ok(whole.then_some(Grown { members, fit }))
}

fn angles(points: &[Point3], fit: &CylinderFit) -> Option<Vec<f64>> {
    let frame = Plane::new(fit.origin, fit.axis)?;
    Some(
        points
            .iter()
            .map(|point| {
                let local = frame.to_local(*point);
                local.y.atan2_libm(local.x)
            })
            .collect(),
    )
}

fn largest_gap(mut angles: Vec<f64>) -> Option<(f64, f64)> {
    angles.sort_by(f64::total_cmp);

    let first = *angles.first()?;
    let last = *angles.last()?;

    let wrap = (first + TAU - last, last);

    Some(
        angles
            .windows(2)
            .filter_map(|pair| match pair {
                [a, b] => Some((b - a, *a)),
                _ => None,
            })
            .fold(wrap, |best, gap| if gap.0 > best.0 { gap } else { best }),
    )
}

fn span(points: &[Point3], fit: &CylinderFit) -> f64 {
    angles(points, fit)
        .and_then(largest_gap)
        .map_or(0.0, |(gap, _)| TAU - gap)
}

pub(super) fn wrapped(angle: f64) -> f64 {
    (angle + PI).rem_euclid(TAU) - PI
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Rim,
    Line,
}

fn shape(context: &Context, grown: Grown, taken: &[Option<usize>]) -> Option<Shape> {
    let own = taken.get(*grown.members.first()?).copied().flatten();
    let members: BTreeSet<usize> = grown.members.iter().copied().collect();
    let inside = |triangle: usize| members.contains(&context.region_at(triangle));
    let member_triangles: Vec<usize> = grown
        .members
        .iter()
        .filter_map(|member| context.layout.regions.get(*member))
        .flat_map(|region| region.triangles.iter().copied())
        .collect();
    let mut next: BTreeMap<usize, (usize, usize)> = BTreeMap::new();

    for triangle in &member_triangles {
        for (from, to) in half_edges(*context.triangles.get(*triangle)?) {
            let twin = *context.owner.get(&(to, from))?;

            if inside(twin) {
                continue;
            }

            let neighbour = context.region_at(twin);

            if taken
                .get(neighbour)
                .copied()
                .flatten()
                .is_some_and(|other| Some(other) != own)
            {
                return None;
            }
            if next.insert(from, (to, neighbour)).is_some() {
                return None;
            }
        }
    }

    let mut loops: Vec<Vec<(usize, usize)>> = Vec::new();
    let mut unused: BTreeSet<usize> = next.keys().copied().collect();

    while let Some(start) = unused.pop_first() {
        let mut boundary = Vec::new();
        let mut at = start;

        loop {
            let (to, neighbour) = *next.get(&at)?;

            boundary.push((at, neighbour));
            if to == start {
                break;
            }
            if !unused.remove(&to) {
                return None;
            }
            at = to;
        }
        loops.push(boundary);
    }

    let fit = grown.fit;
    let kind = |region: usize| {
        if !context
            .layout
            .regions
            .get(region)
            .is_some_and(Region::merged)
        {
            return None;
        }

        let along = context.normal(region).dot(fit.axis).abs();
        if along >= RIM_COSINE {
            Some(Kind::Rim)
        } else if along <= TILT_SINE {
            Some(Kind::Line)
        } else {
            None
        }
    };
    let touching = |vertex: usize| -> BTreeSet<usize> {
        context
            .incident
            .get(&vertex)
            .into_iter()
            .flatten()
            .map(|triangle| {
                if inside(*triangle) {
                    MEMBER
                } else {
                    context.region_at(*triangle)
                }
            })
            .collect()
    };
    let winding = |boundary: &[(usize, usize)]| -> Option<i64> {
        let points: Vec<Point3> = boundary
            .iter()
            .map(|(vertex, _)| point(context.positions, *vertex))
            .collect();
        let turned = angles(&points, &fit)?;
        let total: f64 = turned
            .iter()
            .zip(turned.iter().cycle().skip(1))
            .map(|(a, b)| wrapped(b - a))
            .sum();
        Some((total / TAU).round() as i64)
    };

    let mut rims = BTreeSet::new();
    let mut lines = BTreeSet::new();

    let boundary = match loops.as_slice() {
        [first, second] => {
            let mut ring = Vec::with_capacity(2);

            for boundary in [first, second] {
                let (_, neighbour) = *boundary.first()?;

                if winding(boundary)?.abs() != 1
                    || kind(neighbour)? != Kind::Rim
                    || boundary.iter().any(|(vertex, around)| {
                        *around != neighbour
                            || touching(*vertex) != BTreeSet::from([MEMBER, neighbour])
                    })
                {
                    return None;
                }
                rims.insert(neighbour);
                ring.push((
                    boundary.iter().map(|(vertex, _)| *vertex).collect(),
                    neighbour,
                ));
            }

            let [first, second] = <[(Vec<usize>, usize); 2]>::try_from(ring).ok()?;

            if first.1 == second.1 {
                return None;
            }
            Boundary::Ring {
                loops: [first, second],
            }
        }
        [single] => {
            if winding(single)? != 0 {
                return None;
            }

            let start = (0..single.len()).find(|index| {
                let previous = (index + single.len() - 1) % single.len();
                single.get(*index).map(|edge| edge.1) != single.get(previous).map(|edge| edge.1)
            })?;
            let rotated: Vec<(usize, usize)> = single
                .iter()
                .cycle()
                .skip(start)
                .take(single.len())
                .copied()
                .collect();
            let mut chains: Vec<(usize, Vec<usize>)> = Vec::new();

            for (vertex, neighbour) in &rotated {
                match chains.last_mut() {
                    Some((current, chain)) if current == neighbour => chain.push(*vertex),
                    _ => chains.push((*neighbour, vec![*vertex])),
                }
            }

            let count = chains.len();
            let mut corners = Vec::with_capacity(count);

            for (index, (neighbour, chain)) in chains.iter().enumerate() {
                let (previous, _) = chains.get((index + count - 1) % count)?;
                let (following, following_chain) = chains.get((index + 1) % count)?;
                let class = kind(*neighbour)?;

                if kind(*previous)? == class || kind(*following)? == class {
                    return None;
                }

                let (first, rest) = chain.split_first()?;

                if touching(*first) != BTreeSet::from([MEMBER, *previous, *neighbour])
                    || rest
                        .iter()
                        .any(|vertex| touching(*vertex) != BTreeSet::from([MEMBER, *neighbour]))
                {
                    return None;
                }
                match class {
                    Kind::Rim => {
                        rims.insert(*neighbour);
                        corners.push(Corner {
                            vertex: *first,
                            rim: *neighbour,
                            line: *previous,
                        });
                    }
                    Kind::Line => {
                        lines.insert(*neighbour);
                        corners.push(Corner {
                            vertex: *first,
                            rim: *previous,
                            line: *neighbour,
                        });

                        let end = following_chain.first()?;
                        let along: Vec<Point3> = chain
                            .iter()
                            .chain([end])
                            .map(|vertex| fit.radial(point(context.positions, *vertex)))
                            .collect();
                        let reference = *along.first()?;

                        if along
                            .iter()
                            .any(|radial| radial.distance(reference) > 2.0 * context.tolerance)
                        {
                            return None;
                        }
                    }
                }
            }
            Boundary::Patch {
                corners,
                vertices: rotated.iter().map(|(vertex, _)| *vertex).collect(),
            }
        }
        _ => return None,
    };

    if !rims.is_disjoint(&lines) {
        return None;
    }

    let outward: f64 = member_triangles
        .iter()
        .filter_map(|triangle| context.triangles.get(*triangle))
        .map(|triangle| {
            let centroid = triangle
                .iter()
                .map(|corner| point(context.positions, *corner))
                .sum::<Point3>()
                / 3.0;
            area_vector(context.positions, *triangle).dot(fit.radial(centroid))
        })
        .sum();
    let points: Vec<Point3> = grown
        .members
        .iter()
        .flat_map(|member| context.corner_points(*member))
        .collect();

    Some(Shape {
        members: grown.members,
        fit,
        rims,
        lines,
        boundary,
        sense: if outward > 0.0 {
            Sense::Same
        } else {
            Sense::Reversed
        },
        points,
    })
}

struct Planned {
    planes: Vec<Option<(Vector3, f64)>>,
    rounds: Vec<(Vec<usize>, Round)>,
    placed: BTreeMap<usize, Point3>,
    seams: BTreeSet<usize>,
    refused: usize,
}

struct Groups {
    parent: Vec<usize>,
}

impl Groups {
    fn root(&mut self, node: usize) -> usize {
        let mut at = node;

        while let Some(&up) = self.parent.get(at) {
            if up == at {
                break;
            }
            at = up;
        }
        if let Some(slot) = self.parent.get_mut(node) {
            *slot = at;
        }
        at
    }

    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.root(a), self.root(b));
        if let Some(slot) = self.parent.get_mut(a) {
            *slot = b;
        }
    }
}

fn plane_within(context: &Context, region: usize, normal: Vector3) -> Option<(Vector3, f64)> {
    let corners = context.corner_points(region);
    let offset = corners
        .iter()
        .map(|corner| normal.dot(*corner))
        .sum::<f64>()
        / corners.len().max(1) as f64;

    corners
        .iter()
        .all(|corner| (normal.dot(*corner) - offset).abs() <= context.tolerance)
        .then_some((normal, offset))
}

fn plan(context: &Context, shapes: Vec<Shape>) -> Planned {
    let regions = context.layout.regions.len();
    let mut planes: Vec<Option<(Vector3, f64)>> =
        (0..regions).map(|region| context.plane(region)).collect();
    let mut alive = vec![true; shapes.len()];
    let mut directions = vec![Vector3::ZERO; shapes.len()];
    let mut groups = Groups {
        parent: (0..regions + shapes.len()).collect(),
    };

    for (index, shape) in shapes.iter().enumerate() {
        for rim in &shape.rims {
            groups.join(*rim, regions + index);
        }
    }

    let mut members: BTreeMap<usize, (Vec<usize>, Vec<usize>)> = BTreeMap::new();

    for (index, shape) in shapes.iter().enumerate() {
        let root = groups.root(regions + index);
        let entry = members.entry(root).or_default();

        entry.1.push(index);
        for rim in &shape.rims {
            if !entry.0.contains(rim) {
                entry.0.push(*rim);
            }
        }
    }

    let mut fixed_normals: BTreeSet<usize> = BTreeSet::new();

    for (rims, indices) in members.values() {
        let Some(reference) = indices.first().and_then(|index| shapes.get(*index)) else {
            continue;
        };
        let summed: Vector3 = rims
            .iter()
            .map(|rim| {
                let normal = context.normal(*rim);
                let area = context.graph.areas.get(*rim).copied().unwrap_or(0.0);
                normal * normal.dot(reference.fit.axis).signum() * area
            })
            .sum();
        let adjusted: Option<Vec<(usize, (Vector3, f64))>> = summed.try_normalize().and_then(|d| {
            rims.iter()
                .map(|rim| {
                    let normal = d * context.normal(*rim).dot(d).signum();
                    plane_within(context, *rim, normal).map(|plane| (*rim, plane))
                })
                .collect()
        });

        match (adjusted, summed.try_normalize()) {
            (Some(adjusted), Some(direction)) => {
                for (rim, plane) in adjusted {
                    if let Some(slot) = planes.get_mut(rim) {
                        *slot = Some(plane);
                    }
                    fixed_normals.insert(rim);
                }
                for index in indices {
                    if let Some(slot) = directions.get_mut(*index) {
                        *slot = direction;
                    }
                }
            }
            _ => {
                for index in indices {
                    if let Some(slot) = alive.get_mut(*index) {
                        *slot = false;
                    }
                }
            }
        }
    }

    for (index, shape) in shapes.iter().enumerate() {
        let direction = directions.get(index).copied().unwrap_or(Vector3::ZERO);

        for line in &shape.lines {
            if !alive.get(index).copied().unwrap_or(false) {
                break;
            }

            let current = planes.get(*line).copied().flatten();
            let kept = if fixed_normals.contains(line) {
                current.filter(|(normal, _)| normal.dot(direction).abs() <= PERPENDICULAR_SLACK)
            } else {
                current
                    .and_then(|(normal, _)| {
                        (normal - direction * normal.dot(direction)).try_normalize()
                    })
                    .and_then(|normal| plane_within(context, *line, normal))
            };

            match kept {
                Some(plane) => {
                    if let Some(slot) = planes.get_mut(*line) {
                        *slot = Some(plane);
                    }
                    fixed_normals.insert(*line);
                }
                None => {
                    if let Some(slot) = alive.get_mut(index) {
                        *slot = false;
                    }
                }
            }
        }
    }

    let mut tangent_fixed: BTreeSet<usize> = BTreeSet::new();
    let mut rounds = Vec::new();
    let mut placed = BTreeMap::new();
    let mut seams = BTreeSet::new();

    for (index, shape) in shapes.iter().enumerate() {
        if !alive.get(index).copied().unwrap_or(false) {
            continue;
        }

        let direction = directions.get(index).copied().unwrap_or(Vector3::ZERO);
        let built = settled(context, shape, direction, &mut planes, &mut tangent_fixed)
            .and_then(|fit| placement(context, shape, fit, &planes, &tangent_fixed));

        match built {
            Some((round, vertices)) => {
                if let Some([first, second]) = round.seam {
                    seams.insert(first);
                    seams.insert(second);
                }
                placed.extend(vertices);
                rounds.push((shape.members.clone(), round));
            }
            None => {
                if let Some(slot) = alive.get_mut(index) {
                    *slot = false;
                }
            }
        }
    }

    Planned {
        planes,
        refused: alive.iter().filter(|alive| !**alive).count(),
        rounds,
        placed,
        seams,
    }
}

fn settled(
    context: &Context,
    shape: &Shape,
    direction: Vector3,
    planes: &mut [Option<(Vector3, f64)>],
    tangent_fixed: &mut BTreeSet<usize>,
) -> Option<CylinderFit> {
    let tolerance = context.tolerance;
    let frame = Plane::new(shape.fit.origin, direction)?;
    let flat: Vec<Point2> = shape
        .points
        .iter()
        .map(|point| frame.to_local(*point))
        .collect();

    let (center, radius) = circle_within(
        &flat,
        &[],
        (frame.to_local(shape.fit.origin), shape.fit.radius),
    )?;
    let mut tangents = Vec::new();
    let mut to_fix = Vec::new();

    for line in &shape.lines {
        let (normal, offset) = planes.get(*line).copied().flatten()?;
        let across = Point2::new(normal.dot(frame.x_axis()), normal.dot(frame.y_axis()));

        let reach = offset - normal.dot(frame.origin());
        let apart = reach - across.dot(center);

        if (apart.abs() - radius).abs() > tolerance {
            continue;
        }
        if tangent_fixed.contains(line) {
            tangents.push(TangentLine {
                normal: across,
                side: apart.signum(),
                offset: reach,
            });
        } else {
            to_fix.push((*line, normal, apart.signum()));
        }
    }

    let (center, radius) = circle_within(&flat, &tangents, (center, radius))?;

    if flat
        .iter()
        .any(|point| ((*point - center).length() - radius).abs() > tolerance)
    {
        return None;
    }

    let origin = frame.to_world(center);
    let mut fixes = Vec::with_capacity(to_fix.len());

    for (line, normal, side) in to_fix {
        let offset = normal.dot(origin) + side * radius;
        let corners = context.corner_points(line);

        if corners
            .iter()
            .any(|corner| (normal.dot(*corner) - offset).abs() > tolerance)
        {
            return None;
        }
        fixes.push((line, (normal, offset)));
    }
    for (line, plane) in fixes {
        if let Some(slot) = planes.get_mut(line) {
            *slot = Some(plane);
        }
        tangent_fixed.insert(line);
    }
    Some(CylinderFit {
        origin,
        axis: frame.normal(),
        radius,
    })
}

fn height(planes: &[Option<(Vector3, f64)>], rim: usize, fit: &CylinderFit) -> Option<f64> {
    let (normal, offset) = planes.get(rim).copied().flatten()?;
    let along = normal.dot(fit.axis);

    (along.abs() > 0.5).then(|| (offset - normal.dot(fit.origin)) / along)
}

fn placement(
    context: &Context,
    shape: &Shape,
    fit: CylinderFit,
    planes: &[Option<(Vector3, f64)>],
    tangent_fixed: &BTreeSet<usize>,
) -> Option<(Round, Vec<(usize, Point3)>)> {
    let mut placed = Vec::new();

    let (frame, seam) = match &shape.boundary {
        Boundary::Ring { loops } => {
            let [(first, first_rim), (second, second_rim)] = loops;
            let start = *first.iter().min()?;
            let x = fit.radial(point(context.positions, start));
            let frame = Plane::with_x_axis(fit.origin, fit.axis, x)?;
            let x = frame.x_axis();

            let end = *second.iter().max_by(|a, b| {
                let along = |vertex: usize| {
                    fit.radial(point(context.positions, vertex))
                        .normalize_or_zero()
                        .dot(x)
                };
                along(**a).total_cmp(&along(**b))
            })?;

            for (vertex, rim) in [(start, *first_rim), (end, *second_rim)] {
                let up = height(planes, rim, &fit)?;

                placed.push((vertex, fit.origin + fit.axis * up + x * fit.radius));
            }
            (frame, Some([start, end]))
        }
        Boundary::Patch { corners, vertices } => {
            let points: Vec<Point3> = vertices
                .iter()
                .map(|vertex| point(context.positions, *vertex))
                .collect();
            let (gap, after) = largest_gap(angles(&points, &fit)?)?;

            let middle = after + 0.5 * gap + PI;
            let rough = Plane::new(fit.origin, fit.axis)?;

            let x = rough.x_axis() * middle.cos_libm() + rough.y_axis() * middle.sin_libm();
            let frame = Plane::with_x_axis(fit.origin, fit.axis, x)?;

            for corner in corners {
                let (normal, offset) = planes.get(corner.line).copied().flatten()?;
                let across = Point2::new(normal.dot(frame.x_axis()), normal.dot(frame.y_axis()));

                let reach = offset - normal.dot(fit.origin);
                let ratio = reach / (fit.radius * across.length());

                if !ratio.is_finite()
                    || (!tangent_fixed.contains(&corner.line) && ratio.abs() > 1.0)
                    || ratio.abs() > 1.0 + TANGENT_SLACK
                {
                    return None;
                }

                let toward = across.y.atan2_libm(across.x);
                let opening = ratio.clamp(-1.0, 1.0).acos_libm();
                let seen = frame.to_local(point(context.positions, corner.vertex));
                let near = seen.y.atan2_libm(seen.x);

                let angle = [toward - opening, toward + opening]
                    .into_iter()
                    .min_by(|a, b| wrapped(a - near).abs().total_cmp(&wrapped(b - near).abs()))?;
                let up = height(planes, corner.rim, &fit)?;
                let (sin, cos) = angle.sin_cos_libm();

                placed.push((
                    corner.vertex,
                    fit.origin
                        + fit.axis * up
                        + (frame.x_axis() * cos + frame.y_axis() * sin) * fit.radius,
                ));
            }
            (frame, None)
        }
    };

    Some((
        Round {
            frame,
            radius: fit.radius,
            sense: shape.sense,
            seam,
        },
        placed,
    ))
}

fn relaid(context: &Context, planned: Planned) -> Layout {
    let mut absorbed = vec![false; context.layout.regions.len()];

    for (members, _) in &planned.rounds {
        for member in members {
            if let Some(slot) = absorbed.get_mut(*member) {
                *slot = true;
            }
        }
    }

    let mut regions: Vec<Region> = Vec::with_capacity(context.layout.regions.len());

    for (index, region) in context.layout.regions.iter().enumerate() {
        if absorbed.get(index).copied().unwrap_or(false) {
            continue;
        }

        let fit = match planned.planes.get(index).copied().flatten() {
            Some((normal, offset)) => Fit::Plane { normal, offset },
            None => region.fit,
        };

        regions.push(Region {
            triangles: region.triangles.clone(),
            fit,
        });
    }
    for (members, round) in &planned.rounds {
        regions.push(Region {
            triangles: members
                .iter()
                .filter_map(|member| context.layout.regions.get(*member))
                .flat_map(|region| region.triangles.iter().copied())
                .collect(),
            fit: Fit::Cylinder(*round),
        });
    }

    let mut region_of = vec![usize::MAX; context.layout.region_of.len()];

    for (index, region) in regions.iter().enumerate() {
        for triangle in &region.triangles {
            if let Some(slot) = region_of.get_mut(*triangle) {
                *slot = index;
            }
        }
    }
    Layout {
        region_of,
        regions,
        placed: planned.placed,
        seams: planned.seams,
    }
}
