use std::fmt::Display;

use caditor_expression::{Dimension, EvalError, Expression};
use caditor_geometry::{Point2, Vector2};
use caditor_sketch::MAX_LENGTH;
use egui::{
    Align, Align2, Area, Event, Frame, Id, Key, Label, Margin, Order, Pos2, Rect, RichText, Sense,
    TextEdit,
    text::{CCursor, CCursorRange},
    text_edit::TextEditState,
};

use crate::{
    appearance::{self, SPACE_M, SPACE_SM},
    canvas, completion,
    field::{self, Assist, Expected, ExpressionError},
    icons,
    model::Model,
    size_steps::SizeSteps,
    sketch_drag::Transform,
    widgets,
};

pub const FIELD_LABEL: &str = "Place point";
pub const MOVE_LABEL: &str = "Move to";
pub const POINT_PLACEHOLDER: &str = "x, y  or  length < angle";
pub const SIZE_LABEL: &str = "Rectangle size";
pub const SIZE_PLACEHOLDER: &str = "width x height";
pub const WAITING_HINT: &str = "Still waiting: click the field or type to carry on   Esc: clear it";
pub const WAITING_FIELD_HINT: &str = "Still waiting: click the field to carry on   Esc: clear it";
const FIELD_WIDTH: f32 = 180.0;
const FRAME_MARGIN: Margin = appearance::margin(SPACE_M, SPACE_SM);
const HINT_GAP: f32 = SPACE_SM;
const RELATIVE_MARK: char = '@';
const VALUE_MARK: char = '=';
const SEPARATORS: [char; 2] = [',', ';'];
const POLAR_MARK: char = '<';
const SIZE_MARKS: [char; 3] = ['x', 'X', '×'];
const LENGTH: Expected = Expected {
    dimension: Some(Dimension::LENGTH),
    non_negative: false,
};
const ANGLE: Expected = Expected {
    dimension: Some(Dimension::ANGLE),
    non_negative: false,
};
const SIDES_WORDS: [&str; 2] = ["sides", "side"];
const DEGREE_WORDS: [&str; 2] = ["degrees", "degree"];
const RHO_WORD: &str = "rho";
const RHO: Part = Part {
    label: "rho",
    noun: "rho",
    expected: Expected {
        dimension: Some(Dimension::NONE),
        non_negative: true,
    },
};
const FULL_TURN_DEGREES: f64 = 360.0;
const FORMS: &str = "Type x, y such as 10, 20, or a length and an angle such as 25 < 30";
const LENGTH_LOCK_NEEDS_A_POINT: &str = "A length held with < sets the distance from the last placed point: place a point first, \
     or type length < angle";
const LENGTH_LOCK_ABOVE_ZERO: &str = "A held length must be above zero";
const HEADING_NEEDS_A_POINT: &str = "An angle alone sets the direction from the last placed point: place a point first, or type \
     length < angle";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WidthTarget {
    Perpendicular {
        origin: Point2,
        across: Vector2,
        scale: f64,
    },
    Radial {
        center: Point2,
        radius: f64,
        scale: f64,
    },
}

impl WidthTarget {
    pub fn in_steps(self, position: Point2, steps: &SizeSteps) -> Point2 {
        match self {
            Self::Perpendicular {
                origin,
                across,
                scale,
            } => {
                let offset = across.dot(position - origin);
                let rounded = steps.rounded(offset.abs() / scale) * scale;

                position + across * (offset.signum() * (rounded - offset.abs()))
            }

            Self::Radial {
                center,
                radius,
                scale,
            } => {
                let reach = position.distance(center);
                let Some(direction) = (position - center).try_normalize() else {
                    return position;
                };
                let beyond = reach - radius;
                let rounded = steps.rounded(beyond.abs() / scale) * scale;

                center + direction * (radius + beyond.signum() * rounded).max(0.0)
            }
        }
    }

    fn origin(self) -> Point2 {
        match self {
            Self::Perpendicular { origin, .. } => origin,
            Self::Radial { center, .. } => center,
        }
    }

    fn place(self, toward: Option<Point2>, length: f64) -> Result<Point2, TypedPointError> {
        let toward = toward.ok_or(TypedPointError::NoDirection)?;
        match self {
            Self::Perpendicular {
                origin,
                across,
                scale,
            } => {
                let side = if across.dot(toward - origin) < 0.0 {
                    -1.0
                } else {
                    1.0
                };
                Ok(origin + across * (side * length * scale))
            }

            Self::Radial {
                center,
                radius,
                scale,
            } => {
                let direction = (toward - center)
                    .try_normalize()
                    .ok_or(TypedPointError::NoDirection)?;
                let sign = if toward.distance(center) < radius {
                    -1.0
                } else {
                    1.0
                };
                let reach = (radius + sign * length * scale).max(0.0);
                Ok(center + direction * reach)
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SizeTarget {
    pub from: Point2,
    pub share: f64,
}

impl SizeTarget {
    fn place(self, toward: Option<Point2>, width: f64, height: f64) -> Point2 {
        let heading = toward.map_or(Vector2::ONE, |toward| toward - self.from);
        let side = |along: f64| if along < 0.0 { -1.0 } else { 1.0 };

        self.from
            + Vector2::new(
                side(heading.x) * width * self.share,
                side(heading.y) * height * self.share,
            )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Reach {
    #[default]
    OneWay,
    BothWays,
}

impl Reach {
    fn share(self) -> f64 {
        match self {
            Self::OneWay => 1.0,
            Self::BothWays => 0.5,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct From {
    pub last: Option<Point2>,
    pub toward: Option<Point2>,
    pub width: Option<WidthTarget>,
    pub size: Option<SizeTarget>,
    pub reach: Reach,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Resume {
    #[default]
    Typing,
    Field,
}

impl Resume {
    fn waiting_hint(self) -> &'static str {
        match self {
            Self::Typing => WAITING_HINT,
            Self::Field => WAITING_FIELD_HINT,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TypedPoint {
    text: Option<String>,
    error: Option<String>,
    focus_pending: bool,
    waiting: bool,
    left_by_click: bool,
    resume: Resume,
}

pub struct Typed {
    pub text: String,
    pub entered: String,
}

impl Typed {
    pub fn of(entered: &str) -> Self {
        let entered = entered.trim().to_owned();
        Self {
            text: value_text(&entered).to_owned(),
            entered,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Heading {
    pub degrees: f64,
    pub dimension: Option<TypedDimension>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LengthLock {
    pub length: f64,
    pub dimension: Option<TypedDimension>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Measured {
    Across,
    Up,
    Length,
    Angle,
    Width,
    Height,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TypedDimension {
    pub measured: Measured,
    pub from: Option<Point2>,
    pub value: Expression,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub position: Point2,
    pub dimensions: Vec<TypedDimension>,
}

struct TypedValue {
    measured: Measured,
    expression: Expression,
    value: f64,
}

impl TypedValue {
    fn dimension(self, from: Option<Point2>) -> Option<TypedDimension> {
        let value = match self.measured {
            Measured::Angle if self.value > 0.0 && self.value < FULL_TURN_DEGREES => {
                self.expression
            }

            Measured::Angle => return None,

            Measured::Across
            | Measured::Up
            | Measured::Length
            | Measured::Width
            | Measured::Height
                if self.value == 0.0 =>
            {
                return None;
            }

            Measured::Across
            | Measured::Up
            | Measured::Length
            | Measured::Width
            | Measured::Height => magnitude(self.expression, self.value),
        };
        Some(TypedDimension {
            measured: self.measured,
            from,
            value,
        })
    }
}

fn magnitude(expression: Expression, value: f64) -> Expression {
    if value >= 0.0 {
        return expression;
    }
    match expression {
        Expression::Negate(inner) => *inner,
        other => Expression::Negate(Box::new(other)),
    }
}

pub fn sides(text: &str) -> Option<usize> {
    counted(text, &SIDES_WORDS)
}

pub fn degree(text: &str) -> Option<usize> {
    counted(text, &DEGREE_WORDS)
}

fn counted(text: &str, words: &[&str]) -> Option<usize> {
    let text = text.trim().to_lowercase();
    let count = words
        .iter()
        .find_map(|word| text.strip_suffix(word))?
        .trim_end();
    let digits = !count.is_empty() && count.chars().all(|digit| digit.is_ascii_digit());
    digits.then(|| count.parse().unwrap_or(usize::MAX))
}

pub fn rho(model: &Model, text: &str) -> Option<Result<(f64, Expression), TypedValueError>> {
    let trimmed = text.trim();
    let split = trimmed.len().checked_sub(RHO_WORD.len())?;

    let (value, word) = (trimmed.get(..split)?, trimmed.get(split..)?);

    let separate = value.ends_with(|last: char| last.is_whitespace() || last == ')');

    if !word.eq_ignore_ascii_case(RHO_WORD) || !separate {
        return None;
    }
    Some(
        typed_value(model, value, RHO, Measured::Angle)
            .map(|typed| (typed.value, typed.expression)),
    )
}

fn starts_a_point(text: &str) -> bool {
    text.chars().next().is_some_and(|first| {
        first.is_ascii_digit()
            || matches!(
                first,
                '-' | '.' | '(' | RELATIVE_MARK | VALUE_MARK | POLAR_MARK
            )
    })
}

pub fn value_text(text: &str) -> &str {
    let text = text.trim();
    text.strip_prefix(VALUE_MARK).map_or(text, str::trim_start)
}

fn resumed(kept: &str, typed: &str) -> String {
    let typed = match kept.is_empty() {
        true => typed,
        false => typed.strip_prefix(VALUE_MARK).unwrap_or(typed),
    };
    format!("{kept}{typed}")
}

fn split_top_level(text: &str, separates: impl Fn(char, Option<char>) -> bool) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0_usize;
    let mut start = 0;
    let mut characters = text.char_indices().peekable();

    while let Some((index, character)) = characters.next() {
        let next = characters.peek().map(|(_, next)| *next);
        match character {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),

            separator if depth == 0 && separates(separator, next) => {
                parts.push(text.get(start..index).unwrap_or_default());
                start = index + separator.len_utf8();
            }

            _ => {}
        }
    }

    parts.push(text.get(start..).unwrap_or_default());
    parts
}

pub(crate) fn coordinates(text: &str) -> Vec<&str> {
    split_top_level(text, |character, _| SEPARATORS.contains(&character))
}

pub(crate) fn polar(text: &str) -> Vec<&str> {
    split_top_level(text, |character, next| {
        character == POLAR_MARK && next != Some('=')
    })
}

impl TypedPoint {
    pub fn is_open(&self) -> bool {
        self.text.is_some()
    }

    pub fn is_waiting(&self) -> bool {
        self.is_open() && self.waiting
    }

    pub fn is_typing(&self) -> bool {
        self.is_open() && !self.waiting
    }

    pub fn open_or_resume(&mut self) {
        if self.is_waiting() {
            self.waiting = false;
            self.focus_pending = true;
        } else {
            self.open();
        }
    }

    pub fn resume_by(&mut self, resume: Resume) {
        self.resume = resume;
    }

    pub fn close(&mut self) {
        *self = Self::default();
    }

    pub fn open(&mut self) {
        self.text = Some(String::new());
        self.error = None;
        self.focus_pending = true;
        self.waiting = false;
    }

    pub fn open_with(&mut self, text: String, error: impl Display) {
        self.text = Some(text);
        self.error = Some(error.to_string());
        self.focus_pending = true;
        self.waiting = false;
    }

    pub fn typing_text(&self) -> Option<&str> {
        self.text
            .as_deref()
            .filter(|_| !self.waiting)
            .map(value_text)
    }

    pub fn take_left_by_click(&mut self) -> Option<Typed> {
        if !std::mem::take(&mut self.left_by_click) {
            return None;
        }
        self.text.as_deref().filter(|_| self.waiting).map(Typed::of)
    }

    pub fn open_from_typing(&mut self, ctx: &egui::Context) {
        if self.is_typing() {
            return;
        }

        let typed = ctx.input_mut(|input| {
            let first = input.events.iter().find_map(|event| match event {
                Event::Text(text) => Some(text.clone()),
                _ => None,
            })?;

            if !starts_a_point(&first) {
                return None;
            }

            let mut text = String::new();

            input.events.retain(|event| match event {
                Event::Text(typed) => {
                    text.push_str(typed);
                    false
                }

                _ => true,
            });
            Some(text)
        });

        if let Some(typed) = typed {
            let kept = self.text.take().unwrap_or_default();

            self.text = Some(resumed(&kept, &typed));
            self.error = None;
            self.focus_pending = true;
            self.waiting = false;
        }
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        model: &Model,
        (bounds, anchor): (Rect, Pos2),
        label: &str,
        hint: &str,
        placeholder: &str,
    ) -> Option<Typed> {
        self.left_by_click = false;

        let text = self.text.as_mut()?;
        let id = Id::unique("typed-point");

        if self.focus_pending {
            let mut state = TextEditState::load(ctx, id).unwrap_or_default();
            let end = CCursor::new(text.chars().count());

            state.cursor.set_char_range(Some(CCursorRange::one(end)));
            state.store(ctx, id);
        }

        let error = self.error.clone();
        let waiting = self.waiting && !self.focus_pending;
        let (label_color, hint) = match waiting {
            true => (canvas::chrome(ctx).muted, self.resume.waiting_hint()),
            false => (canvas::chrome(ctx).text, hint),
        };
        let inner_width = (bounds.width() - FRAME_MARGIN.sum().x).max(FIELD_WIDTH);
        let mut held = false;
        let mut assisted = false;

        let response = Area::new(id.with("area"))
            .order(Order::Foreground)
            .pivot(Align2::CENTER_TOP)
            .fixed_pos(anchor)
            .constrain_to(bounds)
            .show(ctx, |ui| {
                canvas_frame(ctx).show(ui, |ui| {
                    ui.set_max_width(inner_width);

                    let assist = Assist::begin(ui, id, text, !waiting);
                    let popup_open = assist.popup_open;

                    assisted = assist.changed;

                    let preview = (!waiting).then(|| live_preview(model, text)).flatten();
                    let field = ui
                        .horizontal(|ui| {
                            canvas_text(ui, label, label_color);

                            let field = widgets::text_field(ui, |ui| {
                                let field = TextEdit::singleline(text)
                                    .id(id)
                                    .desired_width(FIELD_WIDTH)
                                    .hint_text(placeholder)
                                    .event_filter(completion::filter(popup_open));
                                ui.add(match waiting {
                                    true => field.text_color(appearance::tokens(ui).text_muted),
                                    false => field,
                                })
                            });

                            if let Some(preview) = &preview {
                                canvas_text(ui, preview, canvas::chrome(ui.ctx()).muted);
                            }
                            field
                        })
                        .inner;

                    held = assist.finish(ui, &field, text);
                    ui.add_space(HINT_GAP);

                    let hints = canvas::Hints::bare(
                        ui.painter(),
                        &canvas::HintList::parsed(hint),
                        inner_width,
                        Align::Min,
                    );
                    let (rect, _) = ui.allocate_exact_size(hints.size(), Sense::hover());

                    hints.paint(ui.painter(), rect.min);
                    field
                })
            });

        if let Some(error) = &error {
            Area::new(id.with("error"))
                .order(Order::Foreground)
                .pivot(Align2::CENTER_TOP)
                .fixed_pos(response.response.rect.center_bottom())
                .constrain_to(bounds)
                .show(ctx, |ui| {
                    canvas_frame(ctx).show(ui, |ui| {
                        ui.set_max_width(inner_width);
                        ui.horizontal(|ui| {
                            let failed = canvas::chrome(ui.ctx()).error;

                            widgets::icon_label(ui, icons::FAILED, failed);
                            canvas_text(ui, error, failed);
                        });
                    });
                });
        }

        let field = response.inner.inner;

        if self.focus_pending {
            field.request_focus();
            self.focus_pending = false;
        }

        if field.changed() || assisted {
            self.error = None;
        }

        if field.has_focus() || held {
            self.waiting = false;
        }

        if held || !field.lost_focus() {
            return None;
        }

        let (entered, escaped) = ctx.input(|input| {
            (
                input.key_pressed(Key::Enter),
                input.key_pressed(Key::Escape),
            )
        });

        if escaped {
            self.close();
            return None;
        }

        if entered {
            let typed = Typed::of(text);

            self.close();
            return Some(typed);
        }

        self.waiting = true;
        self.left_by_click = ctx.input(|input| input.pointer.any_click());
        None
    }
}

fn has_formula(text: &str) -> bool {
    let trimmed = text.trim();
    let without_sign = trimmed.strip_prefix('-').unwrap_or(trimmed);
    without_sign.chars().any(|character| {
        character.is_alphabetic() || matches!(character, '_' | '+' | '-' | '*' | '/' | '(')
    })
}

fn live_preview(model: &Model, raw: &str) -> Option<String> {
    let text = value_text(raw);
    let body = text.strip_prefix(RELATIVE_MARK).unwrap_or(text).trim();

    if body.is_empty() || !has_formula(body) {
        return None;
    }

    if coordinates(body).len() > 1 || polar(body).len() > 1 {
        return None;
    }

    if sides(body).is_some() || degree(body).is_some() || rho(model, body).is_some() {
        return None;
    }

    let parsed = model.document().parse(body).ok()?;
    let evaluated = model.parameters().evaluate_expression(&parsed).ok()?;
    Some(format!("= {}", model.units().show(evaluated)))
}

fn canvas_frame(ctx: &egui::Context) -> Frame {
    Frame::new()
        .fill(canvas::chrome(ctx).panel)
        .corner_radius(canvas::RADIUS)
        .inner_margin(FRAME_MARGIN)
}

fn canvas_text(ui: &mut egui::Ui, text: &str, color: egui::Color32) {
    ui.add(Label::new(RichText::new(text).font(canvas::body()).color(color)).selectable(false));
}

struct Part {
    label: &'static str,
    noun: &'static str,
    expected: Expected,
}

const X: Part = Part {
    label: "x",
    noun: "x coordinate",
    expected: LENGTH,
};
const Y: Part = Part {
    label: "y",
    noun: "y coordinate",
    expected: LENGTH,
};
const DISTANCE: Part = Part {
    label: "length",
    noun: "length",
    expected: LENGTH,
};
const WIDTH: Part = Part {
    label: "width",
    noun: "width",
    expected: LENGTH,
};
const HEIGHT: Part = Part {
    label: "height",
    noun: "height",
    expected: LENGTH,
};
const DIRECTION: Part = Part {
    label: "angle",
    noun: "angle",
    expected: ANGLE,
};

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum TypedValueError {
    #[error("The {noun} is missing")]
    Missing { noun: &'static str },
    #[error("{label}: {source}")]
    Expression {
        label: &'static str,
        source: ExpressionError,
    },
    #[error("{label}: {}", field::sentence(&.source.to_string()))]
    Unevaluable {
        label: &'static str,
        source: EvalError,
    },
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum TypedPointError {
    #[error(transparent)]
    Value(#[from] TypedValueError),
    #[error("{}", FORMS)]
    Forms,
    #[error("{FORMS}; a length alone needs a placed point to measure from")]
    LengthNeedsPlacedPoint,
    #[error("Point the way the length should go, or type length < angle")]
    NoDirection,
    #[error("Keep the point within {} m of the sketch's origin", .limit / 1_000.0)]
    PointTooFar { limit: f64 },
    #[error("{}", HEADING_NEEDS_A_POINT)]
    HeadingNeedsPoint,
    #[error("{}", LENGTH_LOCK_NEEDS_A_POINT)]
    LengthLockNeedsPoint,
    #[error("{}", LENGTH_LOCK_ABOVE_ZERO)]
    LengthLockNotPositive,
    #[error("Keep the length within {} m", .limit / 1_000.0)]
    LengthTooLong { limit: f64 },
    #[error("A rectangle needs a width and a height other than zero, such as 40 x 25")]
    SizeIsZero,
}

fn typed_value(
    model: &Model,
    text: &str,
    part: Part,
    measured: Measured,
) -> Result<TypedValue, TypedValueError> {
    let Part {
        label,
        noun,
        expected,
    } = part;
    let text = text.trim();

    if text.is_empty() {
        return Err(TypedValueError::Missing { noun });
    }

    let expression = field::parse_expression(
        model.document(),
        model.parameters(),
        text,
        expected,
        model.units(),
    )
    .map_err(|source| TypedValueError::Expression { label, source })?;
    let dimension = expected.dimension.unwrap_or(Dimension::NONE);

    let value = expression
        .evaluate_as(dimension, &|id| model.parameters().value(id))
        .map_err(|source| TypedValueError::Unevaluable { label, source })?;
    Ok(TypedValue {
        measured,
        expression,
        value,
    })
}

fn offset(
    model: &Model,
    text: &str,
    from: From,
    share: f64,
) -> Result<(Vector2, Vec<TypedValue>), TypedPointError> {
    let coordinates = coordinates(text);
    let polar = polar(text);
    match (coordinates.as_slice(), polar.as_slice()) {
        ([x, y], [_]) => {
            let x = typed_value(model, x, X, Measured::Across)?;
            let y = typed_value(model, y, Y, Measured::Up)?;
            Ok((Vector2::new(x.value, y.value), vec![x, y]))
        }

        ([_], [length, angle]) => {
            let length = typed_value(model, length, DISTANCE, Measured::Length)?;
            let angle = typed_value(model, angle, DIRECTION, Measured::Angle)?;

            let offset = Vector2::from_angle(angle.value.to_radians()) * length.value * share;
            let typed = if length.value < 0.0 {
                vec![length]
            } else {
                vec![length, angle]
            };
            Ok((offset, typed))
        }

        ([length], [_]) => {
            let length = typed_value(model, length, DISTANCE, Measured::Length)?;
            let Some(last) = from.last else {
                return Err(TypedPointError::LengthNeedsPlacedPoint);
            };
            let direction = from
                .toward
                .and_then(|toward| (toward - last).try_normalize())
                .ok_or(TypedPointError::NoDirection)?;
            Ok((direction * length.value * share, vec![length]))
        }

        _ => Err(TypedPointError::Forms),
    }
}

fn size_parts(text: &str) -> Vec<(&str, &str)> {
    let mut depth = 0_usize;
    let mut parts = Vec::new();

    for (index, character) in text.char_indices() {
        match character {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),

            mark if depth == 0 && SIZE_MARKS.contains(&mark) => {
                let width = text.get(..index).unwrap_or_default().trim();
                let height = text
                    .get(index + mark.len_utf8()..)
                    .unwrap_or_default()
                    .trim();

                if !width.is_empty() && !height.is_empty() {
                    parts.push((width, height));
                }
            }

            _ => {}
        }
    }
    parts
}

fn sized(
    model: &Model,
    text: &str,
    from: From,
    size: SizeTarget,
) -> Option<Result<Placed, TypedPointError>> {
    if coordinates(text).len() != 1 || polar(text).len() != 1 {
        return None;
    }

    let sides = size_parts(text).into_iter().find_map(|(width, height)| {
        let width = typed_value(model, width, WIDTH, Measured::Width).ok()?;
        let height = typed_value(model, height, HEIGHT, Measured::Height).ok()?;
        Some((width, height))
    });
    let (width, height) = match sides {
        Some(sides) => sides,

        None => {
            let side = |part, measured| typed_value(model, text, part, measured);
            match (side(WIDTH, Measured::Width), side(HEIGHT, Measured::Height)) {
                (Ok(width), Ok(height)) => (width, height),
                (Err(_), _) | (_, Err(_)) if !size_parts(text).is_empty() => return None,
                (Err(error), _) | (_, Err(error)) => return Some(Err(error.into())),
            }
        }
    };

    if width.value == 0.0 || height.value == 0.0 {
        return Some(Err(TypedPointError::SizeIsZero));
    }

    let position = size.place(from.toward, width.value, height.value);

    if position.abs().max_element() > MAX_LENGTH {
        return Some(Err(TypedPointError::PointTooFar { limit: MAX_LENGTH }));
    }
    Some(Ok(Placed {
        position,
        dimensions: [width, height]
            .into_iter()
            .filter_map(|typed| typed.dimension(Some(size.from)))
            .collect(),
    }))
}

pub struct TransformField {
    pub label: &'static str,
    pub hint: &'static str,
    pub placeholder: &'static str,
}

pub const ROTATE_FIELD: TransformField = TransformField {
    label: "Rotate by",
    hint: "Degrees unless a unit is named, counter-clockwise   Enter: rotate   Esc: cancel",
    placeholder: "angle",
};
pub const SCALE_FIELD: TransformField = TransformField {
    label: "Scale by",
    hint: "A factor above zero, such as 2 or 0.5   Enter: scale   Esc: cancel",
    placeholder: "factor",
};
const FACTOR: Expected = Expected {
    dimension: Some(Dimension::NONE),
    non_negative: false,
};

pub fn transform_field(transform: Transform) -> TransformField {
    match transform {
        Transform::Rotate => ROTATE_FIELD,
        Transform::Scale => SCALE_FIELD,
    }
}

pub fn parse_transform(
    model: &Model,
    text: &str,
    transform: Transform,
) -> Result<f64, TypedValueError> {
    let part = match transform {
        Transform::Rotate => DIRECTION,
        Transform::Scale => Part {
            label: "factor",
            noun: "factor",
            expected: FACTOR,
        },
    };
    typed_value(model, text, part, Measured::Angle).map(|typed| typed.value)
}

pub fn parse(model: &Model, text: &str, from: From) -> Result<Point2, TypedPointError> {
    parse_placed(model, text, from).map(|placed| placed.position)
}

pub fn heading(model: &Model, text: &str, from: From) -> Option<Result<Heading, TypedPointError>> {
    let text = text.strip_prefix(RELATIVE_MARK).unwrap_or(text);
    let [length, angle] = polar(text)[..] else {
        return None;
    };

    if !length.trim().is_empty() || coordinates(text).len() != 1 {
        return None;
    }
    Some(
        typed_value(model, angle, DIRECTION, Measured::Angle)
            .map_err(TypedPointError::from)
            .and_then(|angle| {
                let last = from.last.ok_or(TypedPointError::HeadingNeedsPoint)?;
                Ok(Heading {
                    degrees: angle.value,
                    dimension: angle.dimension(Some(last)),
                })
            }),
    )
}

pub fn length_lock(
    model: &Model,
    text: &str,
    from: From,
) -> Option<Result<LengthLock, TypedPointError>> {
    let text = text.strip_prefix(RELATIVE_MARK).unwrap_or(text);
    let [length, angle] = polar(text)[..] else {
        return None;
    };

    if length.trim().is_empty() || !angle.trim().is_empty() || coordinates(text).len() != 1 {
        return None;
    }
    Some(
        typed_value(model, length, DISTANCE, Measured::Length)
            .map_err(TypedPointError::from)
            .and_then(|length| {
                let last = from.last.ok_or(TypedPointError::LengthLockNeedsPoint)?;

                if length.value <= 0.0 {
                    return Err(TypedPointError::LengthLockNotPositive);
                }

                if length.value > MAX_LENGTH {
                    return Err(TypedPointError::LengthTooLong { limit: MAX_LENGTH });
                }
                Ok(LengthLock {
                    length: length.value * from.reach.share(),
                    dimension: length.dimension(Some(last)),
                })
            }),
    )
}

pub fn goes_toward_pointer(text: &str) -> bool {
    let text = text.strip_prefix(RELATIVE_MARK).unwrap_or(text);

    coordinates(text).len() == 1 && polar(text).len() == 1
}

pub fn parse_placed(model: &Model, text: &str, from: From) -> Result<Placed, TypedPointError> {
    let (relative, text) = match text.strip_prefix(RELATIVE_MARK) {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let alone = coordinates(text).len() == 1 && polar(text).len() == 1;

    if !relative
        && let Some(size) = from.size
        && let Some(sized) = sized(model, text, from, size)
    {
        return sized;
    }

    let (point, measured_from, typed) = if alone
        && !relative
        && let Some(width) = from.width
    {
        let length = typed_value(model, text, DISTANCE, Measured::Length)?;
        let point = width.place(from.toward, length.value)?;
        (point, Some(width.origin()), vec![length])
    } else {
        let measured_from = if relative || alone { from.last } else { None };
        let share = match measured_from {
            Some(_) => from.reach.share(),
            None => 1.0,
        };
        let (offset, typed) = offset(model, text, from, share)?;
        (
            measured_from.unwrap_or(Point2::ZERO) + offset,
            measured_from,
            typed,
        )
    };

    if point.abs().max_element() > MAX_LENGTH {
        return Err(TypedPointError::PointTooFar { limit: MAX_LENGTH });
    }
    Ok(Placed {
        position: point,
        dimensions: typed
            .into_iter()
            .filter_map(|typed| typed.dimension(measured_from))
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use caditor_document::Document;
    use caditor_file::StorageConfig;

    use super::*;
    use crate::model::Services;

    fn empty_model() -> Model {
        Model::new(
            Document::default(),
            Services {
                make_waker: Box::new(|| Box::new(|| {})),
                storage: StorageConfig::default(),
                panic_flush: Arc::default(),
            },
        )
    }

    #[test]
    fn a_point_starts_with_a_digit_a_sign_a_decimal_point_or_the_relative_mark() {
        for text in ["1", "-2", ".5", "@3, 4", "(1 + 2), 3"] {
            assert!(starts_a_point(text), "{text}");
        }

        for text in ["l", " ", "", "x"] {
            assert!(!starts_a_point(text), "{text}");
        }
    }

    #[test]
    fn an_equals_sign_opens_the_field_and_is_left_out_of_the_value() {
        for text in ["=width, 20", "=t", "<30", "@<30"] {
            assert!(starts_a_point(text), "{text}");
        }

        assert_eq!(value_text("=width, 20"), "width, 20");
        assert_eq!(value_text(" = t "), "t");
        assert_eq!(value_text("10, 20"), "10, 20");
        assert_eq!(value_text("a = b"), "a = b");
    }

    #[test]
    fn typing_into_a_waiting_field_carries_on_from_the_kept_text() {
        assert_eq!(resumed("10, 2", "0"), "10, 20");
        assert_eq!(resumed("10, ", "=w"), "10, w");
        assert_eq!(resumed("", "=w"), "=w");
    }

    fn sizing(from: Point2, share: f64, toward: Point2) -> From {
        From {
            last: Some(from),
            toward: Some(toward),
            width: None,
            size: Some(SizeTarget { from, share }),
            reach: Reach::OneWay,
        }
    }

    #[test]
    fn a_width_and_height_size_a_rectangle_from_its_corner_toward_the_pointer() {
        let model = empty_model();
        let corner = Point2::new(10.0, 5.0);
        let from = sizing(corner, 1.0, Point2::new(-3.0, 9.0));

        for text in [
            "25x15",
            "25 x 15",
            "25 X 15",
            "25×15",
            "(20 + 5) x 15",
            "25mm x 1.5cm",
        ] {
            let placed = parse_placed(&model, text, from).unwrap();

            assert_eq!(placed.position, Point2::new(-15.0, 20.0), "{text}");
            assert_eq!(
                placed
                    .dimensions
                    .iter()
                    .map(|dimension| (dimension.measured, dimension.from))
                    .collect::<Vec<_>>(),
                [
                    (Measured::Width, Some(corner)),
                    (Measured::Height, Some(corner))
                ],
                "{text}"
            );
        }
    }

    #[test]
    fn a_size_typed_from_the_centre_is_the_whole_rectangle_s() {
        let model = empty_model();
        let from = sizing(Point2::ZERO, 0.5, Point2::new(4.0, 4.0));

        assert_eq!(
            parse_placed(&model, "5x5", from).map(|placed| placed.position),
            Ok(Point2::new(2.5, 2.5))
        );
        assert_eq!(
            parse_placed(&model, "25", from).map(|placed| placed.position),
            Ok(Point2::new(12.5, 12.5))
        );
        assert_eq!(
            parse_placed(&model, "25", from).map(|placed| placed.dimensions.len()),
            Ok(2)
        );
    }

    #[test]
    fn points_are_still_typed_while_a_rectangle_takes_its_size() {
        let model = empty_model();
        let from = sizing(Point2::new(10.0, 5.0), 1.0, Point2::new(30.0, 30.0));

        assert_eq!(
            parse_placed(&model, "3, 4", from).map(|placed| placed.position),
            Ok(Point2::new(3.0, 4.0))
        );
        assert_eq!(
            parse_placed(&model, "@3, 4", from).map(|placed| placed.position),
            Ok(Point2::new(13.0, 9.0))
        );
        assert_eq!(
            parse_placed(&model, "0 x 5", from),
            Err(TypedPointError::SizeIsZero)
        );
        assert_eq!(
            parse_placed(&model, "-20 x 5", from).map(|placed| placed.position),
            Ok(Point2::new(-10.0, 10.0))
        );
        assert!(parse_placed(&model, "5 x nothing", from).is_err());
        assert!(parse_placed(&model, "5 x 5", From::default()).is_err());
    }

    #[test]
    fn an_angle_alone_is_a_heading_from_the_last_point_and_nothing_else_is() {
        let model = empty_model();
        let last = Point2::new(5.0, 5.0);
        let from = From {
            last: Some(last),
            toward: None,
            width: None,
            size: None,
            reach: Reach::OneWay,
        };

        let absolute = heading(&model, "<30", from).and_then(Result::ok);
        let relative = heading(&model, "@ < 30", from).and_then(Result::ok);
        let without_point = heading(&model, "<30", From::default());

        assert_eq!(absolute.as_ref().map(|found| found.degrees), Some(30.0));
        assert_eq!(
            absolute
                .and_then(|heading| heading.dimension)
                .map(|dimension| (dimension.measured, dimension.from)),
            Some((Measured::Angle, Some(last)))
        );
        assert_eq!(relative.map(|found| found.degrees), Some(30.0));
        assert_eq!(without_point, Some(Err(TypedPointError::HeadingNeedsPoint)));

        for text in ["10 < 30", "10, 20", "5", "1, 2 < 3"] {
            assert!(heading(&model, text, from).is_none(), "{text}");
        }
    }

    #[test]
    fn a_length_followed_by_a_less_than_sign_is_a_held_length_and_nothing_else_is() {
        let model = empty_model();
        let last = Point2::new(5.0, 5.0);
        let from = From {
            last: Some(last),
            toward: None,
            width: None,
            size: None,
            reach: Reach::OneWay,
        };

        let held = length_lock(&model, "12 <", from).and_then(Result::ok);
        let relative = length_lock(&model, "@12<", from).and_then(Result::ok);
        let without_point = length_lock(&model, "12<", From::default());
        let zero = length_lock(&model, "0<", from);

        assert_eq!(held.as_ref().map(|found| found.length), Some(12.0));
        assert_eq!(
            held.and_then(|lock| lock.dimension)
                .map(|dimension| (dimension.measured, dimension.from)),
            Some((Measured::Length, Some(last)))
        );
        assert_eq!(relative.map(|found| found.length), Some(12.0));
        assert_eq!(
            without_point,
            Some(Err(TypedPointError::LengthLockNeedsPoint))
        );
        assert_eq!(zero, Some(Err(TypedPointError::LengthLockNotPositive)));

        for text in ["<30", "10 < 30", "10, 20", "5", "1, 2 <"] {
            assert!(length_lock(&model, text, from).is_none(), "{text}");
        }
    }

    #[test]
    fn a_length_reaching_both_ways_goes_half_as_far_but_points_stay_where_typed() {
        let model = empty_model();
        let last = Point2::new(5.0, 5.0);
        let from = From {
            last: Some(last),
            toward: Some(Point2::new(5.0, 50.0)),
            width: None,
            size: None,
            reach: Reach::BothWays,
        };

        let placed = |text: &str| parse(&model, text, from).ok();

        let held = length_lock(&model, "12 <", from).and_then(Result::ok);
        let alone = parse_placed(&model, "40", from).ok();

        assert_eq!(placed("40"), Some(Point2::new(5.0, 25.0)));
        assert_eq!(placed("@30 < 0"), Some(Point2::new(20.0, 5.0)));
        assert_eq!(placed("@4, 3"), Some(Point2::new(9.0, 8.0)));
        assert_eq!(placed("30 < 0"), Some(Point2::new(30.0, 0.0)));
        assert_eq!(placed("4, 3"), Some(Point2::new(4.0, 3.0)));
        assert_eq!(held.map(|lock| lock.length), Some(6.0));
        assert_eq!(
            alone
                .map(|placed| placed.dimensions)
                .unwrap_or_default()
                .into_iter()
                .map(|dimension| (dimension.measured, dimension.from, dimension.value))
                .collect::<Vec<_>>(),
            vec![(Measured::Length, Some(last), Expression::Number(40.0))]
        );
    }

    #[test]
    fn a_count_followed_by_degree_is_a_degree_and_nothing_else_is() {
        assert_eq!(degree("5 degree"), Some(5));
        assert_eq!(degree(" 12Degrees "), Some(12));
        assert_eq!(degree("99999999999999999999999 degrees"), Some(usize::MAX));

        for text in [
            "5",
            "degree",
            "-5 degrees",
            "2.5 degrees",
            "5 deg",
            "5 sides",
            "2 + 3 degrees",
        ] {
            assert_eq!(degree(text), None, "{text}");
        }
    }

    #[test]
    fn a_count_followed_by_sides_is_a_side_count_and_nothing_else_is() {
        assert_eq!(sides("6 sides"), Some(6));
        assert_eq!(sides(" 12Sides "), Some(12));
        assert_eq!(sides("1 side"), Some(1));
        assert_eq!(sides("99999999999999999999999 sides"), Some(usize::MAX));

        for text in ["6", "sides", "-6 sides", "6.5 sides", "2 + 4 sides", "6, 5"] {
            assert_eq!(sides(text), None, "{text}");
        }
    }

    #[test]
    fn only_top_level_commas_separate_the_coordinates() {
        assert_eq!(coordinates("max(w, 10), 5"), ["max(w, 10)", " 5"]);
        assert_eq!(coordinates("1; 2"), ["1", " 2"]);
        assert_eq!(coordinates("min(a, b)"), ["min(a, b)"]);
        assert_eq!(coordinates("1, 2, 3").len(), 3);
    }

    #[test]
    fn only_a_top_level_less_than_sign_separates_a_length_from_its_angle() {
        assert_eq!(polar("25 < 30"), ["25 ", " 30"]);
        assert_eq!(polar("if(a < b, 1, 2) < 45"), ["if(a < b, 1, 2) ", " 45"]);
        assert_eq!(polar("a <= b"), ["a <= b"]);
        assert_eq!(polar("10, 20"), ["10, 20"]);
    }

    #[test]
    fn rho_is_a_separate_word_after_its_value() {
        let model = empty_model();

        for text in ["0.3 rho", "(0.3)rho", " 0.3  RHO "] {
            assert!(rho(&model, text).is_some(), "{text}");
        }

        for text in ["Brho", "0.3rho", "rho", "b rhorho", "0.3 rhos"] {
            assert!(rho(&model, text).is_none(), "{text}");
        }
    }
}
