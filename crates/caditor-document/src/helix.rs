use std::collections::BTreeSet;

use caditor_expression::{Dimension, Expression, ParameterId, Unit};
use caditor_geometry::{Plane, Point3, Ray};
use caditor_kernel::{
    END_CHANGE_TURNS, HelixEnds, HelixError, HelixPitch, HelixSpec, HelixTurn, LEAST_COIL_TURNS,
    LINEAR_RESOLUTION, MAX_COIL_TURNS, PitchStop, SpiralError, SpiralSpec, helix, spiral,
};

use crate::{
    coil::{
        self, CoilCause, CoilLength, CoilSizing, CoilSpan, CoilTurning, DEFAULT_PITCH,
        DEFAULT_TURNS,
    },
    datum::{AxisReference, PointReference},
    document::{Feature, FeatureId},
    primitive::Context,
    recompute::{CancelToken, Failure, FeatureResult, Inputs},
};

pub const HELIX_SHAPE: &str = "helix";
pub const SPIRAL_SHAPE: &str = "flat spiral";
pub const DEFAULT_END_TURNS: f64 = 1.0;
pub const DEFAULT_END_PITCH: f64 = 2.5;
pub const MAX_PITCH_ROWS: usize = 24;

#[derive(Clone, Debug, PartialEq)]
pub struct ClosedEnds {
    pub turns: Expression,
    pub pitch: Expression,
    pub change: Expression,
}

impl ClosedEnds {
    pub fn changes_by_default(&self) -> bool {
        self.change == Expression::number(END_CHANGE_TURNS)
    }
}

impl Default for ClosedEnds {
    fn default() -> Self {
        Self {
            turns: Expression::number(DEFAULT_END_TURNS),
            pitch: Expression::measure(DEFAULT_END_PITCH, Unit::Millimetre),
            change: Expression::number(END_CHANGE_TURNS),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PitchRow {
    pub turns: Expression,
    pub pitch: Expression,
}

impl PitchRow {
    pub fn new(turns: Expression, pitch: Expression) -> Self {
        Self { turns, pitch }
    }
}

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
pub enum HelixKind {
    #[default]
    Helix,
    FlatSpiral,
}

impl HelixKind {
    pub const ALL: [Self; 2] = [Self::Helix, Self::FlatSpiral];

    pub fn name(self) -> &'static str {
        match self {
            Self::Helix => "Helix",
            Self::FlatSpiral => "Flat spiral",
        }
    }

    pub fn shape(self) -> &'static str {
        match self {
            Self::Helix => HELIX_SHAPE,
            Self::FlatSpiral => SPIRAL_SHAPE,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Helix {
    pub kind: HelixKind,
    pub axis: AxisReference,
    pub reversed: bool,
    pub diameter: Expression,
    pub length: CoilLength,
    pub taper: Expression,
    pub turning: CoilTurning,
    pub start: Expression,
    pub start_point: Option<PointReference>,
    pub ends: Option<Box<ClosedEnds>>,
    pub final_pitch: Option<Expression>,
    pub pitch_table: Vec<PitchRow>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HelixResult {
    pub frame: Plane,
    pub turns: Vec<HelixTurn>,
    pub spiral: Option<SpiralSpec>,
}

impl HelixResult {
    pub fn start(&self) -> Option<Point3> {
        let first = self.turns.first()?;
        Some(first.curve().point(first.range().start()))
    }

    pub fn end(&self) -> Option<Point3> {
        let last = self.turns.last()?;
        Some(last.curve().point(last.range().end()))
    }
}

impl Helix {
    pub fn new(axis: AxisReference, diameter: Expression) -> Self {
        Self {
            kind: HelixKind::Helix,
            axis,
            reversed: false,
            diameter,
            length: CoilLength::TurnsAndPitch {
                turns: Expression::number(DEFAULT_TURNS),
                pitch: Expression::measure(DEFAULT_PITCH, Unit::Millimetre),
            },
            taper: Expression::measure(0.0, Unit::Degree),
            turning: CoilTurning::CounterClockwise,
            start: Expression::measure(0.0, Unit::Degree),
            start_point: None,
            ends: None,
            final_pitch: None,
            pitch_table: Vec::new(),
        }
    }

    pub fn flat_spiral(axis: AxisReference, inner_diameter: Expression) -> Self {
        Self {
            kind: HelixKind::FlatSpiral,
            ..Self::new(axis, inner_diameter)
        }
    }

    pub fn is_flat(&self) -> bool {
        self.kind == HelixKind::FlatSpiral
    }

    pub fn expressions(&self) -> Vec<&Expression> {
        let mut expressions = vec![&self.diameter, &self.taper, &self.start];

        expressions.extend(self.length.expressions());

        if let Some(ends) = &self.ends {
            expressions.extend([&ends.turns, &ends.pitch, &ends.change]);
        }

        expressions.extend(&self.final_pitch);

        for row in &self.pitch_table {
            expressions.extend([&row.turns, &row.pitch]);
        }
        expressions
    }

    pub fn expressions_mut(&mut self) -> Vec<&mut Expression> {
        let mut expressions = vec![&mut self.diameter, &mut self.taper, &mut self.start];

        expressions.extend(self.length.expressions_mut());

        if let Some(ends) = &mut self.ends {
            expressions.extend([&mut ends.turns, &mut ends.pitch, &mut ends.change]);
        }

        expressions.extend(&mut self.final_pitch);

        for row in &mut self.pitch_table {
            expressions.extend([&mut row.turns, &mut row.pitch]);
        }
        expressions
    }

    pub fn lengths_mut(&mut self) -> Vec<&mut Expression> {
        let mut lengths = vec![&mut self.diameter];

        lengths.extend(self.length.lengths_mut());

        if let Some(ends) = &mut self.ends {
            lengths.push(&mut ends.pitch);
        }

        lengths.extend(&mut self.final_pitch);
        lengths.extend(self.pitch_table.iter_mut().map(|row| &mut row.pitch));
        lengths
    }

    pub fn has_closed_ends(&self) -> bool {
        !self.is_flat() && self.ends.is_some()
    }

    pub fn is_progressive(&self) -> bool {
        self.final_pitch.is_some()
    }

    pub fn has_pitch_table(&self) -> bool {
        !self.pitch_table.is_empty()
    }

    pub fn parameters(&self) -> BTreeSet<ParameterId> {
        self.expressions()
            .into_iter()
            .flat_map(Expression::parameters)
            .collect()
    }

    pub fn uses_parameter(&self, parameter: ParameterId) -> bool {
        self.expressions()
            .into_iter()
            .any(|expression| expression.uses(parameter))
    }

    pub fn features(&self) -> BTreeSet<FeatureId> {
        let point = self.start_point.as_ref();
        self.axis
            .datum()
            .into_iter()
            .chain(self.axis.body())
            .chain(self.axis.sketch())
            .chain(self.axis.frame())
            .chain(point.and_then(PointReference::datum))
            .chain(point.and_then(PointReference::body))
            .chain(point.and_then(PointReference::sketch))
            .chain(point.and_then(PointReference::frame))
            .collect()
    }

    pub fn origin_features(&self) -> BTreeSet<FeatureId> {
        self.axis
            .origin_features()
            .into_iter()
            .chain(
                self.start_point
                    .iter()
                    .flat_map(PointReference::origin_features),
            )
            .collect()
    }

    pub fn heap_size(&self) -> usize {
        self.axis.heap_size()
            + self
                .start_point
                .as_ref()
                .map_or(0, PointReference::heap_size)
            + self
                .expressions()
                .into_iter()
                .map(Expression::heap_size)
                .sum::<usize>()
    }

    pub fn frame(&self, axis: Ray) -> Option<Plane> {
        let direction = if self.reversed {
            -axis.direction()
        } else {
            axis.direction()
        };
        Plane::new(axis.origin(), direction)
    }
}

fn failure(context: &Context<'_>, feature: &Feature, error: &HelixError) -> Failure {
    let name = feature.name.clone();
    match error {
        HelixError::ReachesAxis => context.error(CoilCause::HelixTaperDrawsIn { name }),

        HelixError::TooFewTurns { .. } | HelixError::TooManyTurns { .. } => {
            context.error(CoilCause::TurnsRangeOf { name })
        }

        HelixError::TaperTooSteep => context.error(CoilCause::TaperSteep { subject: name }),
        HelixError::EndTurns { .. } => context.error(CoilCause::EndTurnsRange { name }),
        HelixError::EndChange { .. } => context.error(CoilCause::EndChangeRange { name }),

        HelixError::ProgressionWithoutBody { turns, .. } => {
            context.error(CoilCause::ProgressionNeedsTurns {
                name,
                turns: *turns,
            })
        }

        HelixError::TableWithOther { other } => {
            context.error(CoilCause::PitchTableAlone { name, other })
        }

        HelixError::TableOrder { turns } => context.error(CoilCause::PitchTableOrder {
            name,
            turns: *turns,
        }),
        HelixError::TableBeyond { turns, helix } => context.error(CoilCause::PitchTableBeyond {
            name,
            turns: *turns,
            helix: *helix,
        }),

        HelixError::TableBeyondEnds { turns, body } => {
            context.error(CoilCause::PitchTableBeyondEnds {
                name,
                turns: *turns,
                body: *body,
            })
        }

        HelixError::EndsTooLong { taken, turns } => context.error(CoilCause::EndsTooLong {
            name,
            taken: *taken,
            turns: *turns,
        }),
        HelixError::TooLarge => context.error(CoilCause::TooFar { name }),

        HelixError::NonFinite
        | HelixError::NoRadius
        | HelixError::NoPitch
        | HelixError::Geometry(_) => {
            log::warn!("{name} could not be built: {error}");
            context.error(CoilCause::Unbuildable { name, helix: true })
        }
    }
}

fn spiral_failure(context: &Context<'_>, feature: &Feature, error: &SpiralError) -> Failure {
    let name = feature.name.clone();
    match error {
        SpiralError::TooFewTurns { .. } | SpiralError::TooManyTurns { .. } => {
            context.error(CoilCause::TurnsRangeOf { name })
        }

        SpiralError::TooLarge => context.error(CoilCause::TooFar { name }),
        SpiralError::TableWithFinalPitch => context.error(CoilCause::PitchTableAlone {
            name,
            other: "a final pitch",
        }),
        SpiralError::TableOrder { turns } => context.error(CoilCause::PitchTableOrder {
            name,
            turns: *turns,
        }),
        SpiralError::TableBeyond { turns, spiral } => context.error(CoilCause::PitchTableBeyond {
            name,
            turns: *turns,
            helix: *spiral,
        }),

        SpiralError::NonFinite
        | SpiralError::NoRadius
        | SpiralError::NoPitch
        | SpiralError::Unfitted
        | SpiralError::Geometry(_) => {
            log::warn!("{name} could not be built: {error}");
            context.error(CoilCause::SpiralUnbuildable { name })
        }
    }
}

pub fn span_with_pitch(sizing: CoilSizing, span: CoilSpan, plan: HelixPitch) -> CoilSpan {
    match sizing {
        CoilSizing::TurnsAndPitch => CoilSpan {
            height: plan.height(span.pitch, span.turns),
            ..span
        },
        CoilSizing::HeightAndTurns => CoilSpan {
            pitch: plan.pitch_for(span.height, span.turns),
            ..span
        },
        CoilSizing::HeightAndPitch => CoilSpan {
            turns: plan.turns_for(span.height, span.pitch),
            ..span
        },
    }
}

fn closed_ends(context: &Context<'_>, definition: &Helix) -> Result<Option<HelixEnds>, Failure> {
    let Some(ends) = &definition.ends else {
        return Ok(None);
    };
    let turns = context.value_as(&ends.turns, "end turns", Dimension::NONE)?;
    let pitch = context.size(&ends.pitch, "end pitch")?;
    let change = context.value_as(&ends.change, "end change", Dimension::NONE)?;
    Ok(Some(HelixEnds {
        turns,
        pitch,
        change,
    }))
}

fn pitch_plan(
    context: &Context<'_>,
    feature: &Feature,
    definition: &Helix,
) -> Result<HelixPitch, Failure> {
    let final_pitch = definition
        .final_pitch
        .as_ref()
        .map(|pitch| context.size(pitch, "final pitch"))
        .transpose()?;

    if definition.pitch_table.len() > MAX_PITCH_ROWS {
        return Err(context.error(CoilCause::PitchTableLong {
            name: feature.name.clone(),
            rows: definition.pitch_table.len(),
        }));
    }

    let table = definition
        .pitch_table
        .iter()
        .map(|row| {
            Ok(PitchStop {
                turns: context.value_as(&row.turns, "table turn", Dimension::NONE)?,
                pitch: context.size(&row.pitch, "table pitch")?,
            })
        })
        .collect::<Result<Vec<_>, Failure>>()?;
    let ends = if definition.is_flat() {
        None
    } else {
        closed_ends(context, definition)?
    };
    Ok(HelixPitch {
        ends,
        final_pitch,
        table,
    })
}

fn helix_span(
    context: &Context<'_>,
    feature: &Feature,
    length: &CoilLength,
    plan: HelixPitch,
) -> Result<CoilSpan, Failure> {
    if plan == HelixPitch::default() {
        return coil::span(context, length);
    }

    let name = || feature.name.clone();
    let fills = |height: f64| {
        if !plan.table.is_empty() {
            return CoilCause::PitchTableFillsHeight {
                name: name(),
                height,
            };
        }
        match plan.ends {
            Some(_) => CoilCause::EndsFillHeight {
                name: name(),
                height,
            },
            None => CoilCause::FinalPitchFillsHeight {
                name: name(),
                height,
                final_pitch: plan.final_pitch.unwrap_or_default(),
            },
        }
    };
    match length {
        CoilLength::TurnsAndPitch { .. } => {
            let span = coil::span(context, length)?;
            Ok(CoilSpan {
                height: plan.height(span.pitch, span.turns),
                ..span
            })
        }

        CoilLength::HeightAndTurns { height, turns } => {
            let height = context.size(height, "height")?;
            let turns = coil::number(context, turns, "turns")?;
            let taken = plan.turns_taken();

            if turns < taken {
                return Err(context.error(CoilCause::EndsTooLong {
                    name: name(),
                    taken,
                    turns,
                }));
            }

            let pitch = plan.pitch_for(height, turns);

            if !pitch.is_finite() || pitch <= LINEAR_RESOLUTION {
                return Err(context.error(fills(height)));
            }
            Ok(CoilSpan {
                height,
                pitch,
                turns,
            })
        }

        CoilLength::HeightAndPitch { height, pitch } => {
            let height = context.size(height, "height")?;
            let pitch = context.size(pitch, "pitch")?;

            let turns = plan.turns_for(height, pitch);

            if plan.ends.is_some() && turns < plan.turns_taken() {
                return Err(context.error(CoilCause::EndsFillHeight {
                    name: name(),
                    height,
                }));
            }

            if !(LEAST_COIL_TURNS..=MAX_COIL_TURNS).contains(&turns) {
                return Err(context.error(CoilCause::HeightPitchTurns {
                    shape: HELIX_SHAPE.to_owned(),
                    height,
                    pitch,
                    turns,
                }));
            }
            Ok(CoilSpan {
                height,
                pitch,
                turns,
            })
        }
    }
}

fn outward(
    context: &Context<'_>,
    feature: &Feature,
    inner: f64,
    outer: &Expression,
) -> Result<f64, Failure> {
    let outer = context.size(outer, "outer diameter")?;

    if outer <= inner + 2.0 * LINEAR_RESOLUTION {
        return Err(context.error(CoilCause::OuterWithinInner {
            name: feature.name.clone(),
        }));
    }
    Ok(0.5 * (outer - inner))
}

pub(crate) fn spiral_span(
    context: &Context<'_>,
    feature: &Feature,
    inner: f64,
    length: &CoilLength,
    plan: &HelixPitch,
) -> Result<CoilSpan, Failure> {
    match length {
        CoilLength::TurnsAndPitch { .. } => coil::span(context, length),

        CoilLength::HeightAndTurns { height, turns } => {
            let width = outward(context, feature, inner, height)?;
            let turns = coil::number(context, turns, "turns")?;

            let pitch = plan.pitch_for(width, turns);

            if (!pitch.is_finite() || pitch <= LINEAR_RESOLUTION)
                && (plan.final_pitch.is_some() || !plan.table.is_empty())
            {
                return Err(context.error(if plan.table.is_empty() {
                    CoilCause::SpiralFinalPitchFillsWidth {
                        name: feature.name.clone(),
                        width,
                        final_pitch: plan.final_pitch.unwrap_or_default(),
                    }
                } else {
                    CoilCause::SpiralTableFillsWidth {
                        name: feature.name.clone(),
                        width,
                    }
                }));
            }
            Ok(CoilSpan {
                height: width,
                pitch,
                turns,
            })
        }

        CoilLength::HeightAndPitch { height, pitch } => {
            let width = outward(context, feature, inner, height)?;
            let pitch = context.size(pitch, "pitch")?;

            let turns = plan.turns_for(width, pitch);

            if !(LEAST_COIL_TURNS..=MAX_COIL_TURNS).contains(&turns) {
                return Err(context.error(CoilCause::OuterPitchTurns {
                    name: feature.name.clone(),
                    width,
                    pitch,
                    turns,
                }));
            }
            Ok(CoilSpan {
                height: width,
                pitch,
                turns,
            })
        }
    }
}

pub(crate) fn evaluate(
    feature: &Feature,
    definition: &Helix,
    inputs: &Inputs<'_>,
    cancel: &CancelToken,
) -> Result<FeatureResult, Failure> {
    if definition.is_flat() {
        return evaluate_spiral(feature, definition, inputs, cancel);
    }

    let context = Context::new(feature, inputs, HELIX_SHAPE);
    let diameter = context.size(&definition.diameter, "diameter")?;
    let plan = pitch_plan(&context, feature, definition)?;

    let span = helix_span(&context, feature, &definition.length, plan.clone())?;
    let taper = coil::taper(&context, &definition.taper)?;
    let frame = frame_of(&context, feature, definition)?;
    let start = start_angle(&context, feature, definition, &frame)?;

    if cancel.is_cancelled() {
        return Err(Failure::Cancelled);
    }

    let spec = HelixSpec {
        frame,
        radius: 0.5 * diameter,
        pitch: span.pitch,
        turns: span.turns,
        taper,
        hand: definition.turning.hand(),
        start_angle: start,
        ends: plan.ends,
        final_pitch: plan.final_pitch,
        table: plan.table,
    };
    let turns = helix(&spec).map_err(|error| failure(&context, feature, &error))?;
    Ok(FeatureResult::Helix(HelixResult {
        frame,
        turns,
        spiral: None,
    }))
}

fn evaluate_spiral(
    feature: &Feature,
    definition: &Helix,
    inputs: &Inputs<'_>,
    cancel: &CancelToken,
) -> Result<FeatureResult, Failure> {
    let context = Context::new(feature, inputs, SPIRAL_SHAPE);
    let diameter = context.size(&definition.diameter, "inner diameter")?;
    let plan = pitch_plan(&context, feature, definition)?;

    let span = spiral_span(&context, feature, diameter, &definition.length, &plan)?;
    let frame = frame_of(&context, feature, definition)?;
    let start = start_angle(&context, feature, definition, &frame)?;

    if cancel.is_cancelled() {
        return Err(Failure::Cancelled);
    }

    let spec = SpiralSpec {
        frame,
        radius: 0.5 * diameter,
        pitch: span.pitch,
        turns: span.turns,
        hand: definition.turning.hand(),
        start_angle: start,
        final_pitch: plan.final_pitch,
        table: plan.table,
    };
    let turns = spiral(&spec).map_err(|error| spiral_failure(&context, feature, &error))?;
    Ok(FeatureResult::Helix(HelixResult {
        frame,
        turns,
        spiral: Some(spec),
    }))
}

fn frame_of(
    context: &Context<'_>,
    feature: &Feature,
    definition: &Helix,
) -> Result<Plane, Failure> {
    let axis = context.resolver().axis(&definition.axis)?;
    definition.frame(axis).ok_or_else(|| {
        context.error(CoilCause::NoDirection {
            name: feature.name.clone(),
        })
    })
}

fn start_angle(
    context: &Context<'_>,
    feature: &Feature,
    definition: &Helix,
    frame: &Plane,
) -> Result<f64, Failure> {
    let Some(reference) = &definition.start_point else {
        let typed = context.value_as(&definition.start, "start angle", Dimension::ANGLE)?;

        return Ok(typed.to_radians());
    };
    let point = context.resolver().point(reference)?;
    let around = frame.to_local(point);

    if around.length() <= LINEAR_RESOLUTION {
        return Err(context.error(CoilCause::StartOnAxis {
            name: feature.name.clone(),
        }));
    }
    Ok(around.y.atan2(around.x))
}
