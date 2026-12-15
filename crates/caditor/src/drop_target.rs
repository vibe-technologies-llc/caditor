use std::path::PathBuf;

use egui::{
    Align2, Area, Context, CornerRadius, HoveredFile, Id, Label, LayerId, Order, Rect, RichText,
    Stroke, StrokeKind,
};

use crate::{
    appearance::{self, CARD_RADIUS, SPACE_M},
    files::{has_importable_extension, is_drawing_file, is_model_file},
    icons,
    model::display_name,
    widgets::{self, Tone},
};

const CARD_WIDTH: f32 = 380.0;
const FRAME_INSET: f32 = 8.0;
const FRAME_WIDTH: f32 = 2.0;
const BLOCKED: &str = "Finish with the open dialog before dropping files on caditor.";
const IMPORT_RUNNING: &str =
    "An import is already running. Drop the files again once it has finished.";
pub const MIXED: &str =
    "Drop a single model to open it, or drawings, STEP files and meshes to import them.";
const ANYTHING: &str =
    "A model opens; DXF and SVG drawings, STEP files and STL, OBJ and 3MF meshes are imported.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Situation {
    pub blocked: bool,
    pub importing: bool,
    pub into_sketch: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verdict {
    pub tone: Tone,
    pub title: String,
    pub detail: String,
}

impl Verdict {
    fn info(title: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            tone: Tone::Info,
            title: title.into(),
            detail: detail.into(),
        }
    }

    fn glyph(&self) -> &'static str {
        match self.tone {
            Tone::Info => icons::DROP_FILES,
            tone => tone.icon(),
        }
    }

    fn warning(title: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            tone: Tone::Warning,
            title: title.into(),
            detail: detail.into(),
        }
    }
}

pub fn verdict(paths: &[PathBuf], situation: Situation) -> Verdict {
    if paths.is_empty() {
        return Verdict::info("Drop to open or import", ANYTHING);
    }

    if situation.blocked {
        return Verdict::warning("Not now", BLOCKED);
    }

    let models = paths.iter().filter(|path| is_model_file(path)).count();
    match (models, paths) {
        (0, _) if situation.importing => Verdict::warning("Not now", IMPORT_RUNNING),
        (0, _) => importing(paths, situation),
        (1, [path]) => Verdict::info(
            format!("Drop to open {}", display_name(Some(path))),
            "It replaces the model open now; unsaved changes are asked about first.",
        ),
        _ => Verdict::warning("Not one model", MIXED),
    }
}

fn importing(paths: &[PathBuf], situation: Situation) -> Verdict {
    if let Some(unknown) = paths.iter().find(|path| !has_importable_extension(path)) {
        return Verdict::warning(
            format!(
                "{} may not be a drawing, a STEP file or a mesh",
                display_name(Some(unknown))
            ),
            "Dropping it reads it, then imports it or says why it cannot be imported.",
        );
    }

    let [path] = paths else {
        return Verdict::info(
            format!("Drop to import {} files", paths.len()),
            "They are imported one after another.",
        );
    };
    let name = display_name(Some(path));
    let detail = match (is_drawing_file(path), situation.into_sketch) {
        (true, true) => "Its curves are added to the sketch being edited.",
        (true, false) => "It becomes a new sketch.",
        (false, _) => "It is added as a body.",
    };
    Verdict::info(format!("Drop to import {name}"), detail)
}

pub fn show(ctx: &Context, area: Rect, hovered: &[HoveredFile], situation: Situation) {
    if hovered.is_empty() {
        return;
    }

    let paths: Vec<PathBuf> = hovered
        .iter()
        .filter_map(|file| file.path.clone())
        .collect();
    let paths = if paths.len() == hovered.len() {
        paths
    } else {
        Vec::new()
    };
    let verdict = verdict(&paths, situation);
    let tokens = appearance::tokens_of(ctx);

    let color = verdict.tone.color(&tokens);

    ctx.layer_painter(LayerId::new(
        Order::Foreground,
        Id::unique("drop-target-frame"),
    ))
    .rect_stroke(
        area.shrink(FRAME_INSET),
        CornerRadius::same(CARD_RADIUS),
        Stroke::new(FRAME_WIDTH, color),
        StrokeKind::Inside,
    );
    Area::new(Id::unique("drop-target"))
        .order(Order::Foreground)
        .interactable(false)
        .pivot(Align2::CENTER_CENTER)
        .fixed_pos(area.center())
        .show(ctx, |ui| {
            widgets::dialog_frame(ctx).show(ui, |ui| {
                ui.set_width(widgets::fitting_width(ctx, CARD_WIDTH));
                ui.horizontal(|ui| {
                    widgets::icon_label(ui, verdict.glyph(), color);
                    ui.add(Label::new(widgets::section_title(&verdict.title)).wrap());
                });
                ui.add_space(SPACE_M);
                ui.add(Label::new(RichText::new(&verdict.detail).color(tokens.text_muted)).wrap());
            });
        });
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    #[test]
    fn a_hovered_file_is_judged_by_its_extension_without_reading_it() {
        let dir = TempDir::new().unwrap();
        let disguised = dir.path().join("part.txt");

        std::fs::write(&disguised, "ISO-10303-21;\nHEADER;\n").unwrap();

        let situation = Situation {
            blocked: false,
            importing: false,
            into_sketch: false,
        };

        let judged = verdict(&[disguised], situation);
        let step = verdict(&[dir.path().join("PART.STP")], situation);

        assert_eq!(judged.tone, Tone::Warning);
        assert_eq!(
            judged.title,
            "part.txt may not be a drawing, a STEP file or a mesh"
        );
        assert_eq!(step.title, "Drop to import PART.STP");
    }
}
