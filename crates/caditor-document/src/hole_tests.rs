use std::{collections::BTreeSet, f64::consts::PI};

use caditor_expression::Expression;
use caditor_geometry::{Plane, Point2, Point3, Vector3};
use caditor_sketch::Sketch;

use crate::{
    combine_tests::{Pair, evaluate, pair, volume},
    *,
};

const PLATE: f64 = 20.0 * 10.0 * 4.0;

fn expression(document: &Document, text: &str) -> Expression {
    document.parse(text).unwrap()
}

fn top() -> Plane {
    Plane::from_frame(Point3::new(0.0, 0.0, 4.0), Vector3::Z, Vector3::X).unwrap()
}

fn drilled(
    pair: &mut Pair,
    points: &[(f64, f64)],
    style: impl FnOnce(&Document) -> HoleStyle,
    depth: impl FnOnce(&Document) -> HoleDepth,
    reversed: bool,
) -> FeatureId {
    let mut sketch = Sketch::new(top());

    for (x, y) in points {
        sketch.add_point(Point2::new(*x, *y));
    }

    let hole = Hole {
        sketch: FeatureId::from_raw(0),
        body: pair.plate,
        diameter: expression(&pair.document, "4 mm"),
        depth: depth(&pair.document),
        style: style(&pair.document),
        reversed,
        shape: HoleShape::Round,
        standard: None,
        sizing: HoleSizing::Typed,
        bottom: HoleBottom::Flat,
        thread: TappedThread::default(),
    };
    let mut transaction = pair.document.transaction("Drill");

    let sketch = transaction.add_feature("Hole sketch", FeatureKind::from(sketch));
    let feature = transaction.add_feature("Hole 1", FeatureKind::Hole(Hole { sketch, ..hole }));

    pair.document.apply(transaction.finish()).unwrap();
    feature
}

fn plain(pair: &mut Pair, points: &[(f64, f64)], depth: &str) -> FeatureId {
    drilled(
        pair,
        points,
        |_| HoleStyle::Plain,
        |document| HoleDepth::Blind(expression(document, depth)),
        false,
    )
}

fn failure(evaluation: &Evaluation, feature: FeatureId) -> FeatureError {
    match &evaluation.feature(feature).unwrap().state {
        FeatureState::Failed(error) => error.clone(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_plain_blind_hole_removes_a_cylinder_of_its_diameter_and_depth() {
    let mut pair = pair();

    plain(&mut pair, &[(5.0, 5.0)], "2 mm");

    let mut engine = Recompute::default();

    let evaluation = evaluate(&pair.document, &mut engine);

    assert_eq!(evaluation.failed_count(), 0);

    let removed = PI * 2.0 * 2.0 * 2.0;
    let found = volume(&evaluation, pair.plate);

    assert!((PLATE - found - removed).abs() < 0.01 * removed, "{found}");
}

#[test]
fn each_point_of_the_sketch_gets_a_hole_and_curve_ends_do_not() {
    let mut pair = pair();
    let mut sketch = Sketch::new(top());

    sketch.add_point(Point2::new(4.0, 5.0));
    sketch.add_point(Point2::new(10.0, 5.0));
    sketch.add_line(Point2::new(0.0, 0.0), Point2::new(3.0, 3.0));

    let mut transaction = pair.document.transaction("Drill");

    let sketch_id = transaction.add_feature("Hole sketch", FeatureKind::from(sketch));
    let hole = transaction.add_feature(
        "Hole 1",
        FeatureKind::Hole(Hole {
            sketch: sketch_id,
            body: pair.plate,
            diameter: expression(&pair.document, "2 mm"),
            depth: HoleDepth::ThroughAll,
            style: HoleStyle::Plain,
            reversed: false,
            shape: HoleShape::Round,
            standard: None,
            sizing: HoleSizing::Typed,
            bottom: HoleBottom::Flat,
            thread: TappedThread::default(),
        }),
    );

    pair.document.apply(transaction.finish()).unwrap();

    let mut engine = Recompute::default();

    let evaluation = evaluate(&pair.document, &mut engine);

    assert_eq!(evaluation.failed_count(), 0);
    assert_eq!(evaluation.cuts(hole).len(), 2);

    let removed = 2.0 * PI * 1.0 * 4.0;
    let found = volume(&evaluation, pair.plate);

    assert!((PLATE - found - removed).abs() < 0.01 * removed, "{found}");
}

#[test]
fn a_through_hole_goes_all_the_way_and_a_reversed_one_drills_the_other_way() {
    let mut pair = pair();

    let hole = drilled(
        &mut pair,
        &[(5.0, 5.0)],
        |_| HoleStyle::Plain,
        |_| HoleDepth::ThroughAll,
        false,
    );
    let mut engine = Recompute::default();

    let through = evaluate(&pair.document, &mut engine);

    let removed = PI * 2.0 * 2.0 * 4.0;

    assert!((PLATE - volume(&through, pair.plate) - removed).abs() < 0.01 * removed);

    let kind = pair.document.feature(hole).unwrap().kind.clone();
    let FeatureKind::Hole(definition) = kind else {
        panic!("a hole");
    };

    pair.document
        .apply(Transaction::single(
            "Reverse",
            Edit::SetFeatureKind {
                id: hole,
                kind: FeatureKind::Hole(Hole {
                    reversed: true,
                    ..definition
                }),
            },
        ))
        .unwrap();

    let away = evaluate(&pair.document, &mut engine);

    let error = failure(&away, hole);

    assert!(
        error.reason().contains("nothing to go through"),
        "{}",
        error.reason()
    );
}

#[test]
fn a_counterbore_and_a_countersink_cut_their_wider_part_too() {
    let mut pair = pair();

    let bore = drilled(
        &mut pair,
        &[(5.0, 5.0)],
        |document| HoleStyle::Counterbore {
            diameter: expression(document, "6 mm"),
            depth: expression(document, "1 mm"),
        },
        |document| HoleDepth::Blind(expression(document, "3 mm")),
        false,
    );
    let mut engine = Recompute::default();

    let evaluation = evaluate(&pair.document, &mut engine);

    assert_eq!(evaluation.failed_count(), 0);

    let removed = PI * 9.0 * 1.0 + PI * 4.0 * 2.0;
    let found = volume(&evaluation, pair.plate);

    assert!((PLATE - found - removed).abs() < 0.01 * removed, "{found}");

    let FeatureKind::Hole(definition) = pair.document.feature(bore).unwrap().kind.clone() else {
        panic!("a hole");
    };
    let sink = Hole {
        style: HoleStyle::Countersink {
            diameter: expression(&pair.document, "6 mm"),
            angle: expression(&pair.document, "90 deg"),
        },
        ..definition
    };

    pair.document
        .apply(Transaction::single(
            "Countersink",
            Edit::SetFeatureKind {
                id: bore,
                kind: FeatureKind::Hole(sink),
            },
        ))
        .unwrap();

    let evaluation = evaluate(&pair.document, &mut engine);

    assert_eq!(evaluation.failed_count(), 0);

    let removed = PI / 3.0 * 1.0 * (9.0 + 6.0 + 4.0) + PI * 4.0 * 2.0;
    let found = volume(&evaluation, pair.plate);

    assert!((PLATE - found - removed).abs() < 0.01 * removed, "{found}");
}

#[test]
fn bad_sizes_fail_the_hole_alone_saying_which() {
    for (diameter, depth, style, expected) in [
        (
            "0 mm",
            "2 mm",
            HoleStyleCase::Plain,
            "The diameter must be more than zero.",
        ),
        (
            "4 mm",
            "5 deg",
            HoleStyleCase::Plain,
            "The depth cannot be evaluated",
        ),
        (
            "4 mm",
            "2 mm",
            HoleStyleCase::BoreNarrow,
            "The counterbore is not wider than the hole.",
        ),
        (
            "4 mm",
            "2 mm",
            HoleStyleCase::BoreDeep,
            "The counterbore is as deep as the whole hole.",
        ),
        (
            "4 mm",
            "2 mm",
            HoleStyleCase::SinkAngle,
            "The countersink angle must be above 0° and at most 179°.",
        ),
        (
            "4 mm",
            "0.5 mm",
            HoleStyleCase::SinkDeep,
            "The countersink is as deep as the whole hole.",
        ),
    ] {
        let mut pair = pair();

        let hole = drilled(
            &mut pair,
            &[(5.0, 5.0)],
            |document| style.build(document),
            |document| HoleDepth::Blind(expression(document, depth)),
            false,
        );
        let FeatureKind::Hole(mut definition) = pair.document.feature(hole).unwrap().kind.clone()
        else {
            panic!("a hole");
        };

        definition.diameter = expression(&pair.document, diameter);
        pair.document
            .apply(Transaction::single(
                "Resize",
                Edit::SetFeatureKind {
                    id: hole,
                    kind: FeatureKind::Hole(definition),
                },
            ))
            .unwrap();

        let mut engine = Recompute::default();

        let evaluation = evaluate(&pair.document, &mut engine);

        let error = failure(&evaluation, hole);

        assert!(
            error.reason().contains(expected),
            "{}: {}",
            expected,
            error.reason()
        );
        assert_eq!(evaluation.failed_count(), 1);
        assert!(evaluation.body(pair.peg).is_some());
    }
}

#[derive(Clone, Copy)]
enum HoleStyleCase {
    Plain,
    BoreNarrow,
    BoreDeep,
    SinkAngle,
    SinkDeep,
}

impl HoleStyleCase {
    fn build(self, document: &Document) -> HoleStyle {
        match self {
            Self::Plain => HoleStyle::Plain,
            Self::BoreNarrow => HoleStyle::Counterbore {
                diameter: expression(document, "3 mm"),
                depth: expression(document, "1 mm"),
            },
            Self::BoreDeep => HoleStyle::Counterbore {
                diameter: expression(document, "6 mm"),
                depth: expression(document, "2 mm"),
            },
            Self::SinkAngle => HoleStyle::Countersink {
                diameter: expression(document, "6 mm"),
                angle: expression(document, "180 deg"),
            },
            Self::SinkDeep => HoleStyle::Countersink {
                diameter: expression(document, "10 mm"),
                angle: expression(document, "90 deg"),
            },
        }
    }
}

#[test]
fn a_hole_that_misses_the_body_or_a_sketch_without_points_fails_in_words() {
    let mut pair = pair();

    let missing = plain(&mut pair, &[(50.0, 5.0)], "2 mm");
    let mut empty = Sketch::new(top());

    empty.add_line(Point2::new(0.0, 0.0), Point2::new(3.0, 3.0));

    let mut transaction = pair.document.transaction("Empty");

    let sketch = transaction.add_feature("Line sketch", FeatureKind::from(empty));
    let blank = transaction.add_feature(
        "Hole 2",
        FeatureKind::Hole(Hole {
            sketch,
            body: pair.plate,
            diameter: expression(&pair.document, "2 mm"),
            depth: HoleDepth::ThroughAll,
            style: HoleStyle::Plain,
            reversed: false,
            shape: HoleShape::Round,
            standard: None,
            sizing: HoleSizing::Typed,
            bottom: HoleBottom::Flat,
            thread: TappedThread::default(),
        }),
    );

    pair.document.apply(transaction.finish()).unwrap();

    let mut engine = Recompute::default();

    let evaluation = evaluate(&pair.document, &mut engine);

    assert!(
        failure(&evaluation, missing)
            .reason()
            .contains("does not reach")
    );
    assert!(
        failure(&evaluation, blank)
            .reason()
            .contains("no points or circles to drill at")
    );
}

#[test]
fn a_hole_follows_its_parameters_and_names_its_faces_after_the_part_of_the_hole() {
    let mut pair = pair();

    let mut transaction = pair.document.transaction("Size");

    let size = transaction.add_parameter("bore", transaction.parse("4 mm").unwrap());

    pair.document.apply(transaction.finish()).unwrap();

    let hole = plain(&mut pair, &[(5.0, 5.0)], "2 mm");
    let FeatureKind::Hole(definition) = pair.document.feature(hole).unwrap().kind.clone() else {
        panic!("a hole");
    };

    pair.document
        .apply(Transaction::single(
            "Link",
            Edit::SetFeatureKind {
                id: hole,
                kind: FeatureKind::Hole(Hole {
                    diameter: Expression::Parameter(size),
                    ..definition
                }),
            },
        ))
        .unwrap();

    let mut engine = Recompute::default();

    let first = evaluate(&pair.document, &mut engine);
    let expression = pair.document.parse("6 mm").unwrap();

    pair.document
        .apply(Transaction::single(
            "Edit",
            Edit::SetParameterExpression {
                id: size,
                expression,
            },
        ))
        .unwrap();

    let second = evaluate(&pair.document, &mut engine);

    assert!(volume(&second, pair.plate) < volume(&first, pair.plate));

    let described: Vec<String> = second
        .body(pair.plate)
        .unwrap()
        .faces()
        .map(|(_, face)| describe_origin(&pair.document, face.origin()))
        .collect();

    assert!(
        described.contains(&"Hole 1 wall".to_owned()),
        "{described:?}"
    );
    assert!(
        described.contains(&"Hole 1 bottom".to_owned()),
        "{described:?}"
    );
    assert!(
        pair.document
            .feature(hole)
            .unwrap()
            .kind
            .uses_parameter(size)
    );
}

#[test]
fn a_hole_modifies_its_body_and_depends_on_the_body_and_its_sketch() {
    let mut pair = pair();

    let hole = plain(&mut pair, &[(5.0, 5.0)], "2 mm");
    let feature = pair.document.feature(hole).unwrap();
    let sketch = *feature
        .kind
        .features()
        .iter()
        .find(|id| **id != pair.plate)
        .unwrap();

    assert!(feature.kind.modifies_body());
    assert!(!feature.makes_body());
    assert_eq!(feature.body(), Some(pair.plate));
    assert_eq!(pair.document.dependents_of(&[pair.plate]), vec![hole]);
    assert_eq!(pair.document.dependents_of(&[sketch]), vec![hole]);
}

#[test]
fn a_reference_to_the_wall_keeps_the_wall_when_the_style_changes() {
    let mut pair = pair();

    let hole = plain(&mut pair, &[(5.0, 5.0)], "3 mm");
    let mut engine = Recompute::default();

    let plain_body = evaluate(&pair.document, &mut engine)
        .body(pair.plate)
        .unwrap()
        .clone();
    let wall = plain_body
        .faces()
        .find(|(_, face)| describe_origin(&pair.document, face.origin()) == "Hole 1 wall")
        .map(|(id, _)| id)
        .unwrap();

    let reference = caditor_kernel::FaceReference::capture(&plain_body, wall).unwrap();
    let FeatureKind::Hole(definition) = pair.document.feature(hole).unwrap().kind.clone() else {
        panic!("a hole");
    };
    let style = HoleStyle::Counterbore {
        diameter: expression(&pair.document, "7 mm"),
        depth: expression(&pair.document, "1 mm"),
    };

    pair.document
        .apply(Transaction::single(
            "Counterbore",
            Edit::SetFeatureKind {
                id: hole,
                kind: FeatureKind::Hole(Hole {
                    style,
                    ..definition
                }),
            },
        ))
        .unwrap();

    let evaluation = evaluate(&pair.document, &mut engine);

    let bored = evaluation.body(pair.plate).unwrap();
    let resolved = reference.resolve(bored).unwrap();

    let described = describe_origin(&pair.document, bored.face(resolved).unwrap().origin());

    assert_eq!(described, "Hole 1 wall");

    let parts: BTreeSet<String> = bored
        .faces()
        .map(|(_, face)| describe_origin(&pair.document, face.origin()))
        .filter(|name| name.starts_with("Hole 1"))
        .collect();

    assert_eq!(
        parts,
        [
            "Hole 1 bottom",
            "Hole 1 counterbore floor",
            "Hole 1 counterbore wall",
            "Hole 1 wall",
        ]
        .map(str::to_owned)
        .into()
    );
}

#[test]
fn a_circle_drawn_where_a_hole_goes_drills_at_its_centre() {
    let mut pair = pair();
    let mut sketch = Sketch::new(top());

    sketch.add_circle(Point2::new(5.0, 5.0), 2.0);

    let construction = sketch.add_circle(Point2::new(12.0, 5.0), 2.0);

    sketch.set_construction(construction, true).unwrap();

    let centres = hole_centres(&sketch);
    let hole = Hole {
        sketch: FeatureId::from_raw(0),
        body: pair.plate,
        diameter: expression(&pair.document, "4 mm"),
        depth: HoleDepth::Blind(expression(&pair.document, "2 mm")),
        style: HoleStyle::Plain,
        reversed: false,
        shape: HoleShape::Round,
        standard: None,
        sizing: HoleSizing::Typed,
        bottom: HoleBottom::Flat,
        thread: TappedThread::default(),
    };
    let mut transaction = pair.document.transaction("Drill");

    let sketch = transaction.add_feature("Hole sketch", FeatureKind::from(sketch));

    transaction.add_feature("Hole 1", FeatureKind::Hole(Hole { sketch, ..hole }));
    pair.document.apply(transaction.finish()).unwrap();

    let mut engine = Recompute::default();

    let evaluation = evaluate(&pair.document, &mut engine);

    assert_eq!(centres.len(), 1);
    assert_eq!(centres[0].1, Point2::new(5.0, 5.0));
    assert_eq!(evaluation.failed_count(), 0);

    let removed = PI * 4.0 * 2.0;
    let found = volume(&evaluation, pair.plate);

    assert!((PLATE - found - removed).abs() < 0.01 * removed, "{found}");
}

fn slotted(
    pair: &mut Pair,
    at: (f64, f64),
    style: HoleStyle,
    length: &str,
    angle: &str,
) -> FeatureId {
    let hole = drilled(
        pair,
        &[at],
        |_| style,
        |document| HoleDepth::Blind(expression(document, "2 mm")),
        false,
    );
    let kind = pair.document.feature(hole).unwrap().kind.clone();
    let FeatureKind::Hole(definition) = kind else {
        panic!("a hole");
    };
    let slot = Hole {
        shape: HoleShape::Slot {
            length: expression(&pair.document, length),
            angle: expression(&pair.document, angle),
        },
        ..definition
    };

    pair.document
        .apply(Transaction::single(
            "Slot",
            Edit::SetFeatureKind {
                id: hole,
                kind: FeatureKind::Hole(slot),
            },
        ))
        .unwrap();
    hole
}

fn stadium(length: f64, diameter: f64) -> f64 {
    length * diameter + PI * (diameter / 2.0).powi(2)
}

#[test]
fn a_slot_removes_a_stadium_of_its_length_and_diameter() {
    let mut pair = pair();

    slotted(&mut pair, (10.0, 5.0), HoleStyle::Plain, "6 mm", "0 deg");

    let mut engine = Recompute::default();

    let evaluation = evaluate(&pair.document, &mut engine);

    assert_eq!(evaluation.failed_count(), 0);

    let removed = stadium(6.0, 4.0) * 2.0;
    let found = volume(&evaluation, pair.plate);

    assert!((PLATE - found - removed).abs() < 0.01 * removed, "{found}");
}

#[test]
fn a_counterbored_slot_steps_out_to_the_counterbore_at_its_mouth() {
    let mut pair = pair();

    let style = HoleStyle::Counterbore {
        diameter: expression(&pair.document, "6 mm"),
        depth: expression(&pair.document, "1 mm"),
    };

    slotted(&mut pair, (10.0, 5.0), style, "6 mm", "0 deg");

    let mut engine = Recompute::default();

    let evaluation = evaluate(&pair.document, &mut engine);

    assert_eq!(evaluation.failed_count(), 0);

    let removed = stadium(6.0, 4.0) * 2.0 + (stadium(6.0, 6.0) - stadium(6.0, 4.0)) * 1.0;
    let found = volume(&evaluation, pair.plate);

    assert!((PLATE - found - removed).abs() < 0.01 * removed, "{found}");
}

#[test]
fn a_slot_turns_by_its_angle_in_the_sketch_plane() {
    let mut along = pair();

    slotted(&mut along, (2.5, 5.0), HoleStyle::Plain, "4 mm", "0 deg");

    let mut across = pair();

    slotted(&mut across, (2.5, 5.0), HoleStyle::Plain, "4 mm", "90 deg");

    let mut engine = Recompute::default();

    let clipped = PLATE - volume(&evaluate(&along.document, &mut engine), along.plate);
    let mut engine = Recompute::default();

    let whole = PLATE - volume(&evaluate(&across.document, &mut engine), across.plate);

    let full = stadium(4.0, 4.0) * 2.0;

    assert!((whole - full).abs() < 0.01 * full, "{whole}");
    assert!(clipped < whole - 0.5, "{clipped} {whole}");
}

#[test]
fn a_countersunk_slot_is_refused_in_words() {
    let mut pair = pair();

    let style = HoleStyle::Countersink {
        diameter: expression(&pair.document, "6 mm"),
        angle: expression(&pair.document, "90 deg"),
    };
    let hole = slotted(&mut pair, (10.0, 5.0), style, "6 mm", "0 deg");
    let mut engine = Recompute::default();

    let error = failure(&evaluate(&pair.document, &mut engine), hole);

    assert_eq!(
        error.reason(),
        "A slot can be plain, counterbored or stepped, but not countersunk."
    );
}

#[test]
fn metric_sizes_give_clearance_and_tap_drill_diameters_and_name_the_thread() {
    let normal = HoleStandard {
        size: MetricSize::M3,
        fit: HoleFit::Normal,
    };
    let tapped = HoleStandard {
        fit: HoleFit::Tapped,
        ..normal
    };

    assert_eq!(normal.diameter(), 3.4);
    assert_eq!(normal.counterbore(), (6.5, 3.4));
    assert_eq!(normal.thread(), None);
    assert_eq!(normal.label(), "M3 normal fit");
    assert_eq!(tapped.diameter(), 2.5);
    assert_eq!(tapped.thread().as_deref(), Some("M3 × 0.5"));
    assert_eq!(tapped.label(), "M3 × 0.5 tapped");
    assert_eq!(
        HoleStandard {
            size: MetricSize::M8,
            fit: HoleFit::Tapped
        }
        .thread()
        .as_deref(),
        Some("M8 × 1.25")
    );

    let fine = HoleStandard {
        size: MetricSize::M10,
        fit: HoleFit::TappedFine(FinePitch::First),
    };

    assert_eq!(fine.diameter(), 8.75);
    assert_eq!(fine.label(), "M10 × 1.25 tapped");
    assert_eq!(
        HoleStandard {
            size: MetricSize::M2_5,
            fit: HoleFit::TappedFine(FinePitch::First)
        }
        .diameter(),
        2.15
    );
    assert_eq!(
        HoleFit::from_id("tapped_fine"),
        Some(HoleFit::TappedFine(FinePitch::First))
    );
    assert!(MetricSize::ALL.iter().all(|size| {
        let diameter = |fit| HoleStandard { size: *size, fit }.diameter();
        let [close, normal, loose, tap] = [
            HoleFit::Close,
            HoleFit::Normal,
            HoleFit::Loose,
            HoleFit::Tapped,
        ]
        .map(diameter);
        size.fine_fits().into_iter().all(|fine| {
            let pitch = HoleStandard {
                size: *size,
                fit: fine,
            }
            .thread_pitch()
            .unwrap();
            tap < diameter(fine) && diameter(fine) < size.major_diameter() && pitch < size.pitch()
        }) && size.fine_pitch() < size.pitch()
            && size.major_diameter() < close
            && close < normal
            && normal < loose
            && HoleStandard {
                size: *size,
                fit: HoleFit::Loose,
            }
            .counterbore()
            .0 > loose
            && MetricSize::from_name(size.name()) == Some(*size)
    }));
}

fn circled(
    pair: &mut Pair,
    sizing: HoleSizing,
    style: impl FnOnce(&Document) -> HoleStyle,
) -> FeatureId {
    let mut sketch = Sketch::new(top());

    sketch.add_circle(Point2::new(4.0, 5.0), 1.0);
    sketch.add_circle(Point2::new(10.0, 5.0), 2.5);
    sketch.add_point(Point2::new(16.0, 5.0));

    let mut transaction = pair.document.transaction("Drill");

    let sketch_id = transaction.add_feature("Hole sketch", FeatureKind::from(sketch));
    let hole = Hole {
        sketch: sketch_id,
        body: pair.plate,
        diameter: expression(&pair.document, "2 mm"),
        depth: HoleDepth::ThroughAll,
        style: style(&pair.document),
        reversed: false,
        shape: HoleShape::Round,
        standard: None,
        sizing,
        bottom: HoleBottom::Flat,
        thread: TappedThread::default(),
    };
    let feature = transaction.add_feature("Hole 1", FeatureKind::Hole(hole));

    pair.document.apply(transaction.finish()).unwrap();
    feature
}

#[test]
fn holes_sized_by_circles_take_each_circle_s_diameter_and_points_the_typed_one() {
    let mut typed = pair();

    circled(&mut typed, HoleSizing::Typed, |_| HoleStyle::Plain);

    let mut by_circles = pair();

    circled(&mut by_circles, HoleSizing::Circles, |_| HoleStyle::Plain);

    let typed_evaluation = evaluate(&typed.document, &mut Recompute::default());
    let circled_evaluation = evaluate(&by_circles.document, &mut Recompute::default());

    let all_typed = 3.0 * PI * 1.0 * 1.0 * 4.0;
    let each_own = PI * (1.0 + 2.5 * 2.5 + 1.0) * 4.0;
    let typed_found = PLATE - volume(&typed_evaluation, typed.plate);
    let circled_found = PLATE - volume(&circled_evaluation, by_circles.plate);

    assert_eq!(circled_evaluation.failed_count(), 0);
    assert!(
        (typed_found - all_typed).abs() < 0.01 * all_typed,
        "{typed_found}"
    );
    assert!(
        (circled_found - each_own).abs() < 0.01 * each_own,
        "{circled_found}"
    );
}

#[test]
fn construction_circles_size_nothing() {
    let mut sketch = Sketch::new(top());

    let drawn = sketch.add_circle(Point2::new(10.0, 5.0), 2.0);
    let guide = sketch.add_circle(Point2::new(3.0, 3.0), 1.0);

    sketch.set_construction(guide, true).unwrap();

    let sizes = circle_sizes(&sketch);

    assert_eq!(
        sizes.values().copied().collect::<Vec<_>>(),
        [CircleSize {
            circle: drawn,
            diameter: 4.0
        }]
    );
}

#[test]
fn a_counterbore_narrower_than_a_circle_names_the_circle() {
    let mut pair = pair();

    let hole = circled(&mut pair, HoleSizing::Circles, |document| {
        HoleStyle::Counterbore {
            diameter: expression(document, "4.5 mm"),
            depth: expression(document, "1 mm"),
        }
    });

    let evaluation = evaluate(&pair.document, &mut Recompute::default());

    assert_eq!(
        failure(&evaluation, hole).reason(),
        "The counterbore is not wider than Circle 3."
    );
}

#[test]
fn sizes_offer_every_iso_fine_pitch_and_the_first_one_reads_as_before() {
    let pitches = |size: MetricSize| {
        size.fine_fits()
            .into_iter()
            .map(|fit| HoleStandard { size, fit }.thread().unwrap())
            .collect::<Vec<_>>()
    };
    let second = HoleStandard {
        size: MetricSize::M10,
        fit: HoleFit::TappedFine(FinePitch::Second),
    };

    assert_eq!(pitches(MetricSize::M3), ["M3 × 0.35"]);
    assert_eq!(pitches(MetricSize::M8), ["M8 × 1", "M8 × 0.75"]);
    assert_eq!(
        pitches(MetricSize::M10),
        ["M10 × 1.25", "M10 × 1", "M10 × 0.75"]
    );
    assert_eq!(
        pitches(MetricSize::M12),
        ["M12 × 1.25", "M12 × 1.5", "M12 × 1"]
    );
    assert_eq!(
        pitches(MetricSize::M20),
        ["M20 × 1.5", "M20 × 2", "M20 × 1"]
    );
    assert_eq!(second.diameter(), 9.0);
    assert_eq!(second.fit.id(), "tapped_fine_2");
    assert_eq!(
        HoleFit::from_id("tapped_fine_3"),
        Some(HoleFit::TappedFine(FinePitch::Third))
    );
    assert!(!MetricSize::M3.offers(HoleFit::TappedFine(FinePitch::Second)));
    assert_eq!(
        HoleStandard::offered(MetricSize::M3, second.fit),
        HoleStandard {
            size: MetricSize::M3,
            fit: HoleFit::TappedFine(FinePitch::First)
        }
    );
}

#[test]
fn heat_set_insert_holes_take_the_common_insert_bores_from_m2_to_m8() {
    let bore = |size| {
        HoleStandard {
            size,
            fit: HoleFit::HeatSetInsert,
        }
        .diameter()
    };
    let m3 = HoleStandard {
        size: MetricSize::M3,
        fit: HoleFit::HeatSetInsert,
    };

    assert_eq!(
        [
            MetricSize::M2,
            MetricSize::M2_5,
            MetricSize::M3,
            MetricSize::M4,
            MetricSize::M5,
            MetricSize::M6,
            MetricSize::M8
        ]
        .map(bore),
        [3.2, 4.0, 4.0, 5.6, 6.4, 8.0, 9.7]
    );
    assert_eq!(m3.insert().map(|insert| insert.length), Some(5.7));
    assert_eq!(m3.thread(), None);
    assert_eq!(m3.label(), "M3 heat-set insert");
    assert_eq!(
        HoleFit::from_id("heat_set_insert"),
        Some(HoleFit::HeatSetInsert)
    );
    assert!(!MetricSize::M1_6.offers(HoleFit::HeatSetInsert));
    assert!(!MetricSize::M10.fits().contains(&HoleFit::HeatSetInsert));
    assert_eq!(
        HoleStandard::offered(MetricSize::M10, HoleFit::HeatSetInsert).fit,
        HoleFit::Normal
    );
    assert!(MetricSize::ALL.iter().all(|size| {
        size.heat_set_insert()
            .is_none_or(|insert| insert.hole > size.major_diameter())
    }));
}

#[test]
fn holes_scaled_by_circles_grow_their_counterbore_with_each_circle() {
    let counterbore = |document: &Document| HoleStyle::Counterbore {
        diameter: expression(document, "3 mm"),
        depth: expression(document, "1 mm"),
    };
    let mut kept = pair();

    let kept_hole = circled(&mut kept, HoleSizing::Circles, counterbore);
    let mut scaled = pair();

    circled(&mut scaled, HoleSizing::CirclesAndHeads, counterbore);

    let kept_evaluation = evaluate(&kept.document, &mut Recompute::default());
    let scaled_evaluation = evaluate(&scaled.document, &mut Recompute::default());

    let typed = PI * (1.0 * 3.0 + 1.5 * 1.5 * 1.0);
    let wide = PI * (2.5 * 2.5 * 1.5 + 3.75 * 3.75 * 2.5);

    let expected = 2.0 * typed + wide;
    let found = PLATE - volume(&scaled_evaluation, scaled.plate);

    assert_eq!(
        failure(&kept_evaluation, kept_hole).reason(),
        "The counterbore is not wider than Circle 3."
    );
    assert_eq!(scaled_evaluation.failed_count(), 0);
    assert!(
        (found - expected).abs() < 0.01 * expected,
        "{found} {expected}"
    );
    assert!(HoleSizing::CirclesAndHeads.by_circles());
    assert!(!HoleSizing::Typed.by_circles());
}

fn steps(document: &Document, sizes: &[(&str, &str)]) -> HoleStyle {
    HoleStyle::Stepped(
        sizes
            .iter()
            .map(|(diameter, depth)| HoleStep {
                diameter: expression(document, diameter),
                depth: expression(document, depth),
            })
            .collect(),
    )
}

fn stepped(pair: &mut Pair, sizes: &[(&str, &str)], depth: &str) -> FeatureId {
    drilled(
        pair,
        &[(5.0, 5.0)],
        |document| steps(document, sizes),
        |document| HoleDepth::Blind(expression(document, depth)),
        false,
    )
}

fn hole_parts(evaluation: &Evaluation, pair: &Pair) -> BTreeSet<String> {
    evaluation
        .body(pair.plate)
        .unwrap()
        .faces()
        .map(|(_, face)| describe_origin(&pair.document, face.origin()))
        .filter(|name| name.starts_with("Hole 1"))
        .collect()
}

#[test]
fn a_stepped_hole_narrows_step_by_step_and_names_each_step() {
    let mut pair = pair();

    stepped(&mut pair, &[("8 mm", "0.5 mm"), ("6 mm", "1 mm")], "3 mm");

    let mut engine = Recompute::default();

    let evaluation = evaluate(&pair.document, &mut engine);

    assert_eq!(evaluation.failed_count(), 0);

    let removed = PI * (16.0 * 0.5 + 9.0 * 1.0 + 4.0 * 1.5);
    let found = volume(&evaluation, pair.plate);

    assert!((PLATE - found - removed).abs() < 0.01 * removed, "{found}");
    assert_eq!(
        hole_parts(&evaluation, &pair),
        [
            "Hole 1 bottom",
            "Hole 1 counterbore floor",
            "Hole 1 counterbore wall",
            "Hole 1 step 2 floor",
            "Hole 1 step 2 wall",
            "Hole 1 wall",
        ]
        .map(str::to_owned)
        .into()
    );
}

#[test]
fn a_counterbore_turned_into_steps_keeps_its_top_step_and_wall() {
    let mut pair = pair();

    let hole = drilled(
        &mut pair,
        &[(5.0, 5.0)],
        |document| HoleStyle::Counterbore {
            diameter: expression(document, "8 mm"),
            depth: expression(document, "0.5 mm"),
        },
        |document| HoleDepth::Blind(expression(document, "3 mm")),
        false,
    );
    let mut engine = Recompute::default();

    let bored = evaluate(&pair.document, &mut engine)
        .body(pair.plate)
        .unwrap()
        .clone();
    let named = |name: &str| {
        let face = bored
            .faces()
            .find(|(_, face)| describe_origin(&pair.document, face.origin()) == name)
            .map(|(id, _)| id)
            .unwrap();
        caditor_kernel::FaceReference::capture(&bored, face).unwrap()
    };
    let references = [
        named("Hole 1 counterbore wall"),
        named("Hole 1 counterbore floor"),
        named("Hole 1 wall"),
    ];
    let FeatureKind::Hole(definition) = pair.document.feature(hole).unwrap().kind.clone() else {
        panic!("a hole");
    };
    let style = steps(&pair.document, &[("8 mm", "0.5 mm"), ("6 mm", "1 mm")]);

    pair.document
        .apply(Transaction::single(
            "Steps",
            Edit::SetFeatureKind {
                id: hole,
                kind: FeatureKind::Hole(Hole {
                    style,
                    ..definition
                }),
            },
        ))
        .unwrap();

    let evaluation = evaluate(&pair.document, &mut engine);

    let stepped = evaluation.body(pair.plate).unwrap();
    let found: Vec<String> = references
        .iter()
        .map(|reference| {
            let face = stepped.face(reference.resolve(stepped).unwrap()).unwrap();
            describe_origin(&pair.document, face.origin())
        })
        .collect();

    assert_eq!(
        found,
        [
            "Hole 1 counterbore wall",
            "Hole 1 counterbore floor",
            "Hole 1 wall"
        ]
    );
}

#[test]
fn steps_that_widen_reach_the_bottom_or_no_wider_than_the_hole_are_refused() {
    let cases = [
        (
            vec![("6 mm", "0.5 mm"), ("7 mm", "1 mm")],
            "3 mm",
            "Step 2 is not narrower than step 1 above it.",
        ),
        (
            vec![("8 mm", "1 mm"), ("6 mm", "2 mm")],
            "3 mm",
            "The steps together are as deep as the whole hole.",
        ),
        (
            vec![("8 mm", "0.5 mm"), ("4 mm", "1 mm")],
            "3 mm",
            "Step 2 is not wider than the hole.",
        ),
        (
            vec![("8 mm", "0 mm")],
            "3 mm",
            "The step 1 depth must be more than zero.",
        ),
        (
            Vec::new(),
            "3 mm",
            "A stepped hole has 0 steps, but it needs from 1 to 8.",
        ),
    ];

    for (sizes, depth, reason) in cases {
        let mut pair = pair();

        let hole = stepped(&mut pair, &sizes, depth);
        let mut engine = Recompute::default();

        let error = failure(&evaluate(&pair.document, &mut engine), hole);

        assert_eq!(error.reason(), reason);
    }
}

#[test]
fn a_stepped_slot_steps_out_at_each_step() {
    let mut pair = pair();

    let style = steps(&pair.document, &[("8 mm", "0.5 mm"), ("6 mm", "0.5 mm")]);

    slotted(&mut pair, (10.0, 5.0), style, "6 mm", "0 deg");

    let mut engine = Recompute::default();

    let evaluation = evaluate(&pair.document, &mut engine);

    assert_eq!(evaluation.failed_count(), 0);

    let removed =
        stadium(6.0, 8.0) * 0.5 + stadium(6.0, 6.0) * 0.5 + stadium(6.0, 4.0) * (2.0 - 1.0);
    let found = volume(&evaluation, pair.plate);

    assert!((PLATE - found - removed).abs() < 0.01 * removed, "{found}");
}

fn ending(pair: &mut Pair, feature: FeatureId, bottom: HoleBottom) {
    let mut hole = pair
        .document
        .feature(feature)
        .unwrap()
        .kind
        .hole()
        .unwrap()
        .clone();

    hole.bottom = bottom;

    let mut transaction = pair.document.transaction("Drill point");

    transaction.edit(Edit::SetFeatureKind {
        id: feature,
        kind: FeatureKind::Hole(hole),
    });
    pair.document.apply(transaction.finish()).unwrap();
}

fn drill_point(pair: &Pair, angle: &str) -> HoleBottom {
    HoleBottom::DrillPoint(expression(&pair.document, angle))
}

#[test]
fn a_drill_point_adds_its_cone_below_the_depth_counted_to_the_full_diameter() {
    let mut pair = pair();

    let hole = plain(&mut pair, &[(5.0, 5.0)], "2 mm");
    let bottom = drill_point(&pair, "118 deg");

    ending(&mut pair, hole, bottom);

    let mut engine = Recompute::default();

    let evaluation = evaluate(&pair.document, &mut engine);

    assert_eq!(evaluation.failed_count(), 0);

    let cone = 2.0 / (59.0_f64).to_radians().tan();
    let removed = PI * 2.0 * 2.0 * 2.0 + PI * 2.0 * 2.0 * cone / 3.0;
    let found = volume(&evaluation, pair.plate);

    assert!((PLATE - found - removed).abs() < 0.01 * removed, "{found}");
}

#[test]
fn a_drill_point_on_a_through_hole_changes_nothing() {
    let mut pair = pair();

    let hole = drilled(
        &mut pair,
        &[(5.0, 5.0)],
        |_| HoleStyle::Plain,
        |_| HoleDepth::ThroughAll,
        false,
    );
    let mut engine = Recompute::default();

    let flat = volume(&evaluate(&pair.document, &mut engine), pair.plate);
    let bottom = drill_point(&pair, "118 deg");

    ending(&mut pair, hole, bottom);

    let evaluation = evaluate(&pair.document, &mut engine);

    assert_eq!(evaluation.failed_count(), 0);
    assert!((volume(&evaluation, pair.plate) - flat).abs() < 1e-6);
}

#[test]
fn a_drill_point_angle_outside_its_range_or_on_a_slot_fails_the_hole_in_words() {
    let mut pair = pair();

    let hole = plain(&mut pair, &[(5.0, 5.0)], "2 mm");
    let mut engine = Recompute::default();

    for angle in ["0 deg", "180 deg", "5 mm"] {
        let bottom = drill_point(&pair, angle);

        ending(&mut pair, hole, bottom);

        let error = failure(&evaluate(&pair.document, &mut engine), hole);

        assert!(
            error.reason().contains("drill point angle"),
            "{angle}: {}",
            error.reason()
        );
    }

    let bottom = drill_point(&pair, "118 deg");

    ending(&mut pair, hole, bottom);

    let mut slotted = pair
        .document
        .feature(hole)
        .unwrap()
        .kind
        .hole()
        .unwrap()
        .clone();

    slotted.shape = HoleShape::Slot {
        length: expression(&pair.document, "6 mm"),
        angle: expression(&pair.document, "0 deg"),
    };

    let mut transaction = pair.document.transaction("Slot");

    transaction.edit(Edit::SetFeatureKind {
        id: hole,
        kind: FeatureKind::Hole(slotted),
    });
    pair.document.apply(transaction.finish()).unwrap();

    let error = failure(&evaluate(&pair.document, &mut engine), hole);

    assert!(
        error.reason().contains("slot ends flat"),
        "{}",
        error.reason()
    );
}

fn level(pair: &mut Pair, height: &str) -> FeatureId {
    let mut transaction = pair.document.transaction("Level");

    let offset = transaction.parse(height).unwrap();
    let level = transaction.add_feature(
        "Level",
        FeatureKind::Datum(Datum::Plane(DatumPlane {
            base: PlaneReference::Principal(PrincipalPlane::Xy),
            rotation: None,
            offset,
        })),
    );

    pair.document.apply(transaction.finish()).unwrap();
    level
}

fn up_to(
    pair: &mut Pair,
    depth: HoleDepth,
    style: impl FnOnce(&Document) -> HoleStyle,
) -> FeatureId {
    drilled(pair, &[(5.0, 5.0)], style, |_| depth, false)
}

fn removed_by(depth: f64) -> f64 {
    PI * 2.0 * 2.0 * depth
}

#[test]
fn a_hole_drilled_up_to_a_plane_ends_on_it_short_of_it_or_past_it_by_its_offset() {
    let mut pair = pair();

    let floor = level(&mut pair, "1 mm");
    let hole = up_to(
        &mut pair,
        HoleDepth::up_to_face(PlaneReference::Datum(floor)),
        |_| HoleStyle::Plain,
    );
    let mut engine = Recompute::default();

    let on_it = evaluate(&pair.document, &mut engine);
    let on_it_volume = volume(&on_it, pair.plate);
    let mut offsets = Vec::new();

    for offset in ["-1 mm", "0.5 mm"] {
        let kind = FeatureKind::Hole(Hole {
            depth: HoleDepth::up_to_face(PlaneReference::Datum(floor))
                .with_offset(Some(expression(&pair.document, offset))),
            ..pair
                .document
                .feature(hole)
                .unwrap()
                .kind
                .hole()
                .unwrap()
                .clone()
        });

        pair.document
            .apply(Transaction::single(
                "Offset",
                Edit::SetFeatureKind { id: hole, kind },
            ))
            .unwrap();

        let evaluation = evaluate(&pair.document, &mut engine);

        assert_eq!(evaluation.failed_count(), 0);

        offsets.push(volume(&evaluation, pair.plate));
    }

    assert_eq!(on_it.failed_count(), 0);
    assert!((PLATE - on_it_volume - removed_by(3.0)).abs() < 0.01 * removed_by(3.0));
    assert!((PLATE - offsets[0] - removed_by(2.0)).abs() < 0.01 * removed_by(2.0));
    assert!((PLATE - offsets[1] - removed_by(3.5)).abs() < 0.01 * removed_by(3.5));

    let kind = &pair.document.feature(hole).unwrap().kind;

    assert!(kind.planes_used().contains(&floor));
    assert!(kind.parameters().is_empty());
}

#[test]
fn a_hole_drilled_up_to_the_next_face_stops_where_it_leaves_the_body() {
    let mut pair = pair();

    let hole = up_to(
        &mut pair,
        HoleDepth::up_to_next().with_offset(Some(Expression::Measure(
            -1.0,
            caditor_expression::Unit::Millimetre,
        ))),
        |_| HoleStyle::Plain,
    );
    let mut engine = Recompute::default();

    let evaluation = evaluate(&pair.document, &mut engine);

    assert_eq!(
        evaluation.failed_count(),
        0,
        "{:?}",
        evaluation.feature(hole)
    );

    let found = volume(&evaluation, pair.plate);
    let reached = evaluation
        .feature(hole)
        .and_then(|status| status.result.as_deref())
        .and_then(|result| result.solid())
        .map(|solid| solid.reached().to_vec())
        .unwrap();

    assert!(
        (PLATE - found - removed_by(3.0)).abs() < 0.01 * removed_by(3.0),
        "{found}"
    );
    assert_eq!(reached.len(), 1);
    assert_eq!(reached[0].side, ReachedSide::Only);
    assert!((reached[0].plane.normal().z.abs() - 1.0).abs() < 1e-9);
}

#[test]
fn a_hole_up_to_a_plane_behind_it_or_shallower_than_its_counterbore_fails_in_words() {
    let mut behind_pair = pair();

    let above = level(&mut behind_pair, "6 mm");
    let behind = up_to(
        &mut behind_pair,
        HoleDepth::up_to_face(PlaneReference::Datum(above)),
        |_| HoleStyle::Plain,
    );
    let mut shallow_pair = pair();

    let floor = level(&mut shallow_pair, "3 mm");
    let shallow = up_to(
        &mut shallow_pair,
        HoleDepth::up_to_face(PlaneReference::Datum(floor)),
        |document| HoleStyle::Counterbore {
            diameter: expression(document, "6 mm"),
            depth: expression(document, "2 mm"),
        },
    );

    let refused = failure(
        &evaluate(&behind_pair.document, &mut Recompute::default()),
        behind,
    );
    let too_shallow = failure(
        &evaluate(&shallow_pair.document, &mut Recompute::default()),
        shallow,
    );

    assert_eq!(
        refused.reason(),
        "Level does not lie ahead of the hole at Point 0."
    );
    assert_eq!(
        refused.remedy(),
        "Turn the hole around, or choose a face or plane beyond the sketch."
    );
    assert_eq!(
        too_shallow.reason(),
        "At Point 0, the counterbore reaches as deep as the whole hole."
    );
}

fn circle_over_a_square(height: f64) -> (Document, FeatureId) {
    let mut document = Document::default();
    let mut outline = Sketch::new(Plane::XY);
    let corners = [
        Point2::new(0.0, -10.0),
        Point2::new(10.0, -10.0),
        Point2::new(10.0, 10.0),
        Point2::new(0.0, 10.0),
    ];

    outline.add_circle(Point2::ZERO, 10.0);

    for index in 0..4 {
        outline.add_line(corners[index], corners[(index + 1) % 4]);
    }

    let mut transaction = document.transaction("Build");

    let sketch = transaction.add_feature("Outline", FeatureKind::from(outline));
    let body = transaction.add_feature(
        "Extrude 1",
        FeatureKind::Solid(SolidFeature::Extrude(Extrude {
            sketch,
            regions: RegionChoice::All,
            extent: ExtrudeExtent::one_side(
                Expression::parse_stored(&format!("{height} mm")).unwrap(),
                false,
            ),
            operation: BodyOperation::NewBody,
            start: None,
            other_bodies: Vec::new(),
            taper: None,
            wall: None,
            direction: None,
        })),
    );

    document.apply(transaction.finish()).unwrap();
    (document, body)
}

fn drilled_down_the_round_axis(height: f64, depth: &str) -> (Evaluation, FeatureId) {
    let (mut document, body) = circle_over_a_square(height);
    let built = evaluate(&document, &mut Recompute::default());

    let solid = built.body(body).unwrap().clone();
    let (face, plane) = solid
        .faces()
        .find_map(|(id, _)| {
            face_plane(&solid, id)
                .filter(|plane| plane.normal().z > 0.5)
                .map(|plane| (id, plane))
        })
        .unwrap();
    let mut sketch = Sketch::new(plane);

    sketch.add_point(plane.to_local(Point3::new(0.0, 0.0, height)));

    let attachment = FaceAttachment {
        body,
        face: caditor_kernel::FaceReference::capture(&solid, face).unwrap(),
    };
    let hole = Hole {
        sketch: FeatureId::from_raw(0),
        body,
        diameter: expression(&document, "0.5 mm"),
        depth: HoleDepth::Blind(expression(&document, depth)),
        style: HoleStyle::Plain,
        reversed: false,
        shape: HoleShape::Round,
        standard: None,
        sizing: HoleSizing::Typed,
        bottom: HoleBottom::Flat,
        thread: TappedThread::default(),
    };

    let mut transaction = document.transaction("Drill");

    let sketch = transaction.add_feature(
        "Sketch 2",
        FeatureKind::Sketch(SketchFeature::on_face(sketch, attachment)),
    );

    transaction.add_feature("Hole 1", FeatureKind::Hole(Hole { sketch, ..hole }));
    document.apply(transaction.finish()).unwrap();
    (evaluate(&document, &mut Recompute::default()), body)
}

#[test]
fn a_hole_reaching_the_body_counts_even_when_the_cut_merges_faces_of_the_body() {
    for (height, depth) in [
        (5.0, "5 mm"),
        (5.0, "10 mm"),
        (10.0, "5 mm"),
        (20.0, "10 mm"),
    ] {
        let (evaluation, body) = drilled_down_the_round_axis(height, depth);

        assert_eq!(evaluation.failed_count(), 0, "{height} {depth}");

        let whole = PI * 10.0 * 10.0 / 2.0 + 10.0 * 20.0;
        let removed = whole * height - volume(&evaluation, body);

        assert!(removed > 0.0, "{height} {depth}: {removed}");
    }
}

#[test]
fn a_circular_pattern_of_points_drills_every_copy_and_leaves_its_centre() {
    let mut pair = pair();
    let mut sketch = Sketch::new(top());

    let centre = sketch.add_point(Point2::new(10.0, 5.0));
    let bolt = sketch.add_point(Point2::new(13.0, 5.0));
    let guide = sketch.add_line(Point2::new(1.0, 1.0), Point2::new(19.0, 1.0));

    sketch.set_construction(guide, true).unwrap();
    sketch
        .circular_pattern(
            &[bolt],
            centre,
            &caditor_sketch::CircularPattern {
                count: 4,
                spread: caditor_sketch::Spread::FullTurn,
                left_out: Default::default(),
            },
        )
        .unwrap();

    let centres = hole_centres(&sketch);
    let mut transaction = pair.document.transaction("Drill");

    let sketch_id = transaction.add_feature("Hole sketch", FeatureKind::from(sketch));
    let hole = transaction.add_feature(
        "Hole 1",
        FeatureKind::Hole(Hole {
            sketch: sketch_id,
            body: pair.plate,
            diameter: expression(&pair.document, "1 mm"),
            depth: HoleDepth::ThroughAll,
            style: HoleStyle::Plain,
            reversed: false,
            shape: HoleShape::Round,
            standard: None,
            sizing: HoleSizing::Typed,
            bottom: HoleBottom::Flat,
            thread: TappedThread::default(),
        }),
    );

    pair.document.apply(transaction.finish()).unwrap();

    let mut engine = Recompute::default();

    let evaluation = evaluate(&pair.document, &mut engine);

    assert_eq!(centres.len(), 4);
    assert!(
        centres
            .iter()
            .all(|(_, at)| (at.distance(Point2::new(10.0, 5.0)) - 3.0).abs() < 1e-6)
    );
    assert_eq!(evaluation.failed_count(), 0);
    assert_eq!(evaluation.cuts(hole).len(), 4);

    let removed = 4.0 * PI * 0.5 * 0.5 * 4.0;
    let found = volume(&evaluation, pair.plate);

    assert!((PLATE - found - removed).abs() < 0.01 * removed, "{found}");
}

pub(crate) fn block_with_touching_bores(document: &mut Document) -> FeatureId {
    let mut outline = crate::combine_tests::rectangle((-10.0, -30.0), (0.0, -20.0));

    outline.add_circle(Point2::new(-5.0, -27.0), 2.0);
    outline.add_circle(Point2::new(-5.0, -23.0), 2.0);

    let height = expression(document, "16 mm");
    let mut transaction = document.transaction("Block");

    let sketch = transaction.add_feature("Outline", FeatureKind::from(outline));
    let block = transaction.add_feature(
        "Block",
        FeatureKind::Solid(SolidFeature::Extrude(Extrude {
            sketch,
            regions: RegionChoice::All,
            extent: ExtrudeExtent::one_side(height, false),
            operation: BodyOperation::NewBody,
            start: None,
            other_bodies: Vec::new(),
            taper: None,
            wall: None,
            direction: None,
        })),
    );

    document.apply(transaction.finish()).unwrap();
    block
}

#[test]
fn a_hole_beside_two_bores_that_touch_cuts_the_block() {
    let mut document = Document::default();

    let block = block_with_touching_bores(&mut document);
    let mut engine = Recompute::default();

    let bores = volume(&evaluate(&document, &mut engine), block);
    let mut sketch = Sketch::new(
        Plane::from_frame(Point3::new(0.0, 0.0, 16.0), Vector3::Z, Vector3::X).unwrap(),
    );

    sketch.add_point(Point2::new(-2.0, -25.0));
    sketch.add_point(Point2::new(-8.0, -21.0));

    let hole = Hole {
        sketch: FeatureId::from_raw(0),
        body: block,
        diameter: expression(&document, "1 mm"),
        depth: HoleDepth::Blind(expression(&document, "5 mm")),
        style: HoleStyle::Plain,
        reversed: false,
        shape: HoleShape::Round,
        standard: None,
        sizing: HoleSizing::Typed,
        bottom: HoleBottom::Flat,
        thread: TappedThread::default(),
    };
    let mut transaction = document.transaction("Drill");

    let sketch = transaction.add_feature("Hole sketch", FeatureKind::from(sketch));
    let hole = transaction.add_feature("Hole 1", FeatureKind::Hole(Hole { sketch, ..hole }));

    document.apply(transaction.finish()).unwrap();

    let evaluation = evaluate(&document, &mut engine);

    assert_eq!(
        evaluation.failed_count(),
        0,
        "{:?}",
        evaluation.feature(hole)
    );
    assert!(
        (bores - (1600.0 - 2.0 * PI * 4.0 * 16.0)).abs() < 1.0,
        "{bores}"
    );

    let removed = 2.0 * PI * 0.25 * 5.0;
    let found = volume(&evaluation, block);

    assert!((bores - found - removed).abs() < 0.01 * removed, "{found}");
}

fn channelled(pair: &mut Pair, radius: f64) {
    let across = Plane::from_frame(Point3::new(-1.0, 0.0, 0.0), Vector3::X, Vector3::Y).unwrap();
    let mut sketch = Sketch::new(across);

    sketch.add_circle(Point2::new(5.0, 0.0), radius);

    let mut transaction = pair.document.transaction("Channel");

    let outline = transaction.add_feature("Channel sketch", FeatureKind::from(sketch));

    transaction.add_feature(
        "Channel",
        FeatureKind::Solid(SolidFeature::Extrude(Extrude {
            sketch: outline,
            regions: RegionChoice::All,
            extent: ExtrudeExtent::one_side(expression(&pair.document, "30 mm"), false),
            operation: BodyOperation::Remove(pair.plate),
            start: None,
            other_bodies: Vec::new(),
            taper: None,
            wall: None,
            direction: None,
        })),
    );
    pair.document.apply(transaction.finish()).unwrap();
}

fn drilled_to_the_channel(radius: f64) -> f64 {
    let steps = 4_000;
    let width = 4.0 / steps as f64;
    (0..steps)
        .map(|step| {
            let across = -2.0 + (step as f64 + 0.5) * width;
            let floor = (radius * radius - across * across).sqrt().min(4.0);
            2.0 * (4.0 - across * across).sqrt() * (4.0 - floor) * width
        })
        .sum()
}

#[test]
fn a_hole_up_to_a_curved_next_face_breaks_through_it() {
    let mut pair = pair();

    channelled(&mut pair, 3.0);

    let hole = up_to(&mut pair, HoleDepth::up_to_next(), |_| HoleStyle::Plain);
    let mut engine = Recompute::default();

    let evaluation = evaluate(&pair.document, &mut engine);

    assert_eq!(
        evaluation.failed_count(),
        0,
        "{:?}",
        evaluation.feature(hole)
    );

    let channel = PLATE - PI * 9.0 / 2.0 * 20.0;
    let found = volume(&evaluation, pair.plate);
    let removed = drilled_to_the_channel(3.0);

    assert!(
        (channel - found - removed).abs() < 2e-2 * removed,
        "{found}"
    );

    evaluation.body(pair.plate).unwrap().validate().unwrap();

    assert_eq!(evaluation.cuts(hole).len(), 1);
}

#[test]
fn a_hole_up_to_several_next_faces_stops_where_it_leaves_the_body() {
    let mut pair = pair();

    channelled(&mut pair, 1.5);

    let hole = up_to(&mut pair, HoleDepth::up_to_next(), |_| HoleStyle::Plain);
    let mut engine = Recompute::default();

    let evaluation = evaluate(&pair.document, &mut engine);

    assert_eq!(
        evaluation.failed_count(),
        0,
        "{:?}",
        evaluation.feature(hole)
    );

    let channel = PLATE - PI * 1.5 * 1.5 / 2.0 * 20.0;
    let found = volume(&evaluation, pair.plate);
    let removed = removed_by(4.0) - drilled_under_the_channel(1.5);

    assert!(
        (channel - found - removed).abs() < 2e-2 * removed,
        "{found}"
    );

    evaluation.body(pair.plate).unwrap().validate().unwrap();
}

fn drilled_under_the_channel(radius: f64) -> f64 {
    let steps = 4_000;
    let width = 4.0 / steps as f64;
    (0..steps)
        .map(|step| {
            let across = -2.0 + (step as f64 + 0.5) * width;
            let floor = if across.abs() < radius {
                (radius * radius - across * across).sqrt()
            } else {
                0.0
            };
            2.0 * (4.0 - across * across).sqrt() * floor * width
        })
        .sum()
}

fn offset_hole_in_the_channel(offset: &str) -> (Pair, FeatureId, Evaluation) {
    offset_hole_in_a_channel(2.5, offset)
}

fn offset_hole_in_a_channel(radius: f64, offset: &str) -> (Pair, FeatureId, Evaluation) {
    let mut pair = pair();

    channelled(&mut pair, radius);

    let offset = expression(&pair.document, offset);
    let hole = up_to(
        &mut pair,
        HoleDepth::up_to_next().with_offset(Some(offset)),
        |_| HoleStyle::Plain,
    );
    let evaluation = evaluate(&pair.document, &mut Recompute::default());
    (pair, hole, evaluation)
}

#[test]
fn a_hole_up_to_a_curved_next_face_stops_short_of_it_or_past_it_by_its_offset() {
    let (pair, short_hole, short) = offset_hole_in_the_channel("-1 mm");
    let (_, past_hole, past) = offset_hole_in_the_channel("1 mm");
    let (_, plain_hole, plain) = offset_hole_in_the_channel("0 mm");

    for (evaluation, hole) in [
        (&short, short_hole),
        (&past, past_hole),
        (&plain, plain_hole),
    ] {
        assert_eq!(
            evaluation.failed_count(),
            0,
            "{:?}",
            evaluation.feature(hole)
        );
    }

    let channel = PLATE - PI * 6.25 / 2.0 * 20.0;
    let removed = |evaluation: &Evaluation| channel - volume(evaluation, pair.plate);
    let circle = PI * 4.0;

    assert!((removed(&plain) - removed(&short) - circle).abs() < 0.3);
    assert!((removed(&plain) - removed(&past)).abs() < 0.3);

    short.body(pair.plate).unwrap().validate().unwrap();
}

fn feature_named(pair: &Pair, name: &str) -> FeatureId {
    pair.document
        .features()
        .find(|feature| feature.name == name)
        .unwrap()
        .id()
}

#[test]
fn a_hole_up_to_a_channel_just_under_the_top_moves_its_end_within_the_skin_left() {
    let (pair, hole, evaluation) = offset_hole_in_a_channel(3.9, "0.05 mm");
    let (_, refused, too_far) = offset_hole_in_a_channel(3.9, "0.2 mm");
    let (_, short, too_short) = offset_hole_in_a_channel(3.9, "-0.05 mm");

    assert_eq!(
        evaluation.failed_count(),
        0,
        "{:?}",
        evaluation.feature(hole)
    );
    assert_eq!(
        too_short.failed_count(),
        0,
        "{:?}",
        too_short.feature(short)
    );
    assert_eq!(
        failure(&too_far, refused).reason(),
        "Ending the hole at Point 0 0.2 mm past the faces of Plate reaches farther than the \
         hole is long in places."
    );

    evaluation.body(pair.plate).unwrap().validate().unwrap();
}

#[test]
fn a_channel_level_with_the_top_is_refused_where_it_is_cut() {
    let (pair, _, evaluation) = offset_hole_in_a_channel(4.0, "0.5 mm");

    let channel = feature_named(&pair, "Channel");

    assert_eq!(
        failure(&evaluation, channel).reason(),
        "The body of Plate would be left with parts that meet only along an edge."
    );
}

#[test]
fn a_hole_whose_offset_moves_its_end_farther_than_it_is_long_is_refused_in_words() {
    let (_, hole, evaluation) = offset_hole_in_the_channel("-9 mm");

    let refused = failure(&evaluation, hole);

    assert_eq!(
        refused.reason(),
        "Stopping the hole at Point 0 9 mm short of the faces of Plate would end it before it \
         starts in places."
    );
    assert_eq!(
        refused.remedy(),
        "Enter a smaller end offset, or use Up to face or drill it blind."
    );
}
