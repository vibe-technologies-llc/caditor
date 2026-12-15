use std::collections::BTreeMap;

use caditor_expression::{Expression, ParameterId};
use caditor_geometry::{Plane, Point2, Point3};
use caditor_kernel::{Curve2, ViewPiece};
use caditor_sketch::Sketch;

use crate::{combine_tests::evaluate, drawings_tests::total_hatched_area, *};

const CLOSE: f64 = 1e-6;
const LENGTH: f64 = 60.0;
const WIDTH: f64 = 30.0;
const THICKNESS: f64 = 10.0;
const NEAR_HOLE: (Point2, f64) = (Point2::new(15.0, 10.0), 3.0);
const FAR_HOLE: (Point2, f64) = (Point2::new(45.0, 20.0), 4.0);
const STEP_AT: f64 = 30.0;

fn extrusion(sketch: FeatureId, depth: &str, operation: BodyOperation) -> FeatureKind {
    FeatureKind::Solid(SolidFeature::Extrude(Extrude {
        sketch,
        regions: RegionChoice::All,
        extent: ExtrudeExtent::one_side(Expression::parse_stored(depth).unwrap(), false),
        operation,
        start: None,
        other_bodies: Vec::new(),
        taper: None,
        wall: None,
        direction: None,
    }))
}

fn holed_plate() -> Document {
    let mut document = Document::default();
    let mut outline = Sketch::new(Plane::XY);
    let mut holes = Sketch::new(Plane::XY);
    let corners = [
        Point2::new(0.0, 0.0),
        Point2::new(LENGTH, 0.0),
        Point2::new(LENGTH, WIDTH),
        Point2::new(0.0, WIDTH),
    ];

    for (index, corner) in corners.iter().enumerate() {
        outline.add_line(*corner, corners[(index + 1) % corners.len()]);
    }

    for (centre, radius) in [NEAR_HOLE, FAR_HOLE] {
        holes.add_circle(centre, radius);
    }

    let mut transaction = document.transaction("Build");

    let outline = transaction.add_feature("Plate outline", FeatureKind::from(outline));
    let plate =
        transaction.add_feature("Plate", extrusion(outline, "10 mm", BodyOperation::NewBody));
    let holes = transaction.add_feature("Hole outlines", FeatureKind::from(holes));

    transaction.add_feature(
        "Holes",
        extrusion(holes, "10 mm", BodyOperation::Remove(plate)),
    );
    document.apply(transaction.finish()).unwrap();
    document
}

fn stepped(steps: Vec<SectionStep>) -> SectionView {
    SectionView {
        letter: 'A',
        parent: StandardView::Top,
        plane: SectionPlane::Xz,
        place: SectionPlace::offset(NEAR_HOLE.0.y),
        reversed: false,
        extent: SectionExtent::Stepped(steps),
    }
}

fn through_both_holes() -> SectionView {
    stepped(vec![SectionStep::new(STEP_AT, FAR_HOLE.0.y)])
}

fn lines_of(document: &Document, section: &SectionView) -> Result<ViewLines, DrawingViewError> {
    let drawing = Drawing::new(DrawingId::from_raw(0), "Drawing 1".into());
    let evaluation = evaluate(document, &mut Recompute::default());

    let bodies = drawn_bodies(document, &evaluation, &drawing);
    let resolved = section.resolve(document, &evaluation, &ParameterValues::evaluate(document))?;
    section_view(section, resolved, &bodies.solids())
}

fn top_lines(document: &Document) -> ViewLines {
    let drawing = Drawing::new(DrawingId::from_raw(0), "Drawing 1".into());
    let evaluation = evaluate(document, &mut Recompute::default());

    let bodies = drawn_bodies(document, &evaluation, &drawing);
    drawing_view(StandardView::Top, &bodies.solids()).unwrap()
}

fn upright_at(piece: &ViewPiece, x: f64) -> bool {
    let start = piece.curve.point(piece.range.start());
    let end = piece.curve.point(piece.range.end());

    matches!(piece.curve, Curve2::Line(_))
        && (start.x - x).abs() < CLOSE
        && (end.x - x).abs() < CLOSE
        && (start.y - end.y).abs() > CLOSE
}

fn has_upright_at(lines: &ViewLines, x: f64) -> bool {
    lines.drawn_pieces(false).any(|piece| upright_at(piece, x))
}

fn hole_area(width: f64) -> f64 {
    width * THICKNESS
}

fn close(left: f64, right: f64) -> bool {
    (left - right).abs() < CLOSE
}

#[test]
fn a_stepped_section_cuts_holes_at_two_depths_side_by_side_without_a_step_line() {
    let plate = holed_plate();
    let mut single = through_both_holes();

    single.extent = SectionExtent::Full;

    let lines = lines_of(&plate, &through_both_holes()).unwrap();
    let flat = lines_of(&plate, &single).unwrap();
    let cut = lines.section.as_ref().unwrap();
    let solid = LENGTH * THICKNESS;
    let near_width = 2.0 * NEAR_HOLE.1;
    let far_width = 2.0 * FAR_HOLE.1;

    assert_eq!(lines.hatching().len(), 1);
    assert!(
        (total_hatched_area(&lines) - (solid - hole_area(near_width) - hole_area(far_width))).abs()
            < 1e-3
    );
    assert!((total_hatched_area(&flat) - (solid - hole_area(near_width))).abs() < 1e-3);

    for hole in [NEAR_HOLE, FAR_HOLE] {
        assert!(has_upright_at(&lines, hole.0.x - hole.1));
        assert!(has_upright_at(&lines, hole.0.x + hole.1));
    }

    assert!(!has_upright_at(&flat, FAR_HOLE.0.x - FAR_HOLE.1));
    assert!(!has_upright_at(&lines, STEP_AT));
    assert!(!lines.pieces.iter().any(|piece| upright_at(piece, STEP_AT)));
    assert!(has_upright_at(&lines, 0.0) && has_upright_at(&lines, LENGTH));

    assert!(close(cut.cutting.origin().y, NEAR_HOLE.0.y));
    assert_eq!(cut.steps.len(), 1);
    assert!(close(cut.steps[0].cutting.origin().y, FAR_HOLE.0.y));
    assert!(close(cut.steps[0].boundary.origin().x, STEP_AT));
}

#[test]
fn steps_follow_their_offsets_and_a_step_beyond_the_part_leaves_that_stretch_out() {
    let plate = holed_plate();
    let mut beyond = through_both_holes();

    beyond.extent = SectionExtent::Stepped(vec![SectionStep::new(STEP_AT, WIDTH + 5.0)]);

    let lines = lines_of(&plate, &beyond).unwrap();
    let hatched_width = STEP_AT - 2.0 * NEAR_HOLE.1;

    assert!((total_hatched_area(&lines) - hatched_width * THICKNESS).abs() < 1e-3);
    assert!(lines.bounds.unwrap().max().x < STEP_AT + CLOSE);
}

#[test]
fn the_cutting_line_of_a_stepped_section_turns_at_each_step_on_the_parent() {
    let plate = holed_plate();
    let mut drawing = Drawing::new(DrawingId::from_raw(0), "Drawing 1".into());
    let section = through_both_holes();

    drawing.views = [StandardView::Top].into();
    drawing.scale = DrawingScale::Ratio(ScaleRatio::new(1, 1));
    drawing.sections = vec![section.clone()];

    let top = top_lines(&plate);
    let lines = lines_of(&plate, &section).unwrap();

    let extents = BTreeMap::from([
        (DrawnView::Standard(StandardView::Top), top.bounds.unwrap()),
        (DrawnView::Section('A'), lines.bounds.unwrap()),
    ]);
    let cuts = BTreeMap::from([('A', lines.section.as_ref().unwrap().sheet_cut())]);

    let plan = lay_out_sheet(&drawing, &TitleFields::default(), &extents, &cuts);
    let parent = plan
        .views
        .iter()
        .find(|placed| placed.view == DrawnView::Standard(StandardView::Top))
        .unwrap();
    let line = plan.cutting.first().unwrap();
    let turn = parent.on_sheet(Point2::new(STEP_AT, NEAR_HOLE.0.y));
    let beyond = parent.on_sheet(Point2::new(STEP_AT, FAR_HOLE.0.y));

    let [start, first, second, end] = line.chain[..] else {
        panic!("a cutting line with one step has four points");
    };

    assert!(start.x < parent.extent.min().x);
    assert!(close(start.y, turn.y));
    assert!((first - turn).length() < CLOSE);
    assert!((second - beyond).length() < CLOSE);
    assert!(end.x > parent.extent.max().x && close(end.y, beyond.y));
    assert_eq!(line.ends.len(), 6);
    assert!(
        line.ends
            .iter()
            .any(|(from, to)| (*from - first).length() < CLOSE && close(to.x, first.x))
    );
    assert!(
        line.ends
            .iter()
            .any(|(from, to)| (*from - second).length() < CLOSE && to.x > second.x)
    );
    assert_eq!(
        plan.texts.iter().filter(|text| text.content == "A").count(),
        2
    );
}

#[test]
fn unusable_steps_are_refused_in_words() {
    let mut editor = Editor::new(holed_plate());

    let id = {
        let (transaction, id) = editor.document().adding_drawing(Vec::new()).unwrap();

        editor.apply(transaction).unwrap();
        id
    };
    let (added, letter) = editor.document().adding_section_view(id).unwrap();

    editor.apply(added).unwrap();

    let refused = |steps: Vec<SectionStep>| {
        editor
            .document()
            .changing_drawing(id, "Step the section", |drawing| {
                drawing.section_mut(letter).unwrap().extent = SectionExtent::Stepped(steps);
            })
            .unwrap_err()
    };
    let out_of_order = refused(vec![
        SectionStep::new(20.0, 5.0),
        SectionStep::new(20.0 + MIN_STEP_SPACING / 2.0, 6.0),
    ]);
    let too_far = refused(vec![SectionStep::new(f64::NAN, 5.0)]);
    let too_many = refused(
        (0..=MAX_SECTION_STEPS)
            .map(|index| SectionStep::new(index as f64, 1.0))
            .collect(),
    );
    let none = refused(Vec::new());
    let missing = refused(vec![SectionStep {
        at: 10.0,
        offset: Expression::Parameter(ParameterId::from_raw(99)),
    }]);

    assert_eq!(out_of_order, EditError::SectionStepsOutOfOrder { letter });
    assert_eq!(too_far, EditError::SectionStepOutOfRange { letter });
    assert_eq!(
        too_many,
        EditError::SectionTooManySteps {
            letter,
            steps: MAX_SECTION_STEPS + 1
        }
    );
    assert_eq!(none, EditError::SectionWithoutSteps { letter });
    assert_eq!(missing, EditError::MissingParameter);
    assert!(out_of_order.to_string().contains("past the one before"));

    let mut far = through_both_holes();

    far.extent = SectionExtent::Stepped(vec![SectionStep::new(STEP_AT, 2.0 * MAX_SECTION_OFFSET)]);

    let failed = lines_of(editor.document(), &far).unwrap_err();

    assert_eq!(failed, DrawingViewError::StepOffsetOutOfRange { step: 1 });
    assert!(failed.to_string().contains("beyond step 1"));
}

#[test]
fn a_stepped_section_is_stored_undoably_and_carried_by_a_scaled_model() {
    let mut editor = Editor::new(holed_plate());

    let id = {
        let (transaction, id) = editor.document().adding_drawing(Vec::new()).unwrap();

        editor.apply(transaction).unwrap();
        id
    };
    let (added, letter) = editor.document().adding_section_view(id).unwrap();

    editor.apply(added).unwrap();

    let steps = vec![SectionStep::new(STEP_AT, FAR_HOLE.0.y)];
    let to_steps = editor
        .document()
        .changing_drawing(id, "Step the section", |drawing| {
            let section = drawing.section_mut(letter).unwrap();

            section.parent = StandardView::Top;
            section.plane = SectionPlane::Xz;
            section.place = SectionPlace::offset(NEAR_HOLE.0.y);
            section.extent = SectionExtent::Stepped(steps.clone());
        })
        .unwrap();

    editor.apply(to_steps).unwrap();

    let stored = |document: &Document| document.drawing(id).unwrap().section(letter).cloned();
    let made = stored(editor.document()).unwrap();
    let mut scaled = editor.document().clone();

    let scaling = scaled
        .scaled(&ModelScale {
            factor: 2.0,
            centre: Point3::new(10.0, 5.0, 0.0),
            values: ScaledValues::Plain,
        })
        .unwrap();

    scaled.apply(scaling.transaction).unwrap();
    editor.undo().unwrap();

    let doubled = stored(&scaled).unwrap();
    let undone = stored(editor.document()).unwrap();

    assert_eq!(made.extent, SectionExtent::Stepped(steps));
    assert_eq!(undone.extent, SectionExtent::Full);
    assert_eq!(doubled.extent.steps().len(), 1);
    assert!(close(doubled.extent.steps()[0].at, STEP_AT * 2.0 - 10.0));
    assert_eq!(
        doubled
            .resolve(
                &scaled,
                &evaluate(&scaled, &mut Recompute::default()),
                &ParameterValues::evaluate(&scaled)
            )
            .unwrap()
            .steps,
        vec![ResolvedStep {
            at: STEP_AT * 2.0 - 10.0,
            offset: FAR_HOLE.0.y * 2.0 - 5.0
        }]
    );
}
