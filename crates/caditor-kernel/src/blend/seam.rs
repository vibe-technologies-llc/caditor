use std::{
    collections::{BTreeMap, BTreeSet},
    slice,
};

use caditor_geometry::{Point2, Point3, Vector3};

use super::{
    BlendShape, Blended, DIRECTION_TOLERANCE, End, Meeting, TANGENT_CONTINUITY, Topology,
    edge_faces, face_normal, face_set,
    general::{ARC_FIT, FIRST_STATIONS, FOOT_FIT, MAX_STATIONS},
    is_straight, leaving, meeting_at,
    rounding::RoundingError,
    section::{Blend, Section, SectionCurve, Side},
    smooth_within,
    station::{Contact, Cross, Request, SectionPlane, Sides, cross, rolled_ball},
};
use crate::{
    bspline::BSpline,
    curve::{BSplineCurve, Curve},
    error::GeometryError,
    interrupt::{self, Interrupted},
    interval::Interval,
    naming::{EdgeName, FaceName, FaceOrigin, VertexName},
    sense::Sense,
    surface::{BSplineSurface, Surface},
    tolerance::LINEAR_RESOLUTION,
    topology::{
        BuildError, CoedgeId, EdgeId, FaceContainment, FaceId, LoopId, Pcurve, Solid, SolidBuilder,
        SolidClassifier, VertexId, fit_pcurve,
    },
};

const CUBIC: usize = 3;
const ARC_KNOTS: [f64; 6] = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
const CHORD_KNOTS: [f64; 4] = [0.0, 0.0, 1.0, 1.0];
const ON_SURFACE: f64 = 10.0 * LINEAR_RESOLUTION;
const BISECTIONS: usize = 64;

pub(super) struct Search<'a> {
    pub solid: &'a Solid,
    pub topology: &'a Topology,
    pub classifier: &'a SolidClassifier<'a>,
    pub chosen: &'a BTreeSet<EdgeId>,
    pub feature: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Across {
    Arc,
    Chord,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Ball {
    pub radius: f64,
    pub across: Across,
}

impl Ball {
    pub(super) fn of(shape: BlendShape, section: &Section, blend: &Blend) -> Option<Self> {
        if let BlendShape::Fillet { radius } = shape {
            return Some(Self {
                radius,
                across: Across::Arc,
            });
        }

        let [first, second] = &section.sides;

        if [first, second]
            .iter()
            .any(|side| !matches!(side.curve, SectionCurve::Line))
        {
            return None;
        }

        let [near, far] = blend.feet.map(|foot| foot.distance(section.corner));

        if (near - far).abs() > LINEAR_RESOLUTION {
            return None;
        }

        let cosine = first.inward.dot(second.inward).clamp(-1.0, 1.0);
        let radius = 0.5 * (near + far) * ((1.0 - cosine) / (1.0 + cosine)).sqrt();
        (radius.is_finite() && radius > LINEAR_RESOLUTION).then_some(Self {
            radius,
            across: Across::Chord,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Seam {
    pub edge: EdgeId,
    extension: f64,
    corner: Point3,
    tip: Point3,
    feet: [BSplineCurve; 2],
    surface: Surface,
    sense: Sense,
    name: FaceName,
    origin: FaceOrigin,
}

struct Leaving {
    seam: EdgeId,
    faces: [FaceId; 2],
    same: [bool; 2],
    from: f64,
    to: f64,
    tip: Point3,
    onto: Onto,
}

struct Onto {
    start: Point3,
    out: Vector3,
    corner: Point3,
    extension: f64,
}

fn reached_along(
    solid: &Solid,
    vertex: VertexId,
    (corner, out): (Point3, Vector3),
    beside: EdgeId,
    foot: Point3,
) -> Option<f64> {
    let into = -leaving(solid, beside, vertex)?;
    let length = solid
        .edge(beside)
        .map(|edge| edge.curve().length(edge.interval()))?;
    let offset = foot - corner;
    let across = out.cross(into);
    let squared = across.length_squared();

    if squared <= DIRECTION_TOLERANCE {
        return None;
    }

    let along = -offset.cross(into).dot(across) / squared;
    let reached = offset + out * along;
    let on_beside = reached.dot(into);

    let off_line = reached.distance(into * on_beside);

    (off_line <= ON_SURFACE && on_beside > 0.0 && on_beside < length).then_some(along)
}

fn crossing_the_square(
    curve: &Curve,
    (from, to): (f64, f64),
    start: Point3,
    out: Vector3,
) -> Option<Point3> {
    let ahead_of_start = |parameter: f64| (curve.point(parameter) - start).dot(out);
    let (mut behind, mut ahead) = (from, to);

    if ahead_of_start(behind) >= 0.0 || ahead_of_start(ahead) <= 0.0 {
        return None;
    }

    for _ in 0..BISECTIONS {
        let middle = 0.5 * (behind + ahead);

        if ahead_of_start(middle) < 0.0 {
            behind = middle;
        } else {
            ahead = middle;
        }
    }
    Some(curve.point(0.5 * (behind + ahead)))
}

fn onto_the_seam(
    search: &Search<'_>,
    blended: &Blended,
    (vertex, seam): (VertexId, EdgeId),
    (corner, out): (Point3, Vector3),
    feet: [Point3; 2],
) -> Option<Onto> {
    let solid = search.solid;
    let beside: Vec<EdgeId> = search
        .topology
        .edges_at(vertex)
        .iter()
        .filter(|edge| **edge != blended.edge && **edge != seam)
        .copied()
        .collect();

    let mut reached = Vec::with_capacity(2);

    for (face, foot) in blended.faces.iter().zip(feet) {
        let mut on_face = beside
            .iter()
            .filter(|edge| face_set(solid, **edge).contains(face));

        let (Some(edge), None) = (on_face.next(), on_face.next()) else {
            return None;
        };

        reached.push(reached_along(solid, vertex, (corner, out), *edge, foot)?);
    }

    let [first, second] = reached[..] else {
        return None;
    };

    if (first - second).abs() > LINEAR_RESOLUTION {
        return None;
    }

    let along = 0.5 * (first + second);
    let start = corner + out * along;

    if along.abs() <= LINEAR_RESOLUTION {
        return Some(Onto {
            start: corner,
            out,
            corner,
            extension: 0.0,
        });
    }

    let cap_corner = if along < 0.0 {
        start
    } else {
        let definition = solid.edge(seam)?;
        let interval = definition.interval();

        let towards_tip = if definition.start() == vertex {
            (interval.start(), interval.end())
        } else {
            (interval.end(), interval.start())
        };
        crossing_the_square(definition.curve(), towards_tip, start, out)?
    };
    Some(Onto {
        start,
        out,
        corner: cap_corner,
        extension: along,
    })
}

fn leaving_seam(
    search: &Search<'_>,
    blended: &Blended,
    feet: [Point3; 2],
    vertex: VertexId,
) -> Option<Leaving> {
    let solid = search.solid;
    let corner = solid.vertex(vertex)?.point();
    let out = leaving(solid, blended.edge, vertex)?;
    let others: Vec<EdgeId> = search
        .topology
        .edges_at(vertex)
        .iter()
        .filter(|other| **other != blended.edge)
        .copied()
        .collect();

    let mut continuing = others.iter().filter(|other| {
        leaving(solid, **other, vertex)
            .is_some_and(|direction| direction.dot(out) <= -1.0 + TANGENT_CONTINUITY)
    });

    let (Some(seam), None) = (continuing.next().copied(), continuing.next()) else {
        return None;
    };

    let straight_and_smooth = others.iter().filter(|other| **other != seam).all(|other| {
        is_straight(solid, *other) && meeting_at(solid, *other, corner) == Some(Meeting::Smooth)
    });
    let sharp_alike = meeting_at(solid, seam, corner) == Some(Meeting::sharp(blended.convex));

    if search.chosen.contains(&seam) || !straight_and_smooth || !sharp_alike {
        return None;
    }

    let sides = edge_faces(solid, seam);
    let [(first, first_same), (second, second_same)] = sides[..] else {
        return None;
    };
    let [own_first, own_second] = blended.faces;

    let own = [
        face_normal(solid, own_first, corner)?,
        face_normal(solid, own_second, corner)?,
    ];
    let rises_from = |face: FaceId| -> Option<usize> {
        let normal = face_normal(solid, face, corner)?;
        own.iter().position(|own| smooth_within(*own, normal))
    };

    if blended.faces.contains(&first) || blended.faces.contains(&second) {
        return None;
    }

    if rises_from(first)? == rises_from(second)? {
        return None;
    }

    let definition = solid.edge(seam)?;
    let interval = definition.interval();

    let (from, to, far) = if definition.start() == vertex {
        (interval.start(), interval.end(), definition.end())
    } else {
        (interval.end(), interval.start(), definition.start())
    };
    let tip = solid.vertex(far)?.point();
    let vanishes = smooth_within(
        face_normal(solid, first, tip)?,
        face_normal(solid, second, tip)?,
    );

    if !vanishes {
        return None;
    }
    Some(Leaving {
        seam,
        faces: [first, second],
        same: [first_same, second_same],
        from,
        to,
        tip,
        onto: onto_the_seam(search, blended, (vertex, seam), (corner, out), feet)?,
    })
}

struct Rolling<'a> {
    search: &'a Search<'a>,
    leaving: Leaving,
    radius: f64,
    across: Across,
    convex: bool,
}

struct Spine {
    from: Point3,
    to: Point3,
    along: Vector3,
}

impl Rolling<'_> {
    fn clear_of_its_faces(&self, cross: &Cross) -> bool {
        cross.center.is_some_and(|center| {
            self.leaving.faces.iter().all(|face| {
                self.search
                    .solid
                    .face(*face)
                    .is_some_and(|face| face.surface().distance(center) >= self.radius - ON_SURFACE)
            })
        })
    }

    fn started(&self) -> Option<Cross> {
        let solid = self.search.solid;
        let Leaving {
            seam,
            faces: [first, second],
            same,
            from,
            to,
            ..
        } = &self.leaving;

        let derivatives = solid.edge(*seam)?.curve().evaluate(*from);
        let along = derivatives.first.try_normalize()?;
        let mut inward = [Vector3::ZERO; 2];

        for ((slot, face), same) in inward.iter_mut().zip([*first, *second]).zip(same) {
            *slot = face_normal(solid, face, derivatives.point)?
                .cross(if *same { along } else { -along })
                .try_normalize()?;
        }

        let onto = &self.leaving.onto;
        let (tangent, bend) = if onto.extension != 0.0 {
            (onto.out, Vector3::ZERO)
        } else {
            (
                if to >= from { along } else { -along },
                derivatives.curvature().unwrap_or(Vector3::ZERO),
            )
        };

        let sides = Sides {
            solid,
            classifier: self.search.classifier,
            candidates: [slice::from_ref(first), slice::from_ref(second)],
            convex: self.convex,
        };
        let request = Request {
            point: onto.start,
            tangent,
            inward,
            shape: BlendShape::Fillet {
                radius: self.radius,
            },
            measured_on: Side::First,
            bend,
            plane: SectionPlane::SquareToEdge,
        };
        cross(&sides, &request)
            .ok()
            .filter(|found| found.inside == [true, true] && self.clear_of_its_faces(found))
    }

    fn onward(&self, spine: &Spine, fraction: f64, previous: &Cross) -> Option<Cross> {
        let point = spine.from + (spine.to - spine.from) * fraction;
        let (feet, center) = rolled_ball(
            self.search.solid,
            self.leaving.faces,
            previous.feet.map(|foot| foot.uv),
            (point, spine.along),
            self.radius,
            self.convex,
        )?;
        let inside = feet.iter().all(|foot| {
            matches!(
                self.search.classifier.point_in_face(foot.face, foot.uv),
                Some(FaceContainment::Inside | FaceContainment::OnBoundary)
            )
        });

        let found = Cross {
            point,
            tangent: spine.along,
            feet,
            center: Some(center),
            inside: [true, true],
            bend: Vector3::ZERO,
        };
        (inside && self.clear_of_its_faces(&found)).then_some(found)
    }

    fn vanished(&self) -> Option<Cross> {
        let solid = self.search.solid;
        let Leaving {
            seam,
            faces,
            from,
            to,
            tip,
            ..
        } = &self.leaving;

        let derivatives = solid.edge(*seam)?.curve().evaluate(*to);
        let along = derivatives.first.try_normalize()?;
        let mut feet = Vec::with_capacity(2);

        for face in faces {
            let surface = solid.face(*face)?.surface();

            feet.push(Contact {
                face: *face,
                uv: surface.project(*tip, None),
                point: *tip,
                normal: face_normal(solid, *face, *tip)?,
            });
        }

        let [first, second] = feet[..] else {
            return None;
        };
        let toward_center = if self.convex {
            -self.radius
        } else {
            self.radius
        };
        Some(Cross {
            point: *tip,
            tangent: if to >= from { along } else { -along },
            feet: [first, second],
            center: Some(*tip + first.normal * toward_center),
            inside: [true, true],
            bend: derivatives.curvature().unwrap_or(Vector3::ZERO),
        })
    }
}

fn arc_of(cross: &Cross) -> Option<(Point3, f64)> {
    cross.arc().or_else(|| {
        let [first, second] = cross.feet.map(|foot| foot.point);
        (first.distance(second) <= LINEAR_RESOLUTION).then(|| (first.midpoint(second), 1.0))
    })
}

struct Rows {
    feet: [BSplineCurve; 2],
    scaled: BSplineCurve,
    weights: BSplineCurve,
}

impl Rows {
    fn through(params: &[f64], crosses: &[Cross]) -> Result<Self, GeometryError> {
        let row = |points: Vec<Point3>| BSpline::interpolating_at(CUBIC, params, &points);
        let foot = |index: usize| -> Vec<Point3> {
            crosses
                .iter()
                .filter_map(|cross| cross.feet.get(index).map(|foot| foot.point))
                .collect()
        };
        let arcs: Vec<(Point3, f64)> = crosses
            .iter()
            .map(|cross| arc_of(cross).ok_or(GeometryError::ZeroDirection))
            .collect::<Result<_, _>>()?;
        Ok(Self {
            feet: [row(foot(0))?, row(foot(1))?],
            scaled: row(arcs
                .iter()
                .map(|(point, weight)| *point * *weight)
                .collect())?,
            weights: row(arcs
                .iter()
                .map(|(_, weight)| Point3::new(*weight, 0.0, 0.0))
                .collect())?,
        })
    }

    fn holds(&self, at: f64, cross: &Cross, across: Across) -> bool {
        let feet = self
            .feet
            .iter()
            .zip(&cross.feet)
            .all(|(row, foot)| row.point(at).distance(foot.point) <= FOOT_FIT);
        let middle = self.scaled.point(at) / self.weights.point(at).x;
        feet && (across == Across::Chord
            || arc_of(cross).is_some_and(|(exact, _)| exact.distance(middle) <= ARC_FIT))
    }

    fn surface(&self, across: Across) -> Result<Surface, GeometryError> {
        match across {
            Across::Arc => self.rounded(),
            Across::Chord => self.ruled(),
        }
    }

    fn ruled(&self) -> Result<Surface, GeometryError> {
        let [first, second] = &self.feet;

        let points: Vec<Point3> = first
            .control_points()
            .iter()
            .zip(second.control_points())
            .flat_map(|(start, end)| [*start, *end])
            .collect();
        Ok(BSplineSurface::new(
            1,
            CUBIC,
            CHORD_KNOTS.to_vec(),
            first.knots().to_vec(),
            2,
            points,
            None,
        )?
        .into())
    }

    fn rounded(&self) -> Result<Surface, GeometryError> {
        let [first, second] = &self.feet;
        let weights: Vec<f64> = self
            .weights
            .control_points()
            .iter()
            .map(|point| point.x)
            .collect();

        if !weights
            .iter()
            .all(|weight| weight.is_finite() && *weight > 0.0)
        {
            return Err(GeometryError::Weight(
                weights.iter().copied().fold(f64::INFINITY, f64::min),
            ));
        }

        let mut points = Vec::with_capacity(3 * weights.len());
        let mut all_weights = Vec::with_capacity(3 * weights.len());

        for ((start, scaled), (end, weight)) in first
            .control_points()
            .iter()
            .zip(self.scaled.control_points())
            .zip(second.control_points().iter().zip(&weights))
        {
            points.extend([*start, *scaled / *weight, *end]);
            all_weights.extend([1.0, *weight, 1.0]);
        }
        Ok(BSplineSurface::new(
            2,
            CUBIC,
            ARC_KNOTS.to_vec(),
            first.knots().to_vec(),
            3,
            points,
            Some(all_weights),
        )?
        .into())
    }
}

struct Rolled {
    params: Vec<f64>,
    crosses: Vec<Cross>,
    rows: Rows,
}

fn spine(first: &Cross, last: &Cross) -> Option<Spine> {
    let (from, to) = (first.center?, last.center?);
    Some(Spine {
        from,
        to,
        along: (to - from).try_normalize()?,
    })
}

fn first_sections(rolling: &Rolling<'_>, count: usize) -> Option<(Spine, Vec<Cross>)> {
    let first = rolling.started()?;
    let last = rolling.vanished()?;

    let spine = spine(&first, &last)?;
    let mut crosses = Vec::with_capacity(count + 1);

    crosses.push(first);

    for index in 1..count {
        let previous = crosses.last()?;
        let next = rolling.onward(&spine, index as f64 / count as f64, previous)?;

        crosses.push(next);
    }

    crosses.push(last);
    Some((spine, crosses))
}

fn rolled(rolling: &Rolling<'_>, length: f64) -> Result<Option<Rolled>, Interrupted> {
    let mut count = FIRST_STATIONS;

    let Some((spine, mut crosses)) = first_sections(rolling, count) else {
        return Ok(None);
    };

    loop {
        interrupt::check()?;

        let params: Vec<f64> = (0..=count)
            .map(|index| length * index as f64 / count as f64)
            .collect();
        let Ok(rows) = Rows::through(&params, &crosses) else {
            return Ok(None);
        };
        let Some(middles) = crosses
            .iter()
            .enumerate()
            .take(count)
            .map(|(index, before)| {
                rolling.onward(&spine, (2 * index + 1) as f64 / (2 * count) as f64, before)
            })
            .collect::<Option<Vec<Cross>>>()
        else {
            return Ok(None);
        };

        let held = middles.iter().enumerate().all(|(index, middle)| {
            rows.holds(
                length * (2 * index + 1) as f64 / (2 * count) as f64,
                middle,
                rolling.across,
            )
        });

        if held {
            return Ok(Some(Rolled {
                params,
                crosses,
                rows,
            }));
        }

        if count * 2 > MAX_STATIONS {
            return Ok(None);
        }

        let mut doubled = Vec::with_capacity(2 * count + 1);

        for (cross, middle) in crosses.iter().zip(middles) {
            doubled.push(*cross);
            doubled.push(middle);
        }

        doubled.extend(crosses.last().copied());
        crosses = doubled;
        count *= 2;
    }
}

fn facing(surface: &Surface, rolled: &Rolled, convex: bool) -> Option<Sense> {
    let middle = rolled.crosses.len() / 2;
    let along = *rolled.params.get(middle)?;
    let center = rolled.crosses.get(middle)?.center?;
    let point = surface.point_at(Point2::new(0.5, along));

    let outward = if convex {
        point - center
    } else {
        center - point
    };
    let normal = surface.normal(0.5, along)?;
    Some(if normal.dot(outward) > 0.0 {
        Sense::Same
    } else {
        Sense::Reversed
    })
}

pub(super) fn find(
    search: &Search<'_>,
    blended: &Blended,
    (ball, feet): (Ball, [Point3; 2]),
    vertex: VertexId,
) -> Result<Option<Seam>, Interrupted> {
    let solid = search.solid;
    let (Some(leaving), true) = (
        leaving_seam(search, blended, feet, vertex),
        is_straight(solid, blended.edge),
    ) else {
        return Ok(None);
    };

    let Some(definition) = solid.edge(leaving.seam) else {
        return Ok(None);
    };

    let length = definition.curve().length(definition.interval());
    let name = FaceName::blend(search.feature, definition.name());
    let tip = leaving.tip;
    let (corner, extension) = (leaving.onto.corner, leaving.onto.extension);
    let rolling = Rolling {
        search,
        leaving,
        radius: ball.radius,
        across: ball.across,
        convex: blended.convex,
    };

    let Some(rolled) = rolled(&rolling, length)? else {
        return Ok(None);
    };
    let Ok(surface) = rolled.rows.surface(ball.across) else {
        return Ok(None);
    };

    let Some(sense) = facing(&surface, &rolled, blended.convex) else {
        return Ok(None);
    };
    Ok(Some(Seam {
        edge: blended.edge,
        extension,
        corner,
        tip,
        feet: rolled.rows.feet,
        surface,
        sense,
        name,
        origin: match ball.across {
            Across::Arc => FaceOrigin::Fillet {
                feature: search.feature,
            },
            Across::Chord => FaceOrigin::Chamfer {
                feature: search.feature,
            },
        },
    }))
}

struct Run {
    face_loop: LoopId,
    first: usize,
    count: usize,
    sense: Sense,
}

struct Foot {
    face: FaceId,
    start: VertexId,
    run: Run,
}

struct Found {
    tip: VertexId,
    cap: FaceId,
    arc: (EdgeId, Sense),
    feet: [Foot; 2],
    excised: BTreeSet<EdgeId>,
    dropped: BTreeSet<VertexId>,
}

fn vertex_at(solid: &Solid, point: Point3) -> Option<VertexId> {
    let mut near = solid
        .vertices()
        .filter(|(_, vertex)| vertex.point().distance(point) <= ON_SURFACE)
        .map(|(id, _)| id);
    match (near.next(), near.next()) {
        (Some(id), None) => Some(id),
        _ => None,
    }
}

fn ends_of(solid: &Solid, edge: EdgeId) -> Option<[VertexId; 2]> {
    let definition = solid.edge(edge)?;
    Some([definition.start(), definition.end()])
}

fn traversed(solid: &Solid, coedge: CoedgeId) -> Option<(EdgeId, [VertexId; 2])> {
    let data = solid.coedge(coedge)?;
    let [start, end] = ends_of(solid, data.edge())?;
    Some((
        data.edge(),
        if data.sense().is_same() {
            [start, end]
        } else {
            [end, start]
        },
    ))
}

fn holds_row(solid: &Solid, face: FaceId, row: &BSplineCurve) -> bool {
    solid
        .face(face)
        .is_some_and(|face| face.surface().distance(row.point(row.domain().middle())) <= ON_SURFACE)
}

fn runs_in(
    solid: &Solid,
    face_loop: LoopId,
    (from, to): (VertexId, VertexId),
) -> Option<Vec<(usize, Vec<EdgeId>)>> {
    let walked: Vec<(EdgeId, [VertexId; 2])> = solid
        .face_loop(face_loop)?
        .coedges()
        .iter()
        .map(|coedge| traversed(solid, *coedge))
        .collect::<Option<_>>()?;
    let count = walked.len();
    let mut runs = Vec::new();

    for (first, (_, [start, _])) in walked.iter().enumerate() {
        if *start != from {
            continue;
        }

        let mut edges = Vec::new();

        for step in 0..count {
            let (edge, [_, end]) = walked.get((first + step) % count)?;

            edges.push(*edge);

            if *end == to {
                runs.push((first, edges));
                break;
            }
        }
    }
    Some(runs)
}

fn run_along_seam(
    solid: &Solid,
    face: FaceId,
    (foot, tip): (VertexId, VertexId),
    seam_faces: [FaceId; 2],
) -> Option<Run> {
    let along_seam = |edges: &[EdgeId]| {
        edges.iter().any(|edge| {
            let faces = face_set(solid, *edge);
            seam_faces.iter().all(|face| faces.contains(face))
        })
    };
    let mut found = Vec::new();

    for face_loop in solid.face(face)?.loops() {
        for (ends, sense) in [((foot, tip), Sense::Same), ((tip, foot), Sense::Reversed)] {
            for (first, edges) in runs_in(solid, *face_loop, ends)? {
                if along_seam(&edges) {
                    found.push(Run {
                        face_loop: *face_loop,
                        first,
                        count: edges.len(),
                        sense,
                    });
                }
            }
        }
    }

    let mut found = found.into_iter();
    match (found.next(), found.next()) {
        (Some(run), None) => Some(run),
        _ => None,
    }
}

fn run_edges(solid: &Solid, run: &Run) -> Option<Vec<EdgeId>> {
    let coedges = solid.face_loop(run.face_loop)?.coedges();
    let count = coedges.len();
    (0..run.count)
        .map(|step| {
            let coedge = coedges.get((run.first + step) % count)?;
            solid.coedge(*coedge).map(|coedge| coedge.edge())
        })
        .collect()
}

fn edges_around(solid: &Solid, vertex: VertexId) -> Vec<EdgeId> {
    solid
        .edges()
        .filter(|(_, edge)| edge.start() == vertex || edge.end() == vertex)
        .map(|(id, _)| id)
        .collect()
}

fn closed_over(
    solid: &Solid,
    mut excised: BTreeSet<EdgeId>,
    kept: &BTreeSet<VertexId>,
) -> Option<(BTreeSet<EdgeId>, BTreeSet<VertexId>)> {
    let mut dropped = BTreeSet::new();

    loop {
        let reached: BTreeSet<VertexId> = excised
            .iter()
            .filter_map(|edge| ends_of(solid, *edge))
            .flatten()
            .filter(|vertex| !kept.contains(vertex))
            .collect();

        if reached.is_subset(&dropped) {
            return Some((excised, dropped));
        }

        dropped.extend(reached);

        for vertex in &dropped {
            excised.extend(edges_around(solid, *vertex));
        }
    }
}

impl Seam {
    pub(super) fn end(&self) -> End {
        if self.extension == 0.0 {
            End::Flush
        } else {
            End::OntoSeam(self.extension)
        }
    }

    fn found_in(&self, solid: &Solid) -> Option<Found> {
        let corner = vertex_at(solid, self.corner)?;
        let tip = vertex_at(solid, self.tip)?;
        let starts = self
            .feet
            .each_ref()
            .map(|row| vertex_at(solid, row.point(row.domain().start())));
        let [Some(first_start), Some(second_start)] = starts else {
            return None;
        };

        let mut arcs = solid
            .edges()
            .filter(|(_, edge)| {
                let ends = [edge.start(), edge.end()];
                ends == [first_start, second_start] || ends == [second_start, first_start]
            })
            .map(|(id, _)| id);

        let (Some(arc), None) = (arcs.next(), arcs.next()) else {
            return None;
        };

        let mut caps = face_set(solid, arc).into_iter().filter(|face| {
            solid
                .face(*face)
                .is_some_and(|face| face.loops().len() == 1)
                && faces_around(solid, corner).contains(face)
        });

        let (Some(cap), None) = (caps.next(), caps.next()) else {
            return None;
        };

        let [only] = solid.face(cap)?.loops() else {
            return None;
        };
        let cap_loop: Vec<(EdgeId, Sense)> = solid
            .face_loop(*only)?
            .coedges()
            .iter()
            .filter_map(|coedge| solid.coedge(*coedge))
            .map(|coedge| (coedge.edge(), coedge.sense()))
            .collect();
        let arc_in_cap = cap_loop.iter().copied().find(|(edge, _)| *edge == arc)?;

        let around_tip = faces_around(solid, tip);
        let holding = |row: &BSplineCurve| -> Option<FaceId> {
            let mut holding = around_tip
                .iter()
                .copied()
                .filter(|face| *face != cap && holds_row(solid, *face, row));
            match (holding.next(), holding.next()) {
                (Some(face), None) => Some(face),
                _ => None,
            }
        };
        let [first_row, second_row] = &self.feet;

        let seam_faces = [holding(first_row)?, holding(second_row)?];

        if seam_faces[0] == seam_faces[1] {
            return None;
        }

        let mut feet = Vec::with_capacity(2);
        let mut excised: BTreeSet<EdgeId> = cap_loop
            .iter()
            .map(|(edge, _)| *edge)
            .filter(|edge| *edge != arc)
            .collect();

        for (face, start) in seam_faces.into_iter().zip([first_start, second_start]) {
            let run = run_along_seam(solid, face, (start, tip), seam_faces)?;

            excised.extend(run_edges(solid, &run)?);
            feet.push(Foot { face, start, run });
        }

        let kept: BTreeSet<VertexId> = [first_start, second_start, tip].into_iter().collect();
        let (excised, dropped) = closed_over(solid, excised, &kept)?;
        let [first, second] = <[Foot; 2]>::try_from(feet).ok()?;
        let reach = self.corner.distance(self.tip)
            + [first_row, second_row]
                .iter()
                .map(|row| self.corner.distance(row.point(row.domain().start())))
                .fold(0.0, f64::max);

        let near_the_cap = dropped.iter().all(|vertex| {
            solid
                .vertex(*vertex)
                .is_some_and(|vertex| vertex.point().distance(self.corner) <= reach)
        });

        if excised.contains(&arc) || !dropped.contains(&corner) || !near_the_cap {
            return None;
        }
        Some(Found {
            tip,
            cap,
            arc: arc_in_cap,
            feet: [first, second],
            excised,
            dropped,
        })
    }

    pub(super) fn rolled_into(&self, solid: &Solid) -> Result<Solid, RoundingError> {
        let found = self.found_in(solid).ok_or(RoundingError::UnfoundSeam)?;
        rebuilt(solid, self, &found)
    }
}

pub(super) fn rolled_into<'a>(
    solid: Solid,
    seams: impl IntoIterator<Item = &'a Seam>,
) -> Result<Solid, RoundingError> {
    seams
        .into_iter()
        .try_fold(solid, |solid, seam| seam.rolled_into(&solid))
}

fn traversed_end(solid: &Solid, (edge, sense): (EdgeId, Sense)) -> Option<VertexId> {
    let definition = solid.edge(edge)?;
    Some(if sense.is_same() {
        definition.end()
    } else {
        definition.start()
    })
}

fn faces_around(solid: &Solid, vertex: VertexId) -> BTreeSet<FaceId> {
    edges_around(solid, vertex)
        .into_iter()
        .flat_map(|edge| face_set(solid, edge))
        .collect()
}

fn vertex_name(solid: &Solid, vertex: VertexId, cap: FaceId, rolled: FaceName) -> VertexName {
    VertexName::of_faces(
        faces_around(solid, vertex)
            .into_iter()
            .filter(|face| *face != cap)
            .filter_map(|face| solid.face(face).map(|face| face.name()))
            .chain([rolled]),
    )
}

fn foot_names(solid: &Solid, seam: &Seam, found: &Found, senses: [Sense; 2]) -> [EdgeName; 2] {
    let taken: BTreeSet<EdgeName> = solid
        .edges()
        .filter(|(id, _)| !found.excised.contains(id))
        .map(|(_, edge)| edge.name())
        .collect();
    let sides = found.feet.each_ref().map(|foot| {
        let face = solid
            .face(foot.face)
            .map_or(FaceName::NONE, |face| face.name());
        (foot, face)
    });
    let ordered = |index: usize| -> (FaceName, FaceName) {
        let face = sides.get(index).map_or(FaceName::NONE, |(_, face)| *face);
        match senses.get(index) {
            Some(Sense::Reversed) => (seam.name, face),
            _ => (face, seam.name),
        }
    };
    let plain = [0, 1].map(|index| {
        let (left, right) = ordered(index);
        EdgeName::between(left, right)
    });
    let shared = plain.first() == plain.get(1);
    [0, 1].map(|index| {
        let name = plain.get(index).copied().unwrap_or_default();

        if !shared && !taken.contains(&name) {
            return name;
        }

        let (left, right) = ordered(index);
        let start = sides
            .get(index)
            .map(|(foot, _)| vertex_name(solid, foot.start, found.cap, seam.name))
            .unwrap_or_default();
        let end = vertex_name(solid, found.tip, found.cap, seam.name);
        match senses.get(index) {
            Some(Sense::Reversed) => EdgeName::between_at(left, right, end, start),
            _ => EdgeName::between_at(left, right, start, end),
        }
    })
}

struct Row {
    edge: EdgeId,
    curve: Curve,
    interval: Interval,
}

struct Placed {
    edge: EdgeId,
    sense: Sense,
    pcurve: Pcurve,
    settled: bool,
    ends: [VertexId; 2],
}

fn closes(placed: &[Placed]) -> bool {
    placed
        .iter()
        .zip(placed.iter().cycle().skip(1))
        .all(|(before, after)| before.ends[1] == after.ends[0])
}

fn rebuilt(solid: &Solid, seam: &Seam, found: &Found) -> Result<Solid, RoundingError> {
    let unfound = || RoundingError::UnfoundSeam;
    let on_rolled = found.feet.each_ref().map(|foot| foot.run.sense.reversed());
    let arc_end = traversed_end(solid, found.arc).ok_or_else(unfound)?;

    let leading = found
        .feet
        .iter()
        .position(|foot| foot.start == arc_end)
        .ok_or_else(unfound)?;

    if on_rolled.get(leading) != Some(&Sense::Same)
        || on_rolled.get(1 - leading) != Some(&Sense::Reversed)
    {
        return Err(unfound());
    }

    let names = foot_names(solid, seam, found, on_rolled);
    let mut builder = SolidBuilder::new();
    let mut vertices = BTreeMap::new();

    for (id, vertex) in solid.vertices() {
        if !found.dropped.contains(&id) {
            vertices.insert(id, builder.vertex(vertex.point())?);
        }
    }

    let vertex = |id: VertexId| vertices.get(&id).copied().ok_or_else(unfound);
    let mut edges = BTreeMap::new();

    for (id, edge) in solid.edges() {
        if found.excised.contains(&id) {
            continue;
        }

        let built = builder.edge(
            edge.curve().clone(),
            edge.interval(),
            vertex(edge.start())?,
            vertex(edge.end())?,
        )?;

        builder.set_edge_name(built, edge.name())?;
        edges.insert(id, built);
    }

    let mut rows = Vec::with_capacity(2);

    for ((foot, row), name) in found.feet.iter().zip(&seam.feet).zip(names) {
        let curve = Curve::BSpline(row.clone());
        let interval = row.domain();

        let built = builder.edge(
            curve.clone(),
            interval,
            vertex(foot.start)?,
            vertex(found.tip)?,
        )?;

        builder.set_edge_name(built, name)?;
        rows.push(Row {
            edge: built,
            curve,
            interval,
        });
    }

    let edge = |id: EdgeId| edges.get(&id).copied().ok_or_else(unfound);
    let mut shells = BTreeMap::new();

    for (id, _) in solid.shells() {
        shells.insert(id, builder.shell()?);
    }

    for (id, face) in solid.faces() {
        let shell = *shells.get(&face.shell()).ok_or_else(unfound)?;

        if id == found.cap {
            let built = builder.face(shell, seam.surface.clone(), seam.sense)?;

            builder.set_face_name(built, seam.name)?;
            builder.set_face_origin(built, seam.origin)?;

            let (arc, arc_sense) = found.arc;

            let mut coedges = vec![(edge(arc)?, arc_sense)];

            for index in [leading, 1 - leading] {
                let row = rows.get(index).ok_or_else(unfound)?;
                let sense = on_rolled.get(index).copied().ok_or_else(unfound)?;

                coedges.push((row.edge, sense));
            }

            builder.add_loop(built, &coedges)?;
            continue;
        }

        let mut loops = Vec::with_capacity(face.loops().len());

        for loop_id in face.loops() {
            let coedges = solid.face_loop(*loop_id).ok_or_else(unfound)?.coedges();
            let replacing = found
                .feet
                .iter()
                .zip(&rows)
                .find(|(foot, _)| foot.face == id && foot.run.face_loop == *loop_id);
            let count = coedges.len();

            let in_run = |index: usize| {
                replacing.is_some_and(|(foot, _)| {
                    (index + count - foot.run.first) % count < foot.run.count
                })
            };
            let mut placed: Vec<Placed> = Vec::with_capacity(count);

            for (index, coedge) in coedges.iter().enumerate() {
                if let Some((foot, row)) = replacing.filter(|(foot, _)| index == foot.run.first) {
                    let hint = placed.last().map(|placed| placed.pcurve.end());
                    let pcurve = fit_pcurve(
                        face.surface(),
                        &row.curve,
                        row.interval,
                        foot.run.sense,
                        hint,
                    )
                    .map_err(|error| BuildError::pcurve(row.edge, error))?;
                    let along = [foot.start, found.tip];

                    placed.push(Placed {
                        edge: row.edge,
                        sense: foot.run.sense,
                        pcurve,
                        settled: false,
                        ends: if foot.run.sense.is_same() {
                            along
                        } else {
                            [found.tip, foot.start]
                        },
                    });
                    continue;
                }

                if in_run(index) {
                    continue;
                }

                let data = solid.coedge(*coedge).ok_or_else(unfound)?;

                if found.excised.contains(&data.edge()) {
                    continue;
                }

                let (_, ends) = traversed(solid, *coedge).ok_or_else(unfound)?;

                placed.push(Placed {
                    edge: edge(data.edge())?,
                    sense: data.sense(),
                    pcurve: data.pcurve().clone(),
                    settled: true,
                    ends,
                });
            }

            if placed.is_empty() {
                continue;
            }

            if !closes(&placed) {
                return Err(unfound());
            }

            loops.push(placed);
        }

        if loops.is_empty() {
            continue;
        }

        let built = builder.face(shell, face.surface().clone(), face.sense())?;

        builder.set_face_name(built, face.name())?;

        if let Some(origin) = face.origin() {
            builder.set_face_origin(built, origin)?;
        }

        for placed in loops {
            let settled: Vec<bool> = placed.iter().map(|placed| placed.settled).collect();
            let built_loop = builder.add_loop_with_pcurves(
                built,
                placed
                    .into_iter()
                    .map(|placed| (placed.edge, placed.sense, placed.pcurve))
                    .collect(),
            )?;

            builder.settle(built_loop, &settled);
        }
    }
    Ok(builder.build()?)
}
