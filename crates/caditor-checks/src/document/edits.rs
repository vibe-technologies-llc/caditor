use std::collections::BTreeMap;

use arbitrary::{Result, Unstructured};
use caditor_document::{
    AlignedSection, AnnotationId, ArmTurn, AuxiliaryView, AxisPlace, Between, BodyAppearance,
    CentreMark, CentreTarget, Configuration, ConfigurationId, Configurations, ConfiguredValue,
    CutHalf, Datum, DatumPoint, DetailParent, DetailScale, DetailView, DimensionDirection,
    DimensionMeasure, DimensionSet, DimensionSetKind, DimensionTolerance, Drawing, DrawingCallout,
    DrawingDimension, DrawingId, DrawingNote, DrawingRevision, DrawingScale, Drawings, DrawnView,
    EdgePoint, EdgeSpot, Edit, FaceAttachment, FaceColour, FeatureId, FeatureKind, Finish,
    FitLetter, HalfSection, IsoFit, MeasuredItem, Measurement, ModelProperties, ModelProperty,
    NamedView, NoteLeader, Outline, ParameterOwner, PieceStandIns, Pieces, PlaneReference,
    PointReference, PrincipalAxis, PrincipalGeometry, PrincipalPlane, PrincipalShowing, Projection,
    ProjectionSource, Reading, Rgb, RollbackBar, SavedView, SavedViews, ScaleRatio, SectionExtent,
    SectionPlace, SectionPlane, SectionStep, SectionView, SelectionSet, SelectionSets, SetAxis,
    SetMember, Setting, SheetOrientation, SheetSize, SketchAttachment, StandardView, SymmetryAxis,
    Transaction, VIEW_LETTERS, ViewCrop,
};
use caditor_expression::{Expression, Unit};
use caditor_geometry::{Point3, Rotation3, Vector2};
use caditor_kernel::{EdgeName, FaceName, FaceReference};
use caditor_sketch::{ChainSize, ConstraintId, Entity, EntityId, Gear, Sketch, Text, TextAlign};

use super::{
    LABEL,
    kinds::{Family, feature_kind, sketch_face},
    references::Scene,
};
use crate::{
    coordinate, length, plane, point,
    sketch::{constraint, length_value},
};

const NAMES: [&str; 6] = ["width", "depth", "angle", "a", "b", "Sketch"];
const TEXTS: [&str; 9] = [
    "Front",
    "front",
    "  Top\nview  ",
    "",
    "   ",
    "Gruppe Ü ✓",
    "line one\r\nline two",
    "Set 1",
    "Configuration 2",
];
const LONG_TEXT_CHARS: u16 = 2100;
const DISTANCES: [f64; 6] = [50.0, 1.0, 1e-9, 0.0, -1.0, f64::NAN];
const MATERIALS: [&str; 4] = ["Steel", "Aluminium", "", "PLA"];
const DENSITIES: [&str; 3] = ["7.85 g/cm^3", "2700 kg/m^3", "width"];
const CHAIN_MEASURED: &str = "measured";
const CHAIN_SPARE: &str = "spare";
const CHAIN_DERIVED: &str = "derived";
const MOST_MEMBERS: u8 = 3;
const MOST_ROWS: u8 = 3;

fn single(edit: Edit) -> Option<Transaction> {
    Some(Transaction::single(LABEL, edit))
}

pub fn text(input: &mut Unstructured) -> Result<String> {
    if input.ratio(1u8, 16)? {
        let chars = input.int_in_range(1..=LONG_TEXT_CHARS)?;

        return Ok("é".repeat(usize::from(chars)));
    }
    Ok((*input.choose(&TEXTS)?).to_owned())
}

fn optional_text(input: &mut Unstructured) -> Result<Option<String>> {
    Ok(if input.arbitrary::<bool>()? {
        Some(text(input)?)
    } else {
        None
    })
}

fn folder(input: &mut Unstructured) -> Result<Vec<String>> {
    (0..input.int_in_range(0u8..=3)?)
        .map(|_| text(input))
        .collect()
}

fn chosen<T: Clone>(input: &mut Unstructured, items: &[T]) -> Result<Option<T>> {
    if items.is_empty() {
        return Ok(None);
    }
    Ok(Some(input.choose(items)?.clone()))
}

pub fn addition(input: &mut Unstructured, scene: &Scene) -> Result<Option<Transaction>> {
    let document = scene.document;
    let mut transaction = document.transaction(LABEL);

    if input.ratio(1u8, 12)? {
        return derived_chain(input, scene);
    }

    if input.ratio(1u8, 5)? {
        let name = *input.choose(&NAMES)?;
        let Some(expression) = scene.expression(input)? else {
            return Ok(None);
        };

        if input.ratio(1u8, 3)? {
            let owner = owner(input, scene)?;

            transaction.add_owned_parameter(name, expression, owner);
        } else {
            transaction.add_parameter(name, expression);
        }

        return Ok(Some(transaction.finish()));
    }

    let family = *input.choose(&Family::ALL)?;
    let Some(kind) = feature_kind(input, scene, family)? else {
        return Ok(None);
    };

    transaction.add_feature(*input.choose(&NAMES)?, kind);
    Ok(Some(transaction.finish()))
}

fn derived_chain(input: &mut Unstructured, scene: &Scene) -> Result<Option<Transaction>> {
    let mut transaction = scene.document.transaction(LABEL);
    let first = MeasuredItem::Point(scene.point(input)?);
    let second = MeasuredItem::Plane(PlaneReference::Principal(
        *input.choose(&PrincipalPlane::ALL)?,
    ));
    let (Ok(measured_start), Ok(divisor_start)) =
        (scene.document.parse("0 mm"), scene.document.parse("2 mm"))
    else {
        return Ok(None);
    };

    let measured = transaction.add_parameter(CHAIN_MEASURED, measured_start);

    transaction.add_parameter(CHAIN_SPARE, divisor_start);

    let Ok(sum) = transaction.parse(&format!("{CHAIN_MEASURED} + {CHAIN_SPARE}")) else {
        return Ok(None);
    };
    let derived = transaction.add_parameter(CHAIN_DERIVED, sum);

    transaction.add_feature(
        "Measurement",
        FeatureKind::from(Measurement {
            reading: Reading::Between {
                quantity: Between::Distance,
                first,
                second,
            },
            parameter: Some(measured),
        }),
    );
    transaction.add_feature(
        "Reader",
        FeatureKind::Datum(Datum::Point(DatumPoint {
            base: PointReference::Origin,
            offset: [
                Expression::Parameter(derived),
                Expression::Measure(0.0, Unit::Millimetre),
                Expression::Measure(0.0, Unit::Millimetre),
            ],
        })),
    );
    Ok(Some(transaction.finish()))
}

fn owner(input: &mut Unstructured, scene: &Scene) -> Result<ParameterOwner> {
    Ok(if input.arbitrary::<bool>()? {
        ParameterOwner::Feature {
            feature: scene.feature(input)?,
            value: text(input)?,
        }
    } else {
        let sketch = scene.sketch(input)?;
        ParameterOwner::Dimension {
            sketch,
            constraint: some_constraint(input, scene, sketch)?,
        }
    })
}

pub fn parameter_edit(input: &mut Unstructured, scene: &Scene) -> Result<Option<Transaction>> {
    let Some(id) = scene.parameter(input)? else {
        return Ok(None);
    };
    let count = scene.document.parameters().len();
    Ok(match input.int_in_range(0u8..=9)? {
        0 => single(Edit::RemoveParameter { id }),
        1 => single(Edit::RenameParameter {
            id,
            name: (*input.choose(&NAMES)?).to_owned(),
        }),
        2 => scene
            .expression(input)?
            .and_then(|expression| single(Edit::SetParameterExpression { id, expression })),
        3 => single(Edit::MoveParameter {
            id,
            index: input.int_in_range(0..=count)?,
        }),
        4 => single(Edit::SetParameterNote {
            id,
            note: text(input)?,
        }),
        _ => single(Edit::SetParameterOwner {
            id,
            owner: if input.arbitrary::<bool>()? {
                Some(owner(input, scene)?)
            } else {
                None
            },
        }),
    })
}

fn appearance(input: &mut Unstructured, scene: &Scene, body: FeatureId) -> Result<BodyAppearance> {
    let colour = |input: &mut Unstructured| -> Result<Rgb> {
        Ok(Rgb {
            red: input.arbitrary()?,
            green: input.arbitrary()?,
            blue: input.arbitrary()?,
        })
    };
    let opacity = |input: &mut Unstructured| -> Result<Option<u8>> {
        Ok(if input.arbitrary::<bool>()? {
            Some(input.int_in_range(0u8..=120)?)
        } else {
            None
        })
    };
    let finish = |input: &mut Unstructured| -> Result<Option<Finish>> {
        Ok(if input.arbitrary::<bool>()? {
            Some(*input.choose(&Finish::ALL)?)
        } else {
            None
        })
    };
    let mut faces = Vec::new();

    for _ in 0..input.int_in_range(0u8..=2)? {
        faces.push(FaceColour {
            face: scene.face(input, body)?,
            colour: colour(input)?,
            opacity: opacity(input)?,
            finish: finish(input)?,
        });
    }
    Ok(BodyAppearance {
        colour: if input.arbitrary::<bool>()? {
            Some(colour(input)?)
        } else {
            None
        },
        material: if input.arbitrary::<bool>()? {
            Some((*input.choose(&MATERIALS)?).to_owned())
        } else {
            None
        },
        density: if input.arbitrary::<bool>()? {
            scene.document.parse(input.choose(&DENSITIES)?).ok()
        } else {
            None
        },
        name: optional_text(input)?,
        folder: folder(input)?,
        opacity: opacity(input)?,
        finish: finish(input)?,
        faces,
    })
}

fn features(input: &mut Unstructured, scene: &Scene) -> Result<Vec<FeatureId>> {
    let mut chosen = Vec::new();

    for _ in 0..input.int_in_range(1u8..=3)? {
        chosen.push(scene.feature(input)?);
    }
    Ok(chosen)
}

pub fn tree_edit(input: &mut Unstructured, scene: &Scene) -> Result<Option<Transaction>> {
    let document = scene.document;
    let count = document.features().len();
    Ok(match input.int_in_range(0u8..=13)? {
        0 => single(Edit::RemoveFeature {
            id: scene.feature(input)?,
        }),
        1 => single(Edit::MoveFeature {
            id: scene.feature(input)?,
            index: input.int_in_range(0..=count)?,
        }),
        2 => single(Edit::RenameFeature {
            id: scene.feature(input)?,
            name: if input.arbitrary::<bool>()? {
                (*input.choose(&NAMES)?).to_owned()
            } else {
                text(input)?
            },
        }),
        3 => single(Edit::SetFeatureHidden {
            id: scene.feature(input)?,
            hidden: input.arbitrary()?,
        }),
        4 => single(Edit::SetFeatureSuppressed {
            id: scene.feature(input)?,
            suppressed: input.arbitrary()?,
        }),
        5 => single(Edit::SetRollbackBar {
            bar: if input.arbitrary::<bool>()? {
                RollbackBar::AtEnd
            } else {
                RollbackBar::Before(scene.feature(input)?)
            },
        }),
        6 => single(Edit::SetPrincipalShowing {
            geometry: *input.choose(&PrincipalGeometry::ALL)?,
            showing: *input.choose(&[
                PrincipalShowing::WhenNeeded,
                PrincipalShowing::Shown,
                PrincipalShowing::Hidden,
            ])?,
        }),
        7 => single(Edit::SetFeatureGroup {
            id: scene.feature(input)?,
            group: optional_text(input)?,
        }),

        8 => {
            let members = features(input, scene)?;
            let built = if input.arbitrary::<bool>()? {
                document.grouping(&members, &text(input)?, LABEL)
            } else {
                document.regrouping(&members, optional_text(input)?, LABEL)
            };
            built.ok()
        }

        9 => {
            let body = scene.body(input)?;
            single(Edit::SetBodyAppearance {
                id: body,
                appearance: appearance(input, scene, body)?,
            })
        }

        10 => single(Edit::SetFeaturePieces {
            id: scene.feature(input)?,
            pieces: *input.choose(&Pieces::ALL)?,
        }),

        11 => {
            let id = scene.feature(input)?;
            let mut stand_ins = PieceStandIns::default();

            for _ in 0..input.int_in_range(0u8..=2)? {
                stand_ins = stand_ins.with(
                    EntityId::from_raw(input.int_in_range(0u64..=16)?),
                    EntityId::from_raw(input.int_in_range(0u64..=16)?),
                );
            }
            single(Edit::SetPieceStandIns { id, stand_ins })
        }

        _ => {
            let Some(feature) = chosen(input, &scene.feature_ids())? else {
                return Ok(None);
            };
            let Some(existing) = document.feature(feature) else {
                return Ok(None);
            };
            feature_kind(input, scene, Family::of(&existing.kind))?
                .and_then(|kind| single(Edit::SetFeatureKind { id: feature, kind }))
        }
    })
}

fn sketch_of<'a>(scene: &Scene<'a>, feature: FeatureId) -> Option<&'a Sketch> {
    scene.document.feature(feature)?.kind.sketch()
}

fn some_constraint(
    input: &mut Unstructured,
    scene: &Scene,
    feature: FeatureId,
) -> Result<ConstraintId> {
    let constraints: Vec<ConstraintId> = sketch_of(scene, feature)
        .map(|sketch| sketch.constraints().map(|(id, _)| id).collect())
        .unwrap_or_default();
    match chosen(input, &constraints)? {
        Some(id) if !input.ratio(1u8, 32)? => Ok(id),
        _ => Ok(ConstraintId::from_raw(input.int_in_range(0u64..=32)?)),
    }
}

fn projection_source(input: &mut Unstructured, scene: &Scene) -> Result<ProjectionSource> {
    let reach = *input.choose(&DISTANCES)?;
    Ok(match input.int_in_range(0u8..=5)? {
        0 => {
            let body = scene.body(input)?;
            ProjectionSource::Edge {
                body,
                edge: scene.edge(input, body)?,
            }
        }

        1 => {
            let body = scene.body(input)?;
            ProjectionSource::Vertex {
                body,
                vertex: scene.vertex(input, body)?,
            }
        }

        2 => {
            let sketch = scene.sketch(input)?;
            ProjectionSource::SketchEntity {
                sketch,
                entity: scene.sketch_entity(input, sketch)?,
            }
        }

        3 => {
            let body = scene.body(input)?;
            ProjectionSource::Section {
                body,
                edge: scene.edge(input, body)?,
            }
        }

        4 => ProjectionSource::DatumPlane {
            datum: scene.datum(input)?,
            reach,
        },
        5 => ProjectionSource::PrincipalPlane {
            plane: *input.choose(&PrincipalPlane::ALL)?,
            reach,
        },
        6 => ProjectionSource::DatumAxis {
            datum: scene.datum(input)?,
            reach,
        },
        7 => ProjectionSource::PrincipalAxis {
            axis: *input.choose(&PrincipalAxis::ALL)?,
            reach,
        },
        8 => ProjectionSource::DatumPoint {
            datum: scene.datum(input)?,
        },
        _ => ProjectionSource::Origin,
    })
}

fn outline(input: &mut Unstructured) -> Result<Outline> {
    Ok(match input.int_in_range(0u8..=2)? {
        0 => Outline::Point(point(input)?),
        1 => Outline::Line {
            start: point(input)?,
            end: point(input)?,
        },
        _ => Outline::Circle {
            center: point(input)?,
            radius: length(input)?,
        },
    })
}

fn attachment(input: &mut Unstructured, scene: &Scene) -> Result<Option<SketchAttachment>> {
    Ok(match input.int_in_range(0u8..=4)? {
        0 => Some(SketchAttachment::Face(Box::new(sketch_face(input, scene)?))),
        1 => Some(SketchAttachment::Datum(scene.datum(input)?)),
        2 => Some(SketchAttachment::Frame {
            frame: scene.datum(input)?,
            plane: *input.choose(&PrincipalPlane::ALL)?,
        }),
        _ => None,
    })
}

pub fn sketch_edit(input: &mut Unstructured, scene: &Scene) -> Result<Option<Transaction>> {
    let Some(feature) = scene.existing_sketch(input)? else {
        return Ok(None);
    };
    let Some(sketch) = sketch_of(scene, feature) else {
        return Ok(None);
    };
    let entities: Vec<EntityId> = sketch.entities().map(|(id, _)| id).collect();
    let points: Vec<EntityId> = sketch
        .entities()
        .filter(|(_, entity)| matches!(entity, Entity::Point(_)))
        .map(|(id, _)| id)
        .collect();
    let some_entity = |input: &mut Unstructured| -> Result<EntityId> {
        match chosen(input, &entities)? {
            Some(id) if !input.ratio(1u8, 32)? => Ok(id),
            _ => Ok(EntityId::from_raw(input.int_in_range(0u64..=32)?)),
        }
    };
    let new_entity = |input: &mut Unstructured| -> Result<Entity> {
        Ok(match (input.int_in_range(0u8..=2)?, points.as_slice()) {
            (1, [_, ..]) => Entity::Line {
                start: *input.choose(&points)?,
                end: *input.choose(&points)?,
            },
            (2, [_, ..]) => Entity::Circle {
                center: *input.choose(&points)?,
                radius: length(input)?,
            },
            _ => Entity::Point(point(input)?),
        })
    };
    let texts: Vec<EntityId> = sketch.texts().map(|(id, _)| id).collect();
    let new_text = |input: &mut Unstructured| -> Result<Text> {
        Ok(Text {
            anchor: some_entity(input)?,
            content: text(input)?,
            height: scene.distance(input)?,
            angle: scene.turn(input)?,
            bold: input.arbitrary()?,
            italic: input.arbitrary()?,
            align: *input.choose(&[TextAlign::Left, TextAlign::Centre, TextAlign::Right])?,
        })
    };
    let gears: Vec<EntityId> = sketch.gears().map(|(id, _)| id).collect();

    let new_gear = |input: &mut Unstructured| -> Result<Gear> {
        if input.ratio(1u8, 4)? {
            let driver = match chosen(input, &gears)? {
                Some(id) => id,
                None => some_entity(input)?,
            };

            return Ok(Gear::meshed(
                some_entity(input)?,
                driver,
                scene.count(input)?,
                scene.distance(input)?,
                scene.turn(input)?,
            ));
        }

        if input.ratio(1u8, 4)? {
            return Ok(Gear::sprocket(
                some_entity(input)?,
                *input.choose(&ChainSize::ALL)?,
                scene.count(input)?,
                scene.distance(input)?,
                scene.turn(input)?,
            ));
        }
        Ok(Gear {
            centre: some_entity(input)?,
            module: scene.distance(input)?,
            teeth: scene.count(input)?,
            pressure_angle: scene.turn(input)?,
            profile_shift: scene.factor(input)?,
            root_fillet: scene.distance(input)?,
            bore: scene.distance(input)?,
            backlash: scene.distance(input)?,
            turn: scene.turn(input)?,
            meshing: None,
            chain: None,
        })
    };
    let label = |input: &mut Unstructured| -> Result<Option<Vector2>> {
        Ok(if input.arbitrary::<bool>()? {
            Some(Vector2::new(coordinate(input)?, coordinate(input)?))
        } else {
            None
        })
    };
    Ok(match input.int_in_range(0u8..=16)? {
        0 => single(Edit::AddSketchEntity {
            feature,
            id: EntityId::from_raw(sketch.next_id()),
            entity: new_entity(input)?,
            construction: input.arbitrary()?,
            split_from: if input.arbitrary()? {
                Some(some_entity(input)?)
            } else {
                None
            },
        }),
        1 => single(Edit::RemoveSketchEntity {
            feature,
            id: some_entity(input)?,
        }),
        2 => single(Edit::SetSketchEntity {
            feature,
            id: some_entity(input)?,
            entity: new_entity(input)?,
        }),
        3 => single(Edit::SetSketchConstruction {
            feature,
            id: some_entity(input)?,
            construction: input.arbitrary()?,
        }),
        4 => single(Edit::AddSketchConstraint {
            feature,
            id: ConstraintId::from_raw(sketch.next_id()),
            constraint: constraint(input, sketch)?,
            inactive: input.arbitrary()?,
            label: label(input)?,
        }),
        5 => single(Edit::RemoveSketchConstraint {
            feature,
            id: some_constraint(input, scene, feature)?,
        }),
        6 => single(Edit::SetDimension {
            feature,
            constraint: some_constraint(input, scene, feature)?,
            value: if input.arbitrary::<bool>()? {
                scene.distance(input)?
            } else {
                length_value(input)?
            },
        }),
        7 => single(Edit::SetSketchConstraintActive {
            feature,
            id: some_constraint(input, scene, feature)?,
            active: input.arbitrary()?,
        }),
        8 => single(Edit::SetSketchLabel {
            feature,
            id: some_constraint(input, scene, feature)?,
            offset: label(input)?,
        }),
        9 => single(Edit::SetSketchProjection {
            feature,
            id: some_entity(input)?,
            source: if input.ratio(1u8, 4)? {
                None
            } else {
                Some(projection_source(input, scene)?)
            },
        }),

        10 => {
            let mut transaction = scene.document.transaction(LABEL);
            let source = projection_source(input, scene)?;

            transaction.add_projection(feature, source, &outline(input)?);
            Some(transaction.finish())
        }

        11 => {
            let mut transaction = scene.document.transaction(LABEL);
            let removed = [some_entity(input)?];
            let constraints = [some_constraint(input, scene, feature)?];

            transaction.remove_sketch_items(feature, removed, constraints);
            Some(transaction.finish())
        }

        12 => single(Edit::AddSketchText {
            feature,
            id: EntityId::from_raw(sketch.next_id()),
            text: new_text(input)?,
        }),
        13 => single(Edit::SetSketchText {
            feature,
            id: match chosen(input, &texts)? {
                Some(id) => id,
                None => some_entity(input)?,
            },
            text: new_text(input)?,
        }),
        14 => single(Edit::AddSketchGear {
            feature,
            id: EntityId::from_raw(sketch.next_id()),
            gear: new_gear(input)?,
        }),
        15 => single(Edit::SetSketchGear {
            feature,
            id: match chosen(input, &gears)? {
                Some(id) => id,
                None => some_entity(input)?,
            },
            gear: new_gear(input)?,
        }),
        _ => single(Edit::SetSketchPlacement {
            feature,
            plane: plane(input)?,
            attachment: attachment(input, scene)?,
        }),
    })
}

fn saved_view(input: &mut Unstructured) -> Result<SavedView> {
    let component = |input: &mut Unstructured| -> Result<f64> {
        Ok(f64::from(input.int_in_range(-2i8..=2)?) * 0.5)
    };
    Ok(SavedView {
        target: Point3::new(coordinate(input)?, coordinate(input)?, coordinate(input)?),
        orientation: Rotation3::from_xyzw(
            component(input)?,
            component(input)?,
            component(input)?,
            component(input)?,
        ),
        distance: *input.choose(&DISTANCES)?,
    })
}

fn properties(input: &mut Unstructured, scene: &Scene) -> Result<ModelProperties> {
    let mut properties = scene.document.properties().clone();

    for _ in 0..input.int_in_range(1u8..=3)? {
        let property = *input.choose(&ModelProperty::ALL)?;

        *properties.get_mut(property) = text(input)?;
    }
    Ok(properties)
}

fn views(input: &mut Unstructured, scene: &Scene) -> Result<SavedViews> {
    let mut views = scene.document.saved_views().clone();

    match input.int_in_range(0u8..=3)? {
        0 => views.named.push(NamedView {
            name: text(input)?,
            view: saved_view(input)?,
        }),

        1 if !views.named.is_empty() => {
            let index = input.choose_index(views.named.len())?;

            views.named.remove(index);
        }

        2 => {
            views.home = if input.arbitrary::<bool>()? {
                Some(saved_view(input)?)
            } else {
                None
            }
        }

        _ => {
            if let Some(named) = views.named.first_mut() {
                named.name = text(input)?;
            }
        }
    }
    Ok(views)
}

fn member(input: &mut Unstructured, scene: &Scene) -> Result<SetMember> {
    let body = scene.body(input)?;
    Ok(match input.int_in_range(0u8..=2)? {
        0 => SetMember::Body(body),
        1 => SetMember::Face {
            body,
            face: scene.face(input, body)?,
        },
        _ => SetMember::Edge {
            body,
            edge: scene.edge(input, body)?,
        },
    })
}

fn selection_sets(input: &mut Unstructured, scene: &Scene) -> Result<SelectionSets> {
    let mut sets = scene.document.selection_sets().clone();

    match input.int_in_range(0u8..=2)? {
        0 => {
            let mut members = Vec::new();

            for _ in 0..input.int_in_range(0..=MOST_MEMBERS)? {
                members.push(member(input, scene)?);
            }

            sets.sets.push(SelectionSet {
                name: text(input)?,
                members,
            });
        }

        1 if !sets.sets.is_empty() => {
            let index = input.choose_index(sets.sets.len())?;

            sets.sets.remove(index);
        }

        _ => {
            if let Some(set) = sets.sets.first_mut() {
                set.name = text(input)?;
                set.members.push(member(input, scene)?);
            }
        }
    }
    Ok(sets)
}

fn configured_value(input: &mut Unstructured, scene: &Scene) -> Result<ConfiguredValue> {
    Ok(
        match (input.int_in_range(0u8..=2)?, scene.parameter(input)?) {
            (0, Some(parameter)) => ConfiguredValue::Parameter(parameter),
            (1, _) => ConfiguredValue::Suppressed(scene.feature(input)?),
            _ => ConfiguredValue::Colour(scene.body(input)?),
        },
    )
}

fn setting(input: &mut Unstructured, scene: &Scene, value: ConfiguredValue) -> Result<Setting> {
    Ok(match value {
        ConfiguredValue::Parameter(_) => Setting::Expression(scene.distance(input)?),
        ConfiguredValue::Suppressed(_) => Setting::Suppressed(input.arbitrary()?),
        ConfiguredValue::Colour(_) => Setting::Colour(if input.arbitrary::<bool>()? {
            Some(Rgb {
                red: input.arbitrary()?,
                green: input.arbitrary()?,
                blue: input.arbitrary()?,
            })
        } else {
            None
        }),
    })
}

fn configuration_id(input: &mut Unstructured, scene: &Scene) -> Result<ConfigurationId> {
    let ids: Vec<ConfigurationId> = scene
        .document
        .configurations()
        .rows
        .iter()
        .map(|row| row.id)
        .collect();
    match chosen(input, &ids)? {
        Some(id) if !input.ratio(1u8, 16)? => Ok(id),
        _ => Ok(ConfigurationId::from_raw(input.int_in_range(0u64..=8)?)),
    }
}

fn configurations(input: &mut Unstructured, scene: &Scene) -> Result<Configurations> {
    let mut values = Vec::new();

    for _ in 0..input.int_in_range(0u8..=2)? {
        values.push(configured_value(input, scene)?);
    }

    let mut rows = Vec::new();

    for _ in 0..input.int_in_range(0..=MOST_ROWS)? {
        let mut settings = BTreeMap::new();

        for value in &values {
            if input.ratio(3u8, 4)? {
                settings.insert(*value, setting(input, scene, *value)?);
            }
        }

        rows.push(Configuration {
            id: ConfigurationId::from_raw(input.int_in_range(0u64..=4)?),
            name: text(input)?,
            settings,
        });
    }

    let active = if input.arbitrary::<bool>()? {
        chosen(input, &rows)?.map(|row| row.id)
    } else {
        None
    };
    Ok(Configurations {
        values,
        rows,
        active,
        next_id: input.int_in_range(0u64..=8)?,
    })
}

fn drawing(input: &mut Unstructured, scene: &Scene) -> Result<Drawing> {
    let mut drawing = Drawing::new(
        DrawingId::from_raw(input.int_in_range(0u64..=6)?),
        text(input)?,
    );

    drawing.size = *input.choose(&SheetSize::ALL)?;
    drawing.orientation = *input.choose(&SheetOrientation::ALL)?;
    drawing.projection = *input.choose(&Projection::ALL)?;
    drawing.scale = if input.arbitrary::<bool>()? {
        DrawingScale::Fit
    } else {
        DrawingScale::Ratio(ScaleRatio::new(
            input.int_in_range(0u32..=60)?,
            input.int_in_range(0u32..=1200)?,
        ))
    };
    drawing.views = StandardView::ALL
        .into_iter()
        .filter(|_| input.arbitrary::<bool>().unwrap_or(false))
        .collect();

    for _ in 0..input.int_in_range(0u8..=2)? {
        drawing.bodies.push(scene.body(input)?);
    }

    drawing.hidden_lines = input.arbitrary()?;

    for _ in 0..input.int_in_range(0u8..=2)? {
        drawing.sections.push(SectionView {
            letter: *input.choose(&VIEW_LETTERS)?,
            parent: *input.choose(&StandardView::ALL)?,
            plane: input.choose(&SectionPlane::PRINCIPAL)?.clone(),
            place: if input.arbitrary::<bool>()? {
                SectionPlace::Centre
            } else {
                SectionPlace::offset(f64::from(input.int_in_range(-60i32..=60)?))
            },
            reversed: input.arbitrary()?,
            extent: SectionExtent::Full,
        });
    }

    for _ in 0..input.int_in_range(0u8..=2)? {
        let parent = match drawing.sections.last() {
            Some(section) if input.arbitrary::<bool>()? => DetailParent::Section(section.letter),
            _ => DetailParent::Standard(*input.choose(&StandardView::ALL)?),
        };

        drawing.details.push(DetailView {
            letter: *input.choose(&VIEW_LETTERS)?,
            parent,
            centre: Vector2::new(
                f64::from(input.int_in_range(-60i32..=60)?),
                f64::from(input.int_in_range(-60i32..=60)?),
            ),
            radius: f64::from(input.int_in_range(0i32..=40)?) / 2.0,
            scale: if input.arbitrary::<bool>()? {
                DetailScale::Enlarged
            } else {
                DetailScale::Ratio(ScaleRatio::new(
                    input.int_in_range(0u32..=60)?,
                    input.int_in_range(0u32..=1200)?,
                ))
            },
        });
    }

    for _ in 0..input.int_in_range(0u8..=2)? {
        let view = match input.int_in_range(0u8..=2)? {
            0 => DrawnView::Standard(*input.choose(&StandardView::ALL)?),
            1 => DrawnView::Section(*input.choose(&VIEW_LETTERS)?),
            _ => DrawnView::Detail(*input.choose(&VIEW_LETTERS)?),
        };
        let at = Vector2::new(
            f64::from(input.int_in_range(-1300i32..=1300)?),
            f64::from(input.int_in_range(-1300i32..=1300)?),
        );

        drawing.positions.insert(view, at);
    }

    for _ in 0..input.int_in_range(0u8..=3)? {
        let view = drawn_view(input)?;
        let measure = dimension_measure(input)?;
        let place = Vector2::new(
            f64::from(input.int_in_range(-200i32..=200)?),
            f64::from(input.int_in_range(-200i32..=200)?),
        );

        drawing.dimensions.push(DrawingDimension {
            id: AnnotationId::from_raw(input.int_in_range(0u64..=6)?),
            view,
            measure,
            place,
            decimals: input.int_in_range(0u8..=5)?,
            text_offset: f64::from(input.int_in_range(-20i32..=20)?),
            tolerance: tolerance(input)?,
        });
    }

    for _ in 0..input.int_in_range(0u8..=2)? {
        let leader = if input.arbitrary::<bool>()? {
            Some(NoteLeader {
                view: drawn_view(input)?,
                edge: edge_name(input)?,
            })
        } else {
            None
        };

        drawing.notes.push(DrawingNote {
            id: AnnotationId::from_raw(input.int_in_range(0u64..=6)?),
            text: text(input)?,
            at: Vector2::new(
                f64::from(input.int_in_range(-1300i32..=1300)?),
                f64::from(input.int_in_range(-1300i32..=1300)?),
            ),
            leader,
        });
    }

    for _ in 0..input.int_in_range(0u8..=2)? {
        let target = if input.arbitrary::<bool>()? {
            CentreTarget::Circle(edge_name(input)?)
        } else {
            CentreTarget::Cylinder(face_name(input)?)
        };

        drawing.centres.push(CentreMark {
            id: AnnotationId::from_raw(input.int_in_range(0u64..=8)?),
            view: drawn_view(input)?,
            target,
        });
    }

    for _ in 0..input.int_in_range(0u8..=2)? {
        drawing.callouts.push(DrawingCallout {
            id: AnnotationId::from_raw(input.int_in_range(0u64..=8)?),
            view: drawn_view(input)?,
            feature: scene.feature(input)?,
            edge: edge_name(input)?,
            at: Vector2::new(
                f64::from(input.int_in_range(-1300i32..=1300)?),
                f64::from(input.int_in_range(-1300i32..=1300)?),
            ),
        });
    }

    drawing.next_annotation = input.int_in_range(0u64..=10)?;

    for _ in 0..input.int_in_range(0u8..=2)? {
        let view = drawn_view(input)?;
        let corner = |input: &mut Unstructured<'_>| -> Result<Vector2> {
            Ok(Vector2::new(
                f64::from(input.int_in_range(-80i32..=80)?) / 2.0,
                f64::from(input.int_in_range(-80i32..=80)?) / 2.0,
            ))
        };
        let crop = ViewCrop::spanning(corner(input)?, corner(input)?);

        drawing.crops.insert(view, crop);
    }

    for _ in 0..input.int_in_range(0u8..=2)? {
        drawing.revisions.push(DrawingRevision {
            mark: text(input)?,
            description: text(input)?,
            date: text(input)?,
            approved: text(input)?,
        });
    }

    for _ in 0..input.int_in_range(0u8..=2)? {
        let letter = *input.choose(&VIEW_LETTERS)?;
        let view = DrawnView::Auxiliary(letter);

        drawing.auxiliaries.push(AuxiliaryView {
            letter,
            parent: *input.choose(&StandardView::ALL)?,
            face: FaceAttachment {
                body: scene.feature(input)?,
                face: FaceReference::new(face_name(input)?, None, [face_name(input)?]),
            },
            partial: false,
        });

        if input.arbitrary::<bool>()? {
            drawing.positions.insert(
                view,
                Vector2::new(
                    f64::from(input.int_in_range(-1300i32..=1300)?),
                    f64::from(input.int_in_range(-1300i32..=1300)?),
                ),
            );
        }

        if input.arbitrary::<bool>()? {
            let corner = Vector2::new(
                f64::from(input.int_in_range(-80i32..=80)?) / 2.0,
                f64::from(input.int_in_range(-80i32..=80)?) / 2.0,
            );

            drawing.crops.insert(
                view,
                ViewCrop::spanning(corner, corner + Vector2::new(10.0, 5.0)),
            );
        }
    }

    for _ in 0..input.int_in_range(0u8..=2)? {
        let origin = edge_point(input)?;
        let mut members = Vec::new();

        for _ in 0..input.int_in_range(1u8..=3)? {
            members.push(edge_point(input)?);
        }

        drawing.dimension_sets.push(DimensionSet {
            id: AnnotationId::from_raw(input.int_in_range(8u64..=12)?),
            view: drawn_view(input)?,
            kind: *input.choose(&DimensionSetKind::ALL)?,
            axis: *input.choose(&SetAxis::ALL)?,
            origin,
            members,
            place: Vector2::new(
                f64::from(input.int_in_range(-200i32..=200)?),
                f64::from(input.int_in_range(-200i32..=200)?),
            ),
            decimals: input.int_in_range(0u8..=5)?,
        });
    }

    for section in &mut drawing.sections {
        if input.arbitrary::<bool>()? {
            section.extent = SectionExtent::Half(HalfSection {
                axis: *input.choose(&SymmetryAxis::ALL)?,
                through: if input.arbitrary::<bool>()? {
                    AxisPlace::Centre
                } else {
                    AxisPlace::At(f64::from(input.int_in_range(-120i32..=120)?) / 2.0)
                },
                cut: *input.choose(&CutHalf::ALL)?,
            });
        }
    }

    for auxiliary in &mut drawing.auxiliaries {
        auxiliary.partial = input.arbitrary()?;
    }

    for section in &mut drawing.sections {
        if input.arbitrary::<bool>()? {
            section.plane = SectionPlane::Face(FaceAttachment {
                body: scene.feature(input)?,
                face: FaceReference::new(face_name(input)?, None, [face_name(input)?]),
            });
        }
    }

    for section in &mut drawing.sections {
        if section.extent.half().is_none() && input.arbitrary::<bool>()? {
            let mut at = f64::from(input.int_in_range(-60i32..=20)?);
            let mut steps = Vec::new();

            for _ in 0..input.int_in_range(1u8..=3)? {
                steps.push(SectionStep::new(
                    at,
                    f64::from(input.int_in_range(-60i32..=60)?),
                ));
                at += f64::from(input.int_in_range(1i32..=40)?);
            }

            section.extent = SectionExtent::Stepped(steps);
        }
    }

    for section in &mut drawing.sections {
        if section.extent == SectionExtent::Full && input.arbitrary::<bool>()? {
            section.extent = SectionExtent::Aligned(AlignedSection {
                through: if input.arbitrary::<bool>()? {
                    AxisPlace::Centre
                } else {
                    AxisPlace::At(f64::from(input.int_in_range(-120i32..=120)?) / 2.0)
                },
                arm: *input.choose(&CutHalf::ALL)?,
                turn: *input.choose(&ArmTurn::ALL)?,
                angle: Expression::measure(
                    f64::from(input.int_in_range(1i32..=179)?),
                    Unit::Degree,
                ),
            });
        }
    }
    Ok(drawing)
}

fn edge_point(input: &mut Unstructured) -> Result<EdgePoint> {
    Ok(EdgePoint {
        edge: edge_name(input)?,
        spot: *input.choose(&EdgeSpot::ALL)?,
    })
}

fn tolerance(input: &mut Unstructured) -> Result<Option<DimensionTolerance>> {
    let deviation = |input: &mut Unstructured| -> Result<f64> {
        Ok(f64::from(input.int_in_range(-200i32..=200)?) / 1000.0)
    };
    Ok(match input.int_in_range(0u8..=4)? {
        0 => None,
        1 => Some(DimensionTolerance::Symmetric(deviation(input)?)),
        2 => Some(DimensionTolerance::Deviations {
            upper: deviation(input)?,
            lower: deviation(input)?,
        }),
        3 => Some(DimensionTolerance::Limits {
            upper: deviation(input)?,
            lower: deviation(input)?,
        }),

        _ => {
            let letter = *input.choose(&FitLetter::ALL)?;
            let grade = input.int_in_range(4u8..=12)?;
            let deviations = input.arbitrary()?;

            IsoFit::new(letter, grade).map(|fit| DimensionTolerance::Fit { fit, deviations })
        }
    })
}

fn drawn_view(input: &mut Unstructured) -> Result<DrawnView> {
    Ok(match input.int_in_range(0u8..=2)? {
        0 => DrawnView::Standard(*input.choose(&StandardView::ALL)?),
        1 => DrawnView::Section(*input.choose(&VIEW_LETTERS)?),
        _ => DrawnView::Detail(*input.choose(&VIEW_LETTERS)?),
    })
}

fn edge_name(input: &mut Unstructured) -> Result<EdgeName> {
    Ok(EdgeName::from_digest(u128::from(
        input.int_in_range(0u8..=8)?,
    )))
}

fn face_name(input: &mut Unstructured) -> Result<FaceName> {
    Ok(FaceName::from_digest(u128::from(
        input.int_in_range(0u8..=8)?,
    )))
}

fn dimension_measure(input: &mut Unstructured) -> Result<DimensionMeasure> {
    Ok(match input.int_in_range(0u8..=5)? {
        0 => DimensionMeasure::Linear {
            from: edge_point(input)?,
            to: edge_point(input)?,
            direction: *input.choose(&DimensionDirection::ALL)?,
        },
        1 => DimensionMeasure::Parallel {
            first: edge_name(input)?,
            second: edge_name(input)?,
        },
        2 => DimensionMeasure::Radius(edge_name(input)?),
        3 => DimensionMeasure::Diameter(edge_name(input)?),
        4 => DimensionMeasure::Angle {
            first: edge_name(input)?,
            second: edge_name(input)?,
        },
        _ => DimensionMeasure::CylinderDiameter(face_name(input)?),
    })
}

fn drawings(input: &mut Unstructured, scene: &Scene) -> Result<Drawings> {
    let mut drawings = scene.document.drawings().clone();

    match input.int_in_range(0u8..=2)? {
        0 => drawings.drawings.push(drawing(input, scene)?),

        1 if !drawings.drawings.is_empty() => {
            let index = input.choose_index(drawings.drawings.len())?;

            drawings.drawings.remove(index);
        }

        _ => {
            if let Some(first) = drawings.drawings.first_mut() {
                let id = first.id;

                *first = Drawing {
                    id,
                    ..drawing(input, scene)?
                };
            }
        }
    }

    drawings.next_id = input.int_in_range(0u64..=8)?;
    Ok(drawings)
}

fn drawing_id(input: &mut Unstructured, scene: &Scene) -> Result<DrawingId> {
    let drawings = &scene.document.drawings().drawings;

    if drawings.is_empty() || input.ratio(1u8, 8)? {
        return Ok(DrawingId::from_raw(input.int_in_range(0u64..=8)?));
    }
    Ok(input.choose(drawings)?.id)
}

pub fn model_edit(input: &mut Unstructured, scene: &Scene) -> Result<Option<Transaction>> {
    let document = scene.document;
    Ok(match input.int_in_range(0u8..=17)? {
        0 => single(Edit::SetModelProperties {
            properties: Box::new(properties(input, scene)?),
        }),
        1 => single(Edit::SetSavedViews {
            views: Box::new(views(input, scene)?),
        }),
        2 => single(Edit::SetSelectionSets {
            sets: Box::new(selection_sets(input, scene)?),
        }),
        3 => single(Edit::SetConfigurations {
            configurations: Box::new(configurations(input, scene)?),
        }),
        4 => single(Edit::SetActiveConfiguration {
            active: if input.ratio(1u8, 4)? {
                None
            } else {
                Some(configuration_id(input, scene)?)
            },
        }),

        5 => {
            let name = optional_text(input)?;
            Some(document.adding_configuration(name.as_deref()).0)
        }

        6 => document
            .duplicating_configuration(configuration_id(input, scene)?)
            .ok()
            .map(|(transaction, _)| transaction),
        7 => document
            .renaming_configuration(configuration_id(input, scene)?, &text(input)?)
            .ok(),

        8 => {
            let rows = document.configurations().rows.len();
            document
                .moving_configuration(
                    configuration_id(input, scene)?,
                    input.int_in_range(0..=rows)?,
                )
                .ok()
        }

        9 => document
            .deleting_configuration(configuration_id(input, scene)?)
            .ok(),
        10 => document.configuring(configured_value(input, scene)?).ok(),
        11 => document.unconfiguring(configured_value(input, scene)?).ok(),

        12 => {
            let value = configured_value(input, scene)?;
            let setting = setting(input, scene, value)?;
            document
                .setting_configuration(configuration_id(input, scene)?, value, setting)
                .ok()
        }

        13 => single(Edit::SetDrawings {
            drawings: Box::new(drawings(input, scene)?),
        }),

        14 => {
            let mut bodies = Vec::new();

            if input.arbitrary::<bool>()? {
                bodies.push(scene.body(input)?);
            }
            document
                .adding_drawing(bodies)
                .ok()
                .map(|(transaction, _)| transaction)
        }

        15 => document.deleting_drawing(drawing_id(input, scene)?).ok(),

        16 => {
            let replacement = drawing(input, scene)?;
            document
                .changing_drawing(drawing_id(input, scene)?, "Change drawing", |changed| {
                    *changed = Drawing {
                        id: changed.id,
                        ..replacement
                    };
                })
                .ok()
        }

        _ => document.activating(configuration_id(input, scene)?).ok(),
    })
}
