use std::{
    collections::{BTreeMap, BTreeSet},
    iter,
    sync::Arc,
};

use caditor_document::{
    BodyAppearance, Datum, DatumResult, Document, Emboss, Evaluation, Feature, FeatureId,
    FeatureKind, FeatureResult, FeatureState, PrincipalAxis, PrincipalGeometry, ReferenceImage,
    RegionChoice, RevolveAxis, Rgb, SketchRegion, SketchResult, SolidFeature, SolidResult,
    body_parts, datum_outline, displayed_axis, displayed_frame, placed_text, placed_threads,
};
use caditor_geometry::{Aabb, Plane, Point2, Point3, Ray, RigidTransform};
use caditor_kernel::{EdgeName, RegionKey, RegionMesh, RegionReference};
use caditor_render::{
    Batch, Color, FaceStyle, Fill, Grid, Layer, Line, LitPick, LitPicks, Marker, MeshInstance,
    PickHit, PickId, PickResult, PictureTexture, PolylineRun, Reflection, RunPolyline, Scene,
    ScenePicture, ShadedMesh, Silhouette, Stroke, StrokeKind, SurfaceFinish,
};
use caditor_sketch::{
    Constraint, ConstraintId, Entity, EntityId, EntityState, Faceting, Gear, GearValues, Reference,
    Sketch, SketchSolution, SplineKind, Text, TextSize,
};

use crate::{
    analysis::{Analysed, Analyses, Band, FaceAnalysis, Outcome},
    bodies::{
        self, BodyBefore, BodyFace, BodyMass, BodyMesh, BodyMeshes, FaceChoice, FaceKey, Ghost,
        OpenChoice,
    },
    body_appearance, datum_tools,
    display::DisplayedSketches,
    display_style::DisplayStyle,
    drawing::Preview,
    editing::Context,
    helix_tools,
    image_textures::ImageTextures,
    image_tools,
    interference_panel::{Mark, MarkKind},
    scene_palette::{Canvas, Contrast, Highlights, PointFill, ScenePalette, SketchState},
    selection::{self, Axis, Pickable, PrincipalPlane, Selection, SelectionFilter},
    view_aids::{EdgeLook, ViewAids},
    visibility::{Drawn, PrincipalView},
};

pub const fn opaque(color: egui::Color32) -> Color {
    Color::from_rgb8(color.r(), color.g(), color.b())
}

const CENTRE_OF_MASS_SCALE: f32 = 2.0;
const CENTRE_OF_MASS_OUTLINE: f32 = 1.3;
const CENTRE_OF_MASS_HOLE: f32 = 0.6;
const CENTRE_OF_MASS_DOT: f32 = 0.3;
const MIN_REFERENCE_SIZE: f64 = 20.0;
const EMPTY_SKETCH_HALF_SIZE: f64 = 50.0;
const BOUNDS_SEGMENT_ANGLE: f64 = std::f64::consts::PI / 60.0;
const SKETCH_SEGMENT_BUDGET: usize = 1 << 19;
const MAX_COARSENINGS: u32 = 64;
const REFERENCE_MARGIN: f64 = 1.2;
const PART_PICKS_FROM: usize = 1 << 26;
const PART_PICKS_RESTART: usize = 1 << 31;

const UNMARKED_VERTEX: Color = Color::from_rgba8(0, 0, 0, 0);
const HIGHLIGHT_FILL_ALPHA: f32 = 0.22;
const HOVERED_REGION_ALPHA: f32 = 0.4;
const DATUM_PLANE_SCALE: f64 = 0.75;
const FRAME_AXIS_SCALE: f64 = 0.3;
const FRAME_SQUARE_FROM: f64 = 0.2;
const FRAME_SQUARE_TO: f64 = 0.45;
const FRAME_ORIGIN_DIAMETER: f32 = 7.0;
const OPENED_DATUM_EXTRA_WIDTH: f32 = 1.0;

const GUIDE_WIDTH: f32 = 1.0;
const XRAY_FACE_ALPHA: f32 = 0.18;
const PREVIEW_ALPHA: f32 = 0.45;
const GHOST_ALPHA: f32 = 0.2;
const CUT_PREVIEW_ALPHA: f32 = 0.35;
const REVOLVE_AXIS_WIDTH: f32 = 2.5;
const CHOSEN_EDGE_EXTRA_WIDTH: f32 = 1.5;
const AXIS_WIDTH: f32 = 2.0;
const THREAD_WIDTH: f32 = 1.5;
const THREAD_SEGMENTS: usize = 48;
const DATUM_POINT_DIAMETER: f32 = 9.0;
const OPENED_DATUM_POINT_EXTRA: f32 = 3.0;
const SKETCH_AXIS_WIDTH: f32 = 1.5;
const PLANE_EDGE_WIDTH: f32 = 1.25;
const HIGHLIGHT_EXTRA_WIDTH: f32 = 1.5;
const LEFT_OUT_HOLE_SHARE: f32 = 0.5;
const ORIGIN_DIAMETER: f32 = 8.0;
const HIGHLIGHT_EXTRA_DIAMETER: f32 = 3.0;
const SNAP_MARKER_DIAMETER: f32 = 13.0;
const MEASURED_WIDTH: f32 = 2.0;
const MEASURED_END_DIAMETER: f32 = 8.0;
const CALIBRATION_START_DIAMETER: f32 = 13.0;
const PROBLEM_DIAMETER: f32 = 11.0;
const MIDPOINT_DIAMETER: f32 = 14.0;
const MIDPOINT_HOLE_DIAMETER: f32 = 7.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PickPriority {
    Point,
    Curve,
    Surface,
}

impl PickPriority {
    fn tolerance_points(self) -> f32 {
        match self {
            Self::Point => 7.5,
            Self::Curve => 5.0,
            Self::Surface => 0.5,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PickBlock {
    first: usize,
    end: usize,
    entries: Vec<(Pickable, PickPriority)>,
}

impl Default for PickBlock {
    fn default() -> Self {
        Self::spanning(0, PART_PICKS_FROM)
    }
}

impl PickBlock {
    fn spanning(first: usize, room: usize) -> Self {
        Self {
            first,
            end: first.saturating_add(room),
            entries: Vec::new(),
        }
    }

    fn register(&mut self, pickable: Pickable, priority: PickPriority) -> Option<PickId> {
        let index = self.first + self.entries.len();

        if index >= self.end {
            return None;
        }

        let id = PickId::from_index(index)?;

        self.entries.push((pickable, priority));
        Some(id)
    }

    fn get(&self, index: usize) -> Option<(Pickable, PickPriority)> {
        self.entries.get(index.checked_sub(self.first)?).copied()
    }

    fn finished(mut self) -> Arc<Self> {
        self.entries.shrink_to_fit();
        Arc::new(self)
    }

    #[cfg(test)]
    fn id_of(&self, pickable: Pickable) -> Option<PickId> {
        self.entries
            .iter()
            .position(|(candidate, _)| *candidate == pickable)
            .and_then(|position| PickId::from_index(self.first + position))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PickTable {
    own: PickBlock,
    parts_after: usize,
    parts: Vec<Arc<PickBlock>>,
    listed_amid: usize,
    by_first: Vec<(usize, usize)>,
}

#[derive(Default)]
struct PartPicks {
    amid: Vec<Arc<PickBlock>>,
    last: Vec<Arc<PickBlock>>,
}

impl PickTable {
    #[cfg(test)]
    fn register(&mut self, pickable: Pickable, priority: PickPriority) -> Option<PickId> {
        self.own.register(pickable, priority)
    }

    fn of(own: PickBlock, parts_after: usize, PartPicks { amid, last }: PartPicks) -> Self {
        let listed_amid = amid.len();
        let parts: Vec<Arc<PickBlock>> = amid.into_iter().chain(last).collect();
        let mut by_first: Vec<(usize, usize)> = parts
            .iter()
            .enumerate()
            .map(|(at, block)| (block.first, at))
            .collect();

        by_first.sort_unstable();
        Self {
            own,
            parts_after,
            parts,
            listed_amid,
            by_first,
        }
    }

    fn resolve(&self, id: PickId) -> Option<(Pickable, PickPriority)> {
        let index = id.index();

        if index < PART_PICKS_FROM {
            return self.own.get(index);
        }

        let at = self
            .by_first
            .partition_point(|(first, _)| *first <= index)
            .checked_sub(1)?;
        let (_, block) = self.by_first.get(at)?;
        self.parts.get(*block)?.get(index)
    }

    #[cfg(test)]
    pub fn id_of(&self, pickable: Pickable) -> Option<PickId> {
        self.own
            .id_of(pickable)
            .or_else(|| self.parts.iter().find_map(|block| block.id_of(pickable)))
    }

    pub fn pickables(&self) -> impl Iterator<Item = Pickable> + '_ {
        let (before, after) = self
            .own
            .entries
            .split_at(self.parts_after.min(self.own.entries.len()));
        let (amid, last) = self.parts.split_at(self.listed_amid.min(self.parts.len()));
        before
            .iter()
            .chain(amid.iter().flat_map(|block| block.entries.iter()))
            .chain(after)
            .chain(last.iter().flat_map(|block| block.entries.iter()))
            .map(|(pickable, _)| *pickable)
    }

    pub fn best_hit(
        &self,
        result: &PickResult,
        filter: SelectionFilter,
    ) -> Option<(Pickable, PickHit)> {
        result
            .hits
            .iter()
            .filter_map(|hit| {
                let (pickable, priority) = self.resolve(hit.id)?;
                (filter.allows(pickable) && hit.offset_points <= priority.tolerance_points())
                    .then_some((priority, pickable, *hit))
            })
            .min_by(|a, b| {
                a.0.cmp(&b.0)
                    .then(a.2.offset_points.total_cmp(&b.2.offset_points))
            })
            .map(|(_, pickable, hit)| (pickable, hit))
    }

    pub fn within_reach(&self, hits: &[PickHit]) -> Vec<(Pickable, PickHit)> {
        hits.iter()
            .filter_map(|hit| {
                let (pickable, priority) = self.resolve(hit.id)?;
                (hit.offset_points <= priority.tolerance_points()).then_some((pickable, *hit))
            })
            .collect()
    }

    pub fn listed(&self, hits: &[PickHit], filter: SelectionFilter) -> Vec<Pickable> {
        let mut listed: Vec<Pickable> = Vec::new();

        for hit in hits {
            let Some((pickable, priority)) = self.resolve(hit.id) else {
                continue;
            };
            if filter.allows(pickable)
                && hit.offset_points <= priority.tolerance_points()
                && !listed.contains(&pickable)
            {
                listed.push(pickable);
            }
        }
        listed
    }
}

pub struct Highlight<'a> {
    pub selection: &'a Selection,
    pub hovered: &'a [Pickable],
    pub chosen_rows: &'a [FeatureId],
    pub ghosts: &'a [Ghost],
}

impl Highlight<'_> {
    pub fn is_hovered(&self, pickable: Pickable) -> bool {
        self.hovered.binary_search(&pickable).is_ok() || self.is_of_chosen_row(pickable)
    }

    fn is_of_chosen_row(&self, pickable: Pickable) -> bool {
        let owner = match pickable {
            Pickable::Face { body, .. } | Pickable::Edge { body, .. } => Some(body),
            Pickable::SketchEntity { feature, .. } | Pickable::Datum(feature) => Some(feature),
            _ => None,
        };
        owner.is_some_and(|owner| self.is_chosen_row(owner))
    }

    fn is_chosen_row(&self, owner: FeatureId) -> bool {
        self.chosen_rows.binary_search(&owner).is_ok()
    }

    fn is_lit(&self, pickable: Pickable) -> bool {
        self.selection.contains(pickable) || self.is_hovered(pickable)
    }

    fn color(&self, highlights: &Highlights, pickable: Pickable, base: Color) -> Color {
        self.lit_color(highlights, pickable).unwrap_or(base)
    }

    fn lit_color(&self, highlights: &Highlights, pickable: Pickable) -> Option<Color> {
        let hovered = self.is_hovered(pickable);
        match (self.selection.contains(pickable), hovered) {
            (true, true) => Some(highlights.hovered_selected),
            (true, false) => Some(highlights.selected),
            (false, true) => Some(highlights.hovered),
            (false, false) => None,
        }
    }

    fn fill_color(&self, highlights: &Highlights, pickable: Pickable, base: Color) -> Color {
        let color = self.color(highlights, pickable, base);
        if color == base {
            base
        } else {
            color.with_alpha(HIGHLIGHT_FILL_ALPHA)
        }
    }

    fn emphasis(&self, pickable: Pickable, selection_widening: f32) -> f32 {
        match (self.selection.contains(pickable), self.is_hovered(pickable)) {
            (true, _) => selection_widening,
            (false, true) => 1.0,
            (false, false) => 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EditedSketch {
    pub feature: FeatureId,
    pub plane: Plane,
    pub bounds: Aabb,
}

#[derive(Clone, Debug)]
pub struct BuiltScene {
    pub scene: Scene,
    pub picks: Arc<PickTable>,
    pub generation: u64,
    pub everything: Aabb,
    pub model: Option<Aabb>,
    pub edited: Option<EditedSketch>,
    pub rendered: bool,
    reference_size: f64,
}

pub struct Sources<'a> {
    pub document: &'a Document,
    pub evaluation: &'a Evaluation,
    pub bodies: &'a BodyMeshes,
    pub sketches: &'a DisplayedSketches,
    pub style: DisplayStyle,
    pub aids: ViewAids,
    pub analyses: &'a Analyses,
    pub contrast: Contrast,
    pub canvas: Canvas,
    pub draft: Option<&'a Evaluation>,
    pub pictures: Option<&'a ImageTextures>,
    pub isolated: Option<&'a BTreeSet<FeatureId>>,
}

impl BuiltScene {
    pub fn bounds_of<'a>(
        &self,
        sources: &Sources<'_>,
        pickables: impl IntoIterator<Item = Pickable> + 'a,
    ) -> Option<Aabb> {
        Aabb::from_points(
            pickables
                .into_iter()
                .flat_map(|pickable| pickable_points(sources, pickable, self.reference_size)),
        )
    }

    pub fn bounds_of_features(
        &self,
        sources: &Sources<'_>,
        features: &[FeatureId],
    ) -> Option<Aabb> {
        let Sources {
            document,
            evaluation,
            bodies,
            sketches,
            isolated,
            ..
        } = *sources;
        features
            .iter()
            .filter_map(|feature| {
                let owner = document.feature(*feature)?;
                let drawn = bodies
                    .get(*feature)
                    .filter(|_| Drawn::new(document, isolated).body(*feature))
                    .and_then(|mesh| drawn_bounds(bodies, *feature, mesh, true));
                let sketched = sketches
                    .bounds(evaluation, owner, sketch_points_bounds)
                    .filter(|_| !owner.hidden);
                let datum = Aabb::from_points(datum_points(
                    (document, evaluation),
                    *feature,
                    self.reference_size,
                ))
                .filter(|_| {
                    (owner.kind.datum().is_some() || owner.kind.helix().is_some()) && !owner.hidden
                });
                [drawn, sketched, datum]
                    .into_iter()
                    .flatten()
                    .reduce(Aabb::union)
            })
            .reduce(Aabb::union)
    }

    pub fn fit_all(&self) -> Aabb {
        match self.edited {
            Some(edited) => edited.bounds,
            None => self.model.unwrap_or(self.everything),
        }
    }
}

#[derive(Clone, Default)]
pub struct Parts {
    bodies: BTreeMap<FeatureId, BodyPart>,
    looks: BTreeMap<FeatureId, KeptLooks>,
    sketches: BTreeMap<FeatureId, DrawnPart<SketchLook>>,
    regions: BTreeMap<FeatureId, DrawnPart<RegionsLook>>,
    next_pick: usize,
}

#[derive(Clone)]
struct KeptLooks {
    appearance: BodyAppearance,
    result: Option<Shared<FeatureResult>>,
    palette: usize,
    finishes: Finishes,
    default: Color,
    looks: SameLooks,
}

#[derive(Clone, Debug)]
struct SameLooks(Arc<FaceLooks>);

impl PartialEq for SameLooks {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0 == other.0
    }
}

impl Parts {
    fn picks_for(&mut self, room: usize) -> PickBlock {
        let first = self.next_pick.max(PART_PICKS_FROM);

        self.next_pick = first.saturating_add(room.max(1));
        PickBlock::spanning(first, room)
    }

    fn face_looks(
        &mut self,
        previous: &mut BTreeMap<FeatureId, KeptLooks>,
        (document, evaluation): (&Document, &Evaluation),
        (body, appearance, default): (FeatureId, &BodyAppearance, Color),
        (palette, finishes): (&ScenePalette, Finishes),
    ) -> SameLooks {
        let made = || {
            face_looks(
                document,
                evaluation,
                body,
                (appearance, default),
                (palette, finishes),
            )
        };

        if appearance.faces.is_empty() {
            return SameLooks(Arc::new(made()));
        }

        let result = evaluation
            .body_result(body)
            .map(|result| Shared(Arc::clone(result)));
        let palette_key = std::ptr::from_ref(palette).addr();

        let kept = match previous.remove(&body) {
            Some(kept)
                if kept.appearance == *appearance
                    && kept.result == result
                    && kept.palette == palette_key
                    && kept.finishes == finishes
                    && kept.default == default =>
            {
                kept
            }
            Some(_) | None => KeptLooks {
                appearance: appearance.clone(),
                result,
                palette: palette_key,
                finishes,
                default,
                looks: SameLooks(Arc::new(made())),
            },
        };
        let looks = kept.looks.clone();

        self.looks.insert(body, kept);
        looks
    }

    fn restart_when_exhausted(&mut self) {
        if self.next_pick > PART_PICKS_RESTART {
            self.bodies.clear();
            self.sketches.clear();
            self.regions.clear();
            self.next_pick = PART_PICKS_FROM;
        }
    }
}

#[derive(Clone)]
struct BodyPart {
    look: BodyLook,
    lit: PartLit,
    picks: Arc<PickBlock>,
    drawn: DrawnBody,
}

#[derive(Clone, Default)]
struct DrawnBody {
    meshes: Vec<MeshInstance>,
    translucent_meshes: Vec<MeshInstance>,
    flat_meshes: Vec<MeshInstance>,
    reflective_meshes: Vec<MeshInstance>,
    silhouettes: Vec<Silhouette>,
    batch: Option<Arc<Batch>>,
}

#[derive(Debug)]
struct Shared<T>(Arc<T>);

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T> PartialEq for Shared<T> {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Clone, Debug, PartialEq)]
struct BodyLook {
    mesh: Shared<ShadedMesh>,
    analysed: Option<Shared<Analysed>>,
    color: Option<Color>,
    faces: SameLooks,
    dashed: bool,
    opacity: Option<f32>,
    pickable: bool,
    placement: Option<RigidTransform>,
    style: DisplayStyle,
    palette: usize,
    reflective: bool,
    edges: EdgeLook,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct PartLit {
    chosen: bool,
    selected: Vec<Pickable>,
    hovered: Vec<Pickable>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum PartKey {
    Body(FeatureId),
    Sketch(FeatureId),
    Regions(FeatureId),
}

impl PartKey {
    fn of(pickable: Pickable) -> Option<Self> {
        match pickable {
            Pickable::Face { body, .. }
            | Pickable::Edge { body, .. }
            | Pickable::Vertex { body, .. } => Some(Self::Body(body)),
            Pickable::SketchEntity { feature, entity } if !entity.is_reference() => {
                Some(Self::Sketch(feature))
            }
            Pickable::SketchRegion { feature, .. } => Some(Self::Regions(feature)),
            _ => None,
        }
    }

    fn row(self) -> Option<FeatureId> {
        match self {
            Self::Body(feature) | Self::Sketch(feature) => Some(feature),
            Self::Regions(_) => None,
        }
    }
}

#[derive(Default)]
struct LitParts {
    selected: BTreeMap<PartKey, Vec<Pickable>>,
    hovered: BTreeMap<PartKey, Vec<Pickable>>,
}

impl LitParts {
    fn of(highlight: &Highlight<'_>) -> Self {
        let mut lit = Self::default();

        for pickable in highlight.selection.iter() {
            if let Some(part) = PartKey::of(pickable) {
                lit.selected.entry(part).or_default().push(pickable);
            }
        }
        for pickable in highlight.hovered {
            if let Some(part) = PartKey::of(*pickable) {
                lit.hovered.entry(part).or_default().push(*pickable);
            }
        }
        lit
    }

    fn of_part(&self, highlight: &Highlight<'_>, part: PartKey) -> PartLit {
        PartLit {
            chosen: part.row().is_some_and(|row| highlight.is_chosen_row(row)),
            selected: self.selected.get(&part).cloned().unwrap_or_default(),
            hovered: self.hovered.get(&part).cloned().unwrap_or_default(),
        }
    }
}

fn finished(mut batch: Batch) -> Option<Arc<Batch>> {
    batch.shrink_to_fit();
    (!batch.is_empty()).then(|| Arc::new(batch))
}

#[derive(Clone)]
struct DrawnPart<Look> {
    look: Look,
    lit: PartLit,
    picks: Arc<PickBlock>,
    batch: Option<Arc<Batch>>,
    targets: Arc<[LitTarget]>,
}

struct Drawing {
    picks: PickBlock,
    batch: Batch,
    targets: Vec<LitTarget>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lights {
    Curve,
    Point,
    Region,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LitTarget {
    pickable: Pickable,
    pick: PickId,
    lights: Lights,
}

impl LitTarget {
    fn lit(&self, (highlight, palette): (&Highlight<'_>, &ScenePalette)) -> Option<LitPick> {
        let pickable = self.pickable;
        let widening =
            |extra: f32| highlight.emphasis(pickable, palette.selection_widening) * extra;

        let (color, widening) = match self.lights {
            Lights::Curve => (
                highlight.lit_color(&palette.lines, pickable)?,
                widening(HIGHLIGHT_EXTRA_WIDTH),
            ),
            Lights::Point => (
                highlight.lit_color(&palette.lines, pickable)?,
                widening(HIGHLIGHT_EXTRA_DIAMETER),
            ),
            Lights::Region if highlight.is_hovered(pickable) => {
                (palette.lines.hovered.with_alpha(HOVERED_REGION_ALPHA), 0.0)
            }
            Lights::Region if highlight.selection.contains(pickable) => {
                (palette.chosen_region, 0.0)
            }
            Lights::Region => return None,
        };
        Some(LitPick {
            pick: self.pick,
            color,
            widening,
        })
    }
}

fn part_lit_picks(
    (highlight, palette): (&Highlight<'_>, &ScenePalette),
    lit: &PartLit,
    targets: &[LitTarget],
) -> Vec<LitPick> {
    let target = |pickable: &Pickable| {
        targets
            .binary_search_by_key(pickable, |target| target.pickable)
            .ok()
            .and_then(|at| targets.get(at))
    };
    let chosen: Vec<&LitTarget> = match lit.chosen {
        true => targets.iter().collect(),
        false => lit
            .selected
            .iter()
            .chain(&lit.hovered)
            .filter_map(target)
            .collect(),
    };
    chosen
        .into_iter()
        .filter_map(|target| target.lit((highlight, palette)))
        .collect()
}

impl Parts {
    fn keep<Look: PartialEq>(
        &mut self,
        previous: Option<DrawnPart<Look>>,
        (look, lit): (Look, PartLit),
        room: usize,
        draw: impl FnOnce(PickBlock) -> Drawing,
    ) -> DrawnPart<Look> {
        let (picks, earlier) = match previous {
            Some(part) if part.look == look && part.lit == lit => return part,
            Some(part) if part.look == look => (
                PickBlock::spanning(part.picks.first, part.picks.end - part.picks.first),
                part.batch,
            ),
            Some(_) | None => (self.picks_for(room), None),
        };
        let mut drawing = draw(picks);

        drawing
            .targets
            .sort_unstable_by_key(|target| target.pickable);

        let batch = finished(drawing.batch);
        DrawnPart {
            look,
            lit,
            picks: drawing.picks.finished(),
            batch: match earlier {
                Some(earlier) if batch.as_ref() == Some(&earlier) => Some(earlier),
                Some(_) | None => batch,
            },
            targets: drawing.targets.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct SketchLook {
    shapes: Shared<FacetedSketch>,
    presence: Presence,
    control_polygons: bool,
    palette: usize,
}

#[derive(Clone, PartialEq)]
struct RegionsLook {
    source: SketchSource,
    found: bool,
    pickable: bool,
    layer: Layer,
    palette: usize,
}

#[derive(Clone, PartialEq)]
struct SketchSource {
    definition: Shared<Feature>,
    status: Option<(FeatureState, Option<Shared<FeatureResult>>)>,
    dragged: Option<Shared<Sketch>>,
}

impl SketchSource {
    fn of(sources: &Sources<'_>, feature: FeatureId) -> Option<Self> {
        Some(Self {
            definition: Shared(Arc::clone(sources.document.shared_feature(feature)?)),
            status: sources.evaluation.feature(feature).map(|status| {
                (
                    status.state.clone(),
                    status
                        .result
                        .as_ref()
                        .map(|result| Shared(Arc::clone(result))),
                )
            }),
            dragged: sources
                .sketches
                .dragged(feature)
                .map(|dragged| Shared(Arc::clone(dragged))),
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Outline {
    Point(Point3),
    Curve(Vec<Segment>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Segment {
    start: Point3,
    end: Point3,
    stroke: Stroke,
}

#[derive(Clone, Debug, PartialEq)]
struct SketchShape {
    entity: EntityId,
    state: SketchState,
    faceted: Shared<FacetedShape>,
}

#[derive(Debug, PartialEq)]
struct FacetedShape {
    drawn_from: ShapeSource,
    outline: Outline,
    control_polygon: Vec<Segment>,
}

type HandleKey = (
    EntityId,
    Option<(EntityId, EntityId)>,
    Option<(Point2, Point2)>,
);

#[derive(Debug, PartialEq)]
enum ShapeSource {
    Entity {
        entity: Entity,
        construction: bool,
        points: Vec<Option<Point2>>,
        handles: Vec<HandleKey>,
    },
    Text {
        text: Text,
        anchor: Option<Point2>,
        size: Option<TextSize>,
    },
    Gear {
        centre: Option<Point2>,
        values: Option<GearValues>,
    },
}

impl ShapeSource {
    fn entity(sketch: &Sketch, (id, entity): (EntityId, &Entity), handles: &[EntityId]) -> Self {
        Self::Entity {
            entity: entity.clone(),
            construction: sketch.is_construction(id),
            points: entity_points(entity)
                .map(|point| sketch.point(point))
                .collect(),
            handles: handles
                .iter()
                .map(|line| handle_key(sketch, *line))
                .collect(),
        }
    }

    fn drew_entity(
        &self,
        sketch: &Sketch,
        (id, entity): (EntityId, &Entity),
        handles: &[EntityId],
    ) -> bool {
        match self {
            Self::Entity {
                entity: drawn,
                construction,
                points,
                handles: drawn_handles,
            } => {
                drawn == entity
                    && *construction == sketch.is_construction(id)
                    && points
                        .iter()
                        .copied()
                        .eq(entity_points(entity).map(|point| sketch.point(point)))
                    && drawn_handles
                        .iter()
                        .copied()
                        .eq(handles.iter().map(|line| handle_key(sketch, *line)))
            }
            Self::Text { .. } | Self::Gear { .. } => false,
        }
    }

    fn text(sketch: &Sketch, (id, text): (EntityId, &Text)) -> Self {
        Self::Text {
            text: text.clone(),
            anchor: sketch.point(text.anchor),
            size: sketch.text_size(id),
        }
    }

    fn drew_text(&self, sketch: &Sketch, (id, text): (EntityId, &Text)) -> bool {
        match self {
            Self::Text {
                text: drawn,
                anchor,
                size,
            } => {
                drawn == text
                    && *anchor == sketch.point(text.anchor)
                    && *size == sketch.text_size(id)
            }
            Self::Entity { .. } | Self::Gear { .. } => false,
        }
    }

    fn gear(sketch: &Sketch, (id, gear): (EntityId, &Gear)) -> Self {
        Self::Gear {
            centre: sketch.point(gear.centre),
            values: sketch.gear_values(id),
        }
    }

    fn drew_gear(&self, sketch: &Sketch, (id, gear): (EntityId, &Gear)) -> bool {
        match self {
            Self::Gear { centre, values } => {
                *centre == sketch.point(gear.centre) && *values == sketch.gear_values(id)
            }
            Self::Entity { .. } | Self::Text { .. } => false,
        }
    }
}

fn entity_points(entity: &Entity) -> impl Iterator<Item = EntityId> + '_ {
    let (fixed, spline): ([Option<EntityId>; 4], &[EntityId]) = match entity {
        Entity::Point(_) => ([None; 4], &[]),
        Entity::Line { start, end } => ([Some(*start), Some(*end), None, None], &[]),
        Entity::Circle { center, .. } => ([Some(*center), None, None, None], &[]),
        Entity::Arc { center, start, end } => {
            ([Some(*center), Some(*start), Some(*end), None], &[])
        }
        Entity::Spline { points, .. } => ([None; 4], points),
        Entity::Ellipse { center, major, .. } => ([Some(*center), Some(*major), None, None], &[]),
        Entity::EllipticalArc {
            center,
            major,
            start,
            end,
            ..
        } => ([Some(*center), Some(*major), Some(*start), Some(*end)], &[]),
    };
    fixed.into_iter().flatten().chain(spline.iter().copied())
}

fn handle_key(sketch: &Sketch, line: EntityId) -> HandleKey {
    let ends = match sketch.entity(line) {
        Some(Entity::Line { start, end }) => Some((*start, *end)),
        Some(_) | None => None,
    };
    (line, ends, sketch.line_endpoints(line))
}

#[derive(Debug, PartialEq)]
struct FacetedSketch {
    plane: Plane,
    entities: Vec<SketchShape>,
    texts: Vec<SketchShape>,
    gears: Vec<SketchShape>,
}

impl FacetedSketch {
    fn shapes(&self) -> impl Iterator<Item = &SketchShape> {
        self.entities.iter().chain(&self.texts).chain(&self.gears)
    }

    fn len(&self) -> usize {
        self.entities.len() + self.texts.len() + self.gears.len()
    }
}

#[derive(Default)]
struct Earlier<'a>(&'a [SketchShape]);

impl<'a> Earlier<'a> {
    fn find(&mut self, entity: EntityId) -> Option<&'a Shared<FacetedShape>> {
        let passed = self.0.partition_point(|shape| shape.entity < entity);

        self.0 = self.0.get(passed..).unwrap_or_default();
        self.0
            .first()
            .filter(|shape| shape.entity == entity)
            .map(|shape| &shape.faceted)
    }
}

struct Faceter<'a> {
    sketch: &'a Sketch,
    states: &'a ConstraintStates<'a>,
    faceting: Faceting,
    #[cfg(test)]
    faceted: usize,
}

impl<'a> Faceter<'a> {
    fn new(sketch: &'a Sketch, states: &'a ConstraintStates<'a>, faceting: Faceting) -> Self {
        Self {
            sketch,
            states,
            faceting,
            #[cfg(test)]
            faceted: 0,
        }
    }

    fn shape(
        &mut self,
        (earlier, entity, state): (&mut Earlier<'_>, EntityId, SketchState),
        drew: impl FnOnce(&ShapeSource) -> bool,
        facet: impl FnOnce() -> Option<FacetedShape>,
    ) -> Option<SketchShape> {
        let faceted = match earlier.find(entity).filter(|kept| drew(&kept.0.drawn_from)) {
            Some(kept) => kept.clone(),
            None => {
                #[cfg(test)]
                {
                    self.faceted += 1;
                }
                Shared(Arc::new(facet()?))
            }
        };
        Some(SketchShape {
            entity,
            state,
            faceted,
        })
    }

    fn faceted(&mut self, earlier: Option<&FacetedSketch>) -> FacetedSketch {
        let sketch = self.sketch;
        let states = self.states;
        let faceting = self.faceting;
        let plane = sketch.plane();
        let earlier = earlier.filter(|earlier| earlier.plane == plane);
        let mut earlier_entities =
            earlier.map_or_else(Earlier::default, |earlier| Earlier(&earlier.entities));
        let mut earlier_texts =
            earlier.map_or_else(Earlier::default, |earlier| Earlier(&earlier.texts));
        let mut earlier_gears =
            earlier.map_or_else(Earlier::default, |earlier| Earlier(&earlier.gears));
        let mut handled: BTreeMap<EntityId, Vec<EntityId>> = BTreeMap::new();

        for (_, constraint) in sketch.active_constraints() {
            if let Constraint::SplineHandle { spline, line } = *constraint {
                handled.entry(spline).or_default().push(line);
            }
        }

        let mut entities = Vec::with_capacity(sketch.entities().len());

        for (id, entity) in sketch.entities() {
            let handles = handled.get(&id).map_or(&[][..], Vec::as_slice);
            let shape = self.shape(
                (&mut earlier_entities, id, states.state(id)),
                |drawn| drawn.drew_entity(sketch, (id, entity), handles),
                || {
                    let outline = match entity {
                        Entity::Point(position) => Outline::Point(plane.to_world(*position)),
                        Entity::Line { .. }
                        | Entity::Circle { .. }
                        | Entity::Arc { .. }
                        | Entity::Spline { .. }
                        | Entity::Ellipse { .. }
                        | Entity::EllipticalArc { .. } => Outline::Curve(
                            curve_segments(
                                plane,
                                &sketch.faceted(id, faceting)?,
                                sketch.is_construction(id),
                            )
                            .collect(),
                        ),
                    };
                    Some(FacetedShape {
                        drawn_from: ShapeSource::entity(sketch, (id, entity), handles),
                        outline,
                        control_polygon: control_polygon(sketch, id, entity),
                    })
                },
            );

            entities.extend(shape);
        }

        let mut texts = Vec::with_capacity(sketch.texts().len());

        for (id, text) in sketch.texts() {
            let shape = self.shape(
                (&mut earlier_texts, id, states.state(text.anchor)),
                |drawn| drawn.drew_text(sketch, (id, text)),
                || {
                    let placed = placed_text(sketch, id)?;
                    Some(FacetedShape {
                        drawn_from: ShapeSource::text(sketch, (id, text)),
                        outline: Outline::Curve(
                            placed
                                .polylines(faceting)
                                .iter()
                                .flat_map(|letter| curve_segments(plane, letter, false))
                                .collect(),
                        ),
                        control_polygon: Vec::new(),
                    })
                },
            );

            texts.extend(shape);
        }

        let mut gears = Vec::with_capacity(sketch.gears().len());

        for (id, gear) in sketch.gears() {
            let shape = self.shape(
                (&mut earlier_gears, id, states.state(gear.centre)),
                |drawn| drawn.drew_gear(sketch, (id, gear)),
                || {
                    let outline = sketch.toothed_outline(id)?;
                    let solid = outline
                        .faceted(faceting)
                        .into_iter()
                        .flat_map(|piece| curve_segments(plane, &piece, false).collect::<Vec<_>>());
                    let guides = outline
                        .construction(faceting)
                        .into_iter()
                        .flat_map(|circle| {
                            curve_segments(plane, &circle, true).collect::<Vec<_>>()
                        });
                    Some(FacetedShape {
                        drawn_from: ShapeSource::gear(sketch, (id, gear)),
                        outline: Outline::Curve(solid.chain(guides).collect()),
                        control_polygon: Vec::new(),
                    })
                },
            );

            gears.extend(shape);
        }

        FacetedSketch {
            plane,
            entities,
            texts,
            gears,
        }
    }
}

#[derive(Clone)]
pub struct SketchShapes {
    faceting: Faceting,
    sketches: BTreeMap<FeatureId, KeptShapes>,
    counted: BTreeMap<FeatureId, CountedSketch>,
    #[cfg(test)]
    facetings: usize,
    #[cfg(test)]
    faceted_shapes: usize,
}

#[derive(Clone)]
struct KeptShapes {
    source: SketchSource,
    shapes: Option<Shared<FacetedSketch>>,
}

impl SketchShapes {
    pub fn new(faceting: Faceting) -> Self {
        Self {
            faceting,
            sketches: BTreeMap::new(),
            counted: BTreeMap::new(),
            #[cfg(test)]
            facetings: 0,
            #[cfg(test)]
            faceted_shapes: 0,
        }
    }

    pub fn faceting(&self) -> Faceting {
        self.faceting
    }

    pub fn facet_at(&mut self, faceting: Faceting) {
        if faceting != self.faceting {
            self.faceting = faceting;
            self.sketches.clear();
        }
    }

    pub fn drawn_faceting(
        &mut self,
        sources: &Sources<'_>,
        context: Context,
        wanted: Faceting,
    ) -> Faceting {
        let mut previous = std::mem::take(&mut self.counted);

        let mut drawn: Vec<(&Feature, CountedSketch)> =
            drawn_sketches(sources.document, context.sketch, context.projecting)
                .filter_map(|(feature, _)| {
                    let source = SketchSource::of(sources, feature.id())?;
                    let counted = match previous.remove(&feature.id()) {
                        Some(counted) if counted.source == source => counted,
                        Some(_) | None => CountedSketch {
                            source,
                            counts: Vec::new(),
                        },
                    };
                    Some((feature, counted))
                })
                .collect();
        let mut faceting = wanted;

        for _ in 0..MAX_COARSENINGS {
            let within = drawn
                .iter_mut()
                .try_fold(0usize, |total, (feature, counted)| {
                    total
                        .checked_add(counted.segments(sources, feature, faceting))
                        .filter(|total| *total <= SKETCH_SEGMENT_BUDGET)
                })
                .is_some();

            if within {
                break;
            }
            faceting = Faceting::within(faceting.chord() * 2.0);
        }
        self.counted = drawn
            .into_iter()
            .map(|(feature, counted)| (feature.id(), counted))
            .collect();
        faceting
    }

    pub fn faceted_at(&self, faceting: Faceting) -> Self {
        let mut shapes = self.clone();

        shapes.facet_at(faceting);
        shapes
    }

    #[cfg(test)]
    pub fn facetings(&self) -> usize {
        self.facetings
    }

    #[cfg(test)]
    pub fn faceted_shapes(&self) -> usize {
        self.faceted_shapes
    }

    fn of(
        &mut self,
        previous: &mut BTreeMap<FeatureId, KeptShapes>,
        sources: &Sources<'_>,
        feature: &Feature,
    ) -> Option<Shared<FacetedSketch>> {
        let source = SketchSource::of(sources, feature.id())?;
        let kept = match previous.remove(&feature.id()) {
            Some(kept) if kept.source == source => kept,
            earlier => {
                #[cfg(test)]
                {
                    self.facetings += 1;
                }

                let earlier = earlier.and_then(|earlier| earlier.shapes);
                let displayed = sources.sketches.get(sources.evaluation, feature);
                let states = ConstraintStates::of(sources.evaluation, feature);
                let shapes = match (displayed, states) {
                    (Some(displayed), Some(states)) => {
                        let mut faceter = Faceter::new(&displayed, &states, self.faceting);

                        let faceted = faceter.faceted(earlier.as_ref().map(|earlier| &*earlier.0));

                        #[cfg(test)]
                        {
                            self.faceted_shapes += faceter.faceted;
                        }
                        Some(match earlier {
                            Some(earlier) if *earlier.0 == faceted => earlier,
                            Some(_) | None => Shared(Arc::new(faceted)),
                        })
                    }
                    (Some(_) | None, _) => None,
                };
                KeptShapes { source, shapes }
            }
        };
        let shapes = kept.shapes.clone();

        self.sketches.insert(feature.id(), kept);
        shapes
    }
}

fn previewed_bodies(evaluation: &Evaluation, context: Context) -> Vec<FeatureId> {
    if context.choosing_in_view || context.sketch.is_some() {
        return Vec::new();
    }

    let Some(result) = context
        .solid
        .and_then(|feature| evaluation.feature(feature)?.result.as_ref())
    else {
        return Vec::new();
    };
    body_parts(result)
        .filter_map(|part| part.solid().map(|solid| solid.body))
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OpenView {
    Before,
    Result,
    Ghost,
}

impl OpenView {
    fn of(evaluation: &Evaluation, bodies: &BodyMeshes, open: &BodyBefore) -> Self {
        let computed = match bodies.draft_computed() {
            Some(computed) => computed,
            None => {
                !evaluation.is_pending(open.feature)
                    && evaluation
                        .feature(open.feature)
                        .is_some_and(|status| matches!(status.state, FeatureState::UpToDate))
            }
        };
        match open.choice {
            OpenChoice::Nothing => Self::Ghost,
            OpenChoice::Faces {
                choice: FaceChoice::Splitting,
                ..
            } => Self::Before,
            OpenChoice::Edges { .. } | OpenChoice::Faces { .. } if computed => Self::Result,
            OpenChoice::Edges { .. } | OpenChoice::Faces { .. } => Self::Before,
        }
    }
}

fn splits_faces(open: &BodyBefore) -> bool {
    matches!(
        open.choice,
        OpenChoice::Faces {
            choice: FaceChoice::Splitting,
            ..
        }
    )
}

fn cutting_feature(evaluation: &Evaluation, context: Context) -> Option<FeatureId> {
    if context.choosing_in_view || context.sketch.is_some() {
        return None;
    }
    context
        .solid
        .filter(|feature| !evaluation.cuts(*feature).is_empty())
}

fn control_polygon(sketch: &Sketch, id: EntityId, entity: &Entity) -> Vec<Segment> {
    let shows_handles = matches!(
        entity.spline_kind(),
        Some(
            SplineKind::Control { .. }
                | SplineKind::Conic { .. }
                | SplineKind::Piece { .. }
                | SplineKind::Knotted { .. }
                | SplineKind::Graded { .. }
        )
    );
    match sketch.spline_control_points(id) {
        Some(points) if shows_handles => curve_segments(sketch.plane(), &points, true).collect(),
        _ => Vec::new(),
    }
}

fn drafted(draft: Option<&Evaluation>, feature: FeatureId) -> Option<&Evaluation> {
    draft.filter(|draft| {
        !draft.is_pending(feature)
            && draft
                .feature(feature)
                .is_some_and(|status| status.state == FeatureState::UpToDate)
    })
}

pub fn build(
    sources: &Sources<'_>,
    highlight: &Highlight<'_>,
    context: Context,
    shapes: &mut SketchShapes,
) -> BuiltScene {
    build_keeping(sources, highlight, context, (shapes, &mut Parts::default()))
}

pub fn build_keeping(
    sources: &Sources<'_>,
    highlight: &Highlight<'_>,
    context: Context,
    (shapes, parts): (&mut SketchShapes, &mut Parts),
) -> BuiltScene {
    let Sources {
        document,
        evaluation,
        bodies,
        sketches,
        style,
        aids,
        analyses,
        contrast,
        canvas,
        draft,
        pictures,
        isolated,
    } = *sources;

    let palette = contrast.palette(canvas);
    let editing = context.sketch;

    let rendered = Finishes::of(style, palette, editing.is_none(), &aids) == Finishes::Rendered;
    let bare = rendered && !context.choosing_plane && context.solid.is_none();
    let model = model_bounds(sources, editing.is_none());
    let reference_size = reference_size(model);
    let edited = editing
        .and_then(|id| document.feature(id))
        .and_then(|feature| Some((feature, sketches.get(evaluation, feature)?)));
    let grid_plane = edited
        .as_ref()
        .map_or(Plane::XY, |(_, displayed)| displayed.plane());
    let mut builder = Builder {
        scene: Batch::default(),
        meshes: Vec::new(),
        translucent_meshes: Vec::new(),
        overlay_meshes: Vec::new(),
        flat_meshes: Vec::new(),
        reflective_meshes: Vec::new(),
        silhouettes: Vec::new(),
        picks: PickBlock::default(),
        parts_after: 0,
        parts: PartPicks::default(),
        part_batches: Vec::new(),
        highlight,
        style,
        palette,
        analysis: aids.analysis.map(|analysis| (analyses, analysis)),
        reflection: aids.reflection,
        control_polygons: !aids.control_polygons_hidden,
        pictures: Vec::new(),
        edges: aids.edges,
        body: rgb_color(aids.body.0),
    };

    match &edited {
        Some((feature, displayed)) => {
            builder.sketch_references(feature.id(), displayed.plane(), reference_size);
            if context.intersecting {
                for plane in PrincipalPlane::ALL {
                    if let Some(presence) = PrincipalPresence::of(
                        document,
                        context.principal,
                        PrincipalGeometry::Plane(plane),
                    ) && datum_outline(&plane.plane(), &displayed.plane(), 1.0).is_some()
                    {
                        builder.principal_plane(plane, reference_size, presence.seen_edge_on());
                    }
                }

                let earlier = document
                    .active_features()
                    .take_while(|earlier| earlier.id() != feature.id());
                for datum in earlier {
                    if !datum.hidden && datum.kind.datum().is_some_and(Datum::is_plane) {
                        builder.datum((document, evaluation), datum.id(), false, reference_size);
                    }
                }
            } else if context.projecting {
                builder.projectable_references(
                    (document, context.principal),
                    evaluation,
                    feature.id(),
                    reference_size,
                );
            }
        }
        None if bare => {}
        None => {
            for plane in PrincipalPlane::ALL {
                if let Some(presence) = PrincipalPresence::of(
                    document,
                    context.principal,
                    PrincipalGeometry::Plane(plane),
                ) {
                    builder.principal_plane(plane, reference_size, presence);
                }
            }
            builder.principal_axes_and_origin((document, context.principal), reference_size);
            for feature in document.active_features() {
                let opened = context.solid == Some(feature.id());
                let curve = feature.kind.helix().is_some();
                if (curve || feature.kind.datum().is_some())
                    && (opened || !feature.hidden)
                    && !context.bodies_only
                {
                    let shown = match drafted(draft, feature.id()) {
                        Some(drafted) if opened => drafted,
                        Some(_) | None => evaluation,
                    };
                    if curve {
                        builder.helix(shown, feature.id(), opened);
                    } else {
                        builder.datum((document, shown), feature.id(), opened, reference_size);
                    }
                }
            }
        }
    }
    for feature in document.active_features() {
        let FeatureKind::ReferenceImage(image) = &feature.kind else {
            continue;
        };
        let opened = context.solid == Some(feature.id());

        if !opened && feature.hidden {
            continue;
        }

        let shown = match drafted(draft, feature.id()) {
            Some(drafted) if opened => drafted,
            Some(_) | None => evaluation,
        };
        let pickable = !image.locked && editing.is_none();
        let texture = pictures.and_then(|pictures| pictures.texture(image.picture.digest()));

        builder.reference_image(shown, (feature.id(), image), (opened, pickable), texture);
    }

    let lit_parts = LitParts::of(highlight);

    parts.restart_when_exhausted();
    builder.parts_after = builder.picks.entries.len();

    let palette_key = std::ptr::from_ref(palette).addr();
    let mut lit_picks: Vec<LitPick> = Vec::new();
    let mut previous_shapes = std::mem::take(&mut shapes.sketches);
    let mut previous_sketches = std::mem::take(&mut parts.sketches);

    for (feature, presence) in drawn_sketches(document, editing, context.projecting)
        .filter(|_| !bare && !context.bodies_only)
    {
        let Some(drawn) = shapes.of(&mut previous_shapes, sources, feature) else {
            continue;
        };
        let look = SketchLook {
            shapes: drawn,
            presence,
            control_polygons: presence == Presence::Edited && builder.control_polygons,
            palette: palette_key,
        };
        let lit = match presence {
            Presence::Background => PartLit::default(),
            Presence::Normal | Presence::Edited | Presence::Projectable => {
                lit_parts.of_part(highlight, PartKey::Sketch(feature.id()))
            }
        };
        let unpicked_lit = match presence {
            Presence::Projectable => PartLit {
                chosen: lit.chosen,
                ..PartLit::default()
            },
            Presence::Background | Presence::Normal | Presence::Edited => PartLit::default(),
        };
        let drawn = look.shapes.clone();

        let part = parts.keep(
            previous_sketches.remove(&feature.id()),
            (look, unpicked_lit),
            drawn.0.len(),
            |picks| builder.sketch_part(feature.id(), (&drawn.0, presence), picks),
        );

        lit_picks.extend(part_lit_picks((highlight, palette), &lit, &part.targets));
        builder.add_drawn(&part, PartListing::Amid);
        parts.sketches.insert(feature.id(), part);
    }

    let cutting = cutting_feature(evaluation, context).filter(|_| editing.is_none());
    let open = bodies.body_before().filter(|open| {
        context.solid == Some(open.feature) && editing.is_none() && cutting.is_none()
    });
    let previewed = match cutting {
        Some(_) => Vec::new(),
        None => previewed_bodies(evaluation, context),
    };
    let open_view = open.map(|open| (open, OpenView::of(evaluation, bodies, open)));
    let moved = bodies.moved();
    let mut split_preview = None;
    let healths = Healths::of(document, evaluation);
    let mut previous = std::mem::take(&mut parts.bodies);
    let mut previous_looks = std::mem::take(&mut parts.looks);
    let finishes = Finishes::of(builder.style, palette, editing.is_none(), &aids);

    for (body, mesh) in bodies.iter() {
        if !Drawn::new(document, isolated).body(body) {
            continue;
        }

        let Some(appearance) = document.body_appearance(body) else {
            continue;
        };

        match open_view {
            Some((open, OpenView::Before)) if open.body == body => {
                split_preview = splits_faces(open)
                    .then(|| bodies.drafted(body).map_or(mesh, |draft| &draft.mesh));
                continue;
            }
            Some((open, OpenView::Result)) if open.body == body => {
                let shown = bodies.drafted(body).map_or(mesh, |draft| &draft.mesh);

                builder.open_result(document, evaluation, open, shown);
                continue;
            }
            Some(_) | None => {}
        }

        let drafted_body = bodies.drafted(body).filter(|_| editing.is_none());
        let mesh = drafted_body.map_or(mesh, |shown| shown.mesh.as_ref());
        let looked_in = draft
            .filter(|_| drafted_body.is_some())
            .unwrap_or(evaluation);
        let health = healths.of_body(body);
        let color = match editing {
            Some(_) => None,
            None => Some(health_color(palette, (&appearance, builder.body), health)),
        };
        let opacity = appearance.opacity.map(|percent| f32::from(percent) / 100.0);
        let ghosted = matches!(open_view, Some((open, OpenView::Ghost)) if open.body == body);
        let opacity = match previewed.contains(&body) && !ghosted {
            true => Some(opacity.map_or(PREVIEW_ALPHA, |opacity| opacity.min(PREVIEW_ALPHA))),
            false => opacity,
        };
        let faces = match color {
            Some(color) if color == palette.body(painted_by(&appearance, builder.body)) => parts
                .face_looks(
                    &mut previous_looks,
                    (document, looked_in),
                    (body, &appearance, builder.body),
                    (palette, finishes),
                ),
            Some(_) | None => SameLooks(Arc::default()),
        };
        let dashed = palette.troubled_edges_dashed && editing.is_none() && health != Health::Sound;
        let placement = moved.and_then(|moved| moved.placement_of(body, mesh.source()));

        let look = BodyLook {
            mesh: Shared(Arc::clone(&mesh.mesh)),
            analysed: builder.analysed(mesh).map(Shared),
            color,
            faces,
            dashed,
            opacity,
            pickable: editing.is_none() || context.projecting,
            placement,
            style: builder.style,
            palette: palette_key,
            reflective: builder.reflection.is_some(),
            edges: builder.edges,
        };
        let lit = lit_parts.of_part(highlight, PartKey::Body(body));

        let part = match previous.remove(&body) {
            Some(part) if part.look == look && part.lit == lit => part,
            Some(part) if part.look == look => {
                let picks =
                    PickBlock::spanning(part.picks.first, part.picks.end - part.picks.first);
                let mut restyled = builder.body_part(body, mesh, (look, lit), picks);

                if restyled.drawn.batch == part.drawn.batch {
                    restyled.drawn.batch = part.drawn.batch;
                }
                restyled
            }
            Some(_) | None => {
                let room = mesh.faces.len() + mesh.edges.len() + mesh.vertices.len();
                builder.body_part(body, mesh, (look, lit), parts.picks_for(room))
            }
        };

        builder.add_part(&part);
        parts.bodies.insert(body, part);
        if aids.centres_of_mass
            && editing.is_none()
            && let Some(mass) = mesh.mass()
        {
            builder.centre_of_mass(body, mass, placement);
        }
    }
    if editing.is_none() {
        let open_draft = context
            .solid
            .and_then(|open| Some((open, drafted(draft, open)?)));

        builder.threads(document, evaluation, context.solid, open_draft, isolated);
    }
    match open_view {
        Some((open, OpenView::Before)) => {
            builder.open_before(document, evaluation, open, true);
            if let Some(result) = split_preview {
                builder.split_edges(open, result);
            }
        }
        Some((open, OpenView::Ghost)) => builder.ghost(document, evaluation, open),
        Some((_, OpenView::Result)) | None => {}
    }
    for ghost in highlight.ghosts {
        let shown = bodies
            .ghost(ghost.feature)
            .filter(|before| Drawn::new(document, isolated).body(before.body));
        if let Some(before) = shown {
            builder.lit_ghost(document, evaluation, before, ghost);
        }
    }
    if cutting.is_some() {
        for cut in bodies.cuts() {
            builder.cut_preview(cut);
        }
    }
    if let Some(feature) = context.solid {
        builder.swept(sources, feature, reference_size);
    }

    let shown_regions = edited
        .iter()
        .map(|(feature, _)| (*feature, context.selecting, Layer::Front))
        .chain(
            (context.picks_shown_regions() && !bare)
                .then(|| drawn_sketches(document, editing, context.projecting))
                .into_iter()
                .flatten()
                .map(|(feature, _)| (feature, true, Layer::Model)),
        );
    let mut previous_regions = std::mem::take(&mut parts.regions);

    for (feature, pickable, layer) in shown_regions {
        let Some(source) = SketchSource::of(sources, feature.id()) else {
            continue;
        };
        let regions = found_regions(evaluation, feature.id());
        let room = match pickable {
            true => regions.map_or(0, <[SketchRegion]>::len),
            false => 0,
        };

        let look = RegionsLook {
            source,
            found: regions.is_some(),
            pickable,
            layer,
            palette: palette_key,
        };
        let lit = lit_parts.of_part(highlight, PartKey::Regions(feature.id()));
        let unpicked_lit = match pickable {
            true => PartLit::default(),
            false => lit.clone(),
        };

        let part = parts.keep(
            previous_regions.remove(&feature.id()),
            (look, unpicked_lit),
            room,
            |picks| builder.regions_part(sources, feature, (pickable, layer), picks),
        );

        lit_picks.extend(part_lit_picks((highlight, palette), &lit, &part.targets));
        builder.add_drawn(&part, PartListing::Last);
        parts.regions.insert(feature.id(), part);
    }

    let reference = Aabb::from_points(plane_corners(Plane::XY, reference_size))
        .map(|bounds| bounds.including(Point3::Z * reference_size));
    let everything = match (model, reference) {
        (Some(model), Some(reference)) => model.union(reference),
        (Some(bounds), None) | (None, Some(bounds)) => bounds,
        (None, None) => Aabb::from_point(Point3::ZERO),
    };

    BuiltScene {
        scene: Scene {
            meshes: builder.meshes,
            translucent_meshes: builder.translucent_meshes,
            overlay_meshes: builder.overlay_meshes,
            flat_meshes: builder.flat_meshes,
            reflective_meshes: builder.reflective_meshes,
            silhouettes: builder.silhouettes,
            reflection: aids.reflection.unwrap_or_default(),
            lighting: None,
            backdrop: None,
            section: Vec::new(),
            batches: iter::once(Arc::new(builder.scene))
                .chain(builder.part_batches)
                .collect(),
            lit: LitPicks::new(lit_picks),
            grid: (!bare).then_some(Grid {
                plane: grid_plane,
                color: palette.grid,
            }),
            pictures: builder.pictures,
            ..Scene::default()
        },
        picks: Arc::new(PickTable::of(
            builder.picks,
            builder.parts_after,
            builder.parts,
        )),
        generation: 0,
        everything,
        model,
        edited: edited.map(|(feature, displayed)| EditedSketch {
            feature: feature.id(),
            plane: displayed.plane(),
            bounds: sketches
                .bounds(evaluation, feature, sketch_points_bounds)
                .unwrap_or_else(|| empty_sketch_bounds(displayed.plane())),
        }),
        rendered,
        reference_size,
    }
}

fn sketch_result(evaluation: &Evaluation, feature: FeatureId) -> Option<&SketchResult> {
    evaluation
        .feature(feature)
        .and_then(|status| status.result.as_deref())
        .and_then(FeatureResult::sketch)
}

fn found_regions(evaluation: &Evaluation, feature: FeatureId) -> Option<&[SketchRegion]> {
    match sketch_result(evaluation, feature)?.regions()? {
        Ok(regions) => Some(regions),
        Err(_) => None,
    }
}

fn drawn_sketches(
    document: &Document,
    editing: Option<FeatureId>,
    projecting: bool,
) -> impl Iterator<Item = (&Feature, Presence)> {
    document.active_features().filter_map(move |feature| {
        let presence = match editing {
            Some(edited) if edited == feature.id() => Presence::Edited,
            _ if feature.hidden => return None,
            None => Presence::Normal,
            Some(_) if projecting => Presence::Projectable,
            Some(_) => Presence::Background,
        };
        feature
            .kind
            .sketch()
            .is_some()
            .then_some((feature, presence))
    })
}

pub fn drawn_faceting(sources: &Sources<'_>, context: Context, wanted: Faceting) -> Faceting {
    SketchShapes::new(wanted).drawn_faceting(sources, context, wanted)
}

#[derive(Clone)]
struct CountedSketch {
    source: SketchSource,
    counts: Vec<(Faceting, usize)>,
}

impl CountedSketch {
    fn segments(&mut self, sources: &Sources<'_>, feature: &Feature, faceting: Faceting) -> usize {
        if let Some((_, count)) = self.counts.iter().find(|(counted, _)| *counted == faceting) {
            return *count;
        }

        let count = sources
            .sketches
            .get(sources.evaluation, feature)
            .map_or(0, |sketch| segments_within_budget(&sketch, faceting));

        self.counts.push((faceting, count));
        count
    }
}

fn segments_within_budget(sketch: &Sketch, faceting: Faceting) -> usize {
    sketch
        .entities()
        .filter_map(|(entity, _)| sketch.facet_segments(entity, faceting))
        .try_fold(0usize, |total, segments| {
            total
                .checked_add(segments)
                .filter(|total| *total <= SKETCH_SEGMENT_BUDGET)
        })
        .unwrap_or(SKETCH_SEGMENT_BUDGET + 1)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Presence {
    Normal,
    Edited,
    Background,
    Projectable,
}

impl Presence {
    fn layer(self) -> Layer {
        match self {
            Self::Edited => Layer::Front,
            Self::Normal | Self::Background | Self::Projectable => Layer::Model,
        }
    }
}

struct ConstraintStates<'a> {
    solution: Option<&'a SketchSolution>,
    conflicting: BTreeSet<EntityId>,
    redundant: BTreeSet<EntityId>,
    projected: BTreeSet<EntityId>,
    failed: bool,
}

impl<'a> ConstraintStates<'a> {
    fn of(evaluation: &'a Evaluation, feature: &Feature) -> Option<Self> {
        let definition = feature.kind.sketch()?;
        let mut states = Self {
            solution: None,
            conflicting: BTreeSet::new(),
            redundant: BTreeSet::new(),
            projected: definition.projected().collect(),
            failed: false,
        };
        let Some(status) = evaluation.feature(feature.id()) else {
            return Some(states);
        };

        match &status.state {
            FeatureState::Failed(error) if !error.constraints.is_empty() => {
                states.conflicting = entities_of(definition, &error.constraints);
            }
            FeatureState::Failed(_)
            | FeatureState::Waiting(_)
            | FeatureState::Outdated
            | FeatureState::Suppressed
            | FeatureState::RolledBack => states.failed = true,
            FeatureState::UpToDate => {
                states.solution = status
                    .result
                    .as_deref()
                    .and_then(FeatureResult::sketch)
                    .map(|result| &result.solution);

                let redundant: Vec<ConstraintId> = states
                    .solution
                    .into_iter()
                    .flat_map(SketchSolution::redundancies)
                    .flat_map(|redundancy| {
                        std::iter::once(redundancy.constraint)
                            .chain(redundancy.duplicates.iter().copied())
                    })
                    .collect();

                states.redundant = entities_of(definition, &redundant);
            }
        }
        Some(states)
    }

    fn state(&self, entity: EntityId) -> SketchState {
        if self.conflicting.contains(&entity) {
            SketchState::Conflicting
        } else if self.failed {
            SketchState::Failed
        } else if self.redundant.contains(&entity) {
            SketchState::Redundant
        } else if self.projected.contains(&entity) {
            SketchState::Projected
        } else if self
            .solution
            .and_then(|solution| solution.entity_state(entity))
            == Some(EntityState::FullyConstrained)
        {
            SketchState::FullyConstrained
        } else {
            SketchState::UnderConstrained
        }
    }
}

fn entities_of(sketch: &Sketch, constraints: &[ConstraintId]) -> BTreeSet<EntityId> {
    constraints
        .iter()
        .filter_map(|constraint| sketch.constraint(*constraint))
        .flat_map(Constraint::entities)
        .collect()
}

struct Builder<'a> {
    scene: Batch,
    meshes: Vec<MeshInstance>,
    translucent_meshes: Vec<MeshInstance>,
    overlay_meshes: Vec<MeshInstance>,
    flat_meshes: Vec<MeshInstance>,
    reflective_meshes: Vec<MeshInstance>,
    silhouettes: Vec<Silhouette>,
    picks: PickBlock,
    parts_after: usize,
    parts: PartPicks,
    part_batches: Vec<Arc<Batch>>,
    highlight: &'a Highlight<'a>,
    style: DisplayStyle,
    palette: &'static ScenePalette,
    analysis: Option<(&'a Analyses, FaceAnalysis)>,
    reflection: Option<Reflection>,
    control_polygons: bool,
    pictures: Vec<ScenePicture>,
    edges: EdgeLook,
    body: Color,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PartListing {
    Amid,
    Last,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct PrincipalPresence {
    opacity: f32,
    picked: bool,
    seen: f32,
}

impl PrincipalPresence {
    fn of(
        document: &Document,
        principal: PrincipalView,
        geometry: PrincipalGeometry,
    ) -> Option<Self> {
        principal.opacity(document, geometry).map(|opacity| Self {
            opacity,
            picked: principal.shows(document, geometry),
            seen: match geometry {
                PrincipalGeometry::Plane(plane) => principal.edge_on.share_seen(plane),
                PrincipalGeometry::Axis(_) | PrincipalGeometry::Origin => 1.0,
            },
        })
    }

    fn seen_edge_on(self) -> Self {
        Self { seen: 1.0, ..self }
    }

    fn seen_unless(self, lit: bool) -> Option<Self> {
        match lit {
            true => Some(self),
            false => (self.seen > 0.0).then_some(Self {
                opacity: self.opacity * self.seen,
                ..self
            }),
        }
    }

    fn faded(self, color: Color) -> Color {
        color.with_alpha(color.alpha * self.opacity)
    }

    fn register(
        self,
        picks: &mut PickBlock,
        pickable: Pickable,
        priority: PickPriority,
    ) -> Option<PickId> {
        self.picked
            .then(|| picks.register(pickable, priority))
            .flatten()
    }
}

impl<'a> Builder<'a> {
    fn part_builder(&self, picks: PickBlock) -> Self {
        Builder {
            scene: Batch::default(),
            meshes: Vec::new(),
            translucent_meshes: Vec::new(),
            overlay_meshes: Vec::new(),
            flat_meshes: Vec::new(),
            reflective_meshes: Vec::new(),
            silhouettes: Vec::new(),
            picks,
            parts_after: 0,
            parts: PartPicks::default(),
            part_batches: Vec::new(),
            highlight: self.highlight,
            style: self.style,
            palette: self.palette,
            analysis: self.analysis,
            reflection: self.reflection,
            control_polygons: self.control_polygons,
            pictures: Vec::new(),
            edges: self.edges,
            body: self.body,
        }
    }

    fn sketch_part(
        &self,
        feature: FeatureId,
        (shapes, presence): (&FacetedSketch, Presence),
        picks: PickBlock,
    ) -> Drawing {
        let mut part = self.part_builder(picks);

        let targets = part.sketch(feature, shapes, presence);

        part.scene.lit_by_pick = true;
        Drawing {
            picks: part.picks,
            batch: part.scene,
            targets,
        }
    }

    fn regions_part(
        &self,
        sources: &Sources<'_>,
        feature: &Feature,
        (pickable, layer): (bool, Layer),
        picks: PickBlock,
    ) -> Drawing {
        let mut part = self.part_builder(picks);

        let targets = match sources.sketches.get(sources.evaluation, feature) {
            Some(displayed) => part.closed_regions(
                sources.evaluation,
                feature.id(),
                &displayed,
                (pickable, layer),
            ),
            None => Vec::new(),
        };

        part.scene.lit_by_pick = true;
        Drawing {
            picks: part.picks,
            batch: part.scene,
            targets,
        }
    }

    fn add_drawn<Look>(&mut self, part: &DrawnPart<Look>, listing: PartListing) {
        self.part_batches.extend(part.batch.iter().cloned());

        let picks = Arc::clone(&part.picks);
        match listing {
            PartListing::Amid => self.parts.amid.push(picks),
            PartListing::Last => self.parts.last.push(picks),
        }
    }

    fn body_part(
        &self,
        body: FeatureId,
        mesh: &BodyMesh,
        (look, lit): (BodyLook, PartLit),
        picks: PickBlock,
    ) -> BodyPart {
        let mut part = self.part_builder(picks);

        part.body(
            body,
            mesh,
            (look.color, &look.faces.0, look.dashed),
            look.opacity,
            look.pickable,
            look.placement,
        );
        BodyPart {
            look,
            lit,
            picks: part.picks.finished(),
            drawn: DrawnBody {
                meshes: part.meshes,
                translucent_meshes: part.translucent_meshes,
                flat_meshes: part.flat_meshes,
                reflective_meshes: part.reflective_meshes,
                silhouettes: part.silhouettes,
                batch: finished(part.scene),
            },
        }
    }

    fn add_part(&mut self, part: &BodyPart) {
        let drawn = &part.drawn;

        self.meshes.extend(drawn.meshes.iter().cloned());
        self.translucent_meshes
            .extend(drawn.translucent_meshes.iter().cloned());
        self.flat_meshes.extend(drawn.flat_meshes.iter().cloned());
        self.reflective_meshes
            .extend(drawn.reflective_meshes.iter().cloned());
        self.silhouettes.extend(drawn.silhouettes.iter().cloned());
        self.part_batches.extend(drawn.batch.iter().cloned());
        self.parts.amid.push(Arc::clone(&part.picks));
    }

    fn emphasis(&self, pickable: Pickable) -> f32 {
        self.highlight
            .emphasis(pickable, self.palette.selection_widening)
    }

    fn principal_plane(&mut self, plane: PrincipalPlane, size: f64, presence: PrincipalPresence) {
        let pickable = Pickable::Plane(plane);
        let Some(presence) = presence.seen_unless(self.emphasis(pickable) > 0.0) else {
            return;
        };

        let pick = presence.register(&mut self.picks, pickable, PickPriority::Surface);
        let corners = plane_corners(plane.plane(), size);
        let edge = presence.faded(self.highlight.color(
            &self.palette.lines,
            pickable,
            self.palette.plane_edge,
        ));
        let width = PLANE_EDGE_WIDTH + self.emphasis(pickable) * HIGHLIGHT_EXTRA_WIDTH;

        for (index, start) in corners.iter().enumerate() {
            let Some(end) = corners.get((index + 1) % corners.len()) else {
                continue;
            };

            self.scene.lines.push(Line {
                start: *start,
                end: *end,
                color: edge,
                width,
                layer: Layer::Reference,
                pick,
                stroke: Stroke::Solid,
            });
        }
        self.scene.fills.push(Fill::convex(
            &corners,
            presence.faded(self.highlight.fill_color(
                &self.palette.lines,
                pickable,
                self.palette.plane_fill,
            )),
            Layer::Reference,
            pick,
        ));
    }

    fn reference_image(
        &mut self,
        evaluation: &Evaluation,
        (feature, image): (FeatureId, &ReferenceImage),
        (opened, pickable): (bool, bool),
        texture: Option<&Arc<PictureTexture>>,
    ) {
        let Some(placed) = image_tools::placed(evaluation, feature) else {
            return;
        };
        let item = Pickable::Datum(feature);
        let pick = pickable
            .then(|| self.picks.register(item, PickPriority::Surface))
            .flatten();
        let corners = placed.corners();
        let lit = self.emphasis(item) > 0.0;

        if opened || lit || texture.is_none() {
            let color = self
                .highlight
                .color(&self.palette.lines, item, self.palette.datum_edge);
            let extra = if opened {
                OPENED_DATUM_EXTRA_WIDTH
            } else {
                0.0
            };
            let width = PLANE_EDGE_WIDTH + extra + self.emphasis(item) * HIGHLIGHT_EXTRA_WIDTH;
            let next = corners.iter().cycle().skip(1);
            for (start, end) in corners.iter().zip(next) {
                self.scene.lines.push(Line {
                    start: *start,
                    end: *end,
                    color,
                    width,
                    layer: Layer::Reference,
                    pick,
                    stroke: Stroke::Solid,
                });
            }
        }
        if let Some(texture) = texture {
            self.pictures.push(ScenePicture {
                texture: Arc::clone(texture),
                corners,
                alpha: image.alpha(),
                in_front: image.in_front,
                pick,
            });
        }
    }

    fn datum(
        &mut self,
        (document, evaluation): (&Document, &Evaluation),
        feature: FeatureId,
        opened: bool,
        size: f64,
    ) {
        let pickable = Pickable::Datum(feature);
        let failed = matches!(
            evaluation.feature(feature).map(|status| &status.state),
            Some(FeatureState::Failed(_) | FeatureState::Outdated)
        );
        let (edge, fill) = if failed {
            (
                self.palette.failed_datum_edge,
                self.palette.failed_datum_fill,
            )
        } else {
            (self.palette.datum_edge, self.palette.datum_fill)
        };
        let extra = if opened {
            OPENED_DATUM_EXTRA_WIDTH
        } else {
            0.0
        };

        let width = PLANE_EDGE_WIDTH + extra + self.emphasis(pickable) * HIGHLIGHT_EXTRA_WIDTH;
        let color = self.highlight.color(&self.palette.lines, pickable, edge);
        let pick = self.picks.register(pickable, PickPriority::Curve);

        let line = |start: Point3, end: Point3, width: f32| Line {
            start,
            end,
            color,
            width,
            layer: Layer::Reference,
            pick,
            stroke: Stroke::Solid,
        };
        match datum_tools::result(evaluation, feature) {
            Some(DatumResult::Plane(plane)) => {
                let middle = datum_tools::plane_middle(document, evaluation, feature, &plane);
                let corners = datum_plane_corners(plane, middle, size);
                let next = corners.iter().cycle().skip(1);

                let outline: Vec<Line> = corners
                    .iter()
                    .zip(next)
                    .map(|(start, end)| line(*start, *end, width))
                    .collect();

                self.scene.lines.extend(outline);
                self.scene.fills.push(Fill::convex(
                    &corners,
                    self.highlight
                        .fill_color(&self.palette.lines, pickable, fill),
                    Layer::Reference,
                    self.picks.register(pickable, PickPriority::Surface),
                ));
            }
            Some(DatumResult::Axis(ray)) => {
                let [start, end] = axis_ends(ray, Point3::ZERO, size);

                let axis = line(start, end, width + AXIS_WIDTH - PLANE_EDGE_WIDTH);

                self.scene.lines.push(axis);
            }
            Some(DatumResult::Point(position)) => {
                let extra = if opened {
                    OPENED_DATUM_POINT_EXTRA
                } else {
                    0.0
                };

                self.scene.markers.push(Marker {
                    position,
                    color,
                    diameter: DATUM_POINT_DIAMETER
                        + extra
                        + self.emphasis(pickable) * HIGHLIGHT_EXTRA_DIAMETER,
                    layer: Layer::Reference,
                    pick: self.picks.register(pickable, PickPriority::Point),
                });
            }
            Some(DatumResult::Frame(frame)) => {
                self.frame(feature, &frame, (failed, extra), size);
                self.scene.markers.push(Marker {
                    position: frame.origin(),
                    color,
                    diameter: FRAME_ORIGIN_DIAMETER
                        + extra
                        + self.emphasis(pickable) * HIGHLIGHT_EXTRA_DIAMETER,
                    layer: Layer::Reference,
                    pick: self.picks.register(pickable, PickPriority::Point),
                });
            }
            None => {}
        }
    }

    fn helix(&mut self, evaluation: &Evaluation, feature: FeatureId, opened: bool) {
        let pickable = Pickable::Datum(feature);
        let failed = matches!(
            evaluation.feature(feature).map(|status| &status.state),
            Some(FeatureState::Failed(_) | FeatureState::Outdated)
        );
        let edge = if failed {
            self.palette.failed_datum_edge
        } else {
            self.palette.datum_edge
        };
        let extra = if opened {
            OPENED_DATUM_EXTRA_WIDTH
        } else {
            0.0
        };

        let width = AXIS_WIDTH + extra + self.emphasis(pickable) * HIGHLIGHT_EXTRA_WIDTH;
        let color = self.highlight.color(&self.palette.lines, pickable, edge);
        let pick = self.picks.register(pickable, PickPriority::Curve);
        let points = helix_tools::points(evaluation, feature);

        let lines = points.windows(2).filter_map(|pair| match pair {
            [start, end] => Some(Line {
                start: *start,
                end: *end,
                color,
                width,
                layer: Layer::Reference,
                pick,
                stroke: Stroke::Solid,
            }),
            _ => None,
        });

        self.scene.lines.extend(lines);
    }

    fn frame(
        &mut self,
        feature: FeatureId,
        frame: &Plane,
        (failed, extra): (bool, f32),
        size: f64,
    ) {
        let length = size * FRAME_AXIS_SCALE;

        for plane in PrincipalPlane::ALL {
            let Some(corners) = frame_square(frame, plane, length) else {
                continue;
            };
            let pickable = Pickable::FramePlane { feature, plane };
            let (edge, fill) = if failed {
                (
                    self.palette.failed_datum_edge,
                    self.palette.failed_datum_fill,
                )
            } else {
                (self.palette.datum_edge, self.palette.datum_fill)
            };

            let color = self.highlight.color(&self.palette.lines, pickable, edge);
            let width = PLANE_EDGE_WIDTH + extra + self.emphasis(pickable) * HIGHLIGHT_EXTRA_WIDTH;
            let pick = self.picks.register(pickable, PickPriority::Surface);
            let next = corners.iter().cycle().skip(1);

            let outline: Vec<Line> = corners
                .iter()
                .zip(next)
                .map(|(start, end)| Line {
                    start: *start,
                    end: *end,
                    color,
                    width,
                    layer: Layer::Reference,
                    pick,
                    stroke: Stroke::Solid,
                })
                .collect();

            self.scene.lines.extend(outline);
            self.scene.fills.push(Fill::convex(
                &corners,
                self.highlight
                    .fill_color(&self.palette.lines, pickable, fill),
                Layer::Reference,
                pick,
            ));
        }
        for axis in PrincipalAxis::ALL {
            let Some(ray) = axis.in_frame(frame) else {
                continue;
            };
            let pickable = Pickable::FrameAxis { feature, axis };
            let base = if failed {
                self.palette.failed_datum_edge
            } else {
                self.palette.axis(Axis::of(axis))
            };

            self.scene.lines.push(Line {
                start: ray.origin(),
                end: ray.at(length),
                color: self.highlight.color(&self.palette.lines, pickable, base),
                width: AXIS_WIDTH + extra + self.emphasis(pickable) * HIGHLIGHT_EXTRA_WIDTH,
                layer: Layer::Reference,
                pick: self.picks.register(pickable, PickPriority::Curve),
                stroke: Stroke::Solid,
            });
        }
    }

    fn body(
        &mut self,
        body: FeatureId,
        mesh: &BodyMesh,
        (color, looks, dashed): (Option<Color>, &FaceLooks, bool),
        opacity: Option<f32>,
        pickable: bool,
        placement: Option<RigidTransform>,
    ) {
        let placed =
            |point: Point3| placement.map_or(point, |placement| placement.apply_point(point));
        let own =
            |face: &BodyFace, base: Color| looks.colours.get(&face.key).copied().unwrap_or(base);
        let style = match color {
            Some(_) => self.style,
            None => DisplayStyle::default(),
        };
        let own_alpha = |face: &BodyFace, alpha: f32| {
            looks.opacities.get(&face.key).map_or(alpha, |own| {
                if style.is_translucent() {
                    own.min(XRAY_FACE_ALPHA)
                } else {
                    *own
                }
            })
        };
        let see_through = match (style.is_translucent(), opacity) {
            (true, Some(opacity)) => Some(opacity.min(XRAY_FACE_ALPHA)),
            (true, None) => Some(XRAY_FACE_ALPHA),
            (false, opacity) if style.shows_faces() => opacity,
            (false, _) => None,
        };

        if let (Some(alpha), Some(base)) = (see_through, color) {
            let picked = pickable && !style.is_translucent();
            let faces = mesh
                .faces
                .iter()
                .map(|face| {
                    let pickable = Pickable::Face {
                        body,
                        face: face.key,
                    };
                    let base = own(face, base);
                    let alpha = own_alpha(face, alpha);
                    let finish = match style.is_translucent() {
                        true => None,
                        false => self.finish_of(looks, face, pickable),
                    };
                    match picked {
                        true => FaceStyle {
                            color: self
                                .highlight
                                .color(&self.palette.faces, pickable, base)
                                .with_alpha(alpha),
                            pick: self.picks.register(pickable, PickPriority::Surface),
                            finish,
                        },
                        false => FaceStyle {
                            color: base.with_alpha(alpha),
                            pick: None,
                            finish,
                        },
                    }
                })
                .collect();

            self.translucent_meshes.push(MeshInstance {
                mesh: Arc::clone(&mesh.mesh),
                faces,
                placement,
            });
        } else if style.shows_faces() {
            let palette = self.palette;
            let face_base = |base: Color| {
                if style.is_drawing() {
                    palette.drawing_face
                } else {
                    base
                }
            };
            let analysed = self
                .analysed(mesh)
                .filter(|_| color.is_some() && placement.is_none());
            let faces = match (&analysed, color) {
                (Some(analysed), Some(base)) => {
                    self.analysed_faces(body, mesh, analysed, |face| face_base(own(face, base)))
                }
                _ => mesh
                    .faces
                    .iter()
                    .map(|face| match color {
                        Some(base) => {
                            let base = face_base(own(face, base));
                            let pickable = Pickable::Face {
                                body,
                                face: face.key,
                            };
                            let finish = match style.is_drawing() {
                                true => None,
                                false => self.finish_of(looks, face, pickable),
                            };
                            FaceStyle {
                                color: self.highlight.color(&self.palette.faces, pickable, base),
                                pick: self.picks.register(pickable, PickPriority::Surface),
                                finish,
                            }
                        }
                        None if pickable => {
                            let pickable = Pickable::Face {
                                body,
                                face: face.key,
                            };
                            FaceStyle {
                                color: self.highlight.color(
                                    &self.palette.faces,
                                    pickable,
                                    self.palette.background_body,
                                ),
                                pick: self.picks.register(pickable, PickPriority::Surface),
                                finish: None,
                            }
                        }
                        None => FaceStyle {
                            color: self.palette.background_body,
                            pick: None,
                            finish: None,
                        },
                    })
                    .collect(),
            };
            let mut instance = MeshInstance {
                mesh: analysed.as_ref().map_or_else(
                    || Arc::clone(&mesh.mesh),
                    |analysed| Arc::clone(&analysed.mesh),
                ),
                faces: faces.into(),
                placement,
            };
            if self.reflection.is_some() && color.is_some() && placement.is_none() {
                self.reflective_meshes.push(instance);
            } else if style.is_drawing() {
                self.flat_meshes.push(instance);
            } else {
                if analysed.is_none() && !looks.opacities.is_empty() {
                    let alphas: Vec<f32> =
                        mesh.faces.iter().map(|face| own_alpha(face, 1.0)).collect();
                    if alphas.iter().any(|alpha| *alpha < 1.0) {
                        let (solid, clear): (Vec<FaceStyle>, Vec<FaceStyle>) = instance
                            .faces
                            .iter()
                            .zip(alphas)
                            .map(|(style, alpha)| {
                                let with = |alpha: f32| FaceStyle {
                                    color: style.color.with_alpha(alpha),
                                    ..*style
                                };
                                match alpha < 1.0 {
                                    true => (with(0.0), with(alpha)),
                                    false => (*style, with(0.0)),
                                }
                            })
                            .unzip();

                        self.translucent_meshes.push(MeshInstance {
                            faces: clear.into(),
                            ..instance.clone()
                        });
                        instance.faces = solid.into();
                    }
                }
                self.meshes.push(instance);
            }
        }

        let edge_color = if style.shows_edges() {
            self.palette.body_edge
        } else {
            self.palette.body_edge.with_alpha(0.0)
        };
        let edge_width = self.edge_width();
        let pickable_edges = pickable;
        let shows_hidden_edges = style.shows_hidden_edges() && color.is_some();

        if style.shows_edges() && !self.edges.outlines_hidden {
            let silhouette_color = match color {
                Some(_) => self.palette.body_edge,
                None => self.palette.background_body_edge,
            };
            let silhouette = Silhouette {
                mesh: Arc::clone(&mesh.mesh),
                color: silhouette_color,
                width: edge_width,
                dashed,
                dashed_where_hidden: shows_hidden_edges,
                placement,
            };

            self.silhouettes.push(silhouette);
        }

        let mut polylines = Vec::with_capacity(mesh.edges.len());

        for edge in &mesh.edges {
            let pickable = Pickable::Edge {
                body,
                edge: edge.name,
            };
            let (color, width, pick) = match color {
                Some(_) => (
                    self.highlight
                        .color(&self.palette.lines, pickable, edge_color),
                    edge_width + self.emphasis(pickable) * HIGHLIGHT_EXTRA_WIDTH,
                    self.picks.register(pickable, PickPriority::Curve),
                ),
                None if pickable_edges => (
                    self.highlight.color(
                        &self.palette.lines,
                        pickable,
                        self.palette.background_body_edge,
                    ),
                    edge_width + self.emphasis(pickable) * HIGHLIGHT_EXTRA_WIDTH,
                    self.picks.register(pickable, PickPriority::Curve),
                ),
                None => (self.palette.background_body_edge, edge_width, None),
            };

            let drawn = EdgeStroke {
                color,
                width,
                pick,
                dashed,
                dashed_where_hidden: shows_hidden_edges,
            };
            if let Ok(polyline) = u32::try_from(edge.polyline()) {
                polylines.push(RunPolyline {
                    polyline,
                    color,
                    width,
                    pick,
                    stroke: drawn.kind(),
                });
            }
        }
        if !polylines.is_empty() {
            self.scene.runs.push(PolylineRun {
                source: mesh.polylines(),
                placement,
                layer: Layer::Model,
                polylines,
            });
        }
        if color.is_none() && !pickable_edges {
            return;
        }
        for vertex in &mesh.vertices {
            let pickable = Pickable::Vertex {
                body,
                vertex: vertex.key,
            };

            self.scene.markers.push(Marker {
                position: placed(vertex.position),
                color: self
                    .highlight
                    .color(&self.palette.lines, pickable, UNMARKED_VERTEX),
                diameter: self.palette.point_diameter
                    + self.emphasis(pickable) * HIGHLIGHT_EXTRA_DIAMETER,
                layer: Layer::Model,
                pick: self.picks.register(pickable, PickPriority::Point),
            });
        }
    }

    fn finish_of(
        &self,
        looks: &FaceLooks,
        face: &BodyFace,
        pickable: Pickable,
    ) -> Option<SurfaceFinish> {
        match self.highlight.is_lit(pickable) && !looks.lit_when_highlighted {
            true => None,
            false => looks.finish(face),
        }
    }

    fn edge_width(&self) -> f32 {
        self.palette.body_edge_width * self.edges.weight.factor()
    }

    fn plain_silhouette(&mut self, mesh: &Arc<ShadedMesh>) {
        if self.edges.outlines_hidden {
            return;
        }
        self.silhouettes.push(Silhouette {
            mesh: Arc::clone(mesh),
            color: self.palette.body_edge,
            width: self.edge_width(),
            dashed: false,
            dashed_where_hidden: false,
            placement: None,
        });
    }

    fn analysed(&self, mesh: &BodyMesh) -> Option<Arc<Analysed>> {
        let (analyses, analysis) = self.analysis?;
        match analyses.of(&mesh.mesh, analysis) {
            Outcome::Ready(analysed) => Some(analysed),
            Outcome::Working | Outcome::Stopped | Outcome::Failed => None,
        }
    }

    fn analysed_faces(
        &mut self,
        body: FeatureId,
        mesh: &BodyMesh,
        analysed: &Analysed,
        unbanded: impl Fn(&BodyFace) -> Color,
    ) -> Vec<FaceStyle> {
        let mut registered: BTreeMap<usize, Option<PickId>> = BTreeMap::new();
        analysed
            .pieces
            .iter()
            .map(|piece| {
                let face = mesh.faces.get(piece.source);
                let base = match (Band::of_class(piece.class), face) {
                    (Some(band), _) => band.colour(self.palette),
                    (None, Some(face)) => unbanded(face),
                    (None, None) => self.palette.background_body,
                };
                let Some(face) = face else {
                    return FaceStyle {
                        color: base,
                        pick: None,
                        finish: None,
                    };
                };
                let pickable = Pickable::Face {
                    body,
                    face: face.key,
                };
                let pick = *registered
                    .entry(piece.source)
                    .or_insert_with(|| self.picks.register(pickable, PickPriority::Surface));
                FaceStyle {
                    color: self.highlight.color(&self.palette.faces, pickable, base),
                    pick,
                    finish: None,
                }
            })
            .collect()
    }

    fn centre_of_mass(
        &mut self,
        body: FeatureId,
        mass: &BodyMass,
        placement: Option<RigidTransform>,
    ) {
        let centroid = mass.properties.centroid;

        if !(mass.properties.volume > 0.0 && centroid.is_finite()) {
            return;
        }

        let position = placement.map_or(centroid, |placement| placement.apply_point(centroid));
        let pickable = Pickable::CentreOfMass(body);
        let color =
            self.highlight
                .color(&self.palette.lines, pickable, self.palette.centre_of_mass);
        let diameter = self.palette.point_diameter * CENTRE_OF_MASS_SCALE
            + self.emphasis(pickable) * HIGHLIGHT_EXTRA_DIAMETER;
        let marker = |color: Color, diameter: f32, pick| Marker {
            position,
            color,
            diameter,
            layer: Layer::Front,
            pick,
        };
        let pick = self.picks.register(pickable, PickPriority::Point);

        self.scene.markers.extend([
            marker(
                self.palette.outline,
                diameter * CENTRE_OF_MASS_OUTLINE,
                pick,
            ),
            marker(color, diameter, None),
            marker(self.palette.outline, diameter * CENTRE_OF_MASS_HOLE, None),
            marker(color, diameter * CENTRE_OF_MASS_DOT, None),
        ]);
    }

    fn cut_preview(&mut self, cut: &BodyMesh) {
        self.overlay_meshes.push(MeshInstance {
            mesh: Arc::clone(&cut.mesh),
            faces: vec![
                FaceStyle {
                    color: self.palette.cut_preview.with_alpha(CUT_PREVIEW_ALPHA),
                    pick: None,
                    finish: None,
                };
                cut.faces.len()
            ]
            .into(),
            placement: None,
        });

        let width = self.edge_width();
        for edge in &cut.edges {
            let segments = cut.points(edge).segments().map(|(start, end)| Line {
                start,
                end,
                color: self.palette.cut_preview_edge,
                width,
                layer: Layer::Front,
                pick: None,
                stroke: Stroke::Solid,
            });

            self.scene.lines.extend(segments);
        }
    }

    fn open_result(
        &mut self,
        document: &Document,
        evaluation: &Evaluation,
        open: &BodyBefore,
        mesh: &BodyMesh,
    ) {
        let color = body_color((self.palette, self.body), document, evaluation, open.body);
        let faces = match &open.choice {
            OpenChoice::Faces {
                opened,
                choice:
                    FaceChoice::Moving { .. }
                    | FaceChoice::Deleting
                    | FaceChoice::Embossing
                    | FaceChoice::Splitting,
                ..
            } => self.choosable_faces(open.feature, &mesh.faces, opened, color, |_| true),
            OpenChoice::Faces {
                opened,
                choice: FaceChoice::Opening,
                ..
            } => {
                let openable_before: BTreeSet<FaceKey> = open
                    .before
                    .faces
                    .iter()
                    .filter(|face| face.openable)
                    .map(|face| face.key)
                    .collect();
                self.choosable_faces(open.feature, &mesh.faces, opened, color, |face| {
                    openable_before.contains(&face.key)
                })
            }
            OpenChoice::Edges { .. } | OpenChoice::Nothing => mesh
                .faces
                .iter()
                .map(|_| FaceStyle {
                    color,
                    pick: None,
                    finish: None,
                })
                .collect(),
        };

        self.meshes.push(MeshInstance {
            mesh: Arc::clone(&mesh.mesh),
            faces: faces.into(),
            placement: None,
        });
        self.plain_silhouette(&mesh.mesh);

        let width = self.edge_width();

        for edge in &mesh.edges {
            self.scene
                .lines
                .extend(mesh.points(edge).segments().map(|(start, end)| Line {
                    start,
                    end,
                    color: self.palette.body_edge,
                    width,
                    layer: Layer::Model,
                    pick: None,
                    stroke: Stroke::Solid,
                }));
        }
        if let OpenChoice::Faces {
            opened,
            choice: FaceChoice::Opening | FaceChoice::Deleting,
            ..
        } = &open.choice
        {
            self.opened_faces(open, opened);
        }
        self.open_before(document, evaluation, open, false);
    }

    fn split_edges(&mut self, open: &BodyBefore, result: &BodyMesh) {
        let before: BTreeSet<EdgeName> = open.before.edges.iter().map(|edge| edge.name).collect();
        let width = self.edge_width() + CHOSEN_EDGE_EXTRA_WIDTH;
        for edge in result
            .edges
            .iter()
            .filter(|edge| !before.contains(&edge.name))
        {
            let segments = result.points(edge).segments().map(|(start, end)| Line {
                start,
                end,
                color: self.palette.lines.selected,
                width,
                layer: Layer::Model,
                pick: None,
                stroke: Stroke::Solid,
            });

            self.scene.lines.extend(segments);
        }
    }

    fn opened_faces(&mut self, open: &BodyBefore, opened: &BTreeSet<FaceKey>) {
        let left = FaceStyle {
            color: self.palette.faces.selected.with_alpha(0.0),
            pick: None,
            finish: None,
        };
        let faces = open
            .before
            .faces
            .iter()
            .map(|face| {
                if !opened.contains(&face.key) {
                    return left;
                }

                let pickable = Pickable::ShellFace {
                    feature: open.feature,
                    face: face.key,
                };
                let color = if self.highlight.is_hovered(pickable) {
                    self.palette.faces.hovered
                } else {
                    self.palette.faces.selected
                };
                FaceStyle {
                    color: color.with_alpha(PREVIEW_ALPHA),
                    pick: self.picks.register(pickable, PickPriority::Surface),
                    finish: None,
                }
            })
            .collect();

        self.translucent_meshes.push(MeshInstance {
            mesh: Arc::clone(&open.before.mesh),
            faces,
            placement: None,
        });
    }

    fn ghost(&mut self, document: &Document, evaluation: &Evaluation, open: &BodyBefore) {
        let color = body_color((self.palette, self.body), document, evaluation, open.body)
            .with_alpha(GHOST_ALPHA);

        self.translucent_meshes.push(MeshInstance {
            mesh: Arc::clone(&open.before.mesh),
            faces: open
                .before
                .faces
                .iter()
                .map(|_| FaceStyle {
                    color,
                    pick: None,
                    finish: None,
                })
                .collect(),
            placement: None,
        });
    }

    fn lit_ghost(
        &mut self,
        document: &Document,
        evaluation: &Evaluation,
        before: &BodyBefore,
        ghost: &Ghost,
    ) {
        let colour = body_color((self.palette, self.body), document, evaluation, before.body)
            .with_alpha(GHOST_ALPHA);
        let lit = self.palette.faces.hovered.with_alpha(PREVIEW_ALPHA);

        let faces = before
            .before
            .faces
            .iter()
            .map(|face| FaceStyle {
                color: if ghost.faces.contains(&face.key) {
                    lit
                } else {
                    colour
                },
                pick: None,
                finish: None,
            })
            .collect();

        self.translucent_meshes.push(MeshInstance {
            mesh: Arc::clone(&before.before.mesh),
            faces,
            placement: None,
        });
        for edge in &before.before.edges {
            let (colour, width, dashed) = if ghost.edges.contains(&edge.name) {
                (
                    self.palette.lines.hovered,
                    self.edge_width() + HIGHLIGHT_EXTRA_WIDTH,
                    false,
                )
            } else {
                (self.palette.body_edge, self.edge_width(), true)
            };
            let mut along = 0.0;
            for (start, end) in before.before.points(edge).segments() {
                let stroke = match dashed {
                    true => Stroke::Dashed { along },
                    false => Stroke::Solid,
                };

                along += start.distance(end) as f32;
                self.scene.lines.push(Line {
                    start,
                    end,
                    color: colour,
                    width,
                    layer: Layer::Model,
                    pick: None,
                    stroke,
                });
            }
        }
    }

    fn choosable_faces(
        &mut self,
        feature: FeatureId,
        faces: &[BodyFace],
        chosen: &BTreeSet<FaceKey>,
        color: Color,
        choosable: impl Fn(&BodyFace) -> bool,
    ) -> Vec<FaceStyle> {
        faces
            .iter()
            .map(|face| {
                if !choosable(face) {
                    return FaceStyle {
                        color,
                        pick: None,
                        finish: None,
                    };
                }

                let pickable = Pickable::ShellFace {
                    feature,
                    face: face.key,
                };
                let base = if chosen.contains(&face.key) {
                    self.palette.faces.selected
                } else {
                    color
                };

                let color = if self.highlight.is_hovered(pickable) {
                    self.palette.faces.hovered
                } else {
                    base
                };
                FaceStyle {
                    color,
                    pick: self.picks.register(pickable, PickPriority::Surface),
                    finish: None,
                }
            })
            .collect()
    }

    fn open_before(
        &mut self,
        document: &Document,
        evaluation: &Evaluation,
        open: &BodyBefore,
        with_faces: bool,
    ) {
        let (chosen, opened) = match &open.choice {
            OpenChoice::Edges { chosen, .. } => (Some(chosen), None),
            OpenChoice::Faces { opened, choice, .. } => (None, Some((opened, *choice))),
            OpenChoice::Nothing => (None, None),
        };

        if with_faces {
            let color = body_color((self.palette, self.body), document, evaluation, open.body);
            let faces = match opened {
                Some((opened, choice)) => {
                    self.choosable_faces(open.feature, &open.before.faces, opened, color, |face| {
                        face.openable || choice != FaceChoice::Opening
                    })
                }
                None => open
                    .before
                    .faces
                    .iter()
                    .map(|_| FaceStyle {
                        color,
                        pick: None,
                        finish: None,
                    })
                    .collect(),
            };

            self.meshes.push(MeshInstance {
                mesh: Arc::clone(&open.before.mesh),
                faces: faces.into(),
                placement: None,
            });
            self.plain_silhouette(&open.before.mesh);
        }
        for edge in &open.before.edges {
            let (color, width, pick) = match &chosen {
                Some(chosen) => {
                    let pickable = Pickable::BlendEdge {
                        feature: open.feature,
                        edge: edge.name,
                    };
                    let (base, extra) = if chosen.explicit.contains(&edge.name) {
                        (self.palette.lines.selected, CHOSEN_EDGE_EXTRA_WIDTH)
                    } else if chosen.followed.contains(&edge.name) {
                        (self.palette.followed_edge, CHOSEN_EDGE_EXTRA_WIDTH)
                    } else {
                        (self.palette.body_edge, 0.0)
                    };

                    let color = if self.highlight.is_hovered(pickable) {
                        self.palette.lines.hovered
                    } else {
                        base
                    };
                    let width =
                        self.edge_width() + extra + self.emphasis(pickable) * HIGHLIGHT_EXTRA_WIDTH;
                    (
                        color,
                        width,
                        self.picks.register(pickable, PickPriority::Curve),
                    )
                }
                None => (self.palette.body_edge, self.edge_width(), None),
            };

            let segments = open
                .before
                .points(edge)
                .segments()
                .map(|(start, end)| Line {
                    start,
                    end,
                    color,
                    width,
                    layer: Layer::Model,
                    pick,
                    stroke: Stroke::Solid,
                });

            self.scene.lines.extend(segments);
        }
    }

    fn pattern_axes(&mut self, sources: &Sources<'_>, feature: FeatureId, reference_size: f64) {
        let Sources {
            document,
            evaluation,
            ..
        } = *sources;
        let Some(pattern) = document
            .feature(feature)
            .and_then(|owner| owner.kind.pattern())
        else {
            return;
        };

        let near = evaluation
            .body_result(pattern.body)
            .and_then(|result| result.solid())
            .and_then(SolidResult::bounding_box)
            .map_or(Point3::ZERO, |bounds| bounds.center());
        for axis in pattern.axes() {
            let Some(ray) = displayed_axis(evaluation, feature, axis) else {
                continue;
            };
            let [start, end] = axis_ends(ray, near, reference_size);

            self.scene.lines.push(Line {
                start,
                end,
                color: self.palette.revolve_axis,
                width: REVOLVE_AXIS_WIDTH,
                layer: Layer::Model,
                pick: None,
                stroke: Stroke::Solid,
            });
        }
    }

    fn swept(&mut self, sources: &Sources<'_>, feature: FeatureId, reference_size: f64) {
        self.pattern_axes(sources, feature, reference_size);

        let Sources {
            document,
            evaluation,
            sketches,
            ..
        } = *sources;

        if let Some(emboss) = document
            .feature(feature)
            .and_then(|owner| owner.kind.emboss())
        {
            self.emboss_regions(sources, feature, emboss);
            return;
        }

        let Some(solid) = document
            .feature(feature)
            .and_then(|owner| owner.kind.solid())
        else {
            return;
        };
        let Some(plane) = sketch_plane(document, evaluation, solid.sketch()) else {
            return;
        };

        if let SolidFeature::Revolve(revolve) = solid {
            let displayed = document
                .feature(solid.sketch())
                .and_then(|sketch| sketches.get(evaluation, sketch));
            let ends = match &revolve.axis {
                RevolveAxis::Sketch(line) => match line.reference() {
                    Some(reference) => Some(reference_points(plane, reference, reference_size)),
                    None => displayed
                        .as_deref()
                        .and_then(|sketch| sketch.line_endpoints(*line))
                        .map(|(start, end)| [plane.to_world(start), plane.to_world(end)]),
                },
                RevolveAxis::Model(axis) => displayed_axis(evaluation, feature, axis)
                    .map(|ray| axis_ends(ray, plane.origin(), reference_size)),
            };
            if let Some([start, end]) = ends {
                self.scene.lines.push(Line {
                    start,
                    end,
                    color: self.palette.revolve_axis,
                    width: REVOLVE_AXIS_WIDTH,
                    layer: Layer::Model,
                    pick: None,
                    stroke: Stroke::Solid,
                });
            }
        }

        let Some(offered) = selection::swept_regions(document, evaluation, feature) else {
            return;
        };
        let chosen = offered.chosen(solid.regions());

        self.region_fills(feature, offered.regions, &chosen, &plane);
    }

    fn emboss_regions(&mut self, sources: &Sources<'_>, feature: FeatureId, emboss: &Emboss) {
        let Sources {
            document,
            evaluation,
            ..
        } = *sources;
        let RegionChoice::Chosen(_) = &emboss.regions else {
            return;
        };

        let Some(offered) = selection::swept_regions(document, evaluation, feature) else {
            return;
        };
        let Some(plane) = sketch_plane(document, evaluation, offered.sketch) else {
            return;
        };
        let chosen = offered.chosen(&emboss.regions);

        self.region_fills(feature, offered.regions, &chosen, &plane);
    }

    fn region_fills(
        &mut self,
        feature: FeatureId,
        regions: &[SketchRegion],
        chosen: &BTreeSet<RegionKey>,
        plane: &Plane,
    ) {
        for region in regions {
            let Some(mesh) = &region.mesh else {
                continue;
            };
            let key = region.region.key();
            let pickable = Pickable::Region {
                feature,
                region: key,
            };
            let base = if chosen.contains(&key) {
                self.palette.chosen_region
            } else {
                self.palette.open_region
            };

            self.scene.fills.push(Fill {
                triangles: region_triangles(mesh, plane),
                color: self.region_color(pickable, base),
                layer: Layer::Front,
                pick: self.picks.register(pickable, PickPriority::Surface),
            });
        }
    }

    fn region_color(&self, pickable: Pickable, base: Color) -> Color {
        if self.highlight.is_hovered(pickable) {
            self.palette.lines.hovered.with_alpha(HOVERED_REGION_ALPHA)
        } else if self.highlight.selection.contains(pickable) {
            self.palette.chosen_region
        } else {
            base
        }
    }

    fn closed_regions(
        &mut self,
        evaluation: &Evaluation,
        feature: FeatureId,
        displayed: &Sketch,
        (pickable, layer): (bool, Layer),
    ) -> Vec<LitTarget> {
        let Some(result) = sketch_result(evaluation, feature) else {
            return Vec::new();
        };
        let Some(Ok(regions)) = result.regions() else {
            return Vec::new();
        };

        if !result.geometry.same_geometry(displayed) {
            return Vec::new();
        }

        let plane = displayed.plane();
        let mut targets = Vec::new();

        for region in regions {
            let Some(mesh) = &region.mesh else {
                continue;
            };
            let region = Pickable::SketchRegion {
                feature,
                region: region.region.key(),
            };
            let pick = match pickable {
                true => self.picks.register(region, PickPriority::Surface),
                false => None,
            };
            let color = match pick {
                Some(pick) => {
                    targets.push(LitTarget {
                        pickable: region,
                        pick,
                        lights: Lights::Region,
                    });
                    self.palette.closed_region
                }
                None => self.region_color(region, self.palette.closed_region),
            };

            self.scene.fills.push(Fill {
                triangles: region_triangles(mesh, &plane),
                color,
                layer,
                pick,
            });
        }
        targets
    }

    fn threads(
        &mut self,
        document: &Document,
        evaluation: &Evaluation,
        open: Option<FeatureId>,
        draft: Option<(FeatureId, &Evaluation)>,
        isolated: Option<&BTreeSet<FeatureId>>,
    ) {
        let placed = match draft {
            Some((drafted, draft)) => placed_threads(document, evaluation)
                .into_iter()
                .filter(|thread| thread.feature != drafted)
                .chain(
                    placed_threads(document, draft)
                        .into_iter()
                        .filter(|thread| thread.feature == drafted),
                )
                .collect(),
            None => placed_threads(document, evaluation),
        };
        for thread in placed.into_iter().filter(|thread| !thread.modelled) {
            let opened = open == Some(thread.feature);
            let hidden = document
                .feature(thread.feature)
                .is_some_and(|feature| feature.hidden && feature.kind.thread().is_some());

            if !Drawn::new(document, isolated).body(thread.body) || (hidden && !opened) {
                continue;
            }

            let (color, width) = if opened {
                (
                    self.palette.lines.selected,
                    THREAD_WIDTH + self.palette.selection_widening * HIGHLIGHT_EXTRA_WIDTH,
                )
            } else {
                (self.palette.thread, THREAD_WIDTH)
            };
            let placement = thread.placement;
            let direction = placement.direction;
            let across = direction.any_orthonormal_vector();

            let beside = direction.cross(across);
            let radius = placement.thread_radius;

            let circle = |centre: Point3| -> Vec<Point3> {
                (0..=THREAD_SEGMENTS)
                    .map(|step| {
                        let angle = std::f64::consts::TAU * step as f64 / THREAD_SEGMENTS as f64;
                        centre + (across * angle.cos() + beside * angle.sin()) * radius
                    })
                    .collect()
            };
            let end = placement.end();
            let sides = [across, -across, beside, -beside]
                .map(|offset| vec![placement.start + offset * radius, end + offset * radius]);

            let drawn = std::iter::once((circle(placement.start), false))
                .chain(std::iter::once((circle(end), true)))
                .chain(sides.into_iter().map(|side| (side, true)));
            for (points, dashed) in drawn {
                let stroke = EdgeStroke {
                    color,
                    width,
                    pick: None,
                    dashed,
                    dashed_where_hidden: true,
                };

                self.scene.lines.extend(edge_lines(
                    points.iter().copied().zip(points.iter().copied().skip(1)),
                    &|point| point,
                    stroke,
                ));
            }
        }
    }

    fn axis(&mut self, axis: Axis, size: f64, presence: PrincipalPresence) {
        let pickable = Pickable::Axis(axis);
        let base = self.palette.axis(axis);

        self.scene.lines.push(Line {
            start: Point3::ZERO,
            end: axis.direction() * size,
            color: presence.faded(self.highlight.color(&self.palette.lines, pickable, base)),
            width: AXIS_WIDTH + self.emphasis(pickable) * HIGHLIGHT_EXTRA_WIDTH,
            layer: Layer::Reference,
            pick: presence.register(&mut self.picks, pickable, PickPriority::Curve),
            stroke: Stroke::Solid,
        });
    }

    fn principal_axes_and_origin(
        &mut self,
        (document, principal): (&Document, PrincipalView),
        size: f64,
    ) {
        for axis in Axis::ALL {
            if let Some(presence) = PrincipalPresence::of(
                document,
                principal,
                PrincipalGeometry::Axis(axis.principal()),
            ) {
                self.axis(axis, size, presence);
            }
        }
        if let Some(presence) =
            PrincipalPresence::of(document, principal, PrincipalGeometry::Origin)
        {
            self.origin(presence);
        }
    }

    fn projectable_references(
        &mut self,
        (document, principal): (&Document, PrincipalView),
        evaluation: &Evaluation,
        sketch: FeatureId,
        size: f64,
    ) {
        self.principal_axes_and_origin((document, principal), size);

        let earlier = document
            .active_features()
            .take_while(|earlier| earlier.id() != sketch);
        for datum in earlier {
            let projectable = datum
                .kind
                .datum()
                .is_some_and(|kind| kind.is_axis() || kind.is_point());
            if !datum.hidden && projectable {
                self.datum((document, evaluation), datum.id(), false, size);
            }
        }
    }

    fn origin(&mut self, presence: PrincipalPresence) {
        let pickable = Pickable::Origin;

        self.scene.markers.push(Marker {
            position: Point3::ZERO,
            color: presence.faded(self.highlight.color(
                &self.palette.lines,
                pickable,
                self.palette.origin,
            )),
            diameter: ORIGIN_DIAMETER + self.emphasis(pickable) * HIGHLIGHT_EXTRA_DIAMETER,
            layer: Layer::Reference,
            pick: presence.register(&mut self.picks, pickable, PickPriority::Point),
        });
    }

    fn sketch_references(&mut self, feature: FeatureId, plane: Plane, size: f64) {
        for (reference, color) in [
            (
                Reference::HorizontalAxis,
                self.palette.sketch_horizontal_axis,
            ),
            (Reference::VerticalAxis, self.palette.sketch_vertical_axis),
        ] {
            let pickable = Pickable::SketchEntity {
                feature,
                entity: reference.id(),
            };
            let [start, end] = reference_points(plane, reference, size);

            self.scene.lines.push(Line {
                start,
                end,
                color: self.highlight.color(&self.palette.lines, pickable, color),
                width: SKETCH_AXIS_WIDTH + self.emphasis(pickable) * HIGHLIGHT_EXTRA_WIDTH,
                layer: Layer::Front,
                pick: self.picks.register(pickable, PickPriority::Curve),
                stroke: Stroke::Solid,
            });
        }

        let pickable = Pickable::SketchEntity {
            feature,
            entity: EntityId::ORIGIN,
        };

        self.scene.markers.push(Marker {
            position: plane.origin(),
            color: self
                .highlight
                .color(&self.palette.lines, pickable, self.palette.origin),
            diameter: ORIGIN_DIAMETER + self.emphasis(pickable) * HIGHLIGHT_EXTRA_DIAMETER,
            layer: Layer::Front,
            pick: self.picks.register(pickable, PickPriority::Point),
        });
    }

    fn sketch(
        &mut self,
        feature: FeatureId,
        shapes: &FacetedSketch,
        presence: Presence,
    ) -> Vec<LitTarget> {
        let layer = presence.layer();
        let mut targets = Vec::new();

        for shape in shapes.shapes() {
            let faceted = &shape.faceted.0;
            let pickable = Pickable::SketchEntity {
                feature,
                entity: shape.entity,
            };
            let (state, emphasis, pickable) = match presence {
                Presence::Background => (SketchState::Background, 0.0, None),
                Presence::Projectable if shape.entity.is_reference() => {
                    (SketchState::Background, self.emphasis(pickable), None)
                }
                Presence::Projectable => (SketchState::Background, 0.0, Some(pickable)),
                Presence::Normal | Presence::Edited => (shape.state, 0.0, Some(pickable)),
            };
            let look = self.palette.look(state);
            let mut target = |pick: Option<PickId>, lights: Lights| {
                if let Some(pick) = pick {
                    targets.push(LitTarget {
                        pickable: Pickable::SketchEntity {
                            feature,
                            entity: shape.entity,
                        },
                        pick,
                        lights,
                    });
                }
                pick
            };
            match &faceted.outline {
                Outline::Point(position) => {
                    let pick = pickable
                        .and_then(|pickable| self.picks.register(pickable, PickPriority::Point));

                    self.scene.markers.push(Marker {
                        position: *position,
                        color: look.point,
                        diameter: self.palette.point_diameter + emphasis * HIGHLIGHT_EXTRA_DIAMETER,
                        layer,
                        pick: target(pick, Lights::Point),
                    });
                    if look.fill == PointFill::Hollow {
                        self.scene.markers.push(Marker {
                            position: *position,
                            color: self.palette.hole,
                            diameter: self.palette.hole_diameter,
                            layer,
                            pick: None,
                        });
                    }
                }
                Outline::Curve(segments) => {
                    if presence == Presence::Edited && self.control_polygons {
                        self.scene
                            .lines
                            .extend(faceted.control_polygon.iter().map(|segment| Line {
                                start: segment.start,
                                end: segment.end,
                                color: look.curve,
                                width: self.palette.curve_width,
                                layer,
                                pick: None,
                                stroke: segment.stroke,
                            }));
                    }

                    let width =
                        self.palette.curve_width(look.weight) + emphasis * HIGHLIGHT_EXTRA_WIDTH;
                    let pick = pickable
                        .and_then(|pickable| self.picks.register(pickable, PickPriority::Curve));
                    let pick = target(pick, Lights::Curve);

                    self.scene.lines.extend(segments.iter().map(|segment| Line {
                        start: segment.start,
                        end: segment.end,
                        color: look.curve,
                        width,
                        layer,
                        pick,
                        stroke: segment.stroke,
                    }));
                }
            }
        }
        targets
    }
}

struct CurveStyle {
    color: Color,
    width: f32,
    layer: Layer,
    pick: Option<PickId>,
    dashed: bool,
}

#[derive(Clone, Copy)]
struct EdgeStroke {
    color: Color,
    width: f32,
    pick: Option<PickId>,
    dashed: bool,
    dashed_where_hidden: bool,
}

impl EdgeStroke {
    fn kind(&self) -> StrokeKind {
        match (self.dashed_where_hidden, self.dashed) {
            (true, seen_dashed) => StrokeKind::DashedWhereHidden { seen_dashed },
            (false, true) => StrokeKind::Dashed,
            (false, false) => StrokeKind::Solid,
        }
    }
}

fn edge_lines<'a>(
    segments: impl Iterator<Item = (Point3, Point3)> + 'a,
    placed: &'a impl Fn(Point3) -> Point3,
    stroke: EdgeStroke,
) -> impl Iterator<Item = Line> + 'a {
    let mut along = 0.0;
    segments.map(move |(start, end)| {
        let line_stroke = stroke.kind().at(along as f32);

        along += start.distance(end);
        Line {
            start: placed(start),
            end: placed(end),
            color: stroke.color,
            width: stroke.width,
            layer: Layer::Model,
            pick: stroke.pick,
            stroke: line_stroke,
        }
    })
}

fn curve_segments(plane: Plane, points: &[Point2], dashed: bool) -> impl Iterator<Item = Segment> {
    let mut along = 0.0;
    points.windows(2).filter_map(move |pair| match *pair {
        [start, end] => {
            let stroke = if dashed {
                Stroke::Dashed {
                    along: along as f32,
                }
            } else {
                Stroke::Solid
            };

            along += start.distance(end);
            Some(Segment {
                start: plane.to_world(start),
                end: plane.to_world(end),
                stroke,
            })
        }
        _ => None,
    })
}

fn curve_lines(plane: Plane, points: &[Point2], style: CurveStyle) -> impl Iterator<Item = Line> {
    curve_segments(plane, points, style.dashed).map(move |segment| Line {
        start: segment.start,
        end: segment.end,
        color: style.color,
        width: style.width,
        layer: style.layer,
        pick: style.pick,
        stroke: segment.stroke,
    })
}

pub fn add_preview(scene: &mut Batch, palette: &ScenePalette, plane: Plane, preview: &Preview) {
    for curve in &preview.curves {
        let style = CurveStyle {
            color: palette.preview_curve,
            width: palette.curve_width,
            layer: Layer::Front,
            pick: None,
            dashed: preview.construction,
        };

        scene.lines.extend(curve_lines(plane, curve, style));
    }
    for curve in &preview.removed {
        let style = CurveStyle {
            color: palette.trimmed_curve,
            width: palette.curve_width + HIGHLIGHT_EXTRA_WIDTH,
            layer: Layer::Front,
            pick: None,
            dashed: false,
        };

        scene.lines.extend(curve_lines(plane, curve, style));
    }
    for curve in &preview.left_out {
        let style = CurveStyle {
            color: palette.trimmed_curve,
            width: palette.curve_width,
            layer: Layer::Front,
            pick: None,
            dashed: true,
        };

        scene.lines.extend(curve_lines(plane, curve, style));
    }
    for curve in &preview.aimed {
        let style = CurveStyle {
            color: palette.lines.hovered,
            width: palette.curve_width + HIGHLIGHT_EXTRA_WIDTH,
            layer: Layer::Front,
            pick: None,
            dashed: false,
        };

        scene.lines.extend(curve_lines(plane, curve, style));
    }
    for guide in &preview.guides {
        let style = CurveStyle {
            color: palette.snap,
            width: GUIDE_WIDTH,
            layer: Layer::Front,
            pick: None,
            dashed: true,
        };

        scene.lines.extend(curve_lines(plane, guide, style));
    }

    let snap = preview.snap.map(|position| Marker {
        position: plane.to_world(position),
        color: palette.snap,
        diameter: SNAP_MARKER_DIAMETER,
        layer: Layer::Front,
        pick: None,
    });
    let points = preview.points.iter().map(|position| Marker {
        position: plane.to_world(*position),
        color: palette.preview_point,
        diameter: palette.point_diameter,
        layer: Layer::Front,
        pick: None,
    });
    let left_out = preview.left_out_points.iter().flat_map(|position| {
        let position = plane.to_world(*position);
        [
            Marker {
                position,
                color: palette.trimmed_curve,
                diameter: palette.point_diameter,
                layer: Layer::Front,
                pick: None,
            },
            Marker {
                position,
                color: palette.hole,
                diameter: palette.point_diameter * LEFT_OUT_HOLE_SHARE,
                layer: Layer::Front,
                pick: None,
            },
        ]
    });
    let aimed = preview.aimed_points.iter().map(|position| Marker {
        position: plane.to_world(*position),
        color: palette.lines.hovered,
        diameter: palette.point_diameter + HIGHLIGHT_EXTRA_WIDTH,
        layer: Layer::Front,
        pick: None,
    });

    scene
        .markers
        .extend(snap.into_iter().chain(points).chain(left_out).chain(aimed));
}

pub fn add_measurement(scene: &mut Batch, palette: &ScenePalette, from: Point3, to: Point3) {
    scene.lines.push(Line {
        start: from,
        end: to,
        color: palette.measured,
        width: MEASURED_WIDTH,
        layer: Layer::Front,
        pick: None,
        stroke: Stroke::Solid,
    });
    for position in [from, to] {
        scene.markers.push(Marker {
            position,
            color: palette.measured,
            diameter: MEASURED_END_DIAMETER,
            layer: Layer::Front,
            pick: None,
        });
    }
}

pub fn add_midpoint(scene: &mut Batch, palette: &ScenePalette, position: Point3) {
    scene.markers.extend([
        Marker {
            position,
            color: palette.measured,
            diameter: MIDPOINT_DIAMETER,
            layer: Layer::Front,
            pick: None,
        },
        Marker {
            position,
            color: palette.hole,
            diameter: MIDPOINT_HOLE_DIAMETER,
            layer: Layer::Front,
            pick: None,
        },
    ]);
}

pub fn add_calibration(
    scene: &mut Batch,
    palette: &ScenePalette,
    from: Point3,
    to: Option<Point3>,
) {
    scene.markers.push(Marker {
        position: from,
        color: palette.measured,
        diameter: CALIBRATION_START_DIAMETER,
        layer: Layer::Front,
        pick: None,
    });
    if let Some(to) = to {
        add_measurement(scene, palette, from, to);
    }
}

pub fn add_problem(scene: &mut Batch, palette: &ScenePalette, position: Point3) {
    scene.markers.push(Marker {
        position,
        color: palette.problem,
        diameter: PROBLEM_DIAMETER,
        layer: Layer::Front,
        pick: None,
    });
}

pub fn add_interference(scene: &mut Batch, palette: &ScenePalette, mark: &Mark) {
    let color = match mark.kind {
        MarkKind::Overlap => palette.problem,
        MarkKind::Touch => palette.measured,
        MarkKind::Unchecked => palette.unchecked,
    };

    scene.markers.push(Marker {
        position: mark.place,
        color,
        diameter: PROBLEM_DIAMETER,
        layer: Layer::Front,
        pick: None,
    });

    let segments = mark
        .outline
        .iter()
        .flat_map(|outline| outline.iter())
        .flat_map(|polyline| polyline.windows(2))
        .filter_map(|pair| match pair {
            [start, end] => Some((*start, *end)),
            _ => None,
        });
    for (start, end) in segments {
        scene.lines.push(Line {
            start,
            end,
            color,
            width: MEASURED_WIDTH,
            layer: Layer::Front,
            pick: None,
            stroke: Stroke::Solid,
        });
    }
}

pub fn region_references(
    keys: &BTreeSet<RegionKey>,
    regions: &[SketchRegion],
) -> Vec<RegionReference> {
    regions
        .iter()
        .filter(|region| keys.contains(&region.region.key()))
        .map(SketchRegion::reference)
        .collect()
}

#[derive(Clone, Debug, Default, PartialEq)]
struct FaceLooks {
    colours: BTreeMap<FaceKey, Color>,
    opacities: BTreeMap<FaceKey, f32>,
    finish: Option<SurfaceFinish>,
    finishes: BTreeMap<FaceKey, SurfaceFinish>,
    lit_when_highlighted: bool,
}

impl FaceLooks {
    fn finish(&self, face: &BodyFace) -> Option<SurfaceFinish> {
        self.finishes.get(&face.key).copied().or(self.finish)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Finishes {
    Hidden,
    Own,
    Rendered,
}

impl Finishes {
    fn of(
        style: DisplayStyle,
        palette: &ScenePalette,
        outside_sketch: bool,
        aids: &ViewAids,
    ) -> Self {
        let plain_view = outside_sketch && aids.analysis.is_none() && aids.reflection.is_none();
        match (style.is_rendered() && plain_view, palette.shows_finishes) {
            (true, _) => Self::Rendered,
            (false, true) => Self::Own,
            (false, false) => Self::Hidden,
        }
    }
}

fn face_looks(
    document: &Document,
    evaluation: &Evaluation,
    body: FeatureId,
    (appearance, default): (&BodyAppearance, Color),
    (palette, finishes): (&ScenePalette, Finishes),
) -> FaceLooks {
    let finish = match finishes {
        Finishes::Hidden => None,
        Finishes::Own => appearance.finish,
        Finishes::Rendered => Some(body_appearance::rendered_finish(appearance)),
    }
    .map(body_appearance::surface);
    let lit_when_highlighted = finishes == Finishes::Rendered && palette.shows_finishes;

    let plain = FaceLooks {
        finish,
        lit_when_highlighted,
        ..FaceLooks::default()
    };

    if appearance.faces.is_empty() {
        return plain;
    }

    let Some(shown) = bodies::shown(evaluation, body) else {
        return plain;
    };
    let splits = document.face_splits(body);

    let own = appearance.face_appearances(&shown.solid, &splits);
    let keys = bodies::face_keys(&shown.solid);

    let looked = || {
        keys.iter()
            .filter_map(|(id, key)| Some((*key, *own.get(id)?)))
    };
    FaceLooks {
        finish,
        lit_when_highlighted,
        finishes: looked()
            .filter(|_| finishes != Finishes::Hidden)
            .filter_map(|(key, look)| Some((key, body_appearance::surface(look.finish?))))
            .collect(),
        colours: looked()
            .map(|(key, look)| {
                let colour = match appearance.colour {
                    None if look.colour == body_appearance::DEFAULT_COLOUR => default,
                    Some(_) | None => rgb_color(look.colour),
                };
                (key, palette.body(colour))
            })
            .collect(),
        opacities: looked()
            .filter_map(|(key, look)| Some((key, (f32::from(look.opacity?) / 100.0).min(1.0))))
            .collect(),
    }
}

fn rgb_color(colour: Rgb) -> Color {
    Color::from_rgb8(colour.red, colour.green, colour.blue)
}

fn painted_by(appearance: &BodyAppearance, default: Color) -> Color {
    appearance.colour.map_or(default, rgb_color)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Health {
    Sound,
    Outdated,
    Failed,
}

fn body_health(document: &Document, evaluation: &Evaluation, body: FeatureId) -> Health {
    let mut health = Health::Sound;

    for feature in document.features_on_body(body) {
        match evaluation.feature(feature.id()).map(|status| &status.state) {
            Some(FeatureState::Failed(_)) => return Health::Failed,
            Some(FeatureState::Outdated | FeatureState::Waiting(_)) => health = Health::Outdated,
            Some(FeatureState::UpToDate | FeatureState::Suppressed | FeatureState::RolledBack)
            | None => {}
        }
    }
    health
}

struct Healths(BTreeMap<FeatureId, Health>);

impl Healths {
    fn of(document: &Document, evaluation: &Evaluation) -> Self {
        let mut healths = BTreeMap::new();

        for feature in document.features() {
            let Some(body) = feature.body() else {
                continue;
            };
            let health = healths.entry(body).or_insert(Health::Sound);
            match evaluation.feature(feature.id()).map(|status| &status.state) {
                Some(FeatureState::Failed(_)) => *health = Health::Failed,
                Some(FeatureState::Outdated | FeatureState::Waiting(_)) => {
                    if *health == Health::Sound {
                        *health = Health::Outdated;
                    }
                }
                Some(
                    FeatureState::UpToDate | FeatureState::Suppressed | FeatureState::RolledBack,
                )
                | None => {}
            }
        }
        Self(healths)
    }

    fn of_body(&self, body: FeatureId) -> Health {
        let own = self.0.get(&body).copied().unwrap_or(Health::Sound);
        let made = match body.is_piece() {
            true => self.0.get(&body.maker()).copied().unwrap_or(Health::Sound),
            false => Health::Sound,
        };
        own.max(made)
    }
}

fn health_color(
    palette: &ScenePalette,
    (appearance, default): (&BodyAppearance, Color),
    health: Health,
) -> Color {
    palette.body(match health {
        Health::Sound => painted_by(appearance, default),
        Health::Outdated => palette.outdated_body,
        Health::Failed => palette.failed_body,
    })
}

fn body_color(
    (palette, default): (&ScenePalette, Color),
    document: &Document,
    evaluation: &Evaluation,
    body: FeatureId,
) -> Color {
    palette.body(match body_health(document, evaluation, body) {
        Health::Sound => document
            .body_appearance(body)
            .map_or(default, |appearance| painted_by(&appearance, default)),
        Health::Outdated => palette.outdated_body,
        Health::Failed => palette.failed_body,
    })
}

fn reference_points(plane: Plane, reference: Reference, size: f64) -> [Point3; 2] {
    let (start, end) = match reference {
        Reference::Origin => (Point2::ZERO, Point2::ZERO),
        Reference::HorizontalAxis => (Point2::new(-size, 0.0), Point2::new(size, 0.0)),
        Reference::VerticalAxis => (Point2::new(0.0, -size), Point2::new(0.0, size)),
    };
    [plane.to_world(start), plane.to_world(end)]
}

fn sketch_entity_points(sketch: &Sketch, entity: EntityId, reference_size: f64) -> Vec<Point3> {
    let plane = sketch.plane();

    if let Some(reference) = entity.reference() {
        return reference_points(plane, reference, reference_size).to_vec();
    }
    match sketch.entity(entity) {
        Some(Entity::Point(position)) => vec![plane.to_world(*position)],
        Some(_) => sketch
            .polyline(entity, BOUNDS_SEGMENT_ANGLE)
            .unwrap_or_default()
            .into_iter()
            .map(|point| plane.to_world(point))
            .collect(),
        None => Vec::new(),
    }
}

pub fn sketch_points_bounds(sketch: &Sketch) -> Option<Aabb> {
    Aabb::from_points(
        sketch
            .entities()
            .flat_map(|(entity, _)| sketch_entity_points(sketch, entity, 0.0)),
    )
}

fn empty_sketch_bounds(plane: Plane) -> Aabb {
    Aabb::from_points(plane_corners(plane, EMPTY_SKETCH_HALF_SIZE))
        .unwrap_or_else(|| Aabb::from_point(plane.origin()))
}

pub fn sketch_plane(
    document: &Document,
    evaluation: &Evaluation,
    feature: FeatureId,
) -> Option<Plane> {
    let solved = evaluation
        .feature(feature)
        .and_then(|status| status.result.as_deref())
        .and_then(FeatureResult::sketch)
        .map(|result| result.geometry.plane());
    solved.or_else(|| Some(document.feature(feature)?.kind.sketch()?.plane()))
}

fn pickable_points(sources: &Sources<'_>, pickable: Pickable, reference_size: f64) -> Vec<Point3> {
    let Sources {
        document,
        evaluation,
        bodies,
        sketches,
        ..
    } = *sources;
    match pickable {
        Pickable::Origin => vec![Point3::ZERO],
        Pickable::Axis(axis) => vec![Point3::ZERO, axis.direction() * reference_size],
        Pickable::Plane(plane) => plane_corners(plane.plane(), reference_size).to_vec(),
        Pickable::SketchEntity { feature, entity } => document
            .feature(feature)
            .and_then(|owner| sketches.get(evaluation, owner))
            .map(|sketch| sketch_entity_points(&sketch, entity, reference_size))
            .unwrap_or_default(),
        Pickable::SketchConstraint { .. } => pickable
            .constrained_entities(document)
            .into_iter()
            .filter(|entity| {
                !matches!(entity, Pickable::SketchEntity { entity, .. } if entity.is_reference())
            })
            .flat_map(|entity| pickable_points(sources, entity, reference_size))
            .collect(),
        Pickable::Face { body, face } => drawn_points(bodies, body, |mesh| {
            mesh.face_bounds(face)
                .map(|bounds| bounds.corners().to_vec())
        }),
        Pickable::Edge { body, edge } => drawn_points(bodies, body, |mesh| {
            mesh.edge_points(edge).map(Iterator::collect)
        }),
        Pickable::Vertex { body, vertex } => drawn_points(bodies, body, |mesh| {
            mesh.vertex_position(vertex).map(|point| vec![point])
        }),
        Pickable::Datum(feature) => datum_points((document, evaluation), feature, reference_size),
        Pickable::FrameAxis { feature, axis } => displayed_frame(evaluation, feature)
            .and_then(|frame| axis.in_frame(&frame))
            .map(|ray| vec![ray.origin(), ray.at(reference_size * FRAME_AXIS_SCALE)])
            .unwrap_or_default(),
        Pickable::FramePlane { feature, plane } => displayed_frame(evaluation, feature)
            .and_then(|frame| frame_square(&frame, plane, reference_size * FRAME_AXIS_SCALE))
            .map(|corners| corners.to_vec())
            .unwrap_or_default(),
        Pickable::CentreOfMass(body) => bodies
            .get(body)
            .and_then(BodyMesh::mass)
            .map(|mass| mass.properties.centroid)
            .into_iter()
            .collect(),
        Pickable::FeatureValue { .. } | Pickable::BodyItem { .. } => Vec::new(),
        Pickable::ShellFace { feature, face } => bodies
            .body_before()
            .filter(|open| open.feature == feature)
            .and_then(|open| open.before.face_bounds(face))
            .map(|bounds| bounds.corners().to_vec())
            .unwrap_or_default(),
        Pickable::BlendEdge { feature, edge } => bodies
            .body_before()
            .filter(|open| open.feature == feature)
            .and_then(|open| open.before.edge_points(edge))
            .map(Iterator::collect)
            .unwrap_or_default(),
        Pickable::Region { feature, region } => selection::swept_regions(document, evaluation, feature)
            .map(|offered| {
                region_points(document, evaluation, offered.sketch, offered.regions, region)
            })
            .unwrap_or_default(),
        Pickable::SketchRegion { feature, region } => selection::sketch_regions(evaluation, feature)
            .map(|regions| region_points(document, evaluation, feature, regions, region))
            .unwrap_or_default(),
    }
}

fn region_triangles(mesh: &RegionMesh, plane: &Plane) -> Vec<[Point3; 3]> {
    mesh.triangles
        .iter()
        .filter_map(|triangle| {
            let [a, b, c] = triangle.map(|index| {
                mesh.points
                    .get(index as usize)
                    .map(|point| plane.to_world(*point))
            });
            Some([a?, b?, c?])
        })
        .collect()
}

fn region_points(
    document: &Document,
    evaluation: &Evaluation,
    sketch: FeatureId,
    regions: &[SketchRegion],
    region: RegionKey,
) -> Vec<Point3> {
    let Some(plane) = sketch_plane(document, evaluation, sketch) else {
        return Vec::new();
    };
    regions
        .iter()
        .filter(|candidate| candidate.region.key() == region)
        .filter_map(|candidate| candidate.mesh.as_ref())
        .flat_map(|mesh| mesh.points.iter().map(|point| plane.to_world(*point)))
        .collect()
}

fn drawn_mesh<'a>(
    bodies: &'a BodyMeshes,
    body: FeatureId,
    committed: &'a BodyMesh,
    drafts_shown: bool,
) -> (&'a BodyMesh, Option<RigidTransform>) {
    let shown = bodies
        .drafted(body)
        .filter(|_| drafts_shown)
        .map_or(committed, |draft| draft.mesh.as_ref());
    let placement = bodies
        .moved()
        .and_then(|moved| moved.placement_of(body, shown.source()));

    (shown, placement)
}

fn drawn_points(
    bodies: &BodyMeshes,
    body: FeatureId,
    points: impl FnOnce(&BodyMesh) -> Option<Vec<Point3>>,
) -> Vec<Point3> {
    let Some(committed) = bodies.get(body) else {
        return Vec::new();
    };
    let (shown, placement) = drawn_mesh(bodies, body, committed, true);
    let points = points(shown).unwrap_or_default();

    match placement {
        Some(placement) => points
            .into_iter()
            .map(|point| placement.apply_point(point))
            .collect(),
        None => points,
    }
}

fn drawn_bounds(
    bodies: &BodyMeshes,
    body: FeatureId,
    committed: &BodyMesh,
    drafts_shown: bool,
) -> Option<Aabb> {
    let (shown, placement) = drawn_mesh(bodies, body, committed, drafts_shown);
    let bounds = shown.bounds()?;

    match placement {
        Some(placement) => {
            Aabb::from_points(bounds.corners().map(|corner| placement.apply_point(corner)))
        }
        None => Some(bounds),
    }
}

fn model_bounds(sources: &Sources<'_>, drafts_shown: bool) -> Option<Aabb> {
    let Sources {
        document,
        evaluation,
        bodies,
        sketches,
        isolated,
        ..
    } = *sources;

    let sketches = document
        .active_features()
        .filter(|feature| !feature.hidden)
        .filter_map(|feature| sketches.bounds(evaluation, feature, sketch_points_bounds))
        .reduce(Aabb::union);
    let shown_bodies = bodies
        .iter()
        .filter(|(body, _)| Drawn::new(document, isolated).body(*body))
        .filter_map(|(body, mesh)| drawn_bounds(bodies, body, mesh, drafts_shown))
        .reduce(Aabb::union);
    let images = document
        .active_features()
        .filter(|feature| !feature.hidden && matches!(feature.kind, FeatureKind::ReferenceImage(_)))
        .filter_map(|feature| image_tools::placed(evaluation, feature.id()))
        .filter_map(|placed| Aabb::from_points(placed.corners()))
        .reduce(Aabb::union);
    [sketches, shown_bodies, images]
        .into_iter()
        .flatten()
        .reduce(Aabb::union)
}

fn reference_size(model: Option<Aabb>) -> f64 {
    model
        .map(|bounds| {
            let reach = bounds.min().abs().max(bounds.max().abs());
            reach.max_element() * REFERENCE_MARGIN
        })
        .unwrap_or(0.0)
        .max(MIN_REFERENCE_SIZE)
}

fn axis_ends(ray: Ray, near: Point3, size: f64) -> [Point3; 2] {
    let middle = (near - ray.origin()).dot(ray.direction());
    [ray.at(middle - size), ray.at(middle + size)]
}

fn datum_plane_corners(plane: Plane, middle: Option<Point3>, size: f64) -> [Point3; 4] {
    let centre = middle
        .unwrap_or_else(|| Point3::ZERO - plane.normal() * plane.signed_distance(Point3::ZERO));
    let centred = Plane::from_frame(centre, plane.normal(), plane.x_axis()).unwrap_or(plane);
    plane_corners(centred, size * DATUM_PLANE_SCALE)
}

fn datum_points(
    (document, evaluation): (&Document, &Evaluation),
    feature: FeatureId,
    size: f64,
) -> Vec<Point3> {
    match datum_tools::result(evaluation, feature) {
        Some(DatumResult::Plane(plane)) => {
            let middle = datum_tools::plane_middle(document, evaluation, feature, &plane);
            datum_plane_corners(plane, middle, size).to_vec()
        }
        Some(DatumResult::Axis(ray)) => axis_ends(ray, Point3::ZERO, size).to_vec(),
        Some(DatumResult::Point(point)) => vec![point],
        Some(DatumResult::Frame(frame)) => {
            let length = size * FRAME_AXIS_SCALE;
            std::iter::once(frame.origin())
                .chain(
                    PrincipalAxis::ALL
                        .into_iter()
                        .filter_map(|axis| Some(axis.in_frame(&frame)?.at(length))),
                )
                .collect()
        }
        None => image_tools::placed(evaluation, feature).map_or_else(
            || helix_tools::points(evaluation, feature),
            |placed| placed.corners().to_vec(),
        ),
    }
}

fn frame_square(frame: &Plane, plane: PrincipalPlane, length: f64) -> Option<[Point3; 4]> {
    let placed = plane.in_frame(frame)?;
    let corner = |a: f64, b: f64| {
        frame.origin() + placed.x_axis() * a * length + placed.y_axis() * b * length
    };
    Some([
        corner(FRAME_SQUARE_FROM, FRAME_SQUARE_FROM),
        corner(FRAME_SQUARE_TO, FRAME_SQUARE_FROM),
        corner(FRAME_SQUARE_TO, FRAME_SQUARE_TO),
        corner(FRAME_SQUARE_FROM, FRAME_SQUARE_TO),
    ])
}

fn plane_corners(plane: Plane, size: f64) -> [Point3; 4] {
    [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
        .map(|(u, v)| plane.to_world(Point2::new(u * size, v * size)))
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use caditor_document::{CancelToken, FeatureKind, ModelEvaluator, Recompute};
    use caditor_expression::{Expression, Unit};
    use caditor_geometry::Plane;

    use super::*;
    use crate::scene_palette::{HIGH_CONTRAST, STANDARD};

    fn document() -> (Document, FeatureId, EntityId) {
        let mut document = Document::default();
        let mut sketch = Sketch::new(Plane::XY);

        let line = sketch.add_line(Point2::ZERO, Point2::new(40.0, 0.0));
        let mut transaction = document.transaction("Add sketch");

        let feature = transaction.add_feature("Base sketch", FeatureKind::from(sketch));

        document.apply(transaction.finish()).unwrap();
        (document, feature, line)
    }

    const FACETING: f64 = 0.01;

    fn build_for(
        document: &Document,
        evaluation: &Evaluation,
        highlight: &Highlight<'_>,
        editing: Option<FeatureId>,
    ) -> BuiltScene {
        build_in(
            Contrast::default(),
            document,
            evaluation,
            highlight,
            editing,
        )
    }

    fn build_in(
        contrast: Contrast,
        document: &Document,
        evaluation: &Evaluation,
        highlight: &Highlight<'_>,
        editing: Option<FeatureId>,
    ) -> BuiltScene {
        build(
            &Sources {
                document,
                evaluation,
                bodies: &BodyMeshes::default(),
                sketches: &DisplayedSketches::default(),
                style: DisplayStyle::default(),
                aids: ViewAids::default(),
                analyses: &Analyses::default(),
                contrast,
                canvas: Canvas::default(),
                draft: None,
                pictures: None,
                isolated: None,
            },
            highlight,
            Context {
                sketch: editing,
                ..Context::default()
            },
            &mut SketchShapes::new(Faceting::within(FACETING)),
        )
    }

    impl BuiltScene {
        fn bounds_with(
            &self,
            document: &Document,
            evaluation: &Evaluation,
            pickables: impl IntoIterator<Item = Pickable>,
        ) -> Option<Aabb> {
            self.bounds_of(
                &Sources {
                    document,
                    evaluation,
                    bodies: &BodyMeshes::default(),
                    sketches: &DisplayedSketches::default(),
                    style: DisplayStyle::default(),
                    aids: ViewAids::default(),
                    analyses: &Analyses::default(),
                    contrast: Contrast::default(),
                    canvas: Canvas::default(),
                    draft: None,
                    pictures: None,
                    isolated: None,
                },
                pickables,
            )
        }
    }

    fn hit(id: PickId, offset_points: f32) -> PickHit {
        PickHit {
            id,
            offset_points,
            position: Point3::ZERO,
        }
    }

    #[test]
    fn every_pickable_gets_a_unique_id_and_sketch_geometry_is_on_its_plane() {
        let (document, feature, line) = document();
        let selection = Selection::default();

        let built = build_for(
            &document,
            &Evaluation::default(),
            &Highlight {
                selection: &selection,
                hovered: &[],
                chosen_rows: &[],
                ghosts: &[],
            },
            None,
        );

        assert_eq!(built.picks.pickables().count(), 3 + 3 + 1 + 3);

        let line_pick = built.picks.id_of(Pickable::SketchEntity {
            feature,
            entity: line,
        });
        let drawn = built
            .scene
            .lines()
            .find(|drawn| drawn.pick == line_pick)
            .unwrap();

        assert_eq!(drawn.end, Point3::new(40.0, 0.0, 0.0));
        assert_eq!(built.everything.max().x, 48.0);
        assert_eq!(built.fit_all().max().x, 40.0);

        let empty = build_for(
            &Document::default(),
            &Evaluation::default(),
            &Highlight {
                selection: &selection,
                hovered: &[],
                chosen_rows: &[],
                ghosts: &[],
            },
            None,
        );

        assert_eq!(empty.model, None);
        assert_eq!(empty.fit_all(), empty.everything);
    }

    fn evaluate(document: &Document) -> Evaluation {
        Recompute::default().run(document, &ModelEvaluator, &CancelToken::never(), &|_, _| {})
    }

    fn picks_of(built: &BuiltScene) -> Vec<Pickable> {
        built.picks.pickables().collect()
    }

    fn sketch_batch(built: &BuiltScene) -> Arc<Batch> {
        built
            .scene
            .batches
            .iter()
            .find(|batch| batch.lit_by_pick)
            .cloned()
            .unwrap()
    }

    #[test]
    fn a_hover_or_selection_on_a_large_sketch_lights_only_its_entities_and_keeps_the_sketch_drawn()
    {
        let (document, feature) =
            crate::viewport::timing::sketch_document(crate::viewport::timing::large_sketch());
        let evaluation = Evaluation::default();
        let mut shapes = SketchShapes::new(Faceting::within(FACETING));
        let mut parts = Parts::default();

        let sketch = document
            .feature(feature)
            .and_then(|feature| feature.kind.sketch())
            .unwrap();
        let of_kind = |point: bool| {
            sketch
                .entities()
                .filter(move |(_, entity)| matches!(entity, Entity::Point(_)) == point)
                .map(move |(entity, _)| Pickable::SketchEntity { feature, entity })
        };
        let line = of_kind(false).next().unwrap();
        let point = of_kind(true).nth(5).unwrap();
        let chosen: Vec<Pickable> = of_kind(false).step_by(97).take(40).collect();
        let mut selection = Selection::default();
        let mut build = |selection: &Selection, hovered: &[Pickable]| {
            build_keeping(
                &Sources {
                    document: &document,
                    evaluation: &evaluation,
                    bodies: &BodyMeshes::default(),
                    sketches: &DisplayedSketches::default(),
                    style: DisplayStyle::default(),
                    aids: ViewAids::default(),
                    analyses: &Analyses::default(),
                    contrast: Contrast::default(),
                    canvas: Canvas::default(),
                    draft: None,
                    pictures: None,
                    isolated: None,
                },
                &Highlight {
                    selection,
                    hovered,
                    chosen_rows: &[],
                    ghosts: &[],
                },
                Context::default(),
                (&mut shapes, &mut parts),
            )
        };

        let rest = build(&selection, &[]);
        let hovered = build(&selection, &[line]);

        selection.extend(chosen.iter().copied());

        let selected = build(&selection, &[point]);
        let lit_entities = |built: &BuiltScene| {
            built
                .scene
                .lit
                .as_slice()
                .iter()
                .map(|lit| {
                    (
                        rest.picks.resolve(lit.pick).map(|(pickable, _)| pickable),
                        lit.color,
                        lit.widening,
                    )
                })
                .collect::<Vec<_>>()
        };
        let lines_of = |built: &BuiltScene, pickable: Pickable| {
            let pick = rest.picks.id_of(pickable);
            built
                .scene
                .lines()
                .filter(|line| line.pick.is_some() && line.pick == pick)
                .map(|line| (line.color, line.width))
                .collect::<Vec<_>>()
        };
        let hovered_point = selected
            .scene
            .markers()
            .find(|marker| marker.pick == rest.picks.id_of(point))
            .unwrap();
        let mut expected_selection: Vec<(Option<Pickable>, Color, f32)> = chosen
            .iter()
            .map(|pickable| {
                (
                    Some(*pickable),
                    STANDARD.lines.selected,
                    STANDARD.selection_widening * HIGHLIGHT_EXTRA_WIDTH,
                )
            })
            .chain([(
                Some(point),
                STANDARD.lines.hovered,
                HIGHLIGHT_EXTRA_DIAMETER,
            )])
            .collect();

        expected_selection.sort_by_key(|(pickable, ..)| rest.picks.id_of(pickable.unwrap()));

        assert!(sketch.entities().count() > 70_000);
        assert!(Arc::ptr_eq(&sketch_batch(&rest), &sketch_batch(&hovered)));
        assert!(Arc::ptr_eq(&sketch_batch(&rest), &sketch_batch(&selected)));
        assert!(rest.picks == hovered.picks && rest.picks == selected.picks);
        assert!(rest.scene.lit.as_slice().is_empty());
        assert_eq!(
            lit_entities(&hovered),
            vec![(Some(line), STANDARD.lines.hovered, HIGHLIGHT_EXTRA_WIDTH)]
        );
        assert_eq!(lit_entities(&selected), expected_selection);
        assert!(lines_of(&hovered, line).iter().all(|lit| *lit
            == (
                STANDARD.lines.hovered,
                STANDARD.curve_width + HIGHLIGHT_EXTRA_WIDTH
            )));
        assert!(
            lines_of(&rest, line)
                .iter()
                .all(|rest| rest.1 == STANDARD.curve_width)
        );
        assert_eq!(hovered_point.color, STANDARD.lines.hovered);
        assert_eq!(
            hovered_point.diameter,
            STANDARD.point_diameter + HIGHLIGHT_EXTRA_DIAMETER
        );
    }

    fn built_keeping(
        (document, evaluation, sketches): (&Document, &Evaluation, &DisplayedSketches),
        highlight: &Highlight<'_>,
        kept: (&mut SketchShapes, &mut Parts),
    ) -> BuiltScene {
        build_keeping(
            &Sources {
                document,
                evaluation,
                bodies: &BodyMeshes::default(),
                sketches,
                style: DisplayStyle::default(),
                aids: ViewAids::default(),
                analyses: &Analyses::default(),
                contrast: Contrast::default(),
                canvas: Canvas::default(),
                draft: None,
                pictures: None,
                isolated: None,
            },
            highlight,
            Context::default(),
            kept,
        )
    }

    fn unpicked_lines(built: &BuiltScene) -> Vec<(Point3, Point3, Color, f32)> {
        sketch_batch(built)
            .all_lines()
            .map(|line| (line.start, line.end, line.color, line.width))
            .collect()
    }

    fn dragged_through(sketch: &Sketch, moves: &[(EntityId, Point2)]) -> Arc<Sketch> {
        let mut dragged = sketch.clone();

        for (point, to) in moves {
            dragged.replace_entity(*point, Entity::Point(*to)).unwrap();
        }
        Arc::new(dragged)
    }

    #[test]
    fn a_drag_of_one_point_on_a_large_sketch_refacets_only_the_entities_it_moves() {
        let (document, feature) =
            crate::viewport::timing::sketch_document(crate::viewport::timing::large_sketch());
        let evaluation = Evaluation::default();
        let selection = Selection::default();
        let highlight = Highlight {
            selection: &selection,
            hovered: &[],
            chosen_rows: &[],
            ghosts: &[],
        };
        let mut shapes = SketchShapes::new(Faceting::within(FACETING));
        let mut parts = Parts::default();
        let mut sketches = DisplayedSketches::default();

        let sketch = document
            .feature(feature)
            .and_then(|feature| feature.kind.sketch())
            .unwrap();
        let (line, start) = sketch
            .entities()
            .find_map(|(id, entity)| match entity {
                Entity::Line { start, .. } => Some((id, *start)),
                _ => None,
            })
            .unwrap();
        let mut build = |sketches: &DisplayedSketches| {
            let built = built_keeping(
                (&document, &evaluation, sketches),
                &highlight,
                (&mut shapes, &mut parts),
            );
            (built, shapes.faceted_shapes())
        };

        let (rest, at_rest) = build(&sketches);

        sketches.show_dragged(
            feature,
            dragged_through(sketch, &[(start, Point2::new(-3.0, 2.0))]),
        );

        let (first, after_first) = build(&sketches);

        sketches.show_dragged(
            feature,
            dragged_through(sketch, &[(start, Point2::new(-6.0, 4.0))]),
        );

        let (second, after_second) = build(&sketches);

        sketches.show_dragged(
            feature,
            dragged_through(sketch, &[(start, Point2::new(-6.0, 4.0))]),
        );

        let (still, after_still) = build(&sketches);
        let fresh = built_keeping(
            (&document, &evaluation, &sketches),
            &highlight,
            (
                &mut SketchShapes::new(Faceting::within(FACETING)),
                &mut Parts::default(),
            ),
        );
        let pick = second.picks.id_of(Pickable::SketchEntity {
            feature,
            entity: line,
        });

        assert!(sketch.entities().count() > 70_000);
        assert!(at_rest > 70_000);
        assert_eq!(after_first - at_rest, 2);
        assert_eq!(after_second - after_first, 2);
        assert_eq!(after_still, after_second);
        assert!(!Arc::ptr_eq(&sketch_batch(&rest), &sketch_batch(&first)));
        assert!(Arc::ptr_eq(&sketch_batch(&second), &sketch_batch(&still)));
        assert!(
            second
                .scene
                .lines()
                .any(|drawn| drawn.pick == pick && drawn.start == Point3::new(-6.0, 4.0, 0.0))
        );
        assert_eq!(unpicked_lines(&second), unpicked_lines(&fresh));
    }

    #[test]
    fn dragging_a_handle_refacets_its_fit_spline_and_draws_as_faceted_afresh() {
        let mut sketch = Sketch::new(Plane::XY);

        let spline = sketch.add_spline_of(
            &[
                Point2::new(0.0, 0.0),
                Point2::new(10.0, 12.0),
                Point2::new(25.0, -4.0),
                Point2::new(40.0, 9.0),
            ],
            SplineKind::fit(false),
        );
        let middle = match sketch.entity(spline) {
            Some(Entity::Spline { points, .. }) => points[1],
            _ => panic!("a spline"),
        };

        let (handle, _) = sketch.add_spline_handle(spline, middle).unwrap();
        let end = match sketch.entity(handle) {
            Some(Entity::Line { end, .. }) => *end,
            _ => panic!("a handle line"),
        };
        let reach = sketch.point(end).unwrap() - sketch.point(middle).unwrap();

        sketch.add_circle(Point2::new(60.0, 0.0), 5.0);

        let (document, feature) = crate::viewport::timing::sketch_document(sketch.clone());
        let evaluation = Evaluation::default();
        let selection = Selection::default();
        let highlight = Highlight {
            selection: &selection,
            hovered: &[],
            chosen_rows: &[],
            ghosts: &[],
        };
        let mut shapes = SketchShapes::new(Faceting::within(FACETING));
        let mut parts = Parts::default();
        let mut sketches = DisplayedSketches::default();

        built_keeping(
            (&document, &evaluation, &sketches),
            &highlight,
            (&mut shapes, &mut parts),
        );

        let at_rest = shapes.faceted_shapes();

        sketches.show_dragged(
            feature,
            dragged_through(
                &sketch,
                &[(end, sketch.point(middle).unwrap() + reach * 2.0)],
            ),
        );

        let dragged = built_keeping(
            (&document, &evaluation, &sketches),
            &highlight,
            (&mut shapes, &mut parts),
        );
        let fresh = built_keeping(
            (&document, &evaluation, &sketches),
            &highlight,
            (
                &mut SketchShapes::new(Faceting::within(FACETING)),
                &mut Parts::default(),
            ),
        );

        assert_eq!(shapes.faceted_shapes() - at_rest, 3);
        assert_eq!(unpicked_lines(&dragged), unpicked_lines(&fresh));
    }

    #[test]
    fn a_hover_or_selection_of_a_region_of_a_large_sketch_lights_it_and_restyles_nothing() {
        let (document, feature) =
            crate::viewport::timing::sketch_document(crate::viewport::timing::large_sketch());

        let model = crate::viewport::timing::with_regions_found(document, feature);
        let (document, evaluation) = (model.document(), model.evaluation());
        let sketches = DisplayedSketches::default();
        let mut shapes = SketchShapes::new(Faceting::within(FACETING));
        let mut parts = Parts::default();

        let regions: Vec<Pickable> = found_regions(evaluation, feature)
            .unwrap()
            .iter()
            .filter(|region| region.mesh.is_some())
            .map(|region| Pickable::SketchRegion {
                feature,
                region: region.region.key(),
            })
            .collect();
        let hovered = regions[0];
        let chosen: Vec<Pickable> = regions
            .iter()
            .skip(1)
            .step_by(53)
            .take(20)
            .copied()
            .collect();
        let mut selection = Selection::default();
        let mut build = |selection: &Selection, hovered: &[Pickable]| {
            built_keeping(
                (document, evaluation, &sketches),
                &Highlight {
                    selection,
                    hovered,
                    chosen_rows: &[],
                    ghosts: &[],
                },
                (&mut shapes, &mut parts),
            )
        };

        let rest = build(&selection, &[]);
        let hovering = build(&selection, &[hovered]);

        selection.extend(chosen.iter().copied());

        let selected = build(&selection, &[]);
        let regions_batch = |built: &BuiltScene| {
            built
                .scene
                .batches
                .iter()
                .find(|batch| batch.lit_by_pick && !batch.fills.is_empty())
                .cloned()
                .unwrap()
        };
        let lit_regions = |built: &BuiltScene| {
            built
                .scene
                .lit
                .as_slice()
                .iter()
                .map(|lit| {
                    (
                        rest.picks.resolve(lit.pick).map(|(pickable, _)| pickable),
                        lit.color,
                    )
                })
                .collect::<Vec<_>>()
        };
        let fill_color = |built: &BuiltScene, pickable: Pickable| {
            let pick = rest.picks.id_of(pickable);
            built
                .scene
                .fills()
                .find(|fill| fill.pick.is_some() && fill.pick == pick)
                .unwrap()
                .color
        };
        let mut expected_selection: Vec<(Option<Pickable>, Color)> = chosen
            .iter()
            .map(|pickable| (Some(*pickable), STANDARD.chosen_region))
            .collect();
        let hovered_color = STANDARD.lines.hovered.with_alpha(HOVERED_REGION_ALPHA);

        expected_selection.sort_by_key(|(pickable, _)| rest.picks.id_of(pickable.unwrap()));

        assert!(regions.len() > 1_000);
        assert!(Arc::ptr_eq(
            &regions_batch(&rest),
            &regions_batch(&hovering)
        ));
        assert!(Arc::ptr_eq(
            &regions_batch(&rest),
            &regions_batch(&selected)
        ));
        assert!(rest.picks == hovering.picks && rest.picks == selected.picks);
        assert!(rest.scene.lit.as_slice().is_empty());
        assert_eq!(lit_regions(&hovering), vec![(Some(hovered), hovered_color)]);
        assert_eq!(lit_regions(&selected), expected_selection);
        assert_eq!(fill_color(&rest, hovered), STANDARD.closed_region);
        assert_eq!(fill_color(&hovering, hovered), hovered_color);
        assert_eq!(fill_color(&selected, chosen[0]), STANDARD.chosen_region);
    }

    fn line_color(built: &BuiltScene, pickable: Pickable) -> Color {
        let pick = built.picks.id_of(pickable);
        built
            .scene
            .lines()
            .find(|line| line.pick == pick)
            .unwrap()
            .color
    }

    #[test]
    fn sketches_tint_their_closed_regions_once_found_and_pick_them_outside_editing() {
        let mut document = Document::default();
        let mut sketch = Sketch::new(Plane::XY);
        let corners = [
            Point2::ZERO,
            Point2::new(10.0, 0.0),
            Point2::new(10.0, 5.0),
            Point2::new(0.0, 5.0),
        ];

        for index in 0..4 {
            sketch.add_line(corners[index], corners[(index + 1) % 4]);
        }
        sketch.add_line(Point2::new(20.0, 0.0), Point2::new(30.0, 0.0));

        let mut transaction = document.transaction("Add sketch");

        let feature = transaction.add_feature("Outline", FeatureKind::from(sketch));

        document.apply(transaction.finish()).unwrap();

        let evaluation = evaluate(&document);
        let selection = Selection::default();
        let highlight = Highlight {
            selection: &selection,
            hovered: &[],
            chosen_rows: &[],
            ghosts: &[],
        };

        let editing = build_for(&document, &evaluation, &highlight, Some(feature));
        let looking = build_for(&document, &evaluation, &highlight, None);

        let tinted: Vec<Cow<'_, Fill>> = editing
            .scene
            .fills()
            .filter(|fill| fill.color == STANDARD.closed_region)
            .collect();

        assert_eq!(tinted.len(), 1);

        let area: f64 = tinted[0]
            .triangles
            .iter()
            .map(|[a, b, c]| (*b - *a).cross(*c - *a).length() / 2.0)
            .sum();

        assert!((area - 50.0).abs() < 1e-9, "{area}");
        assert!(tinted.iter().all(|fill| fill.pick.is_none()));

        let shown: Vec<Cow<'_, Fill>> = looking
            .scene
            .fills()
            .filter(|fill| fill.color == STANDARD.closed_region)
            .collect();

        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].layer, Layer::Model);
        assert!(shown[0].pick.is_some());
    }

    #[test]
    fn editing_shows_only_the_edited_sketch_and_its_references_as_pickable() {
        let (mut document, base, line) = document();
        let mut transaction = document.transaction("Add sketch");
        let mut other = Sketch::new(Plane::XZ);

        other.add_line(Point2::ZERO, Point2::new(0.0, 10.0));

        let side = transaction.add_feature("Side", FeatureKind::from(other));

        document.apply(transaction.finish()).unwrap();

        let selection = Selection::default();
        let highlight = Highlight {
            selection: &selection,
            hovered: &[],
            chosen_rows: &[],
            ghosts: &[],
        };

        let built = build_for(&document, &Evaluation::default(), &highlight, Some(side));

        let references: Vec<Pickable> = [
            EntityId::HORIZONTAL_AXIS,
            EntityId::VERTICAL_AXIS,
            EntityId::ORIGIN,
        ]
        .into_iter()
        .map(|entity| Pickable::SketchEntity {
            feature: side,
            entity,
        })
        .collect();
        let picks = picks_of(&built);

        assert_eq!(picks.len(), 3 + 3);
        assert_eq!(picks[..3], references[..]);
        assert!(picks.iter().all(|pickable| matches!(
            pickable,
            Pickable::SketchEntity { feature, .. } if *feature == side
        )));
        assert_eq!(built.scene.fills().count(), 0);
        assert_eq!(built.scene.grid.as_ref().unwrap().plane, Plane::XZ);

        let background = built
            .scene
            .lines()
            .find(|drawn| drawn.end == Point3::new(40.0, 0.0, 0.0))
            .unwrap();

        assert_eq!(background.pick, None);
        assert_eq!(background.color, STANDARD.background.curve);

        let edited = built.edited.unwrap();

        assert_eq!(edited.feature, side);
        assert_eq!(edited.bounds.max(), Point3::new(0.0, 0.0, 10.0));
        assert_eq!(built.fit_all(), edited.bounds);
        assert!(
            built
                .bounds_with(&document, &Evaluation::default(), [references[0]])
                .is_some_and(|bounds| bounds.max().x > 0.0 && bounds.min().x < 0.0)
        );
        assert!(!picks.contains(&Pickable::SketchEntity {
            feature: base,
            entity: line
        }));
    }

    fn is_part_of(built: &BuiltScene, pick: Option<PickId>, sketch: FeatureId) -> bool {
        pick.and_then(|id| built.picks.resolve(id))
            .is_some_and(|(pickable, _)| {
                matches!(pickable, Pickable::SketchEntity { feature, .. } if feature == sketch)
            })
    }

    #[test]
    fn the_edited_sketch_its_references_and_the_preview_draw_in_front_of_everything_else() {
        let (mut document, base, line) = document();
        let mut transaction = document.transaction("Add sketch");
        let mut other = Sketch::new(Plane::XZ);

        other.add_line(Point2::ZERO, Point2::new(0.0, 10.0));

        let side = transaction.add_feature("Side", FeatureKind::from(other));

        document.apply(transaction.finish()).unwrap();

        let selection = Selection::default();
        let hovered = [Pickable::SketchEntity {
            feature: side,
            entity: EntityId::ORIGIN,
        }];

        let highlight = Highlight {
            selection: &selection,
            hovered: &hovered,
            chosen_rows: &[],
            ghosts: &[],
        };

        let editing = build_for(&document, &Evaluation::default(), &highlight, Some(side));
        let viewing = build_for(&document, &Evaluation::default(), &highlight, None);

        let in_front = |layer: Layer| layer == Layer::Front;

        assert!(editing.scene.lines().any(|drawn| !in_front(drawn.layer)));
        assert!(editing.scene.markers().any(|drawn| !in_front(drawn.layer)));

        for drawn in editing.scene.lines() {
            assert_eq!(
                in_front(drawn.layer),
                is_part_of(&editing, drawn.pick, side),
                "{drawn:?}"
            );
        }
        for drawn in editing.scene.markers() {
            assert_eq!(
                in_front(drawn.layer),
                is_part_of(&editing, drawn.pick, side),
                "{drawn:?}"
            );
        }

        let origin = editing.picks.id_of(hovered[0]);
        let highlighted = editing
            .scene
            .markers()
            .find(|drawn| drawn.pick == origin)
            .unwrap();

        assert_eq!(highlighted.color, STANDARD.lines.hovered);
        assert_eq!(highlighted.layer, Layer::Front);

        let base_line = viewing.picks.id_of(Pickable::SketchEntity {
            feature: base,
            entity: line,
        });

        assert!(viewing.scene.lines().any(|drawn| drawn.pick == base_line));
        assert!(viewing.scene.lines().all(|drawn| !in_front(drawn.layer)));
        assert!(viewing.scene.markers().all(|drawn| !in_front(drawn.layer)));
        assert!(viewing.scene.fills().all(|drawn| !in_front(drawn.layer)));

        let mut preview = Batch::default();

        add_preview(
            &mut preview,
            &STANDARD,
            Plane::XZ,
            &Preview {
                curves: vec![vec![Point2::ZERO, Point2::new(5.0, 5.0)]],
                removed: vec![vec![Point2::new(5.0, 5.0), Point2::new(9.0, 5.0)]],
                points: vec![Point2::new(5.0, 5.0)],
                snap: Some(Point2::ZERO),
                guides: vec![[Point2::ZERO, Point2::new(0.0, 9.0)]],
                construction: false,
                ..Preview::default()
            },
        );

        assert_eq!((preview.lines.len(), preview.markers.len()), (3, 2));
        assert!(matches!(
            preview.lines.last().map(|drawn| drawn.stroke),
            Some(Stroke::Dashed { .. })
        ));
        assert!(preview.lines.iter().all(|drawn| in_front(drawn.layer)));
        assert!(preview.markers.iter().all(|drawn| in_front(drawn.layer)));
    }

    #[test]
    fn left_out_copies_are_dashed_and_hollow_and_the_aimed_copy_is_widened() {
        let mut preview = Batch::default();

        add_preview(
            &mut preview,
            &STANDARD,
            Plane::XY,
            &Preview {
                curves: vec![vec![Point2::ZERO, Point2::new(5.0, 0.0)]],
                left_out: vec![vec![Point2::new(10.0, 0.0), Point2::new(15.0, 0.0)]],
                left_out_points: vec![Point2::new(12.0, 3.0)],
                aimed: vec![vec![Point2::new(10.0, 0.0), Point2::new(15.0, 0.0)]],
                aimed_points: vec![Point2::new(12.0, 3.0)],
                ..Preview::default()
            },
        );

        let [kept, left_out, aimed] = preview.lines.as_slice() else {
            panic!("expected three lines, found {}", preview.lines.len());
        };

        assert!(matches!(kept.stroke, Stroke::Solid));
        assert!(matches!(left_out.stroke, Stroke::Dashed { .. }));
        assert_eq!(left_out.color, STANDARD.trimmed_curve);
        assert!(matches!(aimed.stroke, Stroke::Solid));
        assert!(aimed.width > kept.width);

        let [point, hole, aimed_point] = preview.markers.as_slice() else {
            panic!("expected three markers, found {}", preview.markers.len());
        };

        assert_eq!(point.color, STANDARD.trimmed_curve);
        assert_eq!(hole.color, STANDARD.hole);
        assert!(hole.diameter > 0.0 && hole.diameter < point.diameter);
        assert!(aimed_point.diameter > point.diameter);
    }

    #[test]
    fn sketch_geometry_is_colored_by_its_constraint_state() {
        let mut document = Document::default();
        let mut sketch = Sketch::new(Plane::XY);

        let fixed = sketch.add_line(Point2::ZERO, Point2::new(40.0, 0.0));
        let Some(&Entity::Line { start, end }) = sketch.entity(fixed) else {
            panic!("expected a line");
        };

        sketch
            .add_constraint(Constraint::Coincident(start, EntityId::ORIGIN))
            .unwrap();
        sketch
            .add_constraint(Constraint::Horizontal(fixed))
            .unwrap();
        sketch
            .add_constraint(Constraint::Distance {
                from: start,
                to: end,
                value: Expression::Measure(40.0, Unit::Millimetre),
            })
            .unwrap();

        let free = sketch.add_line(Point2::new(0.0, 10.0), Point2::new(5.0, 20.0));
        let doubled = sketch.add_line(Point2::new(0.0, -10.0), Point2::new(5.0, -10.0));

        sketch
            .add_constraint(Constraint::Horizontal(doubled))
            .unwrap();
        sketch
            .add_constraint(Constraint::Horizontal(doubled))
            .unwrap();

        let mut transaction = document.transaction("Add sketch");

        let feature = transaction.add_feature("States", FeatureKind::from(sketch));

        document.apply(transaction.finish()).unwrap();

        let selection = Selection::default();
        let highlight = Highlight {
            selection: &selection,
            hovered: &[],
            chosen_rows: &[],
            ghosts: &[],
        };
        let entity = |entity| Pickable::SketchEntity { feature, entity };

        let built = build_for(&document, &evaluate(&document), &highlight, Some(feature));

        assert_eq!(
            line_color(&built, entity(fixed)),
            STANDARD.fully_constrained.curve
        );
        assert_eq!(
            line_color(&built, entity(free)),
            STANDARD.under_constrained.curve
        );
        assert_eq!(
            line_color(&built, entity(doubled)),
            STANDARD.redundant.curve
        );

        let mut transaction = document.transaction("Conflict");

        transaction.add_sketch_constraint(feature, Constraint::Vertical(fixed));
        document.apply(transaction.finish()).unwrap();

        let built = build_for(&document, &evaluate(&document), &highlight, Some(feature));

        assert_eq!(
            line_color(&built, entity(fixed)),
            STANDARD.conflicting.curve
        );
        assert_eq!(
            line_color(&built, entity(free)),
            STANDARD.under_constrained.curve
        );

        let selection = Selection::default();
        let hovered = Highlight {
            selection: &selection,
            hovered: &[entity(fixed)],
            chosen_rows: &[],
            ghosts: &[],
        };
        let built = build_for(&document, &evaluate(&document), &hovered, Some(feature));

        assert_eq!(line_color(&built, entity(fixed)), STANDARD.lines.hovered);
    }

    fn line_width(built: &BuiltScene, pickable: Pickable) -> f32 {
        let pick = built.picks.id_of(pickable);
        built
            .scene
            .lines()
            .find(|line| line.pick == pick)
            .unwrap()
            .width
    }

    fn hollow(built: &BuiltScene, pickable: Pickable) -> bool {
        let pick = built.picks.id_of(pickable);
        let marker = built
            .scene
            .markers()
            .find(|marker| marker.pick == pick)
            .unwrap();
        built.scene.markers().any(|hole| {
            hole.pick.is_none()
                && hole.position == marker.position
                && hole.diameter < marker.diameter
                && hole.color == HIGH_CONTRAST.hole
        })
    }

    #[test]
    fn high_contrast_draws_constrained_geometry_heavier_and_free_points_hollow() {
        let mut document = Document::default();
        let mut sketch = Sketch::new(Plane::XY);

        let fixed = sketch.add_line(Point2::ZERO, Point2::new(40.0, 0.0));
        let Some(&Entity::Line { start, end }) = sketch.entity(fixed) else {
            panic!("expected a line");
        };

        sketch
            .add_constraint(Constraint::Coincident(start, EntityId::ORIGIN))
            .unwrap();
        sketch
            .add_constraint(Constraint::Horizontal(fixed))
            .unwrap();
        sketch
            .add_constraint(Constraint::Distance {
                from: start,
                to: end,
                value: Expression::Measure(40.0, Unit::Millimetre),
            })
            .unwrap();

        let free = sketch.add_line(Point2::new(0.0, 10.0), Point2::new(5.0, 20.0));
        let Some(&Entity::Line {
            start: loose_start,
            end: loose_end,
        }) = sketch.entity(free)
        else {
            panic!("expected a line");
        };
        let mut transaction = document.transaction("Add sketch");

        let feature = transaction.add_feature("States", FeatureKind::from(sketch));

        document.apply(transaction.finish()).unwrap();

        let evaluation = evaluate(&document);
        let selection = Selection::default();
        let highlight = Highlight {
            selection: &selection,
            hovered: &[],
            chosen_rows: &[],
            ghosts: &[],
        };
        let entity = |entity| Pickable::SketchEntity { feature, entity };

        let high = build_in(
            Contrast::High,
            &document,
            &evaluation,
            &highlight,
            Some(feature),
        );
        let standard = build_for(&document, &evaluation, &highlight, Some(feature));

        assert!(line_width(&high, entity(fixed)) > line_width(&high, entity(free)));
        assert_eq!(
            line_color(&high, entity(fixed)),
            HIGH_CONTRAST.fully_constrained.curve
        );

        for point in [loose_start, loose_end] {
            assert!(hollow(&high, entity(point)), "{point:?}");
        }
        for point in [start, end] {
            assert!(!hollow(&high, entity(point)), "{point:?}");
        }

        assert_eq!(
            line_width(&standard, entity(fixed)),
            line_width(&standard, entity(free))
        );
        assert!(standard.scene.markers().all(|marker| marker.pick.is_some()));
    }

    #[test]
    fn points_win_over_curves_and_surfaces_within_tolerance() {
        let mut picks = PickTable::default();

        let plane = picks
            .register(Pickable::Plane(PrincipalPlane::Xy), PickPriority::Surface)
            .unwrap();
        let axis = picks
            .register(Pickable::Axis(Axis::X), PickPriority::Curve)
            .unwrap();
        let origin = picks
            .register(Pickable::Origin, PickPriority::Point)
            .unwrap();
        let result = |hits| PickResult {
            cursor: caditor_geometry::Vector2::ZERO,
            hits,
        };

        let best = picks.best_hit(
            &result(vec![hit(plane, 0.0), hit(axis, 1.0), hit(origin, 6.0)]),
            SelectionFilter::Everything,
        );

        assert_eq!(best.map(|(pickable, _)| pickable), Some(Pickable::Origin));

        let best = picks.best_hit(
            &result(vec![hit(plane, 0.0), hit(axis, 6.0)]),
            SelectionFilter::Everything,
        );

        assert_eq!(
            best.map(|(pickable, _)| pickable),
            Some(Pickable::Plane(PrincipalPlane::Xy))
        );

        assert_eq!(
            picks.best_hit(&result(vec![hit(plane, 2.0)]), SelectionFilter::Everything),
            None
        );
        assert_eq!(
            picks.best_hit(
                &result(vec![hit(plane, 0.0), hit(axis, 1.0), hit(origin, 6.0)]),
                SelectionFilter::Faces
            ),
            None
        );
    }

    #[test]
    fn high_contrast_widens_selected_geometry_more_than_hovered_geometry() {
        let mut document = Document::default();
        let mut sketch = Sketch::new(Plane::XY);

        let chosen = sketch.add_line(Point2::ZERO, Point2::new(40.0, 0.0));
        let pointed = sketch.add_line(Point2::new(0.0, 10.0), Point2::new(40.0, 10.0));
        let mut transaction = document.transaction("Add sketch");

        let feature = transaction.add_feature("Lines", FeatureKind::from(sketch));

        document.apply(transaction.finish()).unwrap();

        let entity = |entity| Pickable::SketchEntity { feature, entity };
        let mut selection = Selection::default();

        selection.replace_with(entity(chosen));

        let hovered = [entity(pointed)];
        let highlight = Highlight {
            selection: &selection,
            hovered: &hovered,
            chosen_rows: &[],
            ghosts: &[],
        };

        let high = build_in(
            Contrast::High,
            &document,
            &Evaluation::default(),
            &highlight,
            Some(feature),
        );
        let standard = build_for(&document, &Evaluation::default(), &highlight, Some(feature));

        assert!(line_width(&high, entity(chosen)) > line_width(&high, entity(pointed)));
        assert_eq!(
            line_width(&standard, entity(chosen)),
            line_width(&standard, entity(pointed))
        );
        assert_ne!(
            HIGH_CONTRAST.troubled_edges_dashed,
            STANDARD.troubled_edges_dashed
        );
    }

    #[test]
    fn highlight_prefers_selection_colors() {
        let mut selection = Selection::default();

        selection.replace_with(Pickable::Origin);

        let highlight = Highlight {
            selection: &selection,
            hovered: &[Pickable::Origin],
            chosen_rows: &[],
            ghosts: &[],
        };

        assert_eq!(
            highlight.color(&STANDARD.lines, Pickable::Origin, STANDARD.origin),
            STANDARD.lines.hovered_selected
        );
        assert_eq!(
            highlight.color(&STANDARD.lines, Pickable::Axis(Axis::Z), STANDARD.origin),
            STANDARD.origin
        );
    }

    #[test]
    fn selection_bounds_cover_the_selected_line() {
        let (document, feature, line) = document();
        let selection = Selection::default();

        let built = build_for(
            &document,
            &Evaluation::default(),
            &Highlight {
                selection: &selection,
                hovered: &[],
                chosen_rows: &[],
                ghosts: &[],
            },
            None,
        );
        let bounds = built
            .bounds_with(
                &document,
                &Evaluation::default(),
                [Pickable::SketchEntity {
                    feature,
                    entity: line,
                }],
            )
            .unwrap();

        assert_eq!(bounds.min(), Point3::ZERO);
        assert_eq!(bounds.max(), Point3::new(40.0, 0.0, 0.0));
    }

    #[test]
    fn curves_are_drawn_as_polylines_that_share_one_pick() {
        let mut document = Document::default();
        let mut sketch = Sketch::new(Plane::XY);

        let circle = sketch.add_circle(Point2::new(10.0, 0.0), 30.0);
        let arc = sketch.add_arc(Point2::ZERO, Point2::new(5.0, 0.0), Point2::new(0.0, 5.0));
        let spline =
            sketch.add_spline(&[Point2::ZERO, Point2::new(3.0, 6.0), Point2::new(8.0, 1.0)]);
        let mut transaction = document.transaction("Add sketch");

        let feature = transaction.add_feature("Curves", FeatureKind::from(sketch));

        document.apply(transaction.finish()).unwrap();

        let selection = Selection::default();
        let built = build_for(
            &document,
            &Evaluation::default(),
            &Highlight {
                selection: &selection,
                hovered: &[],
                chosen_rows: &[],
                ghosts: &[],
            },
            None,
        );

        for entity in [circle, arc, spline] {
            let pickable = Pickable::SketchEntity { feature, entity };
            let registered = built
                .picks
                .pickables()
                .filter(|candidate| *candidate == pickable)
                .count();

            assert_eq!(registered, 1);

            let pick = built.picks.id_of(pickable);
            let (_, priority) = pick.and_then(|id| built.picks.resolve(id)).unwrap();

            assert_eq!(priority, PickPriority::Curve);

            let segments = built.scene.lines().filter(|line| line.pick == pick).count();

            assert!(segments > 4, "only {segments} segments");
        }

        assert_eq!(built.everything.max().x, 48.0);
        assert_eq!(built.everything.min().x, -48.0);

        let bounds = built
            .bounds_with(
                &document,
                &Evaluation::default(),
                [Pickable::SketchEntity {
                    feature,
                    entity: circle,
                }],
            )
            .unwrap();

        assert!((bounds.max().x - 40.0).abs() < 1e-9);
        assert!((bounds.min().y + 30.0).abs() < 1e-9);
    }

    fn circles(radii: impl IntoIterator<Item = f64>) -> (Document, FeatureId, Vec<EntityId>) {
        let mut sketch = Sketch::new(Plane::XY);

        let circles = radii
            .into_iter()
            .enumerate()
            .map(|(index, radius)| sketch.add_circle(Point2::new(index as f64 * 5.0, 0.0), radius))
            .collect();
        let mut document = Document::default();

        let mut transaction = document.transaction("Add sketch");

        let feature = transaction.add_feature("Circles", FeatureKind::from(sketch));

        document.apply(transaction.finish()).unwrap();
        (document, feature, circles)
    }

    fn segments_of(built: &BuiltScene, pickable: Pickable) -> usize {
        let pick = built.picks.id_of(pickable);
        built
            .scene
            .lines()
            .filter(|line| line.pick.is_some() && line.pick == pick)
            .count()
    }

    #[test]
    fn the_edited_sketch_shows_control_polygons_until_they_are_hidden() {
        let corners = [
            Point2::new(0.0, 0.0),
            Point2::new(10.0, 8.0),
            Point2::new(20.0, -4.0),
            Point2::new(30.0, 6.0),
        ];
        let mut sketch = Sketch::new(Plane::XY);

        sketch.add_spline(&corners);
        sketch.add_spline_of(&corners, SplineKind::fit(false));

        let mut document = Document::default();

        let mut transaction = document.transaction("Add sketch");

        let feature = transaction.add_feature("Splines", FeatureKind::from(sketch));

        document.apply(transaction.finish()).unwrap();

        let selection = Selection::default();
        let highlight = Highlight {
            selection: &selection,
            hovered: &[],
            chosen_rows: &[],
            ghosts: &[],
        };
        let guides = |hidden: bool| {
            let sources = Sources {
                document: &document,
                evaluation: &Evaluation::default(),
                bodies: &BodyMeshes::default(),
                sketches: &DisplayedSketches::default(),
                style: DisplayStyle::default(),
                aids: ViewAids {
                    control_polygons_hidden: hidden,
                    ..ViewAids::default()
                },
                analyses: &Analyses::default(),
                contrast: Contrast::default(),
                canvas: Canvas::default(),
                draft: None,
                pictures: None,
                isolated: None,
            };
            let context = Context {
                sketch: Some(feature),
                ..Context::default()
            };
            build(
                &sources,
                &highlight,
                context,
                &mut SketchShapes::new(Faceting::within(0.01)),
            )
            .scene
            .lines()
            .filter(|line| line.pick.is_none() && matches!(line.stroke, Stroke::Dashed { .. }))
            .count()
        };

        assert_eq!(guides(false) - guides(true), corners.len() - 1);
    }

    #[test]
    fn sketch_curves_are_faceted_to_the_chord_tolerance_they_are_given() {
        let (document, feature, circles) = circles([1.0, 100.0]);
        let selection = Selection::default();
        let highlight = Highlight {
            selection: &selection,
            hovered: &[],
            chosen_rows: &[],
            ghosts: &[],
        };
        let sources = Sources {
            document: &document,
            evaluation: &Evaluation::default(),
            bodies: &BodyMeshes::default(),
            sketches: &DisplayedSketches::default(),
            style: DisplayStyle::default(),
            aids: ViewAids::default(),
            analyses: &Analyses::default(),
            contrast: Contrast::default(),
            canvas: Canvas::default(),
            draft: None,
            pictures: None,
            isolated: None,
        };

        let built_at = |chord: f64| {
            build(
                &sources,
                &highlight,
                Context::default(),
                &mut SketchShapes::new(Faceting::within(chord)),
            )
        };
        let [small, large] =
            [circles[0], circles[1]].map(|entity| Pickable::SketchEntity { feature, entity });

        let coarse = built_at(1.0);
        let fine = built_at(0.01);

        assert_eq!(segments_of(&coarse, small), 12);
        assert_eq!(
            segments_of(&coarse, large),
            Faceting::within(1.0).arc_segments(100.0, std::f64::consts::TAU)
        );
        assert_eq!(
            segments_of(&fine, large),
            Faceting::within(0.01).arc_segments(100.0, std::f64::consts::TAU)
        );
        assert!(segments_of(&coarse, large) > segments_of(&coarse, small));
        assert!(segments_of(&fine, small) > segments_of(&coarse, small));
        assert!(segments_of(&fine, large) > segments_of(&coarse, large) * 9);
    }

    #[test]
    fn a_kept_count_of_segments_follows_the_sketches_it_was_counted_for() {
        let (document, _, _) = circles(std::iter::repeat_n(50.0, 700));
        let (few, _, _) = circles([50.0]);
        let evaluation = Evaluation::default();
        let bodies = BodyMeshes::default();
        let sketches = DisplayedSketches::default();
        let analyses = Analyses::default();

        let sources = |document| Sources {
            document,
            evaluation: &evaluation,
            bodies: &bodies,
            sketches: &sketches,
            style: DisplayStyle::default(),
            aids: ViewAids::default(),
            analyses: &analyses,
            contrast: Contrast::default(),
            canvas: Canvas::default(),
            draft: None,
            pictures: None,
            isolated: None,
        };
        let wanted = Faceting::within(1e-9);
        let mut shapes = SketchShapes::new(wanted);

        let crowded = shapes.drawn_faceting(&sources(&document), Context::default(), wanted);
        let again = shapes.drawn_faceting(&sources(&document), Context::default(), wanted);
        let alone = shapes.drawn_faceting(&sources(&few), Context::default(), wanted);

        assert!(crowded.chord() > wanted.chord());
        assert_eq!(again, crowded);
        assert_eq!(alone, wanted);
    }

    #[test]
    #[ignore = "a timing benchmark: cargo test --release -p caditor snap_costs -- --ignored --nocapture"]
    fn snap_costs_of_choosing_the_faceting_beside_a_large_sketch() {
        const REPEATS: u32 = 50;

        let (document, _) =
            crate::viewport::timing::sketch_document(crate::viewport::timing::large_sketch());
        let evaluation = Evaluation::default();
        let bodies = BodyMeshes::default();
        let sketches = DisplayedSketches::default();
        let analyses = Analyses::default();

        let sources = Sources {
            document: &document,
            evaluation: &evaluation,
            bodies: &bodies,
            sketches: &sketches,
            style: DisplayStyle::default(),
            aids: ViewAids::default(),
            analyses: &analyses,
            contrast: Contrast::default(),
            canvas: Canvas::default(),
            draft: None,
            pictures: None,
            isolated: None,
        };
        let mut shapes = SketchShapes::new(Faceting::within(0.1));

        let started = std::time::Instant::now();

        for _ in 0..REPEATS {
            shapes.drawn_faceting(&sources, Context::default(), Faceting::within(0.1));
        }
        eprintln!("drawn_faceting: {:?} per call", started.elapsed() / REPEATS);
    }

    #[test]
    fn sketches_needing_more_segments_than_the_budget_are_faceted_more_coarsely() {
        let (document, _, _) = circles(std::iter::repeat_n(50.0, 700));
        let (few, _, _) = circles([50.0]);
        let evaluation = Evaluation::default();
        let bodies = BodyMeshes::default();
        let sketches = DisplayedSketches::default();
        let analyses = Analyses::default();

        let sources = |document| Sources {
            document,
            evaluation: &evaluation,
            bodies: &bodies,
            sketches: &sketches,
            style: DisplayStyle::default(),
            aids: ViewAids::default(),
            analyses: &analyses,
            contrast: Contrast::default(),
            canvas: Canvas::default(),
            draft: None,
            pictures: None,
            isolated: None,
        };
        let wanted = Faceting::within(1e-9);

        let crowded = drawn_faceting(&sources(&document), Context::default(), wanted);
        let alone = drawn_faceting(&sources(&few), Context::default(), wanted);
        let selection = Selection::default();

        let built = build(
            &sources(&document),
            &Highlight {
                selection: &selection,
                hovered: &[],
                chosen_rows: &[],
                ghosts: &[],
            },
            Context::default(),
            &mut SketchShapes::new(crowded),
        );
        let drawn = built
            .scene
            .lines()
            .filter(|line| line.pick.is_some())
            .count();

        assert_eq!(alone, wanted);
        assert!(crowded.chord() > wanted.chord());
        assert!(drawn <= SKETCH_SEGMENT_BUDGET, "{drawn}");
        assert!(drawn > SKETCH_SEGMENT_BUDGET / 4, "{drawn}");
    }
}
