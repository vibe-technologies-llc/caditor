use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, VecDeque},
    ffi::OsString,
    fs, io,
    panic::{self, AssertUnwindSafe},
    path::{Path, PathBuf},
    slice,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant, SystemTime},
};

use caditor_document::{
    CancelToken, Document, FeatureId, FeatureResult, ImportedConfigurations, ImportedParameter,
    PictureFormat,
};
use caditor_file::{
    Closing, ConfigurationFileError, Construction, DRAWING_IMPORT_EXTENSIONS, DiscardError,
    DiskCheck, DiskStamp, DiskState, Drawing, DrawingExported, DrawingSheet, ExportError,
    ExportFormat, FILE_EXTENSION, FaceExported, FileDigest, FileJournal, Handover, History,
    ImportError, KeepRequest, LoadError, Loaded, MESH_IMPORT_EXTENSIONS, MeshUnit, ModelImport,
    NamedFace, NamedSketch, PARAMETERS_EXTENSION, PNG_EXTENSION, ParameterFileError,
    ReadingProgress, ReadingStage, RecentChange, RecentFiles, Recovered, STEP_EXTENSIONS,
    STEP_IMPORT_EXTENSIONS, SaveError, SavedState, Settings, SheetExported, SheetFormat,
    SheetLayout, SketchExported, SketchFormat, TextOutlines, UpdateFailure, compare_on_disk,
    describe_set_aside, journal_for_keeping, load_cancellable, load_listed_version, read_drawing,
    same_file_blocking, scan,
};
use caditor_render::{ImageError, SurfaceSize};
use caditor_sketch::Sketch;
use egui::{ColorImage, Ui};
use parking_lot::Mutex;

use self::{
    cloud_send::{CloudNameCommand, CloudSending},
    configurations::{ConfigurationFileCommand, ConfigurationImportDraft},
    dialogs::{
        changed_on_disk, closing, confirm_replace, finishing_exports, guard, opening, recovery,
        reload_prompt, show_report,
    },
    fusion_app::FusionApp,
    on_disk::{DiskChoice, DiskWatch, Outside, OutsideChange, ReloadChoice},
    parameters::{ParameterImportDraft, ParametersCommand},
    recent_pictures::{Outcome as RecentPicture, RecentPictures},
    remembered::{ExportFolders, RememberedExports},
    slicing::Slicing,
    templates::Templates,
};
use crate::{
    bodies::{self, FaceKey},
    cloud::{CloudCommand, Destination},
    commands::{Command, CommandFrame, Reason, RecentSlot},
    configuration_export::ConfigurationFile,
    contained::{self, Unfinished},
    drawing_export::{
        self, DrawingCommand, DrawingExporter, DrawingSource, FACE_HINT, NOT_A_FACE, NOT_A_SKETCH,
        SKETCH_HINT,
    },
    drop_target,
    editing::{self, SketchEditing},
    export::{self, ExportChoices, ExportCommand, ExportReport, Exporter, ThumbnailJob},
    fonts,
    history::{self, HistoryCommand, Restore, VersionHistory},
    icons,
    image_export::{
        self, IMAGE_HINT, ImageCommand, ImageExporter, ImageFailure, ReadPixels, RenderJob,
    },
    image_tools::ImageTarget,
    import::{self, DrawingPlan, IMPORT_HINT, Placement, ReplacementSource, SourceRefusal},
    import_options::{self, Arrangement, Arranging, ImportOptionsCommand, StartingPlacement},
    import_unit::{self, ImportUnitCommand, Scaling},
    menu_bar::{self, MenuEntries},
    model::{
        Action, FileEvent, Model, Notice, NoticeAction, NoticeKind, RecomputeStatus, WakerFactory,
        display_name,
    },
    onboarding,
    portal::{self, DialogError, FileRequest, Filter, Mode},
    preferences::{self, Choice, ExportMemory, PreferencesCommand, RecentListed, Startup},
    reveal::{self, RevealError, Revealer},
    samples::Sample,
    scene_palette::Canvas,
    sheet_export::{self, SheetJob},
    sketch_placement::FaceChoice,
    slicer::{self, FindError, Installation, PrepareError},
    snapshot::Snapshot,
    themes::{Refusal, UserTheme, UserThemes},
    version_preview::{self, Picture, PictureFailure, Prepared, PreviewFailure, Started},
    widgets::{self, MenuEntry, Tone},
};

pub mod cloud_send;
pub mod configurations;
mod dialogs;
pub mod fusion_app;
pub mod on_disk;
pub mod parameters;
mod pictures;
mod recent_pictures;
pub mod remembered;
pub mod slicing;
pub mod templates;
mod themes;

const HANDOVER_TIMEOUT: Duration = Duration::from_secs(10);
const IN_USE_RETRY: Duration = Duration::from_secs(1);
const IN_USE_POLL: Duration = Duration::from_millis(20);
const OPEN_RECENT: &str = "Open recent";
pub const KEEP_CONSTRUCTION_HINT: &str = "Export sketch writes construction geometry dashed on a \
                                          layer of its own named Construction, instead of leaving \
                                          it out";
const OPEN_SAMPLE: &str = "Open sample";
pub const QUITS_ONCE_SAVED: &str = "caditor closes as soon as the save has finished.";
const NOT_IMPORTING: &str = "No import is running";
const IMPORT_RUNNING: &str = "An import is already running. Wait for it to finish, or stop it with \
                              Cancel in the status bar, then import again.";
pub const EXPORT_RUNNING: &str = "An export is already running. Wait for it to finish, or stop it \
                                  with Cancel in the status bar, then try again";
const HISTORY_AND_DETAILS: &str = "Versions and details";
const IMPORT_MENU: &str = "Import";
const EXPORT_MENU: &str = "Export";
const CLOUD_MENU: &str = "Cloud";
const NO_RECENT: &str = "No model has been opened or saved yet";
const NOT_FOUND: &str = "(not found)";
const NO_OUTSIDE_CHANGE: &str = "The model's file has not been changed by another program";
const NOT_RELOADABLE: &str =
    "There is nothing to reload: the model's file has not been changed by another program";
pub const EXPORT_AGAIN_HINT: &str = "Export the model again to the file it was last exported to, \
                                     with the same format and choices, without asking for a file";
const SHOW_EXPORT_HINT: &str =
    "Open the folder holding the file exported last, with the file chosen";
const REVERT_HINT: &str = "Undo every change made since the model was last saved, as one step \
                           that Undo takes back";
const RESTORED_SUPPRESSED: &str = "Restored with every feature suppressed. Unsuppress them one at \
                                   a time in the feature tree to find any that make caditor stop, \
                                   or Undo to bring them all back.";
const MODEL_KIND: &str = "caditor model";
const DRAWING_KIND: &str = "DXF and SVG drawings";
const MODEL_EXCHANGE_KIND: &str = "STEP model";
const MESH_KIND: &str = "STL, OBJ or 3MF mesh";
const IMPORTABLE_KIND: &str = "Drawings and models";
const BACKDROP_KIND: &str = "Radiance HDR picture";
const BACKDROP_EXTENSION: &str = "hdr";
const IMAGE_KIND: &str = "PNG image";
const PARAMETERS_KIND: &str = "CSV parameter table";
const CONFIGURATIONS_KIND: &str = "CSV configuration table";
const MISSING_FACE: &str = "A face is no longer part of the model, so nothing was exported.";
const FILE_COMMANDS: [Command; 17] = [
    Command::New,
    Command::NewFromTemplate,
    Command::Open,
    Command::Save,
    Command::SaveAs,
    Command::SaveAsTemplate,
    Command::VersionHistory,
    Command::ModelProperties,
    Command::Import,
    Command::Export,
    Command::ExportImage,
    Command::ImportParameters,
    Command::ExportParameters,
    Command::ImportConfigurations,
    Command::ExportConfigurations,
    Command::Preferences,
    Command::Quit,
];

#[derive(Clone, Debug, PartialEq)]
pub enum FileCommand {
    New,
    NewEmpty,
    NewFromTemplate(Option<PathBuf>),
    SaveAsTemplate,
    ListTemplates,
    ListThemes,
    Open,
    OpenPath(PathBuf),
    Save,
    SaveAs,
    Quit,
    Guard(GuardChoice),
    OutsideChange(OutsideChangeChoice),
    CheckOnDisk,
    OnDisk(DiskChoice),
    Reload(ReloadChoice),
    ShowRecovery,
    HideRecovery,
    Restore(PathBuf),
    RestoreSuppressed(PathBuf),
    AskDiscard(PathBuf),
    AskDiscardAll,
    KeepRecovered,
    KeepAndOpen(PathBuf),
    Discard(PathBuf),
    DiscardAll,
    DismissReport,
    ImportOptions(ImportOptionsCommand),
    ImportUnit(ImportUnitCommand),
    Replace(bool),
    QuitAnyway,
    StopExportsAndQuit,
    KeepExporting,
    Export(ExportCommand),
    ExportImage(ImageCommand),
    ExportDrawing(DrawingSource),
    DrawingExport(DrawingCommand),
    ExportParameters,
    ImportParameters,
    Parameters(ParametersCommand),
    ExportConfigurations,
    ImportConfigurations,
    ConfigurationImport(ConfigurationFileCommand),
    History(HistoryCommand),
    Import {
        into: Option<FeatureId>,
    },
    ReplaceImport(FeatureId),
    ReloadImport(FeatureId),
    Drop {
        paths: Vec<PathBuf>,
        into: Option<FeatureId>,
    },
    ImportDownload(PathBuf),
    OpenSample(Sample),
    ClearRecent,
    ForgetRecent(PathBuf),
    CheckRecent,
    LoadRecentPicture(PathBuf),
    RevertToSaved,
    ExportAgain,
    ShowInFolder(PathBuf),
    OpenInSlicer(Vec<FeatureId>),
    OpenInFusionApp(Vec<FeatureId>),
    FindSlicer,
    SendToCloud(Destination),
    NameCloudSend(CloudNameCommand),
    CancelOpen,
    CancelImport,
    CancelPick,
    KeepDrawingConstruction(bool),
    InsertImage(ImageTarget),
    ChooseBackdrop,
    ExportSheet(Box<SheetJob>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutsideChangeChoice {
    Replace,
    SaveCopy,
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuardChoice {
    Save,
    DontSave,
    Cancel,
}

pub type Respond = Box<dyn FnOnce(Result<Option<PathBuf>, DialogError>) + Send>;

pub trait Dialogs {
    fn pick_model(&self, directory: Option<PathBuf>, respond: Respond);
    fn pick_save_path(&self, directory: Option<PathBuf>, file_name: String, respond: Respond);
    fn pick_template(&self, directory: Option<PathBuf>, respond: Respond);
    fn pick_template_path(&self, directory: Option<PathBuf>, file_name: String, respond: Respond);
    fn pick_export_path(
        &self,
        directory: Option<PathBuf>,
        file_name: String,
        format: ExportFormat,
        respond: Respond,
    );
    fn pick_import(&self, directory: Option<PathBuf>, respond: Respond);
    fn pick_image_path(&self, directory: Option<PathBuf>, file_name: String, respond: Respond);
    fn pick_drawing_path(
        &self,
        title: &str,
        directory: Option<PathBuf>,
        file_name: String,
        respond: Respond,
    );
    fn pick_sheet_path(&self, directory: Option<PathBuf>, file_name: String, respond: Respond);
    fn pick_parameters_path(&self, directory: Option<PathBuf>, file_name: String, respond: Respond);
    fn pick_parameters(&self, directory: Option<PathBuf>, respond: Respond);
    fn pick_configurations_path(
        &self,
        directory: Option<PathBuf>,
        file_name: String,
        respond: Respond,
    );
    fn pick_configurations(&self, directory: Option<PathBuf>, respond: Respond);
    fn pick_picture(&self, directory: Option<PathBuf>, respond: Respond);
    fn pick_backdrop(&self, directory: Option<PathBuf>, respond: Respond);
}

pub struct NativeDialogs;

impl NativeDialogs {
    fn spawn(respond: Respond, request: FileRequest) {
        contained::spawn(
            "file-dialog",
            move || portal::choose(&request),
            |unfinished| {
                Err(match unfinished {
                    Unfinished::Panicked => DialogError::Crashed,
                    Unfinished::NoThread(error) => DialogError::Thread(error),
                })
            },
            respond,
        );
    }

    fn request(
        mode: Mode,
        title: impl Into<String>,
        directory: Option<PathBuf>,
        file_name: Option<String>,
        filters: Vec<Filter>,
    ) -> FileRequest {
        FileRequest {
            mode,
            title: title.into(),
            directory,
            file_name,
            filters,
        }
    }
}

impl Dialogs for NativeDialogs {
    fn pick_model(&self, directory: Option<PathBuf>, respond: Respond) {
        let filters = vec![Filter::new(MODEL_KIND, &[FILE_EXTENSION]), Filter::any()];
        let request = Self::request(Mode::Open, "Open model", directory, None, filters);

        Self::spawn(respond, request);
    }

    fn pick_template(&self, directory: Option<PathBuf>, respond: Respond) {
        let filters = vec![Filter::new(MODEL_KIND, &[FILE_EXTENSION]), Filter::any()];
        let request = Self::request(Mode::Open, "New from template", directory, None, filters);

        Self::spawn(respond, request);
    }

    fn pick_template_path(&self, directory: Option<PathBuf>, file_name: String, respond: Respond) {
        let filters = vec![Filter::new(MODEL_KIND, &[FILE_EXTENSION])];
        let request = Self::request(
            Mode::Save,
            "Save as template",
            directory,
            Some(file_name),
            filters,
        );

        Self::spawn(respond, request);
    }

    fn pick_save_path(&self, directory: Option<PathBuf>, file_name: String, respond: Respond) {
        let filters = vec![Filter::new(MODEL_KIND, &[FILE_EXTENSION])];
        let request = Self::request(
            Mode::Save,
            "Save model",
            directory,
            Some(file_name),
            filters,
        );

        Self::spawn(respond, request);
    }

    fn pick_export_path(
        &self,
        directory: Option<PathBuf>,
        file_name: String,
        format: ExportFormat,
        respond: Respond,
    ) {
        let extensions: &[&str] = match format {
            ExportFormat::Step => &STEP_EXTENSIONS,

            ExportFormat::Stl | ExportFormat::ThreeMf | ExportFormat::Obj | ExportFormat::Gltf => {
                &[format.extension()]
            }
        };
        let filters = vec![Filter::new(format.name(), extensions)];
        let title = format!("Export {}", format.name());

        let request = Self::request(Mode::Save, title, directory, Some(file_name), filters);

        Self::spawn(respond, request);
    }

    fn pick_import(&self, directory: Option<PathBuf>, respond: Respond) {
        let every: Vec<&str> = DRAWING_IMPORT_EXTENSIONS
            .into_iter()
            .chain(STEP_IMPORT_EXTENSIONS)
            .chain(MESH_IMPORT_EXTENSIONS)
            .collect();
        let filters = vec![
            Filter::new(IMPORTABLE_KIND, &every),
            Filter::new(DRAWING_KIND, &DRAWING_IMPORT_EXTENSIONS),
            Filter::new(MODEL_EXCHANGE_KIND, &STEP_IMPORT_EXTENSIONS),
            Filter::new(MESH_KIND, &MESH_IMPORT_EXTENSIONS),
            Filter::any(),
        ];
        let request = Self::request(Mode::Open, "Import", directory, None, filters);

        Self::spawn(respond, request);
    }

    fn pick_drawing_path(
        &self,
        title: &str,
        directory: Option<PathBuf>,
        file_name: String,
        respond: Respond,
    ) {
        let filters = SketchFormat::ALL
            .map(|format| Filter::new(format.name(), &[format.extension()]))
            .to_vec();
        let request = Self::request(Mode::Save, title, directory, Some(file_name), filters);

        Self::spawn(respond, request);
    }

    fn pick_sheet_path(&self, directory: Option<PathBuf>, file_name: String, respond: Respond) {
        let mut filters = vec![Filter::new(
            sheet_export::KIND,
            &SheetFormat::ALL.map(SheetFormat::extension),
        )];

        filters.extend(
            SheetFormat::ALL.map(|format| Filter::new(format.name(), &[format.extension()])),
        );

        let request = Self::request(
            Mode::Save,
            "Export drawing sheet",
            directory,
            Some(file_name),
            filters,
        );

        Self::spawn(respond, request);
    }

    fn pick_parameters_path(
        &self,
        directory: Option<PathBuf>,
        file_name: String,
        respond: Respond,
    ) {
        let filters = vec![Filter::new(PARAMETERS_KIND, &[PARAMETERS_EXTENSION])];
        let request = Self::request(
            Mode::Save,
            "Export parameters",
            directory,
            Some(file_name),
            filters,
        );

        Self::spawn(respond, request);
    }

    fn pick_parameters(&self, directory: Option<PathBuf>, respond: Respond) {
        let filters = vec![
            Filter::new(PARAMETERS_KIND, &[PARAMETERS_EXTENSION]),
            Filter::any(),
        ];
        let request = Self::request(Mode::Open, "Import parameters", directory, None, filters);

        Self::spawn(respond, request);
    }

    fn pick_configurations_path(
        &self,
        directory: Option<PathBuf>,
        file_name: String,
        respond: Respond,
    ) {
        let filters = vec![Filter::new(CONFIGURATIONS_KIND, &[PARAMETERS_EXTENSION])];
        let request = Self::request(
            Mode::Save,
            "Export configurations",
            directory,
            Some(file_name),
            filters,
        );

        Self::spawn(respond, request);
    }

    fn pick_configurations(&self, directory: Option<PathBuf>, respond: Respond) {
        let filters = vec![
            Filter::new(CONFIGURATIONS_KIND, &[PARAMETERS_EXTENSION]),
            Filter::any(),
        ];
        let request = Self::request(
            Mode::Open,
            "Import configurations",
            directory,
            None,
            filters,
        );

        Self::spawn(respond, request);
    }

    fn pick_picture(&self, directory: Option<PathBuf>, respond: Respond) {
        let extensions = PictureFormat::extensions_of_all();
        let filters = vec![
            Filter::new(pictures::PICTURE_KIND, &extensions),
            Filter::any(),
        ];
        let request = Self::request(
            Mode::Open,
            "Insert reference image",
            directory,
            None,
            filters,
        );

        Self::spawn(respond, request);
    }

    fn pick_backdrop(&self, directory: Option<PathBuf>, respond: Respond) {
        let filters = vec![
            Filter::new(BACKDROP_KIND, &[BACKDROP_EXTENSION]),
            Filter::any(),
        ];
        let request = Self::request(Mode::Open, "Choose a sky picture", directory, None, filters);

        Self::spawn(respond, request);
    }

    fn pick_image_path(&self, directory: Option<PathBuf>, file_name: String, respond: Respond) {
        let filters = vec![Filter::new(IMAGE_KIND, &[PNG_EXTENSION])];
        let request = Self::request(
            Mode::Save,
            "Export image",
            directory,
            Some(file_name),
            filters,
        );

        Self::spawn(respond, request);
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FilesConfig {
    pub state_dir: Option<PathBuf>,
    pub recovery_dir: Option<PathBuf>,
    pub config_dir: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Folder {
    Open,
    Import,
    Export,
    Drawing,
    Parameters,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    length: u64,
    modified: Option<SystemTime>,
}

impl Stamp {
    fn of(path: &Path) -> Option<Self> {
        fs::metadata(path).ok().map(|metadata| Self {
            length: metadata.len(),
            modified: metadata.modified().ok(),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("Nothing has been exported since caditor started. Export something first")]
pub struct NothingToShow;

impl Reason for NothingToShow {
    fn reason(&self) -> Cow<'static, str> {
        Cow::Owned(self.to_string())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ExportAgainError {
    #[error(
        "Nothing has been exported from this model yet. Export it once and Export again repeats \
         that export"
    )]
    NothingExported,
    #[error("{EXPORT_RUNNING}")]
    ExportRunning,
    #[error("Waiting for the model to finish recomputing")]
    WaitingForRecompute,
    #[error("Export again never replaces the model's own file. Export to another file")]
    WouldReplaceModel,
}

impl Reason for ExportAgainError {
    fn reason(&self) -> Cow<'static, str> {
        Cow::Owned(self.to_string())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct LastExport {
    path: PathBuf,
    choices: ExportChoices,
    session: u64,
    written: BTreeMap<PathBuf, Stamp>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Purpose {
    Open,
    SaveAs,
    Template,
    SaveTemplate,
    Export(ExportFormat),
    Image,
    Drawing,
    Sheet,
    Import,
    ExportParameters,
    ImportParameters,
    ExportConfigurations,
    ImportConfigurations,
    Picture,
    Backdrop,
}

impl Purpose {
    fn folder(self) -> Option<Folder> {
        match self {
            Self::Open => Some(Folder::Open),
            Self::Import | Self::Picture | Self::Backdrop => Some(Folder::Import),
            Self::Export(_) => Some(Folder::Export),
            Self::Drawing | Self::Sheet => Some(Folder::Drawing),
            Self::ExportParameters
            | Self::ImportParameters
            | Self::ExportConfigurations
            | Self::ImportConfigurations => Some(Folder::Parameters),
            Self::SaveAs | Self::Template | Self::SaveTemplate | Self::Image => None,
        }
    }
}

enum OpenOutcome {
    Loaded {
        loaded: Box<Loaded>,
        notes: Vec<String>,
        stamp: Option<DiskStamp>,
    },
    Recoverable(Box<Recovered>),
    AlreadyOpen,
    InUse,
    Failed {
        error: LoadError,
        missing: bool,
    },
}

struct Opened {
    path: PathBuf,
    loaded: Loaded,
    notes: Vec<String>,
    origin: Origin,
    stamp: Option<DiskStamp>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Origin {
    File,
    Reload,
    Template,
    DefaultTemplate,
}

enum SaveTarget {
    Ready(PathBuf),
    Confirm(PathBuf),
    InUse(PathBuf),
    HasRecovery(PathBuf),
    Failed(PathBuf),
}

enum TemplateTarget {
    Ready(PathBuf),
    OwnFile(PathBuf),
    Refused(SaveTarget),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Output {
    Export {
        path: PathBuf,
        format: ExportFormat,
        configurations: Vec<ConfigurationFile>,
    },
    Image {
        path: PathBuf,
    },
    Drawing {
        path: PathBuf,
    },
    Sheet {
        path: PathBuf,
        format: SheetFormat,
    },
    Template {
        path: PathBuf,
    },
    Parameters {
        path: PathBuf,
    },
    Configurations {
        path: PathBuf,
    },
}

impl Output {
    fn path(&self) -> &Path {
        match self {
            Self::Export { path, .. }
            | Self::Image { path }
            | Self::Drawing { path }
            | Self::Sheet { path, .. }
            | Self::Template { path }
            | Self::Parameters { path }
            | Self::Configurations { path } => path,
        }
    }

    fn named(self) -> Self {
        match self {
            Self::Export {
                path,
                format,
                configurations,
            } => Self::Export {
                path: export::with_format_extension(path, format),
                format,
                configurations,
            },
            Self::Image { path } => Self::Image {
                path: image_export::with_png_extension(path),
            },
            Self::Drawing { path } => Self::Drawing {
                path: drawing_export::with_format_extension(path),
            },
            Self::Sheet { path, format } => Self::Sheet {
                path: sheet_export::with_format_extension(path, format),
                format,
            },
            Self::Template { path } => Self::Template {
                path: with_extension(path),
            },
            Self::Parameters { path } => Self::Parameters {
                path: parameters::with_csv_extension(path),
            },
            Self::Configurations { path } => Self::Configurations {
                path: parameters::with_csv_extension(path),
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Replacement {
    Model(PathBuf),
    Output {
        output: Output,
        replaced: Vec<PathBuf>,
    },
}

impl SaveTarget {
    fn path(&self) -> &Path {
        match self {
            Self::Ready(path)
            | Self::Confirm(path)
            | Self::InUse(path)
            | Self::HasRecovery(path)
            | Self::Failed(path) => path,
        }
    }
}

impl Replacement {
    fn path(&self) -> &Path {
        match self {
            Self::Model(path) => path,
            Self::Output { output, .. } => output.path(),
        }
    }

    fn replaced(&self) -> &[PathBuf] {
        match self {
            Self::Model(path) => slice::from_ref(path),
            Self::Output { replaced, .. } => replaced,
        }
    }

    fn kind(&self) -> &'static str {
        match self {
            Self::Model(_) => "model",
            Self::Output { .. } => "file",
        }
    }
}

enum Event {
    PictureRead {
        path: PathBuf,
        target: ImageTarget,
        session: u64,
        result: Result<pictures::ReadImage, pictures::ImageReadFailure>,
    },
    ScanFailed,
    SaveTargetChecked {
        target: SaveTarget,
        session: u64,
    },
    TemplateTargetChecked {
        target: TemplateTarget,
        session: u64,
    },
    OutputChecked {
        output: Output,
        replaced: Vec<PathBuf>,
        session: u64,
    },
    ParametersExported {
        path: PathBuf,
        exported: usize,
        result: Result<(), ParameterFileError>,
    },
    ParametersRead {
        path: PathBuf,
        session: u64,
        result: Result<Vec<ImportedParameter>, ParameterFileError>,
    },
    ConfigurationsExported {
        path: PathBuf,
        exported: usize,
        result: Result<(), ConfigurationFileError>,
    },
    ConfigurationsRead {
        path: PathBuf,
        session: u64,
        result: Result<ImportedConfigurations, ConfigurationFileError>,
    },
    PreferencesNotSaved {
        error: UpdateFailure,
        since: Settings,
    },
    Picked {
        purpose: Purpose,
        ticket: u64,
        path: Result<Option<PathBuf>, DialogError>,
    },
    Started {
        recent: RecentFiles,
        recovered: Vec<Recovered>,
    },
    Opened {
        path: PathBuf,
        since: Since,
        attempt: u64,
        outcome: OpenOutcome,
    },
    TemplatesListed {
        listed: Vec<PathBuf>,
        then: Option<(Purpose, Since)>,
    },
    ThemesListed {
        themes: Vec<UserTheme>,
        refused: Vec<Refusal>,
    },
    TemplateLoaded {
        path: PathBuf,
        origin: Origin,
        since: Since,
        attempt: u64,
        result: Result<Loaded, LoadError>,
    },
    TemplateSaved {
        path: PathBuf,
        result: Result<(), SaveError>,
    },
    Discarded {
        journal: PathBuf,
        result: Result<(), DiscardFailure>,
    },
    DiscardedAll(Vec<(PathBuf, Result<(), DiscardFailure>)>),
    Exported {
        path: PathBuf,
        report: ExportReport,
        written: BTreeMap<PathBuf, Stamp>,
    },
    SlicerFound {
        chosen: Option<PathBuf>,
        result: Result<Installation, FindError>,
    },
    SlicerSearchFailed,
    CloudSendPrepared {
        session: u64,
        destination: Destination,
        name: Option<String>,
        folder: Result<PathBuf, io::ErrorKind>,
    },
    SlicerReady {
        session: u64,
        chosen: Option<PathBuf>,
        result: Result<slicer::Prepared, PrepareError>,
    },
    FusionAppReady {
        session: u64,
        result: Result<PathBuf, crate::fusion_app::PrepareError>,
    },
    RecentChecked {
        missing: Vec<PathBuf>,
    },
    RecentPicture {
        path: PathBuf,
        outcome: RecentPicture,
    },
    RecentForgotten {
        path: PathBuf,
    },
    RecentNotSaved {
        error: UpdateFailure,
    },
    ImageExported {
        path: PathBuf,
        result: Result<SurfaceSize, ImageFailure>,
    },
    SketchExported {
        path: PathBuf,
        sketch: String,
        result: Result<SketchExported, ExportError>,
    },
    FaceExported {
        path: PathBuf,
        face: String,
        nested: bool,
        result: Result<FaceExported, ExportError>,
    },
    BothExported {
        path: PathBuf,
        name: String,
        nested: bool,
        result: Result<DrawingExported, ExportError>,
    },
    SheetExported {
        path: PathBuf,
        name: String,
        failed_views: Vec<String>,
        result: Result<SheetExported, ExportError>,
    },
    HistoryListed {
        path: PathBuf,
        result: Result<History, LoadError>,
    },
    ShownInFolder {
        path: PathBuf,
        result: Result<(), RevealError>,
    },
    VersionLoaded {
        path: PathBuf,
        restore: Restore,
        state: SavedState,
        result: Result<Loaded, LoadError>,
    },
    PreviewPrepared {
        ticket: u64,
        result: Result<Box<Prepared>, PreviewFailure>,
    },
    PreviewDrawn {
        ticket: u64,
        result: Result<Arc<ColorImage>, PictureFailure>,
    },
    Imported {
        path: PathBuf,
        session: u64,
        attempt: u64,
        into: Option<FeatureId>,
        result: Result<Box<DrawingPlan>, ImportError>,
    },
    DrawingRead {
        path: PathBuf,
        session: u64,
        attempt: u64,
        into: Option<FeatureId>,
        drawing: Box<Drawing>,
    },
    ImportedModel {
        path: PathBuf,
        session: u64,
        attempt: u64,
        replacing: Option<FeatureId>,
        result: Result<ModelImport, ImportError>,
    },
    ReplacementRefused {
        refusal: SourceRefusal,
        session: u64,
        attempt: u64,
    },
    DiskCompared {
        path: PathBuf,
        session: u64,
        last_seen: FileDigest,
        check: Option<DiskCheck>,
    },
}

impl Event {
    fn written(&self) -> Option<(WriteKind, &Path)> {
        match self {
            Self::SketchExported { path, .. }
            | Self::FaceExported { path, .. }
            | Self::BothExported { path, .. }
            | Self::SheetExported { path, .. } => Some((WriteKind::Drawing, path)),
            Self::ParametersExported { path, .. } => Some((WriteKind::Parameters, path)),
            Self::ConfigurationsExported { path, .. } => Some((WriteKind::Configurations, path)),
            Self::TemplateSaved { path, .. } => Some((WriteKind::Template, path)),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
enum DiscardFailure {
    #[error("{0}")]
    Refused(DiscardError),
    #[error("caditor ran into an internal error while removing them")]
    Crashed,
}

enum Intent {
    New,
    Empty,
    Template(Option<PathBuf>),
    Sample(Sample),
    Open(Option<PathBuf>),
    Reload(PathBuf),
    Restore { journal: PathBuf, suppressed: bool },
    Replace(Box<Opened>),
    Quit,
}

enum AfterSave {
    Continue(Intent),
    Quit,
}

impl AfterSave {
    fn intent(self) -> Intent {
        match self {
            Self::Continue(intent) => intent,
            Self::Quit => Intent::Quit,
        }
    }
}

struct StorageClosing {
    closing: Closing,
    since: Instant,
    model: Since,
}

struct Candidate {
    recovered: Recovered,
    open_file_on_discard: bool,
}

struct Report {
    heading: String,
    intro: Option<&'static str>,
    issues: Vec<String>,
}

struct Importing {
    path: Option<PathBuf>,
    into: Option<FeatureId>,
    replacing: Option<FeatureId>,
    stopped: Arc<AtomicBool>,
    progress: Arc<ReadingProgress>,
}

impl Importing {
    fn picking(into: Option<FeatureId>, replacing: Option<FeatureId>) -> Self {
        Self {
            path: None,
            into,
            replacing,
            stopped: Arc::new(AtomicBool::new(false)),
            progress: Arc::default(),
        }
    }

    fn reading(path: PathBuf, into: Option<FeatureId>, replacing: Option<FeatureId>) -> Self {
        Self {
            path: Some(path),
            ..Self::picking(into, replacing)
        }
    }

    fn token(&self) -> CancelToken {
        stop_token(&self.stopped)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WriteKind {
    Drawing,
    Parameters,
    Configurations,
    Template,
}

struct PendingWrite {
    kind: WriteKind,
    path: PathBuf,
}

impl PendingWrite {
    fn description(&self) -> String {
        let name = display_name(Some(&self.path));
        match self.kind {
            WriteKind::Drawing => format!("Writing the drawing “{name}”…"),
            WriteKind::Parameters => format!("Writing the parameters “{name}”…"),
            WriteKind::Configurations => format!("Writing the configurations “{name}”…"),
            WriteKind::Template => format!("Saving the template “{name}”…"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Since {
    session: u64,
    revision: u64,
}

impl Since {
    fn now(model: &Model) -> Self {
        Self {
            session: model.session(),
            revision: model.revision(),
        }
    }

    fn has_new_unsaved_changes(self, model: &Model) -> bool {
        model.revision() != self.revision && model.is_dirty()
    }
}

struct ExportWait {
    since: Instant,
    stopping: bool,
    model: Since,
}

impl ExportWait {
    fn waiting(model: Since) -> Self {
        Self {
            since: Instant::now(),
            stopping: false,
            model,
        }
    }

    fn stop(&mut self) {
        self.since = Instant::now();
        self.stopping = true;
    }
}

struct Opening {
    path: PathBuf,
    origin: Origin,
    stopped: Arc<AtomicBool>,
}

impl Opening {
    fn new(path: PathBuf, origin: Origin) -> Self {
        Self {
            path,
            origin,
            stopped: Arc::new(AtomicBool::new(false)),
        }
    }

    fn token(&self) -> CancelToken {
        stop_token(&self.stopped)
    }
}

fn stop_token(stopped: &Arc<AtomicBool>) -> CancelToken {
    let stopped = Arc::clone(stopped);
    CancelToken::new(move || stopped.load(Ordering::Relaxed))
}

pub type ModelReader = Arc<
    dyn Fn(&Path, &CancelToken, &ReadingProgress) -> Result<ModelImport, ImportError> + Send + Sync,
>;

pub type ModelLoader = Arc<dyn Fn(&Path, &CancelToken) -> Result<Loaded, LoadError> + Send + Sync>;

pub type Scanner = Arc<dyn Fn(Option<&Path>, &[PathBuf]) -> Vec<Recovered> + Send + Sync>;

struct Scanning(Arc<AtomicBool>);

impl Drop for Scanning {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

struct Queued {
    path: PathBuf,
    into: Option<FeatureId>,
    session: u64,
    downloaded: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum DiscardPrompt {
    One(PathBuf),
    All,
}

type Job = Box<dyn FnOnce() + Send>;

pub struct Files {
    config: FilesConfig,
    dialogs: Box<dyn Dialogs>,
    make_waker: WakerFactory,
    events: Sender<Event>,
    inbox: Receiver<Event>,
    jobs: Option<Sender<Job>>,
    writing: Vec<PendingWrite>,
    recent: RecentFiles,
    recoverable: Vec<Candidate>,
    recovery_open: bool,
    confirm_discard: Option<DiscardPrompt>,
    guard: Option<Intent>,
    after_save: Option<AfterSave>,
    report: Option<Report>,
    opening: Option<Opening>,
    open_attempt: u64,
    model_loader: ModelLoader,
    scanner: Scanner,
    scanning: Arc<AtomicBool>,
    settled_journals: BTreeSet<PathBuf>,
    kept_journals: BTreeSet<PathBuf>,
    importing: Option<Importing>,
    import_attempt: u64,
    model_reader: ModelReader,
    arranging: Option<Arranging>,
    scaling: Option<Scaling>,
    queued_imports: VecDeque<Queued>,
    exporter: Exporter,
    image: ImageExporter,
    drawing: DrawingExporter,
    sheet: Option<Box<SheetJob>>,
    drawing_construction: Construction,
    sheet_format: SheetFormat,
    import_placement: StartingPlacement,
    placement_to_remember: Option<StartingPlacement>,
    history: VersionHistory,
    picking: Option<(u64, Purpose, Since)>,
    pick_ticket: u64,
    confirm_replace: Option<(Replacement, u64)>,
    changed_on_disk: Option<(PathBuf, u64)>,
    on_disk: DiskWatch,
    closing: Option<StorageClosing>,
    waiting_for_exports: Option<ExportWait>,
    stored_settings: Option<Settings>,
    templates: Templates,
    themes: UserThemes,
    default_template: Option<String>,
    recent_listed: RecentListed,
    startup: Startup,
    open_last: bool,
    parameter_import: Option<ParameterImportDraft>,
    image_target: Option<ImageTarget>,
    backdrop_to_remember: Option<PathBuf>,
    configuration_import: Option<ConfigurationImportDraft>,
    quit: bool,
    saved_folder: Option<PathBuf>,
    folders: BTreeMap<Folder, PathBuf>,
    last_export: Option<LastExport>,
    shown_export: Option<PathBuf>,
    revealer: Revealer,
    exports_to_remember: Option<RememberedExports>,
    missing_recent: BTreeSet<PathBuf>,
    recent_pictures: RecentPictures,
    own_threads_running: Arc<AtomicUsize>,
    slicing: Slicing,
    fusion_app: FusionApp,
    cloud_sending: CloudSending,
}

impl Files {
    pub fn new(config: FilesConfig, dialogs: Box<dyn Dialogs>, make_waker: WakerFactory) -> Self {
        let (events, inbox) = mpsc::channel();
        let templates = Templates::in_config(config.config_dir.as_deref());
        let themes = UserThemes::in_config(config.config_dir.as_deref());
        Self {
            config,
            dialogs,
            make_waker,
            events,
            inbox,
            jobs: None,
            writing: Vec::new(),
            recent: RecentFiles::default(),
            recoverable: Vec::new(),
            recovery_open: false,
            confirm_discard: None,
            guard: None,
            after_save: None,
            report: None,
            opening: None,
            open_attempt: 0,
            model_loader: Arc::new(load_cancellable),
            scanner: Arc::new(scan),
            scanning: Arc::default(),
            settled_journals: BTreeSet::new(),
            kept_journals: BTreeSet::new(),
            importing: None,
            import_attempt: 0,
            model_reader: Arc::new(import::read_model),
            arranging: None,
            scaling: None,
            queued_imports: VecDeque::new(),
            exporter: Exporter::default(),
            image: ImageExporter::default(),
            drawing: DrawingExporter::default(),
            sheet: None,
            drawing_construction: Construction::LeftOut,
            sheet_format: SheetFormat::default(),
            import_placement: StartingPlacement::default(),
            placement_to_remember: None,
            history: VersionHistory::default(),
            picking: None,
            pick_ticket: 0,
            confirm_replace: None,
            changed_on_disk: None,
            on_disk: DiskWatch::default(),
            closing: None,
            waiting_for_exports: None,
            stored_settings: None,
            templates,
            themes,
            default_template: None,
            recent_listed: RecentListed::default(),
            startup: Startup::default(),
            open_last: false,
            parameter_import: None,
            image_target: None,
            backdrop_to_remember: None,
            configuration_import: None,
            quit: false,
            saved_folder: None,
            folders: BTreeMap::new(),
            last_export: None,
            shown_export: None,
            revealer: Arc::new(reveal::show),
            exports_to_remember: None,
            missing_recent: BTreeSet::new(),
            recent_pictures: RecentPictures::default(),
            own_threads_running: Arc::default(),
            slicing: Slicing::default(),
            fusion_app: FusionApp::default(),
            cloud_sending: CloudSending::default(),
        }
    }

    pub fn start(&mut self, open: Option<PathBuf>, model: &mut Model) {
        let state_dir = self.config.state_dir.clone();
        let recovery_dir = self.config.recovery_dir.clone();
        let scanner = Arc::clone(&self.scanner);

        self.scanning.store(true, Ordering::SeqCst);

        let scanning = Scanning(Arc::clone(&self.scanning));

        self.spawn(
            move || {
                let recent = state_dir
                    .as_deref()
                    .map(RecentFiles::load)
                    .unwrap_or_default();
                let recovered = scanner(recovery_dir.as_deref(), recent.paths());

                drop(scanning);
                Event::Started { recent, recovered }
            },
            || Event::ScanFailed,
        );
        self.list_templates(None, model);
        self.list_themes();
        self.find_slicer();
        self.open_last = open.is_none() && self.startup == Startup::LastModel;
        match open {
            Some(path) if !is_model_file(&path) && has_importable_extension(&path) => {
                self.dropped(vec![path], None, model)
            }

            Some(path) => self.perform(FileCommand::OpenPath(path), model),
            None => {}
        }
    }

    #[cfg(test)]
    pub fn read_models_with(&mut self, reader: ModelReader) {
        self.model_reader = reader;
    }

    #[cfg(test)]
    pub fn load_models_with(&mut self, loader: ModelLoader) {
        self.model_loader = loader;
    }

    #[cfg(test)]
    pub fn scan_with(&mut self, scanner: Scanner) {
        self.scanner = scanner;
    }

    #[cfg(test)]
    pub fn own_threads_delivered(&self) -> bool {
        self.own_threads_running.load(Ordering::SeqCst) == 0
    }

    #[cfg(test)]
    pub fn arranging(&self) -> Option<&Arranging> {
        self.arranging.as_ref()
    }

    #[cfg(test)]
    pub fn is_opening(&self) -> bool {
        self.opening.is_some()
    }

    fn leaving(&self) -> bool {
        self.closing.is_some() || self.quit
    }

    pub fn should_quit(&self) -> bool {
        self.quit
    }

    pub fn is_importing(&self) -> bool {
        self.importing.is_some()
            || self.arranging.is_some()
            || self.scaling.is_some()
            || !self.queued_imports.is_empty()
    }

    pub fn is_blocking(&self) -> bool {
        self.guard.is_some()
            || self.closing.is_some()
            || self.waiting_for_exports.is_some()
            || self.confirm_replace.is_some()
            || self.changed_on_disk.is_some()
            || self.on_disk.asking().is_some()
            || self.opening.is_some()
            || self.report.is_some()
            || self.arranging.is_some()
            || self.scaling.is_some()
            || self.cloud_naming().is_some()
            || self.showing_recovery()
            || self.exporter.is_open()
            || self.image.is_open()
            || self.drawing.is_open()
            || self.history.is_open()
            || self.parameter_import.is_some()
            || self.configuration_import.is_some()
            || self.picking.is_some()
    }

    pub fn saved_folder(&self) -> Option<&Path> {
        self.saved_folder.as_deref()
    }

    pub fn recent(&self) -> &[PathBuf] {
        let paths = self.recent.paths();
        paths.get(..self.recent_listed.count()).unwrap_or(paths)
    }

    pub fn is_missing(&self, path: &Path) -> bool {
        self.missing_recent.contains(path)
    }

    fn export_again_target(&self, model: &Model) -> Result<&LastExport, ExportAgainError> {
        let last = self
            .last_export
            .as_ref()
            .filter(|last| last.session == model.session())
            .ok_or(ExportAgainError::NothingExported)?;

        if self.exporter.is_running() {
            return Err(ExportAgainError::ExportRunning);
        }

        if matches!(model.status(), RecomputeStatus::Running { .. }) {
            return Err(ExportAgainError::WaitingForRecompute);
        }

        if model.path() == Some(last.path.as_path()) {
            return Err(ExportAgainError::WouldReplaceModel);
        }
        Ok(last)
    }

    #[cfg(test)]
    pub fn reveal_with(&mut self, revealer: Revealer) {
        self.revealer = revealer;
    }

    pub fn export_to_show(&self) -> Result<&Path, NothingToShow> {
        self.shown_export.as_deref().ok_or(NothingToShow)
    }

    fn offering_folder(&mut self, notice: Notice, path: &Path) -> Notice {
        if notice.kind != NoticeKind::Success || notice.action.is_some() {
            return notice;
        }

        self.shown_export = Some(path.to_owned());
        notice.offering(NoticeAction::ShowInFolder(path.to_owned()))
    }

    fn show_in_folder(&mut self, path: PathBuf) {
        let revealer = Arc::clone(&self.revealer);
        let failed = path.clone();

        self.spawn(
            move || {
                let result = revealer(&path);
                Event::ShownInFolder { path, result }
            },
            move || Event::ShownInFolder {
                path: failed,
                result: Err(RevealError::Unavailable(io::ErrorKind::Other)),
            },
        );
    }

    pub fn export_again_name(&self, model: &Model) -> Result<String, ExportAgainError> {
        self.export_again_target(model)
            .map(|last| display_name(Some(&last.path)))
    }

    pub fn keeps_drawing_construction(&self) -> bool {
        self.drawing_construction == Construction::OnLayer
    }

    pub fn has_recoverable(&self) -> bool {
        !self.recoverable.is_empty()
    }

    pub fn first_recoverable(&self) -> Option<(PathBuf, usize)> {
        self.recoverable.first().map(|candidate| {
            (
                candidate.recovered.journal.clone(),
                candidate.recovered.changes(),
            )
        })
    }

    fn showing_recovery(&self) -> bool {
        self.recovery_open && !self.recoverable.is_empty()
    }

    pub fn after_failed_frame(&mut self, model: &Model) {
        self.exporter.perform(ExportCommand::Hide, model);
        self.exporter.after_failed_frame();
        self.image.perform(ImageCommand::Hide, model);
        self.image.after_failed_frame();
        self.drawing.hide();
        self.history.close();
        self.report = None;
        self.arranging = None;
        self.scaling = None;
        self.close_cloud_naming();
        self.recovery_open = false;
        self.confirm_discard = None;
    }

    pub fn perform(&mut self, command: FileCommand, model: &mut Model) {
        match command {
            FileCommand::New => self.request(Intent::New, model),
            FileCommand::NewEmpty => self.request(Intent::Empty, model),
            FileCommand::NewFromTemplate(path) => self.request(Intent::Template(path), model),

            FileCommand::SaveAsTemplate => {
                if self.picking.is_none() {
                    self.list_templates(Some(Purpose::SaveTemplate), model);
                }
            }

            FileCommand::ListTemplates => self.list_templates(None, model),
            FileCommand::ListThemes => self.list_themes(),
            FileCommand::OpenSample(sample) => self.request(Intent::Sample(sample), model),
            FileCommand::Open => self.request(Intent::Open(None), model),
            FileCommand::OpenPath(path) => self.request(Intent::Open(Some(path)), model),
            FileCommand::Quit if self.closing.is_some() || self.waiting_for_exports.is_some() => {}
            FileCommand::Quit => self.request(Intent::Quit, model),
            FileCommand::Restore(journal) => self.request(
                Intent::Restore {
                    journal,
                    suppressed: false,
                },
                model,
            ),
            FileCommand::RestoreSuppressed(journal) => self.request(
                Intent::Restore {
                    journal,
                    suppressed: true,
                },
                model,
            ),
            FileCommand::Save => self.save(model),

            FileCommand::SaveAs => {
                self.pick(Purpose::SaveAs, model);
            }

            FileCommand::Guard(choice) => {
                let Some(intent) = self.guard.take() else {
                    return;
                };
                match choice {
                    GuardChoice::Save => {
                        self.stop_picking(model);
                        self.after_save = Some(AfterSave::Continue(intent));
                        self.save(model);
                    }

                    GuardChoice::DontSave => self.run(intent, model),
                    GuardChoice::Cancel => {}
                }
            }

            FileCommand::OutsideChange(choice) => {
                self.drop_outside_change_of_another_model(model);

                let Some((path, _)) = self.changed_on_disk.take() else {
                    return;
                };
                match choice {
                    OutsideChangeChoice::Replace => model.save_replacing_outside_changes(path),
                    OutsideChangeChoice::SaveCopy => self.pick_save_path(model),
                    OutsideChangeChoice::Cancel => self.after_save = None,
                }
            }

            FileCommand::CheckOnDisk => self.check_on_disk(model),
            FileCommand::OnDisk(DiskChoice::Dismiss) => self.on_disk.dismiss(),
            FileCommand::OnDisk(DiskChoice::Reload) => self.reload(model),
            FileCommand::Reload(choice) => self.reload_chosen(choice, model),
            FileCommand::ShowRecovery => self.recovery_open = true,

            FileCommand::HideRecovery => {
                self.recovery_open = false;
                self.confirm_discard = None;
            }

            FileCommand::AskDiscard(journal) => {
                self.confirm_discard = Some(DiscardPrompt::One(journal));
            }

            FileCommand::AskDiscardAll => self.confirm_discard = Some(DiscardPrompt::All),
            FileCommand::KeepRecovered => self.confirm_discard = None,
            FileCommand::KeepAndOpen(journal) => self.keep_and_open(&journal, model),

            FileCommand::Discard(journal) => {
                self.confirm_discard = None;

                let failed = journal.clone();

                self.spawn(
                    move || Event::Discarded {
                        result: caditor_file::discard(&journal).map_err(DiscardFailure::Refused),
                        journal,
                    },
                    move || Event::Discarded {
                        journal: failed,
                        result: Err(DiscardFailure::Crashed),
                    },
                );
            }

            FileCommand::DiscardAll => {
                self.confirm_discard = None;

                let journals: Vec<PathBuf> = self
                    .recoverable
                    .iter()
                    .filter(|candidate| candidate.recovered.writer.is_ended_here())
                    .map(|candidate| candidate.recovered.journal.clone())
                    .collect();

                if journals.is_empty() {
                    return;
                }

                let failed = journals.clone();

                self.spawn(
                    move || {
                        let results = journals
                            .into_iter()
                            .map(|journal| {
                                let result = caditor_file::discard(&journal)
                                    .map_err(DiscardFailure::Refused);
                                (journal, result)
                            })
                            .collect();
                        Event::DiscardedAll(results)
                    },
                    move || {
                        Event::DiscardedAll(
                            failed
                                .into_iter()
                                .map(|journal| (journal, Err(DiscardFailure::Crashed)))
                                .collect(),
                        )
                    },
                );
            }

            FileCommand::DismissReport => self.report = None,
            FileCommand::ImportOptions(command) => self.import_options(command, model),
            FileCommand::ImportUnit(command) => self.import_unit(command, model),

            FileCommand::Replace(confirmed) => {
                let Some((replacement, session)) = self.confirm_replace.take() else {
                    return;
                };
                if !confirmed || self.leaving() {
                    self.drop_replacement(&replacement);
                } else if session != model.session() {
                    self.drop_replacement(&replacement);
                    model.set_notice(not_written_for_another_model(replacement.path()));
                } else {
                    match replacement {
                        Replacement::Model(path) => model.save_to(path),
                        Replacement::Output { output, .. } => self.start_output(output, model),
                    }
                }
            }

            FileCommand::QuitAnyway => {
                if self.closing.take().is_some() {
                    log::warn!("quitting before the storage worker finished");
                    self.quit = true;
                }

                if let Some(waiting) = self.waiting_for_exports.take() {
                    log::warn!("quitting before a cancelled export finished");
                    self.stop_waiting_for_exports(&waiting, model);
                }
            }

            FileCommand::StopExportsAndQuit => {
                if let Some(waiting) = &mut self.waiting_for_exports {
                    waiting.stop();
                    self.exporter.perform(ExportCommand::Cancel, model);
                    self.image.perform(ImageCommand::Cancel, model);
                }
            }

            FileCommand::KeepExporting => self.waiting_for_exports = None,

            FileCommand::Export(command) => {
                self.exporter.perform(command, model);
                match command {
                    ExportCommand::Choose => {
                        self.pick(Purpose::Export(self.exporter.format()), model);
                    }

                    ExportCommand::OpenInSlicer => self.open_in_slicer(model, Vec::new()),

                    ExportCommand::OpenInFusionApp => {
                        self.open_in_fusion_app(model, Vec::new());
                    }

                    ExportCommand::Show => self.find_slicer(),
                    _ => {}
                }
            }

            FileCommand::ExportImage(command) => {
                self.image.perform(command, model);

                if matches!(command, ImageCommand::Choose(_)) {
                    self.pick(Purpose::Image, model);
                }
            }

            FileCommand::ExportDrawing(source) => {
                if self.picking.is_some() {
                    return;
                }

                self.drawing.show(source);
            }

            FileCommand::ExportParameters => {
                if self.picking.is_none() {
                    self.ask_parameter_export(model);
                }
            }

            FileCommand::ImportParameters => {
                self.pick(Purpose::ImportParameters, model);
            }

            FileCommand::InsertImage(target) => self.insert_image(target, model),

            FileCommand::ChooseBackdrop => {
                self.pick(Purpose::Backdrop, model);
            }

            FileCommand::Parameters(command) => self.parameter_import_command(command, model),

            FileCommand::ExportConfigurations => {
                if self.picking.is_none() {
                    self.ask_configuration_export(model);
                }
            }

            FileCommand::ImportConfigurations => {
                self.pick(Purpose::ImportConfigurations, model);
            }

            FileCommand::ConfigurationImport(command) => {
                self.configuration_import_command(command, model);
            }

            FileCommand::ExportSheet(job) => {
                if self.picking.is_none() {
                    self.sheet = Some(job);
                    self.pick(Purpose::Sheet, model);
                }
            }

            FileCommand::DrawingExport(command) => {
                self.drawing.perform(command);

                if command == DrawingCommand::Choose && self.drawing.source().is_some() {
                    self.pick(Purpose::Drawing, model);
                }
            }

            FileCommand::History(command) => self.history_command(command, model),

            FileCommand::Import { into } => {
                if self.importing.is_some() {
                    model.set_notice(Notice::warning(IMPORT_RUNNING));
                    return;
                }

                if self.picking.is_some() {
                    return;
                }

                self.importing = Some(Importing::picking(into, None));
                self.pick(Purpose::Import, model);
            }

            FileCommand::ReplaceImport(feature) => {
                if self.importing.is_some() {
                    model.set_notice(Notice::warning(IMPORT_RUNNING));
                    return;
                }

                if self.picking.is_some() {
                    return;
                }

                self.importing = Some(Importing::picking(None, Some(feature)));
                self.pick(Purpose::Import, model);
            }

            FileCommand::ReloadImport(feature) => {
                if self.importing.is_some() {
                    model.set_notice(Notice::warning(IMPORT_RUNNING));
                    return;
                }
                match import::kept_source(model.document(), feature) {
                    Ok(kept) => self.replace_import(
                        kept.path,
                        feature,
                        ReplacementSource::Kept { name: kept.name },
                        model,
                    ),
                    Err(error) => model.set_notice(Notice::warning(error.to_string())),
                }
            }

            FileCommand::Drop { paths, into } => self.dropped(paths, into, model),
            FileCommand::ImportDownload(path) => self.queue_download(path, model),

            FileCommand::ClearRecent => {
                self.missing_recent.clear();
                self.change_recent(RecentChange::Cleared, None);
            }

            FileCommand::ForgetRecent(path) => self.forget_on_request(&path),
            FileCommand::CheckRecent => self.check_recent(),
            FileCommand::LoadRecentPicture(path) => self.load_recent_picture(path),
            FileCommand::RevertToSaved => revert_to_saved(model),
            FileCommand::ExportAgain => self.export_again(model),
            FileCommand::ShowInFolder(path) => self.show_in_folder(path),
            FileCommand::OpenInSlicer(only) => self.open_in_slicer(model, only),
            FileCommand::OpenInFusionApp(only) => self.open_in_fusion_app(model, only),
            FileCommand::FindSlicer => self.find_slicer(),
            FileCommand::SendToCloud(destination) => self.send_to_cloud(destination, model),
            FileCommand::NameCloudSend(command) => self.name_cloud_send(command, model),

            FileCommand::KeepDrawingConstruction(keep) => {
                self.drawing_construction = if keep {
                    Construction::OnLayer
                } else {
                    Construction::LeftOut
                };
            }

            FileCommand::CancelPick => self.stop_picking(model),
            FileCommand::CancelOpen => self.abandon_open(),
            FileCommand::CancelImport => self.cancel_import(model),
        }
    }

    fn dropped(&mut self, paths: Vec<PathBuf>, into: Option<FeatureId>, model: &mut Model) {
        if self.is_blocking() {
            model.set_notice(Notice::warning(
                "Finish with the open dialog before dropping files on caditor.",
            ));
            return;
        }

        let models = paths.iter().filter(|path| is_model_file(path)).count();
        match (models, paths.as_slice()) {
            (0, _) if self.is_importing() => {
                model.set_notice(Notice::warning(
                    "An import is already running. Drop the files again once it has finished.",
                ));
            }

            (0, _) => {
                let session = model.session();

                self.queued_imports
                    .extend(paths.into_iter().map(|path| Queued {
                        path,
                        into,
                        session,
                        downloaded: false,
                    }));
                self.import_next(model);
            }

            (1, [path]) => self.request(Intent::Open(Some(path.clone())), model),
            _ => model.set_notice(Notice::warning(drop_target::MIXED)),
        }
    }

    fn import_options(&mut self, command: ImportOptionsCommand, model: &Model) {
        match command {
            ImportOptionsCommand::Cancel => self.arranging = None,

            ImportOptionsCommand::Confirm => {
                if let Some(arranging) = &self.arranging {
                    let placement = arranging.placement();

                    self.import_placement = placement;
                    self.placement_to_remember = Some(placement);
                }

                if let Some(Arranging {
                    path,
                    into,
                    drawing,
                    arrangement,
                    ..
                }) = self.arranging.take()
                {
                    self.plan_again(path, into, drawing, arrangement, model);
                }
            }

            command => {
                if let Some(arranging) = &mut self.arranging {
                    arranging.perform(command);
                }
            }
        }
    }

    fn import_unit(&mut self, command: ImportUnitCommand, model: &mut Model) {
        match command {
            ImportUnitCommand::Cancel => self.scaling = None,

            ImportUnitCommand::Choose(unit) => {
                if let Some(scaling) = &mut self.scaling {
                    scaling.chosen = unit;
                }
            }

            ImportUnitCommand::Confirm => {
                let Some(scaling) = self.scaling.take() else {
                    return;
                };

                if scaling.session != model.session() {
                    return;
                }
                if scaling.keeps_the_guess() {
                    self.report_placed(import::place_bodies(
                        model,
                        &scaling.path,
                        Ok(scaling.imported),
                    ));
                } else {
                    self.read_in(scaling.path, scaling.chosen, model);
                }
            }
        }
    }

    fn report_placed(&mut self, report: Option<import::ImportReport>) {
        if let Some(report) = report {
            self.report = Some(Report {
                heading: report.heading,
                intro: None,
                issues: report.notes,
            });
        }
    }

    fn queue_download(&mut self, path: PathBuf, model: &Model) {
        self.queued_imports.push_back(Queued {
            path,
            into: None,
            session: model.session(),
            downloaded: true,
        });
        self.import_next(model);
    }

    fn import_next(&mut self, model: &Model) {
        if self.importing.is_some()
            || self.arranging.is_some()
            || self.scaling.is_some()
            || self.report.is_some()
            || self.picking.is_some()
        {
            return;
        }

        let session = model.session();

        while let Some(queued) = self.queued_imports.front() {
            if queued.session == session && queued.downloaded && self.is_blocking() {
                return;
            }

            let Some(queued) = self.queued_imports.pop_front() else {
                return;
            };

            if queued.session == session {
                self.import(queued.path, queued.into, model);
                return;
            }
        }
    }

    fn history_command(&mut self, command: HistoryCommand, model: &mut Model) {
        match command {
            HistoryCommand::Show => match model.path() {
                Some(path) => {
                    self.history.open(path.to_path_buf());
                    self.list_versions();
                }

                None => model.set_notice(Notice::warning(
                    "Save the model first; from then on every save keeps the version before it.",
                )),
            },
            HistoryCommand::Hide => self.history.close(),

            HistoryCommand::Preview { index, canvas } => {
                self.preview_version(index, canvas, model);
            }

            HistoryCommand::StopPreview => self.history.stop_preview(),

            HistoryCommand::Keep { index, kept } => {
                if let Some((path, digest)) = self.history.start_keeping(index)
                    && !model.keep_version(KeepRequest {
                        path,
                        index,
                        digest,
                        kept,
                    })
                {
                    self.history.finish_keeping();
                }
            }

            HistoryCommand::Restore(index) => {
                if let Some((path, version, restore)) = self.history.start_restoring(index) {
                    let state = version.state;
                    let (failed_path, failed_state) = (path.clone(), state.clone());

                    self.spawn(
                        move || Event::VersionLoaded {
                            result: load_listed_version(&path, index, &version.digest),
                            path,
                            restore,
                            state,
                        },
                        move || Event::VersionLoaded {
                            path: failed_path,
                            restore,
                            state: failed_state,
                            result: Err(internal_load_error()),
                        },
                    );
                }
            }
        }
    }

    fn preview_version(&mut self, index: usize, canvas: Canvas, model: &Model) {
        let Some((path, digest, started)) = self.history.start_preview(index) else {
            return;
        };
        let Started {
            ticket,
            cancel,
            progress,
        } = started;

        self.spawn_own(
            "preview",
            move || Event::PreviewPrepared {
                ticket,
                result: version_preview::prepare(&path, index, &digest, canvas, &progress, &cancel)
                    .map(Box::new),
            },
            move || Event::PreviewPrepared {
                ticket,
                result: Err(PreviewFailure::Crashed),
            },
        );
        self.history.compare_preview(model);
    }

    fn preview_prepared(
        &mut self,
        ticket: u64,
        result: Result<Box<Prepared>, PreviewFailure>,
        model: &Model,
    ) {
        if let Some(preview) = self.history.preview_mut(ticket) {
            preview.prepared(result.map(|prepared| *prepared));
            self.history.compare_preview(model);
        }
    }

    #[cfg(test)]
    pub fn version_preview(&self) -> Option<&version_preview::Preview> {
        self.history.preview()
    }

    pub fn preview_picture(&self) -> Option<&Snapshot> {
        self.history.preview()?.waiting_picture()
    }

    pub fn preview_rendered(&mut self, rows: Result<ReadPixels, ImageError>) {
        let Some(ticket) = self.history.preview().map(|preview| preview.ticket) else {
            return;
        };
        let Some(preview) = self.history.preview_mut(ticket) else {
            return;
        };
        match rows {
            Err(ImageError::Busy) => {}
            Err(error) => preview.set_picture(Picture::Failed(PictureFailure::Drawing(error))),

            Ok(rows) => {
                preview.set_picture(Picture::Drawing);
                self.spawn_own(
                    "preview",
                    move || Event::PreviewDrawn {
                        ticket,
                        result: version_preview::read_picture(rows),
                    },
                    move || Event::PreviewDrawn {
                        ticket,
                        result: Err(PictureFailure::Crashed),
                    },
                );
            }
        }
    }

    fn list_versions(&mut self) {
        if let Some(path) = self.history.path().cloned() {
            let failed = path.clone();

            self.spawn(
                move || Event::HistoryListed {
                    result: caditor_file::history(&path),
                    path,
                },
                move || Event::HistoryListed {
                    path: failed,
                    result: Err(internal_load_error()),
                },
            );
        }
    }

    #[cfg(test)]
    pub fn version_arrives(
        &mut self,
        index: usize,
        result: Result<Loaded, LoadError>,
        model: &mut Model,
    ) {
        if let Some((path, version, restore)) = self.history.start_restoring(index) {
            self.version_loaded(&path, restore, &version.state, result, model);
        }
    }

    fn version_loaded(
        &mut self,
        path: &Path,
        restore: Restore,
        state: &SavedState,
        result: Result<Loaded, LoadError>,
        model: &mut Model,
    ) {
        self.history.finish_restoring(restore, path, &result);

        if matches!(result, Err(LoadError::VersionsChanged))
            && self.history.path().map(PathBuf::as_path) == Some(path)
        {
            self.list_versions();
        }

        if model.path() != Some(path) {
            model.set_notice(Notice::warning(format!(
                "The earlier version of “{}” was not restored, because another model is open now.",
                display_name(Some(path))
            )));
            return;
        }
        match result {
            Ok(loaded) if loaded.document.same_content(model.document()) => {
                model.set_notice(Notice::info("That version is the same as the model now."));
            }

            Ok(loaded) => {
                let transaction = model
                    .document()
                    .transaction_to(&loaded.document, "Restore earlier version");
                let revision = model.revision();

                model.perform(Action::Apply(transaction));

                if model.revision() == revision {
                    return;
                }

                self.history.close();
                if loaded.issues.is_empty() {
                    model.set_notice(Notice::success(format!(
                        "Restored the version saved {}. Undo brings back what you had.",
                        history::when_saved(state)
                    )));
                } else {
                    self.report = Some(Report {
                        heading: format!(
                            "Parts of the version of “{}” could not be read",
                            display_name(Some(path))
                        ),
                        intro: Some(
                            "The rest of the version was restored. Undo brings back what you had.",
                        ),
                        issues: loaded.issues,
                    });
                    model.set_notice(Notice::warning(format!(
                        "Restored what could be read of the version saved {}. Undo brings back \
                         what you had.",
                        history::when_saved(state)
                    )));
                }
            }

            Err(error) => model.set_notice(Notice::failure(format!(
                "Could not restore that version: {error}."
            ))),
        }
    }

    #[cfg(test)]
    pub fn exporter_includes(&self, body: FeatureId) -> bool {
        self.exporter.includes(body)
    }

    #[cfg(test)]
    pub fn export_bodies_with(&mut self, writer: export::BodyWriter) {
        self.exporter.write_with(writer);
    }

    pub fn image_job(&mut self) -> Option<RenderJob> {
        self.image.render_job()
    }

    pub fn thumbnail_job(&mut self) -> Option<ThumbnailJob> {
        self.exporter.thumbnail_job()
    }

    pub fn thumbnail_rendered(&mut self, rows: Result<ReadPixels, ImageError>) {
        self.exporter.thumbnail_rendered(rows);
    }

    #[cfg(test)]
    pub fn is_exporting_image(&self) -> bool {
        self.image.is_running()
    }

    pub fn image_rendered(&mut self, pixels: Result<ReadPixels, ImageError>, model: &mut Model) {
        let events = self.events.clone();
        let wake = (self.make_waker)();

        let refused = self.image.rendered(
            pixels,
            Box::new(move |path, result| {
                if events.send(Event::ImageExported { path, result }).is_ok() {
                    wake();
                }
            }),
        );

        if let Some(notice) = refused {
            model.set_notice(notice);
        }
    }

    pub fn poll(&mut self, model: &mut Model, editing: &mut SketchEditing) -> bool {
        self.exporter.sync(model);
        self.image.sync(model);

        let mut changed = false;

        if let Some(closed) = self.closing.take_if(|closing| closing.closing.finished()) {
            self.closed(&closed, model);
            changed = true;
        }

        for event in model.take_file_events() {
            changed = true;
            match event {
                FileEvent::Saved(path) => {
                    self.on_disk.forget();
                    self.saved_folder = path.parent().map(Path::to_path_buf);

                    if self.history.path() == Some(&path) {
                        self.list_versions();
                    }

                    self.remember(path);

                    if let Some(after) = self.after_save.take() {
                        self.request(after.intent(), model);
                    }
                }

                FileEvent::VersionKept(path) => {
                    self.history.finish_keeping();

                    if self.history.path() == Some(&path) {
                        self.list_versions();
                    }
                }

                FileEvent::KeepFailed(path) => {
                    self.history.finish_keeping();

                    if self.history.path() == Some(&path) {
                        self.list_versions();
                    }
                }

                FileEvent::SaveFailed => {
                    if let Some(AfterSave::Quit) = self.after_save.take() {
                        self.request(Intent::Quit, model);
                    }
                }

                FileEvent::ChangedOnDisk { path, session } => {
                    self.changed_on_disk = Some((path, session));
                }
            }
        }

        while let Ok(event) = self.inbox.try_recv() {
            changed = true;
            self.handle(event, model, editing);
        }

        if !self.work_running()
            && let Some(waiting) = self.waiting_for_exports.take()
        {
            self.stop_waiting_for_exports(&waiting, model);
            changed = true;
        }

        if self.drop_outside_change_of_another_model(model) {
            changed = true;
        }

        if self.on_disk.forget_unless(model.path(), model.session()) {
            changed = true;
        }

        self.import_next(model);
        self.history.compare_preview(model);
        changed
    }

    pub fn outside_change(&self) -> Option<&OutsideChange> {
        self.on_disk.shown()
    }

    fn check_on_disk(&mut self, model: &Model) {
        let (Some(path), Some(last_seen)) = (model.path(), model.last_seen_on_disk()) else {
            return;
        };

        if self.on_disk.is_checking()
            || model.is_saving()
            || self.opening.is_some()
            || self.closing.is_some()
        {
            return;
        }

        let path = path.to_path_buf();
        let last_seen = last_seen.clone();
        let confirmed = model.confirmed_disk_stamp().copied();
        let session = model.session();

        let failed = (path.clone(), last_seen.clone());

        self.on_disk.start_check();
        self.spawn(
            move || {
                let check = compare_on_disk(&path, &last_seen, confirmed.as_ref());
                Event::DiskCompared {
                    path,
                    session,
                    last_seen,
                    check: Some(check),
                }
            },
            move || Event::DiskCompared {
                path: failed.0,
                session,
                last_seen: failed.1,
                check: None,
            },
        );
    }

    fn disk_compared(
        &mut self,
        path: PathBuf,
        session: u64,
        last_seen: &FileDigest,
        check: Option<DiskCheck>,
        model: &mut Model,
    ) {
        let still_current = session == model.session()
            && model.path() == Some(path.as_path())
            && model.last_seen_on_disk() == Some(last_seen)
            && !model.is_saving();

        match check {
            Some(DiskCheck { state, stamp }) if still_current => {
                if state == DiskState::AsLastSeen {
                    model.confirm_disk_stamp(stamp);
                }

                self.on_disk.compared(path, session, Outside::of(state));
            }

            Some(_) | None => self.on_disk.check_stopped(),
        }
    }

    fn reload(&mut self, model: &mut Model) {
        let Some(path) = self.on_disk.reloadable().map(Path::to_path_buf) else {
            return;
        };
        if model.is_dirty() {
            self.on_disk.ask();
        } else {
            self.run(Intent::Reload(path), model);
        }
    }

    fn reload_chosen(&mut self, choice: ReloadChoice, model: &mut Model) {
        let Some(path) = self.on_disk.asking().map(Path::to_path_buf) else {
            return;
        };

        self.on_disk.stop_asking();
        match choice {
            ReloadChoice::SaveCopy => {
                self.after_save = Some(AfterSave::Continue(Intent::Reload(path)));
                self.pick_save_path(model);
            }

            ReloadChoice::Discard => self.run(Intent::Reload(path), model),
            ReloadChoice::Cancel => {}
        }
    }

    fn drop_outside_change_of_another_model(&mut self, model: &mut Model) -> bool {
        let Some((path, _)) = self
            .changed_on_disk
            .take_if(|(_, session)| *session != model.session())
        else {
            return false;
        };

        self.after_save = None;
        model.set_notice(not_saved_for_another_model(&path));
        true
    }

    fn handle(&mut self, event: Event, model: &mut Model, editing: &mut SketchEditing) {
        if let Some((kind, path)) = event.written() {
            self.finish_write(kind, path);
        }
        match event {
            Event::DiskCompared {
                path,
                session,
                last_seen,
                check,
            } => self.disk_compared(path, session, &last_seen, check, model),
            Event::ScanFailed => model.set_notice(Notice::failure(
                "caditor could not look for unsaved work from an earlier session. It will look \
                 again the next time it starts.",
            )),
            Event::SaveTargetChecked { .. } if self.leaving() => self.after_save = None,

            Event::SaveTargetChecked { target, session } => {
                self.save_target_checked(target, session, model);
            }

            Event::TemplateTargetChecked { .. } if self.leaving() => {}

            Event::TemplateTargetChecked { target, session } => {
                self.template_target_checked(target, session, model);
            }

            Event::PreferencesNotSaved { error, since } => {
                self.stored_settings = Some(since);
                model.set_notice(Notice::failure(format!(
                    "Could not save your preferences: {error}. They apply until caditor closes; \
                     change one again to retry saving."
                )));
            }

            Event::OutputChecked { output, .. } if self.leaving() => self.drop_output(&output),

            Event::OutputChecked {
                output,
                replaced,
                session,
            } => {
                if session != model.session() {
                    self.drop_output(&output);
                    model.set_notice(not_written_for_another_model(output.path()));
                } else if !replaced.is_empty() {
                    self.confirm_replace =
                        Some((Replacement::Output { output, replaced }, session));
                } else {
                    self.start_output(output, model);
                }
            }

            Event::Picked {
                purpose,
                ticket,
                path,
            } => {
                let Some((_, _, since)) =
                    self.picking.take_if(|(current, _, _)| *current == ticket)
                else {
                    log::info!("a file dialog the user stopped waiting for closed");
                    return;
                };
                let path = path.unwrap_or_else(|error| {
                    log::warn!("{error}");
                    model.set_notice(Notice::failure(error.notice()));
                    None
                });

                self.picked(purpose, path, since, model);
            }

            Event::Started { recent, recovered } => {
                let added_meanwhile = std::mem::replace(&mut self.recent, recent);

                for path in added_meanwhile.paths().iter().rev() {
                    self.recent.add(path.clone());
                }

                self.check_recent();

                for recovered in recovered {
                    let settled = self.settled_journals.contains(&recovered.journal);
                    let open_now = model
                        .path()
                        .is_some_and(|path| recovered.file.as_deref() == Some(path));

                    if settled || open_now {
                        log::info!(
                            "{} was dealt with while the startup scan ran, so it is not offered",
                            recovered.journal.display()
                        );
                        continue;
                    }

                    self.offer(recovered, false);
                }

                self.open_last_model(model);
            }

            Event::Opened {
                path,
                since,
                attempt,
                outcome,
            } => {
                if attempt == self.open_attempt {
                    let origin = self
                        .opening
                        .take()
                        .map_or(Origin::File, |opening| opening.origin);

                    self.opened(path, origin, since, outcome, model);
                }
            }

            Event::TemplatesListed { listed, then } => self.templates_listed(listed, then, model),
            Event::ThemesListed { themes, refused } => self.themes.listed(themes, refused),

            Event::TemplateLoaded {
                path,
                origin,
                since,
                attempt,
                result,
            } => {
                if attempt == self.open_attempt {
                    self.opening = None;
                    self.template_loaded(path, origin, since, result, model);
                }
            }

            Event::TemplateSaved { path, result } => self.template_saved(&path, result, model),
            Event::ParametersExported {
                path,
                exported,
                result,
            } => self.parameters_exported(&path, exported, result, model),
            Event::PictureRead {
                path,
                target,
                session,
                result,
            } => self.picture_read((path, target, session), result, model, editing),
            Event::ParametersRead {
                path,
                session,
                result,
            } => self.parameters_read(path, session, result, model),
            Event::ConfigurationsExported {
                path,
                exported,
                result,
            } => self.configurations_exported(&path, exported, result, model),
            Event::ConfigurationsRead {
                path,
                session,
                result,
            } => self.configurations_read(path, session, result, model),

            Event::Discarded {
                journal,
                result: Err(error),
            } => {
                log::warn!("could not discard {}: {error}", journal.display());
                model.set_notice(Notice::failure(format!(
                    "Could not discard the recovered changes: {error}. They are still offered \
                     under Recover unsaved work, where you can restore them."
                )));
            }

            Event::Discarded {
                journal,
                result: Ok(()),
            } => {
                self.settled_journals.insert(journal.clone());

                let candidate = self
                    .recoverable
                    .iter()
                    .position(|candidate| candidate.recovered.journal == journal)
                    .map(|index| self.recoverable.remove(index));

                if let Some(candidate) =
                    candidate.filter(|candidate| candidate.open_file_on_discard)
                    && let Some(file) = candidate.recovered.file
                {
                    self.request(Intent::Open(Some(file)), model);
                }
            }

            Event::DiscardedAll(results) => {
                let mut discarded = 0usize;
                let mut failures: Vec<DiscardFailure> = Vec::new();

                for (journal, result) in results {
                    match result {
                        Ok(()) => {
                            self.settled_journals.insert(journal.clone());

                            if let Some(index) = self
                                .recoverable
                                .iter()
                                .position(|candidate| candidate.recovered.journal == journal)
                            {
                                self.recoverable.remove(index);
                            }

                            discarded += 1;
                        }

                        Err(error) => {
                            log::warn!("could not discard {}: {error}", journal.display());
                            failures.push(error);
                        }
                    }
                }
                if let Some(first) = failures.first() {
                    let message = match failures.len() {
                        1 => format!(
                            "Could not discard the recovered changes: {first}. They are still \
                             offered under Recover unsaved work, where you can restore them."
                        ),
                        count => format!(
                            "Could not discard {count} recovered models: {first}. They are still \
                             offered under Recover unsaved work, where you can restore them."
                        ),
                    };

                    model.set_notice(Notice::failure(message));
                } else if discarded > 0 {
                    let message = match discarded {
                        1 => "Discarded the recovered changes permanently.".to_owned(),
                        count => format!("Discarded all {count} recovered models permanently."),
                    };

                    model.set_notice(Notice::info(message));
                }
            }

            Event::Exported {
                path,
                report,
                written,
            } => {
                if let Some(last) = self.last_export.as_mut().filter(|last| last.path == path) {
                    last.written = written;
                }

                let slicer = self.sent_to_slicer(&path);
                let cloud = self.sent_to_cloud(&path);
                let fusion_app = self.sent_to_fusion_app(&path);
                let first_written = report.written(&path).first().map(|file| file.to_path_buf());
                let wrote = first_written.is_some();
                let notice = self.exporter.reported(&path, report);

                let notice = match (slicer, cloud) {
                    (Some(installation), _) if wrote => {
                        self.open_exported(&installation, &path, notice)
                    }

                    (_, Some(destination)) => {
                        self.exported_for_cloud(destination, &path, wrote, notice)
                    }

                    _ if fusion_app && wrote => self.open_exported_in_fusion_app(&path, notice),
                    _ => match first_written {
                        Some(file) => self.offering_folder(notice, &file),
                        None => notice,
                    },
                };

                model.set_notice(notice);
            }

            Event::FusionAppReady { session, result } => {
                self.fusion_app_ready(session, result, model)
            }

            Event::SlicerFound { chosen, result } => self.slicer_found(chosen, result),

            Event::SlicerSearchFailed => {
                log::error!("looking for the slicer failed");
                model.set_notice(Notice::failure(slicing::SEARCH_FAILED));
            }

            Event::CloudSendPrepared {
                session,
                destination,
                name,
                folder,
            } => self.cloud_send_prepared(session, destination, name, folder, model),
            Event::SlicerReady {
                session,
                chosen,
                result,
            } => self.slicer_ready(session, chosen, result, model),

            Event::RecentChecked { missing } => {
                self.missing_recent = missing.into_iter().collect();
            }

            Event::RecentPicture { path, outcome } => self.recent_picture_arrived(path, outcome),
            Event::RecentForgotten { path } => model.set_notice(Notice::success(format!(
                "Removed “{}” from the recent models. The file itself is untouched.",
                display_name(Some(&path))
            ))),
            Event::RecentNotSaved { error } => model.set_notice(Notice::failure(format!(
                "Could not save the recent models: {error}. They stay as you left them until \
                 caditor closes and may be listed again the next time it starts."
            ))),

            Event::ImageExported { path, result } => {
                let notice = self.image.finished(&path, result);
                let notice = self.offering_folder(notice, &path);

                model.set_notice(notice);
            }

            Event::ShownInFolder { path, result } => {
                if let Err(error) = result {
                    model.set_notice(Notice::failure(format!(
                        "Could not show “{}” in its folder: {error}. It is in {}.",
                        display_name(Some(&path)),
                        path.parent().unwrap_or(&path).display()
                    )));
                }
            }

            Event::SketchExported {
                path,
                sketch,
                result,
            } => {
                let notice = drawing_export::finished(&path, &sketch, result);
                let notice = self.offering_folder(notice, &path);

                model.set_notice(notice);
            }

            Event::FaceExported {
                path,
                face,
                nested,
                result,
            } => {
                let notice = drawing_export::face_finished(&path, &face, nested, result);
                let notice = self.offering_folder(notice, &path);

                model.set_notice(notice);
            }

            Event::BothExported {
                path,
                name,
                nested,
                result,
            } => {
                let notice = drawing_export::both_finished(&path, &name, nested, result);
                let notice = self.offering_folder(notice, &path);

                model.set_notice(notice);
            }

            Event::SheetExported {
                path,
                name,
                failed_views,
                result,
            } => {
                let notice = sheet_export::finished(&path, &name, &failed_views, result);
                let notice = self.offering_folder(notice, &path);

                model.set_notice(notice);
            }

            Event::HistoryListed { path, result } => self.history.listed(&path, result),
            Event::VersionLoaded {
                path,
                restore,
                state,
                result,
            } => self.version_loaded(&path, restore, &state, result, model),

            Event::PreviewPrepared { ticket, result } => {
                self.preview_prepared(ticket, result, model);
            }

            Event::PreviewDrawn { ticket, result } => {
                if let Some(preview) = self.history.preview_mut(ticket) {
                    preview.set_picture(match result {
                        Ok(image) => Picture::Drawn(image),
                        Err(failure) => Picture::Failed(failure),
                    });
                }
            }

            Event::Imported {
                path,
                session,
                attempt,
                into,
                result,
            } => {
                if attempt != self.import_attempt {
                    return;
                }

                self.importing = None;

                if session != model.session() {
                    return;
                }
                match import::place_drawing(model, editing, &path, result) {
                    Placement::Done(Some(report)) => {
                        self.report = Some(Report {
                            heading: report.heading,
                            intro: None,
                            issues: report.notes,
                        });
                    }

                    Placement::Done(None) => {}

                    Placement::Stale(drawing, arrangement) => {
                        self.plan_again(path, into, drawing, arrangement, model);
                    }
                }
            }

            Event::DrawingRead {
                path,
                session,
                attempt,
                into,
                drawing,
            } => {
                if attempt != self.import_attempt {
                    return;
                }

                self.importing = None;

                if session == model.session() {
                    let placement = self.import_placement;

                    self.arranging = Some(Arranging::new(path, into, *drawing, placement));
                }
            }

            Event::ReplacementRefused {
                refusal,
                session,
                attempt,
            } => {
                if attempt != self.import_attempt {
                    return;
                }

                self.importing = None;

                if session == model.session() {
                    model.set_notice(Notice::warning(refusal.to_string()));
                }
            }

            Event::ImportedModel {
                path,
                session,
                attempt,
                replacing,
                result,
            } => {
                if attempt != self.import_attempt {
                    return;
                }

                self.importing = None;

                if session != model.session() {
                    return;
                }

                let result = match (replacing, result) {
                    (None, Ok(imported)) => match imported.unit {
                        Some(reading) if reading.is_guess() => {
                            self.scaling = Some(Scaling::new(path, session, imported, reading));
                            return;
                        }

                        _ => Ok(imported),
                    },
                    (_, result) => result,
                };
                let report = match replacing {
                    Some(feature) => import::replace_body(model, feature, &path, result),
                    None => import::place_bodies(model, &path, result),
                };

                self.report_placed(report);
            }
        }
    }

    fn import(&mut self, path: PathBuf, into: Option<FeatureId>, model: &Model) {
        let session = model.session();
        let reader = Arc::clone(&self.model_reader);
        let failed = path.clone();

        self.start_import(
            Importing::reading(path.clone(), into, None),
            move |attempt, cancel, progress| {
                if import::is_model(&path) {
                    Event::ImportedModel {
                        result: reader(&path, &cancel, &progress),
                        path,
                        session,
                        attempt,
                        replacing: None,
                    }
                } else {
                    let text_outlines = TextOutlines::InFont {
                        upright: fonts::INTER,
                        italic: Some(fonts::INTER_ITALIC),
                    };
                    match read_drawing(&path, text_outlines, &cancel) {
                        Ok(drawing) => Event::DrawingRead {
                            path,
                            session,
                            attempt,
                            into,
                            drawing: Box::new(drawing),
                        },
                        Err(error) => Event::Imported {
                            path,
                            session,
                            attempt,
                            into,
                            result: Err(error),
                        },
                    }
                }
            },
            move |attempt| Event::Imported {
                path: failed,
                session,
                attempt,
                into,
                result: Err(ImportError::Crashed),
            },
        );
    }

    fn replace_import(
        &mut self,
        path: PathBuf,
        feature: FeatureId,
        source: ReplacementSource,
        model: &Model,
    ) {
        let session = model.session();
        let reader = Arc::clone(&self.model_reader);
        let failed = path.clone();

        self.start_import(
            Importing::reading(path.clone(), None, Some(feature)),
            move |attempt, cancel, progress| match source.check(&path) {
                Ok(()) => Event::ImportedModel {
                    result: reader(&path, &cancel, &progress),
                    path,
                    session,
                    attempt,
                    replacing: Some(feature),
                },
                Err(refusal) => Event::ReplacementRefused {
                    refusal,
                    session,
                    attempt,
                },
            },
            move |attempt| Event::ImportedModel {
                path: failed,
                session,
                attempt,
                replacing: Some(feature),
                result: Err(ImportError::Crashed),
            },
        );
    }

    fn read_in(&mut self, path: PathBuf, unit: MeshUnit, model: &Model) {
        let session = model.session();
        let failed = path.clone();

        self.start_import(
            Importing::reading(path.clone(), None, None),
            move |attempt, cancel, _| Event::ImportedModel {
                result: import::read_mesh_in(&path, unit, &cancel),
                path,
                session,
                attempt,
                replacing: None,
            },
            move |attempt| Event::ImportedModel {
                path: failed,
                session,
                attempt,
                replacing: None,
                result: Err(ImportError::Crashed),
            },
        );
    }

    fn plan_again(
        &mut self,
        path: PathBuf,
        into: Option<FeatureId>,
        drawing: Drawing,
        arrangement: Arrangement,
        model: &Model,
    ) {
        let session = model.session();
        let base = model.base();
        let failed = path.clone();

        self.start_import(
            Importing::reading(path.clone(), into, None),
            move |attempt, _, _| Event::Imported {
                result: Ok(import::plan_drawing(
                    base,
                    &path,
                    into,
                    drawing,
                    arrangement,
                )),
                path,
                session,
                attempt,
                into,
            },
            move |attempt| Event::Imported {
                path: failed,
                session,
                attempt,
                into,
                result: Err(ImportError::Crashed),
            },
        );
    }

    fn start_import(
        &mut self,
        importing: Importing,
        task: impl FnOnce(u64, CancelToken, Arc<ReadingProgress>) -> Event + Send + 'static,
        failed: impl FnOnce(u64) -> Event + Send + 'static,
    ) {
        self.import_attempt += 1;

        let attempt = self.import_attempt;
        let cancel = importing.token();
        let progress = Arc::clone(&importing.progress);

        self.importing = Some(importing);
        self.spawn_own(
            "import",
            move || task(attempt, cancel, progress),
            move || failed(attempt),
        );
    }

    fn spawn_own(
        &self,
        name: &'static str,
        task: impl FnOnce() -> Event + Send + 'static,
        failed: impl FnOnce() -> Event + Send + 'static,
    ) {
        let events = self.events.clone();
        let wake = (self.make_waker)();
        let running = Arc::clone(&self.own_threads_running);

        running.fetch_add(1, Ordering::SeqCst);
        run_on_own_thread(
            name,
            Box::new(move || {
                let event = panic::catch_unwind(AssertUnwindSafe(task)).unwrap_or_else(|_| {
                    log::error!("a background {name} panicked");
                    failed()
                });

                if events.send(event).is_ok() {
                    wake();
                }

                running.fetch_sub(1, Ordering::SeqCst);
            }),
        );
    }

    fn cancel_import(&mut self, model: &mut Model) {
        let running = self.importing.take_if(|importing| importing.path.is_some());
        let Some(importing) = running else {
            return;
        };

        importing.stopped.store(true, Ordering::Relaxed);
        self.import_attempt += 1;

        let skipped = std::mem::take(&mut self.queued_imports).len();
        let name = display_name(importing.path.as_deref());

        model.set_notice(Notice::info(match skipped {
            0 => format!("Stopped importing “{name}”. Nothing was added."),
            1 => format!(
                "Stopped importing “{name}” and left out the 1 dropped file still waiting. \
                 Nothing was added."
            ),
            more => format!(
                "Stopped importing “{name}” and left out the {more} dropped files still \
                 waiting. Nothing was added."
            ),
        }));
    }

    fn abandon_open(&mut self) {
        if let Some(opening) = self.opening.take() {
            opening.stopped.store(true, Ordering::Relaxed);
            self.open_attempt += 1;
        }
    }

    fn check_output(&mut self, output: Output, session: u64) {
        let picked = output.path().to_path_buf();
        let named = output.named();

        let renamed = (named.path() != picked).then(|| named.path().to_path_buf());

        self.check_replacing(named, renamed.into_iter().collect(), session);
    }

    fn check_export(&mut self, path: PathBuf, chosen: ExportFormat, session: u64, model: &Model) {
        let format = export::format_typed(&path, chosen);
        let named = export::with_format_extension(path.clone(), format);

        let configurations = self.exporter.configuration_files(&named, format, model);

        if configurations.is_empty() {
            let output = Output::Export {
                path,
                format,
                configurations,
            };

            self.check_output(output, session);
            return;
        }

        let targets = configurations
            .iter()
            .map(|file| file.path.clone())
            .collect();
        let output = Output::Export {
            path: named,
            format,
            configurations,
        };

        self.check_replacing(output, targets, session);
    }

    fn check_replacing(&mut self, output: Output, targets: Vec<PathBuf>, session: u64) {
        let failed = output.clone();
        let assumed = if targets.is_empty() {
            vec![output.path().to_path_buf()]
        } else {
            targets.clone()
        };

        self.spawn(
            move || Event::OutputChecked {
                replaced: targets
                    .into_iter()
                    .filter(|target| target.exists())
                    .collect(),
                output,
                session,
            },
            move || Event::OutputChecked {
                output: failed,
                replaced: assumed,
                session,
            },
        );
    }

    fn drop_replacement(&mut self, replacement: &Replacement) {
        match replacement {
            Replacement::Model(_) => self.after_save = None,
            Replacement::Output { output, .. } => self.drop_output(output),
        }
    }

    fn drop_output(&mut self, output: &Output) {
        match output {
            Output::Image { .. } => self.image.pick_cancelled(),
            Output::Sheet { .. } => self.sheet = None,
            _ => {}
        }
    }

    fn start_output(&mut self, output: Output, model: &mut Model) {
        match output {
            Output::Export {
                path,
                format,
                configurations,
            } => self.export(path, format, configurations, model),
            Output::Image { path } => self.image.picked(path),
            Output::Drawing { path } => self.export_drawing(path, model),
            Output::Sheet { path, .. } => self.export_sheet(path),
            Output::Template { path } => self.save_template(path, model),
            Output::Parameters { path } => self.export_parameters(path, model),
            Output::Configurations { path } => self.export_configurations(path, model),
        }
    }

    fn export_sheet(&mut self, path: PathBuf) {
        let Some(job) = self.sheet.take() else {
            return;
        };
        let failed = (path.clone(), job.name.clone());
        let failed_views = job.left_out_names();

        self.spawn_write(
            WriteKind::Drawing,
            path.clone(),
            move || {
                let result = job.write(&path, &CancelToken::never());
                Event::SheetExported {
                    path,
                    name: job.name,
                    failed_views,
                    result,
                }
            },
            move || Event::SheetExported {
                path: failed.0,
                name: failed.1,
                failed_views: Vec::new(),
                result: Err(ExportError::Encoding),
            },
        );
    }

    fn export_drawing(&mut self, path: PathBuf, model: &mut Model) {
        let sheet = self.drawing.sheet(self.drawing_construction);
        match self.drawing.start() {
            Some(DrawingSource::Sketches(features)) => {
                self.export_sketches(path, &features, sheet, model);
            }

            Some(DrawingSource::Faces(choices)) => self.export_faces(path, &choices, sheet, model),

            Some(DrawingSource::Both { sketches, faces }) => {
                self.export_both(path, &sketches, &faces, sheet, model);
            }

            None => {}
        }
    }

    fn export_both(
        &mut self,
        path: PathBuf,
        features: &[FeatureId],
        choices: &[FaceChoice],
        sheet: DrawingSheet,
        model: &mut Model,
    ) {
        let Some(sketches) = drawn_sketches(features, model) else {
            return;
        };
        let Some(found) = found_faces(choices, model) else {
            return;
        };
        let name = drawing_export::sources_name(model, features, choices);
        let failed = (path.clone(), name.clone());
        let nested = matches!(sheet.layout, SheetLayout::Nested(_));

        self.spawn_write(
            WriteKind::Drawing,
            path.clone(),
            move || {
                let format = SketchFormat::of(&path).unwrap_or_default();
                let named: Vec<NamedSketch<'_>> = sketches
                    .iter()
                    .map(|(name, sketch)| NamedSketch { name, sketch })
                    .collect();

                let result = match named_faces(&found) {
                    Some(faces) => caditor_file::export_drawing(
                        &path,
                        &named,
                        &faces,
                        format,
                        &sheet,
                        &CancelToken::never(),
                    ),
                    None => Err(ExportError::FaceMissing),
                };
                Event::BothExported {
                    path,
                    name,
                    nested,
                    result,
                }
            },
            move || Event::BothExported {
                path: failed.0,
                name: failed.1,
                nested,
                result: Err(ExportError::Encoding),
            },
        );
    }

    fn export_faces(
        &mut self,
        path: PathBuf,
        choices: &[FaceChoice],
        sheet: DrawingSheet,
        model: &mut Model,
    ) {
        let Some(found) = found_faces(choices, model) else {
            return;
        };
        let Some(face) = drawing_export::faces_name(model, choices) else {
            model.set_notice(Notice::failure(MISSING_FACE));
            return;
        };
        let face = match choices {
            [_] => format!("“{face}”"),
            _ => face,
        };
        let failed = (path.clone(), face.clone());
        let nested = matches!(sheet.layout, SheetLayout::Nested(_));

        self.spawn_write(
            WriteKind::Drawing,
            path.clone(),
            move || {
                let format = SketchFormat::of(&path).unwrap_or_default();
                let result = match named_faces(&found) {
                    Some(faces) => caditor_file::export_faces(
                        &path,
                        &faces,
                        format,
                        &sheet,
                        &CancelToken::never(),
                    ),
                    None => Err(ExportError::FaceMissing),
                };
                Event::FaceExported {
                    path,
                    face,
                    nested,
                    result,
                }
            },
            move || Event::FaceExported {
                path: failed.0,
                face: failed.1,
                nested,
                result: Err(ExportError::Encoding),
            },
        );
    }

    fn export_sketches(
        &mut self,
        path: PathBuf,
        features: &[FeatureId],
        sheet: DrawingSheet,
        model: &mut Model,
    ) {
        let Some(sketches) = drawn_sketches(features, model) else {
            return;
        };
        let name = drawing_export::quoted_sketches(model, features);
        let failed = (path.clone(), name.clone());

        self.spawn_write(
            WriteKind::Drawing,
            path.clone(),
            move || {
                let format = SketchFormat::of(&path).unwrap_or_default();
                let named: Vec<NamedSketch<'_>> = sketches
                    .iter()
                    .map(|(name, sketch)| NamedSketch { name, sketch })
                    .collect();

                let result = caditor_file::export_sketches(
                    &path,
                    &named,
                    format,
                    &sheet,
                    &CancelToken::never(),
                );
                Event::SketchExported {
                    path,
                    sketch: name,
                    result,
                }
            },
            move || Event::SketchExported {
                path: failed.0,
                sketch: failed.1,
                result: Err(ExportError::Encoding),
            },
        );
    }

    fn export(
        &mut self,
        path: PathBuf,
        format: ExportFormat,
        configurations: Vec<ConfigurationFile>,
        model: &mut Model,
    ) {
        if self.exporter.is_running() {
            model.set_notice(Notice::warning(format!("{EXPORT_RUNNING}.")));
            return;
        }

        self.last_export = Some(LastExport {
            path: path.clone(),
            choices: ExportChoices {
                format,
                ..self.exporter.choices()
            },
            session: model.session(),
            written: BTreeMap::new(),
        });

        let finished = self.export_finished();

        self.exporter
            .start(path, format, configurations, model, finished);
        self.exporter
            .perform(ExportCommand::SetFormat(format), model);
        self.exporter.perform(ExportCommand::Hide, model);
    }

    fn export_finished(&self) -> export::Finished {
        let events = self.events.clone();
        let wake = (self.make_waker)();
        Box::new(move |path, report| {
            let written = report
                .written(&path)
                .into_iter()
                .filter_map(|file| Some((file.to_path_buf(), Stamp::of(file)?)))
                .collect();
            let exported = Event::Exported {
                path,
                report,
                written,
            };

            if events.send(exported).is_ok() {
                wake();
            }
        })
    }

    fn opened(
        &mut self,
        path: PathBuf,
        origin: Origin,
        since: Since,
        outcome: OpenOutcome,
        model: &mut Model,
    ) {
        let name = display_name(Some(&path));
        match outcome {
            OpenOutcome::Loaded {
                loaded,
                notes,
                stamp,
            } => {
                let opened = Opened {
                    path,
                    loaded: *loaded,
                    notes,
                    origin,
                    stamp,
                };
                if since.has_new_unsaved_changes(model) {
                    self.guard = Some(Intent::Replace(Box::new(opened)));
                } else {
                    self.finish_open(opened, model);
                }
            }

            OpenOutcome::Recoverable(recovered) => self.offer(*recovered, true),

            OpenOutcome::AlreadyOpen => {
                model.set_notice(Notice::info(format!("“{name}” is already open.")));
            }

            OpenOutcome::InUse => model.set_notice(Notice::failure(format!(
                "“{name}” is already open in another caditor window."
            ))),

            OpenOutcome::Failed { error, missing } => {
                let listed = missing && self.recent.paths().contains(&path);

                if missing {
                    self.forget(&path);
                }

                let removed = if listed {
                    " It was removed from the recent models."
                } else {
                    ""
                };

                model.set_notice(Notice::failure(format!(
                    "Could not open “{name}”: {error}.{removed}"
                )));
            }
        }
    }

    fn open_last_model(&mut self, model: &mut Model) {
        let wanted = std::mem::take(&mut self.open_last);
        let untouched = model.path().is_none() && !model.is_dirty() && self.opening.is_none();

        if !wanted || !untouched || !self.recoverable.is_empty() {
            return;
        }

        if let Some(last) = self.recent.paths().first().cloned() {
            log::info!(
                "opening the last model, {}, as Preferences ask",
                last.display()
            );
            self.perform(FileCommand::OpenPath(last), model);
        }
    }

    fn keep_and_open(&mut self, journal: &Path, model: &mut Model) {
        self.confirm_discard = None;

        let Some(index) = self
            .recoverable
            .iter()
            .position(|candidate| candidate.recovered.journal == journal)
        else {
            return;
        };
        let candidate = self.recoverable.remove(index);

        log::info!(
            "{} is kept for the session that wrote it",
            candidate.recovered.journal.display()
        );
        self.settled_journals
            .insert(candidate.recovered.journal.clone());
        self.kept_journals.insert(candidate.recovered.journal);

        if let Some(file) = candidate.recovered.file {
            self.request(Intent::Open(Some(file)), model);
        }
    }

    fn offer(&mut self, recovered: Recovered, open_file_on_discard: bool) {
        self.recovery_open = true;
        log::info!(
            "recovery offered for {} with {} recoverable changes",
            recovered.journal.display(),
            recovered.changes()
        );

        if let Some(existing) = self
            .recoverable
            .iter_mut()
            .find(|candidate| candidate.recovered.journal == recovered.journal)
        {
            existing.open_file_on_discard |= open_file_on_discard;
            return;
        }

        self.recoverable.push(Candidate {
            recovered,
            open_file_on_discard,
        });
    }

    fn request(&mut self, intent: Intent, model: &mut Model) {
        if matches!(intent, Intent::Quit)
            && let Some(path) = self.opening.as_ref().map(|opening| opening.path.clone())
        {
            self.abandon_open();
            model.set_notice(Notice::info(format!(
                "Stopped opening “{}” because the window is closing.",
                display_name(Some(&path))
            )));
        }
        if matches!(intent, Intent::Quit) && model.is_saving() {
            self.after_save = Some(AfterSave::Quit);
            model.set_notice(Notice::info(QUITS_ONCE_SAVED));
        } else if model.is_dirty() {
            self.guard = Some(intent);
        } else {
            self.run(intent, model);
        }
    }

    fn run(&mut self, intent: Intent, model: &mut Model) {
        match intent {
            Intent::New => self.new_model(model),
            Intent::Empty => model.replace(Document::default(), None, None, false),

            Intent::Template(None) => {
                if self.picking.is_none() {
                    self.list_templates(Some(Purpose::Template), model);
                }
            }

            Intent::Template(Some(path)) => {
                self.load_template(path, Origin::Template, Since::now(model));
            }

            Intent::Sample(sample) => match sample.document() {
                Ok(document) => model.replace(document, None, None, false),

                Err(error) => {
                    log::error!("could not build a sample: {error:#}");
                    model.perform(Action::Inform(Notice::failure(format!(
                        "The {} sample could not be opened. Your model was not changed.",
                        sample.title()
                    ))));
                }
            },

            Intent::Open(None) => {
                self.pick(Purpose::Open, model);
            }

            Intent::Open(Some(path)) => self.open(path, Origin::File, Since::now(model), model),

            Intent::Reload(path) => {
                let origin = if model.path() == Some(path.as_path()) {
                    Origin::Reload
                } else {
                    Origin::File
                };

                self.open(path, origin, Since::now(model), model);
            }

            Intent::Restore {
                journal,
                suppressed,
            } => {
                let Some(index) = self
                    .recoverable
                    .iter()
                    .position(|candidate| candidate.recovered.journal == journal)
                else {
                    return;
                };
                let candidate = self.recoverable.remove(index);

                self.settled_journals
                    .insert(candidate.recovered.journal.clone());
                self.confirm_discard = None;

                if let Some(file) = &candidate.recovered.file {
                    self.remember(file.clone());
                }

                model.restore(candidate.recovered);

                if suppressed && model.suppress_every_feature() {
                    model.perform(Action::Inform(Notice::warning(RESTORED_SUPPRESSED)));
                }
            }

            Intent::Replace(opened) => self.finish_open(*opened, model),

            Intent::Quit if self.work_running() => {
                self.waiting_for_exports = Some(ExportWait::waiting(Since::now(model)));
            }

            Intent::Quit => self.close_storage(model),
        }
    }

    fn stop_waiting_for_exports(&mut self, waiting: &ExportWait, model: &mut Model) {
        if waiting.model.has_new_unsaved_changes(model) {
            self.guard = Some(Intent::Quit);
        } else {
            self.close_storage(model);
        }
    }

    fn close_storage(&mut self, model: &mut Model) {
        let since = Since::now(model);
        match model.close() {
            Some(closing) => {
                self.closing = Some(StorageClosing {
                    closing,
                    since: Instant::now(),
                    model: since,
                });
            }

            None => self.quit = true,
        }
    }

    fn closed(&mut self, closed: &StorageClosing, model: &mut Model) {
        if closed.model.has_new_unsaved_changes(model) {
            model.resume_storage();
            self.guard = Some(Intent::Quit);
        } else {
            self.quit = true;
        }
    }

    pub fn exports_running(&self) -> bool {
        self.exporter.is_running() || self.image.is_running()
    }

    fn work_running(&self) -> bool {
        self.exports_running() || !self.writing.is_empty()
    }

    fn running_work(&self) -> Vec<String> {
        [
            self.exporter.running_description(),
            self.image.running_description(),
        ]
        .into_iter()
        .flatten()
        .chain(self.writing.iter().map(PendingWrite::description))
        .collect()
    }

    fn finish_write(&mut self, kind: WriteKind, path: &Path) {
        if let Some(index) = self
            .writing
            .iter()
            .position(|write| write.kind == kind && write.path == path)
        {
            self.writing.remove(index);
        }
    }

    #[cfg(test)]
    pub fn hold_jobs(&mut self) -> Sender<()> {
        let (release, held) = mpsc::channel();

        self.run_job(Box::new(move || {
            held.recv().ok();
        }));
        release
    }

    fn save(&mut self, model: &mut Model) {
        match model.path() {
            Some(path) => model.save_to(path.to_path_buf()),
            None => self.pick_save_path(model),
        }
    }

    fn pick_save_path(&mut self, model: &Model) {
        if !self.pick(Purpose::SaveAs, model) {
            self.after_save = None;
        }
    }

    fn picked(&mut self, purpose: Purpose, path: Option<PathBuf>, since: Since, model: &mut Model) {
        if let Some((folder, parent)) = purpose.folder().zip(path.as_deref().and_then(Path::parent))
        {
            self.folders.insert(folder, parent.to_path_buf());
        }

        if let Some(path) = &path {
            self.note_export(purpose, path);
        }
        match (purpose, path) {
            (Purpose::Open, Some(path)) => self.open(path, Origin::File, since, model),
            (Purpose::SaveAs, Some(path)) => self.save_as(path, since.session, model),

            (Purpose::Template, Some(path)) => {
                self.load_template(path, Origin::Template, since);
            }

            (Purpose::SaveTemplate, Some(path)) => {
                self.template_target(path, since.session, model);
            }

            (Purpose::Export(format), Some(path)) => {
                self.check_export(path, format, since.session, model);
            }

            (Purpose::Image, Some(path)) => {
                self.check_output(Output::Image { path }, since.session);
            }

            (Purpose::Drawing, Some(path)) => {
                self.check_output(Output::Drawing { path }, since.session);
            }

            (Purpose::Sheet, Some(path)) => {
                let format = self.sheet_format;

                self.check_output(Output::Sheet { path, format }, since.session);
            }

            (Purpose::Sheet, None) => self.sheet = None,

            (Purpose::ExportParameters, Some(path)) => {
                self.check_output(Output::Parameters { path }, since.session);
            }

            (Purpose::ImportParameters, Some(path)) => self.read_parameter_file(path, model),
            (Purpose::Picture, Some(path)) => self.read_picture(path, model),
            (Purpose::Backdrop, Some(path)) => self.backdrop_to_remember = Some(path),
            (Purpose::Picture, None) => self.image_target = None,

            (Purpose::ExportConfigurations, Some(path)) => {
                self.check_output(Output::Configurations { path }, since.session);
            }

            (Purpose::ImportConfigurations, Some(path)) => {
                self.read_configuration_file(path, model);
            }

            (Purpose::Import, Some(path)) => {
                let into = self.importing.as_ref().and_then(|importing| importing.into);
                match self
                    .importing
                    .as_ref()
                    .and_then(|importing| importing.replacing)
                {
                    Some(feature) => {
                        self.replace_import(path, feature, ReplacementSource::Picked, model);
                    }

                    None => self.import(path, into, model),
                }
            }

            (Purpose::Image, None) => self.image.pick_cancelled(),
            (
                Purpose::Drawing
                | Purpose::Backdrop
                | Purpose::ExportParameters
                | Purpose::ImportParameters
                | Purpose::ExportConfigurations
                | Purpose::ImportConfigurations,
                None,
            ) => {}
            (Purpose::Export(_), None) => {}
            (Purpose::Import, None) => self.importing = None,
            (Purpose::SaveAs, None) => self.after_save = None,
            (Purpose::Open | Purpose::Template | Purpose::SaveTemplate, None) => {}
        }
    }

    pub fn is_picking(&self) -> bool {
        self.picking.is_some()
    }

    fn stop_picking(&mut self, model: &mut Model) {
        if let Some((_, purpose, since)) = self.picking.take() {
            self.picked(purpose, None, since, model);
        }
    }

    fn pick(&mut self, purpose: Purpose, model: &Model) -> bool {
        self.pick_since(purpose, Since::now(model), model)
    }

    fn pick_since(&mut self, purpose: Purpose, since: Since, model: &Model) -> bool {
        if self.picking.is_some() {
            return false;
        }

        self.pick_ticket = self.pick_ticket.wrapping_add(1);

        let ticket = self.pick_ticket;

        self.picking = Some((ticket, purpose, since));

        let events = self.events.clone();
        let wake = (self.make_waker)();

        let respond: Respond = Box::new(move |path| {
            let picked = Event::Picked {
                purpose,
                ticket,
                path,
            };

            if events.send(picked).is_ok() {
                wake();
            }
        });
        let directory = purpose
            .folder()
            .and_then(|folder| self.folders.get(&folder).cloned())
            .or_else(|| model.path().and_then(Path::parent).map(Path::to_path_buf))
            .or_else(|| {
                self.recent
                    .paths()
                    .first()
                    .and_then(|recent| recent.parent().map(Path::to_path_buf))
            });

        match purpose {
            Purpose::Open => self.dialogs.pick_model(directory, respond),

            Purpose::Template => {
                let folder = self.templates.folder().map(Path::to_path_buf);

                self.dialogs.pick_template(folder.or(directory), respond);
            }

            Purpose::SaveTemplate => {
                let folder = self.templates.folder().map(Path::to_path_buf);
                let file_name = match model.path() {
                    Some(_) => model.display_name(),
                    None => format!("{}.{FILE_EXTENSION}", model.proposed_stem()),
                };

                self.dialogs
                    .pick_template_path(folder.or(directory), file_name, respond);
            }

            Purpose::SaveAs => {
                let file_name = match model.path() {
                    Some(_) => model.display_name(),
                    None => format!("{}.{FILE_EXTENSION}", model.proposed_stem()),
                };

                self.dialogs.pick_save_path(directory, file_name, respond);
            }

            Purpose::Export(format) => {
                let file_name = self.exporter.file_name(model);

                self.dialogs
                    .pick_export_path(directory, file_name, format, respond);
            }

            Purpose::Image => {
                let directory = self.image.folder().or(directory);

                self.dialogs
                    .pick_image_path(directory, ImageExporter::file_name(model), respond);
            }

            Purpose::Drawing => {
                let source = self.drawing.source();
                let title = source.map_or("Export drawing", DrawingSource::title);
                let named = drawing_export::source_file_name(model, source);
                let extension = self.drawing.choices().format.extension();

                let file_name = Path::new(&named)
                    .with_extension(extension)
                    .to_string_lossy()
                    .into_owned();

                self.dialogs
                    .pick_drawing_path(title, directory, file_name, respond);
            }

            Purpose::Sheet => {
                let format = self.sheet_format;
                let file_name = self.sheet.as_ref().map_or_else(
                    || sheet_export::unnamed_file_name(format),
                    |job| job.file_name(format),
                );

                self.dialogs.pick_sheet_path(directory, file_name, respond);
            }

            Purpose::Import => self.dialogs.pick_import(directory, respond),

            Purpose::ExportParameters => {
                self.dialogs
                    .pick_parameters_path(directory, parameters::file_name(model), respond);
            }

            Purpose::ImportParameters => self.dialogs.pick_parameters(directory, respond),
            Purpose::Picture => self.dialogs.pick_picture(directory, respond),
            Purpose::Backdrop => self.dialogs.pick_backdrop(directory, respond),

            Purpose::ExportConfigurations => {
                self.dialogs.pick_configurations_path(
                    directory,
                    configurations::file_name(model),
                    respond,
                );
            }

            Purpose::ImportConfigurations => self.dialogs.pick_configurations(directory, respond),
        }
        true
    }

    fn open(&mut self, path: PathBuf, origin: Origin, since: Since, model: &mut Model) {
        self.abandon_open();

        let opening = Opening::new(path.clone(), origin);
        let cancel = opening.token();

        self.opening = Some(opening);
        self.open_attempt += 1;

        let attempt = self.open_attempt;
        let current = model.path().map(Path::to_path_buf);
        let handover = model.storage_handover();
        let recovery_dir = self.config.recovery_dir.clone();
        let kept = self.kept_journals.clone();
        let loader = Arc::clone(&self.model_loader);
        let scanning = Arc::clone(&self.scanning);
        let failed = path.clone();

        self.spawn_own(
            "open",
            move || {
                await_handover(handover.as_ref());

                let path = dunce::canonicalize(&path).unwrap_or(path);
                let journals = Journals {
                    recovery_dir: recovery_dir.as_deref(),
                    kept: &kept,
                    scanning: &scanning,
                    cancel: &cancel,
                };
                let load = |path: &Path| loader(path, &cancel);

                let outcome = match origin {
                    Origin::Reload => reload_file(&path, &journals, load),

                    Origin::File | Origin::Template | Origin::DefaultTemplate => {
                        open_file(&path, current.as_deref(), &journals, load)
                    }
                };
                Event::Opened {
                    path,
                    since,
                    attempt,
                    outcome,
                }
            },
            move || Event::Opened {
                path: failed,
                since,
                attempt,
                outcome: OpenOutcome::Failed {
                    error: internal_load_error(),
                    missing: false,
                },
            },
        );
    }

    fn save_as(&mut self, picked: PathBuf, session: u64, model: &mut Model) {
        let current = model.path().map(Path::to_path_buf);
        let handover = model.storage_handover();
        let recovery_dir = self.config.recovery_dir.clone();
        let kept = self.kept_journals.clone();
        let scanning = Arc::clone(&self.scanning);
        let failed = picked.clone();

        self.spawn(
            move || {
                await_handover(handover.as_ref());

                let journals = Journals {
                    recovery_dir: recovery_dir.as_deref(),
                    kept: &kept,
                    scanning: &scanning,
                    cancel: &CancelToken::never(),
                };
                Event::SaveTargetChecked {
                    target: check_save_target(&picked, current.as_deref(), &journals),
                    session,
                }
            },
            move || Event::SaveTargetChecked {
                target: SaveTarget::Failed(failed),
                session,
            },
        );
    }

    fn save_target_checked(&mut self, target: SaveTarget, session: u64, model: &mut Model) {
        if session != model.session() {
            self.after_save = None;
            model.set_notice(not_written_for_another_model(target.path()));
            return;
        }

        let refusal = match &target {
            SaveTarget::Ready(path) => {
                model.save_to(path.clone());
                return;
            }

            SaveTarget::Confirm(path) => {
                self.confirm_replace = Some((Replacement::Model(path.clone()), session));
                return;
            }

            SaveTarget::InUse(path) => format!(
                "“{}” is open in another caditor window. Close it there first, or save under \
                 another name.",
                display_name(Some(path))
            ),
            SaveTarget::HasRecovery(path) => format!(
                "“{}” has unsaved changes from an earlier session. Open it to recover or discard \
                 them first, or save under another name.",
                display_name(Some(path))
            ),
            SaveTarget::Failed(path) => format!(
                "Could not save “{}”: caditor ran into an internal error while checking the \
                 location. Try again, or choose another name.",
                display_name(Some(path))
            ),
        };

        self.after_save = None;
        model.set_notice(Notice::failure(refusal));
    }

    fn finish_open(&mut self, opened: Opened, model: &mut Model) {
        let Opened {
            path,
            loaded,
            notes,
            origin,
            stamp,
        } = opened;

        if matches!(origin, Origin::Template | Origin::DefaultTemplate) {
            if !loaded.issues.is_empty() {
                self.report = Some(Report {
                    heading: format!(
                        "Parts of the template “{}” could not be read",
                        display_name(Some(&path))
                    ),
                    intro: Some(
                        "The new model has the rest of it. The template file was not changed.",
                    ),
                    issues: loaded.issues,
                });
            }

            model.replace(loaded.document, None, None, false);
            return;
        }

        let damaged = !loaded.issues.is_empty();
        let name = display_name(Some(&path));

        if damaged {
            self.report = Some(Report {
                heading: format!("Parts of “{name}” could not be read"),
                intro: Some(
                    "The rest of the model was opened. When you save it, the original file is \
                     kept next to it as a backup.",
                ),
                issues: loaded.issues.into_iter().chain(notes).collect(),
            });
        } else if !notes.is_empty() {
            self.report = Some(Report {
                heading: format!("Unsaved changes to “{name}” could not be recovered"),
                intro: None,
                issues: notes,
            });
        }

        self.remember(path.clone());
        model.replace(loaded.document, Some(path), loaded.digest, damaged);
        model.confirm_disk_stamp(stamp);

        if origin == Origin::Reload {
            model.set_notice(Notice::success(format!(
                "Reloaded “{name}” as another program saved it."
            )));
        }
    }

    fn remember(&mut self, path: PathBuf) {
        self.missing_recent.remove(&path);
        self.recent_pictures.forget(&path);
        self.change_recent(RecentChange::Opened(path), None);
    }

    fn forget(&mut self, path: &Path) {
        self.missing_recent.remove(path);
        self.change_recent(RecentChange::Forgotten(path.to_path_buf()), None);
    }

    fn forget_on_request(&mut self, path: &Path) {
        if !self.recent.paths().iter().any(|recent| recent == path) {
            return;
        }

        self.missing_recent.remove(path);
        self.change_recent(
            RecentChange::Forgotten(path.to_path_buf()),
            Some(Event::RecentForgotten {
                path: path.to_path_buf(),
            }),
        );
    }

    fn check_recent(&mut self) {
        let paths = self.recent.paths().to_vec();

        if paths.is_empty() {
            self.missing_recent.clear();
            return;
        }

        self.spawn(
            move || Event::RecentChecked {
                missing: paths.into_iter().filter(|path| is_gone(path)).collect(),
            },
            || Event::RecentChecked {
                missing: Vec::new(),
            },
        );
    }

    fn export_again(&mut self, model: &mut Model) {
        if self.picking.is_some() {
            return;
        }

        let (path, choices, written) = match self.export_again_target(model) {
            Ok(last) => (last.path.clone(), last.choices, last.written.clone()),

            Err(reason) => {
                model.set_notice(Notice::warning(format!("{reason}.")));
                return;
            }
        };

        self.exporter.restore(choices);

        let session = model.session();

        let configurations = self
            .exporter
            .configuration_files(&path, choices.format, model);
        let targets: Vec<PathBuf> = if configurations.is_empty() {
            vec![path.clone()]
        } else {
            configurations
                .iter()
                .map(|file| file.path.clone())
                .collect()
        };
        let assumed = targets.clone();
        let output = Output::Export {
            path,
            format: choices.format,
            configurations,
        };
        let failed = output.clone();

        self.spawn(
            move || Event::OutputChecked {
                replaced: targets
                    .into_iter()
                    .filter(|target| {
                        Stamp::of(target).is_some_and(|now| written.get(target) != Some(&now))
                    })
                    .collect(),
                output,
                session,
            },
            move || Event::OutputChecked {
                output: failed,
                replaced: assumed,
                session,
            },
        );
    }

    pub fn settings_loaded(&mut self, settings: Settings) {
        self.read_default_template(&settings);
        self.read_habits(&settings);
        self.read_slicer_program(&settings);
        self.import_placement = StartingPlacement::from_settings(&settings);

        if ExportMemory::read(&settings, remembered::REMEMBER_KEY) == ExportMemory::Remembered {
            self.restore_exports(&RememberedExports::from_settings(&settings));
        }

        self.stored_settings = Some(settings);
    }

    fn restore_exports(&mut self, remembered: &RememberedExports) {
        self.exporter.restore(remembered.model);
        self.drawing.restore(remembered.drawing);
        self.drawing_construction = remembered.construction;
        self.sheet_format = remembered.sheet;
        self.image
            .restore(remembered.image, remembered.folders.image.clone());

        for (folder, path) in [
            (Folder::Export, &remembered.folders.model),
            (Folder::Drawing, &remembered.folders.drawing),
        ] {
            if let Some(path) = path {
                self.folders.insert(folder, path.clone());
            }
        }
    }

    fn exports_now(&self) -> RememberedExports {
        RememberedExports {
            model: ExportChoices {
                every_configuration: false,
                ..self.exporter.choices()
            },
            drawing: self.drawing.choices(),
            construction: self.drawing_construction,
            sheet: self.sheet_format,
            image: self.image.choices(),
            folders: ExportFolders {
                model: self.folders.get(&Folder::Export).cloned(),
                drawing: self.folders.get(&Folder::Drawing).cloned(),
                image: self.image.folder(),
            },
        }
    }

    pub fn take_backdrop_chosen(&mut self) -> Option<PathBuf> {
        self.backdrop_to_remember.take()
    }

    pub fn take_placement_to_remember(&mut self) -> Option<StartingPlacement> {
        self.placement_to_remember.take()
    }

    pub fn take_exports_to_remember(&mut self) -> Option<RememberedExports> {
        self.exports_to_remember.take()
    }

    fn note_export(&mut self, purpose: Purpose, path: &Path) {
        let mut exports = match purpose {
            Purpose::Export(_) | Purpose::Drawing | Purpose::Image | Purpose::Sheet => {
                self.exports_now()
            }

            _ => return,
        };

        match purpose {
            Purpose::Sheet => {
                let format = SheetFormat::of(path).unwrap_or(self.sheet_format);

                self.sheet_format = format;
                exports.sheet = format;
            }

            Purpose::Drawing => {
                let format = SketchFormat::of(path).unwrap_or_default();

                self.drawing.chose_format(format);
                exports.drawing.format = format;
            }

            Purpose::Image => exports.folders.image = path.parent().map(Path::to_path_buf),
            _ => {}
        }

        self.exports_to_remember = Some(exports);
    }

    fn read_habits(&mut self, settings: &Settings) {
        self.recent_listed = RecentListed::read(settings, preferences::RECENT_LISTED_KEY);
        self.startup = Startup::read(settings, preferences::STARTUP_KEY);
    }

    pub fn store_settings(&mut self, settings: Settings) {
        self.read_default_template(&settings);
        self.read_habits(&settings);
        self.read_slicer_program(&settings);

        let Some(config_dir) = self.config.config_dir.clone() else {
            return;
        };
        let since = self
            .stored_settings
            .replace(settings.clone())
            .unwrap_or_default();
        let events = self.events.clone();
        let wake = (self.make_waker)();

        self.run_job(Box::new(move || {
            if let Err(error) = settings.save_changes(&config_dir, &since) {
                log::warn!("could not save the preferences: {error}");

                if events
                    .send(Event::PreferencesNotSaved { error, since })
                    .is_ok()
                {
                    wake();
                }
            }
        }));
    }

    pub fn wait_for_jobs(&mut self, timeout: Duration) -> bool {
        if self.jobs.is_none() {
            return true;
        }

        let (done, finished) = mpsc::channel();

        self.run_job(Box::new(move || {
            done.send(()).ok();
        }));
        finished.recv_timeout(timeout).is_ok()
    }

    fn change_recent(&mut self, change: RecentChange, once_saved: Option<Event>) {
        self.recent.apply(&change);

        let state_dir = self.config.state_dir.clone();

        if state_dir.is_none() && once_saved.is_none() {
            return;
        }

        let events = self.events.clone();
        let wake = (self.make_waker)();

        self.run_job(Box::new(move || {
            let saved = match &state_dir {
                Some(state_dir) => RecentFiles::save_changes(state_dir, &[change]),
                None => Ok(()),
            };
            let event = match saved {
                Ok(()) => once_saved,

                Err(error) => {
                    log::warn!("could not remember recent files: {error}");
                    Some(Event::RecentNotSaved { error })
                }
            };

            if let Some(event) = event
                && events.send(event).is_ok()
            {
                wake();
            }
        }));
    }

    fn spawn(
        &mut self,
        task: impl FnOnce() -> Event + Send + 'static,
        failed: impl FnOnce() -> Event + Send + 'static,
    ) {
        let events = self.events.clone();
        let wake = (self.make_waker)();

        self.run_job(Box::new(move || {
            let event = panic::catch_unwind(AssertUnwindSafe(task)).unwrap_or_else(|_| {
                log::error!("a background file task panicked");
                failed()
            });

            if events.send(event).is_ok() {
                wake();
            }
        }));
    }

    fn spawn_write(
        &mut self,
        kind: WriteKind,
        path: PathBuf,
        task: impl FnOnce() -> Event + Send + 'static,
        failed: impl FnOnce() -> Event + Send + 'static,
    ) {
        self.writing.push(PendingWrite { kind, path });
        self.spawn(task, failed);
    }

    fn run_job(&mut self, job: Job) {
        if self.jobs.is_none() {
            self.jobs = spawn_worker();
        }

        let Some(jobs) = &self.jobs else {
            log::error!("no background worker, so the file task runs on the UI thread");
            run_contained(job);
            return;
        };

        if let Err(mpsc::SendError(job)) = jobs.send(job) {
            self.jobs = None;
            log::error!("the background worker stopped, so the file task runs on the UI thread");
            run_contained(job);
        }
    }
}

fn is_gone(path: &Path) -> bool {
    matches!(fs::metadata(path), Err(error) if error.kind() == io::ErrorKind::NotFound)
}

fn is_gone_from_its_folder(path: &Path) -> bool {
    is_gone(path) && path.parent().is_some_and(Path::is_dir)
}

fn revert_to_saved(model: &mut Model) {
    let transaction = match model.saved_version() {
        Ok(saved) => model
            .document()
            .transaction_to(saved, Command::RevertToSaved.title()),

        Err(reason) => {
            model.set_notice(Notice::warning(format!("{reason}.")));
            return;
        }
    };
    let revision = model.revision();

    model.perform(Action::Apply(transaction));

    if model.revision() == revision {
        return;
    }

    model.set_notice(Notice::success(format!(
        "Went back to “{}” as it was last saved. Undo brings your changes back.",
        model.display_name()
    )));
}

fn await_handover(handover: Option<&Handover>) {
    if let Some(handover) = handover
        && !handover.wait(HANDOVER_TIMEOUT)
    {
        log::warn!("the journal of the model closed before was still held");
    }
}

struct Journals<'a> {
    recovery_dir: Option<&'a Path>,
    kept: &'a BTreeSet<PathBuf>,
    scanning: &'a AtomicBool,
    cancel: &'a CancelToken,
}

impl Journals<'_> {
    fn of(&self, file: &Path) -> FileJournal {
        let giving_up = Instant::now() + IN_USE_RETRY;
        loop {
            let journal = journal_for_keeping(file, self.recovery_dir, self.kept);
            let worth_waiting = matches!(journal, FileJournal::InUse)
                && !self.cancel.is_cancelled()
                && (self.scanning.load(Ordering::SeqCst) || Instant::now() < giving_up);

            if !worth_waiting {
                return journal;
            }

            thread::sleep(IN_USE_POLL);
        }
    }
}

fn open_file(
    path: &Path,
    current: Option<&Path>,
    journals: &Journals<'_>,
    load: impl FnOnce(&Path) -> Result<Loaded, LoadError>,
) -> OpenOutcome {
    if current.is_some_and(|current| same_file_blocking(current, path)) {
        return OpenOutcome::AlreadyOpen;
    }

    let set_aside = match journals.of(path) {
        FileJournal::InUse => return OpenOutcome::InUse,
        FileJournal::Recoverable(recovered) => return OpenOutcome::Recoverable(recovered),
        FileJournal::None => Vec::new(),
        FileJournal::SetAside(kept) => kept,
    };
    loaded_or_failed(path, &set_aside, load)
}

fn reload_file(
    path: &Path,
    journals: &Journals<'_>,
    load: impl FnOnce(&Path) -> Result<Loaded, LoadError>,
) -> OpenOutcome {
    let set_aside = match journal_for_keeping(path, journals.recovery_dir, journals.kept) {
        FileJournal::Recoverable(recovered) => return OpenOutcome::Recoverable(recovered),
        FileJournal::SetAside(kept) => kept,
        FileJournal::InUse | FileJournal::None => Vec::new(),
    };
    loaded_or_failed(path, &set_aside, load)
}

fn loaded_or_failed(
    path: &Path,
    set_aside: &[PathBuf],
    load: impl FnOnce(&Path) -> Result<Loaded, LoadError>,
) -> OpenOutcome {
    let stamp = DiskStamp::of(path);

    match load(path) {
        Ok(loaded) => OpenOutcome::Loaded {
            loaded: Box::new(loaded),
            notes: set_aside
                .iter()
                .map(|kept| describe_set_aside(kept))
                .collect(),
            stamp,
        },
        Err(error) => OpenOutcome::Failed {
            error,
            missing: is_gone_from_its_folder(path),
        },
    }
}

type FoundFace = (Arc<FeatureResult>, FaceKey, String);

fn drawn_sketches(features: &[FeatureId], model: &mut Model) -> Option<Vec<(String, Sketch)>> {
    let document = model.document();
    let mut sketches = Vec::with_capacity(features.len());

    for feature in features {
        let Some(feature) = document.feature(*feature) else {
            model.set_notice(Notice::failure(
                "A sketch chosen for the export is no longer in the model, so nothing was \
                 written. Choose the sketches again and export once more.",
            ));
            return None;
        };
        let Some(sketch) = model
            .displayed_sketch(feature)
            .map(|displayed| Sketch::clone(&displayed))
        else {
            let reason = format!("“{}” has no solved geometry to export.", feature.name);

            model.set_notice(Notice::failure(reason));
            return None;
        };

        sketches.push((feature.name.clone(), sketch));
    }
    Some(sketches)
}

fn found_faces(choices: &[FaceChoice], model: &mut Model) -> Option<Vec<FoundFace>> {
    let evaluation = model.evaluation();
    let found: Option<Vec<FoundFace>> = choices
        .iter()
        .map(|choice| {
            let name = drawing_export::face_name(model, *choice)?;
            let result = evaluation.body_result(choice.body).map(Arc::clone)?;
            Some((result, choice.face, name))
        })
        .collect();

    if found.is_none() {
        model.set_notice(Notice::failure(MISSING_FACE));
    }
    found
}

fn named_faces(found: &[FoundFace]) -> Option<Vec<NamedFace<'_>>> {
    found
        .iter()
        .map(|(result, key, name)| {
            let body = result.solid()?;
            Some(NamedFace {
                name,
                solid: &body.solid,
                face: bodies::find_face(body, *key)?,
            })
        })
        .collect()
}

fn spawn_worker() -> Option<Sender<Job>> {
    let (jobs, queue) = mpsc::channel::<Job>();
    let spawned = thread::Builder::new()
        .name("files".to_owned())
        .spawn(move || {
            while let Ok(job) = queue.recv() {
                run_contained(job);
            }
        });
    match spawned {
        Ok(_) => Some(jobs),

        Err(error) => {
            log::error!("could not start the background file worker: {error}");
            None
        }
    }
}

fn run_on_own_thread(name: &'static str, job: Job) {
    run_where_possible(job, |work| {
        thread::Builder::new()
            .name(name.to_owned())
            .spawn(work)
            .map(drop)
    });
}

fn run_where_possible(job: Job, spawn: impl FnOnce(Job) -> io::Result<()>) {
    let slot = Arc::new(Mutex::new(Some(job)));
    let worker_slot = Arc::clone(&slot);
    let work: Job = Box::new(move || {
        if let Some(job) = worker_slot.lock().take() {
            run_contained(job);
        }
    });

    if let Err(error) = spawn(work) {
        log::error!("could not start a thread, so the file task runs on the UI thread: {error}");

        if let Some(job) = slot.lock().take() {
            run_contained(job);
        }
    }
}

fn internal_load_error() -> LoadError {
    LoadError::Crashed
}

fn not_written_for_another_model(path: &Path) -> Notice {
    Notice::warning(format!(
        "Nothing was written to “{}”, because another model was opened after you chose it. \
         Choose it again to write the model open now.",
        display_name(Some(path))
    ))
}

fn not_saved_for_another_model(path: &Path) -> Notice {
    Notice::warning(format!(
        "“{}” was not saved: another program had changed it, and another model was opened before \
         you chose whether to replace it. The file keeps what the other program saved.",
        display_name(Some(path))
    ))
}

fn run_contained(job: Job) {
    if panic::catch_unwind(AssertUnwindSafe(job)).is_err() {
        log::error!("a background file task panicked");
    }
}

fn with_extension(path: PathBuf) -> PathBuf {
    let is_model = path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case(FILE_EXTENSION));

    if is_model {
        return path;
    }

    let mut named = OsString::from(path.as_os_str());

    named.push(".");
    named.push(FILE_EXTENSION);
    PathBuf::from(named)
}

fn check_save_target(picked: &Path, current: Option<&Path>, journals: &Journals<'_>) -> SaveTarget {
    let named = with_extension(picked.to_path_buf());
    let target = canonical_location(&named);

    if current.is_some_and(|current| same_file_blocking(current, &target)) {
        return SaveTarget::Ready(target);
    }

    if let Some(refusal) = journal_refusal(journals, &target) {
        return refusal;
    }
    if named != picked && target.exists() {
        SaveTarget::Confirm(target)
    } else {
        SaveTarget::Ready(target)
    }
}

fn check_template_target(
    picked: &Path,
    current: Option<&Path>,
    journals: &Journals<'_>,
) -> TemplateTarget {
    let target = canonical_location(&with_extension(picked.to_path_buf()));

    if current.is_some_and(|current| same_file_blocking(current, &target)) {
        return TemplateTarget::OwnFile(target);
    }
    match journal_refusal(journals, &target) {
        Some(refusal) => TemplateTarget::Refused(refusal),
        None => TemplateTarget::Ready(picked.to_path_buf()),
    }
}

fn journal_refusal(journals: &Journals<'_>, target: &Path) -> Option<SaveTarget> {
    match journals.of(target) {
        FileJournal::InUse => Some(SaveTarget::InUse(target.to_path_buf())),
        FileJournal::Recoverable(_) => Some(SaveTarget::HasRecovery(target.to_path_buf())),
        FileJournal::None => None,

        FileJournal::SetAside(kept) => {
            for kept in kept {
                log::warn!("an unreadable journal was kept as {}", kept.display());
            }
            None
        }
    }
}

pub(crate) fn canonical_location(path: &Path) -> PathBuf {
    if let Ok(canonical) = dunce::canonicalize(path) {
        return canonical;
    }

    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
        return path.to_path_buf();
    };
    let parent = if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    };
    dunce::canonicalize(parent).map_or_else(|_| path.to_path_buf(), |parent| parent.join(name))
}

pub fn menu(
    ui: &mut Ui,
    model: &Model,
    (files, editing, cloud): (&Files, &SketchEditing, bool),
    bodies: &[FeatureId],
    entries: &mut MenuEntries<'_>,
    commands: &mut CommandFrame<'_>,
    actions: &mut Vec<Action>,
) {
    let history = model
        .path()
        .map(|_| ())
        .ok_or("Save the model to start keeping its versions");
    let exportable_parameters = if model.document().parameters().is_empty() {
        Err(parameters::NO_PARAMETERS)
    } else {
        Ok(())
    };
    let exportable_configurations = if model.document().configurations().rows.is_empty() {
        Err(configurations::NO_CONFIGURATIONS)
    } else {
        Ok(())
    };
    let again = files.export_again_name(model);
    let sendable = files.slicer_availability(model, bodies);
    let openable_in_fusion = files.fusion_app_availability(model, bodies);
    let revertible = model.saved_version().map(|_| ());
    let file_menu = menu_bar::top_menu(ui, "File", |ui| {
        entries.item(ui, Command::Home);
        ui.separator();
        entries.item(ui, Command::New);
        templates::menu(ui, files, entries, actions);
        entries.item(ui, Command::Open);
        ui.add_enabled_ui(!files.recent().is_empty(), |ui| {
            menu_bar::submenu(ui, icons::RECENT, OPEN_RECENT, |ui| {
                for path in files.recent() {
                    let row = recent_item(ui, path, files.is_missing(path));

                    if row.chosen {
                        actions.push(Action::File(FileCommand::OpenPath(path.clone())));
                    }

                    if row.removed {
                        actions.push(Action::File(FileCommand::ForgetRecent(path.clone())));
                    }
                }

                ui.separator();
                entries.item(ui, Command::ClearRecent);
            });
        })
        .response
        .on_disabled_hover_text(NO_RECENT);
        menu_bar::submenu(ui, icons::SAMPLE, OPEN_SAMPLE, |ui| {
            for sample in Sample::ALL {
                let command = Command::OpenSample(sample);
                let availability = entries.availability(command);

                entries.entry(
                    ui,
                    command,
                    sample.title(),
                    availability,
                    Some(sample.description()),
                );
            }
        });
        ui.separator();
        entries.items(ui, [Command::Save, Command::SaveAs]);
        menu_bar::submenu(
            ui,
            icons::command(Command::VersionHistory),
            HISTORY_AND_DETAILS,
            |ui| {
                entries.hinted(ui, Command::RevertToSaved, REVERT_HINT);
                entries.items(ui, [Command::VersionHistory, Command::ModelProperties]);
            },
        );
        ui.separator();
        menu_bar::submenu(ui, icons::command(Command::Import), IMPORT_MENU, |ui| {
            entries.hinted(ui, Command::Import, IMPORT_HINT);
            entries.hinted(ui, Command::ImportParameters, parameters::IMPORT_HINT);
        });

        if cloud {
            menu_bar::submenu(ui, icons::command(Command::Cloud), CLOUD_MENU, |ui| {
                entries.items(
                    ui,
                    [
                        Command::Cloud,
                        Command::CloudSignIn,
                        Command::CloudSignOut,
                        Command::OnshapeSignIn,
                        Command::OnshapeSignOut,
                        Command::CloudRefresh,
                    ],
                );
                ui.separator();
                entries.hinted(ui, Command::CloudSend, cloud_send::HINT);
                entries.hinted(
                    ui,
                    Command::CloudOpenInFusion,
                    cloud_send::OPEN_IN_FUSION_HINT,
                );
            });
        }

        menu_bar::submenu(ui, icons::command(Command::Export), EXPORT_MENU, |ui| {
            entries.item(ui, Command::Export);

            let title = entries.detail(Command::ExportAgain).map_or_else(
                || Command::ExportAgain.title(),
                |name| Command::ExportAgain.title_with(name),
            );
            let availability = entries.availability(Command::ExportAgain);

            entries.entry(
                ui,
                Command::ExportAgain,
                &title,
                availability,
                Some(EXPORT_AGAIN_HINT),
            );
            entries.hinted(ui, Command::ShowExportInFolder, SHOW_EXPORT_HINT);
            entries.hinted(ui, Command::OpenInSlicer, slicing::HINT);
            entries.hinted(ui, Command::OpenInFusionApp, fusion_app::HINT);

            if cloud {
                entries.hinted(
                    ui,
                    Command::CloudOpenInFusion,
                    cloud_send::OPEN_IN_FUSION_HINT,
                );
            }

            entries.hinted(ui, Command::ExportImage, IMAGE_HINT);

            for (command, unoffered, hint) in [
                (Command::ExportSketch, NOT_A_SKETCH, SKETCH_HINT),
                (Command::ExportFace, NOT_A_FACE, FACE_HINT),
            ] {
                let availability = entries.availability_or(command, unoffered);

                entries.entry(ui, command, &command.title(), availability, Some(hint));
            }

            entries.hinted(ui, Command::ExportParameters, parameters::EXPORT_HINT);
            ui.separator();
            entries.choice_with(
                ui,
                Command::KeepDrawingConstruction,
                files.keeps_drawing_construction(),
                KEEP_CONSTRUCTION_HINT,
            );
        });

        if files.has_recoverable() {
            ui.separator();
            entries.item(ui, Command::RecoverUnsaved);
        }

        ui.separator();
        entries.item(ui, Command::Quit);
    });
    let chosen = entries.take_chosen();

    if file_menu.clicked() {
        actions.push(Action::File(FileCommand::ListTemplates));
        actions.push(Action::File(FileCommand::CheckRecent));
        actions.push(Action::File(FileCommand::FindSlicer));
    }

    if commands.invoke(Command::OpenInSlicer, &sendable) || chosen.contains(&Command::OpenInSlicer)
    {
        actions.push(Action::File(FileCommand::OpenInSlicer(bodies.to_vec())));
    }

    if commands.invoke(Command::OpenInFusionApp, &openable_in_fusion)
        || chosen.contains(&Command::OpenInFusionApp)
    {
        actions.push(Action::File(FileCommand::OpenInFusionApp(bodies.to_vec())));
    }

    if commands.invoke_detailed(Command::ExportAgain, again.clone().ok(), &again)
        || chosen.contains(&Command::ExportAgain)
    {
        actions.push(Action::File(FileCommand::ExportAgain));
    }

    let shown = files.export_to_show().map(Path::to_path_buf);

    if (commands.invoke(Command::ShowExportInFolder, &shown)
        || chosen.contains(&Command::ShowExportInFolder))
        && let Ok(path) = shown
    {
        actions.push(Action::File(FileCommand::ShowInFolder(path)));
    }

    if commands.invoke(Command::RevertToSaved, &revertible)
        || chosen.contains(&Command::RevertToSaved)
    {
        actions.push(Action::File(FileCommand::RevertToSaved));
    }

    let outside = files.outside_change().ok_or(NO_OUTSIDE_CHANGE);
    let reloadable = files.on_disk.reloadable().map(|_| ()).ok_or(NOT_RELOADABLE);

    if commands.invoke(Command::ReloadFromDisk, &reloadable) {
        actions.push(Action::File(FileCommand::OnDisk(DiskChoice::Reload)));
    }

    if commands.invoke(Command::DismissOutsideChange, &outside) {
        actions.push(Action::File(FileCommand::OnDisk(DiskChoice::Dismiss)));
    }

    if commands.invoke(Command::KeepDrawingConstruction, &Ok::<(), String>(()))
        || chosen.contains(&Command::KeepDrawingConstruction)
    {
        actions.push(Action::File(FileCommand::KeepDrawingConstruction(
            !files.keeps_drawing_construction(),
        )));
    }

    let recoverable = if files.has_recoverable() {
        Ok(())
    } else {
        Err("There is no unsaved work to recover")
    };

    if commands.invoke(Command::RecoverUnsaved, &recoverable)
        || chosen.contains(&Command::RecoverUnsaved)
    {
        actions.push(Action::File(FileCommand::ShowRecovery));
    }

    let remembered = if files.recent().is_empty() {
        Err(NO_RECENT)
    } else {
        Ok(())
    };

    if commands.invoke(Command::ClearRecent, &remembered) || chosen.contains(&Command::ClearRecent)
    {
        actions.push(Action::File(FileCommand::ClearRecent));
    }

    for slot in RecentSlot::ALL {
        for command in [Command::OpenRecent(slot), Command::ForgetRecent(slot)] {
            match files.recent().get(slot.index()) {
                Some(path) => {
                    let detail = Some(display_name(Some(path)));

                    if commands.invoke_detailed(command, detail, &Ok::<(), String>(())) {
                        let file_command = match command {
                            Command::ForgetRecent(_) => FileCommand::ForgetRecent(path.clone()),
                            _ => FileCommand::OpenPath(path.clone()),
                        };

                        actions.push(Action::File(file_command));
                    }
                }

                None => {
                    if commands.take(command) {
                        actions.push(Action::Inform(Notice::warning(format!(
                            "{}: there are not that many recent models",
                            command.title()
                        ))));
                    }
                }
            }
        }
    }

    for sample in Sample::ALL {
        let command = Command::OpenSample(sample);

        if commands.available(command) || chosen.contains(&command) {
            actions.push(Action::File(FileCommand::OpenSample(sample)));
        }
    }

    for command in FILE_COMMANDS {
        let availability = match command {
            Command::VersionHistory => history,
            Command::ExportParameters => exportable_parameters,
            Command::ExportConfigurations => exportable_configurations,
            _ => Ok(()),
        };
        let invoked = commands.invoke(command, &availability);

        if !invoked && !chosen.contains(&command) {
            continue;
        }

        let action = match command {
            Command::New => Action::File(FileCommand::New),
            Command::NewFromTemplate => Action::File(FileCommand::NewFromTemplate(None)),
            Command::SaveAsTemplate => Action::File(FileCommand::SaveAsTemplate),
            Command::Open => Action::File(FileCommand::Open),
            Command::Save => Action::File(FileCommand::Save),
            Command::SaveAs => Action::File(FileCommand::SaveAs),
            Command::VersionHistory => Action::File(FileCommand::History(HistoryCommand::Show)),

            Command::ModelProperties => {
                Action::Preferences(PreferencesCommand::ShowModelProperties)
            }

            Command::Import => Action::File(FileCommand::Import {
                into: editing.feature(),
            }),
            Command::Export => Action::File(FileCommand::Export(ExportCommand::Show)),
            Command::ExportImage => Action::File(FileCommand::ExportImage(ImageCommand::Show)),
            Command::ImportParameters => Action::File(FileCommand::ImportParameters),
            Command::ExportParameters => Action::File(FileCommand::ExportParameters),
            Command::ImportConfigurations => Action::File(FileCommand::ImportConfigurations),
            Command::ExportConfigurations => Action::File(FileCommand::ExportConfigurations),
            Command::Preferences => Action::Preferences(PreferencesCommand::Show),
            _ => Action::File(FileCommand::Quit),
        };

        actions.push(action);
    }

    for command in [
        Command::KeyboardShortcuts,
        Command::ExportSketch,
        Command::ExportFace,
        Command::Home,
        Command::Cloud,
        Command::CloudSignIn,
        Command::CloudSignOut,
        Command::OnshapeSignIn,
        Command::OnshapeSignOut,
        Command::CloudRefresh,
        Command::CloudSend,
        Command::CloudOpenInFusion,
    ] {
        if chosen.contains(&command) {
            commands.trigger(command);
        }
    }
}

pub fn activity(
    ui: &mut Ui,
    model: &Model,
    files: &Files,
    commands: &mut CommandFrame<'_>,
    actions: &mut Vec<Action>,
) {
    if let Some(reason) = model.unprotected() {
        widgets::pill(ui, Tone::Warning, "Not protected").on_hover_text(format!(
            "Unsaved changes are not protected against a crash: {reason}. caditor keeps trying; \
             saving keeps your work safe."
        ));
    }

    if model.is_saving() {
        widgets::progress("Saving…").show(ui);
    }

    if files.is_picking() {
        widgets::progress("Waiting for the file dialog…").show(ui);

        let stop = ui.add(widgets::button("Stop waiting")).on_hover_text(
            "The file dialog may be behind this window. Stop waiting to use caditor again; what \
             is chosen in that dialog afterwards is ignored. (Esc)",
        );

        if stop.clicked() {
            actions.push(Action::File(FileCommand::CancelPick));
        }
    }

    import_activity(ui, files, commands, actions);
    export::activity(ui, &files.exporter, commands, actions);
    image_export::activity(ui, &files.image, commands, actions);
}

fn import_activity(
    ui: &mut Ui,
    files: &Files,
    commands: &mut CommandFrame<'_>,
    actions: &mut Vec<Action>,
) {
    let running = files
        .importing
        .as_ref()
        .and_then(|importing| Some((importing.path.as_deref()?, importing.progress.stage())))
        .ok_or(NOT_IMPORTING);
    let mut cancel = commands.invoke(Command::CancelImport, &running);

    if let Ok((path, stage)) = running {
        let hover = commands.with_keys(
            Command::CancelImport,
            "Stop reading the file and add nothing to the model",
        );

        cancel |= widgets::progress(import_text(path, stage))
            .phase(import_phase(path, stage))
            .cancel(hover)
            .show(ui);
    }

    if cancel {
        actions.push(Action::File(FileCommand::CancelImport));
    }
}

fn import_phase(path: &Path, stage: ReadingStage) -> String {
    let file = display_name(Some(path));
    match stage {
        ReadingStage::Reading => format!("Importing “{file}”…"),
        ReadingStage::Building { .. } => format!("Importing “{file}”: building solids…"),
        ReadingStage::Storing { .. } => format!("Importing “{file}”: storing parts…"),
    }
}

fn import_text(path: &Path, stage: ReadingStage) -> String {
    let file = display_name(Some(path));
    match stage {
        ReadingStage::Reading => format!("Importing “{file}”…"),

        ReadingStage::Building { built, solids } => {
            format!("Importing “{file}”: {built} of {solids} solids built…")
        }

        ReadingStage::Storing { stored, parts } => {
            format!("Importing “{file}”: {stored} of {parts} parts stored…")
        }
    }
}

pub fn has_importable_extension(path: &Path) -> bool {
    is_drawing_file(path)
        || path.extension().is_some_and(|extension| {
            STEP_IMPORT_EXTENSIONS
                .iter()
                .chain(&MESH_IMPORT_EXTENSIONS)
                .any(|known| extension.eq_ignore_ascii_case(known))
        })
}

pub fn is_drawing_file(path: &Path) -> bool {
    path.extension().is_some_and(|extension| {
        DRAWING_IMPORT_EXTENSIONS
            .iter()
            .any(|known| extension.eq_ignore_ascii_case(known))
    })
}

pub fn is_model_file(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case(FILE_EXTENSION))
}

fn recent_item(ui: &mut Ui, path: &Path, missing: bool) -> widgets::RemovableItem {
    let name = display_name(Some(path));
    let folder = if missing {
        NOT_FOUND.to_owned()
    } else {
        onboarding::folder_name(path)
    };
    let location = path.display().to_string();
    let hover = if missing {
        format!("{location}\ncaditor cannot find this file now. Opening it says why.")
    } else {
        location
    };
    let remove = format!("Remove {name} from the recent models");
    widgets::removable_menu_item(
        ui,
        &MenuEntry {
            glyph: icons::FILE,
            title: &name,
            detail: &folder,
            muted: missing,
            hover: &hover,
            remove: &remove,
        },
    )
}

pub fn show(
    ui: &mut Ui,
    model: &Model,
    files: &Files,
    view: Option<SurfaceSize>,
    fusion: Option<Result<(), &str>>,
    actions: &mut Vec<Action>,
) {
    let ctx = ui.ctx().clone();
    let mut command = None;

    if regained_focus(&ctx) {
        actions.push(Action::File(FileCommand::CheckOnDisk));
    }

    if let Some(storage) = &files.closing {
        command = closing(&ctx, storage.since);
    } else if let Some(waiting) = &files.waiting_for_exports {
        command = finishing_exports(
            &ctx,
            &files.running_work(),
            files.exports_running(),
            waiting,
        );
    } else if let Some(open) = &files.opening {
        command = opening(&ctx, &open.path, open.origin);
    } else if let Some(intent) = &files.guard {
        command = guard(&ctx, model, intent).map(FileCommand::Guard);
    } else if let Some((replacement, _)) = &files.confirm_replace {
        command = confirm_replace(&ctx, replacement).map(FileCommand::Replace);
    } else if let Some((path, _)) = &files.changed_on_disk {
        command = changed_on_disk(&ctx, path).map(FileCommand::OutsideChange);
    } else if let Some(path) = files.on_disk.asking() {
        command = reload_prompt(&ctx, path).map(FileCommand::Reload);
    } else if let Some(report) = &files.report {
        command = show_report(&ctx, report);
    } else if let Some(arranging) = &files.arranging {
        let into_edited_sketch = arranging
            .into
            .is_some_and(|feature| editing::edited_sketch(model.document(), feature).is_some());

        command = import_options::dialog(&ctx, model, arranging, into_edited_sketch)
            .map(FileCommand::ImportOptions);
    } else if let Some(scaling) = &files.scaling {
        command = import_unit::dialog(&ctx, model, scaling).map(FileCommand::ImportUnit);
    } else if let Some(naming) = files.cloud_naming() {
        command = cloud_send::name_dialog(&ctx, naming).map(FileCommand::NameCloudSend);
    } else if files.showing_recovery() {
        command = recovery(&ctx, files);
    } else if files.exporter.is_open() {
        match export::dialog(&ctx, model, &files.exporter, files.slicer_missing(), fusion) {
            Some(ExportCommand::OpenInFusion) => {
                actions.push(Action::File(FileCommand::Export(ExportCommand::Hide)));
                actions.push(Action::Cloud(CloudCommand::OpenInFusion));
            }

            other => command = other.map(FileCommand::Export),
        }
    } else if files.image.is_open() {
        command =
            image_export::dialog(&ctx, model, &files.image, view).map(FileCommand::ExportImage);
    } else if files.drawing.is_open() {
        command = drawing_export::dialog(
            &ctx,
            model,
            &files.drawing,
            files.keeps_drawing_construction(),
        );
    } else if files.history.is_open() {
        command = history::dialog(&ctx, model, &files.history).map(FileCommand::History);
    } else if let Some(draft) = &files.parameter_import {
        command = parameters::dialog(&ctx, draft);
    } else if let Some(draft) = &files.configuration_import {
        command = configurations::dialog(&ctx, draft);
    }

    if let Some(command) = command {
        actions.push(Action::File(command));
    }
}

fn regained_focus(ctx: &egui::Context) -> bool {
    ctx.input(|input| {
        input
            .events
            .iter()
            .any(|event| matches!(event, egui::Event::WindowFocused(true)))
    })
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use super::*;

    #[test]
    fn a_job_runs_on_the_calling_thread_when_no_thread_can_be_started() {
        let ran_on = Arc::new(Mutex::new(None));
        let recorded = Arc::clone(&ran_on);

        run_where_possible(
            Box::new(move || *recorded.lock() = Some(thread::current().id())),
            |_| Err(io::Error::from(io::ErrorKind::WouldBlock)),
        );

        assert_eq!(*ran_on.lock(), Some(thread::current().id()));
    }

    #[test]
    fn a_job_runs_once_on_the_thread_that_took_it() {
        let runs = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&runs);
        let (done, finished) = mpsc::channel();

        run_where_possible(
            Box::new(move || {
                counted.fetch_add(1, Ordering::SeqCst);

                let _ = done.send(thread::current().id());
            }),
            |work| thread::Builder::new().spawn(work).map(drop),
        );

        let thread = finished.recv_timeout(Duration::from_secs(10)).unwrap();

        assert_ne!(thread, thread::current().id());
        assert_eq!(runs.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_panicking_job_is_contained() {
        run_where_possible(Box::new(|| std::panic::panic_any("boom")), |_| {
            Err(io::Error::from(io::ErrorKind::WouldBlock))
        });
    }

    #[cfg(unix)]
    #[test]
    fn a_model_reached_through_a_link_is_the_open_model_and_a_save_target_resolves_it() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real");
        let linked = dir.path().join("linked");

        fs::create_dir(&real).unwrap();
        std::os::unix::fs::symlink("real", &linked).unwrap();
        fs::write(real.join("model.caditor"), "model").unwrap();

        let through_link = linked.join("model.caditor");
        let canonical = dunce::canonicalize(real.join("model.caditor")).unwrap();
        let scanning = AtomicBool::new(false);
        let cancel = CancelToken::never();

        let kept = BTreeSet::new();
        let journals = Journals {
            recovery_dir: None,
            kept: &kept,
            scanning: &scanning,
            cancel: &cancel,
        };

        let outcome = open_file(&canonical, Some(&through_link), &journals, |_| {
            Err(LoadError::NotAModel)
        });

        assert!(matches!(outcome, OpenOutcome::AlreadyOpen));
        assert_eq!(canonical_location(&through_link), canonical);
        assert_eq!(
            canonical_location(&linked.join("new.caditor")),
            canonical.with_file_name("new.caditor")
        );
    }
}
