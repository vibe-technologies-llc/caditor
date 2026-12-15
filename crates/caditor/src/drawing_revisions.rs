use caditor_document::{
    Drawing, DrawingId, DrawingRevision, EditError, MAX_REVISIONS, RevisionField, Transaction,
};
use egui::{Id, Key, TextEdit, Ui};
use jiff::{Timestamp, tz::TimeZone};

use crate::{
    appearance::SPACE_S,
    field, icons,
    model::{Action, Model, Notice},
    widgets,
};

pub const REVISIONS: &str = "Revisions";
pub const ADD_REVISION: &str = "Add a revision";
pub const ADD_THE_REVISION: &str = "Add the revision";
pub const KEEP_THE_REVISION: &str = "Keep the revision's new text";
pub const NO_REVISIONS: &str = "The revision table lists each change to the drawing, newest on \
                                top, above the title block; the newest mark also stands in the \
                                title block's Revision cell.";
const DROP_NEW: &str = "Do not add the revision (Esc)";
const DROP_CHANGE: &str = "Keep the revision as it was (Esc)";
const DATE_FORMAT: &str = "%Y-%m-%d";

struct RevisionDraft {
    drawing: DrawingId,
    row: Option<usize>,
    original: Option<DrawingRevision>,
    revision: DrawingRevision,
    focus_pending: bool,
}

#[derive(Default)]
pub struct RevisionEditor {
    draft: Option<RevisionDraft>,
}

impl RevisionEditor {
    pub fn forget(&mut self) {
        self.draft = None;
    }

    pub fn refresh(&mut self, drawing: &Drawing) {
        let gone = self.draft.as_ref().is_some_and(|draft| {
            draft.drawing != drawing.id
                || draft
                    .row
                    .is_some_and(|row| drawing.revisions.get(row) != draft.original.as_ref())
        });

        if gone {
            self.draft = None;
        }
    }

    fn editing(&self, drawing: DrawingId, row: Option<usize>) -> bool {
        self.draft
            .as_ref()
            .is_some_and(|draft| draft.drawing == drawing && draft.row == row)
    }
}

pub fn field_id(drawing: DrawingId, field: RevisionField) -> Id {
    Id::unique(("drawing-revision", drawing.raw(), field))
}

pub fn today() -> String {
    Timestamp::now()
        .to_zoned_datetime(TimeZone::system())
        .strftime(DATE_FORMAT)
        .to_string()
}

fn described(revision: &DrawingRevision) -> String {
    let mut text = format!("Revision {}", revision.mark);

    if !revision.date.is_empty() {
        text.push_str(&format!(", {}", revision.date));
    }

    if !revision.description.is_empty() {
        text.push_str(&format!(": {}", revision.description));
    }

    if !revision.approved.is_empty() {
        text.push_str(&format!(" (approved by {})", revision.approved));
    }
    text
}

fn kept(model: &Model, draft: &RevisionDraft) -> Result<Transaction, EditError> {
    let revision = draft.revision.clone();
    let row = draft.row;
    let label = if row.is_some() {
        "Change revision"
    } else {
        "Add revision"
    };

    model
        .document()
        .changing_drawing(draft.drawing, label, |drawing| match row {
            Some(row) => {
                if let Some(changed) = drawing.revisions.get_mut(row) {
                    *changed = revision;
                }
            }

            None => drawing.revisions.push(revision),
        })
}

fn draft_rows(ui: &mut Ui, model: &Model, editor: &mut RevisionEditor, actions: &mut Vec<Action>) {
    let Some(draft) = editor.draft.as_mut() else {
        return;
    };
    let pointer_busy = ui.input(|input| input.pointer.any_down() || input.pointer.any_released());

    let focus = draft.focus_pending && !pointer_busy;
    let mut done = false;
    let mut cancelled = false;

    if focus {
        draft.focus_pending = false;
    }

    widgets::properties(ui, ("drawing-revision", draft.drawing.raw()), |ui| {
        for field in RevisionField::ALL {
            widgets::property(ui, field.label(), |ui| {
                let id = field_id(draft.drawing, field);
                let response = widgets::text_field(ui, |ui| {
                    ui.add(
                        TextEdit::singleline(draft.revision.get_mut(field))
                            .id(id)
                            .char_limit(field.max_chars())
                            .desired_width(f32::INFINITY),
                    )
                });

                widgets::tie_to_caption(ui, &response);
                cancelled |= widgets::escape_cancels(ui, &response);
                done |= response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));

                if focus && field == first_field(draft.row) {
                    field::select_all(ui.ctx(), id, draft.revision.get(field));
                    ui.memory_mut(|memory| memory.request_focus(id));
                }
            });
        }
    });

    let (keep, drop) = if draft.row.is_some() {
        (KEEP_THE_REVISION, DROP_CHANGE)
    } else {
        (ADD_THE_REVISION, DROP_NEW)
    };

    ui.horizontal(|ui| {
        done |= widgets::icon_button(ui, icons::DONE, keep).clicked();
        cancelled |= widgets::icon_button(ui, icons::CLOSE, drop).clicked();
    });

    if cancelled {
        editor.draft = None;
        return;
    }

    if !done {
        return;
    }
    match kept(model, draft) {
        Ok(transaction) => {
            editor.draft = None;
            actions.push(Action::Apply(transaction));
        }

        Err(error) => {
            draft.focus_pending = true;
            actions.push(Action::Inform(Notice::failure(format!(
                "The revision was not kept: {error}."
            ))));
        }
    }
}

fn first_field(row: Option<usize>) -> RevisionField {
    match row {
        Some(_) => RevisionField::Mark,
        None => RevisionField::Description,
    }
}

pub fn rows(
    ui: &mut Ui,
    model: &Model,
    editor: &mut RevisionEditor,
    drawing: &Drawing,
    actions: &mut Vec<Action>,
) {
    ui.add_space(SPACE_S);
    ui.label(widgets::section_title(REVISIONS));

    if drawing.revisions.is_empty() {
        ui.label(widgets::muted(NO_REVISIONS, ui));
    }

    for (row, revision) in drawing.revisions.iter().enumerate().rev() {
        let mark = &revision.mark;

        ui.horizontal(|ui| {
            widgets::label_before_icon_buttons(ui, &described(revision), 2);

            if widgets::icon_button(ui, icons::RENAME, &format!("Change revision {mark}")).clicked()
            {
                editor.draft = Some(RevisionDraft {
                    drawing: drawing.id,
                    row: Some(row),
                    original: Some(revision.clone()),
                    revision: revision.clone(),
                    focus_pending: true,
                });
            }

            if widgets::icon_button(ui, icons::DELETE, &format!("Delete revision {mark}")).clicked()
            {
                let deleted =
                    model
                        .document()
                        .changing_drawing(drawing.id, "Delete revision", |drawing| {
                            if row < drawing.revisions.len() {
                                drawing.revisions.remove(row);
                            }
                        });

                match deleted {
                    Ok(transaction) => actions.push(Action::Apply(transaction)),
                    Err(error) => actions.push(Action::Inform(Notice::failure(format!(
                        "The revision was not deleted: {error}."
                    )))),
                }
            }
        });

        if editor.editing(drawing.id, Some(row)) {
            draft_rows(ui, model, editor, actions);
        }
    }

    if editor.editing(drawing.id, None) {
        draft_rows(ui, model, editor, actions);
        return;
    }

    let room = drawing.revisions.len() < MAX_REVISIONS;
    let button = widgets::small_button(ui, icons::ADD, ADD_REVISION);

    let add = ui
        .add_enabled(room, button)
        .on_hover_text("Add a row to the revision table, dated today")
        .on_disabled_hover_text(format!(
            "A drawing's revision table holds at most {MAX_REVISIONS} revisions; delete one first"
        ));

    if add.clicked() {
        editor.draft = Some(RevisionDraft {
            drawing: drawing.id,
            row: None,
            original: None,
            revision: drawing.new_revision(today()),
            focus_pending: true,
        });
    }
}
