use std::path::PathBuf;

use caditor_document::FeatureId;
use caditor_file::{
    Drawing, DrawingOptions, DrawingUnit, MAX_DRAWING_CURVES, MAX_SCALE, MIN_SCALE, Settings,
    UnitSource,
};
use caditor_geometry::{Plane, Point2};
use egui::{Id, Label, ScrollArea, Ui};

use crate::{
    appearance::SPACE_M,
    export, feature_tree, field,
    model::{Model, display_name},
    preferences,
    widgets::{self, DialogWidth, Tone},
};

const REMEMBERED_UNIT: &str = "This file names no unit, so the unit and scale start as in the last \
     import of a file that named none. Choose As the file says and a scale of 1 to read its numbers \
     as millimetres.";
const LAYER_LIST_HEIGHT: widgets::ListHeight = widgets::ListHeight::Short;
const RECENTRE_KEY: &str = "import.drawing.recentre";
const PLANE_KEY: &str = "import.drawing.plane";
const UNITLESS_UNIT_KEY: &str = "import.drawing.unitless.unit";
const UNITLESS_SCALE_KEY: &str = "import.drawing.unitless.scale";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlaneChoice {
    #[default]
    Xy,
    Xz,
    Yz,
}

impl PlaneChoice {
    const ALL: [Self; 3] = [Self::Xy, Self::Xz, Self::Yz];

    pub fn plane(self) -> Plane {
        match self {
            Self::Xy => Plane::XY,
            Self::Xz => Plane::XZ,
            Self::Yz => Plane::YZ,
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Xy => "xy",
            Self::Xz => "xz",
            Self::Yz => "yz",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Xy => "XY",
            Self::Xz => "XZ",
            Self::Yz => "YZ",
        }
    }

    fn hover(self) -> &'static str {
        match self {
            Self::Xy => "The ground plane, seen from above",
            Self::Xz => "The front plane, seen from the front",
            Self::Yz => "The side plane, seen from the right",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Arrangement {
    pub options: DrawingOptions,
    pub plane: PlaneChoice,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UnitlessStart {
    pub unit: DrawingUnit,
    pub scale: f64,
}

impl UnitlessStart {
    const DEFAULT: Self = Self {
        unit: DrawingUnit::AsInFile,
        scale: 1.0,
    };

    fn of(options: &DrawingOptions) -> Option<Self> {
        let chosen = Self {
            unit: options.unit,
            scale: options.scale,
        };
        (chosen != Self::DEFAULT && options.is_valid()).then_some(chosen)
    }

    fn from_settings(settings: &Settings) -> Option<Self> {
        let unit = DrawingUnit::ALL
            .into_iter()
            .find(|unit| settings.text(UNITLESS_UNIT_KEY) == Some(unit_key(*unit)))?;
        let scale = settings
            .number(UNITLESS_SCALE_KEY)
            .filter(|scale| (MIN_SCALE..=MAX_SCALE).contains(scale))
            .unwrap_or(1.0);
        Some(Self { unit, scale })
    }

    fn write(start: Option<Self>, settings: &mut Settings) {
        match start {
            Some(start) => {
                settings.set_text(UNITLESS_UNIT_KEY, unit_key(start.unit));
                settings.set_number(UNITLESS_SCALE_KEY, start.scale);
            }

            None => {
                settings.remove(UNITLESS_UNIT_KEY);
                settings.remove(UNITLESS_SCALE_KEY);
            }
        }
    }
}

fn unit_key(unit: DrawingUnit) -> &'static str {
    match unit {
        DrawingUnit::AsInFile => "file",
        DrawingUnit::Micrometres => "um",
        DrawingUnit::Millimetres => "mm",
        DrawingUnit::Centimetres => "cm",
        DrawingUnit::Metres => "m",
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StartingPlacement {
    pub recentre: bool,
    pub plane: PlaneChoice,
    pub unitless: Option<UnitlessStart>,
}

impl StartingPlacement {
    pub fn from_settings(settings: &Settings) -> Self {
        Self {
            recentre: settings.flag(RECENTRE_KEY).unwrap_or_default(),
            plane: PlaneChoice::ALL
                .into_iter()
                .find(|plane| settings.text(PLANE_KEY) == Some(plane.key()))
                .unwrap_or_default(),
            unitless: UnitlessStart::from_settings(settings),
        }
    }

    pub fn write(self, settings: &mut Settings) {
        if self.recentre {
            settings.set_flag(RECENTRE_KEY, true);
        } else {
            settings.remove(RECENTRE_KEY);
        }

        if self.plane == PlaneChoice::default() {
            settings.remove(PLANE_KEY);
        } else {
            settings.set_text(PLANE_KEY, self.plane.key());
        }

        UnitlessStart::write(self.unitless, settings);
    }

    fn arrangement(self, source: UnitSource) -> Arrangement {
        let start = match source {
            UnitSource::Assumed => self.unitless.unwrap_or(UnitlessStart::DEFAULT),
            UnitSource::Named => UnitlessStart::DEFAULT,
        };
        Arrangement {
            options: DrawingOptions {
                unit: start.unit,
                scale: start.scale,
                recentre: self.recentre,
                ..DrawingOptions::default()
            },
            plane: self.plane,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ImportOptionsCommand {
    Unit(DrawingUnit),
    Scale(f64),
    Recentre(bool),
    Plane(PlaneChoice),
    Layer { layer: usize, included: bool },
    AllLayers(bool),
    Confirm,
    Cancel,
}

#[derive(Clone, Debug, PartialEq)]
struct ArrangedSummary {
    bounds: Option<(Point2, Point2)>,
    curves: usize,
    empty: bool,
}

impl ArrangedSummary {
    fn of(drawing: &Drawing, options: &DrawingOptions) -> Self {
        let arranged = drawing.arranged(options);

        Self {
            bounds: arranged.bounds(),
            curves: arranged.curve_count(),
            empty: arranged.curves.is_empty(),
        }
    }
}

fn layer_curve_counts(drawing: &Drawing) -> Vec<usize> {
    (0..drawing.layers.len())
        .map(|layer| drawing.layer_curve_count(layer))
        .collect()
}

#[derive(Debug)]
pub struct Arranging {
    pub path: PathBuf,
    pub into: Option<FeatureId>,
    pub drawing: Drawing,
    pub arrangement: Arrangement,
    remembered: Option<UnitlessStart>,
    summary: ArrangedSummary,
    layer_curves: Vec<usize>,
    chosen_curves: usize,
    #[cfg(test)]
    walks: usize,
}

impl Arranging {
    pub fn new(
        path: PathBuf,
        into: Option<FeatureId>,
        drawing: Drawing,
        placement: StartingPlacement,
    ) -> Self {
        let arrangement = placement.arrangement(drawing.unit_source);
        let summary = ArrangedSummary::of(&drawing, &arrangement.options);
        let layer_curves = layer_curve_counts(&drawing);
        let chosen_curves = drawing.chosen_curve_count(&arrangement.options.left_out_layers);

        Self {
            path,
            into,
            drawing,
            arrangement,
            remembered: placement.unitless,
            summary,
            layer_curves,
            chosen_curves,
            #[cfg(test)]
            walks: 3,
        }
    }

    fn summarise(&mut self) {
        self.summary = ArrangedSummary::of(&self.drawing, &self.arrangement.options);

        #[cfg(test)]
        {
            self.walks += 1;
        }
    }

    fn count_chosen(&mut self) {
        self.chosen_curves = self
            .drawing
            .chosen_curve_count(&self.arrangement.options.left_out_layers);

        #[cfg(test)]
        {
            self.walks += 1;
        }
    }

    #[cfg(test)]
    pub fn walks(&self) -> usize {
        self.walks
    }

    #[cfg(test)]
    pub fn follows_a_fresh_count(&self) -> bool {
        self.summary == ArrangedSummary::of(&self.drawing, &self.arrangement.options)
            && self.layer_curves == layer_curve_counts(&self.drawing)
            && self.chosen_curves
                == self
                    .drawing
                    .chosen_curve_count(&self.arrangement.options.left_out_layers)
    }

    pub fn placement(&self) -> StartingPlacement {
        let unitless = match self.drawing.unit_source {
            UnitSource::Assumed => UnitlessStart::of(&self.arrangement.options),
            UnitSource::Named => self.remembered,
        };
        StartingPlacement {
            recentre: self.arrangement.options.recentre,
            plane: self.arrangement.plane,
            unitless,
        }
    }

    fn starts_from_memory(&self) -> bool {
        let options = &self.arrangement.options;

        self.drawing.unit_source == UnitSource::Assumed
            && self
                .remembered
                .is_some_and(|start| start.unit == options.unit && start.scale == options.scale)
    }

    pub fn perform(&mut self, command: ImportOptionsCommand) {
        let layers = self.drawing.layers.len();
        let Arrangement { options, plane } = &mut self.arrangement;

        match command {
            ImportOptionsCommand::Unit(unit) => options.unit = unit,
            ImportOptionsCommand::Scale(scale) => options.scale = scale,
            ImportOptionsCommand::Recentre(recentre) => options.recentre = recentre,
            ImportOptionsCommand::Plane(chosen) => *plane = chosen,

            ImportOptionsCommand::Layer {
                layer,
                included: true,
            } => {
                options.left_out_layers.remove(&layer);
            }

            ImportOptionsCommand::Layer {
                layer,
                included: false,
            } => {
                options.left_out_layers.insert(layer);
            }

            ImportOptionsCommand::AllLayers(true) => options.left_out_layers.clear(),

            ImportOptionsCommand::AllLayers(false) => {
                options.left_out_layers = (0..layers).collect()
            }

            ImportOptionsCommand::Confirm | ImportOptionsCommand::Cancel => {}
        }

        match command {
            ImportOptionsCommand::Unit(_)
            | ImportOptionsCommand::Scale(_)
            | ImportOptionsCommand::Recentre(_) => self.summarise(),

            ImportOptionsCommand::Layer { .. } | ImportOptionsCommand::AllLayers(_) => {
                self.summarise();
                self.count_chosen();
            }

            ImportOptionsCommand::Plane(_)
            | ImportOptionsCommand::Confirm
            | ImportOptionsCommand::Cancel => {}
        }
    }
}

fn unit_label(unit: DrawingUnit) -> &'static str {
    match unit {
        DrawingUnit::AsInFile => "As the file says",
        DrawingUnit::Micrometres => "µm",
        DrawingUnit::Millimetres => "mm",
        DrawingUnit::Centimetres => "cm",
        DrawingUnit::Metres => "m",
    }
}

fn unit_hover(unit: DrawingUnit) -> String {
    match unit {
        DrawingUnit::AsInFile => {
            "Use the unit the drawing names, or millimetres when it names none".to_owned()
        }

        other => format!("Read the drawing's numbers as {}", other.name()),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
enum ImportBlocked {
    #[error("Enter a number from 0.000001 to 1000000")]
    NotAScale,
    #[error("Choose at least one layer to import")]
    NoLayers,
}

fn parse_scale(text: &str) -> Result<f64, ImportBlocked> {
    text.parse::<f64>()
        .ok()
        .filter(|scale| scale.is_finite() && (MIN_SCALE..=MAX_SCALE).contains(scale))
        .ok_or(ImportBlocked::NotAScale)
}

pub fn dialog(
    ctx: &egui::Context,
    model: &Model,
    arranging: &Arranging,
    into_edited_sketch: bool,
) -> Option<ImportOptionsCommand> {
    let title = format!("Import “{}”", display_name(Some(&arranging.path)));
    let response = widgets::dialog(ctx, "import-drawing", &title, DialogWidth::Medium, |ui| {
        let mut command = None;

        let blocker = widgets::dialog_body(ui, |ui| {
            let Arrangement { options, plane } = &arranging.arrangement;
            let summary = &arranging.summary;

            export::heading(ui, "Units");

            let units: Vec<(DrawingUnit, &str, String)> = DrawingUnit::ALL
                .iter()
                .map(|unit| (*unit, unit_label(*unit), unit_hover(*unit)))
                .collect();
            let choices: Vec<(DrawingUnit, &str, &str)> = units
                .iter()
                .map(|(unit, label, hover)| (*unit, *label, hover.as_str()))
                .collect();

            if let Some(unit) = preferences::choice(ui, &choices, options.unit) {
                command = Some(ImportOptionsCommand::Unit(unit));
            }

            if arranging.starts_from_memory() {
                widgets::callout(ui, Tone::Info, |ui| {
                    ui.add(Label::new(REMEMBERED_UNIT).wrap());
                });
            }

            export::heading(ui, "Scale");

            let field = field::commit_field(
                ui,
                Id::unique("import-scale"),
                &options.scale.to_string(),
                widgets::FIELD_WIDTH,
                false,
                parse_scale,
            );

            if let Some(scale) = field.committed {
                command = Some(ImportOptionsCommand::Scale(scale));
            }

            if let Some(message) = &field.error {
                widgets::error_row(ui, message);
            }

            export::heading(ui, "Position");

            let mut recentre = options.recentre;

            if widgets::checkbox(ui, &mut recentre, "Centre the drawing on the origin")
                .on_hover_text("Move the middle of the drawing's outline to the sketch's origin")
                .changed()
            {
                command = Some(ImportOptionsCommand::Recentre(recentre));
            }

            if !into_edited_sketch {
                export::heading(ui, "Sketch plane");

                let planes: Vec<(PlaneChoice, &str, &str)> = PlaneChoice::ALL
                    .iter()
                    .map(|choice| (*choice, choice.label(), choice.hover()))
                    .collect();

                if let Some(choice) = preferences::choice(ui, &planes, *plane) {
                    command = Some(ImportOptionsCommand::Plane(choice));
                }
            }

            if arranging.drawing.layers.len() > 1 {
                layers(ui, arranging, &mut command);
            }

            ui.add_space(SPACE_M);

            let units = model.units();
            let message = match summary.bounds {
                Some((low, high)) => format!(
                    "{} drawn, {} wide and {} high.",
                    feature_tree::count(summary.curves, "curve", "curves"),
                    units.measured_length(high.x - low.x),
                    units.measured_length(high.y - low.y),
                ),
                None => "The drawing is empty.".to_owned(),
            };

            ui.label(widgets::muted(message, ui));

            let chosen = arranging.chosen_curves;

            if chosen > MAX_DRAWING_CURVES {
                widgets::callout(ui, Tone::Warning, |ui| {
                    ui.add(Label::new(too_many_curves(chosen)).wrap());
                });
            }

            if !options.is_valid() {
                Some(ImportBlocked::NotAScale)
            } else if summary.empty {
                Some(ImportBlocked::NoLayers)
            } else {
                None
            }
        });

        widgets::footer(ui, |ui| {
            let import = ui.add_enabled(blocker.is_none(), widgets::primary_button(ui, "Import"));
            let import = match blocker {
                Some(blocked) => import.on_disabled_hover_text(blocked.to_string()),
                None => import,
            };

            if import.clicked() {
                command = Some(ImportOptionsCommand::Confirm);
            }

            if ui.add(widgets::button("Cancel")).clicked() {
                command = Some(ImportOptionsCommand::Cancel);
            }
        });
        command
    });
    let closed = response
        .should_close()
        .then_some(ImportOptionsCommand::Cancel);
    response.inner.or(closed)
}

pub fn too_many_curves(chosen: usize) -> String {
    format!(
        "The chosen layers hold {chosen} curves, and a sketch holds at most {MAX_DRAWING_CURVES}, \
         so only the first {MAX_DRAWING_CURVES} will be imported. Leave out layers to import the \
         others."
    )
}

fn layers(ui: &mut Ui, arranging: &Arranging, command: &mut Option<ImportOptionsCommand>) {
    export::heading(ui, "Layers");

    let left_out = &arranging.arrangement.options.left_out_layers;

    ui.horizontal(|ui| {
        if ui.add(widgets::button("Select all")).clicked() {
            *command = Some(ImportOptionsCommand::AllLayers(true));
        }

        if ui.add(widgets::button("Select none")).clicked() {
            *command = Some(ImportOptionsCommand::AllLayers(false));
        }
    });

    let height = widgets::list_height(ui.ctx(), LAYER_LIST_HEIGHT);

    widgets::card(ui, |ui| {
        ScrollArea::vertical().max_height(height).show(ui, |ui| {
            for (layer, name) in arranging.drawing.layers.iter().enumerate() {
                let curves = arranging
                    .layer_curves
                    .get(layer)
                    .copied()
                    .unwrap_or_default();
                let label = format!(
                    "{name} ({})",
                    feature_tree::count(curves, "curve", "curves")
                );
                let mut included = !left_out.contains(&layer);

                if widgets::checkbox(ui, &mut included, label).changed() {
                    *command = Some(ImportOptionsCommand::Layer { layer, included });
                }
            }

            widgets::follow_keyboard_focus(ui);
        });
    });
}
