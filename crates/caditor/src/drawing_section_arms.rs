use caditor_document::{
    AlignedSection, ArmTurn, AxisPlace, CutHalf, DrawingId, DrawingViewError, SectionExtent,
    SectionView, SymmetryAxis, ViewLines,
};
use caditor_expression::Dimension;
use caditor_geometry::Plane;
use caditor_kernel::HiddenLineView;
use egui::{Id, Ui};

use crate::{
    drawings_panel::{AT_OFFSET, CENTRE, SectionEdit, expression_row, length_row},
    model::{Action, Model},
    widgets,
};

pub const ALIGNED: &str = "Aligned";
pub const AXIS_THROUGH: &str = "Axis through";
pub const AXIS_AT: &str = "Axis at";
pub const ARM_SIDE: &str = "Second plane";
pub const ARM_TURN: &str = "Turns";
pub const ARM_ANGLE: &str = "Angle";

pub struct Arming {
    axis: Option<SymmetryAxis>,
    at: Option<f64>,
}

impl Arming {
    pub fn of(section: &SectionView, reference: Option<Plane>, lines: Option<&ViewLines>) -> Self {
        let axis = reference.map(|reference| section.step_axis(reference.normal()));
        let arm = lines
            .and_then(|lines| lines.section.as_ref())
            .and_then(|cut| cut.arm);
        let at = reference
            .zip(axis)
            .zip(arm)
            .and_then(|((reference, axis), arm)| {
                let (look, up) = section.look_and_up(reference.normal());

                HiddenLineView::new(look, up)
                    .ok()
                    .map(|view| axis.across(view.frame().to_local(arm.axis)))
            });
        Self { axis, at }
    }

    fn way(&self) -> &'static str {
        match self.axis {
            Some(SymmetryAxis::Horizontal) => "up",
            Some(SymmetryAxis::Vertical) | None => "across",
        }
    }
}

pub fn arm_angle_field_id(drawing: DrawingId, letter: char) -> Id {
    Id::unique(("drawing-section-arm-angle", drawing.raw(), letter))
}

pub fn arm_axis_field_id(drawing: DrawingId, letter: char) -> Id {
    Id::unique(("drawing-section-arm-axis", drawing.raw(), letter))
}

pub fn aligned_checkbox(
    ui: &mut Ui,
    section: &SectionView,
    edit: &SectionEdit<'_>,
    actions: &mut Vec<Action>,
) {
    let mut aligned = section.extent.aligned().is_some();
    let refusal = match &section.extent {
        SectionExtent::Half(_) => {
            Some("A half section cannot also be aligned; untick Half section first")
        }

        SectionExtent::Stepped(_) => {
            Some("A stepped section cannot also be aligned; untick Stepped first")
        }

        SectionExtent::Full | SectionExtent::Aligned(_) => None,
    };

    let response = ui
        .add_enabled_ui(refusal.is_none(), |ui| {
            widgets::checkbox(ui, &mut aligned, ALIGNED)
        })
        .inner
        .on_hover_text(
            "Cut along two planes meeting at an axis and turn the second onto the first, so a \
             feature at an angle shows at its true distance",
        )
        .on_disabled_hover_text(refusal.unwrap_or_default());

    if !response.changed() {
        return;
    }
    if aligned {
        edit("Make an aligned section", actions, &|section| {
            section.extent = SectionExtent::Aligned(AlignedSection::default());
        });
    } else {
        edit("Make a full section", actions, &|section| {
            section.extent = SectionExtent::Full;
        });
    }
}

fn axis_rows(
    ui: &mut Ui,
    model: &Model,
    (drawing, section, aligned): (DrawingId, &SectionView, &AlignedSection),
    arming: &Arming,
    set: &dyn Fn(&str, &mut Vec<Action>, AlignedSection),
    actions: &mut Vec<Action>,
) {
    widgets::property(ui, AXIS_THROUGH, |ui| {
        let choices = [
            (CENTRE, "Through the middle of the drawn bodies"),
            (AT_OFFSET, "At a distance from the view's origin"),
        ];
        let selected = usize::from(matches!(aligned.through, AxisPlace::At(_)));

        match widgets::segmented(ui, &choices, selected) {
            Some(0) => set(
                "Put the axis through the centre",
                actions,
                AlignedSection {
                    through: AxisPlace::Centre,
                    ..aligned.clone()
                },
            ),
            Some(1) => set(
                "Move the axis",
                actions,
                AlignedSection {
                    through: AxisPlace::At(arming.at.unwrap_or(0.0)),
                    ..aligned.clone()
                },
            ),
            _ => {}
        }
    });

    if let AxisPlace::At(at) = aligned.through {
        let hover = format!(
            "How far {} the section view the axis the planes meet on stands from its origin; \
             units and parameters may be typed",
            arming.way()
        );

        if let Some(moved) = length_row(
            ui,
            model,
            arm_axis_field_id(drawing, section.letter),
            AXIS_AT,
            at,
            false,
            &hover,
        ) {
            set(
                "Move the axis",
                actions,
                AlignedSection {
                    through: AxisPlace::At(moved),
                    ..aligned.clone()
                },
            );
        }
    }
}

fn plane_rows(
    ui: &mut Ui,
    model: &Model,
    (drawing, section, aligned): (DrawingId, &SectionView, &AlignedSection),
    arming: &Arming,
    set: &dyn Fn(&str, &mut Vec<Action>, AlignedSection),
    actions: &mut Vec<Action>,
) {
    widgets::property(ui, ARM_SIDE, |ui| {
        let axis = arming.axis.unwrap_or_default();
        let hovers = CutHalf::ALL.map(|side| {
            format!(
                "The second plane leaves the axis on the {} side of the section view",
                side.name(axis).to_lowercase()
            )
        });

        let choices: Vec<(&str, &str)> = CutHalf::ALL
            .iter()
            .zip(&hovers)
            .map(|(side, hover)| (side.name(axis), hover.as_str()))
            .collect();
        let selected = usize::from(aligned.arm == CutHalf::Low);

        if let Some(index) = widgets::segmented(ui, &choices, selected)
            && let Some(arm) = CutHalf::ALL.get(index).copied()
        {
            set(
                "Turn the second plane on the other side",
                actions,
                AlignedSection {
                    arm,
                    ..aligned.clone()
                },
            );
        }
    });
    widgets::property(ui, ARM_TURN, |ui| {
        let choices = [
            (
                ArmTurn::Away.name(),
                "The second plane turns away from the viewer, toward the side the section looks at",
            ),
            (
                ArmTurn::Toward.name(),
                "The second plane turns toward the viewer",
            ),
        ];
        let selected = usize::from(aligned.turn == ArmTurn::Toward);

        if let Some(index) = widgets::segmented(ui, &choices, selected)
            && let Some(turn) = ArmTurn::ALL.get(index).copied()
        {
            set(
                "Turn the second plane the other way",
                actions,
                AlignedSection {
                    turn,
                    ..aligned.clone()
                },
            );
        }
    });

    let hover = "How far the second plane turns from the straight continuation of the first, \
                 more than 0° and less than 180°; units and parameters may be typed";

    if let Some(angle) = expression_row(
        ui,
        model,
        (
            arm_angle_field_id(drawing, section.letter),
            ARM_ANGLE,
            Dimension::ANGLE,
        ),
        &aligned.angle,
        hover,
    ) {
        set(
            "Turn the second plane",
            actions,
            AlignedSection {
                angle,
                ..aligned.clone()
            },
        );
    }
}

pub fn arm_rows(
    ui: &mut Ui,
    model: &Model,
    (drawing, section): (DrawingId, &SectionView),
    arming: &Arming,
    edit: &SectionEdit<'_>,
    actions: &mut Vec<Action>,
) {
    let Some(aligned) = section.extent.aligned() else {
        return;
    };
    let set = |label: &str, actions: &mut Vec<Action>, changed: AlignedSection| {
        edit(label, actions, &|section| {
            section.extent = SectionExtent::Aligned(changed.clone());
        });
    };

    widgets::properties(
        ui,
        ("drawing-section-aligned", drawing.raw(), section.letter),
        |ui| {
            axis_rows(
                ui,
                model,
                (drawing, section, aligned),
                arming,
                &set,
                actions,
            );
            plane_rows(
                ui,
                model,
                (drawing, section, aligned),
                arming,
                &set,
                actions,
            );
        },
    );
}

pub fn remedy(error: &DrawingViewError) -> Option<String> {
    match error {
        DrawingViewError::ArmAngle(_) | DrawingViewError::ArmAngleOutOfRange => Some(format!(
            "{error}; correct its {ARM_ANGLE} or the parameters it uses"
        )),

        DrawingViewError::ArmTurned(_) => {
            Some(format!("{error}; move its axis or change its {ARM_ANGLE}"))
        }

        _ => None,
    }
}
