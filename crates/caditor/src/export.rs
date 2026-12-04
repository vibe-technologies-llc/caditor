use std::{
    borrow::Cow,
    collections::BTreeSet,
    ffi::OsString,
    panic::{self, AssertUnwindSafe},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

use caditor_document::{
    BodyAppearance, CancelToken, Document, Evaluation, FaceSplits, FeatureId, FeatureResult,
    ModelEvaluator, ModelProperties, PlacedThread, Recompute, Rgb, placed_threads,
};
use caditor_file::{
    ExportBody, ExportError, ExportFace, ExportFormat, ExportThread, Exported, Look, MeshOptions,
    MeshResolution, RgbaImage, StlEncoding,
};
use caditor_geometry::Vector3;
use caditor_kernel::Solid;
use caditor_render::{ImageError, SurfaceSize};
use egui::{Align, Layout, ScrollArea, Sides, Ui};

use crate::{
    appearance::SPACE_M,
    commands::{Command, CommandFrame},
    configuration_export::{self, ConfigurationExported, ConfigurationFile, ConfigurationJob},
    contained::{self, Unfinished},
    feature_tree::count,
    files::{FileCommand, cloud_send},
    guide::Page,
    icons,
    image_export::ReadPixels,
    model::{Action, Model, Notice, NoticeKind, RecomputeStatus, display_name},
    preferences,
    slicer::{FindError, Slicer},
    units::LengthUnit,
    widgets::{self, DialogWidth, Tone},
};

const BODY_LIST_HEIGHT: widgets::ListHeight = widgets::ListHeight::Short;
pub const FUSION_APP_LABEL: &str = "Open in Fusion 360";
pub const FUSION_LABEL: &str = "Upload to Fusion 360";
const DIALOG_ID: &str = "export";
const OUTDATED: &str = "Recomputing was stopped, so some features still show their earlier results. \
                        Recompute the model first to include the latest changes.";
const FAILED_OUTCOME: &str = "each body is exported as it was before them";
const NOT_EXPORTING: &str = "No export is running";
const NO_BODIES: &str =
    "There are no bodies to export yet. Extrude or revolve a sketch to make one.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportCommand {
    Show,
    Hide,
    SetFormat(ExportFormat),
    SetResolution(MeshResolution),
    SetStlEncoding(StlEncoding),
    Include { body: FeatureId, included: bool },
    IncludeAll(bool),
    SetEveryConfiguration(bool),
    SetThreads(ExportThreads),
    Choose,
    OpenInSlicer,
    OpenInFusionApp,
    OpenInFusion,
    Cancel,
}

pub type Finished = Box<dyn FnOnce(PathBuf, ExportReport) + Send>;

type WriteBodies = dyn Fn(
        &Path,
        ExportFormat,
        &MeshOptions<'_>,
        &[ExportBody<'_>],
        &ModelProperties,
        &CancelToken,
    ) -> Result<Exported, ExportError>
    + Send
    + Sync;

#[derive(Clone)]
pub struct BodyWriter(Arc<WriteBodies>);

impl BodyWriter {
    #[cfg(test)]
    pub fn new(write: Arc<WriteBodies>) -> Self {
        Self(write)
    }
}

impl Default for BodyWriter {
    fn default() -> Self {
        Self(Arc::new(caditor_file::export_bodies))
    }
}

#[derive(Debug)]
pub enum ExportReport {
    Bodies(Result<Exported, ExportError>),
    Modelled {
        result: Result<Exported, ExportError>,
        failed: usize,
    },
    Configurations(Result<Vec<ConfigurationExported>, ExportError>),
}

impl ExportReport {
    pub fn written<'a>(&'a self, path: &'a Path) -> Vec<&'a Path> {
        match self {
            Self::Bodies(Ok(_)) | Self::Modelled { result: Ok(_), .. } => vec![path],
            Self::Configurations(Ok(outcomes)) => outcomes
                .iter()
                .filter(|outcome| outcome.result.is_ok())
                .map(|outcome| outcome.path.as_path())
                .collect(),
            Self::Bodies(Err(_))
            | Self::Modelled { result: Err(_), .. }
            | Self::Configurations(Err(_)) => Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ExportChoices {
    pub format: ExportFormat,
    pub resolution: MeshResolution,
    pub stl: StlEncoding,
    pub every_configuration: bool,
    pub threads: ExportThreads,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ExportThreads {
    #[default]
    Modelled,
    AsShown,
}

impl ExportThreads {
    pub const ALL: [Self; 2] = [Self::Modelled, Self::AsShown];

    pub fn name(self) -> &'static str {
        match self {
            Self::Modelled => "Modelled",
            Self::AsShown => "As shown",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Self::Modelled => {
                "Cut every modelled thread into its body, recomputing them in the background \
                 while they are shown as cosmetic."
            }
            Self::AsShown => {
                "Export the threads as the view shows them: drawn only, not cut, while modelled \
                 threads are shown as cosmetic."
            }
        }
    }
}

const MODELLED_THREADS_FAILED: &str = "while cutting the modelled threads";

struct Progress {
    done: Arc<AtomicUsize>,
    total: usize,
}

pub const THUMBNAIL_SIZE: SurfaceSize = SurfaceSize {
    width: 256,
    height: 256,
};

struct Running {
    path: PathBuf,
    cancelled: Arc<AtomicBool>,
    progress: Option<Progress>,
}

impl Running {
    fn phase(&self) -> String {
        match &self.progress {
            Some(_) => "Exporting configurations…".to_owned(),
            None => self.description(),
        }
    }

    fn description(&self) -> String {
        match &self.progress {
            Some(progress) => {
                let done = progress.done.load(Ordering::SeqCst);
                format!(
                    "Exporting configuration {} of {}…",
                    (done + 1).min(progress.total),
                    progress.total
                )
            }
            None => format!("Exporting “{}”…", display_name(Some(&self.path))),
        }
    }
}

struct Job {
    path: PathBuf,
    format: ExportFormat,
    resolution: MeshResolution,
    stl: StlEncoding,
    bodies: Vec<ExportSource>,
    chosen: Vec<FeatureId>,
    modelled: Option<Document>,
    properties: ModelProperties,
    cancel: CancelToken,
    writer: BodyWriter,
    finished: Finished,
}

struct Waiting {
    job: Job,
    rendering: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThumbnailJob {
    pub size: SurfaceSize,
    pub bodies: Vec<FeatureId>,
}

#[derive(Default)]
pub struct Exporter {
    open: bool,
    format: ExportFormat,
    resolution: MeshResolution,
    stl: StlEncoding,
    left_out: BTreeSet<FeatureId>,
    every_configuration: bool,
    threads: ExportThreads,
    running: Option<Running>,
    waiting: Option<Waiting>,
    session: u64,
    writer: BodyWriter,
}

struct Body {
    id: FeatureId,
    source: ExportSource,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OwnedLook {
    pub colour: Rgb,
    pub opacity: Option<u8>,
    pub material: Option<String>,
}

impl OwnedLook {
    pub fn of(appearance: &BodyAppearance) -> Option<Self> {
        (appearance.colour.is_some()
            || appearance.material.is_some()
            || appearance.opacity.is_some())
        .then(|| Self {
            colour: appearance
                .colour
                .unwrap_or(crate::body_appearance::DEFAULT_COLOUR),
            opacity: appearance.opacity,
            material: appearance.material.clone(),
        })
    }

    pub fn borrowed(&self) -> Look<'_> {
        Look {
            colour: self.colour,
            opacity: self.opacity,
            material: self.material.as_deref(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct ExportSource {
    pub name: String,
    pub result: Arc<FeatureResult>,
    pub look: Option<OwnedLook>,
    pub group: Option<String>,
    pub threads: Vec<ExportThread>,
    pub faces: Vec<ExportFace>,
}

fn face_looks(appearance: &BodyAppearance, solid: &Solid, splits: &FaceSplits) -> Vec<ExportFace> {
    if appearance.faces.is_empty() {
        return Vec::new();
    }

    let colours = appearance.face_colours(solid, splits);
    let opacities = appearance.face_opacities(solid, splits);
    solid
        .faces()
        .enumerate()
        .filter_map(|(face, (id, _))| {
            Some(ExportFace {
                face,
                colour: *colours.get(&id)?,
                opacity: opacities.get(&id).copied(),
            })
        })
        .collect()
}

impl ExportSource {
    pub fn all(
        document: &Document,
        evaluation: &Evaluation,
        bodies: impl IntoIterator<Item = FeatureId>,
    ) -> Vec<Self> {
        let threads = placed_threads(document, evaluation);
        bodies
            .into_iter()
            .filter_map(|body| Self::of(document, evaluation, body, &threads))
            .collect()
    }

    fn of(
        document: &Document,
        evaluation: &Evaluation,
        body: FeatureId,
        threads: &[PlacedThread],
    ) -> Option<Self> {
        let result = evaluation.body_result(body)?;

        result.solid()?;

        let feature = document.body_maker(body);
        let appearance = document.body_appearance(body);
        Some(Self {
            name: document
                .body_name(body)
                .map_or_else(|| "a body".to_owned(), Cow::into_owned),
            result: Arc::clone(result),
            look: appearance.as_deref().and_then(OwnedLook::of),
            group: feature.and_then(|feature| feature.group.clone()),
            faces: match (appearance.as_deref(), result.solid()) {
                (Some(appearance), Some(shown)) => {
                    face_looks(appearance, &shown.solid, &document.face_splits(body))
                }
                _ => Vec::new(),
            },
            threads: threads
                .iter()
                .filter(|thread| thread.body == body)
                .map(|thread| ExportThread {
                    designation: thread.designation.clone(),
                    side: thread.side,
                    pitch: thread.pitch,
                    start: thread.placement.start,
                    direction: thread.placement.direction,
                    length: thread.placement.length,
                })
                .collect(),
        })
    }

    pub fn exported(&self) -> Option<ExportBody<'_>> {
        Some(ExportBody {
            name: &self.name,
            solid: &self.result.solid()?.solid,
            look: self.look.as_ref().map(OwnedLook::borrowed),
            group: self.group.as_deref(),
            threads: &self.threads,
            faces: &self.faces,
        })
    }
}

impl Exporter {
    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    pub fn running_description(&self) -> Option<String> {
        self.running.as_ref().map(Running::description)
    }

    pub fn includes(&self, body: FeatureId) -> bool {
        !self.left_out.contains(&body)
    }

    pub fn has_chosen_body(&self, model: &Model, only: &[FeatureId]) -> bool {
        let evaluation = model.evaluation();
        let narrowed = self.narrowed_to(model, only);
        evaluation.bodies().any(|(id, _)| {
            (if narrowed {
                only.contains(&id)
            } else {
                self.includes(id)
            }) && evaluation
                .body_result(id)
                .is_some_and(|result| result.solid().is_some())
        })
    }

    fn narrowed_to(&self, model: &Model, only: &[FeatureId]) -> bool {
        let evaluation = model.evaluation();
        only.iter().any(|body| {
            evaluation
                .body_result(*body)
                .is_some_and(|result| result.solid().is_some())
        })
    }

    pub fn sync(&mut self, model: &Model) {
        if self.session != model.session() {
            self.session = model.session();
            self.left_out.clear();
        }
    }

    pub fn format(&self) -> ExportFormat {
        self.format
    }

    pub fn choices(&self) -> ExportChoices {
        ExportChoices {
            format: self.format,
            resolution: self.resolution,
            stl: self.stl,
            every_configuration: self.every_configuration,
            threads: self.threads,
        }
    }

    pub fn restore(&mut self, choices: ExportChoices) {
        self.format = choices.format;
        self.resolution = choices.resolution;
        self.stl = choices.stl;
        self.every_configuration = choices.every_configuration;
        self.threads = choices.threads;
    }

    fn exported_document(&self, model: &Model) -> Document {
        match self.threads {
            ExportThreads::Modelled => model.document().clone(),
            ExportThreads::AsShown => model.document_as_shown(),
        }
    }

    fn recomputes_threads(&self, model: &Model) -> bool {
        self.threads == ExportThreads::Modelled
            && model.threads_shown_cosmetic()
            && model.document().has_modelled_threads()
    }

    pub fn perform(&mut self, command: ExportCommand, model: &Model) {
        match command {
            ExportCommand::IncludeAll(true) => self.left_out.clear(),
            ExportCommand::IncludeAll(false) => {
                self.left_out = Self::bodies(model)
                    .into_iter()
                    .map(|body| body.id)
                    .collect();
            }
            ExportCommand::Show => self.open = true,
            ExportCommand::Hide => self.open = false,
            ExportCommand::Choose
            | ExportCommand::OpenInSlicer
            | ExportCommand::OpenInFusionApp
            | ExportCommand::OpenInFusion => {}
            ExportCommand::SetFormat(format) => self.format = format,
            ExportCommand::SetResolution(resolution) => self.resolution = resolution,
            ExportCommand::SetStlEncoding(stl) => self.stl = stl,
            ExportCommand::SetEveryConfiguration(every) => self.every_configuration = every,
            ExportCommand::SetThreads(threads) => self.threads = threads,
            ExportCommand::Include { body, included } => {
                if included {
                    self.left_out.remove(&body);
                } else {
                    self.left_out.insert(body);
                }
            }
            ExportCommand::Cancel => {
                if let Some(running) = &self.running {
                    running.cancelled.store(true, Ordering::SeqCst);
                }
            }
        }
    }

    pub fn file_name(&self, model: &Model) -> String {
        named_for(model, self.format)
    }

    pub fn configuration_files(
        &self,
        path: &Path,
        format: ExportFormat,
        model: &Model,
    ) -> Vec<ConfigurationFile> {
        if !self.every_configuration {
            return Vec::new();
        }

        let configurations = configuration_export::exportable(model.document());
        configuration_export::files_for(path, configurations, format)
    }

    pub fn start(
        &mut self,
        path: PathBuf,
        format: ExportFormat,
        configurations: Vec<ConfigurationFile>,
        model: &Model,
        finished: Finished,
    ) {
        self.start_among(path, format, configurations, model, &[], finished);
    }

    pub fn start_among(
        &mut self,
        path: PathBuf,
        format: ExportFormat,
        configurations: Vec<ConfigurationFile>,
        model: &Model,
        only: &[FeatureId],
        finished: Finished,
    ) {
        if !configurations.is_empty() {
            self.start_configurations(path, format, model, configurations, finished);
            return;
        }

        let (chosen, bodies): (Vec<FeatureId>, Vec<ExportSource>) = self
            .chosen_among(model, only)
            .map(|body| (body.id, body.source))
            .unzip();
        let cancelled = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancelled);

        let job = Job {
            path: path.clone(),
            format,
            resolution: self.resolution,
            stl: self.stl,
            bodies,
            chosen,
            modelled: self
                .recomputes_threads(model)
                .then(|| model.document().clone()),
            properties: model.document().properties().clone(),
            cancel: CancelToken::new(move || flag.load(Ordering::SeqCst)),
            writer: self.writer.clone(),
            finished,
        };

        self.running = Some(Running {
            path,
            cancelled,
            progress: None,
        });
        if format == ExportFormat::ThreeMf {
            self.waiting = Some(Waiting {
                job,
                rendering: false,
            });
        } else {
            self.spawn(job, None);
        }
    }

    pub fn thumbnail_job(&mut self) -> Option<ThumbnailJob> {
        let waiting = self.waiting.as_mut().filter(|waiting| !waiting.rendering)?;

        waiting.rendering = true;
        Some(ThumbnailJob {
            size: THUMBNAIL_SIZE,
            bodies: waiting.job.chosen.clone(),
        })
    }

    pub fn thumbnail_rendered(&mut self, rows: Result<ReadPixels, ImageError>) {
        if matches!(rows, Err(ImageError::Busy)) {
            if let Some(waiting) = self.waiting.as_mut() {
                waiting.rendering = false;
            }
            return;
        }

        let pixels = match rows {
            Ok(rows) => Some(rows),
            Err(error) => {
                log::warn!("the 3MF thumbnail could not be drawn: {error}");
                None
            }
        };
        if let Some(waiting) = self.waiting.take() {
            self.spawn(waiting.job, pixels);
        }
    }

    pub fn after_failed_frame(&mut self) {
        if let Some(waiting) = self.waiting.take_if(|waiting| waiting.rendering) {
            log::warn!("a frame failed while drawing the 3MF thumbnail; exporting without it");
            self.spawn(waiting.job, None);
        }
    }

    #[cfg(test)]
    pub fn write_with(&mut self, writer: BodyWriter) {
        self.writer = writer;
    }

    fn spawn(&mut self, job: Job, pixels: Option<ReadPixels>) {
        let Job {
            path,
            format,
            resolution,
            stl,
            bodies,
            chosen,
            modelled,
            properties,
            cancel,
            writer,
            finished,
        } = job;
        let target = path.clone();

        contained::spawn(
            "export",
            move || {
                let thumbnail = pixels.and_then(read_thumbnail);
                let options = MeshOptions {
                    resolution,
                    stl,
                    thumbnail: thumbnail.as_ref().map(|(size, pixels)| RgbaImage {
                        width: size.width,
                        height: size.height,
                        pixels,
                    }),
                };
                let write = |bodies: &[ExportSource]| {
                    export_results(
                        &target,
                        format,
                        &options,
                        bodies,
                        &properties,
                        &cancel,
                        &writer,
                    )
                };

                match modelled {
                    Some(document) => {
                        let evaluation = Recompute::default().run_without_display(
                            &document,
                            &ModelEvaluator,
                            &cancel,
                        );
                        let bodies =
                            ExportSource::all(&document, &evaluation, chosen.iter().copied());
                        let result = if cancel.is_cancelled() {
                            Err(ExportError::Cancelled)
                        } else {
                            write(&bodies)
                        };
                        ExportReport::Modelled {
                            result,
                            failed: evaluation.failed_count(),
                        }
                    }
                    None => ExportReport::Bodies(write(&bodies)),
                }
            },
            |unfinished| ExportReport::Bodies(Err(unfinished_error(&unfinished))),
            move |report| finished(path, report),
        );
    }

    fn start_configurations(
        &mut self,
        path: PathBuf,
        format: ExportFormat,
        model: &Model,
        files: Vec<ConfigurationFile>,
        finished: Finished,
    ) {
        let cancelled = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancelled);
        let cancel = CancelToken::new(move || flag.load(Ordering::SeqCst));
        let done = Arc::new(AtomicUsize::new(0));
        let total = files.len();
        let job = ConfigurationJob {
            document: self.exported_document(model),
            files,
            left_out: self.left_out.clone(),
            format,
            done: Arc::clone(&done),
        };
        let properties = model.document().properties().clone();
        let (resolution, stl) = (self.resolution, self.stl);

        self.running = Some(Running {
            path: path.clone(),
            cancelled,
            progress: Some(Progress { done, total }),
        });

        contained::spawn(
            "export",
            move || {
                let options = MeshOptions {
                    resolution,
                    stl,
                    thumbnail: None,
                };
                ExportReport::Configurations(job.run(&options, &properties, &cancel))
            },
            |unfinished| ExportReport::Configurations(Err(unfinished_error(&unfinished))),
            move |report| finished(path, report),
        );
    }

    pub fn reported(&mut self, path: &Path, report: ExportReport) -> Notice {
        match report {
            ExportReport::Bodies(result) => self.finished(path, result),
            ExportReport::Modelled { result, failed } => {
                let notice = self.finished(path, result);

                if failed == 0 || notice.kind != NoticeKind::Success {
                    return notice;
                }
                Notice::failure(format!(
                    "{} {} failed {MODELLED_THREADS_FAILED}, so each body is exported as it was \
                     before them.",
                    notice.text,
                    count(failed, "feature", "features")
                ))
            }
            ExportReport::Configurations(result) => {
                self.forget_running(path);
                configuration_export::finished(result)
            }
        }
    }

    fn forget_running(&mut self, path: &Path) {
        if self
            .running
            .as_ref()
            .is_some_and(|running| running.path == path)
        {
            self.running = None;
            self.waiting = None;
        }
    }

    pub fn finished(&mut self, path: &Path, result: Result<Exported, ExportError>) -> Notice {
        self.forget_running(path);

        let name = display_name(Some(path));
        match result {
            Ok(exported) => {
                let bodies = count(exported.bodies, "body", "bodies");
                let summary = match exported.triangles {
                    Some(triangles) => format!(
                        "Exported {bodies} to “{name}” ({}).",
                        count(triangles, "triangle", "triangles")
                    ),
                    None => format!("Exported {bodies} to “{name}”."),
                };
                let summary = match exported.moved {
                    Some(moved) => format!("{summary} {}", moved_note(moved)),
                    None => summary,
                };

                if exported.left_out.is_empty() {
                    return Notice {
                        outlasts_edits: exported.moved.is_some(),
                        ..Notice::success(summary)
                    };
                }

                let reasons: Vec<String> =
                    exported.left_out.iter().map(ToString::to_string).collect();
                Notice::failure(format!(
                    "{summary} {} left out: {}.",
                    count(reasons.len(), "body was", "bodies were"),
                    reasons.join("; ")
                ))
            }
            Err(ExportError::Cancelled) => Notice::info("The export was cancelled."),
            Err(error) => Notice::failure(format!("Could not export “{name}”: {error}.")),
        }
    }

    fn bodies(model: &Model) -> Vec<Body> {
        let evaluation = model.evaluation();
        let threads = placed_threads(model.document(), evaluation);
        evaluation
            .bodies()
            .filter_map(|(id, _)| {
                Some(Body {
                    id,
                    source: ExportSource::of(model.document(), evaluation, id, &threads)?,
                })
            })
            .collect()
    }

    fn chosen_among<'a>(
        &'a self,
        model: &'a Model,
        only: &'a [FeatureId],
    ) -> impl Iterator<Item = Body> + 'a {
        let narrowed = self.narrowed_to(model, only);
        Self::bodies(model).into_iter().filter(move |body| {
            if narrowed {
                only.contains(&body.id)
            } else {
                !self.left_out.contains(&body.id)
            }
        })
    }
}

pub fn named_for(model: &Model, format: ExportFormat) -> String {
    format!("{}.{}", model.proposed_stem(), format.extension())
}

pub fn moved_note(moved: Vector3) -> String {
    let back = Vector3::ZERO - moved;
    format!(
        "Everything was moved by ({}, {}, {}) mm, so that binary STL keeps a micrometre; move it by \
         ({}, {}, {}) mm to put it back.",
        moved.x, moved.y, moved.z, back.x, back.y, back.z
    )
}

fn unfinished_error(unfinished: &Unfinished) -> ExportError {
    match unfinished {
        Unfinished::Panicked => ExportError::Crashed,
        Unfinished::NoThread(_) => ExportError::WorkerUnavailable,
    }
}

pub fn read_thumbnail(mut rows: ReadPixels) -> Option<(SurfaceSize, Vec<u8>)> {
    let read = panic::catch_unwind(AssertUnwindSafe(move || {
        let size = SurfaceSize {
            width: rows.width(),
            height: rows.height(),
        };
        let mut pixels = Vec::new();

        while let Some(band) = rows.next_rows() {
            pixels.extend_from_slice(band?);
        }
        Ok::<_, ImageError>((size, pixels))
    }));
    match read {
        Ok(Ok(thumbnail)) => Some(thumbnail),
        Ok(Err(error)) => {
            log::warn!("the 3MF thumbnail was left out: {error}");
            None
        }
        Err(_) => {
            log::error!("reading the 3MF thumbnail panicked");
            None
        }
    }
}

fn export_results(
    path: &Path,
    format: ExportFormat,
    options: &MeshOptions,
    bodies: &[ExportSource],
    properties: &ModelProperties,
    cancel: &CancelToken,
    writer: &BodyWriter,
) -> Result<Exported, ExportError> {
    let bodies: Vec<ExportBody<'_>> = bodies.iter().filter_map(ExportSource::exported).collect();
    (writer.0)(path, format, options, &bodies, properties, cancel)
}

pub fn format_typed(path: &Path, chosen: ExportFormat) -> ExportFormat {
    if chosen.matches(path) {
        return chosen;
    }
    ExportFormat::ALL
        .into_iter()
        .find(|format| format.matches(path))
        .unwrap_or(chosen)
}

pub fn with_format_extension(path: PathBuf, format: ExportFormat) -> PathBuf {
    if format.matches(&path) {
        return path;
    }

    let mut named = OsString::from(path.as_os_str());

    named.push(".");
    named.push(format.extension());
    PathBuf::from(named)
}

pub fn activity(
    ui: &mut Ui,
    exporter: &Exporter,
    commands: &mut CommandFrame<'_>,
    actions: &mut Vec<Action>,
) {
    let running = exporter.running.as_ref().ok_or(NOT_EXPORTING);
    let mut cancel = commands.invoke(Command::CancelExport, &running);

    if let Ok(running) = running {
        let hover = commands.with_keys(
            Command::CancelExport,
            "Stop the export without writing the file",
        );

        cancel |= widgets::progress(running.description())
            .phase(running.phase())
            .cancel(hover)
            .show(ui);
    }
    if cancel {
        actions.push(Action::File(FileCommand::Export(ExportCommand::Cancel)));
    }
}

pub fn dialog(
    ctx: &egui::Context,
    model: &Model,
    exporter: &Exporter,
    slicer_missing: Option<&FindError>,
    fusion: Option<Result<(), &str>>,
) -> Option<ExportCommand> {
    let response = widgets::helped_dialog(
        ctx,
        DIALOG_ID,
        "Export",
        DialogWidth::Medium,
        Page::Exporting,
        |ui| {
            let bodies = Exporter::bodies(model);

            if bodies.is_empty() {
                widgets::empty_state(ui, icons::command(Command::Export), NO_BODIES, |_| {});
                return None;
            }

            let mut command = None;

            widgets::dialog_body(ui, |ui| {
                format_choice(ui, exporter, &mut command);
                if exporter.format == ExportFormat::Stl {
                    stl_choice(ui, exporter, &mut command);
                }
                if exporter.format.is_mesh() {
                    resolution_choice(ui, exporter, &bodies, model.length_unit(), &mut command);
                }
                threads_choice(ui, model, exporter, &mut command);
                configuration_choice(ui, model, exporter, &mut command);
                body_choice(ui, exporter, &bodies, &mut command);
            });

            let blocker = if exporter.is_running() {
                Some("An export is already running.")
            } else if matches!(model.status(), RecomputeStatus::Running { .. }) {
                Some("Waiting for the model to finish recomputing…")
            } else if bodies
                .iter()
                .all(|body| exporter.left_out.contains(&body.id))
            {
                Some("Choose at least one body to export.")
            } else {
                None
            };

            warnings(ui, model, FAILED_OUTCOME, blocker);
            widgets::footer(ui, |ui| {
                ui.with_layout(
                    Layout::right_to_left(Align::Center).with_main_wrap(true),
                    |ui| {
                        let export = widgets::primary_button(ui, "Export…");
                        let response = ui.add_enabled(blocker.is_none(), export);
                        let response = match blocker {
                            Some(blocker) => response.on_disabled_hover_text(blocker),
                            None => response,
                        };

                        if response.clicked() {
                            command = Some(ExportCommand::Choose);
                        }
                        if slicer_button(ui, blocker, slicer_missing) {
                            command = Some(ExportCommand::OpenInSlicer);
                        }
                        if fusion_app_button(ui, blocker) {
                            command = Some(ExportCommand::OpenInFusionApp);
                        }
                        if let Some(offer) = fusion
                            && fusion_button(ui, blocker, offer)
                        {
                            command = Some(ExportCommand::OpenInFusion);
                        }
                        if ui.add(widgets::button("Cancel")).clicked() {
                            command = Some(ExportCommand::Hide);
                        }
                    },
                );
            });
            command
        },
    );
    let closed = response.should_close().then_some(ExportCommand::Hide);
    response.inner.or(closed)
}

fn slicer_button(ui: &mut Ui, blocker: Option<&str>, missing: Option<&FindError>) -> bool {
    let slicer = Slicer::SUPPORTED;
    let refusal = blocker
        .map(str::to_owned)
        .or_else(|| missing.map(|missing| format!("{missing}.")));
    let response = ui
        .add_enabled(
            refusal.is_none(),
            widgets::button(format!("Open in {slicer}")),
        )
        .on_hover_text(format!(
            "Export the chosen bodies as 3MF at this resolution, without asking for a file, and \
             open them in {slicer}"
        ));
    match refusal {
        Some(refusal) => response.on_disabled_hover_text(refusal).clicked(),
        None => response.clicked(),
    }
}

fn fusion_app_button(ui: &mut Ui, blocker: Option<&str>) -> bool {
    let response = ui
        .add_enabled(blocker.is_none(), widgets::button(FUSION_APP_LABEL))
        .on_hover_text(
            "Export the chosen bodies as STEP, without asking for a file, and open them in the \
             Fusion 360 app on this computer",
        );
    match blocker {
        Some(blocker) => response.on_disabled_hover_text(blocker).clicked(),
        None => response.clicked(),
    }
}

fn fusion_button(ui: &mut Ui, blocker: Option<&str>, offer: Result<(), &str>) -> bool {
    let refusal = blocker
        .map(str::to_owned)
        .or_else(|| offer.err().map(str::to_owned));
    let response = ui
        .add_enabled(refusal.is_none(), widgets::button(FUSION_LABEL))
        .on_hover_text(cloud_send::OPEN_IN_FUSION_HINT);
    match refusal {
        Some(refusal) => response.on_disabled_hover_text(refusal).clicked(),
        None => response.clicked(),
    }
}

pub fn heading(ui: &mut Ui, title: &str) {
    ui.add_space(SPACE_M);
    ui.label(widgets::section_title(title));
}

pub fn warnings(ui: &mut Ui, model: &Model, outcome: &str, blocker: Option<&str>) {
    let failed = model.evaluation().failed_count();

    if failed > 0 {
        ui.add_space(SPACE_M);
        widgets::callout(ui, Tone::Warning, |ui| {
            ui.label(format!(
                "{} failed, so {outcome}.",
                count(failed, "feature", "features")
            ));
        });
    }
    if let Some(stale) = outdated(model.status()) {
        ui.add_space(SPACE_M);
        widgets::callout(ui, Tone::Warning, |ui| {
            ui.label(stale);
        });
    }
    if let Some(blocker) = blocker {
        ui.add_space(SPACE_M);
        widgets::callout(ui, Tone::Warning, |ui| {
            ui.label(blocker);
        });
    }
}

fn outdated(status: RecomputeStatus) -> Option<&'static str> {
    match status {
        RecomputeStatus::Cancelled | RecomputeStatus::Stopped => Some(OUTDATED),
        RecomputeStatus::UpToDate | RecomputeStatus::Running { .. } => None,
    }
}

fn format_choice(ui: &mut Ui, exporter: &Exporter, command: &mut Option<ExportCommand>) {
    heading(ui, "Format");

    let options = ExportFormat::ALL.map(|format| (format, format.name(), format_hint(format)));

    if let Some(format) = preferences::choice(ui, &options, exporter.format) {
        *command = Some(ExportCommand::SetFormat(format));
    }
    ui.label(widgets::muted(format_hint(exporter.format), ui));
}

fn format_hint(format: ExportFormat) -> &'static str {
    match format {
        ExportFormat::Stl => "Triangles only, read by every slicer and mesh tool.",
        ExportFormat::ThreeMf => {
            "Keeps each body as a separate named object with its units, preferred by modern \
             slicers."
        }
        ExportFormat::Obj => {
            "Triangles with each body as a named object, read by renderers and most 3D tools; \
             no units, so millimetres."
        }
        ExportFormat::Gltf => {
            "A single binary file in metres with Y up, the format game engines and web viewers \
             load."
        }
        ExportFormat::Step => {
            "Exact faces and edges that other CAD programs can open and keep editing."
        }
    }
}

fn threads_choice(
    ui: &mut Ui,
    model: &Model,
    exporter: &Exporter,
    command: &mut Option<ExportCommand>,
) {
    if !model.document().has_modelled_threads() {
        return;
    }
    heading(ui, "Threads");

    let options = ExportThreads::ALL.map(|threads| (threads, threads.name(), threads.hint()));

    if let Some(threads) = preferences::choice(ui, &options, exporter.threads) {
        *command = Some(ExportCommand::SetThreads(threads));
    }
    ui.label(widgets::muted(exporter.threads.hint(), ui));
}

fn configuration_choice(
    ui: &mut Ui,
    model: &Model,
    exporter: &Exporter,
    command: &mut Option<ExportCommand>,
) {
    let configurations = configuration_export::exportable(model.document());

    if configurations.is_empty() {
        return;
    }
    heading(ui, "Configurations");

    let active = model.document().active_configuration().map_or_else(
        || "the model as it stands".to_owned(),
        |row| format!("“{}”", row.name),
    );
    let this_hint = format!("Export {active} only.");
    let every_hint = format!(
        "Export each of the {} configurations to a file of its own beside the name you choose, \
         named after it, recomputing each in the background.",
        configurations.len()
    );

    let options = [
        (false, "This configuration", this_hint.as_str()),
        (true, "Every configuration", every_hint.as_str()),
    ];

    if let Some(every) = preferences::choice(ui, &options, exporter.every_configuration) {
        *command = Some(ExportCommand::SetEveryConfiguration(every));
    }

    let shown = if exporter.every_configuration {
        every_hint
    } else {
        this_hint
    };

    ui.label(widgets::muted(shown, ui));
}

fn stl_choice(ui: &mut Ui, exporter: &Exporter, command: &mut Option<ExportCommand>) {
    heading(ui, "Encoding");

    let options = StlEncoding::ALL.map(|stl| (stl, stl.name(), stl_hint(stl)));

    if let Some(stl) = preferences::choice(ui, &options, exporter.stl) {
        *command = Some(ExportCommand::SetStlEncoding(stl));
    }
    ui.label(widgets::muted(stl_hint(exporter.stl), ui));
}

fn stl_hint(stl: StlEncoding) -> &'static str {
    match stl {
        StlEncoding::Binary => {
            "Compact, with every body in one surface; a model far from the origin is moved near \
             it so its single-precision numbers keep a micrometre."
        }
        StlEncoding::Text => {
            "Each body a named solid with exact coordinates, about five times larger; some \
             programs read the first solid only."
        }
    }
}

fn resolution_choice(
    ui: &mut Ui,
    exporter: &Exporter,
    bodies: &[Body],
    unit: LengthUnit,
    command: &mut Option<ExportCommand>,
) {
    heading(ui, "Resolution");

    let bounds: Vec<_> = bodies
        .iter()
        .filter(|body| !exporter.left_out.contains(&body.id))
        .filter_map(|body| body.source.result.solid()?.bounding_box())
        .collect();
    let describe = |resolution: MeshResolution| {
        let tolerance = resolution.tolerance_within(bounds.iter().copied());
        format!(
            "Curved faces stay within {} of the model, with at most {}° between neighbouring \
             triangles.",
            unit.small_length_text(tolerance.chord()),
            tolerance.angle().to_degrees().round()
        )
    };
    let hovers = MeshResolution::ALL.map(describe);
    let options: Vec<(MeshResolution, &str, &str)> = MeshResolution::ALL
        .iter()
        .zip(&hovers)
        .map(|(resolution, hover)| (*resolution, resolution.name(), hover.as_str()))
        .collect();

    if let Some(resolution) = preferences::choice(ui, &options, exporter.resolution) {
        *command = Some(ExportCommand::SetResolution(resolution));
    }
    ui.label(widgets::muted(describe(exporter.resolution), ui));
}

fn body_choice(
    ui: &mut Ui,
    exporter: &Exporter,
    bodies: &[Body],
    command: &mut Option<ExportCommand>,
) {
    let named: Vec<(FeatureId, &str)> = bodies
        .iter()
        .map(|body| (body.id, body.source.name.as_str()))
        .collect();

    *command = match body_list(ui, &named, &exporter.left_out) {
        Some(BodyPick::All(included)) => Some(ExportCommand::IncludeAll(included)),
        Some(BodyPick::One { body, included }) => Some(ExportCommand::Include { body, included }),
        None => command.take(),
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyPick {
    All(bool),
    One { body: FeatureId, included: bool },
}

pub fn shown_bodies(model: &Model) -> Vec<(FeatureId, String)> {
    Exporter::bodies(model)
        .into_iter()
        .filter(|body| !model.document().body_hidden(body.id))
        .map(|body| (body.id, body.source.name))
        .collect()
}

pub fn body_list(
    ui: &mut Ui,
    bodies: &[(FeatureId, &str)],
    left_out: &BTreeSet<FeatureId>,
) -> Option<BodyPick> {
    ui.add_space(SPACE_M);

    let all = bodies.iter().all(|(id, _)| !left_out.contains(id));
    let none = bodies.iter().all(|(id, _)| left_out.contains(id));

    let mut pick = Sides::new()
        .show(
            ui,
            |ui| ui.label(widgets::section_title("Bodies")),
            |ui| {
                let none_chosen = ui
                    .add_enabled(!none, widgets::button("Select none"))
                    .clicked()
                    .then_some(false);
                let all_chosen = ui
                    .add_enabled(!all, widgets::button("Select all"))
                    .clicked()
                    .then_some(true);
                none_chosen.or(all_chosen)
            },
        )
        .1
        .map(BodyPick::All);

    widgets::card(ui, |ui| {
        ScrollArea::vertical()
            .max_height(widgets::list_height(ui.ctx(), BODY_LIST_HEIGHT))
            .show(ui, |ui| {
                for (id, name) in bodies {
                    let mut included = !left_out.contains(id);
                    if widgets::checkbox(ui, &mut included, *name).changed() {
                        pick = Some(BodyPick::One {
                            body: *id,
                            included,
                        });
                    }
                }
                widgets::follow_keyboard_focus(ui);
            });
    });
    pick
}

#[cfg(test)]
mod tests {
    use caditor_file::PixelRows;

    use super::*;

    struct PanickingRows;

    impl PixelRows for PanickingRows {
        type Error = ImageError;

        fn width(&self) -> u32 {
            std::panic::panic_any("a thumbnail that panics")
        }

        fn height(&self) -> u32 {
            std::panic::panic_any("a thumbnail that panics")
        }

        fn next_rows(&mut self) -> Option<Result<&[u8], ImageError>> {
            std::panic::panic_any("a thumbnail that panics")
        }
    }

    #[test]
    fn a_thumbnail_that_panics_is_left_out() {
        assert_eq!(read_thumbnail(Box::new(PanickingRows)), None);
    }

    #[test]
    fn a_typed_extension_of_another_export_format_chooses_that_format() {
        let stl = Path::new("/tmp/part.stl");
        let stp = Path::new("/tmp/part.STP");
        let model = Path::new("/tmp/part.caditor");
        let bare = Path::new("/tmp/part");

        assert_eq!(format_typed(stl, ExportFormat::Step), ExportFormat::Stl);
        assert_eq!(format_typed(stp, ExportFormat::Stl), ExportFormat::Step);
        assert_eq!(format_typed(stp, ExportFormat::Step), ExportFormat::Step);
        assert_eq!(format_typed(model, ExportFormat::Obj), ExportFormat::Obj);
        assert_eq!(format_typed(bare, ExportFormat::Gltf), ExportFormat::Gltf);
        assert_eq!(
            with_format_extension(stl.to_path_buf(), format_typed(stl, ExportFormat::Step)),
            stl
        );
        assert_eq!(
            with_format_extension(model.to_path_buf(), format_typed(model, ExportFormat::Obj)),
            Path::new("/tmp/part.caditor.obj")
        );
    }

    #[test]
    fn a_body_exports_a_look_only_when_it_has_a_colour_a_material_or_an_opacity() {
        let plain = BodyAppearance::default();
        let steel = BodyAppearance {
            material: Some("Steel".to_owned()),
            ..BodyAppearance::default()
        };
        let red = BodyAppearance {
            colour: Some(Rgb::new(200, 64, 52)),
            ..BodyAppearance::default()
        };

        let faded = BodyAppearance {
            opacity: Some(50),
            ..BodyAppearance::default()
        };

        assert_eq!(OwnedLook::of(&plain), None);
        assert_eq!(
            OwnedLook::of(&faded).map(|look| (look.colour, look.opacity)),
            Some((crate::body_appearance::DEFAULT_COLOUR, Some(50)))
        );
        assert_eq!(
            OwnedLook::of(&steel),
            Some(OwnedLook {
                colour: crate::body_appearance::DEFAULT_COLOUR,
                opacity: None,
                material: Some("Steel".to_owned()),
            })
        );
        assert_eq!(
            OwnedLook::of(&red).map(|look| look.colour),
            Some(Rgb::new(200, 64, 52))
        );
    }

    #[test]
    fn a_partial_export_names_every_body_left_out_and_stays_until_dismissed() {
        let mut exporter = Exporter::default();
        let exported = Exported {
            bodies: 2,
            triangles: Some(24),
            left_out: vec![ExportError::Meshing("Bracket".to_owned())],
            moved: None,
        };

        let notice = exporter.finished(Path::new("parts.stl"), Ok(exported));

        assert!(notice.outlasts_edits);
        assert_eq!(
            notice.text,
            "Exported 2 bodies to “parts.stl” (24 triangles). 1 body was left out: the body of \
             “Bracket” could not be turned into triangles at this resolution; try another \
             resolution."
        );
    }

    #[test]
    fn a_moved_stl_says_how_to_put_it_back() {
        let mut exporter = Exporter::default();
        let exported = Exported {
            bodies: 1,
            triangles: Some(12),
            left_out: Vec::new(),
            moved: Some(Vector3::new(-1_000_020.0, 0.0, -5.0)),
        };

        let notice = exporter.finished(Path::new("far.stl"), Ok(exported));

        assert!(notice.outlasts_edits);
        assert_eq!(
            notice.text,
            "Exported 1 body to “far.stl” (12 triangles). Everything was moved by (-1000020, 0, \
             -5) mm, so that binary STL keeps a micrometre; move it by (1000020, 0, 5) mm to put \
             it back."
        );
    }

    #[test]
    fn only_a_stopped_recompute_warns_that_results_may_be_outdated() {
        assert!(outdated(RecomputeStatus::Cancelled).is_some());
        assert!(outdated(RecomputeStatus::Stopped).is_some());
        assert!(outdated(RecomputeStatus::UpToDate).is_none());
        assert!(
            outdated(RecomputeStatus::Running {
                since: std::time::Instant::now()
            })
            .is_none()
        );
    }
}
