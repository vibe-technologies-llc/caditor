use std::{
    collections::{BTreeMap, BTreeSet},
    f64::consts::TAU,
};

use caditor_geometry::{Aabb2, Maths, Plane, Point2, Point3, RigidTransform, Vector3};
use thiserror::Error;

use crate::{
    boolean::{BooleanError, BooleanOperation, boolean},
    build::{
        Axis2, LinearBound, SweepError,
        extrude::{Level, span},
    },
    interrupt::{self, Interrupted},
    pattern::{PatternError, placed_once},
    profile::Region,
    surface::Surface,
    tessellation::TessellationError,
    tolerance::{LINEAR_RESOLUTION, SamplingTolerance, same_direction},
    topology::{FaceId, PointClass, RayCrossing, ShellId, ShellSpan, Solid},
};

const RAY_SAMPLES: usize = 256;
const MAX_RAYS: usize = 1024;
const MAX_SUBDIVISIONS: usize = 16;
const MAX_VERTEX_RAYS: usize = 1024;
const VERTEX_NUDGE: f64 = 2e-4;
const NUDGES: [(f64, f64); 4] = [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)];
const RAY_START: f64 = 4.0 * LINEAR_RESOLUTION;
const MAX_START_PROBES: usize = 64;
const AXIS_CLEARANCE: f64 = 1e-3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heights {
    pub least: f64,
    pub most: f64,
}

pub fn heights(plane: &Plane, regions: &[Region], target: &Plane) -> Result<Heights, SweepError> {
    let level = Level::of(plane, LinearBound::Plane(*target))?;
    let (least, most) = span(&level, regions).ok_or(SweepError::NoRegions)?;
    Ok(Heights { least, most })
}

pub fn heights_along(
    plane: &Plane,
    regions: &[Region],
    target: &Plane,
    direction: Vector3,
) -> Result<Heights, SweepError> {
    let rise = direction.dot(plane.normal());

    if !rise.is_finite() || rise.abs() <= LINEAR_RESOLUTION * direction.length() {
        return Err(SweepError::DirectionAlongSketch);
    }

    let level = Level::along(plane, direction / rise, LinearBound::Plane(*target))?;
    let (least, most) = span(&level, regions).ok_or(SweepError::NoRegions)?;
    Ok(Heights { least, most })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NextFace {
    pub face: FaceId,
    pub plane: Plane,
    pub entering: bool,
}

#[derive(Clone, Debug, PartialEq, Error)]
pub enum ReachError {
    #[error("no region is chosen")]
    NoRegions,
    #[error("the profile meets nothing of the solid in this direction")]
    Nothing,
    #[error("part of the profile passes beside the solid")]
    Partly,
    #[error("the profile meets several faces of the solid first")]
    SeveralFaces(Vec<FaceId>),
    #[error("the first face the profile meets is not flat")]
    Curved(FaceId),
    #[error("no ray from the profile crosses the solid cleanly")]
    Undecided,
    #[error("the direction of the extrusion runs along its sketch")]
    AlongSketch,
    #[error(transparent)]
    Cancelled(#[from] Interrupted),
}

fn flat_plane(solid: &Solid, face: FaceId) -> Option<Plane> {
    let face = solid.face(face)?;
    let Surface::Plane(surface) = face.surface() else {
        return None;
    };
    let frame = *surface.frame();
    Some(if face.sense().is_same() {
        frame
    } else {
        frame.flipped()
    })
}

fn same_plane(first: &Plane, second: &Plane) -> bool {
    same_direction(first.normal(), second.normal())
        && first.signed_distance(second.origin()).abs() <= LINEAR_RESOLUTION
}

fn centroids([a, b, c]: [Point2; 3], divisions: usize) -> Vec<Point2> {
    let steps = divisions as f64;
    let at = |along: f64, across: f64| a + (b - a) * (along / steps) + (c - a) * (across / steps);
    let mut points = Vec::with_capacity(divisions * divisions);

    for along in 0..divisions {
        for across in 0..divisions - along {
            let (along_step, across_step) = (along as f64, across as f64);

            points.push(at(along_step + 1.0 / 3.0, across_step + 1.0 / 3.0));

            if along + across + 1 < divisions {
                points.push(at(along_step + 2.0 / 3.0, across_step + 2.0 / 3.0));
            }
        }
    }
    points
}

fn ray_origins(regions: &[Region]) -> Vec<Point2> {
    let size = profile_size(regions);
    let tolerance = SamplingTolerance::for_extent(size);
    let triangles: Vec<[Point2; 3]> = regions
        .iter()
        .filter_map(|region| region.triangulate(&tolerance))
        .flat_map(|mesh| {
            mesh.triangles
                .iter()
                .filter_map(|triangle| {
                    let [a, b, c] = triangle.map(|index| mesh.points.get(index as usize).copied());
                    Some([a?, b?, c?])
                })
                .collect::<Vec<_>>()
        })
        .collect();
    let area = |[a, b, c]: &[Point2; 3]| 0.5 * (b - a).perp_dot(c - a).abs();

    let total: f64 = triangles.iter().map(area).sum();

    if total.is_nan() || total <= 0.0 {
        return Vec::new();
    }

    let origins: Vec<Point2> = triangles
        .iter()
        .flat_map(|triangle| {
            let share = RAY_SAMPLES as f64 * area(triangle) / total;
            let divisions = (share.sqrt().ceil() as usize).clamp(1, MAX_SUBDIVISIONS);
            centroids(*triangle, divisions)
        })
        .collect();
    let stride = origins.len().div_ceil(MAX_RAYS).max(1);
    origins.into_iter().step_by(stride).collect()
}

fn profile_size(regions: &[Region]) -> f64 {
    regions
        .iter()
        .filter_map(Region::bounds)
        .reduce(Aabb2::union)
        .map_or(1.0, |bounds| bounds.size().length())
}

fn vertex_origins(
    solid: &Solid,
    plane: &Plane,
    regions: &[Region],
    travel: Vector3,
) -> Vec<Point2> {
    let nudge = VERTEX_NUDGE * profile_size(regions);
    let origins: Vec<Point2> = solid
        .vertices()
        .map(|(_, vertex)| {
            let point = vertex.point();
            plane.to_local(point - travel * plane.signed_distance(point))
        })
        .flat_map(|projected| {
            NUDGES
                .iter()
                .map(move |(across, along)| projected + Point2::new(*across, *along) * nudge)
        })
        .filter(|origin| regions.iter().any(|region| region.contains(*origin)))
        .collect();
    let stride = origins.len().div_ceil(MAX_VERTEX_RAYS).max(1);
    origins.into_iter().step_by(stride).collect()
}

pub fn next_face(
    solid: &Solid,
    plane: &Plane,
    regions: &[Region],
    reversed: bool,
) -> Result<NextFace, ReachError> {
    reach_next(solid, plane, regions, plane.normal(), reversed)
}

pub fn next_face_along(
    solid: &Solid,
    plane: &Plane,
    regions: &[Region],
    direction: Vector3,
    reversed: bool,
) -> Result<NextFace, ReachError> {
    let rise = direction.dot(plane.normal());

    if !rise.is_finite() || rise.abs() <= LINEAR_RESOLUTION * direction.length() {
        return Err(ReachError::AlongSketch);
    }
    reach_next(solid, plane, regions, direction / rise, reversed)
}

fn reach_next(
    solid: &Solid,
    plane: &Plane,
    regions: &[Region],
    travel: Vector3,
    reversed: bool,
) -> Result<NextFace, ReachError> {
    let direction = if reversed { -travel } else { travel };
    let mut origins = ray_origins(regions);

    if origins.is_empty() {
        return Err(ReachError::NoRegions);
    }

    origins.extend(vertex_origins(solid, plane, regions, travel));

    let classifier = solid.classifier();
    let mut met: Vec<(FaceId, bool)> = Vec::new();
    let (mut decided, mut missed) = (0_usize, 0_usize);

    for origin in origins {
        interrupt::check()?;
        match classifier.first_crossing(plane.to_world(origin), direction, RAY_START) {
            RayCrossing::Crossing { face, entering, .. } => {
                decided += 1;

                if met.iter().all(|(known, _)| *known != face) {
                    met.push((face, entering));
                }
            }

            RayCrossing::Nothing => {
                decided += 1;
                missed += 1;
            }

            RayCrossing::Undecided => {}
        }
    }

    interrupt::check()?;

    if decided == 0 {
        return Err(ReachError::Undecided);
    }

    if missed == decided {
        return Err(ReachError::Nothing);
    }

    if missed > 0 {
        return Err(ReachError::Partly);
    }

    let mut groups: Vec<(FaceId, Option<Plane>, bool)> = Vec::new();

    for (face, entering) in met {
        let plane = flat_plane(solid, face);
        let joins = groups.iter().any(|(_, known, _)| match (known, &plane) {
            (Some(known), Some(plane)) => same_plane(known, plane),
            _ => false,
        });

        if !joins {
            groups.push((face, plane, entering));
        }
    }
    match groups.as_slice() {
        [(face, Some(plane), entering)] => Ok(NextFace {
            face: *face,
            plane: *plane,
            entering: *entering,
        }),
        [(face, None, _)] => Err(ReachError::Curved(*face)),
        _ => Err(ReachError::SeveralFaces(
            groups.iter().map(|(face, _, _)| *face).collect(),
        )),
    }
}

#[derive(Clone, Debug, PartialEq, Error)]
pub enum StopError {
    #[error("no region is chosen")]
    NoRegions,
    #[error("the profile starts partly inside the body and partly outside it")]
    Straddles,
    #[error("the body lies wholly inside the sweep")]
    Enclosed,
    #[error("part of the profile passes the body without stopping")]
    PassesBeside,
    #[error("nothing of the sweep lies before the body")]
    Nothing,
    #[error(transparent)]
    Boolean(#[from] BooleanError),
    #[error(transparent)]
    Tessellation(#[from] TessellationError),
    #[error(transparent)]
    Cancelled(#[from] Interrupted),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stopped {
    pub solid: Solid,
    pub entering: bool,
}

pub fn stop_at_body(
    tool: &Solid,
    body: &Solid,
    plane: &Plane,
    regions: &[Region],
    reversed: bool,
    far: f64,
) -> Result<Stopped, StopError> {
    let direction = if reversed {
        -plane.normal()
    } else {
        plane.normal()
    };
    let entering = entering_from(body, plane, regions, direction)?;
    let piece = cut_back(tool, body, entering)?;

    let spans = piece.shell_spans(plane.origin(), direction)?;
    let solid = kept_from_start(&piece, &spans, far)?;
    Ok(Stopped { solid, entering })
}

pub fn stop_turning_at_body(
    tool: &Solid,
    body: &Solid,
    plane: &Plane,
    regions: &[Region],
    axis: Axis2,
    turn: f64,
) -> Result<Stopped, StopError> {
    let turning = Turning::of(plane, regions, axis, turn).ok_or(StopError::NoRegions)?;
    let entering = entering_from(body, plane, regions, turning.onward)?;
    let piece = cut_back(tool, body, entering)?;

    let spans = turning.spans(&piece)?;
    let solid = kept_from_start(&piece, &spans, 0.0)?;
    Ok(Stopped { solid, entering })
}

struct Turning {
    origin: Point3,
    along: Vector3,
    outward: Vector3,
    onward: Vector3,
    far: f64,
    wrap: f64,
    near_axis: f64,
}

impl Turning {
    fn of(plane: &Plane, regions: &[Region], axis: Axis2, turn: f64) -> Option<Self> {
        let near_axis = (profile_size(regions) * AXIS_CLEARANCE).max(RAY_START);
        let side = ray_origins(regions)
            .into_iter()
            .map(|origin| axis.signed_distance(origin))
            .max_by(|first, second| first.abs().total_cmp(&second.abs()))
            .filter(|distance| distance.abs() > near_axis)?;
        let origin = plane.to_world(axis.origin());
        let along = plane.to_world(axis.origin() + axis.direction()) - origin;
        let left = plane.to_world(axis.origin() + axis.direction().perp()) - origin;

        let (outward, onward) = if side < 0.0 {
            (-left, -plane.normal())
        } else {
            (left, plane.normal())
        };
        let far = turn.abs();
        Some(Self {
            origin,
            along,
            outward,
            onward: if turn < 0.0 { -onward } else { onward },
            far,
            wrap: far + 0.5 * (TAU - far),
            near_axis,
        })
    }

    fn arc(&self, point: Point3) -> Option<(f64, f64)> {
        let offset = point - self.origin;
        let radial = offset - self.along * offset.dot(self.along);
        let radius = radial.length();

        if radius <= self.near_axis {
            return None;
        }

        let angle = radial
            .dot(self.onward)
            .atan2_libm(radial.dot(self.outward))
            .rem_euclid(TAU);
        let angle = if angle >= self.wrap {
            angle - TAU
        } else {
            angle
        };
        Some((angle, radius))
    }

    fn spans(&self, piece: &Solid) -> Result<BTreeMap<ShellId, ShellSpan>, TessellationError> {
        piece.shell_spans_by(
            |point| self.arc(point).map(|(angle, radius)| angle * radius),
            |point| {
                self.arc(point)
                    .map(|(angle, radius)| (angle - self.far) * radius)
            },
        )
    }
}

fn entering_from(
    body: &Solid,
    plane: &Plane,
    regions: &[Region],
    direction: Vector3,
) -> Result<bool, StopError> {
    let origins = ray_origins(regions);

    if origins.is_empty() {
        return Err(StopError::NoRegions);
    }

    let stride = origins.len().div_ceil(MAX_START_PROBES).max(1);
    let classifier = body.classifier();
    let (mut inside, mut outside) = (0_usize, 0_usize);

    for origin in origins.into_iter().step_by(stride) {
        interrupt::check()?;
        match classifier.classify(plane.to_world(origin) + direction * RAY_START) {
            PointClass::Inside => inside += 1,
            PointClass::Outside => outside += 1,
            PointClass::OnBoundary(_) | PointClass::Undecided => {}
        }
    }
    match (inside, outside) {
        (0, 0) => Err(StopError::Straddles),
        (0, _) => Ok(true),
        (_, 0) => Ok(false),
        _ => Err(StopError::Straddles),
    }
}

fn cut_back(tool: &Solid, body: &Solid, entering: bool) -> Result<Solid, StopError> {
    let operation = if entering {
        BooleanOperation::Difference
    } else {
        BooleanOperation::Intersection
    };
    match boolean(tool, body, operation) {
        Ok(piece) => Ok(piece),
        Err(BooleanError::Empty) => Err(StopError::Nothing),
        Err(error) => Err(error.into()),
    }
}

fn kept_from_start(
    piece: &Solid,
    spans: &BTreeMap<ShellId, ShellSpan>,
    far: f64,
) -> Result<Solid, StopError> {
    if spans.values().any(|span| span.void) {
        return Err(StopError::Enclosed);
    }

    let kept: BTreeSet<ShellId> = spans
        .iter()
        .filter(|(_, span)| span.least <= RAY_START)
        .map(|(shell, _)| *shell)
        .collect();

    if kept
        .iter()
        .filter_map(|shell| spans.get(shell))
        .any(|span| span.most >= far - RAY_START)
    {
        return Err(StopError::PassesBeside);
    }

    if kept.is_empty() {
        return Err(StopError::Nothing);
    }
    piece.keeping_shells(&kept).ok_or(StopError::Nothing)
}

#[derive(Clone, Debug, PartialEq, Error)]
pub enum PassError {
    #[error("no region is chosen")]
    NoRegions,
    #[error("the profile never meets the body in this direction")]
    Missed,
    #[error("part of the profile passes beside the body")]
    PassesBeside,
    #[error("the sweep does not reach past the body")]
    Unpassed,
    #[error(transparent)]
    Boolean(#[from] BooleanError),
    #[error(transparent)]
    Tessellation(#[from] TessellationError),
    #[error(transparent)]
    Cancelled(#[from] Interrupted),
}

pub fn stop_past_body(
    tool: &Solid,
    body: &Solid,
    (plane, regions): (&Plane, &[Region]),
    travel: Vector3,
    far: f64,
) -> Result<Solid, PassError> {
    let rise = travel.dot(plane.normal());
    let onward = if rise < 0.0 {
        -plane.normal()
    } else {
        plane.normal()
    };

    met_throughout(body, plane, regions, travel)?;

    let piece = match boolean(tool, body, BooleanOperation::Difference) {
        Ok(piece) => piece,
        Err(BooleanError::Empty) => return Err(PassError::Unpassed),
        Err(error) => return Err(error.into()),
    };
    let spans = piece.shell_spans(plane.origin(), onward)?;
    let beyond: BTreeSet<ShellId> = spans
        .iter()
        .filter(|(_, span)| !span.void && span.most >= far - RAY_START)
        .map(|(shell, _)| *shell)
        .collect();

    if beyond
        .iter()
        .filter_map(|shell| spans.get(shell))
        .any(|span| span.least <= RAY_START)
    {
        return Err(PassError::PassesBeside);
    }

    let past = piece
        .keeping_shells(&beyond)
        .filter(|_| !beyond.is_empty())
        .ok_or(PassError::Unpassed)?;
    match boolean(tool, &past, BooleanOperation::Difference) {
        Ok(kept) => Ok(kept),
        Err(BooleanError::Empty) => Err(PassError::Unpassed),
        Err(error) => Err(error.into()),
    }
}

pub fn stop_turning_past_body(
    tool: &Solid,
    body: &Solid,
    (plane, regions): (&Plane, &[Region]),
    axis: Axis2,
    turn: f64,
) -> Result<Solid, PassError> {
    let turning = Turning::of(plane, regions, axis, turn).ok_or(PassError::NoRegions)?;

    let piece = match boolean(tool, body, BooleanOperation::Difference) {
        Ok(piece) => piece,
        Err(BooleanError::Empty) => return Err(PassError::Unpassed),
        Err(error) => return Err(error.into()),
    };
    let spans = turning.spans(&piece)?;
    let beyond: BTreeSet<ShellId> = spans
        .iter()
        .filter(|(_, span)| !span.void && span.most >= -RAY_START)
        .map(|(shell, _)| *shell)
        .collect();

    if beyond
        .iter()
        .filter_map(|shell| spans.get(shell))
        .any(|span| span.least <= RAY_START)
    {
        return Err(missed_or_beside(tool, body));
    }

    let past = piece
        .keeping_shells(&beyond)
        .filter(|_| !beyond.is_empty())
        .ok_or(PassError::Unpassed)?;
    match boolean(tool, &past, BooleanOperation::Difference) {
        Ok(kept) => Ok(kept),
        Err(BooleanError::Empty) => Err(PassError::Unpassed),
        Err(error) => Err(error.into()),
    }
}

fn missed_or_beside(tool: &Solid, body: &Solid) -> PassError {
    match boolean(tool, body, BooleanOperation::Intersection) {
        Ok(_) => PassError::PassesBeside,
        Err(BooleanError::Empty) => PassError::Missed,
        Err(error) => error.into(),
    }
}

fn met_throughout(
    body: &Solid,
    plane: &Plane,
    regions: &[Region],
    travel: Vector3,
) -> Result<(), PassError> {
    let origins = ray_origins(regions);

    if origins.is_empty() {
        return Err(PassError::NoRegions);
    }

    let direction = travel.normalize_or_zero();
    let classifier = body.classifier();
    let (mut met, mut missed) = (0_usize, 0_usize);

    for origin in origins {
        interrupt::check()?;
        match classifier.first_crossing(plane.to_world(origin), direction, RAY_START) {
            RayCrossing::Crossing { .. } => met += 1,
            RayCrossing::Nothing => missed += 1,
            RayCrossing::Undecided => {}
        }
    }
    match (met, missed) {
        (0, 1..) => Err(PassError::Missed),
        (1.., 1..) => Err(PassError::PassesBeside),
        _ => Ok(()),
    }
}

#[derive(Clone, Debug, PartialEq, Error)]
pub enum EndMoveError {
    #[error("the end moves farther than the tool is long")]
    Detached,
    #[error(transparent)]
    Placement(#[from] PatternError),
    #[error(transparent)]
    Boolean(#[from] BooleanError),
    #[error(transparent)]
    Cancelled(#[from] Interrupted),
}

pub fn move_end(
    tool: &Solid,
    start: (&Plane, &[Region]),
    onward: Vector3,
    shift: &RigidTransform,
    grow: bool,
    feature: u64,
) -> Result<Solid, EndMoveError> {
    let (plane, regions) = start;
    let onward = onward.normalize_or_zero();

    let origins: Vec<Point3> = {
        let origins = ray_origins(regions);
        let stride = origins.len().div_ceil(MAX_START_PROBES).max(1);
        origins
            .into_iter()
            .step_by(stride)
            .map(|origin| plane.to_world(origin))
            .collect()
    };
    let (copy, operation) = if grow {
        (*shift, BooleanOperation::Union)
    } else {
        (shift.inverse(), BooleanOperation::Intersection)
    };
    let moved = placed_once(tool, copy.into(), feature)?;

    let combined = match boolean(tool, &moved, operation) {
        Ok(combined) => combined,
        Err(BooleanError::Empty) => return Err(EndMoveError::Detached),
        Err(error) => return Err(error.into()),
    };
    let classifier = combined.classifier();

    for origin in origins {
        interrupt::check()?;

        let probe = if grow {
            shift.apply_point(origin) - shift.apply_vector(onward) * RAY_START
        } else {
            origin + onward * RAY_START
        };

        if classifier.classify(probe) != PointClass::Inside {
            return Err(EndMoveError::Detached);
        }
    }

    if combined.shells().count() != 1 {
        return Err(EndMoveError::Detached);
    }
    Ok(combined)
}
