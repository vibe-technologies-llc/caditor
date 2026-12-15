use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
};

use caditor_file::Settings;
use caditor_geometry::Vector3;
use egui::{Event, Key, KeyboardShortcut, Modifiers};

use crate::{
    analysis::AnalysisCommand,
    display_style::DisplayStyle,
    editing::Tool,
    queued::Pending,
    samples::Sample,
    section::SectionCommand,
    selection::{SelectionFilter, SketchSelectionFilter},
    shape_modes::ShapeMode,
    sketch_tools::ConstraintTool,
    variants::all_variants,
};

const SETTINGS_PREFIX: &str = "keys.";
const RESERVED_KEYS: [Key; 3] = [Key::Escape, Key::Enter, Key::Tab];
const MODIFIER_KEYS: [Key; 8] = [
    Key::ShiftLeft,
    Key::ShiftRight,
    Key::ControlLeft,
    Key::ControlRight,
    Key::AltLeft,
    Key::AltRight,
    Key::SuperLeft,
    Key::SuperRight,
];
const WIDGET_KEYS: [Key; 12] = [
    Key::Space,
    Key::Enter,
    Key::Tab,
    Key::Escape,
    Key::ArrowUp,
    Key::ArrowDown,
    Key::ArrowLeft,
    Key::ArrowRight,
    Key::PageUp,
    Key::PageDown,
    Key::Home,
    Key::End,
];
const KEPT_WHILE_DRAWING: [Key; 2] = [Key::Backspace, Key::Delete];
const TEXT_EDITING_KEYS: [Key; 14] = [
    Key::A,
    Key::C,
    Key::V,
    Key::X,
    Key::Y,
    Key::Z,
    Key::ArrowUp,
    Key::ArrowDown,
    Key::ArrowLeft,
    Key::ArrowRight,
    Key::Home,
    Key::End,
    Key::Backspace,
    Key::Delete,
];
const CTRL: &str = "Ctrl";
const ALT: &str = "Alt";
const SHIFT: &str = "Shift";

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum Command {
    Palette,
    New,
    NewFromTemplate,
    Open,
    Save,
    SaveAs,
    SaveAsTemplate,
    RevertToSaved,
    VersionHistory,
    ModelProperties,
    Import,
    Export,
    ExportImage,
    ExportAgain,
    ShowExportInFolder,
    OpenInSlicer,
    OpenInFusionApp,
    ImportParameters,
    ExportParameters,
    ImportConfigurations,
    ExportConfigurations,
    ExportSketch,
    ExportFace,
    KeepDrawingConstruction,
    Preferences,
    KeyboardShortcuts,
    Quit,
    Undo,
    UndoHistory,
    Redo,
    RepeatLast,
    NewSketch,
    FinishSketch,
    CancelSketch,
    ReverseArc,
    ChainArc,
    TakeBackPoint,
    FinishShape,
    CancelShape,
    MoreSides,
    FewerSides,
    MoreDegree,
    FewerDegree,
    Construction,
    ToggleConstraintActive,
    SplitCurve,
    BreakCurves,
    RespaceFitSplines,
    InsertSplinePoint,
    RaiseSplineDegree,
    LowerSplineDegree,
    AddTangentHandle,
    UnlinkProjection,
    RotateGeometry,
    ScaleGeometry,
    MoveGeometry,
    SelectAll,
    SelectFree,
    SelectOpenEnds,
    SelectRedundant,
    FindRelations,
    DimensionFromDatum,
    CheckSketch,
    CopyGeometry,
    CutGeometry,
    PasteGeometry,
    IntersectBody,
    ProjectSketch,
    ProjectOutline,
    SketchTool(Tool),
    ShapeMode(ShapeMode),
    Constraint(ConstraintTool),
    DeleteSelection,
    Extrude,
    Revolve,
    Sweep,
    Pipe,
    Loft,
    Coil,
    Rib,
    Hole,
    NewBox,
    NewCylinder,
    NewSphere,
    NewTorus,
    Thread,
    NewCone,
    NewWedge,
    NewPrism,
    Fillet,
    Chamfer,
    Shell,
    OffsetFace,
    DeleteFace,
    Emboss,
    MoveFace,
    Draft,
    ReplaceFace,
    SplitFace,
    Combine,
    Move,
    CopyBody,
    Mirror,
    Split,
    Scale,
    BodyAppearance,
    RenameBody,
    RemoveBody,
    GroupBodies,
    UngroupBodies,
    RenameBodyGroup,
    MoveOutOfBodyGroup,
    LinearPattern,
    CircularPattern,
    CurvePattern,
    PointPattern,
    DatumPlane,
    DatumAxis,
    DatumPoint,
    CoordinateSystem,
    Helix,
    FlatSpiral,
    InsertImage,
    ScaleModel,
    Configurations,
    Drawings,
    NewDrawing,
    ExportDrawingSheet,
    SheetInView,
    DrawingDimension,
    DrawingNote,
    DrawingCentreMarks,
    DrawingCrop,
    DrawingUncrop,
    DrawingCentreMark,
    DrawingCallout,
    DrawingBaseline,
    DrawingOrdinate,
    FitView,
    ZoomToBox,
    PreviousView,
    NextView,
    Measure,
    Interference,
    LargerInterface,
    SmallerInterface,
    NormalInterface,
    WiderPanel,
    NarrowerPanel,
    NormalPanel,
    View(StandardView),
    Camera(CameraMove),
    Turn(ViewTurn),
    Window(WindowStep),
    Filter(SelectionFilter),
    SketchFilter(SketchSelectionFilter),
    Style(DisplayStyle),
    Analysis(AnalysisCommand),
    Section(SectionCommand),
    HighlightNext,
    HighlightPrevious,
    ActivateHighlighted,
    ListUnderPointer,
    ContextMenu,
    HideSelection,
    HideOthers,
    IsolateBody,
    ExitIsolate,
    LookAtFace,
    LookAtSketch,
    SelectAllShapes,
    SelectTangentEdges,
    SelectTangentFaces,
    SelectHole,
    SelectBody,
    SelectFaceEdges,
    SelectInverse,
    SelectFeatureFaces,
    SelectLoop,
    SelectSimilar,
    SaveSelectionSet,
    SelectionSets,
    ToggleVisibility,
    ShowAll,
    TogglePrincipal,
    PrincipalOnlyWhenNeeded,
    ShowPrincipalWhenNeeded,
    Lighting,
    ResetLighting,
    ChooseBackdrop,
    ClearBackdrop,
    ToggleSketches,
    ToggleDatums,
    ToggleBodies,
    SaveView,
    SavedViews,
    SetHomeView,
    ResetHomeView,
    ToggleProjection,
    AutomaticProjection,
    ToggleSnapping,
    ToggleGridSnapping,
    ToggleSizeRounding,
    ToggleLasso,
    TogglePaintSelection,
    ToggleSelectThrough,
    CycleSelectionPriority,
    ToggleTypedDimensions,
    DrawSymmetrically,
    TypeValue,
    ToggleFirstDimensionScales,
    ToggleGlyphs,
    ToggleDimensions,
    ToggleAutoHideMarks,
    ToggleCentresOfMass,
    ToggleControlPolygons,
    ToggleCosmeticThreads,
    MinimizeWindow,
    MaximizeWindow,
    FullScreen,
    OpenSample(Sample),
    OpenRecent(RecentSlot),
    ForgetRecent(RecentSlot),
    ClearRecent,
    RecoverUnsaved,
    CancelExport,
    CancelImageExport,
    CancelImport,
    Recompute,
    CancelRecompute,
    CancelAnalysis,
    CancelAssistant,
    AnalyseAgain,
    CancelMassProperties,
    WorkOutMassProperties,
    CancelPreparingBodies,
    ShowRestOfBodies,
    CancelUploading,
    ContinueUploading,
    CancelIsocurves,
    CancelInterference,
    CancelOutline,
    CheckInterferenceAgain,
    RenameFeature,
    GroupFeatures,
    Ungroup,
    RenameGroup,
    MoveFeatureUp,
    MoveFeatureDown,
    DeleteFeature,
    CopyFeatures,
    PasteFeatures,
    CancelPaste,
    SuppressFeature,
    RollToHere,
    RollToEnd,
    RollbackUp,
    RollbackDown,
    EditFeature,
    EditSketch,
    CloseFeature,
    CancelFeature,
    DetachSketch,
    PlaceSketch,
    UseSelectedAxis,
    ExtrudeUpToSelected,
    ClearChosenRegions,
    SelectAllRegions,
    StartAtSelected,
    MirrorAcrossSelected,
    MirrorSelectedFaces,
    SplitAlongSelected,
    DatumUseSelected,
    DatumTurnAboutSelected,
    PatternUseSelected,
    PatternSecondUseSelected,
    MoveTurnAboutSelected,
    ChamferEqual,
    ChamferTwoDistances,
    ChamferDistanceAngle,
    FilletByRadius,
    FilletByChord,
    FlipChamfer,
    AddConvexEdges,
    AddConcaveEdges,
    AddEdgesOfSelectedFeature,
    WrapSplitCurves,
    ReverseDirection,
    FilterFeatures,
    AddParameter,
    DeleteParameter,
    DeleteUnusedParameters,
    MoveParameterUp,
    MoveParameterDown,
    ParameterNote,
    ShowNextFailed,
    ShowPreviousFailed,
    ShowNextWaiting,
    ShowPreviousWaiting,
    UpdateReferences,
    ReplaceImport,
    ReloadImport,
    ReloadFromDisk,
    DismissOutsideChange,
    DismissNotice,
    DismissTip,
    HideTips,
    ShowStartCard,
    Welcome,
    Home,
    Cloud,
    CloudSignIn,
    CloudSignOut,
    OnshapeSignIn,
    OnshapeSignOut,
    CloudRefresh,
    CloudSend,
    CloudOpenInFusion,
    Guide,
    Assistant,
    About,
    Messages,
    Mate,
    MateAngle,
    MirrorFaces,
}

impl Command {
    pub fn is_repeatable(self) -> bool {
        matches!(
            self,
            Self::NewSketch
                | Self::Extrude
                | Self::Revolve
                | Self::Sweep
                | Self::Pipe
                | Self::Loft
                | Self::Coil
                | Self::Rib
                | Self::Hole
                | Self::NewBox
                | Self::NewCylinder
                | Self::NewSphere
                | Self::NewTorus
                | Self::Thread
                | Self::NewCone
                | Self::NewWedge
                | Self::NewPrism
                | Self::Fillet
                | Self::Chamfer
                | Self::Shell
                | Self::OffsetFace
                | Self::DeleteFace
                | Self::Emboss
                | Self::MoveFace
                | Self::Draft
                | Self::ReplaceFace
                | Self::SplitFace
                | Self::Combine
                | Self::Move
                | Self::CopyBody
                | Self::Mirror
                | Self::Split
                | Self::Mate
                | Self::MateAngle
                | Self::MirrorFaces
                | Self::Scale
                | Self::LinearPattern
                | Self::CircularPattern
                | Self::CurvePattern
                | Self::PointPattern
                | Self::DatumPlane
                | Self::DatumAxis
                | Self::DatumPoint
                | Self::CoordinateSystem
                | Self::Helix
                | Self::FlatSpiral
                | Self::Construction
                | Self::SplitCurve
                | Self::BreakCurves
                | Self::UnlinkProjection
                | Self::RotateGeometry
                | Self::ScaleGeometry
                | Self::MoveGeometry
                | Self::IntersectBody
                | Self::ProjectSketch
                | Self::ProjectOutline
                | Self::SketchTool(_)
                | Self::Constraint(_)
        )
    }

    pub fn repeats(self) -> bool {
        matches!(
            self,
            Self::Camera(_)
                | Self::Window(_)
                | Self::HighlightNext
                | Self::HighlightPrevious
                | Self::Undo
                | Self::Redo
                | Self::LargerInterface
                | Self::SmallerInterface
        )
    }
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub struct RecentSlot(usize);

const RECENT_IDS: [&str; 10] = [
    "file.recent_1",
    "file.recent_2",
    "file.recent_3",
    "file.recent_4",
    "file.recent_5",
    "file.recent_6",
    "file.recent_7",
    "file.recent_8",
    "file.recent_9",
    "file.recent_10",
];

const FORGET_RECENT_IDS: [&str; 10] = [
    "file.forget_recent_1",
    "file.forget_recent_2",
    "file.forget_recent_3",
    "file.forget_recent_4",
    "file.forget_recent_5",
    "file.forget_recent_6",
    "file.forget_recent_7",
    "file.forget_recent_8",
    "file.forget_recent_9",
    "file.forget_recent_10",
];

impl RecentSlot {
    pub const ALL: [Self; 10] = [
        Self(0),
        Self(1),
        Self(2),
        Self(3),
        Self(4),
        Self(5),
        Self(6),
        Self(7),
        Self(8),
        Self(9),
    ];

    pub fn index(self) -> usize {
        self.0
    }

    fn id(self) -> &'static str {
        RECENT_IDS.get(self.0).copied().unwrap_or("file.recent")
    }

    fn title(self) -> String {
        match self.0 {
            0 => "Open the most recent model".to_owned(),
            index => format!("Open recent model {}", index + 1),
        }
    }

    fn forget_id(self) -> &'static str {
        FORGET_RECENT_IDS
            .get(self.0)
            .copied()
            .unwrap_or("file.forget_recent")
    }

    fn forget_title(self) -> String {
        match self.0 {
            0 => "Remove the most recent model from the list".to_owned(),
            index => format!("Remove recent model {} from the list", index + 1),
        }
    }
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum StandardView {
    Isometric,
    Front,
    Top,
    Right,
    Back,
    Bottom,
    Left,
}

all_variants!(StandardView: Isometric, Front, Top, Right, Back, Bottom, Left);

impl StandardView {
    pub fn looking_from(self) -> Vector3 {
        match self {
            Self::Isometric => Vector3::new(1.0, -1.0, 1.0),
            Self::Front => Vector3::NEG_Y,
            Self::Top => Vector3::Z,
            Self::Right => Vector3::X,
            Self::Back => Vector3::Y,
            Self::Bottom => Vector3::NEG_Z,
            Self::Left => Vector3::NEG_X,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Isometric => "isometric",
            Self::Front => "front",
            Self::Top => "top",
            Self::Right => "right",
            Self::Back => "back",
            Self::Bottom => "bottom",
            Self::Left => "left",
        }
    }

    fn key(self) -> Key {
        match self {
            Self::Isometric => Key::Num0,
            Self::Front => Key::Num1,
            Self::Top => Key::Num2,
            Self::Right => Key::Num3,
            Self::Back => Key::Num4,
            Self::Bottom => Key::Num5,
            Self::Left => Key::Num6,
        }
    }
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum CameraMove {
    OrbitLeft,
    OrbitRight,
    OrbitUp,
    OrbitDown,
    PanLeft,
    PanRight,
    PanUp,
    PanDown,
    ZoomIn,
    ZoomOut,
}

all_variants!(CameraMove: OrbitLeft, OrbitRight, OrbitUp, OrbitDown, PanLeft, PanRight, PanUp, PanDown, ZoomIn, ZoomOut);

impl CameraMove {
    fn id(self) -> &'static str {
        match self {
            Self::OrbitLeft => "view.orbit_left",
            Self::OrbitRight => "view.orbit_right",
            Self::OrbitUp => "view.orbit_up",
            Self::OrbitDown => "view.orbit_down",
            Self::PanLeft => "view.pan_left",
            Self::PanRight => "view.pan_right",
            Self::PanUp => "view.pan_up",
            Self::PanDown => "view.pan_down",
            Self::ZoomIn => "view.zoom_in",
            Self::ZoomOut => "view.zoom_out",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::OrbitLeft => "Orbit left",
            Self::OrbitRight => "Orbit right",
            Self::OrbitUp => "Orbit up",
            Self::OrbitDown => "Orbit down",
            Self::PanLeft => "Pan left",
            Self::PanRight => "Pan right",
            Self::PanUp => "Pan up",
            Self::PanDown => "Pan down",
            Self::ZoomIn => "Zoom in",
            Self::ZoomOut => "Zoom out",
        }
    }

    fn shortcut(self) -> KeyboardShortcut {
        let (modifiers, key) = match self {
            Self::OrbitLeft => (Modifiers::NONE, Key::ArrowLeft),
            Self::OrbitRight => (Modifiers::NONE, Key::ArrowRight),
            Self::OrbitUp => (Modifiers::NONE, Key::ArrowUp),
            Self::OrbitDown => (Modifiers::NONE, Key::ArrowDown),
            Self::PanLeft => (Modifiers::SHIFT, Key::ArrowLeft),
            Self::PanRight => (Modifiers::SHIFT, Key::ArrowRight),
            Self::PanUp => (Modifiers::SHIFT, Key::ArrowUp),
            Self::PanDown => (Modifiers::SHIFT, Key::ArrowDown),
            Self::ZoomIn => (Modifiers::NONE, Key::PageUp),
            Self::ZoomOut => (Modifiers::NONE, Key::PageDown),
        };
        KeyboardShortcut::new(modifiers, key)
    }
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum ViewTurn {
    Left,
    Right,
    Up,
    Down,
    Clockwise,
    CounterClockwise,
}

all_variants!(ViewTurn: Left, Right, Up, Down, Clockwise, CounterClockwise);

impl ViewTurn {
    fn id(self) -> &'static str {
        match self {
            Self::Left => "view.turn_left",
            Self::Right => "view.turn_right",
            Self::Up => "view.turn_up",
            Self::Down => "view.turn_down",
            Self::Clockwise => "view.roll_clockwise",
            Self::CounterClockwise => "view.roll_counter_clockwise",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Left => "Turn the view to the left",
            Self::Right => "Turn the view to the right",
            Self::Up => "Turn the view up",
            Self::Down => "Turn the view down",
            Self::Clockwise => "Roll the view clockwise",
            Self::CounterClockwise => "Roll the view counter-clockwise",
        }
    }
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum WindowStep {
    MoveLeft,
    MoveRight,
    MoveUp,
    MoveDown,
    Wider,
    Narrower,
    Taller,
    Shorter,
}

all_variants!(WindowStep: MoveLeft, MoveRight, MoveUp, MoveDown, Wider, Narrower, Taller, Shorter);

impl WindowStep {
    fn id(self) -> &'static str {
        match self {
            Self::MoveLeft => "view.window_left",
            Self::MoveRight => "view.window_right",
            Self::MoveUp => "view.window_up",
            Self::MoveDown => "view.window_down",
            Self::Wider => "view.window_wider",
            Self::Narrower => "view.window_narrower",
            Self::Taller => "view.window_taller",
            Self::Shorter => "view.window_shorter",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::MoveLeft => "Move the window left",
            Self::MoveRight => "Move the window right",
            Self::MoveUp => "Move the window up",
            Self::MoveDown => "Move the window down",
            Self::Wider => "Make the window wider",
            Self::Narrower => "Make the window narrower",
            Self::Taller => "Make the window taller",
            Self::Shorter => "Make the window shorter",
        }
    }

    fn shortcut(self) -> KeyboardShortcut {
        let moving = Modifiers::ALT | Modifiers::SHIFT;
        let sizing = Modifiers::COMMAND | Modifiers::ALT | Modifiers::SHIFT;

        let (modifiers, key) = match self {
            Self::MoveLeft => (moving, Key::ArrowLeft),
            Self::MoveRight => (moving, Key::ArrowRight),
            Self::MoveUp => (moving, Key::ArrowUp),
            Self::MoveDown => (moving, Key::ArrowDown),
            Self::Wider => (sizing, Key::ArrowRight),
            Self::Narrower => (sizing, Key::ArrowLeft),
            Self::Taller => (sizing, Key::ArrowDown),
            Self::Shorter => (sizing, Key::ArrowUp),
        };
        KeyboardShortcut::new(modifiers, key)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Category {
    File,
    Edit,
    View,
    Model,
    Sketch,
    Constraint,
    Help,
}

impl Category {
    pub fn label(self) -> &'static str {
        match self {
            Self::File => "File",
            Self::Edit => "Edit",
            Self::View => "View",
            Self::Model => "Model",
            Self::Sketch => "Sketch",
            Self::Constraint => "Constraint",
            Self::Help => "Help",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Anywhere,
    Sketch,
    OutsideSketch,
}

impl Scope {
    fn overlaps(self, other: Self) -> bool {
        self == Self::Anywhere || other == Self::Anywhere || self == other
    }

    pub fn describe(self) -> &'static str {
        match self {
            Self::Anywhere => "anywhere",
            Self::Sketch => "while editing a sketch",
            Self::OutsideSketch => "outside sketch editing",
        }
    }
}

macro_rules! plain_commands {
    ($($variant:ident,)*) => {
        const PLAIN_COMMANDS: &[Command] = &[$(Command::$variant,)*];

        const _: fn(Command) = |command| match command {
            $(Command::$variant)|* => {}
            Command::SketchTool(_)
            | Command::ShapeMode(_)
            | Command::Constraint(_)
            | Command::View(_)
            | Command::Camera(_)
            | Command::Turn(_)
            | Command::Window(_)
            | Command::Filter(_)
            | Command::SketchFilter(_)
            | Command::Style(_)
            | Command::Analysis(_)
            | Command::Section(_)
            | Command::OpenSample(_)
            | Command::OpenRecent(_)
            | Command::ForgetRecent(_) => {}
        };
    };
}

plain_commands! {
    Palette,
    New,
    NewFromTemplate,
    Open,
    Save,
    SaveAs,
    SaveAsTemplate,
    RevertToSaved,
    VersionHistory,
    ModelProperties,
    Import,
    Export,
    ExportImage,
    ExportAgain,
    ShowExportInFolder,
    OpenInSlicer,
    OpenInFusionApp,
    ImportParameters,
    ExportParameters,
    ImportConfigurations,
    ExportConfigurations,
    ExportSketch,
    ExportFace,
    KeepDrawingConstruction,
    Preferences,
    KeyboardShortcuts,
    Welcome,
    Home,
    Cloud,
    CloudSignIn,
    CloudSignOut,
    OnshapeSignIn,
    OnshapeSignOut,
    CloudRefresh,
    CloudSend,
    CloudOpenInFusion,
    Guide,
    Assistant,
    About,
    Messages,
    Quit,
    Undo,
    UndoHistory,
    Redo,
    RepeatLast,
    FitView,
    ZoomToBox,
    PreviousView,
    NextView,
    ToggleProjection,
    AutomaticProjection,
    ToggleSnapping,
    ToggleGridSnapping,
    ToggleSizeRounding,
    ToggleLasso,
    TogglePaintSelection,
    ToggleSelectThrough,
    CycleSelectionPriority,
    ToggleTypedDimensions,
    DrawSymmetrically,
    TypeValue,
    ToggleFirstDimensionScales,
    ToggleGlyphs,
    ToggleDimensions,
    ToggleAutoHideMarks,
    ToggleCentresOfMass,
    ToggleControlPolygons,
    ToggleCosmeticThreads,
    Measure,
    Interference,
    LargerInterface,
    SmallerInterface,
    NormalInterface,
    WiderPanel,
    NarrowerPanel,
    NormalPanel,
    HighlightNext,
    HighlightPrevious,
    ActivateHighlighted,
    ListUnderPointer,
    ContextMenu,
    HideSelection,
    HideOthers,
    IsolateBody,
    ExitIsolate,
    LookAtFace,
    LookAtSketch,
    SelectAllShapes,
    SelectTangentEdges,
    SelectTangentFaces,
    SelectHole,
    SelectBody,
    SelectFaceEdges,
    SelectInverse,
    SelectFeatureFaces,
    SelectLoop,
    SelectSimilar,
    SaveSelectionSet,
    SelectionSets,
    ToggleVisibility,
    ShowAll,
    TogglePrincipal,
    PrincipalOnlyWhenNeeded,
    ShowPrincipalWhenNeeded,
    Lighting,
    ResetLighting,
    ChooseBackdrop,
    ClearBackdrop,
    ToggleSketches,
    ToggleDatums,
    ToggleBodies,
    SaveView,
    SavedViews,
    SetHomeView,
    ResetHomeView,
    MinimizeWindow,
    MaximizeWindow,
    FullScreen,
    NewSketch,
    Extrude,
    Revolve,
    Sweep,
    Pipe,
    Loft,
    Coil,
    Rib,
    Hole,
    NewBox,
    NewCylinder,
    NewSphere,
    NewTorus,
    Thread,
    NewCone,
    NewWedge,
    NewPrism,
    Fillet,
    Chamfer,
    Shell,
    OffsetFace,
    DeleteFace,
    Emboss,
    MoveFace,
    Draft,
    ReplaceFace,
    SplitFace,
    Combine,
    Move,
    CopyBody,
    Mirror,
    Split,
    Scale,
    BodyAppearance,
    RenameBody,
    RemoveBody,
    GroupBodies,
    UngroupBodies,
    RenameBodyGroup,
    MoveOutOfBodyGroup,
    LinearPattern,
    CircularPattern,
    CurvePattern,
    PointPattern,
    DatumPlane,
    DatumAxis,
    DatumPoint,
    CoordinateSystem,
    Helix,
    FlatSpiral,
    InsertImage,
    ScaleModel,
    Configurations,
    Drawings,
    NewDrawing,
    ExportDrawingSheet,
    SheetInView,
    DrawingDimension,
    DrawingNote,
    DrawingCentreMarks,
    DrawingCrop,
    DrawingUncrop,
    DrawingCentreMark,
    DrawingCallout,
    DrawingBaseline,
    DrawingOrdinate,
    FinishSketch,
    CancelSketch,
    ReverseArc,
    ChainArc,
    TakeBackPoint,
    FinishShape,
    CancelShape,
    MoreSides,
    FewerSides,
    MoreDegree,
    FewerDegree,
    Construction,
    ToggleConstraintActive,
    SplitCurve,
    BreakCurves,
    RespaceFitSplines,
    InsertSplinePoint,
    RaiseSplineDegree,
    LowerSplineDegree,
    AddTangentHandle,
    UnlinkProjection,
    RotateGeometry,
    ScaleGeometry,
    MoveGeometry,
    SelectAll,
    SelectFree,
    SelectOpenEnds,
    SelectRedundant,
    FindRelations,
    DimensionFromDatum,
    CheckSketch,
    CopyGeometry,
    CutGeometry,
    PasteGeometry,
    IntersectBody,
    ProjectSketch,
    ProjectOutline,
    DeleteSelection,
    ClearRecent,
    RecoverUnsaved,
    CancelExport,
    CancelImageExport,
    CancelImport,
    Recompute,
    CancelRecompute,
    CancelAnalysis,
    CancelAssistant,
    AnalyseAgain,
    CancelMassProperties,
    WorkOutMassProperties,
    CancelPreparingBodies,
    ShowRestOfBodies,
    CancelUploading,
    ContinueUploading,
    CancelIsocurves,
    CancelInterference,
    CancelOutline,
    CheckInterferenceAgain,
    RenameFeature,
    GroupFeatures,
    Ungroup,
    RenameGroup,
    MoveFeatureUp,
    MoveFeatureDown,
    DeleteFeature,
    CopyFeatures,
    PasteFeatures,
    CancelPaste,
    SuppressFeature,
    RollToHere,
    RollToEnd,
    RollbackUp,
    RollbackDown,
    EditFeature,
    EditSketch,
    CloseFeature,
    CancelFeature,
    DetachSketch,
    PlaceSketch,
    UseSelectedAxis,
    ExtrudeUpToSelected,
    ClearChosenRegions,
    SelectAllRegions,
    StartAtSelected,
    MirrorAcrossSelected,
    MirrorSelectedFaces,
    SplitAlongSelected,
    DatumUseSelected,
    DatumTurnAboutSelected,
    PatternUseSelected,
    PatternSecondUseSelected,
    MoveTurnAboutSelected,
    ChamferEqual,
    ChamferTwoDistances,
    ChamferDistanceAngle,
    FilletByRadius,
    FilletByChord,
    FlipChamfer,
    AddConvexEdges,
    AddConcaveEdges,
    AddEdgesOfSelectedFeature,
    WrapSplitCurves,
    ReverseDirection,
    FilterFeatures,
    AddParameter,
    DeleteParameter,
    DeleteUnusedParameters,
    MoveParameterUp,
    MoveParameterDown,
    ParameterNote,
    ShowNextFailed,
    ShowPreviousFailed,
    ShowNextWaiting,
    ShowPreviousWaiting,
    UpdateReferences,
    ReplaceImport,
    ReloadImport,
    ReloadFromDisk,
    DismissOutsideChange,
    DismissNotice,
    DismissTip,
    HideTips,
    ShowStartCard,
    Mate,
    MateAngle,
    MirrorFaces,
}

impl Command {
    pub fn all() -> impl Iterator<Item = Self> {
        PLAIN_COMMANDS
            .iter()
            .copied()
            .chain(Tool::ALL.into_iter().map(Self::SketchTool))
            .chain(ShapeMode::ALL.into_iter().map(Self::ShapeMode))
            .chain(ConstraintTool::ALL.into_iter().map(Self::Constraint))
            .chain(StandardView::ALL.into_iter().map(Self::View))
            .chain(CameraMove::ALL.into_iter().map(Self::Camera))
            .chain(ViewTurn::ALL.into_iter().map(Self::Turn))
            .chain(WindowStep::ALL.into_iter().map(Self::Window))
            .chain(SelectionFilter::ALL.into_iter().map(Self::Filter))
            .chain(
                SketchSelectionFilter::ALL
                    .into_iter()
                    .map(Self::SketchFilter),
            )
            .chain(DisplayStyle::ALL.into_iter().map(Self::Style))
            .chain(AnalysisCommand::ALL.into_iter().map(Self::Analysis))
            .chain(SectionCommand::ALL.into_iter().map(Self::Section))
            .chain(Sample::ALL.into_iter().map(Self::OpenSample))
            .chain(RecentSlot::ALL.into_iter().map(Self::OpenRecent))
            .chain(RecentSlot::ALL.into_iter().map(Self::ForgetRecent))
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Palette => "palette",
            Self::New => "file.new",
            Self::NewFromTemplate => "file.new_from_template",
            Self::SaveAsTemplate => "file.save_as_template",
            Self::RevertToSaved => "file.revert",
            Self::ExportAgain => "file.export_again",
            Self::ShowExportInFolder => "file.show_export_in_folder",
            Self::OpenInSlicer => "file.open_in_slicer",
            Self::OpenInFusionApp => "file.open_in_fusion_app",
            Self::Open => "file.open",
            Self::Save => "file.save",
            Self::SaveAs => "file.save_as",
            Self::VersionHistory => "file.history",
            Self::ModelProperties => "file.properties",
            Self::Import => "file.import",
            Self::Export => "file.export",
            Self::ExportImage => "file.export_image",
            Self::ImportParameters => "file.import_parameters",
            Self::ExportParameters => "file.export_parameters",
            Self::ImportConfigurations => "file.import_configurations",
            Self::ExportConfigurations => "file.export_configurations",
            Self::ExportSketch => "file.export_sketch",
            Self::ExportFace => "file.export_face",
            Self::KeepDrawingConstruction => "file.keep_drawing_construction",
            Self::Preferences => "file.preferences",
            Self::KeyboardShortcuts => "file.shortcuts",
            Self::Quit => "file.quit",
            Self::Undo => "edit.undo",
            Self::UndoHistory => "edit.undo_history",
            Self::Redo => "edit.redo",
            Self::RepeatLast => "edit.repeat",
            Self::NewSketch => "model.new_sketch",
            Self::FinishSketch => "sketch.finish",
            Self::CancelSketch => "sketch.cancel",
            Self::ReverseArc => "sketch.reverse_arc",
            Self::ChainArc => "sketch.chain_arc",
            Self::TakeBackPoint => "sketch.take_back_point",
            Self::FinishShape => "sketch.finish_shape",
            Self::CancelShape => "sketch.cancel_shape",
            Self::MoreSides => "sketch.more_sides",
            Self::FewerSides => "sketch.fewer_sides",
            Self::MoreDegree => "sketch.more_degree",
            Self::FewerDegree => "sketch.fewer_degree",
            Self::Construction => "sketch.construction",
            Self::ToggleConstraintActive => "sketch.toggle_constraint_active",
            Self::SplitCurve => "sketch.split_curve",
            Self::BreakCurves => "sketch.break_curves",
            Self::UnlinkProjection => "sketch.unlink_projection",
            Self::RespaceFitSplines => "sketch.respace_fit_splines",
            Self::InsertSplinePoint => "sketch.insert_spline_point",
            Self::RaiseSplineDegree => "sketch.raise_spline_degree",
            Self::LowerSplineDegree => "sketch.lower_spline_degree",
            Self::AddTangentHandle => "sketch.add_tangent_handle",
            Self::RotateGeometry => "sketch.rotate",
            Self::ScaleGeometry => "sketch.scale",
            Self::MoveGeometry => "sketch.move",
            Self::SelectAll => "sketch.select_all",
            Self::SelectFree => "sketch.select_free",
            Self::SelectOpenEnds => "sketch.select_open_ends",
            Self::SelectRedundant => "sketch.select_redundant",
            Self::FindRelations => "sketch.find_relations",
            Self::DimensionFromDatum => "sketch.dimension_from_datum",
            Self::CheckSketch => "sketch.check",
            Self::CopyGeometry => "sketch.copy",
            Self::CutGeometry => "sketch.cut",
            Self::PasteGeometry => "sketch.paste",
            Self::IntersectBody => "sketch.intersect_body",
            Self::ProjectSketch => "sketch.project_sketch",
            Self::ProjectOutline => "sketch.project_outline",
            Self::SketchTool(tool) => match tool {
                Tool::Select => "sketch.select",
                Tool::Point => "sketch.point",
                Tool::Line => "sketch.line",
                Tool::Rectangle => "sketch.rectangle",
                Tool::Circle => "sketch.circle",
                Tool::Arc => "sketch.arc",
                Tool::ThreePointArc => "sketch.three_point_arc",
                Tool::TangentArc => "sketch.tangent_arc",
                Tool::Ellipse => "sketch.ellipse",
                Tool::EllipticalArc => "sketch.elliptical_arc",
                Tool::Conic => "sketch.conic",
                Tool::Slot => "sketch.slot",
                Tool::Polygon => "sketch.polygon",
                Tool::Spline => "sketch.spline",
                Tool::Trim => "sketch.trim",
                Tool::Extend => "sketch.extend",
                Tool::Offset => "sketch.offset",
                Tool::Mirror => "sketch.mirror",
                Tool::RectangularPattern => "sketch.rectangular_pattern",
                Tool::CircularPattern => "sketch.circular_pattern",
                Tool::TangentCircle => "sketch.tangent_circle",
                Tool::Gear => "sketch.gear",
                Tool::Text => "sketch.text",
                Tool::Fillet => "sketch.fillet",
                Tool::Chamfer => "sketch.chamfer",
                Tool::Project => "sketch.project",
                Tool::Intersect => "sketch.intersect",
                Tool::Dimension => "sketch.dimension",
                Tool::BlendCurve => "sketch.blend_curve",
            },
            Self::ShapeMode(mode) => mode.id(),
            Self::Filter(filter) => filter.id(),
            Self::SketchFilter(filter) => filter.id(),
            Self::Style(style) => style.id(),
            Self::Analysis(analysis) => analysis.id(),
            Self::Section(section) => section.id(),
            Self::Constraint(tool) => match tool {
                ConstraintTool::Coincident => "constraint.coincident",
                ConstraintTool::Midpoint => "constraint.midpoint",
                ConstraintTool::Concentric => "constraint.concentric",
                ConstraintTool::Collinear => "constraint.collinear",
                ConstraintTool::Fix => "constraint.fix",
                ConstraintTool::Horizontal => "constraint.horizontal",
                ConstraintTool::Vertical => "constraint.vertical",
                ConstraintTool::Parallel => "constraint.parallel",
                ConstraintTool::Perpendicular => "constraint.perpendicular",
                ConstraintTool::Tangent => "constraint.tangent",
                ConstraintTool::Curvature => "constraint.curvature",
                ConstraintTool::Equal => "constraint.equal",
                ConstraintTool::Symmetric => "constraint.symmetric",
                ConstraintTool::Distance => "constraint.distance",
                ConstraintTool::HorizontalDistance => "constraint.horizontal_distance",
                ConstraintTool::VerticalDistance => "constraint.vertical_distance",
                ConstraintTool::Angle => "constraint.angle",
                ConstraintTool::Radius => "constraint.radius",
                ConstraintTool::Diameter => "constraint.diameter",
            },
            Self::DeleteSelection => "edit.delete",
            Self::Extrude => "model.extrude",
            Self::Revolve => "model.revolve",
            Self::Sweep => "model.sweep",
            Self::Pipe => "model.pipe",
            Self::Loft => "model.loft",
            Self::Coil => "model.coil",
            Self::Rib => "model.rib",
            Self::Hole => "model.hole",
            Self::NewBox => "model.box",
            Self::NewCylinder => "model.cylinder",
            Self::NewSphere => "model.sphere",
            Self::NewTorus => "model.torus",
            Self::Thread => "model.thread",
            Self::NewCone => "model.cone",
            Self::NewWedge => "model.wedge",
            Self::NewPrism => "model.prism",
            Self::Fillet => "model.fillet",
            Self::Chamfer => "model.chamfer",
            Self::Shell => "model.shell",
            Self::OffsetFace => "model.offset_face",
            Self::DeleteFace => "model.delete_face",
            Self::Emboss => "model.emboss",
            Self::MoveFace => "model.move_face",
            Self::Draft => "model.draft",
            Self::ReplaceFace => "model.replace_face",
            Self::SplitFace => "model.split_face",
            Self::Combine => "model.combine",
            Self::Move => "model.move",
            Self::CopyBody => "model.copy_body",
            Self::Mirror => "model.mirror",
            Self::Split => "model.split",
            Self::Scale => "model.scale",
            Self::BodyAppearance => "model.body_appearance",
            Self::RenameBody => "model.rename_body",
            Self::GroupBodies => "model.group_bodies",
            Self::UngroupBodies => "model.ungroup_bodies",
            Self::RenameBodyGroup => "model.rename_body_group",
            Self::MoveOutOfBodyGroup => "model.move_out_of_body_group",
            Self::RemoveBody => "model.remove_body",
            Self::LinearPattern => "model.linear_pattern",
            Self::CircularPattern => "model.circular_pattern",
            Self::CurvePattern => "model.curve_pattern",
            Self::PointPattern => "model.point_pattern",
            Self::DatumPlane => "model.plane",
            Self::DatumAxis => "model.axis",
            Self::DatumPoint => "model.point",
            Self::CoordinateSystem => "model.coordinate_system",
            Self::Helix => "model.helix",
            Self::FlatSpiral => "model.flat_spiral",
            Self::InsertImage => "model.insert_reference_image",
            Self::ScaleModel => "model.scale_model",
            Self::Configurations => "model.configurations",
            Self::Drawings => "model.drawings",
            Self::NewDrawing => "model.new_drawing",
            Self::ExportDrawingSheet => "file.export_drawing_sheet",
            Self::SheetInView => "view.drawing_sheet",
            Self::DrawingDimension => "model.drawing_dimension",
            Self::DrawingNote => "model.drawing_note",
            Self::DrawingCentreMarks => "model.drawing_centre_marks",
            Self::DrawingCrop => "model.drawing_crop",
            Self::DrawingUncrop => "model.drawing_uncrop",
            Self::DrawingCentreMark => "model.drawing_centre_mark",
            Self::DrawingCallout => "model.drawing_callout",
            Self::DrawingBaseline => "model.drawing_baseline",
            Self::DrawingOrdinate => "model.drawing_ordinate",
            Self::FitView => "view.fit",
            Self::ZoomToBox => "view.zoom_box",
            Self::PreviousView => "view.previous",
            Self::NextView => "view.next",
            Self::Measure => "view.measure",
            Self::Interference => "view.interference",
            Self::LargerInterface => "view.interface_larger",
            Self::SmallerInterface => "view.interface_smaller",
            Self::NormalInterface => "view.interface_normal",
            Self::WiderPanel => "view.panel_wider",
            Self::NarrowerPanel => "view.panel_narrower",
            Self::NormalPanel => "view.panel_normal",
            Self::View(view) => match view {
                StandardView::Isometric => "view.isometric",
                StandardView::Front => "view.front",
                StandardView::Top => "view.top",
                StandardView::Right => "view.right",
                StandardView::Back => "view.back",
                StandardView::Bottom => "view.bottom",
                StandardView::Left => "view.left",
            },
            Self::Camera(camera) => camera.id(),
            Self::Turn(turn) => turn.id(),
            Self::Window(step) => step.id(),
            Self::HighlightNext => "view.highlight_next",
            Self::HighlightPrevious => "view.highlight_previous",
            Self::ActivateHighlighted => "view.activate_highlighted",
            Self::ListUnderPointer => "view.list_under_pointer",
            Self::ContextMenu => "view.context_menu",
            Self::HideSelection => "view.hide_selection",
            Self::HideOthers => "view.hide_others",
            Self::IsolateBody => "view.isolate_body",
            Self::ExitIsolate => "view.exit_isolate",
            Self::LookAtFace => "view.look_at_face",
            Self::LookAtSketch => "view.look_at_sketch",
            Self::SelectAllShapes => "select.all",
            Self::SelectTangentEdges => "select.tangent_edges",
            Self::SelectTangentFaces => "select.tangent_faces",
            Self::SelectHole => "select.hole",
            Self::SelectBody => "select.body",
            Self::SaveSelectionSet => "select.save_set",
            Self::SelectionSets => "select.sets",
            Self::SelectFaceEdges => "select.face_edges",
            Self::SelectInverse => "select.inverse",
            Self::SelectFeatureFaces => "select.feature_faces",
            Self::SelectLoop => "select.loop",
            Self::SelectSimilar => "select.similar",
            Self::ToggleVisibility => "view.toggle_visibility",
            Self::ShowAll => "view.show_all",
            Self::TogglePrincipal => "view.toggle_principal",
            Self::PrincipalOnlyWhenNeeded => "view.principal_only_when_needed",
            Self::ShowPrincipalWhenNeeded => "view.principal_when_needed",
            Self::Lighting => "view.lighting",
            Self::ResetLighting => "view.reset_lighting",
            Self::ChooseBackdrop => "view.choose_backdrop",
            Self::ClearBackdrop => "view.clear_backdrop",
            Self::ToggleSketches => "view.toggle_sketches",
            Self::ToggleDatums => "view.toggle_datums",
            Self::ToggleBodies => "view.toggle_bodies",
            Self::SaveView => "view.save",
            Self::SavedViews => "view.saved_views",
            Self::SetHomeView => "view.set_home",
            Self::ResetHomeView => "view.reset_home",
            Self::ToggleProjection => "view.toggle_projection",
            Self::AutomaticProjection => "view.automatic_projection",
            Self::ToggleSnapping => "view.toggle_snapping",
            Self::ToggleGridSnapping => "view.toggle_grid_snapping",
            Self::ToggleSizeRounding => "view.toggle_size_rounding",
            Self::ToggleLasso => "view.toggle_lasso",
            Self::TogglePaintSelection => "view.toggle_paint_selection",
            Self::ToggleSelectThrough => "view.toggle_select_through",
            Self::CycleSelectionPriority => "select.priority",
            Self::ToggleTypedDimensions => "sketch.toggle_typed_dimensions",
            Self::DrawSymmetrically => "sketch.draw_symmetrically",
            Self::TypeValue => "sketch.type_value",
            Self::ToggleFirstDimensionScales => "sketch.toggle_first_dimension_scales",
            Self::ToggleGlyphs => "view.toggle_glyphs",
            Self::ToggleDimensions => "view.toggle_dimensions",
            Self::ToggleAutoHideMarks => "view.toggle_auto_hide_marks",
            Self::ToggleCentresOfMass => "view.toggle_centres_of_mass",
            Self::ToggleControlPolygons => "view.toggle_control_polygons",
            Self::ToggleCosmeticThreads => "view.toggle_cosmetic_threads",
            Self::MinimizeWindow => "view.minimize_window",
            Self::MaximizeWindow => "view.maximize_window",
            Self::FullScreen => "view.full_screen",
            Self::OpenSample(sample) => match sample {
                Sample::Plate => "file.sample.plate",
                Sample::Spool => "file.sample.spool",
                Sample::Bracket => "file.sample.bracket",
            },
            Self::OpenRecent(slot) => slot.id(),
            Self::ForgetRecent(slot) => slot.forget_id(),
            Self::ClearRecent => "file.clear_recent",
            Self::RecoverUnsaved => "file.recover",
            Self::CancelExport => "file.cancel_export",
            Self::CancelImageExport => "file.cancel_image_export",
            Self::CancelImport => "file.cancel_import",
            Self::Recompute => "model.recompute",
            Self::CancelRecompute => "model.cancel_recompute",
            Self::CancelAnalysis => "view.cancel_analysis",
            Self::CancelAssistant => "view.cancel_assistant",
            Self::AnalyseAgain => "view.analyse_again",
            Self::CancelMassProperties => "view.cancel_mass_properties",
            Self::WorkOutMassProperties => "view.work_out_mass_properties",
            Self::CancelPreparingBodies => "view.cancel_preparing_bodies",
            Self::ShowRestOfBodies => "view.show_rest_of_bodies",
            Self::CancelUploading => "view.cancel_uploading",
            Self::ContinueUploading => "view.continue_uploading",
            Self::CancelIsocurves => "view.cancel_isocurves",
            Self::CancelInterference => "view.cancel_interference",
            Self::CancelOutline => "view.cancel_outline",
            Self::CheckInterferenceAgain => "view.check_interference_again",
            Self::RenameFeature => "model.rename_feature",
            Self::GroupFeatures => "model.group_features",
            Self::Ungroup => "model.ungroup",
            Self::RenameGroup => "model.rename_group",
            Self::MoveFeatureUp => "model.move_feature_up",
            Self::MoveFeatureDown => "model.move_feature_down",
            Self::DeleteFeature => "model.delete_feature",
            Self::CopyFeatures => "model.copy_features",
            Self::PasteFeatures => "model.paste_features",
            Self::CancelPaste => "model.cancel_paste",
            Self::SuppressFeature => "model.suppress_feature",
            Self::RollToHere => "model.roll_to_here",
            Self::RollToEnd => "model.roll_to_end",
            Self::RollbackUp => "model.rollback_up",
            Self::RollbackDown => "model.rollback_down",
            Self::EditFeature => "model.edit_feature",
            Self::EditSketch => "model.edit_sketch",
            Self::CloseFeature => "model.close_feature",
            Self::CancelFeature => "model.cancel_feature",
            Self::DetachSketch => "model.detach_sketch",
            Self::PlaceSketch => "model.place_sketch",
            Self::UseSelectedAxis => "model.use_selected_axis",
            Self::ExtrudeUpToSelected => "model.extrude_up_to_selected",
            Self::ClearChosenRegions => "model.clear_chosen_regions",
            Self::SelectAllRegions => "model.select_all_regions",
            Self::StartAtSelected => "model.start_at_selected",
            Self::MirrorAcrossSelected => "model.mirror_across_selected",
            Self::MirrorSelectedFaces => "model.mirror_selected_faces",
            Self::SplitAlongSelected => "model.split_along_selected",
            Self::DatumUseSelected => "model.datum_use_selected",
            Self::DatumTurnAboutSelected => "model.datum_turn_about_selected",
            Self::PatternUseSelected => "model.pattern_use_selected",
            Self::PatternSecondUseSelected => "model.pattern_second_direction",
            Self::MoveTurnAboutSelected => "model.move_turn_about_selected",
            Self::ChamferEqual => "model.chamfer_equal",
            Self::ChamferTwoDistances => "model.chamfer_two_distances",
            Self::ChamferDistanceAngle => "model.chamfer_distance_angle",
            Self::FilletByRadius => "model.fillet_by_radius",
            Self::FilletByChord => "model.fillet_by_chord",
            Self::FlipChamfer => "model.flip_chamfer",
            Self::AddConvexEdges => "model.add_convex_edges",
            Self::AddConcaveEdges => "model.add_concave_edges",
            Self::AddEdgesOfSelectedFeature => "model.add_edges_of_selected_feature",
            Self::WrapSplitCurves => "model.wrap_split_curves",
            Self::ReverseDirection => "model.reverse_direction",
            Self::FilterFeatures => "model.filter_features",
            Self::AddParameter => "model.add_parameter",
            Self::DeleteParameter => "model.delete_parameter",
            Self::DeleteUnusedParameters => "model.delete_unused_parameters",
            Self::MoveParameterUp => "model.move_parameter_up",
            Self::MoveParameterDown => "model.move_parameter_down",
            Self::ParameterNote => "model.parameter_note",
            Self::ShowNextFailed => "model.first_failed",
            Self::ShowPreviousFailed => "model.previous_failed",
            Self::ShowNextWaiting => "model.next_waiting",
            Self::ShowPreviousWaiting => "model.previous_waiting",
            Self::UpdateReferences => "model.update_references",
            Self::ReplaceImport => "file.replace_import",
            Self::ReloadImport => "file.reload_import",
            Self::ReloadFromDisk => "file.reload_from_disk",
            Self::DismissOutsideChange => "file.dismiss_outside_change",
            Self::DismissNotice => "edit.dismiss_notice",
            Self::DismissTip => "help.dismiss_tip",
            Self::HideTips => "help.hide_tips",
            Self::ShowStartCard => "help.show_start_card",
            Self::Welcome => "help.welcome",
            Self::Home => "file.home",
            Self::Cloud => "file.cloud",
            Self::CloudSignIn => "file.cloud_sign_in",
            Self::CloudSignOut => "file.cloud_sign_out",
            Self::OnshapeSignIn => "file.onshape_sign_in",
            Self::OnshapeSignOut => "file.onshape_sign_out",
            Self::CloudRefresh => "file.cloud_refresh",
            Self::CloudSend => "file.cloud_send",
            Self::CloudOpenInFusion => "file.cloud_open_in_fusion",
            Self::Guide => "help.guide",
            Self::Assistant => "model.assistant",
            Self::About => "help.about",
            Self::Messages => "help.messages",
            Self::Mate => "model.mate",
            Self::MateAngle => "model.mate_angle",
            Self::MirrorFaces => "model.mirror_faces",
        }
    }

    pub fn title(self) -> String {
        let fixed = match self {
            Self::Palette => "Search commands",
            Self::New => "New model",
            Self::NewFromTemplate => "New from template…",
            Self::SaveAsTemplate => "Save as template…",
            Self::RevertToSaved => "Revert to the saved version",
            Self::ExportAgain => "Export again",
            Self::ShowExportInFolder => "Show the last export in its folder",
            Self::OpenInSlicer => "Open in OrcaSlicer",
            Self::OpenInFusionApp => "Open in Fusion 360",
            Self::Open => "Open…",
            Self::Save => "Save",
            Self::SaveAs => "Save as…",
            Self::VersionHistory => "Version history…",
            Self::ModelProperties => "Model properties…",
            Self::Import => "Import…",
            Self::Export => "Export…",
            Self::ExportImage => "Export image…",
            Self::ImportParameters => "Import parameters…",
            Self::ExportParameters => "Export parameters…",
            Self::ImportConfigurations => "Import configurations…",
            Self::ExportConfigurations => "Export configurations…",
            Self::ExportSketch => "Export sketch…",
            Self::ExportFace => "Export face…",
            Self::KeepDrawingConstruction => "Keep construction geometry in drawings",
            Self::Preferences => "Preferences…",
            Self::KeyboardShortcuts => "Keyboard shortcuts…",
            Self::Quit => "Quit",
            Self::Undo => "Undo",
            Self::UndoHistory => "Undo history…",
            Self::Redo => "Redo",
            Self::RepeatLast => "Repeat the last command",
            Self::NewSketch => "New sketch",
            Self::FinishSketch => "Finish sketch",
            Self::CancelSketch => "Cancel sketch",
            Self::ReverseArc => "Reverse the arc",
            Self::ChainArc => "Next segment: tangent arc or line",
            Self::TakeBackPoint => "Take back the last point",
            Self::FinishShape => "Finish the shape",
            Self::CancelShape => "Cancel the shape",
            Self::MoreSides => "Give the polygon another side",
            Self::FewerSides => "Give the polygon one side fewer",
            Self::MoreDegree => "Draw the control-point spline one degree higher",
            Self::FewerDegree => "Draw the control-point spline one degree lower",
            Self::Construction => "Switch to or from construction geometry",
            Self::ToggleConstraintActive => "Disable or enable the selected constraints",
            Self::SplitCurve => "Split the selected curve at the selected point",
            Self::BreakCurves => "Break the selected curves at every crossing",
            Self::UnlinkProjection => "Keep the selected projections as ordinary curves",
            Self::RespaceFitSplines => "Respace the selected fit-point splines by their points",

            Self::InsertSplinePoint => {
                "Add a control point to the selected spline, keeping its shape exactly"
            }

            Self::RaiseSplineDegree => {
                "Raise the degree of the selected control-point splines by one, keeping their points"
            }

            Self::LowerSplineDegree => {
                "Lower the degree of the selected control-point splines by one, keeping their points"
            }

            Self::AddTangentHandle => {
                "Add a tangent handle to the selected fit point, setting the spline's direction and pull there"
            }

            Self::RotateGeometry => "Rotate selected sketch geometry",
            Self::ScaleGeometry => "Scale selected sketch geometry",
            Self::MoveGeometry => "Move selected sketch geometry",
            Self::SelectAll => "Select all sketch geometry",
            Self::SelectFree => "Select what is still free in the sketch",
            Self::SelectOpenEnds => "Select the open ends of the sketch",
            Self::SelectRedundant => "Select the redundant constraints of the sketch",
            Self::FindRelations => "Add the relations the drawing shows",
            Self::DimensionFromDatum => "Dimension fully from a datum point",
            Self::CheckSketch => "Check the sketch for flaws",
            Self::CopyGeometry => "Copy selected sketch geometry",
            Self::CutGeometry => "Cut selected sketch geometry",
            Self::PasteGeometry => "Paste sketch geometry",
            Self::IntersectBody => "Intersect the whole body of the highlighted face",
            Self::ProjectSketch => "Project every curve of another sketch",
            Self::ProjectOutline => "Project the outline of a body",
            Self::SketchTool(Tool::Select) => "Select tool",
            Self::SketchTool(Tool::Trim) => "Trim sketch curves",
            Self::SketchTool(Tool::Extend) => "Extend a line, arc, elliptical arc or spline",
            Self::SketchTool(Tool::Offset) => "Offset sketch curves",
            Self::SketchTool(Tool::Mirror) => "Mirror sketch geometry",
            Self::SketchTool(Tool::RectangularPattern) => "Repeat sketch geometry in a grid",
            Self::SketchTool(Tool::CircularPattern) => "Repeat sketch geometry about a point",
            Self::SketchTool(Tool::TangentCircle) => "Draw a circle tangent to sketch curves",
            Self::SketchTool(Tool::Gear) => "Draw a spur gear",
            Self::SketchTool(Tool::Text) => "Write or edit sketch text",
            Self::SketchTool(Tool::Fillet) => "Fillet a sketch corner",
            Self::SketchTool(Tool::Chamfer) => "Chamfer a sketch corner",
            Self::SketchTool(Tool::Project) => "Project model geometry into the sketch",

            Self::SketchTool(Tool::Intersect) => {
                "Draw where a body, a face or a datum plane cuts the sketch plane"
            }

            Self::SketchTool(Tool::Dimension) => "Smart dimension",
            Self::SketchTool(tool) => return format!("Draw {}", tool.label().to_lowercase()),
            Self::ShapeMode(mode) => return mode.title(),
            Self::Constraint(tool) => return tool.label().to_owned(),
            Self::DeleteSelection => "Delete selection",
            Self::Extrude => "Extrude",
            Self::Revolve => "Revolve",
            Self::Sweep => "Sweep",
            Self::Pipe => "Pipe",
            Self::Loft => "Loft",
            Self::Coil => "Coil",
            Self::Rib => "Rib",
            Self::Hole => "Hole",
            Self::NewBox => "Box",
            Self::NewCylinder => "Cylinder",
            Self::NewSphere => "Sphere",
            Self::NewTorus => "Torus",
            Self::Thread => "Thread",
            Self::NewCone => "Cone",
            Self::NewWedge => "Wedge",
            Self::NewPrism => "Prism",
            Self::Fillet => "Fillet",
            Self::Chamfer => "Chamfer",
            Self::Shell => "Shell",
            Self::OffsetFace => "Offset face",
            Self::DeleteFace => "Delete face",
            Self::Emboss => "Emboss or deboss",
            Self::MoveFace => "Move face",
            Self::Draft => "Draft",
            Self::ReplaceFace => "Replace face",
            Self::SplitFace => "Split face",
            Self::Combine => "Combine",
            Self::Move => "Move body",
            Self::CopyBody => "Copy body",
            Self::Mirror => "Mirror body",
            Self::Split => "Split body",
            Self::Scale => "Scale body",
            Self::BodyAppearance => "Body colour and material",
            Self::RenameBody => "Rename body",
            Self::GroupBodies => "Group bodies",
            Self::UngroupBodies => "Ungroup bodies",
            Self::RenameBodyGroup => "Rename body group",
            Self::MoveOutOfBodyGroup => "Move out of the group",
            Self::RemoveBody => "Remove body",
            Self::LinearPattern => "Linear pattern",
            Self::CircularPattern => "Circular pattern",
            Self::CurvePattern => "Curve pattern",
            Self::PointPattern => "Point pattern",
            Self::DatumPlane => "Datum plane",
            Self::DatumAxis => "Datum axis",
            Self::DatumPoint => "Datum point",
            Self::CoordinateSystem => "Coordinate system",
            Self::Helix => "Helix",
            Self::FlatSpiral => "Flat spiral",
            Self::InsertImage => "Insert reference image…",
            Self::ScaleModel => "Scale model…",
            Self::Configurations => "Configurations…",
            Self::Drawings => "Drawings",
            Self::NewDrawing => "New drawing",
            Self::ExportDrawingSheet => "Export drawing sheet…",
            Self::SheetInView => "Drawing sheet in the view",
            Self::DrawingDimension => "Dimension the drawing",
            Self::DrawingNote => "Add a note to the drawing",
            Self::DrawingCentreMarks => "Add centre marks to this view",
            Self::DrawingCrop => "Crop this view",
            Self::DrawingUncrop => "Remove the crop of this view",
            Self::DrawingCentreMark => "Add a centre mark or centreline",
            Self::DrawingCallout => "Add a callout to a hole",
            Self::DrawingBaseline => "Add baseline dimensions",
            Self::DrawingOrdinate => "Add ordinate dimensions",
            Self::FitView => "Fit view",
            Self::ZoomToBox => "Zoom to box",
            Self::PreviousView => "Go back to the previous view",
            Self::NextView => "Go forward to the next view",
            Self::Measure => "Measure",
            Self::Interference => "Check interference",
            Self::LargerInterface => "Make the interface larger",
            Self::SmallerInterface => "Make the interface smaller",
            Self::NormalInterface => "Interface at normal size",
            Self::WiderPanel => "Make the model panel wider",
            Self::NarrowerPanel => "Make the model panel narrower",
            Self::NormalPanel => "Model panel at its usual width",
            Self::View(StandardView::Isometric) => "Isometric view",
            Self::View(view) => return format!("View from the {}", view.name()),
            Self::Camera(camera) => camera.title(),
            Self::Turn(turn) => turn.title(),
            Self::Window(step) => step.title(),
            Self::Filter(filter) => filter.title(),
            Self::SketchFilter(filter) => filter.title(),
            Self::Style(style) => style.title(),
            Self::Analysis(analysis) => analysis.title(),
            Self::Section(section) => section.title(),
            Self::HighlightNext => "Highlight the next item in the view",
            Self::HighlightPrevious => "Highlight the previous item in the view",
            Self::ActivateHighlighted => "Select the highlighted item",
            Self::ListUnderPointer => "List everything under the pointer",
            Self::ContextMenu => "Show the context menu",
            Self::HideSelection => "Hide selection",
            Self::HideOthers => "Hide everything but the selection",
            Self::IsolateBody => "Isolate body in view",
            Self::ExitIsolate => "Exit isolate and show all bodies",
            Self::LookAtFace => "Look straight at the selection",
            Self::LookAtSketch => "Look straight at the edited sketch",
            Self::SelectAllShapes => "Select all faces, edges or vertices",
            Self::SelectTangentEdges => "Select the edges tangent to the selected edges",
            Self::SelectTangentFaces => "Select the faces tangent to the selected faces",
            Self::SelectHole => "Select the whole hole of the selected wall",
            Self::SelectBody => "Select the whole body",
            Self::SaveSelectionSet => "Save the selection as a set",
            Self::SelectionSets => "Selection sets…",
            Self::SelectFaceEdges => "Select the edges around the selected faces",
            Self::SelectInverse => "Invert the selection",
            Self::SelectFeatureFaces => "Select the faces of the same feature",
            Self::SelectLoop => "Select the loop of the selected edge",
            Self::SelectSimilar => "Select faces or edges like the selected ones",
            Self::ToggleVisibility => "Hide or show feature",
            Self::ShowAll => "Show everything",
            Self::TogglePrincipal => "Hide or show principal planes, axes and origin",

            Self::PrincipalOnlyWhenNeeded => {
                "Let principal planes, axes and origin show only when needed"
            }

            Self::ShowPrincipalWhenNeeded => "Show principal planes only when needed",
            Self::Lighting => "Light the rendered view",
            Self::ResetLighting => "Reset the rendered view's lighting",
            Self::ChooseBackdrop => "Choose a sky picture for the rendered view…",
            Self::ClearBackdrop => "Use the plain sky in the rendered view",
            Self::ToggleSketches => "Hide or show every sketch",
            Self::ToggleDatums => "Hide or show every datum",
            Self::ToggleBodies => "Hide or show every body",
            Self::SaveView => "Save the current view",
            Self::SavedViews => "Saved views…",
            Self::SetHomeView => "Make the current view the Isometric view",
            Self::ResetHomeView => "Reset the Isometric view",
            Self::ToggleProjection => "Switch between perspective and orthographic",
            Self::AutomaticProjection => "Perspective that turns orthographic in a standard view",
            Self::ToggleSnapping => "Turn snapping on or off",
            Self::ToggleGridSnapping => "Snap to the grid",
            Self::ToggleSizeRounding => "Draw in round sizes",
            Self::ToggleLasso => "Select with a lasso",
            Self::TogglePaintSelection => "Select faces by painting over them",
            Self::ToggleSelectThrough => "Select through to what is hidden",
            Self::CycleSelectionPriority => "Cycle the selection priority: body, face, edge",
            Self::ToggleTypedDimensions => "Keep typed values as dimensions",
            Self::DrawSymmetrically => "Draw symmetrically about the selected line",
            Self::TypeValue => "Type an exact value",
            Self::ToggleFirstDimensionScales => "Scale the whole sketch on its first dimension",
            Self::ToggleGlyphs => "Show or hide constraint glyphs",
            Self::ToggleDimensions => "Show or hide dimensions on the model",
            Self::ToggleAutoHideMarks => "Auto-hide crowded dimensions and glyphs",
            Self::ToggleCentresOfMass => "Show or hide centres of mass",
            Self::ToggleControlPolygons => "Show or hide spline control polygons",
            Self::ToggleCosmeticThreads => "Show modelled threads as cosmetic",
            Self::MinimizeWindow => "Minimize the window",
            Self::MaximizeWindow => "Maximize or restore the window",
            Self::FullScreen => "Enter or leave full screen",
            Self::OpenSample(sample) => return format!("Open the {} sample", sample.title()),
            Self::OpenRecent(slot) => return slot.title(),
            Self::ForgetRecent(slot) => return slot.forget_title(),
            Self::ClearRecent => "Clear recent files",
            Self::RecoverUnsaved => "Recover unsaved work…",
            Self::CancelExport => "Cancel the export",
            Self::CancelImageExport => "Cancel the image export",
            Self::CancelImport => "Cancel the import",
            Self::Recompute => "Recompute the model",
            Self::CancelRecompute => "Cancel the recompute",
            Self::CancelAnalysis => "Cancel the face analysis",
            Self::CancelAssistant => "Stop the AI assistant",
            Self::AnalyseAgain => "Analyse faces again",
            Self::CancelMassProperties => "Cancel the mass properties",
            Self::WorkOutMassProperties => "Work out the stopped mass properties",
            Self::CancelPreparingBodies => "Cancel preparing bodies for display",
            Self::ShowRestOfBodies => "Show the rest of the bodies",
            Self::CancelUploading => "Cancel loading to the graphics card",
            Self::ContinueUploading => "Continue loading to the graphics card",
            Self::CancelIsocurves => "Cancel the isocurves",
            Self::CancelInterference => "Cancel the interference check",
            Self::CancelOutline => "Cancel projecting the outline",
            Self::CheckInterferenceAgain => "Check interference again",
            Self::RenameFeature => "Rename feature",
            Self::GroupFeatures => "Group features",
            Self::Ungroup => "Ungroup",
            Self::RenameGroup => "Rename group",
            Self::MoveFeatureUp => "Move feature up",
            Self::MoveFeatureDown => "Move feature down",
            Self::DeleteFeature => "Delete feature",
            Self::CopyFeatures => "Copy features",
            Self::PasteFeatures => "Paste features",
            Self::CancelPaste => "Cancel the paste",
            Self::SuppressFeature => "Suppress or unsuppress feature",
            Self::RollToHere => "Roll back to here",
            Self::RollToEnd => "Roll to end",
            Self::RollbackUp => "Move the rollback bar up",
            Self::RollbackDown => "Move the rollback bar down",
            Self::EditFeature => "Edit feature",
            Self::EditSketch => "Edit the sketch",
            Self::CloseFeature => "Finish editing feature",
            Self::CancelFeature => "Cancel the changes to the feature",
            Self::DetachSketch => "Detach sketch",
            Self::PlaceSketch => "Place sketch on selected plane or face",
            Self::UseSelectedAxis => "Revolve about selected axis",
            Self::ExtrudeUpToSelected => "Extrude up to selected face or plane",
            Self::ClearChosenRegions => "Clear the chosen regions",
            Self::SelectAllRegions => "Select all regions of the sketch",
            Self::StartAtSelected => "Start extrusion or revolution at selected face or plane",
            Self::MirrorAcrossSelected => "Mirror across selected face or plane",
            Self::MirrorSelectedFaces => "Mirror the selected faces",
            Self::SplitAlongSelected => "Split along selected plane, face, curve or body",
            Self::DatumUseSelected => "Base datum on selection",
            Self::DatumTurnAboutSelected => "Turn datum plane about selected axis",
            Self::PatternUseSelected => "Pattern along or about selected axis",
            Self::PatternSecondUseSelected => "Pattern also along selected direction",
            Self::MoveTurnAboutSelected => "Turn moved body about selected axis",
            Self::ChamferEqual => "Chamfer by one distance on both faces",
            Self::ChamferTwoDistances => "Chamfer by two distances",
            Self::ChamferDistanceAngle => "Chamfer by a distance and an angle",
            Self::FilletByRadius => "Size the fillet by its radius",
            Self::FilletByChord => "Size the fillet by its chord length",
            Self::FlipChamfer => "Flip the chamfer's faces",
            Self::AddConvexEdges => "Add every convex edge to the fillet or chamfer",
            Self::AddConcaveEdges => "Add every concave edge to the fillet or chamfer",

            Self::AddEdgesOfSelectedFeature => {
                "Add every edge made by the selected face's feature to the fillet or chamfer"
            }

            Self::WrapSplitCurves => "Wrap the split face's curves round its faces",
            Self::ReverseDirection => "Reverse the direction",
            Self::FilterFeatures => "Filter the feature tree",
            Self::AddParameter => "Add parameter",
            Self::DeleteParameter => "Delete parameter",
            Self::DeleteUnusedParameters => "Delete unused parameters",
            Self::MoveParameterUp => "Move parameter up",
            Self::MoveParameterDown => "Move parameter down",
            Self::ParameterNote => "Add or edit the parameter's note",
            Self::ShowNextFailed => "Go to the next failed feature",
            Self::ShowPreviousFailed => "Go to the previous failed feature",
            Self::ShowNextWaiting => "Go to the next feature waiting for input",
            Self::ShowPreviousWaiting => "Go to the previous feature waiting for input",
            Self::UpdateReferences => "Update references",
            Self::ReplaceImport => "Replace import from file…",
            Self::ReloadImport => "Reload import from its file",
            Self::ReloadFromDisk => "Reload the model as changed on disk",
            Self::DismissOutsideChange => "Dismiss the changed-on-disk notice",
            Self::DismissNotice => "Dismiss the notice",
            Self::DismissTip => "Dismiss the tip",
            Self::HideTips => "Hide tips",
            Self::ShowStartCard => "Show the start card",
            Self::Welcome => "Welcome and samples…",
            Self::Home => "Home",
            Self::Cloud => "Cloud projects…",
            Self::CloudSignIn => "Sign in to Fusion 360",
            Self::CloudSignOut => "Sign out of Fusion 360",
            Self::OnshapeSignIn => "Sign in to Onshape",
            Self::OnshapeSignOut => "Sign out of Onshape",
            Self::CloudRefresh => "Refresh cloud projects",
            Self::CloudSend => "Send model to the cloud…",
            Self::CloudOpenInFusion => "Upload to Fusion 360 and open online",
            Self::Guide => "User guide",
            Self::Assistant => "AI assistant",
            Self::About => "About caditor",
            Self::Messages => "Recent messages",
            Self::Mate => "Mate body",
            Self::MateAngle => "Mate body at an angle",
            Self::MirrorFaces => "Mirror faces",
        };
        fixed.to_owned()
    }

    pub fn keywords(self) -> &'static [&'static str] {
        match self {
            Self::FitView => &[
                "zoom extents",
                "zoom all",
                "zoom to fit",
                "frame",
                "fit all",
            ],
            Self::ZoomToBox => &[
                "zoom window",
                "zoom area",
                "zoom region",
                "box zoom",
                "rubber band zoom",
            ],
            Self::View(StandardView::Isometric) => &["home", "default view"],
            Self::Turn(ViewTurn::Left | ViewTurn::Right | ViewTurn::Up | ViewTurn::Down) => &[
                "quarter turn",
                "next face",
                "neighbouring face",
                "adjacent face",
                "rotate view",
                "view cube arrow",
            ],
            Self::Turn(ViewTurn::Clockwise | ViewTurn::CounterClockwise) => &[
                "quarter turn",
                "rotate view",
                "spin",
                "twist",
                "view cube arrow",
            ],
            Self::ToggleCosmeticThreads => &[
                "thread",
                "modelled thread",
                "cosmetic thread",
                "faster",
                "simplified",
            ],
            Self::Undo => &["revert", "take back"],
            Self::Redo => &["again"],
            Self::RepeatLast => &["again", "do it again", "same"],
            Self::SelectInverse => &["invert", "reverse selection", "opposite", "swap"],
            Self::SelectFeatureFaces => &["boss", "feature faces", "same feature"],
            Self::SelectLoop => &["edge loop", "ring", "boundary loop"],
            Self::SelectSimilar => &["same size", "same radius", "holes", "matching", "equal"],
            Self::UndoHistory => &["history", "steps"],

            Self::HideSelection | Self::HideOthers | Self::ToggleVisibility => {
                &["visibility", "show", "hide"]
            }

            Self::IsolateBody | Self::ExitIsolate => &["isolate", "solo", "focus", "visibility"],
            Self::ShowAll => &["visibility", "unhide", "reveal"],
            Self::GroupBodies
            | Self::UngroupBodies
            | Self::RenameBodyGroup
            | Self::MoveOutOfBodyGroup => &["folder", "organise", "nest", "assembly"],
            Self::CancelAnalysis
            | Self::CancelAssistant
            | Self::CancelMassProperties
            | Self::CancelPreparingBodies
            | Self::CancelUploading
            | Self::CancelIsocurves
            | Self::CancelOutline
            | Self::CancelInterference => &["stop", "abort", "background work"],
            Self::AnalyseAgain
            | Self::WorkOutMassProperties
            | Self::ShowRestOfBodies
            | Self::ContinueUploading
            | Self::CheckInterferenceAgain => &["resume", "continue", "background work"],
            Self::Measure => &["distance", "ruler", "length", "angle", "area", "volume"],
            Self::Interference => &["collision", "clash", "overlap"],
            Self::DeleteSelection | Self::DeleteFeature => &["remove", "erase"],
            Self::Extrude => &["pad", "pocket", "boss", "push pull"],
            Self::Revolve => &["lathe", "turn", "spin"],
            Self::Sweep => &["pipe", "tube", "rail", "follow a path"],
            Self::Pipe => &["tube", "tubing", "handrail", "cable", "wire", "rod", "bend"],
            Self::Loft => &["blend", "skin", "transition", "through sections", "morph"],
            Self::Coil => &["spring", "helix", "spiral", "screw", "winding", "wire"],
            Self::Helix => &[
                "spiral", "thread", "screw", "spring", "curve", "path", "coil",
            ],
            Self::FlatSpiral => &[
                "clock spring",
                "watch spring",
                "spiral",
                "scroll",
                "coil",
                "curve",
                "path",
            ],
            Self::Rib => &["web", "stiffener", "gusset", "brace", "strengthen", "wall"],
            Self::Fillet => &["round", "blend"],
            Self::Chamfer => &["bevel"],
            Self::Shell => &["hollow"],
            Self::Draft => &[
                "draft angle",
                "taper faces",
                "mould release",
                "mold release",
                "parting line",
                "neutral plane",
                "pull direction",
            ],
            Self::ReplaceFace => &[
                "replace face",
                "face to plane",
                "flatten to plane",
                "level face",
                "align face",
                "direct edit",
                "imported body",
            ],
            Self::MoveFace => &[
                "tilt face",
                "rotate face",
                "push pull",
                "move hole",
                "relocate hole",
                "direct edit",
                "angle a wall",
            ],
            Self::DeleteFace => &[
                "remove face",
                "defeature",
                "remove fillet",
                "remove chamfer",
                "fill hole",
                "heal",
            ],
            Self::Emboss => &[
                "deboss",
                "engrave",
                "relief",
                "raise text",
                "recess text",
                "label",
                "decal",
                "wrap",
            ],
            Self::Hole => &["drill", "bore", "counterbore", "countersink"],
            Self::CurvePattern => &["path pattern", "pattern along a path", "repeat along"],
            Self::PointPattern => &["sketch pattern", "pattern at points", "repeat at"],
            Self::NewSketch => &["draw", "profile", "2d"],
            Self::Preferences => &["settings", "options", "units"],
            Self::KeyboardShortcuts => &["keymap", "keys", "bindings", "hotkeys"],
            Self::Guide => &["help", "manual", "documentation"],
            Self::Assistant => &[
                "ai", "chat", "claude", "gemini", "gpt", "openai", "mcp", "llm", "agent", "copilot",
            ],
            Self::Messages => &["log", "notifications", "errors", "history"],
            Self::Home => &["start", "welcome", "recent files", "projects", "samples"],
            Self::Cloud => &[
                "fusion", "autodesk", "onshape", "import", "account", "online", "manage", "opt out",
            ],
            Self::CloudSignIn => &["login", "log in", "autodesk", "account", "cloud"],
            Self::CloudSignOut => &["logout", "log out", "autodesk", "account", "cloud"],
            Self::OnshapeSignIn => &["login", "log in", "account", "cloud", "documents"],
            Self::OnshapeSignOut => &["logout", "log out", "account", "cloud", "documents"],
            Self::CloudRefresh => &[
                "reload",
                "projects",
                "documents",
                "fusion",
                "onshape",
                "cloud",
            ],
            Self::CloudSend => &[
                "upload", "fusion", "autodesk", "step", "push", "share", "cloud",
            ],
            Self::CloudOpenInFusion => &[
                "send", "upload", "autodesk", "step", "browser", "web", "cloud",
            ],

            Self::ToggleProjection | Self::AutomaticProjection => {
                &["perspective", "orthographic", "parallel"]
            }

            Self::ToggleSnapping => &["magnet", "snap"],
            Self::ToggleGridSnapping => &["snap to grid"],
            Self::ToggleSizeRounding => &["round sizes", "size steps", "increments"],
            Self::DrawSymmetrically => &["dynamic mirror", "mirror while drawing", "symmetry"],
            Self::LookAtFace | Self::LookAtSketch => &["normal to", "perpendicular", "face on"],
            Self::Section(SectionCommand::Toggle) => &["cross section", "clipping", "cut away"],
            Self::ExportImage => &["screenshot", "png", "picture"],
            Self::Export => &["stl", "3mf", "step", "save as stl"],
            Self::ShowExportInFolder => &["reveal", "file manager", "explorer", "open folder"],
            Self::OpenInSlicer => &[
                "slicer",
                "orcaslicer",
                "3d print",
                "print",
                "send to slicer",
            ],
            Self::OpenInFusionApp => &["fusion", "autodesk", "step", "desktop", "app", "cad"],
            Self::Import => &["dxf", "svg", "step", "stl", "obj", "3mf"],
            Self::Configurations => &["variants", "family table", "design table"],
            Self::Drawings | Self::NewDrawing => &[
                "technical drawing",
                "sheet",
                "blueprint",
                "orthographic",
                "title block",
                "2d",
            ],

            Self::ExportDrawingSheet => {
                &["pdf", "svg", "dxf", "print", "technical drawing", "sheet"]
            }

            Self::DrawingDimension => &[
                "technical drawing",
                "sheet",
                "measure",
                "length",
                "distance",
                "radius",
                "diameter",
                "angle",
                "annotate",
            ],
            Self::DrawingNote => &[
                "technical drawing",
                "sheet",
                "text",
                "label",
                "leader",
                "annotate",
            ],
            Self::DrawingCentreMarks => &[
                "technical drawing",
                "sheet",
                "center mark",
                "centerline",
                "centreline",
                "axis",
                "hole",
                "annotate",
            ],
            Self::DrawingCrop | Self::DrawingUncrop => &[
                "technical drawing",
                "sheet",
                "crop view",
                "uncrop",
                "partial view",
            ],
            Self::DrawingCentreMark => &[
                "technical drawing",
                "sheet",
                "center mark",
                "centerline",
                "axis",
                "circle",
                "cylinder",
                "annotate",
            ],
            Self::DrawingCallout => &[
                "technical drawing",
                "sheet",
                "hole callout",
                "thread",
                "tapped",
                "counterbore",
                "countersink",
                "depth",
                "annotate",
            ],
            Self::DrawingBaseline => &[
                "technical drawing",
                "sheet",
                "parallel dimensions",
                "datum dimensions",
                "stacked",
                "measure",
                "annotate",
            ],
            Self::DrawingOrdinate => &[
                "technical drawing",
                "sheet",
                "running dimensions",
                "coordinate dimensions",
                "datum",
                "zero",
                "measure",
                "annotate",
            ],
            Self::SheetInView => &[
                "technical drawing",
                "sheet",
                "full size",
                "enlarge",
                "layout",
                "arrange views",
            ],
            Self::ImportConfigurations | Self::ExportConfigurations => &[
                "csv",
                "spreadsheet",
                "variants",
                "family table",
                "design table",
            ],
            Self::Recompute => &["rebuild", "regenerate", "update"],
            Self::Quit => &["exit", "close"],
            Self::ContextMenu => &["right click", "shortcut menu", "popup"],
            Self::TakeBackPoint => &["backspace", "undo point"],
            Self::FinishShape => &["stop", "end", "done"],
            Self::ChainArc => &["arc", "tangent", "segment", "chain"],
            Self::ShowPrincipalWhenNeeded => &["hide planes", "reference planes", "automatically"],
            Self::PrincipalOnlyWhenNeeded => &["automatic", "reset", "reference planes", "origin"],
            Self::Lighting | Self::ResetLighting => &[
                "sun",
                "light direction",
                "shadows",
                "bounce",
                "indirect",
                "exposure",
                "render",
            ],
            Self::ChooseBackdrop | Self::ClearBackdrop => &[
                "hdr",
                "hdri",
                "environment",
                "background",
                "sky",
                "image based lighting",
                "render",
            ],
            Self::Style(DisplayStyle::Rendered) => &[
                "render",
                "preview",
                "realistic",
                "pbr",
                "materials",
                "shadows",
            ],
            _ => &[],
        }
    }

    fn works_over_home(self) -> bool {
        self == Self::Palette || matches!(self.category(), Category::File | Category::Help)
    }

    pub fn category(self) -> Category {
        match self {
            Self::New
            | Self::NewFromTemplate
            | Self::SaveAsTemplate
            | Self::Open
            | Self::Save
            | Self::SaveAs
            | Self::VersionHistory
            | Self::ModelProperties
            | Self::Import
            | Self::Export
            | Self::ExportImage
            | Self::ImportParameters
            | Self::ExportParameters
            | Self::ImportConfigurations
            | Self::ExportConfigurations
            | Self::ExportSketch
            | Self::ExportFace
            | Self::ExportDrawingSheet
            | Self::KeepDrawingConstruction
            | Self::Preferences
            | Self::KeyboardShortcuts
            | Self::Quit
            | Self::OpenSample(_)
            | Self::OpenRecent(_)
            | Self::ForgetRecent(_)
            | Self::RevertToSaved
            | Self::ExportAgain
            | Self::ShowExportInFolder
            | Self::OpenInSlicer
            | Self::OpenInFusionApp
            | Self::ClearRecent
            | Self::RecoverUnsaved
            | Self::CancelExport
            | Self::CancelImageExport
            | Self::CancelImport
            | Self::Home
            | Self::Cloud
            | Self::CloudSignIn
            | Self::CloudSignOut
            | Self::OnshapeSignIn
            | Self::OnshapeSignOut
            | Self::CloudRefresh
            | Self::CloudSend
            | Self::CloudOpenInFusion
            | Self::ReloadFromDisk
            | Self::DismissOutsideChange => Category::File,
            Self::Welcome
            | Self::Guide
            | Self::Assistant
            | Self::About
            | Self::Messages
            | Self::DismissTip
            | Self::HideTips
            | Self::ShowStartCard => Category::Help,
            Self::Palette
            | Self::Undo
            | Self::UndoHistory
            | Self::Redo
            | Self::RepeatLast
            | Self::DeleteSelection
            | Self::SelectAllShapes
            | Self::SelectTangentEdges
            | Self::SelectTangentFaces
            | Self::SelectHole
            | Self::SelectBody
            | Self::SelectFaceEdges
            | Self::SelectInverse
            | Self::SelectFeatureFaces
            | Self::SelectLoop
            | Self::SelectSimilar
            | Self::SaveSelectionSet
            | Self::SelectionSets
            | Self::DismissNotice => Category::Edit,
            Self::FitView
            | Self::ZoomToBox
            | Self::SheetInView
            | Self::PreviousView
            | Self::NextView
            | Self::Measure
            | Self::Interference
            | Self::LargerInterface
            | Self::SmallerInterface
            | Self::NormalInterface
            | Self::WiderPanel
            | Self::NarrowerPanel
            | Self::NormalPanel
            | Self::View(_)
            | Self::Camera(_)
            | Self::Turn(_)
            | Self::Window(_)
            | Self::Filter(_)
            | Self::SketchFilter(_)
            | Self::Style(_)
            | Self::Analysis(_)
            | Self::CancelAnalysis
            | Self::CancelAssistant
            | Self::AnalyseAgain
            | Self::CancelMassProperties
            | Self::WorkOutMassProperties
            | Self::CancelPreparingBodies
            | Self::ShowRestOfBodies
            | Self::CancelUploading
            | Self::ContinueUploading
            | Self::CancelIsocurves
            | Self::CancelInterference
            | Self::CancelOutline
            | Self::CheckInterferenceAgain
            | Self::Section(
                SectionCommand::Toggle
                | SectionCommand::Add
                | SectionCommand::UseSelected
                | SectionCommand::Flip
                | SectionCommand::Remove,
            )
            | Self::HighlightNext
            | Self::HighlightPrevious
            | Self::ActivateHighlighted
            | Self::ListUnderPointer
            | Self::ContextMenu
            | Self::HideSelection
            | Self::HideOthers
            | Self::IsolateBody
            | Self::ExitIsolate
            | Self::LookAtFace
            | Self::LookAtSketch
            | Self::ToggleVisibility
            | Self::ShowAll
            | Self::TogglePrincipal
            | Self::PrincipalOnlyWhenNeeded
            | Self::ShowPrincipalWhenNeeded
            | Self::Lighting
            | Self::ResetLighting
            | Self::ChooseBackdrop
            | Self::ClearBackdrop
            | Self::ToggleSketches
            | Self::ToggleDatums
            | Self::ToggleBodies
            | Self::SaveView
            | Self::SavedViews
            | Self::SetHomeView
            | Self::ResetHomeView
            | Self::ToggleProjection
            | Self::AutomaticProjection
            | Self::ToggleSnapping
            | Self::ToggleGridSnapping
            | Self::ToggleSizeRounding
            | Self::ToggleLasso
            | Self::TogglePaintSelection
            | Self::ToggleSelectThrough
            | Self::CycleSelectionPriority
            | Self::ToggleGlyphs
            | Self::ToggleDimensions
            | Self::ToggleAutoHideMarks
            | Self::ToggleCentresOfMass
            | Self::ToggleControlPolygons
            | Self::ToggleCosmeticThreads
            | Self::MinimizeWindow
            | Self::MaximizeWindow
            | Self::FullScreen => Category::View,
            Self::NewSketch
            | Self::Extrude
            | Self::Revolve
            | Self::Sweep
            | Self::Pipe
            | Self::Loft
            | Self::Coil
            | Self::Rib
            | Self::Hole
            | Self::NewBox
            | Self::NewCylinder
            | Self::NewSphere
            | Self::NewTorus
            | Self::Thread
            | Self::NewCone
            | Self::NewWedge
            | Self::NewPrism
            | Self::Fillet
            | Self::Chamfer
            | Self::Shell
            | Self::OffsetFace
            | Self::DeleteFace
            | Self::Emboss
            | Self::MoveFace
            | Self::Draft
            | Self::ReplaceFace
            | Self::SplitFace
            | Self::Combine
            | Self::Move
            | Self::CopyBody
            | Self::Mirror
            | Self::Split
            | Self::Mate
            | Self::MateAngle
            | Self::MirrorFaces
            | Self::Scale
            | Self::BodyAppearance
            | Self::RenameBody
            | Self::RemoveBody
            | Self::GroupBodies
            | Self::UngroupBodies
            | Self::RenameBodyGroup
            | Self::MoveOutOfBodyGroup
            | Self::LinearPattern
            | Self::CircularPattern
            | Self::CurvePattern
            | Self::PointPattern
            | Self::DatumPlane
            | Self::DatumAxis
            | Self::DatumPoint
            | Self::CoordinateSystem
            | Self::Helix
            | Self::FlatSpiral
            | Self::InsertImage
            | Self::ScaleModel
            | Self::Configurations
            | Self::Drawings
            | Self::NewDrawing
            | Self::DrawingDimension
            | Self::DrawingNote
            | Self::DrawingCentreMarks
            | Self::DrawingCrop
            | Self::DrawingUncrop
            | Self::DrawingCentreMark
            | Self::DrawingCallout
            | Self::DrawingBaseline
            | Self::DrawingOrdinate
            | Self::Recompute
            | Self::CancelRecompute
            | Self::RenameFeature
            | Self::GroupFeatures
            | Self::Ungroup
            | Self::RenameGroup
            | Self::MoveFeatureUp
            | Self::MoveFeatureDown
            | Self::DeleteFeature
            | Self::CopyFeatures
            | Self::PasteFeatures
            | Self::CancelPaste
            | Self::SuppressFeature
            | Self::RollToHere
            | Self::RollToEnd
            | Self::RollbackUp
            | Self::RollbackDown
            | Self::EditFeature
            | Self::EditSketch
            | Self::CloseFeature
            | Self::CancelFeature
            | Self::DetachSketch
            | Self::PlaceSketch
            | Self::UseSelectedAxis
            | Self::ExtrudeUpToSelected
            | Self::ClearChosenRegions
            | Self::SelectAllRegions
            | Self::StartAtSelected
            | Self::MirrorAcrossSelected
            | Self::MirrorSelectedFaces
            | Self::SplitAlongSelected
            | Self::DatumUseSelected
            | Self::DatumTurnAboutSelected
            | Self::PatternUseSelected
            | Self::PatternSecondUseSelected
            | Self::MoveTurnAboutSelected
            | Self::ChamferEqual
            | Self::ChamferTwoDistances
            | Self::ChamferDistanceAngle
            | Self::FilletByRadius
            | Self::FilletByChord
            | Self::FlipChamfer
            | Self::AddConvexEdges
            | Self::AddConcaveEdges
            | Self::AddEdgesOfSelectedFeature
            | Self::WrapSplitCurves
            | Self::ReverseDirection
            | Self::FilterFeatures
            | Self::AddParameter
            | Self::DeleteParameter
            | Self::DeleteUnusedParameters
            | Self::MoveParameterUp
            | Self::MoveParameterDown
            | Self::ParameterNote
            | Self::ShowNextFailed
            | Self::ShowPreviousFailed
            | Self::ShowNextWaiting
            | Self::ShowPreviousWaiting
            | Self::UpdateReferences
            | Self::ReplaceImport
            | Self::ReloadImport => Category::Model,
            Self::FinishSketch
            | Self::CancelSketch
            | Self::ReverseArc
            | Self::ChainArc
            | Self::TakeBackPoint
            | Self::FinishShape
            | Self::CancelShape
            | Self::MoreSides
            | Self::FewerSides
            | Self::MoreDegree
            | Self::FewerDegree
            | Self::Construction
            | Self::ToggleConstraintActive
            | Self::SplitCurve
            | Self::BreakCurves
            | Self::UnlinkProjection
            | Self::RespaceFitSplines
            | Self::InsertSplinePoint
            | Self::RaiseSplineDegree
            | Self::LowerSplineDegree
            | Self::AddTangentHandle
            | Self::RotateGeometry
            | Self::ScaleGeometry
            | Self::ToggleTypedDimensions
            | Self::DrawSymmetrically
            | Self::TypeValue
            | Self::ToggleFirstDimensionScales
            | Self::MoveGeometry
            | Self::SelectAll
            | Self::SelectFree
            | Self::SelectOpenEnds
            | Self::SelectRedundant
            | Self::FindRelations
            | Self::DimensionFromDatum
            | Self::CheckSketch
            | Self::CopyGeometry
            | Self::CutGeometry
            | Self::PasteGeometry
            | Self::IntersectBody
            | Self::ProjectSketch
            | Self::ProjectOutline
            | Self::Section(SectionCommand::SliceSketch)
            | Self::SketchTool(_)
            | Self::ShapeMode(_) => Category::Sketch,
            Self::Constraint(_) => Category::Constraint,
        }
    }

    pub fn scope(self) -> Scope {
        match self {
            Self::FinishSketch
            | Self::CancelSketch
            | Self::ReverseArc
            | Self::ChainArc
            | Self::TakeBackPoint
            | Self::FinishShape
            | Self::CancelShape
            | Self::MoreSides
            | Self::FewerSides
            | Self::MoreDegree
            | Self::FewerDegree
            | Self::Construction
            | Self::ToggleConstraintActive
            | Self::SplitCurve
            | Self::BreakCurves
            | Self::UnlinkProjection
            | Self::RespaceFitSplines
            | Self::InsertSplinePoint
            | Self::RaiseSplineDegree
            | Self::LowerSplineDegree
            | Self::AddTangentHandle
            | Self::RotateGeometry
            | Self::ScaleGeometry
            | Self::ToggleTypedDimensions
            | Self::DrawSymmetrically
            | Self::TypeValue
            | Self::ToggleFirstDimensionScales
            | Self::MoveGeometry
            | Self::SelectAll
            | Self::SelectFree
            | Self::SelectOpenEnds
            | Self::SelectRedundant
            | Self::FindRelations
            | Self::DimensionFromDatum
            | Self::CheckSketch
            | Self::CopyGeometry
            | Self::CutGeometry
            | Self::PasteGeometry
            | Self::IntersectBody
            | Self::ProjectSketch
            | Self::ProjectOutline
            | Self::Section(SectionCommand::SliceSketch)
            | Self::SketchTool(_)
            | Self::ShapeMode(_)
            | Self::Constraint(_) => Scope::Sketch,

            Self::TogglePrincipal | Self::CopyFeatures | Self::PasteFeatures => {
                Scope::OutsideSketch
            }

            command if command.sketch_twin().is_some() => Scope::OutsideSketch,
            _ => Scope::Anywhere,
        }
    }

    pub fn sketch_twin(self) -> Option<Self> {
        match self {
            Self::Move => Some(Self::MoveGeometry),
            Self::Scale => Some(Self::ScaleGeometry),
            Self::Mirror => Some(Self::SketchTool(Tool::Mirror)),
            Self::LinearPattern => Some(Self::SketchTool(Tool::RectangularPattern)),
            Self::CircularPattern => Some(Self::SketchTool(Tool::CircularPattern)),
            Self::Fillet => Some(Self::SketchTool(Tool::Fillet)),
            Self::Chamfer => Some(Self::SketchTool(Tool::Chamfer)),
            _ => None,
        }
    }

    pub fn default_shortcuts(self) -> Vec<KeyboardShortcut> {
        let command = |key| KeyboardShortcut::new(Modifiers::COMMAND, key);
        let command_shift = |key| KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, key);
        let plain = |key| KeyboardShortcut::new(Modifiers::NONE, key);
        let alt = |key| KeyboardShortcut::new(Modifiers::ALT, key);
        let alt_shift = |key| KeyboardShortcut::new(Modifiers::ALT | Modifiers::SHIFT, key);
        match self {
            Self::Palette => vec![command_shift(Key::P)],
            Self::New => vec![command(Key::N)],
            Self::Open => vec![command(Key::O)],
            Self::Save => vec![command(Key::S)],
            Self::SaveAs => vec![command_shift(Key::S)],
            Self::Import => vec![command(Key::I)],
            Self::Export => vec![command(Key::E)],
            Self::ExportImage => vec![command_shift(Key::E)],
            Self::Preferences => vec![command(Key::Comma)],
            Self::KeyboardShortcuts => vec![command(Key::Slash)],
            Self::Quit => vec![command(Key::Q)],
            Self::Undo => vec![command(Key::Z)],
            Self::Redo => vec![command_shift(Key::Z), command(Key::Y)],
            Self::RepeatLast => vec![plain(Key::F4)],
            Self::FitView => vec![plain(Key::F)],
            Self::PreviousView => vec![alt(Key::ArrowLeft)],
            Self::NextView => vec![alt(Key::ArrowRight)],
            Self::Measure => vec![plain(Key::I)],
            Self::ToggleProjection => vec![plain(Key::O)],
            Self::LargerInterface => vec![command(Key::Plus), command(Key::Equals)],
            Self::SmallerInterface => vec![command(Key::Minus)],
            Self::NormalInterface => vec![command(Key::Num0)],
            Self::View(view) => vec![KeyboardShortcut::new(Modifiers::ALT, view.key())],
            Self::Camera(camera) => vec![camera.shortcut()],
            Self::Window(step) => vec![step.shortcut()],
            Self::Turn(_) => Vec::new(),
            Self::HighlightNext => vec![plain(Key::N)],
            Self::HighlightPrevious => vec![alt_shift(Key::N)],
            Self::ActivateHighlighted => vec![plain(Key::Space)],
            Self::ListUnderPointer => vec![alt(Key::W)],
            Self::ContextMenu => vec![KeyboardShortcut::new(Modifiers::SHIFT, Key::F10)],
            Self::HideSelection => vec![plain(Key::H)],
            Self::HideOthers => vec![alt_shift(Key::H)],
            Self::LookAtFace => vec![alt(Key::V)],
            Self::ToggleGlyphs => vec![alt(Key::G)],
            Self::LookAtSketch => vec![alt_shift(Key::V)],
            Self::SelectAllShapes => vec![command_shift(Key::A)],
            Self::SelectTangentEdges => vec![alt(Key::T)],
            Self::SelectTangentFaces => vec![alt_shift(Key::T)],
            Self::SelectFaceEdges => vec![alt_shift(Key::E)],
            Self::SelectInverse => vec![command_shift(Key::I)],
            Self::SelectFeatureFaces => vec![alt_shift(Key::F)],
            Self::SelectLoop => vec![alt_shift(Key::G)],
            Self::SelectSimilar => vec![alt_shift(Key::A)],
            Self::ShowAll => vec![KeyboardShortcut::new(Modifiers::ALT, Key::H)],
            Self::SketchTool(tool) => tool_shortcuts(tool),
            Self::Constraint(tool) => vec![KeyboardShortcut::new(
                Modifiers::SHIFT,
                constraint_key(tool),
            )],
            Self::DeleteSelection => vec![plain(Key::Delete), plain(Key::Backspace)],
            Self::ReverseArc => vec![plain(Key::X)],
            Self::MoreSides => vec![plain(Key::CloseBracket)],
            Self::FewerSides => vec![plain(Key::OpenBracket)],
            Self::MoreDegree => vec![alt(Key::CloseBracket)],
            Self::FewerDegree => vec![alt(Key::OpenBracket)],
            Self::Construction => vec![plain(Key::Q)],
            Self::MoveGeometry => vec![plain(Key::M), alt(Key::M)],
            Self::ScaleGeometry => vec![alt_shift(Key::S)],
            Self::SelectAll => vec![command(Key::A)],
            Self::CopyGeometry => vec![command(Key::C)],
            Self::CutGeometry => vec![command(Key::X)],
            Self::PasteGeometry => vec![command(Key::V)],
            Self::CopyFeatures => vec![command(Key::C)],
            Self::PasteFeatures => vec![command(Key::V)],
            Self::IntersectBody => vec![KeyboardShortcut::new(Modifiers::SHIFT, Key::Space)],
            Self::RenameFeature => vec![plain(Key::F2)],
            Self::GroupFeatures => vec![command(Key::G)],
            Self::Recompute => vec![plain(Key::F5)],
            Self::EditFeature => vec![plain(Key::E)],
            Self::ShowNextFailed => vec![plain(Key::F8)],
            Self::ShowPreviousFailed => vec![KeyboardShortcut::new(Modifiers::SHIFT, Key::F8)],
            Self::ShowNextWaiting => vec![plain(Key::F9)],
            Self::ShowPreviousWaiting => vec![KeyboardShortcut::new(Modifiers::SHIFT, Key::F9)],
            Self::Guide => vec![plain(Key::F1)],
            Self::FilterFeatures => vec![command(Key::F)],
            Self::RollbackUp => vec![KeyboardShortcut::new(Modifiers::ALT, Key::ArrowUp)],
            Self::RollbackDown => vec![KeyboardShortcut::new(Modifiers::ALT, Key::ArrowDown)],
            Self::FullScreen => vec![plain(Key::F11)],
            Self::NewSketch => vec![alt(Key::N)],
            Self::Extrude => vec![alt(Key::E)],
            Self::Revolve => vec![alt(Key::R)],
            Self::Sweep => vec![alt_shift(Key::W)],
            Self::Pipe => vec![alt_shift(Key::I)],
            Self::Loft => Vec::new(),
            Self::Hole => vec![alt(Key::O)],
            Self::NewBox => vec![alt(Key::B)],
            Self::NewCylinder => vec![alt(Key::Y)],
            Self::NewSphere => vec![alt(Key::U)],
            Self::NewTorus => vec![alt_shift(Key::U)],
            Self::Thread => vec![alt_shift(Key::O)],
            Self::Fillet => vec![alt(Key::F)],
            Self::Chamfer => vec![alt(Key::C)],
            Self::Shell => vec![alt(Key::S)],
            Self::OffsetFace => vec![alt(Key::Q)],
            Self::DeleteFace => vec![alt_shift(Key::Q)],
            Self::Emboss => vec![alt_shift(Key::Y)],
            Self::MoveFace => vec![alt_shift(Key::J)],
            Self::Draft => Vec::new(),
            Self::ReplaceFace => Vec::new(),
            Self::SplitFace => vec![alt_shift(Key::K)],
            Self::Combine => vec![alt(Key::J)],
            Self::Move => vec![alt(Key::M), plain(Key::M)],
            Self::CopyBody => vec![alt_shift(Key::C)],
            Self::Mirror => vec![alt_shift(Key::M)],
            Self::Split => vec![alt(Key::K)],
            Self::Scale => vec![alt_shift(Key::S)],
            Self::LinearPattern => vec![alt(Key::L)],
            Self::CircularPattern => vec![alt_shift(Key::L)],
            Self::DatumPlane => vec![alt(Key::D)],
            Self::DatumAxis => vec![alt_shift(Key::D)],
            Self::DatumPoint => vec![alt_shift(Key::P)],
            Self::ClearChosenRegions => vec![alt_shift(Key::R)],
            Self::TogglePrincipal => vec![plain(Key::P)],
            Self::VersionHistory
            | Self::Rib
            | Self::SelectAllRegions
            | Self::CoordinateSystem
            | Self::InsertImage
            | Self::ScaleModel
            | Self::Configurations
            | Self::Drawings
            | Self::NewDrawing
            | Self::DrawingDimension
            | Self::DrawingNote
            | Self::DrawingCentreMarks
            | Self::DrawingCrop
            | Self::DrawingUncrop
            | Self::DrawingCentreMark
            | Self::DrawingCallout
            | Self::DrawingBaseline
            | Self::DrawingOrdinate
            | Self::ModelProperties
            | Self::ExportSketch
            | Self::ExportFace
            | Self::ExportDrawingSheet
            | Self::KeepDrawingConstruction
            | Self::Interference
            | Self::BodyAppearance
            | Self::RenameBody
            | Self::RemoveBody
            | Self::GroupBodies
            | Self::UngroupBodies
            | Self::RenameBodyGroup
            | Self::MoveOutOfBodyGroup
            | Self::SelectBody
            | Self::SelectHole
            | Self::SaveSelectionSet
            | Self::SelectionSets
            | Self::FinishSketch
            | Self::CancelSketch
            | Self::ShapeMode(_)
            | Self::ToggleConstraintActive
            | Self::SplitCurve
            | Self::BreakCurves
            | Self::UnlinkProjection
            | Self::RespaceFitSplines
            | Self::InsertSplinePoint
            | Self::RaiseSplineDegree
            | Self::LowerSplineDegree
            | Self::AddTangentHandle
            | Self::ProjectSketch
            | Self::ProjectOutline
            | Self::RotateGeometry
            | Self::ToggleTypedDimensions
            | Self::DrawSymmetrically
            | Self::TypeValue
            | Self::ChainArc
            | Self::TakeBackPoint
            | Self::FinishShape
            | Self::CancelShape
            | Self::ToggleFirstDimensionScales
            | Self::Filter(_)
            | Self::SketchFilter(_)
            | Self::Style(_)
            | Self::Analysis(_)
            | Self::Section(_)
            | Self::NewFromTemplate
            | Self::SaveAsTemplate
            | Self::ImportParameters
            | Self::ExportParameters
            | Self::ImportConfigurations
            | Self::ExportConfigurations
            | Self::OpenSample(_)
            | Self::OpenRecent(_)
            | Self::ForgetRecent(_)
            | Self::RevertToSaved
            | Self::ExportAgain
            | Self::ShowExportInFolder
            | Self::OpenInSlicer
            | Self::OpenInFusionApp
            | Self::ClearRecent
            | Self::RecoverUnsaved
            | Self::CancelExport
            | Self::CancelImageExport
            | Self::CancelImport
            | Self::CancelRecompute
            | Self::CancelAnalysis
            | Self::CancelAssistant
            | Self::AnalyseAgain
            | Self::CancelMassProperties
            | Self::WorkOutMassProperties
            | Self::CancelPreparingBodies
            | Self::ShowRestOfBodies
            | Self::CancelUploading
            | Self::ContinueUploading
            | Self::CancelIsocurves
            | Self::CancelInterference
            | Self::CancelOutline
            | Self::CheckInterferenceAgain
            | Self::CancelPaste
            | Self::Ungroup
            | Self::RenameGroup
            | Self::MoveFeatureUp
            | Self::MoveFeatureDown
            | Self::DeleteFeature
            | Self::SuppressFeature
            | Self::RollToHere
            | Self::RollToEnd
            | Self::ToggleVisibility
            | Self::ToggleSnapping
            | Self::ToggleGridSnapping
            | Self::ToggleSizeRounding
            | Self::AutomaticProjection
            | Self::ToggleLasso
            | Self::TogglePaintSelection
            | Self::ToggleSelectThrough
            | Self::CycleSelectionPriority
            | Self::ToggleDimensions
            | Self::ToggleAutoHideMarks
            | Self::ToggleCentresOfMass
            | Self::ToggleControlPolygons
            | Self::ToggleCosmeticThreads
            | Self::PrincipalOnlyWhenNeeded
            | Self::ShowPrincipalWhenNeeded
            | Self::Lighting
            | Self::ResetLighting
            | Self::ChooseBackdrop
            | Self::ClearBackdrop
            | Self::MinimizeWindow
            | Self::MaximizeWindow
            | Self::SaveView
            | Self::SavedViews
            | Self::SetHomeView
            | Self::ResetHomeView
            | Self::EditSketch
            | Self::CloseFeature
            | Self::CancelFeature
            | Self::DetachSketch
            | Self::PlaceSketch
            | Self::UseSelectedAxis
            | Self::ExtrudeUpToSelected
            | Self::StartAtSelected
            | Self::MirrorAcrossSelected
            | Self::MirrorSelectedFaces
            | Self::SplitAlongSelected
            | Self::DatumUseSelected
            | Self::DatumTurnAboutSelected
            | Self::PatternUseSelected
            | Self::PatternSecondUseSelected
            | Self::MoveTurnAboutSelected
            | Self::ChamferEqual
            | Self::ChamferTwoDistances
            | Self::ChamferDistanceAngle
            | Self::FilletByRadius
            | Self::FilletByChord
            | Self::FlipChamfer
            | Self::AddConvexEdges
            | Self::AddConcaveEdges
            | Self::AddEdgesOfSelectedFeature
            | Self::WrapSplitCurves
            | Self::ReverseDirection
            | Self::AddParameter
            | Self::DeleteParameter
            | Self::DeleteUnusedParameters
            | Self::MoveParameterUp
            | Self::MoveParameterDown
            | Self::ParameterNote
            | Self::UpdateReferences
            | Self::ReplaceImport
            | Self::ReloadImport
            | Self::ReloadFromDisk
            | Self::ZoomToBox
            | Self::SheetInView
            | Self::DismissOutsideChange
            | Self::DismissNotice
            | Self::DismissTip
            | Self::HideTips
            | Self::ShowStartCard
            | Self::Welcome
            | Self::Home
            | Self::Cloud
            | Self::CloudSignIn
            | Self::CloudSignOut
            | Self::OnshapeSignIn
            | Self::OnshapeSignOut
            | Self::CloudRefresh
            | Self::CloudSend
            | Self::CloudOpenInFusion
            | Self::About
            | Self::Messages
            | Self::Mate
            | Self::MateAngle
            | Self::MirrorFaces
            | Self::UndoHistory
            | Self::SelectFree
            | Self::SelectOpenEnds
            | Self::SelectRedundant
            | Self::FindRelations
            | Self::DimensionFromDatum
            | Self::CheckSketch
            | Self::ToggleSketches
            | Self::ToggleDatums
            | Self::ToggleBodies
            | Self::NewCone
            | Self::NewWedge
            | Self::NewPrism
            | Self::CurvePattern
            | Self::PointPattern
            | Self::Coil
            | Self::Helix
            | Self::FlatSpiral
            | Self::WiderPanel
            | Self::NarrowerPanel
            | Self::NormalPanel
            | Self::IsolateBody
            | Self::ExitIsolate
            | Self::Assistant => Vec::new(),
        }
    }

    pub fn title_with(self, detail: &str) -> String {
        match self {
            Self::ExportAgain => format!("Export again to {detail}"),
            Self::RepeatLast => format!("Repeat {detail}"),
            _ => format!("{}: {detail}", self.title()),
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::all().find(|command| command.id() == id)
    }
}

fn tool_shortcuts(tool: Tool) -> Vec<KeyboardShortcut> {
    let plain = |key| KeyboardShortcut::new(Modifiers::NONE, key);
    let alt = |key| KeyboardShortcut::new(Modifiers::ALT, key);
    let alt_shift = |key| KeyboardShortcut::new(Modifiers::ALT | Modifiers::SHIFT, key);
    match tool {
        Tool::Select
        | Tool::TangentCircle
        | Tool::Gear
        | Tool::Text
        | Tool::Ellipse
        | Tool::EllipticalArc
        | Tool::Conic => Vec::new(),
        Tool::Point => vec![plain(Key::P)],
        Tool::Line => vec![plain(Key::L)],
        Tool::Rectangle => vec![plain(Key::R)],
        Tool::Circle => vec![plain(Key::C)],
        Tool::Arc => vec![plain(Key::A)],
        Tool::ThreePointArc => vec![alt(Key::A)],
        Tool::TangentArc => vec![plain(Key::T)],
        Tool::Slot => vec![plain(Key::U)],
        Tool::Polygon => vec![plain(Key::G)],
        Tool::Spline => vec![plain(Key::S)],
        Tool::Trim => vec![plain(Key::K)],
        Tool::Extend => vec![plain(Key::J)],
        Tool::Offset => vec![plain(Key::W)],
        Tool::Mirror => vec![plain(Key::Y), alt_shift(Key::M)],
        Tool::Fillet => vec![plain(Key::B), alt(Key::F)],
        Tool::Chamfer => vec![plain(Key::V), alt(Key::C)],
        Tool::RectangularPattern => vec![alt(Key::L)],
        Tool::CircularPattern => vec![alt_shift(Key::L)],
        Tool::Project => vec![alt(Key::P)],
        Tool::Intersect => vec![alt(Key::I)],
        Tool::Dimension => vec![plain(Key::D)],
        Tool::BlendCurve => vec![alt_shift(Key::B)],
    }
}

fn constraint_key(tool: ConstraintTool) -> Key {
    match tool {
        ConstraintTool::Coincident => Key::C,
        ConstraintTool::Midpoint => Key::M,
        ConstraintTool::Concentric => Key::O,
        ConstraintTool::Collinear => Key::I,
        ConstraintTool::Fix => Key::F,
        ConstraintTool::Horizontal => Key::H,
        ConstraintTool::Vertical => Key::V,
        ConstraintTool::Parallel => Key::P,
        ConstraintTool::Perpendicular => Key::L,
        ConstraintTool::Tangent => Key::T,
        ConstraintTool::Curvature => Key::G,
        ConstraintTool::Equal => Key::E,
        ConstraintTool::Symmetric => Key::S,
        ConstraintTool::Distance => Key::D,
        ConstraintTool::HorizontalDistance => Key::X,
        ConstraintTool::VerticalDistance => Key::Y,
        ConstraintTool::Angle => Key::A,
        ConstraintTool::Radius => Key::R,
        ConstraintTool::Diameter => Key::W,
    }
}

pub fn normalized(modifiers: Modifiers) -> Modifiers {
    Modifiers {
        alt: modifiers.alt,
        ctrl: false,
        shift: modifiers.shift,
        mac_cmd: false,
        command: modifiers.command || modifiers.ctrl || modifiers.mac_cmd,
    }
}

pub fn is_reserved(key: Key) -> bool {
    RESERVED_KEYS.contains(&key)
}

pub fn is_modifier(key: Key) -> bool {
    MODIFIER_KEYS.contains(&key)
}

fn is_symbol(key: Key) -> bool {
    matches!(
        key,
        Key::Colon
            | Key::Comma
            | Key::Backslash
            | Key::Slash
            | Key::Pipe
            | Key::Questionmark
            | Key::Exclamationmark
            | Key::OpenBracket
            | Key::CloseBracket
            | Key::OpenCurlyBracket
            | Key::CloseCurlyBracket
            | Key::Backtick
            | Key::Minus
            | Key::Period
            | Key::Plus
            | Key::Equals
            | Key::Semicolon
            | Key::Quote
    )
}

pub fn stored_text(shortcut: &KeyboardShortcut) -> String {
    let modifiers = normalized(shortcut.modifiers);
    let names = [
        (modifiers.command, CTRL),
        (modifiers.alt, ALT),
        (modifiers.shift, SHIFT),
    ];
    names
        .into_iter()
        .filter_map(|(pressed, name)| pressed.then_some(name))
        .chain([shortcut.logical_key.name()])
        .collect::<Vec<_>>()
        .join("+")
}

pub fn display(shortcut: &KeyboardShortcut) -> String {
    let key = shortcut.logical_key;
    let key_text = if is_symbol(key) {
        key.symbol_or_name()
    } else {
        key.name()
    };
    let modifiers = normalized(shortcut.modifiers);
    let mut text = String::new();

    for (pressed, name) in [
        (modifiers.command, CTRL),
        (modifiers.alt, ALT),
        (modifiers.shift, SHIFT),
    ] {
        if pressed {
            text.push_str(name);
            text.push('+');
        }
    }

    text.push_str(key_text);
    text
}

pub fn is_named_by(shortcut: &KeyboardShortcut, query: &str) -> bool {
    let modifiers = normalized(shortcut.modifiers);
    let held = [
        (modifiers.command, CTRL),
        (modifiers.alt, ALT),
        (modifiers.shift, SHIFT),
    ];
    let key = shortcut.logical_key;

    let names_part = |part: &str| {
        part.eq_ignore_ascii_case(key.name())
            || part.eq_ignore_ascii_case(key.symbol_or_name())
            || held
                .iter()
                .any(|(pressed, name)| *pressed && part.eq_ignore_ascii_case(name))
    };
    let parts = query_keys(query);
    !parts.is_empty() && parts.into_iter().all(names_part)
}

fn query_keys(query: &str) -> Vec<&str> {
    let query = query.trim();
    let mut parts: Vec<&str> = query
        .split(|character: char| character == '+' || character.is_whitespace())
        .filter(|part| !part.is_empty())
        .collect();

    if query == "+" || query.ends_with("++") {
        parts.push("+");
    }
    parts
}

pub fn parse_stored(text: &str) -> Option<KeyboardShortcut> {
    let mut parts: Vec<&str> = text.split('+').map(str::trim).collect();

    let key = Key::from_name(parts.pop()?)?;

    if is_reserved(key) || is_modifier(key) {
        return None;
    }

    let mut modifiers = Modifiers::NONE;

    for part in parts {
        modifiers = modifiers.plus(match part {
            CTRL => Modifiers::COMMAND,
            ALT => Modifiers::ALT,
            SHIFT => Modifiers::SHIFT,
            _ => return None,
        });
    }
    Some(KeyboardShortcut::new(modifiers, key))
}

fn same(a: &KeyboardShortcut, b: &KeyboardShortcut) -> bool {
    a.logical_key == b.logical_key && normalized(a.modifiers) == normalized(b.modifiers)
}

#[derive(Clone, Debug, Default)]
pub struct Keymap {
    overrides: BTreeMap<Command, Vec<KeyboardShortcut>>,
    hints: OnceLock<BTreeMap<Command, String>>,
}

impl PartialEq for Keymap {
    fn eq(&self, other: &Self) -> bool {
        self.overrides == other.overrides
    }
}

impl Keymap {
    pub fn from_settings(settings: &Settings) -> Self {
        let mut keymap = Self::default();

        for key in settings.keys_under(SETTINGS_PREFIX) {
            let Some(command) = key.strip_prefix(SETTINGS_PREFIX).and_then(Command::from_id) else {
                continue;
            };
            let Some(texts) = settings.texts(&key) else {
                continue;
            };
            let shortcuts: Vec<KeyboardShortcut> =
                texts.iter().filter_map(|text| parse_stored(text)).collect();

            if shortcuts.is_empty() && !texts.is_empty() {
                continue;
            }

            keymap.set(command, shortcuts);
        }

        keymap.prefer_overrides();
        keymap
    }

    fn prefer_overrides(&mut self) {
        let overridden: Vec<Command> = self.overrides.keys().copied().collect();

        for command in &overridden {
            for shortcut in self.shortcuts(*command) {
                for other in self.conflicts(*command, &shortcut) {
                    if !overridden.contains(&other) {
                        self.unbind(other, shortcut);
                    }
                }
            }
        }
    }

    pub fn write(&self, loaded: &Self, settings: &mut Settings) {
        for command in Command::all() {
            let shortcuts = self.shortcuts(command);

            if shortcuts == loaded.shortcuts(command) {
                continue;
            }

            let key = format!("{SETTINGS_PREFIX}{}", command.id());
            if self.is_default(command) {
                settings.remove(&key);
            } else {
                let texts: Vec<String> = shortcuts.iter().map(stored_text).collect();

                settings.set_texts(&key, &texts);
            }
        }
    }

    pub fn shortcuts(&self, command: Command) -> Vec<KeyboardShortcut> {
        self.overrides
            .get(&command)
            .cloned()
            .unwrap_or_else(|| command.default_shortcuts())
    }

    pub fn hint(&self, command: Command) -> Option<&str> {
        self.hints
            .get_or_init(|| {
                Command::all()
                    .filter_map(|command| Some((command, display(&self.first(command)?))))
                    .collect()
            })
            .get(&command)
            .map(String::as_str)
    }

    pub fn first(&self, command: Command) -> Option<KeyboardShortcut> {
        self.shortcuts(command).first().copied()
    }

    pub fn is_default(&self, command: Command) -> bool {
        !self.overrides.contains_key(&command)
    }

    pub fn is_all_default(&self) -> bool {
        self.overrides.is_empty()
    }

    pub fn conflicts(&self, command: Command, shortcut: &KeyboardShortcut) -> Vec<Command> {
        Command::all()
            .filter(|other| *other != command && other.scope().overlaps(command.scope()))
            .filter(|other| {
                self.shortcuts(*other)
                    .iter()
                    .any(|bound| same(bound, shortcut))
            })
            .collect()
    }

    pub fn bind(&mut self, command: Command, shortcut: KeyboardShortcut) {
        for other in self.conflicts(command, &shortcut) {
            self.unbind(other, shortcut);
        }

        let mut shortcuts = self.shortcuts(command);

        if !shortcuts.iter().any(|bound| same(bound, &shortcut)) {
            shortcuts.push(shortcut);
        }

        self.set(command, shortcuts);
    }

    pub fn unbind(&mut self, command: Command, shortcut: KeyboardShortcut) {
        let mut shortcuts = self.shortcuts(command);

        shortcuts.retain(|bound| !same(bound, &shortcut));
        self.set(command, shortcuts);
    }

    pub fn reset_conflicts(&self, command: Command) -> Vec<(KeyboardShortcut, Vec<Command>)> {
        command
            .default_shortcuts()
            .into_iter()
            .map(|shortcut| (shortcut, self.conflicts(command, &shortcut)))
            .filter(|(_, holders)| !holders.is_empty())
            .collect()
    }

    pub fn reset(&mut self, command: Command) {
        self.overrides.remove(&command);
        self.hints = OnceLock::new();

        for shortcut in command.default_shortcuts() {
            for other in self.conflicts(command, &shortcut) {
                self.unbind(other, shortcut);
            }
        }
    }

    pub fn reset_all(&mut self) {
        self.overrides.clear();
        self.hints = OnceLock::new();
    }

    fn set(&mut self, command: Command, shortcuts: Vec<KeyboardShortcut>) {
        self.hints = OnceLock::new();
        if shortcuts == command.default_shortcuts() {
            self.overrides.remove(&command);
        } else {
            self.overrides.insert(command, shortcuts);
        }
    }

    fn command_for(
        &self,
        pressed: &KeyboardShortcut,
        situation: &Situation,
    ) -> Option<(Command, KeyboardShortcut)> {
        let candidates: Vec<(Command, KeyboardShortcut)> = Command::all()
            .filter(|command| situation.allows(*command))
            .flat_map(|command| {
                self.shortcuts(command)
                    .into_iter()
                    .map(move |shortcut| (command, shortcut))
            })
            .filter(|(_, shortcut)| shortcut.logical_key == pressed.logical_key)
            .collect();
        let pressed_modifiers = normalized(pressed.modifiers);
        let specific_first = |(command, _): &(Command, KeyboardShortcut)| {
            u8::from(command.scope() == Scope::Anywhere)
        };

        let mut exact: Vec<_> = candidates
            .iter()
            .filter(|(_, shortcut)| normalized(shortcut.modifiers) == pressed_modifiers)
            .copied()
            .collect();

        exact.sort_by_key(specific_first);

        if let Some(found) = exact.first() {
            return Some(*found);
        }

        if !is_symbol(pressed.logical_key) {
            return None;
        }
        candidates
            .into_iter()
            .filter(|(_, shortcut)| pressed_modifiers.matches_logically(shortcut.modifiers))
            .max_by_key(|(_, shortcut)| {
                let modifiers = normalized(shortcut.modifiers);
                u8::from(modifiers.shift) + u8::from(modifiers.alt)
            })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Situation {
    pub editing_sketch: bool,
    pub drawing: bool,
    pub text_focused: bool,
    pub keys_free: bool,
    pub covered: bool,
}

impl Situation {
    fn allows(&self, command: Command) -> bool {
        if self.covered && !command.works_over_home() {
            return false;
        }
        match command.scope() {
            Scope::Anywhere => true,
            Scope::Sketch => self.editing_sketch,
            Scope::OutsideSketch => !self.editing_sketch,
        }
    }

    fn accepts(&self, shortcut: &KeyboardShortcut) -> bool {
        let modifiers = normalized(shortcut.modifiers);

        if self.drawing && KEPT_WHILE_DRAWING.contains(&shortcut.logical_key) {
            return false;
        }
        if modifiers.command || modifiers.alt {
            !self.text_focused || !TEXT_EDITING_KEYS.contains(&shortcut.logical_key)
        } else if WIDGET_KEYS.contains(&shortcut.logical_key) {
            self.keys_free
        } else {
            self.keys_free || !self.text_focused
        }
    }
}

pub fn pressed_shortcut(event: &Event) -> Option<KeyboardShortcut> {
    match event {
        Event::Key {
            key,
            pressed: true,
            modifiers,
            ..
        } if !is_modifier(*key) => Some(KeyboardShortcut::new(normalized(*modifiers), *key)),
        Event::Copy => Some(KeyboardShortcut::new(Modifiers::COMMAND, Key::C)),
        Event::Cut => Some(KeyboardShortcut::new(Modifiers::COMMAND, Key::X)),
        Event::Paste(_) => Some(KeyboardShortcut::new(Modifiers::COMMAND, Key::V)),
        _ => None,
    }
}

pub fn is_pressed(input: &egui::InputState, keymap: &Keymap, command: Command) -> bool {
    let shortcuts = keymap.shortcuts(command);

    input
        .events
        .iter()
        .filter_map(pressed_shortcut)
        .any(|pressed| shortcuts.iter().any(|shortcut| same(shortcut, &pressed)))
}

pub fn pressed(ctx: &egui::Context, keymap: &Keymap, command: Command, typing: bool) -> bool {
    let shortcuts = keymap.shortcuts(command);
    let mut found = false;

    ctx.input_mut(|input| {
        input.events.retain(|event| {
            let Some(pressed) = pressed_shortcut(event) else {
                return true;
            };
            let chorded = pressed.modifiers.command || pressed.modifiers.alt;

            let typed = typing
                && (!chorded || TEXT_EDITING_KEYS.contains(&pressed.logical_key))
                && !is_function_key(pressed.logical_key);
            let matched = !typed
                && !WIDGET_KEYS.contains(&pressed.logical_key)
                && shortcuts.iter().any(|shortcut| {
                    shortcut.logical_key == pressed.logical_key
                        && normalized(shortcut.modifiers) == pressed.modifiers
                });

            found |= matched;
            !matched
        });
    });
    found
}

fn is_function_key(key: Key) -> bool {
    matches!(
        key,
        Key::F1
            | Key::F2
            | Key::F3
            | Key::F4
            | Key::F5
            | Key::F6
            | Key::F7
            | Key::F8
            | Key::F9
            | Key::F10
            | Key::F11
            | Key::F12
    )
}

pub fn dispatch(ctx: &egui::Context, keymap: &Keymap, situation: &Situation) -> Vec<Command> {
    let mut triggered = Vec::new();
    let mut taken_keys = Vec::new();

    ctx.input_mut(|input| {
        input.events.retain(|event| {
            let Some(pressed) = pressed_shortcut(event) else {
                return true;
            };
            let repeated = matches!(event, Event::Key { repeat: true, .. });
            let found = keymap
                .command_for(&pressed, situation)
                .filter(|(_, shortcut)| situation.accepts(shortcut));
            match found {
                Some((command, _)) => {
                    if !repeated || command.repeats() {
                        triggered.push(command);
                    }

                    if !pressed.modifiers.command {
                        taken_keys.push(pressed.logical_key);
                    }
                    false
                }

                None => true,
            }
        });
        input
            .events
            .retain(|event| !types_a_taken_key(event, &taken_keys));
    });
    triggered
}

fn types_a_taken_key(event: &Event, taken: &[Key]) -> bool {
    let Event::Text(text) = event else {
        return false;
    };
    taken
        .iter()
        .any(|key| text.eq_ignore_ascii_case(key.symbol_or_name()))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub command: Command,
    pub availability: Result<(), Cow<'static, str>>,
    pub pending: Option<Pending>,
    pub detail: Option<String>,
}

pub trait Reason {
    fn reason(&self) -> Cow<'static, str>;

    fn pending(&self) -> Option<Pending> {
        None
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Declined {
    words: Cow<'static, str>,
    pending: Option<Pending>,
}

impl Declined {
    pub fn of(reason: &impl Reason) -> Self {
        Self {
            words: reason.reason(),
            pending: reason.pending(),
        }
    }
}

impl Reason for Declined {
    fn reason(&self) -> Cow<'static, str> {
        self.words.clone()
    }

    fn pending(&self) -> Option<Pending> {
        self.pending
    }
}

impl Reason for &'static str {
    fn reason(&self) -> Cow<'static, str> {
        Cow::Borrowed(self)
    }
}

impl Reason for String {
    fn reason(&self) -> Cow<'static, str> {
        Cow::Owned(self.clone())
    }
}

impl Reason for Cow<'static, str> {
    fn reason(&self) -> Cow<'static, str> {
        self.clone()
    }
}

impl Offer {
    pub fn title(&self) -> String {
        match &self.detail {
            Some(detail) => self.command.title_with(detail),
            None => self.command.title(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Clipboard {
    #[default]
    Unread,
    Read(Option<String>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pasted<'a> {
    Unread,
    Text(&'a str),
    Nothing,
}

pub struct CommandFrame<'a> {
    keymap: &'a Keymap,
    triggered: Vec<Command>,
    showing_state: Vec<Command>,
    offers: Vec<Offer>,
    offered: BTreeSet<Command>,
    refused: Vec<(Command, Declined)>,
    ran: Vec<Command>,
    clipboard: Clipboard,
    paste_asked: Option<Command>,
    copied: Option<String>,
}

impl<'a> CommandFrame<'a> {
    pub fn new(keymap: &'a Keymap, triggered: Vec<Command>) -> Self {
        Self {
            keymap,
            triggered,
            showing_state: Vec::new(),
            offers: Vec::new(),
            offered: BTreeSet::new(),
            refused: Vec::new(),
            ran: Vec::new(),
            clipboard: Clipboard::Unread,
            paste_asked: None,
            copied: None,
        }
    }

    #[must_use]
    pub fn with_clipboard(mut self, clipboard: Clipboard) -> Self {
        self.clipboard = clipboard;
        self
    }

    pub fn pasted(&self) -> Pasted<'_> {
        match &self.clipboard {
            Clipboard::Unread => Pasted::Unread,
            Clipboard::Read(Some(text)) => Pasted::Text(text),
            Clipboard::Read(None) => Pasted::Nothing,
        }
    }

    pub fn ask_for_paste(&mut self, command: Command) {
        self.paste_asked = Some(command);
    }

    pub fn paste_asked(&self) -> Option<Command> {
        self.paste_asked
    }

    pub fn copy(&mut self, text: String) {
        self.copied = Some(text);
    }

    pub fn take_copied(&mut self) -> Option<String> {
        self.copied.take()
    }

    pub fn keymap(&self) -> &'a Keymap {
        self.keymap
    }

    pub fn keys(&self, command: Command) -> Option<String> {
        self.keymap.hint(command).map(str::to_owned)
    }

    pub fn with_keys(&self, command: Command, text: &str) -> String {
        match self.keys(command) {
            Some(keys) => format!("{text} ({keys})"),
            None => text.to_owned(),
        }
    }

    pub fn invoke<T, E: Reason>(&mut self, command: Command, availability: &Result<T, E>) -> bool {
        self.invoke_detailed(command, None, availability)
    }

    pub fn invoke_detailed<T, E: Reason>(
        &mut self,
        command: Command,
        detail: Option<String>,
        availability: &Result<T, E>,
    ) -> bool {
        let declined = availability.as_ref().err().map(Declined::of);

        self.invoke_declined(command, detail, declined)
    }

    fn invoke_declined(
        &mut self,
        command: Command,
        detail: Option<String>,
        declined: Option<Declined>,
    ) -> bool {
        let triggered = self.take(command);

        if triggered && let Some(declined) = &declined {
            self.refused.push((command, declined.clone()));
        }

        if !self.offered.insert(command) {
            self.offers.retain(|offer| offer.command != command);
        }

        let ready = declined.is_none();

        if triggered && ready {
            self.ran.push(command);
        }

        self.offers.push(Offer {
            command,
            availability: declined
                .as_ref()
                .map_or(Ok(()), |declined| Err(declined.reason())),
            pending: declined.as_ref().and_then(Declined::pending),
            detail,
        });
        triggered && ready
    }

    pub fn awaits(&self, command: Command) -> bool {
        self.awaited_reason(command).is_some()
    }

    pub fn queue(&mut self, command: Command) {
        if let Some(reason) = self.awaited_reason(command) {
            self.refused.push((command, reason));
        }
    }

    fn awaited_reason(&self, command: Command) -> Option<Declined> {
        let offer = self.offers.iter().find(|offer| offer.command == command)?;
        let words = offer.availability.as_ref().err()?;
        offer.pending.map(|pending| Declined {
            words: words.clone(),
            pending: Some(pending),
        })
    }

    pub fn available(&mut self, command: Command) -> bool {
        self.invoke(command, &Ok::<(), String>(()))
    }

    pub fn trigger(&mut self, command: Command) {
        self.triggered.push(command);
    }

    pub fn trigger_showing_state(&mut self, command: Command) {
        self.triggered.push(command);
        self.showing_state.push(command);
    }

    pub fn state_unseen(&self, command: Command) -> bool {
        !self.showing_state.contains(&command)
    }

    pub fn take(&mut self, command: Command) -> bool {
        let before = self.triggered.len();

        self.triggered.retain(|triggered| *triggered != command);
        self.triggered.len() != before
    }

    pub fn triggered_after_their_handler(&self) -> Vec<Command> {
        self.triggered
            .iter()
            .filter(|command| self.offered.contains(command))
            .copied()
            .collect()
    }

    pub fn offers(&self) -> &[Offer] {
        &self.offers
    }

    pub fn ran(&self) -> &[Command] {
        &self.ran
    }

    pub fn finish(self) -> (Vec<Offer>, Vec<(Command, Declined)>) {
        (self.offers, self.refused)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(key: Key, modifiers: Modifiers) -> KeyboardShortcut {
        KeyboardShortcut::new(modifiers, key)
    }

    #[test]
    fn key_hints_follow_the_keymap_as_it_changes() {
        let mut keymap = Keymap::default();
        let line = Command::FitView;

        let original = keymap.hint(line).map(str::to_owned);

        keymap.set(line, Vec::new());

        assert_eq!(keymap.hint(line), None);

        keymap.reset(line);

        assert_eq!(keymap.hint(line).map(str::to_owned), original);
    }

    #[test]
    fn a_command_triggered_after_its_handler_ran_is_reported_as_dropped() {
        let keymap = Keymap::default();
        let mut frame = CommandFrame::new(&keymap, vec![Command::Save]);

        assert!(frame.triggered_after_their_handler().is_empty());
        assert!(frame.available(Command::Save));
        assert!(frame.triggered_after_their_handler().is_empty());

        frame.trigger(Command::Save);
        frame.trigger(Command::Open);

        assert_eq!(frame.triggered_after_their_handler(), [Command::Save]);
    }

    #[test]
    fn shift_and_a_letter_is_kept_for_the_constraints() {
        let letter =
            |key: Key| key.name().len() == 1 && key.name().chars().all(char::is_alphabetic);
        let shifted_letters: Vec<Command> = Command::all()
            .filter(|command| {
                command.default_shortcuts().iter().any(|shortcut| {
                    shortcut.modifiers == Modifiers::SHIFT && letter(shortcut.logical_key)
                })
            })
            .collect();

        assert!(!shifted_letters.is_empty());
        assert!(
            shifted_letters
                .iter()
                .all(|command| matches!(command, Command::Constraint(_))),
            "{shifted_letters:?}"
        );
    }

    #[test]
    fn every_command_has_a_distinct_id_and_the_defaults_do_not_collide() {
        let commands: Vec<Command> = Command::all().collect();

        for command in &commands {
            assert_eq!(Command::from_id(command.id()), Some(*command));
        }

        let keymap = Keymap::default();

        for command in commands {
            for shortcut in keymap.shortcuts(command) {
                assert!(
                    keymap.conflicts(command, &shortcut).is_empty(),
                    "{} collides",
                    command.id()
                );
                assert_eq!(parse_stored(&stored_text(&shortcut)), Some(shortcut));
            }
        }
    }

    #[test]
    fn shortcuts_are_found_by_any_of_their_keys_in_any_order_and_case() {
        let redo = press(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT);
        let zoom_in = press(Key::Plus, Modifiers::COMMAND);

        for query in ["Ctrl+Shift+Z", "shift ctrl z", "z", "ctrl+", " SHIFT "] {
            assert!(is_named_by(&redo, query), "{query}");
        }

        for query in ["", "+", "alt+z", "s", "ctrl+y"] {
            assert!(!is_named_by(&redo, query), "{query}");
        }

        for query in ["Ctrl++", "ctrl plus", "+"] {
            assert!(is_named_by(&zoom_in, query), "{query}");
        }
    }

    #[test]
    fn plain_keys_that_widgets_ignore_work_while_a_button_has_focus() {
        let button_focused = Situation {
            keys_free: false,
            ..Situation::default()
        };
        let text_focused = Situation {
            text_focused: true,
            ..button_focused
        };
        let delete = press(Key::Delete, Modifiers::NONE);
        let space = press(Key::Space, Modifiers::NONE);

        assert!(button_focused.accepts(&delete));
        assert!(!button_focused.accepts(&space));
        assert!(!text_focused.accepts(&delete));
    }

    #[test]
    fn stored_shortcuts_read_back_and_reserved_keys_are_refused() {
        assert_eq!(
            parse_stored("Ctrl+Shift+Z"),
            Some(press(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT))
        );
        assert_eq!(parse_stored("Alt+F4"), Some(press(Key::F4, Modifiers::ALT)));
        assert_eq!(
            parse_stored("Ctrl+Plus"),
            Some(press(Key::Plus, Modifiers::COMMAND))
        );
        assert_eq!(parse_stored("Escape"), None);
        assert_eq!(parse_stored("Hyper+Q"), None);
        assert_eq!(parse_stored("Ctrl+Nothing"), None);

        let comma = press(Key::Comma, Modifiers::CTRL | Modifiers::COMMAND);

        assert_eq!(stored_text(&comma), "Ctrl+Comma");
        assert_eq!(display(&comma), "Ctrl+,");
        assert_eq!(
            display(&press(Key::Z, Modifiers::SHIFT | Modifiers::COMMAND)),
            "Ctrl+Shift+Z"
        );
    }

    #[test]
    fn binding_a_taken_shortcut_moves_it_and_reset_takes_it_back() {
        let mut keymap = Keymap::default();
        let f = press(Key::F, Modifiers::NONE);
        let line = Command::SketchTool(Tool::Line);

        assert_eq!(keymap.conflicts(line, &f), vec![Command::FitView]);

        keymap.bind(line, f);

        assert!(keymap.shortcuts(Command::FitView).is_empty());
        assert_eq!(
            keymap.shortcuts(line),
            vec![press(Key::L, Modifiers::NONE), f]
        );

        keymap.reset(Command::FitView);

        assert_eq!(keymap.shortcuts(Command::FitView), vec![f]);
        assert_eq!(keymap.shortcuts(line), vec![press(Key::L, Modifiers::NONE)]);
        assert!(keymap.is_all_default());

        let tool = Command::SketchTool(Tool::Point);
        let horizontal = Command::Constraint(ConstraintTool::Horizontal);

        assert_eq!(
            keymap.conflicts(Command::Extrude, &press(Key::H, Modifiers::SHIFT)),
            vec![horizontal]
        );
        assert!(
            keymap
                .conflicts(tool, &press(Key::P, Modifiers::COMMAND))
                .is_empty()
        );
    }

    #[test]
    fn a_loaded_override_wins_over_a_default_it_collides_with() {
        let mut settings = Settings::default();

        settings.set_texts("keys.model.loft", &["Alt+E".to_owned()]);

        let keymap = Keymap::from_settings(&settings);
        let pressed = press(Key::E, Modifiers::ALT);
        let situation = Situation {
            keys_free: true,
            ..Situation::default()
        };

        assert_eq!(
            keymap
                .command_for(&pressed, &situation)
                .map(|(command, _)| command),
            Some(Command::Loft)
        );
        assert!(
            !keymap
                .shortcuts(Command::Extrude)
                .iter()
                .any(|shortcut| same(shortcut, &pressed))
        );
    }

    #[test]
    fn only_changed_bindings_are_written_and_unknown_ones_are_kept() {
        let mut raw = Settings::default();

        raw.set_texts("keys.file.save", &["Ctrl+Nothing".to_owned()]);
        raw.set_texts("keys.future.command", &["Ctrl+K".to_owned()]);
        raw.set_texts("keys.file.open", &[]);

        let loaded = Keymap::from_settings(&raw);

        assert_eq!(
            loaded.shortcuts(Command::Save),
            Command::Save.default_shortcuts()
        );
        assert!(loaded.shortcuts(Command::Open).is_empty());

        let mut keymap = loaded.clone();

        keymap.bind(Command::Extrude, press(Key::E, Modifiers::NONE));

        let mut settings = raw.clone();

        keymap.write(&loaded, &mut settings);

        assert_eq!(
            settings.texts("keys.file.save"),
            Some(vec!["Ctrl+Nothing".to_owned()])
        );
        assert_eq!(
            settings.texts("keys.future.command"),
            Some(vec!["Ctrl+K".to_owned()])
        );
        assert_eq!(
            settings.texts("keys.model.extrude"),
            Some(vec!["Alt+E".to_owned(), "E".to_owned()])
        );

        keymap.bind(Command::Save, press(Key::F2, Modifiers::COMMAND));
        keymap.write(&loaded, &mut settings);

        assert_eq!(
            settings.texts("keys.file.save"),
            Some(vec!["Ctrl+S".to_owned(), "Ctrl+F2".to_owned()])
        );

        let rebound = keymap.clone();

        keymap.reset(Command::Save);
        keymap.write(&rebound, &mut settings);

        assert_eq!(settings.texts("keys.file.save"), None);
        assert_eq!(Keymap::from_settings(&settings), keymap);
    }

    #[test]
    fn over_home_only_file_help_and_the_palette_take_keys() {
        let keymap = Keymap::default();
        let covered = Situation {
            keys_free: true,
            covered: true,
            ..Situation::default()
        };

        let found = |pressed| {
            keymap
                .command_for(&pressed, &covered)
                .map(|(command, _)| command)
        };

        assert_eq!(found(press(Key::Delete, Modifiers::NONE)), None);
        assert_eq!(found(press(Key::Z, Modifiers::COMMAND)), None);
        assert_eq!(
            found(press(Key::O, Modifiers::COMMAND)),
            Some(Command::Open)
        );
        assert_eq!(
            found(press(Key::P, Modifiers::COMMAND | Modifiers::SHIFT)),
            Some(Command::Palette)
        );
    }

    #[test]
    fn a_model_command_and_its_sketch_twin_answer_to_the_same_keys() {
        let keymap = Keymap::default();
        let model = Situation {
            keys_free: true,
            ..Situation::default()
        };
        let sketch = Situation {
            editing_sketch: true,
            ..model
        };
        let found = |pressed: &KeyboardShortcut, situation: &Situation| {
            keymap
                .command_for(pressed, situation)
                .map(|(command, _)| command)
        };
        let twins: Vec<(Command, Command)> = Command::all()
            .filter_map(|command| Some((command, command.sketch_twin()?)))
            .collect();

        assert!(twins.contains(&(Command::Move, Command::MoveGeometry)));

        for (command, twin) in twins {
            let shared: Vec<KeyboardShortcut> = command
                .default_shortcuts()
                .into_iter()
                .filter(|shortcut| twin.default_shortcuts().contains(shortcut))
                .collect();

            assert_eq!(command.scope(), Scope::OutsideSketch, "{}", command.id());
            assert_eq!(twin.scope(), Scope::Sketch, "{}", twin.id());
            assert!(!shared.is_empty(), "{} shares no key", command.id());

            for shortcut in command.default_shortcuts() {
                assert_eq!(found(&shortcut, &model), Some(command), "{}", command.id());
            }

            for shortcut in shared {
                assert_eq!(found(&shortcut, &sketch), Some(twin), "{}", twin.id());
            }
        }

        assert_eq!(
            found(&press(Key::M, Modifiers::NONE), &model),
            Some(Command::Move)
        );
        assert_eq!(
            found(&press(Key::M, Modifiers::ALT), &sketch),
            Some(Command::MoveGeometry)
        );
    }

    #[test]
    fn a_press_finds_its_exact_binding_before_a_looser_one() {
        let keymap = Keymap::default();
        let sketch = Situation {
            editing_sketch: true,
            keys_free: true,
            ..Situation::default()
        };
        let found = |pressed, situation: &Situation| {
            keymap
                .command_for(&pressed, situation)
                .map(|(command, _)| command)
        };

        assert_eq!(
            found(press(Key::P, Modifiers::SHIFT), &sketch),
            Some(Command::Constraint(ConstraintTool::Parallel))
        );
        assert_eq!(
            found(press(Key::P, Modifiers::NONE), &sketch),
            Some(Command::SketchTool(Tool::Point))
        );
        assert_eq!(
            found(press(Key::P, Modifiers::NONE), &Situation::default()),
            Some(Command::TogglePrincipal)
        );
        assert_eq!(
            found(
                press(Key::S, Modifiers::COMMAND | Modifiers::SHIFT),
                &sketch
            ),
            Some(Command::SaveAs)
        );
        assert_eq!(
            found(press(Key::S, Modifiers::ALT), &sketch),
            Some(Command::Shell)
        );
        assert_eq!(found(press(Key::Z, Modifiers::ALT), &sketch), None);
        assert_eq!(
            found(
                press(Key::Comma, Modifiers::COMMAND | Modifiers::SHIFT),
                &sketch
            ),
            Some(Command::Preferences)
        );
        assert!(sketch.accepts(&press(Key::Delete, Modifiers::NONE)));

        let drawing = Situation {
            drawing: true,
            ..sketch
        };

        assert!(!drawing.accepts(&press(Key::Backspace, Modifiers::NONE)));

        let typing = Situation {
            text_focused: true,
            ..Situation::default()
        };

        assert!(typing.accepts(&press(Key::S, Modifiers::COMMAND)));
        assert!(typing.accepts(&press(Key::Num1, Modifiers::ALT)));

        for kept in [Key::C, Key::V, Key::Z, Key::ArrowLeft, Key::Backspace] {
            assert!(
                !typing.accepts(&press(kept, Modifiers::COMMAND)),
                "{kept:?}"
            );
        }

        assert!(!typing.accepts(&press(Key::S, Modifiers::NONE)));
    }
}
