use std::collections::BTreeSet;

use caditor_geometry::{Aabb2, Plane, Point2, Vector2, Vector3, larger};
use caditor_kernel::{
    BooleanError, BooleanOperation, LINEAR_RESOLUTION, LinearExtent, Profile, ProfileCurve,
    ProfileError, ProfileShape, Region, Selection, Solid, SweepError, boolean, extrude,
    extrude_along,
};
use caditor_sketch::Sketch;

use crate::{
    attachment::FaceAttachment,
    datum::{PlaneReference, Resolver, capitalized, feature_name},
    describe::describe_surface,
    document::{Document, Feature, FeatureId},
    failure::{Cause, Upstream},
    recompute::{
        CancelToken, Failure, FeatureError, FeatureResult, FixTarget, Inputs, MissingInput,
    },
    solid::{SolidResult, profile_curves},
    surface_tool::{SurfaceCause, SurfaceTool, SurfaceToolError, surface_tool},
    trouble::{self, Adjust, Trouble},
};

const HALF_SPACE_SIDES: [u64; 4] = [1, 2, 3, 4];
pub(crate) const HALF_SPACE_REACH: f64 = 0.05;
pub(crate) const HALF_SPACE_MARGIN: f64 = 1.0;
const CLOSURE_ENTITIES: [u64; 7] = [
    u64::MAX - 8,
    u64::MAX - 9,
    u64::MAX - 10,
    u64::MAX - 11,
    u64::MAX - 12,
    u64::MAX - 13,
    u64::MAX - 14,
];

#[derive(Clone, Debug, PartialEq)]
pub enum SplitAlong {
    Unchosen,
    Plane(PlaneReference),
    Body(FeatureId),
    Sketch(FeatureId),
    Surface(FaceAttachment),
}

impl SplitAlong {
    pub fn plane(&self) -> Option<&PlaneReference> {
        match self {
            Self::Plane(plane) => Some(plane),
            Self::Unchosen | Self::Body(_) | Self::Sketch(_) | Self::Surface(_) => None,
        }
    }

    pub fn plane_mut(&mut self) -> Option<&mut PlaneReference> {
        match self {
            Self::Plane(plane) => Some(plane),
            Self::Unchosen | Self::Body(_) | Self::Sketch(_) | Self::Surface(_) => None,
        }
    }

    pub fn surface(&self) -> Option<&FaceAttachment> {
        match self {
            Self::Surface(face) => Some(face),
            Self::Unchosen | Self::Plane(_) | Self::Body(_) | Self::Sketch(_) => None,
        }
    }

    pub fn surface_mut(&mut self) -> Option<&mut FaceAttachment> {
        match self {
            Self::Surface(face) => Some(face),
            Self::Unchosen | Self::Plane(_) | Self::Body(_) | Self::Sketch(_) => None,
        }
    }

    pub fn heap_size(&self) -> usize {
        match self {
            Self::Plane(plane) => plane.heap_size(),
            Self::Surface(face) => face.face.heap_size(),
            Self::Unchosen | Self::Body(_) | Self::Sketch(_) => 0,
        }
    }

    pub fn datum(&self) -> Option<FeatureId> {
        self.plane().and_then(PlaneReference::datum)
    }

    pub fn body(&self) -> Option<FeatureId> {
        match self {
            Self::Plane(plane) => plane.body(),
            Self::Body(tool) => Some(*tool),
            Self::Surface(face) => Some(face.body),
            Self::Unchosen | Self::Sketch(_) => None,
        }
    }

    pub fn sketch(&self) -> Option<FeatureId> {
        match self {
            Self::Sketch(sketch) => Some(*sketch),
            Self::Unchosen | Self::Plane(_) | Self::Body(_) | Self::Surface(_) => None,
        }
    }

    pub fn origin_features(&self) -> BTreeSet<FeatureId> {
        match self {
            Self::Plane(plane) => plane.origin_features(),
            Self::Surface(face) => face.origin_features(),
            Self::Unchosen | Self::Body(_) | Self::Sketch(_) => BTreeSet::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Split {
    pub body: FeatureId,
    pub along: SplitAlong,
    pub flipped: bool,
}

impl Split {
    pub fn heap_size(&self) -> usize {
        self.along.heap_size()
    }

    pub fn features(&self) -> BTreeSet<FeatureId> {
        let mut used = BTreeSet::from([self.body]);

        used.extend(self.along.datum());
        used.extend(self.along.body());
        used.extend(self.along.sketch());
        used
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SplitTool {
    Plane,
    Body { tool: String },
    Sketch { sketch: String },
    Surface { surface: String, holder: String },
}

impl SplitTool {
    fn new(document: &Document, along: &SplitAlong) -> Option<Self> {
        Some(match along {
            SplitAlong::Unchosen => return None,
            SplitAlong::Plane(_) => Self::Plane,
            SplitAlong::Body(tool) => Self::Body {
                tool: feature_name(document, *tool),
            },
            SplitAlong::Sketch(sketch) => Self::Sketch {
                sketch: feature_name(document, *sketch),
            },
            SplitAlong::Surface(face) => Self::Surface {
                surface: describe_surface(document, face),
                holder: feature_name(document, face.body),
            },
        })
    }

    fn words(&self) -> String {
        match self {
            Self::Plane => "the plane".to_owned(),
            Self::Body { tool } => tool.clone(),
            Self::Sketch { sketch } => format!("the curve of {sketch}"),
            Self::Surface { surface, .. } => surface.clone(),
        }
    }

    fn adjust(&self) -> Adjust {
        match self {
            Self::Plane => Adjust::MoveThePlane,
            Self::Body { tool } => Adjust::Move { what: tool.clone() },
            Self::Sketch { sketch } => Adjust::MoveTheCurveOf {
                sketch: sketch.clone(),
            },
            Self::Surface { holder, .. } => Adjust::Move {
                what: holder.clone(),
            },
        }
    }
}

struct Context<'a> {
    resolver: Resolver<'a>,
    body_name: String,
    tool: SplitTool,
}

impl Context<'_> {
    fn error(&self, cause: SplitCause) -> Failure {
        Failure::from(
            FeatureError::new(cause).fixing(FixTarget::Feature(self.resolver.feature.id())),
        )
    }

    fn misses(&self) -> Failure {
        self.error(SplitCause::Misses {
            tool: self.tool.clone(),
            body: self.body_name.clone(),
        })
    }

    fn unbuildable(&self, error: &dyn std::fmt::Display) -> Failure {
        log::warn!("{} could not be built: {error}", self.resolver.feature.name);
        self.error(SplitCause::Unbuilt {
            tool: self.tool.clone(),
            body: self.body_name.clone(),
        })
    }

    fn boolean_failure(&self, solid: &Solid, tool: &Solid, error: BooleanError) -> Failure {
        match error {
            BooleanError::Cancelled(_) => Failure::Cancelled,
            BooleanError::Empty => self.misses(),

            other => {
                let document = self.resolver.inputs.document;
                let trouble =
                    trouble::boolean_trouble(document, [solid, tool], &other, self.tool.adjust());

                log::warn!("{} could not be built: {other}", self.resolver.feature.name);

                let place = trouble.place;
                self.error(SplitCause::Uncombined {
                    tool: self.tool.clone(),
                    body: self.body_name.clone(),
                    trouble,
                })
                .placed(place)
            }
        }
    }

    fn surface_failure(&self, face: &FaceAttachment, error: SurfaceToolError) -> Failure {
        if matches!(error, SurfaceToolError::Misses) {
            return self.misses();
        }
        match error.cause(self.resolver.inputs.document, face) {
            Some(cause) => self.error(SplitCause::Surface(cause)),
            None => self.unbuildable(&error),
        }
    }

    fn swept_failure(&self, sketch: FeatureId, error: SweptError) -> Failure {
        let name = feature_name(self.resolver.inputs.document, sketch);
        let cause = match error {
            SweptError::NoCurves => SplitCause::SweptEmpty { name },
            SweptError::Closed => SplitCause::SweptClosed { name },
            SweptError::NotOneChain => SplitCause::SweptBroken { name },
            SweptError::CrossesItself => SplitCause::SweptCrossing { name },
            other => return self.unbuildable(&other),
        };
        Failure::from(FeatureError::new(cause).fixing(FixTarget::Feature(sketch)))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SplitCause {
    Misses {
        tool: SplitTool,
        body: String,
    },
    Unbuilt {
        tool: SplitTool,
        body: String,
    },
    Uncombined {
        tool: SplitTool,
        body: String,
        trouble: Trouble,
    },
    Surface(SurfaceCause),
    SweptEmpty {
        name: String,
    },
    SweptClosed {
        name: String,
    },
    SweptBroken {
        name: String,
    },
    SweptCrossing {
        name: String,
    },
    OwnBody {
        body: String,
    },
}

impl SplitCause {
    pub(crate) fn reason(&self) -> String {
        match self {
            Self::Misses { tool, body } => match tool {
                SplitTool::Plane => format!(
                    "The plane does not pass through the body of {body}, so nothing lies on one \
                     of its sides."
                ),
                SplitTool::Body { tool } => format!(
                    "{tool} does not cut through the body of {body}, so the body lies wholly \
                     inside it or wholly outside it."
                ),
                SplitTool::Sketch { sketch } => format!(
                    "The curve of {sketch}, carried on straight past its ends, does not cross \
                     the body of {body}, so nothing lies on one of its sides."
                ),
                SplitTool::Surface { surface, .. } => format!(
                    "{}, carried on past its edges, does not pass through the body of {body}, so \
                     nothing lies on one of its sides.",
                    capitalized(surface)
                ),
            },
            Self::Unbuilt { tool, body } => Self::not_split(tool, body),
            Self::Uncombined {
                tool,
                body,
                trouble,
            } => trouble.reason(Self::not_split(tool, body)),
            Self::Surface(cause) => cause.reason(),
            Self::SweptEmpty { name } => format!("{name} has no curve to split along."),
            Self::SweptClosed { name } => format!(
                "The curves of {name} close on themselves, so they do not run across the body \
                 from one side to the other."
            ),

            Self::SweptBroken { name } => {
                format!("The curves of {name} do not form one chain joined end to end.")
            }

            Self::SweptCrossing { name } => format!(
                "The curve of {name}, carried on straight past its ends, crosses itself, so it \
                 does not divide the body into two sides."
            ),
            Self::OwnBody { body } => format!("The body of {body} cannot be split along itself."),
        }
    }

    pub(crate) fn remedy(&self) -> String {
        match self {
            Self::Misses { tool, body } => match tool {
                SplitTool::Plane => "Choose a plane that crosses the body.".to_owned(),

                SplitTool::Body { .. } => {
                    format!("Choose a body that passes partly through {body}.")
                }

                SplitTool::Sketch { sketch } => {
                    format!("Draw the curve of {sketch} across the body.")
                }

                SplitTool::Surface { .. } => {
                    "Choose a face whose surface crosses the body.".to_owned()
                }
            },
            Self::Unbuilt { tool, .. } => format!(
                "{} slightly, so it does not run exactly along a face or edge.",
                tool.adjust().words()
            ),
            Self::Uncombined { trouble, .. } => trouble.remedy(),
            Self::Surface(cause) => cause.remedy(),

            Self::SweptEmpty { name } => {
                format!("Draw an open line, arc or spline across the body in {name}.")
            }

            Self::SweptClosed { name } => format!(
                "Leave {name} one open chain of curves, or split along a body made from it \
                 instead."
            ),
            Self::SweptBroken { name } => format!(
                "Leave one open chain of curves in {name}, or make the others construction \
                 geometry."
            ),
            Self::SweptCrossing { name } => format!(
                "Lengthen the curve of {name} so it runs past the body, or draw it without \
                 crossing itself."
            ),
            Self::OwnBody { .. } => "Choose another body to split it along.".to_owned(),
        }
    }

    fn not_split(tool: &SplitTool, body: &str) -> String {
        format!(
            "The body of {body} could not be split along {}.",
            tool.words()
        )
    }
}

impl From<SplitCause> for Cause {
    fn from(cause: SplitCause) -> Self {
        Self::Split(cause)
    }
}

enum Tool<'a> {
    Inside(Solid),
    Outside(&'a Solid),
    Surface(SurfaceTool),
}

pub(crate) fn evaluate(
    feature: &Feature,
    definition: &Split,
    inputs: &Inputs<'_>,
    cancel: &CancelToken,
) -> Result<FeatureResult, Failure> {
    let body_name = inputs
        .document
        .body_label(definition.body)
        .unwrap_or_default();
    let Some(tool) = SplitTool::new(inputs.document, &definition.along) else {
        return Err(Failure::Waiting(MissingInput::SplitAlong {
            body: definition.body,
        }));
    };

    let context = Context {
        resolver: Resolver { feature, inputs },
        body_name,
        tool,
    };
    let plane = definition
        .along
        .plane()
        .map(|reference| context.resolver.plane(reference))
        .transpose()?;
    let Some(solid) = inputs.body(definition.body) else {
        return Err(Failure::from(
            FeatureError::new(Upstream::BodyShapeless {
                body: context.body_name.clone(),
            })
            .fixing(FixTarget::Feature(definition.body)),
        ));
    };

    if cancel.is_cancelled() {
        return Err(Failure::Cancelled);
    }

    let tool = match (&definition.along, plane) {
        (_, Some(plane)) => Tool::Inside(half_space(
            &context,
            solid,
            &plane,
            definition.flipped,
            feature,
        )?),

        (SplitAlong::Body(tool), _) if *tool == definition.body => {
            return Err(context.error(SplitCause::OwnBody {
                body: context.body_name.clone(),
            }));
        }

        (SplitAlong::Body(tool), _) => Tool::Outside(context.resolver.body(*tool)?),
        (SplitAlong::Sketch(sketch), _) => Tool::Inside(swept(
            &context,
            solid,
            *sketch,
            definition.flipped,
            feature,
        )?),

        (SplitAlong::Surface(face), _) => {
            let holder = context.resolver.body(face.body)?;
            Tool::Surface(
                surface_tool(
                    holder,
                    &face.face,
                    solid,
                    definition.flipped,
                    feature.id().raw(),
                )
                .map_err(|error| context.surface_failure(face, error))?,
            )
        }

        (SplitAlong::Plane(_) | SplitAlong::Unchosen, None) => return Err(context.misses()),
    };
    let (tool, keep_inside) = match &tool {
        Tool::Inside(tool) => (tool, true),
        Tool::Outside(tool) => (*tool, definition.flipped),
        Tool::Surface(made) => (&made.solid, made.keep_inside),
    };
    let inside = boolean(solid, tool, BooleanOperation::Intersection)
        .map_err(|error| context.boolean_failure(solid, tool, error))?;

    if cancel.is_cancelled() {
        return Err(Failure::Cancelled);
    }

    let outside = boolean(solid, tool, BooleanOperation::Difference)
        .map_err(|error| context.boolean_failure(solid, tool, error))?;
    let (kept, apart) = if keep_inside {
        (inside, outside)
    } else {
        (outside, inside)
    };
    Ok(FeatureResult::Solid(
        SolidResult::new(definition.body, kept)
            .with_others([SolidResult::new(feature.id(), apart)]),
    ))
}

fn half_space(
    context: &Context<'_>,
    solid: &Solid,
    plane: &Plane,
    flipped: bool,
    feature: &Feature,
) -> Result<Solid, Failure> {
    half_space_solid(solid, plane, flipped, feature.id().raw()).map_err(|error| match error {
        HalfSpaceError::Misses => context.misses(),
        other => context.unbuildable(&other),
    })
}

fn swept(
    context: &Context<'_>,
    solid: &Solid,
    sketch: FeatureId,
    flipped: bool,
    feature: &Feature,
) -> Result<Solid, Failure> {
    let inputs = context.resolver.inputs;
    let Some(result) = inputs
        .features
        .get(&sketch)
        .and_then(|result| result.sketch())
    else {
        let name = feature_name(inputs.document, sketch);

        return Err(Failure::from(
            FeatureError::new(Upstream::Failed { name }).fixing(FixTarget::Feature(sketch)),
        ));
    };
    swept_half_space(solid, &result.geometry, flipped, feature.id().raw())
        .map_err(|error| context.swept_failure(sketch, error))
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum HalfSpaceError {
    #[error("the body has no extent")]
    NoExtent,
    #[error("the plane does not pass through the body")]
    Misses,
    #[error("its outline could not be drawn: {0}")]
    Profile(ProfileError),
    #[error("it could not be extruded: {0}")]
    Sweep(SweepError),
}

#[derive(Debug, thiserror::Error)]
pub enum SweptError {
    #[error("the body has no extent")]
    NoExtent,
    #[error("the sketch has no curve")]
    NoCurves,
    #[error("the curves close on themselves")]
    Closed,
    #[error("the curves do not form one chain")]
    NotOneChain,
    #[error("a curve has no direction at its end")]
    Degenerate,
    #[error("the curve crosses itself")]
    CrossesItself,
    #[error("its outline could not be drawn: {0}")]
    Profile(ProfileError),
    #[error("it could not be extruded: {0}")]
    Sweep(SweepError),
}

pub(crate) struct Heights {
    pub(crate) low: f64,
    pub(crate) high: f64,
    pub(crate) margin: f64,
    pub(crate) across: Aabb2,
}

fn slant(plane: &Plane, direction: Option<Vector3>) -> Vector3 {
    direction
        .map(|direction| direction / direction.dot(plane.normal()))
        .filter(|slant| slant.is_finite())
        .unwrap_or_else(|| plane.normal())
}

pub(crate) fn heights(solid: &Solid, plane: &Plane, slant: Vector3) -> Option<Heights> {
    let bounds = solid.bounding_box()?;
    let margin = bounds.diagonal() * HALF_SPACE_REACH + HALF_SPACE_MARGIN;
    let local: Vec<(Point2, f64)> = bounds
        .corners()
        .iter()
        .map(|corner| {
            let offset = *corner - plane.origin();
            let height = offset.dot(plane.normal());

            let foot = offset - slant * height;
            (
                Point2::new(foot.dot(plane.x_axis()), foot.dot(plane.y_axis())),
                height,
            )
        })
        .collect();

    let across = Aabb2::from_points(local.iter().map(|(point, _)| *point))?.expanded(margin);
    let low = local
        .iter()
        .map(|(_, height)| *height)
        .fold(f64::INFINITY, f64::min);
    let high = local
        .iter()
        .map(|(_, height)| *height)
        .fold(f64::NEG_INFINITY, larger);
    Some(Heights {
        low,
        high,
        margin,
        across,
    })
}

pub(crate) fn half_space_solid(
    solid: &Solid,
    plane: &Plane,
    flipped: bool,
    feature: u64,
) -> Result<Solid, HalfSpaceError> {
    let Heights {
        low,
        high,
        margin,
        across,
    } = heights(solid, plane, plane.normal()).ok_or(HalfSpaceError::NoExtent)?;

    if high <= LINEAR_RESOLUTION || low >= -LINEAR_RESOLUTION {
        return Err(HalfSpaceError::Misses);
    }

    let extent = if flipped {
        LinearExtent::new(low - margin, 0.0)
    } else {
        LinearExtent::new(0.0, high + margin)
    }
    .map_err(HalfSpaceError::Sweep)?;
    rectangle_solid(plane, &across, extent, feature)
}

pub(crate) fn rectangle_solid(
    plane: &Plane,
    bounds: &Aabb2,
    extent: LinearExtent,
    feature: u64,
) -> Result<Solid, HalfSpaceError> {
    let corners = rectangle(bounds);
    let curves: Vec<ProfileCurve> = HALF_SPACE_SIDES
        .iter()
        .zip(corners.iter().zip(corners.iter().cycle().skip(1)))
        .map(|(side, (start, end))| ProfileCurve::line(*side, *start, *end))
        .collect();
    let profile = Profile::new(&curves).map_err(HalfSpaceError::Profile)?;
    extrude(plane, profile.regions(), extent, feature).map_err(HalfSpaceError::Sweep)
}

fn rectangle(bounds: &Aabb2) -> [Point2; 4] {
    let (min, max) = (bounds.min(), bounds.max());
    [
        min,
        Point2::new(max.x, min.y),
        max,
        Point2::new(min.x, max.y),
    ]
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct End {
    pub(crate) point: Point2,
    pub(crate) outward: Vector2,
    pub(crate) order: (u64, bool),
}

pub(crate) struct Chain {
    pub(crate) start: End,
    pub(crate) finish: End,
    pub(crate) bounds: Aabb2,
}

pub(crate) fn chain(curves: &[ProfileCurve]) -> Result<Chain, SweptError> {
    let mut ends = Vec::with_capacity(curves.len() * 2);
    let mut bounds: Option<Aabb2> = None;

    for curve in curves {
        if matches!(curve.shape, ProfileShape::Circle { .. }) {
            return Err(SweptError::Closed);
        }

        let (path, range) = curve.curve().map_err(SweptError::Profile)?;

        let first = path.evaluate(range.start());
        let last = path.evaluate(range.end());

        if first.point.distance(last.point) <= LINEAR_RESOLUTION {
            return Err(SweptError::Closed);
        }

        let box_of = path.bounding_box(range);

        bounds = Some(bounds.map_or(box_of, |bounds| bounds.union(box_of)));
        ends.push(End {
            point: first.point,
            outward: -first.first.try_normalize().ok_or(SweptError::Degenerate)?,
            order: (curve.entity, false),
        });
        ends.push(End {
            point: last.point,
            outward: last.first.try_normalize().ok_or(SweptError::Degenerate)?,
            order: (curve.entity, true),
        });
    }

    let bounds = bounds.ok_or(SweptError::NoCurves)?;
    let partners: Vec<Vec<usize>> = ends
        .iter()
        .enumerate()
        .map(|(index, end)| {
            ends.iter()
                .enumerate()
                .filter(|(other, near)| {
                    *other != index && near.point.distance(end.point) <= LINEAR_RESOLUTION
                })
                .map(|(other, _)| other)
                .collect()
        })
        .collect();

    if partners.iter().any(|joined| joined.len() > 1) {
        return Err(SweptError::NotOneChain);
    }

    let free: Vec<usize> = partners
        .iter()
        .enumerate()
        .filter(|(_, joined)| joined.is_empty())
        .map(|(index, _)| index)
        .collect();
    let [first, second] = free.as_slice() else {
        return Err(if free.is_empty() {
            SweptError::Closed
        } else {
            SweptError::NotOneChain
        });
    };

    if walked(&partners, *first) != Some((curves.len(), *second)) {
        return Err(SweptError::NotOneChain);
    }

    let end = |index: usize| ends.get(index).copied().ok_or(SweptError::NotOneChain);
    let (one, other) = (end(*first)?, end(*second)?);

    let (start, finish) = if one.order <= other.order {
        (one, other)
    } else {
        (other, one)
    };
    Ok(Chain {
        start,
        finish,
        bounds,
    })
}

fn walked(partners: &[Vec<usize>], from: usize) -> Option<(usize, usize)> {
    let mut at = from;
    let mut curves = 0;

    while curves < partners.len() / 2 {
        curves += 1;

        let across = at ^ 1;
        match partners.get(across)?.first() {
            Some(next) => at = *next,
            None => return Some((curves, across)),
        }
    }
    None
}

pub(crate) struct Perimeter {
    corners: [(f64, Point2); 4],
    length: f64,
}

impl Perimeter {
    pub(crate) fn new(bounds: &Aabb2) -> Self {
        let size = bounds.size();
        let [first, second, third, fourth] = rectangle(bounds);
        Self {
            corners: [
                (0.0, first),
                (size.x, second),
                (size.x + size.y, third),
                (2.0 * size.x + size.y, fourth),
            ],
            length: 2.0 * (size.x + size.y),
        }
    }

    pub(crate) fn exit(&self, bounds: &Aabb2, end: &End) -> Option<(f64, Point2)> {
        let (min, max) = (bounds.min(), bounds.max());
        let reach = |from: f64, toward: f64, low: f64, high: f64| {
            if toward > 0.0 {
                (high - from) / toward
            } else if toward < 0.0 {
                (low - from) / toward
            } else {
                f64::INFINITY
            }
        };

        let across_x = reach(end.point.x, end.outward.x, min.x, max.x);
        let across_y = reach(end.point.y, end.outward.y, min.y, max.y);

        let distance = across_x.min(across_y);

        if !distance.is_finite() || distance < 0.0 {
            return None;
        }

        let point = end.point + end.outward * distance;
        let size = bounds.size();

        let place = if across_x <= across_y {
            if end.outward.x > 0.0 {
                (size.x + (point.y - min.y), Point2::new(max.x, point.y))
            } else {
                (
                    2.0 * size.x + size.y + (max.y - point.y),
                    Point2::new(min.x, point.y),
                )
            }
        } else if end.outward.y > 0.0 {
            (
                size.x + size.y + (max.x - point.x),
                Point2::new(point.x, max.y),
            )
        } else {
            (point.x - min.x, Point2::new(point.x, min.y))
        };
        Some(place)
    }

    pub(crate) fn walk(
        &self,
        from: (f64, Point2),
        to: (f64, Point2),
        forward: bool,
    ) -> Vec<Point2> {
        let ahead = |at: f64, of: f64| {
            if forward {
                (at - of).rem_euclid(self.length)
            } else {
                (of - at).rem_euclid(self.length)
            }
        };
        let span = ahead(to.0, from.0);

        let mut passed: Vec<(f64, Point2)> = self
            .corners
            .iter()
            .map(|(at, corner)| (ahead(*at, from.0), *corner))
            .filter(|(along, _)| *along > LINEAR_RESOLUTION && *along < span - LINEAR_RESOLUTION)
            .collect();

        passed.sort_by(|one, other| one.0.total_cmp(&other.0));
        std::iter::once(from.1)
            .chain(passed.into_iter().map(|(_, corner)| corner))
            .chain(std::iter::once(to.1))
            .collect()
    }
}

pub fn is_open_chain(sketch: &Sketch) -> bool {
    chain(&profile_curves(sketch)).is_ok()
}

fn ends_of(curve: &ProfileCurve) -> Option<[Point2; 2]> {
    if matches!(curve.shape, ProfileShape::Circle { .. }) {
        return None;
    }

    let (path, range) = curve.curve().ok()?;

    let first = path.evaluate(range.start()).point;
    let last = path.evaluate(range.end()).point;
    (first.distance(last) > LINEAR_RESOLUTION).then_some([first, last])
}

pub(crate) fn component_of(parents: &mut [usize], index: usize) -> usize {
    let mut root = index;

    while let Some(parent) = parents.get(root).copied().filter(|parent| *parent != root) {
        root = parent;
    }

    let mut at = index;

    while let Some(slot) = parents.get_mut(at).filter(|parent| **parent != root) {
        at = std::mem::replace(slot, root);
    }
    root
}

pub(crate) struct MixedCurves {
    pub chain: Vec<ProfileCurve>,
    pub outlines: Vec<ProfileCurve>,
}

pub(crate) fn mixed_curves(sketch: &Sketch) -> Option<MixedCurves> {
    let curves = profile_curves(sketch);
    let links = curve_links(&curves);
    let mut slots_at = vec![0_usize; 2 * curves.len()];

    for [first, second] in links.iter().flatten() {
        for node in [first, second] {
            if let Some(count) = slots_at.get_mut(*node) {
                *count += 1;
            }
        }
    }

    let mut parents: Vec<usize> = (0..slots_at.len()).collect();

    for [first, second] in links.iter().flatten() {
        let root = component_of(&mut parents, *first);
        let other = component_of(&mut parents, *second);

        if let Some(parent) = parents.get_mut(other) {
            *parent = root;
        }
    }

    let open: BTreeSet<usize> = links
        .iter()
        .flatten()
        .flat_map(|ends| ends.iter().copied())
        .filter(|node| slots_at.get(*node) == Some(&1))
        .map(|node| component_of(&mut parents, node))
        .collect();
    let [open_root] = open.into_iter().collect::<Vec<usize>>()[..] else {
        return None;
    };
    let in_open: Vec<bool> = links
        .iter()
        .map(|ends| ends.is_some_and(|[node, _]| component_of(&mut parents, node) == open_root))
        .collect();
    let bridges = bridges(&links, &in_open);
    let mut chain = Vec::new();
    let mut outlines = Vec::new();

    for ((curve, open), bridge) in curves.into_iter().zip(in_open).zip(bridges) {
        if open && bridge {
            chain.push(curve);
        } else {
            outlines.push(curve);
        }
    }
    (!outlines.is_empty() && self::chain(&chain).is_ok()).then_some(MixedCurves { chain, outlines })
}

pub(crate) fn curve_links(curves: &[ProfileCurve]) -> Vec<Option<[usize; 2]>> {
    let mut points: Vec<(usize, Point2)> = curves
        .iter()
        .enumerate()
        .filter_map(|(index, curve)| Some((index, ends_of(curve)?)))
        .flat_map(|(index, [first, last])| [(2 * index, first), (2 * index + 1, last)])
        .collect();

    points.sort_by(|one, other| one.1.x.total_cmp(&other.1.x));

    let mut nodes: Vec<usize> = (0..2 * curves.len()).collect();

    for (at, (slot, point)) in points.iter().enumerate() {
        let partners = points
            .iter()
            .skip(at + 1)
            .take_while(|(_, near)| near.x - point.x <= LINEAR_RESOLUTION)
            .filter(|(_, near)| near.distance(*point) <= LINEAR_RESOLUTION);

        for (partner, _) in partners {
            let root = component_of(&mut nodes, *slot);
            let other = component_of(&mut nodes, *partner);

            if let Some(parent) = nodes.get_mut(other) {
                *parent = root;
            }
        }
    }

    let joined: BTreeSet<usize> = points.iter().map(|(slot, _)| *slot / 2).collect();
    (0..curves.len())
        .map(|index| {
            joined.contains(&index).then(|| {
                [
                    component_of(&mut nodes, 2 * index),
                    component_of(&mut nodes, 2 * index + 1),
                ]
            })
        })
        .collect()
}

fn bridges(links: &[Option<[usize; 2]>], considered: &[bool]) -> Vec<bool> {
    let edges: Vec<(usize, [usize; 2])> = links
        .iter()
        .zip(considered)
        .enumerate()
        .filter_map(|(index, (ends, considered))| (*considered).then_some((index, (*ends)?)))
        .collect();
    let reaches_without = |skipped: usize, from: usize, to: usize| {
        let mut seen = BTreeSet::from([from]);
        let mut pending = vec![from];

        while let Some(node) = pending.pop() {
            if node == to {
                return true;
            }

            for (index, [first, second]) in &edges {
                if *index == skipped {
                    continue;
                }

                let next = if *first == node {
                    *second
                } else if *second == node {
                    *first
                } else {
                    continue;
                };

                if seen.insert(next) {
                    pending.push(next);
                }
            }
        }
        false
    };
    let mut found = vec![false; links.len()];

    for (index, [first, second]) in &edges {
        if first != second
            && !reaches_without(*index, *first, *second)
            && let Some(flag) = found.get_mut(*index)
        {
            *flag = true;
        }
    }
    found
}

pub(crate) fn swept_half_space(
    solid: &Solid,
    sketch: &Sketch,
    flipped: bool,
    feature: u64,
) -> Result<Solid, SweptError> {
    let sweep = Sweep {
        plane: sketch.plane(),
        direction: None,
        feature,
    };
    sweep.half_space(solid, profile_curves(sketch), flipped)
}

pub(crate) struct Sweep {
    pub plane: Plane,
    pub direction: Option<Vector3>,
    pub feature: u64,
}

impl Sweep {
    fn extruded(&self, regions: &[Region], extent: LinearExtent) -> Result<Solid, SweptError> {
        match self.direction {
            Some(direction) => extrude_along(&self.plane, regions, extent, direction, self.feature),
            None => extrude(&self.plane, regions, extent, self.feature),
        }
        .map_err(SweptError::Sweep)
    }

    pub(crate) fn half_space(
        &self,
        solid: &Solid,
        mut curves: Vec<ProfileCurve>,
        flipped: bool,
    ) -> Result<Solid, SweptError> {
        let Heights {
            low,
            high,
            margin,
            across,
        } = heights(solid, &self.plane, slant(&self.plane, self.direction))
            .ok_or(SweptError::NoExtent)?;
        let path = chain(&curves)?;

        let bounds = across.union(path.bounds.expanded(margin));
        let perimeter = Perimeter::new(&bounds);

        let start = perimeter
            .exit(&bounds, &path.start)
            .ok_or(SweptError::Degenerate)?;
        let finish = perimeter
            .exit(&bounds, &path.finish)
            .ok_or(SweptError::Degenerate)?;

        let corners = perimeter.walk(finish, start, !flipped);
        let closure = [(path.start.point, start.1), (path.finish.point, finish.1)]
            .into_iter()
            .chain(corners.iter().copied().zip(corners.iter().copied().skip(1)))
            .filter(|(from, to)| from.distance(*to) > LINEAR_RESOLUTION);

        for (entity, (from, to)) in CLOSURE_ENTITIES.iter().zip(closure) {
            curves.push(ProfileCurve::line(*entity, from, to));
        }

        let profile = Profile::new(&curves).map_err(|error| match error {
            ProfileError::NoClosedProfile { .. } => SweptError::CrossesItself,
            other => SweptError::Profile(other),
        })?;

        if profile.regions().len() != 1 {
            return Err(SweptError::CrossesItself);
        }

        let extent = LinearExtent::new(low - margin, high + margin).map_err(SweptError::Sweep)?;
        self.extruded(profile.regions(), extent)
    }

    pub(crate) fn outlines(
        &self,
        solid: &Solid,
        curves: &[ProfileCurve],
    ) -> Result<Solid, SweptError> {
        let Heights {
            low, high, margin, ..
        } = heights(solid, &self.plane, slant(&self.plane, self.direction))
            .ok_or(SweptError::NoExtent)?;

        if curves.is_empty() {
            return Err(SweptError::NoCurves);
        }

        let regions = Profile::new(curves)
            .and_then(|profile| profile.select(&Selection::EvenDepth))
            .map_err(SweptError::Profile)?;
        let extent = LinearExtent::new(low - margin, high + margin).map_err(SweptError::Sweep)?;
        self.extruded(&regions, extent)
    }
}
