use caditor_expression::{Expression, Unit};
use caditor_geometry::{Plane, Point2, Point3, Vector3};
use caditor_kernel::SamplingTolerance;
use caditor_sketch::Sketch;

use crate::*;

fn rectangle(plane: Plane, min: (f64, f64), max: (f64, f64)) -> Sketch {
    let mut sketch = Sketch::new(plane);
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

fn at(height: f64) -> Plane {
    Plane::from_frame(Point3::new(0.0, 0.0, height), Vector3::Z, Vector3::X).unwrap()
}

fn millimetres(value: f64) -> Expression {
    Expression::Measure(value, Unit::Millimetre)
}

fn evaluate(document: &Document) -> Evaluation {
    Recompute::default().run(document, &ModelEvaluator, &CancelToken::never(), &|_, _| {})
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

fn failure(evaluation: &Evaluation, feature: FeatureId) -> FeatureError {
    match &evaluation.feature(feature).unwrap().state {
        FeatureState::Failed(error) => error.clone(),
        other => panic!("expected a failure, found {other:?}"),
    }
}

fn up_to_date(evaluation: &Evaluation, feature: FeatureId) {
    match &evaluation.feature(feature).unwrap().state {
        FeatureState::UpToDate => {}
        other => panic!("expected the feature up to date, found {other:?}"),
    }
}

fn add(document: &mut Document, name: &str, kind: FeatureKind) -> FeatureId {
    let mut transaction = document.transaction(format!("Add {name}"));

    let feature = transaction.add_feature(name, kind);

    document.apply(transaction.finish()).unwrap();
    feature
}

fn extrusion(sketch: FeatureId, extent: ExtrudeExtent, operation: BodyOperation) -> FeatureKind {
    FeatureKind::Solid(SolidFeature::Extrude(Extrude {
        sketch,
        regions: RegionChoice::All,
        extent,
        operation,
        start: None,
        other_bodies: Vec::new(),
        taper: None,
        wall: None,
        direction: None,
    }))
}

fn one_side(end: ExtrudeEnd, reversed: bool) -> ExtrudeExtent {
    ExtrudeExtent::OneSide { end, reversed }
}

fn under_the_rod(width: f64) -> f64 {
    let half = width / 2.0;
    2.0 * (half / 2.0 * (25.0 - half * half).sqrt() + 12.5 * (half / 5.0).asin())
}

fn close_to(found: f64, expected: f64) {
    assert!(
        (found - expected).abs() < 2e-3 * expected,
        "{found} {expected}"
    );
}

struct Scene {
    document: Document,
    plate: FeatureId,
    rod: FeatureId,
    block: FeatureId,
}

fn scene(plate_thickness: f64) -> Scene {
    let mut document = Document::default();

    let plate_sketch = add(
        &mut document,
        "Plate sketch",
        FeatureKind::from(rectangle(Plane::XY, (-20.0, -20.0), (20.0, 20.0))),
    );
    let plate = add(
        &mut document,
        "Plate",
        extrusion(
            plate_sketch,
            ExtrudeExtent::one_side(millimetres(plate_thickness), false),
            BodyOperation::NewBody,
        ),
    );
    let across = Plane::from_frame(Point3::new(-10.0, 0.0, 20.0), Vector3::X, Vector3::Y).unwrap();
    let mut rod_outline = Sketch::new(across);

    rod_outline.add_circle(Point2::ZERO, 5.0);

    let rod_sketch = add(&mut document, "Rod sketch", FeatureKind::from(rod_outline));
    let rod = add(
        &mut document,
        "Rod",
        extrusion(
            rod_sketch,
            ExtrudeExtent::one_side(millimetres(20.0), false),
            BodyOperation::NewBody,
        ),
    );
    let block_sketch = add(
        &mut document,
        "Block sketch",
        FeatureKind::from(rectangle(at(10.0), (5.0, -3.0), (9.0, 3.0))),
    );
    let block = add(
        &mut document,
        "Block",
        extrusion(
            block_sketch,
            ExtrudeExtent::one_side(millimetres(6.0), false),
            BodyOperation::NewBody,
        ),
    );
    Scene {
        document,
        plate,
        rod,
        block,
    }
}

fn strip(document: &mut Document, name: &str, plane: Plane, x: (f64, f64)) -> FeatureId {
    add(
        document,
        name,
        FeatureKind::from(rectangle(plane, (x.0, -1.0), (x.1, 1.0))),
    )
}

#[test]
fn a_join_ends_where_the_profile_leaves_a_body_with_a_flat_or_curved_far_side() {
    let mut model = scene(2.0);

    let under_rod = strip(&mut model.document, "Strip sketch", at(2.0), (1.0, 2.0));
    let under_block = strip(&mut model.document, "Block strip", at(2.0), (6.0, 7.0));
    let through_rod = add(
        &mut model.document,
        "Through the rod",
        extrusion(
            under_rod,
            one_side(ExtrudeEnd::up_to_body(model.rod), false),
            BodyOperation::Add(model.plate),
        ),
    );
    let through_block = add(
        &mut model.document,
        "Through the block",
        extrusion(
            under_block,
            one_side(ExtrudeEnd::up_to_body(model.block), false),
            BodyOperation::Add(model.plate),
        ),
    );

    let evaluation = evaluate(&model.document);

    up_to_date(&evaluation, through_rod);
    up_to_date(&evaluation, through_block);
    close_to(
        volume(&evaluation, model.plate),
        3200.0 + 36.0 + under_the_rod(2.0) + 28.0,
    );
}

#[test]
fn a_cut_ends_where_the_profile_leaves_a_body_from_above() {
    let mut model = scene(30.0);

    let above = strip(&mut model.document, "Strip sketch", at(30.0), (1.0, 2.0));
    let cut = add(
        &mut model.document,
        "Cut",
        extrusion(
            above,
            one_side(ExtrudeEnd::up_to_body(model.rod), true),
            BodyOperation::Remove(model.plate),
        ),
    );

    let evaluation = evaluate(&model.document);

    up_to_date(&evaluation, cut);
    close_to(
        volume(&evaluation, model.plate),
        48_000.0 - 20.0 - under_the_rod(2.0),
    );
}

#[test]
fn each_side_of_a_new_body_ends_where_the_profile_leaves_its_own_body() {
    let mut model = scene(2.0);

    let middle = strip(&mut model.document, "Strip sketch", at(12.0), (6.0, 7.0));
    let post = add(
        &mut model.document,
        "Post",
        extrusion(
            middle,
            ExtrudeExtent::TwoSides {
                forward: ExtrudeEnd::up_to_body(model.rod),
                backward: ExtrudeEnd::up_to_body(model.plate),
            },
            BodyOperation::NewBody,
        ),
    );

    let evaluation = evaluate(&model.document);

    up_to_date(&evaluation, post);
    close_to(volume(&evaluation, post), 24.0 + 16.0 + under_the_rod(2.0));
}

#[test]
fn an_offset_ends_past_or_short_of_where_the_profile_leaves_the_body() {
    let mut model = scene(2.0);

    let under_rod = strip(&mut model.document, "Strip sketch", at(2.0), (1.0, 2.0));
    let past = add(
        &mut model.document,
        "Past",
        extrusion(
            under_rod,
            one_side(
                ExtrudeEnd::up_to_body(model.rod).with_offset(Some(millimetres(2.0))),
                false,
            ),
            BodyOperation::NewBody,
        ),
    );
    let short = add(
        &mut model.document,
        "Short",
        extrusion(
            under_rod,
            one_side(
                ExtrudeEnd::up_to_body(model.rod).with_offset(Some(millimetres(-3.0))),
                false,
            ),
            BodyOperation::NewBody,
        ),
    );

    let evaluation = evaluate(&model.document);

    close_to(volume(&evaluation, past), 36.0 + under_the_rod(2.0) + 4.0);
    close_to(volume(&evaluation, short), 36.0 + under_the_rod(2.0) - 6.0);
}

#[test]
fn a_body_the_profile_never_meets_passes_beside_or_lies_behind_is_refused_in_words() {
    let mut model = scene(2.0);

    let aside = strip(&mut model.document, "Strip sketch", at(2.0), (-30.0, -28.0));
    let wide = add(
        &mut model.document,
        "Wide sketch",
        FeatureKind::from(rectangle(at(2.0), (1.0, -8.0), (2.0, 8.0))),
    );
    let above = strip(&mut model.document, "High sketch", at(40.0), (1.0, 2.0));
    let under_rod = strip(&mut model.document, "Tapered sketch", at(2.0), (1.0, 2.0));
    let missing = add(
        &mut model.document,
        "Missing",
        extrusion(
            aside,
            one_side(ExtrudeEnd::up_to_body(model.rod), false),
            BodyOperation::NewBody,
        ),
    );
    let beside = add(
        &mut model.document,
        "Beside",
        extrusion(
            wide,
            one_side(ExtrudeEnd::up_to_body(model.rod), false),
            BodyOperation::NewBody,
        ),
    );
    let behind = add(
        &mut model.document,
        "Behind",
        extrusion(
            above,
            one_side(ExtrudeEnd::up_to_body(model.rod), false),
            BodyOperation::NewBody,
        ),
    );
    let FeatureKind::Solid(SolidFeature::Extrude(offset)) = extrusion(
        under_rod,
        one_side(
            ExtrudeEnd::up_to_body(model.rod).with_offset(Some(millimetres(1.0))),
            false,
        ),
        BodyOperation::NewBody,
    ) else {
        panic!("an extrusion");
    };
    let tapered = add(
        &mut model.document,
        "Tapered",
        FeatureKind::Solid(SolidFeature::Extrude(Extrude {
            taper: Some(Box::new(Expression::Measure(2.0, Unit::Degree))),
            ..offset
        })),
    );

    let evaluation = evaluate(&model.document);

    assert_eq!(
        failure(&evaluation, missing).reason(),
        "The profile of Strip sketch never meets the body of Rod ahead of the sketch, so there \
         is nowhere for it to leave that body."
    );
    assert_eq!(
        failure(&evaluation, missing).remedy(),
        "Turn Reversed on or off to go the other way, or choose a body the profile runs into."
    );
    assert_eq!(
        failure(&evaluation, beside).reason(),
        "Part of the profile of Wide sketch passes beside the body of Rod, so the extrusion has \
         no end there past that body."
    );
    assert_eq!(
        failure(&evaluation, behind).reason(),
        "The profile of High sketch never meets the body of Rod ahead of the sketch, so there \
         is nowhere for it to leave that body."
    );
    assert_eq!(
        failure(&evaluation, tapered).reason(),
        "The extrusion ends where its profile leaves the body of Rod, and with a taper it can \
         only end there without an offset."
    );
}

#[test]
fn a_body_made_after_the_extrusion_cannot_be_run_through_and_the_body_counts_as_used() {
    let mut model = scene(2.0);

    let under_rod = strip(&mut model.document, "Strip sketch", at(2.0), (1.0, 2.0));
    let post = add(
        &mut model.document,
        "Post",
        extrusion(
            under_rod,
            ExtrudeExtent::one_side(millimetres(5.0), false),
            BodyOperation::Add(model.plate),
        ),
    );
    let later_sketch = strip(&mut model.document, "Later sketch", at(50.0), (0.0, 3.0));
    let later = add(
        &mut model.document,
        "Later",
        extrusion(
            later_sketch,
            ExtrudeExtent::one_side(millimetres(5.0), false),
            BodyOperation::NewBody,
        ),
    );

    let running = |body| {
        Transaction::single(
            "Edit",
            Edit::SetFeatureKind {
                id: post,
                kind: extrusion(
                    under_rod,
                    one_side(ExtrudeEnd::up_to_body(body), false),
                    BodyOperation::Add(model.plate),
                ),
            },
        )
    };

    assert!(model.document.apply(running(later)).is_err());

    model.document.apply(running(model.rod)).unwrap();

    let kind = &model.document.feature(post).unwrap().kind;

    assert!(kind.bodies_used().contains(&model.rod));
}

#[test]
fn choosing_up_to_body_is_one_undoable_change() {
    let mut model = scene(2.0);

    let under_rod = strip(&mut model.document, "Strip sketch", at(2.0), (1.0, 2.0));
    let post = add(
        &mut model.document,
        "Post",
        extrusion(
            under_rod,
            ExtrudeExtent::one_side(millimetres(5.0), false),
            BodyOperation::Add(model.plate),
        ),
    );
    let mut editor = Editor::new(model.document.clone());

    editor
        .apply(Transaction::single(
            "Up to body",
            Edit::SetFeatureKind {
                id: post,
                kind: extrusion(
                    under_rod,
                    one_side(ExtrudeEnd::up_to_body(model.rod), false),
                    BodyOperation::Add(model.plate),
                ),
            },
        ))
        .unwrap();

    let through = evaluate(editor.document());

    close_to(
        volume(&through, model.plate),
        3200.0 + 36.0 + under_the_rod(2.0),
    );

    editor.undo().unwrap();

    let before = evaluate(editor.document());

    assert_eq!(*editor.document(), model.document);

    close_to(volume(&before, model.plate), 3200.0 + 10.0);
}
