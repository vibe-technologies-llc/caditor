use std::sync::Arc;

use caditor_document::Rgb;
use egui::{
    Align, Align2, Color32, CursorIcon, FontId, Galley, Id, Painter, Pos2, Rect, Response, Role,
    Sense, Shape, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, accesskit::Live, vec2,
};

use crate::{
    appearance::{
        self, BORDER_WIDTH, CONTROL_HEIGHT, FOCUS_GAP, SMALL_RADIUS, SPACE_L, SPACE_M, SPACE_S,
        SPACE_SM, SPACE_XL, SPACE_XS, WIDGET_RADIUS,
    },
    body_appearance::DEFAULT_COLOUR,
    fonts, icons,
    scene_palette::{Canvas, Contrast},
    widgets,
};

const CONTRAST_KEY: &str = "canvas-contrast";
const CANVAS_KEY: &str = "canvas-lightness";
const GRID_KEY: &str = "canvas-grid";
const BODY_KEY: &str = "canvas-default-body";
pub const CUBE_DIMMEST_LABELLED_FACING: f64 = 0.3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chrome {
    pub backdrop: Color32,
    pub panel: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub dimension: Color32,
    pub hovered: Color32,
    pub selected: Color32,
    pub error: Color32,
    pub warning: Color32,
    pub prompt: Color32,
    pub snap: Color32,
    pub measure: Color32,
    pub focus: Color32,
    pub key_cap: Color32,
    pub key_cap_edge: Color32,
    pub control_hovered: Color32,
    pub control_pressed: Color32,
    pub control_edge: Color32,
    pub cube_face: Color32,
    pub cube_hovered: Color32,
    pub cube_pressed: Color32,
    pub cube_label: Color32,
    pub cube_label_on_hover: Color32,
    pub cube_edge: Color32,
    pub cube_divider: Color32,
}

const DARK_BACKDROP: Color32 = Color32::from_rgba_premultiplied(21, 24, 29, 235);
const DARK_SELECTED: Color32 = Color32::from_rgb(96, 176, 255);
const DARK_HOVERED: Color32 = Color32::from_rgb(255, 196, 84);
const DARK_SNAP: Color32 = Color32::from_rgb(80, 226, 236);

pub const DARK_CHROME: Chrome = Chrome {
    backdrop: DARK_BACKDROP,
    panel: Color32::from_rgb(DARK_BACKDROP.r(), DARK_BACKDROP.g(), DARK_BACKDROP.b()),
    text: Color32::from_rgb(228, 231, 238),
    muted: Color32::from_rgb(170, 176, 188),
    dimension: Color32::from_rgb(200, 206, 222),
    hovered: DARK_HOVERED,
    selected: DARK_SELECTED,
    error: Color32::from_rgb(255, 128, 118),
    warning: Color32::from_rgb(242, 190, 80),
    prompt: Color32::from_rgb(255, 214, 120),
    snap: DARK_SNAP,
    measure: DARK_SNAP,
    focus: DARK_SELECTED,
    key_cap: Color32::from_rgb(46, 51, 62),
    key_cap_edge: Color32::from_rgb(88, 95, 110),
    control_hovered: Color32::from_rgba_premultiplied(40, 45, 56, 235),
    control_pressed: Color32::from_rgba_premultiplied(58, 65, 80, 240),
    control_edge: Color32::from_rgba_premultiplied(70, 76, 90, 200),
    cube_face: Color32::from_rgb(58, 64, 76),
    cube_hovered: DARK_HOVERED,
    cube_pressed: Color32::from_rgb(222, 158, 50),
    cube_label: Color32::from_rgb(225, 228, 235),
    cube_label_on_hover: Color32::from_rgb(30, 24, 12),
    cube_edge: Color32::from_rgb(120, 130, 150),
    cube_divider: Color32::from_rgb(32, 36, 44),
};

const LIGHT_SELECTED: Color32 = Color32::from_rgb(0, 80, 176);
const LIGHT_SNAP: Color32 = Color32::from_rgb(0, 90, 104);

pub const LIGHT_CHROME: Chrome = Chrome {
    backdrop: Color32::from_rgba_premultiplied(234, 236, 239, 242),
    panel: Color32::from_rgb(248, 249, 251),
    text: Color32::from_rgb(24, 27, 33),
    muted: Color32::from_rgb(64, 70, 82),
    dimension: Color32::from_rgb(36, 48, 76),
    hovered: Color32::from_rgb(120, 66, 0),
    selected: LIGHT_SELECTED,
    error: Color32::from_rgb(160, 16, 16),
    warning: Color32::from_rgb(120, 70, 0),
    prompt: Color32::from_rgb(110, 60, 0),
    snap: LIGHT_SNAP,
    measure: LIGHT_SNAP,
    focus: LIGHT_SELECTED,
    key_cap: Color32::from_rgb(232, 235, 240),
    key_cap_edge: Color32::from_rgb(150, 156, 168),
    control_hovered: Color32::from_rgba_premultiplied(218, 221, 226, 240),
    control_pressed: Color32::from_rgba_premultiplied(206, 210, 217, 245),
    control_edge: Color32::from_rgba_premultiplied(118, 122, 132, 200),
    cube_face: Color32::from_rgb(200, 206, 216),
    cube_hovered: DARK_HOVERED,
    cube_pressed: Color32::from_rgb(222, 158, 50),
    cube_label: Color32::from_rgb(24, 27, 33),
    cube_label_on_hover: Color32::from_rgb(30, 24, 12),
    cube_edge: Color32::from_rgb(110, 118, 134),
    cube_divider: Color32::from_rgb(170, 176, 186),
};

impl Chrome {
    pub fn backdrop(&self, contrast: Contrast) -> Color32 {
        match contrast {
            Contrast::Standard => self.backdrop,
            Contrast::High => self.panel,
        }
    }

    pub fn cube_face(&self, facing: f64) -> Color32 {
        let brightness = CUBE_DARKEST_SHADE + CUBE_SHADE_RANGE * facing.clamp(0.0, 1.0);
        let shade = |channel: u8| (f64::from(channel) * brightness).min(255.0) as u8;
        Color32::from_rgb(
            shade(self.cube_face.r()),
            shade(self.cube_face.g()),
            shade(self.cube_face.b()),
        )
    }
}

pub const SMALL_SIZE: f32 = appearance::SMALL_SIZE;
pub const BODY_SIZE: f32 = appearance::BODY_SIZE;
pub const TITLE_SIZE: f32 = appearance::TITLE_SIZE;
pub const ICON_SIZE: f32 = appearance::ICON_SIZE;
pub const PADDING: Vec2 = vec2(SPACE_S, SPACE_XS);
pub const RADIUS: f32 = WIDGET_RADIUS as f32;
pub const MARGIN: f32 = SPACE_L;
pub const BUTTON_HEIGHT: f32 = CONTROL_HEIGHT;

const HINT_PADDING: Vec2 = vec2(SPACE_M, SPACE_SM);
const HINT_RADIUS: f32 = WIDGET_RADIUS as f32;
const HINT_SIZE: f32 = appearance::LABEL_SIZE;
const KEY_PADDING: Vec2 = vec2(SPACE_SM, SPACE_XS);
const KEY_RADIUS: f32 = SMALL_RADIUS as f32;
const CHIP_PADDING: Vec2 = vec2(SPACE_M, SPACE_XS);
const MOST_UNFOLDED: usize = 4;
pub const MORE_KEYS: &str = "More keys";
pub const FEWER_KEYS: &str = "Fewer keys";
const EDGE_WIDTH: f32 = BORDER_WIDTH;
const ATOM_GAP: f32 = SPACE_SM;
const ITEM_GAP: f32 = SPACE_XL;
const ROW_GAP: f32 = SPACE_SM;
const MIN_WRAPPED_ACTION: f32 = 48.0;
pub const HINT_SEPARATOR: &str = "   ";
const KEY_SEPARATOR: &str = ": ";
const ALTERNATIVE: &str = " or ";
const ALTERNATIVE_WORD: &str = "or";
const BUTTON_GAP: f32 = SPACE_SM;
const CUBE_DARKEST_SHADE: f64 = 0.75;
const CUBE_SHADE_RANGE: f64 = 0.35;

pub fn small() -> FontId {
    FontId::proportional(SMALL_SIZE)
}

pub fn body() -> FontId {
    FontId::proportional(BODY_SIZE)
}

pub fn title() -> FontId {
    FontId::new(TITLE_SIZE, fonts::medium())
}

pub fn emphasis() -> FontId {
    FontId::new(SMALL_SIZE, fonts::medium())
}

pub fn readout() -> FontId {
    FontId::monospace(SMALL_SIZE)
}

pub fn icon() -> FontId {
    FontId::new(ICON_SIZE, fonts::icons())
}

pub fn set_contrast(ctx: &egui::Context, contrast: Contrast) {
    ctx.data_mut(|data| data.insert_temp(Id::unique(CONTRAST_KEY), contrast));
}

fn contrast(ctx: &egui::Context) -> Contrast {
    ctx.data(|data| data.get_temp(Id::unique(CONTRAST_KEY)))
        .unwrap_or_default()
}

pub fn set_canvas(ctx: &egui::Context, canvas: Canvas) {
    ctx.data_mut(|data| data.insert_temp(Id::unique(CANVAS_KEY), canvas));
}

pub fn canvas(ctx: &egui::Context) -> Canvas {
    ctx.data(|data| data.get_temp(Id::unique(CANVAS_KEY)))
        .unwrap_or_default()
}

pub fn set_grid(ctx: &egui::Context, grid: Option<Color32>) {
    ctx.data_mut(|data| data.insert_temp(Id::unique(GRID_KEY), grid));
}

pub fn grid(ctx: &egui::Context) -> Option<Color32> {
    ctx.data(|data| data.get_temp(Id::unique(GRID_KEY)))
        .flatten()
}

pub fn set_body(ctx: &egui::Context, body: Rgb) {
    ctx.data_mut(|data| data.insert_temp(Id::unique(BODY_KEY), body));
}

pub fn body_colour(ctx: &egui::Context) -> Rgb {
    ctx.data(|data| data.get_temp(Id::unique(BODY_KEY)))
        .unwrap_or(DEFAULT_COLOUR)
}

pub fn chrome(ctx: &egui::Context) -> &'static Chrome {
    canvas(ctx).chrome()
}

fn backdrop(ctx: &egui::Context, rect: Rect) -> Shape {
    Shape::rect_filled(rect, RADIUS, chrome(ctx).backdrop(contrast(ctx)))
}

pub fn paint_backdrop(painter: &Painter, rect: Rect) {
    painter.add(backdrop(painter.ctx(), rect));
}

#[derive(Default)]
pub struct Labels {
    shapes: Vec<Shape>,
}

impl Labels {
    pub fn add(&mut self, ctx: &egui::Context, rect: Rect, galley: Arc<Galley>, color: Color32) {
        self.shapes.push(backdrop(ctx, rect));
        self.shapes
            .push(Shape::galley(rect.min + PADDING, galley, color));
    }

    pub fn extend(&mut self, shapes: impl IntoIterator<Item = Shape>) {
        self.shapes.extend(shapes);
    }

    pub fn paint(self, painter: &Painter) {
        painter.extend(self.shapes);
    }
}

pub fn announce(ui: &Ui, rect: Rect, name: &str, text: &str, live: Option<Live>) {
    let response = ui.interact(
        rect,
        ui.scope_id().with(("canvas text", name)),
        Sense::hover(),
    );

    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    if let Some(live) = live {
        ui.ctx()
            .accesskit_node_builder(response.id, |node| node.set_live(live));
    }
}

pub fn chip_size(text: Vec2) -> Vec2 {
    text + PADDING * 2.0
}

pub struct Label {
    galley: Arc<Galley>,
    color: Color32,
}

impl Label {
    pub fn new(
        painter: &Painter,
        text: impl ToString,
        font: FontId,
        color: Color32,
        max_width: f32,
    ) -> Self {
        let wrap_width = (max_width - PADDING.x * 2.0).max(0.0);
        Self {
            galley: painter.layout(text.to_string(), font, color, wrap_width),
            color,
        }
    }

    pub fn size(&self) -> Vec2 {
        chip_size(self.galley.size())
    }

    pub fn paint(self, painter: &Painter, min: Pos2) -> Rect {
        let rect = Rect::from_min_size(min, self.size());

        paint_backdrop(painter, rect);
        painter.galley(rect.min + PADDING, self.galley, self.color);
        rect
    }

    pub fn paint_at(self, painter: &Painter, anchor: Pos2, align: Align2) -> Rect {
        let rect = align.anchor_size(anchor, self.size());
        self.paint(painter, rect.min)
    }
}

pub fn label(
    painter: &Painter,
    anchor: Pos2,
    align: Align2,
    text: impl ToString,
    font: FontId,
    color: Color32,
) -> Rect {
    wrapped_label(painter, anchor, align, text, font, color, f32::INFINITY)
}

pub fn wrapped_label(
    painter: &Painter,
    anchor: Pos2,
    align: Align2,
    text: impl ToString,
    font: FontId,
    color: Color32,
    max_width: f32,
) -> Rect {
    Label::new(painter, text, font, color, max_width).paint_at(painter, anchor, align)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HintPart<'a> {
    Keys { keys: Vec<&'a str>, action: &'a str },
    Text(&'a str),
}

pub fn hint_parts(text: &str) -> Vec<HintPart<'_>> {
    text.split(HINT_SEPARATOR)
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(|part| {
            part.split_once(KEY_SEPARATOR)
                .and_then(|(keys, action)| {
                    let keys: Vec<&str> = keys.split(ALTERNATIVE).collect();
                    let all_keys = keys
                        .iter()
                        .all(|key| !key.is_empty() && !key.contains(char::is_whitespace));
                    all_keys.then_some(HintPart::Keys { keys, action })
                })
                .unwrap_or(HintPart::Text(part))
        })
        .collect()
}

#[cfg(test)]
pub fn hint_texts(text: &str) -> Vec<&str> {
    hint_parts(text)
        .into_iter()
        .flat_map(|part| match part {
            HintPart::Keys { keys, action } => {
                let mut texts = Vec::new();

                for (index, key) in keys.into_iter().enumerate() {
                    if index > 0 {
                        texts.push(ALTERNATIVE_WORD);
                    }
                    texts.push(key);
                }
                texts.push(action);
                texts
            }
            HintPart::Text(text) => vec![text],
        })
        .collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rank {
    #[default]
    Main,
    Useful,
    Extra,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyHint {
    keys: Vec<String>,
    action: String,
    rank: Rank,
}

impl KeyHint {
    pub fn new(keys: &str, action: impl Into<String>) -> Self {
        Self {
            keys: keys.split(ALTERNATIVE).map(str::to_owned).collect(),
            action: action.into(),
            rank: Rank::Main,
        }
    }

    pub fn note(text: impl Into<String>) -> Self {
        Self {
            keys: Vec::new(),
            action: text.into(),
            rank: Rank::Main,
        }
    }

    #[must_use]
    pub fn ranked(self, rank: Rank) -> Self {
        Self { rank, ..self }
    }

    pub fn rank(&self) -> Rank {
        self.rank
    }

    pub fn spoken(&self) -> String {
        if self.keys.is_empty() {
            self.action.clone()
        } else {
            format!(
                "{}{KEY_SEPARATOR}{}",
                self.keys.join(ALTERNATIVE),
                self.action
            )
        }
    }

    fn of(part: HintPart<'_>, rank: Rank) -> Self {
        match part {
            HintPart::Keys { keys, action } => Self {
                keys: keys.into_iter().map(str::to_owned).collect(),
                action: action.to_owned(),
                rank,
            },
            HintPart::Text(text) => Self::note(text).ranked(rank),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HintList(Vec<KeyHint>);

impl HintList {
    pub fn parsed(text: &str) -> Self {
        Self::parsed_as(text, Rank::Main)
    }

    pub fn parsed_as(text: &str, rank: Rank) -> Self {
        hint_parts(text)
            .into_iter()
            .map(|part| KeyHint::of(part, rank))
            .collect()
    }

    pub fn push(&mut self, hint: KeyHint) {
        self.0.push(hint);
    }

    #[must_use]
    pub fn with(mut self, hint: KeyHint) -> Self {
        self.push(hint);
        self
    }

    #[must_use]
    pub fn and(mut self, other: Self) -> Self {
        self.0.extend(other.0);
        self
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn folds(&self) -> bool {
        self.0.len() > MOST_UNFOLDED
    }

    fn shown_places(&self, expanded: bool) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.0.len()).collect();

        if expanded || !self.folds() {
            return order;
        }
        order.sort_by_key(|index| self.0.get(*index).map(KeyHint::rank));
        order.truncate(MOST_UNFOLDED);
        order.sort_unstable();
        order
    }

    pub fn shown(&self, expanded: bool) -> Vec<&KeyHint> {
        self.shown_places(expanded)
            .into_iter()
            .filter_map(|index| self.0.get(index))
            .collect()
    }

    pub fn hidden(&self, expanded: bool) -> Vec<&KeyHint> {
        let shown = self.shown_places(expanded);
        self.0
            .iter()
            .enumerate()
            .filter(|(index, _)| !shown.contains(index))
            .map(|(_, hint)| hint)
            .collect()
    }

    pub fn spoken_folded(&self, expanded: bool) -> String {
        let shown = spoken(self.shown(expanded).into_iter());
        match self.hidden(expanded).len() {
            0 => shown,
            hidden => format!("{shown}. {}", more_keys_words(hidden)),
        }
    }

    #[cfg(test)]
    pub fn texts(&self) -> Vec<&str> {
        self.0
            .iter()
            .flat_map(|hint| {
                let mut texts = Vec::new();

                for (index, key) in hint.keys.iter().enumerate() {
                    if index > 0 {
                        texts.push(ALTERNATIVE_WORD);
                    }
                    texts.push(key.as_str());
                }
                texts.push(hint.action.as_str());
                texts
            })
            .collect()
    }
}

impl FromIterator<KeyHint> for HintList {
    fn from_iter<I: IntoIterator<Item = KeyHint>>(iter: I) -> Self {
        Self(iter.into_iter().collect())
    }
}

fn spoken<'a>(hints: impl Iterator<Item = &'a KeyHint>) -> String {
    hints.map(KeyHint::spoken).collect::<Vec<_>>().join(". ")
}

pub fn more_keys_words(hidden: usize) -> String {
    format!("{MORE_KEYS} ({hidden})")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AtomKind {
    Text,
    Key,
    Chip,
}

struct Atom {
    galley: Arc<Galley>,
    kind: AtomKind,
    size: Vec2,
}

impl Atom {
    fn text(painter: &Painter, text: &str, wrap_width: f32) -> Self {
        let muted = chrome(painter.ctx()).muted;
        let galley = painter.layout(
            text.to_owned(),
            FontId::proportional(HINT_SIZE),
            muted,
            wrap_width,
        );
        Self {
            size: galley.size(),
            galley,
            kind: AtomKind::Text,
        }
    }

    fn key(painter: &Painter, key: &str) -> Self {
        let text = chrome(painter.ctx()).text;
        let galley = painter.layout_no_wrap(
            key.to_owned(),
            FontId::new(HINT_SIZE, fonts::medium()),
            text,
        );
        Self {
            size: galley.size() + KEY_PADDING * 2.0,
            galley,
            kind: AtomKind::Key,
        }
    }

    fn chip(painter: &Painter, words: String) -> Self {
        let text = chrome(painter.ctx()).text;
        let galley = painter.layout_no_wrap(words, FontId::new(HINT_SIZE, fonts::medium()), text);
        Self {
            size: galley.size() + CHIP_PADDING * 2.0,
            galley,
            kind: AtomKind::Chip,
        }
    }
}

struct Item {
    atoms: Vec<Atom>,
}

impl Item {
    fn width(&self) -> f32 {
        let gaps = self.atoms.len().saturating_sub(1) as f32 * ATOM_GAP;
        self.atoms.iter().map(|atom| atom.size.x).sum::<f32>() + gaps
    }

    fn height(&self) -> f32 {
        self.atoms
            .iter()
            .map(|atom| atom.size.y)
            .fold(0.0, f32::max)
    }

    fn of(painter: &Painter, hint: &KeyHint, inner_width: f32) -> Self {
        if hint.keys.is_empty() {
            return Self {
                atoms: vec![Atom::text(painter, &hint.action, inner_width)],
            };
        }

        let mut item = Self {
            atoms: Self::of_keys(painter, &hint.keys),
        };

        let wrap = (inner_width - item.width() - ATOM_GAP).max(MIN_WRAPPED_ACTION);

        item.atoms.push(Atom::text(painter, &hint.action, wrap));
        item
    }

    fn of_keys(painter: &Painter, keys: &[String]) -> Vec<Atom> {
        let mut atoms = Vec::new();

        for (index, key) in keys.iter().enumerate() {
            if index > 0 {
                atoms.push(Atom::text(painter, ALTERNATIVE_WORD, f32::INFINITY));
            }
            atoms.push(Atom::key(painter, key));
        }
        atoms
    }
}

struct Row {
    items: Vec<Item>,
    width: f32,
    height: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChipLook {
    pub hovered: bool,
    pub pressed: bool,
    pub focused: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Folding {
    Whole,
    Folded,
    Expanded,
}

pub struct Hints {
    rows: Vec<Row>,
    align: Align,
    padding: Vec2,
    size: Vec2,
}

impl Hints {
    pub fn new(painter: &Painter, hints: &HintList, max_width: f32, align: Align) -> Self {
        Self::laid_out(
            painter,
            hints,
            max_width,
            align,
            HINT_PADDING,
            Folding::Whole,
        )
    }

    pub fn bare(painter: &Painter, hints: &HintList, max_width: f32, align: Align) -> Self {
        Self::laid_out(painter, hints, max_width, align, Vec2::ZERO, Folding::Whole)
    }

    pub fn folded(
        painter: &Painter,
        hints: &HintList,
        max_width: f32,
        align: Align,
        expanded: bool,
    ) -> Self {
        let folding = match (hints.folds(), expanded) {
            (false, _) => Folding::Whole,
            (true, false) => Folding::Folded,
            (true, true) => Folding::Expanded,
        };
        Self::laid_out(painter, hints, max_width, align, HINT_PADDING, folding)
    }

    fn laid_out(
        painter: &Painter,
        hints: &HintList,
        max_width: f32,
        align: Align,
        padding: Vec2,
        folding: Folding,
    ) -> Self {
        let inner_width = (max_width - padding.x * 2.0).max(0.0);
        let expanded = folding != Folding::Folded;

        let mut items: Vec<Item> = hints
            .shown(expanded)
            .into_iter()
            .map(|hint| Item::of(painter, hint, inner_width))
            .collect();
        let chip = match folding {
            Folding::Whole => None,
            Folding::Folded => Some(more_keys_words(hints.hidden(false).len())),
            Folding::Expanded => Some(FEWER_KEYS.to_owned()),
        };

        if let Some(words) = chip {
            items.push(Item {
                atoms: vec![Atom::chip(painter, words)],
            });
        }

        let mut rows: Vec<Row> = Vec::new();

        for item in items {
            let (width, height) = (item.width(), item.height());
            match rows.last_mut() {
                Some(row) if row.width + ITEM_GAP + width <= inner_width => {
                    row.width += ITEM_GAP + width;
                    row.height = row.height.max(height);
                    row.items.push(item);
                }
                _ => rows.push(Row {
                    items: vec![item],
                    width,
                    height,
                }),
            }
        }

        let width = rows.iter().map(|row| row.width).fold(0.0, f32::max);
        let gaps = rows.len().saturating_sub(1) as f32 * ROW_GAP;
        let height = rows.iter().map(|row| row.height).sum::<f32>() + gaps;
        Self {
            rows,
            align,
            padding,
            size: vec2(width, height) + padding * 2.0,
        }
    }

    pub fn size(&self) -> Vec2 {
        self.size
    }

    fn atoms(&self) -> impl Iterator<Item = &Atom> {
        self.rows
            .iter()
            .flat_map(|row| &row.items)
            .flat_map(|item| &item.atoms)
    }

    pub fn chip_rect(&self, min: Pos2) -> Option<Rect> {
        self.placed(min)
            .into_iter()
            .zip(self.atoms())
            .find(|(_, atom)| atom.kind == AtomKind::Chip)
            .map(|(rect, _)| rect)
    }

    fn placed(&self, min: Pos2) -> Vec<Rect> {
        let inner = Rect::from_min_size(min, self.size).shrink2(self.padding);
        let mut top = inner.top();
        let mut placed = Vec::new();

        for row in &self.rows {
            let mut x = match self.align {
                Align::Min => inner.left(),
                Align::Center => inner.center().x - row.width / 2.0,
                Align::Max => inner.right() - row.width,
            };

            for item in &row.items {
                for atom in &item.atoms {
                    let atom_rect = Rect::from_min_size(
                        Pos2::new(x, top + (row.height - atom.size.y) / 2.0),
                        atom.size,
                    );

                    placed.push(atom_rect);
                    x = atom_rect.right() + ATOM_GAP;
                }
                x += ITEM_GAP - ATOM_GAP;
            }
            top += row.height + ROW_GAP;
        }
        placed
    }

    pub fn paint(self, painter: &Painter, min: Pos2) -> Rect {
        self.paint_with(painter, min, ChipLook::default())
    }

    pub fn paint_with(self, painter: &Painter, min: Pos2, look: ChipLook) -> Rect {
        let rect = Rect::from_min_size(min, self.size);

        if self.rows.is_empty() {
            return rect;
        }
        if self.padding != Vec2::ZERO {
            let chrome = chrome(painter.ctx());

            painter.rect(
                rect,
                HINT_RADIUS,
                chrome.panel,
                Stroke::new(EDGE_WIDTH, chrome.control_edge),
                StrokeKind::Inside,
            );
        }

        let placed = self.placed(min);
        let atoms = self
            .rows
            .into_iter()
            .flat_map(|row| row.items)
            .flat_map(|item| item.atoms);

        for (atom_rect, atom) in placed.into_iter().zip(atoms) {
            paint_atom(painter, atom_rect, atom, look);
        }
        rect
    }
}

fn paint_atom(painter: &Painter, rect: Rect, atom: Atom, look: ChipLook) {
    let chrome = chrome(painter.ctx());
    match atom.kind {
        AtomKind::Key => {
            painter.rect(
                rect,
                KEY_RADIUS,
                chrome.key_cap,
                Stroke::new(EDGE_WIDTH, chrome.key_cap_edge),
                StrokeKind::Inside,
            );
            painter.galley(rect.min + KEY_PADDING, atom.galley, chrome.text);
        }
        AtomKind::Chip => {
            let fill = if look.pressed {
                chrome.control_pressed
            } else if look.hovered || look.focused {
                chrome.control_hovered
            } else {
                chrome.panel
            };

            painter.rect(
                rect,
                HINT_RADIUS,
                fill,
                Stroke::new(EDGE_WIDTH, chrome.control_edge),
                StrokeKind::Inside,
            );
            painter.galley(rect.min + CHIP_PADDING, atom.galley, chrome.text);
            if look.focused {
                widgets::paint_focus_ring_in(
                    painter,
                    rect.expand(FOCUS_GAP),
                    HINT_RADIUS,
                    chrome.focus,
                );
            }
        }
        AtomKind::Text => painter.galley(rect.min, atom.galley, chrome.muted),
    }
}

pub fn button(ui: &Ui, rect: Rect, id: Id, glyph: &str, text: &str) -> Response {
    control(ui, rect, id, (glyph, Some(text), None), text)
}

pub fn icon_button(ui: &Ui, rect: Rect, id: Id, glyph: &str, name: &str) -> Response {
    control(ui, rect, id, (glyph, None, None), name)
}

pub fn menu_button(
    ui: &Ui,
    rect: Rect,
    id: Id,
    (glyph, text): (&str, &str),
    name: &str,
) -> Response {
    control(
        ui,
        rect,
        id,
        (glyph, Some(text), Some(icons::MENU_CARET)),
        name,
    )
}

pub fn button_width(ui: &Ui, glyph: &str, text: &str) -> f32 {
    let painter = ui.painter();
    let width = |text: &str, font: FontId| {
        painter
            .layout_no_wrap(text.to_owned(), font, Color32::WHITE)
            .size()
            .x
    };
    width(glyph, icon()) + BUTTON_GAP + width(text, emphasis()) + 2.0 * PADDING.x + 2.0 * BUTTON_GAP
}

pub fn menu_button_width(ui: &Ui, glyph: &str, text: &str) -> f32 {
    let painter = ui.painter();
    let width = |text: &str, font: FontId| {
        painter
            .layout_no_wrap(text.to_owned(), font, Color32::WHITE)
            .size()
            .x
    };
    width(glyph, icon())
        + BUTTON_GAP
        + width(text, emphasis())
        + BUTTON_GAP
        + width(icons::MENU_CARET, icon())
        + 2.0 * PADDING.x
        + 2.0 * BUTTON_GAP
}

fn control(
    ui: &Ui,
    rect: Rect,
    id: Id,
    (glyph, text, trailing): (&str, Option<&str>, Option<&str>),
    name: &str,
) -> Response {
    let response = ui.interact(rect, id, Sense::click());

    response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), name));

    let chrome = chrome(ui.ctx());
    let fill = if response.is_pointer_button_down_on() {
        chrome.control_pressed
    } else if response.hovered() || response.has_focus() {
        chrome.control_hovered
    } else {
        chrome.backdrop
    };

    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let painter = ui.painter();

    painter.rect(
        rect,
        RADIUS,
        fill,
        Stroke::new(EDGE_WIDTH, chrome.control_edge),
        StrokeKind::Inside,
    );

    let glyph = painter.layout_no_wrap(glyph.to_owned(), icon(), chrome.text);
    let label = text.map(|text| painter.layout_no_wrap(text.to_owned(), emphasis(), chrome.text));
    let caret = trailing.map(|caret| painter.layout_no_wrap(caret.to_owned(), icon(), chrome.text));
    let label_width = label
        .as_ref()
        .map_or(0.0, |label| BUTTON_GAP + label.size().x);
    let caret_width = caret
        .as_ref()
        .map_or(0.0, |caret| BUTTON_GAP + caret.size().x);
    let glyph_width = glyph.size().x;

    let left = rect.center().x - (glyph_width + label_width + caret_width) / 2.0;
    let centred = |height: f32| rect.center().y - height / 2.0;
    let label_left = left + glyph_width + BUTTON_GAP;

    painter.galley(Pos2::new(left, centred(glyph.size().y)), glyph, chrome.text);
    if let Some(label) = label {
        let label_top = centred(label.size().y);

        painter.galley(Pos2::new(label_left, label_top), label, chrome.text);
    }
    if let Some(caret) = caret {
        let caret_left = left + glyph_width + label_width + BUTTON_GAP;
        let caret_top = centred(caret.size().y);

        painter.galley(Pos2::new(caret_left, caret_top), caret, chrome.text);
    }
    if response.has_focus() {
        widgets::paint_focus_ring_in(painter, rect.expand(FOCUS_GAP), RADIUS, chrome.focus);
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::appearance::tests::{HIGHLY_READABLE, READABLE, contrast_ratio};

    fn over(fill: Color32, below: Color32) -> Color32 {
        let uncovered = 1.0 - f32::from(fill.a()) / 255.0;
        let channel =
            |above: u8, under: u8| (f32::from(above) + uncovered * f32::from(under)).round() as u8;
        Color32::from_rgb(
            channel(fill.r(), below.r()),
            channel(fill.g(), below.g()),
            channel(fill.b(), below.b()),
        )
    }

    const CHROMES: [(&str, Chrome); 2] = [("dark", DARK_CHROME), ("light", LIGHT_CHROME)];

    fn below(chrome: &Chrome) -> [Color32; 3] {
        [Color32::BLACK, Color32::WHITE, chrome.hovered]
    }

    fn label_colours(chrome: &Chrome) -> [(&'static str, Color32); 10] {
        [
            ("muted", chrome.muted),
            ("dimension", chrome.dimension),
            ("hovered", chrome.hovered),
            ("selected", chrome.selected),
            ("error", chrome.error),
            ("warning", chrome.warning),
            ("prompt", chrome.prompt),
            ("snap", chrome.snap),
            ("measure", chrome.measure),
            ("focus", chrome.focus),
        ]
    }

    #[test]
    fn canvas_text_is_readable_over_its_backdrop_on_any_background() {
        for (name, chrome) in CHROMES {
            for below in below(&chrome) {
                let backdrop = over(chrome.backdrop, below);

                assert!(
                    contrast_ratio(chrome.text, backdrop) >= HIGHLY_READABLE,
                    "{name}"
                );
                for (what, color) in label_colours(&chrome) {
                    let ratio = contrast_ratio(color, backdrop);

                    assert!(
                        ratio >= READABLE,
                        "{name} {what} over {below:?} is {ratio:.2}:1"
                    );
                }
            }
        }
    }

    #[test]
    fn high_contrast_labels_sit_on_an_opaque_backdrop_holding_every_colour_to_seven_to_one() {
        for (name, chrome) in CHROMES {
            let backdrop = chrome.backdrop(Contrast::High);

            assert_eq!(backdrop.a(), 255);

            let text = ("text", chrome.text);

            for (what, color) in label_colours(&chrome).into_iter().chain([text]) {
                let ratio = contrast_ratio(color, backdrop);

                assert!(ratio >= HIGHLY_READABLE, "{name} {what} is {ratio:.2}:1");
            }

            assert_eq!(chrome.backdrop(Contrast::Standard), chrome.backdrop);
        }
    }

    #[test]
    fn key_caps_and_canvas_controls_keep_their_text_readable_in_every_state() {
        for (name, chrome) in CHROMES {
            assert!(
                contrast_ratio(chrome.text, chrome.key_cap) >= HIGHLY_READABLE,
                "{name}"
            );
            assert!(
                contrast_ratio(chrome.text, chrome.panel) >= HIGHLY_READABLE,
                "{name}"
            );
            assert!(
                contrast_ratio(chrome.muted, chrome.panel) >= READABLE,
                "{name}"
            );
            assert!(
                contrast_ratio(chrome.error, chrome.panel) >= READABLE,
                "{name}"
            );

            for (what, fill) in [
                ("hovered chip", chrome.control_hovered),
                ("pressed chip", chrome.control_pressed),
            ] {
                let ratio = contrast_ratio(chrome.text, over(fill, chrome.panel));

                assert!(
                    ratio >= READABLE,
                    "{name} text on a {what} over the hint panel is {ratio:.2}:1"
                );
            }
            for below in below(&chrome) {
                for (what, fill) in [
                    ("control", chrome.backdrop),
                    ("hovered control", chrome.control_hovered),
                    ("pressed control", chrome.control_pressed),
                ] {
                    let ratio = contrast_ratio(chrome.text, over(fill, below));

                    assert!(
                        ratio >= READABLE,
                        "{name} text on a {what} over {below:?} is {ratio:.2}:1"
                    );
                }
            }
        }
    }

    #[test]
    fn view_cube_labels_are_readable_on_every_cell_state() {
        let steps = 10;
        for (name, chrome) in CHROMES {
            for step in 0..=steps {
                let facing = CUBE_DIMMEST_LABELLED_FACING
                    + (1.0 - CUBE_DIMMEST_LABELLED_FACING) * f64::from(step) / f64::from(steps);
                let ratio = contrast_ratio(chrome.cube_label, chrome.cube_face(facing));

                assert!(
                    ratio >= READABLE,
                    "{name} facing {facing:.2} is {ratio:.2}:1"
                );
            }
            for (what, fill) in [
                ("hovered", chrome.cube_hovered),
                ("pressed", chrome.cube_pressed),
            ] {
                let ratio = contrast_ratio(chrome.cube_label_on_hover, fill);

                assert!(ratio >= READABLE, "{name} the {what} cell is {ratio:.2}:1");
            }
        }
    }

    #[test]
    fn a_long_hint_list_shows_its_most_wanted_items_in_their_order_and_hides_the_rest() {
        let hints = HintList::default()
            .with(KeyHint::note("Rectangle from two corners").ranked(Rank::Useful))
            .with(KeyHint::new("Ctrl", "place freely").ranked(Rank::Extra))
            .with(KeyHint::new("Esc", "cancel"))
            .with(KeyHint::new("Alt", "snap").ranked(Rank::Extra))
            .with(KeyHint::new("R", "from its centre").ranked(Rank::Useful))
            .with(KeyHint::new("Backspace", "take back"));

        let shown: Vec<String> = hints
            .shown(false)
            .iter()
            .map(|hint| hint.spoken())
            .collect();
        let hidden: Vec<String> = hints
            .hidden(false)
            .iter()
            .map(|hint| hint.spoken())
            .collect();

        assert!(hints.folds());
        assert_eq!(
            shown,
            [
                "Rectangle from two corners",
                "Esc: cancel",
                "R: from its centre",
                "Backspace: take back"
            ]
        );
        assert_eq!(hidden, ["Ctrl: place freely", "Alt: snap"]);
        assert_eq!(hints.shown(true).len(), 6);
        assert!(hints.hidden(true).is_empty());
        assert!(hints.spoken_folded(false).ends_with(&more_keys_words(2)));
    }

    #[test]
    fn a_short_hint_list_never_folds() {
        let hints = HintList::parsed("Esc: cancel   Ctrl: place freely   ] or [: sides");

        assert!(!hints.folds());
        assert_eq!(hints.shown(false).len(), 3);
        assert_eq!(
            hints.texts(),
            [
                "Esc",
                "cancel",
                "Ctrl",
                "place freely",
                "]",
                "or",
                "[",
                "sides"
            ]
        );
    }

    #[test]
    fn hints_split_into_keys_and_actions_and_keep_plain_text_whole() {
        assert_eq!(
            hint_parts("Right-drag: orbit   ] or [: more or fewer sides   Type x, y or a: b"),
            vec![
                HintPart::Keys {
                    keys: vec!["Right-drag"],
                    action: "orbit"
                },
                HintPart::Keys {
                    keys: vec!["]", "["],
                    action: "more or fewer sides"
                },
                HintPart::Text("Type x, y or a: b"),
            ]
        );
        assert_eq!(
            hint_texts("Esc: cancel   Middle-drag or Shift+right-drag: pan"),
            vec![
                "Esc",
                "cancel",
                "Middle-drag",
                "or",
                "Shift+right-drag",
                "pan"
            ]
        );
    }
}
