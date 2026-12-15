mod moves;
mod sketch;

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use caditor_expression::{Expression, NameError, ParameterId, ParseError, check_name};
use caditor_geometry::{Plane, Vector2};
use caditor_sketch::{Constraint, ConstraintId, Entity, EntityId, Gear, SketchError, Text};

use self::moves::Tie;
use crate::{
    attachment::SketchAttachment,
    blend::ChamferForm,
    body_appearance::{
        BodyAppearance, MAX_BODY_NAME_CHARS, MAX_MATERIAL_NAME_CHARS, MIN_OPACITY_PERCENT,
    },
    body_folders::MAX_BODY_FOLDER_DEPTH,
    body_pieces::{PieceStandIns, Pieces},
    configurations::{
        ConfigurationId, Configurations, ConfiguredValue, MAX_CONFIGURATION_NAME_CHARS,
        MAX_CONFIGURATIONS, MAX_CONFIGURED_VALUES,
    },
    datum::{Datum, PrincipalGeometry, PrincipalShowing},
    dependencies::{DependencyGraph, Overlay},
    document::{
        Document, FIRST_UNSTORABLE_ID, Feature, FeatureId, FeatureKind, Parameter, RollbackBar,
        list_names,
    },
    drawing_revisions::{MAX_REVISIONS, RevisionField},
    drawing_sets::MAX_DIMENSION_SET_MEMBERS,
    drawings::{
        Drawing, Drawings, MAX_ANNOTATIONS, MAX_ARM_ANGLE, MAX_AUXILIARY_VIEWS, MAX_DETAIL_EXTENT,
        MAX_DETAIL_VIEWS, MAX_DEVIATION, MAX_DIMENSION_DECIMALS, MAX_DRAWING_BODIES,
        MAX_DRAWING_NAME_CHARS, MAX_DRAWINGS, MAX_NOTE_CHARS, MAX_SCALE_TERM, MAX_SECTION_STEPS,
        MAX_SECTION_VIEWS, MAX_VIEW_PLACE, MIN_CROP_SIZE, MIN_DETAIL_RADIUS, MIN_STEP_SPACING,
    },
    feature_list::Unindexed,
    grouping::{MAX_GROUP_NAME_CHARS, group_name},
    measurement::Readings,
    model_parameters::{MAX_VALUE_LABEL_CHARS, ParameterOwner},
    projection::ProjectionSource,
    properties::{ModelProperties, ModelProperty},
    selection_sets::{MAX_SELECTION_SETS, MAX_SET_MEMBERS, MAX_SET_NAME_CHARS, SelectionSets},
    split_face::SplitCarry,
    views::{MAX_SAVED_VIEWS, MAX_VIEW_NAME_CHARS, SavedViews},
};

pub const MAX_PARAMETER_NOTE_CHARS: usize = 2000;

pub const MAX_RECORDS: usize = 10_000;

#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    InsertParameter {
        index: usize,
        parameter: Parameter,
    },
    RemoveParameter {
        id: ParameterId,
    },
    RenameParameter {
        id: ParameterId,
        name: String,
    },
    SetParameterExpression {
        id: ParameterId,
        expression: Expression,
    },
    MoveParameter {
        id: ParameterId,
        index: usize,
    },
    SetParameterNote {
        id: ParameterId,
        note: String,
    },
    SetParameterOwner {
        id: ParameterId,
        owner: Option<ParameterOwner>,
    },
    InsertFeature {
        index: usize,
        feature: Arc<Feature>,
    },
    RemoveFeature {
        id: FeatureId,
    },
    RenameFeature {
        id: FeatureId,
        name: String,
    },
    MoveFeature {
        id: FeatureId,
        index: usize,
    },
    SetFeatureHidden {
        id: FeatureId,
        hidden: bool,
    },
    SetFeatureSuppressed {
        id: FeatureId,
        suppressed: bool,
    },
    SetFeatureGroup {
        id: FeatureId,
        group: Option<String>,
    },
    SetBodyAppearance {
        id: FeatureId,
        appearance: BodyAppearance,
    },
    SetFeaturePieces {
        id: FeatureId,
        pieces: Pieces,
    },
    SetPieceStandIns {
        id: FeatureId,
        stand_ins: PieceStandIns,
    },
    SetRollbackBar {
        bar: RollbackBar,
    },
    SetPrincipalShowing {
        geometry: PrincipalGeometry,
        showing: PrincipalShowing,
    },
    SetModelProperties {
        properties: Box<ModelProperties>,
    },
    SetSavedViews {
        views: Box<SavedViews>,
    },
    SetSelectionSets {
        sets: Box<SelectionSets>,
    },
    SetConfigurations {
        configurations: Box<Configurations>,
    },
    SetDrawings {
        drawings: Box<Drawings>,
    },
    SetActiveConfiguration {
        active: Option<ConfigurationId>,
    },
    SetFeatureKind {
        id: FeatureId,
        kind: FeatureKind,
    },
    SetSketchPlacement {
        feature: FeatureId,
        plane: Plane,
        attachment: Option<SketchAttachment>,
    },
    SetDimension {
        feature: FeatureId,
        constraint: ConstraintId,
        value: Expression,
    },
    AddSketchEntity {
        feature: FeatureId,
        id: EntityId,
        entity: Entity,
        construction: bool,
        split_from: Option<EntityId>,
    },
    RemoveSketchEntity {
        feature: FeatureId,
        id: EntityId,
    },
    SetSketchEntity {
        feature: FeatureId,
        id: EntityId,
        entity: Entity,
    },
    SetSketchConstruction {
        feature: FeatureId,
        id: EntityId,
        construction: bool,
    },
    SetSketchProjection {
        feature: FeatureId,
        id: EntityId,
        source: Option<ProjectionSource>,
    },
    AddSketchConstraint {
        feature: FeatureId,
        id: ConstraintId,
        constraint: Constraint,
        inactive: bool,
        label: Option<Vector2>,
    },
    RemoveSketchConstraint {
        feature: FeatureId,
        id: ConstraintId,
    },
    SetSketchConstraintActive {
        feature: FeatureId,
        id: ConstraintId,
        active: bool,
    },
    SetSketchLabel {
        feature: FeatureId,
        id: ConstraintId,
        offset: Option<Vector2>,
    },
    AddSketchText {
        feature: FeatureId,
        id: EntityId,
        text: Text,
    },
    RemoveSketchText {
        feature: FeatureId,
        id: EntityId,
    },
    SetSketchText {
        feature: FeatureId,
        id: EntityId,
        text: Text,
    },
    AddSketchGear {
        feature: FeatureId,
        id: EntityId,
        gear: Gear,
    },
    RemoveSketchGear {
        feature: FeatureId,
        id: EntityId,
    },
    SetSketchGear {
        feature: FeatureId,
        id: EntityId,
        gear: Gear,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Transaction {
    label: String,
    edits: Vec<Edit>,
}

impl Transaction {
    pub fn new(label: impl Into<String>, edits: Vec<Edit>) -> Self {
        Self {
            label: label.into(),
            edits,
        }
    }

    pub fn single(label: impl Into<String>, edit: Edit) -> Self {
        Self::new(label, vec![edit])
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn edits(&self) -> &[Edit] {
        &self.edits
    }

    pub fn is_empty(&self) -> bool {
        self.edits.is_empty()
    }

    pub fn into_parts(self) -> (String, Vec<Edit>) {
        (self.label, self.edits)
    }

    pub fn touched(&self) -> Touched {
        let mut touched = Touched::default();

        for edit in &self.edits {
            match edit {
                Edit::InsertParameter { parameter, .. } => {
                    touched.parameters.insert(parameter.id());
                    touched
                        .named_parameters
                        .insert(parameter.id(), parameter.name.clone());
                }

                Edit::RemoveParameter { id }
                | Edit::RenameParameter { id, .. }
                | Edit::SetParameterExpression { id, .. }
                | Edit::MoveParameter { id, .. }
                | Edit::SetParameterNote { id, .. }
                | Edit::SetParameterOwner { id, .. } => {
                    touched.parameters.insert(*id);
                }

                Edit::InsertFeature { feature, .. } => {
                    touched.features.insert(feature.id());
                    touched
                        .named_features
                        .insert(feature.id(), feature.name.clone());
                }

                Edit::RemoveFeature { id }
                | Edit::RenameFeature { id, .. }
                | Edit::MoveFeature { id, .. }
                | Edit::SetFeatureHidden { id, .. }
                | Edit::SetFeatureSuppressed { id, .. }
                | Edit::SetFeatureGroup { id, .. }
                | Edit::SetBodyAppearance { id, .. }
                | Edit::SetFeaturePieces { id, .. }
                | Edit::SetPieceStandIns { id, .. }
                | Edit::SetFeatureKind { id, .. } => {
                    touched.features.insert(id.maker());
                }

                Edit::SetSketchPlacement { feature, .. } => {
                    touched.features.insert(*feature);
                }

                Edit::AddSketchEntity { feature, id, .. }
                | Edit::RemoveSketchEntity { feature, id }
                | Edit::SetSketchEntity { feature, id, .. }
                | Edit::SetSketchConstruction { feature, id, .. }
                | Edit::SetSketchProjection { feature, id, .. }
                | Edit::AddSketchText { feature, id, .. }
                | Edit::RemoveSketchText { feature, id }
                | Edit::SetSketchText { feature, id, .. }
                | Edit::AddSketchGear { feature, id, .. }
                | Edit::RemoveSketchGear { feature, id }
                | Edit::SetSketchGear { feature, id, .. } => {
                    touched.features.insert(*feature);
                    touched.entities.insert((*feature, *id));
                }

                Edit::SetDimension {
                    feature,
                    constraint: id,
                    ..
                }
                | Edit::AddSketchConstraint { feature, id, .. }
                | Edit::RemoveSketchConstraint { feature, id }
                | Edit::SetSketchConstraintActive { feature, id, .. }
                | Edit::SetSketchLabel { feature, id, .. } => {
                    touched.features.insert(*feature);
                    touched.constraints.insert((*feature, *id));
                }

                Edit::SetRollbackBar { .. } => touched.rollback = true,
                Edit::SetPrincipalShowing { .. } => touched.principal = true,
                Edit::SetModelProperties { .. } => touched.properties = true,
                Edit::SetSavedViews { .. } => touched.views = true,
                Edit::SetSelectionSets { .. } => touched.selection_sets = true,
                Edit::SetDrawings { .. } => touched.drawings = true,

                Edit::SetConfigurations { .. } | Edit::SetActiveConfiguration { .. } => {
                    touched.configurations = true;
                }
            }
        }
        touched
    }

    pub fn approximate_size(&self) -> usize {
        let owned: usize = self
            .edits
            .iter()
            .map(|edit| match edit {
                Edit::InsertFeature { feature, .. } => feature.heap_size(),
                Edit::SetBodyAppearance { appearance, .. } => appearance.heap_size(),
                Edit::SetFeatureKind { kind, .. } => kind.approximate_size(),

                Edit::InsertParameter { parameter, .. } => {
                    parameter.name.len()
                        + parameter.note.len()
                        + parameter.expression.heap_size()
                        + parameter
                            .owner
                            .as_ref()
                            .map_or(0, ParameterOwner::heap_size)
                }

                Edit::SetParameterOwner { owner, .. } => {
                    owner.as_ref().map_or(0, ParameterOwner::heap_size)
                }

                Edit::RenameParameter { name, .. } | Edit::RenameFeature { name, .. } => name.len(),
                Edit::SetParameterNote { note, .. } => note.len(),
                Edit::SetFeatureGroup { group, .. } => group.as_ref().map_or(0, String::len),
                Edit::SetPieceStandIns { stand_ins, .. } => stand_ins.heap_size(),

                Edit::SetModelProperties { properties } => {
                    size_of::<ModelProperties>() + properties.heap_size()
                }

                Edit::SetSavedViews { views } => size_of::<SavedViews>() + views.heap_size(),
                Edit::SetSelectionSets { sets } => size_of::<SelectionSets>() + sets.heap_size(),
                Edit::SetDrawings { drawings } => size_of::<Drawings>() + drawings.heap_size(),

                Edit::SetConfigurations { configurations } => {
                    size_of::<Configurations>() + configurations.heap_size()
                }

                Edit::SetParameterExpression { expression, .. }
                | Edit::SetDimension {
                    value: expression, ..
                } => expression.heap_size(),

                Edit::AddSketchEntity { entity, .. } | Edit::SetSketchEntity { entity, .. } => {
                    entity.heap_size()
                }

                Edit::AddSketchConstraint { constraint, .. } => constraint.heap_size(),

                Edit::AddSketchText { text, .. } | Edit::SetSketchText { text, .. } => {
                    text.heap_size()
                }

                Edit::AddSketchGear { gear, .. } | Edit::SetSketchGear { gear, .. } => {
                    gear.heap_size()
                }

                Edit::RemoveParameter { .. }
                | Edit::MoveParameter { .. }
                | Edit::RemoveFeature { .. }
                | Edit::MoveFeature { .. }
                | Edit::SetFeatureHidden { .. }
                | Edit::SetFeatureSuppressed { .. }
                | Edit::SetFeaturePieces { .. }
                | Edit::SetRollbackBar { .. }
                | Edit::SetActiveConfiguration { .. }
                | Edit::SetPrincipalShowing { .. }
                | Edit::SetSketchPlacement { .. }
                | Edit::RemoveSketchEntity { .. }
                | Edit::SetSketchConstruction { .. }
                | Edit::SetSketchProjection { .. }
                | Edit::SetSketchConstraintActive { .. }
                | Edit::SetSketchLabel { .. }
                | Edit::RemoveSketchText { .. }
                | Edit::RemoveSketchGear { .. }
                | Edit::RemoveSketchConstraint { .. } => 0,
            })
            .sum();
        size_of::<Self>() + self.label.len() + size_of_val(self.edits.as_slice()) + owned
    }
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum EditError {
    #[error("That parameter no longer exists")]
    MissingParameter,
    #[error("{name} in {feature} still follows the geometry it was projected from")]
    StillProjected { feature: String, name: String },
    #[error("That feature no longer exists")]
    MissingFeature,
    #[error("That item already exists")]
    DuplicateId,
    #[error("Its ID {0} is beyond the range caditor stores")]
    ReservedId(u64),
    #[error("The list has changed, so that place in it no longer exists")]
    OutOfRange(usize),
    #[error(transparent)]
    InvalidName(#[from] NameError),
    #[error("There is already a parameter named '{0}'")]
    DuplicateName(String),
    #[error("A feature needs a name")]
    EmptyFeatureName,
    #[error("There is already a feature named '{0}'")]
    DuplicateFeatureName(String),
    #[error("{name} is used by {users}. Remove those uses first.")]
    ParameterInUse { name: String, users: String },
    #[error(
        "{name} cannot be written into {user}: the expression there would grow too long or too deeply nested"
    )]
    InliningTooLong { name: String, user: String },
    #[error(
        "A parameter's note may be at most {MAX_PARAMETER_NOTE_CHARS} characters long, and this one has {0}"
    )]
    NoteTooLong(usize),
    #[error(
        "The model's {} may be at most {} characters long, and this one has {length}",
        property.in_sentence(),
        property.max_chars()
    )]
    PropertyTooLong {
        property: ModelProperty,
        length: usize,
    },
    #[error("A view needs a name")]
    ViewNameEmpty,
    #[error(
        "A view's name may be at most {MAX_VIEW_NAME_CHARS} characters long, and this one has {length}"
    )]
    ViewNameTooLong { length: usize },
    #[error("There is already a view named '{0}'. Choose another name.")]
    ViewNameTaken(String),
    #[error("A model keeps at most {MAX_SAVED_VIEWS} saved views. Delete one first.")]
    TooManyViews,
    #[error("The view '{0}' is not a view the camera can show, so it was not saved")]
    ViewNotUsable(String),
    #[error(
        "A named value's description may be at most {MAX_VALUE_LABEL_CHARS} characters long, and this one has {0}"
    )]
    ValueLabelTooLong(usize),
    #[error("A selection set needs a name")]
    SetNameEmpty,
    #[error(
        "A selection set's name may be at most {MAX_SET_NAME_CHARS} characters long, and this one has {length}"
    )]
    SetNameTooLong { length: usize },
    #[error("There is already a selection set named '{0}'. Choose another name.")]
    SetNameTaken(String),
    #[error("A model keeps at most {MAX_SELECTION_SETS} selection sets. Delete one first.")]
    TooManySets,
    #[error("The selection set '{0}' holds nothing. Select faces, edges or bodies to keep in it.")]
    SetEmpty(String),
    #[error(
        "A selection set holds at most {MAX_SET_MEMBERS} faces, edges and bodies, and '{name}' has {members}"
    )]
    SetTooLarge { name: String, members: usize },
    #[error("A drawing needs a name")]
    DrawingNameEmpty,
    #[error(
        "A drawing's name may be at most {MAX_DRAWING_NAME_CHARS} characters long, and this one has {length}"
    )]
    DrawingNameTooLong { length: usize },
    #[error("There is already a drawing named '{0}'. Choose another name.")]
    DrawingNameTaken(String),
    #[error("A model keeps at most {MAX_DRAWINGS} drawings. Delete one first.")]
    TooManyDrawings,
    #[error("Two drawings have the number {0}")]
    DrawingIdRepeated(u64),
    #[error(
        "A drawing shows at most {MAX_DRAWING_BODIES} chosen bodies, and '{name}' has {bodies}. Leave the choice empty to show every body."
    )]
    DrawingTooManyBodies { name: String, bodies: usize },
    #[error(
        "The scale {sheet}:{model} cannot be used. Both numbers must be whole, from 1 to {MAX_SCALE_TERM}."
    )]
    DrawingScaleOutOfRange { sheet: u32, model: u32 },
    #[error("That drawing no longer exists")]
    MissingDrawing,
    #[error(
        "A drawing holds at most {MAX_SECTION_VIEWS} section views, and '{name}' would have {sections}. Delete one first."
    )]
    DrawingTooManySections { name: String, sections: usize },
    #[error(
        "A drawing holds at most {MAX_DETAIL_VIEWS} detail views, and '{name}' would have {details}. Delete one first."
    )]
    DrawingTooManyDetails { name: String, details: usize },
    #[error(
        "A drawing holds at most {MAX_AUXILIARY_VIEWS} auxiliary views, and '{name}' would have {auxiliaries}. Delete one first."
    )]
    DrawingTooManyAuxiliaries { name: String, auxiliaries: usize },
    #[error(
        "Auxiliary view {letter} cannot be projected from the {view} view; it is projected from the front, top, right or left view that sees its face as a line"
    )]
    AuxiliaryParentUnusable { letter: char, view: &'static str },
    #[error(
        "No front, top, right or left view sees that face as a line, so no auxiliary view can be projected square to it. Choose a face inclined to only one of the principal planes."
    )]
    AuxiliaryFaceSeenFaceOn,
    #[error(
        "A section, detail or auxiliary view cannot be lettered '{0}'; it takes a capital letter other than I, O and Q"
    )]
    ViewLetterUnusable(char),
    #[error("Two section, detail or auxiliary views of one drawing are both lettered '{0}'")]
    ViewLetterRepeated(char),
    #[error(
        "Detail view {letter} enlarges section {parent}\u{2013}{parent}, which the drawing does not have. Choose another view to enlarge."
    )]
    DetailParentMissing { letter: char, parent: char },
    #[error(
        "The circle of detail view {letter} must have its centre and radius within {MAX_DETAIL_EXTENT} mm, with a radius of at least {MIN_DETAIL_RADIUS} mm"
    )]
    DetailOutOfRange { letter: char },
    #[error(
        "Detail view {letter} cannot be drawn at {sheet}:{model}; each term of a scale is a whole number from 1 to {MAX_SCALE_TERM}"
    )]
    DetailScaleOutOfRange {
        letter: char,
        sheet: u32,
        model: u32,
    },
    #[error(
        "Section {letter}\u{2013}{letter} cannot cut along the {plane}, since the {view} view sees that plane face on rather than as a line. Choose another plane or parent view."
    )]
    SectionPlaneFacesParent {
        letter: char,
        plane: &'static str,
        view: &'static str,
    },
    #[error(
        "The symmetry line of half section {letter}\u{2013}{letter} must lie within {MAX_DETAIL_EXTENT} mm of the view's origin"
    )]
    SectionAxisOutOfRange { letter: char },
    #[error(
        "Stepped section {letter}\u{2013}{letter} needs at least one step; make it a full section instead"
    )]
    SectionWithoutSteps { letter: char },
    #[error(
        "Section {letter}\u{2013}{letter} cannot have {steps} steps; a stepped section has at most {MAX_SECTION_STEPS}"
    )]
    SectionTooManySteps { letter: char, steps: usize },
    #[error(
        "A step of section {letter}\u{2013}{letter} must lie within {MAX_DETAIL_EXTENT} mm of the view's origin"
    )]
    SectionStepOutOfRange { letter: char },
    #[error(
        "Each step of section {letter}\u{2013}{letter} must lie at least {MIN_STEP_SPACING} mm past the one before it"
    )]
    SectionStepsOutOfOrder { letter: char },
    #[error(
        "The axis of aligned section {letter}\u{2013}{letter} must lie within {MAX_DETAIL_EXTENT} mm of the view's origin"
    )]
    SectionArmAxisOutOfRange { letter: char },
    #[error(
        "The second plane of aligned section {letter}\u{2013}{letter} must turn by an angle between 0° and {MAX_ARM_ANGLE}°, both left out"
    )]
    SectionArmAngleOutOfRange { letter: char },
    #[error(
        "The {view} cannot be placed there; a view stands at most {MAX_VIEW_PLACE} mm from the middle of the sheet's view area"
    )]
    ViewPlaceOutOfRange { view: String },
    #[error(
        "Detail view {letter} cannot be cropped, since its circle already bounds it; crop the view it enlarges or move its circle"
    )]
    DetailCropped { letter: char },
    #[error(
        "The {view} cannot be cropped to that rectangle; its sides must lie within {MAX_DETAIL_EXTENT} mm of the view's origin, the left one left of the right and the bottom one below the top, at least {MIN_CROP_SIZE} mm apart"
    )]
    CropOutOfRange { view: String },
    #[error(
        "A drawing holds at most {MAX_ANNOTATIONS} dimensions, sets of dimensions, notes, centre marks and callouts together, and '{name}' would have {annotations}. Delete some first."
    )]
    DrawingTooManyAnnotations { name: String, annotations: usize },
    #[error("Two annotations of one drawing have the number {0}")]
    AnnotationIdRepeated(u64),
    #[error("That annotation is no longer on the drawing")]
    MissingAnnotation,
    #[error(
        "A tolerance's deviations are numbers of at most {MAX_DEVIATION} mm either way, and a plus or minus one is above zero"
    )]
    ToleranceOutOfRange,
    #[error("A tolerance's upper deviation must be above its lower one")]
    ToleranceReversed,
    #[error("An ISO 286 fit tolerances a size, not an angle")]
    FitOnAngle,
    #[error(
        "A callout stands at most {MAX_VIEW_PLACE} mm from the middle of the sheet's view area"
    )]
    CalloutPlaceOutOfRange,
    #[error(
        "A dimension stands within {MAX_DETAIL_EXTENT} mm of its view's origin, with its value moved at most {MAX_VIEW_PLACE} mm along its line"
    )]
    DimensionPlaceOutOfRange,
    #[error("A dimension shows at most {MAX_DIMENSION_DECIMALS} decimals, not {0}")]
    DimensionDecimals(u8),
    #[error("A set of baseline or ordinate dimensions needs at least one point besides its origin")]
    DimensionSetEmpty,
    #[error(
        "A set of baseline or ordinate dimensions holds at most {MAX_DIMENSION_SET_MEMBERS} points besides its origin, and this one would hold {members}"
    )]
    DimensionSetTooLarge { members: usize },
    #[error("A set of baseline or ordinate dimensions measures each point once")]
    DimensionSetPointRepeated,
    #[error("A note needs some text")]
    DrawingNoteEmpty,
    #[error("A note may be at most {MAX_NOTE_CHARS} characters long, and this one has {length}")]
    DrawingNoteTooLong { length: usize },
    #[error("A note stands at most {MAX_VIEW_PLACE} mm from the middle of the sheet's view area")]
    DrawingNotePlaceOutOfRange,
    #[error(
        "A drawing's revision table holds at most {MAX_REVISIONS} revisions, and '{name}' would have {revisions}. Delete one first."
    )]
    DrawingTooManyRevisions { name: String, revisions: usize },
    #[error("A revision needs a mark, such as A or 1")]
    RevisionMarkEmpty,
    #[error(
        "A revision's {} may be at most {} characters long, and this one has {length}",
        field.in_sentence(),
        field.max_chars()
    )]
    RevisionTooLong { field: RevisionField, length: usize },
    #[error("A configuration needs a name")]
    ConfigurationNameEmpty,
    #[error(
        "A configuration's name may be at most {MAX_CONFIGURATION_NAME_CHARS} characters long, and this one has {length}"
    )]
    ConfigurationNameTooLong { length: usize },
    #[error("There is already a configuration named '{0}'. Choose another name.")]
    ConfigurationNameTaken(String),
    #[error("A model keeps at most {MAX_CONFIGURATIONS} configurations. Delete one first.")]
    TooManyConfigurations,
    #[error(
        "Configurations set at most {MAX_CONFIGURED_VALUES} values. Stop configuring one first."
    )]
    TooManyConfiguredValues,
    #[error("That configuration no longer exists")]
    MissingConfiguration,
    #[error(
        "The model would then hold {records} parameters and features, more than the {MAX_RECORDS} caditor opens, so part of it would be lost when it is opened again; delete some first, or split the work between models"
    )]
    TooManyRecords { records: usize },
    #[error("That value cannot be set that way in a configuration")]
    SettingMismatch,
    #[error(
        "The model does not hold the values of {0}, so it cannot become the active configuration"
    )]
    ConfigurationOutOfStep(String),
    #[error("This would make {name} depend on itself ({path})")]
    Cycle { name: String, path: String },
    #[error(
        "This would make {name} depend on itself in the {configuration} configuration ({path}); change that configuration's values first"
    )]
    ConfigurationCycle {
        configuration: String,
        name: String,
        path: String,
    },
    #[error(
        "The {configuration} configuration cannot be switched to, since in it {name} depends on itself ({path}); change its values first"
    )]
    ConfigurationCircular {
        configuration: String,
        name: String,
        path: String,
    },
    #[error(
        "{feature} cannot use {parameter}, which reads {measurement}, taken further down the tree ({path}); move {measurement} above {feature}"
    )]
    MeasurementBelowUser {
        feature: String,
        parameter: String,
        measurement: String,
        path: String,
    },
    #[error("{parameter} already holds the reading of {measurement}")]
    ParameterMeasuredTwice {
        parameter: String,
        measurement: String,
    },
    #[error(
        "{name} is the reading of {measurement}, which follows the model, so it cannot be written into what uses it; delete {measurement} or stop using {name} first"
    )]
    MeasuredParameterInlined { name: String, measurement: String },
    #[error("The rollback bar sits right above {0}; move the bar before deleting it")]
    RollbackBarAbove(String),
    #[error("{name} cannot move above {other}, which it uses")]
    AboveDependency { name: String, other: String },
    #[error("{name} cannot move below {other}, which uses it")]
    BelowDependent { name: String, other: String },
    #[error("{name} cannot go below {other}, which uses it")]
    BelowUser { name: String, other: String },
    #[error(
        "{name} cannot move below {other}, which combines the body of {body} it uses into another"
    )]
    BelowConsumer {
        name: String,
        other: String,
        body: String,
    },
    #[error(
        "{name} cannot move above {other}, which uses the body of {body} that {name} combines into another"
    )]
    AboveConsumedUse {
        name: String,
        other: String,
        body: String,
    },
    #[error("{name}: {error}")]
    Sketch { name: String, error: SketchError },
    #[error("{0} is not a sketch")]
    NotASketch(String),
    #[error(
        "A line where a plane crosses a sketch must reach some length either way, not {0}. Project the plane again."
    )]
    ProjectionReach(f64),
    #[error("{0} does not make a body")]
    NotABody(String),
    #[error(
        "A material name may be at most {MAX_MATERIAL_NAME_CHARS} characters long, and this one has {0}"
    )]
    MaterialNameTooLong(usize),
    #[error(
        "A body's name may be at most {MAX_BODY_NAME_CHARS} characters long, and this one has {0}"
    )]
    BodyNameTooLong(usize),
    #[error(
        "A group's name may be at most {MAX_GROUP_NAME_CHARS} characters long, and this one has {0}"
    )]
    GroupNameTooLong(usize),
    #[error(
        "Groups of bodies may sit at most {MAX_BODY_FOLDER_DEPTH} deep, and this one would sit {0} deep"
    )]
    BodyFolderTooDeep(usize),
    #[error("A group of bodies cannot go inside itself or a group within it")]
    BodyFolderIntoItself,
    #[error("A body may be see-through down to {MIN_OPACITY_PERCENT}% opacity, and {0}% is less")]
    OpacityTooLow(u8),
    #[error("{0} is not a plane")]
    NotAPlane(String),
    #[error("{0} is not an axis")]
    NotAnAxis(String),
    #[error("{0} is not a point")]
    NotAPoint(String),
    #[error("{0} is not a coordinate system")]
    NotACoordinateSystem(String),
    #[error("The revolution axis is not a line of {0}")]
    AxisNotALine(String),
    #[error("{0} cannot become a different kind of feature")]
    KindChange(String),
    #[error("{name} makes the body that {users} use, so it must keep making a new body")]
    BodyInUse { name: String, users: String },
    #[error("{name} makes the bodies that {users} use, so its pieces must stay as they are")]
    PiecesInUse { name: String, users: String },
    #[error("In {feature}, {name} is used by {users}. Remove those first.")]
    EntityInUse {
        feature: String,
        name: String,
        users: String,
    },
    #[error(
        "In {feature}, {name} cannot be added: a curve of that number, which the sketch does not have, is named by {users}. Choose the curves of {users} again first."
    )]
    EntityNumberNamed {
        feature: String,
        name: String,
        users: String,
    },
}

fn settled_kind(mut kind: FeatureKind) -> FeatureKind {
    match &mut kind {
        FeatureKind::Pattern(pattern) => {
            pattern.settle_skipped();
            keep_once(&mut pattern.repeated);
        }

        FeatureKind::Move(movement) => movement.settle(),
        FeatureKind::Mirror(mirror) => mirror.settle(),
        FeatureKind::Mate(mate) => mate.flipped &= mate.flips(),
        FeatureKind::Blend(blend) => blend.flipped &= blend.form != ChamferForm::Equal,

        FeatureKind::SplitFace(split) if split.along.sketch().is_none() => {
            split.carry = SplitCarry::Square;
        }

        FeatureKind::ReferenceImage(image) => image.settle(),
        _ => {}
    }
    kind
}

fn keep_once(features: &mut Vec<FeatureId>) {
    let mut seen = BTreeSet::new();

    features.retain(|feature| seen.insert(*feature));
}

fn check_reach(source: &ProjectionSource) -> Result<(), EditError> {
    match source.reach() {
        Some(reach) if !(reach.is_finite() && reach > 0.0) => {
            Err(EditError::ProjectionReach(reach))
        }

        _ => Ok(()),
    }
}

fn check_appearance(appearance: &BodyAppearance) -> Result<(), EditError> {
    if let Some(material) = &appearance.material {
        let length = material.chars().count();

        if length > MAX_MATERIAL_NAME_CHARS {
            return Err(EditError::MaterialNameTooLong(length));
        }
    }

    if let Some(name) = &appearance.name {
        let length = name.chars().count();

        if length > MAX_BODY_NAME_CHARS {
            return Err(EditError::BodyNameTooLong(length));
        }
    }

    if appearance.folder.len() > MAX_BODY_FOLDER_DEPTH {
        return Err(EditError::BodyFolderTooDeep(appearance.folder.len()));
    }

    for name in &appearance.folder {
        let length = name.chars().count();

        if length > MAX_GROUP_NAME_CHARS {
            return Err(EditError::GroupNameTooLong(length));
        }
    }

    let opacities = appearance
        .faces
        .iter()
        .filter_map(|face| face.opacity)
        .chain(appearance.opacity);

    for opacity in opacities {
        if opacity < MIN_OPACITY_PERCENT {
            return Err(EditError::OpacityTooLow(opacity));
        }
    }
    Ok(())
}

fn check_note(note: &str) -> Result<(), EditError> {
    let length = note.chars().count();

    if length > MAX_PARAMETER_NOTE_CHARS {
        return Err(EditError::NoteTooLong(length));
    }
    Ok(())
}

fn check_storable(raw: u64) -> Result<(), EditError> {
    if raw >= FIRST_UNSTORABLE_ID {
        return Err(EditError::ReservedId(raw));
    }
    Ok(())
}

#[derive(Clone, Copy, Debug)]
enum FollowedValue {
    Parameter(ParameterId),
    Feature(FeatureId),
}

impl FollowedValue {
    fn covers(self, column: ConfiguredValue) -> bool {
        match (self, column) {
            (Self::Parameter(id), ConfiguredValue::Parameter(other)) => id == other,
            (
                Self::Feature(id),
                ConfiguredValue::Suppressed(other) | ConfiguredValue::Colour(other),
            ) => id == other || id == other.maker(),
            _ => false,
        }
    }
}

fn followed_value(edit: &Edit) -> Option<FollowedValue> {
    match edit {
        Edit::InsertParameter { parameter, .. } => Some(FollowedValue::Parameter(parameter.id())),
        Edit::SetParameterExpression { id, .. } => Some(FollowedValue::Parameter(*id)),
        Edit::InsertFeature { feature, .. } => Some(FollowedValue::Feature(feature.id())),
        Edit::RemoveFeature { id }
        | Edit::SetFeatureKind { id, .. }
        | Edit::SetFeatureSuppressed { id, .. }
        | Edit::SetBodyAppearance { id, .. } => Some(FollowedValue::Feature(*id)),
        _ => None,
    }
}

#[derive(Default)]
struct ParameterGraph {
    live: Option<DependencyGraph>,
    rows: Option<Vec<(ConfigurationId, Overlay)>>,
    readings: Readings,
    replaying: bool,
}

impl ParameterGraph {
    fn replaying() -> Self {
        Self {
            replaying: true,
            ..Self::default()
        }
    }

    fn of(&mut self, document: &Document) -> &mut DependencyGraph {
        self.live
            .get_or_insert_with(|| DependencyGraph::of(document))
    }

    fn row_cycle(
        &mut self,
        document: &Document,
        target: ParameterId,
        expression: &Expression,
    ) -> Option<(ConfigurationId, Vec<ParameterId>)> {
        let first_steps = expression.parameters();

        if self.replaying || first_steps.is_empty() || document.configurations.rows.is_empty() {
            return None;
        }

        let live = self
            .live
            .get_or_insert_with(|| DependencyGraph::of(document));
        let rows = self
            .rows
            .get_or_insert_with(|| document.inactive_row_overlays());
        rows.iter()
            .filter(|(_, overlay)| !overlay.covers(target))
            .find_map(|(id, overlay)| {
                live.cycle_overlaid(overlay, target, &first_steps)
                    .map(|cycle| (*id, cycle))
            })
    }

    fn rows_changed(&mut self) {
        self.rows = None;
    }

    fn inserted(&mut self, id: ParameterId, expression: &Expression) {
        self.rows_changed();

        if let Some(graph) = &mut self.live {
            graph.set(id, expression);
        }
    }

    fn removed(&mut self, id: ParameterId) {
        self.rows_changed();

        if let Some(graph) = &mut self.live {
            graph.forget(id);
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Touched {
    pub features: BTreeSet<FeatureId>,
    pub named_features: BTreeMap<FeatureId, String>,
    pub parameters: BTreeSet<ParameterId>,
    pub named_parameters: BTreeMap<ParameterId, String>,
    pub entities: BTreeSet<(FeatureId, EntityId)>,
    pub constraints: BTreeSet<(FeatureId, ConstraintId)>,
    pub rollback: bool,
    pub principal: bool,
    pub properties: bool,
    pub views: bool,
    pub selection_sets: bool,
    pub drawings: bool,
    pub configurations: bool,
}

pub struct TransactionBuilder<'a> {
    document: &'a Document,
    label: String,
    pub(crate) edits: Vec<Edit>,
    added_parameters: Vec<(String, ParameterId)>,
    next_parameter_id: u64,
    next_feature_id: u64,
    parameter_count: usize,
    next_feature_index: usize,
    inserted_group: Option<String>,
    next_sketch_ids: BTreeMap<FeatureId, u64>,
}

impl TransactionBuilder<'_> {
    #[must_use]
    pub fn inserting_at(self, index: usize) -> Self {
        let index = index.min(self.document.features.len());
        Self {
            next_feature_index: index,
            inserted_group: self.document.group_around(index),
            ..self
        }
    }

    pub fn parse(&self, text: &str) -> Result<Expression, ParseError> {
        Expression::parse(text, &|name| {
            self.added_parameters
                .iter()
                .find(|(added, _)| added == name)
                .map(|(_, id)| *id)
                .or_else(|| self.document.parameter_named(name).map(Parameter::id))
        })
    }

    pub fn add_parameter(
        &mut self,
        name: impl Into<String>,
        expression: Expression,
    ) -> ParameterId {
        let id = ParameterId::from_raw(self.next_parameter_id);

        self.next_parameter_id = self.next_parameter_id.saturating_add(1);

        let name = name.into();

        self.added_parameters.push((name.clone(), id));
        self.edits.push(Edit::InsertParameter {
            index: self.parameter_count,
            parameter: Parameter::new(id, name, expression),
        });
        self.parameter_count += 1;
        id
    }

    pub fn add_owned_parameter(
        &mut self,
        name: impl Into<String>,
        expression: Expression,
        owner: ParameterOwner,
    ) -> ParameterId {
        let id = self.add_parameter(name, expression);

        if let Some(Edit::InsertParameter { parameter, .. }) = self.edits.last_mut() {
            parameter.owner = Some(owner);
        }
        id
    }

    pub fn add_feature(&mut self, name: impl Into<String>, kind: FeatureKind) -> FeatureId {
        let id = FeatureId::from_raw(self.next_feature_id);

        self.next_feature_id = self.next_feature_id.saturating_add(1);

        let mut feature = Feature::new(id, name.into(), kind);

        feature.group.clone_from(&self.inserted_group);
        self.edits.push(Edit::InsertFeature {
            index: self.next_feature_index,
            feature: Arc::new(feature),
        });
        self.next_feature_index += 1;
        id
    }

    pub fn add_copied_feature(&mut self, mut feature: Feature) -> FeatureId {
        let id = FeatureId::from_raw(self.next_feature_id);

        self.next_feature_id = self.next_feature_id.saturating_add(1);
        feature.set_id(id);

        if self.inserted_group.is_some() {
            feature.group.clone_from(&self.inserted_group);
        }

        self.edits.push(Edit::InsertFeature {
            index: self.next_feature_index,
            feature: Arc::new(feature),
        });
        self.next_feature_index += 1;
        id
    }

    pub fn edit(&mut self, edit: Edit) -> &mut Self {
        self.edits.push(edit);
        self
    }

    pub fn finish(self) -> Transaction {
        Transaction::new(self.label, self.edits)
    }
}

impl Document {
    pub fn transaction(&self, label: impl Into<String>) -> TransactionBuilder<'_> {
        TransactionBuilder {
            document: self,
            label: label.into(),
            edits: Vec::new(),
            added_parameters: Vec::new(),
            next_parameter_id: self.next_parameter_id,
            next_feature_id: self.next_feature_id,
            parameter_count: self.parameters.len(),
            next_feature_index: self.bar_index(),
            inserted_group: self.group_around(self.bar_index()),
            next_sketch_ids: BTreeMap::new(),
        }
    }

    pub fn apply(&mut self, transaction: Transaction) -> Result<Transaction, EditError> {
        self.apply_with(transaction, ParameterGraph::default())
    }

    pub(crate) fn replay(&mut self, transaction: Transaction) -> Result<Transaction, EditError> {
        self.apply_with(transaction, ParameterGraph::replaying())
    }

    fn apply_with(
        &mut self,
        transaction: Transaction,
        mut graph: ParameterGraph,
    ) -> Result<Transaction, EditError> {
        let before = self.clone();
        let mut inverse = Vec::with_capacity(transaction.edits.len());

        for edit in transaction.edits {
            match self.apply_edit(edit, &mut graph) {
                Ok(undo) => inverse.push(undo),

                Err(error) => {
                    *self = before;
                    return Err(error);
                }
            }
        }

        if let Err(error) = self.check_records(&before) {
            *self = before;
            return Err(error);
        }

        inverse.reverse();
        Ok(Transaction::new(transaction.label, inverse))
    }

    fn records(&self) -> usize {
        self.parameters().len() + self.features().len()
    }

    fn check_records(&self, before: &Self) -> Result<(), EditError> {
        let records = self.records();

        if records > MAX_RECORDS && records > before.records() {
            return Err(EditError::TooManyRecords { records });
        }
        Ok(())
    }

    pub fn check(&self, transaction: &Transaction) -> Result<(), EditError> {
        self.clone().apply(transaction.clone()).map(|_| ())
    }

    pub fn check_moves(&self, transaction: &Transaction) -> Result<(), EditError> {
        self.features.index_ties();

        let mut document = self.clone();
        let mut graph = ParameterGraph::default();

        for edit in transaction.edits() {
            if let Edit::MoveFeature { id, index } = edit {
                document.check_move_order(*id, *index, &mut graph.readings)?;
            }

            document.apply_edit(edit.clone(), &mut graph)?;
        }
        document.check_records(self)
    }

    fn apply_edit(&mut self, edit: Edit, graph: &mut ParameterGraph) -> Result<Edit, EditError> {
        let followed = followed_value(&edit);
        let rereads = self.changes_readings(&edit);
        let undo = self.apply_bare_edit(edit, graph)?;

        if rereads {
            graph.readings.changed();
        }

        if let Some(value) = followed {
            self.follow_active_configuration(value);
        }
        Ok(undo)
    }

    fn changes_readings(&self, edit: &Edit) -> bool {
        let measures = |id: &FeatureId| {
            self.feature(*id)
                .is_some_and(|feature| feature.kind.measurement().is_some())
        };
        match edit {
            Edit::RemoveParameter { .. } | Edit::SetParameterExpression { .. } => true,
            Edit::InsertFeature { feature, .. } => feature.kind.measurement().is_some(),
            Edit::RemoveFeature { id } => measures(id),
            Edit::SetFeatureKind { id, kind } => kind.measurement().is_some() || measures(id),
            _ => false,
        }
    }

    fn apply_bare_edit(
        &mut self,
        edit: Edit,
        graph: &mut ParameterGraph,
    ) -> Result<Edit, EditError> {
        match edit {
            Edit::InsertParameter { index, parameter } => {
                self.insert_parameter(index, parameter, graph)
            }

            Edit::RemoveParameter { id } => self.remove_parameter(id, graph),
            Edit::RenameParameter { id, name } => self.rename_parameter(id, name),

            Edit::SetParameterExpression { id, expression } => {
                self.set_parameter_expression(id, expression, graph)
            }

            Edit::MoveParameter { id, index } => self.move_parameter(id, index),
            Edit::SetParameterNote { id, note } => self.set_parameter_note(id, note),
            Edit::SetParameterOwner { id, owner } => self.set_parameter_owner(id, owner),

            Edit::InsertFeature { index, feature } => {
                self.insert_feature(index, feature, &mut graph.readings)
            }

            Edit::RemoveFeature { id } => self.remove_feature(id),
            Edit::RenameFeature { id, name } => self.rename_feature(id, name),
            Edit::MoveFeature { id, index } => self.move_feature(id, index, &mut graph.readings),
            Edit::SetFeatureHidden { id, hidden } => self.set_feature_hidden(id, hidden),

            Edit::SetFeatureSuppressed { id, suppressed } => {
                self.set_feature_suppressed(id, suppressed)
            }

            Edit::SetFeatureGroup { id, group } => self.set_feature_group(id, group),
            Edit::SetBodyAppearance { id, appearance } => self.set_body_appearance(id, appearance),
            Edit::SetFeaturePieces { id, pieces } => self.set_feature_pieces(id, pieces),
            Edit::SetPieceStandIns { id, stand_ins } => self.set_piece_stand_ins(id, stand_ins),
            Edit::SetRollbackBar { bar } => self.set_rollback_bar(bar),

            Edit::SetPrincipalShowing { geometry, showing } => {
                Ok(self.set_principal_showing(geometry, showing))
            }

            Edit::SetModelProperties { properties } => self.set_model_properties(*properties),
            Edit::SetSavedViews { views } => self.set_saved_views(*views),
            Edit::SetSelectionSets { sets } => self.set_selection_sets(*sets),
            Edit::SetDrawings { drawings } => self.set_drawings(*drawings),

            Edit::SetConfigurations { configurations } => {
                graph.rows_changed();
                self.set_configurations(*configurations)
            }

            Edit::SetActiveConfiguration { active } => {
                graph.rows_changed();
                self.set_active_configuration(active)
            }

            Edit::SetFeatureKind { id, kind } => {
                self.set_feature_kind(id, kind, &mut graph.readings)
            }

            Edit::SetSketchPlacement {
                feature,
                plane,
                attachment,
            } => self.set_sketch_placement(feature, plane, attachment),
            Edit::SetDimension {
                feature,
                constraint,
                value,
            } => self.set_dimension(feature, constraint, value),
            Edit::AddSketchEntity {
                feature,
                id,
                entity,
                construction,
                split_from,
            } => self.add_sketch_entity(feature, id, entity, construction, split_from),
            Edit::RemoveSketchEntity { feature, id } => self.remove_sketch_entity(feature, id),
            Edit::SetSketchEntity {
                feature,
                id,
                entity,
            } => self.set_sketch_entity(feature, id, entity),
            Edit::SetSketchConstruction {
                feature,
                id,
                construction,
            } => self.set_sketch_construction(feature, id, construction),
            Edit::SetSketchProjection {
                feature,
                id,
                source,
            } => self.set_sketch_projection(feature, id, source),
            Edit::AddSketchConstraint {
                feature,
                id,
                constraint,
                inactive,
                label,
            } => self.add_sketch_constraint(feature, id, constraint, inactive, label),

            Edit::RemoveSketchConstraint { feature, id } => {
                self.remove_sketch_constraint(feature, id)
            }

            Edit::SetSketchConstraintActive {
                feature,
                id,
                active,
            } => self.set_sketch_constraint_active(feature, id, active),
            Edit::SetSketchLabel {
                feature,
                id,
                offset,
            } => self.set_sketch_label(feature, id, offset),
            Edit::AddSketchText { feature, id, text } => self.add_sketch_text(feature, id, text),
            Edit::RemoveSketchText { feature, id } => self.remove_sketch_text(feature, id),
            Edit::SetSketchText { feature, id, text } => self.set_sketch_text(feature, id, text),
            Edit::AddSketchGear { feature, id, gear } => self.add_sketch_gear(feature, id, gear),
            Edit::RemoveSketchGear { feature, id } => self.remove_sketch_gear(feature, id),
            Edit::SetSketchGear { feature, id, gear } => self.set_sketch_gear(feature, id, gear),
        }
    }

    fn check_parameter_name(
        &self,
        name: &str,
        renaming: Option<ParameterId>,
    ) -> Result<(), EditError> {
        check_name(name)?;
        match self.parameter_named(name) {
            Some(existing) if Some(existing.id()) != renaming => {
                Err(EditError::DuplicateName(name.to_owned()))
            }

            _ => Ok(()),
        }
    }

    fn check_references(&self, expression: &Expression) -> Result<(), EditError> {
        self.check_parameters_exist(expression.parameters())
    }

    fn check_parameters_exist(
        &self,
        used: impl IntoIterator<Item = ParameterId>,
    ) -> Result<(), EditError> {
        if used.into_iter().all(|id| self.parameter(id).is_some()) {
            Ok(())
        } else {
            Err(EditError::MissingParameter)
        }
    }

    fn check_feature_references(&self, kind: &FeatureKind, index: usize) -> Result<(), EditError> {
        self.check_parameters_exist(kind.parameters())?;

        for used in kind.features() {
            check_storable(used.raw())?;

            if self
                .feature_index(used)
                .is_some_and(|position| position >= index)
            {
                return Err(EditError::MissingFeature);
            }
        }

        for body in kind
            .bodies_used()
            .into_iter()
            .filter_map(|id| self.feature(id.maker()))
        {
            if !body.makes_body() {
                return Err(EditError::NotABody(body.name.clone()));
            }
        }

        if let FeatureKind::Sketch(sketch) = kind {
            for source in sketch.projections.values() {
                check_reach(source)?;
            }

            for source in sketch
                .projected_sketches()
                .filter_map(|id| self.feature(id))
            {
                if source.kind.sketch().is_none() {
                    return Err(EditError::NotASketch(source.name.clone()));
                }
            }
        }

        for plane in kind
            .planes_used()
            .into_iter()
            .filter_map(|id| self.feature(id))
        {
            if !plane.kind.datum().is_some_and(Datum::is_plane) {
                return Err(EditError::NotAPlane(plane.name.clone()));
            }
        }

        for axis in kind
            .axes_used()
            .into_iter()
            .filter_map(|id| self.feature(id))
        {
            if !axis.kind.datum().is_some_and(Datum::is_axis) {
                return Err(EditError::NotAnAxis(axis.name.clone()));
            }
        }

        for frame in kind
            .frames_used()
            .into_iter()
            .filter_map(|id| self.feature(id))
        {
            if !frame.kind.datum().is_some_and(Datum::is_frame) {
                return Err(EditError::NotACoordinateSystem(frame.name.clone()));
            }
        }

        for point in kind
            .points_used()
            .into_iter()
            .filter_map(|id| self.feature(id))
        {
            if !point.kind.datum().is_some_and(Datum::is_point) {
                return Err(EditError::NotAPoint(point.name.clone()));
            }
        }

        for sketch in kind
            .reference_sketches()
            .into_iter()
            .filter_map(|id| self.feature(id))
        {
            if sketch.kind.sketch().is_none() {
                return Err(EditError::NotASketch(sketch.name.clone()));
            }
        }

        let Some(solid) = kind.solid() else {
            return Ok(());
        };
        let Some(sketch) = self.feature(solid.sketch()) else {
            return Ok(());
        };
        let Some(definition) = sketch.kind.sketch() else {
            return Err(EditError::NotASketch(sketch.name.clone()));
        };

        if let Some(axis) = solid.axis_line()
            && definition.line_direction(axis).is_none()
        {
            return Err(EditError::AxisNotALine(sketch.name.clone()));
        }
        Ok(())
    }

    fn set_feature_kind(
        &mut self,
        id: FeatureId,
        kind: FeatureKind,
        readings: &mut Readings,
    ) -> Result<Edit, EditError> {
        let kind = settled_kind(kind);
        let index = self.feature_position(id)?;
        let existing = self.feature(id).ok_or(EditError::MissingFeature)?;
        let name = existing.name.clone();

        let same_kind = match (&existing.kind, &kind) {
            (FeatureKind::Solid(old), FeatureKind::Solid(new)) => old.same_kind(new),
            (FeatureKind::Datum(old), FeatureKind::Datum(new)) => old.same_kind(new),
            (FeatureKind::Blend(_), FeatureKind::Blend(_))
            | (FeatureKind::Shell(_), FeatureKind::Shell(_))
            | (FeatureKind::OffsetFace(_), FeatureKind::OffsetFace(_))
            | (FeatureKind::MoveFace(_), FeatureKind::MoveFace(_))
            | (FeatureKind::Draft(_), FeatureKind::Draft(_))
            | (FeatureKind::ReplaceFace(_), FeatureKind::ReplaceFace(_))
            | (FeatureKind::DeleteFace(_), FeatureKind::DeleteFace(_))
            | (FeatureKind::Emboss(_), FeatureKind::Emboss(_))
            | (FeatureKind::SplitFace(_), FeatureKind::SplitFace(_))
            | (FeatureKind::Primitive(_), FeatureKind::Primitive(_))
            | (FeatureKind::Pipe(_), FeatureKind::Pipe(_))
            | (FeatureKind::Loft(_), FeatureKind::Loft(_))
            | (FeatureKind::Coil(_), FeatureKind::Coil(_))
            | (FeatureKind::Helix(_), FeatureKind::Helix(_))
            | (FeatureKind::Rib(_), FeatureKind::Rib(_))
            | (FeatureKind::Thread(_), FeatureKind::Thread(_))
            | (FeatureKind::Combine(_), FeatureKind::Combine(_))
            | (FeatureKind::Move(_), FeatureKind::Move(_))
            | (FeatureKind::Mate(_), FeatureKind::Mate(_))
            | (FeatureKind::Mirror(_), FeatureKind::Mirror(_))
            | (FeatureKind::Split(_), FeatureKind::Split(_))
            | (FeatureKind::Scale(_), FeatureKind::Scale(_))
            | (FeatureKind::Hole(_), FeatureKind::Hole(_))
            | (FeatureKind::Pattern(_), FeatureKind::Pattern(_))
            | (FeatureKind::Import(_), FeatureKind::Import(_))
            | (FeatureKind::Remove(_), FeatureKind::Remove(_))
            | (FeatureKind::Measurement(_), FeatureKind::Measurement(_))
            | (FeatureKind::ReferenceImage(_), FeatureKind::ReferenceImage(_)) => true,
            _ => false,
        };

        if !same_kind {
            return Err(EditError::KindChange(name));
        }

        let separated = existing.separates_pieces();
        let mut changed = existing.clone();

        changed.kind = kind.clone();
        self.check_feature_references(&kind, index)?;
        self.check_measurement_order(
            &Feature::new(id, name.clone(), kind.clone()),
            index,
            readings,
        )?;
        self.reserve_past_references(&kind);

        if !changed.makes_body() {
            let users = self.users_of_bodies_made_by(id);

            if !users.is_empty() {
                return Err(EditError::BodyInUse {
                    name,
                    users: list_names(&users),
                });
            }
        }

        if changed.separates_pieces() != separated {
            self.check_pieces_unused(&changed)?;
        }

        let feature = self.feature_mut(id)?;
        let previous = std::mem::replace(&mut feature.kind, kind);
        Ok(Edit::SetFeatureKind { id, kind: previous })
    }

    fn users_of_bodies_made_by(&self, id: FeatureId) -> Vec<String> {
        self.features()
            .filter(|other| {
                other
                    .kind
                    .bodies_used()
                    .iter()
                    .any(|body| body.maker() == id)
            })
            .map(|other| other.name.clone())
            .collect()
    }

    fn check_pieces_unused(&self, feature: &Feature) -> Result<(), EditError> {
        let users = self.users_of_bodies_made_by(feature.id());
        if users.is_empty() {
            Ok(())
        } else {
            Err(EditError::PiecesInUse {
                name: feature.name.clone(),
                users: list_names(&users),
            })
        }
    }

    fn set_feature_pieces(&mut self, id: FeatureId, pieces: Pieces) -> Result<Edit, EditError> {
        let existing = self.feature(id).ok_or(EditError::MissingFeature)?;
        let mut changed = existing.clone();

        changed.pieces = pieces;

        if changed.separates_pieces() != existing.separates_pieces() {
            self.check_pieces_unused(existing)?;
        }

        let feature = self.unindexed_mut(id)?;
        let previous = std::mem::replace(feature.pieces, pieces);
        Ok(Edit::SetFeaturePieces {
            id,
            pieces: previous,
        })
    }

    fn set_piece_stand_ins(
        &mut self,
        id: FeatureId,
        stand_ins: PieceStandIns,
    ) -> Result<Edit, EditError> {
        let feature = self.unindexed_mut(id)?;
        let previous = std::mem::replace(feature.piece_stand_ins, stand_ins);
        Ok(Edit::SetPieceStandIns {
            id,
            stand_ins: previous,
        })
    }

    fn set_sketch_placement(
        &mut self,
        id: FeatureId,
        plane: Plane,
        attachment: Option<SketchAttachment>,
    ) -> Result<Edit, EditError> {
        let index = self.feature_position(id)?;
        let existing = self.feature(id).ok_or(EditError::MissingFeature)?;
        let FeatureKind::Sketch(sketch) = &existing.kind else {
            return Err(EditError::NotASketch(existing.name.clone()));
        };
        let mut placed = sketch.clone();

        placed.sketch.set_plane(plane);
        placed.attachment = attachment;

        let kind = FeatureKind::Sketch(placed);

        self.check_feature_references(&kind, index)?;
        self.reserve_past_references(&kind);

        let feature = self.feature_mut(id)?;
        let previous = std::mem::replace(&mut feature.kind, kind);
        let FeatureKind::Sketch(previous) = previous else {
            return Err(EditError::NotASketch(feature.name.clone()));
        };
        Ok(Edit::SetSketchPlacement {
            feature: id,
            plane: previous.sketch.plane(),
            attachment: previous.attachment,
        })
    }

    fn parameter_position(&self, id: ParameterId) -> Result<usize, EditError> {
        self.parameters
            .position(id)
            .ok_or(EditError::MissingParameter)
    }

    fn feature_position(&self, id: FeatureId) -> Result<usize, EditError> {
        self.feature_index(id).ok_or(EditError::MissingFeature)
    }

    fn unindexed_mut(&mut self, id: FeatureId) -> Result<Unindexed<'_>, EditError> {
        self.features
            .unindexed_by_id(id)
            .ok_or(EditError::MissingFeature)
    }

    fn feature_mut(&mut self, id: FeatureId) -> Result<&mut Feature, EditError> {
        self.features
            .get_mut_by_id(id)
            .map(Arc::make_mut)
            .ok_or(EditError::MissingFeature)
    }

    fn insert_parameter(
        &mut self,
        index: usize,
        mut parameter: Parameter,
        graph: &mut ParameterGraph,
    ) -> Result<Edit, EditError> {
        parameter.owner = parameter.owner.map(ParameterOwner::checked).transpose()?;

        if self.parameter(parameter.id()).is_some() {
            return Err(EditError::DuplicateId);
        }

        check_storable(parameter.id().raw())?;

        if index > self.parameters.len() {
            return Err(EditError::OutOfRange(index));
        }

        self.check_parameter_name(&parameter.name, None)?;
        check_note(&parameter.note)?;
        self.check_references(&parameter.expression)?;
        self.check_reading_order(parameter.id(), &parameter.expression, &mut graph.readings)?;

        let id = parameter.id();

        self.next_parameter_id = self.next_parameter_id.max(id.raw().saturating_add(1));
        graph.inserted(id, &parameter.expression);
        self.parameters.insert(index, parameter);
        Ok(Edit::RemoveParameter { id })
    }

    fn remove_parameter(
        &mut self,
        id: ParameterId,
        graph: &mut ParameterGraph,
    ) -> Result<Edit, EditError> {
        let index = self.parameter_position(id)?;
        let used = graph.of(self).has_users(id)
            || self
                .features
                .iter()
                .any(|feature| feature.uses_parameter(id))
            || self
                .configurations
                .parameters_named()
                .any(|named| named == id)
            || self.drawings.parameters().any(|named| named == id);

        if used {
            self.can_remove_parameter(id)?;
        }

        graph.removed(id);

        let parameter = self
            .parameters
            .remove(index)
            .ok_or(EditError::MissingParameter)?;
        Ok(Edit::InsertParameter { index, parameter })
    }

    fn move_parameter(&mut self, id: ParameterId, index: usize) -> Result<Edit, EditError> {
        let from = self.parameter_position(id)?;

        if index >= self.parameters.len() {
            return Err(EditError::OutOfRange(index));
        }

        let parameter = self
            .parameters
            .remove(from)
            .ok_or(EditError::MissingParameter)?;

        self.parameters.insert(index, parameter);
        Ok(Edit::MoveParameter { id, index: from })
    }

    fn set_parameter_note(&mut self, id: ParameterId, note: String) -> Result<Edit, EditError> {
        let note = note.trim().to_owned();

        check_note(&note)?;

        let previous = self
            .parameters
            .set_note(id, note)
            .ok_or(EditError::MissingParameter)?;
        Ok(Edit::SetParameterNote { id, note: previous })
    }

    fn set_parameter_owner(
        &mut self,
        id: ParameterId,
        owner: Option<ParameterOwner>,
    ) -> Result<Edit, EditError> {
        let owner = owner.map(ParameterOwner::checked).transpose()?;
        let previous = self
            .parameters
            .set_owner(id, owner)
            .ok_or(EditError::MissingParameter)?;
        Ok(Edit::SetParameterOwner {
            id,
            owner: previous,
        })
    }

    fn rename_parameter(&mut self, id: ParameterId, name: String) -> Result<Edit, EditError> {
        self.check_parameter_name(&name, Some(id))?;

        let previous = self
            .parameters
            .rename(id, name)
            .ok_or(EditError::MissingParameter)?;
        Ok(Edit::RenameParameter { id, name: previous })
    }

    fn set_parameter_expression(
        &mut self,
        id: ParameterId,
        expression: Expression,
        graph: &mut ParameterGraph,
    ) -> Result<Edit, EditError> {
        self.parameter_position(id)?;
        self.check_references(&expression)?;
        self.check_reading_order(id, &expression, &mut graph.readings)?;

        if let Some(cycle) = graph.of(self).cycle(id, &expression) {
            return Err(EditError::Cycle {
                name: self.parameter_name(id).unwrap_or_default().to_owned(),
                path: self.cycle_path(&cycle),
            });
        }

        if let Some((row, cycle)) = graph.row_cycle(self, id, &expression) {
            return Err(self.configuration_cycle(row, &cycle));
        }

        graph.of(self).set(id, &expression);

        let previous = self
            .parameters
            .replace_expression(id, expression)
            .ok_or(EditError::MissingParameter)?;
        Ok(Edit::SetParameterExpression {
            id,
            expression: previous,
        })
    }

    pub fn can_remove_parameter(&self, id: ParameterId) -> Result<(), EditError> {
        self.parameter_position(id)?;

        let users = self.parameter_users(id);

        if users.is_empty() {
            return Ok(());
        }
        Err(EditError::ParameterInUse {
            name: self.parameter_name(id).unwrap_or_default().to_owned(),
            users: list_names(&users),
        })
    }

    fn insert_feature(
        &mut self,
        index: usize,
        mut feature: Arc<Feature>,
        readings: &mut Readings,
    ) -> Result<Edit, EditError> {
        if self.feature(feature.id()).is_some() {
            return Err(EditError::DuplicateId);
        }

        check_storable(feature.id().raw())?;

        if index > self.features.len() {
            return Err(EditError::OutOfRange(index));
        }

        let trimmed = feature.name.trim();

        if trimmed.is_empty() {
            return Err(EditError::EmptyFeatureName);
        }

        if trimmed.len() != feature.name.len() {
            let trimmed = trimmed.to_owned();

            Arc::make_mut(&mut feature).name = trimmed;
        }

        self.check_feature_name(&feature.name, feature.id())?;

        if feature.kind.features().contains(&feature.id()) {
            return Err(EditError::MissingFeature);
        }

        self.check_feature_references(&feature.kind, index)?;
        self.check_users_below(&feature, index)?;
        self.check_measurement_order(&feature, index, readings)?;

        let appearance = feature.appearance.clone().settled();

        if appearance != feature.appearance {
            Arc::make_mut(&mut feature).appearance = appearance;
        }

        if matches!(
            feature.kind,
            FeatureKind::Pattern(_)
                | FeatureKind::Move(_)
                | FeatureKind::Mirror(_)
                | FeatureKind::Mate(_)
                | FeatureKind::SplitFace(_)
                | FeatureKind::Blend(_)
                | FeatureKind::ReferenceImage(_)
        ) {
            let kind = settled_kind(feature.kind.clone());

            if kind != feature.kind {
                Arc::make_mut(&mut feature).kind = kind;
            }
        }

        let piece_looks = feature.piece_looks.clone().settled();

        if piece_looks != feature.piece_looks {
            Arc::make_mut(&mut feature).piece_looks = piece_looks;
        }

        check_appearance(&feature.appearance)?;

        for (_, appearance) in feature.piece_looks.appearances() {
            check_appearance(appearance)?;
        }

        self.check_parameters_exist(feature.parameters())?;

        let id = feature.id();

        self.next_feature_id = self.next_feature_id.max(id.raw().saturating_add(1));
        self.reserve_past_references(&feature.kind);
        self.features.insert(index, feature);
        Ok(Edit::RemoveFeature { id })
    }

    fn check_users_below(&self, feature: &Feature, index: usize) -> Result<(), EditError> {
        let highest_user = self
            .features
            .users_of(feature.id())
            .iter()
            .filter_map(|user| self.features.position(*user))
            .filter(|position| *position < index)
            .min();
        match highest_user.and_then(|position| self.features.get(position)) {
            Some(user) => Err(EditError::BelowUser {
                name: feature.name.clone(),
                other: user.name.clone(),
            }),
            None => Ok(()),
        }
    }

    fn reserve_past_references(&mut self, kind: &FeatureKind) {
        let beyond = kind
            .features()
            .into_iter()
            .map(|used| used.raw().saturating_add(1))
            .max()
            .unwrap_or(0);

        self.next_feature_id = self.next_feature_id.max(beyond);
        self.reserve_named_entities(kind);
    }

    fn remove_feature(&mut self, id: FeatureId) -> Result<Edit, EditError> {
        let index = self.feature_position(id)?;

        if self.rollback == RollbackBar::Before(id) {
            return Err(EditError::RollbackBarAbove(self.feature_name(id)));
        }

        let feature = self
            .features
            .remove(index)
            .ok_or(EditError::MissingFeature)?;
        Ok(Edit::InsertFeature { index, feature })
    }

    fn rename_feature(&mut self, id: FeatureId, name: String) -> Result<Edit, EditError> {
        let name = name.trim().to_owned();

        if name.is_empty() {
            return Err(EditError::EmptyFeatureName);
        }

        self.check_feature_name(&name, id)?;

        let feature = self.feature_mut(id)?;
        let previous = std::mem::replace(&mut feature.name, name);
        Ok(Edit::RenameFeature { id, name: previous })
    }

    fn set_feature_hidden(&mut self, id: FeatureId, hidden: bool) -> Result<Edit, EditError> {
        let feature = self.unindexed_mut(id.maker())?;
        let previous = match id.piece_key() {
            Some(key) => feature.piece_looks.set_hidden(key, hidden),
            None => std::mem::replace(feature.hidden, hidden),
        };
        Ok(Edit::SetFeatureHidden {
            id,
            hidden: previous,
        })
    }

    fn set_feature_suppressed(
        &mut self,
        id: FeatureId,
        suppressed: bool,
    ) -> Result<Edit, EditError> {
        let feature = self.unindexed_mut(id)?;
        let previous = std::mem::replace(feature.suppressed, suppressed);
        Ok(Edit::SetFeatureSuppressed {
            id,
            suppressed: previous,
        })
    }

    fn set_feature_group(
        &mut self,
        id: FeatureId,
        group: Option<String>,
    ) -> Result<Edit, EditError> {
        let group = group.as_deref().and_then(group_name);

        if let Some(name) = &group {
            let length = name.chars().count();

            if length > MAX_GROUP_NAME_CHARS {
                return Err(EditError::GroupNameTooLong(length));
            }
        }

        let feature = self.unindexed_mut(id)?;
        let previous = std::mem::replace(feature.group, group);
        Ok(Edit::SetFeatureGroup {
            id,
            group: previous,
        })
    }

    fn set_body_appearance(
        &mut self,
        id: FeatureId,
        appearance: BodyAppearance,
    ) -> Result<Edit, EditError> {
        let appearance = appearance.settled();
        let existing = self.feature(id.maker()).ok_or(EditError::MissingFeature)?;

        if !existing.makes_body() {
            return Err(EditError::NotABody(existing.name.clone()));
        }

        check_appearance(&appearance)?;
        self.check_parameters_exist(appearance.parameters())?;

        let previous = match id.piece_key() {
            Some(key) => {
                let inherited = self
                    .feature(id.maker())
                    .ok_or(EditError::MissingFeature)?
                    .inherited_piece_appearance();
                self.unindexed_mut(id.maker())?
                    .piece_looks
                    .set_appearance(key, appearance, &inherited)
            }

            None => std::mem::replace(self.unindexed_mut(id.maker())?.appearance, appearance),
        };
        Ok(Edit::SetBodyAppearance {
            id,
            appearance: previous,
        })
    }

    fn set_rollback_bar(&mut self, bar: RollbackBar) -> Result<Edit, EditError> {
        if let RollbackBar::Before(feature) = bar {
            self.feature_position(feature)?;
        }

        let previous = std::mem::replace(&mut self.rollback, bar);
        Ok(Edit::SetRollbackBar { bar: previous })
    }

    fn set_model_properties(&mut self, properties: ModelProperties) -> Result<Edit, EditError> {
        let properties = properties.normalized();

        if let Some((property, length)) = properties.too_long() {
            return Err(EditError::PropertyTooLong { property, length });
        }

        let previous = std::mem::replace(&mut self.properties, Arc::new(properties));
        Ok(Edit::SetModelProperties {
            properties: Box::new(Arc::unwrap_or_clone(previous)),
        })
    }

    fn set_saved_views(&mut self, views: SavedViews) -> Result<Edit, EditError> {
        let views = views.normalized();

        if views.named.len() > MAX_SAVED_VIEWS {
            return Err(EditError::TooManyViews);
        }

        for (index, named) in views.named.iter().enumerate() {
            let length = named.name.chars().count();

            if length == 0 {
                return Err(EditError::ViewNameEmpty);
            }

            if length > MAX_VIEW_NAME_CHARS {
                return Err(EditError::ViewNameTooLong { length });
            }

            let repeated = views
                .named
                .iter()
                .take(index)
                .any(|other| other.name.to_lowercase() == named.name.to_lowercase());

            if repeated {
                return Err(EditError::ViewNameTaken(named.name.clone()));
            }
        }

        if let Some(name) = views.unusable() {
            return Err(EditError::ViewNotUsable(name.to_owned()));
        }

        let previous = std::mem::replace(&mut self.views, Arc::new(views));
        Ok(Edit::SetSavedViews {
            views: Box::new(Arc::unwrap_or_clone(previous)),
        })
    }

    fn set_selection_sets(&mut self, sets: SelectionSets) -> Result<Edit, EditError> {
        if sets.sets.len() > MAX_SELECTION_SETS {
            return Err(EditError::TooManySets);
        }

        if let Some(set) = sets
            .sets
            .iter()
            .find(|set| set.members.len() > MAX_SET_MEMBERS)
        {
            return Err(EditError::SetTooLarge {
                name: set.name.clone(),
                members: set.members.len(),
            });
        }

        let sets = sets.normalized();

        for (index, set) in sets.sets.iter().enumerate() {
            let length = set.name.chars().count();

            if length == 0 {
                return Err(EditError::SetNameEmpty);
            }

            if length > MAX_SET_NAME_CHARS {
                return Err(EditError::SetNameTooLong { length });
            }

            let repeated = sets
                .sets
                .iter()
                .take(index)
                .any(|other| other.name.to_lowercase() == set.name.to_lowercase());

            if repeated {
                return Err(EditError::SetNameTaken(set.name.clone()));
            }

            if set.members.is_empty() {
                return Err(EditError::SetEmpty(set.name.clone()));
            }
        }

        for body in sets.bodies() {
            check_storable(body.maker().raw())?;
        }

        let beyond = sets
            .bodies()
            .map(|body| body.maker().raw().saturating_add(1))
            .max()
            .unwrap_or(0);

        self.next_feature_id = self.next_feature_id.max(beyond);

        let previous = std::mem::replace(&mut self.selection_sets, Arc::new(sets));
        Ok(Edit::SetSelectionSets {
            sets: Box::new(Arc::unwrap_or_clone(previous)),
        })
    }

    fn set_drawings(&mut self, drawings: Drawings) -> Result<Edit, EditError> {
        let mut drawings = drawings.checked(self)?;

        for body in drawings.bodies() {
            check_storable(body.maker().raw())?;
        }

        for feature in drawings
            .callout_features()
            .chain(drawings.section_datums())
            .chain(drawings.section_face_bodies())
            .chain(drawings.auxiliary_bodies())
        {
            check_storable(feature.maker().raw())?;
        }

        let beyond = drawings
            .bodies()
            .chain(drawings.callout_features())
            .chain(drawings.section_datums())
            .chain(drawings.section_face_bodies())
            .chain(drawings.auxiliary_bodies())
            .map(|body| body.maker().raw().saturating_add(1))
            .max()
            .unwrap_or(0);

        self.next_feature_id = self.next_feature_id.max(beyond);
        drawings.next_id = drawings.first_free_id().max(self.drawings.first_free_id());

        for drawing in &mut drawings.drawings {
            let current = self
                .drawings
                .get(drawing.id)
                .map_or(0, Drawing::first_free_annotation);

            drawing.next_annotation = drawing.first_free_annotation().max(current);
        }

        let previous = std::mem::replace(&mut self.drawings, Arc::new(drawings));
        Ok(Edit::SetDrawings {
            drawings: Box::new(Arc::unwrap_or_clone(previous)),
        })
    }

    fn set_configurations(&mut self, configurations: Configurations) -> Result<Edit, EditError> {
        let mut configurations = configurations.checked()?;

        let live = self.live_settings_of(&configurations.values);

        if let Some(active) = configurations.active
            && let Some(row) = configurations.rows.iter_mut().find(|row| row.id == active)
        {
            row.settings.retain(|value, _| live.contains_key(value));
            row.settings.extend(live);
        }

        for id in configurations.parameters_named() {
            check_storable(id.raw())?;
        }

        for id in configurations.features_named() {
            check_storable(id.maker().raw())?;
        }

        check_storable(configurations.next_id)?;

        let parameters_beyond = configurations
            .parameters_named()
            .map(|id| id.raw().saturating_add(1))
            .max()
            .unwrap_or(0);
        let features_beyond = configurations
            .features_named()
            .map(|id| id.maker().raw().saturating_add(1))
            .max()
            .unwrap_or(0);

        self.next_parameter_id = self.next_parameter_id.max(parameters_beyond);
        self.next_feature_id = self.next_feature_id.max(features_beyond);
        configurations.next_id = configurations.next_id.max(self.configurations.next_id);

        let previous = std::mem::replace(&mut self.configurations, Arc::new(configurations));
        Ok(Edit::SetConfigurations {
            configurations: Box::new(Arc::unwrap_or_clone(previous)),
        })
    }

    fn set_active_configuration(
        &mut self,
        active: Option<ConfigurationId>,
    ) -> Result<Edit, EditError> {
        if let Some(id) = active {
            let row = self
                .configurations
                .row(id)
                .ok_or(EditError::MissingConfiguration)?;

            if self.out_of_step(row).is_some() {
                return Err(EditError::ConfigurationOutOfStep(row.name.clone()));
            }
        }

        let before = Arc::clone(&self.configurations);

        if self.configurations.active != active {
            Arc::make_mut(&mut self.configurations).active = active;
        }

        let columns = self.configurations.values.clone();

        if self.settle_active_row(&columns) {
            return Ok(Edit::SetConfigurations {
                configurations: Box::new(Arc::unwrap_or_clone(before)),
            });
        }
        Ok(Edit::SetActiveConfiguration {
            active: before.active,
        })
    }

    fn follow_active_configuration(&mut self, value: FollowedValue) {
        let columns: Vec<ConfiguredValue> = self
            .configurations
            .values
            .iter()
            .copied()
            .filter(|column| value.covers(*column))
            .collect();

        self.settle_active_row(&columns);
    }

    fn settle_active_row(&mut self, columns: &[ConfiguredValue]) -> bool {
        let Some(active) = self.configurations.active else {
            return false;
        };
        let mut settled = false;

        for column in columns {
            let live = self.live_setting(*column);
            let held = self
                .configurations
                .row(active)
                .and_then(|row| row.setting(*column));

            if held == live.as_ref() {
                continue;
            }

            if let Some(row) = Arc::make_mut(&mut self.configurations)
                .rows
                .iter_mut()
                .find(|row| row.id == active)
            {
                match live {
                    Some(live) => row.settings.insert(*column, live),
                    None => row.settings.remove(column),
                };

                settled = true;
            }
        }
        settled
    }

    fn set_principal_showing(
        &mut self,
        geometry: PrincipalGeometry,
        showing: PrincipalShowing,
    ) -> Edit {
        let previous = match showing {
            PrincipalShowing::WhenNeeded => self.principal_showing.remove(&geometry),

            PrincipalShowing::Shown | PrincipalShowing::Hidden => {
                self.principal_showing.insert(geometry, showing)
            }
        };
        Edit::SetPrincipalShowing {
            geometry,
            showing: previous.unwrap_or_default(),
        }
    }

    fn check_feature_name(&self, name: &str, id: FeatureId) -> Result<(), EditError> {
        if self.features.name_taken_besides(name, id) {
            return Err(EditError::DuplicateFeatureName(name.to_owned()));
        }
        Ok(())
    }

    fn move_feature(
        &mut self,
        id: FeatureId,
        index: usize,
        readings: &mut Readings,
    ) -> Result<Edit, EditError> {
        let from = self.feature_position(id)?;

        if index >= self.features.len() {
            return Err(EditError::OutOfRange(index));
        }

        self.check_passing(id, index, Tie::Use, readings)?;
        self.features.move_to(from, index);
        Ok(Edit::MoveFeature { id, index: from })
    }

    fn feature_name(&self, id: FeatureId) -> String {
        self.feature(id)
            .map(|feature| feature.name.clone())
            .unwrap_or_default()
    }

    fn below_user(&self, user: &str, through: Vec<String>, measurement: FeatureId) -> EditError {
        let measurement = self.feature_name(measurement);
        let parameter = through.first().cloned().unwrap_or_default();
        let mut path = vec![user.to_owned()];

        path.extend(through);
        path.extend([measurement.clone(), user.to_owned()]);
        EditError::MeasurementBelowUser {
            feature: user.to_owned(),
            parameter,
            measurement,
            path: path.join(" → "),
        }
    }

    fn reading_path(&self, from: ParameterId, measurement: FeatureId) -> Vec<String> {
        self.feature(measurement)
            .and_then(|feature| feature.kind.measurement()?.parameter)
            .and_then(|measured| self.parameter_path(from, measured))
            .unwrap_or_default()
    }

    fn check_reading_order(
        &self,
        parameter: ParameterId,
        expression: &Expression,
        readings: &mut Readings,
    ) -> Result<(), EditError> {
        let used = expression.parameters();

        if used.is_empty() || self.features.measures_nothing() {
            return Ok(());
        }

        let read: Vec<(ParameterId, FeatureId)> = used
            .into_iter()
            .flat_map(|used| {
                readings
                    .of(self, used)
                    .into_iter()
                    .map(move |measurement| (used, measurement))
            })
            .collect();

        if read.is_empty() {
            return Ok(());
        }

        for user in self.reading_users(parameter) {
            let at = self.feature_index(user.id()).unwrap_or(usize::MAX);
            let below = read.iter().find(|(_, measurement)| {
                self.feature_index(*measurement)
                    .is_none_or(|position| position >= at)
            });

            if let Some((used, measurement)) = below {
                let mut through: Vec<String> = user
                    .kind
                    .parameters()
                    .into_iter()
                    .find_map(|candidate| self.parameter_path(candidate, parameter))
                    .unwrap_or_default();

                through.extend(self.reading_path(*used, *measurement));
                return Err(self.below_user(&user.name, through, *measurement));
            }
        }
        Ok(())
    }

    pub(crate) fn check_measurements_above(
        &self,
        readings: &mut Readings,
        user: &str,
        id: FeatureId,
        used: impl IntoIterator<Item = ParameterId>,
        index: usize,
    ) -> Result<(), EditError> {
        if self.features.measures_nothing() {
            return Ok(());
        }

        for parameter in used {
            let below = readings
                .of(self, parameter)
                .into_iter()
                .filter(|other| *other != id)
                .find(|measurement| {
                    self.feature_index(*measurement)
                        .is_some_and(|position| position >= index)
                });

            if let Some(measurement) = below {
                let through = self.reading_path(parameter, measurement);

                return Err(self.below_user(user, through, measurement));
            }
        }
        Ok(())
    }

    fn check_measurement_order(
        &self,
        feature: &Feature,
        index: usize,
        readings: &mut Readings,
    ) -> Result<(), EditError> {
        let used = feature.kind.parameters();

        if used.is_empty() && feature.kind.measurement().is_none() {
            return Ok(());
        }

        let id = feature.id();

        self.check_measurements_above(readings, &feature.name, id, used, index)?;

        let Some(parameter) = feature
            .kind
            .measurement()
            .and_then(|measurement| measurement.parameter)
        else {
            return Ok(());
        };

        if let Some(other) = self.measured_by(parameter).filter(|other| *other != id) {
            return Err(EditError::ParameterMeasuredTwice {
                parameter: self
                    .parameter_name(parameter)
                    .unwrap_or_default()
                    .to_owned(),
                measurement: self.feature_name(other),
            });
        }

        let above: BTreeSet<FeatureId> = self
            .features()
            .take(index)
            .map(Feature::id)
            .filter(|other| *other != id)
            .collect();
        let Some(user) = self
            .reading_users(parameter)
            .into_iter()
            .find(|user| above.contains(&user.id()))
        else {
            return Ok(());
        };
        let through = user
            .kind
            .parameters()
            .into_iter()
            .find_map(|candidate| self.parameter_path(candidate, parameter))
            .unwrap_or_default();
        let mut path = vec![user.name.clone()];

        path.extend(through.iter().cloned());
        path.extend([feature.name.clone(), user.name.clone()]);
        Err(EditError::MeasurementBelowUser {
            feature: user.name.clone(),
            parameter: through.first().cloned().unwrap_or_default(),
            measurement: feature.name.clone(),
            path: path.join(" → "),
        })
    }
}
