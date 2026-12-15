use std::collections::{BTreeMap, BTreeSet};

use caditor_expression::{Dimension, Expression, ParameterId, Quantity};
use caditor_geometry::{Plane, Point2, Point3, RigidTransform, Vector2, Vector3, larger};
use caditor_kernel::{
    AngularExtent, Axis2, BooleanOperation, EndMoveError, FaceId, FaceOrigin, LINEAR_RESOLUTION,
    LinearExtent, MAX_SIZE, Profile, ProfileCurve, RING_ENTITY, ReachError, Region, Solid,
    StopError, boolean, extrude, move_end, next_face, revolve, stop_at_body,
};
use caditor_sketch::{Entity, EntityId, Sketch};

use crate::{
    attachment::AttachmentError,
    datum::{PlaneReference, Resolver, capitalized, describe_plane},
    describe::{describe_origin, lowercase_first},
    document::{Feature, FeatureId},
    failure::{Cause, Expected, Upstream},
    hole_standard::HoleStandard,
    landing::{Landed, Landing},
    recompute::{CancelToken, Failure, FeatureError, FeatureResult, FixTarget, Inputs},
    solid::{ReachedEnd, ReachedSide, SolidResult},
    thread::{self, Bore, ThreadCause, ThreadForm, cut_thread, hole_thread},
    thread_standard::{ThreadClass, ThreadDesignation, ThreadFamily, ThreadHand, ThreadSide},
    tolerance,
    trouble::{Adjust, Trouble, boolean_trouble},
};

pub const MAX_HOLES: usize = 100;
pub const MAX_HOLE_STEPS: usize = 8;
const PARTS: u64 = 16;
const STEP_SHIFT: u32 = 56;
const THREAD_SHIFT: u32 = 55;
const THREAD_PART_BITS: u32 = 16;
const THREAD_PART_MASK: u64 = (1 << THREAD_PART_BITS) - 1;
const THREAD_WALL_MASK: u64 = (1 << (THREAD_SHIFT - THREAD_PART_BITS)) - 1;
const THREAD_RING_PART: u64 = 1 << (THREAD_PART_BITS - 1);
const MARGIN: f64 = 1.0;
const THROUGH_ALL_REACH: f64 = 0.05;
const END_OFFSET: &str = "end offset";
pub const MAX_CONE_ANGLE: f64 = 179.0;

#[derive(Clone, Debug, PartialEq)]
pub enum HoleDepth {
    Blind(Expression),
    ThroughAll,
    UpToNext {
        offset: Option<Box<Expression>>,
    },
    UpToFace {
        target: Box<PlaneReference>,
        offset: Option<Box<Expression>>,
    },
}

impl HoleDepth {
    pub fn up_to_next() -> Self {
        Self::UpToNext { offset: None }
    }

    pub fn up_to_face(target: PlaneReference) -> Self {
        Self::UpToFace {
            target: Box::new(target),
            offset: None,
        }
    }

    pub fn is_blind(&self) -> bool {
        matches!(self, Self::Blind(_))
    }

    pub fn target(&self) -> Option<&PlaneReference> {
        match self {
            Self::UpToFace { target, .. } => Some(target),
            Self::Blind(_) | Self::ThroughAll | Self::UpToNext { .. } => None,
        }
    }

    pub fn offset(&self) -> Option<&Expression> {
        match self {
            Self::UpToNext { offset } | Self::UpToFace { offset, .. } => offset.as_deref(),
            Self::Blind(_) | Self::ThroughAll => None,
        }
    }

    pub fn takes_offset(&self) -> bool {
        matches!(self, Self::UpToNext { .. } | Self::UpToFace { .. })
    }

    #[must_use]
    pub fn with_offset(self, offset: Option<Expression>) -> Self {
        let offset = offset.map(Box::new);
        match self {
            Self::UpToNext { .. } => Self::UpToNext { offset },
            Self::UpToFace { target, .. } => Self::UpToFace { target, offset },
            other @ (Self::Blind(_) | Self::ThroughAll) => other,
        }
    }

    fn expressions(&self) -> Vec<&Expression> {
        match self {
            Self::Blind(depth) => vec![depth],

            Self::UpToNext { offset } | Self::UpToFace { offset, .. } => {
                offset.as_deref().into_iter().collect()
            }

            Self::ThroughAll => Vec::new(),
        }
    }

    pub fn expressions_mut(&mut self) -> Vec<&mut Expression> {
        match self {
            Self::Blind(depth) => vec![depth],

            Self::UpToNext { offset } | Self::UpToFace { offset, .. } => {
                offset.as_deref_mut().into_iter().collect()
            }

            Self::ThroughAll => Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum HoleBottom {
    #[default]
    Flat,
    DrillPoint(Expression),
}

#[derive(Clone, Debug, PartialEq)]
pub enum HoleStyle {
    Plain,
    Counterbore {
        diameter: Expression,
        depth: Expression,
    },
    Countersink {
        diameter: Expression,
        angle: Expression,
    },
    Stepped(Vec<HoleStep>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct HoleStep {
    pub diameter: Expression,
    pub depth: Expression,
}

impl HoleStyle {
    pub fn same_kind(&self, other: &Self) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }

    fn expressions(&self) -> Vec<&Expression> {
        match self {
            Self::Plain => Vec::new(),
            Self::Counterbore { diameter, depth } => vec![diameter, depth],
            Self::Countersink { diameter, angle } => vec![diameter, angle],
            Self::Stepped(steps) => steps
                .iter()
                .flat_map(|step| [&step.diameter, &step.depth])
                .collect(),
        }
    }

    fn expressions_mut(&mut self) -> Vec<&mut Expression> {
        match self {
            Self::Plain => Vec::new(),
            Self::Counterbore { diameter, depth } => vec![diameter, depth],
            Self::Countersink { diameter, angle } => vec![diameter, angle],
            Self::Stepped(steps) => steps
                .iter_mut()
                .flat_map(|step| [&mut step.diameter, &mut step.depth])
                .collect(),
        }
    }

    fn heap_size(&self) -> usize {
        match self {
            Self::Stepped(steps) => size_of_val(steps.as_slice()),
            Self::Plain | Self::Counterbore { .. } | Self::Countersink { .. } => 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum HoleShape {
    Round,
    Slot {
        length: Expression,
        angle: Expression,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HoleSizing {
    #[default]
    Typed,
    Circles,
    CirclesAndHeads,
}

impl HoleSizing {
    pub fn by_circles(self) -> bool {
        matches!(self, Self::Circles | Self::CirclesAndHeads)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hole {
    pub sketch: FeatureId,
    pub body: FeatureId,
    pub diameter: Expression,
    pub depth: HoleDepth,
    pub style: HoleStyle,
    pub reversed: bool,
    pub shape: HoleShape,
    pub standard: Option<HoleStandard>,
    pub sizing: HoleSizing,
    pub bottom: HoleBottom,
    pub thread: TappedThread,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TappedThread {
    pub class: Option<ThreadClass>,
    pub hand: ThreadHand,
    pub depth: Option<Expression>,
    pub form: ThreadForm,
}

impl Hole {
    pub fn expressions(&self) -> Vec<&Expression> {
        let mut expressions = vec![&self.diameter];

        expressions.extend(self.depth.expressions());
        expressions.extend(self.style.expressions());

        if let HoleShape::Slot { length, angle } = &self.shape {
            expressions.extend([length, angle]);
        }

        if let HoleBottom::DrillPoint(angle) = &self.bottom {
            expressions.push(angle);
        }

        expressions.extend(&self.thread.depth);
        expressions
    }

    pub fn expressions_mut(&mut self) -> Vec<&mut Expression> {
        let mut expressions = vec![&mut self.diameter];

        expressions.extend(self.depth.expressions_mut());
        expressions.extend(self.style.expressions_mut());

        if let HoleShape::Slot { length, angle } = &mut self.shape {
            expressions.extend([length, angle]);
        }

        if let HoleBottom::DrillPoint(angle) = &mut self.bottom {
            expressions.push(angle);
        }

        expressions.extend(&mut self.thread.depth);
        expressions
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
        BTreeSet::from([self.sketch, self.body])
    }

    pub fn end_body(&self) -> Option<FeatureId> {
        self.depth.target().and_then(PlaneReference::body)
    }

    pub fn end_datum(&self) -> Option<FeatureId> {
        self.depth.target().and_then(PlaneReference::datum)
    }

    pub fn end_frame(&self) -> Option<FeatureId> {
        self.depth.target().and_then(PlaneReference::frame)
    }

    pub fn origin_features(&self) -> BTreeSet<FeatureId> {
        self.depth
            .target()
            .map(PlaneReference::origin_features)
            .unwrap_or_default()
    }

    pub fn heap_size(&self) -> usize {
        self.depth.target().map_or(0, PlaneReference::heap_size)
            + self.style.heap_size()
            + self
                .expressions()
                .into_iter()
                .map(Expression::heap_size)
                .sum::<usize>()
    }

    pub(crate) fn is_wall(entity: u64) -> bool {
        entity >> THREAD_SHIFT == 0 && entity % PARTS == HolePart::Wall as u64
    }

    pub(crate) fn point_of(entity: u64) -> u64 {
        let wall = Self::thread_part(entity).map_or(entity, |(wall, _)| wall);
        (wall & ((1 << THREAD_SHIFT) - 1)) / PARTS
    }

    pub fn is_modelled_thread(&self) -> bool {
        self.thread.form == ThreadForm::Modelled
            && hole_thread(self).is_some_and(|thread| thread.size.family().can_be_modelled())
    }

    pub(crate) fn thread_entity(wall: u64, part: u64) -> u64 {
        let code = match part.checked_sub(RING_ENTITY) {
            Some(ring) => THREAD_RING_PART | ring,
            None => part,
        };
        (1 << THREAD_SHIFT)
            | ((wall & THREAD_WALL_MASK) << THREAD_PART_BITS)
            | (code & THREAD_PART_MASK)
    }

    pub(crate) fn thread_part(entity: u64) -> Option<(u64, u64)> {
        if entity >> THREAD_SHIFT != 1 {
            return None;
        }

        let wall = (entity >> THREAD_PART_BITS) & THREAD_WALL_MASK;
        let code = entity & THREAD_PART_MASK;
        let part = if code & THREAD_RING_PART == 0 {
            code
        } else {
            RING_ENTITY + (code & !THREAD_RING_PART)
        };
        Some((wall, part))
    }

    pub fn part_name(entity: u64) -> String {
        if let Some((_, part)) = Self::thread_part(entity) {
            return thread::part_name(part).to_owned();
        }

        let step = entity >> STEP_SHIFT;
        let part = HolePart::ALL
            .into_iter()
            .find(|candidate| *candidate as u64 == entity % PARTS);
        match part {
            Some(part) if step > 0 => part.step_name(step + 1),
            Some(part) => part.name().to_owned(),
            None => "face".to_owned(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HolePart {
    Top = 0,
    Wall = 1,
    Bottom = 2,
    Axis = 3,
    CounterboreWall = 4,
    CounterboreFloor = 5,
    Countersink = 6,
    SlotSide = 7,
    SlotEnd = 8,
    SlotOtherSide = 9,
    SlotOtherEnd = 10,
    CounterboreSide = 11,
    CounterboreEnd = 12,
    CounterboreOtherSide = 13,
    CounterboreOtherEnd = 14,
}

impl HolePart {
    const ALL: [Self; 15] = [
        Self::Top,
        Self::Wall,
        Self::Bottom,
        Self::Axis,
        Self::CounterboreWall,
        Self::CounterboreFloor,
        Self::Countersink,
        Self::SlotSide,
        Self::SlotEnd,
        Self::SlotOtherSide,
        Self::SlotOtherEnd,
        Self::CounterboreSide,
        Self::CounterboreEnd,
        Self::CounterboreOtherSide,
        Self::CounterboreOtherEnd,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Wall => "wall",
            Self::Bottom => "bottom",

            Self::CounterboreWall | Self::CounterboreSide | Self::CounterboreOtherSide => {
                "counterbore wall"
            }

            Self::CounterboreFloor => "counterbore floor",
            Self::Countersink => "countersink",
            Self::SlotSide | Self::SlotOtherSide => "slot side",
            Self::SlotEnd | Self::SlotOtherEnd => "slot end",
            Self::CounterboreEnd | Self::CounterboreOtherEnd => "counterbore end",
            Self::Top | Self::Axis => "face",
        }
    }

    fn step_name(self, step: u64) -> String {
        match self {
            Self::CounterboreWall
            | Self::CounterboreSide
            | Self::CounterboreOtherSide
            | Self::CounterboreEnd
            | Self::CounterboreOtherEnd => format!("step {step} wall"),
            Self::CounterboreFloor => format!("step {step} floor"),
            other => other.name().to_owned(),
        }
    }
}

fn step_entity(base: u64, step: usize, part: HolePart) -> u64 {
    let offset = (step as u64).wrapping_shl(STEP_SHIFT);
    base.wrapping_add(offset).wrapping_add(part as u64)
}

pub fn centres(sketch: &Sketch) -> Vec<(EntityId, Point2)> {
    let circled = sketch.entities().filter_map(|(id, entity)| match entity {
        Entity::Circle { center, .. } if !sketch.is_construction(id) => Some(*center),
        _ => None,
    });
    let points: BTreeSet<EntityId> = sketch.layout_points().into_iter().chain(circled).collect();
    points
        .into_iter()
        .filter_map(|id| Some((id, sketch.point(id)?)))
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CircleSize {
    pub circle: EntityId,
    pub diameter: f64,
}

pub fn circle_sizes(sketch: &Sketch) -> BTreeMap<EntityId, CircleSize> {
    let mut sizes: BTreeMap<EntityId, CircleSize> = BTreeMap::new();

    for (circle, entity) in sketch.entities() {
        let Entity::Circle { center, radius } = entity else {
            continue;
        };

        if sketch.is_construction(circle) {
            continue;
        }

        let size = CircleSize {
            circle,
            diameter: 2.0 * radius,
        };

        sizes
            .entry(*center)
            .and_modify(|smallest| {
                if size.diameter < smallest.diameter {
                    *smallest = size;
                }
            })
            .or_insert(size);
    }
    sizes
}

struct Sized {
    diameter: f64,
    circle: String,
    heads: bool,
}

struct Values {
    diameter: f64,
    depth: Option<f64>,
    style: StyleValues,
    slot: Option<SlotValues>,
    point_half_angle: Option<f64>,
}

#[derive(Clone, Copy)]
struct SlotValues {
    length: f64,
    angle: f64,
}

#[derive(Clone, Copy)]
struct StepValues {
    diameter: f64,
    floor: f64,
}

enum StyleValues {
    Plain,
    Stepped(Vec<StepValues>),
    Countersink { diameter: f64, half_angle: f64 },
}

struct Context<'a> {
    feature: &'a Feature,
    inputs: &'a Inputs<'a>,
}

impl Context<'_> {
    fn name(&self, id: FeatureId) -> String {
        self.inputs.document.body_label(id).unwrap_or_default()
    }

    fn error(&self, cause: HoleCause) -> Failure {
        self.error_at(cause, self.feature.id())
    }

    fn error_at(&self, cause: HoleCause, target: FeatureId) -> Failure {
        Failure::from(FeatureError::new(cause).fixing(FixTarget::Feature(target)))
    }

    fn value(
        &self,
        expression: &Expression,
        dimension: Dimension,
        what: &str,
    ) -> Result<f64, Failure> {
        let expected = if dimension == Dimension::ANGLE {
            Expected::Angle(90.0)
        } else {
            Expected::Length(6.0)
        };
        expression
            .evaluate_as(dimension, &|id| self.inputs.parameters.value(id))
            .map_err(|error| {
                Failure::from(FeatureError::unevaluable(
                    self.feature.id(),
                    what,
                    expected,
                    error,
                ))
            })
    }

    fn length(&self, expression: &Expression, what: &str) -> Result<f64, Failure> {
        let value = self.value(expression, Dimension::LENGTH, what)?;

        if value <= 0.0 {
            return Err(self.error(HoleCause::NotPositive {
                what: what.to_owned(),
            }));
        }

        if value > MAX_SIZE {
            return Err(Failure::from(FeatureError::too_big(
                FixTarget::Feature(self.feature.id()),
                what,
            )));
        }
        Ok(value)
    }

    fn tapped_thread(&self, definition: &Hole) -> Result<Option<f64>, Failure> {
        let Some(designation) = hole_thread(definition) else {
            return Ok(None);
        };
        let family = designation.size.family();

        if !family
            .classes(ThreadSide::Internal)
            .contains(&designation.class)
        {
            return Err(self.error(HoleCause::ClassNotOffered {
                class: designation.class,
                family,
            }));
        }
        definition
            .thread
            .depth
            .as_ref()
            .map(|depth| self.length(depth, "thread depth"))
            .transpose()
    }

    fn tap(
        &self,
        body: &Solid,
        designation: ThreadDesignation,
        depth: Option<f64>,
    ) -> Result<(Solid, Vec<Solid>), Failure> {
        let raw = self.feature.id().raw();
        let mut walls: BTreeMap<u64, Vec<FaceId>> = BTreeMap::new();

        for (id, face) in body.faces() {
            if let Some(FaceOrigin::Side { feature, entity }) = face.origin()
                && feature == raw
                && Hole::is_wall(entity)
            {
                walls.entry(entity).or_default().push(id);
            }
        }

        let mut tapped = body.clone();
        let mut tools = Vec::new();

        for (wall, faces) in walls {
            let face = describe_origin(
                self.inputs.document,
                faces
                    .first()
                    .and_then(|face| body.face(*face))
                    .and_then(|face| face.origin()),
            );
            let Ok(bore) = Bore::of(body, &faces) else {
                continue;
            };
            let Some(spec) = bore.modelled_spec(designation.size, designation.hand, depth, false)
            else {
                continue;
            };
            let number = |part: u64| Hole::thread_entity(wall, part);

            let (cut, made) = cut_thread(&tapped, &spec, raw, Some(&number)).map_err(|error| {
                ThreadCause::cutting(
                    self.feature.id(),
                    designation.size,
                    bore.side,
                    &lowercase_first(&face),
                    error,
                )
            })?;

            tapped = cut;
            tools.extend(made);
        }
        Ok((tapped, tools))
    }

    fn steps(
        &self,
        steps: &[HoleStep],
        diameter: f64,
        depth: Option<f64>,
        head_scale: f64,
        hole: &str,
    ) -> Result<StyleValues, Failure> {
        if steps.is_empty() || steps.len() > MAX_HOLE_STEPS {
            return Err(self.error(HoleCause::StepCount { count: steps.len() }));
        }

        let mut values: Vec<StepValues> = Vec::with_capacity(steps.len());

        for (index, step) in steps.iter().enumerate() {
            let number = index + 1;
            let wide =
                self.length(&step.diameter, &format!("step {number} diameter"))? * head_scale;
            let deep = self.length(&step.depth, &format!("step {number} depth"))? * head_scale;

            if let Some(above) = values.last()
                && wide >= above.diameter
            {
                return Err(self.error(HoleCause::StepNotNarrower { number }));
            }

            if wide <= diameter {
                return Err(self.error(HoleCause::StepNotWider {
                    number,
                    hole: hole.to_owned(),
                }));
            }

            let floor = values.last().map_or(0.0, |above| above.floor) + deep;

            values.push(StepValues {
                diameter: wide,
                floor,
            });
        }

        let reach = values.last().map_or(0.0, |deepest| deepest.floor);

        if depth.is_some_and(|depth| reach >= depth) {
            return Err(self.error(HoleCause::StepsAsDeep));
        }
        Ok(StyleValues::Stepped(values))
    }

    fn values(&self, definition: &Hole, sized: Option<&Sized>) -> Result<Values, Failure> {
        let typed = self.length(&definition.diameter, "diameter")?;
        let diameter = sized.map_or(typed, |sized| sized.diameter);
        let head_scale = sized
            .filter(|sized| sized.heads)
            .map_or(1.0, |sized| sized.diameter / typed);
        let hole = sized.map_or_else(|| "the hole".to_owned(), |sized| sized.circle.clone());
        let depth = match &definition.depth {
            HoleDepth::Blind(depth) => Some(self.length(depth, "depth")?),
            HoleDepth::ThroughAll | HoleDepth::UpToNext { .. } | HoleDepth::UpToFace { .. } => None,
        };

        let style = match &definition.style {
            HoleStyle::Plain => StyleValues::Plain,

            HoleStyle::Counterbore {
                diameter: wide,
                depth: shallow,
            } => {
                let wide = self.length(wide, "counterbore diameter")? * head_scale;
                let shallow = self.length(shallow, "counterbore depth")? * head_scale;

                if wide <= diameter {
                    return Err(self.error(HoleCause::CounterboreNotWider { hole }));
                }

                if depth.is_some_and(|depth| shallow >= depth) {
                    return Err(self.error(HoleCause::CounterboreAsDeep));
                }
                StyleValues::Stepped(vec![StepValues {
                    diameter: wide,
                    floor: shallow,
                }])
            }

            HoleStyle::Stepped(steps) => self.steps(steps, diameter, depth, head_scale, &hole)?,

            HoleStyle::Countersink {
                diameter: wide,
                angle,
            } => {
                let wide = self.length(wide, "countersink diameter")? * head_scale;
                let angle = self.value(angle, Dimension::ANGLE, "countersink angle")?;

                if wide <= diameter {
                    return Err(self.error(HoleCause::CountersinkNotWider { hole }));
                }

                if angle <= 0.0 || angle > MAX_CONE_ANGLE {
                    return Err(self.error(HoleCause::CountersinkAngle));
                }

                let half_angle = (angle / 2.0).to_radians();
                let cone = (wide - diameter) / 2.0 / half_angle.tan();

                if depth.is_some_and(|depth| cone >= depth) {
                    return Err(self.error(HoleCause::CountersinkAsDeep));
                }
                StyleValues::Countersink {
                    diameter: wide,
                    half_angle,
                }
            }
        };
        let point_half_angle = match &definition.bottom {
            HoleBottom::Flat => None,

            HoleBottom::DrillPoint(angle) => {
                let angle = self.value(angle, Dimension::ANGLE, "drill point angle")?;

                if angle <= 0.0 || angle > MAX_CONE_ANGLE {
                    return Err(self.error(HoleCause::DrillPointAngle));
                }
                depth.map(|_| (angle / 2.0).to_radians())
            }
        };

        let slot = match &definition.shape {
            HoleShape::Round => None,

            HoleShape::Slot { length, angle } => {
                if matches!(style, StyleValues::Countersink { .. }) {
                    return Err(self.error(HoleCause::SlotCountersunk));
                }

                if point_half_angle.is_some() {
                    return Err(self.error(HoleCause::SlotDrillPoint));
                }
                Some(SlotValues {
                    length: self.length(length, "slot length")?,
                    angle: self
                        .value(angle, Dimension::ANGLE, "slot angle")?
                        .to_radians(),
                })
            }
        };
        Ok(Values {
            diameter,
            depth,
            style,
            slot,
            point_half_angle,
        })
    }
}

fn outline(values: &Values, depth: f64, base: u64) -> Vec<(Point2, u64)> {
    let radius = values.diameter / 2.0;
    let top = MARGIN;
    let own = |part: HolePart| base.wrapping_add(part as u64);
    let tip = values
        .point_half_angle
        .map_or(0.0, |half_angle| radius / half_angle.tan());

    let bore = [
        (Point2::new(radius, -depth), own(HolePart::Bottom)),
        (Point2::new(0.0, -depth - tip), own(HolePart::Axis)),
    ];
    let mut outline = vec![(Point2::new(0.0, top), own(HolePart::Top))];

    match &values.style {
        StyleValues::Plain => outline.push((Point2::new(radius, top), own(HolePart::Wall))),

        StyleValues::Stepped(steps) => {
            let mut above = top;

            for (index, step) in steps.iter().enumerate() {
                let wide = step.diameter / 2.0;

                outline.extend([
                    (
                        Point2::new(wide, above),
                        step_entity(base, index, HolePart::CounterboreWall),
                    ),
                    (
                        Point2::new(wide, -step.floor),
                        step_entity(base, index, HolePart::CounterboreFloor),
                    ),
                ]);
                above = -step.floor;
            }

            outline.push((Point2::new(radius, above), own(HolePart::Wall)));
        }

        StyleValues::Countersink {
            diameter: wide,
            half_angle,
        } => {
            let slope = half_angle.tan();

            outline.extend([
                (
                    Point2::new(wide / 2.0 + top * slope, top),
                    own(HolePart::Countersink),
                ),
                (
                    Point2::new(radius, -(wide / 2.0 - radius) / slope),
                    own(HolePart::Wall),
                ),
            ]);
        }
    }

    outline.extend(bore);
    outline
}

fn tool(
    context: &Context<'_>,
    frame: &Plane,
    centre: Point3,
    up: Vector3,
    outline: &[(Point2, u64)],
    feature: u64,
) -> Result<Solid, Failure> {
    let unusable = || context.error(HoleCause::Unshapable);
    let across = frame.x_axis();

    let plane = Plane::from_frame(centre, across.cross(up), across).ok_or_else(unusable)?;
    let curves: Vec<ProfileCurve> = outline
        .iter()
        .zip(outline.iter().cycle().skip(1))
        .map(|((start, entity), (end, _))| ProfileCurve::line(*entity, *start, *end))
        .collect();
    let profile = Profile::new(&curves).map_err(|_| unusable())?;
    let axis = Axis2::new(Point2::ZERO, Vector2::Y).map_err(|_| unusable())?;
    revolve(
        &plane,
        profile.regions(),
        axis,
        AngularExtent::full(),
        feature,
    )
    .map_err(|_| unusable())
}

struct SlotCut {
    radius: f64,
    depth: f64,
    parts: [HolePart; 4],
    step: usize,
}

fn slot_tool(
    context: &Context<'_>,
    frame: &Plane,
    centre: Point3,
    up: Vector3,
    slot: SlotValues,
    cut: SlotCut,
    base: u64,
) -> Result<Solid, Failure> {
    let unusable = || context.error(HoleCause::SlotUnshapable);
    let (sin, cos) = slot.angle.sin_cos();

    let along = frame.x_axis() * cos + frame.y_axis() * sin;
    let plane = Plane::from_frame(centre, up, along).ok_or_else(unusable)?;
    let SlotCut {
        radius,
        depth,
        parts,
        step,
    } = cut;
    let half = slot.length / 2.0;

    let [side, end, other_side, other_end] = parts.map(|part| step_entity(base, step, part));
    let first = Point2::new(-half, -radius);
    let second = Point2::new(half, -radius);
    let third = Point2::new(half, radius);
    let fourth = Point2::new(-half, radius);

    let curves = [
        ProfileCurve::line(side, first, second),
        ProfileCurve::arc(end, Point2::new(half, 0.0), second, third),
        ProfileCurve::line(other_side, third, fourth),
        ProfileCurve::arc(other_end, Point2::new(-half, 0.0), fourth, first),
    ];
    let profile = Profile::new(&curves).map_err(|_| unusable())?;
    let extent = LinearExtent::new(MARGIN, -depth).map_err(|_| unusable())?;
    extrude(
        &plane,
        profile.regions(),
        extent,
        context.feature.id().raw(),
    )
    .map_err(|_| unusable())
}

fn drills(
    context: &Context<'_>,
    values: &Values,
    frame: &Plane,
    centre: Point3,
    up: Vector3,
    depth: f64,
    base: u64,
) -> Result<Vec<Solid>, Failure> {
    let Some(slot) = values.slot else {
        let outline = outline(values, depth, base);
        let feature = context.feature.id().raw();

        return Ok(vec![tool(context, frame, centre, up, &outline, feature)?]);
    };
    let narrow = slot_tool(
        context,
        frame,
        centre,
        up,
        slot,
        SlotCut {
            radius: values.diameter / 2.0,
            depth,
            parts: [
                HolePart::SlotSide,
                HolePart::SlotEnd,
                HolePart::SlotOtherSide,
                HolePart::SlotOtherEnd,
            ],
            step: 0,
        },
        base,
    )?;
    let mut tools = vec![narrow];

    if let StyleValues::Stepped(steps) = &values.style {
        for (index, step) in steps.iter().enumerate() {
            tools.push(slot_tool(
                context,
                frame,
                centre,
                up,
                slot,
                SlotCut {
                    radius: step.diameter / 2.0,
                    depth: step.floor,
                    parts: [
                        HolePart::CounterboreSide,
                        HolePart::CounterboreEnd,
                        HolePart::CounterboreOtherSide,
                        HolePart::CounterboreOtherEnd,
                    ],
                    step: index,
                },
                base,
            )?);
        }
    }
    Ok(tools)
}

enum Reach {
    Blind,
    ThroughAll,
    UpToNext {
        offset: f64,
    },
    UpToFace {
        plane: Plane,
        name: String,
        offset: f64,
    },
}

struct Stop {
    plane: Plane,
    footprint: Vec<Region>,
    offset: f64,
}

enum Next {
    Plane(f64, Plane),
    Stops(Stop),
}

struct Drilled<'a> {
    frame: &'a Plane,
    centre: Point3,
    down: Vector3,
    at: &'a str,
}

impl Context<'_> {
    fn reach(&self, depth: &HoleDepth) -> Result<Reach, Failure> {
        Ok(match depth {
            HoleDepth::Blind(_) => Reach::Blind,
            HoleDepth::ThroughAll => Reach::ThroughAll,
            HoleDepth::UpToNext { offset } => Reach::UpToNext {
                offset: self.end_offset(offset.as_deref())?,
            },
            HoleDepth::UpToFace { target, offset } => Reach::UpToFace {
                plane: self.end_plane(target)?,
                name: describe_plane(self.inputs.document, target),
                offset: self.end_offset(offset.as_deref())?,
            },
        })
    }

    fn end_offset(&self, offset: Option<&Expression>) -> Result<f64, Failure> {
        let Some(offset) = offset else {
            return Ok(0.0);
        };
        let value = self.value(offset, Dimension::LENGTH, END_OFFSET)?;

        if value.abs() > MAX_SIZE {
            return Err(self.error(HoleCause::EndOffsetTooBig));
        }
        Ok(value)
    }

    fn end_plane(&self, target: &PlaneReference) -> Result<Plane, Failure> {
        let PlaneReference::Face(attachment) = target else {
            return Resolver {
                feature: self.feature,
                inputs: self.inputs,
            }
            .plane(target);
        };
        let body = self.name(attachment.body);
        let solid = self
            .inputs
            .body(attachment.body)
            .ok_or_else(|| self.inputs.missing_body(attachment.body))?;
        attachment.resolve(solid).map_err(|error| {
            self.error(HoleCause::EndFace {
                error,
                body: body.clone(),
            })
        })
    }

    fn depth_to(
        &self,
        plane: &Plane,
        name: &str,
        offset: f64,
        drilled: &Drilled<'_>,
    ) -> Result<f64, Failure> {
        let at = drilled.at;
        let facing = plane.normal().dot(drilled.down);

        if tolerance::perpendicular(plane.normal(), drilled.down) {
            return Err(self.error(HoleCause::EndAlong {
                end: name.to_owned(),
                at: at.to_owned(),
            }));
        }

        let reached = -plane.signed_distance(drilled.centre) / facing;

        if reached <= LINEAR_RESOLUTION {
            return Err(self.error(HoleCause::EndBehind {
                end: name.to_owned(),
                at: at.to_owned(),
            }));
        }

        let depth = reached + offset / facing.abs();

        if depth <= LINEAR_RESOLUTION {
            return Err(self.error(HoleCause::EndOffsetTooShort {
                offset,
                end: name.to_owned(),
                at: at.to_owned(),
            }));
        }

        if depth > MAX_SIZE {
            return Err(self.error(HoleCause::EndTooFar {
                end: name.to_owned(),
                at: at.to_owned(),
            }));
        }
        Ok(depth)
    }

    fn up_to_next(
        &self,
        body: &Solid,
        body_name: &str,
        values: &Values,
        offset: f64,
        drilled: &Drilled<'_>,
    ) -> Result<Next, Failure> {
        let at = drilled.at;
        let unusable = || self.error(HoleCause::NextNotFound { at: at.to_owned() });
        let (along, footprint) = footprint(values, drilled.frame).ok_or_else(unusable)?;

        let plane = Plane::from_frame(drilled.centre, drilled.down, along).ok_or_else(unusable)?;
        let describe = |face| {
            describe_origin(
                self.inputs.document,
                body.face(face).and_then(|face| face.origin()),
            )
        };
        let found = match next_face(body, &plane, &footprint, false) {
            Ok(found) => found,

            Err(ReachError::Curved(_) | ReachError::SeveralFaces(_)) => {
                return Ok(Next::Stops(Stop {
                    plane,
                    footprint,
                    offset,
                }));
            }

            Err(error) => {
                return Err(match error {
                    ReachError::Cancelled(_) => Failure::Cancelled,
                    ReachError::NoRegions
                    | ReachError::Undecided
                    | ReachError::AlongSketch
                    | ReachError::Curved(_)
                    | ReachError::SeveralFaces(_) => unusable(),
                    ReachError::Nothing => self.error(HoleCause::NextNothing {
                        at: at.to_owned(),
                        body: body_name.to_owned(),
                    }),
                    ReachError::Partly => self.error(HoleCause::NextPartly {
                        at: at.to_owned(),
                        body: body_name.to_owned(),
                    }),
                });
            }
        };

        if found.entering {
            return Err(self.error(HoleCause::NextEntering {
                at: at.to_owned(),
                body: body_name.to_owned(),
            }));
        }

        let depth = self.depth_to(&found.plane, &describe(found.face), offset, drilled)?;
        Ok(Next::Plane(depth, found.plane))
    }

    fn stopped(
        &self,
        drill: &Solid,
        body: &Solid,
        body_name: &str,
        stop: &Stop,
        far: f64,
        at: &str,
    ) -> Result<Solid, Failure> {
        let stopped = stop_at_body(drill, body, &stop.plane, &stop.footprint, false, far);
        let unbuilt = || {
            self.error(HoleCause::NextUnbuilt {
                at: at.to_owned(),
                body: body_name.to_owned(),
            })
        };

        let stopped = stopped.map_err(|error| match error {
            StopError::Cancelled(_) => Failure::Cancelled,
            StopError::NoRegions => self.error(HoleCause::NextNotFound { at: at.to_owned() }),
            StopError::Straddles => self.error(HoleCause::NextStraddles {
                at: at.to_owned(),
                body: body_name.to_owned(),
            }),
            StopError::Enclosed => self.error(HoleCause::NextEnclosed {
                at: at.to_owned(),
                body: body_name.to_owned(),
            }),
            StopError::PassesBeside => self.error(HoleCause::NextPartly {
                at: at.to_owned(),
                body: body_name.to_owned(),
            }),

            StopError::Nothing | StopError::Tessellation(_) => {
                log::warn!(
                    "{} could not stop at the next faces: {error}",
                    self.feature.name
                );
                unbuilt()
            }

            StopError::Boolean(error) => {
                let trouble = boolean_trouble(
                    self.inputs.document,
                    [drill, body],
                    &error,
                    Adjust::MoveThePointOrChangeTheSizes,
                );
                let place = trouble.place;
                self.error(HoleCause::NotCut {
                    at: at.to_owned(),
                    body: body_name.to_owned(),
                    trouble,
                })
                .placed(place)
            }
        })?;

        if stopped.entering {
            return Err(self.error(HoleCause::NextEntering {
                at: at.to_owned(),
                body: body_name.to_owned(),
            }));
        }

        if stop.offset == 0.0 {
            return Ok(stopped.solid);
        }

        let travel = stop.plane.normal() * stop.offset.abs();
        let by = RigidTransform::translation(travel).ok_or_else(unbuilt)?;
        move_end(
            &stopped.solid,
            (&stop.plane, &stop.footprint),
            stop.plane.normal(),
            &by,
            stop.offset > 0.0,
            self.feature.id().raw(),
        )
        .map_err(|error| match error {
            EndMoveError::Cancelled(_) => Failure::Cancelled,
            EndMoveError::Detached | EndMoveError::Placement(_) | EndMoveError::Boolean(_) => self
                .error(HoleCause::NextOffset {
                    at: at.to_owned(),
                    body: body_name.to_owned(),
                    offset: stop.offset,
                }),
        })
    }

    fn head_fits(
        &self,
        definition: &Hole,
        values: &Values,
        depth: f64,
        at: &str,
    ) -> Result<(), Failure> {
        let (head, what) = match &values.style {
            StyleValues::Plain => return Ok(()),
            StyleValues::Stepped(steps) => (
                steps.last().map_or(0.0, |deepest| deepest.floor),
                match definition.style {
                    HoleStyle::Stepped(_) => Head::Steps,
                    HoleStyle::Plain
                    | HoleStyle::Counterbore { .. }
                    | HoleStyle::Countersink { .. } => Head::Counterbore,
                },
            ),
            StyleValues::Countersink {
                diameter,
                half_angle,
            } => (
                (diameter - values.diameter) / 2.0 / half_angle.tan(),
                Head::Countersink,
            ),
        };

        if head < depth {
            return Ok(());
        }
        Err(self.error(HoleCause::HeadAsDeep {
            head: what,
            at: at.to_owned(),
        }))
    }
}

fn footprint(values: &Values, frame: &Plane) -> Option<(Vector3, Vec<Region>)> {
    let radius = values.diameter / 2.0;
    let along = match values.slot {
        None => frame.x_axis(),

        Some(slot) => {
            let (sin, cos) = slot.angle.sin_cos();
            frame.x_axis() * cos + frame.y_axis() * sin
        }
    };
    let curves = match values.slot {
        None => vec![ProfileCurve::circle(0, Point2::ZERO, radius)],

        Some(slot) => {
            let half = slot.length / 2.0;
            let first = Point2::new(-half, -radius);
            let second = Point2::new(half, -radius);
            let third = Point2::new(half, radius);
            let fourth = Point2::new(-half, radius);
            vec![
                ProfileCurve::line(0, first, second),
                ProfileCurve::arc(1, Point2::new(half, 0.0), second, third),
                ProfileCurve::line(2, third, fourth),
                ProfileCurve::arc(3, Point2::new(-half, 0.0), fourth, first),
            ]
        }
    };
    let regions = Profile::new(&curves).ok()?.regions().to_vec();
    Some((along, regions))
}

fn reach(body: &Solid, centre: Point3, down: Vector3) -> Option<f64> {
    let bounds = body.bounding_box()?;
    let farthest = bounds
        .corners()
        .iter()
        .map(|corner| (*corner - centre).dot(down))
        .fold(f64::NEG_INFINITY, larger);
    (farthest > LINEAR_RESOLUTION)
        .then(|| farthest + bounds.diagonal() * THROUGH_ALL_REACH + MARGIN)
        .map(|depth| depth.min(MAX_SIZE))
}

fn leaves_a_face_of(cut: &Solid, drill: &Solid) -> bool {
    cut.faces().any(|(_, face)| {
        drill
            .faces()
            .any(|(_, drilled)| drilled.name() == face.name())
    })
}

struct Drilling<'a> {
    definition: &'a Hole,
    sketch: &'a Sketch,
    values: &'a Values,
    centres: &'a [(EntityId, Point2)],
    frame: Plane,
    reversed: bool,
    original: &'a Solid,
    landing: Option<&'a Landing<'a>>,
}

struct Bored {
    body: Solid,
    tools: Vec<Solid>,
    reached: Vec<ReachedEnd>,
}

impl Context<'_> {
    fn bore(&self, bore: &Drilling<'_>, cancel: &CancelToken) -> Result<Bored, Failure> {
        let Drilling {
            definition,
            sketch,
            values,
            centres,
            frame,
            reversed,
            original,
            landing,
        } = *bore;
        let context = self;
        let feature = self.feature;
        let inputs = self.inputs;

        let body_name = context.name(definition.body);
        let mut tools = Vec::new();
        let mut reached = Vec::new();
        let mut body = original.clone();
        let reach_kind = context.reach(&definition.depth)?;
        let up = frame.normal() * if reversed { -1.0 } else { 1.0 };
        let circles = match definition.sizing {
            HoleSizing::Circles | HoleSizing::CirclesAndHeads => circle_sizes(sketch),
            HoleSizing::Typed => BTreeMap::new(),
        };

        for &(point, position) in centres {
            let own = match circles.get(&point) {
                Some(size) => Some(context.values(
                    definition,
                    Some(&Sized {
                        diameter: size.diameter,
                        circle: sketch.entity_label(size.circle),
                        heads: definition.sizing == HoleSizing::CirclesAndHeads,
                    }),
                )?),
                None => None,
            };
            let values = own.as_ref().unwrap_or(values);

            if cancel.is_cancelled() {
                return Err(Failure::Cancelled);
            }

            let centre = frame.to_world(position);
            let at = sketch.entity_label(point);

            let drilled = Drilled {
                frame: &frame,
                centre,
                down: -up,
                at: &at,
            };
            let mut stop = None;

            let depth = match (&reach_kind, values.depth) {
                (Reach::Blind, Some(depth)) => depth,

                (Reach::Blind | Reach::ThroughAll, _) => {
                    reach(&body, centre, -up).ok_or_else(|| {
                        context.error(HoleCause::NothingBeyond {
                            body: body_name.clone(),
                            at: at.clone(),
                        })
                    })?
                }

                (Reach::UpToNext { offset }, _) => {
                    match context.up_to_next(original, &body_name, values, *offset, &drilled)? {
                        Next::Plane(depth, plane) => {
                            context.head_fits(definition, values, depth, &at)?;
                            reached.push(ReachedEnd {
                                side: ReachedSide::Only,
                                plane,
                            });
                            depth
                        }

                        Next::Stops(found) => {
                            stop = Some(found);
                            reach(original, centre, -up).ok_or_else(|| {
                                context.error(HoleCause::NothingBeyond {
                                    body: body_name.clone(),
                                    at: at.clone(),
                                })
                            })?
                        }
                    }
                }

                (
                    Reach::UpToFace {
                        plane,
                        name,
                        offset,
                    },
                    _,
                ) => {
                    let depth = context.depth_to(plane, name, *offset, &drilled)?;

                    context.head_fits(definition, values, depth, &at)?;
                    depth
                }
            };
            let base = point.raw().wrapping_mul(PARTS);

            for drill in drills(context, values, &frame, centre, up, depth, base)? {
                let drill = match &stop {
                    Some(stop) => {
                        context.stopped(&drill, original, &body_name, stop, depth, &at)?
                    }

                    None => drill,
                };
                let drill = match landing {
                    Some(landing) => landing.named(&drill)?,
                    None => drill,
                };
                let cut =
                    boolean(&body, &drill, BooleanOperation::Difference).map_err(|error| {
                        use caditor_kernel::BooleanError;
                        match error {
                            BooleanError::Cancelled(_) => Failure::Cancelled,
                            BooleanError::Empty => context.error(HoleCause::RemovesAll {
                                at: sketch.entity_label(point),
                                body: body_name.clone(),
                            }),

                            other => {
                                log::warn!("{} could not drill: {other}", feature.name);

                                let trouble = boolean_trouble(
                                    inputs.document,
                                    [&body, &drill],
                                    &other,
                                    Adjust::MoveThePointOrChangeTheSizes,
                                );
                                let place = trouble.place;
                                context
                                    .error(HoleCause::NotCut {
                                        at: sketch.entity_label(point),
                                        body: body_name.clone(),
                                        trouble,
                                    })
                                    .placed(place)
                            }
                        }
                    })?;

                if !leaves_a_face_of(&cut, &drill) {
                    return Err(context.error(HoleCause::Unreached {
                        at: sketch.entity_label(point),
                        body: body_name.clone(),
                    }));
                }

                body = cut;
                tools.push(drill);
            }
        }
        Ok(Bored {
            body,
            tools,
            reached,
        })
    }
}

pub(crate) fn evaluate(
    feature: &Feature,
    definition: &Hole,
    inputs: &Inputs<'_>,
    cancel: &CancelToken,
) -> Result<FeatureResult, Failure> {
    let context = Context { feature, inputs };
    let values = context.values(definition, None)?;
    let thread_depth = context.tapped_thread(definition)?;
    let sketch_name = context.name(definition.sketch);
    let Some(FeatureResult::Sketch(sketch)) =
        inputs.features.get(&definition.sketch).map(AsRef::as_ref)
    else {
        return Err(Failure::from(
            FeatureError::new(Upstream::NoShape { name: sketch_name })
                .fixing(FixTarget::Feature(definition.sketch)),
        ));
    };
    let centres = centres(&sketch.geometry);

    if centres.is_empty() {
        return Err(context.error_at(
            HoleCause::NoCentres {
                sketch: sketch_name,
            },
            definition.sketch,
        ));
    }

    if centres.len() > MAX_HOLES {
        return Err(context.error_at(
            HoleCause::TooManyCentres {
                sketch: sketch_name,
                count: centres.len(),
            },
            definition.sketch,
        ));
    }

    let original = inputs
        .body(definition.body)
        .ok_or_else(|| inputs.missing_body(definition.body))?;
    let Bored {
        mut body,
        mut tools,
        reached,
    } = context.bore(
        &Drilling {
            definition,
            sketch: &sketch.geometry,
            values: &values,
            centres: &centres,
            frame: sketch.geometry.plane(),
            reversed: definition.reversed,
            original,
            landing: None,
        },
        cancel,
    )?;

    if definition.is_modelled_thread()
        && let Some(designation) = hole_thread(definition)
    {
        let (tapped, threads) = context.tap(&body, designation, thread_depth)?;

        body = tapped;
        tools.extend(threads);
    }
    Ok(FeatureResult::Solid(
        SolidResult::new(definition.body, body)
            .reaching(reached)
            .cutting(tools)
            .landing_on(feature, inputs),
    ))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Head {
    Steps,
    Counterbore,
    Countersink,
}

impl Head {
    fn words(self) -> &'static str {
        match self {
            Self::Steps => "steps reach",
            Self::Counterbore => "counterbore reaches",
            Self::Countersink => "countersink reaches",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum HoleCause {
    NotPositive {
        what: String,
    },
    EndOffsetTooBig,
    ClassNotOffered {
        class: ThreadClass,
        family: ThreadFamily,
    },
    StepCount {
        count: usize,
    },
    StepNotNarrower {
        number: usize,
    },
    StepNotWider {
        number: usize,
        hole: String,
    },
    StepsAsDeep,
    CounterboreNotWider {
        hole: String,
    },
    CounterboreAsDeep,
    CountersinkNotWider {
        hole: String,
    },
    CountersinkAngle,
    CountersinkAsDeep,
    DrillPointAngle,
    SlotCountersunk,
    SlotDrillPoint,
    Unshapable,
    SlotUnshapable,
    EndFace {
        error: AttachmentError,
        body: String,
    },
    EndAlong {
        end: String,
        at: String,
    },
    EndBehind {
        end: String,
        at: String,
    },
    EndOffsetTooShort {
        offset: f64,
        end: String,
        at: String,
    },
    EndTooFar {
        end: String,
        at: String,
    },
    NextNotFound {
        at: String,
    },
    NextNothing {
        at: String,
        body: String,
    },
    NextPartly {
        at: String,
        body: String,
    },
    NextOffset {
        at: String,
        body: String,
        offset: f64,
    },
    NextStraddles {
        at: String,
        body: String,
    },
    NextEnclosed {
        at: String,
        body: String,
    },
    NextUnbuilt {
        at: String,
        body: String,
    },
    NextEntering {
        at: String,
        body: String,
    },
    HeadAsDeep {
        head: Head,
        at: String,
    },
    NoCentres {
        sketch: String,
    },
    TooManyCentres {
        sketch: String,
        count: usize,
    },
    NothingBeyond {
        body: String,
        at: String,
    },
    RemovesAll {
        at: String,
        body: String,
    },
    NotCut {
        at: String,
        body: String,
        trouble: Trouble,
    },
    Unreached {
        at: String,
        body: String,
    },
}

impl HoleCause {
    pub(crate) fn reason(&self) -> String {
        let most = MAX_SIZE / 1_000.0;
        match self {
            Self::NotPositive { what } => format!("The {what} must be more than zero."),
            Self::EndOffsetTooBig => format!("The {END_OFFSET} cannot be more than {most} m."),
            Self::ClassNotOffered { class, family } => format!(
                "The class {} is not one {} offers for a tapped hole.",
                class.id(),
                family.label()
            ),
            Self::StepCount { count } => format!(
                "A stepped hole has {count} steps, but it needs from 1 to {MAX_HOLE_STEPS}."
            ),
            Self::StepNotNarrower { number } => format!(
                "Step {number} is not narrower than step {} above it.",
                number - 1
            ),

            Self::StepNotWider { number, hole } => {
                format!("Step {number} is not wider than {hole}.")
            }

            Self::StepsAsDeep => "The steps together are as deep as the whole hole.".to_owned(),

            Self::CounterboreNotWider { hole } => {
                format!("The counterbore is not wider than {hole}.")
            }

            Self::CounterboreAsDeep => "The counterbore is as deep as the whole hole.".to_owned(),

            Self::CountersinkNotWider { hole } => {
                format!("The countersink is not wider than {hole}.")
            }

            Self::CountersinkAngle => {
                format!("The countersink angle must be above 0° and at most {MAX_CONE_ANGLE}°.")
            }

            Self::CountersinkAsDeep => "The countersink is as deep as the whole hole.".to_owned(),

            Self::DrillPointAngle => {
                format!("The drill point angle must be above 0° and at most {MAX_CONE_ANGLE}°.")
            }

            Self::SlotCountersunk => {
                "A slot can be plain, counterbored or stepped, but not countersunk.".to_owned()
            }

            Self::SlotDrillPoint => "A slot ends flat, so it cannot have a drill point.".to_owned(),
            Self::Unshapable => "The hole cannot be shaped at this point.".to_owned(),
            Self::SlotUnshapable => "The slot cannot be shaped at this point.".to_owned(),
            Self::EndFace { error, body } => match error {
                AttachmentError::Missing => format!(
                    "The face this hole is drilled up to is no longer part of the body of {body}."
                ),
                AttachmentError::Ambiguous => format!(
                    "The face of {body} this hole is drilled up to was split into parts that no \
                     longer lie in one plane."
                ),

                AttachmentError::NotFlat => {
                    format!("The face of {body} this hole is drilled up to is no longer flat.")
                }
            },
            Self::EndAlong { end, at } => format!(
                "{} runs along the hole at {at}, so the hole never reaches it.",
                capitalized(end)
            ),

            Self::EndBehind { end, at } => {
                format!(
                    "{} does not lie ahead of the hole at {at}.",
                    capitalized(end)
                )
            }

            Self::EndOffsetTooShort { offset, end, at } => format!(
                "Stopping {} short of {end} would end the hole at {at} before it starts.",
                Quantity::length(-offset)
            ),

            Self::EndTooFar { end, at } => {
                format!("The hole at {at} would reach farther than {most} m before it meets {end}.")
            }

            Self::NextNotFound { at } => {
                format!("The next face the hole at {at} meets could not be found.")
            }

            Self::NextNothing { at, body } => {
                format!("The hole at {at} meets nothing of the body of {body}.")
            }

            Self::NextPartly { at, body } => format!(
                "Part of the hole at {at} passes beside the body of {body}, so there is no one \
                 next face to stop at."
            ),
            Self::NextOffset { at, body, offset } if *offset > 0.0 => format!(
                "Ending the hole at {at} {} past the faces of {body} reaches farther than the \
                 hole is long in places.",
                Quantity::length(*offset)
            ),
            Self::NextOffset { at, body, offset } => format!(
                "Stopping the hole at {at} {} short of the faces of {body} would end it before it \
                 starts in places.",
                Quantity::length(-offset)
            ),
            Self::NextStraddles { at, body } => format!(
                "The hole at {at} starts partly inside the body of {body} and partly outside it, \
                 so there is no one next face to stop at."
            ),
            Self::NextEnclosed { at, body } => format!(
                "A void of {body} lies wholly inside the hole at {at}, so there is no one next \
                 face to stop at."
            ),
            Self::NextUnbuilt { at, body } => format!(
                "The hole at {at} could not be stopped at the faces it meets first in {body}."
            ),
            Self::NextEntering { at, body } => format!(
                "The hole at {at} first meets the body of {body} where it enters it, so drilling \
                 up to that face removes nothing."
            ),

            Self::HeadAsDeep { head, at } => {
                format!("At {at}, the {} as deep as the whole hole.", head.words())
            }

            Self::NoCentres { sketch } => {
                format!("{sketch} has no points or circles to drill at.")
            }

            Self::TooManyCentres { sketch, count } => format!(
                "{sketch} has {count} points and circles, more than the {MAX_HOLES} holes a \
                 feature can drill."
            ),
            Self::NothingBeyond { body, at } => format!(
                "No part of the body of {body} lies beyond {at} in the drilling direction, so \
                 there is nothing to go through."
            ),

            Self::RemovesAll { at, body } => {
                format!("The hole at {at} would remove all of {body}.")
            }

            Self::NotCut { at, body, trouble } => {
                trouble.reason(format!("The hole at {at} could not be cut into {body}."))
            }

            Self::Unreached { at, body } => format!("The hole at {at} does not reach {body}."),
        }
    }

    pub(crate) fn remedy(&self) -> String {
        let most = MAX_SIZE / 1_000.0;
        match self {
            Self::NotPositive { what } => format!("Enter a {what} above zero."),
            Self::EndOffsetTooBig => format!("Enter an {END_OFFSET} of at most {most} m."),
            Self::ClassNotOffered { family, .. } => format!(
                "Choose a class for an internal thread, such as {}.",
                family.default_class(ThreadSide::Internal).id()
            ),
            Self::StepCount { .. } => "Add or remove steps.".to_owned(),

            Self::StepNotNarrower { .. } => {
                "Enter step diameters that get smaller going into the hole.".to_owned()
            }

            Self::StepNotWider { number, .. } => {
                format!("Enter a step {number} diameter above the hole diameter.")
            }

            Self::StepsAsDeep => "Make the hole deeper or the steps shallower.".to_owned(),

            Self::CounterboreNotWider { .. } => {
                "Enter a counterbore diameter above the hole diameter.".to_owned()
            }

            Self::CounterboreAsDeep => "Enter a counterbore depth below the hole depth.".to_owned(),

            Self::CountersinkNotWider { .. } => {
                "Enter a countersink diameter above the hole diameter.".to_owned()
            }

            Self::CountersinkAngle => "Enter a countersink angle such as 90 deg.".to_owned(),

            Self::CountersinkAsDeep => {
                "Make the hole deeper, the countersink narrower or its angle wider.".to_owned()
            }

            Self::DrillPointAngle => "Enter a drill point angle such as 118 deg.".to_owned(),

            Self::SlotCountersunk => {
                "Choose a plain, counterbored or stepped slot, or a round hole.".to_owned()
            }

            Self::SlotDrillPoint => "Turn the drill point off, or choose a round hole.".to_owned(),
            Self::Unshapable => "Move the point or change the hole's sizes.".to_owned(),
            Self::SlotUnshapable => "Move the point or change the slot's sizes.".to_owned(),

            Self::EndFace { .. } => {
                "Select a flat face or plane and use it for the end of the hole, or drill it \
                 blind or through all."
                    .to_owned()
            }

            Self::EndAlong { .. } => {
                "Choose a face or plane that faces the hole, or drill it blind.".to_owned()
            }

            Self::EndBehind { .. } => {
                "Turn the hole around, or choose a face or plane beyond the sketch.".to_owned()
            }

            Self::EndOffsetTooShort { .. } => format!(
                "Enter a smaller {END_OFFSET}, or choose a face or plane farther from the sketch."
            ),

            Self::EndTooFar { .. } => {
                "Choose a face or plane that faces the hole more squarely, or drill it blind."
                    .to_owned()
            }

            Self::NextNotFound { .. } => {
                "Use Up to face to choose where it stops, or drill it blind.".to_owned()
            }

            Self::NextNothing { .. } | Self::NothingBeyond { .. } => {
                "Turn the hole around, or move the point onto the body.".to_owned()
            }

            Self::NextPartly { .. } => {
                "Use Up to face to choose where it stops, or move the point.".to_owned()
            }

            Self::NextOffset { .. } => {
                "Enter a smaller end offset, or use Up to face or drill it blind.".to_owned()
            }

            Self::NextStraddles { .. } | Self::NextEnclosed { .. } => {
                "Move the point, or use Up to face to choose where it stops.".to_owned()
            }

            Self::NextUnbuilt { .. } => {
                "Use Up to face to choose where it stops, or drill it blind.".to_owned()
            }

            Self::NextEntering { .. } => {
                "Place the sketch on or inside the body, or use Through all or Up to face."
                    .to_owned()
            }

            Self::HeadAsDeep { .. } => {
                "Make the head of the hole shallower, or choose an end farther from the sketch."
                    .to_owned()
            }

            Self::NoCentres { .. } => {
                "Place points or circles in the sketch where the holes go, or choose another \
                 sketch."
                    .to_owned()
            }

            Self::TooManyCentres { .. } => {
                "Use fewer points, or split them between several holes.".to_owned()
            }

            Self::RemovesAll { .. } => "Make the hole smaller or move the point.".to_owned(),
            Self::NotCut { trouble, .. } => trouble.remedy(),

            Self::Unreached { .. } => {
                "Move the point onto the body, or turn the hole around.".to_owned()
            }
        }
    }
}

impl From<HoleCause> for Cause {
    fn from(cause: HoleCause) -> Self {
        Self::Hole(cause)
    }
}

pub(crate) fn land(
    feature: &Feature,
    definition: &Hole,
    inputs: &Inputs<'_>,
    landing: &Landing<'_>,
    cancel: &CancelToken,
) -> Result<Landed, Failure> {
    let context = Context { feature, inputs };
    let values = context.values(definition, None)?;
    let Some(FeatureResult::Sketch(sketch)) =
        inputs.features.get(&definition.sketch).map(AsRef::as_ref)
    else {
        return Err(Failure::from(
            FeatureError::new(Upstream::NoShape {
                name: context.name(definition.sketch),
            })
            .fixing(FixTarget::Feature(definition.sketch)),
        ));
    };
    let centres = centres(&sketch.geometry);

    let bored = context.bore(
        &Drilling {
            definition,
            sketch: &sketch.geometry,
            values: &values,
            centres: &centres,
            frame: landing.plane(&sketch.geometry.plane()),
            reversed: definition.reversed != landing.mirrored(),
            original: landing.standing,
            landing: Some(landing),
        },
        cancel,
    )?;
    Ok(Landed {
        body: bored.body,
        tools: bored.tools,
    })
}
