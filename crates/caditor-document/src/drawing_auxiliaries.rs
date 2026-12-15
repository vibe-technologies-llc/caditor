use std::{
    collections::{BTreeMap, BTreeSet},
    f64::consts::PI,
    panic::{self, AssertUnwindSafe},
};

use caditor_geometry::{Aabb, Aabb2, Plane, Point2, Vector2, Vector3, larger};
use caditor_kernel::{
    EdgeId, FaceId, HiddenLineView, Interval, LINEAR_RESOLUTION, MeshQuality, RayCrossing,
    ReferenceError, SamplingTolerance, Solid, SolidClassifier, ViewPiece, ViewSource, Visibility,
    check_interrupt,
};

use crate::{
    attachment::{AttachmentError, FaceAttachment},
    document::{Document, FeatureId},
    drawing_sheet::PlacedView,
    drawing_views::{DrawingViewError, ViewLines, lines_seen, scene_extent},
    drawings::{AuxiliaryView, DrawnView},
    recompute::Evaluation,
    tolerance,
};

pub const BREAK_OVERSHOOT: f64 = 2.0;
pub const ZIGZAG_RUN: f64 = 4.0;
pub const ZIGZAG_RISE: f64 = 1.75;
const BREAK_CHORD: f64 = 0.05;
const BREAK_ANGLE: f64 = 5.0 * PI / 180.0;
const SAME_END: f64 = 1e-6;
const SIDE_STEPS: f64 = 4.0;
const LEAST_SIDE_STEP: f64 = 32.0 * LINEAR_RESOLUTION;
const PIECE_SAMPLES: usize = 8;
const RAY_MARGIN: f64 = 1.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResolvedAuxiliary {
    pub face: Plane,
}

impl ResolvedAuxiliary {
    pub fn look_and_up(&self, auxiliary: &AuxiliaryView) -> (Vector3, Vector3) {
        auxiliary.look_and_up(self.face.normal())
    }
}

fn loop_edges(solid: &Solid, face: FaceId, outer_only: bool) -> Vec<EdgeId> {
    let Some(face) = solid.face(face) else {
        return Vec::new();
    };
    let loops = match (outer_only, face.outer_loop()) {
        (true, Some(outer)) => vec![outer],
        (true, None) => Vec::new(),
        (false, _) => face.loops().to_vec(),
    };

    loops
        .iter()
        .filter_map(|id| solid.face_loop(*id))
        .flat_map(|face_loop| face_loop.coedges())
        .filter_map(|coedge| solid.coedge(*coedge))
        .map(|coedge| coedge.edge())
        .collect()
}

fn face_bounds(solid: &Solid, face: FaceId) -> Option<Aabb> {
    loop_edges(solid, face, false)
        .into_iter()
        .filter_map(|edge| solid.edge(edge))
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

fn attached_faces(face: &FaceAttachment, solid: &Solid) -> Vec<FaceId> {
    match face.face.resolve(solid) {
        Ok(face) => vec![face],
        Err(ReferenceError::Ambiguous(candidates)) => candidates,
        Err(ReferenceError::Missing) => Vec::new(),
    }
}

pub(crate) enum FaceTrouble {
    BodyMissing,
    BodyNotBuilt {
        name: String,
    },
    Attachment {
        name: String,
        error: AttachmentError,
    },
}

pub(crate) struct AttachedFace<'a> {
    pub plane: Plane,
    pub solid: &'a Solid,
}

pub(crate) fn attached_face<'a>(
    face: &FaceAttachment,
    document: &Document,
    evaluation: &'a Evaluation,
) -> Result<AttachedFace<'a>, FaceTrouble> {
    let name = document
        .feature(face.body)
        .map(|feature| feature.name.clone())
        .ok_or(FaceTrouble::BodyMissing)?;

    let solid = evaluation
        .body_result(face.body)
        .and_then(|result| result.solid())
        .map(|result| &result.solid)
        .ok_or_else(|| FaceTrouble::BodyNotBuilt { name: name.clone() })?;

    let plane = face
        .resolve(solid)
        .map_err(|error| FaceTrouble::Attachment { name, error })?;
    Ok(AttachedFace { plane, solid })
}

impl AuxiliaryView {
    pub fn resolve(
        &self,
        document: &Document,
        evaluation: &Evaluation,
    ) -> Result<ResolvedAuxiliary, DrawingViewError> {
        let AttachedFace { plane, solid } = attached_face(&self.face, document, evaluation)
            .map_err(|trouble| match trouble {
                FaceTrouble::BodyMissing => DrawingViewError::AuxiliaryBodyMissing,

                FaceTrouble::BodyNotBuilt { name } => {
                    DrawingViewError::AuxiliaryBodyNotBuilt { name }
                }

                FaceTrouble::Attachment { name, error } => match error {
                    AttachmentError::Missing => DrawingViewError::AuxiliaryFaceLost { name },
                    AttachmentError::Ambiguous => DrawingViewError::AuxiliaryFaceAmbiguous { name },
                    AttachmentError::NotFlat => DrawingViewError::AuxiliaryFaceNotFlat { name },
                },
            })?;
        let faces = attached_faces(&self.face, solid);

        let (look, _) = self.parent.look_and_up();

        if !tolerance::perpendicular(plane.normal(), look) {
            return Err(DrawingViewError::AuxiliaryFaceFacesParent { view: self.parent });
        }
        Ok(ResolvedAuxiliary {
            face: face_middle(plane, solid, &faces),
        })
    }
}

struct FaceOutline {
    segments: Vec<(Point2, Point2)>,
    bounds: Aabb2,
}

fn segment_distance(point: Point2, (from, to): (Point2, Point2)) -> f64 {
    let along = to - from;
    let length = along.length_squared();

    let share = if length > 0.0 {
        ((point - from).dot(along) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (point - (from + along * share)).length()
}

impl FaceOutline {
    fn of(
        solid: &Solid,
        face: FaceId,
        frame: &Plane,
        tolerance: &SamplingTolerance,
    ) -> Option<Self> {
        let mut segments = Vec::new();

        for edge in loop_edges(solid, face, true) {
            let Some(edge) = solid.edge(edge) else {
                continue;
            };
            let points: Vec<Point2> = edge
                .curve()
                .sample(edge.interval(), tolerance)
                .into_iter()
                .map(|sample| frame.to_local(sample.point))
                .collect();

            segments.extend(points.iter().copied().zip(points.iter().skip(1).copied()));
        }

        let bounds = segments
            .iter()
            .map(|(from, to)| Aabb2::from_point(*from).including(*to))
            .reduce(Aabb2::union)?;
        Some(Self { segments, bounds })
    }

    fn encloses(&self, point: Point2) -> bool {
        self.segments
            .iter()
            .filter(|(from, to)| (from.y > point.y) != (to.y > point.y))
            .filter(|(from, to)| {
                from.x + (point.y - from.y) * (to.x - from.x) / (to.y - from.y) > point.x
            })
            .count()
            % 2
            == 1
    }

    fn distance(&self, point: Point2) -> f64 {
        self.segments
            .iter()
            .map(|segment| segment_distance(point, *segment))
            .fold(f64::INFINITY, f64::min)
    }

    fn within(&self, point: Point2, margin: f64) -> bool {
        self.encloses(point) && self.distance(point) > margin
    }

    fn reaches(&self, point: Point2, margin: f64) -> bool {
        self.encloses(point) || self.distance(point) <= margin
    }

    fn holds(&self, piece: &ViewPiece, margin: f64) -> bool {
        let reach = Vector2::splat(margin);
        let room =
            Aabb2::from_point(self.bounds.min() - reach).including(self.bounds.max() + reach);
        let seen = piece.curve.bounding_box(piece.range);

        if !(seen.min().cmpge(room.min()).all() && seen.max().cmple(room.max()).all()) {
            return false;
        }

        let at = |share: f64| {
            piece
                .curve
                .point(piece.range.start() + piece.range.length() * share)
        };
        let ends = [at(0.0), at(1.0)];

        ends.iter().all(|end| self.reaches(*end, margin))
            && (1..PIECE_SAMPLES)
                .map(|step| at(step as f64 / PIECE_SAMPLES as f64))
                .all(|point| self.within(point, margin))
    }
}

struct ShownFace<'a> {
    solid: &'a Solid,
    index: usize,
    faces: Vec<FaceId>,
}

struct Partial<'a> {
    shown: ShownFace<'a>,
    frame: &'a Plane,
    outlines: Vec<FaceOutline>,
    step: f64,
}

impl Partial<'_> {
    fn outward_of(&self, edge: EdgeId) -> Option<Point2> {
        let edge = self.shown.solid.edge(edge)?;
        let along = edge.curve().evaluate(edge.interval().middle());

        let middle = self.frame.to_local(along.point);
        let tangent = (self.frame.to_local(along.point + along.first) - middle).try_normalize()?;

        let sides = [
            middle + tangent.perp() * self.step,
            middle - tangent.perp() * self.step,
        ];

        let inside = |point: Point2| self.outlines.iter().any(|outline| outline.encloses(point));
        match sides.map(inside) {
            [false, true] => sides.first().copied(),
            [true, false] => sides.get(1).copied(),
            _ => None,
        }
    }

    fn shared(&self, edge: EdgeId) -> bool {
        self.shown.solid.edge(edge).is_some_and(|seen| {
            seen.coedges()
                .iter()
                .filter_map(|coedge| self.shown.solid.coedge_face(*coedge))
                .filter(|face| self.shown.faces.contains(face))
                .count()
                > 1
        })
    }

    fn continues_past(&self, edge: EdgeId, classifier: &SolidClassifier<'_>, height: f64) -> bool {
        if self.shared(edge) {
            return false;
        }

        let Some(outward) = self.outward_of(edge) else {
            return false;
        };

        let toward = self.frame.normal();
        let start = self.frame.to_world(outward) + toward * height;

        matches!(
            classifier.first_crossing(start, -toward, 0.0),
            RayCrossing::Crossing { .. }
        )
    }

    fn breaking(&self) -> BTreeSet<EdgeId> {
        let Some(bounds) = self.shown.solid.bounding_box() else {
            return BTreeSet::new();
        };
        let toward = self.frame.normal();

        let height = bounds
            .corners()
            .iter()
            .map(|corner| corner.dot(toward))
            .fold(f64::NEG_INFINITY, larger)
            - self.frame.origin().dot(toward)
            + RAY_MARGIN;
        let classifier = self.shown.solid.classifier();

        self.shown
            .faces
            .iter()
            .flat_map(|face| loop_edges(self.shown.solid, *face, true))
            .filter(|edge| self.continues_past(*edge, &classifier, height))
            .collect()
    }

    fn face_edges(&self) -> BTreeSet<EdgeId> {
        self.shown
            .faces
            .iter()
            .flat_map(|face| loop_edges(self.shown.solid, *face, false))
            .collect()
    }

    fn shown_edge(&self, piece: &ViewPiece) -> Option<EdgeId> {
        match piece.source {
            ViewSource::Edge { solid, edge, .. } if solid == self.shown.index => Some(edge),
            ViewSource::Edge { .. }
            | ViewSource::Silhouette { .. }
            | ViewSource::Crossing { .. } => None,
        }
    }

    fn trimmed(&self, lines: ViewLines, margin: f64) -> Result<ViewLines, DrawingViewError> {
        let breaking = self.breaking();
        let edges = self.face_edges();
        let mut pieces = Vec::new();
        let mut broken: BTreeMap<EdgeId, ViewPiece> = BTreeMap::new();

        for piece in lines.pieces {
            check_interrupt().map_err(|_| DrawingViewError::Cancelled)?;

            match self.shown_edge(&piece) {
                Some(edge) if breaking.contains(&edge) => {
                    joined(&mut broken, edge, piece);
                }

                Some(edge) if edges.contains(&edge) => pieces.push(piece),

                _ => {
                    let inside = piece.visibility == Visibility::Visible
                        && self
                            .outlines
                            .iter()
                            .any(|outline| outline.holds(&piece, margin));

                    if inside {
                        pieces.push(piece);
                    }
                }
            }
        }

        let breaks: Vec<ViewPiece> = broken.into_values().collect();
        let bounds = pieces
            .iter()
            .chain(&breaks)
            .map(|piece| piece.curve.bounding_box(piece.range))
            .reduce(Aabb2::union);
        Ok(ViewLines {
            pieces,
            bounds,
            breaks,
            ..lines
        })
    }
}

fn joined(broken: &mut BTreeMap<EdgeId, ViewPiece>, edge: EdgeId, piece: ViewPiece) {
    let piece = ViewPiece {
        visibility: Visibility::Visible,
        ..piece
    };

    match broken.get_mut(&edge) {
        Some(kept) => {
            let start = kept.range.start().min(piece.range.start());
            let end = kept.range.end().max(piece.range.end());

            if let Some(range) = Interval::new(start, end) {
                kept.range = range;
            }
        }

        None => {
            broken.insert(edge, piece);
        }
    }
}

fn partial_lines(
    auxiliary: &AuxiliaryView,
    lines: ViewLines,
    frame: &Plane,
    bodies: &[(FeatureId, &Solid)],
) -> Result<ViewLines, DrawingViewError> {
    let (index, solid) = bodies
        .iter()
        .enumerate()
        .find(|(_, (body, _))| *body == auxiliary.face.body)
        .map(|(index, (_, solid))| (index, *solid))
        .ok_or(DrawingViewError::PartialFaceNotDrawn)?;
    let faces = attached_faces(&auxiliary.face, solid);

    if faces.is_empty() {
        return Err(DrawingViewError::PartialFaceNotDrawn);
    }

    let solids: Vec<&Solid> = bodies.iter().map(|(_, solid)| *solid).collect();
    let tolerance = MeshQuality::SMOOTH.tolerance(scene_extent(&solids));
    let step = (tolerance.chord() * SIDE_STEPS).max(LEAST_SIDE_STEP);

    let outlines = faces
        .iter()
        .filter_map(|face| FaceOutline::of(solid, *face, frame, &tolerance))
        .collect();
    let partial = Partial {
        shown: ShownFace {
            solid,
            index,
            faces,
        },
        frame,
        outlines,
        step,
    };
    partial.trimmed(lines, step / 2.0)
}

fn seen_square(
    auxiliary: &AuxiliaryView,
    resolved: ResolvedAuxiliary,
    bodies: &[(FeatureId, &Solid)],
) -> Result<ViewLines, DrawingViewError> {
    let solids: Vec<&Solid> = bodies.iter().map(|(_, solid)| *solid).collect();
    let (look, up) = resolved.look_and_up(auxiliary);

    let looking = HiddenLineView::new(look, up)?;
    let lines = lines_seen(DrawnView::Auxiliary(auxiliary.letter), &looking, &solids)?;

    if auxiliary.partial {
        partial_lines(auxiliary, lines, looking.frame(), bodies)
    } else {
        Ok(lines)
    }
}

pub fn auxiliary_view(
    auxiliary: &AuxiliaryView,
    resolved: ResolvedAuxiliary,
    bodies: &[(FeatureId, &Solid)],
) -> Result<ViewLines, DrawingViewError> {
    if bodies.is_empty() {
        return Err(DrawingViewError::NoBodies);
    }
    panic::catch_unwind(AssertUnwindSafe(|| {
        seen_square(auxiliary, resolved, bodies)
    }))
    .map_err(|_| DrawingViewError::Panicked)?
}

fn sheet_points(piece: &ViewPiece, placed: &PlacedView) -> Vec<Point2> {
    let chord = BREAK_CHORD / placed.scale.max(f64::MIN_POSITIVE);
    match SamplingTolerance::new(chord, BREAK_ANGLE) {
        Some(tolerance) => piece
            .curve
            .sample(piece.range, &tolerance)
            .into_iter()
            .map(|sample| placed.on_sheet(sample.point))
            .collect(),
        None => [piece.range.start(), piece.range.end()]
            .map(|at| placed.on_sheet(piece.curve.point(at)))
            .to_vec(),
    }
}

fn overshot(points: &mut Vec<Point2>, start_free: bool, end_free: bool) {
    let reach = |end: Point2, next: Point2| {
        (end - next)
            .try_normalize()
            .map(|away| end + away * BREAK_OVERSHOOT)
    };

    if end_free
        && let (Some(last), Some(before)) =
            (points.last().copied(), points.iter().rev().nth(1).copied())
        && let Some(past) = reach(last, before)
    {
        points.push(past);
    }

    if start_free
        && let (Some(first), Some(after)) = (points.first().copied(), points.get(1).copied())
        && let Some(past) = reach(first, after)
    {
        points.insert(0, past);
    }
}

fn along(points: &[Point2], distance: f64) -> Option<(Point2, Vector2)> {
    let mut walked = 0.0;

    for (from, to) in points.iter().zip(points.iter().skip(1)) {
        let length = (*to - *from).length();

        if length > 0.0 && walked + length >= distance {
            let direction = (*to - *from) / length;

            return Some((*from + direction * (distance - walked), direction));
        }

        walked += length;
    }
    None
}

fn zigzagged(points: Vec<Point2>) -> Vec<Point2> {
    let lengths: Vec<f64> = points
        .iter()
        .zip(points.iter().skip(1))
        .map(|(from, to)| (*to - *from).length())
        .collect();
    let length: f64 = lengths.iter().sum();

    if length < ZIGZAG_RUN * 2.0 {
        return points;
    }

    let (from, to) = ((length - ZIGZAG_RUN) / 2.0, (length + ZIGZAG_RUN) / 2.0);

    let (Some((start, direction)), Some((end, _))) = (along(&points, from), along(&points, to))
    else {
        return points;
    };
    let across = direction.perp() * ZIGZAG_RISE;

    let zigzag = [
        start,
        start + direction * (ZIGZAG_RUN / 4.0) + across,
        start + direction * (ZIGZAG_RUN * 3.0 / 4.0) - across,
        end,
    ];

    let mut walked = 0.0;
    let mut drawn = Vec::new();
    let mut placed = false;

    for (point, length) in points.iter().zip(lengths.iter().chain([&0.0])) {
        if walked < from || walked > to {
            if walked > to && !placed {
                drawn.extend(zigzag);
                placed = true;
            }

            drawn.push(*point);
        }

        walked += length;
    }

    if !placed {
        drawn.extend(zigzag);
    }
    drawn
}

pub fn drawn_break_lines(lines: &ViewLines, placed: &PlacedView) -> Vec<Vec<Point2>> {
    let ends: Vec<(usize, Point2)> = lines
        .breaks
        .iter()
        .enumerate()
        .flat_map(|(index, piece)| {
            [piece.range.start(), piece.range.end()].map(|at| (index, piece.curve.point(at)))
        })
        .collect();
    let free = |index: usize, end: Point2| {
        !ends
            .iter()
            .any(|(other, point)| *other != index && (*point - end).length() <= SAME_END)
    };

    lines
        .breaks
        .iter()
        .enumerate()
        .map(|(index, piece)| {
            let mut points = sheet_points(piece, placed);

            overshot(
                &mut points,
                free(index, piece.curve.point(piece.range.start())),
                free(index, piece.curve.point(piece.range.end())),
            );
            zigzagged(points)
        })
        .filter(|points| points.len() >= 2)
        .collect()
}
