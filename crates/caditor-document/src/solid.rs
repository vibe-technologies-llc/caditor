use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    f64::consts::{PI, TAU},
    panic::{self, AssertUnwindSafe},
    sync::{Arc, OnceLock},
};

use caditor_expression::{Dimension, Expression, ParameterId};
use caditor_geometry::{
    Aabb, Aabb2, Plane, Point2, Point3, Ray, RigidTransform, Vector2, Vector3, larger,
};
use caditor_kernel::{
    Accuracy, AngularExtent, Axis2, BooleanError, BooleanOperation, CutProfile, DisplayMesh,
    EdgeId, EdgeName, EdgeReference, EndMoveError, FaceId, FaceName, FaceOrigin, GeometryError,
    Heights, LINEAR_RESOLUTION, LinearBound, LinearExtent, MAX_SIZE, MAX_TAPER_DEGREES,
    MassProperties, MeasureError, Mesh, MeshQuality, MeshedSolid, OpenEnd, PassError, Profile,
    ProfileCurve, ProfileError, ReachError, ReferenceError, Region, RegionKey, RegionMesh,
    RegionReference, SamplingTolerance, Selection, Solid, StopError, Stopped, SweepError,
    TessellationError, VertexId, VertexName, WallError, WallSide, boolean, extrude_tapered,
    extrude_tapered_along, heights, heights_along, mass_properties_tessellating, move_end,
    next_face, next_face_along, revolve, stop_at_body, stop_past_body, stop_turning_at_body,
    stop_turning_past_body, vertex_names, wall_regions,
};
use caditor_sketch::{Entity, EntityId, Reference, Sketch};

use crate::{
    attachment::{FaceAttachment, face_plane},
    blend::BlendRecipe,
    body_cuts::ChoiceError,
    body_pieces,
    datum::{
        AxisReference, PlaneReference, Resolver, capitalized, describe_axis, describe_plane,
        displayed_plane,
    },
    describe::describe_origin,
    document::{Feature, FeatureId},
    failure::{Cause, Expected, Upstream},
    gear_curves,
    landing::{Landed, Lander, Landing, LandingInputs},
    lettering,
    recompute::{
        CancelToken, Evaluation, Failure, FeatureError, FeatureResult, FixTarget, Inputs,
        MissingInput, SketchResult,
    },
    shell::ShellRecipe,
    solid_cause::{CurveProblem, Gap, SolidCause, TargetFor, Unpassed, Unstopped},
    sweep::{SWEEP_SHAPE, Sweep, SweepPath, swept},
    tolerance,
    trouble::{self, Adjust, boolean_trouble},
    values::ParameterValues,
};

const THROUGH_ALL_MARGIN: f64 = 1.0;
const THROUGH_ALL_REACH: f64 = 0.05;

#[derive(Clone, Debug, Default, PartialEq)]
pub enum RegionChoice {
    #[default]
    All,
    Chosen(Vec<RegionReference>),
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum BodyOperation {
    NewBody,
    Add(FeatureId),
    Remove(FeatureId),
    Intersect(FeatureId),
}

impl BodyOperation {
    pub fn target(self) -> Option<FeatureId> {
        match self {
            Self::NewBody => None,
            Self::Add(body) | Self::Remove(body) | Self::Intersect(body) => Some(body),
        }
    }

    #[must_use]
    pub fn with_target(self, body: FeatureId) -> Self {
        match self {
            Self::NewBody => Self::NewBody,
            Self::Add(_) => Self::Add(body),
            Self::Remove(_) => Self::Remove(body),
            Self::Intersect(_) => Self::Intersect(body),
        }
    }

    pub fn verb(self) -> &'static str {
        match self {
            Self::NewBody => "New body",
            Self::Add(_) => "Add",
            Self::Remove(_) => "Remove",
            Self::Intersect(_) => "Intersect",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ExtrudeEnd {
    Distance(Expression),
    ThroughAll,
    UpToNext {
        offset: Option<Box<Expression>>,
    },
    UpToFace {
        target: Box<PlaneReference>,
        offset: Option<Box<Expression>>,
    },
    UpToSurface {
        face: Box<FaceAttachment>,
        offset: Option<Box<Expression>>,
    },
    UpToBody {
        body: FeatureId,
        offset: Option<Box<Expression>>,
    },
}

impl ExtrudeEnd {
    pub fn up_to_next() -> Self {
        Self::UpToNext { offset: None }
    }

    pub fn up_to_face(target: PlaneReference) -> Self {
        Self::UpToFace {
            target: Box::new(target),
            offset: None,
        }
    }

    pub fn up_to_surface(face: FaceAttachment) -> Self {
        Self::UpToSurface {
            face: Box::new(face),
            offset: None,
        }
    }

    pub fn up_to_body(body: FeatureId) -> Self {
        Self::UpToBody { body, offset: None }
    }

    pub fn distance(&self) -> Option<&Expression> {
        match self {
            Self::Distance(distance) => Some(distance),
            Self::ThroughAll
            | Self::UpToNext { .. }
            | Self::UpToFace { .. }
            | Self::UpToSurface { .. }
            | Self::UpToBody { .. } => None,
        }
    }

    pub fn target(&self) -> Option<&PlaneReference> {
        match self {
            Self::UpToFace { target, .. } => Some(target),
            Self::Distance(_)
            | Self::ThroughAll
            | Self::UpToNext { .. }
            | Self::UpToSurface { .. }
            | Self::UpToBody { .. } => None,
        }
    }

    pub fn surface(&self) -> Option<&FaceAttachment> {
        match self {
            Self::UpToSurface { face, .. } => Some(face),
            Self::Distance(_)
            | Self::ThroughAll
            | Self::UpToNext { .. }
            | Self::UpToFace { .. }
            | Self::UpToBody { .. } => None,
        }
    }

    pub fn body(&self) -> Option<FeatureId> {
        match self {
            Self::UpToBody { body, .. } => Some(*body),
            Self::Distance(_)
            | Self::ThroughAll
            | Self::UpToNext { .. }
            | Self::UpToFace { .. }
            | Self::UpToSurface { .. } => None,
        }
    }

    pub fn offset(&self) -> Option<&Expression> {
        match self {
            Self::UpToNext { offset }
            | Self::UpToFace { offset, .. }
            | Self::UpToSurface { offset, .. }
            | Self::UpToBody { offset, .. } => offset.as_deref(),
            Self::Distance(_) | Self::ThroughAll => None,
        }
    }

    pub fn expressions_mut(&mut self) -> Vec<&mut Expression> {
        match self {
            Self::Distance(distance) => vec![distance],
            Self::UpToNext { offset }
            | Self::UpToFace { offset, .. }
            | Self::UpToSurface { offset, .. }
            | Self::UpToBody { offset, .. } => offset.as_deref_mut().into_iter().collect(),
            Self::ThroughAll => Vec::new(),
        }
    }

    pub fn takes_offset(&self) -> bool {
        matches!(
            self,
            Self::UpToNext { .. }
                | Self::UpToFace { .. }
                | Self::UpToSurface { .. }
                | Self::UpToBody { .. }
        )
    }

    #[must_use]
    pub fn with_offset(self, offset: Option<Expression>) -> Self {
        let offset = offset.map(Box::new);
        match self {
            Self::UpToNext { .. } => Self::UpToNext { offset },
            Self::UpToFace { target, .. } => Self::UpToFace { target, offset },
            Self::UpToSurface { face, .. } => Self::UpToSurface { face, offset },
            Self::UpToBody { body, .. } => Self::UpToBody { body, offset },
            other @ (Self::Distance(_) | Self::ThroughAll) => other,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ExtrudeExtent {
    OneSide {
        end: ExtrudeEnd,
        reversed: bool,
    },
    Symmetric {
        distance: Expression,
    },
    TwoSides {
        forward: ExtrudeEnd,
        backward: ExtrudeEnd,
    },
}

impl ExtrudeExtent {
    pub fn one_side(distance: Expression, reversed: bool) -> Self {
        Self::OneSide {
            end: ExtrudeEnd::Distance(distance),
            reversed,
        }
    }

    pub fn two_sides(forward: Expression, backward: Expression) -> Self {
        Self::TwoSides {
            forward: ExtrudeEnd::Distance(forward),
            backward: ExtrudeEnd::Distance(backward),
        }
    }

    pub fn ends(&self) -> Vec<&ExtrudeEnd> {
        match self {
            Self::OneSide { end, .. } => vec![end],
            Self::Symmetric { .. } => Vec::new(),
            Self::TwoSides { forward, backward } => vec![forward, backward],
        }
    }

    pub fn ends_mut(&mut self) -> Vec<&mut ExtrudeEnd> {
        match self {
            Self::OneSide { end, .. } => vec![end],
            Self::Symmetric { .. } => Vec::new(),
            Self::TwoSides { forward, backward } => vec![forward, backward],
        }
    }

    pub(crate) fn mirrored(&self) -> Self {
        match self {
            Self::OneSide { end, reversed } => Self::OneSide {
                end: end.clone(),
                reversed: !reversed,
            },
            Self::Symmetric { distance } => Self::Symmetric {
                distance: distance.clone(),
            },
            Self::TwoSides { forward, backward } => Self::TwoSides {
                forward: backward.clone(),
                backward: forward.clone(),
            },
        }
    }

    fn expressions(&self) -> Vec<&Expression> {
        match self {
            Self::Symmetric { distance } => vec![distance],
            Self::OneSide { .. } | Self::TwoSides { .. } => self
                .ends()
                .into_iter()
                .flat_map(|end| end.distance().into_iter().chain(end.offset()))
                .collect(),
        }
    }

    fn targets(&self) -> Vec<&PlaneReference> {
        self.ends()
            .into_iter()
            .filter_map(ExtrudeEnd::target)
            .collect()
    }

    pub fn surfaces(&self) -> Vec<&FaceAttachment> {
        self.ends()
            .into_iter()
            .filter_map(ExtrudeEnd::surface)
            .collect()
    }

    pub fn bodies(&self) -> Vec<FeatureId> {
        self.ends()
            .into_iter()
            .filter_map(ExtrudeEnd::body)
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum RevolveExtent {
    Full,
    OneSide {
        angle: Expression,
        reversed: bool,
    },
    Symmetric {
        angle: Expression,
    },
    TwoSides {
        forward: Expression,
        backward: Expression,
    },
    UpTo {
        target: Box<PlaneReference>,
        reversed: bool,
        offset: Option<Box<Expression>>,
    },
    UpToNext {
        reversed: bool,
        offset: Option<Box<Expression>>,
    },
    UpToSurface {
        face: Box<FaceAttachment>,
        reversed: bool,
        offset: Option<Box<Expression>>,
    },
    UpToBody {
        body: FeatureId,
        reversed: bool,
        offset: Option<Box<Expression>>,
    },
}

impl RevolveExtent {
    pub fn up_to(target: PlaneReference, reversed: bool) -> Self {
        Self::UpTo {
            target: Box::new(target),
            reversed,
            offset: None,
        }
    }

    pub fn up_to_next(reversed: bool) -> Self {
        Self::UpToNext {
            reversed,
            offset: None,
        }
    }

    pub fn up_to_surface(face: FaceAttachment, reversed: bool) -> Self {
        Self::UpToSurface {
            face: Box::new(face),
            reversed,
            offset: None,
        }
    }

    pub fn up_to_body(body: FeatureId, reversed: bool) -> Self {
        Self::UpToBody {
            body,
            reversed,
            offset: None,
        }
    }

    pub fn offset(&self) -> Option<&Expression> {
        match self {
            Self::UpTo { offset, .. }
            | Self::UpToNext { offset, .. }
            | Self::UpToSurface { offset, .. }
            | Self::UpToBody { offset, .. } => offset.as_deref(),

            Self::Full | Self::OneSide { .. } | Self::Symmetric { .. } | Self::TwoSides { .. } => {
                None
            }
        }
    }

    #[must_use]
    pub fn with_offset(self, offset: Option<Expression>) -> Self {
        let offset = offset.map(Box::new);
        match self {
            Self::UpTo {
                target, reversed, ..
            } => Self::UpTo {
                target,
                reversed,
                offset,
            },
            Self::UpToNext { reversed, .. } => Self::UpToNext { reversed, offset },
            Self::UpToSurface { face, reversed, .. } => Self::UpToSurface {
                face,
                reversed,
                offset,
            },
            Self::UpToBody { body, reversed, .. } => Self::UpToBody {
                body,
                reversed,
                offset,
            },
            other @ (Self::Full
            | Self::OneSide { .. }
            | Self::Symmetric { .. }
            | Self::TwoSides { .. }) => other,
        }
    }

    pub fn expressions_mut(&mut self) -> Vec<&mut Expression> {
        match self {
            Self::Full => Vec::new(),
            Self::UpTo { offset, .. }
            | Self::UpToNext { offset, .. }
            | Self::UpToSurface { offset, .. }
            | Self::UpToBody { offset, .. } => offset.as_deref_mut().into_iter().collect(),
            Self::OneSide { angle, .. } | Self::Symmetric { angle } => vec![angle],
            Self::TwoSides { forward, backward } => vec![forward, backward],
        }
    }

    pub fn target(&self) -> Option<&PlaneReference> {
        match self {
            Self::UpTo { target, .. } => Some(target),
            Self::Full
            | Self::OneSide { .. }
            | Self::Symmetric { .. }
            | Self::TwoSides { .. }
            | Self::UpToNext { .. }
            | Self::UpToSurface { .. }
            | Self::UpToBody { .. } => None,
        }
    }

    pub fn surface(&self) -> Option<&FaceAttachment> {
        match self {
            Self::UpToSurface { face, .. } => Some(face),
            Self::Full
            | Self::OneSide { .. }
            | Self::Symmetric { .. }
            | Self::TwoSides { .. }
            | Self::UpTo { .. }
            | Self::UpToNext { .. }
            | Self::UpToBody { .. } => None,
        }
    }

    pub fn body(&self) -> Option<FeatureId> {
        match self {
            Self::UpToBody { body, .. } => Some(*body),
            Self::Full
            | Self::OneSide { .. }
            | Self::Symmetric { .. }
            | Self::TwoSides { .. }
            | Self::UpTo { .. }
            | Self::UpToNext { .. }
            | Self::UpToSurface { .. } => None,
        }
    }

    pub fn turns_up_to(&self) -> bool {
        matches!(
            self,
            Self::UpTo { .. }
                | Self::UpToNext { .. }
                | Self::UpToSurface { .. }
                | Self::UpToBody { .. }
        )
    }

    pub fn reversed_up_to(&self) -> bool {
        matches!(
            self,
            Self::UpTo { reversed: true, .. }
                | Self::UpToNext { reversed: true, .. }
                | Self::UpToSurface { reversed: true, .. }
                | Self::UpToBody { reversed: true, .. }
        )
    }

    #[must_use]
    pub fn flipped_up_to(&self) -> Option<Self> {
        match self {
            Self::UpTo {
                target,
                reversed,
                offset,
            } => Some(Self::UpTo {
                target: target.clone(),
                reversed: !reversed,
                offset: offset.clone(),
            }),
            Self::UpToNext { reversed, offset } => Some(Self::UpToNext {
                reversed: !reversed,
                offset: offset.clone(),
            }),
            Self::UpToSurface {
                face,
                reversed,
                offset,
            } => Some(Self::UpToSurface {
                face: face.clone(),
                reversed: !reversed,
                offset: offset.clone(),
            }),
            Self::UpToBody {
                body,
                reversed,
                offset,
            } => Some(Self::UpToBody {
                body: *body,
                reversed: !reversed,
                offset: offset.clone(),
            }),

            Self::Full | Self::OneSide { .. } | Self::Symmetric { .. } | Self::TwoSides { .. } => {
                None
            }
        }
    }

    pub(crate) fn mirrored(&self) -> Self {
        if let Some(flipped) = self.flipped_up_to() {
            return flipped;
        }
        match self {
            Self::OneSide { angle, reversed } => Self::OneSide {
                angle: angle.clone(),
                reversed: !reversed,
            },
            Self::TwoSides { forward, backward } => Self::TwoSides {
                forward: backward.clone(),
                backward: forward.clone(),
            },
            other => other.clone(),
        }
    }

    fn expressions(&self) -> Vec<&Expression> {
        match self {
            Self::Full => Vec::new(),
            Self::UpTo { offset, .. }
            | Self::UpToNext { offset, .. }
            | Self::UpToSurface { offset, .. }
            | Self::UpToBody { offset, .. } => offset.as_deref().into_iter().collect(),
            Self::OneSide { angle, .. } | Self::Symmetric { angle } => vec![angle],
            Self::TwoSides { forward, backward } => vec![forward, backward],
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum SolidStart {
    Distance(Expression),
    Plane(PlaneReference),
}

impl SolidStart {
    pub fn distance(&self) -> Option<&Expression> {
        match self {
            Self::Distance(distance) => Some(distance),
            Self::Plane(_) => None,
        }
    }

    pub fn target(&self) -> Option<&PlaneReference> {
        match self {
            Self::Plane(target) => Some(target),
            Self::Distance(_) => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Wall {
    pub thickness: Expression,
    pub side: WallSide,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Extrude {
    pub sketch: FeatureId,
    pub regions: RegionChoice,
    pub extent: ExtrudeExtent,
    pub operation: BodyOperation,
    pub start: Option<SolidStart>,
    pub other_bodies: Vec<FeatureId>,
    pub taper: Option<Box<Expression>>,
    pub wall: Option<Box<Wall>>,
    pub direction: Option<Box<AxisReference>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RevolveAxis {
    Sketch(EntityId),
    Model(AxisReference),
}

impl RevolveAxis {
    pub fn line(&self) -> Option<EntityId> {
        match self {
            Self::Sketch(line) => Some(*line),
            Self::Model(_) => None,
        }
    }

    pub fn model(&self) -> Option<&AxisReference> {
        match self {
            Self::Model(axis) => Some(axis),
            Self::Sketch(_) => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AxisSide {
    Left,
    Right,
}

impl AxisSide {
    pub fn other(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
        }
    }

    fn holds(self, signed_distance: f64) -> bool {
        match self {
            Self::Left => signed_distance > 0.0,
            Self::Right => signed_distance < 0.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Revolve {
    pub sketch: FeatureId,
    pub regions: RegionChoice,
    pub axis: RevolveAxis,
    pub extent: RevolveExtent,
    pub operation: BodyOperation,
    pub start: Option<SolidStart>,
    pub other_bodies: Vec<FeatureId>,
    pub side: Option<AxisSide>,
    pub wall: Option<Box<Wall>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SolidFeature {
    Extrude(Extrude),
    Revolve(Revolve),
    Sweep(Sweep),
}

impl SolidFeature {
    pub fn sketch(&self) -> FeatureId {
        match self {
            Self::Extrude(extrude) => extrude.sketch,
            Self::Revolve(revolve) => revolve.sketch,
            Self::Sweep(sweep) => sweep.sketch,
        }
    }

    pub fn regions(&self) -> &RegionChoice {
        match self {
            Self::Extrude(extrude) => &extrude.regions,
            Self::Revolve(revolve) => &revolve.regions,
            Self::Sweep(sweep) => &sweep.regions,
        }
    }

    pub fn operation(&self) -> BodyOperation {
        match self {
            Self::Extrude(extrude) => extrude.operation,
            Self::Revolve(revolve) => revolve.operation,
            Self::Sweep(sweep) => sweep.operation,
        }
    }

    pub fn other_bodies(&self) -> &[FeatureId] {
        match self {
            Self::Extrude(extrude) => &extrude.other_bodies,
            Self::Revolve(revolve) => &revolve.other_bodies,
            Self::Sweep(sweep) => &sweep.other_bodies,
        }
    }

    pub fn other_bodies_mut(&mut self) -> &mut Vec<FeatureId> {
        match self {
            Self::Extrude(extrude) => &mut extrude.other_bodies,
            Self::Revolve(revolve) => &mut revolve.other_bodies,
            Self::Sweep(sweep) => &mut sweep.other_bodies,
        }
    }

    pub fn target_bodies(&self) -> Vec<FeatureId> {
        self.operation()
            .target()
            .into_iter()
            .chain(self.other_bodies().iter().copied())
            .collect()
    }

    pub fn axis(&self) -> Option<&RevolveAxis> {
        match self {
            Self::Extrude(_) | Self::Sweep(_) => None,
            Self::Revolve(revolve) => Some(&revolve.axis),
        }
    }

    pub fn direction(&self) -> Option<&AxisReference> {
        match self {
            Self::Extrude(extrude) => extrude.direction.as_deref(),
            Self::Revolve(_) | Self::Sweep(_) => None,
        }
    }

    pub fn model_axis(&self) -> Option<&AxisReference> {
        self.axis()
            .and_then(RevolveAxis::model)
            .or_else(|| self.direction())
    }

    pub fn axis_line(&self) -> Option<EntityId> {
        self.axis().and_then(RevolveAxis::line)
    }

    pub fn axis_body(&self) -> Option<FeatureId> {
        self.model_axis().and_then(AxisReference::body)
    }

    pub fn axis_datum(&self) -> Option<FeatureId> {
        self.model_axis().and_then(AxisReference::datum)
    }

    pub fn start(&self) -> Option<&SolidStart> {
        match self {
            Self::Extrude(extrude) => extrude.start.as_ref(),
            Self::Revolve(revolve) => revolve.start.as_ref(),
            Self::Sweep(_) => None,
        }
    }

    pub fn wall(&self) -> Option<&Wall> {
        match self {
            Self::Extrude(extrude) => extrude.wall.as_deref(),
            Self::Revolve(revolve) => revolve.wall.as_deref(),
            Self::Sweep(_) => None,
        }
    }

    pub fn taper(&self) -> Option<&Expression> {
        match self {
            Self::Extrude(extrude) => extrude.taper.as_deref(),
            Self::Revolve(_) | Self::Sweep(_) => None,
        }
    }

    fn targets(&self) -> Vec<&PlaneReference> {
        let ends = match self {
            Self::Extrude(extrude) => extrude.extent.targets(),
            Self::Revolve(revolve) => revolve.extent.target().into_iter().collect(),
            Self::Sweep(_) => Vec::new(),
        };
        ends.into_iter()
            .chain(self.start().and_then(SolidStart::target))
            .collect()
    }

    fn surfaces(&self) -> Vec<&FaceAttachment> {
        match self {
            Self::Extrude(extrude) => extrude.extent.surfaces(),
            Self::Revolve(revolve) => revolve.extent.surface().into_iter().collect(),
            Self::Sweep(_) => Vec::new(),
        }
    }

    pub fn end_bodies(&self) -> BTreeSet<FeatureId> {
        let passed = match self {
            Self::Extrude(extrude) => extrude.extent.bodies(),
            Self::Revolve(revolve) => revolve.extent.body().into_iter().collect(),
            Self::Sweep(_) => Vec::new(),
        };
        self.targets()
            .into_iter()
            .filter_map(PlaneReference::body)
            .chain(self.surfaces().into_iter().map(|face| face.body))
            .chain(passed)
            .collect()
    }

    pub fn origin_features(&self) -> BTreeSet<FeatureId> {
        self.targets()
            .into_iter()
            .flat_map(PlaneReference::origin_features)
            .chain(
                self.surfaces()
                    .into_iter()
                    .flat_map(FaceAttachment::origin_features),
            )
            .chain(
                self.model_axis()
                    .into_iter()
                    .flat_map(AxisReference::origin_features),
            )
            .chain(
                self.path()
                    .map(SweepPath::origin_features)
                    .unwrap_or_default(),
            )
            .collect()
    }

    pub fn frames(&self) -> BTreeSet<FeatureId> {
        self.targets()
            .into_iter()
            .filter_map(PlaneReference::frame)
            .chain(self.model_axis().and_then(AxisReference::frame))
            .collect()
    }

    pub fn end_datums(&self) -> BTreeSet<FeatureId> {
        self.targets()
            .into_iter()
            .filter_map(PlaneReference::datum)
            .collect()
    }

    pub fn shape(&self) -> &'static str {
        match self {
            Self::Extrude(_) => "extrusion",
            Self::Revolve(_) => "revolution",
            Self::Sweep(_) => SWEEP_SHAPE,
        }
    }

    pub fn same_kind(&self, other: &Self) -> bool {
        matches!(
            (self, other),
            (Self::Extrude(_), Self::Extrude(_))
                | (Self::Revolve(_), Self::Revolve(_))
                | (Self::Sweep(_), Self::Sweep(_))
        )
    }

    fn expressions(&self) -> Vec<&Expression> {
        match self {
            Self::Extrude(extrude) => {
                let mut expressions = extrude.extent.expressions();

                expressions.extend(self.start().and_then(SolidStart::distance));
                expressions.extend(self.taper());
                expressions.extend(self.wall().map(|wall| &wall.thickness));
                expressions
            }

            Self::Revolve(revolve) => {
                let mut expressions = revolve.extent.expressions();

                expressions.extend(self.start().and_then(SolidStart::distance));
                expressions.extend(self.wall().map(|wall| &wall.thickness));
                expressions
            }

            Self::Sweep(sweep) => sweep.expressions(),
        }
    }

    pub fn heap_size(&self) -> usize {
        let chosen = match self.regions() {
            RegionChoice::All => 0,

            RegionChoice::Chosen(regions) => {
                size_of_val(regions.as_slice())
                    + regions
                        .iter()
                        .map(RegionReference::heap_size)
                        .sum::<usize>()
            }
        };
        let expressions: usize = self
            .expressions()
            .into_iter()
            .map(Expression::heap_size)
            .sum();
        let planes: usize = self
            .targets()
            .into_iter()
            .map(PlaneReference::heap_size)
            .sum::<usize>()
            + self
                .surfaces()
                .into_iter()
                .map(|face| size_of::<FaceAttachment>() + face.face.heap_size())
                .sum::<usize>();
        let axis = match self {
            Self::Extrude(extrude) => extrude
                .direction
                .as_deref()
                .map_or(0, |axis| size_of::<AxisReference>() + axis.heap_size()),
            Self::Revolve(revolve) => match &revolve.axis {
                RevolveAxis::Model(axis) => axis.heap_size(),
                RevolveAxis::Sketch(_) => 0,
            },
            Self::Sweep(sweep) => sweep.path.heap_size(),
        };

        let references = planes + axis;
        chosen + expressions + references + size_of_val(self.other_bodies())
    }

    pub fn parameters(&self) -> BTreeSet<ParameterId> {
        self.expressions()
            .into_iter()
            .flat_map(Expression::parameters)
            .collect()
    }

    pub fn uses_parameter(&self, parameter: ParameterId) -> bool {
        self.expressions()
            .into_iter()
            .any(|expression| expression.uses(parameter))
    }

    pub fn axis_sketch(&self) -> Option<FeatureId> {
        self.model_axis().and_then(AxisReference::sketch)
    }

    pub fn path(&self) -> Option<&SweepPath> {
        match self {
            Self::Sweep(sweep) => Some(&sweep.path),
            Self::Extrude(_) | Self::Revolve(_) => None,
        }
    }

    pub fn path_body(&self) -> Option<FeatureId> {
        self.path().and_then(SweepPath::body)
    }

    pub fn reference_sketches(&self) -> BTreeSet<FeatureId> {
        self.axis_sketch()
            .into_iter()
            .chain(self.path().and_then(SweepPath::sketch))
            .collect()
    }

    pub fn features(&self) -> BTreeSet<FeatureId> {
        std::iter::once(self.sketch())
            .chain(self.target_bodies())
            .chain(self.reference_sketches())
            .chain(self.path_body())
            .chain(self.path().and_then(SweepPath::helix))
            .collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReachedSide {
    Only,
    Forward,
    Backward,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReachedEnd {
    pub side: ReachedSide,
    pub plane: Plane,
}

impl ReachedEnd {
    pub fn level_over(&self, sketch_plane: &Plane) -> Option<f64> {
        tolerance::parallel(self.plane.normal(), sketch_plane.normal())
            .then(|| sketch_plane.signed_distance(self.plane.origin()))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SolidResult {
    pub body: FeatureId,
    pub solid: Solid,
    reached: Vec<ReachedEnd>,
    others: Vec<Arc<FeatureResult>>,
    cuts: Vec<Arc<FeatureResult>>,
    joins: Vec<Arc<FeatureResult>>,
    blended: Option<Arc<BlendRecipe>>,
    shelled: Option<Arc<ShellRecipe>>,
    landing: Option<Arc<LandingInputs>>,
    mesh: OnceLock<Option<DisplayMesh>>,
    bounds: OnceLock<Option<Aabb>>,
    names: OnceLock<NameIndex>,
    mass: OnceLock<Box<Result<ExactMass, MeasureError>>>,
    clipped: OnceLock<Clipped>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Clipped {
    Within(Arc<FeatureResult>),
    Outside,
    Whole,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExactMass {
    pub properties: MassProperties,
    pub accuracy: Accuracy,
}

#[derive(Clone, Debug, PartialEq)]
enum NamedEdges {
    One(EdgeId),
    Many(Vec<EdgeId>),
}

impl NamedEdges {
    fn as_slice(&self) -> &[EdgeId] {
        match self {
            Self::One(id) => std::slice::from_ref(id),
            Self::Many(ids) => ids.as_slice(),
        }
    }

    fn push(&mut self, id: EdgeId) {
        match self {
            Self::One(first) => *self = Self::Many(vec![*first, id]),
            Self::Many(ids) => ids.push(id),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NameIndex {
    faces: BTreeMap<FaceName, Vec<FaceId>>,
    edges: BTreeMap<EdgeName, NamedEdges>,
    vertices: BTreeMap<VertexName, Vec<VertexId>>,
    vertex_names: BTreeMap<VertexId, VertexName>,
}

impl NameIndex {
    pub fn of(solid: &Solid) -> Self {
        let mut faces: BTreeMap<FaceName, Vec<FaceId>> = BTreeMap::new();

        for (id, face) in solid.faces() {
            faces.entry(face.name()).or_default().push(id);
        }

        let mut edges: BTreeMap<EdgeName, NamedEdges> = BTreeMap::new();

        for (id, edge) in solid.edges() {
            edges
                .entry(edge.name())
                .and_modify(|existing| existing.push(id))
                .or_insert(NamedEdges::One(id));
        }

        let vertex_names = vertex_names(solid);
        let mut vertices: BTreeMap<VertexName, Vec<VertexId>> = BTreeMap::new();

        for (id, name) in &vertex_names {
            vertices.entry(*name).or_default().push(*id);
        }
        Self {
            faces,
            edges,
            vertices,
            vertex_names,
        }
    }

    pub fn vertices_named(&self, name: VertexName) -> &[VertexId] {
        self.vertices.get(&name).map_or(&[], Vec::as_slice)
    }

    pub fn vertex_name(&self, vertex: VertexId) -> Option<VertexName> {
        self.vertex_names.get(&vertex).copied()
    }

    pub fn faces_named(&self, name: FaceName) -> &[FaceId] {
        self.faces.get(&name).map_or(&[], Vec::as_slice)
    }

    pub fn edge_named(&self, name: EdgeName) -> Option<EdgeId> {
        self.edges_named(name).first().copied()
    }

    pub fn edges_named(&self, name: EdgeName) -> &[EdgeId] {
        self.edges.get(&name).map_or(&[], NamedEdges::as_slice)
    }
}

impl SolidResult {
    pub fn new(body: FeatureId, solid: Solid) -> Self {
        Self {
            body,
            solid,
            reached: Vec::new(),
            others: Vec::new(),
            cuts: Vec::new(),
            joins: Vec::new(),
            blended: None,
            shelled: None,
            landing: None,
            mesh: OnceLock::new(),
            bounds: OnceLock::new(),
            names: OnceLock::new(),
            mass: OnceLock::new(),
            clipped: OnceLock::new(),
        }
    }

    #[must_use]
    pub fn reaching(mut self, reached: Vec<ReachedEnd>) -> Self {
        self.reached = reached;
        self
    }

    pub fn reached(&self) -> &[ReachedEnd] {
        &self.reached
    }

    pub fn cutting(mut self, tools: impl IntoIterator<Item = Solid>) -> Self {
        let body = self.body;

        self.cuts = tools
            .into_iter()
            .map(|tool| Arc::new(FeatureResult::Solid(SolidResult::new(body, tool))))
            .collect();
        self
    }

    pub fn cuts(&self) -> &[Arc<FeatureResult>] {
        &self.cuts
    }

    pub fn joining(mut self, tools: impl IntoIterator<Item = Solid>) -> Self {
        let body = self.body;

        self.joins = tools
            .into_iter()
            .map(|tool| Arc::new(FeatureResult::Solid(SolidResult::new(body, tool))))
            .collect();
        self
    }

    pub fn joins(&self) -> &[Arc<FeatureResult>] {
        &self.joins
    }

    #[must_use]
    pub fn blending(mut self, recipe: BlendRecipe) -> Self {
        self.blended = Some(Arc::new(recipe));
        self
    }

    pub fn blended(&self) -> Option<&BlendRecipe> {
        self.blended.as_deref()
    }

    #[must_use]
    pub fn shelling(mut self, recipe: ShellRecipe) -> Self {
        self.shelled = Some(Arc::new(recipe));
        self
    }

    pub fn shelled(&self) -> Option<&ShellRecipe> {
        self.shelled.as_deref()
    }

    #[must_use]
    pub(crate) fn landing_on(mut self, feature: &Feature, inputs: &Inputs<'_>) -> Self {
        if Lander::of(&feature.kind).is_some() {
            self.landing = Some(Arc::new(LandingInputs::of(feature, inputs)));
        }
        self
    }

    pub(crate) fn landing(&self) -> Option<&LandingInputs> {
        self.landing.as_deref()
    }

    pub(crate) fn take_shelled(&mut self) -> Option<Arc<ShellRecipe>> {
        self.shelled.take()
    }

    pub(crate) fn take_landing(&mut self) -> Option<Arc<LandingInputs>> {
        self.landing.take()
    }

    pub fn with_others(mut self, others: impl IntoIterator<Item = SolidResult>) -> Self {
        self.others = others
            .into_iter()
            .map(|other| Arc::new(FeatureResult::Solid(other)))
            .collect();
        self
    }

    pub fn others(&self) -> &[Arc<FeatureResult>] {
        &self.others
    }

    pub(crate) fn same_shapes(&self, other: &Self) -> bool {
        self.body == other.body
            && self.solid == other.solid
            && same_parts(&self.others, &other.others)
            && same_parts(&self.cuts, &other.cuts)
            && same_parts(&self.joins, &other.joins)
            && self.blended == other.blended
            && self.shelled == other.shelled
            && same_landing(self.landing.as_deref(), other.landing.as_deref())
    }

    pub fn names(&self) -> &NameIndex {
        self.names.get_or_init(|| NameIndex::of(&self.solid))
    }

    pub fn edge_reference(&self, edge: EdgeId) -> Option<EdgeReference> {
        let names = self.names();
        EdgeReference::capture_with_vertices(&self.solid, edge, |vertex| {
            names
                .vertex_name(vertex)
                .unwrap_or_else(|| VertexName::of_faces([]))
        })
    }

    pub fn bounding_box(&self) -> Option<Aabb> {
        *self.bounds.get_or_init(|| self.solid.bounding_box())
    }

    pub fn mesh(&self) -> Option<&Mesh> {
        self.display_mesh().map(DisplayMesh::mesh)
    }

    pub fn exact_mass(&self) -> Result<ExactMass, MeasureError> {
        if let Some(found) = self.mass.get() {
            return **found;
        }

        let tolerance = self.solid.tolerance_for(&MeshQuality::SMOOTH);
        let found = mass_properties_tessellating(&self.solid, &tolerance).map(|mass| ExactMass {
            properties: mass.properties,
            accuracy: if mass.meshed_faces.is_empty() {
                Accuracy::Exact
            } else {
                Accuracy::Approximate
            },
        });

        if !matches!(found, Err(MeasureError::Cancelled(_))) {
            let _ = self.mass.set(Box::new(found));
        }
        found
    }

    pub fn clipped(&self) -> Option<&Clipped> {
        self.clipped.get()
    }

    pub fn clip_within(&self, body: &Solid) -> Option<&Clipped> {
        if let Some(found) = self.clipped.get() {
            return Some(found);
        }

        let met = panic::catch_unwind(AssertUnwindSafe(|| {
            boolean(&self.solid, body, BooleanOperation::Intersection)
        }));
        let clipped = match met {
            Ok(Ok(within)) => Clipped::Within(Arc::new(FeatureResult::Solid(SolidResult::new(
                self.body, within,
            )))),
            Ok(Err(BooleanError::Empty)) => Clipped::Outside,
            Ok(Err(BooleanError::Cancelled(_))) => return None,

            Ok(Err(error)) => {
                log::warn!("a cutting tool could not be clipped to its body: {error}");
                Clipped::Whole
            }

            Err(_) => {
                log::warn!("clipping a cutting tool to its body panicked");
                Clipped::Whole
            }
        };
        Some(self.clipped.get_or_init(|| clipped))
    }

    pub fn is_mass_known(&self) -> bool {
        self.mass.get().is_some()
    }

    pub(crate) fn display_mesh(&self) -> Option<&DisplayMesh> {
        self.mesh.get().and_then(Option::as_ref)
    }

    pub fn is_meshed(&self) -> bool {
        self.mesh.get().is_some()
    }

    pub fn mesh_failed(&self) -> bool {
        matches!(self.mesh.get(), Some(None))
    }

    pub(crate) fn tessellate(&self, name: &str, quality: &MeshQuality, earlier: Option<&Self>) {
        if self.is_meshed() {
            return;
        }

        let earlier = earlier.and_then(|earlier| {
            Some(MeshedSolid {
                solid: &earlier.solid,
                mesh: earlier.display_mesh()?,
            })
        });
        let tessellated = panic::catch_unwind(AssertUnwindSafe(|| {
            self.bounding_box();
            self.solid.display_mesh_reusing(quality, earlier)
        }));
        let mesh = match tessellated {
            Ok(Ok(mesh)) => Some(mesh),
            Ok(Err(TessellationError::Cancelled(_))) => return,

            Ok(Err(error)) => {
                log::warn!("the body of {name} could not be meshed: {error}");
                None
            }

            Err(_) => {
                log::error!("meshing the body of {name} panicked");
                None
            }
        };
        let _ = self.mesh.set(mesh);
    }
}

pub fn body_parts(result: &Arc<FeatureResult>) -> impl Iterator<Item = &Arc<FeatureResult>> {
    std::iter::once(result).chain(result.solid().map_or(&[][..], SolidResult::others))
}

pub fn body_part(result: &Arc<FeatureResult>, body: FeatureId) -> Option<&Arc<FeatureResult>> {
    body_parts(result).find(|part| part.solid().is_some_and(|solid| solid.body == body))
}

pub(crate) fn profile_curves(sketch: &Sketch) -> Vec<ProfileCurve> {
    sketch
        .entities()
        .filter(|(id, _)| !sketch.is_construction(*id))
        .filter_map(|(id, _)| profile_curve(sketch, id))
        .chain(lettering::text_curves(sketch))
        .chain(gear_curves::gear_curves(sketch))
        .collect()
}

pub fn profile_curve(sketch: &Sketch, id: EntityId) -> Option<ProfileCurve> {
    let raw = id.raw();
    match sketch.entity(id)? {
        Entity::Point(_) => None,
        Entity::Line { .. } => sketch
            .line_endpoints(id)
            .map(|(start, end)| ProfileCurve::line(raw, start, end)),
        Entity::Circle { .. } => sketch
            .circle(id)
            .map(|(center, radius)| ProfileCurve::circle(raw, center, radius)),
        Entity::Arc { center, start, end } => Some(ProfileCurve::arc(
            raw,
            sketch.point(*center)?,
            sketch.point(*start)?,
            sketch.point(*end)?,
        )),
        Entity::Spline { .. } => sketch.spline(id).map(|spline| match spline.weights() {
            Some(weights) => ProfileCurve::rational_spline(
                raw,
                spline.degree(),
                spline.knots().to_vec(),
                spline.control_points().to_vec(),
                weights.to_vec(),
            ),
            None => ProfileCurve::spline(
                raw,
                spline.degree(),
                spline.knots().to_vec(),
                spline.control_points().to_vec(),
            ),
        }),
        Entity::Ellipse { .. } => sketch.ellipse(id).map(|ellipse| {
            ProfileCurve::ellipse(raw, ellipse.center, ellipse.major, ellipse.minor_radius)
        }),

        Entity::EllipticalArc { start, end, .. } => {
            let ellipse = sketch.ellipse(id)?;
            Some(ProfileCurve::elliptical_arc(
                raw,
                ellipse.center,
                ellipse.major,
                ellipse.minor_radius,
                (sketch.point(*start)?, sketch.point(*end)?),
            ))
        }
    }
}

pub fn sketch_regions(sketch: &Sketch) -> Result<Vec<Region>, ProfileError> {
    Ok(Profile::new(&profile_curves(sketch))?.regions().to_vec())
}

#[derive(Clone, Debug, PartialEq)]
pub struct SketchRegion {
    pub region: Region,
    pub mesh: Option<RegionMesh>,
    pub even_depth: bool,
    pub within: RegionKey,
}

impl SketchRegion {
    pub fn reference(&self) -> RegionReference {
        let anchor = self
            .mesh
            .as_ref()
            .and_then(RegionMesh::anchor)
            .or_else(|| self.region.anchor());
        RegionReference::capture(&self.region, anchor)
    }
}

fn display_tolerance(profile: &Profile) -> SamplingTolerance {
    let extent = profile
        .regions()
        .iter()
        .filter_map(Region::bounds)
        .reduce(Aabb2::union)
        .map_or(1.0, |bounds| bounds.size().length());
    SamplingTolerance::for_extent(extent)
}

pub(crate) fn display_regions(profile: &Profile) -> Result<Vec<SketchRegion>, ProfileError> {
    let tolerance = display_tolerance(profile);
    Ok(profile
        .regions()
        .iter()
        .map(|region| SketchRegion {
            mesh: region.triangulate(&tolerance),
            even_depth: region.depth() % 2 == 0,
            within: region.key(),
            region: region.clone(),
        })
        .collect())
}

pub(crate) fn display_pieces(
    plain: &Profile,
    cut: &CutProfile,
) -> Result<Vec<SketchRegion>, ProfileError> {
    let tolerance = display_tolerance(plain);
    Ok(cut
        .offered()
        .map(|(region, within)| SketchRegion {
            mesh: region.triangulate(&tolerance),
            even_depth: plain
                .region(within)
                .is_some_and(|holder| holder.depth() % 2 == 0),
            within,
            region: region.clone(),
        })
        .collect())
}

pub(crate) struct Context<'a> {
    pub(crate) feature: &'a Feature,
    pub(crate) sketch_name: String,
    sketch_id: FeatureId,
    sketch: &'a Sketch,
}

impl<'a> Context<'a> {
    pub(crate) fn of_sketch(
        feature: &'a Feature,
        sketch_name: String,
        sketch_id: FeatureId,
        sketch: &'a Sketch,
    ) -> Self {
        Self {
            feature,
            sketch_name,
            sketch_id,
            sketch,
        }
    }

    pub(crate) fn error(&self, cause: impl Into<Cause>) -> Failure {
        Failure::from(FeatureError::new(cause).fixing(self.own()))
    }

    pub(crate) fn error_in_sketch(&self, cause: impl Into<Cause>) -> Failure {
        Failure::from(FeatureError::new(cause).fixing(self.in_sketch()))
    }

    pub(crate) fn own(&self) -> FixTarget {
        FixTarget::Feature(self.feature.id())
    }

    pub(crate) fn value(
        &self,
        expression: &Expression,
        dimension: Dimension,
        what: &str,
        parameters: &ParameterValues,
    ) -> Result<f64, Failure> {
        evaluate_value(self, expression, dimension, what, parameters)
    }

    pub(crate) fn in_sketch(&self) -> FixTarget {
        FixTarget::Feature(self.sketch_id)
    }

    pub(crate) fn no_regions(&self) -> Failure {
        Failure::Waiting(MissingInput::Regions {
            sketch: self.sketch_id,
        })
    }

    fn curves(&self, entities: &[u64]) -> String {
        let labels: Vec<String> = entities
            .iter()
            .map(|raw| match *raw {
                REVOLUTION_AXIS_ENTITY => "the revolution axis".to_owned(),
                raw => self.sketch.entity_label(EntityId::from_raw(raw)),
            })
            .collect();
        crate::document::list_names(&labels)
    }
}

fn same_parts(own: &[Arc<FeatureResult>], theirs: &[Arc<FeatureResult>]) -> bool {
    own.len() == theirs.len()
        && own
            .iter()
            .zip(theirs)
            .all(|(own, theirs)| match (own.solid(), theirs.solid()) {
                (Some(own), Some(theirs)) => own.body == theirs.body && own.solid == theirs.solid,
                _ => false,
            })
}

fn same_landing(own: Option<&LandingInputs>, theirs: Option<&LandingInputs>) -> bool {
    match (own, theirs) {
        (Some(own), Some(theirs)) => own == theirs,
        (None, _) | (_, None) => true,
    }
}

pub(crate) fn evaluate(
    feature: &Feature,
    solid: &SolidFeature,
    inputs: &Inputs<'_>,
    cancel: &CancelToken,
) -> Result<FeatureResult, Failure> {
    let Profiled {
        context,
        sketch,
        regions,
        cutters,
    } = profiled(feature, solid, inputs)?;

    if cancel.is_cancelled() {
        return Err(Failure::Cancelled);
    }

    let started = started_plane(&context, inputs, solid, sketch.geometry.plane())?;
    let mut reached = Vec::new();
    let mut lands_per_copy = true;

    let tool = match solid {
        SolidFeature::Extrude(definition) => {
            let built = extruded(&context, inputs, definition, started, &regions, None)?;

            reached = built.reached;
            Ok(Stopping {
                context: &context,
                inputs,
                operation: solid.operation(),
                plane: &started,
                regions: &regions,
                landing: None,
            }
            .assembled(built.parts)?)
        }

        SolidFeature::Revolve(definition) => {
            let turned = turned(
                &context,
                inputs,
                definition,
                Turning {
                    sketch,
                    cutters,
                    regions: &regions,
                },
                started,
                None,
            )?;

            lands_per_copy = turned.stopped;
            Ok(turned.tool)
        }

        SolidFeature::Sweep(definition) => {
            Ok(swept(&context, inputs, (&started, &regions), definition)?)
        }
    }
    .map_err(|error| sweep_failure(&context, solid.shape(), &error))?;

    if cancel.is_cancelled() {
        return Err(Failure::Cancelled);
    }

    let other_bodies = solid.other_bodies();
    let operation = solid.operation();
    let (body, solid, cut) = match operation {
        BodyOperation::NewBody => (feature.id(), tool, None),

        operation @ (BodyOperation::Add(body)
        | BodyOperation::Remove(body)
        | BodyOperation::Intersect(body)) => {
            let current = inputs.body(body).ok_or_else(|| inputs.missing_body(body))?;
            let kernel_operation = match operation {
                BodyOperation::Remove(_) => BooleanOperation::Difference,
                BodyOperation::Intersect(_) => BooleanOperation::Intersection,
                BodyOperation::NewBody | BodyOperation::Add(_) => BooleanOperation::Union,
            };

            let combined = boolean(current, &tool, kernel_operation).map_err(|error| {
                boolean_failure(&context, inputs, [current, &tool], body, operation, &error)
            })?;
            (body, combined, Some(tool))
        }
    };
    let mut distinct = Vec::new();

    for other in other_bodies {
        if *other != body && !distinct.contains(other) {
            distinct.push(*other);
        }
    }

    let (cut, joined) = match operation {
        BodyOperation::Remove(_) => (cut, None),
        BodyOperation::Add(_) => (None, cut),
        BodyOperation::NewBody | BodyOperation::Intersect(_) => (None, None),
    };
    let others = match (&cut, distinct.as_slice()) {
        (Some(tool), others) => cut_others(&context, inputs, tool, others, cancel)?,
        (None, []) => Vec::new(),

        (None, [_, ..]) => {
            return Err(context.error(SolidCause::OnlyRemovalCutsSeveral));
        }
    };

    if operation == BodyOperation::NewBody && feature.separates_pieces() {
        let mut pieces = body_pieces::separated(feature, &solid)?
            .into_iter()
            .map(|(piece, lump)| SolidResult::new(piece, lump));

        if let Some(first) = pieces.next() {
            return Ok(FeatureResult::Solid(
                first.reaching(reached).with_others(pieces),
            ));
        }
    }

    let result = SolidResult::new(body, solid)
        .reaching(reached)
        .with_others(others)
        .cutting(cut)
        .joining(joined);
    Ok(FeatureResult::Solid(if lands_per_copy {
        result.landing_on(feature, inputs)
    } else {
        result
    }))
}

struct Profiled<'a> {
    context: Context<'a>,
    sketch: &'a SketchResult,
    regions: Vec<Region>,
    cutters: &'a [ProfileCurve],
}

fn profiled<'a>(
    feature: &'a Feature,
    solid: &SolidFeature,
    inputs: &Inputs<'a>,
) -> Result<Profiled<'a>, Failure> {
    let sketch_id = solid.sketch();
    let sketch_name = inputs.document.body_label(sketch_id).unwrap_or_default();
    let Some(FeatureResult::Sketch(sketch)) = inputs.features.get(&sketch_id).map(AsRef::as_ref)
    else {
        return Err(Failure::from(
            FeatureError::new(Upstream::NoShape { name: sketch_name })
                .fixing(FixTarget::Feature(sketch_id)),
        ));
    };

    let context = Context {
        feature,
        sketch_name,
        sketch_id,
        sketch: &sketch.geometry,
    };
    let Chosen { regions, cutters } = match solid.wall() {
        Some(wall) => Chosen {
            regions: walled_regions(&context, &sketch.geometry, wall, inputs.parameters)?,
            cutters: &[],
        },
        None => chosen_regions(&context, sketch, solid.regions())?,
    };
    Ok(Profiled {
        context,
        sketch,
        regions,
        cutters,
    })
}

struct Part {
    tool: Solid,
    stop: Option<StopAt>,
}

struct Extruded {
    parts: Vec<Part>,
    reached: Vec<ReachedEnd>,
}

fn extruded(
    context: &Context<'_>,
    inputs: &Inputs<'_>,
    definition: &Extrude,
    started: Plane,
    regions: &[Region],
    landing: Option<&Landing<'_>>,
) -> Result<Extruded, Failure> {
    let raw = context.feature.id().raw();
    let along = match definition.direction.as_deref() {
        Some(reference) => Some(extrusion_direction(
            context,
            context.feature,
            inputs,
            &started,
            reference,
        )?),
        None => None,
    };
    let (plane, along, extent) = match landing {
        Some(landing) => (
            landing.plane(&started),
            along.map(|direction| landing.direction(direction)),
            if landing.mirrored() {
                definition.extent.mirrored()
            } else {
                definition.extent.clone()
            },
        ),
        None => (started, along, definition.extent.clone()),
    };

    let ends = Ends {
        context,
        inputs,
        operation: definition.operation,
        other_bodies: &definition.other_bodies,
        plane,
        regions,
        stops: RefCell::new(Vec::new()),
        reached: RefCell::new(Vec::new()),
        along,
        landing,
    };
    let built = ends.extent(&extent)?;
    let reached = ends.reached.take();
    let taper = match definition.taper.as_deref() {
        Some(angle) => taper_angle(context, angle, inputs.parameters)?,
        None => 0.0,
    };

    if taper != 0.0
        && let Some(stop) = built.stops.iter().find(|stop| stop.shift.is_some())
    {
        return Err(context.error(match stop.kind {
            StopKind::Meets => SolidCause::StopOffsetTapered {
                sketch: context.sketch_name.clone(),
            },
            StopKind::Leaves { .. } => SolidCause::PassOffsetTapered {
                body: feature_name(inputs, stop.body),
            },
        }));
    }

    let build = |extent: LinearExtent| {
        match along {
            Some(direction) => {
                extrude_tapered_along(&plane, regions, extent, taper, direction, raw)
            }

            None => extrude_tapered(&plane, regions, extent, taper, raw),
        }
        .map_err(|error| sweep_failure(context, "extrusion", &error))
    };
    let stop_of = |reversed: bool| built.stops.iter().find(|stop| stop.reversed == reversed);

    let parts = match built.halves {
        Some([forward, backward]) => vec![
            Part {
                tool: build(forward)?,
                stop: stop_of(false).copied(),
            },
            Part {
                tool: build(backward)?,
                stop: stop_of(true).copied(),
            },
        ],
        None => vec![Part {
            tool: build(built.extent)?,
            stop: built.stops.first().copied(),
        }],
    };
    Ok(Extruded { parts, reached })
}

pub(crate) fn land_extruded(
    feature: &Feature,
    solid: &SolidFeature,
    definition: &Extrude,
    inputs: &Inputs<'_>,
    landing: &Landing<'_>,
) -> Result<Landed, Failure> {
    let Profiled {
        context, regions, ..
    } = profiled(feature, solid, inputs)?;
    let started = started_plane(&context, inputs, solid, context.sketch.plane())?;

    let built = extruded(
        &context,
        inputs,
        definition,
        started,
        &regions,
        Some(landing),
    )?;
    let landed_plane = landing.plane(&started);

    let tool = Stopping {
        context: &context,
        inputs,
        operation: definition.operation,
        plane: &landed_plane,
        regions: &regions,
        landing: Some(landing),
    }
    .assembled(built.parts)?;
    landed(&context, inputs, landing, definition.operation, &tool)
}

pub(crate) fn land_turned(
    feature: &Feature,
    solid: &SolidFeature,
    definition: &Revolve,
    inputs: &Inputs<'_>,
    landing: &Landing<'_>,
) -> Result<Landed, Failure> {
    let Profiled {
        context,
        sketch,
        regions,
        cutters,
    } = profiled(feature, solid, inputs)?;

    let started = started_plane(&context, inputs, solid, sketch.geometry.plane())?;

    let tool = turned(
        &context,
        inputs,
        definition,
        Turning {
            sketch,
            cutters,
            regions: &regions,
        },
        started,
        Some(landing),
    )?;
    landed(&context, inputs, landing, definition.operation, &tool.tool)
}

fn landed(
    context: &Context<'_>,
    inputs: &Inputs<'_>,
    landing: &Landing<'_>,
    operation: BodyOperation,
    tool: &Solid,
) -> Result<Landed, Failure> {
    let tool = landing.named(tool)?;
    let body = boolean(landing.standing, &tool, landing.operation).map_err(|error| {
        boolean_failure(
            context,
            inputs,
            [landing.standing, &tool],
            landing.body,
            operation,
            &error,
        )
    })?;
    Ok(Landed {
        body,
        tools: vec![tool],
    })
}

fn started_plane(
    context: &Context<'_>,
    inputs: &Inputs<'_>,
    solid: &SolidFeature,
    plane: Plane,
) -> Result<Plane, Failure> {
    match solid.start() {
        Some(start) => start_plane(context, inputs, solid.shape(), plane, start),
        None => Ok(plane),
    }
}

struct Turned {
    tool: Solid,
    stopped: bool,
}

struct Turning<'a> {
    sketch: &'a SketchResult,
    cutters: &'a [ProfileCurve],
    regions: &'a [Region],
}

fn turned(
    context: &Context<'_>,
    inputs: &Inputs<'_>,
    definition: &Revolve,
    profile: Turning<'_>,
    started: Plane,
    landing: Option<&Landing<'_>>,
) -> Result<Turned, Failure> {
    let axis = match &definition.axis {
        RevolveAxis::Sketch(line) => revolution_axis(context, *line)?,
        RevolveAxis::Model(reference) => model_axis(
            context,
            context.feature,
            inputs,
            &profile.sketch.geometry.plane(),
            reference,
        )?,
    };
    let kept;

    let regions: &[Region] = match (definition.side, &definition.wall) {
        (Some(_), Some(_)) => return Err(context.error(SolidCause::WallWithSide)),

        (Some(side), None) => {
            kept = one_side(
                context,
                profile.sketch,
                profile.cutters,
                profile.regions,
                axis,
                side,
            )?;
            &kept
        }

        (None, _) => profile.regions,
    };
    let (plane, extent) = match landing {
        Some(landing) if landing.mirrored() => {
            (landing.plane(&started), definition.extent.mirrored())
        }

        Some(landing) => (landing.plane(&started), definition.extent.clone()),
        None => (started, definition.extent.clone()),
    };

    let turn = Turn {
        context,
        inputs,
        plane: &plane,
        axis,
        regions,
        landing,
    };
    let (angles, stop) = turn.extent(&extent, definition.operation)?;
    let tool = revolve(&plane, regions, axis, angles, context.feature.id().raw())
        .map_err(|error| sweep_failure(context, "revolution", &error))?;

    let Some(stop) = stop else {
        return Ok(Turned {
            tool,
            stopped: false,
        });
    };
    let tool = Stopping {
        context,
        inputs,
        operation: definition.operation,
        plane: &plane,
        regions,
        landing,
    }
    .trim_turning(tool, stop)?;
    Ok(Turned {
        tool,
        stopped: true,
    })
}

fn cut_others(
    context: &Context<'_>,
    inputs: &Inputs<'_>,
    tool: &Solid,
    others: &[FeatureId],
    cancel: &CancelToken,
) -> Result<Vec<SolidResult>, Failure> {
    let operation = BodyOperation::Remove(context.feature.id());
    others
        .iter()
        .map(|other| {
            if cancel.is_cancelled() {
                return Err(Failure::Cancelled);
            }

            let current = inputs
                .body(*other)
                .ok_or_else(|| inputs.missing_body(*other))?;
            let cut = boolean(current, tool, BooleanOperation::Difference).map_err(|error| {
                boolean_failure(
                    context,
                    inputs,
                    [current, tool],
                    *other,
                    operation.with_target(*other),
                    &error,
                )
            })?;
            Ok(SolidResult::new(*other, cut))
        })
        .collect()
}

fn resolve_target(
    context: &Context<'_>,
    inputs: &Inputs<'_>,
    target: &PlaneReference,
    purpose: TargetFor,
) -> Result<Plane, Failure> {
    let PlaneReference::Face(attachment) = target else {
        return Resolver {
            feature: context.feature,
            inputs,
        }
        .plane(target);
    };
    let body = feature_name(inputs, attachment.body);
    let solid = inputs
        .body(attachment.body)
        .ok_or_else(|| inputs.missing_body(attachment.body))?;
    attachment.resolve(solid).map_err(|error| {
        context.error(SolidCause::Target {
            error,
            body,
            target: purpose,
        })
    })
}

fn start_plane(
    context: &Context<'_>,
    inputs: &Inputs<'_>,
    shape: &'static str,
    plane: Plane,
    start: &SolidStart,
) -> Result<Plane, Failure> {
    match start {
        SolidStart::Distance(offset) => offset_plane(context, plane, offset, inputs.parameters),

        SolidStart::Plane(target) => {
            let found = resolve_target(context, inputs, target, TargetFor::Start { shape })?;

            if !tolerance::parallel(found.normal(), plane.normal()) {
                return Err(context.error(SolidCause::StartNotParallel {
                    plane: capitalized(&describe_plane(inputs.document, target)),
                    sketch: context.sketch_name.clone(),
                    shape,
                }));
            }

            let distance = plane.signed_distance(found.origin());

            within_reach(context, distance.abs(), "start offset")?;
            Plane::from_frame(
                plane.origin() + plane.normal() * distance,
                plane.normal(),
                plane.x_axis(),
            )
            .ok_or_else(|| {
                context.error(SolidCause::StartUnplaceable {
                    shape,
                    sketch: context.sketch_name.clone(),
                })
            })
        }
    }
}

pub fn displayed_start_offset(
    evaluation: &Evaluation,
    user: FeatureId,
    sketch_plane: &Plane,
    target: &PlaneReference,
) -> Option<f64> {
    let found = displayed_plane(evaluation, user, target)?;
    tolerance::parallel(found.normal(), sketch_plane.normal())
        .then(|| sketch_plane.signed_distance(found.origin()))
}

fn offset_plane(
    context: &Context<'_>,
    plane: Plane,
    offset: &Expression,
    parameters: &ParameterValues,
) -> Result<Plane, Failure> {
    const WHAT: &str = "start offset";

    let distance = evaluate_value(context, offset, Dimension::LENGTH, WHAT, parameters)?;

    within_reach(context, distance.abs(), WHAT)?;
    Plane::from_frame(
        plane.origin() + plane.normal() * distance,
        plane.normal(),
        plane.x_axis(),
    )
    .ok_or_else(|| {
        context.error(SolidCause::OffsetUnapplicable {
            sketch: context.sketch_name.clone(),
        })
    })
}

struct Chosen<'a> {
    regions: Vec<Region>,
    cutters: &'a [ProfileCurve],
}

fn chosen_regions<'a>(
    context: &Context<'_>,
    sketch: &'a SketchResult,
    choice: &RegionChoice,
) -> Result<Chosen<'a>, Failure> {
    let failure = |error: ProfileError| profile_failure(context, &error);
    let references = match choice {
        RegionChoice::All => {
            return Ok(Chosen {
                regions: sketch
                    .profile()
                    .and_then(|profile| profile.select(&Selection::EvenDepth))
                    .map_err(failure)?,
                cutters: &[],
            });
        }

        RegionChoice::Chosen(references) => references,
    };
    let chosen = sketch
        .resolve_choice(references)
        .map_err(|error| choice_failure(context, error))?;
    Ok(Chosen {
        regions: chosen.regions().map_err(failure)?,
        cutters: chosen.cutters,
    })
}

pub(crate) fn choice_failure(context: &Context<'_>, error: ChoiceError) -> Failure {
    match error {
        ChoiceError::Profile(error) => profile_failure(context, &error),
        ChoiceError::EdgesGone => context.error(SolidCause::RegionEdgesGone {
            sketch: context.sketch_name.clone(),
        }),
    }
}

fn walled_regions(
    context: &Context<'_>,
    sketch: &Sketch,
    wall: &Wall,
    parameters: &ParameterValues,
) -> Result<Vec<Region>, Failure> {
    const WHAT: &str = "wall thickness";

    let thickness = evaluate_value(
        context,
        &wall.thickness,
        Dimension::LENGTH,
        WHAT,
        parameters,
    )
    .and_then(|value| positive(context, value, WHAT))
    .and_then(|value| within_reach(context, value, WHAT))?;
    wall_regions(&profile_curves(sketch), thickness, wall.side)
        .map_err(|error| wall_failure(context, &error))
}

fn taper_angle(
    context: &Context<'_>,
    angle: &Expression,
    parameters: &ParameterValues,
) -> Result<f64, Failure> {
    let degrees = evaluate_value(context, angle, Dimension::ANGLE, "taper angle", parameters)?;

    if degrees.abs() >= MAX_TAPER_DEGREES {
        return Err(steep_taper(context));
    }
    Ok(degrees.to_radians())
}

fn steep_taper(context: &Context<'_>) -> Failure {
    context.error(SolidCause::SteepTaper {
        feature: context.feature.name.clone(),
    })
}

fn wall_failure(context: &Context<'_>, error: &WallError) -> Failure {
    let sketch = context.sketch_name.clone();
    let feature = context.feature.name.clone();
    let curves = context.curves(&error.entities());
    match error {
        WallError::Cancelled(_) => Failure::Cancelled,
        WallError::Curve(error) => profile_failure(context, error),
        WallError::NoCurves => context.error_in_sketch(SolidCause::WallNoCurves { sketch }),
        WallError::NonFinite | WallError::NotPositive => context.error(SolidCause::WallNotPositive),
        WallError::BeyondMaximum => context.error(SolidCause::WallTooBig),

        WallError::Branches { .. } => {
            context.error_in_sketch(SolidCause::WallBranches { sketch, curves })
        }

        WallError::Folds { .. } => {
            context.error_in_sketch(SolidCause::WallFolds { sketch, curves })
        }

        WallError::TooThick { .. } => context.error(SolidCause::WallTooThick {
            feature,
            sketch,
            curves,
        }),
        WallError::Apart { .. } => context.error(SolidCause::WallApart {
            feature,
            sketch,
            curves,
        }),
        WallError::CrossesItself => context.error(SolidCause::WallCrosses { feature, sketch }),

        WallError::Geometry(_) => {
            log::warn!("{feature} could not be built: {error}");
            context.error(SolidCause::WallUnbuilt { sketch })
        }
    }
}

const MAX_NAMED_GAPS: usize = 2;

fn open_gaps(context: &Context<'_>, open_ends: &[OpenEnd]) -> (Vec<Gap>, usize) {
    let mut gaps: Vec<(u64, u64, f64)> = open_ends
        .iter()
        .filter_map(|end| {
            let near = end.nearest?;
            Some((
                end.entity.min(near.entity),
                end.entity.max(near.entity),
                near.gap,
            ))
        })
        .collect();

    gaps.sort_by(|a, b| a.2.total_cmp(&b.2).then(a.0.cmp(&b.0)).then(a.1.cmp(&b.1)));
    gaps.dedup_by(|a, b| (a.0, a.1) == (b.0, b.1));

    let named = gaps
        .iter()
        .take(MAX_NAMED_GAPS)
        .map(|(first, second, gap)| Gap {
            first: context.curves(&[*first]),
            second: context.curves(&[*second]),
            distance: *gap,
        })
        .collect();
    (named, gaps.len().saturating_sub(MAX_NAMED_GAPS))
}

pub(crate) fn profile_failure(context: &Context<'_>, error: &ProfileError) -> Failure {
    let sketch = context.sketch_name.clone();
    match error {
        ProfileError::Cancelled(_) => Failure::Cancelled,

        ProfileError::NoClosedProfile { open_ends } => {
            let (gaps, unnamed) = open_gaps(context, open_ends);
            context.error_in_sketch(SolidCause::NoClosedShape {
                sketch,
                gaps,
                unnamed,
            })
        }

        ProfileError::EmptySelection => context.no_regions(),
        ProfileError::MissingRegion(_) => context.error(SolidCause::RegionGone { sketch }),

        ProfileError::AmbiguousRegion { candidates, .. } => {
            context.error(SolidCause::RegionAmbiguous {
                sketch,
                candidates: candidates.len(),
            })
        }

        ProfileError::Unresolved { entities } if entities.is_empty() => {
            context.error_in_sketch(SolidCause::CurvesUndivided { sketch })
        }

        ProfileError::DuplicateEntity { .. }
        | ProfileError::Degenerate { .. }
        | ProfileError::InvalidCurve { .. }
        | ProfileError::SelfOverlap { .. }
        | ProfileError::Overlap { .. }
        | ProfileError::TooIntricate { .. }
        | ProfileError::Unresolved { .. } => {
            let entities = error.entities();
            let problem = match error {
                ProfileError::Degenerate { .. } => CurveProblem::NoLength,
                ProfileError::InvalidCurve {
                    error: GeometryError::BeyondMaximum(_),
                    ..
                } => CurveProblem::BeyondModel,
                ProfileError::SelfOverlap { .. } => CurveProblem::DoublesBack,
                ProfileError::Overlap { .. } => CurveProblem::Alongside,
                ProfileError::TooIntricate { .. } => CurveProblem::TooCrossed,
                ProfileError::Unresolved { .. } => CurveProblem::Undivided,
                _ => CurveProblem::Unusable,
            };
            context.error_in_sketch(SolidCause::CurvesProblem {
                sketch,
                curves: context.curves(&entities),
                problem,
                several: entities.len() > 1,
            })
        }
    }
}

pub(crate) fn sweep_failure(context: &Context<'_>, shape: &str, error: &SweepError) -> Failure {
    let sketch = context.sketch_name.clone();
    let shape = shape.to_owned();
    match error {
        SweepError::Cancelled(_) => Failure::Cancelled,
        SweepError::NoRegions => context.no_regions(),

        SweepError::NonFinite | SweepError::ZeroLength => {
            context.error(SolidCause::NoLength { shape })
        }

        SweepError::TooLong => context.error(SolidCause::TooLong { shape }),
        SweepError::ZeroAngle => context.error(SolidCause::NoAngle),
        SweepError::BeyondFullTurn => context.error(SolidCause::TurnsTwice),

        SweepError::DirectionAlongSketch => {
            context.error(SolidCause::DirectionAlongSketch { shape, sketch })
        }

        SweepError::EndAlongDirection => context.error(SolidCause::EndAlongDirection),
        SweepError::EndsCross => context.error(SolidCause::EndsCross { sketch }),
        SweepError::DegenerateAxis => context.error(SolidCause::AxisWithoutDirection),

        SweepError::BothSidesOfAxis { left, right } => {
            let apart = if right.len() <= left.len() {
                right
            } else {
                left
            };
            context.error(SolidCause::BothSides {
                sketch,
                curves: context.curves(apart),
                several: apart.len() != 1,
            })
        }

        SweepError::CrossesAxis { .. } => context.error(SolidCause::CrossesAxis {
            sketch,
            curves: context.curves(&error.entities()),
        }),
        SweepError::OnAxis => context.error(SolidCause::OnAxis { sketch }),

        SweepError::Invalid { entities, .. } if !entities.is_empty() => {
            log::warn!("{} could not be built: {error}", context.feature.name);
            context.error_in_sketch(SolidCause::RegionUnbuilt {
                shape,
                sketch,
                curves: context.curves(entities),
                several: entities.len() > 1,
            })
        }

        SweepError::TaperTooSteep => steep_taper(context),

        SweepError::TaperedUnsupportedCurve { entities } => {
            context.error_in_sketch(SolidCause::TaperUnsupported {
                sketch,
                curves: context.curves(entities),
            })
        }

        SweepError::TaperedTiltedEnd => context.error(SolidCause::TaperTilted {
            shape,
            sketch,
            feature: context.feature.name.clone(),
        }),
        SweepError::TaperCloses { entities } => context.error(SolidCause::TaperCloses {
            feature: context.feature.name.clone(),
            sketch,
            at: (!entities.is_empty()).then(|| context.curves(entities)),
            shape,
        }),

        SweepError::Unassembled
        | SweepError::FlankOutOfRange
        | SweepError::Geometry(_)
        | SweepError::Invalid { .. } => {
            log::warn!("{} could not be built: {error}", context.feature.name);
            context.error(SolidCause::Unbuilt { shape, sketch })
        }
    }
}

fn boolean_failure(
    context: &Context<'_>,
    inputs: &Inputs<'_>,
    operands: [&Solid; 2],
    body: FeatureId,
    operation: BodyOperation,
    error: &BooleanError,
) -> Failure {
    let body_name = inputs.document.body_label(body).unwrap_or_default();
    let failure = match error {
        BooleanError::Cancelled(_) => Failure::Cancelled,
        BooleanError::Empty => context.error(SolidCause::Vanishes {
            body: body_name,
            intersecting: matches!(operation, BodyOperation::Intersect(_)),
        }),
        BooleanError::NonManifold(_) => context.error(SolidCause::Edgewise { body: body_name }),

        BooleanError::Intersection { .. }
        | BooleanError::Split(_)
        | BooleanError::Ambiguous(_)
        | BooleanError::Open(_)
        | BooleanError::Invalid(_) => {
            log::warn!("{} could not be combined: {error}", context.feature.name);

            let trouble = boolean_trouble(
                inputs.document,
                operands,
                error,
                Adjust::MoveOrResize {
                    shape: "shape".to_owned(),
                },
            );
            let place = trouble.place;
            context
                .error(SolidCause::Uncombined {
                    body: body_name,
                    trouble,
                })
                .placed(place)
        }
    };
    failure.placed(trouble::place(error))
}

fn evaluate_value(
    context: &Context<'_>,
    expression: &Expression,
    dimension: Dimension,
    what: &str,
    parameters: &ParameterValues,
) -> Result<f64, Failure> {
    let expected = if dimension == Dimension::ANGLE {
        Expected::Angle(90.0)
    } else if dimension == Dimension::NONE {
        Expected::Number(0.5)
    } else {
        Expected::Length(10.0)
    };
    expression
        .evaluate_as(dimension, &|id| parameters.value(id))
        .map_err(|error| {
            Failure::from(FeatureError::unevaluable(
                context.feature.id(),
                what,
                expected,
                error,
            ))
        })
}

fn positive(context: &Context<'_>, value: f64, what: &str) -> Result<f64, Failure> {
    if value > 0.0 {
        Ok(value)
    } else {
        Err(context.error(SolidCause::NotPositive {
            what: what.to_owned(),
        }))
    }
}

fn within_reach(context: &Context<'_>, value: f64, what: &str) -> Result<f64, Failure> {
    if value <= MAX_SIZE {
        return Ok(value);
    }
    Err(Failure::from(FeatureError::too_big(context.own(), what)))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Only { reversed: bool },
    Forward,
    Backward,
}

impl Side {
    fn reached(self) -> ReachedSide {
        match self {
            Self::Only { .. } => ReachedSide::Only,
            Self::Forward => ReachedSide::Forward,
            Self::Backward => ReachedSide::Backward,
        }
    }

    fn reversed(self) -> bool {
        match self {
            Self::Only { reversed } => reversed,
            Self::Forward => false,
            Self::Backward => true,
        }
    }

    fn sign(self) -> f64 {
        if self.reversed() { -1.0 } else { 1.0 }
    }

    fn distance(self) -> &'static str {
        match self {
            Self::Only { .. } => "distance",
            Self::Forward => "forward distance",
            Self::Backward => "backward distance",
        }
    }

    fn offset(self) -> &'static str {
        match self {
            Self::Only { .. } => "end offset",
            Self::Forward => "forward end offset",
            Self::Backward => "backward end offset",
        }
    }

    pub(crate) fn ahead(self) -> &'static str {
        match self {
            Self::Only { .. } => "ahead of the sketch",
            Self::Forward => "on the forward side of the sketch",
            Self::Backward => "on the backward side of the sketch",
        }
    }

    pub(crate) fn other_way(self) -> &'static str {
        match self {
            Self::Only { .. } => "Turn Reversed on or off to go the other way",
            Self::Forward | Self::Backward => "Choose another end for that side",
        }
    }
}

fn feature_name(inputs: &Inputs<'_>, feature: FeatureId) -> String {
    inputs.document.body_label(feature).unwrap_or_default()
}

fn standing_body<'a>(
    inputs: &'a Inputs<'_>,
    landing: Option<&'a Landing<'_>>,
    body: FeatureId,
) -> Result<&'a Solid, Failure> {
    if let Some(standing) = landing.and_then(|landing| landing.body(body)) {
        return Ok(standing);
    }
    inputs.body(body).ok_or_else(|| inputs.missing_body(body))
}

struct Ends<'a> {
    context: &'a Context<'a>,
    inputs: &'a Inputs<'a>,
    operation: BodyOperation,
    other_bodies: &'a [FeatureId],
    plane: Plane,
    regions: &'a [Region],
    stops: RefCell<Vec<StopAt>>,
    reached: RefCell<Vec<ReachedEnd>>,
    along: Option<Vector3>,
    landing: Option<&'a Landing<'a>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct StopAt {
    body: FeatureId,
    far: f64,
    reversed: bool,
    face: Option<FaceName>,
    shift: Option<EndShift>,
    kind: StopKind,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum StopKind {
    Meets,
    Leaves { travel: Vector3, side: Side },
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct EndShift {
    by: RigidTransform,
    onward: Vector3,
    grow: bool,
    offset: f64,
}

struct Built {
    extent: LinearExtent,
    stops: Vec<StopAt>,
    halves: Option<[LinearExtent; 2]>,
}

impl Ends<'_> {
    fn error(&self, cause: SolidCause) -> Failure {
        self.context.error(cause)
    }

    fn extent(&self, extent: &ExtrudeExtent) -> Result<Built, Failure> {
        let mut halves = None;

        let built = match extent {
            ExtrudeExtent::OneSide { end, reversed } => LinearExtent::between(
                LinearBound::Offset(0.0),
                self.bound(
                    end,
                    Side::Only {
                        reversed: *reversed,
                    },
                )?,
            ),

            ExtrudeExtent::Symmetric { distance } => {
                LinearExtent::symmetric(self.length(distance, "distance")? * self.rise())
            }

            ExtrudeExtent::TwoSides { forward, backward } => {
                let backward = self.bound(backward, Side::Backward)?;
                let forward = self.bound(forward, Side::Forward)?;

                halves = Some([
                    LinearExtent::between(LinearBound::Offset(0.0), forward),
                    LinearExtent::between(LinearBound::Offset(0.0), backward),
                ]);
                LinearExtent::between(backward, forward)
            }
        };
        let built = built.map_err(|error| match error {
            SweepError::ZeroLength => self.error(SolidCause::ExtrusionEmpty),
            other => sweep_failure(self.context, "extrusion", &other),
        })?;
        let stops = self.stops.take();
        let halves = match halves {
            Some([forward, backward]) if !stops.is_empty() => Some([
                forward.map_err(|error| sweep_failure(self.context, "extrusion", &error))?,
                backward.map_err(|error| sweep_failure(self.context, "extrusion", &error))?,
            ]),
            _ => None,
        };
        Ok(Built {
            extent: built,
            stops,
            halves,
        })
    }

    fn length(&self, expression: &Expression, what: &str) -> Result<f64, Failure> {
        evaluate_value(
            self.context,
            expression,
            Dimension::LENGTH,
            what,
            self.inputs.parameters,
        )
        .and_then(|value| positive(self.context, value, what))
        .and_then(|value| within_reach(self.context, value, what))
    }

    fn bound(&self, end: &ExtrudeEnd, side: Side) -> Result<LinearBound, Failure> {
        match end {
            ExtrudeEnd::Distance(distance) => Ok(LinearBound::Offset(
                side.sign() * self.length(distance, side.distance())? * self.rise(),
            )),
            ExtrudeEnd::ThroughAll => self.through_all(side),

            ExtrudeEnd::UpToNext { offset } => {
                let offset = self.offset(offset.as_deref(), side)?;
                self.up_to_next(side, offset)
            }

            ExtrudeEnd::UpToFace { target, offset } => {
                let offset = self.offset(offset.as_deref(), side)?;
                self.up_to_face(target, side, offset)
            }

            ExtrudeEnd::UpToSurface { face, offset } => {
                let offset = self.offset(offset.as_deref(), side)?;
                self.up_to_surface(face, side, offset)
            }

            ExtrudeEnd::UpToBody { body, offset } => {
                let offset = self.offset(offset.as_deref(), side)?;
                self.up_to_body(*body, side, offset)
            }
        }
    }

    fn up_to_body(&self, body: FeatureId, side: Side, offset: f64) -> Result<LinearBound, Failure> {
        let travel = self.travel(side);
        self.stopped(body, side, offset, StopKind::Leaves { travel, side })
    }

    fn up_to_surface(
        &self,
        face: &FaceAttachment,
        side: Side,
        offset: f64,
    ) -> Result<LinearBound, Failure> {
        let solid = self.body(face.body)?;
        let body_name = feature_name(self.inputs, face.body);

        let found = face.face.resolve(solid).map_err(|error| {
            self.error(SolidCause::SurfaceFace {
                body: body_name.clone(),
                split: matches!(error, ReferenceError::Ambiguous(_)),
            })
        })?;
        let name = describe_origin(self.inputs.document, face.face.origin());

        if let Some(plane) = face_plane(solid, found) {
            return self.offset_end(plane, side, offset, &name);
        }

        let stop = self.stop_at(face.body, side, offset)?;

        if let Some(known) = self.stops.borrow_mut().last_mut() {
            known.face = solid.face(found).map(|found| found.name());
        }
        Ok(stop)
    }

    fn offset(&self, offset: Option<&Expression>, side: Side) -> Result<f64, Failure> {
        let Some(offset) = offset else {
            return Ok(0.0);
        };
        let what = side.offset();
        evaluate_value(
            self.context,
            offset,
            Dimension::LENGTH,
            what,
            self.inputs.parameters,
        )
        .and_then(|value| within_reach(self.context, value.abs(), what).map(|_| value))
    }

    fn offset_end(
        &self,
        target: Plane,
        side: Side,
        offset: f64,
        name: &str,
    ) -> Result<LinearBound, Failure> {
        self.check_ahead(target, side, name)?;

        if offset == 0.0 {
            return Ok(LinearBound::Plane(target));
        }

        let direction = self.plane.normal() * side.sign();
        let onwards = if target.normal().dot(direction) < 0.0 {
            -target.normal()
        } else {
            target.normal()
        };
        let moved = Plane::from_frame(
            target.origin() + onwards * offset,
            target.normal(),
            target.x_axis(),
        )
        .ok_or_else(|| {
            self.error(SolidCause::EndNotMoved {
                name: name.to_owned(),
                offset: side.offset(),
            })
        })?;
        let found = self
            .heights(&moved)
            .map_err(|error| sweep_failure(self.context, "extrusion", &error))?;
        let least = if side.reversed() {
            -found.most
        } else {
            found.least
        };

        if least <= LINEAR_RESOLUTION {
            return Err(self.error(SolidCause::EndOffsetShort {
                offset,
                name: name.to_owned(),
                label: side.offset(),
            }));
        }
        Ok(LinearBound::Plane(moved))
    }

    fn body(&self, body: FeatureId) -> Result<&Solid, Failure> {
        standing_body(self.inputs, self.landing, body)
    }

    fn through_all(&self, side: Side) -> Result<LinearBound, Failure> {
        let body = match self.operation {
            BodyOperation::Remove(body) | BodyOperation::Intersect(body) => body,

            BodyOperation::NewBody | BodyOperation::Add(_) => {
                return Err(self.error(SolidCause::ThroughAllAdds));
            }
        };
        let mut bounds = self.body(body)?.bounding_box();

        for other in self.other_bodies {
            if let Some(other) = self.body(*other)?.bounding_box() {
                bounds = Some(bounds.map_or(other, |bounds| bounds.union(other)));
            }
        }

        let direction = self.plane.normal() * side.sign();
        let farthest = bounds.map_or(f64::NEG_INFINITY, |bounds| {
            bounds
                .corners()
                .iter()
                .map(|corner| (*corner - self.plane.origin()).dot(direction))
                .fold(f64::NEG_INFINITY, larger)
        });

        if farthest <= LINEAR_RESOLUTION {
            return Err(self.error(SolidCause::NothingToGoThrough {
                body: feature_name(self.inputs, body),
                side,
            }));
        }

        let margin =
            bounds.map_or(0.0, |bounds| bounds.diagonal()) * THROUGH_ALL_REACH + THROUGH_ALL_MARGIN;
        Ok(LinearBound::Offset(
            side.sign() * (farthest + margin).min(MAX_SIZE),
        ))
    }

    fn up_to_next(&self, side: Side, offset: f64) -> Result<LinearBound, Failure> {
        let Some(body) = self.operation.target() else {
            return Err(self.error(SolidCause::NextNeedsBody));
        };
        let solid = self.body(body)?;
        let reached = match self.along {
            Some(direction) => {
                next_face_along(solid, &self.plane, self.regions, direction, side.reversed())
            }

            None => next_face(solid, &self.plane, self.regions, side.reversed()),
        };

        let found = match reached {
            Ok(found) => found,

            Err(ReachError::Curved(_) | ReachError::SeveralFaces(_)) => {
                return self.stop_at(body, side, offset);
            }

            Err(error) => return Err(self.next_failure(solid, body, side, &error)),
        };
        let body_name = feature_name(self.inputs, body);
        let sketch = &self.context.sketch_name;
        match (self.operation, found.entering) {
            (BodyOperation::Add(_), false) => Err(self.error(SolidCause::AddInside {
                sketch: sketch.clone(),
                body: body_name,
            })),
            (BodyOperation::Remove(_), true) => Err(self.error(SolidCause::RemoveEntering {
                sketch: sketch.clone(),
                body: body_name,
            })),

            _ => {
                let face = describe_origin(
                    self.inputs.document,
                    solid.face(found.face).and_then(|face| face.origin()),
                );

                self.reached.borrow_mut().push(ReachedEnd {
                    side: side.reached(),
                    plane: found.plane,
                });
                self.offset_end(found.plane, side, offset, &face)
            }
        }
    }

    fn stop_at(&self, body: FeatureId, side: Side, offset: f64) -> Result<LinearBound, Failure> {
        self.stopped(body, side, offset, StopKind::Meets)
    }

    fn stopped(
        &self,
        body: FeatureId,
        side: Side,
        offset: f64,
        kind: StopKind,
    ) -> Result<LinearBound, Failure> {
        let bounds = self.body(body)?.bounding_box();
        let direction = self.plane.normal() * side.sign();
        let farthest = bounds.map_or(f64::NEG_INFINITY, |bounds| {
            bounds
                .corners()
                .iter()
                .map(|corner| (*corner - self.plane.origin()).dot(direction))
                .fold(f64::NEG_INFINITY, larger)
        });
        let margin =
            bounds.map_or(0.0, |bounds| bounds.diagonal()) * THROUGH_ALL_REACH + THROUGH_ALL_MARGIN;

        if matches!(kind, StopKind::Leaves { .. }) && farthest <= LINEAR_RESOLUTION {
            return Err(self.error(SolidCause::PassMissed {
                sketch: self.context.sketch_name.clone(),
                body: feature_name(self.inputs, body),
                side,
            }));
        }

        let far = (farthest + margin).min(MAX_SIZE);
        let shift = self.shift_of(side, offset)?;

        self.stops.borrow_mut().push(StopAt {
            body,
            far,
            reversed: side.reversed(),
            face: None,
            shift,
            kind,
        });
        Ok(LinearBound::Offset(side.sign() * far))
    }

    fn shift_of(&self, side: Side, offset: f64) -> Result<Option<EndShift>, Failure> {
        if offset == 0.0 {
            return Ok(None);
        }

        let travel = self.travel(side);
        let by = RigidTransform::translation(travel * offset.abs()).ok_or_else(|| {
            self.error(SolidCause::EndNotMoved {
                name: "the faces it stops at".to_owned(),
                offset: side.offset(),
            })
        })?;
        Ok(Some(EndShift {
            by,
            onward: travel,
            grow: offset > 0.0,
            offset,
        }))
    }

    fn travel(&self, side: Side) -> Vector3 {
        let onward = match self.along {
            Some(direction) => direction / self.rise(),
            None => self.plane.normal(),
        };
        onward * side.sign()
    }

    fn next_failure(
        &self,
        solid: &Solid,
        body: FeatureId,
        side: Side,
        error: &ReachError,
    ) -> Failure {
        let body = feature_name(self.inputs, body);
        let sketch = self.context.sketch_name.clone();
        let describe = |face: FaceId| {
            describe_origin(
                self.inputs.document,
                solid.face(face).and_then(|face| face.origin()),
            )
        };
        match error {
            ReachError::Cancelled(_) => Failure::Cancelled,
            ReachError::NoRegions => self.context.no_regions(),
            ReachError::Nothing => self.error(SolidCause::ReachNothing { sketch, body, side }),
            ReachError::Partly => self.error(SolidCause::ReachPartly { sketch, body }),
            ReachError::SeveralFaces(faces) => self.error(SolidCause::ReachSeveral {
                sketch,
                body,
                faces: faces.iter().map(|face| describe(*face)).collect(),
            }),
            ReachError::Curved(face) => self.error(SolidCause::ReachCurved {
                face: describe(*face),
            }),
            ReachError::Undecided => self.error(SolidCause::ReachUndecided { body, side }),

            ReachError::AlongSketch => {
                sweep_failure(self.context, "extrusion", &SweepError::DirectionAlongSketch)
            }
        }
    }

    fn up_to_face(
        &self,
        target: &PlaneReference,
        side: Side,
        offset: f64,
    ) -> Result<LinearBound, Failure> {
        let plane = self.resolve(target)?;
        let name = describe_plane(self.inputs.document, target);
        self.offset_end(plane, side, offset, &name)
    }

    fn resolve(&self, target: &PlaneReference) -> Result<Plane, Failure> {
        resolve_target(self.context, self.inputs, target, TargetFor::ExtrusionEnd)
    }

    fn heights(&self, target: &Plane) -> Result<Heights, SweepError> {
        match self.along {
            Some(direction) => heights_along(&self.plane, self.regions, target, direction),
            None => heights(&self.plane, self.regions, target),
        }
    }

    fn rise(&self) -> f64 {
        self.along
            .map_or(1.0, |direction| direction.dot(self.plane.normal()))
    }

    fn check_ahead(&self, target: Plane, side: Side, name: &str) -> Result<(), Failure> {
        let found = self.heights(&target).map_err(|error| match error {
            SweepError::EndAlongDirection => self.error(SolidCause::EndAlong {
                name: name.to_owned(),
            }),
            other => sweep_failure(self.context, "extrusion", &other),
        })?;
        let (least, most) = if side.reversed() {
            (-found.most, -found.least)
        } else {
            (found.least, found.most)
        };

        if most <= LINEAR_RESOLUTION {
            return Err(self.error(SolidCause::EndNotAhead {
                name: name.to_owned(),
                side,
            }));
        }

        if least <= LINEAR_RESOLUTION {
            return Err(self.error(SolidCause::EndCuts {
                name: name.to_owned(),
                sketch: self.context.sketch_name.clone(),
            }));
        }
        Ok(())
    }
}

struct Stopping<'a> {
    context: &'a Context<'a>,
    inputs: &'a Inputs<'a>,
    operation: BodyOperation,
    plane: &'a Plane,
    regions: &'a [Region],
    landing: Option<&'a Landing<'a>>,
}

impl Stopping<'_> {
    fn error(&self, cause: SolidCause) -> Failure {
        self.context.error(cause)
    }

    fn assembled(&self, parts: Vec<Part>) -> Result<Solid, Failure> {
        let mut trimmed = Vec::with_capacity(parts.len());

        for part in parts {
            trimmed.push(match part.stop {
                Some(stop) => self.trim(part.tool, stop)?,
                None => part.tool,
            });
        }

        let mut joined = trimmed.into_iter();

        let Some(mut whole) = joined.next() else {
            return Err(self.error(SolidCause::ExtrusionEmpty));
        };

        for half in joined {
            whole = boolean(&whole, &half, BooleanOperation::Union).map_err(|error| {
                boolean_failure(
                    self.context,
                    self.inputs,
                    [&whole, &half],
                    self.context.feature.id(),
                    self.operation,
                    &error,
                )
            })?;
        }
        Ok(whole)
    }

    fn trim(&self, tool: Solid, stop: StopAt) -> Result<Solid, Failure> {
        let body = standing_body(self.inputs, self.landing, stop.body)?;
        let trimmed = match stop.kind {
            StopKind::Meets => {
                let stopped = stop_at_body(
                    &tool,
                    body,
                    self.plane,
                    self.regions,
                    stop.reversed,
                    stop.far,
                );

                let stopped =
                    stopped.map_err(|error| self.swept_failure(&tool, body, stop.body, error))?;
                self.finish(body, stop.body, stop.face, stopped)?
            }

            StopKind::Leaves { travel, side } => {
                stop_past_body(&tool, body, (self.plane, self.regions), travel, stop.far)
                    .map_err(|error| self.passed_failure(&tool, body, (stop.body, side), error))?
            }
        };
        match stop.shift {
            Some(shift) => self.moved(trimmed, shift, stop.body),
            None => Ok(trimmed),
        }
    }

    fn moved(&self, tool: Solid, shift: EndShift, body: FeatureId) -> Result<Solid, Failure> {
        let EndShift {
            by,
            onward,
            grow,
            offset,
        } = shift;
        move_end(
            &tool,
            (self.plane, self.regions),
            onward,
            &by,
            grow,
            self.context.feature.id().raw(),
        )
        .map_err(|error| match error {
            EndMoveError::Cancelled(_) => Failure::Cancelled,
            EndMoveError::Detached => self.error(SolidCause::StopOffset {
                body: feature_name(self.inputs, body),
                offset,
            }),

            EndMoveError::Placement(_) | EndMoveError::Boolean(_) => {
                log::warn!(
                    "{} could not move its end by the offset: {error}",
                    self.context.feature.name
                );
                self.error(SolidCause::StopOffset {
                    body: feature_name(self.inputs, body),
                    offset,
                })
            }
        })
    }

    fn trim_turning(&self, tool: Solid, stop: TurnStop) -> Result<Solid, Failure> {
        let body = standing_body(self.inputs, self.landing, stop.body)?;

        if stop.kind == TurnKind::Leaves {
            let passed = stop_turning_past_body(
                &tool,
                body,
                (self.plane, self.regions),
                stop.axis,
                stop.turn,
            )
            .map_err(|error| self.turned_past_failure(&tool, body, stop.body, error))?;

            return match stop.shift {
                Some(shift) => self.moved(passed, shift, stop.body),
                None => Ok(passed),
            };
        }

        let stopped =
            stop_turning_at_body(&tool, body, self.plane, self.regions, stop.axis, stop.turn);

        let stopped =
            stopped.map_err(|error| self.turned_failure(&tool, body, stop.body, error))?;
        let unstopped = |why| {
            self.error(SolidCause::TurnUnstopped {
                sketch: self.context.sketch_name.clone(),
                body: feature_name(self.inputs, stop.body),
                why,
            })
        };

        match (self.operation, stopped.entering) {
            (BodyOperation::Add(target), false) if target == stop.body => {
                return Err(unstopped(Unstopped::AddsInside));
            }

            (BodyOperation::Remove(target), true) if target == stop.body => {
                return Err(unstopped(Unstopped::RemovesEntering));
            }

            _ => {}
        }

        let body_name = feature_name(self.inputs, stop.body);
        let trimmed = match stop.face {
            Some(chosen) => self.on_face(body, &body_name, chosen, stopped.solid)?,
            None => stopped.solid,
        };
        match stop.shift {
            Some(shift) => self.moved(trimmed, shift, stop.body),
            None => Ok(trimmed),
        }
    }

    fn turned_failure(
        &self,
        tool: &Solid,
        body: &Solid,
        body_id: FeatureId,
        error: StopError,
    ) -> Failure {
        let unstopped = |why| {
            self.error(SolidCause::TurnUnstopped {
                sketch: self.context.sketch_name.clone(),
                body: feature_name(self.inputs, body_id),
                why,
            })
        };
        match error {
            StopError::Cancelled(_) => Failure::Cancelled,
            StopError::NoRegions => self.context.no_regions(),
            StopError::Straddles => unstopped(Unstopped::Straddles),
            StopError::Enclosed => unstopped(Unstopped::Enclosed),
            StopError::PassesBeside => unstopped(Unstopped::PassesBeside),

            StopError::Nothing | StopError::Tessellation(_) => {
                log::warn!(
                    "{} could not stop turning at the body it meets: {error}",
                    self.context.feature.name
                );
                unstopped(Unstopped::Unbuilt)
            }

            StopError::Boolean(error) => boolean_failure(
                self.context,
                self.inputs,
                [tool, body],
                body_id,
                self.operation,
                &error,
            ),
        }
    }

    fn turned_past_failure(
        &self,
        tool: &Solid,
        body: &Solid,
        body_id: FeatureId,
        error: PassError,
    ) -> Failure {
        let unpassed = |why| {
            self.error(SolidCause::TurnUnpassed {
                sketch: self.context.sketch_name.clone(),
                body: feature_name(self.inputs, body_id),
                why,
            })
        };
        match error {
            PassError::Cancelled(_) => Failure::Cancelled,
            PassError::NoRegions => self.context.no_regions(),
            PassError::Missed => unpassed(Unpassed::Missed),
            PassError::PassesBeside => unpassed(Unpassed::PassesBeside),
            PassError::Unpassed => unpassed(Unpassed::EndsWithin),

            PassError::Tessellation(_) => {
                log::warn!(
                    "{} could not end its turn where its profile leaves a body: {error}",
                    self.context.feature.name
                );
                unpassed(Unpassed::Unbuilt)
            }

            PassError::Boolean(error) => boolean_failure(
                self.context,
                self.inputs,
                [tool, body],
                body_id,
                self.operation,
                &error,
            ),
        }
    }

    fn swept_failure(
        &self,
        tool: &Solid,
        body: &Solid,
        body_id: FeatureId,
        error: StopError,
    ) -> Failure {
        let body_name = feature_name(self.inputs, body_id);
        let sketch = self.context.sketch_name.clone();
        match error {
            StopError::Cancelled(_) => Failure::Cancelled,
            StopError::NoRegions => self.context.no_regions(),
            StopError::Straddles => self.error(SolidCause::StopStraddles {
                sketch,
                body: body_name,
            }),
            StopError::Enclosed => self.error(SolidCause::StopEnclosed { body: body_name }),
            StopError::PassesBeside => self.error(SolidCause::ReachPartly {
                sketch,
                body: body_name,
            }),

            StopError::Nothing | StopError::Tessellation(_) => {
                log::warn!(
                    "{} could not stop at the next faces: {error}",
                    self.context.feature.name
                );
                self.error(SolidCause::StopUnbuilt { body: body_name })
            }

            StopError::Boolean(error) => boolean_failure(
                self.context,
                self.inputs,
                [tool, body],
                body_id,
                self.operation,
                &error,
            ),
        }
    }

    fn passed_failure(
        &self,
        tool: &Solid,
        body: &Solid,
        (body_id, side): (FeatureId, Side),
        error: PassError,
    ) -> Failure {
        let body_name = feature_name(self.inputs, body_id);
        let sketch = self.context.sketch_name.clone();
        match error {
            PassError::Cancelled(_) => Failure::Cancelled,
            PassError::NoRegions => self.context.no_regions(),
            PassError::Missed => self.error(SolidCause::PassMissed {
                sketch,
                body: body_name,
                side,
            }),
            PassError::PassesBeside => self.error(SolidCause::PassBeside {
                sketch,
                body: body_name,
            }),

            PassError::Unpassed | PassError::Tessellation(_) => {
                log::warn!(
                    "{} could not end where its profile leaves a body: {error}",
                    self.context.feature.name
                );
                self.error(SolidCause::PassUnbuilt { body: body_name })
            }

            PassError::Boolean(error) => boolean_failure(
                self.context,
                self.inputs,
                [tool, body],
                body_id,
                self.operation,
                &error,
            ),
        }
    }

    fn finish(
        &self,
        body: &Solid,
        body_id: FeatureId,
        face: Option<FaceName>,
        stopped: Stopped,
    ) -> Result<Solid, Failure> {
        let body_name = feature_name(self.inputs, body_id);
        let sketch = self.context.sketch_name.clone();

        match (self.operation, stopped.entering) {
            (BodyOperation::Add(target), false) if target == body_id => {
                return Err(self.error(SolidCause::AddInside {
                    sketch,
                    body: body_name,
                }));
            }

            (BodyOperation::Remove(target), true) if target == body_id => {
                return Err(self.error(SolidCause::RemoveEntering {
                    sketch,
                    body: body_name,
                }));
            }

            _ => {}
        }
        match face {
            Some(chosen) => self.on_face(body, &body_name, chosen, stopped.solid),
            None => Ok(stopped.solid),
        }
    }
}

impl Stopping<'_> {
    fn on_face(
        &self,
        body: &Solid,
        body_name: &str,
        chosen: FaceName,
        stopped: Solid,
    ) -> Result<Solid, Failure> {
        let of_body: BTreeMap<FaceName, Option<FaceOrigin>> = body
            .faces()
            .map(|(_, face)| (face.name(), face.origin()))
            .collect();
        let mut others: Vec<String> = stopped
            .faces()
            .filter(|(_, face)| face.name() != chosen)
            .filter_map(|(_, face)| of_body.get(&face.name()))
            .map(|origin| describe_origin(self.inputs.document, *origin))
            .collect();

        others.sort();
        others.dedup();

        if others.is_empty() {
            return Ok(stopped);
        }

        let face = of_body
            .get(&chosen)
            .map(|origin| describe_origin(self.inputs.document, *origin))
            .unwrap_or_default();
        Err(self.error(SolidCause::StopBeforeFace {
            sketch: self.context.sketch_name.clone(),
            others,
            body: body_name.to_owned(),
            face,
        }))
    }
}

const HOLDS_PROFILE: f64 = 1e-9;
const SEARCHED_TURN: f64 = TAU - SEARCH_GAP;
const SEARCH_GAP: f64 = PI / 180.0;

struct Turn<'a> {
    context: &'a Context<'a>,
    inputs: &'a Inputs<'a>,
    plane: &'a Plane,
    axis: Axis2,
    regions: &'a [Region],
    landing: Option<&'a Landing<'a>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct TurnStop {
    body: FeatureId,
    face: Option<FaceName>,
    axis: Axis2,
    turn: f64,
    shift: Option<EndShift>,
    kind: TurnKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TurnKind {
    Meets,
    Leaves,
}

impl Turn<'_> {
    fn error(&self, cause: SolidCause) -> Failure {
        self.context.error(cause)
    }

    fn extent(
        &self,
        extent: &RevolveExtent,
        operation: BodyOperation,
    ) -> Result<(AngularExtent, Option<TurnStop>), Failure> {
        match extent {
            RevolveExtent::UpTo {
                target,
                reversed,
                offset,
            } => self.up_to(target, *reversed, self.offset(offset.as_deref())?),

            RevolveExtent::UpToNext { reversed, offset } => {
                let body = operation
                    .target()
                    .ok_or_else(|| self.error(SolidCause::TurnNextNeedsBody))?;
                self.stopping(
                    (body, None),
                    *reversed,
                    self.offset(offset.as_deref())?,
                    TurnKind::Meets,
                )
            }

            RevolveExtent::UpToSurface {
                face,
                reversed,
                offset,
            } => self.up_to_surface(face, *reversed, self.offset(offset.as_deref())?),
            RevolveExtent::UpToBody {
                body,
                reversed,
                offset,
            } => self.stopping(
                (*body, None),
                *reversed,
                self.offset(offset.as_deref())?,
                TurnKind::Leaves,
            ),
            other @ (RevolveExtent::Full
            | RevolveExtent::OneSide { .. }
            | RevolveExtent::Symmetric { .. }
            | RevolveExtent::TwoSides { .. }) => Ok((
                angular_extent(self.context, other, self.inputs.parameters)?,
                None,
            )),
        }
    }

    fn offset(&self, offset: Option<&Expression>) -> Result<f64, Failure> {
        let Some(offset) = offset else {
            return Ok(0.0);
        };
        let degrees = evaluate_value(
            self.context,
            offset,
            Dimension::ANGLE,
            "end offset",
            self.inputs.parameters,
        )?;
        Ok(degrees.to_radians())
    }

    fn up_to(
        &self,
        target: &PlaneReference,
        reversed: bool,
        offset: f64,
    ) -> Result<(AngularExtent, Option<TurnStop>), Failure> {
        let found = resolve_target(self.context, self.inputs, target, TargetFor::RevolutionEnd)?;
        let name = capitalized(&describe_plane(self.inputs.document, target));

        if self.holds_axis(&found) {
            return Ok((self.onto_plane(&found, &name, reversed, offset)?, None));
        }

        let PlaneReference::Face(attachment) = target else {
            return Err(self.error(SolidCause::NotThroughAxis { name }));
        };
        self.up_to_surface(attachment, reversed, offset)
    }

    fn up_to_surface(
        &self,
        face: &FaceAttachment,
        reversed: bool,
        offset: f64,
    ) -> Result<(AngularExtent, Option<TurnStop>), Failure> {
        let solid = standing_body(self.inputs, self.landing, face.body)?;
        let found = face.face.resolve(solid).map_err(|error| {
            self.error(SolidCause::TurnSurfaceFace {
                body: feature_name(self.inputs, face.body),
                split: matches!(error, ReferenceError::Ambiguous(_)),
            })
        })?;

        if let Some(plane) = face_plane(solid, found)
            && self.holds_axis(&plane)
        {
            let name = capitalized(&describe_origin(self.inputs.document, face.face.origin()));

            return Ok((self.onto_plane(&plane, &name, reversed, offset)?, None));
        }

        let name = solid.face(found).map(|found| found.name());
        self.stopping((face.body, name), reversed, offset, TurnKind::Meets)
    }

    fn stopping(
        &self,
        (body, face): (FeatureId, Option<FaceName>),
        reversed: bool,
        offset: f64,
        kind: TurnKind,
    ) -> Result<(AngularExtent, Option<TurnStop>), Failure> {
        let turn = if reversed {
            -SEARCHED_TURN
        } else {
            SEARCHED_TURN
        };
        let extent = AngularExtent::one_side(turn)
            .map_err(|error| sweep_failure(self.context, "revolution", &error))?;
        Ok((
            extent,
            Some(TurnStop {
                body,
                face,
                axis: self.axis,
                turn,
                shift: self.shift_of(turn, offset)?,
                kind,
            }),
        ))
    }

    fn shift_of(&self, turn: f64, offset: f64) -> Result<Option<EndShift>, Failure> {
        if offset == 0.0 {
            return Ok(None);
        }

        let unturnable = || {
            self.error(SolidCause::WouldNotTurn {
                name: "the faces it stops at".to_owned(),
                sketch: self.context.sketch_name.clone(),
            })
        };
        let (origin, direction) = self.axis_in_world();

        let axis = direction.try_normalize().ok_or_else(unturnable)?;
        let centre2d = self
            .regions
            .iter()
            .filter_map(Region::bounds)
            .reduce(Aabb2::union)
            .map(|bounds| bounds.center())
            .ok_or_else(unturnable)?;
        let centre = self.plane.to_world(centre2d);

        let radial = (centre - origin) - axis * (centre - origin).dot(axis);
        let side = if self.axis.signed_distance(centre2d) < 0.0 {
            -1.0
        } else {
            1.0
        };
        let onward = self.plane.normal() * side * turn.signum();

        let spin = if axis.cross(radial).dot(onward) < 0.0 {
            -1.0
        } else {
            1.0
        };
        let by = RigidTransform::rotation_about(origin, axis, spin * offset.abs())
            .ok_or_else(unturnable)?;
        Ok(Some(EndShift {
            by,
            onward,
            grow: offset > 0.0,
            offset,
        }))
    }

    fn axis_in_world(&self) -> (Point3, Vector3) {
        let origin = self.plane.to_world(self.axis.origin());
        let direction = self
            .plane
            .to_world(self.axis.origin() + self.axis.direction())
            - origin;
        (origin, direction)
    }

    fn holds_axis(&self, plane: &Plane) -> bool {
        let (origin, direction) = self.axis_in_world();
        Ray::new(origin, direction).is_some_and(|axis| tolerance::along_plane(axis, plane))
    }

    fn onto_plane(
        &self,
        found: &Plane,
        name: &str,
        reversed: bool,
        offset: f64,
    ) -> Result<AngularExtent, Failure> {
        let (origin, direction) = self.axis_in_world();
        let unturnable = || {
            self.error(SolidCause::WouldNotTurn {
                name: name.to_owned(),
                sketch: self.context.sketch_name.clone(),
            })
        };
        let centre = self
            .regions
            .iter()
            .filter_map(Region::bounds)
            .reduce(Aabb2::union)
            .map(|bounds| self.plane.to_world(bounds.center()))
            .ok_or_else(unturnable)?;
        let axis = direction.normalize();

        let outward = (centre - origin) - axis * (centre - origin).dot(axis);
        let radial = outward.try_normalize().ok_or_else(unturnable)?;
        let normal = found.normal();

        let first = (-normal.dot(radial))
            .atan2(normal.dot(axis.cross(radial)))
            .rem_euclid(PI);

        if first <= HOLDS_PROFILE || PI - first <= HOLDS_PROFILE {
            return Err(unturnable());
        }

        let angle = if reversed { first - PI } else { first };
        let moved = angle + angle.signum() * offset;

        if moved * angle <= HOLDS_PROFILE {
            return Err(self.error(SolidCause::TurnOffsetShort {
                offset,
                name: name.to_owned(),
            }));
        }
        AngularExtent::one_side(moved)
            .map_err(|error| sweep_failure(self.context, "revolution", &error))
    }
}

fn angular_extent(
    context: &Context<'_>,
    extent: &RevolveExtent,
    parameters: &ParameterValues,
) -> Result<AngularExtent, Failure> {
    let angle = |expression: &Expression, what: &str| {
        evaluate_value(context, expression, Dimension::ANGLE, what, parameters)
            .and_then(|degrees| positive(context, degrees, what))
            .map(f64::to_radians)
    };
    let built = match extent {
        RevolveExtent::Full
        | RevolveExtent::UpTo { .. }
        | RevolveExtent::UpToNext { .. }
        | RevolveExtent::UpToSurface { .. }
        | RevolveExtent::UpToBody { .. } => Ok(AngularExtent::full()),

        RevolveExtent::OneSide {
            angle: value,
            reversed,
        } => {
            let radians = angle(value, "angle")?;
            AngularExtent::one_side(if *reversed { -radians } else { radians })
        }

        RevolveExtent::Symmetric { angle: value } => {
            AngularExtent::symmetric(angle(value, "angle")?)
        }

        RevolveExtent::TwoSides { forward, backward } => {
            let forward = angle(forward, "forward angle")?;
            let backward = angle(backward, "backward angle")?;

            return AngularExtent::new(-backward, forward).map_err(|error| match error {
                SweepError::BeyondFullTurn => context.error(SolidCause::AnglesOverflow),
                other => sweep_failure(context, "revolution", &other),
            });
        }
    };
    built.map_err(|error| sweep_failure(context, "revolution", &error))
}

fn extrusion_direction(
    context: &Context<'_>,
    feature: &Feature,
    inputs: &Inputs<'_>,
    plane: &Plane,
    reference: &AxisReference,
) -> Result<Vector3, Failure> {
    let axis = Resolver { feature, inputs }.axis(reference)?;
    let normal = plane.normal();
    let direction = axis.direction().normalize();

    if tolerance::perpendicular(direction, normal) {
        return Err(context.error(SolidCause::DirectionAlong {
            axis: capitalized(&describe_axis(inputs.document, reference)),
            sketch: context.sketch_name.clone(),
        }));
    }
    Ok(if direction.dot(normal) < 0.0 {
        -direction
    } else {
        direction
    })
}

fn model_axis(
    context: &Context<'_>,
    feature: &Feature,
    inputs: &Inputs<'_>,
    plane: &Plane,
    reference: &AxisReference,
) -> Result<Axis2, Failure> {
    let axis = Resolver { feature, inputs }.axis(reference)?;
    let in_plane = tolerance::along_plane(axis, plane);
    let origin = plane.to_local(axis.origin());

    let direction = plane.to_local(axis.origin() + axis.direction()) - origin;
    match Axis2::new(origin, direction) {
        Ok(found) if in_plane => Ok(found),
        _ => Err(context.error(SolidCause::AxisOffPlane {
            axis: capitalized(&describe_axis(inputs.document, reference)),
            sketch: context.sketch_name.clone(),
        })),
    }
}

const REVOLUTION_AXIS_ENTITY: u64 = u64::MAX - 3;

fn one_side(
    context: &Context<'_>,
    sketch: &SketchResult,
    cutters: &[ProfileCurve],
    chosen: &[Region],
    axis: Axis2,
    side: AxisSide,
) -> Result<Vec<Region>, Failure> {
    let nothing_left = || {
        context.error(SolidCause::NoSideLeft {
            sketch: context.sketch_name.clone(),
            side,
        })
    };
    let bounds = chosen
        .iter()
        .filter_map(Region::bounds)
        .reduce(Aabb2::union)
        .ok_or_else(nothing_left)?;
    let mut curves = profile_curves(&sketch.geometry);

    curves.extend_from_slice(cutters);
    curves.push(axis_line(axis, bounds));

    let divided = Profile::new(&curves).map_err(|error| profile_failure(context, &error))?;
    let kept: Vec<_> = divided
        .regions()
        .iter()
        .filter(|region| {
            region.anchor().is_some_and(|anchor| {
                side.holds(axis.signed_distance(anchor))
                    && chosen.iter().any(|whole| whole.contains(anchor))
            })
        })
        .map(Region::key)
        .collect();

    if kept.is_empty() {
        return Err(nothing_left());
    }
    divided
        .select(&Selection::Regions(kept))
        .map_err(|error| profile_failure(context, &error))
}

fn axis_line(axis: Axis2, bounds: Aabb2) -> ProfileCurve {
    let (min, max) = (bounds.min(), bounds.max());
    let reach = bounds.size().length() + 1.0;

    let along = [
        min,
        Point2::new(min.x, max.y),
        Point2::new(max.x, min.y),
        max,
    ]
    .map(|corner| axis.direction().dot(corner - axis.origin()));
    let first = along.into_iter().fold(f64::INFINITY, f64::min) - reach;
    let last = along.into_iter().fold(f64::NEG_INFINITY, larger) + reach;
    ProfileCurve::line(
        REVOLUTION_AXIS_ENTITY,
        axis.origin() + axis.direction() * first,
        axis.origin() + axis.direction() * last,
    )
}

fn revolution_axis(context: &Context<'_>, axis: EntityId) -> Result<Axis2, Failure> {
    let sketch = context.sketch;
    let found = match axis.reference() {
        Some(Reference::HorizontalAxis) => Axis2::new(Point2::ZERO, Vector2::X).ok(),
        Some(Reference::VerticalAxis) => Axis2::new(Point2::ZERO, Vector2::Y).ok(),
        Some(Reference::Origin) => None,
        None => sketch
            .line_endpoints(axis)
            .and_then(|(start, end)| Axis2::through(start, end).ok()),
    };
    found.ok_or_else(|| {
        context.error(SolidCause::NotALine {
            axis: sketch.entity_label(axis),
            sketch: context.sketch_name.clone(),
        })
    })
}
