mod apart;
mod assemble;
#[cfg(test)]
mod carry_tests;
mod faces;
mod heal;
mod imprint;
mod interference;
#[cfg(test)]
mod interference_tests;
mod select;
mod snap;
mod split_faces;
#[cfg(test)]
mod split_faces_tests;
#[cfg(test)]
mod tests;
mod trace;
mod unreached;
mod untangle;

use std::{
    collections::{BTreeMap, BTreeSet},
    f64::consts::TAU,
};

use caditor_geometry::{Aabb, Aabb2, Point2, Point3};
use thiserror::Error;

pub use self::{
    interference::{Interference, interference},
    split_faces::{FaceSplitError, split_faces},
};
use crate::{
    box_tree::BoxTree,
    build::plan::PlanError,
    interrupt::{self, Interrupted},
    intersect::{IntersectionError, patch_bounds},
    naming::EdgeName,
    surface::Surface,
    tolerance::{LINEAR_RESOLUTION, PCURVE_TOLERANCE},
    topology::{BuildError, EdgeId, Face, FaceId, PcurveError, Solid, SolidClassifier},
};

const TOLERANCE: f64 = LINEAR_RESOLUTION;
const MAX_WIDENING: f64 = 0.05;
const AXIS_ROOM_TAKEN: f64 = 0.5;

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub enum BooleanOperation {
    Union,
    Difference,
    Intersection,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BooleanSite {
    pub first: Vec<FaceId>,
    pub second: Vec<FaceId>,
    pub point: Option<Point3>,
}

impl BooleanSite {
    pub fn is_empty(&self) -> bool {
        self.first.is_empty() && self.second.is_empty() && self.point.is_none()
    }

    fn has_faces(&self) -> bool {
        !self.first.is_empty() || !self.second.is_empty()
    }

    fn add_face(&mut self, key: FaceKey) {
        let faces = match key.operand {
            Operand::First => &mut self.first,
            Operand::Second => &mut self.second,
        };
        if !faces.contains(&key.face) {
            faces.push(key.face);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Error)]
pub enum BooleanError {
    #[error("nothing is left of the solids")]
    Empty,
    #[error("the solids could not be intersected: {error}")]
    Intersection {
        error: IntersectionError,
        site: Box<BooleanSite>,
    },
    #[error("a face could not be divided where the solids meet")]
    Split(Box<BooleanSite>),
    #[error("the solids touch where it cannot be told which side is inside")]
    Ambiguous(Box<BooleanSite>),
    #[error("the faces of the result do not join up into closed shells")]
    Open(Box<BooleanSite>),
    #[error("the result would have solids that meet only along an edge")]
    NonManifold(Box<BooleanSite>),
    #[error("the result is not a valid solid: {0}")]
    Invalid(BuildError),
    #[error(transparent)]
    Cancelled(#[from] Interrupted),
}

impl From<IntersectionError> for BooleanError {
    fn from(error: IntersectionError) -> Self {
        match error {
            IntersectionError::Cancelled(interrupted) => Self::Cancelled(interrupted),
            IntersectionError::Unrefined { point, .. } => Self::Intersection {
                error,
                site: Box::new(BooleanSite {
                    point: Some(point),
                    ..BooleanSite::default()
                }),
            },
            error => Self::Intersection {
                error,
                site: Box::default(),
            },
        }
    }
}

impl From<BuildError> for BooleanError {
    fn from(error: BuildError) -> Self {
        match error.interrupted() {
            Some(interrupted) => Self::Cancelled(interrupted),
            None => Self::Invalid(error),
        }
    }
}

impl BooleanError {
    pub fn site(&self) -> Option<&BooleanSite> {
        match self {
            Self::Intersection { site, .. }
            | Self::Split(site)
            | Self::Ambiguous(site)
            | Self::Open(site)
            | Self::NonManifold(site) => Some(&**site),
            Self::Empty | Self::Invalid(_) | Self::Cancelled(_) => None,
        }
    }

    fn site_mut(&mut self) -> Option<&mut BooleanSite> {
        match self {
            Self::Intersection { site, .. }
            | Self::Split(site)
            | Self::Ambiguous(site)
            | Self::Open(site)
            | Self::NonManifold(site) => Some(&mut **site),
            Self::Empty | Self::Invalid(_) | Self::Cancelled(_) => None,
        }
    }

    fn split() -> Self {
        Self::Split(Box::default())
    }

    fn unfitted(error: PcurveError) -> Self {
        match error {
            PcurveError::Cancelled(interrupted) => Self::Cancelled(interrupted),
            _ => Self::split(),
        }
    }

    fn or_faces(mut self, keys: impl IntoIterator<Item = FaceKey>) -> Self {
        if let Some(site) = self.site_mut()
            && !site.has_faces()
        {
            for key in keys {
                site.add_face(key);
            }
        }
        self
    }

    fn or_point(mut self, point: impl FnOnce() -> Option<Point3>) -> Self {
        if let Some(site) = self.site_mut()
            && site.point.is_none()
        {
            site.point = point();
        }
        self
    }
}

impl From<PlanError> for BooleanError {
    fn from(error: PlanError) -> Self {
        match error {
            PlanError::Unassembled => Self::Open(Box::default()),
            PlanError::Build(error) | PlanError::Labelled { error, .. } => error.into(),
        }
    }
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
enum Operand {
    First,
    Second,
}

impl Operand {
    const BOTH: [Self; 2] = [Self::First, Self::Second];

    fn other(self) -> Self {
        match self {
            Self::First => Self::Second,
            Self::Second => Self::First,
        }
    }
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
struct FaceKey {
    operand: Operand,
    face: FaceId,
}

#[derive(Clone, Copy, Debug)]
struct FaceBounds {
    id: FaceId,
    uv: Aabb2,
    bounds: Aabb,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OverlapCuts {
    AtMiddle,
    WhereverInside,
}

struct Input<'a> {
    first: &'a Solid,
    second: &'a Solid,
    carrying: bool,
    overlap_cuts: OverlapCuts,
    imprinted: Option<BTreeSet<FaceId>>,
    classifiers: [SolidClassifier<'a>; 2],
    faces: [Vec<FaceBounds>; 2],
    trees: [BoxTree; 2],
    positions: [Vec<Option<usize>>; 2],
}

fn bounds_positions(faces: &[FaceBounds]) -> Vec<Option<usize>> {
    let size = faces
        .iter()
        .map(|face| face.id.index() + 1)
        .max()
        .unwrap_or(0);
    let mut positions = vec![None; size];

    for (position, face) in faces.iter().enumerate() {
        if let Some(slot) = positions.get_mut(face.id.index()) {
            *slot = Some(position);
        }
    }
    positions
}

fn widened(surface: &Surface, uv: Aabb2) -> Aabb2 {
    let corners = [
        uv.min(),
        uv.max(),
        Point2::new(uv.min().x, uv.max().y),
        Point2::new(uv.max().x, uv.min().y),
        uv.center(),
    ];
    let speeds: Vec<(f64, f64)> = corners
        .iter()
        .map(|corner| surface.evaluate(corner.x, corner.y))
        .map(|derivatives| (derivatives.du.length(), derivatives.dv.length()))
        .collect();
    let margin = |speed: fn(&(f64, f64)) -> f64, span: f64| {
        let slowest = speeds
            .iter()
            .map(speed)
            .filter(|value| value.is_finite() && *value > 0.0)
            .fold(f64::INFINITY, f64::min);
        if slowest.is_finite() {
            (PCURVE_TOLERANCE / slowest).min(MAX_WIDENING * span)
        } else {
            0.0
        }
    };
    let size = uv.size();

    let (along_u, along_v) = (
        margin(|speed| speed.0, size.x),
        margin(|speed| speed.1, size.y),
    );
    let [below, above] = room_off_axis(surface, uv);

    let low = Point2::new(
        surface.u_period().map_or_else(
            || surface.u_domain().clamp(uv.min().x - along_u),
            |_| uv.min().x - along_u,
        ),
        surface.v_period().map_or_else(
            || surface.v_domain().clamp(uv.min().y - along_v),
            |_| uv.min().y - clear_of_axis(along_v, below),
        ),
    );
    let high = Point2::new(
        surface.u_period().map_or_else(
            || surface.u_domain().clamp(uv.max().x + along_u),
            |_| uv.max().x + along_u,
        ),
        surface.v_period().map_or_else(
            || surface.v_domain().clamp(uv.max().y + along_v),
            |_| uv.max().y + clear_of_axis(along_v, above),
        ),
    );
    Aabb2::from_points([low, high]).unwrap_or(uv)
}

fn room_off_axis(surface: &Surface, uv: Aabb2) -> [f64; 2] {
    let Some(rows) = (match surface {
        Surface::Torus(torus) => torus.rows_on_axis(),
        _ => None,
    }) else {
        return [f64::INFINITY; 2];
    };
    let room = |from: f64, outward: f64| {
        rows.iter()
            .map(|row| (outward * (row - from)).rem_euclid(TAU))
            .fold(f64::INFINITY, f64::min)
    };
    [room(uv.min().y, -1.0), room(uv.max().y, 1.0)]
}

fn clear_of_axis(margin: f64, room: f64) -> f64 {
    if margin <= AXIS_ROOM_TAKEN * room {
        margin
    } else {
        0.0
    }
}

fn uv_box(solid: &Solid, face: &Face) -> Option<Aabb2> {
    let uv = Aabb2::from_points(
        face.loops()
            .iter()
            .filter_map(|loop_id| solid.face_loop(*loop_id))
            .flat_map(|face_loop| face_loop.coedges().iter())
            .filter_map(|coedge| solid.coedge(*coedge))
            .flat_map(|coedge| coedge.pcurve().samples().iter().map(|sample| sample.uv)),
    )?;
    Some(widened(face.surface(), uv))
}

fn face_box(solid: &Solid, id: FaceId) -> Option<Aabb> {
    let face = solid.face(id)?;
    let uv = uv_box(solid, face)?;
    Some(patch_bounds(face.surface(), uv).expanded(TOLERANCE))
}

fn face_bounds(solid: &Solid) -> Vec<FaceBounds> {
    solid
        .faces()
        .filter_map(|(id, face)| {
            let uv = uv_box(solid, face)?;
            Some(FaceBounds {
                id,
                uv,
                bounds: patch_bounds(face.surface(), uv).expanded(TOLERANCE),
            })
        })
        .collect()
}

impl<'a> Input<'a> {
    fn new(first: &'a Solid, second: &'a Solid) -> Self {
        Self::with_carrying(first, second, true)
    }

    fn with_carrying(first: &'a Solid, second: &'a Solid, carrying: bool) -> Self {
        let (first_faces, second_faces) = (face_bounds(first), face_bounds(second));
        Self {
            first,
            second,
            carrying,
            overlap_cuts: OverlapCuts::AtMiddle,
            imprinted: None,
            classifiers: [first.classifier(), second.classifier()],
            positions: [
                bounds_positions(&first_faces),
                bounds_positions(&second_faces),
            ],
            trees: [
                BoxTree::new(first_faces.iter().map(|face| face.bounds)),
                BoxTree::new(second_faces.iter().map(|face| face.bounds)),
            ],
            faces: [first_faces, second_faces],
        }
    }

    fn imprinting(first: &'a Solid, second: &'a Solid, faces: BTreeSet<FaceId>) -> Self {
        Self {
            imprinted: Some(faces),
            ..Self::new(first, second)
        }
    }

    fn imprints_on(&self, key: FaceKey) -> bool {
        match (&self.imprinted, key.operand) {
            (Some(faces), Operand::First) => faces.contains(&key.face),
            (Some(_), Operand::Second) => false,
            (None, _) => true,
        }
    }

    fn splits_edge(&self, operand: Operand, edge: EdgeId) -> bool {
        if self.imprinted.is_none() || operand == Operand::Second {
            return true;
        }

        let solid = self.solid(operand);
        solid
            .edge(edge)
            .into_iter()
            .flat_map(|edge| edge.coedges().iter())
            .filter_map(|coedge| solid.coedge_face(*coedge))
            .any(|face| self.imprints_on(FaceKey { operand, face }))
    }

    fn traces(&self, operand: Operand) -> bool {
        self.imprinted.is_none() || operand == Operand::First
    }

    fn solid(&self, operand: Operand) -> &'a Solid {
        match operand {
            Operand::First => self.first,
            Operand::Second => self.second,
        }
    }

    fn classifier(&self, operand: Operand) -> &SolidClassifier<'a> {
        let [first, second] = &self.classifiers;
        match operand {
            Operand::First => first,
            Operand::Second => second,
        }
    }

    fn faces(&self, operand: Operand) -> &[FaceBounds] {
        let [first, second] = &self.faces;
        match operand {
            Operand::First => first,
            Operand::Second => second,
        }
    }

    fn faces_near(&self, operand: Operand, bounds: &Aabb) -> impl Iterator<Item = &FaceBounds> {
        let [first, second] = &self.trees;

        let tree = match operand {
            Operand::First => first,
            Operand::Second => second,
        };
        let faces = self.faces(operand);
        tree.overlapping(bounds, TOLERANCE)
            .into_iter()
            .filter_map(|index| faces.get(index))
    }

    fn face(&self, key: FaceKey) -> Option<&'a Face> {
        self.solid(key.operand).face(key.face)
    }

    fn bounds(&self, key: FaceKey) -> Option<&FaceBounds> {
        let [first, second] = &self.positions;

        let positions = match key.operand {
            Operand::First => first,
            Operand::Second => second,
        };
        let position = (*positions.get(key.face.index())?)?;
        self.faces(key.operand).get(position)
    }
}

pub fn boolean(
    first: &Solid,
    second: &Solid,
    operation: BooleanOperation,
) -> Result<Solid, BooleanError> {
    combine(first, second, operation).or_else(|error| {
        interrupt::check()?;
        Err(error)
    })
}

fn combine(
    first: &Solid,
    second: &Solid,
    operation: BooleanOperation,
) -> Result<Solid, BooleanError> {
    interrupt::check()?;
    if let Some(result) = apart::combine_apart(first, second, operation) {
        return result;
    }
    if let Some(result) = unreached::combine_reached(first, second, operation) {
        return result;
    }
    combine_planned(first, second, operation).map(|planned| planned.solid)
}

struct Planned {
    solid: Solid,
    names: BTreeSet<EdgeName>,
}

fn combine_planned(
    first: &Solid,
    second: &Solid,
    operation: BooleanOperation,
) -> Result<Planned, BooleanError> {
    let mut plain = Input::new(first, second);

    let snapped_solid = snap::snapped(&plain);
    let mut snapped = snapped_solid.as_ref().map(|solid| Input::new(first, solid));
    let attempt = |input: &mut Input, cuts: OverlapCuts| {
        input.overlap_cuts = cuts;
        settled(run(input, operation))
    };

    if let Some(done) = snapped
        .as_mut()
        .and_then(|input| attempt(input, OverlapCuts::AtMiddle).ok())
    {
        return done;
    }

    let reported = match attempt(&mut plain, OverlapCuts::AtMiddle) {
        Ok(done) => return done,
        Err(error) => error,
    };

    if let Some(done) = snapped
        .as_mut()
        .and_then(|input| attempt(input, OverlapCuts::WhereverInside).ok())
    {
        return done;
    }
    attempt(&mut plain, OverlapCuts::WhereverInside).unwrap_or(Err(reported))
}

fn settled<T>(result: Result<T, BooleanError>) -> Result<Result<T, BooleanError>, BooleanError> {
    match result {
        Ok(_) | Err(BooleanError::Empty | BooleanError::Cancelled(_)) => Ok(result),
        Err(error) => Err(error),
    }
}

fn run(input: &Input, operation: BooleanOperation) -> Result<Planned, BooleanError> {
    let mut arrangement = imprint::imprint(input)?;

    interrupt::check()?;

    let split = faces::split(input, &arrangement)?;

    interrupt::check()?;

    let kept = select::select(input, &arrangement, split, operation)?;

    if kept.is_empty() {
        return Err(BooleanError::Empty);
    }
    interrupt::check()?;

    let healed = heal::heal(&mut arrangement, kept)?;

    interrupt::check()?;
    assemble::assemble_planned(input, &arrangement, healed, &BTreeMap::new())
}
