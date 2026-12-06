use std::collections::{BTreeMap, BTreeSet};

use caditor_geometry::{Point2, Point3, Vector2, Vector3, larger};
use caditor_kernel::{
    BSpline, BSplineSurface, BendError, BendTarget, Curve, Interval, LINEAR_RESOLUTION, SideBend,
    Surface, SurfaceSide,
};

use crate::read::{
    as_spline::round_as_spline,
    fault::Fault,
    graph::{Problem, Read},
    topology::settle_on,
};

const CLEAN: f64 = 0.25 * LINEAR_RESOLUTION;
const BEND_TOLERANCE: f64 = 0.1 * LINEAR_RESOLUTION;
const VERTEX_HELD: f64 = 0.75 * LINEAR_RESOLUTION;
const STUDY_SAMPLES: usize = 32;
const TANGENT_ANGLE: f64 = 1e-2;
const TABLE_PER_SPAN: usize = 8;
const TABLE_MINIMUM: usize = 64;
const NEWTON_STEPS: usize = 40;
const NEWTON_SETTLED: f64 = 1e-14;
const NEWTON_CLOSE: f64 = 1e-10;
const LINE_SIDE: f64 = 1e-6;
const PIN_SNAP: f64 = 1e-3;
const MOST_RESPLINING_PASSES: usize = 4;
const SIDES: [SurfaceSide; 4] = [
    SurfaceSide::VStart,
    SurfaceSide::VEnd,
    SurfaceSide::UStart,
    SurfaceSide::UEnd,
];

pub(crate) struct LooseEdge {
    pub id: u64,
    pub ends: [u64; 2],
    pub curve: Curve,
    pub interval: Interval,
    pub faces: Vec<u64>,
}

pub(crate) struct LooseBody<'a> {
    pub faces: BTreeMap<u64, Surface>,
    pub edges: Vec<LooseEdge>,
    pub vertices: BTreeMap<u64, Point3>,
    pub vertex_faces: &'a BTreeMap<u64, BTreeSet<u64>>,
    pub allowance: f64,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Conformed {
    pub surfaces: BTreeMap<u64, Surface>,
    pub vertices: BTreeMap<u64, Point3>,
    pub edges: BTreeMap<u64, (Curve, Interval)>,
    pub faces_bent: usize,
    pub farthest: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Line {
    fixed_u: bool,
    value: f64,
}

impl Line {
    fn at(self, along: f64) -> Point2 {
        if self.fixed_u {
            Point2::new(self.value, along)
        } else {
            Point2::new(along, self.value)
        }
    }

    fn along(self, uv: Point2) -> f64 {
        if self.fixed_u { uv.y } else { uv.x }
    }

    fn across(self, uv: Point2) -> f64 {
        if self.fixed_u { uv.x } else { uv.y }
    }
}

struct Study {
    faces: [u64; 2],
    feet: [Vec<Point2>; 2],
    lines: [Option<Line>; 2],
    angle: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    Bent { master: u64, slave: u64 },
    Traced,
}

struct FaceLine {
    line: Line,
    edges: Vec<usize>,
    bound: Bound,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Bound {
    Lower,
    Upper,
}

struct Unplaced {
    refusal: Problem,
    round_faces: Vec<Vec<u64>>,
}

struct Placed {
    slave: u64,
    side: SurfaceSide,
    stations: [f64; 2],
}

pub(crate) fn conform(mut body: LooseBody<'_>) -> Read<Conformed> {
    let mut made = BTreeSet::new();
    let mut passes = 0;

    loop {
        let mut studies: Vec<Option<Study>> =
            body.edges.iter().map(|edge| study(&body, edge)).collect();

        let lines = face_lines(&body, &mut studies);

        let Unplaced {
            refusal,
            round_faces,
        } = match placed_vertices(&body, &lines) {
            Ok(vertices) => return bent(&body, &studies, &lines, vertices, &made),
            Err(unplaced) => unplaced,
        };

        passes += 1;
        if passes > MOST_RESPLINING_PASSES {
            return Err(refusal);
        }

        let mut resplined = BTreeMap::new();

        for faces in &round_faces {
            if faces.iter().any(|face| resplined.contains_key(face)) {
                continue;
            }

            if let Some((face, spline)) = faces.iter().find_map(|face| {
                let surface = body.faces.get(face)?;
                round_as_spline(surface, &outline(&body, *face)).map(|spline| (*face, spline))
            }) {
                resplined.insert(face, spline);
            }
        }
        if resplined.is_empty() {
            return Err(refusal);
        }
        for (face, spline) in resplined {
            body.faces.insert(face, Surface::from(spline));
            made.insert(face);
        }
    }
}

fn outline(body: &LooseBody<'_>, face: u64) -> Vec<Point3> {
    body.edges
        .iter()
        .filter(|edge| edge.faces.contains(&face))
        .flat_map(|edge| {
            edge.interval
                .split(STUDY_SAMPLES)
                .map(|parameter| edge.curve.point(parameter))
        })
        .collect()
}

fn bent(
    body: &LooseBody<'_>,
    studies: &[Option<Study>],
    lines: &BTreeMap<u64, Vec<FaceLine>>,
    vertices: BTreeMap<u64, Point3>,
    made: &BTreeSet<u64>,
) -> Read<Conformed> {
    let order = ordered(body, studies)?;
    let rank: BTreeMap<u64, usize> = order
        .iter()
        .enumerate()
        .map(|(index, face)| (*face, index))
        .collect();
    let roles: Vec<Role> = studies
        .iter()
        .map(|study| {
            study
                .as_ref()
                .map_or(Role::Traced, |study| role(body, study, &rank))
        })
        .collect();

    let mut bender = Bender {
        body,
        studies,
        lines,
        roles: &roles,
        vertices: &vertices,
        surfaces: body.faces.clone(),
        placed: BTreeMap::new(),
        bent: made.clone(),
        farthest: 0.0,
    };

    for face in &order {
        bender.bend_face(*face)?;
    }

    let mut edges = BTreeMap::new();

    for (index, placed) in &bender.placed {
        let Some(edge) = body.edges.get(*index) else {
            continue;
        };
        let Some(Surface::BSpline(slave)) = bender.surfaces.get(&placed.slave) else {
            continue;
        };
        let curve = slave
            .side(placed.side)
            .ok_or_else(|| Problem::new(placed.slave, Fault::LostSideWhileBent))?;

        edges.insert(edge.id, oriented(curve, placed.stations, edge.id)?);
    }

    let Bender {
        surfaces,
        bent,
        farthest,
        ..
    } = bender;

    let surfaces: BTreeMap<u64, Surface> = surfaces
        .into_iter()
        .filter(|(face, _)| bent.contains(face))
        .collect();
    Ok(Conformed {
        faces_bent: surfaces.len(),
        surfaces,
        vertices,
        edges,
        farthest,
    })
}

fn oriented(curve: BSpline<Point3>, [start, end]: [f64; 2], id: u64) -> Read<(Curve, Interval)> {
    let backwards = || Problem::new(id, Fault::BackwardsAlongBentFace);

    if start < end {
        let interval = Interval::new(start, end).ok_or_else(backwards)?;

        return Ok((Curve::BSpline(curve), interval));
    }

    let domain = curve.domain();
    let pivot = domain.start() + domain.end();
    let interval = Interval::new(pivot - start, pivot - end).ok_or_else(backwards)?;
    Ok((Curve::BSpline(curve.reversed()), interval))
}

fn spline_of(surface: Option<&Surface>) -> Option<&BSplineSurface> {
    match surface {
        Some(Surface::BSpline(spline)) => Some(spline),
        _ => None,
    }
}

fn feet_on(surface: &Surface, points: &[Point3]) -> Vec<Point2> {
    let mut hint = None;
    points
        .iter()
        .map(|point| {
            let uv = surface.project(*point, hint);

            hint = Some(uv);
            uv
        })
        .collect()
}

fn study(body: &LooseBody<'_>, edge: &LooseEdge) -> Option<Study> {
    let [first, second] = edge.faces.as_slice() else {
        return None;
    };

    if first == second || edge.ends[0] == edge.ends[1] {
        return None;
    }

    let samples: Vec<Point3> = edge
        .interval
        .split(STUDY_SAMPLES)
        .map(|parameter| edge.curve.point(parameter))
        .collect();
    let (a, b) = (body.faces.get(first)?, body.faces.get(second)?);

    let feet = [feet_on(a, &samples), feet_on(b, &samples)];
    let angle = feet[0]
        .iter()
        .zip(&feet[1])
        .filter(|(on_a, on_b)| a.pole_at(**on_a).is_none() && b.pole_at(**on_b).is_none())
        .filter_map(|(on_a, on_b)| {
            let normals = (a.normal(on_a.x, on_a.y)?, b.normal(on_b.x, on_b.y)?);
            Some(normals.0.cross(normals.1).length().min(1.0).asin())
        })
        .fold(0.0, larger);
    let lines = [
        line_of(a, &feet[0], body.allowance),
        line_of(b, &feet[1], body.allowance),
    ];
    Some(Study {
        faces: [*first, *second],
        feet,
        lines,
        angle,
    })
}

fn line_of(surface: &Surface, feet: &[Point2], allowance: f64) -> Option<Line> {
    let Surface::BSpline(spline) = surface else {
        return None;
    };
    let mut best: Option<(f64, Line)> = None;

    for fixed_u in [true, false] {
        let (domain, closed) = if fixed_u {
            (spline.u_domain(), spline.u_period().is_some())
        } else {
            (spline.v_domain(), spline.v_period().is_some())
        };

        if closed || feet.is_empty() {
            continue;
        }

        let probe = Line {
            fixed_u,
            value: 0.0,
        };
        let mean = feet.iter().map(|uv| probe.across(*uv)).sum::<f64>() / feet.len() as f64;
        let deviation = |line: Line| {
            feet.iter()
                .map(|uv| {
                    surface
                        .point_at(line.at(line.along(*uv)))
                        .distance(surface.point_at(*uv))
                })
                .fold(0.0, larger)
        };

        let chosen = [domain.start(), domain.end(), mean]
            .into_iter()
            .map(|value| Line { fixed_u, value })
            .map(|line| (deviation(line), line))
            .find(|(worst, _)| *worst <= allowance);
        if let Some((worst, line)) = chosen
            && best.is_none_or(|(known, _)| worst < known)
        {
            best = Some((worst, line));
        }
    }
    best.map(|(_, line)| line)
}

fn face_lines(body: &LooseBody<'_>, studies: &mut [Option<Study>]) -> BTreeMap<u64, Vec<FaceLine>> {
    let mut lines: BTreeMap<u64, Vec<(Line, Vec<usize>)>> = BTreeMap::new();

    for (index, study) in studies.iter().enumerate() {
        let Some(study) = study else {
            continue;
        };
        for slot in 0..2 {
            let (Some(face), Some(Some(line)), Some(feet)) = (
                study.faces.get(slot),
                study.lines.get(slot),
                study.feet.get(slot),
            ) else {
                continue;
            };
            let Some(surface) = body.faces.get(face) else {
                continue;
            };

            let middle = feet.get(feet.len() / 2).map_or(0.0, |uv| line.along(*uv));
            let known = lines.entry(*face).or_default();
            let same = known.iter_mut().find(|(known, _)| {
                known.fixed_u == line.fixed_u
                    && surface
                        .point_at(known.at(middle))
                        .distance(surface.point_at(line.at(middle)))
                        <= body.allowance
            });
            match same {
                Some((_, edges)) => edges.push(index),
                None => known.push((*line, vec![index])),
            }
        }
    }

    let mut bounding: BTreeMap<u64, Vec<FaceLine>> = BTreeMap::new();
    let mut inner: Vec<(u64, usize)> = Vec::new();

    for (face, found) in lines {
        for (line, edges) in found {
            match bound_of(body, studies, face, line, &edges) {
                Some(bound) => {
                    bounding
                        .entry(face)
                        .or_default()
                        .push(FaceLine { line, edges, bound })
                }
                None => inner.extend(edges.into_iter().map(|index| (face, index))),
            }
        }
    }
    for (face, index) in inner {
        let study = studies.get_mut(index).and_then(Option::as_mut);
        if let Some(study) = study
            && let Some(slot) = slot_of(study, face)
            && let Some(line) = study.lines.get_mut(slot)
        {
            *line = None;
        }
    }
    bounding
}

fn bound_of(
    body: &LooseBody<'_>,
    studies: &[Option<Study>],
    face: u64,
    line: Line,
    edges: &[usize],
) -> Option<Bound> {
    let surface = body.faces.get(&face)?;
    let spline = spline_of(Some(surface))?;

    if let Some(bound) = domain_bound(spline, line) {
        return Some(bound);
    }

    let (mut above, mut below) = (false, false);

    for (index, study) in studies.iter().enumerate() {
        let Some(study) = study else {
            continue;
        };

        if edges.contains(&index) {
            continue;
        }

        let Some(feet) = slot_of(study, face).and_then(|slot| study.feet.get(slot)) else {
            continue;
        };
        for uv in feet {
            let on_line = line.at(line.along(*uv));

            if surface.point_at(*uv).distance(surface.point_at(on_line)) <= body.allowance {
                continue;
            }
            if line.across(*uv) > line.value {
                above = true;
            } else {
                below = true;
            }
        }
    }
    match (above, below) {
        (true, false) => Some(Bound::Lower),
        (false, true) => Some(Bound::Upper),
        _ => None,
    }
}

fn slot_of(study: &Study, face: u64) -> Option<usize> {
    study.faces.iter().position(|known| *known == face)
}

fn ordered(body: &LooseBody<'_>, studies: &[Option<Study>]) -> Read<Vec<u64>> {
    let splines: BTreeSet<u64> = body
        .faces
        .iter()
        .filter(|(_, surface)| matches!(surface, Surface::BSpline(_)))
        .map(|(face, _)| *face)
        .collect();
    let mut after: BTreeMap<u64, BTreeSet<u64>> = BTreeMap::new();
    let mut waiting: BTreeMap<u64, usize> = splines.iter().map(|face| (*face, 0)).collect();

    for study in studies.iter().flatten() {
        if study.angle > TANGENT_ANGLE {
            continue;
        }

        let [a, b] = study.faces;

        if !(splines.contains(&a) && splines.contains(&b)) {
            continue;
        }

        let (master, slave) = match study.lines {
            [None, Some(_)] => (a, b),
            [Some(_), None] => (b, a),
            _ => continue,
        };
        if after.entry(master).or_default().insert(slave)
            && let Some(count) = waiting.get_mut(&slave)
        {
            *count += 1;
        }
    }

    let size = |face: u64| {
        spline_of(body.faces.get(&face)).map_or(0, |spline| spline.control_points().len())
    };
    let mut ready: BTreeSet<(usize, u64)> = waiting
        .iter()
        .filter(|(_, count)| **count == 0)
        .map(|(face, _)| (size(*face), *face))
        .collect();
    let mut order = Vec::with_capacity(splines.len());

    while let Some((_, face)) = ready.pop_first() {
        order.push(face);
        for next in after.get(&face).into_iter().flatten() {
            if let Some(count) = waiting.get_mut(next) {
                *count -= 1;
                if *count == 0 {
                    ready.insert((size(*next), *next));
                }
            }
        }
    }
    if order.len() < splines.len() {
        let stuck = splines
            .iter()
            .find(|face| !order.contains(face))
            .copied()
            .unwrap_or_default();

        return Err(Problem::new(stuck, Fault::GiveWayRing));
    }
    Ok(order)
}

fn role(body: &LooseBody<'_>, study: &Study, rank: &BTreeMap<u64, usize>) -> Role {
    let [a, b] = study.faces;
    let rigid = |face: u64| spline_of(body.faces.get(&face)).is_none();

    if study.angle > TANGENT_ANGLE {
        let on_side = |face: u64, line: Option<Line>| {
            spline_of(body.faces.get(&face))
                .zip(line)
                .is_some_and(|(spline, line)| domain_bound(spline, line).is_some())
        };

        return match study.lines {
            [_, line] if rigid(a) && on_side(b, line) => Role::Bent {
                master: a,
                slave: b,
            },
            [line, _] if rigid(b) && on_side(a, line) => Role::Bent {
                master: b,
                slave: a,
            },
            [first, second] if on_side(a, first) && on_side(b, second) => by_rank(a, b, rank),
            _ => Role::Traced,
        };
    }
    match (rigid(a), rigid(b), study.lines) {
        (true, true, _) => Role::Traced,
        (true, false, [_, Some(_)]) => Role::Bent {
            master: a,
            slave: b,
        },
        (false, true, [Some(_), _]) => Role::Bent {
            master: b,
            slave: a,
        },
        (false, false, [Some(_), Some(_)]) => by_rank(a, b, rank),
        (false, false, [None, Some(_)]) => Role::Bent {
            master: a,
            slave: b,
        },
        (false, false, [Some(_), None]) => Role::Bent {
            master: b,
            slave: a,
        },
        _ => Role::Traced,
    }
}

fn by_rank(a: u64, b: u64, rank: &BTreeMap<u64, usize>) -> Role {
    let first = rank.get(&a).copied().unwrap_or(usize::MAX);
    let second = rank.get(&b).copied().unwrap_or(usize::MAX);
    if first <= second {
        Role::Bent {
            master: a,
            slave: b,
        }
    } else {
        Role::Bent {
            master: b,
            slave: a,
        }
    }
}

fn domain_bound(spline: &BSplineSurface, line: Line) -> Option<Bound> {
    let domain = if line.fixed_u {
        spline.u_domain()
    } else {
        spline.v_domain()
    };
    let tolerance = LINE_SIDE * domain.length();
    if line.value <= domain.start() + tolerance {
        Some(Bound::Lower)
    } else if line.value >= domain.end() - tolerance {
        Some(Bound::Upper)
    } else {
        None
    }
}

fn placed_vertices(
    body: &LooseBody<'_>,
    lines: &BTreeMap<u64, Vec<FaceLine>>,
) -> Result<BTreeMap<u64, Point3>, Unplaced> {
    let on_lines = |face: u64, vertex: u64| {
        lines.get(&face).is_some_and(|lines| {
            lines.iter().any(|line| {
                line.edges.iter().any(|index| {
                    body.edges
                        .get(*index)
                        .is_some_and(|edge| edge.ends.contains(&vertex))
                })
            })
        })
    };
    let mut placed = BTreeMap::new();
    let mut refusal = None;
    let mut round_faces = Vec::new();

    for (vertex, start) in &body.vertices {
        let rigid: Vec<(u64, &Surface)> = body
            .vertex_faces
            .get(vertex)
            .into_iter()
            .flatten()
            .filter(|face| spline_of(body.faces.get(face)).is_none() || !on_lines(**face, *vertex))
            .filter_map(|face| body.faces.get(face).map(|surface| (*face, surface)))
            .collect();
        let surfaces: Vec<Surface> = rigid
            .iter()
            .map(|(_, surface)| (*surface).clone())
            .collect();
        let (point, _) = settle_on(*start, &surfaces, body.allowance);

        let off = surfaces
            .iter()
            .map(|surface| surface.distance(point))
            .fold(0.0, larger);

        if off > VERTEX_HELD {
            let mut round: Vec<(f64, u64)> = rigid
                .iter()
                .filter(|(_, surface)| matches!(surface, Surface::Cylinder(_) | Surface::Cone(_)))
                .map(|(face, surface)| (surface.distance(point), *face))
                .collect();

            round.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.cmp(&a.1)));
            round_faces.push(round.into_iter().map(|(_, face)| face).collect());
            refusal.get_or_insert_with(|| Problem::new(*vertex, Fault::VertexOffBentFaces { off }));
            continue;
        }
        placed.insert(*vertex, point);
    }
    match refusal {
        Some(refusal) => Err(Unplaced {
            refusal,
            round_faces,
        }),
        None => Ok(placed),
    }
}

enum Map {
    Rigid {
        surface: Surface,
        table: Vec<(f64, Point2)>,
        shift: [Vector2; 2],
    },
    Line {
        spline: BSplineSurface,
        line: Line,
        table: Vec<(f64, f64)>,
        shift: [f64; 2],
    },
    Patch {
        spline: BSplineSurface,
        table: Vec<(f64, Point2)>,
        shift: [Vector2; 2],
    },
}

struct Strict {
    map: Map,
    side: BSpline<Point3>,
    range: Interval,
    settled: [Vector3; 2],
}

impl Strict {
    fn point(&self, along: f64) -> Option<Point3> {
        let blend = ((along - self.range.start()) / self.range.length()).clamp(0.0, 1.0);
        self.on_master(along, blend)
            .map(|point| point + self.settled[0].lerp(self.settled[1], blend))
    }

    fn on_master(&self, along: f64, blend: f64) -> Option<Point3> {
        let position = self.side.point(along);
        match &self.map {
            Map::Rigid {
                surface,
                table,
                shift,
            } => {
                let hint = nearest(table, along)?;
                let uv = surface.project(position, Some(hint));
                Some(surface.point_at(uv + shift[0].lerp(shift[1], blend)))
            }
            Map::Line {
                spline,
                line,
                table,
                shift,
            } => {
                let start = nearest(table, along)?;
                let raw = closest_on_line(spline, *line, position, start).unwrap_or_else(|| {
                    line.along(
                        Surface::from(spline.clone()).project(position, Some(line.at(start))),
                    )
                });
                let moved = raw + shift[0] + (shift[1] - shift[0]) * blend;
                let uv = onto_domain(spline, line.at(moved));
                Some(spline.extended_evaluate(uv.x, uv.y).point)
            }
            Map::Patch {
                spline,
                table,
                shift,
            } => {
                let start = nearest(table, along)?;
                let raw = closest_on_patch(spline, position, start).unwrap_or_else(|| {
                    Surface::from(spline.clone()).project(position, Some(start))
                });
                let uv = onto_domain(spline, raw + shift[0].lerp(shift[1], blend));
                Some(spline.extended_evaluate(uv.x, uv.y).point)
            }
        }
    }

    fn crossings(&self) -> Vec<f64> {
        let mut knots = Vec::new();
        let blend =
            |along: f64| ((along - self.range.start()) / self.range.length()).clamp(0.0, 1.0);

        match &self.map {
            Map::Rigid { .. } => {}
            Map::Line {
                spline,
                line,
                table,
                shift,
            } => {
                let values: Vec<(f64, f64)> = table
                    .iter()
                    .map(|(along, t)| {
                        (*along, t + shift[0] + (shift[1] - shift[0]) * blend(*along))
                    })
                    .collect();
                let lines = if line.fixed_u {
                    spline.v_knots()
                } else {
                    spline.u_knots()
                };

                knots.extend(crossed(&values, lines));
            }
            Map::Patch {
                spline,
                table,
                shift,
            } => {
                let moved: Vec<(f64, Point2)> = table
                    .iter()
                    .map(|(along, uv)| (*along, *uv + shift[0].lerp(shift[1], blend(*along))))
                    .collect();
                let us: Vec<(f64, f64)> = moved.iter().map(|(along, uv)| (*along, uv.x)).collect();
                let vs: Vec<(f64, f64)> = moved.iter().map(|(along, uv)| (*along, uv.y)).collect();

                knots.extend(crossed(&us, spline.u_knots()));
                knots.extend(crossed(&vs, spline.v_knots()));
            }
        }
        knots
    }
}

struct Keep {
    side: BSpline<Point3>,
    range: Interval,
    shift: [Vector3; 2],
}

impl Keep {
    fn point(&self, along: f64) -> Option<Point3> {
        let blend = if self.range.length() > 0.0 {
            ((along - self.range.start()) / self.range.length()).clamp(0.0, 1.0)
        } else {
            0.0
        };
        Some(self.side.point(along) + self.shift[0].lerp(self.shift[1], blend))
    }
}

enum Goal {
    Strict(Box<Strict>),
    Keep(Keep),
}

impl Goal {
    fn point(&self, along: f64) -> Option<Point3> {
        match self {
            Self::Strict(strict) => strict.point(along),
            Self::Keep(keep) => keep.point(along),
        }
    }

    fn range(&self) -> Interval {
        match self {
            Self::Strict(strict) => strict.range,
            Self::Keep(keep) => keep.range,
        }
    }
}

fn nearest<T: Copy>(table: &[(f64, T)], along: f64) -> Option<T> {
    let after = table.partition_point(|(known, _)| *known <= along);
    let candidates = [after.checked_sub(1), Some(after)];
    candidates
        .into_iter()
        .flatten()
        .filter_map(|index| table.get(index))
        .min_by(|a, b| (a.0 - along).abs().total_cmp(&(b.0 - along).abs()))
        .map(|(_, value)| *value)
}

fn crossed(values: &[(f64, f64)], knots: &[f64]) -> Vec<f64> {
    let mut found = Vec::new();
    let mut distinct: Vec<(f64, usize)> = Vec::new();

    for knot in knots {
        match distinct.last_mut() {
            Some((value, count)) if *value == *knot => *count += 1,
            _ => distinct.push((*knot, 1)),
        }
    }
    for (knot, multiplicity) in distinct {
        for pair in values.windows(2) {
            let [(a_along, a), (b_along, b)] = pair else {
                continue;
            };
            if (a - knot) * (b - knot) < 0.0 {
                let along = a_along + (b_along - a_along) * (knot - a) / (b - a);

                found.extend(std::iter::repeat_n(along, multiplicity));
            }
        }
    }
    found
}

fn onto_domain(spline: &BSplineSurface, uv: Point2) -> Point2 {
    Point2::new(spline.u_domain().clamp(uv.x), spline.v_domain().clamp(uv.y))
}

fn closest_on_line(spline: &BSplineSurface, line: Line, point: Point3, start: f64) -> Option<f64> {
    let mut along = start;
    let mut last_step = f64::INFINITY;

    for _ in 0..NEWTON_STEPS {
        let uv = line.at(along);
        let at = spline.extended_evaluate(uv.x, uv.y);
        let (first, second) = if line.fixed_u {
            (at.dv, at.dvv)
        } else {
            (at.du, at.duu)
        };
        let offset = at.point - point;
        let speed = first.dot(first);

        let curvature = speed + offset.dot(second);

        if speed.is_nan() || speed <= 0.0 {
            return None;
        }

        let step = offset.dot(first) / if curvature > 0.0 { curvature } else { speed };

        along -= step;
        last_step = step.abs();
        if last_step <= NEWTON_SETTLED * (1.0 + along.abs()) {
            break;
        }
    }
    (along.is_finite() && last_step <= NEWTON_CLOSE * (1.0 + along.abs())).then_some(along)
}

fn closest_on_patch(spline: &BSplineSurface, point: Point3, start: Point2) -> Option<Point2> {
    let mut uv = start;
    let mut last_step = f64::INFINITY;

    for _ in 0..NEWTON_STEPS {
        let at = spline.extended_evaluate(uv.x, uv.y);
        let offset = at.point - point;

        let gradient = Vector2::new(at.du.dot(offset), at.dv.dot(offset));
        let mut uu = at.du.dot(at.du) + at.duu.dot(offset);
        let mut uv_term = at.du.dot(at.dv) + at.duv.dot(offset);
        let mut vv = at.dv.dot(at.dv) + at.dvv.dot(offset);

        let mut determinant = uu * vv - uv_term * uv_term;

        if !(determinant > 0.0 && uu > 0.0) {
            uu = at.du.dot(at.du);
            uv_term = at.du.dot(at.dv);
            vv = at.dv.dot(at.dv);
            determinant = uu * vv - uv_term * uv_term;
            if !(determinant > 0.0 && uu > 0.0) {
                return None;
            }
        }

        let step = Vector2::new(
            (vv * gradient.x - uv_term * gradient.y) / determinant,
            (uu * gradient.y - uv_term * gradient.x) / determinant,
        );

        uv -= step;
        last_step = step.length();
        if last_step <= NEWTON_SETTLED * (1.0 + uv.length()) {
            break;
        }
    }
    (uv.is_finite() && last_step <= NEWTON_CLOSE * (1.0 + uv.length())).then_some(uv)
}

struct Bender<'b, 'a> {
    body: &'b LooseBody<'a>,
    studies: &'b [Option<Study>],
    lines: &'b BTreeMap<u64, Vec<FaceLine>>,
    roles: &'b [Role],
    vertices: &'b BTreeMap<u64, Point3>,
    surfaces: BTreeMap<u64, Surface>,
    placed: BTreeMap<usize, Placed>,
    bent: BTreeSet<u64>,
    farthest: f64,
}

struct Fitting {
    line: usize,
    side: SurfaceSide,
}

impl Bender<'_, '_> {
    fn edge_vertices(&self, index: usize) -> Option<[u64; 2]> {
        self.body.edges.get(index).map(|edge| edge.ends)
    }

    fn line_vertices(&self, line: &FaceLine) -> BTreeSet<u64> {
        line.edges
            .iter()
            .filter_map(|index| self.edge_vertices(*index))
            .flatten()
            .collect()
    }

    fn is_slave(&self, face: u64, index: usize) -> bool {
        matches!(self.roles.get(index), Some(Role::Bent { slave, .. }) if *slave == face)
    }

    fn bend_face(&mut self, face: u64) -> Read<()> {
        let Some(spline) = spline_of(self.surfaces.get(&face)).cloned() else {
            return Ok(());
        };
        let Some(lines) = self.lines.get(&face) else {
            return Ok(());
        };
        let surface = Surface::from(spline.clone());

        let fits: Vec<usize> = lines
            .iter()
            .enumerate()
            .filter(|(_, line)| {
                line.edges.iter().any(|index| self.is_slave(face, *index))
                    || self.line_vertices(line).iter().any(|vertex| {
                        self.vertices.get(vertex).is_some_and(|point| {
                            off_line(&surface, line.line, *point) > BEND_TOLERANCE
                        })
                    })
            })
            .map(|(index, _)| index)
            .collect();

        if fits.is_empty() {
            return Ok(());
        }

        let (restricted, sides) = restricted(face, &spline, lines, &fits)?;
        let mut current = restricted;
        let mut corners = [false; 4];

        for side in SIDES {
            let Some(fitting) = sides.iter().find(|fitting| fitting.side == side) else {
                continue;
            };
            let Some(line) = lines.get(fitting.line) else {
                continue;
            };

            current =
                self.bend_side(face, current, (lines, line), fitting, &sides, &mut corners)?;
        }
        self.surfaces.insert(face, Surface::from(current));
        self.bent.insert(face);
        Ok(())
    }

    fn bend_side(
        &mut self,
        face: u64,
        surface: BSplineSurface,
        (lines, line): (&[FaceLine], &FaceLine),
        fitting: &Fitting,
        sides: &[Fitting],
        corners: &mut [bool; 4],
    ) -> Read<BSplineSurface> {
        let side = fitting.side;
        let curve = surface
            .side(side)
            .ok_or_else(|| Problem::new(face, Fault::SideUnfollowable))?;
        let domain = curve.domain();

        let stations = self.stations(&curve, lines, line, side, sides);
        let closed = if side.along_u() {
            surface.u_period().is_some()
        } else {
            surface.v_period().is_some()
        };
        let mut ranges: Vec<(Interval, usize)> = Vec::new();

        for index in &line.edges {
            let Some(edge) = self.body.edges.get(*index) else {
                continue;
            };
            let [start, end] = edge.ends;

            let (Some(a), Some(b)) = (stations.get(&start), stations.get(&end)) else {
                continue;
            };

            let [a, b] = if closed {
                around_closed_side(&shape_of(&curve), edge, [*a, *b])
            } else {
                [*a, *b]
            };

            let range = Interval::new(a.min(b), a.max(b))
                .ok_or_else(|| Problem::new(face, Fault::EdgeOfNoLengthAlongSide))?;

            ranges.push((range, *index));
            if self.is_slave(face, *index) {
                self.placed.insert(
                    *index,
                    Placed {
                        slave: face,
                        side,
                        stations: [a, b],
                    },
                );
            }
        }
        ranges.sort_by(|a, b| a.0.start().total_cmp(&b.0.start()));
        if ranges
            .windows(2)
            .any(|pair| matches!(pair, [a, b] if b.0.start() < a.0.end()))
        {
            return Err(Problem::new(face, Fault::EdgesOverlapAlongSide));
        }

        let pins: Vec<(f64, Point3)> = stations
            .iter()
            .filter_map(|(vertex, along)| self.vertices.get(vertex).map(|point| (*along, *point)))
            .flat_map(|(along, point)| {
                let other = (closed && (along == domain.start() || along == domain.end()))
                    .then_some(domain.start() + domain.end() - along);
                std::iter::once((along, point)).chain(other.map(|other| (other, point)))
            })
            .collect();
        let shift_at = |along: f64| -> Vector3 {
            pins.iter()
                .find(|(known, _)| *known == along)
                .map_or(Vector3::ZERO, |(_, point)| *point - curve.point(along))
        };
        let mut goals: Vec<Goal> = Vec::new();
        let mut cursor = domain.start();
        let mut previous = shift_at(domain.start());

        for (range, index) in &ranges {
            let (start, end) = (shift_at(range.start()), shift_at(range.end()));

            if range.start() > cursor
                && let Some(gap) = Interval::new(cursor, range.start())
            {
                goals.push(Goal::Keep(Keep {
                    side: curve.clone(),
                    range: gap,
                    shift: [
                        if cursor == domain.start() {
                            start
                        } else {
                            previous
                        },
                        start,
                    ],
                }));
            }

            let goal = match self.roles.get(*index) {
                Some(Role::Bent { master, slave }) if *slave == face => Goal::Strict(Box::new(
                    self.strict(face, *master, *index, &curve, *range, &pins)?,
                )),
                _ => Goal::Keep(Keep {
                    side: curve.clone(),
                    range: *range,
                    shift: [start, end],
                }),
            };

            goals.push(goal);
            cursor = range.end();
            previous = end;
        }
        if cursor < domain.end()
            && let Some(gap) = Interval::new(cursor, domain.end())
        {
            goals.push(Goal::Keep(Keep {
                side: curve.clone(),
                range: gap,
                shift: [previous, previous],
            }));
        }

        let knots: Vec<f64> = goals
            .iter()
            .filter_map(|goal| match goal {
                Goal::Strict(strict) => Some(strict.crossings()),
                Goal::Keep(_) => None,
            })
            .flatten()
            .collect();
        let mut moved = 0.0f64;

        for goal in &goals {
            if let Goal::Strict(strict) = goal {
                for along in strict_samples(strict) {
                    if let Some(target) = strict.point(along) {
                        moved = moved.max(target.distance(curve.point(along)));
                    }
                }
            }
        }
        for (along, point) in &pins {
            moved = moved.max(point.distance(curve.point(*along)));
        }
        if moved > self.body.allowance {
            return Err(Problem::new(face, Fault::BendsBeyondPrecision));
        }
        self.farthest = self.farthest.max(moved);

        let closures: Vec<Box<dyn Fn(f64) -> Option<Point3> + '_>> = goals
            .iter()
            .map(|goal| Box::new(move |along: f64| goal.point(along)) as Box<_>)
            .collect();
        let targets: Vec<BendTarget<'_>> = goals
            .iter()
            .zip(&closures)
            .map(|(goal, closure)| BendTarget {
                range: goal.range(),
                point: closure.as_ref(),
                strict: matches!(goal, Goal::Strict(_)),
            })
            .collect();
        let held = corner_slots(side).map(|slot| corners.get(slot).copied().unwrap_or(false));

        let bend = SideBend {
            side,
            targets,
            pins: pins.clone(),
            knots,
            held,
        };
        let bent = surface
            .bent_side(&bend, BEND_TOLERANCE)
            .map_err(|error| bend_problem(face, &error))?;

        for slot in corner_slots(side) {
            if let Some(corner) = corners.get_mut(slot) {
                *corner = true;
            }
        }
        Ok(bent.surface)
    }

    fn stations(
        &self,
        curve: &BSpline<Point3>,
        lines: &[FaceLine],
        line: &FaceLine,
        side: SurfaceSide,
        sides: &[Fitting],
    ) -> BTreeMap<u64, f64> {
        let domain = curve.domain();
        let shape = Curve::BSpline(curve.clone());
        let mut stations = BTreeMap::new();

        for vertex in self.line_vertices(line) {
            let Some(point) = self.vertices.get(&vertex) else {
                continue;
            };
            let corner = sides
                .iter()
                .filter(|other| other.side.along_u() != side.along_u())
                .find(|other| {
                    lines
                        .get(other.line)
                        .is_some_and(|other| self.line_vertices(other).contains(&vertex))
                })
                .map(|other| {
                    if other.side.at_start() {
                        domain.start()
                    } else {
                        domain.end()
                    }
                });

            let along = match corner {
                Some(end) => end,
                None => snapped(curve, shape.closest_parameter(*point, domain)),
            };

            stations.insert(vertex, along);
        }
        stations
    }

    fn strict(
        &self,
        face: u64,
        master: u64,
        index: usize,
        curve: &BSpline<Point3>,
        range: Interval,
        pins: &[(f64, Point3)],
    ) -> Read<Strict> {
        let missing = || Problem::new(face, Fault::FaceUnmatched);
        let surface = self.surfaces.get(&master).cloned().ok_or_else(missing)?;
        let pinned = |along: f64| {
            pins.iter()
                .find(|(known, _)| *known == along)
                .map(|(_, point)| *point)
                .unwrap_or_else(|| curve.point(along))
        };
        let ends = [pinned(range.start()), pinned(range.end())];
        let stations = table_stations(curve, range);
        let line = self
            .studies
            .get(index)
            .and_then(Option::as_ref)
            .and_then(|study| {
                let slot = slot_of(study, master)?;
                let line = (*study.lines.get(slot)?)?;
                let lines = self.lines.get(&master)?;
                lines
                    .iter()
                    .find(|known| known.edges.contains(&index))
                    .map(|known| Line {
                        fixed_u: line.fixed_u,
                        value: known.line.value,
                    })
            });

        let map = match (&surface, line) {
            (Surface::BSpline(spline), Some(line)) => {
                let first = curve.point(range.start());
                let seed = line.along(surface.project(first, None));

                let mut previous =
                    closest_on_line(spline, line, first, seed).ok_or_else(missing)?;
                let mut table = Vec::with_capacity(stations.len());

                for along in &stations {
                    previous = closest_on_line(spline, line, curve.point(*along), previous)
                        .ok_or_else(missing)?;
                    table.push((*along, previous));
                }

                let raw = [
                    table.first().map(|(_, t)| *t).ok_or_else(missing)?,
                    table.last().map(|(_, t)| *t).ok_or_else(missing)?,
                ];
                let wanted = [
                    closest_on_line(spline, line, ends[0], raw[0]).ok_or_else(missing)?,
                    closest_on_line(spline, line, ends[1], raw[1]).ok_or_else(missing)?,
                ];
                Map::Line {
                    spline: BSplineSurface::clone(spline),
                    line,
                    table,
                    shift: [wanted[0] - raw[0], wanted[1] - raw[1]],
                }
            }
            (Surface::BSpline(spline), None) => {
                let first = curve.point(range.start());
                let mut previous = closest_on_patch(spline, first, surface.project(first, None))
                    .ok_or_else(missing)?;
                let mut table = Vec::with_capacity(stations.len());

                for along in &stations {
                    previous = closest_on_patch(spline, curve.point(*along), previous)
                        .ok_or_else(missing)?;
                    table.push((*along, previous));
                }

                let raw = [
                    table.first().map(|(_, uv)| *uv).ok_or_else(missing)?,
                    table.last().map(|(_, uv)| *uv).ok_or_else(missing)?,
                ];
                let wanted = [
                    closest_on_patch(spline, ends[0], raw[0]).ok_or_else(missing)?,
                    closest_on_patch(spline, ends[1], raw[1]).ok_or_else(missing)?,
                ];
                Map::Patch {
                    spline: BSplineSurface::clone(spline),
                    table,
                    shift: [wanted[0] - raw[0], wanted[1] - raw[1]],
                }
            }
            (rigid, _) => {
                let mut hint = None;
                let mut table = Vec::with_capacity(stations.len());

                for along in &stations {
                    let uv = rigid.project(curve.point(*along), hint);

                    hint = Some(uv);
                    table.push((*along, uv));
                }

                let raw = [
                    table.first().map(|(_, uv)| *uv).ok_or_else(missing)?,
                    table.last().map(|(_, uv)| *uv).ok_or_else(missing)?,
                ];
                let wanted = [
                    rigid.project(ends[0], Some(raw[0])),
                    rigid.project(ends[1], Some(raw[1])),
                ];
                Map::Rigid {
                    surface: rigid.clone(),
                    table,
                    shift: [wanted[0] - raw[0], wanted[1] - raw[1]],
                }
            }
        };
        let mut strict = Strict {
            map,
            side: curve.clone(),
            range,
            settled: [Vector3::ZERO; 2],
        };

        let reached = [
            strict.on_master(range.start(), 0.0).ok_or_else(missing)?,
            strict.on_master(range.end(), 1.0).ok_or_else(missing)?,
        ];
        let settled = [ends[0] - reached[0], ends[1] - reached[1]];

        if settled.iter().any(|offset| offset.length() > CLEAN) {
            return Err(Problem::new(face, Fault::CornerOffBentFace));
        }
        strict.settled = settled;
        Ok(strict)
    }
}

fn table_stations(curve: &BSpline<Point3>, range: Interval) -> Vec<f64> {
    let mut breaks: Vec<f64> = curve
        .breakpoints()
        .into_iter()
        .filter(|knot| *knot > range.start() && *knot < range.end())
        .chain([range.start(), range.end()])
        .collect();

    breaks.sort_by(f64::total_cmp);
    breaks.dedup();

    let per_span = TABLE_PER_SPAN.max(TABLE_MINIMUM / breaks.len().max(1));
    let mut stations = Vec::with_capacity(breaks.len() * per_span);

    for pair in breaks.windows(2) {
        let [start, end] = pair else {
            continue;
        };
        for step in 0..per_span {
            stations.push(start + (end - start) * step as f64 / per_span as f64);
        }
    }
    stations.push(range.end());
    stations
}

fn strict_samples(strict: &Strict) -> Vec<f64> {
    match &strict.map {
        Map::Rigid { table, .. } | Map::Patch { table, .. } => {
            table.iter().map(|(along, _)| *along).collect()
        }
        Map::Line { table, .. } => table.iter().map(|(along, _)| *along).collect(),
    }
}

fn shape_of(curve: &BSpline<Point3>) -> Curve {
    Curve::BSpline(curve.clone())
}

fn around_closed_side(side: &Curve, edge: &LooseEdge, [a, b]: [f64; 2]) -> [f64; 2] {
    let Some(domain) = side.domain().bounded() else {
        return [a, b];
    };
    let middle = side.closest_parameter(edge.curve.point(edge.interval.middle()), domain);
    let at_seam = |along: f64| along == domain.start() || along == domain.end();

    let seam_towards = |other: f64| {
        if middle > other {
            domain.end()
        } else {
            domain.start()
        }
    };
    match (at_seam(a), at_seam(b)) {
        (true, false) => [seam_towards(b), b],
        (false, true) => [a, seam_towards(a)],
        _ => [a, b],
    }
}

fn snapped(curve: &BSpline<Point3>, along: f64) -> f64 {
    let breaks = curve.breakpoints();
    let after = breaks.partition_point(|knot| *knot <= along);

    let below = after
        .checked_sub(1)
        .and_then(|index| breaks.get(index))
        .copied();
    let above = breaks.get(after).copied();

    let (Some(below), Some(above)) = (below, above) else {
        return along;
    };

    let reach = PIN_SNAP * (above - below);
    if along - below <= reach {
        below
    } else if above - along <= reach {
        above
    } else {
        along
    }
}

fn off_line(surface: &Surface, line: Line, point: Point3) -> f64 {
    let Surface::BSpline(spline) = surface else {
        return 0.0;
    };
    let seed = line.along(surface.project(point, None));
    let domain = if line.fixed_u {
        spline.v_domain()
    } else {
        spline.u_domain()
    };
    closest_on_line(spline, line, point, seed)
        .map(|along| line.at(domain.clamp(along)))
        .map_or(f64::INFINITY, |uv| surface.point_at(uv).distance(point))
}

fn corner_slots(side: SurfaceSide) -> [usize; 2] {
    match side {
        SurfaceSide::VStart => [0, 1],
        SurfaceSide::VEnd => [2, 3],
        SurfaceSide::UStart => [0, 2],
        SurfaceSide::UEnd => [1, 3],
    }
}

fn restricted(
    face: u64,
    spline: &BSplineSurface,
    lines: &[FaceLine],
    fits: &[usize],
) -> Read<(BSplineSurface, Vec<Fitting>)> {
    let (mut u, mut v) = (spline.u_domain(), spline.v_domain());
    let mut sides: Vec<Fitting> = Vec::with_capacity(fits.len());

    for index in fits {
        let Some(line) = lines.get(*index) else {
            continue;
        };
        let bound = &line.bound;
        let domain = if line.line.fixed_u { &mut u } else { &mut v };
        let tolerance = LINE_SIDE * domain.length();
        let value = line.line.value;

        let narrowed = match bound {
            Bound::Lower if value <= domain.start() + tolerance => Some(*domain),
            Bound::Upper if value >= domain.end() - tolerance => Some(*domain),
            Bound::Lower => Interval::new(value, domain.end()),
            Bound::Upper => Interval::new(domain.start(), value),
        };

        *domain = narrowed.ok_or_else(|| Problem::new(face, Fault::NoRoomBetweenLines))?;

        let side = match (line.line.fixed_u, bound) {
            (true, Bound::Lower) => SurfaceSide::UStart,
            (true, Bound::Upper) => SurfaceSide::UEnd,
            (false, Bound::Lower) => SurfaceSide::VStart,
            (false, Bound::Upper) => SurfaceSide::VEnd,
        };

        if sides.iter().any(|known| known.side == side) {
            return Err(Problem::new(face, Fault::TwoLinesBoundOneSide));
        }
        sides.push(Fitting { line: *index, side });
    }

    let piece = if u == spline.u_domain() && v == spline.v_domain() {
        spline.clone()
    } else {
        spline
            .restricted(u, v)
            .ok_or_else(|| Problem::new(face, Fault::NotCutDownToEdges))?
    };
    Ok((piece, sides))
}

fn bend_problem(face: u64, error: &BendError) -> Problem {
    match error {
        BendError::Cancelled => Problem::new(face, Fault::BendCancelled),
        other => Problem::new(face, Fault::NotBent(other.clone())),
    }
}
