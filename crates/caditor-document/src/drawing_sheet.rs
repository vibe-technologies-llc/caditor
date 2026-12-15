use std::collections::{BTreeMap, BTreeSet};

use caditor_geometry::{Aabb2, Plane, Point2, Point3, Vector2, Vector3, larger};
use caditor_lettering::{Alignment, Style, lettered};

use crate::{
    drawing_dimensions::SheetAnnotation,
    drawing_revisions::{DrawingRevision, RevisionField},
    drawings::{
        DetailView, Drawing, DrawingScale, DrawnView, Projection, ScaleRatio, SectionView,
        SheetOrientation, SheetSize, StandardView,
    },
    properties::ModelProperties,
    tolerance,
};

pub const VIEW_GAP: f64 = 15.0;
pub const TITLE_BLOCK_WIDTH: f64 = 180.0;
pub const TITLE_BLOCK_HEIGHT: f64 = 36.0;
const TITLE_ROW: f64 = 9.0;
const VIEW_AREA_PADDING: f64 = 5.0;
const FILING_MARGIN: f64 = 20.0;
const NARROW_MARGIN: f64 = 10.0;
const WIDE_MARGIN: f64 = 20.0;
const CENTRING_MARK: f64 = 5.0;
const CAPTION_HEIGHT: f64 = 1.8;
const VALUE_HEIGHT: f64 = 3.5;
const TITLE_HEIGHT: f64 = 5.0;
const SMALLEST_TEXT: f64 = 2.0;
const CELL_INSET: f64 = 1.5;
const CAPTION_INSET: f64 = 1.0;
const CAPTION_GAP: f64 = 1.0;
const ESTIMATED_WIDTH_PER_HEIGHT: f64 = 0.75;
const ESTIMATED_LINE_PITCH_PER_HEIGHT: f64 = 1.6;
const SYMBOL_DIAMETER: f64 = 5.0;
const SYMBOL_LENGTH: f64 = 5.0;
const SYMBOL_GAP: f64 = 2.5;
const ELLIPSIS: char = '…';
pub const SECTION_LETTER_HEIGHT: f64 = 5.0;
const SECTION_LABEL_GAP: f64 = 3.0;
const SECTION_LABEL_ROOM: f64 = SECTION_LETTER_HEIGHT + SECTION_LABEL_GAP;
const CUTTING_OVERSHOOT: f64 = 4.0;
const CUTTING_END: f64 = 6.0;
const ARROW_LENGTH: f64 = 8.0;
const ARROW_HEAD_LENGTH: f64 = 3.0;
const ARROW_HEAD_HALF_WIDTH: f64 = 1.0;
const LETTER_GAP: f64 = 2.0;
pub const ALIGN_SNAP: f64 = 3.0;
const ALIGNED_SLACK: f64 = 1e-6;
const AREA_SLACK: f64 = 1e-9;
const STILL: f64 = 1e-12;
pub const REVISION_ROW: f64 = 6.0;
pub const REVISION_TEXT_HEIGHT: f64 = 2.5;
const REVISION_COLUMNS: [(RevisionField, f64); 4] = [
    (RevisionField::Mark, 15.0),
    (RevisionField::Description, 95.0),
    (RevisionField::Date, 30.0),
    (RevisionField::Approved, 40.0),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextAnchor {
    Start,
    Middle,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SheetText {
    pub at: Point2,
    pub height: f64,
    pub content: String,
    pub anchor: TextAnchor,
    pub angle: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SheetMark {
    Line(Point2, Point2),
    Circle {
        center: Point2,
        radius: f64,
    },
    Arc {
        center: Point2,
        radius: f64,
        start: f64,
        end: f64,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TitleFields {
    pub title: String,
    pub part_number: String,
    pub revision: String,
    pub author: String,
    pub organisation: String,
    pub drawing: String,
}

impl TitleFields {
    pub fn of(properties: &ModelProperties, model_name: &str, drawing: &Drawing) -> Self {
        let title = if properties.title.is_empty() {
            model_name.to_owned()
        } else {
            properties.title.clone()
        };
        Self {
            title,
            part_number: properties.part_number.clone(),
            revision: drawing
                .newest_revision()
                .map_or_else(|| properties.revision.clone(), |newest| newest.mark.clone()),
            author: properties.author.clone(),
            organisation: properties.organisation.clone(),
            drawing: drawing.name.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CutStep {
    pub boundary: Plane,
    pub cutting: Plane,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CutArm {
    pub axis: Point3,
    pub leg: Vector3,
    pub arm: Vector3,
    pub look: Vector3,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SheetCut {
    pub plane: Plane,
    pub half: Option<Plane>,
    pub steps: Vec<CutStep>,
    pub arm: Option<CutArm>,
}

impl From<Plane> for SheetCut {
    fn from(plane: Plane) -> Self {
        Self {
            plane,
            half: None,
            steps: Vec::new(),
            arm: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CuttingLine {
    pub letter: char,
    pub chain: Vec<Point2>,
    pub ends: Vec<(Point2, Point2)>,
}

impl CuttingLine {
    pub fn chain_segments(&self) -> impl Iterator<Item = (Point2, Point2)> + '_ {
        self.chain
            .iter()
            .copied()
            .zip(self.chain.iter().skip(1).copied())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacedView {
    pub view: DrawnView,
    pub origin: Point2,
    pub scale: f64,
    pub extent: Aabb2,
}

impl PlacedView {
    pub fn new(view: DrawnView, origin: Point2, scale: f64, bounds: Aabb2) -> Self {
        let on_sheet = |point: Point2| origin + point * scale;
        Self {
            view,
            origin,
            scale,
            extent: Aabb2::from_point(on_sheet(bounds.min())).including(on_sheet(bounds.max())),
        }
    }

    pub fn on_sheet(&self, point: Point2) -> Point2 {
        self.origin + point * self.scale
    }

    fn shifted(self, by: Vector2) -> Self {
        Self {
            origin: self.origin + by,
            extent: Aabb2::from_point(self.extent.min() + by).including(self.extent.max() + by),
            ..self
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Projected {
    pub letter: char,
    pub parent: StandardView,
    pub along: Vector2,
    pub aligned: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewMovement {
    Free,
    Across,
    Up,
}

impl ViewMovement {
    fn of(view: DrawnView, front_drawn: bool) -> Self {
        match view {
            DrawnView::Standard(StandardView::Top) if front_drawn => Self::Up,

            DrawnView::Standard(StandardView::Right | StandardView::Left) if front_drawn => {
                Self::Across
            }

            _ => Self::Free,
        }
    }

    pub fn allowed(self, by: Vector2) -> Vector2 {
        match self {
            Self::Free => by,
            Self::Across => Vector2::new(by.x, 0.0),
            Self::Up => Vector2::new(0.0, by.y),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SheetPlan {
    pub width: f64,
    pub height: f64,
    pub frame: Aabb2,
    pub view_area: Aabb2,
    pub layout_area: Aabb2,
    pub marks: Vec<SheetMark>,
    pub texts: Vec<SheetText>,
    pub views: Vec<PlacedView>,
    pub cutting: Vec<CuttingLine>,
    pub unmarked: Vec<char>,
    pub projected: Vec<Projected>,
    pub scale: ScaleRatio,
    pub fits: bool,
    pub annotations: Vec<SheetAnnotation>,
    pub revision_table: Option<Aabb2>,
}

impl SheetPlan {
    pub fn placed(&self, view: DrawnView) -> Option<&PlacedView> {
        self.views.iter().find(|placed| placed.view == view)
    }

    fn front_drawn(&self) -> bool {
        self.placed(DrawnView::Standard(StandardView::Front))
            .is_some()
    }

    pub fn movement(&self, view: DrawnView) -> ViewMovement {
        ViewMovement::of(view, self.front_drawn())
    }

    fn position_of(&self, centre: Point2) -> Point2 {
        let half = self.view_area.size() / 2.0;
        (centre - self.view_area.center()).clamp(-half, half)
    }

    pub fn projection(&self, letter: char) -> Option<&Projected> {
        self.projected
            .iter()
            .find(|projected| projected.letter == letter)
    }

    fn snapped(&self, view: DrawnView, centre: Point2) -> Point2 {
        let DrawnView::Auxiliary(letter) = view else {
            return centre;
        };
        let (Some(projected), Some(placed)) = (self.projection(letter), self.placed(view)) else {
            return centre;
        };
        let Some(parent) = self.placed(DrawnView::Standard(projected.parent)) else {
            return centre;
        };

        let across = projected.along.perp();
        let on_line = parent.origin + (placed.extent.center() - placed.origin);

        let off = (centre - on_line).dot(across);

        if off.abs() <= ALIGN_SNAP {
            centre - across * off
        } else {
            centre
        }
    }

    pub fn moved(&self, drawing: &mut Drawing, view: DrawnView, by: Vector2) {
        let Some(placed) = self.placed(view) else {
            return;
        };
        let by = self.movement(view).allowed(by);

        let centre = self.snapped(view, placed.extent.center() + by);

        drawing.positions.insert(view, self.position_of(centre));

        let carried: Vec<StandardView> = match view {
            DrawnView::Standard(StandardView::Front) => vec![
                StandardView::Front,
                StandardView::Top,
                StandardView::Right,
                StandardView::Left,
            ],
            DrawnView::Standard(standard) => vec![standard],
            DrawnView::Section(_) | DrawnView::Detail(_) | DrawnView::Auxiliary(_) => Vec::new(),
        };

        for projected in &self.projected {
            let auxiliary = DrawnView::Auxiliary(projected.letter);

            if carried.contains(&projected.parent)
                && let Some(placed) = self.placed(auxiliary)
                && drawing.positions.contains_key(&auxiliary)
            {
                let at = self.position_of(placed.extent.center() + by);

                drawing.positions.insert(auxiliary, at);
            }
        }

        if view != DrawnView::Standard(StandardView::Front) {
            return;
        }

        for aligned in [StandardView::Top, StandardView::Right, StandardView::Left] {
            let aligned = DrawnView::Standard(aligned);

            if let Some(placed) = self.placed(aligned)
                && drawing.positions.contains_key(&aligned)
            {
                let at = self.position_of(placed.extent.center() + by);

                drawing.positions.insert(aligned, at);
            }
        }
    }
}

pub fn sheet_size(size: SheetSize, orientation: SheetOrientation) -> (f64, f64) {
    let (short, long) = size.short_and_long_sides();
    match orientation {
        SheetOrientation::Landscape => (long, short),
        SheetOrientation::Portrait => (short, long),
    }
}

fn frame_of(size: SheetSize, width: f64, height: f64) -> Aabb2 {
    let margin = match size {
        SheetSize::A0 | SheetSize::A1 => WIDE_MARGIN,
        SheetSize::A2 | SheetSize::A3 | SheetSize::A4 => NARROW_MARGIN,
    };
    Aabb2::from_point(Point2::new(FILING_MARGIN.max(margin), margin))
        .including(Point2::new(width - margin, height - margin))
}

fn rectangle(marks: &mut Vec<SheetMark>, bounds: Aabb2) {
    let (low, high) = (bounds.min(), bounds.max());

    let corners = [
        low,
        Point2::new(high.x, low.y),
        high,
        Point2::new(low.x, high.y),
    ];

    for (index, corner) in corners.iter().enumerate() {
        let next = corners
            .get((index + 1) % corners.len())
            .copied()
            .unwrap_or(low);

        marks.push(SheetMark::Line(*corner, next));
    }
}

fn centring_marks(marks: &mut Vec<SheetMark>, width: f64, height: f64, frame: Aabb2) {
    let (low, high) = (frame.min(), frame.max());
    let middle = Point2::new(width / 2.0, height / 2.0);

    marks.push(SheetMark::Line(
        Point2::new(middle.x, 0.0),
        Point2::new(middle.x, low.y + CENTRING_MARK),
    ));
    marks.push(SheetMark::Line(
        Point2::new(middle.x, height),
        Point2::new(middle.x, high.y - CENTRING_MARK),
    ));
    marks.push(SheetMark::Line(
        Point2::new(0.0, middle.y),
        Point2::new(low.x + CENTRING_MARK, middle.y),
    ));
    marks.push(SheetMark::Line(
        Point2::new(width, middle.y),
        Point2::new(high.x - CENTRING_MARK, middle.y),
    ));
}

pub fn text_width(content: &str, height: f64) -> f64 {
    let per_height = lettered(content, Style::default(), Alignment::Left).map_or_else(
        |_| ESTIMATED_WIDTH_PER_HEIGHT * content.chars().count() as f64,
        |laid| laid.width,
    );
    height * per_height
}

pub fn line_pitch(height: f64) -> f64 {
    let per_height = lettered("\n", Style::default(), Alignment::Left)
        .map_or(ESTIMATED_LINE_PITCH_PER_HEIGHT, |laid| laid.line_pitch);
    height * per_height
}

fn fitted_text(content: &str, height: f64, room: f64) -> (String, f64) {
    if text_width(content, height) <= room {
        return (content.to_owned(), height);
    }

    let shrunk = (room / text_width(content, 1.0)).max(SMALLEST_TEXT);

    if text_width(content, shrunk) <= room {
        return (content.to_owned(), shrunk);
    }

    let characters: Vec<char> = content.chars().collect();
    let cut = (0..characters.len())
        .rev()
        .map(|kept| {
            let kept: String = characters.iter().take(kept).collect();
            format!("{}{ELLIPSIS}", kept.trim_end())
        })
        .find(|cut| text_width(cut, shrunk) <= room)
        .unwrap_or_else(|| ELLIPSIS.to_string());
    (cut, shrunk)
}

struct Cell {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    caption: &'static str,
    value: String,
    value_height: f64,
}

fn cell_texts(texts: &mut Vec<SheetText>, origin: Point2, cell: &Cell, room_taken: f64) {
    let left = origin.x + cell.x + CELL_INSET;
    let top = origin.y + cell.y + cell.height;

    texts.push(SheetText {
        at: Point2::new(left, top - CAPTION_INSET - CAPTION_HEIGHT),
        height: CAPTION_HEIGHT,
        content: cell.caption.to_owned(),
        anchor: TextAnchor::Start,
        angle: 0.0,
    });

    if cell.value.is_empty() {
        return;
    }

    let room = cell.width - 2.0 * CELL_INSET - room_taken;
    let (content, height) = fitted_text(&cell.value, cell.value_height, room);
    let below_caption = cell.height - CELL_INSET - CAPTION_INSET - CAPTION_HEIGHT - CAPTION_GAP;

    let baseline = origin.y + cell.y + CELL_INSET + ((below_caption - height) / 2.0).max(0.0);

    texts.push(SheetText {
        at: Point2::new(left, baseline),
        height,
        content,
        anchor: TextAnchor::Start,
        angle: 0.0,
    });
}

fn projection_symbol(
    marks: &mut Vec<SheetMark>,
    projection: Projection,
    right: f64,
    middle_y: f64,
) {
    let big = SYMBOL_DIAMETER / 2.0;
    let small = big / 2.0;
    let width = SYMBOL_LENGTH + SYMBOL_GAP + SYMBOL_DIAMETER;
    let left = right - width;

    let (cone_left, circles_center_x) = match projection {
        Projection::FirstAngle => (left, right - big),
        Projection::ThirdAngle => (left + SYMBOL_DIAMETER + SYMBOL_GAP, left + big),
    };
    let cone_right = cone_left + SYMBOL_LENGTH;

    let corners = [
        Point2::new(cone_left, middle_y - small),
        Point2::new(cone_right, middle_y - big),
        Point2::new(cone_right, middle_y + big),
        Point2::new(cone_left, middle_y + small),
    ];

    for (index, corner) in corners.iter().enumerate() {
        let next = corners
            .get((index + 1) % corners.len())
            .copied()
            .unwrap_or(*corner);

        marks.push(SheetMark::Line(*corner, next));
    }

    let center = Point2::new(circles_center_x, middle_y);

    marks.push(SheetMark::Circle {
        center,
        radius: big,
    });
    marks.push(SheetMark::Circle {
        center,
        radius: small,
    });
}

fn title_block(
    marks: &mut Vec<SheetMark>,
    texts: &mut Vec<SheetText>,
    frame: Aabb2,
    fields: &TitleFields,
    drawing: &Drawing,
    scale: ScaleRatio,
) {
    let origin = Point2::new(frame.max().x - TITLE_BLOCK_WIDTH, frame.min().y);
    let block = Aabb2::from_point(origin)
        .including(origin + Vector2::new(TITLE_BLOCK_WIDTH, TITLE_BLOCK_HEIGHT));

    rectangle(marks, block);

    let at = |x: f64, y: f64| origin + Vector2::new(x, y);
    let rules = [
        (at(0.0, TITLE_ROW), at(TITLE_BLOCK_WIDTH, TITLE_ROW)),
        (
            at(0.0, 2.0 * TITLE_ROW),
            at(TITLE_BLOCK_WIDTH, 2.0 * TITLE_ROW),
        ),
        (
            at(110.0, 3.0 * TITLE_ROW),
            at(TITLE_BLOCK_WIDTH, 3.0 * TITLE_ROW),
        ),
        (at(30.0, 0.0), at(30.0, TITLE_ROW)),
        (at(55.0, 0.0), at(55.0, TITLE_ROW)),
        (at(110.0, 0.0), at(110.0, TITLE_ROW)),
        (at(140.0, 0.0), at(140.0, TITLE_ROW)),
        (at(70.0, TITLE_ROW), at(70.0, 2.0 * TITLE_ROW)),
        (at(130.0, TITLE_ROW), at(130.0, 2.0 * TITLE_ROW)),
        (at(110.0, 2.0 * TITLE_ROW), at(110.0, TITLE_BLOCK_HEIGHT)),
    ];

    marks.extend(rules.map(|(from, to)| SheetMark::Line(from, to)));

    let cell = |x, y, width, height, caption, value: &str, value_height| Cell {
        x,
        y,
        width,
        height,
        caption,
        value: value.to_owned(),
        value_height,
    };
    let symbol_room = SYMBOL_LENGTH + SYMBOL_GAP + SYMBOL_DIAMETER + CELL_INSET;
    let cells = [
        cell(0.0, 18.0, 110.0, 18.0, "Title", &fields.title, TITLE_HEIGHT),
        cell(
            110.0,
            27.0,
            70.0,
            9.0,
            "Part number",
            &fields.part_number,
            VALUE_HEIGHT,
        ),
        cell(
            110.0,
            18.0,
            70.0,
            9.0,
            "Revision",
            &fields.revision,
            VALUE_HEIGHT,
        ),
        cell(
            0.0,
            9.0,
            70.0,
            9.0,
            "Organisation",
            &fields.organisation,
            VALUE_HEIGHT,
        ),
        cell(
            70.0,
            9.0,
            60.0,
            9.0,
            "Drawn by",
            &fields.author,
            VALUE_HEIGHT,
        ),
        cell(
            130.0,
            9.0,
            50.0,
            9.0,
            "Drawing",
            &fields.drawing,
            VALUE_HEIGHT,
        ),
        cell(0.0, 0.0, 30.0, 9.0, "Scale", &scale.label(), VALUE_HEIGHT),
        cell(
            30.0,
            0.0,
            25.0,
            9.0,
            "Size",
            drawing.size.name(),
            VALUE_HEIGHT,
        ),
        cell(110.0, 0.0, 30.0, 9.0, "Units", "mm", VALUE_HEIGHT),
        cell(140.0, 0.0, 40.0, 9.0, "Sheet", "1 / 1", VALUE_HEIGHT),
    ];

    for cell in &cells {
        cell_texts(texts, origin, cell, 0.0);
    }

    let projection = cell(
        55.0,
        0.0,
        55.0,
        9.0,
        "Projection",
        drawing.projection.name(),
        VALUE_HEIGHT * 0.8,
    );

    cell_texts(texts, origin, &projection, symbol_room);
    projection_symbol(
        marks,
        drawing.projection,
        origin.x + 110.0 - CELL_INSET,
        origin.y + (TITLE_ROW - CAPTION_HEIGHT) / 2.0,
    );
}

pub fn revision_table_height(revisions: usize) -> f64 {
    if revisions == 0 {
        return 0.0;
    }
    REVISION_ROW * revisions.saturating_add(1) as f64
}

fn revision_row(
    texts: &mut Vec<SheetText>,
    left: f64,
    bottom: f64,
    cell: impl Fn(RevisionField) -> String,
) {
    let mut x = left;

    for (field, width) in REVISION_COLUMNS {
        let value = cell(field);

        if !value.is_empty() {
            let (content, height) =
                fitted_text(&value, REVISION_TEXT_HEIGHT, width - 2.0 * CELL_INSET);

            texts.push(SheetText {
                at: Point2::new(x + CELL_INSET, bottom + (REVISION_ROW - height) / 2.0),
                height,
                content,
                anchor: TextAnchor::Start,
                angle: 0.0,
            });
        }

        x += width;
    }
}

fn revision_table(
    marks: &mut Vec<SheetMark>,
    texts: &mut Vec<SheetText>,
    frame: Aabb2,
    revisions: &[DrawingRevision],
) -> Option<Aabb2> {
    if revisions.is_empty() {
        return None;
    }

    let left = frame.max().x - TITLE_BLOCK_WIDTH;
    let right = frame.max().x;
    let base = frame.min().y + TITLE_BLOCK_HEIGHT;
    let top = base + revision_table_height(revisions.len());

    let at = |x: f64, y: f64| Point2::new(x, y);

    marks.push(SheetMark::Line(at(left, base), at(left, top)));
    marks.push(SheetMark::Line(at(left, top), at(right, top)));
    marks.push(SheetMark::Line(at(right, top), at(right, base)));

    for row in 1..=revisions.len() {
        let y = base + REVISION_ROW * row as f64;

        marks.push(SheetMark::Line(at(left, y), at(right, y)));
    }

    let mut x = left;

    for (_, width) in REVISION_COLUMNS.iter().take(REVISION_COLUMNS.len() - 1) {
        x += width;
        marks.push(SheetMark::Line(at(x, base), at(x, top)));
    }

    revision_row(texts, left, base, |field| field.caption().to_owned());

    for (row, revision) in revisions.iter().enumerate() {
        let bottom = base + REVISION_ROW * (row + 1) as f64;

        revision_row(texts, left, bottom, |field| revision.get(field).to_owned());
    }
    Some(Aabb2::from_point(at(left, base)).including(at(right, top)))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Column {
    Left,
    Middle,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Row {
    Upper,
    Middle,
    Lower,
}

fn cell_of(view: StandardView, projection: Projection) -> (Column, Row) {
    match (view, projection) {
        (StandardView::Front, _) => (Column::Middle, Row::Middle),
        (StandardView::Top, Projection::FirstAngle) => (Column::Middle, Row::Lower),
        (StandardView::Top, Projection::ThirdAngle) => (Column::Middle, Row::Upper),
        (StandardView::Right, Projection::FirstAngle)
        | (StandardView::Left, Projection::ThirdAngle) => (Column::Left, Row::Middle),
        (StandardView::Right, Projection::ThirdAngle)
        | (StandardView::Left, Projection::FirstAngle) => (Column::Right, Row::Middle),
        (StandardView::Isometric, _) => (Column::Right, Row::Upper),
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Span {
    aligned: Option<(f64, f64)>,
    free: f64,
}

impl Span {
    fn align(&mut self, low: f64, high: f64) {
        self.aligned = Some(match self.aligned {
            Some((from, to)) => (from.min(low), to.max(high)),
            None => (low, high),
        });
    }

    fn length(&self) -> f64 {
        let aligned = self.aligned.map_or(0.0, |(low, high)| high - low);
        aligned.max(self.free)
    }
}

#[derive(Clone, Copy, Debug)]
enum SideKind {
    Section(char),
    Auxiliary(char),
    Detail(DetailView),
}

struct SideView {
    kind: SideKind,
    bounds: Aabb2,
}

impl SideView {
    fn view(&self) -> DrawnView {
        match self.kind {
            SideKind::Section(letter) => DrawnView::Section(letter),
            SideKind::Auxiliary(letter) => DrawnView::Auxiliary(letter),
            SideKind::Detail(detail) => DrawnView::Detail(detail.letter),
        }
    }

    fn scale(&self, sheet: f64) -> f64 {
        match self.kind {
            SideKind::Section(_) | SideKind::Auxiliary(_) => sheet,
            SideKind::Detail(detail) => detail.scale.ratio_at(sheet).factor(),
        }
    }

    fn label(&self, sheet: f64) -> Option<String> {
        match self.kind {
            SideKind::Section(letter) => Some(format!("{letter}\u{2013}{letter}")),
            SideKind::Auxiliary(_) => None,
            SideKind::Detail(detail) => Some(detail.label_at(sheet)),
        }
    }
}

struct SideColumn {
    views: Vec<SideView>,
}

impl SideColumn {
    fn of(
        drawing: &Drawing,
        extents: &BTreeMap<DrawnView, Aabb2>,
        columned: &BTreeSet<char>,
    ) -> Self {
        let sections = drawing.sections.iter().filter_map(|section| {
            let bounds = *extents.get(&DrawnView::Section(section.letter))?;
            Some(SideView {
                kind: SideKind::Section(section.letter),
                bounds,
            })
        });
        let auxiliaries = drawing
            .auxiliaries
            .iter()
            .filter(|auxiliary| columned.contains(&auxiliary.letter))
            .filter_map(|auxiliary| {
                let bounds = *extents.get(&DrawnView::Auxiliary(auxiliary.letter))?;
                Some(SideView {
                    kind: SideKind::Auxiliary(auxiliary.letter),
                    bounds,
                })
            });
        let details = drawing.details.iter().filter_map(|detail| {
            let bounds = *extents.get(&DrawnView::Detail(detail.letter))?;
            Some(SideView {
                kind: SideKind::Detail(*detail),
                bounds,
            })
        });
        Self {
            views: sections.chain(auxiliaries).chain(details).collect(),
        }
    }

    fn width(&self, sheet: f64) -> f64 {
        self.views
            .iter()
            .map(|view| view.bounds.size().x * view.scale(sheet))
            .fold(0.0, larger)
    }

    fn height(&self, sheet: f64) -> f64 {
        self.views
            .iter()
            .map(|view| view.bounds.size().y * view.scale(sheet))
            .sum()
    }

    fn fixed_height(&self) -> f64 {
        let count = self.views.len() as f64;
        count * SECTION_LABEL_ROOM + VIEW_GAP * (count - 1.0).max(0.0)
    }

    fn total_height(&self, sheet: f64) -> f64 {
        self.height(sheet) + self.fixed_height()
    }
}

struct Grid {
    columns: BTreeMap<Column, Span>,
    rows: BTreeMap<Row, Span>,
    side: SideColumn,
}

impl Grid {
    fn of(
        drawing: &Drawing,
        extents: &BTreeMap<DrawnView, Aabb2>,
        columned: &BTreeSet<char>,
    ) -> Self {
        let mut grid = Self {
            columns: BTreeMap::new(),
            rows: BTreeMap::new(),
            side: SideColumn::of(drawing, extents, columned),
        };

        for view in &drawing.views {
            let Some(bounds) = extents.get(&DrawnView::Standard(*view)) else {
                continue;
            };
            let (column, row) = cell_of(*view, drawing.projection);
            let (low, high) = (bounds.min(), bounds.max());
            let column = grid.columns.entry(column).or_default();
            let row = grid.rows.entry(row).or_default();
            if *view == StandardView::Isometric {
                column.free = column.free.max(high.x - low.x);
                row.free = row.free.max(high.y - low.y);
            } else {
                column.align(low.x, high.x);
                row.align(low.y, high.y);
            }
        }
        grid
    }

    fn lengths<Key>(spans: &BTreeMap<Key, Span>) -> (f64, f64) {
        let total = spans.values().map(Span::length).sum::<f64>();
        let gaps = VIEW_GAP * spans.len().saturating_sub(1) as f64;
        (total, gaps)
    }

    fn is_empty(&self) -> bool {
        self.columns.is_empty() && self.rows.is_empty() && self.side.views.is_empty()
    }

    fn joining_gap(&self) -> f64 {
        if self.columns.is_empty() || self.side.views.is_empty() {
            0.0
        } else {
            VIEW_GAP
        }
    }

    fn fits(&self, area: Aabb2, scale: f64) -> bool {
        let (across, across_gaps) = Self::lengths(&self.columns);
        let (down, down_gaps) = Self::lengths(&self.rows);
        let size = area.size();
        let slack = 1e-9 * (1.0 + size.x.max(size.y));

        let wide = across * scale + self.side.width(scale) + across_gaps + self.joining_gap();
        wide <= size.x + slack
            && down * scale + down_gaps <= size.y + slack
            && self.side.total_height(scale) <= size.y + slack
    }
}

fn chosen_scale(drawing: &Drawing, grid: &Grid, area: Aabb2) -> (ScaleRatio, bool) {
    match drawing.scale {
        DrawingScale::Ratio(ratio) => (ratio, grid.fits(area, ratio.factor())),

        DrawingScale::Fit => {
            if grid.is_empty() {
                return (ScaleRatio::new(1, 1), true);
            }

            let fitting = ScaleRatio::PREFERRED
                .into_iter()
                .find(|ratio| grid.fits(area, ratio.factor()));
            match fitting {
                Some(ratio) => (ratio, true),

                None => {
                    let smallest = ScaleRatio::PREFERRED
                        .last()
                        .copied()
                        .unwrap_or(ScaleRatio::new(1, 1));
                    (smallest, false)
                }
            }
        }
    }
}

fn starts<Key: Copy + Ord>(
    spans: &BTreeMap<Key, Span>,
    scale: f64,
    from: f64,
) -> BTreeMap<Key, f64> {
    let mut at = from;
    let mut placed = BTreeMap::new();

    for (key, span) in spans {
        placed.insert(*key, at);
        at += span.length() * scale + VIEW_GAP;
    }
    placed
}

fn placed_side(column: &SideColumn, left: f64, center_y: f64, sheet_scale: f64) -> Vec<PlacedView> {
    let width = column.width(sheet_scale);
    let mut top = center_y + column.total_height(sheet_scale) / 2.0;
    let mut views = Vec::new();

    for side in &column.views {
        let scale = side.scale(sheet_scale);
        let size = side.bounds.size() * scale;
        let middle = left + width / 2.0;

        let view_top = top - SECTION_LABEL_ROOM;
        let origin = Point2::new(
            middle - size.x / 2.0 - side.bounds.min().x * scale,
            view_top - size.y - side.bounds.min().y * scale,
        );

        views.push(PlacedView::new(side.view(), origin, scale, side.bounds));
        top = view_top - size.y - VIEW_GAP;
    }
    views
}

fn side_labels(
    column: &SideColumn,
    views: &[PlacedView],
    sheet_scale: f64,
    marking: &mut Marking<'_>,
) {
    for side in &column.views {
        let Some(placed) = views.iter().find(|placed| placed.view == side.view()) else {
            continue;
        };

        if let Some(label) = side.label(sheet_scale) {
            marking.label(placed.extent, label);
        }

        if let SideKind::Detail(detail) = side.kind {
            marking.marks.push(SheetMark::Circle {
                center: placed.on_sheet(detail.centre),
                radius: detail.radius * placed.scale,
            });
        }
    }
}

fn by_hand(drawing: &Drawing, area: Aabb2, views: &mut [PlacedView]) {
    let half = area.size() / 2.0;
    let wanted = |view: DrawnView| {
        drawing
            .position(view)
            .map(|at| area.center() + at.clamp(-half, half))
    };
    let front_view = DrawnView::Standard(StandardView::Front);

    let front_shift = views
        .iter()
        .find(|placed| placed.view == front_view)
        .map(|front| wanted(front_view).map_or(Vector2::ZERO, |at| at - front.extent.center()));

    for placed in views.iter_mut() {
        let centre = placed.extent.center();
        let at = wanted(placed.view);
        let carried = front_shift.unwrap_or(Vector2::ZERO);

        let shift = match ViewMovement::of(placed.view, front_shift.is_some()) {
            ViewMovement::Free => at.map_or(Vector2::ZERO, |at| at - centre),
            ViewMovement::Up => Vector2::new(carried.x, at.map_or(carried.y, |at| at.y - centre.y)),

            ViewMovement::Across => {
                Vector2::new(at.map_or(carried.x, |at| at.x - centre.x), carried.y)
            }
        };

        *placed = placed.shifted(shift);
    }
}

fn placed_views(
    drawing: &Drawing,
    extents: &BTreeMap<DrawnView, Aabb2>,
    grid: &Grid,
    areas: &Areas,
    scale: f64,
) -> Vec<PlacedView> {
    let (across, across_gaps) = Grid::lengths(&grid.columns);
    let (down, down_gaps) = Grid::lengths(&grid.rows);

    let width = across * scale + across_gaps;
    let height = down * scale + down_gaps;
    let total = width + grid.joining_gap() + grid.side.width(scale);
    let center = areas.layout.center();

    let grid_left = center.x - total / 2.0;
    let lefts = starts(&grid.columns, scale, grid_left);
    let tops = starts(&grid.rows, scale, 0.0);
    let top = center.y + height / 2.0;
    let mut views = Vec::new();

    for view in &drawing.views {
        let Some(bounds) = extents.get(&DrawnView::Standard(*view)) else {
            continue;
        };
        let (column, row) = cell_of(*view, drawing.projection);

        let (Some(column_span), Some(row_span), Some(left), Some(down_from_top)) = (
            grid.columns.get(&column),
            grid.rows.get(&row),
            lefts.get(&column),
            tops.get(&row),
        ) else {
            continue;
        };
        let cell_width = column_span.length() * scale;
        let cell_height = row_span.length() * scale;

        let bottom = top - down_from_top - cell_height;
        let origin = if *view == StandardView::Isometric {
            let cell_center = Point2::new(left + cell_width / 2.0, bottom + cell_height / 2.0);
            cell_center - bounds.center() * scale
        } else {
            let (low_x, high_x) = column_span.aligned.unwrap_or((0.0, 0.0));
            let (low_y, high_y) = row_span.aligned.unwrap_or((0.0, 0.0));
            Point2::new(
                left + (cell_width - (high_x - low_x) * scale) / 2.0 - low_x * scale,
                bottom + (cell_height - (high_y - low_y) * scale) / 2.0 - low_y * scale,
            )
        };

        views.push(PlacedView::new(
            DrawnView::Standard(*view),
            origin,
            scale,
            *bounds,
        ));
    }

    views.extend(placed_side(
        &grid.side,
        grid_left + width + grid.joining_gap(),
        center.y,
        scale,
    ));
    by_hand(drawing, areas.placing, &mut views);
    views
}

struct Areas {
    layout: Aabb2,
    placing: Aabb2,
}

struct Marking<'a> {
    marks: &'a mut Vec<SheetMark>,
    texts: &'a mut Vec<SheetText>,
}

impl Marking<'_> {
    fn label(&mut self, extent: Aabb2, content: String) {
        self.texts.push(SheetText {
            at: Point2::new(
                extent.center().x,
                extent.max().y + SECTION_LABEL_GAP + SECTION_LETTER_HEIGHT / 2.0,
            ),
            height: SECTION_LETTER_HEIGHT,
            content,
            anchor: TextAnchor::Middle,
            angle: 0.0,
        });
    }

    fn arrow(&mut self, tip: Point2, pointing: Vector2, letter: char) {
        let tail = tip - pointing * ARROW_LENGTH;
        let head = tip - pointing * ARROW_HEAD_LENGTH;
        let side = pointing.perp() * ARROW_HEAD_HALF_WIDTH;

        self.marks.push(SheetMark::Line(tail, tip));
        self.marks.push(SheetMark::Line(head + side, tip));
        self.marks.push(SheetMark::Line(head - side, tip));
        self.texts.push(SheetText {
            at: tail - pointing * (LETTER_GAP + SECTION_LETTER_HEIGHT / 2.0),
            height: SECTION_LETTER_HEIGHT,
            content: letter.to_string(),
            anchor: TextAnchor::Middle,
            angle: 0.0,
        });
    }
}

struct Trace {
    through: Point2,
    along: Vector2,
    low: f64,
    high: f64,
}

impl Trace {
    fn turn(&self, half: &Plane, frame: &Plane, parent_look: Vector3) -> Option<(f64, bool)> {
        let normal = half.normal();

        if !tolerance::perpendicular(normal, parent_look) {
            return None;
        }

        let toward = Vector2::new(frame.x_axis().dot(normal), frame.y_axis().dot(normal));
        let facing = self.along.dot(toward);

        if facing.abs() <= STILL {
            return None;
        }

        let at = (frame.to_local(half.origin()) - self.through).dot(toward) / facing;
        Some((at.clamp(self.low, self.high), facing > 0.0))
    }

    fn stepped(
        &self,
        steps: &[CutStep],
        frame: &Plane,
        pointing: Vector2,
        parent: &PlacedView,
    ) -> Option<Vec<Point2>> {
        let seen = |direction: Vector3| {
            Vector2::new(frame.x_axis().dot(direction), frame.y_axis().dot(direction))
        };
        let first = steps.first()?;

        let rising = seen(first.boundary.normal()).dot(self.along);

        if rising.abs() <= STILL {
            return None;
        }

        let way = self.along * rising.signum();
        let (low, high) = if rising > 0.0 {
            (self.low, self.high)
        } else {
            (-self.high, -self.low)
        };
        let point =
            |at: f64, height: f64| parent.on_sheet(self.through + way * at + pointing * height);

        let mut height = 0.0;

        let mut chain = vec![point(low, height) - way * CUTTING_OVERSHOOT];

        for step in steps {
            let across = seen(step.boundary.normal());
            let facing = across.dot(way);

            if facing.abs() <= STILL {
                return None;
            }

            let at = ((frame.to_local(step.boundary.origin()) - self.through).dot(across) / facing)
                .clamp(low, high);
            let beyond = (frame.to_local(step.cutting.origin()) - self.through).dot(pointing);

            if ((beyond - height) * parent.scale).abs() > STILL {
                chain.push(point(at, height));
                chain.push(point(at, beyond));
            }

            height = beyond;
        }

        chain.push(point(high, height) + way * CUTTING_OVERSHOOT);
        Some(chain)
    }
}

fn cutting_line(
    section: &SectionView,
    cut: &SheetCut,
    parent: &PlacedView,
    bounds: Aabb2,
    marking: &mut Marking<'_>,
) -> Option<CuttingLine> {
    let DrawnView::Standard(view) = parent.view else {
        return None;
    };
    let looking = view.hidden_line_view().ok()?;
    let frame = looking.frame();
    let normal = cut.plane.normal();

    let pointing =
        Vector2::new(frame.x_axis().dot(normal), frame.y_axis().dot(normal)).try_normalize()?;
    let along = pointing.perp();
    let through = frame.to_local(cut.plane.origin());
    let (least, most) = (bounds.min(), bounds.max());

    let (low, high) = [
        least,
        most,
        Point2::new(least.x, most.y),
        Point2::new(most.x, least.y),
    ]
    .iter()
    .map(|corner| (*corner - through).dot(along))
    .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), at| {
        (low.min(at), high.max(at))
    });

    if !(low.is_finite() && high.is_finite()) {
        return None;
    }

    let trace = Trace {
        through,
        along,
        low,
        high,
    };

    if let Some(arm) = &cut.arm {
        let (chain, arm_look) = bent_chain(arm, frame, parent, bounds)?;
        let (start, end) = chain.first().zip(chain.last())?;

        marking.arrow(*start, pointing, section.letter);
        marking.arrow(*end, arm_look, section.letter);
        return Some(CuttingLine {
            letter: section.letter,
            ends: turn_strokes(&chain),
            chain,
        });
    }

    if !cut.steps.is_empty() {
        let chain = trace.stepped(&cut.steps, frame, pointing, parent)?;
        let (start, end) = chain.first().zip(chain.last())?;

        marking.arrow(*start, pointing, section.letter);
        marking.arrow(*end, pointing, section.letter);
        return Some(CuttingLine {
            letter: section.letter,
            ends: turn_strokes(&chain),
            chain,
        });
    }

    let start = parent.on_sheet(through + along * low) - along * CUTTING_OVERSHOOT;
    let end = parent.on_sheet(through + along * high) + along * CUTTING_OVERSHOOT;
    let turn = cut
        .half
        .and_then(|half| trace.turn(&half, frame, view.look_and_up().0));

    let Some((at, cut_beyond)) = turn else {
        marking.arrow(start, pointing, section.letter);
        marking.arrow(end, pointing, section.letter);
        return Some(CuttingLine {
            letter: section.letter,
            chain: vec![start, end],
            ends: vec![
                (start, start + along * CUTTING_END),
                (end, end - along * CUTTING_END),
            ],
        });
    };

    let corner = parent.on_sheet(through + along * at);
    let leg = (corner, corner - pointing * CUTTING_END);
    let (outer, inward) = if cut_beyond {
        (end, -along)
    } else {
        (start, along)
    };

    marking.arrow(outer, pointing, section.letter);
    Some(CuttingLine {
        letter: section.letter,
        chain: vec![corner, outer],
        ends: vec![(outer, outer + inward * CUTTING_END), leg],
    })
}

fn box_exit(from: Point2, way: Vector2, bounds: Aabb2) -> f64 {
    let exit = |at: f64, step: f64, low: f64, high: f64| {
        if step > STILL {
            (high - at) / step
        } else if step < -STILL {
            (low - at) / step
        } else {
            f64::INFINITY
        }
    };
    let (low, high) = (bounds.min(), bounds.max());

    exit(from.x, way.x, low.x, high.x)
        .min(exit(from.y, way.y, low.y, high.y))
        .max(0.0)
}

fn bent_chain(
    arm: &CutArm,
    frame: &Plane,
    parent: &PlacedView,
    bounds: Aabb2,
) -> Option<(Vec<Point2>, Vector2)> {
    let seen = |direction: Vector3| {
        Vector2::new(frame.x_axis().dot(direction), frame.y_axis().dot(direction)).try_normalize()
    };
    let axis = frame.to_local(arm.axis);
    let (leg, reach, look) = (seen(arm.leg)?, seen(arm.arm)?, seen(arm.look)?);

    let start = parent.on_sheet(axis + leg * box_exit(axis, leg, bounds)) + leg * CUTTING_OVERSHOOT;
    let bend = parent.on_sheet(axis);
    let end =
        parent.on_sheet(axis + reach * box_exit(axis, reach, bounds)) + reach * CUTTING_OVERSHOOT;
    Some((vec![start, bend, end], look))
}

fn turn_strokes(chain: &[Point2]) -> Vec<(Point2, Point2)> {
    chain
        .iter()
        .zip(chain.iter().skip(1))
        .flat_map(|(from, to)| {
            let length = (*to - *from).length();
            let stroke = (*to - *from).normalize_or_zero() * CUTTING_END.min(length / 2.0);
            [(*from, *from + stroke), (*to, *to - stroke)]
        })
        .collect()
}

struct Cuts<'a> {
    planes: &'a BTreeMap<char, SheetCut>,
    extents: &'a BTreeMap<DrawnView, Aabb2>,
}

fn cutting_lines(
    drawing: &Drawing,
    cuts: &Cuts<'_>,
    views: &[PlacedView],
    marking: &mut Marking<'_>,
) -> (Vec<CuttingLine>, Vec<char>) {
    let mut lines = Vec::new();
    let mut unmarked = Vec::new();

    for section in &drawing.sections {
        let Some(cut) = cuts.planes.get(&section.letter) else {
            continue;
        };
        let parent = DrawnView::Standard(section.parent);

        let line = views
            .iter()
            .find(|placed| placed.view == parent)
            .zip(cuts.extents.get(&parent))
            .and_then(|(placed, bounds)| cutting_line(section, cut, placed, *bounds, marking));
        match line {
            Some(line) => lines.push(line),
            None => unmarked.push(section.letter),
        }
    }
    (lines, unmarked)
}

fn detail_circles(drawing: &Drawing, views: &[PlacedView], marking: &mut Marking<'_>) {
    let outward = Vector2::new(1.0, 1.0).normalize();

    for detail in &drawing.details {
        let drawn = DrawnView::Detail(detail.letter);
        let Some(parent) = views
            .iter()
            .find(|placed| placed.view == detail.parent.drawn())
        else {
            continue;
        };

        if !views.iter().any(|placed| placed.view == drawn) {
            continue;
        }

        let center = parent.on_sheet(detail.centre);
        let radius = detail.radius * parent.scale;

        marking.marks.push(SheetMark::Circle { center, radius });
        marking.texts.push(SheetText {
            at: center + outward * (radius + LETTER_GAP + SECTION_LETTER_HEIGHT / 2.0),
            height: SECTION_LETTER_HEIGHT,
            content: detail.letter.to_string(),
            anchor: TextAnchor::Middle,
            angle: 0.0,
        });
    }
}

fn seen_across(parent: StandardView, normal: Vector3) -> Option<Vector2> {
    let looking = parent.hidden_line_view().ok()?;
    let frame = looking.frame();

    Vector2::new(frame.x_axis().dot(normal), frame.y_axis().dot(normal)).try_normalize()
}

fn projection_way(projection: Projection) -> f64 {
    match projection {
        Projection::FirstAngle => -1.0,
        Projection::ThirdAngle => 1.0,
    }
}

fn overlap_along(moving: Aabb2, along: Vector2, standing: Aabb2) -> Option<(f64, f64)> {
    let axis = |low: f64, high: f64, step: f64, from: f64, to: f64| {
        if step.abs() <= STILL {
            (low < to && high > from).then_some((f64::NEG_INFINITY, f64::INFINITY))
        } else {
            let (first, second) = ((from - high) / step, (to - low) / step);
            Some((first.min(second), first.max(second)))
        }
    };
    let (x_from, x_to) = axis(
        moving.min().x,
        moving.max().x,
        along.x,
        standing.min().x,
        standing.max().x,
    )?;
    let (y_from, y_to) = axis(
        moving.min().y,
        moving.max().y,
        along.y,
        standing.min().y,
        standing.max().y,
    )?;

    let (from, to) = (x_from.max(y_from), x_to.min(y_to));

    (from < to).then_some((from, to))
}

fn grown(bounds: Aabb2, by: f64) -> Aabb2 {
    Aabb2::from_point(bounds.min() - Vector2::splat(by))
        .including(bounds.max() + Vector2::splat(by))
}

fn clear_distance(start: Aabb2, along: Vector2, parent: Aabb2, others: &[Aabb2]) -> f64 {
    let mut distance = overlap_along(start, along, grown(parent, VIEW_GAP))
        .map_or(0.0, |(_, to)| to)
        .max(0.0);

    for _ in 0..=others.len() {
        let blocking = others
            .iter()
            .filter_map(|other| overlap_along(start, along, grown(*other, VIEW_GAP)))
            .filter(|(from, to)| *from < distance && distance < *to)
            .map(|(_, to)| to)
            .reduce(f64::max);
        match blocking {
            Some(to) if to.is_finite() => distance = to,
            _ => break,
        }
    }
    distance
}

fn within(area: Aabb2, bounds: Aabb2) -> bool {
    let low = area.min() - Vector2::splat(AREA_SLACK);
    let high = area.max() + Vector2::splat(AREA_SLACK);

    bounds.min().cmpge(low).all() && bounds.max().cmple(high).all()
}

struct Arranged {
    grid: Grid,
    scale: ScaleRatio,
    fits: bool,
    views: Vec<PlacedView>,
    projected: Vec<Projected>,
    strays: BTreeSet<char>,
}

struct Placing<'a> {
    drawing: &'a Drawing,
    extents: &'a BTreeMap<DrawnView, Aabb2>,
    cuts: &'a BTreeMap<char, SheetCut>,
    areas: &'a Areas,
}

impl Placing<'_> {
    fn arrange(&self, columned: &BTreeSet<char>) -> Arranged {
        let grid = Grid::of(self.drawing, self.extents, columned);

        if self.drawing.scale != DrawingScale::Fit || grid.is_empty() {
            let (scale, fits) = chosen_scale(self.drawing, &grid, self.areas.layout);

            return self.arranged_at(grid, columned, scale, fits);
        }

        let mut fallback = None;

        for ratio in ScaleRatio::PREFERRED {
            if !grid.fits(self.areas.layout, ratio.factor()) {
                continue;
            }

            let arranged = self.arranged_at(
                Grid::of(self.drawing, self.extents, columned),
                columned,
                ratio,
                true,
            );

            if arranged.strays.is_empty() {
                return arranged;
            }

            fallback.get_or_insert(arranged);
        }
        fallback.unwrap_or_else(|| {
            let (scale, fits) = chosen_scale(self.drawing, &grid, self.areas.layout);
            self.arranged_at(grid, columned, scale, fits)
        })
    }

    fn arranged_at(
        &self,
        grid: Grid,
        columned: &BTreeSet<char>,
        scale: ScaleRatio,
        fits: bool,
    ) -> Arranged {
        let mut views = placed_views(
            self.drawing,
            self.extents,
            &grid,
            self.areas,
            scale.factor(),
        );
        let mut projected = Vec::new();
        let mut strays = BTreeSet::new();

        for auxiliary in &self.drawing.auxiliaries {
            let letter = auxiliary.letter;
            let view = DrawnView::Auxiliary(letter);
            let parent = views
                .iter()
                .find(|placed| placed.view == DrawnView::Standard(auxiliary.parent))
                .copied();

            let (Some(parent), Some(face), Some(bounds)) = (
                parent,
                self.cuts.get(&letter).map(|cut| cut.plane),
                self.extents.get(&view),
            ) else {
                continue;
            };
            let Some(across) = seen_across(auxiliary.parent, face.normal()) else {
                continue;
            };
            let along = across * projection_way(self.drawing.projection);

            if !columned.contains(&letter) {
                let start = PlacedView::new(view, parent.origin, parent.scale, *bounds);
                let others: Vec<Aabb2> = views.iter().map(|placed| placed.extent).collect();

                let distance = clear_distance(start.extent, along, parent.extent, &others);
                let mut placed = start.shifted(along * distance);
                let half = self.areas.placing.size() / 2.0;

                if !within(self.areas.layout, placed.extent) {
                    strays.insert(letter);
                }

                if let Some(at) = self.drawing.position(view) {
                    let wanted = self.areas.placing.center() + at.clamp(-half, half);

                    placed = placed.shifted(wanted - placed.extent.center());
                }

                views.push(placed);
            }

            let aligned = views
                .iter()
                .find(|placed| placed.view == view)
                .is_some_and(|placed| {
                    (placed.origin - parent.origin).dot(along.perp()).abs() <= ALIGNED_SLACK
                });

            projected.push(Projected {
                letter,
                parent: auxiliary.parent,
                along,
                aligned,
            });
        }
        Arranged {
            grid,
            scale,
            fits,
            views,
            projected,
            strays,
        }
    }

    fn columned(&self) -> BTreeSet<char> {
        self.drawing
            .auxiliaries
            .iter()
            .filter(|auxiliary| {
                let parent = DrawnView::Standard(auxiliary.parent);
                let parent_drawn = self.drawing.views.contains(&auxiliary.parent)
                    && self.extents.contains_key(&parent);
                let projectable = self
                    .cuts
                    .get(&auxiliary.letter)
                    .and_then(|cut| seen_across(auxiliary.parent, cut.plane.normal()))
                    .is_some();

                !(parent_drawn && projectable)
            })
            .map(|auxiliary| auxiliary.letter)
            .collect()
    }
}

fn arrow_off(parent: &PlacedView, standard: StandardView, face: &Plane, across: Vector2) -> Point2 {
    let middle = standard.hidden_line_view().map_or_else(
        |_| parent.extent.center(),
        |looking| parent.on_sheet(looking.frame().to_local(face.origin())),
    );
    let (low, high) = (parent.extent.min(), parent.extent.max());
    let exit = |at: f64, step: f64, low: f64, high: f64| {
        if step > STILL {
            (high - at) / step
        } else if step < -STILL {
            (low - at) / step
        } else {
            f64::INFINITY
        }
    };

    let out = exit(middle.x, across.x, low.x, high.x)
        .min(exit(middle.y, across.y, low.y, high.y))
        .max(0.0);

    middle + across * (out + LETTER_GAP)
}

fn auxiliary_marks(
    drawing: &Drawing,
    arranged: &Arranged,
    cuts: &BTreeMap<char, SheetCut>,
    marking: &mut Marking<'_>,
) -> Vec<char> {
    let mut unmarked = Vec::new();

    for auxiliary in &drawing.auxiliaries {
        let letter = auxiliary.letter;
        let Some(placed) = arranged
            .views
            .iter()
            .find(|placed| placed.view == DrawnView::Auxiliary(letter))
        else {
            continue;
        };
        let projected = arranged
            .projected
            .iter()
            .find(|projected| projected.letter == letter);

        if projected.is_some_and(|projected| projected.aligned) {
            continue;
        }

        marking.label(placed.extent, auxiliary.label());

        let parent = arranged
            .views
            .iter()
            .find(|placed| placed.view == DrawnView::Standard(auxiliary.parent));
        let pointing = cuts
            .get(&letter)
            .map(|cut| cut.plane)
            .zip(projected)
            .map(|(face, projected)| (face, projected.along * projection_way(drawing.projection)));

        match parent.zip(pointing) {
            Some((parent, (face, across))) => {
                let tip = arrow_off(parent, auxiliary.parent, &face, across);

                marking.arrow(tip, -across, letter);
            }

            None => unmarked.push(letter),
        }
    }
    unmarked
}

pub fn lay_out_sheet(
    drawing: &Drawing,
    fields: &TitleFields,
    extents: &BTreeMap<DrawnView, Aabb2>,
    cuts: &BTreeMap<char, SheetCut>,
) -> SheetPlan {
    let (width, height) = sheet_size(drawing.size, drawing.orientation);

    let frame = frame_of(drawing.size, width, height);
    let area_above = |below: f64| {
        Aabb2::from_point(frame.min() + Vector2::new(VIEW_AREA_PADDING, below + VIEW_AREA_PADDING))
            .including(frame.max() - Vector2::splat(VIEW_AREA_PADDING))
    };

    let view_area = area_above(TITLE_BLOCK_HEIGHT);
    let layout_area =
        area_above(TITLE_BLOCK_HEIGHT + revision_table_height(drawing.revisions.len()));

    let areas = Areas {
        layout: layout_area,
        placing: view_area,
    };
    let placing = Placing {
        drawing,
        extents,
        cuts,
        areas: &areas,
    };
    let mut columned = placing.columned();

    let mut arranged = placing.arrange(&columned);

    if !arranged.strays.is_empty() {
        columned.extend(arranged.strays.iter().copied());
        arranged = placing.arrange(&columned);
    }

    let scale = arranged.scale;
    let mut marks = Vec::new();
    let mut texts = Vec::new();

    rectangle(&mut marks, frame);
    centring_marks(&mut marks, width, height, frame);
    title_block(&mut marks, &mut texts, frame, fields, drawing, scale);

    let revision_table = revision_table(&mut marks, &mut texts, frame, &drawing.revisions);

    let mut marking = Marking {
        marks: &mut marks,
        texts: &mut texts,
    };

    side_labels(
        &arranged.grid.side,
        &arranged.views,
        scale.factor(),
        &mut marking,
    );

    let unlettered = auxiliary_marks(drawing, &arranged, cuts, &mut marking);
    let views = arranged.views;
    let (cutting, mut unmarked) = cutting_lines(
        drawing,
        &Cuts {
            planes: cuts,
            extents,
        },
        &views,
        &mut marking,
    );

    detail_circles(drawing, &views, &mut marking);
    unmarked.extend(unlettered);
    SheetPlan {
        width,
        height,
        frame,
        view_area,
        layout_area,
        marks,
        texts,
        views,
        cutting,
        unmarked,
        projected: arranged.projected,
        scale,
        fits: arranged.fits,
        annotations: Vec::new(),
        revision_table,
    }
}
