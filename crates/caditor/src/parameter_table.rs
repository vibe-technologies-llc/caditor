use std::{borrow::Cow, collections::BTreeSet, fmt::Display};

use caditor_document::{
    Document, Edit, EditError, MAX_PARAMETER_NOTE_CHARS, Parameter, ParameterOwner, ParameterUser,
    Transaction,
};
use caditor_expression::{Expression, ParameterId, check_name};
use egui::{
    Align, Align2, Grid, Id, InnerResponse, Label, Layout, Rect, RichText, Role, Sides, TextEdit,
    TextStyle, TextWrapMode, Ui, UiBuilder, Vec2, WidgetText, vec2,
};

use crate::{
    appearance::{self, CONTROL_HEIGHT, SPACE_M, SPACE_S, SPACE_XS},
    commands::{Command, CommandFrame, Reason},
    completion,
    field::{self, CheckError, ExpressionError, Problem},
    icons,
    model::{Action, Model, Notice},
    panels::{Focus, PanelState},
    preferences::PreferencesCommand,
    tree_row,
    widgets::{self, DialogWidth},
};

pub const ADD_LABEL: &str = "Add parameter";
pub const NONE_YET: &str = "The model has no parameters yet. A parameter is a named value, such as \
     width = 40 mm, that any size or dimension can use by name. Typing depth = 20 mm in a \
     dimension or a feature's field names that value too.";
const ADD_HOVER: &str = "Add a named value and type its name";
pub const MODEL_PARAMETERS: &str = "Model parameters";
const MODEL_PARAMETERS_EXPLANATION: &str = "Dimensions and feature values given a name by typing \
                                            name = value in their field. Other expressions use \
                                            them by that name.";
const OWNER_GONE: &str = "Its dimension or feature was deleted";
pub const INSERT_HINT: &str = "Click to put its name in the field being edited";
const COLUMNS: usize = 4;
const FIRST_CAPTION: &str = "Name";
const OTHER_CAPTIONS: [&str; 2] = ["Expression", "Value"];
const OWN_TABLE: TableName = TableName {
    id: "parameters",
    spoken: "Parameters",
};
const NAMED_TABLE: TableName = TableName {
    id: "model-parameters",
    spoken: MODEL_PARAMETERS,
};
const SPACING: Vec2 = vec2(SPACE_M, SPACE_S);
const VALUE_WIDTH: f32 = 64.0;
const FIELD_MARGIN: f32 = SPACE_M;
const SLACK: f32 = SPACE_XS;
const NAME_SHARE: f32 = 0.5;
const LONGEST_NAME_SHARE: f32 = 0.6;
const MIN_NAME_WIDTH: f32 = 48.0;
const MIN_VALUE_WIDTH: f32 = 32.0;
const ELLIPSIS: &str = "…";
const MIN_EXPRESSION_WIDTH: f32 = 64.0;
const LEAST_EXPRESSION_WIDTH: f32 = 40.0;
const MAX_NAMED_USERS: usize = 4;
const MAX_LISTED_USERS: usize = 12;
pub const USED_BY: &str = "Used by";
const NEW_PARAMETER_NAME: &str = "parameter";
const NEW_PARAMETER_MILLIMETRES: f64 = 10.0;
pub const MOVE_UP_LABEL: &str = "Move up";
pub const MOVE_DOWN_LABEL: &str = "Move down";
pub const SAVE_NOTE_LABEL: &str = "Save note";
const CANCEL_NOTE_LABEL: &str = "Cancel";
const NOTE_FIELD: &str = "parameter-note-field";
const NOTE_ROWS: usize = 4;
const FILTER_FROM_PARAMETERS: usize = 6;
const FILTER_FIELD: &str = "parameter-filter";
pub const FILTER_HINT: &str = "Filter parameters by name, expression or owner";
const NO_MATCH: &str = "No parameter matches the filter.";
pub const CLEAR_FILTER_LABEL: &str = "Clear the filter";
const DELETE_UNUSED_HOVER: &str = "Delete every parameter nothing refers to, in one change that \
                                   Undo takes back";
const MAX_NAMED_DELETED: usize = 4;
const NOTE_EXPLANATION: &str = "What the parameter is for, where its value comes from, or what \
                                to keep in mind when changing it. It shows when hovering the \
                                note icon beside its value. Leave it empty to remove the note.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("Click or tab into a parameter's name or expression in the Parameters section first")]
pub struct NoParameterChosen;

impl Reason for NoParameterChosen {
    fn reason(&self) -> Cow<'static, str> {
        Cow::Owned(self.to_string())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum MoveError {
    #[error(transparent)]
    Unchosen(#[from] NoParameterChosen),
    #[error("{name} is already the first {kind}")]
    First { name: String, kind: &'static str },
    #[error("{name} is already the last {kind}")]
    Last { name: String, kind: &'static str },
}

impl Reason for MoveError {
    fn reason(&self) -> Cow<'static, str> {
        Cow::Owned(self.to_string())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum UnusedError {
    #[error("The model has no parameters")]
    NoParameters,
    #[error(
        "Every parameter is in use: a dimension, a feature or another parameter refers to each one"
    )]
    AllUsed,
}

impl Reason for UnusedError {
    fn reason(&self) -> Cow<'static, str> {
        Cow::Owned(self.to_string())
    }
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
enum ValueEditError {
    #[error(
        "{parameter} is the reading of {measurement}, taken again on every recompute; change the \
         model to change it"
    )]
    MeasuredReading {
        parameter: String,
        measurement: String,
    },
    #[error(transparent)]
    Expression(#[from] ExpressionError),
    #[error(transparent)]
    Rejected(#[from] CheckError),
}

pub fn show(ui: &mut Ui, model: &Model, state: &mut PanelState, actions: &mut Vec<Action>) {
    let document = model.document();

    if document.parameters().is_empty() {
        widgets::empty_state(ui, icons::PARAMETERS, NONE_YET, |ui| {
            let button = widgets::small_button(ui, icons::ADD, ADD_LABEL);

            if ui.add(button).on_hover_text(ADD_HOVER).clicked() {
                add(model, state, actions);
            }
        });
        return;
    }

    let query = filter_field(ui, state, document.parameters().len());
    let widths = FieldWidths::fitting(
        ui.available_width(),
        CONTROL_HEIGHT,
        Content::measure(ui, model, state),
    );
    let (named, own): (Vec<&Parameter>, Vec<&Parameter>) = document
        .parameters()
        .iter()
        .filter(|parameter| kept_by_filter(ui, document, state, parameter, &query))
        .partition(|parameter| parameter.is_model_parameter());

    if own.is_empty() && named.is_empty() {
        widgets::empty_state(ui, icons::SEARCH, NO_MATCH, |ui| {
            let button = widgets::small_button(ui, icons::CLOSE, CLEAR_FILTER_LABEL);

            if ui.add(button).clicked() {
                state.parameter_filter.clear();
            }
        });
        return;
    }

    if !query.is_empty() {
        let matched = own.len() + named.len();
        let count = document.parameters().len();

        ui.add(Label::new(widgets::muted(format!("{matched} of {count}"), ui)).wrap());
        ui.add_space(SPACE_XS);
    }

    if !own.is_empty() {
        table(ui, OWN_TABLE, model, state, actions, &own, widths);
    }

    if !named.is_empty() {
        if !own.is_empty() {
            ui.add_space(SPACE_M);
        }

        ui.label(widgets::strong(MODEL_PARAMETERS))
            .on_hover_text(MODEL_PARAMETERS_EXPLANATION);
        table(ui, NAMED_TABLE, model, state, actions, &named, widths);
    }

    delete_unused_button(ui, model, state, actions);
}

fn filter_field(ui: &mut Ui, state: &mut PanelState, count: usize) -> String {
    let id = Id::unique(FILTER_FIELD);
    let focused = ui.memory(|memory| memory.has_focus(id));

    if count < FILTER_FROM_PARAMETERS && state.parameter_filter.is_empty() && !focused {
        return String::new();
    }

    let has_text = !state.parameter_filter.is_empty();
    let (escaped, clicked_clear) = Sides::new().shrink_left().show(
        ui,
        |ui| {
            let muted = appearance::tokens(ui).text_muted;

            widgets::icon_label(ui, icons::SEARCH, muted);

            let field = widgets::text_field(ui, |ui| {
                widgets::spoken_as(
                    ui.add(
                        TextEdit::singleline(&mut state.parameter_filter)
                            .id(id)
                            .hint_text(FILTER_HINT)
                            .desired_width(f32::INFINITY),
                    ),
                    FILTER_HINT,
                )
            });
            has_text && widgets::escape_cancels(ui, &field)
        },
        |ui| has_text && widgets::icon_button(ui, icons::CLOSE, CLEAR_FILTER_LABEL).clicked(),
    );

    if escaped || clicked_clear {
        state.parameter_filter.clear();
    }

    ui.add_space(SPACE_XS);
    state.parameter_filter.trim().to_lowercase()
}

fn kept_by_filter(
    ui: &Ui,
    document: &Document,
    state: &PanelState,
    parameter: &Parameter,
    query: &str,
) -> bool {
    let id = parameter.id();
    let fields = [Focus::ParameterName(id), Focus::ParameterValue(id)];
    let matches = |text: &str| text.to_lowercase().contains(query);
    query.is_empty()
        || matches(&parameter.name)
        || matches(&document.expression_text(&parameter.expression))
        || parameter
            .owner
            .as_ref()
            .and_then(|owner| document.owner_text(owner))
            .is_some_and(|owner| matches(&owner))
        || fields.into_iter().any(|focus| {
            state.wants_focus(focus) || ui.memory(|memory| memory.has_focus(focus.field_id()))
        })
}

pub(crate) struct UnusedDeletion {
    transaction: Transaction,
    names: Vec<String>,
}

impl UnusedDeletion {
    pub(crate) fn of(
        document: &Document,
        used: &BTreeSet<ParameterId>,
    ) -> Result<Self, UnusedError> {
        if document.parameters().is_empty() {
            return Err(UnusedError::NoParameters);
        }

        let unused: Vec<&Parameter> = document
            .parameters()
            .iter()
            .filter(|parameter| !used.contains(&parameter.id()))
            .collect();

        if unused.is_empty() {
            return Err(UnusedError::AllUsed);
        }

        let names: Vec<String> = unused
            .iter()
            .map(|parameter| parameter.name.clone())
            .collect();
        let edits = unused
            .iter()
            .map(|parameter| Edit::RemoveParameter { id: parameter.id() })
            .collect();
        Ok(Self {
            transaction: Transaction::new(delete_unused_label(names.len()), edits),
            names,
        })
    }

    pub(crate) fn perform(self, document: &Document, actions: &mut Vec<Action>) {
        if let Err(error) = document.check(&self.transaction) {
            actions.push(Action::Inform(Notice::warning(format!(
                "The unused parameters could not be deleted: {error}."
            ))));
            return;
        }

        let count = self.names.len();
        let named: Vec<&str> = self
            .names
            .iter()
            .take(MAX_NAMED_DELETED)
            .map(String::as_str)
            .collect();
        let more = count.saturating_sub(MAX_NAMED_DELETED);
        let listed = match (named.split_last(), more) {
            (Some((only, [])), 0) => (*only).to_owned(),
            (Some((last, first)), 0) => format!("{} and {last}", first.join(", ")),
            (_, more) => format!("{} and {more} more", named.join(", ")),
        };
        let what = if count == 1 {
            "the unused parameter"
        } else {
            "the unused parameters"
        };

        actions.push(Action::Apply(self.transaction));
        actions.push(Action::Inform(Notice::info(format!(
            "Deleted {what} {listed}. Undo brings them back."
        ))));
    }
}

pub fn delete_unused_label(count: usize) -> String {
    if count == 1 {
        "Delete 1 unused parameter".to_owned()
    } else {
        format!("Delete {count} unused parameters")
    }
}

fn delete_unused_button(
    ui: &mut Ui,
    model: &Model,
    state: &mut PanelState,
    actions: &mut Vec<Action>,
) {
    let document = model.document();
    let Ok(deletion) = UnusedDeletion::of(document, state.parameter_uses.of(model)) else {
        return;
    };

    ui.add_space(SPACE_S);

    let label = delete_unused_label(deletion.names.len());
    let button = widgets::small_button(ui, icons::command(Command::DeleteUnusedParameters), &label);

    if ui.add(button).on_hover_text(DELETE_UNUSED_HOVER).clicked() {
        deletion.perform(document, actions);
    }
}

#[derive(Clone, Copy)]
struct TableName {
    id: &'static str,
    spoken: &'static str,
}

#[derive(Clone, Copy)]
struct Place {
    row: usize,
    column: usize,
}

#[derive(Clone, Copy)]
enum Kind {
    Data,
    Header(&'static str),
}

fn cell<R>(
    ui: &mut Ui,
    kind: Kind,
    parent: Option<Id>,
    place: Place,
    add: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<R> {
    let builder = match kind {
        Kind::Data => UiBuilder::new().accessibility_role(Role::Cell),
        Kind::Header(caption) => UiBuilder::new()
            .accessibility_role(Role::ColumnHeader)
            .accessibility_label(caption),
    };
    let builder = match parent {
        Some(parent) => builder.accessibility_parent(parent),
        None => builder,
    };
    let scope = ui.scope_builder(builder, add);

    ui.ctx().accesskit_node_builder(scope.response.id, |node| {
        node.set_row_index(place.row);
        node.set_column_index(place.column);
    });
    scope
}

fn first_cell<R>(ui: &mut Ui, kind: Kind, row: usize, add: impl FnOnce(&mut Ui) -> R) -> (R, Id) {
    let scope = ui.scope_builder(UiBuilder::new().accessibility_role(Role::Row), |ui| {
        cell(ui, kind, None, Place { row, column: 0 }, add).inner
    });

    ui.ctx().accesskit_node_builder(scope.response.id, |node| {
        node.set_row_index(row);
    });
    (scope.inner, scope.response.id)
}

fn table(
    ui: &mut Ui,
    name: TableName,
    model: &Model,
    state: &mut PanelState,
    actions: &mut Vec<Action>,
    parameters: &[&Parameter],
    widths: FieldWidths,
) {
    let right = ui.cursor().min.x + ui.available_width();
    let scope = ui.scope_builder(
        UiBuilder::new()
            .accessibility_role(Role::Table)
            .accessibility_label(name.spoken),
        |ui| {
            Grid::new(name.id)
                .num_columns(COLUMNS)
                .striped(true)
                .spacing(SPACING)
                .show(ui, |ui| {
                    let mut row_index = 0;

                    let (_, header) =
                        first_cell(ui, Kind::Header(FIRST_CAPTION), row_index, |ui| {
                            widgets::column_caption(ui, FIRST_CAPTION);
                        });

                    for (column, caption) in OTHER_CAPTIONS.into_iter().enumerate() {
                        let place = Place {
                            row: row_index,
                            column: column + 1,
                        };

                        cell(ui, Kind::Header(caption), Some(header), place, |ui| {
                            widgets::column_caption(ui, caption);
                        });
                    }

                    ui.end_row();

                    for parameter in parameters {
                        row_index += 1;

                        let error = row(ui, model, state, actions, parameter, (widths, row_index));

                        ui.end_row();

                        if let Some(owner) = &parameter.owner {
                            row_index += 1;
                            owner_row(
                                ui,
                                model.document(),
                                state,
                                (parameter, owner),
                                (right, row_index),
                            );
                        }

                        if let Some(problem) = error {
                            row_index += 1;
                            refusal_row(ui, &problem, (right, row_index));
                        }
                    }
                    row_index + 1
                })
                .inner
        },
    );

    ui.ctx().accesskit_node_builder(scope.response.id, |node| {
        node.set_row_count(scope.inner);
        node.set_column_count(COLUMNS);
    });
}

fn refusal_row(ui: &mut Ui, problem: &Problem, (right, row_index): (f32, usize)) {
    first_cell(ui, Kind::Data, row_index, |ui| {
        spanning(ui, right, |ui| problem.show(ui));
    });
    ui.end_row();
}

fn spanning<R>(ui: &mut Ui, right: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let top_left = ui.cursor().min;
    let room = Rect::from_min_max(
        top_left,
        egui::pos2(
            right.max(top_left.x),
            top_left.y + ui.ctx().content_rect().height(),
        ),
    );
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(room)
            .layout(Layout::top_down(Align::Min)),
    );

    let inner = add(&mut child);

    ui.allocate_space(vec2(0.0, child.min_rect().height()));
    inner
}

fn owner_row(
    ui: &mut Ui,
    document: &Document,
    state: &mut PanelState,
    (parameter, owner): (&Parameter, &ParameterOwner),
    (right, row_index): (f32, usize),
) {
    first_cell(ui, Kind::Data, row_index, |ui| {
        spanning(ui, right, |ui| match document.owner_text(owner) {
            Some(text) => {
                let hover = format!(
                    "{} is the value of {text}. Edit it here, or in its field as {} = value. \
                     Click to go to it.",
                    parameter.name, parameter.name
                );

                if widgets::truncated_link(ui, &text)
                    .on_hover_text(hover)
                    .clicked()
                {
                    go_to_owner(state, owner);
                }
            }

            None => {
                let hover = format!(
                    "{}. {} is kept as a value of its own.",
                    OWNER_GONE, parameter.name
                );

                ui.add(Label::new(widgets::muted(OWNER_GONE, ui)).truncate())
                    .on_hover_text(hover);
            }
        });
    });
    ui.end_row();
}

fn go_to_owner(state: &mut PanelState, owner: &ParameterOwner) {
    let feature = owner.feature();

    state.choose_only(feature);
    state.reveal(feature);
    state.request_focus(match *owner {
        ParameterOwner::Feature { feature, .. } => Focus::Feature(feature),
        ParameterOwner::Dimension { sketch, constraint } => Focus::Dimension {
            feature: sketch,
            constraint,
        },
    });
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Content {
    longest_name: f32,
    widest_expression: f32,
    widest_value: f32,
}

impl Content {
    fn measure(ui: &Ui, model: &Model, state: &mut PanelState) -> Self {
        let document = model.document();
        let units = model.units();
        let slot = text_width(ui, widgets::icon(icons::UNUSED)) + ui.spacing().item_spacing.x;
        let used = state.parameter_uses.of(model);
        let mut content = Self {
            longest_name: 0.0,
            widest_expression: 0.0,
            widest_value: 0.0,
        };

        for parameter in document.parameters() {
            let id = parameter.id();
            let name = text_width(ui, RichText::new(&parameter.name));
            let icons = f32::from(u8::from(!used.contains(&id)))
                + f32::from(u8::from(!parameter.note.is_empty()));
            let value = match model.parameters().get(id) {
                Some(Ok(value)) => text_width(ui, RichText::new(units.show(*value))),
                _ => slot,
            };
            let expression = text_width(
                ui,
                RichText::new(document.expression_text(&parameter.expression)),
            );

            content.longest_name = content.longest_name.max(name + field::text_inset());
            content.widest_expression = content
                .widest_expression
                .max(expression + field::text_inset());
            content.widest_value = content.widest_value.max(value + icons * slot);
        }
        content
    }
}

fn text_width(ui: &Ui, text: RichText) -> f32 {
    WidgetText::from(text)
        .into_galley(
            ui,
            Some(TextWrapMode::Extend),
            f32::INFINITY,
            TextStyle::Body,
        )
        .size()
        .x
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct FieldWidths {
    name: f32,
    expression: f32,
    value: f32,
}

impl FieldWidths {
    fn fitting(available: f32, delete: f32, content: Content) -> Self {
        let value = content.widest_value.clamp(MIN_VALUE_WIDTH, VALUE_WIDTH);
        let gaps = (COLUMNS - 1) as f32 * SPACING.x;

        let fields = available - value - delete - gaps - 2.0 * FIELD_MARGIN - SLACK;
        let expression_floor = content
            .widest_expression
            .clamp(LEAST_EXPRESSION_WIDTH, MIN_EXPRESSION_WIDTH);

        let cap = (fields * LONGEST_NAME_SHARE)
            .min(fields - expression_floor)
            .max(fields * NAME_SHARE);
        let name = content
            .longest_name
            .max(fields * NAME_SHARE)
            .min(cap)
            .max(MIN_NAME_WIDTH);
        Self {
            name,
            expression: (fields - name).max(expression_floor),
            value,
        }
    }
}

fn ellipsize_clipped_name(ui: &Ui, response: &egui::Response, name: &str) -> bool {
    if ui.memory(|memory| memory.has_focus(response.id)) {
        return false;
    }

    let inner = response.rect.width() - field::text_margins();

    if text_width(ui, RichText::new(name)) <= inner {
        return false;
    }

    let ellipsis = text_width(ui, RichText::new(ELLIPSIS));
    let covered = Rect::from_min_max(
        egui::pos2(
            response.rect.right() - ellipsis - field::text_inset() / 2.0,
            response.rect.top() + 1.0,
        ),
        response.rect.right_bottom() - vec2(1.0, 1.0),
    );
    let painter = ui.painter();

    painter.rect_filled(covered, 0.0, ui.visuals().extreme_bg_color);
    painter.text(
        covered.right_center() - vec2(field::text_inset() / 2.0, 0.0),
        Align2::RIGHT_CENTER,
        ELLIPSIS,
        TextStyle::Body.resolve(ui.style()),
        ui.visuals().text_color(),
    );
    true
}

pub fn add(model: &Model, state: &mut PanelState, actions: &mut Vec<Action>) {
    let expression = model
        .length_unit()
        .default_length(NEW_PARAMETER_MILLIMETRES);

    add_with(model, state, actions, NEW_PARAMETER_NAME, expression);
}

pub fn add_with(
    model: &Model,
    state: &mut PanelState,
    actions: &mut Vec<Action>,
    stem: &str,
    expression: Expression,
) -> String {
    let document = model.document();
    let name = unused_name(document, stem);
    let mut transaction = document.transaction(format!("Add {name}"));

    let id = transaction.add_parameter(name.clone(), expression);

    actions.push(Action::Apply(transaction.finish()));
    state.request_focus(Focus::ParameterName(id));
    name
}

fn row(
    ui: &mut Ui,
    model: &Model,
    state: &mut PanelState,
    actions: &mut Vec<Action>,
    parameter: &Parameter,
    (widths, row_index): (FieldWidths, usize),
) -> Option<Problem> {
    let document = model.document();
    let id = parameter.id();

    let name_focus = Focus::ParameterName(id);
    let (name, row_id) = first_cell(ui, Kind::Data, row_index, |ui| {
        field::commit_field(
            ui,
            name_focus.field_id(),
            &parameter.name,
            widths.name,
            state.wants_focus(name_focus),
            |text| {
                field::checked::<field::CheckError>(
                    document,
                    Transaction::single(
                        format!("Rename {}", parameter.name),
                        Edit::RenameParameter {
                            id,
                            name: text.to_owned(),
                        },
                    ),
                )
            },
        )
    });
    let place = |column| Place {
        row: row_index,
        column,
    };
    let value_focus = Focus::ParameterValue(id);
    let measured_by = document
        .measurement_of(id)
        .map(|feature| feature.name.clone());
    let expression_text = match (&measured_by, model.parameters().get(id)) {
        (Some(_), Some(Ok(value))) => model.units().show(*value),
        _ => document.expression_text(&parameter.expression),
    };

    completion::editing_parameter(ui, value_focus.field_id(), id);

    let enter = |text: &str| -> Result<_, ValueEditError> {
        if let Some(measurement) = &measured_by {
            return Err(ValueEditError::MeasuredReading {
                parameter: parameter.name.clone(),
                measurement: measurement.clone(),
            });
        }

        let current = match model.parameters().get(id) {
            Some(Ok(value)) => Some(value.dimension),
            _ => None,
        };
        let expression = field::parameter_expression(
            document,
            model.parameters(),
            text,
            current,
            model.units(),
        )?;
        field::checked(
            document,
            Transaction::single(
                format!("Edit {}", parameter.name),
                Edit::SetParameterExpression { id, expression },
            ),
        )
    };
    let expression = cell(ui, Kind::Data, Some(row_id), place(1), |ui| {
        field::value_field(
            ui,
            value_focus.field_id(),
            &expression_text,
            widths.expression,
            state.wants_focus(value_focus),
            enter,
        )
    })
    .inner;

    let problem = expression.problem(ui, document, enter);

    if ellipsize_clipped_name(ui, &name.response, &parameter.name) {
        name.response.clone().on_hover_text(&parameter.name);
    }

    if expression.typing.is_none()
        && ellipsize_clipped_name(ui, &expression.response, &expression_text)
    {
        expression.response.clone().on_hover_text(&expression_text);
    }

    state.focus_reached(name_focus, name.response.has_focus());
    state.focus_reached(value_focus, expression.response.has_focus());

    if name.response.has_focus() || expression.response.has_focus() {
        state.parameter = Some(id);
    }

    for transaction in [name.committed, expression.committed].into_iter().flatten() {
        actions.push(Action::Apply(transaction));
    }

    let used = state.parameter_uses.of(model).contains(&id);

    for field in [&name.response, &expression.response] {
        field.context_menu(|ui| {
            widgets::fitted_menu(ui, |ui| {
                row_menu(ui, document, state, actions, parameter, used);
            });
        });
    }

    let insertable = insertable_into_focused(ui, document, id);
    let value_cell = cell(ui, Kind::Data, Some(row_id), place(2), |ui| {
        ui.set_width(widths.value);
        ui.horizontal(|ui| match model.parameters().get(id) {
            Some(Ok(value)) => {
                if !used {
                    let color = appearance::tokens(ui).text_muted;

                    widgets::described_icon(ui, icons::UNUSED, color, &unused(&parameter.name));
                }

                note_icon(ui, parameter);

                let shown = model.units().show(*value);

                ui.add(Label::new(widgets::muted(&shown, ui)).truncate())
                    .on_hover_ui(|ui| {
                        ui.label(&shown);
                        ui.label(used_by(&document.parameter_users(id)));

                        if insertable {
                            ui.label(INSERT_HINT);
                        }
                    });
            }

            Some(Err(error)) => {
                note_icon(ui, parameter);

                let color = ui.visuals().error_fg_color;

                widgets::described_icon(
                    ui,
                    icons::FAILED,
                    color,
                    &format!(
                        "{} cannot be evaluated: {error}. Edit its expression.",
                        parameter.name
                    ),
                );
            }

            None => {}
        });
    });

    if insertable && ui.rect_contains_pointer(value_cell.response.rect) {
        completion::offer_insertion(ui.ctx(), parameter.name.clone());
    }

    let band = Rect::from_x_y_ranges(
        ui.clip_rect().x_range(),
        name.response.rect.expand(SPACING.y / 2.0).y_range(),
    );
    let hovered = ui.rect_contains_pointer(band);

    cell(ui, Kind::Data, Some(row_id), place(3), |ui| {
        delete_button(ui, document, actions, parameter, hovered, used);
    });
    name.error
        .or(expression.error)
        .map(Problem::Wrong)
        .or(problem)
}

fn insertable_into_focused(ui: &Ui, document: &Document, parameter: ParameterId) -> bool {
    let Some(focused) = field::focused_value_field(ui) else {
        return false;
    };
    let editing = document
        .parameters()
        .iter()
        .map(Parameter::id)
        .find(|other| Focus::ParameterValue(*other).field_id() == focused);
    match (editing, completion::available(ui.ctx())) {
        (Some(target), Some(completions)) => !completions.forms_cycle(target, parameter),
        (Some(target), None) => target != parameter,
        (None, _) => true,
    }
}

fn note_icon(ui: &mut Ui, parameter: &Parameter) {
    if parameter.note.is_empty() {
        return;
    }

    let color = appearance::tokens(ui).text_muted;

    widgets::described_icon(
        ui,
        icons::NOTE,
        color,
        &format!("Note on {}: {}", parameter.name, parameter.note),
    );
}

fn row_menu(
    ui: &mut Ui,
    document: &Document,
    state: &mut PanelState,
    actions: &mut Vec<Action>,
    parameter: &Parameter,
    used: bool,
) {
    for direction in Direction::BOTH {
        let moving = direction.transaction(document, parameter);

        if menu_entry(ui, direction.glyph(), direction.label(), &moving)
            && let Ok(transaction) = moving
        {
            actions.push(Action::Apply(transaction));
        }
    }

    let note_label = if parameter.note.is_empty() {
        "Add a note…"
    } else {
        "Edit the note…"
    };

    if widgets::menu_item(ui, icons::EDIT_NOTE, note_label, None).clicked() {
        state.noting = Some(NoteDraft::of(parameter));
        ui.close();
    }

    if used {
        users_menu(ui, document, state, actions, parameter);
    }

    ui.separator();

    let deletion = Deletion::of(document, parameter, used);
    let response = widgets::menu_item(ui, icons::DELETE, &deletion.label(), None)
        .on_hover_text(deletion.hint(document));

    if response.clicked() {
        deletion.perform(document, actions);
        ui.close();
    }
}

fn users_menu(
    ui: &mut Ui,
    document: &Document,
    state: &mut PanelState,
    actions: &mut Vec<Action>,
    parameter: &Parameter,
) {
    let users = document.parameter_user_ids(parameter.id());

    ui.separator();
    ui.label(widgets::muted(USED_BY, ui));

    for user in users.iter().take(MAX_LISTED_USERS) {
        let (glyph, name, focus) = match *user {
            ParameterUser::Parameter(id) => (
                icons::PARAMETERS,
                document.parameter_name(id).unwrap_or_default().to_owned(),
                Some(Focus::ParameterValue(id)),
            ),
            ParameterUser::Feature(id) => match document.feature(id) {
                Some(feature) => (
                    icons::feature(&feature.kind),
                    feature.name.clone(),
                    Some(Focus::Feature(id)),
                ),
                None => continue,
            },

            ParameterUser::Configuration(_) | ParameterUser::Configurations => {
                match document.configuration_user_name(*user) {
                    Some(name) => (icons::command(Command::Configurations), name, None),
                    None => continue,
                }
            }

            ParameterUser::Drawing(_) => match document.drawing_user_name(*user) {
                Some(name) => (icons::command(Command::Drawings), name, None),
                None => continue,
            },
        };

        let response = widgets::menu_item(ui, glyph, &name, None)
            .on_hover_text(format!("Go to {name}, which uses {}", parameter.name));

        if response.clicked() {
            match focus {
                Some(focus) => {
                    if let Focus::Feature(id) = focus {
                        state.choose_only(id);
                        state.reveal(id);
                    }

                    state.request_focus(focus);
                }

                None => match *user {
                    ParameterUser::Drawing(drawing) => state.shown_drawing = Some(drawing),

                    ParameterUser::Parameter(_)
                    | ParameterUser::Feature(_)
                    | ParameterUser::Configuration(_)
                    | ParameterUser::Configurations => {
                        actions.push(Action::Preferences(PreferencesCommand::ShowConfigurations));
                    }
                },
            }

            ui.close();
        }
    }

    let more = users.len().saturating_sub(MAX_LISTED_USERS);

    if more > 0 {
        ui.label(widgets::muted(format!("and {more} more"), ui));
    }
}

fn menu_entry<T, E: Display>(
    ui: &mut Ui,
    glyph: &str,
    label: &str,
    outcome: &Result<T, E>,
) -> bool {
    let response = ui
        .add_enabled_ui(outcome.is_ok(), |ui| {
            widgets::menu_item(ui, glyph, label, None)
        })
        .inner;
    let response = match outcome {
        Err(reason) => response.on_disabled_hover_text(reason.to_string()),
        Ok(_) => response,
    };
    let clicked = response.clicked();

    if clicked {
        ui.close();
    }
    clicked
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Direction {
    Up,
    Down,
}

impl Direction {
    const BOTH: [Self; 2] = [Self::Up, Self::Down];

    fn label(self) -> &'static str {
        match self {
            Self::Up => MOVE_UP_LABEL,
            Self::Down => MOVE_DOWN_LABEL,
        }
    }

    fn glyph(self) -> &'static str {
        match self {
            Self::Up => icons::MOVE_UP,
            Self::Down => icons::MOVE_DOWN,
        }
    }

    fn command(self) -> Command {
        match self {
            Self::Up => Command::MoveParameterUp,
            Self::Down => Command::MoveParameterDown,
        }
    }

    fn transaction(
        self,
        document: &Document,
        parameter: &Parameter,
    ) -> Result<Transaction, MoveError> {
        let id = parameter.id();
        let group: Vec<usize> = document
            .parameters()
            .iter()
            .enumerate()
            .filter(|(_, other)| other.is_model_parameter() == parameter.is_model_parameter())
            .map(|(index, _)| index)
            .collect();

        let place = group
            .iter()
            .position(|index| document.parameters().get(*index).map(Parameter::id) == Some(id))
            .ok_or(NoParameterChosen)?;
        let kind = if parameter.is_model_parameter() {
            "model parameter"
        } else {
            "parameter"
        };
        let target = match self {
            Self::Up => place.checked_sub(1).and_then(|above| group.get(above)),
            Self::Down => group.get(place + 1),
        };

        let target = *target.ok_or_else(|| {
            let name = parameter.name.clone();
            match self {
                Self::Up => MoveError::First { name, kind },
                Self::Down => MoveError::Last { name, kind },
            }
        })?;
        let way = match self {
            Self::Up => "up",
            Self::Down => "down",
        };
        Ok(Transaction::single(
            format!("Move {} {way}", parameter.name),
            Edit::MoveParameter { id, index: target },
        ))
    }
}

enum Deletion {
    Unused {
        name: String,
        transaction: Transaction,
    },
    Inlined {
        id: ParameterId,
        name: String,
        expression: String,
        transaction: Result<Transaction, EditError>,
    },
}

impl Deletion {
    fn of(document: &Document, parameter: &Parameter, used: bool) -> Self {
        let name = parameter.name.clone();

        if !used {
            return Self::Unused {
                transaction: delete_transaction(parameter),
                name,
            };
        }
        Self::Inlined {
            id: parameter.id(),
            expression: document.expression_text(&parameter.expression),
            transaction: document.inline_parameter(parameter.id()),
            name,
        }
    }

    fn label(&self) -> String {
        match self {
            Self::Unused { name, .. } => format!("Delete {name}"),
            Self::Inlined { .. } => "Delete, keeping its value in its uses".to_owned(),
        }
    }

    fn hint(&self, document: &Document) -> String {
        match self {
            Self::Unused { name, .. } => format!("Delete {name}; nothing refers to it"),
            Self::Inlined {
                id,
                name,
                expression,
                transaction,
            } => match transaction {
                Ok(_) => format!(
                    "Delete {name} and write {expression} in its place wherever it is used, so \
                     the model stays as it is. {}",
                    used_by(&document.parameter_users(*id))
                ),
                Err(reason) => reason.to_string(),
            },
        }
    }

    fn transaction(&self) -> Result<&Transaction, &EditError> {
        match self {
            Self::Unused { transaction, .. }
            | Self::Inlined {
                transaction: Ok(transaction),
                ..
            } => Ok(transaction),
            Self::Inlined {
                transaction: Err(reason),
                ..
            } => Err(reason),
        }
    }

    fn perform(&self, document: &Document, actions: &mut Vec<Action>) {
        match self.transaction() {
            Ok(transaction) => actions.push(Action::Apply(transaction.clone())),

            Err(reason) => {
                actions.push(Action::Inform(Notice::warning(reason.to_string())));
                return;
            }
        }

        if let Self::Inlined {
            id,
            name,
            expression,
            ..
        } = self
        {
            let count = document.parameter_users(*id).len();
            let uses = if count == 1 { "use" } else { "uses" };

            actions.push(Action::Inform(Notice::info(format!(
                "Deleted {name} and wrote {expression} into its {count} {uses}. Undo brings it back."
            ))));
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteDraft {
    parameter: ParameterId,
    text: String,
    focus_pending: bool,
}

impl NoteDraft {
    fn of(parameter: &Parameter) -> Self {
        Self {
            parameter: parameter.id(),
            text: parameter.note.clone(),
            focus_pending: true,
        }
    }
}

pub fn note_dialog(
    ctx: &egui::Context,
    document: &Document,
    state: &mut PanelState,
    actions: &mut Vec<Action>,
) {
    let Some(draft) = &mut state.noting else {
        return;
    };
    let Some(parameter) = document.parameter(draft.parameter) else {
        state.noting = None;
        return;
    };
    let title = format!("Note on {}", parameter.name);

    let response = widgets::dialog(ctx, "parameter-note", &title, DialogWidth::Medium, |ui| {
        ui.label(widgets::muted(NOTE_EXPLANATION, ui));
        ui.add_space(SPACE_S);

        let field = widgets::dialog_body(ui, |ui| {
            Some(widgets::text_field(ui, |ui| {
                ui.add(
                    TextEdit::multiline(&mut draft.text)
                        .id(Id::unique(NOTE_FIELD))
                        .char_limit(MAX_PARAMETER_NOTE_CHARS)
                        .desired_rows(NOTE_ROWS)
                        .desired_width(f32::INFINITY),
                )
            }))
        });

        if let Some(field) = field {
            widgets::named(field.clone(), &title);
            widgets::leave_on_escape(ui, &field);

            if std::mem::take(&mut draft.focus_pending) {
                field.request_focus();
            }
        }
        widgets::footer(ui, |ui| {
            if ui
                .add(widgets::primary_button(ui, SAVE_NOTE_LABEL))
                .clicked()
            {
                return Some(true);
            }
            ui.add(widgets::button(CANCEL_NOTE_LABEL))
                .clicked()
                .then_some(false)
        })
    });
    let closed = response.should_close().then_some(false);

    let Some(save) = response.inner.or(closed) else {
        return;
    };
    let note = draft.text.trim().to_owned();
    let changed = note != parameter.note;
    let label = if note.is_empty() {
        format!("Remove the note on {}", parameter.name)
    } else {
        format!("Note on {}", parameter.name)
    };
    let edit = Edit::SetParameterNote {
        id: parameter.id(),
        note,
    };

    state.noting = None;

    if save && changed {
        actions.push(Action::Apply(Transaction::single(label, edit)));
    }
}

fn unused(name: &str) -> String {
    format!("{name} is unused: nothing refers to it yet.")
}

pub fn used_by(users: &[String]) -> String {
    match users {
        [] => "Nothing uses it yet.".to_owned(),
        [only] => format!("Used by {only}."),

        users => {
            let named: Vec<&str> = users
                .iter()
                .take(MAX_NAMED_USERS)
                .map(String::as_str)
                .collect();
            let more = users.len().saturating_sub(MAX_NAMED_USERS);
            if more == 0 {
                match named.split_last() {
                    Some((last, first)) => format!("Used by {} and {last}.", first.join(", ")),
                    None => String::new(),
                }
            } else {
                format!("Used by {} and {more} more.", named.join(", "))
            }
        }
    }
}

pub fn commands(
    model: &Model,
    state: &mut PanelState,
    commands: &mut CommandFrame<'_>,
    actions: &mut Vec<Action>,
) {
    if commands.available(Command::AddParameter) {
        add(model, state, actions);
    }

    let document = model.document();
    let chosen = state.parameter.and_then(|id| document.parameter(id));
    let detail = chosen.map(|parameter| parameter.name.clone());

    for direction in Direction::BOTH {
        let moving = chosen.map_or_else(
            || Err(NoParameterChosen.into()),
            |parameter| direction.transaction(document, parameter),
        );

        if commands.invoke_detailed(direction.command(), detail.clone(), &moving)
            && let Ok(moving) = moving
        {
            actions.push(Action::Apply(moving));
        }
    }

    let noting = chosen.ok_or(NoParameterChosen);

    if commands.invoke_detailed(Command::ParameterNote, detail.clone(), &noting)
        && let Ok(parameter) = noting
    {
        state.noting = Some(NoteDraft::of(parameter));
    }

    let delete = chosen.ok_or(NoParameterChosen);

    if commands.invoke_detailed(Command::DeleteParameter, detail, &delete)
        && let Ok(parameter) = delete
    {
        let used = state.parameter_uses.of(model).contains(&parameter.id());

        state.parameter = None;
        Deletion::of(document, parameter, used).perform(document, actions);
    }

    let unused = UnusedDeletion::of(document, state.parameter_uses.of(model));
    let detail = unused
        .as_ref()
        .ok()
        .map(|deletion| delete_unused_label(deletion.names.len()));

    if commands.invoke_detailed(Command::DeleteUnusedParameters, detail, &unused)
        && let Ok(deletion) = unused
    {
        deletion.perform(document, actions);
    }
}

fn delete_transaction(parameter: &Parameter) -> Transaction {
    Transaction::single(
        format!("Delete {}", parameter.name),
        Edit::RemoveParameter { id: parameter.id() },
    )
}

#[derive(Clone, Debug, Default)]
pub struct ParameterUses {
    revision: Option<u64>,
    used: BTreeSet<ParameterId>,
}

impl ParameterUses {
    fn of(&mut self, model: &Model) -> &BTreeSet<ParameterId> {
        let revision = model.revision();

        if self.revision != Some(revision) {
            self.used = model.document().used_parameters();
            self.revision = Some(revision);
        }
        &self.used
    }
}

fn delete_button(
    ui: &mut Ui,
    document: &Document,
    actions: &mut Vec<Action>,
    parameter: &Parameter,
    row_hovered: bool,
    used: bool,
) {
    let hover = format!("Delete {}", parameter.name);
    let focus_key = Id::unique(("parameter-delete-focused", parameter.id()));
    let focused = ui.data(|data| data.get_temp::<bool>(focus_key).unwrap_or(false));

    let response = tree_row::slot(ui, |ui| {
        if !row_hovered && !focused {
            ui.set_opacity(0.0);
        }
        widgets::icon_button(ui, icons::DELETE, &hover)
    });
    let has_focus = response.has_focus();

    if has_focus != focused {
        ui.data_mut(|data| data.insert_temp(focus_key, has_focus));
        ui.ctx().request_repaint();
    }

    let response = if used {
        response.on_hover_ui(|ui| {
            ui.label(Deletion::of(document, parameter, used).hint(document));
        })
    } else {
        response
    };

    if response.clicked() {
        Deletion::of(document, parameter, used).perform(document, actions);
    }
}

pub fn unused_name(document: &Document, stem: &str) -> String {
    let stem = if check_name(&format!("{stem}1")).is_ok() {
        stem
    } else {
        NEW_PARAMETER_NAME
    };
    (1..=document.parameters().len() + 1)
        .map(|number| format!("{stem}{number}"))
        .find(|name| document.parameter_named(name).is_none())
        .unwrap_or_else(|| stem.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn a_parameter_says_what_uses_it_or_that_nothing_does() {
        assert_eq!(used_by(&[]), "Nothing uses it yet.");
        assert_eq!(used_by(&names(&["Base sketch"])), "Used by Base sketch.");
        assert_eq!(
            used_by(&names(&["Base sketch", "Extrude 1"])),
            "Used by Base sketch and Extrude 1."
        );
        assert_eq!(
            used_by(&names(&["a", "b", "c", "d"])),
            "Used by a, b, c and d."
        );
        assert_eq!(
            used_by(&names(&["a", "b", "c", "d", "e", "f"])),
            "Used by a, b, c, d and 2 more."
        );
    }
}
