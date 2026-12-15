use std::collections::{BTreeMap, BTreeSet};

use caditor_expression::{Dimension, EvalError, Expression, ParameterId, format_number};
use caditor_kernel::{FaceId, FaceName, FaceReference, Solid, SplitPiece};

use crate::{
    document::{Document, FeatureId},
    grouping::group_name,
    values::ParameterValues,
};

pub const MAX_MATERIAL_NAME_CHARS: usize = 80;
pub const MAX_BODY_NAME_CHARS: usize = 120;
pub const MIN_OPACITY_PERCENT: u8 = 10;
pub const OPAQUE_PERCENT: u8 = 100;
pub const OPACITY_STEPS: [u8; 3] = [75, 50, 25];
pub const MAX_DENSITY: f64 = 100.0;
pub const DEFAULT_BODY_COLOUR: Rgb = Rgb::new(150, 162, 180);
const GRAMS_PER_CUBIC_MILLIMETRE_AT_UNIT_DENSITY: f64 = 1e-3;
const SPLIT_PASSES: usize = 2;
const SPLIT_PIECES: [SplitPiece; 2] = [SplitPiece::Inside, SplitPiece::Outside];

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub struct Rgb {
    pub red: u8,
    pub green: u8,
    pub blue: u8,
}

impl Rgb {
    pub const fn new(red: u8, green: u8, blue: u8) -> Self {
        Self { red, green, blue }
    }

    pub fn hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.red, self.green, self.blue)
    }

    pub fn from_hex(text: &str) -> Option<Self> {
        let digits = text.trim().strip_prefix('#').unwrap_or(text.trim());

        if !digits.chars().all(|digit| digit.is_ascii_hexdigit()) {
            return None;
        }

        let channel = |range: std::ops::Range<usize>| {
            digits
                .get(range)
                .and_then(|pair| u8::from_str_radix(pair, 16).ok())
        };
        let doubled = |index: usize| channel(index..index + 1).map(|nibble| nibble * 17);
        match digits.len() {
            6 => Some(Self::new(channel(0..2)?, channel(2..4)?, channel(4..6)?)),
            3 => Some(Self::new(doubled(0)?, doubled(1)?, doubled(2)?)),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum Finish {
    Matte,
    Satin,
    Glossy,
    Rubber,
    PowderCoat,
    Anodized,
    BrushedMetal,
    PolishedMetal,
}

impl Finish {
    pub const ALL: [Self; 8] = [
        Self::Matte,
        Self::Satin,
        Self::Glossy,
        Self::Rubber,
        Self::PowderCoat,
        Self::Anodized,
        Self::BrushedMetal,
        Self::PolishedMetal,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Matte => "matte",
            Self::Satin => "satin",
            Self::Glossy => "glossy",
            Self::Rubber => "rubber",
            Self::PowderCoat => "powder_coat",
            Self::Anodized => "anodized",
            Self::BrushedMetal => "brushed_metal",
            Self::PolishedMetal => "polished_metal",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|finish| finish.key() == key)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Matte => "Matte",
            Self::Satin => "Satin",
            Self::Glossy => "Glossy",
            Self::Rubber => "Rubber",
            Self::PowderCoat => "Powder coat",
            Self::Anodized => "Anodized",
            Self::BrushedMetal => "Brushed metal",
            Self::PolishedMetal => "Polished metal",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BodyAppearance {
    pub colour: Option<Rgb>,
    pub material: Option<String>,
    pub density: Option<Expression>,
    pub name: Option<String>,
    pub folder: Vec<String>,
    pub opacity: Option<u8>,
    pub finish: Option<Finish>,
    pub faces: Vec<FaceColour>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FaceColour {
    pub face: FaceReference,
    pub colour: Rgb,
    pub opacity: Option<u8>,
    pub finish: Option<Finish>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FaceSplits {
    splits: Vec<(u64, BTreeSet<FaceName>)>,
}

impl FaceSplits {
    pub fn names_from(&self, name: FaceName) -> BTreeSet<FaceName> {
        let mut names = BTreeSet::from([name]);

        for (feature, chosen) in &self.splits {
            let mut round: Vec<FaceName> = names
                .iter()
                .copied()
                .filter(|name| chosen.contains(name))
                .collect();

            for _ in 0..SPLIT_PASSES {
                round = round
                    .iter()
                    .flat_map(|name| {
                        SPLIT_PIECES.map(|piece| FaceName::split(*feature, *name, piece))
                    })
                    .collect();
                names.extend(round.iter().copied());
            }
        }
        names
    }
}

impl Document {
    pub fn face_splits(&self, body: FeatureId) -> FaceSplits {
        FaceSplits {
            splits: self
                .features_on_body(body)
                .filter(|feature| !feature.suppressed)
                .filter_map(|feature| {
                    let split = feature
                        .kind
                        .split_face()
                        .filter(|split| split.body == body)?;
                    Some((
                        feature.id().raw(),
                        split.faces.iter().map(FaceReference::name).collect(),
                    ))
                })
                .collect(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum DensityError {
    #[error("the density cannot be worked out, since {0}")]
    Evaluation(EvalError),
    #[error("the density must be above zero, and {} is not", format_number(*.0))]
    NotAboveZero(f64),
    #[error("the density may be at most {} g/cm³, and {} is more", format_number(MAX_DENSITY), format_number(*.0))]
    TooHigh(f64),
}

impl BodyAppearance {
    #[must_use]
    pub fn settled(mut self) -> Self {
        self.material = self.material.as_deref().and_then(material_name);
        self.opacity = self.opacity.filter(|opacity| *opacity < OPAQUE_PERCENT);
        self.name = self
            .name
            .as_deref()
            .map(|name| name.split(['\r', '\n']).collect::<Vec<_>>().join(" "))
            .as_deref()
            .and_then(material_name);
        self.folder = self
            .folder
            .iter()
            .filter_map(|name| group_name(name))
            .collect();

        for face in &mut self.faces {
            face.opacity = face.opacity.map(|opacity| opacity.min(OPAQUE_PERCENT));
        }
        self
    }

    pub fn is_default(&self) -> bool {
        self == &Self::default()
    }

    pub fn parameters(&self) -> BTreeSet<ParameterId> {
        self.density
            .iter()
            .flat_map(Expression::parameters)
            .collect()
    }

    pub fn uses_parameter(&self, parameter: ParameterId) -> bool {
        self.density
            .as_ref()
            .is_some_and(|density| density.uses(parameter))
    }

    pub fn heap_size(&self) -> usize {
        self.material.as_ref().map_or(0, String::len)
            + self.density.as_ref().map_or(0, Expression::heap_size)
            + self.name.as_ref().map_or(0, String::len)
            + size_of_val(self.folder.as_slice())
            + self.folder.iter().map(String::len).sum::<usize>()
            + size_of_val(self.faces.as_slice())
            + self
                .faces
                .iter()
                .map(|face| face.face.heap_size())
                .sum::<usize>()
    }

    pub fn face_colours(&self, solid: &Solid, splits: &FaceSplits) -> BTreeMap<FaceId, Rgb> {
        self.face_appearances(solid, splits)
            .into_iter()
            .map(|(face, coloured)| (face, coloured.colour))
            .collect()
    }

    pub fn face_opacities(&self, solid: &Solid, splits: &FaceSplits) -> BTreeMap<FaceId, u8> {
        self.face_appearances(solid, splits)
            .into_iter()
            .filter_map(|(face, coloured)| coloured.opacity.map(|opacity| (face, opacity)))
            .collect()
    }

    pub fn face_finishes(&self, solid: &Solid, splits: &FaceSplits) -> BTreeMap<FaceId, Finish> {
        self.face_appearances(solid, splits)
            .into_iter()
            .filter_map(|(face, coloured)| coloured.finish.map(|finish| (face, finish)))
            .collect()
    }

    pub fn face_appearances(
        &self,
        solid: &Solid,
        splits: &FaceSplits,
    ) -> BTreeMap<FaceId, &FaceColour> {
        let mut named: BTreeMap<FaceName, Vec<FaceId>> = BTreeMap::new();

        if !self.faces.is_empty() {
            for (id, face) in solid.faces() {
                named.entry(face.name()).or_default().push(id);
            }
        }

        let mut looks = BTreeMap::new();

        for coloured in &self.faces {
            let found: Vec<FaceId> = splits
                .names_from(coloured.face.name())
                .iter()
                .filter_map(|name| named.get(name))
                .flatten()
                .copied()
                .collect();
            if found.is_empty() {
                if let Ok(face) = coloured.face.resolve(solid) {
                    looks.insert(face, coloured);
                }
            } else {
                for face in found {
                    looks.insert(face, coloured);
                }
            }
        }
        looks
    }

    pub fn density_value(&self, values: &ParameterValues) -> Option<Result<f64, DensityError>> {
        self.density
            .as_ref()
            .map(|density| density_of(density, values))
    }

    pub fn mass_grams(
        &self,
        volume: f64,
        values: &ParameterValues,
    ) -> Option<Result<f64, DensityError>> {
        self.density_value(values).map(|density| {
            density.map(|density| volume * density * GRAMS_PER_CUBIC_MILLIMETRE_AT_UNIT_DENSITY)
        })
    }
}

pub fn nearest_opacity_step(percent: u8) -> Option<u8> {
    let distance = |step: u8| step.abs_diff(percent);
    OPACITY_STEPS
        .into_iter()
        .min_by_key(|step| distance(*step))
        .filter(|step| distance(*step) < distance(OPAQUE_PERCENT))
}

pub fn density_of(density: &Expression, values: &ParameterValues) -> Result<f64, DensityError> {
    let value = density
        .evaluate_as(Dimension::NONE, &|id| values.value(id))
        .map_err(DensityError::Evaluation)?;

    if value <= 0.0 {
        return Err(DensityError::NotAboveZero(value));
    }

    if value > MAX_DENSITY {
        return Err(DensityError::TooHigh(value));
    }
    Ok(value)
}

pub fn material_name(name: &str) -> Option<String> {
    let trimmed = name.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}
