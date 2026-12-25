use std::{
    cell::OnceCell,
    collections::{BTreeSet, VecDeque},
    panic::{self, AssertUnwindSafe},
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow};
use caditor_cloud::Service;
use caditor_document::{Document, FeatureId};
use caditor_render::{
    Background, FrameStart, ImageError, ImageRequest, PickPoll, RenderError, Renderer, SurfaceSize,
    ViewportFrame, Wake, WindowTarget,
};
use egui_winit::accesskit_winit;
use jiff::Timestamp;
use parking_lot::Mutex;
use winit::{
    application::ApplicationHandler,
    dpi::{self, PhysicalPosition, PhysicalSize},
    event::{StartCause, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoopProxy},
    window::{Window, WindowAttributes, WindowId},
};

use crate::{
    about,
    analysis::{Analysis, AnalysisCommand, AnalysisTool, Kind},
    analysis_panel::{self, AnalysisContext},
    appearance::{self, MAX_SCALE, MIN_SCALE, SCALE_STEP, Skin, Skins},
    assistant::{Assistant, AssistantServices},
    assistant_panel,
    backdrop::Backdrop,
    body_appearance, body_selection, canvas,
    cloud::{Cloud, CloudCommand, CloudServices, Refusal},
    cloud_dialog::{self, CloudDialog, DialogView},
    comb::CombTool,
    comb_panel,
    commands::{self, Clipboard, Command, CommandFrame, Declined, Offer, Situation},
    completion,
    configurations::{self, ConfigurationsDraft},
    constraint_trial, defender, draft_tools, drawing_auxiliaries, drawing_export,
    drawings_panel::{self, DrawingsContext, DrawingsTool},
    drop_target,
    editing::{self, EditingCommand, SketchEditing, Tool},
    feature_tree,
    file_drops::FileDrops,
    files::{self, FileCommand, Files},
    font_fallbacks::FallbackFonts,
    fonts, gear_panel,
    graphics::{FramePacer, Hardware},
    guide::{self, SidePanel},
    guide_panel::{self, Guide},
    home::{self, Home, HomeView},
    image_export::{ReadPixels, RenderedRows},
    interference::InterferenceTool,
    interference_panel::{self, InterferenceContext},
    island::Surroundings,
    isocurve_panel,
    isocurves::IsocurveTool,
    last_values, layout,
    lighting::Lighting,
    lighting_panel::{self, LightingTool, SkyPicture},
    logo,
    measure::MeasureTool,
    measure_panel::{self, MeasureContext},
    menu_bar::{self, MenuContext, MenuEntries},
    messages,
    model::{Action, Model, Notice, WakerFactory},
    model_properties::{self, PropertiesDraft},
    offers::SelectionOffers,
    onboarding::{self, HintChoice, WelcomeChoice},
    overlay::Overlay,
    pair_reading::PairReading,
    palette::{self, Palette},
    panels::{self, Focus, PanelState, TreeContext},
    parameter_table,
    placement::{
        LogicalSize, MIN_WINDOW_HEIGHT, MIN_WINDOW_WIDTH, MonitorArea, PanelLayout, Position,
        WindowPlacement,
    },
    preferences::{
        self, Appearance, AssistantPrefsView, ExportMemory, PreferenceChange, Preferences,
        PreferencesCommand, PreferencesTab, PreferencesView, Restored, StartingToggles, Startup,
        TitleBar, TooltipDelay, Transitions,
    },
    properties_panel,
    queued::{self, Rerun},
    reference_picking::{self, Slot},
    repeating::{Repeat, Repetition},
    save_preview::PREVIEW_SIZE,
    saved_views::{self, ViewsDraft},
    scale_model::{self, ScaleDraft},
    scene_palette::{Canvas, Contrast},
    section::{self, SectionCommand, SectionTool},
    section_panel::{self, SectionContext},
    selection::{Selection, SelectionFilter, SketchSelectionFilter},
    selection_sets::{self, SetsDraft},
    shell_tools,
    shortcut_editor::{self, ShortcutEditor},
    sketch_pattern_panel, sketch_toolbar,
    sketch_tools::{self, EnteredDimension, ValueEntry},
    startup_check::StartupCheck,
    status_bar::{self, StatusContext},
    system_settings, text_panel,
    themes::{Look, Resolved, Theme, UserThemes},
    tidy_panel,
    tidying::Tidying,
    toggles::{OpenPanels, ToggleStates},
    toolbar::{self, ToolbarContext},
    undo_history,
    upload_badge::UploadRequest,
    version_preview::PICTURE_SIZE,
    viewport::ViewportState,
    visibility::{self, Needs},
    widgets,
    window_export::WindowExport,
    window_frame::{self, Chrome},
};

#[derive(Debug)]
pub enum AppEvent {
    Wake,
    Accessibility(accesskit_winit::Event),
}

impl From<accesskit_winit::Event> for AppEvent {
    fn from(event: accesskit_winit::Event) -> Self {
        Self::Accessibility(event)
    }
}

pub fn waker_factory(proxy: EventLoopProxy<AppEvent>) -> WakerFactory {
    Box::new(move || {
        let proxy = proxy.clone();
        Box::new(move || {
            if proxy.send_event(AppEvent::Wake).is_err() {
                log::debug!("the event loop closed before background work finished");
            }
        })
    })
}

pub fn window_title(model: &Model) -> String {
    let marker = if model.is_dirty() { "*" } else { "" };
    format!(
        "{marker}{}{TITLE_SEPARATOR}{}",
        model.display_label(),
        about::NAME
    )
}

fn is_window_title(model: &Model, title: &str) -> bool {
    let marker = if model.is_dirty() { "*" } else { "" };
    title
        .strip_prefix(marker)
        .and_then(|rest| rest.strip_suffix(about::NAME))
        .and_then(|rest| rest.strip_suffix(TITLE_SEPARATOR))
        .is_some_and(|name| name == model.display_label())
}

const TITLE_SEPARATOR: &str = " — ";
const FIRST_RETRY: Duration = Duration::from_millis(16);
const MAX_RETRY: Duration = Duration::from_secs(1);
const MAX_RETRY_DOUBLINGS: u32 = 6;
const HIDDEN_PROBE: Duration = Duration::from_secs(5);
const LAYOUT_SAVE_DELAY: Duration = Duration::from_secs(1);
const PICK_FALLBACK: Duration = Duration::from_millis(250);
const SETTINGS_FLUSH: Duration = Duration::from_secs(2);
const NO_TIP: &str = "No tip is shown";
const GIVE_UP_AFTER_FAILED_FRAMES: u32 = 5;
const GIVE_UP_AFTER_FRAME_ERRORS: u32 = 8;
const FRAME_FAILED: &str = "Something went wrong while drawing the window, so caditor closed its \
                            dialogs and tools and cleared the selection. Your model and unsaved \
                            changes are kept.";
const FEATURES_SUPPRESSED: &str = "The window still could not be drawn, so every feature was \
                                   suppressed. Unsuppress them one at a time in the feature tree \
                                   to find the one at fault, or Undo to bring them all back.";

pub struct Workspace {
    pub viewport: ViewportState,
    pub panels: PanelState,
    pub editing: SketchEditing,
    pub preferences: Preferences,
    pub preferences_open: bool,
    pub preferences_tab: PreferencesTab,
    pub preferences_search: String,
    pub hardware: Hardware,
    pub palette: Palette,
    pub shortcut_editor: Option<ShortcutEditor>,
    pub restored: Option<Restored>,
    pub welcome_open: bool,
    pub home: Home,
    pub cloud: Cloud,
    pub cloud_dialog: Option<CloudDialog>,
    pub assistant: Assistant,
    pub about_open: bool,
    pub messages_open: bool,
    pub undo_history_open: bool,
    pub model_properties: Option<PropertiesDraft>,
    pub saved_views: Option<ViewsDraft>,
    pub selection_sets: Option<SetsDraft>,
    pub configurations: Option<ConfigurationsDraft>,
    pub scale_model: Option<ScaleDraft>,
    pub last_offers: Vec<Offer>,
    pub selection_offers: SelectionOffers,
    pub measure: MeasureTool,
    pub interference: InterferenceTool,
    pub drawings: DrawingsTool,
    pub analysis: AnalysisTool,
    pub comb: CombTool,
    pub isocurves: IsocurveTool,
    pub lighting: LightingTool,
    pub backdrop: Backdrop,
    pub tidying: Tidying,
    pub section: SectionTool,
    pub guide: Guide,
    pub defender_asked: bool,
    pub(crate) frame_failures: FrameFailures,
    fallback_fonts: FallbackFonts,
    applied_appearance: Option<(Appearance, u64)>,
    usable_look: Option<(Look, bool)>,
    theme_noticed: Option<(Theme, u64)>,
    applied_title_bar: Option<TitleBar>,
    applied_tooltip_delay: Option<TooltipDelay>,
    applied_animation_time: Option<f32>,
    keyboard_was_taken: bool,
    deferred_commands: Vec<Command>,
    pub(crate) dropped_commands: Vec<Command>,
    repetition: Repetition,
    pair_reading: PairReading,
    awaiting_paste: Option<Command>,
    copied: Option<String>,
    principal_listed: visibility::PrincipalSet,
    session: u64,
}

impl Workspace {
    #[cfg(test)]
    pub fn new() -> Self {
        let mut preferences = Preferences::default();

        preferences.onboarding = crate::onboarding::Onboarding::finished();
        Self::with_preferences(preferences)
    }

    pub fn with_preferences(preferences: Preferences) -> Self {
        let welcome_open = !preferences.onboarding.welcomed;
        let cloud = Cloud::new(&preferences.cloud, CloudServices::without_files());
        let assistant = Assistant::new(AssistantServices::without_files());
        let mut viewport = ViewportState::new();

        viewport.set_navigation(preferences.navigation);
        viewport.set_view_details(preferences.view_details);
        viewport.set_sketching(preferences.sketching);
        viewport.start_with(preferences.sketching.at_start);

        let palette = Palette::with_recent(preferences.palette_recent.clone());
        Self {
            viewport,
            panels: PanelState::with_layout(preferences.panels),
            editing: SketchEditing::default(),
            preferences,
            preferences_open: false,
            preferences_tab: PreferencesTab::default(),
            preferences_search: String::new(),
            hardware: Hardware::default(),
            palette,
            shortcut_editor: None,
            restored: None,
            welcome_open,
            home: Home::default(),
            cloud,
            cloud_dialog: None,
            assistant,
            about_open: false,
            messages_open: false,
            undo_history_open: false,
            model_properties: None,
            saved_views: None,
            selection_sets: None,
            configurations: None,
            scale_model: None,
            last_offers: Vec::new(),
            selection_offers: SelectionOffers::default(),
            measure: MeasureTool::default(),
            interference: InterferenceTool::default(),
            drawings: DrawingsTool::default(),
            analysis: AnalysisTool::default(),
            comb: CombTool::default(),
            isocurves: IsocurveTool::default(),
            lighting: LightingTool::default(),
            backdrop: Backdrop::default(),
            tidying: Tidying::default(),
            section: SectionTool::default(),
            guide: Guide::default(),
            defender_asked: false,
            frame_failures: FrameFailures::default(),
            fallback_fonts: FallbackFonts::Off,
            applied_appearance: None,
            usable_look: None,
            theme_noticed: None,
            applied_title_bar: None,
            applied_tooltip_delay: None,
            applied_animation_time: None,
            keyboard_was_taken: false,
            deferred_commands: Vec::new(),
            dropped_commands: Vec::new(),
            repetition: Repetition::default(),
            pair_reading: PairReading::default(),
            awaiting_paste: None,
            copied: None,
            principal_listed: visibility::PrincipalSet::NONE,
            session: 0,
        }
    }

    fn after_failed_frame(&mut self) {
        self.viewport.forget_document();
        self.panels = PanelState::with_layout(self.preferences.panels);
        self.editing = SketchEditing::default();
        self.preferences_open = false;
        self.shortcut_editor = None;
        self.palette = Palette::with_recent(self.preferences.palette_recent.clone());
        self.restored = None;
        self.welcome_open = false;
        self.home.close();
        self.cloud_dialog = None;
        self.assistant.after_failed_frame();
        self.about_open = false;
        self.messages_open = false;
        self.undo_history_open = false;
        self.model_properties = None;
        self.saved_views = None;
        self.selection_sets = None;
        self.configurations = None;
        self.scale_model = None;
        self.last_offers.clear();
        self.selection_offers = SelectionOffers::default();
        self.pair_reading = PairReading::default();
        self.measure = MeasureTool::default();
        self.interference = InterferenceTool::default();
        self.drawings = DrawingsTool::default();
        self.analysis = AnalysisTool::default();
        self.comb = CombTool::default();
        self.isocurves = IsocurveTool::default();
        self.tidying = Tidying::default();
        self.section = SectionTool::default();
        self.guide = Guide::default();
        self.defender_asked = false;
        self.applied_appearance = None;
        self.applied_title_bar = None;
        self.applied_tooltip_delay = None;
        self.applied_animation_time = None;
        self.keyboard_was_taken = false;
        self.deferred_commands.clear();
        self.awaiting_paste = None;
    }

    #[cfg(test)]
    pub(crate) fn queue_command(&mut self, command: Command) {
        self.deferred_commands.push(command);
    }

    fn sync(&mut self, model: &Model) {
        if self.session != model.session() {
            self.session = model.session();
            self.viewport.forget_document();
            self.panels.forget_document();
            self.model_properties = None;
            self.saved_views = None;
            self.selection_sets = None;
            self.configurations = None;
            self.scale_model = None;
            self.measure.forget();
            self.interference.forget();
            self.drawings = DrawingsTool::default();
            self.analysis.forget();
            self.comb.forget();
            self.isocurves.forget();
            self.tidying.close();
            self.section.forget();
        }
    }

    fn preview_preference(&mut self, change: PreferenceChange, model: &mut Model) {
        let refresh_clis = matches!(
            change,
            PreferenceChange::AssistantCliProgram(..)
                | PreferenceChange::SectionDefaults(preferences::Section::Assistant)
                | PreferenceChange::Defaults(PreferencesTab::General)
        );
        let before = self.preferences.sketching.at_start;

        self.preferences.apply(change);
        self.follow_preferences(model, before);

        if refresh_clis {
            self.assistant.refresh_clis(&self.preferences.assistant);
        }
    }

    fn follow_preferences(&mut self, model: &mut Model, started_with: StartingToggles) {
        apply_preferences(model, &self.preferences);
        self.cloud.configure(&self.preferences.cloud);
        self.viewport.set_navigation(self.preferences.navigation);
        self.viewport
            .set_view_details(self.preferences.view_details);
        self.viewport.set_sketching(self.preferences.sketching);
        self.viewport.set_notice_time(self.preferences.notice_time);

        if self.preferences.sketching.at_start != started_with {
            self.viewport
                .start_with(self.preferences.sketching.at_start);
        }
    }

    fn preferences_command(
        &mut self,
        command: PreferencesCommand,
        model: &mut Model,
        files: &mut Files,
    ) {
        match command {
            PreferencesCommand::Show => {
                self.preferences_open = true;
                self.assistant.ensure_loaded(&self.preferences.assistant);
                files.perform(FileCommand::ListTemplates, model);
                files.perform(FileCommand::ListThemes, model);
            }

            PreferencesCommand::ReloadThemes => files.perform(FileCommand::ListThemes, model),

            PreferencesCommand::Hide => {
                self.preferences_open = false;
                self.restored = None;
                self.preferences_search.clear();
            }

            PreferencesCommand::ShowShortcuts => {
                self.shortcut_editor
                    .get_or_insert_with(ShortcutEditor::default);
            }

            PreferencesCommand::HideShortcuts => {
                self.shortcut_editor = None;
                self.restored = None;
            }

            PreferencesCommand::ShowWelcome => self.welcome_open = true,

            PreferencesCommand::CloseWelcome => {
                self.welcome_open = false;

                if !self.preferences.onboarding.welcomed {
                    self.preferences.apply(PreferenceChange::Welcomed);
                    files.store_settings(self.preferences.settings());
                }
            }

            PreferencesCommand::ShowHome => self.home.open(model),

            PreferencesCommand::ShowCloud(project) => {
                if self.preferences.cloud.enabled {
                    self.cloud_dialog = Some(CloudDialog::at(project));
                }
            }

            PreferencesCommand::ShowCloudToSend => {
                if self.preferences.cloud.enabled {
                    self.cloud_dialog = Some(CloudDialog::choosing_where_to_send());
                }
            }

            PreferencesCommand::ShowCloudToOpen => {
                if self.preferences.cloud.enabled {
                    self.cloud_dialog = Some(CloudDialog::choosing_where_to_open());
                }
            }

            PreferencesCommand::CloseCloud => self.cloud_dialog = None,
            PreferencesCommand::ShowAbout => self.about_open = true,
            PreferencesCommand::CloseAbout => self.about_open = false,
            PreferencesCommand::ShowMessages => self.messages_open = true,
            PreferencesCommand::CloseMessages => self.messages_open = false,
            PreferencesCommand::ShowUndoHistory => self.undo_history_open = true,
            PreferencesCommand::CloseUndoHistory => self.undo_history_open = false,

            PreferencesCommand::ShowModelProperties => {
                self.model_properties = Some(PropertiesDraft::of(model.document()));
            }

            PreferencesCommand::CloseModelProperties => self.model_properties = None,

            PreferencesCommand::ShowSavedViews => {
                let current = saved_views::saved_view(self.viewport.destination());

                self.saved_views = Some(ViewsDraft::of(model.document(), current));
            }

            PreferencesCommand::CloseSavedViews => self.saved_views = None,

            PreferencesCommand::GoToView(index) => {
                if let Some(named) = model.document().saved_views().named.get(index) {
                    self.viewport.show_saved_view(named.view);

                    if let Some(draft) = &mut self.saved_views {
                        draft.current = named.view;
                    }
                }
            }

            PreferencesCommand::ShowSelectionSets => {
                self.selection_sets = Some(SetsDraft::of(model.document()));
            }

            PreferencesCommand::CloseSelectionSets => self.selection_sets = None,

            PreferencesCommand::ShowScaleModel => {
                self.scale_model.get_or_insert_with(ScaleDraft::default);
            }

            PreferencesCommand::CloseScaleModel => self.scale_model = None,

            PreferencesCommand::ShowConfigurations => {
                self.configurations
                    .get_or_insert_with(ConfigurationsDraft::default);
            }

            PreferencesCommand::CloseConfigurations => self.configurations = None,

            PreferencesCommand::ShowDefenderReminder => {
                self.preferences_open = false;
                self.restored = None;
                self.defender_asked = true;
            }

            PreferencesCommand::SelectSet(index) => {
                let in_sketch = self.editing.feature().is_some();
                let notice = match selection_sets::choose(
                    model,
                    self.viewport.drawn(model.document()),
                    index,
                    in_sketch,
                ) {
                    Ok(chosen) => {
                        self.viewport.replace_selection(chosen.pickables);
                        Notice::info(chosen.report)
                    }

                    Err(reason) => Notice::warning(reason.to_string()),
                };

                model.perform(Action::Inform(notice));
            }

            PreferencesCommand::Tab(tab) => {
                self.preferences_tab = tab;
                self.restored = None;
                self.preferences_search.clear();
            }

            PreferencesCommand::Search(text) => self.preferences_search = text,

            PreferencesCommand::Change(change) => {
                self.restored = self.preferences.restoring(&change);
                self.preview_preference(change, model);
                files.store_settings(self.preferences.settings());
            }

            PreferencesCommand::Undo => {
                if let Some(restored) = self.restored.take() {
                    let before = self.preferences.sketching.at_start;
                    let refresh_clis = restored
                        .restoring()
                        .is_some_and(|restoring| restoring.resets(preferences::Section::Assistant));

                    self.preferences.undo(restored);
                    self.follow_preferences(model, before);

                    if refresh_clis {
                        self.assistant.refresh_clis(&self.preferences.assistant);
                    }

                    files.store_settings(self.preferences.settings());
                }
            }

            PreferencesCommand::Preview(change) => self.preview_preference(change, model),

            PreferencesCommand::RememberLast(values) => {
                let mut changed = false;

                for (slot, text) in values {
                    changed |= self.preferences.last_values.keep(slot, text);
                }

                if changed {
                    model.set_last_values(&self.preferences.last_values);
                    files.store_settings(self.preferences.settings());
                }
            }

            PreferencesCommand::RememberExports(exports) => {
                let preferences = &mut self.preferences;

                if preferences.export_memory == ExportMemory::Remembered
                    && preferences.exports != exports
                {
                    preferences.exports = exports;
                    files.store_settings(preferences.settings());
                }
            }

            PreferencesCommand::RememberImport(placement) => {
                if self.preferences.import_placement != placement {
                    self.preferences.import_placement = placement;
                    files.store_settings(self.preferences.settings());
                }
            }

            PreferencesCommand::RememberRecent(recent) => {
                self.preferences.palette_recent = recent;
                files.store_settings(self.preferences.settings());
            }

            PreferencesCommand::Assistant(command) => {
                let mut follow = Vec::new();

                self.assistant
                    .perform(command, &self.preferences.assistant, &mut follow);

                for action in follow {
                    if let Action::Inform(notice) = action {
                        model.perform(Action::Inform(notice));
                    }
                }
            }
        }
    }
}

pub fn apply_preferences(model: &mut Model, preferences: &Preferences) {
    model.set_length_unit(preferences.unit);
    model.set_angle_unit(preferences.angle);
    model.set_number_format(preferences.numbers);
    model.set_retention(preferences.retention);
    model.set_recent_colours(&preferences.recent_colours);
    model.set_last_values(&preferences.last_values);
    model.set_new_body_pieces(preferences.new_bodies.pieces());
    model.set_mesh_quality(preferences.graphics.curves.mesh_quality());
}

fn tip_commands(
    hint: Option<onboarding::Hint>,
    commands: &mut CommandFrame<'_>,
    actions: &mut Vec<Action>,
) {
    let shown = hint.ok_or(NO_TIP);
    let mut change = None;

    if commands.invoke(Command::DismissTip, &shown)
        && let Ok(hint) = shown
    {
        change = Some(PreferenceChange::DismissHint(hint));
    }

    if commands.invoke(Command::HideTips, &shown) {
        change = Some(PreferenceChange::ShowHints(false));
    }

    if let Some(change) = change {
        actions.push(Action::Preferences(PreferencesCommand::Change(change)));
    }
}

fn read_clipboard(ctx: &egui::Context, awaited: bool, copied: Option<&str>) -> Clipboard {
    let pasted = ctx.input_mut(|input| {
        let pasted = input.events.iter().rev().find_map(|event| match event {
            egui::Event::Paste(text) => Some(text.clone()),
            _ => None,
        });

        if awaited {
            input
                .events
                .retain(|event| !matches!(event, egui::Event::Paste(_)));
        }
        pasted
    });
    match pasted {
        Some(text) => Clipboard::Read(Some(text)),
        None if awaited => Clipboard::Read(copied.map(str::to_owned)),
        None => Clipboard::Unread,
    }
}

pub fn show(
    ui: &mut egui::Ui,
    model: &Model,
    files: &Files,
    workspace: &mut Workspace,
    actions: &mut Vec<Action>,
) {
    workspace.sync(model);
    actions.extend(workspace.cloud.poll());
    workspace.assistant.poll_ui(model, actions);
    workspace.home.follow(model, &workspace.editing);
    workspace.principal_listed = visibility::take_listing(ui.ctx());
    completion::publish(ui.ctx(), model);

    if model.is_checking_constraints() {
        ui.ctx().request_repaint_after(constraint_trial::PATIENCE);
    }

    match apply_appearance(ui.ctx(), workspace, files.themes(), actions) {
        Applied::FontsPending => return,
        Applied::Changed => ui.set_style(ui.ctx().global_style()),
        Applied::Unchanged => {}
    }

    window_frame::apply_title_bar(
        ui.ctx(),
        &mut workspace.applied_title_bar,
        workspace.preferences.title_bar,
    );

    let chrome = Chrome::of(ui.ctx(), workspace.preferences.title_bar);
    let text_focused = ui.ctx().text_edit_focused();
    let keyboard_taken = ui.ctx().egui_wants_keyboard_input() || workspace.keyboard_was_taken;
    let palette_open = workspace.palette.is_open();
    let modal_open = workspace.preferences_open
        || workspace.shortcut_editor.is_some()
        || workspace.welcome_open
        || workspace.cloud_dialog.is_some()
        || workspace.about_open
        || workspace.messages_open
        || workspace.undo_history_open
        || workspace.model_properties.is_some()
        || workspace.saved_views.is_some()
        || workspace.selection_sets.is_some()
        || workspace.configurations.is_some()
        || workspace.scale_model.is_some()
        || workspace.panels.deleting.is_some()
        || workspace.panels.noting.is_some();

    let dialog_open = modal_open || palette_open;
    let blocked = files.is_blocking() || dialog_open;
    let keys_free = !keyboard_taken && !blocked;
    let Workspace {
        viewport,
        panels,
        editing,
        preferences,
        preferences_open,
        preferences_tab,
        preferences_search,
        hardware,
        palette,
        shortcut_editor,
        restored,
        welcome_open,
        home,
        cloud,
        cloud_dialog,
        assistant,
        about_open,
        messages_open,
        undo_history_open,
        model_properties,
        saved_views,
        selection_sets,
        configurations,
        scale_model,
        last_offers,
        selection_offers,
        measure,
        interference,
        drawings,
        analysis,
        comb,
        isocurves,
        lighting,
        backdrop,
        tidying,
        section,
        guide,
        defender_asked,
        keyboard_was_taken,
        deferred_commands,
        dropped_commands,
        repetition,
        pair_reading,
        awaiting_paste,
        copied,
        ..
    } = workspace;

    panels.forget_missing(model.document(), model.revision());
    panels.double_click = preferences.double_click;

    let chosen_rows = panels.chosen();
    let tree_bodies = body_selection::tree_bodies(model.document(), &chosen_rows);
    let bodies_to_export = if tree_bodies.is_empty() {
        body_selection::bodies_in(viewport.selection())
    } else {
        tree_bodies.clone()
    };

    let offers = selection_offers.refresh(
        model,
        viewport.drawn(model.document()),
        viewport.selection(),
        editing,
        (&tree_bodies, &chosen_rows),
    );
    let between = pair_reading.refresh(model, viewport.selection());
    let situation = Situation {
        editing_sketch: editing.active().is_some(),
        drawing: viewport.is_drawing(),
        text_focused,
        keys_free,
        covered: home.is_open(),
    };
    let deferred = std::mem::take(deferred_commands);
    let awaited = awaiting_paste.take().filter(|_| !blocked);
    let clipboard = read_clipboard(ui.ctx(), awaited.is_some(), copied.as_deref());
    let recording = shortcut_editor
        .as_ref()
        .is_some_and(ShortcutEditor::is_recording);

    if !blocked {
        drawings.claim_delete(ui.ctx(), &preferences.keymap);
    }

    let mut triggered = if blocked {
        if !palette_open
            && !recording
            && commands::pressed(ui.ctx(), &preferences.keymap, Command::Guide, text_focused)
        {
            widgets::ask_dialog_help(ui.ctx());
        }
        Vec::new()
    } else {
        commands::dispatch(ui.ctx(), &preferences.keymap, &situation)
    };

    triggered.extend(awaited);

    if text_focused && !triggered.is_empty() {
        leave_text_field(ui.ctx());
        *deferred_commands = std::mem::take(&mut triggered);
    }

    if blocked {
        deferred_commands.extend(deferred);
    } else {
        triggered.extend(deferred);
    }

    triggered.extend(palette.take_chosen());

    if let Some(focus) = palette.take_focus() {
        panels.request_focus(focus);
    }

    if let Some((revealed, rows)) = palette.take_rows() {
        let chosen = match rows {
            palette::Rows::Body(body) => vec![body],
            palette::Rows::Folder(first) => model.document().group_run(first),
        };

        panels.choose_all(&chosen);
        panels.reveal(revealed);
    }

    if let Some(index) = palette.take_view() {
        actions.push(Action::Preferences(PreferencesCommand::GoToView(index)));
    }

    if let Some(index) = palette.take_selection_set() {
        actions.push(Action::Preferences(PreferencesCommand::SelectSet(index)));
    }

    if let Some(id) = palette.take_configuration() {
        actions.push(match configurations::switching(model.document(), id) {
            Ok(transaction) => Action::Apply(transaction),
            Err(reason) => Action::Inform(Notice::warning(reason.to_string())),
        });
    }

    let mut commands = CommandFrame::new(&preferences.keymap, triggered).with_clipboard(clipboard);
    let shown_panels = OpenPanels {
        measure: measure.open,
        interference: interference.open,
        analysis: analysis.open.then_some(analysis.kind),
        comb: comb.open,
        isocurves: isocurves.open,
        drawings: drawings.open,
        sheet_in_view: drawings.sheet_in_view(),
        lighting: lighting.open,
        full_screen: ui
            .ctx()
            .input(|input| input.viewport().fullscreen.unwrap_or(false)),
        assistant: assistant.open,
    };
    let toggles = ToggleStates::of(viewport, section.open)
        .with_cosmetic_threads(model.threads_shown_cosmetic())
        .with_principal_when_needed(preferences.view_details.principal_when_needed)
        .with_panels(shown_panels);
    let menu = MenuContext {
        views: model.document().saved_views(),
        sets: model.document().selection_sets(),
        files,
        editing,
        offers: last_offers,
        chrome,
        toggles,
        cloud: cloud.is_enabled(),
        bodies: &bodies_to_export,
    };

    let surroundings = Surroundings::begin(ui);

    menu_bar::show(ui, model, &menu, &mut commands, actions);

    let toolbar = ToolbarContext {
        drawn: viewport.drawn(model.document()),
        selection: viewport.selection(),
        editing,
        offers,
        measuring: measure.open,
        checking_interference: interference.open,
        analysing: analysis.open.then_some(analysis.kind),
        combing: comb.open,
        isocurving: isocurves.open,
        last_offers,
        toggles,
    };
    let chosen = toolbar::show(ui, model, &toolbar, &mut commands, actions);

    if !chosen.is_empty() {
        ui.ctx().request_repaint();
        deferred_commands.extend(chosen);
    }

    if commands.available(Command::Measure) {
        measure.toggle();
    }

    if commands.available(Command::ShowPrincipalWhenNeeded) {
        actions.push(Action::Preferences(PreferencesCommand::Change(
            PreferenceChange::PrincipalWhenNeeded(!preferences.view_details.principal_when_needed),
        )));
    }

    if commands.available(Command::Interference) {
        interference.toggle();
    }

    if commands.available(Command::Assistant) {
        assistant.toggle(&preferences.assistant);
    }

    drawings_panel::commands(model, drawings, &bodies_to_export, &mut commands, actions);
    analysis_commands(model, viewport.selection(), analysis, &mut commands);

    if commands.available(Command::Analysis(AnalysisCommand::Comb)) {
        comb.toggle();
    }

    if commands.available(Command::Analysis(AnalysisCommand::Isocurves)) {
        isocurves.toggle();
    }

    if commands.available(Command::Lighting) {
        lighting.toggle();
    }

    if commands.available(Command::ResetLighting) {
        actions.push(Action::Preferences(PreferencesCommand::Change(
            PreferenceChange::Lighting(Lighting::default()),
        )));
        actions.push(Action::Preferences(PreferencesCommand::Change(
            PreferenceChange::Backdrop(None),
        )));
    }

    if commands.available(Command::ChooseBackdrop) {
        actions.push(Action::File(FileCommand::ChooseBackdrop));
    }

    if commands.available(Command::ClearBackdrop) {
        actions.push(Action::Preferences(PreferencesCommand::Change(
            PreferenceChange::Backdrop(None),
        )));
    }

    section_commands(model, viewport, section, &mut commands);
    viewport.arc_on_tangent_arc_key(editing, &mut commands);

    let sketch_bar = sketch_toolbar::BarContext {
        selection: viewport.selection(),
        snaps: viewport.body_snaps(),
        last_offers,
        toggles,
        escape_finishes: preferences.sketching.escape_finishes,
    };
    let chosen = sketch_toolbar::show(
        ui,
        model,
        editing,
        &sketch_bar,
        &mut commands,
        panels,
        actions,
    );

    if !chosen.is_empty() {
        ui.ctx().request_repaint();
        deferred_commands.extend(chosen);
    }

    tidy_panel::commands(model, editing, viewport.selection(), tidying, &mut commands);
    tidying.refresh(model, editing.active().map(|active| active.feature));
    guide_commands(
        ui.ctx(),
        model,
        editing,
        &GuideBasis {
            panels,
            measure,
            interference,
            drawings,
            analysis,
            comb,
            isocurves,
            lighting,
            section,
            tidying,
            assistant_open: assistant.open,
        },
        guide,
        &mut commands,
    );

    let isolate_target = if bodies_to_export.is_empty() {
        Err("Select a body in the view or the tree first")
    } else {
        Ok(())
    };

    if commands.invoke(Command::IsolateBody, &isolate_target) {
        let target: BTreeSet<FeatureId> = bodies_to_export.iter().copied().collect();
        if target == *viewport.isolated() {
            actions.push(Action::ExitIsolate);
        } else {
            actions.push(Action::Isolate(bodies_to_export.clone()));
        }
    }

    let exit_isolate = (!viewport.isolated().is_empty())
        .then_some(())
        .ok_or("No body is isolated");

    if commands.invoke(Command::ExitIsolate, &exit_isolate) {
        actions.push(Action::ExitIsolate);
    }

    let isolated_chip = isolated_label(model.document(), viewport.isolated());
    let status = StatusContext {
        uploading: viewport.is_uploading(),
        upload_stopped: viewport.is_upload_stopped(),
        files,
        offers,
        between: between.as_deref(),
        appearance: &preferences.appearance,
        edited: editing.feature(),
        filter: if viewport.filter_applies() {
            viewport.filter()
        } else {
            SelectionFilter::Everything
        },
        sketch_filter: if viewport.sketch_filter_applies() {
            viewport.sketch_filter()
        } else {
            SketchSelectionFilter::Everything
        },
        lasso: viewport.lasso(),
        paint: viewport.paint(),
        select_through: viewport.select_through(),
        isolated: isolated_chip.as_deref(),
    };

    status_bar::show(ui, model, &status, panels, &mut commands, actions);

    let context = feature_tree::CommandContext {
        model,
        selection: viewport.selection(),
        editing,
    };

    panels::commands(&context, panels, &mut commands, actions);
    drawing_export::face_commands(
        model,
        viewport.selection(),
        &panels.chosen(),
        &mut commands,
        actions,
    );
    route_dimension_focus(panels, editing, viewport);
    reference_picking::publish(ui.ctx(), editing.picking());

    let open_panels = 1
        + usize::from(properties_panel::shown(ui.ctx(), editing).is_some())
        + usize::from(measure.open)
        + usize::from(interference.open)
        + usize::from(drawings.open)
        + usize::from(analysis.open)
        + usize::from(comb.open)
        + usize::from(isocurves.open)
        + usize::from(lighting.open)
        + usize::from(tidying.feature().is_some())
        + usize::from(gearing_open(editing))
        + usize::from(texting_open(editing))
        + usize::from(section.open)
        + usize::from(guide.open)
        + usize::from(assistant.open);
    let room = layout::panel_room(ui.ctx().content_rect().width(), open_panels);

    layout::share_right_width(ui.ctx(), panels.layout().right_width);

    let tree_context = TreeContext {
        selection: viewport.selection(),
        editing,
        keymap: &preferences.keymap,
        isolated: viewport.isolated(),
    };

    panels::show(ui, model, &tree_context, panels, room, actions);
    properties_panel::show(ui, model, &tree_context, &commands, panels, room, actions);
    preferences.panels = panels.layout();
    deferred_commands.append(&mut panels.requested);

    if guide.open {
        guide_panel::show(ui, guide, &preferences.keymap, room);
    }

    if assistant.open {
        assistant_panel::show(
            ui,
            assistant,
            &preferences.assistant,
            room,
            &mut commands,
            actions,
        );
    }

    route_dimension_focus(panels, editing, viewport);

    if let Some(chosen) = panels.chosen_in_tree.take() {
        viewport.select_only(chosen);
    }

    if let Some(command) = panels.sketch_command.take() {
        commands.trigger(command);
    }

    if let Some(chosen) = panels.selected_in_tree.take() {
        viewport.select_exactly(chosen);
    }

    viewport.hover_from_tree(panels.hovered_in_tree.take());
    viewport.show_chosen_rows(panels.chosen());
    viewport.hover_row(panels.hovered_row.take());

    if let Some(drawing) = panels.shown_drawing.take() {
        drawings.open = true;
        drawings.chosen = Some(drawing);
    }

    if let Some(place) = panels.shown_place.take() {
        viewport.show_place(place);
    }

    if measure.open {
        let context = MeasureContext {
            model,
            drawn: viewport.drawn(model.document()),
            selection: viewport.selection(),
            bodies: viewport.bodies(),
            tree_bodies: &tree_bodies,
        };

        measure_panel::show(ui, &context, measure, room, panels, &mut commands, actions);
    }

    let measured = measure
        .open
        .then(|| measure.measurements.readout())
        .flatten()
        .and_then(|readout| readout.line)
        .map(|line| {
            let label = measure_panel::line_label(&line, model.units());
            (line, label)
        });

    viewport.set_measured(measured);
    viewport.set_midpoint(pair_reading.midpoint());

    let marks = if interference.open {
        let context = InterferenceContext {
            model,
            drawn: viewport.drawn(model.document()),
            selection: viewport.selection(),
            tree_bodies: &tree_bodies,
        };

        interference_panel::refresh(&context, interference);

        if let Some(place) =
            interference_panel::show(ui, interference, room, &mut commands, actions)
        {
            viewport.show_place(place);
        }
        interference
            .listing
            .as_ref()
            .map(|listing| listing.marks().to_vec())
            .unwrap_or_default()
    } else {
        Vec::new()
    };

    viewport.set_interference(marks);

    if editing.active().is_some() {
        drawings.show_sheet_in_view(false);
    }

    if drawings.open {
        drawings.refresh(model);

        let face = drawing_auxiliaries::selected_face(model, viewport.selection());
        let context = DrawingsContext {
            model,
            selected: &bodies_to_export,
            face: &face,
        };

        drawings_panel::show(ui, &context, drawings, room, actions);
        drawings_panel::export_when_ready(model, drawings, actions);
    }

    let (analysing, shown) = if analysis.open {
        viewport.analyses().wake_with(|| model.waker());

        let context = AnalysisContext {
            model,
            drawn: viewport.drawn(model.document()),
            selection: viewport.selection(),
            bodies: viewport.bodies(),
            analyses: viewport.analyses(),
            style: viewport.style(),
            contrast: Contrast::of(
                preferences
                    .appearance
                    .in_effect(system_settings::more_contrast())
                    .high_contrast,
            ),
            canvas: canvas::canvas(ui.ctx()),
            shown: OnceCell::new(),
        };

        deferred_commands.extend(analysis_panel::show(
            ui,
            &context,
            analysis,
            room,
            &mut commands,
        ));

        let analysing = analysis.analysis(model).ok();
        let shown = if analysing.and_then(Analysis::faces).is_some() {
            context.into_shown()
        } else {
            Vec::new()
        };
        (analysing, shown)
    } else {
        (None, Vec::new())
    };
    let faces = analysing.and_then(Analysis::faces);

    let faces = viewport.analyses().prepare(faces, &shown);

    viewport.set_analysis(faces, analysing.and_then(Analysis::reflection));

    let combing = if comb.open {
        comb.follow(model, viewport.selection());

        let combed = comb.comb(model);

        if let Some(curve) = comb_panel::show(ui, model, comb, &combed, room) {
            viewport.hover_from_tree(Some(curve));
        }
        comb.open.then(|| comb.drawing(&combed))
    } else {
        None
    };

    viewport.set_comb(combing);

    let lines = if isocurves.open {
        isocurves.follow(viewport.selection());

        let shown = isocurves.isocurves(model);

        let hovered = isocurve_panel::show(
            ui,
            model.units(),
            isocurves,
            shown.as_deref(),
            room,
            &mut commands,
        );

        if let Some(face) = hovered {
            viewport.hover_from_tree(Some(face));
        }
        shown
            .filter(|_| isocurves.open)
            .map(|shown| isocurves.drawing(&shown))
    } else {
        None
    };

    viewport.set_isocurves(lines);

    if lighting.open {
        let sky = SkyPicture {
            path: preferences.backdrop.as_deref(),
            status: backdrop.status(),
        };
        let asked = lighting_panel::show(
            ui,
            (
                preferences.lighting,
                sky,
                preferences
                    .appearance
                    .body
                    .custom()
                    .unwrap_or(crate::body_appearance::DEFAULT_COLOUR),
            ),
            viewport.style(),
            room,
            lighting,
        );

        if let Some(command) = asked.command {
            actions.push(Action::Preferences(command));
        }

        deferred_commands.extend(asked.run);
    }

    viewport.set_lighting(preferences.lighting.render());
    backdrop.follow(preferences.backdrop.as_deref(), &|| model.waker());

    if let Some((path, failure)) = backdrop.poll() {
        actions.push(Action::Inform(Notice::failure(format!(
            "Could not use “{}” as the rendered view's sky: {failure}. The plain sky is drawn instead.",
            crate::model::display_name(Some(&path)),
        ))));
    }

    viewport.set_backdrop(
        backdrop
            .environment()
            .map(|environment| preferences.lighting.backdrop(Arc::clone(environment))),
    );

    let tidied = tidy_panel::show(ui, model, tidying, viewport.selection(), room);

    actions.extend(tidied.actions);

    if let Some(feature) = editing.feature().filter(|_| gearing_open(editing)) {
        let selected = sketch_tools::selected_entities(viewport.selection(), feature);
        let context = gear_panel::Context {
            model,
            feature,
            sketch: editing::edited_sketch(model.document(), feature),
            selected: &selected,
        };

        actions.extend(gear_panel::show(
            ui,
            &context,
            viewport.gear_settings(),
            room,
        ));
    }

    if let Some(feature) = editing.feature().filter(|_| texting_open(editing)) {
        let selected = sketch_tools::selected_entities(viewport.selection(), feature);
        let context = text_panel::Context {
            model,
            feature,
            sketch: editing::edited_sketch(model.document(), feature),
            selected: &selected,
        };

        actions.extend(text_panel::show(
            ui,
            &context,
            viewport.text_settings(),
            room,
        ));
    }

    if let Some(feature) = editing.feature().filter(|_| patterning_open(editing))
        && let Some(parts) = viewport.pattern_parts()
    {
        let context = sketch_pattern_panel::Context {
            model,
            feature,
            sketch: editing::edited_sketch(model.document(), feature),
        };

        actions.extend(sketch_pattern_panel::show(ui, &context, parts, room));
    }

    let mut previewed = tidied.previewed;

    previewed.extend(panels.reference_rows.take_previewed());
    viewport.preview_entities(previewed);

    if section.open {
        let context = SectionContext {
            model,
            selection: viewport.selection(),
            centre: viewport.model_centre(),
        };

        section_panel::show(ui, &context, section, room);
    }

    panels.set_right_width(layout::shared_right_width(ui.ctx()));
    preferences.panels = panels.layout();
    viewport.set_section(section.planes(model));

    let contrast = Contrast::of(
        preferences
            .appearance
            .in_effect(system_settings::more_contrast())
            .high_contrast,
    );

    viewport.set_contrast(contrast);
    viewport.set_start_card(preferences.onboarding.start_card && !*welcome_open);
    viewport.cover(home.is_open() || drawings.sheet_in_view());
    canvas::set_contrast(ui.ctx(), contrast);
    viewport.set_canvas(canvas::canvas(ui.ctx()));
    viewport.set_grid(canvas::grid(ui.ctx()));
    viewport.set_default_body(body_appearance::body_colour(ui.ctx()));

    let selection_before = viewport.selection().generation();

    viewport.show(
        ui,
        model,
        editing,
        keys_free && !home.is_open() && !drawings.sheet_in_view(),
        &mut commands,
        actions,
    );
    surroundings.finish(ui, viewport.rect(), editing.active().is_some());

    if !home.is_open()
        && drawings.sheet_in_view()
        && let Some(area) = viewport.rect()
    {
        let escaped = !dialog_open
            && !ui.ctx().text_edit_focused()
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));

        if escaped {
            drawings.escape_sheet_view();
        }

        drawings_panel::show_in_view(ui.ctx(), area, model, drawings, actions);
    }

    if home.is_open()
        && let Some(area) = viewport.rect()
    {
        let view = HomeView {
            files,
            cloud,
            now: Timestamp::now(),
            opens_at_start: preferences.onboarding.home,
        };
        let escaped = !dialog_open && ui.input(|input| input.key_pressed(egui::Key::Escape));
        let choices = home::show(ui.ctx(), area, &view);

        if escaped {
            home.close();
        }

        for choice in choices {
            home_chosen(choice, home, deferred_commands, actions);
        }
    }

    completion::forget_taken_click(ui.ctx());

    if viewport.selection().generation() != selection_before && !viewport.selection().is_empty() {
        panels.selected = None;
    }

    if viewport.take_tree_dismissal() {
        panels.choose_nothing();
    }

    panels.follow_view_selection(viewport.selection(), model);
    interface_size(&preferences.appearance, &mut commands, actions);
    window_frame::commands(ui.ctx(), chrome.state, &mut commands);

    if blocked {
        window_frame::over_dialogs(ui.ctx(), chrome, &commands, actions);
    }

    let open_palette = commands.available(Command::Palette);
    let open_shortcuts = commands.available(Command::KeyboardShortcuts);

    if commands.available(Command::Welcome) {
        actions.push(Action::Preferences(PreferencesCommand::ShowWelcome));
    }

    if commands.available(Command::Home) {
        actions.push(Action::Preferences(PreferencesCommand::ShowHome));
    }

    let cloud_on = if cloud.is_enabled() {
        Ok(())
    } else {
        Err(Refusal::Off)
    };

    if commands.invoke(Command::Cloud, &cloud_on) {
        actions.push(Action::Preferences(PreferencesCommand::ShowCloud(None)));
    }

    if commands.invoke(Command::CloudSend, &cloud.can_send_anywhere()) {
        actions.push(Action::Preferences(PreferencesCommand::ShowCloudToSend));
    }

    let openable = cloud
        .can_open_in_fusion()
        .map_err(|refusal| refusal.to_string())
        .and_then(|()| {
            files
                .cloud_send_availability(model)
                .map_err(|refusal| refusal.to_string())
        });

    if commands.invoke(Command::CloudOpenInFusion, &openable) {
        actions.push(Action::Cloud(CloudCommand::OpenInFusion));
    }

    for (sign_in, sign_out, service) in [
        (Command::CloudSignIn, Command::CloudSignOut, Service::Fusion),
        (
            Command::OnshapeSignIn,
            Command::OnshapeSignOut,
            Service::Onshape,
        ),
    ] {
        if commands.invoke(sign_in, &cloud.can_sign_in(service)) {
            actions.push(Action::Cloud(CloudCommand::SignIn(service)));
        }

        if commands.invoke(sign_out, &cloud.is_signed_in(service)) {
            actions.push(Action::Cloud(CloudCommand::SignOut(service)));
        }
    }

    if commands.invoke(Command::CloudRefresh, &cloud.any_signed_in()) {
        for service in Service::ALL {
            if cloud.is_signed_in(service).is_ok() {
                actions.push(Action::Cloud(CloudCommand::Refresh(service)));
            }
        }
    }

    if commands.available(Command::About) {
        actions.push(Action::Preferences(PreferencesCommand::ShowAbout));
    }

    if commands.available(Command::UndoHistory) {
        actions.push(Action::Preferences(PreferencesCommand::ShowUndoHistory));
    }

    let outside_sketch = match editing.active() {
        Some(_) => Err(scale_model::IN_SKETCH),
        None => Ok(()),
    };

    if commands.invoke(Command::ScaleModel, &outside_sketch) {
        actions.push(Action::Preferences(PreferencesCommand::ShowScaleModel));
    }

    if commands.available(Command::Configurations) {
        actions.push(Action::Preferences(PreferencesCommand::ShowConfigurations));
    }

    if commands.available(Command::Messages) {
        actions.push(Action::Preferences(PreferencesCommand::ShowMessages));
    }

    let defender = defender::due(
        defender::ON_WINDOWS,
        preferences.onboarding.defender_reminded,
        *defender_asked,
        files.saved_folder(),
    )
    .filter(|_| !modal_open && !files.is_blocking());
    let hint = {
        let situation = onboarding::Situation {
            model,
            editing,
            offers: commands.offers(),
        };
        onboarding::current(&preferences.onboarding, &situation)
            .filter(|_| !modal_open && !files.is_blocking() && defender.is_none())
            .zip(viewport.rect())
    };

    tip_commands(hint.map(|(hint, _)| hint), &mut commands, actions);

    if let Some(text) = commands.take_copied() {
        ui.ctx().copy_text(text.clone());
        *copied = Some(text);
    }

    if let Some(command) = commands.paste_asked() {
        ui.ctx()
            .send_viewport_cmd(egui::ViewportCommand::RequestPaste);
        ui.ctx().request_repaint();
        *awaiting_paste = Some(command);
    }

    let asked_to_repeat = commands.take(Command::RepeatLast);

    *dropped_commands = commands.triggered_after_their_handler();

    let ran = commands.ran().to_vec();
    let (mut offers, mut refused) = commands.finish();

    match repetition.settle(asked_to_repeat, &ran, &mut offers) {
        Some(Repeat::Again(command)) => deferred_commands.push(command),
        Some(Repeat::Refused(reason)) => refused.push((Command::RepeatLast, Declined::of(&reason))),
        None => {}
    }

    let menu_toggles = ToggleStates::of(viewport, section.open)
        .with_cosmetic_threads(model.threads_shown_cosmetic())
        .with_principal_when_needed(preferences.view_details.principal_when_needed)
        .with_panels(shown_panels);
    let entries = MenuEntries::new(&offers, menu_toggles, &preferences.keymap);

    deferred_commands.extend(viewport.show_menu(ui.ctx(), model, editing, entries, blocked));

    if let Some(feature) = viewport.take_row_to_choose() {
        panels.choose_only(feature);
    }

    for (command, reason) in refused {
        actions.push(queued::refused(command, &command.title(), &reason));
    }

    if open_shortcuts {
        actions.push(Action::Preferences(PreferencesCommand::ShowShortcuts));
    }

    let fusion_offer = cloud
        .is_enabled()
        .then(|| openable.as_ref().copied().map_err(String::as_str));

    files::show(
        ui,
        model,
        files,
        viewport.view_pixels(),
        fusion_offer,
        actions,
    );

    if files.is_picking() && ui.input(|input| input.key_pressed(egui::Key::Escape)) {
        actions.push(Action::File(FileCommand::CancelPick));
    }

    if !files.is_blocking() {
        let view = PreferencesView {
            tab: *preferences_tab,
            hardware,
            templates: files.templates(),
            switch_keys: shortcut_editor.is_none(),
            restored: restored.as_ref(),
            themes: files.themes(),
            search: preferences_search,
            slicer: files.found_slicer(),
            assistant: AssistantPrefsView { assistant },
        };

        if *preferences_open
            && let Some(command) = preferences::dialog(ui.ctx(), preferences, &view)
        {
            if command == PreferencesCommand::Hide {
                actions.extend(
                    preferences::pending_changes(ui.ctx(), preferences)
                        .into_iter()
                        .map(Action::Preferences),
                );
            }

            actions.push(Action::Preferences(command));
        }

        if let Some(editor) = shortcut_editor
            && let Some(command) = shortcut_editor::dialog(
                ui.ctx(),
                editor,
                &preferences.keymap,
                restored.as_ref().is_some_and(Restored::is_shortcuts),
            )
        {
            actions.push(Action::Preferences(command));
        }

        if shortcut_editor.is_some() && *preferences_open && guide::is_asked(ui.ctx()) {
            actions.extend(
                preferences::pending_changes(ui.ctx(), preferences)
                    .into_iter()
                    .map(Action::Preferences),
            );
            actions.push(Action::Preferences(PreferencesCommand::Hide));
        }

        if open_palette && !dialog_open {
            palette.open();
        }

        let toggles = ToggleStates::of(viewport, section.open)
            .with_cosmetic_threads(model.threads_shown_cosmetic())
            .with_principal_when_needed(preferences.view_details.principal_when_needed)
            .with_panels(shown_panels);

        palette.show(
            ui.ctx(),
            &offers,
            &preferences.keymap,
            palette::Source {
                document: model.document(),
                values: Some((model.parameters(), model.units())),
            },
            &toggles,
        );

        if let Some(reason) = palette.take_refusal() {
            actions.push(Action::Inform(Notice::warning(reason)));
        }

        if palette.recent() != preferences.palette_recent.as_slice() {
            actions.push(Action::Preferences(PreferencesCommand::RememberRecent(
                palette.recent().to_vec(),
            )));
        }

        if *welcome_open
            && let Some(choice) = onboarding::welcome(ui.ctx(), &preferences.keymap, files.recent())
        {
            welcome_chosen(choice, model, actions);
        }

        if *about_open && about::dialog(ui.ctx()) {
            actions.push(Action::Preferences(PreferencesCommand::CloseAbout));
        }

        if *undo_history_open && let Some(jump) = undo_history::dialog(ui.ctx(), model) {
            match jump {
                undo_history::Jump::Close => {
                    actions.push(Action::Preferences(PreferencesCommand::CloseUndoHistory));
                }

                undo_history::Jump::Undo(steps) => {
                    actions.extend(std::iter::repeat_n(Action::Undo, steps));
                }

                undo_history::Jump::Redo(steps) => {
                    actions.extend(std::iter::repeat_n(Action::Redo, steps));
                }
            }
        }

        if let Some(draft) = model_properties
            && let Some(outcome) = model_properties::dialog(ui.ctx(), model.document(), draft)
        {
            if let model_properties::Outcome::Save(transaction) = outcome {
                actions.push(Action::Apply(transaction));
            }

            actions.push(Action::Preferences(
                PreferencesCommand::CloseModelProperties,
            ));
        }

        if let Some(draft) = scale_model
            && let Some(outcome) = scale_model::dialog(ui.ctx(), model, draft)
        {
            if let scale_model::Outcome::Scale(transaction, summary) = outcome {
                actions.push(Action::Apply(transaction));
                actions.push(Action::Inform(Notice::info(summary)));
            }

            actions.push(Action::Preferences(PreferencesCommand::CloseScaleModel));
        }

        if let Some(draft) = saved_views
            && let Some(outcome) =
                saved_views::dialog(ui.ctx(), model.document(), &preferences.keymap, draft)
        {
            match outcome {
                saved_views::Outcome::Close => {
                    actions.push(Action::Preferences(PreferencesCommand::CloseSavedViews));
                }

                saved_views::Outcome::Apply(transaction) => {
                    actions.push(Action::Apply(transaction))
                }

                saved_views::Outcome::Show(index) => {
                    actions.push(Action::Preferences(PreferencesCommand::GoToView(index)));
                }
            }
        }

        if let Some(draft) = selection_sets
            && let Some(outcome) =
                selection_sets::dialog(ui.ctx(), model, viewport.selection(), draft)
        {
            match outcome {
                selection_sets::Outcome::Close => {
                    actions.push(Action::Preferences(PreferencesCommand::CloseSelectionSets));
                }

                selection_sets::Outcome::Apply(transaction) => {
                    actions.push(Action::Apply(transaction))
                }

                selection_sets::Outcome::Select(index) => {
                    actions.push(Action::Preferences(PreferencesCommand::SelectSet(index)));
                }
            }
        }

        if let Some(draft) = configurations {
            for outcome in configurations::dialog(ui.ctx(), model, draft) {
                match outcome {
                    configurations::Outcome::Close => {
                        actions.push(Action::Preferences(PreferencesCommand::CloseConfigurations));
                    }

                    configurations::Outcome::Apply(transaction) => {
                        actions.push(Action::Apply(transaction));
                    }

                    configurations::Outcome::File(command) => {
                        actions.push(Action::File(command));
                    }
                }
            }
        }

        if let Some(state) = cloud_dialog {
            let view = DialogView {
                cloud,
                preferences: &preferences.cloud,
                now: Timestamp::now(),
                sending: cloud_dialog::SendView {
                    name: files.cloud_send_name(model),
                    availability: files.cloud_send_availability(model),
                    preparing: files.preparing_cloud_send(),
                },
            };

            for outcome in cloud_dialog::dialog(ui.ctx(), &view, state) {
                match outcome {
                    cloud_dialog::Outcome::Close => {
                        actions.push(Action::Preferences(PreferencesCommand::CloseCloud));
                    }

                    cloud_dialog::Outcome::Cloud(command) => actions.push(Action::Cloud(command)),
                    cloud_dialog::Outcome::File(command) => actions.push(Action::File(command)),

                    cloud_dialog::Outcome::Change(change) => {
                        actions.push(Action::Preferences(PreferencesCommand::Change(change)));
                    }

                    cloud_dialog::Outcome::Preferences => {
                        actions.push(Action::Preferences(PreferencesCommand::Show));
                    }
                }
            }
        }

        if *messages_open && messages::dialog(ui.ctx(), model) {
            actions.push(Action::Preferences(PreferencesCommand::CloseMessages));
        }

        if let Some(reminder) = defender.filter(|_| !palette_open) {
            let room = viewport.rect().unwrap_or_else(|| ui.ctx().content_rect());

            if let Some(choice) = defender::show(ui.ctx(), room, reminder) {
                *defender_asked = false;

                if choice == defender::Choice::ReadMore {
                    guide.open_at(guide::Page::WindowsDefender);
                }

                actions.push(Action::Preferences(PreferencesCommand::Change(
                    PreferenceChange::DefenderReminded,
                )));
            }
        }

        if let Some(change) = files
            .outside_change()
            .filter(|_| !modal_open && !palette_open)
        {
            let room = viewport.rect().unwrap_or_else(|| ui.ctx().content_rect());

            if let Some(choice) = files::on_disk::show(ui.ctx(), room, change) {
                actions.push(Action::File(FileCommand::OnDisk(choice)));
            }
        }

        feature_tree::delete_dialog(ui.ctx(), model.document(), panels, actions);
        parameter_table::note_dialog(ui.ctx(), model.document(), panels, actions);

        if let Some((hint, rect)) = hint.filter(|_| !palette_open)
            && let Some(choice) = onboarding::show_hint(
                ui.ctx(),
                rect,
                hint,
                &preferences.keymap,
                preferences.navigation.input_mode,
            )
        {
            let change = match choice {
                HintChoice::Dismiss(hint) => PreferenceChange::DismissHint(hint),
                HintChoice::HideAll => PreferenceChange::ShowHints(false),
            };

            actions.push(Action::Preferences(PreferencesCommand::Change(change)));
        }
    }

    let hovered = ui.ctx().input(|input| input.raw.hovered_files.clone());

    drop_target::show(
        ui.ctx(),
        viewport.rect().unwrap_or_else(|| ui.ctx().content_rect()),
        &hovered,
        drop_target::Situation {
            blocked: files.is_blocking(),
            importing: files.is_importing(),
            into_sketch: editing.active().is_some(),
        },
    );
    window_frame::frame(ui.ctx(), chrome);
    *last_offers = offers;
    *keyboard_was_taken = ui.ctx().egui_wants_keyboard_input();
}

fn gearing_open(editing: &SketchEditing) -> bool {
    editing
        .active()
        .is_some_and(|active| active.tool == Tool::Gear)
}

fn patterning_open(editing: &SketchEditing) -> bool {
    editing.active().is_some_and(|active| {
        matches!(
            active.tool,
            Tool::RectangularPattern | Tool::CircularPattern
        )
    })
}

fn texting_open(editing: &SketchEditing) -> bool {
    editing
        .active()
        .is_some_and(|active| active.tool == Tool::Text)
}

struct GuideBasis<'a> {
    panels: &'a PanelState,
    measure: &'a MeasureTool,
    interference: &'a InterferenceTool,
    drawings: &'a DrawingsTool,
    analysis: &'a AnalysisTool,
    comb: &'a CombTool,
    isocurves: &'a IsocurveTool,
    lighting: &'a LightingTool,
    section: &'a SectionTool,
    tidying: &'a Tidying,
    assistant_open: bool,
}

fn guide_commands(
    ctx: &egui::Context,
    model: &Model,
    editing: &SketchEditing,
    basis: &GuideBasis<'_>,
    guide: &mut Guide,
    commands: &mut CommandFrame<'_>,
) {
    if let Some(page) = guide::take_asked(ctx) {
        guide.open_at(page);
    }

    let document = model.document();
    let side_panels: Vec<SidePanel> = [
        (basis.tidying.feature().is_some(), SidePanel::Tidying),
        (
            basis.analysis.open,
            SidePanel::Analysis(basis.analysis.kind),
        ),
        (basis.comb.open, SidePanel::Comb),
        (basis.isocurves.open, SidePanel::Isocurves),
        (basis.lighting.open, SidePanel::Lighting),
        (basis.section.open, SidePanel::Section),
        (basis.interference.open, SidePanel::Interference),
        (basis.drawings.open, SidePanel::Drawings),
        (basis.measure.open, SidePanel::Measure),
        (basis.assistant_open, SidePanel::Assistant),
    ]
    .into_iter()
    .filter_map(|(open, panel)| open.then_some(panel))
    .collect();
    let kind_of = |id| document.feature(id).map(|feature| &feature.kind);

    let situation = guide::Situation {
        tool: editing.active().map(|active| active.tool),
        choosing_plane: editing.is_choosing_plane(),
        choosing_bodies: editing.combining().is_some(),
        choosing_mirrored: editing.is_choosing_mirrored(),
        awaited_face: editing.awaited_face(),
        open_feature: editing.solid().and_then(kind_of),
        panels: &side_panels,
        tree_row: basis.panels.selected.and_then(kind_of),
    };
    let page = guide::context(&situation).map(guide::Context::page);
    let detail = page.map(|page| format!("Opens “{}”", page.title()));

    if commands.invoke_detailed(Command::Guide, detail, &Ok::<(), String>(())) {
        guide.toggle_at(page);
    }
}

fn home_chosen(
    choice: home::Choice,
    home: &mut Home,
    deferred_commands: &mut Vec<Command>,
    actions: &mut Vec<Action>,
) {
    use home::Choice;

    let leaves = !matches!(
        choice,
        Choice::ClearRecent
            | Choice::ForgetRecent(_)
            | Choice::LoadRecentPicture(_)
            | Choice::Cloud(_)
            | Choice::ManageCloud(_)
            | Choice::Preferences
            | Choice::TurnOffCloud
            | Choice::ShowAtStart
    );

    match choice {
        Choice::Close => {}
        Choice::Start(command) => deferred_commands.push(command),
        Choice::Open => actions.push(Action::File(FileCommand::Open)),
        Choice::OpenRecent(path) => actions.push(Action::File(FileCommand::OpenPath(path))),

        Choice::LoadRecentPicture(path) => {
            actions.push(Action::File(FileCommand::LoadRecentPicture(path)));
        }

        Choice::ClearRecent => actions.push(Action::File(FileCommand::ClearRecent)),
        Choice::ForgetRecent(path) => actions.push(Action::File(FileCommand::ForgetRecent(path))),
        Choice::Sample(sample) => actions.push(Action::File(FileCommand::OpenSample(sample))),
        Choice::Cloud(command) => actions.push(Action::Cloud(command)),

        Choice::ManageCloud(project) => {
            actions.push(Action::Preferences(PreferencesCommand::ShowCloud(project)));
        }

        Choice::Preferences => actions.push(Action::Preferences(PreferencesCommand::Show)),

        Choice::TurnOffCloud => {
            actions.push(Action::Preferences(PreferencesCommand::Change(
                PreferenceChange::CloudEnabled(false),
            )));
            actions.push(Action::Inform(Notice::info(
                "Cloud features are off. Preferences › General › Cloud turns them back on.",
            )));
        }

        Choice::HideAtStart => {
            actions.push(Action::Preferences(PreferencesCommand::Change(
                PreferenceChange::ShowHome(false),
            )));
            actions.push(Action::Inform(Notice::info(
                "Home no longer opens when caditor starts. File › Home brings it back.",
            )));
        }

        Choice::ShowAtStart => {
            actions.push(Action::Preferences(PreferencesCommand::Change(
                PreferenceChange::ShowHome(true),
            )));
            actions.push(Action::Inform(Notice::info(
                "Home opens again when caditor starts.",
            )));
        }
    }

    if leaves {
        home.close();
    }
}

fn welcome_chosen(choice: WelcomeChoice, model: &Model, actions: &mut Vec<Action>) {
    if choice == WelcomeChoice::ClearRecent {
        actions.push(Action::File(FileCommand::ClearRecent));
        return;
    }

    actions.push(Action::Preferences(PreferencesCommand::CloseWelcome));
    match choice {
        WelcomeChoice::Close | WelcomeChoice::ClearRecent => {}
        WelcomeChoice::Empty if model.is_empty_and_untitled() => {}
        WelcomeChoice::Empty => actions.push(Action::File(FileCommand::NewEmpty)),

        WelcomeChoice::Sample(sample) => {
            actions.push(Action::File(FileCommand::OpenSample(sample)));
        }

        WelcomeChoice::Open => actions.push(Action::File(FileCommand::Open)),
        WelcomeChoice::OpenRecent(path) => actions.push(Action::File(FileCommand::OpenPath(path))),
    }
}

enum Applied {
    FontsPending,
    Changed,
    Unchanged,
}

const BUILT_IN: Resolved = Resolved {
    skins: Skins {
        dark: Skin {
            tokens: appearance::DARK,
            dark: true,
            high_contrast: false,
            canvas: Canvas::Dark,
            grid: None,
        },
        light: Skin {
            tokens: appearance::LIGHT,
            dark: false,
            high_contrast: false,
            canvas: Canvas::Light,
            grid: None,
        },
    },
    preference: egui::ThemePreference::System,
};

fn apply_appearance(
    ctx: &egui::Context,
    workspace: &mut Workspace,
    themes: &UserThemes,
    actions: &mut Vec<Action>,
) -> Applied {
    let scripts_arrived = workspace.fallback_fonts.arrived();

    if !fonts::installed(ctx) {
        ctx.options_mut(|options| {
            options.zoom_with_keyboard = false;
            options.quit_shortcuts.clear();
        });
        ctx.set_fonts(fonts::definitions_with(workspace.fallback_fonts.found()));
        ctx.request_repaint();
        return Applied::FontsPending;
    }

    if scripts_arrived {
        ctx.set_fonts(fonts::definitions_with(workspace.fallback_fonts.found()));
        ctx.request_repaint();
    }

    let transitions = workspace.preferences.navigation.transitions;

    if workspace.preferences.appearance.follows_system_contrast
        || transitions == Transitions::System
    {
        system_settings::watch();
    }

    let in_effect = workspace
        .preferences
        .appearance
        .in_effect(system_settings::more_contrast());
    let wanted = (in_effect.clone(), themes.generation());
    let changed = workspace.applied_appearance.as_ref() != Some(&wanted);

    if changed {
        let resolved = match wanted.0.look(themes) {
            Ok(look) => {
                let system = wanted.0.theme == Theme::System;

                workspace.usable_look = Some((look, system));
                wanted.0.resolve_look(&look, system)
            }

            Err(unusable) => {
                let noticed = (wanted.0.theme.clone(), themes.generation());

                if workspace.theme_noticed.as_ref() != Some(&noticed)
                    && let Some(words) = unusable.words(&themes.name_of(&wanted.0.theme))
                {
                    actions.push(Action::Inform(Notice::warning(words)));
                    workspace.theme_noticed = Some(noticed);
                }
                match workspace.usable_look {
                    Some((look, system)) => wanted.0.resolve_look(&look, system),
                    None => Appearance {
                        theme: Theme::default(),
                        ..wanted.0.clone()
                    }
                    .resolve(themes)
                    .unwrap_or(BUILT_IN),
                }
            }
        };

        for (theme, skin) in [
            (egui::Theme::Dark, &resolved.skins.dark),
            (egui::Theme::Light, &resolved.skins.light),
        ] {
            ctx.set_style_of(theme, appearance::style(skin));
        }

        appearance::publish(ctx, resolved.skins);
        ctx.set_theme(resolved.preference);
        ctx.set_zoom_factor(wanted.0.scale);
        workspace.applied_appearance = Some(wanted);
    }

    let delay = workspace.preferences.tooltip_delay;
    let delayed = changed || workspace.applied_tooltip_delay != Some(delay);

    if delayed {
        ctx.all_styles_mut(|style| style.interaction.tooltip_delay = delay.seconds());
        workspace.applied_tooltip_delay = Some(delay);
    }

    let animation_time = appearance::ANIMATION_SECONDS
        * workspace
            .preferences
            .navigation
            .transitions
            .scale(system_settings::reduces_motion()) as f32;
    let animated = changed || workspace.applied_animation_time != Some(animation_time);

    if animated {
        let scrolling = if animation_time > 0.0 {
            egui::style::ScrollAnimation::default()
        } else {
            egui::style::ScrollAnimation::none()
        };

        ctx.all_styles_mut(|style| {
            style.animation_time = animation_time;
            style.scroll_animation = scrolling;
        });
        workspace.applied_animation_time = Some(animation_time);
    }

    let skin = appearance::skin(ctx);

    canvas::set_canvas(ctx, skin.canvas);
    canvas::set_grid(ctx, skin.grid);
    body_appearance::set_body(ctx, in_effect.body_on(skin.canvas));
    if delayed || animated {
        Applied::Changed
    } else {
        Applied::Unchanged
    }
}

fn interface_size(
    current: &Appearance,
    commands: &mut CommandFrame<'_>,
    actions: &mut Vec<Action>,
) {
    let largest = format!("The interface is at its largest, {:.0}%", MAX_SCALE * 100.0);
    let smallest = format!(
        "The interface is at its smallest, {:.0}%",
        MIN_SCALE * 100.0
    );

    let steps = [
        (
            Command::LargerInterface,
            current.scale + SCALE_STEP,
            if current.scale < MAX_SCALE {
                Ok(())
            } else {
                Err(largest)
            },
        ),
        (
            Command::SmallerInterface,
            current.scale - SCALE_STEP,
            if current.scale > MIN_SCALE {
                Ok(())
            } else {
                Err(smallest)
            },
        ),
        (Command::NormalInterface, 1.0, Ok(())),
    ];

    for (command, scale, availability) in steps {
        if commands.invoke(command, &availability) {
            actions.push(Action::Preferences(PreferencesCommand::Change(
                PreferenceChange::Scale(scale),
            )));
        }
    }
}

fn leave_text_field(ctx: &egui::Context) {
    ctx.request_repaint();
    ctx.memory_mut(|memory| {
        if let Some(focused) = memory.focused() {
            memory.surrender_focus(focused);
        }
    });
}

fn route_dimension_focus(
    panels: &mut PanelState,
    editing: &SketchEditing,
    viewport: &mut ViewportState,
) {
    if let Some(feature) = editing.feature()
        && let Some(constraint) = panels.take_dimension_focus(feature)
    {
        viewport.edit_dimension(feature, constraint);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    Undone,
    Redone,
}

#[derive(Debug, Default)]
struct Stepped {
    steps: Option<(Way, usize, String)>,
}

impl Stepped {
    fn note(&mut self, way: Way, label: Option<String>) {
        let Some(label) = label else {
            return;
        };
        let count = match &self.steps {
            Some((before, count, _)) if *before == way => count + 1,
            _ => 1,
        };

        self.steps = Some((way, count, label));
    }

    fn forget(&mut self) {
        self.steps = None;
    }

    fn told(&self) -> Option<String> {
        let (way, count, label) = self.steps.as_ref()?;
        Some(match (way, count) {
            (Way::Undone, 1) => format!("Undid “{label}”."),
            (Way::Redone, 1) => format!("Redid “{label}”."),
            (Way::Undone, _) => format!("Undid {count} steps, back to before “{label}”."),
            (Way::Redone, _) => format!("Redid {count} steps, up to “{label}”."),
        })
    }
}

pub fn perform(
    actions: Vec<Action>,
    model: &mut Model,
    files: &mut Files,
    workspace: &mut Workspace,
) -> bool {
    let since = model.undo_mark();
    let notice_before = model.notice().cloned();
    let mut from_view = actions.len();
    let mut history_moved = false;
    let mut queue = VecDeque::from(actions);
    let mut stepped = Stepped::default();

    workspace.assistant.poll_model(model, &mut queue);

    if let Some(shipment) = files.take_cloud_shipment() {
        queue.push_back(Action::Cloud(CloudCommand::Send(shipment)));
    }

    while let Some(action) = queue.pop_front() {
        let built_on_the_view = from_view > 0;

        from_view = from_view.saturating_sub(1);
        match action {
            Action::Apply(_) if built_on_the_view && history_moved => {}
            Action::Cloud(command) => queue.extend(workspace.cloud.run(command)),

            Action::Assistant(command) => {
                let mut follow = Vec::new();

                workspace
                    .assistant
                    .perform(command, &workspace.preferences.assistant, &mut follow);
                queue.extend(follow);
            }

            Action::File(command) => files.perform(command, model),

            Action::Editing(EditingCommand::SetMode(mode))
                if let Some(reason) = workspace.viewport.refuses_mode(mode) =>
            {
                model.perform(Action::Inform(Notice::warning(reason)));
            }

            Action::Editing(command) => workspace.editing.perform_after(command, model, since),
            Action::Preferences(command) => workspace.preferences_command(command, model, files),
            Action::Filter(filter) => workspace.viewport.set_filter(filter),
            Action::SketchFilter(filter) => workspace.viewport.set_sketch_filter(filter),
            Action::SetLasso(on) => workspace.viewport.set_lasso(on),
            Action::SetPaint(on) => workspace.viewport.set_paint(on),
            Action::SetSelectThrough(on) => workspace.viewport.set_select_through(on),

            Action::Isolate(bodies) => {
                let target: BTreeSet<FeatureId> = bodies.into_iter().collect();
                if target.is_empty() {
                    workspace.viewport.exit_isolate();
                } else {
                    let message = isolated_notice(model.document(), &target);

                    workspace.viewport.isolate(target);
                    model.show_passing(Notice::info(message));
                }
            }

            Action::ExitIsolate => {
                if !workspace.viewport.isolated().is_empty() {
                    workspace.viewport.exit_isolate();
                    model.show_passing(Notice::info("Showing all bodies."));
                }
            }

            Action::Select(chosen) => workspace.viewport.select_exactly(chosen),
            Action::StopUploading => workspace.viewport.request_upload(UploadRequest::Stop),
            Action::ResumeUploading => workspace.viewport.request_upload(UploadRequest::Resume),

            Action::Apply(transaction) => {
                let changes = last_values::changes(model.document(), &transaction);

                model.perform(Action::Apply(transaction));

                let values = last_values::texts(model.document(), changes);

                if !values.is_empty() {
                    workspace.preferences_command(
                        PreferencesCommand::RememberLast(values),
                        model,
                        files,
                    );
                }
            }

            Action::Undo => {
                let label = model.undo_label().map(str::to_owned);
                let before = model.revision();

                model.perform(Action::Undo);
                history_moved |= model.revision() != before;
                stepped.note(Way::Undone, label.filter(|_| model.revision() != before));
            }

            Action::UndoStep(back) => {
                let label = model.undo_label().map(str::to_owned);
                let before = model.revision();

                model.perform(Action::UndoStep(back));
                history_moved |= model.revision() != before;
                stepped.note(Way::Undone, label.filter(|_| model.revision() != before));
            }

            Action::Redo => {
                let label = model.redo_label().map(str::to_owned);
                let before = model.revision();

                model.perform(Action::Redo);
                history_moved |= model.revision() != before;
                stepped.note(Way::Redone, label.filter(|_| model.revision() != before));
            }

            other => {
                stepped.forget();
                model.perform(other);
            }
        }
    }

    if let Some(told) = stepped.told() {
        model.show_passing(Notice::info(told));
    }

    if let Some(path) = files.take_backdrop_chosen() {
        workspace.backdrop.reload();
        workspace.preferences_command(
            PreferencesCommand::Change(PreferenceChange::Backdrop(Some(path))),
            model,
            files,
        );
    }

    if let Some(placement) = files.take_placement_to_remember() {
        workspace.preferences_command(PreferencesCommand::RememberImport(placement), model, files);
    }

    if let Some(exports) = files.take_exports_to_remember() {
        workspace.preferences_command(PreferencesCommand::RememberExports(exports), model, files);
    }

    let rerun = run_due(model, workspace);

    enter_measured_dimension(model, workspace);
    workspace.editing.sync(model);
    workspace
        .editing
        .announce_switch(model, notice_before.as_ref());
    settle_principal_view(model, workspace);
    rerun
}

fn isolated_label(document: &Document, isolated: &BTreeSet<FeatureId>) -> Option<String> {
    let mut bodies = isolated.iter().copied();

    let first = bodies.next()?;
    if bodies.next().is_none() {
        let name = document
            .body_label(first)
            .unwrap_or_else(|| "body".to_owned());
        Some(format!("Isolated: {name} · Show all"))
    } else {
        Some(format!("Isolated: {} bodies · Show all", isolated.len()))
    }
}

fn isolated_notice(document: &Document, isolated: &BTreeSet<FeatureId>) -> String {
    let mut bodies = isolated.iter().copied();

    let Some(first) = bodies.next() else {
        return "Showing all bodies.".to_owned();
    };
    if bodies.next().is_none() {
        match document.body_label(first) {
            Some(name) => format!("Isolated {name} for this session."),
            None => "Isolated the selected body for this session.".to_owned(),
        }
    } else {
        format!("Isolated {} bodies for this session.", isolated.len())
    }
}

fn settle_principal_view(model: &mut Model, workspace: &Workspace) {
    let needs = Needs {
        editing: &workspace.editing,
        measuring: workspace.measure.open,
        listing: workspace.principal_listed,
    };
    let previewed = visibility::previewed_principal(
        workspace.viewport.selection(),
        workspace.viewport.hovered_in_tree(),
    );

    model.set_principal_view(visibility::principal_view(
        model.document(),
        workspace.preferences.view_details.principal_when_needed,
        &needs,
        previewed,
    ));
}

fn enter_measured_dimension(model: &mut Model, workspace: &mut Workspace) {
    let Some(EnteredDimension {
        feature,
        constraint,
        entry,
    }) = model.take_entered_dimension()
    else {
        return;
    };

    match entry {
        ValueEntry::Canvas => workspace.viewport.edit_dimension(feature, constraint),
        ValueEntry::Panel => workspace.panels.request_focus(Focus::Dimension {
            feature,
            constraint,
        }),
    }
}

fn run_due(model: &mut Model, workspace: &mut Workspace) -> bool {
    let Some(rerun) = model.take_due() else {
        return false;
    };

    match rerun {
        Rerun::Command(command) => workspace.deferred_commands.push(command),
        Rerun::Editing(command) => workspace.editing.perform(command, model),
        Rerun::Typed { field, entered } => workspace.viewport.resubmit_typed(field, entered),
        Rerun::Trial(trial) => model.perform(Action::Trial(*trial)),
        Rerun::Dimension(measuring) => model.measure_settled_dimension(measuring),

        Rerun::OwnThickness { feature, pickable } => {
            let picking = workspace.editing.picking();

            if picking.is_some_and(|picking| {
                picking.feature == feature && picking.slot == Slot::ShellOwnThickness
            }) {
                for action in shell_tools::own_thickness_click(model, feature, pickable) {
                    model.perform(action);
                }
            }
        }

        Rerun::OwnAngle { feature, pickable } => {
            let picking = workspace.editing.picking();

            if picking.is_some_and(|picking| {
                picking.feature == feature && picking.slot == Slot::DraftOwnAngle
            }) {
                for action in draft_tools::own_angle_click(model, feature, pickable) {
                    model.perform(action);
                }
            }
        }
    }
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AfterFailedFrame {
    ResetInterface,
    SuppressFeatures,
    GiveUp,
    ResetAgain,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FrameBegun {
    Going,
    GiveUp,
}

#[derive(Debug, Default)]
pub(crate) struct FrameFailures {
    in_a_row: u32,
    counted_this_frame: bool,
    drawing: bool,
    failed_between_frames: bool,
    errors_in_a_row: u32,
}

impl FrameFailures {
    pub(crate) fn frame_started(&mut self) {
        self.counted_this_frame = false;
        self.drawing = true;
    }

    pub(crate) fn drawn(&mut self) {
        self.drawing = false;

        if !std::mem::take(&mut self.failed_between_frames) {
            self.in_a_row = 0;
        }
    }

    pub(crate) fn began(&mut self, started: &Result<FrameStart, RenderError>) -> FrameBegun {
        match started {
            Ok(FrameStart::Ready(_)) => {
                self.shown();
                FrameBegun::Going
            }

            Ok(FrameStart::Hidden | FrameStart::Skipped) => FrameBegun::Going,

            Err(_) => {
                self.errors_in_a_row = self.errors_in_a_row.saturating_add(1);
                if self.errors_in_a_row >= GIVE_UP_AFTER_FRAME_ERRORS {
                    FrameBegun::GiveUp
                } else {
                    FrameBegun::Going
                }
            }
        }
    }

    fn shown(&mut self) {
        self.errors_in_a_row = 0;
    }

    fn failed(&mut self) -> AfterFailedFrame {
        if !std::mem::take(&mut self.drawing) {
            self.failed_between_frames = true;
        }

        if self.counted_this_frame {
            return AfterFailedFrame::ResetAgain;
        }

        self.counted_this_frame = true;
        self.in_a_row = self.in_a_row.saturating_add(1);
        match self.in_a_row {
            2 => AfterFailedFrame::SuppressFeatures,
            count if count >= GIVE_UP_AFTER_FAILED_FRAMES => AfterFailedFrame::GiveUp,
            _ => AfterFailedFrame::ResetInterface,
        }
    }
}

pub(crate) fn after_failed_frame(
    workspace: &mut Workspace,
    model: &mut Model,
    files: &mut Files,
) -> AfterFailedFrame {
    let step = workspace.frame_failures.failed();

    workspace.after_failed_frame();
    model.abandon_held_drag();
    files.after_failed_frame(model);

    match step {
        AfterFailedFrame::SuppressFeatures if model.suppress_every_feature() => {
            model.set_notice(Notice::failure(FEATURES_SUPPRESSED));
        }

        AfterFailedFrame::ResetInterface | AfterFailedFrame::SuppressFeatures => {
            model.set_notice(Notice::failure(FRAME_FAILED));
        }

        AfterFailedFrame::GiveUp | AfterFailedFrame::ResetAgain => {}
    }
    step
}

pub(crate) fn gave_up(model: &Model) -> anyhow::Error {
    match model.unprotected() {
        None => anyhow!(
            "caditor could not draw its window; unsaved changes are kept and offered when it \
             starts again"
        ),
        Some(failure) => anyhow!(
            "caditor could not draw its window; unsaved changes were not protected against a \
             crash ({failure}), so changes since the last save may be lost"
        ),
    }
}

pub struct App {
    model: Model,
    files: Files,
    preferences: Preferences,
    session: Option<Session>,
    fatal_error: Option<anyhow::Error>,
    proxy: EventLoopProxy<AppEvent>,
    startup_check: StartupCheck,
    opened_a_file: bool,
}

impl App {
    pub fn new(
        mut model: Model,
        mut files: Files,
        preferences: Preferences,
        open: Option<PathBuf>,
        proxy: EventLoopProxy<AppEvent>,
    ) -> Self {
        apply_preferences(&mut model, &preferences);
        files.settings_loaded(preferences.settings());

        let opened_a_file = open.is_some();

        files.start(open, &mut model);
        Self {
            model,
            files,
            preferences,
            session: None,
            fatal_error: None,
            proxy,
            startup_check: StartupCheck::from_environment(),
            opened_a_file,
        }
    }

    pub fn finish(mut self) -> Result<()> {
        if !self.files.wait_for_jobs(SETTINGS_FLUSH) {
            log::warn!("quitting before the preferences were saved");
        }
        self.fatal_error.map_or(Ok(()), Err)
    }
}

impl ApplicationHandler<AppEvent> for App {
    fn new_events(&mut self, _event_loop: &ActiveEventLoop, cause: StartCause) {
        if let (StartCause::ResumeTimeReached { .. }, Some(session)) = (cause, &self.session) {
            session.window.request_redraw();
        }
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.session.is_some() {
            return;
        }

        let preferences = self.preferences.clone();
        let title = window_title(&self.model);
        match Session::open(event_loop, &title, preferences, self.proxy.clone()) {
            Ok(mut session) => {
                session.workspace.cloud = Cloud::new(
                    &self.preferences.cloud,
                    CloudServices::on_this_system(
                        waker_factory(self.proxy.clone()),
                        caditor_file::state_dir(),
                    ),
                );
                session.workspace.assistant.set_services(
                    AssistantServices::live(
                        caditor_file::state_dir(),
                        waker_factory(self.proxy.clone()),
                    ),
                    &self.preferences.assistant,
                );

                let wanted = self.preferences.onboarding.home
                    && self.preferences.startup == Startup::EmptyModel
                    && !self.opened_a_file;

                if wanted {
                    session.workspace.home.request();
                }

                self.session = Some(session);
            }

            Err(error) => {
                self.fatal_error = Some(error);
                event_loop.exit();
            }
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: AppEvent) {
        self.contained(event_loop, |app| app.handle_user_event(event));
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window: WindowId,
        event: WindowEvent,
    ) {
        self.contained(event_loop, |app| app.handle_window_event(event_loop, event));
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let drops = self
            .session
            .as_mut()
            .map(|session| session.file_drops.events())
            .unwrap_or_default();

        for event in drops {
            self.contained(event_loop, |app| app.handle_window_event(event_loop, event));
        }

        self.contained(event_loop, |app| {
            if let Some(session) = &mut app.session {
                session.tend(Instant::now());
            }
        });

        let flow = self
            .session
            .as_ref()
            .and_then(|session| {
                [
                    session.next_repaint,
                    session.layout_deadline(),
                    session.pick_fallback_at,
                ]
                .into_iter()
                .flatten()
                .min()
            })
            .map_or(ControlFlow::Wait, ControlFlow::WaitUntil);

        event_loop.set_control_flow(flow);
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        let session = self.session.take();
        let files = &mut self.files;
        let closed = panic::catch_unwind(AssertUnwindSafe(move || {
            if let Some(mut session) = session {
                session.workspace.assistant.shutdown();
                session.remember_layout(files, Instant::now());
                session.store_layout(files);
            }
        }));

        if closed.is_err() {
            log::error!("closing the window failed; its layout may not be remembered");
        }
    }
}

impl App {
    fn contained(&mut self, event_loop: &ActiveEventLoop, handle: impl FnOnce(&mut Self)) {
        if panic::catch_unwind(AssertUnwindSafe(|| handle(self))).is_ok() {
            return;
        }

        let Some(session) = self.session.as_mut() else {
            return;
        };
        let step = session.recover(&mut self.model, &mut self.files);

        if step == AfterFailedFrame::GiveUp {
            self.fatal_error = Some(gave_up(&self.model));
            event_loop.exit();
        }
    }

    fn handle_user_event(&mut self, event: AppEvent) {
        match event {
            AppEvent::Wake => {
                if let Some(session) = &mut self.session {
                    session.request_redraw();
                }
            }

            AppEvent::Accessibility(event) => {
                if let Some(session) = &mut self.session
                    && event.window_id == session.window.id()
                {
                    session.overlay.on_accessibility_event(event.window_event);
                    session.request_redraw();
                }
            }
        }
    }

    fn handle_window_event(&mut self, event_loop: &ActiveEventLoop, event: WindowEvent) {
        let Some(session) = self.session.as_mut() else {
            return;
        };

        if session.overlay.on_window_event(&session.window, &event) {
            session.request_redraw();
        }

        if shows_the_window(&event) {
            session.hidden_until = None;
            session.request_redraw();
        }

        match event {
            WindowEvent::Occluded(true) => {
                session.hidden_until = Instant::now().checked_add(HIDDEN_PROBE);
            }

            WindowEvent::CloseRequested => {
                self.files.perform(FileCommand::Quit, &mut self.model);
                session.request_redraw();
            }

            WindowEvent::Resized(size) => {
                session.renderer.resize(surface_size(size));
                session.note_placement();
                session.note_display();
                session.request_redraw();
            }

            WindowEvent::Moved(_) => {
                session.note_placement();
                session.note_display();
            }

            WindowEvent::ScaleFactorChanged { .. } => session.note_display(),

            WindowEvent::RedrawRequested => {
                session.workspace.frame_failures.frame_started();

                let begun = session.redraw(&mut self.model, &mut self.files);

                session.workspace.frame_failures.drawn();

                if begun == FrameBegun::GiveUp {
                    log::error!("the window failed to start a frame time after time; giving up");
                    self.fatal_error = Some(gave_up(&self.model));
                    event_loop.exit();
                    return;
                }

                self.startup_check
                    .after_frame(&mut self.model, &mut self.files);
            }

            WindowEvent::DroppedFile(path) => {
                session.dropped.push(path);
                session.request_redraw();
            }

            _ => {}
        }

        if let Some(session) = self.session.as_mut() {
            session.remember_layout(&mut self.files, Instant::now());
        }

        if self.files.should_quit() {
            event_loop.exit();
        }
    }
}

fn window_attributes(
    title: &str,
    placement: WindowPlacement,
    title_bar: TitleBar,
) -> WindowAttributes {
    let mut attributes = Window::default_attributes()
        .with_title(title)
        .with_visible(false)
        .with_decorations(title_bar.decorated())
        .with_min_inner_size(dpi::LogicalSize::new(MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT))
        .with_maximized(placement.maximized);

    if let Some(size) = placement.size {
        attributes = attributes.with_inner_size(dpi::LogicalSize::new(size.width, size.height));
    }

    if let Some(position) = placement.position {
        attributes = attributes.with_position(PhysicalPosition::new(position.x, position.y));
    }

    match logo::window_icon() {
        Ok(icon) => attributes = attributes.with_window_icon(Some(icon)),
        Err(error) => log::warn!("opening the window without its icon: {error}"),
    }
    named_for_the_platform(attributes)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn named_for_the_platform(attributes: WindowAttributes) -> WindowAttributes {
    use winit::platform::{wayland::WindowAttributesExtWayland, x11::WindowAttributesExtX11};

    let attributes =
        WindowAttributesExtWayland::with_name(attributes, about::APP_ID, about::APP_ID);
    WindowAttributesExtX11::with_name(attributes, about::APP_ID, about::APP_ID)
}

#[cfg(windows)]
fn named_for_the_platform(attributes: WindowAttributes) -> WindowAttributes {
    use winit::platform::windows::WindowAttributesExtWindows;

    let attributes = attributes
        .with_class_name(about::APP_ID)
        .with_undecorated_shadow(true);
    match logo::taskbar_icon() {
        Ok(icon) => attributes.with_taskbar_icon(Some(icon)),

        Err(error) => {
            log::warn!("opening the window without its taskbar icon: {error}");
            attributes
        }
    }
}

#[cfg(windows)]
fn own_the_window(window: &Arc<Window>) {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    match window.window_handle().map(|handle| handle.as_raw()) {
        Ok(RawWindowHandle::Win32(handle)) => {
            crate::portal::own_dialogs(window);
            caditor_file::crash::flush_when_the_session_ends(handle.hwnd);
            offer_snap_layouts(handle.hwnd, Arc::clone(window));
        }

        _ => log::warn!(
            "the window has no Win32 handle, so file dialogs and signing out are not tied to it"
        ),
    }
}

#[cfg(windows)]
fn offer_snap_layouts(hwnd: std::num::NonZeroIsize, window: Arc<Window>) {
    use caditor_windows::ButtonState;

    let follow = move |state: ButtonState| {
        let pointer = match state {
            ButtonState::Idle => window_frame::NonClientPointer::Away,
            ButtonState::Hovered => window_frame::NonClientPointer::Over,
            ButtonState::Pressed => window_frame::NonClientPointer::Down,
        };

        window_frame::set_non_client_pointer(pointer);
        window.request_redraw();
    };

    if let Err(error) = caditor_windows::on_maximize_button(hwnd, follow) {
        log::warn!("the maximize button does not offer Snap Layouts: {error}");
    }
}

#[cfg(unix)]
fn own_the_window(window: &Arc<Window>) {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let parent = match window.window_handle().map(|handle| handle.as_raw()) {
        Ok(RawWindowHandle::Xlib(handle)) => crate::portal::ParentWindow::X11(handle.window),

        Ok(RawWindowHandle::Xcb(handle)) => {
            crate::portal::ParentWindow::X11(u64::from(handle.window.get()))
        }

        _ => {
            log::debug!("file dialogs are not tied to the window, which is not an X11 window");
            return;
        }
    };

    crate::portal::own_dialogs(parent);
}

fn monitor_areas(event_loop: &ActiveEventLoop) -> Vec<MonitorArea> {
    event_loop
        .available_monitors()
        .map(|monitor| {
            let position = monitor.position();
            let size = monitor.size();
            MonitorArea {
                x: position.x,
                y: position.y,
                width: size.width,
                height: size.height,
                scale: monitor.scale_factor(),
            }
        })
        .collect()
}

fn refresh_rate(window: &Window) -> Option<f64> {
    window
        .current_monitor()
        .and_then(|monitor| monitor.refresh_rate_millihertz())
        .map(|millihertz| f64::from(millihertz) / 1000.0)
}

fn redraw_wake(proxy: EventLoopProxy<AppEvent>) -> Wake {
    let waker = Mutex::new(waker_factory(proxy)());
    Arc::new(move || (waker.lock())())
}

type Layout = (WindowPlacement, PanelLayout);

struct Session {
    window: Arc<Window>,
    renderer: Renderer,
    overlay: Overlay,
    workspace: Workspace,
    last_redraw: Option<Instant>,
    next_repaint: Option<Instant>,
    pacer: FramePacer,
    dropped: Vec<PathBuf>,
    file_drops: FileDrops,
    window_export: WindowExport,
    hidden_until: Option<Instant>,
    failed_frames: u32,
    title: String,
    layout_seen: Layout,
    layout_stored: Layout,
    layout_changed_at: Option<Instant>,
    pick_fallback_at: Option<Instant>,
    #[cfg(windows)]
    maximize_button: Option<caditor_windows::ButtonRect>,
}

impl Session {
    fn open(
        event_loop: &ActiveEventLoop,
        title: &str,
        preferences: Preferences,
        proxy: EventLoopProxy<AppEvent>,
    ) -> Result<Self> {
        let fallback_fonts = FallbackFonts::search(waker_factory(proxy.clone())());

        system_settings::wake_with(waker_factory(proxy.clone())());

        let placement = preferences.window.fitted(&monitor_areas(event_loop));
        let window = Arc::new(
            event_loop
                .create_window(window_attributes(title, placement, preferences.title_bar))
                .context("could not open the main window")?,
        );
        let renderer = pollster::block_on(Renderer::new(
            Arc::clone(&window) as Arc<dyn WindowTarget>,
            surface_size(window.inner_size()),
            redraw_wake(proxy.clone()),
            preferences.graphics.render(),
        ))
        .context("could not start the renderer")?;
        let layout = (preferences.window, preferences.panels);

        let mut overlay = Overlay::new(&window, &renderer);
        let file_drops = FileDrops::attach(&window, waker_factory(proxy.clone())());

        overlay.enable_accessibility(event_loop, &window, proxy);
        own_the_window(&window);

        let window_export = WindowExport::attach(&window);

        window.set_visible(true);

        let mut workspace = Workspace::with_preferences(preferences);

        workspace.fallback_fonts = fallback_fonts;
        workspace.hardware = Hardware {
            adapter: Some(renderer.graphics_info().clone()),
            refresh_rate: refresh_rate(&window),
        };
        Ok(Self {
            window,
            renderer,
            overlay,
            workspace,
            last_redraw: None,
            next_repaint: None,
            pacer: FramePacer::default(),
            dropped: Vec::new(),
            file_drops,
            window_export,
            hidden_until: None,
            failed_frames: 0,
            title: title.to_owned(),
            layout_seen: layout,
            layout_stored: layout,
            layout_changed_at: None,
            pick_fallback_at: None,
            #[cfg(windows)]
            maximize_button: None,
        })
    }

    fn note_display(&mut self) {
        self.workspace.hardware.refresh_rate = refresh_rate(&self.window);
    }

    fn recover(&mut self, model: &mut Model, files: &mut Files) -> AfterFailedFrame {
        log::error!("a frame failed; resetting the interface");
        self.renew_overlay();

        let step = after_failed_frame(&mut self.workspace, model, files);
        let now = Instant::now();

        match step {
            AfterFailedFrame::ResetAgain => {
                if let Some(at) = now.checked_add(retry_delay(self.failed_frames)) {
                    self.schedule_redraw(at);
                }
            }

            AfterFailedFrame::ResetInterface
            | AfterFailedFrame::SuppressFeatures
            | AfterFailedFrame::GiveUp => {
                self.next_repaint = now.checked_add(self.retry_delay());
            }
        }
        step
    }

    fn renew_overlay(&mut self) {
        let renewed = panic::catch_unwind(AssertUnwindSafe(|| {
            Overlay::new(&self.window, &self.renderer)
        }));
        match renewed {
            Ok(overlay) => self.overlay.hand_over_to(overlay),
            Err(_) => log::error!("the interface could not be started afresh; keeping the old one"),
        }
    }

    fn tend(&mut self, now: Instant) {
        self.window_export.poll();
        self.check_pick_fallback(now);
        self.redraw_when_due(now);
    }

    fn note_adapter(&mut self) {
        let info = self.renderer.graphics_info();

        if self.workspace.hardware.adapter.as_ref() != Some(info) {
            self.workspace.hardware.adapter = Some(info.clone());
        }
    }

    fn frame_interval(&self) -> Option<Duration> {
        self.workspace
            .preferences
            .graphics
            .frame_interval(&self.workspace.hardware)
    }

    #[cfg(windows)]
    fn follow_maximize_button(&mut self) {
        let [left, top, right, bottom] = self.overlay.maximize_button_bounds().unwrap_or_default();

        let wanted = (left < right && top < bottom)
            .then(|| caditor_windows::ButtonRect::new(left, top, right, bottom));

        if wanted != self.maximize_button {
            caditor_windows::set_maximize_button(wanted);
            self.maximize_button = wanted;
        }
    }

    fn request_redraw(&mut self) {
        let now = Instant::now();
        match self.pacer.next_frame_at(now, self.frame_interval()) {
            Some(at) => self.schedule_redraw(at),
            None => self.window.request_redraw(),
        }
    }

    fn schedule_redraw(&mut self, at: Instant) {
        self.next_repaint = Some(self.next_repaint.map_or(at, |scheduled| scheduled.min(at)));
    }

    fn check_pick_fallback(&mut self, now: Instant) {
        if self.pick_fallback_at.is_none_or(|at| at > now) {
            return;
        }
        if self.renderer.is_pick_answered() {
            self.pick_fallback_at = None;
            self.request_redraw();
        } else {
            self.pick_fallback_at = now.checked_add(PICK_FALLBACK);
        }
    }

    fn redraw_when_due(&mut self, now: Instant) {
        if self.next_repaint.is_some_and(|at| at <= now) {
            self.next_repaint = None;
            self.window.request_redraw();
        }
    }

    fn note_placement(&mut self) {
        let window = &self.window;
        let placement = &mut self.workspace.preferences.window;

        placement.maximized = window.is_maximized();

        if placement.maximized {
            return;
        }

        let size = window.inner_size().to_logical::<f64>(window.scale_factor());

        if let Some(size) = LogicalSize::clamped(size.width, size.height) {
            placement.size = Some(size);
        }

        if let Ok(position) = window.outer_position() {
            placement.position = Some(Position {
                x: position.x,
                y: position.y,
            });
        }
    }

    fn remember_layout(&mut self, files: &mut Files, now: Instant) {
        let preferences = &self.workspace.preferences;
        let current = (preferences.window, preferences.panels);

        if current != self.layout_seen {
            self.layout_seen = current;
            self.layout_changed_at = Some(now);
        }

        if self
            .layout_deadline()
            .is_some_and(|deadline| now >= deadline)
        {
            self.layout_changed_at = None;
            self.store_layout(files);
        }
    }

    fn store_layout(&mut self, files: &mut Files) {
        if self.layout_seen != self.layout_stored {
            files.store_settings(self.workspace.preferences.settings());
            self.layout_stored = self.layout_seen;
        }
    }

    fn layout_deadline(&self) -> Option<Instant> {
        self.layout_changed_at
            .and_then(|changed| changed.checked_add(LAYOUT_SAVE_DELAY))
    }

    fn retry_delay(&mut self) -> Duration {
        let delay = retry_delay(self.failed_frames);

        self.failed_frames = self.failed_frames.saturating_add(1);
        delay
    }

    fn export_image(&mut self, model: &mut Model, files: &mut Files) -> bool {
        let mut busy = false;

        if let Some(job) = files.image_job() {
            let workspace = &self.workspace;
            let image =
                workspace
                    .viewport
                    .image(model, &workspace.editing, job.size, &job.left_out);
            let started = self.renderer.render_image(&ImageRequest {
                size: job.size,
                view: &image.view,
                scene: &image.scene,
                pixels_per_point: image.pixels_per_point,
                background: job.background,
            });
            let rows = started.map(|bands| Box::new(RenderedRows(bands)) as ReadPixels);

            files.image_rendered(rows, model);
        }

        if let Some(job) = files.thumbnail_job() {
            let image = self
                .workspace
                .viewport
                .thumbnail(model, &job.bodies, job.size);
            let started = self.renderer.render_image(&ImageRequest {
                size: job.size,
                view: &image.view,
                scene: &image.scene,
                pixels_per_point: image.pixels_per_point,
                background: Background::Transparent,
            });

            busy |= matches!(started, Err(ImageError::Busy));
            files.thumbnail_rendered(
                started.map(|bands| Box::new(RenderedRows(bands)) as ReadPixels),
            );
        }

        if let Some(drawing) = model.take_preview_job() {
            let image = self.workspace.viewport.preview(model, PREVIEW_SIZE);
            let started = self.renderer.render_image(&ImageRequest {
                size: PREVIEW_SIZE,
                view: &image.view,
                scene: &image.scene,
                pixels_per_point: image.pixels_per_point,
                background: Background::Viewport,
            });

            busy |= matches!(started, Err(ImageError::Busy));
            model.preview_drawn(
                drawing,
                started.map(|bands| Box::new(RenderedRows(bands)) as ReadPixels),
            );
        }

        let preview = files.preview_picture().map(|picture| {
            self.renderer.render_image(&ImageRequest {
                size: PICTURE_SIZE,
                view: &picture.view,
                scene: &picture.scene,
                pixels_per_point: picture.pixels_per_point,
                background: Background::Viewport,
            })
        });

        if let Some(started) = preview {
            files
                .preview_rendered(started.map(|bands| Box::new(RenderedRows(bands)) as ReadPixels));
        }

        self.renderer.advance_image();
        busy
    }

    fn redraw(&mut self, model: &mut Model, files: &mut Files) -> FrameBegun {
        let now = Instant::now();

        self.pacer.frame_started(now, self.frame_interval());

        let elapsed = self
            .last_redraw
            .replace(now)
            .map(|previous| now.saturating_duration_since(previous))
            .unwrap_or_default();

        model.poll();
        files.poll(model, &mut self.workspace.editing);
        self.workspace.editing.sync(model);

        match self.renderer.poll_pick() {
            PickPoll::Pending => {}
            PickPoll::Ready(result) => self.workspace.viewport.apply_pick(&result),
            PickPoll::Failed => self.workspace.viewport.pick_was_not_issued(),
        }

        self.workspace.viewport.advance(elapsed);
        self.workspace
            .viewport
            .set_uploading(self.renderer.is_uploading());
        self.workspace
            .viewport
            .set_upload_stopped(self.renderer.is_upload_stopped());

        let mut actions = Vec::new();
        let workspace = &mut self.workspace;
        let view_model: &Model = model;
        let view_files: &Files = files;

        let ui = self.overlay.run(&self.window, |ui| {
            show(ui, view_model, view_files, workspace, &mut actions);
        });

        #[cfg(windows)]
        self.follow_maximize_button();

        if !self.dropped.is_empty() {
            actions.push(Action::File(FileCommand::Drop {
                paths: std::mem::take(&mut self.dropped),
                into: self.workspace.editing.feature(),
            }));
        }

        let acted = !actions.is_empty();
        let changed = perform(actions, model, files, &mut self.workspace) || acted;

        match self.workspace.viewport.take_upload_request() {
            Some(UploadRequest::Stop) => self.renderer.stop_uploading(),
            Some(UploadRequest::Resume) => self.renderer.resume_uploading(),
            None => {}
        }

        self.renderer
            .set_graphics(self.workspace.preferences.graphics.render());
        self.renderer
            .set_background(self.workspace.viewport.canvas().background());

        if !is_window_title(model, &self.title) {
            let title = window_title(model);

            self.window.set_title(&title);
            self.title = title;
        }

        let ghosted = self
            .workspace
            .viewport
            .ghosted(model, &self.workspace.editing);

        model.mesh_before(self.workspace.editing.context().solid, &ghosted);
        model.request_regions(self.workspace.editing.feature());

        let drawing_waits = self.export_image(model, files);
        let workspace = &mut self.workspace;

        workspace.viewport.build_scene(model, &workspace.editing);

        let was_uploading = self.renderer.is_uploading();
        let request = workspace.viewport.request(!self.renderer.is_pick_pending());
        let pick_requested = request
            .as_ref()
            .is_some_and(|request| request.pick_at.is_some());
        let scene = workspace.viewport.scene();
        let viewport_frame = request
            .as_ref()
            .zip(scene)
            .map(|(request, scene)| ViewportFrame {
                rect: request.rect,
                view: &request.view,
                scene,
                pick_at: request.pick_at,
                pixels_per_point: request.pixels_per_point,
            });

        let repaint_after = ui.repaint_after;
        let hidden = self.hidden_until.filter(|until| now < *until);
        let started = match hidden {
            Some(_) => Ok(FrameStart::Hidden),
            None => self.renderer.begin_frame(
                surface_size(self.window.inner_size()),
                viewport_frame.as_ref(),
            ),
        };
        let begun = self.workspace.frame_failures.began(&started);

        let wait = match started {
            Ok(FrameStart::Ready(mut frame)) => {
                let command_buffers = self.overlay.paint(&self.renderer, Some(&mut *frame), ui);

                self.renderer.submit(*frame, command_buffers);
                self.failed_frames = 0;
                self.hidden_until = None;
                None
            }

            Ok(FrameStart::Hidden) => {
                self.overlay.paint(&self.renderer, None, ui);

                let until = hidden.or_else(|| now.checked_add(HIDDEN_PROBE));

                self.hidden_until = until;
                Some(until.map_or(HIDDEN_PROBE, |until| until.saturating_duration_since(now)))
            }

            Ok(FrameStart::Skipped) => {
                self.overlay.paint(&self.renderer, None, ui);
                Some(self.retry_delay())
            }

            Err(error) => {
                log::error!("skipping frame: {error}");
                self.overlay.paint(&self.renderer, None, ui);
                Some(self.retry_delay())
            }
        };

        if pick_requested && !self.renderer.is_pick_pending() {
            self.workspace.viewport.pick_was_not_issued();
        }

        let uploading = self.renderer.is_uploading();
        let uploads_finished = was_uploading && !uploading;

        if uploads_finished {
            self.workspace.viewport.pick_again();
        }

        self.note_adapter();

        for fault in self.renderer.take_faults() {
            model.set_notice(Notice::error(fault.to_string()));
        }

        let repaint_now =
            changed || drawing_waits || repaint_after.is_some_and(|delay| delay.is_zero());
        let drawn = wait.is_none();

        self.pick_fallback_at = (drawn && self.renderer.is_pick_pending())
            .then(|| now.checked_add(PICK_FALLBACK))
            .flatten();
        self.next_repaint = None;

        if let Some(wait) = wait {
            self.next_repaint = now.checked_add(wait);
        } else if repaint_now
            || uploading
            || uploads_finished
            || self.workspace.viewport.is_animating()
        {
            self.request_redraw();
        } else {
            self.last_redraw = None;
            self.next_repaint = repaint_after.and_then(|delay| now.checked_add(delay));
        }
        begun
    }
}

fn retry_delay(failures: u32) -> Duration {
    FIRST_RETRY
        .saturating_mul(1 << failures.min(MAX_RETRY_DOUBLINGS))
        .min(MAX_RETRY)
}

fn shows_the_window(event: &WindowEvent) -> bool {
    matches!(
        event,
        WindowEvent::Occluded(false)
            | WindowEvent::Resized(_)
            | WindowEvent::Focused(true)
            | WindowEvent::CursorEntered { .. }
            | WindowEvent::ScaleFactorChanged { .. }
    )
}

fn surface_size(size: PhysicalSize<u32>) -> SurfaceSize {
    SurfaceSize {
        width: size.width,
        height: size.height,
    }
}

fn section_commands(
    model: &Model,
    viewport: &ViewportState,
    section: &mut SectionTool,
    commands: &mut CommandFrame<'_>,
) {
    let selection = viewport.selection();
    let centre = viewport.model_centre();

    if commands.available(Command::Section(SectionCommand::Toggle)) {
        section.toggle(model, centre);
    }

    if commands.invoke(Command::Section(SectionCommand::Add), &section.can_add()) {
        section.add(model, centre);
    }

    let current = section.current_cut();
    let based = current
        .clone()
        .and_then(|_| section::base_from(model, selection));

    if commands.invoke(Command::Section(SectionCommand::UseSelected), &based)
        && let Ok(base) = based
        && let Some(cut) = section.current_mut()
    {
        cut.base = base;
    }

    if commands.invoke(Command::Section(SectionCommand::Flip), &current)
        && let Some(cut) = section.current_mut()
    {
        cut.flip();
    }

    if commands.invoke(Command::Section(SectionCommand::Remove), &current)
        && let Ok(index) = current
    {
        section.remove(index);
    }
}

const ANALYSIS_CLOSED: &str =
    "Open the draft or reach analysis to choose its pull or reach direction";

fn analysis_commands(
    model: &Model,
    selection: &Selection,
    analysis: &mut AnalysisTool,
    commands: &mut CommandFrame<'_>,
) {
    for (command, kind) in [
        (AnalysisCommand::Draft, Kind::Draft),
        (AnalysisCommand::Radius, Kind::Radius),
        (AnalysisCommand::Reach, Kind::Reach),
        (AnalysisCommand::Curvature, Kind::Curvature),
        (AnalysisCommand::Zebra, Kind::Zebra),
        (AnalysisCommand::Chrome, Kind::Chrome),
    ] {
        if commands.available(Command::Analysis(command)) {
            analysis.toggle(kind);
        }
    }

    let drafting = analysis.open && analysis.kind.is_directed();
    let pull = if drafting {
        AnalysisTool::pull_from(model, selection).map_err(|refusal| refusal.to_string())
    } else {
        Err(ANALYSIS_CLOSED.to_owned())
    };

    if commands.invoke(Command::Analysis(AnalysisCommand::UseSelected), &pull)
        && let Ok(pull) = pull
    {
        analysis.pull = pull;
    }

    let reversible = if drafting {
        Ok(())
    } else {
        Err(ANALYSIS_CLOSED.to_owned())
    };

    if commands.invoke(Command::Analysis(AnalysisCommand::Reverse), &reversible) {
        analysis.reversed = !analysis.reversed;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_frames_are_retried_later_and_later_up_to_a_second() {
        let delays: Vec<Duration> = (0..10).map(retry_delay).collect();

        assert_eq!(delays[0], FIRST_RETRY);
        assert!(delays.windows(2).all(|pair| pair[1] >= pair[0]));
        assert_eq!(delays[9], MAX_RETRY);
        assert_eq!(retry_delay(u32::MAX), MAX_RETRY);
    }

    #[test]
    fn failures_caught_within_one_frame_step_the_ladder_once() {
        let mut failures = FrameFailures::default();

        let first = [failures.failed(), failures.failed(), failures.failed()];

        failures.frame_started();

        let second = [failures.failed(), failures.failed()];

        assert_eq!(
            first,
            [
                AfterFailedFrame::ResetInterface,
                AfterFailedFrame::ResetAgain,
                AfterFailedFrame::ResetAgain,
            ]
        );
        assert_eq!(
            second,
            [
                AfterFailedFrame::SuppressFeatures,
                AfterFailedFrame::ResetAgain
            ]
        );
    }

    #[test]
    fn failed_frames_in_a_row_give_up_and_a_drawn_frame_starts_again() {
        let mut failures = FrameFailures::default();

        let steps: Vec<AfterFailedFrame> = (0..GIVE_UP_AFTER_FAILED_FRAMES)
            .map(|_| {
                failures.frame_started();
                failures.failed()
            })
            .collect();

        failures.frame_started();
        failures.drawn();

        let fresh = failures.failed();
        let again = failures.failed();

        assert_eq!(steps.first(), Some(&AfterFailedFrame::ResetInterface));
        assert_eq!(steps.get(1), Some(&AfterFailedFrame::SuppressFeatures));
        assert_eq!(steps.last(), Some(&AfterFailedFrame::GiveUp));
        assert_eq!(fresh, AfterFailedFrame::ResetInterface);
        assert_eq!(again, AfterFailedFrame::ResetAgain);
    }
    #[test]
    fn a_failure_between_good_redraws_climbs_the_ladder_until_a_redraw_passes_without_one() {
        let mut failures = FrameFailures::default();

        let steps: Vec<AfterFailedFrame> = (0..GIVE_UP_AFTER_FAILED_FRAMES)
            .map(|_| {
                failures.frame_started();
                failures.drawn();
                failures.failed()
            })
            .collect();

        failures.frame_started();
        failures.drawn();
        failures.frame_started();
        failures.drawn();

        let fresh = failures.failed();

        assert_eq!(steps.first(), Some(&AfterFailedFrame::ResetInterface));
        assert_eq!(steps.get(1), Some(&AfterFailedFrame::SuppressFeatures));
        assert_eq!(steps.last(), Some(&AfterFailedFrame::GiveUp));
        assert_eq!(fresh, AfterFailedFrame::ResetInterface);
    }

    struct FailingRenderer {
        frames: u32,
    }

    impl FailingRenderer {
        fn begin_frame(&mut self) -> Result<FrameStart, RenderError> {
            self.frames += 1;
            if self.frames.is_multiple_of(2) {
                Err(RenderError::NoAdapter)
            } else {
                Ok(FrameStart::Skipped)
            }
        }
    }

    fn frames_until_given_up(failures: &mut FrameFailures, renderer: &mut FailingRenderer) -> u32 {
        loop {
            failures.frame_started();

            let begun = failures.began(&renderer.begin_frame());

            failures.drawn();

            if begun == FrameBegun::GiveUp {
                return renderer.frames;
            }

            assert!(renderer.frames < 10 * GIVE_UP_AFTER_FRAME_ERRORS);
        }
    }

    #[test]
    fn a_renderer_failing_every_frame_ends_the_session_after_the_limit() {
        let mut failures = FrameFailures::default();
        let mut renderer = FailingRenderer { frames: 0 };

        let given_up_after = frames_until_given_up(&mut failures, &mut renderer);

        failures.shown();
        renderer.frames = 0;

        let again_after = frames_until_given_up(&mut failures, &mut renderer);

        assert_eq!(given_up_after, 2 * GIVE_UP_AFTER_FRAME_ERRORS);
        assert_eq!(again_after, 2 * GIVE_UP_AFTER_FRAME_ERRORS);
        assert_eq!(failures.failed(), AfterFailedFrame::ResetInterface);
    }
}
