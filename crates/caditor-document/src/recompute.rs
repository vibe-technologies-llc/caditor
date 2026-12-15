use std::{
    any::Any,
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    panic::{self, AssertUnwindSafe},
    sync::{
        Arc, OnceLock,
        mpsc::{self, TryRecvError},
    },
    time::{Duration, Instant},
};

use caditor_expression::{Dimension, EvalError, ParameterId, Quantity};
use caditor_geometry::Point3;
use caditor_kernel::{
    CutProfile, EdgeId, EdgeReference, FaceId, FaceReference, Interrupt, MeshQuality, Profile,
    ProfileError, Solid, interruptible,
};
use caditor_sketch::{
    ConstraintId, DimensionError, EntityId, PointBeyond, Sketch, SketchError, SketchSolution,
    SolveMemo, Solved, TextError,
};

use crate::{
    attachment::{self, SketchAttachment},
    blend,
    body_appearance::BodyAppearance,
    body_cuts::BodyCuts,
    body_pieces::PieceKey,
    coil, combine,
    datum::{self, DatumResult},
    delete_face,
    document::{Document, Feature, FeatureId, FeatureKind},
    draft, emboss,
    failure::{Cause, Expected, SketchCause, Upstream},
    healing::{self, Healing},
    helix::{self, HelixResult},
    history::ResultHistory,
    hole, import,
    landing::repeated_landers,
    loft,
    lookahead::Lookahead,
    mate,
    measurement::{self, Measured, Measurement, MeasurementResult},
    mirror::{self, Mirror},
    move_face,
    movement::{self, Move},
    offset_face,
    pattern::{self, Pattern},
    pieces::Resolution,
    pipe,
    pool::{Claim, Job, Landed, LastMeshes, Pool, Threads, Work, available_workers},
    presenting::{Glimpse, MESHES_REPORTED_EVERY, Presentation, SettledBody},
    primitive,
    projected_pieces::ProjectedPieces,
    projection,
    reference_image::{self, PlacedImage},
    removal, replace_face, rib, scaling, shell,
    solid::{self, SketchRegion, SolidFeature, SolidResult, body_part, body_parts},
    split, split_face,
    thread::{self, ThreadResult},
    values::ParameterValues,
};

#[derive(Clone)]
pub struct CancelToken(Arc<dyn Fn() -> bool + Send + Sync>);

impl CancelToken {
    pub fn new(is_cancelled: impl Fn() -> bool + Send + Sync + 'static) -> Self {
        Self(Arc::new(is_cancelled))
    }

    pub fn never() -> Self {
        Self::new(|| false)
    }

    pub fn is_cancelled(&self) -> bool {
        (self.0)()
    }

    pub fn interrupt(&self) -> Interrupt {
        Arc::clone(&self.0)
    }
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum FixTarget {
    Parameter(ParameterId),
    Dimension {
        feature: FeatureId,
        constraint: ConstraintId,
    },
    Feature(FeatureId),
    Constraint {
        feature: FeatureId,
        constraint: ConstraintId,
    },
    Unsuppress(FeatureId),
}

#[derive(Clone, Debug, PartialEq)]
pub enum FailingPick {
    Edge(EdgeReference),
    Face(FaceReference),
}

impl FailingPick {
    pub(crate) fn edge(
        references: &[EdgeReference],
        resolutions: &[Resolution<EdgeId>],
        edge: EdgeId,
    ) -> Option<Self> {
        references
            .iter()
            .zip(resolutions)
            .find(|(_, resolution)| resolution.holds(&edge))
            .map(|(reference, _)| Self::Edge(*reference))
    }

    pub(crate) fn face<'a>(
        references: impl IntoIterator<Item = &'a FaceReference>,
        resolutions: &[Resolution<FaceId>],
        face: FaceId,
    ) -> Option<Self> {
        references
            .into_iter()
            .zip(resolutions)
            .find(|(_, resolution)| resolution.holds(&face))
            .map(|(reference, _)| Self::Face(reference.clone()))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FeatureError {
    pub(crate) cause: Box<Cause>,
    pub fix: Option<FixTarget>,
    pub constraints: Vec<ConstraintId>,
    pub place: Option<Point3>,
    pub pick: Option<Box<FailingPick>>,
    pub pieces: Option<Box<ProjectedPieces>>,
}

impl FeatureError {
    pub(crate) fn new(cause: impl Into<Cause>) -> Self {
        Self {
            cause: Box::new(cause.into()),
            fix: None,
            constraints: Vec::new(),
            place: None,
            pick: None,
            pieces: None,
        }
    }

    pub(crate) fn offering(mut self, pieces: Option<ProjectedPieces>) -> Self {
        self.pieces = pieces.map(Box::new);
        self
    }

    pub(crate) fn fixing(mut self, fix: FixTarget) -> Self {
        self.fix = Some(fix);
        self
    }

    pub(crate) fn constraining(mut self, constraints: Vec<ConstraintId>) -> Self {
        self.constraints = constraints;
        self
    }

    pub fn reason(&self) -> String {
        self.cause.reason()
    }

    pub fn remedy(&self) -> String {
        self.cause.remedy()
    }
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub enum MissingInput {
    Axis,
    Path,
    Profiles,
    Regions { sketch: FeatureId },
    RegionsToEmboss { sketch: FeatureId },
    Edges { body: FeatureId },
    FacesToMove { body: FeatureId },
    FacesToDraft { body: FeatureId },
    FacesToReplace { body: FeatureId },
    TargetPlane { body: FeatureId },
    FacesToDelete { body: FeatureId },
    FacesToEmboss { body: FeatureId },
    SketchToEmboss { body: FeatureId },
    FacesToSplit { body: FeatureId },
    SplitAlong { body: FeatureId },
}

impl MissingInput {
    pub fn waiting_words(self) -> &'static str {
        match self {
            Self::Axis => "Waiting for an axis",
            Self::Path => "Waiting for a path",
            Self::Profiles => "Waiting for profiles",
            Self::Regions { .. } | Self::RegionsToEmboss { .. } => "Waiting for regions",
            Self::Edges { .. } => "Waiting for edges",
            Self::FacesToMove { .. }
            | Self::FacesToDraft { .. }
            | Self::FacesToReplace { .. }
            | Self::FacesToDelete { .. }
            | Self::FacesToEmboss { .. }
            | Self::FacesToSplit { .. } => "Waiting for faces",
            Self::TargetPlane { .. } => "Waiting for a target",
            Self::SplitAlong { .. } => "Waiting for a plane, curve or body",
            Self::SketchToEmboss { .. } => "Waiting for a sketch",
        }
    }

    pub fn prompt(self, document: &Document) -> String {
        let name = |feature: FeatureId| {
            document.feature(feature).map_or_else(
                || "the missing feature".to_owned(),
                |feature| feature.name.clone(),
            )
        };
        match self {
            Self::Axis => {
                "Choose an axis, straight edge or round face for the copies to turn about."
                    .to_owned()
            }

            Self::Path => {
                "Choose the curves of a sketch or the edges of a body to follow.".to_owned()
            }

            Self::Profiles => "Choose at least two sketch profiles to loft through, or one and a \
                               point to end at."
                .to_owned(),

            Self::Regions { sketch } => {
                format!("Choose at least one region of {} to sweep.", name(sketch))
            }

            Self::RegionsToEmboss { sketch } => {
                format!("Choose at least one region of {} to emboss.", name(sketch))
            }

            Self::Edges { body } => {
                format!("Choose at least one edge of the body of {}.", name(body))
            }

            Self::FacesToMove { body } => {
                format!("Choose the faces of the body of {} to move.", name(body))
            }

            Self::FacesToDraft { body } => {
                format!("Choose the faces of the body of {} to draft.", name(body))
            }

            Self::FacesToReplace { body } => {
                format!("Choose the faces of the body of {} to replace.", name(body))
            }

            Self::TargetPlane { body } => format!(
                "Choose the plane or face to replace the faces of the body of {} with.",
                name(body)
            ),

            Self::FacesToDelete { body } => {
                format!("Choose the faces of the body of {} to delete.", name(body))
            }

            Self::FacesToEmboss { body } => {
                format!("Choose the faces of the body of {} to emboss.", name(body))
            }

            Self::SketchToEmboss { body } => format!(
                "Choose the sketch of outlines or text to emboss onto the body of {}.",
                name(body)
            ),

            Self::FacesToSplit { body } => {
                format!("Choose the faces of the body of {} to split.", name(body))
            }

            Self::SplitAlong { body } => format!(
                "Choose the plane, face, sketch curve or other body to split the body of {} \
                 along.",
                name(body)
            ),
        }
    }
}

pub enum Failure {
    Error(Box<FeatureError>),
    Waiting(MissingInput),
    Cancelled,
}

impl Failure {
    pub(crate) fn placed(self, place: Option<Point3>) -> Self {
        match self {
            Self::Error(error) => Self::Error(Box::new(FeatureError { place, ..*error })),
            Self::Waiting(missing) => Self::Waiting(missing),
            Self::Cancelled => Self::Cancelled,
        }
    }

    pub(crate) fn picking(self, pick: Option<FailingPick>) -> Self {
        match self {
            Self::Error(error) => Self::Error(Box::new(FeatureError {
                pick: pick.map(Box::new),
                ..*error
            })),
            Self::Waiting(missing) => Self::Waiting(missing),
            Self::Cancelled => Self::Cancelled,
        }
    }
}

impl From<FeatureError> for Failure {
    fn from(error: FeatureError) -> Self {
        Self::Error(Box::new(error))
    }
}

#[derive(Clone, Debug)]
pub struct SketchResult {
    pub geometry: Sketch,
    pub solution: SketchSolution,
    pub open_ends: Vec<EntityId>,
    pub beyond: Vec<PointBeyond>,
    memo: SolveMemo,
    cuts: Arc<BodyCuts>,
    profile: Arc<OnceLock<Box<Result<Profile, ProfileError>>>>,
    cut: Arc<OnceLock<Box<Result<CutProfile, ProfileError>>>>,
    regions: Arc<OnceLock<Result<Vec<SketchRegion>, ProfileError>>>,
}

impl PartialEq for SketchResult {
    fn eq(&self, other: &Self) -> bool {
        self.geometry == other.geometry
            && self.solution == other.solution
            && self.cuts == other.cuts
            && self.regions == other.regions
    }
}

impl SketchResult {
    pub fn new(geometry: Sketch, solution: SketchSolution) -> Self {
        Self::remembering(geometry, solution, SolveMemo::default())
    }

    fn remembering(geometry: Sketch, solution: SketchSolution, memo: SolveMemo) -> Self {
        Self {
            open_ends: geometry.open_ends(),
            beyond: geometry.points_beyond_curves(),
            geometry,
            solution,
            memo,
            cuts: Arc::default(),
            profile: Arc::default(),
            cut: Arc::default(),
            regions: Arc::default(),
        }
    }

    #[must_use]
    fn cut_by(mut self, cuts: BodyCuts) -> Self {
        self.cuts = Arc::new(cuts);
        self.cut = Arc::default();
        self.regions = Arc::default();
        self
    }

    fn sharing_display_with(mut self, previous: Option<&Self>) -> Self {
        let Some(previous) = previous else {
            return self;
        };

        if !previous.geometry.same_geometry(&self.geometry) {
            return self;
        }

        self.profile = Arc::clone(&previous.profile);

        if previous.cuts == self.cuts {
            self.cuts = Arc::clone(&previous.cuts);
            self.cut = Arc::clone(&previous.cut);
            self.regions = Arc::clone(&previous.regions);
        }
        self
    }

    pub fn memo(&self) -> &SolveMemo {
        &self.memo
    }

    pub fn cuts(&self) -> &BodyCuts {
        &self.cuts
    }

    pub fn regions(&self) -> Option<&Result<Vec<SketchRegion>, ProfileError>> {
        self.regions.get()
    }

    pub(crate) fn profile(&self) -> Result<&Profile, ProfileError> {
        if let Some(built) = self.profile.get() {
            return built.as_ref().as_ref().map_err(Clone::clone);
        }

        let built = panic::catch_unwind(AssertUnwindSafe(|| {
            Profile::new(&solid::profile_curves(&self.geometry))
        }))
        .unwrap_or_else(|_| {
            log::error!("dividing a sketch into regions panicked");
            Err(ProfileError::unresolved())
        });

        if let Err(cancelled @ ProfileError::Cancelled(_)) = built {
            return Err(cancelled);
        }
        self.profile
            .get_or_init(|| Box::new(built))
            .as_ref()
            .as_ref()
            .map_err(Clone::clone)
    }

    pub(crate) fn cut(&self) -> Result<Option<&CutProfile>, ProfileError> {
        if self.cuts.is_empty() {
            return Ok(None);
        }

        if let Some(built) = self.cut.get() {
            return built.as_ref().as_ref().map(Some).map_err(Clone::clone);
        }

        let plain = self.profile()?;
        let built = panic::catch_unwind(AssertUnwindSafe(|| {
            CutProfile::new(
                plain,
                &solid::profile_curves(&self.geometry),
                self.cuts.curves(),
            )
        }))
        .unwrap_or_else(|_| {
            log::error!("dividing a sketch into regions by the edges of its face panicked");
            Err(ProfileError::unresolved())
        });

        if let Err(cancelled @ ProfileError::Cancelled(_)) = built {
            return Err(cancelled);
        }
        self.cut
            .get_or_init(|| Box::new(built))
            .as_ref()
            .as_ref()
            .map(Some)
            .map_err(Clone::clone)
    }

    fn offered_cut(&self) -> Result<Option<&CutProfile>, ProfileError> {
        match self.cut() {
            Ok(cut) => Ok(cut.filter(|cut| cut.is_cut())),
            Err(cancelled @ ProfileError::Cancelled(_)) => Err(cancelled),

            Err(error) => {
                log::warn!("the edges of the face could not divide a sketch's regions: {error}");
                Ok(None)
            }
        }
    }

    pub(crate) fn find_regions(&self) {
        if self.regions.get().is_some() {
            return;
        }

        let found = self.profile().and_then(|profile| {
            let cut = self.offered_cut()?;
            panic::catch_unwind(AssertUnwindSafe(|| match cut {
                Some(cut) => solid::display_pieces(profile, cut),
                None => solid::display_regions(profile),
            }))
            .unwrap_or_else(|_| {
                log::error!("triangulating the regions of a sketch panicked");
                Err(ProfileError::unresolved())
            })
        });

        if !matches!(found, Err(ProfileError::Cancelled(_))) {
            self.regions.get_or_init(|| found);
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum FeatureResult {
    Sketch(SketchResult),
    Solid(SolidResult),
    Datum(DatumResult),
    Thread(ThreadResult),
    Measurement(MeasurementResult),
    Image(PlacedImage),
    Helix(HelixResult),
}

impl FeatureResult {
    fn without_landing(self) -> Self {
        match self {
            Self::Solid(mut solid) => {
                solid.take_landing();
                Self::Solid(solid)
            }

            Self::Sketch(_)
            | Self::Datum(_)
            | Self::Thread(_)
            | Self::Measurement(_)
            | Self::Image(_)
            | Self::Helix(_) => self,
        }
    }

    fn same_for_dependents(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Sketch(own), Self::Sketch(theirs)) => {
                own.geometry.same_geometry(&theirs.geometry) && own.cuts == theirs.cuts
            }

            (Self::Datum(own), Self::Datum(theirs)) => own == theirs,
            (Self::Solid(own), Self::Solid(theirs)) => own.same_shapes(theirs),
            (Self::Thread(own), Self::Thread(theirs)) => own == theirs,
            (Self::Measurement(own), Self::Measurement(theirs)) => own.value == theirs.value,
            (Self::Image(own), Self::Image(theirs)) => own == theirs,
            (Self::Helix(own), Self::Helix(theirs)) => own == theirs,
            _ => false,
        }
    }

    pub fn sketch(&self) -> Option<&SketchResult> {
        match self {
            Self::Sketch(sketch) => Some(sketch),
            Self::Solid(_)
            | Self::Datum(_)
            | Self::Thread(_)
            | Self::Measurement(_)
            | Self::Image(_)
            | Self::Helix(_) => None,
        }
    }

    pub fn solid(&self) -> Option<&SolidResult> {
        match self {
            Self::Solid(solid) => Some(solid),
            Self::Sketch(_)
            | Self::Datum(_)
            | Self::Thread(_)
            | Self::Measurement(_)
            | Self::Image(_)
            | Self::Helix(_) => None,
        }
    }

    pub fn datum(&self) -> Option<&DatumResult> {
        match self {
            Self::Datum(datum) => Some(datum),
            Self::Sketch(_)
            | Self::Solid(_)
            | Self::Thread(_)
            | Self::Measurement(_)
            | Self::Image(_)
            | Self::Helix(_) => None,
        }
    }

    pub fn thread(&self) -> Option<&ThreadResult> {
        match self {
            Self::Thread(thread) => Some(thread),
            Self::Sketch(_)
            | Self::Solid(_)
            | Self::Datum(_)
            | Self::Measurement(_)
            | Self::Image(_)
            | Self::Helix(_) => None,
        }
    }

    pub fn measurement(&self) -> Option<&MeasurementResult> {
        match self {
            Self::Measurement(measurement) => Some(measurement),
            Self::Sketch(_)
            | Self::Solid(_)
            | Self::Datum(_)
            | Self::Thread(_)
            | Self::Image(_)
            | Self::Helix(_) => None,
        }
    }

    pub fn helix(&self) -> Option<&HelixResult> {
        match self {
            Self::Helix(helix) => Some(helix),
            _ => None,
        }
    }

    pub fn image(&self) -> Option<&PlacedImage> {
        match self {
            Self::Image(image) => Some(image),
            _ => None,
        }
    }
}

pub(crate) type BodyState = (FeatureId, Arc<FeatureResult>);

type BodyStates = BTreeMap<FeatureId, BodyState>;

pub struct Inputs<'a> {
    pub document: &'a Document,
    pub parameters: &'a ParameterValues,
    pub features: &'a BTreeMap<FeatureId, Arc<FeatureResult>>,
    pub bodies: &'a BTreeMap<FeatureId, (FeatureId, Arc<FeatureResult>)>,
    pub previous: Option<&'a FeatureResult>,
}

impl<'a> Inputs<'a> {
    pub fn body(&self, body: FeatureId) -> Option<&'a Solid> {
        let (_, result) = self.bodies.get(&body)?;
        result.solid().map(|result| &result.solid)
    }

    pub fn missing_body(&self, body: FeatureId) -> Failure {
        let document = self.document;
        let name = |id: FeatureId| {
            document
                .body_name(id)
                .map(Cow::into_owned)
                .unwrap_or_default()
        };

        if let Some(gone) = self.missing_piece(body) {
            return Failure::from(gone);
        }

        let body_name = name(body);
        let consumer = document.features().find(|feature| {
            self.features.contains_key(&feature.id())
                && feature.kind.consumed_bodies().contains(&body)
        });
        let error = match consumer {
            Some(consumer) if consumer.kind.combine().is_none() => {
                FeatureError::new(Upstream::BodyRemoved {
                    consumer: consumer.name.clone(),
                    body: body_name,
                })
                .fixing(FixTarget::Feature(consumer.id()))
            }

            Some(consumer) => {
                let kept = consumer
                    .kind
                    .combine()
                    .map_or_else(String::new, |combine| name(combine.body));
                FeatureError::new(Upstream::BodyCombined {
                    consumer: consumer.name.clone(),
                    body: body_name,
                    kept,
                })
                .fixing(FixTarget::Feature(consumer.id()))
            }

            None => FeatureError::new(Upstream::BodyShapeless { body: body_name })
                .fixing(FixTarget::Feature(body.maker())),
        };
        Failure::Error(Box::new(error))
    }

    fn missing_piece(&self, body: FeatureId) -> Option<FeatureError> {
        body.piece_key()?;

        let maker = self.document.body_maker(body)?;
        let made = self.features.get(&maker.id())?;

        match &maker.kind {
            FeatureKind::Move(movement) => {
                return self.missing_moved_copy(maker, movement, made, body);
            }

            FeatureKind::Mirror(mirror) => return self.missing_image(maker, mirror, made, body),
            FeatureKind::Pattern(pattern) => return self.missing_copy(maker, pattern, made, body),
            _ => {}
        }

        let curve = self
            .document
            .piece_curve(body)
            .unwrap_or_else(|| "a curve since deleted".to_owned());

        if !maker.separates_pieces() {
            return Some(
                FeatureError::new(Upstream::PiecesJoined {
                    maker: maker.name.clone(),
                    curve,
                })
                .fixing(FixTarget::Feature(maker.id())),
            );
        }

        let stands = body_part(made, body).is_some();
        let sketch = maker
            .kind
            .solid()
            .map(SolidFeature::sketch)
            .and_then(|sketch| self.document.feature(sketch));
        (!stands).then(|| {
            let error = FeatureError::new(Upstream::PieceGone {
                maker: maker.name.clone(),
                curve,
                sketch: sketch.map(|sketch| sketch.name.clone()),
            });
            match sketch {
                Some(sketch) => error.fixing(FixTarget::Feature(sketch.id())),
                None => error,
            }
        })
    }
}

impl Inputs<'_> {
    fn missing_moved_copy(
        &self,
        maker: &Feature,
        movement: &Move,
        made: &Arc<FeatureResult>,
        body: FeatureId,
    ) -> Option<FeatureError> {
        let source = self
            .document
            .copy_source(body)
            .and_then(|source| self.document.body_label(source));
        let error = if !movement.makes_a_body_of_each_copy() {
            Upstream::MovedCopiesJoined {
                maker: maker.name.clone(),
                source,
            }
        } else if body_part(made, body).is_none() {
            Upstream::MovedCopyGone {
                maker: maker.name.clone(),
                source,
            }
        } else {
            return None;
        };
        Some(FeatureError::new(error).fixing(FixTarget::Feature(maker.id())))
    }

    fn missing_image(
        &self,
        maker: &Feature,
        mirror: &Mirror,
        made: &Arc<FeatureResult>,
        body: FeatureId,
    ) -> Option<FeatureError> {
        let source = self
            .document
            .image_source(body)
            .and_then(|source| self.document.body_label(source));
        let error = if !mirror.makes_a_body_of_each_image() {
            Upstream::ImagesJoined {
                maker: maker.name.clone(),
                source,
            }
        } else if body_part(made, body).is_none() {
            Upstream::ImageGone {
                maker: maker.name.clone(),
                source,
            }
        } else {
            return None;
        };
        Some(FeatureError::new(error).fixing(FixTarget::Feature(maker.id())))
    }

    fn missing_copy(
        &self,
        maker: &Feature,
        pattern: &Pattern,
        made: &Arc<FeatureResult>,
        body: FeatureId,
    ) -> Option<FeatureError> {
        let copy = self.document.pattern_copy(body);
        let error = if !pattern.makes_bodies() {
            Upstream::CopiesJoined {
                maker: maker.name.clone(),
                copy,
            }
        } else if body_part(made, body).is_none() {
            Upstream::CopyGone {
                maker: maker.name.clone(),
                copy,
            }
        } else {
            return None;
        };
        Some(FeatureError::new(error).fixing(FixTarget::Feature(maker.id())))
    }
}

pub trait Evaluator: Send + Sync + 'static {
    fn evaluate(
        &self,
        feature: &Feature,
        inputs: &Inputs<'_>,
        cancel: &CancelToken,
    ) -> Result<FeatureResult, Failure>;
}

#[derive(Clone, Debug, PartialEq)]
pub enum FeatureState {
    UpToDate,
    Failed(FeatureError),
    Waiting(MissingInput),
    Outdated,
    Suppressed,
    RolledBack,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FeatureStatus {
    pub state: FeatureState,
    pub result: Option<Arc<FeatureResult>>,
    pub healing: Option<Arc<Healing>>,
}

impl FeatureStatus {
    fn without_result(state: FeatureState) -> Self {
        Self {
            state,
            result: None,
            healing: None,
        }
    }

    fn outdated(last_good: Option<Arc<FeatureResult>>) -> Self {
        Self {
            state: FeatureState::Outdated,
            result: last_good,
            healing: None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Evaluation {
    pub parameters: ParameterValues,
    features: BTreeMap<FeatureId, FeatureStatus>,
    recomputed: Vec<FeatureId>,
    bodies: BTreeMap<FeatureId, FeatureId>,
    stale_bodies: BTreeSet<FeatureId>,
    inputs_before: BTreeMap<FeatureId, FeatureId>,
    seen_bodies: BTreeMap<FeatureId, Arc<BodiesSeen>>,
    pending: BTreeSet<FeatureId>,
    meshed: bool,
}

impl Evaluation {
    pub fn body_before(&self, feature: FeatureId) -> Option<&Arc<FeatureResult>> {
        let state = self.inputs_before.get(&feature)?;
        self.features.get(state)?.result.as_ref()
    }

    #[must_use]
    pub fn standing_before(&self, feature: &Feature) -> Option<Self> {
        let seen = self.seen_bodies.get(&feature.id())?;
        let mut before = self.clone();

        before
            .bodies
            .extend(seen.iter().map(|(body, state)| (*body, *state)));
        Some(before)
    }

    pub fn cuts(&self, feature: FeatureId) -> &[Arc<FeatureResult>] {
        self.features
            .get(&feature)
            .and_then(|status| status.result.as_deref())
            .and_then(FeatureResult::solid)
            .map_or(&[], SolidResult::cuts)
    }

    pub fn joins(&self, feature: FeatureId) -> &[Arc<FeatureResult>] {
        self.features
            .get(&feature)
            .and_then(|status| status.result.as_deref())
            .and_then(FeatureResult::solid)
            .map_or(&[], SolidResult::joins)
    }

    pub fn bodies(&self) -> impl Iterator<Item = (FeatureId, FeatureId)> + '_ {
        self.bodies.iter().map(|(body, state)| (*body, *state))
    }

    pub fn body_seen_by(&self, feature: FeatureId, body: FeatureId) -> Option<&Solid> {
        self.body_result_seen_by(feature, body)
            .map(|result| &result.solid)
    }

    pub fn body_result_seen_by(&self, feature: FeatureId, body: FeatureId) -> Option<&SolidResult> {
        self.body_state_seen_by(feature, body)?.solid()
    }

    pub fn body_state_seen_by(
        &self,
        feature: FeatureId,
        body: FeatureId,
    ) -> Option<&Arc<FeatureResult>> {
        let state = self.seen_bodies.get(&feature)?.get(&body)?;
        body_part(self.features.get(state)?.result.as_ref()?, body)
    }

    pub fn pieces_made_by(&self, maker: FeatureId) -> Vec<FeatureId> {
        self.features
            .get(&maker)
            .and_then(|status| status.result.as_ref())
            .map(|result| {
                body_parts(result)
                    .filter_map(|part| part.solid())
                    .map(|solid| solid.body)
                    .filter(|body| body.is_piece() && body.maker() == maker)
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn is_stale(&self, body: FeatureId) -> bool {
        self.stale_bodies.contains(&body)
    }

    pub fn body(&self, body: FeatureId) -> Option<&Solid> {
        self.body_result(body)?.solid().map(|result| &result.solid)
    }

    pub fn body_result(&self, body: FeatureId) -> Option<&Arc<FeatureResult>> {
        let state = self.bodies.get(&body)?;
        body_part(self.features.get(state)?.result.as_ref()?, body)
    }

    pub fn feature(&self, id: FeatureId) -> Option<&FeatureStatus> {
        self.features.get(&id)
    }

    pub fn is_pending(&self, id: FeatureId) -> bool {
        self.pending.contains(&id)
    }

    pub(crate) fn outdating_pending(mut self) -> Self {
        for id in std::mem::take(&mut self.pending) {
            if let Some(status) = self.features.get_mut(&id) {
                status.state = FeatureState::Outdated;
                status.healing = None;
            } else {
                self.features.insert(id, FeatureStatus::outdated(None));
            }
        }
        self
    }

    pub fn recomputed(&self) -> &[FeatureId] {
        &self.recomputed
    }

    pub fn failures(&self) -> impl Iterator<Item = (FeatureId, &FeatureError)> {
        self.features
            .iter()
            .filter_map(|(id, status)| match &status.state {
                FeatureState::Failed(error) => Some((*id, error)),
                _ => None,
            })
    }

    pub fn waiting(&self) -> impl Iterator<Item = (FeatureId, MissingInput)> {
        self.features
            .iter()
            .filter_map(|(id, status)| match status.state {
                FeatureState::Waiting(missing) => Some((*id, missing)),
                _ => None,
            })
    }

    pub fn waiting_count(&self) -> usize {
        self.waiting().count()
    }

    pub fn failed_count(&self) -> usize {
        self.features
            .values()
            .filter(|status| matches!(status.state, FeatureState::Failed(_)))
            .count()
    }

    pub fn is_complete(&self) -> bool {
        self.meshed
            && self.pending.is_empty()
            && self
                .features
                .values()
                .all(|status| status.state != FeatureState::Outdated)
    }
}

type ParameterFingerprint = Vec<(ParameterId, Option<Quantity>)>;
type Appearances = Vec<(FeatureId, Option<BodyAppearance>)>;
type BodiesSeen = BTreeMap<FeatureId, FeatureId>;

#[derive(Clone, Debug)]
struct Names {
    feature: String,
    features: Vec<String>,
    bodies: Vec<String>,
    parameters: Vec<String>,
    tree: Arc<[String]>,
    earlier: usize,
}

impl PartialEq for Names {
    fn eq(&self, other: &Self) -> bool {
        self.feature == other.feature
            && self.features == other.features
            && self.bodies == other.bodies
            && self.parameters == other.parameters
            && self.tree.get(..self.earlier) == other.tree.get(..other.earlier)
    }
}

impl Names {
    fn of(
        document: &Document,
        (feature, earlier): (&Feature, usize),
        tree: &Arc<[String]>,
        parameters: &ParameterValues,
        used: &BTreeSet<ParameterId>,
    ) -> Self {
        Self {
            tree: Arc::clone(tree),
            earlier,
            feature: feature.name.clone(),
            features: feature
                .kind
                .dependencies()
                .into_iter()
                .map(|used| {
                    document
                        .feature(used)
                        .map(|feature| feature.name.clone())
                        .unwrap_or_default()
                })
                .collect(),
            bodies: feature
                .kind
                .bodies_used()
                .into_iter()
                .map(|body| {
                    document
                        .body_name(body)
                        .map(Cow::into_owned)
                        .unwrap_or_default()
                })
                .collect(),
            parameters: parameters.names(used),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct CacheEntry {
    definition: Arc<Feature>,
    parameters: ParameterFingerprint,
    appearances: Appearances,
    names: Names,
    upstream: Vec<(FeatureId, Option<Arc<FeatureResult>>)>,
    suppressed_upstream: BTreeSet<FeatureId>,
    keeps_landing: bool,
    state: FeatureState,
    pub(crate) result: Option<Arc<FeatureResult>>,
    healing: Option<Arc<Healing>>,
    retry: bool,
}

impl CacheEntry {
    fn status(&self) -> FeatureStatus {
        FeatureStatus {
            state: self.state.clone(),
            result: self.result.clone(),
            healing: self.healing.clone(),
        }
    }

    fn matches(&self, definition: &Arc<Feature>, key: &Key) -> bool {
        let same_definition = Arc::ptr_eq(&self.definition, definition)
            || (self.definition.id() == definition.id()
                && self.definition.pieces == definition.pieces
                && self.definition.piece_stand_ins == definition.piece_stand_ins
                && self.definition.kind.same_content(&definition.kind));
        let same_message = match self.state {
            FeatureState::Failed(_) => {
                self.names == key.names && self.suppressed_upstream == key.suppressed_upstream
            }

            FeatureState::UpToDate if self.healing.is_some() => self.names == key.names,
            FeatureState::UpToDate
            | FeatureState::Waiting(_)
            | FeatureState::Outdated
            | FeatureState::Suppressed
            | FeatureState::RolledBack => true,
        };
        let same_upstream = self.upstream.len() == key.upstream.len()
            && self.upstream.iter().zip(&key.upstream).all(
                |((id, result), (other_id, other_result))| {
                    id == other_id
                        && match (result, other_result) {
                            (Some(result), Some(other)) => {
                                Arc::ptr_eq(result, other) || result.same_for_dependents(other)
                            }

                            (None, None) => true,
                            (Some(_), None) | (None, Some(_)) => false,
                        }
                },
            );
        !self.retry
            && same_definition
            && same_message
            && self.parameters == key.parameters
            && self.appearances == key.appearances
            && self.keeps_landing == key.keeps_landing
            && same_upstream
    }
}

struct Key {
    parameters: ParameterFingerprint,
    appearances: Appearances,
    names: Names,
    upstream: Vec<(FeatureId, Option<Arc<FeatureResult>>)>,
    suppressed_upstream: BTreeSet<FeatureId>,
    keeps_landing: bool,
}

impl Key {
    fn of(
        run: &Run<'_>,
        (feature, index): (&Feature, usize),
        (tree, suppressed): (&Arc<[String]>, &BTreeSet<FeatureId>),
        view: &View,
    ) -> Self {
        let appearances: Appearances = feature
            .kind
            .measurement()
            .map(Measurement::appearance_bodies)
            .unwrap_or_default()
            .into_iter()
            .map(|body| {
                let appearance = run.document.body_appearance(body).map(Cow::into_owned);
                (body, appearance)
            })
            .collect();
        let mut used_parameters = feature.kind.parameters();

        used_parameters.extend(
            appearances
                .iter()
                .filter_map(|(_, appearance)| appearance.as_ref())
                .flat_map(BodyAppearance::parameters),
        );

        let mut upstream: Vec<(FeatureId, Option<Arc<FeatureResult>>)> = run
            .measured
            .features_read_by(&feature.kind)
            .into_iter()
            .map(|used| (used, view.features.get(&used).cloned()))
            .collect();

        let consumers: Vec<_> = view
            .features
            .iter()
            .filter(|(seen, _)| !upstream.iter().any(|(used, _)| used == *seen))
            .map(|(consumer, result)| (*consumer, Some(Arc::clone(result))))
            .collect();

        upstream.extend(consumers);

        for body in feature.kind.bodies_used() {
            if let Some((state, result)) = view.bodies.get(&body) {
                upstream.push((*state, Some(Arc::clone(result))));
            }
        }

        let suppressed_upstream = upstream
            .iter()
            .map(|(used, _)| *used)
            .filter(|used| suppressed.contains(used))
            .collect();
        let overlaid = run
            .measured
            .overlay(run.parameters, feature, &view.features);
        let parameters = overlaid.as_ref().unwrap_or(run.parameters);
        Self {
            parameters: parameters.fingerprint(&used_parameters),
            appearances,
            names: Names::of(
                run.document,
                (feature, index),
                tree,
                run.parameters,
                &used_parameters,
            ),
            upstream,
            suppressed_upstream,
            keeps_landing: run.repeated_landers.contains(&feature.id()),
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct View {
    pub(crate) features: BTreeMap<FeatureId, Arc<FeatureResult>>,
    pub(crate) bodies: BodyStates,
}

impl View {
    pub(crate) fn same_as(&self, other: &Self) -> bool {
        let same_features = self.features.len() == other.features.len()
            && self.features.iter().zip(&other.features).all(
                |((id, result), (other_id, other_result))| {
                    id == other_id && Arc::ptr_eq(result, other_result)
                },
            );
        let same_bodies = self.bodies.len() == other.bodies.len()
            && self.bodies.iter().zip(&other.bodies).all(
                |((body, (state, result)), (other_body, (other_state, other_result)))| {
                    body == other_body && state == other_state && Arc::ptr_eq(result, other_result)
                },
            );
        same_features && same_bodies
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Context<'a> {
    pub(crate) document: &'a Document,
    pub(crate) parameters: &'a ParameterValues,
    pub(crate) measured: &'a Measured,
    pub(crate) repeated_landers: &'a BTreeSet<FeatureId>,
    pub(crate) evaluator: &'a dyn Evaluator,
    pub(crate) cancel: &'a CancelToken,
}

pub(crate) type Computed = Result<(Arc<FeatureResult>, Option<Arc<Healing>>), Failure>;

pub(crate) fn compute(context: &Context<'_>, job: &Job) -> Computed {
    let overlaid = context
        .measured
        .overlay(context.parameters, &job.feature, &job.view.features);
    let inputs = Inputs {
        document: context.document,
        parameters: overlaid.as_ref().unwrap_or(context.parameters),
        features: &job.view.features,
        bodies: &job.view.bodies,
        previous: job.previous.as_deref(),
    };
    let result = evaluate_contained(context.evaluator, &job.feature, &inputs, context.cancel)?;
    let result = if context.repeated_landers.contains(&job.feature.id()) {
        result
    } else {
        result.without_landing()
    };
    Ok((Arc::new(result), check_healing(&job.feature, &inputs)))
}

const FEATURES_DONE_AFTER: Duration = Duration::from_millis(250);
const GLIMPSE_SHARE_OF_RUN: u32 = 8;
const GLIMPSE_ALLOWANCE: Duration = Duration::from_millis(50);
const MAX_UNSWEPT_REGION_ENTITIES: usize = 2_000;

#[derive(Clone, Debug)]
pub struct Recompute {
    cache: ResultHistory,
    last_meshes: Arc<LastMeshes>,
    mesh_quality: MeshQuality,
    features_done_after: Duration,
    threads: Arc<Threads>,
}

impl Default for Recompute {
    fn default() -> Self {
        Self::with_mesh_quality(MeshQuality::default())
    }
}

struct Reports<'a> {
    progress: &'a dyn Fn(usize, usize),
    features_done: &'a (dyn Fn(Evaluation) + Sync),
}

impl Recompute {
    pub fn with_mesh_quality(mesh_quality: MeshQuality) -> Self {
        Self {
            cache: ResultHistory::default(),
            last_meshes: Arc::default(),
            mesh_quality,
            features_done_after: FEATURES_DONE_AFTER,
            threads: Threads::shared(),
        }
    }

    pub(crate) fn with_own_threads(mut self) -> Self {
        self.threads = Arc::new(Threads::new(available_workers()));
        self
    }

    #[cfg(test)]
    pub(crate) fn with_workers(mut self, workers: usize) -> Self {
        self.threads = Arc::new(Threads::new(workers));
        self
    }

    #[cfg(test)]
    pub(crate) fn keeping_earlier_results_within(mut self, budget: usize) -> Self {
        self.cache = ResultHistory::with_budget(budget);
        self
    }

    #[cfg(test)]
    pub(crate) fn results_kept(&self, feature: FeatureId) -> usize {
        self.cache.kept(feature)
    }

    #[cfg(test)]
    pub(crate) fn entries_shared_with(&self, other: &Self) -> (usize, usize) {
        self.cache.shared_with(&other.cache)
    }

    #[cfg(test)]
    pub(crate) fn cache_storage_shared_with(&self, other: &Self) -> crate::history::SharedStorage {
        self.cache.storage_shared_with(&other.cache)
    }

    #[cfg(test)]
    pub(crate) fn threads_shared_with(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.threads, &other.threads)
    }

    #[cfg(test)]
    pub(crate) fn earlier_results_held(&self) -> (usize, usize) {
        (
            self.cache.earlier_bytes(),
            self.cache.measured_earlier_bytes(),
        )
    }

    #[cfg(test)]
    pub(crate) fn earlier_results_kept(&self) -> usize {
        self.cache.earlier_kept()
    }

    #[cfg(test)]
    pub(crate) fn earlier_buffers_held(&self) -> usize {
        self.cache.earlier_buffers()
    }

    #[cfg(test)]
    pub(crate) fn earlier_results_in_full(&self) -> usize {
        self.cache.earlier_bytes_in_full()
    }

    #[cfg(test)]
    pub(crate) fn report_features_done_after(&mut self, delay: Duration) {
        self.features_done_after = delay;
    }

    pub(crate) fn draft_copy(&self) -> Self {
        Self {
            cache: self.cache.clone(),
            last_meshes: Arc::clone(&self.last_meshes),
            mesh_quality: self.mesh_quality,
            features_done_after: self.features_done_after,
            threads: Arc::clone(&self.threads),
        }
    }

    pub fn mesh_quality(&self) -> MeshQuality {
        self.mesh_quality
    }

    pub fn set_mesh_quality(&mut self, mesh_quality: MeshQuality) {
        if self.mesh_quality != mesh_quality {
            self.mesh_quality = mesh_quality;
            self.clear_cache();
        }
    }

    pub fn retry_failures(&mut self) {
        self.cache.change_entries(
            |entry| matches!(entry.state, FeatureState::Failed(_)),
            |entry| entry.retry = true,
        );
    }

    pub(crate) fn clear_cache(&mut self) {
        self.cache.clear();
        self.last_meshes.clear();
    }

    pub fn run(
        &mut self,
        document: &Document,
        evaluator: &dyn Evaluator,
        cancel: &CancelToken,
        progress: &dyn Fn(usize, usize),
    ) -> Evaluation {
        self.run_reporting(document, evaluator, cancel, progress, &|_| {})
    }

    pub fn run_reporting(
        &mut self,
        document: &Document,
        evaluator: &dyn Evaluator,
        cancel: &CancelToken,
        progress: &dyn Fn(usize, usize),
        features_done: &(dyn Fn(Evaluation) + Sync),
    ) -> Evaluation {
        let reports = Reports {
            progress,
            features_done,
        };
        self.run_with(document, evaluator, cancel, &reports, Display::Prepared)
    }

    pub fn run_without_display(
        &mut self,
        document: &Document,
        evaluator: &dyn Evaluator,
        cancel: &CancelToken,
    ) -> Evaluation {
        let reports = Reports {
            progress: &|_, _| {},
            features_done: &|_| {},
        };
        self.run_with(document, evaluator, cancel, &reports, Display::Skipped)
    }

    fn run_with(
        &mut self,
        document: &Document,
        evaluator: &dyn Evaluator,
        cancel: &CancelToken,
        reports: &Reports<'_>,
        display: Display,
    ) -> Evaluation {
        let started = Instant::now();
        let shown_from = started
            .checked_add(self.features_done_after)
            .unwrap_or(started);
        let parameters = ParameterValues::evaluate(document);
        let measured = Measured::of(document);
        let repeated_landers = repeated_landers(document);

        let run = Run {
            document,
            parameters: &parameters,
            measured: &measured,
            repeated_landers: &repeated_landers,
            evaluator,
            cancel,
            progress: reports.progress,
        };
        let work = Work::new(
            run.context(),
            self.mesh_quality,
            Arc::clone(&self.last_meshes),
        );
        let threads = Arc::clone(&self.threads);

        let evaluation = threads.run(&work, |pool| {
            let _closing = pool.closing();
            let walk = match display {
                Display::Prepared => Presentation {
                    cancel,
                    report: reports.features_done,
                    mesh: &|body, meshed| pool.mesh(body, meshed),
                    from: shown_from,
                }
                .during(|glimpse| self.walk(&run, pool, Some(glimpse))),
                Display::Skipped => self.walk(&run, pool, None),
            };

            pool.forget_features();

            let mut evaluation = walk.into_evaluation(&run, parameters.clone(), BTreeSet::new());

            if display == Display::Prepared {
                self.prepare_display(document, &mut evaluation, pool, &|evaluation| {
                    if !cancel.is_cancelled() && Instant::now() >= shown_from {
                        (reports.features_done)(evaluation.clone());
                    }
                });
            }
            evaluation
        });

        let alive: BTreeSet<FeatureId> = document.features().map(Feature::id).collect();

        self.cache.retain(|id| alive.contains(id));
        self.last_meshes.retain(|body| alive.contains(&body));
        evaluation
    }

    fn walk(
        &mut self,
        run: &Run<'_>,
        pool: &Pool<'_, '_>,
        glimpse: Option<&dyn Fn(Glimpse)>,
    ) -> Walk {
        let Run {
            document,
            cancel,
            progress,
            ..
        } = *run;
        let features = document.feature_handles();
        let tree: Arc<[String]> = features
            .iter()
            .map(|feature| feature.name.clone())
            .collect();
        let bar = document.bar_index();
        let suppressed: BTreeSet<FeatureId> = document
            .features()
            .filter(|feature| feature.suppressed)
            .map(Feature::id)
            .collect();

        let settling = settling(features, bar);
        let mut lookahead: Option<Lookahead> = None;
        let mut walk = Walk::default();
        let mut cancelled = false;
        let mut cut_short = CutShort::default();
        let mut glimpsed = Glimpsed::new(Instant::now());

        for (index, feature) in features.iter().enumerate() {
            if let Some(lookahead) = &mut lookahead {
                self.advance(run, pool, lookahead, (&tree, &suppressed));
            }

            progress(index, features.len());

            let id = feature.id();

            if let Some(state) = skipped(feature, index, bar) {
                walk.statuses
                    .insert(id, FeatureStatus::without_result(state));
                continue;
            }

            let view = walk.view(feature, run.measured);
            let key = Key::of(run, (feature, index), (&tree, &suppressed), &view);

            walk.see_bodies(feature);

            let upstream_cut_short = cut_short.reaches(feature, &key.upstream);
            let reused = if upstream_cut_short {
                None
            } else {
                self.cache
                    .reuse(id, |entry| entry.matches(feature, &key))
                    .map(CacheEntry::status)
            };
            let previous = self.cache.latest(id);

            let status = if let Some(status) = reused {
                status
            } else if upstream_cut_short || cancelled || cancel.is_cancelled() {
                cancelled = true;
                cut_short.add(feature);

                let last_good = previous.and_then(|entry| entry.result.clone());

                walk.statuses.insert(id, FeatureStatus::outdated(last_good));
                continue;
            } else {
                if let Some(show) = glimpse {
                    self.offer_glimpse(run, &walk, (&settling, index), &mut glimpsed, show);
                }

                let last_good = previous.and_then(|entry| entry.result.clone());
                let job = Job {
                    feature: Arc::clone(feature),
                    view,
                    previous: last_good.clone(),
                };
                let outcome = match missing_upstream(document, feature, &key.upstream) {
                    Some(error) => Err(error.into()),

                    None if pool.parallel() => {
                        let lookahead = lookahead
                            .get_or_insert_with(|| walk.lookahead(features, bar, run.measured));
                        let names = (&tree, &suppressed);
                        self.outcome(run, pool, lookahead, names, (index, job))
                    }

                    None => compute(&run.context(), &job),
                };

                let (state, result, healing) = match outcome {
                    Ok((result, healing)) => (FeatureState::UpToDate, Some(result), healing),
                    Err(Failure::Error(error)) => (FeatureState::Failed(*error), last_good, None),

                    Err(Failure::Waiting(missing)) => {
                        (FeatureState::Waiting(missing), last_good, None)
                    }

                    Err(Failure::Cancelled) => {
                        cancelled = true;
                        cut_short.add(feature);
                        walk.statuses.insert(id, FeatureStatus::outdated(last_good));
                        continue;
                    }
                };

                walk.recomputed.push(id);

                let entry = CacheEntry {
                    definition: Arc::clone(feature),
                    parameters: key.parameters,
                    appearances: key.appearances,
                    names: key.names,
                    upstream: key.upstream,
                    suppressed_upstream: key.suppressed_upstream,
                    keeps_landing: key.keeps_landing,
                    state,
                    result,
                    healing,
                    retry: false,
                };
                let status = entry.status();

                self.cache.insert(id, entry);
                status
            };

            let stood = match (&status.state, &status.result) {
                (FeatureState::UpToDate, Some(result)) => Some(Arc::clone(result)),
                _ => None,
            };

            if let Some(result) = &stood {
                walk.stand(feature, result);
            }

            if let Some(lookahead) = &mut lookahead {
                lookahead.settle(index, stood);
            }

            walk.statuses.insert(id, status);
        }

        progress(features.len(), features.len());
        walk
    }

    fn advance(
        &self,
        run: &Run<'_>,
        pool: &Pool<'_, '_>,
        lookahead: &mut Lookahead,
        names: (&Arc<[String]>, &BTreeSet<FeatureId>),
    ) {
        for (index, landed) in pool.landed() {
            match landed {
                Landed::Stands(result) => lookahead.settle(index, Some(result)),
                Landed::Falls => lookahead.settle(index, None),
                Landed::Stopped => lookahead.halt(),
                Landed::Lost => {}
            }
        }

        if run.cancel.is_cancelled() {
            lookahead.halt();
        }

        let features = run.document.feature_handles();

        while let Some(index) = lookahead.next_ready() {
            let Some(feature) = features.get(index) else {
                continue;
            };
            let id = feature.id();
            let view = lookahead.view(index);

            let key = Key::of(run, (feature, index), names, &view);

            if missing_upstream(run.document, feature, &key.upstream).is_some() {
                lookahead.settle(index, None);
                continue;
            }

            if let Some(entry) = self.cache.peek(id, |entry| entry.matches(feature, &key)) {
                let stood = match (&entry.state, &entry.result) {
                    (FeatureState::UpToDate, Some(result)) => Some(Arc::clone(result)),
                    _ => None,
                };

                lookahead.settle(index, stood);
                continue;
            }

            let previous = self.cache.latest(id).and_then(|entry| entry.result.clone());

            pool.queue(
                index,
                Job {
                    feature: Arc::clone(feature),
                    view,
                    previous,
                },
            );
        }
    }

    fn outcome(
        &self,
        run: &Run<'_>,
        pool: &Pool<'_, '_>,
        lookahead: &mut Lookahead,
        names: (&Arc<[String]>, &BTreeSet<FeatureId>),
        (index, job): (usize, Job),
    ) -> Computed {
        loop {
            self.advance(run, pool, lookahead, names);
            match pool.claim(index) {
                Claim::Finished(view, computed) if view.same_as(&job.view) => return computed,
                Claim::Finished(..) | Claim::Absent => return compute(&run.context(), &job),
                Claim::Pending => pool.wait(),
            }
        }
    }

    fn offer_glimpse(
        &self,
        run: &Run<'_>,
        walk: &Walk,
        (settling, reached): (&Settling, usize),
        glimpsed: &mut Glimpsed,
        show: &dyn Fn(Glimpse),
    ) {
        let listed: BTreeSet<FeatureId> = settling.values().flatten().copied().collect();
        let settled: Vec<SettledBody> = settling
            .range(glimpsed.settled_before..reached)
            .flat_map(|(_, bodies)| bodies)
            .flat_map(|body| settled_bodies(walk, *body, &listed))
            .filter_map(|(body, result)| {
                let unmeshed = result.solid().is_some_and(|solid| !solid.is_meshed());
                unmeshed.then(|| SettledBody {
                    name: body_name(run.document, body),
                    result: Arc::clone(result),
                })
            })
            .collect();

        glimpsed.settled_before = reached;

        if walk.recomputed.len() == glimpsed.recomputed && settled.is_empty() {
            return;
        }

        let now = Instant::now();

        if !glimpsed.budget.allows(now) {
            if !settled.is_empty() {
                show(Glimpse {
                    evaluation: None,
                    settled,
                });
            }

            return;
        }

        glimpsed.recomputed = walk.recomputed.len();

        let evaluation = self.glimpse(run, walk, reached);

        glimpsed.budget.spend(now.elapsed());
        show(Glimpse {
            evaluation: Some(evaluation),
            settled,
        });
    }

    fn glimpse(&self, run: &Run<'_>, walk: &Walk, reached: usize) -> Evaluation {
        let document = run.document;
        let bar = document.bar_index();
        let mut seen = walk.shown();
        let mut pending = BTreeSet::new();

        for (index, feature) in document.feature_handles().iter().enumerate().skip(reached) {
            let id = feature.id();

            if let Some(state) = skipped(feature, index, bar) {
                seen.statuses
                    .insert(id, FeatureStatus::without_result(state));
                continue;
            }

            pending.insert(id);

            let Some(entry) = self.cache.latest(id) else {
                continue;
            };

            if let (FeatureState::UpToDate, Some(result)) = (&entry.state, &entry.result) {
                seen.stand(feature, result);
            }

            seen.statuses.insert(id, entry.status());
        }
        seen.into_evaluation(run, run.parameters.clone(), pending)
    }

    fn prepare_display(
        &self,
        document: &Document,
        evaluation: &mut Evaluation,
        pool: &Pool<'_, '_>,
        report: &dyn Fn(&Evaluation),
    ) {
        report(evaluation);

        let mut reported = Instant::now();
        let (meshes, meshed) = mpsc::channel();

        for body in evaluation.bodies.keys() {
            let Some(result) = evaluation.body_result(*body) else {
                continue;
            };

            if result.solid().is_none_or(SolidResult::is_meshed) {
                continue;
            }

            let meshes = meshes.clone();

            pool.mesh(
                SettledBody {
                    name: body_name(document, *body),
                    result: Arc::clone(result),
                },
                Box::new(move |done| {
                    let _ = meshes.send(done);
                }),
            );
        }

        drop(meshes);
        self.find_regions(document, evaluation, pool.cancel());

        loop {
            let done = match meshed.try_recv() {
                Ok(done) => done,
                Err(TryRecvError::Disconnected) => break,
                Err(TryRecvError::Empty) if pool.help() => continue,
                Err(TryRecvError::Empty) => match meshed.recv() {
                    Ok(done) => done,
                    Err(mpsc::RecvError) => break,
                },
            };

            if done && reported.elapsed() >= MESHES_REPORTED_EVERY {
                report(evaluation);
                reported = Instant::now();
            }
        }

        evaluation.meshed = evaluation.bodies.keys().all(|body| {
            evaluation
                .body_result(*body)
                .and_then(|result| result.solid())
                .is_none_or(SolidResult::is_meshed)
        });
    }

    fn find_regions(&self, document: &Document, evaluation: &Evaluation, cancel: &CancelToken) {
        let swept: BTreeSet<FeatureId> = document
            .active_features()
            .filter_map(|feature| feature.kind.solid().map(SolidFeature::sketch))
            .collect();
        let small: BTreeSet<FeatureId> = document
            .active_features()
            .filter(|feature| {
                feature
                    .kind
                    .sketch()
                    .is_some_and(|sketch| sketch.entities().len() <= MAX_UNSWEPT_REGION_ENTITIES)
            })
            .map(Feature::id)
            .collect();

        for sketch in swept.union(&small) {
            if cancel.is_cancelled() {
                break;
            }

            if let Some(result) = evaluation
                .features
                .get(sketch)
                .and_then(|status| status.result.as_deref())
                .and_then(FeatureResult::sketch)
            {
                interruptible(cancel.interrupt(), || result.find_regions());
            }
        }
    }
}

struct Run<'a> {
    document: &'a Document,
    parameters: &'a ParameterValues,
    measured: &'a Measured,
    repeated_landers: &'a BTreeSet<FeatureId>,
    evaluator: &'a dyn Evaluator,
    cancel: &'a CancelToken,
    progress: &'a dyn Fn(usize, usize),
}

impl<'a> Run<'a> {
    fn context(&self) -> Context<'a> {
        Context {
            document: self.document,
            parameters: self.parameters,
            measured: self.measured,
            repeated_landers: self.repeated_landers,
            evaluator: self.evaluator,
            cancel: self.cancel,
        }
    }
}

#[derive(Default)]
struct CutShort {
    features: BTreeSet<FeatureId>,
    bodies: BTreeSet<FeatureId>,
}

impl CutShort {
    fn add(&mut self, feature: &Feature) {
        self.features.insert(feature.id());
        self.bodies.extend(feature.bodies());
        self.bodies.extend(feature.kind.consumed_bodies());
    }

    fn reaches(
        &self,
        feature: &Feature,
        upstream: &[(FeatureId, Option<Arc<FeatureResult>>)],
    ) -> bool {
        if self.features.is_empty() {
            return false;
        }

        let body_cut_short =
            |body: FeatureId| self.bodies.contains(&body) || self.bodies.contains(&body.maker());
        upstream
            .iter()
            .any(|(used, _)| self.features.contains(used))
            || feature.kind.bodies_used().into_iter().any(body_cut_short)
            || feature.bodies().into_iter().any(body_cut_short)
    }
}

#[derive(Default)]
struct Walk {
    statuses: BTreeMap<FeatureId, FeatureStatus>,
    current: BTreeMap<FeatureId, Arc<FeatureResult>>,
    bodies: BodyStates,
    consumed: BTreeSet<FeatureId>,
    consumers: BTreeMap<FeatureId, Vec<FeatureId>>,
    recomputed: Vec<FeatureId>,
    inputs_before: BTreeMap<FeatureId, FeatureId>,
    seen_bodies: BTreeMap<FeatureId, Arc<BodiesSeen>>,
}

impl Walk {
    fn stand(&mut self, feature: &Feature, result: &Arc<FeatureResult>) {
        let id = feature.id();

        self.current.insert(id, Arc::clone(result));

        for part in body_parts(result) {
            if let Some(solid) = part.solid() {
                self.bodies.insert(solid.body, (id, Arc::clone(part)));
            }
        }

        for body in feature.kind.consumed_bodies() {
            self.bodies.remove(&body);
            self.consumed.insert(body);
            self.consumers.entry(body).or_default().push(id);
        }
    }

    fn shown(&self) -> Self {
        Self {
            statuses: self.statuses.clone(),
            current: BTreeMap::new(),
            bodies: self.bodies.clone(),
            consumed: self.consumed.clone(),
            consumers: BTreeMap::new(),
            recomputed: self.recomputed.clone(),
            inputs_before: self.inputs_before.clone(),
            seen_bodies: self.seen_bodies.clone(),
        }
    }

    fn see_bodies(&mut self, feature: &Feature) {
        let id = feature.id();
        let mut seen: BodiesSeen = if feature.kind.sketch().is_some() {
            self.bodies
                .iter()
                .map(|(body, (state, _))| (*body, *state))
                .collect()
        } else {
            BodiesSeen::new()
        };

        for body in feature.kind.bodies_used() {
            if let Some((state, _)) = self.bodies.get(&body) {
                seen.insert(body, *state);

                if feature.kind.modifies_body() && feature.kind.body_input() == Some(body) {
                    self.inputs_before.insert(id, *state);
                }
            }
        }

        if !seen.is_empty() {
            self.seen_bodies.insert(id, Arc::new(seen));
        }
    }

    fn lookahead(&self, features: &[Arc<Feature>], bar: usize, measured: &Measured) -> Lookahead {
        let mut lookahead = Lookahead::new(features, bar, measured);

        for (index, feature) in features.iter().enumerate() {
            if self.statuses.contains_key(&feature.id()) {
                lookahead.settle(index, self.current.get(&feature.id()).cloned());
            }
        }
        lookahead
    }

    fn view(&self, feature: &Feature, measured: &Measured) -> View {
        let mut view = View::default();

        for used in measured.features_read_by(&feature.kind) {
            if let Some(result) = self.current.get(&used) {
                view.features.insert(used, Arc::clone(result));
            }
        }

        for body in feature.kind.bodies_used() {
            if let Some((state, result)) = self.bodies.get(&body) {
                view.bodies.insert(body, (*state, Arc::clone(result)));
            }

            for consumer in self.consumers.get(&body).into_iter().flatten() {
                if let Some(result) = self.current.get(consumer) {
                    view.features.insert(*consumer, Arc::clone(result));
                }
            }
        }
        view
    }

    fn into_evaluation(
        self,
        run: &Run<'_>,
        mut parameters: ParameterValues,
        pending: BTreeSet<FeatureId>,
    ) -> Evaluation {
        let document = run.document;
        let measured = run.measured;

        for (parameter, measurement) in measured.pairs() {
            let reading = self
                .statuses
                .get(&measurement)
                .filter(|status| status.state == FeatureState::UpToDate)
                .and_then(|status| status.result.as_deref())
                .and_then(FeatureResult::measurement);

            if let Some(reading) = reading {
                parameters.set_measured(parameter, Ok(reading.value));
            }
        }

        measured.derive(&mut parameters);

        let mut shown: BTreeMap<FeatureId, FeatureId> = self
            .bodies
            .iter()
            .map(|(body, (state, _))| (*body, *state))
            .collect();

        let stale_bodies = last_good_bodies(document, &self.statuses, &shown, &self.consumed);

        for (body, state) in &stale_bodies {
            shown.insert(*body, *state);
        }
        Evaluation {
            parameters,
            features: self.statuses,
            recomputed: self.recomputed,
            bodies: shown,
            stale_bodies: stale_bodies.into_keys().collect(),
            inputs_before: self.inputs_before,
            seen_bodies: self.seen_bodies,
            pending,
            meshed: false,
        }
    }
}

pub(crate) struct GlimpseBudget {
    started: Instant,
    spent: Duration,
}

impl GlimpseBudget {
    pub(crate) fn new(started: Instant) -> Self {
        Self {
            started,
            spent: Duration::ZERO,
        }
    }

    fn allows(&self, now: Instant) -> bool {
        self.allows_after(now.saturating_duration_since(self.started))
    }

    pub(crate) fn allows_after(&self, elapsed: Duration) -> bool {
        self.spent <= GLIMPSE_ALLOWANCE.max(elapsed / GLIMPSE_SHARE_OF_RUN)
    }

    pub(crate) fn spend(&mut self, took: Duration) {
        self.spent += took;
    }
}

struct Glimpsed {
    recomputed: usize,
    settled_before: usize,
    budget: GlimpseBudget,
}

impl Glimpsed {
    fn new(started: Instant) -> Self {
        Self {
            recomputed: 0,
            settled_before: 0,
            budget: GlimpseBudget::new(started),
        }
    }
}

type Settling = BTreeMap<usize, Vec<FeatureId>>;

fn settling(features: &[Arc<Feature>], bar: usize) -> Settling {
    let mut last_change: BTreeMap<FeatureId, usize> = BTreeMap::new();

    for (index, feature) in features.iter().enumerate().take(bar) {
        if feature.suppressed {
            continue;
        }

        for body in feature
            .bodies()
            .into_iter()
            .chain(feature.kind.consumed_bodies())
        {
            last_change.insert(body, index);
        }
    }

    let mut settling = Settling::new();

    for (body, index) in last_change {
        settling.entry(index).or_default().push(body);
    }
    settling
}

fn settled_bodies<'a>(
    walk: &'a Walk,
    body: FeatureId,
    listed: &BTreeSet<FeatureId>,
) -> Vec<(FeatureId, &'a Arc<FeatureResult>)> {
    if let Some((_, result)) = walk.bodies.get(&body) {
        return vec![(body, result)];
    }

    let (Some(first), Some(last)) = (
        body.piece(PieceKey::from_raw(0)),
        body.piece(PieceKey::from_raw(u32::MAX)),
    ) else {
        return Vec::new();
    };
    walk.bodies
        .range(first..=last)
        .filter(|(piece, _)| !listed.contains(piece))
        .map(|(piece, (_, result))| (*piece, result))
        .collect()
}

fn skipped(feature: &Feature, index: usize, bar: usize) -> Option<FeatureState> {
    if index >= bar {
        Some(FeatureState::RolledBack)
    } else if feature.suppressed {
        Some(FeatureState::Suppressed)
    } else {
        None
    }
}

fn body_name(document: &Document, body: FeatureId) -> String {
    document
        .body_name(body)
        .map_or_else(|| "a feature".to_owned(), Cow::into_owned)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Display {
    Prepared,
    Skipped,
}

fn last_good_bodies(
    document: &Document,
    statuses: &BTreeMap<FeatureId, FeatureStatus>,
    current: &BTreeMap<FeatureId, FeatureId>,
    consumed: &BTreeSet<FeatureId>,
) -> BTreeMap<FeatureId, FeatureId> {
    let made: BTreeSet<FeatureId> = document
        .active_features()
        .filter(|feature| feature.makes_body())
        .map(Feature::id)
        .collect();
    let mut stale = BTreeMap::new();

    for feature in document.features() {
        let Some(last_good) = statuses
            .get(&feature.id())
            .and_then(|status| status.result.as_ref())
        else {
            continue;
        };

        for solid in body_parts(last_good).filter_map(|part| part.solid()) {
            if made.contains(&solid.body.maker())
                && !current.contains_key(&solid.body)
                && !consumed.contains(&solid.body)
            {
                stale.insert(solid.body, feature.id());
            }
        }
    }
    stale
}

fn missing_upstream(
    document: &Document,
    feature: &Feature,
    upstream: &[(FeatureId, Option<Arc<FeatureResult>>)],
) -> Option<FeatureError> {
    let (missing, _) = upstream.iter().find(|(_, result)| result.is_none())?;
    let Some(used) = document.feature(*missing) else {
        return Some(FeatureError::new(Upstream::Deleted {
            sketch_detachable: matches!(
                &feature.kind,
                FeatureKind::Sketch(sketch) if sketch.can_detach(document)
            ),
        }));
    };
    let name = used.name.clone();

    if used.suppressed {
        return Some(
            FeatureError::new(Upstream::Suppressed { name })
                .fixing(FixTarget::Unsuppress(*missing)),
        );
    }
    Some(FeatureError::new(Upstream::Failed { name }).fixing(FixTarget::Feature(*missing)))
}

const _: () = assert!(
    cfg!(panic = "unwind"),
    "a panicking feature is contained by unwinding, so caditor must be built with panic = \"unwind\""
);

fn check_healing(feature: &Arc<Feature>, inputs: &Inputs<'_>) -> Option<Arc<Healing>> {
    panic::catch_unwind(AssertUnwindSafe(|| healing::check(feature, inputs)))
        .unwrap_or_else(|_| {
            log::error!("checking the references of {} panicked", feature.name);
            None
        })
        .map(Arc::new)
}

fn evaluate_contained(
    evaluator: &dyn Evaluator,
    feature: &Feature,
    inputs: &Inputs<'_>,
    cancel: &CancelToken,
) -> Result<FeatureResult, Failure> {
    let outcome = panic::catch_unwind(AssertUnwindSafe(|| {
        interruptible(cancel.interrupt(), || {
            evaluator.evaluate(feature, inputs, cancel)
        })
    }));
    match outcome {
        Ok(Err(Failure::Error(_))) if cancel.is_cancelled() => Err(Failure::Cancelled),
        Ok(result) => result,
        Err(payload) => Err(panicked(feature, payload.as_ref())),
    }
}

fn panicked(feature: &Feature, payload: &(dyn Any + Send)) -> Failure {
    log::error!(
        "recomputing {} panicked: {}",
        feature.name,
        panic_message(payload)
    );
    Failure::from(FeatureError::new(Cause::Panicked))
}

fn panic_message(payload: &(dyn Any + Send)) -> &str {
    payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("unknown panic")
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ModelEvaluator;

impl Evaluator for ModelEvaluator {
    fn evaluate(
        &self,
        feature: &Feature,
        inputs: &Inputs<'_>,
        cancel: &CancelToken,
    ) -> Result<FeatureResult, Failure> {
        match &feature.kind {
            FeatureKind::Sketch(definition) => {
                let plane = definition
                    .attachment
                    .as_ref()
                    .map(|attachment| attachment::attached_plane(feature, attachment, inputs))
                    .transpose()?;
                let sketch = &*projection::refreshed(
                    feature,
                    definition,
                    &plane.unwrap_or_else(|| definition.sketch.plane()),
                    inputs,
                )?;
                let memo = inputs
                    .previous
                    .and_then(FeatureResult::sketch)
                    .map(|previous| &previous.memo);

                let solved = sketch.solve_from(
                    &|id| inputs.parameters.value(id),
                    &|| cancel.is_cancelled(),
                    &[],
                    memo,
                );
                match solved {
                    Ok(Solved {
                        mut geometry,
                        solution,
                        memo,
                    }) => {
                        if let Some(plane) = plane {
                            geometry.set_plane(plane);
                        }

                        let cuts = plane
                            .zip(
                                definition
                                    .attachment
                                    .as_ref()
                                    .and_then(SketchAttachment::face),
                            )
                            .and_then(|(plane, face)| {
                                Some(BodyCuts::on(inputs.body(face.body)?, &plane))
                            })
                            .unwrap_or_default();
                        let result = SketchResult::remembering(geometry, solution, memo)
                            .cut_by(cuts)
                            .sharing_display_with(inputs.previous.and_then(FeatureResult::sketch));
                        Ok(FeatureResult::Sketch(result))
                    }

                    Err(SketchError::Cancelled) => Err(Failure::Cancelled),
                    Err(error) => Err(sketch_error(feature.id(), sketch, &error).into()),
                }
            }

            FeatureKind::Solid(solid) => solid::evaluate(feature, solid, inputs, cancel),
            FeatureKind::Blend(definition) => blend::evaluate(feature, definition, inputs, cancel),
            FeatureKind::Shell(definition) => shell::evaluate(feature, definition, inputs, cancel),

            FeatureKind::OffsetFace(definition) => {
                offset_face::evaluate(feature, definition, inputs, cancel)
            }

            FeatureKind::DeleteFace(definition) => {
                delete_face::evaluate(feature, definition, inputs, cancel)
            }

            FeatureKind::Emboss(definition) => {
                emboss::evaluate(feature, definition, inputs, cancel)
            }

            FeatureKind::MoveFace(definition) => {
                move_face::evaluate(feature, definition, inputs, cancel)
            }

            FeatureKind::Draft(definition) => draft::evaluate(feature, definition, inputs, cancel),

            FeatureKind::ReplaceFace(definition) => {
                replace_face::evaluate(feature, definition, inputs, cancel)
            }

            FeatureKind::Hole(definition) => hole::evaluate(feature, definition, inputs, cancel),

            FeatureKind::Primitive(definition) => {
                primitive::evaluate(feature, definition, inputs, cancel)
            }

            FeatureKind::Pipe(definition) => pipe::evaluate(feature, definition, inputs, cancel),
            FeatureKind::Loft(definition) => loft::evaluate(feature, definition, inputs, cancel),
            FeatureKind::Coil(definition) => coil::evaluate(feature, definition, inputs, cancel),
            FeatureKind::Helix(definition) => helix::evaluate(feature, definition, inputs, cancel),
            FeatureKind::Rib(definition) => rib::evaluate(feature, definition, inputs, cancel),

            FeatureKind::Thread(definition) => {
                thread::evaluate(feature, definition, inputs, cancel)
            }

            FeatureKind::Move(definition) => {
                movement::evaluate(feature, definition, inputs, cancel)
            }

            FeatureKind::Mate(definition) => mate::evaluate(feature, definition, inputs, cancel),

            FeatureKind::Mirror(definition) => {
                mirror::evaluate(feature, definition, inputs, cancel)
            }

            FeatureKind::Split(definition) => split::evaluate(feature, definition, inputs, cancel),

            FeatureKind::SplitFace(definition) => {
                split_face::evaluate(feature, definition, inputs, cancel)
            }

            FeatureKind::Scale(definition) => {
                scaling::evaluate(feature, definition, inputs, cancel)
            }

            FeatureKind::Combine(definition) => {
                combine::evaluate(feature, definition, inputs, cancel)
            }

            FeatureKind::Pattern(definition) => {
                pattern::evaluate(feature, definition, inputs, cancel)
            }

            FeatureKind::Datum(definition) => datum::evaluate(feature, definition, inputs),
            FeatureKind::Import(definition) => import::evaluate(feature, definition, inputs),
            FeatureKind::Remove(definition) => removal::evaluate(feature, definition, inputs),

            FeatureKind::ReferenceImage(definition) => {
                reference_image::evaluate(feature, definition, inputs)
            }

            FeatureKind::Measurement(definition) => {
                measurement::evaluate(feature, definition, inputs, cancel)
            }
        }
    }
}

fn sketch_error(feature: FeatureId, sketch: &Sketch, error: &SketchError) -> FeatureError {
    match error {
        SketchError::Dimension { constraint, reason } => {
            dimension_error(feature, sketch, *constraint, reason)
        }

        SketchError::Conflict { constraints } => conflict_error(feature, sketch, constraints),
        SketchError::Several(parts) => several_errors(feature, sketch, parts),
        SketchError::NoLength { label, .. } => FeatureError::new(SketchCause::NoLength {
            label: label.clone(),
        })
        .fixing(FixTarget::Feature(feature)),

        SketchError::Unsolvable { entities, newest } => {
            unsolvable_error(feature, sketch, entities, *newest)
        }

        SketchError::Text { label, reason, .. } => {
            let fix = match reason {
                TextError::Height(EvalError::ParameterFailed { id, .. })
                | TextError::Angle(EvalError::ParameterFailed { id, .. }) => {
                    FixTarget::Parameter(*id)
                }

                _ => FixTarget::Feature(feature),
            };
            FeatureError::new(SketchCause::Text {
                label: label.clone(),
                error: reason.clone(),
            })
            .fixing(fix)
        }

        SketchError::Gear { label, reason, .. } => {
            let fix = match reason.failed_parameter() {
                Some(id) => FixTarget::Parameter(id),
                None => FixTarget::Feature(feature),
            };
            FeatureError::new(SketchCause::Gear {
                label: label.clone(),
                error: reason.clone(),
            })
            .fixing(fix)
        }

        _ => FeatureError::new(SketchCause::Unevaluable {
            error: error.clone(),
        }),
    }
}

fn several_errors(feature: FeatureId, sketch: &Sketch, parts: &[SketchError]) -> FeatureError {
    let errors: Vec<FeatureError> = parts
        .iter()
        .map(|part| sketch_error(feature, sketch, part))
        .collect();
    let mut constraints: Vec<ConstraintId> = Vec::new();

    for constraint in errors.iter().flat_map(|error| &error.constraints) {
        if !constraints.contains(constraint) {
            constraints.push(*constraint);
        }
    }

    let fix = errors.iter().find_map(|error| error.fix);
    let causes = errors.into_iter().map(|error| *error.cause).collect();
    let error = FeatureError::new(SketchCause::Several(causes)).constraining(constraints);
    match fix {
        Some(fix) => error.fixing(fix),
        None => error,
    }
}

const UNSOLVED_NAMED: usize = 3;

pub(crate) fn unsolvable_error(
    feature: FeatureId,
    sketch: &Sketch,
    entities: &[EntityId],
    newest: Option<ConstraintId>,
) -> FeatureError {
    let named = entities
        .iter()
        .take(UNSOLVED_NAMED)
        .map(|entity| sketch.entity_label(*entity))
        .collect();
    let unnamed = entities.len().saturating_sub(UNSOLVED_NAMED);

    let error = FeatureError::new(SketchCause::Unsolvable {
        named,
        unnamed,
        newest: newest.map(|constraint| sketch.describe_constraint(constraint)),
    });
    match newest {
        Some(constraint) => error.fixing(FixTarget::Constraint {
            feature,
            constraint,
        }),
        None => error.fixing(FixTarget::Feature(feature)),
    }
}

fn conflict_error(
    feature: FeatureId,
    sketch: &Sketch,
    constraints: &[ConstraintId],
) -> FeatureError {
    let Some((newest, older)) = constraints.split_last() else {
        return unsolvable_error(feature, sketch, &[], None);
    };
    FeatureError::new(SketchCause::Conflict {
        newest: sketch.describe_constraint(*newest),
        older: older
            .iter()
            .map(|constraint| sketch.describe_constraint(*constraint))
            .collect(),
    })
    .fixing(FixTarget::Constraint {
        feature,
        constraint: *newest,
    })
    .constraining(constraints.to_vec())
}

fn dimension_error(
    feature: FeatureId,
    sketch: &Sketch,
    constraint: ConstraintId,
    reason: &DimensionError,
) -> FeatureError {
    let dimension = FixTarget::Dimension {
        feature,
        constraint,
    };
    let expected = match sketch
        .constraint(constraint)
        .and_then(|definition| definition.dimension_kind())
    {
        Some(kind) if kind == Dimension::ANGLE => Expected::Angle(30.0),
        Some(kind) if kind == Dimension::NONE => Expected::Number(0.4),
        _ => Expected::Length(10.0),
    };
    let fix = match reason {
        DimensionError::Evaluation(EvalError::ParameterFailed { id, .. }) => {
            FixTarget::Parameter(*id)
        }

        _ => dimension,
    };
    FeatureError::new(SketchCause::Dimension {
        label: sketch.describe_constraint(constraint),
        error: reason.clone(),
        expected,
    })
    .fixing(fix)
}
