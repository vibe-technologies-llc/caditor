use caditor_geometry::{Aabb, Plane, Vector3};
use caditor_kernel::{FaceId, HiddenLineView, ReferenceError, Solid};

use crate::{
    attachment::AttachmentError,
    document::Document,
    drawing_views::{DrawingViewError, ViewLines, lines_seen},
    drawings::{AuxiliaryView, DrawnView},
    recompute::Evaluation,
    tolerance,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResolvedAuxiliary {
    pub face: Plane,
}

impl ResolvedAuxiliary {
    pub fn look_and_up(&self, auxiliary: &AuxiliaryView) -> (Vector3, Vector3) {
        auxiliary.look_and_up(self.face.normal())
    }
}

fn face_bounds(solid: &Solid, face: FaceId) -> Option<Aabb> {
    solid
        .face(face)?
        .loops()
        .iter()
        .filter_map(|id| solid.face_loop(*id))
        .flat_map(|face_loop| face_loop.coedges())
        .filter_map(|coedge| solid.coedge(*coedge))
        .filter_map(|coedge| solid.edge(coedge.edge()))
        .map(|edge| edge.curve().bounding_box(edge.interval()))
        .reduce(Aabb::union)
}

fn face_middle(plane: Plane, solid: &Solid, faces: &[FaceId]) -> Plane {
    faces
        .iter()
        .filter_map(|face| face_bounds(solid, *face))
        .reduce(Aabb::union)
        .map(|bounds| plane.to_world(plane.to_local(bounds.center())))
        .filter(|middle| middle.is_finite())
        .and_then(|middle| Plane::new(middle, plane.normal()))
        .unwrap_or(plane)
}

impl AuxiliaryView {
    pub fn resolve(
        &self,
        document: &Document,
        evaluation: &Evaluation,
    ) -> Result<ResolvedAuxiliary, DrawingViewError> {
        let body = self.face.body;
        let name = document
            .feature(body)
            .map(|feature| feature.name.clone())
            .ok_or(DrawingViewError::AuxiliaryBodyMissing)?;

        let solid = evaluation
            .body_result(body)
            .and_then(|result| result.solid())
            .map(|result| &result.solid)
            .ok_or_else(|| DrawingViewError::AuxiliaryBodyNotBuilt { name: name.clone() })?;

        let plane = self.face.resolve(solid).map_err(|error| match error {
            AttachmentError::Missing => DrawingViewError::AuxiliaryFaceLost { name: name.clone() },
            AttachmentError::Ambiguous => {
                DrawingViewError::AuxiliaryFaceAmbiguous { name: name.clone() }
            }
            AttachmentError::NotFlat => {
                DrawingViewError::AuxiliaryFaceNotFlat { name: name.clone() }
            }
        })?;
        let faces = match self.face.face.resolve(solid) {
            Ok(face) => vec![face],
            Err(ReferenceError::Ambiguous(candidates)) => candidates,
            Err(ReferenceError::Missing) => Vec::new(),
        };

        let (look, _) = self.parent.look_and_up();

        if !tolerance::perpendicular(plane.normal(), look) {
            return Err(DrawingViewError::AuxiliaryFaceFacesParent { view: self.parent });
        }
        Ok(ResolvedAuxiliary {
            face: face_middle(plane, solid, &faces),
        })
    }
}

pub fn auxiliary_view(
    auxiliary: &AuxiliaryView,
    resolved: ResolvedAuxiliary,
    solids: &[&Solid],
) -> Result<ViewLines, DrawingViewError> {
    if solids.is_empty() {
        return Err(DrawingViewError::NoBodies);
    }

    let (look, up) = resolved.look_and_up(auxiliary);

    let looking = HiddenLineView::new(look, up)?;
    lines_seen(DrawnView::Auxiliary(auxiliary.letter), &looking, solids)
}
