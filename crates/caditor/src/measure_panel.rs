use std::{borrow::Cow, collections::BTreeSet};

use caditor_document::{DensityError, FeatureId, MeasuredItem, Reading, displayed_frame};
use caditor_expression::format_number;
use caditor_geometry::{Point3, Vector3, larger};
use caditor_kernel::{Accuracy, MassProperties, SecondMoment};
use egui::{Label, Popup, TextWrapMode, Ui};

use crate::{
    appearance::{SPACE_M, SPACE_S},
    bodies::{BodyMass, BodyMesh, BodyMeshes, MassAccuracy, Preparation},
    commands::{Command, CommandFrame},
    datum_tools, field,
    guide::Page,
    icons,
    layout::RightPanel,
    measure::{APPROXIMATELY, Freshness, MeasureTool, MeasuredLine, Readout, Relative, Value},
    measurement_tools::{self, Keepable},
    model::{Action, Model, Notice},
    panels::{Focus, PanelState},
    parameter_table,
    selection::{Pickable, Selection},
    units::Units,
    visibility::Drawn,
    widgets::{self, PanelTitle, Tone},
};

pub const TITLE: &str = "Measure";
pub const CLOSE: &str = "Close the measure panel";
pub const COPY_ALL: &str = "Copy all";
pub const COPY_ALL_HOVER: &str = "Copy every reading in the panel as text";
pub const NOTHING_TO_COPY: &str = "There is no reading to copy yet. Select something to measure.";

pub fn copied_cards(count: usize) -> String {
    match count {
        1 => "Copied 1 card as text.".to_owned(),
        _ => format!("Copied {count} cards as text."),
    }
}
pub const MEASURING: &str = "Measuring…";
pub const MASS_TITLE: &str = "Mass properties";
pub const EMPTY_HINT: &str = "Select a vertex, edge, face or sketch point to measure it, or two of \
                              them to measure between them, or sketch regions for their area and \
                              section properties. Shift or Ctrl adds to the selection.";
const PANEL: RightPanel = RightPanel { id: "measure" };
const HEADER: PanelTitle<'static> = PanelTitle {
    glyph: icons::MEASURE,
    title: TITLE,
    close: CLOSE,
    help: Some(&Page::Measure),
};
const MAX_MASS_CARDS: usize = 50;
const MASS_SECTION: &str = "measure-mass";
const STALE_OPACITY: f32 = 0.5;
const DIRECTION_STEP: f64 = 1e-4;
const WORKING_OUT_MASS: &str = "Working out this body's mass properties.";
const WAITING_FOR_BODY: &str = "Waiting for this body to be prepared for display; its mass \
                                properties are worked out from that.";
const BODY_STOPPED: &str = "Preparing this body for display was stopped, so its mass properties \
                            are not worked out. Show the rest in the status bar prepares it.";
const BODY_FAILED: &str = "This body could not be prepared for display, so its mass properties \
                           cannot be worked out. Its shape is kept and later features still use \
                           it.";
const NO_MASSES_PENDING: &str = "No mass properties are being worked out";
const NO_MASSES_STOPPED: &str = "No mass properties were stopped";
const STOPPED_MASS: &str = "Stopped before this body's mass properties were worked out.";
pub const WORKING_OUT_MASSES: &str = "Working out mass properties…";
const STOP_MASSES_HOVER: &str =
    "Stop working out mass properties; bodies not done yet are listed without them";
pub const WORK_OUT_MASSES: &str = "Work them out";
const WORK_OUT_MASSES_HOVER: &str = "Work out the mass properties that were stopped";
const NO_DENSITY: &str = "No density set";
const GRAMS_PER_KILOGRAM: f64 = 1000.0;
const GRAMS_PER_CUBIC_MILLIMETRE: f64 = 1e-3;
const ALL_BODIES: &str = "Every body shown; select a face, edge or vertex for one body alone.";
const INERTIA_DIGITS: i32 = 4;
const NOT_EVERY_DENSITY: &str = "Not every body has a density";
const MILLIGRAMS_PER_GRAM: f64 = 1000.0;
pub const COPY_VALUE: &str = "Copy value";
pub const NEW_PARAMETER: &str = "New parameter from this value";
const MORE_FOR_VALUE: &str = "Copy this value, make it a parameter or keep it in the model";
const KEEP_HOVER: &str = "Add a measurement to the model that takes this reading again on every \
                          recompute, drawn in the view and named for features below it to use";
pub const RELATIVE_TO: &str = "Relative to";
pub const WORLD: &str = "World";
const RELATIVE_HOVER: &str = "Positions, directions and the distances along X, Y and Z are read \
                              in this coordinate system";
const WORLD_HOVER: &str = "Read from the origin along the principal axes";

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum RelativeError {
    #[error(
        "The chosen coordinate system no longer exists, so the readings are relative to the world"
    )]
    FrameGone,
    #[error("{name} has no result yet, so the readings are relative to the world")]
    NoResult { name: String },
}

pub fn relative(model: &Model, tool: &MeasureTool) -> Result<Relative, RelativeError> {
    let Some(frame) = tool.relative_to else {
        return Ok(Relative::WORLD);
    };
    let name = model
        .document()
        .feature(frame)
        .map(|feature| feature.name.clone());
    match name {
        None => Err(RelativeError::FrameGone),
        Some(name) => displayed_frame(model.evaluation(), frame)
            .and_then(|placed| Relative::to(&placed))
            .ok_or(RelativeError::NoResult { name }),
    }
}

fn relative_row(ui: &mut Ui, model: &Model, relative_to: &mut Option<FeatureId>) {
    let document = model.document();
    let frames = datum_tools::frames_before(document, usize::MAX);

    if frames.is_empty() && relative_to.is_none() {
        return;
    }

    let name = |frame: FeatureId| {
        document.feature(frame).map_or_else(
            || "A deleted coordinate system".to_owned(),
            |feature| feature.name.clone(),
        )
    };
    let shown = relative_to.map_or_else(|| WORLD.to_owned(), name);

    widgets::properties(ui, "measure-relative", |ui| {
        widgets::property(ui, RELATIVE_TO, |ui| {
            widgets::combo("measure-relative-to", shown)
                .hover(RELATIVE_HOVER)
                .show(ui, |ui| {
                    let world = widgets::menu_option(ui, relative_to.is_none(), WORLD)
                        .on_hover_text(WORLD_HOVER);

                    if world.clicked() {
                        *relative_to = None;
                    }

                    for frame in frames {
                        let chosen = *relative_to == Some(frame);

                        if widgets::menu_option(ui, chosen, &name(frame)).clicked() {
                            *relative_to = Some(frame);
                        }
                    }
                });
        });
    });
    ui.add_space(SPACE_S);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub label: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub title: String,
    pub rows: Vec<Row>,
    pub notes: Vec<(Tone, String)>,
}

impl Card {
    pub fn text(&self) -> String {
        std::iter::once(self.title.clone())
            .chain(
                self.rows
                    .iter()
                    .map(|row| format!("  {}: {}", row.label, row.text)),
            )
            .collect::<Vec<_>>()
            .join("\n")
    }
}

pub struct MeasureContext<'a> {
    pub model: &'a Model,
    pub drawn: Drawn<'a>,
    pub selection: &'a Selection,
    pub bodies: &'a BodyMeshes,
    pub tree_bodies: &'a [FeatureId],
}

pub fn value_text(value: Value, accuracy: Accuracy, unit: Units) -> String {
    let text = match value {
        Value::Length(length) => unit.measured_length(length),
        Value::Area(area) => unit.measured_area(area),
        Value::Angle(radians) => unit.angle_text_of_radians(radians),
        Value::Position(point) => unit.measured_position([point.x, point.y, point.z]),
        Value::Direction(direction) => direction_text(direction),
        Value::SecondMoment(moment) => unit.measured_second_moment(moment),
        Value::Volume(volume) => unit.measured_volume(volume),
        Value::Mass(grams) => unit.measured_mass(grams),
    };
    approximately(text, accuracy == Accuracy::Approximate)
}

fn direction_text(direction: Vector3) -> String {
    let unit = direction.normalize_or_zero();
    let component = |value: f64| {
        let rounded = (value / DIRECTION_STEP).round() * DIRECTION_STEP + 0.0;
        format_number(rounded)
    };
    format!(
        "({}, {}, {})",
        component(unit.x),
        component(unit.y),
        component(unit.z)
    )
}

fn approximately(text: String, approximate: bool) -> String {
    if approximate {
        format!("{APPROXIMATELY}{text}")
    } else {
        text
    }
}

pub fn line_label(line: &MeasuredLine, unit: impl Into<Units>) -> String {
    value_text(
        Value::Length(line.from.distance(line.to)),
        line.accuracy,
        unit.into(),
    )
}

pub fn readout_cards(readout: &Readout, unit: impl Into<Units>) -> Vec<Card> {
    let unit = unit.into();
    readout
        .groups
        .iter()
        .map(|group| {
            let approximate = group
                .readings
                .iter()
                .any(|reading| reading.accuracy == Accuracy::Approximate);
            let notes = group
                .problem
                .iter()
                .map(|problem| (Tone::Warning, problem.clone()))
                .chain(approximate.then(|| {
                    (
                        Tone::Info,
                        "Values marked ≈ were found numerically or from the display mesh."
                            .to_owned(),
                    )
                }))
                .collect();
            Card {
                title: group.title.clone(),
                rows: group
                    .readings
                    .iter()
                    .map(|reading| Row {
                        label: reading.label.to_owned(),
                        text: value_text(reading.value, reading.accuracy, unit),
                    })
                    .collect(),
                notes,
            }
        })
        .collect()
}

pub struct Substance<'a> {
    pub material: Option<Cow<'a, str>>,
    pub density: Option<Result<f64, DensityError>>,
}

impl Substance<'_> {
    const UNKNOWN: Self = Self {
        material: None,
        density: None,
    };
}

fn mass_rows(
    substance: &Substance<'_>,
    unit: Units,
    volume: f64,
    approximate: bool,
) -> (Vec<Row>, Option<String>) {
    let material = substance.material.as_deref().map(|material| Row {
        label: "Material".to_owned(),
        text: material.to_owned(),
    });
    let (text, problem) = match &substance.density {
        None => (NO_DENSITY.to_owned(), None),
        Some(Ok(density)) => (
            approximately(
                unit.measured_mass(volume * density * GRAMS_PER_CUBIC_MILLIMETRE),
                approximate,
            ),
            None,
        ),
        Some(Err(error)) => (
            "Not available".to_owned(),
            Some(format!(
                "{} Correct it in the body's colour and material.",
                field::sentence(&format!("{error}."))
            )),
        ),
    };
    let mass = Row {
        label: "Mass".to_owned(),
        text,
    };
    (material.into_iter().chain([mass]).collect(), problem)
}

fn significant(value: f64) -> String {
    if value == 0.0 || !value.is_finite() {
        return format_number(value);
    }

    let decimals = INERTIA_DIGITS - 1 - value.abs().log10().floor() as i32;
    let step = 10f64.powi(decimals);
    format_number((value * step).round() / step)
}

fn inertia_text(grams_square_millimetres: [f64; 3], unit: Units) -> String {
    let scaled = grams_square_millimetres.map(|value| value / unit.millimetres().powi(2));
    let largest = scaled
        .iter()
        .fold(0.0, |most: f64, value| larger(most, value.abs()));
    let (factor, mass) = if largest >= GRAMS_PER_KILOGRAM {
        (GRAMS_PER_KILOGRAM.recip(), "kg")
    } else {
        (1.0, "g")
    };

    let [x, y, z] = scaled.map(|value| significant(value * factor));
    format!("{x}, {y}, {z} {mass}·{}²", unit.symbol())
}

fn inertia_rows(
    second_moment: &SecondMoment,
    density: f64,
    unit: Units,
    approximate: bool,
) -> [Row; 2] {
    let grams_per_volume = density * GRAMS_PER_CUBIC_MILLIMETRE;
    let inertia =
        MassProperties::inertia(second_moment).map(|row| row.map(|entry| entry * grams_per_volume));
    let [[xx, ..], [_, yy, _], [.., zz]] = inertia;
    [
        Row {
            label: "Inertia about the centroid (x, y, z)".to_owned(),
            text: approximately(inertia_text([xx, yy, zz], unit), approximate),
        },
        Row {
            label: "Principal moments".to_owned(),
            text: approximately(
                inertia_text(MassProperties::principal_moments(&inertia), unit),
                approximate,
            ),
        },
    ]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Withheld {
    WorkingOut,
    MassStopped,
    Queued,
    BodyStopped,
    BodyFailed,
}

impl Withheld {
    fn of(mesh: Option<&BodyMesh>, preparation: Option<Preparation>) -> Self {
        match (mesh, preparation) {
            (Some(mesh), _) if mesh.mass_stopped() => Self::MassStopped,
            (Some(_), _) => Self::WorkingOut,
            (None, Some(Preparation::Stopped)) => Self::BodyStopped,
            (None, Some(Preparation::Failed)) => Self::BodyFailed,
            (None, Some(Preparation::Queued | Preparation::Ready) | None) => Self::Queued,
        }
    }

    fn note(self) -> (Tone, String) {
        match self {
            Self::WorkingOut => (Tone::Neutral, WORKING_OUT_MASS.to_owned()),
            Self::MassStopped => (Tone::Info, STOPPED_MASS.to_owned()),
            Self::Queued => (Tone::Neutral, WAITING_FOR_BODY.to_owned()),
            Self::BodyStopped => (Tone::Info, BODY_STOPPED.to_owned()),
            Self::BodyFailed => (Tone::Warning, BODY_FAILED.to_owned()),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Meshless {
    queued: usize,
    stopped: usize,
    failed: usize,
}

impl Meshless {
    fn count(self) -> usize {
        self.queued + self.stopped + self.failed
    }

    fn add(&mut self, withheld: Withheld) {
        match withheld {
            Withheld::Queued => self.queued += 1,
            Withheld::BodyStopped => self.stopped += 1,
            Withheld::BodyFailed => self.failed += 1,
            Withheld::WorkingOut | Withheld::MassStopped => {}
        }
    }

    fn tone(self) -> Tone {
        if self.failed > 0 {
            Tone::Warning
        } else {
            Tone::Info
        }
    }
}

fn bodies_that(count: usize, singular: &str, plural: &str) -> String {
    match count {
        1 => format!("1 body {singular}"),
        _ => format!("{count} bodies {plural}"),
    }
}

fn without_total_text(total: usize, meshless: Meshless) -> String {
    let reasons: Vec<String> = [
        (
            meshless.queued,
            "is waiting to be prepared for display",
            "are waiting to be prepared for display",
        ),
        (
            meshless.stopped,
            "was stopped before it was prepared for display",
            "were stopped before they were prepared for display",
        ),
        (
            meshless.failed,
            "could not be prepared for display",
            "could not be prepared for display",
        ),
    ]
    .into_iter()
    .filter(|(count, ..)| *count > 0)
    .map(|(count, singular, plural)| bodies_that(count, singular, plural))
    .collect();

    format!(
        "No total for all {total} bodies yet: {}.",
        reasons.join(", ")
    )
}

fn mass_card(
    (name, withheld): (String, Withheld),
    mass: Option<&BodyMass>,
    unit: Units,
    substance: &Substance<'_>,
    relative: Relative,
) -> Card {
    let Some(mass) = mass else {
        return Card {
            title: name,
            rows: Vec::new(),
            notes: vec![withheld.note()],
        };
    };
    let (approximate, notes) = match mass.accuracy {
        MassAccuracy::Exact => (false, Vec::new()),
        MassAccuracy::Mesh {
            chord,
            volume_within,
        } => (
            true,
            vec![(
                Tone::Info,
                format!(
                    "Found from the display mesh, which follows curved faces within {}; the \
                     volume is within {}.",
                    unit.measured_length(chord),
                    unit.measured_volume(volume_within)
                ),
            )],
        ),
    };
    let properties = mass.properties;
    let centroid = relative.position(properties.centroid);

    let (substance_rows, problem) = mass_rows(substance, unit, properties.volume, approximate);
    let inertia = match substance.density {
        Some(Ok(density)) => {
            inertia_rows(&properties.second_moment, density, unit, approximate).to_vec()
        }

        None | Some(Err(_)) => Vec::new(),
    };
    let notes = problem
        .map(|problem| (Tone::Warning, problem))
        .into_iter()
        .chain(notes)
        .collect();
    let volume = Row {
        label: "Volume".to_owned(),
        text: approximately(unit.measured_volume(properties.volume), approximate),
    };
    Card {
        title: name,
        rows: std::iter::once(volume)
            .chain(substance_rows)
            .chain([
                Row {
                    label: "Surface area".to_owned(),
                    text: approximately(unit.measured_area(properties.area), approximate),
                },
                Row {
                    label: "Size".to_owned(),
                    text: mass.size.map_or_else(
                        || "Not available".to_owned(),
                        |size| approximately(unit.measured_size(size), approximate),
                    ),
                },
                Row {
                    label: "Centroid".to_owned(),
                    text: approximately(
                        unit.measured_position([centroid.x, centroid.y, centroid.z]),
                        approximate,
                    ),
                },
            ])
            .chain(inertia)
            .collect(),
        notes,
    }
}

fn total_card(
    parts: &[(&BodyMass, Substance<'_>)],
    unit: Units,
    relative: Relative,
) -> Option<Card> {
    if parts.len() < 2 {
        return None;
    }

    let approximate = parts
        .iter()
        .any(|(mass, _)| mass.accuracy != MassAccuracy::Exact);
    let densities: Option<Vec<f64>> = parts
        .iter()
        .map(|(_, substance)| {
            substance
                .density
                .as_ref()
                .and_then(|density| density.as_ref().ok().copied())
        })
        .collect();
    let weights: Vec<f64> = match &densities {
        Some(densities) => densities.clone(),
        None => vec![1.0; parts.len()],
    };
    let volume: f64 = parts.iter().map(|(mass, _)| mass.properties.volume).sum();
    let area: f64 = parts.iter().map(|(mass, _)| mass.properties.area).sum();
    let weighted: f64 = parts
        .iter()
        .zip(&weights)
        .map(|((mass, _), weight)| mass.properties.volume * weight)
        .sum();

    let centroid = if weighted.abs() > f64::MIN_POSITIVE {
        parts
            .iter()
            .zip(&weights)
            .fold(Point3::ZERO, |sum, ((mass, _), weight)| {
                sum + mass.properties.centroid * (mass.properties.volume * weight / weighted)
            })
    } else {
        Point3::ZERO
    };
    let mass_row = Row {
        label: "Mass".to_owned(),
        text: match &densities {
            Some(_) => approximately(
                unit.measured_mass(weighted * GRAMS_PER_CUBIC_MILLIMETRE),
                approximate,
            ),
            None => NOT_EVERY_DENSITY.to_owned(),
        },
    };
    let inertia = densities.map(|densities| {
        let mut second: SecondMoment = [[0.0; 3]; 3];

        for ((mass, _), density) in parts.iter().zip(densities) {
            let about = mass.properties.second_moment_about(centroid);

            for (row, part_row) in second.iter_mut().zip(about) {
                for (entry, part) in row.iter_mut().zip(part_row) {
                    *entry += part * density;
                }
            }
        }
        inertia_rows(&second, 1.0, unit, approximate)
    });
    let shown = relative.position(centroid);
    Some(Card {
        title: format!("All {} bodies", parts.len()),
        rows: [
            Row {
                label: "Volume".to_owned(),
                text: approximately(unit.measured_volume(volume), approximate),
            },
            mass_row,
            Row {
                label: "Surface area".to_owned(),
                text: approximately(unit.measured_area(area), approximate),
            },
            Row {
                label: "Centroid".to_owned(),
                text: approximately(
                    unit.measured_position([shown.x, shown.y, shown.z]),
                    approximate,
                ),
            },
        ]
        .into_iter()
        .chain(inertia.into_iter().flatten())
        .collect(),
        notes: Vec::new(),
    })
}

fn measured_bodies(context: &MeasureContext<'_>) -> (Vec<FeatureId>, bool) {
    let evaluation = context.model.evaluation();
    let chosen: BTreeSet<FeatureId> = context
        .selection
        .iter()
        .filter_map(|pickable| match pickable {
            Pickable::Face { body, .. }
            | Pickable::Edge { body, .. }
            | Pickable::Vertex { body, .. } => Some(body),
            _ => None,
        })
        .chain(
            context
                .tree_bodies
                .iter()
                .copied()
                .filter(|feature| evaluation.body_result(*feature).is_some()),
        )
        .collect();

    if !chosen.is_empty() {
        return (chosen.into_iter().collect(), false);
    }

    let shown = context.drawn.bodies(evaluation).collect();
    (shown, true)
}

pub struct Masses {
    pub cards: Vec<Card>,
    pub total: Option<Card>,
    pub everything: bool,
    pub bodies: usize,
    offers: Vec<Vec<RowOffer>>,
    pending: usize,
    stopped: usize,
    meshless: Meshless,
    listed: Vec<FeatureId>,
    total_note: Option<(Tone, String)>,
}

fn mass_offers(
    card: &Card,
    body: FeatureId,
    mass: Option<&BodyMass>,
    mass_grams: Option<f64>,
    reading: (Relative, Option<FeatureId>),
) -> Vec<RowOffer> {
    let (relative, frame) = reading;
    let Some(mass) = mass else {
        return Vec::new();
    };
    let properties = mass.properties;
    card.rows
        .iter()
        .map(|row| {
            let value = match row.label.as_str() {
                "Volume" => Some(Value::Volume(properties.volume)),
                "Mass" => mass_grams.map(Value::Mass),
                "Surface area" => Some(Value::Area(properties.area)),
                "Centroid" => Some(Value::Position(relative.position(properties.centroid))),
                _ => None,
            };
            let keepable = Keepable::of_mass_row(&row.label, frame);
            RowOffer {
                value,
                kept: (value.is_some() && !keepable.is_empty())
                    .then(|| (vec![MeasuredItem::Body(body)], keepable)),
            }
        })
        .collect()
}

pub fn mass_cards(
    context: &MeasureContext<'_>,
    relative: Relative,
    frame: Option<FeatureId>,
) -> Masses {
    let unit = context.model.units();
    let (bodies, everything) = measured_bodies(context);
    let count = bodies.len();
    let parameters = context.model.parameters();
    let substance_of = |body: FeatureId| {
        context
            .model
            .document()
            .body_appearance(body)
            .map_or(Substance::UNKNOWN, |appearance| Substance {
                material: appearance.material.clone().map(Cow::Owned),
                density: appearance.density_value(parameters),
            })
    };

    let (cards, offers) = bodies
        .iter()
        .take(MAX_MASS_CARDS)
        .map(|body| {
            let name = context
                .model
                .document()
                .body_label(*body)
                .unwrap_or_else(|| "A deleted body".to_owned());
            let mesh = context.bodies.get(*body);
            let mass = mesh.and_then(BodyMesh::mass);
            let substance = substance_of(*body);

            let card = mass_card(
                (name, withheld_of(context, *body)),
                mass,
                unit,
                &substance,
                relative,
            );
            let grams = mass
                .zip(substance.density.as_ref())
                .and_then(|(mass, density)| {
                    density.as_ref().ok().map(|density| {
                        mass.properties.volume * density * GRAMS_PER_CUBIC_MILLIMETRE
                    })
                });

            let offers = mass_offers(&card, *body, mass, grams, (relative, frame));
            (card, offers)
        })
        .unzip();
    let parts: Option<Vec<(&BodyMass, Substance<'_>)>> = bodies
        .iter()
        .map(|body| {
            context
                .bodies
                .get(*body)
                .and_then(BodyMesh::mass)
                .map(|mass| (mass, substance_of(*body)))
        })
        .collect();
    let meshes = || bodies.iter().filter_map(|body| context.bodies.get(*body));
    let pending = meshes().filter(|mesh| mesh.mass_pending()).count();
    let stopped = meshes().filter(|mesh| mesh.mass_stopped()).count();
    let mut meshless = Meshless::default();

    for body in bodies
        .iter()
        .filter(|body| context.bodies.get(**body).is_none())
    {
        meshless.add(withheld_of(context, *body));
    }

    let total_note = (count > 1 && meshless.count() > 0)
        .then(|| (meshless.tone(), without_total_text(count, meshless)));
    Masses {
        cards,
        total: parts.and_then(|parts| total_card(&parts, unit, relative)),
        meshless,
        total_note,
        everything,
        bodies: count,
        offers,
        pending,
        stopped,
        listed: bodies,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MassWork {
    Stop,
    Resume,
}

fn withheld_of(context: &MeasureContext<'_>, body: FeatureId) -> Withheld {
    Withheld::of(
        context.bodies.get(body),
        context.model.body_preparation(body),
    )
}

fn mass_commands(masses: &Masses, commands: &mut CommandFrame<'_>) -> Option<MassWork> {
    let pending = (masses.pending > 0).then_some(()).ok_or(NO_MASSES_PENDING);
    let stopped = (masses.stopped > 0).then_some(()).ok_or(NO_MASSES_STOPPED);
    let stop = commands.invoke(Command::CancelMassProperties, &pending);
    let resume = commands.invoke(Command::WorkOutMassProperties, &stopped);
    if stop {
        Some(MassWork::Stop)
    } else if resume {
        Some(MassWork::Resume)
    } else {
        None
    }
}

fn steer_masses(context: &MeasureContext<'_>, masses: &Masses, work: MassWork) {
    for mesh in masses
        .listed
        .iter()
        .filter_map(|body| context.bodies.get(*body))
    {
        match work {
            MassWork::Stop => mesh.stop_mass(),
            MassWork::Resume => mesh.resume_mass(),
        }
    }
}

pub fn stopped_masses_text(stopped: usize) -> String {
    let bodies = if stopped == 1 {
        "1 body is".to_owned()
    } else {
        format!("{stopped} bodies are")
    };
    format!("Stopped working out mass properties; {bodies} without them.")
}

#[derive(Clone, Debug, PartialEq)]
enum RowChoice {
    Copy {
        label: String,
        text: String,
    },
    Parameter {
        label: String,
        value: Value,
    },
    Keep {
        label: String,
        value: Value,
        reading: Box<Reading>,
    },
}

#[derive(Clone, Debug, Default)]
struct RowOffer {
    value: Option<Value>,
    kept: Option<(Vec<MeasuredItem>, Vec<Keepable>)>,
}

pub fn show(
    ui: &mut Ui,
    context: &MeasureContext<'_>,
    tool: &mut MeasureTool,
    room: f32,
    state: &mut PanelState,
    commands: &mut CommandFrame<'_>,
    actions: &mut Vec<Action>,
) {
    let relative = relative(context.model, tool);

    tool.measurements.refresh(
        context.model,
        context.selection,
        relative.clone().unwrap_or(Relative::WORLD),
    );

    let unit = context.model.units();
    let shown = tool.measurements.shown();
    let measuring = tool.measurements.is_measuring();

    let cards =
        shown.map(|(readout, freshness)| (readout, readout_cards(readout, unit), freshness));
    let frame = tool.relative_to.filter(|_| relative.is_ok());
    let masses = mass_cards(context, relative.clone().unwrap_or(Relative::WORLD), frame);
    let mut chosen = None;
    let mut mass_work = None;
    let mut relative_to = tool.relative_to;
    let mut copied = None;

    let header_actions = |ui: &mut Ui| {
        let everything: Vec<&Card> = cards
            .iter()
            .flat_map(|(_, cards, _)| cards)
            .chain(&masses.total)
            .chain(&masses.cards)
            .collect();
        let copy = widgets::small_button(ui, icons::COPY, COPY_ALL);

        if ui
            .add_enabled(!everything.is_empty(), copy)
            .on_hover_text(COPY_ALL_HOVER)
            .on_disabled_hover_text(NOTHING_TO_COPY)
            .clicked()
        {
            let text = everything
                .iter()
                .map(|card| card.text())
                .collect::<Vec<_>>()
                .join("\n");

            ui.ctx().copy_text(text);
            copied = Some(everything.len());
        }

        if measuring && !context.selection.is_empty() {
            widgets::progress(MEASURING).show(ui);
        }
    };

    let panel = widgets::side_panel_parts(ui, room, PANEL, &HEADER, header_actions, |ui| {
        relative_row(ui, context.model, &mut relative_to);

        if let Err(problem) = &relative {
            widgets::callout(ui, Tone::Warning, |ui| ui.label(problem.to_string()));
            ui.add_space(SPACE_M);
        }

        widgets::panel_scroll(ui, PANEL.id, |ui| {
            if context.selection.is_empty() {
                widgets::callout(ui, Tone::Info, |ui| ui.label(EMPTY_HINT));
                ui.add_space(SPACE_M);
            } else if let Some((readout, cards, freshness)) = &cards {
                ui.scope(|ui| {
                    let live = *freshness == Freshness::Current;

                    if !live {
                        ui.multiply_opacity(STALE_OPACITY);
                    }

                    chosen = readings(ui, readout, cards, frame, live);
                });
            }

            let (mass_choice, work) =
                mass_section(ui, &masses, context.model.evaluation_is_current());

            chosen = mass_choice.or(chosen.take());
            mass_work = work;
        });
    });

    tool.relative_to = relative_to;

    if let Some(count) = copied {
        actions.push(Action::Inform(Notice::success(copied_cards(count))));
    }

    if let Some(work) = mass_commands(&masses, commands).or(mass_work) {
        steer_masses(context, &masses, work);
    }

    if panel.closed {
        tool.toggle();
    }

    if let Some(choice) = chosen {
        perform(ui, context.model, state, actions, choice);
    }
}

fn perform(
    ui: &Ui,
    model: &Model,
    state: &mut PanelState,
    actions: &mut Vec<Action>,
    choice: RowChoice,
) {
    match choice {
        RowChoice::Copy { label, text } => {
            ui.ctx().copy_text(text.clone());
            actions.push(Action::Inform(Notice::success(format!(
                "Copied {}: {text}.",
                label.to_lowercase()
            ))));
        }

        RowChoice::Parameter { label, value } => {
            let Some(expression) = parameter_expression(value, model.units()) else {
                return;
            };
            let text = model.document().expression_text(&expression);
            let name = parameter_table::add_with(
                model,
                state,
                actions,
                &parameter_stem(&label),
                expression,
            );

            actions.push(Action::Inform(Notice::success(format!(
                "Added the parameter {name} = {text} from the measured {}. Type a new name in \
                 its field in Parameters to rename it.",
                label.to_lowercase()
            ))));
        }

        RowChoice::Keep {
            label,
            value,
            reading,
        } => {
            let Some(expression) = parameter_expression(value, model.units()) else {
                return;
            };
            match measurement_tools::keep(
                model.document(),
                *reading,
                &parameter_stem(&label),
                expression,
            ) {
                Ok(kept) => {
                    actions.push(Action::Apply(kept.transaction));
                    state.request_focus(Focus::ParameterName(kept.parameter));
                    actions.push(Action::Inform(Notice::success(format!(
                        "Kept the {} as {}, updated on every recompute. Features below it can \
                         use {} in their values; type a new name in its field in Parameters to \
                         rename it.",
                        label.to_lowercase(),
                        kept.feature,
                        kept.name
                    ))));
                }

                Err(error) => actions.push(Action::Inform(Notice::warning(error.to_string()))),
            }
        }
    }
}

fn parameter_expression(value: Value, units: Units) -> Option<caditor_expression::Expression> {
    match value {
        Value::Length(millimetres) => Some(units.measured(millimetres)),
        Value::Angle(radians) => Some(units.angle.measured(radians.to_degrees())),
        Value::Area(square_millimetres) => Some(units.measured_area_expression(square_millimetres)),

        Value::Volume(cubic_millimetres) => {
            Some(units.measured_volume_expression(cubic_millimetres))
        }

        Value::Mass(grams) => Some(caditor_expression::Expression::number(
            (grams * MILLIGRAMS_PER_GRAM).round() / MILLIGRAMS_PER_GRAM,
        )),
        Value::Position(_) | Value::Direction(_) | Value::SecondMoment(_) => None,
    }
}

fn parameter_stem(label: &str) -> String {
    label
        .to_lowercase()
        .chars()
        .map(|character| {
            if character.is_alphanumeric() {
                character
            } else {
                '_'
            }
        })
        .collect()
}

fn readings(
    ui: &mut Ui,
    readout: &Readout,
    cards: &[Card],
    frame: Option<FeatureId>,
    live: bool,
) -> Option<RowChoice> {
    if let Some(problem) = readout.problem {
        widgets::callout(ui, Tone::Warning, |ui| ui.label(problem.to_string()));
        ui.add_space(SPACE_M);
    }

    let mut chosen = None;
    let items = readout.kept.len();

    for (index, (card, group)) in cards.iter().zip(&readout.groups).enumerate() {
        let kept: Option<&[MeasuredItem]> = match items {
            0 => None,
            _ if index < items => readout.kept.get(index..=index),
            _ => Some(&readout.kept),
        };
        let between = items > 0 && index >= items;

        let offers: Vec<RowOffer> = group
            .readings
            .iter()
            .map(|reading| {
                let keepable = Keepable::of_row(reading.label, between, frame);
                RowOffer {
                    value: Some(reading.value),
                    kept: kept
                        .filter(|_| !keepable.is_empty())
                        .map(|items| (items.to_vec(), keepable)),
                }
            })
            .collect();

        chosen = card_with_menus(ui, ("measured", index), card, &offers, live).or(chosen.take());
        ui.add_space(SPACE_M);
    }
    chosen
}

fn mass_section(ui: &mut Ui, masses: &Masses, live: bool) -> (Option<RowChoice>, Option<MassWork>) {
    let mut chosen = None;
    let mut work = None;

    widgets::section(
        ui,
        MASS_SECTION,
        MASS_TITLE,
        Some(masses.bodies),
        None,
        |ui| {
            if masses.everything && !masses.cards.is_empty() {
                ui.label(widgets::muted(ALL_BODIES, ui));
            }

            let done = masses
                .bodies
                .saturating_sub(masses.pending + masses.stopped + masses.meshless.count());

            if masses.pending > 0
                && widgets::progress(WORKING_OUT_MASSES)
                    .count(done, masses.bodies)
                    .wrapping()
                    .cancel(STOP_MASSES_HOVER)
                    .show(ui)
            {
                work = Some(MassWork::Stop);
            }

            if masses.stopped > 0 {
                widgets::callout(ui, Tone::Info, |ui| {
                    ui.add(
                        Label::new(stopped_masses_text(masses.stopped))
                            .wrap_mode(TextWrapMode::Wrap),
                    );

                    if ui
                        .add(widgets::button(WORK_OUT_MASSES))
                        .on_hover_text(WORK_OUT_MASSES_HOVER)
                        .clicked()
                    {
                        work = Some(MassWork::Resume);
                    }
                });
                ui.add_space(SPACE_S);
            }

            if let Some((tone, note)) = &masses.total_note {
                widgets::callout(ui, *tone, |ui| ui.label(note));
                ui.add_space(SPACE_S);
            }

            if masses.cards.is_empty() {
                ui.label(widgets::muted("There are no bodies yet.", ui));
            }

            ui.scope(|ui| {
                if !live {
                    ui.multiply_opacity(STALE_OPACITY);
                }

                if let Some(total) = &masses.total {
                    chosen = card_with_menus(ui, ("mass-total", 0), total, &[], live);
                    ui.add_space(SPACE_S);
                }

                for (index, card) in masses.cards.iter().enumerate() {
                    let offers = masses.offers.get(index).map_or(&[][..], Vec::as_slice);

                    chosen =
                        card_with_menus(ui, ("mass", index), card, offers, live).or(chosen.take());
                    ui.add_space(SPACE_S);
                }
            });

            let unlisted = masses.bodies.saturating_sub(masses.cards.len());

            if unlisted > 0 {
                ui.label(widgets::muted(
                    format!("{unlisted} more not listed. Select bodies to see theirs."),
                    ui,
                ));
            }
        },
    );
    (chosen, work)
}

pub fn show_card(ui: &mut Ui, id: (&str, usize), card: &Card) {
    card_rows(ui, id, card, |ui, row, _| {
        ui.add(Label::new(&row.text).selectable(true));
        None
    });
}

fn card_with_menus(
    ui: &mut Ui,
    id: (&str, usize),
    card: &Card,
    offers: &[RowOffer],
    live: bool,
) -> Option<RowChoice> {
    let none = RowOffer::default();
    card_rows(ui, id, card, |ui, row, index| {
        value_with_menu(ui, row, offers.get(index).unwrap_or(&none), live)
    })
}

fn card_rows(
    ui: &mut Ui,
    id: (&str, usize),
    card: &Card,
    mut value: impl FnMut(&mut Ui, &Row, usize) -> Option<RowChoice>,
) -> Option<RowChoice> {
    let mut chosen = None;

    widgets::card(ui, |ui| {
        ui.add(
            Label::new(widgets::strong(&card.title))
                .wrap_mode(TextWrapMode::Wrap)
                .selectable(false),
        );

        if !card.rows.is_empty() {
            widgets::properties(ui, id, |ui| {
                for (index, row) in card.rows.iter().enumerate() {
                    widgets::property(ui, &row.label, |ui| {
                        chosen = value(ui, row, index).or(chosen.take());
                    });
                }
            });
        }
    });

    for (tone, note) in &card.notes {
        widgets::callout(ui, *tone, |ui| ui.label(note));
    }
    chosen
}

fn value_with_menu(ui: &mut Ui, row: &Row, offer: &RowOffer, live: bool) -> Option<RowChoice> {
    ui.horizontal(|ui| {
        let shown = widgets::label_before_icon_buttons(ui, &row.text, 1);
        let more = ui
            .add_enabled_ui(live, |ui| {
                widgets::named(
                    widgets::icon_button(ui, icons::MORE, MORE_FOR_VALUE),
                    &format!("More for {}", row.label),
                )
            })
            .inner;

        if !live {
            return None;
        }

        let mut chosen = None;

        Popup::menu(&more).show(|ui| {
            widgets::fitted_menu(ui, |ui| chosen = row_menu(ui, row, offer));
        });
        shown.context_menu(|ui| {
            widgets::fitted_menu(ui, |ui| chosen = row_menu(ui, row, offer).or(chosen.take()));
        });
        chosen
    })
    .inner
}

fn parameterisable(value: Value) -> bool {
    matches!(
        value,
        Value::Length(_) | Value::Angle(_) | Value::Area(_) | Value::Volume(_) | Value::Mass(_)
    )
}

fn kept_value(value: Value, keepable: Keepable) -> Option<Value> {
    match (keepable, value) {
        (Keepable::Position { axis, .. }, Value::Position(point)) => {
            Some(Value::Length(point.dot(axis.direction())))
        }

        (Keepable::Position { .. }, _) => None,
        (_, value) => parameterisable(value).then_some(value),
    }
}

fn row_menu(ui: &mut Ui, row: &Row, offer: &RowOffer) -> Option<RowChoice> {
    let value = offer.value;
    let mut chosen = None;

    if widgets::menu_item(ui, icons::COPY, COPY_VALUE, None).clicked() {
        chosen = Some(RowChoice::Copy {
            label: row.label.clone(),
            text: row.text.clone(),
        });
        ui.close();
    }

    if let Some(value) = value.filter(|value| parameterisable(*value))
        && widgets::menu_item(ui, icons::PARAMETERS, NEW_PARAMETER, None).clicked()
    {
        chosen = Some(RowChoice::Parameter {
            label: row.label.clone(),
            value,
        });
        ui.close();
    }

    let Some((value, (items, keepables))) = value.zip(offer.kept.as_ref()) else {
        return chosen;
    };

    for keepable in keepables {
        let Some((standing, reading)) = kept_value(value, *keepable).zip(keepable.reading(items))
        else {
            continue;
        };

        if widgets::menu_item(ui, icons::MEASURE, &keepable.menu_label(), None)
            .on_hover_text(KEEP_HOVER)
            .clicked()
        {
            let label = match keepable.axis_name() {
                Some(name) => format!("{} {name}", row.label),
                None => row.label.clone(),
            };

            chosen = Some(RowChoice::Keep {
                label,
                value: standing,
                reading: Box::new(reading),
            });
            ui.close();
        }
    }
    chosen
}

#[cfg(test)]
mod tests {
    use caditor_geometry::Point3;
    use caditor_kernel::MassProperties;

    use super::*;
    use crate::{
        measure::{Group, Reading},
        units::LengthUnit,
    };

    #[test]
    fn readings_are_shown_in_the_chosen_unit_and_approximate_ones_are_marked() {
        let readout = Readout {
            groups: vec![Group {
                title: "Between them".to_owned(),
                readings: vec![
                    Reading {
                        label: "Distance",
                        value: Value::Length(25.4),
                        accuracy: Accuracy::Approximate,
                    },
                    Reading {
                        label: "Angle between the lines",
                        value: Value::Angle(std::f64::consts::FRAC_PI_2),
                        accuracy: Accuracy::Exact,
                    },
                ],
                problem: None,
            }],
            line: None,
            midpoint: None,
            problem: None,
            kept: Vec::new(),
        };

        let cards = readout_cards(&readout, Units::from(LengthUnit::Centimetre));

        assert_eq!(cards[0].rows[0].text, "≈ 2.5400 cm");
        assert_eq!(cards[0].rows[1].text, "90.00°");
        assert_eq!(cards[0].notes.len(), 1);
        assert_eq!(
            cards[0].text(),
            "Between them\n  Distance: ≈ 2.5400 cm\n  Angle between the lines: 90.00°"
        );
    }

    #[test]
    fn mass_properties_from_a_mesh_state_how_close_they_are() {
        let mass = BodyMass {
            properties: MassProperties {
                volume: 1000.0,
                area: 600.0,
                centroid: Point3::new(5.0, 5.0, 5.0),
                second_moment: [[0.0; 3]; 3],
            },
            accuracy: MassAccuracy::Mesh {
                chord: 0.01,
                volume_within: 2.5,
            },
            size: Some([10.0, 12.5, 8.0]),
        };

        let card = mass_card(
            ("Extrude 1".to_owned(), Withheld::WorkingOut),
            Some(&mass),
            Units::from(LengthUnit::Millimetre),
            &Substance::UNKNOWN,
            Relative::WORLD,
        );
        let waiting = mass_card(
            ("Extrude 2".to_owned(), Withheld::Queued),
            None,
            Units::from(LengthUnit::Millimetre),
            &Substance::UNKNOWN,
            Relative::WORLD,
        );

        assert_eq!(card.rows[0].text, "≈ 1000.0 mm³");
        assert_eq!(card.rows[1].text, NO_DENSITY);
        assert_eq!(card.rows[3].text, "≈ 10.000 × 12.500 × 8.000 mm");
        assert_eq!(card.rows[4].text, "≈ 5.000, 5.000, 5.000 mm");
        assert!(card.notes[0].1.contains("within 0.010 mm"));
        assert!(card.notes[0].1.contains("within 2.5 mm³"));
        assert!(waiting.rows.is_empty());
    }

    fn cube_second_moment() -> SecondMoment {
        let along = 8000.0 * 400.0 / 12.0;
        [[along, 0.0, 0.0], [0.0, along, 0.0], [0.0, 0.0, along]]
    }

    #[test]
    fn several_bodies_add_up_about_their_common_centroid() {
        let cube = |x: f64| BodyMass {
            properties: MassProperties {
                volume: 8000.0,
                area: 2400.0,
                centroid: Point3::new(x, 0.0, 0.0),
                second_moment: cube_second_moment(),
            },
            accuracy: MassAccuracy::Exact,
            size: Some([20.0; 3]),
        };
        let (left, right) = (cube(-20.0), cube(20.0));
        let water = || Substance {
            material: None,
            density: Some(Ok(1.0)),
        };

        let total = total_card(
            &[(&left, water()), (&right, water())],
            Units::from(LengthUnit::Millimetre),
            Relative::WORLD,
        )
        .unwrap();
        let unknown = total_card(
            &[(&left, water()), (&right, Substance::UNKNOWN)],
            Units::from(LengthUnit::Millimetre),
            Relative::WORLD,
        )
        .unwrap();

        assert_eq!(total.title, "All 2 bodies");
        assert_eq!(total.rows[0].text, "16000.0 mm³");
        assert_eq!(total.rows[1].text, "16.00 g");
        assert_eq!(total.rows[3].text, "0.000, 0.000, 0.000 mm");
        assert_eq!(total.rows[4].text, "1.067, 7.467, 7.467 kg·mm²");
        assert_eq!(unknown.rows[1].text, NOT_EVERY_DENSITY);
        assert_eq!(unknown.rows.len(), 4);
        assert!(
            total_card(
                &[(&left, water())],
                Units::from(LengthUnit::Millimetre),
                Relative::WORLD
            )
            .is_none()
        );
    }

    #[test]
    fn a_body_with_a_density_shows_its_material_and_mass() {
        let mass = BodyMass {
            properties: MassProperties {
                volume: 8000.0,
                area: 2400.0,
                centroid: Point3::ZERO,
                second_moment: cube_second_moment(),
            },
            accuracy: MassAccuracy::Exact,
            size: Some([20.0; 3]),
        };
        let steel = Substance {
            material: Some(Cow::Borrowed("Steel")),
            density: Some(Ok(7.85)),
        };
        let wrong = Substance {
            material: None,
            density: Some(Err(DensityError::NotAboveZero(-1.0))),
        };

        let card = mass_card(
            ("Block".to_owned(), Withheld::WorkingOut),
            Some(&mass),
            Units::from(LengthUnit::Millimetre),
            &steel,
            Relative::WORLD,
        );
        let refused = mass_card(
            ("Block".to_owned(), Withheld::WorkingOut),
            Some(&mass),
            Units::from(LengthUnit::Millimetre),
            &wrong,
            Relative::WORLD,
        );

        assert_eq!(
            card.text(),
            "Block\n  Volume: 8000.0 mm³\n  Material: Steel\n  Mass: 62.80 g\n  Surface area: \
             2400.00 mm²\n  Size: 20.000 × 20.000 × 20.000 mm\n  Centroid: 0.000, 0.000, 0.000 \
             mm\n  Inertia about the centroid (x, y, z): 4.187, 4.187, 4.187 kg·mm²\n  Principal \
             moments: 4.187, 4.187, 4.187 kg·mm²"
        );
        assert!(card.notes.is_empty());
        assert_eq!(refused.rows[1].text, "Not available");
        assert_eq!(
            refused.notes,
            [(
                Tone::Warning,
                "The density must be above zero, and -1 is not. Correct it in the body's colour \
                 and material."
                    .to_owned()
            )]
        );
        assert_eq!(Units::default().measured_mass(1234.6), "1.235 kg");
    }

    #[test]
    fn a_one_cubic_millimetre_steel_body_reads_its_milligrams() {
        let mass = BodyMass {
            properties: MassProperties {
                volume: 1.0,
                area: 6.0,
                centroid: Point3::ZERO,
                second_moment: [[0.0; 3]; 3],
            },
            accuracy: MassAccuracy::Exact,
            size: Some([1.0; 3]),
        };
        let steel = Substance {
            material: Some(Cow::Borrowed("Steel")),
            density: Some(Ok(7.85)),
        };

        let card = mass_card(
            ("Grain".to_owned(), Withheld::WorkingOut),
            Some(&mass),
            Units::default(),
            &steel,
            Relative::WORLD,
        );

        assert_eq!(card.rows[2].text, "7.850 mg");
    }

    #[test]
    fn a_body_without_a_mesh_is_told_apart_as_waiting_stopped_or_failed() {
        let note = |withheld: Withheld| {
            mass_card(
                ("Body".to_owned(), withheld),
                None,
                Units::default(),
                &Substance::UNKNOWN,
                Relative::WORLD,
            )
            .notes
        };

        assert_eq!(
            note(Withheld::Queued),
            [(Tone::Neutral, WAITING_FOR_BODY.to_owned())]
        );
        assert_eq!(
            note(Withheld::BodyStopped),
            [(Tone::Info, BODY_STOPPED.to_owned())]
        );
        assert_eq!(
            note(Withheld::BodyFailed),
            [(Tone::Warning, BODY_FAILED.to_owned())]
        );
        assert_eq!(
            without_total_text(
                4,
                Meshless {
                    queued: 1,
                    stopped: 2,
                    failed: 1
                }
            ),
            "No total for all 4 bodies yet: 1 body is waiting to be prepared for display, 2 \
             bodies were stopped before they were prepared for display, 1 body could not be \
             prepared for display."
        );
    }

    #[test]
    fn lengths_angles_and_areas_become_parameter_values_in_the_chosen_units() {
        let units = Units::from(LengthUnit::Centimetre);
        let text = |value| {
            parameter_expression(value, units)
                .map(|expression| expression.to_text(&|_| None::<&str>))
        };
        let area = parameter_expression(Value::Area(1234.5678), units).unwrap();
        let read_back =
            caditor_expression::Expression::parse_stored(&area.to_text(&|_| None::<&str>));
        let typed_back = caditor_expression::Expression::parse("12.345678 cm^2", &|_| None);

        assert_eq!(text(Value::Length(25.4)).as_deref(), Some("2.54 cm"));
        assert_eq!(
            text(Value::Angle(std::f64::consts::FRAC_PI_2)).as_deref(),
            Some("90 deg")
        );
        assert_eq!(
            text(Value::Area(1234.5678)).as_deref(),
            Some("12.345678 cm²")
        );
        assert_eq!(read_back.ok().as_ref(), Some(&area));
        assert_eq!(typed_back.ok(), Some(area));
        assert_eq!(text(Value::Position(Point3::ZERO)), None);
        assert_eq!(
            parameter_stem("Angle between the lines"),
            "angle_between_the_lines"
        );
        assert_eq!(parameter_stem("Along X"), "along_x");
    }
}
