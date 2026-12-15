use std::time::Instant;

use caditor_document::{
    BlendKind, BodyOperation, Document, Edit, EmbossForm, Evaluation, Extrude, ExtrudeExtent,
    Feature, FeatureId, FeatureKind, ParameterValues, PatternKind, PrimitiveAnchor, RevolveExtent,
    SolidFeature, Transaction,
};
use caditor_expression::Expression;

use crate::{
    body_reach::{self, REACH_BUDGET, Verdict},
    coil_tools,
    field::{self, CheckError},
    helix_tools,
    model::{Model, Notice},
    rib_tools, solid_tools,
    visibility::Drawn,
};

pub const NOTHING_TO_REVERSE: &str = "Only an extrusion, revolve, hole, primitive, pattern, \
                                      mate, split, coil, helix, rib, draft, emboss or asymmetric \
                                      chamfer has a direction to reverse";

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum ReverseError {
    #[error("{}", NOTHING_TO_REVERSE)]
    NothingToReverse,
    #[error(
        "{name} bevels both faces by the same distance; switch Distances to Two or Angle to flip it"
    )]
    EqualChamfer { name: String },
    #[error("{name} runs both ways from its sketch; set its Extent to One side to reverse it")]
    ExtrudeBothWays { name: String },
    #[error("{name} turns a full turn, so it has no direction to reverse")]
    FullTurn { name: String },
    #[error(
        "{name} turns both ways from its sketch; set its Extent to One side or Up to face to \
         reverse it"
    )]
    RevolveBothWays { name: String },
    #[error("{name} follows its path from the profile, so it has no direction to reverse")]
    SweepFollowsPath { name: String },
    #[error("{name} follows its path, so it has no direction to reverse")]
    PipeFollowsPath { name: String },
    #[error("{name} runs through its profiles in their order, so it has no direction to reverse")]
    LoftInOrder { name: String },
    #[error(
        "{name} is centred on its place, so it grows both ways; set Starts at to Corner or Base \
         centre to reverse it"
    )]
    PrimitiveCentred { name: String },
    #[error(
        "{name} places its copies at the points of a sketch, so it has no direction to reverse"
    )]
    PointsPattern { name: String },
    #[error(
        "{name} sets an angle or puts a point in place, so it has no side to flip; edit its \
         angle or what it mates onto instead"
    )]
    MateHasNoSide { name: String },
    #[error(transparent)]
    Rejected(#[from] CheckError),
}

pub fn reversed(feature: &Feature) -> Result<FeatureKind, ReverseError> {
    let name = || feature.name.clone();
    match &feature.kind {
        FeatureKind::Solid(SolidFeature::Extrude(extrude)) => {
            let mut extrude = extrude.clone();

            match &mut extrude.extent {
                ExtrudeExtent::OneSide { reversed, .. } => *reversed = !*reversed,

                ExtrudeExtent::Symmetric { .. } | ExtrudeExtent::TwoSides { .. } => {
                    return Err(ReverseError::ExtrudeBothWays { name: name() });
                }
            }
            Ok(FeatureKind::Solid(SolidFeature::Extrude(extrude)))
        }

        FeatureKind::Solid(SolidFeature::Revolve(revolve)) => {
            let mut revolve = revolve.clone();

            match &mut revolve.extent {
                RevolveExtent::OneSide { reversed, .. }
                | RevolveExtent::UpTo { reversed, .. }
                | RevolveExtent::UpToNext { reversed, .. }
                | RevolveExtent::UpToSurface { reversed, .. }
                | RevolveExtent::UpToBody { reversed, .. } => {
                    *reversed = !*reversed;
                }

                RevolveExtent::Full => {
                    return Err(ReverseError::FullTurn { name: name() });
                }

                RevolveExtent::Symmetric { .. } | RevolveExtent::TwoSides { .. } => {
                    return Err(ReverseError::RevolveBothWays { name: name() });
                }
            }
            Ok(FeatureKind::Solid(SolidFeature::Revolve(revolve)))
        }

        FeatureKind::Solid(SolidFeature::Sweep(_)) => {
            Err(ReverseError::SweepFollowsPath { name: name() })
        }

        FeatureKind::Coil(coil) => Ok(FeatureKind::Coil(coil_tools::reversed(coil))),
        FeatureKind::Helix(helix) => Ok(FeatureKind::Helix(helix_tools::reversed(helix))),
        FeatureKind::Rib(rib) => Ok(FeatureKind::Rib(rib_tools::reversed(rib))),
        FeatureKind::Pipe(_) => Err(ReverseError::PipeFollowsPath { name: name() }),
        FeatureKind::Loft(_) => Err(ReverseError::LoftInOrder { name: name() }),

        FeatureKind::Hole(hole) => {
            let mut hole = hole.clone();

            hole.reversed = !hole.reversed;
            Ok(FeatureKind::Hole(hole))
        }

        FeatureKind::Primitive(primitive) => {
            if primitive.anchor == PrimitiveAnchor::Centre {
                return Err(ReverseError::PrimitiveCentred { name: name() });
            }

            let mut primitive = primitive.clone();

            primitive.reversed = !primitive.reversed;
            Ok(FeatureKind::Primitive(primitive))
        }

        FeatureKind::Pattern(pattern) => {
            let mut pattern = pattern.clone();

            match &mut pattern.kind {
                PatternKind::Linear { first, .. } => first.reversed = !first.reversed,
                PatternKind::Circular(circular) => circular.reversed = !circular.reversed,
                PatternKind::Curve(curve) => curve.reversed = !curve.reversed,

                PatternKind::Points(_) => {
                    return Err(ReverseError::PointsPattern { name: name() });
                }
            }
            Ok(FeatureKind::Pattern(pattern))
        }

        FeatureKind::Mate(mate) if !mate.flips() => {
            Err(ReverseError::MateHasNoSide { name: name() })
        }

        FeatureKind::Mate(mate) => {
            let mut mate = mate.clone();

            mate.flipped = !mate.flipped;
            Ok(FeatureKind::Mate(mate))
        }

        FeatureKind::Split(split) => {
            let mut split = split.clone();

            split.flipped = !split.flipped;
            Ok(FeatureKind::Split(split))
        }

        FeatureKind::Draft(draft) => {
            let mut draft = draft.clone();

            draft.flipped = !draft.flipped;
            Ok(FeatureKind::Draft(draft))
        }

        FeatureKind::Emboss(emboss) => {
            let mut emboss = emboss.clone();

            emboss.form = match emboss.form {
                EmbossForm::Raised => EmbossForm::Recessed,
                EmbossForm::Recessed => EmbossForm::Raised,
            };
            Ok(FeatureKind::Emboss(emboss))
        }

        FeatureKind::Blend(blend) if blend.kind == BlendKind::Chamfer => {
            if blend.form.is_equal() {
                return Err(ReverseError::EqualChamfer { name: name() });
            }

            let mut blend = blend.clone();

            blend.flipped = !blend.flipped;
            Ok(FeatureKind::Blend(blend))
        }

        FeatureKind::Sketch(_)
        | FeatureKind::Blend(_)
        | FeatureKind::Shell(_)
        | FeatureKind::OffsetFace(_)
        | FeatureKind::DeleteFace(_)
        | FeatureKind::MoveFace(_)
        | FeatureKind::ReplaceFace(_)
        | FeatureKind::SplitFace(_)
        | FeatureKind::Combine(_)
        | FeatureKind::Move(_)
        | FeatureKind::Mirror(_)
        | FeatureKind::Scale(_)
        | FeatureKind::Datum(_)
        | FeatureKind::Import(_)
        | FeatureKind::Remove(_)
        | FeatureKind::Thread(_)
        | FeatureKind::Measurement(_)
        | FeatureKind::ReferenceImage(_) => Err(ReverseError::NothingToReverse),
    }
}

pub fn reverse_change(document: &Document, feature: &Feature) -> Result<Transaction, ReverseError> {
    let kind = reversed(feature)?;
    field::checked(
        document,
        Transaction::single(
            format!("Reverse {}", feature.name),
            Edit::SetFeatureKind {
                id: feature.id(),
                kind,
            },
        ),
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flip {
    Reversed,
    ToRemove,
    ToAdd,
}

impl Flip {
    pub fn between(before: &Extrude, after: &Extrude) -> Option<Self> {
        let direction = |extrude: &Extrude| match extrude.extent {
            ExtrudeExtent::OneSide { reversed, .. } => Some(reversed),
            ExtrudeExtent::Symmetric { .. } | ExtrudeExtent::TwoSides { .. } => None,
        };
        let (Some(was), Some(is)) = (direction(before), direction(after)) else {
            return None;
        };

        if was == is {
            return None;
        }
        Some(match (before.operation, after.operation) {
            (BodyOperation::Add(_), BodyOperation::Remove(_)) => Self::ToRemove,
            (BodyOperation::Remove(_), BodyOperation::Add(_)) => Self::ToAdd,
            _ => Self::Reversed,
        })
    }

    pub fn words(self) -> &'static str {
        match self {
            Self::Reversed => "reversed",
            Self::ToRemove => "reversed and switched to Remove",
            Self::ToAdd => "reversed and switched to Add",
        }
    }

    fn meaning(self) -> &'static str {
        match self {
            Self::Reversed => "goes the other way",
            Self::ToRemove => "cuts the other way",
            Self::ToAdd => "adds the other way",
        }
    }
}

pub fn negated(expression: Expression) -> Expression {
    match expression {
        Expression::Negate(inner) if !matches!(*inner, Expression::Negate(_)) => *inner,
        Expression::Number(value) if value < 0.0 => Expression::number(-value),
        Expression::Measure(value, unit) if value < 0.0 => Expression::measure(-value, unit),
        other => Expression::Negate(Box::new(other)),
    }
}

pub fn unsigned(parameters: &ParameterValues, distance: Expression) -> (Expression, bool) {
    let negative = parameters
        .evaluate_expression(&distance)
        .is_ok_and(|value| value.value < 0.0);
    if negative {
        (negated(distance), true)
    } else {
        (distance, false)
    }
}

pub fn flipped_extrude(extrude: &Extrude) -> Extrude {
    let mut flipped = extrude.clone();

    let ExtrudeExtent::OneSide { reversed, .. } = &mut flipped.extent else {
        return flipped;
    };

    *reversed = !*reversed;

    let operation = match extrude.operation {
        BodyOperation::Add(body) => BodyOperation::Remove(body),
        BodyOperation::Remove(body) => BodyOperation::Add(body),
        BodyOperation::NewBody | BodyOperation::Intersect(_) => return flipped,
    };
    match solid_tools::with_operation(&SolidFeature::Extrude(flipped), operation) {
        SolidFeature::Extrude(switched) => switched,
        SolidFeature::Revolve(_) | SolidFeature::Sweep(_) => extrude.clone(),
    }
}

pub fn flipped_by_body(model: &Model, feature: FeatureId, extrude: &Extrude) -> Extrude {
    match Reversal::of(extrude) {
        Some(flip) => flip.judged(flip.question(model, feature).verdict()),
        None => flipped_extrude(extrude),
    }
}

#[derive(Clone, Debug)]
pub struct Reversal {
    flipped: Extrude,
    body: FeatureId,
}

impl Reversal {
    pub fn of(extrude: &Extrude) -> Option<Self> {
        let (BodyOperation::Add(body) | BodyOperation::Remove(body)) = extrude.operation else {
            return None;
        };

        Some(Self {
            flipped: flipped_extrude(extrude),
            body,
        })
    }

    pub fn flipped(&self) -> &Extrude {
        &self.flipped
    }

    pub fn question(&self, model: &Model, feature: FeatureId) -> ReversalQuestion {
        let document = model.document().clone();
        let evaluation = document
            .feature(feature)
            .and_then(|owner| model.evaluation().standing_before(owner))
            .unwrap_or_else(|| model.evaluation().clone());

        ReversalQuestion {
            document,
            evaluation,
            parameters: model.parameters().clone(),
            sweep: self.flipped.clone(),
            body: self.body,
        }
    }

    pub fn judged(&self, verdict: Verdict) -> Extrude {
        let operation = match verdict {
            Verdict::Overlaps(_) => BodyOperation::Remove(self.body),
            Verdict::Misses => BodyOperation::Add(self.body),
            Verdict::Unknown => return self.flipped.clone(),
        };

        match solid_tools::with_operation(&SolidFeature::Extrude(self.flipped.clone()), operation) {
            SolidFeature::Extrude(judged) => judged,
            SolidFeature::Revolve(_) | SolidFeature::Sweep(_) => self.flipped.clone(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct ReversalQuestion {
    document: Document,
    evaluation: Evaluation,
    parameters: ParameterValues,
    sweep: Extrude,
    body: FeatureId,
}

impl ReversalQuestion {
    pub fn verdict(&self) -> Verdict {
        let deadline = Instant::now() + REACH_BUDGET;
        let reaches = body_reach::reaches(
            Drawn::new(&self.document, None),
            &self.evaluation,
            &self.parameters,
            &SolidFeature::Extrude(self.sweep.clone()),
            deadline,
            None,
        );

        reaches.map_or(Verdict::Unknown, |reaches| reaches.verdict(self.body))
    }
}

pub fn flipping_solid(
    model: &Model,
    feature: FeatureId,
    solid: SolidFeature,
    negative: bool,
) -> SolidFeature {
    match solid {
        SolidFeature::Extrude(extrude) if negative => {
            SolidFeature::Extrude(flipped_by_body(model, feature, &extrude))
        }

        other => other,
    }
}

pub fn flipping(
    model: &Model,
    feature: FeatureId,
    kind: FeatureKind,
    negative: bool,
) -> FeatureKind {
    match kind {
        FeatureKind::Solid(solid) => {
            FeatureKind::Solid(flipping_solid(model, feature, solid, negative))
        }

        other => other,
    }
}

pub fn announcement(document: &Document, transaction: &Transaction) -> Option<Notice> {
    transaction.edits().iter().find_map(|edit| {
        let Edit::SetFeatureKind {
            id,
            kind: FeatureKind::Solid(SolidFeature::Extrude(after)),
        } = edit
        else {
            return None;
        };
        let owner = document.feature(*id)?;
        let Some(SolidFeature::Extrude(before)) = owner.kind.solid() else {
            return None;
        };

        let flip = Flip::between(before, after)?;
        Some(Notice::info(format!(
            "{}: {}; a negative distance {}",
            owner.name,
            flip.words(),
            flip.meaning()
        )))
    })
}

#[cfg(test)]
mod tests {
    use caditor_document::{FeatureId, RegionChoice};
    use caditor_expression::Unit;

    use super::*;

    fn extrude(extent: ExtrudeExtent, operation: BodyOperation) -> Extrude {
        Extrude {
            sketch: FeatureId::from_raw(1),
            regions: RegionChoice::All,
            extent,
            operation,
            start: None,
            other_bodies: Vec::new(),
            taper: None,
            wall: None,
            direction: None,
        }
    }

    fn one_side(reversed: bool) -> ExtrudeExtent {
        ExtrudeExtent::one_side(Expression::measure(5.0, Unit::Millimetre), reversed)
    }

    fn reversed_of(extrude: &Extrude) -> Option<bool> {
        match extrude.extent {
            ExtrudeExtent::OneSide { reversed, .. } => Some(reversed),
            ExtrudeExtent::Symmetric { .. } | ExtrudeExtent::TwoSides { .. } => None,
        }
    }

    #[test]
    fn negating_drops_a_leading_minus_and_keeps_everything_else_referencing_its_parameters() {
        let depth = Expression::Parameter(caditor_expression::ParameterId::from_raw(1));
        let difference = Expression::binary(
            caditor_expression::BinaryOperator::Subtract,
            depth.clone(),
            Expression::measure(30.0, Unit::Millimetre),
        );
        let doubled_minus =
            Expression::Negate(Box::new(Expression::Negate(Box::new(depth.clone()))));

        assert_eq!(
            negated(Expression::measure(-5.0, Unit::Millimetre)),
            Expression::measure(5.0, Unit::Millimetre)
        );
        assert_eq!(negated(Expression::Negate(Box::new(depth.clone()))), depth);
        assert_eq!(
            negated(difference.clone()),
            Expression::Negate(Box::new(difference))
        );
        assert_eq!(
            negated(doubled_minus.clone()),
            Expression::Negate(Box::new(doubled_minus))
        );
        assert_eq!(negated(Expression::Number(-2.0)), Expression::Number(2.0));
    }

    #[test]
    fn a_distance_is_unsigned_only_when_it_evaluates_negative() {
        let parameters = ParameterValues::default();
        let minus = Expression::measure(-5.0, Unit::Millimetre);
        let plus = Expression::measure(5.0, Unit::Millimetre);

        assert_eq!(unsigned(&parameters, minus), (plus.clone(), true));
        assert_eq!(unsigned(&parameters, plus.clone()), (plus, false));
    }

    #[test]
    fn flipping_adds_becomes_removes_and_back_and_reverses_the_direction() {
        let body = FeatureId::from_raw(2);
        let adding = extrude(one_side(false), BodyOperation::Add(body));
        let removing = extrude(one_side(true), BodyOperation::Remove(body));

        let cut = flipped_extrude(&adding);
        let grown = flipped_extrude(&removing);

        assert_eq!(cut.operation, BodyOperation::Remove(body));
        assert_eq!(reversed_of(&cut), Some(true));
        assert_eq!(grown.operation, BodyOperation::Add(body));
        assert_eq!(reversed_of(&grown), Some(false));
        assert_eq!(Flip::between(&adding, &cut), Some(Flip::ToRemove));
        assert_eq!(Flip::between(&removing, &grown), Some(Flip::ToAdd));
    }

    #[test]
    fn flipping_a_new_body_or_an_intersection_only_reverses_it() {
        let body = FeatureId::from_raw(2);
        let new_body = extrude(one_side(false), BodyOperation::NewBody);
        let intersecting = extrude(one_side(false), BodyOperation::Intersect(body));

        let reversed_new = flipped_extrude(&new_body);
        let reversed_intersection = flipped_extrude(&intersecting);

        assert_eq!(reversed_new.operation, BodyOperation::NewBody);
        assert_eq!(reversed_of(&reversed_new), Some(true));
        assert_eq!(
            reversed_intersection.operation,
            BodyOperation::Intersect(body)
        );
        assert_eq!(reversed_of(&reversed_intersection), Some(true));
        assert_eq!(
            Flip::between(&new_body, &reversed_new),
            Some(Flip::Reversed)
        );
    }

    #[test]
    fn a_symmetric_or_two_sided_extrusion_is_never_flipped() {
        let body = FeatureId::from_raw(2);
        let five = Expression::measure(5.0, Unit::Millimetre);

        let symmetric = extrude(
            ExtrudeExtent::Symmetric {
                distance: five.clone(),
            },
            BodyOperation::Add(body),
        );
        let two_sided = extrude(
            ExtrudeExtent::two_sides(five.clone(), five),
            BodyOperation::Add(body),
        );

        assert_eq!(flipped_extrude(&symmetric), symmetric);
        assert_eq!(flipped_extrude(&two_sided), two_sided);
        assert_eq!(Flip::between(&symmetric, &two_sided), None);
    }

    #[test]
    fn an_edit_that_leaves_the_direction_alone_is_not_a_flip() {
        let body = FeatureId::from_raw(2);
        let before = extrude(one_side(false), BodyOperation::Add(body));
        let after = extrude(one_side(false), BodyOperation::Remove(body));

        assert_eq!(Flip::between(&before, &after), None);
    }

    #[test]
    fn draft_emboss_and_asymmetric_chamfer_reverse_while_equal_chamfer_refuses() {
        let mut document = Document::default();
        let five = Expression::measure(5.0, Unit::Millimetre);
        let two = Expression::measure(2.0, Unit::Millimetre);
        let mut transaction = document.transaction("Features");

        let sketch = transaction.add_feature(
            "Sketch 1",
            FeatureKind::from(caditor_sketch::Sketch::new(caditor_geometry::Plane::XY)),
        );
        let body = transaction.add_feature(
            "Box 1",
            FeatureKind::Primitive(caditor_document::Primitive {
                shape: caditor_document::PrimitiveShape::Box {
                    length: five.clone(),
                    width: five.clone(),
                    height: five.clone(),
                },
                plane: caditor_document::PlaneReference::Principal(
                    caditor_document::PrincipalPlane::Xy,
                ),
                at: [Expression::number(0.0), Expression::number(0.0)],
                anchor: PrimitiveAnchor::BaseCentre,
                reversed: false,
                operation: BodyOperation::NewBody,
            }),
        );
        let draft = transaction.add_feature(
            "Draft 1",
            FeatureKind::Draft(caditor_document::Draft {
                body,
                faces: Vec::new(),
                own: Vec::new(),
                neutral: caditor_document::PlaneReference::Principal(
                    caditor_document::PrincipalPlane::Xy,
                ),
                angle: Expression::measure(3.0, Unit::Degree),
                flipped: false,
                tangent: false,
                beyond: None,
            }),
        );

        let emboss = transaction.add_feature(
            "Emboss 1",
            FeatureKind::Emboss(caditor_document::Emboss {
                body,
                faces: Vec::new(),
                sketch: Some(sketch),
                regions: RegionChoice::All,
                form: EmbossForm::Raised,
                depth: two.clone(),
                draft: Expression::measure(0.0, Unit::Degree),
            }),
        );
        let asymmetric = transaction.add_feature(
            "Chamfer 1",
            FeatureKind::Blend(caditor_document::Blend {
                kind: BlendKind::Chamfer,
                body,
                edges: Vec::new(),
                groups: Vec::new(),
                size: two.clone(),
                form: caditor_document::ChamferForm::TwoDistances { second: five },
                flipped: false,
                sizing: caditor_document::FilletSizing::Radius,
            }),
        );
        let equal = transaction.add_feature(
            "Chamfer 2",
            FeatureKind::Blend(caditor_document::Blend {
                kind: BlendKind::Chamfer,
                body,
                edges: Vec::new(),
                groups: Vec::new(),
                size: two,
                form: caditor_document::ChamferForm::Equal,
                flipped: false,
                sizing: caditor_document::FilletSizing::Radius,
            }),
        );

        document.apply(transaction.finish()).unwrap();

        let reversed_draft = reversed(document.feature(draft).unwrap()).unwrap();
        let reversed_emboss = reversed(document.feature(emboss).unwrap()).unwrap();
        let reversed_chamfer = reversed(document.feature(asymmetric).unwrap()).unwrap();
        let equal_error = reversed(document.feature(equal).unwrap());

        assert!(matches!(
            reversed_draft,
            FeatureKind::Draft(draft) if draft.flipped
        ));
        assert!(matches!(
            reversed_emboss,
            FeatureKind::Emboss(emboss) if emboss.form == EmbossForm::Recessed
        ));
        assert!(matches!(
            reversed_chamfer,
            FeatureKind::Blend(blend) if blend.flipped
        ));
        assert_eq!(
            equal_error,
            Err(ReverseError::EqualChamfer {
                name: "Chamfer 2".to_owned(),
            })
        );
    }
}
