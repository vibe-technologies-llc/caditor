use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    f64::consts::{FRAC_PI_2, PI, TAU},
};

use caditor_geometry::{Maths, Plane, Point2, Point3, Vector3};

use super::{
    Fit, Layout, Region, area_vector, edge_users, half_edges,
    meridian::{Meridian, meet},
    planar_fit, point,
    round_fit::{
        Bounds, Coaxial, FacetLine, Form, Held, RoundFit, Tangency, TangentLine, Touching, Toward,
        axis_of_lines, axis_of_normals, circle_within, coaxial_within, cone_axis_of_normals,
        fit_round, fit_sphere, fit_torus, off_one_circle, plane_normal, refined,
    },
};
use crate::{
    curve::Circle,
    error::GeometryError,
    interrupt::{self, Interrupted},
    intersect::solve_dense,
    interval::Interval,
    sense::Sense,
    surface::{Cone, Cylinder, Sphere, Surface, Torus},
    tolerance::LINEAR_RESOLUTION,
};

const FIT_FRACTION: f64 = 1e-3;
const MAX_FIT_TOLERANCE: f64 = 0.05;
const FACET_TURN_COSINE: f64 = 0.861_629_160_441_526;
const TILT_SINE: f64 = 0.087_155_742_747_658_17;
const RIM_COSINE: f64 = 0.996_194_698_091_745_5;
const MIN_SPAN: f64 = PI / 3.0;
const MAX_UNDETERMINED: usize = 8;
const REFIT_BELOW: usize = 16;
const PATIENT_BELOW: usize = 64;
const PERPENDICULAR_SLACK: f64 = 1e-12;
const TANGENT_SLACK: f64 = 1e-9;
const EDGE_SLACK: f64 = 2.0;
const STEEPEST_SINE: f64 = 0.984_807_753_012_208;
const MIN_ARC_MEMBERS: usize = 4;
const MIN_ARC_REGIONS: usize = 12;
const PLANE_AXES: usize = 2;
const ARC_ATTEMPT_EVERY: usize = 2;
const MIN_NORMAL_SCATTER: f64 = 4.0 * FIT_FRACTION;
const BALL_REACH: f64 = 0.1 * LINEAR_RESOLUTION;
const COAXIAL_COSINE: f64 = 1.0 - 1e-12;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Seam {
    Rims([usize; 2]),
    Pole { rim: usize, pole: Point3 },
    Poles([Point3; 2]),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Round {
    pub frame: Plane,
    pub radius: f64,
    pub slope: f64,
    pub tube: f64,
    pub sweep: f64,
    pub form: Form,
    pub sense: Sense,
    pub seam: Option<Seam>,
}

impl Round {
    pub fn fit(&self) -> RoundFit {
        RoundFit {
            origin: self.frame.origin(),
            axis: self.frame.normal(),
            radius: self.radius,
            slope: self.slope,
            tube: self.tube,
        }
    }

    pub fn surface(&self) -> Result<Surface, GeometryError> {
        match self.form {
            Form::Cylinder => Cylinder::new(self.frame, self.radius).map(Surface::from),

            Form::Cone => {
                Cone::new(self.frame, self.radius, self.slope.atan_libm()).map(Surface::from)
            }

            Form::Torus => Torus::new(self.frame, self.radius, self.tube).map(Surface::from),
            Form::Sphere => Sphere::new(self.frame, self.tube).map(Surface::from),
        }
    }

    pub fn meridian_arc(&self, from: Point3) -> Option<(Circle, Interval)> {
        let axis = self.frame.normal();
        let x = self.frame.x_axis();
        let rising = if self.sweep >= 0.0 { axis } else { -axis };
        let center = self.frame.origin() + x * self.radius;

        let frame = Plane::from_frame(center, x.cross(rising), x)?;
        let local = frame.to_local(from);
        let start = local.y.atan2_libm(local.x);

        Some((
            Circle::new(frame, self.tube).ok()?,
            Interval::new(start, start + self.sweep.abs())?,
        ))
    }
}

fn local_meridian(fit: &RoundFit, point: Point3) -> Point2 {
    Point2::new(fit.radial(point).length(), fit.height(point))
}

pub(super) fn meet_circle(
    first: &RoundFit,
    second: &RoundFit,
    near: Point3,
) -> Option<(Point3, f64)> {
    let frame = Plane::new(first.origin, first.axis)?;

    let met = meet(
        first.meridian(&frame),
        second.meridian(&frame),
        local_meridian(first, near),
    )?;

    Some((first.origin + first.axis * met.y, met.x))
}

pub(super) fn plane_circle(
    fit: &RoundFit,
    (normal, offset): (Vector3, f64),
    near: Point3,
) -> Option<(Point3, f64)> {
    let along = normal.dot(fit.axis);

    if along.abs() <= 0.5 {
        return None;
    }

    let up = (offset - normal.dot(fit.origin)) / along;

    if !fit.is_arc() {
        return Some((fit.origin + fit.axis * up, fit.radius_at(up)));
    }

    let met = meet(
        Meridian::Arc {
            center: Point2::new(fit.radius, 0.0),
            radius: fit.tube,
        },
        Meridian::Level(up),
        local_meridian(fit, near),
    )?;

    Some((fit.origin + fit.axis * met.y, met.x))
}

fn about(sphere: &RoundFit, axis: Vector3) -> RoundFit {
    RoundFit {
        origin: sphere.origin,
        axis,
        radius: 0.0,
        slope: 0.0,
        tube: sphere.tube,
    }
}

fn crossing(straight: &RoundFit, torus: &RoundFit) -> Option<(Point3, f64)> {
    let mixed = straight.axis.dot(torus.axis);
    let apart = straight.origin - torus.origin;

    let denominator = 1.0 - mixed * mixed;
    let along = (mixed * torus.axis.dot(apart) - straight.axis.dot(apart)) / denominator;

    (along.is_finite() && denominator > PERPENDICULAR_SLACK).then(|| {
        (
            straight.origin + straight.axis * along,
            straight.radius_at(along),
        )
    })
}

pub(super) enum Meeting {
    Line,
    Circle {
        center: Point3,
        normal: Vector3,
        radius: f64,
    },
}

pub(super) fn meeting_circle(
    (first, first_form): (&RoundFit, Form),
    (second, second_form): (&RoundFit, Form),
    near: Point3,
) -> Option<(Point3, Vector3, f64)> {
    if first.axis.dot(second.axis).abs() >= COAXIAL_COSINE {
        return meet_circle(first, second, near)
            .map(|(center, radius)| (center, first.axis, radius));
    }

    let (straight, other, other_form) = match (first_form, second_form) {
        (Form::Sphere, Form::Sphere) => return None,

        (_, Form::Sphere) | (Form::Cylinder | Form::Cone, Form::Torus) => {
            (first, second, second_form)
        }

        (Form::Sphere, _) | (Form::Torus, Form::Cylinder | Form::Cone) => {
            (second, first, first_form)
        }

        _ => return None,
    };

    let (center, radius) = match other_form {
        Form::Sphere => meet_circle(straight, &about(other, straight.axis), near)?,
        _ => crossing(straight, other)?,
    };

    Some((center, straight.axis, radius))
}

pub(super) fn plane_meeting(round: &Round, plane: (Vector3, f64), near: Point3) -> Option<Meeting> {
    let fit = round.fit();
    let tilt = plane.0.dot(fit.axis).abs();
    let circle = |(center, radius): (Point3, f64), normal: Vector3| Meeting::Circle {
        center,
        normal,
        radius,
    };

    match round.form {
        Form::Sphere if tilt < COAXIAL_COSINE => {
            section(&fit, plane).map(|found| circle(found, plane.0))
        }

        Form::Cone
            if apex(&fit).is_some_and(|apex| (plane.0.dot(apex) - plane.1).abs() <= BALL_REACH) =>
        {
            Some(Meeting::Line)
        }

        _ if tilt > 0.5 => plane_circle(&fit, plane, near).map(|found| circle(found, fit.axis)),
        Form::Cylinder | Form::Cone => Some(Meeting::Line),

        Form::Torus => {
            let radial = fit.radial(near).try_normalize()?;

            Some(circle(
                (fit.origin + radial * fit.radius, fit.tube),
                plane.0,
            ))
        }

        Form::Sphere => None,
    }
}

fn circle_distance(point: Point3, (center, radius): (Point3, f64), axis: Vector3) -> f64 {
    let offset = point - center;
    let along = offset.dot(axis);

    let across = (offset - axis * along).length() - radius;

    (along * along + across * across).sqrt()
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
    centroids: Vec<Point3>,
    widths: Vec<f64>,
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

    fn centroid(&self, region: usize) -> Point3 {
        self.graph
            .centroids
            .get(region)
            .copied()
            .unwrap_or(Point3::ZERO)
    }

    fn area(&self, region: usize) -> f64 {
        self.graph.areas.get(region).copied().unwrap_or(0.0)
    }

    fn facet_lines(&self, regions: &[usize]) -> Vec<FacetLine> {
        regions
            .iter()
            .map(|region| FacetLine {
                at: self.centroid(*region),
                normal: self.normal(*region),
                weight: self.area(*region),
            })
            .collect()
    }

    fn outside(&self, members: &[usize]) -> BTreeSet<usize> {
        let inside: BTreeSet<usize> = members.iter().copied().collect();

        members
            .iter()
            .filter_map(|member| self.graph.neighbours.get(*member))
            .flatten()
            .copied()
            .filter(|other| !inside.contains(other))
            .collect()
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
            Fit::Round(_) => None,
        }
    }
}

struct Grown {
    members: Vec<usize>,
    fit: RoundFit,
    form: Form,
    partial: bool,
}

enum Growth {
    Found(Grown),
    Spent(Vec<usize>),
    Nothing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Side {
    Member,
    Region(usize),
    Round(usize),
}

struct Corner {
    vertex: usize,
    rim: Side,
    line: Side,
}

enum Boundary {
    Ring {
        loops: [(Vec<usize>, Side); 2],
    },
    Cap {
        rim: (Vec<usize>, Side),
    },
    Ball,
    Patch {
        corners: Vec<Corner>,
        vertices: Vec<usize>,
    },
    Circles {
        corners: Vec<(usize, [Side; 2])>,
    },
}

#[derive(Clone, Copy)]
struct Known {
    fit: RoundFit,
    form: Form,
    partial: bool,
}

struct Shape {
    grown: usize,
    members: Vec<usize>,
    form: Form,
    fit: RoundFit,
    rims: BTreeSet<usize>,
    lines: BTreeSet<usize>,
    rulings: BTreeSet<usize>,
    joined: BTreeSet<usize>,
    links: BTreeSet<usize>,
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

    let first = Context {
        positions,
        triangles,
        layout: &planar,
        graph,
        owner,
        incident,
        tolerance,
    };
    let mut grown = recognised(&first, rejected)?;

    if grown.is_empty() {
        return Ok(Rounded {
            layout: planar,
            unbuilt: 0,
        });
    }

    let untangled = untangled(&first, &grown);
    let Context {
        graph,
        owner,
        incident,
        ..
    } = first;
    let (planar, graph) = match untangled {
        Some((layout, members)) => {
            for (found, members) in grown.iter_mut().zip(members) {
                found.members = members;
            }

            let graph = self::graph(positions, triangles, &layout);
            (layout, graph)
        }

        None => (planar, graph),
    };

    let context = Context {
        positions,
        triangles,
        layout: &planar,
        graph,
        owner,
        incident,
        tolerance,
    };

    let mut taken = vec![None; planar.regions.len()];

    for (index, found) in grown.iter().enumerate() {
        for member in &found.members {
            if let Some(slot) = taken.get_mut(*member) {
                *slot = Some(index);
            }
        }
    }

    let known: Vec<Known> = grown
        .iter()
        .map(|found| Known {
            fit: found.fit,
            form: found.form,
            partial: found.partial,
        })
        .collect();
    let found = grown.len();
    let mut shapes: Vec<Shape> = grown
        .into_iter()
        .enumerate()
        .filter_map(|(index, found)| shape(&context, index, found, &taken, &known))
        .collect();

    loop {
        let present: BTreeSet<usize> = shapes.iter().map(|shape| shape.grown).collect();
        let before = shapes.len();

        shapes.retain(|shape| shape.joined.is_subset(&present) && shape.links.is_subset(&present));

        if shapes.len() == before {
            break;
        }
    }

    let classified_away = found - shapes.len();
    let planned = plan(&context, shapes);

    let unbuilt = classified_away + planned.refused;
    let layout = relaid(&context, planned);

    Ok(Rounded { layout, unbuilt })
}

fn parting(straight: &Grown, other: &Grown) -> Option<(Vector3, Point3)> {
    if !matches!(straight.form, Form::Cylinder | Form::Cone) {
        return None;
    }

    let fit = &straight.fit;
    let at = match other.form {
        Form::Sphere if other.partial => fit.origin + fit.axis * fit.height(other.fit.origin),

        Form::Torus if fit.axis.dot(other.fit.axis).abs() <= TILT_SINE => {
            crossing(fit, &other.fit)?.0
        }

        Form::Cylinder | Form::Cone | Form::Torus | Form::Sphere => return None,
    };

    Some((fit.axis, at))
}

fn untangled(context: &Context, grown: &[Grown]) -> Option<(Layout, Vec<Vec<usize>>)> {
    let layout = context.layout;
    let mut owners: Vec<Option<usize>> = vec![None; layout.regions.len()];

    for (index, found) in grown.iter().enumerate() {
        for member in &found.members {
            if let Some(slot) = owners.get_mut(*member) {
                *slot = Some(index);
            }
        }
    }

    let owner_of = |triangle: usize| owners.get(context.region_at(triangle)).copied().flatten();
    let mut pairs: BTreeSet<(usize, usize)> = BTreeSet::new();

    for (triangle, corners) in context.triangles.iter().enumerate() {
        let Some(here) = owner_of(triangle) else {
            continue;
        };

        for (from, to) in half_edges(*corners) {
            if let Some(there) = context
                .owner
                .get(&(to, from))
                .and_then(|twin| owner_of(*twin))
                .filter(|there| *there != here)
            {
                pairs.insert((here, there));
            }
        }
    }

    let centroid = |triangle: usize| -> Option<(Point3, Vec<Point3>)> {
        let points: Vec<Point3> = context
            .triangles
            .get(triangle)?
            .iter()
            .map(|corner| point(context.positions, *corner))
            .collect();

        Some((points.iter().copied().sum::<Point3>() / 3.0, points))
    };
    let mut moves: BTreeMap<usize, usize> = BTreeMap::new();

    for (straight, other) in pairs {
        let (Some(first), Some(second)) = (grown.get(straight), grown.get(other)) else {
            continue;
        };

        let Some((normal, at)) = parting(first, second) else {
            continue;
        };

        let side = |member: &usize| normal.dot(context.centroid(*member) - at);
        let own = first.members.iter().map(side).sum::<f64>().signum();

        for (from, to, keeps) in [(first, other, -own), (second, straight, own)] {
            let target = grown.get(to).map(|found| found.fit);

            for member in &from.members {
                for triangle in layout
                    .regions
                    .get(*member)
                    .map_or(&[][..], |region| region.triangles.as_slice())
                {
                    let Some((middle, points)) = centroid(*triangle) else {
                        continue;
                    };

                    if normal.dot(middle - at) * keeps > 0.0
                        && target.is_some_and(|fit| fit.holds(&points, context.tolerance))
                    {
                        moves.insert(*triangle, to);
                    }
                }
            }
        }
    }

    if moves.is_empty() {
        return None;
    }

    let mut regions = layout.regions.clone();
    let mut region_of = layout.region_of.clone();
    let mut members: Vec<Vec<usize>> = grown.iter().map(|found| found.members.clone()).collect();
    let mut emptied = BTreeSet::new();

    for (triangle, to) in &moves {
        let region = context.region_at(*triangle);
        let whole = layout
            .regions
            .get(region)
            .is_some_and(|original| original.triangles.iter().all(|t| moves.get(t) == Some(to)));

        if whole {
            if emptied.insert(region) {
                for list in &mut members {
                    list.retain(|member| *member != region);
                }

                if let Some(list) = members.get_mut(*to) {
                    list.push(region);
                }
            }

            continue;
        }

        let index = regions.len();

        regions.push(Region {
            triangles: vec![*triangle],
            fit: planar_fit(context.positions, context.triangles, &[*triangle]),
        });

        if let Some(slot) = region_of.get_mut(*triangle) {
            *slot = index;
        }

        if let Some(remaining) = regions.get_mut(region) {
            remaining.triangles.retain(|kept| kept != triangle);
        }

        if let Some(list) = members.get_mut(*to) {
            list.push(index);
        }
    }

    for (index, region) in regions.iter_mut().enumerate() {
        if index < layout.regions.len() && !emptied.contains(&index) && !region.triangles.is_empty()
        {
            let changed = layout
                .regions
                .get(index)
                .is_some_and(|original| original.triangles.len() != region.triangles.len());

            if changed {
                region.fit = planar_fit(context.positions, context.triangles, &region.triangles);
            }
        }
    }

    Some((
        Layout {
            region_of,
            regions,
            placed: BTreeMap::new(),
            seams: BTreeSet::new(),
        },
        members,
    ))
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

    let corners: Vec<Vec<usize>> = layout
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
    let centroids: Vec<Point3> = corners
        .iter()
        .map(|corners| {
            corners
                .iter()
                .map(|corner| point(positions, *corner))
                .sum::<Point3>()
                / corners.len().max(1) as f64
        })
        .collect();
    let normals = layout
        .regions
        .iter()
        .map(|region| match region.fit {
            Fit::Plane { normal, .. } => normal,
            Fit::Round(_) => Vector3::ZERO,
        })
        .collect();
    let areas: Vec<f64> = layout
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

    let widths = corners
        .iter()
        .zip(&centroids)
        .zip(&areas)
        .map(|((corners, middle), area)| {
            let reach = corners
                .iter()
                .map(|corner| point(positions, *corner).distance(*middle))
                .fold(0.0, f64::max);
            let longest = 2.0 * reach;

            longest * longest * longest / area.max(f64::MIN_POSITIVE)
        })
        .collect();
    Graph {
        neighbours,
        corners,
        normals,
        areas,
        centroids,
        widths,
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
    let mut owners: Vec<Option<RoundFit>> = vec![None; count];
    let mut found = Vec::new();

    for form in [Form::Torus, Form::Sphere, Form::Cylinder, Form::Cone] {
        let mut spent = vec![false; count];

        for seed in 0..count {
            let free = |region: usize| {
                !claimed.get(region).copied().unwrap_or(true)
                    && !blocked.get(region).copied().unwrap_or(true)
            };

            if !free(seed) || spent.get(seed).copied().unwrap_or(true) {
                continue;
            }

            interrupt::check()?;

            match grow(context, seed, &free, form, &owners)? {
                Growth::Found(grown) => {
                    for member in &grown.members {
                        if let Some(slot) = claimed.get_mut(*member) {
                            *slot = true;
                        }

                        if let Some(slot) = owners.get_mut(*member) {
                            *slot = Some(grown.fit);
                        }
                    }

                    found.push(grown);
                }

                Growth::Spent(members) if form.is_arc() => {
                    for member in members {
                        if let Some(slot) = spent.get_mut(member) {
                            *slot = true;
                        }
                    }
                }

                Growth::Spent(_) | Growth::Nothing => {}
            }
        }
    }
    Ok(found)
}

fn aligned(context: &Context, member: usize, fit: &RoundFit) -> bool {
    let normal = context.normal(member);

    if fit.is_arc() {
        let width = context.graph.widths.get(member).copied().unwrap_or(0.0);
        let leeway = TILT_SINE.asin_libm() + width / (8.0 * fit.tube);

        return normal.dot(fit.normal_at(context.centroid(member))).abs()
            >= leeway.min(FRAC_PI_2).cos_libm();
    }
    (normal.dot(fit.axis).abs() - fit.sine().abs()).abs() <= TILT_SINE
}

fn next_candidate(
    context: &Context,
    frontier: &mut VecDeque<(usize, usize)>,
    smoothest: bool,
) -> Option<(usize, usize)> {
    if !smoothest {
        return frontier.pop_front();
    }

    let turn =
        |(from, candidate): &(usize, usize)| context.normal(*from).dot(context.normal(*candidate));
    let (best, _) = frontier
        .iter()
        .enumerate()
        .max_by(|(_, a), (_, b)| turn(a).total_cmp(&turn(b)))?;

    frontier.remove(best)
}

fn axis_candidates(
    context: &Context,
    members: &[usize],
    owners: &[Option<RoundFit>],
) -> Vec<Vector3> {
    let outside = context.outside(members);
    let rounds = outside
        .iter()
        .filter_map(|region| owners.get(*region).copied().flatten())
        .map(|fit| fit.axis);
    let mut planes: Vec<usize> = outside
        .iter()
        .copied()
        .filter(|region| {
            owners.get(*region).copied().flatten().is_none()
                && context
                    .layout
                    .regions
                    .get(*region)
                    .is_some_and(Region::merged)
        })
        .collect();

    planes.sort_by(|a, b| context.area(*b).total_cmp(&context.area(*a)));

    let mut candidates: Vec<Vector3> = Vec::new();
    let largest = planes
        .into_iter()
        .take(PLANE_AXES)
        .map(|region| context.normal(region));

    for direction in rounds.chain(largest) {
        if candidates
            .iter()
            .all(|kept| kept.dot(direction).abs() < RIM_COSINE)
        {
            candidates.push(direction);
        }
    }
    candidates
}

fn first_fit(
    context: &Context,
    chosen: &[usize],
    points: &[Point3],
    form: Form,
    owners: &[Option<RoundFit>],
    accept: &dyn Fn(&RoundFit) -> bool,
) -> (Option<RoundFit>, bool) {
    match form {
        Form::Cylinder | Form::Cone => {
            let weighted: Vec<(Vector3, f64)> = chosen
                .iter()
                .map(|member| (context.normal(*member), context.area(*member)))
                .collect();
            let axis = match form {
                Form::Cylinder => axis_of_normals(&weighted),
                _ => cone_axis_of_normals(&weighted),
            };

            (
                axis.and_then(|axis| fit_round(points, axis, form))
                    .filter(|fitted| accept(fitted)),
                axis.is_some(),
            )
        }

        Form::Torus | Form::Sphere
            if !chosen.len().is_multiple_of(ARC_ATTEMPT_EVERY)
                || !doubly_curved(context, chosen) =>
        {
            (None, false)
        }

        Form::Torus => {
            let lines = context.facet_lines(chosen);

            (
                axis_candidates(context, chosen, owners)
                    .into_iter()
                    .chain(axis_of_lines(&lines))
                    .filter_map(|direction| fit_torus(points, &lines, direction))
                    .find(|fitted| accept(fitted)),
                false,
            )
        }

        Form::Sphere => (
            fit_sphere(points, &context.facet_lines(chosen)).filter(|fitted| accept(fitted)),
            false,
        ),
    }
}

fn grow(
    context: &Context,
    seed: usize,
    free: &dyn Fn(usize) -> bool,
    form: Form,
    owners: &[Option<RoundFit>],
) -> Result<Growth, Interrupted> {
    let tolerance = context.tolerance;
    let patient = form != Form::Cylinder;
    let mut members = vec![seed];
    let mut joined = BTreeSet::from([seed]);
    let mut vertices: BTreeSet<usize> = context.corners(seed).iter().copied().collect();
    let mut points = context.corner_points(seed);
    let mut fit: Option<RoundFit> = None;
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

    let mut retry: Vec<(usize, usize)> = Vec::new();
    let mut retried_at = None;

    loop {
        while let Some((from, candidate)) =
            next_candidate(context, &mut frontier, form == Form::Cone && fit.is_none())
        {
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
            let with_added = || {
                let mut all = points.clone();

                all.extend(added.iter().copied());
                all
            };
            let members_aligned = |fitted: &RoundFit| {
                (form != Form::Cone || fitted.sine().abs() <= STEEPEST_SINE)
                    && members
                        .iter()
                        .chain([&candidate])
                        .all(|member| aligned(context, *member, fitted))
            };

            let refit = |current: RoundFit| {
                let all = with_added();

                refined(&all, current, form)
                    .filter(|fitted| fitted.holds(&all, tolerance) && members_aligned(fitted))
            };
            let accepted = match fit {
                None => {
                    let chosen: Vec<usize> = members.iter().copied().chain([candidate]).collect();
                    let all = with_added();

                    if form == Form::Torus
                        && chosen.len().is_multiple_of(ARC_ATTEMPT_EVERY)
                        && let Some(sphere) = spherical(context, &chosen, &all)
                    {
                        return Ok(Growth::Spent(on_sphere(context, &members, &sphere, free)));
                    }

                    let (tried, posed) = first_fit(
                        context,
                        &chosen,
                        &all,
                        form,
                        owners,
                        &|fitted: &RoundFit| {
                            fitted.holds(&all, tolerance)
                                && members_aligned(fitted)
                                && (form != Form::Torus || toroidal(context, &chosen, &all, fitted))
                        },
                    );

                    if tried.is_some() {
                        fit = tried;
                        fitted_members = members.len() + 1;
                    }
                    tried.is_some() || ((patient || !posed) && members.len() < MAX_UNDETERMINED)
                }

                Some(current) if members.len() < REFIT_BELOW => {
                    let tried = refit(current);

                    if tried.is_some() {
                        fit = tried;
                        fitted_members = members.len() + 1;
                    }
                    tried.is_some()
                }

                Some(current)
                    if current.holds(&added, tolerance)
                        && aligned(context, candidate, &current) =>
                {
                    true
                }

                Some(current)
                    if form == Form::Cone || (patient && members.len() < PATIENT_BELOW) =>
                {
                    let tried = refit(current);

                    if tried.is_some() {
                        fit = tried;
                        fitted_members = members.len() + 1;
                    }
                    tried.is_some()
                }

                Some(_) => false,
            };

            if !accepted {
                if patient {
                    retry.push((from, candidate));
                }

                refused.insert(candidate);
                continue;
            }

            members.push(candidate);
            joined.insert(candidate);
            vertices.extend(context.corners(candidate).iter().copied());
            points.extend(added);
            frontier.extend(neighbours(candidate));

            if let Some(current) = fit
                && members.len() >= REFIT_BELOW
                && members.len() * 4 >= fitted_members * 5
            {
                fit = refined(&points, current, form);
                fitted_members = members.len();
            }
        }

        if retry.is_empty() || retried_at == Some(members.len()) {
            break;
        }

        retried_at = Some(members.len());
        refused.clear();
        frontier.extend(retry.drain(..));
    }

    if fit.is_none() {
        return Ok(if form.is_arc() {
            Growth::Spent(members)
        } else {
            Growth::Nothing
        });
    }

    let Some(fit) = fit.and_then(|fit| refined(&points, fit, form)) else {
        return Ok(Growth::Spent(members));
    };
    let (fit, partial) = match form {
        Form::Sphere => match sphere_axis(context, &members, &fit) {
            Some(axis) => (RoundFit { axis, ..fit }, false),
            None => match free_axis(&points, &fit) {
                Some(axis) => (RoundFit { axis, ..fit }, true),
                None => return Ok(Growth::Spent(members)),
            },
        },
        Form::Cylinder | Form::Cone | Form::Torus => (fit, false),
    };
    let whole = members.len() >= if form.is_arc() { MIN_ARC_REGIONS } else { 2 }
        && fit.holds(&points, tolerance)
        && members.iter().all(|member| aligned(context, *member, &fit))
        && span(&points, &fit) >= MIN_SPAN
        && match form {
            Form::Cylinder => true,
            Form::Cone => conical(context, &members, &points, &fit),
            Form::Sphere => arced(context, &members, &fit),

            Form::Torus => {
                arced(context, &members, &fit) && toroidal(context, &members, &points, &fit)
            }
        };

    Ok(if whole {
        Growth::Found(Grown {
            members,
            fit,
            form,
            partial,
        })
    } else {
        Growth::Spent(members)
    })
}

fn doubly_curved(context: &Context, members: &[usize]) -> bool {
    let weighted: Vec<(Vector3, f64)> = members
        .iter()
        .map(|member| (context.normal(*member), context.area(*member)))
        .collect();

    members.len() >= MIN_ARC_MEMBERS && off_one_circle(&weighted) >= MIN_NORMAL_SCATTER
}

fn spherical(context: &Context, chosen: &[usize], points: &[Point3]) -> Option<RoundFit> {
    if !doubly_curved(context, chosen) {
        return None;
    }
    fit_sphere(points, &context.facet_lines(chosen))
        .filter(|sphere| sphere.holds(points, context.tolerance))
}

fn on_sphere(
    context: &Context,
    start: &[usize],
    sphere: &RoundFit,
    free: &dyn Fn(usize) -> bool,
) -> Vec<usize> {
    let mut reached: BTreeSet<usize> = start.iter().copied().collect();
    let mut queue: VecDeque<usize> = start.iter().copied().collect();

    while let Some(region) = queue.pop_front() {
        for other in context.graph.neighbours.get(region).into_iter().flatten() {
            if !reached.contains(other)
                && free(*other)
                && sphere.holds(&context.corner_points(*other), context.tolerance)
            {
                reached.insert(*other);
                queue.push_back(*other);
            }
        }
    }
    reached.into_iter().collect()
}

fn arced(context: &Context, members: &[usize], fit: &RoundFit) -> bool {
    let widest = FACET_TURN_COSINE.acos_libm();
    let turned = |member: usize| {
        let away: Vec<Point3> = context
            .corner_points(member)
            .into_iter()
            .filter(|corner| fit.radial(*corner).length() > context.tolerance)
            .collect();

        angles(&away, fit)
            .and_then(largest_gap)
            .map_or(0.0, |(gap, _)| TAU - gap)
    };

    doubly_curved(context, members)
        && members.iter().all(|member| {
            let turn = turned(*member);
            (turn <= widest || turn >= PI)
                && tube_sweep(&context.corner_points(*member), fit) <= widest
        })
}

fn sphere_axis(context: &Context, members: &[usize], fit: &RoundFit) -> Option<Vector3> {
    let inside: BTreeSet<usize> = members.iter().copied().collect();
    let loops = boundary_loops(context, &member_triangles(context, members), &|triangle| {
        inside.contains(&context.region_at(triangle))
    })?;
    let mut axis: Option<Vector3> = None;

    for boundary in &loops {
        let points: Vec<Point3> = boundary
            .iter()
            .map(|(vertex, _)| point(context.positions, *vertex))
            .collect();
        let normal = plane_normal(&points)?;
        let middle = points.iter().copied().sum::<Point3>() / points.len().max(1) as f64;

        let offset = middle - fit.origin;
        let off_axis = offset - normal * offset.dot(normal);
        let flat = points
            .iter()
            .all(|point| (*point - middle).dot(normal).abs() <= context.tolerance);

        if !flat || off_axis.length() > EDGE_SLACK * context.tolerance {
            return None;
        }
        match axis {
            Some(kept) if kept.dot(normal).abs() < RIM_COSINE => return None,
            Some(_) => {}
            None => axis = Some(normal),
        }
    }
    Some(axis.unwrap_or(Vector3::Z))
}

fn outward(points: &[Point3], center: Point3) -> Option<Vector3> {
    points
        .iter()
        .map(|point| (*point - center).normalize_or_zero())
        .sum::<Vector3>()
        .try_normalize()
}

fn free_axis(points: &[Point3], fit: &RoundFit) -> Option<Vector3> {
    outward(points, fit.origin).map(|toward| toward.any_orthonormal_vector())
}

fn sphere_like(context: &Context, members: &[usize], points: &[Point3], fit: &RoundFit) -> bool {
    let reach = points
        .iter()
        .map(|point| point.distance(fit.origin))
        .sum::<f64>()
        / points.len().max(1) as f64;
    let about_center = RoundFit {
        radius: 0.0,
        tube: reach,
        ..*fit
    };
    let holds = |sphere: RoundFit| sphere.holds(points, context.tolerance);

    refined(points, about_center, Form::Sphere).is_some_and(holds)
        || fit_sphere(points, &context.facet_lines(members)).is_some_and(holds)
}

fn toroidal(context: &Context, members: &[usize], points: &[Point3], fit: &RoundFit) -> bool {
    fit.radius > context.tolerance
        && !sphere_like(context, members, points, fit)
        && (fit.radius >= fit.tube
            || points
                .iter()
                .all(|point| fit.radial(*point).length() >= fit.radius - context.tolerance))
}

fn tube_sweep(points: &[Point3], fit: &RoundFit) -> f64 {
    let turned: Vec<f64> = points
        .iter()
        .map(|point| {
            let at = local_meridian(fit, *point);
            at.y.atan2_libm(at.x - fit.radius)
        })
        .collect();

    largest_gap(turned).map_or(0.0, |(gap, _)| TAU - gap)
}

fn member_triangles(context: &Context, members: &[usize]) -> Vec<usize> {
    members
        .iter()
        .filter_map(|member| context.layout.regions.get(*member))
        .flat_map(|region| region.triangles.iter().copied())
        .collect()
}

fn boundary_loops(
    context: &Context,
    triangles: &[usize],
    inside: &dyn Fn(usize) -> bool,
) -> Option<Vec<Vec<(usize, usize)>>> {
    let mut next: BTreeMap<usize, (usize, usize)> = BTreeMap::new();

    for triangle in triangles {
        for (from, to) in half_edges(*context.triangles.get(*triangle)?) {
            let twin = *context.owner.get(&(to, from))?;

            if inside(twin) {
                continue;
            }

            if next.insert(from, (to, twin)).is_some() {
                return None;
            }
        }
    }

    let mut loops = Vec::new();
    let mut unused: BTreeSet<usize> = next.keys().copied().collect();

    while let Some(start) = unused.pop_first() {
        let mut boundary = Vec::new();
        let mut at = start;

        loop {
            let (to, twin) = *next.get(&at)?;

            boundary.push((at, twin));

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
    Some(loops)
}

fn conical(context: &Context, members: &[usize], points: &[Point3], fit: &RoundFit) -> bool {
    let heights: Vec<f64> = points.iter().map(|point| fit.height(*point)).collect();
    let lowest = heights.iter().copied().fold(f64::INFINITY, f64::min);
    let highest = heights.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let inside: BTreeSet<usize> = members.iter().copied().collect();
    let across = |member: usize| {
        let normal = context.normal(member);
        (normal - fit.axis * normal.dot(fit.axis)).normalize_or_zero()
    };

    (highest - lowest) * fit.slope.abs() > context.tolerance
        && fit.sine().abs() <= STEEPEST_SINE
        && heights
            .iter()
            .all(|height| fit.radius_at(*height) > -context.tolerance)
        && members.iter().all(|member| {
            context
                .graph
                .neighbours
                .get(*member)
                .into_iter()
                .flatten()
                .filter(|other| inside.contains(other))
                .all(|other| across(*member).dot(across(*other)) >= FACET_TURN_COSINE)
        })
}

fn angles(points: &[Point3], fit: &RoundFit) -> Option<Vec<f64>> {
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

fn span(points: &[Point3], fit: &RoundFit) -> f64 {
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Rim,
    Line,
    Ruling,
    Joined,
    Link(Kind),
}

impl Role {
    fn kind(self) -> Kind {
        match self {
            Self::Rim | Self::Joined => Kind::Rim,
            Self::Line | Self::Ruling => Kind::Line,
            Self::Link(kind) => kind,
        }
    }
}

fn chains_of(boundary: &[(usize, Side)]) -> Option<Vec<(Side, Vec<usize>)>> {
    let count = boundary.len();
    let start = (0..count).find(|index| {
        let previous = (index + count - 1) % count;
        boundary.get(*index).map(|edge| edge.1) != boundary.get(previous).map(|edge| edge.1)
    })?;
    let mut chains: Vec<(Side, Vec<usize>)> = Vec::new();

    for (vertex, side) in boundary.iter().cycle().skip(start).take(count) {
        if *side == Side::Member {
            return None;
        }
        match chains.last_mut() {
            Some((current, chain)) if current == side => chain.push(*vertex),
            _ => chains.push((*side, vec![*vertex])),
        }
    }
    Some(chains)
}

fn on_meridian(context: &Context, fit: &RoundFit, vertices: &[usize]) -> bool {
    let radials: Vec<Vector3> = vertices
        .iter()
        .map(|vertex| fit.radial(point(context.positions, *vertex)))
        .collect();
    let Some(reference) = radials
        .iter()
        .copied()
        .max_by(|a, b| a.length_squared().total_cmp(&b.length_squared()))
        .and_then(Vector3::try_normalize)
    else {
        return false;
    };

    radials.iter().all(|radial| {
        radial.cross(reference).length() <= EDGE_SLACK * context.tolerance
            && radial.dot(reference) >= -context.tolerance
    })
}

fn shape(
    context: &Context,
    index: usize,
    grown: Grown,
    taken: &[Option<usize>],
    known: &[Known],
) -> Option<Shape> {
    let members: BTreeSet<usize> = grown.members.iter().copied().collect();
    let inside = |triangle: usize| members.contains(&context.region_at(triangle));
    let side_of = |region: usize| match taken.get(region).copied().flatten() {
        Some(other) if other != index => Side::Round(other),
        _ => Side::Region(region),
    };
    let member_triangles = member_triangles(context, &grown.members);

    let loops: Vec<Vec<(usize, Side)>> = boundary_loops(context, &member_triangles, &inside)?
        .into_iter()
        .map(|boundary| {
            boundary
                .into_iter()
                .map(|(vertex, twin)| (vertex, side_of(context.region_at(twin))))
                .collect()
        })
        .collect();

    let fit = grown.fit;
    let merged = |region: usize| {
        context
            .layout
            .regions
            .get(region)
            .is_some_and(Region::merged)
    };

    let plane_kind = |region: usize| {
        if !merged(region) {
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

    let kind = |side: Side| match side {
        Side::Region(region) => plane_kind(region),
        Side::Round(other) => known
            .get(other)
            .is_some_and(|other| !other.partial && other.fit.axis.dot(fit.axis).abs() >= RIM_COSINE)
            .then_some(Kind::Rim),
        Side::Member => None,
    };
    let touching = |vertex: usize| -> BTreeSet<Side> {
        context
            .incident
            .get(&vertex)
            .into_iter()
            .flatten()
            .map(|triangle| {
                if inside(*triangle) {
                    Side::Member
                } else {
                    side_of(context.region_at(*triangle))
                }
            })
            .collect()
    };
    let winding = |vertices: &[usize]| -> Option<i64> {
        let points: Vec<Point3> = vertices
            .iter()
            .map(|vertex| point(context.positions, *vertex))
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
    let mut rulings = BTreeSet::new();
    let mut joined = BTreeSet::new();
    let mut links = BTreeSet::new();

    let rim_loop = |boundary: &Vec<(usize, Side)>| -> Option<(Vec<usize>, Side)> {
        let (_, neighbour) = *boundary.first()?;
        let vertices: Vec<usize> = boundary.iter().map(|(vertex, _)| *vertex).collect();

        let closed = winding(&vertices)?.abs() == 1
            && kind(neighbour)? == Kind::Rim
            && boundary.iter().all(|(vertex, around)| {
                *around == neighbour
                    && touching(*vertex) == BTreeSet::from([Side::Member, neighbour])
            });

        closed.then_some((vertices, neighbour))
    };
    let mut record = |side: Side| match side {
        Side::Region(region) => {
            rims.insert(region);
            Some(())
        }

        Side::Round(other) => {
            joined.insert(other);
            Some(())
        }

        Side::Member => None,
    };
    let role = |side: Side, along: &[usize]| -> Option<Role> {
        match side {
            Side::Region(region) => {
                if !merged(region) {
                    return None;
                }

                let tilt = context.normal(region).dot(fit.axis).abs();

                match grown.form {
                    _ if tilt >= RIM_COSINE => Some(Role::Rim),

                    Form::Cylinder if tilt <= TILT_SINE && on_meridian(context, &fit, along) => {
                        Some(Role::Line)
                    }

                    Form::Torus if tilt <= TILT_SINE && on_meridian(context, &fit, along) => {
                        Some(Role::Line)
                    }

                    Form::Cone if on_meridian(context, &fit, along) => Some(Role::Ruling),
                    Form::Cylinder | Form::Cone | Form::Torus | Form::Sphere => None,
                }
            }

            Side::Round(other) => {
                let other = known.get(other)?;
                let tilt = other.fit.axis.dot(fit.axis).abs();
                let straight = matches!(grown.form, Form::Cylinder | Form::Cone);

                if other.form == Form::Sphere && other.partial {
                    straight.then_some(Role::Link(Kind::Rim))
                } else if tilt >= RIM_COSINE {
                    Some(Role::Joined)
                } else if tilt > TILT_SINE {
                    None
                } else if grown.form == Form::Torus
                    && matches!(other.form, Form::Cylinder | Form::Cone)
                    && on_meridian(context, &fit, along)
                {
                    Some(Role::Link(Kind::Line))
                } else if straight && other.form == Form::Torus {
                    Some(Role::Link(Kind::Rim))
                } else {
                    None
                }
            }

            Side::Member => None,
        }
    };

    let boundary = match loops.as_slice() {
        [first, second] => {
            let first = rim_loop(first)?;
            let second = rim_loop(second)?;

            if first.1 == second.1 {
                return None;
            }

            record(first.1)?;
            record(second.1)?;
            Boundary::Ring {
                loops: [first, second],
            }
        }

        [single] if grown.form == Form::Sphere && !grown.partial => {
            let rim = rim_loop(single)?;

            record(rim.1)?;
            Boundary::Cap { rim }
        }

        [] if grown.form == Form::Sphere && !grown.partial => Boundary::Ball,

        [single] => {
            let chains = chains_of(single)?;
            let count = chains.len();
            let mut corners = Vec::with_capacity(count);
            let mut kinds = Vec::with_capacity(count);

            for (index, (side, chain)) in chains.iter().enumerate() {
                let (previous, _) = chains.get((index + count - 1) % count)?;
                let (_, following) = chains.get((index + 1) % count)?;
                let (first, rest) = chain.split_first()?;

                let wanted = BTreeSet::from([Side::Member, *previous, *side]);
                let alone = BTreeSet::from([Side::Member, *side]);

                if previous == side
                    || !touching(*first).is_superset(&wanted)
                    || rest.iter().any(|vertex| touching(*vertex) != alone)
                {
                    return None;
                }

                if grown.form == Form::Sphere {
                    match side {
                        Side::Region(region) if merged(*region) => {}

                        Side::Round(other)
                            if known.get(*other).is_some_and(|other| {
                                matches!(other.form, Form::Cylinder | Form::Cone)
                            }) =>
                        {
                            links.insert(*other);
                        }

                        Side::Region(_) | Side::Round(_) | Side::Member => return None,
                    }

                    corners.push((*first, [*previous, *side]));
                    continue;
                }

                let along: Vec<usize> = chain.iter().chain(following.first()).copied().collect();
                let role = role(*side, &along)?;

                match (role, side) {
                    (Role::Rim, Side::Region(region)) => rims.insert(*region),
                    (Role::Line, Side::Region(region)) => lines.insert(*region),
                    (Role::Ruling, Side::Region(region)) => rulings.insert(*region),
                    (Role::Joined, Side::Round(other)) => joined.insert(*other),
                    (Role::Link(_), Side::Round(other)) => links.insert(*other),
                    _ => return None,
                };

                kinds.push((*first, *side, role.kind()));
            }

            if grown.form == Form::Sphere {
                if count < 2 {
                    return None;
                }
                Boundary::Circles { corners }
            } else {
                let vertices: Vec<usize> = chains
                    .iter()
                    .flat_map(|(_, chain)| chain.iter().copied())
                    .collect();

                if count < 4 || winding(&vertices)? != 0 {
                    return None;
                }

                let mut patch = Vec::with_capacity(count);

                for (index, (vertex, side, kind)) in kinds.iter().enumerate() {
                    let (_, before, earlier) = kinds.get((index + count - 1) % count)?;

                    if earlier == kind {
                        return None;
                    }

                    let (rim, line) = match kind {
                        Kind::Rim => (*side, *before),
                        Kind::Line => (*before, *side),
                    };

                    patch.push(Corner {
                        vertex: *vertex,
                        rim,
                        line,
                    });
                }
                Boundary::Patch {
                    corners: patch,
                    vertices,
                }
            }
        }

        _ => return None,
    };

    if !rims.is_disjoint(&lines) || !rims.is_disjoint(&rulings) {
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
            let outward = if fit.is_arc() {
                fit.normal_at(centroid)
            } else {
                fit.radial(centroid)
            };

            area_vector(context.positions, *triangle).dot(outward)
        })
        .sum();
    let points: Vec<Point3> = grown
        .members
        .iter()
        .flat_map(|member| context.corner_points(*member))
        .collect();

    Some(Shape {
        grown: index,
        members: grown.members,
        form: grown.form,
        fit,
        rims,
        lines,
        rulings,
        joined,
        links,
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

struct SetPlaced {
    made: Vec<(Vec<usize>, Round)>,
    trial: BTreeMap<usize, Point3>,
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

fn turned(
    context: &Context,
    planes: &mut [Option<(Vector3, f64)>],
    fixed_normals: &mut BTreeSet<usize>,
    lines: &BTreeSet<usize>,
    direction: Vector3,
) -> bool {
    for line in lines {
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

        match (kept, planes.get_mut(*line)) {
            (Some(plane), Some(slot)) => {
                *slot = Some(plane);
                fixed_normals.insert(*line);
            }

            _ => return false,
        }
    }
    true
}

fn crossing_lines(planes: &[Option<(Vector3, f64)>], shape: &Shape) -> Option<Vector3> {
    if shape.form != Form::Cylinder || !shape.joined.is_empty() || !shape.rims.is_empty() {
        return None;
    }

    let normals: Vec<Vector3> = shape
        .lines
        .iter()
        .filter_map(|line| planes.get(*line).copied().flatten())
        .map(|(normal, _)| normal)
        .collect();

    normals.iter().enumerate().find_map(|(index, first)| {
        normals.iter().skip(index + 1).find_map(|second| {
            let across = first.cross(*second);

            (across.length() >= TILT_SINE)
                .then(|| across.try_normalize())
                .flatten()
                .map(|direction| direction * direction.dot(shape.fit.axis).signum())
        })
    })
}

fn ball_radius(shape: &Shape) -> Option<f64> {
    match shape.form {
        Form::Cylinder => Some(shape.fit.radius),
        Form::Torus | Form::Sphere => Some(shape.fit.tube),
        Form::Cone => None,
    }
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
    let index_of: BTreeMap<usize, usize> = shapes
        .iter()
        .enumerate()
        .map(|(index, shape)| (shape.grown, index))
        .collect();
    let indices = |grown: &BTreeSet<usize>| -> Vec<usize> {
        grown
            .iter()
            .filter_map(|grown| index_of.get(grown).copied())
            .collect()
    };
    let joined: Vec<Vec<usize>> = shapes.iter().map(|shape| indices(&shape.joined)).collect();
    let linked: Vec<Vec<usize>> = shapes.iter().map(|shape| indices(&shape.links)).collect();

    for (index, shape) in shapes.iter().enumerate() {
        for rim in &shape.rims {
            groups.join(*rim, regions + index);
        }

        for other in joined.get(index).into_iter().flatten() {
            groups.join(regions + *other, regions + index);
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
    let mut deferred: BTreeSet<usize> = BTreeSet::new();

    for (rims, indices) in members.values() {
        if let [only] = indices.as_slice()
            && shapes
                .get(*only)
                .is_some_and(|shape| crossing_lines(&planes, shape).is_some())
        {
            deferred.insert(*only);
            continue;
        }

        let Some(reference) = indices.first().and_then(|index| shapes.get(*index)) else {
            continue;
        };
        let summed: Vector3 = if rims.is_empty() {
            indices
                .iter()
                .filter_map(|index| shapes.get(*index))
                .map(|shape| shape.fit.axis * shape.fit.axis.dot(reference.fit.axis).signum())
                .sum()
        } else {
            rims.iter()
                .map(|rim| {
                    let normal = context.normal(*rim);
                    let area = context.graph.areas.get(*rim).copied().unwrap_or(0.0);
                    normal * normal.dot(reference.fit.axis).signum() * area
                })
                .sum()
        };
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
        if deferred.contains(&index) || !alive.get(index).copied().unwrap_or(false) {
            continue;
        }

        let direction = directions.get(index).copied().unwrap_or(Vector3::ZERO);

        if !turned(
            context,
            &mut planes,
            &mut fixed_normals,
            &shape.lines,
            direction,
        ) && let Some(slot) = alive.get_mut(index)
        {
            *slot = false;
        }
    }

    for index in &deferred {
        let Some(shape) = shapes.get(*index) else {
            continue;
        };

        match crossing_lines(&planes, shape) {
            Some(direction)
                if turned(
                    context,
                    &mut planes,
                    &mut fixed_normals,
                    &shape.lines,
                    direction,
                ) =>
            {
                if let Some(slot) = directions.get_mut(*index) {
                    *slot = direction;
                }
            }

            _ => {
                if let Some(slot) = alive.get_mut(*index) {
                    *slot = false;
                }
            }
        }
    }

    let mut coaxial = Groups {
        parent: (0..shapes.len()).collect(),
    };
    let mut tied = Groups {
        parent: (0..shapes.len()).collect(),
    };

    for (index, others) in joined.iter().enumerate() {
        for other in others {
            coaxial.join(*other, index);
        }
    }

    for (index, others) in linked.iter().enumerate() {
        for other in others {
            tied.join(*other, index);
        }
    }

    let mut sets: BTreeMap<usize, Vec<usize>> = BTreeMap::new();

    for index in 0..shapes.len() {
        sets.entry(coaxial.root(index)).or_default().push(index);
    }

    let mut sets: Vec<Vec<usize>> = sets.into_values().collect();

    sets.sort_by_key(|set| set.first().copied());

    let held = held_radii(&shapes, &linked, &mut tied);
    let forms: BTreeMap<usize, Form> = shapes
        .iter()
        .map(|shape| (shape.grown, shape.form))
        .collect();
    let mut tangent_fixed: BTreeSet<usize> = BTreeSet::new();
    let mut fitted: BTreeMap<usize, RoundFit> = BTreeMap::new();
    let mut ready = vec![false; sets.len()];

    for (position, set) in sets.iter().enumerate() {
        let members: Option<Vec<&Shape>> = set
            .iter()
            .filter(|index| alive.get(**index).copied().unwrap_or(false))
            .map(|index| shapes.get(*index))
            .collect();
        let Some(members) = members.filter(|members| members.len() == set.len()) else {
            continue;
        };
        let Some(direction) = set
            .first()
            .and_then(|first| directions.get(*first).copied())
        else {
            continue;
        };

        let fits = match members.as_slice() {
            [shape] if matches!(shape.boundary, Boundary::Circles { .. }) => continue,
            [shape] if shape.form == Form::Cylinder => settled(
                context,
                shape,
                direction,
                &mut planes,
                &mut tangent_fixed,
                held.get(&shape.grown).copied(),
            )
            .map(|fit| vec![fit]),
            _ => coaxial_settled(
                context,
                &members,
                direction,
                &planes,
                &mut tangent_fixed,
                &held,
            ),
        };

        if let Some(fits) = fits {
            for (shape, fit) in members.iter().zip(fits) {
                fitted.insert(shape.grown, fit);
            }

            if let Some(slot) = ready.get_mut(position) {
                *slot = true;
            }
        }
    }

    for (position, set) in sets.iter().enumerate() {
        let [only] = set.as_slice() else {
            continue;
        };
        let Some(shape) = shapes
            .get(*only)
            .filter(|shape| matches!(shape.boundary, Boundary::Circles { .. }))
        else {
            continue;
        };

        if !alive.get(*only).copied().unwrap_or(false) {
            continue;
        }

        let axes: Vec<RoundFit> = shape
            .links
            .iter()
            .filter_map(|other| fitted.get(other).copied())
            .collect();

        if let Some(fit) = ball_settled(context, shape, &axes, held.get(&shape.grown).copied()) {
            fitted.insert(shape.grown, fit);

            if let Some(slot) = ready.get_mut(position) {
                *slot = true;
            }
        }
    }

    let sideways = sideways_planes(
        context,
        &shapes,
        &fitted,
        &mut planes,
        &fixed_normals,
        &tangent_fixed,
    );

    let mut outcomes: Vec<Option<SetPlaced>> = sets
        .iter()
        .zip(&ready)
        .map(|(set, ready)| {
            if !*ready
                || set.iter().any(|index| {
                    shapes
                        .get(*index)
                        .is_none_or(|shape| sideways.contains(&shape.grown))
                })
            {
                return None;
            }

            let mut trial = BTreeMap::new();
            let mut made = Vec::with_capacity(set.len());

            for index in set {
                let shape = shapes.get(*index)?;
                let fit = *fitted.get(&shape.grown)?;

                let (round, vertices) = placement(
                    context,
                    shape,
                    fit,
                    &planes,
                    &tangent_fixed,
                    (&fitted, &forms),
                    &trial,
                )?;

                trial.extend(vertices);
                made.push((shape.members.clone(), round));
            }
            Some(SetPlaced { made, trial })
        })
        .collect();

    let set_of: BTreeMap<usize, usize> = sets
        .iter()
        .enumerate()
        .flat_map(|(position, set)| set.iter().map(move |index| (*index, position)))
        .collect();

    loop {
        let failing: Vec<usize> = linked
            .iter()
            .enumerate()
            .filter_map(|(index, others)| {
                let here = *set_of.get(&index)?;
                let standing =
                    |position: usize| outcomes.get(position).is_some_and(Option::is_some);

                (standing(here)
                    && others
                        .iter()
                        .any(|other| set_of.get(other).is_none_or(|there| !standing(*there))))
                .then_some(here)
            })
            .collect();

        if failing.is_empty() {
            break;
        }

        for position in failing {
            if let Some(slot) = outcomes.get_mut(position) {
                *slot = None;
            }
        }
    }

    let mut rounds = Vec::new();
    let mut placed = BTreeMap::new();
    let mut seams = BTreeSet::new();

    for (set, outcome) in sets.iter().zip(outcomes) {
        match outcome {
            Some(SetPlaced { made, trial }) => {
                for (_, round) in &made {
                    match round.seam {
                        Some(Seam::Rims([first, second])) => {
                            seams.insert(first);
                            seams.insert(second);
                        }

                        Some(Seam::Pole { rim, .. }) => {
                            seams.insert(rim);
                        }

                        Some(Seam::Poles(_)) | None => {}
                    }
                }

                placed.extend(trial);
                rounds.extend(made);
            }

            None => {
                for index in set {
                    if let Some(slot) = alive.get_mut(*index) {
                        *slot = false;
                    }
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

fn held_radii(shapes: &[Shape], linked: &[Vec<usize>], tied: &mut Groups) -> BTreeMap<usize, f64> {
    let roots: Vec<usize> = (0..shapes.len()).map(|index| tied.root(index)).collect();
    let mut sums: BTreeMap<usize, (f64, f64)> = BTreeMap::new();
    let balls = || {
        shapes
            .iter()
            .zip(linked)
            .zip(&roots)
            .filter(|((_, others), _)| !others.is_empty())
            .filter_map(|((shape, _), root)| Some((shape, ball_radius(shape)?, *root)))
    };

    for (shape, radius, root) in balls() {
        let weight = shape.points.len() as f64;
        let entry = sums.entry(root).or_default();

        entry.0 += radius * weight;
        entry.1 += weight;
    }

    balls()
        .filter_map(|(shape, _, root)| {
            let (sum, weight) = sums.get(&root)?;

            (*weight > 0.0).then(|| (shape.grown, sum / weight))
        })
        .collect()
}

fn ball_settled(
    context: &Context,
    shape: &Shape,
    axes: &[RoundFit],
    held: Option<f64>,
) -> Option<RoundFit> {
    let center = match axes {
        [] => shape.fit.origin,
        [only] => only.origin + only.axis * only.height(shape.fit.origin),
        _ => nearest_to_lines(axes)?,
    };
    let reach = BALL_REACH;

    if axes.iter().any(|axis| axis.radial(center).length() > reach) {
        return None;
    }

    let fit = RoundFit {
        origin: center,
        axis: shape.fit.axis,
        radius: 0.0,
        slope: 0.0,
        tube: held.unwrap_or(shape.fit.tube),
    };

    (fit.tube > 0.0 && fit.holds(&shape.points, context.tolerance)).then_some(fit)
}

fn nearest_to_lines(lines: &[RoundFit]) -> Option<Point3> {
    let mut normal = vec![0.0; 9];
    let mut right = vec![0.0; 3];

    for line in lines {
        let axis = line.axis;
        let rows = [
            Vector3::X - axis * axis.x,
            Vector3::Y - axis * axis.y,
            Vector3::Z - axis * axis.z,
        ];

        for (row, projected) in rows.iter().enumerate() {
            for (column, value) in projected.to_array().into_iter().enumerate() {
                if let Some(slot) = normal.get_mut(row * 3 + column) {
                    *slot += value;
                }
            }

            if let Some(slot) = right.get_mut(row) {
                *slot += projected.dot(line.origin);
            }
        }
    }

    let solved = solve_dense(3, normal, right)?;

    Some(Point3::new(
        solved.first().copied()?,
        solved.get(1).copied()?,
        solved.get(2).copied()?,
    ))
}

fn apex(fit: &RoundFit) -> Option<Point3> {
    let height = -fit.radius / fit.slope;

    height.is_finite().then(|| fit.origin + fit.axis * height)
}

fn sideways_planes(
    context: &Context,
    shapes: &[Shape],
    fitted: &BTreeMap<usize, RoundFit>,
    planes: &mut [Option<(Vector3, f64)>],
    fixed_normals: &BTreeSet<usize>,
    tangent_fixed: &BTreeSet<usize>,
) -> BTreeSet<usize> {
    let mut users: BTreeMap<usize, Vec<(usize, Form, RoundFit)>> = BTreeMap::new();

    for shape in shapes {
        let Some(fit) = fitted.get(&shape.grown) else {
            continue;
        };
        let sideways = match shape.form {
            Form::Cone => &shape.rulings,
            Form::Torus => &shape.lines,
            Form::Cylinder | Form::Sphere => continue,
        };

        for region in sideways {
            users
                .entry(*region)
                .or_default()
                .push((shape.grown, shape.form, *fit));
        }
    }

    let mut failed = BTreeSet::new();

    for (region, using) in users {
        let current = planes.get(region).copied().flatten();
        let moved = current.and_then(|current| match using.as_slice() {
            [(_, Form::Torus, fit)] if !tangent_fixed.contains(&region) => {
                Some((current.0, current.0.dot(fit.origin)))
            }

            [(_, Form::Cone, fit)] => ruled(current, &[*fit]),
            [(_, Form::Cone, first), (_, Form::Cone, second)] => ruled(current, &[*first, *second]),
            _ => None,
        });

        let kept = moved.filter(|(normal, offset)| {
            let unmoved =
                current.is_some_and(|(was, _)| was.dot(*normal) >= 1.0 - PERPENDICULAR_SLACK);

            (unmoved || !fixed_normals.contains(&region))
                && !tangent_fixed.contains(&region)
                && context
                    .corner_points(region)
                    .iter()
                    .all(|corner| (normal.dot(*corner) - offset).abs() <= context.tolerance)
        });

        match (kept, planes.get_mut(region)) {
            (Some(plane), Some(slot)) => *slot = Some(plane),
            _ => failed.extend(using.iter().map(|(grown, _, _)| *grown)),
        }
    }
    failed
}

fn ruling_normal(fit: &RoundFit, radial: Vector3) -> Option<Vector3> {
    (radial - fit.axis * fit.slope).try_normalize()
}

fn cone_normal(fit: &RoundFit, toward: Vector3) -> Option<Vector3> {
    let radial = (toward - fit.axis * toward.dot(fit.axis)).try_normalize()?;

    [radial, -radial]
        .into_iter()
        .filter_map(|radial| ruling_normal(fit, radial))
        .map(|normal| normal * normal.dot(toward).signum())
        .max_by(|a, b| a.dot(toward).total_cmp(&b.dot(toward)))
}

fn ruled((normal, _): (Vector3, f64), cones: &[RoundFit]) -> Option<(Vector3, f64)> {
    let apexes: Vec<Point3> = cones.iter().map(apex).collect::<Option<_>>()?;

    let tangent_to = |fit: &RoundFit| -> Option<Vector3> {
        let Some(other) = apexes.get(1) else {
            return cone_normal(fit, normal);
        };
        let first = apexes.first()?;

        let along = (*other - *first).try_normalize()?;
        let across = along - fit.axis * along.dot(fit.axis);
        let frame = Plane::with_x_axis(Point3::ZERO, fit.axis, across)?;

        let ratio = fit.slope * along.dot(fit.axis) / across.length();

        if !ratio.is_finite() || ratio.abs() > 1.0 {
            return None;
        }

        let opening = ratio.acos_libm();

        [opening, -opening]
            .into_iter()
            .filter_map(|angle| {
                let (sin, cos) = angle.sin_cos_libm();

                let radial = frame.x_axis() * cos + frame.y_axis() * sin;

                ruling_normal(fit, radial)
            })
            .map(|candidate| candidate * candidate.dot(normal).signum())
            .max_by(|a, b| a.dot(normal).total_cmp(&b.dot(normal)))
    };

    cones.iter().find_map(|fit| {
        let turned = tangent_to(fit)?;
        let first = apexes.first()?;

        let offset = turned.dot(*first);
        let crossing = |other: &RoundFit| {
            let across = turned - other.axis * turned.dot(other.axis);

            (-turned.dot(other.axis) / (other.slope * across.length())).abs() <= 1.0 + TANGENT_SLACK
        };

        cones.iter().all(crossing).then_some((turned, offset))
    })
}

fn coaxial_settled(
    context: &Context,
    shapes: &[&Shape],
    direction: Vector3,
    planes: &[Option<(Vector3, f64)>],
    tangent_fixed: &mut BTreeSet<usize>,
    held: &BTreeMap<usize, f64>,
) -> Option<Vec<RoundFit>> {
    let reference = shapes.first()?;
    let frame = Plane::new(reference.fit.origin, direction)?;

    let start = shapes
        .iter()
        .map(|shape| frame.to_local(shape.fit.origin))
        .sum::<Point2>()
        / shapes.len() as f64;
    let rounds: Vec<Coaxial> = shapes
        .iter()
        .map(|shape| Coaxial {
            points: &shape.points,
            form: shape.form,
            start: shape.fit.meridian(&frame),
        })
        .collect();

    let (center, settled) = coaxial_within(&frame, start, &rounds, Bounds::default())?;
    let (tangencies, levels) = tangencies(context, shapes, &frame, planes, &settled);

    let (lines, touched) = touching_lines(context, shapes, &frame, planes, (center, &settled));
    let holding: Vec<Held> = shapes
        .iter()
        .enumerate()
        .filter_map(|(round, shape)| {
            Some(Held {
                round,
                value: *held.get(&shape.grown)?,
            })
        })
        .collect();

    let bounds = Bounds {
        tangencies: &tangencies,
        lines: &lines,
        held: &holding,
    };

    let (center, settled) = if bounds.is_empty() {
        (center, settled)
    } else {
        let started: Vec<Coaxial> = rounds
            .iter()
            .zip(&settled)
            .map(|(round, meridian)| Coaxial {
                start: *meridian,
                ..*round
            })
            .collect();

        coaxial_within(&frame, center, &started, bounds)?
    };
    let axis_point = frame.to_world(center);

    let fits = shapes
        .iter()
        .zip(settled)
        .map(|(shape, meridian)| {
            let fit = match meridian {
                Meridian::Line { radius, slope } => {
                    let middle = shape
                        .points
                        .iter()
                        .map(|point| frame.signed_distance(*point))
                        .sum::<f64>()
                        / shape.points.len().max(1) as f64;

                    RoundFit::line(
                        axis_point + direction * middle,
                        direction,
                        radius + slope * middle,
                        slope,
                    )
                }

                Meridian::Arc { center, radius } => RoundFit {
                    origin: axis_point + direction * center.y,
                    axis: direction,
                    radius: center.x,
                    slope: 0.0,
                    tube: radius,
                },
                Meridian::Level(_) => return None,
            };
            let sound = if fit.is_arc() {
                shape.form == Form::Sphere || fit.radius > 0.0
            } else {
                fit.radius > 0.0
            };

            (sound && fit.holds(&shape.points, context.tolerance)).then_some(fit)
        })
        .collect::<Option<Vec<_>>>()?;

    tangent_fixed.extend(levels);
    tangent_fixed.extend(touched);
    Some(fits)
}

fn touching_lines(
    context: &Context,
    shapes: &[&Shape],
    frame: &Plane,
    planes: &[Option<(Vector3, f64)>],
    (center, settled): (Point2, &[Meridian]),
) -> (Vec<Touching>, Vec<usize>) {
    let mut found = Vec::new();
    let mut regions = Vec::new();

    for (round, (shape, meridian)) in shapes.iter().zip(settled).enumerate() {
        let Meridian::Line { radius, .. } = *meridian else {
            continue;
        };

        if shape.form != Form::Cylinder {
            continue;
        }

        for line in &shape.lines {
            let Some((normal, offset)) = planes.get(*line).copied().flatten() else {
                continue;
            };
            let across = Point2::new(normal.dot(frame.x_axis()), normal.dot(frame.y_axis()));

            let reach = offset - normal.dot(frame.origin());
            let apart = reach - across.dot(center);

            if (apart.abs() - radius).abs() <= context.tolerance {
                found.push(Touching {
                    round,
                    line: TangentLine {
                        normal: across,
                        side: apart.signum(),
                        offset: reach,
                    },
                });
                regions.push(*line);
            }
        }
    }
    (found, regions)
}

fn tangencies(
    context: &Context,
    shapes: &[&Shape],
    frame: &Plane,
    planes: &[Option<(Vector3, f64)>],
    settled: &[Meridian],
) -> (Vec<Tangency>, Vec<usize>) {
    let reach = EDGE_SLACK * context.tolerance;
    let position = |grown: usize| shapes.iter().position(|shape| shape.grown == grown);
    let mut found = Vec::new();
    let mut levels = Vec::new();

    for (index, (shape, arc)) in shapes.iter().zip(settled).enumerate() {
        if !shape.form.is_arc() {
            continue;
        }

        let sides: BTreeSet<Side> = match &shape.boundary {
            Boundary::Ring { loops } => loops.iter().map(|(_, side)| *side).collect(),
            Boundary::Cap { rim } => BTreeSet::from([rim.1]),
            Boundary::Patch { corners, .. } => corners.iter().map(|corner| corner.rim).collect(),
            Boundary::Ball | Boundary::Circles { .. } => BTreeSet::new(),
        };

        for side in sides {
            let (toward, other, level) = match side {
                Side::Region(region) if shape.form == Form::Torus => {
                    let Some((normal, offset)) = planes.get(region).copied().flatten() else {
                        continue;
                    };
                    let along = normal.dot(frame.normal());

                    if along.abs() <= 0.5 {
                        continue;
                    }

                    let height = (offset - normal.dot(frame.origin())) / along;
                    (Toward::Level(height), Meridian::Level(height), Some(region))
                }

                Side::Round(grown) => {
                    let Some(other) = position(grown) else {
                        continue;
                    };
                    let Some(meridian) = settled.get(other) else {
                        continue;
                    };

                    if !matches!(meridian, Meridian::Line { .. }) {
                        continue;
                    }
                    (Toward::Round(other), *meridian, None)
                }

                Side::Region(_) | Side::Member => continue,
            };

            if let Some((gap, side)) = arc.tangent_gap(&other)
                && gap.abs() <= reach
            {
                found.push(Tangency {
                    arc: index,
                    toward,
                    side,
                });
                levels.extend(level);
            }
        }
    }
    (found, levels)
}

fn settled(
    context: &Context,
    shape: &Shape,
    direction: Vector3,
    planes: &mut [Option<(Vector3, f64)>],
    tangent_fixed: &mut BTreeSet<usize>,
    held: Option<f64>,
) -> Option<RoundFit> {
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
        held,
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

    let (center, radius) = circle_within(&flat, &tangents, (center, radius), held)?;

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
    Some(RoundFit::line(origin, frame.normal(), radius, 0.0))
}

fn section(fit: &RoundFit, (normal, offset): (Vector3, f64)) -> Option<(Point3, f64)> {
    let apart = normal.dot(fit.origin) - offset;
    let squared = fit.tube * fit.tube - apart * apart;

    (squared >= 0.0).then(|| (fit.origin - normal * apart, squared.sqrt()))
}

fn circles_meet(
    sphere: &RoundFit,
    [(first_center, first_normal), (second_center, second_normal)]: [(Point3, Vector3); 2],
    near: Point3,
) -> Option<Point3> {
    let direction = first_normal.cross(second_normal);
    let squared = direction.length_squared();

    if squared <= PERPENDICULAR_SLACK {
        return None;
    }

    let (first, second) = (
        first_normal.dot(first_center),
        second_normal.dot(second_center),
    );
    let mixed = first_normal.dot(second_normal);

    let base = (first_normal * (first * second_normal.length_squared() - second * mixed)
        + second_normal * (second * first_normal.length_squared() - first * mixed))
        / squared;

    let unit = direction / squared.sqrt();
    let offset = base - sphere.origin;

    let along = -offset.dot(unit);
    let foot = offset + unit * along;
    let left = sphere.tube * sphere.tube - foot.length_squared();

    if left < -sphere.tube * sphere.tube * TANGENT_SLACK {
        return None;
    }

    let half = left.max(0.0).sqrt();

    [along - half, along + half]
        .into_iter()
        .map(|step| base + unit * step)
        .min_by(|a, b| a.distance(near).total_cmp(&b.distance(near)))
}

fn placement(
    context: &Context,
    shape: &Shape,
    fit: RoundFit,
    planes: &[Option<(Vector3, f64)>],
    tangent_fixed: &BTreeSet<usize>,
    (fitted, forms): (&BTreeMap<usize, RoundFit>, &BTreeMap<usize, Form>),
    trial: &BTreeMap<usize, Point3>,
) -> Option<(Round, Vec<(usize, Point3)>)> {
    let mut placed = Vec::new();

    let near = |vertices: &[usize]| {
        vertices
            .iter()
            .map(|vertex| point(context.positions, *vertex))
            .sum::<Point3>()
            / vertices.len().max(1) as f64
    };
    let circle = |rim: Side, vertices: &[usize]| match rim {
        Side::Region(region) => {
            plane_circle(&fit, planes.get(region).copied().flatten()?, near(vertices))
        }

        Side::Round(other) => meet_circle(&fit, fitted.get(&other)?, near(vertices)),
        Side::Member => None,
    };
    let off_circle = |vertices: &[usize], rim: Side, circle: (Point3, f64)| {
        (matches!(rim, Side::Round(_)) || fit.is_arc())
            && vertices.iter().any(|vertex| {
                circle_distance(point(context.positions, *vertex), circle, fit.axis)
                    > EDGE_SLACK * context.tolerance
            })
    };
    let meeting = |other: usize, near: Point3| {
        meeting_circle(
            (&fit, shape.form),
            (fitted.get(&other)?, *forms.get(&other)?),
            near,
        )
    };

    let (frame, seam, sweep) = match &shape.boundary {
        Boundary::Ring { loops } => {
            let [(first, first_rim), (second, second_rim)] = loops;

            let circles = [circle(*first_rim, first)?, circle(*second_rim, second)?];

            for ((vertices, rim), circle) in loops.iter().zip(circles) {
                if off_circle(vertices, *rim, circle) {
                    return None;
                }
            }

            let shared = [first, second]
                .into_iter()
                .enumerate()
                .find_map(|(side, vertices)| {
                    vertices
                        .iter()
                        .find(|vertex| trial.contains_key(vertex))
                        .map(|vertex| (side, *vertex))
                });
            let (low, start) = match shared {
                Some(shared) => shared,
                None => (0, *first.iter().min()?),
            };
            let [first_circle, second_circle] = circles;

            let (high_loop, low_circle, high_circle) = if low == 0 {
                (second, first_circle, second_circle)
            } else {
                (first, second_circle, first_circle)
            };
            let start_at = trial
                .get(&start)
                .copied()
                .unwrap_or_else(|| point(context.positions, start));
            let frame = Plane::with_x_axis(fit.origin, fit.axis, fit.radial(start_at))?;
            let x = frame.x_axis();

            let end = *high_loop
                .iter()
                .filter(|vertex| !trial.contains_key(vertex))
                .max_by(|a, b| {
                    let along = |vertex: usize| {
                        fit.radial(point(context.positions, vertex))
                            .normalize_or_zero()
                            .dot(x)
                    };
                    along(**a).total_cmp(&along(**b))
                })?;
            let sweep = if fit.is_arc() {
                let on_meridian = |(center, radius): (Point3, f64)| {
                    Point2::new(radius, (center - fit.origin).dot(fit.axis))
                };

                meridian_sweep(
                    &fit,
                    on_meridian(low_circle),
                    on_meridian(high_circle),
                    &shape.points,
                )
            } else {
                0.0
            };

            if !trial.contains_key(&start) {
                placed.push((start, low_circle.0 + x * low_circle.1));
            }

            placed.push((end, high_circle.0 + x * high_circle.1));
            (frame, Some(Seam::Rims([start, end])), sweep)
        }

        Boundary::Cap {
            rim: (vertices, rim),
        } => {
            let rim_circle = circle(*rim, vertices)?;

            if off_circle(vertices, *rim, rim_circle) {
                return None;
            }

            let start = match vertices.iter().find(|vertex| trial.contains_key(vertex)) {
                Some(shared) => *shared,
                None => *vertices.iter().min()?,
            };
            let start_at = trial
                .get(&start)
                .copied()
                .unwrap_or_else(|| point(context.positions, start));
            let frame = Plane::with_x_axis(fit.origin, fit.axis, fit.radial(start_at))?;
            let heights = shape.points.iter().map(|point| fit.height(*point));
            let highest = heights.clone().fold(f64::NEG_INFINITY, f64::max);
            let lowest = heights.fold(f64::INFINITY, f64::min);

            let rising = if (highest - fit.tube).abs() <= (lowest + fit.tube).abs() {
                1.0
            } else {
                -1.0
            };
            let rim_height = (rim_circle.0 - fit.origin).dot(fit.axis);

            if !trial.contains_key(&start) {
                placed.push((start, rim_circle.0 + frame.x_axis() * rim_circle.1));
            }
            (
                frame,
                Some(Seam::Pole {
                    rim: start,
                    pole: fit.origin + fit.axis * (rising * fit.tube),
                }),
                rising * FRAC_PI_2 - rim_height.atan2_libm(rim_circle.1),
            )
        }

        Boundary::Ball => (
            Plane::new(fit.origin, fit.axis)?,
            Some(Seam::Poles([
                fit.origin - fit.axis * fit.tube,
                fit.origin + fit.axis * fit.tube,
            ])),
            PI,
        ),

        Boundary::Circles { corners } => {
            let toward = outward(&shape.points, fit.origin)?;
            let frame = Plane::with_x_axis(fit.origin, toward.any_orthonormal_vector(), toward)?;
            let circle_of = |side: Side, near: Point3| match side {
                Side::Region(region) => {
                    let plane = planes.get(region).copied().flatten()?;

                    section(&fit, plane).map(|(center, _)| (center, plane.0))
                }

                Side::Round(other) => {
                    meeting(other, near).map(|(center, normal, _)| (center, normal))
                }

                Side::Member => None,
            };

            for (vertex, [before, after]) in corners {
                let near = point(context.positions, *vertex);
                let corner = circles_meet(
                    &fit,
                    [circle_of(*before, near)?, circle_of(*after, near)?],
                    near,
                )?;

                placed.push((*vertex, corner));
            }
            (frame, None, 0.0)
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
                let near = point(context.positions, corner.vertex);
                let (center, radius) = match corner.rim {
                    Side::Region(region) => {
                        plane_circle(&fit, planes.get(region).copied().flatten()?, near)?
                    }

                    Side::Round(other) => {
                        meeting(other, near).map(|(center, _, radius)| (center, radius))?
                    }

                    Side::Member => return None,
                };
                let angle = meridian_angle(
                    &fit,
                    shape.form,
                    &frame,
                    corner.line,
                    near,
                    Beside {
                        planes,
                        tangent_fixed,
                        fitted,
                    },
                )?;
                let up = (center - fit.origin).dot(fit.axis);
                let (sin, cos) = angle.sin_cos_libm();

                placed.push((
                    corner.vertex,
                    fit.origin
                        + fit.axis * up
                        + (frame.x_axis() * cos + frame.y_axis() * sin) * radius,
                ));
            }
            (frame, None, 0.0)
        }
    };

    Some((
        Round {
            frame,
            radius: fit.radius,
            slope: fit.slope,
            tube: fit.tube,
            sweep,
            form: shape.form,
            sense: shape.sense,
            seam,
        },
        placed,
    ))
}

struct Beside<'a> {
    planes: &'a [Option<(Vector3, f64)>],
    tangent_fixed: &'a BTreeSet<usize>,
    fitted: &'a BTreeMap<usize, RoundFit>,
}

fn meridian_angle(
    fit: &RoundFit,
    form: Form,
    frame: &Plane,
    line: Side,
    near: Point3,
    Beside {
        planes,
        tangent_fixed,
        fitted,
    }: Beside,
) -> Option<f64> {
    let seen = frame.to_local(near);
    let toward_near = seen.y.atan2_libm(seen.x);

    let region = match line {
        Side::Region(region) => region,

        Side::Round(other) => {
            let (on_axis, _) = crossing(fitted.get(&other)?, fit)?;
            let local = frame.to_local(on_axis);

            return Some(local.y.atan2_libm(local.x));
        }

        Side::Member => return None,
    };
    let (normal, offset) = planes.get(region).copied().flatten()?;
    let across = Point2::new(normal.dot(frame.x_axis()), normal.dot(frame.y_axis()));
    let width = across.length();

    let ratio = match form {
        Form::Cylinder => (offset - normal.dot(fit.origin)) / (fit.radius * width),
        Form::Cone => -normal.dot(fit.axis) / (fit.slope * width),
        Form::Torus => 0.0,
        Form::Sphere => return None,
    };

    if !ratio.is_finite()
        || (form == Form::Cylinder && !tangent_fixed.contains(&region) && ratio.abs() > 1.0)
        || ratio.abs() > 1.0 + TANGENT_SLACK
    {
        return None;
    }

    let toward = across.y.atan2_libm(across.x);
    let opening = ratio.clamp(-1.0, 1.0).acos_libm();

    [toward - opening, toward + opening]
        .into_iter()
        .min_by(|a, b| {
            wrapped(a - toward_near)
                .abs()
                .total_cmp(&wrapped(b - toward_near).abs())
        })
}

fn meridian_sweep(fit: &RoundFit, from: Point2, to: Point2, points: &[Point3]) -> f64 {
    let angle = |at: Point2| at.y.atan2_libm(at.x - fit.radius);
    let start = angle(from);

    let short = wrapped(angle(to) - start);
    let long = short - TAU.copysign(short);
    let covered = |sweep: f64| {
        points
            .iter()
            .filter(|point| {
                let turned = (angle(local_meridian(fit, **point)) - start) * sweep.signum();
                turned.rem_euclid(TAU) <= sweep.abs() + TANGENT_SLACK
            })
            .count()
    };

    if covered(long) > covered(short) {
        long
    } else {
        short
    }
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
            fit: Fit::Round(*round),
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
