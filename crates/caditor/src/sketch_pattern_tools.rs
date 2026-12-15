use std::borrow::Cow;

use caditor_document::{
    CopyOrientation, CurvePattern, CurvePatternPath, CurveSpacing, Document, FeatureId,
    FeatureKind, FeatureResult, Pattern, PatternKind, PointReference, PointsPattern, Transaction,
    is_curve_path,
};
use caditor_expression::Expression;
use caditor_kernel::EdgeName;
use caditor_sketch::Sketch;
use thiserror::Error;

use crate::{
    bodies,
    commands::Reason,
    datum_tools,
    model::Model,
    move_tools::{self, BodyChoiceError},
    pattern_tools::{self, PatternSource, Shape},
    queued::Pending,
    selection::{Pickable, Selection},
    sweep_tools,
    units::LengthUnit,
    visibility::Drawn,
};

pub const DEFAULT_CURVE_COUNT: f64 = 4.0;
const DEFAULT_CURVE_SPACING: f64 = 10.0;
const NO_BODY_SELECTED: &str =
    "Select a face, edge or vertex of the body to pattern, or the body in the tree";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum NoSketchError {
    #[error(
        "Draw the curve to follow in a sketch above the pattern, as one chain of lines, arcs or \
         splines"
    )]
    NoPath,
    #[error(
        "Draw lone points with the Point tool in a sketch above the pattern to place the copies at"
    )]
    NoPoints,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum SketchPickError {
    #[error("Geometry of several sketches is selected; select the curves or points of one")]
    SeveralSketches,
    #[error("The selected sketch is made after the pattern")]
    MadeLater,
    #[error("The selected sketch has no lone points to place copies at")]
    Pointless,
    #[error("The curves of the selected sketch do not join end to end into one chain to follow")]
    NotAPath,
    #[error("Edges of several bodies are selected; select the edges of the path on one body only")]
    EdgesOfSeveralBodies,
    #[error("The selected edges belong to a body made after the pattern")]
    EdgesMadeLater,
    #[error("Some of the selected edges are no longer part of the model")]
    EdgesGone,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum ResketchError {
    #[error("It already follows that sketch")]
    Already,
    #[error("Only a curve or point pattern follows a sketch")]
    NotFromASketch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum SketchSourceError {
    #[error("Make a body first, then pattern it")]
    NoBody,
    #[error(transparent)]
    Body(#[from] BodyChoiceError),
    #[error(transparent)]
    Pick(#[from] SketchPickError),
    #[error(transparent)]
    Wanting(#[from] NoSketchError),
}

impl Reason for SketchSourceError {
    fn reason(&self) -> Cow<'static, str> {
        Cow::Owned(self.to_string())
    }

    fn pending(&self) -> Option<Pending> {
        match self {
            Self::Body(error) => error.pending(),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Error)]
pub enum PatternSketchError {
    #[error("The feature no longer exists")]
    Gone,
    #[error("Select a curve or point of a sketch made before the pattern")]
    NoSketchSelected,
    #[error("Select edges of a body for the copies to follow")]
    NoEdgesSelected,
    #[error("Only a curve pattern follows edges")]
    NotACurvePattern,
    #[error(
        "Select one corner, round edge, sphere, sketch point or datum point for the base point"
    )]
    NoPointSelected,
    #[error("Only a point pattern has a base point")]
    NotAPointPattern,
    #[error("It is already placed from that point")]
    AlreadyPlacedFromThatPoint,
    #[error(transparent)]
    Pick(#[from] SketchPickError),
    #[error(transparent)]
    Resketch(#[from] ResketchError),
    #[error(transparent)]
    Change(crate::pattern_tools::PatternToolError),
}

fn solved(model: &Model, sketch: FeatureId) -> Option<&Sketch> {
    model
        .evaluation()
        .feature(sketch)
        .and_then(|status| status.result.as_deref())
        .and_then(FeatureResult::sketch)
        .map(|result| &result.geometry)
}

pub fn qualifies(model: &Model, shape: Shape, sketch: FeatureId) -> bool {
    solved(model, sketch).is_some_and(|solved| match shape {
        Shape::Curve => is_curve_path(solved),
        Shape::Points => !solved.layout_points().is_empty(),
        Shape::Linear | Shape::Circular => false,
    })
}

fn used_after(document: &Document, sketch: FeatureId, index: usize) -> bool {
    document
        .features()
        .skip(index + 1)
        .any(|feature| feature.kind.features().contains(&sketch))
}

pub fn listed(model: &Model, shape: Shape, before: usize) -> Vec<FeatureId> {
    model
        .document()
        .features()
        .take(before)
        .filter(|feature| matches!(feature.kind, FeatureKind::Sketch(_)))
        .map(|feature| feature.id())
        .filter(|sketch| qualifies(model, shape, *sketch))
        .collect()
}

pub fn guess(model: &Model, shape: Shape, before: usize) -> Option<FeatureId> {
    let document = model.document();
    let sketches: Vec<(usize, FeatureId)> = document
        .features()
        .take(before)
        .enumerate()
        .filter(|(_, feature)| matches!(feature.kind, FeatureKind::Sketch(_)))
        .map(|(index, feature)| (index, feature.id()))
        .collect();
    sketches.into_iter().rev().find_map(|(index, sketch)| {
        (!used_after(document, sketch, index) && qualifies(model, shape, sketch)).then_some(sketch)
    })
}

fn wanting(shape: Shape) -> NoSketchError {
    match shape {
        Shape::Points => NoSketchError::NoPoints,
        Shape::Curve | Shape::Linear | Shape::Circular => NoSketchError::NoPath,
    }
}

pub fn selected_sketch(
    model: &Model,
    selection: &Selection,
    shape: Shape,
    before: usize,
) -> Result<Option<FeatureId>, SketchPickError> {
    let mut sketches: Vec<FeatureId> = selection
        .iter()
        .filter_map(|pickable| match pickable {
            Pickable::SketchEntity { feature, .. } | Pickable::SketchRegion { feature, .. } => {
                Some(feature)
            }

            _ => None,
        })
        .collect();

    sketches.sort_unstable();
    sketches.dedup();

    let [sketch] = sketches.as_slice() else {
        return if sketches.is_empty() {
            Ok(None)
        } else {
            Err(SketchPickError::SeveralSketches)
        };
    };

    if model
        .document()
        .feature_index(*sketch)
        .is_none_or(|index| index >= before)
    {
        return Err(SketchPickError::MadeLater);
    }

    if !qualifies(model, shape, *sketch) {
        return Err(match shape {
            Shape::Points => SketchPickError::Pointless,
            Shape::Curve | Shape::Linear | Shape::Circular => SketchPickError::NotAPath,
        });
    }
    Ok(Some(*sketch))
}

fn selected_edges(selection: &Selection) -> Vec<(FeatureId, EdgeName)> {
    selection
        .in_pick_order()
        .into_iter()
        .filter_map(|pickable| match pickable {
            Pickable::Edge { body, edge } => Some((body, edge)),
            _ => None,
        })
        .collect()
}

pub fn selected_edge_path(
    model: &Model,
    selection: &Selection,
    pattern: Option<FeatureId>,
) -> Result<Option<CurvePatternPath>, SketchPickError> {
    let edges = selected_edges(selection);
    let Some((body, _)) = edges.first() else {
        return Ok(None);
    };

    if edges.iter().any(|(other, _)| other != body) {
        return Err(SketchPickError::EdgesOfSeveralBodies);
    }

    let evaluation = model.evaluation();
    let state = match pattern {
        Some(pattern) => evaluation
            .body_result_seen_by(pattern, *body)
            .ok_or(SketchPickError::EdgesMadeLater)?,
        None => bodies::shown(evaluation, *body).ok_or(SketchPickError::EdgesGone)?,
    };
    let names: Vec<EdgeName> = edges.iter().map(|(_, edge)| *edge).collect();

    let captured =
        sweep_tools::captured_edges(state, &names).map_err(|_| SketchPickError::EdgesGone)?;
    Ok(Some(CurvePatternPath::Edges {
        body: *body,
        edges: captured,
    }))
}

fn holds_only_sketch_geometry(selection: &Selection) -> bool {
    selection.iter().all(|pickable| {
        matches!(
            pickable,
            Pickable::SketchEntity { .. } | Pickable::SketchRegion { .. }
        )
    })
}

pub fn source(
    model: &Model,
    drawn: Drawn<'_>,
    selection: &Selection,
    (tree, rows): (&[FeatureId], &[FeatureId]),
    shape: Shape,
) -> Result<PatternSource, SketchSourceError> {
    let document = model.document();
    let before = document.bar_index();
    let (body, repeated) = match pattern_tools::repeatable(document, rows) {
        Some(repeating) => repeating,
        None if tree.is_empty() && holds_only_sketch_geometry(selection) => (
            document
                .bodies_standing_in(model.evaluation())
                .into_iter()
                .rev()
                .find(|body| drawn.body(*body))
                .ok_or(SketchSourceError::NoBody)?,
            Vec::new(),
        ),
        None => (
            move_tools::chosen_body(model, selection, tree, NO_BODY_SELECTED)?,
            Vec::new(),
        ),
    };
    let edges = match shape {
        Shape::Curve => selected_edge_path(model, selection, None)?,
        Shape::Points | Shape::Linear | Shape::Circular => None,
    };

    let sketch = match (&edges, selected_sketch(model, selection, shape, before)?) {
        (Some(_), _) => None,
        (None, Some(sketch)) => Some(sketch),
        (None, None) => Some(guess(model, shape, before).ok_or(wanting(shape))?),
    };
    Ok(PatternSource {
        body,
        axis: None,
        repeated,
        sketch,
        edges,
    })
}

pub fn curve(path: CurvePatternPath, unit: LengthUnit) -> CurvePattern {
    CurvePattern {
        path,
        count: Expression::Number(DEFAULT_CURVE_COUNT),
        spacing: unit.default_length(DEFAULT_CURVE_SPACING),
        measured: CurveSpacing::Spread,
        orientation: CopyOrientation::Kept,
        reversed: false,
    }
}

pub fn kind(shape: Shape, sketch: FeatureId, unit: LengthUnit) -> PatternKind {
    match shape {
        Shape::Points => PatternKind::Points(PointsPattern {
            sketch,
            base: PointReference::Origin,
        }),

        Shape::Curve | Shape::Linear | Shape::Circular => {
            PatternKind::Curve(curve(CurvePatternPath::Sketch(sketch), unit))
        }
    }
}

pub fn reshaped_kind(
    model: &Model,
    pattern: &Pattern,
    shape: Shape,
    before: usize,
) -> Result<PatternKind, NoSketchError> {
    let kept = pattern
        .kind
        .sketch()
        .filter(|sketch| qualifies(model, shape, *sketch));
    let sketch = kept
        .or_else(|| guess(model, shape, before))
        .ok_or(wanting(shape))?;
    let mut kind = kind(shape, sketch, model.length_unit());

    if let (PatternKind::Curve(curve), Some(count)) = (&mut kind, count_of(&pattern.kind)) {
        curve.count = count;
    }
    Ok(kind)
}

fn count_of(kind: &PatternKind) -> Option<Expression> {
    match kind {
        PatternKind::Linear { first, .. } => Some(first.count.clone()),
        PatternKind::Circular(circular) => Some(circular.count.clone()),
        PatternKind::Curve(curve) => Some(curve.count.clone()),
        PatternKind::Points(_) => None,
    }
}

pub fn with_sketch(pattern: &Pattern, sketch: FeatureId) -> Result<Pattern, ResketchError> {
    let kind = match &pattern.kind {
        PatternKind::Curve(curve) if curve.path.sketch() == Some(sketch) => {
            return Err(ResketchError::Already);
        }

        PatternKind::Points(points) if points.sketch == sketch => {
            return Err(ResketchError::Already);
        }

        PatternKind::Curve(curve) => PatternKind::Curve(CurvePattern {
            path: CurvePatternPath::Sketch(sketch),
            ..curve.clone()
        }),
        PatternKind::Points(points) => PatternKind::Points(PointsPattern {
            sketch,
            ..points.clone()
        }),

        PatternKind::Linear { .. } | PatternKind::Circular(_) => {
            return Err(ResketchError::NotFromASketch);
        }
    };
    Ok(Pattern {
        kind,
        skipped: Default::default(),
        ..pattern.clone()
    })
}

pub fn sketch_change(
    model: &Model,
    selection: &Selection,
    feature: FeatureId,
    pattern: &Pattern,
) -> Result<Transaction, PatternSketchError> {
    let before = model
        .document()
        .feature_index(feature)
        .ok_or(PatternSketchError::Gone)?;
    let shape = Shape::of(&pattern.kind);

    let sketch = selected_sketch(model, selection, shape, before)?
        .ok_or(PatternSketchError::NoSketchSelected)?;
    let changed = with_sketch(pattern, sketch)?;
    pattern_tools::change(model, feature, changed).map_err(PatternSketchError::Change)
}

pub fn toggled_edges(current: &CurvePatternPath, picked: CurvePatternPath) -> CurvePatternPath {
    match (current, picked) {
        (
            CurvePatternPath::Edges { body, edges },
            CurvePatternPath::Edges {
                body: clicked,
                edges: added,
            },
        ) if *body == clicked => {
            let mut kept = edges.clone();

            for edge in added {
                match kept.iter().position(|held| held.name() == edge.name()) {
                    Some(index) => {
                        kept.remove(index);
                    }

                    None => kept.push(edge),
                }
            }
            CurvePatternPath::Edges {
                body: *body,
                edges: kept,
            }
        }

        (_, picked) => picked,
    }
}

pub fn edges_change(
    model: &Model,
    selection: &Selection,
    feature: FeatureId,
    pattern: &Pattern,
) -> Result<Transaction, PatternSketchError> {
    let PatternKind::Curve(curve) = &pattern.kind else {
        return Err(PatternSketchError::NotACurvePattern);
    };
    let picked = selected_edge_path(model, selection, Some(feature))?
        .ok_or(PatternSketchError::NoEdgesSelected)?;

    let changed = Pattern {
        kind: PatternKind::Curve(CurvePattern {
            path: toggled_edges(&curve.path, picked),
            ..curve.clone()
        }),
        skipped: Default::default(),
        ..pattern.clone()
    };
    pattern_tools::change(model, feature, changed).map_err(PatternSketchError::Change)
}

pub fn base_change(
    model: &Model,
    selection: &Selection,
    feature: FeatureId,
    pattern: &Pattern,
) -> Result<Transaction, PatternSketchError> {
    let index = model
        .document()
        .feature_index(feature)
        .ok_or(PatternSketchError::Gone)?;
    let mut picked = selection.iter();

    let base = match (picked.next(), picked.next()) {
        (Some(only), None) => datum_tools::point_reference(model, only, index),
        _ => None,
    }
    .ok_or(PatternSketchError::NoPointSelected)?;
    with_base(model, feature, pattern, base)
}

pub fn with_base(
    model: &Model,
    feature: FeatureId,
    pattern: &Pattern,
    base: PointReference,
) -> Result<Transaction, PatternSketchError> {
    let PatternKind::Points(points) = &pattern.kind else {
        return Err(PatternSketchError::NotAPointPattern);
    };

    if points.base == base {
        return Err(PatternSketchError::AlreadyPlacedFromThatPoint);
    }

    let kind = PatternKind::Points(PointsPattern {
        base,
        ..points.clone()
    });
    pattern_tools::change(
        model,
        feature,
        Pattern {
            kind,
            ..pattern.clone()
        },
    )
    .map_err(PatternSketchError::Change)
}
