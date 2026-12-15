use std::{
    borrow::Cow,
    f64::consts::{PI, TAU},
    mem::discriminant,
    sync::Arc,
};

use caditor_document::{
    FeatureId, FeatureKind, Outline, ProjectionSource, Transaction, TransactionBuilder, UndoMark,
};
use caditor_expression::Expression;
use caditor_geometry::{Point2, Vector2};
use caditor_sketch::{
    ArcGeometry, BSpline, CUBIC_DEGREE, Constraint, EllipseGeometry, Entity, EntityId, Faceting,
    MAX_DEGREE, MIN_DEGREE, PointTarget, Sketch, SplineKind,
};

use crate::{
    body_snap::{BodyPart, BodySnaps, BodyTarget},
    canvas::{HintList, KeyHint, Rank},
    commands::Reason,
    editing::{self, ActiveSketch, Tool},
    feature_tree::count,
    inference::{Inference, Inferences},
    model::Model,
    projecting,
    shape_modes::{
        CircleMode, LineMode, PolygonMode, RectangleMode, ShapeMode, ShapeModes, SlotMode,
        SplineMode,
    },
    shapes::{self, ArcSlot, Circular, DEGENERATE_LENGTH, MAX_SIDES, MIN_SIDES, Slot},
    size_steps::SizeSteps,
    sketch_tools,
    snap::{self, Accept, Held, Hold, Lookup, ON_THE_GRID, Pointer, Screen, Snapped, Target},
    snap_index::{EndingAt, Scope, SnapIndex},
    symmetric_drawing,
    tracking::{self, Acquired, ShownOutlines, Tracked, Tracks},
    typed_point::{Measured, Placed, Reach, SizeTarget, TypedDimension, WidthTarget},
    units::Units,
};

const ALIGN_ANGLE_DEGREES: f64 = 3.0;
const ALIGN_TOLERANCE: f64 = 6.0;
const MOST_ALIGN_PULL: f64 = 12.0;
const MIN_ALIGN_LENGTH: f64 = 12.0;
const NEARBY_LINES: usize = 6;
const MIN_REFERENCED_LENGTH: f64 = 24.0;
const NEARBY_REACH: f64 = 400.0;
const EQUAL_LENGTH_TOLERANCE: f64 = 6.0;
const EQUAL_LENGTH_WORDS: &str = "Equal length to";
const HELD_TOLERANCE: f64 = 1e-9;
const TYPED_TOLERANCE: f64 = 1e-6;
const MIN_CLOSED_SPLINE_POINTS: usize = 3;
type Keys = &'static [(&'static str, &'static str, Rank)];

const BACK_TO_SELECT: Keys = &[("Esc", "back to Select", Rank::Main)];
pub const LINE_CHAIN_PROMPT: &str = "Click to end the line, Enter or Escape to stop";
pub const TANGENT_ARC_CHAIN_PROMPT: &str = "Click where the arc ends, Enter or Escape to stop";
pub const CHAIN_ARC_PROMPT: &str = "Click where the arc ends; lines go on after it";
pub const DRAGGED_ARC_PROMPT: &str =
    "Release where the arc ends, or back on the last point for no arc";
const CLOSE_OR_STOP: &str = "Click the start to close, or the last point again to stop";
const CHAIN_KEYS: Keys = &[("", CLOSE_OR_STOP, Rank::Useful)];
const LINE_CHAIN_KEYS: Keys = &[
    ("", "Drag from the last point: a tangent arc", Rank::Extra),
    ("", CLOSE_OR_STOP, Rank::Useful),
];
const ARC_SWEEP: &str = "The arc follows your sweep around the centre, a typed end the shorter way";
const ARC_KEYS: Keys = &[("Esc", "cancel the arc", Rank::Main)];
const SWEPT_ARC_KEYS: Keys = &[
    ("", ARC_SWEEP, Rank::Useful),
    ("Esc", "cancel the arc", Rank::Main),
];
const SWEPT_SLOT_KEYS: Keys = &[
    (
        "",
        "The slot follows your sweep around the centre, a typed end the shorter way",
        Rank::Useful,
    ),
    ("Esc", "cancel the slot", Rank::Main),
];
const SWEPT_ELLIPTICAL_ARC_KEYS: Keys = &[
    ("", ARC_SWEEP, Rank::Useful),
    ("Esc", "cancel the elliptical arc", Rank::Main),
];
const CLOSED_SPLINE_KEYS: Keys = &[
    ("Enter", "close the loop", Rank::Main),
    ("Esc", "cancel", Rank::Main),
];
const OPEN_SPLINE_KEYS: Keys = &[
    ("Enter or double-click", "finish", Rank::Main),
    ("", "Click the first point to close the loop", Rank::Useful),
    ("Esc", "cancel", Rank::Main),
];
const CANCEL_CONIC: Keys = &[("Esc", "cancel the conic", Rank::Main)];
const CONIC_KEYS: Keys = &[
    (
        "",
        "Type 0.3 rho (or any expression and rho) for its shape: below 0.5 an ellipse, 0.5 a \
         parabola, above a hyperbola",
        Rank::Useful,
    ),
    ("Esc", "cancel the conic", Rank::Main),
];
const CANCEL_LINE: Keys = &[("Esc", "cancel the line", Rank::Main)];
const CANCEL_RECTANGLE: Keys = &[("Esc", "cancel the rectangle", Rank::Main)];
const CANCEL_CIRCLE: Keys = &[("Esc", "cancel the circle", Rank::Main)];
const CANCEL_SLOT: Keys = &[("Esc", "cancel the slot", Rank::Main)];
const CANCEL_POLYGON: Keys = &[("Esc", "cancel the polygon", Rank::Main)];
const CANCEL_ELLIPSE: Keys = &[("Esc", "cancel the ellipse", Rank::Main)];
const CANCEL_ELLIPTICAL_ARC: Keys = &[("Esc", "cancel the elliptical arc", Rank::Main)];
pub const HEADING_PROMPT: &str = "The direction is locked: move the pointer to set the length and \
                                  click to place the point";
const HEADING_KEYS: Keys = &[
    ("", "Type a length for an exact one", Rank::Useful),
    ("Backspace or Esc", "let go of the direction", Rank::Main),
];
const LENGTH_LOCK_KEYS: Keys = &[
    ("", "Type an angle for an exact direction", Rank::Useful),
    ("Backspace or Esc", "let go of it", Rank::Main),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ChainArcError {
    #[error("Only a chain of lines goes on as a tangent arc; choose the Line tool first")]
    NotDrawingLines,
    #[error("Draw a line first: the next segment then leaves its end as a tangent arc")]
    NothingToArcFrom,
}

impl Reason for ChainArcError {
    fn reason(&self) -> Cow<'static, str> {
        Cow::Owned(self.to_string())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum LengthLockError {
    #[error(
        "A length is held from the last point once the shape has only its first point: place \
         it, then type the length and <"
    )]
    NotHoldable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum TypeOnCurveError {
    #[error(
        "This point can only go at a point: highlight one of the sketch's points or the origin"
    )]
    OnlyAtPoints,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ReverseError {
    #[error("Place an arc's centre and start first; then its end can go either way round")]
    NoSweep,
}

impl Reason for ReverseError {
    fn reason(&self) -> Cow<'static, str> {
        Cow::Owned(self.to_string())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SidesError {
    #[error("Choose the Polygon tool first")]
    NotAPolygon,
    #[error("A polygon needs at least three sides")]
    TooFew,
    #[error("A polygon has at most 64 sides")]
    TooMany,
}

impl Reason for SidesError {
    fn reason(&self) -> Cow<'static, str> {
        Cow::Owned(self.to_string())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DrawnDegreeError {
    #[error("Choose the Spline tool's control-point way first: only it has a degree to choose")]
    NotAControlSpline,
    #[error("A spline's degree is at least {MIN_DEGREE}")]
    TooLow,
    #[error("A spline's degree is at most {MAX_DEGREE}")]
    TooHigh,
}

impl Reason for DrawnDegreeError {
    fn reason(&self) -> Cow<'static, str> {
        Cow::Owned(self.to_string())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum RhoError {
    #[error("Only a conic takes a rho; choose the Conic tool first")]
    NotAConic,
    #[error(
        "Rho must lie between 0.01 and 0.99: below 0.5 the conic is part of an ellipse, 0.5 a \
         parabola, above 0.5 a hyperbola"
    )]
    OutOfRange,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ShapeProgressError {
    #[error("Start a shape first: click where it begins")]
    NoShapeStarted,
    #[error(
        "Only a line chain, a tangent arc chain or a spline ends early; place the shape's last \
         point"
    )]
    OnlyChainsFinish,
}

impl Reason for ShapeProgressError {
    fn reason(&self) -> Cow<'static, str> {
        Cow::Owned(self.to_string())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Line,
    LineMiddle,
    Rectangle,
    RectangleSide,
    RectangleWidth,
    Circle,
    CircleDiameter,
    CircleInLine,
    ArcRadius,
    ArcSweep,
    ArcInLine,
    TangentStart,
    TangentStraight,
    SlotLength,
    SlotWidth,
    ArcSlotRadius,
    ArcSlotSweep,
    ArcSlotWidth,
    PolygonSize,
    PolygonSideMiddle,
    PolygonSide,
    EllipseAxis,
    EllipseWidth,
    EllipticalArcSweep,
    ConicEnds,
    ConicApex,
    SplinePoints,
    ClosedSplinePoints,
}

impl Refusal {
    pub fn reason(self) -> &'static str {
        match self {
            Self::Line => "A line needs its end away from its start",
            Self::LineMiddle => "A line needs its end away from its middle",
            Self::Rectangle => "A rectangle needs its corners apart in both directions",
            Self::RectangleSide => "A rectangle needs the two ends of its first side apart",
            Self::RectangleWidth => "A rectangle needs a width: click away from its first side",
            Self::Circle => "A circle needs its rim away from its centre",
            Self::CircleDiameter => "A circle needs the two ends of its diameter apart",

            Self::CircleInLine => {
                "A circle through three points needs them apart and not all on one line"
            }

            Self::ArcRadius => "An arc needs its start away from its centre",
            Self::ArcSweep => "An arc needs its end away from its start",

            Self::ArcInLine => {
                "An arc through three points needs the third point off the line through the \
                 other two"
            }

            Self::TangentStart => "A tangent arc starts at the end of a line, arc or spline",

            Self::TangentStraight => {
                "A tangent arc needs its end off the line it continues along; draw a line there \
                 instead"
            }

            Self::SlotLength => "A slot needs the centres of its two ends apart",

            Self::SlotWidth => {
                "A slot needs a width: click away from the line through the centres of its ends"
            }

            Self::ArcSlotRadius => {
                "An arc slot needs the centre of its first end away from the centre of its arc"
            }

            Self::ArcSlotSweep => "An arc slot needs the centres of its two ends apart",

            Self::ArcSlotWidth => {
                "An arc slot needs a width: click off its arc, nearer to it than the arc's \
                 centre, and keep its round ends from meeting"
            }

            Self::PolygonSize => "A polygon needs its corner away from its centre",

            Self::PolygonSideMiddle => {
                "A polygon needs the middle of its side away from its centre"
            }

            Self::PolygonSide => "A polygon needs the two ends of its side apart",
            Self::EllipseAxis => "An ellipse needs the end of its major axis away from its centre",

            Self::EllipseWidth => {
                "An ellipse needs a minor radius: click away from the line of its major axis"
            }

            Self::EllipticalArcSweep => "An elliptical arc needs its end away from its start",
            Self::ConicEnds => "A conic needs its end away from its start",

            Self::ConicApex => {
                "A conic needs its apex off the line between its ends, where the tangents at its \
                 ends meet"
            }

            Self::SplinePoints => {
                "A spline needs at least two points: place another before finishing it"
            }

            Self::ClosedSplinePoints => {
                "A closed spline needs at least three points: place more before finishing it"
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Ended {
    Drawn(Transaction),
    Stopped,
    Refused(Refusal),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    Point,
    Line(LineMode),
    Rectangle(RectangleMode),
    Circle(CircleMode),
    Arc,
    ThreePointArc,
    TangentArc,
    Slot(SlotMode),
    Polygon(PolygonMode),
    Spline(SplineMode),
    Ellipse,
    EllipticalArc,
    Conic,
}

impl Shape {
    fn drawn(mode: ShapeMode) -> Option<Self> {
        match mode {
            ShapeMode::Line(mode) => Some(Self::Line(mode)),
            ShapeMode::Rectangle(mode) => Some(Self::Rectangle(mode)),
            ShapeMode::Circle(mode) => Some(Self::Circle(mode)),
            ShapeMode::Polygon(mode) => Some(Self::Polygon(mode)),
            ShapeMode::Slot(mode) => Some(Self::Slot(mode)),
            ShapeMode::Spline(mode) => Some(Self::Spline(mode)),
            ShapeMode::Blend(_) | ShapeMode::Offset(_) => None,
        }
    }

    fn of(tool: Tool, modes: ShapeModes) -> Option<Self> {
        match tool {
            Tool::Line
            | Tool::Rectangle
            | Tool::Circle
            | Tool::Polygon
            | Tool::Slot
            | Tool::Spline => modes.of(tool).and_then(Self::drawn),
            Tool::Point => Some(Self::Point),
            Tool::Arc => Some(Self::Arc),
            Tool::ThreePointArc => Some(Self::ThreePointArc),
            Tool::TangentArc => Some(Self::TangentArc),
            Tool::Ellipse => Some(Self::Ellipse),
            Tool::EllipticalArc => Some(Self::EllipticalArc),
            Tool::Conic => Some(Self::Conic),
            Tool::Select
            | Tool::Trim
            | Tool::Extend
            | Tool::Offset
            | Tool::Mirror
            | Tool::RectangularPattern
            | Tool::CircularPattern
            | Tool::TangentCircle
            | Tool::Gear
            | Tool::Text
            | Tool::Fillet
            | Tool::Chamfer
            | Tool::Project
            | Tool::Intersect
            | Tool::Dimension
            | Tool::BlendCurve => None,
        }
    }

    fn mode(self) -> Option<ShapeMode> {
        match self {
            Self::Line(mode) => Some(ShapeMode::Line(mode)),
            Self::Rectangle(mode) => Some(ShapeMode::Rectangle(mode)),
            Self::Circle(mode) => Some(ShapeMode::Circle(mode)),
            Self::Polygon(mode) => Some(ShapeMode::Polygon(mode)),
            Self::Slot(mode) => Some(ShapeMode::Slot(mode)),
            Self::Spline(mode) => Some(ShapeMode::Spline(mode)),
            Self::Point
            | Self::Arc
            | Self::ThreePointArc
            | Self::TangentArc
            | Self::Ellipse
            | Self::EllipticalArc
            | Self::Conic => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Point => "point",
            Self::Line(_) => "line",
            Self::Rectangle(_) => "rectangle",
            Self::Circle(_) => "circle",
            Self::Arc => "arc",
            Self::ThreePointArc => "3-point arc",
            Self::TangentArc => "tangent arc",
            Self::Slot(SlotMode::Arc) => "arc slot",
            Self::Slot(SlotMode::Ends | SlotMode::Center) => "slot",
            Self::Polygon(_) => "polygon",
            Self::Spline(_) => "spline",
            Self::Ellipse => "ellipse",
            Self::EllipticalArc => "elliptical arc",
            Self::Conic => "conic",
        }
    }

    fn sweeps_from(self) -> Option<usize> {
        match self {
            Self::Arc | Self::Slot(SlotMode::Arc) => Some(2),
            Self::EllipticalArc => Some(3),
            Self::Point
            | Self::Line(_)
            | Self::Rectangle(_)
            | Self::Circle(_)
            | Self::ThreePointArc
            | Self::TangentArc
            | Self::Slot(SlotMode::Ends | SlotMode::Center)
            | Self::Polygon(_)
            | Self::Spline(_)
            | Self::Ellipse
            | Self::Conic => None,
        }
    }

    fn sizes_by_width(self, placed: usize) -> bool {
        match self {
            Self::Rectangle(RectangleMode::ThreePoints)
            | Self::Slot(SlotMode::Ends | SlotMode::Center) => placed == 2,
            Self::Slot(SlotMode::Arc) => placed == 3,
            Self::Ellipse => placed == 2,
            Self::EllipticalArc => placed >= 2,
            Self::Point
            | Self::Line(_)
            | Self::Rectangle(RectangleMode::Corners | RectangleMode::Center)
            | Self::Circle(_)
            | Self::Arc
            | Self::ThreePointArc
            | Self::TangentArc
            | Self::Polygon(_)
            | Self::Spline(_)
            | Self::Conic => false,
        }
    }

    fn starts_its_line(self) -> bool {
        matches!(
            self,
            Self::Line(LineMode::End)
                | Self::Rectangle(RectangleMode::ThreePoints)
                | Self::Polygon(PolygonMode::Side)
        )
    }

    fn sized_from_first(self) -> Option<f64> {
        match self {
            Self::Line(LineMode::Middle) | Self::Slot(SlotMode::Center) => Some(2.0),
            Self::Line(LineMode::End)
            | Self::Rectangle(RectangleMode::ThreePoints)
            | Self::Circle(CircleMode::Center | CircleMode::TwoPoints)
            | Self::Arc
            | Self::Slot(SlotMode::Ends | SlotMode::Arc)
            | Self::Polygon(_)
            | Self::Ellipse
            | Self::EllipticalArc => Some(1.0),
            Self::Point
            | Self::Rectangle(RectangleMode::Corners | RectangleMode::Center)
            | Self::Circle(CircleMode::ThreePoints)
            | Self::ThreePointArc
            | Self::TangentArc
            | Self::Spline(_)
            | Self::Conic => None,
        }
    }

    fn aligns_second_point(self) -> bool {
        match self {
            Self::Line(_)
            | Self::Rectangle(RectangleMode::ThreePoints)
            | Self::Slot(SlotMode::Ends | SlotMode::Center)
            | Self::Polygon(PolygonMode::Side) => true,
            Self::Point
            | Self::Rectangle(RectangleMode::Corners | RectangleMode::Center)
            | Self::Circle(_)
            | Self::Arc
            | Self::ThreePointArc
            | Self::TangentArc
            | Self::Slot(SlotMode::Arc)
            | Self::Polygon(PolygonMode::Corner | PolygonMode::SideMiddle)
            | Self::Spline(_)
            | Self::Ellipse
            | Self::EllipticalArc
            | Self::Conic => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FirstPoint {
    Centre,
    Corner,
    OnCircle,
}

impl FirstPoint {
    fn of(shape: Shape) -> Option<Self> {
        match shape {
            Shape::Rectangle(RectangleMode::Center)
            | Shape::Circle(CircleMode::Center)
            | Shape::Arc
            | Shape::Slot(SlotMode::Center | SlotMode::Arc)
            | Shape::Polygon(PolygonMode::Corner | PolygonMode::SideMiddle)
            | Shape::Ellipse
            | Shape::EllipticalArc => Some(Self::Centre),
            Shape::Rectangle(RectangleMode::Corners | RectangleMode::ThreePoints)
            | Shape::Polygon(PolygonMode::Side) => Some(Self::Corner),
            Shape::Circle(CircleMode::TwoPoints | CircleMode::ThreePoints) => Some(Self::OnCircle),
            Shape::Point
            | Shape::Line(_)
            | Shape::ThreePointArc
            | Shape::TangentArc
            | Shape::Slot(SlotMode::Ends)
            | Shape::Spline(_)
            | Shape::Conic => None,
        }
    }
}

fn carries_points(from: Shape, to: Shape, placed: usize) -> bool {
    match (from, to) {
        (Shape::Spline(from), Shape::Spline(to)) => {
            from.passes_its_points() == to.passes_its_points()
                || (placed == 1 && !from.closes() && !to.closes())
        }

        (Shape::ThreePointArc | Shape::Conic, Shape::ThreePointArc | Shape::Conic) => placed <= 2,

        _ => {
            placed == 1
                && FirstPoint::of(from).is_some_and(|first| FirstPoint::of(to) == Some(first))
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Arcing {
    Toggled,
    Dragged,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Tangent {
    pub(crate) curve: EntityId,
    pub(crate) direction: Vector2,
}

const SCRUB_POINTS_PER_SIDE: f64 = 24.0;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Scrub {
    from: f64,
    sides: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rho {
    value: f64,
    driven_by: Option<Expression>,
}

impl Default for Rho {
    fn default() -> Self {
        Self {
            value: DEFAULT_RHO,
            driven_by: None,
        }
    }
}

const DEFAULT_RHO: f64 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sides(usize);

impl Default for Sides {
    fn default() -> Self {
        Self(shapes::DEFAULT_SIDES)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DrawnDegree(usize);

impl Default for DrawnDegree {
    fn default() -> Self {
        Self(CUBIC_DEGREE)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Horizontal,
    Vertical,
    Parallel(EntityId),
    Perpendicular(EntityId),
    Tangent(EntityId),
}

impl Direction {
    fn words(self) -> (&'static str, Option<EntityId>) {
        match self {
            Self::Horizontal => ("Horizontal", None),
            Self::Vertical => ("Vertical", None),
            Self::Parallel(line) => ("Parallel to", Some(line)),
            Self::Perpendicular(line) => ("Perpendicular to", Some(line)),
            Self::Tangent(curve) => ("Tangent to", Some(curve)),
        }
    }

    fn reference(self) -> Option<EntityId> {
        self.words().1
    }

    fn label(self, sketch: &Sketch) -> String {
        let (words, reference) = self.words();
        with_reference(words.to_owned(), reference, sketch)
    }

    fn joined_label(self, sketch: &Sketch) -> String {
        let (words, reference) = self.words();
        with_reference(words.to_lowercase(), reference, sketch)
    }

    fn between(self, from: EntityId, to: EntityId) -> Option<Constraint> {
        match self {
            Self::Horizontal => Some(Constraint::HorizontalPoints(from, to.into())),
            Self::Vertical => Some(Constraint::VerticalPoints(from, to.into())),
            Self::Parallel(_) | Self::Perpendicular(_) | Self::Tangent(_) => None,
        }
    }

    fn along(self, sketch: &Sketch) -> Option<Vector2> {
        match self {
            Self::Horizontal => Some(Vector2::X),
            Self::Vertical => Some(Vector2::Y),
            Self::Parallel(line) => sketch.line_direction(line),
            Self::Perpendicular(line) => sketch.line_direction(line).map(Vector2::perp),
            Self::Tangent(_) => None,
        }
    }

    fn constraint(self, line: EntityId) -> Constraint {
        match self {
            Self::Horizontal => Constraint::Horizontal(line),
            Self::Vertical => Constraint::Vertical(line),
            Self::Parallel(reference) => Constraint::Parallel(line, reference),
            Self::Perpendicular(reference) => Constraint::Perpendicular(line, reference),
            Self::Tangent(curve) => Constraint::Tangent(line, curve),
        }
    }
}

fn aligned_direction(prior: Placement, last: Point2, at: Point2) -> Option<Direction> {
    if let Some(direction) = prior.snap.direction() {
        return Some(direction);
    }
    match prior.snap.target()? {
        Target::Curve(id)
            if id == EntityId::HORIZONTAL_AXIS && (at.y - last.y).abs() <= TYPED_TOLERANCE =>
        {
            Some(Direction::Horizontal)
        }

        Target::Curve(id)
            if id == EntityId::VERTICAL_AXIS && (at.x - last.x).abs() <= TYPED_TOLERANCE =>
        {
            Some(Direction::Vertical)
        }

        _ => None,
    }
}

fn capitalized(words: &str) -> String {
    let mut letters = words.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

fn with_reference(words: String, reference: Option<EntityId>, sketch: &Sketch) -> String {
    match reference {
        Some(line) => format!("{words} {}", sketch.entity_label(line)),
        None => words,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Guide {
    direction: Direction,
    along: Vector2,
}

const LEVEL_AND_UPRIGHT: [Guide; 2] = [
    Guide {
        direction: Direction::Horizontal,
        along: Vector2::X,
    },
    Guide {
        direction: Direction::Vertical,
        along: Vector2::Y,
    },
];

#[derive(Clone, Copy, Debug, PartialEq)]
struct Aligned {
    guide: Guide,
    position: Point2,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct NearbyLine {
    distance: f64,
    line: EntityId,
    along: Vector2,
    length: f64,
    continued: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Snap {
    Free,
    Grid(Option<Direction>),
    Target(Target),
    Aligned(Direction),
    AlignedOn(Target, Direction),
}

impl Snap {
    fn target(self) -> Option<Target> {
        match self {
            Self::Target(target) | Self::AlignedOn(target, _) => Some(target),
            Self::Free | Self::Grid(_) | Self::Aligned(_) => None,
        }
    }

    fn direction(self) -> Option<Direction> {
        match self {
            Self::Aligned(direction) | Self::AlignedOn(_, direction) => Some(direction),
            Self::Grid(direction) => direction,
            Self::Free | Self::Target(_) => None,
        }
    }

    fn is_marked(self) -> bool {
        matches!(self, Self::Grid(_)) || self.target().is_some()
    }

    fn involved(self) -> impl Iterator<Item = EntityId> {
        self.target().into_iter().flat_map(Target::involved)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub position: Point2,
    pub snap: Snap,
    pub tracks: Tracks,
    pub equal_to: Option<EntityId>,
}

impl Placement {
    fn at(position: Point2, snap: Snap) -> Self {
        Self {
            position,
            snap,
            tracks: Tracks::default(),
            equal_to: None,
        }
    }

    fn free(position: Point2) -> Self {
        Self::at(position, Snap::Free)
    }

    fn snapped(snapped: Snapped) -> Self {
        Self::at(snapped.position, Snap::Target(snapped.target))
    }

    fn tracked(tracked: Tracked, snap: Snap) -> Self {
        Self {
            position: tracked.position,
            snap,
            tracks: tracked.tracks,
            equal_to: None,
        }
    }

    fn sized_freely(&self) -> bool {
        matches!(self.snap, Snap::Free | Snap::Aligned(_)) && self.tracks == Tracks::default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sweep {
    center: Point2,
    start_angle: f64,
    last_angle: f64,
    turned: f64,
    reversed: bool,
}

impl Sweep {
    pub fn new(center: Point2, start: Point2) -> Self {
        let start_angle = angle_of(start - center);
        Self {
            center,
            start_angle,
            last_angle: start_angle,
            turned: 0.0,
            reversed: false,
        }
    }

    pub fn follow(&mut self, point: Point2) {
        let offset = point - self.center;

        if offset.length_squared() == 0.0 {
            return;
        }

        let angle = angle_of(offset);

        self.turned += shortest_turn(self.last_angle, angle);
        self.last_angle = angle;
    }

    pub fn aim(&mut self, point: Point2) {
        let offset = point - self.center;

        if offset.length_squared() == 0.0 {
            return;
        }

        let angle = angle_of(offset);

        self.turned = shortest_turn(self.start_angle, angle);
        self.last_angle = angle;
    }

    pub fn reverse(&mut self) {
        self.reversed = !self.reversed;
    }

    pub fn counter_clockwise(&self) -> bool {
        (self.turned >= 0.0) != self.reversed
    }

    pub fn degrees(&self) -> f64 {
        let turned = self.turned.abs();
        (if self.reversed { TAU - turned } else { turned }).to_degrees()
    }
}

fn shortest_turn(from: f64, to: f64) -> f64 {
    let turn = (to - from + PI).rem_euclid(TAU) - PI;
    if turn <= -PI { PI } else { turn }
}

fn point_target(snap: Snap) -> Option<EntityId> {
    match snap.target()? {
        Target::Point(point) => Some(point),
        Target::Pending(_)
        | Target::Curve(_)
        | Target::Extension(_)
        | Target::Midpoint(_)
        | Target::Quadrant { .. }
        | Target::AxisEnd { .. }
        | Target::Tangent(_)
        | Target::Intersection(..)
        | Target::Centre { .. }
        | Target::Centroid(_)
        | Target::Body(_)
        | Target::BodyMidway(..) => None,
    }
}

fn angle_of(direction: Vector2) -> f64 {
    direction.y.atan2(direction.x)
}

pub fn arc_ends<T>(counter_clockwise: bool, start: T, end: T) -> (T, T) {
    if counter_clockwise {
        (start, end)
    } else {
        (end, start)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Preview {
    pub curves: Vec<Vec<Point2>>,
    pub removed: Vec<Vec<Point2>>,
    pub points: Vec<Point2>,
    pub left_out: Vec<Vec<Point2>>,
    pub left_out_points: Vec<Point2>,
    pub aimed: Vec<Vec<Point2>>,
    pub aimed_points: Vec<Point2>,
    pub snap: Option<Point2>,
    pub guides: Vec<[Point2; 2]>,
    pub construction: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prompt {
    pub text: String,
    keys: Keys,
}

impl Prompt {
    pub fn hints(&self) -> HintList {
        self.keys
            .iter()
            .map(|(keys, action, rank)| {
                let hint = if keys.is_empty() {
                    KeyHint::note(*action)
                } else {
                    KeyHint::new(keys, *action)
                };
                hint.ranked(*rank)
            })
            .collect()
    }
}

#[derive(Clone, Debug, Default)]
pub struct Drawing {
    context: Option<(FeatureId, Shape)>,
    construction: bool,
    placed: Vec<Placement>,
    hover: Option<Placement>,
    sweep: Option<Sweep>,
    tangent: Option<Tangent>,
    arcing: Option<Arcing>,
    chain: Vec<ChainStep>,
    chain_start: Vec<EntityId>,
    resting: Option<Resting>,
    sides: Sides,
    degree: DrawnDegree,
    rho: Rho,
    scrub: Option<Scrub>,
    free: bool,
    grid: Option<f64>,
    round_sizes: bool,
    hold: Option<Hold>,
    inferred: Inferences,
    acquired: Acquired,
    outlines: ShownOutlines,
    extension_guide: Option<[Point2; 2]>,
    typed: Vec<TypedMark>,
    typed_hover: Option<TypedMark>,
    heading: Option<Heading>,
    pointed: Option<Pointed>,
    bodies: Arc<BodySnaps>,
    about: Option<EntityId>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Lock {
    Direction(Vector2),
    Length(f64),
}

impl Lock {
    fn heading(degrees: f64) -> Self {
        Self::Direction(Vector2::from_angle(degrees.to_radians()))
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Heading {
    from: Point2,
    held: Lock,
    dimensions: Vec<TypedDimension>,
}

impl Heading {
    fn reach(&self, toward: Point2) -> Point2 {
        match self.held {
            Lock::Direction(along) => self.from + along * (toward - self.from).dot(along).max(0.0),

            Lock::Length(length) => {
                let away = (toward - self.from).try_normalize().unwrap_or(Vector2::X);
                self.from + away * length
            }
        }
    }

    fn guide(&self, reached: Point2) -> Option<[Point2; 2]> {
        let Lock::Direction(_) = self.held else {
            return None;
        };
        let drawn = reached - self.from;
        (drawn.length() >= DEGENERATE_LENGTH).then_some([self.from, reached + drawn])
    }

    fn holds_length(&self) -> bool {
        matches!(self.held, Lock::Length(_))
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Pointed {
    hover: Option<Placement>,
    sweep: Option<Sweep>,
    heading: Option<Heading>,
}

#[derive(Clone, Debug, PartialEq)]
struct TypedMark {
    position: Point2,
    dimensions: Vec<TypedDimension>,
}

#[derive(Clone, Debug, PartialEq)]
struct Carried {
    placed: Vec<Placement>,
    tangent: Option<Tangent>,
    chain: Vec<ChainStep>,
    chain_start: Vec<EntityId>,
    typed: Vec<TypedMark>,
}

#[derive(Clone, Debug, PartialEq)]
struct Resting {
    feature: FeatureId,
    end: Placement,
    chain: Vec<ChainStep>,
    chain_start: Vec<EntityId>,
    mark: UndoMark,
}

#[derive(Clone, Debug, PartialEq)]
struct ChainStep {
    start: Placement,
    tangent: Option<Tangent>,
    label: String,
}

impl Drawing {
    pub fn is_active(&self) -> bool {
        self.context.is_some()
    }

    pub fn in_progress(&self) -> bool {
        !self.placed.is_empty()
    }

    pub fn mode(&self) -> Option<ShapeMode> {
        self.context.and_then(|(_, shape)| shape.mode())
    }

    fn current(&self) -> Option<(FeatureId, Shape)> {
        self.context.map(|(feature, shape)| match shape {
            Shape::Line(LineMode::End) if self.arcing.is_some() => (feature, Shape::TangentArc),
            shape => (feature, shape),
        })
    }

    pub fn arcs_next(&self) -> bool {
        self.arcing.is_some()
    }

    pub fn chains_lines(&self) -> bool {
        matches!(self.context, Some((_, Shape::Line(LineMode::End))))
    }

    pub fn chain_arc(&self) -> Result<(), ChainArcError> {
        if !self.chains_lines() {
            return Err(ChainArcError::NotDrawingLines);
        }
        match self.placed.as_slice() {
            _ if self.arcing.is_some() => Ok(()),
            [start] if point_target(start.snap).is_some() => Ok(()),
            _ => Err(ChainArcError::NothingToArcFrom),
        }
    }

    pub fn toggle_chain_arc(&mut self, sketch: Option<&Sketch>) -> Result<(), ChainArcError> {
        self.chain_arc()?;

        if self.arcing.is_some() {
            self.line_next();
            return Ok(());
        }
        if self.begin_arc(sketch, Arcing::Toggled) {
            Ok(())
        } else {
            Err(ChainArcError::NothingToArcFrom)
        }
    }

    pub fn arc_from_press(&mut self, sketch: Option<&Sketch>) -> bool {
        let on_last_point = self
            .hover
            .is_some_and(|hover| matches!(hover.snap, Snap::Target(Target::Pending(_))));
        on_last_point
            && self.arcing.is_none()
            && self.chain_arc().is_ok()
            && self.begin_arc(sketch, Arcing::Dragged)
    }

    fn begin_arc(&mut self, sketch: Option<&Sketch>, arcing: Arcing) -> bool {
        let tangent = sketch
            .zip(
                self.placed
                    .first()
                    .and_then(|start| point_target(start.snap)),
            )
            .and_then(|(sketch, point)| continuing(sketch, point));

        if tangent.is_some() {
            self.tangent = tangent;
            self.arcing = Some(arcing);
            self.heading = None;
            self.typed_hover = None;
        }
        tangent.is_some()
    }

    fn line_next(&mut self) {
        self.arcing = None;
        self.tangent = None;
    }

    pub fn snap_entities(&self) -> Vec<EntityId> {
        let Some(hover) = self.hover else {
            return Vec::new();
        };
        let mut shown = Vec::new();

        if let Some(target) = hover.snap.target() {
            self.outlines.show(target, &mut shown);
        }

        shown.extend(hover.snap.direction().and_then(Direction::reference));
        shown.extend(hover.equal_to);

        for anchor in hover.tracks.anchors() {
            self.outlines.show(anchor, &mut shown);
        }
        shown
    }

    pub fn sync(
        &mut self,
        active: Option<ActiveSketch>,
        modes: ShapeModes,
        sketch: Option<&Sketch>,
        model: &Model,
    ) {
        let context =
            active.and_then(|active| Some((active.feature, Shape::of(active.tool, modes)?)));

        if context != self.context {
            let carried = self.continued_in(context, sketch);
            let resting = if self.in_progress() {
                self.chain_at_rest(model)
            } else {
                self.resting.take()
            };
            let same_sketch =
                self.context.map(|(feature, _)| feature) == context.map(|(feature, _)| feature);
            let acquired = if same_sketch {
                std::mem::take(&mut self.acquired)
            } else {
                Acquired::default()
            };

            *self = Self {
                context,
                sides: self.sides,
                degree: self.degree,
                rho: self.rho.clone(),
                acquired,
                bodies: Arc::clone(&self.bodies),
                ..Self::default()
            };

            if let Some(carried) = carried {
                self.placed = carried.placed;
                self.tangent = carried.tangent;
                self.chain = carried.chain;
                self.chain_start = carried.chain_start;
                self.typed = carried.typed;
            }

            self.resting = resting.filter(|_| self.placed.is_empty());
        }

        let feature = active.map(|active| active.feature);
        let mark = model.undo_mark();

        let stale = self
            .resting
            .as_ref()
            .is_some_and(|resting| Some(resting.feature) != feature || resting.mark != mark);

        if stale || self.in_progress() {
            self.resting = None;
        }

        self.construction = active.is_some_and(|active| active.construction);

        if let Some(sketch) = sketch {
            self.acquired.retain(sketch);
        }

        let lost_anchor = sketch.is_some_and(|sketch| {
            let lost_point = self.placed.iter().any(|placement| {
                placement
                    .snap
                    .involved()
                    .any(|entity| !sketch.contains(entity))
            });
            let lost_curve = !self.placed.is_empty()
                && self
                    .tangent
                    .is_some_and(|tangent| !sketch.contains(tangent.curve));
            lost_point || lost_curve
        });

        if lost_anchor {
            self.step_back_or_cancel(sketch);
        }
    }

    fn chain_at_rest(&self, model: &Model) -> Option<Resting> {
        let (feature, _) = self.context?;
        let [end] = self.placed.as_slice() else {
            return None;
        };
        let newest = self.chain.last()?;
        (model.undo_label() == Some(newest.label.as_str())).then(|| Resting {
            feature,
            end: *end,
            chain: self.chain.clone(),
            chain_start: self.chain_start.clone(),
            mark: model.undo_mark(),
        })
    }

    fn drawing_lines(&self) -> bool {
        matches!(
            self.context,
            Some((_, Shape::Line(LineMode::End) | Shape::TangentArc))
        )
    }

    pub fn can_take_back(&self) -> Result<(), ShapeProgressError> {
        if self.resting.is_some() && self.drawing_lines() {
            Ok(())
        } else {
            self.started()
        }
    }

    pub fn resume_chain(&mut self, model: &Model) -> bool {
        let feature = self.context.map(|(feature, _)| feature);
        let resumable = self.drawing_lines() && !self.in_progress();

        let Some(resting) = self.resting.take_if(|resting| {
            resumable && Some(resting.feature) == feature && resting.mark == model.undo_mark()
        }) else {
            return false;
        };

        self.placed = vec![resting.end];
        self.chain = resting.chain;
        self.chain_start = resting.chain_start;
        true
    }

    fn continued_in(
        &self,
        context: Option<(FeatureId, Shape)>,
        sketch: Option<&Sketch>,
    ) -> Option<Carried> {
        let (feature, from) = self.context?;
        let (next_feature, to) = context?;

        if feature != next_feature {
            return None;
        }

        if let [start] = self.placed.as_slice() {
            let tangent = match (from, to) {
                (Shape::Line(LineMode::End), Shape::TangentArc) => {
                    Some(Some(continuing(sketch?, point_target(start.snap)?)?))
                }

                (Shape::TangentArc, Shape::Line(LineMode::End)) => Some(None),
                _ => None,
            };

            if let Some(tangent) = tangent {
                return Some(Carried {
                    placed: vec![*start],
                    tangent,
                    chain: self.chain.clone(),
                    chain_start: self.chain_start.clone(),
                    typed: Vec::new(),
                });
            }
        }
        carries_points(from, to, self.placed.len()).then(|| Carried {
            placed: self.placed.clone(),
            tangent: None,
            chain: Vec::new(),
            chain_start: Vec::new(),
            typed: self.typed.clone(),
        })
    }

    pub fn refuses_mode(&self, mode: ShapeMode) -> Option<String> {
        let (_, from) = self.context?;
        let to = Shape::drawn(mode)?;

        let changes_way = from != to && discriminant(&from) == discriminant(&to);
        (changes_way && self.in_progress() && !carries_points(from, to, self.placed.len())).then(
            || {
                let name = match from {
                    Shape::Polygon(_) => shapes::polygon_name(self.sides.0),
                    shape => shape.name().to_owned(),
                };
                format!("Finish or cancel the {name} first, then change how it is drawn")
            },
        )
    }

    fn step_back_or_cancel(&mut self, sketch: Option<&Sketch>) {
        let present = |entity: EntityId| sketch.is_some_and(|sketch| sketch.contains(entity));
        let arcing = self
            .context
            .is_some_and(|(_, shape)| shape == Shape::TangentArc);

        while let Some(step) = self.chain.pop() {
            let tangent = match step.tangent {
                None if arcing => sketch
                    .zip(point_target(step.start.snap))
                    .and_then(|(sketch, point)| continuing(sketch, point)),
                tangent => tangent,
            };
            let alive = step.start.snap.involved().all(present)
                && tangent.is_none_or(|tangent| present(tangent.curve))
                && (tangent.is_some() || !arcing);

            if alive {
                self.placed = vec![step.start];
                self.tangent = tangent;
                self.arcing = None;
                self.sweep = None;

                if self.chain.is_empty() {
                    self.chain_start.clear();
                }

                return;
            }
        }

        self.cancel();
    }

    fn segment_label(&self, shape: Shape) -> String {
        if self.construction {
            format!("Draw construction {}", shape.name())
        } else {
            format!("Draw {}", shape.name())
        }
    }

    pub fn use_bodies(&mut self, bodies: &Arc<BodySnaps>) {
        if !Arc::ptr_eq(&self.bodies, bodies) {
            self.bodies = Arc::clone(bodies);
            self.acquired.keep_bodies(bodies);
        }
    }

    pub fn place_freely(&mut self, free: bool) {
        self.free = free;
    }

    pub fn snap_to_grid(&mut self, spacing: Option<f64>) {
        self.grid = spacing.filter(|spacing| spacing.is_finite() && *spacing > 0.0);
    }

    pub fn round_sizes(&mut self, round: bool) {
        self.round_sizes = round;
    }

    pub fn hold_snap(&mut self, hold: Option<Hold>) {
        self.hold = hold;
    }

    pub fn infer(&mut self, inferred: Inferences) {
        self.inferred = inferred;
    }

    fn unsnapped(&self, screen: &impl Screen, pointer: Pointer) -> Placement {
        self.grid
            .and_then(|spacing| snap::nearby_grid_crossing(spacing, screen, pointer))
            .map_or(Placement::free(pointer.sketch), |crossing| {
                Placement::at(crossing, Snap::Grid(None))
            })
    }

    fn place_held(
        &self,
        shape: Shape,
        (sketch, index): (&Sketch, Option<&SnapIndex>),
        screen: &impl Screen,
        pointer: Pointer,
        hold: Hold,
    ) -> Placement {
        let pending = self.pending(shape);
        let lookup = Lookup {
            pending: &pending,
            accept: self.accept(shape),
            extended: self.acquired.lines(),
            ignored: &[],
            bodies: self.offers_bodies(shape).then_some(&*self.bodies),
            index,
            inferred: self.inferred,
        };
        let held = match snap::held(sketch, screen, pointer, lookup, hold.grid) {
            Some(Held::Target(snapped)) if snapped.target.is_point_like() => {
                Some(Held::Target(snapped))
            }

            other => {
                let grid_offset = hold
                    .grid
                    .and_then(|spacing| snap::grid_crossing(spacing, screen, pointer))
                    .map(|(offset, _)| offset);
                let pull = grid_offset.map_or(snap::HELD_POINT_PULL, |offset| {
                    snap::HELD_POINT_PULL.min(offset)
                });
                self.offers_bodies(shape)
                    .then(|| self.body_midway(screen, pointer, lookup.accept, pull))
                    .flatten()
                    .map(Held::Target)
                    .or(other)
            }
        };
        match held {
            Some(Held::Target(snapped)) => Placement::snapped(snapped),

            other => {
                if let (Shape::Circle(CircleMode::Center), &[center]) =
                    (shape, self.placed.as_slice())
                    && self.inferred.allows(Inference::Tangent)
                {
                    let grid_distance = hold
                        .grid
                        .and_then(|spacing| snap::grid_crossing(spacing, screen, pointer))
                        .map(|(offset, _)| offset);
                    let pull = grid_distance.map_or(snap::HELD_CURVE_PULL, |offset| {
                        snap::HELD_CURVE_PULL.min(offset)
                    });
                    let tangent = snap::circle_tangents_from(
                        (sketch, index),
                        screen,
                        pointer,
                        center.position,
                        pull,
                    )
                    .or_else(|| {
                        self.offers_bodies(shape)
                            .then(|| {
                                self.bodies.edge_tangent_within(
                                    screen,
                                    pointer,
                                    center.position,
                                    self.inferred,
                                    pull,
                                )
                            })
                            .flatten()
                    });

                    if let Some(snapped) = tangent {
                        return Placement::snapped(snapped);
                    }
                }
                match other {
                    Some(Held::Grid(crossing)) => {
                        Placement::at(crossing, Snap::Grid(self.level_on_grid(shape, crossing)))
                    }

                    Some(Held::Target(snapped)) => Placement::snapped(snapped),
                    None => Placement::free(pointer.sketch),
                }
            }
        }
    }

    fn body_midway(
        &self,
        screen: &impl Screen,
        pointer: Pointer,
        accept: Accept,
        tolerance: f64,
    ) -> Option<Snapped> {
        let pair = self.acquired.body_pair()?;
        self.bodies
            .midway_within(screen, pointer, pair, (accept, self.inferred), tolerance)
    }

    fn midway_guide(&self) -> Option<[Point2; 2]> {
        match self.hover?.snap.target()? {
            Target::BodyMidway(first, second) => {
                Some([self.bodies.position(first)?, self.bodies.position(second)?])
            }

            _ => None,
        }
    }

    fn offers_bodies(&self, shape: Shape) -> bool {
        !(shape == Shape::TangentArc && self.placed.is_empty())
    }

    fn level_on_grid(&self, shape: Shape, crossing: Point2) -> Option<Direction> {
        let from = self
            .levelled_from(shape)
            .or_else(|| self.aligned_from(shape))?
            .position;
        let offset = crossing - from;
        let tolerance = HELD_TOLERANCE * (1.0 + from.abs().max_element());

        let direction = if offset.length() < DEGENERATE_LENGTH {
            None
        } else if offset.y.abs() <= tolerance {
            Some(Direction::Horizontal)
        } else if offset.x.abs() <= tolerance {
            Some(Direction::Vertical)
        } else {
            None
        };
        direction.filter(|direction| self.inferred.allows_direction(*direction))
    }

    pub fn hover(
        &mut self,
        (sketch, index): (&Sketch, Option<&SnapIndex>),
        screen: &impl Screen,
        pointer: Option<Pointer>,
    ) {
        self.end_typed_preview();

        let Some((_, shape)) = self.current() else {
            self.hover = None;
            return;
        };

        if self.scrub.is_some() {
            return;
        }

        self.hover = pointer.map(|pointer| self.place(shape, (sketch, index), screen, pointer));

        let headed = self
            .active_heading()
            .zip(self.hover)
            .filter(|(heading, _)| !heading.dimensions.is_empty())
            .map(|(heading, hover)| TypedMark {
                position: hover.position,
                dimensions: heading.dimensions.clone(),
            });

        if headed.is_some() {
            self.typed_hover = headed;
        }

        self.extension_guide = self.hover.and_then(|hover| match hover.snap.target()? {
            Target::Extension(line) => snap::extension_guide(sketch, line, hover.position),
            _ => None,
        });

        match self
            .hover
            .and_then(|hover| Some((hover.snap.target()?, hover.position)))
        {
            Some((Target::Body(body), at)) => self.acquired.note_body(&self.bodies, body, at),
            Some((target, at)) => self.acquired.note((sketch, index), target, at),
            None => {}
        }

        self.outlines.keep(
            sketch,
            self.hover.into_iter().flat_map(|hover| {
                hover
                    .snap
                    .target()
                    .into_iter()
                    .chain(hover.tracks.anchors())
            }),
        );

        if self.choosing_arc_end()
            && let (Some(sweep), Some(hover)) = (&mut self.sweep, self.hover)
        {
            sweep.follow(hover.position);
        }

        self.find_tangent(shape, sketch);
    }

    fn choosing_arc_end(&self) -> bool {
        let sweeps_from = self.context.and_then(|(_, shape)| shape.sweeps_from());
        self.sweep.is_some() && sweeps_from == Some(self.placed.len())
    }

    fn find_tangent(&mut self, shape: Shape, sketch: &Sketch) {
        if shape == Shape::TangentArc && self.placed.is_empty() {
            self.tangent = point_target(self.hover.map_or(Snap::Free, |hover| hover.snap))
                .and_then(|point| continuing(sketch, point));
        }
    }

    pub fn readout(&self, unit: Units) -> Option<String> {
        let drawn = self.shape_readout(unit)?;
        Some(match self.active_heading() {
            Some(heading) if heading.holds_length() => {
                format!("{drawn}   {} locked", self.held_noun())
            }

            _ => drawn,
        })
    }

    fn shape_readout(&self, unit: Units) -> Option<String> {
        let (_, shape) = self.current()?;
        let hover = self.hover?.position;
        let length = |millimetres: f64| unit.readout_text(millimetres);

        let leg = |from: Point2| {
            let delta = hover - from;
            format!(
                "{}   {}",
                length(delta.length()),
                unit.angle_readout(delta.y.atan2(delta.x).to_degrees())
            )
        };
        let sides = self.sides.0;

        if let (Shape::Spline(mode), [.., last]) = (shape, self.placed.as_slice()) {
            let points = count(self.placed.len() + 1, "point", "points");
            let segment = leg(last.position);

            return Some(
                if mode == SplineMode::Control || self.degree.0 != CUBIC_DEGREE {
                    format!("{segment}   degree {}   {points}", self.degree.0)
                } else {
                    format!("{segment}   {points}")
                },
            );
        }

        let [first] = self.placed.as_slice() else {
            return match (shape, self.placed.as_slice()) {
                (Shape::Conic, [start, end]) => Some(format!(
                    "{}   rho {:.2}",
                    length(start.position.distance(end.position)),
                    self.rho.value
                )),

                (Shape::Slot(SlotMode::Arc), [center, start, end]) => {
                    let (first, last) = arc_ends(self.counter_clockwise(), *start, *end);

                    let arc =
                        ArcGeometry::from_points(center.position, first.position, last.position);
                    Some(format!(
                        "R {}   {}   × {}",
                        length(arc.radius),
                        unit.angle_readout(arc.sweep.to_degrees()),
                        length(2.0 * (center.position.distance(hover) - arc.radius).abs())
                    ))
                }

                (Shape::Arc | Shape::Slot(SlotMode::Arc), [center, start]) => {
                    let sweep = self.sweep?;
                    Some(format!(
                        "R {}   {}",
                        length(center.position.distance(start.position)),
                        unit.angle_readout(sweep.degrees())
                    ))
                }

                (Shape::Ellipse | Shape::EllipticalArc, [center, axis]) => {
                    let ellipse = shapes::ellipse_through(center.position, axis.position, hover)?;
                    Some(format!(
                        "R {}   r {}",
                        length(ellipse.major_radius()),
                        length(ellipse.minor_radius)
                    ))
                }

                (Shape::EllipticalArc, [center, axis, start]) => {
                    let ellipse =
                        shapes::ellipse_through(center.position, axis.position, start.position)?;
                    let sweep = self.sweep?;
                    Some(format!(
                        "R {}   r {}   {}",
                        length(ellipse.major_radius()),
                        length(ellipse.minor_radius),
                        unit.angle_readout(sweep.degrees())
                    ))
                }

                (Shape::ThreePointArc | Shape::Circle(CircleMode::ThreePoints), [a, b]) => {
                    let circle = shapes::circle_through_three(a.position, b.position, hover)?;
                    Some(format!("R {}", length(circle.radius)))
                }

                (Shape::Rectangle(RectangleMode::ThreePoints), [a, b]) => {
                    let side = b.position - a.position;
                    let across = side.try_normalize()?.perp();
                    Some(format!(
                        "{} × {}",
                        length(side.length()),
                        length(across.dot(hover - b.position).abs())
                    ))
                }

                (Shape::Slot(SlotMode::Ends), [a, b]) => {
                    let along = (b.position - a.position).try_normalize()?;
                    Some(format!(
                        "{} × Ø {}",
                        length(a.position.distance(b.position)),
                        length(2.0 * along.perp_dot(hover - a.position).abs())
                    ))
                }

                (Shape::Slot(SlotMode::Center), [center, end]) => {
                    let along = (end.position - center.position).try_normalize()?;
                    Some(format!(
                        "{} × Ø {}",
                        length(2.0 * center.position.distance(end.position)),
                        length(2.0 * along.perp_dot(hover - center.position).abs())
                    ))
                }

                _ => None,
            };
        };
        let delta = hover - first.position;
        match shape {
            Shape::Arc | Shape::Slot(SlotMode::Arc) => {
                Some(format!("R {}", length(delta.length())))
            }

            Shape::TangentArc => {
                let tangent = self.tangent?;
                let circular = shapes::tangent_from(first.position, tangent.direction, hover)?;
                let arc = circular.arc(first.position, hover);
                Some(format!(
                    "R {}   {}",
                    length(arc.radius),
                    unit.angle_readout(arc.sweep.to_degrees())
                ))
            }

            Shape::Circle(CircleMode::ThreePoints) | Shape::ThreePointArc => {
                Some(length(delta.length()))
            }

            Shape::Slot(SlotMode::Ends) => Some(length(delta.length())),
            Shape::Slot(SlotMode::Center) => Some(length(2.0 * delta.length())),

            Shape::Polygon(PolygonMode::Corner) => {
                Some(format!("R {}   {sides} sides", length(delta.length())))
            }

            Shape::Polygon(PolygonMode::SideMiddle) => {
                Some(format!("r {}   {sides} sides", length(delta.length())))
            }

            Shape::Polygon(PolygonMode::Side) => {
                Some(format!("{}   {sides} sides", length(delta.length())))
            }

            Shape::Rectangle(RectangleMode::ThreePoints) => Some(length(delta.length())),
            Shape::Line(LineMode::End) => Some(leg(first.position)),
            Shape::Line(LineMode::Middle) => Some(format!(
                "{}   {}",
                length(2.0 * delta.length()),
                unit.angle_readout(delta.y.atan2(delta.x).to_degrees())
            )),
            Shape::Rectangle(RectangleMode::Corners) => Some(format!(
                "{} × {}",
                length(delta.x.abs()),
                length(delta.y.abs())
            )),
            Shape::Rectangle(RectangleMode::Center) => Some(format!(
                "{} × {}",
                length(2.0 * delta.x.abs()),
                length(2.0 * delta.y.abs())
            )),
            Shape::Circle(CircleMode::Center) => Some(format!("R {}", length(delta.length()))),
            Shape::Circle(CircleMode::TwoPoints) => Some(format!("Ø {}", length(delta.length()))),
            Shape::Ellipse | Shape::EllipticalArc => Some(format!(
                "R {}   {}",
                length(delta.length()),
                unit.angle_readout(delta.y.atan2(delta.x).to_degrees())
            )),
            _ => None,
        }
    }

    pub fn typed_reach(&self) -> Reach {
        match (self.current(), self.placed.as_slice()) {
            (Some((_, Shape::Line(LineMode::Middle))), [_]) => Reach::BothWays,
            _ => Reach::OneWay,
        }
    }

    pub fn last_placed(&self) -> Option<Point2> {
        self.placed.last().map(|placement| placement.position)
    }

    pub fn size_target(&self) -> Option<SizeTarget> {
        let (_, shape) = self.current()?;
        match (shape, self.placed.as_slice()) {
            (Shape::Rectangle(RectangleMode::Corners), [corner]) => Some(SizeTarget {
                from: corner.position,
                share: 1.0,
            }),
            (Shape::Rectangle(RectangleMode::Center), [center]) => Some(SizeTarget {
                from: center.position,
                share: 0.5,
            }),
            _ => None,
        }
    }

    pub fn width_target(&self) -> Option<WidthTarget> {
        let (_, shape) = self.current()?;
        match (shape, self.placed.as_slice()) {
            (Shape::Rectangle(RectangleMode::ThreePoints), [first, second]) => {
                let across = (second.position - first.position).try_normalize()?.perp();
                Some(WidthTarget::Perpendicular {
                    origin: second.position,
                    across,
                    scale: 1.0,
                })
            }

            (Shape::Slot(SlotMode::Ends), [first, second]) => {
                let across = (second.position - first.position).try_normalize()?.perp();
                Some(WidthTarget::Perpendicular {
                    origin: second.position,
                    across,
                    scale: 0.5,
                })
            }

            (Shape::Slot(SlotMode::Center), [center, end]) => {
                let across = (end.position - center.position).try_normalize()?.perp();
                Some(WidthTarget::Perpendicular {
                    origin: end.position,
                    across,
                    scale: 0.5,
                })
            }

            (Shape::Slot(SlotMode::Arc), [center, start, _]) => Some(WidthTarget::Radial {
                center: center.position,
                radius: center.position.distance(start.position),
                scale: 0.5,
            }),

            (Shape::Ellipse | Shape::EllipticalArc, [center, axis]) => {
                let across = (axis.position - center.position).try_normalize()?.perp();
                Some(WidthTarget::Perpendicular {
                    origin: center.position,
                    across,
                    scale: 1.0,
                })
            }

            _ => None,
        }
    }

    pub fn pointer_position(&self) -> Option<Point2> {
        self.pointed
            .as_ref()
            .map_or(self.hover, |pointed| pointed.hover)
            .map(|hover| hover.position)
    }

    pub fn preview_typed(&mut self, sketch: &Sketch, position: Point2) {
        self.keep_pointed();
        self.type_point(sketch, position);
    }

    pub fn preview_heading(&mut self, sketch: &Sketch, degrees: f64) {
        let held = Lock::heading(degrees);

        self.preview_held(sketch, held);
    }

    pub fn preview_length(&mut self, sketch: &Sketch, length: f64) {
        if self.can_hold_length() {
            self.preview_held(sketch, Lock::Length(length));
        }
    }

    fn preview_held(&mut self, sketch: &Sketch, held: Lock) {
        let Some(toward) = self.pointer_position() else {
            return;
        };

        self.keep_pointed();
        self.heading = self.heading_from(held, Vec::new());

        if let Some(reached) = self.heading.as_ref().map(|heading| heading.reach(toward)) {
            self.type_point(sketch, reached);
        }
    }

    pub fn lock_heading(&mut self, degrees: f64, dimensions: Vec<TypedDimension>) {
        self.end_typed_preview();

        let held = Lock::heading(degrees);

        self.heading = self.heading_from(held, dimensions);
    }

    pub fn lock_length(
        &mut self,
        length: f64,
        dimensions: Vec<TypedDimension>,
    ) -> Result<(), LengthLockError> {
        if !self.can_hold_length() {
            return Err(LengthLockError::NotHoldable);
        }

        self.end_typed_preview();
        self.heading = self.heading_from(Lock::Length(length), dimensions);
        Ok(())
    }

    fn can_hold_length(&self) -> bool {
        match self.context {
            Some((_, Shape::Spline(_))) => !self.placed.is_empty(),
            Some(_) => self.placed.len() == 1,
            None => false,
        }
    }

    fn held_noun(&self) -> &'static str {
        match self.context {
            Some((
                _,
                Shape::Circle(CircleMode::Center)
                | Shape::Arc
                | Shape::Slot(SlotMode::Arc)
                | Shape::Polygon(PolygonMode::Corner | PolygonMode::SideMiddle),
            )) => "radius",
            _ => "length",
        }
    }

    pub fn has_heading(&self) -> bool {
        self.active_heading().is_some()
    }

    pub fn release_heading(&mut self) {
        self.heading = None;
        self.typed_hover = None;
    }

    fn heading_from(&self, held: Lock, dimensions: Vec<TypedDimension>) -> Option<Heading> {
        Some(Heading {
            from: self.last_placed()?,
            held,
            dimensions,
        })
    }

    fn active_heading(&self) -> Option<&Heading> {
        self.heading
            .as_ref()
            .filter(|heading| self.last_placed() == Some(heading.from))
    }

    fn keep_pointed(&mut self) {
        if self.pointed.is_none() {
            self.pointed = Some(Pointed {
                hover: self.hover,
                sweep: self.sweep,
                heading: self.heading.clone(),
            });
        }
    }

    fn end_typed_preview(&mut self) {
        if let Some(pointed) = self.pointed.take() {
            self.hover = pointed.hover;
            self.sweep = pointed.sweep;
            self.heading = pointed.heading;
        }
    }

    pub fn type_point(&mut self, sketch: &Sketch, position: Point2) {
        let Some((_, shape)) = self.current() else {
            return;
        };
        let same = |candidate: Point2| candidate.distance(position) <= TYPED_TOLERANCE;

        let pending = self
            .pending(shape)
            .into_iter()
            .find(|(_, candidate)| same(*candidate))
            .map(|(index, candidate)| (candidate, Target::Pending(index)));
        let existing = snap::points(sketch)
            .into_iter()
            .find(|candidate| same(candidate.position))
            .map(|candidate| (candidate.position, candidate.target));

        let placement = match pending.or(existing) {
            Some((position, target)) => Placement::at(position, Snap::Target(target)),
            None => Placement::free(position),
        };

        self.hover = Some(placement);
        self.extension_guide = None;

        if self.choosing_arc_end()
            && let Some(sweep) = &mut self.sweep
        {
            sweep.aim(placement.position);
        }

        self.find_tangent(shape, sketch);
    }

    pub fn type_dimensioned(&mut self, sketch: &Sketch, placed: Placed) {
        let prior = self
            .pointed
            .as_ref()
            .map_or(self.hover, |pointed| pointed.hover);
        let along_heading = self
            .active_heading()
            .filter(|heading| {
                heading.reach(placed.position).distance(placed.position) <= TYPED_TOLERANCE
            })
            .map(|heading| heading.dimensions.clone())
            .unwrap_or_default();
        let mut dimensions = placed.dimensions;

        dimensions.extend(along_heading);
        self.type_point(sketch, placed.position);

        let last = self.last_placed();

        if let Some(hover) = &mut self.hover
            && hover.snap == Snap::Free
            && let Some(last) = last
            && let Some(direction) =
                prior.and_then(|prior| aligned_direction(prior, last, hover.position))
            && let Some(along) = direction.along(sketch)
        {
            let drawn = hover.position - last;
            let length = drawn.length();

            if length >= DEGENERATE_LENGTH && along.perp_dot(drawn).abs() <= HELD_TOLERANCE * length
            {
                hover.snap = Snap::Aligned(direction);
            }
        }

        self.typed_hover = self
            .hover
            .filter(|hover| {
                matches!(hover.snap, Snap::Free | Snap::Aligned(_)) && !dimensions.is_empty()
            })
            .map(|hover| TypedMark {
                position: hover.position,
                dimensions,
            });
    }

    pub fn type_on_curve(
        &mut self,
        sketch: &Sketch,
        curve: EntityId,
    ) -> Result<(), TypeOnCurveError> {
        let Some((_, shape)) = self.current() else {
            return Err(TypeOnCurveError::OnlyAtPoints);
        };

        if self.accept(shape) != Accept::Anything {
            return Err(TypeOnCurveError::OnlyAtPoints);
        }

        let (position, target) = match sketch.entity(curve) {
            Some(Entity::Line { .. }) => {
                let (start, end) = sketch
                    .line_endpoints(curve)
                    .ok_or(TypeOnCurveError::OnlyAtPoints)?;
                (start.midpoint(end), Target::Midpoint(curve))
            }

            Some(Entity::Arc { .. }) => {
                let arc = sketch.arc(curve).ok_or(TypeOnCurveError::OnlyAtPoints)?;
                (
                    arc.point_at(arc.start_angle + arc.sweep / 2.0),
                    Target::Midpoint(curve),
                )
            }

            Some(Entity::Circle { .. }) => {
                let (center, radius) =
                    sketch.circle(curve).ok_or(TypeOnCurveError::OnlyAtPoints)?;
                (center + Vector2::X * radius, Target::Curve(curve))
            }

            Some(Entity::Spline { .. }) => {
                let spline = sketch.spline(curve).ok_or(TypeOnCurveError::OnlyAtPoints)?;
                (spline.point_at(0.5), Target::Curve(curve))
            }

            Some(Entity::Ellipse { .. } | Entity::EllipticalArc { .. }) => {
                let ellipse = sketch
                    .ellipse(curve)
                    .ok_or(TypeOnCurveError::OnlyAtPoints)?;
                (
                    ellipse.point_at(ellipse.start + ellipse.sweep / 2.0),
                    Target::Curve(curve),
                )
            }

            Some(Entity::Point(_)) | None => return Err(TypeOnCurveError::OnlyAtPoints),
        };

        let placement = Placement::at(position, Snap::Target(target));

        self.hover = Some(placement);
        self.extension_guide = None;

        if self.choosing_arc_end()
            && let Some(sweep) = &mut self.sweep
        {
            sweep.aim(placement.position);
        }

        self.find_tangent(shape, sketch);
        Ok(())
    }

    pub fn reversible(&self) -> Result<(), ReverseError> {
        self.sweep.map(|_| ()).ok_or(ReverseError::NoSweep)
    }

    pub fn reverse_arc(&mut self) {
        if let Some(sweep) = &mut self.sweep {
            sweep.reverse();
        }
    }

    pub fn more_sides(&self) -> Result<(), SidesError> {
        self.polygon_sides()?;

        if self.sides.0 >= MAX_SIDES {
            return Err(SidesError::TooMany);
        }
        Ok(())
    }

    pub fn fewer_sides(&self) -> Result<(), SidesError> {
        self.polygon_sides()?;

        if self.sides.0 <= MIN_SIDES {
            return Err(SidesError::TooFew);
        }
        Ok(())
    }

    pub fn set_sides(&mut self, count: usize) -> Result<(), SidesError> {
        self.polygon_sides()?;

        if count < MIN_SIDES {
            return Err(SidesError::TooFew);
        }

        if count > MAX_SIDES {
            return Err(SidesError::TooMany);
        }

        self.sides = Sides(count);
        Ok(())
    }

    pub fn more_degree(&self) -> Result<(), DrawnDegreeError> {
        self.control_spline()?;

        if self.degree.0 >= MAX_DEGREE {
            return Err(DrawnDegreeError::TooHigh);
        }
        Ok(())
    }

    pub fn fewer_degree(&self) -> Result<(), DrawnDegreeError> {
        self.control_spline()?;

        if self.degree.0 <= MIN_DEGREE {
            return Err(DrawnDegreeError::TooLow);
        }
        Ok(())
    }

    pub fn set_degree(&mut self, degree: usize) -> Result<(), DrawnDegreeError> {
        self.control_spline()?;

        if degree < MIN_DEGREE {
            return Err(DrawnDegreeError::TooLow);
        }

        if degree > MAX_DEGREE {
            return Err(DrawnDegreeError::TooHigh);
        }

        self.degree = DrawnDegree(degree);
        Ok(())
    }

    pub fn add_degree(&mut self, change: isize) {
        self.degree = DrawnDegree(
            self.degree
                .0
                .saturating_add_signed(change)
                .clamp(MIN_DEGREE, MAX_DEGREE),
        );
    }

    pub fn can_type_degree(&self) -> bool {
        self.control_spline().is_ok()
    }

    fn control_spline(&self) -> Result<(), DrawnDegreeError> {
        match self.context {
            Some((_, Shape::Spline(SplineMode::Control | SplineMode::ClosedControl))) => Ok(()),
            _ => Err(DrawnDegreeError::NotAControlSpline),
        }
    }

    fn degree_note(&self, mode: SplineMode) -> String {
        let degree = self.degree.0;
        match mode {
            SplineMode::Control if degree != CUBIC_DEGREE && self.placed.len() <= degree => {
                format!(" (degree {degree}, which needs {} points)", degree + 1)
            }

            SplineMode::Control if degree != CUBIC_DEGREE => format!(" (degree {degree})"),

            SplineMode::ClosedControl
                if degree != CUBIC_DEGREE
                    && self.placed.len() < SplineKind::fewest_looped_points(degree) =>
            {
                format!(
                    " (degree {degree}, which needs {} points)",
                    SplineKind::fewest_looped_points(degree)
                )
            }

            SplineMode::ClosedControl if degree != CUBIC_DEGREE => format!(" (degree {degree})"),
            SplineMode::Control
            | SplineMode::Fit
            | SplineMode::ClosedFit
            | SplineMode::ClosedControl => String::new(),
        }
    }

    fn spline_kind(&self, mode: SplineMode, closing: bool, points: usize) -> SplineKind {
        match mode {
            SplineMode::Control if !closing => SplineKind::drawn(self.degree.0, points),

            SplineMode::Control | SplineMode::ClosedControl => {
                SplineKind::drawn_loop(self.degree.0, points)
            }

            SplineMode::Fit | SplineMode::ClosedFit => mode.kind(closing),
        }
    }

    pub fn can_type_rho(&self) -> bool {
        matches!(self.context, Some((_, Shape::Conic)))
    }

    pub fn set_rho(&mut self, value: f64, typed: Expression) -> Result<(), RhoError> {
        if !self.can_type_rho() {
            return Err(RhoError::NotAConic);
        }

        if !SplineKind::rho_is_valid(value) {
            return Err(RhoError::OutOfRange);
        }

        self.rho = Rho {
            value,
            driven_by: (!typed.parameters().is_empty()).then_some(typed),
        };
        Ok(())
    }

    pub fn can_type_sides(&self) -> bool {
        self.polygon_sides().is_ok()
    }

    pub fn scrub_sides(&mut self, pointer_x: Option<f64>) {
        let scrubbing = self.in_progress() && self.polygon_sides().is_ok();
        let Some(x) = pointer_x.filter(|_| scrubbing) else {
            self.scrub = None;
            return;
        };
        let scrub = *self.scrub.get_or_insert(Scrub {
            from: x,
            sides: self.sides.0,
        });
        let reach = MAX_SIDES as f64;

        let steps = ((x - scrub.from) / SCRUB_POINTS_PER_SIDE)
            .round()
            .clamp(-reach, reach);

        self.sides = Sides(
            scrub
                .sides
                .saturating_add_signed(steps as isize)
                .clamp(MIN_SIDES, MAX_SIDES),
        );
    }

    pub fn is_scrubbing(&self) -> bool {
        self.scrub.is_some()
    }

    pub fn add_sides(&mut self, change: isize) {
        self.sides = Sides(
            self.sides
                .0
                .saturating_add_signed(change)
                .clamp(MIN_SIDES, MAX_SIDES),
        );
    }

    fn polygon_sides(&self) -> Result<(), SidesError> {
        match self.context {
            Some((_, Shape::Polygon(_))) => Ok(()),
            _ => Err(SidesError::NotAPolygon),
        }
    }

    pub fn leave(&mut self) {
        self.end_typed_preview();
        self.hover = None;
        self.outlines.keep_none();
    }

    pub fn cancel(&mut self) {
        self.pointed = None;
        self.heading = None;
        self.placed.clear();
        self.typed.clear();
        self.typed_hover = None;
        self.sweep = None;
        self.tangent = None;
        self.arcing = None;
        self.scrub = None;
        self.chain.clear();
        self.chain_start.clear();
    }

    pub fn remove_last(&mut self, undo_label: Option<&str>) -> bool {
        let undoes_segment = self.placed.len() == 1
            && self
                .chain
                .last()
                .is_some_and(|step| undo_label == Some(step.label.as_str()));

        if undoes_segment {
            return true;
        }

        self.pointed = None;
        self.heading = None;
        self.placed.pop();

        let sweeps_from = self.context.and_then(|(_, shape)| shape.sweeps_from());

        if sweeps_from.is_none_or(|from| self.placed.len() < from) {
            self.sweep = None;
        }

        if self.placed.is_empty() {
            self.tangent = None;
            self.arcing = None;
            self.chain.clear();
            self.chain_start.clear();
        }
        false
    }

    pub fn draw_about(&mut self, line: Option<EntityId>) {
        self.about = line;
    }

    fn symmetric(&self, model: &Model, feature: FeatureId, drawn: Transaction) -> Transaction {
        match self.about {
            Some(line) => symmetric_drawing::mirrored(model, feature, drawn, line),
            None => drawn,
        }
    }

    pub fn click(&mut self, model: &Model) -> Result<Option<Transaction>, Refusal> {
        self.pointed = None;

        let feature = self.context.map(|(feature, _)| feature);
        let chain_before = self.chain.len();
        let clicked = self.placed_by_click(model);

        if clicked.is_ok() {
            self.heading = None;
        }

        let arc_ended = matches!(clicked, Ok(Some(_))) || self.arcing == Some(Arcing::Dragged);

        if self.arcing.is_some() && arc_ended {
            self.line_next();
        }

        let pushed = self.chain.len() > chain_before;
        clicked.map(|drawn| {
            drawn.zip(feature).map(|(drawn, feature)| {
                let transaction = self.symmetric(model, feature, drawn);

                if pushed && let Some(step) = self.chain.last_mut() {
                    step.label = transaction.label().to_owned();
                }
                transaction
            })
        })
    }

    fn placed_by_click(&mut self, model: &Model) -> Result<Option<Transaction>, Refusal> {
        let (Some((feature, shape)), Some(placement)) = (self.current(), self.hover) else {
            return Ok(None);
        };

        if let Snap::Target(Target::Pending(_)) = placement.snap
            && self.arcing == Some(Arcing::Dragged)
        {
            self.line_next();
            return Ok(None);
        }

        if let Snap::Target(Target::Pending(index)) = placement.snap {
            return Ok(match shape {
                Shape::Spline(_) => self.finish_spline(model, self.closes_at(index))?,

                Shape::Point
                | Shape::Line(_)
                | Shape::Rectangle(_)
                | Shape::Circle(_)
                | Shape::Arc
                | Shape::ThreePointArc
                | Shape::TangentArc
                | Shape::Slot(_)
                | Shape::Polygon(_)
                | Shape::Ellipse
                | Shape::EllipticalArc
                | Shape::Conic => {
                    self.cancel();
                    None
                }
            });
        }
        self.drawn(model, feature, shape, placement)
    }

    fn drawn(
        &mut self,
        model: &Model,
        feature: FeatureId,
        shape: Shape,
        placement: Placement,
    ) -> Result<Option<Transaction>, Refusal> {
        if let Some(mark) = self
            .typed_hover
            .take()
            .filter(|mark| mark.position == placement.position)
        {
            self.typed.push(mark);
        }

        let placed = &self.placed;

        self.typed.retain(|mark| {
            mark.position == placement.position
                || placed.iter().any(|placed| placed.position == mark.position)
        });

        let bodies = &self.bodies;
        let draft =
            |name: &str| Draft::new(model, feature, name, self.construction, Arc::clone(bodies));
        let apart = |from: Placement, refusal: Refusal| {
            if from.position.distance(placement.position) < DEGENERATE_LENGTH {
                Err(refusal)
            } else {
                Ok(())
            }
        };
        let finished = match (shape, self.placed.as_slice()) {
            (Shape::Conic, &[start]) => {
                apart(start, Refusal::ConicEnds)?;
                self.placed.push(placement);
                return Ok(None);
            }

            (Shape::Conic, &[start, end]) => {
                let chord = end.position - start.position;
                let off = chord.perp_dot(placement.position - start.position);

                if off.abs() <= DEGENERATE_LENGTH * chord.length().max(1.0) {
                    return Err(Refusal::ConicApex);
                }

                let rho = self.rho.clone();
                draft(shape.name()).map(|mut draft| {
                    draft.conic([start, placement, end], rho);
                    draft
                })
            }

            (Shape::Point, _) => draft(shape.name()).map(|mut draft| {
                draft.point(placement);
                draft
            }),

            (Shape::Line(LineMode::End), &[start]) => {
                apart(start, Refusal::Line)?;

                let Some(mut draft) = draft(shape.name()) else {
                    return Ok(None);
                };
                let DrawnCurve {
                    start: first, end, ..
                } = draft.line(start, placement);

                if self.chain_start.is_empty() {
                    self.chain_start.push(first);
                    self.chain_start.extend(point_target(start.snap));
                }

                let closed = point_target(placement.snap)
                    .is_some_and(|target| self.chain_start.contains(&target));

                if closed {
                    self.cancel();
                } else {
                    self.chain.push(ChainStep {
                        start,
                        tangent: self.tangent,
                        label: self.segment_label(shape),
                    });
                    self.placed = vec![Placement::at(
                        placement.position,
                        Snap::Target(Target::Point(end)),
                    )];
                }

                return Ok(Some(draft.finish(&std::mem::take(&mut self.typed))));
            }

            (Shape::Line(LineMode::Middle), &[middle]) => {
                apart(middle, Refusal::LineMiddle)?;
                draft(shape.name()).map(|mut draft| {
                    draft.line_from_middle(middle, placement);
                    draft
                })
            }

            (Shape::Rectangle(RectangleMode::Corners), &[corner]) => {
                if (placement.position - corner.position).abs().min_element() < DEGENERATE_LENGTH {
                    return Err(Refusal::Rectangle);
                }
                draft(shape.name()).map(|mut draft| {
                    draft.rectangle(corner, placement);
                    draft
                })
            }

            (Shape::Rectangle(RectangleMode::Center), &[center]) => {
                if (placement.position - center.position).abs().min_element() < DEGENERATE_LENGTH {
                    return Err(Refusal::Rectangle);
                }
                draft(shape.name()).map(|mut draft| {
                    draft.centered_rectangle(center, placement);
                    draft
                })
            }

            (Shape::Rectangle(RectangleMode::ThreePoints), &[first]) => {
                apart(first, Refusal::RectangleSide)?;
                self.placed.push(placement);
                return Ok(None);
            }

            (Shape::Rectangle(RectangleMode::ThreePoints), &[first, second]) => {
                let corners =
                    shapes::rectangle_on_side(first.position, second.position, placement.position)
                        .ok_or(Refusal::RectangleWidth)?;
                draft(shape.name()).map(|mut draft| {
                    draft.rectangle_on_side(first, second, corners, placement.position);
                    draft
                })
            }

            (Shape::Circle(CircleMode::Center), &[center]) => {
                apart(center, Refusal::Circle)?;
                draft(shape.name()).map(|mut draft| {
                    draft.circle(center, placement);
                    draft
                })
            }

            (Shape::Circle(CircleMode::TwoPoints), &[first]) => {
                let circle = shapes::circle_on_diameter(first.position, placement.position)
                    .ok_or(Refusal::CircleDiameter)?;
                draft(shape.name()).map(|mut draft| {
                    draft.circle_on_diameter(first, placement, circle);
                    draft
                })
            }

            (Shape::Circle(CircleMode::ThreePoints), &[first]) => {
                apart(first, Refusal::CircleInLine)?;
                self.placed.push(placement);
                return Ok(None);
            }

            (Shape::Circle(CircleMode::ThreePoints), &[first, second]) => {
                let circle = shapes::circle_through_three(
                    first.position,
                    second.position,
                    placement.position,
                )
                .ok_or(Refusal::CircleInLine)?;
                draft(shape.name()).map(|mut draft| {
                    draft.circle_through(circle, &[first, second, placement]);
                    draft
                })
            }

            (Shape::Arc, &[center]) => {
                apart(center, Refusal::ArcRadius)?;
                self.sweep = Some(Sweep::new(center.position, placement.position));
                self.placed.push(placement);
                return Ok(None);
            }

            (Shape::Arc, &[center, start]) => {
                let end = landing_on_arc(center, start, placement).ok_or(Refusal::ArcSweep)?;
                let counter_clockwise = self.counter_clockwise();
                draft(shape.name()).map(|mut draft| {
                    draft.arc(center, start, end, counter_clockwise);
                    draft
                })
            }

            (Shape::ThreePointArc, &[start]) => {
                apart(start, Refusal::ArcSweep)?;
                self.placed.push(placement);
                return Ok(None);
            }

            (Shape::ThreePointArc, &[start, end]) => {
                let circular =
                    shapes::through_three(start.position, end.position, placement.position)
                        .ok_or(Refusal::ArcInLine)?;
                draft(shape.name()).map(|mut draft| {
                    draft.three_point_arc(start, end, placement, circular);
                    draft
                })
            }

            (Shape::TangentArc, &[]) => {
                if self.tangent.is_none() {
                    return Err(Refusal::TangentStart);
                }

                self.placed.push(placement);
                return Ok(None);
            }

            (Shape::TangentArc, &[start]) => {
                apart(start, Refusal::ArcSweep)?;

                let tangent = self.tangent.ok_or(Refusal::TangentStart)?;
                let circular =
                    shapes::tangent_from(start.position, tangent.direction, placement.position)
                        .ok_or(Refusal::TangentStraight)?;
                let Some(mut draft) = draft(shape.name()) else {
                    return Ok(None);
                };

                let drawn = draft.tangent_arc(start, placement, tangent.curve, circular);

                if self.chain_start.is_empty() {
                    self.chain_start.push(drawn.start);
                    self.chain_start.extend(point_target(start.snap));
                }

                let closed = point_target(placement.snap)
                    .is_some_and(|target| self.chain_start.contains(&target));

                match shapes::leaving(circular, placement.position) {
                    Some(direction) if !closed => {
                        self.chain.push(ChainStep {
                            start,
                            tangent: Some(tangent),
                            label: self.segment_label(shape),
                        });
                        self.placed = vec![Placement::at(
                            placement.position,
                            Snap::Target(Target::Point(drawn.end)),
                        )];
                        self.tangent = Some(Tangent {
                            curve: drawn.curve,
                            direction,
                        });
                    }

                    Some(_) | None => self.cancel(),
                }

                return Ok(Some(draft.finish(&std::mem::take(&mut self.typed))));
            }

            (Shape::Slot(SlotMode::Ends), &[first]) => {
                apart(first, Refusal::SlotLength)?;
                self.placed.push(placement);
                return Ok(None);
            }

            (Shape::Slot(SlotMode::Ends), &[first, second]) => {
                let slot = Slot::new(first.position, second.position, placement.position)
                    .ok_or(Refusal::SlotWidth)?;
                draft(shape.name()).map(|mut draft| {
                    draft.slot(first, second, &slot, placement.position);
                    draft
                })
            }

            (Shape::Slot(SlotMode::Center), &[center]) => {
                apart(center, Refusal::SlotLength)?;
                self.placed.push(placement);
                return Ok(None);
            }

            (Shape::Slot(SlotMode::Center), &[center, end]) => {
                let mirrored = shapes::mirrored(end.position, center.position);
                let slot = Slot::new(mirrored, end.position, placement.position)
                    .ok_or(Refusal::SlotWidth)?;
                draft(shape.name()).map(|mut draft| {
                    draft.centered_slot(center, end, &slot, placement.position);
                    draft
                })
            }

            (Shape::Slot(SlotMode::Arc), &[center]) => {
                apart(center, Refusal::ArcSlotRadius)?;
                self.sweep = Some(Sweep::new(center.position, placement.position));
                self.placed.push(placement);
                return Ok(None);
            }

            (Shape::Slot(SlotMode::Arc), &[center, start]) => {
                let end = landing_on_arc(center, start, placement).ok_or(Refusal::ArcSlotSweep)?;

                self.placed.push(end);
                return Ok(None);
            }

            (Shape::Slot(SlotMode::Arc), &[center, start, end]) => {
                let (first, last) = arc_ends(self.counter_clockwise(), start, end);

                let slot = ArcSlot::new(
                    center.position,
                    [first.position, last.position],
                    placement.position,
                )
                .ok_or(Refusal::ArcSlotWidth)?;
                draft(shape.name()).map(|mut draft| {
                    draft.arc_slot(center, [first, last], &slot, placement.position);
                    draft
                })
            }

            (Shape::Ellipse | Shape::EllipticalArc, &[center]) => {
                apart(center, Refusal::EllipseAxis)?;
                self.placed.push(placement);
                return Ok(None);
            }

            (Shape::Ellipse, &[center, axis]) => {
                let ellipse =
                    shapes::ellipse_through(center.position, axis.position, placement.position)
                        .ok_or(Refusal::EllipseWidth)?;
                draft(shape.name()).map(|mut draft| {
                    draft.ellipse(center, axis, ellipse.minor_radius, placement.position);
                    draft
                })
            }

            (Shape::EllipticalArc, &[center, axis]) => {
                let ellipse =
                    shapes::ellipse_through(center.position, axis.position, placement.position)
                        .ok_or(Refusal::EllipseWidth)?;
                let start = shapes::toward_on_ellipse(&ellipse, placement.position)
                    .ok_or(Refusal::EllipseWidth)?;

                self.sweep = Some(Sweep::new(center.position, start));
                self.placed.push(placement);
                return Ok(None);
            }

            (Shape::EllipticalArc, &[center, axis, width]) => {
                let ellipse =
                    shapes::ellipse_through(center.position, axis.position, width.position)
                        .ok_or(Refusal::EllipseWidth)?;
                let start = shapes::toward_on_ellipse(&ellipse, width.position)
                    .ok_or(Refusal::EllipseWidth)?;

                let end = shapes::toward_on_ellipse(&ellipse, placement.position)
                    .filter(|end| end.distance(start) >= DEGENERATE_LENGTH)
                    .ok_or(Refusal::EllipticalArcSweep)?;
                let counter_clockwise = self.counter_clockwise();
                draft(shape.name()).map(|mut draft| {
                    let (first, last) = arc_ends(counter_clockwise, start, end);

                    draft.elliptical_arc(
                        center,
                        axis,
                        ellipse.minor_radius,
                        width.position,
                        [first, last],
                    );
                    draft
                })
            }

            (Shape::Polygon(PolygonMode::Corner), &[center]) => {
                apart(center, Refusal::PolygonSize)?;

                let corners =
                    shapes::polygon_corners(center.position, placement.position, self.sides.0);
                self.polygon_draft(model, feature).map(|mut draft| {
                    draft.polygon(center, &placed_first(&corners, &[placement]));
                    draft
                })
            }

            (Shape::Polygon(PolygonMode::SideMiddle), &[center]) => {
                apart(center, Refusal::PolygonSideMiddle)?;

                let corners = shapes::polygon_around_side_middle(
                    center.position,
                    placement.position,
                    self.sides.0,
                );
                self.polygon_draft(model, feature).map(|mut draft| {
                    draft.polygon_around_side_middle(center, placement, &corners);
                    draft
                })
            }

            (Shape::Polygon(PolygonMode::Side), &[first]) => {
                let (center, corners) =
                    shapes::polygon_on_side(first.position, placement.position, self.sides.0)
                        .ok_or(Refusal::PolygonSide)?;
                self.polygon_draft(model, feature).map(|mut draft| {
                    draft.polygon_on_side(first, placement, center, &corners);
                    draft
                })
            }

            (
                Shape::Line(_)
                | Shape::Rectangle(_)
                | Shape::Circle(_)
                | Shape::Arc
                | Shape::ThreePointArc
                | Shape::TangentArc
                | Shape::Slot(_)
                | Shape::Polygon(_)
                | Shape::Spline(_)
                | Shape::Ellipse
                | Shape::EllipticalArc
                | Shape::Conic,
                _,
            ) => {
                self.placed.push(placement);
                return Ok(None);
            }
        };

        let typed = std::mem::take(&mut self.typed);

        if shape != Shape::Point {
            self.cancel();
        }
        Ok(finished.map(|draft| draft.finish(&typed)))
    }

    fn counter_clockwise(&self) -> bool {
        self.sweep.is_none_or(|sweep| sweep.counter_clockwise())
    }

    fn polygon_draft<'a>(&self, model: &'a Model, feature: FeatureId) -> Option<Draft<'a>> {
        Draft::new(
            model,
            feature,
            &shapes::polygon_name(self.sides.0),
            self.construction,
            Arc::clone(&self.bodies),
        )
    }

    pub fn started(&self) -> Result<(), ShapeProgressError> {
        if self.in_progress() {
            Ok(())
        } else {
            Err(ShapeProgressError::NoShapeStarted)
        }
    }

    pub fn finishable(&self) -> Result<(), ShapeProgressError> {
        self.started()?;
        match self.context.map(|(_, shape)| shape) {
            Some(Shape::Line(LineMode::End) | Shape::TangentArc | Shape::Spline(_)) => Ok(()),
            _ => Err(ShapeProgressError::OnlyChainsFinish),
        }
    }

    pub fn finish(&mut self, model: &Model) -> Option<Ended> {
        let (feature, shape) = self.context?;

        if !self.in_progress() {
            return None;
        }
        match shape {
            Shape::Line(LineMode::End) | Shape::TangentArc => {
                self.cancel();
                Some(Ended::Stopped)
            }

            Shape::Spline(_) => match self.finish_spline(model, false) {
                Ok(drawn) => drawn.map(|drawn| Ended::Drawn(self.symmetric(model, feature, drawn))),
                Err(refusal) => Some(Ended::Refused(refusal)),
            },
            Shape::Point
            | Shape::Line(LineMode::Middle)
            | Shape::Rectangle(_)
            | Shape::Circle(_)
            | Shape::Arc
            | Shape::ThreePointArc
            | Shape::Slot(_)
            | Shape::Polygon(_)
            | Shape::Ellipse
            | Shape::EllipticalArc
            | Shape::Conic => None,
        }
    }

    fn closes_at(&self, pending: usize) -> bool {
        pending == 0 && self.placed.len() >= MIN_CLOSED_SPLINE_POINTS
    }

    fn finish_spline(
        &mut self,
        model: &Model,
        closing: bool,
    ) -> Result<Option<Transaction>, Refusal> {
        let Some((feature, shape @ Shape::Spline(mode))) = self.context else {
            return Ok(None);
        };
        let kind = self.spline_kind(mode, closing, self.placed.len());

        if self.placed.len() < kind.fewest_points() {
            return Err(if kind.is_closed() {
                Refusal::ClosedSplinePoints
            } else {
                Refusal::SplinePoints
            });
        }

        let placed = std::mem::take(&mut self.placed);
        let Some(mut draft) = Draft::new(
            model,
            feature,
            shape.name(),
            self.construction,
            Arc::clone(&self.bodies),
        ) else {
            return Ok(None);
        };

        draft.spline(&placed, kind);
        Ok(Some(draft.finish(&std::mem::take(&mut self.typed))))
    }

    pub fn preview(&self, faceting: Faceting) -> Preview {
        let Some((_, shape)) = self.current() else {
            return Preview::default();
        };
        let hover = self.hover.map(|hover| hover.position);
        let placed: Vec<Point2> = self
            .placed
            .iter()
            .map(|placement| placement.position)
            .collect();
        let mut preview = Preview {
            points: placed.iter().copied().chain(hover).collect(),
            snap: self
                .hover
                .filter(|hover| hover.snap.is_marked())
                .map(|hover| hover.position),
            guides: self
                .hover
                .into_iter()
                .flat_map(|hover| hover.tracks.guides(hover.position))
                .chain(self.extension_guide)
                .chain(self.midway_guide())
                .chain(
                    self.active_heading()
                        .zip(hover)
                        .and_then(|(heading, reached)| heading.guide(reached)),
                )
                .collect(),
            construction: self.construction,
            ..Preview::default()
        };
        let Some(cursor) = hover else {
            return preview;
        };
        let closed = |mut corners: Vec<Point2>| {
            corners.extend(corners.first().copied());
            corners
        };

        match (shape, placed.as_slice()) {
            (Shape::Line(LineMode::End), &[start]) => preview.curves.push(vec![start, cursor]),

            (Shape::Line(LineMode::Middle), &[middle]) => {
                let mirrored = shapes::mirrored(cursor, middle);

                preview.curves.push(vec![mirrored, cursor]);
                preview.points = vec![mirrored, middle, cursor];
            }

            (Shape::Rectangle(RectangleMode::Corners), &[corner]) => {
                preview
                    .curves
                    .push(closed(rectangle_corners(corner, cursor).to_vec()));
            }

            (Shape::Rectangle(RectangleMode::Center), &[center]) => {
                let opposite = shapes::mirrored(cursor, center);

                preview
                    .curves
                    .push(closed(rectangle_corners(cursor, opposite).to_vec()));
            }

            (Shape::Rectangle(RectangleMode::ThreePoints), &[first, second]) => {
                preview
                    .curves
                    .push(match shapes::rectangle_on_side(first, second, cursor) {
                        Some(corners) => closed(corners.to_vec()),
                        None => vec![first, second],
                    });
            }

            (Shape::Circle(CircleMode::Center), &[center]) => preview
                .curves
                .push(ArcGeometry::full_circle(center, center.distance(cursor)).faceted(faceting)),

            (Shape::Circle(CircleMode::TwoPoints), &[first]) => {
                preview
                    .curves
                    .push(match shapes::circle_on_diameter(first, cursor) {
                        Some(circle) => circle.faceted(faceting),
                        None => vec![first, cursor],
                    });
            }

            (Shape::Circle(CircleMode::ThreePoints), &[first, second]) => {
                preview
                    .curves
                    .push(match shapes::circle_through_three(first, second, cursor) {
                        Some(circle) => circle.faceted(faceting),
                        None => vec![first, second],
                    });
            }

            (Shape::Arc | Shape::Slot(SlotMode::Arc), &[center]) => {
                preview.curves.push(vec![center, cursor]);
            }

            (Shape::Arc | Shape::Slot(SlotMode::Arc), &[center, start]) => {
                if let Some(end) = arc_end(center, start, cursor) {
                    preview
                        .curves
                        .push(self.arc_polyline(center, start, end, faceting));
                    preview.points = vec![center, start, end];
                }
            }

            (Shape::Slot(SlotMode::Arc), &[center, start, end]) => {
                let (first, last) = arc_ends(self.counter_clockwise(), start, end);

                preview
                    .curves
                    .push(match ArcSlot::new(center, [first, last], cursor) {
                        Some(slot) => slot.outline(faceting),
                        None => self.arc_polyline(center, start, end, faceting),
                    });
                preview.points = vec![center, start, end];
            }

            (
                Shape::ThreePointArc
                | Shape::Slot(SlotMode::Ends)
                | Shape::Rectangle(RectangleMode::ThreePoints)
                | Shape::Circle(CircleMode::ThreePoints),
                &[start],
            ) => {
                preview.curves.push(vec![start, cursor]);
            }

            (Shape::Slot(SlotMode::Center), &[center]) => {
                preview
                    .curves
                    .push(vec![shapes::mirrored(cursor, center), cursor]);
            }

            (Shape::ThreePointArc, &[start, end]) => {
                preview
                    .curves
                    .push(match shapes::through_three(start, end, cursor) {
                        Some(circular) => circular.arc(start, end).faceted(faceting),
                        None => vec![start, end],
                    });
            }

            (Shape::TangentArc, &[start]) => {
                let circular = self
                    .tangent
                    .and_then(|tangent| shapes::tangent_from(start, tangent.direction, cursor));

                preview.curves.push(match circular {
                    Some(circular) => circular.arc(start, cursor).faceted(faceting),
                    None => vec![start, cursor],
                });
            }

            (Shape::Slot(SlotMode::Ends), &[first, second]) => {
                preview.curves.push(match Slot::new(first, second, cursor) {
                    Some(slot) => slot.outline(faceting),
                    None => vec![first, second],
                });
                preview.points = vec![first, second];
            }

            (Shape::Slot(SlotMode::Center), &[center, end]) => {
                let mirrored = shapes::mirrored(end, center);

                preview.curves.push(match Slot::new(mirrored, end, cursor) {
                    Some(slot) => slot.outline(faceting),
                    None => vec![mirrored, end],
                });
                preview.points = vec![mirrored, center, end];
            }

            (Shape::Polygon(PolygonMode::Corner), &[center]) => {
                preview.curves.push(closed(shapes::polygon_corners(
                    center,
                    cursor,
                    self.sides.0,
                )));
            }

            (Shape::Polygon(PolygonMode::SideMiddle), &[center]) => {
                preview
                    .curves
                    .push(closed(shapes::polygon_around_side_middle(
                        center,
                        cursor,
                        self.sides.0,
                    )));
            }

            (Shape::Polygon(PolygonMode::Side), &[first]) => {
                preview
                    .curves
                    .push(match shapes::polygon_on_side(first, cursor, self.sides.0) {
                        Some((_, corners)) => closed(corners),
                        None => vec![first, cursor],
                    });
            }

            (Shape::Conic, &[start]) => {
                preview.curves.push(vec![start, cursor]);
            }

            (Shape::Conic, &[start, end]) => {
                match BSpline::conic(start, cursor, end, self.rho.value) {
                    Some(conic) => preview.curves.push(conic.faceted(faceting)),
                    None => preview.curves.push(vec![start, end]),
                }
            }

            (Shape::Ellipse | Shape::EllipticalArc, &[center]) => {
                preview.curves.push(vec![center, cursor]);
            }

            (Shape::Ellipse | Shape::EllipticalArc, &[center, axis]) => {
                if let Some(ellipse) = shapes::ellipse_through(center, axis, cursor) {
                    preview.curves.push(ellipse.faceted(faceting));
                    preview.points = vec![center, axis];

                    if shape == Shape::EllipticalArc {
                        preview
                            .points
                            .extend(shapes::toward_on_ellipse(&ellipse, cursor));
                    }
                } else {
                    preview.curves.push(vec![center, axis]);
                }
            }

            (Shape::EllipticalArc, &[center, axis, width]) => {
                let ends = shapes::ellipse_through(center, axis, width).and_then(|ellipse| {
                    let start = shapes::toward_on_ellipse(&ellipse, width)?;
                    let end = shapes::toward_on_ellipse(&ellipse, cursor)?;
                    Some((ellipse, start, end))
                });

                if let Some((ellipse, start, end)) = ends {
                    let (first, last) = arc_ends(self.counter_clockwise(), start, end);

                    let arc = EllipseGeometry::from_points(
                        ellipse.center,
                        ellipse.center + ellipse.major,
                        ellipse.minor_radius,
                        first,
                        last,
                    );

                    preview.curves.push(arc.faceted(faceting));
                    preview.points = vec![center, axis, start, end];
                }
            }

            (Shape::Spline(mode), _) if !placed.is_empty() => {
                let closing = matches!(
                    self.hover.map(|hover| hover.snap),
                    Some(Snap::Target(Target::Pending(index))) if self.closes_at(index)
                );
                let (points, kind) = if closing {
                    (placed.clone(), self.spline_kind(mode, true, placed.len()))
                } else if mode.closes() && preview.points.len() >= MIN_CLOSED_SPLINE_POINTS {
                    (
                        preview.points.clone(),
                        self.spline_kind(mode, false, preview.points.len()),
                    )
                } else {
                    let kind = self.spline_kind(mode, false, preview.points.len());
                    (preview.points.clone(), kind.opened())
                };

                if let Some(spline) = kind.curve(&points) {
                    preview.curves.push(spline.faceted(faceting));
                }
            }

            _ => {}
        }
        preview
    }

    fn arc_polyline(
        &self,
        center: Point2,
        start: Point2,
        end: Point2,
        faceting: Faceting,
    ) -> Vec<Point2> {
        let (from, to) = arc_ends(self.counter_clockwise(), start, end);
        ArcGeometry::from_points(center, from, to).faceted(faceting)
    }

    pub fn snap_label(&self, sketch: &Sketch) -> Option<String> {
        let (_, shape) = self.current()?;
        let hover = self.hover?;
        let snap = hover.snap;

        let label = match (snap.target(), snap.direction()) {
            (None, direction) if matches!(snap, Snap::Grid(_)) => Some(match direction {
                Some(direction) => format!("{ON_THE_GRID}, {}", direction.joined_label(sketch)),
                None => ON_THE_GRID.to_owned(),
            }),
            (None, None) => None,
            (None, Some(direction)) => Some(direction.label(sketch)),
            (Some(target), None) => Some(self.target_label(shape, sketch, target)),
            (Some(target), Some(direction)) => Some(format!(
                "{}, {}",
                self.target_label(shape, sketch, target),
                direction.joined_label(sketch)
            )),
        };
        let label = match (label, hover.equal_to) {
            (label, None) => label,
            (Some(label), Some(line)) => Some(format!(
                "{label}, {}",
                with_reference(EQUAL_LENGTH_WORDS.to_lowercase(), Some(line), sketch)
            )),
            (None, Some(line)) => Some(with_reference(
                EQUAL_LENGTH_WORDS.to_owned(),
                Some(line),
                sketch,
            )),
        };
        match (label, hover.tracks.label(sketch, Some(&self.bodies))) {
            (label, None) => label,
            (Some(label), Some(tracked)) => Some(format!("{label}, {tracked}")),
            (None, Some(tracked)) => Some(capitalized(&tracked)),
        }
    }

    fn target_label(&self, shape: Shape, sketch: &Sketch, target: Target) -> String {
        match target {
            Target::Pending(index)
                if matches!(shape, Shape::Spline(_)) && self.closes_at(index) =>
            {
                "Close the spline".to_owned()
            }

            Target::Pending(_) if matches!(shape, Shape::Spline(_)) => {
                "Finish the spline".to_owned()
            }

            Target::Pending(_) => "Stop here".to_owned(),

            Target::Body(body)
                if shape == Shape::Circle(CircleMode::Center) && body.part == BodyPart::Edge =>
            {
                self.bodies
                    .tangent_label(body)
                    .unwrap_or_else(|| target.label(sketch))
            }

            Target::Body(body) => self
                .bodies
                .label(body)
                .unwrap_or_else(|| target.label(sketch)),
            Target::BodyMidway(first, second) => self
                .bodies
                .midway_label((first, second))
                .unwrap_or_else(|| target.label(sketch)),

            Target::Point(_)
                if shape == Shape::TangentArc
                    && self.placed.is_empty()
                    && let Some(tangent) = self.tangent =>
            {
                format!("Continue {}", sketch.entity_label(tangent.curve))
            }

            target => target.label(sketch),
        }
    }

    pub fn prompt(&self) -> Option<Prompt> {
        let (_, shape) = self.current()?;

        if let Some(heading) = self.active_heading() {
            return Some(if heading.holds_length() {
                Prompt {
                    text: format!(
                        "The {} is locked: move the pointer to set the direction and click to \
                         place the point",
                        self.held_noun()
                    ),
                    keys: LENGTH_LOCK_KEYS,
                }
            } else {
                Prompt {
                    text: HEADING_PROMPT.to_owned(),
                    keys: HEADING_KEYS,
                }
            });
        }

        let prompt = |text: &str, keys| {
            Some(Prompt {
                text: text.to_owned(),
                keys,
            })
        };
        let polygon = shapes::polygon_name(self.sides.0);
        let polygon_prompt = |text: String, keys| Some(Prompt { text, keys });
        match (shape, self.placed.len()) {
            (Shape::Point, _) => prompt("Click to place a point", BACK_TO_SELECT),

            (Shape::Line(LineMode::End), 0) => {
                prompt("Click the start of the line", BACK_TO_SELECT)
            }

            (Shape::Line(LineMode::End), _) => prompt(LINE_CHAIN_PROMPT, LINE_CHAIN_KEYS),

            (Shape::Line(LineMode::Middle), 0) => {
                prompt("Click the middle of the line", BACK_TO_SELECT)
            }

            (Shape::Line(LineMode::Middle), _) => prompt("Click one end of the line", CANCEL_LINE),

            (Shape::Rectangle(RectangleMode::Corners), 0) => {
                prompt("Click the rectangle's first corner", BACK_TO_SELECT)
            }

            (Shape::Rectangle(RectangleMode::Corners), _) => {
                prompt("Click the opposite corner", CANCEL_RECTANGLE)
            }

            (Shape::Rectangle(RectangleMode::Center), 0) => {
                prompt("Click the rectangle's centre", BACK_TO_SELECT)
            }

            (Shape::Rectangle(RectangleMode::Center), _) => {
                prompt("Click a corner of the rectangle", CANCEL_RECTANGLE)
            }

            (Shape::Rectangle(RectangleMode::ThreePoints), 0) => prompt(
                "Click where the rectangle's first side starts",
                BACK_TO_SELECT,
            ),

            (Shape::Rectangle(RectangleMode::ThreePoints), 1) => {
                prompt("Click where its first side ends", CANCEL_RECTANGLE)
            }

            (Shape::Rectangle(RectangleMode::ThreePoints), _) => {
                prompt("Click to set the rectangle's width", CANCEL_RECTANGLE)
            }

            (Shape::Circle(CircleMode::Center), 0) => {
                prompt("Click the circle's centre", BACK_TO_SELECT)
            }

            (Shape::Circle(CircleMode::Center), _) => {
                prompt("Click a point on the circle", CANCEL_CIRCLE)
            }

            (Shape::Circle(CircleMode::TwoPoints), 0) => {
                prompt("Click one end of the circle's diameter", BACK_TO_SELECT)
            }

            (Shape::Circle(CircleMode::TwoPoints), _) => {
                prompt("Click the other end of the diameter", CANCEL_CIRCLE)
            }

            (Shape::Circle(CircleMode::ThreePoints), 0) => {
                prompt("Click a first point on the circle", BACK_TO_SELECT)
            }

            (Shape::Circle(CircleMode::ThreePoints), 1) => {
                prompt("Click a second point on the circle", CANCEL_CIRCLE)
            }

            (Shape::Circle(CircleMode::ThreePoints), _) => {
                prompt("Click a third point on the circle", CANCEL_CIRCLE)
            }

            (Shape::Arc, 0) => prompt("Click the arc's centre", BACK_TO_SELECT),
            (Shape::Arc, 1) => prompt("Click where the arc starts", ARC_KEYS),
            (Shape::Arc, _) => prompt("Click where the arc ends", SWEPT_ARC_KEYS),
            (Shape::ThreePointArc, 0) => prompt("Click where the arc starts", BACK_TO_SELECT),
            (Shape::ThreePointArc, 1) => prompt("Click where the arc ends", ARC_KEYS),
            (Shape::ThreePointArc, _) => prompt("Click a point the arc passes through", ARC_KEYS),
            (Shape::TangentArc, 0) => prompt(
                "Click the end of a line, arc or spline to continue from",
                BACK_TO_SELECT,
            ),
            (Shape::TangentArc, _) => match self.arcing {
                Some(Arcing::Dragged) => prompt(DRAGGED_ARC_PROMPT, CHAIN_KEYS),
                Some(Arcing::Toggled) => prompt(CHAIN_ARC_PROMPT, CHAIN_KEYS),
                None => prompt(TANGENT_ARC_CHAIN_PROMPT, CHAIN_KEYS),
            },

            (Shape::Slot(SlotMode::Ends), 0) => {
                prompt("Click the centre of the slot's first end", BACK_TO_SELECT)
            }

            (Shape::Slot(SlotMode::Ends), 1) => {
                prompt("Click the centre of the slot's other end", CANCEL_SLOT)
            }

            (Shape::Slot(SlotMode::Center), 0) => prompt("Click the slot's centre", BACK_TO_SELECT),

            (Shape::Slot(SlotMode::Center), 1) => {
                prompt("Click the centre of one of the slot's ends", CANCEL_SLOT)
            }

            (Shape::Slot(SlotMode::Arc), 0) => prompt(
                "Click the centre of the arc the slot follows",
                BACK_TO_SELECT,
            ),

            (Shape::Slot(SlotMode::Arc), 1) => {
                prompt("Click the centre of the slot's first end", CANCEL_SLOT)
            }

            (Shape::Slot(SlotMode::Arc), 2) => {
                prompt("Click the centre of the slot's other end", SWEPT_SLOT_KEYS)
            }

            (Shape::Slot(_), _) => prompt("Click to set the slot's width", CANCEL_SLOT),

            (Shape::Polygon(PolygonMode::Corner | PolygonMode::SideMiddle), 0) => {
                polygon_prompt(format!("Click the {polygon}'s centre"), BACK_TO_SELECT)
            }

            (Shape::Polygon(PolygonMode::Corner), _) => {
                polygon_prompt(format!("Click a corner of the {polygon}"), CANCEL_POLYGON)
            }

            (Shape::Polygon(PolygonMode::SideMiddle), _) => polygon_prompt(
                format!("Click the middle of a side of the {polygon}"),
                CANCEL_POLYGON,
            ),
            (Shape::Polygon(PolygonMode::Side), 0) => polygon_prompt(
                format!("Click where a side of the {polygon} starts"),
                BACK_TO_SELECT,
            ),
            (Shape::Polygon(PolygonMode::Side), _) => polygon_prompt(
                format!("Click where that side of the {polygon} ends"),
                CANCEL_POLYGON,
            ),
            (Shape::Ellipse, 0) => prompt("Click the ellipse's centre", BACK_TO_SELECT),
            (Shape::Ellipse, 1) => prompt("Click the end of its major axis", CANCEL_ELLIPSE),
            (Shape::Ellipse, _) => prompt("Click to set its minor radius", CANCEL_ELLIPSE),

            (Shape::EllipticalArc, 0) => {
                prompt("Click the centre of the arc's ellipse", BACK_TO_SELECT)
            }

            (Shape::EllipticalArc, 1) => {
                prompt("Click the end of its major axis", CANCEL_ELLIPTICAL_ARC)
            }

            (Shape::EllipticalArc, 2) => prompt(
                "Click where the arc starts, which also sets the minor radius",
                CANCEL_ELLIPTICAL_ARC,
            ),

            (Shape::EllipticalArc, _) => {
                prompt("Click where the arc ends", SWEPT_ELLIPTICAL_ARC_KEYS)
            }

            (Shape::Conic, 0) => prompt("Click where the conic starts", BACK_TO_SELECT),
            (Shape::Conic, 1) => prompt("Click where the conic ends", CANCEL_CONIC),
            (Shape::Conic, _) => polygon_prompt(
                format!(
                    "Click its apex, where the tangents at its ends meet (rho {:.2})",
                    self.rho.value
                ),
                CONIC_KEYS,
            ),

            (Shape::Spline(mode), 0) if mode.passes_its_points() => {
                prompt("Click the first point the spline passes", BACK_TO_SELECT)
            }

            (Shape::Spline(mode), 0) => polygon_prompt(
                format!(
                    "Click the spline's first control point{}",
                    self.degree_note(mode)
                ),
                BACK_TO_SELECT,
            ),
            (Shape::Spline(mode), _) => polygon_prompt(
                if mode.passes_its_points() {
                    "Click the next point the spline passes".to_owned()
                } else {
                    format!("Click the next control point{}", self.degree_note(mode))
                },
                if mode.closes() {
                    CLOSED_SPLINE_KEYS
                } else {
                    OPEN_SPLINE_KEYS
                },
            ),
        }
    }

    fn place(
        &self,
        shape: Shape,
        (sketch, index): (&Sketch, Option<&SnapIndex>),
        screen: &impl Screen,
        pointer: Pointer,
    ) -> Placement {
        if let Some(heading) = self.active_heading() {
            return Placement::free(heading.reach(pointer.sketch));
        }

        if self.free {
            return Placement::free(pointer.sketch);
        }

        if shape.sizes_by_width(self.placed.len()) {
            return self.in_round_steps(shape, Placement::free(pointer.sketch), screen);
        }

        if let Some(hold) = self.hold {
            return self.place_held(shape, (sketch, index), screen, pointer, hold);
        }

        let placement = self.place_inferring(shape, (sketch, index), screen, pointer);

        self.in_round_steps(shape, placement, screen)
    }

    fn in_round_steps(
        &self,
        shape: Shape,
        placement: Placement,
        screen: &impl Screen,
    ) -> Placement {
        let steps = self
            .round_sizes
            .then(|| size_steps_at(screen, placement.position))
            .flatten();
        let Some(steps) = steps else {
            return placement;
        };
        let moved = |position: Point2| Placement {
            position,
            ..placement
        };

        if let Some(width) = self
            .width_target()
            .filter(|_| shape.sizes_by_width(self.placed.len()))
        {
            return moved(width.in_steps(placement.position, &steps));
        }

        let &[first] = self.placed.as_slice() else {
            return placement;
        };
        let reach = placement.position - first.position;
        let tracked = placement.tracks != Tracks::default();
        match (shape, placement.snap) {
            (
                Shape::Rectangle(mode @ (RectangleMode::Corners | RectangleMode::Center)),
                Snap::Free,
            ) if placement.tracks.slanted.is_none() => {
                let whole = if mode == RectangleMode::Center {
                    2.0
                } else {
                    1.0
                };
                let side = |along: f64, held: bool| {
                    if held || along == 0.0 {
                        along
                    } else {
                        along.signum() * steps.rounded(along.abs() * whole) / whole
                    }
                };
                moved(
                    first.position
                        + Vector2::new(
                            side(reach.x, placement.tracks.upright.is_some()),
                            side(reach.y, placement.tracks.level.is_some()),
                        ),
                )
            }

            (shape, Snap::Free | Snap::Aligned(_)) if !tracked && placement.equal_to.is_none() => {
                let Some(whole) = shape.sized_from_first() else {
                    return placement;
                };
                let length = reach.length();

                if length < DEGENERATE_LENGTH {
                    return placement;
                }
                moved(first.position + reach * (steps.rounded(length * whole) / whole / length))
            }

            _ => placement,
        }
    }

    fn place_inferring(
        &self,
        shape: Shape,
        (sketch, index): (&Sketch, Option<&SnapIndex>),
        screen: &impl Screen,
        pointer: Pointer,
    ) -> Placement {
        let pending = self.pending(shape);
        let accept = self.accept(shape);

        let lookup = Lookup {
            pending: &pending,
            accept,
            extended: self.acquired.lines(),
            ignored: &[],
            bodies: None,
            index,
            inferred: self.inferred,
        };
        let resolved = snap::resolve_inferring(sketch, screen, pointer, lookup);
        let offers_bodies = self.offers_bodies(shape);
        let resolved = match resolved {
            Some(resolved) if resolved.target.is_point_like() || !offers_bodies => Some(resolved),
            None if !offers_bodies => None,
            resolved => self
                .bodies
                .point(screen, pointer, accept, self.inferred)
                .or_else(|| self.body_midway(screen, pointer, accept, snap::POINT_TOLERANCE))
                .or(resolved)
                .or_else(|| self.bodies.edge(screen, pointer, accept, self.inferred)),
        };
        let touching = match (shape, self.placed.as_slice()) {
            (Shape::Line(_), &[start]) if self.inferred.allows(Inference::Tangent) => {
                snap::tangents_from((sketch, index), screen, pointer, start.position)
            }

            (Shape::Circle(CircleMode::Center), &[center])
                if self.inferred.allows(Inference::Tangent) =>
            {
                snap::circle_tangents_from(
                    (sketch, index),
                    screen,
                    pointer,
                    center.position,
                    snap::CURVE_TOLERANCE,
                )
                .or_else(|| {
                    offers_bodies
                        .then(|| {
                            self.bodies.edge_tangent(
                                screen,
                                pointer,
                                center.position,
                                self.inferred,
                            )
                        })
                        .flatten()
                })
            }

            _ => None,
        };
        let snapped = match (resolved, touching) {
            (Some(resolved), Some(touching)) if !resolved.target.is_point_like() => Some(touching),
            (None, touching) => touching,
            (resolved, _) => resolved,
        };
        let tracks = match accept {
            Accept::Anything if self.inferred.allows(Inference::Tracks) => {
                let own: Vec<Target> = self
                    .placed
                    .iter()
                    .filter_map(|placement| placement.snap.target())
                    .filter(|target| target.is_point_like())
                    .collect();
                tracking::nearby(
                    (sketch, Some(&self.bodies)),
                    screen,
                    pointer,
                    &self.acquired,
                    &[],
                    &own,
                )
            }

            Accept::Anything | Accept::Points | Accept::OnCircle { .. } => Tracks::default(),
        };
        let tracked_on = |snapped: Snapped| {
            tracking::on_curve(
                (sketch, Some(&self.bodies)),
                snapped.target,
                tracks,
                screen,
                pointer,
                tracking::ALIGNED_CROSSING_TOLERANCE,
            )
            .map(|tracked| Placement::tracked(tracked, Snap::Target(snapped.target)))
        };
        let tracked_alone = || {
            tracking::alone(tracks, screen, pointer)
                .map(|tracked| Placement::tracked(tracked, Snap::Free))
                .unwrap_or_else(|| self.unsnapped(screen, pointer))
        };

        if let Some(from) = self.levelled_from(shape) {
            let level = level_and_upright(self.inferred);

            return match snapped {
                Some(snapped) => aligned_on(
                    (sketch, &self.bodies),
                    screen,
                    pointer,
                    from.position,
                    snapped,
                    &level,
                )
                .or_else(|| tracked_on(snapped))
                .unwrap_or(Placement::snapped(snapped)),
                None => align(from.position, screen, pointer, &level).unwrap_or_else(tracked_alone),
            };
        }

        let Some(start) = self.aligned_from(shape) else {
            return match snapped {
                Some(snapped) => tracked_on(snapped).unwrap_or(Placement::snapped(snapped)),
                None => tracked_alone(),
            };
        };
        let continued = match shape {
            Shape::Line(LineMode::End) => point_target(start.snap),
            _ => None,
        };
        let rounded = if shape.starts_its_line() {
            round_under((sketch, index), start)
        } else {
            None
        };

        let nearby = nearest_lines(
            (sketch, index),
            screen,
            pointer.screen,
            screen.to_screen(start.position),
            continued,
        );
        let guides = guides(&nearby, start.position, rounded, self.inferred);
        let placement = match snapped {
            Some(snapped) => aligned_on(
                (sketch, &self.bodies),
                screen,
                pointer,
                start.position,
                snapped,
                &guides,
            )
            .or_else(|| tracked_on(snapped))
            .unwrap_or(Placement::snapped(snapped)),
            None => match align(start.position, screen, pointer, &guides) {
                Some(aligned) => aligned
                    .snap
                    .direction()
                    .and_then(|direction| {
                        let along = aligned.position - start.position;
                        tracking::on_ray(
                            tracks,
                            start.position,
                            along,
                            screen,
                            pointer,
                            tracking::ALIGNED_CROSSING_TOLERANCE,
                        )
                        .filter(|tracked| {
                            tracked.position.distance(start.position) >= DEGENERATE_LENGTH
                        })
                        .map(|tracked| Placement::tracked(tracked, Snap::Aligned(direction)))
                    })
                    .unwrap_or(aligned),
                None => tracked_alone(),
            },
        };

        if shape == Shape::Line(LineMode::End) && self.inferred.allows(Inference::EqualLength) {
            as_long_as_nearby(placement, start.position, screen, pointer, &nearby)
        } else {
            placement
        }
    }

    fn aligned_from(&self, shape: Shape) -> Option<Placement> {
        match self.placed.as_slice() {
            &[start] if shape.aligns_second_point() => Some(start),
            _ => None,
        }
    }

    fn levelled_from(&self, shape: Shape) -> Option<Placement> {
        match (shape, self.placed.as_slice()) {
            (
                Shape::Arc
                | Shape::Slot(SlotMode::Arc)
                | Shape::Polygon(PolygonMode::Corner)
                | Shape::Ellipse
                | Shape::EllipticalArc,
                &[from],
            )
            | (Shape::Spline(_), &[.., from]) => Some(from),
            _ => None,
        }
    }
}

impl Drawing {
    fn accept(&self, shape: Shape) -> Accept {
        match (shape, self.placed.as_slice()) {
            (Shape::Circle(CircleMode::Center), &[_])
            | (Shape::Circle(CircleMode::TwoPoints | CircleMode::ThreePoints), _)
            | (Shape::Polygon(PolygonMode::SideMiddle), &[_])
            | (Shape::ThreePointArc, &[_, _])
            | (Shape::TangentArc, &[]) => Accept::Points,
            (Shape::Arc | Shape::Slot(SlotMode::Arc), &[center, start]) => Accept::OnCircle {
                center: center.position,
                radius: center.position.distance(start.position),
            },
            _ => Accept::Anything,
        }
    }

    fn pending(&self, shape: Shape) -> Vec<(usize, Point2)> {
        match shape {
            Shape::Line(LineMode::End) | Shape::TangentArc => self
                .placed
                .first()
                .map(|start| (0, start.position))
                .into_iter()
                .collect(),

            Shape::Spline(_) => {
                let last = self
                    .placed
                    .last()
                    .map(|last| (self.placed.len() - 1, last.position));
                let first = self
                    .placed
                    .first()
                    .filter(|_| self.closes_at(0))
                    .map(|first| (0, first.position));
                last.into_iter().chain(first).collect()
            }

            Shape::Point
            | Shape::Line(LineMode::Middle)
            | Shape::Rectangle(_)
            | Shape::Circle(_)
            | Shape::Arc
            | Shape::ThreePointArc
            | Shape::Slot(_)
            | Shape::Polygon(_)
            | Shape::Ellipse
            | Shape::EllipticalArc
            | Shape::Conic => Vec::new(),
        }
    }
}

fn round_under(
    (sketch, index): (&Sketch, Option<&SnapIndex>),
    start: Placement,
) -> Option<(EntityId, Point2)> {
    let curve = match start.snap.target()? {
        Target::Curve(curve) | Target::Quadrant { curve, .. } | Target::Tangent(curve) => curve,
        Target::Point(point) => EndingAt::arcs(index, sketch, point).ids(sketch).next()?,
        Target::Pending(_)
        | Target::Extension(_)
        | Target::Midpoint(_)
        | Target::AxisEnd { .. }
        | Target::Intersection(..)
        | Target::Centre { .. }
        | Target::Centroid(_)
        | Target::Body(_)
        | Target::BodyMidway(..) => return None,
    };
    let (centre, _) = sketch.circle(curve)?;
    Some((curve, centre))
}

const BOX_BOUND_SLACK: f64 = 1e-9;

fn nearest_lines(
    (sketch, index): (&Sketch, Option<&SnapIndex>),
    screen: &impl Screen,
    pointer: Vector2,
    start: Option<Vector2>,
    continued: Option<EntityId>,
) -> Vec<NearbyLine> {
    let mut nearest: Vec<NearbyLine> = Vec::with_capacity(NEARBY_LINES + 1);
    let probes = std::iter::once(pointer).chain(start);
    let scope = Scope::around(
        index,
        sketch,
        screen,
        probes.map(|probe| (probe, NEARBY_REACH)),
    )
    .with_lines_ending_at(continued);

    for (line, entity) in scope.entities(sketch) {
        let Entity::Line {
            start: first,
            end: last,
        } = entity
        else {
            continue;
        };

        let (Some(begin), Some(finish)) = (sketch.point(*first), sketch.point(*last)) else {
            continue;
        };

        let (Some(from), Some(to)) = (screen.to_screen(begin), screen.to_screen(finish)) else {
            continue;
        };
        let continues = continued.is_some_and(|point| point == *first || point == *last);

        if !continues && from.distance(to) < MIN_REFERENCED_LENGTH {
            continue;
        }

        let probes = std::iter::once(pointer).chain(start);

        if nearest.len() == NEARBY_LINES
            && let Some(farthest) = nearest.last().map(|kept| kept.distance)
        {
            let (low, high) = (from.min(to), from.max(to));

            let closest_possible = probes
                .clone()
                .map(|at| at.distance(at.clamp(low, high)))
                .fold(f64::INFINITY, f64::min);

            if closest_possible > farthest * (1.0 + BOX_BOUND_SLACK) + BOX_BOUND_SLACK {
                continue;
            }
        }

        let distance = probes
            .map(|at| at.distance(snap::closest_on_segment(from, to, at)))
            .fold(f64::INFINITY, f64::min);

        if !continues && distance > NEARBY_REACH {
            continue;
        }

        let place = nearest.partition_point(|kept| kept.distance.total_cmp(&distance).is_le());

        if place >= NEARBY_LINES {
            continue;
        }

        let span = finish - begin;
        let Some(along) = span.try_normalize() else {
            continue;
        };

        nearest.insert(
            place,
            NearbyLine {
                distance,
                line,
                along,
                length: span.length(),
                continued: continues,
            },
        );
        nearest.truncate(NEARBY_LINES);
    }
    nearest
}

fn guides(
    nearby: &[NearbyLine],
    start: Point2,
    rounded: Option<(EntityId, Point2)>,
    inferred: Inferences,
) -> Vec<Guide> {
    let referenced = nearby.iter().flat_map(|nearby| {
        let parallel = (!nearby.continued).then_some(Guide {
            direction: Direction::Parallel(nearby.line),
            along: nearby.along,
        });
        let perpendicular = Guide {
            direction: Direction::Perpendicular(nearby.line),
            along: nearby.along.perp(),
        };
        parallel.into_iter().chain(std::iter::once(perpendicular))
    });
    let tangent = rounded.and_then(|(curve, centre)| {
        Some(Guide {
            direction: Direction::Tangent(curve),
            along: (start - centre).try_normalize()?.perp(),
        })
    });
    LEVEL_AND_UPRIGHT
        .into_iter()
        .chain(tangent)
        .chain(referenced)
        .filter(|guide| inferred.allows_direction(guide.direction))
        .collect()
}

fn as_long_as_nearby(
    placement: Placement,
    start: Point2,
    screen: &impl Screen,
    pointer: Pointer,
    nearby: &[NearbyLine],
) -> Placement {
    let (Some(from), Some(placed)) = (
        screen.to_screen(start),
        screen.to_screen(placement.position),
    ) else {
        return placement;
    };
    let Some(along) = (placement.position - start).try_normalize() else {
        return placement;
    };

    if !placement.sized_freely() || pointer.screen.distance(from) < MIN_ALIGN_LENGTH {
        return placement;
    }
    nearby
        .iter()
        .find_map(|nearby| {
            let position = start + along * nearby.length;
            let offset = screen.to_screen(position)?.distance(placed);
            (offset <= EQUAL_LENGTH_TOLERANCE).then_some(Placement {
                position,
                equal_to: Some(nearby.line),
                ..placement
            })
        })
        .unwrap_or(placement)
}

fn level_and_upright(inferred: Inferences) -> Vec<Guide> {
    LEVEL_AND_UPRIGHT
        .into_iter()
        .filter(|guide| inferred.allows_direction(guide.direction))
        .collect()
}

fn alignments(
    start: Point2,
    screen: &impl Screen,
    pointer: Pointer,
    guides: &[Guide],
) -> Vec<Aligned> {
    let Some(from) = screen.to_screen(start) else {
        return Vec::new();
    };
    let drawn = pointer.screen - from;

    if drawn.length() < MIN_ALIGN_LENGTH {
        return Vec::new();
    }

    let max_angle = ALIGN_ANGLE_DEGREES.to_radians();
    let mut found: Vec<(bool, f64, Aligned)> = guides
        .iter()
        .filter_map(|guide| {
            let position = start + guide.along * (pointer.sketch - start).dot(guide.along);
            let on_screen = screen.to_screen(position)?;
            let offset = on_screen.distance(pointer.screen);
            let angle = drawn.angle_to(on_screen - from).abs();
            let referenced = guide.direction.reference().is_some();
            let aligned = Aligned {
                guide: *guide,
                position,
            };

            let close_enough =
                offset <= ALIGN_TOLERANCE || (angle <= max_angle && offset <= MOST_ALIGN_PULL);
            close_enough.then_some((referenced, offset, aligned))
        })
        .collect();

    found.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    found.into_iter().map(|(_, _, aligned)| aligned).collect()
}

fn align(
    start: Point2,
    screen: &impl Screen,
    pointer: Pointer,
    guides: &[Guide],
) -> Option<Placement> {
    alignments(start, screen, pointer, guides)
        .first()
        .map(|aligned| Placement::at(aligned.position, Snap::Aligned(aligned.guide.direction)))
}

fn aligned_on(
    (sketch, bodies): (&Sketch, &BodySnaps),
    screen: &impl Screen,
    pointer: Pointer,
    start: Point2,
    snapped: Snapped,
    guides: &[Guide],
) -> Option<Placement> {
    let on = |position: Point2, direction: Direction| {
        Placement::at(position, Snap::AlignedOn(snapped.target, direction))
    };
    match snapped.target {
        Target::Pending(_) => None,

        Target::Body(body) if !body.part.is_point_like() => {
            alignments(start, screen, pointer, guides)
                .into_iter()
                .find_map(|aligned| {
                    let crossing =
                        bodies.crossing_along(body, start, aligned.guide.along, pointer.sketch)?;
                    crossed(screen, pointer, start, crossing)
                        .then(|| on(crossing, aligned.guide.direction))
                })
        }

        Target::Body(_)
        | Target::BodyMidway(..)
        | Target::Point(_)
        | Target::Midpoint(_)
        | Target::Quadrant { .. }
        | Target::AxisEnd { .. }
        | Target::Tangent(_)
        | Target::Intersection(..)
        | Target::Centre { .. }
        | Target::Centroid(_) => {
            held(start, snapped.position, guides).map(|direction| on(snapped.position, direction))
        }

        Target::Curve(_) | Target::Extension(_) => alignments(start, screen, pointer, guides)
            .into_iter()
            .find_map(|aligned| {
                let crossing = snap::crossing_along(
                    sketch,
                    snapped.target,
                    start,
                    aligned.guide.along,
                    pointer.sketch,
                )?;
                crossed(screen, pointer, start, crossing)
                    .then(|| on(crossing, aligned.guide.direction))
            }),
    }
}

fn crossed(screen: &impl Screen, pointer: Pointer, start: Point2, crossing: Point2) -> bool {
    let away = crossing.distance(start) >= DEGENERATE_LENGTH;
    screen.to_screen(crossing).is_some_and(|at| {
        away && at.distance(pointer.screen) <= tracking::ALIGNED_CROSSING_TOLERANCE
    })
}

fn held(start: Point2, end: Point2, guides: &[Guide]) -> Option<Direction> {
    let drawn = end - start;
    let length = drawn.length();

    if length < DEGENERATE_LENGTH {
        return None;
    }
    guides
        .iter()
        .find(|guide| guide.along.perp_dot(drawn).abs() <= HELD_TOLERANCE * length)
        .map(|guide| guide.direction)
}

pub(crate) fn continuing(sketch: &Sketch, point: EntityId) -> Option<Tangent> {
    let at = |id: EntityId| sketch.point(id);
    sketch
        .entities()
        .filter_map(|(curve, entity)| {
            let direction = match entity {
                Entity::Line { start, end } if *end == point => at(*end)? - at(*start)?,
                Entity::Line { start, end } if *start == point => at(*start)? - at(*end)?,

                Entity::Arc { center, end, .. } if *end == point => {
                    (at(*end)? - at(*center)?).perp()
                }

                Entity::Arc { center, start, .. } if *start == point => {
                    -(at(*start)? - at(*center)?).perp()
                }

                spline @ Entity::Spline { .. } => {
                    let (first, last) = spline.spline_ends()?;
                    let curve = sketch.spline(curve)?;
                    if first == point {
                        let [leaving, _] = curve.derivatives(0.0);
                        -leaving
                    } else if last == point {
                        let [arriving, _] = curve.derivatives(1.0);
                        arriving
                    } else {
                        return None;
                    }
                }

                Entity::Point(_)
                | Entity::Line { .. }
                | Entity::Circle { .. }
                | Entity::Arc { .. }
                | Entity::Ellipse { .. }
                | Entity::EllipticalArc { .. } => return None,
            };
            Some(Tangent {
                curve,
                direction: direction.try_normalize()?,
            })
        })
        .last()
}

fn arc_end(center: Point2, start: Point2, toward: Point2) -> Option<Point2> {
    snap::closest_on_circle(center, center.distance(start), toward)
}

fn size_steps_at(screen: &impl Screen, position: Point2) -> Option<SizeSteps> {
    let here = screen.to_screen(position)?;
    let beside = screen.to_screen(position + Vector2::X)?;
    let above = screen.to_screen(position + Vector2::Y)?;

    let points_per_unit = here.distance(beside).max(here.distance(above));

    SizeSteps::at(1.0 / points_per_unit)
}

fn rectangle_corners(corner: Point2, opposite: Point2) -> [Point2; 4] {
    [
        corner,
        Point2::new(opposite.x, corner.y),
        opposite,
        Point2::new(corner.x, opposite.y),
    ]
}

fn landing_on_arc(center: Placement, start: Placement, placement: Placement) -> Option<Placement> {
    let radius = center.position.distance(start.position);
    let kept = placement.snap.target().is_some()
        && snap::on_circle(center.position, radius, placement.position);
    let end = if kept {
        placement
    } else {
        Placement::free(arc_end(
            center.position,
            start.position,
            placement.position,
        )?)
    };
    (end.position.distance(start.position) >= DEGENERATE_LENGTH).then_some(end)
}

fn placed_first(corners: &[Point2], placed: &[Placement]) -> Vec<Placement> {
    corners
        .iter()
        .enumerate()
        .map(|(index, corner)| {
            placed
                .get(index)
                .copied()
                .unwrap_or(Placement::free(*corner))
        })
        .collect()
}

#[derive(Clone, Copy)]
enum SizedTarget {
    Radius {
        at: Point2,
        entity: EntityId,
    },
    Diameter {
        at: Point2,
        entity: EntityId,
    },
    MinorRadius {
        at: Point2,
        ellipse: EntityId,
    },
    Distance {
        at: Point2,
        from: EntityId,
        to: EntityId,
    },
    LineFromMiddle {
        at: Point2,
        middle: Point2,
        line: DrawnCurve,
    },
    Rectangle {
        at: Point2,
        width: DrawnCurve,
        height: DrawnCurve,
    },
}

impl SizedTarget {
    fn at(&self) -> Point2 {
        match *self {
            Self::Radius { at, .. }
            | Self::Diameter { at, .. }
            | Self::MinorRadius { at, .. }
            | Self::Distance { at, .. }
            | Self::LineFromMiddle { at, .. }
            | Self::Rectangle { at, .. } => at,
        }
    }

    fn constraint(&self, dimension: &TypedDimension) -> Option<Constraint> {
        let value = dimension.value.clone();
        match (*self, dimension.measured) {
            (Self::Radius { entity, .. }, Measured::Length) => {
                Some(Constraint::Radius { entity, value })
            }

            (Self::Diameter { entity, .. }, Measured::Length) => {
                Some(Constraint::Diameter { entity, value })
            }

            (Self::MinorRadius { ellipse, .. }, Measured::Length) => {
                Some(Constraint::MinorRadius { ellipse, value })
            }

            (Self::Distance { from, to, .. }, Measured::Length) => {
                Some(Constraint::Distance { from, to, value })
            }

            (Self::LineFromMiddle { middle, line, .. }, measured)
                if dimension.from == Some(middle) =>
            {
                match measured {
                    Measured::Length => Some(Constraint::Distance {
                        from: line.start,
                        to: line.end,
                        value,
                    }),
                    Measured::Angle => Some(Constraint::Angle {
                        from: EntityId::HORIZONTAL_AXIS,
                        to: line.curve,
                        reversed: false,
                        value,
                    }),
                    Measured::Across | Measured::Up | Measured::Width | Measured::Height => None,
                }
            }

            (Self::Rectangle { width, .. }, Measured::Width) => Some(Constraint::Distance {
                from: width.start,
                to: width.end,
                value,
            }),
            (Self::Rectangle { height, .. }, Measured::Height) => Some(Constraint::Distance {
                from: height.start,
                to: height.end,
                value,
            }),
            (
                Self::Radius { .. }
                | Self::Diameter { .. }
                | Self::MinorRadius { .. }
                | Self::Distance { .. }
                | Self::LineFromMiddle { .. }
                | Self::Rectangle { .. },
                _,
            ) => None,
        }
    }
}

struct Draft<'a> {
    model: &'a Model,
    feature: FeatureId,
    transaction: TransactionBuilder<'a>,
    shadow: Sketch,
    construction: bool,
    bodies: Arc<BodySnaps>,
    projected: Vec<(usize, EntityId)>,
    midways: Vec<(ProjectionSource, EntityId)>,
    sized: Vec<SizedTarget>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DrawnCurve {
    curve: EntityId,
    start: EntityId,
    end: EntityId,
}

struct Polygon {
    center: EntityId,
    first: DrawnCurve,
}

impl<'a> Draft<'a> {
    fn new(
        model: &'a Model,
        feature: FeatureId,
        shape: &str,
        construction: bool,
        bodies: Arc<BodySnaps>,
    ) -> Option<Self> {
        let shadow = editing::edited_sketch(model.document(), feature)?.clone();
        let kind = if construction {
            format!("construction {shape}")
        } else {
            shape.to_owned()
        };
        Some(Self {
            model,
            feature,
            transaction: sketch_tools::settled_transaction(model, feature, format!("Draw {kind}")),
            shadow,
            construction,
            bodies,
            projected: Vec::new(),
            midways: Vec::new(),
            sized: Vec::new(),
        })
    }

    fn finish(mut self, typed: &[TypedMark]) -> Transaction {
        for mark in typed {
            self.dimension(mark);
        }
        self.transaction.finish()
    }

    fn dimension(&mut self, mark: &TypedMark) {
        let sized: Vec<Constraint> = self
            .sized
            .iter()
            .filter(|target| target.at().distance(mark.position) <= TYPED_TOLERANCE)
            .flat_map(|target| {
                mark.dimensions
                    .iter()
                    .filter_map(|dimension| target.constraint(dimension))
            })
            .collect();

        if !sized.is_empty() {
            for constraint in sized {
                self.constrain(constraint);
            }

            return;
        }

        let Some(point) = self.newest_point_at(mark.position) else {
            return;
        };

        for dimension in &mark.dimensions {
            let from = match dimension.from {
                None => EntityId::ORIGIN,
                Some(at) => match self.newest_point_at(at) {
                    Some(from) => from,
                    None => continue,
                },
            };

            if from == point {
                continue;
            }

            let value = dimension.value.clone();
            let constraint = match dimension.measured {
                Measured::Across => Constraint::HorizontalDistance {
                    from,
                    to: point,
                    value,
                },
                Measured::Up => Constraint::VerticalDistance {
                    from,
                    to: point,
                    value,
                },
                Measured::Length => Constraint::Distance {
                    from,
                    to: point,
                    value,
                },
                Measured::Width | Measured::Height => continue,

                Measured::Angle => {
                    let Some(line) = self.newest_line(from, point) else {
                        continue;
                    };
                    Constraint::Angle {
                        from: EntityId::HORIZONTAL_AXIS,
                        to: line,
                        reversed: false,
                        value,
                    }
                }
            };

            self.constrain(constraint);
        }
    }

    fn newest_point_at(&self, position: Point2) -> Option<EntityId> {
        self.shadow
            .entities()
            .filter(|(_, entity)| {
                matches!(entity, Entity::Point(at) if at.distance(position) <= TYPED_TOLERANCE)
            })
            .map(|(id, _)| id)
            .filter(|id| !id.is_reference() || *id == EntityId::ORIGIN)
            .last()
    }

    fn newest_line(&self, start: EntityId, end: EntityId) -> Option<EntityId> {
        self.shadow
            .entities()
            .filter(|(_, entity)| {
                matches!(entity, Entity::Line { start: from, end: to } if *from == start && *to == end)
            })
            .map(|(id, _)| id)
            .last()
    }

    fn entity(&mut self, entity: Entity) -> EntityId {
        let construction = self.construction && !matches!(entity, Entity::Point(_));
        self.entity_as(entity, construction)
    }

    fn entity_as(&mut self, entity: Entity, construction: bool) -> EntityId {
        let id = self
            .transaction
            .add_sketch_entity_as(self.feature, entity.clone(), construction);

        if let Err(error) = self.shadow.insert_entity(id, entity) {
            log::debug!("the drawing check does not see entity {id}: {error}");
        }
        id
    }

    fn constrain(&mut self, constraint: Constraint) {
        if let Err(error) = self.shadow.check_constraint(&constraint) {
            log::debug!("not inferring {constraint:?}: {error}");
            return;
        }

        let id = self
            .transaction
            .add_sketch_constraint(self.feature, constraint.clone());

        if let Err(error) = self.shadow.insert_constraint(id, constraint) {
            log::debug!("the drawing check does not see constraint {id}: {error}");
        }
    }

    fn projection(&mut self, target: BodyTarget) -> Option<EntityId> {
        if let Some((_, id)) = self
            .projected
            .iter()
            .find(|(source, _)| *source == target.source)
        {
            return Some(*id);
        }

        let source = self.bodies.source(target)?;
        let FeatureKind::Sketch(definition) = &self.model.document().feature(self.feature)?.kind
        else {
            return None;
        };

        let id = match projecting::existing_projection(definition, &source.projection) {
            Some(id) => id,
            None => self.add_projected(source.projection.clone(), &source.outline.clone()),
        };

        self.projected.push((target.source, id));
        Some(id)
    }

    fn add_projected(&mut self, source: ProjectionSource, outline: &Outline) -> EntityId {
        let projected = self
            .transaction
            .add_projected(self.feature, source, outline);

        for (id, entity) in projected.entities {
            let shown = self
                .shadow
                .insert_entity(id, entity)
                .and_then(|()| self.shadow.set_projected(id, true));

            if let Err(error) = shown {
                log::debug!("the drawing check does not see projected entity {id}: {error}");
            }
        }
        projected.id
    }

    fn midway_point(&mut self, pair: (BodyTarget, BodyTarget)) -> Option<EntityId> {
        let source = self.bodies.midway_source(pair)?;

        if let Some((_, id)) = self
            .midways
            .iter()
            .find(|(kept, _)| kept.is_same_source(&source))
        {
            return Some(*id);
        }

        let position = self.bodies.midway_position(pair)?;
        let FeatureKind::Sketch(definition) = &self.model.document().feature(self.feature)?.kind
        else {
            return None;
        };

        let id = match projecting::existing_projection(definition, &source) {
            Some(id) => id,
            None => self.add_projected(source.clone(), &Outline::Point(position)),
        };

        self.midways.push((source, id));
        Some(id)
    }

    fn body_point(&mut self, target: BodyTarget) -> Option<EntityId> {
        match target.part {
            BodyPart::Corner => self.projection(target),

            BodyPart::Centre => {
                let curve = self.projection(target)?;
                match self.shadow.entity(curve)? {
                    Entity::Circle { center, .. }
                    | Entity::Arc { center, .. }
                    | Entity::Ellipse { center, .. }
                    | Entity::EllipticalArc { center, .. } => Some(*center),
                    Entity::Point(_) | Entity::Line { .. } | Entity::Spline { .. } => None,
                }
            }

            BodyPart::Middle | BodyPart::Edge => None,
        }
    }

    fn body_joins(&mut self, target: BodyTarget, point: EntityId) -> Vec<Constraint> {
        match target.part {
            BodyPart::Corner | BodyPart::Centre => self
                .body_point(target)
                .map(|on| Constraint::Coincident(point, on))
                .into_iter()
                .collect(),
            BodyPart::Middle => self
                .projection(target)
                .map(|curve| Constraint::Midpoint { point, curve })
                .into_iter()
                .collect(),
            BodyPart::Edge => self
                .projection(target)
                .map(|curve| Constraint::Coincident(point, curve))
                .into_iter()
                .collect(),
        }
    }

    fn body_through(&mut self, target: BodyTarget) -> Option<PointTarget> {
        match target.part {
            BodyPart::Corner | BodyPart::Centre => self.body_point(target).map(PointTarget::Point),
            BodyPart::Middle => self.projection(target).map(PointTarget::Middle),
            BodyPart::Edge => None,
        }
    }

    fn tracked(&mut self, tracks: Tracks, point: EntityId) -> Vec<Constraint> {
        tracks
            .iter()
            .filter_map(|track| {
                let through = match track.anchor {
                    Target::Body(body) => self.body_through(body)?,
                    anchor => anchor.point_target(&self.shadow)?,
                };
                Some(track.holding(point, through))
            })
            .collect()
    }

    fn point_of(&mut self, snap: Snap) -> Option<EntityId> {
        match snap.target()? {
            Target::Body(body) => self.body_point(body),
            Target::BodyMidway(first, second) => self.midway_point((first, second)),
            _ => point_target(snap),
        }
    }

    fn point(&mut self, placement: Placement) -> EntityId {
        let point = self.entity(Entity::Point(placement.position));
        let joins = match placement.snap.target() {
            Some(Target::Body(body)) => self.body_joins(body, point),
            Some(Target::BodyMidway(first, second)) => self
                .midway_point((first, second))
                .map(|on| Constraint::Coincident(point, on))
                .into_iter()
                .collect(),
            Some(target) => target.joins(&self.shadow, point),
            None => Vec::new(),
        };
        let tracked = self.tracked(placement.tracks, point);

        for constraint in joins.into_iter().chain(tracked) {
            self.constrain(constraint);
        }
        point
    }

    fn level(&mut self, from: EntityId, to: EntityId, placed: Placement) {
        if let Some(constraint) = placed
            .snap
            .direction()
            .and_then(|direction| direction.between(from, to))
        {
            self.constrain(constraint);
        }
    }

    fn line(&mut self, start: Placement, end: Placement) -> DrawnCurve {
        let start = self.point(start);
        let end_point = self.point(end);

        let line = self.entity(Entity::Line {
            start,
            end: end_point,
        });

        if let Some(direction) = end.snap.direction() {
            self.constrain(direction.constraint(line));
        }

        if let Some(Target::Tangent(curve)) = end.snap.target() {
            self.constrain(Constraint::Tangent(line, curve));
        }

        if let Some(reference) = end.equal_to {
            self.constrain(Constraint::Equal(line, reference));
        }
        DrawnCurve {
            curve: line,
            start,
            end: end_point,
        }
    }

    fn line_from_middle(&mut self, middle: Placement, end: Placement) {
        let mirrored = shapes::mirrored(end.position, middle.position);

        let line = self.line(Placement::free(mirrored), end);
        let point = self.point(middle);

        self.constrain(Constraint::Midpoint {
            point,
            curve: line.curve,
        });
        self.sized.push(SizedTarget::LineFromMiddle {
            at: end.position,
            middle: middle.position,
            line,
        });
    }

    fn joined_outline(&mut self, corners: &[Placement]) -> Vec<DrawnCurve> {
        let mut sides = Vec::with_capacity(corners.len());

        for (index, corner) in corners.iter().enumerate() {
            let next = corners
                .get((index + 1) % corners.len())
                .map_or(corner.position, |next| next.position);
            let start = self.point(*corner);
            let end = self.point(Placement::free(next));

            let curve = self.entity(Entity::Line { start, end });

            sides.push(DrawnCurve { curve, start, end });
        }

        for (index, side) in sides.iter().enumerate() {
            if let Some(next) = sides.get((index + 1) % sides.len()) {
                self.constrain(Constraint::Coincident(side.end, next.start));
            }
        }
        sides
    }

    fn level_rectangle(&mut self, corners: [Placement; 4]) -> Vec<DrawnCurve> {
        let sides = self.joined_outline(&corners);

        for (index, side) in sides.iter().enumerate() {
            self.constrain(if index % 2 == 0 {
                Constraint::Horizontal(side.curve)
            } else {
                Constraint::Vertical(side.curve)
            });
        }
        sides
    }

    fn rectangle(&mut self, corner: Placement, opposite: Placement) {
        let [_, second, _, fourth] = rectangle_corners(corner.position, opposite.position);

        let sides = self.level_rectangle([
            corner,
            Placement::free(second),
            opposite,
            Placement::free(fourth),
        ]);

        self.size_rectangle(&sides, opposite.position);
    }

    fn size_rectangle(&mut self, sides: &[DrawnCurve], at: Point2) {
        if let [width, height, ..] = sides {
            self.sized.push(SizedTarget::Rectangle {
                at,
                width: *width,
                height: *height,
            });
        }
    }

    fn centered_rectangle(&mut self, center: Placement, corner: Placement) {
        let opposite = shapes::mirrored(corner.position, center.position);
        let [_, second, third, fourth] = rectangle_corners(corner.position, opposite);

        let sides = self.level_rectangle([
            corner,
            Placement::free(second),
            Placement::free(third),
            Placement::free(fourth),
        ]);

        self.size_rectangle(&sides, corner.position);

        let center = self.point(center);

        if let (Some(first), Some(opposite)) = (sides.first(), sides.get(2)) {
            self.constrain(Constraint::Symmetric {
                first: first.start,
                second: opposite.start,
                about: center,
            });
        }
    }

    fn rectangle_on_side(
        &mut self,
        first: Placement,
        second: Placement,
        corners: [Point2; 4],
        width_at: Point2,
    ) {
        let [_, _, third, fourth] = corners;

        let sides = self.joined_outline(&[
            first,
            second,
            Placement::free(third),
            Placement::free(fourth),
        ]);
        let [base, next, opposite, last] = sides.as_slice() else {
            return;
        };

        let (base, next, opposite, last) = (*base, *next, *opposite, *last);

        self.constrain(Constraint::Perpendicular(base.curve, next.curve));
        self.constrain(Constraint::Parallel(opposite.curve, base.curve));
        self.constrain(Constraint::Parallel(last.curve, next.curve));

        if let Some(direction) = second.snap.direction() {
            self.constrain(direction.constraint(base.curve));
        }

        self.sized.push(SizedTarget::Distance {
            at: width_at,
            from: next.start,
            to: next.end,
        });
    }

    fn circle(&mut self, center: Placement, rim: Placement) {
        let radius = center.position.distance(rim.position);
        let center = self.point(center);

        let circle = self.entity(Entity::Circle { center, radius });

        match rim.snap.target() {
            Some(Target::Tangent(curve)) => {
                self.constrain(Constraint::Tangent(circle, curve));
            }

            Some(Target::Body(body)) if body.part == BodyPart::Edge => {
                if let Some(curve) = self.projection(body) {
                    self.constrain(Constraint::Tangent(circle, curve));
                }
            }

            _ => {
                if let Some(point) = self.point_of(rim.snap) {
                    self.constrain(Constraint::Coincident(point, circle));
                }
            }
        }

        self.sized.push(SizedTarget::Radius {
            at: rim.position,
            entity: circle,
        });
    }

    fn circle_through(&mut self, circle: ArcGeometry, on: &[Placement]) -> (EntityId, EntityId) {
        let center = self.entity(Entity::Point(circle.center));
        let id = self.entity(Entity::Circle {
            center,
            radius: circle.radius,
        });
        let points: Vec<EntityId> = on
            .iter()
            .filter_map(|placement| self.point_of(placement.snap))
            .collect();

        for point in points {
            self.constrain(Constraint::Coincident(point, id));
        }
        (center, id)
    }

    fn circle_on_diameter(&mut self, first: Placement, second: Placement, circle: ArcGeometry) {
        let circle = match (self.point_of(first.snap), self.point_of(second.snap)) {
            (Some(one_end), Some(other_end)) => {
                let (center, id) = self.circle_through(circle, &[first]);

                self.constrain(Constraint::Symmetric {
                    first: one_end,
                    second: other_end,
                    about: center,
                });
                id
            }

            _ => self.circle_through(circle, &[first, second]).1,
        };

        self.sized.push(SizedTarget::Diameter {
            at: second.position,
            entity: circle,
        });
    }

    fn arc(
        &mut self,
        center: Placement,
        start: Placement,
        end: Placement,
        counter_clockwise: bool,
    ) {
        let center_point = self.point(center);
        let start_point = self.point(start);

        self.level(center_point, start_point, start);

        let end = self.point(end);
        let (first, last) = arc_ends(counter_clockwise, start_point, end);

        self.entity(Entity::Arc {
            center: center_point,
            start: first,
            end: last,
        });
    }

    fn conic(&mut self, [start, apex, end]: [Placement; 3], rho: Rho) {
        let points = vec![self.point(start), self.point(apex), self.point(end)];
        let conic = self.entity(Entity::Spline {
            points,
            kind: SplineKind::Conic { rho: rho.value },
        });

        if let Some(value) = rho.driven_by {
            self.constrain(Constraint::Rho { conic, value });
        }
    }

    fn ellipse(&mut self, center: Placement, axis: Placement, minor_radius: f64, width_at: Point2) {
        let center_point = self.point(center);
        let major = self.point(axis);

        self.level(center_point, major, axis);

        let ellipse = self.entity(Entity::Ellipse {
            center: center_point,
            major,
            minor_radius,
        });

        self.sized.push(SizedTarget::MinorRadius {
            at: width_at,
            ellipse,
        });
    }

    fn elliptical_arc(
        &mut self,
        center: Placement,
        axis: Placement,
        minor_radius: f64,
        width_at: Point2,
        [start, end]: [Point2; 2],
    ) {
        let center_point = self.point(center);
        let major = self.point(axis);

        self.level(center_point, major, axis);

        let start = self.entity(Entity::Point(start));
        let end = self.entity(Entity::Point(end));

        let ellipse = self.entity(Entity::EllipticalArc {
            center: center_point,
            major,
            minor_radius,
            start,
            end,
        });

        self.sized.push(SizedTarget::MinorRadius {
            at: width_at,
            ellipse,
        });
    }

    fn arc_through(&mut self, center: EntityId, start: Point2, end: Point2) -> DrawnCurve {
        let start = self.entity(Entity::Point(start));
        let end = self.entity(Entity::Point(end));

        let curve = self.entity(Entity::Arc { center, start, end });
        DrawnCurve { curve, start, end }
    }

    fn free_line(&mut self, start: Point2, end: Point2) -> DrawnCurve {
        let start = self.entity(Entity::Point(start));
        let end = self.entity(Entity::Point(end));

        let curve = self.entity(Entity::Line { start, end });
        DrawnCurve { curve, start, end }
    }

    fn three_point_arc(
        &mut self,
        start: Placement,
        end: Placement,
        through: Placement,
        circular: Circular,
    ) {
        let center = self.entity(Entity::Point(circular.center));
        let start = self.point(start);
        let end = self.point(end);

        let (start, end) = arc_ends(circular.counter_clockwise, start, end);

        let arc = self.entity(Entity::Arc { center, start, end });

        if let Some(point) = self.point_of(through.snap) {
            self.constrain(Constraint::Coincident(point, arc));
        }
    }

    fn tangent_arc(
        &mut self,
        start: Placement,
        end: Placement,
        from: EntityId,
        circular: Circular,
    ) -> DrawnCurve {
        let center = self.entity(Entity::Point(circular.center));
        let start = self.point(start);
        let end = self.point(end);

        let (first, last) = arc_ends(circular.counter_clockwise, start, end);

        let arc = self.entity(Entity::Arc {
            center,
            start: first,
            end: last,
        });

        self.constrain(Constraint::Tangent(from, arc));
        DrawnCurve {
            curve: arc,
            start,
            end,
        }
    }

    fn join(&mut self, joints: [(EntityId, EntityId); 4], tangents: [(EntityId, EntityId); 4]) {
        for (point, other) in joints {
            self.constrain(Constraint::Coincident(point, other));
        }

        for (first, second) in tangents {
            self.constrain(Constraint::Tangent(first, second));
        }
    }

    fn slot(
        &mut self,
        first: Placement,
        second: Placement,
        slot: &Slot,
        width_at: Point2,
    ) -> [EntityId; 2] {
        let first_center = self.point(first);
        let second_center = self.point(second);
        let [a, b, c, d] = slot.corners();

        let second_end = self.arc_through(second_center, a, b);
        let first_end = self.arc_through(first_center, c, d);
        let top = self.free_line(b, c);
        let bottom = self.free_line(d, a);

        self.join(
            [
                (top.start, second_end.end),
                (top.end, first_end.start),
                (bottom.start, first_end.end),
                (bottom.end, second_end.start),
            ],
            [
                (top.curve, second_end.curve),
                (top.curve, first_end.curve),
                (bottom.curve, first_end.curve),
                (bottom.curve, second_end.curve),
            ],
        );
        self.constrain(Constraint::Equal(first_end.curve, second_end.curve));

        if let Some(direction) = second.snap.direction() {
            self.constrain(direction.constraint(top.curve));
        }

        self.sized.push(SizedTarget::Diameter {
            at: width_at,
            entity: first_end.curve,
        });
        [first_center, second_center]
    }

    fn centered_slot(&mut self, center: Placement, end: Placement, slot: &Slot, width_at: Point2) {
        let [mirrored, _] = slot.centers;
        let [first, second] = self.slot(Placement::free(mirrored), end, slot, width_at);
        let about = self.point(center);

        self.constrain(Constraint::Symmetric {
            first,
            second,
            about,
        });
    }

    fn arc_slot(
        &mut self,
        center: Placement,
        ends: [Placement; 2],
        slot: &ArcSlot,
        width_at: Point2,
    ) {
        let center = self.point(center);
        let [first, last] = ends;
        let [first_position, last_position] = slot.ends;

        let first_center = self.point(Placement {
            position: first_position,
            ..first
        });
        let last_center = self.point(Placement {
            position: last_position,
            ..last
        });

        self.level(center, first_center, first);
        self.level(center, last_center, last);

        let [outer_first, outer_last, inner_first, inner_last] = slot.corners();

        let outer = self.arc_through(center, outer_first, outer_last);
        let inner = self.arc_through(center, inner_first, inner_last);
        let first_end = self.arc_through(first_center, inner_first, outer_first);
        let last_end = self.arc_through(last_center, outer_last, inner_last);

        self.join(
            [
                (first_end.start, inner.start),
                (first_end.end, outer.start),
                (last_end.start, outer.end),
                (last_end.end, inner.end),
            ],
            [
                (first_end.curve, outer.curve),
                (first_end.curve, inner.curve),
                (last_end.curve, outer.curve),
                (last_end.curve, inner.curve),
            ],
        );
        self.sized.push(SizedTarget::Diameter {
            at: width_at,
            entity: first_end.curve,
        });
    }

    fn regular_polygon(&mut self, center: Placement, corners: &[Placement]) -> Option<Polygon> {
        let radius = center.position.distance(corners.first()?.position);
        let center = self.point(center);

        let circle = self.entity_as(Entity::Circle { center, radius }, true);
        let sides = self.joined_outline(corners);
        let first = *sides.first()?;

        for side in &sides {
            self.constrain(Constraint::Coincident(side.start, circle));

            if side.curve != first.curve {
                self.constrain(Constraint::Equal(first.curve, side.curve));
            }
        }
        Some(Polygon { center, first })
    }

    fn polygon(&mut self, center: Placement, corners: &[Placement]) {
        let Some(polygon) = self.regular_polygon(center, corners) else {
            return;
        };

        if let Some(corner) = corners.first() {
            self.level(polygon.center, polygon.first.start, *corner);
        }
    }

    fn polygon_around_side_middle(
        &mut self,
        center: Placement,
        middle: Placement,
        corners: &[Point2],
    ) {
        let Some(polygon) = self.regular_polygon(center, &placed_first(corners, &[])) else {
            return;
        };
        let inscribed = self.entity_as(
            Entity::Circle {
                center: polygon.center,
                radius: center.position.distance(middle.position),
            },
            true,
        );

        self.constrain(Constraint::Tangent(polygon.first.curve, inscribed));

        if let Some(point) = self.point_of(middle.snap) {
            self.constrain(Constraint::Midpoint {
                point,
                curve: polygon.first.curve,
            });
        }

        self.sized.push(SizedTarget::Radius {
            at: middle.position,
            entity: inscribed,
        });
    }

    fn polygon_on_side(
        &mut self,
        first: Placement,
        second: Placement,
        center: Point2,
        corners: &[Point2],
    ) {
        let corners = placed_first(corners, &[first, second]);
        let Some(polygon) = self.regular_polygon(Placement::free(center), &corners) else {
            return;
        };

        if let Some(direction) = second.snap.direction() {
            self.constrain(direction.constraint(polygon.first.curve));
        }
    }

    fn spline(&mut self, placed: &[Placement], kind: SplineKind) {
        let control_points: Vec<EntityId> = placed
            .iter()
            .map(|placement| self.point(*placement))
            .collect();

        for ((from, to), placement) in control_points
            .iter()
            .zip(control_points.iter().skip(1))
            .zip(placed.iter().skip(1))
        {
            self.level(*from, *to, *placement);
        }

        self.entity(Entity::Spline {
            points: control_points,
            kind,
        });
    }
}

#[cfg(test)]
mod tests {
    use caditor_geometry::{Plane, Point3, Vector3};
    use caditor_render::{View, Viewpoint};

    use super::*;
    use crate::{
        snap::tests::Scaled,
        snap_index::tests::{Counted, Random, assorted, pointers, screens},
        viewport::SketchScreen,
    };

    fn pointer(sketch: Point2) -> Pointer {
        Pointer {
            screen: Scaled(10.0).to_screen(sketch).unwrap(),
            sketch,
        }
    }

    fn whole_sort_lines(
        sketch: &Sketch,
        screen: &impl Screen,
        pointer: Vector2,
        start: Option<Vector2>,
        continued: Option<EntityId>,
    ) -> Vec<NearbyLine> {
        let mut nearby: Vec<NearbyLine> = sketch
            .entities()
            .filter_map(|(line, entity)| {
                let Entity::Line {
                    start: first,
                    end: last,
                } = entity
                else {
                    return None;
                };
                let (from, to) = sketch.line_endpoints(line)?;

                let along = (to - from).try_normalize()?;
                let length = from.distance(to);
                let (from, to) = (screen.to_screen(from)?, screen.to_screen(to)?);
                let continues = continued.is_some_and(|point| point == *first || point == *last);

                let distance = std::iter::once(pointer)
                    .chain(start)
                    .map(|at| at.distance(snap::closest_on_segment(from, to, at)))
                    .fold(f64::INFINITY, f64::min);
                let referenced = continues
                    || (from.distance(to) >= MIN_REFERENCED_LENGTH && distance <= NEARBY_REACH);

                referenced.then_some(NearbyLine {
                    distance,
                    line,
                    along,
                    length,
                    continued: continues,
                })
            })
            .collect();

        nearby.sort_by(|a, b| a.distance.total_cmp(&b.distance));
        nearby.truncate(NEARBY_LINES);
        nearby
    }

    #[test]
    fn the_nearest_lines_in_one_pass_are_those_a_full_sort_of_every_line_keeps() {
        let mut sketch = Sketch::new(caditor_geometry::Plane::XY);
        let mut seed = 5u64;

        let mut next = |span: f64| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 11) as f64 / (1u64 << 53) as f64 * span
        };

        let lines: Vec<EntityId> = (0..400)
            .map(|_| {
                let from = Point2::new(next(100.0), next(100.0));
                sketch.add_line(
                    from,
                    from + Vector2::new(next(10.0) - 5.0, next(10.0) - 5.0),
                )
            })
            .collect();
        let dot = Point2::new(50.0, 50.0);

        sketch.add_line(dot, dot);

        let screen = Scaled(10.0);

        for _ in 0..50 {
            let at = Point2::new(next(100.0), next(100.0));
            let from = Point2::new(next(100.0), next(100.0));
            let pointer = screen.to_screen(at).unwrap();
            let start = screen.to_screen(from);
            let continued = lines
                .get(5)
                .and_then(|line| sketch.entity(*line)?.points().first().copied());

            let kept = nearest_lines((&sketch, None), &screen, pointer, start, continued);

            assert_eq!(
                kept,
                whole_sort_lines(&sketch, &screen, pointer, start, continued)
            );
            assert_eq!(kept.len(), NEARBY_LINES);
        }
    }

    #[test]
    fn the_nearest_lines_found_through_the_index_are_those_of_every_line_from_every_view() {
        let sketch = assorted(9);
        let index = SnapIndex::of(&sketch);
        let mut random = Random(17);
        let ends: Vec<EntityId> = sketch
            .entities()
            .filter_map(|(_, entity)| match entity {
                Entity::Line { start, .. } => Some(*start),
                _ => None,
            })
            .collect();
        let mut kept = 0;

        for screen in screens(Point3::new(50.0, 50.0, 0.0), 160.0) {
            let spots = pointers(&screen, &sketch, &mut random);

            for (pointer, from) in spots.iter().zip(spots.iter().rev()) {
                let continued = ends
                    .get(random.next(0.0, ends.len() as f64) as usize)
                    .copied();

                for start in [None, Some(from.screen)] {
                    let indexed = nearest_lines(
                        (&sketch, Some(&index)),
                        &screen,
                        pointer.screen,
                        start,
                        continued,
                    );

                    kept += indexed.len();

                    assert_eq!(
                        indexed,
                        nearest_lines((&sketch, None), &screen, pointer.screen, start, continued)
                    );
                }
            }
        }

        assert!(kept > 1000);
    }

    #[test]
    fn the_nearest_lines_on_a_large_sketch_visit_only_what_lies_within_reach() {
        let sketch = crate::viewport::timing::large_sketch();
        let index = SnapIndex::of(&sketch);
        let viewpoint =
            Viewpoint::looking_from(Vector3::Z, Point3::new(300.0, 200.0, 0.0), 120.0).unwrap();
        let screen = SketchScreen::new(View::new(viewpoint, 1600.0, 1000.0), Plane::XY, 1.0);
        let counted = Counted::new(&screen);
        let (pointer, start) = (Vector2::new(800.0, 500.0), Vector2::new(700.0, 560.0));

        let scope = Scope::around(
            Some(&index),
            &sketch,
            &screen,
            [pointer, start].map(|probe| (probe, NEARBY_REACH)),
        );
        let indexed = nearest_lines(
            (&sketch, Some(&index)),
            &counted,
            pointer,
            Some(start),
            None,
        );
        let indexed_projections = counted.taken();
        let walked = nearest_lines((&sketch, None), &counted, pointer, Some(start), None);
        let walked_projections = counted.taken();

        assert_eq!(indexed, walked);
        assert_eq!(indexed.len(), NEARBY_LINES);
        assert!(
            scope.visited(&sketch) < sketch.entities().len() / 10,
            "{} visited",
            scope.visited(&sketch)
        );
        assert!(indexed_projections < walked_projections / 10);
    }

    #[test]
    fn a_line_started_on_an_arc_end_is_rounded_from_that_arc_through_the_index_as_by_the_walk() {
        let sketch = assorted(13);
        let index = SnapIndex::of(&sketch);
        let mut rounded = 0;

        for (id, entity) in sketch.entities() {
            let Entity::Point(at) = entity else {
                continue;
            };
            let start = Placement::snapped(Snapped {
                position: *at,
                target: Target::Point(id),
            });
            let indexed = round_under((&sketch, Some(&index)), start);

            rounded += usize::from(indexed.is_some());

            assert_eq!(indexed, round_under((&sketch, None), start));
        }

        assert_eq!(rounded, 50);
    }

    #[test]
    fn a_line_end_hovered_through_the_index_lands_where_the_whole_walk_puts_it() {
        let sketch = assorted(13);
        let index = SnapIndex::of(&sketch);
        let mut random = Random(23);
        let start = sketch
            .entities()
            .find_map(|(id, entity)| match entity {
                Entity::Point(at) => Some(Snapped {
                    position: *at,
                    target: Target::Point(id),
                }),
                _ => None,
            })
            .unwrap();
        let mut snapped = 0;

        for hold in [None, Some(Hold { grid: Some(5.0) })] {
            for screen in screens(Point3::new(50.0, 50.0, 0.0), 160.0) {
                let mut indexed = drawing_a_line(&sketch, Placement::snapped(start));
                let mut walked = drawing_a_line(&sketch, Placement::snapped(start));

                indexed.hold_snap(hold);
                walked.hold_snap(hold);

                for pointer in pointers(&screen, &sketch, &mut random) {
                    indexed.hover((&sketch, Some(&index)), &screen, Some(pointer));
                    walked.hover((&sketch, None), &screen, Some(pointer));

                    snapped += usize::from(
                        indexed
                            .hover
                            .is_some_and(|placement| placement.snap != Snap::Free),
                    );

                    assert_eq!(indexed.hover, walked.hover);
                }
            }
        }

        assert!(snapped > 500, "{snapped} snapped");
    }

    #[test]
    #[ignore = "a timing benchmark: cargo test --release -p caditor snap_costs -- --ignored --nocapture"]
    fn snap_costs_of_the_nearest_lines_on_a_large_sketch() {
        const REPEATS: u32 = 50;

        let sketch = crate::viewport::timing::large_sketch();
        let screen = Scaled(1.0);
        let pointer = screen.to_screen(Point2::new(500.0, 250.0)).unwrap();

        let started = std::time::Instant::now();

        for _ in 0..REPEATS {
            nearest_lines((&sketch, None), &screen, pointer, None, None);
        }

        eprintln!("nearest_lines: {:?} per call", started.elapsed() / REPEATS);
    }

    #[test]
    fn a_tiny_or_far_line_on_screen_is_never_a_reference_for_a_direction() {
        let mut sketch = Sketch::new(caditor_geometry::Plane::XY);

        let tiny = sketch.add_line(Point2::new(5.0, 2.0), Point2::new(6.0, 2.0));
        let far = sketch.add_line(Point2::new(200.0, 0.0), Point2::new(260.0, 30.0));
        let near = sketch.add_line(Point2::new(0.0, 8.0), Point2::new(20.0, 18.0));
        let screen = Scaled(10.0);
        let pointer = screen.to_screen(Point2::new(5.0, 0.0)).unwrap();

        let kept: Vec<EntityId> = nearest_lines((&sketch, None), &screen, pointer, None, None)
            .iter()
            .map(|nearby| nearby.line)
            .collect();

        assert_eq!(kept, vec![near]);
        assert!(!kept.contains(&tiny));
        assert!(!kept.contains(&far));
    }

    #[test]
    fn a_long_line_turns_level_only_while_its_end_is_near_the_level_on_screen() {
        let sketch = Sketch::new(caditor_geometry::Plane::XY);
        let start = Point2::new(10.0, 10.0);

        let mut drawing = drawing_a_line(&sketch, Placement::free(start));

        let close = hovered_at(&mut drawing, &sketch, Point2::new(55.0, 11.0)).unwrap();

        assert_eq!(close.snap, Snap::Aligned(Direction::Horizontal));
        assert_eq!(close.position, Point2::new(55.0, 10.0));

        let two_degrees_off = Point2::new(55.0, 10.0 + 45.0 * 2.0_f64.to_radians().tan());

        let away = hovered_at(&mut drawing, &sketch, two_degrees_off).unwrap();

        assert_eq!(away.snap, Snap::Free);
        assert_eq!(away.position, two_degrees_off);
    }

    #[test]
    fn of_lines_equally_near_the_earlier_ones_are_kept() {
        let mut sketch = Sketch::new(caditor_geometry::Plane::XY);

        let lines: Vec<EntityId> = (0..10)
            .map(|_| sketch.add_line(Point2::new(0.0, 5.0), Point2::new(10.0, 5.0)))
            .collect();
        let screen = Scaled(10.0);
        let pointer = screen.to_screen(Point2::new(5.0, 0.0)).unwrap();

        let kept = nearest_lines((&sketch, None), &screen, pointer, None, None);

        assert_eq!(
            kept.iter().map(|nearby| nearby.line).collect::<Vec<_>>(),
            lines[..NEARBY_LINES].to_vec()
        );
    }

    #[test]
    fn the_arc_runs_the_way_the_pointer_swept() {
        let center = Point2::ZERO;
        let mut sweep = Sweep::new(center, Point2::X);

        for point in [Point2::new(1.0, 0.5), Point2::Y, Point2::new(-1.0, 0.1)] {
            sweep.follow(point);
        }

        assert!(sweep.counter_clockwise());
        assert_eq!(arc_ends(sweep.counter_clockwise(), 1, 2), (1, 2));

        let mut sweep = Sweep::new(center, Point2::X);

        for point in [Point2::new(1.0, -0.5), -Point2::Y, Point2::new(-1.0, -0.1)] {
            sweep.follow(point);
        }

        assert!(!sweep.counter_clockwise());
        assert_eq!(arc_ends(sweep.counter_clockwise(), 1, 2), (2, 1));
    }

    #[test]
    fn a_sweep_past_half_a_turn_keeps_its_direction() {
        let mut sweep = Sweep::new(Point2::ZERO, Point2::X);

        for point in [Point2::Y, -Point2::X, -Point2::Y, Point2::new(0.9, -0.4)] {
            sweep.follow(point);
        }

        assert!(sweep.counter_clockwise());

        let arc = ArcGeometry::from_points(Point2::ZERO, Point2::X, Point2::new(0.9, -0.4));

        assert!(arc.sweep > 1.5 * PI);
    }

    #[test]
    fn a_typed_end_goes_the_shorter_way_round_unless_the_arc_is_reversed() {
        let mut sweep = Sweep::new(Point2::ZERO, Point2::X);

        for point in [Point2::new(0.5, 1.0), Point2::new(-1.0, 0.2)] {
            sweep.follow(point);
        }

        sweep.aim(Point2::new(0.0, -1.0));

        assert!(!sweep.counter_clockwise());

        sweep.reverse();

        assert!(sweep.counter_clockwise());

        sweep.aim(Point2::Y);

        assert!(!sweep.counter_clockwise());

        sweep.follow(Point2::new(-1.0, 0.5));

        assert!(!sweep.counter_clockwise());

        let mut half_turn = Sweep::new(Point2::ZERO, Point2::X);

        half_turn.aim(Point2::new(-1.0, 0.0));

        assert!(half_turn.counter_clockwise());

        half_turn.aim(Point2::new(-1.0, -0.0));

        assert!(half_turn.counter_clockwise());
    }

    #[test]
    fn nearly_level_lines_snap_level_within_a_few_degrees_or_pixels() {
        let screen = Scaled(10.0);
        let start = Point2::new(10.0, 10.0);

        let level = align(
            start,
            &screen,
            pointer(Point2::new(40.0, 11.0)),
            &LEVEL_AND_UPRIGHT,
        )
        .unwrap();

        assert_eq!(level.snap, Snap::Aligned(Direction::Horizontal));
        assert_eq!(level.position, Point2::new(40.0, 10.0));

        let upright = align(
            start,
            &screen,
            pointer(Point2::new(10.4, -20.0)),
            &LEVEL_AND_UPRIGHT,
        )
        .unwrap();

        assert_eq!(upright.snap, Snap::Aligned(Direction::Vertical));
        assert_eq!(upright.position, Point2::new(10.0, -20.0));

        let short = align(
            start,
            &screen,
            pointer(Point2::new(12.0, 10.5)),
            &LEVEL_AND_UPRIGHT,
        )
        .unwrap();

        assert_eq!(short.position, Point2::new(12.0, 10.0));

        assert_eq!(
            align(
                start,
                &screen,
                pointer(Point2::new(40.0, 13.0)),
                &LEVEL_AND_UPRIGHT
            ),
            None
        );
        assert_eq!(
            align(
                start,
                &screen,
                pointer(Point2::new(10.8, 10.3)),
                &LEVEL_AND_UPRIGHT
            ),
            None
        );
    }

    #[test]
    fn placing_prefers_existing_geometry_to_alignment() {
        let mut sketch = Sketch::new(caditor_geometry::Plane::XY);

        let lone = sketch.add_point(Point2::new(40.0, 10.5));
        let document = caditor_document::Document::default();
        let feature = document.transaction("Sketch").add_feature(
            "Sketch",
            caditor_document::FeatureKind::from(sketch.clone()),
        );
        let mut drawing = Drawing {
            context: Some((feature, Shape::Line(LineMode::End))),
            placed: vec![Placement::free(Point2::new(10.0, 10.0))],
            ..Drawing::default()
        };
        let screen = Scaled(10.0);

        drawing.hover(
            (&sketch, None),
            &screen,
            Some(pointer(Point2::new(40.0, 10.8))),
        );

        assert_eq!(drawing.snap_entities(), vec![lone]);

        drawing.hover(
            (&sketch, None),
            &screen,
            Some(pointer(Point2::new(30.0, 10.4))),
        );

        assert_eq!(
            drawing.hover.map(|hover| hover.snap),
            Some(Snap::Aligned(Direction::Horizontal))
        );
        assert_eq!(drawing.snap_label(&sketch).as_deref(), Some("Horizontal"));

        drawing.hover(
            (&sketch, None),
            &screen,
            Some(pointer(Point2::new(10.3, 10.2))),
        );

        assert_eq!(drawing.snap_label(&sketch).as_deref(), Some("Stop here"));

        let preview = drawing.preview(Faceting::within(0.01));

        assert_eq!(preview.curves.len(), 1);
        assert_eq!(preview.snap, Some(Point2::new(10.0, 10.0)));
    }

    fn drawing_a_line(sketch: &Sketch, start: Placement) -> Drawing {
        let document = caditor_document::Document::default();
        let feature = document.transaction("Sketch").add_feature(
            "Sketch",
            caditor_document::FeatureKind::from(sketch.clone()),
        );
        Drawing {
            context: Some((feature, Shape::Line(LineMode::End))),
            placed: vec![start],
            ..Drawing::default()
        }
    }

    fn hovered_at(drawing: &mut Drawing, sketch: &Sketch, at: Point2) -> Option<Placement> {
        hovered_on(drawing, sketch, &Scaled(10.0), at)
    }

    fn hovered_on(
        drawing: &mut Drawing,
        sketch: &Sketch,
        screen: &Scaled,
        at: Point2,
    ) -> Option<Placement> {
        let pointer = Pointer {
            screen: screen.to_screen(at)?,
            sketch: at,
        };

        drawing.hover((sketch, None), screen, Some(pointer));
        drawing.hover
    }

    #[test]
    fn a_held_snap_puts_a_line_end_on_a_grid_crossing_and_keeps_it_level_with_its_start() {
        let sketch = Sketch::new(caditor_geometry::Plane::XY);
        let mut drawing = drawing_a_line(&sketch, Placement::free(Point2::new(10.0, 10.0)));

        drawing.hold_snap(Some(Hold { grid: Some(5.0) }));

        let level = hovered_at(&mut drawing, &sketch, Point2::new(31.0, 10.8)).unwrap();

        assert_eq!(level.position, Point2::new(30.0, 10.0));
        assert_eq!(level.snap, Snap::Grid(Some(Direction::Horizontal)));
        assert_eq!(
            drawing.snap_label(&sketch).as_deref(),
            Some("On the grid, horizontal")
        );

        let slanted = hovered_at(&mut drawing, &sketch, Point2::new(31.0, 14.0)).unwrap();

        assert_eq!(slanted.position, Point2::new(30.0, 15.0));
        assert_eq!(slanted.snap, Snap::Grid(None));
        assert_eq!(drawing.snap_label(&sketch).as_deref(), Some("On the grid"));

        let preview = drawing.preview(Faceting::within(0.01));

        assert_eq!(preview.snap, Some(Point2::new(30.0, 15.0)));

        drawing.place_freely(true);

        let free = hovered_at(&mut drawing, &sketch, Point2::new(31.0, 14.0)).unwrap();

        assert_eq!(free.position, Point2::new(31.0, 14.0));
        assert_eq!(free.snap, Snap::Free);
        assert_eq!(drawing.snap_label(&sketch), None);
    }

    #[test]
    fn a_direction_turned_off_is_not_offered_but_the_others_still_are() {
        let mut sketch = Sketch::new(caditor_geometry::Plane::XY);

        let slanted = sketch.add_line(Point2::new(20.0, 20.0), Point2::new(50.0, 40.0));
        let start = Point2::new(60.0, 10.0);
        let mut drawing = drawing_a_line(&sketch, Placement::free(start));
        let mut without_horizontal = Inferences::default();

        without_horizontal.set(Inference::Horizontal, false);
        drawing.infer(without_horizontal);

        let nearly_level = hovered_at(&mut drawing, &sketch, Point2::new(90.0, 10.4)).unwrap();

        assert_eq!(nearly_level.snap, Snap::Free);
        assert_eq!(nearly_level.position, Point2::new(90.0, 10.4));
        assert_eq!(drawing.snap_label(&sketch), None);

        let upright = hovered_at(&mut drawing, &sketch, Point2::new(60.3, 40.0)).unwrap();

        assert_eq!(upright.snap, Snap::Aligned(Direction::Vertical));

        let parallel = hovered_at(&mut drawing, &sketch, Point2::new(90.0, 30.3)).unwrap();

        assert_eq!(parallel.snap, Snap::Aligned(Direction::Parallel(slanted)));

        let mut without_parallel = Inferences::default();

        without_parallel.set(Inference::Parallel, false);
        drawing.infer(without_parallel);

        let unparallel = hovered_at(&mut drawing, &sketch, Point2::new(90.0, 30.3)).unwrap();

        assert_eq!(unparallel.snap, Snap::Free);
    }

    fn crosses(a: Vector2, b: Vector2) -> f64 {
        a.normalize().perp_dot(b.normalize())
    }

    #[test]
    fn a_line_end_turns_parallel_or_perpendicular_to_a_nearby_line() {
        let mut sketch = Sketch::new(caditor_geometry::Plane::XY);

        let slanted = sketch.add_line(Point2::new(20.0, 20.0), Point2::new(50.0, 40.0));
        let start = Point2::new(60.0, 10.0);
        let mut drawing = drawing_a_line(&sketch, Placement::free(start));

        let parallel = hovered_at(&mut drawing, &sketch, Point2::new(95.0, 33.6)).unwrap();

        assert_eq!(parallel.snap, Snap::Aligned(Direction::Parallel(slanted)));
        assert!(crosses(parallel.position - start, Vector2::new(30.0, 20.0)).abs() < 1e-12);
        assert_eq!(
            drawing.snap_label(&sketch),
            Some(format!("Parallel to Line {slanted}"))
        );
        assert_eq!(drawing.snap_entities(), vec![slanted]);

        let square = hovered_at(&mut drawing, &sketch, Point2::new(35.0, 48.0)).unwrap();

        assert_eq!(
            square.snap,
            Snap::Aligned(Direction::Perpendicular(slanted))
        );
        assert!(
            (square.position - start)
                .dot(Vector2::new(30.0, 20.0))
                .abs()
                < 1e-9
        );
        assert_eq!(
            drawing.snap_label(&sketch),
            Some(format!("Perpendicular to Line {slanted}"))
        );

        let free = hovered_at(&mut drawing, &sketch, Point2::new(90.0, 33.0)).unwrap();

        assert_eq!(free.snap, Snap::Free);
        assert_eq!(drawing.snap_entities(), Vec::new());
    }

    fn length_from(start: Point2, placement: Placement) -> f64 {
        placement.position.distance(start)
    }

    #[test]
    fn a_line_end_nearly_as_long_as_a_nearby_line_takes_its_length_in_its_own_direction() {
        let mut sketch = Sketch::new(caditor_geometry::Plane::XY);

        let slanted = sketch.add_line(Point2::new(10.0, 50.0), Point2::new(28.0, 74.0));
        let start = Point2::new(60.0, 10.0);
        let mut drawing = drawing_a_line(&sketch, Placement::free(start));
        let screen = Scaled(5.0);

        let equal = hovered_on(&mut drawing, &sketch, &screen, Point2::new(81.07, 31.07)).unwrap();

        assert_eq!(equal.snap, Snap::Free);
        assert_eq!(equal.equal_to, Some(slanted));
        assert!((length_from(start, equal) - 30.0).abs() < 1e-9);
        assert!(crosses(equal.position - start, Vector2::ONE).abs() < 1e-12);
        assert_eq!(
            drawing.snap_label(&sketch),
            Some(format!("Equal length to Line {slanted}"))
        );
        assert_eq!(drawing.snap_entities(), vec![slanted]);

        let shorter = hovered_on(&mut drawing, &sketch, &screen, Point2::new(80.0, 30.0)).unwrap();

        assert_eq!(shorter.equal_to, None);
        assert_eq!(shorter.position, Point2::new(80.0, 30.0));
        assert_eq!(drawing.snap_label(&sketch), None);
        assert_eq!(drawing.snap_entities(), Vec::new());
    }

    #[test]
    fn equal_length_joins_a_direction_and_keeps_it() {
        let mut sketch = Sketch::new(caditor_geometry::Plane::XY);

        let slanted = sketch.add_line(Point2::new(10.0, 50.0), Point2::new(28.0, 74.0));
        let start = Point2::new(60.0, 10.0);
        let mut drawing = drawing_a_line(&sketch, Placement::free(start));
        let screen = Scaled(5.0);

        let upright = hovered_on(&mut drawing, &sketch, &screen, Point2::new(60.4, 39.7)).unwrap();

        assert_eq!(upright.snap, Snap::Aligned(Direction::Vertical));
        assert_eq!(upright.equal_to, Some(slanted));
        assert!(upright.position.distance(Point2::new(60.0, 40.0)) < 1e-9);
        assert_eq!(
            drawing.snap_label(&sketch),
            Some(format!("Vertical, equal length to Line {slanted}"))
        );

        let parallel = hovered_on(&mut drawing, &sketch, &screen, Point2::new(77.9, 33.9)).unwrap();

        assert_eq!(parallel.snap, Snap::Aligned(Direction::Parallel(slanted)));
        assert_eq!(parallel.equal_to, Some(slanted));
        assert!(parallel.position.distance(Point2::new(78.0, 34.0)) < 1e-9);
        assert_eq!(
            drawing.snap_label(&sketch),
            Some(format!(
                "Parallel to Line {slanted}, equal length to Line {slanted}"
            ))
        );
        assert_eq!(drawing.snap_entities(), vec![slanted, slanted]);
    }

    #[test]
    fn of_lines_about_as_long_the_one_nearest_on_screen_gives_the_length() {
        let mut sketch = Sketch::new(caditor_geometry::Plane::XY);

        let far = sketch.add_line(Point2::new(120.0, -40.0), Point2::new(150.2, -40.0));
        let near = sketch.add_line(Point2::new(10.0, 50.0), Point2::new(28.0, 74.0));
        let start = Point2::new(60.0, 10.0);
        let mut drawing = drawing_a_line(&sketch, Placement::free(start));
        let drawn = start + Vector2::ONE.normalize() * 30.2;
        let screen = Scaled(4.0);

        let equal = hovered_on(&mut drawing, &sketch, &screen, drawn).unwrap();

        assert_eq!(equal.equal_to, Some(near));
        assert!((length_from(start, equal) - 30.0).abs() < 1e-9);

        let mut farther_only = Sketch::new(caditor_geometry::Plane::XY);

        farther_only.add_line(Point2::new(120.0, -40.0), Point2::new(150.2, -40.0));

        let alone = hovered_on(&mut drawing, &farther_only, &screen, drawn).unwrap();

        assert_eq!(alone.equal_to, Some(far));
        assert!((length_from(start, alone) - 30.2).abs() < 1e-9);
    }

    #[test]
    fn equal_length_turned_off_or_a_held_length_or_heading_leaves_the_end_where_it_is() {
        let mut sketch = Sketch::new(caditor_geometry::Plane::XY);

        sketch.add_line(Point2::new(10.0, 50.0), Point2::new(28.0, 74.0));

        let start = Point2::new(60.0, 10.0);
        let near_thirty = Point2::new(81.07, 31.07);
        let mut drawing = drawing_a_line(&sketch, Placement::free(start));
        let mut without_equal = Inferences::default();

        without_equal.set(Inference::EqualLength, false);
        drawing.infer(without_equal);

        let unequal = hovered_at(&mut drawing, &sketch, near_thirty).unwrap();

        assert_eq!(unequal.equal_to, None);
        assert_eq!(unequal.position, near_thirty);

        drawing.infer(Inferences::default());
        drawing.lock_length(29.0, Vec::new()).unwrap();

        let held = hovered_at(&mut drawing, &sketch, near_thirty).unwrap();

        assert_eq!(held.equal_to, None);
        assert!((length_from(start, held) - 29.0).abs() < 1e-9);

        drawing.release_heading();
        drawing.lock_heading(45.0, Vec::new());

        let headed = hovered_at(&mut drawing, &sketch, near_thirty).unwrap();

        assert_eq!(headed.equal_to, None);
        assert!((length_from(start, headed) - 21.07 * 2.0_f64.sqrt()).abs() < 1e-9);
    }

    #[test]
    fn level_and_upright_win_over_a_nearly_level_line() {
        let mut sketch = Sketch::new(caditor_geometry::Plane::XY);

        sketch.add_line(Point2::new(10.0, 30.0), Point2::new(40.0, 31.0));

        let mut drawing = drawing_a_line(&sketch, Placement::free(Point2::new(10.0, 10.0)));

        let level = hovered_at(&mut drawing, &sketch, Point2::new(45.0, 11.0)).unwrap();

        assert_eq!(level.snap, Snap::Aligned(Direction::Horizontal));
        assert_eq!(level.position, Point2::new(45.0, 10.0));
    }

    #[test]
    fn a_chained_line_turns_square_to_the_last_but_never_continues_it() {
        let mut sketch = Sketch::new(caditor_geometry::Plane::XY);

        let last = sketch.add_line(Point2::new(10.0, 10.0), Point2::new(40.0, 30.0));
        let end = sketch.entity(last).unwrap().points()[1];
        let joined = Placement::at(Point2::new(40.0, 30.0), Snap::Target(Target::Point(end)));
        let mut drawing = drawing_a_line(&sketch, joined);

        let straight_on = hovered_at(&mut drawing, &sketch, Point2::new(70.0, 50.3)).unwrap();

        assert_eq!(straight_on.snap, Snap::Free);

        let square = hovered_at(&mut drawing, &sketch, Point2::new(20.0, 60.4)).unwrap();

        assert_eq!(square.snap, Snap::Aligned(Direction::Perpendicular(last)));
    }

    #[test]
    fn a_line_ending_on_a_curve_keeps_its_direction_where_it_crosses() {
        let mut sketch = Sketch::new(caditor_geometry::Plane::XY);

        let slanted = sketch.add_line(Point2::new(0.0, 40.0), Point2::new(70.0, 70.0));
        let mut drawing = drawing_a_line(&sketch, Placement::free(Point2::new(30.0, 10.0)));
        let crossing = 40.0 + 30.0 * 30.0 / 70.0;

        let upright = hovered_at(&mut drawing, &sketch, Point2::new(30.3, crossing + 0.2)).unwrap();

        assert_eq!(
            upright.snap,
            Snap::AlignedOn(Target::Curve(slanted), Direction::Vertical)
        );
        assert!(upright.position.distance(Point2::new(30.0, crossing)) < 1e-12);
        assert_eq!(
            drawing.snap_label(&sketch),
            Some(format!("On Line {slanted}, vertical"))
        );
        assert_eq!(drawing.snap_entities(), vec![slanted]);
        assert_eq!(
            drawing.preview(Faceting::within(0.01)).snap,
            Some(upright.position)
        );
    }

    #[test]
    fn a_point_snap_keeps_a_direction_only_where_it_already_holds() {
        let mut sketch = Sketch::new(caditor_geometry::Plane::XY);

        let level = sketch.add_point(Point2::new(40.0, 10.0));
        let off = sketch.add_point(Point2::new(10.5, 40.0));
        let mut drawing = drawing_a_line(&sketch, Placement::free(Point2::new(10.0, 10.0)));

        let held = hovered_at(&mut drawing, &sketch, Point2::new(40.3, 10.2)).unwrap();

        assert_eq!(
            held.snap,
            Snap::AlignedOn(Target::Point(level), Direction::Horizontal)
        );
        assert_eq!(
            drawing.snap_label(&sketch),
            Some(format!("On Point {level}, horizontal"))
        );

        let not_held = hovered_at(&mut drawing, &sketch, Point2::new(10.4, 40.2)).unwrap();

        assert_eq!(not_held.snap, Snap::Target(Target::Point(off)));
        assert_eq!(not_held.position, Point2::new(10.5, 40.0));
    }

    #[test]
    fn a_rectangle_corner_tracks_a_point_hovered_before() {
        let mut sketch = Sketch::new(caditor_geometry::Plane::XY);

        let guide = sketch.add_point(Point2::new(40.0, 30.0));
        let mut drawing = drawing_a_line(&sketch, Placement::free(Point2::new(10.0, 5.0)));

        drawing.context = drawing
            .context
            .map(|(feature, _)| (feature, Shape::Rectangle(RectangleMode::Corners)));
        drawing.placed.clear();

        hovered_at(&mut drawing, &sketch, Point2::new(40.0, 30.0));
        drawing.placed = vec![Placement::free(Point2::new(10.0, 5.0))];

        let corner = hovered_at(&mut drawing, &sketch, Point2::new(40.2, 60.0)).unwrap();

        assert_eq!(corner.position, Point2::new(40.0, 60.0));
        assert_eq!(
            corner.tracks.anchors().collect::<Vec<_>>(),
            vec![Target::Point(guide)]
        );
        assert_eq!(
            drawing.snap_label(&sketch),
            Some(format!("Vertical from Point {guide}"))
        );
        assert_eq!(
            drawing.preview(Faceting::within(0.01)).guides,
            vec![[Point2::new(40.0, 30.0), Point2::new(40.0, 60.0)]]
        );
    }

    #[test]
    fn a_line_end_tracks_the_middle_of_a_line_hovered_before_and_highlights_that_line() {
        let mut sketch = Sketch::new(caditor_geometry::Plane::XY);

        let base = sketch.add_line(Point2::new(10.0, 10.0), Point2::new(50.0, 30.0));
        let mut drawing = drawing_a_line(&sketch, Placement::free(Point2::ZERO));

        let middle = hovered_at(&mut drawing, &sketch, Point2::new(30.2, 20.3)).unwrap();
        let level = hovered_at(&mut drawing, &sketch, Point2::new(70.0, 20.2)).unwrap();

        assert_eq!(middle.snap, Snap::Target(Target::Midpoint(base)));
        assert_eq!(level.position, Point2::new(70.0, 20.0));
        assert_eq!(level.snap, Snap::Free);
        assert_eq!(
            level.tracks.anchors().collect::<Vec<_>>(),
            vec![Target::Midpoint(base)]
        );
        assert_eq!(
            drawing.snap_label(&sketch),
            Some(format!(
                "Horizontal from the midpoint of {}",
                sketch.entity_label(base)
            ))
        );
        assert_eq!(drawing.snap_entities(), vec![base]);
        assert_eq!(
            drawing.preview(Faceting::within(0.01)).guides,
            vec![[Point2::new(30.0, 20.0), Point2::new(70.0, 20.0)]]
        );
    }

    fn placing_points(sketch: &Sketch) -> Drawing {
        let mut drawing = drawing_a_line(sketch, Placement::free(Point2::ZERO));

        drawing.context = drawing.context.map(|(feature, _)| (feature, Shape::Point));
        drawing.placed.clear();
        drawing
    }

    fn outline_of_lines(sketch: &mut Sketch, corners: &[Point2]) -> Vec<EntityId> {
        corners
            .iter()
            .zip(corners.iter().cycle().skip(1))
            .map(|(from, to)| sketch.add_line(*from, *to))
            .collect()
    }

    fn sorted(mut entities: Vec<EntityId>) -> Vec<EntityId> {
        entities.sort_unstable();
        entities
    }

    #[test]
    fn the_centre_of_an_outline_highlights_every_piece_and_the_corners_holding_it() {
        let mut sketch = Sketch::new(caditor_geometry::Plane::XY);

        let sides = outline_of_lines(
            &mut sketch,
            &[
                Point2::new(10.0, 10.0),
                Point2::new(50.0, 10.0),
                Point2::new(50.0, 30.0),
                Point2::new(10.0, 30.0),
            ],
        );
        let mut drawing = placing_points(&sketch);

        let centre = hovered_at(&mut drawing, &sketch, Point2::new(30.2, 20.3)).unwrap();
        let Snap::Target(Target::Centre {
            corners: (first, second),
            ..
        }) = centre.snap
        else {
            panic!("the centre of the rectangle should be the snap");
        };
        let mut whole = sides.clone();

        whole.extend([first, second]);

        let on_centre = drawing.snap_entities();
        let below = hovered_at(&mut drawing, &sketch, Point2::new(30.3, -20.0)).unwrap();
        let tracking_centre = drawing.snap_entities();

        assert_eq!(sorted(on_centre), sorted(whole.clone()));
        assert_eq!(below.position, Point2::new(30.0, -20.0));
        assert_eq!(sorted(tracking_centre), sorted(whole));
    }

    #[test]
    fn the_centre_of_an_odd_outline_highlights_every_piece() {
        let mut sketch = Sketch::new(caditor_geometry::Plane::XY);

        let stray = sketch.add_line(Point2::new(0.0, 60.0), Point2::new(40.0, 60.0));
        let sides = outline_of_lines(
            &mut sketch,
            &[
                Point2::new(10.0, 10.0),
                Point2::new(40.0, 10.0),
                Point2::new(10.0, 40.0),
            ],
        );
        let mut drawing = placing_points(&sketch);

        let centre = hovered_at(&mut drawing, &sketch, Point2::new(20.2, 19.8)).unwrap();

        assert!(matches!(centre.snap, Snap::Target(Target::Centroid(_))));
        assert_eq!(sorted(drawing.snap_entities()), sorted(sides));
        assert!(!drawing.snap_entities().contains(&stray));

        drawing.leave();

        assert_eq!(drawing.snap_entities(), Vec::new());
    }

    #[test]
    fn a_line_end_near_where_it_would_touch_a_circle_lands_there_tangent() {
        let mut sketch = Sketch::new(caditor_geometry::Plane::XY);

        let circle = sketch.add_circle(Point2::ZERO, 10.0);
        let mut drawing = drawing_a_line(&sketch, Placement::free(Point2::new(20.0, 0.0)));
        let touch = Point2::new(5.0, 75.0_f64.sqrt());

        let end = hovered_at(&mut drawing, &sketch, touch + Vector2::new(0.3, 0.3)).unwrap();

        assert_eq!(end.snap, Snap::Target(Target::Tangent(circle)));
        assert!(end.position.distance(touch) < 1e-12);
        assert_eq!(
            drawing.snap_label(&sketch),
            Some(format!("Tangent to Circle {circle}"))
        );

        let on_rim = hovered_at(&mut drawing, &sketch, Point2::new(-8.0, -6.3)).unwrap();

        assert_eq!(on_rim.snap, Snap::Target(Target::Curve(circle)));
    }

    #[test]
    fn a_line_starting_on_a_circle_turns_tangent_to_it() {
        let mut sketch = Sketch::new(caditor_geometry::Plane::XY);

        let circle = sketch.add_circle(Point2::ZERO, 10.0);
        let start = Point2::new(6.0, 8.0);

        let mut drawing = drawing_a_line(
            &sketch,
            Placement::at(start, Snap::Target(Target::Curve(circle))),
        );
        let along = Vector2::new(-8.0, 6.0) / 10.0;

        let end = hovered_at(
            &mut drawing,
            &sketch,
            start + along * 30.0 + Vector2::new(0.2, 0.3),
        )
        .unwrap();

        assert_eq!(end.snap, Snap::Aligned(Direction::Tangent(circle)));
        assert!(crosses(end.position - start, along).abs() < 1e-12);
        assert_eq!(drawing.snap_entities(), vec![circle]);
    }

    #[test]
    fn the_side_of_a_circle_is_a_target_any_point_can_take() {
        let mut sketch = Sketch::new(caditor_geometry::Plane::XY);

        let circle = sketch.add_circle(Point2::new(30.0, 30.0), 10.0);
        let mut drawing = drawing_a_line(&sketch, Placement::free(Point2::ZERO));

        drawing.placed.clear();

        let right = hovered_at(&mut drawing, &sketch, Point2::new(40.3, 30.2)).unwrap();

        assert_eq!(right.position, Point2::new(40.0, 30.0));
        assert!(matches!(
            right.snap,
            Snap::Target(Target::Quadrant {
                side: snap::Side::Right,
                ..
            })
        ));
        assert_eq!(
            drawing.snap_label(&sketch),
            Some(format!("Right of Circle {circle}"))
        );
    }
}
