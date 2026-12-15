use caditor_document::{Document, Edit, ModelProperties, ModelProperty, Transaction};
use egui::{Id, TextEdit, Ui};

use crate::{
    appearance::SPACE_S,
    widgets::{self, DialogWidth},
};

pub const TITLE: &str = "Model properties";
pub const SAVE_LABEL: &str = "Save properties";
pub const CANCEL_LABEL: &str = "Cancel";
pub const CHANGE_LABEL: &str = "Change the model properties";
const EXPLANATION: &str = "Describe the model for the people and programs it goes to. Exports \
                           carry each field their format has room for; the notes stay in the \
                           model. Every field may stay empty.";
const DIALOG_ID: &str = "model-properties";
const NOTES_ROWS: usize = 5;

const SINGLE_LINE: [ModelProperty; 6] = [
    ModelProperty::Title,
    ModelProperty::PartNumber,
    ModelProperty::Revision,
    ModelProperty::Author,
    ModelProperty::Organisation,
    ModelProperty::Description,
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PropertiesDraft {
    properties: ModelProperties,
    focus_pending: bool,
}

impl PropertiesDraft {
    pub fn of(document: &Document) -> Self {
        Self {
            properties: document.properties().clone(),
            focus_pending: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Close,
    Save(Transaction),
}

pub fn field_id(property: ModelProperty) -> Id {
    Id::unique((DIALOG_ID, property))
}

pub fn transaction(document: &Document, properties: ModelProperties) -> Option<Transaction> {
    let properties = properties.normalized();
    (&properties != document.properties()).then(|| {
        Transaction::single(
            CHANGE_LABEL,
            Edit::SetModelProperties {
                properties: Box::new(properties),
            },
        )
    })
}

pub fn dialog(
    ctx: &egui::Context,
    document: &Document,
    draft: &mut PropertiesDraft,
) -> Option<Outcome> {
    let response = widgets::dialog(ctx, DIALOG_ID, TITLE, DialogWidth::Medium, |ui| {
        ui.label(widgets::muted(EXPLANATION, ui));
        ui.add_space(SPACE_S);
        widgets::dialog_body(ui, |ui| fields(ui, draft));
        widgets::footer(ui, |ui| {
            if ui.add(widgets::primary_button(ui, SAVE_LABEL)).clicked() {
                return Some(true);
            }
            ui.add(widgets::button(CANCEL_LABEL))
                .clicked()
                .then_some(false)
        })
    });
    let closed = response.should_close().then_some(false);
    match response.inner.or(closed)? {
        true => Some(
            transaction(document, draft.properties.clone()).map_or(Outcome::Close, Outcome::Save),
        ),
        false => Some(Outcome::Close),
    }
}

fn fields(ui: &mut Ui, draft: &mut PropertiesDraft) {
    let focus = std::mem::take(&mut draft.focus_pending);

    widgets::properties(ui, DIALOG_ID, |ui| {
        for property in SINGLE_LINE {
            widgets::property(ui, property.label(), |ui| {
                let field = widgets::text_field(ui, |ui| {
                    ui.add(
                        TextEdit::singleline(draft.properties.get_mut(property))
                            .id(field_id(property))
                            .char_limit(property.max_chars())
                            .desired_width(f32::INFINITY),
                    )
                });

                widgets::tie_to_caption(ui, &field);
                widgets::leave_on_escape(ui, &field);

                if focus && property == ModelProperty::Title {
                    field.request_focus();
                }
            });
        }
    });
    ui.add_space(SPACE_S);

    let notes = ModelProperty::Notes;

    widgets::caption(ui, notes.label());

    let field = widgets::text_field(ui, |ui| {
        ui.add(
            TextEdit::multiline(draft.properties.get_mut(notes))
                .id(field_id(notes))
                .char_limit(notes.max_chars())
                .desired_rows(NOTES_ROWS)
                .desired_width(f32::INFINITY),
        )
    });

    widgets::tie_to_caption(ui, &field);
    widgets::leave_on_escape(ui, &field);
}
