use std::iter;

use caditor_document::{
    Annotation, AnnotationId, CentreMark, DEFAULT_DIMENSION_DECIMALS, DimensionMeasure,
    DimensionRefusal, DimensionSet, DimensionSetKind, Drawing, DrawingCallout, DrawingDimension,
    DrawingNote, DrawnLines, DrawnView, EdgePick, EdgePoint, FeatureId, LinePick,
    MAX_DIMENSION_SET_MEMBERS, MAX_NOTE_CHARS, NoteLeader, SetAxis, SheetPlan, callout_feature,
    default_set_place, dimension_from_picks, is_measured_view, measured_lines_of, new_centres,
    note_place, pick_centre, pick_edge, pick_line, set_point_at, view_place,
};
use caditor_geometry::{Aabb2, Point2};
use egui::{Id, Key, KeyboardShortcut, Modifiers, Response, TextEdit, Ui};

use crate::{
    icons,
    model::{Action, Model, Notice},
    sheet_views::SheetViews,
    widgets,
};

pub const DIMENSION_TOOL: &str = "Add a dimension";
pub const NOTE_TOOL: &str = "Add a note";
pub const CENTRE_TOOL: &str = "Add a centre mark or centreline";
pub const CENTRE_MARKS: &str = "Add centre marks to this view";
pub const CALLOUT_TOOL: &str = "Add a callout to a hole";
pub const BASELINE_TOOL: &str = "Add baseline dimensions";
pub const ORDINATE_TOOL: &str = "Add ordinate dimensions";
pub const ADD_SET_POINTS: &str = "Add points to a set of dimensions";
pub const MOVE_SET: &str = "Move set of dimensions";
pub const DELETE_SET: &str = "Delete set of dimensions";
pub const PLACE_SET: &str = "Place the set";
pub const ADD_THE_POINTS: &str = "Add the points";
pub const SET_ORIGIN: &str = "Click the corner, edge end or circle the set measures from: its \
                              origin.";
pub const SET_FIRST_POINT: &str = "Click a corner, edge end or circle to measure from the origin.";
pub const SET_MORE_POINTS: &str = "Click more corners, edge ends or circles to measure; click \
                                   where the set stands, or press Enter, to place it.";
pub const SET_MORE_POINTS_ADDED: &str = "Click more corners, edge ends or circles to measure, then \
                                         press Enter or Add the points.";
const POINT_TAKEN: &str = "That point is already in the set. Click another.";
pub const ADD_CENTRE_MARK: &str = "Add centre mark";
pub const ADD_CENTRE_MARKS: &str = "Add centre marks";
pub const ADD_CALLOUT: &str = "Add callout";
pub const MOVE_CALLOUT: &str = "Move callout";
pub const DELETE_CENTRE_MARK: &str = "Delete centre mark";
pub const DELETE_CALLOUT: &str = "Delete callout";
pub const CENTRE_PICK: &str = "Click a circle seen round to mark its centre, or the outline of a \
                               cylinder seen from the side for its centreline.";
pub const CALLOUT_EDGE: &str = "Click an edge of a hole or of a threaded face to call it out.";
pub const CALLOUT_PLACE: &str = "Click where the callout's text stands.";
const NOT_ROUND: &str = "That is neither a circle seen round nor the outline of a cylinder seen \
                         from the side. Click one of those.";
const ALREADY_MARKED: &str = "That already has its centre marked.";
pub const NOTE_FIELD: &str = "Note text";
pub const PLACE_NOTE: &str = "Place the note";
pub const STOP_ADDING: &str = "Stop adding";
pub const ADD_DIMENSION: &str = "Add dimension";
pub const REATTACH_DIMENSION: &str = "Re-attach dimension";
pub const ADD_NOTE: &str = "Add note";
pub const MOVE_DIMENSION: &str = "Move dimension";
pub const MOVE_NOTE: &str = "Move note";
pub const DELETE_DIMENSION: &str = "Delete dimension";
pub const DELETE_NOTE: &str = "Delete note";
pub const FIRST_EDGE: &str = "Click an edge of a view to dimension it: a straight edge, an arc, a \
                              circle or the outline of a cylinder seen from the side.";
pub const SECOND_EDGE: &str = "Click a second edge of the same view, or the same edge again for \
                               its length, radius or diameter; across a cylinder's outline, click \
                               its other outline line for its diameter.";
pub const PLACE_DIMENSION: &str = "Click where the dimension line stands.";
pub const NOTE_PLACE: &str = "Click where the note stands on the sheet.";
pub const NOTE_TEXT: &str = "Type the note (Shift+Enter starts a new line), click an edge to point \
                             a leader at it if you like, then Place the note or press Enter.";
const NOTE_ROWS: usize = 2;
const NO_EDGE: &str = "There is no edge of a view there. Click on an edge's line.";
const NO_LINE: &str = "There is no edge or outline of a view there. Click on one of its lines.";

#[derive(Clone, Debug, PartialEq)]
pub enum SheetTool {
    Dimension {
        first: Option<LinePick>,
        second: Option<LinePick>,
        replacing: Option<AnnotationId>,
    },
    Note {
        at: Option<Point2>,
        text: String,
        leader: Option<EdgePick>,
        focus_pending: bool,
    },
    Centre,
    Callout {
        pick: Option<(EdgePick, FeatureId)>,
    },
    Set {
        kind: DimensionSetKind,
        origin: Option<SetPick>,
        members: Vec<SetPick>,
        extending: Option<AnnotationId>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SetPick {
    pub pick: EdgePick,
    pub point: EdgePoint,
    pub at: Point2,
}

impl SheetTool {
    pub fn dimension() -> Self {
        Self::Dimension {
            first: None,
            second: None,
            replacing: None,
        }
    }

    pub fn reattaching(id: AnnotationId) -> Self {
        Self::Dimension {
            first: None,
            second: None,
            replacing: Some(id),
        }
    }

    pub fn note() -> Self {
        Self::Note {
            at: None,
            text: String::new(),
            leader: None,
            focus_pending: false,
        }
    }

    pub fn callout() -> Self {
        Self::Callout { pick: None }
    }

    pub fn set(kind: DimensionSetKind) -> Self {
        Self::Set {
            kind,
            origin: None,
            members: Vec::new(),
            extending: None,
        }
    }

    pub fn extending(set: &DimensionSet) -> Self {
        Self::Set {
            kind: set.kind,
            origin: Some(SetPick {
                pick: EdgePick {
                    view: set.view,
                    edge: set.origin.edge,
                    at: Point2::ZERO,
                },
                point: set.origin,
                at: Point2::ZERO,
            }),
            members: Vec::new(),
            extending: Some(set.id),
        }
    }

    pub fn same_kind(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Set { kind, .. }, Self::Set { kind: other, .. }) => kind == other,
            _ => std::mem::discriminant(self) == std::mem::discriminant(other),
        }
    }

    pub fn set_ready(&self) -> bool {
        matches!(self, Self::Set { origin: Some(_), members, .. } if !members.is_empty())
    }

    pub fn hint(&self) -> &'static str {
        match self {
            Self::Dimension { first: None, .. } => FIRST_EDGE,
            Self::Dimension { second: None, .. } => SECOND_EDGE,
            Self::Dimension { .. } => PLACE_DIMENSION,
            Self::Note { at: None, .. } => NOTE_PLACE,
            Self::Note { .. } => NOTE_TEXT,
            Self::Centre => CENTRE_PICK,
            Self::Callout { pick: None } => CALLOUT_EDGE,
            Self::Callout { .. } => CALLOUT_PLACE,
            Self::Set { origin: None, .. } => SET_ORIGIN,
            Self::Set { members, .. } if members.is_empty() => SET_FIRST_POINT,
            Self::Set {
                extending: Some(_), ..
            } => SET_MORE_POINTS_ADDED,
            Self::Set { .. } => SET_MORE_POINTS,
        }
    }

    pub fn step_back(&mut self) -> bool {
        match self {
            Self::Dimension { second, .. } if second.is_some() => *second = None,
            Self::Dimension { first, .. } if first.is_some() => *first = None,
            Self::Note { leader, .. } if leader.is_some() => *leader = None,

            Self::Note { at, text, .. } if at.is_some() => {
                *at = None;
                text.clear();
            }

            Self::Callout { pick } if pick.is_some() => *pick = None,

            Self::Set { members, .. } if !members.is_empty() => {
                members.pop();
            }

            Self::Set {
                origin,
                extending: None,
                ..
            } if origin.is_some() => *origin = None,

            Self::Dimension { .. }
            | Self::Note { .. }
            | Self::Centre
            | Self::Callout { .. }
            | Self::Set { .. } => {
                return false;
            }
        }
        true
    }

    pub fn picks(&self) -> Vec<LinePick> {
        match self {
            Self::Dimension { first, second, .. } => first.iter().chain(second).copied().collect(),
            Self::Note { leader, .. } => leader.iter().copied().map(LinePick::from).collect(),
            Self::Callout { pick } => pick.iter().map(|(pick, _)| (*pick).into()).collect(),
            Self::Set {
                origin, members, ..
            } => origin
                .iter()
                .chain(members)
                .map(|picked| picked.pick.into())
                .collect(),
            Self::Centre => Vec::new(),
        }
    }

    pub fn picks_outlines(&self) -> bool {
        matches!(self, Self::Dimension { .. })
    }

    pub fn places(&self) -> bool {
        self.set_ready()
            || matches!(
                self,
                Self::Dimension {
                    first: Some(_),
                    second: Some(_),
                    ..
                } | Self::Callout { pick: Some(_) }
            )
    }
}

pub struct ToolContext<'a> {
    pub model: &'a Model,
    pub drawing: &'a Drawing,
    pub plan: &'a SheetPlan,
    pub views: &'a SheetViews,
}

impl ToolContext<'_> {
    fn lines(&self) -> DrawnLines<'_> {
        self.views.finished().collect()
    }

    fn pick(&self, point: Point2, reach: f64) -> Option<EdgePick> {
        pick_edge(
            self.plan,
            &self.lines(),
            self.drawing.hidden_lines,
            point,
            reach,
        )
    }

    fn pick_line(&self, point: Point2, reach: f64) -> Option<LinePick> {
        pick_line(
            self.plan,
            &self.lines(),
            self.drawing.hidden_lines,
            point,
            reach,
        )
    }

    fn measure(
        &self,
        first: LinePick,
        second: LinePick,
        point: Point2,
    ) -> Result<(DimensionMeasure, Point2), DimensionRefusal> {
        let place = self
            .plan
            .placed(first.view)
            .map_or(point, |placed| view_place(placed, point));

        dimension_from_picks(self.drawing, &self.lines(), first, second, place)
            .map(|measure| (measure, place))
    }
}

fn apply_or_say(
    built: Result<caditor_document::Transaction, caditor_document::EditError>,
    actions: &mut Vec<Action>,
) -> bool {
    match built {
        Ok(transaction) => {
            actions.push(Action::Apply(transaction));
            true
        }

        Err(error) => {
            actions.push(Action::Inform(Notice::failure(format!(
                "The drawing was not changed: {error}."
            ))));
            false
        }
    }
}

pub fn draft_dimension(
    tool: &SheetTool,
    context: &ToolContext<'_>,
    pointer: Point2,
) -> Option<DrawingDimension> {
    let SheetTool::Dimension {
        first: Some(first),
        second: Some(second),
        replacing,
    } = tool
    else {
        return None;
    };

    let (measure, place) = context.measure(*first, *second, pointer).ok()?;
    let id = replacing
        .unwrap_or_else(|| AnnotationId::from_raw(context.drawing.first_free_annotation()));
    let kept = replacing.and_then(|id| context.drawing.dimension(id));
    Some(DrawingDimension {
        id,
        view: first.view,
        measure,
        place,
        decimals: kept.map_or(DEFAULT_DIMENSION_DECIMALS, |kept| kept.decimals),
        text_offset: 0.0,
        tolerance: kept
            .and_then(|kept| kept.tolerance)
            .filter(|tolerance| tolerance.is_usable_on(&measure)),
    })
}

pub fn with_draft(drawing: &mut Drawing, dimension: DrawingDimension) {
    match drawing.dimension_mut(dimension.id) {
        Some(kept) => *kept = dimension,
        None => drawing.dimensions.push(dimension),
    }
}

pub enum Clicked {
    Kept,
    Placed(Annotation),
    Done,
}

fn place_dimension(
    tool: &mut SheetTool,
    context: &ToolContext<'_>,
    point: Point2,
    actions: &mut Vec<Action>,
) -> Clicked {
    let Some(draft) = draft_dimension(tool, context, point) else {
        return Clicked::Kept;
    };
    let replacing = matches!(
        tool,
        SheetTool::Dimension {
            replacing: Some(_),
            ..
        }
    );
    let label = if replacing {
        REATTACH_DIMENSION
    } else {
        ADD_DIMENSION
    };

    let built = context
        .model
        .document()
        .changing_drawing(context.drawing.id, label, |drawing| {
            if let Some(kept) = drawing.dimension_mut(draft.id) {
                kept.view = draft.view;
                kept.measure = draft.measure;
                kept.place = draft.place;
                kept.tolerance = draft.tolerance;
            } else {
                let id = drawing.new_annotation_id();

                drawing.dimensions.push(DrawingDimension { id, ..draft });
            }
        });

    if !apply_or_say(built, actions) {
        return Clicked::Kept;
    }

    if replacing {
        return Clicked::Done;
    }

    *tool = SheetTool::dimension();
    Clicked::Placed(Annotation::Dimension(draft.id))
}

pub fn clicked(
    tool: &mut SheetTool,
    context: &ToolContext<'_>,
    point: Point2,
    reach: f64,
    actions: &mut Vec<Action>,
) -> Clicked {
    let say = |actions: &mut Vec<Action>, text: String| {
        actions.push(Action::Inform(Notice::info(text)));
    };

    match tool {
        SheetTool::Dimension {
            first: Some(_),
            second: Some(_),
            ..
        } => return place_dimension(tool, context, point, actions),
        SheetTool::Dimension {
            first: first @ None,
            ..
        } => match context.pick_line(point, reach) {
            None => say(actions, NO_LINE.to_owned()),
            Some(pick) if !is_measured_view(context.drawing, pick.view) => say(
                actions,
                "The isometric view is not drawn true to size, so nothing is measured in it. \
                 Dimension another view."
                    .to_owned(),
            ),
            Some(pick) => *first = Some(pick),
        },
        SheetTool::Dimension {
            first: Some(first),
            second,
            ..
        } => match context.pick_line(point, reach) {
            None => say(actions, NO_LINE.to_owned()),
            Some(pick) => match context.measure(*first, pick, point) {
                Ok(_) => *second = Some(pick),
                Err(refusal) => say(actions, format!("That cannot be dimensioned: {refusal}.")),
            },
        },

        SheetTool::Note {
            at: at @ None,
            focus_pending,
            ..
        } => {
            *at = Some(point);
            *focus_pending = true;
        }

        SheetTool::Note { leader, at, .. } => match context.pick(point, reach) {
            Some(pick) => *leader = Some(pick),
            None => *at = Some(point),
        },
        SheetTool::Centre => return place_centre(context, point, reach, actions),
        SheetTool::Set { .. } => return set_clicked(tool, context, point, reach, actions),

        SheetTool::Callout { pick: Some(_) } => {
            return place_callout(tool, context, point, actions);
        }

        SheetTool::Callout { pick } => match context.pick(point, reach) {
            None => say(actions, NO_EDGE.to_owned()),

            Some(found) => {
                let model = context.model;

                match callout_feature(
                    model.document(),
                    model.evaluation(),
                    context.drawing,
                    found.edge,
                ) {
                    Ok(feature) => *pick = Some((found, feature)),
                    Err(refusal) => say(actions, format!("That cannot be called out: {refusal}.")),
                }
            }
        },
    }
    Clicked::Kept
}

fn place_centre(
    context: &ToolContext<'_>,
    point: Point2,
    reach: f64,
    actions: &mut Vec<Action>,
) -> Clicked {
    let say = |actions: &mut Vec<Action>, text: &str| {
        actions.push(Action::Inform(Notice::info(text)));
    };
    let Some((view, target)) = pick_centre(
        context.drawing,
        context.plan,
        &context.lines(),
        point,
        reach,
    ) else {
        say(actions, NOT_ROUND);
        return Clicked::Kept;
    };

    if context.drawing.has_centre(view, target) {
        say(actions, ALREADY_MARKED);
        return Clicked::Kept;
    }

    let id = AnnotationId::from_raw(context.drawing.first_free_annotation());
    let built =
        context
            .model
            .document()
            .changing_drawing(context.drawing.id, ADD_CENTRE_MARK, |drawing| {
                let id = drawing.new_annotation_id();

                drawing.centres.push(CentreMark { id, view, target });
            });

    if apply_or_say(built, actions) {
        Clicked::Placed(Annotation::Centre(id))
    } else {
        Clicked::Kept
    }
}

pub fn draft_callout(
    tool: &SheetTool,
    context: &ToolContext<'_>,
    pointer: Point2,
) -> Option<DrawingCallout> {
    let SheetTool::Callout {
        pick: Some((pick, feature)),
    } = tool
    else {
        return None;
    };
    Some(DrawingCallout {
        id: AnnotationId::from_raw(context.drawing.first_free_annotation()),
        view: pick.view,
        feature: *feature,
        edge: pick.edge,
        at: note_place(context.plan, pointer),
    })
}

fn place_callout(
    tool: &mut SheetTool,
    context: &ToolContext<'_>,
    point: Point2,
    actions: &mut Vec<Action>,
) -> Clicked {
    let Some(draft) = draft_callout(tool, context, point) else {
        return Clicked::Kept;
    };
    let built =
        context
            .model
            .document()
            .changing_drawing(context.drawing.id, ADD_CALLOUT, |drawing| {
                let id = drawing.new_annotation_id();

                drawing.callouts.push(DrawingCallout { id, ..draft });
            });

    if !apply_or_say(built, actions) {
        return Clicked::Kept;
    }

    *tool = SheetTool::callout();
    Clicked::Placed(Annotation::Callout(draft.id))
}

pub fn draft_set(
    tool: &SheetTool,
    context: &ToolContext<'_>,
    pointer: Option<Point2>,
) -> Option<DimensionSet> {
    let SheetTool::Set {
        kind,
        origin: Some(origin),
        members,
        extending,
    } = tool
    else {
        return None;
    };

    if members.is_empty() {
        return None;
    }

    let added = members.iter().map(|member| member.point);

    if let Some(id) = extending {
        let mut set = context.drawing.dimension_set(*id)?.clone();

        set.members.extend(added);
        return Some(set);
    }

    let placed = context.plan.placed(origin.pick.view)?;
    let points: Vec<Point2> = iter::once(origin.at)
        .chain(members.iter().map(|member| member.at))
        .collect();

    let (axis, place) = match pointer {
        Some(pointer) => {
            let place = view_place(placed, pointer);
            (SetAxis::from_place(&points, place), place)
        }

        None => {
            let middle = Aabb2::from_points(points.iter().copied())?.center();
            let axis = SetAxis::from_place(&points, middle);
            (axis, default_set_place(&points, axis, placed.scale))
        }
    };
    Some(DimensionSet {
        id: AnnotationId::from_raw(context.drawing.first_free_annotation()),
        view: origin.pick.view,
        kind: *kind,
        axis,
        origin: origin.point,
        members: added.collect(),
        place,
        decimals: DEFAULT_DIMENSION_DECIMALS,
    })
}

pub fn with_draft_set(drawing: &mut Drawing, set: DimensionSet) {
    match drawing.dimension_set_mut(set.id) {
        Some(kept) => *kept = set,
        None => drawing.dimension_sets.push(set),
    }
}

pub fn finish_set(
    tool: &mut SheetTool,
    context: &ToolContext<'_>,
    pointer: Option<Point2>,
    actions: &mut Vec<Action>,
) -> Clicked {
    let Some(draft) = draft_set(tool, context, pointer) else {
        return Clicked::Kept;
    };
    let SheetTool::Set {
        kind, extending, ..
    } = tool
    else {
        return Clicked::Kept;
    };

    let (kind, extending) = (*kind, extending.is_some());

    let label = match (extending, kind) {
        (true, _) => ADD_SET_POINTS,
        (false, DimensionSetKind::Baseline) => BASELINE_TOOL,
        (false, DimensionSetKind::Ordinate) => ORDINATE_TOOL,
    };

    let built = context
        .model
        .document()
        .changing_drawing(context.drawing.id, label, |drawing| {
            if let Some(kept) = drawing.dimension_set_mut(draft.id) {
                kept.members.clone_from(&draft.members);
            } else {
                let id = drawing.new_annotation_id();

                drawing.dimension_sets.push(DimensionSet {
                    id,
                    ..draft.clone()
                });
            }
        });

    if !apply_or_say(built, actions) {
        return Clicked::Kept;
    }

    if extending {
        return Clicked::Done;
    }

    *tool = SheetTool::set(kind);
    Clicked::Placed(Annotation::DimensionSet(draft.id))
}

fn set_pick(context: &ToolContext<'_>, pick: EdgePick) -> Result<SetPick, DimensionRefusal> {
    let (point, at) = set_point_at(context.drawing, &context.lines(), pick)?;
    Ok(SetPick { pick, point, at })
}

fn set_clicked(
    tool: &mut SheetTool,
    context: &ToolContext<'_>,
    point: Point2,
    reach: f64,
    actions: &mut Vec<Action>,
) -> Clicked {
    let say = |actions: &mut Vec<Action>, text: String| {
        actions.push(Action::Inform(Notice::info(text)));
    };
    let picked = context.pick(point, reach);
    let SheetTool::Set {
        origin, members, ..
    } = tool
    else {
        return Clicked::Kept;
    };

    match (origin.as_ref(), picked) {
        (None, None) => say(actions, NO_EDGE.to_owned()),
        (None, Some(pick)) => match set_pick(context, pick) {
            Ok(found) => *origin = Some(found),
            Err(refusal) => say(actions, format!("That cannot be measured from: {refusal}.")),
        },
        (Some(_), None) if members.is_empty() => say(actions, NO_EDGE.to_owned()),
        (Some(_), None) => return finish_set(tool, context, Some(point), actions),

        (Some(from), Some(pick)) => {
            let taken = |found: &SetPick| {
                iter::once(from)
                    .chain(members.iter())
                    .any(|held| held.point == found.point || held.at.distance(found.at) <= 1e-9)
            };

            match set_pick(context, pick) {
                _ if pick.view != from.pick.view => say(
                    actions,
                    format!(
                        "That cannot be measured: {}.",
                        DimensionRefusal::DifferentViews
                    ),
                ),
                _ if members.len() >= MAX_DIMENSION_SET_MEMBERS => say(
                    actions,
                    format!(
                        "A set measures at most {MAX_DIMENSION_SET_MEMBERS} points. Place this \
                         one and start another."
                    ),
                ),
                Ok(found) if taken(&found) => say(actions, POINT_TAKEN.to_owned()),
                Ok(found) => members.push(found),
                Err(refusal) => say(actions, format!("That cannot be measured: {refusal}.")),
            }
        }
    }
    Clicked::Kept
}

pub fn add_centre_marks(
    model: &Model,
    drawing: &Drawing,
    views: &SheetViews,
    view: DrawnView,
    actions: &mut Vec<Action>,
) {
    let lines: DrawnLines<'_> = views.finished().collect();
    let Some(measured) = lines.get(&measured_lines_of(drawing, view)) else {
        actions.push(Action::Inform(Notice::info(format!(
            "The {} is still being worked out; add its centre marks once it is drawn.",
            view.describe()
        ))));
        return;
    };
    let targets = new_centres(drawing, view, measured);

    if targets.is_empty() {
        actions.push(Action::Inform(Notice::info(format!(
            "There is nothing more to mark in the {}: every circle seen round and every \
             cylinder seen from the side already has its centre marked, or it has none.",
            view.describe()
        ))));
        return;
    }

    let built = model
        .document()
        .changing_drawing(drawing.id, ADD_CENTRE_MARKS, |changed| {
            for target in targets {
                let id = changed.new_annotation_id();

                changed.centres.push(CentreMark { id, view, target });
            }
        });

    apply_or_say(built, actions);
}

fn place_note(
    tool: &SheetTool,
    context: &ToolContext<'_>,
    actions: &mut Vec<Action>,
) -> Option<Annotation> {
    let SheetTool::Note {
        at: Some(at),
        text,
        leader,
        ..
    } = tool
    else {
        return None;
    };
    let id = AnnotationId::from_raw(context.drawing.first_free_annotation());

    let note = DrawingNote {
        id,
        text: text.clone(),
        at: note_place(context.plan, *at),
        leader: leader.map(|pick| NoteLeader {
            view: pick.view,
            edge: pick.edge,
        }),
    };
    let built =
        context
            .model
            .document()
            .changing_drawing(context.drawing.id, ADD_NOTE, |drawing| {
                let id = drawing.new_annotation_id();

                drawing.notes.push(DrawingNote { id, ..note });
            });
    apply_or_say(built, actions).then_some(Annotation::Note(id))
}

pub fn note_field_id() -> Id {
    Id::unique("drawing note text")
}

pub fn note_text_edit(ui: &mut Ui, id: Id, text: &mut String, name: &str) -> (Response, bool) {
    let newline = KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter);

    let field = widgets::text_field(ui, |ui| {
        ui.add(
            TextEdit::multiline(text)
                .id(id)
                .return_key(newline)
                .desired_rows(NOTE_ROWS)
                .char_limit(MAX_NOTE_CHARS)
                .desired_width(ui.available_width() - 2.0 * ui.spacing().interact_size.y),
        )
    });
    let field = widgets::named(field, name);

    let entered = (field.has_focus() || field.lost_focus())
        && ui.input(|input| input.key_pressed(Key::Enter) && !input.modifiers.shift);

    (field, entered)
}

pub enum ToolRow {
    Kept,
    Stopped,
    Placed(Annotation),
}

pub fn tool_row(
    ui: &mut Ui,
    tool: &mut SheetTool,
    context: &ToolContext<'_>,
    actions: &mut Vec<Action>,
) -> ToolRow {
    let mut outcome = ToolRow::Kept;

    ui.label(widgets::muted(tool.hint(), ui));

    if tool.set_ready() {
        let name = match tool {
            SheetTool::Set {
                extending: Some(_), ..
            } => ADD_THE_POINTS,
            _ => PLACE_SET,
        };

        if widgets::icon_button(ui, icons::DONE, name)
            .on_hover_text("Place the set below or beside what it measures (Enter)")
            .clicked()
        {
            match finish_set(tool, context, None, actions) {
                Clicked::Placed(annotation) => return ToolRow::Placed(annotation),
                Clicked::Done => return ToolRow::Stopped,
                Clicked::Kept => {}
            }
        }
    }

    if let SheetTool::Note {
        at: Some(_),
        text,
        focus_pending,
        ..
    } = tool
    {
        let field_id = note_field_id();
        let mut placed = false;

        if std::mem::take(focus_pending) {
            ui.memory_mut(|memory| memory.request_focus(field_id));
        }

        ui.horizontal(|ui| {
            let (field, entered) = note_text_edit(ui, field_id, text, NOTE_FIELD);

            placed = entered;

            if widgets::escape_cancels(ui, &field) {
                outcome = ToolRow::Stopped;
            }

            placed |= widgets::icon_button(ui, icons::DONE, PLACE_NOTE).clicked();
        });

        if placed && let Some(annotation) = place_note(tool, context, actions) {
            return ToolRow::Placed(annotation);
        }
    }

    ui.horizontal_wrapped(|ui| {
        let made = widgets::small_button(ui, icons::CLOSE, STOP_ADDING);
        let stop = ui.add(made);

        if stop.on_hover_text("Stop adding (Esc)").clicked() {
            outcome = ToolRow::Stopped;
        }
    });
    outcome
}
