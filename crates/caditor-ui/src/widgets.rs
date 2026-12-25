use std::{
    f64::consts::{FRAC_PI_2, TAU},
    ops::RangeInclusive,
    sync::Arc,
    time::Duration,
};

use egui::{
    Align, Align2, AsIdSalt, AtomExt, Button, Checkbox, Color32, ComboBox, CornerRadius,
    CursorIcon, FocusDirection, Frame, Galley, Grid, Id, IdSalt, InnerResponse, Key, Label, Layout,
    Margin, Modal, Modifiers, Order, Painter, Popup, RadioButton, Rangef, Rect, Response, RichText,
    Role, ScrollArea, Sense, Sides, Slider, Stroke, StrokeKind, TextStyle, TextWrapMode, Ui, Vec2,
    Widget, WidgetInfo, WidgetText,
    accesskit::{HasPopup, Live},
    collapsing_header::CollapsingState,
    emath::lerp,
    pos2,
    scroll_area::ScrollBarVisibility,
    style::WidgetVisuals,
    vec2,
};

use crate::{
    appearance::{
        self, BORDER_WIDTH, CARD_RADIUS, CONTROL_HEIGHT, DIALOG_MARGIN, FOCUS_GAP, FOCUS_WIDTH,
        ICON_SIZE, SECTION, SMALL_RADIUS, SMALL_SIZE, SPACE_L, SPACE_M, SPACE_S, SPACE_SM,
        SPACE_XS, TITLE_SIZE, TOOL_ICON_SIZE, Tokens, WIDGET_RADIUS,
    },
    fonts, icons,
    layout::{self, RightPanel},
};

const DIALOG_EDGE: f32 = SPACE_M;
const MIN_DIALOG_WIDTH: f32 = 240.0;
const LIST_SCREEN_SHARE: f32 = 0.4;
const COMBO_HEIGHT: ListHeight = ListHeight::Tall;
const MIN_LIST_HEIGHT: f32 = 96.0;
const MIN_MENU_SHARE: f32 = 0.5;
pub const FIELD_WIDTH: f32 = 120.0;
const WIDEST_CONTROL: f32 = 240.0;
const PROPERTY_GRID_KEY: &str = "property-grid";
const PROPERTY_SPACING: [f32; 2] = [SPACE_L, SPACE_M];
const CAPTION_WIDTH: f32 = 84.0;
const LEAST_COMBO_WIDTH: f32 = 72.0;
const CARD_MARGIN: Margin = appearance::margin(SPACE_M, SPACE_M);
const WELL_MARGIN: Margin = appearance::margin(SPACE_M, SPACE_S);
const CALLOUT_MARGIN: Margin = appearance::margin(SPACE_M, SPACE_M);
const PILL_MARGIN: Margin = appearance::margin(SPACE_M, SPACE_XS);
const PILL_RADIUS: u8 = 10;
const PILL_ICON_GAP: f32 = SPACE_S;
const BUTTON_PILL_OUTLINE: f32 = 0.5;
const TOOL_PADDING: Vec2 = vec2(SPACE_SM, SPACE_S);
const TOOL_MIN_WIDTH: f32 = 46.0;
const LEAST_TARGET: f32 = 24.0;
const TOOL_LABEL_GAP: f32 = SPACE_XS;
const DIVIDER_STRENGTH: f32 = 0.5;
const SELECTED_WIDTH: f32 = 1.0;
const CHECK_MARK_WIDTH: f32 = 1.75;
pub const COMPACT_TOOL_GAP: f32 = SPACE_XS;
pub const SPINNER_FRAME: Duration = Duration::from_millis(66);
const SPINNER_STILL_TIME: f64 = FRAC_PI_2;
const SPINNER_STROKE: f32 = 3.0;
const SPINNER_INSET: f32 = 2.0;
const SPINNER_SWEEP_DEGREES: f64 = 240.0;
const SPINNER_POINTS: RangeInclusive<u32> = 8..=128;
const SWATCH_INSET: f32 = 3.0;
const SECTION_BAND_MARGIN: Margin = appearance::margin(SPACE_XS, SPACE_XS);
const SWATCH_CHOSEN_WIDTH: f32 = 2.0;
const SEGMENT_INSET: i8 = SPACE_XS as i8;
const KEY_CAP_MARGIN: Margin = Margin::symmetric(5, 1);
const EMPTY_STATE_MARGIN: Margin = appearance::margin(SPACE_S, SPACE_SM);
const DIALOG_FOOTER_GAP: f32 = SPACE_L;
const FOOTER_START_WIDTH: &str = "footer-start-width";
const UNDERLINE_WIDTH: f32 = 1.0;
const TAB_PADDING: egui::Vec2 = vec2(SPACE_M, SPACE_SM);
const TAB_ICON_GAP: f32 = SPACE_SM;
const TAB_GAP: f32 = SPACE_XS;
const TAB_UNDERLINE: f32 = 2.0;
const CAPTION_KEY: &str = "property-caption";
const PANEL_HEADER_WIDTH: &str = "panel-header-width";
const PANEL_FOOTER: &str = "panel-footer";
pub const CLOSE_DIALOG: &str = "Close (Esc)";
const OPEN_DIALOG_KEY: &str = "open-dialog";
const BELOW_BODY_KEY: &str = "below-dialog-body";
const BELOW_BODY_CHANGE: f32 = 0.5;
const RESIZED_DIALOG_KEY: &str = "resized-dialog";
const TOP_DIALOG_OFFSET: f32 = 72.0;
const CAPTION_ROOM_KEY: &str = "property-caption-room";
const MIN_SLIDER_WIDTH: f32 = 40.0;
const WIDTH_CHANGE: f32 = 0.5;
const BALANCE_STEPS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Neutral,
    Info,
    Success,
    Warning,
    Error,
}

impl Tone {
    pub fn color(self, tokens: &Tokens) -> Color32 {
        match self {
            Self::Neutral => tokens.text_muted,
            Self::Info => tokens.accent_text,
            Self::Success => tokens.success,
            Self::Warning => tokens.warn,
            Self::Error => tokens.error,
        }
    }

    pub fn fill(self, tokens: &Tokens) -> Color32 {
        match self {
            Self::Neutral => tokens.button,
            Self::Info => tokens.accent_subtle,
            Self::Success => tokens.success_subtle,
            Self::Warning => tokens.warn_subtle,
            Self::Error => tokens.error_subtle,
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::Neutral | Self::Info => icons::INFO,
            Self::Success => icons::UP_TO_DATE,
            Self::Warning => icons::WARNING,
            Self::Error => icons::FAILED,
        }
    }
}

pub fn icon(glyph: &str) -> RichText {
    RichText::new(glyph).font(egui::FontId::new(ICON_SIZE, fonts::icons()))
}

pub fn muted(text: impl Into<String>, ui: &Ui) -> RichText {
    RichText::new(text).color(appearance::tokens(ui).text_muted)
}

pub struct Progress {
    label: String,
    count: Option<(usize, usize)>,
    phase: Option<String>,
    cancel: Option<String>,
    wrapping: bool,
}

pub fn progress(label: impl Into<String>) -> Progress {
    Progress {
        label: label.into(),
        count: None,
        phase: None,
        cancel: None,
        wrapping: false,
    }
}

impl Progress {
    pub fn count(mut self, shown: usize, total: usize) -> Self {
        self.count = Some((shown, total));
        self
    }

    pub fn phase(mut self, phase: impl Into<String>) -> Self {
        self.phase = Some(phase.into());
        self
    }

    pub fn cancel(mut self, hover: impl Into<String>) -> Self {
        self.cancel = Some(hover.into());
        self
    }

    pub fn wrapping(mut self) -> Self {
        self.wrapping = true;
        self
    }

    pub fn show(self, ui: &mut Ui) -> bool {
        let add = |ui: &mut Ui| {
            let spinner = spinner(ui);

            decorative(ui, &spinner);

            let label = ui.add(Label::new(self.label.as_str()).selectable(false));
            let label = match &self.phase {
                Some(phase) => spoken_as(label, phase),
                None => label,
            };

            announced(ui, &label, false);

            if let Some((shown, total)) = self.count {
                ui.label(muted(format!("{shown} of {total}"), ui));
            }
            self.cancel.is_some_and(|hover| {
                let name = format!("Cancel: {hover}");
                let cancel = named(ui.add(button("Cancel")), &name);

                cancel.on_hover_text(hover).clicked()
            })
        };
        if self.wrapping {
            ui.horizontal_wrapped(add).inner
        } else {
            ui.horizontal(add).inner
        }
    }
}

pub fn spinner(ui: &mut Ui) -> Response {
    let size = ui.style().spacing.interact_size.y;
    let (rect, response) = ui.allocate_exact_size(vec2(size, size), Sense::hover());

    response.widget_info(|| WidgetInfo::new(Role::ProgressIndicator));

    if ui.is_rect_visible(rect) {
        let still = ui.style().animation_time <= 0.0;

        if !still {
            ui.ctx().request_repaint_after(SPINNER_FRAME);
        }

        let color = ui.visuals().strong_text_color();
        let radius = rect.height().min(rect.width()) / 2.0 - SPINNER_INSET;
        let count = (radius.round() as u32).clamp(*SPINNER_POINTS.start(), *SPINNER_POINTS.end());
        let time = if still {
            SPINNER_STILL_TIME
        } else {
            ui.input(|input| input.time)
        };
        let start = time * TAU;

        let end = start + SPINNER_SWEEP_DEGREES.to_radians() * time.sin();
        let points = (0..count)
            .map(|index| {
                let (sin, cos) = lerp(start..=end, f64::from(index) / f64::from(count)).sin_cos();
                rect.center() + radius * vec2(cos as f32, sin as f32)
            })
            .collect();

        ui.painter().add(egui::Shape::line(
            points,
            Stroke::new(SPINNER_STROKE, color),
        ));
    }
    response
}

pub fn icon_label(ui: &mut Ui, glyph: &str, color: Color32) -> Response {
    let response = ui.add(Label::new(icon(glyph).color(color)).selectable(false));

    decorative(ui, &response);
    response
}

pub fn described_icon(ui: &mut Ui, glyph: &str, color: Color32, description: &str) -> Response {
    let response = ui.add(Label::new(icon(glyph).color(color)).selectable(false));

    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, description));
    response.on_hover_text(description)
}

pub fn named(response: Response, name: &str) -> Response {
    name_button(response, name, None)
}

pub fn spoken_as(response: Response, name: &str) -> Response {
    response
        .ctx
        .accesskit_node_builder(response.id, |node| node.set_label(name));
    response
}

pub fn announced(ui: &Ui, response: &Response, urgent: bool) {
    let live = if urgent {
        Live::Assertive
    } else {
        Live::Polite
    };

    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_live(live));
}

pub fn decorative(ui: &Ui, response: &Response) {
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_hidden());
}

fn name_button(response: Response, name: &str, selected: Option<bool>) -> Response {
    let enabled = response.enabled();

    response.widget_info(|| match selected {
        Some(selected) => WidgetInfo::selected(Role::Button, enabled, selected, name),
        None => WidgetInfo::labeled(Role::Button, enabled, name),
    });
    response
}

pub struct Named<W> {
    widget: W,
    name: String,
    selected: Option<bool>,
}

impl<W> Named<W> {
    pub fn new(widget: W, name: impl Into<String>) -> Self {
        Self {
            widget,
            name: name.into(),
            selected: None,
        }
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = Some(selected);
        self
    }
}

impl<W: Widget> Widget for Named<W> {
    fn ui(self, ui: &mut Ui) -> Response {
        name_button(self.widget.ui(ui), &self.name, self.selected)
    }
}

pub fn icon_button(ui: &mut Ui, glyph: &str, hover: &str) -> Response {
    let muted = appearance::tokens(ui).text_muted;
    let side = ui.spacing().interact_size.y;

    let button = Button::new(icon(glyph).color(muted))
        .frame_when_inactive(false)
        .min_size(Vec2::splat(side));
    ui.scope(|ui| {
        ui.spacing_mut().button_padding = square_icon_padding(side);
        ui.add(Named::new(button, hover))
    })
    .inner
    .on_hover_text(hover)
}

pub fn icon_button_for(ui: &mut Ui, glyph: &str, hover: &str, name: &str) -> Response {
    spoken_as(icon_button(ui, glyph, hover), name)
}

pub fn framed_icon_button(ui: &mut Ui, glyph: &str, hover: &str) -> Response {
    let tokens = appearance::tokens(ui);
    let button = Button::new(icon(glyph).color(tokens.text))
        .min_size(Vec2::splat(CONTROL_HEIGHT))
        .corner_radius(CornerRadius::same(WIDGET_RADIUS));
    ui.scope(|ui| {
        ui.spacing_mut().button_padding = square_icon_padding(CONTROL_HEIGHT);
        ui.add(Named::new(button, hover))
    })
    .inner
    .on_hover_text(hover)
}

fn square_icon_padding(side: f32) -> Vec2 {
    let padding = ((side - ICON_SIZE) / 2.0).max(0.0);
    vec2(padding, padding.min(SPACE_XS))
}

pub fn slider(ui: &mut Ui, slider: Slider<'_>) -> Response {
    let value = ui.spacing().interact_size.x + ui.spacing().item_spacing.x;
    slider_beside(ui, slider, value)
}

pub fn slider_beside(ui: &mut Ui, slider: Slider<'_>, reserved: f32) -> Response {
    let track = (ui.available_width() - reserved)
        .min(ui.spacing().slider_width)
        .max(MIN_SLIDER_WIDTH);
    ui.scope(|ui| {
        ui.spacing_mut().slider_width = track;
        ui.add(slider)
    })
    .inner
}

pub fn icon_buttons_width(ui: &Ui, count: usize) -> f32 {
    let buttons = count as f32;
    buttons * (ui.spacing().interact_size.y + ui.spacing().item_spacing.x)
}

pub fn label_before_icon_buttons(ui: &mut Ui, text: &str, buttons: usize) -> Response {
    let room = (ui.available_width() - icon_buttons_width(ui, buttons)).max(0.0);
    let galley =
        WidgetText::from(text).into_galley(ui, Some(TextWrapMode::Wrap), room, TextStyle::Body);
    ui.add(Label::new(galley).selectable(true))
}

pub fn swatch(ui: &mut Ui, fill: Color32, name: &str, chosen: bool) -> Response {
    paint_swatch(ui, fill, None, name, chosen)
}

pub fn icon_swatch(ui: &mut Ui, glyph: &str, name: &str, chosen: bool) -> Response {
    let fill = appearance::tokens(ui).sunken;
    paint_swatch(ui, fill, Some(glyph), name, chosen)
}

fn paint_swatch(
    ui: &mut Ui,
    fill: Color32,
    glyph: Option<&str>,
    name: &str,
    chosen: bool,
) -> Response {
    let tokens = appearance::tokens(ui);
    let side = ui.spacing().interact_size.y;
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(side), Sense::click());

    if ui.is_rect_visible(rect) {
        let colour = rect.shrink(SWATCH_INSET);
        let radius = CornerRadius::same(WIDGET_RADIUS);
        let outline = if response.hovered() {
            tokens.text_muted
        } else {
            tokens.field_border
        };
        let painter = ui.painter();

        painter.rect_filled(colour, radius, fill);
        painter.rect_stroke(
            colour,
            radius,
            Stroke::new(BORDER_WIDTH, outline),
            StrokeKind::Inside,
        );

        if let Some(glyph) = glyph {
            painter.text(
                colour.center(),
                Align2::CENTER_CENTER,
                glyph,
                egui::FontId::new(ICON_SIZE, fonts::icons()),
                tokens.text,
            );
        }

        if chosen {
            painter.rect_stroke(
                colour,
                radius,
                Stroke::new(SWATCH_CHOSEN_WIDTH, tokens.text),
                StrokeKind::Outside,
            );
        }

        if response.has_focus() {
            paint_focus_ring(ui, rect);
        }
    }
    name_button(response, name, Some(chosen)).on_hover_text(name)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThemeSample {
    pub panel: Color32,
    pub raised: Color32,
    pub border: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub canvas: Color32,
    pub grid: Color32,
    pub body: Color32,
    pub edge: Color32,
}

pub const THEME_CARD_WIDTH: f32 = 128.0;
const THEME_SAMPLE_HEIGHT: f32 = 62.0;
const THEME_CARD_PADDING: f32 = SPACE_SM;
const THEME_CARD_CHOSEN_WIDTH: f32 = 2.0;
const SAMPLE_BAR: f32 = 9.0;
const SAMPLE_SIDE_SHARE: f32 = 0.38;
const SAMPLE_LINE: f32 = 3.0;
const SAMPLE_INSET: f32 = 5.0;
const SAMPLE_GRID_STEP: f32 = 9.0;
const SAMPLE_BODY: f32 = 18.0;

pub fn theme_card(
    ui: &mut Ui,
    id: Id,
    samples: &[ThemeSample],
    name: &str,
    hover: &str,
    chosen: bool,
) -> Response {
    let tokens = appearance::tokens(ui);
    let name_height = ui.text_style_height(&TextStyle::Small);
    let size = vec2(
        THEME_CARD_WIDTH,
        THEME_SAMPLE_HEIGHT + name_height + THEME_CARD_PADDING * 3.0,
    );
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let response = ui.interact(rect, id, Sense::click());

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let radius = CornerRadius::same(CARD_RADIUS);
        let fill = if response.hovered() || response.has_focus() {
            tokens.hover
        } else {
            tokens.raised
        };

        painter.rect_filled(rect, radius, fill);

        let (outline, width) = if chosen {
            (tokens.accent_text, THEME_CARD_CHOSEN_WIDTH)
        } else if response.hovered() {
            (tokens.border_strong, BORDER_WIDTH)
        } else {
            (tokens.border, BORDER_WIDTH)
        };

        painter.rect_stroke(
            rect,
            radius,
            Stroke::new(width, outline),
            StrokeKind::Inside,
        );

        let sample = Rect::from_min_size(
            rect.min + Vec2::splat(THEME_CARD_PADDING),
            vec2(rect.width() - THEME_CARD_PADDING * 2.0, THEME_SAMPLE_HEIGHT),
        );
        let share = sample.width() / samples.len().max(1) as f32;

        for (index, theme) in samples.iter().enumerate() {
            let left = sample.left() + share * index as f32;
            let slice = Rect::from_x_y_ranges(left..=left + share, sample.y_range());

            paint_theme_sample(&painter.with_clip_rect(slice), sample, theme);
        }

        painter.rect_stroke(
            sample,
            CornerRadius::same(WIDGET_RADIUS),
            Stroke::new(BORDER_WIDTH, tokens.border),
            StrokeKind::Inside,
        );

        let name_top = sample.bottom() + THEME_CARD_PADDING;
        let mut name_left = sample.left();

        if chosen {
            let check = painter.text(
                pos2(name_left, name_top),
                Align2::LEFT_TOP,
                icons::DONE,
                egui::FontId::new(SMALL_SIZE, fonts::icons()),
                tokens.accent_text,
            );

            name_left = check.right() + SPACE_S;
        }

        let colour = if chosen {
            tokens.text
        } else {
            tokens.text_muted
        };
        let font = if chosen {
            egui::FontId::new(SMALL_SIZE, fonts::semibold())
        } else {
            egui::FontId::new(SMALL_SIZE, egui::FontFamily::Proportional)
        };
        let room = (sample.right() - name_left).max(0.0);

        let mut job = egui::text::LayoutJob::simple_singleline(name.to_owned(), font, colour);

        job.wrap = egui::text::TextWrapping::truncate_at_width(room);

        let galley = painter.layout_job(job);

        painter.galley(pos2(name_left, name_top), galley, colour);

        if response.has_focus() {
            paint_focus_ring(ui, rect);
        }
    }

    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    name_button(response, name, Some(chosen)).on_hover_text(hover)
}

fn paint_theme_sample(painter: &egui::Painter, rect: Rect, theme: &ThemeSample) {
    let radius = CornerRadius::same(WIDGET_RADIUS);

    painter.rect_filled(rect, radius, theme.panel);

    let bar = Rect::from_min_size(rect.min, vec2(rect.width(), SAMPLE_BAR));

    painter.rect_filled(
        bar,
        CornerRadius {
            nw: WIDGET_RADIUS,
            ne: WIDGET_RADIUS,
            sw: 0,
            se: 0,
        },
        theme.raised,
    );
    painter.hline(
        bar.x_range(),
        bar.bottom(),
        Stroke::new(BORDER_WIDTH, theme.border),
    );

    for step in 0..3 {
        let x = bar.left() + SAMPLE_INSET + step as f32 * (SAMPLE_LINE * 3.0);

        painter.circle_filled(pos2(x, bar.center().y), SAMPLE_LINE / 2.0, theme.muted);
    }

    let side = Rect::from_min_max(
        pos2(rect.left(), bar.bottom()),
        pos2(
            rect.left() + rect.width() * SAMPLE_SIDE_SHARE,
            rect.bottom(),
        ),
    );
    let line = |top: f32, share: f32, colour: Color32| {
        let left = side.left() + SAMPLE_INSET;
        let width = (side.width() - SAMPLE_INSET * 2.0) * share;

        painter.rect_filled(
            Rect::from_min_size(pos2(left, top), vec2(width, SAMPLE_LINE)),
            CornerRadius::same(1),
            colour,
        );
    };
    let first = side.top() + SAMPLE_INSET;

    line(first, 0.9, theme.text);
    line(first + SAMPLE_LINE * 2.5, 0.6, theme.muted);
    line(first + SAMPLE_LINE * 5.0, 0.75, theme.muted);

    let button = Rect::from_min_size(
        pos2(
            side.left() + SAMPLE_INSET,
            side.bottom() - SAMPLE_INSET - SAMPLE_LINE * 2.5,
        ),
        vec2((side.width() - SAMPLE_INSET * 2.0) * 0.8, SAMPLE_LINE * 2.5),
    );

    painter.rect_filled(button, CornerRadius::same(2), theme.accent);

    let view = Rect::from_min_max(pos2(side.right(), bar.bottom()), rect.max);

    painter.rect_filled(
        view,
        CornerRadius {
            nw: 0,
            ne: 0,
            sw: 0,
            se: WIDGET_RADIUS,
        },
        theme.canvas,
    );
    painter.vline(
        side.right(),
        view.y_range(),
        Stroke::new(BORDER_WIDTH, theme.border),
    );

    let grid = Stroke::new(BORDER_WIDTH, theme.grid);
    let mut y = view.bottom() - SAMPLE_GRID_STEP / 2.0;

    while y > view.top() {
        painter.hline(view.x_range(), y, grid);
        y -= SAMPLE_GRID_STEP;
    }

    let body = Rect::from_center_size(view.center(), Vec2::splat(SAMPLE_BODY));

    painter.rect(
        body,
        CornerRadius::same(2),
        theme.body,
        Stroke::new(BORDER_WIDTH, theme.edge),
        StrokeKind::Inside,
    );
}

pub fn instance_toggle(
    ui: &mut Ui,
    enabled: bool,
    kept: bool,
    name: &str,
    hover: &str,
) -> Response {
    let side = ui.spacing().interact_size.y;
    let glyph = if kept { icons::DONE } else { "" };

    let button = Button::new(icon(glyph))
        .selected(kept)
        .min_size(Vec2::splat(side));
    ui.add_enabled(enabled, Named::new(button, name).selected(kept))
        .on_hover_text(hover)
        .on_disabled_hover_text(hover)
}

pub fn removable_row(ui: &mut Ui, text: RichText, hover: &str) -> bool {
    removable_row_hovered(ui, text, hover).removed
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RemovableRow {
    pub removed: bool,
    pub hovered: bool,
}

pub fn removable_row_hovered(ui: &mut Ui, text: RichText, hover: &str) -> RemovableRow {
    let button_side = ui.spacing().interact_size.y;
    let gap = ui.spacing().item_spacing.x;

    let row = ui.horizontal_top(|ui| {
        let room = (ui.available_width() - button_side - gap).max(button_side);

        ui.allocate_ui_with_layout(vec2(room, 0.0), Layout::top_down(Align::Min), |ui| {
            ui.set_min_width(room);
            ui.set_max_width(room);
            ui.add(Label::new(text).wrap());
        });
        icon_button(ui, icons::REMOVE, hover).clicked()
    });
    RemovableRow {
        removed: row.inner,
        hovered: row.response.contains_pointer(),
    }
}

pub fn icon_text_button_width(ui: &Ui, text: &str) -> f32 {
    let label = RichText::new(text.to_owned()).text_style(TextStyle::Body);
    let label_width = unwrapped(ui, label, TextStyle::Body).size().x;
    let spacing = ui.spacing();
    ICON_SIZE + spacing.icon_spacing + label_width + 2.0 * spacing.button_padding.x
}

pub fn sized_icon_button(ui: &Ui, glyph: &str, text: &str, size: Vec2) -> Named<Button<'static>> {
    let muted = appearance::tokens(ui).text_muted;
    let label = RichText::new(text.to_owned()).text_style(TextStyle::Body);
    Named::new(
        Button::new((icon(glyph).color(muted), label)).min_size(size),
        text,
    )
}

pub fn balanced_label(ui: &mut Ui, text: RichText) -> Response {
    let widest = ui.available_width();
    let lay_out = |width: f32| {
        WidgetText::from(text.clone()).into_galley(
            ui,
            Some(TextWrapMode::Wrap),
            width,
            TextStyle::Body,
        )
    };

    let mut best = lay_out(widest);

    let rows = best.rows.len();

    if rows > 1 {
        let mut narrow = widest / rows as f32;
        let mut wide = widest;

        for _ in 0..BALANCE_STEPS {
            let middle = (narrow + wide) / 2.0;
            let galley = lay_out(middle);
            if galley.rows.len() > rows {
                narrow = middle;
            } else {
                wide = middle;
                best = galley;
            }
        }
    }
    ui.add(Label::new(best).selectable(false))
}

pub fn small_button(ui: &mut Ui, glyph: &str, text: &str) -> Named<Button<'static>> {
    let muted = appearance::tokens(ui).text_muted;
    let label = RichText::new(text.to_owned()).text_style(TextStyle::Body);
    let natural = icon_text_button_width(ui, text);
    let row = if ui.layout().main_wrap() {
        ui.max_rect().right().min(ui.clip_rect().right()) - ui.max_rect().left()
    } else {
        ui.available_width()
    };

    let wider_than_a_row = natural > row;
    let button = Button::new((
        icon(glyph).color(muted),
        label.atom_shrink(wider_than_a_row),
    ));
    Named::new(button, text)
}

pub fn button(text: impl Into<String>) -> Button<'static> {
    Button::new(RichText::new(text.into()).text_style(TextStyle::Body))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Emphasis {
    Primary,
    Danger,
}

#[derive(Clone, Copy, Debug)]
struct EmphasisLook {
    fill: Color32,
    edge: Stroke,
    text: Color32,
}

impl Emphasis {
    fn looks(self, tokens: &Tokens) -> [EmphasisLook; 3] {
        let filled = |fill| EmphasisLook {
            fill,
            edge: Stroke::NONE,
            text: tokens.text_on_accent,
        };
        match self {
            Self::Primary => [
                filled(tokens.accent),
                filled(tokens.accent_hover),
                filled(tokens.accent_pressed),
            ],

            Self::Danger => {
                let edged = |fill| EmphasisLook {
                    edge: Stroke::new(BORDER_WIDTH, fill),
                    ..filled(fill)
                };
                [
                    EmphasisLook {
                        fill: Color32::TRANSPARENT,
                        edge: Stroke::new(BORDER_WIDTH, tokens.danger),
                        text: tokens.error,
                    },
                    edged(tokens.danger_hover),
                    edged(tokens.danger_pressed),
                ]
            }
        }
    }
}

pub struct EmphasizedButton {
    glyph: Option<String>,
    text: String,
    emphasis: Emphasis,
    min_size: Vec2,
}

pub type PrimaryButton = EmphasizedButton;

impl EmphasizedButton {
    fn new(glyph: Option<&str>, text: impl Into<String>, emphasis: Emphasis) -> Self {
        Self {
            glyph: glyph.map(str::to_owned),
            text: text.into(),
            emphasis,
            min_size: Vec2::ZERO,
        }
    }

    pub fn min_size(mut self, size: Vec2) -> Self {
        self.min_size = size;
        self
    }
}

impl Widget for EmphasizedButton {
    fn ui(self, ui: &mut Ui) -> Response {
        let tokens = appearance::tokens(ui);
        let [rest, hover, pressed] = self.emphasis.looks(&tokens);

        let response = ui
            .scope(|ui| {
                let widgets = &mut ui.visuals_mut().widgets;

                for (state, look) in [
                    (&mut widgets.inactive, rest),
                    (&mut widgets.hovered, hover),
                    (&mut widgets.active, pressed),
                    (&mut widgets.open, pressed),
                ] {
                    state.bg_fill = look.fill;
                    state.weak_bg_fill = look.fill;
                    state.bg_stroke = look.edge;
                    state.fg_stroke = Stroke::new(BORDER_WIDTH, look.text);
                }

                let text = RichText::new(self.text.clone());
                let button = match &self.glyph {
                    Some(glyph) => Button::new((icon(glyph), text)),
                    None => Button::new(text),
                };
                ui.add(Named::new(
                    button.min_size(self.min_size),
                    self.text.as_str(),
                ))
            })
            .inner;

        if response.has_focus() {
            paint_focus_ring(ui, response.rect.expand(FOCUS_GAP));
        }

        if self.emphasis == Emphasis::Primary && ui.is_enabled() {
            ui.data_mut(|data| data.insert_temp(primary_action_key(), response.id));
        }
        response
    }
}

pub fn primary_button(_ui: &Ui, text: impl Into<String>) -> PrimaryButton {
    EmphasizedButton::new(None, text, Emphasis::Primary)
}

pub fn primary_icon_button(_ui: &Ui, glyph: &str, text: &str) -> PrimaryButton {
    EmphasizedButton::new(Some(glyph), text, Emphasis::Primary)
}

pub fn danger_button(text: impl Into<String>) -> EmphasizedButton {
    EmphasizedButton::new(None, text, Emphasis::Danger)
}

pub fn paint_focus_ring(ui: &Ui, rect: Rect) {
    let focus = appearance::tokens(ui).focus;

    paint_focus_ring_in(ui.painter(), rect, f32::from(WIDGET_RADIUS), focus);
}

pub fn paint_focus_ring_in(painter: &Painter, rect: Rect, radius: f32, colour: Color32) {
    painter.rect_stroke(
        rect,
        radius + FOCUS_GAP,
        Stroke::new(FOCUS_WIDTH, colour),
        StrokeKind::Outside,
    );
}

pub fn escape_cancels(ui: &Ui, field: &Response) -> bool {
    (field.has_focus() || field.lost_focus())
        && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
}

pub fn leave_on_escape(ui: &Ui, field: &Response) {
    if escape_cancels(ui, field) {
        field.surrender_focus();
    }
}

pub fn text_field<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let tokens = appearance::tokens(ui);
    ui.scope(|ui| {
        let visuals = ui.visuals_mut();

        visuals.widgets.inactive.bg_stroke = Stroke::new(BORDER_WIDTH, tokens.field_border);
        visuals.widgets.hovered.bg_stroke = Stroke::new(BORDER_WIDTH, tokens.text_muted);
        visuals.selection.stroke = Stroke::new(FOCUS_WIDTH, tokens.focus);
        add(ui)
    })
    .inner
}

pub fn strong(text: impl Into<String>) -> RichText {
    RichText::new(text).family(fonts::semibold())
}

pub struct Segment<'a> {
    pub label: &'a str,
    pub hover: &'a str,
    pub refusal: Option<&'a str>,
}

pub fn segmented(ui: &mut Ui, choices: &[(&str, &str)], selected: usize) -> Option<usize> {
    let segments: Vec<Segment<'_>> = choices
        .iter()
        .map(|(label, hover)| Segment {
            label,
            hover,
            refusal: None,
        })
        .collect();
    segmented_with(ui, &segments, selected)
}

pub fn segmented_with(ui: &mut Ui, segments: &[Segment<'_>], selected: usize) -> Option<usize> {
    if segmented_width(ui, segments) > ui.available_width() + WIDTH_CHANGE {
        segmented_menu(ui, segments, selected)
    } else {
        segmented_row(ui, segments, selected)
    }
}

fn segmented_width(ui: &Ui, segments: &[Segment<'_>]) -> f32 {
    let padding = ui.spacing().button_padding.x;
    let labels: f32 = segments
        .iter()
        .map(|segment| {
            unwrapped(ui, RichText::new(segment.label), TextStyle::Button)
                .size()
                .x
                + 2.0 * padding
        })
        .sum();
    let gaps = SPACE_XS * segments.len().saturating_sub(1) as f32;
    labels + gaps + 2.0 * f32::from(SEGMENT_INSET)
}

fn offered(response: Response, segment: &Segment<'_>) -> Response {
    let response = if segment.hover.is_empty() {
        response
    } else {
        response.on_hover_text(segment.hover)
    };
    match segment.refusal {
        Some(refusal) => response.on_disabled_hover_text(refusal),
        None => response,
    }
}

fn segmented_menu(ui: &mut Ui, segments: &[Segment<'_>], selected: usize) -> Option<usize> {
    let mut chosen = None;
    let current = segments.get(selected).map_or("", |segment| segment.label);
    let salt: Vec<&str> = segments.iter().map(|segment| segment.label).collect();
    let width = ui.available_width();

    combo(("segmented", salt), current)
        .width(width)
        .show(ui, |ui| {
            for (index, segment) in segments.iter().enumerate() {
                let response = ui
                    .add_enabled_ui(segment.refusal.is_none(), |ui| {
                        menu_option(ui, index == selected, segment.label)
                    })
                    .inner;
                let response = offered(response, segment);

                if response.clicked() && index != selected {
                    chosen = Some(index);
                }
            }
        });
    chosen
}

fn segmented_row(ui: &mut Ui, segments: &[Segment<'_>], selected: usize) -> Option<usize> {
    let tokens = appearance::tokens(ui);
    let (thumb, thumb_edge) = segment_thumb(ui, &tokens);
    let mut chosen = None;

    Frame::new()
        .fill(tokens.button)
        .corner_radius(CornerRadius::same(WIDGET_RADIUS))
        .inner_margin(Margin::same(SEGMENT_INSET))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = SPACE_XS;

                if !appearance::is_high_contrast(ui) {
                    ui.visuals_mut().widgets.hovered.bg_stroke = Stroke::NONE;
                }

                let segment_height = CONTROL_HEIGHT - 2.0 * f32::from(SEGMENT_INSET);

                for (index, segment) in segments.iter().enumerate() {
                    let current = index == selected;
                    let color = if current {
                        tokens.text
                    } else {
                        tokens.text_muted
                    };
                    let mut button = Button::new(RichText::new(segment.label).color(color))
                        .min_size(vec2(0.0, segment_height))
                        .corner_radius(CornerRadius::same(WIDGET_RADIUS - SEGMENT_INSET as u8));

                    button = if current {
                        button.fill(thumb).stroke(thumb_edge)
                    } else {
                        button.frame_when_inactive(false)
                    };

                    let named = Named::new(button, segment.label).selected(current);
                    let response =
                        offered(ui.add_enabled(segment.refusal.is_none(), named), segment);

                    if response.clicked() && !current {
                        chosen = Some(index);
                    }
                }
            });
        });
    chosen
}

fn segment_thumb(ui: &Ui, tokens: &Tokens) -> (Color32, Stroke) {
    let fill = if ui.visuals().dark_mode {
        tokens.pressed
    } else {
        tokens.raised
    };
    let edge = if appearance::is_high_contrast(ui) {
        tokens.text
    } else {
        tokens.border_strong
    };
    (fill, Stroke::new(BORDER_WIDTH, edge))
}

pub fn key_cap(ui: &mut Ui, keys: &str) -> Response {
    let tokens = appearance::tokens(ui);
    let backwards = ui.layout().prefer_right_to_left();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = SPACE_XS;
        ui.spacing_mut().interact_size.y = 0.0;

        let mut keys: Vec<&str> = keys.split('+').filter(|key| !key.is_empty()).collect();

        if backwards {
            keys.reverse();
        }

        for key in keys {
            Frame::new()
                .fill(tokens.button)
                .stroke(Stroke::new(BORDER_WIDTH, tokens.border))
                .corner_radius(CornerRadius::same(SMALL_RADIUS))
                .inner_margin(KEY_CAP_MARGIN)
                .show(ui, |ui| {
                    ui.add(
                        Label::new(
                            RichText::new(key)
                                .text_style(TextStyle::Small)
                                .color(tokens.text_muted),
                        )
                        .selectable(false),
                    );
                });
        }
    })
    .response
    .on_hover_text(keys)
}

pub fn empty_state<R: Default>(
    ui: &mut Ui,
    glyph: &str,
    text: &str,
    actions: impl FnOnce(&mut Ui) -> R,
) -> R {
    let mut actions = Some(actions);
    let mut inner = None;

    empty_state_dyn(ui, glyph, text, &mut |ui| {
        if let Some(actions) = actions.take() {
            inner = Some(actions(ui));
        }
    });
    inner.unwrap_or_default()
}

fn empty_state_dyn(ui: &mut Ui, glyph: &str, text: &str, actions: &mut dyn FnMut(&mut Ui)) {
    let tokens = appearance::tokens(ui);

    Frame::new()
        .inner_margin(EMPTY_STATE_MARGIN)
        .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                icon_label(ui, glyph, tokens.text_muted);
                ui.add(Label::new(RichText::new(text).color(tokens.text_muted)).wrap());
            });
            ui.add_space(SPACE_S);
            ui.horizontal_wrapped(actions);
        });
}

pub fn stepper(
    ui: &mut Ui,
    value: &str,
    smaller: (&str, bool),
    larger: (&str, bool),
) -> Option<i8> {
    let mut step = None;

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = SPACE_XS;

        let (smaller_name, can_shrink) = smaller;

        if ui
            .add_enabled_ui(can_shrink, |ui| {
                icon_button(ui, icons::SUBTRACT, smaller_name)
            })
            .inner
            .clicked()
        {
            step = Some(-1);
        }

        ui.add(
            Label::new(RichText::new(value).family(fonts::medium()))
                .selectable(false)
                .wrap_mode(TextWrapMode::Extend),
        );

        let (larger_name, can_grow) = larger;

        if ui
            .add_enabled_ui(can_grow, |ui| icon_button(ui, icons::ADD, larger_name))
            .inner
            .clicked()
        {
            step = Some(1);
        }
    });
    step
}

pub fn panel_header<R: Default>(
    ui: &mut Ui,
    glyph: &str,
    title: &str,
    actions: impl FnOnce(&mut Ui) -> R,
) -> R {
    let mut actions = Some(actions);
    let mut inner = None;

    panel_header_dyn(ui, glyph, title, &mut |ui| {
        if let Some(actions) = actions.take() {
            inner = Some(actions(ui));
        }
    });
    inner.unwrap_or_default()
}

fn panel_header_dyn(ui: &mut Ui, glyph: &str, title: &str, actions: &mut dyn FnMut(&mut Ui)) {
    let tokens = appearance::tokens(ui);
    let width_id = ui.scope_id().with((PANEL_HEADER_WIDTH, title));
    let spacing = ui.spacing().item_spacing.x;
    let heading = |ui: &mut Ui| {
        icon_label(ui, glyph, tokens.text_muted);

        let title = RichText::new(title).font(egui::FontId::new(TITLE_SIZE, fonts::semibold()));

        ui.add(Label::new(title).selectable(false));
        ui.min_rect().width()
    };
    let trailing = |ui: &mut Ui| {
        actions(ui);
        ui.min_rect().width()
    };

    let (heading_width, actions_width) = if remembered_width(ui, width_id) <= ui.available_width() {
        Sides::new().show(ui, heading, trailing)
    } else {
        let heading_width = ui.horizontal(heading).inner;
        let row = vec2(ui.available_width(), ui.spacing().interact_size.y);
        let actions_width = ui
            .allocate_ui_with_layout(row, Layout::right_to_left(Align::Center), trailing)
            .inner;
        (heading_width, actions_width)
    };

    remember_width(ui, width_id, heading_width + spacing + actions_width);
}

pub const CHOOSE_IN_VIEW: &str = "Choose in the view";

pub trait GuidePage {
    fn title(&self) -> &'static str;

    fn ask(&self, ctx: &egui::Context);
}

pub struct PanelTitle<'a> {
    pub glyph: &'a str,
    pub title: &'a str,
    pub close: &'a str,
    pub help: Option<&'a dyn GuidePage>,
}

pub struct SidePanel<H, R> {
    pub closed: bool,
    pub actions: H,
    pub inner: R,
}

pub fn side_panel<H: Default, R: Default>(
    ui: &mut Ui,
    room: f32,
    panel: RightPanel,
    title: &PanelTitle<'_>,
    actions: impl FnOnce(&mut Ui) -> H,
    add: impl FnOnce(&mut Ui) -> R,
) -> SidePanel<H, R> {
    side_panel_parts(ui, room, panel, title, actions, |ui| {
        panel_scroll(ui, panel.id, add)
    })
}

pub fn side_panel_parts<H: Default, R: Default>(
    ui: &mut Ui,
    room: f32,
    panel: RightPanel,
    title: &PanelTitle<'_>,
    actions: impl FnOnce(&mut Ui) -> H,
    add: impl FnOnce(&mut Ui) -> R,
) -> SidePanel<H, R> {
    let mut actions = Some(actions);
    let mut add = Some(add);
    let mut action_result = None;
    let mut inner = None;

    let closed = side_panel_parts_dyn(
        ui,
        room,
        panel,
        title,
        &mut |ui| {
            if let Some(actions) = actions.take() {
                action_result = Some(actions(ui));
            }
        },
        &mut |ui| {
            if let Some(add) = add.take() {
                inner = Some(add(ui));
            }
        },
    );
    SidePanel {
        closed,
        actions: action_result.unwrap_or_default(),
        inner: inner.unwrap_or_default(),
    }
}

fn side_panel_parts_dyn(
    ui: &mut Ui,
    room: f32,
    panel: RightPanel,
    title: &PanelTitle<'_>,
    actions: &mut dyn FnMut(&mut Ui),
    add: &mut dyn FnMut(&mut Ui),
) -> bool {
    panel.show(ui, room, |ui| {
        ui.add_space(SPACE_S);

        let mut closed = false;

        panel_header_dyn(ui, title.glyph, title.title, &mut |ui| {
            closed = icon_button(ui, icons::CLOSE, title.close).clicked();

            if let Some(page) = title.help {
                help_button(ui, page);
            }

            actions(ui);
        });
        ui.add_space(SPACE_S);
        add(ui);
        closed
    })
}

pub fn panel_footer<R: Default>(ui: &mut Ui, id: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    let mut add = Some(add);
    let mut inner = None;

    panel_footer_dyn(ui, id, &mut |ui| {
        if let Some(add) = add.take() {
            inner = Some(add(ui));
        }
    });
    inner.unwrap_or_default()
}

fn panel_footer_dyn(ui: &mut Ui, id: &str, add: &mut dyn FnMut(&mut Ui)) {
    egui::Panel::bottom(Id::unique(id).with(PANEL_FOOTER))
        .show_separator_line(false)
        .show(ui, add);
}

pub fn follow_keyboard_focus(ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    let Some(id) = ctx.memory(|memory| memory.focused()) else {
        return;
    };
    let pointer_acting =
        ctx.input(|input| input.pointer.any_pressed() || input.pointer.any_released());

    if pointer_acting {
        return;
    }

    let Some(response) = ctx.read_response(id) else {
        return;
    };

    if !response.gained_focus() {
        return;
    }

    let within = ui.min_rect().contains(response.rect.center());

    if within && !ui.clip_rect().contains_rect(response.rect) {
        ui.scroll_to_rect(response.rect, None);
    }
}

pub fn panel_scroll<R: Default>(
    ui: &mut Ui,
    id_salt: impl AsIdSalt,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    scrolled_panel(ui, ScrollArea::vertical().id_salt(id_salt), add)
}

pub fn panel_scroll_following_the_end<R: Default>(
    ui: &mut Ui,
    id_salt: impl AsIdSalt,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    scrolled_panel(
        ui,
        ScrollArea::vertical()
            .id_salt(id_salt)
            .stick_to_bottom(true),
        add,
    )
}

fn scrolled_panel<R: Default>(ui: &mut Ui, area: ScrollArea, add: impl FnOnce(&mut Ui) -> R) -> R {
    let mut add = Some(add);
    let mut inner = None;

    scrolled_panel_dyn(ui, area, &mut |ui| {
        if let Some(add) = add.take() {
            inner = Some(add(ui));
        }
    });
    inner.unwrap_or_default()
}

fn scrolled_panel_dyn(ui: &mut Ui, area: ScrollArea, add: &mut dyn FnMut(&mut Ui)) {
    area.auto_shrink([false, true])
        .scroll_bar_visibility(ScrollBarVisibility::AlwaysVisible)
        .show(ui, |ui| {
            add(ui);
            follow_keyboard_focus(ui);
        });
}

fn primary_action_key() -> Id {
    Id::unique("dialog-primary-action")
}

fn focus_primary_action(ctx: &egui::Context) {
    let primary = ctx.data(|data| data.get_temp::<Id>(primary_action_key()));
    let nothing_focused = ctx.memory(|memory| memory.focused().is_none());

    if let Some(primary) = primary
        && nothing_focused
    {
        ctx.memory_mut(|memory| memory.request_focus(primary));
        ctx.request_repaint();
    }
}

pub fn link(ui: &mut Ui, text: &str, style: Option<TextStyle>) -> Response {
    let tokens = appearance::tokens(ui);
    let mut rich = RichText::new(text).color(tokens.accent_text).underline();

    if let Some(style) = style {
        rich = rich.text_style(style);
    }
    link_from(ui, text, Label::new(rich))
}

pub fn truncated_link(ui: &mut Ui, text: &str) -> Response {
    let tokens = appearance::tokens(ui);
    let rich = RichText::new(text).color(tokens.accent_text).underline();
    link_from(ui, text, Label::new(rich).truncate())
}

fn link_from(ui: &mut Ui, text: &str, label: Label) -> Response {
    let tokens = appearance::tokens(ui);
    let response = ui.add(label.selectable(false).sense(Sense::click()));

    response.widget_info(|| WidgetInfo::labeled(Role::Link, true, text));

    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);

        let stroke = Stroke::new(UNDERLINE_WIDTH * 2.0, tokens.accent_text);

        ui.painter()
            .hline(response.rect.x_range(), response.rect.bottom(), stroke);
    }

    if response.has_focus() {
        paint_focus_ring(ui, response.rect);
    }
    response
}

pub fn link_label(ui: &mut Ui, text: impl Into<WidgetText>) -> Response {
    let response = ui.add(Label::new(text).selectable(false).sense(Sense::click()));

    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);

        let stroke = Stroke::new(UNDERLINE_WIDTH, ui.visuals().text_color());

        ui.painter()
            .hline(response.rect.x_range(), response.rect.bottom(), stroke);
    }
    response
}

pub fn pill(ui: &mut Ui, tone: Tone, text: impl Into<String>) -> Response {
    let tokens = appearance::tokens(ui);
    let text = RichText::new(text)
        .text_style(TextStyle::Small)
        .color(tone.color(&tokens));
    let natural = pill_room(&[unwrapped(ui, text.clone(), TextStyle::Small)], 0.0);
    let room = vec2(natural.x.min(ui.max_rect().width()), natural.y);
    ui.allocate_ui(room, |ui| {
        pill_frame(&tokens, tone)
            .show(ui, |ui| ui.add(Label::new(text).selectable(false)))
            .inner
    })
    .inner
}

pub fn status_pill(ui: &mut Ui, tone: Tone, text: impl Into<String>) -> Response {
    status_pill_parts(ui, tone, text).0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PillRole<'a> {
    Shown,
    Named(&'a str),
    Button(&'a str),
}

pub fn glyph_pill(
    ui: &mut Ui,
    tone: Tone,
    glyph: &str,
    text: impl Into<String>,
    role: PillRole<'_>,
) -> Response {
    glyph_pill_sized(
        ui,
        tone,
        glyph,
        text.into(),
        ui.spacing().interact_size.y,
        role,
    )
}

pub fn count_pill(
    ui: &mut Ui,
    tone: Tone,
    glyph: &str,
    count: usize,
    role: PillRole<'_>,
) -> Response {
    glyph_pill_sized(ui, tone, glyph, count.to_string(), 0.0, role)
}

pub fn count_pill_height(ui: &Ui) -> f32 {
    let icon = RichText::new(icons::INFO).font(icon_font(SMALL_SIZE));
    let digits = RichText::new("0").text_style(TextStyle::Small);
    pill_room(
        &[
            unwrapped(ui, icon, TextStyle::Small),
            unwrapped(ui, digits, TextStyle::Small),
        ],
        0.0,
    )
    .y
}

pub fn status_pill_width(ui: &Ui, glyph: &str, text: &str) -> f32 {
    let icon = RichText::new(glyph).font(icon_font(SMALL_SIZE));
    let text = RichText::new(text).text_style(TextStyle::Small);
    pill_room(
        &[
            unwrapped(ui, icon, TextStyle::Small),
            unwrapped(ui, text, TextStyle::Small),
        ],
        ui.spacing().interact_size.y,
    )
    .x
}

fn glyph_pill_sized(
    ui: &mut Ui,
    tone: Tone,
    glyph: &str,
    text: String,
    row_height: f32,
    role: PillRole<'_>,
) -> Response {
    let tokens = appearance::tokens(ui);
    let color = tone.color(&tokens);
    let icon = RichText::new(glyph)
        .font(icon_font(SMALL_SIZE))
        .color(color);
    let text = RichText::new(text)
        .text_style(TextStyle::Small)
        .color(color);

    let room = pill_room(
        &[
            unwrapped(ui, icon.clone(), TextStyle::Small),
            unwrapped(ui, text.clone(), TextStyle::Small),
        ],
        row_height,
    );
    let hidden_text = role != PillRole::Shown;

    let response = ui
        .allocate_ui(room, |ui| {
            pill_frame(&tokens, tone).show(ui, |ui| {
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = PILL_ICON_GAP;

                    let glyph = ui.add(Label::new(icon).selectable(false));

                    decorative(ui, &glyph);

                    let label = ui.add(Label::new(text).selectable(false));

                    if hidden_text {
                        decorative(ui, &label);
                    }
                });
            })
        })
        .inner
        .response;
    match role {
        PillRole::Shown => response,

        PillRole::Named(name) => {
            response.widget_info(|| WidgetInfo::labeled(Role::Label, true, name));
            response
        }

        PillRole::Button(name) => {
            let response = response
                .interact(Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            let stroke = if response.has_focus() {
                Stroke::new(FOCUS_WIDTH, tokens.focus)
            } else if response.is_pointer_button_down_on() {
                Stroke::new(FOCUS_WIDTH, color)
            } else if response.hovered() {
                Stroke::new(BORDER_WIDTH, color)
            } else {
                Stroke::new(BORDER_WIDTH, color.gamma_multiply(BUTTON_PILL_OUTLINE))
            };

            ui.painter().rect_stroke(
                response.rect,
                CornerRadius::same(PILL_RADIUS),
                stroke,
                StrokeKind::Inside,
            );
            name_button(response, name, None)
        }
    }
}

pub fn announced_status_pill(ui: &mut Ui, tone: Tone, text: impl Into<String>) -> Response {
    let (pill, label) = status_pill_parts(ui, tone, text);

    announced(ui, &label, tone == Tone::Error);
    pill
}

fn status_pill_parts(ui: &mut Ui, tone: Tone, text: impl Into<String>) -> (Response, Response) {
    let tokens = appearance::tokens(ui);
    let color = tone.color(&tokens);
    let icon = RichText::new(tone.icon())
        .font(icon_font(SMALL_SIZE))
        .color(color);
    let text = RichText::new(text)
        .text_style(TextStyle::Small)
        .color(color);

    let room = pill_room(
        &[
            unwrapped(ui, icon.clone(), TextStyle::Small),
            unwrapped(ui, text.clone(), TextStyle::Small),
        ],
        ui.spacing().interact_size.y,
    );
    let shown = ui
        .allocate_ui(room, |ui| {
            pill_frame(&tokens, tone).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = PILL_ICON_GAP;

                    let glyph = ui.add(Label::new(icon).selectable(false));

                    decorative(ui, &glyph);
                    ui.add(Label::new(text).selectable(false))
                })
                .inner
            })
        })
        .inner;
    (shown.response, shown.inner)
}

fn pill_frame(tokens: &Tokens, tone: Tone) -> Frame {
    Frame::new()
        .fill(tone.fill(tokens))
        .corner_radius(CornerRadius::same(PILL_RADIUS))
        .inner_margin(PILL_MARGIN)
}

fn pill_room(parts: &[Arc<Galley>], row_height: f32) -> Vec2 {
    let gaps = PILL_ICON_GAP * parts.len().saturating_sub(1) as f32;
    let width = parts.iter().map(|part| part.size().x).sum::<f32>() + gaps;
    let height = parts
        .iter()
        .map(|part| part.size().y)
        .fold(row_height, f32::max);
    vec2(width, height) + PILL_MARGIN.sum()
}

pub fn callout<R>(ui: &mut Ui, tone: Tone, add: impl FnOnce(&mut Ui) -> R) {
    let mut add = Some(add);

    callout_dyn(ui, tone, &mut |ui| {
        if let Some(add) = add.take() {
            let _ = add(ui);
        }
    });
}

pub fn announced_callout(ui: &mut Ui, tone: Tone, text: &str, urgent: bool) {
    let mut response = None;

    callout_dyn(ui, tone, &mut |ui| {
        response = Some(ui.label(text));
    });

    if let Some(response) = response {
        announced(ui, &response, urgent);
    }
}

fn callout_dyn(ui: &mut Ui, tone: Tone, add: &mut dyn FnMut(&mut Ui)) {
    let tokens = appearance::tokens(ui);

    Frame::new()
        .fill(tone.fill(&tokens))
        .corner_radius(CornerRadius::same(WIDGET_RADIUS))
        .inner_margin(CALLOUT_MARGIN)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                icon_label(ui, tone.icon(), tone.color(&tokens));
                ui.vertical(add);
            });
        });
}

pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let mut prepared = begin_card(ui);

    let inner = add(&mut prepared.content_ui);

    prepared.end(ui);
    inner
}

fn begin_card(ui: &mut Ui) -> egui::frame::Prepared {
    let tokens = appearance::tokens(ui);
    let fill = if ui.layer_id().order == Order::Background {
        tokens.raised
    } else {
        tokens.panel
    };

    let mut prepared = Frame::new()
        .fill(fill)
        .stroke(surface_edge(ui, &tokens))
        .corner_radius(CornerRadius::same(CARD_RADIUS))
        .inner_margin(CARD_MARGIN)
        .begin(ui);

    prepared
        .content_ui
        .set_width(prepared.content_ui.available_width());
    prepared
}

pub fn well<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let mut prepared = begin_well(ui);

    let inner = add(&mut prepared.content_ui);

    prepared.end(ui);
    inner
}

fn begin_well(ui: &mut Ui) -> egui::frame::Prepared {
    let tokens = appearance::tokens(ui);
    let mut prepared = Frame::new()
        .fill(tokens.sunken)
        .stroke(surface_edge(ui, &tokens))
        .corner_radius(CornerRadius::same(WIDGET_RADIUS))
        .inner_margin(WELL_MARGIN)
        .begin(ui);

    prepared
        .content_ui
        .set_width(prepared.content_ui.available_width());
    prepared
}

pub fn divider_stroke(ui: &Ui) -> Stroke {
    let edge = appearance::tokens(ui).border_strong;
    let colour = if appearance::is_high_contrast(ui) {
        edge
    } else {
        edge.gamma_multiply(DIVIDER_STRENGTH)
    };
    Stroke::new(BORDER_WIDTH, colour)
}

fn surface_edge(ui: &Ui, tokens: &Tokens) -> Stroke {
    if appearance::is_high_contrast(ui) {
        Stroke::new(BORDER_WIDTH, tokens.border)
    } else {
        Stroke::NONE
    }
}

pub fn column_caption(ui: &mut Ui, text: &str) {
    let tokens = appearance::tokens(ui);

    ui.add(
        Label::new(
            RichText::new(text)
                .text_style(TextStyle::Small)
                .color(tokens.text_muted),
        )
        .selectable(false),
    );
}

pub fn caption(ui: &mut Ui, text: &str) {
    let tokens = appearance::tokens(ui);
    let room = ui
        .data(|data| data.get_temp::<f32>(Id::unique(CAPTION_ROOM_KEY)))
        .unwrap_or(f32::INFINITY);

    let galley = WidgetText::from(RichText::new(text).color(tokens.text_muted)).into_galley(
        ui,
        Some(TextWrapMode::Wrap),
        room,
        TextStyle::Body,
    );
    let label = ui.add(Label::new(galley).selectable(false));
    let key = ui.unique_id().with(CAPTION_KEY);
    let caption = Caption {
        label: label.id,
        rect: label.rect,
        pass: ui.ctx().cumulative_pass_nr(),
    };

    ui.data_mut(|data| data.insert_temp(key, caption));
}

#[derive(Clone, Copy, Debug)]
struct Caption {
    label: Id,
    rect: Rect,
    pass: u64,
}

fn last_caption(ui: &Ui) -> Option<Caption> {
    ui.stack().iter().find_map(|level| {
        ui.data(|data| data.get_temp::<Caption>(level.unique_id.with(CAPTION_KEY)))
    })
}

pub fn tie_to_caption(ui: &Ui, field: &Response) {
    if let Some(caption) = last_caption(ui) {
        field.clone().labelled_by(caption.label);
    }
}

pub fn row_caption(ui: &Ui) -> Option<Rect> {
    let row_top = ui.cursor().top();
    let row = Rangef::new(row_top, row_top + ui.spacing().interact_size.y);

    last_caption(ui)
        .filter(|caption| caption.pass == ui.ctx().cumulative_pass_nr())
        .filter(|caption| caption.rect.y_range().intersects(row))
        .map(|caption| caption.rect)
}

pub fn section_title(text: &str) -> RichText {
    RichText::new(text).text_style(TextStyle::Name(SECTION.into()))
}

pub fn properties<R: Default>(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    let mut add = Some(add);
    let mut inner = None;

    properties_dyn(ui, Id::unique(("properties", id)), &mut |ui| {
        if let Some(add) = add.take() {
            inner = Some(add(ui));
        }
    });
    inner.unwrap_or_default()
}

fn properties_dyn(ui: &mut Ui, id: Id, add: &mut dyn FnMut(&mut Ui)) {
    let room_key = Id::unique(CAPTION_ROOM_KEY);
    let value_room = ui.available_width() - FIELD_WIDTH - PROPERTY_SPACING[0];
    let caption_room = value_room.max(CAPTION_WIDTH);
    let least_caption = if value_room < CAPTION_WIDTH {
        0.0
    } else {
        CAPTION_WIDTH
    };
    let outer_room = ui.data(|data| data.get_temp::<f32>(room_key));

    ui.data_mut(|data| data.insert_temp(room_key, caption_room));

    let outside = ui.style().wrap_mode;

    ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);

    Grid::new(id)
        .num_columns(2)
        .spacing(PROPERTY_SPACING)
        .min_col_width(least_caption)
        .show(ui, |ui| {
            let grid = ui.unique_id().with(PROPERTY_GRID_KEY);

            ui.data_mut(|data| data.insert_temp(grid, PropertyGrid));
            add(ui);
        });

    ui.style_mut().wrap_mode = outside;
    ui.data_mut(|data| match outer_room {
        Some(room) => {
            data.insert_temp(room_key, room);
        }

        None => data.remove::<f32>(room_key),
    });
}

#[derive(Clone, Copy)]
struct PropertyGrid;

pub fn control_width(ui: &Ui) -> f32 {
    ui.available_width().min(WIDEST_CONTROL)
}

fn property_control_width(ui: &Ui) -> Option<f32> {
    let grid = ui.unique_id().with(PROPERTY_GRID_KEY);

    ui.data(|data| data.get_temp::<PropertyGrid>(grid))
        .map(|_| control_width(ui))
}

fn width_beside_a_button(ui: &Ui) -> f32 {
    let spacing = ui.spacing();
    let room = ui.available_width() - spacing.interact_size.y - spacing.item_spacing.x;

    room.clamp(LEAST_COMBO_WIDTH, spacing.combo_width)
}

fn paint_combo_caret(ui: &Ui, rect: Rect, visuals: &WidgetVisuals, _open: bool) {
    let caret = title_caret(ui);

    ui.painter().galley_with_override_text_color(
        rect.center() - caret.size() / 2.0,
        caret,
        visuals.fg_stroke.color,
    );
}

pub fn property<R>(ui: &mut Ui, text: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    caption(ui, text);

    let inner = add(ui);

    ui.end_row();
    inner
}

pub fn error_row(ui: &mut Ui, text: &str) {
    ui.label("");
    error_text(ui, text);
    ui.end_row();
}

pub fn error_text(ui: &mut Ui, text: &str) -> Response {
    let error = ui.visuals().error_fg_color;
    ui.horizontal_wrapped(|ui| {
        icon_label(ui, icons::FAILED, error);
        ui.colored_label(error, text);
    })
    .response
}

pub fn note_text(ui: &mut Ui, text: &str) -> Response {
    let muted = appearance::tokens(ui).text_muted;
    ui.horizontal_wrapped(|ui| {
        icon_label(ui, icons::INFO, muted);
        ui.colored_label(muted, text);
    })
    .response
}

pub fn choose_in_view(ui: &mut Ui, hover: &str) -> bool {
    let button = small_button(ui, icons::CHOOSE_IN_VIEW, CHOOSE_IN_VIEW);
    ui.add(button).on_hover_text(hover).clicked()
}

pub struct SectionAction<'a> {
    pub glyph: &'a str,
    pub hover: &'a str,
}

pub fn reveal_section(ctx: &egui::Context, id: &str) {
    set_section_open(ctx, id, true);
}

pub fn set_section_open(ctx: &egui::Context, id: &str, open: bool) {
    let mut state = CollapsingState::load_with_default_open(ctx, Id::unique(("section", id)), true);

    if state.is_open() != open {
        state.set_open(open);
        state.store(ctx);
    }
}

pub fn is_section_open(ctx: &egui::Context, id: &str) -> bool {
    CollapsingState::load_with_default_open(ctx, Id::unique(("section", id)), true).is_open()
}

pub fn section(
    ui: &mut Ui,
    id: &str,
    title: &str,
    count: Option<usize>,
    action: Option<SectionAction<'_>>,
    body: impl FnOnce(&mut Ui),
) -> bool {
    let header = SectionHeader {
        title,
        count,
        action,
        explanation: None,
    };
    let mut body = Some(body);

    section_with(ui, id, header, &mut |ui| {
        if let Some(body) = body.take() {
            body(ui);
        }
    })
}

pub fn panel_section(
    ui: &mut Ui,
    id: &str,
    header: SectionHeader<'_>,
    body: impl FnOnce(&mut Ui),
) -> bool {
    let mut body = Some(body);

    section_with(ui, id, header, &mut |ui| {
        if let Some(body) = body.take() {
            body(ui);
        }
    })
}

pub struct SectionHeader<'a> {
    pub title: &'a str,
    pub count: Option<usize>,
    pub action: Option<SectionAction<'a>>,
    pub explanation: Option<&'a str>,
}

fn section_with(
    ui: &mut Ui,
    id: &str,
    header: SectionHeader<'_>,
    body: &mut dyn FnMut(&mut Ui),
) -> bool {
    let tokens = appearance::tokens(ui);
    let mut state =
        CollapsingState::load_with_default_open(ui.ctx(), Id::unique(("section", id)), true);

    let row = |ui: &mut Ui| {
        ui.horizontal(|ui| {
            let chevron = if state.is_open() {
                icons::EXPANDED
            } else {
                icons::COLLAPSED
            };
            let button = ui.add(Named::new(
                Button::new((
                    icon(chevron).color(tokens.text_muted),
                    section_title(header.title),
                ))
                .frame_when_inactive(false),
                header.title,
            ));
            let button = match header.explanation {
                Some(explanation) => button.on_hover_text(explanation),
                None => button,
            };

            if let Some(count) = header.count {
                match header.explanation {
                    Some(_) => {
                        pill(ui, Tone::Neutral, count.to_string());
                    }

                    None => {
                        ui.add(
                            Label::new(
                                RichText::new(count.to_string())
                                    .text_style(TextStyle::Small)
                                    .color(tokens.text_muted),
                            )
                            .selectable(false),
                        );
                    }
                }
            }

            let acted = ui
                .with_layout(Layout::right_to_left(Align::Center), |ui| {
                    header
                        .action
                        .is_some_and(|action| icon_button(ui, action.glyph, action.hover).clicked())
                })
                .inner;
            (button.clicked(), acted)
        })
        .inner
    };
    let (toggled, acted) = match header.explanation {
        Some(_) => {
            Frame::new()
                .fill(tokens.raised)
                .stroke(surface_edge(ui, &tokens))
                .corner_radius(CornerRadius::same(WIDGET_RADIUS))
                .inner_margin(SECTION_BAND_MARGIN)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    row(ui)
                })
                .inner
        }

        None => row(ui),
    };

    if toggled {
        state.toggle(ui);
    }

    if acted {
        state.set_open(true);
    }

    state.show_body_unindented(ui, |ui| {
        body(ui);
    });
    state.store(ui.ctx());
    acted
}

pub fn menu_room(ui: &Ui) -> f32 {
    let screen = ui.ctx().content_rect();
    let margin = ui.spacing().menu_margin;

    let below = screen.bottom() - ui.max_rect().top() - f32::from(margin.bottom) - DIALOG_EDGE;
    let least = (screen.height() - margin.sum().y - 2.0 * DIALOG_EDGE) * MIN_MENU_SHARE;
    below.max(least).max(MIN_LIST_HEIGHT)
}

pub fn fitted_menu<R: Default>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    measured_menu(ui, add).0
}

pub fn measured_menu<R: Default>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> (R, f32) {
    let mut add = Some(add);
    let mut inner = None;

    let height = measured_menu_dyn(ui, &mut |ui| {
        if let Some(add) = add.take() {
            inner = Some(add(ui));
        }
    });
    (inner.unwrap_or_default(), height)
}

fn measured_menu_dyn(ui: &mut Ui, add: &mut dyn FnMut(&mut Ui)) -> f32 {
    let room = menu_room(ui);

    ui.set_max_height(room);

    let margins = ui.spacing().menu_margin.sum().y;
    let shown = ScrollArea::vertical().max_height(room).show(ui, |ui| {
        add(ui);
        follow_keyboard_focus(ui);
    });
    shown.content_size.y + margins
}

pub fn menu_opening_down(
    ctx: &egui::Context,
    anchor: egui::Pos2,
    size: Option<Vec2>,
) -> egui::Pos2 {
    let screen = ctx.content_rect();
    let Some(size) = size else {
        return anchor;
    };

    let farthest = screen.right_bottom() - size - vec2(DIALOG_EDGE, DIALOG_EDGE);
    let nearest = screen.left_top() + vec2(DIALOG_EDGE, DIALOG_EDGE);
    anchor.min(farthest).max(nearest)
}

pub fn menu_item(ui: &mut Ui, glyph: &str, title: &str, keys: Option<String>) -> Response {
    let muted = appearance::tokens(ui).text_muted;
    let mut button = Button::new((icon(glyph).color(muted), title.to_owned()));

    if let Some(keys) = keys {
        button = button.shortcut_text(RichText::new(keys).text_style(TextStyle::Small));
    }
    ui.add(Named::new(button, title))
}

pub fn menu_choice(
    ui: &mut Ui,
    glyph: &str,
    title: &str,
    keys: Option<String>,
    chosen: bool,
) -> Response {
    let muted = appearance::tokens(ui).text_muted;
    let mut button = Button::new((icon(glyph).color(muted), title.to_owned())).selected(chosen);

    if let Some(keys) = keys {
        button = button.shortcut_text(RichText::new(keys).text_style(TextStyle::Small));
    }
    ui.add(Named::new(button, title).selected(chosen))
}

pub struct ArrowMenu<'a> {
    pub id: Id,
    pub name: &'a str,
    pub contents: &'a str,
    pub on_selected: bool,
}

pub const ARROW_WIDTH: f32 = LEAST_TARGET;

pub fn arrow_button(ui: &mut Ui, height: f32, menu: &ArrowMenu<'_>) -> Response {
    ui.add_space(-ui.spacing().item_spacing.x);

    let (rect, _) = ui.allocate_exact_size(vec2(ARROW_WIDTH, height), Sense::hover());
    arrow(ui, rect, menu)
}

pub fn arrow_beside(ui: &mut Ui, group: Rect, menu: &ArrowMenu<'_>) -> Response {
    let rect = Rect::from_min_size(
        pos2(group.right() + ui.spacing().item_spacing.x, group.top()),
        vec2(ARROW_WIDTH, group.height()),
    );

    ui.allocate_rect(rect, Sense::hover());
    arrow(ui, rect, menu)
}

fn arrow(ui: &mut Ui, rect: Rect, menu: &ArrowMenu<'_>) -> Response {
    let glyph = unwrapped(
        ui,
        RichText::new(icons::EXPANDED).font(icon_font(SMALL_SIZE)),
        TextStyle::Small,
    );
    trigger(ui, rect, menu, |ui, rect, color| {
        ui.painter().galley_with_override_text_color(
            rect.center() - glyph.size() / 2.0,
            glyph,
            color,
        );
    })
}

fn trigger(
    ui: &mut Ui,
    rect: Rect,
    menu: &ArrowMenu<'_>,
    mark: impl FnOnce(&Ui, Rect, Color32),
) -> Response {
    let tokens = appearance::tokens(ui);
    let response = ui.interact(rect, menu.id, Sense::click());

    response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), menu.name));

    let open = Popup::is_id_open(ui.ctx(), Popup::default_response_id(&response));

    if ui.is_rect_visible(rect) {
        let fill = if response.is_pointer_button_down_on() {
            tokens.pressed
        } else if response.hovered() || open {
            tokens.hover
        } else {
            Color32::TRANSPARENT
        };
        let stroke = if response.has_focus() {
            Stroke::new(FOCUS_WIDTH, tokens.focus)
        } else {
            Stroke::NONE
        };
        let color = if menu.on_selected {
            tokens.accent_text
        } else {
            tokens.text
        };

        ui.painter().rect(
            rect,
            CornerRadius::same(WIDGET_RADIUS),
            fill,
            stroke,
            StrokeKind::Inside,
        );
        mark(ui, rect, color);
    }
    response.on_hover_ui(|ui| {
        ui.label(strong(menu.name));
        ui.label(menu.contents);
    })
}

pub fn group_title(ui: &mut Ui, rect: Rect, id: Id, title: Arc<Galley>, name: &str) -> Response {
    let tokens = appearance::tokens(ui);
    let response = ui.interact(rect, id, Sense::click());
    let open = group_menu_trigger(ui, &response, rect, name);

    if ui.is_rect_visible(rect) {
        let colour = if response.hovered() || open {
            tokens.text
        } else {
            tokens.text_muted
        };
        let caret = title_caret(ui);
        let width = group_title_width(ui, &title);
        let left = rect.center().x - width / 2.0;
        let title_at = pos2(left, rect.center().y - title.size().y / 2.0);

        let caret_at = pos2(
            left + title.size().x + SPACE_XS,
            rect.center().y - caret.size().y / 2.0,
        );

        ui.painter()
            .galley_with_override_text_color(title_at, title, colour);
        ui.painter()
            .galley_with_override_text_color(caret_at, caret, colour);
    }
    response
}

pub fn group_title_width(ui: &Ui, title: &Galley) -> f32 {
    title.size().x + SPACE_XS + title_caret(ui).size().x
}

fn title_caret(ui: &Ui) -> Arc<Galley> {
    unwrapped(
        ui,
        RichText::new(icons::EXPANDED).font(icon_font(SMALL_SIZE)),
        TextStyle::Small,
    )
}

fn group_menu_trigger(ui: &Ui, response: &Response, rect: Rect, name: &str) -> bool {
    let tokens = appearance::tokens(ui);

    response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), name));

    let open = Popup::is_id_open(ui.ctx(), Popup::default_response_id(response));

    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_has_popup(HasPopup::Menu);
        node.set_expanded(open);
    });

    if ui.is_rect_visible(rect) {
        let fill = if response.is_pointer_button_down_on() {
            tokens.pressed
        } else if response.hovered() || open {
            tokens.hover
        } else {
            Color32::TRANSPARENT
        };
        let stroke = if response.has_focus() {
            Stroke::new(FOCUS_WIDTH, tokens.focus)
        } else {
            Stroke::NONE
        };

        ui.painter().rect(
            rect,
            CornerRadius::same(WIDGET_RADIUS),
            fill,
            stroke,
            StrokeKind::Inside,
        );
    }
    open
}

pub struct PaletteButton<'a> {
    pub glyph: &'a str,
    pub label: &'a str,
    pub name: &'a str,
    pub selected: bool,
    pub width: f32,
}

impl Widget for PaletteButton<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let tokens = appearance::tokens(ui);
        let glyph = unwrapped(ui, icon(self.glyph), TextStyle::Body);
        let room = self.width - 2.0 * TOOL_PADDING.x - ICON_SIZE - SPACE_S;
        let label = WidgetText::from(RichText::new(self.label)).into_galley(
            ui,
            Some(TextWrapMode::Truncate),
            room.max(0.0),
            TextStyle::Body,
        );
        let (rect, response) =
            ui.allocate_exact_size(vec2(self.width, CONTROL_HEIGHT), Sense::click());

        response.widget_info(|| {
            WidgetInfo::selected(Role::Button, ui.is_enabled(), self.selected, self.name)
        });

        if ui.is_rect_visible(rect) {
            let enabled = ui.is_enabled();
            let fill = if response.is_pointer_button_down_on() {
                tokens.pressed
            } else if self.selected {
                tokens.accent_subtle
            } else if response.hovered() && enabled {
                tokens.hover
            } else if enabled {
                tokens.button
            } else {
                Color32::TRANSPARENT
            };
            let stroke = if response.has_focus() {
                Stroke::new(FOCUS_WIDTH, tokens.focus)
            } else if self.selected && appearance::is_high_contrast(ui) {
                Stroke::new(SELECTED_WIDTH, tokens.accent_text)
            } else {
                Stroke::NONE
            };
            let colour = if self.selected {
                tokens.accent_text
            } else {
                ui.style()
                    .interact_selectable(&response, self.selected)
                    .text_color()
            };
            let middle = rect.center().y;
            let glyph_at = pos2(
                rect.left() + TOOL_PADDING.x + (ICON_SIZE - glyph.size().x) / 2.0,
                middle - glyph.size().y / 2.0,
            );
            let label_at = pos2(
                rect.left() + TOOL_PADDING.x + ICON_SIZE + SPACE_S,
                middle - label.size().y / 2.0,
            );

            ui.painter().rect(
                rect,
                CornerRadius::same(WIDGET_RADIUS),
                fill,
                stroke,
                StrokeKind::Inside,
            );
            ui.painter().galley(glyph_at, glyph, colour);
            ui.painter().galley(label_at, label, colour);
        }
        response
    }
}

pub struct ToolButton<'a> {
    glyph: &'a str,
    label: &'a str,
    caption: &'a str,
    selected: bool,
    compact: bool,
}

impl<'a> ToolButton<'a> {
    pub fn new(glyph: &'a str, label: &'a str) -> Self {
        Self {
            glyph,
            label,
            caption: label,
            selected: false,
            compact: false,
        }
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn captioned(mut self, caption: &'a str) -> Self {
        self.caption = caption;
        self
    }

    pub fn compact(mut self) -> Self {
        self.compact = true;
        self
    }
}

pub fn tool_height(ui: &Ui) -> f32 {
    let glyph = ui.fonts_mut(|fonts| fonts.row_height(&icon_font(TOOL_ICON_SIZE)));
    let natural =
        glyph + TOOL_LABEL_GAP + ui.text_style_height(&TextStyle::Small) + 2.0 * TOOL_PADDING.y;
    natural.max(2.0 * CONTROL_HEIGHT + COMPACT_TOOL_GAP)
}

pub fn compact_tool_side(ui: &Ui) -> f32 {
    (tool_height(ui) - COMPACT_TOOL_GAP) / 2.0
}

fn icon_font(size: f32) -> egui::FontId {
    egui::FontId::new(size, fonts::icons())
}

fn unwrapped(ui: &Ui, text: RichText, style: TextStyle) -> Arc<Galley> {
    WidgetText::from(text).into_galley(ui, Some(TextWrapMode::Extend), f32::INFINITY, style)
}

impl Widget for ToolButton<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let tokens = appearance::tokens(ui);
        let glyph_size = if self.compact {
            ICON_SIZE
        } else {
            TOOL_ICON_SIZE
        };
        let glyph = unwrapped(
            ui,
            RichText::new(self.glyph).font(icon_font(glyph_size)),
            TextStyle::Body,
        );
        let label = (!self.compact).then(|| {
            unwrapped(
                ui,
                RichText::new(self.caption).text_style(TextStyle::Small),
                TextStyle::Small,
            )
        });
        let size = match &label {
            Some(label) => vec2(
                (glyph.size().x.max(label.size().x) + 2.0 * TOOL_PADDING.x).max(TOOL_MIN_WIDTH),
                tool_height(ui),
            ),
            None => Vec2::splat(compact_tool_side(ui)),
        };
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());

        response.widget_info(|| {
            WidgetInfo::selected(Role::Button, ui.is_enabled(), self.selected, self.label)
        });

        if ui.is_rect_visible(rect) {
            let visuals = ui.style().interact_selectable(&response, self.selected);
            let pressed = response.is_pointer_button_down_on();
            let hovered = response.hovered() && ui.is_enabled();

            let fill = match (self.selected, pressed, hovered) {
                (true, true, _) => tokens.pressed,
                (true, false, _) => tokens.accent_subtle,
                (false, true, _) => tokens.pressed,
                (false, false, true) => tokens.hover,
                (false, false, false) => Color32::TRANSPARENT,
            };
            let outlined = appearance::is_high_contrast(ui);
            let stroke = if response.has_focus() {
                Stroke::new(FOCUS_WIDTH, tokens.focus)
            } else if self.selected && outlined {
                Stroke::new(SELECTED_WIDTH, tokens.accent_text)
            } else if hovered && outlined {
                Stroke::new(SELECTED_WIDTH, tokens.border_strong)
            } else {
                Stroke::NONE
            };
            let radius = CornerRadius::same(WIDGET_RADIUS);

            ui.painter()
                .rect(rect, radius, fill, stroke, StrokeKind::Inside);

            let color = if self.selected {
                tokens.accent_text
            } else {
                visuals.text_color()
            };
            match label {
                Some(label) => {
                    let top = rect.top() + TOOL_PADDING.y;
                    let glyph_pos = egui::pos2(rect.center().x - glyph.size().x / 2.0, top);
                    let label_pos = egui::pos2(
                        rect.center().x - label.size().x / 2.0,
                        top + glyph.size().y + TOOL_LABEL_GAP,
                    );

                    ui.painter().galley(glyph_pos, glyph, color);
                    ui.painter().galley(label_pos, label, color);
                }

                None => {
                    let glyph_pos = rect.center() - glyph.size() / 2.0;

                    ui.painter().galley(glyph_pos, glyph, color);
                }
            }
        }
        response
    }
}

pub struct Tab<'a> {
    pub glyph: &'a str,
    pub label: &'a str,
}

struct TabButton<'a> {
    id: Id,
    tab: &'a Tab<'a>,
    selected: bool,
}

impl Widget for TabButton<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let tokens = appearance::tokens(ui);
        let glyph = WidgetText::from(icon(self.tab.glyph)).into_galley(
            ui,
            Some(TextWrapMode::Extend),
            f32::INFINITY,
            TextStyle::Body,
        );
        let label = WidgetText::from(RichText::new(self.tab.label).text_style(TextStyle::Body))
            .into_galley(
                ui,
                Some(TextWrapMode::Extend),
                f32::INFINITY,
                TextStyle::Body,
            );

        let content_height = glyph.size().y.max(label.size().y);
        let size = vec2(
            glyph.size().x + TAB_ICON_GAP + label.size().x + 2.0 * TAB_PADDING.x,
            content_height + 2.0 * TAB_PADDING.y,
        );
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let response = ui.interact(rect, self.id, Sense::click());

        response.widget_info(|| {
            WidgetInfo::selected(Role::Button, ui.is_enabled(), self.selected, self.tab.label)
        });
        ui.ctx()
            .accesskit_node_builder(response.id, |node| node.set_role(Role::Tab));

        if ui.is_rect_visible(rect) {
            let fill = if self.selected && appearance::is_high_contrast(ui) {
                tokens.accent_subtle
            } else if response.is_pointer_button_down_on() {
                tokens.pressed
            } else if response.hovered() {
                tokens.hover
            } else {
                Color32::TRANSPARENT
            };
            let stroke = if response.has_focus() {
                Stroke::new(FOCUS_WIDTH, tokens.focus)
            } else {
                Stroke::NONE
            };
            let radius = CornerRadius {
                nw: WIDGET_RADIUS,
                ne: WIDGET_RADIUS,
                sw: 0,
                se: 0,
            };

            ui.painter()
                .rect(rect, radius, fill, stroke, StrokeKind::Inside);

            let (color, glyph_color) = if self.selected {
                (tokens.text, tokens.accent_text)
            } else {
                (tokens.text_muted, tokens.text_muted)
            };

            if self.selected {
                let underline = rect.bottom() - TAB_UNDERLINE / 2.0;

                ui.painter().hline(
                    rect.x_range(),
                    underline,
                    Stroke::new(TAB_UNDERLINE, tokens.accent),
                );
            }

            let left = rect.left() + TAB_PADDING.x;
            let glyph_pos = egui::pos2(left, rect.center().y - glyph.size().y / 2.0);
            let label_pos = egui::pos2(
                left + glyph.size().x + TAB_ICON_GAP,
                rect.center().y - label.size().y / 2.0,
            );

            ui.painter().galley(glyph_pos, glyph, glyph_color);
            ui.painter().galley(label_pos, label, color);
        }
        response
    }
}

pub fn tab_id(tabs: &str, index: usize) -> Id {
    Id::unique(("tabs", tabs)).with(("tab", index))
}

fn switch_keys_step(ui: &mut Ui) -> Option<isize> {
    ui.input_mut(|input| {
        let backward = input.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Tab)
            || input.consume_key(Modifiers::COMMAND, Key::PageUp);
        let forward = input.consume_key(Modifiers::COMMAND, Key::Tab)
            || input.consume_key(Modifiers::COMMAND, Key::PageDown);
        match (backward, forward) {
            (true, false) => Some(-1),
            (false, true) => Some(1),
            _ => None,
        }
    })
}

fn arrow_step(ui: &mut Ui, index: usize, count: usize) -> Option<usize> {
    let last = count.checked_sub(1)?;
    ui.input_mut(|input| {
        if input.consume_key(Modifiers::NONE, Key::ArrowRight) {
            stepped(index, 1, count)
        } else if input.consume_key(Modifiers::NONE, Key::ArrowLeft) {
            stepped(index, -1, count)
        } else if input.consume_key(Modifiers::NONE, Key::Home) {
            Some(0)
        } else if input.consume_key(Modifiers::NONE, Key::End) {
            Some(last)
        } else {
            None
        }
    })
}

fn stepped(index: usize, step: isize, count: usize) -> Option<usize> {
    let count = isize::try_from(count).ok().filter(|count| *count > 0)?;
    let index = isize::try_from(index).ok()?;
    usize::try_from((index + step).rem_euclid(count)).ok()
}

pub fn tabs(
    ui: &mut Ui,
    id: &str,
    tabs: &[Tab<'_>],
    selected: usize,
    switch_keys: bool,
) -> Option<usize> {
    let count = tabs.len();
    let switched = switch_keys
        .then(|| switch_keys_step(ui))
        .flatten()
        .and_then(|step| stepped(selected, step, count));
    let mut chosen = switched;
    let mut focus = None;
    let mut tab_focused = false;

    let row = ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = TAB_GAP;

        for (index, tab) in tabs.iter().enumerate() {
            let response = ui.add(TabButton {
                id: tab_id(id, index),
                tab,
                selected: index == selected,
            });

            if response.clicked() {
                chosen = Some(index);
            }

            if response.has_focus() {
                tab_focused = true;

                if let Some(next) = arrow_step(ui, index, count) {
                    chosen = Some(next);
                    focus = Some(next);
                }
            }
        }
    });

    if tab_focused && focus.is_none() {
        focus = switched;
    }

    let border = appearance::tokens(ui).border;

    ui.painter().hline(
        row.response.rect.x_range(),
        row.response.rect.bottom(),
        Stroke::new(UNDERLINE_WIDTH, border),
    );

    if let Some(next) = focus {
        ui.memory_mut(|memory| {
            memory.move_focus(FocusDirection::None);
            memory.request_focus(tab_id(id, next));
        });
    }
    chosen.filter(|index| *index != selected && *index < count)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogWidth {
    Medium,
    Wide,
}

impl DialogWidth {
    pub fn points(self) -> f32 {
        match self {
            Self::Medium => 460.0,
            Self::Wide => 600.0,
        }
    }
}

pub struct DialogResponse<T> {
    pub inner: T,
    close: bool,
}

impl<T> DialogResponse<T> {
    pub fn should_close(&self) -> bool {
        self.close
    }
}

#[derive(Clone, Copy, Debug)]
struct HelpAsked {
    pass: u64,
}

fn help_asked_key() -> Id {
    Id::unique("dialog-help-asked")
}

pub fn ask_dialog_help(ctx: &egui::Context) {
    let pass = ctx.cumulative_pass_nr();

    ctx.data_mut(|data| data.insert_temp(help_asked_key(), HelpAsked { pass }));
}

fn take_help_asked(ui: &Ui) -> bool {
    let top = ui.memory(|memory| memory.top_modal_layer()) == Some(ui.layer_id());
    let pass = ui.ctx().cumulative_pass_nr();
    let asked = ui
        .data(|data| data.get_temp::<HelpAsked>(help_asked_key()))
        .is_some_and(|asked| asked.pass == pass);

    if top && asked {
        ui.data_mut(|data| data.remove::<HelpAsked>(help_asked_key()));
    }
    top && asked
}

pub fn help_button(ui: &mut Ui, page: &dyn GuidePage) {
    let hover = format!("Open “{}” in the user guide", page.title());

    if icon_button(ui, icons::HELP, &hover).clicked() {
        page.ask(ui.ctx());
    }
}

pub fn dialog_help_hover(page: &dyn GuidePage) -> String {
    format!(
        "Close this dialog and open “{}” in the user guide",
        page.title()
    )
}

pub fn dialog<T: Default>(
    ctx: &egui::Context,
    id: &str,
    title: &str,
    width: DialogWidth,
    add: impl FnOnce(&mut Ui) -> T,
) -> DialogResponse<T> {
    closable_dialog(ctx, id, title, width, None, add)
}

pub fn helped_dialog<T: Default>(
    ctx: &egui::Context,
    id: &str,
    title: &str,
    width: DialogWidth,
    page: &dyn GuidePage,
    add: impl FnOnce(&mut Ui) -> T,
) -> DialogResponse<T> {
    closable_dialog(ctx, id, title, width, Some(page), add)
}

fn closable_dialog<T: Default>(
    ctx: &egui::Context,
    id: &str,
    title: &str,
    width: DialogWidth,
    help: Option<&dyn GuidePage>,
    add: impl FnOnce(&mut Ui) -> T,
) -> DialogResponse<T> {
    let mut add = Some(add);
    let mut inner = None;

    let close = closable_dialog_dyn(ctx, id, title, width, help, &mut |ui| {
        if let Some(add) = add.take() {
            inner = Some(add(ui));
        }
    });
    DialogResponse {
        inner: inner.unwrap_or_default(),
        close,
    }
}

fn closable_dialog_dyn(
    ctx: &egui::Context,
    id: &str,
    title: &str,
    width: DialogWidth,
    help: Option<&dyn GuidePage>,
    add: &mut dyn FnMut(&mut Ui),
) -> bool {
    let mut closed = false;
    let mut opened_help = false;

    let response = titled_dialog(
        ctx,
        id,
        width,
        &mut |ui| {
            let by_key = help.is_some() && take_help_asked(ui);

            Sides::new().shrink_left().wrap().show(
                ui,
                |ui| ui.heading(title),
                |ui| {
                    closed = icon_button(ui, icons::CLOSE, CLOSE_DIALOG).clicked();

                    if let Some(page) = help {
                        let hover = dialog_help_hover(page);

                        opened_help = icon_button(ui, icons::HELP, &hover).clicked() || by_key;
                    }
                },
            );
        },
        add,
    );

    if let Some(page) = help.filter(|_| opened_help) {
        page.ask(ctx);
    }

    closed || opened_help || dismissed_by_key(&response)
}

fn dismissed_by_key<T>(response: &egui::ModalResponse<T>) -> bool {
    let ctx = &response.response.ctx;

    response.response.should_close()
        || (response.is_top_modal
            && !response.any_popup_open
            && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)))
}

pub fn waiting_dialog<T: Default>(
    ctx: &egui::Context,
    id: &str,
    title: &str,
    add: impl FnOnce(&mut Ui) -> T,
) -> T {
    let mut add = Some(add);
    let mut inner = None;

    titled_dialog(
        ctx,
        id,
        DialogWidth::Medium,
        &mut |ui| {
            ui.heading(title);
        },
        &mut |ui| {
            if let Some(add) = add.take() {
                inner = Some(add(ui));
            }
        },
    );
    inner.unwrap_or_default()
}

pub fn search_dialog<T: Default>(
    ctx: &egui::Context,
    id: &str,
    width: DialogWidth,
    add: impl FnOnce(&mut Ui) -> T,
) -> DialogResponse<T> {
    let mut add = Some(add);
    let mut inner = None;

    let close = search_dialog_dyn(ctx, id, width, &mut |ui| {
        if let Some(add) = add.take() {
            inner = Some(add(ui));
        }
    });
    DialogResponse {
        inner: inner.unwrap_or_default(),
        close,
    }
}

fn search_dialog_dyn(
    ctx: &egui::Context,
    id: &str,
    width: DialogWidth,
    add: &mut dyn FnMut(&mut Ui),
) -> bool {
    let id = Id::unique(id);
    let top = TOP_DIALOG_OFFSET.max(layout::controls_bottom(ctx) + DIALOG_EDGE);

    let response = Modal::new(id)
        .area(Modal::default_area(id).anchor(Align2::CENTER_TOP, vec2(0.0, top)))
        .frame(dialog_frame(ctx))
        .show(ctx, |ui| {
            ui.set_width(fitting_width(ctx, width.points()));
            add(ui);
        });
    response.should_close()
}

fn titled_dialog(
    ctx: &egui::Context,
    id: &str,
    width: DialogWidth,
    heading: &mut dyn FnMut(&mut Ui),
    add: &mut dyn FnMut(&mut Ui),
) -> egui::ModalResponse<()> {
    let id = Id::unique(id);

    ctx.data_mut(|data| data.remove::<Id>(primary_action_key()));

    let (anchor, offset) = dialog_placement(ctx, id);

    let area = Modal::default_area(id).anchor(anchor, offset);

    Modal::new(id)
        .area(area)
        .frame(dialog_frame(ctx))
        .show(ctx, |ui| {
            ui.set_width(fitting_width(ctx, width.points()));
            heading(ui);
            ui.add_space(ui.spacing().item_spacing.y);

            arrange_dialog(ui, id, add);

            focus_primary_action(ui.ctx());
        })
}

#[derive(Clone, Copy, Debug)]
struct ResizedDialog {
    pass: u64,
    height: f32,
}

fn resized_dialog(ctx: &egui::Context, id: Id) -> Option<ResizedDialog> {
    let key = id.with(RESIZED_DIALOG_KEY);
    let resized = ctx.data(|data| data.get_temp::<ResizedDialog>(key));

    ctx.data_mut(|data| data.remove::<ResizedDialog>(key));
    resized.filter(|resized| resized.pass + 1 == ctx.cumulative_pass_nr())
}

fn dialog_placement(ctx: &egui::Context, id: Id) -> (Align2, Vec2) {
    let below_controls = layout::controls_bottom(ctx);

    match resized_dialog(ctx, id) {
        Some(resized) => {
            let outer = resized.height + 2.0 * f32::from(DIALOG_MARGIN);
            let centred = (ctx.content_rect().height() - outer) / 2.0 + below_controls / 2.0;
            let top = centred.max(below_controls + DIALOG_EDGE);

            (Align2::CENTER_TOP, vec2(0.0, top))
        }

        None => (Align2::CENTER_CENTER, vec2(0.0, below_controls / 2.0)),
    }
}

fn arrange_dialog(ui: &mut Ui, id: Id, add: &mut dyn FnMut(&mut Ui)) {
    let top = ui.cursor().min.y;
    let heading = top - ui.min_rect().min.y;

    let open = OpenDialog {
        id,
        top,
        room: (tallest_dialog(ui.ctx()) - heading).max(MIN_LIST_HEIGHT),
        body_end: None,
        body_room: 0.0,
        body_height: 0.0,
    };
    let key = Id::unique(OPEN_DIALOG_KEY);

    ui.data_mut(|data| data.insert_temp(key, open));

    add(ui);

    let finished = ui.data(|data| data.get_temp::<OpenDialog>(key));

    ui.data_mut(|data| data.remove::<OpenDialog>(key));

    if let Some(finished) = finished
        && let Some(body_end) = finished.body_end
    {
        let below = ui.cursor().min.y - body_end;
        let known = below_body(ui, id);

        if (known - below).abs() > BELOW_BODY_CHANGE {
            let shrink = (finished.body_height
                - (finished.body_room - (below - known)).max(MIN_LIST_HEIGHT))
            .max(0.0);
            let resized = ResizedDialog {
                pass: ui.ctx().cumulative_pass_nr(),
                height: ui.min_rect().height() - shrink,
            };

            ui.data_mut(|data| {
                data.insert_temp(id.with(BELOW_BODY_KEY), below);
                data.insert_temp(id.with(RESIZED_DIALOG_KEY), resized);
            });
            ui.ctx()
                .request_discard("what follows a dialog's body changed height");
        }
    }
}

fn below_body(ui: &Ui, id: Id) -> f32 {
    ui.data(|data| data.get_temp::<f32>(id.with(BELOW_BODY_KEY)))
        .unwrap_or(DIALOG_FOOTER_GAP + CONTROL_HEIGHT + ui.spacing().item_spacing.y)
}

pub fn remembered_width(ui: &Ui, id: Id) -> f32 {
    ui.data(|data| data.get_temp::<f32>(id)).unwrap_or(0.0)
}

pub fn remember_width(ui: &Ui, id: Id, width: f32) {
    let known = ui.data(|data| data.get_temp::<f32>(id));

    if known.is_none_or(|known| (known - width).abs() > WIDTH_CHANGE) {
        ui.data_mut(|data| data.insert_temp(id, width));
        ui.ctx()
            .request_discard("a bar's trailing items changed width");
    }
}

pub fn remember_height(ui: &Ui, id: Id, height: f32) {
    let known = ui.data(|data| data.get_temp::<f32>(id));

    if known.is_none_or(|known| (known - height).abs() > WIDTH_CHANGE) {
        ui.data_mut(|data| data.insert_temp(id, height));
        ui.ctx().request_discard("a bar changed height");
    }
}

#[derive(Clone, Copy, Debug)]
struct OpenDialog {
    id: Id,
    top: f32,
    room: f32,
    body_end: Option<f32>,
    body_room: f32,
    body_height: f32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct DialogBody {
    id_salt: Option<Id>,
    min_height: f32,
    max_height: Option<f32>,
}

pub fn dialog_body<R: Default>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    DialogBody::default().show(ui, add)
}

impl DialogBody {
    pub fn id_salt(self, id_salt: impl AsIdSalt) -> Self {
        Self {
            id_salt: Some(Id::unique(id_salt)),
            ..self
        }
    }

    pub fn min_height(self, min_height: f32) -> Self {
        Self { min_height, ..self }
    }

    pub fn list(self, ctx: &egui::Context, wanted: ListHeight) -> Self {
        Self {
            max_height: Some(list_height(ctx, wanted)),
            ..self
        }
    }

    pub fn show<R: Default>(self, ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
        let mut add = Some(add);
        let mut inner = None;

        self.show_dyn(ui, &mut |ui| {
            if let Some(add) = add.take() {
                inner = Some(add(ui));
            }
        });
        inner.unwrap_or_default()
    }

    fn show_dyn(self, ui: &mut Ui, add: &mut dyn FnMut(&mut Ui)) {
        let key = Id::unique(OPEN_DIALOG_KEY);
        let open = ui.data(|data| data.get_temp::<OpenDialog>(key));
        let room = open.map_or_else(
            || ui.ctx().content_rect().height() * LIST_SCREEN_SHARE,
            |open| open.room - (ui.cursor().min.y - open.top) - below_body(ui, open.id),
        );
        let room = self
            .max_height
            .map_or(room, |most| room.min(most))
            .max(MIN_LIST_HEIGHT);
        let least = self.min_height.min(room);
        let id_salt = self.id_salt.unwrap_or_else(|| {
            open.map_or(ui.scope_id(), |open| open.id)
                .with(OPEN_DIALOG_KEY)
        });

        let body_start = ui.cursor().min.y;

        ScrollArea::vertical()
            .id_salt(id_salt)
            .max_height(room)
            .min_scrolled_height(room)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.set_min_height(least);
                add(ui);
                follow_keyboard_focus(ui);
            });

        if let Some(open) = open {
            let body_end = ui.cursor().min.y;
            let extent = OpenDialog {
                body_end: Some(body_end),
                body_room: room,
                body_height: body_end - body_start,
                ..open
            };

            ui.data_mut(|data| data.insert_temp(key, extent));
        }
    }
}

fn tallest_dialog(ctx: &egui::Context) -> f32 {
    let edges = 2.0 * (DIALOG_EDGE + f32::from(DIALOG_MARGIN));
    ctx.content_rect().height() - layout::controls_bottom(ctx) - edges
}

pub fn fitting_width(ctx: &egui::Context, wanted: f32) -> f32 {
    let room = ctx.content_rect().width() - 2.0 * (DIALOG_EDGE + f32::from(DIALOG_MARGIN));
    wanted.min(room).max(MIN_DIALOG_WIDTH)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListHeight {
    Short,
    Medium,
    Tall,
}

impl ListHeight {
    pub fn points(self) -> f32 {
        match self {
            Self::Short => 160.0,
            Self::Medium => 240.0,
            Self::Tall => 360.0,
        }
    }
}

pub fn list_height(ctx: &egui::Context, wanted: ListHeight) -> f32 {
    wanted
        .points()
        .min(ctx.content_rect().height() * LIST_SCREEN_SHARE)
        .max(MIN_LIST_HEIGHT)
}

pub fn dialog_frame(ctx: &egui::Context) -> Frame {
    let visuals = ctx.global_style().visuals.clone();
    Frame::new()
        .fill(visuals.window_fill)
        .stroke(visuals.window_stroke)
        .corner_radius(visuals.window_corner_radius)
        .shadow(visuals.window_shadow)
        .inner_margin(Margin::same(DIALOG_MARGIN))
}

pub fn footer<R: Default>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let mut add = Some(add);
    let mut inner = None;

    footer_dyn(ui, &mut |ui| {
        if let Some(add) = add.take() {
            inner = Some(add(ui));
        }
    });
    inner.unwrap_or_default()
}

fn footer_dyn(ui: &mut Ui, add: &mut dyn FnMut(&mut Ui)) {
    ui.add_space(DIALOG_FOOTER_GAP);
    footer_row_dyn(ui, Layout::right_to_left(Align::Center), add);
}

fn footer_row_dyn(ui: &mut Ui, layout: Layout, add: &mut dyn FnMut(&mut Ui)) -> Response {
    let row = vec2(
        ui.available_size_before_wrap().x,
        ui.spacing().interact_size.y,
    );

    ui.allocate_ui_with_layout(row, layout.with_main_wrap(true), add)
        .response
}

pub fn footer_split<T>(
    ui: &mut Ui,
    start: impl FnOnce(&mut Ui) -> Option<T>,
    end: impl FnOnce(&mut Ui) -> Option<T>,
) -> Option<T> {
    let mut start = Some(start);
    let mut end = Some(end);
    let mut started = None;
    let mut ended = None;

    footer_split_dyn(
        ui,
        &mut |ui| {
            if let Some(start) = start.take() {
                started = start(ui);
            }
        },
        &mut |ui| {
            if let Some(end) = end.take() {
                ended = end(ui);
            }
        },
    );
    ended.or(started)
}

fn footer_split_dyn(ui: &mut Ui, start: &mut dyn FnMut(&mut Ui), end: &mut dyn FnMut(&mut Ui)) {
    let width_id = ui.scope_id().with(FOOTER_START_WIDTH);
    let start_width = remembered_width(ui, width_id);
    let mut room = 0.0;
    let mut beside = None;

    footer_dyn(ui, &mut |ui| {
        end(ui);
        room = ui.available_size_before_wrap().x;

        if start_width <= room {
            beside = Some(
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| start(ui))
                    .response,
            );
        }
    });

    let placed_beside = beside.is_some();
    let response =
        beside.unwrap_or_else(|| footer_row_dyn(ui, Layout::left_to_right(Align::Center), start));
    let width = response.rect.width();

    ui.data_mut(|data| data.insert_temp(width_id, width));

    if (width <= room) != placed_beside {
        ui.ctx()
            .request_discard("a footer's far-left buttons changed rows");
    }
}

fn with_box_look<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let tokens = appearance::tokens(ui);
    ui.scope(|ui| {
        let widgets = &mut ui.visuals_mut().widgets;

        widgets.inactive.bg_fill = tokens.sunken;
        widgets.inactive.bg_stroke = Stroke::new(BORDER_WIDTH, tokens.field_border);
        widgets.hovered.bg_stroke = Stroke::new(BORDER_WIDTH, tokens.text_muted);

        for state in [
            &mut widgets.inactive,
            &mut widgets.hovered,
            &mut widgets.active,
        ] {
            state.fg_stroke.width = CHECK_MARK_WIDTH;
            state.corner_radius = CornerRadius::same(SMALL_RADIUS);
        }
        add(ui)
    })
    .inner
}

pub fn checkbox(ui: &mut Ui, checked: &mut bool, label: impl Into<String>) -> Response {
    let label = label.into();
    with_box_look(ui, |ui| ui.add(Checkbox::new(checked, label)))
}

pub fn unlabelled_checkbox(ui: &mut Ui, checked: &mut bool, name: &str) -> Response {
    let response = with_box_look(ui, |ui| ui.add(Checkbox::new(checked, "")));
    let (enabled, selected) = (response.enabled(), *checked);

    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, enabled, selected, name));
    response
}

pub fn unlabelled_radio(ui: &mut Ui, selected: bool, name: &str) -> Response {
    let response = with_box_look(ui, |ui| ui.add(RadioButton::new(selected, "")));
    let enabled = response.enabled();

    response.widget_info(|| WidgetInfo::selected(Role::RadioButton, enabled, selected, name));
    response
}

pub struct Combo {
    id: Id,
    selected: WidgetText,
    width: Option<f32>,
    hover: Option<String>,
}

pub fn combo(id_salt: impl AsIdSalt, selected: impl Into<WidgetText>) -> Combo {
    Combo {
        id: Id::unique(id_salt),
        selected: selected.into(),
        width: None,
        hover: None,
    }
}

impl Combo {
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    pub fn hover(mut self, text: impl Into<String>) -> Self {
        self.hover = Some(text.into());
        self
    }

    pub fn show<R>(self, ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> InnerResponse<Option<R>> {
        let mut add = Some(add);
        let mut inner = None;

        let response = self.show_dyn(ui, &mut |ui| {
            if let Some(add) = add.take() {
                inner = Some(add(ui));
            }
        });
        InnerResponse::new(inner, response)
    }

    fn show_dyn(self, ui: &mut Ui, add: &mut dyn FnMut(&mut Ui)) -> Response {
        let mut combo = ComboBox::from_id_salt(self.id)
            .selected_text(self.selected)
            .height(list_height(ui.ctx(), COMBO_HEIGHT))
            .icon(paint_combo_caret)
            .wrap_mode(TextWrapMode::Truncate);

        let width = self
            .width
            .or_else(|| property_control_width(ui))
            .unwrap_or_else(|| width_beside_a_button(ui));

        combo = combo.width(width);

        let shown = combo.show_ui(ui, add);

        tie_to_caption(ui, &shown.response);
        match self.hover {
            Some(hover) => shown.response.on_hover_text(hover),
            None => shown.response,
        }
    }
}

pub fn menu_option(ui: &mut Ui, chosen: bool, title: &str) -> Response {
    ui.add(Named::new(Button::selectable(chosen, title), title).selected(chosen))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RemovableItem {
    pub chosen: bool,
    pub removed: bool,
}

pub struct MenuEntry<'a> {
    pub glyph: &'a str,
    pub title: &'a str,
    pub detail: &'a str,
    pub muted: bool,
    pub hover: &'a str,
    pub remove: &'a str,
}

pub fn removable_menu_item(ui: &mut Ui, entry: &MenuEntry<'_>) -> RemovableItem {
    let muted = appearance::tokens(ui).text_muted;
    let side = ui.spacing().interact_size.y;
    let slot = IdSalt::new(("removable-menu-item", entry.hover));
    let focus_key = Id::unique(("removable-menu-item", entry.hover, "focused"));
    let title = if entry.muted {
        RichText::new(entry.title).color(muted)
    } else {
        RichText::new(entry.title)
    };

    let laid_out = Button::new((
        icon(entry.glyph).color(muted),
        title,
        egui::Atom::grow(),
        RichText::new(entry.detail)
            .text_style(TextStyle::Small)
            .color(muted),
        egui::Atom::custom(slot, vec2(side, 0.0)),
    ))
    .atom_ui(ui);
    let place = laid_out.rect(slot);
    let item = name_button(laid_out.response, entry.title, None).on_hover_text(entry.hover);
    let focused = ui.data(|data| data.get_temp::<bool>(focus_key).unwrap_or(false));

    let shown = focused || ui.rect_contains_pointer(item.rect);
    let removed = place.is_some_and(|place| {
        let button = Rect::from_center_size(place.center(), Vec2::splat(side));
        let response = ui
            .scope_builder(egui::UiBuilder::new().max_rect(button), |ui| {
                if !shown {
                    ui.set_opacity(0.0);
                }
                icon_button(ui, icons::REMOVE, entry.remove)
            })
            .inner;
        let has_focus = response.has_focus();

        if has_focus != focused {
            ui.data_mut(|data| data.insert_temp(focus_key, has_focus));
            ui.ctx().request_repaint();
        }
        response.clicked()
    });
    RemovableItem {
        chosen: item.clicked(),
        removed,
    }
}

#[cfg(test)]
mod tests {
    use egui::{Context, RawInput, Rect, pos2};

    use super::*;

    #[test]
    fn a_spinner_asks_for_its_next_frame_on_a_timer_rather_than_at_once() {
        let context = Context::default();

        context.set_fonts(fonts::definitions_with(&[]));

        let input = || RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(200.0, 100.0))),
            ..RawInput::default()
        };

        for _ in 0..3 {
            context.run_ui(input(), |_| {}).textures_delta.clear();
        }

        let mut output = context.run_ui(input(), |ui| {
            spinner(ui);
        });

        output.textures_delta.clear();

        let delay = output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|viewport| viewport.repaint_delay)
            .unwrap();

        assert!(
            delay > Duration::ZERO && delay <= SPINNER_FRAME,
            "{delay:?}"
        );
    }

    #[test]
    fn a_spinner_stands_still_and_asks_for_no_frame_when_animations_are_off() {
        let context = Context::default();

        context.set_fonts(fonts::definitions_with(&[]));
        context.all_styles_mut(|style| style.animation_time = 0.0);

        let input = || RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(200.0, 100.0))),
            ..RawInput::default()
        };

        for _ in 0..3 {
            context.run_ui(input(), |_| {}).textures_delta.clear();
        }

        let mut output = context.run_ui(input(), |ui| {
            let response = spinner(ui);

            assert!(response.rect.width() > 0.0);
        });

        output.textures_delta.clear();

        let delay = output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|viewport| viewport.repaint_delay)
            .unwrap();

        assert!(delay > SPINNER_FRAME, "{delay:?}");
    }

    const THREE_TABS: [Tab<'static>; 3] = [
        Tab {
            glyph: icons::INFO,
            label: "One",
        },
        Tab {
            glyph: icons::INFO,
            label: "Two",
        },
        Tab {
            glyph: icons::INFO,
            label: "Three",
        },
    ];

    fn tab_frame(context: &Context, selected: usize, events: Vec<egui::Event>) -> Option<usize> {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 200.0))),
            events,
            ..RawInput::default()
        };
        let mut chosen = None;

        context
            .run_ui(input, |ui| {
                chosen = tabs(ui, "test", &THREE_TABS, selected, true);
            })
            .textures_delta
            .clear();
        chosen
    }

    fn key_press(key: Key, modifiers: Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    #[test]
    fn switching_tabs_with_control_tab_moves_the_focus_so_the_next_arrow_steps_from_the_new_tab() {
        let context = Context::default();

        context.set_fonts(fonts::definitions_with(&[]));

        for _ in 0..3 {
            tab_frame(&context, 0, Vec::new());
        }

        context.memory_mut(|memory| memory.request_focus(tab_id("test", 0)));

        for _ in 0..2 {
            tab_frame(&context, 0, Vec::new());
        }

        let switched = tab_frame(&context, 0, vec![key_press(Key::Tab, Modifiers::COMMAND)]);

        tab_frame(&context, 1, Vec::new());

        let stepped = tab_frame(
            &context,
            1,
            vec![key_press(Key::ArrowRight, Modifiers::NONE)],
        );

        assert_eq!(switched, Some(1));
        assert_eq!(stepped, Some(2));
    }

    #[test]
    fn a_progress_cancel_is_named_after_its_job_and_the_label_reads_as_its_phase() {
        let context = Context::default();

        context.set_fonts(fonts::definitions_with(&[]));
        context.enable_accesskit();

        let input = || RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 200.0))),
            ..RawInput::default()
        };
        let mut names = Vec::new();

        for _ in 0..3 {
            let mut output = context.run_ui(input(), |ui| {
                progress("Exporting 3 of 9…")
                    .phase("Exporting…")
                    .cancel("Stop the export")
                    .show(ui);
                progress("Pasting…").cancel("Stop the paste").show(ui);
            });

            output.textures_delta.clear();
            names = output
                .platform_output
                .accesskit_update
                .map(|update| {
                    update
                        .nodes
                        .into_iter()
                        .filter_map(|(_, node)| node.label().map(str::to_owned))
                        .collect()
                })
                .unwrap_or(names);
        }

        assert!(
            names.contains(&"Cancel: Stop the export".to_owned()),
            "{names:?}"
        );
        assert!(
            names.contains(&"Cancel: Stop the paste".to_owned()),
            "{names:?}"
        );
        assert!(names.contains(&"Exporting…".to_owned()), "{names:?}");
        assert!(
            !names.contains(&"Exporting 3 of 9…".to_owned()),
            "{names:?}"
        );
    }

    fn pills_in_a_wrapped_row(width: f32, texts: [&str; 2]) -> (Vec<Rect>, Vec<Rect>, Rect) {
        let context = Context::default();

        context.set_fonts(fonts::definitions_with(&[]));

        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 400.0));
        let mut measured = None;

        for _ in 0..2 {
            let input = RawInput {
                screen_rect: Some(screen),
                ..RawInput::default()
            };
            let mut output = context.run_ui(input, |ui| {
                let row = ui.horizontal_wrapped(|ui| {
                    let status = texts.map(|text| status_pill(ui, Tone::Info, text).rect);
                    let plain = texts.map(|text| pill(ui, Tone::Warning, text).rect);
                    (status, plain)
                });
                let (status, plain) = row.inner;

                measured = Some((status.to_vec(), plain.to_vec(), ui.max_rect()));
            });

            output.textures_delta.clear();
        }
        measured.unwrap()
    }

    #[test]
    fn a_pill_that_does_not_fit_beside_another_wraps_instead_of_widening_the_panel() {
        let texts = ["8 degrees of freedom left", "4 open ends"];
        let (roomy_status, roomy_plain, _) = pills_in_a_wrapped_row(2000.0, texts);
        let first = roomy_status[0];

        let width = first.width() + roomy_status[1].width() / 2.0;

        let (status, plain, panel) = pills_in_a_wrapped_row(width, texts);

        for (pill, roomy) in status
            .iter()
            .chain(&plain)
            .zip(roomy_status.iter().chain(&roomy_plain))
        {
            assert!(pill.right() <= panel.right(), "{pill:?} in {panel:?}");
            assert_eq!(pill.size(), roomy.size());
        }

        assert!(status[1].top() >= status[0].bottom(), "{status:?}");
        assert!(plain[0].top() >= status[1].bottom(), "{status:?} {plain:?}");
        assert!(plain[1].top() >= plain[0].bottom(), "{plain:?}");
    }

    #[test]
    fn a_long_removable_row_wraps_to_keep_its_button_in_the_panel() {
        let context = Context::default();

        context.set_fonts(fonts::definitions_with(&[]));

        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(220.0, 400.0));
        let description = "Edge between Extrude 1 side from Line 3 and Extrude 1 end cap".repeat(3);
        let mut measured = None;

        for _ in 0..2 {
            let input = RawInput {
                screen_rect: Some(screen),
                ..RawInput::default()
            };
            let mut output = context.run_ui(input, |ui| {
                let row = ui
                    .scope(|ui| removable_row(ui, RichText::new(description.as_str()), "Remove"))
                    .response
                    .rect;

                measured = Some((row, ui.max_rect(), ui.text_style_height(&TextStyle::Body)));
            });

            output.textures_delta.clear();
        }

        let (row, panel, line) = measured.unwrap();

        assert!(row.right() <= panel.right() + 0.5, "{row:?} in {panel:?}");
        assert!(row.height() > 2.0 * line, "{row:?}");
    }

    #[test]
    fn combos_in_a_property_grid_share_one_width_whatever_they_say() {
        let context = Context::default();

        context.set_fonts(fonts::definitions_with(&[]));

        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(300.0, 200.0));
        let mut shown = Vec::new();

        for _ in 0..3 {
            let input = RawInput {
                screen_rect: Some(screen),
                ..RawInput::default()
            };

            shown.clear();

            let mut output = context.run_ui(input, |ui| {
                properties(ui, "aligned", |ui| {
                    for (caption, chosen) in [("Result", "One"), ("Start", "Sketch plane, offset")]
                    {
                        property(ui, caption, |ui| {
                            shown.push(combo(caption, chosen).show(ui, |_| {}).response.rect);
                        });
                    }
                });
            });

            output.textures_delta.clear();
        }

        let (first, second) = (shown[0], shown[1]);

        assert!((first.left() - second.left()).abs() < 0.5, "{shown:?}");
        assert!((first.right() - second.right()).abs() < 0.5, "{shown:?}");
        assert!(first.right() <= screen.right(), "{shown:?}");
    }
}
