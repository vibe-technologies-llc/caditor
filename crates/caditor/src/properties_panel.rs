use caditor_document::FeatureId;
use egui::{Context, Id, Ui};

use crate::{
    appearance::SPACE_M,
    commands::CommandFrame,
    constraint_palette::{self, MOST_OF_THE_PANEL, Selected},
    editing::{self, EditingCommand, SketchEditing},
    feature_tree::{self, Row},
    guide::Page,
    icons,
    layout::{self, RightPanel},
    model::{Action, Model},
    panels::{PanelState, TreeContext},
    widgets::{self, PanelTitle},
};

const PANEL: RightPanel = RightPanel { id: "properties" };
pub const CLOSE: &str = "Close the properties";
pub const FINISH: &str = "Leave the sketch and close its properties";
pub const DONE: &str = "Done";
pub const CANCEL: &str = "Cancel";
pub const SHOWN_APART: &str = "Its settings are in the panel beside the 3D view.";
const DONE_HOVER: &str = "Keep the changes and close";

pub fn shown(ctx: &Context, editing: &SketchEditing) -> Option<FeatureId> {
    editing
        .solid()
        .or_else(|| {
            editing
                .active()
                .filter(|active| !active.tool.has_its_own_panel())
                .map(|active| active.feature)
        })
        .filter(|_| layout::holds_properties(ctx.content_rect().width()))
}

pub fn show(
    ui: &mut Ui,
    model: &Model,
    context: &TreeContext<'_>,
    commands: &CommandFrame<'_>,
    state: &mut PanelState,
    room: f32,
    actions: &mut Vec<Action>,
) {
    let document = model.document();
    let Some(open) = shown(ui.ctx(), context.editing) else {
        return;
    };

    let Some((index, feature)) = document
        .features()
        .enumerate()
        .find(|(_, feature)| feature.id() == open)
    else {
        return;
    };

    let row = Row::of(ui, document, context, feature, index);
    let page = Page::of_feature(&feature.kind);
    let sketching = context.editing.feature() == Some(open);
    let leave = if sketching {
        EditingCommand::Finish
    } else {
        EditingCommand::CloseSolid
    };

    let title = PanelTitle {
        glyph: icons::feature(&feature.kind),
        title: &feature.name,
        close: if sketching { FINISH } else { CLOSE },
        help: Some(&page),
    };

    let panel = widgets::side_panel_parts(
        ui,
        room,
        PANEL,
        &title,
        |_| {},
        |ui| {
            let drawing = context.editing.active().filter(|_| sketching);
            let most = ui.available_height() * MOST_OF_THE_PANEL;

            let pressed = widgets::panel_footer(ui, PANEL.id, |ui| {
                let Some((active, sketch)) = drawing.zip(feature.kind.sketch()) else {
                    return footer(ui, &row);
                };

                state.line_ends.refresh(open, model.revision(), sketch);

                let selected = Selected::of(context.selection, open, sketch, &state.line_ends);

                constraint_palette::show(ui, commands, &selected, active.construction, most, state);
                widgets::remember_height(
                    ui,
                    Id::unique("constrain card height"),
                    ui.min_rect().height(),
                );
                None
            });

            widgets::panel_scroll(ui, (PANEL.id, open), |ui| {
                if feature_tree::calls_out(model, open) {
                    feature_tree::callouts(ui, model, state, actions, &row);
                    ui.add_space(SPACE_M);
                }

                if sketching {
                    feature_tree::sketch_state(ui, model, state, feature, true);
                    ui.add_space(SPACE_M);
                }

                feature_tree::settings(ui, model, state, actions, &row);
            });
            pressed
        },
    );
    let command = panel.inner.or(panel.closed.then_some(leave));

    actions.extend(command.map(Action::Editing));
}

fn footer(ui: &mut Ui, row: &Row<'_>) -> Option<EditingCommand> {
    widgets::footer(ui, |ui| {
        let done = ui
            .add(widgets::primary_button(ui, DONE))
            .on_hover_text(DONE_HOVER)
            .clicked();
        let cancelled = row.opened.is_some_and(|opened| {
            ui.add(widgets::button(CANCEL))
                .on_hover_text(editing::cancel_title(&row.feature.name, opened.added))
                .clicked()
        });
        match (done, cancelled) {
            (true, _) => Some(EditingCommand::CloseSolid),
            (false, true) => Some(EditingCommand::CancelSolid),
            (false, false) => None,
        }
    })
}
