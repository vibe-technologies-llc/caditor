mod collapse;
mod delete;
#[cfg(test)]
mod delete_tests;
mod draft;
#[cfg(test)]
mod draft_tests;
mod edge;
mod formula;
#[cfg(test)]
mod formula_tests;
mod inner;
mod merge;
mod moving;
#[cfg(test)]
mod moving_tests;
mod offset;
#[cfg(test)]
mod offset_tests;
mod pinch;
#[cfg(test)]
mod pinch_tests;
mod replace;
#[cfg(test)]
mod replace_tests;
mod split;
#[cfg(test)]
mod split_tests;
mod taper;
#[cfg(test)]
mod tests;
mod walls;
#[cfg(test)]
mod walls_tests;

use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
};

use caditor_geometry::{Maths, Plane, Point2, Point3, RigidTransform, Vector3, larger};
use thiserror::Error;

use self::taper::Taper;
use crate::{
    boolean::{BooleanError, BooleanOperation, boolean},
    build::{LinearExtent, extrude},
    curve::Curve,
    interrupt::{self, Interrupted},
    interval::Interval,
    naming::{FaceName, FaceOrigin},
    profile::{Profile, ProfileCurve, Selection},
    surface::{Cone, Cylinder, PlaneSurface, Sphere, Surface, Torus},
    tessellation::TessellationError,
    tolerance::LINEAR_RESOLUTION,
    topology::{CrossingCheck, Edge, EdgeId, FaceId, Solid, VertexId},
};

const OFFSET_TOLERANCE: f64 = 10.0 * LINEAR_RESOLUTION;
const OPENING_REACH: f64 = 2.0;
const SMOOTH_TOLERANCE: f64 = 1e-6;
const NAMED_WALL_FACES: usize = 4;
const LEANING: f64 = 1e-6;
const SETTLED_RESIDUAL: f64 = 0.01 * LINEAR_RESOLUTION;
const SNAPPED_RESIDUAL: f64 = 1e-12;

pub use delete::{DeleteError, delete_faces};
pub use draft::{DraftError, DraftedFace, STEEPEST_DRAFT, check_draftable, draft_faces};
pub use moving::{MoveError, move_faces};
pub use offset::{OffsetError, offset_faces};
pub use replace::{ReplaceError, STEEPEST_REPLACING_TURN, replace_faces, replace_faces_onto_round};
pub use walls::{ShellSide, Walls};

#[derive(Clone, Debug, PartialEq, Error)]
pub enum ShellError {
    #[error("the thickness is not a finite number above 0.000001 mm")]
    InvalidThickness,
    #[error("the thickness of face {0:?} is not a finite number above 0.000001 mm")]
    InvalidFaceThickness(FaceId),
    #[error("face {0:?} is opened, so it has no wall to be given a thickness")]
    OpenedFaceThickness(FaceId),
    #[error("face {0:?} is not part of the solid")]
    MissingFace(FaceId),
    #[error("face {0:?} is curved in a way that cannot be offset")]
    UnsupportedFace(FaceId),
    #[error(
        "the curved face {0:?} can open only on the body's outside and where sharp edges part it \
         from the faces left closed"
    )]
    CurvedOpening(FaceId),
    #[error("the walls cannot follow edge {0:?}")]
    UnsupportedEdge(EdgeId),
    #[error("the thickness is too large for the body")]
    TooThick,
    #[error("face {0:?} curves more tightly than the thickness")]
    TooCurved(FaceId),
    #[error("the walls cannot meet at vertex {0:?}")]
    Corner(VertexId),
    #[error("the wall along edge {0:?} shrinks to nothing")]
    EdgeCollapses(EdgeId),
    #[error(
        "face {face:?} closes up under the thickness beside face {beyond:?}, which goes as well"
    )]
    ClosesBesideClosing { face: FaceId, beyond: FaceId },
    #[error("the opening in face {0:?} could not be cut")]
    Opening(FaceId),
    #[error("face {wall:?} leans over the opening in face {open:?}, so its wall would be cut thin")]
    Overhang { open: FaceId, wall: FaceId },
    #[error("the offset walls do not form a valid solid")]
    Walls {
        faces: Vec<FaceId>,
        edge: Option<EdgeId>,
    },
    #[error("the body could not be meshed to tell its voids apart: {0}")]
    Voids(TessellationError),
    #[error(transparent)]
    Boolean(BooleanError),
    #[error(transparent)]
    Cancelled(#[from] Interrupted),
}

impl ShellError {
    fn walls_at(faces: impl IntoIterator<Item = FaceId>) -> Self {
        let faces: Vec<FaceId> = faces.into_iter().collect();
        Self::Walls {
            faces: if faces.len() <= NAMED_WALL_FACES {
                faces
            } else {
                Vec::new()
            },
            edge: None,
        }
    }

    fn names_the_cause(&self) -> bool {
        match self {
            Self::TooThick
            | Self::EdgeCollapses(_)
            | Self::InvalidThickness
            | Self::InvalidFaceThickness(_) => false,
            Self::Walls { faces, edge } => !faces.is_empty() || edge.is_some(),
            _ => true,
        }
    }
}

impl From<BooleanError> for ShellError {
    fn from(error: BooleanError) -> Self {
        match error {
            BooleanError::Cancelled(interrupted) => Self::Cancelled(interrupted),
            other => Self::Boolean(other),
        }
    }
}

#[derive(Clone)]
enum Motion {
    Rigid {
        forward: RigidTransform,
        back: RigidTransform,
    },
    Tapered(Taper),
}

impl Motion {
    fn rigid(forward: RigidTransform) -> Self {
        Self::Rigid {
            forward,
            back: forward.inverse(),
        }
    }

    fn carried(&self, point: Point3) -> Point3 {
        match self {
            Self::Rigid { forward, .. } => forward.apply_point(point),
            Self::Tapered(taper) => taper.carried(point),
        }
    }

    fn pulled_back(&self, point: Point3) -> Point3 {
        match self {
            Self::Rigid { back, .. } => back.apply_point(point),
            Self::Tapered(taper) => taper.pulled_back(point),
        }
    }

    fn turned(&self, direction: Vector3) -> Vector3 {
        match self {
            Self::Rigid { forward, .. } => forward.apply_vector(direction),
            Self::Tapered(_) => direction,
        }
    }

    fn carried_edge(&self, edge: &Edge) -> Option<(Curve, Interval)> {
        match self {
            Self::Rigid { forward, .. } => {
                Some((edge.curve().transformed(forward).ok()?, edge.interval()))
            }

            Self::Tapered(taper) => taper.carried_edge(edge),
        }
    }
}

#[derive(Clone)]
struct Motions {
    motions: Vec<Motion>,
    faces: BTreeMap<FaceId, usize>,
}

impl Motions {
    fn of(&self, face: FaceId) -> Option<usize> {
        self.faces.get(&face).copied()
    }
}

struct Carried<'a> {
    faces: &'a [FaceId],
    motion: Motion,
}

struct Offsets<'a> {
    solid: &'a Solid,
    reach: f64,
    distances: BTreeMap<FaceId, f64>,
    settled: f64,
    motions: Option<Motions>,
    squeezing: bool,
}

impl<'a> Offsets<'a> {
    fn walls(solid: &'a Solid, walls: &Walls, outward: &BTreeSet<FaceId>) -> Self {
        let inward = walls.side.inward_share();
        let reach = walls.reach();
        Self {
            solid,
            reach,
            settled: SETTLED_RESIDUAL,
            motions: None,
            squeezing: false,
            distances: solid
                .faces()
                .map(|(id, _)| {
                    (
                        id,
                        if outward.contains(&id) {
                            -reach
                        } else {
                            inward * walls.of(id)
                        },
                    )
                })
                .collect(),
        }
    }

    fn grown(solid: &'a Solid, walls: &Walls, open: &[FaceId]) -> Self {
        let outward = walls.side.outward_share();
        Self {
            solid,
            reach: outward * walls.reach(),
            settled: SETTLED_RESIDUAL,
            motions: None,
            squeezing: false,
            distances: solid
                .faces()
                .filter(|(id, _)| !open.contains(id))
                .map(|(id, _)| (id, -outward * walls.of(id)))
                .collect(),
        }
    }

    fn moving(solid: &'a Solid, faces: &[FaceId], inward: f64) -> Self {
        Self {
            solid,
            reach: inward.abs(),
            settled: SETTLED_RESIDUAL,
            motions: None,
            squeezing: false,
            distances: faces.iter().map(|face| (*face, inward)).collect(),
        }
    }

    fn moving_each(solid: &'a Solid, inward: BTreeMap<FaceId, f64>) -> Self {
        Self {
            solid,
            reach: inward
                .values()
                .fold(0.0, |most, distance| larger(most, distance.abs())),
            settled: SETTLED_RESIDUAL,
            motions: None,
            squeezing: false,
            distances: inward,
        }
    }

    fn carrying(solid: &'a Solid, carried: Vec<Carried<'_>>, reach: f64) -> Self {
        let faces = carried
            .iter()
            .enumerate()
            .flat_map(|(index, group)| group.faces.iter().map(move |face| (*face, index)))
            .collect();
        let motions = carried.into_iter().map(|group| group.motion).collect();
        Self {
            solid,
            reach,
            settled: SETTLED_RESIDUAL,
            distances: BTreeMap::new(),
            motions: Some(Motions { motions, faces }),
            squeezing: false,
        }
    }

    fn still(solid: &'a Solid, reach: f64) -> Self {
        Self {
            solid,
            reach,
            distances: BTreeMap::new(),
            settled: SETTLED_RESIDUAL,
            motions: None,
            squeezing: false,
        }
    }

    fn onto<'b>(&self, solid: &'b Solid, source: &BTreeMap<FaceId, FaceId>) -> Offsets<'b> {
        let motions = self.motions.as_ref().map(|motions| Motions {
            motions: motions.motions.clone(),
            faces: source
                .iter()
                .filter_map(|(piece, original)| Some((*piece, motions.of(*original)?)))
                .collect(),
        });
        Offsets {
            solid,
            reach: self.reach,
            distances: source
                .iter()
                .filter_map(|(piece, original)| Some((*piece, *self.distances.get(original)?)))
                .collect(),
            settled: self.settled,
            motions,
            squeezing: self.squeezing,
        }
    }

    fn opened_through(&self, faces: &BTreeSet<FaceId>) -> Offsets<'a> {
        let mut distances = self.distances.clone();

        for face in faces {
            distances.insert(*face, -self.reach);
        }
        Offsets {
            solid: self.solid,
            reach: self.reach,
            distances,
            settled: self.settled,
            motions: self.motions.clone(),
            squeezing: self.squeezing,
        }
    }

    fn squeezing(self) -> Self {
        Self {
            squeezing: true,
            ..self
        }
    }

    fn offsetting(self, inward: BTreeMap<FaceId, f64>) -> Self {
        let widest = inward
            .values()
            .fold(0.0, |most, distance| larger(most, distance.abs()));
        Self {
            reach: self.reach + widest,
            distances: inward,
            ..self
        }
    }

    fn motion(&self, face: FaceId) -> Option<&Motion> {
        let motions = self.motions.as_ref()?;
        motions.motions.get(motions.of(face)?)
    }

    fn shared_motion(&self, faces: &[FaceId]) -> Option<&Motion> {
        let motions = self.motions.as_ref()?;
        let (first, rest) = faces.split_first()?;

        let index = motions.of(*first)?;
        rest.iter()
            .all(|face| motions.of(*face) == Some(index))
            .then(|| motions.motions.get(index))
            .flatten()
    }

    fn is_still(&self, face: FaceId) -> bool {
        self.distance(face) == 0.0 && self.motion(face).is_none()
    }

    fn carried_with(&self, faces: &BTreeSet<FaceId>, point: Point3) -> Point3 {
        faces
            .iter()
            .find_map(|face| self.motion(*face))
            .map_or(point, |motion| motion.carried(point))
    }

    fn pulled_back(&self, face: FaceId, point: Point3) -> Point3 {
        self.motion(face)
            .map_or(point, |motion| motion.pulled_back(point))
    }

    fn distance(&self, face: FaceId) -> f64 {
        self.distances.get(&face).copied().unwrap_or(0.0)
    }

    fn is_outward(&self, face: FaceId) -> bool {
        self.distance(face) < 0.0
    }

    fn residual(
        &self,
        face: FaceId,
        point: Point3,
        hint: Option<Point2>,
    ) -> Option<(f64, Vector3)> {
        let definition = self.solid.face(face)?;
        let sign = definition.sense().sign();

        if let Some(Motion::Tapered(taper)) = self.motion(face) {
            let (beyond, normal) = taper.residual(point);

            return Some((beyond * sign + self.distance(face), normal * sign));
        }

        let surface = definition.surface();
        let local = self.pulled_back(face, point);

        let uv = surface.project(local, hint);
        let normal = surface.normal(uv.x, uv.y)? * sign;

        let signed = (local - surface.point_at(uv)).dot(normal);
        let normal = self
            .motion(face)
            .map_or(normal, |motion| motion.turned(normal));
        Some((signed + self.distance(face), normal))
    }

    fn surface(&self, face: FaceId) -> Result<Surface, ShellError> {
        match self.motion(face) {
            Some(Motion::Rigid { forward, .. }) => self
                .offset_surface(face)?
                .transformed(forward)
                .map_err(|_| ShellError::UnsupportedFace(face)),
            Some(Motion::Tapered(taper)) => Ok(taper.surface().clone()),
            None => self.offset_surface(face),
        }
    }

    fn offset_surface(&self, face: FaceId) -> Result<Surface, ShellError> {
        let definition = self.solid.face(face).ok_or(ShellError::MissingFace(face))?;

        if self.distance(face) == 0.0 {
            return Ok(definition.surface().clone());
        }

        let along_normal = -self.distance(face) * definition.sense().sign();
        let too_thick = |_| ShellError::TooCurved(face);
        Ok(match definition.surface() {
            Surface::Plane(plane) => {
                let frame = plane.frame();
                let moved = Plane::from_frame(
                    frame.origin() + frame.normal() * along_normal,
                    frame.normal(),
                    frame.x_axis(),
                )
                .ok_or(ShellError::TooCurved(face))?;
                PlaneSurface::new(moved).map_err(too_thick)?.into()
            }

            Surface::Cylinder(cylinder) => {
                Cylinder::new(*cylinder.frame(), cylinder.radius() + along_normal)
                    .map_err(too_thick)?
                    .into()
            }

            Surface::Sphere(sphere) => Sphere::new(*sphere.frame(), sphere.radius() + along_normal)
                .map_err(too_thick)?
                .into(),
            Surface::Torus(torus) => Torus::new(
                *torus.frame(),
                torus.major_radius(),
                torus.minor_radius() + along_normal,
            )
            .map_err(too_thick)?
            .into(),
            Surface::Cone(cone) => offset_cone(cone, along_normal)
                .ok_or(ShellError::TooCurved(face))?
                .into(),

            Surface::Extrusion(_) | Surface::Revolution(_) | Surface::BSpline(_) => {
                return Err(ShellError::UnsupportedFace(face));
            }
        })
    }

    fn on_both(&self, faces: &[FaceId], point: Point3) -> bool {
        faces.iter().all(|face| {
            self.residual(*face, point, None)
                .is_some_and(|(residual, _)| residual.abs() <= OFFSET_TOLERANCE)
        })
    }
}

fn offset_cone(cone: &Cone, along_normal: f64) -> Option<Cone> {
    let (sin, cos) = cone.half_angle().sin_cos_libm();
    let radius = cone.radius() + along_normal / cos;
    let frame = cone.frame();

    if radius >= 0.0 {
        return Cone::new(*frame, radius, cone.half_angle()).ok();
    }

    let past_apex = frame.normal() * (-2.0 * radius * cos / sin);
    let moved = Plane::from_frame(frame.origin() + past_apex, frame.normal(), frame.x_axis())?;
    Cone::new(moved, -radius, cone.half_angle()).ok()
}

fn planar_curves(solid: &Solid, face: FaceId, plane: &Plane) -> Option<Vec<ProfileCurve>> {
    let definition = solid.face(face)?;
    let mut curves = Vec::new();
    let coedges = definition
        .loops()
        .iter()
        .filter_map(|id| solid.face_loop(*id))
        .flat_map(|face_loop| face_loop.coedges());

    for (index, coedge) in coedges.enumerate() {
        let edge = solid.edge(solid.coedge(*coedge)?.edge())?;
        let entity = index as u64;
        let point = |vertex: VertexId| Some(plane.to_local(solid.vertex(vertex)?.point()));

        let (start, end) = (point(edge.start())?, point(edge.end())?);

        curves.push(match edge.curve() {
            Curve::Line(_) => ProfileCurve::line(entity, start, end),

            Curve::Circle(circle) => {
                let center = plane.to_local(circle.center());
                if edge.is_closed() {
                    ProfileCurve::circle(entity, center, circle.radius())
                } else if circle.frame().normal().dot(plane.normal()) > 0.0 {
                    ProfileCurve::arc(entity, center, start, end)
                } else {
                    ProfileCurve::arc(entity, center, end, start)
                }
            }

            _ => return None,
        });
    }
    Some(curves)
}

fn opening_behind(
    offsets: &Offsets<'_>,
    open: FaceId,
    beyond: f64,
    feature: u64,
) -> Result<Solid, ShellError> {
    let definition = offsets
        .solid
        .face(open)
        .ok_or(ShellError::MissingFace(open))?;
    let Surface::Plane(surface) = definition.surface() else {
        return Err(ShellError::UnsupportedFace(open));
    };

    let into_material = if definition.sense().is_same() {
        surface.frame().flipped()
    } else {
        *surface.frame()
    };
    let start = Plane::from_frame(
        into_material.origin() - into_material.normal() * beyond,
        into_material.normal(),
        into_material.x_axis(),
    )
    .ok_or(ShellError::Opening(open))?;
    let curves =
        planar_curves(offsets.solid, open, &start).ok_or(ShellError::UnsupportedFace(open))?;
    let regions = Profile::new(&curves)
        .and_then(|profile| profile.select(&Selection::EvenDepth))
        .map_err(|_| ShellError::Opening(open))?;
    let extent = LinearExtent::one_side(offsets.distance(open) + beyond)
        .map_err(|_| ShellError::Opening(open))?;

    let prism =
        extrude(&start, &regions, extent, feature).map_err(|_| ShellError::Opening(open))?;
    let offset_name = FaceName::shell(feature, definition.name());
    Ok(prism.renamed(|_, _| (offset_name, Some(FaceOrigin::Shell { feature }))))
}

fn opening(
    inner: &Solid,
    offsets: &Offsets<'_>,
    open: FaceId,
    feature: u64,
) -> Result<Solid, ShellError> {
    let definition = offsets
        .solid
        .face(open)
        .ok_or(ShellError::MissingFace(open))?;
    let offset_name = FaceName::shell(feature, definition.name());
    let expected = offsets.surface(open)?;

    let (offset_face, offset) = inner
        .faces()
        .find(|(_, face)| {
            face.name() == offset_name && face.surface().same_surface(&expected).is_some()
        })
        .ok_or(ShellError::Opening(open))?;
    let Surface::Plane(surface) = offset.surface() else {
        return Err(ShellError::UnsupportedFace(open));
    };

    let plane = if offset.sense().is_same() {
        *surface.frame()
    } else {
        surface.frame().flipped()
    };
    let curves =
        planar_curves(inner, offset_face, &plane).ok_or(ShellError::UnsupportedFace(open))?;
    let regions = Profile::new(&curves)
        .and_then(|profile| profile.select(&Selection::EvenDepth))
        .map_err(|_| ShellError::Opening(open))?;
    let extent = LinearExtent::one_side(OPENING_REACH * offsets.reach)
        .map_err(|_| ShellError::Opening(open))?;

    let prism =
        extrude(&plane, &regions, extent, feature).map_err(|_| ShellError::Opening(open))?;
    Ok(prism.renamed(|_, _| (offset_name, Some(FaceOrigin::Shell { feature }))))
}

fn edge_faces(solid: &Solid, edge: EdgeId) -> Vec<FaceId> {
    let mut faces: Vec<FaceId> = solid
        .edge(edge)
        .into_iter()
        .flat_map(|edge| edge.coedges())
        .filter_map(|coedge| solid.coedge_face(*coedge))
        .collect();

    faces.dedup();
    faces
}

fn normals_at_middle(
    solid: &Solid,
    edge: EdgeId,
    [first, second]: [FaceId; 2],
) -> Option<[Vector3; 2]> {
    let definition = solid.edge(edge)?;
    let middle = definition.curve().point(definition.interval().middle());
    let normal = |face: FaceId| {
        let face = solid.face(face)?;
        let surface = face.surface();
        let uv = surface.project(middle, None);
        Some(surface.normal(uv.x, uv.y)? * face.sense().sign())
    };
    Some([normal(first)?, normal(second)?])
}

fn smooth(normals: [Vector3; 2]) -> bool {
    let [a, b] = normals;
    a.cross(b).length() <= SMOOTH_TOLERANCE && a.dot(b) > 0.0
}

fn meets_smoothly(solid: &Solid, edge: EdgeId, faces: &[FaceId]) -> bool {
    let [first, second] = faces else {
        return false;
    };
    normals_at_middle(solid, edge, [*first, *second]).is_none_or(smooth)
}

fn leaning_over(solid: &Solid, open: FaceId, opened: &[FaceId]) -> Option<FaceId> {
    collapse::loop_edges(solid, open)
        .into_iter()
        .find_map(|edge| {
            let wall = edge_faces(solid, edge)
                .into_iter()
                .find(|face| !opened.contains(face))?;
            let normals = normals_at_middle(solid, edge, [open, wall])?;
            let [across, along] = normals;
            (!smooth(normals) && across.dot(along) > LEANING).then_some(wall)
        })
}

fn convex_all_round(solid: &Solid, face: FaceId) -> bool {
    let Some(definition) = solid.face(face) else {
        return false;
    };
    definition
        .loops()
        .iter()
        .filter_map(|id| solid.face_loop(*id))
        .flat_map(|face_loop| face_loop.coedges())
        .all(|coedge_id| {
            let Some(coedge) = solid.coedge(*coedge_id) else {
                return false;
            };
            let Some(edge) = solid.edge(coedge.edge()) else {
                return false;
            };
            let beyond = edge_faces(solid, coedge.edge())
                .into_iter()
                .find(|other| *other != face);
            let normals =
                beyond.and_then(|beyond| normals_at_middle(solid, coedge.edge(), [face, beyond]));
            let Some([own, other]) = normals else {
                return false;
            };

            let along =
                edge.curve().evaluate(edge.interval().middle()).first * coedge.sense().sign();
            own.cross(other).dot(along) > SMOOTH_TOLERANCE
        })
}

fn extendable(solid: &Solid, open: &[FaceId], voids: &BTreeSet<FaceId>) -> BTreeSet<FaceId> {
    let opened: BTreeSet<FaceId> = open.iter().copied().collect();
    let mut blocked = voids.clone();

    for (edge, _) in solid.edges() {
        let faces = edge_faces(solid, edge);
        let closed_neighbour = faces.iter().any(|face| !opened.contains(face));

        if closed_neighbour && meets_smoothly(solid, edge, &faces) {
            blocked.extend(faces.iter().filter(|face| opened.contains(face)).copied());
        }
    }
    opened.difference(&blocked).copied().collect()
}

fn void_faces(solid: &Solid, open: &[FaceId]) -> Result<BTreeSet<FaceId>, ShellError> {
    let voids = match solid.void_shells() {
        Ok(voids) => voids,

        Err(TessellationError::Cancelled(interrupted)) => {
            return Err(ShellError::Cancelled(interrupted));
        }

        Err(error) => return Err(ShellError::Voids(error)),
    };
    Ok(open
        .iter()
        .filter(|face| {
            solid
                .face(**face)
                .is_some_and(|definition| voids.contains(&definition.shell()))
        })
        .copied()
        .collect())
}

struct Hollowed {
    solid: Solid,
    dropped: BTreeSet<FaceId>,
}

impl Hollowed {
    fn keeps_every_wall(&self, offsets: &Offsets<'_>, open: &[FaceId], feature: u64) -> bool {
        let present: BTreeSet<FaceName> = self.solid.faces().map(|(_, face)| face.name()).collect();
        offsets
            .solid
            .faces()
            .filter(|(id, _)| !open.contains(id) && !self.dropped.contains(id))
            .all(|(_, face)| present.contains(&FaceName::shell(feature, face.name())))
    }
}

struct Hollowing<'a> {
    body: &'a Solid,
    open: &'a [FaceId],
    voids: &'a BTreeSet<FaceId>,
    beyond: f64,
    feature: u64,
}

impl Hollowing<'_> {
    fn walled_off(&self, offsets: &Offsets<'_>, face: FaceId) -> Result<bool, ShellError> {
        let solid = offsets.solid;
        let flat = solid
            .face(face)
            .is_some_and(|definition| matches!(definition.surface(), Surface::Plane(_)));
        let alone = [face];

        Ok(flat
            && !self.open.contains(&face)
            && offsets.distance(face) > 0.0
            && extendable(solid, &alone, &BTreeSet::new()).contains(&face)
            && leaning_over(solid, face, &alone).is_none()
            && convex_all_round(solid, face)
            && void_faces(solid, &alone)?.is_empty())
    }

    fn inner(&self, offsets: &Offsets<'_>) -> Result<(inner::Inner, BTreeSet<FaceId>), ShellError> {
        let naming = inner::Naming::Shell(self.feature);
        let mut through = BTreeSet::new();
        let mut first = None;

        loop {
            let trial = offsets.opened_through(&through);

            let inner::Unbuilt { error, cut_through } =
                match inner::inner_or_cut_through(&trial, naming) {
                    Ok(inner) => return Ok((inner, through)),
                    Err(unbuilt) => unbuilt,
                };

            if matches!(error, ShellError::Cancelled(_)) {
                return Err(error);
            }

            let failure = first.take().unwrap_or(error);
            let mut more = false;

            for face in cut_through {
                if !through.contains(&face) && self.walled_off(offsets, face)? {
                    through.insert(face);
                    more = true;
                }
            }

            if !more {
                return Err(failure);
            }

            first = Some(failure);
        }
    }

    fn hollow(&self, offsets: &Offsets<'_>) -> Result<Hollowed, ShellError> {
        let open = self.open;
        let swept = open.iter().filter(|face| {
            offsets.distance(**face) > 0.0
                && !offsets.is_outward(**face)
                && !self.voids.contains(face)
        });

        for face in swept {
            if let Some(wall) = leaning_over(offsets.solid, *face, open) {
                return Err(ShellError::Overhang { open: *face, wall });
            }
        }

        let (
            inner::Inner {
                solid: mut inner,
                dropped,
            },
            through,
        ) = self.inner(offsets)?;

        for face in through {
            let wall = opening_behind(offsets, face, OPENING_REACH * offsets.reach, self.feature)?;

            inner = boolean(&inner, &wall, BooleanOperation::Difference)?;
        }

        for face in open.iter().filter(|face| !offsets.is_outward(**face)) {
            let prism = if self.voids.contains(face) {
                opening_behind(offsets, *face, self.beyond, self.feature)?
            } else {
                opening(&inner, offsets, *face, self.feature)?
            };

            inner = boolean(&inner, &prism, BooleanOperation::Union)?;
        }
        Ok(Hollowed {
            solid: boolean(self.body, &inner, BooleanOperation::Difference)?,
            dropped,
        })
    }
}

fn grown<'a>(
    solid: &'a Solid,
    open: &[FaceId],
    walls: &Walls,
) -> Result<Cow<'a, Solid>, ShellError> {
    if walls.side.outward_share() == 0.0 {
        return Ok(Cow::Borrowed(solid));
    }

    let offsets = Offsets::grown(solid, walls, open);
    let grown = inner::inner_solid(&offsets, inner::Naming::Kept)?.solid;

    if let CrossingCheck::Crossing(crossing) = grown.find_crossing()? {
        let original = |face: FaceId| {
            let name = grown.face(face)?.name();
            solid
                .faces()
                .find(|(_, original)| original.name() == name)
                .map(|(id, _)| id)
        };

        return Err(ShellError::walls_at(
            crossing.faces.into_iter().filter_map(original),
        ));
    }
    Ok(Cow::Owned(grown))
}

fn opens_curved(solid: &Solid, face: FaceId) -> Result<bool, ShellError> {
    let definition = solid.face(face).ok_or(ShellError::MissingFace(face))?;
    match definition.surface() {
        Surface::Plane(_) => Ok(false),

        Surface::Cylinder(_) | Surface::Cone(_) | Surface::Sphere(_) | Surface::Torus(_) => {
            Ok(true)
        }

        Surface::Extrusion(_) | Surface::Revolution(_) | Surface::BSpline(_) => {
            Err(ShellError::UnsupportedFace(face))
        }
    }
}

pub(crate) fn snapped(solid: &Solid, inward: BTreeMap<FaceId, f64>) -> Option<Solid> {
    let reach = inward.values().fold(LINEAR_RESOLUTION, |most, distance| {
        larger(most, distance.abs())
    });
    let offsets = Offsets {
        solid,
        reach,
        distances: inward,
        settled: SNAPPED_RESIDUAL,
        motions: None,
        squeezing: false,
    };
    inner::inner_solid(&offsets, inner::Naming::Kept)
        .ok()
        .filter(|inner| inner.dropped.is_empty())
        .map(|inner| inner.solid)
}

pub fn shell(
    solid: &Solid,
    open: &[FaceId],
    thickness: f64,
    feature: u64,
) -> Result<Solid, ShellError> {
    shell_walls(solid, open, &Walls::inside(thickness), feature)
}

pub fn shell_walls(
    solid: &Solid,
    open: &[FaceId],
    walls: &Walls,
    feature: u64,
) -> Result<Solid, ShellError> {
    hollow_out(solid, open, walls, feature).or_else(|error| {
        interrupt::check()?;
        Err(error)
    })
}

fn hollow_out(
    solid: &Solid,
    open: &[FaceId],
    walls: &Walls,
    feature: u64,
) -> Result<Solid, ShellError> {
    walls.check(solid, open)?;

    let mut curved = Vec::new();

    for face in open {
        if opens_curved(solid, *face)? {
            curved.push(*face);
        }
    }

    let voids = void_faces(solid, open)?;
    let outward = extendable(solid, open, &voids);

    if let Some(face) = curved.iter().find(|face| !outward.contains(face)) {
        return Err(ShellError::CurvedOpening(*face));
    }

    let body = grown(solid, open, walls)?;
    let hollowing = Hollowing {
        body: &body,
        open,
        voids: &voids,
        beyond: walls.side.outward_share() * walls.thickness,
        feature,
    };
    let inward = Offsets::walls(solid, walls, &BTreeSet::new());

    if outward.is_empty() {
        return hollowing.hollow(&inward).map(|hollowed| hollowed.solid);
    }

    let extended = Offsets::walls(solid, walls, &outward);
    let first = match hollowing.hollow(&extended) {
        Ok(result) if result.keeps_every_wall(&extended, open, feature) => return Ok(result.solid),
        Ok(_) => ShellError::TooThick,
        Err(error @ ShellError::Cancelled(_)) => return Err(error),
        Err(error) => error,
    };

    if !curved.is_empty() {
        return Err(first);
    }
    hollowing
        .hollow(&inward)
        .map(|hollowed| hollowed.solid)
        .map_err(|inward_error| match first {
            ShellError::TooThick if inward_error.names_the_cause() => inward_error,
            other => other,
        })
}
