use egui::{
    Color32, Context, CornerRadius, Frame, Margin, Rect, Shape, Stroke, StrokeKind, Ui,
    layers::ShapeIdx,
};

use crate::appearance::{self, BORDER_WIDTH, FOCUS_WIDTH, SPACE_M, SPACE_XS, WINDOW_RADIUS};

pub const GUTTER: f32 = SPACE_M;
pub const RADIUS: u8 = WINDOW_RADIUS;
const TIGHT_GUTTER: f32 = SPACE_XS;
const ROOMY_WINDOW: f32 = 900.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Top,
    Left,
    Right,
}

pub fn gutter(ctx: &Context) -> f32 {
    if ctx.content_rect().width() < ROOMY_WINDOW {
        TIGHT_GUTTER
    } else {
        GUTTER
    }
}

impl Place {
    const fn outside(self, gutter: i8) -> Margin {
        match self {
            Self::Top => Margin {
                left: gutter,
                right: gutter,
                top: 0,
                bottom: 0,
            },
            Self::Left => Margin {
                left: gutter,
                right: 0,
                top: gutter,
                bottom: 0,
            },
            Self::Right => Margin {
                left: 0,
                right: gutter,
                top: gutter,
                bottom: 0,
            },
        }
    }
}

pub fn frame(ui: &Ui, place: Place) -> Frame {
    let tokens = appearance::tokens(ui);
    let gutter = gutter(ui.ctx()) as i8;

    Frame::new()
        .fill(tokens.panel)
        .stroke(edge(ui))
        .corner_radius(CornerRadius::same(RADIUS))
        .inner_margin(Margin::same(gutter))
        .outer_margin(place.outside(gutter))
}

pub fn view_area(ctx: &Context, outer: Rect) -> Rect {
    let gutter = gutter(ctx);
    Rect::from_min_max(
        outer.min + egui::vec2(gutter, gutter),
        outer.max - egui::vec2(gutter, 0.0),
    )
}

fn edge(ui: &Ui) -> Stroke {
    if appearance::is_high_contrast(ui) {
        Stroke::new(BORDER_WIDTH, appearance::tokens(ui).border)
    } else {
        Stroke::NONE
    }
}

pub struct Surroundings {
    under: ShapeIdx,
}

impl Surroundings {
    pub fn begin(ui: &Ui) -> Self {
        Self {
            under: ui.painter().add(Shape::Noop),
        }
    }

    pub fn finish(self, ui: &Ui, view: Option<Rect>, ringed: bool) {
        let window = ui.ctx().content_rect();
        let tokens = appearance::tokens(ui);
        let colour = appearance::surroundings(&tokens);

        let Some(view) = view else {
            ui.painter()
                .set(self.under, Shape::rect_filled(window, 0.0, colour));
            return;
        };

        ui.painter().set(
            self.under,
            Shape::Vec(
                around(window, view)
                    .into_iter()
                    .map(|part| Shape::rect_filled(part, 0.0, colour))
                    .collect(),
            ),
        );
        round_corners(ui, view, colour);

        let ring = if ringed {
            Stroke::new(FOCUS_WIDTH, tokens.accent_text)
        } else {
            edge(ui)
        };

        ui.painter()
            .rect_stroke(view, CornerRadius::same(RADIUS), ring, StrokeKind::Inside);
    }
}

fn around(window: Rect, hole: Rect) -> [Rect; 4] {
    let hole = hole.intersect(window);
    [
        Rect::from_min_max(window.min, egui::pos2(window.max.x, hole.min.y)),
        Rect::from_min_max(egui::pos2(window.min.x, hole.max.y), window.max),
        Rect::from_min_max(
            egui::pos2(window.min.x, hole.min.y),
            egui::pos2(hole.min.x, hole.max.y),
        ),
        Rect::from_min_max(
            egui::pos2(hole.max.x, hole.min.y),
            egui::pos2(window.max.x, hole.max.y),
        ),
    ]
}

fn round_corners(ui: &Ui, view: Rect, colour: Color32) {
    ui.painter().rect_stroke(
        view,
        CornerRadius::same(RADIUS),
        Stroke::new(GUTTER / 2.0, colour),
        StrokeKind::Outside,
    );
}
