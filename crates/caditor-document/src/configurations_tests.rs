use caditor_expression::{Expression, ParameterId};

use crate::{
    combine_tests::{Pair, pair},
    *,
};

fn parameter(document: &mut Document, name: &str, text: &str) -> ParameterId {
    let mut transaction = document.transaction("Add");

    let expression = transaction.parse(text).unwrap();
    let id = transaction.add_parameter(name, expression);

    document.apply(transaction.finish()).unwrap();
    id
}

fn expression(document: &Document, text: &str) -> Expression {
    document.transaction("Parse").parse(text).unwrap()
}

fn text(document: &Document, id: ParameterId) -> String {
    document
        .parameter(id)
        .unwrap()
        .expression
        .to_text(&|id| document.parameter_name(id))
}

fn add(editor: &mut Editor, name: &str) -> ConfigurationId {
    let (transaction, id) = editor.document().adding_configuration(Some(name));

    editor.apply(transaction).unwrap();
    id
}

fn set(editor: &mut Editor, id: ConfigurationId, value: ConfiguredValue, setting: Setting) {
    let transaction = editor
        .document()
        .setting_configuration(id, value, setting)
        .unwrap();

    editor.apply(transaction).unwrap();
}

fn switch(editor: &mut Editor, id: ConfigurationId) {
    let transaction = editor.document().activating(id).unwrap();

    editor.apply(transaction).unwrap();
}

#[test]
fn switching_configurations_sets_their_values_and_undo_switches_back() {
    let mut document = Document::default();

    let size = parameter(&mut document, "size", "4 mm");
    let mut editor = Editor::new(document);

    let small = add(&mut editor, "M4");
    let configure = editor
        .document()
        .configuring(ConfiguredValue::Parameter(size))
        .unwrap();

    editor.apply(configure).unwrap();

    let large = add(&mut editor, "M8");
    let eight = expression(editor.document(), "8 mm");

    set(
        &mut editor,
        large,
        ConfiguredValue::Parameter(size),
        Setting::Expression(eight.clone()),
    );

    assert_eq!(editor.document().configurations().active, Some(small));
    assert_eq!(text(editor.document(), size), "4 mm");

    switch(&mut editor, large);

    assert_eq!(editor.document().configurations().active, Some(large));
    assert_eq!(text(editor.document(), size), "8 mm");
    assert_eq!(
        editor
            .document()
            .configuration_setting(small, ConfiguredValue::Parameter(size)),
        Some(Setting::Expression(expression(editor.document(), "4 mm")))
    );

    editor.undo().unwrap();

    assert_eq!(editor.document().configurations().active, Some(small));
    assert_eq!(text(editor.document(), size), "4 mm");

    editor.redo().unwrap();

    assert_eq!(text(editor.document(), size), "8 mm");
}

#[test]
fn editing_a_value_changes_the_active_configuration_only() {
    let mut document = Document::default();

    let size = parameter(&mut document, "size", "4 mm");
    let mut editor = Editor::new(document);

    let first = add(&mut editor, "First");
    let configure = editor
        .document()
        .configuring(ConfiguredValue::Parameter(size))
        .unwrap();

    editor.apply(configure).unwrap();

    let second = add(&mut editor, "Second");

    let six = expression(editor.document(), "6 mm");

    editor
        .apply(Transaction::single(
            "Edit size",
            Edit::SetParameterExpression {
                id: size,
                expression: six.clone(),
            },
        ))
        .unwrap();

    assert_eq!(
        editor
            .document()
            .configurations()
            .row(first)
            .unwrap()
            .setting(ConfiguredValue::Parameter(size)),
        Some(&Setting::Expression(six.clone()))
    );
    assert_eq!(
        editor
            .document()
            .configurations()
            .row(second)
            .unwrap()
            .setting(ConfiguredValue::Parameter(size)),
        Some(&Setting::Expression(expression(editor.document(), "4 mm")))
    );

    switch(&mut editor, second);
    switch(&mut editor, first);

    assert_eq!(text(editor.document(), size), "6 mm");
}

#[test]
fn values_using_each_other_swap_without_a_passing_cycle() {
    let mut document = Document::default();

    let a = parameter(&mut document, "a", "5 mm");
    let b = parameter(&mut document, "b", "a * 2");
    let mut editor = Editor::new(document);

    add(&mut editor, "Plain");

    for value in [a, b] {
        let configure = editor
            .document()
            .configuring(ConfiguredValue::Parameter(value))
            .unwrap();

        editor.apply(configure).unwrap();
    }

    let flipped = add(&mut editor, "Flipped");
    let half = expression(editor.document(), "b / 2");
    let ten = expression(editor.document(), "10 mm");

    set(
        &mut editor,
        flipped,
        ConfiguredValue::Parameter(b),
        Setting::Expression(ten),
    );
    set(
        &mut editor,
        flipped,
        ConfiguredValue::Parameter(a),
        Setting::Expression(half),
    );

    switch(&mut editor, flipped);

    let values = ParameterValues::evaluate(editor.document());

    assert_eq!(text(editor.document(), a), "b / 2");
    assert_eq!(values.value(a).unwrap().value, 5.0);
    assert_eq!(values.value(b).unwrap().value, 10.0);
}

#[test]
fn a_cell_making_a_parameter_depend_on_itself_in_its_row_is_refused() {
    let mut document = Document::default();

    let a = parameter(&mut document, "a", "5 mm");
    let b = parameter(&mut document, "b", "a * 2");
    let mut editor = Editor::new(document);

    add(&mut editor, "Plain");

    for value in [a, b] {
        let configure = editor
            .document()
            .configuring(ConfiguredValue::Parameter(value))
            .unwrap();

        editor.apply(configure).unwrap();
    }

    let other = add(&mut editor, "Other");

    let half = expression(editor.document(), "b / 2");
    let refused = editor.document().setting_configuration(
        other,
        ConfiguredValue::Parameter(a),
        Setting::Expression(half),
    );

    assert_eq!(
        refused.err(),
        Some(EditError::ConfigurationCycle {
            configuration: "Other".to_owned(),
            name: "a".to_owned(),
            path: "a → b → a".to_owned(),
        })
    );
    assert_eq!(
        editor
            .document()
            .configuration_setting(other, ConfiguredValue::Parameter(a)),
        Some(Setting::Expression(expression(editor.document(), "5 mm")))
    );
}

fn with_a_configured(text: &str) -> (Editor, ParameterId, ParameterId, ConfigurationId) {
    let mut document = Document::default();

    let a = parameter(&mut document, "a", "5 mm");
    let c = parameter(&mut document, "c", text);
    let mut editor = Editor::new(document);

    add(&mut editor, "Plain");

    let configure = editor
        .document()
        .configuring(ConfiguredValue::Parameter(a))
        .unwrap();

    editor.apply(configure).unwrap();

    let other = add(&mut editor, "Other");
    (editor, a, c, other)
}

fn live(editor: &Editor, id: ParameterId, text: &str) -> Transaction {
    Transaction::single(
        "Edit",
        Edit::SetParameterExpression {
            id,
            expression: expression(editor.document(), text),
        },
    )
}

fn circular_other_row() -> (Editor, ParameterId, ParameterId, ConfigurationId) {
    let (mut editor, a, c, other) = with_a_configured("a");
    let mut table = editor.document().configurations().clone();
    let using_c = expression(editor.document(), "c");

    table
        .rows
        .iter_mut()
        .find(|row| row.id == other)
        .unwrap()
        .settings
        .insert(ConfiguredValue::Parameter(a), Setting::Expression(using_c));
    editor
        .apply(Transaction::single(
            "Bypass",
            Edit::SetConfigurations {
                configurations: Box::new(table),
            },
        ))
        .unwrap();
    (editor, a, c, other)
}

#[test]
fn a_live_expression_making_an_inactive_row_circular_is_refused_naming_the_row() {
    let (mut editor, a, c, other) = with_a_configured("1 mm");
    let using_c = expression(editor.document(), "c");

    set(
        &mut editor,
        other,
        ConfiguredValue::Parameter(a),
        Setting::Expression(using_c),
    );

    let refused = editor.apply(live(&editor, c, "a"));

    assert_eq!(
        refused.err(),
        Some(EditError::ConfigurationCycle {
            configuration: "Other".to_owned(),
            name: "c".to_owned(),
            path: "c → a → c".to_owned(),
        })
    );
    assert_eq!(text(editor.document(), c), "1 mm");

    switch(&mut editor, other);

    assert_eq!(text(editor.document(), a), "c");
}

#[test]
fn a_row_cell_making_a_live_expression_circular_is_refused_naming_the_row() {
    let (mut editor, a, c, other) = with_a_configured("1 mm");

    editor.apply(live(&editor, c, "a")).unwrap();

    let using_c = expression(editor.document(), "c");
    let refused = editor.document().setting_configuration(
        other,
        ConfiguredValue::Parameter(a),
        Setting::Expression(using_c),
    );

    assert_eq!(
        refused.err(),
        Some(EditError::ConfigurationCycle {
            configuration: "Other".to_owned(),
            name: "a".to_owned(),
            path: "a → c → a".to_owned(),
        })
    );
}

fn with_a_and_c_configured() -> (Editor, ParameterId, ParameterId, ConfigurationId) {
    let (mut editor, a, c, other) = with_a_configured("a");

    let configure = editor
        .document()
        .configuring(ConfiguredValue::Parameter(c))
        .unwrap();

    editor.apply(configure).unwrap();

    let one = expression(editor.document(), "1 mm");

    set(
        &mut editor,
        other,
        ConfiguredValue::Parameter(c),
        Setting::Expression(one),
    );
    (editor, a, c, other)
}

#[test]
fn stopping_configuring_a_parameter_that_would_leave_a_row_circular_is_refused_naming_the_row() {
    let (mut editor, a, c, other) = with_a_and_c_configured();
    let using_c = expression(editor.document(), "c");

    set(
        &mut editor,
        other,
        ConfiguredValue::Parameter(a),
        Setting::Expression(using_c),
    );

    let refused = editor
        .document()
        .unconfiguring(ConfiguredValue::Parameter(c));

    assert_eq!(
        refused.err(),
        Some(EditError::ConfigurationCycle {
            configuration: "Other".to_owned(),
            name: "a".to_owned(),
            path: "a → c → a".to_owned(),
        })
    );
    assert!(
        editor
            .document()
            .configurations()
            .configures(ConfiguredValue::Parameter(c))
    );
}

#[test]
fn stopping_configuring_a_parameter_that_leaves_every_row_acyclic_still_works() {
    let (mut editor, a, c, other) = with_a_and_c_configured();
    let five = expression(editor.document(), "5 mm");

    set(
        &mut editor,
        other,
        ConfiguredValue::Parameter(a),
        Setting::Expression(five),
    );

    let stopping = editor
        .document()
        .unconfiguring(ConfiguredValue::Parameter(c))
        .unwrap();

    editor.apply(stopping).unwrap();

    assert!(
        !editor
            .document()
            .configurations()
            .configures(ConfiguredValue::Parameter(c))
    );
    assert_eq!(
        editor
            .document()
            .configuration_setting(other, ConfiguredValue::Parameter(a)),
        Some(Setting::Expression(expression(editor.document(), "5 mm")))
    );
}

#[test]
fn stopping_configuring_another_parameter_leaves_a_row_that_was_already_circular_alone() {
    let (mut editor, _, _, _) = circular_other_row();
    let mut transaction = editor.document().transaction("Add");

    let expression = transaction.parse("2 mm").unwrap();
    let d = transaction.add_parameter("d", expression);

    editor.apply(transaction.finish()).unwrap();

    let configure = editor
        .document()
        .configuring(ConfiguredValue::Parameter(d))
        .unwrap();

    editor.apply(configure).unwrap();

    let stopping = editor
        .document()
        .unconfiguring(ConfiguredValue::Parameter(d));

    assert!(stopping.is_ok());
}

#[test]
fn a_circular_row_from_before_the_check_is_refused_when_switched_to_and_skipped_when_deleting() {
    let (mut editor, a, c, other) = circular_other_row();
    let plain = editor.document().configurations().rows[0].id;

    let switching = editor.document().activating(other);
    let deletion = editor.document().deleting_configuration(plain).unwrap();

    editor.apply(deletion).unwrap();

    assert_eq!(
        switching.err(),
        Some(EditError::ConfigurationCircular {
            configuration: "Other".to_owned(),
            name: "a".to_owned(),
            path: "a → c → a".to_owned(),
        })
    );
    assert_eq!(editor.document().configurations().active, None);
    assert_eq!(editor.document().configurations().rows.len(), 1);
    assert_eq!(text(editor.document(), a), "5 mm");
    assert_eq!(text(editor.document(), c), "a");
}

#[test]
fn undoing_a_fix_of_a_circular_row_from_before_the_check_restores_it() {
    let (mut editor, _, c, other) = circular_other_row();

    editor.apply(live(&editor, c, "1 mm")).unwrap();

    switch(&mut editor, other);
    editor.undo().unwrap();
    editor.undo().unwrap();

    assert_eq!(text(editor.document(), c), "a");
    assert!(editor.document().activating(other).is_err());

    editor.redo().unwrap();

    assert_eq!(text(editor.document(), c), "1 mm");
}

#[test]
fn deleting_the_active_configuration_in_the_middle_switches_to_the_row_after_it() {
    let mut document = Document::default();

    let size = parameter(&mut document, "size", "4 mm");
    let mut editor = Editor::new(document);

    add(&mut editor, "M4");

    let configure = editor
        .document()
        .configuring(ConfiguredValue::Parameter(size))
        .unwrap();

    editor.apply(configure).unwrap();

    let middle = add(&mut editor, "M6");
    let last = add(&mut editor, "M8");
    let eight = expression(editor.document(), "8 mm");

    set(
        &mut editor,
        last,
        ConfiguredValue::Parameter(size),
        Setting::Expression(eight),
    );
    switch(&mut editor, middle);

    let deletion = editor.document().deleting_configuration(middle).unwrap();

    editor.apply(deletion).unwrap();

    assert_eq!(editor.document().configurations().active, Some(last));
    assert_eq!(text(editor.document(), size), "8 mm");

    let deletion = editor.document().deleting_configuration(last).unwrap();

    editor.apply(deletion).unwrap();

    assert_eq!(editor.document().configurations().rows.len(), 1);
    assert_eq!(text(editor.document(), size), "4 mm");
}

#[test]
fn a_configuration_added_while_a_configured_colour_makes_no_body_can_be_switched_to() {
    let Pair {
        document,
        plate,
        peg,
    } = pair();
    let mut editor = Editor::new(document);

    let first = add(&mut editor, "First");
    let configure = editor
        .document()
        .configuring(ConfiguredValue::Colour(peg))
        .unwrap();

    editor.apply(configure).unwrap();

    let joined = with_operation(editor.document(), peg, BodyOperation::Add(plate));

    editor.apply(joined).unwrap();

    let later = add(&mut editor, "Later");
    let separate = with_operation(editor.document(), peg, BodyOperation::NewBody);

    editor.apply(separate).unwrap();

    assert_eq!(
        editor
            .document()
            .configuration_setting(later, ConfiguredValue::Colour(peg)),
        None
    );

    switch(&mut editor, later);

    assert_eq!(editor.document().configurations().active, Some(later));

    switch(&mut editor, first);

    assert_eq!(editor.document().configurations().active, Some(first));
}

fn with_operation(document: &Document, id: FeatureId, operation: BodyOperation) -> Transaction {
    let FeatureKind::Solid(SolidFeature::Extrude(mut extrude)) =
        document.feature(id).unwrap().kind.clone()
    else {
        panic!("not an extrusion");
    };

    extrude.operation = operation;
    Transaction::single(
        "Change",
        Edit::SetFeatureKind {
            id,
            kind: FeatureKind::Solid(SolidFeature::Extrude(extrude)),
        },
    )
}

fn restored_reaches(from: &Document, target: &Document) -> bool {
    let mut restored = from.clone();

    restored
        .apply(from.transaction_to(target, "Restore"))
        .unwrap();
    restored.same_content(target)
}

fn held_colour(document: &Document, id: ConfigurationId, peg: FeatureId) -> Option<&Setting> {
    document
        .configurations()
        .row(id)
        .unwrap()
        .setting(ConfiguredValue::Colour(peg))
}

#[test]
fn switching_to_a_row_without_a_live_value_records_it_and_undo_takes_it_back() {
    let Pair {
        document,
        plate,
        peg,
    } = pair();
    let mut editor = Editor::new(document);

    let first = add(&mut editor, "First");
    let configure = editor
        .document()
        .configuring(ConfiguredValue::Colour(peg))
        .unwrap();

    editor.apply(configure).unwrap();

    let joined = with_operation(editor.document(), peg, BodyOperation::Add(plate));

    editor.apply(joined).unwrap();

    let later = add(&mut editor, "Later");
    let separate = with_operation(editor.document(), peg, BodyOperation::NewBody);

    editor.apply(separate).unwrap();

    let before = editor.document().clone();

    switch(&mut editor, later);

    let switched = editor.document().clone();

    editor.undo().unwrap();

    assert_eq!(held_colour(&before, later, peg), None);
    assert_eq!(
        held_colour(&switched, later, peg),
        switched.live_setting(ConfiguredValue::Colour(peg)).as_ref()
    );
    assert!(held_colour(&switched, later, peg).is_some());
    assert!(restored_reaches(&before, &switched));
    assert!(editor.document().same_content(&before));
    assert_eq!(editor.document().configurations().active, Some(first));
}

#[test]
fn a_feature_starting_or_ending_a_body_writes_or_drops_its_colour_in_the_active_row() {
    let Pair {
        document,
        plate,
        peg,
    } = pair();
    let mut editor = Editor::new(document);

    let first = add(&mut editor, "First");
    let configure = editor
        .document()
        .configuring(ConfiguredValue::Colour(peg))
        .unwrap();

    editor.apply(configure).unwrap();

    let with_body = editor.document().clone();

    let joined = with_operation(editor.document(), peg, BodyOperation::Add(plate));

    editor.apply(joined).unwrap();

    let without_body = editor.document().clone();
    let separate = with_operation(editor.document(), peg, BodyOperation::NewBody);

    editor.apply(separate).unwrap();

    let separated = editor.document().clone();

    editor.undo().unwrap();

    assert!(held_colour(&with_body, first, peg).is_some());
    assert_eq!(held_colour(&without_body, first, peg), None);
    assert_eq!(
        held_colour(&separated, first, peg),
        held_colour(&with_body, first, peg)
    );
    assert!(restored_reaches(&with_body, &without_body));
    assert!(restored_reaches(&without_body, &separated));
    assert!(editor.document().same_content(&without_body));
}

#[test]
fn deleting_the_active_configuration_switches_to_the_next() {
    let mut document = Document::default();

    let size = parameter(&mut document, "size", "4 mm");
    let mut editor = Editor::new(document);

    let first = add(&mut editor, "First");
    let configure = editor
        .document()
        .configuring(ConfiguredValue::Parameter(size))
        .unwrap();

    editor.apply(configure).unwrap();

    let second = add(&mut editor, "Second");
    let nine = expression(editor.document(), "9 mm");

    set(
        &mut editor,
        second,
        ConfiguredValue::Parameter(size),
        Setting::Expression(nine),
    );

    let deletion = editor.document().deleting_configuration(first).unwrap();

    editor.apply(deletion).unwrap();

    assert_eq!(editor.document().configurations().active, Some(second));
    assert_eq!(editor.document().configurations().rows.len(), 1);
    assert_eq!(text(editor.document(), size), "9 mm");

    editor.undo().unwrap();

    assert_eq!(editor.document().configurations().active, Some(first));
    assert_eq!(text(editor.document(), size), "4 mm");
    assert_eq!(editor.document().configurations().rows.len(), 2);
}

#[test]
fn configurations_suppress_features_and_colour_bodies() {
    let Pair {
        document, plate, ..
    } = pair();
    let mut editor = Editor::new(document);

    add(&mut editor, "Plain");

    for value in [
        ConfiguredValue::Suppressed(plate),
        ConfiguredValue::Colour(plate),
    ] {
        let configure = editor.document().configuring(value).unwrap();

        editor.apply(configure).unwrap();
    }

    let red = Rgb::new(200, 30, 30);
    let other = add(&mut editor, "Without plate");

    set(
        &mut editor,
        other,
        ConfiguredValue::Suppressed(plate),
        Setting::Suppressed(true),
    );
    set(
        &mut editor,
        other,
        ConfiguredValue::Colour(plate),
        Setting::Colour(Some(red)),
    );

    switch(&mut editor, other);

    let feature = editor.document().feature(plate).unwrap();

    assert!(feature.suppressed);
    assert_eq!(feature.appearance.colour, Some(red));
}

#[test]
fn names_are_unique_and_ids_never_reused() {
    let mut editor = Editor::new(Document::default());

    let first = add(&mut editor, "Small");
    let (taken, _) = editor.document().adding_configuration(Some(" small "));

    assert_eq!(
        editor.apply(taken),
        Err(EditError::ConfigurationNameTaken("small".to_owned()))
    );

    let deletion = editor.document().deleting_configuration(first).unwrap();

    editor.apply(deletion).unwrap();

    let second = add(&mut editor, "Small");

    assert_ne!(first, second);
    assert_eq!(editor.document().configurations().active, Some(second));
}

#[test]
fn restoring_another_document_brings_its_configurations() {
    let mut document = Document::default();

    let size = parameter(&mut document, "size", "4 mm");
    let mut editor = Editor::new(document.clone());

    add(&mut editor, "First");

    let configure = editor
        .document()
        .configuring(ConfiguredValue::Parameter(size))
        .unwrap();

    editor.apply(configure).unwrap();

    let second = add(&mut editor, "Second");
    let nine = expression(editor.document(), "9 mm");

    set(
        &mut editor,
        second,
        ConfiguredValue::Parameter(size),
        Setting::Expression(nine),
    );
    switch(&mut editor, second);

    let configured = editor.document().clone();

    let back = configured.transaction_to(&document, "Restore");
    let mut restored = configured.clone();

    restored.apply(back).unwrap();

    assert!(restored.same_content(&document));

    let forward = restored.transaction_to(&configured, "Restore");

    restored.apply(forward).unwrap();

    assert!(restored.same_content(&configured));
}

fn sized_by_another_in_one_configuration() -> (Editor, ParameterId, ParameterId, ConfigurationId) {
    let mut document = Document::default();

    let unit = parameter(&mut document, "unit", "3 mm");
    let size = parameter(&mut document, "size", "4 mm");
    let mut editor = Editor::new(document);

    add(&mut editor, "Plain");

    let configure = editor
        .document()
        .configuring(ConfiguredValue::Parameter(size))
        .unwrap();

    editor.apply(configure).unwrap();

    let scaled = add(&mut editor, "Scaled");
    let twice = expression(editor.document(), "unit * 2");

    set(
        &mut editor,
        scaled,
        ConfiguredValue::Parameter(size),
        Setting::Expression(twice),
    );
    (editor, unit, size, scaled)
}

#[test]
fn reverting_a_change_outside_an_unchanged_configuration_table_naming_parameters_restores_the_model()
 {
    let (mut editor, _, size, scaled) = sized_by_another_in_one_configuration();
    let saved = editor.document().clone();

    let mut adding = editor.document().transaction("Add");

    let ten = adding.parse("10 mm").unwrap();

    adding.add_parameter("extra", ten);
    editor.apply(adding.finish()).unwrap();

    let changed = editor.document().clone();

    assert!(
        changed
            .configurations()
            .same_content(saved.configurations())
    );

    let revert = changed.transaction_to(&saved, "Revert to saved");

    editor.apply(revert).unwrap();

    assert!(editor.document().same_content(&saved));
    assert_eq!(
        editor
            .document()
            .configuration_setting(scaled, ConfiguredValue::Parameter(size)),
        Some(Setting::Expression(expression(
            editor.document(),
            "unit * 2"
        )))
    );

    editor.undo().unwrap();

    assert!(editor.document().same_content(&changed));

    let restore = editor.document().transaction_to(&changed, "Restore");

    editor.apply(restore).unwrap();

    assert!(editor.document().same_content(&changed));
}

#[test]
fn a_parameter_named_only_by_an_inactive_configuration_is_in_use_and_cannot_be_removed() {
    let (mut editor, unit, _, _) = sized_by_another_in_one_configuration();

    let used = editor.document().used_parameters();
    let removal = editor.apply(Transaction::single(
        "Delete unit",
        Edit::RemoveParameter { id: unit },
    ));

    assert!(used.contains(&unit));
    assert!(matches!(removal, Err(EditError::ParameterInUse { .. })));
    assert_eq!(
        editor.document().parameter_users(unit),
        ["Scaled configuration"]
    );
}

#[test]
fn deleting_a_parameter_named_by_an_inactive_configuration_writes_its_value_into_the_cell() {
    let (mut editor, unit, size, scaled) = sized_by_another_in_one_configuration();

    let deletion = editor.document().inline_parameter(unit).unwrap();

    editor.apply(deletion).unwrap();
    switch(&mut editor, scaled);

    let values = ParameterValues::evaluate(editor.document());

    assert!(editor.document().parameter(unit).is_none());
    assert_eq!(values.value(size).unwrap().value, 6.0);
}

#[test]
fn deleting_a_configured_parameter_drops_its_column_so_switching_still_works() {
    let (mut editor, _, size, scaled) = sized_by_another_in_one_configuration();
    let plain = editor.document().configurations().rows[0].id;
    let used = editor.document().used_parameters();

    let deletion = editor.document().inline_parameter(size).unwrap();

    editor.apply(deletion).unwrap();
    switch(&mut editor, scaled);
    switch(&mut editor, plain);

    assert!(used.contains(&size));
    assert!(editor.document().parameter(size).is_none());
    assert!(editor.document().configurations().values.is_empty());
    assert!(
        editor
            .document()
            .configurations()
            .rows
            .iter()
            .all(|row| row.settings.is_empty())
    );
}
