use caditor_document::{
    DrawingViewError, FaceAttachment, SectionPlace, SectionPlane, SectionView, StandardView,
};
use egui::Ui;
use thiserror::Error;

use crate::{
    drawing_auxiliaries::{ChosenFace, FaceChoice},
    drawings_panel::{SectionEdit, small_enabled},
    icons,
    model::{Action, Model},
    selection, widgets,
};

pub const CUT_FACE: &str = "Cut along";
pub const CUT_ALONG: &str = "A face of ";
pub const THROUGH_FACE: &str = "Through the selected face";
pub const USE_SELECTED_FACE: &str = "Use the selected face";

#[derive(Clone, Debug, PartialEq, Error)]
pub enum SectionFaceChoice {
    #[error("Select a flat face of a body in the 3D view first")]
    NoFace,
    #[error("Select only one face; a section cuts along the plane of one face")]
    SeveralFaces,
    #[error("The selected face is not flat; a section cuts along the plane of a flat face")]
    NotFlat,
    #[error(
        "The {} view sees the selected face face on; select a face it sees as a line, or cut on \
         another view",
        view.name().to_lowercase()
    )]
    SeenFaceOn { view: StandardView },
    #[error("The selected face cannot be cut along: {0}")]
    Unusable(DrawingViewError),
    #[error("The section already cuts along the selected face")]
    AlreadyCut,
}

impl From<FaceChoice> for SectionFaceChoice {
    fn from(choice: FaceChoice) -> Self {
        match choice {
            FaceChoice::NoFace => Self::NoFace,
            FaceChoice::SeveralFaces => Self::SeveralFaces,
            FaceChoice::NotFlat => Self::NotFlat,
        }
    }
}

fn chosen_face(
    model: &Model,
    section: &SectionView,
    face: &ChosenFace,
) -> Result<FaceAttachment, SectionFaceChoice> {
    let (attachment, _) = face
        .as_ref()
        .map_err(|choice| SectionFaceChoice::from(*choice))?;

    if section.plane.face() == Some(attachment) {
        return Err(SectionFaceChoice::AlreadyCut);
    }

    let probe = SectionView {
        plane: SectionPlane::Face(attachment.clone()),
        ..section.clone()
    };
    match probe.reference(model.document(), model.evaluation()) {
        Ok(_) => Ok(attachment.clone()),

        Err(DrawingViewError::SectionFaceFacesParent { view, .. }) => {
            Err(SectionFaceChoice::SeenFaceOn { view })
        }

        Err(other) => Err(SectionFaceChoice::Unusable(other)),
    }
}

pub fn offered(section: &SectionView, face: &ChosenFace) -> bool {
    section.plane.face().is_some() || !matches!(face, Err(FaceChoice::NoFace))
}

fn cut_through(
    model: &Model,
    section: &SectionView,
    attachment: FaceAttachment,
    edit: &SectionEdit<'_>,
    actions: &mut Vec<Action>,
) {
    let on_a_face = section.plane.face().is_some();
    let flush = model.units().measured(0.0);

    edit("Cut through a face", actions, &|section| {
        section.plane = SectionPlane::Face(attachment.clone());

        if !on_a_face {
            section.place = SectionPlace::Offset(flush.clone());
        }
    });
}

fn use_selected_button(
    ui: &mut Ui,
    model: &Model,
    section: &SectionView,
    face: &ChosenFace,
    edit: &SectionEdit<'_>,
    actions: &mut Vec<Action>,
) {
    let chosen = chosen_face(model, section, face);
    let refusal = chosen.as_ref().err().map(ToString::to_string);

    let (label, hover) = if section.plane.face().is_some() {
        (
            USE_SELECTED_FACE,
            "Cut along the flat face selected in the 3D view instead, keeping the distance",
        )
    } else {
        (
            THROUGH_FACE,
            "Cut flush with the flat face selected in the 3D view, along its plane, which this \
             view sees as a line",
        )
    };

    let response = small_enabled(ui, chosen.is_ok(), icons::USE_SELECTED, label)
        .on_hover_text(hover)
        .on_disabled_hover_text(refusal.unwrap_or_default());

    if response.clicked()
        && let Ok(attachment) = chosen
    {
        cut_through(model, section, attachment, edit, actions);
    }
}

pub fn face_row(
    ui: &mut Ui,
    model: &Model,
    section: &SectionView,
    face: &ChosenFace,
    edit: &SectionEdit<'_>,
    actions: &mut Vec<Action>,
) {
    ui.horizontal_wrapped(|ui| {
        if let Some(cut) = section.plane.face() {
            ui.label(widgets::muted(
                format!(
                    "{CUT_ALONG}{}",
                    selection::body_name(model.document(), cut.body)
                ),
                ui,
            ))
            .on_hover_text("The flat face the section cuts along");
        }

        use_selected_button(ui, model, section, face, edit, actions);
    });
}

pub fn remedy(error: &DrawingViewError) -> Option<String> {
    let remedy = match error {
        DrawingViewError::SectionBodyMissing => "undo its deletion, or choose another plane",

        DrawingViewError::SectionBodyNotBuilt { .. } => {
            "correct that body first, or choose another plane"
        }

        DrawingViewError::SectionFaceLost { .. } => {
            "undo the change that removed it, or select another face and use it"
        }

        DrawingViewError::SectionFaceAmbiguous { .. }
        | DrawingViewError::SectionFaceNotFlat { .. } => {
            "select the face you mean and use it, or choose another plane"
        }

        DrawingViewError::SectionFaceFacesParent { .. } => {
            "cut on a view that sees it as a line, or choose another plane"
        }

        _ => return None,
    };
    Some(format!("{error}; {remedy}"))
}
