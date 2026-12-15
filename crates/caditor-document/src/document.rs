use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, VecDeque},
    fmt,
    sync::Arc,
};

use caditor_expression::{Expression, ParameterId, ParseError};
use caditor_kernel::FaceReference;
use caditor_sketch::{EntityId, Sketch};

use crate::{
    attachment::{FaceAttachment, SketchAttachment, SketchFeature},
    blend::Blend,
    body_appearance::BodyAppearance,
    body_pieces::{PieceKey, PieceLooks, PieceStandIns, Pieces},
    coil::Coil,
    combine::Combine,
    configurations::{ConfigurationId, Configurations},
    datum::{
        AxisReference, Datum, PlaneReference, PointReference, PrincipalGeometry, PrincipalShowing,
    },
    delete_face::DeleteFace,
    draft::Draft,
    drawings::{DrawingId, Drawings},
    edit::{Edit, Transaction},
    emboss::Emboss,
    feature_list::FeatureList,
    helix::Helix,
    hole::Hole,
    import::Import,
    loft::Loft,
    mate::Mate,
    measurement::Measurement,
    mirror::Mirror,
    model_parameters::ParameterOwner,
    move_face::MoveFace,
    movement::Move,
    offset_face::OffsetFace,
    parameter_list::ParameterList,
    pattern::Pattern,
    pipe::Pipe,
    primitive::Primitive,
    projection::ProjectionSource,
    properties::ModelProperties,
    reference_image::ReferenceImage,
    removal::Remove,
    replace_face::ReplaceFace,
    rib::Rib,
    scaling::Scale,
    selection_sets::SelectionSets,
    shell::Shell,
    solid::{BodyOperation, SolidFeature},
    split::Split,
    split_face::SplitFace,
    thread::{Thread, ThreadForm},
    views::SavedViews,
};

pub const FIRST_UNSTORABLE_ID: u64 = 1 << 63;

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub struct FeatureId(u64);

const PIECE_MARK: u64 = FIRST_UNSTORABLE_ID;
const PIECE_KEY_BITS: u32 = u32::BITS;
const FIRST_MAKER_WITHOUT_PIECES: u64 = 1 << (u64::BITS - 1 - PIECE_KEY_BITS);

impl FeatureId {
    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u64 {
        self.0
    }

    pub fn piece(self, key: PieceKey) -> Option<Self> {
        (self.0 < FIRST_MAKER_WITHOUT_PIECES)
            .then(|| Self(PIECE_MARK | (self.0 << PIECE_KEY_BITS) | u64::from(key.raw())))
    }

    pub fn piece_key(self) -> Option<PieceKey> {
        if self.0 & PIECE_MARK == 0 {
            return None;
        }
        u32::try_from(self.0 & u64::from(u32::MAX))
            .ok()
            .map(PieceKey::from_raw)
    }

    pub fn is_piece(self) -> bool {
        self.0 & PIECE_MARK != 0
    }

    pub fn maker(self) -> Self {
        if self.is_piece() {
            Self((self.0 & !PIECE_MARK) >> PIECE_KEY_BITS)
        } else {
            self
        }
    }
}

impl fmt::Display for FeatureId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Parameter {
    id: ParameterId,
    pub name: String,
    pub expression: Expression,
    pub note: String,
    pub owner: Option<ParameterOwner>,
}

impl Parameter {
    pub fn new(id: ParameterId, name: String, expression: Expression) -> Self {
        Self {
            id,
            name,
            expression,
            note: String::new(),
            owner: None,
        }
    }

    #[must_use]
    pub fn with_owner(mut self, owner: ParameterOwner) -> Self {
        self.owner = Some(owner);
        self
    }

    #[must_use]
    pub fn with_note(mut self, note: String) -> Self {
        self.note = note;
        self
    }

    pub fn id(&self) -> ParameterId {
        self.id
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum FeatureKind {
    Sketch(SketchFeature),
    Solid(SolidFeature),
    Blend(Blend),
    Shell(Shell),
    OffsetFace(OffsetFace),
    MoveFace(MoveFace),
    Draft(Draft),
    ReplaceFace(ReplaceFace),
    DeleteFace(DeleteFace),
    Emboss(Emboss),
    SplitFace(SplitFace),
    Primitive(Primitive),
    Pipe(Pipe),
    Loft(Loft),
    Coil(Coil),
    Helix(Helix),
    Rib(Rib),
    Combine(Combine),
    Move(Move),
    Mate(Mate),
    Mirror(Mirror),
    Split(Split),
    Scale(Scale),
    Hole(Hole),
    Pattern(Box<Pattern>),
    Datum(Datum),
    Import(Import),
    Remove(Remove),
    Thread(Thread),
    Measurement(Box<Measurement>),
    ReferenceImage(Box<ReferenceImage>),
}

impl From<Measurement> for FeatureKind {
    fn from(measurement: Measurement) -> Self {
        Self::Measurement(Box::new(measurement))
    }
}

impl From<Pattern> for FeatureKind {
    fn from(pattern: Pattern) -> Self {
        Self::Pattern(Box::new(pattern))
    }
}

impl From<Sketch> for FeatureKind {
    fn from(sketch: Sketch) -> Self {
        Self::Sketch(SketchFeature::from(sketch))
    }
}

impl FeatureKind {
    pub fn stored_text_len(&self) -> usize {
        match self {
            Self::Import(import) => import.source.len() + import.path_len() + import.step.len(),
            Self::ReferenceImage(image) => image.picture.bytes().len(),
            _ => 0,
        }
    }

    pub fn approximate_size(&self) -> usize {
        let owned = match self {
            Self::Sketch(sketch) => sketch.heap_size(),
            Self::Solid(solid) => solid.heap_size(),
            Self::Blend(blend) => blend.heap_size(),
            Self::Shell(shell) => shell.heap_size(),

            Self::OffsetFace(offset) => {
                size_of_val(offset.faces.as_slice())
                    + offset
                        .faces
                        .iter()
                        .map(FaceReference::heap_size)
                        .sum::<usize>()
                    + offset.distance.heap_size()
            }

            Self::MoveFace(moving) => moving.heap_size(),
            Self::Draft(draft) => draft.heap_size(),
            Self::ReplaceFace(replace) => replace.heap_size(),
            Self::DeleteFace(delete) => delete.heap_size(),
            Self::Emboss(emboss) => emboss.heap_size(),
            Self::SplitFace(split) => split.heap_size(),
            Self::Primitive(primitive) => primitive.heap_size(),
            Self::Pipe(pipe) => pipe.heap_size(),
            Self::Loft(loft) => loft.heap_size(),
            Self::Coil(coil) => coil.heap_size(),
            Self::Helix(helix) => helix.heap_size(),
            Self::Rib(rib) => rib.heap_size(),
            Self::Combine(combine) => size_of_val(combine.more_tools.as_slice()),
            Self::Move(movement) => movement.heap_size(),
            Self::Mate(mate) => mate.heap_size(),
            Self::Mirror(mirror) => mirror.heap_size(),
            Self::Split(split) => split.heap_size(),
            Self::Scale(scale) => scale.heap_size(),
            Self::Hole(hole) => hole.heap_size(),

            Self::Import(import) => {
                import.source.len()
                    + import.path_len()
                    + import.step.held_bytes()
                    + import.solid.approximate_size()
                    + import.placement.heap_size()
            }

            Self::Pattern(pattern) => size_of::<Pattern>() + pattern.heap_size(),
            Self::Datum(datum) => datum.heap_size(),
            Self::Remove(_) => 0,
            Self::Thread(thread) => thread.heap_size(),
            Self::Measurement(measurement) => size_of::<Measurement>() + measurement.heap_size(),
            Self::ReferenceImage(image) => image.heap_size(),
        };
        size_of::<Self>() + owned
    }

    pub fn sketch(&self) -> Option<&Sketch> {
        match self {
            Self::Sketch(sketch) => Some(&sketch.sketch),
            Self::Solid(_)
            | Self::Blend(_)
            | Self::Shell(_)
            | Self::OffsetFace(_)
            | Self::MoveFace(_)
            | Self::Draft(_)
            | Self::ReplaceFace(_)
            | Self::DeleteFace(_)
            | Self::Emboss(_)
            | Self::SplitFace(_)
            | Self::Primitive(_)
            | Self::Pipe(_)
            | Self::Loft(_)
            | Self::Coil(_)
            | Self::Helix(_)
            | Self::Rib(_)
            | Self::Combine(_)
            | Self::Move(_)
            | Self::Mate(_)
            | Self::Mirror(_)
            | Self::Split(_)
            | Self::Scale(_)
            | Self::Hole(_)
            | Self::Pattern(_)
            | Self::Datum(_)
            | Self::Import(_)
            | Self::Remove(_)
            | Self::Thread(_)
            | Self::Measurement(_)
            | Self::ReferenceImage(_) => None,
        }
    }

    pub fn sketch_mut(&mut self) -> Option<&mut Sketch> {
        match self {
            Self::Sketch(sketch) => Some(&mut sketch.sketch),
            Self::Solid(_)
            | Self::Blend(_)
            | Self::Shell(_)
            | Self::OffsetFace(_)
            | Self::MoveFace(_)
            | Self::Draft(_)
            | Self::ReplaceFace(_)
            | Self::DeleteFace(_)
            | Self::Emboss(_)
            | Self::SplitFace(_)
            | Self::Primitive(_)
            | Self::Pipe(_)
            | Self::Loft(_)
            | Self::Coil(_)
            | Self::Helix(_)
            | Self::Rib(_)
            | Self::Combine(_)
            | Self::Move(_)
            | Self::Mate(_)
            | Self::Mirror(_)
            | Self::Split(_)
            | Self::Scale(_)
            | Self::Hole(_)
            | Self::Pattern(_)
            | Self::Datum(_)
            | Self::Import(_)
            | Self::Remove(_)
            | Self::Thread(_)
            | Self::Measurement(_)
            | Self::ReferenceImage(_) => None,
        }
    }

    pub fn attachment(&self) -> Option<&SketchAttachment> {
        match self {
            Self::Sketch(sketch) => sketch.attachment.as_ref(),
            Self::Solid(_)
            | Self::Blend(_)
            | Self::Shell(_)
            | Self::OffsetFace(_)
            | Self::MoveFace(_)
            | Self::Draft(_)
            | Self::ReplaceFace(_)
            | Self::DeleteFace(_)
            | Self::Emboss(_)
            | Self::SplitFace(_)
            | Self::Primitive(_)
            | Self::Pipe(_)
            | Self::Loft(_)
            | Self::Coil(_)
            | Self::Helix(_)
            | Self::Rib(_)
            | Self::Combine(_)
            | Self::Move(_)
            | Self::Mate(_)
            | Self::Mirror(_)
            | Self::Split(_)
            | Self::Scale(_)
            | Self::Hole(_)
            | Self::Pattern(_)
            | Self::Datum(_)
            | Self::Import(_)
            | Self::Remove(_)
            | Self::Thread(_)
            | Self::Measurement(_)
            | Self::ReferenceImage(_) => None,
        }
    }

    pub fn body_input(&self) -> Option<FeatureId> {
        match self {
            Self::Sketch(sketch) => sketch.attachment.as_ref().and_then(SketchAttachment::body),
            Self::Solid(solid) => solid.operation().target(),
            Self::Blend(blend) => Some(blend.body),
            Self::Shell(shell) => Some(shell.body),
            Self::OffsetFace(offset) => Some(offset.body),
            Self::MoveFace(moving) => Some(moving.body),
            Self::Draft(draft) => Some(draft.body),
            Self::ReplaceFace(replace) => Some(replace.body),
            Self::DeleteFace(delete) => Some(delete.body),
            Self::Emboss(emboss) => Some(emboss.body),
            Self::SplitFace(split) => Some(split.body),
            Self::Primitive(primitive) => primitive.operation.target(),
            Self::Pipe(pipe) => pipe.operation.target(),
            Self::Loft(loft) => loft.operation.target(),
            Self::Coil(coil) => coil.operation.target(),
            Self::Rib(rib) => Some(rib.body),
            Self::Combine(combine) => Some(combine.body),
            Self::Move(movement) => Some(movement.body),
            Self::Mate(mate) => Some(mate.body),
            Self::Mirror(mirror) => Some(mirror.body),
            Self::Split(split) => Some(split.body),
            Self::Scale(scale) => Some(scale.body),
            Self::Hole(hole) => Some(hole.body),
            Self::Pattern(pattern) => Some(pattern.body),
            Self::Remove(remove) => Some(remove.body),
            Self::Thread(thread) => Some(thread.body),
            Self::Datum(_)
            | Self::Helix(_)
            | Self::Import(_)
            | Self::Measurement(_)
            | Self::ReferenceImage(_) => None,
        }
    }

    pub fn bodies_used(&self) -> BTreeSet<FeatureId> {
        let mut used: BTreeSet<FeatureId> = self.body_input().into_iter().collect();

        match self {
            Self::Solid(solid) => {
                used.extend(solid.other_bodies());
                used.extend(solid.axis_body());
                used.extend(solid.end_bodies());
                used.extend(solid.path_body());
            }

            Self::Datum(datum) => used.extend(datum.bodies()),
            Self::Pattern(pattern) => used.extend(pattern.bodies()),

            Self::Move(movement) => {
                used.extend(movement.bodies());
                used.extend(movement.axis_body());
            }

            Self::Mate(mate) => used.extend(mate.bodies()),
            Self::Combine(combine) => used.extend(combine.tools()),

            Self::Mirror(mirror) => {
                used.extend(mirror.bodies());
                used.extend(mirror.plane.body());
            }

            Self::Split(split) => used.extend(split.along.body()),

            Self::SplitFace(split) => {
                used.extend(split.along.body());
                used.extend(split.direction_body());
            }

            Self::Primitive(primitive) => used.extend(primitive.plane.body()),
            Self::Pipe(pipe) => used.extend(pipe.path.body()),
            Self::Loft(loft) => used.extend(loft.end.as_ref().and_then(PointReference::body)),
            Self::Coil(coil) => used.extend(coil.axis.body()),

            Self::Helix(helix) => {
                used.extend(helix.axis.body());
                used.extend(helix.start_point.as_ref().and_then(PointReference::body));
            }

            Self::Rib(_) => {}
            Self::Sketch(sketch) => used.extend(sketch.projected_bodies()),
            Self::Hole(hole) => used.extend(hole.end_body()),
            Self::Measurement(measurement) => used.extend(measurement.bodies()),
            Self::MoveFace(moving) => used.extend(moving.reference_bodies()),
            Self::Draft(draft) => used.extend(draft.neutral.body()),

            Self::ReplaceFace(replace) => {
                used.extend(replace.target.as_ref().and_then(PlaneReference::body));
            }

            Self::Blend(_)
            | Self::Shell(_)
            | Self::OffsetFace(_)
            | Self::DeleteFace(_)
            | Self::Emboss(_)
            | Self::Scale(_)
            | Self::Import(_)
            | Self::Remove(_)
            | Self::Thread(_) => {}

            Self::ReferenceImage(image) => {
                used.extend(image.plane.reference().and_then(PlaneReference::body))
            }
        }
        used
    }

    pub fn planes_used(&self) -> BTreeSet<FeatureId> {
        match self {
            Self::Sketch(sketch) => sketch
                .attachment
                .as_ref()
                .and_then(SketchAttachment::datum)
                .into_iter()
                .chain(sketch.projected_planes())
                .collect(),
            Self::Solid(solid) => solid.end_datums(),
            Self::Datum(datum) => datum.plane_datums(),
            Self::Mirror(mirror) => mirror.plane.datum().into_iter().collect(),
            Self::Draft(draft) => draft.neutral.datum().into_iter().collect(),
            Self::ReplaceFace(replace) => replace
                .target
                .as_ref()
                .and_then(PlaneReference::datum)
                .into_iter()
                .collect(),
            Self::Split(split) => split.along.datum().into_iter().collect(),
            Self::SplitFace(split) => split.along.datum().into_iter().collect(),
            Self::Primitive(primitive) => primitive.plane.datum().into_iter().collect(),
            Self::Mate(mate) => mate.plane_datums(),
            Self::Hole(hole) => hole.end_datum().into_iter().collect(),
            Self::Measurement(measurement) => measurement.plane_datums(),
            Self::Blend(_)
            | Self::Shell(_)
            | Self::OffsetFace(_)
            | Self::MoveFace(_)
            | Self::DeleteFace(_)
            | Self::Emboss(_)
            | Self::Pipe(_)
            | Self::Loft(_)
            | Self::Coil(_)
            | Self::Helix(_)
            | Self::Rib(_)
            | Self::Combine(_)
            | Self::Move(_)
            | Self::Scale(_)
            | Self::Pattern(_)
            | Self::Import(_)
            | Self::Remove(_)
            | Self::Thread(_) => BTreeSet::new(),
            Self::ReferenceImage(image) => image
                .plane
                .reference()
                .and_then(PlaneReference::datum)
                .into_iter()
                .collect(),
        }
    }

    pub fn axes_used(&self) -> BTreeSet<FeatureId> {
        match self {
            Self::Measurement(measurement) => measurement.axis_datums(),
            Self::Solid(solid) => solid.axis_datum().into_iter().collect(),
            Self::Datum(datum) => datum.axis_datums(),
            Self::Pattern(pattern) => pattern.axis_datums(),
            Self::Move(movement) => movement.axis_datum().into_iter().collect(),
            Self::Mate(mate) => mate.axis_datums(),
            Self::SplitFace(split) => split.direction_datum().into_iter().collect(),
            Self::Sketch(sketch) => sketch.projected_axes().collect(),
            Self::Coil(coil) => coil.axis.datum().into_iter().collect(),
            Self::Helix(helix) => helix.axis.datum().into_iter().collect(),
            Self::MoveFace(moving) => moving.axis_datums(),
            Self::Blend(_)
            | Self::Draft(_)
            | Self::ReplaceFace(_)
            | Self::Shell(_)
            | Self::OffsetFace(_)
            | Self::DeleteFace(_)
            | Self::Emboss(_)
            | Self::Primitive(_)
            | Self::Pipe(_)
            | Self::Loft(_)
            | Self::Rib(_)
            | Self::Combine(_)
            | Self::Mirror(_)
            | Self::Split(_)
            | Self::Scale(_)
            | Self::Hole(_)
            | Self::Import(_)
            | Self::Remove(_)
            | Self::Thread(_)
            | Self::ReferenceImage(_) => BTreeSet::new(),
        }
    }

    pub fn frames_used(&self) -> BTreeSet<FeatureId> {
        match self {
            Self::Sketch(sketch) => sketch
                .attachment
                .as_ref()
                .and_then(SketchAttachment::frame)
                .map(|(frame, _)| frame)
                .into_iter()
                .collect(),
            Self::Solid(solid) => solid.frames(),
            Self::Datum(datum) => datum.frames(),
            Self::Pattern(pattern) => pattern.frames(),
            Self::Move(movement) => movement.frames(),
            Self::Mirror(mirror) => mirror.plane.frame().into_iter().collect(),
            Self::Draft(draft) => draft.neutral.frame().into_iter().collect(),
            Self::ReplaceFace(replace) => replace
                .target
                .as_ref()
                .and_then(PlaneReference::frame)
                .into_iter()
                .collect(),
            Self::Split(split) => split
                .along
                .plane()
                .and_then(|plane| plane.frame())
                .into_iter()
                .collect(),
            Self::SplitFace(split) => split
                .along
                .plane()
                .and_then(|plane| plane.frame())
                .into_iter()
                .chain(split.direction_frame())
                .collect(),
            Self::Mate(mate) => mate.frames(),
            Self::Primitive(primitive) => primitive.plane.frame().into_iter().collect(),
            Self::Scale(scale) => scale.frame.into_iter().collect(),
            Self::Import(import) => import.placement.frame.into_iter().collect(),
            Self::Hole(hole) => hole.end_frame().into_iter().collect(),
            Self::Measurement(measurement) => measurement.frames(),
            Self::Coil(coil) => coil.axis.frame().into_iter().collect(),
            Self::Helix(helix) => helix
                .axis
                .frame()
                .into_iter()
                .chain(helix.start_point.as_ref().and_then(PointReference::frame))
                .collect(),
            Self::MoveFace(moving) => moving.frames(),
            Self::Blend(_)
            | Self::Shell(_)
            | Self::OffsetFace(_)
            | Self::DeleteFace(_)
            | Self::Emboss(_)
            | Self::Pipe(_)
            | Self::Rib(_)
            | Self::Combine(_)
            | Self::Remove(_)
            | Self::Thread(_) => BTreeSet::new(),
            Self::Loft(loft) => loft
                .end
                .as_ref()
                .and_then(PointReference::frame)
                .into_iter()
                .collect(),
            Self::ReferenceImage(image) => image
                .plane
                .reference()
                .and_then(PlaneReference::frame)
                .into_iter()
                .collect(),
        }
    }

    pub fn points_used(&self) -> BTreeSet<FeatureId> {
        match self {
            Self::Measurement(measurement) => measurement.point_datums(),
            Self::Datum(datum) => datum.point_datums(),
            Self::Pattern(pattern) => pattern.point_datums(),
            Self::Mate(mate) => mate.point_datums(),
            Self::Sketch(sketch) => sketch.projected_points().collect(),
            Self::Loft(loft) => loft
                .end
                .as_ref()
                .and_then(PointReference::datum)
                .into_iter()
                .collect(),
            Self::Solid(_)
            | Self::Blend(_)
            | Self::Shell(_)
            | Self::OffsetFace(_)
            | Self::MoveFace(_)
            | Self::Draft(_)
            | Self::ReplaceFace(_)
            | Self::DeleteFace(_)
            | Self::Emboss(_)
            | Self::SplitFace(_)
            | Self::Primitive(_)
            | Self::Pipe(_)
            | Self::Coil(_)
            | Self::Rib(_)
            | Self::Combine(_)
            | Self::Move(_)
            | Self::Mirror(_)
            | Self::Split(_)
            | Self::Scale(_)
            | Self::Hole(_)
            | Self::Import(_)
            | Self::Remove(_)
            | Self::Thread(_)
            | Self::ReferenceImage(_) => BTreeSet::new(),
            Self::Helix(helix) => helix
                .start_point
                .as_ref()
                .and_then(PointReference::datum)
                .into_iter()
                .collect(),
        }
    }

    pub fn named_curves(&self) -> Vec<(FeatureId, EntityId)> {
        let path = match self {
            Self::Pipe(pipe) => Some(&pipe.path),
            Self::Solid(solid) => solid.path(),
            _ => None,
        };
        let along_path = path.into_iter().flat_map(|path| {
            path.sketch()
                .into_iter()
                .flat_map(|sketch| path.curves().iter().map(move |curve| (sketch, *curve)))
        });
        let axis = self
            .solid()
            .and_then(|solid| solid.axis_line().map(|line| (solid.sketch(), line)));
        along_path.chain(axis).collect()
    }

    pub fn names_curve(&self, sketch: FeatureId, curve: EntityId) -> bool {
        self.named_curves().contains(&(sketch, curve))
    }

    pub fn named_entities(&self) -> Vec<(FeatureId, EntityId)> {
        let references = match self {
            Self::Solid(solid) => solid
                .model_axis()
                .and_then(AxisReference::sketch_entity)
                .into_iter()
                .collect(),
            Self::Move(movement) => movement
                .about
                .axis()
                .and_then(AxisReference::sketch_entity)
                .into_iter()
                .collect(),
            Self::SplitFace(split) => split
                .direction()
                .and_then(AxisReference::sketch_entity)
                .into_iter()
                .collect(),
            Self::Mate(mate) => mate
                .axis_references()
                .into_iter()
                .filter_map(AxisReference::sketch_entity)
                .chain(
                    mate.points()
                        .into_iter()
                        .filter_map(PointReference::sketch_entity),
                )
                .collect(),
            Self::Datum(datum) => datum
                .axes()
                .into_iter()
                .filter_map(AxisReference::sketch_entity)
                .chain(
                    datum
                        .points()
                        .into_iter()
                        .filter_map(PointReference::sketch_entity),
                )
                .collect(),
            Self::Coil(coil) => coil.axis.sketch_entity().into_iter().collect(),
            Self::Helix(helix) => helix
                .axis
                .sketch_entity()
                .into_iter()
                .chain(
                    helix
                        .start_point
                        .as_ref()
                        .and_then(PointReference::sketch_entity),
                )
                .collect(),
            Self::Loft(loft) => loft
                .end
                .as_ref()
                .and_then(PointReference::sketch_entity)
                .into_iter()
                .collect(),
            Self::Pattern(pattern) => pattern.sketch_entities(),
            Self::Measurement(measurement) => measurement.sketch_entities(),
            Self::Sketch(sketch) => sketch.projected_entities().collect(),
            Self::MoveFace(moving) => moving.sketch_entities().collect(),
            Self::Pipe(_)
            | Self::Draft(_)
            | Self::ReplaceFace(_)
            | Self::Rib(_)
            | Self::Blend(_)
            | Self::Shell(_)
            | Self::OffsetFace(_)
            | Self::DeleteFace(_)
            | Self::Emboss(_)
            | Self::Primitive(_)
            | Self::Combine(_)
            | Self::Mirror(_)
            | Self::Split(_)
            | Self::Scale(_)
            | Self::Hole(_)
            | Self::Import(_)
            | Self::Remove(_)
            | Self::Thread(_)
            | Self::ReferenceImage(_) => Vec::new(),
        };
        self.named_curves().into_iter().chain(references).collect()
    }

    pub fn reference_sketches(&self) -> BTreeSet<FeatureId> {
        match self {
            Self::Measurement(measurement) => measurement.sketches(),

            Self::Datum(datum) => {
                let mut sketches = datum.point_sketches();

                sketches.extend(datum.axis_sketches());
                sketches
            }

            Self::Solid(solid) => solid.reference_sketches(),
            Self::Pattern(pattern) => pattern.sketches(),
            Self::Move(movement) => movement.axis_sketch().into_iter().collect(),
            Self::Mate(mate) => mate.sketches(),
            Self::Split(split) => split.along.sketch().into_iter().collect(),
            Self::SplitFace(split) => split
                .along
                .sketch()
                .into_iter()
                .chain(split.direction_sketch())
                .collect(),
            Self::Pipe(pipe) => pipe.path.sketch().into_iter().collect(),
            Self::Loft(loft) => loft.reference_sketches(),
            Self::Coil(coil) => coil.axis.sketch().into_iter().collect(),
            Self::Helix(helix) => helix
                .axis
                .sketch()
                .into_iter()
                .chain(helix.start_point.as_ref().and_then(PointReference::sketch))
                .collect(),
            Self::Rib(rib) => BTreeSet::from([rib.sketch]),
            Self::MoveFace(moving) => moving.sketches(),
            Self::Emboss(emboss) => emboss.sketch.into_iter().collect(),
            Self::Sketch(_)
            | Self::Draft(_)
            | Self::ReplaceFace(_)
            | Self::Blend(_)
            | Self::Shell(_)
            | Self::OffsetFace(_)
            | Self::DeleteFace(_)
            | Self::Primitive(_)
            | Self::Combine(_)
            | Self::Mirror(_)
            | Self::Scale(_)
            | Self::Hole(_)
            | Self::Import(_)
            | Self::Remove(_)
            | Self::Thread(_) => BTreeSet::new(),
            Self::ReferenceImage(image) => image.plane.sketch().into_iter().collect(),
        }
    }

    pub fn consumed_bodies(&self) -> Vec<FeatureId> {
        match self {
            Self::Combine(combine) => combine.consumed(),
            Self::Remove(remove) => vec![remove.body],
            Self::Sketch(_)
            | Self::Solid(_)
            | Self::Blend(_)
            | Self::Shell(_)
            | Self::OffsetFace(_)
            | Self::MoveFace(_)
            | Self::Draft(_)
            | Self::ReplaceFace(_)
            | Self::DeleteFace(_)
            | Self::Emboss(_)
            | Self::SplitFace(_)
            | Self::Primitive(_)
            | Self::Pipe(_)
            | Self::Loft(_)
            | Self::Coil(_)
            | Self::Helix(_)
            | Self::Rib(_)
            | Self::Move(_)
            | Self::Mate(_)
            | Self::Mirror(_)
            | Self::Split(_)
            | Self::Scale(_)
            | Self::Hole(_)
            | Self::Pattern(_)
            | Self::Datum(_)
            | Self::Import(_)
            | Self::Thread(_)
            | Self::Measurement(_)
            | Self::ReferenceImage(_) => Vec::new(),
        }
    }

    pub fn modifies_body(&self) -> bool {
        match self {
            Self::Thread(thread) => thread.is_modelled(),
            _ => matches!(
                self,
                Self::Blend(_)
                    | Self::Shell(_)
                    | Self::OffsetFace(_)
                    | Self::MoveFace(_)
                    | Self::Draft(_)
                    | Self::ReplaceFace(_)
                    | Self::DeleteFace(_)
                    | Self::Emboss(_)
                    | Self::SplitFace(_)
                    | Self::Combine(_)
                    | Self::Move(_)
                    | Self::Mate(_)
                    | Self::Hole(_)
            ),
        }
    }

    pub fn solid(&self) -> Option<&SolidFeature> {
        match self {
            Self::Solid(solid) => Some(solid),
            Self::Sketch(_)
            | Self::Blend(_)
            | Self::Shell(_)
            | Self::OffsetFace(_)
            | Self::MoveFace(_)
            | Self::Draft(_)
            | Self::ReplaceFace(_)
            | Self::DeleteFace(_)
            | Self::Emboss(_)
            | Self::SplitFace(_)
            | Self::Primitive(_)
            | Self::Pipe(_)
            | Self::Loft(_)
            | Self::Coil(_)
            | Self::Helix(_)
            | Self::Rib(_)
            | Self::Combine(_)
            | Self::Move(_)
            | Self::Mate(_)
            | Self::Mirror(_)
            | Self::Split(_)
            | Self::Scale(_)
            | Self::Hole(_)
            | Self::Pattern(_)
            | Self::Datum(_)
            | Self::Import(_)
            | Self::Remove(_)
            | Self::Thread(_)
            | Self::Measurement(_)
            | Self::ReferenceImage(_) => None,
        }
    }

    pub fn blend(&self) -> Option<&Blend> {
        match self {
            Self::Blend(blend) => Some(blend),
            Self::Sketch(_)
            | Self::Solid(_)
            | Self::Shell(_)
            | Self::OffsetFace(_)
            | Self::MoveFace(_)
            | Self::Draft(_)
            | Self::ReplaceFace(_)
            | Self::DeleteFace(_)
            | Self::Emboss(_)
            | Self::SplitFace(_)
            | Self::Primitive(_)
            | Self::Pipe(_)
            | Self::Loft(_)
            | Self::Coil(_)
            | Self::Helix(_)
            | Self::Rib(_)
            | Self::Combine(_)
            | Self::Move(_)
            | Self::Mate(_)
            | Self::Mirror(_)
            | Self::Split(_)
            | Self::Scale(_)
            | Self::Hole(_)
            | Self::Pattern(_)
            | Self::Datum(_)
            | Self::Import(_)
            | Self::Remove(_)
            | Self::Thread(_)
            | Self::Measurement(_)
            | Self::ReferenceImage(_) => None,
        }
    }

    pub fn shell(&self) -> Option<&Shell> {
        match self {
            Self::Shell(shell) => Some(shell),
            Self::Sketch(_)
            | Self::Solid(_)
            | Self::Blend(_)
            | Self::OffsetFace(_)
            | Self::MoveFace(_)
            | Self::Draft(_)
            | Self::ReplaceFace(_)
            | Self::DeleteFace(_)
            | Self::Emboss(_)
            | Self::SplitFace(_)
            | Self::Primitive(_)
            | Self::Pipe(_)
            | Self::Loft(_)
            | Self::Coil(_)
            | Self::Helix(_)
            | Self::Rib(_)
            | Self::Combine(_)
            | Self::Move(_)
            | Self::Mate(_)
            | Self::Mirror(_)
            | Self::Split(_)
            | Self::Scale(_)
            | Self::Hole(_)
            | Self::Pattern(_)
            | Self::Datum(_)
            | Self::Import(_)
            | Self::Remove(_)
            | Self::Thread(_)
            | Self::Measurement(_)
            | Self::ReferenceImage(_) => None,
        }
    }

    pub fn offset_face(&self) -> Option<&OffsetFace> {
        match self {
            Self::OffsetFace(offset) => Some(offset),
            _ => None,
        }
    }

    pub fn draft(&self) -> Option<&Draft> {
        match self {
            Self::Draft(draft) => Some(draft),
            _ => None,
        }
    }

    pub fn replace_face(&self) -> Option<&ReplaceFace> {
        match self {
            Self::ReplaceFace(replace) => Some(replace),
            _ => None,
        }
    }

    pub fn move_face(&self) -> Option<&MoveFace> {
        match self {
            Self::MoveFace(moving) => Some(moving),
            _ => None,
        }
    }

    pub fn delete_face(&self) -> Option<&DeleteFace> {
        match self {
            Self::DeleteFace(delete) => Some(delete),
            _ => None,
        }
    }

    pub fn emboss(&self) -> Option<&Emboss> {
        match self {
            Self::Emboss(emboss) => Some(emboss),
            _ => None,
        }
    }

    pub fn split_face(&self) -> Option<&SplitFace> {
        match self {
            Self::SplitFace(split) => Some(split),
            _ => None,
        }
    }

    pub fn helix(&self) -> Option<&Helix> {
        match self {
            Self::Helix(helix) => Some(helix),
            _ => None,
        }
    }

    pub fn coil(&self) -> Option<&Coil> {
        match self {
            Self::Coil(coil) => Some(coil),
            _ => None,
        }
    }

    pub fn rib(&self) -> Option<&Rib> {
        match self {
            Self::Rib(rib) => Some(rib),
            _ => None,
        }
    }

    pub fn pipe(&self) -> Option<&Pipe> {
        match self {
            Self::Pipe(pipe) => Some(pipe),
            _ => None,
        }
    }

    pub fn loft(&self) -> Option<&Loft> {
        match self {
            Self::Loft(loft) => Some(loft),
            _ => None,
        }
    }

    pub fn primitive(&self) -> Option<&Primitive> {
        match self {
            Self::Primitive(primitive) => Some(primitive),
            Self::Pipe(_)
            | Self::Loft(_)
            | Self::Coil(_)
            | Self::Helix(_)
            | Self::Rib(_)
            | Self::Sketch(_)
            | Self::Solid(_)
            | Self::Blend(_)
            | Self::Shell(_)
            | Self::OffsetFace(_)
            | Self::MoveFace(_)
            | Self::Draft(_)
            | Self::ReplaceFace(_)
            | Self::DeleteFace(_)
            | Self::Emboss(_)
            | Self::SplitFace(_)
            | Self::Combine(_)
            | Self::Move(_)
            | Self::Mate(_)
            | Self::Mirror(_)
            | Self::Split(_)
            | Self::Scale(_)
            | Self::Hole(_)
            | Self::Pattern(_)
            | Self::Datum(_)
            | Self::Import(_)
            | Self::Remove(_)
            | Self::Thread(_)
            | Self::Measurement(_)
            | Self::ReferenceImage(_) => None,
        }
    }

    pub fn thread(&self) -> Option<&Thread> {
        match self {
            Self::Thread(thread) => Some(thread),
            Self::Sketch(_)
            | Self::Primitive(_)
            | Self::Pipe(_)
            | Self::Loft(_)
            | Self::Coil(_)
            | Self::Helix(_)
            | Self::Rib(_)
            | Self::Solid(_)
            | Self::Blend(_)
            | Self::Shell(_)
            | Self::OffsetFace(_)
            | Self::MoveFace(_)
            | Self::Draft(_)
            | Self::ReplaceFace(_)
            | Self::DeleteFace(_)
            | Self::Emboss(_)
            | Self::SplitFace(_)
            | Self::Combine(_)
            | Self::Move(_)
            | Self::Mate(_)
            | Self::Mirror(_)
            | Self::Split(_)
            | Self::Scale(_)
            | Self::Hole(_)
            | Self::Pattern(_)
            | Self::Datum(_)
            | Self::Import(_)
            | Self::Remove(_)
            | Self::Measurement(_)
            | Self::ReferenceImage(_) => None,
        }
    }

    pub fn measurement(&self) -> Option<&Measurement> {
        match self {
            Self::Measurement(measurement) => Some(measurement),
            _ => None,
        }
    }

    pub fn hole(&self) -> Option<&Hole> {
        match self {
            Self::Hole(hole) => Some(hole),
            Self::Sketch(_)
            | Self::Solid(_)
            | Self::Blend(_)
            | Self::Shell(_)
            | Self::OffsetFace(_)
            | Self::MoveFace(_)
            | Self::Draft(_)
            | Self::ReplaceFace(_)
            | Self::DeleteFace(_)
            | Self::Emboss(_)
            | Self::SplitFace(_)
            | Self::Primitive(_)
            | Self::Pipe(_)
            | Self::Loft(_)
            | Self::Coil(_)
            | Self::Helix(_)
            | Self::Rib(_)
            | Self::Combine(_)
            | Self::Move(_)
            | Self::Mate(_)
            | Self::Mirror(_)
            | Self::Split(_)
            | Self::Scale(_)
            | Self::Pattern(_)
            | Self::Datum(_)
            | Self::Import(_)
            | Self::Remove(_)
            | Self::Thread(_)
            | Self::Measurement(_)
            | Self::ReferenceImage(_) => None,
        }
    }

    pub fn movement(&self) -> Option<&Move> {
        match self {
            Self::Move(movement) => Some(movement),
            Self::Mate(_)
            | Self::Sketch(_)
            | Self::Solid(_)
            | Self::Blend(_)
            | Self::Shell(_)
            | Self::OffsetFace(_)
            | Self::MoveFace(_)
            | Self::Draft(_)
            | Self::ReplaceFace(_)
            | Self::DeleteFace(_)
            | Self::Emboss(_)
            | Self::SplitFace(_)
            | Self::Primitive(_)
            | Self::Pipe(_)
            | Self::Loft(_)
            | Self::Coil(_)
            | Self::Helix(_)
            | Self::Rib(_)
            | Self::Combine(_)
            | Self::Mirror(_)
            | Self::Split(_)
            | Self::Scale(_)
            | Self::Hole(_)
            | Self::Pattern(_)
            | Self::Datum(_)
            | Self::Import(_)
            | Self::Remove(_)
            | Self::Thread(_)
            | Self::Measurement(_)
            | Self::ReferenceImage(_) => None,
        }
    }

    pub fn mate(&self) -> Option<&Mate> {
        match self {
            Self::Mate(mate) => Some(mate),
            Self::Sketch(_)
            | Self::Solid(_)
            | Self::Blend(_)
            | Self::Shell(_)
            | Self::OffsetFace(_)
            | Self::MoveFace(_)
            | Self::Draft(_)
            | Self::ReplaceFace(_)
            | Self::DeleteFace(_)
            | Self::Emboss(_)
            | Self::SplitFace(_)
            | Self::Primitive(_)
            | Self::Pipe(_)
            | Self::Loft(_)
            | Self::Coil(_)
            | Self::Helix(_)
            | Self::Rib(_)
            | Self::Combine(_)
            | Self::Move(_)
            | Self::Mirror(_)
            | Self::Split(_)
            | Self::Scale(_)
            | Self::Hole(_)
            | Self::Pattern(_)
            | Self::Datum(_)
            | Self::Import(_)
            | Self::Remove(_)
            | Self::Thread(_)
            | Self::Measurement(_)
            | Self::ReferenceImage(_) => None,
        }
    }

    pub fn mirror(&self) -> Option<&Mirror> {
        match self {
            Self::Mirror(mirror) => Some(mirror),
            Self::Split(_)
            | Self::Sketch(_)
            | Self::Solid(_)
            | Self::Blend(_)
            | Self::Shell(_)
            | Self::OffsetFace(_)
            | Self::MoveFace(_)
            | Self::Draft(_)
            | Self::ReplaceFace(_)
            | Self::DeleteFace(_)
            | Self::Emboss(_)
            | Self::SplitFace(_)
            | Self::Primitive(_)
            | Self::Pipe(_)
            | Self::Loft(_)
            | Self::Coil(_)
            | Self::Helix(_)
            | Self::Rib(_)
            | Self::Combine(_)
            | Self::Move(_)
            | Self::Mate(_)
            | Self::Scale(_)
            | Self::Hole(_)
            | Self::Pattern(_)
            | Self::Datum(_)
            | Self::Import(_)
            | Self::Remove(_)
            | Self::Thread(_)
            | Self::Measurement(_)
            | Self::ReferenceImage(_) => None,
        }
    }

    pub fn split(&self) -> Option<&Split> {
        match self {
            Self::Split(split) => Some(split),
            Self::Sketch(_)
            | Self::Solid(_)
            | Self::Blend(_)
            | Self::Shell(_)
            | Self::OffsetFace(_)
            | Self::MoveFace(_)
            | Self::Draft(_)
            | Self::ReplaceFace(_)
            | Self::DeleteFace(_)
            | Self::Emboss(_)
            | Self::SplitFace(_)
            | Self::Primitive(_)
            | Self::Pipe(_)
            | Self::Loft(_)
            | Self::Coil(_)
            | Self::Helix(_)
            | Self::Rib(_)
            | Self::Combine(_)
            | Self::Move(_)
            | Self::Mate(_)
            | Self::Mirror(_)
            | Self::Scale(_)
            | Self::Hole(_)
            | Self::Pattern(_)
            | Self::Datum(_)
            | Self::Import(_)
            | Self::Remove(_)
            | Self::Thread(_)
            | Self::Measurement(_)
            | Self::ReferenceImage(_) => None,
        }
    }

    pub fn scale(&self) -> Option<&Scale> {
        match self {
            Self::Scale(scale) => Some(scale),
            Self::Sketch(_)
            | Self::Solid(_)
            | Self::Blend(_)
            | Self::Shell(_)
            | Self::OffsetFace(_)
            | Self::MoveFace(_)
            | Self::Draft(_)
            | Self::ReplaceFace(_)
            | Self::DeleteFace(_)
            | Self::Emboss(_)
            | Self::SplitFace(_)
            | Self::Primitive(_)
            | Self::Pipe(_)
            | Self::Loft(_)
            | Self::Coil(_)
            | Self::Helix(_)
            | Self::Rib(_)
            | Self::Combine(_)
            | Self::Move(_)
            | Self::Mate(_)
            | Self::Mirror(_)
            | Self::Split(_)
            | Self::Hole(_)
            | Self::Pattern(_)
            | Self::Datum(_)
            | Self::Import(_)
            | Self::Remove(_)
            | Self::Thread(_)
            | Self::Measurement(_)
            | Self::ReferenceImage(_) => None,
        }
    }

    pub fn combine(&self) -> Option<&Combine> {
        match self {
            Self::Combine(combine) => Some(combine),
            Self::Sketch(_)
            | Self::Solid(_)
            | Self::Blend(_)
            | Self::Shell(_)
            | Self::OffsetFace(_)
            | Self::MoveFace(_)
            | Self::Draft(_)
            | Self::ReplaceFace(_)
            | Self::DeleteFace(_)
            | Self::Emboss(_)
            | Self::SplitFace(_)
            | Self::Primitive(_)
            | Self::Pipe(_)
            | Self::Loft(_)
            | Self::Coil(_)
            | Self::Helix(_)
            | Self::Rib(_)
            | Self::Move(_)
            | Self::Mate(_)
            | Self::Mirror(_)
            | Self::Split(_)
            | Self::Scale(_)
            | Self::Hole(_)
            | Self::Pattern(_)
            | Self::Datum(_)
            | Self::Import(_)
            | Self::Remove(_)
            | Self::Thread(_)
            | Self::Measurement(_)
            | Self::ReferenceImage(_) => None,
        }
    }

    pub fn pattern(&self) -> Option<&Pattern> {
        match self {
            Self::Pattern(pattern) => Some(pattern.as_ref()),
            Self::Sketch(_)
            | Self::Solid(_)
            | Self::Blend(_)
            | Self::Shell(_)
            | Self::OffsetFace(_)
            | Self::MoveFace(_)
            | Self::Draft(_)
            | Self::ReplaceFace(_)
            | Self::DeleteFace(_)
            | Self::Emboss(_)
            | Self::SplitFace(_)
            | Self::Primitive(_)
            | Self::Pipe(_)
            | Self::Loft(_)
            | Self::Coil(_)
            | Self::Helix(_)
            | Self::Rib(_)
            | Self::Combine(_)
            | Self::Move(_)
            | Self::Mate(_)
            | Self::Mirror(_)
            | Self::Split(_)
            | Self::Scale(_)
            | Self::Hole(_)
            | Self::Datum(_)
            | Self::Import(_)
            | Self::Remove(_)
            | Self::Thread(_)
            | Self::Measurement(_)
            | Self::ReferenceImage(_) => None,
        }
    }

    pub fn datum(&self) -> Option<&Datum> {
        match self {
            Self::Datum(datum) => Some(datum),
            Self::Sketch(_)
            | Self::Solid(_)
            | Self::Blend(_)
            | Self::Shell(_)
            | Self::OffsetFace(_)
            | Self::MoveFace(_)
            | Self::Draft(_)
            | Self::ReplaceFace(_)
            | Self::DeleteFace(_)
            | Self::Emboss(_)
            | Self::SplitFace(_)
            | Self::Primitive(_)
            | Self::Pipe(_)
            | Self::Loft(_)
            | Self::Coil(_)
            | Self::Helix(_)
            | Self::Rib(_)
            | Self::Combine(_)
            | Self::Move(_)
            | Self::Mate(_)
            | Self::Mirror(_)
            | Self::Split(_)
            | Self::Scale(_)
            | Self::Hole(_)
            | Self::Pattern(_)
            | Self::Import(_)
            | Self::Remove(_)
            | Self::Thread(_)
            | Self::Measurement(_)
            | Self::ReferenceImage(_) => None,
        }
    }

    pub fn import(&self) -> Option<&Import> {
        match self {
            Self::Import(import) => Some(import),
            Self::Sketch(_)
            | Self::Solid(_)
            | Self::Blend(_)
            | Self::Shell(_)
            | Self::OffsetFace(_)
            | Self::MoveFace(_)
            | Self::Draft(_)
            | Self::ReplaceFace(_)
            | Self::DeleteFace(_)
            | Self::Emboss(_)
            | Self::SplitFace(_)
            | Self::Primitive(_)
            | Self::Pipe(_)
            | Self::Loft(_)
            | Self::Coil(_)
            | Self::Helix(_)
            | Self::Rib(_)
            | Self::Combine(_)
            | Self::Move(_)
            | Self::Mate(_)
            | Self::Mirror(_)
            | Self::Split(_)
            | Self::Scale(_)
            | Self::Hole(_)
            | Self::Pattern(_)
            | Self::Datum(_)
            | Self::Remove(_)
            | Self::Thread(_)
            | Self::Measurement(_)
            | Self::ReferenceImage(_) => None,
        }
    }

    pub fn parameters(&self) -> BTreeSet<ParameterId> {
        match self {
            Self::Sketch(sketch) => sketch.sketch.parameters(),
            Self::Solid(solid) => solid.parameters(),
            Self::Blend(blend) => blend.parameters(),
            Self::Shell(shell) => shell.parameters(),
            Self::OffsetFace(offset) => offset.parameters(),
            Self::MoveFace(moving) => moving.parameters(),
            Self::Draft(draft) => draft.parameters(),
            Self::ReplaceFace(_) => BTreeSet::new(),
            Self::DeleteFace(_) => BTreeSet::new(),
            Self::Emboss(emboss) => emboss.parameters(),
            Self::Primitive(primitive) => primitive.parameters(),
            Self::Pipe(pipe) => pipe.parameters(),
            Self::Loft(loft) => loft.parameters(),
            Self::Coil(coil) => coil.parameters(),
            Self::Helix(helix) => helix.parameters(),
            Self::Rib(rib) => rib.parameters(),
            Self::Combine(_) => BTreeSet::new(),
            Self::Move(movement) => movement.parameters(),
            Self::Mate(mate) => mate.parameters(),
            Self::Mirror(_) | Self::Split(_) | Self::SplitFace(_) => BTreeSet::new(),
            Self::Scale(scale) => scale.parameters(),
            Self::Hole(hole) => hole.parameters(),
            Self::Pattern(pattern) => pattern.parameters(),
            Self::Datum(datum) => datum.parameters(),
            Self::Import(import) => import.placement.parameters(),
            Self::Remove(_) | Self::Measurement(_) => BTreeSet::new(),
            Self::Thread(thread) => thread.parameters(),
            Self::ReferenceImage(image) => image.parameters(),
        }
    }

    pub fn uses_parameter(&self, parameter: ParameterId) -> bool {
        match self {
            Self::Sketch(sketch) => sketch.sketch.uses_parameter(parameter),
            Self::Solid(solid) => solid.uses_parameter(parameter),
            Self::Blend(blend) => blend.uses_parameter(parameter),
            Self::Shell(shell) => shell.uses_parameter(parameter),
            Self::OffsetFace(offset) => offset.uses_parameter(parameter),
            Self::MoveFace(moving) => moving.uses_parameter(parameter),
            Self::Draft(draft) => draft.uses_parameter(parameter),
            Self::ReplaceFace(_) => false,
            Self::DeleteFace(_) => false,
            Self::Emboss(emboss) => emboss.uses_parameter(parameter),
            Self::Primitive(primitive) => primitive.uses_parameter(parameter),
            Self::Pipe(pipe) => pipe.uses_parameter(parameter),
            Self::Loft(loft) => loft.uses_parameter(parameter),
            Self::Coil(coil) => coil.uses_parameter(parameter),
            Self::Helix(helix) => helix.uses_parameter(parameter),
            Self::Rib(rib) => rib.uses_parameter(parameter),
            Self::Combine(_) => false,
            Self::Move(movement) => movement.uses_parameter(parameter),
            Self::Mate(mate) => mate.uses_parameter(parameter),
            Self::Mirror(_) | Self::Split(_) | Self::SplitFace(_) => false,
            Self::Scale(scale) => scale.uses_parameter(parameter),
            Self::Hole(hole) => hole.uses_parameter(parameter),
            Self::Pattern(pattern) => pattern.uses_parameter(parameter),
            Self::Datum(datum) => datum.uses_parameter(parameter),
            Self::Import(import) => import.placement.uses_parameter(parameter),
            Self::Remove(_) | Self::Measurement(_) => false,
            Self::Thread(thread) => thread.uses_parameter(parameter),
            Self::ReferenceImage(image) => image.uses_parameter(parameter),
        }
    }

    pub fn same_content(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Sketch(own), Self::Sketch(theirs)) => {
                own.sketch.same_content(&theirs.sketch)
                    && own.attachment == theirs.attachment
                    && own.projections == theirs.projections
            }

            _ => self == other,
        }
    }

    pub fn features(&self) -> BTreeSet<FeatureId> {
        let mut used = match self {
            Self::Sketch(sketch) => sketch
                .projected_sketches()
                .chain(sketch.projected_points())
                .collect(),
            Self::Solid(solid) => solid.features(),
            Self::Blend(blend) => blend.features(),
            Self::Shell(shell) => shell.features(),
            Self::OffsetFace(offset) => offset.features(),
            Self::MoveFace(moving) => moving.features(),
            Self::Draft(draft) => draft.features(),
            Self::ReplaceFace(replace) => replace.features(),
            Self::DeleteFace(delete) => delete.features(),
            Self::Emboss(emboss) => emboss.features(),
            Self::SplitFace(split) => split.features(),
            Self::Primitive(primitive) => primitive.features(),
            Self::Pipe(pipe) => pipe.features(),
            Self::Loft(loft) => loft.features(),
            Self::Coil(coil) => coil.features(),
            Self::Helix(helix) => helix.features(),
            Self::Rib(rib) => rib.features(),
            Self::Combine(combine) => combine.features(),
            Self::Move(movement) => movement.features(),
            Self::Mate(mate) => mate.features(),
            Self::Mirror(mirror) => mirror.features(),
            Self::Split(split) => split.features(),
            Self::Scale(scale) => scale.features(),
            Self::Hole(hole) => hole.features(),
            Self::Pattern(pattern) => pattern.features(),
            Self::Datum(datum) => datum.features(),
            Self::Remove(remove) => remove.features(),
            Self::Thread(thread) => thread.features(),
            Self::Measurement(measurement) => measurement.features(),
            Self::ReferenceImage(image) => image.features(),
            Self::Import(_) => BTreeSet::new(),
        };

        used.extend(self.bodies_used());
        used.extend(self.planes_used());
        used.extend(self.axes_used());
        used.extend(self.frames_used());
        used.into_iter().map(FeatureId::maker).collect()
    }

    pub fn origin_features(&self) -> BTreeSet<FeatureId> {
        match self {
            Self::Sketch(sketch) => sketch
                .attachment
                .as_ref()
                .and_then(SketchAttachment::face)
                .map(FaceAttachment::origin_features)
                .unwrap_or_default()
                .into_iter()
                .chain(
                    sketch
                        .projections
                        .values()
                        .flat_map(ProjectionSource::origin_features),
                )
                .collect(),
            Self::Solid(solid) => solid.origin_features(),
            Self::Blend(blend) => blend.origin_features(),
            Self::Shell(shell) => shell.origin_features(),
            Self::OffsetFace(offset) => offset.origin_features(),
            Self::MoveFace(moving) => moving.origin_features(),
            Self::Draft(draft) => draft.origin_features(),
            Self::ReplaceFace(replace) => replace.origin_features(),
            Self::DeleteFace(delete) => delete.origin_features(),
            Self::Emboss(emboss) => emboss.origin_features(),
            Self::SplitFace(split) => split.origin_features(),
            Self::Primitive(primitive) => primitive.origin_features(),
            Self::Pipe(pipe) => pipe.origin_features(),
            Self::Loft(loft) => loft.origin_features(),
            Self::Coil(coil) => coil.origin_features(),
            Self::Helix(helix) => helix.origin_features(),
            Self::Rib(_) => BTreeSet::new(),
            Self::Move(movement) => movement.origin_features(),
            Self::Mate(mate) => mate.origin_features(),
            Self::Hole(hole) => hole.origin_features(),
            Self::Combine(_) | Self::Scale(_) => BTreeSet::new(),
            Self::Mirror(mirror) => mirror.origin_features(),
            Self::Split(split) => split.along.origin_features(),
            Self::Pattern(pattern) => pattern.origin_features(),
            Self::Datum(datum) => datum.origin_features(),
            Self::Thread(thread) => thread.origin_features(),
            Self::Measurement(measurement) => measurement.origin_features(),
            Self::ReferenceImage(image) => image.origin_features(),
            Self::Import(_) | Self::Remove(_) => BTreeSet::new(),
        }
    }

    pub fn dependencies(&self) -> BTreeSet<FeatureId> {
        let mut used = self.features();

        used.extend(self.origin_features());
        used
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Feature {
    id: FeatureId,
    pub name: String,
    pub kind: FeatureKind,
    pub hidden: bool,
    pub suppressed: bool,
    pub appearance: BodyAppearance,
    pub group: Option<String>,
    pub pieces: Pieces,
    pub piece_looks: PieceLooks,
    pub piece_stand_ins: PieceStandIns,
}

impl Feature {
    pub(crate) fn set_id(&mut self, id: FeatureId) {
        self.id = id;
    }

    pub fn new(id: FeatureId, name: String, kind: FeatureKind) -> Self {
        Self {
            id,
            name,
            kind,
            hidden: false,
            suppressed: false,
            appearance: BodyAppearance::default(),
            group: None,
            pieces: Pieces::OneBody,
            piece_looks: PieceLooks::default(),
            piece_stand_ins: PieceStandIns::default(),
        }
    }

    pub fn id(&self) -> FeatureId {
        self.id
    }

    pub fn same_content(&self, other: &Self) -> bool {
        self.id == other.id
            && self.name == other.name
            && self.hidden == other.hidden
            && self.suppressed == other.suppressed
            && self.appearance == other.appearance
            && self.group == other.group
            && self.pieces == other.pieces
            && self.piece_looks == other.piece_looks
            && self.piece_stand_ins == other.piece_stand_ins
            && self.kind.same_content(&other.kind)
    }

    pub fn parameters(&self) -> BTreeSet<ParameterId> {
        let mut used = self.kind.parameters();

        used.extend(self.appearance.parameters());
        used.extend(self.piece_looks.parameters());
        used
    }

    pub fn uses_parameter(&self, parameter: ParameterId) -> bool {
        self.kind.uses_parameter(parameter)
            || self.appearance.uses_parameter(parameter)
            || self.piece_looks.uses_parameter(parameter)
    }

    pub fn heap_size(&self) -> usize {
        self.name.len()
            + self.kind.approximate_size()
            + self.appearance.heap_size()
            + self.group.as_ref().map_or(0, String::len)
            + self.piece_looks.heap_size()
            + self.piece_stand_ins.heap_size()
    }

    pub fn separates_pieces(&self) -> bool {
        match &self.kind {
            FeatureKind::Move(movement) => movement.makes_a_body_of_each_copy(),
            FeatureKind::Mirror(mirror) => mirror.makes_a_body_of_each_image(),
            FeatureKind::Pattern(pattern) => pattern.makes_bodies(),
            _ => self.pieces == Pieces::BodyEach && self.can_separate_pieces(),
        }
    }

    pub fn can_separate_pieces(&self) -> bool {
        self.kind
            .solid()
            .is_some_and(|solid| solid.operation() == BodyOperation::NewBody)
    }

    pub fn piece_appearance(&self, key: PieceKey) -> Cow<'_, BodyAppearance> {
        match self.piece_looks.appearance(key) {
            Some(own) => Cow::Borrowed(own),
            None => Cow::Owned(self.inherited_piece_appearance()),
        }
    }

    pub(crate) fn inherited_piece_appearance(&self) -> BodyAppearance {
        BodyAppearance {
            name: None,
            ..self.appearance.clone()
        }
    }

    pub fn body(&self) -> Option<FeatureId> {
        match &self.kind {
            FeatureKind::Solid(solid) => Some(solid.operation().target().unwrap_or(self.id)),
            FeatureKind::Blend(blend) => Some(blend.body),
            FeatureKind::Shell(shell) => Some(shell.body),
            FeatureKind::OffsetFace(offset) => Some(offset.body),
            FeatureKind::MoveFace(moving) => Some(moving.body),
            FeatureKind::Draft(draft) => Some(draft.body),
            FeatureKind::ReplaceFace(replace) => Some(replace.body),
            FeatureKind::DeleteFace(delete) => Some(delete.body),
            FeatureKind::Emboss(emboss) => Some(emboss.body),
            FeatureKind::SplitFace(split) => Some(split.body),

            FeatureKind::Primitive(primitive) => {
                Some(primitive.operation.target().unwrap_or(self.id))
            }

            FeatureKind::Pipe(pipe) => Some(pipe.operation.target().unwrap_or(self.id)),
            FeatureKind::Loft(loft) => Some(loft.operation.target().unwrap_or(self.id)),
            FeatureKind::Coil(coil) => Some(coil.operation.target().unwrap_or(self.id)),
            FeatureKind::Rib(rib) => Some(rib.body),
            FeatureKind::Combine(combine) => Some(combine.body),
            FeatureKind::Move(movement) if movement.copy => Some(self.id),
            FeatureKind::Move(movement) => Some(movement.body),
            FeatureKind::Mate(mate) => Some(mate.body),
            FeatureKind::Mirror(mirror) if mirror.makes_body() => Some(self.id),
            FeatureKind::Mirror(mirror) => Some(mirror.body),
            FeatureKind::Split(split) => Some(split.body),
            FeatureKind::Scale(scale) => Some(scale.body),
            FeatureKind::Hole(hole) => Some(hole.body),
            FeatureKind::Pattern(pattern) if pattern.makes_bodies() => Some(self.id),
            FeatureKind::Pattern(pattern) => Some(pattern.body),
            FeatureKind::Import(_) => Some(self.id),
            FeatureKind::Remove(remove) => Some(remove.body),
            FeatureKind::Thread(thread) if thread.is_modelled() => Some(thread.body),
            FeatureKind::Sketch(_)
            | FeatureKind::Datum(_)
            | FeatureKind::Helix(_)
            | FeatureKind::Thread(_)
            | FeatureKind::Measurement(_)
            | FeatureKind::ReferenceImage(_) => None,
        }
    }

    pub fn bodies(&self) -> Vec<FeatureId> {
        let made_apart = matches!(self.kind, FeatureKind::Split(_)).then_some(self.id);
        let cut_too = self
            .kind
            .solid()
            .map_or(&[][..], SolidFeature::other_bodies);
        let moved = match &self.kind {
            FeatureKind::Move(movement) => movement.changed_bodies(),
            _ => Vec::new(),
        };
        let mirrored = match &self.kind {
            FeatureKind::Mirror(mirror) => mirror.changed_bodies(),
            _ => Vec::new(),
        };
        let mut bodies: Vec<FeatureId> = self.body().into_iter().chain(made_apart).collect();

        for body in cut_too.iter().chain(&moved).chain(&mirrored) {
            if !bodies.contains(body) {
                bodies.push(*body);
            }
        }
        bodies
    }

    pub fn has_modelled_thread(&self) -> bool {
        match &self.kind {
            FeatureKind::Thread(thread) => thread.is_modelled(),
            FeatureKind::Hole(hole) => hole.is_modelled_thread(),
            _ => false,
        }
    }

    pub fn makes_body(&self) -> bool {
        match &self.kind {
            FeatureKind::Solid(solid) => solid.operation() == BodyOperation::NewBody,
            FeatureKind::Import(_) | FeatureKind::Split(_) => true,
            FeatureKind::Primitive(primitive) => primitive.operation == BodyOperation::NewBody,
            FeatureKind::Pipe(pipe) => pipe.operation == BodyOperation::NewBody,
            FeatureKind::Loft(loft) => loft.operation == BodyOperation::NewBody,
            FeatureKind::Coil(coil) => coil.operation == BodyOperation::NewBody,
            FeatureKind::Move(movement) => movement.copy,
            FeatureKind::Mirror(mirror) => mirror.makes_body(),
            FeatureKind::Pattern(pattern) => pattern.makes_bodies(),
            FeatureKind::Mate(_)
            | FeatureKind::Rib(_)
            | FeatureKind::Sketch(_)
            | FeatureKind::Blend(_)
            | FeatureKind::Shell(_)
            | FeatureKind::OffsetFace(_)
            | FeatureKind::MoveFace(_)
            | FeatureKind::Draft(_)
            | FeatureKind::ReplaceFace(_)
            | FeatureKind::DeleteFace(_)
            | FeatureKind::Emboss(_)
            | FeatureKind::SplitFace(_)
            | FeatureKind::Combine(_)
            | FeatureKind::Scale(_)
            | FeatureKind::Hole(_)
            | FeatureKind::Datum(_)
            | FeatureKind::Helix(_)
            | FeatureKind::Remove(_)
            | FeatureKind::Thread(_)
            | FeatureKind::Measurement(_)
            | FeatureKind::ReferenceImage(_) => false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
pub enum RollbackBar {
    #[default]
    AtEnd,
    Before(FeatureId),
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub enum TreeRow {
    Feature(FeatureId),
    Bar,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParameterUser {
    Parameter(ParameterId),
    Feature(FeatureId),
    Configuration(ConfigurationId),
    Configurations,
    Drawing(DrawingId),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Document {
    pub(crate) parameters: ParameterList,
    pub(crate) features: FeatureList,
    pub(crate) next_parameter_id: u64,
    pub(crate) next_feature_id: u64,
    pub(crate) principal_showing: BTreeMap<PrincipalGeometry, PrincipalShowing>,
    pub(crate) rollback: RollbackBar,
    pub(crate) properties: Arc<ModelProperties>,
    pub(crate) views: Arc<SavedViews>,
    pub(crate) selection_sets: Arc<SelectionSets>,
    pub(crate) configurations: Arc<Configurations>,
    pub(crate) drawings: Arc<Drawings>,
}

impl Document {
    pub fn parameters(&self) -> &[Parameter] {
        &self.parameters
    }

    pub fn parameter(&self, id: ParameterId) -> Option<&Parameter> {
        self.parameters.get(id)
    }

    pub fn parameter_named(&self, name: &str) -> Option<&Parameter> {
        self.parameters.named(name)
    }

    pub fn parameter_name(&self, id: ParameterId) -> Option<&str> {
        self.parameter(id).map(|parameter| parameter.name.as_str())
    }

    pub fn features(&self) -> impl ExactSizeIterator<Item = &Feature> + DoubleEndedIterator {
        self.features.iter().map(Arc::as_ref)
    }

    pub(crate) fn feature_handles(&self) -> &[Arc<Feature>] {
        &self.features
    }

    pub fn feature(&self, id: FeatureId) -> Option<&Feature> {
        self.features.get_by_id(id).map(Arc::as_ref)
    }

    pub fn entities_named_in(&self, sketch: FeatureId) -> BTreeSet<EntityId> {
        self.features()
            .flat_map(|feature| feature.kind.named_entities())
            .filter(|(owner, _)| *owner == sketch)
            .map(|(_, entity)| entity)
            .collect()
    }

    pub fn shared_feature(&self, id: FeatureId) -> Option<&Arc<Feature>> {
        self.features.get_by_id(id)
    }

    pub fn body_name(&self, body: FeatureId) -> Option<Cow<'_, str>> {
        let feature = self.feature(body.maker())?;
        let Some(key) = body.piece_key() else {
            return Some(Cow::Borrowed(
                feature.appearance.name.as_deref().unwrap_or(&feature.name),
            ));
        };

        if let Some(own) = feature
            .piece_looks
            .appearance(key)
            .and_then(|appearance| appearance.name.as_deref())
        {
            return Some(Cow::Borrowed(own));
        }

        if let Some(source) = self.image_source(body) {
            let source = self.body_label(source).unwrap_or_default();

            return Some(Cow::Owned(format!("{} (image of {source})", feature.name)));
        }

        if let Some(source) = self.copy_source(body) {
            let source = self.body_label(source).unwrap_or_default();

            return Some(Cow::Owned(format!("{} (copy of {source})", feature.name)));
        }

        if let Some(copy) = self.pattern_copy(body) {
            return Some(Cow::Owned(format!("{} ({copy})", feature.name)));
        }
        Some(Cow::Owned(match self.piece_curve(body) {
            Some(curve) => format!("{} ({curve})", feature.name),
            None => feature.name.clone(),
        }))
    }

    pub fn body_appearance(&self, body: FeatureId) -> Option<Cow<'_, BodyAppearance>> {
        let feature = self.feature(body.maker())?;
        Some(match body.piece_key() {
            Some(key) => feature.piece_appearance(key),
            None => Cow::Borrowed(&feature.appearance),
        })
    }

    pub fn features_on_body(&self, body: FeatureId) -> impl Iterator<Item = &Feature> {
        let making = if body.is_piece() {
            self.features.on_body(body.maker())
        } else {
            &[]
        };
        making
            .iter()
            .chain(self.features.on_body(body))
            .filter_map(|id| self.feature(*id))
    }

    pub fn feature_index(&self, id: FeatureId) -> Option<usize> {
        self.features.position(id)
    }

    pub fn next_parameter_id(&self) -> u64 {
        self.next_parameter_id
    }

    pub fn next_feature_id(&self) -> u64 {
        self.next_feature_id
    }

    pub fn principal_showing(&self, geometry: PrincipalGeometry) -> PrincipalShowing {
        self.principal_showing
            .get(&geometry)
            .copied()
            .unwrap_or_default()
    }

    pub fn is_principal_hidden(&self, geometry: PrincipalGeometry) -> bool {
        self.principal_showing(geometry) == PrincipalShowing::Hidden
    }

    pub fn hidden_principal(&self) -> impl Iterator<Item = PrincipalGeometry> + '_ {
        self.principal_set_to(PrincipalShowing::Hidden)
    }

    pub fn principal_set_to(
        &self,
        showing: PrincipalShowing,
    ) -> impl Iterator<Item = PrincipalGeometry> + '_ {
        self.principal_showing
            .iter()
            .filter(move |(_, set)| **set == showing)
            .map(|(geometry, _)| *geometry)
    }

    pub fn properties(&self) -> &ModelProperties {
        &self.properties
    }

    pub fn saved_views(&self) -> &SavedViews {
        &self.views
    }

    pub fn selection_sets(&self) -> &SelectionSets {
        &self.selection_sets
    }

    pub fn rollback_bar(&self) -> RollbackBar {
        self.rollback
    }

    pub fn bar_index(&self) -> usize {
        match self.rollback {
            RollbackBar::AtEnd => self.features.len(),

            RollbackBar::Before(feature) => {
                self.feature_index(feature).unwrap_or(self.features.len())
            }
        }
    }

    #[must_use]
    pub fn rolled_back_before(&self, feature: FeatureId) -> Self {
        Self {
            rollback: RollbackBar::Before(feature),
            ..self.clone()
        }
    }

    pub fn is_rolled_back(&self, id: FeatureId) -> bool {
        self.feature_index(id)
            .is_some_and(|index| index >= self.bar_index())
    }

    pub fn is_active(&self, id: FeatureId) -> bool {
        self.feature(id)
            .is_some_and(|feature| !feature.suppressed && !self.is_rolled_back(id))
    }

    pub fn has_modelled_threads(&self) -> bool {
        self.features().any(Feature::has_modelled_thread)
    }

    pub fn threads_as_cosmetic(&self) -> Self {
        let mut shown = self.clone();
        let modelled: Vec<FeatureId> = self
            .features()
            .filter(|feature| feature.has_modelled_thread())
            .map(Feature::id)
            .collect();

        for id in modelled {
            if let Some(feature) = shown.features.get_mut_by_id(id) {
                let feature = Arc::make_mut(feature);
                match &mut feature.kind {
                    FeatureKind::Thread(thread) => thread.form = ThreadForm::Cosmetic,
                    FeatureKind::Hole(hole) => hole.thread.form = ThreadForm::Cosmetic,
                    _ => {}
                }
            }
        }
        shown
    }

    pub fn active_features(&self) -> impl DoubleEndedIterator<Item = &Feature> {
        self.features()
            .take(self.bar_index())
            .filter(|feature| !feature.suppressed)
    }

    pub fn bar_before_index(&self, index: usize) -> RollbackBar {
        self.features
            .get(index)
            .map_or(RollbackBar::AtEnd, |feature| {
                RollbackBar::Before(feature.id)
            })
    }

    pub fn tree_rows(&self) -> Vec<TreeRow> {
        let bar = self.bar_index();
        let mut rows: Vec<TreeRow> = self
            .features
            .iter()
            .map(|feature| TreeRow::Feature(feature.id))
            .collect();

        rows.insert(bar.min(rows.len()), TreeRow::Bar);
        rows
    }

    pub fn same_content(&self, other: &Self) -> bool {
        self.parameters == other.parameters
            && self.principal_showing == other.principal_showing
            && self.properties == other.properties
            && self.views == other.views
            && self.selection_sets == other.selection_sets
            && self.configurations.same_content(&other.configurations)
            && self.drawings.same_content(&other.drawings)
            && self.rollback == other.rollback
            && self.features.len() == other.features.len()
            && self
                .features
                .iter()
                .zip(other.features.iter())
                .all(|(own, theirs)| Arc::ptr_eq(own, theirs) || own.same_content(theirs))
    }

    pub fn transaction_to(&self, target: &Self, label: impl Into<String>) -> Transaction {
        let unroll = (self.rollback != RollbackBar::AtEnd).then_some(Edit::SetRollbackBar {
            bar: RollbackBar::AtEnd,
        });
        let removals = unroll
            .into_iter()
            .chain(
                self.features
                    .iter()
                    .rev()
                    .map(|feature| Edit::RemoveFeature { id: feature.id }),
            )
            .chain(
                self.parameters
                    .iter()
                    .map(|parameter| Edit::SetParameterExpression {
                        id: parameter.id,
                        expression: Expression::Number(0.0),
                    }),
            )
            .chain(
                self.parameters
                    .iter()
                    .rev()
                    .map(|parameter| Edit::RemoveParameter { id: parameter.id }),
            );
        let insertions = target
            .parameters
            .iter()
            .enumerate()
            .map(|(index, parameter)| Edit::InsertParameter {
                index,
                parameter: Parameter {
                    expression: Expression::Number(0.0),
                    ..parameter.clone()
                },
            })
            .chain(
                target
                    .parameters
                    .iter()
                    .map(|parameter| Edit::SetParameterExpression {
                        id: parameter.id,
                        expression: parameter.expression.clone(),
                    }),
            )
            .chain(target.features.iter().enumerate().map(|(index, feature)| {
                Edit::InsertFeature {
                    index,
                    feature: self.keeping_sketch_ids(feature),
                }
            }));
        let visibility = PrincipalGeometry::ALL
            .into_iter()
            .filter(|geometry| {
                self.principal_showing(*geometry) != target.principal_showing(*geometry)
            })
            .map(|geometry| Edit::SetPrincipalShowing {
                geometry,
                showing: target.principal_showing(geometry),
            });
        let rollback = (target.rollback != RollbackBar::AtEnd).then_some(Edit::SetRollbackBar {
            bar: target.rollback,
        });
        let properties = (self.properties != target.properties).then(|| Edit::SetModelProperties {
            properties: Box::new(ModelProperties::clone(&target.properties)),
        });
        let views = (self.views != target.views).then(|| Edit::SetSavedViews {
            views: Box::new(SavedViews::clone(&target.views)),
        });
        let selection_sets =
            (self.selection_sets != target.selection_sets).then(|| Edit::SetSelectionSets {
                sets: Box::new(SelectionSets::clone(&target.selection_sets)),
            });
        let drawings_name_a_removed_parameter = self.drawings.parameters().next().is_some();
        let drawings = (drawings_name_a_removed_parameter
            || !self.drawings.same_content(&target.drawings))
        .then(|| Edit::SetDrawings {
            drawings: Box::new(Drawings::clone(&target.drawings)),
        });
        let drawings_clearing = drawings_name_a_removed_parameter.then(|| Edit::SetDrawings {
            drawings: Box::default(),
        });
        let configurations_name_a_removed_parameter = self
            .configurations
            .parameters_named()
            .any(|id| self.parameter(id).is_some());
        let configurations = (configurations_name_a_removed_parameter
            || !self.configurations.same_content(&target.configurations))
        .then(|| Edit::SetConfigurations {
            configurations: Box::new(Configurations::clone(&target.configurations)),
        });
        let deactivation = configurations
            .as_ref()
            .and(self.configurations.active)
            .map(|_| Edit::SetActiveConfiguration { active: None });
        let clearing = (configurations.is_some() && !self.configurations.is_empty()).then(|| {
            Edit::SetConfigurations {
                configurations: Box::default(),
            }
        });
        Transaction::new(
            label,
            deactivation
                .into_iter()
                .chain(clearing)
                .chain(drawings_clearing)
                .chain(removals)
                .chain(insertions)
                .chain(visibility)
                .chain(rollback)
                .chain(properties)
                .chain(views)
                .chain(selection_sets)
                .chain(drawings)
                .chain(configurations)
                .collect(),
        )
    }

    fn keeping_sketch_ids(&self, restored: &Arc<Feature>) -> Arc<Feature> {
        let current = self
            .feature(restored.id)
            .and_then(|feature| feature.kind.sketch())
            .map(Sketch::next_id);
        match (restored.kind.sketch(), current) {
            (Some(sketch), Some(next_id)) if next_id > sketch.next_id() => {
                let mut raised = Feature::clone(restored);

                if let Some(sketch) = raised.kind.sketch_mut() {
                    sketch.reserve_ids_below(next_id);
                }
                Arc::new(raised)
            }

            _ => Arc::clone(restored),
        }
    }

    pub fn reserve_ids_below(&mut self, next_parameter_id: u64, next_feature_id: u64) {
        self.next_parameter_id = self
            .next_parameter_id
            .max(next_parameter_id.min(FIRST_UNSTORABLE_ID));
        self.next_feature_id = self
            .next_feature_id
            .max(next_feature_id.min(FIRST_UNSTORABLE_ID));
    }

    pub fn parse(&self, text: &str) -> Result<Expression, ParseError> {
        Expression::parse(text, &|name| self.parameter_named(name).map(Parameter::id))
    }

    pub fn expression_text(&self, expression: &Expression) -> String {
        expression.to_text(&|id| self.parameter_name(id))
    }

    pub fn used_parameters(&self) -> BTreeSet<ParameterId> {
        let by_parameters = self
            .parameters
            .iter()
            .flat_map(|parameter| parameter.expression.parameters());
        let by_features = self
            .features
            .iter()
            .flat_map(|feature| feature.parameters());
        by_parameters
            .chain(by_features)
            .chain(self.configurations.parameters_named())
            .chain(self.drawings.parameters())
            .collect()
    }

    pub fn parameter_user_ids(&self, parameter: ParameterId) -> Vec<ParameterUser> {
        let parameters = self
            .parameters
            .iter()
            .filter(|other| other.expression.uses(parameter))
            .map(|other| ParameterUser::Parameter(other.id));
        let features = self
            .features
            .iter()
            .filter(|feature| feature.uses_parameter(parameter))
            .map(|feature| ParameterUser::Feature(feature.id()));
        parameters
            .chain(features)
            .chain(self.configuration_user_ids(parameter))
            .chain(self.drawing_user_ids(parameter))
            .collect()
    }

    pub fn parameter_users(&self, parameter: ParameterId) -> Vec<String> {
        let parameters = self
            .parameters
            .iter()
            .filter(|other| other.expression.uses(parameter))
            .map(|other| other.name.clone());
        let features = self
            .features
            .iter()
            .filter(|feature| feature.uses_parameter(parameter))
            .map(|feature| feature.name.clone());
        parameters
            .chain(features)
            .chain(self.configuration_users(parameter))
            .chain(self.drawing_users(parameter))
            .collect()
    }

    pub(crate) fn parameter_dependencies(&self) -> BTreeMap<ParameterId, BTreeSet<ParameterId>> {
        let ids: BTreeSet<ParameterId> = self.parameters.iter().map(Parameter::id).collect();
        self.parameters
            .iter()
            .map(|parameter| {
                let existing = parameter
                    .expression
                    .parameters()
                    .into_iter()
                    .filter(|used| ids.contains(used))
                    .collect();
                (parameter.id, existing)
            })
            .collect()
    }

    pub fn cycle_through(
        &self,
        target: ParameterId,
        expression: &Expression,
    ) -> Option<Vec<ParameterId>> {
        path_to(
            target,
            expression.parameters(),
            &self.parameter_dependencies(),
        )
    }
}

pub(crate) fn path_to(
    target: ParameterId,
    first_steps: impl IntoIterator<Item = ParameterId>,
    dependencies: &BTreeMap<ParameterId, BTreeSet<ParameterId>>,
) -> Option<Vec<ParameterId>> {
    let mut parents = BTreeMap::new();
    let mut queue = VecDeque::new();

    for step in first_steps {
        if parents.insert(step, target).is_none() {
            queue.push_back(step);
        }
    }

    while let Some(current) = queue.pop_front() {
        if current == target {
            return Some(path_back_to(target, &parents));
        }

        for next in dependencies.get(&current).into_iter().flatten() {
            if !parents.contains_key(next) {
                parents.insert(*next, current);
                queue.push_back(*next);
            }
        }
    }
    None
}

fn path_back_to(
    target: ParameterId,
    parents: &BTreeMap<ParameterId, ParameterId>,
) -> Vec<ParameterId> {
    let mut path = vec![target];
    let mut current = parents.get(&target).copied();

    while let Some(step) = current {
        path.push(step);

        if step == target || path.len() > parents.len() + 1 {
            break;
        }

        current = parents.get(&step).copied();
    }

    path.reverse();
    path
}

pub(crate) fn list_names(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [only] => only.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}
