use std::time::Duration;

use caditor_document::{FeatureId, Progress};
use egui::{
    Align, CornerRadius, CursorIcon, Id, Label, Layout, Rect, Response, RichText, Sense, Stroke,
    StrokeKind, TextStyle, TextWrapMode, Ui, UiBuilder, WidgetText, vec2,
};

use crate::{
    appearance::{self, BORDER_WIDTH, FOCUS_WIDTH, ICON_SIZE, SPACE_S},
    commands::{Command, CommandFrame},
    constraint_remedies,
    editing::EditingCommand,
    feature_clipboard,
    feature_tree::count,
    files::{self, FileCommand, Files},
    icons,
    model::{Action, Model, Notice, NoticeAction, NoticeKind, RecomputeStatus},
    offers::Offers,
    outlining,
    panels::{Focus, PanelState},
    preferences::{Appearance, PreferenceChange, PreferencesCommand},
    queued, ribbon,
    selection::{SelectionFilter, SketchSelectionFilter},
    upload_badge,
    widgets::{self, Named, Tone},
};

pub const UP_TO_DATE: &str = "Up to date";
pub const CANCELLED: &str = "Recompute cancelled";
pub const STOPPED: &str = "Recompute stopped";
const SHOW_PROGRESS_AFTER: Duration = Duration::from_millis(150);
const PROGRESS_REFRESH: Duration = Duration::from_millis(100);
const SHOW_FEATURE_TIME_AFTER: Duration = Duration::from_secs(2);
const MIN_SELECTION_WIDTH: f32 = 120.0;
const DIVIDER_WIDTH: f32 = SPACE_S;
const NO_NOTICE: &str = "There is no notice to dismiss";
const NOT_RECOMPUTING: &str = "Nothing is being recomputed";
const RECOMPUTING_PHASE: &str = "Recomputing…";
const PREPARING_BODIES_PHASE: &str = "Preparing bodies…";
const NOT_PREPARING: &str = "No bodies are being prepared for display";
const NOT_STOPPED_PREPARING: &str = "Preparing bodies for display was not stopped";
const NOT_UPLOADING: &str = "Nothing is being loaded to the graphics card";
const NOT_STOPPED_UPLOADING: &str = "Loading to the graphics card was not stopped";
const NOTHING_FAILED: &str = "No feature has failed";
const NOTHING_WAITING: &str = "No feature is waiting for input";
const WAITING_HOVER: &str = "Show the next feature waiting for you to choose something";
pub const SHOW_MESSAGES: &str = "Show recent messages";
pub const UNDO_SWITCH: &str = "Undo";
const UNDO_SWITCH_HOVER: &str =
    "Take back what came with the switch and go back to what was being edited";
const UNDO_STEP_HOVER: &str = "Take this change back; Redo brings it again";
pub const SHOW_IN_FOLDER: &str = "Show in folder";
const SHOW_IN_FOLDER_HOVER: &str =
    "Open the folder holding the exported file, with the file chosen";
const NOTICE_ACTION_ID: &str = "status-notice-action";
const STOP_PREPARING_HOVER: &str =
    "Stop preparing bodies for display; the ones not shown yet stay hidden until Show the rest";
const STOPPED_PREPARING_HOVER: &str =
    "Preparing bodies for display was stopped; the rest stay hidden until Show the rest";
pub const SHOW_THE_REST: &str = "Show the rest";
const SHOW_THE_REST_HOVER: &str = "Prepare the hidden bodies for display and show them";

struct Hovers {
    cancel: String,
    recompute: String,
    restart: String,
    failed: String,
    waiting: String,
    messages: String,
}

impl Hovers {
    fn of(commands: &CommandFrame<'_>) -> Self {
        Self {
            cancel: commands.with_keys(
                Command::CancelRecompute,
                "Stop recomputing; features not yet recomputed stay outdated",
            ),
            recompute: commands
                .with_keys(Command::Recompute, "Bring the outdated features up to date"),
            restart: commands.with_keys(
                Command::Recompute,
                "Start recomputing again. Your model is safe.",
            ),
            failed: commands.with_keys(Command::ShowNextFailed, "Show the next failed feature"),
            waiting: commands.with_keys(Command::ShowNextWaiting, WAITING_HOVER),
            messages: commands.with_keys(Command::Messages, SHOW_MESSAGES),
        }
    }
}

struct TrailingRoom {
    id: Id,
    selection: f32,
    with_notice: bool,
}

pub struct StatusContext<'a> {
    pub uploading: bool,
    pub upload_stopped: bool,
    pub files: &'a Files,
    pub offers: &'a Offers,
    pub between: Option<&'a str>,
    pub appearance: &'a Appearance,
    pub edited: Option<FeatureId>,
    pub filter: SelectionFilter,
    pub sketch_filter: SketchSelectionFilter,
    pub lasso: bool,
    pub paint: bool,
    pub select_through: bool,
    pub isolated: Option<&'a str>,
}

pub fn show(
    ui: &mut Ui,
    model: &Model,
    context: &StatusContext<'_>,
    panels: &mut PanelState,
    commands: &mut CommandFrame<'_>,
    actions: &mut Vec<Action>,
) {
    recompute_commands(model, commands, actions);
    upload_commands(context, commands, actions);

    for (command, way) in [
        (Command::ShowNextFailed, Step::Next),
        (Command::ShowPreviousFailed, Step::Previous),
    ] {
        let failed = failed_after(model, panels.selected, way).ok_or(NOTHING_FAILED);

        if commands.invoke(command, &failed)
            && let Ok(feature) = failed
        {
            panels.request_focus(Focus::Feature(feature));
        }
    }

    for (command, way) in [
        (Command::ShowNextWaiting, Step::Next),
        (Command::ShowPreviousWaiting, Step::Previous),
    ] {
        let waiting = waiting_after(model, panels.selected, way).ok_or(NOTHING_WAITING);

        if commands.invoke(command, &waiting)
            && let Ok(feature) = waiting
        {
            panels.request_focus(Focus::Feature(feature));
        }
    }

    let dismissible = model.notice().map(|_| ()).ok_or(NO_NOTICE);

    if commands.invoke(Command::DismissNotice, &dismissible) {
        actions.push(Action::DismissNotice);
    }

    let trailing_id = Id::unique("status-trailing");
    let hovers = Hovers::of(commands);
    let frame = ribbon::bar_frame();

    let shown = egui::Panel::bottom("status")
        .frame(frame)
        .show_separator_line(false)
        .show(ui, |ui| {
            let notice_width = notice_width(ui, model);
            let mut trailing_wrapped = false;
            let mut notice_wrapped = false;

            ui.horizontal(|ui| {
                recompute_status(ui, model, panels, &hovers, actions);
                divided(ui, |ui| {
                    files::activity(ui, model, context.files, commands, actions);
                    feature_clipboard::activity(ui, model, commands, actions);
                    outlining::activity(ui, model, commands, actions);
                    queued::note(ui, model, actions);
                    upload_note(ui, context, actions);
                });

                let fixed = widgets::remembered_width(ui, trailing_id) + selection_icon_room(ui);
                let available = ui.available_width();

                trailing_wrapped = available < fixed + MIN_SELECTION_WIDTH;

                let inline_notice = notice_width.filter(|width| {
                    !trailing_wrapped && available >= fixed + MIN_SELECTION_WIDTH + width
                });

                notice_wrapped = notice_width.is_some() && inline_notice.is_none();

                if !trailing_wrapped {
                    let room = TrailingRoom {
                        id: trailing_id,
                        selection: available - fixed - inline_notice.unwrap_or(0.0),
                        with_notice: inline_notice.is_some(),
                    };

                    trailing(ui, model, context, &room, &hovers, actions);
                }
            });

            if trailing_wrapped {
                ui.horizontal(|ui| {
                    let fixed =
                        widgets::remembered_width(ui, trailing_id) + selection_icon_room(ui);
                    let room = TrailingRoom {
                        id: trailing_id,
                        selection: ui.available_width() - fixed,
                        with_notice: false,
                    };

                    trailing(ui, model, context, &room, &hovers, actions);
                });
            }

            if notice_wrapped {
                ui.horizontal(|ui| notice(ui, model, (context.edited, &hovers), actions, true));
            }
        });

    widgets::remember_height(
        ui,
        Id::unique("status-height"),
        shown.response.rect.height(),
    );
}

fn trailing(
    ui: &mut Ui,
    model: &Model,
    context: &StatusContext<'_>,
    room: &TrailingRoom,
    hovers: &Hovers,
    actions: &mut Vec<Action>,
) {
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if interface_size(ui, context.appearance, actions) {
            divider(ui);
        }

        unit(ui, model, actions);
        divider(ui);

        if context.filter != SelectionFilter::Everything {
            filter(ui, context.filter, actions);
            divider(ui);
        }

        if context.sketch_filter != SketchSelectionFilter::Everything {
            sketch_filter(ui, context.sketch_filter, actions);
            divider(ui);
        }

        if context.select_through {
            selection_mode(
                ui,
                Command::ToggleSelectThrough,
                "Select through",
                "Boxes, lassos and painting also take what lies hidden behind. Click to turn off.",
                Action::SetSelectThrough(false),
                actions,
            );
            divider(ui);
        }

        if context.paint {
            selection_mode(
                ui,
                Command::TogglePaintSelection,
                "Paint",
                "Dragging over faces selects them. Click to return to box selection.",
                Action::SetPaint(false),
                actions,
            );
            divider(ui);
        }

        if context.lasso {
            selection_mode(
                ui,
                Command::ToggleLasso,
                "Lasso",
                "Dragging in the view draws a freehand outline. Click to return to box selection.",
                Action::SetLasso(false),
                actions,
            );
            divider(ui);
        }

        if let Some(isolated) = context.isolated {
            if feature_pill(
                ui,
                Tone::Info,
                isolated,
                "Showing only the isolated body in this session. Click to show all bodies again.",
            )
            .clicked()
            {
                actions.push(Action::ExitIsolate);
            }

            divider(ui);
        }

        if let Some(size) = context.offers.size.as_deref().or(context.between) {
            let readout = ui
                .add(
                    Label::new(RichText::new(size).color(appearance::tokens(ui).text_muted))
                        .selectable(false)
                        .sense(Sense::click()),
                )
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text("Click to copy");

            if readout.clicked() {
                ui.ctx().copy_text(size.to_owned());
                actions.push(Action::Inform(Notice::info(format!("Copied {size}."))));
            }

            divider(ui);
        }

        widgets::remember_width(ui, room.id, ui.min_rect().width());
        selection(
            ui,
            &context.offers.described,
            context.offers.selected,
            room.selection,
        );

        if room.with_notice {
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                divider(ui);
                notice(ui, model, (context.edited, hovers), actions, false);
            });
        }
    });
}

fn divider(ui: &mut Ui) {
    let height = ui.text_style_height(&TextStyle::Body);
    let (rect, _) = ui.allocate_exact_size(vec2(DIVIDER_WIDTH, height), Sense::hover());
    let stroke = widgets::divider_stroke(ui);

    ui.painter().vline(rect.center().x, rect.y_range(), stroke);
}

fn divider_room(ui: &Ui) -> f32 {
    DIVIDER_WIDTH + 2.0 * ui.spacing().item_spacing.x
}

fn divided(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let spacing = ui.spacing().item_spacing.x;
    let lead = DIVIDER_WIDTH + spacing;
    let row = ui.spacing().interact_size.y;
    let origin = ui.cursor().min + vec2(lead, 0.0);

    let room = Rect::from_min_size(origin, vec2((ui.available_width() - lead).max(0.0), row));
    let mut segment = ui.new_child(
        UiBuilder::new()
            .max_rect(room)
            .layout(Layout::left_to_right(Align::Center)),
    );

    add(&mut segment);

    let drawn = segment.min_rect();

    if drawn.width() > 0.0 {
        divider(ui);
        ui.advance_cursor_after_rect(Rect::from_min_max(origin, drawn.max.max(origin)));
    }
}

fn selection_icon_room(ui: &Ui) -> f32 {
    ICON_SIZE + ui.spacing().item_spacing.x
}

fn recompute_commands(model: &Model, commands: &mut CommandFrame<'_>, actions: &mut Vec<Action>) {
    if commands.available(Command::Recompute) {
        actions.push(Action::Recompute);
    }

    if commands.available(Command::ToggleCosmeticThreads) {
        actions.push(Action::ShowThreadsAsCosmetic(
            !model.threads_shown_cosmetic(),
        ));
    }

    let running = match model.status() {
        RecomputeStatus::Running { .. } => Ok(()),

        RecomputeStatus::UpToDate | RecomputeStatus::Cancelled | RecomputeStatus::Stopped => {
            Err(NOT_RECOMPUTING)
        }
    };

    if commands.invoke(Command::CancelRecompute, &running) {
        actions.push(Action::CancelRecompute);
    }

    body_commands(model, commands, actions);
}

fn upload_commands(
    context: &StatusContext<'_>,
    commands: &mut CommandFrame<'_>,
    actions: &mut Vec<Action>,
) {
    let loading = context.uploading.then_some(()).ok_or(NOT_UPLOADING);

    if commands.invoke(Command::CancelUploading, &loading) {
        actions.push(Action::StopUploading);
    }

    let stopped = (context.upload_stopped && !context.uploading)
        .then_some(())
        .ok_or(NOT_STOPPED_UPLOADING);

    if commands.invoke(Command::ContinueUploading, &stopped) {
        actions.push(Action::ResumeUploading);
    }
}

fn upload_note(ui: &mut Ui, context: &StatusContext<'_>, actions: &mut Vec<Action>) {
    if context.uploading {
        if widgets::progress(upload_badge::TEXT)
            .cancel(upload_badge::CANCEL_HOVER)
            .show(ui)
        {
            actions.push(Action::StopUploading);
        }
    } else if context.upload_stopped {
        widgets::announced_status_pill(ui, Tone::Info, upload_badge::STOPPED)
            .on_hover_text(upload_badge::STOPPED_HOVER);

        if ui
            .add(widgets::button(upload_badge::CONTINUE))
            .on_hover_text(upload_badge::CONTINUE_HOVER)
            .clicked()
        {
            actions.push(Action::ResumeUploading);
        }
    }
}

fn body_commands(model: &Model, commands: &mut CommandFrame<'_>, actions: &mut Vec<Action>) {
    let preparing = model.bodies_preparing().map(|_| ()).ok_or(NOT_PREPARING);

    if commands.invoke(Command::CancelPreparingBodies, &preparing) {
        actions.push(Action::StopPreparingBodies);
    }

    let stopped = model
        .bodies_stopped()
        .map(|_| ())
        .ok_or(NOT_STOPPED_PREPARING);

    if commands.invoke(Command::ShowRestOfBodies, &stopped) {
        actions.push(Action::PrepareStoppedBodies);
    }
}

fn recomputing_text(progress: &Progress) -> String {
    let position = format!(
        "Recomputing {} of {}",
        (progress.done + 1).min(progress.total),
        progress.total
    );
    let Some(name) = &progress.running else {
        return format!("{position}…");
    };
    let running_for = progress.running_for();

    if running_for < SHOW_FEATURE_TIME_AFTER {
        return format!("{position}: {name}…");
    }
    format!("{position}: {name}, for {} s…", running_for.as_secs())
}

fn recompute_status(
    ui: &mut Ui,
    model: &Model,
    panels: &mut PanelState,
    hovers: &Hovers,
    actions: &mut Vec<Action>,
) {
    match model.status() {
        RecomputeStatus::Running { since } if since.elapsed() >= SHOW_PROGRESS_AFTER => {
            let text = match model.progress() {
                Some(progress) if progress.total > 0 => recomputing_text(&progress),
                Some(_) | None => RECOMPUTING_PHASE.to_owned(),
            };

            if widgets::progress(text)
                .phase(RECOMPUTING_PHASE)
                .cancel(&hovers.cancel)
                .show(ui)
            {
                actions.push(Action::CancelRecompute);
            }

            ui.ctx().request_repaint_after(PROGRESS_REFRESH);
        }

        RecomputeStatus::Running { since } => {
            ui.ctx()
                .request_repaint_after(SHOW_PROGRESS_AFTER.saturating_sub(since.elapsed()));
            summary(ui, model, panels, hovers, actions);
        }

        RecomputeStatus::UpToDate => summary(ui, model, panels, hovers, actions),

        RecomputeStatus::Cancelled => {
            widgets::announced_status_pill(ui, Tone::Warning, CANCELLED)
                .on_hover_text("Some features are outdated until the model is recomputed");

            let recompute = ui
                .add(widgets::button("Recompute"))
                .on_hover_text(&hovers.recompute);

            if recompute.clicked() {
                actions.push(Action::Recompute);
            }

            bodies_note(ui, model, actions);
            feature_pills(ui, model, panels, hovers);
        }

        RecomputeStatus::Stopped => {
            widgets::announced_status_pill(ui, Tone::Error, STOPPED)
                .on_hover_text("Recompute stopped unexpectedly. Your model is safe.");

            let restart = ui
                .add(widgets::button("Restart"))
                .on_hover_text(&hovers.restart);

            if restart.clicked() {
                actions.push(Action::Recompute);
            }

            bodies_note(ui, model, actions);
            feature_pills(ui, model, panels, hovers);
        }
    }
}

pub fn showing_bodies_text(shown: usize, bodies: usize) -> String {
    format!("Showing {shown} of {bodies} bodies")
}

fn summary(
    ui: &mut Ui,
    model: &Model,
    panels: &mut PanelState,
    hovers: &Hovers,
    actions: &mut Vec<Action>,
) {
    let partial_bodies = bodies_note(ui, model, actions);
    let tokens = appearance::tokens(ui);
    let failed = model.evaluation().failed_count();
    let waiting = model.evaluation().waiting_count();

    if failed == 0 && waiting == 0 && !partial_bodies {
        widgets::icon_label(ui, icons::UP_TO_DATE, tokens.success);
        ui.label(widgets::muted(UP_TO_DATE, ui));
    }

    feature_pills(ui, model, panels, hovers);
}

fn bodies_note(ui: &mut Ui, model: &Model, actions: &mut Vec<Action>) -> bool {
    if let Some((shown, bodies)) = model.bodies_preparing() {
        if widgets::progress(format!("{}…", showing_bodies_text(shown, bodies)))
            .phase(PREPARING_BODIES_PHASE)
            .cancel(STOP_PREPARING_HOVER)
            .show(ui)
        {
            actions.push(Action::StopPreparingBodies);
        }

        return true;
    }

    if let Some((shown, bodies)) = model.bodies_stopped() {
        widgets::announced_status_pill(ui, Tone::Info, showing_bodies_text(shown, bodies))
            .on_hover_text(STOPPED_PREPARING_HOVER);

        if ui
            .add(widgets::button(SHOW_THE_REST))
            .on_hover_text(SHOW_THE_REST_HOVER)
            .clicked()
        {
            actions.push(Action::PrepareStoppedBodies);
        }

        return true;
    }
    false
}

fn feature_pills(ui: &mut Ui, model: &Model, panels: &mut PanelState, hovers: &Hovers) {
    let failed = model.evaluation().failed_count();
    let waiting = model.evaluation().waiting_count();

    if failed > 0 {
        let text = format!("{} failed", count(failed, "feature", "features"));

        if feature_pill(ui, Tone::Error, &text, &hovers.failed).clicked()
            && let Some(feature) = failed_after(model, panels.selected, Step::Next)
        {
            panels.request_focus(Focus::Feature(feature));
        }
    }

    if waiting > 0 {
        let text = format!("{waiting} waiting");

        if feature_pill(ui, Tone::Info, &text, &hovers.waiting).clicked()
            && let Some(feature) = waiting_after(model, panels.selected, Step::Next)
        {
            panels.request_focus(Focus::Feature(feature));
        }
    }
}

fn feature_pill(ui: &mut Ui, tone: Tone, text: &str, hover: &str) -> Response {
    let tokens = appearance::tokens(ui);
    let pill = widgets::status_pill(ui, tone, text);
    let response = widgets::named(pill.interact(Sense::click()), text)
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(hover);

    widgets::announced(ui, &response, tone == Tone::Error);

    let pressed = response.is_pointer_button_down_on();

    if pressed || response.hovered() {
        let width = if pressed { FOCUS_WIDTH } else { BORDER_WIDTH };
        let radius = CornerRadius::from(response.rect.height() / 2.0);

        ui.painter().rect_stroke(
            response.rect,
            radius,
            Stroke::new(width, tone.color(&tokens)),
            StrokeKind::Inside,
        );
    }

    if response.has_focus() {
        widgets::paint_focus_ring(ui, response.rect);
    }
    response
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Next,
    Previous,
}

fn failed_after(model: &Model, current: Option<FeatureId>, way: Step) -> Option<FeatureId> {
    let failed = model.evaluation().failures().map(|(id, _)| id);
    in_tree_order(model, failed, current, way)
}

fn waiting_after(model: &Model, current: Option<FeatureId>, way: Step) -> Option<FeatureId> {
    let waiting = model.evaluation().waiting().map(|(id, _)| id);
    in_tree_order(model, waiting, current, way)
}

fn in_tree_order(
    model: &Model,
    features: impl Iterator<Item = FeatureId>,
    current: Option<FeatureId>,
    way: Step,
) -> Option<FeatureId> {
    let document = model.document();
    let mut ordered: Vec<(usize, FeatureId)> = features
        .filter_map(|id| Some((document.feature_index(id)?, id)))
        .collect();

    ordered.sort_unstable();

    let at = current.and_then(|id| document.feature_index(id));
    match (way, at) {
        (Step::Next, Some(at)) => ordered
            .iter()
            .find(|(index, _)| *index > at)
            .or(ordered.first()),
        (Step::Previous, Some(at)) => ordered
            .iter()
            .rev()
            .find(|(index, _)| *index < at)
            .or(ordered.last()),
        (Step::Next, None) => ordered.first(),
        (Step::Previous, None) => ordered.last(),
    }
    .map(|(_, id)| *id)
}

fn notice_text(ui: &Ui, notice: &Notice) -> RichText {
    match notice.kind {
        NoticeKind::Info | NoticeKind::Success | NoticeKind::Warning => RichText::new(&notice.text),
        NoticeKind::Error => RichText::new(&notice.text).color(appearance::tokens(ui).error),
    }
}

fn notice_width(ui: &Ui, model: &Model) -> Option<f32> {
    let notice = model.notice()?;
    let text = WidgetText::from(notice_text(ui, notice)).into_galley(
        ui,
        Some(TextWrapMode::Extend),
        f32::INFINITY,
        TextStyle::Body,
    );
    let icons = 3.0 * (ui.spacing().interact_size.y + ui.spacing().item_spacing.x);
    let offered = notice
        .action
        .as_ref()
        .is_some_and(|action| model.offers(action));
    let undo = if offered {
        widgets::remembered_width(ui, Id::unique(NOTICE_ACTION_ID)) + ui.spacing().item_spacing.x
    } else {
        0.0
    };
    Some(text.size().x + icons + undo + divider_room(ui))
}

fn notice(
    ui: &mut Ui,
    model: &Model,
    (edited, hovers): (Option<FeatureId>, &Hovers),
    actions: &mut Vec<Action>,
    wrap: bool,
) {
    let Some(notice) = model.notice() else {
        return;
    };
    let tone = notice.kind.tone();

    widgets::icon_label(ui, tone.icon(), tone.color(&appearance::tokens(ui)));

    let text = notice_text(ui, notice);
    let buttons_id = Id::unique("status-notice-buttons");
    let buttons = widgets::remembered_width(ui, buttons_id)
        .max(2.0 * ui.spacing().interact_size.y + ui.spacing().item_spacing.x);
    let buttons_width = buttons + ui.spacing().item_spacing.x;

    ui.scope(|ui| {
        ui.set_max_width((ui.available_width() - buttons_width).max(0.0));

        let label = Label::new(text);
        let response = ui.add(if wrap { label.wrap() } else { label.truncate() });

        widgets::announced(ui, &response, notice.kind.is_urgent());
    });

    let mut action_left = None;
    let offered = notice.action.as_ref().filter(|action| model.offers(action));

    let taken = match offered {
        Some(NoticeAction::Remedies(remedies)) => {
            let edited = edited == Some(remedies.feature());
            let button = constraint_remedies::button(ui, model, remedies, edited, actions);

            action_left = Some(button.rect.left());
            widgets::remember_width(ui, Id::unique(NOTICE_ACTION_ID), button.rect.width());
            None
        }

        Some(NoticeAction::SwitchBack(back)) => Some((
            UNDO_SWITCH,
            UNDO_SWITCH_HOVER,
            Action::Editing(EditingCommand::SwitchBack(*back)),
        )),

        Some(NoticeAction::UndoStep(back)) => {
            Some((UNDO_SWITCH, UNDO_STEP_HOVER, Action::UndoStep(*back)))
        }

        Some(NoticeAction::ShowInFolder(path)) => Some((
            SHOW_IN_FOLDER,
            SHOW_IN_FOLDER_HOVER,
            Action::File(FileCommand::ShowInFolder(path.clone())),
        )),
        None => None,
    };

    if let Some((label, hover, taken)) = taken {
        let button = ui.add(widgets::button(label)).on_hover_text(hover);

        action_left = Some(button.rect.left());
        widgets::remember_width(ui, Id::unique(NOTICE_ACTION_ID), button.rect.width());

        if button.clicked() {
            actions.push(taken);
        }
    }

    let messages = widgets::icon_button(ui, icons::command(Command::Messages), &hovers.messages);
    let dismiss = widgets::icon_button(ui, icons::CLOSE, "Dismiss");
    let left = action_left.unwrap_or(messages.rect.left());

    widgets::remember_width(ui, buttons_id, dismiss.rect.right() - left);

    if messages.clicked() {
        actions.push(Action::Preferences(PreferencesCommand::ShowMessages));
    }

    if dismiss.clicked() {
        actions.push(Action::DismissNotice);
    }
}

fn selection(ui: &mut Ui, described: &[String], selected: usize, room: f32) {
    let tokens = appearance::tokens(ui);
    let text = match (described, selected) {
        (_, 0) => RichText::new("Nothing selected").color(tokens.text_muted),
        ([only], 1) => RichText::new(only).color(tokens.text),
        _ => RichText::new(format!("{} selected", count(selected, "item", "items")))
            .color(tokens.text),
    };
    let icon_room = selection_icon_room(ui);

    let response = ui
        .scope(|ui| {
            ui.set_max_width(room.max(MIN_SELECTION_WIDTH) - icon_room);
            ui.add(Label::new(text).truncate())
        })
        .inner;
    let more = selected.saturating_sub(described.len());

    match (described, more) {
        ([], _) => {}

        ([only], 0) => {
            response.on_hover_text(only);
        }

        (listed, 0) => {
            response.on_hover_text(listed.join("\n"));
        }

        (listed, more) => {
            response.on_hover_text(format!("{}\nand {more} more", listed.join("\n")));
        }
    }

    widgets::icon_label(ui, icons::SELECTION, appearance::tokens(ui).text_muted);
}

fn filter(ui: &mut Ui, filter: SelectionFilter, actions: &mut Vec<Action>) {
    let button =
        widgets::small_button(ui, icons::command(Command::Filter(filter)), filter.status());
    let response = ui.add(Named::new(button, filter.status())).on_hover_text(
        "Clicks and the highlight keys skip everything else. Click to select anything again.",
    );

    if response.clicked() {
        actions.push(Action::Filter(SelectionFilter::Everything));
    }
}

fn selection_mode(
    ui: &mut Ui,
    command: Command,
    label: &str,
    hover: &str,
    off: Action,
    actions: &mut Vec<Action>,
) {
    let button = widgets::small_button(ui, icons::command(command), label);
    let response = ui.add(Named::new(button, label)).on_hover_text(hover);

    if response.clicked() {
        actions.push(off);
    }
}

fn sketch_filter(ui: &mut Ui, filter: SketchSelectionFilter, actions: &mut Vec<Action>) {
    let button = widgets::small_button(
        ui,
        icons::command(Command::SketchFilter(filter)),
        filter.status(),
    );
    let response = ui.add(Named::new(button, filter.status())).on_hover_text(
        "Clicks and box selection skip everything else in the sketch. Click to select anything \
         again.",
    );

    if response.clicked() {
        actions.push(Action::SketchFilter(SketchSelectionFilter::Everything));
    }
}

fn unit(ui: &mut Ui, model: &Model, actions: &mut Vec<Action>) {
    let unit = model.length_unit();
    let button = widgets::small_button(ui, icons::UNIT, unit.symbol());
    let name = format!("Length unit: {}", unit.label().to_lowercase());

    let response = ui.add(Named::new(button, name)).on_hover_text(format!(
        "Lengths are shown in {}. Click to change it in Preferences.",
        unit.label().to_lowercase()
    ));

    if response.clicked() {
        actions.push(Action::Preferences(PreferencesCommand::Show));
    }
}

fn interface_size(ui: &mut Ui, appearance: &Appearance, actions: &mut Vec<Action>) -> bool {
    if (appearance.scale - 1.0).abs() < f32::EPSILON {
        return false;
    }

    let text = format!("{:.0}%", appearance.scale * 100.0);
    let button = widgets::small_button(ui, icons::command(Command::NormalInterface), &text);
    let response = ui
        .add(Named::new(button, format!("Interface size: {text}")))
        .on_hover_text("Interface size. Click to go back to normal size.");

    if response.clicked() {
        actions.push(Action::Preferences(PreferencesCommand::Change(
            PreferenceChange::Scale(1.0),
        )));
    }
    true
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    fn progress(running: Option<&str>, started_ago: Duration) -> Progress {
        Progress {
            done: 2,
            total: 5,
            running: running.map(str::to_owned),
            since: Instant::now() - started_ago,
        }
    }

    #[test]
    fn a_recompute_names_its_feature_and_how_long_it_has_run_once_slow() {
        assert_eq!(
            recomputing_text(&progress(Some("Pocket"), Duration::ZERO)),
            "Recomputing 3 of 5: Pocket…"
        );
        assert_eq!(
            recomputing_text(&progress(Some("Pocket"), Duration::from_secs(7))),
            "Recomputing 3 of 5: Pocket, for 7 s…"
        );
        assert_eq!(
            recomputing_text(&progress(None, Duration::ZERO)),
            "Recomputing 3 of 5…"
        );
    }
}
