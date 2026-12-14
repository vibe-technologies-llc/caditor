use std::f64::consts::PI;

use caditor_expression::{Expression, Unit};
use caditor_geometry::{Plane, Point2, Point3, Vector3};
use caditor_kernel::SamplingTolerance;
use caditor_sketch::{EntityId, Sketch};

use crate::*;

const HEIGHT: f64 = 3.0;
const WALL: f64 = 50.0;
const POST_RADIUS: f64 = 1.5;
const POST_CENTRE: f64 = 3.0;
const POST_HEIGHT: f64 = 5.0;
const SIMPSON_STEPS: usize = 400;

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

fn degrees(value: f64) -> Expression {
    Expression::Measure(value, Unit::Degree)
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

fn extrusion(sketch: FeatureId, height: f64) -> FeatureKind {
    FeatureKind::Solid(SolidFeature::Extrude(Extrude {
        sketch,
        regions: RegionChoice::All,
        extent: ExtrudeExtent::one_side(millimetres(height), false),
        operation: BodyOperation::NewBody,
        start: None,
        other_bodies: Vec::new(),
        taper: None,
        wall: None,
        direction: None,
    }))
}

fn turning(section: FeatureId, extent: RevolveExtent, operation: BodyOperation) -> FeatureKind {
    FeatureKind::Solid(SolidFeature::Revolve(Revolve {
        sketch: section,
        regions: RegionChoice::All,
        axis: RevolveAxis::Sketch(EntityId::VERTICAL_AXIS),
        extent,
        operation,
        start: None,
        other_bodies: Vec::new(),
        side: None,
        wall: None,
    }))
}

fn close_to(found: f64, expected: f64) {
    assert!(
        (found - expected).abs() < 2e-3 * expected,
        "{found} {expected}"
    );
}

fn beside_the_axis(radius: f64, from: f64) -> f64 {
    let at = |x: f64| {
        x / 2.0 * (radius * radius - x * x).sqrt() + radius * radius / 2.0 * (x / radius).asin()
    };
    at(radius) - at(from)
}

fn past_the_wall() -> f64 {
    beside_the_axis(4.0, 0.5) - beside_the_axis(2.0, 0.5)
}

fn half_annulus() -> f64 {
    PI * (16.0 - 4.0) / 2.0
}

fn post_half_angle(radius: f64) -> f64 {
    ((radius * radius + POST_CENTRE * POST_CENTRE - POST_RADIUS * POST_RADIUS)
        / (2.0 * POST_CENTRE * radius))
        .acos()
}

fn across_the_annulus(of: impl Fn(f64) -> f64) -> f64 {
    let step = 2.0 / SIMPSON_STEPS as f64;
    let sample = |index: usize| {
        let radius = 2.0 + step * index as f64;
        let weight = match index {
            0 => 1.0,
            last if last == SIMPSON_STEPS => 1.0,
            odd if odd % 2 == 1 => 4.0,
            _ => 2.0,
        };
        weight * radius * of(radius)
    };
    (0..=SIMPSON_STEPS).map(sample).sum::<f64>() * step / 3.0
}

fn through_the_post() -> f64 {
    HEIGHT * across_the_annulus(|radius| PI + post_half_angle(radius))
}

fn within_the_post() -> f64 {
    HEIGHT * across_the_annulus(|radius| 2.0 * post_half_angle(radius))
}

fn strip_within_the_wall() -> f64 {
    HEIGHT * (half_annulus() - 2.0 * past_the_wall())
}

fn post_volume() -> f64 {
    PI * POST_RADIUS * POST_RADIUS * POST_HEIGHT
}

struct Scene {
    document: Document,
    section: FeatureId,
    wall: FeatureId,
    post: FeatureId,
}

fn scene() -> Scene {
    let mut document = Document::default();

    let section = add(
        &mut document,
        "Section",
        FeatureKind::from(rectangle(Plane::XZ, (2.0, 0.0), (4.0, HEIGHT))),
    );
    let wall_sketch = add(
        &mut document,
        "Wall sketch",
        FeatureKind::from(rectangle(at(-1.0), (-0.5, 0.0), (0.5, 10.0))),
    );
    let wall = add(&mut document, "Wall", extrusion(wall_sketch, 5.0));
    let mut post_outline = Sketch::new(at(-1.0));

    post_outline.add_circle(Point2::new(-POST_CENTRE, 0.0), POST_RADIUS);

    let post_sketch = add(
        &mut document,
        "Post sketch",
        FeatureKind::from(post_outline),
    );
    let post = add(&mut document, "Post", extrusion(post_sketch, POST_HEIGHT));
    Scene {
        document,
        section,
        wall,
        post,
    }
}

#[test]
fn a_revolve_turns_until_its_profile_leaves_a_body_with_a_flat_or_curved_far_side() {
    let mut model = scene();

    let through_wall = add(
        &mut model.document,
        "Through the wall",
        turning(
            model.section,
            RevolveExtent::up_to_body(model.wall, false),
            BodyOperation::NewBody,
        ),
    );
    let reversed = add(
        &mut model.document,
        "Through the wall reversed",
        turning(
            model.section,
            RevolveExtent::up_to_body(model.wall, true),
            BodyOperation::NewBody,
        ),
    );
    let through_post = add(
        &mut model.document,
        "Through the post",
        turning(
            model.section,
            RevolveExtent::up_to_body(model.post, false),
            BodyOperation::NewBody,
        ),
    );

    let evaluation = evaluate(&model.document);

    for feature in [through_wall, reversed, through_post] {
        up_to_date(&evaluation, feature);
    }

    close_to(
        volume(&evaluation, through_wall),
        HEIGHT * (half_annulus() - past_the_wall()),
    );
    close_to(
        volume(&evaluation, reversed),
        HEIGHT * (2.0 * half_annulus() - past_the_wall()),
    );
    close_to(volume(&evaluation, through_post), through_the_post());
}

#[test]
fn a_join_and_a_cut_turn_through_a_body_to_where_the_profile_leaves_it() {
    let mut joining = scene();
    let mut cutting = scene();

    let joined = add(
        &mut joining.document,
        "Joined",
        turning(
            joining.section,
            RevolveExtent::up_to_body(joining.post, false),
            BodyOperation::Add(joining.wall),
        ),
    );
    let cut = add(
        &mut cutting.document,
        "Cut",
        turning(
            cutting.section,
            RevolveExtent::up_to_body(cutting.wall, true),
            BodyOperation::Remove(cutting.post),
        ),
    );

    let joined_evaluation = evaluate(&joining.document);
    let cut_evaluation = evaluate(&cutting.document);

    up_to_date(&joined_evaluation, joined);
    up_to_date(&cut_evaluation, cut);
    close_to(
        volume(&joined_evaluation, joining.wall),
        WALL + through_the_post() - strip_within_the_wall(),
    );
    close_to(
        volume(&cut_evaluation, cutting.post),
        post_volume() - within_the_post(),
    );
}

#[test]
fn an_offset_turns_past_or_short_of_where_the_profile_leaves_the_body() {
    let mut model = scene();

    let offset = |model: &mut Scene, name: &str, angle: f64| {
        add(
            &mut model.document,
            name,
            turning(
                model.section,
                RevolveExtent::up_to_body(model.wall, false).with_offset(Some(degrees(angle))),
                BodyOperation::NewBody,
            ),
        )
    };
    let past = offset(&mut model, "Past", 10.0);
    let short = offset(&mut model, "Short", -10.0);

    let evaluation = evaluate(&model.document);

    let wedge = HEIGHT * (16.0 - 4.0) / 2.0 * 10.0_f64.to_radians();
    let through = HEIGHT * (half_annulus() - past_the_wall());

    close_to(volume(&evaluation, past), through + wedge);
    close_to(volume(&evaluation, short), through - wedge);
}

#[test]
fn a_body_the_profile_never_meets_passes_beside_or_ends_within_is_refused_in_words() {
    let mut model = scene();

    let lid_sketch = add(
        &mut model.document,
        "Lid sketch",
        FeatureKind::from(rectangle(at(10.0), (-5.0, -5.0), (5.0, 5.0))),
    );
    let lid = add(&mut model.document, "Lid", extrusion(lid_sketch, 2.0));
    let kerb_sketch = add(
        &mut model.document,
        "Kerb sketch",
        FeatureKind::from(rectangle(at(-1.0), (-0.5, 0.0), (0.5, 10.0))),
    );
    let kerb = add(&mut model.document, "Kerb", extrusion(kerb_sketch, 2.5));
    let block_sketch = add(
        &mut model.document,
        "Block sketch",
        FeatureKind::from(rectangle(at(-1.0), (1.0, -1.0), (5.0, 1.0))),
    );
    let block = add(&mut model.document, "Block", extrusion(block_sketch, 5.0));

    let refused = [("Missing", lid), ("Beside", kerb), ("Within", block)].map(|(name, body)| {
        add(
            &mut model.document,
            name,
            turning(
                model.section,
                RevolveExtent::up_to_body(body, false),
                BodyOperation::NewBody,
            ),
        )
    });

    let evaluation = evaluate(&model.document);

    let [missing, beside, within] = refused.map(|feature| failure(&evaluation, feature));

    assert_eq!(
        missing.reason(),
        "The profile of Section never meets the body of Lid as it turns, so there is nowhere for \
         it to leave that body."
    );
    assert_eq!(
        missing.remedy(),
        "Choose a body the profile turns into, or move the sketch or the axis."
    );
    assert_eq!(
        beside.reason(),
        "Part of the profile of Section turns past the body of Kerb without meeting it, so the \
         revolution has no end there past that body."
    );
    assert_eq!(
        within.reason(),
        "The profile of Section is still within the body of Block a full turn round, so it never \
         leaves that body for the last time."
    );
}

#[test]
fn a_body_made_after_the_revolve_cannot_be_turned_through_and_the_body_counts_as_used() {
    let mut model = scene();

    let ring = add(
        &mut model.document,
        "Ring",
        turning(model.section, RevolveExtent::Full, BodyOperation::NewBody),
    );
    let later_sketch = add(
        &mut model.document,
        "Later sketch",
        FeatureKind::from(rectangle(at(-1.0), (-0.5, -10.0), (0.5, 0.0))),
    );
    let later = add(&mut model.document, "Later", extrusion(later_sketch, 5.0));

    let running = |body| {
        Transaction::single(
            "Edit",
            Edit::SetFeatureKind {
                id: ring,
                kind: turning(
                    model.section,
                    RevolveExtent::up_to_body(body, false),
                    BodyOperation::NewBody,
                ),
            },
        )
    };

    assert!(model.document.apply(running(later)).is_err());

    model.document.apply(running(model.wall)).unwrap();

    let kind = &model.document.feature(ring).unwrap().kind;

    assert!(kind.bodies_used().contains(&model.wall));
}

#[test]
fn choosing_to_turn_up_to_a_body_is_one_undoable_change() {
    let mut model = scene();

    let ring = add(
        &mut model.document,
        "Ring",
        turning(model.section, RevolveExtent::Full, BodyOperation::NewBody),
    );
    let mut editor = Editor::new(model.document.clone());

    editor
        .apply(Transaction::single(
            "Up to body",
            Edit::SetFeatureKind {
                id: ring,
                kind: turning(
                    model.section,
                    RevolveExtent::up_to_body(model.wall, false),
                    BodyOperation::NewBody,
                ),
            },
        ))
        .unwrap();

    let through = evaluate(editor.document());

    close_to(
        volume(&through, ring),
        HEIGHT * (half_annulus() - past_the_wall()),
    );

    editor.undo().unwrap();

    let before = evaluate(editor.document());

    assert_eq!(*editor.document(), model.document);

    close_to(volume(&before, ring), HEIGHT * 2.0 * half_annulus());
}
