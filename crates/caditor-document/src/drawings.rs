use std::collections::{BTreeMap, BTreeSet};

use caditor_expression::{Dimension, EvalError, Expression, ParameterId};
use caditor_geometry::{Aabb2, Point2, Vector2, Vector3};
use caditor_kernel::{EdgeName, FaceName, MAX_SIZE};

use crate::{
    attachment::FaceAttachment,
    document::{Document, FeatureId, ParameterUser},
    drawing_fits::IsoFit,
    drawing_revisions::DrawingRevision,
    drawing_sets::DimensionSet,
    edit::{Edit, EditError, Transaction},
    tolerance,
    views::view_name,
};

pub const MAX_DRAWINGS: usize = 32;
pub const MAX_DRAWING_NAME_CHARS: usize = 60;
pub const MAX_DRAWING_BODIES: usize = 4096;
pub const MAX_SCALE_TERM: u32 = 1000;
pub const VIEW_LETTERS: [char; 23] = [
    'A', 'B', 'C', 'D', 'E', 'F', 'G', 'H', 'J', 'K', 'L', 'M', 'N', 'P', 'R', 'S', 'T', 'U', 'V',
    'W', 'X', 'Y', 'Z',
];
pub const MAX_SECTION_VIEWS: usize = VIEW_LETTERS.len();
pub const MAX_DETAIL_VIEWS: usize = VIEW_LETTERS.len();
pub const MAX_AUXILIARY_VIEWS: usize = VIEW_LETTERS.len();
pub const MIN_DETAIL_RADIUS: f64 = 0.01;
pub const MIN_CROP_SIZE: f64 = 0.01;
pub const MAX_DETAIL_EXTENT: f64 = MAX_SIZE;
pub const MAX_SECTION_OFFSET: f64 = MAX_SIZE;
pub const MAX_SECTION_STEPS: usize = 8;
pub const MIN_STEP_SPACING: f64 = 0.01;
pub const DEFAULT_ARM_ANGLE: f64 = 45.0;
pub const MAX_ARM_ANGLE: f64 = 180.0;
pub const MAX_VIEW_PLACE: f64 = 1189.0;
pub const MAX_ANNOTATIONS: usize = 512;
pub const MAX_NOTE_CHARS: usize = 200;
pub const MAX_DIMENSION_DECIMALS: u8 = 4;
pub const DEFAULT_DIMENSION_DECIMALS: u8 = 2;
pub const MAX_TEXT_OFFSET: f64 = MAX_VIEW_PLACE;
pub const MAX_DEVIATION: f64 = 100.0;
const NUMBERED_NAME: &str = "Drawing";
const ENLARGEMENT: f64 = 2.0;
const RATIO_SLACK: f64 = 1e-9;
const UPRIGHT_LEAST: f64 = 1e-6;

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub struct DrawingId(u64);

impl DrawingId {
    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum SheetSize {
    A4,
    #[default]
    A3,
    A2,
    A1,
    A0,
}

impl SheetSize {
    pub const ALL: [Self; 5] = [Self::A4, Self::A3, Self::A2, Self::A1, Self::A0];

    pub fn name(self) -> &'static str {
        match self {
            Self::A4 => "A4",
            Self::A3 => "A3",
            Self::A2 => "A2",
            Self::A1 => "A1",
            Self::A0 => "A0",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::A4 => "a4",
            Self::A3 => "a3",
            Self::A2 => "a2",
            Self::A1 => "a1",
            Self::A0 => "a0",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|size| size.key() == key)
    }

    pub fn short_and_long_sides(self) -> (f64, f64) {
        match self {
            Self::A4 => (210.0, 297.0),
            Self::A3 => (297.0, 420.0),
            Self::A2 => (420.0, 594.0),
            Self::A1 => (594.0, 841.0),
            Self::A0 => (841.0, 1189.0),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum SheetOrientation {
    #[default]
    Landscape,
    Portrait,
}

impl SheetOrientation {
    pub const ALL: [Self; 2] = [Self::Landscape, Self::Portrait];

    pub fn name(self) -> &'static str {
        match self {
            Self::Landscape => "Landscape",
            Self::Portrait => "Portrait",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Landscape => "landscape",
            Self::Portrait => "portrait",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|orientation| orientation.key() == key)
    }
}

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum Projection {
    #[default]
    FirstAngle,
    ThirdAngle,
}

impl Projection {
    pub const ALL: [Self; 2] = [Self::FirstAngle, Self::ThirdAngle];

    pub fn name(self) -> &'static str {
        match self {
            Self::FirstAngle => "First angle",
            Self::ThirdAngle => "Third angle",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::FirstAngle => "first_angle",
            Self::ThirdAngle => "third_angle",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|projection| projection.key() == key)
    }
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum StandardView {
    Front,
    Top,
    Right,
    Left,
    Isometric,
}

impl StandardView {
    pub const ALL: [Self; 5] = [
        Self::Front,
        Self::Top,
        Self::Right,
        Self::Left,
        Self::Isometric,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Front => "Front",
            Self::Top => "Top",
            Self::Right => "Right",
            Self::Left => "Left",
            Self::Isometric => "Isometric",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Front => "front",
            Self::Top => "top",
            Self::Right => "right",
            Self::Left => "left",
            Self::Isometric => "isometric",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|view| view.key() == key)
    }
}

impl StandardView {
    pub const SECTIONED: [Self; 4] = [Self::Front, Self::Top, Self::Right, Self::Left];
}

#[derive(Clone, Debug, PartialEq)]
pub enum SectionPlane {
    Yz,
    Xz,
    Xy,
    Datum(FeatureId),
    Face(FaceAttachment),
}

impl SectionPlane {
    pub const PRINCIPAL: [Self; 3] = [Self::Yz, Self::Xz, Self::Xy];
    pub const DATUM_KEY: &str = "datum";
    pub const FACE_KEY: &str = "face";

    pub fn name(&self) -> &'static str {
        match self {
            Self::Yz => "YZ plane",
            Self::Xz => "XZ plane",
            Self::Xy => "XY plane",
            Self::Datum(_) => "Datum plane",
            Self::Face(_) => "Face",
        }
    }

    pub fn axis_name(&self) -> Option<&'static str> {
        match self {
            Self::Yz => Some("X"),
            Self::Xz => Some("Y"),
            Self::Xy => Some("Z"),
            Self::Datum(_) | Self::Face(_) => None,
        }
    }

    pub fn key(&self) -> &'static str {
        match self {
            Self::Yz => "yz",
            Self::Xz => "xz",
            Self::Xy => "xy",
            Self::Datum(_) => Self::DATUM_KEY,
            Self::Face(_) => Self::FACE_KEY,
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::PRINCIPAL.into_iter().find(|plane| plane.key() == key)
    }

    pub fn datum(&self) -> Option<FeatureId> {
        match self {
            Self::Datum(datum) => Some(*datum),
            Self::Yz | Self::Xz | Self::Xy | Self::Face(_) => None,
        }
    }

    pub fn face(&self) -> Option<&FaceAttachment> {
        match self {
            Self::Face(face) => Some(face),
            Self::Yz | Self::Xz | Self::Xy | Self::Datum(_) => None,
        }
    }

    pub fn principal_normal(&self) -> Option<Vector3> {
        match self {
            Self::Yz => Some(Vector3::X),
            Self::Xz => Some(Vector3::Y),
            Self::Xy => Some(Vector3::Z),
            Self::Datum(_) | Self::Face(_) => None,
        }
    }

    pub fn may_be_edge_on_in(&self, view: StandardView) -> bool {
        match (self, view) {
            (_, StandardView::Isometric) => false,
            (Self::Datum(_) | Self::Face(_), _) => true,
            (_, StandardView::Front) => *self != Self::Xz,
            (_, StandardView::Top) => *self != Self::Xy,
            (_, StandardView::Right | StandardView::Left) => *self != Self::Yz,
        }
    }

    pub fn edge_on_in(view: StandardView) -> impl Iterator<Item = Self> {
        Self::PRINCIPAL
            .into_iter()
            .filter(move |plane| plane.may_be_edge_on_in(view))
    }

    fn look_and_up(&self, normal: Vector3) -> (Vector3, Vector3) {
        match self {
            Self::Yz => (-Vector3::X, Vector3::Z),
            Self::Xz => (Vector3::Y, Vector3::Z),
            Self::Xy => (-Vector3::Z, Vector3::Y),
            Self::Datum(_) | Self::Face(_) => (-normal, upright_across(normal)),
        }
    }
}

fn upright_across(normal: Vector3) -> Vector3 {
    let upright = Vector3::Z.reject_from(normal);

    if upright.length() > UPRIGHT_LEAST {
        upright.normalize()
    } else {
        Vector3::Y.reject_from(normal).normalize_or(Vector3::Y)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum SectionPlace {
    #[default]
    Centre,
    Offset(Expression),
}

impl SectionPlace {
    pub fn offset(millimetres: f64) -> Self {
        Self::Offset(Expression::number(millimetres))
    }

    pub fn heap_size(&self) -> usize {
        match self {
            Self::Centre => 0,
            Self::Offset(offset) => offset.heap_size(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SymmetryAxis {
    #[default]
    Vertical,
    Horizontal,
}

impl SymmetryAxis {
    pub const ALL: [Self; 2] = [Self::Vertical, Self::Horizontal];

    pub fn name(self) -> &'static str {
        match self {
            Self::Vertical => "Vertical",
            Self::Horizontal => "Horizontal",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Vertical => "vertical",
            Self::Horizontal => "horizontal",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|axis| axis.key() == key)
    }

    pub fn across(self, point: Point2) -> f64 {
        match self {
            Self::Vertical => point.x,
            Self::Horizontal => point.y,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CutHalf {
    #[default]
    High,
    Low,
}

impl CutHalf {
    pub const ALL: [Self; 2] = [Self::High, Self::Low];

    pub fn name(self, axis: SymmetryAxis) -> &'static str {
        match (self, axis) {
            (Self::High, SymmetryAxis::Vertical) => "Right",
            (Self::Low, SymmetryAxis::Vertical) => "Left",
            (Self::High, SymmetryAxis::Horizontal) => "Upper",
            (Self::Low, SymmetryAxis::Horizontal) => "Lower",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::High => "high",
            Self::Low => "low",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|half| half.key() == key)
    }

    pub fn sign(self) -> f64 {
        match self {
            Self::High => 1.0,
            Self::Low => -1.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum AxisPlace {
    #[default]
    Centre,
    At(f64),
}

impl AxisPlace {
    pub fn is_usable(self) -> bool {
        match self {
            Self::Centre => true,
            Self::At(at) => at.is_finite() && at.abs() <= MAX_DETAIL_EXTENT,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HalfSection {
    pub axis: SymmetryAxis,
    pub through: AxisPlace,
    pub cut: CutHalf,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SectionStep {
    pub at: f64,
    pub offset: Expression,
}

impl SectionStep {
    pub fn new(at: f64, millimetres: f64) -> Self {
        Self {
            at,
            offset: Expression::number(millimetres),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ArmTurn {
    #[default]
    Away,
    Toward,
}

impl ArmTurn {
    pub const ALL: [Self; 2] = [Self::Away, Self::Toward];

    pub fn name(self) -> &'static str {
        match self {
            Self::Away => "Away",
            Self::Toward => "Toward",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Away => "away",
            Self::Toward => "toward",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|turn| turn.key() == key)
    }

    pub fn sign(self) -> f64 {
        match self {
            Self::Away => 1.0,
            Self::Toward => -1.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AlignedSection {
    pub through: AxisPlace,
    pub arm: CutHalf,
    pub turn: ArmTurn,
    pub angle: Expression,
}

impl Default for AlignedSection {
    fn default() -> Self {
        Self {
            through: AxisPlace::Centre,
            arm: CutHalf::High,
            turn: ArmTurn::Away,
            angle: Expression::number(DEFAULT_ARM_ANGLE),
        }
    }
}

impl AlignedSection {
    pub fn constant_angle(&self) -> Option<f64> {
        self.angle
            .parameters()
            .is_empty()
            .then(|| {
                self.angle
                    .evaluate_as(Dimension::ANGLE, &|_| Err(EvalError::ParameterMissing))
                    .ok()
            })
            .flatten()
    }
}

pub fn usable_arm_angle(degrees: f64) -> bool {
    degrees.is_finite() && degrees > 0.0 && degrees < MAX_ARM_ANGLE
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum SectionExtent {
    #[default]
    Full,
    Half(HalfSection),
    Stepped(Vec<SectionStep>),
    Aligned(AlignedSection),
}

impl SectionExtent {
    pub fn half(&self) -> Option<HalfSection> {
        match self {
            Self::Half(half) => Some(*half),
            Self::Full | Self::Stepped(_) | Self::Aligned(_) => None,
        }
    }

    pub fn steps(&self) -> &[SectionStep] {
        match self {
            Self::Stepped(steps) => steps,
            Self::Full | Self::Half(_) | Self::Aligned(_) => &[],
        }
    }

    pub fn steps_mut(&mut self) -> &mut [SectionStep] {
        match self {
            Self::Stepped(steps) => steps,
            Self::Full | Self::Half(_) | Self::Aligned(_) => &mut [],
        }
    }

    pub fn aligned(&self) -> Option<&AlignedSection> {
        match self {
            Self::Aligned(aligned) => Some(aligned),
            Self::Full | Self::Half(_) | Self::Stepped(_) => None,
        }
    }

    pub fn heap_size(&self) -> usize {
        size_of_val(self.steps())
            + self
                .steps()
                .iter()
                .map(|step| step.offset.heap_size())
                .sum::<usize>()
            + self
                .aligned()
                .map_or(0, |aligned| aligned.angle.heap_size())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SectionView {
    pub letter: char,
    pub parent: StandardView,
    pub plane: SectionPlane,
    pub place: SectionPlace,
    pub reversed: bool,
    pub extent: SectionExtent,
}

impl SectionView {
    pub fn label(&self) -> String {
        format!("{0}\u{2013}{0}", self.letter)
    }

    pub fn offsets(&self) -> impl Iterator<Item = &Expression> {
        let place = match &self.place {
            SectionPlace::Centre => None,
            SectionPlace::Offset(offset) => Some(offset),
        };
        place
            .into_iter()
            .chain(self.extent.steps().iter().map(|step| &step.offset))
    }

    pub fn offsets_mut(&mut self) -> impl Iterator<Item = &mut Expression> {
        let place = match &mut self.place {
            SectionPlace::Centre => None,
            SectionPlace::Offset(offset) => Some(offset),
        };
        place.into_iter().chain(
            self.extent
                .steps_mut()
                .iter_mut()
                .map(|step| &mut step.offset),
        )
    }

    pub fn expressions(&self) -> impl Iterator<Item = &Expression> {
        self.offsets()
            .chain(self.extent.aligned().map(|aligned| &aligned.angle))
    }

    pub fn expressions_mut(&mut self) -> impl Iterator<Item = &mut Expression> {
        let (place, extent) = (&mut self.place, &mut self.extent);
        let place = match place {
            SectionPlace::Centre => None,
            SectionPlace::Offset(offset) => Some(offset),
        };
        let (steps, angle): (&mut [SectionStep], Option<&mut Expression>) = match extent {
            SectionExtent::Stepped(steps) => (steps, None),
            SectionExtent::Aligned(aligned) => (&mut [], Some(&mut aligned.angle)),
            SectionExtent::Full | SectionExtent::Half(_) => (&mut [], None),
        };
        place
            .into_iter()
            .chain(steps.iter_mut().map(|step| &mut step.offset))
            .chain(angle)
    }

    pub fn look_and_up(&self, normal: Vector3) -> (Vector3, Vector3) {
        let (look, up) = self.plane.look_and_up(normal);
        if self.reversed {
            (-look, up)
        } else {
            (look, up)
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AuxiliaryView {
    pub letter: char,
    pub parent: StandardView,
    pub face: FaceAttachment,
    pub partial: bool,
}

impl AuxiliaryView {
    pub fn label(&self) -> String {
        self.letter.to_string()
    }

    pub fn look_and_up(&self, normal: Vector3) -> (Vector3, Vector3) {
        let (parent_look, parent_up) = self.parent.look_and_up();
        let parent_look = parent_look.normalize_or(Vector3::Y);

        let parent_right = parent_up.cross(-parent_look).normalize_or(Vector3::X);
        let parent_up = (-parent_look).cross(parent_right);

        let across = Vector2::new(normal.dot(parent_right), normal.dot(parent_up))
            .try_normalize()
            .unwrap_or(Vector2::Y);
        let along_face = parent_right * -across.y + parent_up * across.x;

        let up = parent_look * across.y + along_face * across.x;

        (-normal, up.try_normalize().unwrap_or(parent_up))
    }
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum DrawnView {
    Standard(StandardView),
    Section(char),
    Detail(char),
    Auxiliary(char),
}

impl DrawnView {
    pub fn describe(self) -> String {
        match self {
            Self::Standard(view) => format!("{} view", view.name().to_lowercase()),
            Self::Section(letter) => format!("section view {letter}\u{2013}{letter}"),
            Self::Detail(letter) => format!("detail view {letter}"),
            Self::Auxiliary(letter) => format!("auxiliary view {letter}"),
        }
    }

    pub fn is_croppable(self) -> bool {
        !matches!(self, Self::Detail(_))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewCrop {
    pub min: Point2,
    pub max: Point2,
}

impl ViewCrop {
    pub fn spanning(one: Point2, other: Point2) -> Self {
        Self {
            min: one.min(other),
            max: one.max(other),
        }
    }

    pub fn bounds(self) -> Aabb2 {
        Aabb2::from_point(self.min).including(self.max)
    }

    pub fn is_usable(self) -> bool {
        let within = |corner: Point2| {
            corner.is_finite()
                && corner.x.abs() <= MAX_DETAIL_EXTENT
                && corner.y.abs() <= MAX_DETAIL_EXTENT
        };
        let size = self.max - self.min;

        within(self.min) && within(self.max) && size.x >= MIN_CROP_SIZE && size.y >= MIN_CROP_SIZE
    }
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum DetailParent {
    Standard(StandardView),
    Section(char),
}

impl DetailParent {
    pub fn drawn(self) -> DrawnView {
        match self {
            Self::Standard(view) => DrawnView::Standard(view),
            Self::Section(letter) => DrawnView::Section(letter),
        }
    }
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub struct ScaleRatio {
    pub sheet: u32,
    pub model: u32,
}

impl ScaleRatio {
    pub const PREFERRED: [Self; 15] = [
        Self::new(50, 1),
        Self::new(20, 1),
        Self::new(10, 1),
        Self::new(5, 1),
        Self::new(2, 1),
        Self::new(1, 1),
        Self::new(1, 2),
        Self::new(1, 5),
        Self::new(1, 10),
        Self::new(1, 20),
        Self::new(1, 50),
        Self::new(1, 100),
        Self::new(1, 200),
        Self::new(1, 500),
        Self::new(1, 1000),
    ];

    pub const fn new(sheet: u32, model: u32) -> Self {
        Self { sheet, model }
    }

    pub fn factor(self) -> f64 {
        f64::from(self.sheet) / f64::from(self.model.max(1))
    }

    pub fn label(self) -> String {
        format!("{}:{}", self.sheet, self.model)
    }

    pub fn is_usable(self) -> bool {
        (1..=MAX_SCALE_TERM).contains(&self.sheet) && (1..=MAX_SCALE_TERM).contains(&self.model)
    }

    pub fn enlarging(factor: f64) -> Self {
        let wanted = factor * ENLARGEMENT;
        Self::PREFERRED
            .into_iter()
            .rev()
            .find(|ratio| ratio.factor() >= wanted * (1.0 - RATIO_SLACK))
            .unwrap_or(Self::PREFERRED[0])
    }
}

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum DrawingScale {
    #[default]
    Fit,
    Ratio(ScaleRatio),
}

impl DrawingScale {
    pub fn label(self) -> String {
        match self {
            Self::Fit => "Fit to the sheet".to_owned(),
            Self::Ratio(ratio) => ratio.label(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum DetailScale {
    #[default]
    Enlarged,
    Ratio(ScaleRatio),
}

impl DetailScale {
    pub fn ratio_at(self, sheet_scale: f64) -> ScaleRatio {
        match self {
            Self::Enlarged => ScaleRatio::enlarging(sheet_scale),
            Self::Ratio(ratio) => ratio,
        }
    }

    pub fn label(self) -> String {
        match self {
            Self::Enlarged => "Twice the sheet scale".to_owned(),
            Self::Ratio(ratio) => ratio.label(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DetailView {
    pub letter: char,
    pub parent: DetailParent,
    pub centre: Point2,
    pub radius: f64,
    pub scale: DetailScale,
}

impl DetailView {
    pub fn label_at(&self, sheet_scale: f64) -> String {
        format!(
            "{} ({})",
            self.letter,
            self.scale.ratio_at(sheet_scale).label()
        )
    }
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub struct AnnotationId(u64);

impl AnnotationId {
    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum EdgeSpot {
    Start,
    End,
    Centre,
}

impl EdgeSpot {
    pub const ALL: [Self; 3] = [Self::Start, Self::End, Self::Centre];

    pub fn key(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::End => "end",
            Self::Centre => "centre",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|spot| spot.key() == key)
    }
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub struct EdgePoint {
    pub edge: EdgeName,
    pub spot: EdgeSpot,
}

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum DimensionDirection {
    Horizontal,
    Vertical,
    #[default]
    Aligned,
}

impl DimensionDirection {
    pub const ALL: [Self; 3] = [Self::Horizontal, Self::Vertical, Self::Aligned];

    pub fn name(self) -> &'static str {
        match self {
            Self::Horizontal => "Horizontal",
            Self::Vertical => "Vertical",
            Self::Aligned => "Aligned",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Horizontal => "horizontal",
            Self::Vertical => "vertical",
            Self::Aligned => "aligned",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|direction| direction.key() == key)
    }

    pub fn along(self, first: Point2, second: Point2) -> Option<Vector2> {
        match self {
            Self::Horizontal => Some(Vector2::X),
            Self::Vertical => Some(Vector2::Y),
            Self::Aligned => (second - first).try_normalize(),
        }
    }

    pub fn from_place(first: Point2, second: Point2, place: Point2) -> Self {
        let between = |low: f64, high: f64, at: f64| low.min(high) <= at && at <= low.max(high);
        let across = between(first.x, second.x, place.x);
        let up = between(first.y, second.y, place.y);

        match (across, up) {
            (true, false) => Self::Horizontal,
            (false, true) => Self::Vertical,
            _ => Self::Aligned,
        }
    }
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum DimensionMeasure {
    Linear {
        from: EdgePoint,
        to: EdgePoint,
        direction: DimensionDirection,
    },
    Parallel {
        first: EdgeName,
        second: EdgeName,
    },
    Radius(EdgeName),
    Diameter(EdgeName),
    Angle {
        first: EdgeName,
        second: EdgeName,
    },
    CylinderDiameter(FaceName),
}

impl DimensionMeasure {
    pub fn name(self) -> &'static str {
        match self {
            Self::Linear { direction, .. } => match direction {
                DimensionDirection::Horizontal => "Horizontal distance",
                DimensionDirection::Vertical => "Vertical distance",
                DimensionDirection::Aligned => "Distance",
            },
            Self::Parallel { .. } => "Distance between edges",
            Self::Radius(_) => "Radius",
            Self::Diameter(_) => "Diameter",
            Self::Angle { .. } => "Angle",
            Self::CylinderDiameter(_) => "Cylinder diameter",
        }
    }

    pub fn edges(self) -> Vec<EdgeName> {
        match self {
            Self::Linear { from, to, .. } => vec![from.edge, to.edge],

            Self::Parallel { first, second } | Self::Angle { first, second } => {
                vec![first, second]
            }

            Self::Radius(edge) | Self::Diameter(edge) => vec![edge],
            Self::CylinderDiameter(_) => Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DimensionTolerance {
    Symmetric(f64),
    Deviations { upper: f64, lower: f64 },
    Limits { upper: f64, lower: f64 },
    Fit { fit: IsoFit, deviations: bool },
}

impl DimensionTolerance {
    pub fn name(self) -> &'static str {
        match self {
            Self::Symmetric(_) => "Plus or minus",
            Self::Deviations { .. } => "Deviations",
            Self::Limits { .. } => "Limits",
            Self::Fit { .. } => "ISO 286 fit",
        }
    }

    pub fn is_usable_on(self, measure: &DimensionMeasure) -> bool {
        self.checked(measure).is_ok()
    }

    fn checked(self, measure: &DimensionMeasure) -> Result<(), EditError> {
        let usable = |deviation: f64| deviation.is_finite() && deviation.abs() <= MAX_DEVIATION;

        match self {
            Self::Symmetric(deviation) if !(usable(deviation) && deviation > 0.0) => {
                Err(EditError::ToleranceOutOfRange)
            }

            Self::Deviations { upper, lower } | Self::Limits { upper, lower }
                if !(usable(upper) && usable(lower)) =>
            {
                Err(EditError::ToleranceOutOfRange)
            }

            Self::Deviations { upper, lower } | Self::Limits { upper, lower } if upper <= lower => {
                Err(EditError::ToleranceReversed)
            }

            Self::Fit { .. } if matches!(measure, DimensionMeasure::Angle { .. }) => {
                Err(EditError::FitOnAngle)
            }

            Self::Symmetric(_)
            | Self::Deviations { .. }
            | Self::Limits { .. }
            | Self::Fit { .. } => Ok(()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawingDimension {
    pub id: AnnotationId,
    pub view: DrawnView,
    pub measure: DimensionMeasure,
    pub place: Point2,
    pub decimals: u8,
    pub text_offset: f64,
    pub tolerance: Option<DimensionTolerance>,
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub struct NoteLeader {
    pub view: DrawnView,
    pub edge: EdgeName,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DrawingNote {
    pub id: AnnotationId,
    pub text: String,
    pub at: Point2,
    pub leader: Option<NoteLeader>,
}

pub fn note_text(text: &str) -> String {
    let mut lines: Vec<String> = Vec::new();

    for line in text.lines() {
        let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        let repeats_gap = line.is_empty() && lines.last().is_none_or(String::is_empty);

        if !repeats_gap {
            lines.push(line);
        }
    }

    if lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    lines.join("\n")
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum CentreTarget {
    Circle(EdgeName),
    Cylinder(FaceName),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CentreMark {
    pub id: AnnotationId,
    pub view: DrawnView,
    pub target: CentreTarget,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawingCallout {
    pub id: AnnotationId,
    pub view: DrawnView,
    pub feature: FeatureId,
    pub edge: EdgeName,
    pub at: Point2,
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum Annotation {
    Dimension(AnnotationId),
    Note(AnnotationId),
    Centre(AnnotationId),
    Callout(AnnotationId),
    DimensionSet(AnnotationId),
}

impl Annotation {
    pub fn id(self) -> AnnotationId {
        match self {
            Self::Dimension(id)
            | Self::Note(id)
            | Self::Centre(id)
            | Self::Callout(id)
            | Self::DimensionSet(id) => id,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Drawing {
    pub id: DrawingId,
    pub name: String,
    pub size: SheetSize,
    pub orientation: SheetOrientation,
    pub projection: Projection,
    pub scale: DrawingScale,
    pub views: BTreeSet<StandardView>,
    pub bodies: Vec<FeatureId>,
    pub hidden_lines: bool,
    pub sections: Vec<SectionView>,
    pub details: Vec<DetailView>,
    pub auxiliaries: Vec<AuxiliaryView>,
    pub positions: BTreeMap<DrawnView, Point2>,
    pub crops: BTreeMap<DrawnView, ViewCrop>,
    pub dimensions: Vec<DrawingDimension>,
    pub notes: Vec<DrawingNote>,
    pub centres: Vec<CentreMark>,
    pub callouts: Vec<DrawingCallout>,
    pub dimension_sets: Vec<DimensionSet>,
    pub next_annotation: u64,
    pub revisions: Vec<DrawingRevision>,
}

impl Drawing {
    pub fn new(id: DrawingId, name: String) -> Self {
        Self {
            id,
            name,
            size: SheetSize::default(),
            orientation: SheetOrientation::default(),
            projection: Projection::default(),
            scale: DrawingScale::default(),
            views: [
                StandardView::Front,
                StandardView::Top,
                StandardView::Right,
                StandardView::Isometric,
            ]
            .into_iter()
            .collect(),
            bodies: Vec::new(),
            hidden_lines: true,
            sections: Vec::new(),
            details: Vec::new(),
            auxiliaries: Vec::new(),
            positions: BTreeMap::new(),
            crops: BTreeMap::new(),
            dimensions: Vec::new(),
            notes: Vec::new(),
            centres: Vec::new(),
            callouts: Vec::new(),
            dimension_sets: Vec::new(),
            next_annotation: 0,
            revisions: Vec::new(),
        }
    }

    pub fn heap_size(&self) -> usize {
        self.name.len()
            + self.views.len() * size_of::<StandardView>()
            + size_of_val(self.bodies.as_slice())
            + size_of_val(self.sections.as_slice())
            + self
                .sections
                .iter()
                .map(|section| section.place.heap_size() + section.extent.heap_size())
                .sum::<usize>()
            + size_of_val(self.details.as_slice())
            + size_of_val(self.auxiliaries.as_slice())
            + self
                .auxiliaries
                .iter()
                .map(|auxiliary| auxiliary.face.face.heap_size())
                .sum::<usize>()
            + self.positions.len() * size_of::<(DrawnView, Point2)>()
            + self.crops.len() * size_of::<(DrawnView, ViewCrop)>()
            + size_of_val(self.dimensions.as_slice())
            + size_of_val(self.notes.as_slice())
            + self.notes.iter().map(|note| note.text.len()).sum::<usize>()
            + size_of_val(self.centres.as_slice())
            + size_of_val(self.callouts.as_slice())
            + size_of_val(self.dimension_sets.as_slice())
            + self
                .dimension_sets
                .iter()
                .map(DimensionSet::heap_size)
                .sum::<usize>()
            + size_of_val(self.revisions.as_slice())
            + self
                .revisions
                .iter()
                .map(DrawingRevision::heap_size)
                .sum::<usize>()
    }

    pub fn same_content(&self, other: &Self) -> bool {
        Self {
            next_annotation: other.next_annotation,
            ..self.clone()
        } == *other
    }

    pub fn first_free_annotation(&self) -> u64 {
        self.annotation_ids()
            .map(|id| id.raw().saturating_add(1))
            .max()
            .unwrap_or(0)
            .max(self.next_annotation)
    }

    fn annotation_ids(&self) -> impl Iterator<Item = AnnotationId> + '_ {
        self.annotations().map(Annotation::id)
    }

    pub fn annotation_count(&self) -> usize {
        self.dimensions.len()
            + self.notes.len()
            + self.centres.len()
            + self.callouts.len()
            + self.dimension_sets.len()
    }

    pub fn annotations(&self) -> impl Iterator<Item = Annotation> + '_ {
        self.dimensions
            .iter()
            .map(|dimension| Annotation::Dimension(dimension.id))
            .chain(self.notes.iter().map(|note| Annotation::Note(note.id)))
            .chain(
                self.centres
                    .iter()
                    .map(|centre| Annotation::Centre(centre.id)),
            )
            .chain(
                self.callouts
                    .iter()
                    .map(|callout| Annotation::Callout(callout.id)),
            )
            .chain(
                self.dimension_sets
                    .iter()
                    .map(|set| Annotation::DimensionSet(set.id)),
            )
    }

    pub fn has_annotation(&self, annotation: Annotation) -> bool {
        match annotation {
            Annotation::Dimension(id) => self.dimension(id).is_some(),
            Annotation::Note(id) => self.note(id).is_some(),
            Annotation::Centre(id) => self.centre(id).is_some(),
            Annotation::Callout(id) => self.callout(id).is_some(),
            Annotation::DimensionSet(id) => self.dimension_set(id).is_some(),
        }
    }

    pub fn dimension_set(&self, id: AnnotationId) -> Option<&DimensionSet> {
        self.dimension_sets.iter().find(|set| set.id == id)
    }

    pub fn dimension_set_mut(&mut self, id: AnnotationId) -> Option<&mut DimensionSet> {
        self.dimension_sets.iter_mut().find(|set| set.id == id)
    }

    pub fn centre(&self, id: AnnotationId) -> Option<&CentreMark> {
        self.centres.iter().find(|centre| centre.id == id)
    }

    pub fn has_centre(&self, view: DrawnView, target: CentreTarget) -> bool {
        self.centres
            .iter()
            .any(|centre| centre.view == view && centre.target == target)
    }

    pub fn callout(&self, id: AnnotationId) -> Option<&DrawingCallout> {
        self.callouts.iter().find(|callout| callout.id == id)
    }

    pub fn callout_mut(&mut self, id: AnnotationId) -> Option<&mut DrawingCallout> {
        self.callouts.iter_mut().find(|callout| callout.id == id)
    }

    pub fn callout_features(&self) -> impl Iterator<Item = FeatureId> + '_ {
        self.callouts.iter().map(|callout| callout.feature)
    }

    pub fn dimension(&self, id: AnnotationId) -> Option<&DrawingDimension> {
        self.dimensions.iter().find(|dimension| dimension.id == id)
    }

    pub fn dimension_mut(&mut self, id: AnnotationId) -> Option<&mut DrawingDimension> {
        self.dimensions
            .iter_mut()
            .find(|dimension| dimension.id == id)
    }

    pub fn note(&self, id: AnnotationId) -> Option<&DrawingNote> {
        self.notes.iter().find(|note| note.id == id)
    }

    pub fn note_mut(&mut self, id: AnnotationId) -> Option<&mut DrawingNote> {
        self.notes.iter_mut().find(|note| note.id == id)
    }

    pub fn new_annotation_id(&mut self) -> AnnotationId {
        let id = AnnotationId::from_raw(self.first_free_annotation());

        self.next_annotation = id.raw().saturating_add(1);
        id
    }

    pub fn remove_annotation(&mut self, annotation: Annotation) {
        match annotation {
            Annotation::Dimension(id) => self.dimensions.retain(|dimension| dimension.id != id),
            Annotation::Note(id) => self.notes.retain(|note| note.id != id),
            Annotation::Centre(id) => self.centres.retain(|centre| centre.id != id),
            Annotation::Callout(id) => self.callouts.retain(|callout| callout.id != id),
            Annotation::DimensionSet(id) => self.dimension_sets.retain(|set| set.id != id),
        }
    }

    #[must_use]
    fn with_notes_tidied(mut self) -> Self {
        for note in &mut self.notes {
            note.text = note_text(&note.text);
        }
        self
    }

    fn checked_annotations(&self) -> Result<(), EditError> {
        let count = self.annotation_count();

        if count > MAX_ANNOTATIONS {
            return Err(EditError::DrawingTooManyAnnotations {
                name: self.name.clone(),
                annotations: count,
            });
        }

        let ids: Vec<AnnotationId> = self.annotation_ids().collect();

        for (index, id) in ids.iter().enumerate() {
            if ids.iter().take(index).any(|other| other == id) {
                return Err(EditError::AnnotationIdRepeated(id.raw()));
            }
        }

        let in_reach =
            |at: Point2, reach: f64| at.is_finite() && at.x.abs() <= reach && at.y.abs() <= reach;

        for dimension in &self.dimensions {
            if !in_reach(dimension.place, MAX_DETAIL_EXTENT)
                || !dimension.text_offset.is_finite()
                || dimension.text_offset.abs() > MAX_TEXT_OFFSET
            {
                return Err(EditError::DimensionPlaceOutOfRange);
            }

            if dimension.decimals > MAX_DIMENSION_DECIMALS {
                return Err(EditError::DimensionDecimals(dimension.decimals));
            }

            if let Some(tolerance) = dimension.tolerance {
                tolerance.checked(&dimension.measure)?;
            }
        }

        for set in &self.dimension_sets {
            set.checked()?;
        }

        if self
            .callouts
            .iter()
            .any(|callout| !in_reach(callout.at, MAX_VIEW_PLACE))
        {
            return Err(EditError::CalloutPlaceOutOfRange);
        }

        for note in &self.notes {
            let length = note.text.chars().count();

            if length == 0 {
                return Err(EditError::DrawingNoteEmpty);
            }

            if length > MAX_NOTE_CHARS {
                return Err(EditError::DrawingNoteTooLong { length });
            }

            if !in_reach(note.at, MAX_VIEW_PLACE) {
                return Err(EditError::DrawingNotePlaceOutOfRange);
            }
        }
        Ok(())
    }

    pub fn has_view(&self, view: DrawnView) -> bool {
        match view {
            DrawnView::Standard(standard) => self.views.contains(&standard),
            DrawnView::Section(letter) => self.section(letter).is_some(),
            DrawnView::Detail(letter) => self.detail(letter).is_some(),
            DrawnView::Auxiliary(letter) => self.auxiliary(letter).is_some(),
        }
    }

    pub fn position(&self, view: DrawnView) -> Option<Point2> {
        self.positions.get(&view).copied()
    }

    pub fn crop(&self, view: DrawnView) -> Option<ViewCrop> {
        self.crops.get(&view).copied()
    }

    #[must_use]
    fn without_strays(mut self) -> Self {
        let positions = std::mem::take(&mut self.positions);
        let crops = std::mem::take(&mut self.crops);

        self.positions = positions
            .into_iter()
            .filter(|(view, _)| self.has_view(*view))
            .collect();
        self.crops = crops
            .into_iter()
            .filter(|(view, _)| self.has_view(*view))
            .collect();
        self
    }

    fn checked_positions(&self) -> Result<(), EditError> {
        let usable = |at: &Point2| {
            at.is_finite() && at.x.abs() <= MAX_VIEW_PLACE && at.y.abs() <= MAX_VIEW_PLACE
        };

        match self.positions.iter().find(|(_, at)| !usable(at)) {
            Some((view, _)) => Err(EditError::ViewPlaceOutOfRange {
                view: view.describe(),
            }),
            None => Ok(()),
        }
    }

    fn checked_crops(&self) -> Result<(), EditError> {
        for (view, crop) in &self.crops {
            if let DrawnView::Detail(letter) = view {
                return Err(EditError::DetailCropped { letter: *letter });
            }

            if !crop.is_usable() {
                return Err(EditError::CropOutOfRange {
                    view: view.describe(),
                });
            }
        }
        Ok(())
    }

    pub fn section(&self, letter: char) -> Option<&SectionView> {
        self.sections
            .iter()
            .find(|section| section.letter == letter)
    }

    pub fn section_mut(&mut self, letter: char) -> Option<&mut SectionView> {
        self.sections
            .iter_mut()
            .find(|section| section.letter == letter)
    }

    pub fn detail(&self, letter: char) -> Option<&DetailView> {
        self.details.iter().find(|detail| detail.letter == letter)
    }

    pub fn detail_mut(&mut self, letter: char) -> Option<&mut DetailView> {
        self.details
            .iter_mut()
            .find(|detail| detail.letter == letter)
    }

    pub fn auxiliary(&self, letter: char) -> Option<&AuxiliaryView> {
        self.auxiliaries
            .iter()
            .find(|auxiliary| auxiliary.letter == letter)
    }

    pub fn auxiliary_mut(&mut self, letter: char) -> Option<&mut AuxiliaryView> {
        self.auxiliaries
            .iter_mut()
            .find(|auxiliary| auxiliary.letter == letter)
    }

    pub fn letter_taken(&self, letter: char) -> bool {
        self.section(letter).is_some()
            || self.detail(letter).is_some()
            || self.auxiliary(letter).is_some()
    }

    pub fn unused_letter(&self) -> Option<char> {
        VIEW_LETTERS
            .into_iter()
            .find(|letter| !self.letter_taken(*letter))
    }

    pub fn new_section(&self) -> Option<SectionView> {
        let letter = self.unused_letter()?;
        let parent = StandardView::SECTIONED
            .into_iter()
            .find(|view| self.views.contains(view))
            .unwrap_or(StandardView::Front);
        let plane = SectionPlane::edge_on_in(parent).next()?;
        Some(SectionView {
            letter,
            parent,
            plane,
            place: SectionPlace::Centre,
            reversed: false,
            extent: SectionExtent::Full,
        })
    }

    pub fn default_detail_parent(&self) -> DetailParent {
        let standard = StandardView::ALL
            .into_iter()
            .find(|view| self.views.contains(view))
            .unwrap_or(StandardView::Front);
        DetailParent::Standard(standard)
    }

    pub fn new_detail(
        &self,
        parent: DetailParent,
        centre: Point2,
        radius: f64,
    ) -> Option<DetailView> {
        Some(DetailView {
            letter: self.unused_letter()?,
            parent,
            centre,
            radius,
            scale: DetailScale::Enlarged,
        })
    }

    fn checked_letters(&self) -> Result<(), EditError> {
        if self.sections.len() > MAX_SECTION_VIEWS {
            return Err(EditError::DrawingTooManySections {
                name: self.name.clone(),
                sections: self.sections.len(),
            });
        }

        if self.details.len() > MAX_DETAIL_VIEWS {
            return Err(EditError::DrawingTooManyDetails {
                name: self.name.clone(),
                details: self.details.len(),
            });
        }

        if self.auxiliaries.len() > MAX_AUXILIARY_VIEWS {
            return Err(EditError::DrawingTooManyAuxiliaries {
                name: self.name.clone(),
                auxiliaries: self.auxiliaries.len(),
            });
        }

        let letters = self
            .sections
            .iter()
            .map(|section| section.letter)
            .chain(self.details.iter().map(|detail| detail.letter))
            .chain(self.auxiliaries.iter().map(|auxiliary| auxiliary.letter));

        for (index, letter) in letters.clone().enumerate() {
            if !VIEW_LETTERS.contains(&letter) {
                return Err(EditError::ViewLetterUnusable(letter));
            }

            if letters.clone().take(index).any(|other| other == letter) {
                return Err(EditError::ViewLetterRepeated(letter));
            }
        }
        Ok(())
    }

    fn checked_details(&self) -> Result<(), EditError> {
        for detail in &self.details {
            let letter = detail.letter;

            if let DetailParent::Section(parent) = detail.parent
                && self.section(parent).is_none()
            {
                return Err(EditError::DetailParentMissing { letter, parent });
            }

            let centre_usable = detail.centre.is_finite()
                && detail.centre.x.abs() <= MAX_DETAIL_EXTENT
                && detail.centre.y.abs() <= MAX_DETAIL_EXTENT;
            let radius_usable = detail.radius.is_finite()
                && (MIN_DETAIL_RADIUS..=MAX_DETAIL_EXTENT).contains(&detail.radius);

            if !(centre_usable && radius_usable) {
                return Err(EditError::DetailOutOfRange { letter });
            }

            if let DetailScale::Ratio(ratio) = detail.scale
                && !ratio.is_usable()
            {
                return Err(EditError::DetailScaleOutOfRange {
                    letter,
                    sheet: ratio.sheet,
                    model: ratio.model,
                });
            }
        }
        Ok(())
    }

    fn checked_auxiliaries(&self) -> Result<(), EditError> {
        match self
            .auxiliaries
            .iter()
            .find(|auxiliary| !StandardView::SECTIONED.contains(&auxiliary.parent))
        {
            Some(auxiliary) => Err(EditError::AuxiliaryParentUnusable {
                letter: auxiliary.letter,
                view: auxiliary.parent.name(),
            }),
            None => Ok(()),
        }
    }

    pub fn auxiliary_parent(&self, normal: Vector3) -> Option<StandardView> {
        let seen: Vec<StandardView> = StandardView::SECTIONED
            .into_iter()
            .filter(|view| tolerance::perpendicular(normal, view.look_and_up().0))
            .collect();

        seen.iter()
            .find(|view| self.views.contains(view))
            .or_else(|| seen.first())
            .copied()
    }

    pub fn new_auxiliary(&self, face: FaceAttachment, normal: Vector3) -> Option<AuxiliaryView> {
        Some(AuxiliaryView {
            letter: self.unused_letter()?,
            parent: self.auxiliary_parent(normal)?,
            face,
            partial: false,
        })
    }

    fn checked_sections(&self, document: &Document) -> Result<(), EditError> {
        for section in &self.sections {
            let letter = section.letter;

            if !section.plane.may_be_edge_on_in(section.parent) {
                return Err(EditError::SectionPlaneFacesParent {
                    letter,
                    plane: section.plane.name(),
                    view: section.parent.name(),
                });
            }

            if section
                .extent
                .half()
                .is_some_and(|half| !half.through.is_usable())
            {
                return Err(EditError::SectionAxisOutOfRange { letter });
            }

            match &section.extent {
                SectionExtent::Stepped(steps) => checked_steps(letter, steps)?,
                SectionExtent::Aligned(aligned) => checked_aligned(letter, aligned)?,
                SectionExtent::Full | SectionExtent::Half(_) => {}
            }

            if section.expressions().any(|offset| {
                offset
                    .parameters()
                    .into_iter()
                    .any(|id| document.parameter(id).is_none())
            }) {
                return Err(EditError::MissingParameter);
            }
        }
        Ok(())
    }

    fn parameters(&self) -> impl Iterator<Item = ParameterId> + '_ {
        self.sections
            .iter()
            .flat_map(SectionView::expressions)
            .flat_map(Expression::parameters)
    }
}

fn checked_aligned(letter: char, aligned: &AlignedSection) -> Result<(), EditError> {
    if !aligned.through.is_usable() {
        return Err(EditError::SectionArmAxisOutOfRange { letter });
    }

    if aligned.angle.parameters().is_empty()
        && !aligned.constant_angle().is_some_and(usable_arm_angle)
    {
        return Err(EditError::SectionArmAngleOutOfRange { letter });
    }
    Ok(())
}

fn checked_steps(letter: char, steps: &[SectionStep]) -> Result<(), EditError> {
    if steps.is_empty() {
        return Err(EditError::SectionWithoutSteps { letter });
    }

    if steps.len() > MAX_SECTION_STEPS {
        return Err(EditError::SectionTooManySteps {
            letter,
            steps: steps.len(),
        });
    }

    if steps
        .iter()
        .any(|step| !step.at.is_finite() || step.at.abs() > MAX_DETAIL_EXTENT)
    {
        return Err(EditError::SectionStepOutOfRange { letter });
    }

    if steps
        .iter()
        .zip(steps.iter().skip(1))
        .any(|(before, after)| after.at - before.at < MIN_STEP_SPACING)
    {
        return Err(EditError::SectionStepsOutOfOrder { letter });
    }
    Ok(())
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drawings {
    pub drawings: Vec<Drawing>,
    pub next_id: u64,
}

fn same_name(left: &str, right: &str) -> bool {
    left.to_lowercase() == right.to_lowercase()
}

pub fn drawing_name(text: &str) -> String {
    view_name(text)
}

impl Drawings {
    pub fn is_empty(&self) -> bool {
        self.drawings.is_empty()
    }

    pub fn get(&self, id: DrawingId) -> Option<&Drawing> {
        self.drawings.iter().find(|drawing| drawing.id == id)
    }

    pub fn get_mut(&mut self, id: DrawingId) -> Option<&mut Drawing> {
        self.drawings.iter_mut().find(|drawing| drawing.id == id)
    }

    pub fn is_taken(&self, name: &str, besides: Option<DrawingId>) -> bool {
        self.drawings
            .iter()
            .any(|drawing| Some(drawing.id) != besides && same_name(&drawing.name, name))
    }

    pub fn unused_name(&self) -> String {
        (self.drawings.len() + 1..)
            .map(|number| format!("{NUMBERED_NAME} {number}"))
            .find(|name| !self.is_taken(name, None))
            .unwrap_or_else(|| NUMBERED_NAME.to_owned())
    }

    pub fn first_free_id(&self) -> u64 {
        self.drawings
            .iter()
            .map(|drawing| drawing.id.raw().saturating_add(1))
            .max()
            .unwrap_or(0)
            .max(self.next_id)
    }

    pub fn bodies(&self) -> impl Iterator<Item = FeatureId> + '_ {
        self.drawings
            .iter()
            .flat_map(|drawing| drawing.bodies.iter().copied())
    }

    pub fn callout_features(&self) -> impl Iterator<Item = FeatureId> + '_ {
        self.drawings.iter().flat_map(Drawing::callout_features)
    }

    pub fn section_datums(&self) -> impl Iterator<Item = FeatureId> + '_ {
        self.drawings
            .iter()
            .flat_map(|drawing| &drawing.sections)
            .filter_map(|section| section.plane.datum())
    }

    pub fn section_face_bodies(&self) -> impl Iterator<Item = FeatureId> + '_ {
        self.drawings
            .iter()
            .flat_map(|drawing| &drawing.sections)
            .filter_map(|section| section.plane.face())
            .map(|face| face.body)
    }

    pub fn auxiliary_bodies(&self) -> impl Iterator<Item = FeatureId> + '_ {
        self.drawings
            .iter()
            .flat_map(|drawing| &drawing.auxiliaries)
            .map(|auxiliary| auxiliary.face.body)
    }

    pub fn same_content(&self, other: &Self) -> bool {
        self.drawings.len() == other.drawings.len()
            && self
                .drawings
                .iter()
                .zip(&other.drawings)
                .all(|(drawing, other)| drawing.same_content(other))
    }

    #[must_use]
    pub fn normalized(self) -> Self {
        Self {
            drawings: self
                .drawings
                .into_iter()
                .map(|drawing| {
                    Drawing {
                        name: drawing_name(&drawing.name),
                        ..drawing
                    }
                    .without_strays()
                    .with_notes_tidied()
                    .with_revisions_tidied()
                })
                .collect(),
            next_id: self.next_id,
        }
    }

    pub fn heap_size(&self) -> usize {
        self.drawings
            .iter()
            .map(|drawing| size_of::<Drawing>() + drawing.heap_size())
            .sum()
    }

    pub fn parameters(&self) -> impl Iterator<Item = ParameterId> + '_ {
        self.drawings.iter().flat_map(Drawing::parameters)
    }

    pub(crate) fn checked(self, document: &Document) -> Result<Self, EditError> {
        let drawings = self.normalized();

        if drawings.drawings.len() > MAX_DRAWINGS {
            return Err(EditError::TooManyDrawings);
        }

        for (index, drawing) in drawings.drawings.iter().enumerate() {
            let length = drawing.name.chars().count();

            if length == 0 {
                return Err(EditError::DrawingNameEmpty);
            }

            if length > MAX_DRAWING_NAME_CHARS {
                return Err(EditError::DrawingNameTooLong { length });
            }

            let earlier = drawings.drawings.iter().take(index);

            if earlier
                .clone()
                .any(|other| same_name(&other.name, &drawing.name))
            {
                return Err(EditError::DrawingNameTaken(drawing.name.clone()));
            }

            if earlier.clone().any(|other| other.id == drawing.id) {
                return Err(EditError::DrawingIdRepeated(drawing.id.raw()));
            }

            if drawing.bodies.len() > MAX_DRAWING_BODIES {
                return Err(EditError::DrawingTooManyBodies {
                    name: drawing.name.clone(),
                    bodies: drawing.bodies.len(),
                });
            }

            if let DrawingScale::Ratio(ratio) = drawing.scale
                && !ratio.is_usable()
            {
                return Err(EditError::DrawingScaleOutOfRange {
                    sheet: ratio.sheet,
                    model: ratio.model,
                });
            }

            drawing.checked_letters()?;
            drawing.checked_sections(document)?;
            drawing.checked_details()?;
            drawing.checked_auxiliaries()?;
            drawing.checked_positions()?;
            drawing.checked_crops()?;
            drawing.checked_annotations()?;
            drawing.checked_revisions()?;
        }
        Ok(drawings)
    }
}

impl Document {
    pub(crate) fn drawing_user_ids(&self, parameter: ParameterId) -> Vec<ParameterUser> {
        self.drawings()
            .drawings
            .iter()
            .filter(|drawing| drawing.parameters().any(|used| used == parameter))
            .map(|drawing| ParameterUser::Drawing(drawing.id))
            .collect()
    }

    pub(crate) fn drawing_users(&self, parameter: ParameterId) -> Vec<String> {
        self.drawing_user_ids(parameter)
            .into_iter()
            .filter_map(|user| self.drawing_user_name(user))
            .collect()
    }

    pub fn drawing_user_name(&self, user: ParameterUser) -> Option<String> {
        match user {
            ParameterUser::Drawing(id) => self.drawing(id).map(|drawing| drawing.name.clone()),
            ParameterUser::Parameter(_)
            | ParameterUser::Feature(_)
            | ParameterUser::Configuration(_)
            | ParameterUser::Configurations => None,
        }
    }

    pub fn drawings(&self) -> &Drawings {
        &self.drawings
    }

    pub fn drawing(&self, id: DrawingId) -> Option<&Drawing> {
        self.drawings.get(id)
    }

    fn drawings_changed(&self, label: &str, drawings: Drawings) -> Result<Transaction, EditError> {
        let transaction = Transaction::single(
            label,
            Edit::SetDrawings {
                drawings: Box::new(drawings),
            },
        );

        self.check(&transaction)?;
        Ok(transaction)
    }

    pub fn adding_drawing(
        &self,
        bodies: Vec<FeatureId>,
    ) -> Result<(Transaction, DrawingId), EditError> {
        let mut drawings = self.drawings().clone();

        let id = DrawingId::from_raw(drawings.first_free_id());
        let mut drawing = Drawing::new(id, drawings.unused_name());

        drawing.bodies = bodies;
        drawings.drawings.push(drawing);
        drawings.next_id = id.raw().saturating_add(1);

        let transaction = self.drawings_changed("New drawing", drawings)?;
        Ok((transaction, id))
    }

    pub fn changing_drawing(
        &self,
        id: DrawingId,
        label: &str,
        change: impl FnOnce(&mut Drawing),
    ) -> Result<Transaction, EditError> {
        let mut drawings = self.drawings().clone();

        let drawing = drawings.get_mut(id).ok_or(EditError::MissingDrawing)?;

        change(drawing);
        self.drawings_changed(label, drawings)
    }

    pub fn adding_section_view(&self, id: DrawingId) -> Result<(Transaction, char), EditError> {
        let mut drawings = self.drawings().clone();

        let drawing = drawings.get_mut(id).ok_or(EditError::MissingDrawing)?;
        let section = drawing
            .new_section()
            .ok_or_else(|| EditError::DrawingTooManySections {
                name: drawing.name.clone(),
                sections: drawing.sections.len().saturating_add(1),
            })?;
        let letter = section.letter;

        drawing.sections.push(section);

        let transaction = self.drawings_changed("New section view", drawings)?;
        Ok((transaction, letter))
    }

    pub fn adding_detail_view(
        &self,
        id: DrawingId,
        parent: DetailParent,
        centre: Point2,
        radius: f64,
    ) -> Result<(Transaction, char), EditError> {
        let mut drawings = self.drawings().clone();

        let drawing = drawings.get_mut(id).ok_or(EditError::MissingDrawing)?;
        let detail = drawing.new_detail(parent, centre, radius).ok_or_else(|| {
            EditError::DrawingTooManyDetails {
                name: drawing.name.clone(),
                details: drawing.details.len().saturating_add(1),
            }
        })?;
        let letter = detail.letter;

        drawing.details.push(detail);

        let transaction = self.drawings_changed("New detail view", drawings)?;
        Ok((transaction, letter))
    }

    pub fn adding_auxiliary_view(
        &self,
        id: DrawingId,
        face: FaceAttachment,
        normal: Vector3,
    ) -> Result<(Transaction, char), EditError> {
        let mut drawings = self.drawings().clone();

        let drawing = drawings.get_mut(id).ok_or(EditError::MissingDrawing)?;

        if drawing.auxiliary_parent(normal).is_none() {
            return Err(EditError::AuxiliaryFaceSeenFaceOn);
        }

        let auxiliary = drawing.new_auxiliary(face, normal).ok_or_else(|| {
            EditError::DrawingTooManyAuxiliaries {
                name: drawing.name.clone(),
                auxiliaries: drawing.auxiliaries.len().saturating_add(1),
            }
        })?;
        let letter = auxiliary.letter;

        drawing.auxiliaries.push(auxiliary);

        let transaction = self.drawings_changed("New auxiliary view", drawings)?;
        Ok((transaction, letter))
    }

    pub fn deleting_drawing(&self, id: DrawingId) -> Result<Transaction, EditError> {
        let mut drawings = self.drawings().clone();

        let before = drawings.drawings.len();

        drawings.drawings.retain(|drawing| drawing.id != id);

        if drawings.drawings.len() == before {
            return Err(EditError::MissingDrawing);
        }
        self.drawings_changed("Delete drawing", drawings)
    }
}
