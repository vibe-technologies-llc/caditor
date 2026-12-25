use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    fmt::Display,
    iter,
};

use caditor_document::{
    BlendKind, CombineOperation, Datum, Document, EdgeRule, Edit, EditError, Feature, FeatureError,
    FeatureId, FeatureKind, FeatureState, FeatureStatus, FilletSizing, FixTarget, Healing,
    MissingInput, PatternKind, PrimitiveKind, RollbackBar, SketchFeature, SolidFeature,
    SolidResult, Transaction, TreeRow,
};
use caditor_expression::{Dimension, Expression};
use caditor_sketch::{Constraint, ConstraintId, Redundancy, Sketch, SketchSolution};
use egui::{
    Align, Align2, Area, Color32, CursorIcon, FontId, Frame, Id, Key, Label, Layout, Modifiers,
    Order, Popup, Pos2, Rect, Response, RichText, Role, Sense, Shape, Sides, Stroke, TextEdit,
    TextFormat, TextStyle, TextWrapMode, Ui, WidgetInfo, WidgetText,
    collapsing_header::CollapsingState, pos2, text::LayoutJob, vec2,
};

use crate::{
    appearance::{
        self, BORDER_WIDTH, CONTROL_HEIGHT, ICON_SIZE, SPACE_L, SPACE_M, SPACE_S, SPACE_SM,
        SPACE_XS, WIDGET_RADIUS,
    },
    blend_panel,
    blend_tools::{self, FormChoice},
    bodies_tree, coil_panel, combine_panel,
    commands::{Command, CommandFrame, Keymap, Reason},
    completion, constraint_names,
    constraint_remedies::{self, ConstraintRemedies},
    constraint_trial, datum_panel, delete_face_panel, draft_panel,
    drawing_export::{self, DrawingSource},
    editing::{self, EditingCommand, Opened, SketchEditing},
    emboss_panel, feature_clipboard, feature_fields,
    feature_groups::{self, GroupError},
    feature_links,
    field::{self, DimensionTarget},
    files::FileCommand,
    first_pick, fonts, helix_panel, hole_panel, icons, image_panel, import_panel, leaving_out,
    loft_panel, manipulator, mate_panel, measurement_panel, mirror_panel, mirror_tools,
    model::{Action, Model, Notice},
    move_face_panel, move_panel, move_tools, offset_face_panel,
    panels::{Focus, PanelState, Renaming, TreeContext},
    pattern_panel,
    pattern_tools::{self, Reference},
    pipe_panel,
    preferences::{DoubleClick, PreferencesCommand},
    primitive_panel, principal_tree, properties_panel,
    reference_picking::{Picking, Slot},
    removal, replace_face_panel,
    reversing::{self, ReverseError},
    rib_panel, scale_panel,
    selection::{Pickable, Selection},
    shell_panel,
    sketch_placement::{self, PlacementTarget},
    sketch_status::{self, SketchSummary, StatusRequest},
    sketch_tools, solid_panel, solid_tools, split_face_panel, split_face_tools, split_panel,
    split_tools, thread_panel,
    tree_row::{self, GROUP_INDENT, Item, Look, NESTED_LEVEL, TOP_LEVEL},
    units::Units,
    viewport,
    visibility::{self, Drawn, PrincipalView, VisibilityError},
    widgets::{self, DialogWidth, Tone},
};

pub const TREE_NAME: &str = "Feature tree";
pub const REPLACE_FROM_FILE: &str = "Replace from file…";
const REPLACE_HINT: &str = "Read a STEP or mesh file again, or a newer one, in place of this body; \
                            features using it keep it";
const NOT_AN_IMPORT: &str = "Choose an imported body in the feature tree";
const DELETE_LABEL: &str = "Delete";
const NO_KEPT_FILE: &str = "This body was imported before caditor kept where files came from";
pub const RELOAD_FROM_FILE: &str = "Reload";
const RELOAD_HINT: &str = "Read the file this body came from again, keeping what uses its faces:";
const RELOAD_HINT_SHORT: &str = "Read the file this body came from again, in place of this body";
const NOTHING_OPEN: &str = "No feature is open; open one with Edit feature first";
const MORE_HINT: &str = "Rename, move, suppress, roll back or delete (also on right-click)";
const DIMENSION_NAME_SHARE: f32 = 0.32;
const MOST_PREVIEW_WIDTH: f32 = 84.0;
const LEAST_FIELD_WIDTH: f32 = 48.0;
const CONSTRAINT_MORE: &str = "Disable or delete (also on right-click)";
const FINISH_SKETCH_LABEL: &str = "Finish sketch";
const PLACE_ON_PLANE_LABEL: &str = "Place on selected plane";
const PLACE_ON_FACE_LABEL: &str = "Place on selected face";
const DETACH_LABEL: &str = "Detach";
pub const FOLLOWS_DELETED: &str = "Follows a feature that no longer exists";
const DETACH_FROM_PLACE_HINT: &str =
    "Keep the sketch where it is and stop following what it lies on";
const DETACH_FROM_DELETED_HINT: &str =
    "Keep the sketch's curves where they are and stop following what was deleted";
const RECOMPUTE_LABEL: &str = "Recompute";
const SHOW_PLACE_LABEL: &str = "Show where";
const UPDATE_REFERENCES_LABEL: &str = "Update references";
const HEALED_HINT: &str =
    "Some of what it uses changed and was matched to the most similar geometry";
pub const HEALING_AWAITS_RECOMPUTE: &str =
    "The recompute has not checked its references since the last change; wait for it to finish";
pub const OPEN_SAMPLE_LABEL: &str = "Open a sample";
pub const EMPTY_TREE: &str = "The model has no features yet.";
pub const DIMENSIONS_TITLE: &str = "Dimensions";
pub const CONSTRAINTS_TITLE: &str = "Constraints";
const CARD_ROW_INDENT: f32 = SPACE_M;
const CARD_ROW_GAP: f32 = SPACE_SM;
pub const ROLLBACK_BAR_NAME: &str = "Rollback bar";
pub const END_OF_MODEL: &str = "End of model";
const ROLLBACK_BAR_HINT: &str = "Drag to roll the model back to any point: features below the \
                                 bar are not computed, and new features go in above it";
const SUPPRESSED_HINT: &str = "Suppressed: left out when the model is computed";
const ROLLED_BACK_HINT: &str = "Below the rollback bar: not computed";
pub const DELETE_WITH_DEPENDENTS: &str = "Delete with dependents";
pub const KEEP_DEPENDENTS: &str = "Keep dependents";
pub const CANCEL_DELETE: &str = "Cancel";
const BAR_ROW_HEIGHT: f32 = CONTROL_HEIGHT;
const BAR_AT_REST: f32 = BORDER_WIDTH;
const BAR_IN_USE: f32 = 3.0;
const DROP_LINE_WIDTH: f32 = 2.0;
const DROP_REASON_OFFSET: egui::Vec2 = vec2(18.0, 12.0);
const DROP_REASON_WIDTH: f32 = 280.0;
const DEPENDENTS_HEIGHT: widgets::ListHeight = widgets::ListHeight::Medium;
const AUTOSCROLL_EDGE: f32 = 24.0;
const AUTOSCROLL_RATE: f32 = 0.5;
const FILTER_FROM_FEATURES: usize = 6;
pub const FILTER_HINT: &str = "Filter features by name, kind or state";
const FAILED_WORD: &str = "failed";
const OUTDATED_WORD: &str = "outdated";
const WAITING_WORD: &str = "waiting";
const SUPPRESSED_WORD: &str = "suppressed";
const HIDDEN_WORD: &str = "hidden";
const MAX_LISTED_RELATIONS: usize = 12;
const USES_LABEL: &str = "Uses";
const USED_BY_LABEL: &str = "Used by";
const UNSUPPRESS_LABEL: &str = "Unsuppress";
const ROLL_FORWARD_LABEL: &str = "Roll forward to here";
const NOTHING_TO_FILTER: &str = "The model has no features to filter yet";
pub const CLEAR_FILTER_LABEL: &str = "Clear the filter";

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum TreeError {
    #[error("Select a feature in the tree, or open one, first")]
    NoFeatureChosen,
    #[error(
        "Select geometry in an edited sketch, or a feature in the tree, to delete it. Delete face \
         takes a selected face away and Remove body a body"
    )]
    NothingSelected,
    #[error("Every reference it holds is found as it was chosen")]
    NothingHealed,
    #[error("{}", HEALING_AWAITS_RECOMPUTE)]
    HealingAwaitsRecompute,
    #[error("The rollback bar is already at the end")]
    BarAtEnd,
    #[error("The rollback bar is already at the top")]
    BarAtTop,
    #[error("The rollback bar is already right below {name}")]
    BarBelow { name: String },
    #[error("{name} no longer exists")]
    FeatureGone { name: String },
    #[error("{name} is already the first feature")]
    AlreadyFirst { name: String },
    #[error("{name} is already the last feature")]
    AlreadyLast { name: String },
    #[error("{name} is suppressed; unsuppress it to edit it")]
    Suppressed { name: String },
    #[error("{name} is below the rollback bar; roll forward past it to edit it")]
    RolledBack { name: String },
    #[error("{name} is already being edited")]
    AlreadyEdited { name: String },
    #[error("{name} is an imported body and has no settings to edit")]
    ImportedBody { name: String },
    #[error("{name} is not made from a sketch, so there is none to edit")]
    NotFromASketch { name: String },
    #[error("The sketch of {name} is no longer in the model")]
    SketchGone { name: String },
    #[error("{name} does not lie on a face or datum plane, and nothing it follows was deleted")]
    NotAttached { name: String },
    #[error("{name} has no position yet; recompute the model first")]
    NoPosition { name: String },
    #[error("{name} is not {kind}")]
    NotOfKind { name: String, kind: &'static str },
    #[error(transparent)]
    Group(#[from] GroupError),
    #[error(transparent)]
    Visibility(#[from] VisibilityError),
    #[error(transparent)]
    Reverse(#[from] ReverseError),
    #[error(transparent)]
    Rejected(#[from] EditError),
    #[error(transparent)]
    Placement(crate::sketch_placement::PlaceError),
    #[error(transparent)]
    Solid(#[from] solid_panel::SolidChangeError),
    #[error(transparent)]
    Regions(#[from] solid_tools::RegionError),
    #[error(transparent)]
    Mirror(#[from] mirror_tools::MirrorToolError),
    #[error(transparent)]
    Split(#[from] split_tools::SplitError),
    #[error(transparent)]
    SplitFace(#[from] split_face_tools::SplitFaceError),
    #[error(transparent)]
    Move(#[from] move_tools::MoveError),
    #[error(transparent)]
    Datum(#[from] datum_panel::DatumError),
    #[error(transparent)]
    Pattern(#[from] pattern_tools::PatternToolError),
    #[error(transparent)]
    Blend(#[from] blend_tools::BlendError),
}

impl Reason for TreeError {
    fn reason(&self) -> Cow<'static, str> {
        Cow::Owned(self.to_string())
    }
}

pub fn show(
    ui: &mut Ui,
    model: &Model,
    context: &TreeContext<'_>,
    state: &mut PanelState,
    actions: &mut Vec<Action>,
) {
    let editing = context.editing;
    let edited = editing.feature().or(editing.solid());

    if let Some(finished) = state
        .opened_for_editing
        .filter(|opened| Some(*opened) != edited)
    {
        state.opened_for_editing = None;
        state.finished_editing = Some(finished);
    }

    tree_row::tree(ui, TREE_NAME, |ui| {
        tree_row::rows(ui, |ui| {
            rows(ui, model, context, state, actions);
        });
    });
    combining_card(
        ui,
        model,
        Drawn::new(model.document(), Some(context.isolated)),
        editing,
        actions,
    );
    first_pick_card(ui, editing, actions);
}

fn first_pick_card(ui: &mut Ui, editing: &SketchEditing, actions: &mut Vec<Action>) {
    let shown = Id::unique("first-pick-card-shown");
    let Some(tool) = editing.awaited_face() else {
        ui.data_mut(|data| data.remove_by_type::<FirstPickShown>());
        return;
    };

    ui.add_space(SPACE_S);

    let rect = ui
        .scope(|ui| first_pick::card(ui, tool, actions))
        .response
        .rect;
    let first_frame = ui.data_mut(|data| data.get_temp::<FirstPickShown>(shown).is_none());

    if first_frame {
        ui.data_mut(|data| data.insert_temp(shown, FirstPickShown));
        scroll_into_view(ui, rect);
    }
}

#[derive(Clone, Copy)]
struct FirstPickShown;

fn combining_card(
    ui: &mut Ui,
    model: &Model,
    drawn: Drawn<'_>,
    editing: &SketchEditing,
    actions: &mut Vec<Action>,
) {
    let shown = Id::unique("combining-card-shown");
    let Some(combining) = editing.combining() else {
        ui.data_mut(|data| data.remove_by_type::<CombiningShown>());
        return;
    };

    ui.add_space(SPACE_S);

    let rect = ui
        .scope(|ui| combine_panel::show_choosing(ui, model, drawn, combining, actions))
        .response
        .rect;
    let first_frame = ui.data_mut(|data| data.get_temp::<CombiningShown>(shown).is_none());

    if first_frame {
        ui.data_mut(|data| data.insert_temp(shown, CombiningShown));
        scroll_into_view(ui, rect);
    }
}

#[derive(Clone, Copy)]
struct CombiningShown;

fn rows(
    ui: &mut Ui,
    model: &Model,
    context: &TreeContext<'_>,
    state: &mut PanelState,
    actions: &mut Vec<Action>,
) {
    let (selection, editing, keymap) = (context.selection, context.editing, context.keymap);
    let document = model.document();

    principal_tree::show(ui, model, selection, state, actions);
    bodies_tree::show(ui, model, context, state, actions);

    let count = document.features().len();

    if count == 0 {
        tree_row::content(ui, |ui| empty_tree(ui, actions));
        state.dragging = None;
        return;
    }

    let query = filter_field(ui, state, count);
    let filtering = !query.is_empty();

    if filtering {
        let matched = document
            .features()
            .filter(|feature| kept_by_filter(model, state, editing, feature, &query))
            .count();

        tree_row::content(ui, |ui| {
            ui.add(
                Label::new(widgets::muted(
                    format!(
                        "{matched} of {count} · Drag and rollback return when the filter is cleared"
                    ),
                    ui,
                ))
                .wrap(),
            );
        });
    }

    let bar = document.bar_index();
    let rows_top = ui.cursor().top();
    let chosen: BTreeSet<FeatureId> = state.chosen().into_iter().collect();
    let mut placed = Vec::with_capacity(count + 1);
    let mut drawn = Vec::with_capacity(count);
    let mut range_to = None;
    let mut previous_group: Option<&str> = None;
    let mut folded: Option<Rect> = None;

    for (index, feature) in document.features().enumerate() {
        if index == bar && !filtering {
            placed.push((
                TreeRow::Bar,
                rollback_bar(ui, document, keymap, state, actions),
            ));
        }

        let id = feature.id();

        if filtering && !kept_by_filter(model, state, editing, feature, &query) {
            continue;
        }

        let group = feature.group.as_deref().filter(|_| !filtering);

        if group != previous_group {
            folded = None;

            if let Some(name) = group {
                let run = document.group_run(id);
                let header = feature_groups::header(ui, document, state, actions, &run, name);

                folded = (!header.open).then_some(header.rect);
            }
        }

        previous_group = group;

        if let Some(header) = folded {
            let hidden = Rect::from_min_size(header.left_bottom(), vec2(header.width(), 0.0));

            placed.push((TreeRow::Feature(id), hidden));
            continue;
        }

        let row = Row {
            selected: chosen.contains(&id) || state.reads_selected(id),
            grouped: group.is_some(),
            ..Row::of(ui, document, context, feature, index)
        };

        drawn.push(id);

        let rect = ui
            .push_id(("feature", id), |ui| {
                if let Some(rect) = off_screen_row(ui, model, state, &row) {
                    return rect;
                }

                let shown = feature_row(ui, model, state, actions, &row);

                if is_plain(ui, model, state, &row) {
                    state.plain_row_height = Some(shown.rect.height());
                }

                range_to = shown.range_to.or(range_to);
                shown.rect
            })
            .inner;

        placed.push((TreeRow::Feature(id), rect));
    }

    if let Some(end) = range_to {
        choose_range(state, &drawn, end);
    }

    show_links(ui, model, state, &placed);

    if filtering {
        if placed.is_empty() {
            no_match(ui, state);
        }

        return;
    }

    if bar >= count {
        placed.push((
            TreeRow::Bar,
            rollback_bar(ui, document, keymap, state, actions),
        ));
    }

    let rows_area = Rect::from_x_y_ranges(
        ui.clip_rect().x_range(),
        rows_top..=ui.cursor().top().max(rows_top),
    );

    drag_and_drop(ui, document, state, actions, &placed, rows_area);
}

fn show_links(ui: &Ui, model: &Model, state: &mut PanelState, placed: &[(TreeRow, Rect)]) {
    let rows: Vec<(FeatureId, Rect)> = placed
        .iter()
        .filter_map(|(row, rect)| match row {
            TreeRow::Feature(id) => Some((*id, *rect)),
            TreeRow::Bar => None,
        })
        .collect();
    let hovered = rows
        .iter()
        .find(|(_, rect)| rect.height() > 0.0 && ui.rect_contains_pointer(*rect))
        .map(|(id, _)| *id);
    let document = model.document();

    let Some(feature) = hovered
        .or(state.selected)
        .and_then(|id| document.feature(id))
    else {
        return;
    };
    let links = state.links.links(document, model.revision(), feature);

    feature_links::paint(ui, &rows, &feature_links::marks(feature.id(), links));

    let description = links.description(document, feature);

    ui.ctx()
        .accesskit_node_builder(feature_links::row_id(feature.id()), |node| {
            node.set_description(description);
        });
}

fn filter_field(ui: &mut Ui, state: &mut PanelState, count: usize) -> String {
    let wanted = state.take_focus(Focus::TreeFilter);
    let focused = ui.memory(|memory| memory.has_focus(Focus::TreeFilter.field_id()));

    if count < FILTER_FROM_FEATURES && state.tree_filter.is_empty() && !wanted && !focused {
        return String::new();
    }

    tree_row::content(ui, |ui| {
        let has_text = !state.tree_filter.is_empty();
        let (escaped, clicked_clear) = Sides::new().shrink_left().show(
            ui,
            |ui| {
                let muted = appearance::tokens(ui).text_muted;

                widgets::icon_label(ui, icons::SEARCH, muted);

                let field = widgets::text_field(ui, |ui| {
                    widgets::spoken_as(
                        ui.add(
                            TextEdit::singleline(&mut state.tree_filter)
                                .id(Focus::TreeFilter.field_id())
                                .hint_text(FILTER_HINT)
                                .desired_width(f32::INFINITY),
                        ),
                        FILTER_HINT,
                    )
                });

                if wanted {
                    field.request_focus();
                }
                has_text && widgets::escape_cancels(ui, &field)
            },
            |ui| has_text && widgets::icon_button(ui, icons::CLOSE, CLEAR_FILTER_LABEL).clicked(),
        );

        if escaped || clicked_clear {
            state.tree_filter.clear();
        }
    });
    state.tree_filter.trim().to_lowercase()
}

fn kept_by_filter(
    model: &Model,
    state: &PanelState,
    editing: &SketchEditing,
    feature: &Feature,
    query: &str,
) -> bool {
    let id = feature.id();
    feature.name.to_lowercase().contains(query)
        || state_words(model, feature)
            .iter()
            .any(|word| word.contains(query))
        || feature
            .group
            .as_deref()
            .is_some_and(|group| group.to_lowercase().contains(query))
        || kind_words(&feature.kind)
            .iter()
            .any(|word| word.contains(query))
        || editing.feature() == Some(id)
        || editing.solid() == Some(id)
        || state.revealing(id)
        || state.wants_focus(Focus::Feature(id))
        || state.focus_inside(id)
        || state
            .renaming
            .is_some_and(|renaming| renaming.feature == id)
}

fn state_words(model: &Model, feature: &Feature) -> Vec<&'static str> {
    let computed = model
        .evaluation()
        .feature(feature.id())
        .map(|status| &status.state);
    let failed = matches!(computed, Some(FeatureState::Failed(_))).then_some(FAILED_WORD);
    let outdated = matches!(computed, Some(FeatureState::Outdated)).then_some(OUTDATED_WORD);
    let waiting = matches!(computed, Some(FeatureState::Waiting(_))).then_some(WAITING_WORD);
    let suppressed = feature.suppressed.then_some(SUPPRESSED_WORD);
    let hidden = feature.hidden.then_some(HIDDEN_WORD);
    [failed, outdated, waiting, suppressed, hidden]
        .into_iter()
        .flatten()
        .collect()
}

pub fn kind_words(kind: &FeatureKind) -> &'static [&'static str] {
    match kind {
        FeatureKind::Sketch(_) => &["sketch"],
        FeatureKind::Solid(SolidFeature::Extrude(_)) => &["extrude", "extrusion"],
        FeatureKind::Solid(SolidFeature::Revolve(_)) => &["revolve", "revolution"],
        FeatureKind::Solid(SolidFeature::Sweep(_)) => &["sweep", "pipe"],
        FeatureKind::Pipe(_) => &["pipe", "tube", "tubing", "handrail", "cable", "sweep"],
        FeatureKind::Loft(_) => &["loft", "blend", "skin", "transition"],
        FeatureKind::Coil(_) => &["coil", "spring", "helix", "spiral", "winding"],
        FeatureKind::Helix(_) => &[
            "helix",
            "spiral",
            "flat spiral",
            "clock spring",
            "curve",
            "thread path",
        ],
        FeatureKind::Rib(_) => &["rib", "web", "stiffener", "gusset", "brace"],
        FeatureKind::Blend(blend) => match blend.kind {
            BlendKind::Fillet => &["fillet", "round"],
            BlendKind::Chamfer => &["chamfer", "bevel"],
        },
        FeatureKind::Shell(_) => &["shell", "hollow"],
        FeatureKind::OffsetFace(_) => &["offset", "face", "press", "pull", "move face"],
        FeatureKind::DeleteFace(_) => &["delete", "face", "remove", "defeature", "heal", "fill"],
        FeatureKind::Emboss(_) => &["emboss", "deboss", "engrave", "text", "relief", "label"],
        FeatureKind::MoveFace(_) => &["move", "face", "tilt", "shift", "push", "pull", "hole"],
        FeatureKind::Draft(_) => &[
            "draft", "taper", "angle", "mould", "mold", "neutral", "pull",
        ],
        FeatureKind::ReplaceFace(_) => &["replace", "face", "plane", "level", "align", "flatten"],
        FeatureKind::SplitFace(_) => &["split", "face", "part line", "imprint", "divide"],
        FeatureKind::Primitive(primitive) => match primitive.shape.kind() {
            PrimitiveKind::Box => &["box", "block", "cube", "primitive"],
            PrimitiveKind::Cylinder => &["cylinder", "post", "primitive"],
            PrimitiveKind::Sphere => &["sphere", "ball", "primitive"],
            PrimitiveKind::Torus => &["torus", "ring", "primitive"],
            PrimitiveKind::Cone => &["cone", "frustum", "primitive"],
            PrimitiveKind::Wedge => &["wedge", "ramp", "primitive"],
            PrimitiveKind::Prism => &["prism", "polygon", "primitive"],
        },
        FeatureKind::Thread(_) => &["thread", "tap", "screw", "cosmetic thread"],
        FeatureKind::Combine(combine) => match combine.operation {
            CombineOperation::Join => &["combine", "join", "union"],
            CombineOperation::Cut => &["combine", "cut", "subtract", "difference"],
            CombineOperation::Intersect => &["combine", "intersect", "intersection"],
        },
        FeatureKind::Move(movement) if movement.copy => &["copy", "body"],
        FeatureKind::Move(_) => &["move", "body"],
        FeatureKind::Mirror(_) => &["mirror", "body"],
        FeatureKind::Split(_) => &["split", "body", "cut"],
        FeatureKind::Mate(_) => &["mate", "align", "place", "body"],
        FeatureKind::Scale(_) => &["scale", "body"],
        FeatureKind::Hole(_) => &["hole", "drill"],
        FeatureKind::Pattern(pattern) => match pattern.kind {
            PatternKind::Linear { .. } => &["linear pattern", "pattern"],
            PatternKind::Circular(_) => &["circular pattern", "pattern"],
            PatternKind::Curve(_) => &["curve pattern", "path pattern", "pattern"],
            PatternKind::Points(_) => &["point pattern", "sketch pattern", "pattern"],
        },
        FeatureKind::Datum(Datum::Plane(_) | Datum::PlaneThrough(_)) => &["datum plane", "plane"],
        FeatureKind::Datum(Datum::Axis(_)) => &["datum axis", "axis"],
        FeatureKind::Datum(Datum::Point(_) | Datum::PointBy(_)) => &["datum point", "point"],

        FeatureKind::Datum(Datum::Frame(_)) => {
            &["coordinate system", "frame", "origin", "axes", "datum"]
        }

        FeatureKind::Import(_) => &["import", "imported", "step"],
        FeatureKind::Remove(_) => &["remove", "body"],
        FeatureKind::Measurement(_) => &["measurement", "measure", "reading", "clearance"],
        FeatureKind::ReferenceImage(_) => &[
            "reference image",
            "image",
            "picture",
            "photo",
            "canvas",
            "trace",
        ],
    }
}

fn no_match(ui: &mut Ui, state: &mut PanelState) {
    let text = format!(
        "No feature is named like “{}” or is of that kind or state.",
        state.tree_filter.trim()
    );
    let clear = tree_row::content(ui, |ui| {
        widgets::empty_state(ui, icons::SEARCH, &text, |ui| {
            let button = widgets::small_button(ui, icons::CLOSE, CLEAR_FILTER_LABEL);
            ui.add(button).clicked()
        })
    });

    if clear {
        state.tree_filter.clear();
        state.request_focus(Focus::TreeFilter);
    }
}

fn empty_tree(ui: &mut Ui, actions: &mut Vec<Action>) {
    widgets::empty_state(ui, icons::FEATURES, EMPTY_TREE, |ui| {
        let title = Command::NewSketch.title();
        let new_sketch = widgets::small_button(ui, icons::command(Command::NewSketch), &title);

        if ui
            .add(new_sketch)
            .on_hover_text("Start a sketch on the plane or flat face you click next")
            .clicked()
        {
            actions.push(Action::Editing(EditingCommand::NewSketch(None)));
        }

        let sample = widgets::small_button(ui, icons::SAMPLE, OPEN_SAMPLE_LABEL);

        if ui
            .add(sample)
            .on_hover_text("Choose one of the sample models to open")
            .clicked()
        {
            actions.push(Action::Preferences(PreferencesCommand::ShowWelcome));
        }
    });
}

pub struct Row<'a> {
    pub feature: &'a Feature,
    selection: &'a Selection,
    shown_bodies: Drawn<'a>,
    keymap: &'a Keymap,
    edited: bool,
    apart: bool,
    pub opened: Option<Opened>,
    taking_regions: Option<&'a Feature>,
    selected: bool,
    rolled_back: bool,
    grouped: bool,
}

impl<'a> Row<'a> {
    pub fn of(
        ui: &Ui,
        document: &'a Document,
        context: &TreeContext<'a>,
        feature: &'a Feature,
        index: usize,
    ) -> Self {
        let editing = context.editing;
        let id = feature.id();
        Self {
            feature,
            selection: context.selection,
            shown_bodies: Drawn::new(document, Some(context.isolated)),
            keymap: context.keymap,
            edited: editing.feature() == Some(id) || editing.solid() == Some(id),
            apart: properties_panel::shown(ui.ctx(), editing) == Some(id),
            opened: editing.opened().filter(|opened| opened.feature == id),
            taking_regions: editing
                .solid()
                .and_then(|open| document.feature(open))
                .filter(|open| open.kind.solid().is_some()),
            selected: false,
            rolled_back: index >= document.bar_index(),
            grouped: false,
        }
    }

    fn active(&self) -> bool {
        !self.rolled_back && !self.feature.suppressed
    }
}

fn rollback_bar(
    ui: &mut Ui,
    document: &Document,
    keymap: &Keymap,
    state: &mut PanelState,
    actions: &mut Vec<Action>,
) -> Rect {
    let tokens = appearance::tokens(ui);
    let below = document
        .features()
        .len()
        .saturating_sub(document.bar_index());
    let (rect, response) = ui.allocate_exact_size(
        vec2(ui.available_width(), BAR_ROW_HEIGHT),
        Sense::click_and_drag(),
    );

    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, ROLLBACK_BAR_NAME));

    let included = document.bar_index();
    let total = document.features().len();
    let caption = if below > 0 {
        format!("{} rolled back", count(below, "feature", "features"))
    } else {
        END_OF_MODEL.to_owned()
    };

    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_role(Role::Slider);
        node.set_numeric_value(included as f64);
        node.set_min_numeric_value(0.0);
        node.set_max_numeric_value(total as f64);
        node.set_numeric_value_step(1.0);
        node.set_value(caption.clone());
        node.add_action(egui::accesskit::Action::Increment);
        node.add_action(egui::accesskit::Action::Decrement);
    });

    let (increment, decrement) = ui.input(|input| {
        (
            input.has_accesskit_action_request(response.id, egui::accesskit::Action::Increment),
            input.has_accesskit_action_request(response.id, egui::accesskit::Action::Decrement),
        )
    });

    if increment {
        state.requested.push(Command::RollbackDown);
    }

    if decrement {
        state.requested.push(Command::RollbackUp);
    }

    let response = response
        .on_hover_text(ROLLBACK_BAR_HINT)
        .on_hover_cursor(CursorIcon::Grab);

    response.context_menu(|ui| {
        widgets::fitted_menu(ui, |ui| {
            let keys = |command| keymap.hint(command).map(str::to_owned);
            let end = roll_to_end(document);

            if menu_entry_with_keys(
                ui,
                icons::ROLL_TO_END,
                "Roll to end",
                keys(Command::RollToEnd),
                &end,
            ) && let Ok(transaction) = end
            {
                actions.push(Action::Apply(transaction));
            }

            let up: Result<(), &str> = (included > 0)
                .then_some(())
                .ok_or("The rollback bar is already at the top");

            if menu_entry_with_keys(
                ui,
                icons::command(Command::RollbackUp),
                "Roll up one",
                keys(Command::RollbackUp),
                &up,
            ) {
                state.requested.push(Command::RollbackUp);
            }

            let down: Result<(), &str> = (below > 0)
                .then_some(())
                .ok_or("The rollback bar is already at the end");

            if menu_entry_with_keys(
                ui,
                icons::command(Command::RollbackDown),
                "Roll down one",
                keys(Command::RollbackDown),
                &down,
            ) {
                state.requested.push(Command::RollbackDown);
            }
        });
    });

    if response.drag_started() {
        state.dragging = Some(TreeRow::Bar);
    }

    let emphasised =
        response.hovered() || response.has_focus() || state.dragging == Some(TreeRow::Bar);
    let (grip_color, line) = if emphasised {
        (tokens.accent, Stroke::new(BAR_IN_USE, tokens.accent))
    } else if below > 0 {
        (
            tokens.accent_text,
            Stroke::new(BAR_IN_USE, tokens.accent_text),
        )
    } else {
        (
            tokens.text_muted,
            Stroke::new(BAR_AT_REST, tokens.field_border),
        )
    };
    let painter = ui.painter();
    let middle = rect.center().y;

    let grip = painter.text(
        pos2(rect.left() + SPACE_S, middle),
        Align2::LEFT_CENTER,
        icons::ROLLBACK_BAR,
        FontId::new(ICON_SIZE, fonts::icons()),
        grip_color,
    );
    let caption = painter.text(
        pos2(grip.right() + SPACE_M, middle),
        Align2::LEFT_CENTER,
        caption,
        TextStyle::Small.resolve(ui.style()),
        tokens.text_muted,
    );
    let start = caption.right() + SPACE_M;

    if start < rect.right() {
        painter.hline(start..=rect.right(), middle, line);
    }

    if response.has_focus() {
        tree_row::focus_outline(ui, rect);
    }

    if below > 0 {
        tree_row::content(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                let button = widgets::small_button(ui, icons::ROLL_TO_END, "Roll to end");

                if ui
                    .add(button)
                    .on_hover_text("Move the rollback bar back to the end of the model")
                    .clicked()
                    && let Ok(transaction) = roll_to_end(document)
                {
                    actions.push(Action::Apply(transaction));
                }
            });
        });
    }
    rect
}

fn drag_and_drop(
    ui: &mut Ui,
    document: &Document,
    state: &mut PanelState,
    actions: &mut Vec<Action>,
    placed: &[(TreeRow, Rect)],
    rows_area: Rect,
) {
    let Some(dragged) = state.dragging else {
        return;
    };
    let (pointer, held, cancelled) = ui.input_mut(|input| {
        (
            input.pointer.latest_pos(),
            input.pointer.primary_down(),
            input.consume_key(Modifiers::NONE, Key::Escape),
        )
    });

    let Some(pointer) = pointer.filter(|_| !cancelled) else {
        state.dragging = None;
        return;
    };
    let visible = ui.clip_rect();

    let beyond_top = visible.top() + AUTOSCROLL_EDGE - pointer.y;
    let beyond_bottom = pointer.y - (visible.bottom() - AUTOSCROLL_EDGE);

    if held && visible.x_range().contains(pointer.x) {
        if beyond_top > 0.0 {
            ui.scroll_with_delta(vec2(0.0, beyond_top * AUTOSCROLL_RATE));
        } else if beyond_bottom > 0.0 {
            ui.scroll_with_delta(vec2(0.0, -beyond_bottom * AUTOSCROLL_RATE));
        }
    }

    if !visible.contains(pointer) || !rows_area.contains(pointer) {
        if !held {
            state.dragging = None;
        }

        return;
    }

    let gap = placed
        .iter()
        .position(|(_, rect)| pointer.y < rect.center().y)
        .unwrap_or(placed.len());
    let together = match dragged {
        TreeRow::Feature(id) => {
            let chosen = state.chosen();
            (chosen.len() > 1 && chosen.contains(&id)).then_some(chosen)
        }

        TreeRow::Bar => None,
    };

    let outcome = match &together {
        Some(features) => document.move_features(
            features,
            gap,
            format!("Move {}", count(features.len(), "feature", "features")),
        ),
        None => document.move_row(dragged, gap, drag_label(document, dragged)),
    };

    if !held {
        state.dragging = None;

        if let Ok(transaction) = outcome
            && !transaction.is_empty()
        {
            actions.push(Action::Apply(transaction));
        }

        return;
    }

    let tokens = appearance::tokens(ui);
    let line = match placed.get(gap) {
        Some((_, rect)) => rect.top() - tree_row::ROW_GAP / 2.0,
        None => placed.last().map_or(pointer.y, |(_, rect)| {
            rect.bottom() + tree_row::ROW_GAP / 2.0
        }),
    };
    let span = placed
        .first()
        .map_or_else(|| ui.max_rect().x_range(), |(_, rect)| rect.x_range());

    match &outcome {
        Ok(transaction) if transaction.is_empty() => {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        }

        Ok(_) => {
            ui.painter()
                .hline(span, line, Stroke::new(DROP_LINE_WIDTH, tokens.accent));
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        }

        Err(error) => {
            ui.painter()
                .hline(span, line, Stroke::new(DROP_LINE_WIDTH, tokens.error));
            ui.ctx().set_cursor_icon(CursorIcon::NotAllowed);
            drop_refusal(ui.ctx(), pointer, &error.to_string());
        }
    }

    ui.ctx().request_repaint();
}

fn drag_label(document: &Document, row: TreeRow) -> String {
    match row {
        TreeRow::Feature(id) => format!("Move {}", feature_name(document, id)),
        TreeRow::Bar => "Move the rollback bar".to_owned(),
    }
}

fn drop_refusal(ctx: &egui::Context, pointer: Pos2, reason: &str) {
    Area::new(Id::unique("feature-tree-drop-refusal"))
        .order(Order::Tooltip)
        .fixed_pos(pointer + DROP_REASON_OFFSET)
        .interactable(false)
        .show(ctx, |ui| {
            Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_max_width(DROP_REASON_WIDTH);
                ui.horizontal_wrapped(|ui| {
                    let color = appearance::tokens(ui).error;

                    widgets::icon_label(ui, icons::FAILED, color);
                    ui.label(reason);
                });
            });
        });
}

fn feature_name(document: &Document, id: FeatureId) -> String {
    document
        .feature(id)
        .map_or_else(|| "the feature".to_owned(), |feature| feature.name.clone())
}

enum Name {
    Shown(Response),
    Renaming(field::FieldResponse<Transaction>),
}

fn off_screen_row(ui: &mut Ui, model: &Model, state: &PanelState, row: &Row<'_>) -> Option<Rect> {
    let height = state.plain_row_height?;

    if near_view(ui, height) || !is_plain(ui, model, state, row) {
        return None;
    }
    Some(ui.allocate_space(vec2(ui.available_width(), height)).1)
}

pub fn near_view(ui: &Ui, height: f32) -> bool {
    let estimate = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), height));
    ui.clip_rect()
        .intersects(estimate.expand(height + ui.spacing().item_spacing.y))
}

fn is_plain(ui: &Ui, model: &Model, state: &PanelState, row: &Row<'_>) -> bool {
    let id = row.feature.id();
    let status = model.evaluation().feature(id);
    let has_callout = status.is_some_and(|status| {
        matches!(
            status.state,
            FeatureState::Failed(_) | FeatureState::Waiting(_) | FeatureState::Outdated
        ) || (status.state == FeatureState::UpToDate && status.healing.is_some())
    });
    let collapsed = CollapsingState::load(ui.ctx(), ui.make_persistent_id(("feature-header", id)))
        .is_none_or(|collapsing| collapsing.openness(ui.ctx()) == 0.0);
    let row_focused = ui.memory(|memory| memory.has_focus(Id::unique(("feature-row", id))));
    !row.edited
        && !has_callout
        && collapsed
        && !row_focused
        && state.opened_for_editing != Some(id)
        && state.finished_editing != Some(id)
        && state.renaming.is_none_or(|renaming| renaming.feature != id)
        && !state.revealing(id)
        && !state.focus_inside(id)
        && !state.wants_focus(Focus::Feature(id))
}

struct ShownRow {
    rect: Rect,
    range_to: Option<FeatureId>,
}

fn feature_row(
    ui: &mut Ui,
    model: &Model,
    state: &mut PanelState,
    actions: &mut Vec<Action>,
    row: &Row<'_>,
) -> ShownRow {
    let document = model.document();
    let feature = row.feature;
    let id = feature.id();
    let status = model.evaluation().feature(id);
    let renaming = state.renaming.filter(|renaming| renaming.feature == id);

    let mut collapsing = CollapsingState::load_with_default_open(
        ui.ctx(),
        ui.make_persistent_id(("feature-header", id)),
        false,
    );
    let editing_started = row.edited && state.opened_for_editing != Some(id);

    if editing_started {
        state.opened_for_editing = Some(id);
        state.reveal(id);
    }

    if row.apart {
        if editing_started {
            collapsing.set_open(false);
        }
    } else if state.focus_inside(id) || editing_started {
        collapsing.set_open(true);
    } else if state.finished_editing == Some(id) {
        state.finished_editing = None;
        collapsing.set_open(false);
    }

    let tokens = appearance::tokens(ui);
    let open = collapsing.is_open();
    let look = Look {
        selected: row.selected,
        open: row.edited,
    };

    let shown = tree_row::show(
        ui,
        look,
        |ui| {
            if row.grouped {
                ui.add_space(GROUP_INDENT);
            }

            let toggle = tree_row::chevron(ui, open, &feature.name);

            widgets::icon_label(ui, icons::feature(&feature.kind), kind_color(&tokens, row));

            let name = match renaming {
                Some(renaming) => Name::Renaming(rename_field(ui, document, feature, renaming)),

                None => {
                    ui.add(
                        Label::new(name_text(ui, row, status))
                            .selectable(false)
                            .truncate(),
                    );
                    Name::Shown(tree_row::sense(
                        ui,
                        feature_links::row_id(id),
                        toggle.rect.right(),
                        &feature.name,
                        Item::new(
                            if row.grouped { NESTED_LEVEL } else { TOP_LEVEL },
                            row.selected,
                        )
                        .expanded(open),
                    ))
                }
            };
            (toggle.clicked(), name)
        },
        |ui| {
            tree_row::slot(ui, |ui| more_menu(ui, model, state, actions, row));
            tree_row::slot(ui, |ui| visibility_button(ui, row, actions));
            tree_row::slot(ui, |ui| {
                if row.active() || row.edited {
                    edit_button(ui, row, actions);
                }
            });

            if let Some(opened) = row.opened {
                tree_row::slot(ui, |ui| cancel_button(ui, row.feature, opened, actions));
            }

            tree_row::slot(ui, |ui| {
                let computed = status.filter(|_| !model.evaluation().is_pending(id));

                status_icon(ui, row, computed);
            });
        },
    );
    let row_rect = shown.rect;

    if ui.rect_contains_pointer(row_rect) {
        state.hovered_row = Some(id);
    }

    let (toggled, name) = shown.leading;

    if toggled {
        collapsing.toggle(ui);
    }

    let asked_to_focus = state.wants_focus(Focus::Feature(id));
    let range_to = match name {
        Name::Shown(name) => {
            if name.has_focus() {
                tree_row::focus_outline(ui, row_rect);
            }
            respond(ui, model, state, actions, row, &mut collapsing, name)
        }

        Name::Renaming(field) => {
            finish_renaming(ui, state, actions, id, field);
            None
        }
    };

    let has_callout = !row.apart && calls_out(model, id);

    if has_callout || collapsing.openness(ui.ctx()) > 0.0 {
        let below = tree_row::indented(ui, |ui| {
            let shown = ui.scope(|ui| {
                if has_callout {
                    callouts(ui, model, state, actions, row);
                }
            });

            if asked_to_focus && has_callout {
                scroll_into_view(ui, row_rect.union(shown.response.rect));
            }
            collapsing.show_body_unindented(ui, |ui| {
                widgets::card(ui, |ui| {
                    if row.apart {
                        ui.add(
                            Label::new(widgets::muted(properties_panel::SHOWN_APART, ui)).wrap(),
                        );
                    } else {
                        settings(ui, model, state, actions, row);
                    }
                });
            })
        });

        ui.add_space(SPACE_S);

        if state.revealing(id) {
            let card = below.map_or(row_rect, |below| row_rect.union(below.response.rect));

            scroll_into_view(ui, card);
        }
    } else if state.revealing(id) {
        scroll_into_view(ui, row_rect);
    }

    collapsing.store(ui.ctx());
    ShownRow {
        rect: row_rect,
        range_to,
    }
}

fn healing_of(status: Option<&FeatureStatus>) -> Option<&Healing> {
    status
        .filter(|status| status.state == FeatureState::UpToDate)
        .and_then(|status| status.healing.as_deref())
}

pub fn calls_out(model: &Model, id: FeatureId) -> bool {
    let status = model.evaluation().feature(id);
    healing_of(status).is_some()
        || matches!(
            status.map(|status| &status.state),
            Some(FeatureState::Failed(_) | FeatureState::Waiting(_) | FeatureState::Outdated)
        )
}

pub fn callouts(
    ui: &mut Ui,
    model: &Model,
    state: &mut PanelState,
    actions: &mut Vec<Action>,
    row: &Row<'_>,
) {
    let document = model.document();
    let id = row.feature.id();
    let status = model.evaluation().feature(id);

    match status.map(|status| &status.state) {
        Some(FeatureState::Failed(error)) => failure(ui, model, state, actions, row, error),
        Some(FeatureState::Waiting(missing)) => waiting(ui, document, actions, row, *missing),
        Some(FeatureState::Outdated) => outdated(ui, actions),
        Some(FeatureState::UpToDate | FeatureState::Suppressed | FeatureState::RolledBack)
        | None => {}
    }

    if let Some(healing) = healing_of(status) {
        let update = model
            .current_healing(id)
            .and_then(|current| current.update(document));

        healed(ui, actions, healing, update);
    }
}

pub fn settings(
    ui: &mut Ui,
    model: &Model,
    state: &mut PanelState,
    actions: &mut Vec<Action>,
    row: &Row<'_>,
) {
    if row.active() {
        body(ui, model, state, actions, row);
    } else {
        inactive_note(ui, model.document(), actions, row);
        ui.add_enabled_ui(false, |ui| body(ui, model, state, actions, row));
    }
}

fn scroll_into_view(ui: &Ui, rect: Rect) {
    if !ui.ctx().will_discard() {
        let taller_than_view = rect.height() > ui.clip_rect().height();

        ui.scroll_to_rect(rect, taller_than_view.then_some(Align::TOP));
    }
}

fn inactive_note(ui: &mut Ui, document: &Document, actions: &mut Vec<Action>, row: &Row<'_>) {
    let feature = row.feature;
    let Err(reason) = editable(document, feature) else {
        return;
    };

    ui.horizontal_wrapped(|ui| {
        let muted = appearance::tokens(ui).text_muted;
        let glyph = if feature.suppressed {
            icons::SUPPRESS
        } else {
            icons::ROLLED_BACK
        };

        widgets::icon_label(ui, glyph, muted);
        ui.label(widgets::muted(format!("{reason}."), ui));
    });
    ui.horizontal_wrapped(|ui| {
        if feature.suppressed {
            let button = widgets::small_button(ui, icons::UNSUPPRESS, UNSUPPRESS_LABEL);

            if ui.add(button).clicked() {
                actions.push(Action::Apply(unsuppress(document, feature.id())));
            }
        }

        if row.rolled_back
            && let Ok(transaction) = roll_to_here(document, feature)
        {
            let button = widgets::small_button(ui, icons::ROLL_TO_HERE, ROLL_FORWARD_LABEL);

            if ui.add(button).clicked() {
                actions.push(Action::Apply(transaction));
            }
        }
    });
}

fn outdated(ui: &mut Ui, actions: &mut Vec<Action>) {
    widgets::callout(ui, Tone::Warning, |ui| {
        ui.label("Not recomputed, because the recompute was cancelled.");

        let recompute =
            widgets::small_button(ui, icons::command(Command::Recompute), RECOMPUTE_LABEL);

        if ui.add(recompute).clicked() {
            actions.push(Action::Recompute);
        }
    });
}

fn healed(ui: &mut Ui, actions: &mut Vec<Action>, healing: &Healing, update: Option<Transaction>) {
    widgets::callout(ui, Tone::Warning, |ui| {
        ui.label(healing.reason());
        ui.label(widgets::muted(healing.remedy(), ui));

        let Some(update) = update else {
            return;
        };
        let button = widgets::small_button(
            ui,
            icons::command(Command::UpdateReferences),
            UPDATE_REFERENCES_LABEL,
        );

        if ui.add(button).clicked() {
            actions.push(Action::Apply(update));
        }
    });
}

fn respond(
    ui: &mut Ui,
    model: &Model,
    state: &mut PanelState,
    actions: &mut Vec<Action>,
    row: &Row<'_>,
    collapsing: &mut CollapsingState,
    name: Response,
) -> Option<FeatureId> {
    let document = model.document();
    let id = row.feature.id();
    let (modifiers, enter) = ui.input(|input| (input.modifiers, input.key_pressed(Key::Enter)));
    let mut range_to = None;

    if name.clicked() {
        range_to = choose(state, id, modifiers);
    } else if name.gained_focus() {
        state.choose_only(id);
    }

    if name.drag_started() {
        state.dragging = Some(TreeRow::Feature(id));
    }

    if state.take_focus(Focus::Feature(id)) {
        state.choose_only(id);
        name.scroll_to_me(Some(Align::Center));
    }

    let renames = name.double_clicked() && state.double_click == DoubleClick::Rename;

    if renames {
        start_renaming(state, row.feature);
    } else if name.double_clicked() || (name.has_focus() && enter) {
        open_feature(ui, document, actions, row, collapsing);
    }

    name.context_menu(|ui| {
        widgets::fitted_menu(ui, |ui| context_menu(ui, model, state, actions, row));
    });
    range_to
}

fn open_feature(
    ui: &Ui,
    document: &Document,
    actions: &mut Vec<Action>,
    row: &Row<'_>,
    collapsing: &mut CollapsingState,
) {
    if row.edited {
        collapsing.set_open(true);
        return;
    }

    let feature = row.feature;
    match edit_command(feature, false) {
        None => collapsing.toggle(ui),
        Some(command) => match editable(document, feature) {
            Ok(()) => actions.push(Action::Editing(command)),
            Err(reason) => actions.push(Action::Inform(Notice::warning(reason.to_string()))),
        },
    }
}

pub fn open_made_by(document: &Document, made_by: FeatureId, actions: &mut Vec<Action>) {
    let Some(feature) = document.feature(made_by) else {
        return;
    };
    let Some(command) = edit_command(feature, false) else {
        return;
    };
    match editable(document, feature) {
        Ok(()) => actions.push(Action::Editing(command)),
        Err(reason) => actions.push(Action::Inform(Notice::warning(reason.to_string()))),
    }
}

fn choose(state: &mut PanelState, id: FeatureId, modifiers: Modifiers) -> Option<FeatureId> {
    if modifiers.command {
        state.toggle_chosen(id);
        return None;
    }

    if modifiers.shift && state.selected.is_some() {
        return Some(id);
    }

    state.choose_only(id);
    None
}

pub fn choose_among(
    state: &mut PanelState,
    shown: &[FeatureId],
    id: FeatureId,
    modifiers: Modifiers,
) {
    if let Some(end) = choose(state, id, modifiers) {
        choose_range(state, shown, end);
    }
}

fn choose_range(state: &mut PanelState, shown: &[FeatureId], end: FeatureId) {
    let place = |wanted: FeatureId| shown.iter().position(|row| *row == wanted);
    match (state.selected.and_then(place), place(end)) {
        (Some(anchor), Some(last)) => {
            let first = anchor.min(last);
            let range = shown
                .iter()
                .skip(first)
                .take(anchor.max(last) - first + 1)
                .copied()
                .collect();

            state.choose_range(range);
        }

        _ => state.choose_only(end),
    }
}

fn body(
    ui: &mut Ui,
    model: &Model,
    state: &mut PanelState,
    actions: &mut Vec<Action>,
    row: &Row<'_>,
) {
    let drafted = manipulator::dragged(ui.ctx())
        .filter(|dragged| *dragged == row.feature.id())
        .and_then(|dragged| model.draft_kind(dragged))
        .map(|kind| {
            let mut shown = row.feature.clone();

            shown.kind = kind.clone();
            shown
        });
    let feature = drafted.as_ref().unwrap_or(row.feature);
    match &feature.kind {
        FeatureKind::Sketch(sketch) => {
            placement(ui, model, row.selection, actions, feature, sketch);
            sketch_body(
                ui,
                model,
                state,
                actions,
                feature,
                &sketch.sketch,
                Shown {
                    selection: row.selection,
                    edited: row.edited,
                    apart: row.apart,
                },
            );
        }

        FeatureKind::Solid(solid) => {
            solid_panel::show(
                ui,
                (model, row.shown_bodies),
                row.selection,
                actions,
                feature,
                solid,
                row.edited,
            );
            body_display(ui, model, feature);
        }

        FeatureKind::Blend(blend) => {
            blend_panel::show(
                ui,
                &blend_panel::EdgesRow {
                    model,
                    selection: row.selection,
                    feature,
                    blend,
                    opened: row.edited,
                },
                &mut state.reference_rows,
                actions,
            );
            body_display(ui, model, feature);
        }

        FeatureKind::Shell(shell) => {
            shell_panel::show(
                ui,
                &shell_panel::FacesRow {
                    model,
                    selection: row.selection,
                    feature,
                    shell,
                    opened: row.edited,
                },
                &mut state.reference_rows,
                actions,
            );
            body_display(ui, model, feature);
        }

        FeatureKind::Thread(thread) => {
            thread_panel::show(ui, model, row.selection, actions, feature, thread);
        }

        FeatureKind::OffsetFace(offset) => {
            offset_face_panel::show(
                ui,
                &offset_face_panel::FacesRow {
                    model,
                    selection: row.selection,
                    feature,
                    offset,
                    opened: row.edited,
                },
                &mut state.reference_rows,
                actions,
            );
            body_display(ui, model, feature);
        }

        FeatureKind::Draft(draft) => {
            draft_panel::show(
                ui,
                &draft_panel::FacesRow {
                    model,
                    selection: row.selection,
                    feature,
                    draft,
                    opened: row.edited,
                },
                &mut state.reference_rows,
                actions,
            );
            body_display(ui, model, feature);
        }

        FeatureKind::ReplaceFace(replace) => {
            replace_face_panel::show(
                ui,
                &replace_face_panel::FacesRow {
                    model,
                    selection: row.selection,
                    feature,
                    replace,
                    opened: row.edited,
                },
                &mut state.reference_rows,
                actions,
            );
            body_display(ui, model, feature);
        }

        FeatureKind::MoveFace(moving) => {
            move_face_panel::show(
                ui,
                &move_face_panel::FacesRow {
                    model,
                    selection: row.selection,
                    feature,
                    moving,
                    opened: row.edited,
                },
                &mut state.reference_rows,
                actions,
            );
            body_display(ui, model, feature);
        }

        FeatureKind::Emboss(emboss) => {
            emboss_panel::show(
                ui,
                &emboss_panel::FacesRow {
                    model,
                    selection: row.selection,
                    feature,
                    emboss,
                    opened: row.edited,
                },
                &mut state.reference_rows,
                actions,
            );
            body_display(ui, model, feature);
        }

        FeatureKind::DeleteFace(deletion) => {
            delete_face_panel::show(
                ui,
                &delete_face_panel::FacesRow {
                    model,
                    selection: row.selection,
                    feature,
                    deletion,
                    opened: row.edited,
                },
                &mut state.reference_rows,
                actions,
            );
            body_display(ui, model, feature);
        }

        FeatureKind::SplitFace(split) => {
            split_face_panel::show(
                ui,
                &split_face_panel::FacesRow {
                    model,
                    selection: row.selection,
                    feature,
                    split,
                    opened: row.edited,
                },
                &mut state.reference_rows,
                actions,
            );
            body_display(ui, model, feature);
        }

        FeatureKind::Primitive(primitive) => {
            primitive_panel::show(
                ui,
                (model, row.shown_bodies),
                row.selection,
                actions,
                feature,
                primitive,
            );
            body_display(ui, model, feature);
        }

        FeatureKind::Pipe(pipe) => {
            pipe_panel::show(
                ui,
                (model, row.shown_bodies),
                row.selection,
                actions,
                feature,
                pipe,
            );
            body_display(ui, model, feature);
        }

        FeatureKind::Loft(loft) => {
            loft_panel::show(
                ui,
                (model, row.shown_bodies),
                (row.selection, row.edited),
                &mut state.reference_rows,
                actions,
                feature,
                loft,
            );
            body_display(ui, model, feature);
        }

        FeatureKind::Coil(coil) => {
            coil_panel::show(
                ui,
                (model, row.shown_bodies),
                row.selection,
                actions,
                feature,
                coil,
            );
            body_display(ui, model, feature);
        }

        FeatureKind::Rib(rib) => {
            rib_panel::show(ui, model, actions, feature, rib);
            body_display(ui, model, feature);
        }

        FeatureKind::Combine(combine) => {
            combine_panel::show(ui, model, actions, feature, combine);
            body_display(ui, model, feature);
        }

        FeatureKind::Hole(hole) => {
            hole_panel::show(ui, model, row.selection, actions, feature, hole);
            body_display(ui, model, feature);
        }

        FeatureKind::Move(movement) => {
            move_panel::show(ui, model, row.selection, actions, feature, movement);
            body_display(ui, model, feature);
        }

        FeatureKind::Mirror(mirror) => {
            let chosen = state.chosen();

            mirror_panel::show(
                ui,
                model,
                (row.selection, &chosen, row.edited),
                &mut state.reference_rows,
                actions,
                feature,
                mirror,
            );
            body_display(ui, model, feature);
        }

        FeatureKind::Split(split) => {
            split_panel::show(ui, model, row.selection, actions, feature, split);
            body_display(ui, model, feature);
        }

        FeatureKind::Mate(mate) => {
            mate_panel::show(ui, model, row.selection, actions, feature, mate);
            body_display(ui, model, feature);
        }

        FeatureKind::Scale(scale) => {
            scale_panel::show(ui, model, row.selection, actions, feature, scale);
            body_display(ui, model, feature);
        }

        FeatureKind::Pattern(pattern) => {
            let chosen = state.chosen();

            pattern_panel::show(
                ui,
                model,
                (row.selection, &chosen),
                actions,
                feature,
                pattern,
            );
            body_display(ui, model, feature);
        }

        FeatureKind::Datum(datum) => {
            datum_panel::show(ui, model, row.selection, actions, feature, datum);
        }

        FeatureKind::Helix(helix) => {
            helix_panel::show(ui, model, row.selection, actions, feature, helix);
        }

        FeatureKind::Import(import) => {
            ui.horizontal(|ui| {
                let muted = appearance::tokens(ui).text_muted;

                widgets::icon_label(ui, icons::FILE, muted);
                ui.label(format!("Imported from “{}”", import.source));
            });

            let replace = widgets::small_button(
                ui,
                icons::command(Command::ReplaceImport),
                REPLACE_FROM_FILE,
            );

            if ui.add(replace).on_hover_text(REPLACE_HINT).clicked() {
                actions.push(Action::File(FileCommand::ReplaceImport(feature.id())));
            }

            if let Some(path) = &import.path {
                let reload = widgets::small_button(
                    ui,
                    icons::command(Command::ReloadImport),
                    RELOAD_FROM_FILE,
                );
                let hint = format!("{RELOAD_HINT} “{}”.", path.display());

                if ui.add(reload).on_hover_text(hint).clicked() {
                    actions.push(Action::File(FileCommand::ReloadImport(feature.id())));
                }
            }

            import_panel::placement(ui, model, actions, feature, import);
            body_display(ui, model, feature);
        }

        FeatureKind::Remove(remove) => removal::show(ui, model, actions, feature, remove),

        FeatureKind::Measurement(measurement) => {
            measurement_panel::show(ui, model, row.selection, actions, feature, measurement);
        }

        FeatureKind::ReferenceImage(image) => {
            image_panel::show(ui, model, row.selection, actions, feature, image);
        }
    }
}

fn kind_color(tokens: &appearance::Tokens, row: &Row<'_>) -> Color32 {
    if row.edited {
        return tokens.accent_text;
    }

    if !row.active() || row.feature.hidden {
        return tokens.text_muted;
    }
    match row.feature.kind {
        FeatureKind::Sketch(_) => tokens.accent_text,
        FeatureKind::Datum(_)
        | FeatureKind::Helix(_)
        | FeatureKind::Thread(_)
        | FeatureKind::Measurement(_)
        | FeatureKind::ReferenceImage(_) => tokens.text_muted,
        FeatureKind::Solid(_)
        | FeatureKind::Blend(_)
        | FeatureKind::Shell(_)
        | FeatureKind::OffsetFace(_)
        | FeatureKind::DeleteFace(_)
        | FeatureKind::Emboss(_)
        | FeatureKind::MoveFace(_)
        | FeatureKind::Draft(_)
        | FeatureKind::ReplaceFace(_)
        | FeatureKind::SplitFace(_)
        | FeatureKind::Primitive(_)
        | FeatureKind::Pipe(_)
        | FeatureKind::Loft(_)
        | FeatureKind::Coil(_)
        | FeatureKind::Rib(_)
        | FeatureKind::Combine(_)
        | FeatureKind::Move(_)
        | FeatureKind::Mate(_)
        | FeatureKind::Mirror(_)
        | FeatureKind::Split(_)
        | FeatureKind::Scale(_)
        | FeatureKind::Hole(_)
        | FeatureKind::Pattern(_)
        | FeatureKind::Import(_)
        | FeatureKind::Remove(_) => tokens.text,
    }
}

fn name_text(ui: &Ui, row: &Row<'_>, status: Option<&FeatureStatus>) -> RichText {
    let feature = row.feature;
    let muted = appearance::tokens(ui).text_muted;
    let text = RichText::new(&feature.name);

    if feature.suppressed {
        return text.color(muted).strikethrough();
    }

    if row.rolled_back || status.is_none() {
        return text.color(muted);
    }

    if feature.hidden {
        return text.color(muted);
    }
    text
}

fn visibility_button(ui: &mut Ui, row: &Row<'_>, actions: &mut Vec<Action>) {
    let feature = row.feature;
    let Ok(transaction) = visibility::toggle(feature) else {
        return;
    };
    let (glyph, hover) = if feature.hidden {
        (icons::HIDE, "Show")
    } else {
        (icons::SHOW, "Hide")
    };

    let response = widgets::named(
        widgets::icon_button(ui, glyph, hover),
        &format!("{hover} {}", feature.name),
    );

    if response.clicked() {
        actions.push(Action::Apply(transaction));
    }
}

fn status_icon(ui: &mut Ui, row: &Row<'_>, status: Option<&FeatureStatus>) {
    let tokens = appearance::tokens(ui);
    let waiting = (icons::PENDING, tokens.text_muted, "Waiting to be computed");

    let (glyph, color, hint) = if row.feature.suppressed {
        (icons::SUPPRESS, tokens.text_muted, SUPPRESSED_HINT)
    } else if row.rolled_back {
        (icons::ROLLED_BACK, tokens.text_muted, ROLLED_BACK_HINT)
    } else {
        match status.map(|status| &status.state) {
            Some(FeatureState::Failed(_)) => (icons::FAILED, tokens.error, "This feature failed"),
            Some(FeatureState::Waiting(missing)) => (
                icons::AWAITING_INPUT,
                Tone::Info.color(&tokens),
                missing.waiting_words(),
            ),
            Some(FeatureState::Outdated) => (
                icons::OUTDATED,
                tokens.warn,
                "Not recomputed, because the recompute was cancelled",
            ),
            Some(FeatureState::Suppressed | FeatureState::RolledBack) | None => waiting,

            Some(FeatureState::UpToDate)
                if status.is_some_and(|status| status.healing.is_some()) =>
            {
                (icons::WARNING, tokens.warn, HEALED_HINT)
            }

            Some(FeatureState::UpToDate) => return,
        }
    };

    widgets::described_icon(ui, glyph, color, hint);
}

fn more_menu(
    ui: &mut Ui,
    model: &Model,
    state: &mut PanelState,
    actions: &mut Vec<Action>,
    row: &Row<'_>,
) {
    let response = widgets::named(
        widgets::icon_button(ui, icons::MORE, MORE_HINT),
        &format!("More actions for {}", row.feature.name),
    );

    Popup::menu(&response).show(|ui| {
        widgets::fitted_menu(ui, |ui| context_menu(ui, model, state, actions, row));
    });
}

fn cancel_button(ui: &mut Ui, feature: &Feature, opened: Opened, actions: &mut Vec<Action>) {
    let title = editing::cancel_title(&feature.name, opened.added);

    if widgets::icon_button(ui, icons::CLOSE, &title).clicked() {
        actions.push(Action::Editing(EditingCommand::CancelSolid));
    }
}

fn edit_button(ui: &mut Ui, row: &Row<'_>, actions: &mut Vec<Action>) {
    let Some(command) = edit_command(row.feature, row.edited) else {
        return;
    };
    let glyph = if row.edited { icons::DONE } else { icons::EDIT };
    let title = edit_title(row.feature, row.edited);

    let response = widgets::icon_button(ui, glyph, &title);

    if response.clicked() {
        actions.push(Action::Editing(command));
    }
}

fn edit_command(feature: &Feature, edited: bool) -> Option<EditingCommand> {
    let id = feature.id();
    Some(match (&feature.kind, edited) {
        (FeatureKind::Sketch(_), true) => EditingCommand::Finish,
        (FeatureKind::Sketch(_), false) => EditingCommand::Enter(id),
        (
            FeatureKind::Solid(_)
            | FeatureKind::Blend(_)
            | FeatureKind::Shell(_)
            | FeatureKind::OffsetFace(_)
            | FeatureKind::DeleteFace(_)
            | FeatureKind::Emboss(_)
            | FeatureKind::MoveFace(_)
            | FeatureKind::Draft(_)
            | FeatureKind::ReplaceFace(_)
            | FeatureKind::SplitFace(_)
            | FeatureKind::Primitive(_)
            | FeatureKind::Pipe(_)
            | FeatureKind::Loft(_)
            | FeatureKind::Coil(_)
            | FeatureKind::Rib(_)
            | FeatureKind::Combine(_)
            | FeatureKind::Move(_)
            | FeatureKind::Mate(_)
            | FeatureKind::Mirror(_)
            | FeatureKind::Split(_)
            | FeatureKind::Scale(_)
            | FeatureKind::Hole(_)
            | FeatureKind::Pattern(_)
            | FeatureKind::Datum(_)
            | FeatureKind::Helix(_)
            | FeatureKind::Remove(_)
            | FeatureKind::Thread(_)
            | FeatureKind::Measurement(_)
            | FeatureKind::ReferenceImage(_),
            true,
        ) => EditingCommand::CloseSolid,
        (
            FeatureKind::Solid(_)
            | FeatureKind::Blend(_)
            | FeatureKind::Shell(_)
            | FeatureKind::OffsetFace(_)
            | FeatureKind::DeleteFace(_)
            | FeatureKind::Emboss(_)
            | FeatureKind::MoveFace(_)
            | FeatureKind::Draft(_)
            | FeatureKind::ReplaceFace(_)
            | FeatureKind::SplitFace(_)
            | FeatureKind::Primitive(_)
            | FeatureKind::Pipe(_)
            | FeatureKind::Loft(_)
            | FeatureKind::Coil(_)
            | FeatureKind::Rib(_)
            | FeatureKind::Combine(_)
            | FeatureKind::Move(_)
            | FeatureKind::Mate(_)
            | FeatureKind::Mirror(_)
            | FeatureKind::Split(_)
            | FeatureKind::Scale(_)
            | FeatureKind::Hole(_)
            | FeatureKind::Pattern(_)
            | FeatureKind::Datum(_)
            | FeatureKind::Helix(_)
            | FeatureKind::Remove(_)
            | FeatureKind::Thread(_)
            | FeatureKind::Measurement(_)
            | FeatureKind::ReferenceImage(_),
            false,
        ) => EditingCommand::OpenSolid(id),
        (FeatureKind::Import(_), _) => return None,
    })
}

pub fn edit_title(feature: &Feature, edited: bool) -> String {
    match (&feature.kind, edited) {
        (FeatureKind::Sketch(_), true) => FINISH_SKETCH_LABEL.to_owned(),
        (_, true) => Command::CloseFeature.title(),
        (_, false) => format!("Edit {}", feature.name),
    }
}

fn start_renaming(state: &mut PanelState, feature: &Feature) {
    state.renaming = Some(Renaming {
        feature: feature.id(),
        focus_pending: true,
    });
}

fn rename_field(
    ui: &mut Ui,
    document: &Document,
    feature: &Feature,
    renaming: Renaming,
) -> field::FieldResponse<Transaction> {
    let id = feature.id();
    let width = ui.available_width();
    field::commit_field(
        ui,
        Id::unique(("rename-feature", id)),
        &feature.name,
        width,
        renaming.focus_pending,
        |text| {
            field::checked::<field::CheckError>(
                document,
                Transaction::single(
                    format!("Rename {}", feature.name),
                    Edit::RenameFeature {
                        id,
                        name: text.to_owned(),
                    },
                ),
            )
        },
    )
}

fn finish_renaming(
    ui: &mut Ui,
    state: &mut PanelState,
    actions: &mut Vec<Action>,
    id: FeatureId,
    field: field::FieldResponse<Transaction>,
) {
    if let Some(error) = &field.error {
        tree_row::indented(ui, |ui| widgets::error_text(ui, error));
    }

    if let Some(transaction) = field.committed {
        actions.push(Action::Apply(transaction));
    }

    state.renaming = if field.response.lost_focus() && field.error.is_none() {
        None
    } else {
        Some(Renaming {
            feature: id,
            focus_pending: false,
        })
    };
}

pub fn menu_entry<T, E: Display>(
    ui: &mut Ui,
    glyph: &str,
    label: &str,
    outcome: &Result<T, E>,
) -> bool {
    menu_entry_with_keys(ui, glyph, label, None, outcome)
}

fn menu_entry_with_keys<T, E: Display>(
    ui: &mut Ui,
    glyph: &str,
    label: &str,
    keys: Option<String>,
    outcome: &Result<T, E>,
) -> bool {
    let response = ui
        .add_enabled_ui(outcome.is_ok(), |ui| {
            widgets::menu_item(ui, glyph, label, keys)
        })
        .inner;
    let response = match outcome {
        Err(reason) => response.on_disabled_hover_text(reason.to_string()),
        Ok(_) => response,
    };
    let clicked = response.clicked();

    if clicked {
        ui.close();
    }
    clicked
}

fn context_menu(
    ui: &mut Ui,
    model: &Model,
    state: &mut PanelState,
    actions: &mut Vec<Action>,
    row: &Row<'_>,
) {
    let document = model.document();
    let feature = row.feature;
    let keys = |command| row.keymap.hint(command).map(str::to_owned);

    if let Some(command) = edit_command(feature, row.edited) {
        let editable = if row.edited {
            Ok(command)
        } else {
            editable(document, feature).map(|()| command)
        };
        let glyph = if row.edited { icons::DONE } else { icons::EDIT };
        let shortcut = if row.edited {
            None
        } else {
            keys(Command::EditFeature)
        };

        if menu_entry_with_keys(
            ui,
            glyph,
            &edit_title(feature, row.edited),
            shortcut,
            &editable,
        ) && let Ok(command) = editable
        {
            actions.push(Action::Editing(command));
        }

        if let Some(opened) = row.opened {
            let title = editing::cancel_title(&feature.name, opened.added);

            if widgets::menu_item(ui, icons::CLOSE, &title, None).clicked() {
                actions.push(Action::Editing(EditingCommand::CancelSolid));
                ui.close();
            }
        }

        ui.separator();
    }

    if let Some(open) = row.taking_regions
        && feature.kind.sketch().is_some()
    {
        let taking = solid_tools::take_sketch_regions(model, open, feature.id());
        let title = format!("Take all regions of {} for {}", feature.name, open.name);

        if menu_entry_with_keys(
            ui,
            icons::command(Command::SelectAllRegions),
            &title,
            keys(Command::SelectAllRegions),
            &taking,
        ) && let Ok(transaction) = taking
        {
            actions.push(Action::Apply(transaction));
        }

        ui.separator();
    }

    if widgets::menu_item(ui, icons::RENAME, "Rename", keys(Command::RenameFeature)).clicked() {
        start_renaming(state, feature);
        ui.close();
    }

    let chosen = state.chosen();
    let targets = targets(document, &chosen, Some(feature));
    let ids: Vec<FeatureId> = targets.iter().map(|target| target.id()).collect();

    if visibility::toggle(feature).is_ok()
        && let Ok(toggle) = visibility::toggle_rows(document, &ids)
    {
        let (glyph, label) = if toggle.hiding {
            (icons::HIDE, "Hide")
        } else {
            (icons::SHOW, "Show")
        };

        if widgets::menu_item(ui, glyph, label, keys(Command::ToggleVisibility)).clicked() {
            actions.push(Action::Apply(toggle.transaction));
            ui.close();
        }
    }

    let (glyph, label) = suppress_title(&targets);
    let suppression = suppress_change(document, &targets);

    if menu_entry_with_keys(
        ui,
        glyph,
        label,
        keys(Command::SuppressFeature),
        &suppression,
    ) && let Ok(transaction) = suppression
    {
        actions.push(Action::Apply(transaction));
    }

    for direction in Direction::BOTH {
        let transaction = direction.transaction(document, feature);
        let command = match direction {
            Direction::Up => Command::MoveFeatureUp,
            Direction::Down => Command::MoveFeatureDown,
        };

        if menu_entry_with_keys(
            ui,
            direction.glyph(),
            direction.label(),
            keys(command),
            &transaction,
        ) && let Ok(transaction) = transaction
        {
            actions.push(Action::Apply(transaction));
        }
    }

    let grouping = feature_groups::grouping(document, &ids);

    if menu_entry_with_keys(
        ui,
        icons::command(Command::GroupFeatures),
        &Command::GroupFeatures.title(),
        keys(Command::GroupFeatures),
        &grouping,
    ) && let Ok(transaction) = grouping
    {
        actions.push(Action::Apply(transaction));
        feature_groups::start_renaming(state, feature.id());
    }

    if feature.group.is_some() {
        let ungrouping = feature_groups::ungrouping(document, feature.id());

        if menu_entry_with_keys(
            ui,
            icons::command(Command::Ungroup),
            feature_groups::UNGROUP_LABEL,
            keys(Command::Ungroup),
            &ungrouping,
        ) && let Ok(transaction) = ungrouping
        {
            actions.push(Action::Apply(transaction));
        }
    }

    if matches!(feature.kind, FeatureKind::Import(_))
        && widgets::menu_item(
            ui,
            icons::command(Command::ReplaceImport),
            &Command::ReplaceImport.title(),
            keys(Command::ReplaceImport),
        )
        .on_hover_text(REPLACE_HINT)
        .clicked()
    {
        actions.push(Action::File(FileCommand::ReplaceImport(feature.id())));
        ui.close();
    }

    if matches!(&feature.kind, FeatureKind::Import(import) if import.path.is_some())
        && widgets::menu_item(
            ui,
            icons::command(Command::ReloadImport),
            &Command::ReloadImport.title(),
            keys(Command::ReloadImport),
        )
        .on_hover_text(RELOAD_HINT_SHORT)
        .clicked()
    {
        actions.push(Action::File(FileCommand::ReloadImport(feature.id())));
        ui.close();
    }

    if widgets::menu_item(
        ui,
        icons::command(Command::CopyFeatures),
        &Command::CopyFeatures.title(),
        keys(Command::CopyFeatures),
    )
    .clicked()
    {
        if !chosen.contains(&feature.id()) {
            state.choose_only(feature.id());
        }

        state.requested.push(Command::CopyFeatures);
        ui.close();
    }

    let update = reference_update(model, &targets);

    if menu_entry_with_keys(
        ui,
        icons::command(Command::UpdateReferences),
        UPDATE_REFERENCES_LABEL,
        keys(Command::UpdateReferences),
        &update,
    ) && let Ok(transaction) = update
    {
        actions.push(Action::Apply(transaction));
    }

    ui.separator();
    relations(ui, document, state, feature);
    ui.separator();

    let here = roll_to_here(document, feature);
    let here_label = format!("{} here", roll_verb(document, feature));

    if menu_entry_with_keys(
        ui,
        icons::ROLL_TO_HERE,
        &here_label,
        keys(Command::RollToHere),
        &here,
    ) && let Ok(transaction) = here
    {
        actions.push(Action::Apply(transaction));
    }

    if document.rollback_bar() != RollbackBar::AtEnd {
        let end = roll_to_end(document);

        if menu_entry_with_keys(
            ui,
            icons::ROLL_TO_END,
            "Roll to end",
            keys(Command::RollToEnd),
            &end,
        ) && let Ok(transaction) = end
        {
            actions.push(Action::Apply(transaction));
        }
    }

    ui.separator();

    let delete = delete_request(document, &targets);
    let label = match delete {
        Ok(Deletion::Ask(_)) => "Delete…",
        Ok(Deletion::Now(_)) | Err(_) => "Delete",
    };

    if menu_entry_with_keys(
        ui,
        icons::DELETE,
        label,
        keys(Command::DeleteFeature),
        &delete,
    ) && let Ok(deletion) = delete
    {
        deletion.perform(state, actions);
    }
}

fn relations(ui: &mut Ui, document: &Document, state: &mut PanelState, feature: &Feature) {
    let links = feature_links::Links::of(document, feature);
    let features = |ids: &[FeatureId]| -> Vec<&Feature> {
        ids.iter().filter_map(|id| document.feature(*id)).collect()
    };

    let uses = features(&links.uses);
    let used_by = features(&links.used_by);
    let name = &feature.name;

    relation_menu(
        ui,
        state,
        (icons::USES, USES_LABEL),
        &uses,
        &format!("{name} uses no other feature"),
    );
    relation_menu(
        ui,
        state,
        (icons::USED_BY, USED_BY_LABEL),
        &used_by,
        &format!("No feature uses {name}"),
    );
}

fn relation_menu(
    ui: &mut Ui,
    state: &mut PanelState,
    (glyph, title): (&str, &str),
    related: &[&Feature],
    none: &str,
) {
    let muted = appearance::tokens(ui).text_muted;
    let submenu = ui
        .add_enabled_ui(!related.is_empty(), |ui| {
            ui.menu_button(
                (widgets::icon(glyph).color(muted), title.to_owned()),
                |ui| {
                    widgets::fitted_menu(ui, |ui| related_rows(ui, state, related));
                },
            )
        })
        .inner;
    let response = widgets::named(submenu.response, title);

    if related.is_empty() {
        response.on_disabled_hover_text(none);
    }
}

fn related_rows(ui: &mut Ui, state: &mut PanelState, related: &[&Feature]) {
    for feature in related.iter().take(MAX_LISTED_RELATIONS) {
        let id = feature.id();
        let response = widgets::menu_item(ui, icons::feature(&feature.kind), &feature.name, None)
            .on_hover_text(format!("Choose {} in the tree", feature.name));

        if response.clicked() {
            state.choose_only(id);
            state.reveal(id);
            state.request_focus(Focus::Feature(id));
            ui.close();
        }
    }

    let more = related.len().saturating_sub(MAX_LISTED_RELATIONS);

    if more > 0 {
        ui.label(widgets::muted(format!("and {more} more"), ui));
    }
}

fn group_commands(
    document: &Document,
    choice: &Chosen<'_>,
    detail: Option<String>,
    state: &mut PanelState,
    offers: &mut TreeOffers,
    commands: &mut CommandFrame<'_>,
    actions: &mut Vec<Action>,
) {
    let grouped: Vec<FeatureId> = choice.targets.iter().map(|feature| feature.id()).collect();

    if let Some(transaction) =
        offer_change(offers, commands, Command::GroupFeatures, detail, || {
            Ok(feature_groups::grouping(document, &grouped)?)
        })
    {
        actions.push(Action::Apply(transaction));

        if let Some(first) = grouped
            .iter()
            .copied()
            .min_by_key(|id| document.feature_index(*id))
        {
            feature_groups::start_renaming(state, first);
        }
    }

    let member = choice
        .current
        .ok_or(TreeError::NoFeatureChosen)
        .and_then(|feature| {
            feature
                .group
                .as_ref()
                .map(|_| feature)
                .ok_or(TreeError::Group(GroupError::NotInAGroup))
        });
    let group_detail = member
        .as_ref()
        .ok()
        .and_then(|feature| feature.group.clone());

    if let Some(transaction) = offer_change(
        offers,
        commands,
        Command::Ungroup,
        group_detail.clone(),
        || {
            member
                .clone()
                .and_then(|feature| Ok(feature_groups::ungrouping(document, feature.id())?))
        },
    ) {
        actions.push(Action::Apply(transaction));
    }

    if commands.invoke_detailed(Command::RenameGroup, group_detail, &member)
        && let Ok(feature) = member
    {
        feature_groups::start_renaming(state, feature.id());
    }
}

#[derive(Clone, Copy, Debug)]
enum Direction {
    Up,
    Down,
}

impl Direction {
    const BOTH: [Self; 2] = [Self::Up, Self::Down];

    fn label(self) -> &'static str {
        match self {
            Self::Up => "Move up",
            Self::Down => "Move down",
        }
    }

    fn glyph(self) -> &'static str {
        match self {
            Self::Up => icons::MOVE_UP,
            Self::Down => icons::MOVE_DOWN,
        }
    }

    fn command(self) -> Command {
        match self {
            Self::Up => Command::MoveFeatureUp,
            Self::Down => Command::MoveFeatureDown,
        }
    }

    fn transaction(self, document: &Document, feature: &Feature) -> Result<Transaction, TreeError> {
        let name = &feature.name;
        let row = TreeRow::Feature(feature.id());
        let mut rows = document.tree_rows();

        if document.rollback_bar() == RollbackBar::AtEnd {
            rows.pop();
        }

        let at = rows
            .iter()
            .position(|candidate| *candidate == row)
            .ok_or_else(|| TreeError::FeatureGone { name: name.clone() })?;
        let gap = match self {
            Self::Up => at
                .checked_sub(1)
                .ok_or_else(|| TreeError::AlreadyFirst { name: name.clone() })?,
            Self::Down => Some(at + 2)
                .filter(|gap| *gap <= rows.len())
                .ok_or_else(|| TreeError::AlreadyLast { name: name.clone() })?,
        };
        Ok(document.move_row(row, gap, format!("{} {name}", self.label()))?)
    }
}

pub fn editable(document: &Document, feature: &Feature) -> Result<(), TreeError> {
    let name = &feature.name;

    if feature.suppressed {
        return Err(TreeError::Suppressed { name: name.clone() });
    }

    if document.is_rolled_back(feature.id()) {
        return Err(TreeError::RolledBack { name: name.clone() });
    }
    Ok(())
}

fn targets<'a>(
    document: &'a Document,
    chosen: &[FeatureId],
    current: Option<&'a Feature>,
) -> Vec<&'a Feature> {
    match current {
        Some(feature) if !chosen.contains(&feature.id()) => vec![feature],
        _ if !chosen.is_empty() => document
            .features()
            .filter(|feature| chosen.contains(&feature.id()))
            .collect(),
        _ => current.into_iter().collect(),
    }
}

fn described(targets: &[&Feature]) -> String {
    match targets {
        [only] => only.name.clone(),
        _ => count(targets.len(), "feature", "features"),
    }
}

fn suppress_title(targets: &[&Feature]) -> (&'static str, &'static str) {
    if targets.iter().all(|feature| feature.suppressed) && !targets.is_empty() {
        (icons::UNSUPPRESS, "Unsuppress")
    } else {
        (icons::SUPPRESS, "Suppress")
    }
}

fn suppress_change(document: &Document, targets: &[&Feature]) -> Result<Transaction, TreeError> {
    if targets.is_empty() {
        return Err(TreeError::NoFeatureChosen);
    }

    let suppress = targets.iter().any(|feature| !feature.suppressed);
    let verb = if suppress { "Suppress" } else { "Unsuppress" };
    let ids: Vec<FeatureId> = targets.iter().map(|feature| feature.id()).collect();
    Ok(document.suppression(&ids, suppress, format!("{verb} {}", described(targets))))
}

fn reference_update(model: &Model, targets: &[&Feature]) -> Result<Transaction, TreeError> {
    if targets.is_empty() {
        return Err(TreeError::NoFeatureChosen);
    }

    let document = model.document();
    let updates: Vec<Transaction> = targets
        .iter()
        .filter_map(|feature| {
            let id = feature.id();
            match model.current_healing(id) {
                Some(healing) => healing.update(document),
                None => model.current_pieces(id)?.update(document),
            }
        })
        .collect();
    let awaiting = targets.iter().any(|feature| {
        let id = feature.id();
        model.current_healing(id).is_none()
            && model.current_pieces(id).is_none()
            && model.evaluation().feature(id).is_some_and(|status| {
                status.healing.is_some()
                    || matches!(&status.state, FeatureState::Failed(error) if error.pieces.is_some())
            })
    });
    match updates.as_slice() {
        [] if awaiting => Err(TreeError::HealingAwaitsRecompute),
        [] => Err(TreeError::NothingHealed),
        [only] => Ok(only.clone()),
        _ => Ok(Transaction::new(
            format!(
                "Update references of {}",
                count(updates.len(), "feature", "features")
            ),
            updates
                .iter()
                .flat_map(|update| update.edits().iter().cloned())
                .collect(),
        )),
    }
}

fn unsuppress(document: &Document, id: FeatureId) -> Transaction {
    document.suppression(
        &[id],
        false,
        format!("Unsuppress {}", feature_name(document, id)),
    )
}

fn roll_to_here(document: &Document, feature: &Feature) -> Result<Transaction, TreeError> {
    let name = &feature.name;
    let index = document
        .feature_index(feature.id())
        .ok_or_else(|| TreeError::FeatureGone { name: name.clone() })?;
    let bar = document.bar_before_index(index + 1);

    if bar == document.rollback_bar() {
        return Err(TreeError::BarBelow { name: name.clone() });
    }
    Ok(document.roll_to(bar, format!("{} {name}", roll_verb(document, feature))))
}

fn roll_verb(document: &Document, feature: &Feature) -> &'static str {
    if document.is_rolled_back(feature.id()) {
        "Roll forward to"
    } else {
        "Roll back to"
    }
}

fn roll_to_end(document: &Document) -> Result<Transaction, TreeError> {
    if document.rollback_bar() == RollbackBar::AtEnd {
        return Err(TreeError::BarAtEnd);
    }
    Ok(document.roll_to(RollbackBar::AtEnd, "Roll to end"))
}

fn step_bar(document: &Document, up: bool) -> Result<Transaction, TreeError> {
    let rows = document.tree_rows();
    let at = rows
        .iter()
        .position(|row| *row == TreeRow::Bar)
        .unwrap_or(rows.len());

    let gap = if up {
        at.checked_sub(1).ok_or(TreeError::BarAtTop)?
    } else {
        Some(at + 2)
            .filter(|gap| *gap <= rows.len())
            .ok_or(TreeError::BarAtEnd)?
    };
    let label = if up {
        Command::RollbackUp.title()
    } else {
        Command::RollbackDown.title()
    };
    Ok(document.move_row(TreeRow::Bar, gap, label)?)
}

#[derive(Clone, Debug)]
enum Deletion {
    Now(Transaction),
    Ask(Vec<FeatureId>),
}

fn deleting(transaction: Transaction) -> Action {
    let deleted = transaction
        .label()
        .strip_prefix(DELETE_LABEL)
        .unwrap_or(transaction.label());
    let told = Notice::info(format!("Deleted{deleted}."));
    Action::ApplyTold { transaction, told }
}

impl Deletion {
    fn perform(self, state: &mut PanelState, actions: &mut Vec<Action>) {
        match self {
            Self::Now(transaction) => {
                state.selected = None;
                actions.push(deleting(transaction));
            }

            Self::Ask(features) => state.deleting = Some(features),
        }
    }
}

fn delete_request(document: &Document, targets: &[&Feature]) -> Result<Deletion, TreeError> {
    if targets.is_empty() {
        return Err(TreeError::NoFeatureChosen);
    }

    let ids: Vec<FeatureId> = targets.iter().map(|feature| feature.id()).collect();

    if document.dependents_of(&ids).is_empty() {
        let label = format!("{DELETE_LABEL} {}", described(targets));

        return Ok(Deletion::Now(document.deletion(&ids, label)));
    }
    Ok(Deletion::Ask(ids))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DeleteChoice {
    WithDependents,
    KeepDependents,
    Cancel,
}

pub fn delete_dialog(
    ctx: &egui::Context,
    document: &Document,
    state: &mut PanelState,
    actions: &mut Vec<Action>,
) {
    let Some(doomed) = state.deleting.clone() else {
        return;
    };
    let targets: Vec<&Feature> = document
        .features()
        .filter(|feature| doomed.contains(&feature.id()))
        .collect();
    let ids: Vec<FeatureId> = targets.iter().map(|feature| feature.id()).collect();
    let dependents = document.dependents_of(&ids);

    if targets.is_empty() {
        state.deleting = None;
        return;
    }

    let subject = match targets.as_slice() {
        [only] => format!("“{}”", only.name),
        _ => count(targets.len(), "feature", "features"),
    };
    let title = format!("Delete {subject}?");
    let response = widgets::dialog(ctx, "delete-features", &title, DialogWidth::Medium, |ui| {
        let verb = if dependents.len() == 1 {
            "depends"
        } else {
            "depend"
        };

        ui.label(format!(
            "{} {verb} on {subject}:",
            count(dependents.len(), "feature", "features")
        ));
        widgets::DialogBody::default()
            .list(ui.ctx(), DEPENDENTS_HEIGHT)
            .show(ui, |ui| {
                dependent_rows(ui, document, &ids, &dependents);
            });
        ui.label(widgets::muted(
            format!(
                "{DELETE_WITH_DEPENDENTS} removes them as well. {KEEP_DEPENDENTS} leaves them in \
                 the tree, where they fail until you undo the deletion or delete them too."
            ),
            ui,
        ));
        delete_footer(ui)
    });
    let closed = response.should_close().then_some(DeleteChoice::Cancel);

    let Some(choice) = response.inner.or(closed) else {
        return;
    };

    state.deleting = None;

    let everything: Vec<FeatureId> = ids.iter().chain(&dependents).copied().collect();
    let transaction = match choice {
        DeleteChoice::WithDependents => {
            let whose = if targets.len() == 1 { "its" } else { "their" };
            document.deletion(
                &everything,
                format!(
                    "{DELETE_LABEL} {} and {whose} dependents",
                    described(&targets)
                ),
            )
        }

        DeleteChoice::KeepDependents => {
            document.deletion(&ids, format!("{DELETE_LABEL} {}", described(&targets)))
        }

        DeleteChoice::Cancel => return,
    };

    state.selected = None;
    actions.push(deleting(transaction));
}

fn delete_footer(ui: &mut Ui) -> Option<DeleteChoice> {
    widgets::footer_split(
        ui,
        |ui| {
            ui.add(widgets::danger_button(DELETE_WITH_DEPENDENTS))
                .clicked()
                .then_some(DeleteChoice::WithDependents)
        },
        |ui| {
            let cancel = ui.add(widgets::button(CANCEL_DELETE));
            let focused_here = ui
                .memory(|memory| memory.focused())
                .and_then(|focused| ui.ctx().read_response(focused))
                .is_some_and(|focused| focused.layer_id == ui.layer_id());

            if !focused_here {
                cancel.request_focus();
            }

            if cancel.has_focus() {
                widgets::paint_focus_ring(ui, cancel.rect);
            }

            if cancel.clicked() {
                return Some(DeleteChoice::Cancel);
            }
            ui.add(widgets::button(KEEP_DEPENDENTS))
                .clicked()
                .then_some(DeleteChoice::KeepDependents)
        },
    )
}

fn dependent_rows(ui: &mut Ui, document: &Document, ids: &[FeatureId], dependents: &[FeatureId]) {
    let muted = appearance::tokens(ui).text_muted;

    for (index, dependent) in dependents.iter().enumerate() {
        let Some(feature) = document.feature(*dependent) else {
            continue;
        };
        let upstream: Vec<&FeatureId> = ids.iter().chain(dependents.iter().take(index)).collect();

        let uses: Vec<String> = document
            .dependencies_of(&feature.kind)
            .into_iter()
            .filter(|used| upstream.contains(&used))
            .map(|used| feature_name(document, used))
            .collect();

        ui.horizontal_wrapped(|ui| {
            widgets::icon_label(ui, icons::feature(&feature.kind), muted);
            ui.label(&feature.name);
            ui.label(widgets::muted(format!("uses {}", in_words(&uses)), ui));
        });
    }
}

pub fn in_words(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [only] => only.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

pub fn current_feature<'a>(
    document: &'a Document,
    editing: &SketchEditing,
    state: &PanelState,
) -> Option<&'a Feature> {
    state
        .selected
        .and_then(|id| document.feature(id))
        .or_else(|| {
            editing
                .feature()
                .or(editing.solid())
                .and_then(|id| document.feature(id))
        })
}

type FeatureChange<'a> = &'a dyn Fn(&Feature) -> Result<Transaction, TreeError>;
type FeatureRoll = fn(&Document) -> Result<Transaction, TreeError>;

pub struct CommandContext<'a> {
    pub model: &'a Model,
    pub selection: &'a Selection,
    pub editing: &'a SketchEditing,
}

fn is_edited(editing: &SketchEditing, feature: &Feature) -> bool {
    let id = Some(feature.id());
    editing.feature() == id || editing.solid() == id
}

fn edit_change(
    document: &Document,
    editing: &SketchEditing,
    feature: &Feature,
) -> Result<EditingCommand, TreeError> {
    let name = &feature.name;

    if is_edited(editing, feature) {
        return Err(TreeError::AlreadyEdited { name: name.clone() });
    }

    editable(document, feature)?;
    edit_command(feature, false).ok_or_else(|| TreeError::ImportedBody { name: name.clone() })
}

fn sketch_of(feature: &Feature) -> Option<FeatureId> {
    if feature.kind.sketch().is_some() {
        return Some(feature.id());
    }

    if let Some(solid) = feature.kind.solid() {
        return Some(solid.sketch());
    }
    feature.kind.hole().map(|hole| hole.sketch)
}

fn sketch_change(
    document: &Document,
    editing: &SketchEditing,
    feature: &Feature,
) -> Result<EditingCommand, TreeError> {
    let name = &feature.name;
    let sketch =
        sketch_of(feature).ok_or_else(|| TreeError::NotFromASketch { name: name.clone() })?;

    let owner = document
        .feature(sketch)
        .ok_or_else(|| TreeError::SketchGone { name: name.clone() })?;

    if editing.feature() == Some(sketch) {
        return Err(TreeError::AlreadyEdited {
            name: owner.name.clone(),
        });
    }

    editable(document, owner)?;
    Ok(EditingCommand::Enter(sketch))
}

fn not_of_kind(feature: &Feature, kind: &'static str) -> TreeError {
    TreeError::NotOfKind {
        name: feature.name.clone(),
        kind,
    }
}

fn detach_change(model: &Model, feature: &Feature) -> Result<Transaction, TreeError> {
    let name = &feature.name;

    let FeatureKind::Sketch(sketch) = &feature.kind else {
        return Err(not_of_kind(feature, "a sketch"));
    };

    if !sketch.can_detach(model.document()) {
        return Err(TreeError::NotAttached { name: name.clone() });
    }
    sketch_placement::detach(model, feature.id())
        .ok_or_else(|| TreeError::NoPosition { name: name.clone() })
}

fn place_change(
    model: &Model,
    selection: &Selection,
    feature: &Feature,
) -> Result<Transaction, TreeError> {
    if feature.kind.sketch().is_none() {
        return Err(not_of_kind(feature, "a sketch"));
    }
    sketch_placement::place_on_selection(model, selection, feature.id())
        .map_err(TreeError::Placement)
}

fn axis_change(
    model: &Model,
    selection: &Selection,
    feature: &Feature,
) -> Result<Transaction, TreeError> {
    match feature.kind.solid() {
        Some(SolidFeature::Revolve(revolve)) => {
            solid_panel::selected_axis_change(model, selection, feature.id(), revolve)
                .map_err(TreeError::Solid)
        }

        Some(SolidFeature::Extrude(_) | SolidFeature::Sweep(_)) | None => {
            Err(not_of_kind(feature, "a revolve"))
        }
    }
}

fn up_to_change(
    model: &Model,
    selection: &Selection,
    feature: &Feature,
) -> Result<Transaction, TreeError> {
    match feature.kind.solid() {
        Some(SolidFeature::Extrude(extrude)) => {
            solid_panel::up_to_selected_change(model, selection, feature.id(), extrude)
                .map_err(TreeError::Solid)
        }

        Some(SolidFeature::Revolve(_) | SolidFeature::Sweep(_)) | None => {
            Err(not_of_kind(feature, "an extrusion"))
        }
    }
}

fn start_at_change(
    model: &Model,
    selection: &Selection,
    feature: &Feature,
) -> Result<Transaction, TreeError> {
    match feature.kind.solid() {
        Some(solid) => solid_panel::start_change(model, selection, feature.id(), solid)
            .map_err(TreeError::Solid),
        None => Err(not_of_kind(feature, "an extrusion or a revolve")),
    }
}

fn mirror_change(
    model: &Model,
    selection: &Selection,
    feature: &Feature,
) -> Result<Transaction, TreeError> {
    match feature.kind.mirror() {
        Some(mirror) => mirror_tools::plane_change(model, selection, feature.id(), mirror)
            .map_err(TreeError::Mirror),
        None => Err(not_of_kind(feature, "a mirror")),
    }
}

fn mirror_faces_change(
    model: &Model,
    selection: &Selection,
    feature: &Feature,
) -> Result<Transaction, TreeError> {
    match feature.kind.mirror() {
        Some(mirror) => mirror_tools::faces_change(model, selection, feature.id(), mirror)
            .map_err(TreeError::Mirror),
        None => Err(not_of_kind(feature, "a mirror")),
    }
}

fn split_change(
    model: &Model,
    selection: &Selection,
    feature: &Feature,
) -> Result<Transaction, TreeError> {
    match (&feature.kind, feature.kind.split()) {
        (_, Some(split)) => split_tools::along_change(model, selection, feature.id(), split)
            .map_err(TreeError::Split),

        (FeatureKind::SplitFace(split), None) => {
            split_face_tools::along_change(model, selection, feature.id(), split)
                .map_err(TreeError::SplitFace)
        }

        (_, None) => Err(not_of_kind(feature, "a split")),
    }
}

fn move_change(
    model: &Model,
    selection: &Selection,
    feature: &Feature,
) -> Result<Transaction, TreeError> {
    match &feature.kind {
        FeatureKind::Move(movement) => {
            move_tools::axis_change(model, selection, feature.id(), movement)
                .map_err(TreeError::Move)
        }

        _ => Err(not_of_kind(feature, "a move")),
    }
}

fn datum_change(
    feature: &Feature,
    change: impl FnOnce(&Datum) -> Result<Transaction, datum_panel::DatumError>,
) -> Result<Transaction, TreeError> {
    feature
        .kind
        .datum()
        .ok_or_else(|| not_of_kind(feature, "a datum plane or axis"))
        .and_then(|datum| change(datum).map_err(TreeError::Datum))
}

fn pattern_change(
    model: &Model,
    selection: &Selection,
    feature: &Feature,
    reference: Reference,
) -> Result<Transaction, TreeError> {
    let pattern = feature
        .kind
        .pattern()
        .ok_or_else(|| not_of_kind(feature, "a pattern"))?;
    pattern_tools::selected_change(model, selection, feature.id(), pattern, reference)
        .map_err(TreeError::Pattern)
}

#[derive(Clone, Debug, PartialEq)]
struct OfferBasis {
    revision: u64,
    evaluation: u64,
    draft: u64,
    units: Units,
    principal_view: PrincipalView,
    selection: u64,
    current: Option<FeatureId>,
    open: Option<FeatureId>,
    to_edit: Option<FeatureId>,
    rows: Vec<FeatureId>,
    edited: Option<FeatureId>,
    opened: Option<FeatureId>,
    tool_active: bool,
}

impl OfferBasis {
    fn of(context: &CommandContext<'_>, chosen: &Chosen<'_>) -> Self {
        let CommandContext {
            model,
            selection,
            editing,
        } = *context;
        Self {
            revision: model.revision(),
            evaluation: model.evaluation_generation(),
            draft: model.draft_generation(),
            units: model.units(),
            principal_view: model.principal_view(),
            selection: selection.generation(),
            current: chosen.current.map(Feature::id),
            open: chosen.open.map(Feature::id),
            to_edit: chosen.to_edit.map(Feature::id),
            rows: chosen.rows.to_vec(),
            edited: editing.feature(),
            opened: editing.solid(),
            tool_active: editing.active().is_some(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct TreeOffers {
    basis: Option<OfferBasis>,
    changes: BTreeMap<Command, Result<Transaction, TreeError>>,
    deletions: BTreeMap<Command, Result<Deletion, TreeError>>,
    #[cfg(test)]
    builds: usize,
}

impl TreeOffers {
    fn follow(&mut self, basis: OfferBasis) {
        if self.basis.as_ref() != Some(&basis) {
            self.changes.clear();
            self.deletions.clear();
            self.basis = Some(basis);
        }
    }

    fn change(
        &mut self,
        command: Command,
        build: impl FnOnce() -> Result<Transaction, TreeError>,
    ) -> &Result<Transaction, TreeError> {
        self.changes.entry(command).or_insert_with(|| {
            #[cfg(test)]
            {
                self.builds += 1;
            }
            build()
        })
    }

    fn deletion(
        &mut self,
        command: Command,
        build: impl FnOnce() -> Result<Deletion, TreeError>,
    ) -> &Result<Deletion, TreeError> {
        self.deletions.entry(command).or_insert_with(build)
    }

    #[cfg(test)]
    pub fn builds(&self) -> usize {
        self.builds
    }
}

fn offer_change(
    offers: &mut TreeOffers,
    commands: &mut CommandFrame<'_>,
    command: Command,
    detail: Option<String>,
    build: impl FnOnce() -> Result<Transaction, TreeError>,
) -> Option<Transaction> {
    let offered = offers.change(command, build);
    if commands.invoke_detailed(command, detail, offered) {
        offered.as_ref().ok().cloned()
    } else {
        None
    }
}

fn offer_change_on(
    offers: &mut TreeOffers,
    commands: &mut CommandFrame<'_>,
    command: Command,
    feature: Option<&Feature>,
    change: impl FnOnce(&Feature) -> Result<Transaction, TreeError>,
) -> Option<Transaction> {
    let detail = feature.map(|feature| feature.name.clone());
    offer_change(offers, commands, command, detail, || {
        feature.map_or_else(|| Err(TreeError::NoFeatureChosen), change)
    })
}

fn invoke_on<T>(
    commands: &mut CommandFrame<'_>,
    command: Command,
    current: Option<&Feature>,
    change: impl FnOnce(&Feature) -> Result<T, TreeError>,
) -> Option<T> {
    let result = current.map_or_else(|| Err(TreeError::NoFeatureChosen), change);
    let detail = current.map(|feature| feature.name.clone());
    if commands.invoke_detailed(command, detail, &result) {
        result.ok()
    } else {
        None
    }
}

struct Chosen<'a> {
    current: Option<&'a Feature>,
    open: Option<&'a Feature>,
    to_edit: Option<&'a Feature>,
    rows: &'a [FeatureId],
    targets: &'a [&'a Feature],
}

fn selected_feature<'a>(model: &'a Model, selection: &Selection) -> Option<&'a Feature> {
    let mut picked = selection.iter();

    let only = picked.next()?;

    if picked.next().is_some() {
        return None;
    }
    model.document().feature(viewport::feature_of(only, model)?)
}

fn feature_commands(
    context: &CommandContext<'_>,
    chosen: &Chosen<'_>,
    offers: &mut TreeOffers,
    commands: &mut CommandFrame<'_>,
    actions: &mut Vec<Action>,
) {
    let CommandContext {
        model,
        selection,
        editing,
    } = *context;
    let current = chosen.current;

    if let Some(command) = invoke_on(commands, Command::EditFeature, chosen.to_edit, |feature| {
        edit_change(model.document(), editing, feature)
    }) {
        actions.push(Action::Editing(command));
    }

    if let Some(command) = invoke_on(commands, Command::EditSketch, chosen.to_edit, |feature| {
        sketch_change(model.document(), editing, feature)
    }) {
        actions.push(Action::Editing(command));
    }

    let open = editing.solid().ok_or(NOTHING_OPEN);

    if commands.invoke(Command::CloseFeature, &open) {
        actions.push(Action::Editing(EditingCommand::CloseSolid));
    }

    let cancelling = editing.cancelling(model);
    let open_name = editing
        .solid()
        .and_then(|id| model.document().feature(id))
        .map(|feature| feature.name.clone());

    if commands.invoke_detailed(Command::CancelFeature, open_name, &cancelling) {
        actions.push(Action::Editing(EditingCommand::CancelSolid));
    }

    let document = model.document();
    let detail = (!chosen.targets.is_empty()).then(|| described(chosen.targets));

    if let Some(transaction) =
        offer_change(offers, commands, Command::ToggleVisibility, detail, || {
            let toggled: Vec<FeatureId> = chosen.targets.iter().map(|target| target.id()).collect();
            if toggled.is_empty() {
                Err(TreeError::NoFeatureChosen)
            } else {
                Ok(visibility::toggle_rows(document, &toggled)?.transaction)
            }
        })
    {
        actions.push(Action::Apply(transaction));
    }

    if let Some(transaction) = offer_change(offers, commands, Command::HideSelection, None, || {
        Ok(visibility::hide_selection(
            document,
            selection,
            chosen.rows,
            editing.feature(),
        )?)
    }) {
        actions.push(Action::Apply(transaction));
    }

    if let Some(transaction) = offer_change(offers, commands, Command::HideOthers, None, || {
        Ok(visibility::hide_others(
            document,
            model.evaluation(),
            model.principal_view(),
            selection,
            chosen.rows,
            editing.feature(),
        )?)
    }) {
        actions.push(Action::Apply(transaction));
    }

    if let Some(transaction) = offer_change(offers, commands, Command::ShowAll, None, || {
        Ok(visibility::show_all(document)?)
    }) {
        actions.push(Action::Apply(transaction));
    }

    if commands.invoke(Command::TogglePrincipal, &Ok::<_, TreeError>(())) {
        actions.push(Action::Apply(visibility::toggle_principal_group(
            document,
            model.principal_view(),
        )));
    }

    if let Some(transaction) = offer_change(
        offers,
        commands,
        Command::PrincipalOnlyWhenNeeded,
        None,
        || Ok(visibility::principal_only_when_needed(document)?),
    ) {
        actions.push(Action::Apply(transaction));
    }

    for (command, kind) in [
        Command::ToggleSketches,
        Command::ToggleDatums,
        Command::ToggleBodies,
    ]
    .into_iter()
    .zip(visibility::Kind::ALL)
    {
        if let Some(transaction) = offer_change(offers, commands, command, None, || {
            Ok(visibility::toggle_kind(document, kind, editing.feature())?)
        }) {
            actions.push(Action::Apply(transaction));
        }
    }

    if let Some(transaction) = offer_change_on(
        offers,
        commands,
        Command::DetachSketch,
        current,
        |feature| detach_change(model, feature),
    ) {
        actions.push(Action::Apply(transaction));
    }

    let target = chosen.open.or(current);
    let changes: [(Command, FeatureChange<'_>); 25] = [
        (Command::PlaceSketch, &|feature| {
            place_change(model, selection, feature)
        }),
        (Command::UseSelectedAxis, &|feature| {
            axis_change(model, selection, feature)
        }),
        (Command::ExtrudeUpToSelected, &|feature| {
            up_to_change(model, selection, feature)
        }),
        (Command::ClearChosenRegions, &|feature| {
            solid_tools::clear_regions(model, feature).map_err(TreeError::Regions)
        }),
        (Command::SelectAllRegions, &|feature| {
            solid_tools::select_all_regions(model, feature).map_err(TreeError::Regions)
        }),
        (Command::StartAtSelected, &|feature| {
            start_at_change(model, selection, feature)
        }),
        (Command::MirrorAcrossSelected, &|feature| {
            mirror_change(model, selection, feature)
        }),
        (Command::MirrorSelectedFaces, &|feature| {
            mirror_faces_change(model, selection, feature)
        }),
        (Command::SplitAlongSelected, &|feature| {
            split_change(model, selection, feature)
        }),
        (Command::DatumUseSelected, &|feature| {
            datum_change(feature, |datum| {
                datum_panel::base_change(model, selection, feature.id(), datum)
            })
        }),
        (Command::DatumTurnAboutSelected, &|feature| {
            datum_change(feature, |datum| {
                datum_panel::rotation_change(model, selection, feature.id(), datum)
            })
        }),
        (Command::PatternUseSelected, &|feature| {
            pattern_change(model, selection, feature, Reference::First)
        }),
        (Command::PatternSecondUseSelected, &|feature| {
            pattern_change(model, selection, feature, Reference::Second)
        }),
        (Command::MoveTurnAboutSelected, &|feature| {
            move_change(model, selection, feature)
        }),
        (Command::ChamferEqual, &|feature| {
            blend_tools::form_change(document, feature, FormChoice::Equal).map_err(TreeError::Blend)
        }),
        (Command::ChamferTwoDistances, &|feature| {
            blend_tools::form_change(document, feature, FormChoice::TwoDistances)
                .map_err(TreeError::Blend)
        }),
        (Command::ChamferDistanceAngle, &|feature| {
            blend_tools::form_change(document, feature, FormChoice::DistanceAngle)
                .map_err(TreeError::Blend)
        }),
        (Command::FilletByRadius, &|feature| {
            blend_tools::sizing_change(document, feature, FilletSizing::Radius)
                .map_err(TreeError::Blend)
        }),
        (Command::FilletByChord, &|feature| {
            blend_tools::sizing_change(document, feature, FilletSizing::ChordLength)
                .map_err(TreeError::Blend)
        }),
        (Command::FlipChamfer, &|feature| {
            blend_tools::flip_change(document, feature).map_err(TreeError::Blend)
        }),
        (Command::AddConvexEdges, &|feature| {
            blend_tools::add_rule(model, feature, &[EdgeRule::Convex]).map_err(TreeError::Blend)
        }),
        (Command::AddConcaveEdges, &|feature| {
            blend_tools::add_rule(model, feature, &[EdgeRule::Concave]).map_err(TreeError::Blend)
        }),
        (Command::AddEdgesOfSelectedFeature, &|feature| {
            blend_tools::made_by_selected(model, selection, feature).map_err(TreeError::Blend)
        }),
        (Command::WrapSplitCurves, &|feature| {
            split_face_tools::wrap_command(model, feature).map_err(TreeError::SplitFace)
        }),
        (Command::ReverseDirection, &|feature| {
            Ok(reversing::reverse_change(document, feature)?)
        }),
    ];

    for (command, change) in changes {
        if let Some(transaction) = offer_change_on(offers, commands, command, target, change) {
            actions.push(Action::Apply(transaction));
        }
    }
}

pub fn commands(
    context: &CommandContext<'_>,
    state: &mut PanelState,
    commands: &mut CommandFrame<'_>,
    actions: &mut Vec<Action>,
) {
    let CommandContext {
        model,
        editing,
        selection,
    } = *context;
    let document = model.document();

    let current = current_feature(document, editing, state);
    let open = editing
        .solid()
        .or(editing.feature())
        .and_then(|id| document.feature(id));
    let rows = state.chosen();

    let targets = targets(document, &rows, current);
    let to_edit = state
        .selected
        .and_then(|id| document.feature(id))
        .or_else(|| selected_feature(model, selection))
        .or(open);

    let choice = Chosen {
        current,
        open,
        to_edit,
        rows: &rows,
        targets: &targets,
    };
    let mut offers = std::mem::take(&mut state.tree_offers);

    offers.follow(OfferBasis::of(context, &choice));
    feature_commands(context, &choice, &mut offers, commands, actions);

    let filterable = document
        .features()
        .next()
        .map(|_| ())
        .ok_or(NOTHING_TO_FILTER);

    if commands.invoke(Command::FilterFeatures, &filterable) {
        state.request_focus(Focus::TreeFilter);
    }

    let chosen = current.ok_or(TreeError::NoFeatureChosen);

    if commands.invoke(Command::RenameFeature, &chosen)
        && let Some(feature) = current
    {
        state.choose_only(feature.id());
        start_renaming(state, feature);
    }

    for direction in Direction::BOTH {
        if let Some(transaction) =
            offer_change(&mut offers, commands, direction.command(), None, || {
                current.map_or_else(
                    || Err(TreeError::NoFeatureChosen),
                    |feature| direction.transaction(document, feature),
                )
            })
        {
            actions.push(Action::Apply(transaction));
        }
    }

    let detail = (!targets.is_empty()).then(|| described(&targets));

    if let Some(transaction) = offer_change(
        &mut offers,
        commands,
        Command::SuppressFeature,
        detail.clone(),
        || suppress_change(document, &targets),
    ) {
        actions.push(Action::Apply(transaction));
    }

    group_commands(
        document,
        &choice,
        detail.clone(),
        state,
        &mut offers,
        commands,
        actions,
    );

    let exportable = drawing_export::exportable_sketches(model, &targets);

    if commands.invoke_detailed(
        Command::ExportSketch,
        exportable
            .as_ref()
            .ok()
            .map(|sketches| drawing_export::sketches_name(model, sketches)),
        &exportable,
    ) && let Ok(sketches) = exportable
    {
        let faces = drawing_export::exportable_faces(model, selection).unwrap_or_default();

        actions.push(Action::File(FileCommand::ExportDrawing(
            DrawingSource::with_faces(sketches, faces),
        )));
    }

    let replaceable = current
        .filter(|feature| matches!(feature.kind, FeatureKind::Import(_)))
        .ok_or(NOT_AN_IMPORT);

    if commands.invoke_detailed(
        Command::ReplaceImport,
        replaceable.ok().map(|feature| feature.name.clone()),
        &replaceable,
    ) && let Ok(feature) = replaceable
    {
        actions.push(Action::File(FileCommand::ReplaceImport(feature.id())));
    }

    let reloadable = replaceable.and_then(|feature| match &feature.kind {
        FeatureKind::Import(import) if import.path.is_some() => Ok(feature),
        _ => Err(NO_KEPT_FILE),
    });

    if commands.invoke_detailed(
        Command::ReloadImport,
        reloadable.ok().map(|feature| feature.name.clone()),
        &reloadable,
    ) && let Ok(feature) = reloadable
    {
        actions.push(Action::File(FileCommand::ReloadImport(feature.id())));
    }

    if let Some(transaction) = offer_change_on(
        &mut offers,
        commands,
        Command::RollToHere,
        current,
        |feature| roll_to_here(document, feature),
    ) {
        actions.push(Action::Apply(transaction));
    }

    let rolls: [(Command, FeatureRoll); 3] = [
        (Command::RollToEnd, roll_to_end),
        (Command::RollbackUp, |document| step_bar(document, true)),
        (Command::RollbackDown, |document| step_bar(document, false)),
    ];

    for (command, roll) in rolls {
        if let Some(transaction) =
            offer_change(&mut offers, commands, command, None, || roll(document))
        {
            actions.push(Action::Apply(transaction));
        }
    }

    if let Some(transaction) = offer_change(
        &mut offers,
        commands,
        Command::UpdateReferences,
        detail.clone(),
        || reference_update(model, &targets),
    ) {
        actions.push(Action::Apply(transaction));
    }

    feature_clipboard::commands(
        model,
        editing,
        &targets,
        detail.clone(),
        state,
        commands,
        actions,
    );

    let delete = offers.deletion(Command::DeleteFeature, || {
        delete_request(document, &targets)
    });

    if commands.invoke_detailed(Command::DeleteFeature, detail, delete)
        && let Ok(deletion) = delete
    {
        deletion.clone().perform(state, actions);
    }

    if editing.active().is_none() {
        let selected = offers.deletion(Command::DeleteSelection, || {
            if rows.is_empty() {
                Err(TreeError::NothingSelected)
            } else {
                let features: Vec<&Feature> = document
                    .features()
                    .filter(|feature| rows.contains(&feature.id()))
                    .collect();
                delete_request(document, &features)
            }
        });

        if commands.invoke(Command::DeleteSelection, selected)
            && let Ok(deletion) = selected
        {
            deletion.clone().perform(state, actions);
        }
    }

    state.tree_offers = offers;
}

fn leave_out_button(
    ui: &mut Ui,
    model: &Model,
    actions: &mut Vec<Action>,
    row: &Row<'_>,
    error: &FeatureError,
) {
    if !row.active() {
        return;
    }

    let Some(listed) = error
        .pick
        .as_deref()
        .and_then(|pick| leaving_out::listed(model, row.feature, pick))
    else {
        return;
    };

    let button = widgets::small_button(ui, icons::REMOVE, listed.label);

    if ui.add(button).clicked()
        && let Some(action) = leaving_out::leave_out(model, row.feature, listed.target)
    {
        actions.push(action);
    }
}

fn pieces_button(ui: &mut Ui, model: &Model, actions: &mut Vec<Action>, feature: FeatureId) {
    let Some(pieces) = model.current_pieces(feature) else {
        return;
    };
    let Some(update) = pieces.update(model.document()) else {
        return;
    };

    let button = widgets::small_button(
        ui,
        icons::command(Command::UpdateReferences),
        &pieces.action(),
    );

    if ui.add(button).clicked() {
        actions.push(Action::Apply(update));
    }
}

fn failure(
    ui: &mut Ui,
    model: &Model,
    state: &mut PanelState,
    actions: &mut Vec<Action>,
    row: &Row<'_>,
    error: &FeatureError,
) {
    let document = model.document();

    widgets::callout(ui, Tone::Error, |ui| {
        ui.label(error.reason());
        ui.label(widgets::muted(error.remedy(), ui));
        leave_out_button(ui, model, actions, row, error);
        pieces_button(ui, model, actions, row.feature.id());

        if matches!(row.feature.kind, FeatureKind::Sketch(_))
            && let Some(remedies) =
                ConstraintRemedies::of(row.feature.id(), error.constraints.clone())
        {
            constraint_remedies::button(ui, model, &remedies, row.edited, actions);
        }

        if let Some(place) = error.place {
            let button = widgets::small_button(ui, icons::SHOW_PLACE, SHOW_PLACE_LABEL);

            if ui.add(button).clicked() {
                state.shown_place = Some(place);
            }
        }

        let Some(target) = error.fix else {
            return;
        };

        if let FixTarget::Unsuppress(id) = target {
            let label = format!("Unsuppress {}", feature_name(document, id));
            let button = widgets::small_button(ui, icons::UNSUPPRESS, &label);

            if ui.add(button).clicked() {
                actions.push(Action::Apply(unsuppress(document, id)));
            }

            return;
        }

        if matches!(target, FixTarget::Feature(id) if id == row.feature.id()) {
            edit_itself(ui, document, actions, row);
            return;
        }

        let (glyph, label) = match target {
            FixTarget::Dimension { .. } => (icons::EDIT, "Edit the dimension".to_owned()),
            _ => (icons::GO_TO, fix_label(document, target)),
        };

        let button = widgets::small_button(ui, glyph, &label);

        if ui.add(button).clicked() {
            state.request_focus(target.into());
        }
    });
}

fn waiting(
    ui: &mut Ui,
    document: &Document,
    actions: &mut Vec<Action>,
    row: &Row<'_>,
    missing: MissingInput,
) {
    widgets::callout(ui, Tone::Info, |ui| {
        ui.label(widgets::strong(missing.waiting_words()));
        ui.label(missing.prompt(document));

        if row.edited || !row.active() {
            return;
        }

        let id = row.feature.id();
        let start = match missing {
            MissingInput::Axis => EditingCommand::Pick(Picking::new(id, Slot::PatternDirection)),

            MissingInput::Path if matches!(row.feature.kind, FeatureKind::Pattern(_)) => {
                EditingCommand::Pick(Picking::new(id, Slot::PatternEdges))
            }

            MissingInput::Path => EditingCommand::Pick(Picking::new(id, Slot::SweepPath)),
            MissingInput::Profiles => EditingCommand::Pick(Picking::new(id, Slot::LoftProfiles)),

            MissingInput::TargetPlane { .. } => {
                EditingCommand::Pick(Picking::new(id, Slot::ReplaceTarget))
            }

            MissingInput::SplitAlong { .. } => {
                EditingCommand::Pick(Picking::new(id, Slot::SplitPlane))
            }

            MissingInput::SketchToEmboss { .. } => {
                EditingCommand::Pick(Picking::new(id, Slot::EmbossSketch))
            }

            MissingInput::Regions { .. }
            | MissingInput::RegionsToEmboss { .. }
            | MissingInput::Edges { .. }
            | MissingInput::FacesToMove { .. }
            | MissingInput::FacesToDraft { .. }
            | MissingInput::FacesToReplace { .. }
            | MissingInput::FacesToDelete { .. }
            | MissingInput::FacesToEmboss { .. }
            | MissingInput::FacesToSplit { .. } => EditingCommand::OpenSolid(id),
        };
        let button =
            widgets::small_button(ui, icons::CHOOSE_IN_VIEW, feature_fields::CHOOSE_IN_VIEW);
        let clicked = widgets::named(
            ui.add(button),
            &format!(
                "{} for {}",
                feature_fields::CHOOSE_IN_VIEW,
                row.feature.name
            ),
        )
        .clicked();

        if clicked {
            actions.push(match editable(document, row.feature) {
                Ok(()) => Action::Editing(start),
                Err(reason) => Action::Inform(Notice::warning(reason.to_string())),
            });
        }
    });
}

fn edit_itself(ui: &mut Ui, document: &Document, actions: &mut Vec<Action>, row: &Row<'_>) {
    if row.edited {
        return;
    }

    let Some(command) = edit_command(row.feature, false) else {
        return;
    };
    let button = widgets::small_button(ui, icons::EDIT, &edit_title(row.feature, false));

    if ui.add(button).clicked() {
        actions.push(match editable(document, row.feature) {
            Ok(()) => Action::Editing(command),
            Err(reason) => Action::Inform(Notice::warning(reason.to_string())),
        });
    }
}

fn fix_label(document: &Document, target: FixTarget) -> String {
    match target {
        FixTarget::Parameter(id) => {
            format!(
                "Go to {}",
                document.parameter_name(id).unwrap_or("the parameter")
            )
        }

        FixTarget::Dimension { .. } => "Edit the dimension".to_owned(),

        FixTarget::Feature(id) | FixTarget::Unsuppress(id) => {
            format!("Go to {}", feature_name(document, id))
        }

        FixTarget::Constraint {
            feature,
            constraint,
        } => match document
            .feature(feature)
            .and_then(|owner| owner.kind.sketch())
        {
            Some(sketch) => format!("Go to {}", sketch.describe_constraint(constraint)),
            None => "Go to the constraint".to_owned(),
        },
    }
}

fn body_display(ui: &mut Ui, model: &Model, feature: &Feature) {
    let Some(body) = feature.body() else {
        return;
    };
    let failed = model
        .evaluation()
        .body_result(body)
        .and_then(|result| result.solid())
        .is_some_and(SolidResult::mesh_failed);

    if failed {
        widgets::callout(ui, Tone::Warning, |ui| {
            ui.label(
                "The body could not be drawn. Its shape is kept and later features still use it.",
            );
        });
    }
}

fn placement(
    ui: &mut Ui,
    model: &Model,
    selection: &Selection,
    actions: &mut Vec<Action>,
    feature: &Feature,
    sketch: &SketchFeature,
) {
    let follows = match &sketch.attachment {
        Some(attachment) => Some((
            format!(
                "Lies on {}",
                sketch_placement::describe(model.document(), attachment)
            ),
            DETACH_FROM_PLACE_HINT,
        )),

        None if sketch_placement::follows_what_was_deleted(model.document(), sketch) => {
            Some((FOLLOWS_DELETED.to_owned(), DETACH_FROM_DELETED_HINT))
        }

        None => None,
    };

    if let Some((words, hint)) = follows {
        ui.horizontal_wrapped(|ui| {
            let muted = appearance::tokens(ui).text_muted;

            widgets::icon_label(ui, icons::ATTACHED, muted);
            ui.label(words);

            if let Some(transaction) = sketch_placement::detach(model, feature.id()) {
                let detach = widgets::small_button(ui, icons::DETACH, DETACH_LABEL);
                let detach = ui.add(detach).on_hover_text(hint);

                if detach.clicked() {
                    actions.push(Action::Apply(transaction));
                }
            }
        });
    }

    let (label, hover) = match sketch_placement::placement_target(model.document(), selection) {
        Ok(Some(PlacementTarget::Plane(_))) => (
            PLACE_ON_PLANE_LABEL,
            "Move this sketch onto the selected plane; it follows the plane when the model changes",
        ),
        Ok(Some(PlacementTarget::Face(_))) => (
            PLACE_ON_FACE_LABEL,
            "Move this sketch onto the selected face; it follows the face when the model changes",
        ),
        Err(_) => (PLACE_ON_FACE_LABEL, ""),
        Ok(None) => return,
    };
    let button = widgets::small_button(ui, icons::USE_SELECTED, label);
    match sketch_placement::place_on_selection(model, selection, feature.id()) {
        Ok(transaction) => {
            if ui.add(button).on_hover_text(hover).clicked() {
                actions.push(Action::Apply(transaction));
            }
        }

        Err(reason) => {
            ui.add_enabled(false, button)
                .on_disabled_hover_text(reason.to_string());
        }
    }
}

struct SketchCard<'a> {
    model: &'a Model,
    feature: &'a Feature,
    sketch: &'a Sketch,
    involved: BTreeSet<ConstraintId>,
    solution: Option<&'a SketchSolution>,
    busy: BTreeSet<ConstraintId>,
    selection: &'a Selection,
    edited: bool,
}

#[derive(Clone, Copy)]
struct Shown<'a> {
    selection: &'a Selection,
    edited: bool,
    apart: bool,
}

pub fn sketch_state(
    ui: &mut Ui,
    model: &Model,
    state: &mut PanelState,
    feature: &Feature,
    edited: bool,
) {
    let Some(sketch) = feature.kind.sketch() else {
        return;
    };
    let summary = SketchSummary::of(model.evaluation(), feature.id());

    ui.horizontal_wrapped(|ui| {
        match sketch_status::show(ui, &summary, edited) {
            Some(StatusRequest::ShowProblem(focus)) => state.request_focus(focus),
            Some(StatusRequest::Run(command)) => state.sketch_command = Some(command),
            None => {}
        }

        ui.add_space(SPACE_S);
        ui.label(widgets::muted(
            count(sketch.entities().len(), "entity", "entities"),
            ui,
        ));
    });
}

fn sketch_body(
    ui: &mut Ui,
    model: &Model,
    state: &mut PanelState,
    actions: &mut Vec<Action>,
    feature: &Feature,
    sketch: &Sketch,
    Shown {
        selection,
        edited,
        apart,
    }: Shown<'_>,
) {
    state
        .line_ends
        .refresh(feature.id(), model.revision(), sketch);

    if !apart {
        sketch_state(ui, model, state, feature, edited);
    }

    let (dimensions, constraints): (Vec<_>, Vec<_>) = sketch
        .constraints()
        .partition(|(_, definition)| definition.dimension().is_some());
    let fields = dimensions.iter().map(|(constraint, _)| {
        let focus = Focus::Dimension {
            feature: feature.id(),
            constraint: *constraint,
        };
        (*constraint, focus.field_id())
    });
    let card = SketchCard {
        model,
        feature,
        sketch,
        involved: involved_constraints(model, feature),
        solution: sketch_status::up_to_date_solution(model.evaluation(), feature.id()),
        busy: field::busy(ui, fields),
        selection,
        edited,
    };

    state
        .preview_column
        .begin(feature.id(), model.revision(), ui);

    if dimensions.is_empty() && constraints.is_empty() {
        ui.label(widgets::muted("No constraints yet.", ui));
        return;
    }

    let sections = [
        (DIMENSIONS_TITLE, dimensions),
        (CONSTRAINTS_TITLE, constraints),
    ];

    for (title, listed) in sections {
        if listed.is_empty() {
            continue;
        }

        let id = format!("{title}-{:?}", feature.id());

        if state.focus_inside(feature.id()) {
            widgets::reveal_section(ui.ctx(), &id);
        }

        widgets::section(ui, &id, title, Some(listed.len()), None, |ui| {
            ui.spacing_mut().indent = CARD_ROW_INDENT;
            ui.spacing_mut().item_spacing.y = CARD_ROW_GAP;
            ui.indent(("card rows", &id), |ui| {
                let basis = RowBasis {
                    revision: model.revision(),
                    evaluation: model.evaluation_generation(),
                    width: ui.available_width(),
                };
                let mut reserved = Reserved::default();

                for (constraint, definition) in listed {
                    let row = card_row(&card, state, constraint, definition);
                    let dimension = definition.dimension().is_some();
                    let key = (feature.id(), constraint);

                    let known = match (row, dimension) {
                        (CardRow::Plain, false) => state.plain_constraint_height,
                        (CardRow::Plain, true) => state.plain_dimension_height,
                        (CardRow::Varied, _) => state.varied_row_heights.get(basis, key),
                        (CardRow::Live, _) => None,
                    };

                    if let Some(height) = known
                        && !reserved.near_view(ui, height)
                    {
                        reserved.add(height);
                        continue;
                    }

                    reserved.allocate(ui);

                    let top = ui.cursor().min.y;

                    constraint_row(ui, &card, state, actions, constraint, definition);

                    let height = ui.cursor().min.y - top - ui.spacing().item_spacing.y;
                    match (row, dimension) {
                        (CardRow::Live, _) => {}
                        (CardRow::Varied, _) => state.varied_row_heights.record(basis, key, height),
                        (CardRow::Plain, false) => state.plain_constraint_height = Some(height),
                        (CardRow::Plain, true) => state.plain_dimension_height = Some(height),
                    }
                }

                reserved.allocate(ui);
            });
        });
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Reserved {
    height: f32,
    rows: usize,
}

impl Reserved {
    fn top(&self, ui: &Ui) -> f32 {
        ui.cursor().min.y + self.height + self.rows as f32 * ui.spacing().item_spacing.y
    }

    fn near_view(&self, ui: &Ui, height: f32) -> bool {
        let estimate = Rect::from_min_size(
            pos2(ui.cursor().min.x, self.top(ui)),
            vec2(ui.available_width(), height),
        );
        ui.clip_rect()
            .intersects(estimate.expand(height + ui.spacing().item_spacing.y))
    }

    fn add(&mut self, height: f32) {
        self.height += height;
        self.rows += 1;
    }

    fn allocate(&mut self, ui: &mut Ui) {
        if self.rows == 0 {
            return;
        }

        let gaps = (self.rows - 1) as f32 * ui.spacing().item_spacing.y;

        ui.allocate_space(vec2(ui.available_width(), self.height + gaps));
        *self = Self::default();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CardRow {
    Plain,
    Varied,
    Live,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct RowBasis {
    revision: u64,
    evaluation: u64,
    width: f32,
}

#[derive(Clone, Debug, Default)]
pub struct RowHeights {
    basis: Option<RowBasis>,
    heights: BTreeMap<(FeatureId, ConstraintId), f32>,
}

impl RowHeights {
    fn get(&self, basis: RowBasis, row: (FeatureId, ConstraintId)) -> Option<f32> {
        self.basis
            .filter(|kept| *kept == basis)
            .and_then(|_| self.heights.get(&row).copied())
    }

    fn record(&mut self, basis: RowBasis, row: (FeatureId, ConstraintId), height: f32) {
        if self.basis != Some(basis) {
            self.heights.clear();
            self.basis = Some(basis);
        }

        self.heights.insert(row, height);
    }
}

fn card_row(
    card: &SketchCard<'_>,
    state: &PanelState,
    constraint: ConstraintId,
    definition: &Constraint,
) -> CardRow {
    let feature = card.feature.id();
    let live_dimension = definition.dimension().is_some()
        && (card.busy.contains(&constraint)
            || state.wants_focus(Focus::Dimension {
                feature,
                constraint,
            }));
    let wanted = state.wants_focus(Focus::Constraint {
        feature,
        constraint,
    });
    if live_dimension || wanted {
        CardRow::Live
    } else if card
        .solution
        .and_then(|solution| solution.redundancy(constraint))
        .is_some()
    {
        CardRow::Varied
    } else {
        CardRow::Plain
    }
}

fn constraint_row(
    ui: &mut Ui,
    card: &SketchCard<'_>,
    state: &mut PanelState,
    actions: &mut Vec<Action>,
    constraint: ConstraintId,
    definition: &Constraint,
) {
    let SketchCard {
        model,
        feature,
        sketch,
        ..
    } = *card;
    let description = sketch.describe_constraint(constraint);
    let redundancy = card
        .solution
        .and_then(|solution| solution.redundancy(constraint));

    let active = sketch.is_active(constraint);
    let is_dimension = definition.dimension().is_some();
    let tokens = appearance::tokens(ui);

    let colour = if card.involved.contains(&constraint) {
        tokens.error
    } else if redundancy.is_some() {
        tokens.warn
    } else if active {
        tokens.text
    } else {
        tokens.text_muted
    };
    let pickable = Pickable::SketchConstraint {
        feature: feature.id(),
        constraint,
    };
    let selected = card.selection.contains(pickable);
    let backdrop = ui.painter().add(Shape::Noop);
    let mut problem = DimensionProblem::default();

    let shown = ui.horizontal(|ui| {
        widgets::icon_label(ui, constraint_names::glyph(definition), tokens.text_muted);

        let room = ui.available_width();
        let width = if is_dimension {
            room * DIMENSION_NAME_SHARE
        } else {
            room - CONTROL_HEIGHT - ui.spacing().item_spacing.x
        };
        let text = if is_dimension {
            let subject = constraint_names::measured(sketch, &state.line_ends, definition);
            let subject = if active {
                subject
            } else {
                format!("({subject})")
            };
            constraint_text(ui, &subject, "", colour)
        } else {
            let kind = definition.kind_name();
            match description.strip_prefix(kind) {
                Some(rest) => constraint_text(ui, kind, rest, colour),
                None => constraint_text(ui, &description, "", colour),
            }
        };

        let name = ui
            .allocate_ui_with_layout(
                vec2(width.max(0.0), CONTROL_HEIGHT),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.set_min_width(width.max(0.0));
                    ui.add(
                        Label::new(text)
                            .truncate()
                            .selectable(false)
                            .sense(Sense::click()),
                    )
                },
            )
            .inner;
        let name = widgets::spoken_as(name, &description).on_hover_text(&description);

        if let Some(expression) = definition.dimension() {
            problem = dimension_field(
                ui,
                card,
                state,
                actions,
                (constraint, definition.dimension_kind()),
                expression,
                name.id,
            );
        }

        let more = widgets::icon_button_for(
            ui,
            icons::MORE,
            CONSTRAINT_MORE,
            &format!("More actions for {description}"),
        );
        let chosen = Popup::menu(&more)
            .show(|ui| widgets::fitted_menu(ui, |ui| constraint_menu(ui, is_dimension, active)))
            .and_then(|menu| menu.inner);
        (name, chosen)
    });
    let (row, mut chosen) = shown.inner;
    let area = shown.response.rect;
    let hovered = ui.rect_contains_pointer(area);
    let fill = if selected {
        tokens.accent_subtle
    } else if hovered {
        tokens.stripe
    } else {
        Color32::TRANSPARENT
    };

    ui.painter().set(
        backdrop,
        Shape::rect_filled(area.expand2(vec2(SPACE_S, SPACE_XS)), WIDGET_RADIUS, fill),
    );

    problem.show(ui);

    if hovered {
        state.hovered_in_tree = Some(pickable);
    }

    if row.clicked() {
        actions.push(Action::Editing(EditingCommand::Enter(feature.id())));
        state.chosen_in_tree = Some(pickable);
    }

    row.context_menu(|ui| {
        if let Some(choice) = constraint_menu(ui, is_dimension, active) {
            chosen = Some(choice);
        }
    });

    if chosen == Some(ConstraintChoice::Toggle)
        && let Some(change) = sketch_tools::ActivityChange::of(sketch, &[constraint])
    {
        actions.push(Action::Apply(change.transaction(
            model,
            feature.id(),
            sketch,
        )));
    }

    if chosen == Some(ConstraintChoice::Delete) {
        actions.push(Action::Apply(sketch_tools::remove_items(
            model,
            feature.id(),
            format!("Delete {description}"),
            Vec::new(),
            vec![constraint],
        )));
    }

    if let Some(redundancy) = redundancy {
        widgets::callout(ui, Tone::Warning, |ui| {
            ui.label(redundancy_text(sketch, redundancy));

            let named = iter::once(constraint).chain(redundancy.duplicates.iter().copied());

            if let Some(remedies) = ConstraintRemedies::of(feature.id(), named.collect()) {
                constraint_remedies::button(ui, model, &remedies, card.edited, actions);
            }
        });
    }

    reveal_if_focused(
        state,
        row,
        Focus::Constraint {
            feature: feature.id(),
            constraint,
        },
    );
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ConstraintChoice {
    Toggle,
    Delete,
}

fn constraint_menu(ui: &mut Ui, is_dimension: bool, active: bool) -> Option<ConstraintChoice> {
    let (label, hover) = match (is_dimension, active) {
        (true, true) => (
            "Make reference",
            "Turn this dimension into a reference that only reads the size",
        ),
        (true, false) => ("Make driving", "Make this dimension drive the sketch again"),
        (false, true) => ("Disable", "Disable this constraint without deleting it"),
        (false, false) => ("Enable", "Enable this constraint again"),
    };
    let toggle = icons::command(Command::ToggleConstraintActive);

    let toggled = widgets::menu_item(ui, toggle, label, None)
        .on_hover_text(hover)
        .clicked();
    let deleted = widgets::menu_item(ui, icons::DELETE, DELETE_LABEL, None).clicked();

    let chosen = if toggled {
        Some(ConstraintChoice::Toggle)
    } else {
        deleted.then_some(ConstraintChoice::Delete)
    };

    if chosen.is_some() {
        ui.close();
    }
    chosen
}

#[derive(Clone, Copy, Debug, Default)]
pub struct PreviewColumn {
    feature: Option<FeatureId>,
    revision: u64,
    used: f32,
    widest: f32,
}

impl PreviewColumn {
    fn begin(&mut self, feature: FeatureId, revision: u64, ui: &Ui) {
        if self.feature != Some(feature) {
            *self = Self {
                feature: Some(feature),
                revision,
                ..Self::default()
            };
            return;
        }

        if self.used != self.widest {
            self.used = self.widest;
            ui.ctx().request_repaint();
        }

        if self.revision != revision {
            self.revision = revision;
            self.widest = 0.0;
        }
    }

    fn fitting(&mut self, width: f32) -> f32 {
        self.widest = self.widest.max(width);
        self.used.max(width)
    }
}

fn constraint_text(ui: &Ui, strong: &str, rest: &str, colour: Color32) -> LayoutJob {
    let font = TextStyle::Body.resolve(ui.style());
    let muted = appearance::tokens(ui).text_muted;
    let mut job = LayoutJob::default();

    job.append(strong, 0.0, TextFormat::simple(font.clone(), colour));
    job.append(rest, 0.0, TextFormat::simple(font, muted));
    job
}

#[derive(Default)]
struct DimensionProblem {
    error: Option<String>,
    problem: Option<field::Problem>,
}

impl DimensionProblem {
    fn show(self, ui: &mut Ui) {
        if let Some(error) = self.error {
            ui.horizontal(|ui| {
                ui.add_space(SPACE_L);
                widgets::error_text(ui, &error);
            });
        } else if let Some(problem) = self.problem {
            ui.horizontal(|ui| {
                ui.add_space(SPACE_L);
                problem.show(ui);
            });
        }
    }
}

fn dimension_field(
    ui: &mut Ui,
    card: &SketchCard<'_>,
    state: &mut PanelState,
    actions: &mut Vec<Action>,
    (constraint, dimension): (ConstraintId, Option<Dimension>),
    expression: &Expression,
    label: Id,
) -> DimensionProblem {
    let SketchCard { model, feature, .. } = *card;
    let document = model.document();
    let focus = Focus::Dimension {
        feature: feature.id(),
        constraint,
    };
    let target = DimensionTarget {
        feature: feature.id(),
        constraint,
    };

    if let Some(held) = document.owned_parameter(&target.owner(), expression) {
        completion::editing_parameter(ui, focus.field_id(), held.id());
    }

    let preview = field::value_preview(
        model.parameters(),
        field::shown_value(document, &target.owner(), expression),
        dimension,
        model.units(),
    )
    .map(|preview| {
        WidgetText::from(widgets::muted(preview, ui)).into_galley(
            ui,
            Some(TextWrapMode::Truncate),
            MOST_PREVIEW_WIDTH,
            TextStyle::Body,
        )
    });
    let gap = ui.spacing().item_spacing.x;

    let column = preview
        .as_ref()
        .map_or(0.0, |galley| state.preview_column.fitting(galley.size().x));
    let kept = if preview.is_some() { column + gap } else { 0.0 };
    let width = ui.available_width() - CONTROL_HEIGHT - gap - kept;

    let enter = |text: &str| {
        field::dimension_transaction(document, model.parameters(), target, text, model.units())
    };

    let field = field::value_field(
        ui,
        focus.field_id(),
        &field::value_text(document, &target.owner(), expression),
        width.max(LEAST_FIELD_WIDTH),
        state.wants_focus(focus),
        enter,
    );
    let problem = field.problem(ui, document, enter);

    field.response.clone().labelled_by(label);
    state.focus_reached(focus, field.response.has_focus());

    if let Some(transaction) = field.committed {
        actions.push(Action::Trial(constraint_trial::editing_dimension(
            feature.id(),
            constraint,
            transaction,
        )));
    }

    if let Some(preview) = preview {
        ui.allocate_ui_with_layout(
            vec2(column, CONTROL_HEIGHT),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.set_min_width(column);
                ui.add(Label::new(preview).selectable(false));
            },
        );
    }

    DimensionProblem {
        error: field.error,
        problem,
    }
}

fn redundancy_text(sketch: &Sketch, redundancy: &Redundancy) -> String {
    let duplicates: Vec<String> = redundancy
        .duplicates
        .iter()
        .map(|duplicate| sketch.describe_constraint(*duplicate))
        .collect();
    match duplicates.as_slice() {
        [] => "Redundant: other constraints already do this. Delete it.".to_owned(),
        [only] => format!("Redundant: {only} already does this. Delete one of them."),
        [rest @ .., last] => format!(
            "Redundant: {} and {last} already do this. Delete one of them.",
            rest.join(", ")
        ),
    }
}

fn involved_constraints(model: &Model, feature: &Feature) -> BTreeSet<ConstraintId> {
    match model
        .evaluation()
        .feature(feature.id())
        .map(|status| &status.state)
    {
        Some(FeatureState::Failed(error)) => error.constraints.iter().copied().collect(),
        Some(
            FeatureState::UpToDate
            | FeatureState::Waiting(_)
            | FeatureState::Outdated
            | FeatureState::Suppressed
            | FeatureState::RolledBack,
        )
        | None => BTreeSet::new(),
    }
}

fn reveal_if_focused(state: &mut PanelState, row: Response, focus: Focus) {
    if state.take_focus(focus) {
        row.scroll_to_me(Some(Align::Center));
        row.highlight();
    }
}

pub fn count(amount: usize, singular: &str, plural: &str) -> String {
    let noun = if amount == 1 { singular } else { plural };
    format!("{amount} {noun}")
}

#[cfg(test)]
mod timing {
    use std::time::Instant;

    use egui::{RawInput, ScrollArea, pos2};

    use super::*;
    use crate::viewport::timing::{large_sketch, settled, sketch_document};

    const FRAMES: u32 = 100;
    const WARM_UP: u32 = 3;

    #[test]
    #[ignore = "a timing benchmark: cargo test --release -p caditor sketch_card_costs -- --ignored --nocapture"]
    fn sketch_card_costs_on_a_large_sketch() {
        let (document, sketch) = sketch_document(large_sketch());
        let model = settled(document);

        let feature = model.document().feature(sketch).unwrap();
        let definition = feature.kind.sketch().unwrap();
        let context = egui::Context::default();

        context.set_fonts(crate::fonts::definitions_with(&[]));
        context.set_global_style(crate::appearance::style(
            &crate::appearance::Skin::built_in(true, false),
        ));

        let mut state = PanelState::default();

        let mut frame = || {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 1000.0))),
                ..RawInput::default()
            };
            let mut actions = Vec::new();

            let mut output = context.run_ui(input, |ui| {
                ScrollArea::vertical().show(ui, |ui| {
                    sketch_body(
                        ui,
                        &model,
                        &mut state,
                        &mut actions,
                        feature,
                        definition,
                        Shown {
                            selection: &Selection::default(),
                            edited: true,
                            apart: false,
                        },
                    );
                });
            });

            output.textures_delta.clear();
        };

        for _ in 0..WARM_UP {
            frame();
        }

        let started = Instant::now();

        for _ in 0..FRAMES {
            frame();
        }

        eprintln!(
            "sketch card, idle: {:?} per frame",
            started.elapsed() / FRAMES
        );
    }
}
