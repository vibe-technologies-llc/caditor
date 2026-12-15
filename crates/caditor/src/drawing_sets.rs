use caditor_document::{
    Annotation, AnnotationProblem, DimensionSet, Drawing, DrawingId, DrawnLines,
    MAX_DIMENSION_DECIMALS, SetAxis, set_geometry, set_value_text,
};
use egui::Ui;

use crate::{
    appearance::SPACE_S,
    drawings_panel::{DECIMALS, MEASURES, change, decimals_label, number},
    icons,
    model::{Action, Model},
    sheet_canvas,
    sheet_tools::SheetTool,
    sheet_views::SheetViews,
    widgets::{self, Tone},
};

pub const CHANGE_SET: &str = "Change set of dimensions";
pub const REMOVE_SET_POINT: &str = "Remove point from set of dimensions";
pub const ONE_POINT_LEFT: &str = "A set keeps at least one point besides its origin; delete the set \
                                  instead";

fn change_set(
    model: &Model,
    drawing: DrawingId,
    set: &DimensionSet,
    apply: impl FnOnce(&mut DimensionSet),
    actions: &mut Vec<Action>,
) {
    let id = set.id;

    change(
        model,
        drawing,
        CHANGE_SET,
        |drawing| {
            if let Some(set) = drawing.dimension_set_mut(id) {
                apply(set);
            }
        },
        actions,
    );
}

pub fn set_name(set: &DimensionSet) -> String {
    format!("{} {}", set.kind.name(), number(set.id))
}

fn settings(
    ui: &mut Ui,
    model: &Model,
    drawing: DrawingId,
    set: &DimensionSet,
    actions: &mut Vec<Action>,
) {
    widgets::properties(
        ui,
        ("drawing-dimension-set", drawing.raw(), set.id.raw()),
        |ui| {
            widgets::property(ui, MEASURES, |ui| {
                let choices: Vec<(&str, &str)> = SetAxis::ALL
                    .iter()
                    .map(|axis| (axis.name(), "Which way the set measures from its origin"))
                    .collect();
                let selected = SetAxis::ALL
                    .iter()
                    .position(|axis| *axis == set.axis)
                    .unwrap_or_default();

                if let Some(chosen) = widgets::segmented(ui, &choices, selected)
                    .and_then(|index| SetAxis::ALL.get(index).copied())
                {
                    change_set(model, drawing, set, |set| set.axis = chosen, actions);
                }
            });
            widgets::property(ui, DECIMALS, |ui| {
                let mut chosen = None;

                widgets::combo(
                    (
                        "drawing-dimension-set-decimals",
                        drawing.raw(),
                        set.id.raw(),
                    ),
                    decimals_label(set.decimals),
                )
                .hover("The most decimals each value shows; trailing zeros are left off")
                .show(ui, |ui| {
                    for decimals in 0..=MAX_DIMENSION_DECIMALS {
                        if widgets::menu_option(
                            ui,
                            decimals == set.decimals,
                            &decimals_label(decimals),
                        )
                        .clicked()
                        {
                            chosen = Some(decimals);
                        }
                    }
                });

                if let Some(decimals) = chosen {
                    change_set(model, drawing, set, |set| set.decimals = decimals, actions);
                }
            });
        },
    );
}

fn point_rows(
    ui: &mut Ui,
    model: &Model,
    drawing: DrawingId,
    set: &DimensionSet,
    values: &[Option<Result<f64, AnnotationProblem>>],
    actions: &mut Vec<Action>,
) {
    let name = set_name(set);
    let alone = set.members.len() <= 1;

    for (index, point) in set.members.iter().enumerate() {
        let shown = match values.get(index).copied().flatten() {
            Some(Ok(value)) => set_value_text(set.kind, value, set.decimals),
            Some(Err(_)) => "lost".to_owned(),
            None => "still being worked out".to_owned(),
        };
        let ordinal = index + 1;

        ui.horizontal(|ui| {
            widgets::label_before_icon_buttons(ui, &format!("Point {ordinal}: {shown}"), 1);

            let removed = ui
                .add_enabled_ui(!alone, |ui| {
                    widgets::icon_button(
                        ui,
                        icons::REMOVE,
                        &format!("Remove point {ordinal} of {}", name.to_lowercase()),
                    )
                })
                .inner
                .on_disabled_hover_text(ONE_POINT_LEFT)
                .clicked();

            if removed {
                let (id, gone) = (set.id, *point);

                change(
                    model,
                    drawing,
                    REMOVE_SET_POINT,
                    |drawing| {
                        if let Some(set) = drawing.dimension_set_mut(id) {
                            set.members.retain(|member| *member != gone);
                        }
                    },
                    actions,
                );
            }
        });

        if let Some(Some(Err(problem))) = values.get(index) {
            let response = widgets::callout(ui, Tone::Error, |ui| {
                ui.label(format!(
                    "Point {ordinal} of {} lost what it measures: {problem}. Remove it and add \
                     the point again.",
                    name.to_lowercase()
                ))
            });

            widgets::announced(ui, &response, false);
        }
    }
}

pub fn set_rows(
    ui: &mut Ui,
    model: &Model,
    sheet: &SheetViews,
    drawing: &Drawing,
    actions: &mut Vec<Action>,
) -> Option<SheetTool> {
    let lines: DrawnLines<'_> = sheet.finished().collect();
    let mut started = None;

    for set in &drawing.dimension_sets {
        let name = set_name(set);
        let outcome = set_geometry(drawing, set, &lines);
        let values: Vec<Option<Result<f64, AnnotationProblem>>> = match &outcome {
            Some(Ok(geometry)) => geometry.values(set).into_iter().map(Some).collect(),
            Some(Err(problem)) => vec![Some(Err(*problem)); set.members.len()],
            None => vec![None; set.members.len()],
        };
        let lost = outcome.and_then(Result::err);
        let points = match set.members.len() {
            1 => "1 point".to_owned(),
            many => format!("{many} points"),
        };

        ui.add_space(SPACE_S);
        ui.horizontal(|ui| {
            widgets::label_before_icon_buttons(
                ui,
                &format!(
                    "{name}: {points} {} from an origin in the {}",
                    set.axis.name().to_lowercase(),
                    set.view.describe()
                ),
                2,
            );

            if widgets::icon_button(
                ui,
                icons::ADD,
                &format!("Add points to {}", name.to_lowercase()),
            )
            .on_hover_text("Click more corners, edge ends or circles for the set to measure")
            .clicked()
            {
                started = Some(SheetTool::extending(set));
            }

            if widgets::icon_button(
                ui,
                icons::DELETE,
                &format!("Delete {}", name.to_lowercase()),
            )
            .clicked()
            {
                sheet_canvas::delete_annotation(
                    model,
                    drawing,
                    Annotation::DimensionSet(set.id),
                    actions,
                );
            }
        });

        if let Some(problem) = lost {
            let response = widgets::callout(ui, Tone::Error, |ui| {
                ui.label(format!(
                    "{name} lost its origin: {problem}. Delete the set and build it again from a \
                     point the view shows."
                ))
            });

            widgets::announced(ui, &response, false);
        }

        settings(ui, model, drawing.id, set, actions);

        if lost.is_none() {
            point_rows(ui, model, drawing.id, set, &values, actions);
        }
    }
    started
}
