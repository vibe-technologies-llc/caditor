use std::borrow::Cow;

use caditor_document::{
    Document, Edit, EditError, FeatureId, FeatureKind, Hole, HoleBottom, HoleDepth, HoleShape,
    HoleSizing, HoleStandard, HoleStep, HoleStyle, SketchAttachment, SketchFeature, TappedThread,
    ThreadForm, Transaction, hole_centres,
};
use caditor_expression::{Expression, Unit};
use caditor_geometry::{Plane, Point2, Ray};
use caditor_kernel::{FaceId, LINEAR_RESOLUTION, Solid};
use caditor_sketch::{Entity, EntityId, Sketch};

use crate::{
    bodies,
    body_selection::{self, Standing, face_boundary},
    commands::{Command, Reason},
    editing::{self, EditingCommand, FirstPick, SketchEditing},
    first_pick::FaceTool,
    hole_on_curve::{self, CurveHoleError},
    last_values::{Remembered, Starts},
    model::{Action, Model, Notice},
    queued::{self, Pending},
    reference_picking::{Picking, Slot},
    scene,
    selection::{Pickable, Selection},
    sketch_placement::{self, FaceChoice},
    solid_tools::{self, SweepSourceError},
    units::LengthUnit,
    visibility::{self, Drawn},
};

pub const TITLE: &str = "Hole";
pub const DESCRIPTION: &str =
    "Drill a hole at every point of the sketch: plain, counterbored, countersunk or stepped";
pub const DEFAULT_DIAMETER: f64 = 6.0;
pub const DEFAULT_DEPTH: f64 = 10.0;
pub const DEFAULT_COUNTERBORE_DIAMETER: f64 = 10.0;
pub const DEFAULT_COUNTERBORE_DEPTH: f64 = 3.0;
pub const DEFAULT_COUNTERSINK_DIAMETER: f64 = 10.0;
pub const DEFAULT_COUNTERSINK_ANGLE: f64 = 90.0;
pub const DEFAULT_DRILL_POINT_ANGLE: f64 = 118.0;
pub const DEFAULT_SLOT_LENGTH: f64 = 10.0;
pub const DEFAULT_STEP_DIAMETER: f64 = 8.0;
pub const DEFAULT_STEP_DEPTH: f64 = 2.0;
const FACE_SAMPLES: u32 = 16;
const SEARCH_STEPS: u32 = 16;
const REFINEMENTS: usize = 4;
const TIE: f64 = 1e-3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum HoleStartError {
    #[error(
        "Select a face of a body, or draw a sketch on one and place points where the holes go; a sketch already drilled or swept is not guessed"
    )]
    NoSketch,
    #[error("Select one face of a body to drill it, or the points of a sketch")]
    NothingToDrill,
    #[error("Place points or circles in the sketch where the holes go")]
    NoPoints,
    #[error("Make a body to drill into first")]
    NoBody,
    #[error(
        "Select a face of a body, or draw a sketch on one and place points where the holes \
         go; with one body shown, its face can be clicked after the tool is started"
    )]
    NoSketchOfSeveral,
    #[error("{}", body_selection::NO_BODY_SHOWN)]
    NoBodyShown,
    #[error("{}", Pending::BodyShape)]
    NoShape,
    #[error(transparent)]
    SweepSource(#[from] SweepSourceError),
}

impl Reason for HoleStartError {
    fn reason(&self) -> Cow<'static, str> {
        Cow::Owned(self.to_string())
    }

    fn pending(&self) -> Option<Pending> {
        matches!(self, Self::NoShape).then_some(Pending::BodyShape)
    }
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum HoleToolError {
    #[error(transparent)]
    Attachment(crate::sketch_placement::AttachmentError),
    #[error("{}", sketch_placement::NOT_FLAT)]
    NotFlat,
    #[error(
        "That face is too thin or too narrow to find a spot for the hole in its middle; \
         choose a wider face, or drill the hole from a sketch with a point on this one"
    )]
    TooThin,
    #[error("The hole no longer exists")]
    Gone,
    #[error("The hole's sketch holds more than one free point; edit the sketch to move its points")]
    NotOnePoint,
    #[error("Select one flat or round face of a body to drill the hole there")]
    NoFace,
    #[error("The click missed the face's plane")]
    Missed,
    #[error("The hole cannot stand on that face")]
    CannotStand { source: EditError },
    #[error(transparent)]
    OnCurve(#[from] CurveHoleError),
}

impl Reason for HoleToolError {
    fn reason(&self) -> Cow<'static, str> {
        Cow::Owned(self.to_string())
    }

    fn pending(&self) -> Option<Pending> {
        match self {
            Self::Attachment(error) => error.pending(),
            Self::OnCurve(error) => error.pending(),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HoleSource {
    pub sketch: FeatureId,
    pub body: FeatureId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoleStart {
    Sketch(HoleSource),
    Face(FaceChoice),
    CurvedFace(FaceChoice),
    ChooseFace,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Plain,
    Counterbore,
    Countersink,
    Stepped,
}

impl Kind {
    pub const ALL: [Self; 4] = [
        Self::Plain,
        Self::Counterbore,
        Self::Countersink,
        Self::Stepped,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Plain => "Plain",
            Self::Counterbore => "Counterbore",
            Self::Countersink => "Countersink",
            Self::Stepped => "Stepped",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Plain => "A straight hole",
            Self::Counterbore => "A wider flat-bottomed step at the mouth, for a bolt head",
            Self::Countersink => "A cone at the mouth, for a flat-head screw",
            Self::Stepped => {
                "Flat-bottomed steps narrowing into the hole, each with its own diameter and depth"
            }
        }
    }

    pub fn of(style: &HoleStyle) -> Self {
        match style {
            HoleStyle::Plain => Self::Plain,
            HoleStyle::Counterbore { .. } => Self::Counterbore,
            HoleStyle::Countersink { .. } => Self::Countersink,
            HoleStyle::Stepped(_) => Self::Stepped,
        }
    }

    pub fn style_for(self, standard: Option<HoleStandard>, unit: LengthUnit) -> HoleStyle {
        let Some(standard) = standard else {
            return self.default_style(unit);
        };
        match self {
            Self::Plain => HoleStyle::Plain,
            Self::Counterbore => {
                let (diameter, depth) = standard.counterbore();
                HoleStyle::Counterbore {
                    diameter: millimetres(diameter),
                    depth: millimetres(depth),
                }
            }
            Self::Countersink => HoleStyle::Countersink {
                diameter: millimetres(standard.countersink()),
                angle: solid_tools::degrees(DEFAULT_COUNTERSINK_ANGLE),
            },
            Self::Stepped => {
                let (diameter, depth) = standard.counterbore();
                let tenths = |value: f64| millimetres((value * 10.0).round() / 10.0);
                HoleStyle::Stepped(vec![
                    HoleStep {
                        diameter: millimetres(diameter),
                        depth: millimetres(depth),
                    },
                    HoleStep {
                        diameter: tenths((diameter + standard.diameter()) / 2.0),
                        depth: tenths(depth / 2.0),
                    },
                ])
            }
        }
    }

    pub fn default_style(self, unit: LengthUnit) -> HoleStyle {
        match self {
            Self::Plain => HoleStyle::Plain,
            Self::Counterbore => HoleStyle::Counterbore {
                diameter: unit.default_length(DEFAULT_COUNTERBORE_DIAMETER),
                depth: unit.default_length(DEFAULT_COUNTERBORE_DEPTH),
            },
            Self::Countersink => HoleStyle::Countersink {
                diameter: unit.default_length(DEFAULT_COUNTERSINK_DIAMETER),
                angle: solid_tools::degrees(DEFAULT_COUNTERSINK_ANGLE),
            },
            Self::Stepped => HoleStyle::Stepped(vec![
                HoleStep {
                    diameter: unit.default_length(DEFAULT_COUNTERBORE_DIAMETER),
                    depth: unit.default_length(DEFAULT_COUNTERBORE_DEPTH),
                },
                HoleStep {
                    diameter: unit.default_length(DEFAULT_STEP_DIAMETER),
                    depth: unit.default_length(DEFAULT_STEP_DEPTH),
                },
            ]),
        }
    }
}

pub fn default_drill_point() -> HoleBottom {
    HoleBottom::DrillPoint(solid_tools::degrees(DEFAULT_DRILL_POINT_ANGLE))
}

pub fn default_depth(unit: LengthUnit) -> Expression {
    unit.default_length(DEFAULT_DEPTH)
}

pub fn millimetres(value: f64) -> Expression {
    Expression::measure(value, Unit::Millimetre)
}

pub fn with_standard(hole: &Hole, standard: HoleStandard, unit: LengthUnit) -> Hole {
    Hole {
        diameter: millimetres(standard.diameter()),
        style: Kind::of(&hole.style).style_for(Some(standard), unit),
        standard: Some(standard),
        ..hole.clone()
    }
}

pub fn default_slot(unit: LengthUnit) -> HoleShape {
    HoleShape::Slot {
        length: unit.default_length(DEFAULT_SLOT_LENGTH),
        angle: solid_tools::degrees(0.0),
    }
}

pub fn start(
    model: &Model,
    drawn: Drawn<'_>,
    selection: &Selection,
    editing: &SketchEditing,
) -> Result<HoleStart, HoleStartError> {
    start_with_rows(model, drawn, selection, editing, &[])
}

pub fn start_with_rows(
    model: &Model,
    drawn: Drawn<'_>,
    selection: &Selection,
    editing: &SketchEditing,
    rows: &[FeatureId],
) -> Result<HoleStart, HoleStartError> {
    let sketch_chosen = selection
        .iter()
        .any(|pickable| matches!(pickable, Pickable::SketchEntity { .. }));
    let face = sketch_placement::selected_face(selection)
        .filter(|_| editing.feature().is_none() && !sketch_chosen);
    match face {
        Some(face) if sketch_placement::is_flat(model, face) => Ok(HoleStart::Face(face)),
        Some(face) => Ok(HoleStart::CurvedFace(face)),
        None => match source_with_rows(model, drawn, selection, editing, rows) {
            Err(HoleStartError::NoSketch | HoleStartError::NoPoints)
                if selection.is_empty() && rows.is_empty() && editing.feature().is_none() =>
            {
                face_to_click(model, drawn)
            }
            source => source.map(HoleStart::Sketch),
        },
    }
}

fn face_to_click(model: &Model, drawn: Drawn<'_>) -> Result<HoleStart, HoleStartError> {
    match body_selection::standing_bodies(model, drawn) {
        Standing::Only(body) => {
            bodies::shown(model.evaluation(), body).ok_or(HoleStartError::NoShape)?;
            Ok(HoleStart::ChooseFace)
        }
        Standing::Several => Err(HoleStartError::NoSketchOfSeveral),
        Standing::None => Err(HoleStartError::NoBodyShown),
    }
}

fn source_with_rows(
    model: &Model,
    drawn: Drawn<'_>,
    selection: &Selection,
    editing: &SketchEditing,
    rows: &[FeatureId],
) -> Result<HoleSource, HoleStartError> {
    let document = model.document();
    let may_guess = selection.is_empty();

    let swept = solid_tools::sweep_source_with_rows(
        document,
        model.evaluation(),
        selection,
        editing,
        rows,
        if may_guess {
            solid_tools::Guess::Drill
        } else {
            solid_tools::Guess::Never
        },
    )?
    .ok_or(if may_guess {
        HoleStartError::NoSketch
    } else {
        HoleStartError::NothingToDrill
    })?;
    let sketch = swept.sketch;
    let definition = editing::edited_sketch(document, sketch).ok_or(HoleStartError::NoSketch)?;

    if hole_centres(definition).is_empty() {
        return Err(HoleStartError::NoPoints);
    }

    let attached = document
        .feature(sketch)
        .and_then(|feature| feature.kind.attachment())
        .and_then(|attachment| attachment.body());
    let body = attached
        .or(swept.body)
        .or_else(|| {
            document
                .bodies_standing_in(model.evaluation())
                .into_iter()
                .rev()
                .find(|body| drawn.body(*body))
        })
        .ok_or(HoleStartError::NoBody)?;
    Ok(HoleSource { sketch, body })
}

pub fn new_hole(sketch: FeatureId, body: FeatureId, starts: &Starts) -> FeatureKind {
    FeatureKind::Hole(Hole {
        sketch,
        body,
        diameter: starts.length(Remembered::HoleDiameter, DEFAULT_DIAMETER),
        depth: HoleDepth::Blind(starts.length(Remembered::HoleDepth, DEFAULT_DEPTH)),
        style: HoleStyle::Plain,
        reversed: false,
        shape: HoleShape::Round,
        standard: None,
        sizing: HoleSizing::Typed,
        bottom: HoleBottom::Flat,
        thread: TappedThread {
            form: ThreadForm::Modelled,
            ..TappedThread::default()
        },
    })
}

pub fn create_on_face(
    model: &Model,
    face: FaceChoice,
) -> Result<(Transaction, FeatureId, String), HoleToolError> {
    let document = model.document();
    let (attachment, plane) = sketch_placement::sketch_face_at(model, face, document.bar_index())
        .map_err(HoleToolError::Attachment)?;
    let middle = middle_in_face(model, face, &plane)?;
    let sketch_name = editing::next_sketch_name(document);
    let name = editing::next_feature_name(document, TITLE);
    let mut sketch = Sketch::new(plane);

    sketch.add_point(middle);

    let mut transaction = document.transaction(format!("Create {name}"));

    let placed = transaction.add_feature(
        sketch_name.clone(),
        FeatureKind::Sketch(SketchFeature::on_face(sketch, attachment)),
    );

    transaction.edit(Edit::SetFeatureHidden {
        id: placed,
        hidden: true,
    });

    let feature = transaction.add_feature(
        name.clone(),
        new_hole(placed, face.body, &Starts::of(model)),
    );
    let told = format!(
        "{name} is drilled in the middle of the face, as far from its edges as it can be. From \
         its panel, type its Position, measure it from edges, centre it on a round edge or add \
         more holes on the face; {sketch_name} holds its points."
    );
    Ok((transaction.finish(), feature, told))
}

pub fn face_middle(model: &Model, face: FaceChoice, plane: &Plane) -> Option<Point2> {
    middle_in_face(model, face, plane).ok()
}

fn middle_in_face(model: &Model, face: FaceChoice, plane: &Plane) -> Result<Point2, HoleToolError> {
    let body = bodies::shown(model.evaluation(), face.body).ok_or(HoleToolError::NotFlat)?;
    let id = bodies::find_face(body, face.face).ok_or(HoleToolError::NotFlat)?;

    middle_of(&body.solid, id, plane).ok_or(HoleToolError::TooThin)
}

pub fn middle_of(solid: &Solid, id: FaceId, plane: &Plane) -> Option<Point2> {
    deepest_point(&boundary_segments(solid, id, plane))
}

pub fn clear_spot(solid: &Solid, id: FaceId, plane: &Plane, taken: &[Point2]) -> Option<Point2> {
    let mut segments = boundary_segments(solid, id, plane);

    segments.extend(taken.iter().map(|point| [*point, *point]));
    deepest_point(&segments)
}

fn boundary_segments(solid: &Solid, id: FaceId, plane: &Plane) -> Vec<[Point2; 2]> {
    face_boundary(solid, id)
        .into_iter()
        .filter_map(|edge| solid.edge(edge))
        .flat_map(|edge| {
            let interval = edge.interval();
            let points: Vec<Point2> = (0..=FACE_SAMPLES)
                .map(|step| {
                    let t = f64::from(step) / f64::from(FACE_SAMPLES);
                    let at = interval.start() + (interval.end() - interval.start()) * t;
                    plane.to_local(edge.curve().point(at))
                })
                .collect();
            points
                .windows(2)
                .filter_map(|pair| match pair {
                    [start, end] => Some([*start, *end]),
                    _ => None,
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

fn deepest_point(boundary: &[[Point2; 2]]) -> Option<Point2> {
    let first = boundary.first()?[0];
    let (low, high) = boundary
        .iter()
        .flatten()
        .fold((first, first), |(low, high), point| {
            (low.min(*point), high.max(*point))
        });

    let middle = (low + high) / 2.0;
    let mut best = depth(boundary, middle).map(|depth| (depth, middle));
    let mut centre = middle;
    let mut half = (high - low) / 2.0;

    for _ in 0..REFINEMENTS {
        for row in 0..=SEARCH_STEPS {
            for column in 0..=SEARCH_STEPS {
                let fraction =
                    Point2::new(f64::from(column), f64::from(row)) / f64::from(SEARCH_STEPS) * 2.0
                        - Point2::new(1.0, 1.0);
                let candidate = centre + fraction * half;

                let Some(distance) = depth(boundary, candidate) else {
                    continue;
                };

                let better = best.is_none_or(|(deepest, chosen): (f64, Point2)| {
                    distance > deepest * (1.0 + TIE)
                        || (distance >= deepest * (1.0 - TIE)
                            && candidate.distance(middle) < chosen.distance(middle))
                });
                if better {
                    best = Some((distance, candidate));
                }
            }
        }

        let (_, chosen) = best?;

        centre = chosen;
        half *= 2.0 / f64::from(SEARCH_STEPS);
    }
    best.map(|(_, point)| point)
}

fn depth(boundary: &[[Point2; 2]], point: Point2) -> Option<f64> {
    inside(boundary, point)
        .then(|| clearance(boundary, point))
        .filter(|clearance| *clearance > LINEAR_RESOLUTION)
}

fn inside(boundary: &[[Point2; 2]], point: Point2) -> bool {
    boundary
        .iter()
        .filter(|[start, end]| {
            (start.y > point.y) != (end.y > point.y)
                && point.x < start.x + (point.y - start.y) / (end.y - start.y) * (end.x - start.x)
        })
        .count()
        % 2
        == 1
}

fn clearance(boundary: &[[Point2; 2]], point: Point2) -> f64 {
    boundary
        .iter()
        .map(|[start, end]| {
            let along = *end - *start;
            let length = along.length_squared();

            let t = if length > 0.0 {
                ((point - *start).dot(along) / length).clamp(0.0, 1.0)
            } else {
                0.0
            };
            point.distance(*start + along * t)
        })
        .fold(f64::INFINITY, f64::min)
}

pub fn create(
    document: &Document,
    source: HoleSource,
    starts: &Starts,
) -> (Transaction, FeatureId) {
    let name = editing::next_feature_name(document, TITLE);
    let mut transaction = document.transaction(format!("Create {name}"));

    let feature = transaction.add_feature(name, new_hole(source.sketch, source.body, starts));

    if visibility::is_shown(document, source.sketch) {
        transaction.edit(Edit::SetFeatureHidden {
            id: source.sketch,
            hidden: true,
        });
    }
    (transaction.finish(), feature)
}

pub fn create_actions(model: &Model, start: HoleStart) -> Vec<Action> {
    match start {
        HoleStart::Sketch(source) => {
            let (transaction, feature) = create(model.document(), source, &Starts::of(model));
            vec![
                Action::Apply(transaction),
                Action::Editing(EditingCommand::OpenSolid(feature)),
            ]
        }
        HoleStart::Face(face) => match create_on_face(model, face) {
            Ok((transaction, feature, told)) => vec![
                Action::Apply(transaction),
                Action::Editing(EditingCommand::OpenSolid(feature)),
                Action::Inform(Notice::info(told)),
            ],
            Err(error) => vec![queued::refused(Command::Hole, TITLE, &error)],
        },
        HoleStart::CurvedFace(face) => match hole_on_curve::create(model, face) {
            Ok((transaction, feature, told)) => vec![
                Action::Apply(transaction),
                Action::Editing(EditingCommand::OpenSolid(feature)),
                Action::Editing(EditingCommand::Pick(Picking::new(feature, Slot::HolePlace))),
                Action::Inform(Notice::info(told)),
            ],
            Err(error) => vec![queued::refused(Command::Hole, TITLE, &error)],
        },
        HoleStart::ChooseFace => vec![Action::Editing(EditingCommand::AwaitFirstPick(
            FirstPick::Face(FaceTool::Hole),
        ))],
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LonePoint {
    pub entity: EntityId,
    pub at: Point2,
}

pub fn lone_point(document: &Document, hole: &Hole) -> Option<LonePoint> {
    let sketch = document.feature(hole.sketch)?.kind.sketch()?;

    if sketch.constraints().len() > 0 {
        return None;
    }

    let mut entities = sketch.entities();
    match (entities.next(), entities.next()) {
        (Some((entity, Entity::Point(at))), None) if !sketch.is_projected(entity) => {
            Some(LonePoint { entity, at: *at })
        }
        _ => None,
    }
}

pub fn moved(
    document: &Document,
    feature: FeatureId,
    hole: &Hole,
    at: Point2,
) -> Result<Transaction, HoleToolError> {
    let name = &document.feature(feature).ok_or(HoleToolError::Gone)?.name;
    let point = lone_point(document, hole).ok_or(HoleToolError::NotOnePoint)?;
    Ok(Transaction::single(
        format!("Move {name}"),
        Edit::SetSketchEntity {
            feature: hole.sketch,
            id: point.entity,
            entity: Entity::Point(at),
        },
    ))
}

fn placed(
    model: &Model,
    feature: FeatureId,
    hole: &Hole,
    face: FaceChoice,
    ray: Option<Ray>,
) -> Result<Transaction, HoleToolError> {
    let document = model.document();

    if hole_on_curve::mount(document, hole).is_some() || !sketch_placement::is_flat(model, face) {
        return Ok(hole_on_curve::moved(model, feature, hole, face, ray)?);
    }

    let name = &document.feature(feature).ok_or(HoleToolError::Gone)?.name;
    let point = lone_point(document, hole).ok_or(HoleToolError::NotOnePoint)?;
    let index = document
        .feature_index(hole.sketch)
        .ok_or(HoleToolError::Gone)?;
    let (attachment, plane) =
        sketch_placement::sketch_face_at(model, face, index).map_err(HoleToolError::Attachment)?;
    let current = document
        .feature(hole.sketch)
        .and_then(|sketch| sketch.kind.attachment())
        .and_then(|attachment| attachment.face());

    let stays = current == Some(&attachment.attachment);
    let frame = if stays {
        scene::sketch_plane(document, model.evaluation(), hole.sketch).unwrap_or(plane)
    } else {
        plane
    };
    let at = match ray {
        Some(ray) => {
            frame.to_local(ray.at(ray.intersect_plane(&frame).ok_or(HoleToolError::Missed)?))
        }
        None => middle_in_face(model, face, &frame)?,
    };
    let mut transaction = document.transaction(format!("Move {name}"));

    if !stays {
        transaction.edit(Edit::SetSketchPlacement {
            feature: hole.sketch,
            plane,
            attachment: Some(SketchAttachment::Face(Box::new(attachment))),
        });
    }
    transaction.edit(Edit::SetSketchEntity {
        feature: hole.sketch,
        id: point.entity,
        entity: Entity::Point(at),
    });
    if hole.body != face.body {
        transaction.edit(Edit::SetFeatureKind {
            id: feature,
            kind: FeatureKind::Hole(Hole {
                body: face.body,
                ..hole.clone()
            }),
        });
    }

    let transaction = transaction.finish();

    document
        .check(&transaction)
        .map_err(|source| HoleToolError::CannotStand { source })?;
    Ok(transaction)
}

pub fn place_change(
    model: &Model,
    selection: &Selection,
    feature: FeatureId,
    hole: &Hole,
) -> Result<Transaction, HoleToolError> {
    let face = sketch_placement::selected_face(selection).ok_or(HoleToolError::NoFace)?;
    placed(model, feature, hole, face, None)
}

pub fn place_click(
    model: &Model,
    feature: FeatureId,
    pickable: Pickable,
    ray: Option<Ray>,
) -> Vec<Action> {
    let Some(hole) = model
        .document()
        .feature(feature)
        .and_then(|owner| owner.kind.hole())
    else {
        return vec![Action::Editing(EditingCommand::StopPicking)];
    };
    let result = FaceChoice::of(pickable)
        .ok_or(HoleToolError::NoFace)
        .and_then(|face| placed(model, feature, hole, face, ray));
    match result {
        Ok(transaction) => vec![
            Action::Apply(transaction),
            Action::Editing(EditingCommand::StopPicking),
        ],
        Err(error) => vec![Action::Inform(Notice::warning(error.to_string()))],
    }
}

pub fn edit(document: &Document, feature: FeatureId, hole: Hole) -> Option<Transaction> {
    let name = &document.feature(feature)?.name;
    let transaction = Transaction::single(
        format!("Edit {name}"),
        Edit::SetFeatureKind {
            id: feature,
            kind: FeatureKind::Hole(hole),
        },
    );
    Some(document.carrying_owners(transaction, feature, []))
}

#[cfg(test)]
mod tests {
    use caditor_geometry::Point2;

    use super::{LINEAR_RESOLUTION, clearance, deepest_point};

    const THIN_SLANTED_L: [(f64, f64); 6] = [
        (0.0, 0.0),
        (37.59, 32.969),
        (37.458, 33.12),
        (0.018, 0.282),
        (-32.819, 37.722),
        (-32.969, 37.590),
    ];

    fn outline(corners: &[(f64, f64)]) -> Vec<[Point2; 2]> {
        let points: Vec<Point2> = corners.iter().map(|(x, y)| Point2::new(*x, *y)).collect();
        points
            .iter()
            .zip(points.iter().cycle().skip(1))
            .map(|(start, end)| [*start, *end])
            .collect()
    }

    fn turned_thin_l_in_whole_millimetres(
        degrees: f64,
        arm: f64,
        offset: (f64, f64),
    ) -> Vec<(f64, f64)> {
        let (sin, cos) = degrees.to_radians().sin_cos();

        [
            (0.0, 0.0),
            (arm, 0.0),
            (arm, 0.2),
            (0.2, 0.2),
            (0.2, arm),
            (0.0, arm),
        ]
        .iter()
        .map(|(x, y)| {
            (
                (x * cos - y * sin + offset.0).round(),
                (x * sin + y * cos + offset.1).round(),
            )
        })
        .collect()
    }

    #[test]
    fn a_rectangle_is_drilled_at_its_middle() {
        let rectangle = outline(&[(0.0, 0.0), (100.0, 0.0), (100.0, 40.0), (0.0, 40.0)]);

        let point = deepest_point(&rectangle).unwrap();

        assert!(point.distance(Point2::new(50.0, 20.0)) < 1e-9);
    }

    #[test]
    fn an_l_shaped_face_is_drilled_on_its_material() {
        let l_shape = outline(&[
            (0.0, 0.0),
            (100.0, 0.0),
            (100.0, 20.0),
            (20.0, 20.0),
            (20.0, 100.0),
            (0.0, 100.0),
        ]);

        let point = deepest_point(&l_shape).unwrap();

        let in_the_foot = point.y < 20.0 && point.x < 100.0;
        let in_the_leg = point.x < 20.0 && point.y < 100.0;

        assert!(in_the_foot || in_the_leg, "{point:?}");
        assert!(point.x > 9.0 && point.y > 9.0, "{point:?}");
    }

    #[test]
    fn a_face_with_a_hole_in_its_middle_is_drilled_beside_the_hole() {
        let mut face = outline(&[(0.0, 0.0), (60.0, 0.0), (60.0, 60.0), (0.0, 60.0)]);

        face.extend(outline(&[
            (20.0, 20.0),
            (40.0, 20.0),
            (40.0, 40.0),
            (20.0, 40.0),
        ]));

        let point = deepest_point(&face).unwrap();

        let clear_of_the_hole =
            !(20.0..=40.0).contains(&point.x) || !(20.0..=40.0).contains(&point.y);

        assert!(clear_of_the_hole, "{point:?}");
    }

    #[test]
    fn a_u_shaped_face_is_drilled_in_one_of_its_arms_or_its_base() {
        let u_shape = outline(&[
            (0.0, 0.0),
            (60.0, 0.0),
            (60.0, 60.0),
            (40.0, 60.0),
            (40.0, 20.0),
            (20.0, 20.0),
            (20.0, 60.0),
            (0.0, 60.0),
        ]);

        let point = deepest_point(&u_shape).unwrap();

        let in_the_gap = (20.0..=40.0).contains(&point.x) && point.y > 20.0;

        assert!(!in_the_gap, "{point:?}");
    }

    #[test]
    fn a_thin_slanted_l_leaves_no_spot_for_the_search_to_find() {
        let l_shape = outline(&THIN_SLANTED_L);

        assert_eq!(deepest_point(&l_shape), None);
    }

    #[test]
    fn a_thin_l_tilted_17_degrees_gets_no_spot_on_its_outline() {
        let cases = [
            (29.08288209820789, (-14.361576087899957, 0.0)),
            (29.072762475890727, (-20.352841294146256, 0.0)),
            (29.079521410428832, (-12.47010082526916, 0.0)),
            (28.993116231432854, (-18.35197437515461, 24.228386746158804)),
        ];

        for (arm, offset) in cases {
            let l_shape = outline(&turned_thin_l_in_whole_millimetres(17.0, arm, offset));

            if let Some(point) = deepest_point(&l_shape) {
                assert!(
                    clearance(&l_shape, point) > LINEAR_RESOLUTION,
                    "{arm} {offset:?}: {point:?}"
                );
            }
        }
    }
}
