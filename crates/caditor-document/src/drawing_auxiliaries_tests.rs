use std::{collections::BTreeMap, f64::consts::SQRT_2};

use caditor_expression::Expression;
use caditor_geometry::{Aabb2, Plane, Point2, Point3, Vector2, Vector3};
use caditor_kernel::{Curve2, FaceName, FaceReference, Visibility};
use caditor_sketch::Sketch;

use crate::{combine_tests::evaluate, *};

const SLOPE: Vector3 = Vector3::new(SQRT_2 / 2.0, 0.0, SQRT_2 / 2.0);

struct Wedge {
    document: Document,
    outline: FeatureId,
    body: FeatureId,
}

fn polygon(corners: &[(f64, f64)]) -> Sketch {
    let mut sketch = Sketch::new(Plane::XZ);

    for (index, corner) in corners.iter().enumerate() {
        let next = corners[(index + 1) % corners.len()];

        sketch.add_line(Point2::new(corner.0, corner.1), Point2::new(next.0, next.1));
    }
    sketch
}

fn wedge_outline() -> Sketch {
    polygon(&[
        (30.0, 20.0),
        (0.0, 20.0),
        (0.0, 0.0),
        (40.0, 0.0),
        (40.0, 10.0),
    ])
}

fn wedge() -> Wedge {
    let mut document = Document::default();

    let mut transaction = document.transaction("Build");

    let outline = transaction.add_feature("Wedge outline", FeatureKind::from(wedge_outline()));
    let body = transaction.add_feature(
        "Wedge",
        FeatureKind::Solid(SolidFeature::Extrude(Extrude {
            sketch: outline,
            regions: RegionChoice::All,
            extent: ExtrudeExtent::one_side(Expression::parse_stored("15 mm").unwrap(), false),
            operation: BodyOperation::NewBody,
            start: None,
            other_bodies: Vec::new(),
            taper: None,
            wall: None,
            direction: None,
        })),
    );

    document.apply(transaction.finish()).unwrap();
    Wedge {
        document,
        outline,
        body,
    }
}

fn slope_face(wedge: &Wedge) -> FaceAttachment {
    let evaluation = evaluate(&wedge.document, &mut Recompute::default());
    let solid = &evaluation
        .body_result(wedge.body)
        .unwrap()
        .solid()
        .unwrap()
        .solid;

    solid
        .faces()
        .filter_map(|(face, _)| FaceAttachment::capture(wedge.body, solid, face))
        .find(|(_, plane)| (plane.normal() - SLOPE).length() < 1e-9)
        .map(|(attachment, _)| attachment)
        .unwrap()
}

fn auxiliary(letter: char, parent: StandardView, face: FaceAttachment) -> AuxiliaryView {
    AuxiliaryView {
        letter,
        parent,
        face,
        partial: false,
    }
}

fn auxiliary_lines(
    wedge: &Wedge,
    auxiliary: &AuxiliaryView,
) -> Result<(ViewLines, ResolvedAuxiliary), DrawingViewError> {
    let drawing = Drawing::new(DrawingId::from_raw(0), "Drawing 1".into());
    let evaluation = evaluate(&wedge.document, &mut Recompute::default());

    let bodies = drawn_bodies(&wedge.document, &evaluation, &drawing);
    let resolved = auxiliary.resolve(&wedge.document, &evaluation)?;
    Ok((
        auxiliary_view(auxiliary, resolved, &bodies.seen())?,
        resolved,
    ))
}

fn standard_lines(wedge: &Wedge, view: StandardView) -> ViewLines {
    let drawing = Drawing::new(DrawingId::from_raw(0), "Drawing 1".into());
    let evaluation = evaluate(&wedge.document, &mut Recompute::default());

    let bodies = drawn_bodies(&wedge.document, &evaluation, &drawing);
    drawing_view(view, &bodies.solids()).unwrap()
}

fn seen_in(view: StandardView, point: Point3) -> Point2 {
    view.hidden_line_view().unwrap().frame().to_local(point)
}

fn seen_square_to(auxiliary: &AuxiliaryView, point: Point3) -> Point2 {
    let (look, up) = auxiliary.look_and_up(SLOPE);

    caditor_kernel::HiddenLineView::new(look, up)
        .unwrap()
        .frame()
        .to_local(point)
}

fn drawn_between(lines: &ViewLines, from: Point2, to: Point2) -> bool {
    lines.pieces.iter().any(|piece| {
        let ends = [
            piece.curve.point(piece.range.start()),
            piece.curve.point(piece.range.end()),
        ];

        matches!(piece.curve, Curve2::Line(_))
            && piece.visibility == Visibility::Visible
            && (((ends[0] - from).length() < 1e-6 && (ends[1] - to).length() < 1e-6)
                || ((ends[0] - to).length() < 1e-6 && (ends[1] - from).length() < 1e-6))
    })
}

fn close(left: f64, right: f64) -> bool {
    (left - right).abs() < 1e-6
}

#[test]
fn an_auxiliary_view_is_added_undoably_projected_from_a_view_seeing_its_face_as_a_line() {
    let wedge = wedge();
    let face = slope_face(&wedge);
    let mut editor = Editor::new(wedge.document.clone());

    let id = {
        let (transaction, id) = editor.document().adding_drawing(Vec::new()).unwrap();

        editor.apply(transaction).unwrap();
        id
    };

    let (section, _) = editor.document().adding_section_view(id).unwrap();

    editor.apply(section).unwrap();

    let (added, letter) = editor
        .document()
        .adding_auxiliary_view(id, face.clone(), SLOPE)
        .unwrap();

    editor.apply(added).unwrap();

    let auxiliaries = editor.document().drawing(id).unwrap().auxiliaries.clone();
    let without_front = editor
        .document()
        .changing_drawing(id, "Views", |drawing| {
            drawing.views.remove(&StandardView::Front);
        })
        .unwrap();
    let mut beside = editor.document().clone();

    beside.apply(without_front).unwrap();

    let parent_without_front = beside
        .drawing(id)
        .unwrap()
        .new_auxiliary(face.clone(), SLOPE)
        .unwrap()
        .parent;

    editor.undo().unwrap();

    assert_eq!(letter, 'B');
    assert_eq!(auxiliaries, vec![auxiliary('B', StandardView::Front, face)]);
    assert_eq!(auxiliaries[0].label(), "B");
    assert_eq!(parent_without_front, StandardView::Front);
    assert!(
        editor
            .document()
            .drawing(id)
            .unwrap()
            .auxiliaries
            .is_empty()
    );
    assert_eq!(editor.redo_label(), Some("New auxiliary view"));
    assert!(
        DrawnView::Auxiliary('B')
            .describe()
            .contains("auxiliary view B")
    );
}

#[test]
fn a_face_no_principal_view_sees_as_a_line_is_refused() {
    let wedge = wedge();
    let face = slope_face(&wedge);
    let mut document = wedge.document.clone();

    let (transaction, id) = document.adding_drawing(Vec::new()).unwrap();

    document.apply(transaction).unwrap();

    let leaning = Vector3::new(1.0, 1.0, 1.0).normalize();

    assert_eq!(
        document
            .adding_auxiliary_view(id, face, leaning)
            .unwrap_err(),
        EditError::AuxiliaryFaceSeenFaceOn
    );
    assert_eq!(
        auxiliary_lines(
            &wedge,
            &auxiliary('A', StandardView::Top, slope_face(&wedge))
        )
        .unwrap_err(),
        DrawingViewError::AuxiliaryFaceFacesParent {
            view: StandardView::Top,
        }
    );
}

#[test]
fn auxiliary_views_are_checked() {
    let wedge = wedge();
    let face = slope_face(&wedge);
    let mut document = wedge.document.clone();

    let (transaction, id) = document.adding_drawing(Vec::new()).unwrap();

    document.apply(transaction).unwrap();

    let isometric = document.changing_drawing(id, "Auxiliary", |drawing| {
        drawing.auxiliaries = vec![auxiliary('A', StandardView::Isometric, face.clone())];
    });
    let repeated = document.changing_drawing(id, "Auxiliary", |drawing| {
        drawing.sections = drawing.new_section().into_iter().collect();
        drawing.auxiliaries = vec![auxiliary('A', StandardView::Front, face.clone())];
    });
    let unusable = document.changing_drawing(id, "Auxiliary", |drawing| {
        drawing.auxiliaries = vec![auxiliary('O', StandardView::Front, face.clone())];
    });
    let many = document.changing_drawing(id, "Auxiliary", |drawing| {
        drawing.auxiliaries = (0..=MAX_AUXILIARY_VIEWS)
            .map(|_| auxiliary('A', StandardView::Front, face.clone()))
            .collect();
    });
    let placed = document
        .changing_drawing(id, "Auxiliary", |drawing| {
            drawing.auxiliaries = vec![auxiliary('A', StandardView::Front, face.clone())];
            drawing
                .positions
                .insert(DrawnView::Auxiliary('A'), Point2::new(10.0, 5.0));
            drawing.crops.insert(
                DrawnView::Auxiliary('A'),
                ViewCrop::spanning(Point2::new(-5.0, -5.0), Point2::new(5.0, 5.0)),
            );
        })
        .unwrap();

    document.apply(placed).unwrap();

    let deleted = document
        .changing_drawing(id, "Delete", |drawing| drawing.auxiliaries.clear())
        .unwrap();

    document.apply(deleted).unwrap();

    let drawing = document.drawing(id).unwrap();

    assert_eq!(
        isometric.unwrap_err(),
        EditError::AuxiliaryParentUnusable {
            letter: 'A',
            view: "Isometric",
        }
    );
    assert_eq!(repeated.unwrap_err(), EditError::ViewLetterRepeated('A'));
    assert_eq!(unusable.unwrap_err(), EditError::ViewLetterUnusable('O'));
    assert!(matches!(
        many.unwrap_err(),
        EditError::DrawingTooManyAuxiliaries { .. }
    ));
    assert!(drawing.positions.is_empty() && drawing.crops.is_empty());
}

#[test]
fn an_auxiliary_view_of_a_wedge_shows_its_inclined_face_at_its_true_shape() {
    let wedge = wedge();
    let looking = auxiliary('A', StandardView::Front, slope_face(&wedge));

    let (lines, resolved) = auxiliary_lines(&wedge, &looking).unwrap();
    let front = standard_lines(&wedge, StandardView::Front);
    let corners = [
        Point3::new(40.0, 0.0, 10.0),
        Point3::new(30.0, 0.0, 20.0),
        Point3::new(30.0, -15.0, 20.0),
        Point3::new(40.0, -15.0, 10.0),
    ];
    let seen: Vec<Point2> = corners
        .iter()
        .map(|corner| seen_square_to(&looking, *corner))
        .collect();
    let toward = Vector2::new(1.0, 1.0) / SQRT_2;
    let along_the_slope = toward.perp();

    assert_eq!(lines.view, DrawnView::Auxiliary('A'));
    assert!((resolved.face.normal() - SLOPE).length() < 1e-9);
    assert!(close(resolved.face.origin().x, 35.0));
    assert!(close(resolved.face.origin().y, -7.5));
    assert!(close(resolved.face.origin().z, 15.0));

    for (index, corner) in seen.iter().enumerate() {
        let next = seen[(index + 1) % seen.len()];

        assert!(drawn_between(&lines, *corner, next));
    }

    assert!(close((seen[1] - seen[0]).length(), 10.0 * SQRT_2));
    assert!(close((seen[2] - seen[1]).length(), 15.0));
    assert!(close(
        (seen[1] - seen[0]).dot(along_the_slope),
        10.0 * SQRT_2
    ));
    assert!(close((seen[2] - seen[1]).dot(toward), -15.0));

    for corner in corners {
        let off_line = (seen_square_to(&looking, corner) - seen_in(StandardView::Front, corner))
            .dot(along_the_slope);

        assert!(close(off_line, 0.0));
    }

    assert!(drawn_between(
        &front,
        seen_in(StandardView::Front, corners[0]),
        seen_in(StandardView::Front, corners[1])
    ));
}

#[test]
fn an_auxiliary_view_of_a_lost_face_or_body_fails_alone_in_words() {
    let mut wedge = wedge();

    let looking = auxiliary('A', StandardView::Front, slope_face(&wedge));
    let gone = auxiliary(
        'B',
        StandardView::Front,
        FaceAttachment {
            body: wedge.body,
            face: FaceReference::new(FaceName::from_digest(0x5eed), None, []),
        },
    );

    let lost = auxiliary_lines(&wedge, &gone).unwrap_err();
    let front = standard_lines(&wedge, StandardView::Front);
    let kept = auxiliary_lines(&wedge, &looking);
    let deletion = wedge
        .document
        .deletion(&[wedge.body, wedge.outline], "Delete wedge");

    wedge.document.apply(deletion).unwrap();

    assert_eq!(
        lost,
        DrawingViewError::AuxiliaryFaceLost {
            name: "Wedge".to_owned(),
        }
    );
    assert_eq!(
        lost.to_string(),
        "the face it looks square to is no longer on “Wedge”"
    );
    assert!(!front.pieces.is_empty());
    assert!(kept.is_ok());
    assert_eq!(
        auxiliary_lines(&wedge, &looking).unwrap_err(),
        DrawingViewError::AuxiliaryBodyMissing
    );
}

fn wedge_sheet(
    wedge: &Wedge,
    drawing: &Drawing,
) -> (BTreeMap<DrawnView, Aabb2>, BTreeMap<char, SheetCut>) {
    let mut extents: BTreeMap<DrawnView, Aabb2> = drawing
        .views
        .iter()
        .map(|view| {
            (
                DrawnView::Standard(*view),
                standard_lines(wedge, *view).bounds.unwrap(),
            )
        })
        .collect();
    let mut cuts = BTreeMap::new();

    for looking in &drawing.auxiliaries {
        let (lines, resolved) = auxiliary_lines(wedge, looking).unwrap();

        extents.insert(DrawnView::Auxiliary(looking.letter), lines.bounds.unwrap());
        cuts.insert(looking.letter, resolved.face.into());
    }
    (extents, cuts)
}

fn wedge_drawing(wedge: &Wedge, projection: Projection) -> Drawing {
    let mut drawing = Drawing::new(DrawingId::from_raw(0), "Drawing 1".into());

    drawing.projection = projection;
    drawing.views = [StandardView::Front, StandardView::Top]
        .into_iter()
        .collect();
    drawing.auxiliaries = vec![auxiliary('A', StandardView::Front, slope_face(wedge))];
    drawing
}

fn placed_view(plan: &SheetPlan, view: DrawnView) -> PlacedView {
    *plan.placed(view).unwrap()
}

#[test]
fn an_auxiliary_view_stands_in_projection_from_its_parent_and_is_lettered_once_moved_off() {
    let wedge = wedge();
    let drawing = wedge_drawing(&wedge, Projection::ThirdAngle);
    let first_angle = wedge_drawing(&wedge, Projection::FirstAngle);

    let (extents, cuts) = wedge_sheet(&wedge, &drawing);

    let plan = lay_out_sheet(&drawing, &TitleFields::default(), &extents, &cuts);
    let first = lay_out_sheet(&first_angle, &TitleFields::default(), &extents, &cuts);
    let front = placed_view(&plan, DrawnView::Standard(StandardView::Front));
    let seen = placed_view(&plan, DrawnView::Auxiliary('A'));
    let projected = *plan.projection('A').unwrap();
    let toward = Vector2::new(1.0, 1.0) / SQRT_2;
    let letters = |plan: &SheetPlan| plan.texts.iter().filter(|text| text.content == "A").count();

    assert!(projected.aligned);
    assert!((projected.along - toward).length() < 1e-9);
    assert!(close((seen.origin - front.origin).dot(toward.perp()), 0.0));
    assert!((seen.extent.center() - front.extent.center()).dot(toward) > 0.0);
    assert!(
        seen.extent.min().x >= front.extent.max().x || seen.extent.min().y >= front.extent.max().y
    );
    assert!(
        plan.view_area.contains(seen.extent.min()) && plan.view_area.contains(seen.extent.max())
    );
    assert_eq!(letters(&plan), 0);
    assert!(plan.unmarked.is_empty());
    assert!(first.projection('A').unwrap().aligned);
    assert!(
        (placed_view(&first, DrawnView::Auxiliary('A'))
            .extent
            .center()
            - placed_view(&first, DrawnView::Standard(StandardView::Front))
                .extent
                .center())
        .dot(toward)
            < 0.0
    );

    let mut nudged = drawing.clone();

    plan.moved(
        &mut nudged,
        DrawnView::Auxiliary('A'),
        toward.perp() * 2.0 + toward * 5.0,
    );

    let still = lay_out_sheet(&nudged, &TitleFields::default(), &extents, &cuts);
    let slid = placed_view(&still, DrawnView::Auxiliary('A'));

    assert!(still.projection('A').unwrap().aligned);
    assert!(close(
        (slid.extent.center() - seen.extent.center()).dot(toward),
        5.0
    ));

    let mut moved = drawing.clone();

    plan.moved(
        &mut moved,
        DrawnView::Auxiliary('A'),
        Vector2::new(0.0, -40.0),
    );

    let off = lay_out_sheet(&moved, &TitleFields::default(), &extents, &cuts);

    assert!(!off.projection('A').unwrap().aligned);
    assert_eq!(letters(&off), 2);
    assert!(off.marks.len() >= plan.marks.len() + 3);

    let mut carried = nudged.clone();

    still.moved(
        &mut carried,
        DrawnView::Standard(StandardView::Front),
        Vector2::new(-10.0, 0.0),
    );

    let followed = lay_out_sheet(&carried, &TitleFields::default(), &extents, &cuts);

    assert!(followed.projection('A').unwrap().aligned);
    assert!(close(
        placed_view(&followed, DrawnView::Auxiliary('A'))
            .extent
            .center()
            .x,
        slid.extent.center().x - 10.0
    ));
}

#[test]
fn an_auxiliary_view_without_room_in_projection_or_a_parent_stands_in_the_side_column() {
    let wedge = wedge();
    let mut drawing = wedge_drawing(&wedge, Projection::ThirdAngle);

    let (extents, cuts) = wedge_sheet(&wedge, &drawing);

    drawing.scale = DrawingScale::Ratio(ScaleRatio::new(5, 1));
    drawing.size = SheetSize::A3;

    let crowded = lay_out_sheet(&drawing, &TitleFields::default(), &extents, &cuts);
    let crowded_view = placed_view(&crowded, DrawnView::Auxiliary('A'));
    let front = placed_view(&crowded, DrawnView::Standard(StandardView::Front));

    let mut orphan = wedge_drawing(&wedge, Projection::ThirdAngle);

    orphan.views.remove(&StandardView::Front);

    let alone = lay_out_sheet(&orphan, &TitleFields::default(), &extents, &cuts);

    assert!(!crowded.projection('A').unwrap().aligned);
    assert!(crowded_view.extent.min().x > front.extent.max().x);
    assert!(crowded.texts.iter().any(|text| text.content == "A"));
    assert!(alone.projection('A').is_none());
    assert!(alone.placed(DrawnView::Auxiliary('A')).is_some());
    assert_eq!(alone.unmarked, vec!['A']);
    assert_eq!(
        alone
            .texts
            .iter()
            .filter(|text| text.content == "A")
            .count(),
        1
    );
}

#[test]
fn scaling_the_model_keeps_a_crop_of_an_auxiliary_view_on_the_scaled_part() {
    let wedge = wedge();
    let face = slope_face(&wedge);
    let mut document = wedge.document.clone();

    let (transaction, id) = document.adding_drawing(Vec::new()).unwrap();

    document.apply(transaction).unwrap();

    let crop = ViewCrop::spanning(Point2::new(-5.0, -5.0), Point2::new(5.0, 5.0));
    let cropped = document
        .changing_drawing(id, "Auxiliary", |drawing| {
            drawing.auxiliaries = vec![auxiliary('A', StandardView::Front, face.clone())];
            drawing.crops.insert(DrawnView::Auxiliary('A'), crop);
        })
        .unwrap();

    document.apply(cropped).unwrap();

    let evaluation = evaluate(&document, &mut Recompute::default());
    let centre = Point3::new(10.0, 0.0, 0.0);

    let scaled = document
        .scaled_in(
            &ModelScale {
                factor: 2.0,
                centre,
                values: ScaledValues::Plain,
            },
            &evaluation,
        )
        .unwrap();

    document.apply(scaled.transaction).unwrap();

    let kept = document
        .drawing(id)
        .unwrap()
        .crop(DrawnView::Auxiliary('A'))
        .unwrap();
    let looking = auxiliary('A', StandardView::Front, face);
    let shift = seen_square_to(&looking, -centre);

    assert!((kept.min - (crop.min * 2.0 + shift)).length() < 1e-9);
    assert!((kept.max - (crop.max * 2.0 + shift)).length() < 1e-9);
}

fn holed_wedge() -> Wedge {
    let mut wedge = wedge();

    let middle = Point3::new(35.0, -7.5, 15.0);
    let mut circle = Sketch::new(Plane::new(middle, SLOPE).unwrap());

    circle.add_circle(Point2::ZERO, 3.0);

    let mut transaction = wedge.document.transaction("Drill");

    let sketch = transaction.add_feature("Hole outline", FeatureKind::from(circle));

    transaction.add_feature(
        "Hole",
        FeatureKind::Solid(SolidFeature::Extrude(Extrude {
            sketch,
            regions: RegionChoice::All,
            extent: ExtrudeExtent::one_side(Expression::parse_stored("30 mm").unwrap(), true),
            operation: BodyOperation::Remove(wedge.body),
            start: None,
            other_bodies: Vec::new(),
            taper: None,
            wall: None,
            direction: None,
        })),
    );

    wedge.document.apply(transaction.finish()).unwrap();
    wedge
}

fn partial(letter: char, face: FaceAttachment) -> AuxiliaryView {
    AuxiliaryView {
        partial: true,
        ..auxiliary(letter, StandardView::Front, face)
    }
}

fn line_ends(piece: &caditor_kernel::ViewPiece) -> [Point2; 2] {
    [
        piece.curve.point(piece.range.start()),
        piece.curve.point(piece.range.end()),
    ]
}

fn runs_between(ends: [Point2; 2], from: Point2, to: Point2) -> bool {
    ((ends[0] - from).length() < 1e-6 && (ends[1] - to).length() < 1e-6)
        || ((ends[0] - to).length() < 1e-6 && (ends[1] - from).length() < 1e-6)
}

#[test]
fn a_partial_auxiliary_view_shows_only_the_inclined_face_and_its_hole_broken_off_where_the_part_goes_on()
 {
    let wedge = holed_wedge();
    let face = slope_face(&wedge);
    let whole = auxiliary('A', StandardView::Front, face.clone());
    let looking = partial('A', face);

    let (lines, _) = auxiliary_lines(&wedge, &looking).unwrap();
    let (full, _) = auxiliary_lines(&wedge, &whole).unwrap();
    let corners = [
        Point3::new(40.0, 0.0, 10.0),
        Point3::new(30.0, 0.0, 20.0),
        Point3::new(30.0, -15.0, 20.0),
        Point3::new(40.0, -15.0, 10.0),
    ]
    .map(|corner| seen_square_to(&looking, corner));
    let hole = seen_square_to(&looking, Point3::new(35.0, -7.5, 15.0));
    let (least, most) = (
        corners.iter().copied().reduce(Point2::min).unwrap(),
        corners.iter().copied().reduce(Point2::max).unwrap(),
    );

    let on_the_face = |point: Point2| {
        point.cmpge(least - Vector2::splat(1e-6)).all()
            && point.cmple(most + Vector2::splat(1e-6)).all()
    };
    let samples = |piece: &caditor_kernel::ViewPiece| -> Vec<Point2> {
        (0..=8)
            .map(|step| {
                piece
                    .curve
                    .point(piece.range.start() + piece.range.length() * f64::from(step) / 8.0)
            })
            .collect()
    };
    let round_the_hole = |piece: &caditor_kernel::ViewPiece| {
        samples(piece)
            .iter()
            .all(|point| close((*point - hole).length(), 3.0))
    };

    assert!(full.breaks.is_empty());
    assert!(
        full.pieces
            .iter()
            .any(|piece| !samples(piece).into_iter().all(on_the_face))
    );
    assert!(
        lines
            .pieces
            .iter()
            .all(|piece| samples(piece).into_iter().all(on_the_face))
    );
    assert!(lines.pieces.iter().any(&round_the_hole));
    assert!(
        lines
            .pieces
            .iter()
            .all(|piece| round_the_hole(piece) || matches!(piece.curve, Curve2::Line(_)))
    );
    assert!(drawn_between(&lines, corners[0], corners[1]));
    assert!(drawn_between(&lines, corners[2], corners[3]));
    assert!(!drawn_between(&lines, corners[1], corners[2]));
    assert!(!drawn_between(&lines, corners[3], corners[0]));
    assert_eq!(lines.breaks.len(), 2);
    assert!(lines.breaks.iter().any(|piece| runs_between(
        line_ends(piece),
        corners[1],
        corners[2]
    )));
    assert!(lines.breaks.iter().any(|piece| runs_between(
        line_ends(piece),
        corners[3],
        corners[0]
    )));
    assert!(
        lines
            .pieces
            .iter()
            .all(|piece| piece.visibility == Visibility::Visible)
    );

    let bounds = lines.bounds.unwrap();

    assert!((bounds.min() - least).length() < 1e-6);
    assert!((bounds.max() - most).length() < 1e-6);
}

#[test]
fn a_partial_view_of_a_face_that_is_the_whole_outline_has_no_break_line() {
    let mut document = Document::default();

    let mut transaction = document.transaction("Build");

    let outline = transaction.add_feature(
        "Ramp outline",
        FeatureKind::from(polygon(&[(0.0, 0.0), (40.0, 0.0), (40.0, 40.0)])),
    );
    let body = transaction.add_feature(
        "Ramp",
        FeatureKind::Solid(SolidFeature::Extrude(Extrude {
            sketch: outline,
            regions: RegionChoice::All,
            extent: ExtrudeExtent::one_side(Expression::parse_stored("15 mm").unwrap(), false),
            operation: BodyOperation::NewBody,
            start: None,
            other_bodies: Vec::new(),
            taper: None,
            wall: None,
            direction: None,
        })),
    );

    document.apply(transaction.finish()).unwrap();

    let ramp = Wedge {
        document,
        outline,
        body,
    };
    let evaluation = evaluate(&ramp.document, &mut Recompute::default());
    let solid = &evaluation.body_result(body).unwrap().solid().unwrap().solid;
    let leaning = Vector3::new(-SQRT_2 / 2.0, 0.0, SQRT_2 / 2.0);

    let face = solid
        .faces()
        .filter_map(|(face, _)| FaceAttachment::capture(body, solid, face))
        .find(|(_, plane)| (plane.normal() - leaning).length() < 1e-9)
        .map(|(attachment, _)| attachment)
        .unwrap();

    let (lines, _) = auxiliary_lines(&ramp, &partial('A', face)).unwrap();

    assert!(lines.breaks.is_empty());
    assert_eq!(lines.pieces.len(), 4);
}

#[test]
fn a_break_line_overshoots_its_free_ends_and_carries_a_zigzag_in_its_middle() {
    let wedge = holed_wedge();
    let looking = partial('A', slope_face(&wedge));

    let (lines, _) = auxiliary_lines(&wedge, &looking).unwrap();
    let placed = PlacedView::new(
        DrawnView::Auxiliary('A'),
        Point2::new(100.0, 100.0),
        2.0,
        lines.bounds.unwrap(),
    );

    let drawn = drawn_break_lines(&lines, &placed);

    assert_eq!(drawn.len(), 2);

    for (line, piece) in drawn.iter().zip(&lines.breaks) {
        let [start, end] = line_ends(piece).map(|end| placed.on_sheet(end));

        let along = (end - start).normalize();
        let off_line = |point: &Point2| (*point - start).perp_dot(along).abs();

        assert_eq!(line.len(), 8);
        assert!((line[0] - (start - along * BREAK_OVERSHOOT)).length() < 1e-9);
        assert!((line[7] - (end + along * BREAK_OVERSHOOT)).length() < 1e-9);
        assert!(line.iter().any(|point| close(off_line(point), ZIGZAG_RISE)));
        assert!(
            line.iter()
                .filter(|point| off_line(point) > 1e-9)
                .all(
                    |point| ((*point - start).dot(along) - (end - start).length() / 2.0).abs()
                        <= ZIGZAG_RUN / 2.0
                )
        );
    }
}

#[test]
fn a_partial_view_of_a_face_on_a_body_not_drawn_fails_in_words() {
    let wedge = holed_wedge();
    let looking = partial('A', slope_face(&wedge));
    let evaluation = evaluate(&wedge.document, &mut Recompute::default());

    let resolved = looking.resolve(&wedge.document, &evaluation).unwrap();
    let solid = &evaluation
        .body_result(wedge.body)
        .unwrap()
        .solid()
        .unwrap()
        .solid;
    let other = FeatureId::from_raw(9_999);

    assert_eq!(
        auxiliary_view(&looking, resolved, &[(other, solid)]).unwrap_err(),
        DrawingViewError::PartialFaceNotDrawn
    );
    assert!(
        auxiliary_view(
            &AuxiliaryView {
                partial: false,
                ..looking
            },
            resolved,
            &[(other, solid)]
        )
        .is_ok()
    );
}
