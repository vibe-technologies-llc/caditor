use std::{
    collections::{BTreeMap, BTreeSet},
    f64::consts::FRAC_1_SQRT_2,
};

use caditor_geometry::{Plane, Vector3};
use caditor_kernel::{FaceId, FaceReference, ReferenceError, Solid, Surface};
use caditor_sketch::{EntityId, Sketch};

use crate::{
    datum::{DatumResult, PrincipalPlane},
    document::{Document, Feature, FeatureId},
    failure::Cause,
    origins,
    projection::ProjectionSource,
    recompute::{Failure, FeatureError, FeatureResult, FixTarget, Inputs},
    tolerance,
};

#[derive(Clone, Debug, PartialEq)]
pub struct FaceAttachment {
    pub body: FeatureId,
    pub face: FaceReference,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttachmentError {
    Missing,
    Ambiguous,
    NotFlat,
}

impl FaceAttachment {
    pub fn capture(body: FeatureId, solid: &Solid, face: FaceId) -> Option<(Self, Plane)> {
        let plane = face_plane(solid, face)?;
        let face = FaceReference::capture(solid, face)?;
        Some((Self { body, face }, plane))
    }

    pub fn origin_features(&self) -> BTreeSet<FeatureId> {
        origins::of_face(&self.face).into_iter().collect()
    }

    pub fn resolve(&self, solid: &Solid) -> Result<Plane, AttachmentError> {
        let candidates = match self.face.resolve(solid) {
            Ok(face) => vec![face],
            Err(ReferenceError::Ambiguous(candidates)) => candidates,
            Err(ReferenceError::Missing) => return Err(AttachmentError::Missing),
        };
        let planes: Vec<Option<Plane>> = candidates
            .iter()
            .map(|face| face_plane(solid, *face))
            .collect();
        match planes.split_first() {
            Some((Some(first), rest))
                if rest.iter().all(|other| {
                    other.is_some_and(|other| tolerance::same_plane(first, &other))
                }) =>
            {
                Ok(*first)
            }

            Some((None, [])) => Err(AttachmentError::NotFlat),
            Some(_) => Err(AttachmentError::Ambiguous),
            None => Err(AttachmentError::Missing),
        }
    }
}

const UNTURNED_SLACK: f64 = 1e-12;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FaceTurn {
    cos: f64,
    sin: f64,
}

impl FaceTurn {
    pub fn new(cos: f64, sin: f64) -> Option<Self> {
        let length = (cos * cos + sin * sin).sqrt();

        if length.is_finite() && length > 0.0 {
            Some(Self {
                cos: cos / length,
                sin: sin / length,
            })
        } else {
            None
        }
    }

    pub fn lining_up_with_the_world(face: &Plane) -> Option<Self> {
        let wanted = world_aligned_x_axis(face.normal());
        let turn = Self::new(wanted.dot(face.x_axis()), wanted.dot(face.y_axis()))?;

        (!turn.keeps_the_frame()).then_some(turn)
    }

    pub fn cos(self) -> f64 {
        self.cos
    }

    pub fn sin(self) -> f64 {
        self.sin
    }

    pub fn applied(self, face: Plane) -> Plane {
        let x_axis = face.x_axis() * self.cos + face.y_axis() * self.sin;

        Plane::from_frame(face.origin(), face.normal(), x_axis).unwrap_or(face)
    }

    fn keeps_the_frame(self) -> bool {
        self.cos > 0.0 && self.sin.abs() <= UNTURNED_SLACK
    }
}

fn world_aligned_x_axis(normal: Vector3) -> Vector3 {
    let mostly_level = normal.z.abs() >= FRAC_1_SQRT_2;

    if mostly_level {
        Vector3::X.reject_from_normalized(normal)
    } else {
        Vector3::Z.reject_from_normalized(normal).cross(normal)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SketchFace {
    pub attachment: FaceAttachment,
    pub turn: Option<FaceTurn>,
}

impl SketchFace {
    pub fn resolve(&self, solid: &Solid) -> Result<Plane, AttachmentError> {
        self.attachment
            .resolve(solid)
            .map(|plane| self.turned(plane))
    }

    pub fn turned(&self, face: Plane) -> Plane {
        self.turn.map_or(face, |turn| turn.applied(face))
    }
}

impl From<FaceAttachment> for SketchFace {
    fn from(attachment: FaceAttachment) -> Self {
        Self {
            attachment,
            turn: None,
        }
    }
}

pub fn face_plane(solid: &Solid, face: FaceId) -> Option<Plane> {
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

#[derive(Clone, Debug, PartialEq)]
pub enum SketchAttachment {
    Face(Box<SketchFace>),
    Datum(FeatureId),
    Frame {
        frame: FeatureId,
        plane: PrincipalPlane,
    },
}

impl SketchAttachment {
    pub fn body(&self) -> Option<FeatureId> {
        match self {
            Self::Face(placed) => Some(placed.attachment.body),
            Self::Datum(_) | Self::Frame { .. } => None,
        }
    }

    pub fn datum(&self) -> Option<FeatureId> {
        match self {
            Self::Datum(datum) => Some(*datum),
            Self::Face(_) | Self::Frame { .. } => None,
        }
    }

    pub fn frame(&self) -> Option<(FeatureId, PrincipalPlane)> {
        match self {
            Self::Frame { frame, plane } => Some((*frame, *plane)),
            Self::Face(_) | Self::Datum(_) => None,
        }
    }

    pub fn face(&self) -> Option<&FaceAttachment> {
        self.sketch_face().map(|placed| &placed.attachment)
    }

    pub fn sketch_face(&self) -> Option<&SketchFace> {
        match self {
            Self::Face(placed) => Some(placed),
            Self::Datum(_) | Self::Frame { .. } => None,
        }
    }

    pub fn heap_size(&self) -> usize {
        match self {
            Self::Face(placed) => size_of::<SketchFace>() + placed.attachment.face.heap_size(),
            Self::Datum(_) | Self::Frame { .. } => 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SketchFeature {
    pub sketch: Sketch,
    pub attachment: Option<SketchAttachment>,
    pub projections: BTreeMap<EntityId, ProjectionSource>,
}

impl SketchFeature {
    pub fn on_face(sketch: Sketch, attachment: impl Into<SketchFace>) -> Self {
        Self {
            sketch,
            attachment: Some(SketchAttachment::Face(Box::new(attachment.into()))),
            projections: BTreeMap::new(),
        }
    }

    pub fn on_datum(sketch: Sketch, datum: FeatureId) -> Self {
        Self {
            sketch,
            attachment: Some(SketchAttachment::Datum(datum)),
            projections: BTreeMap::new(),
        }
    }
}

impl SketchFeature {
    pub fn heap_size(&self) -> usize {
        let Self {
            sketch,
            attachment,
            projections,
        } = self;

        sketch.heap_size()
            + attachment.as_ref().map_or(0, SketchAttachment::heap_size)
            + projections.len() * (size_of::<EntityId>() + size_of::<ProjectionSource>())
            + projections
                .values()
                .map(ProjectionSource::heap_size)
                .sum::<usize>()
    }

    pub fn projections_from_missing(&self, document: &Document) -> Vec<EntityId> {
        self.projections
            .iter()
            .filter(|(_, source)| {
                source
                    .features()
                    .into_iter()
                    .any(|feature| document.feature(feature).is_none())
            })
            .map(|(entity, _)| *entity)
            .collect()
    }

    pub fn can_detach(&self, document: &Document) -> bool {
        self.attachment.is_some() || !self.projections_from_missing(document).is_empty()
    }

    pub fn projected_bodies(&self) -> impl Iterator<Item = FeatureId> + '_ {
        self.projections.values().flat_map(ProjectionSource::bodies)
    }

    pub fn projected_sketches(&self) -> impl Iterator<Item = FeatureId> + '_ {
        self.projections
            .values()
            .filter_map(ProjectionSource::sketch)
    }

    pub fn projected_entities(&self) -> impl Iterator<Item = (FeatureId, EntityId)> + '_ {
        self.projections
            .values()
            .filter_map(ProjectionSource::sketch_entity)
    }

    pub fn projected_planes(&self) -> impl Iterator<Item = FeatureId> + '_ {
        self.projections
            .values()
            .filter_map(ProjectionSource::plane_datum)
    }

    pub fn projected_axes(&self) -> impl Iterator<Item = FeatureId> + '_ {
        self.projections
            .values()
            .filter_map(ProjectionSource::axis_datum)
    }

    pub fn projected_points(&self) -> impl Iterator<Item = FeatureId> + '_ {
        self.projections
            .values()
            .filter_map(ProjectionSource::point_datum)
    }

    pub fn projection(&self, entity: EntityId) -> Option<&ProjectionSource> {
        self.projections.get(&entity)
    }

    pub fn projection_of(&self, entity: EntityId) -> Option<(EntityId, &ProjectionSource)> {
        if let Some(source) = self.projections.get(&entity) {
            return Some((entity, source));
        }
        self.sketch
            .entities_using(entity)
            .into_iter()
            .find_map(|user| Some((user, self.projections.get(&user)?)))
    }
}

impl From<Sketch> for SketchFeature {
    fn from(sketch: Sketch) -> Self {
        Self {
            sketch,
            attachment: None,
            projections: BTreeMap::new(),
        }
    }
}

pub(crate) fn attached_plane(
    feature: &Feature,
    attachment: &SketchAttachment,
    inputs: &Inputs<'_>,
) -> Result<Plane, Failure> {
    match attachment {
        SketchAttachment::Face(face) => face_attached_plane(feature, face, inputs),

        SketchAttachment::Datum(datum) => {
            let name = inputs.document.body_label(*datum).unwrap_or_default();
            match inputs.features.get(datum).map(AsRef::as_ref) {
                Some(FeatureResult::Datum(DatumResult::Plane(plane))) => Ok(*plane),
                _ => Err(attach_failure(
                    AttachCause::PlaneUnavailable { name },
                    *datum,
                )),
            }
        }

        SketchAttachment::Frame { frame, plane } => {
            let name = inputs.document.body_label(*frame).unwrap_or_default();
            match inputs.features.get(frame).map(AsRef::as_ref) {
                Some(FeatureResult::Datum(DatumResult::Frame(placed))) => {
                    plane.in_frame(placed).ok_or_else(|| {
                        attach_failure(
                            AttachCause::FramePlaneUnplaced {
                                plane: plane.name().to_owned(),
                                name,
                            },
                            feature.id(),
                        )
                    })
                }

                _ => Err(attach_failure(
                    AttachCause::FrameUnavailable { name },
                    *frame,
                )),
            }
        }
    }
}

fn attach_failure(cause: AttachCause, fix: FeatureId) -> Failure {
    Failure::from(FeatureError::new(cause).fixing(FixTarget::Feature(fix)))
}

fn face_attached_plane(
    feature: &Feature,
    placed: &SketchFace,
    inputs: &Inputs<'_>,
) -> Result<Plane, Failure> {
    let body = placed.attachment.body;
    let body_name = inputs.document.body_label(body).unwrap_or_default();
    let Some(solid) = inputs.body(body) else {
        return Err(inputs.missing_body(body));
    };
    placed.resolve(solid).map_err(|error| {
        attach_failure(
            AttachCause::Face {
                error,
                body: body_name.clone(),
            },
            feature.id(),
        )
    })
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum AttachCause {
    PlaneUnavailable {
        name: String,
    },
    FramePlaneUnplaced {
        plane: String,
        name: String,
    },
    FrameUnavailable {
        name: String,
    },
    Face {
        error: AttachmentError,
        body: String,
    },
}

impl AttachCause {
    pub(crate) fn reason(&self) -> String {
        match self {
            Self::PlaneUnavailable { name } => {
                format!("The plane this sketch lies on, {name}, is not available.")
            }

            Self::FramePlaneUnplaced { plane, name } => {
                format!("The {plane} of {name} that this sketch lies on could not be placed.")
            }

            Self::FrameUnavailable { name } => {
                format!("The coordinate system this sketch lies on, {name}, is not available.")
            }

            Self::Face { error, body } => match error {
                AttachmentError::Missing => {
                    format!("The face this sketch lies on is no longer part of {body}.")
                }

                AttachmentError::Ambiguous => format!(
                    "The face of {body} that this sketch lies on was split into parts that no \
                     longer lie in one plane."
                ),

                AttachmentError::NotFlat => {
                    format!("The face of {body} that this sketch lies on is no longer flat.")
                }
            },
        }
    }

    pub(crate) fn remedy(&self) -> String {
        match self {
            Self::PlaneUnavailable { name } | Self::FrameUnavailable { name } => {
                format!("Fix {name} first, or place the sketch on another plane.")
            }

            Self::FramePlaneUnplaced { .. } => "Place the sketch on another plane.".to_owned(),

            Self::Face { .. } => {
                "Select a flat face and place the sketch on it from its row in the tree, or \
                 detach the sketch."
                    .to_owned()
            }
        }
    }
}

impl From<AttachCause> for Cause {
    fn from(cause: AttachCause) -> Self {
        Self::Attach(cause)
    }
}
