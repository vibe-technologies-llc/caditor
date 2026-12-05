use std::{
    collections::{BTreeMap, BTreeSet},
    slice,
};

use caditor_geometry::{Point2, Point3, Vector3};

use super::{
    BlendShape, Blended, DIRECTION_TOLERANCE, Meeting, TANGENT_CONTINUITY, Topology, edge_faces,
    face_normal, face_set,
    general::{ARC_FIT, FIRST_STATIONS, FOOT_FIT, MAX_STATIONS},
    is_straight, leaving, meeting_at,
    rounding::RoundingError,
    section::Side,
    smooth_within,
    station::{Contact, Cross, Request, SectionPlane, Sides, cross, rolled_ball},
};
use crate::{
    bspline::BSpline,
    curve::{BSplineCurve, Curve},
    error::GeometryError,
    interrupt::{self, Interrupted},
    naming::{EdgeName, FaceName, FaceOrigin, VertexName},
    sense::Sense,
    surface::{BSplineSurface, Surface},
    tolerance::LINEAR_RESOLUTION,
    topology::{
        BuildError, EdgeId, FaceContainment, FaceId, Pcurve, Solid, SolidBuilder, SolidClassifier,
        VertexId, fit_pcurve,
    },
};

const CUBIC: usize = 3;
const ARC_KNOTS: [f64; 6] = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
const ON_SURFACE: f64 = 10.0 * LINEAR_RESOLUTION;

pub(super) struct Search<'a> {
    pub solid: &'a Solid,
    pub topology: &'a Topology,
    pub classifier: &'a SolidClassifier<'a>,
    pub chosen: &'a BTreeSet<EdgeId>,
    pub feature: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Seam {
    pub edge: EdgeId,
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
}

fn leaving_seam(search: &Search<'_>, blended: &Blended, vertex: VertexId) -> Option<Leaving> {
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

    let square_and_smooth = others.iter().filter(|other| **other != seam).all(|other| {
        is_straight(solid, *other)
            && meeting_at(solid, *other, corner) == Some(Meeting::Smooth)
            && leaving(solid, *other, vertex)
                .is_some_and(|direction| direction.dot(out).abs() <= DIRECTION_TOLERANCE)
    });
    let sharp_alike = meeting_at(solid, seam, corner) == Some(Meeting::sharp(blended.convex));

    if search.chosen.contains(&seam) || !square_and_smooth || !sharp_alike {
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
    vanishes.then_some(Leaving {
        seam,
        faces: [first, second],
        same: [first_same, second_same],
        from,
        to,
        tip,
    })
}

struct Rolling<'a> {
    search: &'a Search<'a>,
    leaving: Leaving,
    radius: f64,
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

        let sides = Sides {
            solid,
            classifier: self.search.classifier,
            candidates: [slice::from_ref(first), slice::from_ref(second)],
            convex: self.convex,
        };
        let request = Request {
            point: derivatives.point,
            tangent: if to >= from { along } else { -along },
            inward,
            shape: BlendShape::Fillet {
                radius: self.radius,
            },
            measured_on: Side::First,
            bend: derivatives.curvature().unwrap_or(Vector3::ZERO),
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

    fn holds(&self, at: f64, cross: &Cross) -> bool {
        let feet = self
            .feet
            .iter()
            .zip(&cross.feet)
            .all(|(row, foot)| row.point(at).distance(foot.point) <= FOOT_FIT);
        let middle = self.scaled.point(at) / self.weights.point(at).x;
        feet && arc_of(cross).is_some_and(|(exact, _)| exact.distance(middle) <= ARC_FIT)
    }

    fn surface(&self) -> Result<Surface, GeometryError> {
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
            rows.holds(length * (2 * index + 1) as f64 / (2 * count) as f64, middle)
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
    radius: f64,
    vertex: VertexId,
) -> Result<Option<Seam>, Interrupted> {
    let solid = search.solid;
    let (Some(leaving), true) = (
        leaving_seam(search, blended, vertex),
        is_straight(solid, blended.edge),
    ) else {
        return Ok(None);
    };

    let (Some(definition), Some(corner)) = (
        solid.edge(leaving.seam),
        solid.vertex(vertex).map(|vertex| vertex.point()),
    ) else {
        return Ok(None);
    };

    let length = definition.curve().length(definition.interval());
    let name = FaceName::blend(search.feature, definition.name());
    let tip = leaving.tip;
    let rolling = Rolling {
        search,
        leaving,
        radius,
        convex: blended.convex,
    };

    let Some(rolled) = rolled(&rolling, length)? else {
        return Ok(None);
    };
    let Ok(surface) = rolled.rows.surface() else {
        return Ok(None);
    };

    let Some(sense) = facing(&surface, &rolled, blended.convex) else {
        return Ok(None);
    };
    Ok(Some(Seam {
        edge: blended.edge,
        corner,
        tip,
        feet: rolled.rows.feet,
        surface,
        sense,
        name,
        origin: FaceOrigin::Fillet {
            feature: search.feature,
        },
    }))
}

struct Foot {
    face: FaceId,
    edge: EdgeId,
    start: VertexId,
}

struct Found {
    corner: VertexId,
    tip: VertexId,
    seam: EdgeId,
    cap: FaceId,
    arc: (EdgeId, Sense),
    feet: [Foot; 2],
}

fn far_end(solid: &Solid, edge: EdgeId, near: VertexId) -> Option<VertexId> {
    let definition = solid.edge(edge)?;
    if definition.start() == near {
        Some(definition.end())
    } else {
        Some(definition.start())
    }
}

fn holds_row(solid: &Solid, face: FaceId, row: &BSplineCurve) -> bool {
    solid
        .face(face)
        .is_some_and(|face| face.surface().distance(row.point(row.domain().middle())) <= ON_SURFACE)
}

impl Seam {
    fn found_in(&self, solid: &Solid) -> Option<Found> {
        let corner = solid
            .vertices()
            .find(|(_, vertex)| vertex.point().distance(self.corner) <= ON_SURFACE)
            .map(|(id, _)| id)?;
        let at: Vec<EdgeId> = solid
            .edges()
            .filter(|(_, edge)| edge.start() == corner || edge.end() == corner)
            .map(|(id, _)| id)
            .collect();
        let reaches_tip = |edge: EdgeId| {
            far_end(solid, edge, corner)
                .and_then(|far| solid.vertex(far))
                .is_some_and(|far| far.point().distance(self.tip) <= ON_SURFACE)
        };

        let seam = at.iter().copied().find(|edge| reaches_tip(*edge))?;
        let tip = far_end(solid, seam, corner)?;
        let beside: Vec<FaceId> = face_set(solid, seam).into_iter().collect();
        let rest: Vec<EdgeId> = at.iter().copied().filter(|edge| *edge != seam).collect();

        if beside.len() != 2 || rest.len() != 2 {
            return None;
        }

        let mut feet = Vec::with_capacity(2);
        let mut caps = BTreeSet::new();

        for row in &self.feet {
            let holding: Vec<FaceId> = beside
                .iter()
                .copied()
                .filter(|face| holds_row(solid, *face, row))
                .collect();
            let [face] = holding[..] else {
                return None;
            };
            let edge = rest
                .iter()
                .copied()
                .find(|edge| face_set(solid, *edge).contains(&face))?;

            caps.extend(
                face_set(solid, edge)
                    .into_iter()
                    .filter(|other| *other != face),
            );
            feet.push(Foot {
                face,
                edge,
                start: far_end(solid, edge, corner)?,
            });
        }

        let [cap] = caps.into_iter().collect::<Vec<_>>()[..] else {
            return None;
        };
        let [first, second] = <[Foot; 2]>::try_from(feet).ok()?;

        if first.face == second.face || beside.contains(&cap) {
            return None;
        }

        let loops = solid.face(cap)?.loops();
        let [only] = loops else {
            return None;
        };
        let coedges = solid.face_loop(*only)?.coedges();
        let arc = coedges
            .iter()
            .filter_map(|coedge| solid.coedge(*coedge))
            .find(|coedge| coedge.edge() != first.edge && coedge.edge() != second.edge)
            .map(|coedge| (coedge.edge(), coedge.sense()))?;

        (coedges.len() == 3).then_some(Found {
            corner,
            tip,
            seam,
            cap,
            arc,
            feet: [first, second],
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

struct Replaced {
    at: usize,
    removed: usize,
    sense: Sense,
}

fn replaced_pair(solid: &Solid, face: FaceId, foot: &Foot, seam: EdgeId) -> Option<Replaced> {
    let definition = solid.face(face)?;
    let mut found = None;

    for loop_id in definition.loops() {
        let edges: Vec<EdgeId> = solid
            .face_loop(*loop_id)?
            .coedges()
            .iter()
            .filter_map(|coedge| solid.coedge(*coedge).map(|coedge| coedge.edge()))
            .collect();
        let count = edges.len();
        let foot_at = edges.iter().position(|edge| *edge == foot.edge);
        let seam_at = edges.iter().position(|edge| *edge == seam);

        if let (Some(foot_at), Some(seam_at)) = (foot_at, seam_at) {
            found = if (foot_at + 1) % count == seam_at {
                Some(Replaced {
                    at: foot_at,
                    removed: seam_at,
                    sense: Sense::Same,
                })
            } else if (seam_at + 1) % count == foot_at {
                Some(Replaced {
                    at: seam_at,
                    removed: foot_at,
                    sense: Sense::Reversed,
                })
            } else {
                None
            };
        }
    }
    found
}

fn faces_around(solid: &Solid, vertex: VertexId) -> BTreeSet<FaceId> {
    solid
        .edges()
        .filter(|(_, edge)| edge.start() == vertex || edge.end() == vertex)
        .flat_map(|(id, _)| face_set(solid, id))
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
        .filter(|(id, _)| *id != found.seam && found.feet.iter().all(|foot| foot.edge != *id))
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

fn rebuilt(solid: &Solid, seam: &Seam, found: &Found) -> Result<Solid, RoundingError> {
    let unfound = || RoundingError::UnfoundSeam;
    let replacements: Vec<Replaced> = found
        .feet
        .iter()
        .map(|foot| replaced_pair(solid, foot.face, foot, found.seam).ok_or_else(unfound))
        .collect::<Result<_, _>>()?;
    let on_sides = [
        replacements
            .first()
            .map_or(Sense::Same, |replaced| replaced.sense),
        replacements
            .get(1)
            .map_or(Sense::Same, |replaced| replaced.sense),
    ];
    let on_rolled = on_sides.map(Sense::reversed);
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
        if id != found.corner {
            vertices.insert(id, builder.vertex(vertex.point())?);
        }
    }

    let vertex = |id: VertexId| vertices.get(&id).copied().ok_or_else(unfound);
    let dropped: BTreeSet<EdgeId> = found
        .feet
        .iter()
        .map(|foot| foot.edge)
        .chain([found.seam])
        .collect();
    let mut edges = BTreeMap::new();

    for (id, edge) in solid.edges() {
        if dropped.contains(&id) {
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
        rows.push((built, curve, interval));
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
                let (built_row, _, _) = rows.get(index).ok_or_else(unfound)?;
                let sense = on_rolled.get(index).copied().ok_or_else(unfound)?;

                coedges.push((*built_row, sense));
            }
            builder.add_loop(built, &coedges)?;
            continue;
        }

        let built = builder.face(shell, face.surface().clone(), face.sense())?;

        builder.set_face_name(built, face.name())?;
        if let Some(origin) = face.origin() {
            builder.set_face_origin(built, origin)?;
        }

        let side = found.feet.iter().position(|foot| foot.face == id);

        for loop_id in face.loops() {
            let face_loop = solid.face_loop(*loop_id).ok_or_else(unfound)?;
            let mut with_pcurves: Vec<(EdgeId, Sense, Pcurve)> =
                Vec::with_capacity(face_loop.coedges().len());
            let mut settled = Vec::with_capacity(face_loop.coedges().len());
            let replacing = side
                .and_then(|side| replacements.get(side).zip(rows.get(side)))
                .filter(|_| {
                    face_loop.coedges().iter().any(|coedge| {
                        solid
                            .coedge(*coedge)
                            .is_some_and(|coedge| coedge.edge() == found.seam)
                    })
                });

            for (index, coedge) in face_loop.coedges().iter().enumerate() {
                let data = solid.coedge(*coedge).ok_or_else(unfound)?;

                match replacing {
                    Some((replaced, _)) if index == replaced.removed => continue,
                    Some((replaced, (built_row, curve, interval))) if index == replaced.at => {
                        let hint = with_pcurves.last().map(|(_, _, pcurve)| pcurve.end());
                        let pcurve =
                            fit_pcurve(face.surface(), curve, *interval, replaced.sense, hint)
                                .map_err(|error| BuildError::pcurve(*built_row, error))?;

                        with_pcurves.push((*built_row, replaced.sense, pcurve));
                        settled.push(false);
                    }
                    _ => {
                        with_pcurves.push((
                            edge(data.edge())?,
                            data.sense(),
                            data.pcurve().clone(),
                        ));
                        settled.push(true);
                    }
                }
            }

            let built_loop = builder.add_loop_with_pcurves(built, with_pcurves)?;

            builder.settle(built_loop, &settled);
        }
    }
    Ok(builder.build()?)
}
