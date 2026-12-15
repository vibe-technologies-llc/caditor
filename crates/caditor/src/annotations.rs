use std::{collections::BTreeMap, sync::Arc};

use caditor_document::{Document, FeatureId, FeatureState, Transaction};
use caditor_expression::{Dimension, Expression, Quantity};
use caditor_geometry::{Point2, Vector2, larger};
use caditor_sketch::{
    Constraint, ConstraintId, Entity, EntityId, Sketch, SketchSolution,
    annotation::{self, Footprint, Measured, Obstacles},
};
use egui::{
    Align2, Color32, Galley, Id, Key, Order, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, vec2,
};

use crate::{
    annotation_layout::{self, DimensionLayout, GlyphKind, GlyphSite, LabelFrame, Reach, Thinning},
    appearance, canvas,
    commands::Command,
    completion, constraint_trial,
    feature_tree::count,
    field::{self, DimensionEditError, DimensionTarget, Reference},
    icons,
    model::{Action, Model},
    selection::{Pickable, Selection},
    sketch_status, sketch_tools,
    snap::Screen,
    units::Units,
    viewport::SketchScreen,
    widgets,
};

const LABEL_GAP: f32 = 3.0;
const GLYPH_CLEARANCE: f32 = 1.5;
const STROKE_WIDTH: f32 = 1.2;
const ARROW_LENGTH: f32 = 9.0;
const ARROW_HALF_WIDTH: f32 = 3.2;
const GLYPH_SIZE: f32 = 15.0;
const GLYPH_HIT_SIZE: f32 = 16.0;
const DOT_RADIUS: f32 = 3.5;
const RING_WIDTH: f32 = 1.5;
const OPEN_END_RADIUS: f32 = 6.0;
const RING_MERGE: f64 = OPEN_END_RADIUS as f64 / 2.0;
const RING_CLUSTER_CELL: f64 = OPEN_END_RADIUS as f64 * 4.0;
const MOST_RINGS_PER_CELL: usize = 4;
const CLUSTER_RADIUS: f32 = OPEN_END_RADIUS + 3.0;
const BEYOND_RADIUS: f32 = 7.0;
const BEYOND_DASH: f32 = 4.0;
const SYMBOL_HALF: f32 = 4.0;
const SYMBOL_WIDTH: f32 = 1.4;
const PARALLEL_GAP: f32 = 1.8;
const PARALLEL_LEAN: f32 = 2.2;
const TANGENT_RADIUS: f32 = 2.8;
const TANGENT_LIFT: f32 = 1.2;
const FIELD_WIDTH: f32 = 120.0;
const FIELD_LIFT: f32 = 14.0;
const FIELD_MARGIN: f32 = 4.0;
const REQUEST_FRAMES: u8 = 30;
const MAX_STACKED: usize = 4;
const LISTED_BEYOND: usize = 6;
const RADIUS_PREFIX: &str = "R ";
const RHO_PREFIX: &str = "rho ";
const DIAMETER_PREFIX: &str = "Ø ";
const MIDPOINT_DOT: f32 = 1.8;
const THROUGH_RING: f32 = 2.2;
const INNER_RING: f32 = 1.8;
const DASH_GAP: f32 = 1.2;
const LOCK_HALF_WIDTH: f32 = 3.4;
const LOCK_TOP: f32 = -0.4;
const LOCK_BOTTOM: f32 = 4.2;
const SHACKLE_RADIUS: f32 = 2.2;
const SHACKLE_STEPS: usize = 8;
const MIRROR_TIP: f32 = 1.2;
const FRAME_GAP: f32 = 1.5;
pub const FRAME_WIDTH: f32 = 2.0;
const FRAME_DASH: f32 = 4.0;
const FRAME_DASH_GAP: f32 = 3.0;
const POINTER_REACH: f32 = 64.0;
const AIM_CLEARANCE: f32 = 14.0;
const COLLAPSED_RADIUS: f32 = 2.0;
const COLLAPSED_HIT_SIZE: f32 = 10.0;
const COLLAPSED_SPACING: f64 = 8.0;
const AUTO_HIDE_DIMENSIONS: usize = 48;
const AUTO_SHOW_DIMENSIONS: usize = 36;
const AUTO_HIDE_GLYPHS: usize = 80;
const AUTO_SHOW_GLYPHS: usize = 60;
const AUTO_HIDE_OPEN_ENDS: usize = 64;
const AUTO_SHOW_OPEN_ENDS: usize = 48;
const AUTO_HIDE_BEYOND: usize = 48;
const AUTO_SHOW_BEYOND: usize = 36;
const MAX_KEPT_ENTITIES: usize = 24;
const MAX_MEASURED_TEXTS: usize = 1 << 16;
const EDIT_HINT: &str = "Double-click to change it, or drag its label to move it.";
const COLLAPSED_HINT: &str = "Click to show its label, or double-click to change it.";
const OUTSIDE_HINT: &str = "Double-click to change it, or highlight it from the keyboard and \
                            press Enter.";
const CLUSTERED_ENDS_HELP: &str = "here, too close together to ring one by one at this zoom: \
                                   curve ends joined to nothing. Zoom in to tell them apart, and \
                                   join them to close the outline.";
pub const MOVE_LABEL_TRANSACTION: &str = "Move dimension label";

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("Select one dimension alone to move its label")]
pub struct NoLabelToMove;

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
enum DimensionFieldError {
    #[error(transparent)]
    Outside(#[from] DimensionEditError),
    #[error(transparent)]
    DimensionChange(crate::field::DimensionEditError),
}

pub fn field_id(feature: FeatureId, constraint: ConstraintId) -> Id {
    Id::unique(("canvas-dimension", feature, constraint))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Standing {
    Normal,
    Conflicting,
    Redundant,
    Inactive,
}

impl Standing {
    fn collapsible(self) -> bool {
        matches!(self, Self::Normal | Self::Inactive)
    }

    fn frame(self) -> Option<Frame> {
        match self {
            Self::Conflicting => Some(Frame::Solid),
            Self::Redundant => Some(Frame::Dashed),
            Self::Normal | Self::Inactive => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Frame {
    Solid,
    Dashed,
}

#[derive(Clone, Debug)]
struct DimensionMark {
    constraint: ConstraintId,
    layout: DimensionLayout,
    frame: Option<LabelFrame>,
    text: String,
    standing: Standing,
    label: Option<Rect>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct RingCluster {
    center: Vector2,
    ends: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct OpenEndMarks {
    rings: Vec<Vector2>,
    clusters: Vec<RingCluster>,
}

#[derive(Clone, Copy, Debug)]
struct CollapsedMark {
    constraint: ConstraintId,
    center: Vector2,
    standing: Standing,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LabelPlace {
    pub at: Point2,
    pub frame: LabelFrame,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LabelMoving {
    pub feature: FeatureId,
    pub constraint: ConstraintId,
    pub place: LabelPlace,
}

impl LabelMoving {
    pub fn transaction(&self, model: &Model, target: Point2) -> Transaction {
        let mut transaction = sketch_tools::settled_transaction(
            model,
            self.feature,
            MOVE_LABEL_TRANSACTION.to_owned(),
        );

        transaction.set_sketch_label(
            self.feature,
            self.constraint,
            Some(self.place.frame.offset_of(target)),
        );
        transaction.finish()
    }
}

pub fn label_to_move(
    sketch: &Sketch,
    entities: &[EntityId],
    constraints: &[ConstraintId],
    drawing: bool,
) -> Result<ConstraintId, NoLabelToMove> {
    match (entities, constraints) {
        ([], [only])
            if !drawing
                && sketch
                    .constraint(*only)
                    .is_some_and(|constraint| constraint.dimension().is_some()) =>
        {
            Ok(*only)
        }

        _ => Err(NoLabelToMove),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct LabelDrag {
    feature: FeatureId,
    constraint: ConstraintId,
    grab: Vector2,
    offset: Option<Vector2>,
}

#[derive(Clone, Debug)]
struct GlyphMark {
    constraint: ConstraintId,
    anchor: EntityId,
    kind: GlyphKind,
    center: Vector2,
    standing: Standing,
    hover: Hover,
}

#[derive(Clone, Copy, Debug)]
struct GlyphItem {
    constraint: ConstraintId,
    kind: GlyphKind,
    standing: Standing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Hover {
    Dimension(ConstraintId),
    Collapsed(ConstraintId),
    Glyph(ConstraintId),
    Beyond(Vec<ConstraintId>),
    OpenEnds(usize),
}

impl Hover {
    fn describe(&self, sketch: &Sketch, outside: bool) -> String {
        match self {
            Self::Dimension(constraint) | Self::Collapsed(constraint) if outside => {
                let described = sketch
                    .constraint(*constraint)
                    .map(|constraint| sketch.describe(constraint))
                    .unwrap_or_default();
                format!("{described}. {OUTSIDE_HINT}")
            }

            Self::Dimension(constraint) => {
                let described = sketch
                    .constraint(*constraint)
                    .map(|constraint| sketch.describe(constraint))
                    .unwrap_or_default();
                format!("{described}. {EDIT_HINT}")
            }

            Self::Collapsed(constraint) => {
                let described = sketch
                    .constraint(*constraint)
                    .map(|constraint| sketch.describe(constraint))
                    .unwrap_or_default();
                format!("{described}. {COLLAPSED_HINT}")
            }

            Self::Glyph(constraint) => sketch.describe_constraint(*constraint),
            Self::Beyond(hidden) => beyond_description(sketch, hidden),

            Self::OpenEnds(ends) => {
                format!(
                    "{} {CLUSTERED_ENDS_HELP}",
                    count(*ends, "open end", "open ends")
                )
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TextsKey {
    feature: FeatureId,
    revision: u64,
    evaluation: u64,
    sketches: u64,
    units: Units,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct SizesKey {
    pixels_per_point: f32,
    fonts: usize,
}

impl SizesKey {
    fn of(painter: &egui::Painter) -> Self {
        Self {
            pixels_per_point: painter.pixels_per_point(),
            fonts: painter.fonts(|fonts| fonts.definitions().font_data.len()),
        }
    }
}

#[derive(Clone, Debug, Default)]
struct LabelTexts {
    key: Option<TextsKey>,
    texts: BTreeMap<ConstraintId, String>,
    sizes_key: Option<SizesKey>,
    sizes: BTreeMap<String, egui::Vec2>,
}

impl LabelTexts {
    fn refresh(&mut self, painter: &egui::Painter, model: &Model, feature: FeatureId) {
        let key = TextsKey {
            feature,
            revision: model.revision(),
            evaluation: model.evaluation_generation(),
            sketches: model.display().sketches.generation(),
            units: model.units(),
        };

        if self.key != Some(key) {
            self.key = Some(key);
            self.texts.clear();
        }

        let sizes_key = SizesKey::of(painter);

        if self.sizes_key != Some(sizes_key) || self.sizes.len() >= MAX_MEASURED_TEXTS {
            self.sizes_key = Some(sizes_key);
            self.sizes.clear();
        }
    }

    fn label(
        &mut self,
        painter: &egui::Painter,
        model: &Model,
        shown: &Sketch,
        id: ConstraintId,
        constraint: &Constraint,
        expression: &Expression,
    ) -> (&str, egui::Vec2) {
        let text = self
            .texts
            .entry(id)
            .or_insert_with(|| label_text(model, shown, id, constraint, expression));
        let size = match self.sizes.get(text.as_str()) {
            Some(size) => *size,

            None => {
                let size = painter
                    .layout_no_wrap(text.clone(), canvas::body(), Color32::PLACEHOLDER)
                    .size();

                self.sizes.insert(text.clone(), size);
                size
            }
        };
        (text.as_str(), size)
    }
}

#[derive(Clone, Debug)]
struct GlyphGroup {
    anchor: EntityId,
    site: Option<GlyphSite>,
    items: Vec<GlyphItem>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SketchKey {
    feature: FeatureId,
    revision: u64,
    evaluation: u64,
    sketches: u64,
    dragged: Option<ConstraintId>,
    outside: bool,
}

impl SketchKey {
    fn of(model: &Model, feature: FeatureId, dragged: Option<ConstraintId>, outside: bool) -> Self {
        Self {
            feature,
            revision: model.revision(),
            evaluation: model.evaluation_generation(),
            sketches: model.display().sketches.generation(),
            dragged,
            outside,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AutoHidden {
    pub dimensions: bool,
    pub glyphs: bool,
    pub open_ends: bool,
    pub beyond: bool,
}

impl AutoHidden {
    pub fn any(self) -> bool {
        self.dimensions || self.glyphs || self.open_ends || self.beyond
    }

    pub fn label(self) -> Option<String> {
        let mut parts = Vec::new();

        if self.dimensions {
            parts.push("dimensions");
        }

        if self.glyphs {
            parts.push("glyphs");
        }

        if self.open_ends {
            parts.push("open ends");
        }

        if self.beyond {
            parts.push("points beyond");
        }
        match parts.as_slice() {
            [] => None,
            [only] => Some(format!("Crowded {only} hidden")),
            [first, second] => Some(format!("Crowded {first} and {second} hidden")),
            _ => Some("Crowded marks hidden".to_owned()),
        }
    }
}

fn hide_limit(was_hidden: bool, hide_above: usize, show_below: usize) -> usize {
    if was_hidden { show_below } else { hide_above }
}

fn should_auto_hide(count: usize, was_hidden: bool, hide_above: usize, show_below: usize) -> bool {
    count > hide_limit(was_hidden, hide_above, show_below)
}

#[derive(Clone, Debug)]
struct MeasuredDimension {
    constraint: ConstraintId,
    entities: Vec<EntityId>,
    measured: Measured,
    lane: usize,
    frame: Option<LabelFrame>,
    reach: Option<Reach>,
    offset: Option<Vector2>,
    standing: Standing,
}

#[derive(Clone, Debug)]
struct Measures {
    key: SketchKey,
    dimensions: Vec<MeasuredDimension>,
    groups: Vec<GlyphGroup>,
    centre: Option<Point2>,
    open_ends: Vec<(EntityId, Point2)>,
    beyond: Vec<(EntityId, [Point2; 2])>,
}

impl Measures {
    fn collect(model: &Model, key: SketchKey, definition: &Sketch, shown: &Sketch) -> Self {
        let standings = Standings::load(model, key.feature, definition);
        let centre = centre_of(shown);
        let mut groups: BTreeMap<EntityId, Vec<GlyphItem>> = BTreeMap::new();
        let mut measured = Vec::new();

        for (id, constraint) in definition.constraints() {
            if constraint.dimension().is_some() {
                measured.push((
                    id,
                    constraint.entities(),
                    annotation::measured(shown, constraint),
                ));
                continue;
            }

            if key.outside {
                continue;
            }

            for (entity, kind) in annotation_layout::glyphs_of(shown, constraint) {
                groups.entry(entity).or_default().push(GlyphItem {
                    constraint: id,
                    kind,
                    standing: standings.of(id),
                });
            }
        }

        let placed =
            |id: ConstraintId| key.dragged == Some(id) || definition.label_offset(id).is_some();
        let unplaced: Vec<_> = measured
            .iter()
            .map(|(id, _, measured)| measured.filter(|_| !placed(*id)))
            .collect();
        let lanes = annotation::lanes(&unplaced, centre, extent_of(shown));
        let dimensions = measured
            .into_iter()
            .zip(lanes)
            .filter_map(|((constraint, entities, measured), lane)| {
                let measured = measured?;
                let frame = annotation_layout::label_frame(&measured);
                Some(MeasuredDimension {
                    constraint,
                    entities,
                    measured,
                    lane,
                    frame,
                    reach: Reach::of(&measured, frame),
                    offset: definition.label_offset(constraint),
                    standing: standings.of(constraint),
                })
            })
            .collect();
        let result = sketch_status::up_to_date_result(model.evaluation(), key.feature)
            .filter(|_| !key.outside);
        let open_ends = result
            .into_iter()
            .flat_map(|result| &result.open_ends)
            .filter_map(|end| Some((*end, shown.point(*end)?)))
            .collect();
        let beyond = result
            .into_iter()
            .flat_map(|result| &result.beyond)
            .filter_map(|beyond| {
                Some((
                    beyond.point,
                    [shown.nearest_end(*beyond)?, shown.point(beyond.point)?],
                ))
            })
            .collect();
        Self {
            key,
            dimensions,
            groups: groups
                .into_iter()
                .map(|(anchor, items)| GlyphGroup {
                    anchor,
                    site: GlyphSite::of(shown, anchor),
                    items,
                })
                .collect(),
            centre,
            open_ends,
            beyond,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct ViewKey {
    sketch: SketchKey,
    screen: SketchScreen,
    rect: Rect,
    units: Units,
    dragged: Option<Vector2>,
    editing: Option<ConstraintId>,
    forced: Vec<ConstraintId>,
    kept: Vec<EntityId>,
    glyphs: bool,
    auto_hide: bool,
    taken: Vec<Rect>,
}

impl ViewKey {
    fn thinning(&self, constraint: ConstraintId) -> Thinning {
        if self.forced.binary_search(&constraint).is_ok() || self.sketch.dragged == Some(constraint)
        {
            Thinning::Never
        } else {
            Thinning::WhenCrowded
        }
    }

    fn is_kept(&self, entity: EntityId) -> bool {
        self.kept.binary_search(&entity).is_ok()
    }

    fn touches_kept(&self, entities: &[EntityId]) -> bool {
        !self.kept.is_empty() && entities.iter().any(|entity| self.is_kept(*entity))
    }

    fn group_thinning(&self, group: &GlyphGroup) -> Thinning {
        let kept = self.is_kept(group.anchor)
            || group
                .items
                .iter()
                .any(|item| self.thinning(item.constraint) == Thinning::Never);
        if kept {
            Thinning::Never
        } else {
            Thinning::WhenCrowded
        }
    }
}

#[derive(Clone, Debug)]
struct Marks {
    key: ViewKey,
    dimensions: Vec<DimensionMark>,
    collapsed: Vec<CollapsedMark>,
    glyphs: Vec<GlyphMark>,
    open_ends: OpenEndMarks,
    beyond: Vec<[Vector2; 2]>,
    auto_hidden: AutoHidden,
}

fn excessive_dimensions(
    dimensions: &[MeasuredDimension],
    screen: &impl Screen,
    key: &ViewKey,
    view: Vector2,
    was_hidden: bool,
) -> (bool, bool) {
    if !key.auto_hide {
        return (false, true);
    }

    let limit = hide_limit(was_hidden, AUTO_HIDE_DIMENSIONS, AUTO_SHOW_DIMENSIONS);
    let mut in_view = 0_usize;

    for dimension in dimensions {
        if key.thinning(dimension.constraint) == Thinning::Never
            || dimension.standing == Standing::Conflicting
        {
            continue;
        }

        let placed = dimension
            .frame
            .zip(dimension.offset)
            .map(|(frame, offset)| (frame, frame.place(offset)));

        if dimension
            .reach
            .and_then(|reach| reach.on_screen(placed, screen))
            .is_some_and(|on_screen| on_screen.intersects_view(view))
        {
            in_view += 1;

            if in_view > limit {
                break;
            }
        }
    }

    if in_view <= limit {
        return (false, true);
    }

    let mut redundant_in_view = 0_usize;

    for dimension in dimensions {
        if dimension.standing != Standing::Redundant {
            continue;
        }

        let placed = dimension
            .frame
            .zip(dimension.offset)
            .map(|(frame, offset)| (frame, frame.place(offset)));

        if dimension
            .reach
            .and_then(|reach| reach.on_screen(placed, screen))
            .is_some_and(|on_screen| on_screen.intersects_view(view))
        {
            redundant_in_view += 1;

            if redundant_in_view > AUTO_HIDE_DIMENSIONS {
                return (true, false);
            }
        }
    }
    (true, true)
}

fn excessive_glyphs(
    groups: &[GlyphGroup],
    screen: &impl Screen,
    key: &ViewKey,
    view: Vector2,
    was_hidden: bool,
) -> (bool, bool) {
    if !key.glyphs || !key.auto_hide {
        return (false, true);
    }

    let limit = hide_limit(was_hidden, AUTO_HIDE_GLYPHS, AUTO_SHOW_GLYPHS);
    let mut in_view = 0_usize;

    for group in groups {
        if key.group_thinning(group) == Thinning::Never
            || group
                .items
                .iter()
                .any(|item| item.standing == Standing::Conflicting)
        {
            continue;
        }

        if group
            .site
            .and_then(|site| site.on_screen(screen))
            .is_some_and(|anchor| annotation_layout::within_view(anchor, view).is_some())
        {
            in_view += group.items.len().min(MAX_STACKED);

            if in_view > limit {
                break;
            }
        }
    }

    if in_view <= limit {
        return (false, true);
    }

    let mut redundant_in_view = 0_usize;

    for group in groups {
        if !group
            .items
            .iter()
            .any(|item| item.standing == Standing::Redundant)
        {
            continue;
        }

        if group
            .site
            .and_then(|site| site.on_screen(screen))
            .is_some_and(|anchor| annotation_layout::within_view(anchor, view).is_some())
        {
            redundant_in_view += group.items.len().min(MAX_STACKED);

            if redundant_in_view > AUTO_HIDE_GLYPHS {
                return (true, false);
            }
        }
    }
    (true, true)
}

struct LedLabel {
    mark: usize,
    measured: Measured,
    lane: usize,
    size: egui::Vec2,
}

fn covered_by(taken: &Obstacles, layout: &DimensionLayout, label: Footprint) -> f64 {
    layout
        .drawn_footprints()
        .chain([label])
        .map(|footprint| taken.overlap(&footprint))
        .sum()
}

fn clear_leaders(
    dimensions: &mut [DimensionMark],
    led: &[LedLabel],
    screen: &impl Screen,
    key: &ViewKey,
) {
    let turning: Vec<(&LedLabel, Vec<Measured>)> = led
        .iter()
        .map(|label| {
            (
                label,
                annotation_layout::turned_leaders(&label.measured).collect::<Vec<_>>(),
            )
        })
        .filter(|(_, turned)| !turned.is_empty())
        .collect();

    if turning.is_empty() {
        return;
    }

    let mut taken = annotation_layout::obstacles();
    let mut turns = turning.iter().map(|(label, _)| label.mark).peekable();

    for (index, mark) in dimensions.iter().enumerate() {
        if turns.next_if_eq(&index).is_some() {
            continue;
        }

        for footprint in mark.layout.drawn_footprints() {
            taken.add(footprint);
        }

        if let Some(rect) = mark.label {
            taken.add(footprint(key.rect, rect));
        }
    }

    for (label, turned) in turning {
        let Some(mark) = dimensions.get_mut(label.mark) else {
            continue;
        };
        let Some(rect) = mark.label else {
            continue;
        };

        let mut least = covered_by(&taken, &mark.layout, footprint(key.rect, rect));

        for measured in turned {
            if least <= 0.0 {
                break;
            }

            let Some(layout) = annotation_layout::layout(
                &measured,
                screen,
                None,
                label.lane,
                None,
                to_vector(canvas::chip_size(label.size)),
            ) else {
                continue;
            };
            let rect = label_rect(key.rect, &layout, label.size);

            let covered = covered_by(&taken, &layout, footprint(key.rect, rect));

            if covered < least {
                least = covered;
                mark.layout = layout;
                mark.label = Some(rect);
            }
        }

        for footprint in mark.layout.drawn_footprints() {
            taken.add(footprint);
        }

        if let Some(rect) = mark.label {
            taken.add(footprint(key.rect, rect));
        }
    }
}

impl Marks {
    fn lay_out(
        painter: &egui::Painter,
        model: &Model,
        measures: &Measures,
        sketches: [&Sketch; 2],
        key: ViewKey,
        previous: AutoHidden,
        texts: &mut LabelTexts,
    ) -> Self {
        let [definition, shown] = sketches;
        let screen = &key.screen.projector();
        let view = Vector2::new(f64::from(key.rect.width()), f64::from(key.rect.height()));

        let (hide_dimensions, keep_redundant_dimensions) = excessive_dimensions(
            &measures.dimensions,
            screen,
            &key,
            view,
            previous.dimensions,
        );
        let (kept, thinned): (Vec<_>, Vec<_>) = measures
            .dimensions
            .iter()
            .partition(|dimension| key.thinning(dimension.constraint) == Thinning::Never);

        let ordered = kept
            .into_iter()
            .map(|dimension| (dimension, Thinning::Never))
            .chain(
                thinned
                    .into_iter()
                    .map(|dimension| (dimension, Thinning::WhenCrowded)),
            );
        let mut labels = annotation_layout::obstacles();

        for rect in &key.taken {
            labels.add(footprint(key.rect, *rect));
        }

        let mut dimensions = Vec::new();
        let mut collapsed = Vec::new();
        let mut led = Vec::new();

        for (dimension, thinning) in ordered {
            let id = dimension.constraint;
            let crowding = thinning == Thinning::WhenCrowded;
            let selected_entity = key.touches_kept(&dimension.entities);

            if hide_dimensions
                && crowding
                && !selected_entity
                && dimension.standing != Standing::Conflicting
                && !(dimension.standing == Standing::Redundant && keep_redundant_dimensions)
            {
                continue;
            }

            let offset = match key.dragged {
                Some(offset) if measures.key.dragged == Some(id) => Some(offset),
                _ => dimension.offset,
            };
            let placed = dimension
                .frame
                .zip(offset)
                .map(|(frame, offset)| (frame, frame.place(offset)));

            let on_screen = dimension
                .reach
                .filter(|_| crowding)
                .and_then(|reach| reach.on_screen(placed, screen));

            if let Some(on_screen) = on_screen {
                if !on_screen.near_view(dimension.lane, view) {
                    continue;
                }

                if on_screen.collapses()
                    && dimension.standing.collapsible()
                    && !(hide_dimensions && selected_entity)
                {
                    collapsed.push(CollapsedMark {
                        constraint: id,
                        center: on_screen.centre(),
                        standing: dimension.standing,
                    });
                    continue;
                }
            }

            let constraint = definition.constraint(id);
            let expression = constraint.and_then(Constraint::dimension);

            let (Some(constraint), Some(expression)) = (constraint, expression) else {
                continue;
            };

            let (text, size) = texts.label(painter, model, shown, id, constraint, expression);
            let editing = key.editing == Some(id);

            if !editing
                && let Some(on_screen) = on_screen
                && annotation_layout::crowded(
                    &labels,
                    &on_screen
                        .label_neighbourhood(dimension.lane, to_vector(canvas::chip_size(size))),
                )
            {
                continue;
            }

            let Some(layout) = annotation_layout::layout(
                &dimension.measured,
                screen,
                measures.centre,
                dimension.lane,
                placed.map(|(_, at)| at),
                to_vector(canvas::chip_size(size)),
            ) else {
                continue;
            };
            let label = (!editing).then(|| label_rect(key.rect, &layout, size));

            if let Some(rect) = label {
                let taken = footprint(key.rect, rect);

                if crowding && annotation_layout::mostly_covered(&labels, &taken) {
                    continue;
                }

                labels.add(taken);
            }

            if placed.is_none() && label.is_some() {
                led.push(LedLabel {
                    mark: dimensions.len(),
                    measured: dimension.measured,
                    lane: dimension.lane,
                    size,
                });
            }

            dimensions.push(DimensionMark {
                constraint: id,
                layout,
                frame: dimension.frame,
                text: text.to_owned(),
                standing: dimension.standing,
                label,
            });
        }

        clear_leaders(&mut dimensions, &led, screen, &key);
        dimensions.sort_by_key(|mark| mark.constraint);

        let (hide_glyphs, keep_redundant_glyphs) =
            excessive_glyphs(&measures.groups, screen, &key, view, previous.glyphs);

        let glyphs = if key.glyphs {
            let mut blocked = annotation_layout::obstacles();

            for rect in dimensions.iter().filter_map(|mark| mark.label) {
                blocked.add(footprint(key.rect, rect.expand(GLYPH_CLEARANCE)));
            }

            let screen_centre = measures.centre.and_then(|centre| screen.to_screen(centre));
            place_glyphs(
                &measures.groups,
                screen,
                &key,
                screen_centre,
                blocked,
                (hide_glyphs, keep_redundant_glyphs),
            )
        } else {
            Vec::new()
        };
        let in_view = |at: &Vector2| at.x >= 0.0 && at.y >= 0.0 && at.x <= view.x && at.y <= view.y;
        let mut spaced = ScreenCells::over(view, COLLAPSED_SPACING);

        collapsed.retain(|mark: &CollapsedMark| in_view(&mark.center) && spaced.take(mark.center));
        collapsed.sort_by_key(|mark| mark.constraint);

        let all_open_ends = open_end_marks(
            measures
                .open_ends
                .iter()
                .filter_map(|(_, end)| screen.to_screen(*end))
                .filter(in_view),
            view,
        );
        let hide_open_ends = key.auto_hide
            && should_auto_hide(
                all_open_ends.rings.len() + all_open_ends.clusters.len(),
                previous.open_ends,
                AUTO_HIDE_OPEN_ENDS,
                AUTO_SHOW_OPEN_ENDS,
            );

        let open_ends = if hide_open_ends {
            if key.kept.is_empty() {
                OpenEndMarks::default()
            } else {
                open_end_marks(
                    measures
                        .open_ends
                        .iter()
                        .filter(|(entity, _)| key.is_kept(*entity))
                        .filter_map(|(_, end)| screen.to_screen(*end))
                        .filter(in_view),
                    view,
                )
            }
        } else {
            all_open_ends
        };
        let all_beyond: Vec<(EntityId, [Vector2; 2])> = measures
            .beyond
            .iter()
            .filter_map(|(entity, [end, at])| {
                let (end, at) = (screen.to_screen(*end)?, screen.to_screen(*at)?);
                (in_view(&at) || in_view(&end)).then_some((*entity, [end, at]))
            })
            .collect();
        let hide_beyond = key.auto_hide
            && should_auto_hide(
                all_beyond.len(),
                previous.beyond,
                AUTO_HIDE_BEYOND,
                AUTO_SHOW_BEYOND,
            );

        let beyond = all_beyond
            .into_iter()
            .filter(|(entity, _)| !hide_beyond || key.is_kept(*entity))
            .map(|(_, segment)| segment)
            .collect();
        Self {
            key,
            dimensions,
            collapsed,
            glyphs,
            open_ends,
            beyond,
            auto_hidden: AutoHidden {
                dimensions: hide_dimensions,
                glyphs: hide_glyphs,
                open_ends: hide_open_ends,
                beyond: hide_beyond,
            },
        }
    }

    fn dimension(&self, constraint: ConstraintId) -> Option<&DimensionMark> {
        self.dimensions
            .iter()
            .find(|mark| mark.constraint == constraint)
    }
}

struct ScreenGrid {
    cells_per_point: f64,
    columns: usize,
    rows: usize,
}

impl ScreenGrid {
    fn over(view: Vector2, cell: f64) -> Self {
        let cells_per_point = cell.recip();
        let span = |length: f64| (length.max(0.0) * cells_per_point) as usize + 1;
        Self {
            cells_per_point,
            columns: span(view.x),
            rows: span(view.y),
        }
    }

    fn len(&self) -> usize {
        self.columns.saturating_mul(self.rows)
    }

    fn index(&self, at: Vector2) -> Option<usize> {
        let cell = at * self.cells_per_point;
        let inside = cell.x >= 0.0 && cell.y >= 0.0;
        let (column, row) = (cell.x as usize, cell.y as usize);
        (inside && column < self.columns && row < self.rows).then(|| row * self.columns + column)
    }
}

struct ScreenCells {
    grid: ScreenGrid,
    taken: Vec<u64>,
}

impl ScreenCells {
    fn over(view: Vector2, cell: f64) -> Self {
        let grid = ScreenGrid::over(view, cell);
        Self {
            taken: vec![0; grid.len().div_ceil(64)],
            grid,
        }
    }

    fn take(&mut self, at: Vector2) -> bool {
        let Some(index) = self.grid.index(at) else {
            return false;
        };
        let Some(word) = self.taken.get_mut(index / 64) else {
            return false;
        };
        let bit = 1_u64 << (index % 64);

        let free = *word & bit == 0;

        *word |= bit;
        free
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct RingTally {
    rings: usize,
    ends: usize,
    sum: Vector2,
}

fn open_end_marks(ends: impl Iterator<Item = Vector2>, view: Vector2) -> OpenEndMarks {
    let mut fine = ScreenCells::over(view, RING_MERGE);
    let coarse = ScreenGrid::over(view, RING_CLUSTER_CELL);
    let mut tallies = vec![RingTally::default(); coarse.len()];
    let mut rings = Vec::new();

    for at in ends {
        let Some((cell, tally)) = coarse
            .index(at)
            .and_then(|cell| Some((cell, tallies.get_mut(cell)?)))
        else {
            continue;
        };

        tally.ends += 1;
        tally.sum += at;

        if fine.take(at) {
            tally.rings += 1;
            rings.push((at, cell));
        }
    }

    let dense = |tally: &RingTally| tally.rings > MOST_RINGS_PER_CELL;
    OpenEndMarks {
        rings: rings
            .into_iter()
            .filter(|(_, cell)| !tallies.get(*cell).is_some_and(dense))
            .map(|(at, _)| at)
            .collect(),
        clusters: tallies
            .iter()
            .filter(|tally| dense(tally))
            .map(|tally| RingCluster {
                center: tally.sum / tally.ends as f64,
                ends: tally.ends,
            })
            .collect(),
    }
}

fn place_glyphs(
    groups: &[GlyphGroup],
    screen: &impl Screen,
    key: &ViewKey,
    screen_centre: Option<Vector2>,
    mut blocked: Obstacles,
    (hide_glyphs, keep_redundant): (bool, bool),
) -> Vec<GlyphMark> {
    let half = Vector2::splat(f64::from(GLYPH_SIZE / 2.0 + GLYPH_CLEARANCE));
    let view = Vector2::new(f64::from(key.rect.width()), f64::from(key.rect.height()));
    let (kept, thinned): (Vec<_>, Vec<_>) = groups
        .iter()
        .partition(|group| key.group_thinning(group) == Thinning::Never);

    let ordered = kept
        .into_iter()
        .map(|group| (group, Thinning::Never))
        .chain(
            thinned
                .into_iter()
                .map(|group| (group, Thinning::WhenCrowded)),
        );
    let mut glyphs = Vec::new();

    for (group, thinning) in ordered {
        if hide_glyphs && thinning == Thinning::WhenCrowded {
            let problem = group.items.iter().any(|item| {
                item.standing == Standing::Conflicting
                    || (item.standing == Standing::Redundant && keep_redundant)
            });

            if !problem {
                continue;
            }
        }

        let Some(anchor) = group.site.and_then(|site| site.on_screen(screen)) else {
            continue;
        };
        let collapsible = thinning == Thinning::WhenCrowded
            && group.items.iter().all(|item| item.standing.collapsible());

        if collapsible && annotation_layout::collapses(anchor) {
            continue;
        }

        let Some(place) = annotation_layout::within_view(anchor, view) else {
            continue;
        };
        let (stacked, hidden) = if group.items.len() > MAX_STACKED {
            group.items.split_at(MAX_STACKED - 1)
        } else {
            (group.items.as_slice(), &[][..])
        };

        let slots = stacked.len() + usize::from(!hidden.is_empty());
        let Some(mut positions) =
            annotation_layout::place_glyphs(place, slots, screen_centre, half, &blocked, thinning)
        else {
            continue;
        };

        for center in &positions {
            blocked.add(Footprint {
                center: *center,
                half,
            });
        }

        let beyond_at = (!hidden.is_empty()).then(|| positions.pop()).flatten();

        glyphs.extend(
            stacked
                .iter()
                .zip(positions)
                .map(|(item, center)| GlyphMark {
                    constraint: item.constraint,
                    anchor: group.anchor,
                    kind: item.kind,
                    center,
                    standing: item.standing,
                    hover: Hover::Glyph(item.constraint),
                }),
        );

        if let (Some(center), Some(first)) = (beyond_at, hidden.first()) {
            glyphs.push(GlyphMark {
                constraint: first.constraint,
                anchor: group.anchor,
                kind: first.kind,
                center,
                standing: first.standing,
                hover: Hover::Beyond(hidden.iter().map(|item| item.constraint).collect()),
            });
        }
    }
    glyphs
}

struct Standings<'a> {
    conflicting: Vec<ConstraintId>,
    inactive: Vec<ConstraintId>,
    solution: Option<&'a SketchSolution>,
}

impl<'a> Standings<'a> {
    fn load(model: &'a Model, feature: FeatureId, definition: &Sketch) -> Self {
        let conflicting = match model
            .evaluation()
            .feature(feature)
            .map(|status| &status.state)
        {
            Some(FeatureState::Failed(error)) => error.constraints.clone(),
            Some(
                FeatureState::UpToDate
                | FeatureState::Waiting(_)
                | FeatureState::Outdated
                | FeatureState::Suppressed
                | FeatureState::RolledBack,
            )
            | None => Vec::new(),
        };
        Self {
            conflicting,
            inactive: definition.inactive().collect(),
            solution: sketch_status::up_to_date_solution(model.evaluation(), feature),
        }
    }

    fn of(&self, constraint: ConstraintId) -> Standing {
        if self.inactive.contains(&constraint) {
            Standing::Inactive
        } else if self.conflicting.contains(&constraint) {
            Standing::Conflicting
        } else if self
            .solution
            .and_then(|solution| solution.redundancy(constraint))
            .is_some()
        {
            Standing::Redundant
        } else {
            Standing::Normal
        }
    }
}

fn extent_of(sketch: &Sketch) -> f64 {
    sketch
        .entities()
        .filter_map(|(_, entity)| match entity {
            Entity::Point(position) => Some(position.x.abs().max(position.y.abs())),
            Entity::Line { .. }
            | Entity::Circle { .. }
            | Entity::Arc { .. }
            | Entity::Spline { .. }
            | Entity::Ellipse { .. }
            | Entity::EllipticalArc { .. } => None,
        })
        .fold(0.0, larger)
}

fn centre_of(sketch: &Sketch) -> Option<Point2> {
    let points: Vec<Point2> = sketch
        .entities()
        .filter_map(|(_, entity)| match entity {
            Entity::Point(position) => Some(*position),
            Entity::Line { .. }
            | Entity::Circle { .. }
            | Entity::Arc { .. }
            | Entity::Spline { .. }
            | Entity::Ellipse { .. }
            | Entity::EllipticalArc { .. } => None,
        })
        .collect();
    let first = *points.first()?;

    let (low, high) = points.iter().fold((first, first), |(low, high), point| {
        (low.min(*point), high.max(*point))
    });
    Some((low + high) / 2.0)
}

fn preview_label_text(model: &Model, constraint: &Constraint, expression: &Expression) -> String {
    let text = model.document().expression_text(expression);
    match constraint {
        Constraint::Radius { .. }
        | Constraint::MajorRadius { .. }
        | Constraint::MinorRadius { .. } => format!("{RADIUS_PREFIX}{text}"),
        Constraint::Rho { .. } => format!("{RHO_PREFIX}{text}"),

        Constraint::Diameter { .. } | Constraint::AxisDiameter { .. } => {
            format!("{DIAMETER_PREFIX}{text}")
        }

        _ => text,
    }
}

fn label_text(
    model: &Model,
    shown: &Sketch,
    id: ConstraintId,
    constraint: &Constraint,
    expression: &Expression,
) -> String {
    let measured = shown
        .measured(constraint)
        .filter(|_| !shown.is_active(id))
        .and_then(|value| {
            let quantity = match constraint.dimension_kind()? {
                Dimension::ANGLE => Quantity::angle(value),
                Dimension::NONE => Quantity::plain(value),
                _ => Quantity::length(value),
            };
            Some(model.units().show(quantity))
        });
    let text = match measured {
        Some(value) => format!("({value})"),

        None => {
            let text = model.document().expression_text(expression);
            match field::value_preview(
                model.parameters(),
                expression,
                constraint.dimension_kind(),
                model.units(),
            ) {
                Some(value) => format!("{text} {value}"),
                None => text,
            }
        }
    };
    match constraint {
        Constraint::Radius { .. }
        | Constraint::MajorRadius { .. }
        | Constraint::MinorRadius { .. } => format!("{RADIUS_PREFIX}{text}"),
        Constraint::Rho { .. } => format!("{RHO_PREFIX}{text}"),

        Constraint::Diameter { .. } | Constraint::AxisDiameter { .. } => {
            format!("{DIAMETER_PREFIX}{text}")
        }

        _ => text,
    }
}

pub struct Surface<'a> {
    pub rect: Rect,
    pub screen: &'a SketchScreen,
    pub feature: FeatureId,
    pub interactive: bool,
    pub aim: Option<Pos2>,
    pub glyphs: bool,
    pub auto_hide: bool,
    pub highlight: Option<Pickable>,
    pub first_dimension_scales: bool,
    pub outside: bool,
    pub taken: &'a [Rect],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct OpenField {
    feature: FeatureId,
    constraint: ConstraintId,
    focus_pending: bool,
    select_all_pending: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FieldRequest {
    feature: FeatureId,
    constraint: ConstraintId,
    frames_left: u8,
}

#[derive(Clone, Debug, PartialEq)]
struct BeyondMenu {
    feature: FeatureId,
    pos: Pos2,
    constraints: Vec<ConstraintId>,
}

#[derive(Clone, Debug, Default)]
pub struct Annotations {
    hovered: Option<Pickable>,
    secondary_clicked: Option<(Pos2, Pickable)>,
    beyond_menu: Option<BeyondMenu>,
    field: Option<OpenField>,
    request: Option<FieldRequest>,
    texts: LabelTexts,
    dragging: Option<LabelDrag>,
    dropped: Option<LabelDrag>,
    measures: Option<Measures>,
    marks: Option<Marks>,
    #[cfg(test)]
    layouts: usize,
}

struct Placed {
    pickable: Option<Pickable>,
    hit: Rect,
    key: MarkKey,
    hover: Hover,
    label: Option<(Vector2, LabelFrame)>,
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
enum MarkKey {
    Constraint(ConstraintId, Option<EntityId>),
    OpenEnds(usize),
}

impl MarkKey {
    fn constraint(self) -> Option<ConstraintId> {
        match self {
            Self::Constraint(constraint, _) => Some(constraint),
            Self::OpenEnds(_) => None,
        }
    }
}

fn annotation_id(feature: FeatureId, key: MarkKey) -> Id {
    Id::unique(("sketch-annotation", feature, key))
}

struct PointerReach {
    pointers: Vec<Pos2>,
    dragged: Option<ConstraintId>,
    focused: Option<Id>,
}

impl PointerReach {
    fn of(ui: &Ui, dragging: Option<LabelDrag>) -> Self {
        let pointers = ui.input(|input| {
            [
                input.pointer.hover_pos(),
                input.pointer.interact_pos(),
                input.pointer.press_origin(),
            ]
            .into_iter()
            .flatten()
            .collect()
        });
        Self {
            pointers,
            dragged: dragging.map(|drag| drag.constraint),
            focused: ui.memory(|memory| memory.focused()),
        }
    }

    fn reaches(&self, feature: FeatureId, target: &Placed) -> bool {
        let near = target.hit.expand(POINTER_REACH);
        self.pointers.iter().any(|pointer| near.contains(*pointer))
            || (target.label.is_some()
                && self.dragged.is_some()
                && self.dragged == target.key.constraint())
            || self
                .focused
                .is_some_and(|focused| focused == annotation_id(feature, target.key))
    }
}

impl Annotations {
    pub fn hovered(&self) -> Option<Pickable> {
        self.hovered
    }

    pub fn take_secondary_click(&mut self) -> Option<(Pos2, Pickable)> {
        self.secondary_clicked.take()
    }

    pub fn paint_preview(
        ui: &Ui,
        model: &Model,
        surface: &Surface<'_>,
        shown: &Sketch,
        constraint: &Constraint,
        label_at: Option<Point2>,
        labels: &mut canvas::Labels,
    ) {
        let Some(measured) = annotation::measured(shown, constraint) else {
            return;
        };
        let Some(expression) = constraint.dimension() else {
            return;
        };
        let text = preview_label_text(model, constraint, expression);
        let painter = ui.painter_at(surface.rect);

        let galley = painter.layout_no_wrap(text, canvas::body(), Color32::PLACEHOLDER);
        let Some(layout) = annotation_layout::layout(
            &measured,
            surface.screen,
            centre_of(shown),
            0,
            label_at,
            to_vector(canvas::chip_size(galley.size())),
        ) else {
            return;
        };

        let rect = label_rect(surface.rect, &layout, galley.size());
        let color = canvas::chrome(ui.ctx()).prompt;

        paint_measure(&painter, surface.rect, &layout, color);
        labels.add(ui.ctx(), rect, galley, color);
    }

    pub fn auto_hidden(&self) -> AutoHidden {
        self.marks
            .as_ref()
            .map_or_else(AutoHidden::default, |marks| marks.auto_hidden)
    }

    pub fn label_place(&self, feature: FeatureId, constraint: ConstraintId) -> Option<LabelPlace> {
        let mark = self
            .marks
            .as_ref()
            .filter(|marks| marks.key.sketch.feature == feature)?
            .dimension(constraint)?;
        Some(LabelPlace {
            at: mark.layout.at,
            frame: mark.frame?,
        })
    }

    #[cfg(test)]
    pub fn layouts(&self) -> usize {
        self.layouts
    }

    pub fn label_rects(&self) -> impl Iterator<Item = Rect> + '_ {
        self.marks
            .iter()
            .flat_map(|marks| &marks.dimensions)
            .filter_map(|mark| mark.label)
    }

    #[cfg(test)]
    pub fn laid_out(&self) -> Vec<ConstraintId> {
        self.marks
            .iter()
            .flat_map(|marks| &marks.dimensions)
            .map(|mark| mark.constraint)
            .collect()
    }

    #[cfg(test)]
    pub fn collapsed(&self) -> Vec<(ConstraintId, Vector2)> {
        self.marks
            .iter()
            .flat_map(|marks| &marks.collapsed)
            .map(|mark| (mark.constraint, mark.center))
            .collect()
    }

    #[cfg(test)]
    pub fn open_end_rings(&self) -> (Vec<Vector2>, Vec<(Vector2, usize)>) {
        self.marks.as_ref().map_or_else(Default::default, |marks| {
            (
                marks.open_ends.rings.clone(),
                marks
                    .open_ends
                    .clusters
                    .iter()
                    .map(|cluster| (cluster.center, cluster.ends))
                    .collect(),
            )
        })
    }

    #[cfg(test)]
    pub fn glyph_centres(&self) -> Vec<(EntityId, Vector2)> {
        self.marks
            .iter()
            .flat_map(|marks| &marks.glyphs)
            .map(|mark| (mark.anchor, mark.center))
            .collect()
    }

    pub fn shown_dimensions(&self) -> Vec<ConstraintId> {
        let Some(marks) = &self.marks else {
            return Vec::new();
        };
        let mut shown: Vec<ConstraintId> = marks
            .dimensions
            .iter()
            .filter(|mark| mark.label.is_some())
            .map(|mark| mark.constraint)
            .chain(marks.collapsed.iter().map(|mark| mark.constraint))
            .collect();

        shown.sort_unstable();
        shown.dedup();
        shown
    }

    pub fn field_feature(&self) -> Option<FeatureId> {
        self.field.map(|open| open.feature)
    }

    pub fn request_field(&mut self, feature: FeatureId, constraint: ConstraintId) {
        self.request = Some(FieldRequest {
            feature,
            constraint,
            frames_left: REQUEST_FRAMES,
        });
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    fn forget_marks(&mut self) {
        self.field = None;
        self.measures = None;
        self.marks = None;
    }

    fn forced(&self, selection: &Selection, surface: &Surface<'_>) -> Vec<ConstraintId> {
        let feature = surface.feature;
        let mut forced: Vec<ConstraintId> = selection
            .iter()
            .chain(surface.highlight)
            .filter_map(|pickable| match pickable {
                Pickable::SketchConstraint {
                    feature: owner,
                    constraint,
                } if owner == feature => Some(constraint),
                _ => None,
            })
            .chain(self.field.map(|open| open.constraint))
            .chain(self.request.map(|request| request.constraint))
            .collect();

        forced.sort_unstable();
        forced.dedup();
        forced
    }

    fn kept(selection: &Selection, feature: FeatureId, definition: &Sketch) -> Vec<EntityId> {
        let mut chosen = 0_usize;
        let mut kept = Vec::new();

        for pickable in selection.iter() {
            let Pickable::SketchEntity {
                feature: owner,
                entity,
            } = pickable
            else {
                continue;
            };

            if owner != feature {
                continue;
            }

            chosen += 1;

            if chosen > MAX_KEPT_ENTITIES {
                return Vec::new();
            }

            kept.push(entity);

            if let Some(item) = definition.entity(entity) {
                kept.extend(item.points());
            }
        }

        kept.sort_unstable();
        kept.dedup();
        kept
    }

    fn refresh_marks(
        &mut self,
        painter: &egui::Painter,
        model: &Model,
        surface: &Surface<'_>,
        selection: &Selection,
    ) -> Option<Marks> {
        let dragged = self
            .dragging
            .and_then(|drag| Some((drag.constraint, drag.offset?)));
        let owner = model.document().feature(surface.feature)?;
        let definition = owner.kind.sketch()?;
        let shown = model.displayed_sketch(owner)?;

        self.texts.refresh(painter, model, surface.feature);

        let sketch = SketchKey::of(
            model,
            surface.feature,
            dragged.map(|(id, _)| id),
            surface.outside,
        );
        let measures = match self.measures.take() {
            Some(measures) if measures.key == sketch => measures,
            _ => Measures::collect(model, sketch, definition, &shown),
        };
        let key = ViewKey {
            sketch,
            screen: *surface.screen,
            rect: surface.rect,
            units: model.units(),
            dragged: dragged.map(|(_, offset)| offset),
            editing: self.field.map(|open| open.constraint),
            forced: self.forced(selection, surface),
            kept: Self::kept(selection, surface.feature, definition),
            glyphs: surface.glyphs,
            auto_hide: surface.auto_hide,
            taken: surface.taken.to_vec(),
        };

        let marks = match self.marks.take() {
            Some(marks) if marks.key == key => marks,

            prior => {
                let previous = prior
                    .filter(|marks| {
                        marks.key.sketch.feature == surface.feature && marks.key.auto_hide
                    })
                    .map_or_else(AutoHidden::default, |marks| marks.auto_hidden);

                #[cfg(test)]
                {
                    self.layouts += 1;
                }
                Marks::lay_out(
                    painter,
                    model,
                    &measures,
                    [definition, &shown],
                    key,
                    previous,
                    &mut self.texts,
                )
            }
        };

        self.measures = Some(measures);
        Some(marks)
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        model: &Model,
        surface: &Surface<'_>,
        selection: &mut Selection,
        actions: &mut Vec<Action>,
        labels: &mut canvas::Labels,
    ) {
        self.hovered = None;
        self.secondary_clicked = None;
        self.beyond_menu = self.beyond_menu.take().filter(|menu| {
            menu.feature == surface.feature && surface.interactive && !surface.outside
        });
        self.dragging = self
            .dragging
            .filter(|drag| drag.feature == surface.feature && surface.interactive);
        self.field = self.field.filter(|open| open.feature == surface.feature);
        self.request = self
            .request
            .filter(|request| request.feature == surface.feature);

        let painter = ui.painter_at(surface.rect);
        let Some(marks) = self.refresh_marks(&painter, model, surface, selection) else {
            self.forget_marks();
            return;
        };

        self.open_requested(model, &marks);

        let shown_labels: Vec<Option<(Arc<Galley>, Rect)>> = marks
            .dimensions
            .iter()
            .map(|mark| {
                mark.label.map(|rect| {
                    let galley = painter.layout_no_wrap(
                        mark.text.clone(),
                        canvas::body(),
                        Color32::PLACEHOLDER,
                    );
                    (galley, rect)
                })
            })
            .collect();
        let pickable = |constraint| Pickable::SketchConstraint {
            feature: surface.feature,
            constraint,
        };
        let placed = marks
            .dimensions
            .iter()
            .filter_map(|mark| {
                mark.label.map(|rect| Placed {
                    pickable: Some(pickable(mark.constraint)),
                    hit: rect,
                    key: MarkKey::Constraint(mark.constraint, None),
                    hover: Hover::Dimension(mark.constraint),
                    label: mark.frame.map(|frame| {
                        let centre = rect.center() - surface.rect.min;
                        (
                            Vector2::new(f64::from(centre.x), f64::from(centre.y)),
                            frame,
                        )
                    }),
                })
            })
            .chain(marks.collapsed.iter().map(|mark| Placed {
                pickable: Some(pickable(mark.constraint)),
                hit: Rect::from_center_size(
                    to_pos(surface.rect, mark.center),
                    egui::Vec2::splat(COLLAPSED_HIT_SIZE),
                ),
                key: MarkKey::Constraint(mark.constraint, None),
                hover: Hover::Collapsed(mark.constraint),
                label: None,
            }))
            .chain(marks.glyphs.iter().map(|mark| Placed {
                pickable: Some(pickable(mark.constraint)),
                hit: Rect::from_center_size(
                    to_pos(surface.rect, mark.center),
                    egui::Vec2::splat(GLYPH_HIT_SIZE),
                ),
                key: MarkKey::Constraint(mark.constraint, Some(mark.anchor)),
                hover: mark.hover.clone(),
                label: None,
            }))
            .chain(
                marks
                    .open_ends
                    .clusters
                    .iter()
                    .enumerate()
                    .map(|(index, cluster)| Placed {
                        pickable: None,
                        hit: Rect::from_center_size(
                            to_pos(surface.rect, cluster.center),
                            egui::Vec2::splat(CLUSTER_RADIUS * 2.0),
                        ),
                        key: MarkKey::OpenEnds(index),
                        hover: Hover::OpenEnds(cluster.ends),
                        label: None,
                    }),
            );

        if surface.interactive
            && let Some(definition) = model
                .document()
                .feature(surface.feature)
                .and_then(|owner| owner.kind.sketch())
        {
            let reach = PointerReach::of(ui, self.dragging);

            for target in placed.filter(|target| reach.reaches(surface.feature, target)) {
                self.interact(ui, surface, target, selection, model.document(), definition);
            }
        }

        if let Some(drop) = self.dropped.take()
            && let Some(offset) = drop.offset
        {
            let mut transaction = sketch_tools::settled_transaction(
                model,
                drop.feature,
                MOVE_LABEL_TRANSACTION.to_owned(),
            );

            transaction.set_sketch_label(drop.feature, drop.constraint, Some(offset));
            actions.push(Action::Apply(transaction.finish()));
        }

        let chrome = canvas::chrome(ui.ctx());
        let color = |constraint, standing| {
            let pickable = pickable(constraint);
            if self.hovered == Some(pickable) || surface.highlight == Some(pickable) {
                chrome.hovered
            } else if selection.contains(pickable) {
                chrome.selected
            } else {
                match standing {
                    Standing::Normal => chrome.dimension,
                    Standing::Conflicting => chrome.error,
                    Standing::Redundant => chrome.warning,
                    Standing::Inactive => chrome.muted,
                }
            }
        };
        let framed = |standing: Standing| {
            appearance::is_high_contrast(ui)
                .then(|| standing.frame())
                .flatten()
        };

        for mark in &marks.collapsed {
            painter.circle_filled(
                to_pos(surface.rect, mark.center),
                COLLAPSED_RADIUS,
                color(mark.constraint, mark.standing),
            );
        }

        for mark in &marks.dimensions {
            paint_measure(
                &painter,
                surface.rect,
                &mark.layout,
                color(mark.constraint, mark.standing),
            );
        }

        for [end, at] in &marks.beyond {
            let (end, at) = (to_pos(surface.rect, *end), to_pos(surface.rect, *at));

            painter.extend(Shape::dashed_line(
                &[end, at],
                Stroke::new(STROKE_WIDTH, chrome.muted),
                BEYOND_DASH,
                BEYOND_DASH,
            ));
            painter.circle_stroke(at, BEYOND_RADIUS, Stroke::new(RING_WIDTH, chrome.muted));
        }

        let ring = Stroke::new(RING_WIDTH, chrome.warning);

        for end in &marks.open_ends.rings {
            painter.circle_stroke(to_pos(surface.rect, *end), OPEN_END_RADIUS, ring);
        }

        for cluster in &marks.open_ends.clusters {
            let center = to_pos(surface.rect, cluster.center);

            painter.circle_stroke(center, OPEN_END_RADIUS, ring);
            painter.circle_stroke(center, CLUSTER_RADIUS, ring);
        }

        for mark in &marks.glyphs {
            let center = to_pos(surface.rect, mark.center);
            let tint = color(mark.constraint, mark.standing);
            match &mark.hover {
                Hover::Beyond(hidden) => paint_beyond(&painter, center, hidden.len(), tint),

                Hover::Dimension(_)
                | Hover::Collapsed(_)
                | Hover::Glyph(_)
                | Hover::OpenEnds(_) => {
                    paint_glyph(&painter, center, mark.kind, tint);

                    if let Some(frame) = framed(mark.standing) {
                        let glyph = Rect::from_center_size(center, egui::Vec2::splat(GLYPH_SIZE));

                        painter.extend(frame_shapes(glyph, frame, tint));
                    }
                }
            }
        }

        for (mark, (galley, rect)) in marks
            .dimensions
            .iter()
            .zip(shown_labels)
            .filter_map(|(mark, label)| Some((mark, label?)))
        {
            if surface
                .aim
                .is_some_and(|at| rect.expand(AIM_CLEARANCE).contains(at))
            {
                continue;
            }

            let tint = color(mark.constraint, mark.standing);

            labels.add(ui.ctx(), rect, galley, tint);

            if let Some(frame) = framed(mark.standing) {
                labels.extend(frame_shapes(rect, frame, tint));
            }
        }

        self.show_beyond_menu(ui, model, surface, selection, actions);
        self.show_field(ui, model, surface, &marks, actions);
        self.marks = Some(marks);
    }

    fn show_beyond_menu(
        &mut self,
        ui: &Ui,
        model: &Model,
        surface: &Surface<'_>,
        selection: &mut Selection,
        actions: &mut Vec<Action>,
    ) {
        let Some(menu) = self.beyond_menu.clone() else {
            return;
        };
        let Some(sketch) = model
            .document()
            .feature(menu.feature)
            .and_then(|owner| owner.kind.sketch())
        else {
            self.beyond_menu = None;
            return;
        };

        let existing: Vec<ConstraintId> = menu
            .constraints
            .iter()
            .copied()
            .filter(|id| sketch.constraint(*id).is_some())
            .collect();

        if existing.is_empty()
            || ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, Key::Escape))
        {
            self.beyond_menu = None;
            return;
        }

        let mut close = false;

        let area = egui::Area::new(Id::unique(("beyond-constraints", menu.feature)))
            .order(Order::Foreground)
            .fixed_pos(menu.pos)
            .constrain_to(surface.rect)
            .show(ui.ctx(), |ui| {
                egui::Frame::menu(ui.style()).show(ui, |ui| {
                    ui.label(widgets::muted("More constraints", ui));

                    for id in existing {
                        let pickable = Pickable::SketchConstraint {
                            feature: menu.feature,
                            constraint: id,
                        };
                        let active = sketch.is_active(id);
                        let description = sketch.describe_constraint(id);

                        let label = if active {
                            description.clone()
                        } else {
                            format!("{description} (disabled)")
                        };

                        ui.horizontal(|ui| {
                            let chosen = widgets::menu_item(ui, icons::SELECT, &label, None);

                            if chosen.hovered() {
                                self.hovered = Some(pickable);
                            }

                            if chosen.clicked() {
                                let toggle = ui.input(|input| {
                                    input.modifiers.shift || input.modifiers.command
                                });

                                if toggle {
                                    selection.toggle(pickable);
                                } else {
                                    selection.replace_with(pickable);
                                }

                                close = true;
                            }

                            let toggle_hover = if active {
                                format!("Disable {description}")
                            } else {
                                format!("Enable {description}")
                            };
                            let toggled = widgets::icon_button(
                                ui,
                                icons::command(Command::ToggleConstraintActive),
                                &toggle_hover,
                            );

                            if toggled.hovered() {
                                self.hovered = Some(pickable);
                            }

                            if toggled.clicked()
                                && let Some(change) =
                                    sketch_tools::ActivityChange::of(sketch, &[id])
                            {
                                actions.push(Action::Apply(change.transaction(
                                    model,
                                    menu.feature,
                                    sketch,
                                )));
                                close = true;
                            }

                            let deleted = widgets::icon_button(
                                ui,
                                icons::DELETE,
                                &format!("Delete {description}"),
                            );

                            if deleted.hovered() {
                                self.hovered = Some(pickable);
                            }

                            if deleted.clicked() {
                                actions.push(Action::Apply(sketch_tools::remove_items(
                                    model,
                                    menu.feature,
                                    format!("Delete {description}"),
                                    Vec::new(),
                                    vec![id],
                                )));
                                close = true;
                            }
                        });
                    }
                });
            });
        let clicked_outside = ui.input(|input| {
            input.pointer.any_pressed()
                && input
                    .pointer
                    .interact_pos()
                    .is_some_and(|pos| !area.response.rect.contains(pos))
        });

        if close || clicked_outside {
            self.beyond_menu = None;
        }
    }

    fn open_requested(&mut self, model: &Model, marks: &Marks) {
        let Some(request) = self.request else {
            return;
        };

        if marks.dimension(request.constraint).is_some() {
            self.open(request.feature, request.constraint);
            self.request = None;
            return;
        }

        let exists = model
            .document()
            .feature(request.feature)
            .and_then(|owner| owner.kind.sketch())
            .is_some_and(|sketch| sketch.constraint(request.constraint).is_some());

        self.request = if exists {
            Some(request)
        } else {
            request
                .frames_left
                .checked_sub(1)
                .map(|frames_left| FieldRequest {
                    frames_left,
                    ..request
                })
        };
    }

    fn open(&mut self, feature: FeatureId, constraint: ConstraintId) {
        self.field = Some(OpenField {
            feature,
            constraint,
            focus_pending: true,
            select_all_pending: true,
        });
    }

    fn interact(
        &mut self,
        ui: &Ui,
        surface: &Surface<'_>,
        target: Placed,
        selection: &mut Selection,
        document: &Document,
        definition: &Sketch,
    ) {
        let hit = target.hit.intersect(surface.rect);

        if !hit.is_positive() {
            return;
        }

        let sense = match (target.pickable, target.label) {
            (Some(_), Some(_)) if !surface.outside => Sense::click_and_drag(),
            (Some(_), _) => Sense::CLICK,
            (None, _) => Sense::hover(),
        };
        let response = ui.interact(hit, annotation_id(surface.feature, target.key), sense);

        if let Some(pickable) = target.pickable {
            self.pick(ui, surface, &target, pickable, &response, selection);
            Self::offer(document, surface.feature, &target, &response);
        }

        response.on_hover_ui(|ui| {
            ui.label(target.hover.describe(definition, surface.outside));
        });
    }

    fn pick(
        &mut self,
        ui: &Ui,
        surface: &Surface<'_>,
        target: &Placed,
        pickable: Pickable,
        response: &egui::Response,
        selection: &mut Selection,
    ) {
        if response.hovered() {
            self.hovered = Some(pickable);
        }

        if let (Some((label, frame)), Pickable::SketchConstraint { constraint, .. }) =
            (target.label, pickable)
            && !surface.outside
        {
            self.drag_label(surface, response, constraint, label, frame);
        }

        if response.clicked() && !surface.outside && !completion::take_click(ui.ctx()) {
            if let Hover::Beyond(hidden) = &target.hover {
                self.beyond_menu = Some(BeyondMenu {
                    feature: surface.feature,
                    pos: response.rect.center_bottom(),
                    constraints: hidden.clone(),
                });
            }

            let toggle = ui.input(|input| input.modifiers.shift || input.modifiers.command);
            if toggle {
                selection.toggle(pickable);
            } else {
                selection.replace_with(pickable);
            }
        }

        if response.secondary_clicked() && !surface.outside {
            if !selection.contains(pickable) {
                selection.replace_with(pickable);
            }

            let pos = response
                .interact_pointer_pos()
                .unwrap_or_else(|| response.rect.center());

            self.secondary_clicked = Some((pos, pickable));
        }

        if matches!(target.hover, Hover::Dimension(_) | Hover::Collapsed(_))
            && response.double_clicked()
            && let Pickable::SketchConstraint {
                feature,
                constraint,
            } = pickable
        {
            self.request_field(feature, constraint);
        }
    }

    fn offer(document: &Document, feature: FeatureId, target: &Placed, response: &egui::Response) {
        let (Hover::Dimension(constraint) | Hover::Collapsed(constraint)) = target.hover else {
            return;
        };

        if !response.hovered() {
            return;
        }

        let expression = document
            .feature(feature)
            .and_then(|owner| owner.kind.sketch())
            .and_then(|sketch| sketch.constraint(constraint))
            .and_then(Constraint::dimension);

        if let Some(expression) = expression {
            completion::offer_insertion(
                &response.ctx,
                completion::dimension_text(document, expression),
            );
        }
    }

    fn drag_label(
        &mut self,
        surface: &Surface<'_>,
        response: &egui::Response,
        constraint: ConstraintId,
        label: Vector2,
        frame: LabelFrame,
    ) {
        let within = |position: Pos2| {
            let offset = position - surface.rect.min;
            Vector2::new(f64::from(offset.x), f64::from(offset.y))
        };
        let pointer = response.interact_pointer_pos().map(within);
        let pressed = response
            .ctx
            .input(|input| input.pointer.press_origin())
            .map(within);

        if response.drag_started()
            && let Some(pressed) = pressed
        {
            self.dragging = Some(LabelDrag {
                feature: surface.feature,
                constraint,
                grab: label - pressed,
                offset: None,
            });
        }

        let Some(mut drag) = self.dragging.filter(|drag| drag.constraint == constraint) else {
            return;
        };

        if response.dragged()
            && let Some(at) =
                pointer.and_then(|pointer| surface.screen.to_sketch(pointer + drag.grab))
        {
            drag.offset = Some(frame.offset_of(at));
            self.dragging = Some(drag);
        }

        if response.drag_stopped() {
            self.dragging = None;
            self.dropped = Some(drag);
        }
    }

    fn show_field(
        &mut self,
        ui: &Ui,
        model: &Model,
        surface: &Surface<'_>,
        marks: &Marks,
        actions: &mut Vec<Action>,
    ) {
        let Some(mut open) = self.field else {
            return;
        };
        let document = model.document();

        let expression = document
            .feature(open.feature)
            .and_then(|owner| owner.kind.sketch())
            .and_then(|sketch| sketch.constraint(open.constraint))
            .and_then(Constraint::dimension);
        let (Some(expression), Some(mark)) = (expression, marks.dimension(open.constraint)) else {
            self.field = None;
            return;
        };
        let id = field_id(open.feature, open.constraint);
        let target = DimensionTarget {
            feature: open.feature,
            constraint: open.constraint,
        };

        let stored = if surface.outside {
            field::driven_text(document, &target.owner(), expression)
        } else {
            field::value_text(document, &target.owner(), expression)
        };

        if let Some(held) = document.owned_parameter(&target.owner(), expression) {
            completion::editing_parameter(ui, id, held.id());
        }

        let field = egui::Area::new(id.with("area"))
            .order(Order::Foreground)
            .fixed_pos(to_pos(surface.rect, mark.layout.label) - vec2(0.0, FIELD_LIFT))
            .pivot(Align2::CENTER_TOP)
            .constrain_to(surface.rect)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style())
                    .inner_margin(FIELD_MARGIN)
                    .show(ui, |ui| {
                        let enter = |text: &str| -> Result<_, DimensionFieldError> {
                            if surface.outside {
                                Ok(field::dimension_edit(
                                    document,
                                    model.parameters(),
                                    (target, Reference::Followed),
                                    text,
                                    model.units(),
                                )?)
                            } else {
                                sketch_tools::dimension_change(
                                    model,
                                    target,
                                    text,
                                    surface.first_dimension_scales,
                                )
                                .map_err(DimensionFieldError::DimensionChange)
                            }
                        };

                        let field = field::value_field(
                            ui,
                            id,
                            &stored,
                            FIELD_WIDTH,
                            open.focus_pending,
                            enter,
                        );

                        if let Some(error) = &field.error {
                            widgets::error_text(ui, error);
                        } else if let Some(problem) = field.problem(ui, document, enter) {
                            problem.show(ui);
                        }
                        field
                    })
                    .inner
            })
            .inner;

        if let Some(transaction) = field.committed {
            actions.push(Action::Trial(constraint_trial::editing_dimension(
                target.feature,
                target.constraint,
                transaction,
            )));
        }

        let focused = field.response.has_focus();

        if focused {
            open.focus_pending = false;

            if open.select_all_pending {
                field::select_all(ui.ctx(), id, &stored);
                open.select_all_pending = false;
            }
        }

        let lost_focus = field.left;
        let entered = ui.input(|input| input.key_pressed(Key::Enter));

        if lost_focus && field.error.is_some() && entered {
            open.focus_pending = true;
        }

        self.field = (!lost_focus || field.error.is_some()).then_some(open);
    }
}

fn to_pos(rect: Rect, point: Vector2) -> Pos2 {
    rect.min + vec2(point.x as f32, point.y as f32)
}

fn to_vec(vector: Vector2) -> egui::Vec2 {
    vec2(vector.x as f32, vector.y as f32)
}

fn to_vector(size: egui::Vec2) -> Vector2 {
    Vector2::new(f64::from(size.x), f64::from(size.y))
}

pub fn footprint(surface: Rect, rect: Rect) -> Footprint {
    let center = rect.center() - surface.min;
    let half = rect.size() / 2.0;
    Footprint {
        center: Vector2::new(f64::from(center.x), f64::from(center.y)),
        half: Vector2::new(f64::from(half.x), f64::from(half.y)),
    }
}

fn label_rect(rect: Rect, layout: &DimensionLayout, text: egui::Vec2) -> Rect {
    let size = canvas::chip_size(text);
    let side = to_vec(layout.label_side);

    let reach = if side == egui::Vec2::ZERO {
        0.0
    } else {
        side.x.abs() * size.x / 2.0 + side.y.abs() * size.y / 2.0 + LABEL_GAP
    };
    Rect::from_center_size(to_pos(rect, layout.label) + side * reach, size)
}

fn paint_measure(painter: &egui::Painter, rect: Rect, layout: &DimensionLayout, color: Color32) {
    let stroke = Stroke::new(STROKE_WIDTH, color);

    for points in &layout.strokes {
        let points = points.iter().map(|point| to_pos(rect, *point)).collect();

        painter.add(Shape::line(points, stroke));
    }

    for arrow in &layout.arrows {
        let tip = to_pos(rect, arrow.tip);
        let direction = to_vec(arrow.direction);

        let back = tip - direction * ARROW_LENGTH;
        let side = direction.rot90() * ARROW_HALF_WIDTH;

        painter.add(Shape::convex_polygon(
            vec![tip, back + side, back - side],
            color,
            Stroke::NONE,
        ));
    }
}

fn frame_shapes(rect: Rect, frame: Frame, color: Color32) -> Vec<Shape> {
    let outline = rect.expand(FRAME_GAP);
    let stroke = Stroke::new(FRAME_WIDTH, color);
    match frame {
        Frame::Solid => vec![Shape::rect_stroke(
            outline,
            canvas::RADIUS,
            stroke,
            StrokeKind::Outside,
        )],

        Frame::Dashed => {
            let corners = [
                outline.left_top(),
                outline.right_top(),
                outline.right_bottom(),
                outline.left_bottom(),
                outline.left_top(),
            ];

            Shape::dashed_line(&corners, stroke, FRAME_DASH, FRAME_DASH_GAP)
        }
    }
}

pub fn glyph_letter(kind: GlyphKind) -> Option<&'static str> {
    match kind {
        GlyphKind::Horizontal => Some("H"),
        GlyphKind::Vertical => Some("V"),
        GlyphKind::Equal => Some("="),
        GlyphKind::Curvature => Some("κ"),
        GlyphKind::Parallel
        | GlyphKind::Perpendicular
        | GlyphKind::Tangent
        | GlyphKind::Coincident
        | GlyphKind::OnCurve
        | GlyphKind::Midpoint
        | GlyphKind::Concentric
        | GlyphKind::Collinear
        | GlyphKind::Symmetric
        | GlyphKind::Fix
        | GlyphKind::Through
        | GlyphKind::Centre => None,
    }
}

fn beyond_description(sketch: &Sketch, hidden: &[ConstraintId]) -> String {
    let listed: Vec<String> = hidden
        .iter()
        .take(LISTED_BEYOND)
        .map(|constraint| sketch.describe_constraint(*constraint))
        .collect();
    let unlisted = hidden.len().saturating_sub(LISTED_BEYOND);
    let more = if unlisted > 0 {
        format!("\nand {unlisted} more")
    } else {
        String::new()
    };
    format!(
        "{} more constraints here:\n{}{more}",
        hidden.len(),
        listed.join("\n")
    )
}

fn paint_beyond(painter: &egui::Painter, center: Pos2, count: usize, color: Color32) {
    let galley = painter.layout_no_wrap(
        format!("+{count}"),
        canvas::emphasis(),
        Color32::PLACEHOLDER,
    );

    canvas::paint_backdrop(
        painter,
        Rect::from_center_size(center, galley.size().max(egui::Vec2::splat(GLYPH_SIZE))),
    );
    painter.galley(center - galley.size() / 2.0, galley, color);
}

fn paint_glyph(painter: &egui::Painter, center: Pos2, kind: GlyphKind, color: Color32) {
    let stroke = Stroke::new(SYMBOL_WIDTH, color);
    let at = |x: f32, y: f32| center + vec2(x, y);

    match kind {
        GlyphKind::Coincident => {
            painter.circle_filled(center, DOT_RADIUS, color);
            return;
        }

        GlyphKind::OnCurve => {
            painter.circle_stroke(center, DOT_RADIUS, Stroke::new(RING_WIDTH, color));
            return;
        }

        GlyphKind::Horizontal
        | GlyphKind::Vertical
        | GlyphKind::Equal
        | GlyphKind::Curvature
        | GlyphKind::Parallel
        | GlyphKind::Perpendicular
        | GlyphKind::Tangent
        | GlyphKind::Midpoint
        | GlyphKind::Concentric
        | GlyphKind::Collinear
        | GlyphKind::Symmetric
        | GlyphKind::Fix
        | GlyphKind::Through
        | GlyphKind::Centre => {}
    }

    canvas::paint_backdrop(
        painter,
        Rect::from_center_size(center, egui::Vec2::splat(GLYPH_SIZE)),
    );

    if let Some(letter) = glyph_letter(kind) {
        let galley =
            painter.layout_no_wrap(letter.to_owned(), canvas::emphasis(), Color32::PLACEHOLDER);

        painter.galley(center - galley.size() / 2.0, galley, color);
        return;
    }
    match kind {
        GlyphKind::Parallel => {
            for gap in [-PARALLEL_GAP, PARALLEL_GAP] {
                painter.line_segment(
                    [
                        at(gap - PARALLEL_LEAN, SYMBOL_HALF),
                        at(gap + PARALLEL_LEAN, -SYMBOL_HALF),
                    ],
                    stroke,
                );
            }
        }

        GlyphKind::Perpendicular => {
            painter.line_segment([at(0.0, -SYMBOL_HALF), at(0.0, SYMBOL_HALF)], stroke);
            painter.line_segment(
                [at(-SYMBOL_HALF, SYMBOL_HALF), at(SYMBOL_HALF, SYMBOL_HALF)],
                stroke,
            );
        }

        GlyphKind::Tangent => {
            let touching = TANGENT_RADIUS - TANGENT_LIFT;

            painter.circle_stroke(at(0.0, -TANGENT_LIFT), TANGENT_RADIUS, stroke);
            painter.line_segment(
                [at(-SYMBOL_HALF, touching), at(SYMBOL_HALF, touching)],
                stroke,
            );
        }

        GlyphKind::Midpoint => {
            painter.line_segment([at(-SYMBOL_HALF, 0.0), at(SYMBOL_HALF, 0.0)], stroke);
            painter.circle_filled(center, MIDPOINT_DOT, color);
        }

        GlyphKind::Concentric => {
            painter.circle_stroke(center, SYMBOL_HALF, stroke);
            painter.circle_stroke(center, INNER_RING, stroke);
        }

        GlyphKind::Collinear => {
            for side in [-1.0, 1.0] {
                painter.line_segment(
                    [
                        at(side * DASH_GAP, -side * DASH_GAP),
                        at(side * SYMBOL_HALF, -side * SYMBOL_HALF),
                    ],
                    stroke,
                );
            }
        }

        GlyphKind::Symmetric => {
            painter.line_segment([at(0.0, -SYMBOL_HALF), at(0.0, SYMBOL_HALF)], stroke);

            for side in [-1.0, 1.0] {
                painter.add(Shape::convex_polygon(
                    vec![
                        at(side * SYMBOL_HALF, -SYMBOL_HALF + MIRROR_TIP),
                        at(side * SYMBOL_HALF, SYMBOL_HALF - MIRROR_TIP),
                        at(side * MIRROR_TIP, 0.0),
                    ],
                    color,
                    Stroke::NONE,
                ));
            }
        }

        GlyphKind::Fix => {
            painter.rect_filled(
                Rect::from_min_max(
                    at(-LOCK_HALF_WIDTH, LOCK_TOP),
                    at(LOCK_HALF_WIDTH, LOCK_BOTTOM),
                ),
                1.0,
                color,
            );

            let shackle = (0..=SHACKLE_STEPS)
                .map(|step| {
                    let angle = std::f32::consts::PI * step as f32 / SHACKLE_STEPS as f32;
                    at(
                        -SHACKLE_RADIUS * angle.cos(),
                        LOCK_TOP - SHACKLE_RADIUS * angle.sin(),
                    )
                })
                .collect();

            painter.add(Shape::line(shackle, stroke));
        }

        GlyphKind::Through => {
            painter.line_segment(
                [at(-SYMBOL_HALF, SYMBOL_HALF), at(SYMBOL_HALF, -SYMBOL_HALF)],
                stroke,
            );
            painter.circle_stroke(center, THROUGH_RING, stroke);
        }

        GlyphKind::Centre => {
            painter.add(Shape::closed_line(
                vec![
                    at(0.0, -SYMBOL_HALF),
                    at(SYMBOL_HALF, SYMBOL_HALF),
                    at(-SYMBOL_HALF, SYMBOL_HALF),
                ],
                stroke,
            ));
            painter.circle_filled(at(0.0, SYMBOL_HALF / 3.0), MIDPOINT_DOT, color);
        }

        GlyphKind::Horizontal
        | GlyphKind::Vertical
        | GlyphKind::Equal
        | GlyphKind::Curvature
        | GlyphKind::Coincident
        | GlyphKind::OnCurve => {}
    }
}

#[cfg(test)]
mod tests {
    use egui::RawInput;

    use super::*;

    #[test]
    fn every_glyph_letter_and_label_prefix_renders_with_the_app_fonts() {
        let context = egui::Context::default();

        context.set_fonts(crate::fonts::definitions_with(&[]));

        let mut output = context.run_ui(RawInput::default(), |_| {});

        output.textures_delta.clear();

        let kinds = [
            GlyphKind::Horizontal,
            GlyphKind::Vertical,
            GlyphKind::Parallel,
            GlyphKind::Perpendicular,
            GlyphKind::Tangent,
            GlyphKind::Curvature,
            GlyphKind::Equal,
            GlyphKind::Coincident,
            GlyphKind::OnCurve,
            GlyphKind::Midpoint,
            GlyphKind::Concentric,
            GlyphKind::Collinear,
            GlyphKind::Symmetric,
            GlyphKind::Fix,
        ];
        let texts = kinds.into_iter().filter_map(glyph_letter).chain([
            RADIUS_PREFIX,
            DIAMETER_PREFIX,
            "0123456789.,+-*/()= mm deg °",
        ]);

        for text in texts {
            let renders = context.fonts_mut(|fonts| fonts.has_glyphs(&canvas::body(), text.trim()));

            assert!(renders, "'{text}' cannot be drawn with the app fonts");
        }
    }

    #[test]
    fn open_end_rings_closer_than_half_their_radius_merge_into_one() {
        let marks = open_end_marks(
            [
                Vector2::new(10.0, 10.0),
                Vector2::new(11.0, 10.5),
                Vector2::new(30.0, 10.0),
                Vector2::new(10.0, 30.0),
                Vector2::new(-1.0, 10.0),
                Vector2::new(10.0, 400.0),
            ]
            .into_iter(),
            Vector2::new(200.0, 100.0),
        );

        assert_eq!(
            marks,
            OpenEndMarks {
                rings: vec![
                    Vector2::new(10.0, 10.0),
                    Vector2::new(30.0, 10.0),
                    Vector2::new(10.0, 30.0),
                ],
                clusters: Vec::new(),
            }
        );
    }

    #[test]
    fn open_end_rings_crowding_a_cell_become_one_ring_counting_its_ends() {
        let crowded = (0..6).flat_map(|step| {
            let at = Vector2::new(100.0 + 3.5 * f64::from(step), 52.0);
            [at, at + Vector2::new(0.5, 0.5)]
        });
        let apart = [Vector2::new(10.0, 10.0), Vector2::new(30.0, 10.0)];

        let marks = open_end_marks(apart.into_iter().chain(crowded), Vector2::new(200.0, 100.0));

        assert_eq!(marks.rings, apart.to_vec());
        assert_eq!(marks.clusters.len(), 1);
        assert_eq!(marks.clusters[0].ends, 12);
        assert!(
            marks.clusters[0]
                .center
                .distance(Vector2::new(109.0, 52.25))
                < 1e-9
        );
        assert!(
            Hover::OpenEnds(12)
                .describe(&Sketch::new(caditor_geometry::Plane::XY), false)
                .starts_with("12 open ends here")
        );
    }

    #[test]
    fn auto_hide_hysteresis_holds_its_state_between_the_show_and_hide_thresholds() {
        assert!(!should_auto_hide(
            AUTO_HIDE_DIMENSIONS,
            false,
            AUTO_HIDE_DIMENSIONS,
            AUTO_SHOW_DIMENSIONS,
        ));
        assert!(should_auto_hide(
            AUTO_HIDE_DIMENSIONS + 1,
            false,
            AUTO_HIDE_DIMENSIONS,
            AUTO_SHOW_DIMENSIONS,
        ));
        assert!(should_auto_hide(
            AUTO_SHOW_DIMENSIONS + 1,
            true,
            AUTO_HIDE_DIMENSIONS,
            AUTO_SHOW_DIMENSIONS,
        ));
        assert!(!should_auto_hide(
            AUTO_SHOW_DIMENSIONS,
            true,
            AUTO_HIDE_DIMENSIONS,
            AUTO_SHOW_DIMENSIONS,
        ));
    }

    #[test]
    fn auto_hidden_label_names_one_or_two_crowded_kinds_and_summarises_more() {
        assert_eq!(AutoHidden::default().label(), None);
        assert_eq!(
            AutoHidden {
                dimensions: true,
                ..AutoHidden::default()
            }
            .label()
            .as_deref(),
            Some("Crowded dimensions hidden")
        );
        assert_eq!(
            AutoHidden {
                dimensions: true,
                glyphs: true,
                ..AutoHidden::default()
            }
            .label()
            .as_deref(),
            Some("Crowded dimensions and glyphs hidden")
        );
        assert_eq!(
            AutoHidden {
                dimensions: true,
                glyphs: true,
                open_ends: true,
                beyond: false,
            }
            .label()
            .as_deref(),
            Some("Crowded marks hidden")
        );
    }
}
