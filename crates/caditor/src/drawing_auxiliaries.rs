use caditor_document::{
    AuxiliaryView, Drawing, DrawingViewError, DrawnView, FaceAttachment, SheetPlan,
};
use caditor_geometry::Vector3;
use egui::Ui;
use thiserror::Error;

use crate::{
    appearance::SPACE_S,
    bodies,
    drawings_panel::{apply_or_say, change, forget_marks_on, small_enabled},
    icons,
    model::{Action, Model},
    selection::{self, Pickable, Selection},
    widgets::{self, Tone},
};

pub const AUXILIARY_VIEWS: &str = "Auxiliary views";
pub const ADD_AUXILIARY: &str = "Add an auxiliary view of the selected face";
pub const PARTIAL: &str = "Partial";
pub const NO_AUXILIARIES: &str = "An auxiliary view looks square to an inclined flat face, so the \
                                  face shows at its true size and shape. It stands in projection \
                                  from the view that sees the face as a line; moved off that \
                                  line, it is lettered with an arrow on that view.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum FaceChoice {
    #[error("Select a flat face of a body in the 3D view first")]
    NoFace,
    #[error("Select only one face; an auxiliary view looks square to one face")]
    SeveralFaces,
    #[error("The selected face is not flat; an auxiliary view looks square to a flat face")]
    NotFlat,
}

pub type ChosenFace = Result<(FaceAttachment, Vector3), FaceChoice>;

pub fn selected_face(model: &Model, selection: &Selection) -> ChosenFace {
    let faces: Vec<Pickable> = selection
        .iter()
        .filter(|pickable| matches!(pickable, Pickable::Face { .. }))
        .collect();
    let [Pickable::Face { body, face }] = faces.as_slice() else {
        return Err(if faces.is_empty() {
            FaceChoice::NoFace
        } else {
            FaceChoice::SeveralFaces
        });
    };
    let shown = bodies::shown(model.evaluation(), *body).ok_or(FaceChoice::NoFace)?;

    let id = bodies::find_face(shown, *face).ok_or(FaceChoice::NoFace)?;
    let (attachment, plane) =
        FaceAttachment::capture(*body, &shown.solid, id).ok_or(FaceChoice::NotFlat)?;

    Ok((attachment, plane.normal()))
}

pub fn remedy(error: &DrawingViewError) -> Option<String> {
    let remedy = match error {
        DrawingViewError::AuxiliaryBodyMissing => "undo its deletion, or delete this view",
        DrawingViewError::AuxiliaryBodyNotBuilt { .. } => "correct that body first",

        DrawingViewError::AuxiliaryFaceLost { .. } => {
            "undo the change that removed it, or delete this view and add one of another face"
        }

        DrawingViewError::AuxiliaryFaceAmbiguous { .. }
        | DrawingViewError::AuxiliaryFaceNotFlat { .. } => {
            "delete this view and add it again from the face you mean"
        }

        DrawingViewError::AuxiliaryFaceFacesParent { .. } => {
            "delete this view and add it again from the face as it stands now"
        }

        DrawingViewError::PartialFaceNotDrawn => {
            "draw that body in this drawing, or untick Partial"
        }

        _ => return None,
    };
    Some(format!("{error}; {remedy}"))
}

fn whereabouts(auxiliary: &AuxiliaryView, plan: &SheetPlan) -> Option<String> {
    let parent = auxiliary.parent.name().to_lowercase();

    plan.placed(DrawnView::Auxiliary(auxiliary.letter))?;
    Some(match plan.projection(auxiliary.letter) {
        Some(projected) if projected.aligned => {
            format!("It stands in projection from the {parent} view.")
        }

        Some(_) => format!(
            "It is moved off its line with the {parent} view, so it is lettered {} with an \
             arrow on that view.",
            auxiliary.letter
        ),
        None => format!(
            "The {parent} view it is projected from is not on the sheet, so no arrow shows \
             where it looks from. Show that view."
        ),
    })
}

fn auxiliary_row(
    ui: &mut Ui,
    model: &Model,
    drawing: &Drawing,
    plan: &SheetPlan,
    auxiliary: &AuxiliaryView,
    actions: &mut Vec<Action>,
) {
    let letter = auxiliary.letter;

    ui.add_space(SPACE_S);
    ui.horizontal_wrapped(|ui| {
        widgets::label_before_icon_buttons(ui, &format!("Auxiliary view {letter}"), 1);

        let mut partial = auxiliary.partial;

        if widgets::checkbox(ui, &mut partial, PARTIAL)
            .on_hover_text(
                "Show only the face it looks square to, broken off where the part goes on",
            )
            .changed()
        {
            let label = if partial {
                "Make a partial auxiliary view"
            } else {
                "Make a whole auxiliary view"
            };

            change(
                model,
                drawing.id,
                label,
                |drawing| {
                    if let Some(auxiliary) = drawing.auxiliary_mut(letter) {
                        auxiliary.partial = partial;
                    }
                },
                actions,
            );
        }

        let delete = format!("Delete auxiliary view {letter}");

        if widgets::icon_button(ui, icons::DELETE, &delete).clicked() {
            change(
                model,
                drawing.id,
                "Delete auxiliary view",
                |drawing| {
                    drawing.auxiliaries.retain(|kept| kept.letter != letter);
                    forget_marks_on(drawing, &[DrawnView::Auxiliary(letter)]);
                },
                actions,
            );
        }
    });
    ui.label(widgets::muted(
        format!(
            "Square to a face of {}, projected from the {} view.",
            selection::body_name(model.document(), auxiliary.face.body),
            auxiliary.parent.name().to_lowercase()
        ),
        ui,
    ));

    let unmarked = plan.unmarked.contains(&letter);

    match whereabouts(auxiliary, plan) {
        Some(text) if unmarked => {
            widgets::callout(ui, Tone::Warning, |ui| ui.label(text));
        }

        Some(text) => {
            ui.label(widgets::muted(text, ui));
        }

        None => {}
    }
}

pub fn rows(
    ui: &mut Ui,
    model: &Model,
    drawing: &Drawing,
    plan: &SheetPlan,
    face: &ChosenFace,
    actions: &mut Vec<Action>,
) {
    ui.add_space(SPACE_S);
    ui.label(widgets::section_title(AUXILIARY_VIEWS));

    if drawing.auxiliaries.is_empty() {
        ui.label(widgets::muted(NO_AUXILIARIES, ui));
    }

    for auxiliary in &drawing.auxiliaries {
        auxiliary_row(ui, model, drawing, plan, auxiliary, actions);
    }

    ui.add_space(SPACE_S);

    let room = drawing.unused_letter().is_some();
    let refusal = match face {
        Err(choice) => Some(choice.to_string()),
        Ok(_) if !room => Some(
            "A drawing holds a section, detail or auxiliary view for each letter at most".into(),
        ),
        Ok(_) => None,
    };
    let add = small_enabled(ui, refusal.is_none(), icons::ADD, ADD_AUXILIARY)
        .on_hover_text(
            "Look square to the face selected in the 3D view, projected from the view that sees \
             it as a line",
        )
        .on_disabled_hover_text(refusal.unwrap_or_default());

    if add.clicked()
        && let Ok((attachment, normal)) = face
    {
        apply_or_say(
            model
                .document()
                .adding_auxiliary_view(drawing.id, attachment.clone(), *normal)
                .map(|(transaction, _)| transaction),
            actions,
        );
    }
}
