use std::{borrow::Cow, fmt::Display, sync::Arc};

use caditor_document::{Feature, FeatureId, FeatureKind};
use caditor_sketch::{Constraint, ConstraintId, EntityId, Sketch};
use egui::{
    Align, Align2, CornerRadius, FontId, Id, Label, Layout, Popup, Rect, RectAlign, Response,
    RichText, TextStyle, TextWrapMode, Ui, Vec2, WidgetText, vec2,
};
use thiserror::Error;

use crate::{
    annotations,
    appearance::{
        self, CONTROL_HEIGHT, ICON_SIZE, SPACE_M, SPACE_S, SPACE_XS, Tokens, WIDGET_RADIUS,
    },
    body_picks::{self, BodyPick, Projections, Staged, Unstaged},
    body_snap::BodySnaps,
    commands::{self, Command, CommandFrame, Reason},
    constraint_trial::{ConstraintTrial, Intent},
    editing::{ActiveSketch, CancelRefusal, EditingCommand, SketchEditing, Tool},
    feature_tree::count,
    fonts, icons, layout,
    menu_bar::MenuEntries,
    model::{Action, Model, Notice},
    panels::{Focus, PanelState},
    queued::{self, Pending},
    ribbon::{self, GroupMenu, explained},
    section::SectionCommand,
    selection::Selection,
    shape_modes::{ShapeMode, ShapeModes},
    sketch_drag::{self, MoveError, Moving, SelectionError},
    sketch_status::{self, SketchSummary, StatusRequest},
    sketch_tools::{
        self, ActivityChange, Added, Adding, BreakChange, ConstraintOfferError, ConstraintTool,
        ConstructionChange, DegreeChange, DegreeStep, HandleChange, RespaceChange,
        SketchChangeError, SplinePointChange, SplitChange, UnlinkChange,
    },
    solid_tools::Sweep,
    toggles::ToggleStates,
    units::Units,
    widgets::{self, ArrowMenu, ToolButton},
};

pub const FINISH_LABEL: &str = "Finish sketch";
pub const CANCEL_LABEL: &str = "Cancel sketch";
const CANCEL_HELP: &str = "Leave the sketch and take back every change made since it was entered";
pub const ARC_LABEL: &str = "Arc";
pub const ARC_WAYS_LABEL: &str = "Ways to draw an arc";
pub const ARC_TOOLS: [Tool; 3] = [Tool::Arc, Tool::ThreePointArc, Tool::TangentArc];
pub const CURVE_LABEL: &str = "Curve";
pub const CURVE_WAYS_LABEL: &str = "Ways to draw a curve";
pub const POLYGON_LABEL: &str = "Polygon";
pub const POLYGON_WAYS_LABEL: &str = "Polygon, Spur gear, or Text";
pub const POLYGON_TOOLS: [Tool; 3] = [Tool::Polygon, Tool::Gear, Tool::Text];
pub const CURVE_TOOLS: [Tool; 4] = [
    Tool::Spline,
    Tool::Ellipse,
    Tool::EllipticalArc,
    Tool::Conic,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GroupChoice {
    Tool(Tool),
    Way(ShapeMode),
}
const ARC_GROUP: ToolGroup = ToolGroup {
    tools: &ARC_TOOLS,
    label: ARC_LABEL,
    ways: ARC_WAYS_LABEL,
    id: "sketch-bar-arc",
};
const CURVE_GROUP: ToolGroup = ToolGroup {
    tools: &CURVE_TOOLS,
    label: CURVE_LABEL,
    ways: CURVE_WAYS_LABEL,
    id: "sketch-bar-curve",
};
const POLYGON_GROUP: ToolGroup = ToolGroup {
    tools: &POLYGON_TOOLS,
    label: POLYGON_LABEL,
    ways: POLYGON_WAYS_LABEL,
    id: "sketch-bar-polygon",
};
const TOOL_GROUPS: [ToolGroup; 3] = [ARC_GROUP, POLYGON_GROUP, CURVE_GROUP];

struct ToolGroup {
    tools: &'static [Tool],
    label: &'static str,
    ways: &'static str,
    id: &'static str,
}

impl ToolGroup {
    fn of(tool: Tool) -> Option<&'static ToolGroup> {
        TOOL_GROUPS.iter().find(|group| group.tools.contains(&tool))
    }

    fn leads_with(&self, tool: Tool) -> bool {
        self.tools.first() == Some(&tool)
    }
}
#[cfg(test)]
pub const OFF_RIBBON: [Tool; 5] = [
    Tool::Intersect,
    Tool::RectangularPattern,
    Tool::CircularPattern,
    Tool::TangentCircle,
    Tool::BlendCurve,
];
pub const WAYS_OFF_RIBBON: [Tool; 1] = [Tool::Line];
pub const OFF_RIBBON_CONSTRAINTS: [ConstraintTool; 1] = [ConstraintTool::Curvature];
pub const CURVE_FROM_GEOMETRY_TOOLS: Partners = Partners {
    host: Tool::Offset,
    others: &[Tool::TangentCircle, Tool::BlendCurve],
    name: "Draw from existing curves",
};
pub const COPYING_TOOLS: Partners = Partners {
    host: Tool::Mirror,
    others: &[Tool::RectangularPattern, Tool::CircularPattern],
    name: "Mirror or repeat geometry",
};
pub const MODEL_GEOMETRY_TOOLS: Partners = Partners {
    host: Tool::Project,
    others: &[Tool::Intersect],
    name: "Bring in model geometry",
};

pub const TRIMMING_TOOLS: Partners = Partners {
    host: Tool::Trim,
    others: &[Tool::Extend],
    name: "Cut or lengthen curves",
};
pub const CORNER_TOOLS: Partners = Partners {
    host: Tool::Fillet,
    others: &[Tool::Chamfer],
    name: "Round or cut a corner",
};

pub struct Partners {
    host: Tool,
    others: &'static [Tool],
    pub name: &'static str,
}

impl Partners {
    pub fn tools(&self) -> Vec<Tool> {
        std::iter::once(self.host)
            .chain(self.others.iter().copied())
            .collect()
    }

    #[cfg(test)]
    pub fn contents(&self) -> String {
        menu_contents(&self.tools(), Some(self.host))
    }
}

fn menu_contents(tools: &[Tool], ways_of: Option<Tool>) -> String {
    let named: Vec<&str> = tools.iter().map(|tool| tool.label()).collect();
    let listed = ribbon::listed(&named);
    let ways: Vec<&str> = ways_of
        .into_iter()
        .flat_map(ShapeMode::of_tool)
        .map(ShapeMode::label)
        .collect();
    if ways.is_empty() {
        listed
    } else {
        format!("{listed}. Ways: {}", ribbon::listed(&ways))
    }
}

fn ways_listed(tool: Tool) -> String {
    let ways: Vec<&str> = ShapeMode::of_tool(tool).map(ShapeMode::label).collect();
    ribbon::listed(&ways)
}
pub const DELETE_LABEL: &str = "Delete";
pub const MOVE_LABEL: &str = "Move";
pub const SELECT_ALL_LABEL: &str = "Select all";
pub const CONSTRUCTION_LABEL: &str = "Construction";
pub const DISABLE_LABEL: &str = "Disable";
pub const ENABLE_LABEL: &str = "Enable";
const SELECT_KEY: &str = "Esc once nothing is being drawn or picked";
const FINISH_KEYS: &str = "Esc with Select active and nothing selected";
pub const DISABLE_HELP: &str = "A disabled constraint stays in the sketch but no longer holds; a disabled dimension shows the measured value instead";
const ENABLE_HELP: &str = "Make the selected constraints hold again";
pub const REFERENCE_ADDED: &str = "That size is already determined by the other constraints, so the dimension shows the measured value as a reference; enable it to make it drive instead";
const SWEEP_HELP: &str = "Finish the sketch and make a solid from its closed regions";
const DELETE_HELP: &str =
    "Delete the selected geometry and constraints, and the constraints on that geometry";
const MOVE_HELP: &str =
    "Move, rotate or scale the selected geometry with handles, or type a position or offset";
const SELECT_ALL_HELP: &str = "Select all of the sketch's geometry";
pub const CONSTRUCTION_HELP: &str = "Make the selected curves construction geometry, or draw new curves as construction, which guides the sketch but makes no profile";
const START_CONSTRUCTION: &str =
    "Draw construction geometry, which guides the sketch but makes no profile";
const STOP_CONSTRUCTION: &str = "Draw ordinary geometry again";
const MAKE_CONSTRUCTION: &str =
    "Make the selected curves construction geometry, which guides the sketch but makes no profile";
const MAKE_ORDINARY: &str = "Make the selected curves ordinary geometry again";

const RIBBON: &str = "sketch-ribbon";
const COMPACT_RIBBON: &str = "sketch-ribbon-compact";
const COMPACT_DRAW_ROWS: usize = 2;
const HEADER_TEXT_MIN_WIDTH: f32 = 160.0;
const HEADER_TEXT_MAX_WIDTH: f32 = 240.0;
const HEADER_GAP: f32 = SPACE_M;
const HEADER_LINE_GAP: f32 = SPACE_S;
const HEADER_COUNT_GAP: f32 = SPACE_XS;
const BADGE_SIDE: f32 = CONTROL_HEIGHT;
const FINISH_HEIGHT: f32 = CONTROL_HEIGHT;
const FINISH_MARGIN: f32 = SPACE_XS;
const GEOMETRIC_COLUMNS: usize = 6;
const DIMENSION_COLUMNS: usize = 3;
const SELECT_MENU: &[&[Command]] = &[&[
    Command::SelectAll,
    Command::SelectFree,
    Command::SelectOpenEnds,
    Command::SelectRedundant,
]];
const DRAW_MENU: &[&[Command]] = &[
    &[
        Command::ChainArc,
        Command::ReverseArc,
        Command::MoreSides,
        Command::FewerSides,
        Command::MoreDegree,
        Command::FewerDegree,
    ],
    &[
        Command::TypeValue,
        Command::ToggleTypedDimensions,
        Command::DrawSymmetrically,
        Command::Section(SectionCommand::SliceSketch),
    ],
];
const MODIFY_MENU: &[&[Command]] = &[
    &[
        Command::SplitCurve,
        Command::BreakCurves,
        Command::RespaceFitSplines,
        Command::InsertSplinePoint,
        Command::RaiseSplineDegree,
        Command::LowerSplineDegree,
        Command::AddTangentHandle,
        Command::UnlinkProjection,
    ],
    &[
        Command::MoveGeometry,
        Command::RotateGeometry,
        Command::ScaleGeometry,
    ],
    &[
        Command::CopyGeometry,
        Command::CutGeometry,
        Command::PasteGeometry,
        Command::DeleteSelection,
    ],
    &[
        Command::ProjectSketch,
        Command::ProjectOutline,
        Command::IntersectBody,
    ],
];
const CONSTRAIN_MENU: &[&[Command]] = &[&[Command::FindRelations, Command::CheckSketch]];
const DIMENSION_MENU: &[&[Command]] = &[
    &[Command::ToggleConstraintActive, Command::DimensionFromDatum],
    &[Command::ToggleFirstDimensionScales],
];

pub fn group_menu_name(caption: &str) -> String {
    format!("Sketch {} commands", caption.to_lowercase())
}

fn menu_sections(group: Group) -> Vec<Vec<Command>> {
    let tools: Vec<Tool> = Tool::ALL
        .into_iter()
        .filter(|tool| match group {
            Group::Draw => tool.draws() || matches!(tool, Tool::Gear | Tool::Text),

            Group::Modify => {
                !tool.draws()
                    && !matches!(
                        tool,
                        Tool::Select | Tool::Gear | Tool::Text | Tool::Dimension
                    )
            }

            _ => false,
        })
        .collect();
    let tool_commands = tools.iter().copied().map(Command::SketchTool);
    let (lead, rest): (Vec<Command>, &[&[Command]]) = match group {
        Group::Header | Group::Solid => return Vec::new(),
        Group::Select => (vec![Command::SketchTool(Tool::Select)], SELECT_MENU),
        Group::Draw => (tool_commands.collect(), DRAW_MENU),
        Group::Modify => (
            std::iter::once(Command::Construction)
                .chain(tool_commands)
                .collect(),
            MODIFY_MENU,
        ),
        Group::Constrain => (constraint_commands(false).collect(), CONSTRAIN_MENU),
        Group::Dimension => (
            std::iter::once(Command::SketchTool(Tool::Dimension))
                .chain(constraint_commands(true))
                .collect(),
            DIMENSION_MENU,
        ),
    };
    let ways = tools
        .iter()
        .map(|tool| ShapeMode::of_tool(*tool).map(Command::ShapeMode).collect())
        .filter(|ways: &Vec<Command>| !ways.is_empty());
    std::iter::once(lead)
        .chain(ways)
        .chain(rest.iter().map(|section| section.to_vec()))
        .collect()
}

fn constraint_commands(dimensions: bool) -> impl Iterator<Item = Command> {
    ConstraintTool::ALL
        .into_iter()
        .filter(move |tool| tool.is_dimension() == dimensions)
        .map(Command::Constraint)
}

type Offer = (ConstraintTool, Result<Vec<Constraint>, Unavailable>);

#[derive(Clone, Debug, PartialEq, Error)]
enum Unavailable {
    #[error(transparent)]
    Constraint(#[from] ConstraintOfferError),
    #[error(transparent)]
    Staging(#[from] Unstaged),
    #[error(transparent)]
    Change(#[from] SketchChangeError),
    #[error(transparent)]
    Move(#[from] MoveError),
    #[error(transparent)]
    Selection(#[from] SelectionError),
    #[error(transparent)]
    Cancel(#[from] CancelRefusal),
    #[error("Select a constraint or a dimension to disable or enable it")]
    NothingToDisable,
    #[error("Select sketch geometry or constraints to delete them")]
    NothingToDelete,
}

impl Reason for Unavailable {
    fn reason(&self) -> Cow<'static, str> {
        Cow::Owned(self.to_string())
    }
}

#[derive(Clone, Debug, PartialEq)]
struct OfferBasis {
    feature: FeatureId,
    selected: Vec<EntityId>,
    bodies: Vec<BodyPick>,
    snaps: u64,
    revision: u64,
    evaluation: u64,
    sketches: u64,
    units: Units,
}

#[derive(Clone, Debug, Default)]
pub struct ConstraintOffers {
    current: Option<(OfferBasis, Arc<Vec<Offer>>)>,
    #[cfg(test)]
    computations: usize,
}

fn offers_among(
    definition: &Sketch,
    shown: &Sketch,
    picks: &[EntityId],
    units: Units,
) -> Vec<Offer> {
    let relations = definition.relations();
    ConstraintTool::ALL
        .into_iter()
        .map(|tool| {
            let candidates = tool
                .candidates_among(definition, shown, picks, &relations)
                .map(|constraints| sketch_tools::in_unit(constraints, units))
                .map_err(Unavailable::from);
            (tool, candidates)
        })
        .collect()
}

impl ConstraintOffers {
    fn refresh(
        &mut self,
        model: &Model,
        (feature, definition, shown): (&Feature, &Sketch, &Sketch),
        (selected, bodies): (&[EntityId], &[BodyPick]),
        snaps: &BodySnaps,
    ) -> Arc<Vec<Offer>> {
        let basis = OfferBasis {
            feature: feature.id(),
            selected: selected.to_vec(),
            bodies: bodies.to_vec(),
            snaps: snaps.generation(),
            revision: model.revision(),
            evaluation: model.evaluation_generation(),
            sketches: model.display().sketches.generation(),
            units: model.units(),
        };
        let (_, offers) = match self.current.take() {
            Some((known, offers)) if known == basis => self.current.insert((known, offers)),

            Some(_) | None => {
                #[cfg(test)]
                {
                    self.computations += 1;
                }

                let offers = if bodies.is_empty() {
                    offers_among(definition, shown, selected, basis.units)
                } else {
                    match Staged::new(model, feature.id(), snaps, selected, bodies) {
                        Ok(staged) => offers_among(
                            &staged.definition,
                            &staged.shown,
                            &staged.picks,
                            basis.units,
                        ),
                        Err(unstaged) => ConstraintTool::ALL
                            .into_iter()
                            .map(|tool| (tool, Err(Unavailable::from(unstaged.clone()))))
                            .collect(),
                    }
                };
                self.current.insert((basis, Arc::new(offers)))
            }
        };
        Arc::clone(offers)
    }

    #[cfg(test)]
    pub fn computations(&self) -> usize {
        self.computations
    }
}

pub struct BarContext<'a> {
    pub selection: &'a Selection,
    pub snaps: &'a BodySnaps,
    pub last_offers: &'a [commands::Offer],
    pub toggles: ToggleStates,
    pub escape_finishes: bool,
}

fn constraints_added(
    feature: FeatureId,
    tool: ConstraintTool,
    added: Added,
    panels: &mut PanelState,
    actions: &mut Vec<Action>,
) {
    if tool.is_dimension()
        && let Some(constraint) = added.driving()
    {
        panels.request_focus(Focus::Dimension {
            feature,
            constraint,
        });
    }

    let referenced = !added.references.is_empty();

    if tool.is_dimension() {
        actions.push(Action::Apply(added.transaction));
    } else {
        actions.push(Action::Trial(ConstraintTrial {
            feature,
            intent: Intent::Added,
            touched: added
                .constraints
                .iter()
                .copied()
                .filter(|constraint| !added.references.contains(constraint))
                .collect(),
            transaction: added.transaction,
        }));
    }

    if referenced {
        actions.push(Action::Inform(Notice::info(REFERENCE_ADDED)));
    }
}

pub fn show(
    ui: &mut Ui,
    model: &Model,
    editing: &SketchEditing,
    context: &BarContext<'_>,
    commands: &mut CommandFrame<'_>,
    panels: &mut PanelState,
    actions: &mut Vec<Action>,
) -> Vec<Command> {
    let BarContext {
        selection, snaps, ..
    } = *context;
    let Some(active) = editing.active() else {
        return Vec::new();
    };
    let Some(feature) = model.document().feature(active.feature) else {
        return Vec::new();
    };
    let (Some(definition), Some(shown)) = (feature.kind.sketch(), model.displayed_sketch(feature))
    else {
        return Vec::new();
    };

    let selected = sketch_tools::selected_entities(selection, feature.id());
    let bodies = body_picks::selected(selection, feature.id());

    let offers = panels.constraint_offers.refresh(
        model,
        (feature, definition, &shown),
        (&selected, &bodies),
        snaps,
    );
    let deletable = Deletable {
        entities: selected
            .iter()
            .copied()
            .filter(|entity| !entity.is_reference())
            .collect(),
        constraints: sketch_tools::selected_constraints(selection, feature.id()),
    };
    let construction = (!active.tool.draws() && !active.tool.projects())
        .then(|| ConstructionChange::of(definition, &selected))
        .flatten();
    let split = SplitChange::of(&shown, &selected);
    let breaking = BreakChange::of(&shown, &selected);
    let unlinking = match &feature.kind {
        FeatureKind::Sketch(sketch) => UnlinkChange::of(sketch, &selected),
        _ => Err(SketchChangeError::NothingToUnlink),
    };
    let respacing = RespaceChange::of(&shown, &selected);
    let inserting = SplinePointChange::of(&shown, &selected);
    let raising = DegreeChange::of(&shown, &selected, DegreeStep::Raise);
    let lowering = DegreeChange::of(&shown, &selected, DegreeStep::Lower);
    let handling = HandleChange::of(&shown, &selected);
    let activity = ActivityChange::of(
        definition,
        &sketch_tools::selected_constraints(selection, feature.id()),
    );
    let moving = Moving::offered(&shown, feature.id(), &selected, active.tool.draws())
        .map(|_| ())
        .or_else(|reason| {
            annotations::label_to_move(
                definition,
                &selected,
                &sketch_tools::selected_constraints(selection, feature.id()),
                active.tool.draws(),
            )
            .map(|_| ())
            .map_err(|_| Unavailable::from(reason))
        });
    let select_all = sketch_drag::can_select_all(&shown).map_err(Unavailable::from);
    let cancel = editing
        .sketch_cancelling(model)
        .map(|_| ())
        .map_err(Unavailable::from);

    let mut bar = Bar {
        model,
        feature,
        active,
        modes: editing.modes(),
        offers: &offers,
        construction: construction.as_ref(),
        activity: activity.as_ref(),
        split: split
            .as_ref()
            .map(|_| ())
            .map_err(|reason| Unavailable::from(reason.clone())),
        breaking: breaking
            .as_ref()
            .map(|_| ())
            .map_err(|reason| Unavailable::from(reason.clone())),
        unlinking: unlinking
            .as_ref()
            .map(|_| ())
            .map_err(|reason| Unavailable::from(reason.clone())),
        respacing: respacing
            .as_ref()
            .map(|_| ())
            .map_err(|reason| Unavailable::from(reason.clone())),
        inserting: inserting
            .as_ref()
            .map(|_| ())
            .map_err(|reason| Unavailable::from(reason.clone())),
        raising: raising
            .as_ref()
            .map(|_| ())
            .map_err(|reason| Unavailable::from(reason.clone())),
        lowering: lowering
            .as_ref()
            .map(|_| ())
            .map_err(|reason| Unavailable::from(reason.clone())),
        handling: handling
            .as_ref()
            .map(|_| ())
            .map_err(|reason| Unavailable::from(reason.clone())),
        deletable: if deletable.is_empty() {
            Err(Unavailable::NothingToDelete)
        } else {
            Ok(())
        },
        moving,
        select_all,
        cancel,
        commands,
        last_offers: context.last_offers,
        toggles: context.toggles,
        escape_finishes: context.escape_finishes,
        request: Request::default(),
        compact: false,
        beside_panel: layout::holds_properties(ui.ctx().content_rect().width()),
    };
    let frame = ribbon::island_frame(ui);

    egui::Panel::top("sketch-toolbar")
        .frame(frame)
        .show_separator_line(false)
        .show(ui, |ui| bar.show(ui));

    let request = bar.request;

    if let Some(focus) = request.focus {
        panels.request_focus(focus);
    }

    if let Some(tool) = request.tool {
        actions.push(Action::Editing(EditingCommand::SetTool(tool)));
    }

    if let Some(mode) = request.mode {
        actions.push(Action::Editing(EditingCommand::SetMode(mode)));
    }

    if let Some((tool, _)) = request.constraints
        && !tool.is_dimension()
        && model.is_checking_constraints()
    {
        let command = Command::Constraint(tool);

        actions.push(queued::refused(
            command,
            &command.title(),
            &Pending::ConstraintCheck,
        ));
    } else if let Some((tool, constraints)) = request.constraints {
        let projections = if bodies.is_empty() {
            Projections::default()
        } else {
            Staged::new(model, feature.id(), snaps, &selected, &bodies)
                .map(|staged| staged.projections)
                .unwrap_or_default()
        };
        match sketch_tools::add_constraints(model, feature.id(), tool, constraints, &projections) {
            Adding::Added(added) => constraints_added(feature.id(), tool, added, panels, actions),
            Adding::Measuring(measuring) => actions.push(Action::MeasureDimension(measuring)),
        }
    }

    if request.construction {
        actions.push(match &construction {
            Some(change) => Action::Apply(change.transaction(model, feature.id(), definition)),
            None => Action::Editing(EditingCommand::DrawConstruction(!active.construction)),
        });
    }

    if request.activity
        && let Some(change) = &activity
    {
        let transaction = change.transaction(model, feature.id(), definition);

        actions.push(match change.active {
            true => Action::Trial(ConstraintTrial {
                feature: feature.id(),
                intent: Intent::Enabled,
                touched: change.constraints.clone(),
                transaction,
            }),
            false => Action::Apply(transaction),
        });
    }

    if request.split
        && let Ok(change) = &split
    {
        actions.push(match change.transaction(model, feature.id()) {
            Ok(transaction) => Action::Apply(transaction),
            Err(reason) => Action::Inform(Notice::warning(reason.to_string())),
        });
    }

    if request.breaking
        && let Ok(change) = &breaking
    {
        actions.push(match change.transaction(model, feature.id()) {
            Ok(transaction) => Action::Apply(transaction),
            Err(reason) => Action::Inform(Notice::warning(reason.to_string())),
        });
    }

    if request.unlinking
        && let Ok(change) = &unlinking
    {
        actions.push(Action::Apply(change.transaction(
            model,
            feature.id(),
            definition,
        )));
        actions.push(Action::Inform(Notice::info(format!(
            "{}.",
            change.announcement(model.document(), definition)
        ))));
    }

    if request.respacing
        && let Ok(change) = &respacing
    {
        actions.push(match change.transaction(model, feature.id()) {
            Ok(transaction) => Action::Apply(transaction),
            Err(reason) => Action::Inform(Notice::warning(reason.to_string())),
        });
    }

    if request.inserting
        && let Ok(change) = &inserting
    {
        actions.push(match change.transaction(model, feature.id()) {
            Ok(transaction) => Action::Apply(transaction),
            Err(reason) => Action::Inform(Notice::warning(reason.to_string())),
        });
    }

    if request.raising
        && let Ok(change) = &raising
    {
        actions.push(match change.transaction(model, feature.id()) {
            Ok(transaction) => Action::Apply(transaction),
            Err(reason) => Action::Inform(Notice::warning(reason.to_string())),
        });
    }

    if request.lowering
        && let Ok(change) = &lowering
    {
        actions.push(match change.transaction(model, feature.id()) {
            Ok(transaction) => Action::Apply(transaction),
            Err(reason) => Action::Inform(Notice::warning(reason.to_string())),
        });
    }

    if request.handling
        && let Ok(change) = &handling
    {
        actions.push(match change.transaction(model, feature.id()) {
            Ok(transaction) => Action::Apply(transaction),
            Err(reason) => Action::Inform(Notice::warning(reason.to_string())),
        });
    }

    if request.delete && !deletable.is_empty() {
        let label = deletable.label(definition);

        actions.push(Action::Apply(sketch_tools::remove_items(
            model,
            feature.id(),
            label,
            deletable.entities,
            deletable.constraints,
        )));
    }

    if request.finish {
        actions.push(Action::Editing(EditingCommand::Finish));
    }

    if request.cancel {
        actions.push(Action::Editing(EditingCommand::CancelSketch));
    }

    request.chosen
}

struct Deletable {
    entities: Vec<EntityId>,
    constraints: Vec<ConstraintId>,
}

impl Deletable {
    fn is_empty(&self) -> bool {
        self.entities.is_empty() && self.constraints.is_empty()
    }

    fn label(&self, sketch: &Sketch) -> String {
        match (self.entities.as_slice(), self.constraints.as_slice()) {
            ([only], []) => format!("Delete {}", sketch.entity_label(*only)),
            ([], [only]) => format!("Delete {}", sketch.describe_constraint(*only)),
            (entities, constraints) => format!(
                "Delete {}",
                count(entities.len() + constraints.len(), "item", "items")
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Beside {
    InRow,
    Stacked,
}

#[derive(Default)]
struct Request {
    focus: Option<Focus>,
    tool: Option<Tool>,
    mode: Option<ShapeMode>,
    constraints: Option<(ConstraintTool, Vec<Constraint>)>,
    construction: bool,
    activity: bool,
    split: bool,
    breaking: bool,
    unlinking: bool,
    respacing: bool,
    inserting: bool,
    raising: bool,
    lowering: bool,
    handling: bool,
    delete: bool,
    finish: bool,
    cancel: bool,
    chosen: Vec<Command>,
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
enum Group {
    Header,
    Select,
    Draw,
    Modify,
    Constrain,
    Dimension,
    Solid,
}

impl Group {
    const ALONE: [Self; 7] = [
        Self::Header,
        Self::Select,
        Self::Draw,
        Self::Modify,
        Self::Constrain,
        Self::Dimension,
        Self::Solid,
    ];
    const BESIDE_THE_PANEL: [Self; 5] = [
        Self::Select,
        Self::Draw,
        Self::Modify,
        Self::Dimension,
        Self::Solid,
    ];

    fn has_menu(self) -> bool {
        !matches!(self, Self::Header | Self::Solid)
    }

    fn caption(self) -> Option<&'static str> {
        match self {
            Self::Header => None,
            Self::Select => Some("Select"),
            Self::Draw => Some("Draw"),
            Self::Modify => Some("Modify"),
            Self::Constrain => Some("Constrain"),
            Self::Dimension => Some("Dimension"),
            Self::Solid => Some("Solid"),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Packing {
    header: f32,
    captions: bool,
}

struct Bar<'a, 'b> {
    model: &'a Model,
    feature: &'a Feature,
    active: ActiveSketch,
    modes: ShapeModes,
    offers: &'a [Offer],
    construction: Option<&'a ConstructionChange>,
    activity: Option<&'a ActivityChange>,
    split: Result<(), Unavailable>,
    breaking: Result<(), Unavailable>,
    unlinking: Result<(), Unavailable>,
    respacing: Result<(), Unavailable>,
    inserting: Result<(), Unavailable>,
    raising: Result<(), Unavailable>,
    lowering: Result<(), Unavailable>,
    handling: Result<(), Unavailable>,
    deletable: Result<(), Unavailable>,
    moving: Result<(), Unavailable>,
    select_all: Result<(), Unavailable>,
    cancel: Result<(), Unavailable>,
    commands: &'a mut CommandFrame<'b>,
    last_offers: &'a [commands::Offer],
    toggles: ToggleStates,
    escape_finishes: bool,
    request: Request,
    compact: bool,
    beside_panel: bool,
}

struct Arrangement {
    ribbon: &'static str,
    header: f32,
    rows: Vec<Vec<Group>>,
    finish_apart: bool,
}

impl Arrangement {
    fn bands(&self) -> usize {
        self.rows.len() + usize::from(self.finish_apart)
    }
}

impl Bar<'_, '_> {
    fn groups(&self) -> &'static [Group] {
        if self.beside_panel {
            &Group::BESIDE_THE_PANEL
        } else {
            &Group::ALONE
        }
    }

    fn arrange(&self, ui: &Ui, compact: bool, full: f32, finish: f32) -> Arrangement {
        let ribbon = if compact { COMPACT_RIBBON } else { RIBBON };
        let header = self.header_width(ui, compact).min(full);

        let widths: Vec<(Group, f32)> = ribbon::remembered_widths(ui, ribbon, self.groups())
            .into_iter()
            .map(|(group, width)| match group {
                Group::Header => (group, header),
                _ => (group, width),
            })
            .collect();
        let beside_finish = full - finish - ribbon::GROUP_SPACE;
        let least = if self.beside_panel { 0.0 } else { header };

        let finish_apart = beside_finish < least;

        let first = if finish_apart { full } else { beside_finish };
        let single = ribbon::rows(&widths, first, full);

        let rows = if !compact && !finish_apart && single.len() == 1 {
            single
        } else {
            let arrowed = ribbon::with_arrows(&widths, Group::has_menu);
            ribbon::rows(&arrowed, first, full)
        };
        Arrangement {
            ribbon,
            header,
            rows,
            finish_apart,
        }
    }

    fn show(&mut self, ui: &mut Ui) {
        self.offer_constraints();

        if self.beside_panel {
            let _ = self.offer_activity();
        }

        ui.spacing_mut().item_spacing = Vec2::splat(ribbon::TOOL_GAP);

        let full = ui.available_width();
        let finish_id = Id::unique("sketch-bar-finish");
        let finish = widgets::remembered_width(ui, finish_id);

        let labelled = self.arrange(ui, false, full, finish);

        self.compact = ribbon::labelled_too_tall(ui, labelled.bands());

        let Arrangement {
            ribbon: name,
            header,
            rows,
            finish_apart,
        } = if self.compact {
            self.arrange(ui, true, full, finish)
        } else {
            labelled
        };

        if finish_apart {
            ui.allocate_ui_with_layout(
                vec2(full, FINISH_HEIGHT),
                Layout::right_to_left(Align::Center),
                |ui| self.finish(ui, finish_id, Beside::InRow),
            );
            ui.add_space(ribbon::ROW_GAP);
        }

        let packing = Packing {
            header,
            captions: !self.compact && rows.len() == 1 && !finish_apart,
        };

        for (index, row) in rows.into_iter().enumerate() {
            if index > 0 {
                ui.add_space(ribbon::ROW_GAP);
            }

            ui.horizontal_top(|ui| {
                ribbon::row(ui, name, &row, |ui, group| self.group(ui, group, packing));

                if index == 0 && !finish_apart {
                    ui.allocate_ui_with_layout(
                        vec2(ui.available_width(), ribbon::height(ui, packing.captions)),
                        Layout::right_to_left(Align::Center),
                        |ui| self.finish(ui, finish_id, Beside::Stacked),
                    );
                }
            });
        }
    }

    fn group(&mut self, ui: &mut Ui, group: Group, packing: Packing) -> (Rect, f32) {
        let Some(caption) = group.caption() else {
            return ribbon::captioned(ui, None, packing.captions, |ui| {
                self.tools(ui, group, packing)
            });
        };

        if !group.has_menu() {
            let caption = (!self.compact).then_some(caption);

            return ribbon::captioned(ui, caption, packing.captions, |ui| {
                self.tools(ui, group, packing)
            });
        }

        let title = (!self.compact).then(|| ribbon::caption_galley(ui, caption));
        let name = group_menu_name(caption);
        let contents =
            format!("Every {caption} command of the sketch, the ones without a button included");

        let menu = GroupMenu {
            id: Id::unique(("sketch-ribbon-group-menu", group)),
            name: &name,
            contents: &contents,
        };
        let (shown, trigger) = ribbon::menu_group(ui, title, packing.captions, &menu, |ui| {
            self.tools(ui, group, packing)
        });

        if let Some(trigger) = trigger {
            let entries = MenuEntries::new(self.last_offers, self.toggles, self.commands.keymap());
            let chosen = ribbon::group_menu(&trigger, entries, |ui, entries| {
                self.group_menu(ui, entries, group);
            });
            let active = Command::SketchTool(self.active.tool);

            self.request
                .chosen
                .extend(chosen.into_iter().filter(|command| *command != active));
        }
        shown
    }

    fn tools(&mut self, ui: &mut Ui, group: Group, packing: Packing) -> f32 {
        match group {
            Group::Header => self.header(ui, packing),

            Group::Select => {
                let select = Tool::Select;
                self.tool_button(ui, select, select.label()).rect.width()
            }

            Group::Draw => self.drawing_tools(ui),
            Group::Modify => self.edit_buttons(ui),
            Group::Constrain => self.constraint_buttons(ui),

            Group::Dimension if self.beside_panel => {
                let dimension = Tool::Dimension;
                self.tool_button(ui, dimension, dimension.label())
                    .rect
                    .width()
            }

            Group::Dimension => self.dimension_buttons(ui),
            Group::Solid => self.sweeping_buttons(ui),
        }
    }

    fn group_menu(&self, ui: &mut Ui, entries: &mut MenuEntries<'_>, group: Group) {
        ribbon::menu_sections(
            ui,
            entries,
            &menu_sections(group),
            |ui, entries, command| {
                self.menu_entry(ui, entries, command);
            },
        );
    }

    fn menu_entry(&self, ui: &mut Ui, entries: &mut MenuEntries<'_>, command: Command) {
        if entries.history_item(ui, command, self.model) {
            return;
        }

        let chosen = match command {
            Command::SketchTool(tool) => Some(self.active.tool == tool),
            Command::ShapeMode(mode) => Some(self.modes.of(mode.tool()) == Some(mode)),
            Command::Construction => Some(self.active.construction),
            _ => self.toggles.shown(command).map(|shown| shown.is_on()),
        };
        match chosen {
            Some(chosen) => entries.marked(ui, command, chosen),
            None => entries.item(ui, command),
        }
    }

    fn title(&self) -> String {
        format!("Editing {}", self.feature.name)
    }

    fn sweeping_buttons(&mut self, ui: &mut Ui) -> f32 {
        ui.horizontal_top(|ui| {
            for sweep in Sweep::ALL {
                self.sweep_button(ui, sweep);
            }
        })
        .response
        .rect
        .width()
    }

    fn sweep_button(&mut self, ui: &mut Ui, sweep: Sweep) {
        let command = sweep.command();
        let refusal = self
            .last_offers
            .iter()
            .find(|offer| offer.command == command)
            .and_then(|offer| offer.availability.as_ref().err());

        let help = match refusal {
            None => Ok(self.commands.with_keys(command, SWEEP_HELP)),
            Some(reason) => Err(self
                .commands
                .with_keys(command, &format!("{SWEEP_HELP}. {reason}"))),
        };

        if self
            .named_button(ui, icons::command(command), sweep.label(), &help)
            .clicked()
        {
            self.request.chosen.push(command);
        }
    }

    fn named_button<E: Display>(
        &self,
        ui: &mut Ui,
        glyph: &str,
        label: &str,
        help: &Result<String, E>,
    ) -> Response {
        let button = ToolButton::new(glyph, label);
        let button = if self.compact {
            button.compact()
        } else {
            button
        };
        explained(ui.add_enabled(help.is_ok(), button), label, help)
    }

    fn header_width(&self, ui: &Ui, compact: bool) -> f32 {
        let title = WidgetText::from(RichText::new(self.title()).text_style(TextStyle::Button))
            .into_galley(
                ui,
                Some(TextWrapMode::Extend),
                f32::INFINITY,
                TextStyle::Button,
            );
        let text = title
            .size()
            .x
            .clamp(HEADER_TEXT_MIN_WIDTH, HEADER_TEXT_MAX_WIDTH)
            .max(sketch_status::widest_status(ui));
        if compact {
            text
        } else {
            BADGE_SIDE + HEADER_GAP + text
        }
    }

    fn header(&mut self, ui: &mut Ui, packing: Packing) -> f32 {
        let tokens = appearance::tokens(ui);
        let width = packing.header;
        let height = ribbon::height(ui, packing.captions);
        let title = self.title();
        let summary = SketchSummary::of(self.model.evaluation(), self.feature.id());
        let mut requested = None;

        ui.horizontal_top(|ui| {
            ui.set_min_size(vec2(width, height));
            ui.set_max_width(width);
            ui.spacing_mut().item_spacing.x = HEADER_GAP;

            if !self.compact {
                ui.vertical(|ui| {
                    ui.add_space(((height - BADGE_SIDE) / 2.0).max(0.0));
                    badge(ui, &tokens);
                });
            }

            let height_id = Id::unique("sketch-bar-header-height");
            let known = widgets::remembered_width(ui, height_id);
            let content = ui
                .vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = HEADER_LINE_GAP;
                    ui.add_space(((height - known) / 2.0).max(0.0));

                    let top = ui.cursor().min.y;
                    let line = widgets::count_pill_height(ui)
                        .max(ui.text_style_height(&TextStyle::Button));
                    let counts = ui
                        .allocate_ui_with_layout(
                            vec2(ui.available_width(), line),
                            Layout::right_to_left(Align::Center),
                            |ui| {
                                ui.set_min_height(line);
                                ui.spacing_mut().item_spacing.x = HEADER_COUNT_GAP;

                                let counted =
                                    sketch_status::counts_from_the_right(ui, &summary, true);

                                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                    ui.add(
                                        Label::new(
                                            RichText::new(&title)
                                                .text_style(TextStyle::Button)
                                                .color(tokens.text),
                                        )
                                        .truncate()
                                        .selectable(false),
                                    )
                                    .on_hover_text(&title);
                                });
                                counted
                            },
                        )
                        .inner;
                    let status = sketch_status::status_pill(ui, &summary, true);

                    requested = status.or(counts);
                    ui.min_rect().bottom() - top
                })
                .inner;

            widgets::remember_width(ui, height_id, content);
        });

        match requested {
            Some(StatusRequest::ShowProblem(focus)) => self.request.focus = Some(focus),
            Some(StatusRequest::Run(command)) => self.commands.trigger(command),
            None => {}
        }
        width
    }

    fn tool_button(&mut self, ui: &mut Ui, tool: Tool, label: &str) -> Response {
        let command = Command::SketchTool(tool);
        let invoked = self.commands.available(command);
        let keys = match (self.commands.keys(command), tool) {
            (Some(keys), _) => Some(keys),
            (None, Tool::Select) => Some(SELECT_KEY.to_owned()),
            (None, _) => None,
        };
        let mode = self.modes.of(tool);
        let description = mode.map_or(tool.description(), ShapeMode::description);

        let hover = match (keys, mode.map(ShapeMode::next)) {
            (Some(keys), Some(next)) => format!(
                "{description} ({keys})\n{keys} again: {}",
                next.label().to_lowercase()
            ),
            (Some(keys), None) => format!("{description} ({keys})"),
            (None, _) => description.to_owned(),
        };
        let active = self.active.tool == tool;
        let shown = if label == tool.label() {
            caption(tool)
        } else {
            label
        };

        let button = ToolButton::new(icons::tool(tool), label)
            .captioned(shown)
            .selected(active);

        let response = if self.compact {
            explained(
                ui.add(button.compact()),
                label,
                &Ok::<_, std::convert::Infallible>(hover),
            )
        } else {
            ui.add(button).on_hover_text(hover)
        };

        match mode.filter(|_| invoked && active).map(ShapeMode::next) {
            Some(next) => self.request.mode = Some(next),
            None if response.clicked() || invoked => self.request.tool = Some(tool),
            None => {}
        }
        response
    }

    fn request_invoked_way(&mut self, tool: Tool) {
        for mode in ShapeMode::of_tool(tool) {
            if self.commands.available(Command::ShapeMode(mode)) {
                self.request.mode = Some(mode);
            }
        }
    }

    fn off_ribbon_tool(&mut self, tool: Tool) {
        let invoked = self.commands.available(Command::SketchTool(tool));

        self.request_invoked_way(tool);

        let active = self.active.tool == tool;
        match self
            .modes
            .of(tool)
            .filter(|_| invoked && active)
            .map(ShapeMode::next)
        {
            Some(next) => self.request.mode = Some(next),
            None if invoked => self.request.tool = Some(tool),
            None => {}
        }
    }

    fn mode_menu(&mut self, ui: &mut Ui, current: ShapeMode, button: Rect) -> Rect {
        let tool = current.tool();

        self.request_invoked_way(tool);

        let name = modes_label(tool);
        let contents = ways_listed(tool);

        let menu = ArrowMenu {
            id: Id::unique(("sketch-bar-modes", tool)),
            name: &name,
            contents: &contents,
            on_selected: self.active.tool == tool,
        };
        let response = widgets::arrow_button(ui, button.height(), &menu);
        let commands = &*self.commands;

        let shown = Popup::menu(&response)
            .align(RectAlign::BOTTOM_START)
            .align_alternatives(&[])
            .show(|ui| {
                widgets::fitted_menu(ui, |ui| {
                    let mut chosen = None;

                    for mode in ShapeMode::of_tool(tool) {
                        let keys = commands.keys(Command::ShapeMode(mode));
                        let glyph = icons::shape_mode(mode);

                        if widgets::menu_choice(ui, glyph, mode.label(), keys, mode == current)
                            .clicked()
                        {
                            chosen = Some(mode);
                        }
                    }
                    chosen
                })
            });

        if let Some(mode) = shown.and_then(|shown| shown.inner) {
            self.request.mode = Some(mode);
        }
        response.rect
    }

    fn small<'t>(&self, button: ToolButton<'t>) -> ToolButton<'t> {
        if self.beside_panel && !self.compact {
            button
        } else {
            button.compact()
        }
    }

    fn compact_tool_button(&mut self, ui: &mut Ui, tool: Tool) -> Rect {
        let command = Command::SketchTool(tool);
        let invoked = self.commands.available(command);
        let active = self.active.tool == tool;
        let button = self.small(
            ToolButton::new(icons::tool(tool), tool.label())
                .captioned(caption(tool))
                .selected(active),
        );
        let mode = self.modes.of(tool);
        let description = mode.map_or(tool.description(), ShapeMode::description);
        let keys = self.commands.keys(command);

        let hover = match (keys, mode.map(ShapeMode::next)) {
            (Some(keys), Some(next)) => format!(
                "{description} ({keys})\n{keys} again: {}",
                next.label().to_lowercase()
            ),
            (Some(keys), None) => format!("{description} ({keys})"),
            (None, _) => description.to_owned(),
        };

        let help = Ok::<_, std::convert::Infallible>(hover);
        let response = explained(ui.add(button), tool.label(), &help);

        self.request_invoked_way(tool);

        match mode.filter(|_| invoked && active).map(ShapeMode::next) {
            Some(next) => self.request.mode = Some(next),
            None if response.clicked() || invoked => self.request.tool = Some(tool),
            None => {}
        }
        response.rect
    }

    fn partnered_tool_button(&mut self, ui: &mut Ui, partners: &Partners) {
        let tools = partners.tools();
        let remembered = Id::unique(("sketch-bar-partners-current", partners.host));

        let shown_tool = if tools.contains(&self.active.tool) {
            ui.data_mut(|data| data.insert_temp(remembered, self.active.tool));
            self.active.tool
        } else {
            ui.data(|data| data.get_temp::<Tool>(remembered))
                .filter(|tool| tools.contains(tool))
                .unwrap_or(partners.host)
        };

        for folded in tools.iter().copied().filter(|tool| *tool != shown_tool) {
            self.off_ribbon_tool(folded);
        }

        let button = self.compact_tool_button(ui, shown_tool);
        let active_mode = self.modes.of(shown_tool);
        let contents = menu_contents(&tools, Some(shown_tool));

        let menu = ArrowMenu {
            id: Id::unique(("sketch-bar-partners", partners.host)),
            name: partners.name,
            contents: &contents,
            on_selected: tools.contains(&self.active.tool),
        };
        let response = widgets::arrow_button(ui, button.height(), &menu);
        let commands = &*self.commands;
        let active = self.active.tool;

        let shown = Popup::menu(&response)
            .align(RectAlign::BOTTOM_START)
            .align_alternatives(&[])
            .show(|ui| {
                widgets::fitted_menu(ui, |ui| {
                    let mut chosen = None;

                    for tool in tools.iter().copied() {
                        let keys = commands.keys(Command::SketchTool(tool));

                        if widgets::menu_choice(
                            ui,
                            icons::tool(tool),
                            tool.label(),
                            keys,
                            tool == active,
                        )
                        .clicked()
                        {
                            chosen = Some(GroupChoice::Tool(tool));
                        }
                    }

                    if let Some(current) = active_mode {
                        ui.separator();

                        for mode in ShapeMode::of_tool(shown_tool) {
                            let keys = commands.keys(Command::ShapeMode(mode));
                            let glyph = icons::shape_mode(mode);

                            if widgets::menu_choice(ui, glyph, mode.label(), keys, mode == current)
                                .clicked()
                            {
                                chosen = Some(GroupChoice::Way(mode));
                            }
                        }
                    }
                    chosen
                })
            });
        match shown.and_then(|shown| shown.inner) {
            Some(GroupChoice::Tool(tool)) => {
                ui.data_mut(|data| data.insert_temp(remembered, tool));
                self.request.tool = Some(tool);
            }

            Some(GroupChoice::Way(mode)) => self.request.mode = Some(mode),
            None => {}
        }
    }

    fn drawing_tools(&mut self, ui: &mut Ui) -> f32 {
        let shown: Vec<Tool> = Tool::ALL
            .into_iter()
            .filter(|tool| {
                tool.draws() && ToolGroup::of(*tool).is_none_or(|group| group.leads_with(*tool))
            })
            .collect();
        let rows = if self.compact { COMPACT_DRAW_ROWS } else { 1 };

        let per_row = shown.len().div_ceil(rows).max(1);
        shown
            .chunks(per_row)
            .map(|row| {
                ui.horizontal_wrapped(|ui| {
                    row.iter()
                        .map(|tool| self.drawing_button(ui, *tool).width())
                        .reduce(|total, width| total + ribbon::TOOL_GAP + width)
                        .unwrap_or_default()
                })
                .inner
            })
            .fold(0.0, f32::max)
    }

    fn drawing_button(&mut self, ui: &mut Ui, tool: Tool) -> Rect {
        if let Some(group) = ToolGroup::of(tool) {
            return self.group_button(ui, group);
        }

        let button = self.tool_button(ui, tool, tool.label()).rect;
        match self.modes.of(tool) {
            Some(_) if WAYS_OFF_RIBBON.contains(&tool) => {
                self.request_invoked_way(tool);
                button
            }

            Some(mode) => button.union(self.mode_menu(ui, mode, button)),
            None => button,
        }
    }

    fn group_button(&mut self, ui: &mut Ui, group: &ToolGroup) -> Rect {
        let remembered = Id::unique(group.id);
        let first = group.tools.first().copied().unwrap_or(Tool::Arc);

        let current = if group.tools.contains(&self.active.tool) {
            ui.data_mut(|data| data.insert_temp(remembered, self.active.tool));
            self.active.tool
        } else {
            ui.data(|data| data.get_temp::<Tool>(remembered))
                .unwrap_or(first)
        };

        for tool in group.tools.iter().copied() {
            if tool != current && self.commands.available(Command::SketchTool(tool)) {
                self.request.tool = Some(tool);
            }

            for mode in ShapeMode::of_tool(tool) {
                if self.commands.available(Command::ShapeMode(mode)) {
                    self.request.mode = Some(mode);
                }
            }
        }

        let label = if group.id == POLYGON_GROUP.id {
            current.label()
        } else {
            group.label
        };
        let button = self.tool_button(ui, current, label).rect;
        let current_mode = self.modes.of(current);
        let contents = menu_contents(group.tools, Some(current));
        let menu = ArrowMenu {
            id: Id::unique(group.id).with("ways"),
            name: group.ways,
            contents: &contents,
            on_selected: group.tools.contains(&self.active.tool),
        };

        let response = widgets::arrow_button(ui, button.height(), &menu);
        let commands = &*self.commands;

        let shown = Popup::menu(&response)
            .align(RectAlign::BOTTOM_START)
            .align_alternatives(&[])
            .show(|ui| {
                widgets::fitted_menu(ui, |ui| {
                    let mut chosen = None;

                    for tool in group.tools.iter().copied() {
                        let keys = commands.keys(Command::SketchTool(tool));
                        let glyph = icons::tool(tool);

                        if widgets::menu_choice(ui, glyph, tool.label(), keys, tool == current)
                            .clicked()
                        {
                            chosen = Some(GroupChoice::Tool(tool));
                        }
                    }

                    if let Some(current_mode) = current_mode {
                        ui.separator();

                        for mode in ShapeMode::of_tool(current) {
                            let keys = commands.keys(Command::ShapeMode(mode));
                            let glyph = icons::shape_mode(mode);

                            if widgets::menu_choice(
                                ui,
                                glyph,
                                mode.label(),
                                keys,
                                mode == current_mode,
                            )
                            .clicked()
                            {
                                chosen = Some(GroupChoice::Way(mode));
                            }
                        }
                    }
                    chosen
                })
            });

        match shown.and_then(|shown| shown.inner) {
            Some(GroupChoice::Tool(tool)) => {
                ui.data_mut(|data| data.insert_temp(remembered, tool));
                self.request.tool = Some(tool);
            }

            Some(GroupChoice::Way(mode)) => self.request.mode = Some(mode),
            None => {}
        }
        button.union(response.rect)
    }

    fn edit_buttons(&mut self, ui: &mut Ui) -> f32 {
        if self.commands.invoke(Command::SplitCurve, &self.split) {
            self.request.split = true;
        }

        if self.commands.invoke(Command::BreakCurves, &self.breaking) {
            self.request.breaking = true;
        }

        if self
            .commands
            .invoke(Command::UnlinkProjection, &self.unlinking)
        {
            self.request.unlinking = true;
        }

        if self
            .commands
            .invoke(Command::RespaceFitSplines, &self.respacing)
        {
            self.request.respacing = true;
        }

        if self
            .commands
            .invoke(Command::InsertSplinePoint, &self.inserting)
        {
            self.request.inserting = true;
        }

        if self
            .commands
            .invoke(Command::RaiseSplineDegree, &self.raising)
        {
            self.request.raising = true;
        }

        if self
            .commands
            .invoke(Command::LowerSplineDegree, &self.lowering)
        {
            self.request.lowering = true;
        }

        if self
            .commands
            .invoke(Command::AddTangentHandle, &self.handling)
        {
            self.request.handling = true;
        }

        if self.beside_panel {
            self.offer_construction();
            self.offer_delete();
            return self.named_edit_buttons(ui);
        }

        let first = ui.horizontal_top(|ui| {
            self.construction_button(ui);
            self.compact_tool_button(ui, Tool::Trim);
            self.compact_tool_button(ui, Tool::Extend);
            self.compact_tool_button(ui, Tool::Fillet);
            self.compact_tool_button(ui, Tool::Chamfer);
            self.partnered_tool_button(ui, &CURVE_FROM_GEOMETRY_TOOLS);
        });
        let second = ui.horizontal_top(|ui| {
            self.partnered_tool_button(ui, &COPYING_TOOLS);
            self.partnered_tool_button(ui, &MODEL_GEOMETRY_TOOLS);

            let moving = self.moving.clone();

            if self.command_button(ui, Command::MoveGeometry, MOVE_LABEL, MOVE_HELP, &moving) {
                self.commands.trigger(Command::MoveGeometry);
            }

            let everything = self.select_all.clone();

            if self.command_button(
                ui,
                Command::SelectAll,
                SELECT_ALL_LABEL,
                SELECT_ALL_HELP,
                &everything,
            ) {
                self.commands.trigger(Command::SelectAll);
            }

            self.delete_button(ui);
        });
        first
            .response
            .rect
            .width()
            .max(second.response.rect.width())
    }

    fn named_edit_buttons(&mut self, ui: &mut Ui) -> f32 {
        ui.horizontal_top(|ui| {
            self.partnered_tool_button(ui, &TRIMMING_TOOLS);
            self.partnered_tool_button(ui, &CORNER_TOOLS);
            self.partnered_tool_button(ui, &CURVE_FROM_GEOMETRY_TOOLS);
            self.partnered_tool_button(ui, &COPYING_TOOLS);
            self.partnered_tool_button(ui, &MODEL_GEOMETRY_TOOLS);
        })
        .response
        .rect
        .width()
    }

    fn offer_activity(&mut self) -> Result<(), Unavailable> {
        let availability = self
            .activity
            .map(|_| ())
            .ok_or(Unavailable::NothingToDisable);
        let detail = self.activity.map(|change| change.action_label().to_owned());

        if self
            .commands
            .invoke_detailed(Command::ToggleConstraintActive, detail, &availability)
        {
            self.request.activity = true;
        }
        availability
    }

    fn activity_button(&mut self, ui: &mut Ui) {
        let availability = self.offer_activity();
        let enabling = self.activity.is_some_and(|change| change.active);
        let (label, help) = if enabling {
            (ENABLE_LABEL, ENABLE_HELP)
        } else {
            (DISABLE_LABEL, DISABLE_HELP)
        };
        let button =
            ToolButton::new(icons::command(Command::ToggleConstraintActive), label).compact();

        let response = ui.add_enabled(availability.is_ok(), button);
        let described = match &availability {
            Ok(()) => Ok(self
                .commands
                .with_keys(Command::ToggleConstraintActive, help)),
            Err(reason) => Err(self.commands.with_keys(
                Command::ToggleConstraintActive,
                &format!("{help}. {reason}"),
            )),
        };

        if explained(response, label, &described).clicked() {
            self.request.activity = true;
        }
    }

    fn offer_construction(&mut self) {
        if self.commands.available(Command::Construction) {
            self.request.construction = true;
        }
    }

    fn construction_button(&mut self, ui: &mut Ui) {
        self.offer_construction();

        let description = match self.construction {
            Some(change) if change.construction => MAKE_CONSTRUCTION,
            Some(_) => MAKE_ORDINARY,
            None if self.active.construction => STOP_CONSTRUCTION,
            None => START_CONSTRUCTION,
        };
        let button = ToolButton::new(icons::CONSTRUCTION, CONSTRUCTION_LABEL)
            .compact()
            .selected(self.active.construction);
        let help = Ok::<_, std::convert::Infallible>(
            self.commands.with_keys(Command::Construction, description),
        );

        if explained(ui.add(button), CONSTRUCTION_LABEL, &help).clicked() {
            self.request.construction = true;
        }
    }

    fn command_button(
        &mut self,
        ui: &mut Ui,
        command: Command,
        label: &str,
        help: &str,
        availability: &Result<(), Unavailable>,
    ) -> bool {
        let button = ToolButton::new(icons::command(command), label).compact();
        let response = ui.add_enabled(availability.is_ok(), button);
        let help = match availability {
            Ok(()) => Ok(self.commands.with_keys(command, help)),
            Err(reason) => Err(self
                .commands
                .with_keys(command, &format!("{help}. {reason}"))),
        };
        explained(response, label, &help).clicked()
    }

    fn offer_delete(&mut self) {
        if self
            .commands
            .invoke(Command::DeleteSelection, &self.deletable)
        {
            self.request.delete = true;
        }
    }

    fn delete_button(&mut self, ui: &mut Ui) {
        self.offer_delete();

        let enabled = self.deletable.is_ok();
        let button = ToolButton::new(icons::DELETE, DELETE_LABEL).compact();

        let response = ui.add_enabled(enabled, button);
        let help = if enabled {
            Ok(self
                .commands
                .with_keys(Command::DeleteSelection, DELETE_HELP))
        } else {
            Err(self.commands.with_keys(
                Command::DeleteSelection,
                &Unavailable::NothingToDelete.to_string(),
            ))
        };

        if explained(response, DELETE_LABEL, &help).clicked() {
            self.request.delete = true;
        }
    }

    fn offer_constraints(&mut self) {
        let offers = self.offers;

        for (tool, offer) in offers {
            if self.commands.invoke(Command::Constraint(*tool), offer)
                && let Ok(constraints) = offer
            {
                self.request.constraints = Some((*tool, constraints.clone()));
            }
        }
    }

    fn constraint_buttons(&mut self, ui: &mut Ui) -> f32 {
        let offers: Vec<&Offer> = self
            .offers
            .iter()
            .filter(|(tool, _)| !tool.is_dimension() && !OFF_RIBBON_CONSTRAINTS.contains(tool))
            .collect();
        offers
            .chunks(GEOMETRIC_COLUMNS)
            .map(|row| {
                ui.horizontal_top(|ui| {
                    for (tool, offer) in row {
                        self.constraint_button(ui, *tool, offer);
                    }
                })
                .response
                .rect
                .width()
            })
            .fold(0.0, f32::max)
    }

    fn dimension_buttons(&mut self, ui: &mut Ui) -> f32 {
        let offers: Vec<&Offer> = self
            .offers
            .iter()
            .filter(|(tool, _)| tool.is_dimension())
            .collect();
        let (first, second) = offers.split_at(DIMENSION_COLUMNS.min(offers.len()));
        let top = ui.horizontal_top(|ui| {
            self.compact_tool_button(ui, Tool::Dimension);

            for (tool, offer) in first {
                self.constraint_button(ui, *tool, offer);
            }
        });
        let bottom = ui.horizontal_top(|ui| {
            for (tool, offer) in second {
                self.constraint_button(ui, *tool, offer);
            }

            self.activity_button(ui);
        });
        top.response.rect.width().max(bottom.response.rect.width())
    }

    fn constraint_button(
        &mut self,
        ui: &mut Ui,
        tool: ConstraintTool,
        offer: &Result<Vec<Constraint>, Unavailable>,
    ) -> Rect {
        let command = Command::Constraint(tool);
        let button = ToolButton::new(icons::constraint(tool), tool.label()).compact();
        let response = ui.add_enabled(offer.is_ok(), button);
        let help = match offer {
            Ok(_) => Ok(self.commands.with_keys(command, tool.description())),
            Err(reason) => Err(self
                .commands
                .with_keys(command, &format!("{}. {reason}", tool.description()))),
        };

        let response = explained(response, tool.label(), &help);

        if response.clicked()
            && let Ok(constraints) = offer
        {
            self.request.constraints = Some((tool, constraints.clone()));
        }
        response.rect
    }

    fn finish(&mut self, ui: &mut Ui, width_id: Id, beside: Beside) {
        ui.add_space(FINISH_MARGIN);

        let invoked = self.commands.available(Command::FinishSketch);
        let keys = self
            .commands
            .keys(Command::FinishSketch)
            .or_else(|| self.escape_finishes.then(|| FINISH_KEYS.to_owned()));
        let hover = match keys {
            Some(keys) => format!("Leave the sketch. Everything is kept. ({keys})"),
            None => "Leave the sketch. Everything is kept.".to_owned(),
        };
        let button =
            widgets::primary_icon_button(ui, icons::command(Command::FinishSketch), FINISH_LABEL)
                .min_size(vec2(0.0, FINISH_HEIGHT));

        let response = ui
            .add(widgets::Named::new(button, FINISH_LABEL))
            .on_hover_text(hover);
        let beside = match beside {
            Beside::InRow => {
                let cancelling = self.cancel_button(ui);
                cancelling.rect.union(self.look_button(ui).rect)
            }

            Beside::Stacked => {
                let column = vec2(widgets::compact_tool_side(ui), widgets::tool_height(ui));
                ui.allocate_ui_with_layout(column, Layout::top_down(Align::Center), |ui| {
                    let cancelling = self.cancel_button(ui);
                    cancelling.rect.union(self.look_button(ui).rect)
                })
                .inner
            }
        };

        let all = response.rect.union(beside);

        widgets::remember_width(ui, width_id, all.width() + FINISH_MARGIN);

        if response.clicked() || invoked {
            self.request.finish = true;
        }
    }

    fn look_button(&mut self, ui: &mut Ui) -> Response {
        let look = Command::LookAtSketch;
        let look_help = self.commands.with_keys(look, &look.title());

        let looking = widgets::framed_icon_button(ui, icons::command(look), &look_help);

        if looking.clicked() {
            self.commands.trigger(look);
        }
        looking
    }

    fn cancel_button(&mut self, ui: &mut Ui) -> Response {
        let command = Command::CancelSketch;
        let invoked = self.commands.invoke(command, &self.cancel);
        let button = ToolButton::new(icons::command(command), CANCEL_LABEL).compact();
        let response = ui.add_enabled(self.cancel.is_ok(), button);
        let help = match &self.cancel {
            Ok(()) => Ok(self.commands.with_keys(command, CANCEL_HELP)),
            Err(reason) => Err(format!("{CANCEL_HELP}. Not now: {reason}")),
        };

        let response = explained(response, CANCEL_LABEL, &help);

        if response.clicked() || invoked {
            self.request.cancel = true;
        }
        response
    }
}

fn caption(tool: Tool) -> &'static str {
    match tool {
        Tool::Fillet => "Fillet",
        Tool::Chamfer => "Chamfer",
        Tool::Dimension => "Dimension",
        Tool::RectangularPattern => "Grid",
        Tool::CircularPattern => "Circular",
        Tool::TangentCircle => "Tangent",
        Tool::BlendCurve => "Blend",
        _ => tool.label(),
    }
}

pub fn modes_label(tool: Tool) -> String {
    format!("Ways to draw a {}", tool.label().to_lowercase())
}

fn badge(ui: &mut Ui, tokens: &Tokens) {
    let (_, rect) = ui.allocate_space(Vec2::splat(BADGE_SIDE));
    let painter = ui.painter();

    painter.rect_filled(
        rect,
        CornerRadius::same(WIDGET_RADIUS),
        tokens.accent_subtle,
    );
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        icons::SKETCH,
        FontId::new(ICON_SIZE, fonts::icons()),
        tokens.accent_text,
    );
}
