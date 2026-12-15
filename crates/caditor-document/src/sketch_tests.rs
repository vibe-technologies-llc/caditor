use caditor_expression::{Expression, ParameterId, Unit};
use caditor_geometry::{Plane, Point2, Vector2};
use caditor_sketch::{
    Constraint, ConstraintId, Entity, EntityId, Sketch, SketchError, Text, TextAlign,
};

use crate::{
    Document, Edit, EditError, Editor, FIRST_UNSTORABLE_ID, FeatureId, FeatureKind,
    ParameterValues, Transaction,
};

struct Rectangle {
    document: Document,
    feature: FeatureId,
    width: ParameterId,
    corners: [EntityId; 4],
    sides: [EntityId; 4],
    constraints: Vec<ConstraintId>,
}

fn rectangle() -> Rectangle {
    let mut document = Document::default();

    let mut transaction = document.transaction("New sketch");

    let width = transaction.add_parameter("width", transaction.parse("30 mm").unwrap());
    let feature = transaction.add_feature("Plate", FeatureKind::from(Sketch::new(Plane::XY)));

    document.apply(transaction.finish()).unwrap();

    let mut transaction = document.transaction("Draw rectangle");
    let drawn = [
        Point2::new(0.5, -0.25),
        Point2::new(31.0, 0.5),
        Point2::new(29.0, 21.0),
        Point2::new(-1.0, 19.5),
    ];

    let corners =
        drawn.map(|position| transaction.add_sketch_entity(feature, Entity::Point(position)));
    let sides = [0, 1, 2, 3].map(|index| {
        transaction.add_sketch_entity(
            feature,
            Entity::Line {
                start: corners[index],
                end: corners[(index + 1) % 4],
            },
        )
    });

    let constraints = vec![
        transaction.add_sketch_constraint(feature, Constraint::Horizontal(sides[0])),
        transaction.add_sketch_constraint(feature, Constraint::Vertical(sides[1])),
        transaction.add_sketch_constraint(feature, Constraint::Horizontal(sides[2])),
        transaction.add_sketch_constraint(feature, Constraint::Vertical(sides[3])),
        transaction.add_sketch_constraint(
            feature,
            Constraint::Coincident(corners[0], EntityId::ORIGIN),
        ),
        transaction.add_sketch_constraint(
            feature,
            Constraint::Distance {
                from: corners[0],
                to: corners[1],
                value: Expression::Parameter(width),
            },
        ),
        transaction.add_sketch_constraint(
            feature,
            Constraint::Distance {
                from: corners[1],
                to: corners[2],
                value: transaction.parse("width - 10 mm").unwrap(),
            },
        ),
    ];

    document.apply(transaction.finish()).unwrap();
    Rectangle {
        document,
        feature,
        width,
        corners,
        sides,
        constraints,
    }
}

fn sketch_of(document: &Document, feature: FeatureId) -> &Sketch {
    document.feature(feature).unwrap().kind.sketch().unwrap()
}

fn same_content(a: &Sketch, b: &Sketch) -> bool {
    a.plane() == b.plane() && a.entities().eq(b.entities()) && a.constraints().eq(b.constraints())
}

fn solve(document: &Document, feature: FeatureId) -> Sketch {
    let values = ParameterValues::evaluate(document);
    sketch_of(document, feature)
        .solve(&|id| values.value(id), &|| false)
        .unwrap()
        .geometry
}

#[test]
fn a_line_and_its_new_endpoints_are_added_in_one_transaction() {
    let shape = rectangle();
    let sketch = sketch_of(&shape.document, shape.feature);

    assert_eq!(sketch.entities().len(), 8);
    assert_eq!(sketch.constraints().len(), 7);
    assert_eq!(
        sketch.entity(shape.sides[3]),
        Some(&Entity::Line {
            start: shape.corners[3],
            end: shape.corners[0],
        })
    );

    let mut ids: Vec<u64> = shape
        .corners
        .iter()
        .chain(&shape.sides)
        .map(|id| id.raw())
        .collect();

    ids.extend(shape.constraints.iter().map(|id| id.raw()));

    assert_eq!(ids, (0..15).collect::<Vec<_>>());
    assert_eq!(sketch.next_id(), 15);
}

#[test]
fn undo_and_redo_of_every_sketch_edit_restore_the_exact_sketch() {
    let shape = rectangle();
    let feature = shape.feature;
    let mut editor = Editor::new(shape.document.clone());

    let before = sketch_of(editor.document(), feature).clone();
    let add_point = |document: &Document| {
        let mut transaction = document.transaction("Add point");

        transaction.add_sketch_entity(feature, Entity::Point(Point2::new(5.0, 5.0)));
        transaction.finish()
    };
    let add_constraint = |document: &Document| {
        let mut transaction = document.transaction("Add constraint");

        transaction.add_sketch_constraint(
            feature,
            Constraint::Parallel(shape.sides[0], shape.sides[2]),
        );
        transaction.finish()
    };
    let move_point = |_: &Document| {
        Transaction::single(
            "Move point",
            Edit::SetSketchEntity {
                feature,
                id: shape.corners[2],
                entity: Entity::Point(Point2::new(40.0, 40.0)),
            },
        )
    };
    let remove_constraint = |_: &Document| {
        Transaction::single(
            "Remove constraint",
            Edit::RemoveSketchConstraint {
                feature,
                id: shape.constraints[0],
            },
        )
    };
    let remove_side = |document: &Document| {
        let mut transaction = document.transaction("Remove side");

        transaction.remove_sketch_items(feature, [shape.sides[2]], []);

        let transaction = transaction.finish();

        assert_eq!(transaction.edits().len(), 3);
        transaction
    };

    let steps: [&dyn Fn(&Document) -> Transaction; 5] = [
        &add_point,
        &add_constraint,
        &move_point,
        &remove_constraint,
        &remove_side,
    ];

    for step in steps {
        let start = editor.document().clone();

        editor.apply(step(editor.document())).unwrap();

        let applied = editor.document().clone();

        editor.undo().unwrap();

        let undone = sketch_of(editor.document(), feature);

        assert!(same_content(undone, sketch_of(&start, feature)));
        assert_eq!(undone.next_id(), sketch_of(&applied, feature).next_id());

        editor.redo().unwrap();

        assert_eq!(*editor.document(), applied);
    }

    while editor.undo().unwrap().is_some() {}

    assert!(same_content(sketch_of(editor.document(), feature), &before));
    assert_eq!(sketch_of(editor.document(), feature).next_id(), 17);
}

#[test]
fn removing_a_used_point_is_refused_and_names_its_users() {
    let mut shape = rectangle();

    let before = shape.document.clone();

    let error = shape
        .document
        .apply(Transaction::single(
            "Delete point",
            Edit::RemoveSketchEntity {
                feature: shape.feature,
                id: shape.corners[1],
            },
        ))
        .unwrap_err();

    assert_eq!(
        error.to_string(),
        "In Plate, Point 1 is used by Line 4, Line 5, Distance between Point 0 and Point 1 and \
         Distance between Point 1 and Point 2. Remove those first."
    );
    assert_eq!(shape.document, before);

    let error = shape
        .document
        .apply(Transaction::single(
            "Delete origin",
            Edit::RemoveSketchEntity {
                feature: shape.feature,
                id: EntityId::ORIGIN,
            },
        ))
        .unwrap_err();

    assert_eq!(
        error.to_string(),
        "Plate: Origin is reference geometry, which cannot be removed or changed"
    );
}

#[test]
fn setting_an_entity_only_changes_its_value() {
    let shape = rectangle();
    let feature = shape.feature;

    let refused = |id: EntityId, entity: Entity| {
        shape
            .document
            .check(&Transaction::single(
                "Change",
                Edit::SetSketchEntity {
                    feature,
                    id,
                    entity,
                },
            ))
            .unwrap_err()
    };

    assert_eq!(
        refused(
            shape.sides[0],
            Entity::Line {
                start: shape.corners[0],
                end: shape.corners[2],
            }
        )
        .to_string(),
        "Plate: only the position or size of Line 4 can change, not its kind or the points it \
         uses"
    );
    assert!(matches!(
        refused(
            shape.corners[0],
            Entity::Circle {
                center: shape.corners[1],
                radius: 1.0
            }
        ),
        EditError::Sketch {
            error: SketchError::ChangesStructure { .. },
            ..
        }
    ));
    assert!(matches!(
        refused(shape.corners[0], Entity::Point(Point2::new(f64::NAN, 0.0))),
        EditError::Sketch {
            error: SketchError::NotFinite,
            ..
        }
    ));
    assert!(matches!(
        refused(EntityId::from_raw(99), Entity::Point(Point2::ZERO)),
        EditError::Sketch {
            error: SketchError::NoSuchEntity(_),
            ..
        }
    ));

    let mut document = shape.document.clone();

    let mut transaction = document.transaction("Add circle");

    let center = transaction.add_sketch_entity(feature, Entity::Point(Point2::new(50.0, 0.0)));
    let circle = transaction.add_sketch_entity(
        feature,
        Entity::Circle {
            center,
            radius: 3.0,
        },
    );

    document.apply(transaction.finish()).unwrap();

    let resize = |radius| {
        Transaction::single(
            "Resize",
            Edit::SetSketchEntity {
                feature,
                id: circle,
                entity: Entity::Circle { center, radius },
            },
        )
    };

    assert!(matches!(
        document.check(&resize(0.0)),
        Err(EditError::Sketch {
            error: SketchError::InvalidRadius,
            ..
        })
    ));

    document.apply(resize(7.5)).unwrap();

    assert_eq!(
        sketch_of(&document, feature).circle(circle),
        Some((Point2::new(50.0, 0.0), 7.5))
    );
}

#[test]
fn sketch_ids_are_never_reused_after_undoing_an_add() {
    let shape = rectangle();
    let feature = shape.feature;
    let mut editor = Editor::new(shape.document);

    let add = |editor: &Editor| {
        let mut transaction = editor.document().transaction("Add point");

        let point = transaction.add_sketch_entity(feature, Entity::Point(Point2::ZERO));
        let constraint = transaction
            .add_sketch_constraint(feature, Constraint::Coincident(point, shape.sides[0]));
        (point, constraint, transaction.finish())
    };

    let (first_point, first_constraint, transaction) = add(&editor);

    editor.apply(transaction).unwrap();
    editor.undo().unwrap();

    let (second_point, second_constraint, transaction) = add(&editor);

    editor.apply(transaction).unwrap();

    assert_eq!((first_point.raw(), first_constraint.raw()), (15, 16));
    assert_eq!((second_point.raw(), second_constraint.raw()), (17, 18));

    let sketch = sketch_of(editor.document(), feature);

    assert!(sketch.entity(first_point).is_none());
    assert!(sketch.constraint(first_constraint).is_none());
}

#[test]
fn removing_a_rectangle_corner_takes_its_sides_and_their_constraints() {
    let shape = rectangle();
    let feature = shape.feature;
    let mut document = shape.document.clone();

    let mut transaction = document.transaction("Delete corner");

    transaction.remove_sketch_items(feature, [shape.corners[1], EntityId::ORIGIN], []);

    let transaction = transaction.finish();

    let removed_constraints = [0, 1, 5, 6].map(|index| shape.constraints[index]);
    let expected: Vec<Edit> = removed_constraints
        .iter()
        .map(|id| Edit::RemoveSketchConstraint { feature, id: *id })
        .chain(
            [shape.sides[0], shape.sides[1], shape.corners[1]]
                .map(|id| Edit::RemoveSketchEntity { feature, id }),
        )
        .collect();

    assert_eq!(transaction.edits(), expected);

    let inverse = document.apply(transaction).unwrap();
    let sketch = sketch_of(&document, feature);

    assert_eq!(sketch.entities().len(), 5);
    assert_eq!(sketch.constraints().len(), 3);
    assert!(sketch.entity(shape.corners[0]).is_some());

    document.apply(inverse).unwrap();

    assert_eq!(document, shape.document);
}

#[test]
fn removing_a_line_keeps_its_endpoints_and_each_item_is_removed_once() {
    let shape = rectangle();
    let feature = shape.feature;
    let mut transaction = shape.document.transaction("Delete");

    transaction.remove_sketch_items(
        feature,
        [shape.sides[0], shape.sides[0]],
        [shape.constraints[0], shape.constraints[4]],
    );

    let transaction = transaction.finish();

    assert_eq!(
        transaction.edits(),
        [
            Edit::RemoveSketchConstraint {
                feature,
                id: shape.constraints[0]
            },
            Edit::RemoveSketchConstraint {
                feature,
                id: shape.constraints[4]
            },
            Edit::RemoveSketchEntity {
                feature,
                id: shape.sides[0]
            },
        ]
    );

    let mut document = shape.document.clone();

    document.apply(transaction).unwrap();

    assert!(
        sketch_of(&document, feature)
            .entity(shape.corners[0])
            .is_some()
    );
}

#[test]
fn settling_brings_the_definition_to_the_solved_shape() {
    let shape = rectangle();
    let feature = shape.feature;
    let mut document = shape.document.clone();

    let solved = solve(&document, feature);

    assert_ne!(*sketch_of(&document, feature), solved);

    let mut transaction = document.transaction("Settle");

    transaction.settle_sketch(feature, &solved);

    let transaction = transaction.finish();

    assert_eq!(transaction.edits().len(), 4);

    document.apply(transaction).unwrap();

    assert_eq!(*sketch_of(&document, feature), solved);
    assert_eq!(solve(&document, feature), solved);
    assert_eq!(
        sketch_of(&document, feature).point(shape.corners[2]),
        Some(Point2::new(30.0, 20.0))
    );

    let mut transaction = document.transaction("Settle again");

    transaction.settle_sketch(feature, &solved);

    assert!(transaction.finish().is_empty());
}

#[test]
fn settling_items_writes_the_texts_and_gears_named_that_the_solve_changed() {
    let mut document = Document::default();

    let mut transaction = document.transaction("New sketch");

    let feature = transaction.add_feature("Plate", FeatureKind::from(Sketch::new(Plane::XY)));

    document.apply(transaction.finish()).unwrap();

    let mut transaction = document.transaction("Write");

    let anchor = transaction.add_sketch_entity(feature, Entity::Point(Point2::ZERO));
    let other_anchor = transaction.add_sketch_entity(feature, Entity::Point(Point2::new(0.0, 9.0)));
    let lettering = |anchor| Text {
        anchor,
        content: "Vent".to_owned(),
        height: Expression::measure(5.0, Unit::Millimetre),
        angle: Expression::measure(0.0, Unit::Degree),
        bold: false,
        italic: false,
        align: TextAlign::Left,
    };

    let text = transaction.add_sketch_text(feature, lettering(anchor));
    let other = transaction.add_sketch_text(feature, lettering(other_anchor));

    document.apply(transaction.finish()).unwrap();

    let mut solved = sketch_of(&document, feature).clone();
    let turned = Text {
        angle: Expression::measure(90.0, Unit::Degree),
        ..lettering(anchor)
    };
    let moved_anchor = Text {
        anchor: other_anchor,
        ..lettering(anchor)
    };

    solved.replace_text(text, turned.clone()).unwrap();
    solved.replace_text(other, moved_anchor).unwrap();

    let mut transaction = document.transaction("Settle");

    transaction.settle_sketch_items(feature, &solved, &[text, other]);

    let transaction = transaction.finish();

    assert_eq!(
        transaction.edits(),
        &[Edit::SetSketchText {
            feature,
            id: text,
            text: turned.clone(),
        }]
    );

    document.apply(transaction).unwrap();

    assert_eq!(sketch_of(&document, feature).text(text), Some(&turned));

    let mut transaction = document.transaction("Settle again");

    transaction.settle_sketch_items(feature, &solved, &[text]);

    assert!(transaction.finish().is_empty());
}

#[test]
fn settling_from_a_stale_result_touches_only_matching_usable_entities() {
    let shape = rectangle();
    let feature = shape.feature;
    let mut document = shape.document.clone();
    let mut stale = Sketch::new(Plane::XY);

    stale.add_point(Point2::new(f64::NAN, 1.0));
    stale.add_point(Point2::new(3.0, 4.0));
    stale.add_point(Point2::new(29.0, 21.0));
    stale.add_point(Point2::new(-1.0, 19.5));
    stale.add_circle(Point2::ZERO, 2.0);
    stale.add_circle(Point2::ZERO, f64::NAN);
    stale.add_point(Point2::ZERO);

    let mut transaction = document.transaction("Settle");

    transaction.settle_sketch(feature, &stale);

    let transaction = transaction.finish();

    assert_eq!(
        transaction.edits(),
        [Edit::SetSketchEntity {
            feature,
            id: shape.corners[1],
            entity: Entity::Point(Point2::new(3.0, 4.0)),
        }]
    );

    document.apply(transaction).unwrap();
}

#[test]
fn constraints_are_checked_by_the_sketch_and_the_document() {
    let shape = rectangle();
    let feature = shape.feature;

    let add = |constraint| {
        let mut transaction = shape.document.transaction("Add constraint");

        transaction.add_sketch_constraint(feature, constraint);
        shape.document.check(&transaction.finish())
    };

    assert_eq!(
        add(Constraint::Radius {
            entity: shape.corners[0],
            value: Expression::Number(1.0),
        }),
        Err(EditError::Sketch {
            name: "Plate".to_owned(),
            error: SketchError::WrongKind {
                entity: shape.corners[0],
                found: "Point 0".to_owned(),
                needed: "a circle or an arc",
            },
        })
    );
    assert_eq!(
        add(Constraint::Distance {
            from: shape.corners[0],
            to: shape.corners[2],
            value: Expression::Parameter(ParameterId::from_raw(40)),
        }),
        Err(EditError::MissingParameter)
    );
    assert_eq!(
        shape.document.check(&Transaction::single(
            "Add constraint",
            Edit::AddSketchConstraint {
                feature,
                id: ConstraintId::from_raw(u64::MAX),
                constraint: Constraint::Horizontal(shape.sides[0]),
                inactive: false,
                label: None,
            },
        )),
        Err(EditError::Sketch {
            name: "Plate".to_owned(),
            error: SketchError::ReservedId(u64::MAX),
        })
    );
    assert_eq!(
        shape.document.check(&Transaction::single(
            "Add point",
            Edit::AddSketchEntity {
                feature,
                id: shape.sides[0],
                entity: Entity::Point(Point2::ZERO),
                construction: false,
                split_from: None,
            },
        )),
        Err(EditError::Sketch {
            name: "Plate".to_owned(),
            error: SketchError::DuplicateId(shape.sides[0].raw()),
        })
    );
    assert_eq!(
        shape.document.check(&Transaction::single(
            "Remove constraint",
            Edit::RemoveSketchConstraint {
                feature: FeatureId::from_raw(9),
                id: shape.constraints[0],
            },
        )),
        Err(EditError::MissingFeature)
    );
}

#[test]
fn check_reports_sketch_errors_without_changing_the_document() {
    let shape = rectangle();
    let mut transaction = shape.document.transaction("Delete then misuse");

    transaction.remove_sketch_items(shape.feature, [shape.corners[1]], []);
    transaction.add_sketch_constraint(shape.feature, Constraint::Horizontal(shape.sides[0]));

    let transaction = transaction.finish();

    assert!(matches!(
        shape.document.check(&transaction),
        Err(EditError::Sketch {
            error: SketchError::MissingEntity(_),
            ..
        })
    ));
    assert_eq!(
        sketch_of(&shape.document, shape.feature).entities().len(),
        8
    );

    let mut document = shape.document.clone();

    assert!(document.apply(transaction).is_err());
    assert_eq!(document, shape.document);
    assert_eq!(shape.width, document.parameter_named("width").unwrap().id());
}

#[test]
fn sketch_items_can_be_added_to_a_feature_created_in_the_same_transaction() {
    let mut document = Document::default();

    let mut transaction = document.transaction("New sketch with a line");

    let feature = transaction.add_feature("Sketch", FeatureKind::from(Sketch::new(Plane::XY)));
    let start = transaction.add_sketch_entity(feature, Entity::Point(Point2::ZERO));
    let end = transaction.add_sketch_entity(feature, Entity::Point(Point2::X));

    let line = transaction.add_sketch_entity(feature, Entity::Line { start, end });

    document.apply(transaction.finish()).unwrap();

    assert_eq!(
        sketch_of(&document, feature).line_endpoints(line),
        Some((Point2::ZERO, Point2::X))
    );
}

fn next_sketch_id(document: &Document, feature: FeatureId) -> u64 {
    document
        .feature(feature)
        .and_then(|feature| feature.kind.sketch())
        .map(Sketch::next_id)
        .unwrap()
}

#[test]
fn adding_then_undoing_leaves_the_same_content_with_higher_counters() {
    let Rectangle {
        mut document,
        feature,
        ..
    } = rectangle();
    let before = document.clone();
    let mut transaction = document.transaction("Draw point");

    transaction.add_sketch_entity(feature, Entity::Point(Point2::new(3.0, 3.0)));

    let undo = document.apply(transaction.finish()).unwrap();

    document.apply(undo).unwrap();

    assert!(document.same_content(&before));
    assert_ne!(document, before);
    assert!(next_sketch_id(&document, feature) > next_sketch_id(&before, feature));
}

#[test]
fn restoring_an_earlier_version_never_lowers_a_sketch_counter() {
    let Rectangle {
        mut document,
        feature,
        ..
    } = rectangle();
    let version = document.clone();
    let mut transaction = document.transaction("Draw point");

    transaction.add_sketch_entity(feature, Entity::Point(Point2::new(3.0, 3.0)));
    document.apply(transaction.finish()).unwrap();

    let reached = next_sketch_id(&document, feature);

    let restore = document.transaction_to(&version, "Restore earlier version");

    document.apply(restore).unwrap();

    assert!(document.same_content(&version));
    assert_eq!(next_sketch_id(&document, feature), reached);
}

#[test]
fn recompute_reanalyses_only_the_parts_of_a_sketch_an_edit_touches() {
    let shape = rectangle();
    let feature = shape.feature;
    let mut document = shape.document.clone();

    let mut transaction = document.transaction("Add circle");

    let center = transaction.add_sketch_entity(feature, Entity::Point(Point2::new(60.0, 10.0)));
    let circle = transaction.add_sketch_entity(
        feature,
        Entity::Circle {
            center,
            radius: 4.0,
        },
    );
    let radius = transaction.add_sketch_constraint(
        feature,
        Constraint::Radius {
            entity: circle,
            value: transaction.parse("4 mm").unwrap(),
        },
    );

    document.apply(transaction.finish()).unwrap();

    let mut engine = crate::Recompute::default();
    let run = |engine: &mut crate::Recompute, document: &Document| {
        engine.run(
            document,
            &crate::ModelEvaluator,
            &crate::CancelToken::never(),
            &|_, _| {},
        )
    };

    let first = run(&mut engine, &document);
    let solved = first
        .feature(feature)
        .and_then(|status| status.result.as_deref())
        .and_then(crate::FeatureResult::sketch)
        .unwrap()
        .geometry
        .clone();
    let mut transaction = document.transaction("Settle");

    transaction.settle_sketch(feature, &solved);
    document.apply(transaction.finish()).unwrap();
    document
        .apply(Transaction::single(
            "Set radius",
            Edit::SetDimension {
                feature,
                constraint: radius,
                value: document.parse("6 mm").unwrap(),
            },
        ))
        .unwrap();

    let second = run(&mut engine, &document);
    let result = second
        .feature(feature)
        .and_then(|status| status.result.as_deref())
        .and_then(crate::FeatureResult::sketch)
        .unwrap();

    assert_eq!(result.memo().recalled(), 1);
    assert_eq!(result.geometry.circle(circle).unwrap().1, 6.0);
    assert_eq!(result.solution.degrees_of_freedom(), 2);
}

#[test]
fn a_reshaped_sketch_is_one_undoable_change_that_keeps_every_identifier() {
    let shape = rectangle();
    let feature = shape.feature;
    let mut editor = Editor::new(shape.document.clone());

    let before = solve(editor.document(), feature);
    let [bottom, right, top, _] = shape.sides;
    let mut after = before.clone();

    let cutter = after.add_line(Point2::new(10.0, -5.0), Point2::new(10.0, 15.0));

    after.set_construction(cutter, true).unwrap();
    after.trim(bottom, Point2::new(20.0, 0.0)).unwrap();
    after.extend(cutter, Point2::new(10.0, 14.0)).unwrap();
    after.trim(top, Point2::new(20.0, 20.0)).unwrap();

    let mut transaction = editor.document().transaction("Trim");

    transaction.settle_sketch(feature, &before);
    transaction.reshape_sketch(feature, &before, &after);

    let fresh = transaction.add_sketch_entity(feature, Entity::Point(Point2::ZERO));

    editor.apply(transaction.finish()).unwrap();

    let reshaped = sketch_of(editor.document(), feature);
    let mut expected = after.clone();

    expected
        .insert_entity(fresh, Entity::Point(Point2::ZERO))
        .unwrap();

    assert!(same_content(reshaped, &expected));
    assert!(reshaped.is_construction(cutter));
    assert!(reshaped.entity(right).is_some());
    assert!(fresh.raw() >= after.next_id());
    assert_eq!(editor.undo_label(), Some("Trim"));

    editor.undo().unwrap();

    let restored = sketch_of(editor.document(), feature);

    assert!(restored.same_content(sketch_of(&shape.document, feature)));
    assert!(restored.next_id() > fresh.raw());
}

#[test]
fn making_a_constraint_inactive_is_one_undoable_change_that_stops_it_driving() {
    let shape = rectangle();
    let feature = shape.feature;
    let width = *shape.constraints.last().unwrap();
    let mut editor = Editor::new(shape.document.clone());

    let held = solve(editor.document(), feature);

    let mut transaction = editor.document().transaction("Disable constraint");

    transaction.set_sketch_constraint_active(feature, width, false);
    editor.apply(transaction.finish()).unwrap();

    assert!(!sketch_of(editor.document(), feature).is_active(width));

    let loose = solve(editor.document(), feature);

    assert!(!same_content(&loose, &held));

    editor.undo().unwrap();

    assert!(sketch_of(editor.document(), feature).is_active(width));

    editor.redo().unwrap();

    assert!(!sketch_of(editor.document(), feature).is_active(width));
}

#[test]
fn removing_an_inactive_constraint_and_undoing_brings_it_back_inactive() {
    let shape = rectangle();
    let feature = shape.feature;
    let width = shape.constraints[5];
    let mut editor = Editor::new(shape.document.clone());

    let mut transaction = editor.document().transaction("Disable constraint");

    transaction.set_sketch_constraint_active(feature, width, false);
    editor.apply(transaction.finish()).unwrap();

    let mut transaction = editor.document().transaction("Delete constraint");

    transaction.remove_sketch_items(feature, [], [width]);
    editor.apply(transaction.finish()).unwrap();

    assert!(
        sketch_of(editor.document(), feature)
            .constraint(width)
            .is_none()
    );
    assert_eq!(sketch_of(editor.document(), feature).inactive().count(), 0);

    editor.undo().unwrap();

    let sketch = sketch_of(editor.document(), feature);

    assert!(sketch.constraint(width).is_some());
    assert!(!sketch.is_active(width));
}

#[test]
fn a_reshape_keeps_which_constraints_are_inactive_and_changes_them_when_asked() {
    let shape = rectangle();
    let feature = shape.feature;
    let (first, width) = (shape.constraints[0], shape.constraints[5]);
    let mut editor = Editor::new(shape.document.clone());

    let before = sketch_of(editor.document(), feature).clone();
    let mut after = before.clone();

    after.set_active(width, false).unwrap();
    after.set_active(first, false).unwrap();

    let mut transaction = editor.document().transaction("Disable");

    transaction.reshape_sketch(feature, &before, &after);
    editor.apply(transaction.finish()).unwrap();

    let sketch = sketch_of(editor.document(), feature);

    assert_eq!(sketch.inactive().collect::<Vec<_>>(), vec![first, width]);

    editor.undo().unwrap();

    assert_eq!(sketch_of(editor.document(), feature).inactive().count(), 0);
}

#[test]
fn moving_a_dimension_label_is_undoable_and_survives_deleting_and_restoring_the_dimension() {
    let shape = rectangle();
    let feature = shape.feature;
    let width = shape.constraints[5];
    let mut editor = Editor::new(shape.document.clone());
    let placed = Vector2::new(3.0, 12.0);

    let mut transaction = editor.document().transaction("Move dimension label");

    transaction.set_sketch_label(feature, width, Some(placed));
    editor.apply(transaction.finish()).unwrap();

    assert_eq!(
        sketch_of(editor.document(), feature).label_offset(width),
        Some(placed)
    );

    let mut transaction = editor.document().transaction("Delete constraint");

    transaction.remove_sketch_items(feature, [], [width]);
    editor.apply(transaction.finish()).unwrap();
    editor.undo().unwrap();

    assert_eq!(
        sketch_of(editor.document(), feature).label_offset(width),
        Some(placed)
    );

    editor.undo().unwrap();

    assert_eq!(
        sketch_of(editor.document(), feature).label_offset(width),
        None
    );

    let before = sketch_of(editor.document(), feature).clone();
    let mut after = before.clone();

    after.set_label_offset(width, Some(placed)).unwrap();

    let mut transaction = editor.document().transaction("Reshape");

    transaction.reshape_sketch(feature, &before, &after);
    editor.apply(transaction.finish()).unwrap();

    assert_eq!(
        sketch_of(editor.document(), feature).label_offset(width),
        Some(placed)
    );
}

#[test]
fn a_chain_whose_line_must_fold_back_recomputes_to_the_shape_diagnosis_found() {
    let mut document = Document::default();

    let mut transaction = document.transaction("New sketch");

    let feature = transaction.add_feature("Chain", FeatureKind::from(Sketch::new(Plane::XY)));

    document.apply(transaction.finish()).unwrap();

    let mut transaction = document.transaction("Draw chain");

    let points: Vec<EntityId> = (0..=4)
        .map(|index| {
            let at = Point2::new(f64::from(index) * 10.0, 0.0);
            transaction.add_sketch_entity(feature, Entity::Point(at))
        })
        .collect();

    transaction.add_sketch_constraint(feature, Constraint::Coincident(points[0], EntityId::ORIGIN));

    for pair in points.windows(2) {
        let line = transaction.add_sketch_entity(
            feature,
            Entity::Line {
                start: pair[0],
                end: pair[1],
            },
        );
        let value = transaction.parse("10 mm").unwrap();

        transaction.add_sketch_constraint(feature, Constraint::Horizontal(line));
        transaction.add_sketch_constraint(
            feature,
            Constraint::Distance {
                from: pair[0],
                to: pair[1],
                value,
            },
        );
    }

    let closing = Constraint::Distance {
        from: points[0],
        to: points[4],
        value: transaction.parse("20 mm").unwrap(),
    };

    transaction.add_sketch_constraint(feature, closing.clone());
    document.apply(transaction.finish()).unwrap();

    let mut engine = crate::Recompute::default();

    let outcome = engine.run(
        &document,
        &crate::ModelEvaluator,
        &crate::CancelToken::never(),
        &|_, _| {},
    );
    let status = outcome.feature(feature).unwrap();
    let result = status
        .result
        .as_deref()
        .and_then(crate::FeatureResult::sketch)
        .unwrap();
    let reach = result.geometry.measured(&closing).unwrap();

    assert_eq!(status.state, crate::FeatureState::UpToDate);
    assert!(result.solution.is_fully_constrained());
    assert!((reach - 20.0).abs() < 1e-6, "{reach}");
}

#[test]
fn a_trimmed_piece_keeps_the_curve_it_came_from_through_reshaping_removal_and_undo() {
    let mut document = Document::default();
    let mut drawn = Sketch::new(Plane::XY);

    let line = drawn.add_line(Point2::ZERO, Point2::new(40.0, 0.0));

    drawn.add_line(Point2::new(10.0, -5.0), Point2::new(10.0, 5.0));
    drawn.add_line(Point2::new(30.0, -5.0), Point2::new(30.0, 5.0));

    let mut transaction = document.transaction("New sketch");

    let feature = transaction.add_feature("Outline", FeatureKind::from(drawn.clone()));

    document.apply(transaction.finish()).unwrap();

    let mut trimmed = drawn.clone();

    let caditor_sketch::Trimmed::Split { piece } =
        trimmed.trim(line, Point2::new(20.0, 0.0)).unwrap()
    else {
        panic!("the line is split");
    };
    let sketch = |document: &Document| {
        document
            .feature(feature)
            .unwrap()
            .kind
            .sketch()
            .unwrap()
            .clone()
    };

    let mut transaction = document.transaction("Trim");

    transaction.reshape_sketch(feature, &drawn, &trimmed);
    document.apply(transaction.finish()).unwrap();

    let reshaped = sketch(&document);
    let mut transaction = document.transaction("Delete");

    transaction.remove_sketch_items(feature, [piece], []);

    let restore = document.apply(transaction.finish()).unwrap();
    let removed = sketch(&document);

    document.apply(restore).unwrap();

    let restored = sketch(&document);

    assert_eq!(reshaped.split_from(piece), Some(line));
    assert!(reshaped.same_content(&trimmed));
    assert_eq!(removed.split_from(piece), None);
    assert_eq!(restored.split_from(piece), Some(line));
    assert!(restored.same_content(&reshaped));
}

#[test]
fn a_sketch_out_of_ids_refuses_new_geometry_as_exhausted_and_stays_as_it_was() {
    let mut document = Document::default();

    let mut sketch = Sketch::new(Plane::XY);

    sketch.reserve_ids_below(FIRST_UNSTORABLE_ID - 1);

    let mut transaction = document.transaction("New sketch");

    let feature = transaction.add_feature("Plate", FeatureKind::from(sketch));

    document.apply(transaction.finish()).unwrap();

    let before = document.clone();
    let mut working = sketch_of(&document, feature).clone();

    assert_eq!(
        working.try_add_line(Point2::ZERO, Point2::X),
        Err(SketchError::IdsExhausted)
    );
    assert!(working.same_content(sketch_of(&document, feature)));

    let mut transaction = document.transaction("Draw line");

    let start = transaction.add_sketch_entity(feature, Entity::Point(Point2::ZERO));
    let end = transaction.add_sketch_entity(feature, Entity::Point(Point2::X));

    transaction.add_sketch_entity(feature, Entity::Line { start, end });

    let refused = document.apply(transaction.finish());

    assert_eq!(start.raw(), FIRST_UNSTORABLE_ID - 1);
    assert_eq!(
        refused,
        Err(EditError::Sketch {
            name: "Plate".to_owned(),
            error: SketchError::IdsExhausted,
        })
    );
    assert_eq!(
        refused.unwrap_err().to_string(),
        "Plate: the sketch has used every number it can name geometry and constraints with"
    );
    assert_eq!(document, before);
}
