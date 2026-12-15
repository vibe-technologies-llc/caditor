use caditor_kernel::Along;
use egui::{Label, Response, Slider, TextWrapMode, Ui};

use crate::{
    appearance::{SPACE_M, SPACE_S},
    comb,
    commands::{Command, CommandFrame},
    guide::Page,
    icons,
    isocurves::{self, Directions, FaceLines, IsocurveTool, Isocurves},
    layout::RightPanel,
    selection::Pickable,
    units::Units,
    widgets::{self, PanelTitle, Tone},
};

pub const TITLE: &str = "Isocurves";
pub const CLOSE: &str = "Close the isocurves";
pub const ABOUT: &str = "The u and v parameter lines of each chosen face are drawn on it, each \
                         with a curvature comb: teeth square to the line grow with how tightly \
                         the face bends along it, so the flow of a spline face shows as even \
                         lines and smooth combs, and a ripple as a wave in the line through the \
                         tips. It never changes the model.";
pub const NOTHING_CHOSEN: &str = "Select faces of bodies to draw their parameter lines. The lines \
                                  follow the selection and stay when you select something \
                                  else.";
pub const WORKING: &str = "Working out the lines…";
pub const STOPPED: &str = "Stopped. Draw again, or change a setting or the selected faces.";
pub const DRAW_AGAIN: &str = "Draw again";
pub const DRAW_AGAIN_HOVER: &str = "Draw the lines on these faces with these settings";
pub const CLEAR: &str = "Clear the lines";
pub const CLEAR_HOVER: &str = "Stop drawing lines on these faces; select others to draw theirs";
const NOT_WORKING: &str = "No isocurves are being worked out";
const STOP_HOVER: &str = "Stop working out the lines and draw none";
pub const FAILED: &str = "The lines of the chosen faces could not be worked out. Select them \
                          again or other faces.";
pub const LINES: &str = "Lines each way";
pub const DIRECTIONS: &str = "Lines along";
pub const TEETH: &str = "Teeth per line";
pub const SCALE: &str = "Scale";
const PANEL: RightPanel = RightPanel { id: "isocurves" };
const HEADER: PanelTitle<'static> = PanelTitle {
    glyph: icons::ISOCURVES,
    title: TITLE,
    close: CLOSE,
    help: Some(&Page::Isocurves),
};
const MAX_LISTED: usize = 12;
const APPROXIMATELY: &str = "≈ ";

fn direction_meaning(directions: Directions) -> &'static str {
    match directions {
        Directions::Both => "Draw the lines of both parameters",
        Directions::U => "Draw only the lines along which the first parameter, u, runs",
        Directions::V => "Draw only the lines along which the second parameter, v, runs",
    }
}

fn wrapped(ui: &mut Ui, text: impl Into<String>) -> Response {
    ui.add(
        Label::new(text.into())
            .wrap_mode(TextWrapMode::Wrap)
            .selectable(true),
    )
}

fn settings(ui: &mut Ui, tool: &mut IsocurveTool) {
    widgets::properties(ui, "isocurve-properties", |ui| {
        widgets::caption(ui, DIRECTIONS);

        let choices: Vec<(&str, &str)> = Directions::ALL
            .iter()
            .map(|directions| (directions.title(), direction_meaning(*directions)))
            .collect();
        let chosen = Directions::ALL
            .iter()
            .position(|directions| *directions == tool.directions)
            .unwrap_or(0);

        if let Some(index) = widgets::segmented(ui, &choices, chosen)
            && let Some(directions) = Directions::ALL.get(index)
        {
            tool.directions = *directions;
        }

        ui.end_row();

        widgets::caption(ui, LINES);

        let lines = widgets::slider(
            ui,
            Slider::new(&mut tool.lines, isocurves::MIN_LINES..=isocurves::MAX_LINES),
        );

        widgets::tie_to_caption(ui, &lines);
        ui.end_row();

        widgets::caption(ui, TEETH);

        let teeth = widgets::slider(
            ui,
            Slider::new(&mut tool.teeth, comb::MIN_TEETH..=comb::MAX_TEETH),
        );

        widgets::tie_to_caption(ui, &teeth);
        ui.end_row();

        widgets::caption(ui, SCALE);

        let scale = widgets::slider(
            ui,
            Slider::new(&mut tool.scale, comb::MIN_SCALE..=comb::MAX_SCALE).logarithmic(true),
        );

        widgets::tie_to_caption(ui, &scale);
        ui.end_row();
    });
}

pub fn bend_text(units: Units, face: &FaceLines, along: Along) -> Option<String> {
    let lines = isocurves::along_title(along);
    Some(match face.smallest_radius(along)? {
        Some(radius) => format!(
            "{lines} bend to a smallest radius of {APPROXIMATELY}{}",
            units.measured_length(radius)
        ),
        None => format!("{lines} straight"),
    })
}

fn faces(ui: &mut Ui, units: Units, isocurves: &Isocurves, hovered: &mut Option<Pickable>) {
    widgets::card(ui, |ui| {
        for face in isocurves.faces.iter().take(MAX_LISTED) {
            let bends: Vec<String> = [Along::U, Along::V]
                .into_iter()
                .filter_map(|along| bend_text(units, face, along))
                .collect();
            let text = if bends.is_empty() {
                format!("{}: no line crosses it", face.name)
            } else {
                format!("{}: {}", face.name, bends.join(", "))
            };

            if wrapped(ui, text).hovered() {
                *hovered = Some(face.pickable);
            }
        }

        if isocurves.faces.len() > MAX_LISTED {
            ui.label(widgets::muted(
                format!("and {} more", isocurves.faces.len() - MAX_LISTED),
                ui,
            ));
        }
    });
}

fn findings(
    ui: &mut Ui,
    units: Units,
    tool: &mut IsocurveTool,
    shown: Option<&Isocurves>,
    commands: &mut CommandFrame<'_>,
    hovered: &mut Option<Pickable>,
) {
    let working = tool.is_working().then_some(()).ok_or(NOT_WORKING);
    let mut stop = commands.invoke(Command::CancelIsocurves, &working);

    if tool.is_working() {
        stop |= widgets::progress(WORKING)
            .wrapping()
            .cancel(STOP_HOVER)
            .show(ui);
        ui.add_space(SPACE_S);
    }

    if stop {
        tool.stop();
    }

    if tool.is_stopped() {
        let mut again = false;

        widgets::callout(ui, Tone::Info, |ui| {
            ui.label(STOPPED);
            again = ui
                .add(widgets::button(DRAW_AGAIN))
                .on_hover_text(DRAW_AGAIN_HOVER)
                .clicked();
        });

        if again {
            tool.resume();
        }

        ui.add_space(SPACE_S);
    }

    let Some(shown) = shown else {
        return;
    };

    if shown.failed {
        widgets::callout(ui, Tone::Warning, |ui| ui.label(FAILED));
        ui.add_space(SPACE_S);
    }

    if shown.gone > 0 {
        widgets::callout(ui, Tone::Warning, |ui| ui.label(gone_text(shown.gone)));
        ui.add_space(SPACE_S);
    }

    if tool.left_out() > 0 {
        widgets::callout(ui, Tone::Info, |ui| {
            ui.label(left_out_text(tool.left_out()))
        });
        ui.add_space(SPACE_S);
    }

    if !shown.faces.is_empty() {
        faces(ui, units, shown, hovered);
    }
}

pub fn show(
    ui: &mut Ui,
    units: Units,
    tool: &mut IsocurveTool,
    shown: Option<&Isocurves>,
    room: f32,
    commands: &mut CommandFrame<'_>,
) -> Option<Pickable> {
    let mut hovered = None;

    let panel = widgets::side_panel(
        ui,
        room,
        PANEL,
        &HEADER,
        |_| {},
        |ui| {
            ui.label(widgets::muted(ABOUT, ui));
            ui.add_space(SPACE_S);
            settings(ui, tool);
            ui.add_space(SPACE_M);

            if tool.faces().is_empty() {
                widgets::callout(ui, Tone::Info, |ui| ui.label(NOTHING_CHOSEN));
                return;
            }

            findings(ui, units, tool, shown, commands, &mut hovered);
            ui.add_space(SPACE_M);

            let clear = widgets::small_button(ui, icons::DELETE, CLEAR);

            if ui.add(clear).on_hover_text(CLEAR_HOVER).clicked() {
                tool.clear();
            }
        },
    );

    if panel.closed {
        tool.toggle();
    }
    hovered
}

pub fn gone_text(gone: usize) -> String {
    if gone == 1 {
        "A chosen face is gone. Select others to draw their lines.".to_owned()
    } else {
        format!("{gone} chosen faces are gone. Select others to draw their lines.")
    }
}

pub fn left_out_text(left_out: usize) -> String {
    format!(
        "Only the first {} selected faces are drawn; {left_out} more were left out.",
        isocurves::MOST_FACES
    )
}
