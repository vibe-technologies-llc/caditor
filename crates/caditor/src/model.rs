use std::{
    borrow::Cow,
    collections::{BTreeSet, VecDeque},
    io, iter,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use caditor_document::{
    Base, Document, Editor, Evaluation, Feature, FeatureError, FeatureId, FeatureKind,
    FeatureResult, FeatureState, FeatureStatus, Healing, ModelEvaluator, Move, Outcome,
    ParameterValues, Pieces, Pivot, Prepared, Progress, ProjectedPieces, Recomputer, Rgb,
    SketchFeature, SketchResult, Stale, Transaction, TransactionBuilder, TurnCentre, UndoMark,
    displayed_axis, displayed_frame,
};
pub use caditor_file::crash::PanicFlush;
use caditor_file::{
    Closing, DiskStamp, FileDigest, Handover, JournalEntry, JournalFailure, KeepRequest,
    PreviewDrawing, PreviewSlot, Recovered, Report, Retention, SaveRequest, Start, Storage,
    StorageConfig,
};
use caditor_geometry::{Aabb, Plane, RigidTransform};
use caditor_kernel::MeshQuality;
use caditor_render::ImageError;
use caditor_sketch::{Constraint, ConstraintId, Drag, Entity, EntityId, Sketch, SketchSolution};

use crate::{
    assistant::AssistantCommand,
    bodies::{self, MovedBodies, Preparation, ShownCut},
    body_picks::{self, Holding, Joined},
    cloud::CloudCommand,
    commands::Reason,
    constraint_remedies::ConstraintRemedies,
    constraint_trial::{ConstraintTrial, Trials, Verdict},
    display::{Display, Displayed},
    drag_solver::{self, Blocking, BodyJoin, DragCommand, Finished, Join, Polled, SketchDragging},
    editing::{EditingCommand, SwitchBack},
    files::FileCommand,
    image_export::ReadPixels,
    image_textures::ImageTextures,
    last_values::LastValues,
    outlining::{self, OutlineFinished, OutlineRequest, Outlines},
    pasting::{
        self, PasteFinished, PasteProgress, PasteRequest, PasteTarget, PastedFeatures, Pastes,
        Planned,
    },
    preferences::PreferencesCommand,
    projecting,
    queued::{Awaited, Pending, Queue, Queued, Rerun},
    save_preview::SavePreviews,
    scene,
    selection::{Pickable, SelectionFilter, SketchSelectionFilter},
    sketch_drag, sketch_toolbar,
    sketch_tools::{EnteredDimension, Measuring},
    snap_index::SnapIndex,
    units::{AngleUnit, LengthUnit, NumberFormat, Units},
    visibility::PrincipalView,
    widgets::Tone,
};

pub type Waker = Box<dyn Fn() + Send>;
pub type WakerFactory = Box<dyn Fn() -> Waker>;

pub const UNTITLED: &str = "Untitled";

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SavedVersionError {
    #[error("The model has never been saved, so there is no saved version to go back to")]
    NeverSaved,
    #[error("The model has no changes since it was last saved")]
    NoChangesSinceSaved,
    #[error(
        "The saved version is not known since unsaved work was recovered; Version history lists \
         the versions saved"
    )]
    Unknown,
}

impl Reason for SavedVersionError {
    fn reason(&self) -> Cow<'static, str> {
        Cow::Owned(self.to_string())
    }
}

#[derive(Clone, Debug)]
pub enum Action {
    Apply(Transaction),
    ApplyTold {
        transaction: Transaction,
        told: Notice,
    },
    Undo,
    Redo,
    Recompute,
    CancelRecompute,
    StopPreparingBodies,
    PrepareStoppedBodies,
    StopUploading,
    ResumeUploading,
    ShowThreadsAsCosmetic(bool),
    DismissNotice,
    Inform(Notice),
    UndoStep(StepBack),
    Drag(DragCommand),
    Trial(ConstraintTrial),
    MeasureDimension(Box<Measuring>),
    Queue(Box<Queued>),
    DropQueued,
    Paste(Box<PasteRequest>),
    CancelPaste,
    Outline(Box<OutlineRequest>),
    CancelOutline,
    Preview {
        feature: FeatureId,
        draft: Option<Transaction>,
    },
    File(FileCommand),
    Editing(EditingCommand),
    Preferences(PreferencesCommand),
    Cloud(CloudCommand),
    Assistant(AssistantCommand),
    Filter(SelectionFilter),
    SketchFilter(SketchSelectionFilter),
    SetLasso(bool),
    SetPaint(bool),
    SetSelectThrough(bool),
    Isolate(Vec<FeatureId>),
    ExitIsolate,
    Select(Vec<Pickable>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveOutcome {
    Saved {
        path: PathBuf,
        backup: Option<PathBuf>,
        dropped_for_size: usize,
    },
    ChangedOnDisk {
        path: PathBuf,
    },
    Failed {
        path: PathBuf,
        error: caditor_file::SaveError,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecomputeStatus {
    UpToDate,
    Running { since: Instant },
    Cancelled,
    Stopped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticeKind {
    Info,
    Success,
    Warning,
    Error,
}

impl NoticeKind {
    pub fn tone(self) -> Tone {
        match self {
            Self::Info => Tone::Info,
            Self::Success => Tone::Success,
            Self::Warning => Tone::Warning,
            Self::Error => Tone::Error,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Info => "Information",
            Self::Success => "Done",
            Self::Warning => "Warning",
            Self::Error => "Error",
        }
    }

    pub fn is_urgent(self) -> bool {
        self == Self::Error
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordedNotice {
    pub notice: Notice,
    pub at: SystemTime,
}

const NAMED_CONFLICTS: usize = 2;

fn named_constraints(sketch: &Sketch, constraints: &[ConstraintId]) -> Option<String> {
    let named: Vec<String> = constraints
        .iter()
        .take(NAMED_CONFLICTS)
        .map(|constraint| sketch.describe_constraint(*constraint))
        .collect();
    let more = constraints.len().saturating_sub(NAMED_CONFLICTS);
    match (named.as_slice(), more) {
        ([], _) => None,
        ([only], _) => Some(only.clone()),
        ([first, second], 0) => Some(format!("{first} and {second}")),
        (named, more) => Some(format!("{} and {more} more", named.join(", "))),
    }
}
const MAX_RECORDED_NOTICES: usize = 100;
const HISTORY_KEPT: &str =
    "The model and its history are as they were; Edit › Undo history lists the steps.";

pub fn history_failure(verb: &str, error: &dyn std::fmt::Display) -> String {
    let reason = error.to_string();

    format!(
        "Could not {verb}: {}. {HISTORY_KEPT}",
        reason.trim_end_matches('.')
    )
}

pub const STEP_NOT_LAST: &str = "That change is no longer the last one, so it was not undone here. \
                                 Edit › Undo history takes the model back to before it.";
const JOIN_TOLERANCE: f64 = 1e-6;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub kind: NoticeKind,
    pub text: String,
    pub outlasts_edits: bool,
    pub action: Option<NoticeAction>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoticeAction {
    SwitchBack(SwitchBack),
    UndoStep(StepBack),
    ShowInFolder(PathBuf),
    Remedies(ConstraintRemedies),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StepBack {
    since: UndoMark,
    session: u64,
}

impl Notice {
    #[must_use]
    pub fn offering(mut self, action: NoticeAction) -> Self {
        self.action = Some(action);
        self
    }

    fn without_action(&self) -> Self {
        Self {
            action: None,
            ..self.clone()
        }
    }

    pub fn info(text: impl Into<String>) -> Self {
        Self::of(NoticeKind::Info, text)
    }

    pub fn success(text: impl Into<String>) -> Self {
        Self::of(NoticeKind::Success, text)
    }

    pub fn warning(text: impl Into<String>) -> Self {
        Self::of(NoticeKind::Warning, text)
    }

    fn of(kind: NoticeKind, text: impl Into<String>) -> Self {
        Self {
            kind,
            text: text.into(),
            outlasts_edits: false,
            action: None,
        }
    }

    pub fn error(text: impl Into<String>) -> Self {
        Self::of(NoticeKind::Error, text)
    }

    pub fn failure(text: impl Into<String>) -> Self {
        Self {
            kind: NoticeKind::Error,
            text: text.into(),
            outlasts_edits: true,
            action: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileEvent {
    Saved(PathBuf),
    SaveFailed,
    ChangedOnDisk { path: PathBuf, session: u64 },
    VersionKept(PathBuf),
    KeepFailed(PathBuf),
}

pub struct Services {
    pub make_waker: WakerFactory,
    pub storage: StorageConfig,
    pub panic_flush: PanicFlush,
}

#[derive(Clone, Debug)]
pub struct SessionBase {
    pub base: Base,
    pub session: u64,
}

#[derive(Clone, Copy)]
enum Retry {
    Nothing,
    Failures,
}

struct Session {
    editor: Editor,
    saved: Option<Document>,
    journal_base: Document,
    folded: usize,
    path: Option<PathBuf>,
    on_disk: Option<FileDigest>,
    keep_original: bool,
}

struct PendingSave {
    ticket: u64,
    document: Document,
    entries: usize,
}

pub struct Model {
    editor: Editor,
    parameters: ParameterValues,
    evaluation: Evaluation,
    recomputer: Option<Recomputer>,
    services: Services,
    status: RecomputeStatus,
    notice: Option<Notice>,
    notice_passes: bool,
    save_failure: Option<Notice>,
    drag_blocking: Blocking,
    recorded_notices: VecDeque<RecordedNotice>,
    revision_offset: u64,
    storage: Option<Storage>,
    path: Option<PathBuf>,
    on_disk: Option<FileDigest>,
    disk_stamp: Option<DiskStamp>,
    saved: Option<Document>,
    journal_base: Document,
    folded: usize,
    entries: Vec<JournalEntry>,
    keep_original: bool,
    unprotected: Option<JournalFailure>,
    dirty: bool,
    pending_save: Option<PendingSave>,
    #[cfg(test)]
    storage_refused: bool,
    save_previews: SavePreviews,
    next_ticket: u64,
    file_events: Vec<FileEvent>,
    save_outcomes: Vec<SaveOutcome>,
    length_unit: LengthUnit,
    angle_unit: AngleUnit,
    number_format: NumberFormat,
    retention: Retention,
    recent_colours: Vec<Rgb>,
    last_values: LastValues,
    new_body_pieces: Pieces,
    mesh_quality: MeshQuality,
    mesh_requested: Vec<Arc<FeatureResult>>,
    regions_requested: Option<Arc<FeatureResult>>,
    display: Display,
    shown_before: Vec<Arc<FeatureResult>>,
    evaluation_generation: u64,
    evaluated_revision: Option<u64>,
    evaluations_held: bool,
    draft: Option<DraftPreview>,
    drafts: u64,
    trials: Trials,
    entered_dimension: Option<EnteredDimension>,
    queued: Queue,
    pastes: Pastes,
    outlines: Outlines,
    pasted: Option<PastedFeatures>,
    pastes_finished: u64,
    threads_cosmetic: bool,
    principal: PrincipalView,
    pictures: ImageTextures,
}

pub const THREADS_COSMETIC_ON: &str = "Modelled threads are shown as cosmetic while you edit, so \
     the model recomputes faster; exports still cut them unless Threads is set to As shown.";
pub const THREADS_COSMETIC_OFF: &str = "Modelled threads are cut into their bodies again.";

impl Model {
    pub fn new(document: Document, services: Services) -> Self {
        let mut model = Self {
            parameters: ParameterValues::evaluate(&document),
            editor: Editor::new(document.clone()),
            evaluation: Evaluation::default(),
            recomputer: None,
            services,
            status: RecomputeStatus::UpToDate,
            notice: None,
            notice_passes: false,
            save_failure: None,
            drag_blocking: Blocking::Clear,
            recorded_notices: VecDeque::new(),
            revision_offset: 0,
            storage: None,
            path: None,
            on_disk: None,
            disk_stamp: None,
            saved: Some(document.clone()),
            journal_base: document,
            folded: 0,
            entries: Vec::new(),
            keep_original: false,
            unprotected: None,
            dirty: false,
            pending_save: None,
            #[cfg(test)]
            storage_refused: false,
            save_previews: SavePreviews::default(),
            next_ticket: 0,
            file_events: Vec::new(),
            save_outcomes: Vec::new(),
            length_unit: LengthUnit::default(),
            angle_unit: AngleUnit::default(),
            number_format: NumberFormat::default(),
            retention: Retention::default(),
            recent_colours: Vec::new(),
            last_values: LastValues::default(),
            new_body_pieces: Pieces::OneBody,
            mesh_quality: MeshQuality::default(),
            mesh_requested: Vec::new(),
            regions_requested: None,
            display: Display::default(),
            shown_before: Vec::new(),
            evaluation_generation: 0,
            evaluated_revision: None,
            evaluations_held: false,
            draft: None,
            drafts: 0,
            trials: Trials::default(),
            entered_dimension: None,
            queued: Queue::default(),
            pastes: Pastes::default(),
            outlines: Outlines::default(),
            pasted: None,
            pastes_finished: 0,
            threads_cosmetic: false,
            principal: PrincipalView::default(),
            pictures: ImageTextures::default(),
        };

        model.start_storage(None, None);
        model.recompute(Retry::Nothing);
        model
    }

    pub fn length_unit(&self) -> LengthUnit {
        self.length_unit
    }

    pub fn threads_shown_cosmetic(&self) -> bool {
        self.threads_cosmetic
    }

    pub fn take_save_outcomes(&mut self) -> Vec<SaveOutcome> {
        std::mem::take(&mut self.save_outcomes)
    }

    pub fn principal_view(&self) -> PrincipalView {
        self.principal
    }

    pub fn set_principal_view(&mut self, view: PrincipalView) {
        self.principal = view;
    }

    pub fn document_as_shown(&self) -> Document {
        self.as_shown(self.editor.document().clone())
    }

    fn as_shown(&self, document: Document) -> Document {
        if self.threads_cosmetic && document.has_modelled_threads() {
            document.threads_as_cosmetic()
        } else {
            document
        }
    }

    pub fn waker(&self) -> Waker {
        (self.services.make_waker)()
    }

    pub fn units(&self) -> Units {
        Units {
            length: self.length_unit,
            angle: self.angle_unit,
            numbers: self.number_format,
        }
    }

    pub fn set_number_format(&mut self, format: NumberFormat) {
        self.number_format = format;
    }

    pub fn set_retention(&mut self, retention: Retention) {
        self.retention = retention;
    }

    pub fn set_angle_unit(&mut self, unit: AngleUnit) {
        self.angle_unit = unit;
    }

    pub fn set_length_unit(&mut self, unit: LengthUnit) {
        self.length_unit = unit;
    }

    pub fn recent_colours(&self) -> &[Rgb] {
        &self.recent_colours
    }

    pub fn set_recent_colours(&mut self, colours: &[Rgb]) {
        self.recent_colours.clear();
        self.recent_colours.extend_from_slice(colours);
    }

    pub fn last_values(&self) -> &LastValues {
        &self.last_values
    }

    pub fn set_last_values(&mut self, last: &LastValues) {
        self.last_values.clone_from(last);
    }

    pub fn new_body_pieces(&self) -> Pieces {
        self.new_body_pieces
    }

    pub fn set_new_body_pieces(&mut self, pieces: Pieces) {
        self.new_body_pieces = pieces;
    }

    pub fn mesh_quality(&self) -> MeshQuality {
        self.mesh_quality
    }

    pub fn set_mesh_quality(&mut self, quality: MeshQuality) {
        if self.mesh_quality == quality {
            return;
        }

        self.mesh_quality = quality;

        if let Some(recomputer) = &mut self.recomputer
            && let Err(error) = recomputer.set_mesh_quality(quality)
        {
            log::error!("{error}");
            self.recomputer = None;
        }

        self.recompute(Retry::Nothing);
    }

    pub fn document(&self) -> &Document {
        self.editor.document()
    }

    pub fn parameters(&self) -> &ParameterValues {
        &self.parameters
    }

    pub fn evaluation(&self) -> &Evaluation {
        &self.evaluation
    }

    pub fn evaluation_is_current(&self) -> bool {
        self.evaluated_revision == Some(self.revision())
    }

    pub fn evaluation_generation(&self) -> u64 {
        self.evaluation_generation
    }

    fn current_status(&self, feature: FeatureId) -> Option<&FeatureStatus> {
        if !self.evaluation_is_current() || self.evaluation.is_pending(feature) {
            return None;
        }
        self.evaluation.feature(feature)
    }

    pub fn current_healing(&self, feature: FeatureId) -> Option<&Healing> {
        self.current_status(feature)?.healing.as_deref()
    }

    pub fn current_pieces(&self, feature: FeatureId) -> Option<&ProjectedPieces> {
        match &self.current_status(feature)?.state {
            FeatureState::Failed(error) => error.pieces.as_deref(),
            _ => None,
        }
    }

    pub fn draft_evaluation(&self) -> Option<&Evaluation> {
        self.draft.as_ref()?.evaluation.as_ref()
    }

    pub fn draft_placement(&self) -> Option<MovedBodies> {
        let draft = self.draft.as_ref()?;
        let FeatureKind::Move(drafted) = &draft.kind else {
            return None;
        };
        let committed = draft.shown.as_ref()?;

        let pivot = self.move_pivot(draft.feature, drafted)?;
        let frame = self.move_frame(drafted)?;

        let placement = drafted.placement(&draft.parameters, pivot, Some(&frame))?;
        let from = drafted
            .moved_bodies(draft.feature)
            .into_iter()
            .filter_map(|body| committed.source_of(body))
            .collect();

        Some(MovedBodies {
            from,
            placement: committed.placement.inverse().then(&placement),
        })
    }

    pub fn draft_move(&self, feature: FeatureId) -> Option<(&Move, &ParameterValues)> {
        let draft = self
            .draft
            .as_ref()
            .filter(|draft| draft.feature == feature)?;
        let FeatureKind::Move(drafted) = &draft.kind else {
            return None;
        };
        Some((drafted, &draft.parameters))
    }

    fn preview(&mut self, feature: FeatureId, draft: Option<Transaction>) {
        let Some(transaction) = draft else {
            if self
                .draft
                .as_ref()
                .is_some_and(|draft| draft.feature == feature && !self.is_committed(draft))
            {
                self.drop_draft();
            }

            return;
        };
        let revision = self.revision();
        let mut document = self.editor.document().clone();

        let kind = document
            .apply(transaction.clone())
            .ok()
            .and_then(|_| Some(document.feature(feature)?.kind.clone()));
        let Some(kind) = kind else {
            self.drop_draft();
            return;
        };
        let same = self.draft.as_ref().is_some_and(|draft| {
            draft.feature == feature
                && draft.revision == revision
                && draft.kind == kind
                && draft.transaction == transaction
        });

        if same {
            return;
        }

        self.drafts += 1;

        let previewed = !matches!(kind, FeatureKind::Move(_));
        let shown = self.shown_move(feature);
        let mut parameters = ParameterValues::evaluate(&document);

        parameters.take_readings(&self.evaluation.parameters);

        let replaced = self
            .draft
            .take()
            .filter(|draft| draft.feature == feature && draft.revision == revision)
            .and_then(|draft| draft.evaluation);

        self.draft = Some(DraftPreview {
            feature,
            kind,
            parameters,
            transaction,
            revision,
            serial: self.drafts,
            evaluation: replaced,
            shown,
            held: false,
        });

        let submitted = self.as_shown(document);

        if previewed
            && let Some(recomputer) = &mut self.recomputer
            && let Err(error) = recomputer.submit_draft(submitted, self.drafts)
        {
            log::warn!("the preview was not computed: {error}");
        }
    }

    fn shown_move(&self, feature: FeatureId) -> Option<ShownMove> {
        let up_to_date = self.status == RecomputeStatus::UpToDate
            && self
                .evaluation
                .feature(feature)
                .is_some_and(|status| status.state == FeatureState::UpToDate);
        let FeatureKind::Move(committed) = &self.document().feature(feature)?.kind else {
            return None;
        };

        if !up_to_date {
            return None;
        }

        let pivot = self.move_pivot(feature, committed)?;
        let frame = self.move_frame(committed)?;

        let placement = committed.placement(&self.parameters, pivot, Some(&frame))?;
        let from = committed
            .moved_bodies(feature)
            .into_iter()
            .filter_map(|body| Some((body, Arc::clone(self.evaluation.body_result(body)?))))
            .collect();

        Some(ShownMove { placement, from })
    }

    pub fn move_frame(&self, movement: &Move) -> Option<Plane> {
        match movement.frame {
            Some(frame) => displayed_frame(&self.evaluation, frame),
            None => Some(Plane::XY),
        }
    }

    pub fn move_pivot(&self, feature: FeatureId, movement: &Move) -> Option<Pivot> {
        match &movement.about {
            TurnCentre::Origin => Some(Pivot::Point(self.move_frame(movement)?.origin())),

            TurnCentre::Body => {
                let solids: Option<Vec<_>> = movement
                    .bodies()
                    .map(|body| self.evaluation.body_seen_by(feature, body))
                    .collect();
                movement.pivot_of(solids?, None, None)
            }

            TurnCentre::Axis(turn) => Some(Pivot::Axis(displayed_axis(
                &self.evaluation,
                feature,
                &turn.axis,
            )?)),
        }
    }

    fn is_committed(&self, draft: &DraftPreview) -> bool {
        draft.held
            && self
                .document()
                .feature(draft.feature)
                .is_some_and(|feature| feature.kind == draft.kind)
    }

    fn settle_held_draft(&mut self) -> bool {
        let settled = !matches!(self.status, RecomputeStatus::Running { .. })
            && !self.bodies_pending()
            && self.draft.as_ref().is_some_and(|draft| draft.held);

        if settled {
            self.drop_draft();
        }
        settled
    }

    fn hold_draft(&mut self) {
        if let Some(draft) = &mut self.draft {
            draft.held = true;
        }
    }

    fn resubmit_draft(&mut self) {
        let Some(draft) = &self.draft else {
            return;
        };

        if matches!(draft.kind, FeatureKind::Move(_)) {
            return;
        }

        let mut document = self.editor.document().clone();

        if document.apply(draft.transaction.clone()).is_err() {
            return;
        }

        let submitted = self.as_shown(document);

        self.drafts += 1;

        let serial = self.drafts;

        if let Some(draft) = &mut self.draft {
            draft.serial = serial;
        }

        if let Some(recomputer) = &mut self.recomputer
            && let Err(error) = recomputer.submit_draft(submitted, serial)
        {
            log::warn!("the preview was not computed: {error}");
        }
    }

    fn drop_draft(&mut self) {
        if self.draft.take().is_some() {
            self.drafts += 1;
        }
    }

    fn take_draft_result(&mut self) -> bool {
        let Some(update) = self
            .recomputer
            .as_mut()
            .and_then(|recomputer| recomputer.take_draft())
        else {
            return false;
        };
        let revision = self.revision();

        let Some(draft) = self
            .draft
            .as_mut()
            .filter(|draft| draft.serial == update.revision && draft.revision == revision)
        else {
            return false;
        };

        draft.evaluation = Some(update.evaluation);
        self.drafts += 1;
        true
    }

    pub fn display(&self) -> &Display {
        &self.display
    }

    pub fn displayed_sketch<'a>(&'a self, feature: &'a Feature) -> Option<Displayed<'a>> {
        self.display.sketches.get(&self.evaluation, feature)
    }

    pub fn displayed_snap_index(&self, feature: &Feature) -> Option<Arc<SnapIndex>> {
        self.display.sketches.snap_index(&self.evaluation, feature)
    }

    pub fn bodies_pending(&self) -> bool {
        self.display.meshing.is_pending()
    }

    #[cfg(test)]
    pub fn requested_meshes_pending(&self) -> bool {
        self.mesh_requested.iter().any(|requested| {
            requested
                .solid()
                .is_some_and(|solid| match solid.clipped() {
                    Some(caditor_document::Clipped::Within(clipped)) => {
                        clipped.solid().is_some_and(|clipped| !clipped.is_meshed())
                    }

                    Some(caditor_document::Clipped::Outside) => false,
                    Some(caditor_document::Clipped::Whole) | None => !solid.is_meshed(),
                })
        })
    }

    pub fn bodies_preparing(&self) -> Option<(usize, usize)> {
        self.display.meshing.preparing()
    }

    pub fn body_preparation(&self, body: FeatureId) -> Option<Preparation> {
        let source = self.evaluation.body_result(body)?;
        Some(self.display.meshing.preparation(source))
    }

    pub fn bodies_stopped(&self) -> Option<(usize, usize)> {
        self.display.meshing.stopped()
    }

    #[cfg(test)]
    pub fn hold_body_work(&mut self, holds: &crate::bodies::Holds) {
        self.display.meshing.hold(holds);
    }

    pub fn masses_measured(&self) -> u64 {
        self.display.meshing.masses_measured()
    }

    #[cfg(test)]
    pub fn masses_pending(&self) -> bool {
        self.display.meshing.is_measuring()
    }

    pub fn undo_label(&self) -> Option<&str> {
        self.editor.undo_label()
    }

    pub fn redo_label(&self) -> Option<&str> {
        self.editor.redo_label()
    }

    pub fn undo_steps(&self) -> impl Iterator<Item = &Transaction> {
        self.editor.undo_steps()
    }

    pub fn redo_steps(&self) -> impl Iterator<Item = &Transaction> {
        self.editor.redo_steps()
    }

    pub fn undo_mark(&self) -> UndoMark {
        self.editor.undo_mark()
    }

    pub fn is_undone_past(&self, mark: UndoMark) -> bool {
        self.editor.is_undone_past(mark)
    }

    pub fn undo_steps_since(&self, mark: UndoMark) -> Option<Vec<&Transaction>> {
        self.editor.undo_steps_since(mark)
    }

    pub fn holds(&self, back: StepBack) -> bool {
        back.session == self.session()
            && self
                .undo_steps_since(back.since)
                .is_some_and(|steps| steps.len() == 1)
    }

    pub fn offers(&self, action: &NoticeAction) -> bool {
        match action {
            NoticeAction::UndoStep(back) => self.holds(*back),
            NoticeAction::Remedies(remedies) => remedies.is_offered(self.editor.document()),
            NoticeAction::SwitchBack(_) | NoticeAction::ShowInFolder(_) => true,
        }
    }

    fn undo_step(&mut self, back: StepBack) {
        if self.holds(back) {
            self.notice = None;
            self.perform(Action::Undo);
        } else {
            self.set_notice(Notice::warning(STEP_NOT_LAST));
        }
    }

    pub fn status(&self) -> RecomputeStatus {
        self.status
    }

    #[cfg(test)]
    pub fn set_status(&mut self, status: RecomputeStatus) {
        self.status = status;
    }

    pub fn progress(&self) -> Option<Progress> {
        self.recomputer.as_ref().and_then(Recomputer::progress)
    }

    pub fn notice(&self) -> Option<&Notice> {
        self.notice.as_ref()
    }

    pub fn suppress_every_feature(&mut self) -> bool {
        let document = self.editor.document();
        let every: Vec<FeatureId> = document.features().map(Feature::id).collect();

        let transaction = document.suppression(&every, true, "Suppress every feature");

        if transaction.is_empty() {
            return false;
        }

        self.perform(Action::Apply(transaction));
        true
    }

    pub fn set_notice(&mut self, notice: Notice) {
        match notice.kind {
            NoticeKind::Info | NoticeKind::Success => log::info!("{}", notice.text),
            NoticeKind::Warning | NoticeKind::Error => log::warn!("{}", notice.text),
        }

        let recorded = notice.without_action();
        let repeats = self
            .recorded_notices
            .front()
            .is_some_and(|last| last.notice == recorded);

        if !repeats {
            self.recorded_notices.push_front(RecordedNotice {
                notice: recorded,
                at: SystemTime::now(),
            });
            self.recorded_notices.truncate(MAX_RECORDED_NOTICES);
        }

        if self.save_failure_stands_against(&notice) {
            return;
        }

        self.notice = Some(notice);
        self.notice_passes = false;
    }

    fn save_failure_stands_against(&self, notice: &Notice) -> bool {
        notice.kind == NoticeKind::Info
            && self
                .save_failure
                .as_ref()
                .is_some_and(|failure| self.notice.as_ref() == Some(failure))
    }

    pub fn show_passing(&mut self, notice: Notice) {
        if self.notice.is_none() || self.notice_passes {
            log::info!("{}", notice.text);
            self.notice = Some(notice);
            self.notice_passes = true;
        }
    }

    fn fail_save(&mut self, notice: Notice) {
        self.save_failure = Some(notice.clone());
        self.set_notice(notice);
    }

    fn clear_save_failure(&mut self) {
        if let Some(failure) = self.save_failure.take()
            && self.notice.as_ref() == Some(&failure)
        {
            self.notice = None;
        }
    }

    pub fn drag_blocked(&self) -> bool {
        self.drag_blocking.is_blocked()
    }

    #[cfg(test)]
    pub fn block_drag(&mut self, limits: Vec<ConstraintId>) {
        self.dragged(Polled {
            blocked: Some(Blocking::By(limits)),
            ..Polled::default()
        });
    }

    pub fn drag_limits(&self, feature: FeatureId) -> Option<String> {
        let sketch = self.editor.document().feature(feature)?.kind.sketch()?;
        named_constraints(sketch, self.drag_blocking.limits())
    }

    pub fn conflict_remedies(&self, feature: FeatureId) -> Option<ConstraintRemedies> {
        let FeatureState::Failed(error) = &self.evaluation.feature(feature)?.state else {
            return None;
        };
        ConstraintRemedies::of(feature, error.constraints.clone())
    }

    pub fn sketch_conflict(&self, feature: FeatureId) -> Option<String> {
        let FeatureState::Failed(error) = &self.evaluation.feature(feature)?.state else {
            return None;
        };
        let sketch = self.editor.document().feature(feature)?.kind.sketch()?;
        named_constraints(sketch, &error.constraints)
    }

    pub fn recorded_notices(&self) -> impl Iterator<Item = &RecordedNotice> {
        self.recorded_notices.iter()
    }

    pub fn revision(&self) -> u64 {
        self.revision_offset + self.editor.revision()
    }

    pub fn session(&self) -> u64 {
        self.revision_offset
    }

    pub fn settled_sketch(&self, feature: FeatureId) -> Option<&Sketch> {
        self.settled_result(feature).map(|result| &result.geometry)
    }

    pub fn settled_solution(&self, feature: FeatureId) -> Option<&SketchSolution> {
        self.settled_result(feature).map(|result| &result.solution)
    }

    pub fn settled_sketch_result(&self, feature: FeatureId) -> Option<Arc<FeatureResult>> {
        self.settled_feature_result(feature)
            .filter(|result| result.sketch().is_some())
            .cloned()
    }

    fn settled_result(&self, feature: FeatureId) -> Option<&SketchResult> {
        self.settled_feature_result(feature)?.sketch()
    }

    fn settled_feature_result(&self, feature: FeatureId) -> Option<&Arc<FeatureResult>> {
        if self.status != RecomputeStatus::UpToDate {
            return None;
        }

        let status = self.evaluation.feature(feature)?;

        if status.state != FeatureState::UpToDate {
            return None;
        }
        status.result.as_ref()
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn last_seen_on_disk(&self) -> Option<&FileDigest> {
        self.on_disk.as_ref()
    }

    pub fn confirmed_disk_stamp(&self) -> Option<&DiskStamp> {
        self.disk_stamp.as_ref()
    }

    pub fn confirm_disk_stamp(&mut self, stamp: Option<DiskStamp>) {
        self.disk_stamp = stamp;
    }

    pub fn display_name(&self) -> String {
        display_name(self.path())
    }

    pub fn display_label(&self) -> Cow<'_, str> {
        display_label(self.path())
    }

    pub fn proposed_stem(&self) -> String {
        if let Some(stem) = self.path().and_then(Path::file_stem) {
            return stem.to_string_lossy().into_owned();
        }

        let titled = file_name_stem(&self.document().properties().title);
        if titled.is_empty() {
            UNTITLED.to_owned()
        } else {
            titled
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn saved_version(&self) -> Result<&Document, SavedVersionError> {
        if self.path.is_none() {
            return Err(SavedVersionError::NeverSaved);
        }

        if !self.dirty {
            return Err(SavedVersionError::NoChangesSinceSaved);
        }
        self.saved.as_ref().ok_or(SavedVersionError::Unknown)
    }

    pub fn is_empty_and_untitled(&self) -> bool {
        self.path.is_none() && self.document().same_content(&Document::default())
    }

    pub fn unprotected(&self) -> Option<&JournalFailure> {
        self.unprotected.as_ref()
    }

    pub fn is_saving(&self) -> bool {
        self.pending_save.is_some()
    }

    pub fn mesh_before(&mut self, feature: Option<FeatureId>, ghosted: &[FeatureId]) {
        if self
            .draft
            .as_ref()
            .is_some_and(|draft| Some(draft.feature) != feature)
        {
            self.drop_draft();
        }

        let drafted = self
            .draft_bodies()
            .into_iter()
            .map(|(_, result)| result)
            .collect();
        let ShownWhileOpen { mut open, clipping } = feature
            .map_or_else(Default::default, |feature| {
                self.shown_while_open(feature, drafted)
            });

        open.extend(
            ghosted
                .iter()
                .filter_map(|ghost| self.evaluation.body_before(*ghost).cloned()),
        );
        self.mesh_requested.retain(|requested| {
            open.iter()
                .chain(clipping.iter().map(|(cut, _)| cut))
                .any(|result| Arc::ptr_eq(result, requested))
        });
        self.shown_before = open.clone();

        let Some(named) = feature.or_else(|| ghosted.first().copied()) else {
            return;
        };
        let name = self
            .document()
            .feature(named)
            .map_or_else(String::new, |feature| feature.name.clone());

        for (cut, within) in clipping {
            if self
                .mesh_requested
                .iter()
                .any(|requested| Arc::ptr_eq(requested, &cut))
            {
                continue;
            }

            let sent = self.recomputer.as_ref().is_some_and(|recomputer| {
                recomputer
                    .mesh_within(Arc::clone(&cut), within, name.clone())
                    .is_ok()
            });

            if sent {
                self.mesh_requested.push(cut);
            }
        }

        for result in open {
            if result.solid().is_none_or(|solid| solid.is_meshed()) {
                self.display
                    .meshing
                    .request(&result, || (self.services.make_waker)());
                continue;
            }

            let requested = self
                .mesh_requested
                .iter()
                .any(|requested| Arc::ptr_eq(requested, &result));

            if requested {
                continue;
            }

            let sent = self.recomputer.as_ref().is_some_and(|recomputer| {
                recomputer.mesh(Arc::clone(&result), name.clone()).is_ok()
            });

            if sent {
                self.mesh_requested.push(result);
            }
        }
    }

    fn shown_while_open(
        &self,
        feature: FeatureId,
        drafted: Vec<Arc<FeatureResult>>,
    ) -> ShownWhileOpen {
        let document = self.document();
        let draft = self
            .draft
            .as_ref()
            .and_then(|draft| Some((draft.evaluation.as_ref()?, draft.feature)));
        let cuts = draft
            .map(|(evaluation, drafted)| (evaluation, evaluation.cuts(drafted)))
            .into_iter()
            .chain(iter::once((
                &self.evaluation,
                self.evaluation.cuts(feature),
            )));
        let mut open: Vec<Arc<FeatureResult>> = self
            .evaluation
            .body_before(feature)
            .cloned()
            .into_iter()
            .collect();
        let mut clipping = Vec::new();

        for (evaluation, cut) in
            cuts.flat_map(|(evaluation, cuts)| cuts.iter().map(move |cut| (evaluation, cut)))
        {
            let within = bodies::clipping_body(document, evaluation, feature, cut);
            match bodies::shown_cut(cut, within.is_some()) {
                ShownCut::Shown(shown) => open.push(Arc::clone(shown)),
                ShownCut::Hidden => {}

                ShownCut::Clipping => {
                    clipping.extend(within.map(|within| (Arc::clone(cut), Arc::clone(within))))
                }
            }
        }

        open.extend(drafted);
        ShownWhileOpen { open, clipping }
    }

    pub fn request_regions(&mut self, sketch: Option<FeatureId>) {
        let current = sketch
            .and_then(|feature| self.evaluation.feature(feature))
            .and_then(|status| status.result.clone())
            .filter(|result| result.sketch().is_some());

        if let Some(requested) = self.regions_requested.take() {
            if requested
                .sketch()
                .is_some_and(|result| result.regions().is_some())
            {
                self.display.sketches.regions_arrived();
            } else if current
                .as_ref()
                .is_some_and(|current| Arc::ptr_eq(current, &requested))
            {
                self.regions_requested = Some(requested);
                return;
            }
        }

        let Some(result) = current else {
            return;
        };

        if result
            .sketch()
            .is_none_or(|sketch| sketch.regions().is_some())
        {
            return;
        }

        let sent = self
            .recomputer
            .as_ref()
            .is_some_and(|recomputer| recomputer.regions(Arc::clone(&result)).is_ok());

        if sent {
            self.regions_requested = Some(result);
        }
    }

    pub fn draft_bodies(&self) -> Vec<(FeatureId, Arc<FeatureResult>)> {
        let Some(draft) = self.draft.as_ref() else {
            return Vec::new();
        };
        let Some(evaluation) = draft.evaluation.as_ref() else {
            return Vec::new();
        };
        let own = self
            .document()
            .feature(draft.feature)
            .and_then(Feature::body);

        evaluation
            .bodies()
            .filter_map(|(body, _)| {
                let drafted = evaluation.body_result(body)?;
                let unchanged = self
                    .evaluation
                    .body_result(body)
                    .is_some_and(|shown| Arc::ptr_eq(shown, drafted));

                (Some(body) == own || !unchanged).then(|| (body, Arc::clone(drafted)))
            })
            .collect()
    }

    pub fn draft_kind(&self, feature: FeatureId) -> Option<&FeatureKind> {
        let draft = self
            .draft
            .as_ref()
            .filter(|draft| draft.feature == feature)?;
        Some(&draft.kind)
    }

    pub fn draft_transaction(&self, feature: FeatureId) -> Option<&Transaction> {
        self.draft
            .as_ref()
            .filter(|draft| draft.feature == feature)
            .map(|draft| &draft.transaction)
    }

    pub fn shown_parameters(&self, feature: FeatureId) -> &ParameterValues {
        self.draft
            .as_ref()
            .filter(|draft| draft.feature == feature)
            .map_or(&self.parameters, |draft| &draft.parameters)
    }

    pub fn draft_evaluation_of(&self, feature: FeatureId) -> Option<&Evaluation> {
        self.draft
            .as_ref()
            .filter(|draft| draft.feature == feature)?
            .evaluation
            .as_ref()
    }

    pub fn draft_generation(&self) -> u64 {
        self.drafts
    }

    pub fn sketch_bounds(&self, sketch: &Feature) -> Option<Aabb> {
        self.display
            .sketches
            .bounds(&self.evaluation, sketch, scene::sketch_points_bounds)
    }

    pub fn draft_failure(&self, feature: FeatureId) -> Option<&FeatureError> {
        let draft = self
            .draft
            .as_ref()
            .filter(|draft| draft.feature == feature)?;
        let status = draft.evaluation.as_ref()?.feature(feature)?;
        if let FeatureState::Failed(error) = &status.state {
            Some(error)
        } else {
            None
        }
    }

    pub fn draft_cuts(&self) -> Option<&[Arc<FeatureResult>]> {
        let draft = self.draft.as_ref()?;
        Some(draft.evaluation.as_ref()?.cuts(draft.feature))
    }

    pub fn take_file_events(&mut self) -> Vec<FileEvent> {
        std::mem::take(&mut self.file_events)
    }

    pub fn perform(&mut self, action: Action) {
        let changed = match action {
            Action::Apply(transaction) => {
                let label = transaction.label().to_owned();
                let entry =
                    (!transaction.is_empty()).then(|| JournalEntry::Apply(transaction.clone()));
                self.editor
                    .apply(transaction)
                    .map(|changed| entry.filter(|_| changed))
                    .map_err(|error| format!("{label}: {error}"))
            }

            Action::Undo => {
                let entry = self.editor.next_undo().cloned().map(JournalEntry::Undo);
                self.editor
                    .undo()
                    .map(|undone| undone.and(entry))
                    .map_err(|error| history_failure("undo", &error))
            }

            Action::Redo => {
                let entry = self.editor.next_redo().cloned().map(JournalEntry::Redo);
                self.editor
                    .redo()
                    .map(|redone| redone.and(entry))
                    .map_err(|error| history_failure("redo", &error))
            }

            Action::Recompute => {
                self.recompute(Retry::Failures);
                Ok(None)
            }

            Action::CancelRecompute => {
                if let Some(recomputer) = &mut self.recomputer {
                    recomputer.cancel();
                }
                Ok(None)
            }

            Action::StopPreparingBodies => {
                self.display.meshing.stop();
                Ok(None)
            }

            Action::PrepareStoppedBodies => {
                let make_waker = &self.services.make_waker;

                self.display.meshing.resume(|| make_waker());
                Ok(None)
            }

            Action::ShowThreadsAsCosmetic(cosmetic) => {
                if cosmetic != self.threads_cosmetic {
                    self.threads_cosmetic = cosmetic;
                    self.recompute(Retry::Nothing);
                    self.resubmit_draft();
                }

                self.set_notice(Notice::info(if cosmetic {
                    THREADS_COSMETIC_ON
                } else {
                    THREADS_COSMETIC_OFF
                }));
                Ok(None)
            }

            Action::DismissNotice => {
                self.notice = None;
                Ok(None)
            }

            Action::Inform(notice) => {
                self.set_notice(notice);
                Ok(None)
            }

            Action::ApplyTold { transaction, told } => {
                let back = StepBack {
                    since: self.undo_mark(),
                    session: self.session(),
                };

                self.perform(Action::Apply(transaction));

                if self.holds(back) {
                    self.set_notice(told.offering(NoticeAction::UndoStep(back)));
                }
                Ok(None)
            }

            Action::UndoStep(back) => {
                self.undo_step(back);
                Ok(None)
            }

            Action::Drag(command) => {
                self.drag(command);
                Ok(None)
            }

            Action::Trial(trial) => {
                self.try_constraints(trial);
                Ok(None)
            }

            Action::MeasureDimension(measuring) => {
                self.measure_dimension(measuring);
                Ok(None)
            }

            Action::Queue(queued) => {
                self.hold(*queued);
                Ok(None)
            }

            Action::DropQueued => {
                self.queued.let_go();
                Ok(None)
            }

            Action::Paste(request) => {
                self.start_paste(*request);
                Ok(None)
            }

            Action::CancelPaste => {
                if self.pastes.cancel() {
                    self.set_notice(Notice::info(pasting::STOPPED));
                }
                Ok(None)
            }

            Action::Outline(request) => {
                self.start_outline(*request);
                Ok(None)
            }

            Action::CancelOutline => {
                if self.outlines.cancel() {
                    self.set_notice(Notice::info(outlining::STOPPED));
                }
                Ok(None)
            }

            Action::Preview { feature, draft } => {
                self.preview(feature, draft);
                Ok(None)
            }

            Action::File(command) => {
                log::warn!("{command:?} reached the model instead of the file workflow");
                Ok(None)
            }

            Action::Editing(command) => {
                log::warn!("{command:?} reached the model instead of the sketch editor");
                Ok(None)
            }

            Action::Preferences(command) => {
                log::warn!("{command:?} reached the model instead of the preferences");
                Ok(None)
            }

            Action::Cloud(command) => {
                log::warn!("{command:?} reached the model instead of the cloud service");
                Ok(None)
            }

            Action::Assistant(command) => {
                log::warn!("{command:?} reached the model instead of the AI assistant");
                Ok(None)
            }

            Action::Filter(filter) => {
                log::warn!("{filter:?} reached the model instead of the viewport");
                Ok(None)
            }

            Action::SketchFilter(filter) => {
                log::warn!("{filter:?} reached the model instead of the viewport");
                Ok(None)
            }

            command @ (Action::SetLasso(_)
            | Action::SetPaint(_)
            | Action::SetSelectThrough(_)
            | Action::Isolate(_)
            | Action::ExitIsolate) => {
                log::warn!("{command:?} reached the model instead of the viewport");
                Ok(None)
            }

            Action::Select(chosen) => {
                log::warn!("selecting {chosen:?} reached the model instead of the viewport");
                Ok(None)
            }

            command @ (Action::StopUploading | Action::ResumeUploading) => {
                log::warn!("{command:?} reached the model instead of the viewport");
                Ok(None)
            }
        };
        match changed {
            Ok(Some(entry)) => self.changed(entry),
            Ok(None) => {}
            Err(message) => self.set_notice(Notice::error(message)),
        }
    }

    pub fn base(&self) -> SessionBase {
        SessionBase {
            base: self.editor.base(),
            session: self.session(),
        }
    }

    pub fn commit(&mut self, session: u64, prepared: Prepared) -> Result<(), Stale> {
        if session != self.session() {
            return Err(Stale);
        }

        let transaction = self.editor.commit(prepared)?;

        if !transaction.is_empty() {
            self.changed(JournalEntry::Apply(transaction));
        }
        Ok(())
    }

    fn drag(&mut self, command: DragCommand) {
        let polled = self.with_drag_start(|dragging, start| dragging.perform(command, start));

        self.dragged(polled);
    }

    fn resume_drags(&mut self) -> bool {
        let polled = self.with_drag_start(SketchDragging::resume);

        self.dragged(polled)
    }

    fn with_drag_start(
        &mut self,
        act: impl FnOnce(&mut SketchDragging, &drag_solver::Start<'_>) -> Polled,
    ) -> Polled {
        let revision = self.revision();
        let shown = |feature| {
            let owner = self.editor.document().feature(feature)?;
            let shown = self.display.sketches.get(&self.evaluation, owner)?;
            Some(Arc::new(Sketch::clone(&shown)))
        };
        let wake = || (self.services.make_waker)();

        let start = drag_solver::Start {
            revision,
            parameters: &self.parameters,
            shown: &shown,
            wake: &wake,
        };
        act(&mut self.display.dragging, &start)
    }

    #[cfg(test)]
    pub fn is_dragging(&self) -> bool {
        self.display.dragging.is_dragging()
    }

    pub fn abandon_held_drag(&mut self) {
        if self.display.dragging.cancel_held() {
            self.drag_blocking = Blocking::Clear;
            self.display.sketches.stop_showing_dragged();
        }
    }

    fn dragged(&mut self, polled: Polled) -> bool {
        let Polled {
            shown,
            finished,
            abandoned,
            blocked,
        } = polled;
        let cue_changed = blocked
            .as_ref()
            .is_some_and(|blocked| *blocked != self.drag_blocking);

        let changed = shown.is_some() || finished.is_some() || abandoned || cue_changed;

        if let Some(blocked) = blocked {
            self.drag_blocking = blocked;
        }

        if abandoned || finished.is_some() {
            self.drag_blocking = Blocking::Clear;
        }

        if abandoned {
            self.display.sketches.stop_showing_dragged();
        }

        if let Some((feature, sketch)) = shown {
            self.display.sketches.show_dragged(feature, sketch);
        }
        match finished {
            Some(finished) => {
                self.commit_drag(finished);
                self.resume_drags() || changed
            }

            None => changed,
        }
    }

    fn commit_drag(&mut self, finished: Finished) {
        let Finished {
            feature,
            label,
            revision,
            sketch,
            join,
            posing,
        } = finished;

        if revision != self.revision() {
            self.display.sketches.stop_showing_dragged();
            self.set_notice(Notice::warning(format!(
                "{label} was not applied, because the model changed while it was being solved; \
                 drag again."
            )));
            return;
        }

        let Some(sketch) = sketch else {
            self.display.sketches.stop_showing_dragged();

            let reason = match self.sketch_conflict(feature) {
                Some(conflict) => format!(
                    "the sketch's constraints conflict ({conflict}); remove or turn one of them off \
                     first"
                ),
                None => "the sketch could not be solved with it moved there".to_owned(),
            };

            let notice = Notice::warning(format!("{label} did nothing, because {reason}."));

            self.set_notice(match self.conflict_remedies(feature) {
                Some(remedies) => notice.offering(NoticeAction::Remedies(remedies)),
                None => notice,
            });
            return;
        };
        let kept = sketch_drag::kept_notice(&label, &sketch_drag::kept(&sketch, &posing));
        let document = self.editor.document();
        let mut transaction = document.transaction(label);

        let posed: Vec<EntityId> = posing.iter().filter_map(posed_item).collect();

        transaction.settle_sketch(feature, &sketch);
        transaction.settle_sketch_items(feature, &sketch, &posed);

        let constraints = join
            .map(|join| reached_with_body(document, feature, &sketch, join, &mut transaction))
            .unwrap_or_default();

        for constraint in constraints {
            transaction.add_sketch_constraint(feature, constraint);
        }

        let transaction = transaction.finish();

        if transaction.is_empty() {
            self.display.sketches.stop_showing_dragged();
            return;
        }

        let before = self.revision();

        self.perform(Action::Apply(transaction));
        if self.revision() != before {
            if let Some(kept) = kept {
                self.set_notice(Notice::info(kept));
            }

            self.display.sketches.show_dragged(feature, sketch);
            self.display.sketches.hold_dragged_until(self.revision());
        } else {
            self.display.sketches.stop_showing_dragged();
        }
    }

    fn changed(&mut self, entry: JournalEntry) {
        self.hold_draft();
        self.display.sketches.forget();
        self.display.sketches.stop_showing_dragged();
        self.notice.take_if(|notice| !notice.outlasts_edits);
        self.record(entry);
        self.dirty = self.differs_from_saved();
        self.parameters = ParameterValues::evaluate(self.editor.document());
        self.parameters.take_readings(&self.evaluation.parameters);
        self.recompute(Retry::Nothing);
    }

    pub fn poll(&mut self) -> bool {
        let recomputed = self.poll_recompute();
        let revision = self.revision();

        self.pictures.want(
            self.editor.document(),
            revision,
            self.services.make_waker.as_ref(),
        );

        let decoded = self.pictures.poll();
        recomputed | self.settle_held_draft() | decoded
    }

    pub fn pictures(&self) -> &ImageTextures {
        &self.pictures
    }

    pub fn pictures_mut(&mut self) -> &mut ImageTextures {
        &mut self.pictures
    }

    fn try_constraints(&mut self, trial: ConstraintTrial) {
        let failed_now = self.evaluation_is_current()
            && matches!(
                self.evaluation
                    .feature(trial.feature)
                    .map(|status| &status.state),
                Some(FeatureState::Failed(_))
            );
        let solved_before = !failed_now;

        if !solved_before || trial.touched.is_empty() {
            self.perform(Action::Apply(trial.transaction));
            return;
        }

        if self.trials.is_running() {
            let title = trial.transaction.label().to_owned();

            self.hold(Queued::new(
                Rerun::Trial(Box::new(trial)),
                title,
                Pending::ConstraintCheck,
            ));
            return;
        }

        let wake = (self.services.make_waker)();
        let revision = self.revision();

        let verdict = self
            .trials
            .start(trial, self.editor.document(), revision, wake);

        self.judged(verdict);
    }

    fn measure_dimension(&mut self, measuring: Box<Measuring>) {
        if measuring.awaits_settling() {
            let title = measuring.label();
            let queued = Queued::new(Rerun::Dimension(measuring), title, Pending::SketchShown);

            self.hold(queued);
            return;
        }

        let wake = (self.services.make_waker)();
        let revision = self.revision();

        let verdict = self.trials.measure(measuring, revision, wake);

        self.judged(verdict);
    }

    pub fn measure_settled_dimension(&mut self, measuring: Box<Measuring>) {
        match measuring.refreshed(self) {
            Some(refreshed) => self.measure_dimension(Box::new(refreshed)),

            None => {
                let title = measuring.label();
                let queued = Queued::new(Rerun::Dimension(measuring), title, Pending::SketchShown);

                self.set_notice(Notice::warning(queued.refusal(self.status)));
            }
        }
    }

    pub fn take_entered_dimension(&mut self) -> Option<EnteredDimension> {
        self.entered_dimension.take()
    }

    fn measured(&mut self, measuring: &Measuring, determined: &[bool]) {
        let added = measuring.added(self, determined);
        let before = self.revision();
        let driving = added.driving();
        let referenced = !added.references.is_empty();

        self.perform(Action::Apply(added.transaction));
        self.queued.follow(before, self.revision());

        if referenced {
            self.set_notice(Notice::info(sketch_toolbar::REFERENCE_ADDED));
        }

        self.entered_dimension = driving.map(|constraint| EnteredDimension {
            feature: measuring.feature(),
            constraint,
            entry: measuring.entry(),
        });
    }

    fn judged(&mut self, verdict: Option<Verdict>) -> bool {
        match verdict {
            Some(Verdict::Measured {
                measuring,
                determined,
            }) => self.measured(&measuring, &determined),

            Some(Verdict::Apply(transaction)) => {
                let before = self.revision();

                self.perform(Action::Apply(transaction));
                self.queued.follow(before, self.revision());
            }

            Some(Verdict::Refuse(reason)) => {
                let notice = Notice::warning(reason.to_string());

                self.set_notice(match reason.remedies() {
                    Some(remedies) => notice.offering(NoticeAction::Remedies(remedies)),
                    None => notice,
                });
            }

            Some(Verdict::Outdated { label, intent }) => {
                self.set_notice(Notice::warning(format!(
                    "“{label}” was not applied, because the model changed while it was being \
                     checked; {}.",
                    intent.again()
                )));
            }

            None => return false,
        }
        true
    }

    fn start_paste(&mut self, request: PasteRequest) {
        let wake = (self.services.make_waker)();
        let target = PasteTarget {
            document: self.editor.document(),
            revision: self.revision(),
            threads_cosmetic: self.threads_cosmetic,
            worker: self.recomputer.as_ref(),
        };

        if let Err(refusal) = self.pastes.start(request, target, wake) {
            self.set_notice(Notice::warning(refusal.to_string()));
        }
    }

    fn pasting_finished(&mut self, finished: Option<PasteFinished>) -> bool {
        match finished {
            None => return false,
            Some(PasteFinished::Outdated(request)) => self.start_paste(*request),
            Some(PasteFinished::Cancelled) => self.set_notice(Notice::info(pasting::STOPPED)),
            Some(PasteFinished::Planned(Planned::Refused(notice))) => self.set_notice(notice),

            Some(PasteFinished::Planned(Planned::Paste {
                transaction,
                pasted,
                notice,
            })) => {
                self.perform(Action::Apply(transaction));

                if let Some(notice) = notice {
                    self.set_notice(notice);
                }

                self.pastes_finished += 1;
                self.pasted = Some(PastedFeatures {
                    serial: self.pastes_finished,
                    features: pasted,
                });
            }
        }
        true
    }

    fn start_outline(&mut self, request: OutlineRequest) {
        let wake = (self.services.make_waker)();

        if let Err(refusal) = self.outlines.start(request, self.revision(), wake) {
            self.set_notice(Notice::warning(format!("{refusal}.")));
        }
    }

    fn outlining_finished(&mut self, finished: Option<OutlineFinished>) -> bool {
        let actions = match finished {
            None => return false,

            Some(OutlineFinished::Cancelled) => {
                self.set_notice(Notice::info(outlining::STOPPED));
                return true;
            }

            Some(OutlineFinished::Refused(refusal)) => projecting::projected(Err(refusal)),
            Some(OutlineFinished::Worked { request, pieces }) => projecting::projected(
                projecting::outline_projection(self.document(), &request, pieces),
            ),
        };

        for action in actions {
            self.perform(action);
        }
        true
    }

    pub fn outlining(&self) -> Option<&str> {
        self.outlines.name()
    }

    pub fn is_outlining(&self) -> bool {
        self.outlines.is_running()
    }

    #[cfg(test)]
    pub fn hold_outlines(&mut self, hold: crate::bodies::Hold) {
        self.outlines.hold_on_a_thread(hold);
    }

    pub fn is_pasting(&self) -> bool {
        self.pastes.is_running()
    }

    pub fn paste_progress(&self) -> Option<PasteProgress> {
        self.pastes.progress()
    }

    pub fn pasted(&self) -> Option<&PastedFeatures> {
        self.pasted.as_ref()
    }

    #[cfg(test)]
    pub fn hold_pastes(&mut self, held: bool) {
        self.pastes.hold(held);
    }

    #[cfg(test)]
    pub fn finish_pasting(&mut self) {
        let finished = self.pastes.wait(self.revision());

        self.pasting_finished(finished);
    }

    pub fn is_checking_constraints(&self) -> bool {
        self.trials.is_running()
    }

    fn awaits(&self, awaited: Awaited) -> bool {
        match awaited {
            Awaited::Recompute => matches!(self.status, RecomputeStatus::Running { .. }),
            Awaited::ConstraintCheck => self.trials.is_running(),
        }
    }

    fn hold(&mut self, queued: Queued) {
        if self.awaits(queued.awaited()) {
            self.queued.hold(queued, self.session(), self.revision());
        } else {
            self.set_notice(Notice::warning(queued.refusal(self.status)));
        }
    }

    pub fn queued(&self) -> Option<&Queued> {
        self.queued.current(self.session(), self.revision())
    }

    pub fn take_due(&mut self) -> Option<Rerun> {
        let recomputing = self.awaits(Awaited::Recompute);
        let checking = self.awaits(Awaited::ConstraintCheck);
        let (session, revision) = (self.session(), self.revision());
        self.queued
            .take_due(session, revision, |awaited| match awaited {
                Awaited::Recompute => recomputing,
                Awaited::ConstraintCheck => checking,
            })
    }

    #[cfg(test)]
    pub fn hold_sketch_results(&mut self, held: bool) {
        self.display.dragging.hold_results(held);
        self.trials.hold(held);
    }

    #[cfg(test)]
    pub fn stop_storage_worker(&self) {
        if let Some(storage) = &self.storage {
            storage.stop();
        }
    }

    #[cfg(test)]
    pub fn refuse_storage_worker(&mut self, refused: bool) {
        self.storage_refused = refused;
    }

    #[cfg(test)]
    pub fn has_storage_worker(&self) -> bool {
        self.storage.is_some()
    }

    #[cfg(test)]
    pub fn unsaved_journal_entries(&self) -> usize {
        self.entries.len()
    }

    #[cfg(test)]
    pub fn hold_evaluations(&mut self, held: bool) {
        self.evaluations_held = held;
    }

    #[cfg(test)]
    pub fn finish_checking_constraints(&mut self) {
        let verdict = self.trials.wait(self.revision());

        self.judged(verdict);
    }

    fn poll_recompute(&mut self) -> bool {
        let verdict = self.trials.poll(self.revision());
        let judged = self.judged(verdict);
        let finished = self.pastes.poll(self.revision());

        let judged = self.pasting_finished(finished) | judged;
        let outlined = self.outlines.poll(self.revision());

        let judged = self.outlining_finished(outlined) | judged;
        let polled = self.display.dragging.poll();

        let stored =
            judged | self.poll_storage() | self.display.meshing.poll() | self.dragged(polled);
        let recomputed = self.poll_recomputer();
        stored | recomputed | self.take_draft_result()
    }

    fn poll_recomputer(&mut self) -> bool {
        let Some(recomputer) = self.recomputer.as_mut().filter(|_| !self.evaluations_held) else {
            return false;
        };
        match recomputer.poll() {
            Ok(Some(update)) if update.revision < self.revision_offset => false,

            Ok(Some(update)) => {
                if update.revision == self.revision() {
                    self.status = match update.outcome {
                        Outcome::FeaturesDone => self.status,
                        Outcome::Finished => RecomputeStatus::UpToDate,
                        Outcome::Cancelled => RecomputeStatus::Cancelled,
                        Outcome::Failed => RecomputeStatus::Stopped,
                    };
                }

                self.evaluation = update.evaluation;
                self.evaluation_generation += 1;
                self.evaluated_revision = Some(update.revision);

                if update.revision == self.revision() {
                    let before = self.revision();

                    if self.editor.follow_readings(&self.evaluation) {
                        self.dirty = self.dirty && self.differs_from_saved();
                        self.evaluated_revision = Some(self.revision());
                        self.queued.follow_readings(before, self.revision());
                    }
                }

                self.parameters.take_readings(&self.evaluation.parameters);
                self.display.sketches.forget();
                self.display
                    .sketches
                    .evaluated(update.revision, &self.evaluation);
                self.mesh_bodies();
                true
            }

            Ok(None) => false,

            Err(error) => {
                log::error!("{error}");
                self.recomputer = None;
                self.status = RecomputeStatus::Stopped;
                true
            }
        }
    }

    pub fn save_to(&mut self, path: PathBuf) {
        self.send_save(path, false);
    }

    pub fn save_replacing_outside_changes(&mut self, path: PathBuf) {
        self.send_save(path, true);
    }

    fn send_save(&mut self, path: PathBuf, replace_outside_changes: bool) {
        if self.is_saving() {
            self.set_notice(Notice::warning(
                "The model is still being saved. Save again once that has finished to keep \
                 what changed since.",
            ));
            return;
        }

        if self.storage.is_none() {
            self.start_storage(None, None);
        }

        if self.storage.is_none() {
            self.save_without_worker(path, replace_outside_changes);
            return;
        }

        let preview = self
            .save_previews
            .request(self.revision(), self.evaluation.bodies().next().is_some());
        let request = self.save_request(path.clone(), replace_outside_changes, preview);
        let pending = self.pending(&request);

        let sent = self
            .storage
            .as_ref()
            .is_some_and(|storage| storage.save(request).is_ok());

        if sent {
            self.pending_save = Some(pending);
            return;
        }

        self.restart_storage();
        if self.storage.is_none() {
            self.save_without_worker(path, replace_outside_changes);
        } else {
            self.fail_save(Notice::failure(
                "Could not save, because the background writer stopped. Try saving again.",
            ));
            self.file_events.push(FileEvent::SaveFailed);
        }
    }

    fn save_request(
        &mut self,
        path: PathBuf,
        replace_outside_changes: bool,
        preview: Option<PreviewSlot>,
    ) -> SaveRequest {
        let ticket = self.next_ticket;

        self.next_ticket += 1;
        SaveRequest {
            ticket,
            document: self.editor.document().clone(),
            keep_original: self.keep_original,
            label: self.editor.undo_label().map(str::to_owned),
            retention: self.retention,
            path,
            replace_outside_changes,
            preview,
        }
    }

    fn pending(&self, request: &SaveRequest) -> PendingSave {
        PendingSave {
            ticket: request.ticket,
            document: request.document.clone(),
            entries: self.entries.len(),
        }
    }

    fn save_without_worker(&mut self, path: PathBuf, replace_outside_changes: bool) {
        log::warn!("saving on the interface thread, because the storage worker could not start");

        let request = self.save_request(path, replace_outside_changes, None);

        self.pending_save = Some(self.pending(&request));

        let report = caditor_file::save_without_worker(
            &self.services.storage,
            self.path.as_deref(),
            self.on_disk.as_ref(),
            request,
        );
        let slowly = match &report {
            Report::Saved {
                path,
                backup,
                dropped_for_size,
                ..
            } => Some(saved_slowly_notice(
                path,
                backup.as_deref(),
                *dropped_for_size,
            )),
            _ => None,
        };

        self.handle_report(report);

        if let Some(notice) = slowly {
            self.set_notice(notice);
        }
    }

    pub fn draw_previews_on_save(&mut self) {
        self.save_previews.enable();
    }

    pub fn take_preview_job(&mut self) -> Option<PreviewDrawing> {
        let revision = self.revision();
        self.save_previews.take(revision)
    }

    pub fn preview_drawn(&mut self, drawing: PreviewDrawing, rows: Result<ReadPixels, ImageError>) {
        let revision = self.revision();

        self.save_previews.drawn(revision, drawing, rows);
    }

    pub fn keep_version(&mut self, request: KeepRequest) -> bool {
        let sent = self
            .storage
            .as_ref()
            .is_some_and(|storage| storage.keep_version(request).is_ok());

        if !sent {
            self.set_notice(Notice::failure(
                "Could not change the version, because the background writer stopped. Try again.",
            ));
        }
        sent
    }

    pub fn replace(
        &mut self,
        document: Document,
        path: Option<PathBuf>,
        on_disk: Option<FileDigest>,
        damaged: bool,
    ) {
        self.switch_to(
            Session {
                editor: Editor::new(document.clone()),
                saved: Some(document.clone()),
                journal_base: document,
                folded: 0,
                path,
                on_disk,
                keep_original: damaged,
            },
            Vec::new(),
            None,
        );
    }

    pub fn restore(&mut self, recovered: Recovered) {
        let Recovered {
            journal,
            file,
            on_disk,
            loaded_with_problems,
            base,
            folded,
            entries,
            editor,
            ..
        } = recovered;

        self.switch_to(
            Session {
                editor,
                saved: (folded == 0).then(|| base.clone()),
                journal_base: base,
                folded,
                path: file,
                on_disk,
                keep_original: loaded_with_problems,
            },
            entries,
            Some(journal),
        );
    }

    pub fn flush_journal(&self, timeout: Duration) -> bool {
        let flusher = self.services.panic_flush.lock().clone();
        flusher.is_some_and(|flusher| flusher.flush(timeout))
    }

    pub fn storage_handover(&self) -> Option<Handover> {
        self.storage.as_ref().map(Storage::handover)
    }

    pub fn close(&mut self) -> Option<Closing> {
        self.queued.let_go();
        *self.services.panic_flush.lock() = None;
        self.storage.take().map(|storage| storage.close(true))
    }

    pub fn resume_storage(&mut self) {
        if self.storage.is_none() {
            self.start_storage(None, None);
        }
    }

    fn switch_to(
        &mut self,
        session: Session,
        entries: Vec<JournalEntry>,
        replaces: Option<PathBuf>,
    ) {
        let predecessor = self.storage.take().map(|storage| storage.close(true));

        self.trials.cancel();
        self.entered_dimension = None;
        self.pastes.cancel();
        self.outlines.cancel();
        self.pasted = None;
        self.revision_offset = self.revision() + 1;
        self.editor = session.editor;
        self.saved = session.saved;
        self.journal_base = session.journal_base;
        self.folded = session.folded;
        self.dirty = self.differs_from_saved();
        self.path = session.path;
        self.on_disk = session.on_disk;
        self.disk_stamp = None;
        self.entries = entries;
        self.keep_original = session.keep_original;
        self.unprotected = None;
        self.pending_save = None;
        self.notice = None;
        self.save_failure = None;
        self.parameters = ParameterValues::evaluate(self.editor.document());
        self.evaluation = Evaluation::default();
        self.evaluation_generation += 1;
        self.evaluated_revision = None;
        self.display.sketches.forget();
        self.display.dragging.cancel();
        self.drag_blocking = Blocking::Clear;
        self.display.sketches.stop_showing_dragged();
        self.shown_before.clear();
        self.mesh_requested.clear();

        if let Some(recomputer) = &mut self.recomputer
            && let Err(error) = recomputer.forget()
        {
            log::error!("{error}");
            self.recomputer = None;
        }

        self.mesh_bodies();
        self.start_storage(replaces, predecessor);
        self.recompute(Retry::Nothing);
    }

    fn mesh_bodies(&mut self) {
        let shown: Vec<Arc<FeatureResult>> = self
            .evaluation
            .bodies()
            .filter_map(|(body, _)| self.evaluation.body_result(body))
            .chain(&self.shown_before)
            .cloned()
            .collect();
        let kept: BTreeSet<*const FeatureResult> = shown.iter().map(Arc::as_ptr).collect();

        self.display
            .meshing
            .retain(|source| kept.contains(&Arc::as_ptr(source)));

        for source in &shown {
            self.display
                .meshing
                .request(source, || (self.services.make_waker)());
        }
    }

    fn start_storage(&mut self, replaces: Option<PathBuf>, after: Option<Closing>) {
        let start = Start {
            file: self.path.clone(),
            on_disk: self.on_disk.clone(),
            loaded_with_problems: self.keep_original,
            base: self.journal_base.clone(),
            folded: self.folded,
            entries: self.entries.clone(),
            replaces,
            after,
        };
        let wake = (self.services.make_waker)();
        match self.spawn_storage(start, wake) {
            Ok(storage) => {
                *self.services.panic_flush.lock() = Some(storage.flusher());
                self.storage = Some(storage);
                self.unprotected
                    .take_if(|failure| *failure == JournalFailure::WriterUnavailable);
            }

            Err(error) => {
                log::error!("could not start the storage worker: {error}");
                *self.services.panic_flush.lock() = None;
                self.unprotected = Some(JournalFailure::WriterUnavailable);
                self.set_notice(Notice::failure(
                    "Unsaved changes are not protected against a crash, because the background \
                     writer could not start. Save your work often.",
                ));
            }
        }
    }

    #[cfg(not(test))]
    fn spawn_storage(&self, start: Start, wake: impl Fn() + Send + 'static) -> io::Result<Storage> {
        Storage::spawn(self.services.storage.clone(), start, wake)
    }

    #[cfg(test)]
    fn spawn_storage(&self, start: Start, wake: impl Fn() + Send + 'static) -> io::Result<Storage> {
        if self.storage_refused {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        Storage::spawn(self.services.storage.clone(), start, wake)
    }

    fn record(&mut self, entry: JournalEntry) {
        self.entries.push(entry.clone());

        let recorded = self
            .storage
            .as_ref()
            .is_some_and(|storage| storage.record(entry).is_ok());

        if !recorded && self.storage.is_some() {
            self.restart_storage();
        }
    }

    fn restart_storage(&mut self) {
        log::error!("the storage worker stopped; starting a new one");

        let replaces = self
            .storage
            .take()
            .and_then(|storage| storage.untitled_journal().map(Path::to_path_buf));

        if self.pending_save.take().is_some() {
            self.set_notice(Notice::failure(
                "The save did not finish, because the background writer stopped. Try saving \
                 again.",
            ));
            self.file_events.push(FileEvent::SaveFailed);
        }

        self.unprotected = None;
        self.start_storage(replaces, None);
    }

    fn poll_storage(&mut self) -> bool {
        let Some(storage) = &self.storage else {
            return false;
        };
        let reports = match storage.poll() {
            Ok(reports) => reports,

            Err(_) => {
                self.restart_storage();
                return true;
            }
        };
        let any = !reports.is_empty();

        for report in reports {
            self.handle_report(report);
        }
        any
    }

    fn handle_report(&mut self, report: Report) {
        match report {
            Report::Saved {
                ticket,
                path,
                backup,
                dropped_for_size,
                digest,
                stamp,
            } => {
                if let Some(pending) = self
                    .pending_save
                    .take_if(|pending| pending.ticket == ticket)
                {
                    self.saved = Some(pending.document.clone());
                    self.journal_base = pending.document;
                    self.folded = 0;
                    self.entries
                        .drain(..pending.entries.min(self.entries.len()));
                }

                self.path = Some(path.clone());
                self.on_disk = Some(digest);
                self.disk_stamp = stamp;
                self.keep_original = false;
                self.dirty = self.differs_from_saved();
                self.clear_save_failure();

                if let Some(notice) = saved_notice(backup.as_deref(), dropped_for_size) {
                    self.set_notice(notice);
                }

                self.save_outcomes.push(SaveOutcome::Saved {
                    path: path.clone(),
                    backup,
                    dropped_for_size,
                });
                self.file_events.push(FileEvent::Saved(path));
            }

            Report::ChangedOnDisk { ticket, path } => {
                self.pending_save
                    .take_if(|pending| pending.ticket == ticket);
                self.save_outcomes
                    .push(SaveOutcome::ChangedOnDisk { path: path.clone() });
                self.file_events.push(FileEvent::ChangedOnDisk {
                    path,
                    session: self.session(),
                });
            }

            Report::VersionKept { path, .. } => {
                self.file_events.push(FileEvent::VersionKept(path));
            }

            Report::KeepFailed { path, error } => {
                self.set_notice(Notice::failure(format!(
                    "Could not change which versions of “{}” are kept: {error}.",
                    display_name(Some(&path))
                )));
                self.file_events.push(FileEvent::KeepFailed(path));
            }

            Report::SaveFailed {
                ticket,
                path,
                error,
            } => {
                self.pending_save
                    .take_if(|pending| pending.ticket == ticket);
                self.fail_save(Notice::failure(format!(
                    "Could not save “{}”: {error}. Use Save As to choose another location.",
                    display_name(Some(&path))
                )));
                self.save_outcomes.push(SaveOutcome::Failed { path, error });
                self.file_events.push(FileEvent::SaveFailed);
            }

            Report::JournalFailed { failure } => {
                self.set_notice(Notice::failure(format!(
                    "Unsaved changes are not protected against a crash: {failure}. caditor keeps \
                     trying; save your work to keep it safe."
                )));
                self.unprotected = Some(failure);
            }

            Report::JournalRestored => {
                self.unprotected = None;
                self.set_notice(Notice::success(
                    "Unsaved changes are protected against a crash again.",
                ));
            }

            Report::Rebased { entries, base } => {
                self.journal_base = base;
                self.folded = self.folded.saturating_add(entries);
                self.entries.drain(..entries.min(self.entries.len()));

                if let Some(pending) = &mut self.pending_save {
                    pending.entries = pending.entries.saturating_sub(entries);
                }
            }
        }
    }

    fn differs_from_saved(&self) -> bool {
        self.saved
            .as_ref()
            .is_none_or(|saved| !self.editor.document().same_content(saved))
    }

    fn recompute(&mut self, retry: Retry) {
        if self.recomputer.is_none() {
            match Recomputer::spawn(ModelEvaluator, (self.services.make_waker)()) {
                Ok(mut recomputer) => {
                    if let Err(error) = recomputer.set_mesh_quality(self.mesh_quality) {
                        log::error!("{error}");
                    }

                    self.recomputer = Some(recomputer);
                }

                Err(error) => {
                    log::error!("could not start the recompute worker: {error}");
                    self.status = RecomputeStatus::Stopped;
                    return;
                }
            }
        }

        let document = self.as_shown(self.editor.document().clone());
        let revision = self.revision();

        let submitted = self.recomputer.as_mut().map(|recomputer| match retry {
            Retry::Nothing => recomputer.submit(document, revision),
            Retry::Failures => recomputer.submit_retrying_failures(document, revision),
        });

        self.status = match submitted {
            Some(Ok(())) => RecomputeStatus::Running {
                since: Instant::now(),
            },

            Some(Err(error)) => {
                log::error!("{error}");
                self.recomputer = None;
                RecomputeStatus::Stopped
            }

            None => RecomputeStatus::Stopped,
        };
    }
}

pub fn display_name(path: Option<&Path>) -> String {
    display_label(path).into_owned()
}

pub fn file_name_stem(text: &str) -> String {
    let cleaned: String = text
        .chars()
        .map(|character| match character {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            control if control.is_control() => ' ',
            other => other,
        })
        .collect();
    cleaned
        .trim_matches(|character: char| character.is_whitespace() || character == '.')
        .to_owned()
}

pub fn display_label(path: Option<&Path>) -> Cow<'_, str> {
    path.and_then(Path::file_name)
        .map(|name| name.to_string_lossy())
        .unwrap_or(Cow::Borrowed(UNTITLED))
}

fn saved_notice(backup: Option<&Path>, dropped_for_size: usize) -> Option<Notice> {
    let sentences = saved_sentences(backup, dropped_for_size);

    (!sentences.is_empty()).then(|| Notice::warning(format!("Saved. {}", sentences.join(" "))))
}

fn saved_slowly_notice(path: &Path, backup: Option<&Path>, dropped_for_size: usize) -> Notice {
    let slowly = format!(
        "Saved “{}”, but slowly: the background writer could not start, so caditor waited while \
         the file was written. Changes from now on are not protected against a crash until it \
         starts, so save often.",
        display_name(Some(path))
    );

    Notice::warning(
        iter::once(slowly)
            .chain(saved_sentences(backup, dropped_for_size))
            .collect::<Vec<_>>()
            .join(" "),
    )
}

fn saved_sentences(backup: Option<&Path>, dropped_for_size: usize) -> Vec<String> {
    let backup = backup.map(|backup| {
        format!(
            "The damaged original was kept as “{}”.",
            display_name(Some(backup))
        )
    });
    let dropped = match dropped_for_size {
        0 => None,
        1 => Some(
            "The oldest earlier version was removed to keep the file small enough to open again."
                .to_owned(),
        ),
        count => Some(format!(
            "The {count} oldest earlier versions were removed to keep the file small enough to \
             open again."
        )),
    };

    backup.into_iter().chain(dropped).collect()
}

fn posed_item(drag: &Drag) -> Option<EntityId> {
    match drag {
        Drag::Text { text, .. } => Some(*text),
        Drag::Gear { gear, .. } => Some(*gear),
        Drag::Point { .. } | Drag::Radius { .. } => None,
    }
}

fn reached_with_body(
    document: &Document,
    feature: FeatureId,
    sketch: &Sketch,
    mut join: Join,
    transaction: &mut TransactionBuilder<'_>,
) -> Vec<Constraint> {
    let landed = join.body.take().map(|body| (Holding::On, *body));
    let tracked = std::mem::take(&mut join.tracks)
        .into_iter()
        .map(|tracked| (Holding::Along(tracked.track), tracked.body));

    let mut holds: Vec<(Holding, BodyJoin)> = landed.into_iter().chain(tracked).collect();

    let Some(FeatureKind::Sketch(definition)) = document.feature(feature).map(|owner| &owner.kind)
    else {
        return reached(sketch, join);
    };

    if holds.is_empty() {
        return reached(sketch, join);
    }

    loop {
        let mut trial = document.transaction(String::new());

        trial.settle_sketch(feature, sketch);

        let (constraints, joined) =
            joined_to_bodies(&mut trial, (definition, feature), sketch, &join, &holds);
        let mut needed = joined.iter().map(|joined| {
            joined
                .as_ref()
                .is_some_and(|joined| !joined.projects || constraints.contains(&joined.constraint))
        });
        let before = holds.len();

        holds.retain(|_| needed.next().unwrap_or(false));

        if holds.len() == before {
            break;
        }
    }

    let (constraints, _) =
        joined_to_bodies(transaction, (definition, feature), sketch, &join, &holds);
    constraints
}

fn joined_to_bodies(
    transaction: &mut TransactionBuilder<'_>,
    owner: (&SketchFeature, FeatureId),
    sketch: &Sketch,
    join: &Join,
    holds: &[(Holding, BodyJoin)],
) -> (Vec<Constraint>, Vec<Option<Joined>>) {
    let mut shadow = sketch.clone();
    let mut tried = join.clone();
    let holding: Vec<(Holding, &BodyJoin)> = holds
        .iter()
        .map(|(holding, body)| (*holding, body))
        .collect();

    let joined = body_picks::body_joins(transaction, owner, &mut shadow, join.point, &holding);

    tried.constraints.extend(
        joined
            .iter()
            .flatten()
            .map(|joined| joined.constraint.clone()),
    );
    (reached(&shadow, tried), joined)
}

fn reached(sketch: &Sketch, join: Join) -> Vec<Constraint> {
    let tolerance = JOIN_TOLERANCE * join.at.abs().max_element().max(1.0);
    let on_rim = join
        .rim_of
        .is_none_or(|circle| match sketch.entity(circle) {
            Some(Entity::Circle { center, radius }) => sketch
                .point(*center)
                .is_some_and(|centre| (centre.distance(join.at) - radius).abs() <= tolerance),
            _ => false,
        });

    let landed = on_rim
        && sketch
            .point(join.point)
            .is_some_and(|at| at.distance(join.at) <= tolerance);

    if !landed {
        return Vec::new();
    }
    join.constraints
        .into_iter()
        .filter(|constraint| {
            sketch.check_constraint(constraint).is_ok()
                && sketch.restating(constraint).is_none()
                && sketch.contradicting(constraint).is_none()
        })
        .collect()
}

#[derive(Clone, Debug, Default)]
struct ShownWhileOpen {
    open: Vec<Arc<FeatureResult>>,
    clipping: Vec<(Arc<FeatureResult>, Arc<FeatureResult>)>,
}

struct DraftPreview {
    feature: FeatureId,
    kind: FeatureKind,
    parameters: ParameterValues,
    transaction: Transaction,
    revision: u64,
    serial: u64,
    evaluation: Option<Evaluation>,
    shown: Option<ShownMove>,
    held: bool,
}

struct ShownMove {
    placement: RigidTransform,
    from: Vec<(FeatureId, Arc<FeatureResult>)>,
}

impl ShownMove {
    fn source_of(&self, body: FeatureId) -> Option<(FeatureId, Arc<FeatureResult>)> {
        self.from.iter().find(|(shown, _)| *shown == body).cloned()
    }
}
