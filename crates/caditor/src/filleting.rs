use std::{ops::Deref, sync::Arc};

use caditor_document::{FeatureId, Transaction};
use caditor_expression::{Dimension, Expression, Unit};
use caditor_geometry::{Point2, Vector2};
use caditor_sketch::{
    ArcGeometry, Bevel, ChamferSize, Corner, CrossingPlan, Dimensioned, Entity, EntityId, Faceting,
    FilletError, Pick, Rounding, Sketch,
};

use crate::{
    drawing::Preview,
    editing::Tool,
    feature_tree::count,
    field::Expected,
    model::Model,
    modifying::{
        HighlightNeeded, Hint, Outcome, Prompt, Refusal, SketchVersion, StepError, Value,
        ValueError, ValueField, length_text,
    },
    patterning,
    snap::{self, Pointer, Screen},
    trimming::{self, capitalized},
    typed_point,
    units::Units,
};

pub const CORNER_PROMPT: &str = "Click the corner to round, where two lines, arcs, elliptical arcs or splines meet, or drag from it; or click two lines, arcs, circles, elliptical arcs or splines to round where they cross or would meet";
pub const SECOND_CURVE_PROMPT: &str = "Click the second line, arc, circle, elliptical arc or spline: the corner is where the two cross or would meet nearest the clicks, each trimmed or extended to it";
pub const RADIUS_PROMPT: &str = "Click where the fillet should pass, or type its radius";
pub const CHAMFER_CORNER_PROMPT: &str = "Click the corner to cut, where two lines, arcs, elliptical arcs or splines meet, or drag from it; or click two lines, arcs, circles, elliptical arcs or splines to cut where they cross or would meet";
pub const DISTANCE_PROMPT: &str = "Click where the chamfer should pass, or type how far from the corner it cuts: 5, or 5, 3 for a different distance on each curve, or 5 < 45 for a distance and an angle";
pub const TRANSACTION: &str = "Fillet corner";
pub const CHAMFER_TRANSACTION: &str = "Chamfer corner";
pub const CORNERS_TRANSACTION: &str = "Fillet corners";
pub const CHAMFER_CORNERS_TRANSACTION: &str = "Chamfer corners";
const RADIUS_KEYS: &str = "Type the radius   Enter: round it here   Esc: choose another corner";
const DISTANCE_KEYS: &str = "Type a distance, two distances, or a distance < angle   Enter: cut it here   Esc: choose another corner";
const TYPE_RADIUS: &str = "Type the radius";
const TYPE_DISTANCE: &str = "Type a distance, two distances, or a distance < angle";
const CHOOSE_ANOTHER: &str = "Esc: choose another corner";
const SECOND_CURVE_KEYS: &str = "Esc: let go of the first curve";
const SAME_CORNER: f64 = 1e-6;
pub const FIELD: ValueField = ValueField {
    label: "Fillet radius",
    placeholder: "radius",
    action: "round the corner",
};
pub const CHAMFER_FIELD: ValueField = ValueField {
    label: "Chamfer",
    placeholder: "5  or  5, 3  or  5 < 45",
    action: "cut the corner",
};
const LENGTH: Expected = Expected {
    dimension: Some(Dimension::LENGTH),
    non_negative: false,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CornerCut {
    #[default]
    Round,
    Chamfer,
}

impl CornerCut {
    fn tool(self) -> Tool {
        match self {
            Self::Round => Tool::Fillet,
            Self::Chamfer => Tool::Chamfer,
        }
    }

    fn field(self) -> ValueField {
        match self {
            Self::Round => FIELD,
            Self::Chamfer => CHAMFER_FIELD,
        }
    }

    fn typing(self) -> &'static str {
        match self {
            Self::Round => TYPE_RADIUS,
            Self::Chamfer => TYPE_DISTANCE,
        }
    }

    fn verb(self) -> &'static str {
        match self {
            Self::Round => "round",
            Self::Chamfer => "cut",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Aim {
    Corner(Corner),
    Crossing([Pick; 2]),
}

impl Aim {
    fn curves(self) -> [EntityId; 2] {
        match self {
            Self::Corner(corner) => corner.curves,
            Self::Crossing([first, second]) => [first.curve, second.curve],
        }
    }

    fn corner(self) -> Option<Corner> {
        match self {
            Self::Corner(corner) => Some(corner),
            Self::Crossing(_) => None,
        }
    }

    fn found_in(self, sketch: &mut Sketch) -> Result<Corner, FilletError> {
        match self {
            Self::Corner(corner) => sketch.corner_at(corner.point),
            Self::Crossing(picks) => sketch.join_at_crossing(picks),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Cut {
    Round(Rounding),
    Bevel(Bevel),
}

impl Cut {
    fn size(self) -> f64 {
        match self {
            Self::Round(rounding) => rounding.radius,
            Self::Bevel(bevel) => bevel.distances[0],
        }
    }

    fn touches(self) -> [Point2; 2] {
        match self {
            Self::Round(rounding) => rounding.touches,
            Self::Bevel(bevel) => bevel.touches,
        }
    }

    fn faceted(self, faceting: Faceting) -> Vec<Point2> {
        match self {
            Self::Round(rounding) => rounding.faceted(faceting),
            Self::Bevel(bevel) => bevel.touches.to_vec(),
        }
    }
}

#[derive(Clone, Debug)]
enum Size {
    Radius(Value),
    Chamfer(ChamferSize),
}

#[derive(Clone, Debug)]
enum Shown {
    Radius(f64),
    Chamfer(ChamferSize),
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum ChamferError {
    #[error(
        "Type a distance such as 5, two distances such as 5, 3, or a distance and an angle such \
         as 5 < 45"
    )]
    Forms,
    #[error(transparent)]
    Distance(patterning::PatternTextError),
    #[error(transparent)]
    Angle(patterning::PatternTextError),
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum FilletingError {
    #[error("{}: Choose the corner first.", .tool.label())]
    ChooseFirst { tool: Tool },
    #[error("{}: {error}.", .tool.label())]
    Fillet { tool: Tool, error: FilletError },
    #[error(transparent)]
    SketchGone(#[from] trimming::SketchGone),
    #[error(transparent)]
    Value(#[from] ValueError),
    #[error(transparent)]
    Chamfer(#[from] ChamferError),
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
enum LeftOutReason {
    #[error(transparent)]
    Fillet(#[from] FilletError),
    #[error("{label} meets no other selected line, arc, elliptical arc or spline at a corner")]
    Alone { curve: EntityId, label: String },
}

#[derive(Clone, Debug, PartialEq)]
struct LeftOut {
    count: usize,
    reason: LeftOutReason,
}

impl LeftOut {
    fn words(&self) -> String {
        format!(
            "{}: {}",
            count(
                self.count,
                "selected item left out",
                "selected items left out"
            ),
            self.reason
        )
    }
}

enum Working<'a> {
    Displayed(&'a Sketch),
    Joined(Arc<Sketch>),
}

impl Deref for Working<'_> {
    type Target = Sketch;

    fn deref(&self) -> &Sketch {
        match self {
            Self::Displayed(sketch) => sketch,
            Self::Joined(sketch) => sketch,
        }
    }
}

type Join = Result<(Arc<Sketch>, Vec<Corner>), FilletError>;

#[derive(Clone, Debug, PartialEq)]
enum JoinKey {
    Aim(Aim),
    Plan(Result<CrossingPlan, FilletError>),
}

impl JoinKey {
    fn of(sketch: &Sketch, aims: &[Aim]) -> Vec<Self> {
        aims.iter()
            .enumerate()
            .map(|(index, aim)| match aim {
                Aim::Crossing(picks) if index == 0 => Self::Plan(sketch.crossing_plan(*picks)),
                _ => Self::Aim(*aim),
            })
            .collect()
    }
}

#[derive(Clone, Debug)]
struct Joined {
    version: SketchVersion,
    keys: Vec<JoinKey>,
    outcome: Join,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Stub {
    Segment([Point2; 2]),
    Arc(ArcGeometry),
}

impl Stub {
    fn faceted(self, faceting: Faceting) -> Vec<Point2> {
        match self {
            Self::Segment(ends) => ends.to_vec(),
            Self::Arc(arc) => arc.faceted(faceting),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Filleting {
    cut: CornerCut,
    chosen: Option<Aim>,
    more: Vec<Aim>,
    left_out: Option<LeftOut>,
    hover: Option<Result<Aim, FilletError>>,
    add_hover: Option<Corner>,
    highlight: Option<Corner>,
    pending: Option<Pick>,
    under: Option<Pick>,
    at: Option<Point2>,
    pointer: Option<Point2>,
    typed: Option<f64>,
    typed_chamfer: Option<Result<ChamferSize, ChamferError>>,
    rounding: Option<Result<Vec<Cut>, FilletError>>,
    stubs: Vec<Stub>,
    joined: Option<Joined>,
    #[cfg(test)]
    joins: usize,
    last: Option<String>,
}

impl Filleting {
    pub fn new(cut: CornerCut, last: Option<String>) -> Self {
        Self {
            cut,
            last,
            ..Self::default()
        }
    }

    pub fn starting(
        sketch: &Sketch,
        selected: &[EntityId],
        cut: CornerCut,
        last: Option<String>,
    ) -> Self {
        let (corners, left_out) = gathered(sketch, selected);
        let mut corners = corners.into_iter();
        Self {
            cut,
            chosen: corners.next(),
            more: corners.collect(),
            left_out,
            last,
            ..Self::default()
        }
    }

    pub fn cut(&self) -> CornerCut {
        self.cut
    }

    pub fn last(&self) -> Option<&str> {
        self.last.as_deref()
    }

    pub fn field(&self) -> ValueField {
        self.cut.field()
    }

    pub fn sync(&mut self, sketch: &Sketch) {
        let still = |corner: &Corner| {
            sketch
                .corner_at(corner.point)
                .is_ok_and(|now| now.curves == corner.curves)
        };
        let aim_still = |aim: &Aim| match aim {
            Aim::Corner(corner) => still(corner),
            Aim::Crossing(picks) => picks.iter().all(|pick| sketch.entity(pick.curve).is_some()),
        };

        self.chosen = self.chosen.filter(aim_still);
        self.highlight = self.highlight.filter(still);
        self.pending = self
            .pending
            .filter(|pick| sketch.entity(pick.curve).is_some());
        self.more.retain(aim_still);

        if self.chosen.is_none() && !self.more.is_empty() {
            self.chosen = Some(self.more.remove(0));
        }
    }

    fn aims(&self) -> Vec<Aim> {
        let more = self.chosen.map(|_| self.more.clone()).unwrap_or_default();
        self.target().into_iter().chain(more).collect()
    }

    fn joined<'a>(
        &mut self,
        sketch: &'a Sketch,
        version: Option<SketchVersion>,
        aims: &[Aim],
    ) -> Result<(Working<'a>, Vec<Corner>), FilletError> {
        let corners: Option<Vec<Corner>> = aims.iter().map(|aim| aim.corner()).collect();

        if let Some(corners) = corners {
            return Ok((Working::Displayed(sketch), corners));
        }

        let keys = JoinKey::of(sketch, aims);
        let kept = self
            .joined
            .as_ref()
            .filter(|joined| Some(joined.version) == version && joined.keys == keys);

        let outcome = match kept {
            Some(joined) => joined.outcome.clone(),

            None => {
                #[cfg(test)]
                {
                    self.joins += 1;
                }

                let outcome = join(sketch, aims, &keys);

                self.joined = version.map(|version| Joined {
                    version,
                    keys,
                    outcome: outcome.clone(),
                });
                outcome
            }
        };
        outcome.map(|(working, corners)| (Working::Joined(working), corners))
    }

    fn hovered(
        &mut self,
        (sketch, version): (&Sketch, Option<SketchVersion>),
        screen: &impl Screen,
        pointer: Option<Pointer>,
    ) -> (Option<Result<Aim, FilletError>>, Option<Pick>) {
        let Some(pointer) = pointer.filter(|_| self.chosen.is_none()) else {
            return (None, None);
        };
        let corner = end_under(sketch, screen, pointer).map(|point| sketch.corner_at(point));

        if self.pending.is_none()
            && let Some(Ok(corner)) = corner
        {
            return (Some(Ok(Aim::Corner(corner))), None);
        }
        match (curve_under(sketch, screen, pointer), self.pending) {
            (Some(pick), Some(first)) if pick.curve != first.curve => {
                let aim = Aim::Crossing([first, pick]);
                let found = self.joined(sketch, version, &[aim]).map(|_| aim);
                (Some(found), None)
            }

            (Some(pick), _) => (None, Some(pick)),
            (None, Some(_)) => (None, None),
            (None, None) => (corner.map(|found| found.map(Aim::Corner)), None),
        }
    }

    pub fn hover(
        &mut self,
        sketch: &Sketch,
        version: Option<SketchVersion>,
        screen: &impl Screen,
        pointer: Option<Pointer>,
    ) {
        self.pointer = pointer.map(|pointer| pointer.sketch);
        (self.hover, self.under) = self.hovered((sketch, version), screen, pointer);
        self.add_hover = pointer
            .filter(|_| self.chosen.is_some())
            .and_then(|pointer| end_under(sketch, screen, pointer))
            .and_then(|point| sketch.corner_at(point).ok())
            .filter(|corner| {
                let candidate = Aim::Corner(*corner);
                !self.aims().iter().any(|known| same_aim(known, &candidate))
            });
        self.at = None;
        self.stubs.clear();

        let aims = self.aims();
        let (working, corners) = match self.joined(sketch, version, &aims) {
            Ok(prepared) => prepared,

            Err(error) => {
                self.rounding = self.chosen.map(|_| Err(error));
                return;
            }
        };

        self.at = corners.first().map(|corner| corner.position);

        let aim = corners
            .first()
            .filter(|_| self.chosen.is_some())
            .zip(self.pointer);
        let shown = match self.cut {
            CornerCut::Round => self
                .typed
                .or_else(|| {
                    aim.and_then(|(chosen, pointer)| working.radius_through(chosen, pointer))
                })
                .map(Shown::Radius),
            CornerCut::Chamfer => match &self.typed_chamfer {
                Some(Ok(size)) => Some(Shown::Chamfer(size.clone())),
                Some(Err(_)) => None,
                None => aim
                    .and_then(|(chosen, pointer)| working.distance_through(chosen, pointer))
                    .map(|distance| Shown::Chamfer(pointed(distance))),
            },
        };

        self.rounding = shown.filter(|_| !corners.is_empty()).map(|shown| {
            corners
                .iter()
                .map(|corner| match &shown {
                    Shown::Radius(radius) => working.rounding(corner, *radius).map(Cut::Round),
                    Shown::Chamfer(size) => working.bevel(corner, size).map(Cut::Bevel),
                })
                .collect()
        });

        if let Some(Ok(cuts)) = &self.rounding {
            self.stubs = corners
                .iter()
                .zip(cuts)
                .flat_map(|(corner, cut)| corner_stubs(&working, corner, cut.touches()))
                .collect();
        }
    }

    pub fn leave(&mut self) {
        self.pointer = None;
        self.hover = None;
        self.add_hover = None;

        if self.typed.is_none() && self.typed_chamfer.is_none() {
            self.rounding = None;
            self.stubs.clear();
        }
    }

    fn reused(&self, text: &str) -> String {
        match self.last.as_deref() {
            Some(last) if text.trim().is_empty() => last.to_owned(),
            _ => text.trim().to_owned(),
        }
    }

    pub fn show_text(&mut self, model: &Model, text: Option<&str>) {
        let text = text.map(|text| self.reused(text));
        match self.cut {
            CornerCut::Round => {
                self.typed = text
                    .and_then(|text| Value::typed(model, &text).ok())
                    .map(|value| value.millimetres);
            }

            CornerCut::Chamfer => {
                self.typed_chamfer = text
                    .filter(|text| !text.is_empty())
                    .map(|text| parse_chamfer(model, &text));
            }
        }
    }

    pub fn enter_text(
        &mut self,
        model: &Model,
        feature: FeatureId,
        text: &str,
    ) -> Result<Outcome, FilletingError> {
        let text = self.reused(text);
        let size = match self.cut {
            CornerCut::Round => Size::Radius(Value::typed(model, &text)?),
            CornerCut::Chamfer => Size::Chamfer(parse_chamfer(model, &text)?),
        };
        self.round(model, feature, size, text).map(Outcome::Apply)
    }

    fn target(&self) -> Option<Aim> {
        self.chosen
            .or(self.highlight.map(Aim::Corner))
            .or_else(|| self.hover.as_ref()?.as_ref().ok().copied())
    }

    pub fn preview(&self, faceting: Faceting) -> Preview {
        let mut preview = Preview {
            snap: self.at,
            ..Preview::default()
        };

        if let Some(Ok(cuts)) = &self.rounding {
            for cut in cuts {
                preview.curves.push(cut.faceted(faceting));
                preview.points.extend(cut.touches());
            }

            preview.removed = self
                .stubs
                .iter()
                .map(|stub| stub.faceted(faceting))
                .collect();
        }
        preview
    }

    pub fn highlighted_entities(&self) -> Vec<EntityId> {
        self.aims()
            .into_iter()
            .flat_map(Aim::curves)
            .chain(self.add_hover.into_iter().flat_map(|corner| corner.curves))
            .chain(self.pending.map(|pick| pick.curve))
            .collect()
    }

    pub fn label(&self, sketch: &Sketch, unit: Units) -> Option<String> {
        if let Some(corner) = self.add_hover {
            let [first, second] = corner.curves.map(|curve| sketch.entity_label(curve));

            return Some(format!(
                "Click to also {} the corner of {first} and {second}",
                self.cut.verb()
            ));
        }

        let aims = self.aims();
        let left_out = self.left_out.as_ref().map(LeftOut::words);
        let verb = capitalized(self.cut.verb());

        let subject = match (aims.as_slice(), &self.hover) {
            ([], Some(Err(error))) => return Some(capitalized(&error.to_string())),

            ([], _) => {
                return match (self.pending, self.under) {
                    (Some(first), _) => Some(format!(
                        "{verb} where {} meets the next line, arc, circle, elliptical arc or spline clicked",
                        sketch.entity_label(first.curve)
                    )),
                    (None, Some(under)) => Some(format!(
                        "Click {} and then a second line, arc, circle, elliptical arc or spline to {} where they meet",
                        sketch.entity_label(under.curve),
                        self.cut.verb()
                    )),
                    (None, None) => left_out.map(|words| capitalized(&words)),
                };
            }

            ([Aim::Corner(corner)], _) => {
                let [first, second] = corner.curves.map(|curve| sketch.entity_label(curve));
                format!("{verb} the corner of {first} and {second}")
            }

            ([Aim::Crossing(picks)], _) => {
                let [first, second] = picks.map(|pick| sketch.entity_label(pick.curve));
                format!("{verb} where {first} and {second} meet")
            }

            (many, _) => format!("{verb} {}", count(many.len(), "corner", "corners")),
        };
        let said = match &self.rounding {
            Some(Ok(cuts)) => match cuts.first() {
                Some(Cut::Round(rounding)) => format!(
                    "{subject} with a radius of {}",
                    length_text(unit, rounding.radius)
                ),
                Some(Cut::Bevel(bevel)) => format!("{subject} {}", bevel_words(unit, bevel)),
                None => subject,
            },
            Some(Err(error)) => capitalized(&error.to_string()),
            None => match &self.typed_chamfer {
                Some(Err(reason)) if self.cut == CornerCut::Chamfer => {
                    capitalized(&reason.to_string())
                }

                _ => subject,
            },
        };
        Some(match left_out.filter(|_| self.chosen.is_some()) {
            Some(words) => format!("{said}; {words}"),
            None => said,
        })
    }

    pub fn prompt(&self) -> Prompt {
        let them = if self.more.is_empty() { "it" } else { "them" };
        match (self.chosen.is_some(), self.cut, self.last.as_deref()) {
            (true, cut, Some(last)) => Prompt {
                text: match cut {
                    CornerCut::Round => RADIUS_PROMPT,
                    CornerCut::Chamfer => DISTANCE_PROMPT,
                },
                hint: Hint::Text(format!(
                    "{}   Enter: {} {them} with {last}, as last time   {CHOOSE_ANOTHER}",
                    cut.typing(),
                    cut.verb()
                )),
            },
            (true, CornerCut::Round, None) => Prompt {
                text: RADIUS_PROMPT,
                hint: Hint::Keys(RADIUS_KEYS),
            },
            (true, CornerCut::Chamfer, None) => Prompt {
                text: DISTANCE_PROMPT,
                hint: Hint::Keys(DISTANCE_KEYS),
            },
            (false, _, _) if self.pending.is_some() => Prompt {
                text: SECOND_CURVE_PROMPT,
                hint: Hint::Keys(SECOND_CURVE_KEYS),
            },
            (false, CornerCut::Round, _) => Prompt {
                text: CORNER_PROMPT,
                hint: Hint::Targets,
            },
            (false, CornerCut::Chamfer, _) => Prompt {
                text: CHAMFER_CORNER_PROMPT,
                hint: Hint::Targets,
            },
        }
    }

    pub fn click(&mut self, model: &Model, feature: FeatureId) -> Outcome {
        if self.chosen.is_some() {
            if let Some(corner) = self.add_hover.take() {
                self.choose(Aim::Corner(corner));
                return Outcome::Nothing;
            }

            return self.round_at_pointer(model, feature);
        }
        match (self.hover.clone(), self.under) {
            (Some(Ok(aim)), _) => {
                self.choose(aim);
                self.hover = None;
                self.pending = None;
                Outcome::Nothing
            }

            (Some(Err(error)), _) => Outcome::Refused(Refusal::Fillet {
                tool: self.cut.tool(),
                source: error,
            }),

            (None, Some(pick)) => {
                self.pending = match self.pending {
                    Some(first) if first.curve == pick.curve => None,
                    _ => Some(pick),
                };
                self.under = None;
                Outcome::Nothing
            }

            (None, None) => Outcome::Nothing,
        }
    }

    fn choose(&mut self, aim: Aim) {
        let known = |other: &Aim| same_aim(other, &aim);
        match self.chosen {
            None => {
                self.chosen = Some(aim);
                self.more.clear();
                self.left_out = None;
            }

            Some(chosen) if known(&chosen) => {}
            Some(_) if self.more.iter().any(known) => {}
            Some(_) => self.more.push(aim),
        }
    }

    pub fn begin_pull(&mut self) -> bool {
        if self.chosen.is_none()
            && let Some(Ok(aim @ Aim::Corner(_))) = self.hover.clone()
        {
            self.choose(aim);
        }
        self.chosen.is_some()
    }

    pub fn activate(&mut self, model: &Model, feature: FeatureId) -> Outcome {
        if let Some(corner) = self.highlight.take() {
            self.choose(Aim::Corner(corner));
            return Outcome::Nothing;
        }

        if self.chosen.is_none() {
            return Outcome::Nothing;
        }
        match self.last.clone() {
            Some(last) => self
                .enter_text(model, feature, &last)
                .unwrap_or_else(|error| Outcome::Refused(error.into())),
            None => self.round_at_pointer(model, feature),
        }
    }

    fn round_at_pointer(&mut self, model: &Model, feature: FeatureId) -> Outcome {
        let size = match &self.rounding {
            Some(Ok(cuts)) => cuts.first().map(|cut| cut.size()),

            Some(Err(error)) => {
                return Outcome::Refused(Refusal::Fillet {
                    tool: self.cut.tool(),
                    source: error.clone(),
                });
            }

            None => None,
        };
        let Some(value) = size.and_then(|size| Value::pointed(model, size)) else {
            return Outcome::Nothing;
        };
        let text = length_text(model.units(), value.millimetres);
        self.round(model, feature, Size::Radius(value), text).into()
    }

    fn round(
        &mut self,
        model: &Model,
        feature: FeatureId,
        size: Size,
        text: String,
    ) -> Result<Transaction, FilletingError> {
        let cut = self.cut;
        let aims = self.aims();

        if aims.is_empty() {
            return Err(FilletingError::ChooseFirst { tool: cut.tool() });
        }

        let label = match (cut, aims.len()) {
            (CornerCut::Round, 1) => TRANSACTION,
            (CornerCut::Round, _) => CORNERS_TRANSACTION,
            (CornerCut::Chamfer, 1) => CHAMFER_TRANSACTION,
            (CornerCut::Chamfer, _) => CHAMFER_CORNERS_TRANSACTION,
        };
        let refused = |error: FilletError| FilletingError::Fillet {
            tool: cut.tool(),
            error,
        };

        let rounded = trimming::reshape(model, feature, label.to_owned(), |sketch| {
            for aim in &aims {
                let current = aim.found_in(sketch).map_err(refused)?;

                match (cut, &size) {
                    (CornerCut::Round, Size::Radius(value)) => sketch
                        .fillet(&current, value.millimetres, value.expression.clone())
                        .map(|_| ()),

                    (CornerCut::Chamfer, Size::Radius(value)) => {
                        sketch.chamfer(&current, &equal(value)).map(|_| ())
                    }

                    (_, Size::Chamfer(size)) => sketch.chamfer(&current, size).map(|_| ()),
                }
                .map_err(refused)?;
            }
            Ok::<_, FilletingError>(())
        })?;

        self.chosen = None;
        self.more.clear();
        self.left_out = None;
        self.highlight = None;
        self.pending = None;
        self.rounding = None;
        self.stubs.clear();
        self.add_hover = None;
        self.typed_chamfer = None;
        self.last = Some(text);
        Ok(rounded)
    }

    pub fn steppable(&self, sketch: &Sketch) -> Result<(), StepError> {
        let curves = sketch
            .entities()
            .filter(|(_, entity)| {
                matches!(
                    entity,
                    Entity::Line { .. }
                        | Entity::Arc { .. }
                        | Entity::EllipticalArc { .. }
                        | Entity::Spline { .. }
                )
            })
            .take(2)
            .count();
        if curves == 2 {
            Ok(())
        } else {
            Err(StepError::NothingToRound)
        }
    }

    pub fn step(&mut self, sketch: &Sketch, step: isize) {
        let corners = sketch.fillet_corners();
        let count = corners.len() as isize;

        if count == 0 {
            return;
        }

        let current = self
            .highlight
            .or(self.chosen.and_then(Aim::corner))
            .and_then(|aim| {
                corners.iter().position(|corner| {
                    corner.curves == aim.curves && corner.position == aim.position
                })
            });
        let next = match current {
            Some(index) => (index as isize + step).rem_euclid(count),
            None if step < 0 => count - 1,
            None => 0,
        };

        self.highlight = usize::try_from(next)
            .ok()
            .and_then(|next| corners.get(next).copied());
    }

    pub fn highlight_needed(&self) -> Result<(), HighlightNeeded> {
        match self.highlight {
            Some(_) => Ok(()),
            None => Err(HighlightNeeded::Corner),
        }
    }

    pub fn clear_highlight(&mut self) {
        self.highlight = None;
    }

    pub fn can_back_out(&self) -> bool {
        self.highlight.is_some() || self.chosen.is_some() || self.pending.is_some()
    }

    pub fn back_out(&mut self) {
        if self.highlight.take().is_none()
            && self.pending.take().is_none()
            && self.chosen.take().is_some()
        {
            self.more.clear();
            self.left_out = None;
            self.rounding = None;
            self.stubs.clear();
            self.add_hover = None;
        }
    }
}

fn corner_stubs(sketch: &Sketch, corner: &Corner, touches: [Point2; 2]) -> Vec<Stub> {
    corner
        .curves
        .into_iter()
        .zip(touches)
        .filter_map(|(curve, touch)| {
            if touch.distance(corner.position) <= SAME_CORNER {
                return None;
            }

            if let Some(Entity::Arc { center, .. }) = sketch.entity(curve)
                && let Some(center) = sketch.point(*center)
            {
                let from = touch - center;
                let to = corner.position - center;

                let (start, end) = if Vector2::perp_dot(from, to) >= 0.0 {
                    (touch, corner.position)
                } else {
                    (corner.position, touch)
                };

                return Some(Stub::Arc(ArcGeometry::from_points(center, start, end)));
            }
            Some(Stub::Segment([touch, corner.position]))
        })
        .collect()
}

fn same_corner(first: &Corner, second: &Corner) -> bool {
    let mut one = first.curves;
    let mut other = second.curves;

    one.sort();
    other.sort();
    one == other && first.position.distance(second.position) <= SAME_CORNER
}

fn same_aim(first: &Aim, second: &Aim) -> bool {
    match (first, second) {
        (Aim::Corner(one), Aim::Corner(other)) => same_corner(one, other),

        (Aim::Crossing(_), Aim::Crossing(_)) => {
            let mut one = first.curves();
            let mut other = second.curves();

            one.sort();
            other.sort();
            one == other
        }

        (Aim::Corner(_), Aim::Crossing(_)) | (Aim::Crossing(_), Aim::Corner(_)) => false,
    }
}

fn join(sketch: &Sketch, aims: &[Aim], keys: &[JoinKey]) -> Join {
    if let Some(JoinKey::Plan(Err(error))) = keys.first() {
        return Err(error.clone());
    }

    let mut working = sketch.clone();

    let corners = aims
        .iter()
        .zip(keys)
        .map(|(aim, key)| match key {
            JoinKey::Plan(plan) => working.join_planned(plan.as_ref().map_err(Clone::clone)?),
            JoinKey::Aim(_) => aim.found_in(&mut working),
        })
        .collect::<Result<Vec<Corner>, FilletError>>()?;
    Ok((Arc::new(working), corners))
}

fn curve_under(sketch: &Sketch, screen: &impl Screen, pointer: Pointer) -> Option<Pick> {
    trimming::curve_under(sketch, screen, pointer)
        .filter(|(curve, _)| {
            matches!(
                sketch.entity(*curve),
                Some(
                    Entity::Line { .. }
                        | Entity::Arc { .. }
                        | Entity::Circle { .. }
                        | Entity::EllipticalArc { .. }
                        | Entity::Spline { .. }
                )
            )
        })
        .map(|(curve, near)| Pick { curve, near })
}

fn gathered(sketch: &Sketch, selected: &[EntityId]) -> (Vec<Aim>, Option<LeftOut>) {
    let mut corners: Vec<Corner> = Vec::new();
    let mut refused: Vec<LeftOutReason> = Vec::new();
    let mut take = |corner: Corner| {
        if !corners.iter().any(|known| same_corner(known, &corner)) {
            corners.push(corner);
        }
    };
    let (points, curves): (Vec<EntityId>, Vec<EntityId>) = selected
        .iter()
        .copied()
        .partition(|entity| sketch.point(*entity).is_some());

    for point in points {
        match sketch.corner_at(point) {
            Ok(corner) => take(corner),
            Err(error) => refused.push(error.into()),
        }
    }

    sketch
        .fillet_corners()
        .into_iter()
        .filter(|corner| corner.curves.iter().all(|curve| curves.contains(curve)))
        .for_each(&mut take);

    let lonely: Vec<EntityId> = curves
        .into_iter()
        .filter(|curve| !corners.iter().any(|corner| corner.curves.contains(curve)))
        .collect();
    let mut aims: Vec<Aim> = corners.into_iter().map(Aim::Corner).collect();

    match lonely.as_slice() {
        [first, second] => match crossing(sketch, *first, *second) {
            Ok(aim) => aims.push(aim),
            Err(error) => refused.push(error.into()),
        },

        _ => {
            for curve in lonely {
                refused.push(LeftOutReason::Alone {
                    curve,
                    label: sketch.entity_label(curve),
                });
            }
        }
    }

    let left_out = refused.first().map(|reason| LeftOut {
        count: refused.len(),
        reason: reason.clone(),
    });
    (aims, left_out)
}

fn crossing(sketch: &Sketch, first: EntityId, second: EntityId) -> Result<Aim, FilletError> {
    let aim = Aim::Crossing(sketch.crossing_picks(first, second)?);

    aim.found_in(&mut sketch.clone())?;
    Ok(aim)
}

fn end_under(sketch: &Sketch, screen: &impl Screen, pointer: Pointer) -> Option<EntityId> {
    sketch
        .entities()
        .flat_map(|(_, entity)| match entity {
            Entity::Line { start, end }
            | Entity::Arc { start, end, .. }
            | Entity::EllipticalArc { start, end, .. } => vec![*start, *end],
            spline @ Entity::Spline { .. } => spline
                .spline_ends()
                .map_or_else(Vec::new, |(first, last)| vec![first, last]),
            Entity::Point(_) | Entity::Circle { .. } | Entity::Ellipse { .. } => Vec::new(),
        })
        .filter_map(|point| {
            let offset = screen
                .to_screen(sketch.point(point)?)?
                .distance(pointer.screen);
            (offset <= snap::POINT_TOLERANCE).then_some((offset, point))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, point)| point)
}

fn equal(value: &Value) -> ChamferSize {
    ChamferSize::Equal(Dimensioned {
        expression: value.expression.clone(),
        value: value.millimetres,
    })
}

fn pointed(millimetres: f64) -> ChamferSize {
    ChamferSize::Equal(Dimensioned {
        expression: Expression::Measure(millimetres, Unit::Millimetre),
        value: millimetres,
    })
}

fn bevel_words(unit: Units, bevel: &Bevel) -> String {
    let [first, second] = bevel.distances.map(|distance| length_text(unit, distance));
    if first == second {
        format!("{first} from it on each side")
    } else {
        format!("{first} from it on the first and {second} on the second")
    }
}

fn parse_chamfer(model: &Model, text: &str) -> Result<ChamferSize, ChamferError> {
    let distance = |term: &str| {
        patterning::quantity(model, term, LENGTH, "distance").map_err(ChamferError::Distance)
    };
    let terms = typed_point::coordinates(text);
    match terms.as_slice() {
        [term] => match typed_point::polar(term).as_slice() {
            [only] => Ok(ChamferSize::Equal(distance(only)?)),
            [only, angle] => Ok(ChamferSize::DistanceAndAngle {
                distance: distance(only)?,
                angle: patterning::degrees(model, angle).map_err(ChamferError::Angle)?,
            }),
            _ => Err(ChamferError::Forms),
        },

        [first, second] => {
            let plain = |term: &&str| typed_point::polar(term).len() == 1;

            if !(plain(first) && plain(second)) {
                return Err(ChamferError::Forms);
            }
            Ok(ChamferSize::Distances {
                first: distance(first)?,
                second: distance(second)?,
            })
        }

        _ => Err(ChamferError::Forms),
    }
}

#[cfg(test)]
mod tests {
    use caditor_document::FeatureId;
    use caditor_geometry::{Plane, Vector2};

    use super::*;

    struct Flat;

    impl Screen for Flat {
        fn to_screen(&self, point: Point2) -> Option<Vector2> {
            Some(Vector2::new(point.x, point.y))
        }
    }

    fn pointer(x: f64, y: f64) -> Option<Pointer> {
        Some(Pointer {
            screen: Vector2::new(x, y),
            sketch: Point2::new(x, y),
        })
    }

    fn version(revision: u64) -> Option<SketchVersion> {
        Some(SketchVersion {
            feature: FeatureId::from_raw(1),
            revision,
            evaluation: 0,
            sketches: 0,
        })
    }

    fn crossed() -> (Sketch, Filleting) {
        let mut sketch = Sketch::new(Plane::XY);

        let across = sketch.add_line(Point2::new(-50.0, 0.0), Point2::new(50.0, 0.0));

        sketch.add_line(Point2::new(0.0, -50.0), Point2::new(0.0, 50.0));

        let mut filleting = Filleting::new(CornerCut::Round, None);

        filleting.pending = Some(Pick {
            curve: across,
            near: Point2::new(-30.0, 0.0),
        });
        (sketch, filleting)
    }

    #[test]
    fn a_crossing_is_joined_once_for_a_frame_and_again_only_when_the_sketch_or_the_aim_changes() {
        let (sketch, mut filleting) = crossed();

        filleting.hover(&sketch, version(1), &Flat, pointer(0.0, 30.0));

        assert!(matches!(filleting.hover, Some(Ok(Aim::Crossing(_)))));
        assert_eq!(filleting.joins, 1);

        filleting.hover(&sketch, version(1), &Flat, pointer(0.0, 30.0));

        assert_eq!(filleting.joins, 1);

        filleting.hover(&sketch, version(2), &Flat, pointer(0.0, 30.0));

        assert_eq!(filleting.joins, 2);

        filleting.hover(&sketch, version(2), &Flat, pointer(0.0, -30.0));

        assert_eq!(filleting.joins, 3);

        filleting.hover(&sketch, None, &Flat, pointer(0.0, -30.0));
        filleting.hover(&sketch, None, &Flat, pointer(0.0, -30.0));

        assert_eq!(filleting.joins, 7);
    }

    #[test]
    fn moving_along_the_second_curve_joins_again_only_when_the_kept_side_changes() {
        let (sketch, mut filleting) = crossed();

        for along in [30.0, 25.0, 20.0, 12.0, 4.0] {
            filleting.hover(&sketch, version(1), &Flat, pointer(0.0, along));

            assert!(matches!(filleting.hover, Some(Ok(Aim::Crossing(_)))));
        }

        assert_eq!(filleting.joins, 1);

        filleting.hover(&sketch, version(1), &Flat, pointer(0.0, -20.0));
        filleting.hover(&sketch, version(1), &Flat, pointer(0.0, -35.0));

        assert_eq!(filleting.joins, 2);
    }

    #[test]
    fn dragging_the_radius_of_a_chosen_crossing_joins_the_sketch_once() {
        let (sketch, mut filleting) = crossed();

        filleting.hover(&sketch, version(1), &Flat, pointer(0.0, 30.0));

        let Some(Ok(aim)) = filleting.hover else {
            panic!("the two lines cross");
        };

        filleting.choose(aim);

        for step in 0..5 {
            let along = 2.0 + f64::from(step);

            filleting.hover(&sketch, version(1), &Flat, pointer(-along, along));

            assert!(matches!(filleting.rounding, Some(Ok(_))));
        }

        assert_eq!(filleting.joins, 1);
    }
}
