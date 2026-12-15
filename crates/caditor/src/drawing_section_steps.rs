use caditor_document::{
    DrawingId, DrawingViewError, MAX_SECTION_STEPS, MIN_STEP_SPACING, SectionExtent, SectionPlace,
    SectionStep, SectionView, SymmetryAxis,
};
use caditor_expression::{Dimension, Expression};
use caditor_geometry::{Aabb2, Plane};
use egui::{Id, Ui};

use crate::{
    drawings_panel::{SectionEdit, expression_row, length_row, measured_from, small_enabled},
    icons,
    model::{Action, Model},
    widgets,
};

pub const STEPPED: &str = "Stepped";
pub const ADD_STEP: &str = "Add a step";
pub const STEP_AT: &str = "Step at";
pub const PLANE_AT: &str = "Plane at";
const ROUNDING: f64 = 0.01;
const NEXT_STEP: f64 = 10.0;

pub struct Stepping {
    axis: Option<SymmetryAxis>,
    span: Option<(f64, f64)>,
    base: Expression,
}

impl Stepping {
    pub fn of(
        model: &Model,
        section: &SectionView,
        (reference, cut_at): (Option<Plane>, Option<f64>),
        bounds: Option<Aabb2>,
    ) -> Self {
        let axis = reference.map(|reference| section.step_axis(reference.normal()));
        let span = axis
            .zip(bounds)
            .map(|(axis, bounds)| (axis.across(bounds.min()), axis.across(bounds.max())));
        let base = match &section.place {
            SectionPlace::Offset(offset) => offset.clone(),
            SectionPlace::Centre => model.units().measured(cut_at.unwrap_or(0.0)),
        };
        Self { axis, span, base }
    }

    fn new_step(&self, steps: &[SectionStep]) -> SectionStep {
        let offset = steps
            .last()
            .map_or_else(|| self.base.clone(), |last| last.offset.clone());
        let at = match (steps.last(), self.span) {
            (None, Some((low, high))) => (low + high) / 2.0,
            (None, None) => 0.0,

            (Some(last), Some((_, high))) if high > last.at + 2.0 * MIN_STEP_SPACING => {
                (last.at + high) / 2.0
            }

            (Some(last), _) => last.at + NEXT_STEP,
        };
        let least = steps
            .last()
            .map_or(f64::NEG_INFINITY, |last| last.at + MIN_STEP_SPACING);

        SectionStep {
            at: ((at / ROUNDING).round() * ROUNDING).max(least),
            offset,
        }
    }

    fn way(&self) -> &'static str {
        match self.axis {
            Some(SymmetryAxis::Vertical) => "across",
            Some(SymmetryAxis::Horizontal) => "up",
            None => "along",
        }
    }
}

pub fn step_at_field_id(drawing: DrawingId, letter: char, index: usize) -> Id {
    Id::unique(("drawing-section-step-at", drawing.raw(), letter, index))
}

pub fn step_plane_field_id(drawing: DrawingId, letter: char, index: usize) -> Id {
    Id::unique(("drawing-section-step-plane", drawing.raw(), letter, index))
}

pub fn stepped_checkbox(
    ui: &mut Ui,
    section: &SectionView,
    stepping: &Stepping,
    edit: &SectionEdit<'_>,
    actions: &mut Vec<Action>,
) {
    let mut stepped = !section.extent.steps().is_empty();
    let refusal = match &section.extent {
        SectionExtent::Half(_) => {
            Some("A half section cannot also be stepped; untick Half section first")
        }

        SectionExtent::Aligned(_) => {
            Some("An aligned section cannot also be stepped; untick Aligned first")
        }

        SectionExtent::Full | SectionExtent::Stepped(_) => None,
    };

    let response = ui
        .add_enabled_ui(refusal.is_none(), |ui| {
            widgets::checkbox(ui, &mut stepped, STEPPED)
        })
        .inner
        .on_hover_text(
            "Cut along parallel planes joined by steps, so one view shows features at different \
             depths",
        )
        .on_disabled_hover_text(refusal.unwrap_or_default());

    if !response.changed() {
        return;
    }
    if stepped {
        let first = stepping.new_step(&[]);

        edit("Make a stepped section", actions, &|section| {
            section.extent = SectionExtent::Stepped(vec![first.clone()]);
        });
    } else {
        edit("Make a full section", actions, &|section| {
            section.extent = SectionExtent::Full;
        });
    }
}

fn without(steps: &[SectionStep], index: usize) -> SectionExtent {
    let kept: Vec<SectionStep> = steps
        .iter()
        .enumerate()
        .filter(|(other, _)| *other != index)
        .map(|(_, step)| step.clone())
        .collect();

    if kept.is_empty() {
        SectionExtent::Full
    } else {
        SectionExtent::Stepped(kept)
    }
}

fn step_rows_of(
    ui: &mut Ui,
    model: &Model,
    (drawing, section): (DrawingId, &SectionView),
    (index, step): (usize, &SectionStep),
    stepping: &Stepping,
    edit: &SectionEdit<'_>,
    actions: &mut Vec<Action>,
) {
    let letter = section.letter;
    let number = index + 1;
    let steps = section.extent.steps();

    ui.horizontal(|ui| {
        widgets::label_before_icon_buttons(ui, &format!("Step {number}"), 1);

        let remove = format!("Remove step {number}");

        if widgets::icon_button(ui, icons::DELETE, &remove).clicked() {
            let label = if steps.len() > 1 {
                "Remove a step"
            } else {
                "Make a full section"
            };
            let left = without(steps, index);

            edit(label, actions, &|section| {
                section.extent = left.clone();
            });
        }
    });
    widgets::properties(
        ui,
        ("drawing-section-step", drawing.raw(), letter, index),
        |ui| {
            let at_hover = format!(
                "How far {} the section view the cut steps onto the next plane, from the view's \
                 origin; units and parameters may be typed",
                stepping.way()
            );

            if let Some(moved) = length_row(
                ui,
                model,
                step_at_field_id(drawing, letter, index),
                STEP_AT,
                step.at,
                false,
                &at_hover,
            ) {
                edit("Move a step", actions, &|section| {
                    if let Some(step) = section.extent.steps_mut().get_mut(index) {
                        step.at = moved;
                    }
                });
            }

            let plane_hover = format!(
                "How far the plane beyond this step stands from {}; units and parameters may be \
                 typed",
                measured_from(model.document(), section)
            );

            if let Some(offset) = expression_row(
                ui,
                model,
                (
                    step_plane_field_id(drawing, letter, index),
                    PLANE_AT,
                    Dimension::LENGTH,
                ),
                &step.offset,
                &plane_hover,
            ) {
                edit("Move a step's plane", actions, &|section| {
                    if let Some(step) = section.extent.steps_mut().get_mut(index) {
                        step.offset = offset.clone();
                    }
                });
            }
        },
    );
}

pub fn step_rows(
    ui: &mut Ui,
    model: &Model,
    (drawing, section): (DrawingId, &SectionView),
    stepping: &Stepping,
    edit: &SectionEdit<'_>,
    actions: &mut Vec<Action>,
) {
    let steps = section.extent.steps();

    if steps.is_empty() {
        return;
    }

    for (index, step) in steps.iter().enumerate() {
        step_rows_of(
            ui,
            model,
            (drawing, section),
            (index, step),
            stepping,
            edit,
            actions,
        );
    }

    let room = steps.len() < MAX_SECTION_STEPS;
    let add = small_enabled(ui, room, icons::ADD, ADD_STEP)
        .on_hover_text("Step the cut once more, onto another plane beyond the last step")
        .on_disabled_hover_text(format!(
            "A stepped section has at most {MAX_SECTION_STEPS} steps"
        ));

    if add.clicked() {
        let next = stepping.new_step(steps);

        edit("Add a step", actions, &|section| {
            if let SectionExtent::Stepped(steps) = &mut section.extent {
                steps.push(next.clone());
            }
        });
    }
}

pub fn remedy(error: &DrawingViewError) -> Option<String> {
    match error {
        DrawingViewError::StepOffset { .. } | DrawingViewError::StepOffsetOutOfRange { .. } => {
            Some(format!(
                "{error}; correct that step's {PLANE_AT} or the parameters it uses"
            ))
        }

        _ => None,
    }
}
