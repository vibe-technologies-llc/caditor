use egui::{Id, PanelState, Rangef, Rect, Ui, UiBuilder};

use crate::island;

const SHARED_RIGHT_WIDTH: &str = "right-panel-width";
const SEEN_RIGHT_WIDTH: &str = "right-panel-seen-width";
const CONTENTS: &str = "panel-contents";
const CONTROLS_ROW_KEY: &str = "title-bar-controls-row";
pub const DEFAULT_SIDE_WIDTH: f32 = 330.0 + island::GUTTER;
pub const MIN_SIDE_WIDTH: f32 = 270.0 + island::GUTTER;
pub const SIDE_WIDTH_STEP: f32 = 24.0;
pub const MAX_SIDE_WIDTH: f32 = 1_600.0;
const MAX_PANELS_SHARE: f32 = 0.6;
const RIGHT_WIDTH: f32 = 320.0 + island::GUTTER;
pub const MIN_RIGHT_WIDTH: f32 = 240.0;
const LEAST_PROPERTIES_ROOM: f32 = 300.0;
const CAPPED_SLACK: f32 = 1.0;
const RESIZED_BY: f32 = 0.5;

pub fn panel_room(window: f32, open_panels: usize) -> f32 {
    let open = open_panels.max(1) as f32;
    ((window - 2.0 * island::GUTTER) * MAX_PANELS_SHARE / open).max(0.0)
}

pub fn holds_properties(window: f32) -> bool {
    panel_room(window, 2) >= LEAST_PROPERTIES_ROOM
}

pub fn panel_widths(room: f32, least: f32) -> Rangef {
    let min = least.min(room);
    Rangef::new(min, room.max(min))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RightPanel {
    pub id: &'static str,
}

impl RightPanel {
    pub fn show<R: Default>(&self, ui: &mut Ui, room: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
        let mut add = Some(add);
        let mut inner = None;

        self.show_dyn(ui, room, &mut |ui| {
            if let Some(add) = add.take() {
                inner = Some(add(ui));
            }
        });
        inner.unwrap_or_default()
    }

    fn show_dyn(&self, ui: &mut Ui, room: f32, add: &mut dyn FnMut(&mut Ui)) {
        let ctx = ui.ctx().clone();
        let id = ui.scope_id().with(self.id);
        let widths = panel_widths(room, MIN_RIGHT_WIDTH);

        follow_resizing(&ctx, id, widths);
        egui::Panel::right(self.id)
            .resizable(true)
            .default_size(shared_right_width(&ctx).unwrap_or(RIGHT_WIDTH))
            .size_range(widths)
            .show_separator_line(false)
            .frame(island::frame(ui, island::Place::Right))
            .show(ui, |ui| within_width_dyn(ui, add));
    }
}

pub fn within_width<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let (bounds, mut contents) = begin_within_width(ui);
    let inner = add(&mut contents);

    end_within_width(ui, bounds, &contents);
    inner
}

fn within_width_dyn(ui: &mut Ui, add: &mut dyn FnMut(&mut Ui)) {
    let (bounds, mut contents) = begin_within_width(ui);

    add(&mut contents);
    end_within_width(ui, bounds, &contents);
}

fn begin_within_width(ui: &mut Ui) -> (Rect, Ui) {
    let bounds = ui.max_rect();
    let contents = ui.new_child(
        UiBuilder::new()
            .id_salt(CONTENTS)
            .max_rect(bounds)
            .layout(*ui.layout()),
    );
    (bounds, contents)
}

fn end_within_width(ui: &mut Ui, bounds: Rect, contents: &Ui) {
    let used = contents.min_rect();

    ui.advance_cursor_after_rect(Rect::from_x_y_ranges(bounds.x_range(), used.y_range()));
}

pub fn share_right_width(ctx: &egui::Context, width: Option<f32>) {
    let key = Id::unique(SHARED_RIGHT_WIDTH);

    ctx.data_mut(|data| match width {
        Some(width) => {
            data.insert_temp(key, width);
        }

        None => data.remove::<f32>(key),
    });
}

pub fn shared_right_width(ctx: &egui::Context) -> Option<f32> {
    ctx.data(|data| data.get_temp::<f32>(Id::unique(SHARED_RIGHT_WIDTH)))
}

fn follow_resizing(ctx: &egui::Context, id: Id, widths: Rangef) {
    let Some(width) = PanelState::load(ctx, id).map(|state| state.size().x) else {
        return;
    };
    let seen_key = id.with(SEEN_RIGHT_WIDTH);

    let seen = ctx.data_mut(|data| {
        let seen = data.get_temp::<f32>(seen_key);

        data.insert_temp(seen_key, width);
        seen
    });
    let resized = seen.is_some_and(|seen| (seen - width).abs() > RESIZED_BY);
    let capped = width >= widths.max - CAPPED_SLACK;

    if resized && !capped {
        share_right_width(ctx, right_width(width));
    }
}

pub fn right_width(width: f32) -> Option<f32> {
    width
        .is_finite()
        .then(|| width.round().clamp(MIN_RIGHT_WIDTH, MAX_SIDE_WIDTH))
}

pub fn side_width(width: f32) -> f32 {
    if width.is_finite() {
        width.round().clamp(MIN_SIDE_WIDTH, MAX_SIDE_WIDTH)
    } else {
        DEFAULT_SIDE_WIDTH
    }
}

pub fn remember_controls_row(ctx: &egui::Context, rect: Option<Rect>) {
    let key = Id::unique(CONTROLS_ROW_KEY);

    ctx.data_mut(|data| match rect {
        Some(rect) => {
            data.insert_temp(key, rect);
        }

        None => data.remove::<Rect>(key),
    });
}

pub fn controls_row(ctx: &egui::Context) -> Option<Rect> {
    ctx.data(|data| data.get_temp::<Rect>(Id::unique(CONTROLS_ROW_KEY)))
}

pub fn controls_bottom(ctx: &egui::Context) -> f32 {
    controls_row(ctx).map_or(0.0, |row| row.max.y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_right_hand_panel_reserves_what_it_paints_when_its_contents_are_wider() {
        const PANEL: RightPanel = RightPanel {
            id: "wide-contents",
        };

        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(700.0, 500.0));
        let ctx = egui::Context::default();
        let mut central = None;

        for _ in 0..3 {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                ..egui::RawInput::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                PANEL.show(ui, 200.0, |ui| {
                    ui.add(egui::Label::new("x".repeat(120)).extend());
                });
                egui::CentralPanel::no_frame().show(ui, |ui| central = Some(ui.max_rect()));
            });

            output.textures_delta.clear();
        }

        let panel = PanelState::load(&ctx, egui::ViewportId::ROOT.root_ui_id().with(PANEL.id))
            .expect("the panel was shown")
            .outer_rect;
        let central = central.expect("the central panel was shown");

        assert!(screen.contains_rect(panel), "{panel:?}");
        assert!((panel.width() - 200.0).abs() < 1.0, "{panel:?}");
        assert!(
            central.max.x <= panel.min.x + 0.5,
            "{central:?} under {panel:?}"
        );
    }
}
