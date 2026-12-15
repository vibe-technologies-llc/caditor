use std::{borrow::Cow, num::NonZeroU32, sync::Arc};

use caditor_geometry::{Plane, Point3, Vector3};
use glam::DVec2;

use crate::{
    batch_reach::KeptBatchBounds, environment::Environment, lighting::Lighting, mesh::MeshInstance,
    pictures::ScenePicture, runs::PolylineRun, silhouette::Silhouette,
};

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub struct PickId(NonZeroU32);

impl PickId {
    pub fn from_index(index: usize) -> Option<Self> {
        let raw = u32::try_from(index).ok()?.checked_add(1)?;
        NonZeroU32::new(raw).map(Self)
    }

    pub fn from_raw(raw: u32) -> Option<Self> {
        NonZeroU32::new(raw).map(Self)
    }

    pub fn index(self) -> usize {
        (self.0.get() - 1) as usize
    }

    pub(crate) fn raw(pick: Option<Self>) -> u32 {
        pick.map_or(0, |id| id.0.get())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub red: f32,
    pub green: f32,
    pub blue: f32,
    pub alpha: f32,
}

impl Color {
    pub const fn from_rgba8(red: u8, green: u8, blue: u8, alpha: u8) -> Self {
        Self {
            red: red as f32 / 255.0,
            green: green as f32 / 255.0,
            blue: blue as f32 / 255.0,
            alpha: alpha as f32 / 255.0,
        }
    }

    pub const fn from_rgb8(red: u8, green: u8, blue: u8) -> Self {
        Self::from_rgba8(red, green, blue, 255)
    }

    #[must_use]
    pub const fn with_alpha(self, alpha: f32) -> Self {
        Self { alpha, ..self }
    }

    pub(crate) fn to_array(self) -> [f32; 4] {
        [self.red, self.green, self.blue, self.alpha]
    }
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub enum Layer {
    Reference,
    Model,
    Front,
}

impl Layer {
    pub(crate) fn draws_in_front(self) -> bool {
        self == Self::Front
    }

    pub fn is_sectioned(self) -> bool {
        self == Self::Model
    }

    pub(crate) fn flags(self) -> u32 {
        u32::from(self.draws_in_front()) | if self.is_sectioned() { SECTIONED } else { 0 }
    }
}

const SECTIONED: u32 = 2;
const SOLID_WHERE_SEEN: u32 = 8;
pub const MAX_SECTION_PLANES: usize = 6;
const SECTION_SLACK_PER_DISTANCE: f64 = 1e-5;

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
pub enum CutFace {
    #[default]
    Hatched,
    Filled,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SectionPlane {
    pub plane: Plane,
    pub cut_face: CutFace,
}

impl SectionPlane {
    pub fn cuts_away(&self, point: Point3, slack: f64) -> bool {
        self.plane.signed_distance(point) > slack
    }
}

pub fn section_slack(view_distance: f64) -> f64 {
    view_distance.abs() * SECTION_SLACK_PER_DISTANCE
}

pub fn is_cut_away(section: &[SectionPlane], point: Point3, slack: f64) -> bool {
    section
        .iter()
        .take(MAX_SECTION_PLANES)
        .any(|plane| plane.cuts_away(point, slack))
}

pub fn kept_span(
    section: &[SectionPlane],
    from: Point3,
    to: Point3,
    slack: f64,
) -> Option<(f64, f64)> {
    let mut span = (0.0_f64, 1.0_f64);

    for plane in section.iter().take(MAX_SECTION_PLANES) {
        let start = plane.plane.signed_distance(from) - slack;
        let end = plane.plane.signed_distance(to) - slack;
        match (start <= 0.0, end <= 0.0) {
            (true, true) => {}
            (false, false) => return None,
            (true, false) => span.1 = span.1.min(start / (start - end)),
            (false, true) => span.0 = span.0.max(start / (start - end)),
        }
    }
    (span.0 <= span.1).then_some(span)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub start: Point3,
    pub end: Point3,
    pub color: Color,
    pub width: f32,
    pub layer: Layer,
    pub pick: Option<PickId>,
    pub stroke: Stroke,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stroke {
    Solid,
    Dashed { along: f32 },
    DashedWhereHidden { along: f32, seen_dashed: bool },
}

impl Stroke {
    pub(crate) fn along(self) -> f32 {
        match self {
            Self::Solid => SOLID,
            Self::Dashed { along } | Self::DashedWhereHidden { along, .. } => along.max(0.0),
        }
    }

    pub fn dashes_where_hidden(self) -> bool {
        matches!(self, Self::DashedWhereHidden { .. })
    }

    pub fn is_dashed_where_seen(self) -> bool {
        matches!(
            self,
            Self::Dashed { .. }
                | Self::DashedWhereHidden {
                    seen_dashed: true,
                    ..
                }
        )
    }

    pub(crate) fn flags(self) -> u32 {
        match self {
            Self::DashedWhereHidden {
                seen_dashed: false, ..
            } => SOLID_WHERE_SEEN,
            Self::Solid | Self::Dashed { .. } | Self::DashedWhereHidden { .. } => 0,
        }
    }
}

const SOLID: f32 = -1.0;

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub enum StrokeKind {
    Solid,
    Dashed,
    DashedWhereHidden { seen_dashed: bool },
}

impl StrokeKind {
    pub fn of(stroke: Stroke) -> Self {
        match stroke {
            Stroke::Solid => Self::Solid,
            Stroke::Dashed { .. } => Self::Dashed,

            Stroke::DashedWhereHidden { seen_dashed, .. } => {
                Self::DashedWhereHidden { seen_dashed }
            }
        }
    }

    pub fn at(self, along: f32) -> Stroke {
        match self {
            Self::Solid => Stroke::Solid,
            Self::Dashed => Stroke::Dashed { along },

            Self::DashedWhereHidden { seen_dashed } => {
                Stroke::DashedWhereHidden { along, seen_dashed }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Marker {
    pub position: Point3,
    pub color: Color,
    pub diameter: f32,
    pub layer: Layer,
    pub pick: Option<PickId>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fill {
    pub triangles: Vec<[Point3; 3]>,
    pub color: Color,
    pub layer: Layer,
    pub pick: Option<PickId>,
}

impl Fill {
    pub fn convex(outline: &[Point3], color: Color, layer: Layer, pick: Option<PickId>) -> Self {
        let first = outline.first().copied();
        let triangles = outline
            .windows(2)
            .skip(1)
            .filter_map(|pair| Some([first?, *pair.first()?, *pair.get(1)?]))
            .collect();
        Self {
            triangles,
            color,
            layer,
            pick,
        }
    }

    pub(crate) fn centroid(&self) -> Option<Point3> {
        let count = self.triangles.len() * 3;
        (count > 0).then(|| {
            self.triangles
                .iter()
                .flatten()
                .fold(Point3::ZERO, |sum, corner| sum + *corner)
                / count as f64
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    pub plane: Plane,
    pub color: Color,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Batch {
    pub lines: Vec<Line>,
    pub runs: Vec<PolylineRun>,
    pub markers: Vec<Marker>,
    pub fills: Vec<Fill>,
    pub lit_by_pick: bool,
}

impl Batch {
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
            && self.runs.iter().all(|run| run.polylines.is_empty())
            && self.markers.is_empty()
            && self.fills.is_empty()
    }

    pub fn shrink_to_fit(&mut self) {
        self.lines.shrink_to_fit();
        self.runs.shrink_to_fit();

        for run in &mut self.runs {
            run.polylines.shrink_to_fit();
        }

        self.markers.shrink_to_fit();
        self.fills.shrink_to_fit();
    }

    pub fn all_lines(&self) -> impl Iterator<Item = Line> + '_ {
        self.lines
            .iter()
            .cloned()
            .chain(self.runs.iter().flat_map(PolylineRun::lines))
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
            + self
                .runs
                .iter()
                .map(PolylineRun::segment_count)
                .sum::<usize>()
    }

    pub fn lit_lines<'a>(&'a self, lit: &'a LitPicks) -> impl Iterator<Item = Line> + 'a {
        self.all_lines().map(move |line| match self.lit_by_pick {
            true => lit.line(line),
            false => line,
        })
    }

    pub fn lit_markers<'a>(&'a self, lit: &'a LitPicks) -> impl Iterator<Item = Marker> + 'a {
        self.markers
            .iter()
            .map(move |marker| match self.lit_by_pick {
                true => lit.marker(marker.clone()),
                false => marker.clone(),
            })
    }

    pub fn lit_fills<'a>(&'a self, lit: &'a LitPicks) -> impl Iterator<Item = Cow<'a, Fill>> + 'a {
        self.fills.iter().map(move |fill| match self.lit_by_pick {
            true => lit.fill(fill),
            false => Cow::Borrowed(fill),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LitPick {
    pub pick: PickId,
    pub color: Color,
    pub widening: f32,
}

#[derive(Clone, Debug, Default)]
pub struct LitPicks(Arc<[LitPick]>);

impl LitPicks {
    pub fn new(mut picks: Vec<LitPick>) -> Self {
        picks.sort_by_key(|lit| lit.pick);
        picks.dedup_by_key(|lit| lit.pick);
        Self(picks.into())
    }

    pub fn as_slice(&self) -> &[LitPick] {
        &self.0
    }

    pub fn of(&self, pick: Option<PickId>) -> Option<&LitPick> {
        let pick = pick?;
        let at = self.0.binary_search_by_key(&pick, |lit| lit.pick).ok()?;
        self.0.get(at)
    }

    pub(crate) fn within(&self, first: PickId, last: PickId) -> &[LitPick] {
        let from = self.0.partition_point(|lit| lit.pick < first);
        let to = self.0.partition_point(|lit| lit.pick <= last);
        self.0.get(from..to.max(from)).unwrap_or_default()
    }

    pub(crate) fn widest(&self) -> f32 {
        widest(&self.0)
    }

    pub(crate) fn is(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub fn line(&self, line: Line) -> Line {
        match self.of(line.pick).filter(|_| line.color.alpha > 0.0) {
            Some(lit) => lit.line(line),
            None => line,
        }
    }

    pub fn marker(&self, marker: Marker) -> Marker {
        match self.of(marker.pick).filter(|_| marker.color.alpha > 0.0) {
            Some(lit) => lit.marker(marker),
            None => marker,
        }
    }

    pub fn fill<'a>(&self, fill: &'a Fill) -> Cow<'a, Fill> {
        match self.of(fill.pick) {
            Some(lit) => Cow::Owned(Fill {
                color: lit.color,
                ..fill.clone()
            }),
            None => Cow::Borrowed(fill),
        }
    }
}

impl LitPick {
    pub(crate) fn line(&self, line: Line) -> Line {
        Line {
            color: self.color,
            width: line.width + self.widening,
            ..line
        }
    }

    pub(crate) fn marker(&self, marker: Marker) -> Marker {
        Marker {
            color: self.color,
            diameter: marker.diameter + self.widening,
            ..marker
        }
    }
}

impl PartialEq for LitPicks {
    fn eq(&self, other: &Self) -> bool {
        self.is(other) || self.0 == other.0
    }
}

pub(crate) fn widest(lit: &[LitPick]) -> f32 {
    lit.iter().map(|lit| lit.widening).fold(0.0_f32, f32::max)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Backdrop {
    pub environment: Arc<Environment>,
    pub turn: f32,
    pub stops: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    pub meshes: Vec<MeshInstance>,
    pub translucent_meshes: Vec<MeshInstance>,
    pub overlay_meshes: Vec<MeshInstance>,
    pub flat_meshes: Vec<MeshInstance>,
    pub reflective_meshes: Vec<MeshInstance>,
    pub silhouettes: Vec<Silhouette>,
    pub reflection: Reflection,
    pub lighting: Option<Lighting>,
    pub backdrop: Option<Backdrop>,
    pub section: Vec<SectionPlane>,
    pub batches: Vec<Arc<Batch>>,
    pub lit: LitPicks,
    pub grid: Option<Grid>,
    pub pictures: Vec<ScenePicture>,
    pub batch_bounds: KeptBatchBounds,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Reflection {
    #[default]
    Chrome,
    Zebra {
        along: Vector3,
        stripes: u32,
    },
}

impl Reflection {
    pub(crate) fn uniform(self) -> [[f32; 4]; 2] {
        match self {
            Self::Chrome => [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0]],

            Self::Zebra { along, stripes } => {
                let (first, second) = along.normalize_or(Vector3::Z).any_orthonormal_pair();
                let first = first.as_vec3();
                let second = second.as_vec3();
                [
                    [first.x, first.y, first.z, stripes as f32],
                    [second.x, second.y, second.z, 1.0],
                ]
            }
        }
    }
}

impl Scene {
    pub fn lines(&self) -> impl Iterator<Item = Line> + '_ {
        self.batches
            .iter()
            .flat_map(|batch| batch.lit_lines(&self.lit))
    }

    pub fn markers(&self) -> impl Iterator<Item = Marker> + '_ {
        self.batches
            .iter()
            .flat_map(|batch| batch.lit_markers(&self.lit))
    }

    pub fn fills(&self) -> impl Iterator<Item = Cow<'_, Fill>> {
        self.batches
            .iter()
            .flat_map(|batch| batch.lit_fills(&self.lit))
    }
}

impl From<Batch> for Scene {
    fn from(batch: Batch) -> Self {
        Self {
            batches: vec![Arc::new(batch)],
            ..Self::default()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PickHit {
    pub id: PickId,
    pub offset_points: f32,
    pub position: Point3,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PickResult {
    pub cursor: DVec2,
    pub hits: Vec<PickHit>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewportRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn convex_outlines_fan_into_triangles() {
        let square = [
            Point3::ZERO,
            Point3::X,
            Point3::new(1.0, 1.0, 0.0),
            Point3::Y,
        ];
        let color = Color::from_rgb8(0, 0, 0);

        let fill = Fill::convex(&square, color, Layer::Reference, None);

        assert_eq!(
            fill.triangles,
            vec![
                [Point3::ZERO, Point3::X, Point3::new(1.0, 1.0, 0.0)],
                [Point3::ZERO, Point3::new(1.0, 1.0, 0.0), Point3::Y],
            ]
        );
        assert_eq!(fill.centroid().map(|centroid| centroid.z), Some(0.0));
        assert!(
            Fill::convex(&square[..2], color, Layer::Reference, None)
                .triangles
                .is_empty()
        );
    }

    #[test]
    fn pick_ids_round_trip_and_never_encode_zero() {
        let id = PickId::from_index(0).unwrap();

        assert_eq!(PickId::raw(Some(id)), 1);
        assert_eq!(id.index(), 0);
        assert_eq!(PickId::raw(None), 0);
        assert_eq!(PickId::from_raw(0), None);
        assert_eq!(PickId::from_raw(42).map(PickId::index), Some(41));
        assert_eq!(PickId::from_index(u32::MAX as usize), None);
    }
}
