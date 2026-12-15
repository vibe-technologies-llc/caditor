use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use caditor_expression::{
    BinaryOperator, Dimension, EvalError, Expression, ParameterId, Quantity, Unit, format_number,
};
use caditor_geometry::{Point2, Point3, Similarity, Vector3};
use caditor_kernel::HiddenLineView;
use caditor_sketch::{Constraint, Entity};

use crate::{
    attachment::SketchFeature,
    blend::ChamferForm,
    configurations::{Configurations, ConfiguredValue, Setting},
    datum::{
        AxisReference, Datum, DatumAxis, DatumFrame, DatumPlane, DatumPoint, PlaneReference,
        PlaneThrough, PointBy, PointReference, PrincipalAxis, PrincipalGeometry, PrincipalPlane,
    },
    document::{Document, Feature, FeatureId, FeatureKind},
    drawings::{
        AxisPlace, DetailParent, DrawingId, DrawnView, SectionExtent, SectionView, ViewCrop,
    },
    edit::{Edit, Transaction},
    hole::{HoleDepth, HoleShape, HoleStyle},
    mate::{AngleSides, AxisMate, FaceAxisMate, Mate, MatePair, PointMate, PointTarget},
    movement::{MoveAxis, Pivot, TurnCentre},
    pattern::PatternKind,
    primitive::SizeRule,
    projection::ProjectionSource,
    recompute::Evaluation,
    reference_image::ImagePlane,
    scaling::{MAX_SCALE_FACTOR, MIN_SCALE_FACTOR},
    solid::{
        Extrude, ExtrudeEnd, ExtrudeExtent, Revolve, RevolveAxis, RevolveExtent, SolidFeature,
        SolidStart,
    },
    thread::ThreadLength,
    values::{ParameterValues, evaluation_order},
};

const CENTRE_TOLERANCE: f64 = 1e-9;
const AGREEMENT: f64 = 1e-9;
const SCALED_ORIGIN: &str = "Origin, scaled";
const SCALED_FRAME: &str = "Axes and planes, scaled";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScaledValues {
    #[default]
    Plain,
    AndParameters,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModelScale {
    pub factor: f64,
    pub centre: Point3,
    pub values: ScaledValues,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScaleSummary {
    pub sketches: usize,
    pub features: usize,
    pub parameters: usize,
    pub kept: Vec<String>,
    pub cleared_standards: Vec<String>,
    pub threads: Vec<String>,
    pub moved: Vec<DisplacedFeature>,
    pub datums: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplacedFeature {
    pub feature: FeatureId,
    pub name: String,
    pub geometry: Vec<PrincipalGeometry>,
    projects: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScaledModel {
    pub transaction: Transaction,
    pub summary: ScaleSummary,
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum ModelScaleError {
    #[error("The factor must be more than zero, and {} is not.", format_number(*.0))]
    FactorNotPositive(f64),
    #[error(
        "The factor {} is outside what caditor can model, from {} to {}.",
        format_number(*.0),
        format_number(MIN_SCALE_FACTOR),
        format_number(MAX_SCALE_FACTOR)
    )]
    FactorOutOfRange(f64),
    #[error("A factor of 1 leaves the model as it is.")]
    FactorIsOne,
    #[error("The centre is not a usable point.")]
    CentreNotUsable,
    #[error("A value of {name} would grow too long to store once scaled.")]
    TooLong { name: String },
}

impl ModelScaleError {
    pub fn remedy(&self) -> String {
        match self {
            Self::FactorNotPositive(_) | Self::FactorOutOfRange(_) | Self::FactorIsOne => {
                "Enter a factor above zero, such as 2 to double the size or 25.4 for a part drawn \
                 in inches."
                    .to_owned()
            }

            Self::CentreNotUsable => "Choose the origin or another point.".to_owned(),

            Self::TooLong { name } => {
                format!("Shorten the expressions of {name}, or scale only plain values.")
            }
        }
    }
}

impl Document {
    pub fn scaled(&self, scale: &ModelScale) -> Result<ScaledModel, ModelScaleError> {
        self.scaled_seeing(scale, SeenFrames::default())
    }

    pub fn scaled_in(
        &self,
        scale: &ModelScale,
        evaluation: &Evaluation,
    ) -> Result<ScaledModel, ModelScaleError> {
        let section_normals = self
            .drawings()
            .drawings
            .iter()
            .flat_map(|drawing| {
                drawing
                    .sections
                    .iter()
                    .map(move |section| (drawing.id, section))
            })
            .filter_map(|(drawing, section)| {
                let reference = section.reference(self, evaluation).ok()?;
                Some(((drawing, section.letter), reference.normal()))
            })
            .collect();
        let auxiliary_looks = self
            .drawings()
            .drawings
            .iter()
            .flat_map(|drawing| {
                drawing
                    .auxiliaries
                    .iter()
                    .map(move |auxiliary| (drawing.id, auxiliary))
            })
            .filter_map(|(drawing, auxiliary)| {
                let resolved = auxiliary.resolve(self, evaluation).ok()?;
                Some(((drawing, auxiliary.letter), resolved.look_and_up(auxiliary)))
            })
            .collect();
        self.scaled_seeing(
            scale,
            SeenFrames {
                section_normals,
                auxiliary_looks,
            },
        )
    }

    fn scaled_seeing(
        &self,
        scale: &ModelScale,
        seen: SeenFrames,
    ) -> Result<ScaledModel, ModelScaleError> {
        let factor = scale.factor;

        if !factor.is_finite() || factor <= 0.0 {
            return Err(ModelScaleError::FactorNotPositive(factor));
        }

        if !(MIN_SCALE_FACTOR..=MAX_SCALE_FACTOR).contains(&factor) {
            return Err(ModelScaleError::FactorOutOfRange(factor));
        }

        if factor == 1.0 {
            return Err(ModelScaleError::FactorIsOne);
        }

        let similarity = Similarity::scaling(scale.centre, factor)
            .filter(|_| scale.centre.is_finite())
            .ok_or(ModelScaleError::CentreNotUsable)?;
        let shift = similarity.apply_point(Point3::ZERO);
        let displaced = self.displaced_by_scale(scale.centre);

        let placed = placed_datums(self, &displaced, shift);
        let mut rescaler = Rescaler {
            factor,
            centre: scale.centre,
            shift,
            similarity,
            datums: placed.datums,
            seen,
            values: scale.values,
            old: ParameterValues::evaluate(self),
            scaled: BTreeMap::new(),
            new: BTreeMap::new(),
            summary: ScaleSummary::default(),
        };
        let mut edits = placed.edits;

        edits.extend(rescaler.parameters(self)?);

        for feature in self.features() {
            let changed = match &feature.kind {
                FeatureKind::Sketch(sketch) => rescaler.sketch(feature, sketch)?,
                _ => rescaler.feature(feature)?,
            };

            match (&feature.kind, changed.is_empty()) {
                (_, true) => {}
                (FeatureKind::Sketch(_), false) => rescaler.summary.sketches += 1,
                (_, false) => rescaler.summary.features += 1,
            }

            edits.extend(changed);
        }

        edits.extend(rescaler.views(self));
        edits.extend(rescaler.drawings(self)?);
        edits.extend(rescaler.configurations(self)?);
        rescaler.summary.moved = displaced;
        rescaler.summary.datums = placed.names;
        Ok(ScaledModel {
            transaction: Transaction::new(
                format!("Scale model by {}", format_number(factor)),
                edits,
            ),
            summary: rescaler.summary,
        })
    }

    pub fn displaced_by_scale(&self, centre: Point3) -> Vec<DisplacedFeature> {
        self.features()
            .filter_map(|feature| {
                let used = !self.dependents_of(&[feature.id()]).is_empty();
                let geometry = displaced_geometry(&feature.kind, centre, used);
                (!geometry.is_empty()).then(|| DisplacedFeature {
                    feature: feature.id(),
                    name: feature.name.clone(),
                    geometry,
                    projects: feature.kind.sketch().is_some(),
                })
            })
            .collect()
    }
}

#[derive(Default)]
struct SeenFrames {
    section_normals: BTreeMap<(DrawingId, char), Vector3>,
    auxiliary_looks: BTreeMap<(DrawingId, char), (Vector3, Vector3)>,
}

struct Rescaler {
    factor: f64,
    centre: Point3,
    shift: Vector3,
    similarity: Similarity,
    datums: ScaledDatums,
    seen: SeenFrames,
    values: ScaledValues,
    old: ParameterValues,
    scaled: BTreeMap<ParameterId, i8>,
    new: BTreeMap<ParameterId, Quantity>,
    summary: ScaleSummary,
}

impl Rescaler {
    fn times(&self, power: i8) -> f64 {
        self.factor.powi(i32::from(power))
    }

    fn new_value(&self, id: ParameterId) -> Result<Quantity, EvalError> {
        self.new
            .get(&id)
            .copied()
            .map_or_else(|| self.old.value(id), Ok)
    }

    fn parameters(&mut self, document: &Document) -> Result<Vec<Edit>, ModelScaleError> {
        let mut edits = Vec::new();

        for id in evaluation_order(document) {
            let Some(parameter) = document.parameter(id) else {
                continue;
            };
            let Ok(old) = self.old.value(id) else {
                continue;
            };
            let power = old.dimension.length_power();

            let rewritten = match self.values {
                ScaledValues::AndParameters => true,

                ScaledValues::Plain => {
                    parameter.owner.is_some()
                        && power != 0
                        && parameter.expression.parameters().is_empty()
                }
            };

            if !rewritten {
                continue;
            }

            if power != 0 {
                self.scaled.insert(id, power);
            }

            let expression = self.rewritten(&parameter.expression, power, &parameter.name)?;

            if let Ok(value) = expression.evaluate(&|used| self.new_value(used)) {
                self.new.insert(id, value);
            }

            if expression != parameter.expression {
                self.summary.parameters += 1;
                edits.push(Edit::SetParameterExpression { id, expression });
            }
        }
        Ok(edits)
    }

    fn configurations(&self, document: &Document) -> Result<Option<Edit>, ModelScaleError> {
        let mut table = Configurations::clone(document.configurations());
        let mut changed = false;

        for row in &mut table.rows {
            if table.active == Some(row.id) {
                continue;
            }

            for (value, setting) in &mut row.settings {
                let (ConfiguredValue::Parameter(id), Setting::Expression(expression)) =
                    (value, &mut *setting)
                else {
                    continue;
                };
                let (Some(parameter), Ok(old)) = (document.parameter(*id), self.old.value(*id))
                else {
                    continue;
                };
                let power = old.dimension.length_power();

                let rewritten = match self.values {
                    ScaledValues::AndParameters => true,

                    ScaledValues::Plain => {
                        parameter.owner.is_some()
                            && power != 0
                            && expression.parameters().is_empty()
                    }
                };

                if !rewritten {
                    continue;
                }

                let scaled = self.rewritten(expression, power, &parameter.name)?;

                if scaled != *expression {
                    *expression = scaled;
                    changed = true;
                }
            }
        }
        Ok(changed.then(|| Edit::SetConfigurations {
            configurations: Box::new(table),
        }))
    }

    fn rewritten(
        &self,
        expression: &Expression,
        power: i8,
        name: &str,
    ) -> Result<Expression, ModelScaleError> {
        let old = self.old.evaluate_expression(expression).ok();
        let candidate = normalized(
            expression.with_lengths_scaled(self.factor, power, &|id| self.old.value(id)),
            name,
        )?;

        if self.agrees(&candidate, old, power) {
            return Ok(candidate);
        }

        let mut exact = expression.clone();

        for id in expression.parameters() {
            if let Some(used) = self.scaled.get(&id) {
                let unscaled = Expression::binary(
                    BinaryOperator::Divide,
                    Expression::Parameter(id),
                    Expression::number(self.times(*used)),
                );

                exact = exact.inlining(id, &unscaled).map_err(|_| too_long(name))?;
            }
        }

        if power != 0 {
            exact = exact.times_number(self.times(power));
        }
        normalized(exact, name)
    }

    fn agrees(&self, candidate: &Expression, old: Option<Quantity>, power: i8) -> bool {
        let Some(old) = old else {
            return true;
        };
        let expected = old.value * self.times(power);
        candidate
            .evaluate(&|id| self.new_value(id))
            .is_ok_and(|new| {
                new.dimension == old.dimension
                    && (new.value - expected).abs() <= AGREEMENT * expected.abs().max(1.0)
            })
    }

    fn follows_others(&self, expression: &Expression) -> bool {
        self.values == ScaledValues::Plain
            && expression
                .parameters()
                .iter()
                .any(|id| !self.scaled.contains_key(id))
    }

    fn keep(&mut self, name: &str) {
        if !self.summary.kept.iter().any(|kept| kept == name) {
            self.summary.kept.push(name.to_owned());
        }
    }

    fn placed(
        &mut self,
        expression: &mut Expression,
        shift: f64,
        name: &str,
    ) -> Result<(), ModelScaleError> {
        if self.follows_others(expression) {
            self.keep(name);
            return Ok(());
        }

        let scaled = self.rewritten(expression, 1, name)?;

        *expression = shifted(scaled, shift, name)?;
        Ok(())
    }

    fn length(&mut self, expression: &mut Expression, name: &str) -> Result<(), ModelScaleError> {
        self.placed(expression, 0.0, name)
    }

    fn lengths<'a>(
        &mut self,
        expressions: impl IntoIterator<Item = &'a mut Expression>,
        name: &str,
    ) -> Result<(), ModelScaleError> {
        for expression in expressions {
            self.length(expression, name)?;
        }
        Ok(())
    }

    fn sketch(
        &mut self,
        feature: &Feature,
        definition: &SketchFeature,
    ) -> Result<Vec<Edit>, ModelScaleError> {
        let id = feature.id();
        let sketch = &definition.sketch;
        let mut edits = Vec::new();
        let plane = sketch.plane().mapped(&self.similarity);

        if plane != sketch.plane() {
            edits.push(Edit::SetSketchPlacement {
                feature: id,
                plane,
                attachment: definition.attachment.clone(),
            });
        }

        for (entity, held) in sketch.entities() {
            let scaled = match held {
                Entity::Point(point) => Entity::Point(*point * self.factor),
                Entity::Circle { center, radius } => Entity::Circle {
                    center: *center,
                    radius: radius * self.factor,
                },
                Entity::Ellipse {
                    center,
                    major,
                    minor_radius,
                } => Entity::Ellipse {
                    center: *center,
                    major: *major,
                    minor_radius: minor_radius * self.factor,
                },
                Entity::EllipticalArc {
                    center,
                    major,
                    minor_radius,
                    start,
                    end,
                } => Entity::EllipticalArc {
                    center: *center,
                    major: *major,
                    minor_radius: minor_radius * self.factor,
                    start: *start,
                    end: *end,
                },
                Entity::Line { .. } | Entity::Arc { .. } | Entity::Spline { .. } => continue,
            };

            if scaled != *held {
                edits.push(Edit::SetSketchEntity {
                    feature: id,
                    id: entity,
                    entity: scaled,
                });
            }
        }

        for (text, held) in sketch.texts() {
            let mut scaled = held.clone();

            self.length(&mut scaled.height, &feature.name)?;

            if scaled != *held {
                edits.push(Edit::SetSketchText {
                    feature: id,
                    id: text,
                    text: scaled,
                });
            }
        }

        for (gear, held) in sketch.gears() {
            let mut scaled = held.clone();

            self.length(&mut scaled.module, &feature.name)?;
            self.length(&mut scaled.root_fillet, &feature.name)?;
            self.length(&mut scaled.bore, &feature.name)?;
            self.length(&mut scaled.backlash, &feature.name)?;

            if scaled != *held {
                edits.push(Edit::SetSketchGear {
                    feature: id,
                    id: gear,
                    gear: scaled,
                });
            }
        }

        for (constraint, held) in sketch.constraints() {
            let label = sketch
                .label_offset(constraint)
                .map(|offset| offset * self.factor);

            if let Constraint::Fix { point, at } = held {
                edits.push(Edit::RemoveSketchConstraint {
                    feature: id,
                    id: constraint,
                });
                edits.push(Edit::AddSketchConstraint {
                    feature: id,
                    id: constraint,
                    constraint: Constraint::Fix {
                        point: *point,
                        at: *at * self.factor,
                    },
                    inactive: !sketch.is_active(constraint),
                    label,
                });
                continue;
            }

            if let Some(value) = held.dimension()
                && held.dimension_kind() == Some(Dimension::LENGTH)
            {
                let mut scaled = value.clone();

                self.length(&mut scaled, &feature.name)?;

                if scaled != *value {
                    edits.push(Edit::SetDimension {
                        feature: id,
                        constraint,
                        value: scaled,
                    });
                }
            }

            if label.is_some() {
                edits.push(Edit::SetSketchLabel {
                    feature: id,
                    id: constraint,
                    offset: label,
                });
            }
        }

        for (entity, source) in &definition.projections {
            let scaled = match source {
                ProjectionSource::DatumPlane { datum, reach } => ProjectionSource::DatumPlane {
                    datum: *datum,
                    reach: reach * self.factor,
                },
                ProjectionSource::FramePlane {
                    frame,
                    plane,
                    reach,
                } => ProjectionSource::FramePlane {
                    frame: *frame,
                    plane: *plane,
                    reach: reach * self.factor,
                },

                ProjectionSource::PrincipalPlane { plane, reach } => {
                    match self.datums.planes.get(plane) {
                        Some(datum) => ProjectionSource::DatumPlane {
                            datum: *datum,
                            reach: reach * self.factor,
                        },
                        None => ProjectionSource::PrincipalPlane {
                            plane: *plane,
                            reach: reach * self.factor,
                        },
                    }
                }

                ProjectionSource::DatumAxis { datum, reach } => ProjectionSource::DatumAxis {
                    datum: *datum,
                    reach: reach * self.factor,
                },
                ProjectionSource::FrameAxis { frame, axis, reach } => ProjectionSource::FrameAxis {
                    frame: *frame,
                    axis: *axis,
                    reach: reach * self.factor,
                },

                ProjectionSource::PrincipalAxis { axis, reach } => {
                    match self.datums.axes.get(axis) {
                        Some(datum) => ProjectionSource::DatumAxis {
                            datum: *datum,
                            reach: reach * self.factor,
                        },
                        None => ProjectionSource::PrincipalAxis {
                            axis: *axis,
                            reach: reach * self.factor,
                        },
                    }
                }

                ProjectionSource::Origin => match self.datums.origin {
                    Some(datum) => ProjectionSource::DatumPoint { datum },
                    None => continue,
                },
                ProjectionSource::Edge { .. }
                | ProjectionSource::Vertex { .. }
                | ProjectionSource::SketchEntity { .. }
                | ProjectionSource::Section { .. }
                | ProjectionSource::BodyOutline { .. }
                | ProjectionSource::DatumPoint { .. }
                | ProjectionSource::Midway(_) => continue,
            };

            edits.push(Edit::SetSketchProjection {
                feature: id,
                id: *entity,
                source: Some(scaled),
            });
        }
        Ok(edits)
    }

    fn feature(&mut self, feature: &Feature) -> Result<Vec<Edit>, ModelScaleError> {
        let name = feature.name.as_str();
        let mut kind = feature.kind.clone();

        match &mut kind {
            FeatureKind::Solid(SolidFeature::Extrude(extrude)) => {
                match &mut extrude.extent {
                    ExtrudeExtent::Symmetric { distance } => self.length(distance, name)?,
                    ExtrudeExtent::OneSide { end, .. } => self.end(end, name)?,

                    ExtrudeExtent::TwoSides { forward, backward } => {
                        self.end(forward, name)?;
                        self.end(backward, name)?;
                    }
                }

                self.start(&mut extrude.start, name)?;

                if let Some(wall) = &mut extrude.wall {
                    self.length(&mut wall.thickness, name)?;
                }
            }

            FeatureKind::Solid(SolidFeature::Revolve(revolve)) => {
                self.start(&mut revolve.start, name)?;

                if let Some(wall) = &mut revolve.wall {
                    self.length(&mut wall.thickness, name)?;
                }
            }

            FeatureKind::Solid(SolidFeature::Sweep(_)) | FeatureKind::Loft(_) => {}

            FeatureKind::Pipe(pipe) => {
                for length in pipe.expressions_mut() {
                    self.length(length, name)?;
                }
            }

            FeatureKind::Coil(coil) => {
                for length in coil.lengths_mut() {
                    self.length(length, name)?;
                }
            }

            FeatureKind::Helix(helix) => {
                for length in helix.lengths_mut() {
                    self.length(length, name)?;
                }
            }

            FeatureKind::Rib(rib) => self.length(&mut rib.thickness, name)?,

            FeatureKind::Blend(blend) => {
                self.length(&mut blend.size, name)?;

                if let ChamferForm::TwoDistances { second } = &mut blend.form {
                    self.length(second, name)?;
                }
            }

            FeatureKind::Shell(shell) => {
                for thickness in shell.expressions_mut() {
                    self.length(thickness, name)?;
                }
            }

            FeatureKind::OffsetFace(offset) => self.length(&mut offset.distance, name)?,
            FeatureKind::Emboss(emboss) => self.length(&mut emboss.depth, name)?,
            FeatureKind::MoveFace(moving) => self.length(&mut moving.distance, name)?,

            FeatureKind::Mate(mate) => {
                for distance in mate.lengths_mut() {
                    self.length(distance, name)?;
                }
            }

            FeatureKind::Thread(thread) => {
                if let ThreadLength::Depth(depth) = &mut thread.length {
                    self.length(depth, name)?;
                }

                self.summary.threads.push(name.to_owned());
            }

            FeatureKind::Primitive(primitive) => {
                let rules = primitive.shape.rules();

                for (size, rule) in primitive.shape.sizes_mut().into_iter().zip(rules) {
                    if rule != SizeRule::Sides {
                        self.length(size, name)?;
                    }
                }

                let shifts = match &primitive.plane {
                    PlaneReference::Principal(plane)
                        if holds(PrincipalGeometry::Plane(*plane), self.centre) =>
                    {
                        let plane = plane.plane();
                        [
                            self.shift.dot(plane.x_axis()),
                            self.shift.dot(plane.y_axis()),
                        ]
                    }

                    PlaneReference::Principal(_)
                    | PlaneReference::Datum(_)
                    | PlaneReference::Face(_)
                    | PlaneReference::Frame { .. } => [0.0; 2],
                };

                for (at, shift) in primitive.at.iter_mut().zip(shifts) {
                    self.placed(at, shift, name)?;
                }
            }

            FeatureKind::ReferenceImage(image) => {
                self.length(image.size.expression_mut(), name)?;

                let shifts = match &image.plane {
                    ImagePlane::Reference(PlaneReference::Principal(plane))
                        if holds(PrincipalGeometry::Plane(*plane), self.centre) =>
                    {
                        let plane = plane.plane();
                        [
                            self.shift.dot(plane.x_axis()),
                            self.shift.dot(plane.y_axis()),
                        ]
                    }

                    ImagePlane::Reference(_) | ImagePlane::Sketch(_) => [0.0; 2],
                };

                for (at, shift) in image.at.iter_mut().zip(shifts) {
                    self.placed(at, shift, name)?;
                }
            }

            FeatureKind::Move(movement) => {
                let turned_about_origin =
                    matches!(movement.about, TurnCentre::Origin) && movement.frame.is_none();
                let shift = if turned_about_origin {
                    movement
                        .placement(&self.old, Pivot::Point(Point3::ZERO), None)
                        .map_or(Vector3::ZERO, |placement| {
                            self.shift - placement.apply_vector(self.shift)
                        })
                } else {
                    Vector3::ZERO
                };

                for axis in MoveAxis::ALL {
                    let along = *axis.of(&shift.to_array());

                    self.placed(axis.of_mut(&mut movement.offset), along, name)?;
                }
            }

            FeatureKind::Scale(scale) => {
                let shift = match scale.frame {
                    Some(_) => Vector3::ZERO,
                    None => self.shift,
                };

                for axis in MoveAxis::ALL {
                    let along = *axis.of(&shift.to_array());

                    self.placed(axis.of_mut(&mut scale.center), along, name)?;
                }
            }

            FeatureKind::Hole(hole) => {
                let before = hole.clone();

                self.length(&mut hole.diameter, name)?;
                self.lengths(hole.depth.expressions_mut(), name)?;

                match &mut hole.style {
                    HoleStyle::Plain => {}

                    HoleStyle::Counterbore { diameter, depth } => {
                        self.lengths([diameter, depth], name)?;
                    }

                    HoleStyle::Countersink { diameter, .. } => self.length(diameter, name)?,

                    HoleStyle::Stepped(steps) => {
                        for step in steps {
                            self.lengths([&mut step.diameter, &mut step.depth], name)?;
                        }
                    }
                }

                if let HoleShape::Slot { length, .. } = &mut hole.shape {
                    self.length(length, name)?;
                }

                if let Some(depth) = &mut hole.thread.depth {
                    self.length(depth, name)?;
                }

                if hole.standard.is_some() && hole.diameter != before.diameter {
                    hole.standard = None;
                    self.summary.cleared_standards.push(name.to_owned());
                }
            }

            FeatureKind::Pattern(pattern) => match &mut pattern.kind {
                PatternKind::Linear { first, second } => {
                    self.length(&mut first.spacing, name)?;

                    if let Some(second) = second {
                        self.length(&mut second.spacing, name)?;
                    }
                }

                PatternKind::Curve(curve) => self.length(&mut curve.spacing, name)?,
                PatternKind::Circular(_) | PatternKind::Points(_) => {}
            },
            FeatureKind::Datum(datum) => self.datum(datum, name)?,

            FeatureKind::Import(import) => {
                let shift = match import.placement.frame {
                    Some(_) => Vector3::ZERO,
                    None => self.shift,
                };

                for axis in MoveAxis::ALL {
                    let along = *axis.of(&shift.to_array());

                    self.placed(axis.of_mut(&mut import.placement.offset), along, name)?;
                }

                let scale = &mut import.placement.scale;
                if self.follows_others(scale) {
                    self.keep(name);
                } else {
                    let multiplied = match scale {
                        Expression::Number(value) => Expression::Number(*value * self.factor),
                        _ => scale.clone().times_number(self.factor),
                    };

                    *scale = normalized(multiplied, name)?;
                }
            }

            FeatureKind::Sketch(_)
            | FeatureKind::Combine(_)
            | FeatureKind::Mirror(_)
            | FeatureKind::Split(_)
            | FeatureKind::SplitFace(_)
            | FeatureKind::DeleteFace(_)
            | FeatureKind::Draft(_)
            | FeatureKind::ReplaceFace(_)
            | FeatureKind::Remove(_)
            | FeatureKind::Measurement(_) => {}
        }

        self.retarget(&mut kind);
        Ok(if kind == feature.kind {
            Vec::new()
        } else {
            vec![Edit::SetFeatureKind {
                id: feature.id(),
                kind,
            }]
        })
    }

    fn retarget(&self, kind: &mut FeatureKind) {
        for reference in anchored(kind) {
            if reference
                .geometry()
                .is_some_and(|geometry| !holds(geometry, self.centre))
            {
                reference.retarget(&self.datums);
            }
        }
    }

    fn end(&mut self, end: &mut ExtrudeEnd, name: &str) -> Result<(), ModelScaleError> {
        self.lengths(end.expressions_mut(), name)
    }

    fn start(&mut self, start: &mut Option<SolidStart>, name: &str) -> Result<(), ModelScaleError> {
        match start {
            Some(SolidStart::Distance(distance)) => self.length(distance, name),
            Some(SolidStart::Plane(_)) | None => Ok(()),
        }
    }

    fn datum(&mut self, datum: &mut Datum, name: &str) -> Result<(), ModelScaleError> {
        match datum {
            Datum::Plane(plane) => {
                let shift = match (&plane.base, &plane.rotation, self.datums.frame) {
                    (PlaneReference::Principal(principal), None, Some(frame)) => {
                        plane.base = PlaneReference::Frame {
                            frame,
                            plane: *principal,
                        };
                        0.0
                    }

                    (PlaneReference::Principal(principal), None, None) => {
                        self.shift.dot(principal.plane().normal())
                    }

                    _ => 0.0,
                };
                self.placed(&mut plane.offset, shift, name)
            }

            Datum::Point(point) => {
                let shift = match point.base {
                    PointReference::Origin => self.shift,
                    _ => Vector3::ZERO,
                };

                for axis in MoveAxis::ALL {
                    let along = *axis.of(&shift.to_array());

                    self.placed(axis.of_mut(&mut point.offset), along, name)?;
                }
                Ok(())
            }

            Datum::PlaneThrough(PlaneThrough::SquareToCurve(station))
            | Datum::PointBy(PointBy::Along(station)) => self.length(&mut station.distance, name),
            Datum::PlaneThrough(_) | Datum::Axis(_) | Datum::PointBy(_) | Datum::Frame(_) => Ok(()),
        }
    }

    fn drawings(&mut self, document: &Document) -> Result<Option<Edit>, ModelScaleError> {
        let mut scaled = document.drawings().clone();
        let mut changed = false;

        for drawing in &mut scaled.drawings {
            let name = drawing.name.clone();
            let id = drawing.id;

            for section in &mut drawing.sections {
                let along = section
                    .plane
                    .principal_normal()
                    .map_or(0.0, |normal| self.shift.dot(normal));

                for offset in section.offsets_mut() {
                    let before = offset.clone();

                    self.placed(offset, along, &name)?;
                    changed |= *offset != before;
                }
            }

            let unscaled = drawing.sections.clone();

            for section in &mut drawing.sections {
                let shift = self.view_shift(id, DetailParent::Section(section.letter), &unscaled);
                let step_axis = self
                    .section_normal(id, section)
                    .map(|normal| section.step_axis(normal));

                match &mut section.extent {
                    SectionExtent::Full => {}

                    SectionExtent::Half(half) => {
                        if let AxisPlace::At(at) = &mut half.through {
                            *at = *at * self.factor + half.axis.across(shift);
                            changed = true;
                        }
                    }

                    SectionExtent::Stepped(steps) => {
                        let moved = step_axis.map_or(0.0, |axis| axis.across(shift));

                        for step in steps {
                            step.at = step.at * self.factor + moved;
                        }

                        changed = true;
                    }

                    SectionExtent::Aligned(aligned) => {
                        if let AxisPlace::At(at) = &mut aligned.through {
                            *at = *at * self.factor
                                + step_axis.map_or(0.0, |axis| axis.across(shift));
                            changed = true;
                        }
                    }
                }
            }

            let sections = &drawing.sections;

            for detail in &mut drawing.details {
                let shift = self.view_shift(id, detail.parent, sections);

                detail.centre = detail.centre * self.factor + shift;
                detail.radius *= self.factor;
                changed = true;
            }

            for (view, crop) in &mut drawing.crops {
                let shift = match view {
                    DrawnView::Standard(standard) => {
                        self.view_shift(id, DetailParent::Standard(*standard), sections)
                    }

                    DrawnView::Section(letter) => {
                        self.view_shift(id, DetailParent::Section(*letter), sections)
                    }

                    DrawnView::Detail(_) => Point2::ZERO,
                    DrawnView::Auxiliary(letter) => self.auxiliary_shift(id, *letter),
                };

                *crop = ViewCrop::spanning(
                    crop.min * self.factor + shift,
                    crop.max * self.factor + shift,
                );
                changed = true;
            }

            let details = drawing.details.clone();
            let measured_shift = |view: DrawnView| {
                let parent = match view {
                    DrawnView::Standard(view) => Some(DetailParent::Standard(view)),
                    DrawnView::Section(letter) => Some(DetailParent::Section(letter)),
                    DrawnView::Detail(letter) => details
                        .iter()
                        .find(|detail| detail.letter == letter)
                        .map(|detail| detail.parent),
                    DrawnView::Auxiliary(_) => None,
                };
                match (view, parent) {
                    (DrawnView::Auxiliary(letter), _) => self.auxiliary_shift(id, letter),
                    (_, Some(parent)) => self.view_shift(id, parent, sections),
                    (_, None) => Point2::ZERO,
                }
            };

            for dimension in &mut drawing.dimensions {
                dimension.place = dimension.place * self.factor + measured_shift(dimension.view);
                changed = true;
            }

            for set in &mut drawing.dimension_sets {
                set.place = set.place * self.factor + measured_shift(set.view);
                changed = true;
            }
        }
        Ok(changed.then(|| Edit::SetDrawings {
            drawings: Box::new(scaled),
        }))
    }

    fn view_shift(
        &self,
        drawing: DrawingId,
        parent: DetailParent,
        sections: &[SectionView],
    ) -> Point2 {
        let looking = match parent {
            DetailParent::Standard(view) => Some(view.look_and_up()),
            DetailParent::Section(letter) => sections
                .iter()
                .find(|section| section.letter == letter)
                .and_then(|section| {
                    self.section_normal(drawing, section)
                        .map(|normal| section.look_and_up(normal))
                }),
        };
        self.look_shift(looking)
    }

    fn section_normal(&self, drawing: DrawingId, section: &SectionView) -> Option<Vector3> {
        section.plane.principal_normal().or_else(|| {
            self.seen
                .section_normals
                .get(&(drawing, section.letter))
                .copied()
        })
    }

    fn look_shift(&self, looking: Option<(Vector3, Vector3)>) -> Point2 {
        looking
            .and_then(|(look, up)| HiddenLineView::new(look, up).ok())
            .map_or(Point2::ZERO, |view| view.frame().to_local(self.shift))
    }

    fn auxiliary_shift(&self, drawing: DrawingId, letter: char) -> Point2 {
        self.look_shift(self.seen.auxiliary_looks.get(&(drawing, letter)).copied())
    }

    fn views(&self, document: &Document) -> Option<Edit> {
        let views = document.saved_views();

        if views.is_empty() {
            return None;
        }

        let mut scaled = views.clone();

        let views = scaled
            .named
            .iter_mut()
            .map(|named| &mut named.view)
            .chain(scaled.home.as_mut());

        for view in views {
            view.target = self.similarity.apply_point(view.target);
            view.distance *= self.factor;
        }
        Some(Edit::SetSavedViews {
            views: Box::new(scaled),
        })
    }
}

fn too_long(name: &str) -> ModelScaleError {
    ModelScaleError::TooLong {
        name: name.to_owned(),
    }
}

fn normalized(expression: Expression, name: &str) -> Result<Expression, ModelScaleError> {
    Expression::parse_stored(&expression.to_stored_text()).map_err(|_| too_long(name))
}

fn shifted(expression: Expression, shift: f64, name: &str) -> Result<Expression, ModelScaleError> {
    if shift == 0.0 {
        return Ok(expression);
    }

    let literal = expression
        .is_literal()
        .then(|| literal_unit(&expression))
        .flatten();

    if let Some(unit) = literal
        && let Ok(value) = expression.evaluate(&|_| Err(EvalError::ParameterMissing))
    {
        return Ok(match unit {
            Some(unit) => Expression::measure((value.value + shift) / unit.in_base_units(), unit),
            None => Expression::number(value.value + shift),
        });
    }

    let (operator, amount) = if shift < 0.0 {
        (BinaryOperator::Subtract, -shift)
    } else {
        (BinaryOperator::Add, shift)
    };
    normalized(
        Expression::binary(
            operator,
            expression,
            Expression::measure(amount, Unit::Millimetre),
        ),
        name,
    )
}

fn literal_unit(expression: &Expression) -> Option<Option<Unit>> {
    match expression {
        Expression::Number(_) => Some(None),
        Expression::Measure(_, unit) => Some(Some(*unit)),
        Expression::Negate(inner) => literal_unit(inner),
        _ => None,
    }
}

fn holds(geometry: PrincipalGeometry, centre: Point3) -> bool {
    match geometry {
        PrincipalGeometry::Origin => centre.length() <= CENTRE_TOLERANCE,

        PrincipalGeometry::Axis(axis) => {
            centre.cross(axis.direction()).length() <= CENTRE_TOLERANCE
        }

        PrincipalGeometry::Plane(plane) => {
            centre.dot(plane.plane().normal()).abs() <= CENTRE_TOLERANCE
        }
    }
}

pub fn principal_words(geometry: PrincipalGeometry) -> String {
    match geometry {
        PrincipalGeometry::Origin => "the origin".to_owned(),
        PrincipalGeometry::Axis(axis) => format!("the {}", axis.name()),
        PrincipalGeometry::Plane(plane) => format!("the {}", plane.name()),
    }
}

fn unused_name(document: &Document, placed: &[String], stem: &str) -> String {
    let taken = |name: &str| {
        placed.iter().any(|placed| placed == name)
            || document.features().any(|feature| feature.name == name)
    };

    if !taken(stem) {
        return stem.to_owned();
    }
    (2..=document.features().len() + 2)
        .map(|number| format!("{stem} {number}"))
        .find(|name| !taken(name))
        .unwrap_or_else(|| format!("{stem} {}", document.next_feature_id()))
}

fn millimetres(value: f64) -> Expression {
    Expression::measure(value, Unit::Millimetre)
}

#[derive(Debug, Default)]
struct ScaledDatums {
    origin: Option<FeatureId>,
    frame: Option<FeatureId>,
    planes: BTreeMap<PrincipalPlane, FeatureId>,
    axes: BTreeMap<PrincipalAxis, FeatureId>,
}

struct DatumPlacing<'a> {
    document: &'a Document,
    next_id: u64,
    edits: Vec<Edit>,
    names: Vec<String>,
}

impl DatumPlacing<'_> {
    fn insert(&mut self, stem: &str, datum: Datum) -> FeatureId {
        let id = FeatureId::from_raw(self.next_id);

        self.next_id = self.next_id.saturating_add(1);

        let name = unused_name(self.document, &self.names, stem);

        self.edits.push(Edit::InsertFeature {
            index: self.edits.len(),
            feature: Arc::new(Feature::new(id, name.clone(), FeatureKind::Datum(datum))),
        });
        self.names.push(name);
        id
    }
}

struct PlacedDatums {
    datums: ScaledDatums,
    edits: Vec<Edit>,
    names: Vec<String>,
}

fn placed_datums(
    document: &Document,
    displaced: &[DisplacedFeature],
    shift: Vector3,
) -> PlacedDatums {
    let projected: BTreeSet<PrincipalGeometry> = displaced
        .iter()
        .filter(|moved| moved.projects)
        .flat_map(|moved| moved.geometry.iter().copied())
        .collect();
    let projected_planes: Vec<PrincipalPlane> = projected
        .iter()
        .filter_map(|geometry| match geometry {
            PrincipalGeometry::Plane(plane) => Some(*plane),
            PrincipalGeometry::Origin | PrincipalGeometry::Axis(_) => None,
        })
        .collect();
    let projected_axes: Vec<PrincipalAxis> = projected
        .iter()
        .filter_map(|geometry| match geometry {
            PrincipalGeometry::Axis(axis) => Some(*axis),
            PrincipalGeometry::Origin | PrincipalGeometry::Plane(_) => None,
        })
        .collect();
    let held = || {
        displaced
            .iter()
            .filter(|moved| !moved.projects)
            .flat_map(|moved| &moved.geometry)
    };

    let framed =
        !projected_axes.is_empty() || held().any(|geometry| *geometry != PrincipalGeometry::Origin);
    let at_origin = framed
        || projected.contains(&PrincipalGeometry::Origin)
        || held().any(|geometry| *geometry == PrincipalGeometry::Origin);
    let mut placing = DatumPlacing {
        document,
        next_id: document.next_feature_id(),
        edits: Vec::new(),
        names: Vec::new(),
    };
    let mut datums = ScaledDatums::default();

    if at_origin {
        let origin = placing.insert(
            SCALED_ORIGIN,
            Datum::Point(DatumPoint {
                base: PointReference::Origin,
                offset: [shift.x, shift.y, shift.z].map(millimetres),
            }),
        );

        datums.origin = Some(origin);

        if framed {
            datums.frame = Some(placing.insert(
                SCALED_FRAME,
                Datum::Frame(Box::new(DatumFrame {
                    origin: PointReference::Datum(origin),
                    ..DatumFrame::world()
                })),
            ));
        }
    }

    for plane in projected_planes {
        let id = placing.insert(
            &format!("{}, scaled", plane.name()),
            Datum::Plane(DatumPlane {
                base: PlaneReference::Principal(plane),
                rotation: None,
                offset: millimetres(shift.dot(plane.plane().normal())),
            }),
        );

        datums.planes.insert(plane, id);
    }

    if let Some(frame) = datums.frame {
        for axis in projected_axes {
            let id = placing.insert(
                &format!("{}, scaled", axis.name()),
                Datum::Axis(DatumAxis::Along(AxisReference::Frame { frame, axis })),
            );

            datums.axes.insert(axis, id);
        }
    }
    PlacedDatums {
        datums,
        edits: placing.edits,
        names: placing.names,
    }
}

enum Anchored<'a> {
    Plane(&'a mut PlaneReference),
    Axis(&'a mut AxisReference),
    Point(&'a mut PointReference),
}

impl Anchored<'_> {
    fn geometry(&self) -> Option<PrincipalGeometry> {
        match self {
            Self::Plane(PlaneReference::Principal(plane)) => Some(PrincipalGeometry::Plane(*plane)),
            Self::Axis(AxisReference::Principal(axis)) => Some(PrincipalGeometry::Axis(*axis)),
            Self::Point(PointReference::Origin) => Some(PrincipalGeometry::Origin),
            Self::Plane(_) | Self::Axis(_) | Self::Point(_) => None,
        }
    }

    fn retarget(self, datums: &ScaledDatums) {
        match (self, datums.frame, datums.origin) {
            (Self::Plane(reference), Some(frame), _) => {
                if let PlaneReference::Principal(plane) = *reference {
                    *reference = PlaneReference::Frame { frame, plane };
                }
            }

            (Self::Axis(reference), Some(frame), _) => {
                if let AxisReference::Principal(axis) = *reference {
                    *reference = AxisReference::Frame { frame, axis };
                }
            }

            (Self::Point(reference), _, Some(origin)) => {
                if matches!(reference, PointReference::Origin) {
                    *reference = PointReference::Datum(origin);
                }
            }

            (Self::Plane(_) | Self::Axis(_), None, _) | (Self::Point(_), _, None) => {}
        }
    }
}

fn ends(extent: &mut ExtrudeExtent) -> Vec<&mut ExtrudeEnd> {
    match extent {
        ExtrudeExtent::OneSide { end, .. } => vec![end],
        ExtrudeExtent::TwoSides { forward, backward } => vec![forward, backward],
        ExtrudeExtent::Symmetric { .. } => Vec::new(),
    }
}

fn start_anchored(start: &mut Option<SolidStart>) -> Option<Anchored<'_>> {
    match start {
        Some(SolidStart::Plane(plane)) => Some(Anchored::Plane(plane)),
        Some(SolidStart::Distance(_)) | None => None,
    }
}

fn axis_pair(axes: &mut AxisMate) -> Vec<Anchored<'_>> {
    vec![
        Anchored::Axis(&mut axes.axis),
        Anchored::Axis(&mut axes.target),
    ]
}

fn mate_anchored(mate: &mut Mate) -> Vec<Anchored<'_>> {
    match &mut mate.pair {
        MatePair::Faces(faces) => vec![Anchored::Plane(&mut faces.target)],
        MatePair::Axes(axes) => axis_pair(axes),

        MatePair::FaceAxis(both) => {
            let FaceAxisMate { faces, axes } = &mut **both;
            std::iter::once(Anchored::Plane(&mut faces.target))
                .chain(axis_pair(axes))
                .collect()
        }

        MatePair::Angle(angle) => match &mut angle.sides {
            AngleSides::Faces(faces) => vec![Anchored::Plane(&mut faces.target)],
            AngleSides::Axes(axes) => axis_pair(axes),
        },
        MatePair::Tangent(pair) => vec![Anchored::Plane(&mut pair.target)],
        MatePair::FaceOnRound(_) => Vec::new(),

        MatePair::Point(mated) => {
            let PointMate { point, target } = &mut **mated;
            let target = match target {
                PointTarget::Point(target) => Anchored::Point(target),
                PointTarget::Plane(target) => Anchored::Plane(target),
            };
            vec![Anchored::Point(point), target]
        }
    }
}

fn datum_anchored(datum: &mut Datum) -> Vec<Anchored<'_>> {
    match datum {
        Datum::Plane(plane) => match &mut plane.rotation {
            Some(rotation) => vec![
                Anchored::Plane(&mut plane.base),
                Anchored::Axis(&mut rotation.axis),
            ],
            None => Vec::new(),
        },
        Datum::Point(_) => Vec::new(),
        Datum::Frame(frame) => vec![Anchored::Point(&mut frame.origin)],
        Datum::PlaneThrough(through) => match through {
            PlaneThrough::Points(points) => points.iter_mut().map(Anchored::Point).collect(),

            PlaneThrough::Midway(first, second) => {
                vec![Anchored::Plane(first), Anchored::Plane(second)]
            }

            PlaneThrough::AxisAndPoint(axis, point) | PlaneThrough::NormalTo(axis, point) => {
                vec![Anchored::Axis(axis), Anchored::Point(point)]
            }

            PlaneThrough::Tangent(tangent) | PlaneThrough::TangentAt(tangent) => {
                vec![Anchored::Point(&mut tangent.toward)]
            }

            PlaneThrough::Lines(first, second) => {
                vec![Anchored::Axis(first), Anchored::Axis(second)]
            }

            PlaneThrough::SquareToCurve(_) => Vec::new(),
        },
        Datum::Axis(axis) => match axis {
            DatumAxis::Along(along) => vec![Anchored::Axis(along)],

            DatumAxis::Intersection(first, second) => {
                vec![Anchored::Plane(first), Anchored::Plane(second)]
            }

            DatumAxis::Points(first, second) => {
                vec![Anchored::Point(first), Anchored::Point(second)]
            }

            DatumAxis::NormalTo(plane, point) => {
                vec![Anchored::Plane(plane), Anchored::Point(point)]
            }

            DatumAxis::SquareToFace(tangent) => vec![Anchored::Point(&mut tangent.toward)],
        },
        Datum::PointBy(by) => match by {
            PointBy::LinesCross(first, second) => {
                vec![Anchored::Axis(first), Anchored::Axis(second)]
            }

            PointBy::AxisAndPlane(axis, plane) => {
                vec![Anchored::Axis(axis), Anchored::Plane(plane)]
            }

            PointBy::ThreePlanes(planes) => planes.iter_mut().map(Anchored::Plane).collect(),

            PointBy::Midway(first, second) => {
                vec![Anchored::Point(first), Anchored::Point(second)]
            }

            PointBy::Along(_) | PointBy::EdgeMiddle { .. } | PointBy::FaceCentre { .. } => {
                Vec::new()
            }
        },
    }
}

fn extrude_anchored(extrude: &mut Extrude) -> Vec<Anchored<'_>> {
    let Extrude {
        extent,
        start,
        direction,
        ..
    } = extrude;
    ends(extent)
        .into_iter()
        .filter_map(|end| match end {
            ExtrudeEnd::UpToFace { target, .. } => Some(Anchored::Plane(target)),
            ExtrudeEnd::Distance(_)
            | ExtrudeEnd::ThroughAll
            | ExtrudeEnd::UpToNext { .. }
            | ExtrudeEnd::UpToSurface { .. }
            | ExtrudeEnd::UpToBody { .. } => None,
        })
        .chain(start_anchored(start))
        .chain(direction.as_deref_mut().map(Anchored::Axis))
        .collect()
}

fn revolve_anchored(revolve: &mut Revolve) -> Vec<Anchored<'_>> {
    let Revolve {
        axis,
        start,
        extent,
        ..
    } = revolve;
    let axis = match axis {
        RevolveAxis::Model(axis) => Some(Anchored::Axis(axis)),
        RevolveAxis::Sketch(_) => None,
    };
    let target = match extent {
        RevolveExtent::UpTo { target, .. } => Some(Anchored::Plane(target)),
        RevolveExtent::Full
        | RevolveExtent::OneSide { .. }
        | RevolveExtent::Symmetric { .. }
        | RevolveExtent::TwoSides { .. }
        | RevolveExtent::UpToNext { .. }
        | RevolveExtent::UpToSurface { .. }
        | RevolveExtent::UpToBody { .. } => None,
    };
    axis.into_iter()
        .chain(start_anchored(start))
        .chain(target)
        .collect()
}

fn anchored(kind: &mut FeatureKind) -> Vec<Anchored<'_>> {
    match kind {
        FeatureKind::Solid(SolidFeature::Extrude(extrude)) => extrude_anchored(extrude),
        FeatureKind::Solid(SolidFeature::Revolve(revolve)) => revolve_anchored(revolve),
        FeatureKind::Primitive(primitive) => vec![Anchored::Plane(&mut primitive.plane)],
        FeatureKind::ReferenceImage(image) => match &mut image.plane {
            ImagePlane::Reference(plane) => vec![Anchored::Plane(plane)],
            ImagePlane::Sketch(_) => Vec::new(),
        },
        FeatureKind::Coil(coil) => vec![Anchored::Axis(&mut coil.axis)],

        FeatureKind::Helix(helix) => {
            let mut anchored = vec![Anchored::Axis(&mut helix.axis)];

            anchored.extend(helix.start_point.iter_mut().map(Anchored::Point));
            anchored
        }

        FeatureKind::MoveFace(moving) => moving.axis.iter_mut().map(Anchored::Axis).collect(),
        FeatureKind::Move(movement) => match &mut movement.about {
            TurnCentre::Axis(turn) => vec![Anchored::Axis(&mut turn.axis)],
            TurnCentre::Origin | TurnCentre::Body => Vec::new(),
        },
        FeatureKind::Mate(mate) => mate_anchored(mate),
        FeatureKind::Mirror(mirror) => vec![Anchored::Plane(&mut mirror.plane)],
        FeatureKind::Draft(draft) => vec![Anchored::Plane(&mut draft.neutral)],

        FeatureKind::ReplaceFace(replace) => {
            replace.target.iter_mut().map(Anchored::Plane).collect()
        }

        FeatureKind::Split(split) => split
            .along
            .plane_mut()
            .map(Anchored::Plane)
            .into_iter()
            .collect(),
        FeatureKind::SplitFace(split) => split
            .along
            .plane_mut()
            .map(Anchored::Plane)
            .into_iter()
            .collect(),
        FeatureKind::Pattern(pattern) => match &mut pattern.kind {
            PatternKind::Circular(circular) => {
                circular.axis.iter_mut().map(Anchored::Axis).collect()
            }

            PatternKind::Points(points) => vec![Anchored::Point(&mut points.base)],
            PatternKind::Linear { .. } | PatternKind::Curve(_) => Vec::new(),
        },
        FeatureKind::Datum(datum) => datum_anchored(datum),
        FeatureKind::Loft(loft) => loft.end.iter_mut().map(Anchored::Point).collect(),
        FeatureKind::Hole(hole) => match &mut hole.depth {
            HoleDepth::UpToFace { target, .. } => vec![Anchored::Plane(target)],
            HoleDepth::Blind(_) | HoleDepth::ThroughAll | HoleDepth::UpToNext { .. } => Vec::new(),
        },
        FeatureKind::Sketch(_)
        | FeatureKind::Solid(SolidFeature::Sweep(_))
        | FeatureKind::Pipe(_)
        | FeatureKind::Rib(_)
        | FeatureKind::Blend(_)
        | FeatureKind::Shell(_)
        | FeatureKind::OffsetFace(_)
        | FeatureKind::DeleteFace(_)
        | FeatureKind::Emboss(_)
        | FeatureKind::Combine(_)
        | FeatureKind::Scale(_)
        | FeatureKind::Import(_)
        | FeatureKind::Remove(_)
        | FeatureKind::Thread(_)
        | FeatureKind::Measurement(_) => Vec::new(),
    }
}

fn projected_geometry(source: &ProjectionSource) -> Option<PrincipalGeometry> {
    match source {
        ProjectionSource::PrincipalPlane { plane, .. } => Some(PrincipalGeometry::Plane(*plane)),
        ProjectionSource::PrincipalAxis { axis, .. } => Some(PrincipalGeometry::Axis(*axis)),
        ProjectionSource::Origin => Some(PrincipalGeometry::Origin),
        ProjectionSource::Edge { .. }
        | ProjectionSource::Vertex { .. }
        | ProjectionSource::SketchEntity { .. }
        | ProjectionSource::Section { .. }
        | ProjectionSource::DatumPlane { .. }
        | ProjectionSource::FramePlane { .. }
        | ProjectionSource::DatumAxis { .. }
        | ProjectionSource::FrameAxis { .. }
        | ProjectionSource::BodyOutline { .. }
        | ProjectionSource::DatumPoint { .. }
        | ProjectionSource::Midway(_) => None,
    }
}

fn displaced_geometry(kind: &FeatureKind, centre: Point3, used: bool) -> Vec<PrincipalGeometry> {
    let found: Vec<PrincipalGeometry> = match kind {
        FeatureKind::Sketch(sketch) => sketch
            .projections
            .values()
            .filter_map(projected_geometry)
            .collect(),

        _ => {
            let mut copy = kind.clone();
            anchored(&mut copy)
                .iter()
                .filter_map(Anchored::geometry)
                .collect()
        }
    };
    let mut displaced = Vec::new();

    for geometry in found {
        if !holds(geometry, centre) && !displaced.contains(&geometry) {
            displaced.push(geometry);
        }
    }

    if let Some(plane) = offset_from_principal(kind)
        && used
        && !holds(PrincipalGeometry::Origin, centre)
    {
        let geometry = PrincipalGeometry::Plane(plane);

        if !displaced.contains(&geometry) {
            displaced.push(geometry);
        }
    }
    displaced
}

fn offset_from_principal(kind: &FeatureKind) -> Option<PrincipalPlane> {
    match kind {
        FeatureKind::Datum(Datum::Plane(DatumPlane {
            base: PlaneReference::Principal(plane),
            rotation: None,
            ..
        })) => Some(*plane),
        _ => None,
    }
}
