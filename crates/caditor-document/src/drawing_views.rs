use std::{
    collections::BTreeMap,
    panic::{self, AssertUnwindSafe},
    sync::Arc,
};

use caditor_expression::EvalError;
use caditor_geometry::{Aabb, Aabb2, Plane, Point2, Vector3};
use caditor_kernel::{
    BooleanError, FaceName, GeometryError, HiddenLineError, HiddenLineView, MeshQuality, Solid,
    Surface, ViewEdgeKind, ViewPiece, ViewSource, Visibility, hidden_lines,
};
use thiserror::Error;

use crate::{
    document::{Document, FeatureId},
    drawing_clip::Clip,
    drawing_sheet::{CutArm, CutStep, SheetCut},
    drawings::{Drawing, DrawnView, StandardView, SymmetryAxis},
    recompute::{Evaluation, FeatureResult},
    split::HalfSpaceError,
};

#[derive(Clone, Debug, PartialEq, Error)]
pub enum DrawingViewError {
    #[error("there is no body to draw")]
    NoBodies,
    #[error("working out the lines was stopped")]
    Cancelled,
    #[error("its lines could not be worked out from these bodies")]
    Lines(HiddenLineError),
    #[error("working out its lines failed unexpectedly")]
    Panicked,
    #[error("the cutting plane passes through none of the bodies")]
    PlaneMisses,
    #[error("the cutting plane could not be placed across a body: {0}")]
    CuttingSpace(HalfSpaceError),
    #[error("a body could not be cut along the plane: {0}")]
    Cut(BooleanError),
    #[error("where it cuts could not be worked out: {0}")]
    Offset(EvalError),
    #[error(
        "the plane is more than {} mm from the origin",
        crate::drawings::MAX_SECTION_OFFSET
    )]
    OffsetOutOfRange,
    #[error("where it cuts beyond step {step} could not be worked out: {error}")]
    StepOffset { step: usize, error: EvalError },
    #[error(
        "the plane beyond step {step} is more than {} mm from the origin",
        crate::drawings::MAX_SECTION_OFFSET
    )]
    StepOffsetOutOfRange { step: usize },
    #[error("the angle its second plane turns by could not be worked out: {0}")]
    ArmAngle(EvalError),
    #[error(
        "its second plane must turn by an angle between 0° and {}°, both left out",
        crate::drawings::MAX_ARM_ANGLE
    )]
    ArmAngleOutOfRange,
    #[error("the cut along its second plane could not be turned onto the first: {0}")]
    ArmTurned(GeometryError),
    #[error("the datum plane it cuts along is no longer in the model")]
    DatumMissing,
    #[error("“{name}”, which it cuts along, is not a datum plane")]
    DatumNotPlane { name: String },
    #[error("the datum plane “{name}” it cuts along is not built")]
    DatumNotBuilt { name: String },
    #[error(
        "the {} view sees the datum plane “{name}” face on rather than as a line",
        view.name().to_lowercase()
    )]
    DatumFacesParent { name: String, view: StandardView },
    #[error("the body whose face it cuts along is no longer in the model")]
    SectionBodyMissing,
    #[error("“{name}”, the body whose face it cuts along, is not built")]
    SectionBodyNotBuilt { name: String },
    #[error("the face it cuts along is no longer on “{name}”")]
    SectionFaceLost { name: String },
    #[error("“{name}” has several faces it could cut along")]
    SectionFaceAmbiguous { name: String },
    #[error("the face of “{name}” it cuts along is no longer flat")]
    SectionFaceNotFlat { name: String },
    #[error(
        "the {} view sees the face of “{name}” it cuts along face on rather than as a line",
        view.name().to_lowercase()
    )]
    SectionFaceFacesParent { name: String, view: StandardView },
    #[error("the body its face is on is no longer in the model")]
    AuxiliaryBodyMissing,
    #[error("“{name}”, the body its face is on, is not built")]
    AuxiliaryBodyNotBuilt { name: String },
    #[error("the face it looks square to is no longer on “{name}”")]
    AuxiliaryFaceLost { name: String },
    #[error("“{name}” has several faces it could look square to")]
    AuxiliaryFaceAmbiguous { name: String },
    #[error("the face of “{name}” it looks square to is no longer flat")]
    AuxiliaryFaceNotFlat { name: String },
    #[error(
        "the {} view no longer sees the face it looks square to as a line",
        view.name().to_lowercase()
    )]
    AuxiliaryFaceFacesParent { view: StandardView },
    #[error("the body its face is on is not drawn, so a partial view has nothing to show")]
    PartialFaceNotDrawn,
    #[error("the view it enlarges could not be drawn")]
    ParentFailed,
    #[error("the view it enlarges is not on the sheet")]
    ParentNotDrawn,
    #[error("its crop holds none of its lines")]
    CropHoldsNothing,
}

impl From<HiddenLineError> for DrawingViewError {
    fn from(error: HiddenLineError) -> Self {
        match error {
            HiddenLineError::Cancelled(_) => Self::Cancelled,
            other => Self::Lines(other),
        }
    }
}

impl StandardView {
    pub fn look_and_up(self) -> (Vector3, Vector3) {
        match self {
            Self::Front => (Vector3::Y, Vector3::Z),
            Self::Top => (-Vector3::Z, Vector3::Y),
            Self::Right => (-Vector3::X, Vector3::Z),
            Self::Left => (Vector3::X, Vector3::Z),
            Self::Isometric => (Vector3::new(-1.0, 1.0, -1.0), Vector3::Z),
        }
    }

    pub fn hidden_line_view(self) -> Result<HiddenLineView, HiddenLineError> {
        let (look, up) = self.look_and_up();
        HiddenLineView::new(look, up)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct HatchRegion {
    pub edges: Vec<(Point2, Point2)>,
    pub angle: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SymmetryLine {
    pub axis: SymmetryAxis,
    pub at: f64,
    pub plane: Plane,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SectionLines {
    pub cutting: Plane,
    pub hatching: Vec<HatchRegion>,
    pub symmetry: Option<SymmetryLine>,
    pub steps: Vec<CutStep>,
    pub arm: Option<CutArm>,
}

impl SectionLines {
    pub fn sheet_cut(&self) -> SheetCut {
        SheetCut {
            plane: self.cutting,
            half: self.symmetry.map(|symmetry| symmetry.plane),
            steps: self.steps.clone(),
            arm: self.arm,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ViewLines {
    pub view: DrawnView,
    pub pieces: Vec<ViewPiece>,
    pub bounds: Option<Aabb2>,
    pub undecided: usize,
    pub section: Option<SectionLines>,
    pub clip: Option<Clip>,
    pub cylinder_radii: CylinderRadii,
    pub uncropped: Option<Arc<ViewLines>>,
    pub breaks: Vec<ViewPiece>,
}

pub type CylinderRadii = BTreeMap<FaceName, f64>;

impl ViewLines {
    pub fn measured(&self) -> &Self {
        self.uncropped.as_deref().unwrap_or(self)
    }

    pub fn drawn_pieces(&self, hidden: bool) -> impl Iterator<Item = &ViewPiece> {
        let hidden = hidden && self.section.is_none();
        self.pieces
            .iter()
            .filter(move |piece| hidden || piece.visibility == Visibility::Visible)
    }

    pub fn hatching(&self) -> &[HatchRegion] {
        self.section
            .as_ref()
            .map_or(&[], |section| section.hatching.as_slice())
    }
}

fn drawn(piece: &ViewPiece) -> bool {
    match piece.source {
        ViewSource::Edge { kind, .. } => kind == ViewEdgeKind::Sharp,
        ViewSource::Silhouette { .. } | ViewSource::Crossing { .. } => true,
    }
}

pub(crate) fn scene_extent(solids: &[&Solid]) -> f64 {
    solids
        .iter()
        .filter_map(|solid| solid.bounding_box())
        .reduce(Aabb::union)
        .map(|bounds| bounds.diagonal())
        .filter(|diagonal| diagonal.is_finite())
        .unwrap_or(0.0)
}

fn cylinder_radii(pieces: &[ViewPiece], solids: &[&Solid]) -> CylinderRadii {
    pieces
        .iter()
        .filter_map(|piece| match piece.source {
            ViewSource::Silhouette { solid, face, name } => Some((solid, face, name)),
            ViewSource::Edge { .. } | ViewSource::Crossing { .. } => None,
        })
        .filter_map(|(solid, face, name)| {
            let seen = solids.get(solid)?.face(face)?;

            match seen.surface() {
                Surface::Cylinder(cylinder) => Some((name, cylinder.radius())),
                _ => None,
            }
        })
        .collect()
}

pub(crate) fn lines_seen(
    view: DrawnView,
    looking: &HiddenLineView,
    solids: &[&Solid],
) -> Result<ViewLines, DrawingViewError> {
    let tolerance = MeshQuality::SMOOTH.tolerance(scene_extent(solids));
    let lines = panic::catch_unwind(AssertUnwindSafe(|| {
        hidden_lines(solids, looking, &tolerance)
    }))
    .map_err(|_| DrawingViewError::Panicked)??;
    let pieces: Vec<ViewPiece> = lines.pieces.into_iter().filter(drawn).collect();
    let bounds = pieces
        .iter()
        .map(|piece| piece.curve.bounding_box(piece.range))
        .reduce(Aabb2::union);
    let cylinder_radii = cylinder_radii(&pieces, solids);
    Ok(ViewLines {
        view,
        pieces,
        bounds,
        undecided: lines.undecided,
        section: None,
        clip: None,
        cylinder_radii,
        uncropped: None,
        breaks: Vec::new(),
    })
}

pub fn drawing_view(view: StandardView, solids: &[&Solid]) -> Result<ViewLines, DrawingViewError> {
    if solids.is_empty() {
        return Err(DrawingViewError::NoBodies);
    }

    let looking = view.hidden_line_view()?;
    lines_seen(DrawnView::Standard(view), &looking, solids)
}

#[derive(Clone, Debug, Default)]
pub struct DrawnBodies {
    pub results: Vec<(FeatureId, Arc<FeatureResult>)>,
    pub missing: Vec<FeatureId>,
}

impl DrawnBodies {
    pub fn solids(&self) -> Vec<&Solid> {
        self.seen().into_iter().map(|(_, solid)| solid).collect()
    }

    pub fn seen(&self) -> Vec<(FeatureId, &Solid)> {
        seen_bodies(&self.results)
    }
}

pub fn seen_bodies(results: &[(FeatureId, Arc<FeatureResult>)]) -> Vec<(FeatureId, &Solid)> {
    results
        .iter()
        .filter_map(|(body, result)| Some((*body, &result.solid()?.solid)))
        .collect()
}

fn solid_result(evaluation: &Evaluation, body: FeatureId) -> Option<Arc<FeatureResult>> {
    let result = evaluation.body_result(body)?;

    result.solid()?;
    Some(Arc::clone(result))
}

pub fn drawn_bodies(
    document: &Document,
    evaluation: &Evaluation,
    drawing: &Drawing,
) -> DrawnBodies {
    let mut drawn = DrawnBodies::default();

    if drawing.bodies.is_empty() {
        drawn.results = evaluation
            .bodies()
            .map(|(body, _)| body)
            .filter(|body| document.body_maker(*body).is_some() && !document.body_hidden(*body))
            .filter_map(|body| Some((body, solid_result(evaluation, body)?)))
            .collect();
        return drawn;
    }

    for body in &drawing.bodies {
        match solid_result(evaluation, *body) {
            Some(result) => drawn.results.push((*body, result)),
            None => drawn.missing.push(*body),
        }
    }
    drawn
}
