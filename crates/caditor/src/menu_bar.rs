use std::borrow::Cow;

use caditor_document::{FeatureId, SavedViews, SelectionSets};
use egui::{
    Align, CornerRadius, Id, Label, Layout, Popup, Rect, Response, RichText, Sense, Shape, Stroke,
    StrokeKind, TextStyle, TextWrapMode, Ui, UiBuilder, pos2, vec2,
};

use crate::{
    analysis::AnalysisCommand,
    appearance::{self, BORDER_WIDTH, CONTROL_HEIGHT, SPACE_M, SPACE_S, WIDGET_RADIUS},
    commands::{
        self, CameraMove, Command, CommandFrame, Keymap, Offer, Scope, StandardView, ViewTurn,
        WindowStep,
    },
    display_style::DisplayStyle,
    editing::{SketchEditing, Tool},
    files::{self, FileCommand, Files},
    history::HistoryCommand,
    icons, layout, logo,
    model::{Action, Model},
    preferences::PreferencesCommand,
    queued::QUEUE_ON_CLICK,
    ribbon,
    section::SectionCommand,
    selection::{SelectionFilter, SketchSelectionFilter},
    shape_modes::ShapeMode,
    sketch_tools::ConstraintTool,
    toggles::ToggleStates,
    widgets::{self, Tone},
    window_frame::{self, Chrome},
};

pub const SEARCH_LABEL: &str = "Search commands";
pub const MODEL_DETAILS: &str = "Model details";
pub const COPY_PATH: &str = "Copy file location";
const SEARCH_WIDTH: f32 = 240.0;
const NAME_ROOM: f32 = 160.0;
const TITLE_PADDING: f32 = SPACE_M;
const DETAILS_WIDTH: f32 = 280.0;
const WAYS_TO_DRAW: &str = "Ways to draw shapes";
const SKETCH_ONLY: &str = "Only while a sketch is being edited";
const NOT_HERE: &str = "Not available right now";
const NOTHING_TO_UNDO: &str = "Nothing to undo";
const NOTHING_TO_REDO: &str = "Nothing to redo";
const NOT_SAVED: &str = "Save the model to start keeping its versions";
const MODEL_SHAPING: [&[Command]; 1] = [&[
    Command::Fillet,
    Command::Chamfer,
    Command::Shell,
    Command::OffsetFace,
    Command::DeleteFace,
    Command::Emboss,
    Command::MoveFace,
    Command::Draft,
    Command::ReplaceFace,
    Command::SplitFace,
    Command::Combine,
]];
const MODEL_PATTERNS: [&[Command]; 2] = [
    &[Command::LinearPattern, Command::CircularPattern],
    &[Command::CurvePattern, Command::PointPattern],
];
const MODEL_PRIMITIVES: [&[Command]; 1] = [&[
    Command::NewBox,
    Command::NewCylinder,
    Command::NewSphere,
    Command::NewTorus,
    Command::NewCone,
    Command::NewWedge,
    Command::NewPrism,
]];
const MODEL_DATUMS: [&[Command]; 2] = [
    &[
        Command::DatumPlane,
        Command::DatumAxis,
        Command::DatumPoint,
        Command::CoordinateSystem,
        Command::Helix,
        Command::FlatSpiral,
    ],
    &[Command::InsertImage],
];
const MODEL_BODIES: [&[Command]; 3] = [
    &[
        Command::Move,
        Command::CopyBody,
        Command::Mirror,
        Command::MirrorFaces,
        Command::Split,
        Command::Scale,
        Command::Mate,
        Command::MateAngle,
        Command::ScaleModel,
        Command::Configurations,
        Command::Drawings,
        Command::NewDrawing,
        Command::DrawingDimension,
        Command::DrawingNote,
        Command::DrawingCentreMarks,
        Command::DrawingCrop,
        Command::DrawingUncrop,
        Command::DrawingCentreMark,
        Command::DrawingCallout,
        Command::DrawingBaseline,
        Command::DrawingOrdinate,
        Command::ExportDrawingSheet,
    ],
    &[
        Command::BodyAppearance,
        Command::RenameBody,
        Command::RemoveBody,
    ],
    &[
        Command::GroupBodies,
        Command::RenameBodyGroup,
        Command::UngroupBodies,
        Command::MoveOutOfBodyGroup,
    ],
];
const MODEL_FEATURES: [&[Command]; 4] = [
    &[
        Command::EditFeature,
        Command::EditSketch,
        Command::CloseFeature,
        Command::CancelFeature,
        Command::RenameFeature,
        Command::MoveFeatureUp,
        Command::MoveFeatureDown,
        Command::SuppressFeature,
        Command::DeleteFeature,
    ],
    &[Command::CopyFeatures, Command::PasteFeatures],
    &[
        Command::GroupFeatures,
        Command::RenameGroup,
        Command::Ungroup,
    ],
    &[Command::FilterFeatures],
];
const MODEL_ROLLBACK: [&[Command]; 1] = [&[
    Command::RollToHere,
    Command::RollbackUp,
    Command::RollbackDown,
    Command::RollToEnd,
]];
const MODEL_PARAMETERS: [&[Command]; 1] = [&[
    Command::AddParameter,
    Command::MoveParameterUp,
    Command::MoveParameterDown,
    Command::ParameterNote,
    Command::DeleteParameter,
    Command::DeleteUnusedParameters,
]];
const VIEW_BACKGROUND_WORK: [&[Command]; 2] = [
    &[
        Command::CancelPreparingBodies,
        Command::CancelUploading,
        Command::CancelAnalysis,
        Command::CancelMassProperties,
        Command::CancelIsocurves,
        Command::CancelInterference,
        Command::CancelOutline,
        Command::CancelAssistant,
    ],
    &[
        Command::ShowRestOfBodies,
        Command::ContinueUploading,
        Command::AnalyseAgain,
        Command::WorkOutMassProperties,
        Command::CheckInterferenceAgain,
    ],
];
const MODEL_RECOMPUTE: [&[Command]; 1] = [&[
    Command::Recompute,
    Command::CancelRecompute,
    Command::ShowNextFailed,
    Command::ShowPreviousFailed,
    Command::ShowNextWaiting,
    Command::ShowPreviousWaiting,
    Command::UpdateReferences,
]];

pub struct MenuContext<'a> {
    pub views: &'a SavedViews,
    pub sets: &'a SelectionSets,
    pub files: &'a Files,
    pub editing: &'a SketchEditing,
    pub offers: &'a [Offer],
    pub chrome: Chrome,
    pub toggles: ToggleStates,
    pub cloud: bool,
    pub bodies: &'a [FeatureId],
}

pub fn show(
    ui: &mut Ui,
    model: &Model,
    context: &MenuContext<'_>,
    commands: &mut CommandFrame<'_>,
    actions: &mut Vec<Action>,
) {
    let trailing_id = Id::unique("menu-bar-trailing");
    let panel = egui::Panel::top("menu-bar")
        .frame(ribbon::bar_frame())
        .show_separator_line(false)
        .show(ui, |ui| {
            if let Some(drag) = window_frame::drag_region(ui, context.chrome) {
                window_frame::drags_window(&drag, context.chrome, commands, actions);
            }

            let mut wrapped = false;

            egui::MenuBar::new().ui(ui, |ui| {
                if context.chrome.built_in() {
                    logo::show(ui, ui.spacing().interact_size.y);
                }

                let mut entries =
                    MenuEntries::new(context.offers, context.toggles, commands.keymap());

                files::menu(
                    ui,
                    model,
                    (context.files, context.editing, context.cloud),
                    context.bodies,
                    &mut entries,
                    commands,
                    actions,
                );

                let mut menus = Menus {
                    undo: model.undo_label(),
                    redo: model.redo_label(),
                    views: context.views,
                    visited: Vec::new(),
                    sets: context.sets,
                    picked_sets: Vec::new(),
                    entries,
                };

                menus.edit(ui);
                menus.view(ui);
                menus.model(ui);
                menus.sketch(ui);
                menus.help(ui);

                let chosen = menus.entries.take_chosen();
                let visited = std::mem::take(&mut menus.visited);
                let picked_sets = std::mem::take(&mut menus.picked_sets);

                for command in chosen {
                    commands.trigger_showing_state(command);
                }

                actions.extend(
                    visited
                        .into_iter()
                        .map(|index| Action::Preferences(PreferencesCommand::GoToView(index))),
                );
                actions.extend(
                    picked_sets
                        .into_iter()
                        .map(|index| Action::Preferences(PreferencesCommand::SelectSet(index))),
                );
                ui.add_space(SPACE_S);
                history_buttons(ui, model, commands, actions);

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let built_in = context.chrome.built_in();

                    layout::remember_controls_row(ui.ctx(), built_in.then(|| ui.max_rect()));

                    if built_in {
                        window_frame::controls(ui, context.chrome.state, commands, actions);
                        ui.add_space(SPACE_S);
                        ui.separator();
                        ui.add_space(SPACE_S);
                    }
                    if ui.available_width() >= widgets::remembered_width(ui, trailing_id) {
                        trailing(ui, model, context, commands, actions, trailing_id);
                    } else {
                        wrapped = true;
                    }
                });
            });

            if wrapped {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    trailing(ui, model, context, commands, actions, trailing_id);
                });
            }
        });

    window_frame::remember_bar(ui.ctx(), panel.response.rect);
}

fn history_buttons(
    ui: &mut Ui,
    model: &Model,
    commands: &mut CommandFrame<'_>,
    actions: &mut Vec<Action>,
) {
    let steps = [
        (
            Command::Undo,
            model.undo_label(),
            Action::Undo,
            NOTHING_TO_UNDO,
        ),
        (
            Command::Redo,
            model.redo_label(),
            Action::Redo,
            NOTHING_TO_REDO,
        ),
    ];

    for (command, step, action, idle) in steps {
        let invoked = commands.invoke(command, &step.ok_or(idle));
        let verb = command.title();
        let hover = match step {
            Some(step) => commands.with_keys(command, &format!("{verb} {step}")),
            None => commands.with_keys(command, idle),
        };

        let clicked = ui
            .add_enabled_ui(step.is_some(), |ui| {
                widgets::icon_button_for(ui, icons::command(command), &hover, &verb)
            })
            .inner
            .on_disabled_hover_text(&hover)
            .clicked();

        if clicked || invoked {
            actions.push(action);
        }
    }
}

fn trailing(
    ui: &mut Ui,
    model: &Model,
    context: &MenuContext<'_>,
    commands: &mut CommandFrame<'_>,
    actions: &mut Vec<Action>,
    id: Id,
) {
    let settings = widgets::icon_button(
        ui,
        icons::command(Command::Preferences),
        &commands.with_keys(Command::Preferences, &Command::Preferences.title()),
    );

    if settings.clicked() {
        actions.push(Action::Preferences(PreferencesCommand::Show));
    }

    let search = search(ui, commands);
    let spacing = ui.spacing().item_spacing.x;

    widgets::remember_width(
        ui,
        id,
        settings.rect.width() + search.rect.width() + 2.0 * spacing + NAME_ROOM,
    );
    title(ui, model, context, commands, actions);
}

fn title(
    ui: &mut Ui,
    model: &Model,
    context: &MenuContext<'_>,
    commands: &CommandFrame<'_>,
    actions: &mut Vec<Action>,
) {
    let rest = ui.available_rect_before_wrap();
    let width_id = Id::unique("model-title-width");

    let wanted = widgets::remembered_width(ui, width_id).min(rest.width());
    let centred = ui.ctx().content_rect().center().x - wanted / 2.0;

    let left = centred.min(rest.right() - wanted).max(rest.left());
    let area = Rect::from_min_max(pos2(left, rest.top()), rest.max);
    let shown = ui.scope_builder(
        UiBuilder::new()
            .max_rect(area)
            .layout(Layout::left_to_right(Align::Center)),
        |ui| model_title(ui, model, context, commands, actions),
    );

    widgets::remember_width(ui, width_id, shown.inner.rect.width());
}

fn model_title(
    ui: &mut Ui,
    model: &Model,
    context: &MenuContext<'_>,
    commands: &CommandFrame<'_>,
    actions: &mut Vec<Action>,
) -> egui::Response {
    let tokens = appearance::tokens(ui);
    let text = if context.chrome.state.focused {
        tokens.text
    } else {
        tokens.text_muted
    };
    let background = ui.painter().add(Shape::Noop);
    let name = model.display_name();

    let group = ui
        .horizontal(|ui| {
            ui.add_space(TITLE_PADDING);
            widgets::icon_label(ui, icons::FILE, tokens.text_muted);
            ui.add(
                Label::new(
                    RichText::new(&name)
                        .text_style(TextStyle::Button)
                        .color(text),
                )
                .truncate()
                .selectable(false),
            );

            if model.is_dirty() {
                widgets::pill(ui, Tone::Neutral, "Unsaved");
            }

            if let Some(sketch) = edited_sketch(model, context.editing) {
                widgets::icon_label(ui, icons::BREADCRUMB, tokens.text_muted);
                widgets::icon_label(ui, icons::SKETCH, tokens.text_muted);
                ui.add(
                    Label::new(
                        RichText::new(sketch)
                            .text_style(TextStyle::Button)
                            .color(text),
                    )
                    .truncate()
                    .selectable(false),
                );
            }

            ui.add_space(TITLE_PADDING);
        })
        .response;
    let response = ui.interact(
        group.rect,
        Id::unique("model-title"),
        Sense::click_and_drag(),
    );
    let response = widgets::named(response, &format!("{name}, {MODEL_DETAILS}"));
    let open = Popup::is_id_open(ui.ctx(), Popup::default_response_id(&response));

    let fill = if response.is_pointer_button_down_on() {
        Some(tokens.pressed)
    } else if response.hovered() || open {
        Some(tokens.hover)
    } else {
        None
    };

    if let Some(fill) = fill {
        ui.painter().set(
            background,
            egui::epaint::RectShape::filled(group.rect, CornerRadius::same(WIDGET_RADIUS), fill),
        );
    }

    if response.has_focus() {
        widgets::paint_focus_ring(ui, group.rect);
    }

    if context.chrome.built_in() && response.drag_started_by(egui::PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }

    let hover = match model.path() {
        Some(path) => path.display().to_string(),
        None => "Not saved to a file yet".to_owned(),
    };
    let response = response.on_hover_text(hover);

    Popup::menu(&response)
        .width(DETAILS_WIDTH)
        .show(|ui| model_details(ui, model, commands, actions));
    response
}

fn edited_sketch(model: &Model, editing: &SketchEditing) -> Option<String> {
    let feature = editing.feature()?;
    model
        .document()
        .feature(feature)
        .map(|feature| feature.name.clone())
}

fn model_details(
    ui: &mut Ui,
    model: &Model,
    commands: &CommandFrame<'_>,
    actions: &mut Vec<Action>,
) {
    ui.set_min_width(DETAILS_WIDTH);
    ui.label(widgets::section_title(&model.display_name()));

    match model.path() {
        Some(path) => ui.label(widgets::muted(path.display().to_string(), ui)),
        None => ui.label(widgets::muted("Not saved to a file yet", ui)),
    };

    ui.horizontal_wrapped(|ui| match (model.is_dirty(), model.path()) {
        (true, _) => widgets::status_pill(ui, Tone::Warning, "Unsaved changes"),
        (false, Some(_)) => widgets::status_pill(ui, Tone::Success, "All changes saved"),
        (false, None) => widgets::status_pill(ui, Tone::Neutral, "Nothing to save yet"),
    });
    ui.separator();

    let item = |ui: &mut Ui, command: Command| {
        widgets::menu_item(
            ui,
            icons::command(command),
            &command.title(),
            commands.keys(command),
        )
    };

    if item(ui, Command::Save).clicked() {
        actions.push(Action::File(FileCommand::Save));
    }

    if item(ui, Command::SaveAs).clicked() {
        actions.push(Action::File(FileCommand::SaveAs));
    }

    let saved = model.path().is_some();
    let history = ui
        .add_enabled_ui(saved, |ui| item(ui, Command::VersionHistory))
        .inner
        .on_disabled_hover_text(NOT_SAVED);

    if history.clicked() {
        actions.push(Action::File(FileCommand::History(HistoryCommand::Show)));
    }

    if item(ui, Command::ModelProperties).clicked() {
        actions.push(Action::Preferences(PreferencesCommand::ShowModelProperties));
    }

    if let Some(path) = model.path() {
        let copy = widgets::menu_item(ui, icons::COPY_PATH, COPY_PATH, None)
            .on_hover_text("Copy the model's full path to the clipboard");

        if copy.clicked() {
            ui.ctx().copy_text(path.display().to_string());
        }
    }
}

pub struct MenuEntries<'a> {
    offers: &'a [Offer],
    toggles: ToggleStates,
    keymap: &'a Keymap,
    chosen: Vec<Command>,
    focus_first: bool,
}

impl<'a> MenuEntries<'a> {
    pub fn new(offers: &'a [Offer], toggles: ToggleStates, keymap: &'a Keymap) -> Self {
        Self {
            offers,
            toggles,
            keymap,
            chosen: Vec::new(),
            focus_first: false,
        }
    }

    pub fn fresh(&self) -> Self {
        Self::new(self.offers, self.toggles, self.keymap)
    }

    pub fn focusing_first(mut self) -> Self {
        self.focus_first = true;
        self
    }

    pub fn availability(&self, command: Command) -> Result<(), Cow<'static, str>> {
        match self.offers.iter().find(|offer| offer.command == command) {
            Some(offer) => offer.availability.clone(),
            None if command.scope() == Scope::Sketch => Err(Cow::Borrowed(SKETCH_ONLY)),
            None => Err(Cow::Borrowed(NOT_HERE)),
        }
    }

    fn waits(&self, command: Command) -> bool {
        self.offers
            .iter()
            .any(|offer| offer.command == command && offer.pending.is_some())
    }

    fn clickable(&self, command: Command, availability: &Result<(), Cow<'static, str>>) -> bool {
        availability.is_ok() || self.waits(command)
    }

    pub fn is_available(&self, command: Command) -> bool {
        self.availability(command).is_ok()
    }

    pub fn detail(&self, command: Command) -> Option<&str> {
        self.offers
            .iter()
            .find(|offer| offer.command == command && offer.availability.is_ok())
            .and_then(|offer| offer.detail.as_deref())
    }

    pub fn take_chosen(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.chosen)
    }

    pub fn item(&mut self, ui: &mut Ui, command: Command) {
        self.titled_item(ui, command, &command.title());
    }

    pub fn titled_item(&mut self, ui: &mut Ui, command: Command, title: &str) {
        let availability = self.availability(command);

        self.titled_item_with(ui, command, title, availability);
    }

    pub fn titled_item_with(
        &mut self,
        ui: &mut Ui,
        command: Command,
        title: &str,
        availability: Result<(), Cow<'static, str>>,
    ) {
        self.entry(ui, command, title, availability, None);
    }

    pub fn hinted(&mut self, ui: &mut Ui, command: Command, hint: &str) {
        let availability = self.availability(command);

        self.entry(ui, command, &command.title(), availability, Some(hint));
    }

    pub fn availability_or(
        &self,
        command: Command,
        unoffered: &'static str,
    ) -> Result<(), Cow<'static, str>> {
        self.offers
            .iter()
            .find(|offer| offer.command == command)
            .map_or(Err(Cow::Borrowed(unoffered)), |offer| {
                offer.availability.clone()
            })
    }

    pub fn entry(
        &mut self,
        ui: &mut Ui,
        command: Command,
        title: &str,
        availability: Result<(), Cow<'static, str>>,
        hint: Option<&str>,
    ) {
        let keys = self.keys(command);
        let response = ui.add_enabled_ui(self.clickable(command, &availability), |ui| {
            widgets::menu_item(ui, icons::command(command), title, keys)
        });

        self.respond(command, response.inner, &availability, hint);
    }

    pub fn choice_with(&mut self, ui: &mut Ui, command: Command, chosen: bool, hint: &str) {
        let availability = self.availability(command);
        let keys = self.keys(command);

        let response = ui.add_enabled_ui(self.clickable(command, &availability), |ui| {
            widgets::menu_choice(ui, icons::command(command), &command.title(), keys, chosen)
        });

        self.respond(command, response.inner, &availability, Some(hint));
    }

    pub fn offered(&mut self, ui: &mut Ui, command: Command, title: &str) {
        if self.is_available(command) {
            self.titled_item(ui, command, title);
        }
    }

    pub fn choice(&mut self, ui: &mut Ui, command: Command) {
        let chosen = self.toggles.is_on(command);

        self.marked(ui, command, chosen);
    }

    pub fn marked(&mut self, ui: &mut Ui, command: Command, chosen: bool) {
        let availability = self.availability(command);
        let keys = self.keys(command);

        let response = ui.add_enabled_ui(self.clickable(command, &availability), |ui| {
            widgets::menu_choice(ui, icons::command(command), &command.title(), keys, chosen)
        });

        self.respond(command, response.inner, &availability, None);
    }

    pub fn items(&mut self, ui: &mut Ui, commands: impl IntoIterator<Item = Command>) {
        for command in commands {
            self.item(ui, command);
        }
    }

    pub fn history_item(&mut self, ui: &mut Ui, command: Command, model: &Model) -> bool {
        let step = match command {
            Command::Undo => Some(model.undo_label()),
            Command::Redo => Some(model.redo_label()),
            _ => None,
        };
        let title = match (step, self.detail(command)) {
            (Some(step), _) => step_title(command, step, self.is_available(command)),
            (None, Some(last)) if command == Command::RepeatLast => command.title_with(last),
            (None, _) => return false,
        };

        self.titled_item(ui, command, &title);
        true
    }

    fn keys(&self, command: Command) -> Option<String> {
        self.keymap
            .first(command)
            .map(|shortcut| commands::display(&shortcut))
    }

    fn respond(
        &mut self,
        command: Command,
        response: Response,
        availability: &Result<(), Cow<'static, str>>,
        hint: Option<&str>,
    ) {
        if self.focus_first && availability.is_ok() {
            response.request_focus();
            self.focus_first = false;
        }

        let waits = self.waits(command);
        let response = match (availability, hint) {
            (Err(reason), _) if waits => {
                response.on_hover_text(format!("{reason}. {QUEUE_ON_CLICK}"))
            }

            (Err(reason), _) => response.on_disabled_hover_text(reason.as_ref()),
            (Ok(()), Some(hint)) => response.on_hover_text(hint),
            (Ok(()), None) => response,
        };

        if response.clicked() {
            self.chosen.push(command);
        }
    }
}

struct Menus<'a> {
    undo: Option<&'a str>,
    redo: Option<&'a str>,
    views: &'a SavedViews,
    visited: Vec<usize>,
    sets: &'a SelectionSets,
    picked_sets: Vec<usize>,
    entries: MenuEntries<'a>,
}

impl Menus<'_> {
    fn availability(&self, command: Command) -> Result<(), Cow<'static, str>> {
        self.entries.availability(command)
    }

    fn item(&mut self, ui: &mut Ui, command: Command) {
        if self.entries.toggles.shown(command).is_some() {
            self.entries.choice(ui, command);
        } else {
            self.entries.item(ui, command);
        }
    }

    fn titled_item(&mut self, ui: &mut Ui, command: Command, title: &str) {
        self.entries.titled_item(ui, command, title);
    }

    fn choice(&mut self, ui: &mut Ui, command: Command) {
        self.entries.choice(ui, command);
    }

    fn items(&mut self, ui: &mut Ui, commands: impl IntoIterator<Item = Command>) {
        for command in commands {
            self.item(ui, command);
        }
    }

    fn edit(&mut self, ui: &mut Ui) {
        top_menu(ui, "Edit", |ui| {
            for (command, step) in [(Command::Undo, self.undo), (Command::Redo, self.redo)] {
                let title = step_title(command, step, self.availability(command).is_ok());

                self.titled_item(ui, command, &title);
            }

            let repeat = match self.entries.detail(Command::RepeatLast) {
                Some(last) => Command::RepeatLast.title_with(last),
                None => Command::RepeatLast.title(),
            };

            self.titled_item(ui, Command::RepeatLast, &repeat);
            self.item(ui, Command::UndoHistory);
            ui.separator();
            self.item(ui, Command::DeleteSelection);
            ui.separator();
            submenu(
                ui,
                icons::command(Command::SelectAllShapes),
                "Select",
                |ui| {
                    self.items(
                        ui,
                        [
                            Command::SelectAllShapes,
                            Command::SelectBody,
                            Command::SelectInverse,
                        ],
                    );
                    ui.separator();
                    self.items(
                        ui,
                        [
                            Command::SelectTangentEdges,
                            Command::SelectTangentFaces,
                            Command::SelectHole,
                            Command::SelectFaceEdges,
                            Command::SelectLoop,
                            Command::SelectFeatureFaces,
                            Command::SelectSimilar,
                        ],
                    );
                    ui.separator();
                    submenu(
                        ui,
                        icons::command(Command::SelectionSets),
                        "Selection sets",
                        |ui| {
                            self.items(ui, [Command::SaveSelectionSet, Command::SelectionSets]);

                            if !self.sets.sets.is_empty() {
                                ui.separator();
                            }

                            for (index, set) in self.sets.sets.iter().enumerate() {
                                let picked = widgets::menu_item(
                                    ui,
                                    icons::command(Command::SelectionSets),
                                    &set.name,
                                    None,
                                );

                                if picked.clicked() {
                                    self.picked_sets.push(index);
                                }
                            }
                        },
                    );
                },
            );
            ui.separator();
            self.item(ui, Command::Palette);
        });
    }

    fn view(&mut self, ui: &mut Ui) {
        top_menu(ui, "View", |ui| {
            self.items(
                ui,
                [
                    Command::FitView,
                    Command::ZoomToBox,
                    Command::PreviousView,
                    Command::NextView,
                    Command::LookAtFace,
                    Command::LookAtSketch,
                ],
            );
            self.choice(ui, Command::SheetInView);
            submenu(
                ui,
                icons::command(Command::View(StandardView::Front)),
                "Standard views",
                |ui| {
                    self.items(ui, StandardView::ALL.map(Command::View));
                },
            );
            submenu(
                ui,
                icons::command(Command::SavedViews),
                "Saved views",
                |ui| {
                    self.items(ui, [Command::SaveView, Command::SavedViews]);

                    if !self.views.named.is_empty() {
                        ui.separator();
                    }

                    for (index, named) in self.views.named.iter().enumerate() {
                        let shown = widgets::menu_item(
                            ui,
                            icons::command(Command::View(StandardView::Isometric)),
                            &named.name,
                            None,
                        );

                        if shown.clicked() {
                            self.visited.push(index);
                        }
                    }

                    ui.separator();
                    self.items(ui, [Command::SetHomeView, Command::ResetHomeView]);
                },
            );
            submenu(
                ui,
                icons::command(Command::Camera(CameraMove::OrbitLeft)),
                "Camera",
                |ui| {
                    self.items(ui, CameraMove::ALL.map(Command::Camera));
                    ui.separator();
                    self.items(ui, ViewTurn::ALL.map(Command::Turn));
                },
            );
            submenu(
                ui,
                icons::command(Command::Filter(SelectionFilter::Everything)),
                "Selection filter",
                |ui| {
                    for filter in SelectionFilter::ALL {
                        self.choice(ui, Command::Filter(filter));
                    }

                    ui.separator();
                    self.item(ui, Command::CycleSelectionPriority);
                },
            );
            submenu(
                ui,
                icons::command(Command::Style(DisplayStyle::ShadedWithEdges)),
                "Display style",
                |ui| {
                    for style in DisplayStyle::ALL {
                        self.choice(ui, Command::Style(style));
                    }

                    ui.separator();
                    self.item(ui, Command::Lighting);
                },
            );
            ui.separator();
            submenu(
                ui,
                icons::command(Command::ToggleProjection),
                "Projection and snapping",
                |ui| {
                    self.item(ui, Command::ToggleProjection);
                    self.choice(ui, Command::AutomaticProjection);
                    ui.separator();
                    self.choice(ui, Command::ToggleSnapping);
                    self.choice(ui, Command::ToggleGridSnapping);
                    self.choice(ui, Command::ToggleSizeRounding);
                },
            );
            submenu(
                ui,
                icons::command(Command::ToggleLasso),
                "Selection tools",
                |ui| {
                    self.choice(ui, Command::ToggleLasso);
                    self.choice(ui, Command::TogglePaintSelection);
                    self.choice(ui, Command::ToggleSelectThrough);
                    ui.separator();
                    self.items(
                        ui,
                        [
                            Command::HighlightNext,
                            Command::HighlightPrevious,
                            Command::ActivateHighlighted,
                            Command::ListUnderPointer,
                        ],
                    );
                },
            );
            submenu(
                ui,
                icons::command(Command::ToggleDimensions),
                "Show and hide",
                |ui| {
                    self.choice(ui, Command::ToggleGlyphs);
                    self.choice(ui, Command::ToggleDimensions);
                    self.choice(ui, Command::ToggleAutoHideMarks);
                    self.choice(ui, Command::ToggleCentresOfMass);
                    self.choice(ui, Command::ToggleControlPolygons);
                    self.choice(ui, Command::ToggleCosmeticThreads);
                    self.choice(ui, Command::ShowPrincipalWhenNeeded);
                    ui.separator();
                    self.items(
                        ui,
                        [
                            Command::HideSelection,
                            Command::HideOthers,
                            Command::IsolateBody,
                            Command::ExitIsolate,
                            Command::ToggleVisibility,
                            Command::ShowAll,
                        ],
                    );
                    ui.separator();
                    self.items(
                        ui,
                        [
                            Command::TogglePrincipal,
                            Command::PrincipalOnlyWhenNeeded,
                            Command::ToggleSketches,
                            Command::ToggleDatums,
                            Command::ToggleBodies,
                        ],
                    );
                },
            );
            submenu(ui, icons::command(Command::Measure), "Inspect", |ui| {
                self.items(ui, [Command::Measure, Command::Interference]);
                ui.separator();
                self.items(
                    ui,
                    [
                        Command::Analysis(AnalysisCommand::Draft),
                        Command::Analysis(AnalysisCommand::Radius),
                        Command::Analysis(AnalysisCommand::Reach),
                        Command::Analysis(AnalysisCommand::Curvature),
                        Command::Analysis(AnalysisCommand::Zebra),
                        Command::Analysis(AnalysisCommand::Chrome),
                        Command::Analysis(AnalysisCommand::Comb),
                        Command::Analysis(AnalysisCommand::Isocurves),
                    ],
                );
                ui.separator();
                self.choice(ui, Command::Section(SectionCommand::Toggle));
                self.item(ui, Command::Section(SectionCommand::Add));
                ui.separator();
                self.group(
                    ui,
                    Command::CancelAnalysis,
                    "Background work",
                    &VIEW_BACKGROUND_WORK,
                );
            });
            submenu(
                ui,
                icons::command(Command::FullScreen),
                "Window and interface",
                |ui| {
                    self.item(ui, Command::FullScreen);
                    self.item(ui, Command::Assistant);
                    ui.separator();
                    self.items(
                        ui,
                        [
                            Command::LargerInterface,
                            Command::SmallerInterface,
                            Command::NormalInterface,
                        ],
                    );
                    ui.separator();
                    self.items(
                        ui,
                        [
                            Command::WiderPanel,
                            Command::NarrowerPanel,
                            Command::NormalPanel,
                        ],
                    );
                    ui.separator();
                    self.items(ui, WindowStep::ALL.map(Command::Window));
                },
            );
        });
    }

    fn model(&mut self, ui: &mut Ui) {
        top_menu(ui, "Model", |ui| {
            self.items(
                ui,
                [
                    Command::NewSketch,
                    Command::Extrude,
                    Command::Revolve,
                    Command::Sweep,
                    Command::Pipe,
                    Command::Loft,
                    Command::Coil,
                    Command::Rib,
                    Command::Hole,
                    Command::Thread,
                ],
            );
            self.group(ui, Command::NewBox, "Primitives", &MODEL_PRIMITIVES);
            ui.separator();
            self.group(ui, Command::Fillet, "Modify shape", &MODEL_SHAPING);
            self.group(ui, Command::LinearPattern, "Patterns", &MODEL_PATTERNS);
            self.group(ui, Command::DatumPlane, "Datums", &MODEL_DATUMS);
            ui.separator();
            self.group(ui, Command::Move, "Bodies", &MODEL_BODIES);
            self.group(ui, Command::EditFeature, "Features", &MODEL_FEATURES);
            self.group(ui, Command::RollToHere, "Rollback", &MODEL_ROLLBACK);
            self.group(ui, Command::AddParameter, "Parameters", &MODEL_PARAMETERS);
            self.group(ui, Command::Recompute, "Recompute", &MODEL_RECOMPUTE);
        });
    }

    fn group(&mut self, ui: &mut Ui, shown: Command, title: &str, sections: &[&[Command]]) {
        submenu(ui, icons::command(shown), title, |ui| {
            for (index, section) in sections.iter().enumerate() {
                if index > 0 {
                    ui.separator();
                }

                self.items(ui, section.iter().copied());
            }
        });
    }

    fn sketch(&mut self, ui: &mut Ui) {
        top_menu(ui, "Sketch", |ui| {
            self.item(ui, Command::FinishSketch);
            self.item(ui, Command::CancelSketch);
            ui.separator();

            let (drawing, modifying): (Vec<Tool>, Vec<Tool>) = Tool::ALL
                .into_iter()
                .filter(|tool| !tool.dimensions())
                .partition(|tool| {
                    matches!(tool, Tool::Select | Tool::Gear | Tool::Text) || tool.draws()
                });

            submenu(ui, icons::tool(Tool::Line), "Drawing tools", |ui| {
                self.items(ui, drawing.into_iter().map(Command::SketchTool));
                ui.separator();
                submenu(ui, icons::tool(Tool::Rectangle), WAYS_TO_DRAW, |ui| {
                    for tool in [
                        Tool::Line,
                        Tool::Rectangle,
                        Tool::Circle,
                        Tool::Polygon,
                        Tool::Slot,
                        Tool::BlendCurve,
                        Tool::Offset,
                    ] {
                        if tool != Tool::Line {
                            ui.separator();
                        }

                        self.items(ui, ShapeMode::of_tool(tool).map(Command::ShapeMode));
                    }
                });
                submenu(
                    ui,
                    icons::command(Command::TypeValue),
                    "Drawing aids",
                    |ui| {
                        self.items(
                            ui,
                            [
                                Command::ChainArc,
                                Command::ReverseArc,
                                Command::MoreSides,
                                Command::FewerSides,
                                Command::MoreDegree,
                                Command::FewerDegree,
                            ],
                        );
                        ui.separator();
                        self.item(ui, Command::TypeValue);
                        self.choice(ui, Command::ToggleTypedDimensions);
                        self.choice(ui, Command::DrawSymmetrically);
                        self.choice(ui, Command::Section(SectionCommand::SliceSketch));
                        self.choice(ui, Command::ToggleFirstDimensionScales);
                    },
                );
            });
            submenu(
                ui,
                icons::command(Command::Construction),
                "Modify geometry",
                |ui| {
                    self.item(ui, Command::Construction);
                    self.items(ui, modifying.into_iter().map(Command::SketchTool));
                    ui.separator();
                    self.items(
                        ui,
                        [
                            Command::SplitCurve,
                            Command::BreakCurves,
                            Command::RespaceFitSplines,
                            Command::InsertSplinePoint,
                            Command::RaiseSplineDegree,
                            Command::LowerSplineDegree,
                            Command::AddTangentHandle,
                            Command::UnlinkProjection,
                        ],
                    );
                    ui.separator();
                    self.items(
                        ui,
                        [
                            Command::MoveGeometry,
                            Command::RotateGeometry,
                            Command::ScaleGeometry,
                        ],
                    );
                    ui.separator();
                    self.items(
                        ui,
                        [
                            Command::CopyGeometry,
                            Command::CutGeometry,
                            Command::PasteGeometry,
                        ],
                    );
                    ui.separator();
                    self.items(
                        ui,
                        [
                            Command::ProjectSketch,
                            Command::ProjectOutline,
                            Command::IntersectBody,
                        ],
                    );
                },
            );
            submenu(
                ui,
                icons::command(Command::SelectAll),
                "Select geometry",
                |ui| {
                    self.items(
                        ui,
                        [
                            Command::SelectAll,
                            Command::SelectFree,
                            Command::SelectOpenEnds,
                            Command::SelectRedundant,
                        ],
                    );
                    ui.separator();
                    submenu(
                        ui,
                        icons::command(Command::SketchFilter(SketchSelectionFilter::Everything)),
                        "Selection filter",
                        |ui| {
                            for filter in SketchSelectionFilter::ALL {
                                self.choice(ui, Command::SketchFilter(filter));
                            }
                        },
                    );
                },
            );
            ui.separator();

            let (dimensions, geometric): (Vec<ConstraintTool>, Vec<ConstraintTool>) =
                ConstraintTool::ALL
                    .into_iter()
                    .partition(|tool| tool.is_dimension());

            submenu(
                ui,
                icons::constraint(ConstraintTool::Coincident),
                "Constraints",
                |ui| self.items(ui, geometric.into_iter().map(Command::Constraint)),
            );
            submenu(
                ui,
                icons::constraint(ConstraintTool::Distance),
                "Dimensions",
                |ui| {
                    self.item(ui, Command::SketchTool(Tool::Dimension));
                    ui.separator();
                    self.items(ui, dimensions.into_iter().map(Command::Constraint));
                },
            );
            submenu(
                ui,
                icons::command(Command::FindRelations),
                "Constrain automatically",
                |ui| {
                    self.items(
                        ui,
                        [
                            Command::FindRelations,
                            Command::DimensionFromDatum,
                            Command::CheckSketch,
                        ],
                    );
                },
            );
        });
    }

    fn help(&mut self, ui: &mut Ui) {
        top_menu(ui, "Help", |ui| {
            self.items(
                ui,
                [
                    Command::Guide,
                    Command::Welcome,
                    Command::Palette,
                    Command::KeyboardShortcuts,
                    Command::Messages,
                    Command::About,
                ],
            );
        });
    }
}

pub fn step_title(command: Command, step: Option<&str>, available: bool) -> String {
    match step {
        Some(step) if available => format!("{} {step}", command.title()),
        _ => command.title(),
    }
}

pub fn top_menu(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui)) -> Response {
    let mut add = Some(add);

    shown_top_menu(ui, title, &mut |ui| {
        if let Some(add) = add.take() {
            add(ui);
        }
    })
}

fn shown_top_menu(ui: &mut Ui, title: &str, add: &mut dyn FnMut(&mut Ui)) -> Response {
    ui.menu_button(title, |ui| widgets::fitted_menu(ui, add))
        .response
}

pub fn submenu(ui: &mut Ui, glyph: &str, title: &str, add: impl FnOnce(&mut Ui)) {
    let mut add = Some(add);

    shown_submenu(ui, glyph, title, &mut |ui| {
        if let Some(add) = add.take() {
            add(ui);
        }
    });
}

fn shown_submenu(ui: &mut Ui, glyph: &str, title: &str, add: &mut dyn FnMut(&mut Ui)) {
    let muted = appearance::tokens(ui).text_muted;
    let submenu = ui.menu_button(
        (widgets::icon(glyph).color(muted), title.to_owned()),
        |ui| widgets::fitted_menu(ui, add),
    );

    widgets::named(submenu.response, title);
}

fn search(ui: &mut Ui, commands: &mut CommandFrame<'_>) -> Response {
    let tokens = appearance::tokens(ui);
    let content_id = Id::unique("search-commands-content");
    let content = widgets::remembered_width(ui, content_id);
    let size = vec2(SEARCH_WIDTH.max(content + 2.0 * SPACE_M), CONTROL_HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let hover = commands.with_keys(Command::Palette, "Search every command by name");

    let response = widgets::named(response, SEARCH_LABEL).on_hover_text(hover);
    let active = response.hovered() || response.is_pointer_button_down_on();
    let outline = if active {
        tokens.text_muted
    } else {
        tokens.field_border
    };

    ui.painter().rect(
        rect,
        CornerRadius::same(WIDGET_RADIUS),
        tokens.sunken,
        Stroke::new(BORDER_WIDTH, outline),
        StrokeKind::Inside,
    );

    if response.has_focus() {
        widgets::paint_focus_ring(ui, rect);
    }

    let inside = rect.shrink2(vec2(SPACE_M, 0.0));
    let mut leading = ui.new_child(
        UiBuilder::new()
            .max_rect(inside)
            .layout(Layout::left_to_right(Align::Center)),
    );

    leading.spacing_mut().item_spacing.x = SPACE_S;
    widgets::icon_label(&mut leading, icons::SEARCH, tokens.text_muted);
    leading.add(
        Label::new(RichText::new(SEARCH_LABEL).color(tokens.text_muted))
            .selectable(false)
            .wrap_mode(TextWrapMode::Extend),
    );

    let mut needed = leading.min_rect().width();

    if let Some(keys) = commands.keys(Command::Palette) {
        let (width_id, height_id) = (
            Id::unique("search-keys-width"),
            Id::unique("search-keys-height"),
        );

        let size = vec2(
            widgets::remembered_width(ui, width_id),
            widgets::remembered_width(ui, height_id),
        );
        let place =
            Rect::from_center_size(pos2(inside.right() - size.x / 2.0, inside.center().y), size);
        let mut trailing = ui.new_child(
            UiBuilder::new()
                .max_rect(place)
                .layout(Layout::left_to_right(Align::Min)),
        );

        trailing.spacing_mut().interact_size.y = 0.0;

        let caps = widgets::key_cap(&mut trailing, &keys);

        widgets::remember_width(ui, width_id, caps.rect.width());
        widgets::remember_width(ui, height_id, caps.rect.height());
        needed += SPACE_M + caps.rect.width();
    }

    widgets::remember_width(ui, content_id, needed);

    if response.clicked() {
        commands.trigger(Command::Palette);
    }
    response
}
