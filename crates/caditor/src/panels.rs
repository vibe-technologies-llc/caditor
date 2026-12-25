use std::collections::BTreeSet;

use caditor_document::{Document, DrawingId, FeatureId, FixTarget, TreeRow};
use caditor_expression::ParameterId;
use caditor_geometry::Point3;
use caditor_sketch::ConstraintId;
use egui::{Event, Id, InputState};

use crate::{
    appearance::{SPACE_L, SPACE_S},
    bodies_tree,
    commands::{Command, CommandFrame},
    constraint_names::LineEnds,
    editing::SketchEditing,
    feature_links::LinksCache,
    feature_tree::{self, PreviewColumn, RowHeights, TreeOffers},
    icons, island,
    layout::{self, DEFAULT_SIDE_WIDTH, MAX_SIDE_WIDTH, MIN_SIDE_WIDTH, SIDE_WIDTH_STEP},
    model::{Action, Model},
    new_sketch_panel,
    parameter_table::{self, NoteDraft, ParameterUses},
    placement::PanelLayout,
    preferences::DoubleClick,
    reference_rows::RowCache,
    selection::{Pickable, Selection},
    sketch_toolbar::ConstraintOffers,
    viewport,
    widgets::{self, SectionAction, SectionHeader},
};

pub const FEATURES_TITLE: &str = "Features";
pub const PARAMETERS_TITLE: &str = "Parameters";
pub const FEATURES_EXPLANATION: &str =
    "The steps that build the model, computed from top to bottom. Drag one to reorder it.";
pub const PARAMETERS_EXPLANATION: &str = "Named values that any size or dimension can use by name, such as width * 2. Typing \
     depth = 20 mm in a dimension or a feature's field names that value and lists it under Model \
     parameters. Right-click one to move it, note what it is for or delete it.";
const FEATURES_SECTION: &str = "features";
const PARAMETERS_SECTION: &str = "parameters";
const FOCUS_ATTEMPT_FRAMES: u8 = 30;
pub const REVEAL_FRAMES: u8 = 20;
const CAPPED_SLACK: f32 = 1.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    ParameterName(ParameterId),
    ParameterValue(ParameterId),
    Dimension {
        feature: FeatureId,
        constraint: ConstraintId,
    },
    Feature(FeatureId),
    Constraint {
        feature: FeatureId,
        constraint: ConstraintId,
    },
    TreeFilter,
}

impl Focus {
    pub fn field_id(self) -> Id {
        match self {
            Self::ParameterName(id) => Id::unique(("parameter-name", id)),
            Self::ParameterValue(id) => Id::unique(("parameter-expression", id)),
            Self::Dimension {
                feature,
                constraint,
            } => Id::unique(("dimension", feature, constraint)),
            Self::Feature(id) => Id::unique(("feature", id)),
            Self::Constraint {
                feature,
                constraint,
            } => Id::unique(("constraint", feature, constraint)),
            Self::TreeFilter => Id::unique("feature-tree-filter"),
        }
    }
}

impl From<FixTarget> for Focus {
    fn from(target: FixTarget) -> Self {
        match target {
            FixTarget::Parameter(id) => Self::ParameterValue(id),
            FixTarget::Dimension {
                feature,
                constraint,
            } => Self::Dimension {
                feature,
                constraint,
            },
            FixTarget::Feature(id) | FixTarget::Unsuppress(id) => Self::Feature(id),
            FixTarget::Constraint {
                feature,
                constraint,
            } => Self::Constraint {
                feature,
                constraint,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PendingFocus {
    target: Focus,
    frames_left: u8,
}

#[derive(Clone, Debug, Default)]
pub struct PanelState {
    focus: Option<PendingFocus>,
    pub double_click: DoubleClick,
    pub renaming: Option<Renaming>,
    pub renaming_group: Option<Renaming>,
    pub renaming_body_group: Option<GroupRenaming>,
    pub body_group: Option<Vec<String>>,
    pub opened_for_editing: Option<FeatureId>,
    pub finished_editing: Option<FeatureId>,
    pub selected: Option<FeatureId>,
    also_selected: Vec<FeatureId>,
    chosen_checked_at: Option<u64>,
    pub dragging: Option<TreeRow>,
    pub deleting: Option<Vec<FeatureId>>,
    pub noting: Option<NoteDraft>,
    pub painting: Option<Painting>,
    pub parameter: Option<ParameterId>,
    pub hovered_row: Option<FeatureId>,
    pub hovered_in_tree: Option<Pickable>,
    pub requested: Vec<Command>,
    pub chosen_in_tree: Option<Pickable>,
    pub selected_in_tree: Option<Vec<Pickable>>,
    pub sketch_command: Option<Command>,
    pub in_view: BTreeSet<FeatureId>,
    pub bodies_in_view: BTreeSet<FeatureId>,
    view_selection: Option<(u64, u64)>,
    pub shown_place: Option<Point3>,
    pub shown_drawing: Option<DrawingId>,
    pub reference_rows: RowCache,
    pub constraint_offers: ConstraintOffers,
    pub tree_offers: TreeOffers,
    pub links: LinksCache,
    pub parameter_uses: ParameterUses,
    pub tree_filter: String,
    pub parameter_filter: String,
    pub paste_shown: u64,
    pub plain_row_height: Option<f32>,
    pub plain_body_row_height: Option<f32>,
    pub plain_constraint_height: Option<f32>,
    pub plain_dimension_height: Option<f32>,
    pub varied_row_heights: RowHeights,
    pub line_ends: LineEnds,
    pub preview_column: PreviewColumn,
    pub every_constraint_shown: bool,
    revealing: Option<PendingReveal>,
    layout: PanelLayout,
    layout_restored: bool,
    pending_width: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PendingReveal {
    feature: FeatureId,
    frames_left: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Painting {
    pub body: FeatureId,
    pub focus_pending: bool,
    pub naming: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupRenaming {
    pub folder: Vec<String>,
    pub focus_pending: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Renaming {
    pub feature: FeatureId,
    pub focus_pending: bool,
}

impl PanelState {
    pub fn with_layout(layout: PanelLayout) -> Self {
        Self {
            layout,
            ..Self::default()
        }
    }

    pub fn layout(&self) -> PanelLayout {
        self.layout
    }

    pub fn set_right_width(&mut self, width: Option<f32>) {
        self.layout.right_width = width;
    }

    pub fn forget_document(&mut self) {
        *self = Self {
            layout: self.layout,
            layout_restored: self.layout_restored,
            ..Self::default()
        };
    }

    fn restore_layout(&mut self, ctx: &egui::Context) {
        if std::mem::replace(&mut self.layout_restored, true) {
            return;
        }

        widgets::set_section_open(ctx, FEATURES_SECTION, self.layout.features_open);
        widgets::set_section_open(ctx, PARAMETERS_SECTION, self.layout.parameters_open);
    }

    fn observe_layout(&mut self, ctx: &egui::Context, width: f32, capped: bool) {
        self.layout = PanelLayout {
            side_width: if capped {
                self.layout.side_width
            } else {
                layout::side_width(width)
            },
            right_width: self.layout.right_width,
            features_open: widgets::is_section_open(ctx, FEATURES_SECTION),
            parameters_open: widgets::is_section_open(ctx, PARAMETERS_SECTION),
        };
    }

    pub fn chosen(&self) -> Vec<FeatureId> {
        let Some(primary) = self.selected else {
            return Vec::new();
        };
        std::iter::once(primary)
            .chain(
                self.also_selected
                    .iter()
                    .copied()
                    .filter(|id| *id != primary),
            )
            .collect()
    }

    pub fn forget_missing(&mut self, document: &Document, revision: u64) {
        if self.chosen_checked_at.replace(revision) == Some(revision) {
            return;
        }

        let exists = |renaming: &Renaming| document.feature(renaming.feature).is_some();

        self.renaming = self.renaming.take().filter(exists);
        self.renaming_group = self.renaming_group.take().filter(exists);

        let chosen = self.chosen();
        let remaining: Vec<FeatureId> = chosen
            .iter()
            .copied()
            .filter(|id| document.feature(*id).is_some() || document.body_maker(*id).is_some())
            .collect();

        if remaining.len() != chosen.len() {
            self.choose_all(&remaining);
        }
    }

    pub fn choose_only(&mut self, feature: FeatureId) {
        self.selected = Some(feature);
        self.also_selected.clear();
    }

    pub fn choose_all(&mut self, features: &[FeatureId]) {
        self.selected = features.first().copied();
        self.also_selected = features.iter().skip(1).copied().collect();
    }

    pub fn toggle_chosen(&mut self, feature: FeatureId) {
        let chosen = self.chosen();

        if !chosen.contains(&feature) {
            if self.selected.is_none() {
                self.also_selected.clear();
            }

            self.selected.get_or_insert(feature);
            self.also_selected.push(feature);
            return;
        }

        let remaining: Vec<FeatureId> = chosen.into_iter().filter(|id| *id != feature).collect();

        self.selected = remaining.first().copied();
        self.also_selected = remaining;
    }

    pub fn choose_range(&mut self, features: Vec<FeatureId>) {
        self.also_selected = features;
    }

    pub fn choose_nothing(&mut self) {
        self.selected = None;
        self.also_selected.clear();
    }

    pub fn request_focus(&mut self, target: Focus) {
        self.focus = Some(PendingFocus {
            target,
            frames_left: FOCUS_ATTEMPT_FRAMES,
        });
    }

    pub fn follow_view_selection(&mut self, selection: &Selection, model: &Model) {
        let basis = (selection.generation(), model.evaluation_generation());

        if self.view_selection == Some(basis) {
            return;
        }

        self.view_selection = Some(basis);
        self.bodies_in_view = selection.owners();

        let makers: BTreeSet<FeatureId> = selection
            .iter()
            .filter_map(|pickable| viewport::tree_row_of(pickable, model))
            .collect();

        if makers == self.in_view {
            return;
        }

        if let Some(first) = makers.difference(&self.in_view).next() {
            self.reveal(*first);
        }

        self.in_view = makers;
    }

    pub fn reads_selected(&self, feature: FeatureId) -> bool {
        self.in_view.contains(&feature)
    }

    pub fn reads_body_selected(&self, body: FeatureId) -> bool {
        self.bodies_in_view.contains(&body)
            || self
                .selected
                .is_some_and(|primary| primary == body || self.also_selected.contains(&body))
    }

    pub fn reveal(&mut self, feature: FeatureId) {
        self.revealing = Some(PendingReveal {
            feature,
            frames_left: REVEAL_FRAMES,
        });
    }

    pub fn revealing(&self, feature: FeatureId) -> bool {
        self.revealing
            .is_some_and(|pending| pending.feature == feature)
    }

    pub fn wants_focus(&self, focus: Focus) -> bool {
        self.focus.is_some_and(|pending| pending.target == focus)
    }

    pub fn take_focus(&mut self, focus: Focus) -> bool {
        let matches = self.wants_focus(focus);

        if matches {
            self.focus = None;
        }
        matches
    }

    pub fn focus_reached(&mut self, focus: Focus, has_focus: bool) {
        if has_focus && self.wants_focus(focus) {
            self.focus = None;
        }
    }

    pub fn take_dimension_focus(&mut self, feature: FeatureId) -> Option<ConstraintId> {
        let Some(Focus::Dimension {
            feature: target,
            constraint,
        }) = self.focus.map(|pending| pending.target)
        else {
            return None;
        };
        (target == feature).then(|| {
            self.focus = None;
            constraint
        })
    }

    fn wants_features(&self) -> bool {
        self.renaming.is_some()
            || self.revealing.is_some()
            || self.painting.is_some_and(|painting| painting.focus_pending)
            || matches!(
                self.focus.map(|pending| pending.target),
                Some(
                    Focus::Feature(_)
                        | Focus::Dimension { .. }
                        | Focus::Constraint { .. }
                        | Focus::TreeFilter
                )
            )
    }

    fn wants_parameters(&self) -> bool {
        matches!(
            self.focus.map(|pending| pending.target),
            Some(Focus::ParameterName(_) | Focus::ParameterValue(_))
        )
    }

    pub fn focus_inside(&self, feature: FeatureId) -> bool {
        matches!(
            self.focus.map(|pending| pending.target),
            Some(
                Focus::Dimension { feature: target, .. } | Focus::Constraint { feature: target, .. }
            ) if target == feature
        )
    }

    fn begin_frame(&mut self, user_acted: bool) {
        self.reference_rows.begin_frame();

        if user_acted {
            self.revealing = None;
        }

        self.revealing = self.revealing.and_then(|pending| {
            pending
                .frames_left
                .checked_sub(1)
                .map(|frames_left| PendingReveal {
                    frames_left,
                    ..pending
                })
        });
        self.focus = self.focus.and_then(|pending| {
            pending
                .frames_left
                .checked_sub(1)
                .map(|frames_left| PendingFocus {
                    target: pending.target,
                    frames_left,
                })
        });
    }
}

fn user_acted(input: &InputState) -> bool {
    input.events.iter().any(|event| {
        matches!(
            event,
            Event::Key { pressed: true, .. }
                | Event::Text(_)
                | Event::Paste(_)
                | Event::PointerButton { pressed: true, .. }
                | Event::MouseWheel { .. }
        )
    })
}

pub struct TreeContext<'a> {
    pub selection: &'a Selection,
    pub editing: &'a SketchEditing,
    pub keymap: &'a crate::commands::Keymap,
    pub isolated: &'a BTreeSet<FeatureId>,
}

pub fn show(
    ui: &mut egui::Ui,
    model: &Model,
    context: &TreeContext<'_>,
    state: &mut PanelState,
    room: f32,
    actions: &mut Vec<Action>,
) {
    let editing = context.editing;

    state.begin_frame(ui.input(user_acted));

    let pointer_held =
        ui.input(|input| input.pointer.primary_down() || input.pointer.primary_released());

    if !pointer_held {
        state.dragging = None;
    }

    state.restore_layout(ui.ctx());

    let widths = layout::panel_widths(room, MIN_SIDE_WIDTH);
    let mut panel = egui::Panel::left("model")
        .resizable(true)
        .default_size(state.layout.side_width)
        .show_separator_line(false)
        .frame(island::frame(ui, island::Place::Left))
        .size_range(widths);

    if let Some(wanted) = state.pending_width.take() {
        panel = panel.exact_size(wanted.clamp(widths.min, widths.max));
    }

    let panel = panel.show(ui, |ui| {
        if state.wants_features() {
            widgets::reveal_section(ui.ctx(), FEATURES_SECTION);
        }

        if state.wants_parameters() {
            widgets::reveal_section(ui.ctx(), PARAMETERS_SECTION);
        }

        widgets::panel_scroll(ui, "model", |ui| {
            ui.add_space(SPACE_S);

            if editing.is_choosing_plane() {
                new_sketch_panel::show(ui, model, actions);
                ui.add_space(SPACE_L);
            }

            let features = model.document().features().len();
            let header = SectionHeader {
                title: FEATURES_TITLE,
                count: Some(features),
                action: None,
                explanation: Some(FEATURES_EXPLANATION),
            };

            widgets::panel_section(ui, FEATURES_SECTION, header, |ui| {
                feature_tree::show(ui, model, context, state, actions);
            });
            ui.add_space(SPACE_L);

            let parameters = model.document().parameters().len();
            let header = SectionHeader {
                title: PARAMETERS_TITLE,
                count: Some(parameters),
                action: Some(SectionAction {
                    glyph: icons::ADD,
                    hover: parameter_table::ADD_LABEL,
                }),
                explanation: Some(PARAMETERS_EXPLANATION),
            };
            let adding = widgets::panel_section(ui, PARAMETERS_SECTION, header, |ui| {
                parameter_table::show(ui, model, state, actions);
            });

            if adding {
                parameter_table::add(model, state, actions);
            }
        });
    });
    let width = panel.response.rect.width();

    state.observe_layout(ui.ctx(), width, width >= widths.max - CAPPED_SLACK);
}

pub fn commands(
    context: &feature_tree::CommandContext<'_>,
    state: &mut PanelState,
    commands: &mut CommandFrame<'_>,
    actions: &mut Vec<Action>,
) {
    side_width_commands(state, commands);
    feature_tree::commands(context, state, commands, actions);
    bodies_tree::commands(context, state, commands, actions);
    parameter_table::commands(context.model, state, commands, actions);
}

pub const PANEL_AT_ITS_WIDEST: &str = "The model panel is as wide as it can be";
pub const PANEL_AT_ITS_NARROWEST: &str = "The model panel is as narrow as it can be";

fn side_width_commands(state: &mut PanelState, commands: &mut CommandFrame<'_>) {
    let width = state.layout.side_width;
    let steps = [
        (
            Command::WiderPanel,
            width + SIDE_WIDTH_STEP,
            if width < MAX_SIDE_WIDTH {
                Ok(())
            } else {
                Err(PANEL_AT_ITS_WIDEST.to_owned())
            },
        ),
        (
            Command::NarrowerPanel,
            width - SIDE_WIDTH_STEP,
            if width > MIN_SIDE_WIDTH {
                Ok(())
            } else {
                Err(PANEL_AT_ITS_NARROWEST.to_owned())
            },
        ),
        (Command::NormalPanel, DEFAULT_SIDE_WIDTH, Ok(())),
    ];

    for (command, wanted, availability) in steps {
        if commands.invoke(command, &availability) && availability.is_ok() {
            state.pending_width = Some(wanted.clamp(MIN_SIDE_WIDTH, MAX_SIDE_WIDTH));
        }
    }
}
