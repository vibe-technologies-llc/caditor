use std::{ops::RangeInclusive, path::Path};

use caditor_document::Rgb;
use caditor_expression::{Dimension, EvalError, Expression, ParseError, format_decimals};
use egui::{Color32, Id, Label, Slider, SliderClamping, Ui};

use crate::{
    appearance::{SPACE_M, SPACE_S},
    backdrop::Status,
    body_appearance::color32,
    colour_selector,
    commands::Command,
    display_style::DisplayStyle,
    field,
    guide::Page,
    icons,
    layout::RightPanel,
    lighting::{self, LightFrame, Lighting},
    model::display_name,
    preferences::{self, PreferenceChange, PreferencesCommand},
    scene_palette,
    widgets::{self, PanelTitle, Tone},
};

pub const TITLE: &str = "Lighting";
pub const CLOSE: &str = "Close the lighting";
pub const ABOUT: &str = "The Rendered style lights bodies by their colour, finish and material \
                         with one sun, the shadows it casts, light it bounces off nearby bodies \
                         and a blue sky around them, darker where surfaces crowd in. It never \
                         changes the model.";
pub const OTHER_STYLE: &str = "These settings show only in the Rendered style.";
pub const SHOW_RENDERED: &str = "Show the Rendered style";
pub const RESET: &str = "Reset lighting";
pub const FOLLOWS: &str = "Light follows";
pub const AZIMUTH: &str = "Turned";
pub const ELEVATION: &str = "Height";
pub const STRENGTH: &str = "Sun strength";
pub const TEMPERATURE: &str = "Colour temperature";
pub const ENVIRONMENT: &str = "Sky light";
pub const BOUNCE: &str = "Bounced light";
pub const OCCLUSION: &str = "Ambient occlusion";
pub const EXPOSURE: &str = "Exposure";
pub const SHADOWS: &str = "Cast shadows";
pub const SKY_PICTURE: &str = "Sky picture";
pub const SKY_PICTURE_ABOUT: &str = "A Radiance HDR picture (.hdr) of the surroundings, twice as \
                                     wide as it is high, drawn behind the model and used for the \
                                     sky light. Z is up and the middle of the picture lies along X.";
pub const PLAIN_SKY: &str = "The plain blue sky";
pub const CHOOSE_PICTURE: &str = "Choose picture…";
pub const USE_PLAIN_SKY: &str = "Use the plain sky";
pub const PICTURE_TURNED: &str = "Picture turned";
pub const PICTURE_BRIGHTNESS: &str = "Picture brightness";
pub const FLOOR: &str = "Visible floor";
pub const BACKDROP: &str = "Behind the model";
pub const BACKDROP_ABOUT: &str = "The colour drawn behind the model in place of the sky or the \
                                  sky picture, which still light the bodies. Sky draws them \
                                  again.";
pub const SKY_SWATCH: &str = "Backdrop: sky";
pub const CUSTOM_BACKDROP: &str = "Custom backdrop colour";
const BACKDROP_SELECTOR: &str = "lighting-backdrop-colour";
const SKY_SWATCH_FILL: Color32 = Color32::from_rgb(0x6c, 0x9a, 0xe0);
const BACKDROPS: [(&str, Rgb); 5] = [
    ("White", Rgb::new(0xff, 0xff, 0xff)),
    ("Light grey", Rgb::new(0xd9, 0xdc, 0xe1)),
    ("Mid grey", Rgb::new(0x8a, 0x90, 0x9a)),
    ("Charcoal", Rgb::new(0x2b, 0x2e, 0x34)),
    ("Black", Rgb::new(0x00, 0x00, 0x00)),
];
const FLOOR_HOVER: &str = "A neutral floor at the model's lowest point that takes the sun's \
                           shadow, fading into the backdrop";
const SHADOWS_HOVER: &str = "Bodies shade what lies behind them from the sun";
const ANGLE_FIELD_WIDTH: f32 = 72.0;
const ANGLE_FIELD: &str = "lighting-angle";
const ANGLE_HOVER: &str = "Degrees, or a value with a unit such as 0.5 rad";
const PANEL: RightPanel = RightPanel { id: "lighting" };
const HEADER: PanelTitle<'static> = PanelTitle {
    glyph: icons::LIGHTING,
    title: TITLE,
    close: CLOSE,
    help: Some(&Page::RenderedView),
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LightingTool {
    pub open: bool,
}

impl LightingTool {
    pub fn toggle(&mut self) {
        self.open = !self.open;
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SkyPicture<'a> {
    pub path: Option<&'a Path>,
    pub status: &'a Status,
}

#[derive(Debug, Default)]
pub struct Asked {
    pub command: Option<PreferencesCommand>,
    pub run: Option<Command>,
}

type Value = fn(&mut Lighting) -> &mut f64;

struct Setting {
    caption: &'static str,
    range: RangeInclusive<f64>,
    suffix: &'static str,
    decimals: usize,
    angle: bool,
    value: Value,
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
enum AngleError {
    #[error(transparent)]
    Unreadable(#[from] ParseError),
    #[error("{}", field::sentence(&.0.to_string()))]
    Unusable(#[from] EvalError),
    #[error("Use an angle from {low}° to {high}°")]
    OutOfRange { low: String, high: String },
}

pub fn angle_field_id(place: BackdropPlace, caption: &str) -> Id {
    Id::unique((ANGLE_FIELD, place, caption))
}

fn angle_in(range: &RangeInclusive<f64>, text: &str) -> Result<f64, AngleError> {
    let degrees = Expression::parse(text, &|_| None)?
        .evaluate_as(Dimension::ANGLE, &|_| Err(EvalError::ParameterMissing))?;
    if range.contains(&degrees) {
        Ok(degrees)
    } else {
        Err(AngleError::OutOfRange {
            low: format_decimals(*range.start(), 0),
            high: format_decimals(*range.end(), 0),
        })
    }
}

fn track(
    ui: &mut Ui,
    setting: &Setting,
    lighting: Lighting,
    command: &mut Option<PreferencesCommand>,
) {
    let mut changed = lighting;

    let plain = Slider::new((setting.value)(&mut changed), setting.range.clone())
        .suffix(setting.suffix)
        .fixed_decimals(setting.decimals);
    let response = if setting.angle {
        let reserved = ANGLE_FIELD_WIDTH + ui.spacing().item_spacing.x;
        let beside = plain.show_value(false).clamping(SliderClamping::Never);
        widgets::slider_beside(ui, beside, reserved)
    } else {
        widgets::slider(ui, plain)
    };

    widgets::tie_to_caption(ui, &response);

    let settled = response.drag_stopped() || !response.dragged();
    if settled && (response.changed() || response.drag_stopped()) {
        preferences::change(command, PreferenceChange::Lighting(changed));
    } else if response.changed() {
        *command = Some(PreferencesCommand::Preview(PreferenceChange::Lighting(
            changed,
        )));
    }
}

fn angle_text(setting: &Setting, mut lighting: Lighting) -> String {
    format!("{}°", format_decimals(*(setting.value)(&mut lighting), 1))
}

fn slider(
    ui: &mut Ui,
    place: BackdropPlace,
    setting: &Setting,
    lighting: Lighting,
    command: &mut Option<PreferencesCommand>,
) {
    let mut refusal = None;

    widgets::property(ui, setting.caption, |ui| {
        if !setting.angle {
            track(ui, setting, lighting, command);
            return;
        }

        ui.horizontal(|ui| {
            track(ui, setting, lighting, command);

            let typed = field::commit_field(
                ui,
                angle_field_id(place, setting.caption),
                &angle_text(setting, lighting),
                ANGLE_FIELD_WIDTH,
                false,
                |text| angle_in(&setting.range, text),
            );

            typed.response.on_hover_text(ANGLE_HOVER);

            if let Some(degrees) = typed.committed {
                let mut changed = lighting;

                *(setting.value)(&mut changed) = degrees;
                preferences::change(command, PreferenceChange::Lighting(changed));
            }

            refusal = typed.error;
        });
    });

    if let Some(error) = refusal {
        widgets::error_row(ui, &error);
    }
}

pub fn rows(
    ui: &mut Ui,
    place: BackdropPlace,
    lighting: Lighting,
    command: &mut Option<PreferencesCommand>,
) {
    widgets::property(ui, FOLLOWS, |ui| {
        if let Some(frame) = preferences::pick::<LightFrame>(ui, lighting.frame) {
            preferences::change(
                command,
                PreferenceChange::Lighting(Lighting { frame, ..lighting }),
            );
        }
    });

    let settings: [Setting; 8] = [
        Setting {
            caption: AZIMUTH,
            range: lighting::AZIMUTH,
            suffix: "°",
            decimals: 0,
            angle: true,
            value: |lighting| &mut lighting.azimuth,
        },
        Setting {
            caption: ELEVATION,
            range: lighting::ELEVATION,
            suffix: "°",
            decimals: 0,
            angle: true,
            value: |lighting| &mut lighting.elevation,
        },
        Setting {
            caption: STRENGTH,
            range: lighting::STRENGTH,
            suffix: "",
            decimals: 1,
            angle: false,
            value: |lighting| &mut lighting.strength,
        },
        Setting {
            caption: TEMPERATURE,
            range: lighting::TEMPERATURE,
            suffix: " K",
            decimals: 0,
            angle: false,
            value: |lighting| &mut lighting.temperature,
        },
        Setting {
            caption: ENVIRONMENT,
            range: lighting::ENVIRONMENT,
            suffix: "",
            decimals: 2,
            angle: false,
            value: |lighting| &mut lighting.environment,
        },
        Setting {
            caption: BOUNCE,
            range: lighting::BOUNCE,
            suffix: "",
            decimals: 2,
            angle: false,
            value: |lighting| &mut lighting.bounce,
        },
        Setting {
            caption: OCCLUSION,
            range: lighting::OCCLUSION,
            suffix: "",
            decimals: 2,
            angle: false,
            value: |lighting| &mut lighting.occlusion,
        },
        Setting {
            caption: EXPOSURE,
            range: lighting::EXPOSURE,
            suffix: " EV",
            decimals: 1,
            angle: false,
            value: |lighting| &mut lighting.exposure,
        },
    ];

    for setting in &settings {
        slider(ui, place, setting, lighting, command);

        if setting.caption == TEMPERATURE {
            let [red, green, blue] = lighting.swatch();

            widgets::property(ui, "", |ui| {
                widgets::swatch(
                    ui,
                    Color32::from_rgb(red, green, blue),
                    &format!("Light colour at {:.0} K", lighting.temperature),
                    false,
                );
            });
        }
    }

    widgets::property(ui, "", |ui| {
        let mut shadows = lighting.shadows;

        if widgets::checkbox(ui, &mut shadows, SHADOWS)
            .on_hover_text(SHADOWS_HOVER)
            .changed()
        {
            preferences::change(
                command,
                PreferenceChange::Lighting(Lighting {
                    shadows,
                    ..lighting
                }),
            );
        }
    });
    widgets::property(ui, "", |ui| {
        let mut floor = lighting.floor;

        if widgets::checkbox(ui, &mut floor, FLOOR)
            .on_hover_text(FLOOR_HOVER)
            .changed()
        {
            preferences::change(
                command,
                PreferenceChange::Lighting(Lighting { floor, ..lighting }),
            );
        }
    });
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub enum BackdropPlace {
    LightingPanel,
    Preferences,
}

pub fn backdrop_selector(place: BackdropPlace) -> Id {
    Id::unique((BACKDROP_SELECTOR, place))
}

pub fn backdrop_swatch_name(name: &str) -> String {
    format!("Backdrop: {name}")
}

pub fn backdrop_colour(
    ui: &mut Ui,
    place: BackdropPlace,
    lighting: Lighting,
    body: Rgb,
    command: &mut Option<PreferencesCommand>,
) {
    let body = color32(body);
    let current = lighting.backdrop_colour;
    let selector = backdrop_selector(place);
    let refusal = selector.with("refused");
    let selecting = colour_selector::is_open(ui, selector);

    ui.label(widgets::section_title(BACKDROP));
    ui.label(widgets::muted(BACKDROP_ABOUT, ui));
    ui.add_space(SPACE_S);

    let mut chosen = None;

    let toggled = ui
        .horizontal_wrapped(|ui| {
            if widgets::swatch(ui, SKY_SWATCH_FILL, SKY_SWATCH, current.is_none()).clicked()
                && current.is_some()
            {
                chosen = Some(None);
            }

            for (name, colour) in BACKDROPS {
                let seen = scene_palette::seen_backdrop(color32(colour), body);
                let picked = current == Some(colour);

                let response = ui
                    .add_enabled_ui(seen.is_ok(), |ui| {
                        widgets::swatch(ui, color32(colour), &backdrop_swatch_name(name), picked)
                    })
                    .inner;
                let response = match &seen {
                    Ok(_) => response,
                    Err(unseen) => response.on_disabled_hover_text(unseen.sentence()),
                };

                if response.clicked() && !picked {
                    chosen = Some(Some(colour));
                }
            }

            if let Some(colour) =
                current.filter(|colour| BACKDROPS.iter().all(|(_, known)| known != colour))
            {
                let name = backdrop_swatch_name(&colour_selector::describe(colour));

                widgets::swatch(ui, color32(colour), &name, true);
            }
            widgets::icon_swatch(ui, icons::ADD, CUSTOM_BACKDROP, selecting).clicked()
        })
        .inner;
    let shown = current.unwrap_or(Rgb::new(0xd9, 0xdc, 0xe1));

    if toggled {
        colour_selector::toggle(ui, selector, shown);
    }

    if let Some(colour) = colour_selector::show(ui, selector, shown) {
        match scene_palette::seen_backdrop(color32(colour), body) {
            Ok(_) => {
                ui.data_mut(|data| data.remove::<String>(refusal));
                chosen = Some(Some(colour));
            }

            Err(unseen) => {
                ui.data_mut(|data| data.insert_temp(refusal, unseen.sentence()));
            }
        }
    }

    if !colour_selector::is_open(ui, selector) {
        ui.data_mut(|data| data.remove::<String>(refusal));
    }

    if let Some(backdrop_colour) = chosen {
        preferences::change(
            command,
            PreferenceChange::Lighting(Lighting {
                backdrop_colour,
                ..lighting
            }),
        );
    }
    if let Some(words) = ui.data(|data| data.get_temp::<String>(refusal)) {
        widgets::callout(ui, Tone::Error, |ui| {
            ui.add(Label::new(words).wrap());
        });
    } else if let Some(unseen) =
        current.and_then(|colour| scene_palette::seen_backdrop(color32(colour), body).err())
    {
        widgets::callout(ui, Tone::Warning, |ui| {
            ui.add(Label::new(unseen.warning()).wrap());
        });
    }
}

fn sky_picture(ui: &mut Ui, lighting: Lighting, sky: SkyPicture<'_>, asked: &mut Asked) {
    ui.label(widgets::section_title(SKY_PICTURE));
    ui.label(widgets::muted(SKY_PICTURE_ABOUT, ui));
    ui.add_space(SPACE_S);
    widgets::properties(ui, "sky-picture-properties", |ui| {
        widgets::property(ui, SKY_PICTURE, |ui| {
            let name = sky
                .path
                .map_or_else(|| PLAIN_SKY.to_owned(), |path| display_name(Some(path)));

            ui.label(name);
        });

        if matches!(sky.status, Status::Ready(..)) {
            for setting in [
                Setting {
                    caption: PICTURE_TURNED,
                    range: lighting::BACKDROP_TURN,
                    suffix: "°",
                    decimals: 0,
                    angle: true,
                    value: |lighting| &mut lighting.backdrop_turn,
                },
                Setting {
                    caption: PICTURE_BRIGHTNESS,
                    range: lighting::BACKDROP_EXPOSURE,
                    suffix: " EV",
                    decimals: 1,
                    angle: false,
                    value: |lighting| &mut lighting.backdrop_exposure,
                },
            ] {
                slider(
                    ui,
                    BackdropPlace::LightingPanel,
                    &setting,
                    lighting,
                    &mut asked.command,
                );
            }
        }
    });

    match sky.status {
        Status::Loading(path) => {
            ui.label(widgets::muted(
                format!("Reading “{}”…", display_name(Some(path))),
                ui,
            ));
        }

        Status::Failed(path, failure) => {
            widgets::callout(ui, Tone::Error, |ui| {
                ui.label(format!(
                    "Could not use “{}” as the sky: {failure}. The plain sky is drawn instead.",
                    display_name(Some(path)),
                ));
            });
        }

        Status::Plain | Status::Ready(..) => {}
    }

    ui.add_space(SPACE_S);
    ui.horizontal_wrapped(|ui| {
        let choose = widgets::small_button(ui, icons::SKY_PICTURE, CHOOSE_PICTURE);

        if ui.add(choose).clicked() {
            asked.run = Some(Command::ChooseBackdrop);
        }

        if sky.path.is_some() {
            let plain = widgets::small_button(ui, icons::RESET_SECTION, USE_PLAIN_SKY);

            if ui.add(plain).clicked() {
                asked.run = Some(Command::ClearBackdrop);
            }
        }
    });
}

pub fn show(
    ui: &mut Ui,
    (lighting, sky, body): (Lighting, SkyPicture<'_>, Rgb),
    style: DisplayStyle,
    room: f32,
    tool: &mut LightingTool,
) -> Asked {
    let mut asked = Asked::default();

    let panel = widgets::side_panel(
        ui,
        room,
        PANEL,
        &HEADER,
        |_| {},
        |ui| {
            ui.label(widgets::muted(ABOUT, ui));
            ui.add_space(SPACE_S);

            if !style.is_rendered() {
                widgets::callout(ui, Tone::Info, |ui| {
                    ui.label(OTHER_STYLE);

                    let button = widgets::small_button(ui, icons::LIGHTING, SHOW_RENDERED);

                    if ui.add(button).clicked() {
                        asked.run = Some(Command::Style(DisplayStyle::Rendered));
                    }
                });
                ui.add_space(SPACE_S);
            }

            widgets::properties(ui, "lighting-properties", |ui| {
                rows(
                    ui,
                    BackdropPlace::LightingPanel,
                    lighting,
                    &mut asked.command,
                );
            });
            ui.add_space(SPACE_M);
            sky_picture(ui, lighting, sky, &mut asked);
            ui.add_space(SPACE_M);
            backdrop_colour(
                ui,
                BackdropPlace::LightingPanel,
                lighting,
                body,
                &mut asked.command,
            );
            ui.add_space(SPACE_M);

            let reset = widgets::small_button(ui, icons::RESET_SECTION, RESET);

            if ui.add(reset).clicked() {
                asked.run = Some(Command::ResetLighting);
            }
        },
    );

    if panel.closed {
        tool.toggle();
    }
    asked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_panel_and_preferences_each_have_a_backdrop_selector_of_their_own() {
        let panel = backdrop_selector(BackdropPlace::LightingPanel);
        let preferences = backdrop_selector(BackdropPlace::Preferences);

        assert_ne!(panel, preferences);
        assert_eq!(panel, backdrop_selector(BackdropPlace::LightingPanel));
        assert_ne!(
            colour_selector::hex_id(panel),
            colour_selector::hex_id(preferences)
        );
    }
}
