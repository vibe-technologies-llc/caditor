use std::{
    f64::consts::FRAC_PI_4,
    panic::{self, AssertUnwindSafe},
};

use caditor_expression::{Dimension, EvalError, Expression};
use caditor_geometry::{Aabb, Aabb2, Plane, Point2, Point3, Vector2, Vector3};
use caditor_kernel::{
    BooleanError, BooleanOperation, EdgeId, Face, FaceId, FaceOrigin, HiddenLineError,
    HiddenLineView, LINEAR_RESOLUTION, LinearExtent, MeshQuality, Profile, ProfileCurve,
    SamplingTolerance, Solid, SweepError, ViewPiece, ViewSource, boolean, check_interrupt, extrude,
};

use crate::{
    attachment::{AttachmentError, FaceAttachment, face_plane},
    datum::{DatumKind, DatumResult},
    document::{Document, Feature, FeatureId},
    drawing_auxiliaries::{FaceTrouble, attached_face},
    drawing_centres::CENTRE_OVERSHOOT,
    drawing_clearance::ValueGaps,
    drawing_sheet::{CutStep, PlacedView},
    drawing_views::{
        DrawingViewError, HatchRegion, SectionLines, SymmetryLine, ViewLines, lines_seen,
        scene_extent,
    },
    drawings::{
        AxisPlace, DrawnView, HalfSection, MAX_SECTION_OFFSET, SectionPlace, SectionPlane,
        SectionStep, SectionView, StandardView, SymmetryAxis,
    },
    recompute::{Evaluation, FeatureResult, FeatureState},
    section::is_cut_face,
    split::{
        HALF_SPACE_MARGIN, HALF_SPACE_REACH, HalfSpaceError, Heights, half_space_solid, heights,
        rectangle_solid,
    },
    tolerance,
    values::ParameterValues,
};

pub const HATCH_SPACING: f64 = 2.5;
pub const HATCH_ANGLES: [f64; 2] = [FRAC_PI_4, 3.0 * FRAC_PI_4];
const MOST_HATCH_LINES: f64 = 2000.0;
const SECTION_CUT: FeatureId = FeatureId::from_raw(u64::MAX - 64);
const STEP_FRONT: u64 = 1;
const STEP_ENDS: [u64; 2] = [2, 3];
const FIRST_STEP_ENTITY: u64 = 16;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ResolvedPlace {
    Centre,
    Offset(f64),
}

enum OffsetTrouble {
    Unevaluable(EvalError),
    OutOfRange,
}

fn evaluated(offset: &Expression, values: &ParameterValues) -> Result<f64, OffsetTrouble> {
    let millimetres = offset
        .evaluate_as(Dimension::LENGTH, &|id| values.value(id))
        .map_err(OffsetTrouble::Unevaluable)?;
    if millimetres.is_finite() && millimetres.abs() <= MAX_SECTION_OFFSET {
        Ok(millimetres)
    } else {
        Err(OffsetTrouble::OutOfRange)
    }
}

impl SectionPlace {
    pub fn resolve(&self, values: &ParameterValues) -> Result<ResolvedPlace, DrawingViewError> {
        let Self::Offset(offset) = self else {
            return Ok(ResolvedPlace::Centre);
        };
        evaluated(offset, values)
            .map(ResolvedPlace::Offset)
            .map_err(|trouble| match trouble {
                OffsetTrouble::Unevaluable(error) => DrawingViewError::Offset(error),
                OffsetTrouble::OutOfRange => DrawingViewError::OffsetOutOfRange,
            })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResolvedStep {
    pub at: f64,
    pub offset: f64,
}

fn resolved_steps(
    steps: &[SectionStep],
    values: &ParameterValues,
) -> Result<Vec<ResolvedStep>, DrawingViewError> {
    steps
        .iter()
        .zip(1..)
        .map(|(step, number)| {
            evaluated(&step.offset, values)
                .map(|offset| ResolvedStep {
                    at: step.at,
                    offset,
                })
                .map_err(|trouble| match trouble {
                    OffsetTrouble::Unevaluable(error) => DrawingViewError::StepOffset {
                        step: number,
                        error,
                    },
                    OffsetTrouble::OutOfRange => {
                        DrawingViewError::StepOffsetOutOfRange { step: number }
                    }
                })
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedSection {
    pub reference: Plane,
    pub place: ResolvedPlace,
    pub steps: Vec<ResolvedStep>,
}

impl ResolvedSection {
    pub fn look_and_up(&self, section: &SectionView) -> (Vector3, Vector3) {
        section.look_and_up(self.reference.normal())
    }
}

pub fn datum_plane(
    document: &Document,
    evaluation: &Evaluation,
    datum: FeatureId,
) -> Result<Plane, DrawingViewError> {
    let feature = document
        .feature(datum)
        .ok_or(DrawingViewError::DatumMissing)?;
    let name = || feature.name.clone();

    if feature.kind.datum().map(|kind| kind.kind()) != Some(DatumKind::Plane) {
        return Err(DrawingViewError::DatumNotPlane { name: name() });
    }

    let status = evaluation
        .feature(datum)
        .filter(|status| !matches!(status.state, FeatureState::Failed(_)));
    match status.and_then(|status| status.result.as_deref()) {
        Some(FeatureResult::Datum(DatumResult::Plane(plane))) => Ok(*plane),
        _ => Err(DrawingViewError::DatumNotBuilt { name: name() }),
    }
}

fn seen_edge_on(plane: &Plane, view: StandardView) -> bool {
    let (look, _) = view.look_and_up();
    view != StandardView::Isometric && tolerance::perpendicular(plane.normal(), look)
}

pub fn edge_on_datums(
    document: &Document,
    evaluation: &Evaluation,
    view: StandardView,
) -> Vec<FeatureId> {
    document
        .features()
        .map(Feature::id)
        .filter(|datum| {
            datum_plane(document, evaluation, *datum).is_ok_and(|plane| seen_edge_on(&plane, view))
        })
        .collect()
}

impl SectionView {
    pub fn principal_cut(&self, place: ResolvedPlace) -> Option<ResolvedSection> {
        let normal = self.plane.principal_normal()?;
        let reference = Plane::new(Point3::ZERO, normal)?;
        Some(ResolvedSection {
            reference,
            place,
            steps: Vec::new(),
        })
    }

    pub fn step_axis(&self, normal: Vector3) -> SymmetryAxis {
        let (look, up) = self.look_and_up(normal);
        let (parent_look, _) = self.parent.look_and_up();
        let trace = parent_look.cross(normal);

        HiddenLineView::new(look, up).map_or(SymmetryAxis::Vertical, |view| {
            let frame = view.frame();

            if trace.dot(frame.x_axis()).abs() >= trace.dot(frame.y_axis()).abs() {
                SymmetryAxis::Vertical
            } else {
                SymmetryAxis::Horizontal
            }
        })
    }

    pub fn reference(
        &self,
        document: &Document,
        evaluation: &Evaluation,
    ) -> Result<Plane, DrawingViewError> {
        match &self.plane {
            SectionPlane::Datum(datum) => self.datum_reference(document, evaluation, *datum),
            SectionPlane::Face(face) => self.face_reference(document, evaluation, face),
            SectionPlane::Yz | SectionPlane::Xz | SectionPlane::Xy => self
                .principal_cut(ResolvedPlace::Centre)
                .map(|cut| cut.reference)
                .ok_or(DrawingViewError::Lines(HiddenLineError::NoLookDirection)),
        }
    }

    fn datum_reference(
        &self,
        document: &Document,
        evaluation: &Evaluation,
        datum: FeatureId,
    ) -> Result<Plane, DrawingViewError> {
        let plane = datum_plane(document, evaluation, datum)?;

        if seen_edge_on(&plane, self.parent) {
            Ok(plane)
        } else {
            Err(DrawingViewError::DatumFacesParent {
                name: document
                    .feature(datum)
                    .map(|feature| feature.name.clone())
                    .unwrap_or_default(),
                view: self.parent,
            })
        }
    }

    fn face_reference(
        &self,
        document: &Document,
        evaluation: &Evaluation,
        face: &FaceAttachment,
    ) -> Result<Plane, DrawingViewError> {
        let plane = attached_face(face, document, evaluation)
            .map(|attached| attached.plane)
            .map_err(|trouble| match trouble {
                FaceTrouble::BodyMissing => DrawingViewError::SectionBodyMissing,
                FaceTrouble::BodyNotBuilt { name } => {
                    DrawingViewError::SectionBodyNotBuilt { name }
                }
                FaceTrouble::Attachment { name, error } => match error {
                    AttachmentError::Missing => DrawingViewError::SectionFaceLost { name },
                    AttachmentError::Ambiguous => DrawingViewError::SectionFaceAmbiguous { name },
                    AttachmentError::NotFlat => DrawingViewError::SectionFaceNotFlat { name },
                },
            })?;

        if seen_edge_on(&plane, self.parent) {
            Ok(plane)
        } else {
            Err(DrawingViewError::SectionFaceFacesParent {
                name: document
                    .feature(face.body)
                    .map(|feature| feature.name.clone())
                    .unwrap_or_default(),
                view: self.parent,
            })
        }
    }

    pub fn resolve(
        &self,
        document: &Document,
        evaluation: &Evaluation,
        values: &ParameterValues,
    ) -> Result<ResolvedSection, DrawingViewError> {
        Ok(ResolvedSection {
            reference: self.reference(document, evaluation)?,
            place: self.place.resolve(values)?,
            steps: resolved_steps(self.extent.steps(), values)?,
        })
    }
}

enum Side {
    Removed,
    Whole,
    Cut,
}

fn bodies_centre(solids: &[&Solid]) -> Option<Point3> {
    solids
        .iter()
        .filter_map(|solid| solid.bounding_box())
        .reduce(Aabb::union)
        .map(|bounds| bounds.center())
        .filter(|centre| centre.is_finite())
}

pub fn cutting_plane(
    section: &SectionView,
    resolved: &ResolvedSection,
    solids: &[&Solid],
) -> Result<Plane, DrawingViewError> {
    let (look, _) = resolved.look_and_up(section);
    let base = resolved.reference.origin();
    let axis = resolved.reference.normal();

    let position = match resolved.place {
        ResolvedPlace::Centre => {
            bodies_centre(solids).map_or(0.0, |centre| (centre - base).dot(axis))
        }
        ResolvedPlace::Offset(offset) => offset,
    };
    Plane::new(base + axis * position, look)
        .ok_or(DrawingViewError::Lines(HiddenLineError::NoLookDirection))
}

fn side_of(solid: &Solid, cutting: &Plane) -> Side {
    let Some(heights) = heights(solid, cutting, cutting.normal()) else {
        return Side::Removed;
    };
    if heights.high <= LINEAR_RESOLUTION {
        Side::Removed
    } else if heights.low >= -LINEAR_RESOLUTION {
        Side::Whole
    } else {
        Side::Cut
    }
}

fn half_side_of(solid: &Solid, cutting: &Plane, symmetry: &SymmetryLine) -> Side {
    let depth = heights(solid, cutting, cutting.normal());
    let beside = heights(solid, &symmetry.plane, symmetry.plane.normal());

    let (Some(depth), Some(beside)) = (depth, beside) else {
        return Side::Removed;
    };

    let behind = depth.low >= -LINEAR_RESOLUTION;
    let in_front = depth.high <= LINEAR_RESOLUTION;
    let on_cut_half = beside.low >= -LINEAR_RESOLUTION;
    let on_seen_half = beside.high <= LINEAR_RESOLUTION;

    if behind || on_seen_half {
        Side::Whole
    } else if in_front && on_cut_half {
        Side::Removed
    } else {
        Side::Cut
    }
}

fn space_error(error: HalfSpaceError) -> DrawingViewError {
    match error {
        HalfSpaceError::Sweep(SweepError::Cancelled(_)) => DrawingViewError::Cancelled,
        other => DrawingViewError::CuttingSpace(other),
    }
}

fn kept_by(
    solid: &Solid,
    tool: &Solid,
    operation: BooleanOperation,
) -> Result<Option<Solid>, DrawingViewError> {
    match boolean(solid, tool, operation) {
        Ok(kept) => Ok(Some(kept)),
        Err(BooleanError::Empty) => Ok(None),
        Err(BooleanError::Cancelled(_)) => Err(DrawingViewError::Cancelled),
        Err(other) => Err(DrawingViewError::Cut(other)),
    }
}

fn cut(solid: &Solid, cutting: &Plane) -> Result<Option<Solid>, DrawingViewError> {
    let kept_side =
        half_space_solid(solid, cutting, false, SECTION_CUT.raw()).map_err(space_error)?;
    kept_by(solid, &kept_side, BooleanOperation::Intersection)
}

fn removed_quarter(
    solid: &Solid,
    cutting: &Plane,
    symmetry: &SymmetryLine,
) -> Result<Solid, DrawingViewError> {
    let frame = Plane::from_frame(
        symmetry.plane.origin(),
        cutting.normal(),
        symmetry.plane.normal(),
    )
    .ok_or(DrawingViewError::Lines(HiddenLineError::NoLookDirection))?;
    let Heights {
        low,
        margin,
        across,
        ..
    } = heights(solid, &frame, frame.normal()).ok_or(space_error(HalfSpaceError::NoExtent))?;

    let reach = Aabb2::from_point(Point2::new(0.0, across.min().y))
        .including(Point2::new(across.max().x.max(margin), across.max().y));
    let extent = LinearExtent::new(low.min(0.0) - margin, 0.0)
        .map_err(|error| space_error(HalfSpaceError::Sweep(error)))?;
    rectangle_solid(&frame, &reach, extent, SECTION_CUT.raw()).map_err(space_error)
}

fn cut_half(
    solid: &Solid,
    cutting: &Plane,
    symmetry: &SymmetryLine,
) -> Result<Option<Solid>, DrawingViewError> {
    let quarter = removed_quarter(solid, cutting, symmetry)?;
    kept_by(solid, &quarter, BooleanOperation::Difference)
}

fn symmetry_of(
    half: HalfSection,
    frame: &Plane,
    cutting: &Plane,
    solids: &[&Solid],
) -> Result<SymmetryLine, DrawingViewError> {
    let across = match half.axis {
        SymmetryAxis::Vertical => frame.x_axis(),
        SymmetryAxis::Horizontal => frame.y_axis(),
    };
    let at = match half.through {
        AxisPlace::At(at) => at,
        AxisPlace::Centre => {
            bodies_centre(solids).map_or(0.0, |centre| half.axis.across(frame.to_local(centre)))
        }
    };

    let cut_through = half.axis.across(frame.to_local(cutting.origin()));
    let origin = cutting.origin() + across * (at - cut_through);
    let plane = Plane::new(origin, across * half.cut.sign())
        .ok_or(DrawingViewError::Lines(HiddenLineError::NoLookDirection))?;
    Ok(SymmetryLine {
        axis: half.axis,
        at,
        plane,
    })
}

fn is_symmetry_face(face: &Face) -> bool {
    matches!(
        face.origin(),
        Some(FaceOrigin::Side { feature, .. }) if feature == SECTION_CUT.raw()
    )
}

fn plane_entity(run: usize) -> u64 {
    FIRST_STEP_ENTITY + 2 * run as u64
}

fn is_step_cap(face: &Face, run: usize) -> bool {
    matches!(
        face.origin(),
        Some(FaceOrigin::Side { feature, entity })
            if feature == SECTION_CUT.raw() && entity == plane_entity(run)
    )
}

fn is_step_wall(face: &Face) -> bool {
    matches!(
        face.origin(),
        Some(FaceOrigin::Side { feature, entity })
            if feature == SECTION_CUT.raw()
                && entity > FIRST_STEP_ENTITY
                && (entity - FIRST_STEP_ENTITY) % 2 == 1
    )
}

fn bounds_face(piece: &ViewPiece, shown: &[&Solid], dropped: fn(&Face) -> bool) -> bool {
    let ViewSource::Edge { solid, edge, .. } = piece.source else {
        return false;
    };
    let Some(solid) = shown.get(solid) else {
        return false;
    };
    solid.edge(edge).is_some_and(|edge| {
        edge.coedges()
            .iter()
            .filter_map(|coedge| solid.coedge_face(*coedge))
            .filter_map(|face| solid.face(face))
            .any(dropped)
    })
}

struct Steps {
    axis: SymmetryAxis,
    along: Vector3,
    across: Vector3,
    runs: Vec<Run>,
    lines: Vec<CutStep>,
}

#[derive(Clone, Copy)]
struct Run {
    low: f64,
    high: f64,
    cutting: Plane,
}

fn steps_of(
    section: &SectionView,
    resolved: &ResolvedSection,
    frame: &Plane,
    cutting: &Plane,
) -> Result<Option<Steps>, DrawingViewError> {
    if resolved.steps.is_empty() {
        return Ok(None);
    }

    let axis = section.step_axis(resolved.reference.normal());
    let (along, across) = match axis {
        SymmetryAxis::Vertical => (frame.x_axis(), frame.y_axis()),
        SymmetryAxis::Horizontal => (frame.y_axis(), frame.x_axis()),
    };
    let no_look = || DrawingViewError::Lines(HiddenLineError::NoLookDirection);

    let mut runs = Vec::new();
    let mut lines = Vec::new();
    let mut low = f64::NEG_INFINITY;
    let mut current = *cutting;

    for step in &resolved.steps {
        let beyond = Plane::new(
            resolved.reference.origin() + resolved.reference.normal() * step.offset,
            cutting.normal(),
        )
        .ok_or_else(no_look)?;
        let boundary = Plane::new(Point3::ZERO + along * step.at, along).ok_or_else(no_look)?;

        runs.push(Run {
            low,
            high: step.at,
            cutting: current,
        });
        lines.push(CutStep {
            boundary,
            cutting: beyond,
        });
        low = step.at;
        current = beyond;
    }
    runs.push(Run {
        low,
        high: f64::INFINITY,
        cutting: current,
    });
    Ok(Some(Steps {
        axis,
        along,
        across,
        runs,
        lines,
    }))
}

struct Reach {
    along: (f64, f64),
    across: (f64, f64),
    depth: (f64, f64),
    margin: f64,
}

fn reach(solid: &Solid, steps: &Steps, look: Vector3) -> Option<Reach> {
    let bounds = solid.bounding_box()?;
    let corners = bounds.corners();
    let span = |direction: Vector3| {
        corners
            .iter()
            .map(|corner| corner.dot(direction))
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), at| {
                (low.min(at), high.max(at))
            })
    };

    let reach = Reach {
        along: span(steps.along),
        across: span(steps.across),
        depth: span(look),
        margin: bounds.diagonal() * HALF_SPACE_REACH + HALF_SPACE_MARGIN,
    };
    let finite = [reach.along, reach.across, reach.depth]
        .iter()
        .all(|(low, high)| low.is_finite() && high.is_finite());
    finite.then_some(reach)
}

#[derive(Clone, Copy)]
struct StairRun {
    low: f64,
    high: f64,
    depth: f64,
    drawn: f64,
    cutting: Plane,
}

fn stair_runs(steps: &Steps, reach: &Reach) -> Vec<StairRun> {
    let (least, most) = reach.along;
    let (front, back) = reach.depth;
    let mut stair: Vec<StairRun> = Vec::new();

    for run in steps
        .runs
        .iter()
        .filter(|run| run.low < most && run.high > least)
    {
        let depth = run.cutting.origin().dot(run.cutting.normal());
        let drawn = depth.clamp(front - reach.margin / 2.0, back + reach.margin / 2.0);

        match stair.last_mut() {
            Some(last) if (last.drawn - drawn).abs() <= LINEAR_RESOLUTION => last.high = run.high,
            _ => stair.push(StairRun {
                low: run.low,
                high: run.high,
                depth,
                drawn,
                cutting: run.cutting,
            }),
        }
    }
    stair
}

enum StepSide {
    Removed,
    Whole,
    Cut(Reach, Vec<StairRun>),
}

fn stepped_side_of(solid: &Solid, steps: &Steps, look: Vector3) -> StepSide {
    let Some(reach) = reach(solid, steps, look) else {
        return StepSide::Removed;
    };
    let stair = stair_runs(steps, &reach);
    let (front, back) = reach.depth;

    if stair.is_empty()
        || stair
            .iter()
            .all(|run| back <= run.depth + LINEAR_RESOLUTION)
    {
        StepSide::Removed
    } else if stair
        .iter()
        .all(|run| front >= run.depth - LINEAR_RESOLUTION)
    {
        StepSide::Whole
    } else {
        StepSide::Cut(reach, stair)
    }
}

fn stair_solid(
    steps: &Steps,
    reach: &Reach,
    stair: &[StairRun],
    look: Vector3,
) -> Result<Solid, DrawingViewError> {
    let frame = Plane::from_frame(Point3::ZERO, steps.across, steps.along)
        .ok_or(DrawingViewError::Lines(HiddenLineError::NoLookDirection))?;
    let lean = frame.y_axis().dot(look);
    let at = |along: f64, depth: f64| Point2::new(along, depth * lean);

    let front = reach.depth.0 - reach.margin;
    let start = reach.along.0 - reach.margin;
    let end = reach.along.1 + reach.margin;
    let (Some(first), Some(last)) = (stair.first(), stair.last()) else {
        return Err(space_error(HalfSpaceError::NoExtent));
    };

    let mut curves = vec![ProfileCurve::line(
        STEP_ENDS[0],
        at(start, front),
        at(start, first.drawn),
    )];

    for (index, run) in stair.iter().enumerate() {
        let from = if index == 0 { start } else { run.low };
        let to = if index + 1 == stair.len() {
            end
        } else {
            run.high
        };

        if let Some(previous) = index.checked_sub(1).and_then(|before| stair.get(before)) {
            curves.push(ProfileCurve::line(
                plane_entity(index) + 1,
                at(from, previous.drawn),
                at(from, run.drawn),
            ));
        }
        curves.push(ProfileCurve::line(
            plane_entity(index),
            at(from, run.drawn),
            at(to, run.drawn),
        ));
    }
    curves.push(ProfileCurve::line(
        STEP_ENDS[1],
        at(end, last.drawn),
        at(end, front),
    ));
    curves.push(ProfileCurve::line(
        STEP_FRONT,
        at(end, front),
        at(start, front),
    ));

    let profile =
        Profile::new(&curves).map_err(|error| space_error(HalfSpaceError::Profile(error)))?;
    let extent = LinearExtent::new(reach.across.0 - reach.margin, reach.across.1 + reach.margin)
        .map_err(|error| space_error(HalfSpaceError::Sweep(error)))?;
    extrude(&frame, profile.regions(), extent, SECTION_CUT.raw())
        .map_err(|error| space_error(HalfSpaceError::Sweep(error)))
}

fn on_cutting_plane(solid: &Solid, face: FaceId, cutting: &Plane) -> bool {
    face_plane(solid, face).is_some_and(|plane| {
        tolerance::parallel(plane.normal(), -cutting.normal())
            && plane.normal().dot(cutting.normal()) < 0.0
            && cutting.signed_distance(plane.origin()).abs() <= LINEAR_RESOLUTION
    })
}

fn loop_edges(solid: &Solid, faces: &[FaceId]) -> Vec<EdgeId> {
    faces
        .iter()
        .filter_map(|face| solid.face(*face))
        .flat_map(|face| face.loops())
        .filter_map(|id| solid.face_loop(*id))
        .flat_map(|face_loop| face_loop.coedges())
        .filter_map(|coedge| solid.coedge(*coedge))
        .map(|coedge| coedge.edge())
        .collect()
}

fn sampled(
    solid: &Solid,
    edges: Vec<EdgeId>,
    frame: &Plane,
    tolerance: &SamplingTolerance,
) -> Vec<(Point2, Point2)> {
    let mut segments = Vec::new();

    for edge in edges.into_iter().filter_map(|edge| solid.edge(edge)) {
        let points: Vec<Point2> = edge
            .curve()
            .sample(edge.interval(), tolerance)
            .into_iter()
            .map(|sample| frame.to_local(sample.point))
            .collect();

        segments.extend(points.iter().copied().zip(points.iter().skip(1).copied()));
    }
    segments
}

fn cut_face_edges(
    (kept, before): (&Solid, &Solid),
    cutting: &Plane,
    frame: &Plane,
    tolerance: &SamplingTolerance,
) -> Vec<(Point2, Point2)> {
    let cut: Vec<FaceId> = kept
        .faces()
        .filter(|(id, face)| is_cut_face(face, SECTION_CUT) || on_cutting_plane(kept, *id, cutting))
        .map(|(id, _)| id)
        .collect();
    let flush: Vec<FaceId> = before
        .faces()
        .filter(|(id, _)| on_cutting_plane(before, *id, cutting))
        .map(|(id, _)| id)
        .collect();

    let mut edges = sampled(kept, loop_edges(kept, &cut), frame, tolerance);

    edges.extend(sampled(
        before,
        loop_edges(before, &flush),
        frame,
        tolerance,
    ));
    edges
}

fn along_line(axis: SymmetryAxis, at: f64, other: f64) -> Point2 {
    match axis {
        SymmetryAxis::Vertical => Point2::new(at, other),
        SymmetryAxis::Horizontal => Point2::new(other, at),
    }
}

fn other_coordinate(axis: SymmetryAxis, point: Point2) -> f64 {
    match axis {
        SymmetryAxis::Vertical => point.y,
        SymmetryAxis::Horizontal => point.x,
    }
}

fn clipped_segment(
    (start, end): (Point2, Point2),
    axis: SymmetryAxis,
    (low, high): (f64, f64),
) -> Option<(Point2, Point2)> {
    let (from, to) = (axis.across(start), axis.across(end));

    let share = |at: f64| (at - from) / (to - from);
    let (mut first, mut last) = (0.0_f64, 1.0_f64);

    if (to - from).abs() <= f64::EPSILON {
        return (from >= low && from <= high).then_some((start, end));
    }
    for bound in [low, high] {
        let at = share(bound);
        let entering = (bound == low) == (to > from);

        if entering {
            first = first.max(at);
        } else {
            last = last.min(at);
        }
    }
    (last - first > f64::EPSILON)
        .then(|| (start + (end - start) * first, start + (end - start) * last))
}

fn closing_segments(
    segments: &[(Point2, Point2)],
    axis: SymmetryAxis,
    at: f64,
) -> Vec<(Point2, Point2)> {
    let mut crossings: Vec<f64> = segments
        .iter()
        .filter_map(|(start, end)| {
            let (from, to) = (axis.across(*start), axis.across(*end));

            if (from > at) == (to > at) {
                return None;
            }

            let share = (at - from) / (to - from);
            Some(other_coordinate(axis, *start + (*end - *start) * share))
        })
        .collect();

    crossings.sort_by(f64::total_cmp);

    let (pairs, _) = crossings.as_chunks::<2>();
    pairs
        .iter()
        .map(|[from, to]| (along_line(axis, at, *from), along_line(axis, at, *to)))
        .collect()
}

fn clipped_to_run(
    segments: Vec<(Point2, Point2)>,
    axis: SymmetryAxis,
    run: &StairRun,
) -> Vec<(Point2, Point2)> {
    let reaches = |past: &dyn Fn(f64) -> bool| {
        segments
            .iter()
            .flat_map(|(start, end)| [*start, *end])
            .any(|point| past(axis.across(point)))
    };
    let below = reaches(&|at| at < run.low - LINEAR_RESOLUTION);
    let above = reaches(&|at| at > run.high + LINEAR_RESOLUTION);

    if !below && !above {
        return segments;
    }

    let mut clipped: Vec<(Point2, Point2)> = segments
        .iter()
        .filter_map(|segment| clipped_segment(*segment, axis, (run.low, run.high)))
        .collect();

    for (past, at) in [(below, run.low), (above, run.high)] {
        if past {
            clipped.extend(closing_segments(&segments, axis, at));
        }
    }
    clipped
}

struct CutBody<'a> {
    kept: Solid,
    before: &'a Solid,
    stair: Vec<StairRun>,
}

impl CutBody<'_> {
    fn face_edges(
        solid: &Solid,
        face: FaceId,
        frame: &Plane,
        tolerance: &SamplingTolerance,
    ) -> Vec<(Point2, Point2)> {
        sampled(solid, loop_edges(solid, &[face]), frame, tolerance)
    }

    fn flush_edges(
        &self,
        (index, run): (usize, &StairRun),
        axis: SymmetryAxis,
        frame: &Plane,
        tolerance: &SamplingTolerance,
    ) -> Vec<(Point2, Point2)> {
        let before: Vec<Vec<(Point2, Point2)>> = self
            .before
            .faces()
            .filter(|(id, _)| on_cutting_plane(self.before, *id, &run.cutting))
            .map(|(id, _)| Self::face_edges(self.before, id, frame, tolerance))
            .collect();

        if before.is_empty() {
            return Vec::new();
        }

        let kept = self
            .kept
            .faces()
            .filter(|(id, face)| {
                !is_step_cap(face, index) && on_cutting_plane(&self.kept, *id, &run.cutting)
            })
            .map(|(id, _)| Self::face_edges(&self.kept, id, frame, tolerance));
        kept.chain(before)
            .flat_map(|edges| clipped_to_run(edges, axis, run))
            .collect()
    }

    fn hatched(
        &self,
        steps: Option<&Steps>,
        cutting: &Plane,
        frame: &Plane,
        tolerance: &SamplingTolerance,
    ) -> Vec<(Point2, Point2)> {
        let Some(steps) = steps else {
            return cut_face_edges((&self.kept, self.before), cutting, frame, tolerance);
        };
        let mut edges = Vec::new();

        for (index, run) in self.stair.iter().enumerate() {
            let caps: Vec<FaceId> = self
                .kept
                .faces()
                .filter(|(_, face)| is_step_cap(face, index))
                .map(|(id, _)| id)
                .collect();

            edges.extend(sampled(
                &self.kept,
                loop_edges(&self.kept, &caps),
                frame,
                tolerance,
            ));
            edges.extend(self.flush_edges((index, run), steps.axis, frame, tolerance));
        }
        edges
    }
}

fn sectioned(
    section: &SectionView,
    resolved: ResolvedSection,
    solids: &[&Solid],
) -> Result<ViewLines, DrawingViewError> {
    let (look, up) = resolved.look_and_up(section);

    let looking = HiddenLineView::new(look, up)?;
    let cutting = cutting_plane(section, &resolved, solids)?;

    let steps = steps_of(section, &resolved, looking.frame(), &cutting)?;

    let symmetry = section
        .extent
        .half()
        .map(|half| symmetry_of(half, looking.frame(), &cutting, solids))
        .transpose()?;
    let mut whole = Vec::new();
    let mut cut_solids: Vec<CutBody<'_>> = Vec::new();

    for solid in solids {
        check_interrupt().map_err(|_| DrawingViewError::Cancelled)?;

        if let Some(steps) = &steps {
            match stepped_side_of(solid, steps, cutting.normal()) {
                StepSide::Removed => {}
                StepSide::Whole => whole.push(*solid),
                StepSide::Cut(reach, stair) => {
                    let tool = stair_solid(steps, &reach, &stair, cutting.normal())?;

                    if let Some(kept) = kept_by(solid, &tool, BooleanOperation::Difference)? {
                        cut_solids.push(CutBody {
                            kept,
                            before: solid,
                            stair,
                        });
                    }
                }
            }
            continue;
        }

        let side = match &symmetry {
            Some(symmetry) => half_side_of(solid, &cutting, symmetry),
            None => side_of(solid, &cutting),
        };
        let kept = match (side, &symmetry) {
            (Side::Removed, _) => None,
            (Side::Whole, _) => {
                whole.push(*solid);
                None
            }
            (Side::Cut, Some(symmetry)) => cut_half(solid, &cutting, symmetry)?,
            (Side::Cut, None) => cut(solid, &cutting)?,
        };

        cut_solids.extend(kept.map(|kept| CutBody {
            kept,
            before: solid,
            stair: Vec::new(),
        }));
    }
    if cut_solids.is_empty() {
        return Err(DrawingViewError::PlaneMisses);
    }

    let shown: Vec<&Solid> = whole
        .into_iter()
        .chain(cut_solids.iter().map(|body| &body.kept))
        .collect();
    let mut lines = lines_seen(DrawnView::Section(section.letter), &looking, &shown)?;

    if symmetry.is_some() {
        lines
            .pieces
            .retain(|piece| !bounds_face(piece, &shown, is_symmetry_face));
    }
    if steps.is_some() {
        lines
            .pieces
            .retain(|piece| !bounds_face(piece, &shown, is_step_wall));
    }

    let tolerance = MeshQuality::SMOOTH.tolerance(scene_extent(&shown));
    let hatching = cut_solids
        .iter()
        .zip(HATCH_ANGLES.iter().cycle())
        .map(|(body, angle)| HatchRegion {
            edges: body.hatched(steps.as_ref(), &cutting, looking.frame(), &tolerance),
            angle: *angle,
        })
        .filter(|region| !region.edges.is_empty())
        .collect();

    lines.section = Some(SectionLines {
        cutting,
        hatching,
        symmetry,
        steps: steps.map(|steps| steps.lines).unwrap_or_default(),
    });
    Ok(lines)
}

pub fn section_view(
    section: &SectionView,
    resolved: ResolvedSection,
    solids: &[&Solid],
) -> Result<ViewLines, DrawingViewError> {
    if solids.is_empty() {
        return Err(DrawingViewError::NoBodies);
    }
    panic::catch_unwind(AssertUnwindSafe(|| sectioned(section, resolved, solids)))
        .map_err(|_| DrawingViewError::Panicked)?
}

fn crossings_at(
    edges: &[(Point2, Point2)],
    across: Vector2,
    along: Vector2,
    height: f64,
) -> Vec<f64> {
    let mut crossings: Vec<f64> = edges
        .iter()
        .filter_map(|(start, end)| {
            let (from, to) = (start.dot(across), end.dot(across));

            if (from > height) == (to > height) {
                return None;
            }

            let share = (height - from) / (to - from);
            Some((*start + (*end - *start) * share).dot(along))
        })
        .collect();

    crossings.sort_by(f64::total_cmp);
    crossings
}

pub fn hatch_lines(region: &HatchRegion, placed: &PlacedView) -> Vec<(Point2, Point2)> {
    let along = Vector2::from_angle(region.angle);
    let across = along.perp();
    let edges: Vec<(Point2, Point2)> = region
        .edges
        .iter()
        .map(|(start, end)| (placed.on_sheet(*start), placed.on_sheet(*end)))
        .collect();

    let (low, high) = edges
        .iter()
        .flat_map(|(start, end)| [start.dot(across), end.dot(across)])
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), height| {
            (low.min(height), high.max(height))
        });

    if !(low.is_finite() && high.is_finite()) || high <= low {
        return Vec::new();
    }

    let spacing = HATCH_SPACING.max((high - low) / MOST_HATCH_LINES);
    let first = (low / spacing).ceil() as i64;
    let last = (high / spacing).floor() as i64;
    let mut lines = Vec::new();

    for step in first..=last {
        let height = step as f64 * spacing;
        let crossings = crossings_at(&edges, across, along, height);
        let (pairs, _) = crossings.as_chunks::<2>();
        for [from, to] in pairs {
            lines.push((
                across * height + along * *from,
                across * height + along * *to,
            ));
        }
    }
    lines
}

pub fn drawn_hatching(
    lines: &ViewLines,
    placed: &PlacedView,
    gaps: &ValueGaps,
) -> Vec<(Point2, Point2)> {
    let clip = lines.clip.map(|clip| clip.scaled_onto(placed));
    lines
        .hatching()
        .iter()
        .flat_map(|region| hatch_lines(region, placed))
        .filter_map(|(from, to)| match clip {
            Some(clip) => clip.clip_segment(from, to),
            None => Some((from, to)),
        })
        .flat_map(|segment| gaps.segment_pieces(segment, None))
        .collect()
}

pub fn drawn_symmetry_line(lines: &ViewLines, placed: &PlacedView) -> Option<(Point2, Point2)> {
    let symmetry = lines.section.as_ref()?.symmetry?;
    let bounds = lines.bounds?;
    let (least, most) = (bounds.min(), bounds.max());
    let at = symmetry.at;

    let (start, end, along, spans) = match symmetry.axis {
        SymmetryAxis::Vertical => (
            Point2::new(at, least.y),
            Point2::new(at, most.y),
            Vector2::Y,
            (least.x..=most.x).contains(&at),
        ),
        SymmetryAxis::Horizontal => (
            Point2::new(least.x, at),
            Point2::new(most.x, at),
            Vector2::X,
            (least.y..=most.y).contains(&at),
        ),
    };

    if !spans {
        return None;
    }

    let from = placed.on_sheet(start) - along * CENTRE_OVERSHOOT;
    let to = placed.on_sheet(end) + along * CENTRE_OVERSHOOT;
    match lines.clip.map(|clip| clip.scaled_onto(placed)) {
        Some(clip) => clip.clip_segment(from, to),
        None => Some((from, to)),
    }
}
