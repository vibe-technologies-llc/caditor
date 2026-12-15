use caditor_document::{
    BodyAppearance, DensityError, Document, Edit, FaceColour, FeatureId, Finish,
    MAX_BODY_NAME_CHARS, MAX_MATERIAL_NAME_CHARS, Rgb, Transaction, density_of, material_name,
};
use caditor_expression::{Dimension, Expression};
use caditor_kernel::FaceReference;
use caditor_render::SurfaceFinish;
use egui::{Color32, Id, Ui, Widget};

use crate::{
    appearance::SPACE_S,
    bodies, colour_selector,
    feature_fields::{self, Choice},
    field::{self, CheckError, Expected, ExpressionError},
    icons,
    model::{Action, Model},
    preferences::{PreferenceChange, PreferencesCommand},
    selection::{Pickable, Selection},
    widgets::{self, FIELD_WIDTH},
};

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum AppearanceError {
    #[error("The body no longer exists")]
    BodyGone,
    #[error(transparent)]
    Rejected(#[from] CheckError),
    #[error("Enter a name of at most {limit} characters; this one has {length}")]
    NameTooLong { limit: usize, length: usize },
    #[error("{}", colour_selector::HEX_HINT)]
    NotAColour,
    #[error(transparent)]
    Unreadable(#[from] ExpressionError),
    #[error("{}", field::sentence(&.0.to_string()))]
    Density(DensityError),
}

pub const DEFAULT_COLOUR: Rgb = caditor_document::DEFAULT_BODY_COLOUR;
pub const DEFAULT_COLOUR_NAME: &str = "Default colour";
const BODY_KEY: &str = "canvas-default-body";
pub const BODY_COLOUR_NAME: &str = "The body's colour";
pub const CUSTOM_COLOUR_NAME: &str = "Custom colour";
pub const CLEAR_FACE_COLOURS: &str = "Clear face colours";
pub const DENSITY_UNIT: &str = "g/cm³";
pub const NO_MATERIAL: &str = "None";
pub const COLOUR_CAPTION: &str = "Colour";
pub const MATERIAL_CAPTION: &str = "Material";
pub const MATERIAL_NAME_CAPTION: &str = "Name";
pub const DENSITY_CAPTION: &str = "Density";
pub const BODY_NAME_CAPTION: &str = "Body name";
pub const OPACITY_CAPTION: &str = "Opacity";
pub const FINISH_CAPTION: &str = "Finish";
pub const NO_FINISH: &str = "Plain";
pub const FINISHES: [(Option<Finish>, &str); 9] = [
    (
        None,
        "Shade the body plainly, as every body without a finish",
    ),
    (Some(Finish::Matte), "A flat plastic or paint with no shine"),
    (
        Some(Finish::Satin),
        "A soft sheen, as most moulded and printed plastic has",
    ),
    (
        Some(Finish::Glossy),
        "A smooth, shiny plastic, paint or glass with sharp highlights",
    ),
    (Some(Finish::Rubber), "A soft, dull rubber or silicone"),
    (
        Some(Finish::PowderCoat),
        "A tough coat over metal with a faint sheen",
    ),
    (Some(Finish::Anodized), "Coloured, half metallic aluminium"),
    (
        Some(Finish::BrushedMetal),
        "Bare metal that reflects its surroundings softly",
    ),
    (Some(Finish::PolishedMetal), "Mirror-like metal or chrome"),
];
pub const OPACITIES: [(Option<u8>, &str, &str); 4] = [
    (None, "Solid", "Draw the body solid"),
    (
        Some(75),
        "75%",
        "Let a little of what is behind the body show through; its faces are not picked",
    ),
    (
        Some(50),
        "50%",
        "Draw the body half see-through; its faces are not picked",
    ),
    (
        Some(25),
        "25%",
        "Draw the body faint, mostly see-through; its faces are not picked",
    ),
];
const DENSITY_NOTE: &str =
    "A plain number in g/cm³; the Measure panel shows the body's mass from it.";

pub struct Swatch {
    pub name: &'static str,
    pub colour: Rgb,
}

pub const SWATCHES: [Swatch; 11] = [
    Swatch {
        name: "Steel blue",
        colour: Rgb::new(70, 130, 180),
    },
    Swatch {
        name: "Blue",
        colour: Rgb::new(52, 101, 196),
    },
    Swatch {
        name: "Teal",
        colour: Rgb::new(38, 150, 150),
    },
    Swatch {
        name: "Green",
        colour: Rgb::new(76, 160, 90),
    },
    Swatch {
        name: "Yellow",
        colour: Rgb::new(228, 192, 52),
    },
    Swatch {
        name: "Orange",
        colour: Rgb::new(230, 126, 34),
    },
    Swatch {
        name: "Red",
        colour: Rgb::new(200, 64, 52),
    },
    Swatch {
        name: "Purple",
        colour: Rgb::new(130, 90, 180),
    },
    Swatch {
        name: "Brown",
        colour: Rgb::new(150, 100, 60),
    },
    Swatch {
        name: "Charcoal",
        colour: Rgb::new(60, 62, 68),
    },
    Swatch {
        name: "White",
        colour: Rgb::new(236, 236, 236),
    },
];

pub struct Material {
    pub name: &'static str,
    pub density: f64,
    pub colour: Option<Rgb>,
    pub finish: Finish,
}

pub const MATERIALS: [Material; 12] = [
    Material {
        name: "Aluminium",
        density: 2.70,
        colour: Some(Rgb::new(190, 196, 204)),
        finish: Finish::BrushedMetal,
    },
    Material {
        name: "Steel",
        density: 7.85,
        colour: Some(Rgb::new(138, 144, 153)),
        finish: Finish::BrushedMetal,
    },
    Material {
        name: "Stainless steel",
        density: 8.00,
        colour: Some(Rgb::new(170, 175, 181)),
        finish: Finish::PolishedMetal,
    },
    Material {
        name: "Brass",
        density: 8.50,
        colour: Some(Rgb::new(201, 164, 64)),
        finish: Finish::PolishedMetal,
    },
    Material {
        name: "Copper",
        density: 8.96,
        colour: Some(Rgb::new(184, 115, 51)),
        finish: Finish::PolishedMetal,
    },
    Material {
        name: "Titanium",
        density: 4.51,
        colour: Some(Rgb::new(135, 134, 129)),
        finish: Finish::BrushedMetal,
    },
    Material {
        name: "ABS",
        density: 1.04,
        colour: None,
        finish: Finish::Satin,
    },
    Material {
        name: "PLA",
        density: 1.24,
        colour: None,
        finish: Finish::Satin,
    },
    Material {
        name: "PETG",
        density: 1.27,
        colour: None,
        finish: Finish::Glossy,
    },
    Material {
        name: "Nylon (PA12)",
        density: 1.01,
        colour: None,
        finish: Finish::Matte,
    },
    Material {
        name: "Polycarbonate",
        density: 1.20,
        colour: None,
        finish: Finish::Glossy,
    },
    Material {
        name: "Oak",
        density: 0.75,
        colour: Some(Rgb::new(160, 120, 74)),
        finish: Finish::Satin,
    },
];

pub fn surface(finish: Finish) -> SurfaceFinish {
    let (metalness, roughness) = match finish {
        Finish::Matte => (0.0, 0.75),
        Finish::Satin => (0.0, 0.45),
        Finish::Glossy => (0.0, 0.15),
        Finish::Rubber => (0.0, 0.95),
        Finish::PowderCoat => (0.0, 0.6),
        Finish::Anodized => (0.6, 0.35),
        Finish::BrushedMetal => (1.0, 0.4),
        Finish::PolishedMetal => (1.0, 0.12),
    };
    SurfaceFinish {
        metalness,
        roughness,
    }
}

pub const RENDERED_DEFAULT: Finish = Finish::Satin;

pub fn material_named(name: &str) -> Option<&'static Material> {
    let name = name.trim();
    MATERIALS
        .iter()
        .find(|material| material.name.eq_ignore_ascii_case(name))
}

pub fn rendered_finish(appearance: &BodyAppearance) -> Finish {
    appearance
        .finish
        .or_else(|| {
            appearance
                .material
                .as_deref()
                .and_then(material_named)
                .map(|material| material.finish)
        })
        .unwrap_or(RENDERED_DEFAULT)
}

pub fn finish_name(finish: Option<Finish>) -> &'static str {
    finish.map_or(NO_FINISH, Finish::name)
}

pub fn with_finish(appearance: &BodyAppearance, finish: Option<Finish>) -> BodyAppearance {
    BodyAppearance {
        finish,
        ..appearance.clone()
    }
}

pub fn set_body(ctx: &egui::Context, body: Rgb) {
    ctx.data_mut(|data| data.insert_temp(Id::unique(BODY_KEY), body));
}

pub fn body_colour(ctx: &egui::Context) -> Rgb {
    ctx.data(|data| data.get_temp(Id::unique(BODY_KEY)))
        .unwrap_or(DEFAULT_COLOUR)
}

pub fn color32(colour: Rgb) -> Color32 {
    Color32::from_rgb(colour.red, colour.green, colour.blue)
}

pub fn change(
    document: &Document,
    body: FeatureId,
    appearance: BodyAppearance,
    what: &str,
) -> Result<Transaction, AppearanceError> {
    let name = document.body_name(body).ok_or(AppearanceError::BodyGone)?;
    let label = format!("Change the {what} of {name}");
    field::checked(
        document,
        Transaction::single(
            label,
            Edit::SetBodyAppearance {
                id: body,
                appearance,
            },
        ),
    )
}

pub fn with_colour(appearance: &BodyAppearance, colour: Option<Rgb>) -> BodyAppearance {
    BodyAppearance {
        colour,
        ..appearance.clone()
    }
}

pub fn with_face_colours(
    appearance: &BodyAppearance,
    faces: &[FaceReference],
    colour: Option<Rgb>,
) -> BodyAppearance {
    let selected =
        |coloured: &FaceColour| faces.iter().any(|face| face.name() == coloured.face.name());
    let mut faces_coloured: Vec<FaceColour> = appearance
        .faces
        .iter()
        .filter_map(|coloured| match selected(coloured) {
            true => released(appearance, coloured),
            false => Some(coloured.clone()),
        })
        .collect();

    if let Some(colour) = colour {
        let earlier = |face: &FaceReference| {
            appearance
                .faces
                .iter()
                .rev()
                .find(|coloured| coloured.face.name() == face.name())
        };

        faces_coloured.retain(|coloured| !selected(coloured));
        faces_coloured.extend(faces.iter().map(|face| FaceColour {
            face: face.clone(),
            colour,
            opacity: earlier(face).and_then(|coloured| coloured.opacity),
            finish: earlier(face).and_then(|coloured| coloured.finish),
        }));
    }
    BodyAppearance {
        faces: faces_coloured,
        ..appearance.clone()
    }
}

pub fn without_face_colours(appearance: &BodyAppearance) -> BodyAppearance {
    BodyAppearance {
        faces: appearance
            .faces
            .iter()
            .filter_map(|coloured| released(appearance, coloured))
            .collect(),
        ..appearance.clone()
    }
}

fn released(appearance: &BodyAppearance, coloured: &FaceColour) -> Option<FaceColour> {
    (coloured.opacity.is_some() || coloured.finish.is_some()).then(|| FaceColour {
        colour: appearance.colour.unwrap_or(DEFAULT_COLOUR),
        ..coloured.clone()
    })
}

pub fn faces_of_other_bodies(selection: &Selection, body: FeatureId) -> usize {
    selection
        .iter()
        .filter(|pickable| matches!(pickable, Pickable::Face { body: owner, .. } if *owner != body))
        .count()
}

pub fn other_faces_note(count: usize) -> Option<String> {
    match count {
        0 => None,
        1 => Some(
            "The selected face of another body is left out; colour it from its own body".to_owned(),
        ),
        count => Some(format!(
            "The {count} selected faces of other bodies are left out; colour them from their own \
             bodies"
        )),
    }
}

pub fn selector_id(body: FeatureId, faces: bool) -> Id {
    Id::unique(("custom-colour", body, faces))
}

pub fn recent_swatch_name(colour: Rgb) -> String {
    format!("Recent colour, {}", colour_selector::describe(colour))
}

pub fn face_swatch_name(colour: &str) -> String {
    format!("{colour} for the selected faces")
}

pub fn selected_faces(model: &Model, selection: &Selection, body: FeatureId) -> Vec<FaceReference> {
    let Some(shown) = bodies::shown(model.evaluation(), body) else {
        return Vec::new();
    };
    selection
        .iter()
        .filter_map(|pickable| match pickable {
            Pickable::Face { body: owner, face } if owner == body => {
                FaceReference::capture(&shown.solid, bodies::find_face(shown, face)?)
            }

            _ => None,
        })
        .collect()
}

pub fn with_material(appearance: &BodyAppearance, material: Option<&Material>) -> BodyAppearance {
    match material {
        None => BodyAppearance {
            material: None,
            density: None,
            ..appearance.clone()
        },
        Some(material) => BodyAppearance {
            colour: appearance.colour.or(material.colour),
            material: Some(material.name.to_owned()),
            density: Some(Expression::number(material.density)),
            name: appearance.name.clone(),
            folder: appearance.folder.clone(),
            opacity: appearance.opacity,
            finish: Some(material.finish),
            faces: appearance.faces.clone(),
        },
    }
}

pub fn parse_density(model: &Model, text: &str) -> Result<Option<Expression>, AppearanceError> {
    if text.trim().is_empty() {
        return Ok(None);
    }

    let parameters = model.parameters();
    let expression = field::parse_expression(
        model.document(),
        parameters,
        text,
        Expected {
            dimension: Some(Dimension::NONE),
            non_negative: false,
        },
        model.units(),
    )?;

    density_of(&expression, parameters).map_err(AppearanceError::Density)?;
    Ok(Some(expression))
}

struct Panel<'a> {
    model: &'a Model,
    body: FeatureId,
    appearance: &'a BodyAppearance,
    actions: &'a mut Vec<Action>,
}

impl Panel<'_> {
    fn apply(&mut self, appearance: BodyAppearance, what: &str) {
        let change = change(self.model.document(), self.body, appearance, what);
        let name =
            feature_fields::feature_name(self.model.document(), self.body.maker()).unwrap_or("");

        self.actions.push(feature_fields::applied(name, change));
    }

    fn remember(&mut self, colour: Rgb) {
        self.actions
            .push(Action::Preferences(PreferencesCommand::Change(
                PreferenceChange::RecentColour(colour),
            )));
    }

    fn swatches(&mut self, ui: &mut Ui, focus: bool) -> bool {
        let current = self.appearance.colour;
        let selector = selector_id(self.body, false);
        let recent = self.model.recent_colours();
        let selecting = colour_selector::is_open(ui, selector);

        let (chosen, focused, toggled) = ui
            .horizontal_wrapped(|ui| {
                let mut chosen = None;
                let default = widgets::swatch(
                    ui,
                    color32(body_colour(ui.ctx())),
                    DEFAULT_COLOUR_NAME,
                    current.is_none(),
                );

                if focus {
                    default.request_focus();
                    default.scroll_to_me(Some(egui::Align::Center));
                }

                if default.clicked() {
                    chosen = Some(None);
                }

                for swatch in &SWATCHES {
                    let picked = current == Some(swatch.colour);

                    if widgets::swatch(ui, color32(swatch.colour), swatch.name, picked).clicked() {
                        chosen = Some(Some(swatch.colour));
                    }
                }

                for colour in recent {
                    let picked = current == Some(*colour);
                    let name = recent_swatch_name(*colour);

                    if widgets::swatch(ui, color32(*colour), &name, picked).clicked() {
                        chosen = Some(Some(*colour));
                    }
                }

                let toggled =
                    widgets::icon_swatch(ui, icons::ADD, CUSTOM_COLOUR_NAME, selecting).clicked();
                (chosen, default.has_focus(), toggled)
            })
            .inner;
        let shown = current.unwrap_or_else(|| body_colour(ui.ctx()));

        if toggled {
            colour_selector::toggle(ui, selector, shown);
        }

        if let Some(colour) = chosen.filter(|colour| *colour != current) {
            if let Some(colour) = colour {
                self.remember(colour);
            }

            self.apply(with_colour(self.appearance, colour), "colour");
        }

        if let Some(colour) = colour_selector::show(ui, selector, shown) {
            self.remember(colour);
            self.apply(with_colour(self.appearance, Some(colour)), "colour");
        }
        focused
    }

    fn face_swatches(&mut self, ui: &mut Ui, faces: &[FaceReference]) {
        if !faces.is_empty() {
            let caption = match faces.len() {
                1 => "Colour the selected face".to_owned(),
                count => format!("Colour the {count} selected faces"),
            };

            ui.label(widgets::muted(caption, ui));

            let own_colour = self.appearance.colour.unwrap_or(DEFAULT_COLOUR);
            let current: Vec<Option<Rgb>> = faces
                .iter()
                .map(|face| {
                    self.appearance
                        .faces
                        .iter()
                        .rev()
                        .find(|coloured| coloured.face.name() == face.name())
                        .map(|coloured| coloured.colour)
                        .filter(|colour| *colour != own_colour)
                })
                .collect();
            let shared = current
                .first()
                .copied()
                .filter(|first| current.iter().all(|colour| colour == first));
            let selector = selector_id(self.body, true);
            let recent = self.model.recent_colours();
            let selecting = colour_selector::is_open(ui, selector);

            let (chosen, toggled) = ui
                .horizontal_wrapped(|ui| {
                    let mut chosen = None;
                    let default = widgets::swatch(
                        ui,
                        color32(
                            self.appearance
                                .colour
                                .unwrap_or_else(|| body_colour(ui.ctx())),
                        ),
                        &face_swatch_name(BODY_COLOUR_NAME),
                        shared == Some(None),
                    );

                    if default.clicked() {
                        chosen = Some(None);
                    }

                    for swatch in &SWATCHES {
                        let picked = shared == Some(Some(swatch.colour));
                        let name = face_swatch_name(swatch.name);

                        if widgets::swatch(ui, color32(swatch.colour), &name, picked).clicked() {
                            chosen = Some(Some(swatch.colour));
                        }
                    }

                    for colour in recent {
                        let picked = shared == Some(Some(*colour));
                        let name = face_swatch_name(&recent_swatch_name(*colour));

                        if widgets::swatch(ui, color32(*colour), &name, picked).clicked() {
                            chosen = Some(Some(*colour));
                        }
                    }

                    let name = face_swatch_name(CUSTOM_COLOUR_NAME);
                    let toggled = widgets::icon_swatch(ui, icons::ADD, &name, selecting).clicked();
                    (chosen, toggled)
                })
                .inner;
            let shown = shared
                .flatten()
                .or(self.appearance.colour)
                .unwrap_or(DEFAULT_COLOUR);

            if toggled {
                colour_selector::toggle(ui, selector, shown);
            }

            if let Some(colour) = chosen {
                if let Some(colour) = colour {
                    self.remember(colour);
                }

                self.apply(
                    with_face_colours(self.appearance, faces, colour),
                    "face colours",
                );
            }

            if let Some(colour) = colour_selector::show(ui, selector, shown) {
                self.remember(colour);
                self.apply(
                    with_face_colours(self.appearance, faces, Some(colour)),
                    "face colours",
                );
            }
        }

        if without_face_colours(self.appearance) != *self.appearance
            && widgets::small_button(ui, icons::REMOVE, CLEAR_FACE_COLOURS)
                .ui(ui)
                .clicked()
        {
            self.apply(without_face_colours(self.appearance), "face colours");
        }
    }

    fn name_row(&mut self, ui: &mut Ui, unnamed: &str, focus: bool) -> bool {
        widgets::caption(ui, BODY_NAME_CAPTION);

        let stored = self.appearance.name.clone().unwrap_or_default();
        let field = field::commit_field(
            ui,
            name_field_id(self.body),
            &stored,
            FIELD_WIDTH,
            focus,
            |text| {
                let length = text.trim().chars().count();

                if length > MAX_BODY_NAME_CHARS {
                    return Err(AppearanceError::NameTooLong {
                        limit: MAX_BODY_NAME_CHARS,
                        length,
                    });
                }
                Ok(material_name(text))
            },
        );
        let landed = field.response.has_focus();

        field.response.on_hover_text(format!(
            "The body's own name, used in the Bodies list and in exports; empty, it is named \
             {unnamed}"
        ));
        ui.end_row();

        if let Some(error) = field.error {
            widgets::error_row(ui, &error);
        }

        if let Some(name) = field.committed {
            let named = BodyAppearance {
                name,
                ..self.appearance.clone()
            };

            self.apply(named, "name");
        }
        landed
    }

    fn colour_row(&mut self, ui: &mut Ui) {
        widgets::caption(ui, COLOUR_CAPTION);

        let current = self.appearance.colour;
        let working = colour_selector::working(ui, selector_id(self.body, false));

        let stored = working.or(current).map(Rgb::hex).unwrap_or_default();
        let field = field::commit_field(
            ui,
            Id::unique(("body-colour", self.body)),
            &stored,
            FIELD_WIDTH,
            false,
            |text| {
                if text.is_empty() {
                    return Ok(None);
                }
                Rgb::from_hex(text)
                    .map(Some)
                    .ok_or(AppearanceError::NotAColour)
            },
        );

        ui.end_row();

        if let Some(error) = field.error {
            widgets::error_row(ui, &error);
        }

        if let Some(colour) = field.committed {
            self.apply(with_colour(self.appearance, colour), "colour");
        }
    }

    fn opacity_row(&mut self, ui: &mut Ui) {
        widgets::caption(ui, OPACITY_CAPTION);

        let current = self.appearance.opacity;
        let shown = OPACITIES
            .iter()
            .find(|(opacity, _, _)| *opacity == current)
            .map_or_else(
                || format!("{}%", current.unwrap_or(100)),
                |(_, label, _)| (*label).to_owned(),
            );
        let model = self.model;
        let body = self.body;
        let appearance = self.appearance;

        let chosen = feature_fields::combo(ui, Id::unique(("body-opacity", body)), shown, || {
            OPACITIES
                .iter()
                .map(|(opacity, label, _)| Choice {
                    label: (*label).to_owned(),
                    selected: *opacity == current,
                    change: change(
                        model.document(),
                        body,
                        BodyAppearance {
                            opacity: *opacity,
                            ..appearance.clone()
                        },
                        "opacity",
                    )
                    .map(Action::Apply),
                })
                .collect()
        });

        ui.end_row();
        self.actions.extend(chosen);
    }

    fn finish_row(&mut self, ui: &mut Ui) {
        widgets::caption(ui, FINISH_CAPTION);

        let current = self.appearance.finish;
        let model = self.model;
        let body = self.body;
        let appearance = self.appearance;
        let shown = finish_name(current);

        let chosen = feature_fields::combo(ui, finish_id(body), shown, || {
            FINISHES
                .iter()
                .map(|(finish, _)| Choice {
                    label: finish_name(*finish).to_owned(),
                    selected: *finish == current,
                    change: change(
                        model.document(),
                        body,
                        with_finish(appearance, *finish),
                        "finish",
                    )
                    .map(Action::Apply),
                })
                .collect()
        });
        let hover = FINISHES
            .iter()
            .find(|(finish, _)| *finish == current)
            .map_or("", |(_, hover)| *hover);

        ui.end_row();
        feature_fields::description_row(ui, hover);
        self.actions.extend(chosen);
    }

    fn material_rows(&mut self, ui: &mut Ui) {
        widgets::caption(ui, MATERIAL_CAPTION);

        let current = self.appearance.material.as_deref();
        let shown = current.unwrap_or(NO_MATERIAL).to_owned();
        let model = self.model;
        let body = self.body;
        let appearance = self.appearance;

        let chosen = feature_fields::combo(ui, Id::unique(("body-material", body)), shown, || {
            std::iter::once((NO_MATERIAL, None))
                .chain(
                    MATERIALS
                        .iter()
                        .map(|material| (material.name, Some(material))),
                )
                .map(|(label, material)| {
                    let selected = match material {
                        None => current.is_none(),
                        Some(material) => Some(material.name) == current,
                    };
                    let change = change(
                        model.document(),
                        body,
                        with_material(appearance, material),
                        "material",
                    )
                    .map(Action::Apply);
                    Choice {
                        label: label.to_owned(),
                        selected,
                        change,
                    }
                })
                .collect()
        });

        ui.end_row();
        self.actions.extend(chosen);

        widgets::caption(ui, MATERIAL_NAME_CAPTION);

        let field = field::commit_field(
            ui,
            Id::unique(("body-material-name", self.body)),
            current.unwrap_or_default(),
            FIELD_WIDTH,
            false,
            |text| {
                let length = text.chars().count();

                if length > MAX_MATERIAL_NAME_CHARS {
                    return Err(AppearanceError::NameTooLong {
                        limit: MAX_MATERIAL_NAME_CHARS,
                        length,
                    });
                }
                Ok(material_name(text))
            },
        );

        ui.end_row();

        if let Some(error) = field.error {
            widgets::error_row(ui, &error);
        }

        if let Some(material) = field.committed {
            let named = BodyAppearance {
                material,
                ..self.appearance.clone()
            };

            self.apply(named, "material");
        }
    }

    fn density_row(&mut self, ui: &mut Ui) {
        widgets::caption(ui, DENSITY_CAPTION);

        let document = self.model.document();
        let stored = self
            .appearance
            .density
            .as_ref()
            .map(|density| document.expression_text(density))
            .unwrap_or_default();
        let model = self.model;

        let enter = |text: &str| parse_density(model, text);

        let field = ui
            .horizontal(|ui| {
                let field = field::value_field(
                    ui,
                    Id::unique(("body-density", self.body)),
                    &stored,
                    FIELD_WIDTH,
                    false,
                    enter,
                );

                ui.label(widgets::muted(DENSITY_UNIT, ui));

                let preview = self
                    .appearance
                    .density
                    .as_ref()
                    .filter(|_| field.error.is_none())
                    .and_then(|density| {
                        field::value_preview(model.parameters(), density, None, model.units())
                    });

                if let Some(preview) = preview {
                    ui.label(widgets::muted(preview, ui));
                }
                field
            })
            .inner;

        let problem = field.problem(ui, document, enter);

        ui.end_row();

        if let Some(error) = field.error {
            widgets::error_row(ui, &error);
        } else if let Some(problem) = problem {
            problem.row(ui);
        } else if let Some(Err(error)) = self.appearance.density_value(model.parameters()) {
            widgets::error_row(ui, &field::sentence(&error.to_string()));
        }

        if let Some(density) = field.committed {
            let weighed = BodyAppearance {
                density,
                ..self.appearance.clone()
            };

            self.apply(weighed, "density");
        }

        feature_fields::description_row(ui, DENSITY_NOTE);
    }
}

pub fn show(
    ui: &mut Ui,
    model: &Model,
    selection: &Selection,
    actions: &mut Vec<Action>,
    body: FeatureId,
    (focus, naming): (bool, bool),
) -> bool {
    let document = model.document();
    let Some(appearance) = document.body_appearance(body) else {
        return false;
    };
    let unnamed = unnamed_words(document, body);
    let mut panel = Panel {
        model,
        body,
        appearance: &appearance,
        actions,
    };

    let swatch_focused = panel.swatches(ui, focus && !naming);

    ui.add_space(SPACE_S);

    let faces = selected_faces(model, selection, body);

    if !faces.is_empty() || !appearance.faces.is_empty() {
        panel.face_swatches(ui, &faces);
        ui.add_space(SPACE_S);
    }

    if let Some(note) = other_faces_note(faces_of_other_bodies(selection, body)) {
        ui.label(widgets::muted(note, ui));
        ui.add_space(SPACE_S);
    }

    let name_focused = widgets::properties(ui, ("body-appearance", body), |ui| {
        let landed = panel.name_row(ui, &unnamed, focus && naming);

        panel.colour_row(ui);
        panel.opacity_row(ui);
        panel.finish_row(ui);
        panel.material_rows(ui);
        panel.density_row(ui);
        landed
    });
    if naming { name_focused } else { swatch_focused }
}

fn unnamed_words(document: &Document, body: FeatureId) -> String {
    let maker = document
        .body_maker(body)
        .map_or("", |feature| feature.name.as_str());
    match document.piece_curve(body) {
        Some(curve) => format!("after {maker} and the curve that drew it, {curve}"),
        None => format!("after {maker}"),
    }
}

pub fn name_field_id(body: FeatureId) -> Id {
    Id::unique(("body-name", body))
}

pub fn finish_id(body: FeatureId) -> Id {
    Id::unique(("body-finish", body))
}

#[cfg(test)]
mod tests {
    use caditor_document::{Finish, OPACITY_STEPS, Rgb};
    use caditor_render::Color;
    use egui::Color32;

    use super::{DEFAULT_COLOUR, FINISHES, MATERIALS, OPACITIES, SWATCHES, surface};
    use crate::{
        appearance::contrast_ratio,
        scene_palette::{Canvas, Contrast, STANDARD, ScenePalette, opaque},
    };

    const VISIBLE: f32 = 3.0;

    fn palettes_of(contrast: Contrast) -> Vec<(&'static ScenePalette, Canvas)> {
        Canvas::ALL
            .into_iter()
            .map(|canvas| (contrast.palette(canvas), canvas))
            .collect()
    }

    fn high_contrast_palettes() -> Vec<(&'static ScenePalette, Canvas)> {
        palettes_of(Contrast::High)
    }

    fn standard_palettes() -> Vec<(&'static ScenePalette, Canvas)> {
        palettes_of(Contrast::Standard)
    }

    fn body() -> Color32 {
        Color32::from_rgb(
            DEFAULT_COLOUR.red,
            DEFAULT_COLOUR.green,
            DEFAULT_COLOUR.blue,
        )
    }

    fn over(color: Color, below: Color32) -> Color32 {
        let mix = |above: f32, under: u8| {
            let above = above * 255.0;
            (above * color.alpha + f32::from(under) * (1.0 - color.alpha)).round() as u8
        };
        Color32::from_rgb(
            mix(color.red, below.r()),
            mix(color.green, below.g()),
            mix(color.blue, below.b()),
        )
    }

    fn opaque32(color: Color) -> Color32 {
        over(color.with_alpha(1.0), Color32::BLACK)
    }

    fn assert_visible(what: &str, color: Color, below: Color32) {
        let ratio = contrast_ratio(over(color, below), below);

        assert!(
            ratio >= VISIBLE,
            "{what} on {below:?} is {ratio:.2}:1, below {VISIBLE}:1"
        );
    }

    #[test]
    fn high_contrast_edges_and_highlighted_faces_stand_out_on_a_body() {
        let painted = std::iter::once(("Default", DEFAULT_COLOUR))
            .chain(SWATCHES.iter().map(|swatch| (swatch.name, swatch.colour)))
            .chain([
                ("Black", Rgb::new(0, 0, 0)),
                ("Dark grey", Rgb::new(40, 40, 40)),
            ])
            .map(|(name, colour)| {
                (
                    name,
                    Color::from_rgb8(colour.red, colour.green, colour.blue),
                )
            });

        for (palette, _) in high_contrast_palettes() {
            let bodies = painted.clone().chain([
                ("Outdated", palette.outdated_body),
                ("Failed", palette.failed_body),
            ]);

            for (body_name, painted) in bodies {
                let shown = opaque32(palette.body(painted));

                for (what, color) in [
                    ("edge", palette.body_edge),
                    ("thread", palette.thread),
                    ("hovered face", palette.faces.hovered),
                    ("selected face", palette.faces.selected),
                    ("hovered and selected face", palette.faces.hovered_selected),
                ] {
                    assert_visible(&format!("{what} on {body_name}"), color, shown);
                }
            }

            assert_eq!(opaque32(palette.body(opaque(body()))), body());

            assert_visible(
                "edge on a drawing face",
                palette.body_edge,
                opaque32(palette.drawing_face),
            );

            assert!(palette.body_edge_width > STANDARD.body_edge_width);
        }
    }

    #[test]
    fn the_standard_palettes_draw_every_body_in_its_own_colour() {
        for (palette, _) in standard_palettes() {
            for swatch in &SWATCHES {
                let colour =
                    Color::from_rgb8(swatch.colour.red, swatch.colour.green, swatch.colour.blue);

                assert_eq!(palette.body(colour), colour, "{}", swatch.name);
            }
        }
    }

    #[test]
    fn every_finish_is_offered_once_after_plain_and_metals_are_the_metallic_ones() {
        let offered: Vec<Option<Finish>> = FINISHES.iter().map(|(finish, _)| *finish).collect();
        let expected: Vec<Option<Finish>> = std::iter::once(None)
            .chain(Finish::ALL.into_iter().map(Some))
            .collect();

        assert_eq!(offered, expected);

        for finish in Finish::ALL {
            let surface = surface(finish);
            let metal = matches!(finish, Finish::BrushedMetal | Finish::PolishedMetal);

            assert_eq!(surface.metalness >= 1.0, metal, "{finish:?}");
            assert!((0.0..=1.0).contains(&surface.roughness), "{finish:?}");
        }

        let finish_of = |name: &str| {
            MATERIALS
                .iter()
                .find(|material| material.name == name)
                .map(|material| material.finish)
        };

        assert_eq!(finish_of("Steel"), Some(Finish::BrushedMetal));
        assert_eq!(finish_of("Aluminium"), Some(Finish::BrushedMetal));
        assert_eq!(finish_of("PLA"), Some(Finish::Satin));
    }

    #[test]
    fn the_opacity_choices_are_solid_and_the_steps_an_import_snaps_to() {
        let offered: Vec<Option<u8>> = OPACITIES.iter().map(|(opacity, _, _)| *opacity).collect();
        let expected: Vec<Option<u8>> = std::iter::once(None)
            .chain(OPACITY_STEPS.into_iter().map(Some))
            .collect();

        assert_eq!(offered, expected);
    }
}
