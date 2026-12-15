use std::collections::BTreeSet;

use caditor_document::FeatureId;
use caditor_sketch::{Constraint, Entity, EntityId, Fix, Flaw, Kept, RelationKind, Sketch};
use egui::{Label, Sense, TextWrapMode, Ui};

use crate::{
    appearance::{SPACE_M, SPACE_S},
    commands::{Command, CommandFrame},
    editing::SketchEditing,
    guide::Page,
    icons,
    layout::RightPanel,
    model::{Action, Model},
    selection::{Pickable, Selection},
    sketch_tools,
    tidying::{self, Found, Looseness, Progress, Proposal, Task, Tidying},
    units::Units,
    widgets::{self, PanelTitle, Tone},
};

pub const TITLE: &str = "Constrain automatically";
pub const CLOSE: &str = "Close Constrain automatically";
pub const WORKING: &str = "Looking through the sketch…";
pub const STOPPED: &str = "Stopped. Change a setting to look through the sketch again.";
const STOP_HOVER: &str = "Stop looking through the sketch and propose nothing";
pub const NO_RELATIONS: &str = "The drawing shows no relation the sketch does not already hold.";
pub const NO_DIMENSIONS: &str = "Nothing is left free for a dimension from the datum to hold.";
pub const NO_FLAWS: &str = "No flaws found: every end is joined or clearly apart, no curve lies \
                            on another and every curve has a length.";
pub const TOLERANCE: &str = "Tolerance";
pub const DATUM: &str = "Datum";
pub const USE_SELECTED_POINT: &str = "Use the selected point";
pub const USE_ORIGIN: &str = "Use the origin";
pub const NOT_EDITING: &str = "Edit a sketch first";
const SELECT_ONE_POINT: &str = "Select one point of the sketch to measure from it";
const PANEL: RightPanel = RightPanel {
    id: "constrain-automatically",
};
const HEADER: PanelTitle<'static> = PanelTitle {
    glyph: icons::AUTOMATIC_CONSTRAINTS,
    title: TITLE,
    close: CLOSE,
    help: Some(&Page::AutomaticConstraints),
};
const MAX_LISTED: usize = 40;

#[derive(Default)]
pub struct Shown {
    pub actions: Vec<Action>,
    pub previewed: Vec<Pickable>,
}

pub fn commands(
    model: &Model,
    editing: &SketchEditing,
    selection: &Selection,
    tidying: &mut Tidying,
    commands: &mut CommandFrame<'_>,
) {
    let edited = editing.active().map(|active| active.feature);
    let availability = edited.map(|_| ()).ok_or(NOT_EDITING);

    for (command, task) in [
        (Command::FindRelations, Task::Relations),
        (Command::DimensionFromDatum, Task::Dimensions),
        (Command::CheckSketch, Task::Check),
    ] {
        if commands.invoke(command, &availability)
            && let Some(feature) = edited
        {
            tidying.open_at(task, feature);

            if task == Task::Dimensions {
                let selected = sketch_tools::selected_entities(selection, feature);
                let point = selected_point(model, selection, feature);

                tidying.datum_fallback = point.is_none() && !selected.is_empty();
                if let Some(point) = point {
                    tidying.datum = point;
                } else {
                    tidying.datum = EntityId::ORIGIN;
                }
            }
        }
    }
}

fn selected_point(model: &Model, selection: &Selection, feature: FeatureId) -> Option<EntityId> {
    let sketch = model.settled_sketch(feature)?;
    match sketch_tools::selected_entities(selection, feature).as_slice() {
        [only] if sketch.point(*only).is_some() => Some(*only),
        _ => None,
    }
}

pub fn show(
    ui: &mut Ui,
    model: &Model,
    tidying: &mut Tidying,
    selection: &Selection,
    room: f32,
) -> Shown {
    let mut shown = Shown::default();
    let Some(feature) = tidying.feature() else {
        return shown;
    };
    let mut accepted = false;
    let mut stopped = false;

    let panel = widgets::side_panel_parts(
        ui,
        room,
        PANEL,
        &HEADER,
        |_| {},
        |ui| {
            let choices: Vec<(&str, &str)> = Task::ALL
                .iter()
                .map(|task| (task.label(), task.about()))
                .collect();
            let chosen = Task::ALL
                .iter()
                .position(|task| *task == tidying.task)
                .unwrap_or_default();

            if let Some(index) = widgets::segmented(ui, &choices, chosen)
                && let Some(task) = Task::ALL.get(index)
            {
                if tidying.task != *task {
                    tidying.excluded.clear();
                }

                tidying.task = *task;
            }

            ui.add_space(SPACE_S);

            let primary = match tidying.progress() {
                Progress::Found(found) => primary_label(found, tidying.task, &tidying.excluded),
                _ => None,
            };

            if let Some(label) = primary {
                accepted = widgets::panel_footer(ui, PANEL.id, |ui| footer_button(ui, &label));
            }

            widgets::panel_scroll(ui, PANEL.id, |ui| {
                wrapped(ui, widgets::muted(tidying.task.about(), ui));
                ui.add_space(SPACE_S);
                settings(ui, model, tidying, selection, feature);
                ui.add_space(SPACE_M);

                let task = tidying.task;
                let mut excluded = tidying.excluded.clone();

                match tidying.progress() {
                    Progress::Closed => {}

                    Progress::NotSettled => {
                        wrapped(ui, widgets::muted(tidying::NOT_SETTLED, ui));
                    }

                    Progress::Working => {
                        if widgets::progress(WORKING)
                            .wrapping()
                            .cancel(STOP_HOVER)
                            .show(ui)
                        {
                            stopped = true;
                        }
                    }

                    Progress::Stopped => {
                        widgets::callout(ui, Tone::Info, |ui| wrapped(ui, STOPPED));
                    }

                    Progress::Failed(reason) => {
                        widgets::callout(ui, Tone::Error, |ui| wrapped(ui, reason));
                    }

                    Progress::Found(found) => {
                        found_proposal(ui, model, feature, task, found, &mut excluded, &mut shown);
                    }
                }

                tidying.excluded = excluded;
            });
        },
    );

    if accepted && let Progress::Found(found) = tidying.progress() {
        shown.actions.extend(accept(
            model,
            feature,
            tidying.task,
            tidying.datum,
            found,
            &tidying.excluded,
        ));
    }

    if stopped {
        tidying.stop();
    }

    if panel.closed {
        tidying.close();
    }
    shown
}

fn included_constraints(constraints: &[Constraint], excluded: &BTreeSet<usize>) -> Vec<Constraint> {
    constraints
        .iter()
        .enumerate()
        .filter(|(index, _)| !excluded.contains(index))
        .map(|(_, constraint)| constraint.clone())
        .collect()
}

fn primary_label(found: &Found, task: Task, excluded: &BTreeSet<usize>) -> Option<String> {
    match (&found.proposal, task) {
        (Proposal::Relations(kept), Task::Relations) => {
            let chosen = kept.constraints.len().saturating_sub(
                excluded
                    .iter()
                    .filter(|i| **i < kept.constraints.len())
                    .count(),
            );
            (chosen > 0).then(|| format!("Add {}", tidying::count(chosen, "relation", "relations")))
        }

        (Proposal::Dimensions(kept), Task::Dimensions) => {
            let chosen = kept.constraints.len().saturating_sub(
                excluded
                    .iter()
                    .filter(|i| **i < kept.constraints.len())
                    .count(),
            );
            (chosen > 0)
                .then(|| format!("Add {}", tidying::count(chosen, "dimension", "dimensions")))
        }

        (Proposal::Flaws(flaws), Task::Check) => {
            let fixable = flaws.iter().filter(|(_, fix)| !fix.is_empty()).count();
            (fixable > 0).then(|| format!("Fix {}", tidying::count(fixable, "flaw", "flaws")))
        }

        _ => None,
    }
}

fn accept(
    model: &Model,
    feature: FeatureId,
    task: Task,
    datum: EntityId,
    found: &Found,
    excluded: &BTreeSet<usize>,
) -> Option<Action> {
    let transaction = match (&found.proposal, task) {
        (Proposal::Relations(kept), Task::Relations) => {
            let chosen = included_constraints(&kept.constraints, excluded);

            if chosen.is_empty() {
                return None;
            }
            tidying::relations_transaction(model, feature, &chosen)
        }

        (Proposal::Dimensions(kept), Task::Dimensions) => {
            let chosen = included_constraints(&kept.constraints, excluded);

            if chosen.is_empty() {
                return None;
            }
            tidying::dimensions_transaction(
                model,
                feature,
                &datum_name(&found.sketch, datum),
                &chosen,
                model.units(),
            )
        }

        (Proposal::Flaws(flaws), Task::Check) => {
            let fixes: Vec<&Fix> = flaws
                .iter()
                .map(|(_, fix)| fix)
                .filter(|fix| !fix.is_empty())
                .collect();
            let label = primary_label(found, task, excluded)?;
            tidying::fixes_transaction(model, feature, label, &fixes)
        }

        _ => return None,
    };
    Some(Action::Apply(transaction))
}

fn wrapped(ui: &mut Ui, text: impl Into<egui::WidgetText>) {
    ui.add(Label::new(text).wrap_mode(TextWrapMode::Wrap));
}

fn settings(
    ui: &mut Ui,
    model: &Model,
    tidying: &mut Tidying,
    selection: &Selection,
    feature: FeatureId,
) {
    widgets::properties(ui, "constrain-automatically-settings", |ui| {
        if tidying.task == Task::Dimensions {
            widgets::caption(ui, DATUM);
            ui.horizontal_wrapped(|ui| {
                let name = model.settled_sketch(feature).map_or_else(
                    || "Origin".to_owned(),
                    |sketch| sketch.entity_label(tidying.datum),
                );

                ui.add(Label::new(name).wrap_mode(TextWrapMode::Wrap));

                let point = selected_point(model, selection, feature);
                let button = widgets::small_button(ui, icons::USE_SELECTED, USE_SELECTED_POINT);

                let response = ui.add_enabled(point.is_some(), button);
                let response = if point.is_some() {
                    response
                } else {
                    response.on_disabled_hover_text(SELECT_ONE_POINT)
                };

                if response.clicked()
                    && let Some(point) = point
                {
                    tidying.datum = point;
                    tidying.datum_fallback = false;
                    tidying.excluded.clear();
                }

                if tidying.datum != EntityId::ORIGIN {
                    let origin = widgets::small_button(
                        ui,
                        icons::command(Command::DimensionFromDatum),
                        USE_ORIGIN,
                    );

                    if ui.add(origin).clicked() {
                        tidying.datum = EntityId::ORIGIN;
                        tidying.datum_fallback = false;
                        tidying.excluded.clear();
                    }
                }
            });
            ui.end_row();

            if tidying.datum_fallback {
                widgets::caption(ui, "");
                wrapped(
                    ui,
                    widgets::muted(
                        "Selection is not a point; measuring from the origin instead.",
                        ui,
                    ),
                );
                ui.end_row();
            }

            return;
        }

        widgets::caption(ui, TOLERANCE);

        let choices: Vec<(&str, &str)> = Looseness::ALL
            .iter()
            .map(|looseness| (looseness.label(), looseness_help(*looseness)))
            .collect();
        let chosen = Looseness::ALL
            .iter()
            .position(|looseness| *looseness == tidying.looseness)
            .unwrap_or_default();

        if let Some(index) = widgets::segmented(ui, &choices, chosen)
            && let Some(looseness) = Looseness::ALL.get(index)
        {
            tidying.looseness = *looseness;
        }

        ui.end_row();
    });

    if let Some(sketch) = model.settled_sketch(feature)
        && tidying.task != Task::Dimensions
    {
        let tolerance = tidying.looseness.tolerance(sketch);

        wrapped(
            ui,
            widgets::muted(
                format!(
                    "Within {} and {}",
                    model.units().measured_length(tolerance.distance),
                    model.units().angle_text_of_radians(tolerance.angle)
                ),
                ui,
            ),
        );
    }

    if tidying.task == Task::Relations {
        ui.add_space(SPACE_S);

        for kind in RelationKind::ALL {
            let mut chosen = tidying.kinds.contains(&kind);

            if widgets::checkbox(ui, &mut chosen, kind.label()).changed() {
                if chosen {
                    tidying.kinds.insert(kind);
                } else {
                    tidying.kinds.remove(&kind);
                }
            }
        }
    }
}

fn looseness_help(looseness: Looseness) -> &'static str {
    match looseness {
        Looseness::Tight => "Only what is drawn almost exactly, as in an imported drawing",
        Looseness::Normal => "What is drawn with care",
        Looseness::Loose => "What is sketched roughly by hand",
    }
}

fn found_proposal(
    ui: &mut Ui,
    model: &Model,
    feature: FeatureId,
    task: Task,
    found: &Found,
    excluded: &mut BTreeSet<usize>,
    shown: &mut Shown,
) {
    let units = model.units();
    match (&found.proposal, task) {
        (Proposal::Relations(kept), Task::Relations) => {
            if kept.constraints.is_empty() {
                widgets::callout(ui, Tone::Success, |ui| wrapped(ui, NO_RELATIONS));
                return;
            }

            constraints_list(
                ui,
                (feature, &found.sketch, kept),
                (units, true),
                excluded,
                shown,
            );
        }

        (Proposal::Dimensions(kept), Task::Dimensions) => {
            if kept.constraints.is_empty() {
                widgets::callout(ui, Tone::Success, |ui| wrapped(ui, NO_DIMENSIONS));
                return;
            }

            constraints_list(
                ui,
                (feature, &found.sketch, kept),
                (units, false),
                excluded,
                shown,
            );
        }

        (Proposal::Flaws(flaws), Task::Check) => {
            if flaws.is_empty() {
                widgets::callout(ui, Tone::Success, |ui| wrapped(ui, NO_FLAWS));
                return;
            }

            flaws_list(ui, model, feature, &found.sketch, flaws, shown);
        }

        _ => {
            widgets::progress(WORKING).wrapping().show(ui);
        }
    }
}

fn datum_name(sketch: &Sketch, datum: EntityId) -> String {
    if datum == EntityId::ORIGIN {
        "the origin".to_owned()
    } else {
        sketch.entity_label(datum)
    }
}

fn footer_button(ui: &mut Ui, label: &str) -> bool {
    widgets::footer(ui, |ui| {
        ui.add(widgets::primary_button(ui, label)).clicked()
    })
}

fn constraints_list(
    ui: &mut Ui,
    (feature, sketch, kept): (FeatureId, &Sketch, &Kept),
    (units, relations): (Units, bool),
    excluded: &mut BTreeSet<usize>,
    shown: &mut Shown,
) {
    let freedom = match kept.degrees_of_freedom {
        0 => "Adding them leaves the sketch fully constrained.".to_owned(),
        left => format!(
            "Adding them leaves {}.",
            tidying::count(left, "degree of freedom", "degrees of freedom")
        ),
    };

    wrapped(ui, freedom);
    ui.add_space(SPACE_S);
    shown.previewed = pickables(
        feature,
        kept.constraints
            .iter()
            .enumerate()
            .filter(|(index, _)| !excluded.contains(index))
            .flat_map(|(_, constraint)| constraint.entities()),
    );

    let mut groups: Vec<(&str, Vec<(usize, &Constraint)>)> = Vec::new();

    for (index, constraint) in kept.constraints.iter().enumerate() {
        let title = match RelationKind::of(constraint) {
            Some(kind) if relations => kind.label(),
            Some(_) | None => "Dimensions",
        };
        match groups.iter_mut().find(|(known, _)| *known == title) {
            Some((_, members)) => members.push((index, constraint)),
            None => groups.push((title, vec![(index, constraint)])),
        }
    }

    for (title, members) in groups {
        ui.label(widgets::section_title(&format!(
            "{title} ({})",
            members.len()
        )));
        ui.add_space(SPACE_S);
        widgets::card(ui, |ui| {
            for (index, constraint) in members.iter().take(MAX_LISTED) {
                let mut text = sketch.describe(constraint);

                if constraint.dimension().is_some()
                    && let Some(value) = sketch.measured(constraint)
                {
                    text = format!("{text}: {}", units.measured_length(value));
                }

                let mut keep = !excluded.contains(index);

                let row = widgets::checkbox(ui, &mut keep, &text);

                if row.changed() {
                    if keep {
                        excluded.remove(index);
                    } else {
                        excluded.insert(*index);
                    }
                }

                if row.hovered() {
                    shown.previewed = pickables(feature, constraint.entities());
                }
            }

            if members.len() > MAX_LISTED {
                ui.label(widgets::muted(
                    format!("and {} more", members.len() - MAX_LISTED),
                    ui,
                ));
            }
        });
        ui.add_space(SPACE_S);
    }
}

fn flaws_list(
    ui: &mut Ui,
    model: &Model,
    feature: FeatureId,
    sketch: &Sketch,
    flaws: &[(Flaw, Fix)],
    shown: &mut Shown,
) {
    let units = model.units();

    shown.previewed = pickables(feature, flaws.iter().flat_map(|(flaw, _)| subjects(flaw)));

    let mut fixed: Option<(String, Vec<&Fix>)> = None;

    widgets::card(ui, |ui| {
        for (flaw, fix) in flaws.iter().take(MAX_LISTED) {
            let (problem, remedy) = words(sketch, flaw, units);
            let row = ui.add(
                Label::new(problem)
                    .wrap_mode(TextWrapMode::Wrap)
                    .sense(Sense::hover()),
            );

            if row.hovered() {
                shown.previewed = pickables(feature, subjects(flaw));
            }

            ui.horizontal_wrapped(|ui| {
                if fix.is_empty() {
                    ui.label(widgets::muted(remedy, ui));
                } else {
                    let button = widgets::small_button(ui, icons::FIX, &remedy);

                    if ui.add(button).clicked() {
                        fixed = Some((remedy.clone(), vec![fix]));
                    }
                }
            });
            ui.add_space(SPACE_S);
        }

        if flaws.len() > MAX_LISTED {
            ui.label(widgets::muted(
                format!("and {} more", flaws.len() - MAX_LISTED),
                ui,
            ));
        }
    });

    if let Some((label, fixes)) = fixed {
        shown.actions.push(Action::Apply(tidying::fixes_transaction(
            model, feature, label, &fixes,
        )));
    }
}

fn subjects(flaw: &Flaw) -> Vec<EntityId> {
    match *flaw {
        Flaw::NearlyJoined { first, second, .. } => vec![first, second],
        Flaw::LiesOn { curve, on } => vec![curve, on],
        Flaw::Overlaps { curve, other } => vec![curve, other],
        Flaw::NoLength { curve } => vec![curve],
    }
}

fn owner(sketch: &Sketch, point: EntityId) -> String {
    sketch
        .entities_using(point)
        .into_iter()
        .find(|user| !matches!(sketch.entity(*user), Some(Entity::Point(_)) | None))
        .map_or_else(
            || sketch.entity_label(point),
            |curve| sketch.entity_label(curve),
        )
}

pub fn words(sketch: &Sketch, flaw: &Flaw, units: Units) -> (String, String) {
    let label = |entity: EntityId| sketch.entity_label(entity);
    match *flaw {
        Flaw::NearlyJoined { first, second, gap } => (
            format!(
                "Ends of {} and {} are {} apart but not joined",
                owner(sketch, first),
                owner(sketch, second),
                units.measured_length(gap)
            ),
            "Join them".to_owned(),
        ),
        Flaw::LiesOn { curve, on } => (
            format!("{} lies on {}", label(curve), label(on)),
            format!("Delete {}", label(curve)),
        ),
        Flaw::Overlaps { curve, other } => (
            format!(
                "{} overlaps {} along part of it",
                label(curve),
                label(other)
            ),
            "Trim one of them where the other begins".to_owned(),
        ),
        Flaw::NoLength { curve } => (
            format!("{} has no length", label(curve)),
            format!("Delete {}", label(curve)),
        ),
    }
}

fn pickables(feature: FeatureId, entities: impl IntoIterator<Item = EntityId>) -> Vec<Pickable> {
    let unique: BTreeSet<EntityId> = entities
        .into_iter()
        .filter(|entity| !entity.is_reference())
        .collect();
    unique
        .into_iter()
        .map(|entity| Pickable::SketchEntity { feature, entity })
        .collect()
}
