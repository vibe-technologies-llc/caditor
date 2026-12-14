use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    f64::consts::{FRAC_PI_2, PI, TAU},
};

use caditor_geometry::{Maths, Plane, Point2, Point3, Vector3};

use super::{
    Fit, Layout, Region, area_vector, edge_users, half_edges,
    meridian::{Meridian, meet},
    point,
    round_fit::{
        Coaxial, FacetLine, Form, RoundFit, Tangency, TangentLine, Toward, axis_of_lines,
        axis_of_normals, circle_within, coaxial_within, cone_axis_of_normals, fit_round,
        fit_sphere, fit_torus, off_one_circle, plane_normal, refined,
    },
};
use crate::{
    curve::Circle,
    error::GeometryError,
    interrupt::{self, Interrupted},
    interval::Interval,
    sense::Sense,
    surface::{Cone, Cylinder, Sphere, Surface, Torus},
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
    rim: usize,
    line: usize,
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
}

struct Shape {
    grown: usize,
    members: Vec<usize>,
    form: Form,
    fit: RoundFit,
    rims: BTreeSet<usize>,
    lines: BTreeSet<usize>,
    joined: BTreeSet<usize>,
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

    let fits: Vec<RoundFit> = grown.iter().map(|found| found.fit).collect();
    let found = grown.len();
    let mut shapes: Vec<Shape> = grown
        .into_iter()
        .enumerate()
        .filter_map(|(index, found)| shape(&context, index, found, &taken, &fits))
        .collect();

    loop {
        let present: BTreeSet<usize> = shapes.iter().map(|shape| shape.grown).collect();
        let before = shapes.len();

        shapes.retain(|shape| shape.joined.is_subset(&present));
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
                        && spherical(context, &chosen, &all)
                    {
                        return Ok(Growth::Spent(members));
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
    let fit = match form {
        Form::Sphere => match sphere_axis(context, &members, &fit) {
            Some(axis) => RoundFit { axis, ..fit },
            None => return Ok(Growth::Spent(members)),
        },
        Form::Cylinder | Form::Cone | Form::Torus => fit,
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
        Growth::Found(Grown { members, fit, form })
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

fn spherical(context: &Context, chosen: &[usize], points: &[Point3]) -> bool {
    doubly_curved(context, chosen)
        && fit_sphere(points, &context.facet_lines(chosen))
            .is_some_and(|sphere| sphere.holds(points, context.tolerance))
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
            turn <= widest || turn >= PI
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

fn shape(
    context: &Context,
    index: usize,
    grown: Grown,
    taken: &[Option<usize>],
    fits: &[RoundFit],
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
    let plane_kind = |region: usize| {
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

    let kind = |side: Side| match side {
        Side::Region(region) => plane_kind(region),
        Side::Round(other) => fits
            .get(other)
            .is_some_and(|other| other.axis.dot(fit.axis).abs() >= RIM_COSINE)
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
    let mut joined = BTreeSet::new();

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
        [single] if grown.form == Form::Sphere => {
            let rim = rim_loop(single)?;

            record(rim.1)?;
            Boundary::Cap { rim }
        }
        [] if grown.form == Form::Sphere => Boundary::Ball,
        [single] if grown.form == Form::Cylinder => {
            let single: Vec<(usize, usize)> = single
                .iter()
                .map(|(vertex, side)| match side {
                    Side::Region(region) => Some((*vertex, *region)),
                    Side::Member | Side::Round(_) => None,
                })
                .collect::<Option<_>>()?;
            let vertices: Vec<usize> = single.iter().map(|(vertex, _)| *vertex).collect();

            if winding(&vertices)? != 0 {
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
                let class = plane_kind(*neighbour)?;

                if plane_kind(*previous)? == class || plane_kind(*following)? == class {
                    return None;
                }

                let (first, rest) = chain.split_first()?;
                let alone = BTreeSet::from([Side::Member, Side::Region(*neighbour)]);

                if touching(*first)
                    != BTreeSet::from([
                        Side::Member,
                        Side::Region(*previous),
                        Side::Region(*neighbour),
                    ])
                    || rest.iter().any(|vertex| touching(*vertex) != alone)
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

                        if along.iter().any(|radial| {
                            radial.distance(reference) > EDGE_SLACK * context.tolerance
                        }) {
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
        joined,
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
    let index_of: BTreeMap<usize, usize> = shapes
        .iter()
        .enumerate()
        .map(|(index, shape)| (shape.grown, index))
        .collect();
    let joined: Vec<Vec<usize>> = shapes
        .iter()
        .map(|shape| {
            shape
                .joined
                .iter()
                .filter_map(|grown| index_of.get(grown).copied())
                .collect()
        })
        .collect();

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

    for (rims, indices) in members.values() {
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

    let mut coaxial = Groups {
        parent: (0..shapes.len()).collect(),
    };

    for (index, others) in joined.iter().enumerate() {
        for other in others {
            coaxial.join(*other, index);
        }
    }

    let mut sets: BTreeMap<usize, Vec<usize>> = BTreeMap::new();

    for index in 0..shapes.len() {
        sets.entry(coaxial.root(index)).or_default().push(index);
    }

    let mut sets: Vec<Vec<usize>> = sets.into_values().collect();

    sets.sort_by_key(|set| set.first().copied());

    let mut tangent_fixed: BTreeSet<usize> = BTreeSet::new();
    let mut rounds = Vec::new();
    let mut placed = BTreeMap::new();
    let mut seams = BTreeSet::new();

    for set in &sets {
        let built = set
            .iter()
            .all(|index| alive.get(*index).copied().unwrap_or(false))
            .then(|| {
                let first = *set.first()?;
                let direction = directions.get(first).copied()?;
                let members: Vec<&Shape> = set
                    .iter()
                    .map(|index| shapes.get(*index))
                    .collect::<Option<_>>()?;

                let fits = match members.as_slice() {
                    [shape] if shape.form == Form::Cylinder => {
                        vec![settled(
                            context,
                            shape,
                            direction,
                            &mut planes,
                            &mut tangent_fixed,
                        )?]
                    }
                    _ => coaxial_settled(context, &members, direction, &planes)?,
                };
                let fitted: BTreeMap<usize, RoundFit> = members
                    .iter()
                    .zip(&fits)
                    .map(|(shape, fit)| (shape.grown, *fit))
                    .collect();
                let mut trial = BTreeMap::new();
                let mut made = Vec::with_capacity(members.len());

                for (shape, fit) in members.iter().zip(fits) {
                    let (round, vertices) = placement(
                        context,
                        shape,
                        fit,
                        &planes,
                        &tangent_fixed,
                        &fitted,
                        &trial,
                    )?;

                    trial.extend(vertices);
                    made.push((shape.members.clone(), round));
                }
                Some((made, trial))
            })
            .flatten();

        match built {
            Some((made, trial)) => {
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

fn coaxial_settled(
    context: &Context,
    shapes: &[&Shape],
    direction: Vector3,
    planes: &[Option<(Vector3, f64)>],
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

    let (center, settled) = coaxial_within(&frame, start, &rounds, &[])?;
    let tangencies = tangencies(context, shapes, &frame, planes, &settled);

    let (center, settled) = if tangencies.is_empty() {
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

        coaxial_within(&frame, center, &started, &tangencies)?
    };
    let axis_point = frame.to_world(center);

    shapes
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
        .collect()
}

fn tangencies(
    context: &Context,
    shapes: &[&Shape],
    frame: &Plane,
    planes: &[Option<(Vector3, f64)>],
    settled: &[Meridian],
) -> Vec<Tangency> {
    let reach = EDGE_SLACK * context.tolerance;
    let position = |grown: usize| shapes.iter().position(|shape| shape.grown == grown);
    let mut found = Vec::new();

    for (index, (shape, arc)) in shapes.iter().zip(settled).enumerate() {
        if !shape.form.is_arc() {
            continue;
        }

        let sides: Vec<Side> = match &shape.boundary {
            Boundary::Ring { loops } => loops.iter().map(|(_, side)| *side).collect(),
            Boundary::Cap { rim } => vec![rim.1],
            Boundary::Ball | Boundary::Patch { .. } => Vec::new(),
        };

        for side in sides {
            let (toward, other) = match side {
                Side::Region(region) if shape.form == Form::Torus => {
                    let Some((normal, offset)) = planes.get(region).copied().flatten() else {
                        continue;
                    };
                    let along = normal.dot(frame.normal());

                    if along.abs() <= 0.5 {
                        continue;
                    }

                    let height = (offset - normal.dot(frame.origin())) / along;
                    (Toward::Level(height), Meridian::Level(height))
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
                    (Toward::Round(other), *meridian)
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
            }
        }
    }
    found
}

fn settled(
    context: &Context,
    shape: &Shape,
    direction: Vector3,
    planes: &mut [Option<(Vector3, f64)>],
    tangent_fixed: &mut BTreeSet<usize>,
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
    Some(RoundFit::line(origin, frame.normal(), radius, 0.0))
}

fn height(planes: &[Option<(Vector3, f64)>], rim: usize, fit: &RoundFit) -> Option<f64> {
    let (normal, offset) = planes.get(rim).copied().flatten()?;
    let along = normal.dot(fit.axis);

    (along.abs() > 0.5).then(|| (offset - normal.dot(fit.origin)) / along)
}

fn placement(
    context: &Context,
    shape: &Shape,
    fit: RoundFit,
    planes: &[Option<(Vector3, f64)>],
    tangent_fixed: &BTreeSet<usize>,
    fitted: &BTreeMap<usize, RoundFit>,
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
