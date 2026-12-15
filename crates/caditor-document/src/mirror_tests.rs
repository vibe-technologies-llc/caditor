use std::collections::BTreeSet;

use caditor_expression::Expression;
use caditor_geometry::{Point2, Point3, Vector3};
use caditor_kernel::{FaceId, FaceName, FaceReference, Solid, Surface};
use caditor_sketch::Sketch;

use crate::{
    combine_tests::{Pair, block, evaluate, pair, rectangle, volume},
    pattern_tests::{extrusion, failure, on_top, top},
    *,
};

const PLATE_VOLUME: f64 = 20.0 * 10.0 * 4.0;

fn mirrored(pair: &mut Pair, plane: PlaneReference, outcome: MirrorOutcome) -> FeatureId {
    let plate = pair.plate;
    let mut transaction = pair.document.transaction("Mirror");

    let feature = transaction.add_feature(
        "Mirror 1",
        FeatureKind::Mirror(Mirror {
            body: plate,
            more_bodies: Vec::new(),
            plane,
            outcome,
            mirrored: Vec::new(),
            faces: Vec::new(),
        }),
    );

    pair.document.apply(transaction.finish()).unwrap();
    feature
}

fn bounds(evaluation: &Evaluation, body: FeatureId) -> (Point3, Point3) {
    let bounds = evaluation.body(body).unwrap().bounding_box().unwrap();
    (bounds.min(), bounds.max())
}

fn near(found: Point3, expected: [f64; 3]) -> bool {
    (found - Point3::from_array(expected)).length() < 1e-6
}

fn face_names(evaluation: &Evaluation, body: FeatureId) -> BTreeSet<FaceName> {
    evaluation
        .body(body)
        .unwrap()
        .faces()
        .map(|(_, face)| face.name())
        .collect()
}

fn end_face(solid: &Solid, normal: Vector3) -> FaceId {
    solid
        .faces()
        .find(|(_, face)| match face.surface() {
            Surface::Plane(plane) => {
                (plane.frame().normal() * face.sense().sign()).distance(normal) < 1e-9
            }

            _ => false,
        })
        .map(|(id, _)| id)
        .unwrap()
}

#[test]
fn a_mirror_alone_puts_the_body_on_the_other_side_and_keeps_its_face_names() {
    let mut pair = pair();
    let mut engine = Recompute::default();

    let before = evaluate(&pair.document, &mut engine);
    let names = face_names(&before, pair.plate);

    mirrored(
        &mut pair,
        PlaneReference::Principal(PrincipalPlane::Yz),
        MirrorOutcome::Replace,
    );

    let after = evaluate(&pair.document, &mut engine);

    assert_eq!(after.failed_count(), 0);

    let (low, high) = bounds(&after, pair.plate);

    assert!(near(low, [-20.0, 0.0, 0.0]), "{low:?}");
    assert!(near(high, [0.0, 10.0, 4.0]), "{high:?}");
    assert!((volume(&after, pair.plate) - PLATE_VOLUME).abs() < 1e-6 * PLATE_VOLUME);
    assert_eq!(face_names(&after, pair.plate), names);
}

#[test]
fn keeping_the_original_joins_it_with_its_image_across_the_plane() {
    let mut pair = pair();
    let mut engine = Recompute::default();

    mirrored(
        &mut pair,
        PlaneReference::Principal(PrincipalPlane::Yz),
        MirrorOutcome::AddToBody,
    );

    let after = evaluate(&pair.document, &mut engine);

    assert_eq!(after.failed_count(), 0);

    let (low, high) = bounds(&after, pair.plate);

    assert!(near(low, [-20.0, 0.0, 0.0]), "{low:?}");
    assert!(near(high, [20.0, 10.0, 4.0]), "{high:?}");
    assert!((volume(&after, pair.plate) - 2.0 * PLATE_VOLUME).abs() < 1e-6 * PLATE_VOLUME);
}

#[test]
fn a_mirror_across_a_face_of_its_own_body_doubles_it_and_follows_the_face() {
    let mut pair = pair();
    let mut engine = Recompute::default();

    let before = evaluate(&pair.document, &mut engine);
    let plate = before.body(pair.plate).unwrap();
    let (attachment, _) =
        FaceAttachment::capture(pair.plate, plate, end_face(plate, Vector3::X)).unwrap();

    let mirror = mirrored(
        &mut pair,
        PlaneReference::Face(attachment),
        MirrorOutcome::AddToBody,
    );
    let after = evaluate(&pair.document, &mut engine);

    assert_eq!(after.failed_count(), 0);

    let (low, high) = bounds(&after, pair.plate);

    assert!(near(low, [0.0, 0.0, 0.0]), "{low:?}");
    assert!(near(high, [40.0, 10.0, 4.0]), "{high:?}");

    let feature = pair.document.feature(mirror).unwrap();

    assert!(feature.kind.dependencies().contains(&pair.plate));
    assert!(feature.kind.origin_features().contains(&pair.plate));
}

#[test]
fn a_mirror_across_a_datum_plane_apart_from_the_body_keeps_two_lumps_and_uses_the_datum() {
    let mut pair = pair();

    let mut transaction = pair.document.transaction("Datum");

    let datum = transaction.add_feature(
        "Plane 1",
        FeatureKind::Datum(Datum::Plane(DatumPlane {
            base: PlaneReference::Principal(PrincipalPlane::Yz),
            rotation: None,
            offset: transaction.parse("30 mm").unwrap(),
        })),
    );

    pair.document.apply(transaction.finish()).unwrap();

    let mirror = mirrored(
        &mut pair,
        PlaneReference::Datum(datum),
        MirrorOutcome::AddToBody,
    );
    let mut engine = Recompute::default();

    let after = evaluate(&pair.document, &mut engine);

    assert_eq!(after.failed_count(), 0);

    let (low, high) = bounds(&after, pair.plate);

    assert!(near(low, [0.0, 0.0, 0.0]), "{low:?}");
    assert!(near(high, [60.0, 10.0, 4.0]), "{high:?}");
    assert!((volume(&after, pair.plate) - 2.0 * PLATE_VOLUME).abs() < 1e-6 * PLATE_VOLUME);
    assert!(
        pair.document
            .feature(mirror)
            .unwrap()
            .kind
            .planes_used()
            .contains(&datum)
    );
    assert_eq!(pair.document.dependents_of(&[datum]), vec![mirror]);
}

#[test]
fn faces_of_the_image_are_described_as_the_mirror_image_of_the_original() {
    let mut pair = pair();
    let mut engine = Recompute::default();

    mirrored(
        &mut pair,
        PlaneReference::Principal(PrincipalPlane::Yz),
        MirrorOutcome::AddToBody,
    );

    let after = evaluate(&pair.document, &mut engine);
    let solid = after.body(pair.plate).unwrap();
    let image = end_face(solid, Vector3::NEG_X);

    let described = describe_origin(&pair.document, solid.face(image).unwrap().origin());

    assert_eq!(described, "Mirror 1 image of Plate side from Line 5");
}

#[test]
fn a_mirror_as_a_new_body_leaves_the_original_and_makes_a_body_of_the_image() {
    let mut pair = pair();
    let mut engine = Recompute::default();

    let before = evaluate(&pair.document, &mut engine);
    let names = face_names(&before, pair.plate);

    let mirror = mirrored(
        &mut pair,
        PlaneReference::Principal(PrincipalPlane::Yz),
        MirrorOutcome::NewBody,
    );
    let after = evaluate(&pair.document, &mut engine);

    let feature = pair.document.feature(mirror).unwrap();

    assert!(feature.makes_body());
    assert_eq!(feature.body(), Some(mirror));
    assert_eq!(after.failed_count(), 0);

    let (low, high) = bounds(&after, pair.plate);

    assert!(near(low, [0.0, 0.0, 0.0]), "{low:?}");
    assert!(near(high, [20.0, 10.0, 4.0]), "{high:?}");
    assert_eq!(face_names(&after, pair.plate), names);

    let (low, high) = bounds(&after, mirror);

    assert!(near(low, [-20.0, 0.0, 0.0]), "{low:?}");
    assert!(near(high, [0.0, 10.0, 4.0]), "{high:?}");
    assert!((volume(&after, mirror) - PLATE_VOLUME).abs() < 1e-6 * PLATE_VOLUME);
    assert_eq!(
        pair.document.bodies_standing(),
        vec![pair.plate, pair.peg, mirror]
    );
    assert_eq!(pair.document.dependents_of(&[pair.plate]), vec![mirror]);

    let image = after.body(mirror).unwrap();
    let face = end_face(image, Vector3::NEG_X);

    assert_eq!(
        describe_origin(&pair.document, image.face(face).unwrap().origin()),
        "Mirror 1 image of Plate side from Line 5"
    );
}

#[test]
fn a_mirror_switches_to_a_new_body_and_back_and_undo_restores_each() {
    let mut pair = pair();
    let mut engine = Recompute::default();
    let mirror = mirrored(
        &mut pair,
        PlaneReference::Principal(PrincipalPlane::Yz),
        MirrorOutcome::AddToBody,
    );

    let joined = pair.document.feature(mirror).unwrap().kind.clone();
    let FeatureKind::Mirror(apart) = joined.clone() else {
        panic!("the feature is a mirror");
    };

    let undo = pair
        .document
        .apply(Transaction::single(
            "New body",
            Edit::SetFeatureKind {
                id: mirror,
                kind: FeatureKind::Mirror(apart.with_outcome(MirrorOutcome::NewBody)),
            },
        ))
        .unwrap();
    let after = evaluate(&pair.document, &mut engine);

    assert!(pair.document.feature(mirror).unwrap().makes_body());
    assert!((volume(&after, pair.plate) - PLATE_VOLUME).abs() < 1e-6 * PLATE_VOLUME);
    assert!((volume(&after, mirror) - PLATE_VOLUME).abs() < 1e-6 * PLATE_VOLUME);

    pair.document.apply(undo).unwrap();

    let after = evaluate(&pair.document, &mut engine);

    assert_eq!(pair.document.feature(mirror).unwrap().kind, joined);
    assert!(!pair.document.feature(mirror).unwrap().makes_body());
    assert!((volume(&after, pair.plate) - 2.0 * PLATE_VOLUME).abs() < 1e-6 * PLATE_VOLUME);
    assert!(after.body(mirror).is_none());
}

#[test]
fn a_new_body_others_use_cannot_stop_being_one_and_mirrored_features_make_none() {
    let mut pair = pair();

    let mirror = mirrored(
        &mut pair,
        PlaneReference::Principal(PrincipalPlane::Yz),
        MirrorOutcome::NewBody,
    );
    let mut transaction = pair.document.transaction("Use");

    transaction.add_feature("Remove 1", FeatureKind::Remove(Remove { body: mirror }));
    pair.document.apply(transaction.finish()).unwrap();

    let FeatureKind::Mirror(image) = pair.document.feature(mirror).unwrap().kind.clone() else {
        panic!("the feature is a mirror");
    };

    let joining = pair.document.apply(Transaction::single(
        "Join",
        Edit::SetFeatureKind {
            id: mirror,
            kind: FeatureKind::Mirror(image.clone().with_outcome(MirrorOutcome::AddToBody)),
        },
    ));
    let mirroring_features = pair.document.apply(Transaction::single(
        "Mirror the peg",
        Edit::SetFeatureKind {
            id: mirror,
            kind: FeatureKind::Mirror(image.clone().mirroring(vec![pair.peg])),
        },
    ));

    assert!(matches!(joining, Err(EditError::BodyInUse { .. })));
    assert!(matches!(
        mirroring_features,
        Err(EditError::BodyInUse { .. })
    ));
    assert!(!image.mirroring(vec![pair.peg]).makes_body());
}

#[test]
fn a_mirror_across_an_axis_datum_is_refused() {
    let mut pair = pair();

    let mut transaction = pair.document.transaction("Axis");

    let axis = transaction.add_feature(
        "Axis 1",
        FeatureKind::Datum(Datum::Axis(DatumAxis::Along(AxisReference::Principal(
            PrincipalAxis::Z,
        )))),
    );

    pair.document.apply(transaction.finish()).unwrap();

    let mut transaction = pair.document.transaction("Mirror");

    transaction.add_feature(
        "Mirror 1",
        FeatureKind::Mirror(Mirror {
            body: pair.plate,
            more_bodies: Vec::new(),
            plane: PlaneReference::Datum(axis),
            outcome: MirrorOutcome::Replace,
            mirrored: Vec::new(),
            faces: Vec::new(),
        }),
    );

    assert_eq!(
        pair.document.apply(transaction.finish()),
        Err(EditError::NotAPlane("Axis 1".to_owned()))
    );
}

#[test]
fn a_mirror_changes_its_body_without_hiding_the_result_and_is_dependent_on_it() {
    let mut pair = pair();

    let mirror = mirrored(
        &mut pair,
        PlaneReference::Principal(PrincipalPlane::Xz),
        MirrorOutcome::AddToBody,
    );
    let feature = pair.document.feature(mirror).unwrap();

    assert!(!feature.kind.modifies_body());
    assert!(!feature.makes_body());
    assert_eq!(feature.body(), Some(pair.plate));
    assert_eq!(pair.document.dependents_of(&[pair.plate]), vec![mirror]);
}

struct Featured {
    document: Document,
    plate: FeatureId,
    hole: FeatureId,
    boss: FeatureId,
    mirror: FeatureId,
}

fn hole_of(points: FeatureId, plate: FeatureId, diameter: &str) -> FeatureKind {
    FeatureKind::Hole(Hole {
        sketch: points,
        body: plate,
        diameter: Expression::parse(diameter, &|_| None).unwrap(),
        depth: HoleDepth::ThroughAll,
        style: HoleStyle::Plain,
        reversed: false,
        shape: HoleShape::Round,
        standard: None,
        sizing: HoleSizing::Typed,
        bottom: HoleBottom::Flat,
        thread: TappedThread::default(),
    })
}

fn featured(mirrored: impl FnOnce(&Featured) -> Vec<FeatureId>) -> Featured {
    let mut document = Document::default();

    let mut transaction = document.transaction("Build");

    let outline = transaction.add_feature(
        "Outline",
        FeatureKind::from(rectangle((-30.0, 0.0), (30.0, 10.0))),
    );
    let plate =
        transaction.add_feature("Plate", extrusion(outline, "4 mm", BodyOperation::NewBody));
    let mut points = Sketch::new(top());

    points.add_point(Point2::new(-25.0, 5.0));

    let points = transaction.add_feature("Hole sketch", FeatureKind::from(points));
    let hole = transaction.add_feature("Hole 1", hole_of(points, plate, "2 mm"));
    let boss_outline = transaction.add_feature(
        "Boss outline",
        FeatureKind::from(on_top((-22.0, 2.0), (-18.0, 8.0))),
    );
    let boss = transaction.add_feature(
        "Boss",
        extrusion(boss_outline, "2 mm", BodyOperation::Add(plate)),
    );

    document.apply(transaction.finish()).unwrap();

    let mut featured = Featured {
        document,
        plate,
        hole,
        boss,
        mirror: FeatureId::from_raw(0),
    };

    let mirror = Mirror::new(plate, PlaneReference::Principal(PrincipalPlane::Yz))
        .mirroring(mirrored(&featured));
    let mut transaction = featured.document.transaction("Mirror");

    featured.mirror = transaction.add_feature("Mirror 1", FeatureKind::Mirror(mirror));
    featured.document.apply(transaction.finish()).unwrap();
    featured
}

fn hole_area(diameter: f64) -> f64 {
    std::f64::consts::PI * diameter * diameter / 4.0
}

fn assert_near_volume(evaluation: &Evaluation, body: FeatureId, expected: f64) {
    let found = volume(evaluation, body);

    assert!(
        (found - expected).abs() < 0.01 * expected,
        "volume {found} instead of {expected}"
    );
}

#[test]
fn mirroring_features_reflects_their_hole_and_boss_and_follows_edits_to_them() {
    let mut featured = featured(|featured| vec![featured.hole, featured.boss]);
    let mut engine = Recompute::default();
    let plate = 60.0 * 10.0 * 4.0;
    let boss = 4.0 * 6.0 * 2.0;

    let evaluation = evaluate(&featured.document, &mut engine);

    assert_eq!(evaluation.failed_count(), 0);

    assert_near_volume(
        &evaluation,
        featured.plate,
        plate - 2.0 * hole_area(2.0) * 4.0 + 2.0 * boss,
    );

    assert_eq!(evaluation.cuts(featured.mirror).len(), 1);

    let (low, high) = bounds(&evaluation, featured.plate);

    assert!(near(low, [-30.0, 0.0, 0.0]), "{low:?}");
    assert!(near(high, [30.0, 10.0, 6.0]), "{high:?}");

    let solid = evaluation.body(featured.plate).unwrap();
    let images: BTreeSet<[u32; 2]> = solid
        .faces()
        .filter_map(|(_, face)| face.origin()?.copy())
        .filter(|copy| copy.pattern == featured.mirror.raw())
        .map(|copy| copy.index)
        .collect();

    assert_eq!(images, BTreeSet::from([MIRROR_IMAGE]));

    let used = featured
        .document
        .feature(featured.mirror)
        .unwrap()
        .kind
        .features();

    assert!(used.contains(&featured.hole) && used.contains(&featured.boss));

    let points = featured
        .document
        .feature(featured.hole)
        .unwrap()
        .kind
        .hole()
        .unwrap()
        .sketch;

    featured
        .document
        .apply(Transaction::single(
            "Widen",
            Edit::SetFeatureKind {
                id: featured.hole,
                kind: hole_of(points, featured.plate, "4 mm"),
            },
        ))
        .unwrap();

    let widened = evaluate(&featured.document, &mut engine);

    assert_eq!(widened.failed_count(), 0);

    assert_near_volume(
        &widened,
        featured.plate,
        plate - 2.0 * hole_area(4.0) * 4.0 + 2.0 * boss,
    );
}

#[test]
fn a_mirrored_feature_that_made_the_body_fails_the_mirror_naming_it() {
    let featured = featured(|featured| vec![featured.plate]);
    let evaluation = evaluate(&featured.document, &mut Recompute::default());

    let error = failure(&evaluation, featured.mirror);

    assert_eq!(
        error.reason(),
        "Plate neither adds to nor removes from a body, so it cannot be mirrored."
    );
    assert_eq!(
        error.remedy(),
        "Leave it out of the mirror, or mirror the whole body."
    );
    assert_eq!(error.fix, Some(FixTarget::Feature(featured.plate)));
    assert_eq!(evaluation.failed_count(), 1);
}

fn faces_mirrored(featured: &mut Featured, made_by: FeatureId, engine: &mut Recompute) {
    featured
        .document
        .apply(Transaction::single(
            "Hide the mirror",
            Edit::SetFeatureSuppressed {
                id: featured.mirror,
                suppressed: true,
            },
        ))
        .unwrap();

    let before = evaluate(&featured.document, engine);
    let solid = before.body(featured.plate).unwrap();
    let faces = solid
        .faces()
        .filter(|(_, face)| {
            face.origin()
                .is_some_and(|origin| origin.feature() == made_by.raw())
        })
        .filter_map(|(id, _)| FaceReference::capture(solid, id))
        .collect();
    let mirror = Mirror::new(
        featured.plate,
        PlaneReference::Principal(PrincipalPlane::Yz),
    )
    .mirroring_faces(faces);

    featured
        .document
        .apply(Transaction::new(
            "Mirror faces",
            vec![
                Edit::SetFeatureKind {
                    id: featured.mirror,
                    kind: FeatureKind::Mirror(mirror),
                },
                Edit::SetFeatureSuppressed {
                    id: featured.mirror,
                    suppressed: false,
                },
            ],
        ))
        .unwrap();
}

#[test]
fn mirroring_a_hole_s_faces_cuts_their_image_and_follows_edits_to_them() {
    let mut featured = featured(|_| Vec::new());
    let mut engine = Recompute::default();
    let plate = 60.0 * 10.0 * 4.0;
    let boss = 4.0 * 6.0 * 2.0;
    let hole = featured.hole;

    faces_mirrored(&mut featured, hole, &mut engine);

    let evaluation = evaluate(&featured.document, &mut engine);

    assert_eq!(evaluation.failed_count(), 0);

    assert_near_volume(
        &evaluation,
        featured.plate,
        plate - 2.0 * hole_area(2.0) * 4.0 + boss,
    );

    assert_eq!(evaluation.cuts(featured.mirror).len(), 1);

    let mirror = featured.document.feature(featured.mirror).unwrap();

    assert!(mirror.kind.dependencies().contains(&featured.hole));

    let points = featured
        .document
        .feature(featured.hole)
        .unwrap()
        .kind
        .hole()
        .unwrap()
        .sketch;

    featured
        .document
        .apply(Transaction::single(
            "Widen",
            Edit::SetFeatureKind {
                id: featured.hole,
                kind: hole_of(points, featured.plate, "4 mm"),
            },
        ))
        .unwrap();

    let widened = evaluate(&featured.document, &mut engine);

    assert_eq!(widened.failed_count(), 0);

    assert_near_volume(
        &widened,
        featured.plate,
        plate - 2.0 * hole_area(4.0) * 4.0 + boss,
    );
}

#[test]
fn mirroring_a_boss_s_faces_joins_their_image() {
    let mut featured = featured(|_| Vec::new());
    let mut engine = Recompute::default();
    let plate = 60.0 * 10.0 * 4.0;
    let boss = 4.0 * 6.0 * 2.0;
    let made_by = featured.boss;

    faces_mirrored(&mut featured, made_by, &mut engine);

    let evaluation = evaluate(&featured.document, &mut engine);

    assert_eq!(evaluation.failed_count(), 0);

    assert_near_volume(
        &evaluation,
        featured.plate,
        plate - hole_area(2.0) * 4.0 + 2.0 * boss,
    );

    assert_eq!(evaluation.joins(featured.mirror).len(), 1);

    let (_, high) = bounds(&evaluation, featured.plate);

    assert!(near(high, [30.0, 10.0, 6.0]), "{high:?}");
}

#[test]
fn faces_that_bound_no_closable_region_fail_the_mirror_in_words() {
    let mut featured = featured(|_| Vec::new());
    let mut engine = Recompute::default();
    let made_by = featured.boss;

    faces_mirrored(&mut featured, made_by, &mut engine);

    let mut mirror = featured
        .document
        .feature(featured.mirror)
        .unwrap()
        .kind
        .mirror()
        .unwrap()
        .clone();

    mirror.faces.truncate(2);
    featured
        .document
        .apply(Transaction::single(
            "Fewer faces",
            Edit::SetFeatureKind {
                id: featured.mirror,
                kind: FeatureKind::Mirror(mirror),
            },
        ))
        .unwrap();

    let evaluation = evaluate(&featured.document, &mut engine);

    let error = failure(&evaluation, featured.mirror);

    assert!(
        error.reason().contains("so they do not bound a region"),
        "{}",
        error.reason()
    );
    assert!(
        error
            .remedy()
            .starts_with("Choose every face around the pocket or boss")
    );
    assert_eq!(evaluation.failed_count(), 1);
}

const PEG_VOLUME: f64 = 10.0 * 6.0 * 6.0;

fn mirrored_both(pair: &mut Pair, outcome: MirrorOutcome) -> FeatureId {
    let (plate, peg) = (pair.plate, pair.peg);
    let mut transaction = pair.document.transaction("Mirror");

    let feature = transaction.add_feature(
        "Mirror 1",
        FeatureKind::Mirror(
            Mirror::new(plate, PlaneReference::Principal(PrincipalPlane::Yz))
                .with_more_bodies(vec![peg, plate])
                .with_outcome(outcome),
        ),
    );

    pair.document.apply(transaction.finish()).unwrap();
    feature
}

fn mirror_of(document: &Document, feature: FeatureId) -> Mirror {
    match &document.feature(feature).unwrap().kind {
        FeatureKind::Mirror(mirror) => mirror.clone(),
        other => panic!("expected a mirror, found {other:?}"),
    }
}

#[test]
fn one_mirror_joins_each_of_several_bodies_with_its_own_image() {
    let mut pair = pair();
    let mut engine = Recompute::default();

    let mirror = mirrored_both(&mut pair, MirrorOutcome::AddToBody);
    let after = evaluate(&pair.document, &mut engine);

    assert_eq!(mirror_of(&pair.document, mirror).more_bodies, [pair.peg]);
    assert_eq!(after.failed_count(), 0);
    assert_eq!(
        pair.document.feature(mirror).unwrap().bodies(),
        [pair.plate, pair.peg]
    );

    let (low, high) = bounds(&after, pair.plate);

    assert!(near(low, [-20.0, 0.0, 0.0]), "{low:?}");
    assert!(near(high, [20.0, 10.0, 4.0]), "{high:?}");

    let (low, high) = bounds(&after, pair.peg);

    assert!(near(low, [-25.0, 2.0, 0.0]), "{low:?}");
    assert!(near(high, [25.0, 8.0, 6.0]), "{high:?}");
    assert!((volume(&after, pair.peg) - 2.0 * PEG_VOLUME).abs() < 1e-6 * PEG_VOLUME);
    assert_eq!(pair.document.bodies_standing(), vec![pair.plate, pair.peg]);
}

#[test]
fn one_mirror_of_several_bodies_makes_a_body_of_each_image_named_after_its_original() {
    let mut pair = pair();
    let mut engine = Recompute::default();

    let mirror = mirrored_both(&mut pair, MirrorOutcome::NewBody);
    let after = evaluate(&pair.document, &mut engine);

    let feature = pair.document.feature(mirror).unwrap();

    assert!(feature.makes_body() && feature.separates_pieces());
    assert_eq!(after.failed_count(), 0);

    let images = after.pieces_made_by(mirror);
    let plate_image = mirror.piece(Mirror::image_key(pair.plate)).unwrap();
    let peg_image = mirror.piece(Mirror::image_key(pair.peg)).unwrap();

    assert_eq!(images, [plate_image, peg_image]);
    assert!(after.body(mirror).is_none());
    assert!((volume(&after, pair.plate) - PLATE_VOLUME).abs() < 1e-6 * PLATE_VOLUME);
    assert!((volume(&after, pair.peg) - PEG_VOLUME).abs() < 1e-6 * PEG_VOLUME);

    let (low, high) = bounds(&after, peg_image);

    assert!(near(low, [-25.0, 2.0, 0.0]), "{low:?}");
    assert!(near(high, [-15.0, 8.0, 6.0]), "{high:?}");
    assert!((volume(&after, plate_image) - PLATE_VOLUME).abs() < 1e-6 * PLATE_VOLUME);
    assert_eq!(
        pair.document.body_name(peg_image).as_deref(),
        Some("Mirror 1 (image of Peg)")
    );
    assert_eq!(
        pair.document.bodies_standing_in(&after),
        vec![pair.plate, pair.peg, plate_image, peg_image]
    );
}

#[test]
fn an_image_others_use_keeps_its_mirror_making_bodies_and_fails_them_once_left_out() {
    let mut pair = pair();
    let mut engine = Recompute::default();
    let mut transaction = pair.document.transaction("Third");

    let block = block(&mut transaction, "Block", (0.0, 20.0), (5.0, 25.0), "3 mm");

    pair.document.apply(transaction.finish()).unwrap();

    let mirror = mirrored_both(&mut pair, MirrorOutcome::NewBody);
    let peg_image = mirror.piece(Mirror::image_key(pair.peg)).unwrap();
    let mut transaction = pair.document.transaction("Use");

    let removal =
        transaction.add_feature("Remove 1", FeatureKind::Remove(Remove { body: peg_image }));

    pair.document.apply(transaction.finish()).unwrap();

    let both = mirror_of(&pair.document, mirror);

    let joining = pair.document.apply(Transaction::single(
        "Join",
        Edit::SetFeatureKind {
            id: mirror,
            kind: FeatureKind::Mirror(both.clone().with_outcome(MirrorOutcome::AddToBody)),
        },
    ));
    let plate_only = pair.document.apply(Transaction::single(
        "Plate only",
        Edit::SetFeatureKind {
            id: mirror,
            kind: FeatureKind::Mirror(both.clone().with_more_bodies(Vec::new())),
        },
    ));

    pair.document
        .apply(Transaction::single(
            "Block instead of the peg",
            Edit::SetFeatureKind {
                id: mirror,
                kind: FeatureKind::Mirror(both.with_more_bodies(vec![block])),
            },
        ))
        .unwrap();

    let after = evaluate(&pair.document, &mut engine);

    assert!(matches!(joining, Err(EditError::BodyInUse { .. })));
    assert!(matches!(plate_only, Err(EditError::PiecesInUse { .. })));
    assert_eq!(after.failed_count(), 1);

    let error = failure(&after, removal);

    assert_eq!(
        error.reason(),
        "Mirror 1 no longer mirrors Peg, so there is no image to work on."
    );
    assert_eq!(
        error.remedy(),
        "Mirror that body again in Mirror 1, or choose another body."
    );
}
