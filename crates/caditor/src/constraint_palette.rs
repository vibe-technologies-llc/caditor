use caditor_document::FeatureId;
use caditor_sketch::Sketch;
use egui::{Label, RichText, ScrollArea, Sides, Ui};

use crate::{
    appearance::{self, SPACE_S},
    commands::{Command, CommandFrame},
    constraint_names::{self, LineEnds},
    icons,
    panels::PanelState,
    ribbon::explained,
    selection::{Pickable, Selection},
    sketch_toolbar,
    sketch_tools::{ActivityChange, ConstraintTool},
    widgets::{self, PaletteButton},
};

pub const HINT: &str = "Select geometry to see the constraints and dimensions that fit it.";
pub const SHOW_ALL: &str = "Show all";
pub const SHOW_FITTING: &str = "Show only what fits";
const DELETE: &str = "Delete";
const TITLE: &str = "Constrain";
const NOTHING_FITS: &str = "No constraint or dimension fits this selection.";
const SHOW_ALL_HOVER: &str =
    "List every constraint and dimension, with what to select for those that do not fit";
const SHOW_FITTING_HOVER: &str = "List only what fits the selection";
const COLUMNS: usize = 2;
pub const MOST_OF_THE_PANEL: f32 = 0.5;
const ADD_CONSTRAINT: &str = "Add constraint";
const ADD_DIMENSION: &str = "Add dimension";

struct Entry {
    command: Command,
    glyph: &'static str,
    label: &'static str,
    name: String,
    description: &'static str,
    selected: bool,
}

impl Entry {
    fn of(tool: ConstraintTool) -> Self {
        Self {
            command: Command::Constraint(tool),
            glyph: icons::constraint(tool),
            label: short_label(tool),
            name: tool.label().to_owned(),
            description: tool.description(),
            selected: false,
        }
    }

    fn activity(commands: &CommandFrame<'_>) -> Self {
        let command = Command::ToggleConstraintActive;
        let enabling = commands
            .offers()
            .iter()
            .find(|offer| offer.command == command)
            .and_then(|offer| offer.detail.as_deref())
            .is_some_and(ActivityChange::enables);
        let label = if enabling {
            sketch_toolbar::ENABLE_LABEL
        } else {
            sketch_toolbar::DISABLE_LABEL
        };
        Self {
            command,
            glyph: icons::command(command),
            label,
            name: label.to_owned(),
            description: sketch_toolbar::DISABLE_HELP,
            selected: false,
        }
    }

    fn automatic() -> Self {
        Self {
            command: Command::FindRelations,
            glyph: icons::command(Command::FindRelations),
            label: "Automatic",
            name: "Constrain automatically".to_owned(),
            description: "Find the relations the drawing already shows and offer to add them",
            selected: false,
        }
    }

    fn deletion() -> Self {
        Self {
            command: Command::DeleteSelection,
            glyph: icons::DELETE,
            label: DELETE,
            name: "Delete the selection".to_owned(),
            description: "Remove what is selected from the sketch",
            selected: false,
        }
    }

    fn construction(selected: bool) -> Self {
        Self {
            command: Command::Construction,
            glyph: icons::CONSTRUCTION,
            label: sketch_toolbar::CONSTRUCTION_LABEL,
            name: sketch_toolbar::CONSTRUCTION_LABEL.to_owned(),
            description: sketch_toolbar::CONSTRUCTION_HELP,
            selected,
        }
    }
}

fn short_label(tool: ConstraintTool) -> &'static str {
    match tool {
        ConstraintTool::HorizontalDistance => "Horizontal",
        ConstraintTool::VerticalDistance => "Vertical",
        _ => tool.label(),
    }
}

pub fn show(
    ui: &mut Ui,
    commands: &CommandFrame<'_>,
    selected: &Selected,
    drawing_construction: bool,
    most: f32,
    state: &mut PanelState,
) {
    widgets::card(ui, |ui| {
        ui.set_min_width(ui.available_width());
        heading(ui, selected, state);

        let listed = |dimensions: bool| -> Vec<Entry> {
            ConstraintTool::ALL
                .into_iter()
                .filter(|tool| tool.is_dimension() == dimensions)
                .filter(|tool| {
                    state.every_constraint_shown || fits(commands, Command::Constraint(*tool))
                })
                .map(Entry::of)
                .collect()
        };
        let relating = listed(false);
        let measuring = listed(true);
        let changing = [
            (!matches!(selected, Selected::Constraint(_)))
                .then(|| Entry::construction(drawing_construction)),
            fits(commands, Command::ToggleConstraintActive).then(|| Entry::activity(commands)),
            fits(commands, Command::DeleteSelection).then(Entry::deletion),
            matches!(selected, Selected::Nothing).then(Entry::automatic),
        ];
        let changing: Vec<Entry> = changing.into_iter().flatten().collect();

        let words = match selected {
            Selected::Nothing => Some(HINT),
            Selected::Constraint(_) => None,
            Selected::Geometry(_) | Selected::Several(_) => Some(NOTHING_FITS),
        };

        if let Some(words) = words.filter(|_| relating.is_empty() && measuring.is_empty()) {
            ui.add(Label::new(widgets::muted(words, ui)).wrap());
        }

        ScrollArea::vertical()
            .id_salt("fitting-constraints")
            .max_height(most)
            .min_scrolled_height(most)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let groups = [
                    (Some(ADD_CONSTRAINT), relating),
                    (Some(ADD_DIMENSION), measuring),
                    (None, changing),
                ];
                let shown = groups.iter().filter(|(_, group)| !group.is_empty());

                for (place, (caption, group)) in shown.enumerate() {
                    if place > 0 {
                        ui.add_space(SPACE_S);
                    }

                    if let Some(caption) = caption {
                        ui.label(widgets::muted(*caption, ui).small());
                    }

                    grid(ui, commands, state, group);
                }

                widgets::follow_keyboard_focus(ui);
            });
    });
}

fn heading(ui: &mut Ui, selected: &Selected, state: &mut PanelState) {
    let (label, hover) = if state.every_constraint_shown {
        (SHOW_FITTING, SHOW_FITTING_HOVER)
    } else {
        (SHOW_ALL, SHOW_ALL_HOVER)
    };

    let link = RichText::new(label).color(appearance::tokens(ui).accent_text);

    Sides::new().shrink_left().truncate().show(
        ui,
        |ui| {
            ui.label(widgets::strong(selected.title()));
        },
        |ui| {
            if widgets::link_label(ui, link).on_hover_text(hover).clicked() {
                state.every_constraint_shown = !state.every_constraint_shown;
            }
        },
    );
}

fn fits(commands: &CommandFrame<'_>, command: Command) -> bool {
    commands.awaits(command)
        || commands
            .offers()
            .iter()
            .any(|offer| offer.command == command && offer.availability.is_ok())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Selected {
    Nothing,
    Geometry(String),
    Constraint(String),
    Several(usize),
}

impl Selected {
    pub fn of(selection: &Selection, feature: FeatureId, sketch: &Sketch, ends: &LineEnds) -> Self {
        let mut items = selection.iter().filter_map(|item| match item {
            Pickable::SketchEntity {
                feature: owner,
                entity,
            } if owner == feature => Some(Self::Geometry(sketch.entity_label(entity))),

            Pickable::SketchConstraint {
                feature: owner,
                constraint,
            } if owner == feature => {
                let definition = sketch.constraint(constraint)?;
                let subject = constraint_names::measured(sketch, ends, definition);

                Some(Self::Constraint(format!(
                    "{} · {subject}",
                    definition.kind_name()
                )))
            }

            _ => None,
        });

        match (items.next(), items.count()) {
            (None, _) => Self::Nothing,
            (Some(only), 0) => only,
            (Some(_), more) => Self::Several(more + 1),
        }
    }

    fn title(&self) -> String {
        match self {
            Self::Nothing => TITLE.to_owned(),
            Self::Geometry(name) | Self::Constraint(name) => name.clone(),
            Self::Several(count) => format!("{count} selected"),
        }
    }
}

fn grid(ui: &mut Ui, commands: &CommandFrame<'_>, state: &mut PanelState, entries: &[Entry]) {
    let gap = ui.spacing().item_spacing.x;
    let width = (ui.available_width() - gap * (COLUMNS as f32 - 1.0)) / COLUMNS as f32;

    for row in entries.chunks(COLUMNS) {
        ui.horizontal(|ui| {
            for entry in row {
                if button(ui, commands, entry, width) {
                    state.requested.push(entry.command);
                }
            }
        });
    }
}

fn button(ui: &mut Ui, commands: &CommandFrame<'_>, entry: &Entry, width: f32) -> bool {
    let refusal = commands
        .offers()
        .iter()
        .find(|offer| offer.command == entry.command)
        .and_then(|offer| offer.availability.as_ref().err());
    let help = match refusal {
        None => Ok(commands.with_keys(entry.command, entry.description)),

        Some(reason) => {
            Err(commands.with_keys(entry.command, &format!("{}. {reason}", entry.description)))
        }
    };

    let response = ui
        .add_enabled_ui(help.is_ok(), |ui| {
            ui.add(PaletteButton {
                glyph: entry.glyph,
                label: entry.label,
                name: &entry.name,
                selected: entry.selected,
                width,
            })
        })
        .inner;
    explained(response, &entry.name, &help).clicked()
}
