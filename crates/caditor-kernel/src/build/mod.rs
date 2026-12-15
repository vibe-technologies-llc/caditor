mod extrude;
mod loft;
pub(crate) mod plan;
mod reach;
mod revolve;
mod sweep;
mod taper;
mod taper_bent;
#[cfg(test)]
mod taper_tests;
#[cfg(test)]
mod tests;
mod wrap;
mod wrap_cut;
#[cfg(test)]
mod wrap_cut_tests;
mod wrap_lean;
#[cfg(test)]
mod wrap_tests;

use std::f64::consts::TAU;

use caditor_geometry::{Plane, Point2, Vector2, Vector3};
use thiserror::Error;

pub use self::{
    extrude::{extrude, extrude_along},
    loft::{LoftEnds, LoftError, LoftProfile, LoftSkin, MAX_LOFT_PROFILES, loft, loft_through},
    reach::{
        EndMoveError, Heights, NextFace, PassError, ReachError, StopError, Stopped, heights,
        heights_along, move_end, next_face, next_face_along, stop_at_body, stop_past_body,
        stop_turning_at_body, stop_turning_past_body,
    },
    revolve::revolve,
    sweep::{
        BendMiddle, BendMiddles, ChainedLeg, ChainedPath, PathSegment, PathSweepError, PipeCorner,
        PipeError, PipeSection, PipeShape, PipeStand, ShapeStop, SweepOrientation, SweepShape,
        WindingAxis, chained_path, pipe, pipe_stand, sweep, sweep_shaped,
    },
    taper::{
        MAX_TAPER_DEGREES, MIN_FLANK_DEGREES, extrude_flared, extrude_tapered,
        extrude_tapered_along,
    },
    wrap::{WrapBand, WrapError, WrapNarrowing, wrap_regions, wrap_regions_within, wrapped_stand},
    wrap_cut::wrap_chain,
};
use crate::{
    error::GeometryError,
    interrupt::Interrupted,
    profile::Piece,
    sense::Sense,
    tolerance::{ANGULAR_RESOLUTION, LINEAR_RESOLUTION, MAX_SIZE},
    topology::BuildError,
};

const FULL_TURN_SLACK: f64 = 1e-9;

pub(crate) fn lift(plane: &Plane, direction: Vector2) -> Vector3 {
    plane.x_axis() * direction.x + plane.y_axis() * direction.y
}

pub(crate) fn traversal_sense(piece: &Piece) -> Sense {
    if piece.is_reversed() {
        Sense::Reversed
    } else {
        Sense::Same
    }
}

pub(crate) fn traversal_tangent(piece: &Piece, parameter: f64) -> Vector2 {
    let tangent = piece.curve().evaluate(parameter).first;
    if piece.is_reversed() {
        -tangent
    } else {
        tangent
    }
}

pub(crate) fn curves(entities: &[u64]) -> String {
    let names: Vec<String> = entities.iter().map(u64::to_string).collect();
    match names.as_slice() {
        [] => "no curves".to_owned(),
        [single] => format!("curve {single}"),
        [rest @ .., last] => format!("curves {} and {last}", rest.join(", ")),
    }
}

#[derive(Clone, Debug, PartialEq, Error)]
pub enum SweepError {
    #[error("no region is chosen to sweep")]
    NoRegions,
    #[error("an extent or angle is not a finite number")]
    NonFinite,
    #[error("the extrusion has no length")]
    ZeroLength,
    #[error("the extrusion reaches farther than {MAX_SIZE} mm")]
    TooLong,
    #[error("an end plane of the extrusion runs along its direction")]
    EndAlongDirection,
    #[error("the direction of the extrusion runs along its sketch")]
    DirectionAlongSketch,
    #[error("the end planes of the extrusion meet or cross within the profile")]
    EndsCross,
    #[error("the revolution has no angle")]
    ZeroAngle,
    #[error("the revolution turns more than once")]
    BeyondFullTurn,
    #[error("the revolution axis has no direction")]
    DegenerateAxis,
    #[error("{} {} the revolution axis", curves(.entities), if .entities.len() == 1 { "crosses" } else { "cross" })]
    CrossesAxis { entities: Vec<u64> },
    #[error("the profile lies on both sides of the revolution axis: {} on one side, {} on the other", curves(.left), curves(.right))]
    BothSidesOfAxis { left: Vec<u64>, right: Vec<u64> },
    #[error("the profile lies on the revolution axis")]
    OnAxis,
    #[error("a taper must stay below {MAX_TAPER_DEGREES}°")]
    TaperTooSteep,
    #[error(
        "a flank must lean at least {MIN_FLANK_DEGREES}° from the sketch and less than a right angle"
    )]
    FlankOutOfRange,
    #[error("{} closes on itself as a whole spline or ellipse, which cannot be tapered", curves(.entities))]
    TaperedUnsupportedCurve { entities: Vec<u64> },
    #[error("a tapered extrusion needs both ends parallel to the sketch")]
    TaperedTiltedEnd,
    #[error("the taper closes the profile before the end of the extrusion")]
    TaperCloses { entities: Vec<u64> },
    #[error("the swept solid could not be assembled from the profile")]
    Unassembled,
    #[error("the swept geometry cannot be built: {0}")]
    Geometry(#[from] GeometryError),
    #[error("the swept solid is not valid: {error}")]
    Invalid {
        error: BuildError,
        entities: Vec<u64>,
    },
    #[error(transparent)]
    Cancelled(#[from] Interrupted),
}

impl From<BuildError> for SweepError {
    fn from(error: BuildError) -> Self {
        match error.interrupted() {
            Some(interrupted) => Self::Cancelled(interrupted),
            None => Self::Invalid {
                error,
                entities: Vec::new(),
            },
        }
    }
}

impl SweepError {
    pub fn entities(&self) -> Vec<u64> {
        match self {
            Self::CrossesAxis { entities }
            | Self::Invalid { entities, .. }
            | Self::TaperedUnsupportedCurve { entities }
            | Self::TaperCloses { entities } => entities.clone(),
            Self::BothSidesOfAxis { left, right } => left.iter().chain(right).copied().collect(),
            Self::NoRegions
            | Self::NonFinite
            | Self::ZeroLength
            | Self::TooLong
            | Self::EndAlongDirection
            | Self::DirectionAlongSketch
            | Self::EndsCross
            | Self::ZeroAngle
            | Self::BeyondFullTurn
            | Self::DegenerateAxis
            | Self::OnAxis
            | Self::TaperTooSteep
            | Self::FlankOutOfRange
            | Self::TaperedTiltedEnd
            | Self::Unassembled
            | Self::Geometry(_)
            | Self::Cancelled(_) => Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LinearBound {
    Offset(f64),
    Plane(Plane),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LinearExtent {
    start: LinearBound,
    end: LinearBound,
}

impl LinearExtent {
    pub fn new(start: f64, end: f64) -> Result<Self, SweepError> {
        if !start.is_finite() || !end.is_finite() {
            return Err(SweepError::NonFinite);
        }

        if (end - start).abs() <= LINEAR_RESOLUTION {
            return Err(SweepError::ZeroLength);
        }

        if start.abs().max(end.abs()) > MAX_SIZE {
            return Err(SweepError::TooLong);
        }
        Ok(Self {
            start: LinearBound::Offset(start),
            end: LinearBound::Offset(end),
        })
    }

    pub fn one_side(distance: f64) -> Result<Self, SweepError> {
        Self::new(0.0, distance)
    }

    pub fn two_sided(forward: f64, backward: f64) -> Result<Self, SweepError> {
        Self::new(-backward, forward)
    }

    pub fn symmetric(total: f64) -> Result<Self, SweepError> {
        Self::new(-0.5 * total, 0.5 * total)
    }

    pub fn between(start: LinearBound, end: LinearBound) -> Result<Self, SweepError> {
        match (start, end) {
            (LinearBound::Offset(start), LinearBound::Offset(end)) => Self::new(start, end),

            _ => {
                for bound in [start, end] {
                    match bound {
                        LinearBound::Offset(offset) if !offset.is_finite() => {
                            return Err(SweepError::NonFinite);
                        }

                        LinearBound::Offset(offset) if offset.abs() > MAX_SIZE => {
                            return Err(SweepError::TooLong);
                        }

                        LinearBound::Plane(plane)
                            if !plane.origin().is_finite() || !plane.normal().is_finite() =>
                        {
                            return Err(SweepError::NonFinite);
                        }

                        LinearBound::Offset(_) | LinearBound::Plane(_) => {}
                    }
                }
                Ok(Self { start, end })
            }
        }
    }

    pub fn start(&self) -> LinearBound {
        self.start
    }

    pub fn end(&self) -> LinearBound {
        self.end
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AngularExtent {
    start: f64,
    end: f64,
}

impl AngularExtent {
    pub fn new(start: f64, end: f64) -> Result<Self, SweepError> {
        if !start.is_finite() || !end.is_finite() {
            return Err(SweepError::NonFinite);
        }

        let sweep = (end - start).abs();

        if sweep <= ANGULAR_RESOLUTION {
            return Err(SweepError::ZeroAngle);
        }

        if sweep > TAU + FULL_TURN_SLACK {
            return Err(SweepError::BeyondFullTurn);
        }
        Ok(Self { start, end })
    }

    pub fn full() -> Self {
        Self {
            start: 0.0,
            end: TAU,
        }
    }

    pub fn one_side(angle: f64) -> Result<Self, SweepError> {
        Self::new(0.0, angle)
    }

    pub fn symmetric(total: f64) -> Result<Self, SweepError> {
        Self::new(-0.5 * total, 0.5 * total)
    }

    pub fn start(&self) -> f64 {
        self.start
    }

    pub fn end(&self) -> f64 {
        self.end
    }

    pub fn sweep(&self) -> f64 {
        (self.end - self.start).abs()
    }

    pub fn is_full(&self) -> bool {
        self.sweep() >= TAU - FULL_TURN_SLACK
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Axis2 {
    origin: Point2,
    direction: Vector2,
}

impl Axis2 {
    pub fn new(origin: Point2, direction: Vector2) -> Result<Self, SweepError> {
        if !origin.is_finite() || !direction.is_finite() {
            return Err(SweepError::NonFinite);
        }

        let direction = direction
            .try_normalize()
            .ok_or(SweepError::DegenerateAxis)?;
        Ok(Self { origin, direction })
    }

    pub fn through(start: Point2, end: Point2) -> Result<Self, SweepError> {
        Self::new(start, end - start)
    }

    pub fn origin(&self) -> Point2 {
        self.origin
    }

    pub fn direction(&self) -> Vector2 {
        self.direction
    }

    pub fn signed_distance(&self, point: Point2) -> f64 {
        self.direction.perp_dot(point - self.origin)
    }

    pub(crate) fn along(&self, point: Point2) -> f64 {
        self.direction.dot(point - self.origin)
    }

    #[must_use]
    pub(crate) fn reversed(&self) -> Self {
        Self {
            origin: self.origin,
            direction: -self.direction,
        }
    }
}
