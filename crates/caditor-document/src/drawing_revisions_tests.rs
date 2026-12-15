use std::collections::BTreeMap;

use caditor_geometry::{Aabb2, Point2};

use crate::*;

fn revision(mark: &str, description: &str) -> DrawingRevision {
    DrawingRevision {
        mark: mark.to_owned(),
        description: description.to_owned(),
        date: "2026-12-14".to_owned(),
        approved: "J. Smith".to_owned(),
    }
}

fn drawn(document: &mut Document) -> DrawingId {
    let (transaction, id) = document.adding_drawing(Vec::new()).unwrap();

    document.apply(transaction).unwrap();
    id
}

fn revisions_of(document: &Document, id: DrawingId) -> Vec<DrawingRevision> {
    document.drawing(id).unwrap().revisions.clone()
}

fn front_extents() -> BTreeMap<DrawnView, Aabb2> {
    BTreeMap::from([(
        DrawnView::Standard(StandardView::Front),
        Aabb2::from_point(Point2::ZERO).including(Point2::new(100.0, 40.0)),
    )])
}

#[test]
fn revisions_are_added_changed_and_deleted_each_in_one_undoable_change() {
    let mut document = Document::default();

    let id = drawn(&mut document);

    let added = document
        .changing_drawing(id, "Add revision", |drawing| {
            let mut first = drawing.new_revision("  2026-12-01 ".to_owned());

            first.description = "First   issue\n".to_owned();
            drawing.revisions.push(first);
        })
        .unwrap();
    let undo_add = document.apply(added).unwrap();

    assert_eq!(
        revisions_of(&document, id),
        [DrawingRevision {
            mark: "A".to_owned(),
            description: "First issue".to_owned(),
            date: "2026-12-01".to_owned(),
            approved: String::new(),
        }]
    );

    let changed = document
        .changing_drawing(id, "Change revision", |drawing| {
            if let Some(first) = drawing.revisions.first_mut() {
                first.approved = "J. Smith".to_owned();
            }
        })
        .unwrap();
    let undo_change = document.apply(changed).unwrap();

    assert_eq!(revisions_of(&document, id)[0].approved, "J. Smith");

    let deleted = document
        .changing_drawing(id, "Delete revision", |drawing| drawing.revisions.clear())
        .unwrap();
    let undo_delete = document.apply(deleted).unwrap();

    assert!(revisions_of(&document, id).is_empty());

    document.apply(undo_delete).unwrap();

    assert_eq!(revisions_of(&document, id)[0].approved, "J. Smith");

    document.apply(undo_change).unwrap();

    assert_eq!(revisions_of(&document, id)[0].approved, "");

    document.apply(undo_add).unwrap();

    assert!(revisions_of(&document, id).is_empty());
}

#[test]
fn a_revision_without_a_mark_too_long_or_past_the_most_is_refused_in_words() {
    let mut document = Document::default();

    let id = drawn(&mut document);

    let unmarked = document.changing_drawing(id, "Add revision", |drawing| {
        drawing.revisions.push(revision("  ", "Hole widened"));
    });
    let overlong = document.changing_drawing(id, "Add revision", |drawing| {
        drawing.revisions.push(revision(
            "B",
            &"x".repeat(MAX_REVISION_DESCRIPTION_CHARS + 1),
        ));
    });
    let too_many = document.changing_drawing(id, "Add revision", |drawing| {
        drawing.revisions = (0..=MAX_REVISIONS)
            .map(|number| revision(&number.to_string(), ""))
            .collect();
    });

    assert_eq!(unmarked.unwrap_err(), EditError::RevisionMarkEmpty);
    assert_eq!(
        overlong.unwrap_err(),
        EditError::RevisionTooLong {
            field: RevisionField::Description,
            length: MAX_REVISION_DESCRIPTION_CHARS + 1,
        }
    );
    assert_eq!(
        too_many.unwrap_err().to_string(),
        format!(
            "A drawing's revision table holds at most {MAX_REVISIONS} revisions, and 'Drawing 1' \
             would have {}. Delete one first.",
            MAX_REVISIONS + 1
        )
    );
}

#[test]
fn the_next_revision_mark_follows_the_newest_one() {
    let after = |marks: &[&str]| {
        let revisions: Vec<DrawingRevision> = marks.iter().map(|mark| revision(mark, "")).collect();
        next_revision_mark(&revisions)
    };

    assert_eq!(after(&[]), "A");
    assert_eq!(after(&["A"]), "B");
    assert_eq!(after(&["A", "Z"]), "AA");
    assert_eq!(after(&["AZ"]), "BA");
    assert_eq!(after(&["c"]), "d");
    assert_eq!(after(&["1"]), "2");
    assert_eq!(after(&["09"]), "10");
    assert_eq!(after(&["A", "B", "Draft 2"]), "4");
}

#[test]
fn the_revision_table_stands_above_the_title_block_newest_on_top() {
    let mut drawing = Drawing::new(DrawingId::from_raw(0), "Drawing 1".into());
    let extents = front_extents();

    let bare = lay_out_sheet(
        &drawing,
        &TitleFields::default(),
        &extents,
        &BTreeMap::new(),
    );

    drawing.revisions = vec![revision("A", "First issue"), revision("B", "Hole widened")];

    let properties = ModelProperties {
        revision: "7".into(),
        ..ModelProperties::default()
    };
    let fields = TitleFields::of(&properties, "Bracket", &drawing);
    let plan = lay_out_sheet(&drawing, &fields, &extents, &BTreeMap::new());
    let table = plan.revision_table.unwrap();
    let height_of = |content: &str| {
        plan.texts
            .iter()
            .find(|text| text.content == content)
            .unwrap_or_else(|| panic!("no text {content}"))
            .at
            .y
    };
    let block_top = plan.frame.min().y + TITLE_BLOCK_HEIGHT;

    assert_eq!(bare.revision_table, None);
    assert_eq!(fields.revision, "B");
    assert!((table.min().y - block_top).abs() < 1e-9);
    assert!((table.size().y - 3.0 * REVISION_ROW).abs() < 1e-9);
    assert!((table.size().x - TITLE_BLOCK_WIDTH).abs() < 1e-9);
    assert!((table.max().x - plan.frame.max().x).abs() < 1e-9);
    assert!(height_of("Rev.") < height_of("First issue"));
    assert!(height_of("First issue") < height_of("Hole widened"));

    for caption in ["Rev.", "Description", "Date", "Approved"] {
        assert!(table.contains(Point2::new(table.center().x, height_of(caption))));
    }

    assert_eq!(
        plan.texts
            .iter()
            .filter(|text| text.content == "J. Smith")
            .count(),
        2
    );
    assert!(plan.texts.iter().filter(|text| text.content == "B").count() >= 2);
    assert!(plan.layout_area.min().y >= table.max().y);
    assert!((plan.layout_area.min().y - bare.layout_area.min().y - table.size().y).abs() < 1e-9);
    assert_eq!(plan.view_area, bare.view_area);
    assert_eq!(bare.layout_area, bare.view_area);
    assert_eq!(plan.marks.len(), bare.marks.len() + 3 + 2 + 3);

    for placed in &plan.views {
        assert!(placed.extent.min().y >= table.max().y);
    }
}

#[test]
fn a_drawing_without_revisions_keeps_the_model_revision_in_its_title_block() {
    let drawing = Drawing::new(DrawingId::from_raw(0), "Drawing 1".into());
    let properties = ModelProperties {
        revision: "7".into(),
        ..ModelProperties::default()
    };

    let fields = TitleFields::of(&properties, "Bracket", &drawing);

    assert_eq!(fields.revision, "7");
}

#[test]
fn an_overlong_revision_description_is_cut_in_its_cell() {
    let mut drawing = Drawing::new(DrawingId::from_raw(0), "Drawing 1".into());

    drawing.revisions = vec![revision("A", &"Widened ".repeat(20))];

    let plan = lay_out_sheet(
        &drawing,
        &TitleFields::default(),
        &front_extents(),
        &BTreeMap::new(),
    );
    let cut = plan
        .texts
        .iter()
        .find(|text| text.content.starts_with("Widened"))
        .unwrap();

    assert!(cut.content.ends_with('…'));
    assert!(text_width(&cut.content, cut.height) <= 95.0 - 3.0);
}

#[test]
fn twenty_revisions_still_leave_room_for_views_on_a_landscape_a4_sheet() {
    let mut drawing = Drawing::new(DrawingId::from_raw(0), "Drawing 1".into());

    drawing.size = SheetSize::A4;
    drawing.revisions = (0..MAX_REVISIONS)
        .map(|number| revision(&number.to_string(), "Change"))
        .collect();

    let plan = lay_out_sheet(
        &drawing,
        &TitleFields::default(),
        &front_extents(),
        &BTreeMap::new(),
    );

    assert!(plan.layout_area.size().y > 0.0);
    assert!(plan.revision_table.unwrap().max().y < plan.frame.max().y);
}

#[test]
fn adding_revisions_leaves_views_and_notes_placed_by_hand_where_they_stand() {
    let mut drawing = Drawing::new(DrawingId::from_raw(0), "Drawing 1".into());
    let front = DrawnView::Standard(StandardView::Front);
    let extents = BTreeMap::from([
        (
            front,
            Aabb2::from_point(Point2::ZERO).including(Point2::new(100.0, 40.0)),
        ),
        (
            DrawnView::Standard(StandardView::Top),
            Aabb2::from_point(Point2::ZERO).including(Point2::new(100.0, 60.0)),
        ),
    ]);

    drawing.views = [StandardView::Front, StandardView::Top]
        .into_iter()
        .collect();
    drawing.scale = DrawingScale::Ratio(ScaleRatio::new(1, 1));
    drawing.positions.insert(front, Point2::new(60.0, -80.0));

    let note = drawing.new_annotation_id();

    drawing.notes.push(DrawingNote {
        id: note,
        text: "Break all edges".to_owned(),
        at: Point2::new(-100.0, -90.0),
        leader: None,
    });

    let laid_out = |drawing: &Drawing| {
        let mut plan = lay_out_sheet(drawing, &TitleFields::default(), &extents, &BTreeMap::new());

        plan.annotate(drawing, &BTreeMap::new(), &BTreeMap::new());
        plan
    };
    let note_at = |plan: &SheetPlan| {
        plan.annotations
            .iter()
            .flat_map(|laid| &laid.texts)
            .find(|text| text.content == "Break all edges")
            .unwrap()
            .at
    };
    let bare = laid_out(&drawing);

    drawing.revisions = (0..5)
        .map(|number| revision(&number.to_string(), "Change"))
        .collect();

    let revised = laid_out(&drawing);
    let table = revised.revision_table.unwrap();
    let extent = |plan: &SheetPlan, view: StandardView| {
        plan.placed(DrawnView::Standard(view)).unwrap().extent
    };
    let same = |left: Point2, right: Point2| left.distance(right) < 1e-9;

    for view in [StandardView::Front, StandardView::Top] {
        let (before, after) = (extent(&bare, view), extent(&revised, view));

        assert!(same(before.min(), after.min()), "{view:?}");
        assert!(same(before.max(), after.max()), "{view:?}");
    }

    assert!(same(note_at(&revised), note_at(&bare)));
    assert!(extent(&revised, StandardView::Front).min().y < table.max().y);
}
