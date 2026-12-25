use caditor_geometry::Point3;
use egui::{
    Align, Align2, Color32, CursorIcon, FontId, Painter, Pos2, Rect, Role, Sense, Stroke, Ui, Vec2,
    WidgetInfo, accesskit::Live, pos2, vec2,
};

use crate::{
    appearance::SPACE_S,
    canvas::{self, ChipLook, FEWER_KEYS, HintList, Hints, MORE_KEYS},
    preferences::NoticeTime,
    scene_palette::{ScenePalette, color32},
};

pub const POINTER_OFFSET: Vec2 = vec2(14.0, 10.0);
const STACK_GAP: f32 = SPACE_S;
const NOTE_WIDTH: f32 = 300.0;
const DESCRIPTION_WIDTH: f32 = 360.0;
pub const NOTE_SECONDS: f64 = 2.5;
const NOTE_FADE_SECONDS: f64 = 0.8;
pub const HOVER_DELAY: f64 = 0.45;
pub const ORBIT_MARK_LINGER: f64 = 0.4;
const PIVOT_RADIUS: f32 = 6.0;
const PIVOT_DOT: f32 = 2.0;
const PIVOT_STROKE: f32 = 2.0;
const PIVOT_HALO: f32 = 4.0;
const PROMPT_MARGIN: f32 = 16.0;
const PROMPT_MAX_WIDTH: f32 = 720.0;
const CARD_PADDING: Vec2 = vec2(SPACE_S, SPACE_S);
const MORE_KEYS_ID: &str = "more keys";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Animated,
    Reduced,
}

impl Motion {
    pub fn of(ui: &Ui) -> Self {
        if ui.style().animation_time > 0.0 {
            Self::Animated
        } else {
            Self::Reduced
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RefusalNote {
    text: String,
    since: f64,
    drawn: bool,
}

impl RefusalNote {
    pub fn new(text: impl Into<String>, since: f64) -> Self {
        Self {
            text: text.into(),
            since,
            drawn: false,
        }
    }

    pub fn is_dismissed_by(&mut self, input_arrived: bool) -> bool {
        let dismissed = self.drawn && input_arrived;

        self.drawn = true;
        dismissed
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn opacity(&self, now: f64, time: NoticeTime, motion: Motion) -> Option<f32> {
        if time.stays() {
            return Some(1.0);
        }

        let age = now - self.since;

        if !(0.0..NOTE_SECONDS).contains(&age) {
            return None;
        }

        if motion == Motion::Reduced {
            return Some(1.0);
        }

        let fading_for = NOTE_SECONDS - age;
        Some((fading_for / NOTE_FADE_SECONDS).min(1.0) as f32)
    }

    pub fn repaint_after(&self, now: f64, time: NoticeTime, motion: Motion) -> Option<f64> {
        if time.stays() {
            return None;
        }

        let age = now - self.since;
        let next = match motion {
            Motion::Reduced => NOTE_SECONDS,
            Motion::Animated => NOTE_SECONDS - NOTE_FADE_SECONDS,
        };
        Some(if age < next { next - age } else { 0.0 })
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct HoverDelay {
    shown: Option<(String, f64)>,
}

impl HoverDelay {
    pub fn waited(&mut self, text: Option<&str>, now: f64) -> Waited {
        let Some(text) = text else {
            self.shown = None;
            return Waited::Nothing;
        };
        let since = match &self.shown {
            Some((shown, since)) if shown == text => *since,

            _ => {
                self.shown = Some((text.to_owned(), now));
                now
            }
        };
        let waited = now - since;
        if waited >= HOVER_DELAY {
            Waited::Shown
        } else {
            Waited::Waiting(HOVER_DELAY - waited)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Waited {
    Nothing,
    Waiting(f64),
    Shown,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OrbitMark {
    pub pivot: Point3,
    pub at: f64,
    pub held: bool,
}

impl OrbitMark {
    pub fn shown(&self, now: f64) -> bool {
        self.held || now - self.at < ORBIT_MARK_LINGER
    }
}

pub fn paint_pivot(ui: &Ui, at: Pos2, palette: &ScenePalette) {
    let painter = ui.painter();
    let mark = color32(palette.snap);
    let halo = color32(palette.outline);

    painter.circle_stroke(at, PIVOT_RADIUS, Stroke::new(PIVOT_HALO, halo));
    painter.circle_stroke(at, PIVOT_RADIUS, Stroke::new(PIVOT_STROKE, mark));
    painter.circle_filled(at, PIVOT_DOT + PIVOT_STROKE / 2.0, halo);
    painter.circle_filled(at, PIVOT_DOT, mark);
}

pub struct PointerLabel {
    pub name: &'static str,
    pub text: String,
    pub font: FontId,
    pub color: Color32,
    pub opacity: f32,
    pub live: Option<Live>,
    pub max_width: f32,
}

impl PointerLabel {
    pub fn new(name: &'static str, text: impl Into<String>, color: Color32) -> Self {
        Self {
            name,
            text: text.into(),
            font: canvas::small(),
            color,
            opacity: 1.0,
            live: None,
            max_width: NOTE_WIDTH,
        }
    }

    #[must_use]
    pub fn live(self, live: Live) -> Self {
        Self {
            live: Some(live),
            ..self
        }
    }

    #[must_use]
    pub fn faded(self, opacity: f32) -> Self {
        Self { opacity, ..self }
    }

    #[must_use]
    pub fn description(self) -> Self {
        Self {
            font: canvas::body(),
            max_width: DESCRIPTION_WIDTH,
            ..self
        }
    }
}

pub fn paint_beside_pointer(
    ui: &Ui,
    pointer: Pos2,
    view: Rect,
    labels: Vec<PointerLabel>,
) -> Vec<Rect> {
    let room = view.shrink(canvas::MARGIN / 2.0);
    let laid: Vec<(PointerLabel, canvas::Label)> = labels
        .into_iter()
        .map(|label| {
            let width = label.max_width.min(room.width());
            let chip = canvas::Label::new(
                ui.painter(),
                &label.text,
                label.font.clone(),
                label.color,
                width,
            );
            (label, chip)
        })
        .collect();
    let height: f32 = laid
        .iter()
        .map(|(_, chip)| chip.size().y + STACK_GAP)
        .sum::<f32>()
        - STACK_GAP;
    let width = laid
        .iter()
        .map(|(_, chip)| chip.size().x)
        .fold(0.0, f32::max);
    let below = pointer.y + POINTER_OFFSET.y;

    let top = if below + height <= room.bottom() {
        below
    } else {
        (pointer.y - POINTER_OFFSET.y - height).max(room.top())
    };
    let right_side = pointer.x + POINTER_OFFSET.x;
    let left = if right_side + width <= room.right() {
        right_side
    } else {
        (pointer.x - POINTER_OFFSET.x - width).max(room.left())
    };
    let mut y = top;
    let mut placed = Vec::new();

    for (label, chip) in laid {
        let size = chip.size();
        let mut painter = ui.painter().clone();

        painter.multiply_opacity(label.opacity);

        let shown = chip.paint(&painter, pos2(left, y));

        canvas::announce(ui, shown, label.name, &label.text, label.live);
        placed.push(shown);
        y += size.y + STACK_GAP;
    }
    placed
}

pub fn first_clear(candidates: &[Rect], obstacles: &[Rect], view: Rect) -> Option<Rect> {
    candidates.iter().copied().find(|candidate| {
        view.contains_rect(*candidate) && !obstacles.iter().any(|kept| candidate.intersects(*kept))
    })
}

#[derive(Clone, Copy)]
pub struct PromptBands {
    pub beside: Rect,
    pub below: Rect,
}

pub struct Prompt<'a> {
    pub text: &'a str,
    pub keys: &'a HintList,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Slot {
    Beside,
    Below,
    Across,
}

fn text_size(painter: &Painter, text: &str, font: &FontId, width: f32) -> Vec2 {
    canvas::Label::new(painter, text, font.clone(), Color32::PLACEHOLDER, width).size()
}

fn word_slot(
    painter: &Painter,
    text: &str,
    font: &FontId,
    max_width: f32,
    view: Rect,
    bands: PromptBands,
) -> (Rect, Slot) {
    let widest_word = text
        .split_whitespace()
        .map(|word| text_size(painter, word, font, f32::INFINITY).x)
        .fold(0.0, f32::max);

    let slack = (widest_word - bands.beside.width()).max(0.0);

    if slack <= canvas::MARGIN {
        return (bands.beside.expand2(vec2(slack / 2.0, 0.0)), Slot::Beside);
    }

    let below_width = bands.below.width().min(max_width);
    let below_height = text_size(painter, text, font, below_width).y;

    if widest_word <= bands.below.width() && bands.below.top() + below_height <= view.bottom() {
        return (bands.below, Slot::Below);
    }

    let across = Rect::from_min_max(
        pos2(view.left() + canvas::MARGIN, view.top() + canvas::MARGIN),
        pos2(view.right() - canvas::MARGIN, view.bottom()),
    );
    (across, Slot::Across)
}

fn prompt_place(painter: &Painter, text: &str, view: Rect, bands: PromptBands) -> (Rect, f32) {
    let (band, slot) = word_slot(
        painter,
        text,
        &canvas::title(),
        PROMPT_MAX_WIDTH,
        view,
        bands,
    );

    let top = match slot {
        Slot::Below => band.top(),
        Slot::Beside | Slot::Across => view.top() + PROMPT_MARGIN,
    };
    (band, top)
}

pub fn description_place(painter: &Painter, text: &str, view: Rect, bands: PromptBands) -> Rect {
    word_slot(painter, text, &canvas::body(), f32::INFINITY, view, bands).0
}

pub fn show_prompt(
    ui: &Ui,
    view: Rect,
    bands: PromptBands,
    bottom_reserved: f32,
    prompt: &Prompt<'_>,
    more_keys: &mut bool,
) -> Rect {
    let painter = ui.painter();
    let (band, top) = prompt_place(painter, prompt.text, view, bands);
    let width = band.width().min(PROMPT_MAX_WIDTH);

    let title = canvas::Label::new(
        painter,
        prompt.text,
        canvas::title(),
        canvas::chrome(painter.ctx()).text,
        width,
    );
    let hints = (!prompt.keys.is_empty())
        .then(|| Hints::folded(painter, prompt.keys, width, Align::Center, *more_keys));
    let hints_height = hints.as_ref().map_or(0.0, |hints| hints.size().y);

    let title_height = CARD_PADDING.y + title.size().y;
    let hints_lead = title_height - canvas::PADDING.y;
    let reach = top - view.top() + hints_lead + hints_height;
    let hints = hints.filter(|_| view.top() + reach <= view.bottom() - bottom_reserved);
    let hints_width = hints.as_ref().map_or(0.0, |hints| hints.size().x);
    let title_width = title.size().x;

    let half = title_width.max(hints_width) / 2.0;
    let x = view
        .center()
        .x
        .min(band.right() - half)
        .max(band.left() + half);
    let card_height = hints
        .as_ref()
        .map_or(title_height + CARD_PADDING.y, |hints| {
            hints_lead + hints.size().y
        });
    let card_width = (title_width + CARD_PADDING.x * 2.0).max(hints_width);

    let area = Align2::CENTER_TOP.anchor_size(pos2(x, top), vec2(card_width, card_height));

    canvas::paint_card(painter, area);
    title.paint_on_card(painter, pos2(x - title_width / 2.0, top + CARD_PADDING.y));

    if let Some(hints) = hints {
        let min = pos2(x - hints_width / 2.0, top + hints_lead);
        let look = hints
            .chip_rect(min)
            .map(|chip| more_keys_chip(ui, chip, more_keys))
            .unwrap_or_default();

        hints.paint_on_card(painter, min, look);
    }

    let spoken = if prompt.keys.is_empty() {
        prompt.text.to_owned()
    } else {
        format!("{}. {}", prompt.text, prompt.keys.spoken_folded(*more_keys))
    };

    canvas::announce(ui, area, "prompt", &spoken, Some(Live::Polite));
    area
}

fn more_keys_chip(ui: &Ui, chip: Rect, more_keys: &mut bool) -> ChipLook {
    let response = ui.interact(chip, ui.scope_id().with(MORE_KEYS_ID), Sense::click());
    let expanded = *more_keys;
    let name = if expanded { FEWER_KEYS } else { MORE_KEYS };

    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_expanded(expanded));

    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    if response.clicked() {
        *more_keys = !expanded;
    }
    ChipLook {
        hovered: response.hovered(),
        pressed: response.is_pointer_button_down_on(),
        focused: response.has_focus(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_timed_note_fades_out_after_its_seconds() {
        let note = RefusalNote::new("Not here", 10.0);

        let timed = NoticeTime::Timed;
        let animated = Motion::Animated;

        assert_eq!(note.opacity(10.0, timed, animated), Some(1.0));
        assert!(note.opacity(10.0 + NOTE_SECONDS - 0.1, timed, animated) < Some(0.2));
        assert_eq!(note.opacity(10.0 + NOTE_SECONDS, timed, animated), None);
        assert!(note.repaint_after(10.0, timed, animated).is_some());
    }

    #[test]
    fn a_timed_note_under_reduced_motion_ends_without_a_fade() {
        let note = RefusalNote::new("Not here", 10.0);
        let timed = NoticeTime::Timed;
        let reduced = Motion::Reduced;
        let late = 10.0 + NOTE_SECONDS - 0.1;

        assert_eq!(note.opacity(late, timed, reduced), Some(1.0));
        assert_eq!(note.opacity(10.0 + NOTE_SECONDS, timed, reduced), None);
        assert_eq!(note.repaint_after(10.0, timed, reduced), Some(NOTE_SECONDS));
        assert_eq!(
            note.repaint_after(late, timed, reduced)
                .map(|wait| wait > 0.0),
            Some(true)
        );
    }

    #[test]
    fn a_note_that_stays_never_fades_and_asks_for_no_repaint() {
        let note = RefusalNote::new("Not here", 10.0);

        assert_eq!(
            note.opacity(
                10.0 + NOTE_SECONDS * 100.0,
                NoticeTime::UntilDismissed,
                Motion::Animated
            ),
            Some(1.0)
        );
        assert_eq!(
            note.repaint_after(10.0, NoticeTime::UntilDismissed, Motion::Animated),
            None
        );
    }

    #[test]
    fn input_in_the_frame_a_note_first_shows_does_not_dismiss_it() {
        let mut note = RefusalNote::new("Not here", 0.0);

        assert!(!note.is_dismissed_by(true));
        assert!(!note.is_dismissed_by(false));
        assert!(note.is_dismissed_by(true));
    }
}
