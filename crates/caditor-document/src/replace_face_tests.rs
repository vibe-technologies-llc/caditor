use std::f64::consts::PI;

use caditor_expression::{Expression, ParameterId};
use caditor_geometry::{Plane, Point2, Point3, Vector3};
use caditor_kernel::{EdgeReference, FaceId, FaceReference, SamplingTolerance, Solid, Surface};
use caditor_sketch::Sketch;

use crate::*;

const LONG: f64 = 10.0;
const WIDE: f64 = 8.0;
const HIGH: f64 = 4.0;

fn rectangle(from: Point2, size: Point2) -> Sketch {
    let mut sketch = Sketch::new(Plane::XY);
    let corners = [
        from,
        Point2::new(from.x + size.x, from.y),
        from + size,
        Point2::new(from.x, from.y + size.y),
    ];

    for index in 0..4 {
        sketch.add_line(corners[index], corners[(index + 1) % 4]);
    }
    sketch
}

fn text(text: &str) -> Expression {
    Expression::parse_stored(text).unwrap()
}

fn evaluate(document: &Document, engine: &mut Recompute) -> Evaluation {
    engine.run(document, &ModelEvaluator, &CancelToken::never(), &|_, _| {})
}

fn assert_volume(evaluation: &Evaluation, body: FeatureId, expected: f64) {
    let found = evaluation
        .body(body)
        .unwrap()
        .tessellate(&SamplingTolerance::new(1e-3, 0.05).unwrap())
        .unwrap()
        .mass_properties()
        .volume;

    assert!(
        (found - expected).abs() < 2e-3 * expected,
        "volume {found} instead of {expected}"
    );
}

fn failure(evaluation: &Evaluation, feature: FeatureId) -> FeatureError {
    match &evaluation.feature(feature).unwrap().state {
        FeatureState::Failed(error) => error.clone(),
        other => panic!("expected a failure, found {other:?}"),
    }
}

fn flat_face(solid: &Solid, normal: Vector3, through: Point3) -> FaceId {
    solid
        .faces()
        .find(|(_, face)| match face.surface() {
            Surface::Plane(plane) => {
                let outward = plane.frame().normal() * face.sense().sign();
                outward.dot(normal) > 0.999 && plane.frame().signed_distance(through).abs() < 1e-9
            }

            _ => false,
        })
        .map(|(id, _)| id)
        .unwrap()
}

fn extruded(
    transaction: &mut TransactionBuilder<'_>,
    name: &str,
    sketch: Sketch,
    height: &str,
) -> FeatureId {
    let outline = transaction.add_feature(format!("{name} outline"), FeatureKind::from(sketch));
    transaction.add_feature(
        name,
        FeatureKind::Solid(SolidFeature::Extrude(Extrude {
            sketch: outline,
            regions: RegionChoice::All,
            extent: ExtrudeExtent::one_side(text(height), false),
            operation: BodyOperation::NewBody,
            start: None,
            other_bodies: Vec::new(),
            taper: None,
            wall: None,
            direction: None,
        })),
    )
}

struct Model {
    document: Document,
    engine: Recompute,
    offset: ParameterId,
    base: FeatureId,
    tower: FeatureId,
    datum: FeatureId,
    replace: FeatureId,
}

fn model() -> Model {
    let mut document = Document::default();

    let mut transaction = document.transaction("Build");

    let offset = transaction.add_parameter("height", transaction.parse("6 mm").unwrap());
    let base = extruded(
        &mut transaction,
        "Base",
        rectangle(Point2::ZERO, Point2::new(LONG, WIDE)),
        "4 mm",
    );
    let tower = extruded(
        &mut transaction,
        "Tower",
        rectangle(Point2::new(20.0, 0.0), Point2::new(3.0, 3.0)),
        "9 mm",
    );
    let datum = transaction.add_feature(
        "Plane 1",
        FeatureKind::Datum(Datum::Plane(DatumPlane {
            base: PlaneReference::Principal(PrincipalPlane::Xy),
            rotation: None,
            offset: Expression::Parameter(offset),
        })),
    );

    document.apply(transaction.finish()).unwrap();

    let mut engine = Recompute::default();

    let evaluation = evaluate(&document, &mut engine);
    let solid = evaluation.body(base).unwrap();
    let top = flat_face(solid, Vector3::Z, Point3::new(1.0, 1.0, HIGH));
    let mut transaction = document.transaction("Replace face");

    let replace = transaction.add_feature(
        "Replace face 1",
        FeatureKind::ReplaceFace(ReplaceFace {
            body: base,
            faces: vec![FaceReference::capture(solid, top).unwrap()],
            target: Some(PlaneReference::Datum(datum)),
        }),
    );

    document.apply(transaction.finish()).unwrap();
    Model {
        document,
        engine,
        offset,
        base,
        tower,
        datum,
        replace,
    }
}

fn set_replace(model: &mut Model, change: impl FnOnce(&mut ReplaceFace, &Solid)) {
    let evaluation = evaluate(&model.document, &mut model.engine);
    let before = evaluation
        .body_seen_by(model.replace, model.base)
        .unwrap()
        .clone();
    let mut definition = model
        .document
        .feature(model.replace)
        .unwrap()
        .kind
        .replace_face()
        .unwrap()
        .clone();

    change(&mut definition, &before);
    model
        .document
        .apply(Transaction::single(
            "Edit",
            Edit::SetFeatureKind {
                id: model.replace,
                kind: FeatureKind::ReplaceFace(definition),
            },
        ))
        .unwrap();
}

fn tower_top(model: &mut Model) -> PlaneReference {
    let evaluation = evaluate(&model.document, &mut model.engine);
    let tower = evaluation.body(model.tower).unwrap();
    let top = flat_face(tower, Vector3::Z, Point3::new(21.0, 1.0, 9.0));
    PlaneReference::Face(FaceAttachment::capture(model.tower, tower, top).unwrap().0)
}

#[test]
fn a_top_replaced_by_a_datum_plane_follows_the_plane_and_undoes() {
    let mut model = model();

    let evaluation = evaluate(&model.document, &mut model.engine);
    let kind = &model.document.feature(model.replace).unwrap().kind;

    assert_eq!(evaluation.failed_count(), 0);

    assert_volume(&evaluation, model.base, LONG * WIDE * 6.0);

    assert!(kind.dependencies().contains(&model.datum));

    let inverse = model
        .document
        .apply(Transaction::single(
            "Edit",
            Edit::SetParameterExpression {
                id: model.offset,
                expression: model.document.parse("2.5 mm").unwrap(),
            },
        ))
        .unwrap();
    let evaluation = evaluate(&model.document, &mut model.engine);

    assert_volume(&evaluation, model.base, LONG * WIDE * 2.5);

    model.document.apply(inverse).unwrap();

    let evaluation = evaluate(&model.document, &mut model.engine);

    assert_volume(&evaluation, model.base, LONG * WIDE * 6.0);
}

#[test]
fn a_top_takes_the_plane_of_another_body_s_face() {
    let mut model = model();

    let target = tower_top(&mut model);

    set_replace(&mut model, |replace, _| replace.target = Some(target));

    let evaluation = evaluate(&model.document, &mut model.engine);

    assert_eq!(evaluation.failed_count(), 0);

    assert_volume(&evaluation, model.base, LONG * WIDE * 9.0);

    assert!(
        model
            .document
            .feature(model.replace)
            .unwrap()
            .kind
            .dependencies()
            .contains(&model.tower)
    );
}

#[test]
fn a_face_of_an_imported_body_is_replaced_by_a_slanted_plane() {
    let mut model = model();

    let evaluation = evaluate(&model.document, &mut model.engine);
    let solid = evaluation
        .body_seen_by(model.replace, model.base)
        .unwrap()
        .clone();
    let mut document = Document::default();

    let mut transaction = document.transaction("Import");

    let imported = transaction.add_feature(
        "Block",
        FeatureKind::Import(Import::new("block.step", solid, "")),
    );
    let slanted = transaction.add_feature(
        "Slant",
        FeatureKind::Datum(Datum::Plane(DatumPlane {
            base: PlaneReference::Principal(PrincipalPlane::Xy),
            rotation: Some(PlaneRotation {
                axis: AxisReference::Principal(PrincipalAxis::Y),
                angle: text("10 deg"),
            }),
            offset: text("6 mm"),
        })),
    );

    document.apply(transaction.finish()).unwrap();

    let mut engine = Recompute::default();

    let evaluation = evaluate(&document, &mut engine);
    let read = evaluation.body(imported).unwrap();
    let top = flat_face(read, Vector3::Z, Point3::new(1.0, 1.0, HIGH));
    let mut transaction = document.transaction("Replace face");

    let replace = transaction.add_feature(
        "Replace face 1",
        FeatureKind::ReplaceFace(ReplaceFace {
            body: imported,
            faces: vec![FaceReference::capture(read, top).unwrap()],
            target: Some(PlaneReference::Datum(slanted)),
        }),
    );

    document.apply(transaction.finish()).unwrap();

    let evaluation = evaluate(&document, &mut engine);

    assert_eq!(
        evaluation.failed_count(),
        0,
        "{:?}",
        evaluation.feature(replace)
    );

    let result = evaluation.body(imported).unwrap();
    let (sin, cos) = 10f64.to_radians().sin_cos();
    let volume = result
        .tessellate(&SamplingTolerance::new(1e-3, 0.05).unwrap())
        .unwrap()
        .mass_properties()
        .volume;

    let leaning = |sign: f64| LONG * WIDE * (6.0 + sign * LONG / 2.0 * sin) / cos;

    assert_eq!(result.faces().count(), 6);
    assert!(
        [leaning(1.0), leaning(-1.0)]
            .iter()
            .any(|expected| (volume - expected).abs() < 2e-3 * expected),
        "volume {volume}"
    );
    assert!(result.faces().any(|(_, face)| match face.surface() {
        Surface::Plane(plane) => {
            let normal = plane.frame().normal();
            normal.z.abs() < 0.99 && normal.z.abs() > 0.9
        }
        _ => false,
    }));
}

#[test]
fn replacing_errors_name_the_face_and_the_fix() {
    let mut model = model();

    set_replace(&mut model, |replace, _| {
        replace.target = Some(PlaneReference::Principal(PrincipalPlane::Xz));
    });

    let evaluation = evaluate(&model.document, &mut model.engine);
    let error = failure(&evaluation, model.replace);

    assert!(
        error
            .reason()
            .ends_with("runs square to the XZ plane, so it cannot be turned onto it."),
        "{}",
        error.reason()
    );
    assert_eq!(error.fix, Some(FixTarget::Feature(model.replace)));

    let picked = model
        .document
        .feature(model.replace)
        .and_then(|feature| feature.kind.replace_face())
        .map(|replace| replace.faces.clone())
        .unwrap();

    assert!(matches!(
        error.pick.as_deref(),
        Some(FailingPick::Face(face)) if picked.contains(face)
    ));

    set_replace(&mut model, |replace, _| {
        replace.target = Some(PlaneReference::Principal(PrincipalPlane::Xy));
    });

    let evaluation = evaluate(&model.document, &mut model.engine);
    let error = failure(&evaluation, model.replace);

    assert!(
        error
            .reason()
            .starts_with("The XY plane lies on or beyond the far side of the body from"),
        "{}",
        error.reason()
    );
    assert!(evaluation.body(model.base).is_some());

    let base = model.base;

    set_replace(&mut model, |replace, solid| {
        let top = flat_face(solid, Vector3::Z, Point3::new(1.0, 1.0, HIGH));

        replace.target = Some(PlaneReference::Face(
            FaceAttachment::capture(base, solid, top).unwrap().0,
        ));
    });

    let evaluation = evaluate(&model.document, &mut model.engine);
    let error = failure(&evaluation, model.replace);

    assert!(
        error
            .reason()
            .starts_with("Every chosen face already lies on"),
        "{}",
        error.reason()
    );

    set_replace(&mut model, |replace, _| replace.target = None);

    let evaluation = evaluate(&model.document, &mut model.engine);

    assert!(matches!(
        evaluation.feature(model.replace).unwrap().state,
        FeatureState::Waiting(MissingInput::TargetPlane { .. })
    ));

    set_replace(&mut model, |replace, _| replace.faces.clear());

    let evaluation = evaluate(&model.document, &mut model.engine);

    assert!(matches!(
        evaluation.feature(model.replace).unwrap().state,
        FeatureState::Waiting(MissingInput::FacesToReplace { .. })
    ));
}

#[test]
fn a_curved_face_is_refused_by_name() {
    let mut model = model();

    let mut transaction = model.document.transaction("Round");
    let evaluation = evaluate(&model.document, &mut model.engine);
    let solid = evaluation
        .body_seen_by(model.replace, model.base)
        .unwrap()
        .clone();
    let corner = solid
        .edges()
        .find(|(_, edge)| {
            let middle = edge.curve().point(edge.interval().middle());
            (middle - Point3::new(LONG, WIDE, HIGH / 2.0)).length() < 1e-6
        })
        .map(|(id, _)| id)
        .unwrap();

    let round = transaction.add_feature(
        "Fillet 1",
        FeatureKind::Blend(Blend {
            kind: BlendKind::Fillet,
            body: model.base,
            groups: Vec::new(),
            edges: vec![EdgeReference::capture(&solid, corner).unwrap()],
            size: text("1 mm"),
            form: ChamferForm::Equal,
            flipped: false,
            sizing: FilletSizing::Radius,
        }),
    );

    model.document.apply(transaction.finish()).unwrap();
    model
        .document
        .apply(Transaction::single(
            "Reorder",
            Edit::MoveFeature {
                id: round,
                index: model.document.feature_index(model.replace).unwrap(),
            },
        ))
        .unwrap();
    set_replace(&mut model, |replace, solid| {
        let rounded = solid
            .faces()
            .find(|(_, face)| matches!(face.surface(), Surface::Cylinder(_)))
            .map(|(id, _)| id)
            .unwrap();

        replace.faces = vec![FaceReference::capture(solid, rounded).unwrap()];
    });

    let evaluation = evaluate(&model.document, &mut model.engine);
    let error = failure(&evaluation, model.replace);

    assert!(
        error
            .reason()
            .ends_with("is curved; only flat faces can lie on a plane."),
        "{}",
        error.reason()
    );
    assert_eq!(
        error.remedy(),
        "Leave this face out, or choose a round target about its axis."
    );
}

fn stepped_outline() -> Sketch {
    let mut sketch = Sketch::new(Plane::XY);
    let corners = [
        Point2::new(0.0, 0.0),
        Point2::new(20.0, 0.0),
        Point2::new(20.0, 5.0),
        Point2::new(10.0, 5.0),
        Point2::new(10.0, 10.0),
        Point2::new(0.0, 10.0),
    ];

    for (index, corner) in corners.iter().enumerate() {
        sketch.add_line(*corner, corners[(index + 1) % corners.len()]);
    }
    sketch
}

#[test]
fn a_step_levelled_keeps_the_replaced_face_s_name_for_later_features() {
    let mut document = Document::default();

    let mut transaction = document.transaction("Build");

    let base = extruded(&mut transaction, "Base", stepped_outline(), "10 mm");

    document.apply(transaction.finish()).unwrap();

    let mut engine = Recompute::default();

    let evaluation = evaluate(&document, &mut engine);
    let solid = evaluation.body(base).unwrap().clone();

    let lower = flat_face(&solid, Vector3::Y, Point3::new(15.0, 5.0, 5.0));
    let upper = flat_face(&solid, Vector3::Y, Point3::new(5.0, 10.0, 5.0));
    let reference = FaceReference::capture(&solid, lower).unwrap();
    let mut transaction = document.transaction("Replace face");

    let replace = transaction.add_feature(
        "Replace face 1",
        FeatureKind::ReplaceFace(ReplaceFace {
            body: base,
            faces: vec![reference.clone()],
            target: Some(PlaneReference::Face(
                FaceAttachment::capture(base, &solid, upper).unwrap().0,
            )),
        }),
    );

    document.apply(transaction.finish()).unwrap();

    let evaluation = evaluate(&document, &mut engine);

    assert!(matches!(
        evaluation.feature(replace).unwrap().state,
        FeatureState::UpToDate
    ));

    assert_volume(&evaluation, base, 20.0 * 10.0 * 10.0);

    let level = evaluation.body(base).unwrap();

    assert_eq!(level.faces().count(), 6);
    assert!(reference.resolve(level).is_ok());
}

fn drum(
    transaction: &mut TransactionBuilder<'_>,
    name: &str,
    center: Point2,
    radius: f64,
) -> FeatureId {
    drum_on(transaction, name, Plane::XY, center, radius)
}

fn drum_on(
    transaction: &mut TransactionBuilder<'_>,
    name: &str,
    plane: Plane,
    center: Point2,
    radius: f64,
) -> FeatureId {
    let mut sketch = Sketch::new(plane);

    sketch.add_circle(center, radius);
    extruded(transaction, name, sketch, "10 mm")
}

fn round_wall(solid: &Solid) -> FaceId {
    solid
        .faces()
        .find(|(_, face)| matches!(face.surface(), Surface::Cylinder(_)))
        .map(|(id, _)| id)
        .unwrap()
}

#[test]
fn a_round_face_follows_a_cylinder_of_another_body_on_or_beside_its_axis_and_refuses_a_square_one()
{
    let mut document = Document::default();

    let mut transaction = document.transaction("Build");

    let inner = drum(&mut transaction, "Inner", Point2::ZERO, 5.0);
    let outer = drum(&mut transaction, "Outer", Point2::ZERO, 7.0);
    let aside = drum(&mut transaction, "Aside", Point2::new(40.0, 0.0), 9.0);
    let across = drum_on(
        &mut transaction,
        "Across",
        Plane::XZ,
        Point2::new(-40.0, 20.0),
        4.0,
    );

    document.apply(transaction.finish()).unwrap();

    let mut engine = Recompute::default();

    let evaluation = evaluate(&document, &mut engine);
    let solid = evaluation.body(inner).unwrap().clone();
    let wall = round_wall(&solid);
    let attachment = |body: FeatureId| {
        let shape = evaluation.body(body).unwrap();
        PlaneReference::Face(FaceAttachment {
            body,
            face: FaceReference::capture(shape, round_wall(shape)).unwrap(),
        })
    };
    let onto_outer = attachment(outer);
    let onto_aside = attachment(aside);
    let onto_across = attachment(across);
    let top = flat_face(&solid, Vector3::Z, Point3::new(0.0, 0.0, 10.0));

    let mut transaction = document.transaction("Replace face");

    let replace = transaction.add_feature(
        "Replace face 1",
        FeatureKind::ReplaceFace(ReplaceFace {
            body: inner,
            faces: vec![FaceReference::capture(&solid, wall).unwrap()],
            target: Some(onto_outer),
        }),
    );

    document.apply(transaction.finish()).unwrap();

    let evaluation = evaluate(&document, &mut engine);

    assert_volume(&evaluation, inner, PI * 49.0 * 10.0);

    let definition = |faces: Vec<FaceReference>, target: PlaneReference| {
        Transaction::single(
            "Edit",
            Edit::SetFeatureKind {
                id: replace,
                kind: FeatureKind::ReplaceFace(ReplaceFace {
                    body: inner,
                    faces,
                    target: Some(target),
                }),
            },
        )
    };
    let chosen = FaceReference::capture(&solid, wall).unwrap();

    document
        .apply(definition(vec![chosen.clone()], onto_aside.clone()))
        .unwrap();

    let evaluation = evaluate(&document, &mut engine);
    let moved = evaluation.body(inner).unwrap();

    assert_volume(&evaluation, inner, PI * 81.0 * 10.0);

    assert!(chosen.resolve(moved).is_ok());

    document
        .apply(definition(vec![chosen], onto_across))
        .unwrap();

    let evaluation = evaluate(&document, &mut engine);
    let error = failure(&evaluation, replace);

    assert!(
        error.reason().contains("cannot reach"),
        "{}",
        error.reason()
    );
    assert!(error.reason().contains("parallel"), "{}", error.reason());

    let flat = FaceReference::capture(&solid, top).unwrap();

    document.apply(definition(vec![flat], onto_aside)).unwrap();

    let evaluation = evaluate(&document, &mut engine);
    let error = failure(&evaluation, replace);

    assert!(error.reason().contains("is flat"), "{}", error.reason());
}

fn primitive(
    transaction: &mut TransactionBuilder<'_>,
    name: &str,
    shape: PrimitiveShape,
    x: f64,
) -> FeatureId {
    transaction.add_feature(
        name,
        FeatureKind::Primitive(Primitive {
            shape,
            plane: PlaneReference::Principal(PrincipalPlane::Xy),
            at: [text(&format!("{x} mm")), text("0 mm")],
            anchor: PrimitiveAnchor::BaseCentre,
            reversed: false,
            operation: BodyOperation::NewBody,
        }),
    )
}

fn curved_face(solid: &Solid) -> FaceId {
    solid
        .faces()
        .find(|(_, face)| !matches!(face.surface(), Surface::Plane(_)))
        .map(|(id, _)| id)
        .unwrap()
}

struct Replaced {
    evaluation: Evaluation,
    body: FeatureId,
    replace: FeatureId,
}

fn replaced_onto(shape: PrimitiveShape, target: PrimitiveShape, target_x: f64) -> Replaced {
    let mut document = Document::default();

    let mut transaction = document.transaction("Build");

    let body = primitive(&mut transaction, "Body", shape, 0.0);
    let onto = primitive(&mut transaction, "Target", target, target_x);

    document.apply(transaction.finish()).unwrap();

    let mut engine = Recompute::default();

    let evaluation = evaluate(&document, &mut engine);
    let solid = evaluation.body(body).unwrap();
    let shape = evaluation.body(onto).unwrap();
    let chosen = FaceReference::capture(solid, curved_face(solid)).unwrap();
    let target = PlaneReference::Face(FaceAttachment {
        body: onto,
        face: FaceReference::capture(shape, curved_face(shape)).unwrap(),
    });

    let mut transaction = document.transaction("Replace face");

    let replace = transaction.add_feature(
        "Replace face 1",
        FeatureKind::ReplaceFace(ReplaceFace {
            body,
            faces: vec![chosen],
            target: Some(target),
        }),
    );

    document.apply(transaction.finish()).unwrap();
    Replaced {
        evaluation: evaluate(&document, &mut engine),
        body,
        replace,
    }
}

#[test]
fn a_sphere_follows_a_sphere_of_another_body_elsewhere_and_takes_its_size() {
    let replaced = replaced_onto(
        PrimitiveShape::Sphere {
            diameter: text("10 mm"),
        },
        PrimitiveShape::Sphere {
            diameter: text("14 mm"),
        },
        30.0,
    );

    assert_eq!(replaced.evaluation.failed_count(), 0);

    assert_volume(&replaced.evaluation, replaced.body, 4.0 / 3.0 * PI * 343.0);
}

#[test]
fn a_torus_follows_a_torus_of_its_ring_elsewhere_and_takes_its_tube_but_refuses_another_ring() {
    let thicker = replaced_onto(
        PrimitiveShape::Torus {
            diameter: text("20 mm"),
            tube: text("4 mm"),
        },
        PrimitiveShape::Torus {
            diameter: text("20 mm"),
            tube: text("6 mm"),
        },
        40.0,
    );

    assert_eq!(thicker.evaluation.failed_count(), 0);

    assert_volume(
        &thicker.evaluation,
        thicker.body,
        2.0 * PI * PI * 10.0 * 9.0,
    );

    let wider = replaced_onto(
        PrimitiveShape::Torus {
            diameter: text("20 mm"),
            tube: text("4 mm"),
        },
        PrimitiveShape::Torus {
            diameter: text("26 mm"),
            tube: text("4 mm"),
        },
        40.0,
    );
    let error = failure(&wider.evaluation, wider.replace);

    assert!(
        error.reason().contains("different radii"),
        "{}",
        error.reason()
    );
    assert!(error.remedy().contains("same radius"), "{}", error.remedy());
}

#[test]
fn a_cone_follows_a_cone_of_its_angle_on_a_parallel_axis() {
    let replaced = replaced_onto(
        PrimitiveShape::Cone {
            bottom: text("10 mm"),
            top: text("6 mm"),
            height: text("10 mm"),
        },
        PrimitiveShape::Cone {
            bottom: text("14 mm"),
            top: text("10 mm"),
            height: text("10 mm"),
        },
        40.0,
    );

    assert_eq!(replaced.evaluation.failed_count(), 0);

    assert_volume(
        &replaced.evaluation,
        replaced.body,
        PI * 10.0 / 3.0 * (49.0 + 35.0 + 25.0),
    );
}

#[test]
fn a_cylinder_takes_the_taper_of_a_cone_on_its_axis_or_beside_it() {
    let frustum = PI * 10.0 / 3.0 * (36.0 + 24.0 + 16.0);

    for target_x in [0.0, 30.0] {
        let tapered = replaced_onto(
            PrimitiveShape::Cylinder {
                diameter: text("10 mm"),
                height: text("10 mm"),
            },
            PrimitiveShape::Cone {
                bottom: text("12 mm"),
                top: text("8 mm"),
                height: text("10 mm"),
            },
            target_x,
        );

        assert_eq!(tapered.evaluation.failed_count(), 0, "{target_x}");

        assert_volume(&tapered.evaluation, tapered.body, frustum);
    }
}

#[test]
fn a_cone_follows_a_cylinder_or_a_cone_of_another_angle_beside_its_axis() {
    let cone = || PrimitiveShape::Cone {
        bottom: text("10 mm"),
        top: text("6 mm"),
        height: text("10 mm"),
    };

    let steeper = replaced_onto(
        cone(),
        PrimitiveShape::Cone {
            bottom: text("14 mm"),
            top: text("6 mm"),
            height: text("10 mm"),
        },
        40.0,
    );
    let stood = replaced_onto(
        cone(),
        PrimitiveShape::Cylinder {
            diameter: text("8 mm"),
            height: text("10 mm"),
        },
        -25.0,
    );

    assert_eq!(steeper.evaluation.failed_count(), 0);
    assert_eq!(stood.evaluation.failed_count(), 0);

    assert_volume(
        &steeper.evaluation,
        steeper.body,
        PI * 10.0 / 3.0 * (49.0 + 21.0 + 9.0),
    );
    assert_volume(&stood.evaluation, stood.body, PI * 16.0 * 10.0);
}
