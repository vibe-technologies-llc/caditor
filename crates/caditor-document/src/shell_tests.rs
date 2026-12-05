use std::{sync::Arc, thread};

use caditor_expression::{Expression, ParameterId};
use caditor_geometry::{Plane, Point2, Point3, Vector3};
use caditor_kernel::{FaceName, FaceReference, SamplingTolerance, Solid, Surface};
use caditor_sketch::Sketch;

use crate::{
    recompute::FeatureResult,
    shell::{ShellCause, ShellRecipe},
    solid::SolidResult,
    *,
};

fn rectangle(min: (f64, f64), max: (f64, f64)) -> Sketch {
    let mut sketch = Sketch::new(Plane::XY);
    let corners = [
        Point2::new(min.0, min.1),
        Point2::new(max.0, min.1),
        Point2::new(max.0, max.1),
        Point2::new(min.0, max.1),
    ];

    for index in 0..4 {
        sketch.add_line(corners[index], corners[(index + 1) % 4]);
    }
    sketch
}

fn evaluate(document: &Document, engine: &mut Recompute) -> Evaluation {
    engine.run(document, &ModelEvaluator, &CancelToken::never(), &|_, _| {})
}

fn volume(evaluation: &Evaluation, body: FeatureId) -> f64 {
    evaluation
        .body(body)
        .unwrap()
        .tessellate(&SamplingTolerance::new(1e-3, 0.05).unwrap())
        .unwrap()
        .mass_properties()
        .volume
}

fn face_towards(solid: &Solid, normal: Vector3) -> FaceReference {
    let (id, _) = solid
        .faces()
        .find(|(_, face)| match face.surface() {
            Surface::Plane(plane) => plane.frame().normal() * face.sense().sign() == normal,
            _ => false,
        })
        .unwrap();
    FaceReference::capture(solid, id).unwrap()
}

fn top_face(solid: &Solid) -> FaceReference {
    face_towards(solid, Vector3::Z)
}

fn failure(evaluation: &Evaluation, feature: FeatureId) -> FeatureError {
    match &evaluation.feature(feature).unwrap().state {
        FeatureState::Failed(error) => error.clone(),
        other => panic!("expected a failure, found {other:?}"),
    }
}

struct Model {
    document: Document,
    engine: Recompute,
    height: ParameterId,
    wall: ParameterId,
    base: FeatureId,
    shell: FeatureId,
}

fn model() -> Model {
    let mut document = Document::default();

    let mut transaction = document.transaction("Build");

    let height = transaction.add_parameter("height", transaction.parse("4 mm").unwrap());
    let wall = transaction.add_parameter("wall", transaction.parse("1 mm").unwrap());
    let outline = transaction.add_feature(
        "Outline",
        FeatureKind::from(rectangle((0.0, 0.0), (10.0, 8.0))),
    );

    let base = transaction.add_feature(
        "Base",
        FeatureKind::Solid(SolidFeature::Extrude(Extrude {
            sketch: outline,
            regions: RegionChoice::All,
            extent: ExtrudeExtent::one_side(Expression::Parameter(height), false),
            operation: BodyOperation::NewBody,
            start: None,
            other_bodies: Vec::new(),
            taper: None,
            wall: None,
            direction: None,
        })),
    );

    document.apply(transaction.finish()).unwrap();

    let mut engine = Recompute::default();

    let evaluation = evaluate(&document, &mut engine);
    let open = vec![top_face(evaluation.body(base).unwrap())];
    let mut transaction = document.transaction("Shell");

    let shell = transaction.add_feature(
        "Shell 1",
        FeatureKind::Shell(Shell {
            body: base,
            open,
            thickness: Expression::Parameter(wall),
            side: ShellSide::Inside,
            faces: Vec::new(),
        }),
    );

    document.apply(transaction.finish()).unwrap();
    Model {
        document,
        engine,
        height,
        wall,
        base,
        shell,
    }
}

fn set(model: &mut Model, parameter: ParameterId, text: &str) {
    let expression = model.document.parse(text).unwrap();

    model
        .document
        .apply(Transaction::single(
            "Edit",
            Edit::SetParameterExpression {
                id: parameter,
                expression,
            },
        ))
        .unwrap();
}

fn set_shell(model: &mut Model, change: impl FnOnce(&mut Shell)) -> Result<(), EditError> {
    let mut definition = model
        .document
        .feature(model.shell)
        .unwrap()
        .kind
        .shell()
        .unwrap()
        .clone();

    change(&mut definition);
    model
        .document
        .apply(Transaction::single(
            "Edit",
            Edit::SetFeatureKind {
                id: model.shell,
                kind: FeatureKind::Shell(definition),
            },
        ))
        .map(|_| ())
}

fn assert_volume(evaluation: &Evaluation, body: FeatureId, expected: f64) {
    let found = volume(evaluation, body);

    assert!(
        (found - expected).abs() < 0.01 * expected,
        "volume {found} instead of {expected}"
    );
}

#[test]
fn a_shell_hollows_its_body_and_follows_upstream_edits() {
    let mut model = model();

    let evaluation = evaluate(&model.document, &mut model.engine);

    assert_eq!(evaluation.failed_count(), 0);
    assert_eq!(
        evaluation.bodies().collect::<Vec<_>>(),
        vec![(model.base, model.shell)]
    );

    assert_volume(&evaluation, model.base, 320.0 - 8.0 * 6.0 * 3.0);

    assert!(evaluation.body_before(model.shell).is_some());

    let id = model.height;

    set(&mut model, id, "2 mm");

    let id = model.wall;

    set(&mut model, id, "1.5 mm");

    let evaluation = evaluate(&model.document, &mut model.engine);

    assert_eq!(evaluation.failed_count(), 0);

    assert_volume(&evaluation, model.base, 160.0 - 7.0 * 5.0 * 0.5);

    set_shell(&mut model, |shell| shell.open.clear()).unwrap();

    let id = model.height;

    set(&mut model, id, "4 mm");

    let id = model.wall;

    set(&mut model, id, "1 mm");

    let evaluation = evaluate(&model.document, &mut model.engine);

    assert_eq!(evaluation.failed_count(), 0);

    assert_volume(&evaluation, model.base, 320.0 - 8.0 * 6.0 * 2.0);
}

#[test]
fn shell_errors_name_the_problem_and_the_fix() {
    let mut model = model();

    let id = model.wall;

    set(&mut model, id, "0 mm");

    let evaluation = evaluate(&model.document, &mut model.engine);
    let error = failure(&evaluation, model.shell);

    assert_eq!(error.reason(), "The thickness must be more than zero.");
    assert_eq!(error.fix, Some(FixTarget::Feature(model.shell)));

    set(&mut model, id, "30 deg");

    let evaluation = evaluate(&model.document, &mut model.engine);
    let error = failure(&evaluation, model.shell);

    assert_eq!(
        error.remedy(),
        "Edit the thickness so it gives a length, such as 2 mm."
    );

    set(&mut model, id, "4.5 mm");

    let evaluation = evaluate(&model.document, &mut model.engine);
    let error = failure(&evaluation, model.shell);

    assert_eq!(
        error.reason(),
        "The wall along the edge between Base side from Line 11 and Base start face shrinks to \
         nothing at this thickness."
    );
    assert_eq!(error.remedy(), "Enter a smaller thickness.");
    assert!(evaluation.body(model.base).is_some());

    set(&mut model, id, "1 mm");
    set_shell(&mut model, |shell| {
        shell
            .open
            .push(FaceReference::new(FaceName::from_digest(7), None, []));
    })
    .unwrap();

    let evaluation = evaluate(&model.document, &mut model.engine);
    let error = failure(&evaluation, model.shell);

    assert_eq!(
        error.reason(),
        "A face to open is no longer part of the body of Base."
    );
}

#[test]
fn a_shell_stays_a_shell_and_keeps_its_body_in_use() {
    let mut model = model();
    let sketch = FeatureKind::from(rectangle((0.0, 0.0), (1.0, 1.0)));

    assert!(matches!(
        model.document.apply(Transaction::single(
            "Change",
            Edit::SetFeatureKind {
                id: model.shell,
                kind: sketch
            }
        )),
        Err(EditError::KindChange(_))
    ));
    assert!(
        model
            .document
            .dependents_of(&[model.base])
            .contains(&model.shell)
    );
}

fn gable(plane: Plane, shoulder: f64) -> Sketch {
    let mut sketch = Sketch::new(plane);
    let corners = [
        (0.0, 0.0),
        (10.0, 0.0),
        (10.0, shoulder),
        (5.0, 9.0),
        (0.0, shoulder),
    ]
    .map(|(x, y)| Point2::new(x, y));

    for index in 0..corners.len() {
        sketch.add_line(corners[index], corners[(index + 1) % corners.len()]);
    }
    sketch
}

#[test]
fn crossing_gables_shell_with_the_lower_ridge_stopping_on_the_higher_roof() {
    let mut document = Document::default();

    let mut transaction = document.transaction("Build");
    let extrude = |sketch: FeatureId, operation: BodyOperation, length: Expression| {
        FeatureKind::Solid(SolidFeature::Extrude(Extrude {
            sketch,
            regions: RegionChoice::All,
            extent: ExtrudeExtent::one_side(length, false),
            operation,
            start: None,
            other_bodies: Vec::new(),
            taper: None,
            wall: None,
            direction: None,
        }))
    };
    let length = transaction.parse("20 mm").unwrap();
    let hall_plane = Plane::from_frame(Point3::new(0.0, 15.0, 0.0), Vector3::NEG_Y, Vector3::X);
    let wing_plane = Plane::from_frame(Point3::new(-5.0, 0.0, 0.0), Vector3::X, Vector3::Y);

    let hall_sketch = transaction.add_feature(
        "Hall outline",
        FeatureKind::from(gable(hall_plane.unwrap(), 6.0)),
    );
    let wing_sketch = transaction.add_feature(
        "Wing outline",
        FeatureKind::from(gable(wing_plane.unwrap(), 5.0)),
    );
    let hall = transaction.add_feature(
        "Hall",
        extrude(hall_sketch, BodyOperation::NewBody, length.clone()),
    );

    transaction.add_feature(
        "Wing",
        extrude(wing_sketch, BodyOperation::Add(hall), length),
    );
    document.apply(transaction.finish()).unwrap();

    let mut engine = Recompute::default();

    let evaluation = evaluate(&document, &mut engine);
    let solid = volume(&evaluation, hall);
    let body = evaluation.body(hall).unwrap();
    let (floor, _) = body
        .faces()
        .find(|(_, face)| match face.surface() {
            Surface::Plane(plane) => plane.frame().normal() * face.sense().sign() == Vector3::NEG_Z,
            _ => false,
        })
        .unwrap();

    let mut transaction = document.transaction("Shell");

    let thickness = transaction.parse("0.5 mm").unwrap();
    let shell = transaction.add_feature(
        "Shell 1",
        FeatureKind::Shell(Shell {
            body: hall,
            open: vec![FaceReference::capture(body, floor).unwrap()],
            thickness,
            side: ShellSide::Inside,
            faces: Vec::new(),
        }),
    );

    document.apply(transaction.finish()).unwrap();

    let shelled = evaluate(&document, &mut engine);
    let walls = volume(&shelled, hall);

    assert_eq!(shelled.failed_count(), 0);
    assert!(matches!(
        shelled.feature(shell).unwrap().state,
        FeatureState::UpToDate
    ));
    assert!(walls > 0.0 && walls < solid);
}

#[test]
fn a_corner_whose_walls_cannot_meet_names_the_body_and_corner_and_asks_to_change_the_thickness() {
    let cause = ShellCause::Corner {
        body: "Hall".to_owned(),
        corner: "the corner where Hall side from Line 8 and Wing side from Line 11 meet".to_owned(),
    };

    assert_eq!(
        cause.reason(),
        "The walls of the body of Hall cannot meet at the corner where Hall side from Line 8 and \
         Wing side from Line 11 meet."
    );
    assert_eq!(
        cause.remedy(),
        "Change the thickness, or open one of the faces at that corner."
    );
}

#[test]
fn walls_grow_outside_or_both_ways_and_faces_keep_their_own_thickness() {
    let mut model = model();

    let evaluation = evaluate(&model.document, &mut model.engine);
    let bottom = face_towards(evaluation.body(model.base).unwrap(), Vector3::NEG_Z);
    let floor = model.document.parse("2 * wall").unwrap();

    set_shell(&mut model, |shell| shell.side = ShellSide::Outside).unwrap();

    let outside = evaluate(&model.document, &mut model.engine);

    assert_eq!(outside.failed_count(), 0);

    assert_volume(&outside, model.base, 12.0 * 10.0 * 5.0 - 320.0);

    set_shell(&mut model, |shell| shell.side = ShellSide::BothSides).unwrap();

    let both = evaluate(&model.document, &mut model.engine);

    assert_volume(&both, model.base, 11.0 * 9.0 * 4.5 - 9.0 * 7.0 * 3.5);

    set_shell(&mut model, |shell| {
        shell.side = ShellSide::Inside;
        shell.faces.push(FaceThickness {
            face: bottom.clone(),
            thickness: floor,
        });
    })
    .unwrap();

    let thick_floor = evaluate(&model.document, &mut model.engine);

    assert_eq!(thick_floor.failed_count(), 0);

    assert_volume(&thick_floor, model.base, 320.0 - 8.0 * 6.0 * 2.0);

    assert!(
        model
            .document
            .feature(model.shell)
            .unwrap()
            .kind
            .uses_parameter(model.wall)
    );

    let id = model.wall;

    set(&mut model, id, "0.5 mm");

    let thinner = evaluate(&model.document, &mut model.engine);

    assert_volume(&thinner, model.base, 320.0 - 9.0 * 7.0 * 3.0);
}

#[test]
fn a_face_s_own_thickness_fails_in_words_naming_the_face() {
    let mut model = model();

    let evaluation = evaluate(&model.document, &mut model.engine);
    let solid = evaluation.body(model.base).unwrap();
    let top = top_face(solid);
    let bottom = face_towards(solid, Vector3::NEG_Z);
    let zero = model.document.parse("0 mm").unwrap();
    let two = model.document.parse("2 mm").unwrap();

    set_shell(&mut model, |shell| {
        shell.faces.push(FaceThickness {
            face: bottom.clone(),
            thickness: zero,
        });
    })
    .unwrap();

    let evaluation = evaluate(&model.document, &mut model.engine);
    let error = failure(&evaluation, model.shell);

    assert_eq!(
        error.reason(),
        "The thickness of Base start face must be more than zero."
    );
    assert_eq!(
        error.remedy(),
        "Enter a thickness of Base start face above zero."
    );

    set_shell(&mut model, |shell| {
        shell.faces = vec![FaceThickness {
            face: top.clone(),
            thickness: two.clone(),
        }];
    })
    .unwrap();

    let evaluation = evaluate(&model.document, &mut model.engine);
    let error = failure(&evaluation, model.shell);

    assert_eq!(
        error.reason(),
        "Base end face is open, so it has no wall to give its own thickness."
    );
    assert_eq!(
        error.remedy(),
        "Remove its own thickness, or close the face again."
    );

    set_shell(&mut model, |shell| {
        shell.faces = vec![FaceThickness {
            face: FaceReference::new(FaceName::from_digest(7), None, []),
            thickness: two,
        }];
    })
    .unwrap();

    let evaluation = evaluate(&model.document, &mut model.engine);
    let error = failure(&evaluation, model.shell);

    assert_eq!(
        error.reason(),
        "Face given its own thickness is no longer part of the body of Base."
    );
}

const CHAIN_LINKS: usize = 20_000;
const SMALL_STACK: usize = 256 * 1024;

#[test]
fn a_long_chain_of_shells_is_dropped_on_a_small_stack() {
    let link = |before: Option<Arc<FeatureResult>>| {
        let before = before.unwrap_or_else(|| {
            Arc::new(FeatureResult::Solid(SolidResult::new(
                FeatureId::from_raw(1),
                Solid::default(),
            )))
        });
        let recipe = ShellRecipe {
            feature: FeatureId::from_raw(2),
            before,
            thickness: 1.0,
            side: caditor_kernel::ShellSide::Inside,
            open: Vec::new(),
            faces: Vec::new(),
        };

        Arc::new(FeatureResult::Solid(
            SolidResult::new(FeatureId::from_raw(1), Solid::default()).shelling(recipe),
        ))
    };

    thread::scope(|scope| {
        thread::Builder::new()
            .stack_size(SMALL_STACK)
            .spawn_scoped(scope, || {
                let chain = (0..CHAIN_LINKS).fold(None, |before, _| Some(link(before)));

                drop(chain);
            })
            .unwrap()
            .join()
            .unwrap();
    });
}
