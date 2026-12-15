#[cfg(test)]
mod blended_corner_tests;
mod chain;
mod chamfer_corner;
mod chord;
#[cfg(test)]
mod chord_tests;
mod corner;
mod feet;
mod general;
#[cfg(test)]
mod leaning_seam_tests;
mod loft;
#[cfg(test)]
mod lofted_tests;
#[cfg(test)]
mod oblique_end_tests;
#[cfg(test)]
mod opening_tests;
mod round_end;
mod rounding;
mod seam;
mod section;
mod station;
#[cfg(test)]
mod survey;
#[cfg(test)]
mod tests;
mod wall_end;

use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
    f64::consts::{PI, TAU},
};

use caditor_geometry::{Aabb, Plane, Point2, Point3, RigidTransform, Vector2, Vector3, larger};
use thiserror::Error;

use self::{
    chain::Chain,
    chamfer_corner::ChamferCorner,
    corner::Corner,
    round_end::{Cut, Round},
    seam::Seam,
    section::{
        BLEND_CURVE, Blend, FIRST_SIDE, Miss, SECOND_SIDE, Section, SectionCurve, SectionSide, Side,
    },
    wall_end::{Filled, WallEnds},
};
pub use self::{
    chord::{ChordError, chord_fillet_radius},
    loft::LoftError,
    rounding::RoundingError,
};
use crate::{
    boolean::{BooleanError, BooleanOperation, boolean},
    build::{AngularExtent, Axis2, LinearExtent, SweepError, extrude, revolve},
    curve::{Circle, Curve, Line},
    interrupt::{self, Interrupted},
    intersect::{boxes_overlap, intersect_curves},
    interval::Interval,
    naming::{EdgeNaming, EdgeReference, FaceName, FaceOrigin, ReferenceError},
    profile::{Profile, ProfileCurve, ProfileError, ProfileShape, Selection},
    surface::Surface,
    tolerance::LINEAR_RESOLUTION,
    topology::{EdgeId, FaceContainment, FaceId, PointClass, Solid, SolidClassifier, VertexId},
};

const DIRECTION_TOLERANCE: f64 = 1e-7;
const SMOOTH_TOLERANCE: f64 = 1e-6;
const TANGENT_CONTINUITY: f64 = 1e-6;
const TANGENT_FACE_ANGLE: f64 = 0.01;
const TANGENT_FACE_SAMPLES: [f64; 3] = [0.25, 0.5, 0.75];
const PERPENDICULAR_END: f64 = 1e-9;
const SHALLOWEST_END: f64 = 0.1;
const END_MARGIN: f64 = 0.25;
const MITRE_REACH: f64 = 2.0;
const CUTTER_SCALE: f64 = 4.0;
const CLEARANCE: f64 = 0.25;
const SMALLEST_RADIUS: f64 = 10.0 * LINEAR_RESOLUTION;
const APART_TOOLS: f64 = 10.0 * LINEAR_RESOLUTION;
const SMALLEST_ANGLE: f64 = 1e-6;
const BOUNDARY_SAMPLES: usize = 16;
const SUNK_STATIONS: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BlendShape {
    Fillet {
        radius: f64,
    },
    Chamfer {
        distance: f64,
    },
    TwoDistanceChamfer {
        first: f64,
        second: f64,
        flipped: bool,
    },
    AngledChamfer {
        distance: f64,
        angle: f64,
        flipped: bool,
    },
}

impl BlendShape {
    fn sizes(self) -> Vec<f64> {
        match self {
            Self::Fillet { radius } => vec![radius],
            Self::Chamfer { distance } | Self::AngledChamfer { distance, .. } => vec![distance],
            Self::TwoDistanceChamfer { first, second, .. } => vec![first, second],
        }
    }

    fn check(self) -> Result<(), BlendError> {
        if self
            .sizes()
            .iter()
            .any(|size| !size.is_finite() || *size <= LINEAR_RESOLUTION)
        {
            return Err(BlendError::InvalidSize);
        }
        match self {
            Self::AngledChamfer { angle, .. }
                if !angle.is_finite()
                    || angle <= SMALLEST_ANGLE
                    || angle >= PI - SMALLEST_ANGLE =>
            {
                Err(BlendError::InvalidAngle)
            }

            _ => Ok(()),
        }
    }

    fn origin(self, feature: u64) -> FaceOrigin {
        match self {
            Self::Fillet { .. } => FaceOrigin::Fillet { feature },

            Self::Chamfer { .. } | Self::TwoDistanceChamfer { .. } | Self::AngledChamfer { .. } => {
                FaceOrigin::Chamfer { feature }
            }
        }
    }

    fn cut(self, geometry: &EdgeGeometry, measured_on: Side) -> Result<Blend, BlendError> {
        let section = &geometry.section;
        let too_large = BlendError::TooLarge(geometry.edge);
        match self {
            Self::Fillet { radius } => section.fillet(radius).ok_or(too_large),
            Self::Chamfer { distance } => section.chamfer([distance, distance]).ok_or(too_large),
            Self::TwoDistanceChamfer { first, second, .. } => match measured_on {
                Side::First => section.chamfer([first, second]),
                Side::Second => section.chamfer([second, first]),
            }
            .ok_or(too_large),
            Self::AngledChamfer {
                distance, angle, ..
            } => section
                .angled_chamfer(measured_on, distance, angle)
                .map_err(|miss| match miss {
                    Miss::Short => too_large,
                    Miss::Angle => BlendError::AngleMisses(geometry.edge),
                }),
        }
    }

    fn flipped(self) -> bool {
        match self {
            Self::TwoDistanceChamfer { flipped, .. } | Self::AngledChamfer { flipped, .. } => {
                flipped
            }

            Self::Fillet { .. } | Self::Chamfer { .. } => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Error)]
pub enum BlendError {
    #[error("the size is not a finite number above 0.000001 mm")]
    InvalidSize,
    #[error("the angle is not between 0 and 180 degrees")]
    InvalidAngle,
    #[error("the cut at the chosen angle never meets the second face next to edge {0:?}")]
    AngleMisses(EdgeId),
    #[error("no edge is chosen")]
    NoEdges,
    #[error("edge {0:?} is not part of the solid")]
    MissingEdge(EdgeId),
    #[error(
        "edge {0:?} does not lie between two faces, or turns from an outer corner to an inner one"
    )]
    Unsupported(EdgeId),
    #[error("the faces meet smoothly at edge {0:?}")]
    Smooth(EdgeId),
    #[error("the size does not fit on the faces next to edge {0:?}")]
    TooLarge(EdgeId),
    #[error("the faces at edge {0:?} meet back to back, leaving no corner to blend")]
    BackToBack(EdgeId),
    #[error("the blend around edge {0:?} would reach past its own start to close off its ends")]
    WrapsAround(EdgeId),
    #[error("edge {edge:?} ends at vertex {vertex:?} where the blend cannot be closed off")]
    UnsupportedEnd {
        edge: EdgeId,
        vertex: Option<VertexId>,
    },
    #[error("edge {0:?} could not be found again after the concave edges were filled")]
    Lost(EdgeId),
    #[error("after the concave edges were filled: {0}")]
    AfterFill(Box<BlendError>),
    #[error("the blend shape could not be built: {error}")]
    Profile {
        error: ProfileError,
        edge: Option<EdgeId>,
    },
    #[error("the blend shape could not be swept: {error}")]
    Sweep {
        error: SweepError,
        edge: Option<EdgeId>,
    },
    #[error("{error}")]
    Boolean {
        error: BooleanError,
        edge: Option<EdgeId>,
    },
    #[error("the faces next to edge {0:?} curve too sharply for the blend to follow them")]
    Intricate(EdgeId),
    #[error("the blend shape could not be lofted: {error}")]
    Loft {
        error: LoftError,
        edge: Option<EdgeId>,
    },
    #[error("the rounded faces could not be fitted: {error}")]
    Rounding {
        error: RoundingError,
        edge: Option<EdgeId>,
    },
    #[error(transparent)]
    Cancelled(#[from] Interrupted),
}

impl From<ProfileError> for BlendError {
    fn from(error: ProfileError) -> Self {
        match error {
            ProfileError::Cancelled(interrupted) => Self::Cancelled(interrupted),
            error => Self::Profile { error, edge: None },
        }
    }
}

impl From<SweepError> for BlendError {
    fn from(error: SweepError) -> Self {
        match error {
            SweepError::Cancelled(interrupted) => Self::Cancelled(interrupted),
            error => Self::Sweep { error, edge: None },
        }
    }
}

impl From<BooleanError> for BlendError {
    fn from(error: BooleanError) -> Self {
        match error {
            BooleanError::Cancelled(interrupted) => Self::Cancelled(interrupted),
            error => Self::Boolean { error, edge: None },
        }
    }
}

impl From<RoundingError> for BlendError {
    fn from(error: RoundingError) -> Self {
        match error {
            RoundingError::Cancelled(interrupted) => Self::Cancelled(interrupted),
            error => Self::Rounding { error, edge: None },
        }
    }
}

impl BlendError {
    fn remapped(self, map: impl Fn(EdgeId) -> Option<EdgeId>) -> Self {
        let Some(original) = self.edge().map(&map) else {
            return self;
        };
        let Some(edge) = original else {
            return Self::AfterFill(Box::new(self));
        };
        match self {
            Self::MissingEdge(_) => Self::MissingEdge(edge),
            Self::Unsupported(_) => Self::Unsupported(edge),
            Self::Smooth(_) => Self::Smooth(edge),
            Self::TooLarge(_) => Self::TooLarge(edge),
            Self::BackToBack(_) => Self::BackToBack(edge),
            Self::AngleMisses(_) => Self::AngleMisses(edge),
            Self::WrapsAround(_) => Self::WrapsAround(edge),
            Self::Intricate(_) => Self::Intricate(edge),
            Self::UnsupportedEnd { .. } => Self::UnsupportedEnd { edge, vertex: None },
            Self::Loft { error, .. } => Self::Loft {
                error,
                edge: Some(edge),
            },
            Self::Rounding { error, .. } => Self::Rounding {
                error,
                edge: Some(edge),
            },
            Self::Profile { error, .. } => Self::Profile {
                error,
                edge: Some(edge),
            },
            Self::Sweep { error, .. } => Self::Sweep {
                error,
                edge: Some(edge),
            },
            Self::Boolean { error, .. } => Self::Boolean {
                error,
                edge: Some(edge),
            },
            other => other,
        }
    }

    fn at(self, edge: Option<EdgeId>) -> Self {
        match self {
            Self::Profile { error, edge: None } => Self::Profile { error, edge },
            Self::Sweep { error, edge: None } => Self::Sweep { error, edge },
            Self::Boolean { error, edge: None } => Self::Boolean { error, edge },
            Self::Loft { error, edge: None } => Self::Loft { error, edge },
            Self::Rounding { error, edge: None } => Self::Rounding { error, edge },
            other => other,
        }
    }

    pub fn edge(&self) -> Option<EdgeId> {
        match self {
            Self::MissingEdge(edge)
            | Self::Unsupported(edge)
            | Self::Smooth(edge)
            | Self::TooLarge(edge)
            | Self::BackToBack(edge)
            | Self::AngleMisses(edge)
            | Self::WrapsAround(edge)
            | Self::Intricate(edge)
            | Self::Lost(edge)
            | Self::UnsupportedEnd { edge, .. } => Some(*edge),
            Self::Profile { edge, .. }
            | Self::Sweep { edge, .. }
            | Self::Boolean { edge, .. }
            | Self::Loft { edge, .. }
            | Self::Rounding { edge, .. } => *edge,
            Self::InvalidSize
            | Self::InvalidAngle
            | Self::AfterFill(_)
            | Self::NoEdges
            | Self::Cancelled(_) => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Sweep {
    Along { length: f64 },
    Around { angle: f64, closed: bool },
}

impl Sweep {
    fn extent(self) -> f64 {
        match self {
            Self::Along { length } => length,
            Self::Around { angle, .. } => angle,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct EdgeGeometry {
    edge: EdgeId,
    faces: [FaceId; 2],
    frame: Plane,
    sweep: Sweep,
    section: Section,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Blended {
    edge: EdgeId,
    faces: [FaceId; 2],
    convex: bool,
}

impl EdgeGeometry {
    fn blended(&self) -> Blended {
        Blended {
            edge: self.edge,
            faces: self.faces,
            convex: self.section.convex,
        }
    }

    fn place(&self, point: Point2, fraction: f64) -> Option<Point3> {
        self.place_at(point, fraction * self.sweep.extent())
    }

    fn place_at(&self, point: Point2, travelled: f64) -> Option<Point3> {
        let local = self.frame.to_world(point);
        match self.sweep {
            Sweep::Along { .. } => Some(local + self.frame.normal() * travelled),

            Sweep::Around { .. } => {
                RigidTransform::rotation_about(self.frame.origin(), self.frame.y_axis(), travelled)
                    .map(|turn| turn.apply_point(local))
            }
        }
    }

    fn own_run(&self) -> [f64; 2] {
        [0.0, self.sweep.extent()]
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum End {
    Flush,
    Extended(f64),
    Clipped {
        extension: f64,
        plane: Plane,
    },
    Trimmed {
        extension: f64,
        round: Round,
        at: Point3,
        out: Vector3,
    },
    Setback(f64),
    OntoSeam(f64),
}

impl End {
    fn extension(self) -> f64 {
        match self {
            Self::Flush => 0.0,
            Self::Extended(extension)
            | Self::Clipped { extension, .. }
            | Self::Trimmed { extension, .. } => extension,
            Self::Setback(distance) => -distance,
            Self::OntoSeam(extension) => extension,
        }
    }

    fn uncut_extension(self) -> f64 {
        match self {
            Self::Extended(extension) => extension,
            Self::Setback(distance) => -distance,
            Self::Flush | Self::Clipped { .. } | Self::Trimmed { .. } | Self::OntoSeam(_) => 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Named {
    name: FaceName,
    origin: Option<FaceOrigin>,
}

fn face_normal(solid: &Solid, face: FaceId, point: Point3) -> Option<Vector3> {
    let definition = solid.face(face)?;
    let surface = definition.surface();
    let uv = surface.project(point, None);
    Some(surface.normal(uv.x, uv.y)? * definition.sense().sign())
}

fn edge_faces(solid: &Solid, edge: EdgeId) -> Vec<(FaceId, bool)> {
    solid
        .edge(edge)
        .into_iter()
        .flat_map(|definition| definition.coedges())
        .filter_map(|coedge| {
            let face = solid.coedge_face(*coedge)?;
            Some((face, solid.coedge(*coedge)?.sense().is_same()))
        })
        .collect()
}

fn parallel_within(a: Vector3, b: Vector3, tolerance: f64) -> bool {
    a.cross(b).length() <= tolerance
}

fn smooth_within(a: Vector3, b: Vector3) -> bool {
    a.dot(b) > 0.0 && parallel_within(a, b, SMOOTH_TOLERANCE)
}

fn knife_within(a: Vector3, b: Vector3) -> bool {
    a.dot(b) < 0.0 && parallel_within(a, b, SMOOTH_TOLERANCE)
}

fn on_axis(point: Point3, origin: Point3, axis: Vector3) -> bool {
    (point - origin).cross(axis).length() <= LINEAR_RESOLUTION
}

fn flat(vector: Vector3, frame: &Plane) -> Vector2 {
    Vector2::new(vector.dot(frame.x_axis()), vector.dot(frame.y_axis()))
}

fn along_curve(surface: &Surface, direction: Vector3, frame: &Plane) -> Option<SectionCurve> {
    match surface {
        Surface::Plane(plane) => (plane.frame().normal().dot(direction).abs()
            <= DIRECTION_TOLERANCE)
            .then_some(SectionCurve::Line),

        Surface::Cylinder(cylinder) => {
            let axis = cylinder.frame();
            parallel_within(axis.normal(), direction, DIRECTION_TOLERANCE).then(|| {
                SectionCurve::Circle {
                    center: frame.to_local(axis.origin()),
                    radius: cylinder.radius(),
                }
            })
        }

        _ => None,
    }
}

fn around_curve(
    surface: &Surface,
    center: Point3,
    axis: Vector3,
    frame: &Plane,
) -> Option<SectionCurve> {
    let coaxial = |origin: Point3, normal: Vector3| {
        parallel_within(normal, axis, DIRECTION_TOLERANCE) && on_axis(origin, center, axis)
    };
    match surface {
        Surface::Plane(plane) => parallel_within(plane.frame().normal(), axis, DIRECTION_TOLERANCE)
            .then_some(SectionCurve::Line),

        Surface::Cylinder(cylinder) => {
            coaxial(cylinder.frame().origin(), cylinder.frame().normal())
                .then_some(SectionCurve::Line)
        }

        Surface::Cone(cone) => {
            coaxial(cone.frame().origin(), cone.frame().normal()).then_some(SectionCurve::Line)
        }

        Surface::Sphere(sphere) => {
            on_axis(sphere.center(), center, axis).then(|| SectionCurve::Circle {
                center: frame.to_local(sphere.center()),
                radius: sphere.radius(),
            })
        }

        Surface::Torus(torus) => {
            coaxial(torus.frame().origin(), torus.frame().normal()).then(|| SectionCurve::Circle {
                center: frame.to_local(torus.frame().origin())
                    + Vector2::new(torus.major_radius(), 0.0),
                radius: torus.minor_radius(),
            })
        }

        Surface::Extrusion(_) | Surface::Revolution(_) | Surface::BSpline(_) => None,
    }
}

fn analyze(solid: &Solid, edge: EdgeId) -> Result<EdgeGeometry, BlendError> {
    let definition = solid.edge(edge).ok_or(BlendError::MissingEdge(edge))?;
    let unsupported = || BlendError::Unsupported(edge);
    let sides = edge_faces(solid, edge);
    let [(first_face, first_same), (second_face, second_same)] = sides.as_slice() else {
        return Err(unsupported());
    };

    if first_face == second_face {
        return Err(unsupported());
    }

    let interval = definition.interval();
    let start = definition.curve().point(interval.start());
    let tangent = definition
        .curve()
        .evaluate(interval.start())
        .first
        .try_normalize()
        .ok_or_else(unsupported)?;
    let normals = [
        face_normal(solid, *first_face, start).ok_or_else(unsupported)?,
        face_normal(solid, *second_face, start).ok_or_else(unsupported)?,
    ];

    if smooth_within(normals[0], normals[1]) {
        return Err(BlendError::Smooth(edge));
    }

    if knife_within(normals[0], normals[1]) {
        return Err(BlendError::BackToBack(edge));
    }

    let inward = [
        normals[0].cross(if *first_same { tangent } else { -tangent }),
        normals[1].cross(if *second_same { tangent } else { -tangent }),
    ];
    let (frame, sweep, corner) = match definition.curve() {
        Curve::Line(_) => {
            let frame = Plane::from_frame(start, tangent, inward[0]).ok_or_else(unsupported)?;
            (
                frame,
                Sweep::Along {
                    length: interval.length(),
                },
                Point2::ZERO,
            )
        }

        Curve::Circle(circle) => {
            let axis = circle.frame().normal();
            let radial = (start - circle.center())
                .try_normalize()
                .ok_or_else(unsupported)?;

            let frame = Plane::from_frame(circle.center(), radial.cross(axis), radial)
                .ok_or_else(unsupported)?;
            (
                frame,
                Sweep::Around {
                    angle: interval.length(),
                    closed: definition.is_closed(),
                },
                Point2::new(circle.radius(), 0.0),
            )
        }

        _ => return Err(unsupported()),
    };

    let curve = |face: FaceId| -> Result<SectionCurve, BlendError> {
        let surface = solid.face(face).ok_or_else(unsupported)?.surface();
        match (definition.curve(), sweep) {
            (Curve::Circle(circle), Sweep::Around { .. }) => {
                around_curve(surface, circle.center(), circle.frame().normal(), &frame)
            }

            _ => along_curve(surface, tangent, &frame),
        }
        .ok_or_else(unsupported)
    };
    let side =
        |inward: Vector3, normal: Vector3, face: FaceId| -> Result<SectionSide, BlendError> {
            let flat_inward = flat(inward, &frame)
                .try_normalize()
                .ok_or_else(unsupported)?;
            let flat_normal = flat(normal, &frame)
                .try_normalize()
                .ok_or_else(unsupported)?;
            Ok(SectionSide {
                curve: curve(face)?,
                inward: flat_inward,
                normal: flat_normal,
            })
        };
    let sides = [
        side(inward[0], normals[0], *first_face)?,
        side(inward[1], normals[1], *second_face)?,
    ];
    let convex = normals[1].dot(inward[0]) < 0.0;
    Ok(EdgeGeometry {
        edge,
        faces: [*first_face, *second_face],
        frame,
        sweep,
        section: Section {
            corner,
            sides,
            convex,
        },
    })
}

struct Topology {
    around: BTreeMap<VertexId, Vec<EdgeId>>,
}

impl Topology {
    fn new(solid: &Solid) -> Self {
        let mut around: BTreeMap<VertexId, Vec<EdgeId>> = BTreeMap::new();

        for (id, edge) in solid.edges() {
            around.entry(edge.start()).or_default().push(id);

            if edge.end() != edge.start() {
                around.entry(edge.end()).or_default().push(id);
            }
        }
        Self { around }
    }

    fn edges_at(&self, vertex: VertexId) -> &[EdgeId] {
        self.around.get(&vertex).map_or(&[], Vec::as_slice)
    }
}

fn leaving(solid: &Solid, edge: EdgeId, vertex: VertexId) -> Option<Vector3> {
    let definition = solid.edge(edge)?;

    if definition.is_closed() {
        return None;
    }

    let interval = definition.interval();
    let (parameter, sign) = if definition.start() == vertex {
        (interval.start(), -1.0)
    } else if definition.end() == vertex {
        (interval.end(), 1.0)
    } else {
        return None;
    };
    Some(
        definition
            .curve()
            .evaluate(parameter)
            .first
            .try_normalize()?
            * sign,
    )
}

fn face_set(solid: &Solid, edge: EdgeId) -> BTreeSet<FaceId> {
    edge_faces(solid, edge)
        .into_iter()
        .map(|(face, _)| face)
        .collect()
}

fn continues(solid: &Solid, edge: EdgeId, other: EdgeId, vertex: VertexId) -> bool {
    if edge == other {
        return false;
    }

    let (Some(out), Some(other_out)) =
        (leaving(solid, edge, vertex), leaving(solid, other, vertex))
    else {
        return false;
    };
    out.dot(other_out) <= -1.0 + TANGENT_CONTINUITY
        && !face_set(solid, edge).is_disjoint(&face_set(solid, other))
}

fn is_sharp(solid: &Solid, edge: EdgeId, at: Point3) -> bool {
    let faces = edge_faces(solid, edge);
    let [(first, _), (second, _)] = faces.as_slice() else {
        return false;
    };
    match (
        face_normal(solid, *first, at),
        face_normal(solid, *second, at),
    ) {
        (Some(a), Some(b)) => !smooth_within(a, b),
        _ => false,
    }
}

fn propagate(
    solid: &Solid,
    topology: &Topology,
    edges: &[EdgeId],
) -> Result<Vec<EdgeId>, BlendError> {
    let mut chosen = BTreeSet::new();
    let mut queue = Vec::new();
    let mut smooth = None;

    for edge in edges {
        let Some(definition) = solid.edge(*edge) else {
            return Err(BlendError::MissingEdge(*edge));
        };
        let start = definition.curve().point(definition.interval().start());

        if !is_sharp(solid, *edge, start) {
            smooth = smooth.or(Some(*edge));
            continue;
        }

        if chosen.insert(*edge) {
            queue.push(*edge);
        }
    }

    if let (true, Some(edge)) = (chosen.is_empty(), smooth) {
        return Err(BlendError::Smooth(edge));
    }

    follow(solid, topology, &mut chosen, queue, is_sharp);
    Ok(chosen.into_iter().collect())
}

fn follow(
    solid: &Solid,
    topology: &Topology,
    chosen: &mut BTreeSet<EdgeId>,
    mut queue: Vec<EdgeId>,
    admits: impl Fn(&Solid, EdgeId, Point3) -> bool,
) {
    while let Some(edge) = queue.pop() {
        let Some(definition) = solid.edge(edge) else {
            continue;
        };

        for vertex in [definition.start(), definition.end()] {
            let Some(point) = solid.vertex(vertex).map(|vertex| vertex.point()) else {
                continue;
            };

            for other in topology.edges_at(vertex) {
                if !chosen.contains(other)
                    && continues(solid, edge, *other, vertex)
                    && admits(solid, *other, point)
                {
                    chosen.insert(*other);
                    queue.push(*other);
                }
            }
        }
    }
}

struct Ends {
    at: [End; 2],
    faces: [Option<FaceId>; 2],
    beside: [Vec<(Point3, FaceId)>; 2],
}

struct Surroundings<'a> {
    solid: &'a Solid,
    topology: &'a Topology,
    chosen: &'a BTreeSet<EdgeId>,
    corners: &'a BTreeMap<VertexId, Corner>,
    seams: &'a BTreeMap<VertexId, Seam>,
    walls: &'a WallEnds,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SquareEnd {
    Flush,
    Past,
}

fn end_at(
    around: &Surroundings<'_>,
    geometry: &Blended,
    vertex: VertexId,
    reach: f64,
    square: SquareEnd,
) -> Result<(End, Option<FaceId>), BlendError> {
    let Surroundings {
        solid,
        topology,
        chosen,
        corners,
        seams,
        walls,
    } = *around;
    let edge = geometry.edge;

    if let Some(setback) = corners
        .get(&vertex)
        .and_then(|corner| corner.setbacks.get(&edge))
    {
        return Ok((End::Setback(*setback), None));
    }

    if let Some(seam) = seams.get(&vertex).filter(|seam| seam.edge == edge) {
        return Ok((seam.end(), None));
    }

    let refused = BlendError::UnsupportedEnd {
        edge,
        vertex: Some(vertex),
    };
    let out = leaving(solid, edge, vertex).ok_or(refused.clone())?;
    let continued = topology
        .edges_at(vertex)
        .iter()
        .any(|other| chosen.contains(other) && continues(solid, edge, *other, vertex));

    if continued {
        return Ok((End::Flush, None));
    }

    let own: BTreeSet<FaceId> = geometry.faces.into_iter().collect();
    let others: Vec<FaceId> = topology
        .edges_at(vertex)
        .iter()
        .flat_map(|other| face_set(solid, *other))
        .filter(|face| !own.contains(face))
        .collect::<BTreeSet<FaceId>>()
        .into_iter()
        .collect();
    let point = solid.vertex(vertex).ok_or(refused.clone())?.point();

    let end_face = if let [only] = others[..] {
        only
    } else {
        let through = out_through_corner(around, geometry, vertex, point, out, &others, reach)
            .or_else(|| out_through_blends(around, geometry, vertex, point, out, &others, reach));

        if let Some(end) = through {
            return Ok((end, None));
        }
        spanning_end_face(solid, topology, geometry, vertex, point, &others)
            .ok_or(refused.clone())?
    };

    let normal = face_normal(solid, end_face, point).ok_or(refused.clone())?;
    let cosine = normal.dot(out);
    let planar = is_planar(solid, end_face);
    let free = geometry.convex == (cosine > 0.0);

    if !free && let Some(mitre) = mitre(around, geometry, vertex, point, end_face, reach) {
        return Ok((mitre, Some(end_face)));
    }

    if let Some(clipped) = walls.end(solid, geometry, (vertex, point), out, reach) {
        return Ok((clipped, Some(end_face)));
    }

    if planar && square == SquareEnd::Flush && cosine.abs() >= 1.0 - PERPENDICULAR_END {
        return Ok((End::Flush, Some(end_face)));
    }

    if cosine.abs() < SHALLOWEST_END {
        return Err(refused);
    }

    let extension = extension_past(cosine, reach);

    if free {
        return Ok((End::Extended(extension), Some(end_face)));
    }

    if !planar {
        let round = Round::of(solid, end_face).ok_or(refused)?;

        return Ok((
            End::Trimmed {
                extension: extension + reach,
                round,
                at: point,
                out,
            },
            Some(end_face),
        ));
    }

    let plane = Plane::new(point, normal * cosine.signum()).ok_or(refused)?;
    Ok((End::Clipped { extension, plane }, Some(end_face)))
}

fn spanning_end_face(
    solid: &Solid,
    topology: &Topology,
    geometry: &Blended,
    vertex: VertexId,
    point: Point3,
    end_faces: &[FaceId],
) -> Option<FaceId> {
    let rims: Vec<(Vector3, BTreeSet<FaceId>)> = topology
        .edges_at(vertex)
        .iter()
        .filter(|other| **other != geometry.edge)
        .filter_map(|other| {
            let faces = face_set(solid, *other);
            let borders_own = geometry
                .faces
                .iter()
                .filter(|face| faces.contains(face))
                .count()
                == 1;
            borders_own.then(|| leaving(solid, *other, vertex).map(|out| (out, faces)))
        })
        .collect::<Option<_>>()?;
    let rimmed_all_round = geometry
        .faces
        .iter()
        .all(|face| rims.iter().any(|(_, faces)| faces.contains(face)));

    if !rimmed_all_round {
        return None;
    }

    let spanning: Vec<FaceId> = end_faces
        .iter()
        .copied()
        .filter(|face| is_planar(solid, *face))
        .filter(|face| rims.iter().any(|(_, faces)| faces.contains(face)))
        .filter(|face| {
            face_normal(solid, *face, point).is_some_and(|normal| {
                rims.iter()
                    .all(|(out, _)| normal.dot(*out).abs() <= DIRECTION_TOLERANCE)
            })
        })
        .collect();
    let [face] = spanning[..] else {
        return None;
    };
    Some(face)
}

fn extension_past(cosine: f64, reach: f64) -> f64 {
    reach * ((1.0 - cosine * cosine).max(0.0).sqrt() / cosine.abs() + END_MARGIN)
}

fn out_through_corner(
    around: &Surroundings<'_>,
    geometry: &Blended,
    vertex: VertexId,
    point: Point3,
    out: Vector3,
    end_faces: &[FaceId],
    reach: f64,
) -> Option<End> {
    let solid = around.solid;
    let same_kind_all_round = around.topology.edges_at(vertex).iter().all(|edge| {
        analyze(solid, *edge).is_ok_and(|other| other.section.convex == geometry.convex)
    });

    if end_faces.len() < 2 || !same_kind_all_round {
        return None;
    }

    let mut extension: f64 = 0.0;

    for face in end_faces {
        let cosine = face_normal(solid, *face, point)?.dot(out);
        let free = geometry.convex == (cosine > 0.0);

        if !is_planar(solid, *face) || !free || cosine.abs() < SHALLOWEST_END {
            return None;
        }

        extension = extension.max(extension_past(cosine, reach));
    }
    Some(End::Extended(extension))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Meeting {
    Smooth,
    Convex,
    Concave,
}

impl Meeting {
    fn sharp(convex: bool) -> Self {
        if convex { Self::Convex } else { Self::Concave }
    }
}

fn meeting_at(solid: &Solid, edge: EdgeId, point: Point3) -> Option<Meeting> {
    let definition = solid.edge(edge)?;
    let sides = edge_faces(solid, edge);
    let [(first, first_same), (second, _)] = sides.as_slice() else {
        return None;
    };
    let parameter = definition
        .curve()
        .closest_parameter(point, definition.interval());

    let tangent = definition
        .curve()
        .evaluate(parameter)
        .first
        .try_normalize()?;
    let normals = [
        face_normal(solid, *first, point)?,
        face_normal(solid, *second, point)?,
    ];

    if smooth_within(normals[0], normals[1]) {
        return Some(Meeting::Smooth);
    }

    let inward = normals[0].cross(if *first_same { tangent } else { -tangent });
    Some(Meeting::sharp(normals[1].dot(inward) < 0.0))
}

fn boundary_samples(solid: &Solid, face: FaceId) -> impl Iterator<Item = Point3> {
    bounding_edges(solid, face)
        .into_iter()
        .filter_map(|edge| solid.edge(edge))
        .flat_map(|edge| {
            let interval = edge.interval();
            (0..=BOUNDARY_SAMPLES).map(move |index| {
                let fraction = index as f64 / BOUNDARY_SAMPLES as f64;
                edge.curve().point(interval.at(fraction))
            })
        })
}

fn farthest_along(solid: &Solid, face: FaceId, point: Point3, out: Vector3) -> Option<f64> {
    boundary_samples(solid, face)
        .map(|sample| (sample - point).dot(out))
        .reduce(larger)
}

fn curves_alike(solid: &Solid, face: FaceId, point: Point3, normal: Vector3, convex: bool) -> bool {
    boundary_samples(solid, face).all(|sample| {
        let over = (sample - point).dot(normal);
        if convex {
            over <= LINEAR_RESOLUTION
        } else {
            over >= -LINEAR_RESOLUTION
        }
    })
}

fn out_through_blends(
    around: &Surroundings<'_>,
    geometry: &Blended,
    vertex: VertexId,
    point: Point3,
    out: Vector3,
    end_faces: &[FaceId],
    reach: f64,
) -> Option<End> {
    let solid = around.solid;
    let kind = Meeting::sharp(geometry.convex);

    let alike_all_round = around.topology.edges_at(vertex).iter().all(|edge| {
        meeting_at(solid, *edge, point)
            .is_some_and(|meeting| meeting == kind || meeting == Meeting::Smooth)
    });

    if end_faces.len() < 2 || !alike_all_round {
        return None;
    }

    let own = [
        face_normal(solid, geometry.faces[0], point)?,
        face_normal(solid, geometry.faces[1], point)?,
    ];
    let mut extension: f64 = 0.0;
    let mut rising = false;

    for face in end_faces {
        let normal = face_normal(solid, *face, point)?;

        if own.iter().any(|own| smooth_within(*own, normal)) {
            if !curves_alike(solid, *face, point, normal, geometry.convex) {
                return None;
            }

            rising = true;

            let farthest = farthest_along(solid, *face, point, out)?;

            extension = extension.max(farthest + END_MARGIN * reach);
            continue;
        }

        let cosine = normal.dot(out);
        let free = geometry.convex == (cosine > 0.0);

        if !is_planar(solid, *face) || !free || cosine.abs() < SHALLOWEST_END {
            return None;
        }

        extension = extension.max(extension_past(cosine, reach));
    }

    let beyond = point + out * extension;
    let wanted = if geometry.convex {
        PointClass::Outside
    } else {
        PointClass::Inside
    };
    (rising && solid.classify_point(beyond) == wanted).then_some(End::Extended(extension))
}

fn is_planar(solid: &Solid, face: FaceId) -> bool {
    matches!(
        solid.face(face).map(|face| face.surface()),
        Some(Surface::Plane(_))
    )
}

fn is_straight(solid: &Solid, edge: EdgeId) -> bool {
    matches!(
        solid.edge(edge).map(|edge| edge.curve()),
        Some(Curve::Line(_))
    )
}

fn mitre(
    around: &Surroundings<'_>,
    geometry: &Blended,
    vertex: VertexId,
    point: Point3,
    end_face: FaceId,
    reach: f64,
) -> Option<End> {
    let solid = around.solid;
    let edge = geometry.edge;

    if !is_straight(solid, edge) {
        return None;
    }

    let own: BTreeSet<FaceId> = geometry.faces.into_iter().collect();
    let partner = around.topology.edges_at(vertex).iter().find(|other| {
        let faces = face_set(solid, **other);
        let common: Vec<&FaceId> = faces.intersection(&own).collect();
        **other != edge
            && around.chosen.contains(*other)
            && faces.contains(&end_face)
            && matches!(common.as_slice(), [common] if is_planar(solid, **common))
    })?;
    let alike = analyze(solid, *partner).is_ok_and(|other| other.section.convex == geometry.convex);

    if !alike || !is_straight(solid, *partner) {
        return None;
    }

    let out = leaving(solid, edge, vertex)?;
    let other_out = leaving(solid, *partner, vertex)?;

    let cosine = out.dot(other_out);
    let half_tangent = ((1.0 - cosine) / (1.0 + cosine)).max(0.0).sqrt();

    if !half_tangent.is_finite() || half_tangent < SHALLOWEST_END {
        return None;
    }

    let plane = Plane::new(point, (out - other_out).try_normalize()?)?;
    Some(End::Clipped {
        extension: reach * (MITRE_REACH / half_tangent + END_MARGIN),
        plane,
    })
}

enum Span {
    Between(Box<Ends>),
    UsedUpByCorners,
}

fn ends(
    around: &Surroundings<'_>,
    geometry: &EdgeGeometry,
    reach: f64,
) -> Result<Span, BlendError> {
    let definition = around
        .solid
        .edge(geometry.edge)
        .ok_or(BlendError::MissingEdge(geometry.edge))?;

    if definition.is_closed() {
        return Ok(Span::Between(Box::new(Ends {
            at: [End::Flush, End::Flush],
            faces: [None, None],
            beside: [Vec::new(), Vec::new()],
        })));
    }

    let blended = geometry.blended();
    let (start, start_face) = end_at(
        around,
        &blended,
        definition.start(),
        reach,
        SquareEnd::Flush,
    )?;
    let (end, end_face) = end_at(around, &blended, definition.end(), reach, SquareEnd::Flush)?;

    if let Sweep::Along { length } = geometry.sweep {
        let left = length + start.extension() + end.extension();
        let between_corners = matches!((start, end), (End::Setback(_), End::Setback(_)));

        if between_corners && left.abs() <= LINEAR_RESOLUTION {
            return Ok(Span::UsedUpByCorners);
        }

        if left <= LINEAR_RESOLUTION {
            return Err(BlendError::TooLarge(geometry.edge));
        }
    }

    let [beside_start, beside_end] = beside_ends(around.solid, around.topology, &blended);
    Ok(Span::Between(Box::new(Ends {
        at: [start, end],
        faces: [start_face, end_face],
        beside: [beside_start, beside_end],
    })))
}

fn extensions(around: &Surroundings<'_>, geometry: &EdgeGeometry, reach: f64) -> [f64; 2] {
    let Some(definition) = around
        .solid
        .edge(geometry.edge)
        .filter(|edge| !edge.is_closed())
    else {
        return [0.0; 2];
    };
    let blended = geometry.blended();
    [definition.start(), definition.end()].map(|vertex| {
        end_at(around, &blended, vertex, reach, SquareEnd::Flush)
            .map_or(0.0, |(end, _)| end.uncut_extension())
    })
}

fn reached_run(
    around: &Surroundings<'_>,
    geometry: &EdgeGeometry,
    blend: &Blend,
    reach: f64,
) -> [f64; 2] {
    let extensions = extensions(around, geometry, reach);
    let [start, end] = extensions;
    match geometry.sweep {
        Sweep::Along { length } => [-start, length + end],
        Sweep::Around { angle, .. } => swept_profile(geometry, blend, reach)
            .map(|curves| innermost(&curves))
            .filter(|innermost| *innermost > SMALLEST_RADIUS)
            .map_or([0.0, angle], |innermost| {
                turned_extent(angle, innermost, extensions)
            }),
    }
}

fn faces_at(solid: &Solid, topology: &Topology, vertex: VertexId) -> BTreeSet<FaceId> {
    topology
        .edges_at(vertex)
        .iter()
        .flat_map(|edge| face_set(solid, *edge))
        .collect()
}

fn neighbours(solid: &Solid, face: FaceId) -> BTreeSet<FaceId> {
    solid
        .face(face)
        .into_iter()
        .flat_map(|face| face.loops())
        .filter_map(|id| solid.face_loop(*id))
        .flat_map(|face_loop| face_loop.coedges())
        .filter_map(|coedge| solid.coedge(*coedge).map(|coedge| coedge.edge()))
        .flat_map(|edge| face_set(solid, edge))
        .filter(|other| *other != face)
        .collect()
}

fn corner_of(
    solid: &Solid,
    topology: &Topology,
    face: FaceId,
    own: &BTreeSet<FaceId>,
    end_faces: &[FaceId],
) -> Option<Point3> {
    solid
        .face(face)?
        .loops()
        .iter()
        .filter_map(|id| solid.face_loop(*id))
        .flat_map(|face_loop| face_loop.coedges())
        .filter_map(|coedge| solid.coedge(*coedge).map(|coedge| coedge.edge()))
        .filter_map(|edge| solid.edge(edge))
        .flat_map(|edge| [edge.start(), edge.end()])
        .find(|vertex| {
            let around = faces_at(solid, topology, *vertex);
            around.iter().any(|other| own.contains(other))
                && end_faces.iter().any(|other| around.contains(other))
        })
        .and_then(|vertex| solid.vertex(vertex))
        .map(|vertex| vertex.point())
}

fn beside_vertex(
    solid: &Solid,
    topology: &Topology,
    own: &BTreeSet<FaceId>,
    vertex: VertexId,
) -> Vec<(Point3, FaceId)> {
    let Some(point) = solid.vertex(vertex).map(|vertex| vertex.point()) else {
        return Vec::new();
    };
    let at_end = faces_at(solid, topology, vertex);
    let end_faces: Vec<FaceId> = at_end.difference(own).copied().collect();

    if end_faces
        .iter()
        .any(|face| !is_planar(solid, *face) && Round::of(solid, *face).is_none())
    {
        return Vec::new();
    }

    let beside_own: BTreeSet<FaceId> = own
        .iter()
        .flat_map(|face| neighbours(solid, *face))
        .collect();
    end_faces
        .iter()
        .flat_map(|face| neighbours(solid, *face))
        .filter(|face| {
            !own.contains(face)
                && !at_end.contains(face)
                && beside_own.contains(face)
                && Round::of(solid, *face).is_some()
        })
        .collect::<BTreeSet<FaceId>>()
        .into_iter()
        .map(|face| {
            (
                corner_of(solid, topology, face, own, &end_faces).unwrap_or(point),
                face,
            )
        })
        .collect()
}

fn beside_ends(
    solid: &Solid,
    topology: &Topology,
    geometry: &Blended,
) -> [Vec<(Point3, FaceId)>; 2] {
    let Some(definition) = solid.edge(geometry.edge).filter(|edge| !edge.is_closed()) else {
        return [Vec::new(), Vec::new()];
    };
    let own: BTreeSet<FaceId> = geometry.faces.into_iter().collect();
    [
        beside_vertex(solid, topology, &own, definition.start()),
        beside_vertex(solid, topology, &own, definition.end()),
    ]
}

const FIT_FRACTIONS: [f64; 3] = [0.25, 0.5, 0.75];
const CROSSING_CLEARANCE: f64 = 10.0 * LINEAR_RESOLUTION;
const TOUCH_STEP: f64 = 1e-3;

fn foot_path(geometry: &EdgeGeometry, foot: Point2) -> Option<(Curve, Interval)> {
    let start = geometry.place(foot, 0.0)?;
    match geometry.sweep {
        Sweep::Along { length } => Some((
            Line::new(start, geometry.frame.normal()).ok()?.into(),
            Interval::new(0.0, length)?,
        )),

        Sweep::Around { angle, .. } => {
            let axis = geometry.frame.y_axis();
            let origin = geometry.frame.origin();

            let center = origin + axis * (start - origin).dot(axis);
            let radial = start - center;

            let frame = Plane::with_x_axis(center, axis, radial)?;
            Some((
                Circle::new(frame, radial.length()).ok()?.into(),
                Interval::new(0.0, angle)?,
            ))
        }
    }
}

fn crosses_boundary(
    solid: &Solid,
    face: FaceId,
    edge: EdgeId,
    foot: &(Curve, Interval),
    trimmed_by: &BTreeSet<FaceId>,
    leaves_face: &dyn Fn(Point3) -> bool,
) -> bool {
    let (path, range) = foot;
    let step = range.length() * TOUCH_STEP;

    let leaves_at = |parameter: f64| {
        [parameter - step, parameter + step]
            .into_iter()
            .filter(|beside| range.contains(*beside))
            .any(|beside| leaves_face(path.point(beside)))
    };
    let Some(definition) = solid.edge(edge) else {
        return false;
    };
    let ends = [definition.start(), definition.end()];
    let path_ends = [path.point(range.start()), path.point(range.end())];
    let inside = |point: Point3| {
        path_ends
            .iter()
            .all(|end| end.distance(point) > CROSSING_CLEARANCE)
    };
    let mut uses: BTreeMap<EdgeId, usize> = BTreeMap::new();

    for used in solid
        .face(face)
        .into_iter()
        .flat_map(|face| face.loops())
        .filter_map(|id| solid.face_loop(*id))
        .flat_map(|face_loop| face_loop.coedges())
        .filter_map(|coedge| solid.coedge(*coedge).map(|coedge| coedge.edge()))
    {
        *uses.entry(used).or_default() += 1;
    }

    let reach = path.bounding_box(*range);
    uses.iter().any(|(other, used)| {
        let Some(other_definition) = solid.edge(*other) else {
            return false;
        };
        let incident =
            ends.contains(&other_definition.start()) || ends.contains(&other_definition.end());
        let trimmed = face_set(solid, *other)
            .iter()
            .any(|across| trimmed_by.contains(across));

        if *other == edge || incident || *used > 1 || trimmed {
            return false;
        }

        let other_reach = other_definition
            .curve()
            .bounding_box(other_definition.interval());

        if !boxes_overlap(&reach, &other_reach, CROSSING_CLEARANCE) {
            return false;
        }

        let Ok(found) = intersect_curves(
            path,
            *range,
            other_definition.curve(),
            other_definition.interval(),
        ) else {
            return false;
        };
        found
            .points
            .iter()
            .any(|hit| inside(hit.point) && leaves_at(hit.first))
    })
}

struct EndPlane {
    point: Point3,
    normal: Vector3,
}

impl EndPlane {
    fn passed_by(&self, point: Point3) -> bool {
        (point - self.point).dot(self.normal) > LINEAR_RESOLUTION
    }
}

fn end_planes_at(
    solid: &Solid,
    topology: &Topology,
    geometry: &Blended,
    vertex: VertexId,
) -> Vec<EndPlane> {
    let point = solid.vertex(vertex).map(|vertex| vertex.point());
    let out = leaving(solid, geometry.edge, vertex);
    topology
        .edges_at(vertex)
        .iter()
        .flat_map(|other| face_set(solid, *other))
        .filter(|face| !geometry.faces.contains(face) && is_planar(solid, *face))
        .collect::<BTreeSet<FaceId>>()
        .into_iter()
        .filter_map(|face| {
            let point = point?;
            let normal = face_normal(solid, face, point)?;
            let cosine = normal.dot(out?);
            (cosine.abs() >= SHALLOWEST_END).then(|| EndPlane {
                point,
                normal: normal * cosine.signum(),
            })
        })
        .collect()
}

fn end_planes(solid: &Solid, topology: &Topology, geometry: &Blended) -> Vec<EndPlane> {
    let Some(definition) = solid.edge(geometry.edge).filter(|edge| !edge.is_closed()) else {
        return Vec::new();
    };
    [definition.start(), definition.end()]
        .into_iter()
        .flat_map(|vertex| end_planes_at(solid, topology, geometry, vertex))
        .collect()
}

fn fits(
    classifier: &SolidClassifier<'_>,
    solid: &Solid,
    geometry: &EdgeGeometry,
    blend: &Blend,
    past_ends: &[EndPlane],
    trimmed_by: &BTreeSet<FaceId>,
) -> bool {
    geometry.faces.iter().zip(blend.feet).all(|(face, foot)| {
        let Some(surface) = solid.face(*face).map(|face| face.surface()) else {
            return false;
        };
        let leaves_face = |point: Point3| {
            !matches!(
                classifier.point_in_face(*face, surface.project(point, None)),
                Some(FaceContainment::Inside | FaceContainment::OnBoundary)
            )
        };
        let crossed = foot_path(geometry, foot).is_some_and(|path| {
            crosses_boundary(solid, *face, geometry.edge, &path, trimmed_by, &leaves_face)
        });
        !crossed
            && FIT_FRACTIONS.iter().all(|fraction| {
                let Some(point) = geometry.place(foot, *fraction) else {
                    return false;
                };

                if past_ends.iter().any(|end| end.passed_by(point)) {
                    return true;
                }

                let uv = surface.project(point, None);
                let contained = classifier.point_in_face(*face, uv);
                let accepted = matches!(
                    contained,
                    Some(FaceContainment::Inside | FaceContainment::OnBoundary)
                );
                surface.point_at(uv).distance(point) <= LINEAR_RESOLUTION && accepted
            })
    })
}

fn named(solid: &Solid, face: Option<FaceId>, fallback: Named) -> Named {
    face.and_then(|face| solid.face(face))
        .map_or(fallback, |face| Named {
            name: face.name(),
            origin: face.origin(),
        })
}

fn half_space(plane: &Plane, reach: f64, feature: u64, name: Named) -> Result<Solid, BlendError> {
    let corners = [
        Point2::new(-reach, -reach),
        Point2::new(reach, -reach),
        Point2::new(reach, reach),
        Point2::new(-reach, reach),
    ];
    let curves: Vec<ProfileCurve> = (0..corners.len())
        .filter_map(|index| {
            let from = *corners.get(index)?;
            let to = *corners.get((index + 1) % corners.len())?;
            Some(ProfileCurve::line(index as u64, from, to))
        })
        .collect();
    let regions = Profile::new(&curves)?.select(&Selection::EvenDepth)?;
    let solid = extrude(plane, &regions, LinearExtent::one_side(reach)?, feature)?;
    Ok(solid.renamed(|_, _| (name.name, name.origin)))
}

fn innermost(curves: &[ProfileCurve]) -> f64 {
    curves
        .iter()
        .map(|curve| match &curve.shape {
            ProfileShape::Line { start, end } => start.x.min(end.x),

            ProfileShape::Arc { center, start, end } => {
                let (from, to) = (*start - *center, *end - *center);

                let sweep = from.angle_to(to).rem_euclid(TAU);
                let to_axis = from.angle_to(Vector2::NEG_X).rem_euclid(TAU);
                let ends = start.x.min(end.x);
                if to_axis <= sweep {
                    ends.min(center.x - from.length())
                } else {
                    ends
                }
            }

            ProfileShape::Circle { center, radius } => center.x - radius,
            ProfileShape::Spline { control_points, .. } => control_points
                .iter()
                .map(|point| point.x)
                .fold(f64::INFINITY, f64::min),

            ProfileShape::Ellipse { .. } | ProfileShape::EllipticalArc { .. } => {
                curve.curve().map_or(f64::INFINITY, |(shape, range)| {
                    shape.bounding_box(range).min().x
                })
            }
        })
        .fold(f64::INFINITY, f64::min)
}

struct Tool {
    solid: Solid,
    convex: bool,
    edge: Option<EdgeId>,
}

fn tool(
    solid: &Solid,
    geometry: &EdgeGeometry,
    blend: &Blend,
    ends: &Ends,
    shape: BlendShape,
    feature: u64,
) -> Result<Tool, BlendError> {
    let edge_name = solid
        .edge(geometry.edge)
        .ok_or(BlendError::MissingEdge(geometry.edge))?
        .name();
    let own = Named {
        name: FaceName::blend(feature, edge_name),
        origin: Some(shape.origin(feature)),
    };
    let sides = [
        named(solid, Some(geometry.faces[0]), own),
        named(solid, Some(geometry.faces[1]), own),
    ];
    let caps = [
        named(solid, ends.faces[0], own),
        named(solid, ends.faces[1], own),
    ];
    let reach = geometry.section.reach(blend);
    let [start, end] = ends.at;
    let curves = if !geometry.section.convex && onto_seam(&ends.at) {
        sunk_profile(solid, geometry, blend, &ends.at, reach)?
    } else {
        swept_profile(geometry, blend, reach).ok_or(BlendError::TooLarge(geometry.edge))?
    };
    let regions = Profile::new(&curves)?.select(&Selection::EvenDepth)?;

    let swept = match geometry.sweep {
        Sweep::Along { length } => extrude(
            &geometry.frame,
            &regions,
            LinearExtent::new(-start.extension(), length + end.extension())?,
            feature,
        )?,

        Sweep::Around { angle, closed } => {
            let axis = Axis2::new(Point2::ZERO, Vector2::Y)?;
            let extent = if closed {
                AngularExtent::full()
            } else {
                let innermost = innermost(&curves);
                let unextended = start.extension() == 0.0 && end.extension() == 0.0;

                if innermost < -SMALLEST_RADIUS || (innermost <= SMALLEST_RADIUS && !unextended) {
                    return Err(BlendError::TooLarge(geometry.edge));
                }

                let [from, to] =
                    turned_extent(angle, innermost, [start.extension(), end.extension()]);

                if to - from >= TAU {
                    return Err(BlendError::WrapsAround(geometry.edge));
                }
                AngularExtent::new(from, to)?
            };
            revolve(&geometry.frame, &regions, axis, extent, feature)?
        }
    };
    let shaped = swept.renamed(|name, origin| {
        let chosen = match origin {
            Some(FaceOrigin::Side { entity, .. }) if entity == FIRST_SIDE => sides[0],
            Some(FaceOrigin::Side { entity, .. }) if entity == SECOND_SIDE => sides[1],
            Some(FaceOrigin::Side { entity, .. }) if entity == BLEND_CURVE => own,
            Some(FaceOrigin::Side { .. }) => own,
            Some(FaceOrigin::StartCap { .. }) => caps[0],
            Some(FaceOrigin::EndCap { .. }) => caps[1],
            _ => Named { name, origin },
        };
        (chosen.name, chosen.origin)
    });
    let shaped = cut_ends(
        shaped,
        solid,
        &geometry.blended(),
        ends,
        caps,
        reach,
        feature,
    )?;
    Ok(Tool {
        solid: shaped,
        convex: geometry.section.convex,
        edge: Some(geometry.edge),
    })
}

fn swept_profile(geometry: &EdgeGeometry, blend: &Blend, reach: f64) -> Option<Vec<ProfileCurve>> {
    if geometry.section.convex {
        geometry.section.cleared_profile(blend, CLEARANCE * reach)
    } else {
        Some(geometry.section.profile(blend))
    }
}

fn turned_extent(angle: f64, innermost: f64, [start, end]: [f64; 2]) -> [f64; 2] {
    if start == 0.0 && end == 0.0 {
        [0.0, angle]
    } else {
        [-start / innermost, angle + end / innermost]
    }
}

fn onto_seam(ends: &[End; 2]) -> bool {
    ends.iter().any(|end| matches!(end, End::OntoSeam(_)))
}

fn sunk_profile(
    solid: &Solid,
    geometry: &EdgeGeometry,
    blend: &Blend,
    ends: &[End; 2],
    reach: f64,
) -> Result<Vec<ProfileCurve>, BlendError> {
    let unsunk = BlendError::UnsupportedEnd {
        edge: geometry.edge,
        vertex: None,
    };
    let Sweep::Along { length } = geometry.sweep else {
        return Err(unsunk);
    };
    let depth = -CLEARANCE * reach;

    let curves = geometry
        .section
        .cleared_profile(blend, depth)
        .ok_or(unsunk.clone())?;
    let sunk = geometry
        .section
        .sunk_corners(blend, depth)
        .ok_or(unsunk.clone())?;

    let lines = sunk.map(|corner| SunkLine {
        from: geometry.frame.to_world(corner),
        along: geometry.frame.normal(),
    });
    let [start, end] = ends;

    let span = (-start.extension(), length + end.extension());
    let clips: Vec<Plane> = ends
        .iter()
        .filter_map(|end| match end {
            End::Clipped { plane, .. } => Some(*plane),
            _ => None,
        })
        .collect();
    let classifier = solid.classifier();

    let in_material = lines.iter().all(|line| {
        line.stations(span, &clips).all(|point| {
            clips
                .iter()
                .any(|plane| plane.signed_distance(point) > LINEAR_RESOLUTION)
                || matches!(
                    classifier.classify(point),
                    PointClass::Inside | PointClass::OnBoundary(_)
                )
        })
    });

    if !in_material {
        return Err(unsunk);
    }
    Ok(curves)
}

struct SunkLine {
    from: Point3,
    along: Vector3,
}

impl SunkLine {
    fn stations(&self, (low, high): (f64, f64), clips: &[Plane]) -> impl Iterator<Item = Point3> {
        let even = (0..=SUNK_STATIONS)
            .map(move |index| low + (high - low) * index as f64 / SUNK_STATIONS as f64);
        let crossings: Vec<f64> = clips
            .iter()
            .filter_map(|plane| {
                let rate = plane.normal().dot(self.along);
                (rate.abs() > SMALLEST_ANGLE)
                    .then(|| -plane.signed_distance(self.from) / rate)
                    .filter(|offset| *offset > low && *offset < high)
            })
            .collect();
        let (from, along) = (self.from, self.along);
        even.chain(crossings)
            .map(move |offset| from + along * offset)
    }
}

fn cut_ends(
    mut shaped: Solid,
    solid: &Solid,
    geometry: &Blended,
    ends: &Ends,
    caps: [Named; 2],
    reach: f64,
    feature: u64,
) -> Result<Solid, BlendError> {
    let refused = BlendError::UnsupportedEnd {
        edge: geometry.edge,
        vertex: None,
    };
    let mut beyond_rounds = [Vec::new(), Vec::new()];

    for ((end, cap), cutters) in ends.at.iter().zip(caps).zip(&mut beyond_rounds) {
        match end {
            End::Clipped { extension, plane } => {
                let cutter = half_space(plane, CUTTER_SCALE * (reach + extension), feature, cap)?;

                shaped = boolean(&shaped, &cutter, BooleanOperation::Difference)?;
            }

            End::Trimmed {
                extension,
                round,
                at,
                out,
            } => {
                let cut = Cut {
                    at: *at,
                    toward: *out,
                    span: CUTTER_SCALE * (reach + extension),
                    behind: reach,
                };

                cutters.push(round.region_beyond(cut, feature, cap, &refused)?);
            }

            End::Flush | End::Extended(_) | End::Setback(_) | End::OntoSeam(_) => {}
        }
    }

    if !geometry.convex {
        for ((beside, cap), cutters) in ends.beside.iter().zip(caps).zip(&mut beyond_rounds) {
            for (at, face) in beside {
                let (Some(round), Some(toward)) =
                    (Round::of(solid, *face), face_normal(solid, *face, *at))
                else {
                    return Err(refused);
                };
                let cut = Cut {
                    at: *at,
                    toward,
                    span: CUTTER_SCALE * reach,
                    behind: reach,
                };

                cutters.push(round.region_beyond(cut, feature, cap, &refused)?);
            }
        }
    }

    for cutters in beyond_rounds {
        for cutter in united_cutters(cutters)? {
            shaped = boolean(&shaped, &cutter, BooleanOperation::Difference)?;
        }
    }
    Ok(shaped)
}

fn united_cutters(cutters: Vec<Solid>) -> Result<Vec<Solid>, BlendError> {
    let mut united: Vec<Solid> = Vec::with_capacity(cutters.len());

    for cutter in cutters {
        let joined = match united.last() {
            Some(last) => match boolean(last, &cutter, BooleanOperation::Union) {
                Ok(joined) => Some(joined),

                Err(error) => {
                    cancelled(error)?;
                    None
                }
            },
            None => None,
        };
        match joined {
            Some(joined) => {
                united.pop();
                united.push(joined);
            }

            None => united.push(cutter),
        }
    }
    Ok(united)
}

pub fn blend_chain(solid: &Solid, edges: &[EdgeId]) -> Vec<EdgeId> {
    propagate(solid, &Topology::new(solid), edges).unwrap_or_default()
}

pub fn tangent_chain(solid: &Solid, edges: &[EdgeId]) -> Vec<EdgeId> {
    let mut chosen: BTreeSet<EdgeId> = edges
        .iter()
        .copied()
        .filter(|edge| solid.edge(*edge).is_some())
        .collect();

    let queue = chosen.iter().copied().collect();

    follow(
        solid,
        &Topology::new(solid),
        &mut chosen,
        queue,
        |_, _, _| true,
    );
    chosen.into_iter().collect()
}

pub fn tangent_faces(solid: &Solid, faces: &[FaceId]) -> Vec<FaceId> {
    let mut chosen: BTreeSet<FaceId> = faces
        .iter()
        .copied()
        .filter(|face| solid.face(*face).is_some())
        .collect();

    let mut queue: Vec<FaceId> = chosen.iter().copied().collect();

    while let Some(face) = queue.pop() {
        for edge in bounding_edges(solid, face) {
            if !meets_smoothly(solid, edge) {
                continue;
            }

            for (other, _) in edge_faces(solid, edge) {
                if chosen.insert(other) {
                    queue.push(other);
                }
            }
        }
    }
    chosen.into_iter().collect()
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum EdgeConvexity {
    Convex,
    Concave,
    Smooth,
}

struct MiddleNormals {
    first: Vector3,
    second: Vector3,
    along: Vector3,
}

fn middle_normals(solid: &Solid, edge: EdgeId) -> Option<MiddleNormals> {
    let faces = edge_faces(solid, edge);
    let [(first, forward), (second, _)] = faces.as_slice() else {
        return None;
    };

    if first == second {
        return None;
    }

    let definition = solid.edge(edge)?;
    let middle = definition.interval().at(0.5);

    let at = definition.curve().point(middle);
    let along = definition.curve().evaluate(middle).first;
    Some(MiddleNormals {
        first: face_normal(solid, *first, at)?,
        second: face_normal(solid, *second, at)?,
        along: if *forward { along } else { -along },
    })
}

fn back_to_back(normals: &MiddleNormals) -> bool {
    normals.first.dot(normals.second) < 0.0
        && normals.first.angle_between(-normals.second) <= TANGENT_FACE_ANGLE
}

pub fn meets_back_to_back(solid: &Solid, edge: EdgeId) -> bool {
    middle_normals(solid, edge).is_some_and(|normals| back_to_back(&normals))
}

pub fn edge_convexity(solid: &Solid, edge: EdgeId) -> Option<EdgeConvexity> {
    let normals = middle_normals(solid, edge)?;
    let (a, b) = (normals.first, normals.second);

    if a.dot(b) > 0.0 && a.angle_between(b) <= TANGENT_FACE_ANGLE {
        return Some(EdgeConvexity::Smooth);
    }

    if back_to_back(&normals) {
        return None;
    }

    let turn = a.cross(b).dot(normals.along);
    if turn > 0.0 {
        Some(EdgeConvexity::Convex)
    } else if turn < 0.0 {
        Some(EdgeConvexity::Concave)
    } else {
        None
    }
}

fn bounding_edges(solid: &Solid, face: FaceId) -> BTreeSet<EdgeId> {
    solid
        .face(face)
        .into_iter()
        .flat_map(|definition| definition.loops())
        .filter_map(|id| solid.face_loop(*id))
        .flat_map(|face_loop| face_loop.coedges())
        .filter_map(|id| solid.coedge(*id))
        .map(|coedge| coedge.edge())
        .collect()
}

pub(crate) fn meets_smoothly(solid: &Solid, edge: EdgeId) -> bool {
    let faces = edge_faces(solid, edge);
    let ([(first, _), (second, _)], Some(definition)) = (faces.as_slice(), solid.edge(edge)) else {
        return false;
    };

    if first == second {
        return false;
    }

    let interval = definition.interval();
    TANGENT_FACE_SAMPLES.iter().all(|fraction| {
        let at = definition.curve().point(interval.at(*fraction));
        match (
            face_normal(solid, *first, at),
            face_normal(solid, *second, at),
        ) {
            (Some(a), Some(b)) => a.dot(b) > 0.0 && a.angle_between(b) <= TANGENT_FACE_ANGLE,
            _ => false,
        }
    })
}

pub fn blend(
    solid: &Solid,
    edges: &[EdgeId],
    shape: BlendShape,
    feature: u64,
) -> Result<Solid, BlendError> {
    blend_edges(solid, edges, shape, feature).or_else(|error| {
        interrupt::check()?;
        Err(error)
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Swept {
    Exactly,
    Lofted,
}

impl BlendError {
    fn retried_lofted(&self) -> bool {
        matches!(
            self,
            Self::Profile { .. } | Self::Sweep { .. } | Self::Boolean { .. }
        )
    }
}

fn planned_and_applied(
    solid: &Solid,
    topology: &Topology,
    (chosen, walls): (&[EdgeId], &WallEnds),
    shape: BlendShape,
    feature: u64,
) -> Result<Solid, BlendError> {
    let plan = Plan::of(solid, topology, chosen, Swept::Exactly)?.ending_at(walls);
    match apply_plan(solid, topology, &plan, shape, feature) {
        Err(error) if error.retried_lofted() && !plan.exact.is_empty() => {
            interrupt::check()?;

            let lofted = Plan::of(solid, topology, chosen, Swept::Lofted)?.ending_at(walls);
            apply_plan(solid, topology, &lofted, shape, feature).map_err(|_| error)
        }

        outcome => outcome,
    }
}

struct Plan {
    exact: Vec<EdgeGeometry>,
    general: Vec<Chain>,
    convex: BTreeMap<EdgeId, bool>,
    walls: WallEnds,
}

impl Plan {
    fn of(
        solid: &Solid,
        topology: &Topology,
        chosen: &[EdgeId],
        swept: Swept,
    ) -> Result<Self, BlendError> {
        let mut exact = BTreeMap::new();
        let mut unsupported = BTreeSet::new();

        for edge in chosen {
            match analyze(solid, *edge) {
                Ok(_) if swept == Swept::Lofted => {
                    unsupported.insert(*edge);
                }

                Ok(geometry) => {
                    exact.insert(*edge, geometry);
                }

                Err(BlendError::Unsupported(edge)) => {
                    unsupported.insert(edge);
                }

                Err(error) => return Err(error),
            }
        }

        let chosen_set: BTreeSet<EdgeId> = chosen.iter().copied().collect();
        let mut general = Vec::new();
        let mut convex: BTreeMap<EdgeId, bool> = exact
            .iter()
            .map(|(edge, geometry)| (*edge, geometry.section.convex))
            .collect();

        if !unsupported.is_empty() {
            for chain in chain::chains(solid, topology, &chosen_set) {
                let edges = chain.edges();

                if edges.is_disjoint(&unsupported) {
                    continue;
                }

                let first = edges.iter().next().copied().ok_or(BlendError::NoEdges)?;
                let is_convex = general::chain_convexity(solid, &chain)
                    .ok_or(BlendError::Unsupported(first))?;

                for edge in &edges {
                    exact.remove(edge);
                    convex.insert(*edge, is_convex);
                }

                general.push(chain);
            }
        }
        Ok(Self {
            exact: exact.into_values().collect(),
            general,
            convex,
            walls: WallEnds::default(),
        })
    }

    fn ending_at(self, walls: &WallEnds) -> Self {
        Self {
            walls: walls.clone(),
            ..self
        }
    }

    fn sided(&self) -> (Vec<EdgeId>, Vec<EdgeId>) {
        let of = |wanted: bool| -> Vec<EdgeId> {
            self.convex
                .iter()
                .filter(|(_, convex)| **convex == wanted)
                .map(|(edge, _)| *edge)
                .collect()
        };
        (of(true), of(false))
    }
}

fn blend_edges(
    solid: &Solid,
    edges: &[EdgeId],
    shape: BlendShape,
    feature: u64,
) -> Result<Solid, BlendError> {
    shape.check()?;

    if edges.is_empty() {
        return Err(BlendError::NoEdges);
    }

    let topology = Topology::new(solid);
    let chosen = propagate(solid, &topology, edges)?;

    let plan = Plan::of(solid, &topology, &chosen, Swept::Exactly)?;
    let (convex, concave) = plan.sided();

    if concave.is_empty() || convex.is_empty() {
        return planned_and_applied(
            solid,
            &topology,
            (&chosen, &WallEnds::default()),
            shape,
            feature,
        );
    }

    let naming = EdgeNaming::new(solid);
    let sides = Sides {
        convex: &convex,
        concave: &concave,
    };
    match concave_first(solid, &topology, &naming, sides, shape, feature) {
        Err(error) if error.fails_after_the_fill(&convex) => {
            interrupt::check()?;
            convex_first(solid, &topology, &naming, sides, shape, feature).map_err(|_| error)
        }

        outcome => outcome,
    }
}

impl BlendError {
    fn fails_after_the_fill(&self, convex: &[EdgeId]) -> bool {
        match self {
            Self::UnsupportedEnd { edge, .. } | Self::Lost(edge) => convex.contains(edge),
            Self::AfterFill(_) => true,
            _ => false,
        }
    }
}

#[derive(Clone, Copy)]
struct Sides<'a> {
    convex: &'a [EdgeId],
    concave: &'a [EdgeId],
}

fn references_in(
    naming: &EdgeNaming,
    edges: &[EdgeId],
) -> Result<Vec<(EdgeId, EdgeReference)>, BlendError> {
    edges
        .iter()
        .map(|edge| {
            EdgeReference::capture_in(naming, *edge)
                .map(|reference| (*edge, reference))
                .ok_or(BlendError::MissingEdge(*edge))
        })
        .collect()
}

fn concave_first(
    solid: &Solid,
    topology: &Topology,
    naming: &EdgeNaming,
    sides: Sides,
    shape: BlendShape,
    feature: u64,
) -> Result<Solid, BlendError> {
    let references = references_in(naming, sides.convex)?;
    let filling = propagate(solid, topology, sides.concave)?;
    let filled = planned_and_applied(
        solid,
        topology,
        (&filling, &WallEnds::default()),
        shape,
        feature,
    )?;
    let bevels = bevels_of(solid, &filling, shape, feature);

    let mut original = find_again(&filled, &references, |reference| {
        carried_onto_bevels(&filled, reference, &bevels, shape.origin(feature))
    })?;

    let continuing = continued_onto_bevels(
        &filled,
        &references,
        &original,
        &bevels,
        shape.origin(feature),
    );

    for (piece, edge) in continuing {
        original.entry(piece).or_insert(edge);
    }

    let pieces: BTreeSet<EdgeId> = original.keys().copied().collect();
    let walls = WallEnds::found(
        solid,
        &Filled {
            solid: &filled,
            bevels: &bevels,
            made: shape.origin(feature),
        },
        &pieces,
    );
    let remaining: Vec<EdgeId> = pieces.into_iter().collect();
    apply(&filled, (&remaining, &walls), shape, feature)
        .map_err(|error| error.remapped(|edge| original.get(&edge).copied()))
}

fn convex_first(
    solid: &Solid,
    topology: &Topology,
    naming: &EdgeNaming,
    sides: Sides,
    shape: BlendShape,
    feature: u64,
) -> Result<Solid, BlendError> {
    let references = references_in(naming, sides.concave)?;
    let cutting = propagate(solid, topology, sides.convex)?;
    let cut = planned_and_applied(
        solid,
        topology,
        (&cutting, &WallEnds::default()),
        shape,
        feature,
    )?;

    let original = find_again(&cut, &references, |_| Vec::new())?;
    let mut remaining: BTreeSet<EdgeId> = original.keys().copied().collect();

    remaining.extend(carried_round(&cut, &remaining, shape.origin(feature)));

    let remaining: Vec<EdgeId> = remaining.into_iter().collect();
    apply(&cut, (&remaining, &WallEnds::default()), shape, feature)
        .map_err(|error| error.remapped(|edge| original.get(&edge).copied()))
}

fn carried_round(solid: &Solid, found: &BTreeSet<EdgeId>, made: FaceOrigin) -> Vec<EdgeId> {
    let ends_of = |edge: EdgeId| {
        solid
            .edge(edge)
            .map(|definition| [definition.start(), definition.end()])
    };
    let found_ends: BTreeSet<VertexId> = found
        .iter()
        .filter_map(|edge| ends_of(*edge))
        .flatten()
        .collect();
    solid
        .edges()
        .map(|(id, _)| id)
        .filter(|edge| !found.contains(edge))
        .filter(|edge| {
            edge_faces(solid, *edge).iter().any(|(face, _)| {
                solid.face(*face).and_then(|definition| definition.origin()) == Some(made)
            })
        })
        .filter(|edge| edge_convexity(solid, *edge) == Some(EdgeConvexity::Concave))
        .filter(|edge| {
            ends_of(*edge).is_some_and(|ends| ends.iter().all(|end| found_ends.contains(end)))
        })
        .collect()
}

struct Bevel {
    name: FaceName,
    between: BTreeSet<FaceName>,
    feet: Vec<Point3>,
}

fn face_names(solid: &Solid, edge: EdgeId) -> BTreeSet<FaceName> {
    face_set(solid, edge)
        .into_iter()
        .filter_map(|face| solid.face(face).map(|face| face.name()))
        .collect()
}

fn bevels_of(solid: &Solid, filled: &[EdgeId], shape: BlendShape, feature: u64) -> Vec<Bevel> {
    let geometries: Vec<EdgeGeometry> = filled
        .iter()
        .filter_map(|edge| analyze(solid, *edge).ok())
        .collect();
    let shared = shared_faces(&geometries);
    filled
        .iter()
        .filter_map(|edge| {
            let feet = geometries
                .iter()
                .find(|geometry| geometry.edge == *edge)
                .map(|geometry| feet_along(solid, geometry, &shared, shape))
                .unwrap_or_default();
            Some(Bevel {
                name: FaceName::blend(feature, solid.edge(*edge)?.name()),
                between: face_names(solid, *edge),
                feet,
            })
        })
        .collect()
}

fn feet_along(
    solid: &Solid,
    geometry: &EdgeGeometry,
    shared: &BTreeMap<FaceId, usize>,
    shape: BlendShape,
) -> Vec<Point3> {
    let measured_on = measured_side(solid, geometry.faces, shared, shape.flipped());
    let Ok(blend) = shape.cut(geometry, measured_on) else {
        return Vec::new();
    };
    blend
        .feet
        .iter()
        .flat_map(|foot| {
            FIT_FRACTIONS
                .iter()
                .filter_map(|fraction| geometry.place(*foot, *fraction))
        })
        .collect()
}

fn holds_all(surface: &Surface, points: &[Point3]) -> bool {
    !points.is_empty()
        && points.iter().all(|point| {
            surface
                .point_at(surface.project(*point, None))
                .distance(*point)
                <= LINEAR_RESOLUTION
        })
}

fn carried_onto_bevels(
    filled: &Solid,
    reference: &EdgeReference,
    bevels: &[Bevel],
    made: FaceOrigin,
) -> Vec<EdgeId> {
    let present: BTreeSet<FaceName> = filled.faces().map(|(_, face)| face.name()).collect();
    let [first, second] = reference.faces();

    let (kept, used_up) = match (present.contains(&first), present.contains(&second)) {
        (true, false) => (first, second),
        (false, true) => (second, first),
        _ => return Vec::new(),
    };
    let across_used_up = fills_across(filled, bevels, made, used_up);
    filled
        .edges()
        .map(|(id, _)| id)
        .filter(|edge| {
            let names = face_names(filled, *edge);
            names.contains(&kept) && !names.is_disjoint(&across_used_up)
        })
        .filter(|edge| edge_convexity(filled, *edge) == Some(EdgeConvexity::Convex))
        .collect()
}

fn fills_across(
    filled: &Solid,
    bevels: &[Bevel],
    made: FaceOrigin,
    face: FaceName,
) -> BTreeSet<FaceName> {
    let present: BTreeSet<FaceName> = filled.faces().map(|(_, face)| face.name()).collect();
    let made_faces: Vec<(FaceName, &Surface)> = filled
        .faces()
        .filter(|(_, face)| face.origin() == Some(made))
        .map(|(_, face)| (face.name(), face.surface()))
        .collect();

    let healed_into = |bevel: &Bevel| -> Vec<FaceName> {
        if present.contains(&bevel.name) {
            return vec![bevel.name];
        }
        made_faces
            .iter()
            .filter(|(_, surface)| holds_all(surface, &bevel.feet))
            .map(|(name, _)| *name)
            .collect()
    };
    bevels
        .iter()
        .filter(|bevel| bevel.between.contains(&face))
        .flat_map(healed_into)
        .collect()
}

fn continued_onto_bevels(
    filled: &Solid,
    references: &[(EdgeId, EdgeReference)],
    found: &BTreeMap<EdgeId, EdgeId>,
    bevels: &[Bevel],
    made: FaceOrigin,
) -> Vec<(EdgeId, EdgeId)> {
    let ends: BTreeMap<EdgeId, BTreeSet<VertexId>> = filled
        .edges()
        .map(|(id, edge)| (id, BTreeSet::from([edge.start(), edge.end()])))
        .collect();
    let ends_of = |edge: &EdgeId| ends.get(edge).cloned().unwrap_or_default();
    let found_ends: BTreeSet<VertexId> = found.keys().flat_map(ends_of).collect();
    let convex_at = |vertices: &BTreeSet<VertexId>| -> Vec<(EdgeId, BTreeSet<FaceName>)> {
        ends.iter()
            .filter(|(_, at)| !at.is_disjoint(vertices))
            .filter(|(edge, _)| edge_convexity(filled, **edge) == Some(EdgeConvexity::Convex))
            .map(|(edge, _)| (*edge, face_names(filled, *edge)))
            .collect()
    };

    let beside: Vec<(EdgeId, BTreeSet<FaceName>)> = convex_at(&found_ends)
        .into_iter()
        .filter(|(edge, _)| !found.contains_key(edge))
        .collect();

    if beside.is_empty() {
        return Vec::new();
    }

    let mut continuing = Vec::new();

    for (piece, chosen) in found {
        let Some((_, reference)) = references.iter().find(|(edge, _)| edge == chosen) else {
            continue;
        };
        let names = face_names(filled, *piece);
        let [first, second] = reference.faces();

        if !names.contains(&first) || !names.contains(&second) {
            continue;
        }

        let piece_ends = ends_of(piece);

        for (side, other) in [(first, second), (second, first)] {
            let across_other = fills_across(filled, bevels, made, other);

            if across_other.is_empty() {
                continue;
            }

            let runs_on_along = |edge: &EdgeId| {
                let far: BTreeSet<VertexId> =
                    ends_of(edge).difference(&piece_ends).copied().collect();
                convex_at(&far)
                    .iter()
                    .any(|(next, names)| next != edge && names.contains(&side))
            };

            continuing.extend(
                beside
                    .iter()
                    .filter(|(edge, names)| {
                        !ends_of(edge).is_disjoint(&piece_ends)
                            && names.contains(&side)
                            && !names.is_disjoint(&across_other)
                            && runs_on_along(edge)
                    })
                    .map(|(edge, _)| (*edge, *chosen)),
            );
        }
    }
    continuing
}

fn find_again(
    filled: &Solid,
    references: &[(EdgeId, EdgeReference)],
    carried: impl Fn(&EdgeReference) -> Vec<EdgeId>,
) -> Result<BTreeMap<EdgeId, EdgeId>, BlendError> {
    let naming = EdgeNaming::new(filled);
    let mut original = BTreeMap::new();

    for (edge, reference) in references {
        let found = match reference.resolve_by_names_in(&naming) {
            Ok(found) => vec![found],
            Err(ReferenceError::Ambiguous(candidates)) => candidates,
            Err(ReferenceError::Missing) => match carried(reference).as_slice() {
                [] => return Err(BlendError::Lost(*edge)),
                successors => successors.to_vec(),
            },
        };

        for piece in found {
            original.insert(piece, *edge);
        }
    }
    Ok(original)
}

fn apply(
    solid: &Solid,
    (edges, walls): (&[EdgeId], &WallEnds),
    shape: BlendShape,
    feature: u64,
) -> Result<Solid, BlendError> {
    let topology = Topology::new(solid);
    let chosen = propagate(solid, &topology, edges)?;
    planned_and_applied(solid, &topology, (&chosen, walls), shape, feature)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Seams {
    Rolled,
    Creased,
}

fn apply_plan(
    solid: &Solid,
    topology: &Topology,
    plan: &Plan,
    shape: BlendShape,
    feature: u64,
) -> Result<Solid, BlendError> {
    let mut rolled = false;
    match applied_plan(
        solid,
        topology,
        plan,
        (shape, feature),
        Seams::Rolled,
        &mut rolled,
    ) {
        Err(error) if rolled && !matches!(error, BlendError::Cancelled(_)) => {
            interrupt::check()?;
            applied_plan(
                solid,
                topology,
                plan,
                (shape, feature),
                Seams::Creased,
                &mut rolled,
            )
        }

        outcome => outcome,
    }
}

struct SeamSearch<'a> {
    search: seam::Search<'a>,
    corners: &'a BTreeMap<VertexId, Corner>,
    walls: &'a WallEnds,
    shape: BlendShape,
}

fn seam_corners(
    seams: &SeamSearch<'_>,
    planned: &[(EdgeGeometry, Blend, f64)],
) -> Result<BTreeMap<VertexId, Seam>, BlendError> {
    let solid = seams.search.solid;
    let unrolled = BTreeMap::new();

    let creased = Surroundings {
        solid,
        topology: seams.search.topology,
        chosen: seams.search.chosen,
        corners: seams.corners,
        seams: &unrolled,
        walls: seams.walls,
    };
    let mut found = BTreeMap::new();

    for (geometry, blend, reach) in planned {
        let Some(definition) = solid.edge(geometry.edge).filter(|edge| !edge.is_closed()) else {
            continue;
        };
        let Some(ball) = seam::Ball::of(seams.shape, &geometry.section, blend) else {
            continue;
        };

        if !matches!(geometry.sweep, Sweep::Along { .. }) {
            continue;
        }

        let feet = blend.feet.map(|foot| geometry.frame.to_world(foot));

        for vertex in [definition.start(), definition.end()] {
            let alone = seams
                .search
                .topology
                .edges_at(vertex)
                .iter()
                .filter(|edge| seams.search.chosen.contains(edge))
                .count()
                == 1;

            if !alone || seams.corners.contains_key(&vertex) {
                continue;
            }

            let ends_otherwise = ball.across == seam::Across::Chord
                && end_at(
                    &creased,
                    &geometry.blended(),
                    vertex,
                    *reach,
                    SquareEnd::Flush,
                )
                .is_ok();

            if ends_otherwise {
                continue;
            }

            let Some(shift) = solid
                .vertex(vertex)
                .map(|vertex| vertex.point() - geometry.frame.origin())
            else {
                continue;
            };
            let feet_there = feet.map(|foot| foot + shift);

            if let Some(seam) = seam::find(
                &seams.search,
                &geometry.blended(),
                (ball, feet_there),
                vertex,
            )? {
                found.insert(vertex, seam);
            }
        }
    }
    Ok(found)
}

fn applied_plan(
    solid: &Solid,
    topology: &Topology,
    plan: &Plan,
    (shape, feature): (BlendShape, u64),
    rolling: Seams,
    rolled: &mut bool,
) -> Result<Solid, BlendError> {
    let geometries = plan.exact.as_slice();
    let chosen: Vec<EdgeId> = geometries.iter().map(|geometry| geometry.edge).collect();
    let chosen_set: BTreeSet<EdgeId> = plan.convex.keys().copied().collect();
    let classifier = solid.classifier();
    let mut shared = shared_faces(geometries);

    for chain in &plan.general {
        for run in &chain.runs {
            for (face, _) in edge_faces(solid, run.edge) {
                *shared.entry(face).or_insert(0) += 1;
            }
        }
    }

    let mut planned = Vec::with_capacity(chosen.len());

    for geometry in geometries {
        interrupt::check()?;

        let geometry = *geometry;
        let edge = geometry.edge;
        let measured_on = measured_side(solid, geometry.faces, &shared, shape.flipped());

        let blend = shape.cut(&geometry, measured_on)?;
        let past_ends = end_planes(solid, topology, &geometry.blended());
        let trimmed_by: BTreeSet<FaceId> = if geometry.section.convex {
            BTreeSet::new()
        } else {
            beside_ends(solid, topology, &geometry.blended())
                .into_iter()
                .flatten()
                .map(|(_, face)| face)
                .collect()
        };

        if !fits(
            &classifier,
            solid,
            &geometry,
            &blend,
            &past_ends,
            &trimmed_by,
        ) {
            return Err(BlendError::TooLarge(edge));
        }

        let reach = geometry.section.reach(&blend);

        planned.push((geometry, blend, reach));
    }

    let chains: BTreeMap<EdgeId, usize> = chain::chains(solid, topology, &chosen_set)
        .iter()
        .enumerate()
        .flat_map(|(index, chain)| chain.edges().into_iter().map(move |edge| (edge, index)))
        .collect();
    let feet: Vec<feet::Placed<'_>> = planned
        .iter()
        .map(|(geometry, blend, _)| feet::Placed {
            geometry,
            blend,
            run: geometry.own_run(),
        })
        .collect();

    if let Some(edge) = feet::crossing(solid, &classifier, &chains, &feet) {
        return Err(BlendError::TooLarge(edge));
    }

    let vertices: BTreeSet<VertexId> = chosen
        .iter()
        .filter_map(|edge| solid.edge(*edge))
        .flat_map(|edge| [edge.start(), edge.end()])
        .collect();
    let (corners, chamfer_corners): (BTreeMap<VertexId, Corner>, Vec<ChamferCorner>) = match shape {
        BlendShape::Fillet { radius } => {
            let convex: BTreeMap<EdgeId, bool> = planned
                .iter()
                .map(|(geometry, _, _)| (geometry.edge, geometry.section.convex))
                .collect();
            let corners = vertices
                .into_iter()
                .filter_map(|vertex| {
                    corner::find(solid, topology, &convex, radius, vertex)
                        .or_else(|| corner::after_blends(solid, topology, &convex, radius, vertex))
                        .map(|corner| (vertex, corner))
                })
                .collect();
            (corners, Vec::new())
        }

        BlendShape::Chamfer { .. }
        | BlendShape::TwoDistanceChamfer { .. }
        | BlendShape::AngledChamfer { .. } => {
            let bevelled: chamfer_corner::Bevelled = planned
                .iter()
                .map(|(geometry, blend, reach)| (geometry.edge, (*geometry, *blend, *reach)))
                .collect();
            let corners = vertices
                .into_iter()
                .filter_map(|vertex| chamfer_corner::find(solid, topology, &bevelled, vertex))
                .collect();
            (BTreeMap::new(), corners)
        }
    };
    let seams = match rolling {
        Seams::Rolled => seam_corners(
            &SeamSearch {
                search: seam::Search {
                    solid,
                    topology,
                    classifier: &classifier,
                    chosen: &chosen_set,
                    feature,
                },
                corners: &corners,
                walls: &plan.walls,
                shape,
            },
            &planned,
        )?,
        Seams::Creased => BTreeMap::new(),
    };

    *rolled = !seams.is_empty();

    let around = Surroundings {
        solid,
        topology,
        chosen: &chosen_set,
        corners: &corners,
        seams: &seams,
        walls: &plan.walls,
    };

    let mut reached = Vec::with_capacity(planned.len());

    for (geometry, blend, reach) in &planned {
        interrupt::check()?;

        reached.push(feet::Placed {
            geometry,
            blend,
            run: reached_run(&around, geometry, blend, *reach),
        });
    }

    if let Some(edge) = feet::crossing(solid, &classifier, &chains, &reached) {
        return Err(BlendError::TooLarge(edge));
    }

    let mut tools = Vec::with_capacity(planned.len() + corners.len() + chamfer_corners.len());
    let mut blend_names = BTreeMap::new();

    for (geometry, blend, reach) in &planned {
        interrupt::check()?;

        let edge_name = solid
            .edge(geometry.edge)
            .ok_or(BlendError::MissingEdge(geometry.edge))?
            .name();

        blend_names.insert(geometry.edge, FaceName::blend(feature, edge_name));

        let Span::Between(ends) = ends(&around, geometry, *reach)? else {
            continue;
        };

        tools.push(
            tool(solid, geometry, blend, &ends, shape, feature)
                .map_err(|error| error.at(Some(geometry.edge)))?,
        );
    }

    for corner in corners.values() {
        interrupt::check()?;
        tools.push(Tool {
            solid: corner.tool(solid, feature, &blend_names)?,
            convex: corner.convex,
            edge: None,
        });
    }

    for corner in &chamfer_corners {
        interrupt::check()?;
        tools.push(Tool {
            solid: corner.tool(solid, feature)?,
            convex: true,
            edge: None,
        });
    }

    let measured_on = |faces: [FaceId; 2]| measured_side(solid, faces, &shared, shape.flipped());
    let context = general::Context {
        around: &around,
        classifier: &classifier,
        shape,
        feature,
        measured_on: &measured_on,
        plane: station::SectionPlane::SquareToEdge,
    };
    let mut rounded = Vec::new();

    for chain in &plan.general {
        interrupt::check()?;

        let planned = general::plan(&context, chain)?;

        tools.push(planned.tool);
        rounded.extend(planned.rounded);
    }

    let (convex, concave): (Vec<Tool>, Vec<Tool>) = tools.into_iter().partition(|tool| tool.convex);
    let mut result = solid.clone();

    for (group, operation) in [
        (convex, BooleanOperation::Difference),
        (concave, BooleanOperation::Union),
    ] {
        let edges: Vec<Option<EdgeId>> = group.iter().map(|tool| tool.edge).collect();
        let solids: Vec<Solid> = group.into_iter().map(|tool| tool.solid).collect();

        result = applied(&result, &solids, &edges, operation)?;
    }

    let rounded = rounding::round(solid, &result, &rounded)?;
    Ok(seam::rolled_into(rounded, seams.values())?)
}

fn shared_faces(geometries: &[EdgeGeometry]) -> BTreeMap<FaceId, usize> {
    let mut shared = BTreeMap::new();

    for face in geometries.iter().flat_map(|geometry| geometry.faces) {
        *shared.entry(face).or_insert(0) += 1;
    }
    shared
}

pub fn measured_face(
    solid: &Solid,
    edges: &[EdgeId],
    edge: EdgeId,
    flipped: bool,
) -> Option<FaceId> {
    let chosen = propagate(solid, &Topology::new(solid), edges).ok()?;
    let mut shared = BTreeMap::new();

    for face in chosen
        .iter()
        .flat_map(|chosen| edge_faces(solid, *chosen))
        .map(|(face, _)| face)
    {
        *shared.entry(face).or_insert(0) += 1;
    }

    let faces = edge_faces(solid, edge);
    let [(first, _), (second, _)] = faces.as_slice() else {
        return None;
    };
    match measured_side(solid, [*first, *second], &shared, flipped) {
        Side::First => Some(*first),
        Side::Second => Some(*second),
    }
}

fn measured_side(
    solid: &Solid,
    faces: [FaceId; 2],
    shared: &BTreeMap<FaceId, usize>,
    flipped: bool,
) -> Side {
    let [first, second] = faces.map(|face| {
        let name = solid.face(face).map(|face| face.name()).unwrap_or_default();
        (Reverse(shared.get(&face).copied().unwrap_or(0)), name)
    });

    let side = if second < first {
        Side::Second
    } else {
        Side::First
    };
    if flipped { side.other() } else { side }
}

struct ToolGroup {
    solid: Solid,
    bounds: Option<Aabb>,
    members: Vec<usize>,
}

impl ToolGroup {
    fn apart_from(&self, other: &Self) -> Option<Aabb> {
        let (first, second) = self.bounds.zip(other.bounds)?;
        (!boxes_overlap(&first, &second, APART_TOOLS)).then(|| first.union(second))
    }

    fn united(&self, other: &Self) -> Result<Option<Self>, BooleanError> {
        let joined = match self.apart_from(other) {
            Some(bounds) => self
                .solid
                .beside(&other.solid)
                .map(|solid| (solid, Some(bounds))),
            None => match boolean(&self.solid, &other.solid, BooleanOperation::Union) {
                Ok(solid) => {
                    let bounds = solid.bounding_box();
                    Some((solid, bounds))
                }

                Err(error) => {
                    cancelled(error)?;
                    None
                }
            },
        };
        Ok(joined.map(|(solid, bounds)| Self {
            solid,
            bounds,
            members: [self.members.as_slice(), other.members.as_slice()].concat(),
        }))
    }
}

fn cancelled(error: BooleanError) -> Result<(), BooleanError> {
    match error {
        BooleanError::Cancelled(interrupted) => Err(BooleanError::Cancelled(interrupted)),
        _ => Ok(()),
    }
}

fn grouped(tools: &[Solid]) -> Result<Vec<ToolGroup>, BooleanError> {
    let mut groups: Vec<ToolGroup> = tools
        .iter()
        .enumerate()
        .map(|(index, solid)| ToolGroup {
            solid: solid.clone(),
            bounds: solid.bounding_box(),
            members: vec![index],
        })
        .collect();
    let mut refused: BTreeSet<(Vec<usize>, Vec<usize>)> = BTreeSet::new();
    loop {
        let mut progressed = false;
        let mut next = Vec::with_capacity(groups.len());
        let mut pending = groups.into_iter();

        while let Some(first) = pending.next() {
            let Some(second) = pending.next() else {
                next.push(first);
                break;
            };
            let pair = (first.members.clone(), second.members.clone());

            if refused.contains(&pair) {
                next.extend([first, second]);
                continue;
            }

            progressed = true;
            match first.united(&second)? {
                Some(group) => next.push(group),

                None => {
                    refused.insert(pair);
                    next.extend([first, second]);
                }
            }
        }

        groups = next;

        if groups.len() <= 1 || !progressed {
            return Ok(groups);
        }

        groups.rotate_left(1);
    }
}

fn applied(
    solid: &Solid,
    tools: &[Solid],
    edges: &[Option<EdgeId>],
    operation: BooleanOperation,
) -> Result<Solid, BlendError> {
    let mut result = solid.clone();

    for group in grouped(tools)? {
        if group.members.len() > 1 {
            match boolean(&result, &group.solid, operation) {
                Ok(next) => {
                    result = next;
                    continue;
                }

                Err(error) => cancelled(error)?,
            }
        }

        for member in &group.members {
            let Some(tool) = tools.get(*member) else {
                continue;
            };
            let edge = edges.get(*member).copied().flatten();

            result = boolean(&result, tool, operation)
                .map_err(|error| BlendError::from(error).at(edge))?;
        }
    }
    Ok(result)
}
