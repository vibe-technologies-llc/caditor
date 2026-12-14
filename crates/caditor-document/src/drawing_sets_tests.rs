use caditor_geometry::{Point2, Point3, Vector2};
use caditor_kernel::{Curve2, EdgeName, Interval, Line2, ViewPiece, ViewSource};

use crate::{
    combine_tests::pair,
    drawing_callouts_tests::plate_drawing,
    drawing_dimensions_tests::{annotated, edge_where, front, front_only, lines_of, near},
    *,
};

const UPRIGHTS: u128 = 900_000;

fn with_uprights(lines: &ViewLines, at: &[f64]) -> (ViewLines, Vec<EdgeName>) {
    let mut widened = lines.clone();
    let template = lines
        .pieces
        .iter()
        .find(|piece| matches!(piece.source, ViewSource::Edge { .. }))
        .unwrap()
        .clone();
    let mut names = Vec::new();

    for (index, x) in at.iter().enumerate() {
        let name = EdgeName::from_digest(UPRIGHTS + index as u128);
        let ViewSource::Edge {
            solid, edge, kind, ..
        } = template.source
        else {
            panic!("the template is an edge");
        };

        widened.pieces.push(ViewPiece {
            curve: Curve2::Line(
                Line2::through(Point2::new(*x, 0.0), Point2::new(*x, 4.0)).unwrap(),
            ),
            range: Interval::new(0.0, 4.0).unwrap(),
            source: ViewSource::Edge {
                solid,
                edge,
                name,
                kind,
            },
            ..template.clone()
        });
        names.push(name);
    }
    (widened, names)
}

fn bottom_of(edge: EdgeName) -> EdgePoint {
    EdgePoint {
        edge,
        spot: EdgeSpot::Start,
    }
}

fn set_of(
    kind: DimensionSetKind,
    origin: EdgePoint,
    members: Vec<EdgePoint>,
    place: Point2,
) -> DimensionSet {
    DimensionSet {
        id: AnnotationId::from_raw(0),
        view: front(StandardView::Front),
        kind,
        axis: SetAxis::Horizontal,
        origin,
        members,
        place,
        decimals: DEFAULT_DIMENSION_DECIMALS,
    }
}

struct Laid {
    plan: SheetPlan,
    scale: f64,
}

fn laid_set(set: DimensionSet, lines: &ViewLines) -> Laid {
    let pair = pair();
    let mut drawing = front_only(plate_drawing(&pair));

    drawing.dimension_sets = vec![set];

    let plan = annotated(&drawing, lines);
    let scale = plan.placed(front(StandardView::Front)).unwrap().scale;
    Laid { plan, scale }
}

fn plate_lines() -> ViewLines {
    let pair = pair();
    let drawing = front_only(plate_drawing(&pair));

    lines_of(&pair.document, &drawing, StandardView::Front)
}

fn left_edge(lines: &ViewLines) -> EdgeName {
    edge_where(lines, |start, end| near(start.x, 0.0) && near(end.x, 0.0))
}

fn set_parts(plan: &SheetPlan) -> Vec<&SheetAnnotation> {
    plan.annotations
        .iter()
        .filter(|laid| laid.annotation == Annotation::DimensionSet(AnnotationId::from_raw(0)))
        .collect()
}

fn line_level(laid: &SheetAnnotation) -> f64 {
    match laid.measure {
        Some(SheetMeasure::Linear { line, .. }) => line.y,
        other => panic!("a linear measure, found {other:?}"),
    }
}

#[test]
fn baseline_dimensions_measure_each_point_from_the_origin_stacked_at_the_iso_spacing() {
    let plate = plate_lines();
    let (lines, uprights) = with_uprights(&plate, &[12.0, 5.0]);
    let origin = bottom_of(left_edge(&lines));
    let right = edge_where(&lines, |start, end| {
        near(start.x, 20.0) && near(end.x, 20.0)
    });

    let set = set_of(
        DimensionSetKind::Baseline,
        origin,
        vec![
            bottom_of(right),
            bottom_of(uprights[0]),
            bottom_of(uprights[1]),
        ],
        Point2::new(10.0, -3.0),
    );
    let Laid { plan, .. } = laid_set(set, &lines);
    let parts = set_parts(&plan);
    let values: Vec<String> = parts.iter().map(|laid| laid.content()).collect();
    let levels: Vec<f64> = parts.iter().map(|laid| line_level(laid)).collect();

    assert_eq!(values, ["5", "12", "20"]);
    assert!(parts.iter().all(|laid| laid.problem.is_none()));
    assert!(near(levels[0] - levels[1], BASELINE_SPACING));
    assert!(near(levels[1] - levels[2], BASELINE_SPACING));
    assert!(
        parts
            .iter()
            .flat_map(|laid| &laid.texts)
            .all(|text| near(text.angle, 0.0))
    );
}

#[test]
fn a_baseline_set_above_its_points_stacks_upward_and_a_vertical_one_measures_heights() {
    let plate = plate_lines();
    let (lines, uprights) = with_uprights(&plate, &[8.0]);
    let origin = bottom_of(left_edge(&lines));
    let right = edge_where(&lines, |start, end| {
        near(start.x, 20.0) && near(end.x, 20.0)
    });
    let top = edge_where(&lines, |start, end| near(start.y, 4.0) && near(end.y, 4.0));

    let above = set_of(
        DimensionSetKind::Baseline,
        origin,
        vec![bottom_of(right), bottom_of(uprights[0])],
        Point2::new(10.0, 9.0),
    );
    let Laid { plan, .. } = laid_set(above, &lines);
    let levels: Vec<f64> = set_parts(&plan)
        .iter()
        .map(|laid| line_level(laid))
        .collect();

    assert!(near(levels[1] - levels[0], BASELINE_SPACING));

    let bottom = edge_where(&lines, |start, end| near(start.y, 0.0) && near(end.y, 0.0));
    let heights = DimensionSet {
        axis: SetAxis::Vertical,
        ..set_of(
            DimensionSetKind::Baseline,
            bottom_of(bottom),
            vec![bottom_of(top)],
            Point2::new(-6.0, 2.0),
        )
    };
    let Laid { plan, .. } = laid_set(heights, &lines);
    let parts = set_parts(&plan);

    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0].content(), "4");
}

fn ordinate_ends(laid: &SheetAnnotation) -> (Point2, Point2) {
    let SheetMark::Line(_, end) = *laid.marks.last().unwrap() else {
        panic!("an ordinate ends in a line");
    };
    let SheetMark::Line(start, _) = *laid.marks.first().unwrap() else {
        panic!("an ordinate starts with a line");
    };
    (start, end)
}

#[test]
fn ordinate_dimensions_give_each_point_its_coordinate_from_a_zero_at_the_origin() {
    let plate = plate_lines();
    let (lines, uprights) = with_uprights(&plate, &[12.0, 5.0]);
    let origin = bottom_of(left_edge(&lines));
    let right = edge_where(&lines, |start, end| {
        near(start.x, 20.0) && near(end.x, 20.0)
    });

    let set = set_of(
        DimensionSetKind::Ordinate,
        origin,
        vec![
            bottom_of(right),
            bottom_of(uprights[0]),
            bottom_of(uprights[1]),
        ],
        Point2::new(10.0, 8.0),
    );
    let Laid { plan, scale } = laid_set(set, &lines);
    let placed = *plan.placed(front(StandardView::Front)).unwrap();
    let level = placed.on_sheet(Point2::new(0.0, 8.0)).y;
    let parts = set_parts(&plan);
    let values: Vec<String> = parts.iter().map(|laid| laid.content()).collect();

    assert_eq!(values, ["0", "5", "12", "20"]);

    for (laid, x) in parts.iter().zip([0.0, 5.0, 12.0, 20.0]) {
        let (start, end) = ordinate_ends(laid);
        let text = laid.text().unwrap();
        let near_end = text.at.y - text_width(&text.content, text.height) / 2.0;

        assert_eq!(laid.marks.len(), 1);
        assert_eq!(laid.measure, None);
        assert!(near(start.x, placed.on_sheet(Point2::new(x, 0.0)).x));
        assert!(near(end.x, start.x));
        assert!(near(end.y, level));
        assert!(near(text.at.x, end.x));
        assert!(near(text.angle, std::f64::consts::FRAC_PI_2));
        assert!(near(near_end - level, 0.5 * DIMENSION_TEXT_HEIGHT));
    }

    assert!(scale > 0.0);
}

#[test]
fn ordinate_values_too_close_are_spread_apart_and_their_lines_jogged() {
    let plate = plate_lines();
    let (lines, uprights) = with_uprights(&plate, &[10.0, 10.1, 10.2]);
    let origin = bottom_of(left_edge(&lines));

    let set = set_of(
        DimensionSetKind::Ordinate,
        origin,
        uprights.iter().map(|edge| bottom_of(*edge)).collect(),
        Point2::new(10.0, 8.0),
    );
    let Laid { plan, scale } = laid_set(set, &lines);
    let placed = *plan.placed(front(StandardView::Front)).unwrap();
    let level = placed.on_sheet(Point2::new(0.0, 8.0)).y;
    let parts = set_parts(&plan);
    let spots: Vec<f64> = parts.iter().map(|laid| laid.text().unwrap().at.x).collect();
    let crowded = placed.on_sheet(Point2::new(10.1, 0.0)).x;

    assert!(0.2 * scale < 2.0 * ORDINATE_PITCH);
    assert_eq!(parts[0].marks.len(), 1);
    assert!(
        spots
            .windows(2)
            .all(|pair| pair[1] - pair[0] >= ORDINATE_PITCH - 1e-9)
    );
    assert!(near((spots[1] + spots[2] + spots[3]) / 3.0, crowded));

    for (laid, x) in parts.iter().skip(1).zip([10.0, 10.1, 10.2]) {
        let point = placed.on_sheet(Point2::new(x, 0.0));
        let (start, end) = ordinate_ends(laid);
        let text = laid.text().unwrap();

        assert!(near(start.x, point.x));
        assert!(near(end.x, text.at.x));
        assert!(near(end.y, level));

        if !near(text.at.x, point.x) {
            assert_eq!(laid.marks.len(), 3);

            let SheetMark::Line(knee, _) = laid.marks[2] else {
                panic!("a jogged ordinate ends straight");
            };

            assert!(near(level - knee.y, JOG_LEG * DIMENSION_TEXT_HEIGHT));
        }
    }

    assert!(!near(spots[1], placed.on_sheet(Point2::new(10.0, 0.0)).x));
}

#[test]
fn values_are_spread_apart_as_little_as_they_can_be() {
    assert_eq!(
        spread_apart(&[0.0, 1.0, 2.0, 20.0], 5.0),
        [-4.0, 1.0, 6.0, 20.0]
    );
    assert_eq!(spread_apart(&[0.0, 10.0, 20.0], 5.0), [0.0, 10.0, 20.0]);
    assert_eq!(spread_apart(&[0.0, 0.0], 4.0), [-2.0, 2.0]);
    assert!(spread_apart(&[], 5.0).is_empty());
}

#[test]
fn a_member_whose_edge_is_gone_is_shown_lost_while_the_rest_stand() {
    let lines = plate_lines();
    let origin = bottom_of(left_edge(&lines));
    let right = edge_where(&lines, |start, end| {
        near(start.x, 20.0) && near(end.x, 20.0)
    });
    let gone = bottom_of(EdgeName::from_digest(4242));

    for kind in DimensionSetKind::ALL {
        let set = set_of(
            kind,
            origin,
            vec![gone, bottom_of(right)],
            Point2::new(10.0, -3.0),
        );
        let Laid { plan, .. } = laid_set(set.clone(), &lines);
        let parts = set_parts(&plan);
        let lost: Vec<&&SheetAnnotation> =
            parts.iter().filter(|laid| laid.problem.is_some()).collect();

        assert_eq!(lost.len(), 1, "{kind:?}");
        assert_eq!(lost[0].problem, Some(AnnotationProblem::EdgeGone));
        assert_eq!(lost[0].content(), "?");
        assert!(
            parts
                .iter()
                .any(|laid| laid.problem.is_none() && laid.content() == "20")
        );

        let orphaned = DimensionSet {
            origin: gone,
            members: vec![bottom_of(right)],
            ..set
        };
        let Laid { plan, .. } = laid_set(orphaned, &lines);
        let parts = set_parts(&plan);

        assert!(!parts.is_empty());
        assert!(
            parts
                .iter()
                .all(|laid| laid.problem == Some(AnnotationProblem::EdgeGone))
        );
    }
}

#[test]
fn a_set_is_added_undoably_checked_moved_and_carried_by_a_scaled_model() {
    let pair = pair();
    let mut editor = Editor::new(pair.document.clone());

    let (transaction, id) = editor.document().adding_drawing(Vec::new()).unwrap();

    editor.apply(transaction).unwrap();

    let lines = plate_lines();
    let origin = bottom_of(left_edge(&lines));
    let right = bottom_of(edge_where(&lines, |start, end| {
        near(start.x, 20.0) && near(end.x, 20.0)
    }));

    let set = set_of(
        DimensionSetKind::Baseline,
        origin,
        vec![right],
        Point2::new(10.0, -3.0),
    );

    let refused = |members: Vec<EdgePoint>| {
        editor
            .document()
            .changing_drawing(id, "Add dimension set", |drawing| {
                drawing.dimension_sets.push(DimensionSet {
                    members: members.clone(),
                    ..set.clone()
                });
            })
            .unwrap_err()
    };

    assert_eq!(refused(Vec::new()), EditError::DimensionSetEmpty);
    assert_eq!(
        refused(vec![right, right]),
        EditError::DimensionSetPointRepeated
    );
    assert_eq!(refused(vec![origin]), EditError::DimensionSetPointRepeated);
    assert_eq!(
        refused(vec![right; MAX_DIMENSION_SET_MEMBERS + 1]),
        EditError::DimensionSetTooLarge {
            members: MAX_DIMENSION_SET_MEMBERS + 1
        }
    );

    let adding = editor
        .document()
        .changing_drawing(id, "Add dimension set", |drawing| {
            let number = drawing.new_annotation_id();

            drawing.dimension_sets.push(DimensionSet {
                id: number,
                ..set.clone()
            });
        })
        .unwrap();

    editor.apply(adding).unwrap();

    let drawing = editor.document().drawing(id).unwrap().clone();
    let added = Annotation::DimensionSet(drawing.dimension_sets[0].id);

    assert!(drawing.has_annotation(added));
    assert_eq!(drawing.annotation_count(), 1);
    assert_eq!(drawing.first_free_annotation(), 1);

    editor.undo().unwrap();

    assert!(
        editor
            .document()
            .drawing(id)
            .unwrap()
            .dimension_sets
            .is_empty()
    );

    let Laid { plan, scale } = laid_set(set.clone(), &lines);
    let mut moved = front_only(plate_drawing(&pair));

    moved.dimension_sets = vec![set.clone()];
    plan.moved_annotation(&mut moved, added, Vector2::new(0.0, 10.0));

    let bounds = plan.annotation_bounds(added).unwrap();

    assert!(near(moved.dimension_sets[0].place.y, -3.0 + 10.0 / scale));
    assert!(set_parts(&plan).iter().all(|laid| {
        laid.bounds()
            .is_some_and(|part| bounds.contains(part.min()) && bounds.contains(part.max()))
    }));

    let mut document = pair.document.clone();

    let mut drawings = document.drawings().clone();

    drawings.drawings.push(moved);
    document
        .apply(Transaction::single(
            "Drawings",
            Edit::SetDrawings {
                drawings: Box::new(drawings),
            },
        ))
        .unwrap();

    let scaled = document
        .scaled(&ModelScale {
            factor: 2.0,
            centre: Point3::ZERO,
            values: ScaledValues::Plain,
        })
        .unwrap();

    document.apply(scaled.transaction).unwrap();

    let kept = &document.drawings().drawings[0].dimension_sets[0];

    assert!(near(kept.place.x, 20.0));
    assert!(near(kept.place.y, 2.0 * (-3.0 + 10.0 / scale)));
}

#[test]
fn a_set_takes_the_axis_its_place_lies_across() {
    let points = [Point2::new(0.0, 0.0), Point2::new(20.0, 4.0)];

    assert_eq!(
        SetAxis::from_place(&points, Point2::new(10.0, -5.0)),
        SetAxis::Horizontal
    );
    assert_eq!(
        SetAxis::from_place(&points, Point2::new(-5.0, 2.0)),
        SetAxis::Vertical
    );
    assert_eq!(
        SetAxis::from_place(&points, Point2::new(30.0, 30.0)),
        SetAxis::Horizontal
    );
    assert_eq!(
        default_set_place(&points, SetAxis::Horizontal, 2.0),
        Point2::new(10.0, -SET_STANDOFF / 2.0)
    );
    assert_eq!(
        default_set_place(&points, SetAxis::Vertical, 1.0),
        Point2::new(-SET_STANDOFF, 2.0)
    );
    assert_eq!(
        set_value_text(DimensionSetKind::Ordinate, -2.5, 2),
        "\u{2212}2.5"
    );
    assert_eq!(set_value_text(DimensionSetKind::Ordinate, -0.001, 2), "0");
    assert_eq!(set_value_text(DimensionSetKind::Baseline, -2.5, 2), "2.5");
}
