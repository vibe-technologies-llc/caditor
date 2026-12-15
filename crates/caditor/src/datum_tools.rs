use std::borrow::Cow;

use caditor_document::{
    AxisReference, CurveStation, Datum, DatumAxis, DatumFrame, DatumKind, DatumPlane, DatumPoint,
    DatumResult, Document, Edit, Evaluation, FaceTangent, Feature, FeatureId, FeatureKind,
    FeatureResult, PlaneReference, PlaneRotation, PlaneThrough, PointBy, PointReference,
    PrincipalAxis, PrincipalPlane, Transaction,
};
use caditor_geometry::{Aabb, Plane, Point3, Vector3};
use caditor_kernel::{
    EdgeName, EdgeReference, FaceReference, ReferenceError, Surface, VertexName, vertex_names,
};

use crate::{
    bodies, body_selection,
    commands::Reason,
    editing::{self, EditingCommand},
    measure,
    model::{Action, Model, Notice},
    queued::Pending,
    selection::{Pickable, Selection},
    sketch_placement::{self, AttachmentError, FaceChoice, StateError},
    solid_tools,
};

pub const DEFAULT_OFFSET: f64 = 10.0;
pub const DEFAULT_ANGLE: f64 = 45.0;
pub const SEVERAL_PLANES: &str =
    "Several planes or flat faces are selected; select only the one to use";

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum OneChoiceError {
    #[error("{}", SEVERAL_PLANES)]
    SeveralPlanes,
    #[error("Several points are selected; select only the one to use")]
    SeveralPoints,
    #[error("Several axes, straight edges or round faces are selected; select only the one to use")]
    SeveralAxes,
    #[error(
        "The selected datum is an axis, a point or a coordinate system; select a plane or flat face"
    )]
    DatumNotAPlane,
    #[error(
        "The selected datum plane comes later in the tree; select one made before this feature"
    )]
    DatumMadeLater,
}

impl Reason for OneChoiceError {
    fn reason(&self) -> Cow<'static, str> {
        Cow::Owned(self.to_string())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum UnusableSelection {
    #[error("{}", self.text())]
    FaceNeitherFlatNorRound,
    #[error("{}", self.text())]
    Face(AttachmentError),
    #[error("{}", self.text())]
    EdgeState(StateError),
    #[error("{}", self.text())]
    EdgeNeitherStraightNorRound,
    #[error("{}", self.text())]
    EdgeAmbiguous { edges: usize },
    #[error("{}", self.text())]
    CornerState(StateError),
    #[error("{}", self.text())]
    CornerNotFound,
    #[error("{}", self.text())]
    CornerAmbiguous { corners: usize },
    #[error("{}", self.text())]
    SketchPointLater,
    #[error("{}", self.text())]
    SketchEntityUnsupported,
    #[error("{}", self.text())]
    CoordinateSystemOrigin,
    #[error("{}", self.text())]
    AfterThisPoint,
}

impl UnusableSelection {
    fn pending(self) -> Option<Pending> {
        match self {
            Self::Face(error) => error.pending(),
            Self::EdgeState(state) | Self::CornerState(state) => state.face().pending(),
            _ => None,
        }
    }

    fn text(self) -> Cow<'static, str> {
        match self {
            Self::FaceNeitherFlatNorRound => {
                "The selected face is neither flat nor round, so it gives no plane or axis".into()
            }

            Self::Face(error) => error.reason(),
            Self::EdgeState(state) => state.edge().into(),

            Self::EdgeNeitherStraightNorRound => {
                "The selected edge is neither straight nor round, so it gives no axis or centre"
                    .into()
            }

            Self::EdgeAmbiguous { edges } => format!(
                "The selected edge is one of {edges} edges between the same faces here, and \
                 nothing tells them apart; select another edge"
            )
            .into(),
            Self::CornerState(state) => state.corner().into(),

            Self::CornerNotFound => {
                "The selected corner is not found where this datum sits in the tree".into()
            }

            Self::CornerAmbiguous { corners } => format!(
                "The selected corner is one of {corners} corners between the same faces here, \
                 and nothing tells them apart; select another corner"
            )
            .into(),

            Self::SketchPointLater => {
                "Only sketch points made before this datum can place it".into()
            }

            Self::SketchEntityUnsupported => {
                "Only sketch points and straight lines can place a datum".into()
            }

            Self::CoordinateSystemOrigin => {
                "Select one of the coordinate system's axes or planes rather than its origin".into()
            }

            Self::AfterThisPoint => {
                "The selected plane, axis or point comes after this point in the tree".into()
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DatumFromSelectionError {
    #[error("{}", self.text())]
    PlaneChoices,
    #[error("{}", self.text())]
    SeveralStartPlanes,
    #[error("{}", self.text())]
    SeveralTurnAxes,
    #[error("{}", self.text())]
    AxisChoices,
    #[error("{}", self.text())]
    PointChoices,
    #[error("{}", self.text())]
    FrameChoices,
    #[error(transparent)]
    Unusable(UnusableSelection),
}

impl Reason for DatumFromSelectionError {
    fn reason(&self) -> Cow<'static, str> {
        Cow::Owned(self.to_string())
    }

    fn pending(&self) -> Option<Pending> {
        match self {
            Self::Unusable(unusable) => unusable.pending(),
            _ => None,
        }
    }
}

impl DatumFromSelectionError {
    fn text(self) -> Cow<'static, str> {
        match self {
            Self::PlaneChoices => {
                "Select a plane or flat face to offset (and an axis to turn about), three \
                 points, two planes to lie midway between, an axis and a point, two lines in \
                 one plane, a round or curved edge to stand square to, or a curved face and a \
                 point to touch it nearest"
                    .into()
            }

            Self::SeveralStartPlanes => "Select only one plane or flat face to start from".into(),

            Self::SeveralTurnAxes => {
                "Select only one axis, straight edge or round face to turn about".into()
            }

            Self::AxisChoices => {
                "Select one axis, straight edge or round face, two planes or flat faces that \
                 cross, two points, a plane and a point to stand square on, or a curved face \
                 and a point to stand square to it nearest"
                    .into()
            }

            Self::PointChoices => {
                "Select one corner, round edge, sphere or torus, sketch point or datum point to \
                 place it at, a face to sit at its centre, a straight or curved edge to measure \
                 along, two points to sit midway between, two lines that cross, a line and a \
                 plane, or three planes"
                    .into()
            }

            Self::FrameChoices => {
                "Select at most one point for its origin, one axis or straight edge for its X \
                 axis and one plane or flat face for its XY plane"
                    .into()
            }

            Self::Unusable(unusable) => unusable.text(),
        }
    }
}

fn only<T: PartialEq>(
    candidates: impl Iterator<Item = T>,
    several: OneChoiceError,
) -> Result<Option<T>, OneChoiceError> {
    let mut found: Vec<T> = Vec::new();

    for candidate in candidates {
        if !found.contains(&candidate) {
            found.push(candidate);
        }
    }
    match found.len() {
        0 | 1 => Ok(found.pop()),
        _ => Err(several),
    }
}

pub fn only_plane(
    model: &Model,
    selection: &Selection,
    index: usize,
) -> Result<Option<PlaneReference>, OneChoiceError> {
    only(
        selection
            .iter()
            .filter_map(|pickable| plane_reference(model, pickable, index)),
        OneChoiceError::SeveralPlanes,
    )
}

pub fn only_point(
    model: &Model,
    selection: &Selection,
    index: usize,
) -> Result<Option<PointReference>, OneChoiceError> {
    only(
        selection
            .iter()
            .filter_map(|pickable| point_reference(model, pickable, index)),
        OneChoiceError::SeveralPoints,
    )
}

pub fn only_axis(
    model: &Model,
    selection: &Selection,
    index: usize,
) -> Result<Option<AxisReference>, OneChoiceError> {
    only(
        selection
            .iter()
            .filter_map(|pickable| axis_reference(model, pickable, index)),
        OneChoiceError::SeveralAxes,
    )
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChosenPlane {
    pub plane: PlaneReference,
    pub face: Option<Pickable>,
}

pub fn chosen_plane(
    model: &Model,
    selection: &Selection,
    index: usize,
) -> Result<Option<ChosenPlane>, OneChoiceError> {
    let document = model.document();
    let mut planes = Vec::new();

    for pickable in selection.iter() {
        match pickable {
            Pickable::Plane(plane) => planes.push(PlaneReference::Principal(plane)),

            Pickable::Datum(feature) if !is_datum(document, feature, DatumKind::Plane) => {
                return Err(OneChoiceError::DatumNotAPlane);
            }

            Pickable::Datum(feature) if !comes_before(document, feature, index) => {
                return Err(OneChoiceError::DatumMadeLater);
            }

            Pickable::Datum(feature) => planes.push(PlaneReference::Datum(feature)),

            Pickable::FramePlane { feature, .. } if !comes_before(document, feature, index) => {
                return Err(OneChoiceError::DatumMadeLater);
            }

            Pickable::FramePlane { feature, plane } => planes.push(PlaneReference::Frame {
                frame: feature,
                plane,
            }),
            _ => {}
        }
    }

    match planes.as_slice() {
        [plane] => {
            return Ok(Some(ChosenPlane {
                plane: plane.clone(),
                face: None,
            }));
        }

        [_, _, ..] => return Err(OneChoiceError::SeveralPlanes),
        [] => {}
    }

    let faces: Vec<ChosenPlane> = selection
        .iter()
        .filter(|pickable| matches!(pickable, Pickable::Face { .. }))
        .filter_map(|face| {
            Some(ChosenPlane {
                plane: plane_reference(model, face, index)?,
                face: Some(face),
            })
        })
        .collect();
    match faces.as_slice() {
        [] => Ok(None),
        [face] => Ok(Some(face.clone())),
        [_, _, ..] => Err(OneChoiceError::SeveralPlanes),
    }
}

pub fn result(evaluation: &Evaluation, feature: FeatureId) -> Option<DatumResult> {
    evaluation
        .feature(feature)?
        .result
        .as_deref()
        .and_then(FeatureResult::datum)
        .copied()
}

pub fn plane_middle(
    document: &Document,
    evaluation: &Evaluation,
    feature: FeatureId,
    plane: &Plane,
) -> Option<Point3> {
    let FeatureKind::Datum(Datum::Plane(DatumPlane {
        base: PlaneReference::Face(attachment),
        ..
    })) = &document.feature(feature)?.kind
    else {
        return None;
    };
    let solid = evaluation
        .body_seen_by(feature, attachment.body)
        .or_else(|| evaluation.body(attachment.body))?;

    let faces = match attachment.face.resolve(solid) {
        Ok(face) => vec![face],
        Err(ReferenceError::Ambiguous(pieces)) => pieces,
        Err(ReferenceError::Missing) => return None,
    };
    let middle = faces
        .into_iter()
        .flat_map(|face| body_selection::face_boundary(solid, face))
        .filter_map(|edge| solid.edge(edge))
        .map(|edge| edge.curve().bounding_box(edge.interval()))
        .reduce(Aabb::union)?
        .center();
    Some(middle - plane.normal() * plane.signed_distance(middle))
}

pub fn frames_before(document: &Document, before: usize) -> Vec<FeatureId> {
    document
        .features()
        .take(before)
        .filter(|candidate| candidate.kind.datum().is_some_and(Datum::is_frame))
        .map(Feature::id)
        .collect()
}

pub fn listed_planes(document: &Document, feature: FeatureId) -> Vec<PlaneReference> {
    let before = document.feature_index(feature).unwrap_or(usize::MAX);
    planes_within(document, before)
}

pub fn listed_planes_at_the_bar(document: &Document) -> Vec<PlaneReference> {
    planes_within(document, document.bar_index())
}

fn planes_within(document: &Document, limit: usize) -> Vec<PlaneReference> {
    let earlier = || {
        document
            .features()
            .take(limit)
            .filter(|candidate| !candidate.suppressed)
    };
    let datums = earlier()
        .filter(|candidate| is_plane(document, candidate.id()))
        .map(|datum| PlaneReference::Datum(datum.id()));
    let frames = earlier()
        .filter(|candidate| candidate.kind.datum().is_some_and(Datum::is_frame))
        .flat_map(|frame| {
            PrincipalPlane::ALL.map(|plane| PlaneReference::Frame {
                frame: frame.id(),
                plane,
            })
        });
    PrincipalPlane::ALL
        .into_iter()
        .map(PlaneReference::Principal)
        .chain(datums)
        .chain(frames)
        .collect()
}

pub fn plane_pickable(plane: &PlaneReference) -> Option<Pickable> {
    match plane {
        PlaneReference::Principal(plane) => Some(Pickable::Plane(*plane)),
        PlaneReference::Datum(feature) => Some(Pickable::Datum(*feature)),
        PlaneReference::Frame { frame, plane } => Some(Pickable::FramePlane {
            feature: *frame,
            plane: *plane,
        }),
        PlaneReference::Face(_) => None,
    }
}

pub fn is_plane(document: &Document, feature: FeatureId) -> bool {
    is_datum(document, feature, DatumKind::Plane)
}

pub fn is_axis_or_point(document: &Document, feature: FeatureId) -> bool {
    is_datum(document, feature, DatumKind::Axis) || is_datum(document, feature, DatumKind::Point)
}

fn is_datum(document: &Document, feature: FeatureId, kind: DatumKind) -> bool {
    document
        .feature(feature)
        .and_then(|feature| feature.kind.datum())
        .is_some_and(|datum| datum.kind() == kind)
}

fn comes_before(document: &Document, feature: FeatureId, index: usize) -> bool {
    document
        .feature_index(feature)
        .is_some_and(|position| position < index)
}

pub fn plane_reference(model: &Model, pickable: Pickable, index: usize) -> Option<PlaneReference> {
    let document = model.document();
    match pickable {
        Pickable::Plane(plane) => Some(PlaneReference::Principal(plane)),

        Pickable::Datum(feature)
            if is_datum(document, feature, DatumKind::Plane)
                && comes_before(document, feature, index) =>
        {
            Some(PlaneReference::Datum(feature))
        }

        Pickable::FramePlane { feature, plane } if comes_before(document, feature, index) => {
            Some(PlaneReference::Frame {
                frame: feature,
                plane,
            })
        }

        Pickable::FramePlane { .. } => None,

        pickable => {
            let choice = FaceChoice::of(pickable)?;
            let (attachment, _) = sketch_placement::attachment_at(model, choice, index).ok()?;
            Some(PlaneReference::Face(attachment))
        }
    }
}

pub fn axis_reference(model: &Model, pickable: Pickable, index: usize) -> Option<AxisReference> {
    let document = model.document();
    let evaluation = model.evaluation();
    match pickable {
        Pickable::Axis(axis) => Some(AxisReference::Principal(axis.principal())),

        Pickable::Datum(feature)
            if is_datum(document, feature, DatumKind::Axis)
                && comes_before(document, feature, index) =>
        {
            Some(AxisReference::Datum(feature))
        }

        Pickable::FrameAxis { feature, axis } if comes_before(document, feature, index) => {
            Some(AxisReference::Frame {
                frame: feature,
                axis,
            })
        }

        Pickable::Edge { body, edge } => {
            let shown = bodies::shown(evaluation, body)?;
            let reference = EdgeReference::capture(&shown.solid, bodies::find_edge(shown, edge)?)?;
            let state = sketch_placement::body_state_before(model, body, index).ok()?;
            AxisReference::capture_edge(body, state, reference.resolve(state).ok()?)
        }

        Pickable::Face { body, face } => {
            let shown = bodies::shown(evaluation, body)?;
            let reference = FaceReference::capture(&shown.solid, bodies::find_face(shown, face)?)?;
            let state = sketch_placement::body_state_before(model, body, index).ok()?;
            AxisReference::capture_face(body, state, reference.resolve(state).ok()?)
        }

        Pickable::SketchEntity { feature, entity } if comes_before(document, feature, index) => {
            let sketch = document.feature(feature)?.kind.sketch()?;

            sketch.line_endpoints(entity)?;
            Some(AxisReference::Sketch {
                sketch: feature,
                entity,
            })
        }

        _ => None,
    }
}

pub fn point_reference(model: &Model, pickable: Pickable, index: usize) -> Option<PointReference> {
    let document = model.document();
    match pickable {
        Pickable::Origin => Some(PointReference::Origin),

        Pickable::Datum(feature)
            if is_datum(document, feature, DatumKind::Point)
                && comes_before(document, feature, index) =>
        {
            Some(PointReference::Datum(feature))
        }

        Pickable::Datum(feature)
            if is_datum(document, feature, DatumKind::Frame)
                && comes_before(document, feature, index) =>
        {
            Some(PointReference::Frame(feature))
        }

        Pickable::Vertex { body, vertex } => {
            let state = sketch_placement::body_state_before(model, body, index).ok()?;
            let named = vertex_names(state)
                .iter()
                .filter(|(_, name)| **name == vertex.name)
                .count();
            (named == 1).then_some(PointReference::Vertex {
                body,
                vertex: vertex.name,
            })
        }

        Pickable::Edge { body, edge } => {
            let shown = bodies::shown(model.evaluation(), body)?;
            let reference = EdgeReference::capture(&shown.solid, bodies::find_edge(shown, edge)?)?;
            let state = sketch_placement::body_state_before(model, body, index).ok()?;
            PointReference::capture_centre(body, state, reference.resolve(state).ok()?)
        }

        Pickable::Face { body, face } => {
            let shown = bodies::shown(model.evaluation(), body)?;
            let reference = FaceReference::capture(&shown.solid, bodies::find_face(shown, face)?)?;
            let state = sketch_placement::body_state_before(model, body, index).ok()?;
            PointReference::capture_surface_centre(body, state, reference.resolve(state).ok()?)
        }

        Pickable::SketchEntity { feature, entity } if comes_before(document, feature, index) => {
            let sketch = document.feature(feature)?.kind.sketch()?;

            sketch.point(entity)?;
            Some(PointReference::Sketch {
                sketch: feature,
                entity,
            })
        }

        _ => None,
    }
}

fn face_before(
    model: &Model,
    body: FeatureId,
    face: bodies::FaceKey,
    index: usize,
) -> Option<(FaceReference, Surface)> {
    let shown = bodies::shown(model.evaluation(), body)?;
    let reference = FaceReference::capture(&shown.solid, bodies::find_face(shown, face)?)?;
    let state = sketch_placement::body_state_before(model, body, index).ok()?;

    let id = reference.resolve(state).ok()?;
    let surface = state.face(id)?.surface().clone();
    Some((FaceReference::capture(state, id)?, surface))
}

pub fn face_surface(
    model: &Model,
    body: FeatureId,
    face: &FaceReference,
    index: usize,
) -> Option<Surface> {
    let state = sketch_placement::body_state_before(model, body, index).ok()?;
    Some(state.face(face.resolve(state).ok()?)?.surface().clone())
}

pub fn is_round_edge(model: &Model, body: FeatureId, edge: &EdgeReference, index: usize) -> bool {
    let Ok(state) = sketch_placement::body_state_before(model, body, index) else {
        return false;
    };
    let Ok(id) = edge.resolve(state) else {
        return false;
    };
    PointReference::capture_centre(body, state, id).is_some()
}

fn face_tangent(model: &Model, selection: &Selection, index: usize) -> Option<FaceTangent> {
    let picked = selection.in_pick_order();
    let [first, second] = picked.as_slice() else {
        return None;
    };
    [(*first, *second), (*second, *first)]
        .into_iter()
        .find_map(|(face, other)| {
            let Pickable::Face { body, face } = face else {
                return None;
            };

            let (reference, surface) = face_before(model, body, face, index)?;

            if matches!(surface, Surface::Plane(_)) {
                return None;
            }
            Some(FaceTangent {
                body,
                face: reference,
                toward: point_reference(model, other, index)?,
            })
        })
}

fn face_centre(model: &Model, pickable: Pickable, index: usize) -> Option<PointBy> {
    let Pickable::Face { body, face } = pickable else {
        return None;
    };

    let (face, _) = face_before(model, body, face, index)?;
    Some(PointBy::FaceCentre { body, face })
}

fn curve_station(model: &Model, pickable: Pickable, index: usize) -> Option<CurveStation> {
    let Pickable::Edge { body, edge } = pickable else {
        return None;
    };
    let shown = bodies::shown(model.evaluation(), body)?;

    let reference = EdgeReference::capture(&shown.solid, bodies::find_edge(shown, edge)?)?;
    let state = sketch_placement::body_state_before(model, body, index).ok()?;
    CurveStation::capture(
        body,
        state,
        reference.resolve(state).ok()?,
        model.length_unit().default_length(0.0),
    )
}

fn only_pickable(selection: &Selection) -> Option<Pickable> {
    let mut picked = selection.iter();

    let first = picked.next()?;
    picked.next().is_none().then_some(first)
}

struct Chosen {
    planes: Vec<PlaneReference>,
    axes: Vec<AxisReference>,
    points: Vec<PointReference>,
    unusable: Option<UnusableSelection>,
}

fn chosen(model: &Model, selection: &Selection, index: usize) -> Chosen {
    let mut planes = Vec::new();
    let mut axes = Vec::new();
    let mut points = Vec::new();
    let mut unusable = None;

    for pickable in selection.iter() {
        if let Some(plane) = plane_reference(model, pickable, index) {
            planes.push(plane);
        } else if let Some(axis) = axis_reference(model, pickable, index) {
            axes.push(axis);
        } else if let Some(point) = point_reference(model, pickable, index) {
            points.push(point);
        } else if let Some(reason) = why_unusable(model, pickable, index) {
            unusable.get_or_insert(reason);
        }
    }
    Chosen {
        planes,
        axes,
        points,
        unusable,
    }
}

fn why_unusable(model: &Model, pickable: Pickable, index: usize) -> Option<UnusableSelection> {
    let state = |body| sketch_placement::body_state_before(model, body, index).err();
    match pickable {
        Pickable::Face { body, face } => {
            match sketch_placement::attachment_at(model, FaceChoice { body, face }, index) {
                Err(sketch_placement::AttachmentError::NotFlat) => {
                    Some(UnusableSelection::FaceNeitherFlatNorRound)
                }

                Err(error) => Some(UnusableSelection::Face(error)),
                Ok(_) => None,
            }
        }

        Pickable::Edge { body, edge } => Some(match state(body) {
            Some(error) => UnusableSelection::EdgeState(error),
            None => unusable_edge(model, body, edge, index),
        }),
        Pickable::Vertex { body, vertex } => Some(match state(body) {
            Some(error) => UnusableSelection::CornerState(error),
            None => unusable_corner(model, body, vertex.name, index),
        }),

        Pickable::SketchEntity { feature, .. } => {
            Some(if comes_before(model.document(), feature, index) {
                UnusableSelection::SketchEntityUnsupported
            } else {
                UnusableSelection::SketchPointLater
            })
        }

        Pickable::Datum(feature) if is_datum(model.document(), feature, DatumKind::Frame) => {
            Some(UnusableSelection::CoordinateSystemOrigin)
        }

        Pickable::Datum(_) | Pickable::FrameAxis { .. } | Pickable::FramePlane { .. } => {
            Some(UnusableSelection::AfterThisPoint)
        }

        _ => None,
    }
}

fn unusable_edge(
    model: &Model,
    body: FeatureId,
    edge: EdgeName,
    index: usize,
) -> UnusableSelection {
    let resolved = bodies::shown(model.evaluation(), body)
        .and_then(|shown| EdgeReference::capture(&shown.solid, bodies::find_edge(shown, edge)?))
        .zip(sketch_placement::body_state_before(model, body, index).ok())
        .map(|(reference, state)| reference.resolve(state));
    match resolved {
        Some(Err(ReferenceError::Missing)) => UnusableSelection::EdgeState(StateError::MadeAfter),

        Some(Err(ReferenceError::Ambiguous(edges))) => {
            UnusableSelection::EdgeAmbiguous { edges: edges.len() }
        }

        Some(Ok(_)) | None => UnusableSelection::EdgeNeitherStraightNorRound,
    }
}

fn unusable_corner(
    model: &Model,
    body: FeatureId,
    vertex: VertexName,
    index: usize,
) -> UnusableSelection {
    let named = sketch_placement::body_state_before(model, body, index).map_or(0, |state| {
        vertex_names(state)
            .values()
            .filter(|name| **name == vertex)
            .count()
    });
    match named {
        0 | 1 => UnusableSelection::CornerNotFound,
        corners => UnusableSelection::CornerAmbiguous { corners },
    }
}

pub fn plane_from_selection(
    model: &Model,
    selection: &Selection,
    index: usize,
) -> Result<Datum, DatumFromSelectionError> {
    match (
        plane_by_references(model, selection, index),
        face_tangent(model, selection, index),
    ) {
        (Err(_), Some(tangent)) => Ok(Datum::PlaneThrough(PlaneThrough::TangentAt(Box::new(
            tangent,
        )))),
        (chosen, _) => chosen,
    }
}

fn plane_by_references(
    model: &Model,
    selection: &Selection,
    index: usize,
) -> Result<Datum, DatumFromSelectionError> {
    if let Some(station) = only_pickable(selection)
        .filter(|pickable| axis_reference(model, *pickable, index).is_none())
        .and_then(|pickable| curve_station(model, pickable, index))
    {
        return Ok(Datum::PlaneThrough(PlaneThrough::SquareToCurve(Box::new(
            station,
        ))));
    }

    let Chosen {
        planes,
        axes,
        points,
        unusable,
    } = chosen(model, selection, index);

    if let Some(unusable) = unusable {
        return Err(DatumFromSelectionError::Unusable(unusable));
    }

    match (planes.as_slice(), axes.as_slice(), points.as_slice()) {
        ([], [first, second], []) => {
            return Ok(Datum::PlaneThrough(PlaneThrough::Lines(
                first.clone(),
                second.clone(),
            )));
        }

        ([], [], [first, second, third]) => {
            return Ok(Datum::PlaneThrough(PlaneThrough::Points([
                first.clone(),
                second.clone(),
                third.clone(),
            ])));
        }

        ([first, second], [], []) => {
            return Ok(Datum::PlaneThrough(PlaneThrough::Midway(
                first.clone(),
                second.clone(),
            )));
        }

        ([], [axis], [point]) => {
            return Ok(Datum::PlaneThrough(PlaneThrough::AxisAndPoint(
                axis.clone(),
                point.clone(),
            )));
        }

        (_, _, [_, ..]) => return Err(DatumFromSelectionError::PlaneChoices),
        _ => {}
    }

    if planes.len() > 1 {
        return Err(DatumFromSelectionError::SeveralStartPlanes);
    }

    if axes.len() > 1 {
        return Err(DatumFromSelectionError::SeveralTurnAxes);
    }

    if planes.is_empty() && axes.is_empty() && !selection.is_empty() {
        return Err(DatumFromSelectionError::PlaneChoices);
    }

    let base = planes
        .into_iter()
        .next()
        .unwrap_or(PlaneReference::Principal(PrincipalPlane::Xy));
    let rotation = axes.into_iter().next().map(|axis| PlaneRotation {
        axis,
        angle: solid_tools::degrees(DEFAULT_ANGLE),
    });
    let offset = if rotation.is_some() {
        0.0
    } else {
        DEFAULT_OFFSET
    };
    Ok(Datum::Plane(DatumPlane {
        base,
        rotation,
        offset: model.length_unit().default_length(offset),
    }))
}

pub fn axis_from_selection(
    model: &Model,
    selection: &Selection,
    index: usize,
) -> Result<DatumAxis, DatumFromSelectionError> {
    match (
        axis_by_references(model, selection, index),
        face_tangent(model, selection, index),
    ) {
        (Err(_), Some(tangent)) => Ok(DatumAxis::SquareToFace(Box::new(tangent))),
        (chosen, _) => chosen,
    }
}

fn axis_by_references(
    model: &Model,
    selection: &Selection,
    index: usize,
) -> Result<DatumAxis, DatumFromSelectionError> {
    let Chosen {
        planes,
        axes,
        points,
        unusable,
    } = chosen(model, selection, index);

    if let Some(unusable) = unusable {
        return Err(DatumFromSelectionError::Unusable(unusable));
    }
    match (planes.as_slice(), axes.as_slice(), points.as_slice()) {
        ([], [axis], []) => Ok(DatumAxis::Along(axis.clone())),
        ([first, second], [], []) => Ok(DatumAxis::Intersection(first.clone(), second.clone())),
        ([], [], [first, second]) => Ok(DatumAxis::Points(first.clone(), second.clone())),
        ([plane], [], [point]) => Ok(DatumAxis::NormalTo(plane.clone(), point.clone())),
        _ => Err(DatumFromSelectionError::AxisChoices),
    }
}

pub fn point_from_selection(
    model: &Model,
    selection: &Selection,
    index: usize,
) -> Result<Datum, DatumFromSelectionError> {
    let unit = model.length_unit();
    let placed = |base| {
        Datum::Point(DatumPoint {
            base,
            offset: [0.0; 3].map(|value| unit.default_length(value)),
        })
    };

    if let Some(pickable) = only_pickable(selection) {
        if matches!(pickable, Pickable::Face { .. })
            && let Some(centre) = point_reference(model, pickable, index)
        {
            return Ok(placed(centre));
        }

        if let Some(centre) = face_centre(model, pickable, index) {
            return Ok(Datum::PointBy(centre));
        }

        if matches!(pickable, Pickable::Edge { .. })
            && point_reference(model, pickable, index).is_none()
            && let Some(station) = curve_station(model, pickable, index)
        {
            return Ok(Datum::PointBy(PointBy::Along(Box::new(station))));
        }
    }

    let Chosen {
        planes,
        axes,
        points,
        unusable,
    } = chosen(model, selection, index);

    if let Some(unusable) = unusable {
        return Err(DatumFromSelectionError::Unusable(unusable));
    }
    match (planes.as_slice(), axes.as_slice(), points.as_slice()) {
        ([], [first, second], []) => Ok(Datum::PointBy(PointBy::LinesCross(
            first.clone(),
            second.clone(),
        ))),
        ([plane], [axis], []) => Ok(Datum::PointBy(PointBy::AxisAndPlane(
            axis.clone(),
            plane.clone(),
        ))),
        ([first, second, third], [], []) => Ok(Datum::PointBy(PointBy::ThreePlanes([
            first.clone(),
            second.clone(),
            third.clone(),
        ]))),
        ([], [], []) if selection.is_empty() => Ok(placed(PointReference::Origin)),
        ([], [], [point]) => Ok(placed(point.clone())),
        ([], [], [first, second]) => Ok(Datum::PointBy(PointBy::Midway(
            first.clone(),
            second.clone(),
        ))),
        _ => Err(DatumFromSelectionError::PointChoices),
    }
}

fn steepness(along: Vector3, normal: Option<Vector3>) -> f64 {
    normal.map_or(0.0, |normal| {
        along
            .normalize_or_zero()
            .dot(normal.normalize_or_zero())
            .abs()
    })
}

pub fn least_steep<T: Copy>(
    choices: impl IntoIterator<Item = (T, Vector3)>,
    other: Option<Vector3>,
) -> Option<T> {
    choices
        .into_iter()
        .map(|(choice, along)| (choice, steepness(along, other)))
        .fold(None, |best: Option<(T, f64)>, (choice, steep)| match best {
            Some((_, least)) if least <= steep => best,
            _ => Some((choice, steep)),
        })
        .map(|(choice, _)| choice)
}

pub fn frame_from_selection(
    model: &Model,
    selection: &Selection,
    index: usize,
) -> Result<Datum, DatumFromSelectionError> {
    let mut origin = None;
    let mut x_axis = None;
    let mut plane = None;

    for pickable in selection.iter() {
        let direction = || measure::direction_of(model, pickable);
        if let Some(found) = plane_reference(model, pickable, index) {
            if plane.replace((found, direction())).is_some() {
                return Err(DatumFromSelectionError::FrameChoices);
            }
        } else if let Some(found) = axis_reference(model, pickable, index) {
            if x_axis.replace((found, direction())).is_some() {
                return Err(DatumFromSelectionError::FrameChoices);
            }
        } else if let Some(found) = point_reference(model, pickable, index) {
            if origin.replace(found).is_some() {
                return Err(DatumFromSelectionError::FrameChoices);
            }
        } else if let Some(unusable) = why_unusable(model, pickable, index) {
            return Err(DatumFromSelectionError::Unusable(unusable));
        }
    }

    let normal = plane.as_ref().and_then(|(_, normal)| *normal);
    let along = x_axis.as_ref().and_then(|(_, along)| *along);
    let x_axis = x_axis.map(|(axis, _)| axis).unwrap_or_else(|| {
        let flattest = least_steep(
            PrincipalAxis::ALL.map(|axis| (axis, axis.direction())),
            normal,
        );
        AxisReference::Principal(flattest.unwrap_or(PrincipalAxis::X))
    });
    let plane = plane.map(|(plane, _)| plane).unwrap_or_else(|| {
        let holding = least_steep(
            PrincipalPlane::ALL.map(|plane| (plane, plane.plane().normal())),
            along,
        );
        PlaneReference::Principal(holding.unwrap_or(PrincipalPlane::Xy))
    });
    Ok(Datum::Frame(Box::new(DatumFrame {
        origin: origin.unwrap_or(PointReference::Origin),
        x_axis,
        plane,
        reverse_x: false,
        reverse_z: false,
    })))
}

pub fn create(document: &Document, datum: Datum) -> (Transaction, FeatureId) {
    let name = editing::next_feature_name(document, datum.title());
    let mut transaction = document.transaction(format!("Create {name}"));

    let feature = transaction.add_feature(name, FeatureKind::Datum(datum));
    (transaction.finish(), feature)
}

pub fn create_actions(document: &Document, datum: Datum) -> Vec<Action> {
    let title = datum.title();
    let (transaction, feature) = create(document, datum);

    if let Err(error) = document.check(&transaction) {
        return vec![Action::Inform(Notice::warning(format!(
            "{title}: {error}."
        )))];
    }
    vec![
        Action::Apply(transaction),
        Action::Editing(EditingCommand::OpenSolid(feature)),
    ]
}

pub fn edit(document: &Document, feature: FeatureId, datum: Datum) -> Option<Transaction> {
    let name = &document.feature(feature)?.name;
    let mut fields: Vec<(&str, &caditor_expression::Expression)> = Vec::new();

    match &datum {
        Datum::Plane(plane) => {
            fields.push(("Offset", &plane.offset));

            if let Some(rotation) = &plane.rotation {
                fields.push(("Angle", &rotation.angle));
            }
        }

        Datum::PlaneThrough(PlaneThrough::SquareToCurve(station))
        | Datum::PointBy(PointBy::Along(station)) => {
            fields.push(("Distance along", &station.distance));
        }

        Datum::Point(point) => {
            for (caption, offset) in ["Offset X", "Offset Y", "Offset Z"]
                .into_iter()
                .zip(point.offset.iter())
            {
                fields.push((caption, offset));
            }
        }

        Datum::PlaneThrough(_) | Datum::Axis(_) | Datum::PointBy(_) | Datum::Frame(_) => {}
    }

    let transaction = Transaction::single(
        format!("Edit {name}"),
        Edit::SetFeatureKind {
            id: feature,
            kind: FeatureKind::Datum(datum.clone()),
        },
    );
    Some(document.carrying_owners(transaction, feature, fields))
}
