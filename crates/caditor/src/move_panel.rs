use caditor_document::{
    AxisTurn, Feature, FeatureId, Move, MoveAxis, Transaction, TurnCentre, capitalized,
    describe_axis,
};
use caditor_expression::{Dimension, Expression};
use egui::{Id, RichText, Ui};

use crate::{
    feature_fields::{self, AxisRow, Picker, Quantity, Rule, Segment},
    model::{Action, Model},
    move_tools::{self, MoveError},
    reference_picking::Slot,
    selection::Selection,
    widgets,
};

pub const DESCRIPTION: &str = "Turns the body about the axes through the origin, then shifts it";
pub const CENTRED_DESCRIPTION: &str =
    "Turns the body about the axes through the centre of its box, then shifts it";
pub const AXIS_DESCRIPTION: &str = "Turns the body about the chosen axis, then shifts it";
pub const COPY_DESCRIPTION: &str = "Makes a new body from a copy of the body, turned about the axes through the origin, then \
     shifted; the original stays where it is";
pub const CENTRED_COPY_DESCRIPTION: &str = "Makes a new body from a copy of the body, turned about the axes through the centre of its \
     box, then shifted; the original stays where it is";
pub const AXIS_COPY_DESCRIPTION: &str = "Makes a new body from a copy of the body, turned about the chosen axis, then shifted; the \
     original stays where it is";
pub const TURN_ABOUT: &str = "Turn about";
pub const ABOUT_CENTRE: &str = "Centre";
pub const ABOUT_ORIGIN: &str = "Origin";
pub const ABOUT_AXIS: &str = "Axis";
pub const AXIS: &str = "Axis";
pub const ANGLE: &str = "Angle";

pub fn distance_caption(axis: MoveAxis) -> String {
    format!("Move along {}", axis.name())
}

pub fn turn_caption(axis: MoveAxis) -> String {
    format!("Turn about {}", axis.name())
}
pub const RESULT: &str = "Result";
pub const MOVE_BODY: &str = "Move body";
pub const NEW_BODY: &str = "New body";
const MOVE_BODY_HOVER: &str = "The body itself moves";
const NEW_BODY_HOVER: &str = "A moved copy becomes a body of its own, and the original stays where \
                              it is";
pub const DIRECTIONS: &str = "Directions";
pub const FRAME_DESCRIPTION: &str = "Turns about and shifts along the X, Y and Z axes of the \
                                     coordinate system, and about its origin when turning about \
                                     the origin";
const PICK_HOVER: &str = "Turn about the selected axis, straight edge, round face or sketch line";
pub const BODIES: &str = "Bodies";
const ADD_BODIES_HOVER: &str = "Move the selected bodies too";
const STOP_MOVING_BODY: &str = "Stop moving this body";
const LAST_BODY_HOVER: &str = "The move needs a body: add another before leaving this one out";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Centre {
    Body,
    Origin,
    Axis,
}

impl Centre {
    const ALL: [Self; 3] = [Self::Body, Self::Origin, Self::Axis];

    fn of(about: &TurnCentre) -> Self {
        match about {
            TurnCentre::Body => Self::Body,
            TurnCentre::Origin => Self::Origin,
            TurnCentre::Axis(_) => Self::Axis,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Body => ABOUT_CENTRE,
            Self::Origin => ABOUT_ORIGIN,
            Self::Axis => ABOUT_AXIS,
        }
    }

    fn hover(self) -> &'static str {
        match self {
            Self::Body => {
                "Turn about axes through the centre of the body's box, so it turns in place"
            }

            Self::Origin => "Turn about the X, Y and Z axes through the origin",

            Self::Axis => {
                "Turn by one angle about an axis, straight edge, round face or sketch line"
            }
        }
    }

    fn description(self, copy: bool) -> &'static str {
        match (copy, self) {
            (false, Self::Origin) => DESCRIPTION,
            (false, Self::Body) => CENTRED_DESCRIPTION,
            (false, Self::Axis) => AXIS_DESCRIPTION,
            (true, Self::Origin) => COPY_DESCRIPTION,
            (true, Self::Body) => CENTRED_COPY_DESCRIPTION,
            (true, Self::Axis) => AXIS_COPY_DESCRIPTION,
        }
    }
}

fn is_zero(expression: &Expression) -> bool {
    matches!(
        expression,
        Expression::Number(value) | Expression::Measure(value, _) if *value == 0.0
    )
}

struct Panel<'a> {
    model: &'a Model,
    selection: &'a Selection,
    feature: &'a Feature,
    movement: &'a Move,
    actions: &'a mut Vec<Action>,
}

impl Panel<'_> {
    fn id(&self) -> FeatureId {
        self.feature.id()
    }

    fn change(&self, movement: Move) -> Result<Transaction, MoveError> {
        move_tools::checked_change(self.model, self.id(), movement)
    }

    fn centre_row(&mut self, ui: &mut Ui) {
        let current = Centre::of(&self.movement.about);
        let segments = Centre::ALL
            .into_iter()
            .map(|centre| Segment {
                label: centre.label(),
                hover: centre.hover(),
                change: (centre != current).then(|| {
                    let about = match centre {
                        Centre::Body => Move {
                            about: TurnCentre::Body,
                            ..self.movement.clone()
                        },
                        Centre::Origin => Move {
                            about: TurnCentre::Origin,
                            ..self.movement.clone()
                        },

                        Centre::Axis => {
                            let axis =
                                move_tools::first_axis(self.model, self.selection, self.id())?;
                            move_tools::about_axis(self.movement, axis)
                        }
                    };
                    self.change(about)
                }),
            })
            .collect();
        let chosen = feature_fields::segmented_row(ui, TURN_ABOUT, &self.feature.name, segments);

        self.actions.extend(chosen);
    }

    fn frame_row(&mut self, ui: &mut Ui) {
        let row = feature_fields::FrameRow {
            feature: self.id(),
            salt: "move-frame",
            caption: DIRECTIONS,
            current: self.movement.frame,
        };
        let chosen = feature_fields::frame_row(ui, self.model.document(), &row, |frame| {
            self.change(Move {
                frame,
                ..self.movement.clone()
            })
        });

        self.actions.extend(chosen);

        if self.movement.frame.is_some() {
            feature_fields::description_row(ui, FRAME_DESCRIPTION);
        }
    }

    fn axis_rows(&mut self, ui: &mut Ui, turn: &AxisTurn) {
        let (model, id) = (self.model, self.id());

        let row = AxisRow {
            caption: AXIS,
            shown: Some(capitalized(&describe_axis(model.document(), &turn.axis))),
            picker: Picker {
                feature: id,
                slot: Slot::MoveAxis,
                selected: feature_fields::offered_change(
                    ui.ctx(),
                    model,
                    self.selection,
                    (id, Slot::MoveAxis),
                    || move_tools::axis_change(model, self.selection, id, self.movement),
                ),
                hover: PICK_HOVER,
            },
        };
        let listed = || {
            feature_fields::model_axis_choices(model, id, Some(&turn.axis), &|axis| {
                self.change(move_tools::about_axis(self.movement, axis))
            })
        };
        let mut actions = Vec::new();

        feature_fields::axis_row(ui, model, row, Some(&listed), &mut actions);
        self.actions.extend(actions);
        self.angle_row(ui, turn);
    }

    fn angle_row(&mut self, ui: &mut Ui, turn: &AxisTurn) {
        let id = self.id();
        let movement = self.movement;
        let quantity = Quantity {
            feature: id,
            id: Id::unique(("move-field", "angle", 0, id)),
            expression: &turn.angle,
            dimension: Dimension::ANGLE,
            rule: Rule::Any,
        };

        let drafting =
            feature_fields::expression_row_drafting(ui, self.model, ANGLE, quantity, |angle| {
                self.change(Move {
                    about: TurnCentre::Axis(Box::new(AxisTurn {
                        axis: turn.axis.clone(),
                        angle,
                    })),
                    ..movement.clone()
                })
            });

        self.actions.extend(drafting.into_actions(id));
    }

    fn distance_row(&mut self, ui: &mut Ui, axis: MoveAxis) {
        let id = self.id();
        let movement = self.movement;

        let quantity = Quantity {
            feature: id,
            id: Id::unique(("move-field", "offset", axis.index(), id)),
            expression: axis.of(&movement.offset),
            dimension: Dimension::LENGTH,
            rule: Rule::Any,
        };
        let drafting = feature_fields::expression_row_drafting(
            ui,
            self.model,
            &distance_caption(axis),
            quantity,
            |value| {
                let mut changed = movement.clone();

                *axis.of_mut(&mut changed.offset) = value;
                self.change(changed)
            },
        );

        self.actions.extend(drafting.into_actions(id));
    }

    fn turn_row(&mut self, ui: &mut Ui, axis: MoveAxis) {
        let id = self.id();
        let movement = self.movement;

        let quantity = Quantity {
            feature: id,
            id: Id::unique(("move-field", "turn", axis.index(), id)),
            expression: axis.of(&movement.turn),
            dimension: Dimension::ANGLE,
            rule: Rule::Any,
        };
        let drafting = feature_fields::expression_row_drafting(
            ui,
            self.model,
            &turn_caption(axis),
            quantity,
            |value| {
                let mut changed = movement.clone();

                *axis.of_mut(&mut changed.turn) = value;
                self.change(changed)
            },
        );

        self.actions.extend(drafting.into_actions(id));
    }

    fn result_row(&mut self, ui: &mut Ui) {
        let current = self.movement.copy;
        let segments = [
            (false, MOVE_BODY, MOVE_BODY_HOVER),
            (true, NEW_BODY, NEW_BODY_HOVER),
        ]
        .into_iter()
        .map(|(copy, label, hover)| Segment {
            label,
            hover,
            change: (copy != current).then(|| {
                self.change(Move {
                    copy,
                    ..self.movement.clone()
                })
            }),
        })
        .collect();
        let chosen = feature_fields::segmented_row(ui, RESULT, &self.feature.name, segments);

        self.actions.extend(chosen);
    }

    fn apply(&mut self, change: Result<Transaction, MoveError>) {
        self.actions
            .push(feature_fields::applied(&self.feature.name, change));
    }

    fn bodies_rows(&mut self, ui: &mut Ui) {
        let document = self.model.document();
        let bodies: Vec<FeatureId> = self.movement.bodies().collect();
        let only = bodies.len() == 1;
        let mut dropped = None;

        for (index, body) in bodies.iter().enumerate() {
            if index == 0 {
                widgets::caption(ui, BODIES);
            } else {
                ui.label("");
            }

            match document.body_label(*body) {
                Some(name) => {
                    let hover = if only {
                        LAST_BODY_HOVER
                    } else {
                        STOP_MOVING_BODY
                    };

                    ui.add_enabled_ui(!only, |ui| {
                        if widgets::removable_row(ui, RichText::new(name), hover) {
                            dropped = Some(*body);
                        }
                    });
                }

                None => feature_fields::missing(ui, feature_fields::MISSING_BODY),
            }

            ui.end_row();
        }

        if let Some(body) = dropped {
            let change = move_tools::without_body(self.model, self.id(), self.movement, body);

            self.apply(change);
        }

        ui.label("");

        let picker = Picker {
            feature: self.id(),
            slot: Slot::MoveBodies,
            selected: feature_fields::offered_change(
                ui.ctx(),
                self.model,
                self.selection,
                (self.id(), Slot::MoveBodies),
                || move_tools::added_bodies(self.model, self.selection, self.id(), self.movement),
            ),
            hover: ADD_BODIES_HOVER,
        };

        ui.vertical(|ui| {
            feature_fields::reference_picker(ui, self.model, picker, self.actions);
        });
        ui.end_row();
    }
}

pub fn show(
    ui: &mut Ui,
    model: &Model,
    selection: &Selection,
    actions: &mut Vec<Action>,
    feature: &Feature,
    movement: &Move,
) {
    let mut panel = Panel {
        model,
        selection,
        feature,
        movement,
        actions,
    };

    widgets::properties(ui, ("move-properties", feature.id()), |ui| {
        let centre = Centre::of(&movement.about);

        feature_fields::description_row(ui, centre.description(movement.copy));
        panel.centre_row(ui);
        panel.frame_row(ui);

        if let Some(turn) = movement.about.axis_turn() {
            panel.axis_rows(ui, turn);
        }

        for axis in MoveAxis::ALL {
            if centre != Centre::Axis || !is_zero(axis.of(&movement.turn)) {
                panel.turn_row(ui, axis);
            }
        }

        for axis in MoveAxis::ALL {
            panel.distance_row(ui, axis);
        }

        panel.result_row(ui);
        panel.bodies_rows(ui);
    });
}
