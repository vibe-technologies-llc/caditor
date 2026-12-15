use std::{
    borrow::Cow,
    cell::OnceCell,
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::Arc,
};

use caditor_document::{
    AngleMate, AngleSides, AxisMate, AxisReference, AxisSide, AxisTurn, Between, Blend, BlendKind,
    BodyAppearance, BodyOperation, BodyPlacement, BodyPoint, ChamferForm, CircularPattern,
    ClosedEnds, Coil, CoilLength, CoilTurning, Combine, CombineOperation, ConfigurationId,
    CopyOrientation, CurvePattern, CurvePatternPath, CurveSpacing, CurveStation, Datum, DatumAxis,
    DatumFrame, DatumPlane, DatumPoint, DeleteFace, Document, Draft, EdgeGroup, EdgeRule, Edit,
    Emboss, EmbossForm, Extrude, ExtrudeEnd, ExtrudeExtent, FaceAngle, FaceAttachment,
    FaceAxisMate, FaceColour, FaceMate, FaceOnRound, FacePair, FaceTangent, FaceThickness,
    FaceTurn, Feature, FeatureId, FeatureKind, FilletSizing, Finish, HOME_VIEW_NAME, Helix,
    HelixKind, Hole, HoleBottom, HoleDepth, HoleFit, HoleShape, HoleSizing, HoleStandard, HoleStep,
    HoleStyle, Import, LinearDirection, LinearSpacing, Loft, LoftSection, MAX_BODY_FOLDER_DEPTH,
    MAX_BODY_NAME_CHARS, MAX_GROUP_NAME_CHARS, MAX_MATERIAL_NAME_CHARS, MAX_PATTERN_INSTANCES,
    MAX_SAVED_VIEWS, MAX_VIEW_NAME_CHARS, MIN_OPACITY_PERCENT, Mate, MatePair, MeasuredItem,
    Measurement, MetricSize, Mirror, MirrorOutcome, ModelProperties, ModelProperty, Move, MoveFace,
    NamedView, OPAQUE_PERCENT, ORIGINAL_INSTANCE, Of, OffsetFace, OutlineOrigin, OutlinePart,
    Parameter, ParameterOwner, Pattern, PatternKind, PatternOutcome, PieceKey, PieceLooks,
    PieceStandIns, Pieces, Pipe, PitchRow, PlaneReference, PlaneRotation, PlaneThrough, PointBy,
    PointMate, PointReference, PointTarget, PointsPattern, Primitive, PrimitiveAnchor,
    PrimitiveShape, PrincipalAxis, PrincipalGeometry, PrincipalPlane, PrincipalShowing,
    ProjectionSource, Reading, RegionChoice, Remove, ReplaceFace, Revolve, RevolveAxis,
    RevolveExtent, Rgb, Rib, RibDirection, RibEnds, RibSide, RollbackBar, SavedView, SavedViews,
    Scale, ShapeRow, Shell, ShellSide, SketchAttachment, SketchFace, SketchFeature, SolidFeature,
    SolidStart, Split, SplitAlong, SplitCarry, SplitFace, StepText, Sweep, SweepPath, TappedThread,
    Thread, ThreadFamily, ThreadForm, ThreadHand, ThreadLength, ThreadSide, ThreadSize,
    Transaction, TurnCentre, Wall, folder_label, group_name, material_name, names_body_edges,
    unscaled, untwisted, view_name,
};
use caditor_expression::{BinaryOperator, Expression, ParameterId, Quantity, Unit};
use caditor_geometry::{Plane, Point2, Point3, Rotation3, Vector2, Vector3};
use caditor_kernel::{
    BoundaryPiece, CoilPlacement, CoilShape, EdgeName, EdgeReference, FaceCopy, FaceName,
    FaceOrigin, FaceReference, LoftSkin, PipeShape, RegionKey, RegionReference, Side, Solid,
    SweepOrientation, VertexName, WallSide,
};
use caditor_sketch::{
    ChainSize, Constraint, ConstraintId, EllipseEnd, Entity, EntityId, FitSpacing, Gear, Meshing,
    PointTarget as SketchTarget, Quadrant, Sketch, SplineKind, Text, TextAlign,
};
use caditor_step::ReadError;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::DeserializeOwned};
use serde_json::Value;

use crate::{
    checked_texts::persist_checked,
    configurations::{ConfigurationsRecord, configurations_record_of, restore_configurations},
    drawings::{DrawingsRecord, drawings_record_of, restore_drawings},
    parallel::in_parallel,
    reference_images::{
        Pictures, ReferenceImageRecord, reference_image_record, restore_reference_image,
        share_picture,
    },
    selection_sets::{SelectionSetsRecord, restore_selection_sets, selection_sets_record_of},
};

#[cfg(test)]
mod read_ahead_tests;

pub const FORMAT_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Record {
    Parameter(ParameterRecord),
    Feature(Box<FeatureRecord>),
    NextIds(NextIdsRecord),
    Principal(PrincipalRecord),
    Suppressed(SuppressedRecord),
    Rollback(RollbackRecord),
    Properties(PropertiesRecord),
    Views(ViewsRecord),
    NamedValues(NamedValuesRecord),
    SelectionSets(SelectionSetsRecord),
    Configurations(ConfigurationsRecord),
    Drawings(DrawingsRecord),
}

pub(crate) const RECORD_KINDS: [&str; 12] = [
    "parameter",
    "feature",
    "next_ids",
    "principal",
    "suppressed",
    "rollback",
    "properties",
    "views",
    "named_values",
    "selection_sets",
    "configurations",
    "drawings",
];

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub(crate) struct NamedValuesRecord {
    pub values: Vec<Lenient<NamedValueRecord>>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct NamedValueRecord {
    pub parameter: u64,
    pub owner: OwnerRecord,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum OwnerRecord {
    Feature { feature: u64, value: String },
    Dimension { sketch: u64, constraint: u64 },
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub(crate) struct PropertiesRecord {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub part_number: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub revision: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub author: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub organisation: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub(crate) struct ViewsRecord {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub named: Vec<Lenient<NamedViewRecord>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home: Option<Lenient<ViewRecord>>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct NamedViewRecord {
    pub name: String,
    pub view: ViewRecord,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct ViewRecord {
    pub target: [f64; 3],
    pub orientation: [f64; 4],
    pub distance: f64,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct SuppressedRecord {
    pub features: Vec<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct RollbackRecord {
    pub before: u64,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct ParameterRecord {
    pub id: u64,
    pub name: String,
    pub expression: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct FeatureRecord {
    pub id: u64,
    pub name: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub appearance: Option<Lenient<AppearanceRecord>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub piece_looks: Vec<Lenient<PieceLookRecord>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub piece_stand_ins: Vec<Lenient<StandInRecord>>,
    #[serde(flatten)]
    pub kind: FeatureKindRecord,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct PieceLookRecord {
    pub piece: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub appearance: Option<Lenient<AppearanceRecord>>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) struct StandInRecord {
    pub curve: u64,
    pub carrier: u64,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct SeparatePiecesRecord {
    pub feature: FeatureKindRecord,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PiecesRecord {
    OneBody,
    BodyEach,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct AppearanceRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub density: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub folder: Vec<Lenient<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finish: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub faces: Vec<Lenient<FaceColourRecord>>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct FaceColourRecord {
    #[serde(flatten)]
    pub face: FaceRecord,
    pub colour: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finish: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum FeatureKindRecord {
    Sketch(SketchRecord),
    Extrude(ExtrudeRecord),
    ExtrudeTo(ExtrudeToRecord),
    ExtrudeFrom(ExtrudeFromRecord),
    Revolve(RevolveRecord),
    RevolveTwoAngles(RevolveTwoAnglesRecord),
    RevolveFrom(RevolveFromRecord),
    Fillet(BlendRecord),
    Chamfer(BlendRecord),
    Shell(ShellRecord),
    Combine(CombineRecord),
    Move(MoveRecord),
    Copy(MoveRecord),
    Mirror(MirrorRecord),
    Split(SplitRecord),
    Scale(ScaleRecord),
    Hole(HoleRecord),
    HoleByCircles(HoleRecord),
    HoleScaledByCircles(HoleRecord),
    LinearPattern(Box<LinearPatternRecord>),
    CircularPattern(Box<CircularPatternRecord>),
    Pattern(Box<PatternRecord>),
    Plane(Box<DatumPlaneRecord>),
    Axis(Box<DatumAxisRecord>),
    Point(Box<DatumPointRecord>),
    Remove(RemoveRecord),
    PlaneThrough(Box<PlaneThroughRecord>),
    AxisThrough(Box<AxisThroughRecord>),
    Import(ImportRecord),
    CutSeveral(Box<CutSeveralRecord>),
    PlacedImport(Box<PlacedImportRecord>),
    RevolveOneSide(Box<RevolveOneSideRecord>),
    SteppedHole(Box<SteppedHoleRecord>),
    FeaturePattern(Box<FeaturePatternRecord>),
    MoveAboutCentre(Box<MoveAboutCentreRecord>),
    MoveAboutAxis(Box<MoveAboutAxisRecord>),
    CombineTools(Box<CombineToolsRecord>),
    DrillPointHole(Box<DrillPointHoleRecord>),
    PlaneConstruction(Box<PlaneConstructionRecord>),
    PointConstruction(Box<PointConstructionRecord>),
    DatumConstruction(Box<DatumConstructionRecord>),
    OffsetFace(Box<OffsetFaceRecord>),
    FeatureMirror(Box<FeatureMirrorRecord>),
    Primitive(Box<PrimitiveRecord>),
    Thread(Box<ThreadRecord>),
    SplitAlong(Box<SplitAlongRecord>),
    Mate(Box<MateRecord>),
    CoordinateSystem(Box<CoordinateSystemRecord>),
    MoveInFrame(Box<MoveInFrameRecord>),
    SketchOnFrame(Box<SketchOnFrameRecord>),
    ShapedSweep(Box<ShapedSweepRecord>),
    FrameOriginDatum(Box<FrameOriginRecord>),
    ScaleInFrame(Box<MoveInFrameRecord>),
    ImportInFrame(Box<MoveInFrameRecord>),
    ScaledImport(Box<ScaledImportRecord>),
    ShapedChamfer(Box<ShapedChamferRecord>),
    OffsetEnds(Box<OffsetEndsRecord>),
    HoleUpTo(Box<HoleUpToRecord>),
    SurfaceEnds(Box<SurfaceEndsRecord>),
    RevolveUpTo(Box<RevolveUpToRecord>),
    ExtrudeAlong(Box<ExtrudeAlongRecord>),
    CurvePattern(Box<CurvePatternRecord>),
    PointPattern(Box<PointPatternRecord>),
    SplitFace(Box<SplitFaceRecord>),
    SplitFaceAlong(Box<SplitFaceAlongRecord>),
    FaceAxisMate(Box<FaceAxisMateRecord>),
    AngleMate(Box<AngleMateRecord>),
    TangentMate(Box<TangentMateRecord>),
    PointMate(Box<PointMateRecord>),
    FaceMirror(Box<FaceMirrorRecord>),
    SplitSurface(Box<SplitSurfaceRecord>),
    SplitFaceSurface(Box<SplitFaceSurfaceRecord>),
    FaceOnRoundMate(Box<FaceOnRoundMateRecord>),
    Measurement(Box<MeasurementRecord>),
    SplitFaceWrapped(Box<SplitFaceWrappedRecord>),
    BlendGroups(Box<BlendGroupsRecord>),
    Sweep(Box<SweepRecord>),
    ReferenceImage(Box<ReferenceImageRecord>),
    Pipe(Box<PipeRecord>),
    SeparatePieces(Box<SeparatePiecesRecord>),
    Coil(Box<CoilRecord>),
    Rib(Box<RibRecord>),
    Loft(Box<LoftRecord>),
    DeleteFace(Box<DeleteFaceRecord>),
    Helix(Box<HelixRecord>),
    AlongHelix(Box<AlongHelixRecord>),
    HelixStart(Box<HelixStartRecord>),
    HelixPoint(Box<HelixPointRecord>),
    FlatSpiral(Box<FlatSpiralRecord>),
    HelixEnds(Box<HelixEndsRecord>),
    ChordFillet(Box<ChordFilletRecord>),
    HelixEndChange(Box<HelixEndChangeRecord>),
    HelixProgressive(Box<HelixProgressiveRecord>),
    HelixPitchTable(Box<HelixPitchTableRecord>),
    ShapedRib(Box<ShapedRibRecord>),
    SweepShape(Box<SweepShapeRecord>),
    SweepShapeLaw(Box<SweepShapeLawRecord>),
    LoftEnds(Box<LoftEndsRecord>),
    MoveFace(Box<MoveFaceRecord>),
    Draft(Box<DraftRecord>),
    Emboss(Box<EmbossRecord>),
    DraftedEmboss(Box<DraftedEmbossRecord>),
    ReplaceFace(Box<ReplaceFaceRecord>),
    MirrorNewBody(MirrorNewBodyRecord),
    MirrorSeveral(Box<MirrorSeveralRecord>),
    MoveSeveral(Box<MoveSeveralRecord>),
    PatternNewBodies(Box<PatternNewBodiesRecord>),
    EdgeCurvePattern(Box<EdgeCurvePatternRecord>),
    RevolveUpToNext(Box<RevolveUpToNextRecord>),
    RevolveUpToSurface(Box<RevolveUpToSurfaceRecord>),
    RevolveOffset(Box<RevolveOffsetRecord>),
    PitchedSpiral(Box<FlatSpiralRecord>),
    BodyEdgeRegions(Box<BodyEdgeRegionsRecord>),
    TurnedSketch(Box<TurnedSketchRecord>),
    PointMidway(Box<[PointReferenceRecord; 2]>),
    BodyEnds(Box<BodyEndsRecord>),
    RevolveUpToBody(Box<RevolveUpToBodyRecord>),
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct BodyEdgeRegionsRecord {
    pub feature: FeatureKindRecord,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct TurnedSketchRecord {
    pub feature: FeatureKindRecord,
    pub turn: FaceTurnRecord,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct FaceTurnRecord {
    pub cos: f64,
    pub sin: f64,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct HelixRecord {
    pub axis: Lenient<AxisReferenceRecord>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reversed: bool,
    pub diameter: String,
    pub length: CoilLengthRecord,
    pub taper: String,
    pub turning: CoilTurningRecord,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct ShapedRibRecord {
    pub feature: FeatureKindRecord,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ends: Option<RibEndsRecord>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RibEndsRecord {
    Straight,
    RoundArcs,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct HelixStartRecord {
    pub feature: FeatureKindRecord,
    pub start: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct HelixPointRecord {
    pub feature: FeatureKindRecord,
    pub point: Lenient<PointReferenceRecord>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct FlatSpiralRecord {
    pub feature: FeatureKindRecord,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct HelixEndsRecord {
    pub feature: FeatureKindRecord,
    pub turns: String,
    pub pitch: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct HelixEndChangeRecord {
    pub feature: FeatureKindRecord,
    pub turns: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct HelixProgressiveRecord {
    pub feature: FeatureKindRecord,
    pub pitch: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct HelixPitchTableRecord {
    pub feature: FeatureKindRecord,
    pub rows: Vec<PitchRowRecord>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct PitchRowRecord {
    pub turns: String,
    pub pitch: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct LoftEndsRecord {
    pub feature: FeatureKindRecord,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub closed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct SweepShapeRecord {
    pub feature: FeatureKindRecord,
    pub twist: String,
    pub scale: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct SweepShapeLawRecord {
    pub feature: FeatureKindRecord,
    pub rows: Vec<ShapeRowRecord>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct ShapeRowRecord {
    pub fraction: String,
    pub twist: String,
    pub scale: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct AlongHelixRecord {
    pub feature: FeatureKindRecord,
    pub helix: u64,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct LoftRecord {
    pub profiles: Vec<Lenient<LoftProfileRecord>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<Lenient<PointReferenceRecord>>,
    pub skin: LoftSkinRecord,
    pub operation: OperationRecord,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct LoftProfileRecord {
    pub sketch: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<Lenient<RegionReferenceRecord>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum LoftSkinRecord {
    Smooth,
    Ruled,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct RibRecord {
    pub sketch: u64,
    pub body: u64,
    pub thickness: String,
    pub side: RibSideRecord,
    pub direction: RibDirectionRecord,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reversed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RibSideRecord {
    OneSide,
    OtherSide,
    Symmetric,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RibDirectionRecord {
    Parallel,
    Square,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct CoilRecord {
    pub axis: Lenient<AxisReferenceRecord>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reversed: bool,
    pub diameter: String,
    pub length: CoilLengthRecord,
    pub shape: CoilShapeRecord,
    pub size: String,
    pub placement: CoilPlacementRecord,
    pub taper: String,
    pub turning: CoilTurningRecord,
    pub operation: OperationRecord,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CoilLengthRecord {
    TurnsAndPitch { turns: String, pitch: String },
    HeightAndTurns { height: String, turns: String },
    HeightAndPitch { height: String, pitch: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CoilShapeRecord {
    Round,
    Square,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CoilPlacementRecord {
    Inside,
    Centred,
    Outside,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CoilTurningRecord {
    CounterClockwise,
    Clockwise,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct PipeRecord {
    pub path: Lenient<SweepPathRecord>,
    pub shape: PipeShapeRecord,
    pub size: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wall: Option<String>,
    pub bend: String,
    pub operation: OperationRecord,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PipeShapeRecord {
    Round,
    Square,
    Triangle,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct SweepRecord {
    pub sketch: u64,
    pub regions: RegionsRecord,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region_references: RegionReferencesRecord,
    pub path: Lenient<SweepPathRecord>,
    pub orientation: SweepOrientationRecord,
    pub operation: OperationRecord,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SweepPathRecord {
    Unchosen,
    Curves {
        sketch: u64,
        curves: Vec<u64>,
    },
    Edges {
        body: u64,
        edges: Vec<Lenient<EdgeRecord>>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SweepOrientationRecord {
    Square,
    Parallel,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct BlendGroupsRecord {
    pub feature: FeatureKindRecord,
    pub groups: Vec<Lenient<EdgeGroupRecord>>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum EdgeGroupRecord {
    Face(FaceRecord),
    Body,
    Convex,
    Concave,
    MadeBy(u64),
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct SplitFaceWrappedRecord {
    pub feature: FeatureKindRecord,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct SplitSurfaceRecord {
    pub body: u64,
    pub face: Lenient<AttachmentRecord>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub flipped: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct SplitFaceSurfaceRecord {
    pub feature: FeatureKindRecord,
    pub face: Lenient<AttachmentRecord>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct FaceOnRoundMateRecord {
    pub body: u64,
    pub face: Lenient<FaceRecord>,
    pub round_body: u64,
    pub round: Lenient<FaceRecord>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub flipped: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum MeasuredQuantityRecord {
    Distance,
    Angle,
    Along,
    Length,
    Radius,
    Area,
    Sweep,
    Perimeter,
    Position,
    Volume,
    Mass,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum MeasuredItemRecord {
    Point(PointReferenceRecord),
    Axis(AxisReferenceRecord),
    Plane(PlaneReferenceRecord),
    Edge { body: u64, edge: Box<EdgeRecord> },
    Face { body: u64, face: FaceRecord },
    Sketch { sketch: u64, entity: u64 },
    Body { body: u64 },
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct MeasurementRecord {
    pub quantity: MeasuredQuantityRecord,
    pub items: Vec<Lenient<MeasuredItemRecord>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parameter: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct CurvePatternRecord {
    pub body: u64,
    pub sketch: u64,
    pub count: String,
    pub spacing: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub distance: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub follow: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reversed: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<[u32; 2]>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct EdgeCurvePatternRecord {
    pub body: u64,
    pub path_body: u64,
    pub edges: Vec<Lenient<EdgeRecord>>,
    pub count: String,
    pub spacing: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub distance: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub follow: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reversed: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<[u32; 2]>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct PointPatternRecord {
    pub body: u64,
    pub sketch: u64,
    pub base: Lenient<PointReferenceRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<[u32; 2]>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct SplitFaceRecord {
    pub body: u64,
    pub faces: Vec<Lenient<FaceRecord>>,
    pub along: SplitFaceToolRecord,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct SplitFaceAlongRecord {
    pub feature: FeatureKindRecord,
    pub direction: Lenient<AxisReferenceRecord>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SplitFaceToolRecord {
    Unchosen,
    Plane(Lenient<PlaneReferenceRecord>),
    Body(u64),
    Sketch(u64),
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct ChordFilletRecord {
    pub feature: FeatureKindRecord,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct ShapedChamferRecord {
    pub feature: FeatureKindRecord,
    pub form: ChamferFormRecord,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub flipped: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ChamferFormRecord {
    TwoDistances { second: String },
    DistanceAngle { angle: String },
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct MateRecord {
    pub body: u64,
    pub pair: MatePairRecord,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub flipped: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum MatePairRecord {
    Faces(Box<FaceMateRecord>),
    Axes(Box<AxisMateRecord>),
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct FaceMateRecord {
    pub face: Lenient<FaceRecord>,
    pub target: Lenient<PlaneReferenceRecord>,
    pub distance: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct AxisMateRecord {
    pub axis: Lenient<AxisReferenceRecord>,
    pub target: Lenient<AxisReferenceRecord>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct FaceAxisMateRecord {
    pub body: u64,
    pub faces: FaceMateRecord,
    pub axes: AxisMateRecord,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub flipped: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct FacePairRecord {
    pub face: Lenient<FaceRecord>,
    pub target: Lenient<PlaneReferenceRecord>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AngleSidesRecord {
    Faces(Box<FacePairRecord>),
    Axes(Box<AxisMateRecord>),
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct AngleMateRecord {
    pub body: u64,
    pub sides: AngleSidesRecord,
    pub angle: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct TangentMateRecord {
    pub body: u64,
    pub sides: FacePairRecord,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub flipped: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PointTargetRecord {
    Point(Lenient<PointReferenceRecord>),
    Plane(Lenient<PlaneReferenceRecord>),
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct PointMateRecord {
    pub body: u64,
    pub point: Lenient<PointReferenceRecord>,
    pub target: PointTargetRecord,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct CoordinateSystemRecord {
    pub origin: Lenient<PointReferenceRecord>,
    pub x_axis: Lenient<AxisReferenceRecord>,
    pub plane: Lenient<PlaneReferenceRecord>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reverse_x: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reverse_z: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct MoveInFrameRecord {
    pub feature: FeatureKindRecord,
    pub frame: u64,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct ScaledImportRecord {
    pub feature: FeatureKindRecord,
    pub scale: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct FrameOriginRecord {
    pub feature: FeatureKindRecord,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct SketchOnFrameRecord {
    pub feature: FeatureKindRecord,
    pub frame: FramePlaneRecord,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct FramePlaneRecord {
    pub frame: u64,
    pub plane: PrincipalPlaneRecord,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct ThreadRecord {
    pub body: u64,
    pub face: FaceRecord,
    pub standard: String,
    pub size: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub class: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub left_handed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reversed: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub modelled: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct FeatureMirrorRecord {
    pub feature: FeatureKindRecord,
    pub mirrored: Vec<u64>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct FaceMirrorRecord {
    pub feature: FeatureKindRecord,
    pub faces: Vec<Lenient<FaceRecord>>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PrimitiveShapeRecord {
    Box {
        length: String,
        width: String,
        height: String,
    },
    Cylinder {
        diameter: String,
        height: String,
    },
    Sphere {
        diameter: String,
    },
    Torus {
        diameter: String,
        tube: String,
    },
    Cone {
        bottom: String,
        top: String,
        height: String,
    },
    Wedge {
        length: String,
        width: String,
        height: String,
        top: String,
    },
    Prism {
        sides: String,
        diameter: String,
        height: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PrimitiveAnchorRecord {
    Corner,
    BaseCentre,
    Centre,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct PrimitiveRecord {
    pub shape: PrimitiveShapeRecord,
    pub plane: Lenient<PlaneReferenceRecord>,
    pub at: [String; 2],
    pub anchor: PrimitiveAnchorRecord,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reversed: bool,
    pub operation: OperationRecord,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct OffsetFaceRecord {
    pub body: u64,
    pub distance: String,
    pub faces: Vec<Lenient<FaceRecord>>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tangent: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct DeleteFaceRecord {
    pub body: u64,
    pub faces: Vec<Lenient<FaceRecord>>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct DraftRecord {
    pub body: u64,
    pub faces: Vec<Lenient<FaceRecord>>,
    pub neutral: Lenient<PlaneReferenceRecord>,
    pub angle: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub flipped: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tangent: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beyond: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub own: Vec<Lenient<FaceAngleRecord>>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct ReplaceFaceRecord {
    pub body: u64,
    pub faces: Vec<Lenient<FaceRecord>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<Lenient<PlaneReferenceRecord>>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct FaceAngleRecord {
    pub face: FaceRecord,
    pub angle: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct EmbossRecord {
    pub body: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sketch: Option<u64>,
    pub depth: String,
    pub faces: Vec<Lenient<FaceRecord>>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub recessed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub regions: Option<RegionsRecord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region_references: RegionReferencesRecord,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct DraftedEmbossRecord {
    pub emboss: EmbossRecord,
    pub draft: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct MoveFaceRecord {
    pub body: u64,
    pub faces: Vec<Lenient<FaceRecord>>,
    pub distance: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<Lenient<AxisReferenceRecord>>,
    pub angle: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axis: Option<Lenient<AxisReferenceRecord>>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct DrillPointHoleRecord {
    pub feature: FeatureKindRecord,
    pub angle: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct CombineToolsRecord {
    pub feature: FeatureKindRecord,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub more_tools: Vec<u64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep_tool: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct MoveAboutAxisRecord {
    pub feature: FeatureKindRecord,
    pub axis: AxisReferenceRecord,
    pub angle: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct MoveAboutCentreRecord {
    pub feature: FeatureKindRecord,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct FeaturePatternRecord {
    pub feature: FeatureKindRecord,
    pub repeated: Vec<u64>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct SteppedHoleRecord {
    pub feature: FeatureKindRecord,
    pub steps: Vec<HoleStepRecord>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct HoleStepRecord {
    pub diameter: String,
    pub depth: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct PatternNewBodiesRecord {
    pub feature: FeatureKindRecord,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct MirrorSeveralRecord {
    pub feature: FeatureKindRecord,
    pub bodies: Vec<u64>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct MoveSeveralRecord {
    pub feature: FeatureKindRecord,
    pub bodies: Vec<u64>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct CutSeveralRecord {
    pub feature: FeatureKindRecord,
    pub bodies: Vec<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AxisSideRecord {
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum WallSideRecord {
    Inside,
    Outside,
    Centred,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct WallRecord {
    pub thickness: String,
    pub side: WallSideRecord,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct ShapedSweepRecord {
    pub feature: FeatureKindRecord,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taper: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wall: Option<Lenient<WallRecord>>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct ExtrudeAlongRecord {
    pub feature: FeatureKindRecord,
    pub direction: Lenient<AxisReferenceRecord>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct RevolveUpToRecord {
    pub feature: FeatureKindRecord,
    pub target: Lenient<PlaneReferenceRecord>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reversed: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct RevolveUpToNextRecord {
    pub feature: FeatureKindRecord,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reversed: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct RevolveUpToSurfaceRecord {
    pub feature: FeatureKindRecord,
    pub face: Lenient<AttachmentRecord>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reversed: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct RevolveUpToBodyRecord {
    pub feature: FeatureKindRecord,
    pub body: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reversed: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct RevolveOffsetRecord {
    pub feature: FeatureKindRecord,
    pub offset: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct SurfaceEndsRecord {
    pub feature: FeatureKindRecord,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forward: Option<Lenient<AttachmentRecord>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backward: Option<Lenient<AttachmentRecord>>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct BodyEndsRecord {
    pub feature: FeatureKindRecord,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forward: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backward: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct OffsetEndsRecord {
    pub feature: FeatureKindRecord,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forward: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backward: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum HoleEndRecord {
    UpToNext,
    UpToFace(PlaneReferenceRecord),
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct HoleUpToRecord {
    pub feature: FeatureKindRecord,
    pub end: Lenient<HoleEndRecord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct RevolveOneSideRecord {
    pub feature: FeatureKindRecord,
    pub side: AxisSideRecord,
}

pub(crate) const FEATURE_FIELDS: [&str; 5] = [
    "hidden",
    "appearance",
    "group",
    "piece_looks",
    "piece_stand_ins",
];

pub(crate) const FEATURE_KINDS: [&str; 99] = [
    "sketch",
    "extrude",
    "extrude_to",
    "extrude_from",
    "revolve",
    "revolve_two_angles",
    "revolve_from",
    "fillet",
    "chamfer",
    "shell",
    "combine",
    "move",
    "copy",
    "mirror",
    "split",
    "scale",
    "hole",
    "hole_by_circles",
    "linear_pattern",
    "circular_pattern",
    "pattern",
    "plane",
    "axis",
    "point",
    "remove",
    "plane_through",
    "axis_through",
    "import",
    "cut_several",
    "placed_import",
    "hole_scaled_by_circles",
    "revolve_one_side",
    "stepped_hole",
    "feature_pattern",
    "move_about_centre",
    "move_about_axis",
    "combine_tools",
    "drill_point_hole",
    "plane_construction",
    "point_construction",
    "offset_face",
    "feature_mirror",
    "primitive",
    "thread",
    "split_along",
    "mate",
    "coordinate_system",
    "move_in_frame",
    "sketch_on_frame",
    "datum_construction",
    "shaped_sweep",
    "frame_origin_datum",
    "scale_in_frame",
    "import_in_frame",
    "scaled_import",
    "shaped_chamfer",
    "offset_ends",
    "hole_up_to",
    "surface_ends",
    "revolve_up_to",
    "extrude_along",
    "curve_pattern",
    "point_pattern",
    "split_face",
    "face_axis_mate",
    "angle_mate",
    "tangent_mate",
    "point_mate",
    "split_face_along",
    "face_mirror",
    "split_surface",
    "split_face_surface",
    "face_on_round_mate",
    "measurement",
    "split_face_wrapped",
    "blend_groups",
    "sweep",
    "separate_pieces",
    "reference_image",
    "delete_face",
    "helix",
    "along_helix",
    "helix_start",
    "helix_point",
    "flat_spiral",
    "shaped_rib",
    "sweep_shape",
    "loft_ends",
    "move_face",
    "draft",
    "emboss",
    "drafted_emboss",
    "replace_face",
    "mirror_new_body",
    "pitched_spiral",
    "body_edge_regions",
    "turned_sketch",
    "body_ends",
    "revolve_up_to_body",
];

#[derive(Clone, Debug)]
pub(crate) enum StepField {
    Read(String),
    Kept(StepText),
}

impl StepField {
    pub(crate) fn text(&self) -> Option<Cow<'_, str>> {
        match self {
            Self::Read(text) => Some(Cow::Borrowed(text)),
            Self::Kept(step) => step.text().ok(),
        }
    }

    fn kept(&self) -> StepText {
        match self {
            Self::Read(text) => StepText::new(text),
            Self::Kept(step) => step.clone(),
        }
    }
}

impl From<String> for StepField {
    fn from(text: String) -> Self {
        Self::Read(text)
    }
}

impl From<&str> for StepField {
    fn from(text: &str) -> Self {
        Self::Read(text.to_owned())
    }
}

impl PartialEq for StepField {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Kept(step), Self::Kept(other)) => step == other,
            _ => self
                .text()
                .is_some_and(|text| other.text().as_ref() == Some(&text)),
        }
    }
}

impl Serialize for StepField {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Read(text) => serializer.serialize_str(text),
            Self::Kept(step) => match step.text() {
                Ok(text) => serializer.serialize_str(&text),
                Err(error) => Err(serde::ser::Error::custom(error)),
            },
        }
    }
}

impl<'de> Deserialize<'de> for StepField {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(Self::Read)
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct ImportRecord {
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub step: StepField,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct PlacedImportRecord {
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<StepField>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shares: Option<String>,
    pub offset: [String; 3],
    pub turn: [String; 3],
}

type ReadSolid = Result<Option<Arc<Solid>>, ReadError>;

#[derive(Debug, Default)]
pub(crate) struct ImportTexts {
    texts: BTreeMap<String, StepText>,
    solids: BTreeMap<String, Arc<Solid>>,
    read_ahead: BTreeMap<String, ReadSolid>,
    pub pictures: Pictures,
}

impl ImportTexts {
    pub fn with_pictures(pictures: Pictures) -> Self {
        Self {
            pictures,
            ..Self::default()
        }
    }

    pub fn reading_ahead(records: &[FeatureRecord]) -> Self {
        let mut texts: BTreeMap<String, (blake3::Hash, Cow<'_, str>)> = BTreeMap::new();

        for field in records
            .iter()
            .filter_map(|record| stored_step(&record.kind))
        {
            let Some(plain) = field.text() else {
                continue;
            };
            let hash = blake3::hash(plain.as_bytes());

            texts
                .entry(hash.to_hex().to_string())
                .or_insert((hash, plain));
        }

        let texts: Vec<(String, (blake3::Hash, Cow<'_, str>))> = texts.into_iter().collect();
        let read = in_parallel(&texts, |(_, (hash, plain))| {
            crate::step_cache::first_solid_hashed(plain, *hash)
        });

        persist_checked();
        Self {
            read_ahead: texts
                .into_iter()
                .map(|(digest, _)| digest)
                .zip(read)
                .collect(),
            ..Self::default()
        }
    }
}

fn stored_step(record: &FeatureKindRecord) -> Option<&StepField> {
    match record {
        FeatureKindRecord::Import(import) => Some(&import.step),
        FeatureKindRecord::PlacedImport(placed) => placed.step.as_ref(),
        FeatureKindRecord::ScaledImport(scaled) => stored_step(&scaled.feature),
        FeatureKindRecord::ImportInFrame(framed) => stored_step(&framed.feature),
        FeatureKindRecord::SeparatePieces(separate) => stored_step(&separate.feature),
        _ => None,
    }
}

struct StoredShape<'a> {
    source: &'a str,
    path: Option<&'a String>,
    step: Option<&'a StepField>,
    shares: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PrincipalPlaneRecord {
    Xy,
    Xz,
    Yz,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PrincipalAxisRecord {
    X,
    Y,
    Z,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PrincipalGeometryRecord {
    Origin,
    Axis(PrincipalAxisRecord),
    Plane(PrincipalPlaneRecord),
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub(crate) struct PrincipalRecord {
    pub hidden: Vec<PrincipalGeometryRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shown: Vec<PrincipalGeometryRecord>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PlaneReferenceRecord {
    Principal(PrincipalPlaneRecord),
    Datum(u64),
    Face(AttachmentRecord),
    Frame(FramePlaneRecord),
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AxisReferenceRecord {
    Principal(PrincipalAxisRecord),
    Datum(u64),
    Edge {
        body: u64,
        edge: EdgeRecord,
    },
    Face {
        body: u64,
        face: FaceRecord,
    },
    SketchLine {
        sketch: u64,
        entity: u64,
    },
    Frame {
        frame: u64,
        axis: PrincipalAxisRecord,
    },
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct RotationRecord {
    pub axis: AxisReferenceRecord,
    pub angle: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct DatumPlaneRecord {
    pub base: PlaneReferenceRecord,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation: Option<RotationRecord>,
    pub offset: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum DatumAxisRecord {
    Along(AxisReferenceRecord),
    Intersection([PlaneReferenceRecord; 2]),
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PointReferenceRecord {
    Origin,
    Datum(u64),
    Vertex { body: u64, vertex: String },
    Centre { body: u64, edge: Box<EdgeRecord> },
    SurfaceCentre { body: u64, face: FaceRecord },
    Sketch { sketch: u64, entity: u64 },
    Frame(u64),
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct DatumPointRecord {
    pub base: PointReferenceRecord,
    pub offset: [String; 3],
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PlaneThroughRecord {
    Points([PointReferenceRecord; 3]),
    Midway([PlaneReferenceRecord; 2]),
    AxisAndPoint {
        axis: AxisReferenceRecord,
        point: PointReferenceRecord,
    },
    NormalTo {
        axis: AxisReferenceRecord,
        point: PointReferenceRecord,
    },
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct CurveStationRecord {
    pub body: u64,
    pub edge: EdgeRecord,
    pub distance: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PlaneConstructionRecord {
    Tangent {
        body: u64,
        face: FaceRecord,
        toward: PointReferenceRecord,
    },
    SquareToCurve(CurveStationRecord),
    Lines(Box<[AxisReferenceRecord; 2]>),
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct FaceTangentRecord {
    pub body: u64,
    pub face: FaceRecord,
    pub toward: PointReferenceRecord,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum DatumConstructionRecord {
    TangentAt(FaceTangentRecord),
    SquareToFace(FaceTangentRecord),
    EdgeMiddle { body: u64, edge: EdgeRecord },
    FaceCentre { body: u64, face: FaceRecord },
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PointConstructionRecord {
    LinesCross([AxisReferenceRecord; 2]),
    AxisAndPlane {
        axis: AxisReferenceRecord,
        plane: PlaneReferenceRecord,
    },
    ThreePlanes([PlaneReferenceRecord; 3]),
    Along(CurveStationRecord),
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AxisThroughRecord {
    Points([PointReferenceRecord; 2]),
    NormalTo {
        plane: PlaneReferenceRecord,
        point: PointReferenceRecord,
    },
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(untagged)]
pub(crate) enum RevolveAxisRecord {
    Sketch(u64),
    Model(Box<AxisReferenceRecord>),
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct ShellRecord {
    pub body: u64,
    pub thickness: String,
    pub open: Vec<Lenient<FaceRecord>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side: Option<ShellSideRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub faces: Vec<Lenient<FaceThicknessRecord>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ShellSideRecord {
    Inside,
    Outside,
    BothSides,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct FaceThicknessRecord {
    pub face: FaceRecord,
    pub thickness: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CombineOperationRecord {
    Join,
    Cut,
    Intersect,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum HoleDepthRecord {
    ThroughAll,
    Blind(String),
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum HoleStyleRecord {
    Plain,
    Counterbore { diameter: String, depth: String },
    Countersink { diameter: String, angle: String },
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct HoleRecord {
    pub sketch: u64,
    pub body: u64,
    pub diameter: String,
    pub depth: HoleDepthRecord,
    pub style: HoleStyleRecord,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reversed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot: Option<SlotRecord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standard: Option<HoleStandardRecord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<TappedThreadRecord>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct TappedThreadRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub left_handed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub modelled: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct SlotRecord {
    pub length: String,
    pub angle: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct HoleStandardRecord {
    pub size: String,
    pub fit: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct MoveRecord {
    pub body: u64,
    pub offset: [String; 3],
    pub turn: [String; 3],
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct MirrorRecord {
    pub body: u64,
    pub plane: Lenient<PlaneReferenceRecord>,
    pub keep_original: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct MirrorNewBodyRecord {
    pub body: u64,
    pub plane: Lenient<PlaneReferenceRecord>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct SplitRecord {
    pub body: u64,
    pub plane: Lenient<PlaneReferenceRecord>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub flipped: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct SplitAlongRecord {
    pub body: u64,
    pub along: SplitToolRecord,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub flipped: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SplitToolRecord {
    Unchosen,
    Body(u64),
    Sketch(u64),
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct ScaleRecord {
    pub body: u64,
    pub factor: String,
    pub center: [String; 3],
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct RemoveRecord {
    pub body: u64,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct CombineRecord {
    pub body: u64,
    pub tool: u64,
    pub operation: CombineOperationRecord,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct DirectionRecord {
    pub axis: AxisReferenceRecord,
    pub count: String,
    pub spacing: String,
    pub reversed: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub total: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct LinearPatternRecord {
    pub body: u64,
    pub first: DirectionRecord,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second: Option<DirectionRecord>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PatternShapeRecord {
    Linear(Box<LinearPatternRecord>),
    Circular(Box<CircularPatternRecord>),
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct PatternRecord {
    pub shape: PatternShapeRecord,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<[u32; 2]>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct CircularPatternRecord {
    pub body: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axis: Option<AxisReferenceRecord>,
    pub count: String,
    pub angle: String,
    pub reversed: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct FaceRecord {
    pub face: String,
    pub origin: Option<FaceOriginRecord>,
    pub neighbours: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy: Option<CopyRecord>,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct CopyRecord {
    pub pattern: u64,
    pub index: [u32; 2],
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct BlendRecord {
    pub body: u64,
    pub size: String,
    pub edges: Vec<Lenient<EdgeRecord>>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct EdgeRecord {
    pub name: String,
    pub faces: [String; 2],
    pub ends: [String; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origins: Option<[Option<FaceOriginRecord>; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copies: Option<[Option<CopyRecord>; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rank: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RegionsRecord {
    All,
    Chosen(Vec<String>),
}

type RegionReferencesRecord = Option<Vec<Lenient<RegionReferenceRecord>>>;

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct RegionReferenceRecord {
    pub boundary: Vec<BoundaryPieceRecord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<[f64; 2]>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct BoundaryPieceRecord {
    pub entity: u64,
    pub side: SideRecord,
    pub piece: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SideRecord {
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum OperationRecord {
    NewBody,
    Add(u64),
    Remove(u64),
    Intersect(u64),
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ExtrudeExtentRecord {
    OneSide { distance: String, reversed: bool },
    Symmetric { distance: String },
    TwoSides { forward: String, backward: String },
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RevolveExtentRecord {
    Full,
    OneSide { angle: String, reversed: bool },
    Symmetric { angle: String },
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct ExtrudeRecord {
    pub sketch: u64,
    pub regions: RegionsRecord,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region_references: RegionReferencesRecord,
    pub extent: ExtrudeExtentRecord,
    pub operation: OperationRecord,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ExtrudeEndRecord {
    Distance(String),
    ThroughAll,
    UpToNext,
    UpToFace(PlaneReferenceRecord),
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ExtrudeEndsRecord {
    OneSide {
        end: Lenient<ExtrudeEndRecord>,
        reversed: bool,
    },
    TwoSides {
        forward: Lenient<ExtrudeEndRecord>,
        backward: Lenient<ExtrudeEndRecord>,
    },
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct ExtrudeToRecord {
    pub sketch: u64,
    pub regions: RegionsRecord,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region_references: RegionReferencesRecord,
    pub extent: ExtrudeEndsRecord,
    pub operation: OperationRecord,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SolidStartRecord {
    Distance(String),
    Plane(PlaneReferenceRecord),
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ExtrudeFromExtentRecord {
    Symmetric {
        distance: String,
    },
    OneSide {
        end: Lenient<ExtrudeEndRecord>,
        reversed: bool,
    },
    TwoSides {
        forward: Lenient<ExtrudeEndRecord>,
        backward: Lenient<ExtrudeEndRecord>,
    },
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct ExtrudeFromRecord {
    pub sketch: u64,
    pub regions: RegionsRecord,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region_references: RegionReferencesRecord,
    pub extent: ExtrudeFromExtentRecord,
    pub operation: OperationRecord,
    pub start: Lenient<SolidStartRecord>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RevolveFromExtentRecord {
    Full,
    OneSide { angle: String, reversed: bool },
    Symmetric { angle: String },
    TwoSides { forward: String, backward: String },
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct RevolveFromRecord {
    pub sketch: u64,
    pub regions: RegionsRecord,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region_references: RegionReferencesRecord,
    pub axis: RevolveAxisRecord,
    pub extent: RevolveFromExtentRecord,
    pub operation: OperationRecord,
    pub start: Lenient<SolidStartRecord>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct RevolveTwoAnglesRecord {
    pub sketch: u64,
    pub regions: RegionsRecord,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region_references: RegionReferencesRecord,
    pub axis: RevolveAxisRecord,
    pub forward: String,
    pub backward: String,
    pub operation: OperationRecord,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct RevolveRecord {
    pub sketch: u64,
    pub regions: RegionsRecord,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region_references: RegionReferencesRecord,
    pub axis: RevolveAxisRecord,
    pub extent: RevolveExtentRecord,
    pub operation: OperationRecord,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct SketchRecord {
    pub plane: PlaneRecord,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attachment: Option<Lenient<AttachmentRecord>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub datum: Option<u64>,
    pub entities: Vec<Lenient<EntityRecord>>,
    pub constraints: Vec<Lenient<ConstraintRecord>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub projections: Vec<Lenient<ProjectionRecord>>,
    pub next_id: u64,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct ProjectionRecord {
    pub entity: u64,
    pub source: ProjectionSourceRecord,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ProjectionSourceRecord {
    Edge {
        body: u64,
        edge: EdgeRecord,
    },
    Vertex {
        body: u64,
        vertex: String,
    },
    SketchEntity {
        sketch: u64,
        entity: u64,
    },
    Section {
        body: u64,
        edge: EdgeRecord,
    },
    DatumPlane {
        datum: u64,
        reach: f64,
    },
    FramePlane {
        frame: u64,
        plane: PrincipalPlaneRecord,
        reach: f64,
    },
    PrincipalPlane {
        plane: PrincipalPlaneRecord,
        reach: f64,
    },
    DatumAxis {
        datum: u64,
        reach: f64,
    },
    FrameAxis {
        frame: u64,
        axis: PrincipalAxisRecord,
        reach: f64,
    },
    PrincipalAxis {
        axis: PrincipalAxisRecord,
        reach: f64,
    },
    DatumPoint {
        datum: u64,
    },
    Origin,
    BodyOutline {
        body: u64,
        origin: OutlineOriginRecord,
        occurrence: u32,
        of: u32,
    },
    Midway(Box<[BodyPointRecord; 2]>),
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum BodyPointRecord {
    Corner { body: u64, vertex: String },
    Centre { body: u64, edge: EdgeRecord },
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum OutlineOriginRecord {
    Edge(EdgeRecord),
    Silhouette(FaceRecord),
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct AttachmentRecord {
    pub body: u64,
    pub face: String,
    pub origin: Option<FaceOriginRecord>,
    pub neighbours: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy: Option<CopyRecord>,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum FaceOriginRecord {
    Side { feature: u64, entity: u64 },
    StartCap { feature: u64 },
    EndCap { feature: u64 },
    Fillet { feature: u64 },
    Chamfer { feature: u64 },
    Shell { feature: u64 },
    Imported { feature: u64, face: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct PlaneRecord {
    pub origin: [f64; 3],
    pub normal: [f64; 3],
    pub x_axis: [f64; 3],
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct EntityRecord {
    pub id: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub construction: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub split_from: Option<u64>,
    #[serde(flatten)]
    pub kind: EntityKindRecord,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum EntityKindRecord {
    Point([f64; 2]),
    Line {
        start: u64,
        end: u64,
    },
    Circle {
        center: u64,
        radius: f64,
    },
    Arc {
        center: u64,
        start: u64,
        end: u64,
    },
    Spline {
        control_points: Vec<u64>,
    },
    ClosedSpline {
        control_points: Vec<u64>,
    },
    FitSpline {
        fit_points: Vec<u64>,
    },
    ClosedFitSpline {
        fit_points: Vec<u64>,
    },
    CentripetalFitSpline {
        fit_points: Vec<u64>,
    },
    ClosedCentripetalFitSpline {
        fit_points: Vec<u64>,
    },
    Conic {
        start: u64,
        apex: u64,
        end: u64,
        rho: f64,
    },
    SplinePiece {
        control_points: Vec<u64>,
        lead: f64,
        trail: f64,
    },
    SplineKnots {
        control_points: Vec<u64>,
        spans: Vec<f64>,
    },
    ClosedSplineKnots {
        control_points: Vec<u64>,
        spans: Vec<f64>,
    },
    SplineDegree {
        control_points: Vec<u64>,
        degree: u64,
        spans: Vec<f64>,
    },
    ClosedSplineDegree {
        control_points: Vec<u64>,
        degree: u64,
        spans: Vec<f64>,
    },
    Ellipse {
        center: u64,
        major: u64,
        minor_radius: f64,
    },
    EllipticalArc {
        center: u64,
        major: u64,
        minor_radius: f64,
        start: u64,
        end: u64,
    },
    Text(TextRecord),
    Gear(GearRecord),
    MeshedGear(MeshedGearRecord),
    Sprocket(SprocketRecord),
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct MeshedGearRecord {
    pub centre: u64,
    pub driver: u64,
    pub teeth: String,
    pub bore: String,
    pub direction: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct SprocketRecord {
    pub centre: u64,
    pub chain: String,
    pub teeth: String,
    pub bore: String,
    pub turn: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct GearRecord {
    pub centre: u64,
    pub module: String,
    pub teeth: String,
    pub pressure_angle: String,
    pub profile_shift: String,
    pub root_fillet: String,
    pub bore: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backlash: Option<String>,
    pub turn: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct TextRecord {
    pub anchor: u64,
    pub content: String,
    pub height: String,
    pub angle: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bold: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub italic: bool,
    #[serde(default, skip_serializing_if = "TextAlignRecord::is_left")]
    pub align: TextAlignRecord,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum TextAlignRecord {
    #[default]
    Left,
    Centre,
    Right,
}

impl TextAlignRecord {
    fn is_left(&self) -> bool {
        *self == Self::Left
    }
}

impl From<TextAlign> for TextAlignRecord {
    fn from(align: TextAlign) -> Self {
        match align {
            TextAlign::Left => Self::Left,
            TextAlign::Centre => Self::Centre,
            TextAlign::Right => Self::Right,
        }
    }
}

impl From<TextAlignRecord> for TextAlign {
    fn from(align: TextAlignRecord) -> Self {
        match align {
            TextAlignRecord::Left => Self::Left,
            TextAlignRecord::Centre => Self::Centre,
            TextAlignRecord::Right => Self::Right,
        }
    }
}

const DEFAULT_THREAD_DIAMETER: f64 = 8.0;
const DEFAULT_TEXT_HEIGHT: f64 = 5.0;
const DEFAULT_GEAR_MODULE: f64 = 2.0;
const DEFAULT_GEAR_TEETH: f64 = 20.0;
const DEFAULT_SPROCKET_TEETH: f64 = 17.0;
const DEFAULT_PRESSURE_ANGLE: f64 = 20.0;

const ENTITY_KINDS: [&str; 22] = [
    "point",
    "line",
    "circle",
    "arc",
    "spline",
    "closed_spline",
    "fit_spline",
    "closed_fit_spline",
    "centripetal_fit_spline",
    "closed_centripetal_fit_spline",
    "conic",
    "spline_piece",
    "spline_knots",
    "closed_spline_knots",
    "spline_degree",
    "closed_spline_degree",
    "ellipse",
    "elliptical_arc",
    "text",
    "gear",
    "meshed_gear",
    "sprocket",
];

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct ConstraintRecord {
    pub id: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub inactive: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<[f64; 2]>,
    #[serde(flatten)]
    pub kind: ConstraintKindRecord,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ConstraintKindRecord {
    Coincident([u64; 2]),
    Horizontal(u64),
    Vertical(u64),
    Parallel([u64; 2]),
    Perpendicular([u64; 2]),
    Tangent([u64; 2]),
    Equal([u64; 2]),
    Distance {
        from: u64,
        to: u64,
        value: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        diameter: bool,
    },
    Angle {
        from: u64,
        to: u64,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        reversed: bool,
        value: String,
    },
    Radius {
        entity: u64,
        value: String,
    },
    HorizontalPoints([u64; 2]),
    VerticalPoints([u64; 2]),
    Midpoint {
        point: u64,
        line: u64,
    },
    Concentric([u64; 2]),
    Collinear([u64; 2]),
    Symmetric {
        first: u64,
        second: u64,
        about: u64,
    },
    Fix {
        point: u64,
        at: [f64; 2],
    },
    HorizontalDistance {
        from: u64,
        to: u64,
        value: String,
    },
    VerticalDistance {
        from: u64,
        to: u64,
        value: String,
    },
    Diameter {
        entity: u64,
        value: String,
    },
    ArcLength {
        arc: u64,
        value: String,
    },
    Sweep {
        arc: u64,
        value: String,
    },
    Curvature([u64; 2]),
    MajorRadius {
        ellipse: u64,
        value: String,
    },
    MinorRadius {
        ellipse: u64,
        value: String,
    },
    Rho {
        conic: u64,
        value: String,
    },
    OnMinorAxis {
        point: u64,
        ellipse: u64,
    },
    HorizontalThrough {
        point: u64,
        through: TargetRecord,
    },
    VerticalThrough {
        point: u64,
        through: TargetRecord,
    },
    OnDirection {
        point: u64,
        through: TargetRecord,
        line: u64,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        square: bool,
    },
    Centroid {
        point: u64,
        corners: Vec<u64>,
    },
    SplineHandle {
        spline: u64,
        line: u64,
    },
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum TargetRecord {
    Point(u64),
    Middle(u64),
    Crossing([u64; 2]),
    Centroid(Vec<u64>),
    Quadrant { curve: u64, side: QuadrantRecord },
    EllipseEnd { ellipse: u64, end: EllipseEndRecord },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum QuadrantRecord {
    Right,
    Top,
    Left,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum EllipseEndRecord {
    Major,
    FarMajor,
    Minor,
    FarMinor,
}

impl TargetRecord {
    fn of(target: &SketchTarget) -> Self {
        match target {
            SketchTarget::Point(point) => Self::Point(point.raw()),
            SketchTarget::Middle(curve) => Self::Middle(curve.raw()),
            SketchTarget::Crossing(first, second) => Self::Crossing([first.raw(), second.raw()]),

            SketchTarget::Centroid(corners) => {
                Self::Centroid(corners.iter().map(|corner| corner.raw()).collect())
            }

            SketchTarget::Quadrant { curve, side } => Self::Quadrant {
                curve: curve.raw(),
                side: match side {
                    Quadrant::Right => QuadrantRecord::Right,
                    Quadrant::Top => QuadrantRecord::Top,
                    Quadrant::Left => QuadrantRecord::Left,
                    Quadrant::Bottom => QuadrantRecord::Bottom,
                },
            },
            SketchTarget::EllipseEnd { ellipse, end } => Self::EllipseEnd {
                ellipse: ellipse.raw(),
                end: match end {
                    EllipseEnd::Major => EllipseEndRecord::Major,
                    EllipseEnd::FarMajor => EllipseEndRecord::FarMajor,
                    EllipseEnd::Minor => EllipseEndRecord::Minor,
                    EllipseEnd::FarMinor => EllipseEndRecord::FarMinor,
                },
            },
        }
    }

    fn target(&self) -> SketchTarget {
        let entity = EntityId::from_raw;
        match self {
            Self::Point(point) => SketchTarget::Point(entity(*point)),
            Self::Middle(curve) => SketchTarget::Middle(entity(*curve)),

            Self::Crossing([first, second]) => {
                SketchTarget::Crossing(entity(*first), entity(*second))
            }

            Self::Centroid(corners) => {
                SketchTarget::Centroid(corners.iter().map(|corner| entity(*corner)).collect())
            }

            Self::Quadrant { curve, side } => SketchTarget::Quadrant {
                curve: entity(*curve),
                side: match side {
                    QuadrantRecord::Right => Quadrant::Right,
                    QuadrantRecord::Top => Quadrant::Top,
                    QuadrantRecord::Left => Quadrant::Left,
                    QuadrantRecord::Bottom => Quadrant::Bottom,
                },
            },
            Self::EllipseEnd { ellipse, end } => SketchTarget::EllipseEnd {
                ellipse: entity(*ellipse),
                end: match end {
                    EllipseEndRecord::Major => EllipseEnd::Major,
                    EllipseEndRecord::FarMajor => EllipseEnd::FarMajor,
                    EllipseEndRecord::Minor => EllipseEnd::Minor,
                    EllipseEndRecord::FarMinor => EllipseEnd::FarMinor,
                },
            },
        }
    }
}

const CONSTRAINT_KINDS: [&str; 32] = [
    "coincident",
    "horizontal",
    "vertical",
    "parallel",
    "perpendicular",
    "tangent",
    "equal",
    "distance",
    "angle",
    "radius",
    "horizontal_points",
    "vertical_points",
    "midpoint",
    "concentric",
    "collinear",
    "symmetric",
    "fix",
    "horizontal_distance",
    "vertical_distance",
    "diameter",
    "arc_length",
    "sweep",
    "curvature",
    "major_radius",
    "minor_radius",
    "rho",
    "on_minor_axis",
    "horizontal_through",
    "vertical_through",
    "on_direction",
    "centroid",
    "spline_handle",
];

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct NextIdsRecord {
    pub parameter: u64,
    pub feature: u64,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct TransactionRecord {
    pub label: String,
    pub edits: Vec<EditRecord>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum EditRecord {
    InsertParameter {
        index: usize,
        parameter: ParameterRecord,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        owner: Option<OwnerRecord>,
    },
    RemoveParameter {
        id: u64,
    },
    RenameParameter {
        id: u64,
        name: String,
    },
    SetParameterExpression {
        id: u64,
        expression: String,
    },
    MoveParameter {
        id: u64,
        index: usize,
    },
    SetParameterNote {
        id: u64,
        note: String,
    },
    SetParameterOwner {
        id: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        owner: Option<OwnerRecord>,
    },
    InsertFeature {
        index: usize,
        feature: FeatureRecord,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        suppressed: bool,
    },
    RemoveFeature {
        id: u64,
    },
    RenameFeature {
        id: u64,
        name: String,
    },
    MoveFeature {
        id: u64,
        index: usize,
    },
    SetFeatureHidden {
        id: u64,
        hidden: bool,
    },
    SetFeatureSuppressed {
        id: u64,
        suppressed: bool,
    },
    SetFeatureGroup {
        id: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        group: Option<String>,
    },
    SetBodyAppearance {
        id: u64,
        appearance: AppearanceRecord,
    },
    SetFeaturePieces {
        id: u64,
        pieces: PiecesRecord,
    },
    SetPieceStandIns {
        id: u64,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        stand_ins: Vec<StandInRecord>,
    },
    SetRollbackBar {
        before: Option<u64>,
    },
    SetPrincipalHidden {
        geometry: PrincipalGeometryRecord,
        hidden: bool,
    },
    SetPrincipalShown {
        geometry: PrincipalGeometryRecord,
    },
    SetModelProperties {
        properties: PropertiesRecord,
    },
    SetSavedViews {
        views: ViewsRecord,
    },
    SetSelectionSets {
        sets: SelectionSetsRecord,
    },
    SetConfigurations {
        configurations: ConfigurationsRecord,
    },
    SetDrawings {
        drawings: DrawingsRecord,
    },
    SetActiveConfiguration {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        active: Option<u64>,
    },
    SetFeatureKind {
        feature: FeatureRecord,
    },
    SetSketchPlacement {
        feature: u64,
        plane: PlaneRecord,
        attachment: Option<AttachmentRecord>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        datum: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        frame: Option<FramePlaneRecord>,
    },
    SetTurnedSketchPlacement {
        feature: u64,
        plane: PlaneRecord,
        attachment: AttachmentRecord,
        turn: FaceTurnRecord,
    },
    SetDimension {
        feature: u64,
        constraint: u64,
        value: String,
    },
    AddSketchEntity {
        feature: u64,
        entity: EntityRecord,
    },
    RemoveSketchEntity {
        feature: u64,
        id: u64,
    },
    SetSketchEntity {
        feature: u64,
        entity: EntityRecord,
    },
    SetSketchConstruction {
        feature: u64,
        id: u64,
        construction: bool,
    },
    SetSketchProjection {
        feature: u64,
        id: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source: Option<ProjectionSourceRecord>,
    },
    AddSketchConstraint {
        feature: u64,
        constraint: ConstraintRecord,
    },
    RemoveSketchConstraint {
        feature: u64,
        id: u64,
    },
    SetSketchConstraintActive {
        feature: u64,
        id: u64,
        active: bool,
    },
    SetSketchLabel {
        feature: u64,
        id: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        offset: Option<[f64; 2]>,
    },
    AddSketchText {
        feature: u64,
        id: u64,
        text: TextRecord,
    },
    RemoveSketchText {
        feature: u64,
        id: u64,
    },
    SetSketchText {
        feature: u64,
        id: u64,
        text: TextRecord,
    },
    AddSketchGear {
        feature: u64,
        id: u64,
        gear: GearRecord,
    },
    RemoveSketchGear {
        feature: u64,
        id: u64,
    },
    SetSketchGear {
        feature: u64,
        id: u64,
        gear: GearRecord,
    },
    AddSketchMeshedGear {
        feature: u64,
        id: u64,
        gear: MeshedGearRecord,
    },
    SetSketchMeshedGear {
        feature: u64,
        id: u64,
        gear: MeshedGearRecord,
    },
    AddSketchSprocket {
        feature: u64,
        id: u64,
        gear: SprocketRecord,
    },
    SetSketchSprocket {
        feature: u64,
        id: u64,
        gear: SprocketRecord,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Lenient<T> {
    Read(T),
    Unreadable(Value),
}

impl<T: Serialize> Serialize for Lenient<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Read(read) => read.serialize(serializer),
            Self::Unreadable(value) => value.serialize(serializer),
        }
    }
}

impl<'de, T: DeserializeOwned> Deserialize<'de> for Lenient<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        Ok(match T::deserialize(&value) {
            Ok(read) => Self::Read(read),

            Err(error) => {
                log::warn!("could not read {value}: {error}");
                Self::Unreadable(value)
            }
        })
    }
}

pub(crate) struct Unreadable<'a>(pub &'a Value);

impl Unreadable<'_> {
    pub fn kind(&self) -> Option<&str> {
        match self.0 {
            Value::Object(fields) if fields.len() == 1 => fields.keys().next().map(String::as_str),
            _ => None,
        }
    }

    pub fn body(&self) -> &Value {
        match self.0 {
            Value::Object(fields) if fields.len() == 1 => fields.values().next().unwrap_or(self.0),
            _ => self.0,
        }
    }

    pub fn name(&self) -> Option<&str> {
        self.body().get("name").and_then(Value::as_str)
    }

    pub fn id(&self) -> Option<u64> {
        self.body().get("id").and_then(Value::as_u64)
    }

    pub fn unknown_kind(&self, known: &[&str]) -> Option<&str> {
        unknown_kind(self.body(), known)
    }
}

const RECORD_FLAGS: [&str; 6] = [
    "id",
    "name",
    "construction",
    "split_from",
    "inactive",
    "label",
];

pub(crate) fn unknown_kind<'a>(value: &'a Value, known: &[&str]) -> Option<&'a str> {
    let Value::Object(fields) = value else {
        return None;
    };
    fields
        .keys()
        .map(String::as_str)
        .find(|key| !RECORD_FLAGS.contains(key) && !known.contains(key))
}

pub(crate) fn parameter_record(parameter: &Parameter) -> ParameterRecord {
    ParameterRecord {
        id: parameter.id().raw(),
        name: parameter.name.clone(),
        expression: parameter.expression.to_stored_text(),
        note: parameter.note.clone(),
    }
}

pub(crate) fn feature_record(feature: &Feature) -> FeatureRecord {
    feature_record_sharing(feature, None)
}

pub(crate) fn feature_records(document: &Document) -> impl Iterator<Item = FeatureRecord> + '_ {
    let mut written = WrittenTexts::default();
    let mut written_pictures = BTreeSet::new();
    document.features().map(move |feature| {
        let shares = feature.kind.import().and_then(|import| {
            let seen = written.earlier(&import.step)?;
            let digest = seen.digest()?;
            (!import.placement.is_unmoved()).then(|| digest.to_hex().to_string())
        });
        let mut record = feature_record_sharing(feature, shares);

        share_picture(&mut record.kind, &mut written_pictures);
        record
    })
}

struct WrittenText {
    text: StepText,
    digest: OnceCell<Option<blake3::Hash>>,
}

impl WrittenText {
    fn digest(&self) -> Option<blake3::Hash> {
        *self.digest.get_or_init(|| digest_of(&self.text))
    }
}

fn digest_of(text: &StepText) -> Option<blake3::Hash> {
    text.text().ok().map(|text| blake3::hash(text.as_bytes()))
}

#[derive(Default)]
struct WrittenTexts {
    by_length: BTreeMap<usize, Vec<WrittenText>>,
}

impl WrittenTexts {
    fn earlier(&mut self, text: &StepText) -> Option<&WrittenText> {
        let same_length = self.by_length.entry(text.len()).or_default();

        if let Some(at) = same_length
            .iter()
            .position(|seen| seen.text.address() == text.address())
        {
            return same_length.get(at);
        }

        let digest = OnceCell::new();

        if !same_length.is_empty()
            && let Some(hash) = *digest.get_or_init(|| digest_of(text))
            && let Some(at) = same_length
                .iter()
                .position(|seen| seen.digest() == Some(hash))
        {
            return same_length.get(at);
        }

        same_length.push(WrittenText {
            text: text.clone(),
            digest,
        });
        None
    }
}

fn feature_record_sharing(feature: &Feature, shares: Option<String>) -> FeatureRecord {
    let kind = match &feature.kind {
        FeatureKind::Import(import) => import_record(import, shares),
        kind => feature_kind_record(kind),
    };
    FeatureRecord {
        id: feature.id().raw(),
        name: feature.name.clone(),
        hidden: feature.hidden,
        appearance: (!feature.appearance.is_default())
            .then(|| Lenient::Read(appearance_record(&feature.appearance.clone().settled()))),
        group: feature.group.clone(),
        piece_looks: piece_look_records(&feature.piece_looks),
        piece_stand_ins: stand_in_records(&feature.piece_stand_ins)
            .into_iter()
            .map(Lenient::Read)
            .collect(),
        kind: match feature.pieces {
            Pieces::OneBody => kind,

            Pieces::BodyEach => {
                FeatureKindRecord::SeparatePieces(Box::new(SeparatePiecesRecord { feature: kind }))
            }
        },
    }
}

fn piece_look_records(looks: &PieceLooks) -> Vec<Lenient<PieceLookRecord>> {
    let mut records: BTreeMap<u32, PieceLookRecord> = looks
        .appearances()
        .map(|(key, appearance)| {
            (
                key.raw(),
                PieceLookRecord {
                    piece: key.raw(),
                    appearance: Some(Lenient::Read(appearance_record(
                        &appearance.clone().settled(),
                    ))),
                    hidden: false,
                },
            )
        })
        .collect();

    for key in looks.hidden() {
        records
            .entry(key.raw())
            .or_insert(PieceLookRecord {
                piece: key.raw(),
                appearance: None,
                hidden: false,
            })
            .hidden = true;
    }
    records.into_values().map(Lenient::Read).collect()
}

fn restore_piece_looks(
    records: &[Lenient<PieceLookRecord>],
    name: &str,
    issues: &mut Vec<String>,
) -> PieceLooks {
    let mut looks = PieceLooks::default();

    for record in records {
        let Lenient::Read(record) = record else {
            issues.push(format!(
                "The look of a piece of “{name}” could not be read, so it shows like the rest."
            ));
            continue;
        };
        let key = PieceKey::from_raw(record.piece);

        if let Some(appearance) = &record.appearance {
            looks = looks.with_appearance(key, restore_appearance(appearance, name, issues));
        }

        if record.hidden {
            looks = looks.with_hidden(key);
        }
    }
    looks
}

fn stand_in_records(stand_ins: &PieceStandIns) -> Vec<StandInRecord> {
    stand_ins
        .iter()
        .map(|(curve, carrier)| StandInRecord {
            curve: curve.raw(),
            carrier: carrier.raw(),
        })
        .collect()
}

fn restore_stand_ins(records: &[StandInRecord]) -> PieceStandIns {
    records
        .iter()
        .fold(PieceStandIns::default(), |stand_ins, record| {
            stand_ins.with(
                EntityId::from_raw(record.curve),
                EntityId::from_raw(record.carrier),
            )
        })
}

fn restore_feature_stand_ins(
    records: &[Lenient<StandInRecord>],
    name: &str,
    issues: &mut Vec<String>,
) -> PieceStandIns {
    let read: Vec<StandInRecord> = records
        .iter()
        .filter_map(|record| match record {
            Lenient::Read(record) => Some(*record),
            Lenient::Unreadable(_) => None,
        })
        .collect();

    if read.len() < records.len() {
        issues.push(format!(
            "Which curve stands in for a deleted one in “{name}” could not all be read, so a \
             piece drawn again may become a new body."
        ));
    }
    restore_stand_ins(&read)
}

fn pieces_record(pieces: Pieces) -> PiecesRecord {
    match pieces {
        Pieces::OneBody => PiecesRecord::OneBody,
        Pieces::BodyEach => PiecesRecord::BodyEach,
    }
}

fn restore_pieces(record: PiecesRecord) -> Pieces {
    match record {
        PiecesRecord::OneBody => Pieces::OneBody,
        PiecesRecord::BodyEach => Pieces::BodyEach,
    }
}

fn appearance_record(appearance: &BodyAppearance) -> AppearanceRecord {
    AppearanceRecord {
        colour: appearance.colour.map(Rgb::hex),
        material: appearance.material.clone(),
        density: appearance.density.as_ref().map(Expression::to_stored_text),
        name: appearance.name.clone(),
        folder: appearance
            .folder
            .iter()
            .map(|group| Lenient::Read(group.clone()))
            .collect(),
        opacity: appearance.opacity,
        finish: appearance.finish.map(|finish| finish.key().to_owned()),
        faces: appearance
            .faces
            .iter()
            .map(|coloured| {
                Lenient::Read(FaceColourRecord {
                    face: face_record(&coloured.face),
                    colour: coloured.colour.hex(),
                    opacity: coloured.opacity,
                    finish: coloured.finish.map(|finish| finish.key().to_owned()),
                })
            })
            .collect(),
    }
}

fn restore_appearance(
    record: &Lenient<AppearanceRecord>,
    name: &str,
    issues: &mut Vec<String>,
) -> BodyAppearance {
    let Lenient::Read(record) = record else {
        issues.push(format!(
            "The colour and material of “{name}” could not be read, so it shows in the default \
             colour with no material."
        ));
        return BodyAppearance::default();
    };
    let colour = record.colour.as_deref().and_then(|text| {
        let colour = Rgb::from_hex(text);

        if colour.is_none() {
            issues.push(format!(
                "The colour of “{name}” could not be read, so it shows in the default colour."
            ));
        }
        colour
    });
    let material = record.material.as_deref().and_then(|text| {
        let material = material_name(text)
            .filter(|material| material.chars().count() <= MAX_MATERIAL_NAME_CHARS);

        if material.is_none() {
            issues.push(format!(
                "The material name of “{name}” could not be used, so it was left out."
            ));
        }
        material
    });
    let density = record.density.as_deref().and_then(|text| {
        let density = Expression::parse_stored(text).ok();

        if density.is_none() {
            issues.push(format!(
                "The density of “{name}” could not be read, so it was left out. Enter it again \
                 to see the body's mass."
            ));
        }
        density
    });
    let body_name = record.name.as_deref().and_then(|text| {
        let body_name = material_name(text)
            .filter(|body_name| body_name.chars().count() <= MAX_BODY_NAME_CHARS);

        if body_name.is_none() {
            issues.push(format!(
                "The body name of “{name}” could not be used, so the body is named after it."
            ));
        }
        body_name
    });
    let folder = restore_folder(&record.folder, name, issues);
    let opacity = record.opacity.and_then(|opacity| {
        let usable = (MIN_OPACITY_PERCENT..OPAQUE_PERCENT).contains(&opacity);

        if !usable {
            issues.push(format!(
                "The opacity of “{name}” could not be used, so it is drawn solid."
            ));
        }
        usable.then_some(opacity)
    });
    let finish = record.finish.as_deref().and_then(|key| {
        let finish = Finish::from_key(key);

        if finish.is_none() {
            issues.push(format!(
                "The finish of “{name}” is one this version does not know, so it is drawn \
                 without one."
            ));
        }
        finish
    });
    let mut unusable_opacities = 0;
    let mut unknown_finishes = 0;

    let faces: Vec<FaceColour> = record
        .faces
        .iter()
        .filter_map(|coloured| match coloured {
            Lenient::Read(coloured) => Some(FaceColour {
                face: restore_face(
                    &coloured.face.face,
                    coloured.face.origin,
                    coloured.face.copy,
                    &coloured.face.neighbours,
                )?,
                colour: Rgb::from_hex(&coloured.colour)?,
                opacity: coloured.opacity.and_then(|opacity| {
                    let usable = (MIN_OPACITY_PERCENT..=OPAQUE_PERCENT).contains(&opacity);

                    if !usable {
                        unusable_opacities += 1;
                    }
                    usable.then_some(opacity)
                }),
                finish: coloured.finish.as_deref().and_then(|key| {
                    let finish = Finish::from_key(key);

                    if finish.is_none() {
                        unknown_finishes += 1;
                    }
                    finish
                }),
            }),
            Lenient::Unreadable(_) => None,
        })
        .collect();

    match unusable_opacities {
        0 => {}
        1 => issues.push(format!(
            "The opacity of a face of “{name}” could not be used, so it is drawn like the body."
        )),
        unusable => issues.push(format!(
            "The opacity of {unusable} faces of “{name}” could not be used, so they are drawn \
             like the body."
        )),
    }

    match unknown_finishes {
        0 => {}
        1 => issues.push(format!(
            "The finish of a face of “{name}” is one this version does not know, so it is \
             drawn like the body."
        )),
        unknown => issues.push(format!(
            "The finish of {unknown} faces of “{name}” is one this version does not know, so \
             they are drawn like the body."
        )),
    }

    match record.faces.len() - faces.len() {
        0 => {}
        1 => issues.push(format!(
            "The colour of a face of “{name}” could not be read, so it shows in the body's colour."
        )),
        lost => issues.push(format!(
            "The colour of {lost} faces of “{name}” could not be read, so they show in the \
             body's colour."
        )),
    }
    BodyAppearance {
        colour,
        material,
        density,
        name: body_name,
        folder,
        opacity,
        finish,
        faces,
    }
}

fn restore_folder(record: &[Lenient<String>], name: &str, issues: &mut Vec<String>) -> Vec<String> {
    let usable = |group: &Lenient<String>| match group {
        Lenient::Read(text) => {
            group_name(text).filter(|group| group.chars().count() <= MAX_GROUP_NAME_CHARS)
        }

        Lenient::Unreadable(_) => None,
    };
    let folder: Vec<String> = record
        .iter()
        .map(usable)
        .take(MAX_BODY_FOLDER_DEPTH)
        .map_while(|group| group)
        .collect();

    if folder.len() < record.len() {
        let place = if folder.is_empty() {
            "outside any group".to_owned()
        } else {
            format!("in “{}”", folder_label(&folder))
        };

        issues.push(format!(
            "The group of “{name}” could not be used in full, so the body is listed {place}."
        ));
    }
    folder
}

fn feature_kind_record(kind: &FeatureKind) -> FeatureKindRecord {
    let record = unmarked_kind_record(kind);
    match regions_by_body_edges(kind) {
        true => {
            FeatureKindRecord::BodyEdgeRegions(Box::new(BodyEdgeRegionsRecord { feature: record }))
        }

        false => record,
    }
}

fn regions_by_body_edges(kind: &FeatureKind) -> bool {
    let chosen = |choice: &RegionChoice| match choice {
        RegionChoice::All => false,
        RegionChoice::Chosen(references) => references.iter().any(names_body_edges),
    };
    match kind {
        FeatureKind::Solid(solid) => chosen(solid.regions()),
        FeatureKind::Emboss(emboss) => chosen(&emboss.regions),
        FeatureKind::Loft(loft) => loft
            .profiles
            .iter()
            .filter_map(|profile| profile.region.as_ref())
            .any(names_body_edges),
        _ => false,
    }
}

fn unmarked_kind_record(kind: &FeatureKind) -> FeatureKindRecord {
    if let FeatureKind::Blend(blend) = kind
        && blend.kind == BlendKind::Fillet
        && blend.sizing == FilletSizing::ChordLength
    {
        let radius_sized = Blend {
            sizing: FilletSizing::Radius,
            ..blend.clone()
        };

        return FeatureKindRecord::ChordFillet(Box::new(ChordFilletRecord {
            feature: unmarked_kind_record(&FeatureKind::Blend(radius_sized)),
        }));
    }

    if let FeatureKind::Blend(blend) = kind
        && !blend.groups.is_empty()
    {
        let listed = Blend {
            groups: Vec::new(),
            ..blend.clone()
        };

        return FeatureKindRecord::BlendGroups(Box::new(BlendGroupsRecord {
            feature: unmarked_kind_record(&FeatureKind::Blend(listed)),
            groups: blend
                .groups
                .iter()
                .map(|group| {
                    Lenient::Read(match group {
                        EdgeGroup::Face(face) => EdgeGroupRecord::Face(face_record(face)),
                        EdgeGroup::Body => EdgeGroupRecord::Body,
                        EdgeGroup::Rule(EdgeRule::Convex) => EdgeGroupRecord::Convex,
                        EdgeGroup::Rule(EdgeRule::Concave) => EdgeGroupRecord::Concave,

                        EdgeGroup::Rule(EdgeRule::MadeBy(feature)) => {
                            EdgeGroupRecord::MadeBy(feature.raw())
                        }
                    })
                })
                .collect(),
        }));
    }

    if let FeatureKind::Combine(combine) = kind
        && (!combine.more_tools.is_empty() || combine.keep_tool)
    {
        let alone = Combine::new(combine.body, combine.tool, combine.operation);

        return FeatureKindRecord::CombineTools(Box::new(CombineToolsRecord {
            feature: unmarked_kind_record(&FeatureKind::Combine(alone)),
            more_tools: combine.more_tools.iter().map(|tool| tool.raw()).collect(),
            keep_tool: combine.keep_tool,
        }));
    }

    if let FeatureKind::Solid(SolidFeature::Extrude(extrude)) = kind
        && let Some(direction) = extrude.direction.as_deref()
    {
        let square = Extrude {
            direction: None,
            ..extrude.clone()
        };

        return FeatureKindRecord::ExtrudeAlong(Box::new(ExtrudeAlongRecord {
            feature: unmarked_kind_record(&FeatureKind::Solid(SolidFeature::Extrude(square))),
            direction: Lenient::Read(axis_record(direction)),
        }));
    }

    if let FeatureKind::SplitFace(split) = kind
        && let SplitAlong::Surface(face) = &split.along
    {
        let plain = SplitFace {
            along: SplitAlong::Plane(PlaneReference::Principal(PrincipalPlane::Yz)),
            ..split.clone()
        };

        return FeatureKindRecord::SplitFaceSurface(Box::new(SplitFaceSurfaceRecord {
            feature: unmarked_kind_record(&FeatureKind::SplitFace(plain)),
            face: Lenient::Read(attachment_record(face)),
        }));
    }

    if let FeatureKind::SplitFace(split) = kind
        && split.is_wrapped()
    {
        let square = SplitFace {
            carry: SplitCarry::Square,
            ..split.clone()
        };

        return FeatureKindRecord::SplitFaceWrapped(Box::new(SplitFaceWrappedRecord {
            feature: unmarked_kind_record(&FeatureKind::SplitFace(square)),
        }));
    }

    if let FeatureKind::SplitFace(split) = kind
        && let Some(direction) = split.direction()
    {
        let square = SplitFace {
            carry: SplitCarry::Square,
            ..split.clone()
        };

        return FeatureKindRecord::SplitFaceAlong(Box::new(SplitFaceAlongRecord {
            feature: unmarked_kind_record(&FeatureKind::SplitFace(square)),
            direction: Lenient::Read(axis_record(direction)),
        }));
    }

    if let FeatureKind::Solid(SolidFeature::Revolve(revolve)) = kind
        && let Some(offset) = revolve.extent.offset()
    {
        let plain = Revolve {
            extent: revolve.extent.clone().with_offset(None),
            ..revolve.clone()
        };

        return FeatureKindRecord::RevolveOffset(Box::new(RevolveOffsetRecord {
            feature: unmarked_kind_record(&FeatureKind::Solid(SolidFeature::Revolve(plain))),
            offset: offset.to_stored_text(),
        }));
    }

    if let FeatureKind::Solid(SolidFeature::Revolve(revolve)) = kind
        && let RevolveExtent::UpToNext { reversed, .. } = &revolve.extent
    {
        let full = Revolve {
            extent: RevolveExtent::Full,
            ..revolve.clone()
        };

        return FeatureKindRecord::RevolveUpToNext(Box::new(RevolveUpToNextRecord {
            feature: unmarked_kind_record(&FeatureKind::Solid(SolidFeature::Revolve(full))),
            reversed: *reversed,
        }));
    }

    if let FeatureKind::Solid(SolidFeature::Revolve(revolve)) = kind
        && let RevolveExtent::UpToSurface { face, reversed, .. } = &revolve.extent
    {
        let full = Revolve {
            extent: RevolveExtent::Full,
            ..revolve.clone()
        };

        return FeatureKindRecord::RevolveUpToSurface(Box::new(RevolveUpToSurfaceRecord {
            feature: unmarked_kind_record(&FeatureKind::Solid(SolidFeature::Revolve(full))),
            face: Lenient::Read(attachment_record(face)),
            reversed: *reversed,
        }));
    }

    if let FeatureKind::Solid(SolidFeature::Revolve(revolve)) = kind
        && let RevolveExtent::UpToBody { body, reversed, .. } = &revolve.extent
    {
        let full = Revolve {
            extent: RevolveExtent::Full,
            ..revolve.clone()
        };

        return FeatureKindRecord::RevolveUpToBody(Box::new(RevolveUpToBodyRecord {
            feature: unmarked_kind_record(&FeatureKind::Solid(SolidFeature::Revolve(full))),
            body: body.raw(),
            reversed: *reversed,
        }));
    }

    if let FeatureKind::Solid(SolidFeature::Revolve(revolve)) = kind
        && let RevolveExtent::UpTo {
            target, reversed, ..
        } = &revolve.extent
    {
        let full = Revolve {
            extent: RevolveExtent::Full,
            ..revolve.clone()
        };

        return FeatureKindRecord::RevolveUpTo(Box::new(RevolveUpToRecord {
            feature: unmarked_kind_record(&FeatureKind::Solid(SolidFeature::Revolve(full))),
            target: Lenient::Read(plane_reference_record(target)),
            reversed: *reversed,
        }));
    }

    if let FeatureKind::Solid(SolidFeature::Extrude(extrude)) = kind
        && extrude
            .extent
            .ends()
            .into_iter()
            .any(|end| (end.surface().is_some() || end.body().is_some()) && end.offset().is_some())
        && let Some(record) = offset_ends_record(extrude)
    {
        return record;
    }

    if let FeatureKind::Solid(SolidFeature::Extrude(extrude)) = kind
        && let Some(record) = body_ends_record(extrude)
    {
        return record;
    }

    if let FeatureKind::Solid(SolidFeature::Extrude(extrude)) = kind
        && let Some(record) = surface_ends_record(extrude)
    {
        return record;
    }

    if let FeatureKind::Solid(SolidFeature::Extrude(extrude)) = kind
        && let Some(record) = offset_ends_record(extrude)
    {
        return record;
    }

    if let FeatureKind::Solid(solid) = kind
        && (solid.taper().is_some() || solid.wall().is_some())
    {
        let plain = match solid {
            SolidFeature::Extrude(extrude) => SolidFeature::Extrude(Extrude {
                taper: None,
                wall: None,
                ..extrude.clone()
            }),
            SolidFeature::Revolve(revolve) => SolidFeature::Revolve(Revolve {
                wall: None,
                ..revolve.clone()
            }),
            SolidFeature::Sweep(sweep) => SolidFeature::Sweep(sweep.clone()),
        };

        return FeatureKindRecord::ShapedSweep(Box::new(ShapedSweepRecord {
            feature: unmarked_kind_record(&FeatureKind::Solid(plain)),
            taper: solid.taper().map(Expression::to_stored_text),
            wall: solid.wall().map(|wall| {
                Lenient::Read(WallRecord {
                    thickness: wall.thickness.to_stored_text(),
                    side: match wall.side {
                        WallSide::Inside => WallSideRecord::Inside,
                        WallSide::Outside => WallSideRecord::Outside,
                        WallSide::Centred => WallSideRecord::Centred,
                    },
                })
            }),
        }));
    }

    if let FeatureKind::Solid(SolidFeature::Sweep(sweep)) = kind
        && !sweep.shape_law.is_empty()
    {
        let even = Sweep {
            shape_law: Vec::new(),
            ..sweep.clone()
        };

        return FeatureKindRecord::SweepShapeLaw(Box::new(SweepShapeLawRecord {
            feature: unmarked_kind_record(&FeatureKind::Solid(SolidFeature::Sweep(even))),
            rows: sweep
                .shape_law
                .iter()
                .map(|row| ShapeRowRecord {
                    fraction: row.fraction.to_stored_text(),
                    twist: row.twist.to_stored_text(),
                    scale: row.scale.to_stored_text(),
                })
                .collect(),
        }));
    }

    if let FeatureKind::Solid(SolidFeature::Sweep(sweep)) = kind
        && sweep.is_shaped()
    {
        let plain = Sweep {
            twist: untwisted(),
            scale: unscaled(),
            ..sweep.clone()
        };

        return FeatureKindRecord::SweepShape(Box::new(SweepShapeRecord {
            feature: unmarked_kind_record(&FeatureKind::Solid(SolidFeature::Sweep(plain))),
            twist: sweep.twist.to_stored_text(),
            scale: sweep.scale.to_stored_text(),
        }));
    }

    if let FeatureKind::Solid(solid) = kind
        && !solid.other_bodies().is_empty()
    {
        let mut alone = solid.clone();

        alone.other_bodies_mut().clear();
        return FeatureKindRecord::CutSeveral(Box::new(CutSeveralRecord {
            feature: unmarked_kind_record(&FeatureKind::Solid(alone)),
            bodies: solid.other_bodies().iter().map(|body| body.raw()).collect(),
        }));
    }

    if let Some((unchosen, helix)) = without_helix_path(kind) {
        return FeatureKindRecord::AlongHelix(Box::new(AlongHelixRecord {
            feature: unmarked_kind_record(&unchosen),
            helix: helix.raw(),
        }));
    }

    if let FeatureKind::Solid(SolidFeature::Revolve(revolve)) = kind
        && let Some(side) = revolve.side
    {
        let whole = Revolve {
            side: None,
            ..revolve.clone()
        };

        return FeatureKindRecord::RevolveOneSide(Box::new(RevolveOneSideRecord {
            feature: unmarked_kind_record(&FeatureKind::Solid(SolidFeature::Revolve(whole))),
            side: match side {
                AxisSide::Left => AxisSideRecord::Left,
                AxisSide::Right => AxisSideRecord::Right,
            },
        }));
    }

    if let FeatureKind::Datum(datum) = kind
        && datum
            .points()
            .into_iter()
            .any(|point| point.frame().is_some())
    {
        return FeatureKindRecord::FrameOriginDatum(Box::new(FrameOriginRecord {
            feature: kind_record(kind),
        }));
    }
    kind_record(kind)
}

fn kind_record(kind: &FeatureKind) -> FeatureKindRecord {
    match kind {
        FeatureKind::ReferenceImage(image) => {
            FeatureKindRecord::ReferenceImage(Box::new(reference_image_record(image)))
        }

        FeatureKind::Sketch(sketch) => {
            let record = FeatureKindRecord::Sketch(sketch_record(sketch));
            let turn = sketch
                .attachment
                .as_ref()
                .and_then(SketchAttachment::sketch_face)
                .and_then(|placed| placed.turn);

            match (
                sketch.attachment.as_ref().and_then(SketchAttachment::frame),
                turn,
            ) {
                (Some((frame, plane)), _) => {
                    FeatureKindRecord::SketchOnFrame(Box::new(SketchOnFrameRecord {
                        feature: record,
                        frame: frame_plane_record(frame, plane),
                    }))
                }

                (None, Some(turn)) => {
                    FeatureKindRecord::TurnedSketch(Box::new(TurnedSketchRecord {
                        feature: record,
                        turn: face_turn_record(turn),
                    }))
                }

                (None, None) => record,
            }
        }

        FeatureKind::Solid(SolidFeature::Extrude(extrude)) => extrude_record(extrude),
        FeatureKind::Solid(SolidFeature::Revolve(revolve)) => revolve_record(revolve),
        FeatureKind::Solid(SolidFeature::Sweep(sweep)) => sweep_record(sweep),

        FeatureKind::Blend(blend) => {
            let record = BlendRecord {
                body: blend.body.raw(),
                size: blend.size.to_stored_text(),
                edges: blend
                    .edges
                    .iter()
                    .map(|edge| Lenient::Read(edge_record(edge)))
                    .collect(),
            };
            let feature = match blend.kind {
                BlendKind::Fillet => FeatureKindRecord::Fillet(record),
                BlendKind::Chamfer => FeatureKindRecord::Chamfer(record),
            };
            let form = match &blend.form {
                ChamferForm::Equal => None,
                ChamferForm::TwoDistances { second } => Some(ChamferFormRecord::TwoDistances {
                    second: second.to_stored_text(),
                }),
                ChamferForm::DistanceAngle { angle } => Some(ChamferFormRecord::DistanceAngle {
                    angle: angle.to_stored_text(),
                }),
            };
            match form {
                Some(form) => FeatureKindRecord::ShapedChamfer(Box::new(ShapedChamferRecord {
                    feature,
                    form,
                    flipped: blend.flipped,
                })),
                None => feature,
            }
        }

        FeatureKind::Datum(Datum::Plane(plane)) => {
            FeatureKindRecord::Plane(Box::new(DatumPlaneRecord {
                base: plane_reference_record(&plane.base),
                rotation: plane.rotation.as_ref().map(|rotation| RotationRecord {
                    axis: axis_record(&rotation.axis),
                    angle: rotation.angle.to_stored_text(),
                }),
                offset: plane.offset.to_stored_text(),
            }))
        }

        FeatureKind::Datum(Datum::Axis(axis)) => match axis {
            DatumAxis::Along(reference) => {
                FeatureKindRecord::Axis(Box::new(DatumAxisRecord::Along(axis_record(reference))))
            }

            DatumAxis::Intersection(first, second) => {
                FeatureKindRecord::Axis(Box::new(DatumAxisRecord::Intersection([
                    plane_reference_record(first),
                    plane_reference_record(second),
                ])))
            }

            DatumAxis::Points(first, second) => {
                FeatureKindRecord::AxisThrough(Box::new(AxisThroughRecord::Points([
                    point_record(first),
                    point_record(second),
                ])))
            }

            DatumAxis::NormalTo(plane, point) => {
                FeatureKindRecord::AxisThrough(Box::new(AxisThroughRecord::NormalTo {
                    plane: plane_reference_record(plane),
                    point: point_record(point),
                }))
            }

            DatumAxis::SquareToFace(tangent) => FeatureKindRecord::DatumConstruction(Box::new(
                DatumConstructionRecord::SquareToFace(face_tangent_record(tangent)),
            )),
        },

        FeatureKind::Datum(Datum::Point(point)) => {
            FeatureKindRecord::Point(Box::new(DatumPointRecord {
                base: point_record(&point.base),
                offset: point.offset.clone().map(|value| value.to_stored_text()),
            }))
        }

        FeatureKind::Datum(Datum::PlaneThrough(through)) => match through {
            PlaneThrough::Points(points) => FeatureKindRecord::PlaneThrough(Box::new(
                PlaneThroughRecord::Points(points.clone().map(|point| point_record(&point))),
            )),

            PlaneThrough::Midway(first, second) => {
                FeatureKindRecord::PlaneThrough(Box::new(PlaneThroughRecord::Midway([
                    plane_reference_record(first),
                    plane_reference_record(second),
                ])))
            }

            PlaneThrough::AxisAndPoint(axis, point) => {
                FeatureKindRecord::PlaneThrough(Box::new(PlaneThroughRecord::AxisAndPoint {
                    axis: axis_record(axis),
                    point: point_record(point),
                }))
            }

            PlaneThrough::NormalTo(axis, point) => {
                FeatureKindRecord::PlaneThrough(Box::new(PlaneThroughRecord::NormalTo {
                    axis: axis_record(axis),
                    point: point_record(point),
                }))
            }

            PlaneThrough::Tangent(tangent) => {
                FeatureKindRecord::PlaneConstruction(Box::new(PlaneConstructionRecord::Tangent {
                    body: tangent.body.raw(),
                    face: face_record(&tangent.face),
                    toward: point_record(&tangent.toward),
                }))
            }

            PlaneThrough::SquareToCurve(station) => FeatureKindRecord::PlaneConstruction(Box::new(
                PlaneConstructionRecord::SquareToCurve(station_record(station)),
            )),
            PlaneThrough::Lines(first, second) => FeatureKindRecord::PlaneConstruction(Box::new(
                PlaneConstructionRecord::Lines(Box::new([axis_record(first), axis_record(second)])),
            )),
            PlaneThrough::TangentAt(tangent) => FeatureKindRecord::DatumConstruction(Box::new(
                DatumConstructionRecord::TangentAt(face_tangent_record(tangent)),
            )),
        },

        FeatureKind::Datum(Datum::PointBy(by)) => {
            let constructed = |record| FeatureKindRecord::PointConstruction(Box::new(record));
            match by {
                PointBy::LinesCross(first, second) => {
                    constructed(PointConstructionRecord::LinesCross([
                        axis_record(first),
                        axis_record(second),
                    ]))
                }

                PointBy::AxisAndPlane(axis, plane) => {
                    constructed(PointConstructionRecord::AxisAndPlane {
                        axis: axis_record(axis),
                        plane: plane_reference_record(plane),
                    })
                }

                PointBy::ThreePlanes(planes) => constructed(PointConstructionRecord::ThreePlanes(
                    planes.each_ref().map(plane_reference_record),
                )),

                PointBy::Along(station) => {
                    constructed(PointConstructionRecord::Along(station_record(station)))
                }

                PointBy::EdgeMiddle { body, edge } => FeatureKindRecord::DatumConstruction(
                    Box::new(DatumConstructionRecord::EdgeMiddle {
                        body: body.raw(),
                        edge: edge_record(edge),
                    }),
                ),
                PointBy::FaceCentre { body, face } => FeatureKindRecord::DatumConstruction(
                    Box::new(DatumConstructionRecord::FaceCentre {
                        body: body.raw(),
                        face: face_record(face),
                    }),
                ),
                PointBy::Midway(first, second) => FeatureKindRecord::PointMidway(Box::new([
                    point_record(first),
                    point_record(second),
                ])),
            }
        }

        FeatureKind::Datum(Datum::Frame(frame)) => {
            FeatureKindRecord::CoordinateSystem(Box::new(CoordinateSystemRecord {
                origin: Lenient::Read(point_record(&frame.origin)),
                x_axis: Lenient::Read(axis_record(&frame.x_axis)),
                plane: Lenient::Read(plane_reference_record(&frame.plane)),
                reverse_x: frame.reverse_x,
                reverse_z: frame.reverse_z,
            }))
        }

        FeatureKind::Shell(shell) => FeatureKindRecord::Shell(ShellRecord {
            body: shell.body.raw(),
            thickness: shell.thickness.to_stored_text(),
            open: shell
                .open
                .iter()
                .map(|face| Lenient::Read(face_record(face)))
                .collect(),
            side: match shell.side {
                ShellSide::Inside => None,
                ShellSide::Outside => Some(ShellSideRecord::Outside),
                ShellSide::BothSides => Some(ShellSideRecord::BothSides),
            },
            faces: shell
                .faces
                .iter()
                .map(|entry| {
                    Lenient::Read(FaceThicknessRecord {
                        face: face_record(&entry.face),
                        thickness: entry.thickness.to_stored_text(),
                    })
                })
                .collect(),
        }),

        FeatureKind::OffsetFace(offset) => {
            FeatureKindRecord::OffsetFace(Box::new(OffsetFaceRecord {
                body: offset.body.raw(),
                distance: offset.distance.to_stored_text(),
                faces: offset
                    .faces
                    .iter()
                    .map(|face| Lenient::Read(face_record(face)))
                    .collect(),
                tangent: offset.tangent,
            }))
        }

        FeatureKind::DeleteFace(delete) => {
            FeatureKindRecord::DeleteFace(Box::new(DeleteFaceRecord {
                body: delete.body.raw(),
                faces: delete
                    .faces
                    .iter()
                    .map(|face| Lenient::Read(face_record(face)))
                    .collect(),
            }))
        }

        FeatureKind::Draft(draft) => FeatureKindRecord::Draft(Box::new(DraftRecord {
            body: draft.body.raw(),
            faces: draft
                .faces
                .iter()
                .map(|face| Lenient::Read(face_record(face)))
                .collect(),
            neutral: Lenient::Read(plane_reference_record(&draft.neutral)),
            angle: draft.angle.to_stored_text(),
            flipped: draft.flipped,
            tangent: draft.tangent,
            beyond: draft.beyond.as_ref().map(Expression::to_stored_text),
            own: draft
                .own
                .iter()
                .map(|own| {
                    Lenient::Read(FaceAngleRecord {
                        face: face_record(&own.face),
                        angle: own.angle.to_stored_text(),
                    })
                })
                .collect(),
        })),

        FeatureKind::Emboss(emboss) if emboss.is_drafted() => {
            FeatureKindRecord::DraftedEmboss(Box::new(DraftedEmbossRecord {
                emboss: emboss_record(emboss),
                draft: emboss.draft.to_stored_text(),
            }))
        }

        FeatureKind::Emboss(emboss) => FeatureKindRecord::Emboss(Box::new(emboss_record(emboss))),

        FeatureKind::ReplaceFace(replace) => {
            FeatureKindRecord::ReplaceFace(Box::new(ReplaceFaceRecord {
                body: replace.body.raw(),
                faces: replace
                    .faces
                    .iter()
                    .map(|face| Lenient::Read(face_record(face)))
                    .collect(),
                target: replace
                    .target
                    .as_ref()
                    .map(|target| Lenient::Read(plane_reference_record(target))),
            }))
        }

        FeatureKind::MoveFace(moving) => FeatureKindRecord::MoveFace(Box::new(MoveFaceRecord {
            body: moving.body.raw(),
            faces: moving
                .faces
                .iter()
                .map(|face| Lenient::Read(face_record(face)))
                .collect(),
            distance: moving.distance.to_stored_text(),
            direction: moving
                .direction
                .as_ref()
                .map(|direction| Lenient::Read(axis_record(direction))),
            angle: moving.angle.to_stored_text(),
            axis: moving
                .axis
                .as_ref()
                .map(|axis| Lenient::Read(axis_record(axis))),
        })),
        FeatureKind::Remove(remove) => FeatureKindRecord::Remove(RemoveRecord {
            body: remove.body.raw(),
        }),
        FeatureKind::Thread(thread) => FeatureKindRecord::Thread(Box::new(thread_record(thread))),

        FeatureKind::Measurement(measurement) => {
            FeatureKindRecord::Measurement(Box::new(measurement_record(measurement)))
        }

        FeatureKind::Combine(combine) => FeatureKindRecord::Combine(CombineRecord {
            body: combine.body.raw(),
            tool: combine.tool.raw(),
            operation: match combine.operation {
                CombineOperation::Join => CombineOperationRecord::Join,
                CombineOperation::Cut => CombineOperationRecord::Cut,
                CombineOperation::Intersect => CombineOperationRecord::Intersect,
            },
        }),

        FeatureKind::Move(movement) => {
            let record = MoveRecord {
                body: movement.body.raw(),
                offset: movement.offset.each_ref().map(Expression::to_stored_text),
                turn: movement.turn.each_ref().map(Expression::to_stored_text),
            };
            let feature = if movement.copy {
                FeatureKindRecord::Copy(record)
            } else {
                FeatureKindRecord::Move(record)
            };
            let turned = match &movement.about {
                TurnCentre::Origin => feature,

                TurnCentre::Body => {
                    FeatureKindRecord::MoveAboutCentre(Box::new(MoveAboutCentreRecord { feature }))
                }

                TurnCentre::Axis(turn) => {
                    FeatureKindRecord::MoveAboutAxis(Box::new(MoveAboutAxisRecord {
                        feature,
                        axis: axis_record(&turn.axis),
                        angle: turn.angle.to_stored_text(),
                    }))
                }
            };
            let framed = match movement.frame {
                Some(frame) => FeatureKindRecord::MoveInFrame(Box::new(MoveInFrameRecord {
                    feature: turned,
                    frame: frame.raw(),
                })),
                None => turned,
            };
            if movement.more_bodies.is_empty() {
                framed
            } else {
                FeatureKindRecord::MoveSeveral(Box::new(MoveSeveralRecord {
                    feature: framed,
                    bodies: movement.more_bodies.iter().map(|body| body.raw()).collect(),
                }))
            }
        }

        FeatureKind::Mirror(mirror) => mirror_record(mirror),
        FeatureKind::Pipe(pipe) => pipe_record(pipe),
        FeatureKind::Coil(coil) => coil_record(coil),
        FeatureKind::Helix(helix) => helix_record(helix),
        FeatureKind::Rib(rib) => rib_record(rib),
        FeatureKind::Loft(loft) => loft_record(loft),

        FeatureKind::Primitive(primitive) => {
            FeatureKindRecord::Primitive(Box::new(primitive_record(primitive)))
        }

        FeatureKind::Split(split) => split_record(split),
        FeatureKind::SplitFace(split) => FeatureKindRecord::SplitFace(Box::new(SplitFaceRecord {
            body: split.body.raw(),
            faces: split
                .faces
                .iter()
                .map(|face| Lenient::Read(face_record(face)))
                .collect(),
            along: match &split.along {
                SplitAlong::Unchosen => SplitFaceToolRecord::Unchosen,

                SplitAlong::Plane(plane) => {
                    SplitFaceToolRecord::Plane(Lenient::Read(plane_reference_record(plane)))
                }

                SplitAlong::Body(tool) => SplitFaceToolRecord::Body(tool.raw()),
                SplitAlong::Sketch(sketch) => SplitFaceToolRecord::Sketch(sketch.raw()),
                SplitAlong::Surface(_) => SplitFaceToolRecord::Plane(Lenient::Read(
                    plane_reference_record(&PlaneReference::Principal(PrincipalPlane::Yz)),
                )),
            },
        })),
        FeatureKind::Mate(mate) => mate_kind_record(mate),

        FeatureKind::Scale(scale) => {
            let record = FeatureKindRecord::Scale(ScaleRecord {
                body: scale.body.raw(),
                factor: scale.factor.to_stored_text(),
                center: scale.center.each_ref().map(Expression::to_stored_text),
            });
            match scale.frame {
                Some(frame) => FeatureKindRecord::ScaleInFrame(Box::new(MoveInFrameRecord {
                    feature: record,
                    frame: frame.raw(),
                })),
                None => record,
            }
        }

        FeatureKind::Hole(hole) => hole_up_to_record(hole).unwrap_or_else(|| hole_record(hole)),
        FeatureKind::Pattern(pattern) => pattern_record(pattern),
        FeatureKind::Import(import) => import_record(import, None),
    }
}

fn import_record(import: &Import, shares: Option<String>) -> FeatureKindRecord {
    let unscaled = unframed_import_record(import, shares);
    let record = if import.placement.is_unscaled() {
        unscaled
    } else {
        FeatureKindRecord::ScaledImport(Box::new(ScaledImportRecord {
            feature: unscaled,
            scale: import.placement.scale.to_stored_text(),
        }))
    };
    match import.placement.frame {
        Some(frame) => FeatureKindRecord::ImportInFrame(Box::new(MoveInFrameRecord {
            feature: record,
            frame: frame.raw(),
        })),
        None => record,
    }
}

fn unframed_import_record(import: &Import, shares: Option<String>) -> FeatureKindRecord {
    let source = import.source.clone();
    let path = import
        .path
        .as_ref()
        .and_then(|path| path.to_str())
        .map(str::to_owned);

    if import.placement.is_unmoved() {
        return FeatureKindRecord::Import(ImportRecord {
            source,
            path,
            step: StepField::Kept(import.step.clone()),
        });
    }
    FeatureKindRecord::PlacedImport(Box::new(PlacedImportRecord {
        source,
        path,
        step: shares
            .is_none()
            .then(|| StepField::Kept(import.step.clone())),
        shares,
        offset: import
            .placement
            .offset
            .each_ref()
            .map(Expression::to_stored_text),
        turn: import
            .placement
            .turn
            .each_ref()
            .map(Expression::to_stored_text),
    }))
}

fn end_record(end: &ExtrudeEnd) -> Lenient<ExtrudeEndRecord> {
    Lenient::Read(match end {
        ExtrudeEnd::Distance(distance) => ExtrudeEndRecord::Distance(distance.to_stored_text()),
        ExtrudeEnd::ThroughAll => ExtrudeEndRecord::ThroughAll,
        ExtrudeEnd::UpToNext { .. } => ExtrudeEndRecord::UpToNext,

        ExtrudeEnd::UpToFace { target, .. } => {
            ExtrudeEndRecord::UpToFace(plane_reference_record(target))
        }

        ExtrudeEnd::UpToSurface { .. } | ExtrudeEnd::UpToBody { .. } => {
            ExtrudeEndRecord::ThroughAll
        }
    })
}

fn body_ends_record(extrude: &Extrude) -> Option<FeatureKindRecord> {
    let body = |end: &ExtrudeEnd| end.body().map(FeatureId::raw);
    let (forward, backward) = match &extrude.extent {
        ExtrudeExtent::OneSide { end, .. } => (body(end), None),
        ExtrudeExtent::TwoSides { forward, backward } => (body(forward), body(backward)),
        ExtrudeExtent::Symmetric { .. } => (None, None),
    };

    if forward.is_none() && backward.is_none() {
        return None;
    }

    let mut plain = extrude.clone();

    for end in plain.extent.ends_mut() {
        if end.body().is_some() {
            *end = ExtrudeEnd::ThroughAll;
        }
    }
    Some(FeatureKindRecord::BodyEnds(Box::new(BodyEndsRecord {
        feature: unmarked_kind_record(&FeatureKind::Solid(SolidFeature::Extrude(plain))),
        forward,
        backward,
    })))
}

fn surface_ends_record(extrude: &Extrude) -> Option<FeatureKindRecord> {
    let surface = |end: &ExtrudeEnd| {
        end.surface()
            .map(|face| Lenient::Read(attachment_record(face)))
    };
    let (forward, backward) = match &extrude.extent {
        ExtrudeExtent::OneSide { end, .. } => (surface(end), None),
        ExtrudeExtent::TwoSides { forward, backward } => (surface(forward), surface(backward)),
        ExtrudeExtent::Symmetric { .. } => (None, None),
    };

    if forward.is_none() && backward.is_none() {
        return None;
    }

    let mut plain = extrude.clone();

    for end in plain.extent.ends_mut() {
        if end.surface().is_some() {
            *end = ExtrudeEnd::ThroughAll;
        }
    }
    Some(FeatureKindRecord::SurfaceEnds(Box::new(
        SurfaceEndsRecord {
            feature: unmarked_kind_record(&FeatureKind::Solid(SolidFeature::Extrude(plain))),
            forward,
            backward,
        },
    )))
}

fn offset_ends_record(extrude: &Extrude) -> Option<FeatureKindRecord> {
    let (forward, backward) = match &extrude.extent {
        ExtrudeExtent::OneSide { end, .. } => (end.offset(), None),
        ExtrudeExtent::TwoSides { forward, backward } => (forward.offset(), backward.offset()),
        ExtrudeExtent::Symmetric { .. } => (None, None),
    };

    if forward.is_none() && backward.is_none() {
        return None;
    }

    let mut plain = extrude.clone();

    for end in plain.extent.ends_mut() {
        *end = end.clone().with_offset(None);
    }
    Some(FeatureKindRecord::OffsetEnds(Box::new(OffsetEndsRecord {
        feature: unmarked_kind_record(&FeatureKind::Solid(SolidFeature::Extrude(plain))),
        forward: forward.map(Expression::to_stored_text),
        backward: backward.map(Expression::to_stored_text),
    })))
}

fn start_record(start: &SolidStart) -> Lenient<SolidStartRecord> {
    Lenient::Read(match start {
        SolidStart::Distance(distance) => SolidStartRecord::Distance(distance.to_stored_text()),
        SolidStart::Plane(target) => SolidStartRecord::Plane(plane_reference_record(target)),
    })
}

fn extrude_from_record(extrude: &Extrude, start: &SolidStart) -> FeatureKindRecord {
    let extent = match &extrude.extent {
        ExtrudeExtent::Symmetric { distance } => ExtrudeFromExtentRecord::Symmetric {
            distance: distance.to_stored_text(),
        },
        ExtrudeExtent::OneSide { end, reversed } => ExtrudeFromExtentRecord::OneSide {
            end: end_record(end),
            reversed: *reversed,
        },
        ExtrudeExtent::TwoSides { forward, backward } => ExtrudeFromExtentRecord::TwoSides {
            forward: end_record(forward),
            backward: end_record(backward),
        },
    };
    FeatureKindRecord::ExtrudeFrom(ExtrudeFromRecord {
        sketch: extrude.sketch.raw(),
        regions: regions_record(&extrude.regions),
        region_references: region_references_record(&extrude.regions),
        extent,
        operation: operation_record(extrude.operation),
        start: start_record(start),
    })
}

fn extrude_record(extrude: &Extrude) -> FeatureKindRecord {
    if let Some(start @ SolidStart::Plane(_)) = &extrude.start {
        return extrude_from_record(extrude, start);
    }

    let start_text = extrude
        .start
        .as_ref()
        .and_then(SolidStart::distance)
        .map(Expression::to_stored_text);
    let distances = |extent: ExtrudeExtentRecord| {
        FeatureKindRecord::Extrude(ExtrudeRecord {
            sketch: extrude.sketch.raw(),
            regions: regions_record(&extrude.regions),
            region_references: region_references_record(&extrude.regions),
            extent,
            operation: operation_record(extrude.operation),
            start: start_text.clone(),
        })
    };
    let ends = |extent: ExtrudeEndsRecord| {
        FeatureKindRecord::ExtrudeTo(ExtrudeToRecord {
            sketch: extrude.sketch.raw(),
            regions: regions_record(&extrude.regions),
            region_references: region_references_record(&extrude.regions),
            extent,
            operation: operation_record(extrude.operation),
            start: start_text.clone(),
        })
    };
    match &extrude.extent {
        ExtrudeExtent::Symmetric { distance } => distances(ExtrudeExtentRecord::Symmetric {
            distance: distance.to_stored_text(),
        }),
        ExtrudeExtent::OneSide {
            end: ExtrudeEnd::Distance(distance),
            reversed,
        } => distances(ExtrudeExtentRecord::OneSide {
            distance: distance.to_stored_text(),
            reversed: *reversed,
        }),
        ExtrudeExtent::TwoSides {
            forward: ExtrudeEnd::Distance(forward),
            backward: ExtrudeEnd::Distance(backward),
        } => distances(ExtrudeExtentRecord::TwoSides {
            forward: forward.to_stored_text(),
            backward: backward.to_stored_text(),
        }),
        ExtrudeExtent::OneSide { end, reversed } => ends(ExtrudeEndsRecord::OneSide {
            end: end_record(end),
            reversed: *reversed,
        }),
        ExtrudeExtent::TwoSides { forward, backward } => ends(ExtrudeEndsRecord::TwoSides {
            forward: end_record(forward),
            backward: end_record(backward),
        }),
    }
}

fn revolve_from_record(revolve: &Revolve, start: &SolidStart) -> FeatureKindRecord {
    let extent = match &revolve.extent {
        RevolveExtent::Full
        | RevolveExtent::UpTo { .. }
        | RevolveExtent::UpToNext { .. }
        | RevolveExtent::UpToSurface { .. }
        | RevolveExtent::UpToBody { .. } => RevolveFromExtentRecord::Full,
        RevolveExtent::OneSide { angle, reversed } => RevolveFromExtentRecord::OneSide {
            angle: angle.to_stored_text(),
            reversed: *reversed,
        },
        RevolveExtent::Symmetric { angle } => RevolveFromExtentRecord::Symmetric {
            angle: angle.to_stored_text(),
        },
        RevolveExtent::TwoSides { forward, backward } => RevolveFromExtentRecord::TwoSides {
            forward: forward.to_stored_text(),
            backward: backward.to_stored_text(),
        },
    };
    let axis = match &revolve.axis {
        RevolveAxis::Sketch(line) => RevolveAxisRecord::Sketch(line.raw()),
        RevolveAxis::Model(axis) => RevolveAxisRecord::Model(Box::new(axis_record(axis))),
    };
    FeatureKindRecord::RevolveFrom(RevolveFromRecord {
        sketch: revolve.sketch.raw(),
        regions: regions_record(&revolve.regions),
        region_references: region_references_record(&revolve.regions),
        axis,
        extent,
        operation: operation_record(revolve.operation),
        start: start_record(start),
    })
}

fn sweep_path_record(path: &SweepPath) -> SweepPathRecord {
    match path {
        SweepPath::Unchosen | SweepPath::Helix { .. } => SweepPathRecord::Unchosen,
        SweepPath::Curves { sketch, curves } => SweepPathRecord::Curves {
            sketch: sketch.raw(),
            curves: curves.iter().map(|curve| curve.raw()).collect(),
        },
        SweepPath::Edges { body, edges } => SweepPathRecord::Edges {
            body: body.raw(),
            edges: edges
                .iter()
                .map(|edge| Lenient::Read(edge_record(edge)))
                .collect(),
        },
    }
}

fn sweep_record(sweep: &Sweep) -> FeatureKindRecord {
    FeatureKindRecord::Sweep(Box::new(SweepRecord {
        sketch: sweep.sketch.raw(),
        regions: regions_record(&sweep.regions),
        region_references: region_references_record(&sweep.regions),
        path: Lenient::Read(sweep_path_record(&sweep.path)),
        orientation: match sweep.orientation {
            SweepOrientation::Square => SweepOrientationRecord::Square,
            SweepOrientation::Parallel => SweepOrientationRecord::Parallel,
        },
        operation: operation_record(sweep.operation),
    }))
}

fn pipe_record(pipe: &Pipe) -> FeatureKindRecord {
    let text = Expression::to_stored_text;
    FeatureKindRecord::Pipe(Box::new(PipeRecord {
        path: Lenient::Read(sweep_path_record(&pipe.path)),
        shape: match pipe.shape {
            PipeShape::Round => PipeShapeRecord::Round,
            PipeShape::Square => PipeShapeRecord::Square,
            PipeShape::Triangle => PipeShapeRecord::Triangle,
        },
        size: text(&pipe.size),
        wall: pipe.wall.as_ref().map(text),
        bend: text(&pipe.bend),
        operation: operation_record(pipe.operation),
    }))
}

fn rib_record(rib: &Rib) -> FeatureKindRecord {
    let round = rib.ends == RibEnds::RoundArcs;

    if rib.is_drafted() || round {
        let plain = Rib {
            draft: Expression::measure(0.0, Unit::Degree),
            ends: RibEnds::Straight,
            ..rib.clone()
        };

        return FeatureKindRecord::ShapedRib(Box::new(ShapedRibRecord {
            feature: rib_record(&plain),
            draft: rib.is_drafted().then(|| rib.draft.to_stored_text()),
            ends: round.then_some(RibEndsRecord::RoundArcs),
        }));
    }
    FeatureKindRecord::Rib(Box::new(RibRecord {
        sketch: rib.sketch.raw(),
        body: rib.body.raw(),
        thickness: rib.thickness.to_stored_text(),
        side: match rib.side {
            RibSide::OneSide => RibSideRecord::OneSide,
            RibSide::OtherSide => RibSideRecord::OtherSide,
            RibSide::Symmetric => RibSideRecord::Symmetric,
        },
        direction: match rib.direction {
            RibDirection::Parallel => RibDirectionRecord::Parallel,
            RibDirection::Square => RibDirectionRecord::Square,
        },
        reversed: rib.reversed,
    }))
}

fn restore_rib(record: &RibRecord, feature: &str, issues: &mut Vec<String>) -> Rib {
    Rib {
        sketch: FeatureId::from_raw(record.sketch),
        body: FeatureId::from_raw(record.body),
        thickness: restore_value(&record.thickness, "thickness", "2 mm", feature, issues),
        side: match record.side {
            RibSideRecord::OneSide => RibSide::OneSide,
            RibSideRecord::OtherSide => RibSide::OtherSide,
            RibSideRecord::Symmetric => RibSide::Symmetric,
        },
        direction: match record.direction {
            RibDirectionRecord::Parallel => RibDirection::Parallel,
            RibDirectionRecord::Square => RibDirection::Square,
        },
        draft: Expression::measure(0.0, Unit::Degree),
        ends: RibEnds::Straight,
        reversed: record.reversed,
    }
}

fn without_helix_path(kind: &FeatureKind) -> Option<(FeatureKind, FeatureId)> {
    match kind {
        FeatureKind::Solid(SolidFeature::Sweep(sweep)) => {
            let helix = sweep.path.helix()?;
            let unchosen = Sweep {
                path: SweepPath::Unchosen,
                ..sweep.clone()
            };
            Some((FeatureKind::Solid(SolidFeature::Sweep(unchosen)), helix))
        }

        FeatureKind::Pipe(pipe) => {
            let helix = pipe.path.helix()?;
            let unchosen = Pipe {
                path: SweepPath::Unchosen,
                ..pipe.clone()
            };
            Some((FeatureKind::Pipe(unchosen), helix))
        }

        _ => None,
    }
}

fn coil_length_record(length: &CoilLength) -> CoilLengthRecord {
    let text = Expression::to_stored_text;
    match length {
        CoilLength::TurnsAndPitch { turns, pitch } => CoilLengthRecord::TurnsAndPitch {
            turns: text(turns),
            pitch: text(pitch),
        },
        CoilLength::HeightAndTurns { height, turns } => CoilLengthRecord::HeightAndTurns {
            height: text(height),
            turns: text(turns),
        },
        CoilLength::HeightAndPitch { height, pitch } => CoilLengthRecord::HeightAndPitch {
            height: text(height),
            pitch: text(pitch),
        },
    }
}

fn turning_record(turning: CoilTurning) -> CoilTurningRecord {
    match turning {
        CoilTurning::CounterClockwise => CoilTurningRecord::CounterClockwise,
        CoilTurning::Clockwise => CoilTurningRecord::Clockwise,
    }
}

fn restore_turning(record: CoilTurningRecord) -> CoilTurning {
    match record {
        CoilTurningRecord::CounterClockwise => CoilTurning::CounterClockwise,
        CoilTurningRecord::Clockwise => CoilTurning::Clockwise,
    }
}

fn starts_where_its_frame_points(start: &Expression) -> bool {
    matches!(
        start,
        Expression::Number(value) | Expression::Measure(value, _) if *value == 0.0
    )
}

fn helix_record(helix: &Helix) -> FeatureKindRecord {
    let text = Expression::to_stored_text;

    if helix.is_flat() {
        let helical = Helix {
            kind: HelixKind::Helix,
            ..helix.clone()
        };
        let record = Box::new(FlatSpiralRecord {
            feature: helix_record(&helical),
        });

        return if helix.is_progressive() || helix.has_pitch_table() {
            FeatureKindRecord::PitchedSpiral(record)
        } else {
            FeatureKindRecord::FlatSpiral(record)
        };
    }

    if !helix.pitch_table.is_empty() {
        let even = Helix {
            pitch_table: Vec::new(),
            ..helix.clone()
        };

        return FeatureKindRecord::HelixPitchTable(Box::new(HelixPitchTableRecord {
            feature: helix_record(&even),
            rows: helix
                .pitch_table
                .iter()
                .map(|row| PitchRowRecord {
                    turns: text(&row.turns),
                    pitch: text(&row.pitch),
                })
                .collect(),
        }));
    }

    if let Some(last) = &helix.final_pitch {
        let even = Helix {
            final_pitch: None,
            ..helix.clone()
        };

        return FeatureKindRecord::HelixProgressive(Box::new(HelixProgressiveRecord {
            feature: helix_record(&even),
            pitch: text(last),
        }));
    }

    if let Some(ends) = helix
        .ends
        .as_ref()
        .filter(|ends| !ends.changes_by_default())
    {
        let quick = Helix {
            ends: Some(Box::new(ClosedEnds {
                change: ClosedEnds::default().change,
                ..(**ends).clone()
            })),
            ..helix.clone()
        };

        return FeatureKindRecord::HelixEndChange(Box::new(HelixEndChangeRecord {
            feature: helix_record(&quick),
            turns: text(&ends.change),
        }));
    }

    if let Some(ends) = &helix.ends {
        let open = Helix {
            ends: None,
            ..helix.clone()
        };

        return FeatureKindRecord::HelixEnds(Box::new(HelixEndsRecord {
            feature: helix_record(&open),
            turns: text(&ends.turns),
            pitch: text(&ends.pitch),
        }));
    }

    if let Some(point) = &helix.start_point {
        let typed = Helix {
            start_point: None,
            ..helix.clone()
        };

        return FeatureKindRecord::HelixPoint(Box::new(HelixPointRecord {
            feature: helix_record(&typed),
            point: Lenient::Read(point_record(point)),
        }));
    }

    if !starts_where_its_frame_points(&helix.start) {
        let plain = Helix {
            start: Expression::measure(0.0, Unit::Degree),
            ..helix.clone()
        };

        return FeatureKindRecord::HelixStart(Box::new(HelixStartRecord {
            feature: helix_record(&plain),
            start: text(&helix.start),
        }));
    }
    FeatureKindRecord::Helix(Box::new(HelixRecord {
        axis: Lenient::Read(axis_record(&helix.axis)),
        reversed: helix.reversed,
        diameter: text(&helix.diameter),
        length: coil_length_record(&helix.length),
        taper: text(&helix.taper),
        turning: turning_record(helix.turning),
    }))
}

fn restore_coil_length(
    record: &CoilLengthRecord,
    feature: &str,
    issues: &mut Vec<String>,
) -> CoilLength {
    let mut value = |text: &str, what: &str, fallback: &str| {
        restore_value(text, what, fallback, feature, issues)
    };
    match record {
        CoilLengthRecord::TurnsAndPitch { turns, pitch } => CoilLength::TurnsAndPitch {
            turns: value(turns, "turns", "5"),
            pitch: value(pitch, "pitch", "5 mm"),
        },
        CoilLengthRecord::HeightAndTurns { height, turns } => CoilLength::HeightAndTurns {
            height: value(height, "height", "25 mm"),
            turns: value(turns, "turns", "5"),
        },
        CoilLengthRecord::HeightAndPitch { height, pitch } => CoilLength::HeightAndPitch {
            height: value(height, "height", "25 mm"),
            pitch: value(pitch, "pitch", "5 mm"),
        },
    }
}

fn restore_winding_axis(
    record: &Lenient<AxisReferenceRecord>,
    feature: &str,
    issues: &mut Vec<String>,
) -> AxisReference {
    match record {
        Lenient::Read(axis) => restore_axis(axis),
        Lenient::Unreadable(_) => None,
    }
    .unwrap_or_else(|| {
        issues.push(format!(
            "The axis “{feature}” winds around could not be read, so it is the Z axis."
        ));
        AxisReference::Principal(PrincipalAxis::Z)
    })
}

fn restore_helix(record: &HelixRecord, feature: &str, issues: &mut Vec<String>) -> Helix {
    let length = restore_coil_length(&record.length, feature, issues);
    let diameter = restore_value(&record.diameter, "diameter", "20 mm", feature, issues);
    let taper = restore_value(&record.taper, "taper angle", "0 deg", feature, issues);
    Helix {
        kind: HelixKind::Helix,
        axis: restore_winding_axis(&record.axis, feature, issues),
        reversed: record.reversed,
        diameter,
        length,
        taper,
        turning: restore_turning(record.turning),
        start: Expression::measure(0.0, Unit::Degree),
        start_point: None,
        ends: None,
        final_pitch: None,
        pitch_table: Vec::new(),
    }
}

fn coil_record(coil: &Coil) -> FeatureKindRecord {
    let text = Expression::to_stored_text;
    FeatureKindRecord::Coil(Box::new(CoilRecord {
        axis: Lenient::Read(axis_record(&coil.axis)),
        reversed: coil.reversed,
        diameter: text(&coil.diameter),
        length: coil_length_record(&coil.length),
        shape: match coil.shape {
            CoilShape::Round => CoilShapeRecord::Round,
            CoilShape::Square => CoilShapeRecord::Square,
        },
        size: text(&coil.size),
        placement: match coil.placement {
            CoilPlacement::Inside => CoilPlacementRecord::Inside,
            CoilPlacement::Centred => CoilPlacementRecord::Centred,
            CoilPlacement::Outside => CoilPlacementRecord::Outside,
        },
        taper: text(&coil.taper),
        turning: turning_record(coil.turning),
        operation: operation_record(coil.operation),
    }))
}

fn restore_coil(record: &CoilRecord, feature: &str, issues: &mut Vec<String>) -> Coil {
    let length = restore_coil_length(&record.length, feature, issues);
    let mut value = |text: &str, what: &str, fallback: &str| {
        restore_value(text, what, fallback, feature, issues)
    };

    let diameter = value(&record.diameter, "diameter", "20 mm");
    let size = value(&record.size, "section size", "2 mm");
    let taper = value(&record.taper, "taper angle", "0 deg");
    let axis = restore_winding_axis(&record.axis, feature, issues);
    Coil {
        axis,
        reversed: record.reversed,
        diameter,
        length,
        shape: match record.shape {
            CoilShapeRecord::Round => CoilShape::Round,
            CoilShapeRecord::Square => CoilShape::Square,
        },
        size,
        placement: match record.placement {
            CoilPlacementRecord::Inside => CoilPlacement::Inside,
            CoilPlacementRecord::Centred => CoilPlacement::Centred,
            CoilPlacementRecord::Outside => CoilPlacement::Outside,
        },
        taper,
        turning: restore_turning(record.turning),
        operation: restore_operation(record.operation),
    }
}

fn loft_record(loft: &Loft) -> FeatureKindRecord {
    if loft.has_ends_shaped() {
        let open = Loft {
            closed: false,
            square_start: None,
            square_end: None,
            ..loft.clone()
        };

        return FeatureKindRecord::LoftEnds(Box::new(LoftEndsRecord {
            feature: loft_record(&open),
            closed: loft.closed,
            start: loft.square_start.as_ref().map(Expression::to_stored_text),
            end: loft.square_end.as_ref().map(Expression::to_stored_text),
        }));
    }
    FeatureKindRecord::Loft(Box::new(LoftRecord {
        profiles: loft
            .profiles
            .iter()
            .map(|section| {
                Lenient::Read(LoftProfileRecord {
                    sketch: section.sketch.raw(),
                    region: section
                        .region
                        .as_ref()
                        .map(|region| hex(region.key().digest())),
                    reference: section
                        .region
                        .as_ref()
                        .filter(|region| region_reference_captured(region))
                        .map(|region| Lenient::Read(region_reference_record(region))),
                })
            })
            .collect(),
        end: loft
            .end
            .as_ref()
            .map(|end| Lenient::Read(point_record(end))),
        skin: match loft.skin {
            LoftSkin::Smooth => LoftSkinRecord::Smooth,
            LoftSkin::Ruled => LoftSkinRecord::Ruled,
        },
        operation: operation_record(loft.operation),
    }))
}

fn restore_loft_section(record: &LoftProfileRecord) -> Option<LoftSection> {
    let region = match &record.region {
        None => None,

        Some(key) => {
            let key = RegionKey::from_digest(restore_digest(key)?);
            let reference = match &record.reference {
                Some(Lenient::Read(reference)) => Some(reference),
                Some(Lenient::Unreadable(_)) | None => None,
            };
            Some(restore_region_reference(key, reference))
        }
    };
    Some(LoftSection {
        sketch: FeatureId::from_raw(record.sketch),
        region,
    })
}

fn restore_loft(record: &LoftRecord, feature: &str, issues: &mut Vec<String>) -> Loft {
    let profiles: Vec<LoftSection> = record
        .profiles
        .iter()
        .filter_map(|profile| match profile {
            Lenient::Read(profile) => restore_loft_section(profile),
            Lenient::Unreadable(_) => None,
        })
        .collect();

    if profiles.len() < record.profiles.len() {
        issues.push(format!(
            "Some profiles of “{feature}” could not be read and were left out."
        ));
    }

    let end = record.end.as_ref().and_then(|end| {
        let read = match end {
            Lenient::Read(end) => restore_point(end),
            Lenient::Unreadable(_) => None,
        };

        if read.is_none() {
            issues.push(format!(
                "The end point of “{feature}” could not be read, so it ends at its last profile."
            ));
        }
        read
    });
    Loft {
        profiles,
        end,
        skin: match record.skin {
            LoftSkinRecord::Smooth => LoftSkin::Smooth,
            LoftSkinRecord::Ruled => LoftSkin::Ruled,
        },
        closed: false,
        square_start: None,
        square_end: None,
        operation: restore_operation(record.operation),
    }
}

fn restore_pipe(record: &PipeRecord, feature: &str, issues: &mut Vec<String>) -> Pipe {
    Pipe {
        path: restore_sweep_path(&record.path, feature, issues),
        shape: match record.shape {
            PipeShapeRecord::Round => PipeShape::Round,
            PipeShapeRecord::Square => PipeShape::Square,
            PipeShapeRecord::Triangle => PipeShape::Triangle,
        },
        size: restore_value(&record.size, "size", "10 mm", feature, issues),
        wall: record
            .wall
            .as_ref()
            .map(|wall| restore_value(wall, "wall thickness", "1 mm", feature, issues)),
        bend: restore_value(&record.bend, "bend radius", "0 mm", feature, issues),
        operation: restore_operation(record.operation),
    }
}

fn restore_sweep_path(
    record: &Lenient<SweepPathRecord>,
    feature: &str,
    issues: &mut Vec<String>,
) -> SweepPath {
    match record {
        Lenient::Read(SweepPathRecord::Unchosen) => SweepPath::Unchosen,
        Lenient::Read(SweepPathRecord::Curves { sketch, curves }) => SweepPath::Curves {
            sketch: FeatureId::from_raw(*sketch),
            curves: curves.iter().copied().map(EntityId::from_raw).collect(),
        },

        Lenient::Read(SweepPathRecord::Edges { body, edges }) => {
            let read: Vec<EdgeReference> = edges
                .iter()
                .filter_map(|edge| match edge {
                    Lenient::Read(edge) => restore_edge(edge),
                    Lenient::Unreadable(_) => None,
                })
                .collect();

            if read.len() < edges.len() {
                issues.push(format!(
                    "Some edges of the path of “{feature}” could not be read and were left out."
                ));
            }
            SweepPath::Edges {
                body: FeatureId::from_raw(*body),
                edges: read,
            }
        }

        Lenient::Unreadable(_) => {
            issues.push(format!(
                "The path of “{feature}” could not be read, so it has no path until one is \
                 chosen again."
            ));
            SweepPath::Unchosen
        }
    }
}

fn restore_sweep(record: &SweepRecord, feature: &str, issues: &mut Vec<String>) -> Sweep {
    Sweep {
        sketch: FeatureId::from_raw(record.sketch),
        regions: restore_regions(&record.regions, &record.region_references, feature, issues),
        path: restore_sweep_path(&record.path, feature, issues),
        orientation: match record.orientation {
            SweepOrientationRecord::Square => SweepOrientation::Square,
            SweepOrientationRecord::Parallel => SweepOrientation::Parallel,
        },
        twist: untwisted(),
        scale: unscaled(),
        shape_law: Vec::new(),
        operation: restore_operation(record.operation),
        other_bodies: Vec::new(),
    }
}

fn revolve_record(revolve: &Revolve) -> FeatureKindRecord {
    let (sketch, regions, region_references, operation) = (
        revolve.sketch.raw(),
        regions_record(&revolve.regions),
        region_references_record(&revolve.regions),
        operation_record(revolve.operation),
    );

    if let Some(start) = &revolve.start {
        return revolve_from_record(revolve, start);
    }

    let axis = match &revolve.axis {
        RevolveAxis::Sketch(line) => RevolveAxisRecord::Sketch(line.raw()),
        RevolveAxis::Model(axis) => RevolveAxisRecord::Model(Box::new(axis_record(axis))),
    };
    let extent = match &revolve.extent {
        RevolveExtent::Full
        | RevolveExtent::UpTo { .. }
        | RevolveExtent::UpToNext { .. }
        | RevolveExtent::UpToSurface { .. }
        | RevolveExtent::UpToBody { .. } => RevolveExtentRecord::Full,
        RevolveExtent::OneSide { angle, reversed } => RevolveExtentRecord::OneSide {
            angle: angle.to_stored_text(),
            reversed: *reversed,
        },
        RevolveExtent::Symmetric { angle } => RevolveExtentRecord::Symmetric {
            angle: angle.to_stored_text(),
        },

        RevolveExtent::TwoSides { forward, backward } => {
            return FeatureKindRecord::RevolveTwoAngles(RevolveTwoAnglesRecord {
                sketch,
                regions,
                region_references,
                axis,
                forward: forward.to_stored_text(),
                backward: backward.to_stored_text(),
                operation,
            });
        }
    };
    FeatureKindRecord::Revolve(RevolveRecord {
        sketch,
        regions,
        region_references,
        axis,
        extent,
        operation,
    })
}

fn tapped_thread_record(thread: &TappedThread) -> Option<TappedThreadRecord> {
    (*thread != TappedThread::default()).then(|| TappedThreadRecord {
        class: thread.class.map(|class| class.id().to_owned()),
        left_handed: thread.hand == ThreadHand::Left,
        depth: thread.depth.as_ref().map(Expression::to_stored_text),
        modelled: thread.form == ThreadForm::Modelled,
    })
}

fn restore_tapped_thread(
    record: Option<&TappedThreadRecord>,
    feature: &str,
    issues: &mut Vec<String>,
) -> TappedThread {
    let Some(record) = record else {
        return TappedThread::default();
    };
    let class = record.class.as_ref().and_then(|id| {
        let class = ThreadFamily::MetricCoarse
            .classes(ThreadSide::Internal)
            .iter()
            .copied()
            .find(|class| class.id() == id);

        if class.is_none() {
            issues.push(format!(
                "The thread class of “{feature}” ({id}) could not be read, so its tapped thread \
                 is class {}.",
                ThreadFamily::MetricCoarse
                    .default_class(ThreadSide::Internal)
                    .id()
            ));
        }
        class
    });
    TappedThread {
        class,
        hand: if record.left_handed {
            ThreadHand::Left
        } else {
            ThreadHand::Right
        },
        depth: record
            .depth
            .as_ref()
            .map(|depth| restore_value(depth, "thread depth", "10 mm", feature, issues)),
        form: form_of(record.modelled),
    }
}

fn hole_up_to_record(hole: &Hole) -> Option<FeatureKindRecord> {
    let end = match &hole.depth {
        HoleDepth::UpToNext { .. } => HoleEndRecord::UpToNext,

        HoleDepth::UpToFace { target, .. } => {
            HoleEndRecord::UpToFace(plane_reference_record(target))
        }

        HoleDepth::Blind(_) | HoleDepth::ThroughAll => return None,
    };
    let through = Hole {
        depth: HoleDepth::ThroughAll,
        ..hole.clone()
    };
    Some(FeatureKindRecord::HoleUpTo(Box::new(HoleUpToRecord {
        feature: hole_record(&through),
        end: Lenient::Read(end),
        offset: hole.depth.offset().map(Expression::to_stored_text),
    })))
}

fn hole_record(hole: &Hole) -> FeatureKindRecord {
    let record = HoleRecord {
        sketch: hole.sketch.raw(),
        body: hole.body.raw(),
        diameter: hole.diameter.to_stored_text(),
        depth: match &hole.depth {
            HoleDepth::Blind(depth) => HoleDepthRecord::Blind(depth.to_stored_text()),

            HoleDepth::ThroughAll | HoleDepth::UpToNext { .. } | HoleDepth::UpToFace { .. } => {
                HoleDepthRecord::ThroughAll
            }
        },
        style: match &hole.style {
            HoleStyle::Plain => HoleStyleRecord::Plain,
            HoleStyle::Counterbore { diameter, depth } => HoleStyleRecord::Counterbore {
                diameter: diameter.to_stored_text(),
                depth: depth.to_stored_text(),
            },
            HoleStyle::Countersink { diameter, angle } => HoleStyleRecord::Countersink {
                diameter: diameter.to_stored_text(),
                angle: angle.to_stored_text(),
            },
            HoleStyle::Stepped(steps) => match steps.first() {
                Some(top) => HoleStyleRecord::Counterbore {
                    diameter: top.diameter.to_stored_text(),
                    depth: top.depth.to_stored_text(),
                },
                None => HoleStyleRecord::Plain,
            },
        },
        reversed: hole.reversed,
        slot: match &hole.shape {
            HoleShape::Round => None,
            HoleShape::Slot { length, angle } => Some(SlotRecord {
                length: length.to_stored_text(),
                angle: angle.to_stored_text(),
            }),
        },
        standard: hole.standard.map(|standard| HoleStandardRecord {
            size: standard.size.name().to_owned(),
            fit: standard.fit.id().to_owned(),
        }),
        thread: tapped_thread_record(&hole.thread),
    };
    let feature = match hole.sizing {
        HoleSizing::Typed => FeatureKindRecord::Hole(record),
        HoleSizing::Circles => FeatureKindRecord::HoleByCircles(record),
        HoleSizing::CirclesAndHeads => FeatureKindRecord::HoleScaledByCircles(record),
    };
    let feature = match &hole.style {
        HoleStyle::Stepped(steps) => FeatureKindRecord::SteppedHole(Box::new(SteppedHoleRecord {
            feature,
            steps: steps
                .iter()
                .map(|step| HoleStepRecord {
                    diameter: step.diameter.to_stored_text(),
                    depth: step.depth.to_stored_text(),
                })
                .collect(),
        })),
        HoleStyle::Plain | HoleStyle::Counterbore { .. } | HoleStyle::Countersink { .. } => feature,
    };
    match &hole.bottom {
        HoleBottom::Flat => feature,

        HoleBottom::DrillPoint(angle) => {
            FeatureKindRecord::DrillPointHole(Box::new(DrillPointHoleRecord {
                feature,
                angle: angle.to_stored_text(),
            }))
        }
    }
}

fn pattern_record(pattern: &Pattern) -> FeatureKindRecord {
    let body = pattern.body.raw();
    let skipped: Vec<[u32; 2]> = pattern.skipped.iter().copied().collect();

    let record = match &pattern.kind {
        PatternKind::Linear { first, second } => grid_pattern_record(
            PatternShapeRecord::Linear(Box::new(LinearPatternRecord {
                body,
                first: direction_record(first),
                second: second.as_ref().map(direction_record),
            })),
            skipped,
        ),
        PatternKind::Circular(circular) => grid_pattern_record(
            PatternShapeRecord::Circular(Box::new(CircularPatternRecord {
                body,
                axis: circular.axis.as_ref().map(axis_record),
                count: circular.count.to_stored_text(),
                angle: circular.angle.to_stored_text(),
                reversed: circular.reversed,
            })),
            skipped,
        ),
        PatternKind::Curve(curve) => match &curve.path {
            CurvePatternPath::Sketch(sketch) => {
                FeatureKindRecord::CurvePattern(Box::new(CurvePatternRecord {
                    body,
                    sketch: sketch.raw(),
                    count: curve.count.to_stored_text(),
                    spacing: curve.spacing.to_stored_text(),
                    distance: curve.measured == CurveSpacing::Distance,
                    follow: curve.orientation == CopyOrientation::Following,
                    reversed: curve.reversed,
                    skipped,
                }))
            }

            CurvePatternPath::Edges {
                body: path_body,
                edges,
            } => FeatureKindRecord::EdgeCurvePattern(Box::new(EdgeCurvePatternRecord {
                body,
                path_body: path_body.raw(),
                edges: edges
                    .iter()
                    .map(|edge| Lenient::Read(edge_record(edge)))
                    .collect(),
                count: curve.count.to_stored_text(),
                spacing: curve.spacing.to_stored_text(),
                distance: curve.measured == CurveSpacing::Distance,
                follow: curve.orientation == CopyOrientation::Following,
                reversed: curve.reversed,
                skipped,
            })),
        },

        PatternKind::Points(points) => {
            FeatureKindRecord::PointPattern(Box::new(PointPatternRecord {
                body,
                sketch: points.sketch.raw(),
                base: Lenient::Read(point_record(&points.base)),
                skipped,
            }))
        }
    };
    let record = match pattern.outcome {
        PatternOutcome::AddToBody => record,

        PatternOutcome::NewBodies => {
            FeatureKindRecord::PatternNewBodies(Box::new(PatternNewBodiesRecord {
                feature: record,
            }))
        }
    };

    if pattern.repeated.is_empty() {
        return record;
    }
    FeatureKindRecord::FeaturePattern(Box::new(FeaturePatternRecord {
        feature: record,
        repeated: pattern
            .repeated
            .iter()
            .map(|feature| feature.raw())
            .collect(),
    }))
}

fn grid_pattern_record(shape: PatternShapeRecord, skipped: Vec<[u32; 2]>) -> FeatureKindRecord {
    let total = match &shape {
        PatternShapeRecord::Linear(linear) => std::iter::once(&linear.first)
            .chain(&linear.second)
            .any(|direction| direction.total),
        PatternShapeRecord::Circular(_) => false,
    };
    match (shape, skipped.is_empty() && !total) {
        (PatternShapeRecord::Linear(linear), true) => FeatureKindRecord::LinearPattern(linear),

        (PatternShapeRecord::Circular(circular), true) => {
            FeatureKindRecord::CircularPattern(circular)
        }

        (shape, false) => FeatureKindRecord::Pattern(Box::new(PatternRecord { shape, skipped })),
    }
}

fn mirror_record(mirror: &Mirror) -> FeatureKindRecord {
    let body = mirror.body.raw();
    let plane = Lenient::Read(plane_reference_record(&mirror.plane));

    let whole = match mirror.outcome {
        MirrorOutcome::NewBody => {
            FeatureKindRecord::MirrorNewBody(MirrorNewBodyRecord { body, plane })
        }

        outcome => FeatureKindRecord::Mirror(MirrorRecord {
            body,
            plane,
            keep_original: outcome.keeps_original(),
        }),
    };
    let whole = if mirror.more_bodies.is_empty() {
        whole
    } else {
        FeatureKindRecord::MirrorSeveral(Box::new(MirrorSeveralRecord {
            feature: whole,
            bodies: mirror.more_bodies.iter().map(|body| body.raw()).collect(),
        }))
    };
    let features = if mirror.mirrored.is_empty() {
        whole
    } else {
        FeatureKindRecord::FeatureMirror(Box::new(FeatureMirrorRecord {
            feature: whole,
            mirrored: mirror
                .mirrored
                .iter()
                .map(|feature| feature.raw())
                .collect(),
        }))
    };

    if mirror.faces.is_empty() {
        return features;
    }
    FeatureKindRecord::FaceMirror(Box::new(FaceMirrorRecord {
        feature: features,
        faces: mirror
            .faces
            .iter()
            .map(|face| Lenient::Read(face_record(face)))
            .collect(),
    }))
}

fn direction_record(direction: &LinearDirection) -> DirectionRecord {
    DirectionRecord {
        axis: axis_record(&direction.axis),
        count: direction.count.to_stored_text(),
        spacing: direction.spacing.to_stored_text(),
        reversed: direction.reversed,
        total: direction.measured == LinearSpacing::Total,
    }
}

pub(crate) fn edge_record(edge: &EdgeReference) -> EdgeRecord {
    let [first, second] = edge.faces();
    let [from, to] = edge.ends();
    EdgeRecord {
        name: hex(edge.name().digest()),
        faces: [hex(first.digest()), hex(second.digest())],
        ends: [hex(from.digest()), hex(to.digest())],
        origins: edge
            .origins()
            .iter()
            .any(Option::is_some)
            .then(|| edge.origins().map(|origin| origin.map(origin_record))),
        copies: edge
            .origins()
            .iter()
            .flatten()
            .any(|origin| origin.copy().is_some())
            .then(|| {
                edge.origins()
                    .map(|origin| origin.as_ref().and_then(copy_record))
            }),
        rank: edge.rank(),
    }
}

fn regions_record(regions: &RegionChoice) -> RegionsRecord {
    match regions {
        RegionChoice::All => RegionsRecord::All,
        RegionChoice::Chosen(references) => RegionsRecord::Chosen(
            references
                .iter()
                .map(|reference| hex(reference.key().digest()))
                .collect(),
        ),
    }
}

fn region_reference_captured(reference: &RegionReference) -> bool {
    !reference.boundary().is_empty() || reference.anchor().is_some()
}

fn region_reference_record(reference: &RegionReference) -> RegionReferenceRecord {
    RegionReferenceRecord {
        boundary: reference
            .boundary()
            .iter()
            .map(|piece| BoundaryPieceRecord {
                entity: piece.entity,
                side: match piece.side {
                    Side::Left => SideRecord::Left,
                    Side::Right => SideRecord::Right,
                },
                piece: hex(piece.piece),
            })
            .collect(),
        anchor: reference.anchor().map(|anchor| anchor.to_array()),
    }
}

fn region_references_record(regions: &RegionChoice) -> RegionReferencesRecord {
    let RegionChoice::Chosen(references) = regions else {
        return None;
    };
    references.iter().any(region_reference_captured).then(|| {
        references
            .iter()
            .map(|reference| Lenient::Read(region_reference_record(reference)))
            .collect()
    })
}

fn operation_record(operation: BodyOperation) -> OperationRecord {
    match operation {
        BodyOperation::NewBody => OperationRecord::NewBody,
        BodyOperation::Add(body) => OperationRecord::Add(body.raw()),
        BodyOperation::Remove(body) => OperationRecord::Remove(body.raw()),
        BodyOperation::Intersect(body) => OperationRecord::Intersect(body.raw()),
    }
}

pub(crate) fn plane_record(plane: Plane) -> PlaneRecord {
    PlaneRecord {
        origin: plane.origin().to_array(),
        normal: plane.normal().to_array(),
        x_axis: plane.x_axis().to_array(),
    }
}

pub(crate) fn hex(digest: u128) -> String {
    format!("{digest:032x}")
}

fn principal_plane_record(plane: PrincipalPlane) -> PrincipalPlaneRecord {
    match plane {
        PrincipalPlane::Xy => PrincipalPlaneRecord::Xy,
        PrincipalPlane::Xz => PrincipalPlaneRecord::Xz,
        PrincipalPlane::Yz => PrincipalPlaneRecord::Yz,
    }
}

fn principal_axis_record(axis: PrincipalAxis) -> PrincipalAxisRecord {
    match axis {
        PrincipalAxis::X => PrincipalAxisRecord::X,
        PrincipalAxis::Y => PrincipalAxisRecord::Y,
        PrincipalAxis::Z => PrincipalAxisRecord::Z,
    }
}

fn principal_geometry_record(geometry: PrincipalGeometry) -> PrincipalGeometryRecord {
    match geometry {
        PrincipalGeometry::Origin => PrincipalGeometryRecord::Origin,
        PrincipalGeometry::Axis(axis) => PrincipalGeometryRecord::Axis(principal_axis_record(axis)),

        PrincipalGeometry::Plane(plane) => {
            PrincipalGeometryRecord::Plane(principal_plane_record(plane))
        }
    }
}

pub(crate) fn principal_record(document: &Document) -> Option<PrincipalRecord> {
    let set_to = |showing| {
        document
            .principal_set_to(showing)
            .map(principal_geometry_record)
            .collect::<Vec<_>>()
    };
    let hidden = set_to(PrincipalShowing::Hidden);
    let shown = set_to(PrincipalShowing::Shown);
    (!hidden.is_empty() || !shown.is_empty()).then_some(PrincipalRecord { hidden, shown })
}

fn properties_record_of(properties: &ModelProperties) -> PropertiesRecord {
    PropertiesRecord {
        title: properties.title.clone(),
        part_number: properties.part_number.clone(),
        revision: properties.revision.clone(),
        author: properties.author.clone(),
        organisation: properties.organisation.clone(),
        description: properties.description.clone(),
        notes: properties.notes.clone(),
    }
}

pub(crate) fn properties_record(document: &Document) -> Option<PropertiesRecord> {
    let properties = document.properties();
    (!properties.is_empty()).then(|| properties_record_of(properties))
}

pub(crate) fn restore_properties(
    record: PropertiesRecord,
    issues: &mut Vec<String>,
) -> ModelProperties {
    let mut properties = ModelProperties {
        title: record.title,
        part_number: record.part_number,
        revision: record.revision,
        author: record.author,
        organisation: record.organisation,
        description: record.description,
        notes: record.notes,
    }
    .normalized();

    for property in ModelProperty::ALL {
        let field = properties.get_mut(property);
        let limit = property.max_chars();

        if field.chars().count() > limit {
            *field = field
                .chars()
                .take(limit)
                .collect::<String>()
                .trim_end()
                .to_owned();
            issues.push(format!(
                "The model's {} was longer than {limit} characters, so its end was cut off.",
                property.in_sentence()
            ));
        }
    }
    properties
}

fn view_record_of(view: &SavedView) -> ViewRecord {
    ViewRecord {
        target: view.target.to_array(),
        orientation: view.orientation.to_array(),
        distance: view.distance,
    }
}

fn saved_view_of(record: ViewRecord) -> SavedView {
    SavedView {
        target: Point3::from_array(record.target),
        orientation: Rotation3::from_array(record.orientation),
        distance: record.distance,
    }
}

fn views_record_of(views: &SavedViews) -> ViewsRecord {
    ViewsRecord {
        named: views
            .named
            .iter()
            .map(|named| {
                Lenient::Read(NamedViewRecord {
                    name: named.name.clone(),
                    view: view_record_of(&named.view),
                })
            })
            .collect(),
        home: views
            .home
            .as_ref()
            .map(|home| Lenient::Read(view_record_of(home))),
    }
}

pub(crate) fn owner_record(owner: &ParameterOwner) -> OwnerRecord {
    match owner {
        ParameterOwner::Feature { feature, value } => OwnerRecord::Feature {
            feature: feature.raw(),
            value: value.clone(),
        },
        ParameterOwner::Dimension { sketch, constraint } => OwnerRecord::Dimension {
            sketch: sketch.raw(),
            constraint: constraint.raw(),
        },
    }
}

pub(crate) fn restore_owner(record: OwnerRecord) -> ParameterOwner {
    match record {
        OwnerRecord::Feature { feature, value } => ParameterOwner::Feature {
            feature: FeatureId::from_raw(feature),
            value,
        },
        OwnerRecord::Dimension { sketch, constraint } => ParameterOwner::Dimension {
            sketch: FeatureId::from_raw(sketch),
            constraint: ConstraintId::from_raw(constraint),
        },
    }
}

pub(crate) fn named_values_record(document: &Document) -> Option<NamedValuesRecord> {
    let values: Vec<Lenient<NamedValueRecord>> = document
        .parameters()
        .iter()
        .filter_map(|parameter| {
            parameter.owner.as_ref().map(|owner| {
                Lenient::Read(NamedValueRecord {
                    parameter: parameter.id().raw(),
                    owner: owner_record(owner),
                })
            })
        })
        .collect();
    (!values.is_empty()).then_some(NamedValuesRecord { values })
}

pub(crate) fn views_record(document: &Document) -> Option<ViewsRecord> {
    let views = document.saved_views();
    (!views.is_empty()).then(|| views_record_of(views))
}

fn fitting_view_name(name: &str, taken: &SavedViews, issues: &mut Vec<String>) -> String {
    let mut name = view_name(name);

    if name.is_empty() {
        let numbered = taken.unused_name();

        issues.push(format!(
            "A saved view had no name, so it is called “{numbered}”."
        ));
        return numbered;
    }

    if name.chars().count() > MAX_VIEW_NAME_CHARS {
        name = name
            .chars()
            .take(MAX_VIEW_NAME_CHARS)
            .collect::<String>()
            .trim_end()
            .to_owned();
        issues.push(format!(
            "The name of the saved view “{name}” was longer than {MAX_VIEW_NAME_CHARS} characters, \
             so its end was cut off."
        ));
    }

    if !taken.is_taken(&name) {
        return name;
    }

    let room = MAX_VIEW_NAME_CHARS - 6;
    let base: String = name.chars().take(room).collect();
    let numbered = (2..)
        .map(|number| format!("{base} {number}"))
        .find(|candidate| !taken.is_taken(candidate))
        .unwrap_or_else(|| name.clone());

    issues.push(format!(
        "Two saved views were called “{name}”, so one is called “{numbered}”."
    ));
    numbered
}

pub(crate) fn restore_views(record: ViewsRecord, issues: &mut Vec<String>) -> SavedViews {
    let mut views = SavedViews::default();

    for named in record.named {
        let Lenient::Read(named) = named else {
            issues.push("A saved view could not be read, so it was left out.".to_owned());
            continue;
        };

        if views.named.len() >= MAX_SAVED_VIEWS {
            issues.push(format!(
                "A model keeps at most {MAX_SAVED_VIEWS} saved views, so the rest were left out."
            ));
            break;
        }

        let view = saved_view_of(named.view);

        if !view.is_usable() {
            issues.push(format!(
                "The saved view “{}” is not a view the camera can show, so it was left out.",
                named.name
            ));
            continue;
        }

        let name = fitting_view_name(&named.name, &views, issues);

        views.named.push(NamedView {
            name,
            view: view.normalized(),
        });
    }

    views.home = match record.home {
        None => None,

        Some(Lenient::Read(home)) => {
            let home = saved_view_of(home);

            if !home.is_usable() {
                issues.push(format!(
                    "The {HOME_VIEW_NAME} view is not a view the camera can show, so the default \
                     one is used."
                ));
            }
            home.is_usable().then(|| home.normalized())
        }

        Some(Lenient::Unreadable(_)) => {
            issues.push(format!(
                "The {HOME_VIEW_NAME} view could not be read, so the default one is used."
            ));
            None
        }
    };
    views
}

pub(crate) fn suppressed_record(document: &Document) -> Option<SuppressedRecord> {
    let features: Vec<u64> = document
        .features()
        .filter(|feature| feature.suppressed)
        .map(|feature| feature.id().raw())
        .collect();
    (!features.is_empty()).then_some(SuppressedRecord { features })
}

pub(crate) fn rollback_record(document: &Document) -> Option<RollbackRecord> {
    match document.rollback_bar() {
        RollbackBar::AtEnd => None,
        RollbackBar::Before(feature) => Some(RollbackRecord {
            before: feature.raw(),
        }),
    }
}

fn restore_rollback(before: Option<u64>) -> RollbackBar {
    before.map_or(RollbackBar::AtEnd, |feature| {
        RollbackBar::Before(FeatureId::from_raw(feature))
    })
}

fn restore_principal_plane(record: PrincipalPlaneRecord) -> PrincipalPlane {
    match record {
        PrincipalPlaneRecord::Xy => PrincipalPlane::Xy,
        PrincipalPlaneRecord::Xz => PrincipalPlane::Xz,
        PrincipalPlaneRecord::Yz => PrincipalPlane::Yz,
    }
}

fn restore_principal_axis(record: PrincipalAxisRecord) -> PrincipalAxis {
    match record {
        PrincipalAxisRecord::X => PrincipalAxis::X,
        PrincipalAxisRecord::Y => PrincipalAxis::Y,
        PrincipalAxisRecord::Z => PrincipalAxis::Z,
    }
}

pub(crate) fn restore_principal(record: PrincipalGeometryRecord) -> PrincipalGeometry {
    match record {
        PrincipalGeometryRecord::Origin => PrincipalGeometry::Origin,

        PrincipalGeometryRecord::Axis(axis) => {
            PrincipalGeometry::Axis(restore_principal_axis(axis))
        }

        PrincipalGeometryRecord::Plane(plane) => {
            PrincipalGeometry::Plane(restore_principal_plane(plane))
        }
    }
}

pub(crate) fn plane_reference_record(reference: &PlaneReference) -> PlaneReferenceRecord {
    match reference {
        PlaneReference::Principal(plane) => {
            PlaneReferenceRecord::Principal(principal_plane_record(*plane))
        }

        PlaneReference::Datum(feature) => PlaneReferenceRecord::Datum(feature.raw()),

        PlaneReference::Face(attachment) => {
            PlaneReferenceRecord::Face(attachment_record(attachment))
        }

        PlaneReference::Frame { frame, plane } => {
            PlaneReferenceRecord::Frame(frame_plane_record(*frame, *plane))
        }
    }
}

fn frame_plane_record(frame: FeatureId, plane: PrincipalPlane) -> FramePlaneRecord {
    FramePlaneRecord {
        frame: frame.raw(),
        plane: principal_plane_record(plane),
    }
}

fn station_record(station: &CurveStation) -> CurveStationRecord {
    CurveStationRecord {
        body: station.body.raw(),
        edge: edge_record(&station.edge),
        distance: station.distance.to_stored_text(),
    }
}

fn point_record(reference: &PointReference) -> PointReferenceRecord {
    match reference {
        PointReference::Origin => PointReferenceRecord::Origin,
        PointReference::Datum(feature) => PointReferenceRecord::Datum(feature.raw()),
        PointReference::Vertex { body, vertex } => PointReferenceRecord::Vertex {
            body: body.raw(),
            vertex: hex(vertex.digest()),
        },
        PointReference::Centre { body, edge } => PointReferenceRecord::Centre {
            body: body.raw(),
            edge: Box::new(edge_record(edge)),
        },
        PointReference::SurfaceCentre { body, face } => PointReferenceRecord::SurfaceCentre {
            body: body.raw(),
            face: face_record(face),
        },
        PointReference::Sketch { sketch, entity } => PointReferenceRecord::Sketch {
            sketch: sketch.raw(),
            entity: entity.raw(),
        },
        PointReference::Frame(frame) => PointReferenceRecord::Frame(frame.raw()),
    }
}

fn axis_record(reference: &AxisReference) -> AxisReferenceRecord {
    match reference {
        AxisReference::Principal(axis) => {
            AxisReferenceRecord::Principal(principal_axis_record(*axis))
        }

        AxisReference::Datum(feature) => AxisReferenceRecord::Datum(feature.raw()),
        AxisReference::Edge { body, edge } => AxisReferenceRecord::Edge {
            body: body.raw(),
            edge: edge_record(edge),
        },
        AxisReference::Face { body, face } => AxisReferenceRecord::Face {
            body: body.raw(),
            face: face_record(face),
        },
        AxisReference::Sketch { sketch, entity } => AxisReferenceRecord::SketchLine {
            sketch: sketch.raw(),
            entity: entity.raw(),
        },
        AxisReference::Frame { frame, axis } => AxisReferenceRecord::Frame {
            frame: frame.raw(),
            axis: principal_axis_record(*axis),
        },
    }
}

pub(crate) fn face_record(face: &FaceReference) -> FaceRecord {
    FaceRecord {
        face: hex(face.name().digest()),
        origin: face.origin().map(origin_record),
        neighbours: face
            .neighbours()
            .iter()
            .map(|name| hex(name.digest()))
            .collect(),
        copy: face.origin().and_then(|origin| copy_record(&origin)),
    }
}

fn copy_record(origin: &FaceOrigin) -> Option<CopyRecord> {
    origin.copy().map(|copy| CopyRecord {
        pattern: copy.pattern,
        index: copy.index,
    })
}

fn origin_record(origin: FaceOrigin) -> FaceOriginRecord {
    match origin {
        FaceOrigin::Side { feature, entity } => FaceOriginRecord::Side { feature, entity },
        FaceOrigin::StartCap { feature } => FaceOriginRecord::StartCap { feature },
        FaceOrigin::EndCap { feature } => FaceOriginRecord::EndCap { feature },
        FaceOrigin::Fillet { feature } => FaceOriginRecord::Fillet { feature },
        FaceOrigin::Chamfer { feature } => FaceOriginRecord::Chamfer { feature },
        FaceOrigin::Shell { feature } => FaceOriginRecord::Shell { feature },
        FaceOrigin::Imported { feature, face } => FaceOriginRecord::Imported { feature, face },
        FaceOrigin::Copy { .. } => origin_record(origin.original()),
    }
}

pub(crate) fn attachment_record(attachment: &FaceAttachment) -> AttachmentRecord {
    let FaceRecord {
        face,
        origin,
        neighbours,
        copy,
    } = face_record(&attachment.face);
    AttachmentRecord {
        body: attachment.body.raw(),
        face,
        origin,
        neighbours,
        copy,
    }
}

fn sketch_record(feature: &SketchFeature) -> SketchRecord {
    let sketch = &feature.sketch;
    SketchRecord {
        plane: plane_record(sketch.plane()),
        attachment: feature
            .attachment
            .as_ref()
            .and_then(SketchAttachment::face)
            .map(|attachment| Lenient::Read(attachment_record(attachment))),
        datum: feature
            .attachment
            .as_ref()
            .and_then(SketchAttachment::datum)
            .map(FeatureId::raw),
        entities: sketch
            .entities()
            .map(|(id, entity)| {
                Lenient::Read(entity_record(
                    id,
                    entity,
                    sketch.is_construction(id),
                    sketch.split_from(id),
                ))
            })
            .chain(
                sketch
                    .texts()
                    .map(|(id, text)| Lenient::Read(text_entity_record(id, text))),
            )
            .chain(
                sketch
                    .gears()
                    .map(|(id, gear)| Lenient::Read(gear_entity_record(id, gear))),
            )
            .collect(),
        constraints: sketch
            .constraints()
            .map(|(id, constraint)| {
                Lenient::Read(constraint_record(
                    id,
                    constraint,
                    !sketch.is_active(id),
                    sketch.label_offset(id),
                ))
            })
            .collect(),
        projections: feature
            .projections
            .iter()
            .map(|(entity, source)| {
                Lenient::Read(ProjectionRecord {
                    entity: entity.raw(),
                    source: projection_source_record(source),
                })
            })
            .collect(),
        next_id: sketch.next_id(),
    }
}

fn projection_source_record(source: &ProjectionSource) -> ProjectionSourceRecord {
    match source {
        ProjectionSource::Edge { body, edge } => ProjectionSourceRecord::Edge {
            body: body.raw(),
            edge: edge_record(edge),
        },
        ProjectionSource::Vertex { body, vertex } => ProjectionSourceRecord::Vertex {
            body: body.raw(),
            vertex: hex(vertex.digest()),
        },
        ProjectionSource::SketchEntity { sketch, entity } => ProjectionSourceRecord::SketchEntity {
            sketch: sketch.raw(),
            entity: entity.raw(),
        },
        ProjectionSource::Section { body, edge } => ProjectionSourceRecord::Section {
            body: body.raw(),
            edge: edge_record(edge),
        },
        ProjectionSource::DatumPlane { datum, reach } => ProjectionSourceRecord::DatumPlane {
            datum: datum.raw(),
            reach: *reach,
        },
        ProjectionSource::FramePlane {
            frame,
            plane,
            reach,
        } => ProjectionSourceRecord::FramePlane {
            frame: frame.raw(),
            plane: principal_plane_record(*plane),
            reach: *reach,
        },

        ProjectionSource::PrincipalPlane { plane, reach } => {
            ProjectionSourceRecord::PrincipalPlane {
                plane: principal_plane_record(*plane),
                reach: *reach,
            }
        }

        ProjectionSource::DatumAxis { datum, reach } => ProjectionSourceRecord::DatumAxis {
            datum: datum.raw(),
            reach: *reach,
        },
        ProjectionSource::FrameAxis { frame, axis, reach } => ProjectionSourceRecord::FrameAxis {
            frame: frame.raw(),
            axis: principal_axis_record(*axis),
            reach: *reach,
        },
        ProjectionSource::PrincipalAxis { axis, reach } => ProjectionSourceRecord::PrincipalAxis {
            axis: principal_axis_record(*axis),
            reach: *reach,
        },

        ProjectionSource::DatumPoint { datum } => {
            ProjectionSourceRecord::DatumPoint { datum: datum.raw() }
        }

        ProjectionSource::Origin => ProjectionSourceRecord::Origin,
        ProjectionSource::BodyOutline { body, part } => ProjectionSourceRecord::BodyOutline {
            body: body.raw(),
            origin: match &part.origin {
                OutlineOrigin::Edge(edge) => OutlineOriginRecord::Edge(edge_record(edge)),

                OutlineOrigin::Silhouette(face) => {
                    OutlineOriginRecord::Silhouette(face_record(face))
                }
            },
            occurrence: part.occurrence,
            of: part.of,
        },
        ProjectionSource::Midway(ends) => ProjectionSourceRecord::Midway(Box::new(
            ends.as_ref().each_ref().map(body_point_record),
        )),
    }
}

fn body_point_record(point: &BodyPoint) -> BodyPointRecord {
    match point {
        BodyPoint::Corner { body, vertex } => BodyPointRecord::Corner {
            body: body.raw(),
            vertex: hex(vertex.digest()),
        },
        BodyPoint::Centre { body, edge } => BodyPointRecord::Centre {
            body: body.raw(),
            edge: edge_record(edge),
        },
    }
}

fn restore_body_point(record: &BodyPointRecord) -> Option<BodyPoint> {
    Some(match record {
        BodyPointRecord::Corner { body, vertex } => BodyPoint::Corner {
            body: FeatureId::from_raw(*body),
            vertex: VertexName::from_digest(restore_digest(vertex)?),
        },
        BodyPointRecord::Centre { body, edge } => BodyPoint::Centre {
            body: FeatureId::from_raw(*body),
            edge: restore_edge(edge)?,
        },
    })
}

fn restore_projection_source(record: &ProjectionSourceRecord) -> Option<ProjectionSource> {
    Some(match record {
        ProjectionSourceRecord::Edge { body, edge } => ProjectionSource::Edge {
            body: FeatureId::from_raw(*body),
            edge: restore_edge(edge)?,
        },
        ProjectionSourceRecord::Vertex { body, vertex } => ProjectionSource::Vertex {
            body: FeatureId::from_raw(*body),
            vertex: VertexName::from_digest(restore_digest(vertex)?),
        },
        ProjectionSourceRecord::SketchEntity { sketch, entity } => ProjectionSource::SketchEntity {
            sketch: FeatureId::from_raw(*sketch),
            entity: EntityId::from_raw(*entity),
        },
        ProjectionSourceRecord::Section { body, edge } => ProjectionSource::Section {
            body: FeatureId::from_raw(*body),
            edge: restore_edge(edge)?,
        },
        ProjectionSourceRecord::DatumPlane { datum, reach } => ProjectionSource::DatumPlane {
            datum: FeatureId::from_raw(*datum),
            reach: usable_reach(*reach)?,
        },
        ProjectionSourceRecord::FramePlane {
            frame,
            plane,
            reach,
        } => ProjectionSource::FramePlane {
            frame: FeatureId::from_raw(*frame),
            plane: restore_principal_plane(*plane),
            reach: usable_reach(*reach)?,
        },

        ProjectionSourceRecord::PrincipalPlane { plane, reach } => {
            ProjectionSource::PrincipalPlane {
                plane: restore_principal_plane(*plane),
                reach: usable_reach(*reach)?,
            }
        }

        ProjectionSourceRecord::DatumAxis { datum, reach } => ProjectionSource::DatumAxis {
            datum: FeatureId::from_raw(*datum),
            reach: usable_reach(*reach)?,
        },
        ProjectionSourceRecord::FrameAxis { frame, axis, reach } => ProjectionSource::FrameAxis {
            frame: FeatureId::from_raw(*frame),
            axis: restore_principal_axis(*axis),
            reach: usable_reach(*reach)?,
        },
        ProjectionSourceRecord::PrincipalAxis { axis, reach } => ProjectionSource::PrincipalAxis {
            axis: restore_principal_axis(*axis),
            reach: usable_reach(*reach)?,
        },
        ProjectionSourceRecord::DatumPoint { datum } => ProjectionSource::DatumPoint {
            datum: FeatureId::from_raw(*datum),
        },
        ProjectionSourceRecord::Origin => ProjectionSource::Origin,
        ProjectionSourceRecord::BodyOutline {
            body,
            origin,
            occurrence,
            of,
        } => ProjectionSource::BodyOutline {
            body: FeatureId::from_raw(*body),
            part: Box::new(OutlinePart {
                origin: match origin {
                    OutlineOriginRecord::Edge(edge) => OutlineOrigin::Edge(restore_edge(edge)?),
                    OutlineOriginRecord::Silhouette(face) => OutlineOrigin::Silhouette(
                        restore_face(&face.face, face.origin, face.copy, &face.neighbours)?,
                    ),
                },
                occurrence: *occurrence,
                of: *of,
            }),
        },

        ProjectionSourceRecord::Midway(ends) => {
            let [first, second] = ends.as_ref();
            ProjectionSource::Midway(Box::new([
                restore_body_point(first)?,
                restore_body_point(second)?,
            ]))
        }
    })
}

fn usable_reach(reach: f64) -> Option<f64> {
    Some(reach).filter(|reach| reach.is_finite() && *reach > 0.0)
}

fn restore_projections(
    record: &SketchRecord,
    sketch: &mut Sketch,
    feature: &str,
    issues: &mut Vec<String>,
) -> BTreeMap<EntityId, ProjectionSource> {
    let mut projections = BTreeMap::new();

    for projection in &record.projections {
        let Lenient::Read(projection) = projection else {
            issues.push(format!(
                "In “{feature}”, the source of projected geometry could not be read, so it stays \
                 where it was saved as ordinary geometry."
            ));
            continue;
        };
        let id = EntityId::from_raw(projection.entity);
        let label = sketch.entity_label(id);
        let Some(entity) = sketch.entity(id) else {
            continue;
        };
        let Some(source) = restore_projection_source(&projection.source) else {
            issues.push(format!(
                "In “{feature}”, the source {label} was projected from could not be read, so it \
                 stays where it was saved as ordinary geometry."
            ));
            continue;
        };

        let marked: Vec<EntityId> = entity.points().into_iter().chain([id]).collect();

        for each in marked {
            if sketch.set_projected(each, true).is_err() {
                issues.push(format!(
                    "In “{feature}”, part of {label} is missing, so it may move away from the \
                     geometry it was projected from."
                ));
            }
        }

        projections.insert(id, source);
    }
    projections
}

pub(crate) fn entity_record(
    id: EntityId,
    entity: &Entity,
    construction: bool,
    split_from: Option<EntityId>,
) -> EntityRecord {
    EntityRecord {
        id: id.raw(),
        construction,
        split_from: split_from.map(EntityId::raw),
        kind: entity_kind_record(entity),
    }
}

pub(crate) fn constraint_record(
    id: ConstraintId,
    constraint: &Constraint,
    inactive: bool,
    label: Option<Vector2>,
) -> ConstraintRecord {
    ConstraintRecord {
        id: id.raw(),
        inactive,
        label: label.map(|offset| offset.to_array()),
        kind: constraint_kind_record(constraint),
    }
}

pub(crate) fn text_entity_record(id: EntityId, text: &Text) -> EntityRecord {
    EntityRecord {
        id: id.raw(),
        construction: false,
        split_from: None,
        kind: EntityKindRecord::Text(text_record(text)),
    }
}

pub(crate) fn gear_entity_record(id: EntityId, gear: &Gear) -> EntityRecord {
    EntityRecord {
        id: id.raw(),
        construction: false,
        split_from: None,
        kind: match (&gear.meshing, gear.chain) {
            (Some(meshing), _) => EntityKindRecord::MeshedGear(meshed_gear_record(gear, meshing)),
            (None, Some(chain)) => EntityKindRecord::Sprocket(sprocket_record(gear, chain)),
            (None, None) => EntityKindRecord::Gear(gear_record(gear)),
        },
    }
}

fn meshed_gear_record(gear: &Gear, meshing: &Meshing) -> MeshedGearRecord {
    MeshedGearRecord {
        centre: gear.centre.raw(),
        driver: meshing.driver.raw(),
        teeth: gear.teeth.to_stored_text(),
        bore: gear.bore.to_stored_text(),
        direction: meshing.direction.to_stored_text(),
    }
}

fn sprocket_record(gear: &Gear, chain: ChainSize) -> SprocketRecord {
    SprocketRecord {
        centre: gear.centre.raw(),
        chain: chain.designation.to_owned(),
        teeth: gear.teeth.to_stored_text(),
        bore: gear.bore.to_stored_text(),
        turn: gear.turn.to_stored_text(),
    }
}

fn restore_sprocket(record: &SprocketRecord) -> Option<Gear> {
    let parse = |text: &str| Expression::parse_stored(text).ok();
    Some(Gear::sprocket(
        EntityId::from_raw(record.centre),
        ChainSize::find(&record.chain)?,
        parse(&record.teeth)?,
        parse(&record.bore)?,
        parse(&record.turn)?,
    ))
}

fn restore_meshed_gear(record: &MeshedGearRecord) -> Option<Gear> {
    let parse = |text: &str| Expression::parse_stored(text).ok();
    Some(Gear::meshed(
        EntityId::from_raw(record.centre),
        EntityId::from_raw(record.driver),
        parse(&record.teeth)?,
        parse(&record.bore)?,
        parse(&record.direction)?,
    ))
}

fn gear_record(gear: &Gear) -> GearRecord {
    GearRecord {
        centre: gear.centre.raw(),
        module: gear.module.to_stored_text(),
        teeth: gear.teeth.to_stored_text(),
        pressure_angle: gear.pressure_angle.to_stored_text(),
        profile_shift: gear.profile_shift.to_stored_text(),
        root_fillet: gear.root_fillet.to_stored_text(),
        bore: gear.bore.to_stored_text(),
        backlash: (gear.backlash != no_backlash()).then(|| gear.backlash.to_stored_text()),
        turn: gear.turn.to_stored_text(),
    }
}

fn no_backlash() -> Expression {
    Expression::measure(0.0, Unit::Millimetre)
}

fn restore_gear(record: &GearRecord) -> Option<Gear> {
    let parse = |text: &str| Expression::parse_stored(text).ok();
    Some(Gear {
        centre: EntityId::from_raw(record.centre),
        module: parse(&record.module)?,
        teeth: parse(&record.teeth)?,
        pressure_angle: parse(&record.pressure_angle)?,
        profile_shift: parse(&record.profile_shift)?,
        root_fillet: parse(&record.root_fillet)?,
        bore: parse(&record.bore)?,
        backlash: match &record.backlash {
            Some(backlash) => parse(backlash)?,
            None => no_backlash(),
        },
        turn: parse(&record.turn)?,
        meshing: None,
        chain: None,
    })
}

fn text_record(text: &Text) -> TextRecord {
    TextRecord {
        anchor: text.anchor.raw(),
        content: text.content.clone(),
        height: text.height.to_stored_text(),
        angle: text.angle.to_stored_text(),
        bold: text.bold,
        italic: text.italic,
        align: text.align.into(),
    }
}

fn restore_text(record: &TextRecord) -> Option<Text> {
    Some(Text {
        anchor: EntityId::from_raw(record.anchor),
        content: record.content.clone(),
        height: Expression::parse_stored(&record.height).ok()?,
        angle: Expression::parse_stored(&record.angle).ok()?,
        bold: record.bold,
        italic: record.italic,
        align: record.align.into(),
    })
}

fn entity_kind_record(entity: &Entity) -> EntityKindRecord {
    match entity {
        Entity::Point(position) => EntityKindRecord::Point(position.to_array()),
        Entity::Line { start, end } => EntityKindRecord::Line {
            start: start.raw(),
            end: end.raw(),
        },
        Entity::Circle { center, radius } => EntityKindRecord::Circle {
            center: center.raw(),
            radius: *radius,
        },
        Entity::Arc { center, start, end } => EntityKindRecord::Arc {
            center: center.raw(),
            start: start.raw(),
            end: end.raw(),
        },

        Entity::Spline { points, kind } => {
            let raw: Vec<u64> = points.iter().map(|point| point.raw()).collect();
            match (kind, raw.as_slice()) {
                (SplineKind::Control { closed: false }, _) => EntityKindRecord::Spline {
                    control_points: raw,
                },
                (SplineKind::Control { closed: true }, _) => EntityKindRecord::ClosedSpline {
                    control_points: raw,
                },
                (
                    SplineKind::Fit {
                        closed: false,
                        spacing: FitSpacing::Even,
                    },
                    _,
                ) => EntityKindRecord::FitSpline { fit_points: raw },
                (
                    SplineKind::Fit {
                        closed: true,
                        spacing: FitSpacing::Even,
                    },
                    _,
                ) => EntityKindRecord::ClosedFitSpline { fit_points: raw },
                (
                    SplineKind::Fit {
                        closed: false,
                        spacing: FitSpacing::Centripetal,
                    },
                    _,
                ) => EntityKindRecord::CentripetalFitSpline { fit_points: raw },
                (
                    SplineKind::Fit {
                        closed: true,
                        spacing: FitSpacing::Centripetal,
                    },
                    _,
                ) => EntityKindRecord::ClosedCentripetalFitSpline { fit_points: raw },
                (SplineKind::Conic { rho }, &[start, apex, end]) => EntityKindRecord::Conic {
                    start,
                    apex,
                    end,
                    rho: *rho,
                },
                (SplineKind::Conic { .. }, _) => EntityKindRecord::Spline {
                    control_points: raw,
                },
                (SplineKind::Piece { lead, trail }, _) => EntityKindRecord::SplinePiece {
                    control_points: raw,
                    lead: *lead,
                    trail: *trail,
                },
                (
                    SplineKind::Knotted {
                        spans,
                        closed: false,
                    },
                    _,
                ) => EntityKindRecord::SplineKnots {
                    control_points: raw,
                    spans: spans.clone(),
                },
                (
                    SplineKind::Knotted {
                        spans,
                        closed: true,
                    },
                    _,
                ) => EntityKindRecord::ClosedSplineKnots {
                    control_points: raw,
                    spans: spans.clone(),
                },
                (
                    SplineKind::Graded {
                        degree,
                        spans,
                        closed: false,
                    },
                    _,
                ) => EntityKindRecord::SplineDegree {
                    control_points: raw,
                    degree: *degree as u64,
                    spans: spans.clone(),
                },
                (
                    SplineKind::Graded {
                        degree,
                        spans,
                        closed: true,
                    },
                    _,
                ) => EntityKindRecord::ClosedSplineDegree {
                    control_points: raw,
                    degree: *degree as u64,
                    spans: spans.clone(),
                },
            }
        }

        Entity::Ellipse {
            center,
            major,
            minor_radius,
        } => EntityKindRecord::Ellipse {
            center: center.raw(),
            major: major.raw(),
            minor_radius: *minor_radius,
        },
        Entity::EllipticalArc {
            center,
            major,
            minor_radius,
            start,
            end,
        } => EntityKindRecord::EllipticalArc {
            center: center.raw(),
            major: major.raw(),
            minor_radius: *minor_radius,
            start: start.raw(),
            end: end.raw(),
        },
    }
}

fn constraint_kind_record(constraint: &Constraint) -> ConstraintKindRecord {
    let pair = |a: &EntityId, b: &EntityId| [a.raw(), b.raw()];
    match constraint {
        Constraint::Coincident(a, b) => ConstraintKindRecord::Coincident(pair(a, b)),
        Constraint::Horizontal(entity) => ConstraintKindRecord::Horizontal(entity.raw()),
        Constraint::Vertical(entity) => ConstraintKindRecord::Vertical(entity.raw()),
        Constraint::Parallel(a, b) => ConstraintKindRecord::Parallel(pair(a, b)),
        Constraint::Perpendicular(a, b) => ConstraintKindRecord::Perpendicular(pair(a, b)),
        Constraint::Tangent(a, b) => ConstraintKindRecord::Tangent(pair(a, b)),
        Constraint::Equal(a, b) => ConstraintKindRecord::Equal(pair(a, b)),
        Constraint::Distance { from, to, value } => ConstraintKindRecord::Distance {
            from: from.raw(),
            to: to.raw(),
            value: value.to_stored_text(),
            diameter: false,
        },
        Constraint::AxisDiameter { point, axis, value } => ConstraintKindRecord::Distance {
            from: point.raw(),
            to: axis.raw(),
            value: radius_of_diameter(value).to_stored_text(),
            diameter: true,
        },
        Constraint::Angle {
            from,
            to,
            reversed,
            value,
        } => ConstraintKindRecord::Angle {
            from: from.raw(),
            to: to.raw(),
            reversed: *reversed,
            value: value.to_stored_text(),
        },
        Constraint::Radius { entity, value } => ConstraintKindRecord::Radius {
            entity: entity.raw(),
            value: value.to_stored_text(),
        },

        Constraint::HorizontalPoints(a, SketchTarget::Point(b)) => {
            ConstraintKindRecord::HorizontalPoints(pair(a, b))
        }

        Constraint::VerticalPoints(a, SketchTarget::Point(b)) => {
            ConstraintKindRecord::VerticalPoints(pair(a, b))
        }

        Constraint::HorizontalPoints(point, through) => ConstraintKindRecord::HorizontalThrough {
            point: point.raw(),
            through: TargetRecord::of(through),
        },
        Constraint::VerticalPoints(point, through) => ConstraintKindRecord::VerticalThrough {
            point: point.raw(),
            through: TargetRecord::of(through),
        },
        Constraint::OnDirection {
            point,
            through,
            line,
            square,
        } => ConstraintKindRecord::OnDirection {
            point: point.raw(),
            through: TargetRecord::of(through),
            line: line.raw(),
            square: *square,
        },
        Constraint::Centroid { point, corners } => ConstraintKindRecord::Centroid {
            point: point.raw(),
            corners: corners.iter().map(|corner| corner.raw()).collect(),
        },
        Constraint::Midpoint { point, curve } => ConstraintKindRecord::Midpoint {
            point: point.raw(),
            line: curve.raw(),
        },
        Constraint::Concentric(a, b) => ConstraintKindRecord::Concentric(pair(a, b)),
        Constraint::Collinear(a, b) => ConstraintKindRecord::Collinear(pair(a, b)),
        Constraint::Symmetric {
            first,
            second,
            about,
        } => ConstraintKindRecord::Symmetric {
            first: first.raw(),
            second: second.raw(),
            about: about.raw(),
        },
        Constraint::Fix { point, at } => ConstraintKindRecord::Fix {
            point: point.raw(),
            at: at.to_array(),
        },

        Constraint::HorizontalDistance { from, to, value } => {
            ConstraintKindRecord::HorizontalDistance {
                from: from.raw(),
                to: to.raw(),
                value: value.to_stored_text(),
            }
        }

        Constraint::VerticalDistance { from, to, value } => {
            ConstraintKindRecord::VerticalDistance {
                from: from.raw(),
                to: to.raw(),
                value: value.to_stored_text(),
            }
        }

        Constraint::Diameter { entity, value } => ConstraintKindRecord::Diameter {
            entity: entity.raw(),
            value: value.to_stored_text(),
        },
        Constraint::ArcLength { arc, value } => ConstraintKindRecord::ArcLength {
            arc: arc.raw(),
            value: value.to_stored_text(),
        },
        Constraint::Sweep { arc, value } => ConstraintKindRecord::Sweep {
            arc: arc.raw(),
            value: value.to_stored_text(),
        },
        Constraint::Curvature(a, b) => ConstraintKindRecord::Curvature(pair(a, b)),
        Constraint::MajorRadius { ellipse, value } => ConstraintKindRecord::MajorRadius {
            ellipse: ellipse.raw(),
            value: value.to_stored_text(),
        },
        Constraint::MinorRadius { ellipse, value } => ConstraintKindRecord::MinorRadius {
            ellipse: ellipse.raw(),
            value: value.to_stored_text(),
        },
        Constraint::Rho { conic, value } => ConstraintKindRecord::Rho {
            conic: conic.raw(),
            value: value.to_stored_text(),
        },
        Constraint::OnMinorAxis { point, ellipse } => ConstraintKindRecord::OnMinorAxis {
            point: point.raw(),
            ellipse: ellipse.raw(),
        },
        Constraint::SplineHandle { spline, line } => ConstraintKindRecord::SplineHandle {
            spline: spline.raw(),
            line: line.raw(),
        },
    }
}

pub(crate) fn next_ids_record(document: &Document) -> NextIdsRecord {
    NextIdsRecord {
        parameter: document.next_parameter_id(),
        feature: document.next_feature_id(),
    }
}

pub(crate) fn transaction_record(transaction: &Transaction) -> TransactionRecord {
    TransactionRecord {
        label: transaction.label().to_owned(),
        edits: transaction.edits().iter().map(edit_record).collect(),
    }
}

pub(crate) fn transaction_record_sharing(
    transaction: &Transaction,
    written: &mut BTreeSet<String>,
) -> TransactionRecord {
    let mut record = transaction_record(transaction);

    for edit in &mut record.edits {
        match edit {
            EditRecord::InsertFeature { feature, .. } | EditRecord::SetFeatureKind { feature } => {
                share_picture(&mut feature.kind, written);
            }

            _ => {}
        }
    }
    record
}

fn edit_record(edit: &Edit) -> EditRecord {
    match edit {
        Edit::InsertParameter { index, parameter } => EditRecord::InsertParameter {
            index: *index,
            parameter: parameter_record(parameter),
            owner: parameter.owner.as_ref().map(owner_record),
        },
        Edit::RemoveParameter { id } => EditRecord::RemoveParameter { id: id.raw() },
        Edit::RenameParameter { id, name } => EditRecord::RenameParameter {
            id: id.raw(),
            name: name.clone(),
        },
        Edit::SetParameterExpression { id, expression } => EditRecord::SetParameterExpression {
            id: id.raw(),
            expression: expression.to_stored_text(),
        },
        Edit::MoveParameter { id, index } => EditRecord::MoveParameter {
            id: id.raw(),
            index: *index,
        },
        Edit::SetParameterNote { id, note } => EditRecord::SetParameterNote {
            id: id.raw(),
            note: note.clone(),
        },
        Edit::SetParameterOwner { id, owner } => EditRecord::SetParameterOwner {
            id: id.raw(),
            owner: owner.as_ref().map(owner_record),
        },
        Edit::InsertFeature { index, feature } => EditRecord::InsertFeature {
            index: *index,
            feature: feature_record(feature),
            suppressed: feature.suppressed,
        },
        Edit::RemoveFeature { id } => EditRecord::RemoveFeature { id: id.raw() },
        Edit::RenameFeature { id, name } => EditRecord::RenameFeature {
            id: id.raw(),
            name: name.clone(),
        },
        Edit::MoveFeature { id, index } => EditRecord::MoveFeature {
            id: id.raw(),
            index: *index,
        },
        Edit::SetFeatureHidden { id, hidden } => EditRecord::SetFeatureHidden {
            id: id.raw(),
            hidden: *hidden,
        },
        Edit::SetFeatureGroup { id, group } => EditRecord::SetFeatureGroup {
            id: id.raw(),
            group: group.clone(),
        },
        Edit::SetFeatureSuppressed { id, suppressed } => EditRecord::SetFeatureSuppressed {
            id: id.raw(),
            suppressed: *suppressed,
        },
        Edit::SetBodyAppearance { id, appearance } => EditRecord::SetBodyAppearance {
            id: id.raw(),
            appearance: appearance_record(&appearance.clone().settled()),
        },
        Edit::SetFeaturePieces { id, pieces } => EditRecord::SetFeaturePieces {
            id: id.raw(),
            pieces: pieces_record(*pieces),
        },
        Edit::SetPieceStandIns { id, stand_ins } => EditRecord::SetPieceStandIns {
            id: id.raw(),
            stand_ins: stand_in_records(stand_ins),
        },
        Edit::SetRollbackBar { bar } => EditRecord::SetRollbackBar {
            before: match bar {
                RollbackBar::AtEnd => None,
                RollbackBar::Before(feature) => Some(feature.raw()),
            },
        },

        Edit::SetPrincipalShowing { geometry, showing } => {
            let geometry = principal_geometry_record(*geometry);
            match showing {
                PrincipalShowing::Shown => EditRecord::SetPrincipalShown { geometry },

                PrincipalShowing::WhenNeeded | PrincipalShowing::Hidden => {
                    EditRecord::SetPrincipalHidden {
                        geometry,
                        hidden: *showing == PrincipalShowing::Hidden,
                    }
                }
            }
        }

        Edit::SetModelProperties { properties } => EditRecord::SetModelProperties {
            properties: properties_record_of(properties),
        },
        Edit::SetSavedViews { views } => EditRecord::SetSavedViews {
            views: views_record_of(views),
        },
        Edit::SetSelectionSets { sets } => EditRecord::SetSelectionSets {
            sets: selection_sets_record_of(sets),
        },
        Edit::SetDrawings { drawings } => EditRecord::SetDrawings {
            drawings: drawings_record_of(drawings),
        },
        Edit::SetConfigurations { configurations } => EditRecord::SetConfigurations {
            configurations: configurations_record_of(configurations),
        },
        Edit::SetActiveConfiguration { active } => EditRecord::SetActiveConfiguration {
            active: active.map(ConfigurationId::raw),
        },
        Edit::SetFeatureKind { id, kind } => EditRecord::SetFeatureKind {
            feature: FeatureRecord {
                id: id.raw(),
                name: String::new(),
                hidden: false,
                appearance: None,
                group: None,
                piece_looks: Vec::new(),
                piece_stand_ins: Vec::new(),
                kind: feature_kind_record(kind),
            },
        },
        Edit::SetSketchPlacement {
            feature,
            plane,
            attachment: Some(SketchAttachment::Face(placed)),
        } if let Some(turn) = placed.turn => EditRecord::SetTurnedSketchPlacement {
            feature: feature.raw(),
            plane: plane_record(*plane),
            attachment: attachment_record(&placed.attachment),
            turn: face_turn_record(turn),
        },
        Edit::SetSketchPlacement {
            feature,
            plane,
            attachment,
        } => EditRecord::SetSketchPlacement {
            feature: feature.raw(),
            plane: plane_record(*plane),
            attachment: attachment
                .as_ref()
                .and_then(SketchAttachment::face)
                .map(attachment_record),
            datum: attachment
                .as_ref()
                .and_then(SketchAttachment::datum)
                .map(FeatureId::raw),
            frame: attachment
                .as_ref()
                .and_then(SketchAttachment::frame)
                .map(|(frame, plane)| frame_plane_record(frame, plane)),
        },
        Edit::SetDimension {
            feature,
            constraint,
            value,
        } => EditRecord::SetDimension {
            feature: feature.raw(),
            constraint: constraint.raw(),
            value: value.to_stored_text(),
        },
        Edit::AddSketchEntity {
            feature,
            id,
            entity,
            construction,
            split_from,
        } => EditRecord::AddSketchEntity {
            feature: feature.raw(),
            entity: entity_record(*id, entity, *construction, *split_from),
        },
        Edit::RemoveSketchEntity { feature, id } => EditRecord::RemoveSketchEntity {
            feature: feature.raw(),
            id: id.raw(),
        },
        Edit::SetSketchEntity {
            feature,
            id,
            entity,
        } => EditRecord::SetSketchEntity {
            feature: feature.raw(),
            entity: entity_record(*id, entity, false, None),
        },
        Edit::SetSketchConstruction {
            feature,
            id,
            construction,
        } => EditRecord::SetSketchConstruction {
            feature: feature.raw(),
            id: id.raw(),
            construction: *construction,
        },
        Edit::SetSketchProjection {
            feature,
            id,
            source,
        } => EditRecord::SetSketchProjection {
            feature: feature.raw(),
            id: id.raw(),
            source: source.as_ref().map(projection_source_record),
        },
        Edit::AddSketchConstraint {
            feature,
            id,
            constraint,
            inactive,
            label,
        } => EditRecord::AddSketchConstraint {
            feature: feature.raw(),
            constraint: constraint_record(*id, constraint, *inactive, *label),
        },
        Edit::SetSketchConstraintActive {
            feature,
            id,
            active,
        } => EditRecord::SetSketchConstraintActive {
            feature: feature.raw(),
            id: id.raw(),
            active: *active,
        },
        Edit::SetSketchLabel {
            feature,
            id,
            offset,
        } => EditRecord::SetSketchLabel {
            feature: feature.raw(),
            id: id.raw(),
            offset: offset.map(|offset| offset.to_array()),
        },
        Edit::RemoveSketchConstraint { feature, id } => EditRecord::RemoveSketchConstraint {
            feature: feature.raw(),
            id: id.raw(),
        },
        Edit::AddSketchGear { feature, id, gear } => match (&gear.meshing, gear.chain) {
            (Some(meshing), _) => EditRecord::AddSketchMeshedGear {
                feature: feature.raw(),
                id: id.raw(),
                gear: meshed_gear_record(gear, meshing),
            },
            (None, Some(chain)) => EditRecord::AddSketchSprocket {
                feature: feature.raw(),
                id: id.raw(),
                gear: sprocket_record(gear, chain),
            },
            (None, None) => EditRecord::AddSketchGear {
                feature: feature.raw(),
                id: id.raw(),
                gear: gear_record(gear),
            },
        },
        Edit::RemoveSketchGear { feature, id } => EditRecord::RemoveSketchGear {
            feature: feature.raw(),
            id: id.raw(),
        },
        Edit::SetSketchGear { feature, id, gear } => match (&gear.meshing, gear.chain) {
            (Some(meshing), _) => EditRecord::SetSketchMeshedGear {
                feature: feature.raw(),
                id: id.raw(),
                gear: meshed_gear_record(gear, meshing),
            },
            (None, Some(chain)) => EditRecord::SetSketchSprocket {
                feature: feature.raw(),
                id: id.raw(),
                gear: sprocket_record(gear, chain),
            },
            (None, None) => EditRecord::SetSketchGear {
                feature: feature.raw(),
                id: id.raw(),
                gear: gear_record(gear),
            },
        },
        Edit::AddSketchText { feature, id, text } => EditRecord::AddSketchText {
            feature: feature.raw(),
            id: id.raw(),
            text: text_record(text),
        },
        Edit::RemoveSketchText { feature, id } => EditRecord::RemoveSketchText {
            feature: feature.raw(),
            id: id.raw(),
        },
        Edit::SetSketchText { feature, id, text } => EditRecord::SetSketchText {
            feature: feature.raw(),
            id: id.raw(),
            text: text_record(text),
        },
    }
}

#[cfg(test)]
pub(crate) fn restore_transaction(record: TransactionRecord) -> Option<Transaction> {
    restore_transaction_with(record, &mut ImportTexts::default())
}

pub(crate) fn restore_transaction_with(
    record: TransactionRecord,
    texts: &mut ImportTexts,
) -> Option<Transaction> {
    let edits = record
        .edits
        .into_iter()
        .map(|edit| restore_edit(edit, texts))
        .collect::<Option<Vec<_>>>()?;
    Some(Transaction::new(record.label, edits))
}

fn restore_edit(record: EditRecord, texts: &mut ImportTexts) -> Option<Edit> {
    let parse = |text: &str| Expression::parse_stored(text).ok();
    Some(match record {
        EditRecord::InsertParameter {
            index,
            parameter,
            owner,
        } => {
            let mut restored = Parameter::new(
                ParameterId::from_raw(parameter.id),
                parameter.name,
                parse(&parameter.expression)?,
            )
            .with_note(parameter.note);

            restored.owner = owner.map(restore_owner);
            Edit::InsertParameter {
                index,
                parameter: restored,
            }
        }

        EditRecord::RemoveParameter { id } => Edit::RemoveParameter {
            id: ParameterId::from_raw(id),
        },
        EditRecord::RenameParameter { id, name } => Edit::RenameParameter {
            id: ParameterId::from_raw(id),
            name,
        },
        EditRecord::SetParameterExpression { id, expression } => Edit::SetParameterExpression {
            id: ParameterId::from_raw(id),
            expression: parse(&expression)?,
        },
        EditRecord::MoveParameter { id, index } => Edit::MoveParameter {
            id: ParameterId::from_raw(id),
            index,
        },
        EditRecord::SetParameterNote { id, note } => Edit::SetParameterNote {
            id: ParameterId::from_raw(id),
            note,
        },
        EditRecord::SetParameterOwner { id, owner } => Edit::SetParameterOwner {
            id: ParameterId::from_raw(id),
            owner: owner.map(restore_owner),
        },

        EditRecord::InsertFeature {
            index,
            feature,
            suppressed,
        } => {
            let mut issues = Vec::new();

            let mut feature = restore_feature_sharing(&feature, texts, &mut issues);

            if !issues.is_empty() {
                return None;
            }

            feature.suppressed = suppressed;
            Edit::InsertFeature {
                index,
                feature: Arc::new(feature),
            }
        }

        EditRecord::RemoveFeature { id } => Edit::RemoveFeature {
            id: FeatureId::from_raw(id),
        },
        EditRecord::RenameFeature { id, name } => Edit::RenameFeature {
            id: FeatureId::from_raw(id),
            name,
        },
        EditRecord::MoveFeature { id, index } => Edit::MoveFeature {
            id: FeatureId::from_raw(id),
            index,
        },
        EditRecord::SetFeatureHidden { id, hidden } => Edit::SetFeatureHidden {
            id: FeatureId::from_raw(id),
            hidden,
        },
        EditRecord::SetFeatureGroup { id, group } => Edit::SetFeatureGroup {
            id: FeatureId::from_raw(id),
            group,
        },
        EditRecord::SetFeatureSuppressed { id, suppressed } => Edit::SetFeatureSuppressed {
            id: FeatureId::from_raw(id),
            suppressed,
        },

        EditRecord::SetBodyAppearance { id, appearance } => {
            let mut issues = Vec::new();

            let appearance = restore_appearance(&Lenient::Read(appearance), "", &mut issues);

            if !issues.is_empty() {
                return None;
            }
            Edit::SetBodyAppearance {
                id: FeatureId::from_raw(id),
                appearance,
            }
        }

        EditRecord::SetFeaturePieces { id, pieces } => Edit::SetFeaturePieces {
            id: FeatureId::from_raw(id),
            pieces: restore_pieces(pieces),
        },
        EditRecord::SetPieceStandIns { id, stand_ins } => Edit::SetPieceStandIns {
            id: FeatureId::from_raw(id),
            stand_ins: restore_stand_ins(&stand_ins),
        },
        EditRecord::SetRollbackBar { before } => Edit::SetRollbackBar {
            bar: restore_rollback(before),
        },
        EditRecord::SetPrincipalHidden { geometry, hidden } => Edit::SetPrincipalShowing {
            geometry: restore_principal(geometry),
            showing: if hidden {
                PrincipalShowing::Hidden
            } else {
                PrincipalShowing::WhenNeeded
            },
        },
        EditRecord::SetPrincipalShown { geometry } => Edit::SetPrincipalShowing {
            geometry: restore_principal(geometry),
            showing: PrincipalShowing::Shown,
        },
        EditRecord::SetModelProperties { properties } => Edit::SetModelProperties {
            properties: Box::new(restore_properties(properties, &mut Vec::new())),
        },
        EditRecord::SetSavedViews { views } => Edit::SetSavedViews {
            views: Box::new(restore_views(views, &mut Vec::new())),
        },
        EditRecord::SetSelectionSets { sets } => Edit::SetSelectionSets {
            sets: Box::new(restore_selection_sets(sets, &mut Vec::new())),
        },
        EditRecord::SetDrawings { drawings } => Edit::SetDrawings {
            drawings: Box::new(restore_drawings(drawings, &|_| true, &mut Vec::new())),
        },

        EditRecord::SetConfigurations { configurations } => {
            let mut issues = Vec::new();

            let configurations = restore_configurations(configurations, &mut issues);

            if !issues.is_empty() {
                return None;
            }
            Edit::SetConfigurations {
                configurations: Box::new(configurations),
            }
        }

        EditRecord::SetActiveConfiguration { active } => Edit::SetActiveConfiguration {
            active: active.map(ConfigurationId::from_raw),
        },

        EditRecord::SetFeatureKind { feature } => {
            let mut issues = Vec::new();

            let kind = restore_kind(&feature.kind, "", texts, &mut issues);

            if !issues.is_empty() {
                return None;
            }
            Edit::SetFeatureKind {
                id: FeatureId::from_raw(feature.id),
                kind,
            }
        }

        EditRecord::SetSketchPlacement {
            feature,
            plane,
            attachment,
            datum,
            frame,
        } => Edit::SetSketchPlacement {
            feature: FeatureId::from_raw(feature),
            plane: restore_plane(plane)?,
            attachment: match (attachment, datum, frame) {
                (Some(record), _, _) => Some(SketchAttachment::Face(Box::new(
                    restore_attachment(&record)?.into(),
                ))),
                (None, Some(datum), _) => Some(SketchAttachment::Datum(FeatureId::from_raw(datum))),
                (None, None, Some(frame)) => Some(SketchAttachment::Frame {
                    frame: FeatureId::from_raw(frame.frame),
                    plane: restore_principal_plane(frame.plane),
                }),
                (None, None, None) => None,
            },
        },
        EditRecord::SetTurnedSketchPlacement {
            feature,
            plane,
            attachment,
            turn,
        } => Edit::SetSketchPlacement {
            feature: FeatureId::from_raw(feature),
            plane: restore_plane(plane)?,
            attachment: Some(SketchAttachment::Face(Box::new(SketchFace {
                attachment: restore_attachment(&attachment)?,
                turn: Some(restore_face_turn(turn)?),
            }))),
        },
        EditRecord::SetDimension {
            feature,
            constraint,
            value,
        } => Edit::SetDimension {
            feature: FeatureId::from_raw(feature),
            constraint: ConstraintId::from_raw(constraint),
            value: parse(&value)?,
        },
        EditRecord::AddSketchEntity { feature, entity } => Edit::AddSketchEntity {
            feature: FeatureId::from_raw(feature),
            id: EntityId::from_raw(entity.id),
            entity: restore_entity(&entity.kind)?,
            construction: entity.construction,
            split_from: entity.split_from.map(EntityId::from_raw),
        },
        EditRecord::RemoveSketchEntity { feature, id } => Edit::RemoveSketchEntity {
            feature: FeatureId::from_raw(feature),
            id: EntityId::from_raw(id),
        },
        EditRecord::SetSketchEntity { feature, entity } => Edit::SetSketchEntity {
            feature: FeatureId::from_raw(feature),
            id: EntityId::from_raw(entity.id),
            entity: restore_entity(&entity.kind)?,
        },
        EditRecord::SetSketchConstruction {
            feature,
            id,
            construction,
        } => Edit::SetSketchConstruction {
            feature: FeatureId::from_raw(feature),
            id: EntityId::from_raw(id),
            construction,
        },
        EditRecord::SetSketchProjection {
            feature,
            id,
            source,
        } => Edit::SetSketchProjection {
            feature: FeatureId::from_raw(feature),
            id: EntityId::from_raw(id),
            source: match source {
                Some(record) => Some(restore_projection_source(&record)?),
                None => None,
            },
        },
        EditRecord::AddSketchConstraint {
            feature,
            constraint,
        } => Edit::AddSketchConstraint {
            feature: FeatureId::from_raw(feature),
            id: ConstraintId::from_raw(constraint.id),
            constraint: constraint_from_record(&constraint.kind, |text, _| parse(text))?,
            inactive: constraint.inactive,
            label: constraint.label.map(Vector2::from_array),
        },
        EditRecord::SetSketchConstraintActive {
            feature,
            id,
            active,
        } => Edit::SetSketchConstraintActive {
            feature: FeatureId::from_raw(feature),
            id: ConstraintId::from_raw(id),
            active,
        },
        EditRecord::SetSketchLabel {
            feature,
            id,
            offset,
        } => Edit::SetSketchLabel {
            feature: FeatureId::from_raw(feature),
            id: ConstraintId::from_raw(id),
            offset: offset.map(Vector2::from_array),
        },
        EditRecord::RemoveSketchConstraint { feature, id } => Edit::RemoveSketchConstraint {
            feature: FeatureId::from_raw(feature),
            id: ConstraintId::from_raw(id),
        },
        EditRecord::AddSketchGear { feature, id, gear } => Edit::AddSketchGear {
            feature: FeatureId::from_raw(feature),
            id: EntityId::from_raw(id),
            gear: restore_gear(&gear)?,
        },
        EditRecord::RemoveSketchGear { feature, id } => Edit::RemoveSketchGear {
            feature: FeatureId::from_raw(feature),
            id: EntityId::from_raw(id),
        },
        EditRecord::SetSketchGear { feature, id, gear } => Edit::SetSketchGear {
            feature: FeatureId::from_raw(feature),
            id: EntityId::from_raw(id),
            gear: restore_gear(&gear)?,
        },
        EditRecord::AddSketchMeshedGear { feature, id, gear } => Edit::AddSketchGear {
            feature: FeatureId::from_raw(feature),
            id: EntityId::from_raw(id),
            gear: restore_meshed_gear(&gear)?,
        },
        EditRecord::SetSketchMeshedGear { feature, id, gear } => Edit::SetSketchGear {
            feature: FeatureId::from_raw(feature),
            id: EntityId::from_raw(id),
            gear: restore_meshed_gear(&gear)?,
        },
        EditRecord::AddSketchSprocket { feature, id, gear } => Edit::AddSketchGear {
            feature: FeatureId::from_raw(feature),
            id: EntityId::from_raw(id),
            gear: restore_sprocket(&gear)?,
        },
        EditRecord::SetSketchSprocket { feature, id, gear } => Edit::SetSketchGear {
            feature: FeatureId::from_raw(feature),
            id: EntityId::from_raw(id),
            gear: restore_sprocket(&gear)?,
        },
        EditRecord::AddSketchText { feature, id, text } => Edit::AddSketchText {
            feature: FeatureId::from_raw(feature),
            id: EntityId::from_raw(id),
            text: restore_text(&text)?,
        },
        EditRecord::RemoveSketchText { feature, id } => Edit::RemoveSketchText {
            feature: FeatureId::from_raw(feature),
            id: EntityId::from_raw(id),
        },
        EditRecord::SetSketchText { feature, id, text } => Edit::SetSketchText {
            feature: FeatureId::from_raw(feature),
            id: EntityId::from_raw(id),
            text: restore_text(&text)?,
        },
    })
}

pub(crate) fn restore_feature(record: &FeatureRecord, issues: &mut Vec<String>) -> Feature {
    restore_feature_sharing(record, &mut ImportTexts::default(), issues)
}

pub(crate) fn restore_feature_sharing(
    record: &FeatureRecord,
    texts: &mut ImportTexts,
    issues: &mut Vec<String>,
) -> Feature {
    let name = if record.name.trim().is_empty() {
        let fallback = format!("Feature {}", record.id);

        issues.push(format!(
            "A feature had no name, so it was named “{fallback}”."
        ));
        fallback
    } else {
        record.name.clone()
    };
    let (kind, pieces) = match &record.kind {
        FeatureKindRecord::SeparatePieces(separate) => (&separate.feature, Pieces::BodyEach),
        kind => (kind, Pieces::OneBody),
    };

    let kind = restore_kind(kind, &name, texts, issues);
    let mut feature = Feature::new(FeatureId::from_raw(record.id), name, kind);

    feature.hidden = record.hidden;
    feature.pieces = pieces;

    if let Some(appearance) = &record.appearance {
        feature.appearance = restore_appearance(appearance, &feature.name, issues);
    }

    feature.piece_looks = restore_piece_looks(&record.piece_looks, &feature.name, issues);
    feature.piece_stand_ins =
        restore_feature_stand_ins(&record.piece_stand_ins, &feature.name, issues);
    feature.group = record
        .group
        .as_deref()
        .and_then(|group| restore_group(group, &feature.name, issues));
    feature
}

fn restore_group(group: &str, feature: &str, issues: &mut Vec<String>) -> Option<String> {
    let name = group_name(group)?;

    if name.chars().count() <= MAX_GROUP_NAME_CHARS {
        return Some(name);
    }

    issues.push(format!(
        "The name of the group holding “{feature}” was longer than {MAX_GROUP_NAME_CHARS} \
         characters, so it was cut."
    ));
    Some(name.chars().take(MAX_GROUP_NAME_CHARS).collect())
}

fn restore_kind(
    record: &FeatureKindRecord,
    name: &str,
    texts: &mut ImportTexts,
    issues: &mut Vec<String>,
) -> FeatureKind {
    match record {
        FeatureKindRecord::BodyEdgeRegions(marked) => {
            restore_kind(&marked.feature, name, texts, issues)
        }

        FeatureKindRecord::TurnedSketch(turned) => {
            let mut kind = restore_kind(&turned.feature, name, texts, issues);

            let on_face = match &mut kind {
                FeatureKind::Sketch(SketchFeature {
                    attachment: Some(SketchAttachment::Face(placed)),
                    ..
                }) => Some(placed),
                _ => None,
            };

            match (on_face, restore_face_turn(turned.turn)) {
                (Some(placed), Some(turn)) => placed.turn = Some(turn),
                (Some(_), None) => issues.push(format!(
                    "How “{name}” is turned on its face could not be read, so it lies along the \
                     face's own axes."
                )),
                (None, _) => issues.push(format!(
                    "“{name}” was to be turned on the face it lies on, but it is not a sketch on \
                     a face, so that was left out."
                )),
            }
            kind
        }

        FeatureKindRecord::SeparatePieces(separate) => {
            issues.push(format!(
                "“{name}” was marked twice to make a body of each separate piece, so the inner \
                 mark was left out."
            ));
            restore_kind(&separate.feature, name, texts, issues)
        }

        FeatureKindRecord::CutSeveral(several) => {
            let mut kind = restore_kind(&several.feature, name, texts, issues);

            match &mut kind {
                FeatureKind::Solid(solid) => {
                    *solid.other_bodies_mut() = several
                        .bodies
                        .iter()
                        .copied()
                        .map(FeatureId::from_raw)
                        .collect();
                }

                _ => issues.push(format!(
                    "“{name}” listed other bodies to cut, but it is not an extrusion or a \
                     revolution, so they were left out."
                )),
            }
            kind
        }

        FeatureKindRecord::DrillPointHole(pointed) => {
            let mut kind = restore_kind(&pointed.feature, name, texts, issues);

            match &mut kind {
                FeatureKind::Hole(hole) => {
                    hole.bottom = HoleBottom::DrillPoint(restore_value(
                        &pointed.angle,
                        "drill point angle",
                        "118 deg",
                        name,
                        issues,
                    ));
                }

                _ => issues.push(format!(
                    "“{name}” was to end in a drill point, but it is not a hole, so it ends flat."
                )),
            }
            kind
        }

        FeatureKindRecord::ShapedChamfer(shaped) => {
            let mut kind = restore_kind(&shaped.feature, name, texts, issues);

            match &mut kind {
                FeatureKind::Blend(blend) => {
                    blend.form = match &shaped.form {
                        ChamferFormRecord::TwoDistances { second } => ChamferForm::TwoDistances {
                            second: restore_value(second, "second distance", "1 mm", name, issues),
                        },
                        ChamferFormRecord::DistanceAngle { angle } => ChamferForm::DistanceAngle {
                            angle: restore_value(angle, "angle", "45 deg", name, issues),
                        },
                    };
                    blend.flipped = shaped.flipped;
                }

                _ => issues.push(format!(
                    "“{name}” listed a second distance or an angle of a chamfer, but it is not a \
                     fillet or chamfer, so they were left out."
                )),
            }
            kind
        }

        FeatureKindRecord::SteppedHole(stepped) => {
            let mut kind = restore_kind(&stepped.feature, name, texts, issues);

            match &mut kind {
                FeatureKind::Hole(hole) => {
                    hole.style = HoleStyle::Stepped(
                        stepped
                            .steps
                            .iter()
                            .enumerate()
                            .map(|(index, step)| {
                                let number = index + 1;
                                HoleStep {
                                    diameter: restore_value(
                                        &step.diameter,
                                        &format!("step {number} diameter"),
                                        "10 mm",
                                        name,
                                        issues,
                                    ),
                                    depth: restore_value(
                                        &step.depth,
                                        &format!("step {number} depth"),
                                        "3 mm",
                                        name,
                                        issues,
                                    ),
                                }
                            })
                            .collect(),
                    );
                }

                _ => issues.push(format!(
                    "“{name}” listed the steps of a stepped hole, but it is not a hole, so they \
                     were left out."
                )),
            }
            kind
        }

        FeatureKindRecord::FeaturePattern(repeating) => {
            let mut kind = restore_kind(&repeating.feature, name, texts, issues);

            match &mut kind {
                FeatureKind::Pattern(pattern) => {
                    let mut repeated = Vec::new();
                    let mut seen = BTreeSet::new();

                    for raw in &repeating.repeated {
                        let feature = FeatureId::from_raw(*raw);

                        if seen.insert(feature) {
                            repeated.push(feature);
                        }
                    }

                    pattern.repeated = repeated;
                }

                _ => issues.push(format!(
                    "“{name}” listed features to repeat, but it is not a pattern, so they were \
                     left out."
                )),
            }
            kind
        }

        FeatureKindRecord::FeatureMirror(mirroring) => {
            let mut kind = restore_kind(&mirroring.feature, name, texts, issues);

            match &mut kind {
                FeatureKind::Mirror(mirror) => {
                    let mut mirrored = Vec::new();
                    let mut seen = BTreeSet::new();

                    for raw in &mirroring.mirrored {
                        let feature = FeatureId::from_raw(*raw);

                        if seen.insert(feature) {
                            mirrored.push(feature);
                        }
                    }

                    mirror.mirrored = mirrored;
                }

                _ => issues.push(format!(
                    "“{name}” listed features to mirror, but it is not a mirror, so they were \
                     left out."
                )),
            }
            kind
        }

        FeatureKindRecord::PatternNewBodies(apart) => {
            let mut kind = restore_kind(&apart.feature, name, texts, issues);

            match &mut kind {
                FeatureKind::Pattern(pattern) => pattern.outcome = PatternOutcome::NewBodies,
                _ => issues.push(format!(
                    "“{name}” made a body of each copy, but it is not a pattern, so that was left \
                     out."
                )),
            }
            kind
        }

        FeatureKindRecord::MirrorSeveral(several) => {
            let mut kind = restore_kind(&several.feature, name, texts, issues);

            match &mut kind {
                FeatureKind::Mirror(mirror) => {
                    let mut seen = BTreeSet::from([mirror.body]);

                    mirror.more_bodies = several
                        .bodies
                        .iter()
                        .copied()
                        .map(FeatureId::from_raw)
                        .filter(|body| seen.insert(*body))
                        .collect();
                }

                _ => issues.push(format!(
                    "“{name}” listed other bodies to mirror, but it is not a mirror, so they were \
                     left out."
                )),
            }
            kind
        }

        FeatureKindRecord::FaceMirror(mirroring) => {
            let mut kind = restore_kind(&mirroring.feature, name, texts, issues);

            match &mut kind {
                FeatureKind::Mirror(mirror) => {
                    mirror.faces = restore_mirrored_faces(&mirroring.faces, name, issues);
                }

                _ => issues.push(format!(
                    "“{name}” listed faces to mirror, but it is not a mirror, so they were left \
                     out."
                )),
            }
            kind
        }

        FeatureKindRecord::MoveAboutCentre(centred) => {
            let mut kind = restore_kind(&centred.feature, name, texts, issues);

            match &mut kind {
                FeatureKind::Move(movement) => movement.about = TurnCentre::Body,
                _ => issues.push(format!(
                    "“{name}” was to turn about its body's centre, but it is not a move, so that \
                     was left out."
                )),
            }
            kind
        }

        FeatureKindRecord::MoveInFrame(framed) => {
            let mut kind = restore_kind(&framed.feature, name, texts, issues);

            match &mut kind {
                FeatureKind::Move(movement) => {
                    movement.frame = Some(FeatureId::from_raw(framed.frame));
                }

                _ => issues.push(format!(
                    "“{name}” was to move in a coordinate system, but it is not a move, so that \
                     was left out."
                )),
            }
            kind
        }

        FeatureKindRecord::MoveSeveral(several) => {
            let mut kind = restore_kind(&several.feature, name, texts, issues);

            match &mut kind {
                FeatureKind::Move(movement) => {
                    let mut seen = BTreeSet::from([movement.body]);

                    movement.more_bodies = several
                        .bodies
                        .iter()
                        .copied()
                        .map(FeatureId::from_raw)
                        .filter(|body| seen.insert(*body))
                        .collect();
                }

                _ => issues.push(format!(
                    "“{name}” listed other bodies to move, but it is not a move, so they were \
                     left out."
                )),
            }
            kind
        }

        FeatureKindRecord::FrameOriginDatum(framed) => {
            let kind = restore_kind(&framed.feature, name, texts, issues);

            if !matches!(kind, FeatureKind::Datum(_)) {
                issues.push(format!(
                    "“{name}” was to use the origin of a coordinate system, but it is not a \
                     datum, so that was left out."
                ));
            }
            kind
        }

        FeatureKindRecord::ScaleInFrame(framed) => {
            let mut kind = restore_kind(&framed.feature, name, texts, issues);

            match &mut kind {
                FeatureKind::Scale(scale) => {
                    scale.frame = Some(FeatureId::from_raw(framed.frame));
                }

                _ => issues.push(format!(
                    "“{name}” was to scale about a centre in a coordinate system, but it is not \
                     a scale, so that was left out."
                )),
            }
            kind
        }

        FeatureKindRecord::ScaledImport(scaled) => {
            let mut kind = restore_kind(&scaled.feature, name, texts, issues);

            match &mut kind {
                FeatureKind::Import(import) => {
                    import.placement.scale =
                        restore_value(&scaled.scale, "import scale", "1", name, issues);
                }

                _ => issues.push(format!(
                    "“{name}” was to be scaled as it is imported, but it is not an import, so \
                     that was left out."
                )),
            }
            kind
        }

        FeatureKindRecord::ImportInFrame(framed) => {
            let mut kind = restore_kind(&framed.feature, name, texts, issues);

            match &mut kind {
                FeatureKind::Import(import) => {
                    import.placement.frame = Some(FeatureId::from_raw(framed.frame));
                }

                _ => issues.push(format!(
                    "“{name}” was to be placed in a coordinate system, but it is not an import, \
                     so that was left out."
                )),
            }
            kind
        }

        FeatureKindRecord::SketchOnFrame(placed) => {
            let mut kind = restore_kind(&placed.feature, name, texts, issues);

            match &mut kind {
                FeatureKind::Sketch(sketch) => {
                    sketch.attachment = Some(SketchAttachment::Frame {
                        frame: FeatureId::from_raw(placed.frame.frame),
                        plane: restore_principal_plane(placed.frame.plane),
                    });
                }

                _ => issues.push(format!(
                    "“{name}” was to lie on a plane of a coordinate system, but it is not a \
                     sketch, so that was left out."
                )),
            }
            kind
        }

        FeatureKindRecord::MoveAboutAxis(about) => {
            let mut kind = restore_kind(&about.feature, name, texts, issues);

            match &mut kind {
                FeatureKind::Move(movement) => {
                    movement.about = restore_axis_turn(about, name, issues);
                }

                _ => issues.push(format!(
                    "“{name}” was to turn about an axis, but it is not a move, so that was left \
                     out."
                )),
            }
            kind
        }

        FeatureKindRecord::HoleUpTo(up_to) => {
            let mut kind = restore_kind(&up_to.feature, name, texts, issues);

            match &mut kind {
                FeatureKind::Hole(hole) => {
                    hole.depth = restore_hole_end(up_to, name, issues);
                }

                _ => issues.push(format!(
                    "“{name}” was to be drilled up to a face, but it is not a hole, so that was \
                     left out."
                )),
            }
            kind
        }

        FeatureKindRecord::ShapedRib(shaped) => {
            let mut kind = restore_kind(&shaped.feature, name, texts, issues);

            match &mut kind {
                FeatureKind::Rib(rib) => {
                    if let Some(draft) = &shaped.draft {
                        rib.draft = restore_value(draft, "draft angle", "0 deg", name, issues);
                    }

                    rib.ends = match shaped.ends {
                        Some(RibEndsRecord::RoundArcs) => RibEnds::RoundArcs,
                        Some(RibEndsRecord::Straight) | None => RibEnds::Straight,
                    };
                }

                _ => issues.push(format!(
                    "“{name}” was to have a draft or carry its arcs on round their circles, but \
                     it is not a rib, so that was left out."
                )),
            }
            kind
        }

        FeatureKindRecord::HelixStart(started) => {
            let mut kind = restore_kind(&started.feature, name, texts, issues);

            match &mut kind {
                FeatureKind::Helix(helix) => {
                    helix.start =
                        restore_value(&started.start, "start angle", "0 deg", name, issues);
                }

                _ => issues.push(format!(
                    "“{name}” was to start at an angle round its axis, but it is not a helix, so \
                     that was left out."
                )),
            }
            kind
        }

        FeatureKindRecord::HelixPoint(pointed) => {
            let mut kind = restore_kind(&pointed.feature, name, texts, issues);

            match &mut kind {
                FeatureKind::Helix(helix) => {
                    helix.start_point = match &pointed.point {
                        Lenient::Read(point) => restore_point(point),
                        Lenient::Unreadable(_) => None,
                    };

                    if helix.start_point.is_none() {
                        issues.push(format!(
                            "The point “{name}” starts at could not be read, so it starts at its \
                             start angle."
                        ));
                    }
                }

                _ => issues.push(format!(
                    "“{name}” was to start at a point, but it is not a helix, so that was left \
                     out."
                )),
            }
            kind
        }

        FeatureKindRecord::HelixEnds(ends) => {
            let mut kind = restore_kind(&ends.feature, name, texts, issues);

            match &mut kind {
                FeatureKind::Helix(helix) => {
                    helix.ends = Some(Box::new(ClosedEnds {
                        turns: restore_value(&ends.turns, "end turns", "1", name, issues),
                        pitch: restore_value(&ends.pitch, "end pitch", "2.5 mm", name, issues),
                        change: ClosedEnds::default().change,
                    }));
                }

                _ => issues.push(format!(
                    "“{name}” was to have closed ends, but it is not a helix, so that was left \
                     out."
                )),
            }
            kind
        }

        FeatureKindRecord::HelixEndChange(changed) => {
            let mut kind = restore_kind(&changed.feature, name, texts, issues);

            match &mut kind {
                FeatureKind::Helix(helix) => match &mut helix.ends {
                    Some(ends) => {
                        ends.change =
                            restore_value(&changed.turns, "end change", "0.5", name, issues);
                    }

                    None => issues.push(format!(
                        "“{name}” was to change pitch over a number of turns at its closed ends, \
                         but has none, so that was left out."
                    )),
                },
                _ => issues.push(format!(
                    "“{name}” was to change pitch over a number of turns at its closed ends, but \
                     it is not a helix, so that was left out."
                )),
            }
            kind
        }

        FeatureKindRecord::HelixProgressive(progressive) => {
            let mut kind = restore_kind(&progressive.feature, name, texts, issues);

            match &mut kind {
                FeatureKind::Helix(helix) => {
                    helix.final_pitch = Some(restore_value(
                        &progressive.pitch,
                        "final pitch",
                        "5 mm",
                        name,
                        issues,
                    ));
                }

                _ => issues.push(format!(
                    "“{name}” was to change its pitch along it, but it is not a helix, so that \
                     was left out."
                )),
            }
            kind
        }

        FeatureKindRecord::HelixPitchTable(table) => {
            let mut kind = restore_kind(&table.feature, name, texts, issues);

            match &mut kind {
                FeatureKind::Helix(helix) => {
                    helix.pitch_table = table
                        .rows
                        .iter()
                        .map(|row| PitchRow {
                            turns: restore_value(&row.turns, "table turn", "1", name, issues),
                            pitch: restore_value(&row.pitch, "table pitch", "5 mm", name, issues),
                        })
                        .collect();
                }

                _ => issues.push(format!(
                    "“{name}” was to follow a table of pitches, but it is not a helix, so that \
                     was left out."
                )),
            }
            kind
        }

        FeatureKindRecord::FlatSpiral(flat) => {
            let mut kind = restore_kind(&flat.feature, name, texts, issues);

            match &mut kind {
                FeatureKind::Helix(helix) => {
                    helix.kind = HelixKind::FlatSpiral;
                    helix.final_pitch = None;
                    helix.pitch_table = Vec::new();
                }

                _ => issues.push(format!(
                    "“{name}” was to be a flat spiral, but it is not a helix, so that was left \
                     out."
                )),
            }
            kind
        }

        FeatureKindRecord::PitchedSpiral(flat) => {
            let mut kind = restore_kind(&flat.feature, name, texts, issues);

            match &mut kind {
                FeatureKind::Helix(helix) => helix.kind = HelixKind::FlatSpiral,
                _ => issues.push(format!(
                    "“{name}” was to be a flat spiral, but it is not a helix, so that was left \
                     out."
                )),
            }
            kind
        }

        FeatureKindRecord::LoftEnds(ends) => {
            let mut kind = restore_kind(&ends.feature, name, texts, issues);

            match &mut kind {
                FeatureKind::Loft(loft) => {
                    loft.closed = ends.closed;
                    loft.square_start = ends
                        .start
                        .as_ref()
                        .map(|text| restore_value(text, "start weight", "1", name, issues));
                    loft.square_end = ends
                        .end
                        .as_ref()
                        .map(|text| restore_value(text, "end weight", "1", name, issues));
                }

                _ => issues.push(format!(
                    "“{name}” was to close or leave its ends square, but it is not a loft, so \
                     that was left out."
                )),
            }
            kind
        }

        FeatureKindRecord::SweepShape(shaped) => {
            let mut kind = restore_kind(&shaped.feature, name, texts, issues);

            match &mut kind {
                FeatureKind::Solid(SolidFeature::Sweep(sweep)) => {
                    sweep.twist = restore_value(&shaped.twist, "twist", "0 deg", name, issues);
                    sweep.scale = restore_value(&shaped.scale, "end scale", "1", name, issues);
                }

                _ => issues.push(format!(
                    "“{name}” was to twist or scale along its path, but it is not a sweep, so \
                     that was left out."
                )),
            }
            kind
        }

        FeatureKindRecord::SweepShapeLaw(law) => {
            let mut kind = restore_kind(&law.feature, name, texts, issues);

            match &mut kind {
                FeatureKind::Solid(SolidFeature::Sweep(sweep)) => {
                    sweep.shape_law = law
                        .rows
                        .iter()
                        .map(|row| ShapeRow {
                            fraction: restore_value(
                                &row.fraction,
                                "table fraction",
                                "0.5",
                                name,
                                issues,
                            ),
                            twist: restore_value(&row.twist, "table twist", "0 deg", name, issues),
                            scale: restore_value(&row.scale, "table scale", "1", name, issues),
                        })
                        .collect();
                }

                _ => issues.push(format!(
                    "“{name}” was to follow a table of twists and scales along its path, but it \
                     is not a sweep, so that was left out."
                )),
            }
            kind
        }

        FeatureKindRecord::AlongHelix(along) => {
            let mut kind = restore_kind(&along.feature, name, texts, issues);
            let path = SweepPath::Helix {
                helix: FeatureId::from_raw(along.helix),
            };

            match &mut kind {
                FeatureKind::Solid(SolidFeature::Sweep(sweep)) => sweep.path = path,
                FeatureKind::Pipe(pipe) => pipe.path = path,
                _ => issues.push(format!(
                    "“{name}” was to follow a helix, but it is not a sweep or pipe, so that was \
                     left out."
                )),
            }
            kind
        }

        FeatureKindRecord::ExtrudeAlong(along) => {
            let mut kind = restore_kind(&along.feature, name, texts, issues);
            let direction = match &along.direction {
                Lenient::Read(direction) => restore_axis(direction),
                Lenient::Unreadable(_) => None,
            };

            match (&mut kind, direction) {
                (FeatureKind::Solid(SolidFeature::Extrude(extrude)), Some(direction)) => {
                    extrude.direction = Some(Box::new(direction));
                }

                (FeatureKind::Solid(SolidFeature::Extrude(_)), None) => issues.push(format!(
                    "The edge or axis that “{name}” runs along could not be read, so it runs \
                     square to its sketch."
                )),
                _ => issues.push(format!(
                    "“{name}” was to run along an edge or axis, but it is not an extrusion, so \
                     that was left out."
                )),
            }
            kind
        }

        FeatureKindRecord::SplitFaceSurface(surface) => {
            let mut kind = restore_kind(&surface.feature, name, texts, issues);
            let face = match &surface.face {
                Lenient::Read(face) => restore_attachment(face),
                Lenient::Unreadable(_) => None,
            };

            match (&mut kind, face) {
                (FeatureKind::SplitFace(split), Some(face)) => {
                    split.along = SplitAlong::Surface(face);
                    split.carry = SplitCarry::Square;
                }

                (FeatureKind::SplitFace(_), None) => issues.push(format!(
                    "The face whose surface “{name}” splits faces along could not be read, so it \
                     splits them along the YZ plane."
                )),
                _ => issues.push(format!(
                    "“{name}” was to split along the surface of a face, but it does not split \
                     faces, so that was left out."
                )),
            }
            kind
        }

        FeatureKindRecord::ChordFillet(chord) => {
            let mut kind = restore_kind(&chord.feature, name, texts, issues);

            match &mut kind {
                FeatureKind::Blend(blend) if blend.kind == BlendKind::Fillet => {
                    blend.sizing = FilletSizing::ChordLength;
                }

                _ => issues.push(format!(
                    "“{name}” was to be sized by chord length, but it is not a fillet, so it is \
                     sized as the feature it is."
                )),
            }
            kind
        }

        FeatureKindRecord::BlendGroups(grouped) => {
            let mut kind = restore_kind(&grouped.feature, name, texts, issues);
            let groups: Vec<EdgeGroup> = grouped
                .groups
                .iter()
                .filter_map(|group| match group {
                    Lenient::Read(EdgeGroupRecord::Face(face)) => {
                        restore_face(&face.face, face.origin, face.copy, &face.neighbours)
                            .map(EdgeGroup::Face)
                    }

                    Lenient::Read(EdgeGroupRecord::Body) => Some(EdgeGroup::Body),

                    Lenient::Read(EdgeGroupRecord::Convex) => {
                        Some(EdgeGroup::Rule(EdgeRule::Convex))
                    }

                    Lenient::Read(EdgeGroupRecord::Concave) => {
                        Some(EdgeGroup::Rule(EdgeRule::Concave))
                    }

                    Lenient::Read(EdgeGroupRecord::MadeBy(feature)) => Some(EdgeGroup::Rule(
                        EdgeRule::MadeBy(FeatureId::from_raw(*feature)),
                    )),
                    Lenient::Unreadable(_) => None,
                })
                .collect();

            if groups.len() < grouped.groups.len() {
                issues.push(format!(
                    "Some of the faces or kinds of edges “{name}” rounds could not be read and \
                     were left out."
                ));
            }

            match &mut kind {
                FeatureKind::Blend(blend) => blend.groups = groups,
                _ => issues.push(format!(
                    "“{name}” was to round every edge of faces, a body or a kind of edge, but it is not a fillet \
                     or chamfer, so that was left out."
                )),
            }
            kind
        }

        FeatureKindRecord::SplitFaceWrapped(wrapped) => {
            let mut kind = restore_kind(&wrapped.feature, name, texts, issues);

            match &mut kind {
                FeatureKind::SplitFace(split) => split.carry = SplitCarry::Wrapped,
                _ => issues.push(format!(
                    "“{name}” was to wrap curves onto a curved face, but it does not split faces, \
                     so that was left out."
                )),
            }
            kind
        }

        FeatureKindRecord::SplitFaceAlong(along) => {
            let mut kind = restore_kind(&along.feature, name, texts, issues);
            let direction = match &along.direction {
                Lenient::Read(direction) => restore_axis(direction),
                Lenient::Unreadable(_) => None,
            };

            match (&mut kind, direction) {
                (FeatureKind::SplitFace(split), Some(direction)) => {
                    split.carry = SplitCarry::Along(Box::new(direction));
                }

                (FeatureKind::SplitFace(_), None) => issues.push(format!(
                    "The edge or axis “{name}” carries its curves along could not be read, so it \
                     carries them square to their sketch."
                )),
                _ => issues.push(format!(
                    "“{name}” was to carry curves along an edge or axis, but it does not split \
                     faces, so that was left out."
                )),
            }
            kind
        }

        FeatureKindRecord::RevolveUpTo(up_to) => {
            let mut kind = restore_kind(&up_to.feature, name, texts, issues);
            let target = match &up_to.target {
                Lenient::Read(target) => restore_plane_reference(target),
                Lenient::Unreadable(_) => None,
            };

            match (&mut kind, target) {
                (FeatureKind::Solid(SolidFeature::Revolve(revolve)), Some(target)) => {
                    revolve.extent = RevolveExtent::up_to(target, up_to.reversed);
                }

                (FeatureKind::Solid(SolidFeature::Revolve(_)), None) => issues.push(format!(
                    "The face or plane that “{name}” turns up to could not be read, so it turns \
                     a full turn."
                )),
                _ => issues.push(format!(
                    "“{name}” was to turn up to a face or plane, but it is not a revolution, so \
                     that was left out."
                )),
            }
            kind
        }

        FeatureKindRecord::RevolveUpToNext(up_to) => {
            let mut kind = restore_kind(&up_to.feature, name, texts, issues);

            match &mut kind {
                FeatureKind::Solid(SolidFeature::Revolve(revolve)) => {
                    revolve.extent = RevolveExtent::up_to_next(up_to.reversed);
                }

                _ => issues.push(format!(
                    "“{name}” was to turn up to the next face, but it is not a revolution, so \
                     that was left out."
                )),
            }
            kind
        }

        FeatureKindRecord::RevolveUpToSurface(up_to) => {
            let mut kind = restore_kind(&up_to.feature, name, texts, issues);
            let face = match &up_to.face {
                Lenient::Read(face) => restore_attachment(face),
                Lenient::Unreadable(_) => None,
            };

            match (&mut kind, face) {
                (FeatureKind::Solid(SolidFeature::Revolve(revolve)), Some(face)) => {
                    revolve.extent = RevolveExtent::up_to_surface(face, up_to.reversed);
                }

                (FeatureKind::Solid(SolidFeature::Revolve(_)), None) => issues.push(format!(
                    "The face that “{name}” turns up to could not be read, so it turns a full \
                     turn."
                )),
                _ => issues.push(format!(
                    "“{name}” was to turn up to a face, but it is not a revolution, so that was \
                     left out."
                )),
            }
            kind
        }

        FeatureKindRecord::RevolveUpToBody(up_to) => {
            let mut kind = restore_kind(&up_to.feature, name, texts, issues);

            match &mut kind {
                FeatureKind::Solid(SolidFeature::Revolve(revolve)) => {
                    revolve.extent =
                        RevolveExtent::up_to_body(FeatureId::from_raw(up_to.body), up_to.reversed);
                }

                _ => issues.push(format!(
                    "“{name}” was to turn until its profile leaves a body, but it is not a \
                     revolution, so that was left out."
                )),
            }
            kind
        }

        FeatureKindRecord::RevolveOffset(offset) => {
            let mut kind = restore_kind(&offset.feature, name, texts, issues);

            match &mut kind {
                FeatureKind::Solid(SolidFeature::Revolve(revolve))
                    if revolve.extent.turns_up_to() =>
                {
                    let angle = restore_value(&offset.offset, "end offset", "0 deg", name, issues);

                    revolve.extent = revolve.extent.clone().with_offset(Some(angle));
                }

                _ => issues.push(format!(
                    "The end offset of “{name}” belongs to a revolution that does not turn up to \
                     a face or plane, so it was left out."
                )),
            }
            kind
        }

        FeatureKindRecord::SurfaceEnds(surfaces) => {
            let mut kind = restore_kind(&surfaces.feature, name, texts, issues);

            restore_surfaces(&mut kind, surfaces, name, issues);
            kind
        }

        FeatureKindRecord::BodyEnds(bodies) => {
            let mut kind = restore_kind(&bodies.feature, name, texts, issues);

            restore_body_ends(&mut kind, bodies, name, issues);
            kind
        }

        FeatureKindRecord::OffsetEnds(offsets) => {
            let mut kind = restore_kind(&offsets.feature, name, texts, issues);

            restore_offsets(&mut kind, offsets, name, issues);
            kind
        }

        FeatureKindRecord::ShapedSweep(shaped) => {
            let mut kind = restore_kind(&shaped.feature, name, texts, issues);
            let taper = shaped
                .taper
                .as_deref()
                .map(|text| restore_value(text, "taper angle", "0 deg", name, issues));
            let wall = shaped
                .wall
                .as_ref()
                .map(|record| restore_wall(record, name, issues));

            match &mut kind {
                FeatureKind::Solid(SolidFeature::Extrude(extrude)) => {
                    extrude.taper = taper.map(Box::new);
                    extrude.wall = wall.map(Box::new);
                }

                FeatureKind::Solid(SolidFeature::Revolve(revolve)) => {
                    revolve.wall = wall.map(Box::new);

                    if taper.is_some() {
                        issues.push(format!(
                            "“{name}” had a taper, but a revolution cannot taper, so it was left \
                             out."
                        ));
                    }
                }

                _ => issues.push(format!(
                    "“{name}” had a taper or a thin wall, but it is not an extrusion or a \
                     revolution, so they were left out."
                )),
            }
            kind
        }

        FeatureKindRecord::RevolveOneSide(one_side) => {
            let mut kind = restore_kind(&one_side.feature, name, texts, issues);

            match &mut kind {
                FeatureKind::Solid(SolidFeature::Revolve(revolve)) => {
                    revolve.side = Some(match one_side.side {
                        AxisSideRecord::Left => AxisSide::Left,
                        AxisSideRecord::Right => AxisSide::Right,
                    });
                }

                _ => issues.push(format!(
                    "“{name}” was to keep one side of its revolution axis, but it is not a \
                     revolution, so it keeps its whole profile."
                )),
            }
            kind
        }

        FeatureKindRecord::Sketch(sketch) => {
            let attachment = match &sketch.attachment {
                None => None,
                Some(Lenient::Read(record)) => restore_attachment(record),
                Some(Lenient::Unreadable(_)) => None,
            };

            if sketch.attachment.is_some() && attachment.is_none() {
                issues.push(format!(
                    "The face that “{name}” lies on could not be read, so the sketch stays where \
                     it was."
                ));
            }

            let attachment = attachment
                .map(|face| SketchAttachment::Face(Box::new(face.into())))
                .or_else(|| {
                    sketch
                        .datum
                        .map(|datum| SketchAttachment::Datum(FeatureId::from_raw(datum)))
                });
            let mut restored = restore_sketch(sketch, name, issues);

            let projections = restore_projections(sketch, &mut restored, name, issues);
            FeatureKind::Sketch(SketchFeature {
                sketch: restored,
                attachment,
                projections,
            })
        }

        FeatureKindRecord::Extrude(extrude) => {
            let mut value =
                |text: &str, what: &str| restore_value(text, what, "10 mm", name, issues);

            let extent = match &extrude.extent {
                ExtrudeExtentRecord::OneSide { distance, reversed } => {
                    ExtrudeExtent::one_side(value(distance, "distance"), *reversed)
                }

                ExtrudeExtentRecord::Symmetric { distance } => ExtrudeExtent::Symmetric {
                    distance: value(distance, "distance"),
                },
                ExtrudeExtentRecord::TwoSides { forward, backward } => ExtrudeExtent::two_sides(
                    value(forward, "forward distance"),
                    value(backward, "backward distance"),
                ),
            };
            FeatureKind::Solid(SolidFeature::Extrude(Extrude {
                sketch: FeatureId::from_raw(extrude.sketch),
                regions: restore_regions(
                    &extrude.regions,
                    &extrude.region_references,
                    name,
                    issues,
                ),
                extent,
                operation: restore_operation(extrude.operation),
                start: extrude.start.as_deref().map(|text| {
                    SolidStart::Distance(restore_value(text, "start offset", "0 mm", name, issues))
                }),
                other_bodies: Vec::new(),
                taper: None,
                wall: None,
                direction: None,
            }))
        }

        FeatureKindRecord::ExtrudeTo(extrude) => {
            let extent = match &extrude.extent {
                ExtrudeEndsRecord::OneSide { end, reversed } => ExtrudeExtent::OneSide {
                    end: restore_end(end, ("end", "distance"), name, issues),
                    reversed: *reversed,
                },
                ExtrudeEndsRecord::TwoSides { forward, backward } => ExtrudeExtent::TwoSides {
                    forward: restore_end(
                        forward,
                        ("forward end", "forward distance"),
                        name,
                        issues,
                    ),
                    backward: restore_end(
                        backward,
                        ("backward end", "backward distance"),
                        name,
                        issues,
                    ),
                },
            };
            FeatureKind::Solid(SolidFeature::Extrude(Extrude {
                sketch: FeatureId::from_raw(extrude.sketch),
                regions: restore_regions(
                    &extrude.regions,
                    &extrude.region_references,
                    name,
                    issues,
                ),
                extent,
                operation: restore_operation(extrude.operation),
                start: extrude.start.as_deref().map(|text| {
                    SolidStart::Distance(restore_value(text, "start offset", "0 mm", name, issues))
                }),
                other_bodies: Vec::new(),
                taper: None,
                wall: None,
                direction: None,
            }))
        }

        FeatureKindRecord::ExtrudeFrom(extrude) => {
            let extent = match &extrude.extent {
                ExtrudeFromExtentRecord::Symmetric { distance } => ExtrudeExtent::Symmetric {
                    distance: restore_value(distance, "distance", "10 mm", name, issues),
                },
                ExtrudeFromExtentRecord::OneSide { end, reversed } => ExtrudeExtent::OneSide {
                    end: restore_end(end, ("end", "distance"), name, issues),
                    reversed: *reversed,
                },

                ExtrudeFromExtentRecord::TwoSides { forward, backward } => {
                    ExtrudeExtent::TwoSides {
                        forward: restore_end(
                            forward,
                            ("forward end", "forward distance"),
                            name,
                            issues,
                        ),
                        backward: restore_end(
                            backward,
                            ("backward end", "backward distance"),
                            name,
                            issues,
                        ),
                    }
                }
            };
            FeatureKind::Solid(SolidFeature::Extrude(Extrude {
                sketch: FeatureId::from_raw(extrude.sketch),
                regions: restore_regions(
                    &extrude.regions,
                    &extrude.region_references,
                    name,
                    issues,
                ),
                extent,
                operation: restore_operation(extrude.operation),
                start: restore_start(&extrude.start, name, issues),
                other_bodies: Vec::new(),
                taper: None,
                wall: None,
                direction: None,
            }))
        }

        FeatureKindRecord::RevolveFrom(revolve) => {
            let mut value =
                |text: &str, what: &str| restore_value(text, what, "180 deg", name, issues);

            let extent = match &revolve.extent {
                RevolveFromExtentRecord::Full => RevolveExtent::Full,
                RevolveFromExtentRecord::OneSide { angle, reversed } => RevolveExtent::OneSide {
                    angle: value(angle, "angle"),
                    reversed: *reversed,
                },
                RevolveFromExtentRecord::Symmetric { angle } => RevolveExtent::Symmetric {
                    angle: value(angle, "angle"),
                },

                RevolveFromExtentRecord::TwoSides { forward, backward } => {
                    RevolveExtent::TwoSides {
                        forward: value(forward, "forward angle"),
                        backward: value(backward, "backward angle"),
                    }
                }
            };
            FeatureKind::Solid(SolidFeature::Revolve(Revolve {
                sketch: FeatureId::from_raw(revolve.sketch),
                regions: restore_regions(
                    &revolve.regions,
                    &revolve.region_references,
                    name,
                    issues,
                ),
                axis: restore_revolve_axis(&revolve.axis, name, issues),
                extent,
                operation: restore_operation(revolve.operation),
                start: restore_start(&revolve.start, name, issues),
                other_bodies: Vec::new(),
                side: None,
                wall: None,
            }))
        }

        FeatureKindRecord::Revolve(revolve) => {
            let mut value = |text: &str| restore_value(text, "angle", "360 deg", name, issues);

            let extent = match &revolve.extent {
                RevolveExtentRecord::Full => RevolveExtent::Full,
                RevolveExtentRecord::OneSide { angle, reversed } => RevolveExtent::OneSide {
                    angle: value(angle),
                    reversed: *reversed,
                },
                RevolveExtentRecord::Symmetric { angle } => RevolveExtent::Symmetric {
                    angle: value(angle),
                },
            };
            FeatureKind::Solid(SolidFeature::Revolve(Revolve {
                sketch: FeatureId::from_raw(revolve.sketch),
                regions: restore_regions(
                    &revolve.regions,
                    &revolve.region_references,
                    name,
                    issues,
                ),
                axis: restore_revolve_axis(&revolve.axis, name, issues),
                extent,
                operation: restore_operation(revolve.operation),
                start: None,
                other_bodies: Vec::new(),
                side: None,
                wall: None,
            }))
        }

        FeatureKindRecord::RevolveTwoAngles(revolve) => {
            let mut value =
                |text: &str, what: &str| restore_value(text, what, "180 deg", name, issues);

            let extent = RevolveExtent::TwoSides {
                forward: value(&revolve.forward, "forward angle"),
                backward: value(&revolve.backward, "backward angle"),
            };
            FeatureKind::Solid(SolidFeature::Revolve(Revolve {
                sketch: FeatureId::from_raw(revolve.sketch),
                regions: restore_regions(
                    &revolve.regions,
                    &revolve.region_references,
                    name,
                    issues,
                ),
                axis: restore_revolve_axis(&revolve.axis, name, issues),
                extent,
                operation: restore_operation(revolve.operation),
                start: None,
                other_bodies: Vec::new(),
                side: None,
                wall: None,
            }))
        }

        FeatureKindRecord::Fillet(record) => {
            FeatureKind::Blend(restore_blend(record, BlendKind::Fillet, name, issues))
        }

        FeatureKindRecord::Chamfer(record) => {
            FeatureKind::Blend(restore_blend(record, BlendKind::Chamfer, name, issues))
        }

        FeatureKindRecord::Shell(record) => FeatureKind::Shell(restore_shell(record, name, issues)),

        FeatureKindRecord::OffsetFace(record) => {
            FeatureKind::OffsetFace(restore_offset_face(record, name, issues))
        }

        FeatureKindRecord::DeleteFace(record) => {
            FeatureKind::DeleteFace(restore_delete_face(record, name, issues))
        }

        FeatureKindRecord::Emboss(record) => {
            FeatureKind::Emboss(restore_emboss(record, name, issues))
        }

        FeatureKindRecord::DraftedEmboss(record) => FeatureKind::Emboss(Emboss {
            draft: restore_value(&record.draft, "draft angle", "0 deg", name, issues),
            ..restore_emboss(&record.emboss, name, issues)
        }),

        FeatureKindRecord::MoveFace(record) => {
            FeatureKind::MoveFace(restore_move_face(record, name, issues))
        }

        FeatureKindRecord::Draft(record) => FeatureKind::Draft(restore_draft(record, name, issues)),

        FeatureKindRecord::ReplaceFace(record) => {
            FeatureKind::ReplaceFace(restore_replace_face(record, name, issues))
        }

        FeatureKindRecord::Sweep(record) => {
            FeatureKind::Solid(SolidFeature::Sweep(restore_sweep(record, name, issues)))
        }

        FeatureKindRecord::Thread(record) => {
            FeatureKind::Thread(restore_thread(record, name, issues))
        }

        FeatureKindRecord::Measurement(record) => {
            FeatureKind::from(restore_measurement(record, name, issues))
        }

        FeatureKindRecord::Remove(record) => FeatureKind::Remove(Remove {
            body: FeatureId::from_raw(record.body),
        }),
        FeatureKindRecord::Combine(record) => FeatureKind::Combine(Combine::new(
            FeatureId::from_raw(record.body),
            FeatureId::from_raw(record.tool),
            match record.operation {
                CombineOperationRecord::Join => CombineOperation::Join,
                CombineOperationRecord::Cut => CombineOperation::Cut,
                CombineOperationRecord::Intersect => CombineOperation::Intersect,
            },
        )),

        FeatureKindRecord::CombineTools(tools) => {
            let mut kind = restore_kind(&tools.feature, name, texts, issues);

            match &mut kind {
                FeatureKind::Combine(combine) => {
                    combine.more_tools = tools
                        .more_tools
                        .iter()
                        .copied()
                        .map(FeatureId::from_raw)
                        .collect();
                    combine.keep_tool = tools.keep_tool;
                }

                _ => issues.push(format!(
                    "“{name}” listed tool bodies to combine, but it is not a combine, so they \
                     were left out."
                )),
            }
            kind
        }

        FeatureKindRecord::Move(record) => {
            FeatureKind::Move(restore_move(record, false, name, issues))
        }

        FeatureKindRecord::Copy(record) => {
            FeatureKind::Move(restore_move(record, true, name, issues))
        }

        FeatureKindRecord::Mirror(record) => {
            let outcome = if record.keep_original {
                MirrorOutcome::AddToBody
            } else {
                MirrorOutcome::Replace
            };
            FeatureKind::Mirror(
                restore_mirror(record.body, &record.plane, name, issues).with_outcome(outcome),
            )
        }

        FeatureKindRecord::MirrorNewBody(record) => FeatureKind::Mirror(
            restore_mirror(record.body, &record.plane, name, issues)
                .with_outcome(MirrorOutcome::NewBody),
        ),
        FeatureKindRecord::Split(record) => FeatureKind::Split(restore_split(record, name, issues)),
        FeatureKindRecord::SplitAlong(record) => FeatureKind::Split(restore_split_along(record)),

        FeatureKindRecord::SplitSurface(record) => {
            FeatureKind::Split(restore_split_surface(record, name, issues))
        }

        FeatureKindRecord::FaceOnRoundMate(record) => {
            FeatureKind::Mate(restore_face_on_round_mate(record, name, issues))
        }

        FeatureKindRecord::SplitFace(record) => {
            FeatureKind::SplitFace(restore_split_face(record, name, issues))
        }

        FeatureKindRecord::Mate(record) => FeatureKind::Mate(restore_mate(record, name, issues)),

        FeatureKindRecord::FaceAxisMate(record) => {
            FeatureKind::Mate(restore_face_axis_mate(record, name, issues))
        }

        FeatureKindRecord::AngleMate(record) => {
            FeatureKind::Mate(restore_angle_mate(record, name, issues))
        }

        FeatureKindRecord::TangentMate(record) => {
            FeatureKind::Mate(restore_tangent_mate(record, name, issues))
        }

        FeatureKindRecord::PointMate(record) => {
            FeatureKind::Mate(restore_point_mate(record, name, issues))
        }

        FeatureKindRecord::Pipe(record) => FeatureKind::Pipe(restore_pipe(record, name, issues)),
        FeatureKindRecord::Coil(record) => FeatureKind::Coil(restore_coil(record, name, issues)),
        FeatureKindRecord::Helix(record) => FeatureKind::Helix(restore_helix(record, name, issues)),
        FeatureKindRecord::Rib(record) => FeatureKind::Rib(restore_rib(record, name, issues)),
        FeatureKindRecord::Loft(record) => FeatureKind::Loft(restore_loft(record, name, issues)),

        FeatureKindRecord::Primitive(record) => {
            FeatureKind::Primitive(restore_primitive(record, name, issues))
        }

        FeatureKindRecord::ReferenceImage(record) => FeatureKind::ReferenceImage(Box::new(
            restore_reference_image(record, name, &mut texts.pictures, issues),
        )),
        FeatureKindRecord::Scale(record) => FeatureKind::Scale(restore_scale(record, name, issues)),

        FeatureKindRecord::Hole(record) => {
            FeatureKind::Hole(restore_hole(record, HoleSizing::Typed, name, issues))
        }

        FeatureKindRecord::HoleByCircles(record) => {
            FeatureKind::Hole(restore_hole(record, HoleSizing::Circles, name, issues))
        }

        FeatureKindRecord::HoleScaledByCircles(record) => FeatureKind::Hole(restore_hole(
            record,
            HoleSizing::CirclesAndHeads,
            name,
            issues,
        )),

        FeatureKindRecord::LinearPattern(record) => {
            FeatureKind::from(restore_linear_pattern(record, name, issues))
        }

        FeatureKindRecord::CircularPattern(record) => {
            FeatureKind::from(restore_circular_pattern(record, name, issues))
        }

        FeatureKindRecord::Pattern(record) => {
            FeatureKind::from(restore_pattern(record, name, issues))
        }

        FeatureKindRecord::CurvePattern(record) => {
            FeatureKind::from(restore_curve_pattern(record, name, issues))
        }

        FeatureKindRecord::EdgeCurvePattern(record) => {
            FeatureKind::from(restore_edge_curve_pattern(record, name, issues))
        }

        FeatureKindRecord::PointPattern(record) => {
            FeatureKind::from(restore_point_pattern(record, name, issues))
        }

        FeatureKindRecord::Plane(record) => {
            FeatureKind::Datum(Datum::Plane(restore_datum_plane(record, name, issues)))
        }

        FeatureKindRecord::Axis(record) => {
            FeatureKind::Datum(Datum::Axis(restore_datum_axis(record, name, issues)))
        }

        FeatureKindRecord::Point(record) => {
            FeatureKind::Datum(Datum::Point(restore_datum_point(record, name, issues)))
        }

        FeatureKindRecord::PlaneThrough(record) => {
            FeatureKind::Datum(restore_plane_through(record, name, issues))
        }

        FeatureKindRecord::AxisThrough(record) => {
            FeatureKind::Datum(Datum::Axis(restore_axis_through(record, name, issues)))
        }

        FeatureKindRecord::PlaneConstruction(record) => {
            FeatureKind::Datum(restore_plane_construction(record, name, issues))
        }

        FeatureKindRecord::PointConstruction(record) => {
            FeatureKind::Datum(restore_point_construction(record, name, issues))
        }

        FeatureKindRecord::CoordinateSystem(record) => FeatureKind::Datum(Datum::Frame(Box::new(
            restore_coordinate_system(record, name, issues),
        ))),

        FeatureKindRecord::DatumConstruction(record) => {
            FeatureKind::Datum(restore_datum_construction(record, name, issues))
        }

        FeatureKindRecord::PointMidway(record) => {
            FeatureKind::Datum(restore_point_midway(record, name, issues))
        }

        FeatureKindRecord::Import(record) => FeatureKind::Import(restore_import(
            &StoredShape {
                source: &record.source,
                path: record.path.as_ref(),
                step: Some(&record.step),
                shares: None,
            },
            name,
            texts,
            issues,
        )),

        FeatureKindRecord::PlacedImport(record) => {
            FeatureKind::Import(restore_placed_import(record, name, texts, issues))
        }
    }
}

fn restore_revolve_axis(
    record: &RevolveAxisRecord,
    name: &str,
    issues: &mut Vec<String>,
) -> RevolveAxis {
    match record {
        RevolveAxisRecord::Sketch(line) => RevolveAxis::Sketch(EntityId::from_raw(*line)),
        RevolveAxisRecord::Model(axis) => match restore_axis(axis) {
            Some(axis) => RevolveAxis::Model(axis),

            None => {
                issues.push(format!(
                    "The axis of “{name}” could not be read, so it turns about the vertical axis \
                     of its sketch."
                ));
                RevolveAxis::Sketch(EntityId::VERTICAL_AXIS)
            }
        },
    }
}

fn restore_start(
    record: &Lenient<SolidStartRecord>,
    name: &str,
    issues: &mut Vec<String>,
) -> Option<SolidStart> {
    match record {
        Lenient::Read(SolidStartRecord::Distance(text)) => Some(SolidStart::Distance(
            restore_value(text, "start offset", "0 mm", name, issues),
        )),
        Lenient::Read(SolidStartRecord::Plane(target)) => match restore_plane_reference(target) {
            Some(target) => Some(SolidStart::Plane(target)),

            None => {
                issues.push(format!(
                    "The face or plane that “{name}” starts from could not be read, so it starts \
                     at its sketch plane."
                ));
                None
            }
        },

        Lenient::Unreadable(_) => {
            issues.push(format!(
                "Where “{name}” starts could not be read, so it starts at its sketch plane."
            ));
            None
        }
    }
}

fn restore_hole_end(record: &HoleUpToRecord, name: &str, issues: &mut Vec<String>) -> HoleDepth {
    let end = match &record.end {
        Lenient::Read(HoleEndRecord::UpToNext) => HoleDepth::up_to_next(),
        Lenient::Read(HoleEndRecord::UpToFace(target)) => match restore_plane_reference(target) {
            Some(target) => HoleDepth::up_to_face(target),

            None => {
                issues.push(format!(
                    "The face or plane that “{name}” is drilled up to could not be read, so it \
                     is drilled through all."
                ));
                return HoleDepth::ThroughAll;
            }
        },

        Lenient::Unreadable(_) => {
            issues.push(format!(
                "Where “{name}” ends could not be read, so it is drilled through all."
            ));
            return HoleDepth::ThroughAll;
        }
    };
    let offset = record
        .offset
        .as_deref()
        .map(|text| restore_value(text, "end offset", "0 mm", name, issues));
    end.with_offset(offset)
}

fn restore_surfaces(
    kind: &mut FeatureKind,
    record: &SurfaceEndsRecord,
    name: &str,
    issues: &mut Vec<String>,
) {
    let FeatureKind::Solid(SolidFeature::Extrude(extrude)) = kind else {
        issues.push(format!(
            "“{name}” ran up to curved faces, but it is not an extrusion, so they were left out."
        ));
        return;
    };
    let (forward, backward): (Option<&mut ExtrudeEnd>, Option<&mut ExtrudeEnd>) =
        match &mut extrude.extent {
            ExtrudeExtent::OneSide { end, .. } => (Some(end), None),
            ExtrudeExtent::TwoSides { forward, backward } => (Some(forward), Some(backward)),
            ExtrudeExtent::Symmetric { .. } => (None, None),
        };
    let what = if backward.is_some() {
        ("forward end", "backward end")
    } else {
        ("end", "backward end")
    };

    for ((end, face), what) in [(forward, &record.forward), (backward, &record.backward)]
        .into_iter()
        .zip([what.0, what.1])
    {
        let Some(face) = face else {
            continue;
        };
        let restored = match face {
            Lenient::Read(face) => restore_attachment(face),
            Lenient::Unreadable(_) => None,
        };
        match (end, restored) {
            (Some(end), Some(face)) => *end = ExtrudeEnd::up_to_surface(face),

            (Some(end), None) => {
                *end = ExtrudeEnd::Distance(Expression::Measure(10.0, Unit::Millimetre));
                issues.push(format!(
                    "The face that the {what} of “{name}” runs up to could not be read, so that \
                     end was set to 10 mm."
                ));
            }

            (None, _) => issues.push(format!(
                "“{name}” has no {what} to run up to a face, so that face was left out."
            )),
        }
    }
}

fn restore_body_ends(
    kind: &mut FeatureKind,
    record: &BodyEndsRecord,
    name: &str,
    issues: &mut Vec<String>,
) {
    let FeatureKind::Solid(SolidFeature::Extrude(extrude)) = kind else {
        issues.push(format!(
            "“{name}” ran up to where its profile leaves a body, but it is not an extrusion, so \
             that was left out."
        ));
        return;
    };
    let (forward, backward): (Option<&mut ExtrudeEnd>, Option<&mut ExtrudeEnd>) =
        match &mut extrude.extent {
            ExtrudeExtent::OneSide { end, .. } => (Some(end), None),
            ExtrudeExtent::TwoSides { forward, backward } => (Some(forward), Some(backward)),
            ExtrudeExtent::Symmetric { .. } => (None, None),
        };
    let what = if backward.is_some() {
        ("forward end", "backward end")
    } else {
        ("end", "backward end")
    };

    for ((end, body), what) in [(forward, record.forward), (backward, record.backward)]
        .into_iter()
        .zip([what.0, what.1])
    {
        let Some(body) = body else {
            continue;
        };
        match end {
            Some(end) => *end = ExtrudeEnd::up_to_body(FeatureId::from_raw(body)),
            None => issues.push(format!(
                "“{name}” has no {what} to run through a body, so that body was left out."
            )),
        }
    }
}

fn restore_offsets(
    kind: &mut FeatureKind,
    record: &OffsetEndsRecord,
    name: &str,
    issues: &mut Vec<String>,
) {
    let FeatureKind::Solid(SolidFeature::Extrude(extrude)) = kind else {
        issues.push(format!(
            "“{name}” had ends offset from the faces they run up to, but it is not an extrusion, \
             so the offsets were left out."
        ));
        return;
    };
    let (forward, backward): (Option<&mut ExtrudeEnd>, Option<&mut ExtrudeEnd>) =
        match &mut extrude.extent {
            ExtrudeExtent::OneSide { end, .. } => (Some(end), None),
            ExtrudeExtent::TwoSides { forward, backward } => (Some(forward), Some(backward)),
            ExtrudeExtent::Symmetric { .. } => (None, None),
        };
    let what = if backward.is_some() {
        ("forward end offset", "backward end offset")
    } else {
        ("end offset", "backward end offset")
    };

    for ((end, text), what) in [(forward, &record.forward), (backward, &record.backward)]
        .into_iter()
        .zip([what.0, what.1])
    {
        let Some(text) = text else {
            continue;
        };
        match end {
            Some(end) if end.takes_offset() => {
                let offset = restore_value(text, what, "0 mm", name, issues);

                *end = end.clone().with_offset(Some(offset));
            }

            _ => issues.push(format!(
                "The {what} of “{name}” belongs to an end that does not run up to a face, so it \
                 was left out."
            )),
        }
    }
}

fn restore_end(
    record: &Lenient<ExtrudeEndRecord>,
    (what, distance): (&str, &str),
    name: &str,
    issues: &mut Vec<String>,
) -> ExtrudeEnd {
    let fallback = || ExtrudeEnd::Distance(Expression::Measure(10.0, Unit::Millimetre));
    match record {
        Lenient::Read(ExtrudeEndRecord::Distance(text)) => {
            ExtrudeEnd::Distance(restore_value(text, distance, "10 mm", name, issues))
        }

        Lenient::Read(ExtrudeEndRecord::ThroughAll) => ExtrudeEnd::ThroughAll,
        Lenient::Read(ExtrudeEndRecord::UpToNext) => ExtrudeEnd::up_to_next(),

        Lenient::Read(ExtrudeEndRecord::UpToFace(target)) => {
            match restore_plane_reference(target) {
                Some(target) => ExtrudeEnd::up_to_face(target),

                None => {
                    issues.push(format!(
                    "The face or plane that the {what} of “{name}” runs up to could not be read, \
                     so that end was set to 10 mm."
                ));
                    fallback()
                }
            }
        }

        Lenient::Unreadable(_) => {
            issues.push(format!(
                "The {what} of “{name}” could not be read, so it was set to 10 mm."
            ));
            fallback()
        }
    }
}

fn restore_import(
    record: &StoredShape<'_>,
    name: &str,
    texts: &mut ImportTexts,
    issues: &mut Vec<String>,
) -> Import {
    let source = record.source;
    let unshaped = || (String::new(), None, StepText::new(""), None);
    let (digest, hash, step, plain) = match (record.step, record.shares) {
        (Some(field), _) => match field.text() {
            Some(plain) => {
                let hash = blake3::hash(plain.as_bytes());
                let digest = hash.to_hex().to_string();
                let step = texts
                    .texts
                    .entry(digest.clone())
                    .or_insert_with(|| field.kept())
                    .clone();
                (digest, Some(hash), step, Some(plain))
            }

            None => {
                issues.push(format!(
                    "The shape of “{name}”, imported from “{source}”, could not be unpacked, so \
                     the feature has no shape."
                ));
                unshaped()
            }
        },
        (None, Some(shares)) => match texts.texts.get(shares) {
            Some(step) => (shares.to_owned(), None, step.clone(), None),

            None => {
                issues.push(format!(
                    "The shape of “{name}”, imported from “{source}”, was kept with another \
                     import that could not be read, so the feature has no shape."
                ));
                unshaped()
            }
        },
        (None, None) => unshaped(),
    };
    let parse = |text: &str| match hash {
        Some(hash) => crate::step_cache::first_solid_hashed(text, hash),
        None => crate::step_cache::first_solid(text),
    };

    let solid = match texts.solids.get(&digest) {
        Some(solid) => solid.clone(),

        None => {
            let read = texts.read_ahead.remove(&digest).unwrap_or_else(|| {
                let plain = match plain {
                    Some(plain) => plain,
                    None => Cow::Owned(step.text().map(Cow::into_owned).unwrap_or_default()),
                };
                parse(&plain)
            });
            match read {
                Ok(read) => {
                    let read = read.unwrap_or_default();

                    if !digest.is_empty() {
                        texts.solids.insert(digest, read.clone());
                    }
                    read
                }

                Err(error) => {
                    issues.push(format!(
                        "The shape of “{name}”, imported from “{source}”, could not be read \
                         ({error}), so the feature has no shape."
                    ));
                    Arc::new(Solid::default())
                }
            }
        }
    };
    let import = Import::shared(source, solid, step);
    match record.path {
        Some(path) => import.from_file(PathBuf::from(path)),
        None => import,
    }
}

fn restore_placed_import(
    record: &PlacedImportRecord,
    name: &str,
    texts: &mut ImportTexts,
    issues: &mut Vec<String>,
) -> Import {
    let shape = StoredShape {
        source: &record.source,
        path: record.path.as_ref(),
        step: record.step.as_ref(),
        shares: record.shares.as_deref(),
    };
    let import = restore_import(&shape, name, texts, issues);
    let mut read = |texts: &[String; 3], what: &str, fallback: &str| {
        texts
            .each_ref()
            .map(|text| restore_value(text, what, fallback, name, issues))
    };

    let placement = BodyPlacement {
        offset: read(&record.offset, "placement distance", "0 mm"),
        turn: read(&record.turn, "placement turn", "0 deg"),
        ..BodyPlacement::default()
    };
    import.placed(placement)
}

pub(crate) fn restore_plane_reference(record: &PlaneReferenceRecord) -> Option<PlaneReference> {
    Some(match record {
        PlaneReferenceRecord::Principal(plane) => {
            PlaneReference::Principal(restore_principal_plane(*plane))
        }

        PlaneReferenceRecord::Datum(feature) => {
            PlaneReference::Datum(FeatureId::from_raw(*feature))
        }

        PlaneReferenceRecord::Face(attachment) => {
            PlaneReference::Face(restore_attachment(attachment)?)
        }

        PlaneReferenceRecord::Frame(frame) => PlaneReference::Frame {
            frame: FeatureId::from_raw(frame.frame),
            plane: restore_principal_plane(frame.plane),
        },
    })
}

fn restore_axis(record: &AxisReferenceRecord) -> Option<AxisReference> {
    Some(match record {
        AxisReferenceRecord::Principal(axis) => {
            AxisReference::Principal(restore_principal_axis(*axis))
        }

        AxisReferenceRecord::Datum(feature) => AxisReference::Datum(FeatureId::from_raw(*feature)),
        AxisReferenceRecord::Edge { body, edge } => AxisReference::Edge {
            body: FeatureId::from_raw(*body),
            edge: Box::new(restore_edge(edge)?),
        },
        AxisReferenceRecord::Face { body, face } => AxisReference::Face {
            body: FeatureId::from_raw(*body),
            face: restore_face(&face.face, face.origin, face.copy, &face.neighbours)?,
        },
        AxisReferenceRecord::SketchLine { sketch, entity } => AxisReference::Sketch {
            sketch: FeatureId::from_raw(*sketch),
            entity: EntityId::from_raw(*entity),
        },
        AxisReferenceRecord::Frame { frame, axis } => AxisReference::Frame {
            frame: FeatureId::from_raw(*frame),
            axis: restore_principal_axis(*axis),
        },
    })
}

fn restore_datum_plane(
    record: &DatumPlaneRecord,
    feature: &str,
    issues: &mut Vec<String>,
) -> DatumPlane {
    let base = restore_plane_reference(&record.base).unwrap_or_else(|| {
        issues.push(format!(
            "What “{feature}” was based on could not be read, so it is based on the XY plane."
        ));
        PlaneReference::Principal(PrincipalPlane::Xy)
    });
    let rotation = record.rotation.as_ref().and_then(|rotation| {
        let Some(axis) = restore_axis(&rotation.axis) else {
            issues.push(format!(
                "The axis “{feature}” turns about could not be read, so it no longer turns."
            ));
            return None;
        };
        Some(PlaneRotation {
            axis,
            angle: restore_value(&rotation.angle, "angle", "0 deg", feature, issues),
        })
    });
    DatumPlane {
        base,
        rotation,
        offset: restore_value(&record.offset, "offset", "0 mm", feature, issues),
    }
}

fn restore_coordinate_system(
    record: &CoordinateSystemRecord,
    feature: &str,
    issues: &mut Vec<String>,
) -> DatumFrame {
    let world = DatumFrame::world();
    let origin = match &record.origin {
        Lenient::Read(origin) => restore_point(origin),
        Lenient::Unreadable(_) => None,
    };
    let x_axis = match &record.x_axis {
        Lenient::Read(axis) => restore_axis(axis),
        Lenient::Unreadable(_) => None,
    };
    let plane = match &record.plane {
        Lenient::Read(plane) => restore_plane_reference(plane),
        Lenient::Unreadable(_) => None,
    };
    DatumFrame {
        origin: origin.unwrap_or_else(|| {
            issues.push(format!(
                "The origin of “{feature}” could not be read, so it stands at the origin."
            ));
            world.origin
        }),
        x_axis: x_axis.unwrap_or_else(|| {
            issues.push(format!(
                "The X axis of “{feature}” could not be read, so it runs along the X axis."
            ));
            world.x_axis
        }),
        plane: plane.unwrap_or_else(|| {
            issues.push(format!(
                "The plane of “{feature}” could not be read, so it lies on the XY plane."
            ));
            world.plane
        }),
        reverse_x: record.reverse_x,
        reverse_z: record.reverse_z,
    }
}

fn restore_datum_axis(
    record: &DatumAxisRecord,
    feature: &str,
    issues: &mut Vec<String>,
) -> DatumAxis {
    let restored = match record {
        DatumAxisRecord::Along(axis) => restore_axis(axis).map(DatumAxis::Along),
        DatumAxisRecord::Intersection([first, second]) => restore_plane_reference(first)
            .zip(restore_plane_reference(second))
            .map(|(first, second)| DatumAxis::Intersection(first, second)),
    };
    restored.unwrap_or_else(|| {
        issues.push(format!(
            "What “{feature}” runs along could not be read, so it runs along the Z axis."
        ));
        DatumAxis::Along(AxisReference::Principal(PrincipalAxis::Z))
    })
}

fn restore_point(record: &PointReferenceRecord) -> Option<PointReference> {
    Some(match record {
        PointReferenceRecord::Origin => PointReference::Origin,

        PointReferenceRecord::Datum(feature) => {
            PointReference::Datum(FeatureId::from_raw(*feature))
        }

        PointReferenceRecord::Vertex { body, vertex } => PointReference::Vertex {
            body: FeatureId::from_raw(*body),
            vertex: VertexName::from_digest(restore_digest(vertex)?),
        },
        PointReferenceRecord::Centre { body, edge } => PointReference::Centre {
            body: FeatureId::from_raw(*body),
            edge: Box::new(restore_edge(edge)?),
        },
        PointReferenceRecord::SurfaceCentre { body, face } => PointReference::SurfaceCentre {
            body: FeatureId::from_raw(*body),
            face: restore_face(&face.face, face.origin, face.copy, &face.neighbours)?,
        },
        PointReferenceRecord::Sketch { sketch, entity } => PointReference::Sketch {
            sketch: FeatureId::from_raw(*sketch),
            entity: EntityId::from_raw(*entity),
        },
        PointReferenceRecord::Frame(frame) => PointReference::Frame(FeatureId::from_raw(*frame)),
    })
}

fn restore_datum_point(
    record: &DatumPointRecord,
    feature: &str,
    issues: &mut Vec<String>,
) -> DatumPoint {
    let base = restore_point(&record.base).unwrap_or_else(|| {
        issues.push(format!(
            "The point “{feature}” is placed at could not be read, so it is at the origin."
        ));
        PointReference::Origin
    });
    let [x, y, z] = &record.offset;
    DatumPoint {
        base,
        offset: [
            restore_value(x, "offset along X", "0 mm", feature, issues),
            restore_value(y, "offset along Y", "0 mm", feature, issues),
            restore_value(z, "offset along Z", "0 mm", feature, issues),
        ],
    }
}

fn restore_plane_through(
    record: &PlaneThroughRecord,
    feature: &str,
    issues: &mut Vec<String>,
) -> Datum {
    let restored = match record {
        PlaneThroughRecord::Points([first, second, third]) => restore_point(first)
            .zip(restore_point(second))
            .zip(restore_point(third))
            .map(|((first, second), third)| PlaneThrough::Points([first, second, third])),
        PlaneThroughRecord::Midway([first, second]) => restore_plane_reference(first)
            .zip(restore_plane_reference(second))
            .map(|(first, second)| PlaneThrough::Midway(first, second)),
        PlaneThroughRecord::AxisAndPoint { axis, point } => restore_axis(axis)
            .zip(restore_point(point))
            .map(|(axis, point)| PlaneThrough::AxisAndPoint(axis, point)),
        PlaneThroughRecord::NormalTo { axis, point } => restore_axis(axis)
            .zip(restore_point(point))
            .map(|(axis, point)| PlaneThrough::NormalTo(axis, point)),
    };
    restored.map_or_else(
        || {
            issues.push(format!(
                "What “{feature}” passes through could not be read, so it is the XY plane."
            ));
            Datum::Plane(DatumPlane {
                base: PlaneReference::Principal(PrincipalPlane::Xy),
                rotation: None,
                offset: Expression::Measure(0.0, Unit::Millimetre),
            })
        },
        Datum::PlaneThrough,
    )
}

fn restore_station(
    record: &CurveStationRecord,
    feature: &str,
    issues: &mut Vec<String>,
) -> Option<CurveStation> {
    Some(CurveStation {
        body: FeatureId::from_raw(record.body),
        edge: Box::new(restore_edge(&record.edge)?),
        distance: restore_value(&record.distance, "distance", "0 mm", feature, issues),
    })
}

fn restore_plane_construction(
    record: &PlaneConstructionRecord,
    feature: &str,
    issues: &mut Vec<String>,
) -> Datum {
    let restored = match record {
        PlaneConstructionRecord::Tangent { body, face, toward } => {
            restore_face(&face.face, face.origin, face.copy, &face.neighbours)
                .zip(restore_point(toward))
                .map(|(face, toward)| {
                    PlaneThrough::Tangent(Box::new(FaceTangent {
                        body: FeatureId::from_raw(*body),
                        face,
                        toward,
                    }))
                })
        }

        PlaneConstructionRecord::SquareToCurve(station) => {
            restore_station(station, feature, issues)
                .map(|station| PlaneThrough::SquareToCurve(Box::new(station)))
        }

        PlaneConstructionRecord::Lines(lines) => {
            let [first, second] = lines.as_ref();

            restore_axis(first)
                .zip(restore_axis(second))
                .map(|(first, second)| PlaneThrough::Lines(first, second))
        }
    };
    restored.map_or_else(
        || {
            issues.push(format!(
                "What “{feature}” is placed by could not be read, so it is the XY plane."
            ));
            Datum::Plane(DatumPlane {
                base: PlaneReference::Principal(PrincipalPlane::Xy),
                rotation: None,
                offset: Expression::Measure(0.0, Unit::Millimetre),
            })
        },
        Datum::PlaneThrough,
    )
}

fn face_tangent_record(tangent: &FaceTangent) -> FaceTangentRecord {
    FaceTangentRecord {
        body: tangent.body.raw(),
        face: face_record(&tangent.face),
        toward: point_record(&tangent.toward),
    }
}

fn restore_face_tangent(record: &FaceTangentRecord) -> Option<Box<FaceTangent>> {
    let face = &record.face;
    let restored = restore_face(&face.face, face.origin, face.copy, &face.neighbours)
        .zip(restore_point(&record.toward))
        .map(|(face, toward)| FaceTangent {
            body: FeatureId::from_raw(record.body),
            face,
            toward,
        });
    restored.map(Box::new)
}

fn restore_datum_construction(
    record: &DatumConstructionRecord,
    feature: &str,
    issues: &mut Vec<String>,
) -> Datum {
    let restored = match record {
        DatumConstructionRecord::TangentAt(tangent) => restore_face_tangent(tangent)
            .map(|tangent| Datum::PlaneThrough(PlaneThrough::TangentAt(tangent))),
        DatumConstructionRecord::SquareToFace(tangent) => restore_face_tangent(tangent)
            .map(|tangent| Datum::Axis(DatumAxis::SquareToFace(tangent))),
        DatumConstructionRecord::EdgeMiddle { body, edge } => restore_edge(edge).map(|edge| {
            Datum::PointBy(PointBy::EdgeMiddle {
                body: FeatureId::from_raw(*body),
                edge: Box::new(edge),
            })
        }),

        DatumConstructionRecord::FaceCentre { body, face } => {
            restore_face(&face.face, face.origin, face.copy, &face.neighbours).map(|face| {
                Datum::PointBy(PointBy::FaceCentre {
                    body: FeatureId::from_raw(*body),
                    face,
                })
            })
        }
    };
    restored.unwrap_or_else(|| match record {
        DatumConstructionRecord::TangentAt(_) => {
            issues.push(format!(
                "What “{feature}” is placed by could not be read, so it is the XY plane."
            ));
            Datum::Plane(DatumPlane {
                base: PlaneReference::Principal(PrincipalPlane::Xy),
                rotation: None,
                offset: Expression::Measure(0.0, Unit::Millimetre),
            })
        }

        DatumConstructionRecord::SquareToFace(_) => {
            issues.push(format!(
                "What “{feature}” runs through could not be read, so it runs along the Z axis."
            ));
            Datum::Axis(DatumAxis::Along(AxisReference::Principal(PrincipalAxis::Z)))
        }

        DatumConstructionRecord::EdgeMiddle { .. } | DatumConstructionRecord::FaceCentre { .. } => {
            issues.push(format!(
                "What “{feature}” is placed by could not be read, so it is at the origin."
            ));
            Datum::Point(DatumPoint {
                base: PointReference::Origin,
                offset: [0, 1, 2].map(|_| Expression::Measure(0.0, Unit::Millimetre)),
            })
        }
    })
}

fn restore_point_construction(
    record: &PointConstructionRecord,
    feature: &str,
    issues: &mut Vec<String>,
) -> Datum {
    let restored = match record {
        PointConstructionRecord::LinesCross([first, second]) => restore_axis(first)
            .zip(restore_axis(second))
            .map(|(first, second)| PointBy::LinesCross(first, second)),
        PointConstructionRecord::AxisAndPlane { axis, plane } => restore_axis(axis)
            .zip(restore_plane_reference(plane))
            .map(|(axis, plane)| PointBy::AxisAndPlane(axis, plane)),

        PointConstructionRecord::ThreePlanes([first, second, third]) => {
            restore_plane_reference(first)
                .zip(restore_plane_reference(second))
                .zip(restore_plane_reference(third))
                .map(|((first, second), third)| PointBy::ThreePlanes([first, second, third]))
        }

        PointConstructionRecord::Along(station) => restore_station(station, feature, issues)
            .map(|station| PointBy::Along(Box::new(station))),
    };
    restored.map_or_else(
        || {
            issues.push(format!(
                "What “{feature}” is placed by could not be read, so it is at the origin."
            ));
            Datum::Point(DatumPoint {
                base: PointReference::Origin,
                offset: [0, 1, 2].map(|_| Expression::Measure(0.0, Unit::Millimetre)),
            })
        },
        Datum::PointBy,
    )
}

fn restore_point_midway(
    [first, second]: &[PointReferenceRecord; 2],
    feature: &str,
    issues: &mut Vec<String>,
) -> Datum {
    restore_point(first).zip(restore_point(second)).map_or_else(
        || {
            issues.push(format!(
                "What “{feature}” is placed by could not be read, so it is at the origin."
            ));
            Datum::Point(DatumPoint {
                base: PointReference::Origin,
                offset: [0, 1, 2].map(|_| Expression::Measure(0.0, Unit::Millimetre)),
            })
        },
        |(first, second)| Datum::PointBy(PointBy::Midway(first, second)),
    )
}

fn restore_axis_through(
    record: &AxisThroughRecord,
    feature: &str,
    issues: &mut Vec<String>,
) -> DatumAxis {
    let restored = match record {
        AxisThroughRecord::Points([first, second]) => restore_point(first)
            .zip(restore_point(second))
            .map(|(first, second)| DatumAxis::Points(first, second)),
        AxisThroughRecord::NormalTo { plane, point } => restore_plane_reference(plane)
            .zip(restore_point(point))
            .map(|(plane, point)| DatumAxis::NormalTo(plane, point)),
    };
    restored.unwrap_or_else(|| {
        issues.push(format!(
            "What “{feature}” runs through could not be read, so it runs along the Z axis."
        ));
        DatumAxis::Along(AxisReference::Principal(PrincipalAxis::Z))
    })
}

fn restore_pattern(record: &PatternRecord, feature: &str, issues: &mut Vec<String>) -> Pattern {
    let mut pattern = match &record.shape {
        PatternShapeRecord::Linear(linear) => restore_linear_pattern(linear, feature, issues),

        PatternShapeRecord::Circular(circular) => {
            restore_circular_pattern(circular, feature, issues)
        }
    };

    pattern.skipped = record
        .skipped
        .iter()
        .copied()
        .filter(|instance| {
            *instance != ORIGINAL_INSTANCE
                && instance.iter().all(|step| *step < MAX_PATTERN_INSTANCES)
        })
        .collect();
    pattern
}

struct CurveSettings<'a> {
    count: &'a str,
    spacing: &'a str,
    distance: bool,
    follow: bool,
    reversed: bool,
    skipped: &'a [[u32; 2]],
}

fn restore_curve(
    (body, path): (u64, CurvePatternPath),
    settings: CurveSettings<'_>,
    feature: &str,
    issues: &mut Vec<String>,
) -> Pattern {
    let mut pattern = Pattern::new(
        FeatureId::from_raw(body),
        PatternKind::Curve(CurvePattern {
            path,
            count: restore_value(settings.count, "count", "1", feature, issues),
            spacing: restore_value(settings.spacing, "spacing", "10 mm", feature, issues),
            measured: if settings.distance {
                CurveSpacing::Distance
            } else {
                CurveSpacing::Spread
            },
            orientation: if settings.follow {
                CopyOrientation::Following
            } else {
                CopyOrientation::Kept
            },
            reversed: settings.reversed,
        }),
    );

    pattern.skipped = settings
        .skipped
        .iter()
        .copied()
        .filter(|instance| {
            *instance != ORIGINAL_INSTANCE
                && instance.iter().all(|step| *step < MAX_PATTERN_INSTANCES)
        })
        .collect();
    pattern
}

fn restore_curve_pattern(
    record: &CurvePatternRecord,
    feature: &str,
    issues: &mut Vec<String>,
) -> Pattern {
    restore_curve(
        (
            record.body,
            CurvePatternPath::Sketch(FeatureId::from_raw(record.sketch)),
        ),
        CurveSettings {
            count: &record.count,
            spacing: &record.spacing,
            distance: record.distance,
            follow: record.follow,
            reversed: record.reversed,
            skipped: &record.skipped,
        },
        feature,
        issues,
    )
}

fn restore_edge_curve_pattern(
    record: &EdgeCurvePatternRecord,
    feature: &str,
    issues: &mut Vec<String>,
) -> Pattern {
    let edges: Vec<EdgeReference> = record
        .edges
        .iter()
        .filter_map(|edge| match edge {
            Lenient::Read(edge) => restore_edge(edge),
            Lenient::Unreadable(_) => None,
        })
        .collect();

    if edges.len() < record.edges.len() {
        issues.push(format!(
            "Some edges of the path of “{feature}” could not be read and were left out."
        ));
    }
    restore_curve(
        (
            record.body,
            CurvePatternPath::Edges {
                body: FeatureId::from_raw(record.path_body),
                edges,
            },
        ),
        CurveSettings {
            count: &record.count,
            spacing: &record.spacing,
            distance: record.distance,
            follow: record.follow,
            reversed: record.reversed,
            skipped: &record.skipped,
        },
        feature,
        issues,
    )
}

fn restore_point_pattern(
    record: &PointPatternRecord,
    feature: &str,
    issues: &mut Vec<String>,
) -> Pattern {
    let base = match &record.base {
        Lenient::Read(base) => restore_point(base),
        Lenient::Unreadable(_) => None,
    };
    let base = base.unwrap_or_else(|| {
        issues.push(format!(
            "The base point of “{feature}” could not be read, so it is the origin."
        ));
        PointReference::Origin
    });
    let mut pattern = Pattern::new(
        FeatureId::from_raw(record.body),
        PatternKind::Points(PointsPattern {
            sketch: FeatureId::from_raw(record.sketch),
            base,
        }),
    );

    pattern.skipped = record
        .skipped
        .iter()
        .copied()
        .filter(|instance| *instance != ORIGINAL_INSTANCE)
        .collect();
    pattern
}

fn measured(record: &DirectionRecord) -> LinearSpacing {
    if record.total {
        LinearSpacing::Total
    } else {
        LinearSpacing::BetweenCopies
    }
}

fn restore_direction(
    record: &DirectionRecord,
    which: &str,
    feature: &str,
    issues: &mut Vec<String>,
) -> Option<LinearDirection> {
    let axis = restore_axis(&record.axis)?;
    Some(LinearDirection {
        measured: measured(record),
        axis,
        count: restore_value(
            &record.count,
            &format!("{which}count"),
            "1",
            feature,
            issues,
        ),
        spacing: restore_value(
            &record.spacing,
            &format!("{which}spacing"),
            "10 mm",
            feature,
            issues,
        ),
        reversed: record.reversed,
    })
}

fn restore_linear_pattern(
    record: &LinearPatternRecord,
    feature: &str,
    issues: &mut Vec<String>,
) -> Pattern {
    let first = restore_direction(&record.first, "", feature, issues).unwrap_or_else(|| {
        issues.push(format!(
            "The direction of “{feature}” could not be read, so it runs along the X axis."
        ));
        LinearDirection {
            axis: AxisReference::Principal(PrincipalAxis::X),
            count: restore_value(&record.first.count, "count", "1", feature, issues),
            spacing: restore_value(&record.first.spacing, "spacing", "10 mm", feature, issues),
            measured: measured(&record.first),
            reversed: record.first.reversed,
        }
    });
    let second = record.second.as_ref().and_then(|second| {
        let restored = restore_direction(second, "second ", feature, issues);

        if restored.is_none() {
            issues.push(format!(
                "The second direction of “{feature}” could not be read, so it was left out."
            ));
        }
        restored
    });
    Pattern::new(
        FeatureId::from_raw(record.body),
        PatternKind::Linear { first, second },
    )
}

fn restore_circular_pattern(
    record: &CircularPatternRecord,
    feature: &str,
    issues: &mut Vec<String>,
) -> Pattern {
    let axis = record.axis.as_ref().and_then(|axis| {
        let restored = restore_axis(axis);

        if restored.is_none() {
            issues.push(format!(
                "The axis of “{feature}” could not be read; choose the axis it turns about."
            ));
        }
        restored
    });
    Pattern::new(
        FeatureId::from_raw(record.body),
        PatternKind::Circular(CircularPattern {
            axis,
            count: restore_value(&record.count, "count", "1", feature, issues),
            angle: restore_value(&record.angle, "angle", "360 deg", feature, issues),
            reversed: record.reversed,
        }),
    )
}

fn restore_hole(
    record: &HoleRecord,
    sizing: HoleSizing,
    feature: &str,
    issues: &mut Vec<String>,
) -> Hole {
    let mut value = |text: &str, what: &str, fallback: &str| {
        restore_value(text, what, fallback, feature, issues)
    };

    let diameter = value(&record.diameter, "diameter", "5 mm");
    let depth = match &record.depth {
        HoleDepthRecord::ThroughAll => HoleDepth::ThroughAll,
        HoleDepthRecord::Blind(depth) => HoleDepth::Blind(value(depth, "depth", "10 mm")),
    };
    let style = match &record.style {
        HoleStyleRecord::Plain => HoleStyle::Plain,
        HoleStyleRecord::Counterbore { diameter, depth } => HoleStyle::Counterbore {
            diameter: value(diameter, "counterbore diameter", "10 mm"),
            depth: value(depth, "counterbore depth", "3 mm"),
        },
        HoleStyleRecord::Countersink { diameter, angle } => HoleStyle::Countersink {
            diameter: value(diameter, "countersink diameter", "10 mm"),
            angle: value(angle, "countersink angle", "90 deg"),
        },
    };
    let shape = match &record.slot {
        None => HoleShape::Round,
        Some(slot) => HoleShape::Slot {
            length: value(&slot.length, "slot length", "10 mm"),
            angle: value(&slot.angle, "slot angle", "0 deg"),
        },
    };
    let standard = record.standard.as_ref().and_then(|standard| {
        let read = MetricSize::from_name(&standard.size)
            .zip(HoleFit::from_id(&standard.fit))
            .filter(|(size, fit)| size.offers(*fit))
            .map(|(size, fit)| HoleStandard { size, fit });

        if read.is_none() {
            issues.push(format!(
                "The standard size of “{feature}” ({} {}) is not one this version of caditor \
                 knows, so its sizes are kept as typed values.",
                standard.size, standard.fit
            ));
        }
        read
    });
    Hole {
        sketch: FeatureId::from_raw(record.sketch),
        body: FeatureId::from_raw(record.body),
        diameter,
        depth,
        style,
        reversed: record.reversed,
        shape,
        standard,
        sizing,
        bottom: HoleBottom::Flat,
        thread: restore_tapped_thread(record.thread.as_ref(), feature, issues),
    }
}

fn restore_axis_turn(
    record: &MoveAboutAxisRecord,
    feature: &str,
    issues: &mut Vec<String>,
) -> TurnCentre {
    let Some(axis) = restore_axis(&record.axis) else {
        issues.push(format!(
            "The axis “{feature}” turns about could not be read, so it turns about its body's \
             centre instead."
        ));
        return TurnCentre::Body;
    };
    TurnCentre::Axis(Box::new(AxisTurn {
        axis,
        angle: restore_value(&record.angle, "angle", "0 deg", feature, issues),
    }))
}

fn restore_move(record: &MoveRecord, copy: bool, feature: &str, issues: &mut Vec<String>) -> Move {
    let mut read = |texts: &[String; 3], what: &str, fallback: &str| {
        texts
            .each_ref()
            .map(|text| restore_value(text, what, fallback, feature, issues))
    };
    Move {
        body: FeatureId::from_raw(record.body),
        more_bodies: Vec::new(),
        offset: read(&record.offset, "distance", "0 mm"),
        turn: read(&record.turn, "turn", "0 deg"),
        copy,
        about: TurnCentre::Origin,
        frame: None,
    }
}

fn restore_mirror(
    body: u64,
    plane: &Lenient<PlaneReferenceRecord>,
    feature: &str,
    issues: &mut Vec<String>,
) -> Mirror {
    let plane = match plane {
        Lenient::Read(plane) => restore_plane_reference(plane),
        Lenient::Unreadable(_) => None,
    };
    let plane = plane.unwrap_or_else(|| {
        issues.push(format!(
            "The plane “{feature}” mirrors across could not be read, so it mirrors across the YZ \
             plane."
        ));
        PlaneReference::Principal(PrincipalPlane::Yz)
    });
    Mirror::new(FeatureId::from_raw(body), plane)
}

fn split_record(split: &Split) -> FeatureKindRecord {
    let along = match &split.along {
        SplitAlong::Plane(plane) => {
            return FeatureKindRecord::Split(SplitRecord {
                body: split.body.raw(),
                plane: Lenient::Read(plane_reference_record(plane)),
                flipped: split.flipped,
            });
        }

        SplitAlong::Unchosen => SplitToolRecord::Unchosen,
        SplitAlong::Body(tool) => SplitToolRecord::Body(tool.raw()),
        SplitAlong::Sketch(sketch) => SplitToolRecord::Sketch(sketch.raw()),

        SplitAlong::Surface(face) => {
            return FeatureKindRecord::SplitSurface(Box::new(SplitSurfaceRecord {
                body: split.body.raw(),
                face: Lenient::Read(attachment_record(face)),
                flipped: split.flipped,
            }));
        }
    };
    FeatureKindRecord::SplitAlong(Box::new(SplitAlongRecord {
        body: split.body.raw(),
        along,
        flipped: split.flipped,
    }))
}

fn face_mate_record(faces: &FaceMate) -> FaceMateRecord {
    FaceMateRecord {
        face: Lenient::Read(face_record(&faces.face)),
        target: Lenient::Read(plane_reference_record(&faces.target)),
        distance: faces.distance.to_stored_text(),
    }
}

fn axis_mate_record(axes: &AxisMate) -> AxisMateRecord {
    AxisMateRecord {
        axis: Lenient::Read(axis_record(&axes.axis)),
        target: Lenient::Read(axis_record(&axes.target)),
    }
}

fn face_pair_record(pair: &FacePair) -> FacePairRecord {
    FacePairRecord {
        face: Lenient::Read(face_record(&pair.face)),
        target: Lenient::Read(plane_reference_record(&pair.target)),
    }
}

fn point_target_record(target: &PointTarget) -> PointTargetRecord {
    match target {
        PointTarget::Point(target) => PointTargetRecord::Point(Lenient::Read(point_record(target))),

        PointTarget::Plane(plane) => {
            PointTargetRecord::Plane(Lenient::Read(plane_reference_record(plane)))
        }
    }
}

fn mate_kind_record(mate: &Mate) -> FeatureKindRecord {
    let body = mate.body.raw();
    let flipped = mate.flipped;
    match &mate.pair {
        MatePair::Faces(faces) => FeatureKindRecord::Mate(Box::new(MateRecord {
            body,
            pair: MatePairRecord::Faces(Box::new(face_mate_record(faces))),
            flipped,
        })),
        MatePair::Axes(axes) => FeatureKindRecord::Mate(Box::new(MateRecord {
            body,
            pair: MatePairRecord::Axes(Box::new(axis_mate_record(axes))),
            flipped,
        })),
        MatePair::FaceAxis(both) => FeatureKindRecord::FaceAxisMate(Box::new(FaceAxisMateRecord {
            body,
            faces: face_mate_record(&both.faces),
            axes: axis_mate_record(&both.axes),
            flipped,
        })),
        MatePair::Angle(angle) => FeatureKindRecord::AngleMate(Box::new(AngleMateRecord {
            body,
            sides: match &angle.sides {
                AngleSides::Faces(faces) => {
                    AngleSidesRecord::Faces(Box::new(face_pair_record(faces)))
                }

                AngleSides::Axes(axes) => AngleSidesRecord::Axes(Box::new(axis_mate_record(axes))),
            },
            angle: angle.angle.to_stored_text(),
        })),
        MatePair::Tangent(tangent) => FeatureKindRecord::TangentMate(Box::new(TangentMateRecord {
            body,
            sides: face_pair_record(tangent),
            flipped,
        })),

        MatePair::FaceOnRound(resting) => {
            FeatureKindRecord::FaceOnRoundMate(Box::new(FaceOnRoundMateRecord {
                body,
                face: Lenient::Read(face_record(&resting.face)),
                round_body: resting.round.body.raw(),
                round: Lenient::Read(face_record(&resting.round.face)),
                flipped,
            }))
        }

        MatePair::Point(point) => FeatureKindRecord::PointMate(Box::new(PointMateRecord {
            body,
            point: Lenient::Read(point_record(&point.point)),
            target: point_target_record(&point.target),
        })),
    }
}

fn restore_mating_face(
    face: &Lenient<FaceRecord>,
    what: &str,
    feature: &str,
    issues: &mut Vec<String>,
) -> FaceReference {
    let face = match face {
        Lenient::Read(face) => restore_face(&face.face, face.origin, face.copy, &face.neighbours),
        Lenient::Unreadable(_) => None,
    };
    face.unwrap_or_else(|| {
        issues.push(format!(
            "The {what} “{feature}” mates could not be read; choose it again."
        ));
        FaceReference::new(FaceName::from_digest(0), None, [])
    })
}

fn restore_mating_plane(
    target: &Lenient<PlaneReferenceRecord>,
    feature: &str,
    issues: &mut Vec<String>,
) -> PlaneReference {
    let target = match target {
        Lenient::Read(target) => restore_plane_reference(target),
        Lenient::Unreadable(_) => None,
    };
    target.unwrap_or_else(|| {
        issues.push(format!(
            "The face “{feature}” mates onto could not be read, so it mates onto the XY plane."
        ));
        PlaneReference::Principal(PrincipalPlane::Xy)
    })
}

fn restore_mating_point(
    point: &Lenient<PointReferenceRecord>,
    role: &str,
    feature: &str,
    issues: &mut Vec<String>,
) -> PointReference {
    let read = match point {
        Lenient::Read(point) => restore_point(point),
        Lenient::Unreadable(_) => None,
    };
    read.unwrap_or_else(|| {
        issues.push(format!(
            "The point “{feature}” {role} could not be read, so it is the origin."
        ));
        PointReference::Origin
    })
}

fn restore_face_mate(record: &FaceMateRecord, feature: &str, issues: &mut Vec<String>) -> FaceMate {
    FaceMate {
        face: restore_mating_face(&record.face, "face", feature, issues),
        target: restore_mating_plane(&record.target, feature, issues),
        distance: restore_value(&record.distance, "distance", "0 mm", feature, issues),
    }
}

fn restore_face_pair(
    record: &FacePairRecord,
    what: &str,
    feature: &str,
    issues: &mut Vec<String>,
) -> FacePair {
    FacePair {
        face: restore_mating_face(&record.face, what, feature, issues),
        target: restore_mating_plane(&record.target, feature, issues),
    }
}

fn restore_axis_mate(record: &AxisMateRecord, feature: &str, issues: &mut Vec<String>) -> AxisMate {
    let mut axis_or_z = |axis: &Lenient<AxisReferenceRecord>, role: &str| {
        let read = match axis {
            Lenient::Read(axis) => restore_axis(axis),
            Lenient::Unreadable(_) => None,
        };
        read.unwrap_or_else(|| {
            issues.push(format!(
                "The axis “{feature}” {role} could not be read, so it is the Z axis."
            ));
            AxisReference::Principal(PrincipalAxis::Z)
        })
    };

    let axis = axis_or_z(&record.axis, "mates");
    let target = axis_or_z(&record.target, "mates onto");
    AxisMate { axis, target }
}

fn restore_mate(record: &MateRecord, feature: &str, issues: &mut Vec<String>) -> Mate {
    let pair = match &record.pair {
        MatePairRecord::Faces(faces) => {
            MatePair::Faces(Box::new(restore_face_mate(faces, feature, issues)))
        }

        MatePairRecord::Axes(axes) => {
            MatePair::Axes(Box::new(restore_axis_mate(axes, feature, issues)))
        }
    };
    Mate {
        body: FeatureId::from_raw(record.body),
        pair,
        flipped: record.flipped,
    }
}

fn restore_face_axis_mate(
    record: &FaceAxisMateRecord,
    feature: &str,
    issues: &mut Vec<String>,
) -> Mate {
    let faces = restore_face_mate(&record.faces, feature, issues);
    let axes = restore_axis_mate(&record.axes, feature, issues);
    Mate {
        body: FeatureId::from_raw(record.body),
        pair: MatePair::FaceAxis(Box::new(FaceAxisMate { faces, axes })),
        flipped: record.flipped,
    }
}

fn restore_angle_mate(record: &AngleMateRecord, feature: &str, issues: &mut Vec<String>) -> Mate {
    let sides = match &record.sides {
        AngleSidesRecord::Faces(faces) => {
            AngleSides::Faces(restore_face_pair(faces, "face", feature, issues))
        }

        AngleSidesRecord::Axes(axes) => AngleSides::Axes(restore_axis_mate(axes, feature, issues)),
    };
    let angle = restore_value(&record.angle, "angle", "90 deg", feature, issues);
    Mate {
        body: FeatureId::from_raw(record.body),
        pair: MatePair::Angle(Box::new(AngleMate { sides, angle })),
        flipped: false,
    }
}

fn restore_tangent_mate(
    record: &TangentMateRecord,
    feature: &str,
    issues: &mut Vec<String>,
) -> Mate {
    let sides = restore_face_pair(&record.sides, "round face", feature, issues);
    Mate {
        body: FeatureId::from_raw(record.body),
        pair: MatePair::Tangent(Box::new(sides)),
        flipped: record.flipped,
    }
}

fn restore_point_mate(record: &PointMateRecord, feature: &str, issues: &mut Vec<String>) -> Mate {
    let point = restore_mating_point(&record.point, "mates", feature, issues);
    let target = match &record.target {
        PointTargetRecord::Point(target) => {
            PointTarget::Point(restore_mating_point(target, "mates onto", feature, issues))
        }

        PointTargetRecord::Plane(plane) => {
            PointTarget::Plane(restore_mating_plane(plane, feature, issues))
        }
    };
    Mate {
        body: FeatureId::from_raw(record.body),
        pair: MatePair::Point(Box::new(PointMate { point, target })),
        flipped: false,
    }
}

fn restore_split_along(record: &SplitAlongRecord) -> Split {
    Split {
        body: FeatureId::from_raw(record.body),
        along: match record.along {
            SplitToolRecord::Unchosen => SplitAlong::Unchosen,
            SplitToolRecord::Body(tool) => SplitAlong::Body(FeatureId::from_raw(tool)),
            SplitToolRecord::Sketch(sketch) => SplitAlong::Sketch(FeatureId::from_raw(sketch)),
        },
        flipped: record.flipped,
    }
}

fn restore_split_surface(
    record: &SplitSurfaceRecord,
    feature: &str,
    issues: &mut Vec<String>,
) -> Split {
    let face = match &record.face {
        Lenient::Read(face) => restore_attachment(face),
        Lenient::Unreadable(_) => None,
    };
    let along = face.map_or_else(
        || {
            issues.push(format!(
                "The face whose surface “{feature}” splits along could not be read, so it splits \
                 along the YZ plane."
            ));
            SplitAlong::Plane(PlaneReference::Principal(PrincipalPlane::Yz))
        },
        SplitAlong::Surface,
    );
    Split {
        body: FeatureId::from_raw(record.body),
        along,
        flipped: record.flipped,
    }
}

fn restore_face_on_round_mate(
    record: &FaceOnRoundMateRecord,
    feature: &str,
    issues: &mut Vec<String>,
) -> Mate {
    let face = restore_mating_face(&record.face, "flat face", feature, issues);
    let round = match &record.round {
        Lenient::Read(face) => restore_face(&face.face, face.origin, face.copy, &face.neighbours),
        Lenient::Unreadable(_) => None,
    };
    let round = round.unwrap_or_else(|| {
        issues.push(format!(
            "The round face “{feature}” rests its body on could not be read; choose it again."
        ));
        FaceReference::new(FaceName::from_digest(0), None, [])
    });
    Mate {
        body: FeatureId::from_raw(record.body),
        pair: MatePair::FaceOnRound(Box::new(FaceOnRound {
            face,
            round: FaceAttachment {
                body: FeatureId::from_raw(record.round_body),
                face: round,
            },
        })),
        flipped: record.flipped,
    }
}

fn restore_split(record: &SplitRecord, feature: &str, issues: &mut Vec<String>) -> Split {
    let plane = match &record.plane {
        Lenient::Read(plane) => restore_plane_reference(plane),
        Lenient::Unreadable(_) => None,
    };
    let plane = plane.unwrap_or_else(|| {
        issues.push(format!(
            "The plane “{feature}” splits along could not be read, so it splits along the YZ \
             plane."
        ));
        PlaneReference::Principal(PrincipalPlane::Yz)
    });
    Split {
        body: FeatureId::from_raw(record.body),
        along: SplitAlong::Plane(plane),
        flipped: record.flipped,
    }
}

fn primitive_record(primitive: &Primitive) -> PrimitiveRecord {
    let text = Expression::to_stored_text;
    PrimitiveRecord {
        shape: match &primitive.shape {
            PrimitiveShape::Box {
                length,
                width,
                height,
            } => PrimitiveShapeRecord::Box {
                length: text(length),
                width: text(width),
                height: text(height),
            },
            PrimitiveShape::Cylinder { diameter, height } => PrimitiveShapeRecord::Cylinder {
                diameter: text(diameter),
                height: text(height),
            },
            PrimitiveShape::Sphere { diameter } => PrimitiveShapeRecord::Sphere {
                diameter: text(diameter),
            },
            PrimitiveShape::Torus { diameter, tube } => PrimitiveShapeRecord::Torus {
                diameter: text(diameter),
                tube: text(tube),
            },
            PrimitiveShape::Cone {
                bottom,
                top,
                height,
            } => PrimitiveShapeRecord::Cone {
                bottom: text(bottom),
                top: text(top),
                height: text(height),
            },
            PrimitiveShape::Wedge {
                length,
                width,
                height,
                top,
            } => PrimitiveShapeRecord::Wedge {
                length: text(length),
                width: text(width),
                height: text(height),
                top: text(top),
            },
            PrimitiveShape::Prism {
                sides,
                diameter,
                height,
            } => PrimitiveShapeRecord::Prism {
                sides: text(sides),
                diameter: text(diameter),
                height: text(height),
            },
        },
        plane: Lenient::Read(plane_reference_record(&primitive.plane)),
        at: primitive.at.each_ref().map(text),
        anchor: match primitive.anchor {
            PrimitiveAnchor::Corner => PrimitiveAnchorRecord::Corner,
            PrimitiveAnchor::BaseCentre => PrimitiveAnchorRecord::BaseCentre,
            PrimitiveAnchor::Centre => PrimitiveAnchorRecord::Centre,
        },
        reversed: primitive.reversed,
        operation: operation_record(primitive.operation),
    }
}

fn restore_primitive(
    record: &PrimitiveRecord,
    feature: &str,
    issues: &mut Vec<String>,
) -> Primitive {
    let mut size = |text: &str, what: &str| restore_value(text, what, "10 mm", feature, issues);

    let shape = match &record.shape {
        PrimitiveShapeRecord::Box {
            length,
            width,
            height,
        } => PrimitiveShape::Box {
            length: size(length, "length"),
            width: size(width, "width"),
            height: size(height, "height"),
        },
        PrimitiveShapeRecord::Cylinder { diameter, height } => PrimitiveShape::Cylinder {
            diameter: size(diameter, "diameter"),
            height: size(height, "height"),
        },
        PrimitiveShapeRecord::Sphere { diameter } => PrimitiveShape::Sphere {
            diameter: size(diameter, "diameter"),
        },
        PrimitiveShapeRecord::Torus { diameter, tube } => PrimitiveShape::Torus {
            diameter: size(diameter, "diameter"),
            tube: restore_value(tube, "tube diameter", "2 mm", feature, issues),
        },
        PrimitiveShapeRecord::Cone {
            bottom,
            top,
            height,
        } => PrimitiveShape::Cone {
            bottom: size(bottom, "bottom diameter"),
            top: restore_value(top, "top diameter", "0 mm", feature, issues),
            height: restore_value(height, "height", "10 mm", feature, issues),
        },
        PrimitiveShapeRecord::Wedge {
            length,
            width,
            height,
            top,
        } => PrimitiveShape::Wedge {
            length: size(length, "length"),
            width: size(width, "width"),
            height: size(height, "height"),
            top: restore_value(top, "top length", "0 mm", feature, issues),
        },
        PrimitiveShapeRecord::Prism {
            sides,
            diameter,
            height,
        } => PrimitiveShape::Prism {
            sides: restore_value(sides, "number of sides", "6", feature, issues),
            diameter: restore_value(diameter, "diameter", "10 mm", feature, issues),
            height: restore_value(height, "height", "10 mm", feature, issues),
        },
    };
    let plane = match &record.plane {
        Lenient::Read(plane) => restore_plane_reference(plane),
        Lenient::Unreadable(_) => None,
    };
    let plane = plane.unwrap_or_else(|| {
        issues.push(format!(
            "The plane or face “{feature}” stands on could not be read, so it stands on the XY \
             plane."
        ));
        PlaneReference::Principal(PrincipalPlane::Xy)
    });
    let [along, across] = &record.at;
    Primitive {
        shape,
        plane,
        at: [
            restore_value(along, "position along X", "0 mm", feature, issues),
            restore_value(across, "position along Y", "0 mm", feature, issues),
        ],
        anchor: match record.anchor {
            PrimitiveAnchorRecord::Corner => PrimitiveAnchor::Corner,
            PrimitiveAnchorRecord::BaseCentre => PrimitiveAnchor::BaseCentre,
            PrimitiveAnchorRecord::Centre => PrimitiveAnchor::Centre,
        },
        reversed: record.reversed,
        operation: restore_operation(record.operation),
    }
}

fn restore_scale(record: &ScaleRecord, feature: &str, issues: &mut Vec<String>) -> Scale {
    Scale {
        body: FeatureId::from_raw(record.body),
        factor: restore_value(&record.factor, "scale factor", "1", feature, issues),
        center: record
            .center
            .each_ref()
            .map(|text| restore_value(text, "centre", "0 mm", feature, issues)),
        frame: None,
    }
}

fn restore_shell(record: &ShellRecord, feature: &str, issues: &mut Vec<String>) -> Shell {
    let thickness = restore_value(&record.thickness, "thickness", "1 mm", feature, issues);
    let open: Vec<FaceReference> = record
        .open
        .iter()
        .filter_map(|face| match face {
            Lenient::Read(face) => {
                restore_face(&face.face, face.origin, face.copy, &face.neighbours)
            }

            Lenient::Unreadable(_) => None,
        })
        .collect();

    if open.len() < record.open.len() {
        issues.push(format!(
            "Some faces opened by “{feature}” could not be read and were left closed."
        ));
    }

    let faces: Vec<FaceThickness> = record
        .faces
        .iter()
        .filter_map(|entry| match entry {
            Lenient::Read(entry) => Some(FaceThickness {
                face: restore_face(
                    &entry.face.face,
                    entry.face.origin,
                    entry.face.copy,
                    &entry.face.neighbours,
                )?,
                thickness: restore_value(&entry.thickness, "thickness", "1 mm", feature, issues),
            }),
            Lenient::Unreadable(_) => None,
        })
        .collect();

    if faces.len() < record.faces.len() {
        issues.push(format!(
            "Some faces given their own thickness by “{feature}” could not be read and take the \
             shell's thickness."
        ));
    }
    Shell {
        body: FeatureId::from_raw(record.body),
        open,
        thickness,
        side: match record.side {
            None | Some(ShellSideRecord::Inside) => ShellSide::Inside,
            Some(ShellSideRecord::Outside) => ShellSide::Outside,
            Some(ShellSideRecord::BothSides) => ShellSide::BothSides,
        },
        faces,
    }
}

fn restore_offset_face(
    record: &OffsetFaceRecord,
    feature: &str,
    issues: &mut Vec<String>,
) -> OffsetFace {
    let distance = restore_value(&record.distance, "distance", "1 mm", feature, issues);
    let faces: Vec<FaceReference> = record
        .faces
        .iter()
        .filter_map(|face| match face {
            Lenient::Read(face) => {
                restore_face(&face.face, face.origin, face.copy, &face.neighbours)
            }

            Lenient::Unreadable(_) => None,
        })
        .collect();

    if faces.len() < record.faces.len() {
        issues.push(format!(
            "Some faces moved by “{feature}” could not be read and were left where they are."
        ));
    }
    OffsetFace {
        body: FeatureId::from_raw(record.body),
        faces,
        distance,
        tangent: record.tangent,
    }
}

fn restore_delete_face(
    record: &DeleteFaceRecord,
    feature: &str,
    issues: &mut Vec<String>,
) -> DeleteFace {
    let faces: Vec<FaceReference> = record
        .faces
        .iter()
        .filter_map(|face| match face {
            Lenient::Read(face) => {
                restore_face(&face.face, face.origin, face.copy, &face.neighbours)
            }

            Lenient::Unreadable(_) => None,
        })
        .collect();

    if faces.len() < record.faces.len() {
        issues.push(format!(
            "Some faces deleted by “{feature}” could not be read and were left on the body."
        ));
    }
    DeleteFace {
        body: FeatureId::from_raw(record.body),
        faces,
    }
}

fn restore_draft(record: &DraftRecord, feature: &str, issues: &mut Vec<String>) -> Draft {
    let angle = restore_value(&record.angle, "angle", "0 deg", feature, issues);
    let beyond = record.beyond.as_ref().map(|beyond| {
        restore_value(
            beyond,
            "angle beyond the neutral plane",
            "0 deg",
            feature,
            issues,
        )
    });
    let faces: Vec<FaceReference> = record
        .faces
        .iter()
        .filter_map(|face| match face {
            Lenient::Read(face) => {
                restore_face(&face.face, face.origin, face.copy, &face.neighbours)
            }

            Lenient::Unreadable(_) => None,
        })
        .collect();

    if faces.len() < record.faces.len() {
        issues.push(format!(
            "Some faces drafted by “{feature}” could not be read and were left as they stand."
        ));
    }

    let neutral = match &record.neutral {
        Lenient::Read(plane) => restore_plane_reference(plane),
        Lenient::Unreadable(_) => None,
    };
    let neutral = neutral.unwrap_or_else(|| {
        issues.push(format!(
            "The neutral plane of “{feature}” could not be read, so it drafts from the XY plane."
        ));
        PlaneReference::Principal(PrincipalPlane::Xy)
    });
    let own: Vec<FaceAngle> = record
        .own
        .iter()
        .filter_map(|entry| match entry {
            Lenient::Read(entry) => Some(FaceAngle {
                face: restore_face(
                    &entry.face.face,
                    entry.face.origin,
                    entry.face.copy,
                    &entry.face.neighbours,
                )?,
                angle: restore_value(&entry.angle, "own angle", "0 deg", feature, issues),
            }),
            Lenient::Unreadable(_) => None,
        })
        .collect();

    if own.len() < record.own.len() {
        issues.push(format!(
            "Some faces given their own angle by “{feature}” could not be read and were left as \
             they stand."
        ));
    }
    Draft {
        body: FeatureId::from_raw(record.body),
        faces,
        neutral,
        angle,
        flipped: record.flipped,
        tangent: record.tangent,
        beyond,
        own,
    }
}

fn restore_replace_face(
    record: &ReplaceFaceRecord,
    feature: &str,
    issues: &mut Vec<String>,
) -> ReplaceFace {
    let faces: Vec<FaceReference> = record
        .faces
        .iter()
        .filter_map(|face| match face {
            Lenient::Read(face) => {
                restore_face(&face.face, face.origin, face.copy, &face.neighbours)
            }

            Lenient::Unreadable(_) => None,
        })
        .collect();

    if faces.len() < record.faces.len() {
        issues.push(format!(
            "Some faces replaced by “{feature}” could not be read and were left as they stand."
        ));
    }

    let target = record.target.as_ref().and_then(|target| {
        let restored = match target {
            Lenient::Read(plane) => restore_plane_reference(plane),
            Lenient::Unreadable(_) => None,
        };

        if restored.is_none() {
            issues.push(format!(
                "The target plane of “{feature}” could not be read, so it waits for a target to \
                 be chosen again."
            ));
        }
        restored
    });
    ReplaceFace {
        body: FeatureId::from_raw(record.body),
        faces,
        target,
    }
}

fn emboss_record(emboss: &Emboss) -> EmbossRecord {
    EmbossRecord {
        body: emboss.body.raw(),
        sketch: emboss.sketch.map(FeatureId::raw),
        depth: emboss.depth.to_stored_text(),
        faces: emboss
            .faces
            .iter()
            .map(|face| Lenient::Read(face_record(face)))
            .collect(),
        recessed: !emboss.form.is_raised(),
        regions: match &emboss.regions {
            RegionChoice::All => None,
            chosen @ RegionChoice::Chosen(_) => Some(regions_record(chosen)),
        },
        region_references: region_references_record(&emboss.regions),
    }
}

fn restore_emboss(record: &EmbossRecord, feature: &str, issues: &mut Vec<String>) -> Emboss {
    let depth = restore_value(&record.depth, "depth", "1 mm", feature, issues);
    let faces: Vec<FaceReference> = record
        .faces
        .iter()
        .filter_map(|face| match face {
            Lenient::Read(face) => {
                restore_face(&face.face, face.origin, face.copy, &face.neighbours)
            }

            Lenient::Unreadable(_) => None,
        })
        .collect();

    if faces.len() < record.faces.len() {
        issues.push(format!(
            "Some faces embossed by “{feature}” could not be read and were left plain."
        ));
    }
    Emboss {
        body: FeatureId::from_raw(record.body),
        faces,
        sketch: record.sketch.map(FeatureId::from_raw),
        regions: restore_regions(
            record.regions.as_ref().unwrap_or(&RegionsRecord::All),
            &record.region_references,
            feature,
            issues,
        ),
        depth,
        draft: Emboss::undrafted(),
        form: if record.recessed {
            EmbossForm::Recessed
        } else {
            EmbossForm::Raised
        },
    }
}

fn restore_move_face(record: &MoveFaceRecord, feature: &str, issues: &mut Vec<String>) -> MoveFace {
    let distance = restore_value(&record.distance, "distance", "0 mm", feature, issues);
    let angle = restore_value(&record.angle, "angle", "0 deg", feature, issues);
    let faces: Vec<FaceReference> = record
        .faces
        .iter()
        .filter_map(|face| match face {
            Lenient::Read(face) => {
                restore_face(&face.face, face.origin, face.copy, &face.neighbours)
            }

            Lenient::Unreadable(_) => None,
        })
        .collect();

    if faces.len() < record.faces.len() {
        issues.push(format!(
            "Some faces moved by “{feature}” could not be read and were left where they are."
        ));
    }

    let mut restored = |reference: &Option<Lenient<AxisReferenceRecord>>, what: &str| {
        let read = match reference {
            None => return None,
            Some(Lenient::Read(record)) => restore_axis(record),
            Some(Lenient::Unreadable(_)) => None,
        };

        if read.is_none() {
            issues.push(format!(
                "The {what} of “{feature}” could not be read, so it was left unchosen."
            ));
        }
        read
    };

    let direction = restored(&record.direction, "direction");
    let axis = restored(&record.axis, "tilt axis");
    MoveFace {
        body: FeatureId::from_raw(record.body),
        faces,
        distance,
        direction,
        angle,
        axis,
    }
}

fn restore_mirrored_faces(
    records: &[Lenient<FaceRecord>],
    feature: &str,
    issues: &mut Vec<String>,
) -> Vec<FaceReference> {
    let faces: Vec<FaceReference> = records
        .iter()
        .filter_map(|face| match face {
            Lenient::Read(face) => {
                restore_face(&face.face, face.origin, face.copy, &face.neighbours)
            }

            Lenient::Unreadable(_) => None,
        })
        .collect();

    if faces.is_empty() {
        issues.push(format!(
            "The faces “{feature}” mirrors could not be read, so it mirrors the whole body."
        ));
    } else if faces.len() < records.len() {
        issues.push(format!(
            "Some faces mirrored by “{feature}” could not be read and were left out."
        ));
    }
    faces
}

fn restore_split_face(
    record: &SplitFaceRecord,
    feature: &str,
    issues: &mut Vec<String>,
) -> SplitFace {
    let faces: Vec<FaceReference> = record
        .faces
        .iter()
        .filter_map(|face| match face {
            Lenient::Read(face) => {
                restore_face(&face.face, face.origin, face.copy, &face.neighbours)
            }

            Lenient::Unreadable(_) => None,
        })
        .collect();

    if faces.len() < record.faces.len() {
        issues.push(format!(
            "Some faces split by “{feature}” could not be read and were left whole."
        ));
    }

    let along = match &record.along {
        SplitFaceToolRecord::Plane(plane) => {
            let plane = match plane {
                Lenient::Read(plane) => restore_plane_reference(plane),
                Lenient::Unreadable(_) => None,
            };
            SplitAlong::Plane(plane.unwrap_or_else(|| {
                issues.push(format!(
                    "The plane “{feature}” splits faces along could not be read, so it splits \
                     them along the YZ plane."
                ));
                PlaneReference::Principal(PrincipalPlane::Yz)
            }))
        }

        SplitFaceToolRecord::Unchosen => SplitAlong::Unchosen,
        SplitFaceToolRecord::Body(tool) => SplitAlong::Body(FeatureId::from_raw(*tool)),
        SplitFaceToolRecord::Sketch(sketch) => SplitAlong::Sketch(FeatureId::from_raw(*sketch)),
    };
    SplitFace {
        body: FeatureId::from_raw(record.body),
        faces,
        along,
        carry: SplitCarry::Square,
    }
}

fn thread_record(thread: &Thread) -> ThreadRecord {
    ThreadRecord {
        body: thread.body.raw(),
        face: face_record(&thread.face),
        standard: thread.size.family().id().to_owned(),
        size: thread.size.id(),
        class: thread.class.id().to_owned(),
        left_handed: thread.hand == ThreadHand::Left,
        depth: match &thread.length {
            ThreadLength::Full => None,
            ThreadLength::Depth(depth) => Some(depth.to_stored_text()),
        },
        reversed: thread.reversed,
        modelled: thread.form == ThreadForm::Modelled,
    }
}

fn measurement_record(measurement: &Measurement) -> MeasurementRecord {
    let quantity = match &measurement.reading {
        Reading::Between {
            quantity: Between::Distance,
            ..
        } => MeasuredQuantityRecord::Distance,
        Reading::Between {
            quantity: Between::Angle,
            ..
        } => MeasuredQuantityRecord::Angle,
        Reading::Along { .. } => MeasuredQuantityRecord::Along,
        Reading::Of { quantity, .. } => match quantity {
            Of::Length => MeasuredQuantityRecord::Length,
            Of::Radius => MeasuredQuantityRecord::Radius,
            Of::Area => MeasuredQuantityRecord::Area,
            Of::Sweep => MeasuredQuantityRecord::Sweep,
            Of::Perimeter => MeasuredQuantityRecord::Perimeter,
            Of::Volume => MeasuredQuantityRecord::Volume,
            Of::Mass => MeasuredQuantityRecord::Mass,
        },
        Reading::Position { .. } => MeasuredQuantityRecord::Position,
    };
    MeasurementRecord {
        quantity,
        items: measurement
            .reading
            .items()
            .into_iter()
            .map(|item| Lenient::Read(measured_item_record(item)))
            .collect(),
        parameter: measurement.parameter.map(ParameterId::raw),
    }
}

fn measured_item_record(item: &MeasuredItem) -> MeasuredItemRecord {
    match item {
        MeasuredItem::Point(point) => MeasuredItemRecord::Point(point_record(point)),
        MeasuredItem::Axis(axis) => MeasuredItemRecord::Axis(axis_record(axis)),
        MeasuredItem::Plane(plane) => MeasuredItemRecord::Plane(plane_reference_record(plane)),
        MeasuredItem::Edge { body, edge } => MeasuredItemRecord::Edge {
            body: body.raw(),
            edge: Box::new(edge_record(edge)),
        },
        MeasuredItem::Face { body, face } => MeasuredItemRecord::Face {
            body: body.raw(),
            face: face_record(face),
        },
        MeasuredItem::Sketch { sketch, entity } => MeasuredItemRecord::Sketch {
            sketch: sketch.raw(),
            entity: entity.raw(),
        },
        MeasuredItem::Body(body) => MeasuredItemRecord::Body { body: body.raw() },
    }
}

fn restore_measured_item(record: &MeasuredItemRecord) -> Option<MeasuredItem> {
    Some(match record {
        MeasuredItemRecord::Point(point) => MeasuredItem::Point(restore_point(point)?),
        MeasuredItemRecord::Axis(axis) => MeasuredItem::Axis(restore_axis(axis)?),
        MeasuredItemRecord::Plane(plane) => MeasuredItem::Plane(restore_plane_reference(plane)?),
        MeasuredItemRecord::Edge { body, edge } => MeasuredItem::Edge {
            body: FeatureId::from_raw(*body),
            edge: Box::new(restore_edge(edge)?),
        },
        MeasuredItemRecord::Face { body, face } => MeasuredItem::Face {
            body: FeatureId::from_raw(*body),
            face: restore_face(&face.face, face.origin, face.copy, &face.neighbours)?,
        },
        MeasuredItemRecord::Sketch { sketch, entity } => MeasuredItem::Sketch {
            sketch: FeatureId::from_raw(*sketch),
            entity: EntityId::from_raw(*entity),
        },
        MeasuredItemRecord::Body { body } => MeasuredItem::Body(FeatureId::from_raw(*body)),
    })
}

fn restore_measurement(
    record: &MeasurementRecord,
    feature: &str,
    issues: &mut Vec<String>,
) -> Measurement {
    let wanted = match record.quantity {
        MeasuredQuantityRecord::Along => 3,
        MeasuredQuantityRecord::Distance
        | MeasuredQuantityRecord::Angle
        | MeasuredQuantityRecord::Position => 2,
        MeasuredQuantityRecord::Length
        | MeasuredQuantityRecord::Radius
        | MeasuredQuantityRecord::Area
        | MeasuredQuantityRecord::Sweep
        | MeasuredQuantityRecord::Perimeter
        | MeasuredQuantityRecord::Volume
        | MeasuredQuantityRecord::Mass => 1,
    };
    let items: Vec<MeasuredItem> = record
        .items
        .iter()
        .take(wanted)
        .filter_map(|item| match item {
            Lenient::Read(item) => restore_measured_item(item),
            Lenient::Unreadable(_) => None,
        })
        .collect();

    if items.len() < wanted {
        let instead = match record.quantity {
            MeasuredQuantityRecord::Along | MeasuredQuantityRecord::Position => {
                "from the origin or along the X axis"
            }

            _ => "from the origin",
        };

        issues.push(format!(
            "What “{feature}” measures could not be read in full, so it measures {instead} \
             instead; measure again and keep the measurement."
        ));
    }

    let along_x = || MeasuredItem::Axis(AxisReference::Principal(PrincipalAxis::X));
    let mut items = items.into_iter();

    let mut next = || {
        items
            .next()
            .unwrap_or(MeasuredItem::Point(PointReference::Origin))
    };

    let reading = match record.quantity {
        MeasuredQuantityRecord::Distance => Reading::Between {
            quantity: Between::Distance,
            first: next(),
            second: next(),
        },
        MeasuredQuantityRecord::Angle => Reading::Between {
            quantity: Between::Angle,
            first: next(),
            second: next(),
        },

        MeasuredQuantityRecord::Along => {
            let first = next();
            let second = next();
            let axis = items.next().unwrap_or_else(along_x);
            Reading::Along {
                first,
                second,
                axis,
            }
        }

        MeasuredQuantityRecord::Length => Reading::Of {
            quantity: Of::Length,
            item: next(),
        },
        MeasuredQuantityRecord::Sweep => Reading::Of {
            quantity: Of::Sweep,
            item: next(),
        },
        MeasuredQuantityRecord::Perimeter => Reading::Of {
            quantity: Of::Perimeter,
            item: next(),
        },
        MeasuredQuantityRecord::Radius => Reading::Of {
            quantity: Of::Radius,
            item: next(),
        },
        MeasuredQuantityRecord::Area => Reading::Of {
            quantity: Of::Area,
            item: next(),
        },
        MeasuredQuantityRecord::Volume => Reading::Of {
            quantity: Of::Volume,
            item: next(),
        },
        MeasuredQuantityRecord::Mass => Reading::Of {
            quantity: Of::Mass,
            item: next(),
        },

        MeasuredQuantityRecord::Position => {
            let item = next();
            let axis = items.next().unwrap_or_else(along_x);
            Reading::Position { item, axis }
        }
    };
    Measurement {
        reading,
        parameter: record.parameter.map(ParameterId::from_raw),
    }
}

fn restore_thread(record: &ThreadRecord, feature: &str, issues: &mut Vec<String>) -> Thread {
    let face = restore_face(
        &record.face.face,
        record.face.origin,
        record.face.copy,
        &record.face.neighbours,
    )
    .unwrap_or_else(|| {
        issues.push(format!(
            "The face threaded by “{feature}” could not be read; choose it again."
        ));
        FaceReference::new(FaceName::from_digest(0), None, [])
    });
    let family = ThreadFamily::from_id(&record.standard).unwrap_or_else(|| {
        issues.push(format!(
            "The thread standard of “{feature}” could not be read, so it was set to ISO metric \
             coarse."
        ));
        ThreadFamily::MetricCoarse
    });
    let size = ThreadSize::from_id(family, &record.size).unwrap_or_else(|| {
        let fallback = family.nearest(DEFAULT_THREAD_DIAMETER, ThreadSide::External);

        issues.push(format!(
            "The thread size of “{feature}” could not be read, so it was set to {}.",
            fallback.label()
        ));
        fallback
    });
    let class = family.class_from_id(&record.class).unwrap_or_else(|| {
        let fallback = family.default_class(ThreadSide::Internal);

        issues.push(format!(
            "The thread class of “{feature}” could not be read, so it was set to {}.",
            fallback.label()
        ));
        fallback
    });
    let length = match &record.depth {
        None => ThreadLength::Full,
        Some(depth) => ThreadLength::Depth(restore_value(
            depth,
            "thread depth",
            "10 mm",
            feature,
            issues,
        )),
    };
    Thread {
        body: FeatureId::from_raw(record.body),
        face,
        size,
        class,
        hand: if record.left_handed {
            ThreadHand::Left
        } else {
            ThreadHand::Right
        },
        length,
        reversed: record.reversed,
        form: form_of(record.modelled),
    }
}

fn form_of(modelled: bool) -> ThreadForm {
    if modelled {
        ThreadForm::Modelled
    } else {
        ThreadForm::Cosmetic
    }
}

fn restore_blend(
    record: &BlendRecord,
    kind: BlendKind,
    feature: &str,
    issues: &mut Vec<String>,
) -> Blend {
    let size = restore_value(&record.size, kind.size_name(), "1 mm", feature, issues);
    let edges: Vec<EdgeReference> = record
        .edges
        .iter()
        .filter_map(|edge| match edge {
            Lenient::Read(edge) => restore_edge(edge),
            Lenient::Unreadable(_) => None,
        })
        .collect();

    if edges.len() < record.edges.len() {
        issues.push(format!(
            "Some edges chosen for “{feature}” could not be read and were left out."
        ));
    }
    Blend {
        kind,
        body: FeatureId::from_raw(record.body),
        edges,
        groups: Vec::new(),
        size,
        form: ChamferForm::Equal,
        flipped: false,
        sizing: FilletSizing::Radius,
    }
}

pub(crate) fn restore_edge(record: &EdgeRecord) -> Option<EdgeReference> {
    let face = |text: &str| restore_digest(text).map(FaceName::from_digest);
    let vertex = |text: &str| restore_digest(text).map(VertexName::from_digest);
    let [first, second] = &record.faces;
    let [from, to] = &record.ends;
    let [first_copy, second_copy] = record.copies.unwrap_or_default();
    let [first_origin, second_origin] = record.origins.unwrap_or_default();

    let first_origin = first_origin.map(|origin| restore_copied_origin(origin, first_copy));
    let second_origin = second_origin.map(|origin| restore_copied_origin(origin, second_copy));

    let mut sides = [(face(first)?, first_origin), (face(second)?, second_origin)];

    sides.sort_by_key(|(name, _)| *name);
    Some(
        EdgeReference::new(
            EdgeName::from_digest(restore_digest(&record.name)?),
            sides.map(|(name, _)| name),
            [vertex(from)?, vertex(to)?],
        )
        .with_origins(sides.map(|(_, origin)| origin))
        .with_rank(record.rank),
    )
}

fn restore_wall(record: &Lenient<WallRecord>, feature: &str, issues: &mut Vec<String>) -> Wall {
    match record {
        Lenient::Read(record) => Wall {
            thickness: restore_value(&record.thickness, "wall thickness", "1 mm", feature, issues),
            side: match record.side {
                WallSideRecord::Inside => WallSide::Inside,
                WallSideRecord::Outside => WallSide::Outside,
                WallSideRecord::Centred => WallSide::Centred,
            },
        },

        Lenient::Unreadable(_) => {
            issues.push(format!(
                "The thin wall of “{feature}” could not be read, so it was set to 1 mm, centred \
                 on its curves."
            ));
            Wall {
                thickness: Expression::parse_stored("1 mm").unwrap_or(Expression::Number(1.0)),
                side: WallSide::Centred,
            }
        }
    }
}

pub(crate) fn restore_value(
    text: &str,
    what: &str,
    fallback: &str,
    feature: &str,
    issues: &mut Vec<String>,
) -> Expression {
    if let Ok(value) = Expression::parse_stored(text) {
        return value;
    }

    issues.push(format!(
        "The {what} of “{feature}” could not be read, so it was set to {fallback}."
    ));
    Expression::parse_stored(fallback).unwrap_or(Expression::Number(10.0))
}

fn restore_region_reference(
    key: RegionKey,
    record: Option<&RegionReferenceRecord>,
) -> RegionReference {
    let Some(record) = record else {
        return RegionReference::of_key(key);
    };
    let boundary = record
        .boundary
        .iter()
        .filter_map(|piece| {
            Some(BoundaryPiece {
                entity: piece.entity,
                side: match piece.side {
                    SideRecord::Left => Side::Left,
                    SideRecord::Right => Side::Right,
                },
                piece: restore_digest(&piece.piece)?,
            })
        })
        .collect();
    let anchor = record
        .anchor
        .map(Point2::from_array)
        .filter(|anchor| anchor.is_finite());
    RegionReference::new(key, boundary, anchor)
}

fn restore_regions(
    record: &RegionsRecord,
    references: &RegionReferencesRecord,
    feature: &str,
    issues: &mut Vec<String>,
) -> RegionChoice {
    let RegionsRecord::Chosen(keys) = record else {
        return RegionChoice::All;
    };
    let reference_at = |index: usize| match references.as_ref()?.get(index)? {
        Lenient::Read(record) => Some(record),
        Lenient::Unreadable(_) => None,
    };

    let read: Vec<RegionReference> = keys
        .iter()
        .enumerate()
        .filter_map(|(index, key)| {
            let key = RegionKey::from_digest(restore_digest(key)?);
            Some(restore_region_reference(key, reference_at(index)))
        })
        .collect();

    if read.len() == keys.len() {
        return RegionChoice::Chosen(read);
    }

    if read.is_empty() {
        issues.push(format!(
            "The chosen regions of “{feature}” could not be read, so all regions are used."
        ));
        return RegionChoice::All;
    }

    issues.push(format!(
        "Some chosen regions of “{feature}” could not be read and were left out."
    ));
    RegionChoice::Chosen(read)
}

fn restore_operation(record: OperationRecord) -> BodyOperation {
    match record {
        OperationRecord::NewBody => BodyOperation::NewBody,
        OperationRecord::Add(body) => BodyOperation::Add(FeatureId::from_raw(body)),
        OperationRecord::Remove(body) => BodyOperation::Remove(FeatureId::from_raw(body)),
        OperationRecord::Intersect(body) => BodyOperation::Intersect(FeatureId::from_raw(body)),
    }
}

pub(crate) fn restore_sketch(
    record: &SketchRecord,
    feature: &str,
    issues: &mut Vec<String>,
) -> Sketch {
    let plane = restore_plane(record.plane).unwrap_or_else(|| {
        issues.push(format!(
            "The plane of “{feature}” could not be read, so the sketch was placed on the XY \
             plane."
        ));
        Plane::XY
    });
    let mut sketch = Sketch::new(plane);

    let mut readable = Vec::new();

    for entity in &record.entities {
        match entity {
            Lenient::Read(entity) => readable.push(entity),

            Lenient::Unreadable(value) => {
                issues.push(unreadable_item(feature, value, &ENTITY_KINDS, "an entity"))
            }
        }
    }

    let (texts, readable): (Vec<_>, Vec<_>) = readable
        .into_iter()
        .partition(|entity| matches!(entity.kind, EntityKindRecord::Text(_)));
    let (gears, readable): (Vec<_>, Vec<_>) = readable
        .into_iter()
        .partition(|entity| matches!(entity.kind, EntityKindRecord::Gear(_)));
    let (meshed_gears, readable): (Vec<_>, Vec<_>) = readable
        .into_iter()
        .partition(|entity| matches!(entity.kind, EntityKindRecord::MeshedGear(_)));
    let (sprockets, readable): (Vec<_>, Vec<_>) = readable
        .into_iter()
        .partition(|entity| matches!(entity.kind, EntityKindRecord::Sprocket(_)));
    let (points, others): (Vec<_>, Vec<_>) = readable
        .into_iter()
        .partition(|entity| matches!(entity.kind, EntityKindRecord::Point(_)));

    for record in points.into_iter().chain(others) {
        let Some(entity) = restore_entity(&record.kind) else {
            continue;
        };
        let label = format!("{} {}", entity.kind_name(), record.id);
        let id = EntityId::from_raw(record.id);
        let (entity, respaced) = with_knot_spans_apart(entity);

        if let Err(error) = sketch.insert_entity(id, entity) {
            issues.push(format!(
                "In “{feature}”, {label} was left out because {error}."
            ));
            continue;
        }

        if respaced {
            issues.push(format!(
                "In “{feature}”, the knot spans of {label} differed so much in length that the \
                 shortest vanished beside the longest, so they were spaced out again and its \
                 shape may have changed."
            ));
        }

        if record.construction
            && let Err(error) = sketch.set_construction(id, true)
        {
            issues.push(format!(
                "In “{feature}”, {label} was kept as ordinary geometry because {error}."
            ));
        }

        if let Some(original) = record.split_from
            && let Err(error) = sketch.set_split_from(id, Some(EntityId::from_raw(original)))
        {
            issues.push(format!(
                "In “{feature}”, {label} no longer counts as a piece of the curve it was split \
                 from because {error}."
            ));
        }
    }

    for record in texts {
        if let EntityKindRecord::Text(text) = &record.kind {
            restore_sketch_text(&mut sketch, record.id, text, feature, issues);
        }
    }

    for record in gears {
        if let EntityKindRecord::Gear(gear) = &record.kind {
            restore_sketch_gear(&mut sketch, record.id, gear, feature, issues);
        }
    }

    for record in meshed_gears {
        if let EntityKindRecord::MeshedGear(gear) = &record.kind {
            restore_sketch_meshed_gear(&mut sketch, record.id, gear, feature, issues);
        }
    }

    for record in sprockets {
        if let EntityKindRecord::Sprocket(gear) = &record.kind {
            restore_sketch_sprocket(&mut sketch, record.id, gear, feature, issues);
        }
    }

    for constraint in &record.constraints {
        match constraint {
            Lenient::Read(record) => restore_constraint(&mut sketch, record, feature, issues),
            Lenient::Unreadable(value) => issues.push(unreadable_item(
                feature,
                value,
                &CONSTRAINT_KINDS,
                "a constraint",
            )),
        }
    }

    sketch.reserve_ids_below(record.next_id);
    sketch
}

fn restore_sketch_gear(
    sketch: &mut Sketch,
    id: u64,
    record: &GearRecord,
    feature: &str,
    issues: &mut Vec<String>,
) {
    let label = format!("Gear {id}");
    let mut value = |name: &str, stored: &str, fallback: Expression| {
        Expression::parse_stored(stored).unwrap_or_else(|_| {
            issues.push(format!(
                "In “{feature}”, the {name} of {label} could not be read, so it was set to a \
                 standard value."
            ));
            fallback
        })
    };

    let gear = Gear {
        centre: EntityId::from_raw(record.centre),
        module: value(
            "module",
            &record.module,
            Expression::Measure(DEFAULT_GEAR_MODULE, Unit::Millimetre),
        ),
        teeth: value(
            "number of teeth",
            &record.teeth,
            Expression::Number(DEFAULT_GEAR_TEETH),
        ),
        pressure_angle: value(
            "pressure angle",
            &record.pressure_angle,
            Expression::Measure(DEFAULT_PRESSURE_ANGLE, Unit::Degree),
        ),
        profile_shift: value(
            "profile shift",
            &record.profile_shift,
            Expression::Number(0.0),
        ),
        root_fillet: value(
            "root fillet",
            &record.root_fillet,
            Expression::Measure(0.0, Unit::Millimetre),
        ),
        bore: value(
            "bore",
            &record.bore,
            Expression::Measure(0.0, Unit::Millimetre),
        ),
        backlash: record
            .backlash
            .as_deref()
            .map_or_else(no_backlash, |backlash| {
                value("backlash", backlash, no_backlash())
            }),
        turn: value("turn", &record.turn, Expression::Measure(0.0, Unit::Degree)),
        meshing: None,
        chain: None,
    };

    if let Err(error) = sketch.insert_gear(EntityId::from_raw(id), gear) {
        issues.push(format!(
            "In “{feature}”, {label} was left out because {error}."
        ));
    }
}

fn restore_sketch_sprocket(
    sketch: &mut Sketch,
    id: u64,
    record: &SprocketRecord,
    feature: &str,
    issues: &mut Vec<String>,
) {
    let label = format!("Sprocket {id}");
    let Some(chain) = ChainSize::find(&record.chain) else {
        issues.push(format!(
            "In “{feature}”, {label} was left out because its chain {} is not one this version \
             knows.",
            record.chain
        ));
        return;
    };
    let mut value = |name: &str, stored: &str, fallback: Expression| {
        Expression::parse_stored(stored).unwrap_or_else(|_| {
            issues.push(format!(
                "In “{feature}”, the {name} of {label} could not be read, so it was set to a \
                 standard value."
            ));
            fallback
        })
    };

    let gear = Gear::sprocket(
        EntityId::from_raw(record.centre),
        chain,
        value(
            "number of teeth",
            &record.teeth,
            Expression::Number(DEFAULT_SPROCKET_TEETH),
        ),
        value(
            "bore",
            &record.bore,
            Expression::Measure(0.0, Unit::Millimetre),
        ),
        value("turn", &record.turn, Expression::Measure(0.0, Unit::Degree)),
    );

    if let Err(error) = sketch.insert_gear(EntityId::from_raw(id), gear) {
        issues.push(format!(
            "In “{feature}”, {label} was left out because {error}."
        ));
    }
}

fn restore_sketch_meshed_gear(
    sketch: &mut Sketch,
    id: u64,
    record: &MeshedGearRecord,
    feature: &str,
    issues: &mut Vec<String>,
) {
    let label = format!("Gear {id}");
    let mut value = |name: &str, stored: &str, fallback: Expression| {
        Expression::parse_stored(stored).unwrap_or_else(|_| {
            issues.push(format!(
                "In “{feature}”, the {name} of {label} could not be read, so it was set to a \
                 standard value."
            ));
            fallback
        })
    };

    let gear = Gear::meshed(
        EntityId::from_raw(record.centre),
        EntityId::from_raw(record.driver),
        value(
            "number of teeth",
            &record.teeth,
            Expression::Number(DEFAULT_GEAR_TEETH),
        ),
        value(
            "bore",
            &record.bore,
            Expression::Measure(0.0, Unit::Millimetre),
        ),
        value(
            "direction",
            &record.direction,
            Expression::Measure(0.0, Unit::Degree),
        ),
    );

    if let Err(error) = sketch.insert_gear(EntityId::from_raw(id), gear) {
        issues.push(format!(
            "In “{feature}”, {label} was left out because {error}."
        ));
    }
}

fn restore_sketch_text(
    sketch: &mut Sketch,
    id: u64,
    record: &TextRecord,
    feature: &str,
    issues: &mut Vec<String>,
) {
    let label = format!("Text {id}");
    let height = Expression::parse_stored(&record.height).unwrap_or_else(|_| {
        issues.push(format!(
            "In “{feature}”, the height of {label} could not be read, so it was set to \
             {DEFAULT_TEXT_HEIGHT} mm."
        ));
        Expression::Measure(DEFAULT_TEXT_HEIGHT, Unit::Millimetre)
    });
    let angle = Expression::parse_stored(&record.angle).unwrap_or_else(|_| {
        issues.push(format!(
            "In “{feature}”, the angle of {label} could not be read, so it was set to 0°."
        ));
        Expression::Measure(0.0, Unit::Degree)
    });

    let text = Text {
        anchor: EntityId::from_raw(record.anchor),
        content: record.content.clone(),
        height,
        angle,
        bold: record.bold,
        italic: record.italic,
        align: record.align.into(),
    };

    if let Err(error) = sketch.insert_text(EntityId::from_raw(id), text) {
        issues.push(format!(
            "In “{feature}”, {label} (“{}”) was left out because {error}.",
            record.content
        ));
    }
}

fn with_knot_spans_apart(entity: Entity) -> (Entity, bool) {
    match entity {
        Entity::Spline { points, kind } => {
            let respaced = !kind.knots_stay_apart(points.len());
            let apart = kind.with_spans_apart(points.len());
            (
                Entity::Spline {
                    points,
                    kind: apart,
                },
                respaced,
            )
        }

        other => (other, false),
    }
}

fn restore_entity(record: &EntityKindRecord) -> Option<Entity> {
    let entity = EntityId::from_raw;
    Some(match record {
        EntityKindRecord::Point([x, y]) => Entity::Point(Point2::new(*x, *y)),
        EntityKindRecord::Line { start, end } => Entity::Line {
            start: entity(*start),
            end: entity(*end),
        },
        EntityKindRecord::Circle { center, radius } => Entity::Circle {
            center: entity(*center),
            radius: *radius,
        },
        EntityKindRecord::Arc { center, start, end } => Entity::Arc {
            center: entity(*center),
            start: entity(*start),
            end: entity(*end),
        },

        EntityKindRecord::Spline { control_points } => {
            Entity::spline(control_points.iter().copied().map(entity).collect())
        }

        EntityKindRecord::ClosedSpline { control_points } => Entity::Spline {
            points: control_points.iter().copied().map(entity).collect(),
            kind: SplineKind::Control { closed: true },
        },
        EntityKindRecord::FitSpline { fit_points } => Entity::Spline {
            points: fit_points.iter().copied().map(entity).collect(),
            kind: SplineKind::Fit {
                closed: false,
                spacing: FitSpacing::Even,
            },
        },
        EntityKindRecord::ClosedFitSpline { fit_points } => Entity::Spline {
            points: fit_points.iter().copied().map(entity).collect(),
            kind: SplineKind::Fit {
                closed: true,
                spacing: FitSpacing::Even,
            },
        },
        EntityKindRecord::CentripetalFitSpline { fit_points } => Entity::Spline {
            points: fit_points.iter().copied().map(entity).collect(),
            kind: SplineKind::fit(false),
        },
        EntityKindRecord::ClosedCentripetalFitSpline { fit_points } => Entity::Spline {
            points: fit_points.iter().copied().map(entity).collect(),
            kind: SplineKind::fit(true),
        },
        EntityKindRecord::Conic {
            start,
            apex,
            end,
            rho,
        } => Entity::Spline {
            points: vec![entity(*start), entity(*apex), entity(*end)],
            kind: SplineKind::Conic { rho: *rho },
        },
        EntityKindRecord::SplinePiece {
            control_points,
            lead,
            trail,
        } => Entity::Spline {
            points: control_points.iter().copied().map(entity).collect(),
            kind: SplineKind::Piece {
                lead: *lead,
                trail: *trail,
            },
        },
        EntityKindRecord::SplineKnots {
            control_points,
            spans,
        } => Entity::Spline {
            points: control_points.iter().copied().map(entity).collect(),
            kind: SplineKind::Knotted {
                spans: spans.clone(),
                closed: false,
            },
        },
        EntityKindRecord::ClosedSplineKnots {
            control_points,
            spans,
        } => Entity::Spline {
            points: control_points.iter().copied().map(entity).collect(),
            kind: SplineKind::Knotted {
                spans: spans.clone(),
                closed: true,
            },
        },
        EntityKindRecord::SplineDegree {
            control_points,
            degree,
            spans,
        } => Entity::Spline {
            points: control_points.iter().copied().map(entity).collect(),
            kind: SplineKind::Graded {
                degree: usize::try_from(*degree).unwrap_or(usize::MAX),
                spans: spans.clone(),
                closed: false,
            },
        },
        EntityKindRecord::ClosedSplineDegree {
            control_points,
            degree,
            spans,
        } => Entity::Spline {
            points: control_points.iter().copied().map(entity).collect(),
            kind: SplineKind::Graded {
                degree: usize::try_from(*degree).unwrap_or(usize::MAX),
                spans: spans.clone(),
                closed: true,
            },
        },
        EntityKindRecord::Ellipse {
            center,
            major,
            minor_radius,
        } => Entity::Ellipse {
            center: entity(*center),
            major: entity(*major),
            minor_radius: *minor_radius,
        },
        EntityKindRecord::EllipticalArc {
            center,
            major,
            minor_radius,
            start,
            end,
        } => Entity::EllipticalArc {
            center: entity(*center),
            major: entity(*major),
            minor_radius: *minor_radius,
            start: entity(*start),
            end: entity(*end),
        },

        EntityKindRecord::Text(_)
        | EntityKindRecord::Gear(_)
        | EntityKindRecord::MeshedGear(_)
        | EntityKindRecord::Sprocket(_) => {
            return None;
        }
    })
}

pub(crate) fn restore_digest(text: &str) -> Option<u128> {
    u128::from_str_radix(text, 16).ok()
}

fn face_turn_record(turn: FaceTurn) -> FaceTurnRecord {
    FaceTurnRecord {
        cos: turn.cos(),
        sin: turn.sin(),
    }
}

fn restore_face_turn(record: FaceTurnRecord) -> Option<FaceTurn> {
    FaceTurn::new(record.cos, record.sin)
}

pub(crate) fn restore_attachment(record: &AttachmentRecord) -> Option<FaceAttachment> {
    Some(FaceAttachment {
        body: FeatureId::from_raw(record.body),
        face: restore_face(&record.face, record.origin, record.copy, &record.neighbours)?,
    })
}

pub(crate) fn restore_face(
    face: &str,
    origin: Option<FaceOriginRecord>,
    copy: Option<CopyRecord>,
    neighbours: &[String],
) -> Option<FaceReference> {
    let neighbours = neighbours
        .iter()
        .map(|text| restore_digest(text).map(FaceName::from_digest))
        .collect::<Option<Vec<FaceName>>>()?;
    Some(FaceReference::new(
        FaceName::from_digest(restore_digest(face)?),
        origin.map(|origin| restore_copied_origin(origin, copy)),
        neighbours,
    ))
}

fn restore_copied_origin(origin: FaceOriginRecord, copy: Option<CopyRecord>) -> FaceOrigin {
    restore_origin(origin).with_copy(copy.map(|copy| FaceCopy {
        pattern: copy.pattern,
        index: copy.index,
    }))
}

fn restore_origin(origin: FaceOriginRecord) -> FaceOrigin {
    match origin {
        FaceOriginRecord::Side { feature, entity } => FaceOrigin::Side { feature, entity },
        FaceOriginRecord::StartCap { feature } => FaceOrigin::StartCap { feature },
        FaceOriginRecord::EndCap { feature } => FaceOrigin::EndCap { feature },
        FaceOriginRecord::Fillet { feature } => FaceOrigin::Fillet { feature },
        FaceOriginRecord::Chamfer { feature } => FaceOrigin::Chamfer { feature },
        FaceOriginRecord::Shell { feature } => FaceOrigin::Shell { feature },
        FaceOriginRecord::Imported { feature, face } => FaceOrigin::Imported { feature, face },
    }
}

fn restore_plane(record: PlaneRecord) -> Option<Plane> {
    Plane::from_frame(
        Point3::from_array(record.origin),
        Vector3::from_array(record.normal),
        Vector3::from_array(record.x_axis),
    )
}

fn restore_constraint(
    sketch: &mut Sketch,
    record: &ConstraintRecord,
    feature: &str,
    issues: &mut Vec<String>,
) {
    let constraint = constraint_from_record(&record.kind, |text, kind| {
        restore_dimension(sketch, text, kind, feature, issues)
    });
    let Some(constraint) = constraint else {
        return;
    };
    let id = ConstraintId::from_raw(record.id);
    if let Err(error) = sketch.insert_constraint(id, constraint) {
        issues.push(format!(
            "In “{feature}”, a constraint was left out because {error}."
        ));
    } else {
        if record.inactive
            && let Err(error) = sketch.set_active(id, false)
        {
            issues.push(format!(
                "In “{feature}”, a constraint was kept active because {error}."
            ));
        }

        if let Some(label) = record.label
            && let Err(error) = sketch.set_label_offset(id, Some(Vector2::from_array(label)))
        {
            issues.push(format!(
                "In “{feature}”, a dimension's label went back to its usual place because {error}."
            ));
        }
    }
}

fn constraint_from_record(
    record: &ConstraintKindRecord,
    mut value: impl FnMut(&str, DrawnValue) -> Option<Expression>,
) -> Option<Constraint> {
    let entity = EntityId::from_raw;
    let pair = |[a, b]: [u64; 2]| (entity(a), entity(b));
    Some(match record {
        ConstraintKindRecord::Coincident(ids) => {
            let (a, b) = pair(*ids);
            Constraint::Coincident(a, b)
        }

        ConstraintKindRecord::Horizontal(line) => Constraint::Horizontal(entity(*line)),
        ConstraintKindRecord::Vertical(line) => Constraint::Vertical(entity(*line)),

        ConstraintKindRecord::Parallel(ids) => {
            let (a, b) = pair(*ids);
            Constraint::Parallel(a, b)
        }

        ConstraintKindRecord::Perpendicular(ids) => {
            let (a, b) = pair(*ids);
            Constraint::Perpendicular(a, b)
        }

        ConstraintKindRecord::Tangent(ids) => {
            let (a, b) = pair(*ids);
            Constraint::Tangent(a, b)
        }

        ConstraintKindRecord::Equal(ids) => {
            let (a, b) = pair(*ids);
            Constraint::Equal(a, b)
        }

        ConstraintKindRecord::Distance {
            from,
            to,
            value: text,
            diameter,
        } => {
            let (from, to) = (entity(*from), entity(*to));

            let value = value(text, DrawnValue::Distance { from, to })?;
            if *diameter {
                Constraint::AxisDiameter {
                    point: from,
                    axis: to,
                    value: diameter_of_radius(value),
                }
            } else {
                Constraint::Distance { from, to, value }
            }
        }

        ConstraintKindRecord::Angle {
            from,
            to,
            reversed,
            value: text,
        } => {
            let (from, to, reversed) = (entity(*from), entity(*to), *reversed);

            let value = value(text, DrawnValue::Angle { from, to, reversed })?;
            Constraint::Angle {
                from,
                to,
                reversed,
                value,
            }
        }

        ConstraintKindRecord::Radius {
            entity: curve,
            value: text,
        } => {
            let curve = entity(*curve);
            let value = value(text, DrawnValue::Radius(curve))?;
            Constraint::Radius {
                entity: curve,
                value,
            }
        }

        ConstraintKindRecord::HorizontalPoints(ids) => {
            let (a, b) = pair(*ids);
            Constraint::HorizontalPoints(a, b.into())
        }

        ConstraintKindRecord::VerticalPoints(ids) => {
            let (a, b) = pair(*ids);
            Constraint::VerticalPoints(a, b.into())
        }

        ConstraintKindRecord::HorizontalThrough { point, through } => {
            Constraint::HorizontalPoints(entity(*point), through.target())
        }

        ConstraintKindRecord::VerticalThrough { point, through } => {
            Constraint::VerticalPoints(entity(*point), through.target())
        }

        ConstraintKindRecord::OnDirection {
            point,
            through,
            line,
            square,
        } => Constraint::OnDirection {
            point: entity(*point),
            through: through.target(),
            line: entity(*line),
            square: *square,
        },
        ConstraintKindRecord::Centroid { point, corners } => Constraint::Centroid {
            point: entity(*point),
            corners: corners.iter().map(|corner| entity(*corner)).collect(),
        },
        ConstraintKindRecord::Midpoint { point, line } => Constraint::Midpoint {
            point: entity(*point),
            curve: entity(*line),
        },

        ConstraintKindRecord::Concentric(ids) => {
            let (a, b) = pair(*ids);
            Constraint::Concentric(a, b)
        }

        ConstraintKindRecord::Collinear(ids) => {
            let (a, b) = pair(*ids);
            Constraint::Collinear(a, b)
        }

        ConstraintKindRecord::Symmetric {
            first,
            second,
            about,
        } => Constraint::Symmetric {
            first: entity(*first),
            second: entity(*second),
            about: entity(*about),
        },
        ConstraintKindRecord::Fix { point, at: [x, y] } => Constraint::Fix {
            point: entity(*point),
            at: Point2::new(*x, *y),
        },

        ConstraintKindRecord::HorizontalDistance {
            from,
            to,
            value: text,
        } => {
            let (from, to) = (entity(*from), entity(*to));

            let value = value(text, DrawnValue::HorizontalDistance { from, to })?;
            Constraint::HorizontalDistance { from, to, value }
        }

        ConstraintKindRecord::VerticalDistance {
            from,
            to,
            value: text,
        } => {
            let (from, to) = (entity(*from), entity(*to));

            let value = value(text, DrawnValue::VerticalDistance { from, to })?;
            Constraint::VerticalDistance { from, to, value }
        }

        ConstraintKindRecord::Diameter {
            entity: curve,
            value: text,
        } => {
            let curve = entity(*curve);
            let value = value(text, DrawnValue::Diameter(curve))?;
            Constraint::Diameter {
                entity: curve,
                value,
            }
        }

        ConstraintKindRecord::ArcLength { arc, value: text } => {
            let arc = entity(*arc);
            let value = value(text, DrawnValue::ArcLength(arc))?;
            Constraint::ArcLength { arc, value }
        }

        ConstraintKindRecord::Sweep { arc, value: text } => {
            let arc = entity(*arc);
            let value = value(text, DrawnValue::Sweep(arc))?;
            Constraint::Sweep { arc, value }
        }

        ConstraintKindRecord::Curvature(ids) => {
            let (a, b) = pair(*ids);
            Constraint::Curvature(a, b)
        }

        ConstraintKindRecord::MajorRadius {
            ellipse,
            value: text,
        } => {
            let ellipse = entity(*ellipse);
            let value = value(text, DrawnValue::MajorRadius(ellipse))?;
            Constraint::MajorRadius { ellipse, value }
        }

        ConstraintKindRecord::MinorRadius {
            ellipse,
            value: text,
        } => {
            let ellipse = entity(*ellipse);
            let value = value(text, DrawnValue::MinorRadius(ellipse))?;
            Constraint::MinorRadius { ellipse, value }
        }

        ConstraintKindRecord::Rho { conic, value: text } => {
            let conic = entity(*conic);
            let value = value(text, DrawnValue::Rho(conic))?;
            Constraint::Rho { conic, value }
        }

        ConstraintKindRecord::OnMinorAxis { point, ellipse } => Constraint::OnMinorAxis {
            point: entity(*point),
            ellipse: entity(*ellipse),
        },
        ConstraintKindRecord::SplineHandle { spline, line } => Constraint::SplineHandle {
            spline: entity(*spline),
            line: entity(*line),
        },
    })
}

const DIAMETER_PER_RADIUS: f64 = 2.0;

fn radius_of_diameter(diameter: &Expression) -> Expression {
    match *diameter {
        Expression::Measure(value, unit) => Expression::Measure(value / DIAMETER_PER_RADIUS, unit),
        Expression::Number(value) => Expression::Number(value / DIAMETER_PER_RADIUS),
        _ => Expression::binary(
            BinaryOperator::Divide,
            diameter.clone(),
            Expression::Number(DIAMETER_PER_RADIUS),
        ),
    }
}

fn diameter_of_radius(radius: Expression) -> Expression {
    match radius {
        Expression::Measure(value, unit) => Expression::Measure(value * DIAMETER_PER_RADIUS, unit),
        Expression::Number(value) => Expression::Number(value * DIAMETER_PER_RADIUS),

        Expression::Binary(BinaryOperator::Divide, diameter, divisor)
            if *divisor == Expression::Number(DIAMETER_PER_RADIUS) =>
        {
            *diameter
        }

        radius => Expression::binary(
            BinaryOperator::Multiply,
            radius,
            Expression::Number(DIAMETER_PER_RADIUS),
        ),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DrawnValue {
    Distance {
        from: EntityId,
        to: EntityId,
    },
    HorizontalDistance {
        from: EntityId,
        to: EntityId,
    },
    VerticalDistance {
        from: EntityId,
        to: EntityId,
    },
    Angle {
        from: EntityId,
        to: EntityId,
        reversed: bool,
    },
    Radius(EntityId),
    Diameter(EntityId),
    ArcLength(EntityId),
    Sweep(EntityId),
    MajorRadius(EntityId),
    MinorRadius(EntityId),
    Rho(EntityId),
}

impl DrawnValue {
    fn noun(self) -> &'static str {
        match self {
            Self::Distance { .. } => "a distance",
            Self::HorizontalDistance { .. } => "a horizontal distance",
            Self::VerticalDistance { .. } => "a vertical distance",
            Self::Angle { .. } => "an angle",
            Self::Radius(_) => "a radius",
            Self::Diameter(_) => "a diameter",
            Self::ArcLength(_) => "an arc length",
            Self::Sweep(_) => "a sweep",
            Self::MajorRadius(_) => "a major radius",
            Self::MinorRadius(_) => "a minor radius",
            Self::Rho(_) => "a rho",
        }
    }

    fn drawn_name(self) -> &'static str {
        match self {
            Self::Distance { .. }
            | Self::HorizontalDistance { .. }
            | Self::VerticalDistance { .. } => "drawn length",
            Self::Angle { .. } => "drawn angle",
            Self::Radius(_) => "drawn radius",
            Self::Diameter(_) => "drawn diameter",
            Self::ArcLength(_) => "drawn arc length",
            Self::Sweep(_) => "drawn sweep",
            Self::MajorRadius(_) => "drawn major radius",
            Self::MinorRadius(_) => "drawn minor radius",
            Self::Rho(_) => "drawn rho",
        }
    }

    fn measure(self, sketch: &Sketch) -> Option<Quantity> {
        let value = Expression::Number(0.0);
        let constraint = match self {
            Self::Distance { from, to } => Constraint::Distance { from, to, value },

            Self::HorizontalDistance { from, to } => {
                Constraint::HorizontalDistance { from, to, value }
            }

            Self::VerticalDistance { from, to } => Constraint::VerticalDistance { from, to, value },
            Self::Angle { from, to, reversed } => Constraint::Angle {
                from,
                to,
                reversed,
                value,
            },
            Self::Radius(entity) => Constraint::Radius { entity, value },
            Self::Diameter(entity) => Constraint::Diameter { entity, value },
            Self::ArcLength(arc) => Constraint::ArcLength { arc, value },
            Self::Sweep(arc) => Constraint::Sweep { arc, value },
            Self::MajorRadius(ellipse) => Constraint::MajorRadius { ellipse, value },
            Self::MinorRadius(ellipse) => Constraint::MinorRadius { ellipse, value },
            Self::Rho(conic) => Constraint::Rho { conic, value },
        };
        let measured = sketch.measured(&constraint)?;
        let quantity = match self {
            Self::Angle { .. } | Self::Sweep(_) => Quantity::angle(measured),
            Self::Rho(_) => Quantity::plain(measured),

            Self::Radius(_)
            | Self::Diameter(_)
            | Self::ArcLength(_)
            | Self::MajorRadius(_)
            | Self::MinorRadius(_)
                if measured <= 0.0 =>
            {
                return None;
            }

            Self::Distance { .. }
            | Self::HorizontalDistance { .. }
            | Self::VerticalDistance { .. }
            | Self::Radius(_)
            | Self::Diameter(_)
            | Self::ArcLength(_)
            | Self::MajorRadius(_)
            | Self::MinorRadius(_) => Quantity::length(measured),
        };
        Some(quantity)
    }
}

fn restore_dimension(
    sketch: &Sketch,
    text: &str,
    kind: DrawnValue,
    feature: &str,
    issues: &mut Vec<String>,
) -> Option<Expression> {
    if let Ok(value) = Expression::parse_stored(text) {
        return Some(value);
    }

    let noun = kind.noun();
    let Some(drawn) = kind.measure(sketch) else {
        issues.push(format!(
            "In “{feature}”, {noun} could not be read and was left out."
        ));
        return None;
    };

    issues.push(format!(
        "In “{feature}”, the value of {noun} could not be read, so it was set to its {}, \
         {drawn}.",
        kind.drawn_name()
    ));

    let unit = match kind {
        DrawnValue::Rho(_) => return Some(Expression::Number(drawn.value)),
        DrawnValue::Angle { .. } => Unit::Degree,
        _ => Unit::Millimetre,
    };
    Some(Expression::Measure(drawn.value, unit))
}

fn unreadable_item(feature: &str, item: &Value, known: &[&str], noun: &str) -> String {
    match unknown_kind(item, known) {
        Some(kind) => format!(
            "In “{feature}”, {noun} of a kind this version of caditor does not know ({kind}) was \
             left out. It may come from a newer version."
        ),
        None => format!("In “{feature}”, {noun} was damaged and was left out."),
    }
}
