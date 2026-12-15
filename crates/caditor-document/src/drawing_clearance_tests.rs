use std::{
    collections::BTreeMap,
    f64::consts::{FRAC_PI_2, FRAC_PI_4, PI},
};

use caditor_geometry::{Aabb2, Point2, Vector2};
use caditor_kernel::{Curve2, EdgeName, Interval, Line2, ViewPiece, ViewSource};

use crate::{
    combine_tests::{block, evaluate},
    drawing_clearance::{LABEL_CLEARANCE, ValueGaps},
    drawing_dimensions_tests::{
        LINEAR_ARROW_LINES, annotated, annotated_in, clearance, dimension, disc_document,
        edge_along, edge_where, front, front_only, gap_between, laid_of, length_of,
        linear_broken_by_others, lines_of, near, value_of,
    },
    tally, *,
};

struct Block {
    from: f64,
    to: f64,
    depth: (f64, f64),
    height: f64,
}

fn standing(from: f64, to: f64, height: f64) -> Block {
    Block {
        from,
        to,
        depth: (0.0, 10.0),
        height,
    }
}

fn blocks_drawing(blocks: &[Block]) -> (Drawing, ViewLines) {
    let mut document = Document::default();

    let mut transaction = document.transaction("Build");

    let bodies = blocks
        .iter()
        .enumerate()
        .map(|(index, made)| {
            block(
                &mut transaction,
                &format!("Block {index}"),
                (made.from, made.depth.0),
                (made.to, made.depth.1),
                &format!("{} mm", made.height),
            )
        })
        .collect();

    document.apply(transaction.finish()).unwrap();

    let mut drawing = front_only(Drawing::new(DrawingId::from_raw(0), "Drawing 1".into()));

    drawing.bodies = bodies;
    drawing.scale = DrawingScale::Ratio(ScaleRatio::new(1, 1));

    let lines = lines_of(&document, &drawing, StandardView::Front);
    (drawing, lines)
}

fn upright_edge(lines: &ViewLines, at: f64, (low, high): (f64, f64)) -> EdgeName {
    edge_where(lines, |start, end| {
        near(start.x, at)
            && near(end.x, at)
            && near(start.y.min(end.y), low)
            && near(start.y.max(end.y), high)
    })
}

fn text_box(text: &SheetText) -> Aabb2 {
    Aabb2::from_points(text_corners(text)).unwrap()
}

fn margin() -> f64 {
    LABEL_CLEARANCE * DIMENSION_TEXT_HEIGHT / 2.0
}

fn clear_of_upright(text: &SheetText, x: f64) -> bool {
    let reach = text_box(text);
    x < reach.min().x - margin() || x > reach.max().x + margin()
}

fn note_at(id: u64, text: &str, plan: &SheetPlan, on_sheet: Point2) -> DrawingNote {
    DrawingNote {
        id: AnnotationId::from_raw(id),
        text: text.into(),
        at: note_place(plan, on_sheet),
        leader: None,
    }
}

fn laid_note(plan: &SheetPlan, id: u64) -> &SheetText {
    &plan
        .annotation(Annotation::Note(AnnotationId::from_raw(id)))
        .unwrap()
        .texts[0]
}

#[test]
fn a_value_that_would_sit_on_a_views_visible_line_slides_along_its_span_off_it() {
    let (mut drawing, lines) = blocks_drawing(&[
        standing(0.0, 40.0, 4.0),
        Block {
            depth: (20.0, 30.0),
            ..standing(18.0, 22.0, 20.0)
        },
    ]);

    let bar_top = edge_along(&lines, 4.0, (0.0, 40.0));
    let post = lines
        .pieces
        .iter()
        .find_map(|piece| match piece.source {
            ViewSource::Edge { solid, .. } if piece.curve.point(piece.range.start()).y > 19.0 => {
                Some(solid)
            }

            _ => None,
        })
        .unwrap();
    let mut without_post = lines.clone();

    without_post
        .pieces
        .retain(|piece| !matches!(piece.source, ViewSource::Edge { solid, .. } if solid == post));
    drawing.dimensions = vec![dimension(0, length_of(bar_top), Point2::new(20.0, 9.0))];

    let plan = annotated(&drawing, &lines);
    let unmoved = annotated(&drawing, &without_post);
    let placed = *plan.placed(front(StandardView::Front)).unwrap();

    let value = value_of(&plan, 0);
    let would = value_of(&unmoved, 0);
    let post_sides = [18.0, 22.0].map(|x| placed.on_sheet(Point2::new(x, 0.0)).x);

    assert!(near(would.at.x, placed.on_sheet(Point2::new(20.0, 0.0)).x));
    assert!(
        post_sides
            .iter()
            .all(|side| !clear_of_upright(would, *side))
    );
    assert!(post_sides.iter().all(|side| clear_of_upright(value, *side)));
    assert_eq!(value.at.y, would.at.y);
    assert_eq!(laid_of(&plan, 0).measure, laid_of(&unmoved, 0).measure);
}

#[test]
fn a_value_that_would_sit_on_another_dimensions_line_moves_off_it() {
    let (mut drawing, lines) =
        blocks_drawing(&[standing(0.0, 4.0, 30.0), standing(40.0, 80.0, 4.0)]);

    let post_side = upright_edge(&lines, 4.0, (0.0, 30.0));
    let bar_top = edge_along(&lines, 4.0, (40.0, 80.0));

    drawing.dimensions = vec![
        dimension(0, length_of(post_side), Point2::new(60.0, 15.0)),
        dimension(1, length_of(bar_top), Point2::new(60.0, 5.0)),
    ];

    let mut alone = drawing.clone();

    alone.dimensions.remove(0);

    let plan = annotated(&drawing, &lines);
    let unmoved = annotated(&alone, &lines);
    let placed = *plan.placed(front(StandardView::Front)).unwrap();

    let line_x = placed.on_sheet(Point2::new(60.0, 0.0)).x;
    let value = value_of(&plan, 1);
    let would = value_of(&unmoved, 1);

    assert!(laid_of(&plan, 0).marks.iter().any(|mark| matches!(
        mark,
        SheetMark::Line(from, to) if near(from.x, line_x) && near(to.x, line_x)
    )));
    assert!(gap_between(value_of(&plan, 0), would) >= clearance() - 1e-9);
    assert!(!clear_of_upright(would, line_x));
    assert!(clear_of_upright(value, line_x));
    assert_eq!(value.at.y, would.at.y);
}

fn stacked_on_one_bar(levels: (f64, f64)) -> (Drawing, ViewLines) {
    let (mut drawing, lines) = blocks_drawing(&[standing(0.0, 40.0, 4.0)]);

    let top = edge_along(&lines, 4.0, (0.0, 40.0));
    let bottom = edge_along(&lines, 0.0, (0.0, 40.0));

    drawing.dimensions = vec![
        dimension(0, length_of(top), Point2::new(20.0, levels.0)),
        dimension(1, length_of(bottom), Point2::new(20.0, levels.1)),
    ];
    (drawing, lines)
}

#[test]
fn a_value_with_no_clear_place_keeps_the_layout_the_user_gave_it() {
    let (mut drawing, lines) = stacked_on_one_bar((9.0, 10.0));

    let mut alone = drawing.clone();

    alone.dimensions.remove(0);

    let unmoved = annotated(&alone, &lines);

    drawing.notes = vec![note_at(
        2,
        "Every value along this span is crowded by this note",
        &unmoved,
        value_of(&unmoved, 1).at,
    )];

    let plan = annotated(&drawing, &lines);

    assert!(gap_between(laid_note(&plan, 2), value_of(&plan, 1)) < clearance());
    assert!(gap_between(value_of(&plan, 0), value_of(&plan, 1)) < clearance());
    assert_eq!(laid_of(&plan, 1).texts, laid_of(&unmoved, 1).texts);
    assert_eq!(
        laid_of(&plan, 1).marks,
        linear_broken_by_others(&plan, 1, &laid_of(&unmoved, 1).marks)
    );
}

#[test]
fn a_value_on_a_text_moves_onto_a_line_rather_than_stay_when_no_place_is_clear_of_both() {
    let (mut drawing, lines) = blocks_drawing(&[standing(0.0, 40.0, 4.0)]);
    let top = edge_along(&lines, 4.0, (0.0, 40.0));

    drawing.dimensions = vec![dimension(0, length_of(top), Point2::new(20.0, 2.0))];

    let unmoved = annotated(&drawing, &lines);
    let would = value_of(&unmoved, 0).clone();
    let top_on_sheet = unmoved
        .placed(front(StandardView::Front))
        .unwrap()
        .on_sheet(Point2::new(0.0, 4.0))
        .y;

    drawing.notes = vec![note_at(1, "Dry", &unmoved, would.at)];

    let plan = annotated(&drawing, &lines);
    let value = value_of(&plan, 0);
    let reach = text_box(value);

    assert!(reach.min().y < top_on_sheet && reach.max().y > top_on_sheet);
    assert!(gap_between(laid_note(&plan, 1), &would) < clearance());
    assert!(gap_between(laid_note(&plan, 1), value) >= clearance() - 1e-9);
    assert_eq!(value.at.y, would.at.y);
}

fn with_far_lines(lines: &ViewLines, count: usize) -> ViewLines {
    let mut crowded = lines.clone();
    let template = lines.pieces[0].clone();
    let columns = 50;

    crowded.pieces.extend((0..count).map(|index| {
        let column = (index % columns) as f64;
        let row = (index / columns) as f64;

        let from = Point2::new(column * 0.8, -20.0 - row * 0.4);

        ViewPiece {
            curve: Curve2::Line(Line2::through(from, from + Point2::new(0.5, 0.2)).unwrap()),
            range: Interval::new(0.0, 0.5).unwrap(),
            source: match template.source {
                ViewSource::Edge {
                    solid, edge, kind, ..
                } => ViewSource::Edge {
                    solid,
                    edge,
                    name: EdgeName::from_digest(1_000_000 + index as u128),
                    kind,
                },
                other => other,
            },
            ..template.clone()
        }
    }));
    crowded
}

#[test]
fn laying_out_beside_a_view_of_thousands_of_lines_tests_only_the_lines_near_each_value() {
    let (drawing, lines) = stacked_on_one_bar((9.0, 10.0));

    let some = with_far_lines(&lines, 2000);
    let more = with_far_lines(&lines, 4000);

    let (plan, tested) = tally::measure(|| annotated(&drawing, &some));
    let (again, tested_again) = tally::measure(|| annotated(&drawing, &more));

    let placed = *plan.placed(front(StandardView::Front)).unwrap();
    let farthest = more.pieces.last().unwrap();

    let far_end = placed.on_sheet(farthest.curve.point(farthest.range.end()));

    assert!(plan.frame.contains(far_end));
    assert_eq!(plan.annotations, again.annotations);
    assert_eq!(tested, tested_again);
    assert!(tested <= 32, "{tested} lines tested");
}

fn dragged_values(drawing: &Drawing, lines: &ViewLines, holding: bool) -> Vec<f64> {
    let extents = BTreeMap::from([(front(StandardView::Front), lines.bounds.unwrap())]);
    let drawn = DrawnLines::from([(front(StandardView::Front), lines)]);
    let mut held = ValuePlaces::default();
    let mut values = Vec::new();

    for step in 0..=72 {
        let mut moved = drawing.clone();

        moved.dimensions[1].place.y = 4.0 + f64::from(step) * 0.25;

        let mut plan = lay_out_sheet(&moved, &TitleFields::default(), &extents, &BTreeMap::new());

        let chosen = plan.annotate_holding(&moved, &drawn, &CalloutTexts::new(), &held);

        let value = value_of(&plan, 1);

        for other in [value_of(&plan, 0), laid_note(&plan, 2)] {
            assert!(gap_between(other, value) >= clearance() - 1e-9);
        }

        if holding {
            held = chosen;
        }

        values.push(value.at.x);
    }
    values
}

fn positions_taken(values: &[f64]) -> Vec<f64> {
    let mut taken: Vec<f64> = Vec::new();

    for value in values {
        if taken.last().is_none_or(|last| !near(*last, *value)) {
            taken.push(*value);
        }
    }
    taken
}

fn returns_to_a_dodge(taken: &[f64], placed: f64) -> bool {
    taken.iter().enumerate().any(|(index, value)| {
        !near(*value, placed)
            && taken
                .get(index + 2..)
                .is_some_and(|later| later.iter().any(|again| near(*again, *value)))
    })
}

#[test]
fn a_dimension_dragged_across_a_neighbour_keeps_its_dodge_rather_than_flip_back_and_forth() {
    let (mut drawing, lines) = blocks_drawing(&[standing(0.0, 80.0, 4.0)]);

    let top = edge_along(&lines, 4.0, (0.0, 80.0));
    let bottom = edge_along(&lines, 0.0, (0.0, 80.0));

    drawing.dimensions = vec![
        DrawingDimension {
            tolerance: Some(DimensionTolerance::Limits {
                upper: 0.1,
                lower: -0.1,
            }),
            ..dimension(0, length_of(top), Point2::new(40.0, 12.0))
        },
        dimension(1, length_of(bottom), Point2::new(40.0, 14.0)),
    ];

    let before_note = annotated(&drawing, &lines);
    let slid = value_of(&before_note, 1).at;

    drawing.notes = vec![note_at(2, "Dry", &before_note, slid)];

    let placed = before_note
        .placed(front(StandardView::Front))
        .unwrap()
        .on_sheet(Point2::new(40.0, 0.0))
        .x;
    let held = positions_taken(&dragged_values(&drawing, &lines, true));
    let afresh = positions_taken(&dragged_values(&drawing, &lines, false));

    assert!(slid.x > placed);
    assert!(returns_to_a_dodge(&afresh, placed), "{afresh:?}");
    assert!(!returns_to_a_dodge(&held, placed), "{held:?}");
    assert!(held.first().is_some_and(|first| near(*first, placed)));
    assert!(held.last().is_some_and(|last| near(*last, placed)));
    assert!(held.len() >= 3, "{held:?}");
}

fn grown(text: &SheetText) -> Aabb2 {
    let reach = text_box(text);
    Aabb2::from_point(reach.min() - Vector2::splat(margin()))
        .including(reach.max() + Vector2::splat(margin()))
}

fn enters((from, to): (Point2, Point2), around: Aabb2) -> bool {
    let inner = (
        around.min() + Vector2::splat(1e-6),
        around.max() - Vector2::splat(1e-6),
    );
    let along = to - from;
    let mut span: (f64, f64) = (0.0, 1.0);

    for (start, step, (least, most)) in [
        (from.x, along.x, (inner.0.x, inner.1.x)),
        (from.y, along.y, (inner.0.y, inner.1.y)),
    ] {
        if step == 0.0 {
            if start <= least || start >= most {
                return false;
            }

            continue;
        }

        let (first, second) = ((least - start) / step, (most - start) / step);

        span = (span.0.max(first.min(second)), span.1.min(first.max(second)));
    }
    span.0 < span.1
}

fn lines_at_height(laid: &SheetAnnotation, height: f64) -> Vec<(Point2, Point2)> {
    laid.marks
        .iter()
        .filter_map(|mark| match *mark {
            SheetMark::Line(from, to) if near(from.y, height) && near(to.y, height) => {
                Some((from, to))
            }

            _ => None,
        })
        .collect()
}

fn bar_and_post() -> (Drawing, ViewLines, [DrawingDimension; 2]) {
    let (drawing, lines) = blocks_drawing(&[standing(0.0, 40.0, 4.0), standing(60.0, 64.0, 30.0)]);

    let bar_top = edge_along(&lines, 4.0, (0.0, 40.0));
    let post_side = upright_edge(&lines, 60.0, (0.0, 30.0));

    let measures = [
        dimension(0, length_of(bar_top), Point2::new(20.0, 30.0 - 2.8)),
        dimension(1, length_of(post_side), Point2::new(-10.0, 15.0)),
    ];
    (drawing, lines, measures)
}

#[test]
fn a_later_dimensions_extension_line_through_an_earlier_value_is_broken_round_it() {
    let (mut drawing, lines, [bar, post]) = bar_and_post();

    drawing.dimensions = vec![bar, post];

    let mut only_bar = drawing.clone();
    let mut only_post = drawing.clone();

    only_bar.dimensions.remove(1);
    only_post.dimensions.remove(0);

    let plan = annotated(&drawing, &lines);
    let bar_alone = annotated(&only_bar, &lines);
    let post_alone = annotated(&only_post, &lines);
    let placed = *plan.placed(front(StandardView::Front)).unwrap();

    let level = placed.on_sheet(Point2::new(0.0, 30.0)).y;
    let around = grown(value_of(&plan, 0));
    let whole = lines_at_height(laid_of(&post_alone, 1), level);
    let broken = lines_at_height(laid_of(&plan, 1), level);

    let [(start, end)] = whole[..] else {
        panic!("one extension line at the post's top: {whole:?}");
    };
    let [first, second] = broken[..] else {
        panic!("the extension line in two pieces: {broken:?}");
    };
    let ends = |piece: (Point2, Point2)| [piece.0.x, piece.1.x];
    let gap_sides = [around.min().x, around.max().x];

    assert!(enters((start, end), around));
    assert!(around.min().y < level && around.max().y > level);
    assert!(!enters(first, around) && !enters(second, around));
    assert_eq!((first.0, second.1), (start, end));
    assert!(gap_sides.iter().all(|side| {
        ends(first)
            .iter()
            .chain(&ends(second))
            .any(|x| near(*x, *side))
    }));
    assert_eq!(
        laid_of(&plan, 1).marks.len(),
        laid_of(&post_alone, 1).marks.len() + 1
    );
    assert_eq!(laid_of(&plan, 1).texts, laid_of(&post_alone, 1).texts);
    assert_eq!(laid_of(&plan, 0), laid_of(&bar_alone, 0));
}

#[test]
fn a_value_nothing_else_crosses_leaves_every_mark_as_laid_out_even_over_its_own_lines() {
    let (mut drawing, lines, [bar, post]) = bar_and_post();
    let low_bar = DrawingDimension {
        place: Point2::new(20.0, 9.0),
        ..bar
    };
    let far_post = DrawingDimension {
        place: Point2::new(80.0, 15.0),
        ..post
    };

    drawing.dimensions = vec![low_bar, far_post];

    let mut only_bar = drawing.clone();
    let mut only_post = drawing.clone();
    let mut slid_over_its_end = only_bar.clone();

    only_bar.dimensions.remove(1);
    only_post.dimensions.remove(0);
    slid_over_its_end.dimensions[0].text_offset = -20.0;

    let plan = annotated(&drawing, &lines);
    let slid = annotated(&slid_over_its_end, &lines);
    let placed = *slid.placed(front(StandardView::Front)).unwrap();

    let own_end = placed.on_sheet(Point2::new(0.0, 9.0));
    let around = grown(value_of(&slid, 0));

    assert_eq!(laid_of(&plan, 0), laid_of(&annotated(&only_bar, &lines), 0));
    assert_eq!(
        laid_of(&plan, 1),
        laid_of(&annotated(&only_post, &lines), 1)
    );
    assert!(around.contains(own_end + Vector2::new(0.0, 1.0)));
    assert_eq!(laid_of(&slid, 0).marks, laid_of(&plan, 0).marks);
}

fn arrow_lines(laid: &SheetAnnotation) -> Vec<(Point2, Point2)> {
    laid.marks[laid.marks.len() - LINEAR_ARROW_LINES..]
        .iter()
        .map(|mark| match *mark {
            SheetMark::Line(from, to) => (from, to),
            other => panic!("an arrowhead is drawn in lines: {other:?}"),
        })
        .collect()
}

fn post_beside_bar() -> (Drawing, ViewLines, [DrawingDimension; 2]) {
    let (drawing, lines) = blocks_drawing(&[standing(20.0, 60.0, 4.0), standing(0.0, 4.0, 13.0)]);

    let bar_top = edge_along(&lines, 4.0, (20.0, 60.0));
    let post_side = upright_edge(&lines, 4.0, (0.0, 13.0));

    let measures = [
        dimension(0, length_of(bar_top), Point2::new(40.0, 9.0)),
        dimension(1, length_of(post_side), Point2::new(40.0, 6.5)),
    ];
    (drawing, lines, measures)
}

#[test]
fn a_later_dimensions_arrowhead_on_an_earlier_value_moves_that_value_clear() {
    let (mut drawing, lines, [bar, post]) = post_beside_bar();

    drawing.dimensions = vec![bar, post];

    let mut only_bar = drawing.clone();
    let mut only_post = drawing.clone();

    only_bar.dimensions.remove(1);
    only_post.dimensions.remove(0);

    let plan = annotated(&drawing, &lines);
    let bar_alone = annotated(&only_bar, &lines);
    let post_alone = annotated(&only_post, &lines);

    let arrows = arrow_lines(laid_of(&plan, 1));
    let would = grown(value_of(&bar_alone, 0));
    let value = grown(value_of(&plan, 0));

    assert_eq!(arrows, arrow_lines(laid_of(&post_alone, 1)));
    assert!(arrows.iter().any(|arrow| enters(*arrow, would)));
    assert!(arrows.iter().all(|arrow| !enters(*arrow, value)));
    assert_eq!(value_of(&plan, 0).at.y, value_of(&bar_alone, 0).at.y);
    assert_ne!(value_of(&plan, 0).at.x, value_of(&bar_alone, 0).at.x);
    assert_eq!(laid_of(&plan, 0).measure, laid_of(&bar_alone, 0).measure);
}

#[test]
fn a_value_every_place_of_which_is_under_an_arrowhead_keeps_the_layout_the_user_gave_it() {
    let (mut drawing, lines, [bar, post]) = post_beside_bar();

    drawing.dimensions = std::iter::once(bar)
        .chain((1..=19).map(|index| DrawingDimension {
            id: AnnotationId::from_raw(index),
            place: Point2::new(20.0 + 2.0 * index as f64, 6.5),
            ..post
        }))
        .collect();

    let mut only_bar = drawing.clone();

    only_bar.dimensions.truncate(1);

    let plan = annotated(&drawing, &lines);
    let bar_alone = annotated(&only_bar, &lines);

    let value = grown(value_of(&plan, 0));
    let landing = (1..=19)
        .filter(|id| {
            arrow_lines(laid_of(&plan, *id))
                .iter()
                .any(|arrow| enters(*arrow, value))
        })
        .count();

    assert!(landing >= 2, "{landing} arrowheads on the value");
    assert_eq!(laid_of(&plan, 0).texts, laid_of(&bar_alone, 0).texts);
}

#[test]
fn a_diameter_whose_arrowhead_would_fall_on_a_note_turns_its_leader_off_it() {
    let (document, disc) = disc_document();
    let mut drawing = Drawing::new(DrawingId::from_raw(0), "Drawing 1".into());

    drawing.bodies = vec![disc];
    drawing.views = [StandardView::Top].into_iter().collect();

    let top = lines_of(&document, &drawing, StandardView::Top);
    let circle = top
        .pieces
        .iter()
        .find_map(|piece| match (piece.source, &piece.curve) {
            (ViewSource::Edge { name, .. }, Curve2::Circle(_)) => Some(name),
            _ => None,
        })
        .unwrap();

    drawing.dimensions = vec![DrawingDimension {
        view: front(StandardView::Top),
        ..dimension(
            1,
            DimensionMeasure::Diameter(circle),
            Point2::new(20.0, 20.0),
        )
    }];

    let before = annotated_in(&drawing, StandardView::Top, &top);
    let far = match laid_of(&before, 1).measure {
        Some(SheetMeasure::Diameter { far, .. }) => far,
        other => panic!("a diameter is measured as one: {other:?}"),
    };

    drawing.notes = vec![note_at(0, "Dry", &before, far)];

    let after = annotated_in(&drawing, StandardView::Top, &top);
    let note = grown(laid_note(&after, 0));

    assert!(
        arrow_lines(laid_of(&before, 1))
            .iter()
            .any(|arrow| enters(*arrow, note))
    );
    assert!(
        arrow_lines(laid_of(&after, 1))
            .iter()
            .all(|arrow| !enters(*arrow, note))
    );
    assert!(gap_between(laid_note(&after, 0), value_of(&after, 1)) >= clearance() - 1e-9);
    assert_ne!(laid_of(&after, 1).measure, laid_of(&before, 1).measure);
}

fn gap_note(at: Point2, angle: f64) -> SheetAnnotation {
    SheetAnnotation {
        annotation: Annotation::Note(AnnotationId::from_raw(0)),
        marks: Vec::new(),
        texts: vec![SheetText {
            at,
            height: NOTE_TEXT_HEIGHT,
            content: "Gap".into(),
            anchor: TextAnchor::Middle,
            angle,
        }],
        measure: None,
        problem: None,
    }
}

fn local_to(text: &SheetText, point: Point2) -> (Vector2, Vector2) {
    let along = Vector2::from_angle(text.angle);
    let [low, _, high, _] = text_corners(text);

    let span = high - low;

    let half = Vector2::new(span.dot(along).abs(), span.dot(along.perp()).abs()) / 2.0
        + Vector2::splat(margin());
    let offset = point - (low + high) / 2.0;
    (
        Vector2::new(offset.dot(along), offset.dot(along.perp())),
        half,
    )
}

fn strictly_inside(text: &SheetText, point: Point2) -> bool {
    let (local, half) = local_to(text, point);
    local.x.abs() < half.x - 1e-6 && local.y.abs() < half.y - 1e-6
}

fn on_rim(text: &SheetText, point: Point2) -> bool {
    let (local, half) = local_to(text, point);

    let within = local.x.abs() <= half.x + 1e-9 && local.y.abs() <= half.y + 1e-9;
    within && (near(local.x.abs(), half.x) || near(local.y.abs(), half.y))
}

#[test]
fn a_line_or_arc_through_a_turned_value_is_broken_at_its_grown_box() {
    let note = gap_note(Point2::new(100.0, 100.0), PI / 6.0);
    let text = note.texts[0].clone();
    let gaps = ValueGaps::of(&[note], (Point2::splat(-1000.0), Point2::splat(1000.0)));

    let line = SheetMark::Line(Point2::new(80.0, 95.0), Point2::new(120.0, 105.0));
    let arc = SheetMark::Arc {
        center: Point2::new(100.0, 80.0),
        radius: 20.0,
        start: FRAC_PI_4,
        end: 3.0 * FRAC_PI_4,
    };
    let missed = SheetMark::Line(Point2::new(80.0, 60.0), Point2::new(120.0, 60.0));

    let line_pieces = gaps.broken(line, None);
    let arc_pieces = gaps.broken(arc, None);

    assert_eq!(gaps.broken(missed, None), vec![missed]);
    assert_eq!(
        gaps.broken(line, Some(Annotation::Note(AnnotationId::from_raw(0)))),
        vec![line]
    );

    let [
        SheetMark::Line(first_from, first_to),
        SheetMark::Line(second_from, second_to),
    ] = line_pieces[..]
    else {
        panic!("the line in two pieces: {line_pieces:?}");
    };

    assert_eq!(
        (first_from, second_to),
        (Point2::new(80.0, 95.0), Point2::new(120.0, 105.0))
    );
    assert!(on_rim(&text, first_to) && on_rim(&text, second_from));

    for step in 0..=100 {
        let share = f64::from(step) / 100.0;

        assert!(!strictly_inside(&text, first_from.lerp(first_to, share)));
        assert!(!strictly_inside(&text, second_from.lerp(second_to, share)));
    }

    let [
        SheetMark::Arc {
            start: first_start,
            end: first_end,
            ..
        },
        SheetMark::Arc {
            start: second_start,
            end: second_end,
            ..
        },
    ] = arc_pieces[..]
    else {
        panic!("the arc in two pieces: {arc_pieces:?}");
    };
    let on_arc = |angle: f64| Point2::new(100.0, 80.0) + Vector2::from_angle(angle) * 20.0;

    assert_eq!((first_start, second_end), (FRAC_PI_4, 3.0 * FRAC_PI_4));
    assert!(first_end < FRAC_PI_2 + PI / 6.0 && second_start > first_end);
    assert!(on_rim(&text, on_arc(first_end)) && on_rim(&text, on_arc(second_start)));

    for step in 0..=100 {
        let share = f64::from(step) / 100.0;

        assert!(!strictly_inside(
            &text,
            on_arc(first_start + (first_end - first_start) * share)
        ));
        assert!(!strictly_inside(
            &text,
            on_arc(second_start + (second_end - second_start) * share)
        ));
    }
}

struct Sectioned {
    drawing: Drawing,
    front: ViewLines,
    section: ViewLines,
}

fn sectioned_block() -> Sectioned {
    let mut document = Document::default();

    let mut transaction = document.transaction("Build");

    let body = block(&mut transaction, "Block", (0.0, 0.0), (40.0, 40.0), "30 mm");

    document.apply(transaction.finish()).unwrap();

    let mut drawing = front_only(Drawing::new(DrawingId::from_raw(0), "Drawing 1".into()));

    drawing.bodies = vec![body];
    drawing.scale = DrawingScale::Ratio(ScaleRatio::new(1, 1));
    drawing.sections = vec![SectionView {
        letter: 'A',
        parent: StandardView::Front,
        plane: SectionPlane::Yz,
        place: SectionPlace::Centre,
        reversed: false,
        extent: SectionExtent::Full,
    }];

    let evaluation = evaluate(&document, &mut Recompute::default());
    let bodies = drawn_bodies(&document, &evaluation, &drawing);

    let front = drawing_view(StandardView::Front, &bodies.solids()).unwrap();
    let cut = drawing.sections[0]
        .principal_cut(ResolvedPlace::Centre)
        .unwrap();
    let section = section_view(&drawing.sections[0], cut, &bodies.solids()).unwrap();
    Sectioned {
        drawing,
        front,
        section,
    }
}

fn sectioned_plan(sectioned: &Sectioned) -> SheetPlan {
    let section_view = DrawnView::Section('A');
    let extents = BTreeMap::from([
        (front(StandardView::Front), sectioned.front.bounds.unwrap()),
        (section_view, sectioned.section.bounds.unwrap()),
    ]);
    let cuts = BTreeMap::from([('A', sectioned.section.section.as_ref().unwrap().sheet_cut())]);
    let drawn = DrawnLines::from([
        (front(StandardView::Front), &sectioned.front),
        (section_view, &sectioned.section),
    ]);

    let mut plan = lay_out_sheet(&sectioned.drawing, &TitleFields::default(), &extents, &cuts);

    plan.annotate(&sectioned.drawing, &drawn, &CalloutTexts::new());
    plan
}

#[test]
fn section_hatching_under_a_value_stops_round_it() {
    let mut sectioned = sectioned_block();

    let bounds = sectioned.section.bounds.unwrap();
    let top = bounds.max().y;

    let top_edge = edge_where(&sectioned.section, |start, end| {
        near(start.y, top) && near(end.y, top)
    });

    sectioned.drawing.dimensions = vec![DrawingDimension {
        view: DrawnView::Section('A'),
        ..dimension(0, length_of(top_edge), bounds.center())
    }];

    let plan = sectioned_plan(&sectioned);
    let placed = *plan.placed(DrawnView::Section('A')).unwrap();

    let around = grown(value_of(&plan, 0));
    let everywhere = drawn_hatching(&sectioned.section, &placed, &ValueGaps::default());
    let gapped = drawn_hatching(&sectioned.section, &placed, &plan.value_gaps());

    assert!(laid_of(&plan, 0).problem.is_none());
    assert!(everywhere.iter().any(|segment| enters(*segment, around)));
    assert!(gapped.len() > everywhere.len());
    assert!(gapped.iter().all(|segment| !enters(*segment, around)));
}

#[test]
fn hatching_tests_only_the_values_near_each_of_its_lines() {
    let mut sectioned = sectioned_block();

    let plain = sectioned_plan(&sectioned);
    let placed = *plain.placed(DrawnView::Section('A')).unwrap();
    let far = plain.view_area.min() + Vector2::new(10.0, 10.0);

    let notes = |count: u64| -> Vec<DrawingNote> {
        (0..count)
            .map(|index| {
                note_at(
                    index,
                    "Far",
                    &plain,
                    far + Vector2::new(15.0 * (index % 10) as f64, 6.0 * (index / 10) as f64),
                )
            })
            .collect()
    };

    sectioned.drawing.notes = notes(20);

    let some = sectioned_plan(&sectioned);

    sectioned.drawing.notes = notes(40);

    let more = sectioned_plan(&sectioned);

    let (with_some, tested) =
        tally::measure(|| drawn_hatching(&sectioned.section, &placed, &some.value_gaps()));
    let (with_more, tested_again) =
        tally::measure(|| drawn_hatching(&sectioned.section, &placed, &more.value_gaps()));

    assert_eq!(more.annotations.len(), 40);
    assert_eq!(with_some, with_more);
    assert_eq!(tested, tested_again);
}
