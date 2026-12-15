use std::collections::BTreeMap;

use caditor_expression::{Expression, ParameterId};
use caditor_geometry::{Plane, Point2, Point3, Vector3};
use caditor_kernel::{Curve2, ViewPiece};
use caditor_sketch::Sketch;

use crate::{combine_tests::evaluate, drawings_tests::total_hatched_area, *};

const CLOSE: f64 = 1e-6;
const RIM: f64 = 40.0;
const BORE: f64 = 10.0;
const BOLT_CIRCLE: f64 = 28.0;
const BOLT: f64 = 4.0;
const THICKNESS: f64 = 10.0;
const SPOKE: f64 = 60.0;

fn extrusion(sketch: FeatureId, operation: BodyOperation) -> FeatureKind {
    FeatureKind::Solid(SolidFeature::Extrude(Extrude {
        sketch,
        regions: RegionChoice::All,
        extent: ExtrudeExtent::one_side(Expression::parse_stored("10 mm").unwrap(), false),
        operation,
        start: None,
        other_bodies: Vec::new(),
        taper: None,
        wall: None,
        direction: None,
    }))
}

fn turned_bolt() -> Point2 {
    let (sine, cosine) = SPOKE.to_radians().sin_cos();
    Point2::new(BOLT_CIRCLE * cosine, BOLT_CIRCLE * sine)
}

fn flange() -> Document {
    let mut document = Document::default();
    let mut disc = Sketch::new(Plane::XY);
    let mut holes = Sketch::new(Plane::XY);

    disc.add_circle(Point2::ZERO, RIM);
    holes.add_circle(Point2::ZERO, BORE);
    holes.add_circle(Point2::new(-BOLT_CIRCLE, 0.0), BOLT);
    holes.add_circle(turned_bolt(), BOLT);

    let mut transaction = document.transaction("Build");

    let disc = transaction.add_feature("Flange outline", FeatureKind::from(disc));
    let body = transaction.add_feature("Flange", extrusion(disc, BodyOperation::NewBody));
    let holes = transaction.add_feature("Hole outlines", FeatureKind::from(holes));

    transaction.add_feature("Holes", extrusion(holes, BodyOperation::Remove(body)));
    document.apply(transaction.finish()).unwrap();
    document
}

fn aligned(angle: Expression) -> SectionView {
    SectionView {
        letter: 'A',
        parent: StandardView::Top,
        plane: SectionPlane::Xz,
        place: SectionPlace::offset(0.0),
        reversed: false,
        extent: SectionExtent::Aligned(AlignedSection {
            angle,
            ..AlignedSection::default()
        }),
    }
}

fn through_the_bolts() -> SectionView {
    aligned(Expression::number(SPOKE))
}

fn lines_of(document: &Document, section: &SectionView) -> Result<ViewLines, DrawingViewError> {
    let drawing = Drawing::new(DrawingId::from_raw(0), "Drawing 1".into());
    let evaluation = evaluate(document, &mut Recompute::default());

    let bodies = drawn_bodies(document, &evaluation, &drawing);
    let resolved = section.resolve(document, &evaluation, &ParameterValues::evaluate(document))?;
    section_view(section, resolved, &bodies.solids())
}

fn upright_at(piece: &ViewPiece, x: f64) -> bool {
    let start = piece.curve.point(piece.range.start());
    let end = piece.curve.point(piece.range.end());

    matches!(piece.curve, Curve2::Line(_))
        && (start.x - x).abs() < 1e-4
        && (end.x - x).abs() < 1e-4
        && (start.y - end.y).abs() > CLOSE
}

fn has_upright_at(lines: &ViewLines, x: f64) -> bool {
    lines.drawn_pieces(false).any(|piece| upright_at(piece, x))
}

fn close(left: f64, right: f64) -> bool {
    (left - right).abs() < CLOSE
}

fn new_section(editor: &mut Editor) -> (DrawingId, char) {
    let id = {
        let (transaction, id) = editor.document().adding_drawing(Vec::new()).unwrap();

        editor.apply(transaction).unwrap();
        id
    };
    let (added, letter) = editor.document().adding_section_view(id).unwrap();

    editor.apply(added).unwrap();
    (id, letter)
}

#[test]
fn an_aligned_section_turns_a_bolt_hole_at_an_angle_onto_the_plane_at_its_true_radius() {
    let plate = flange();
    let mut full = through_the_bolts();

    full.extent = SectionExtent::Full;

    let lines = lines_of(&plate, &through_the_bolts()).unwrap();
    let flat = lines_of(&plate, &full).unwrap();
    let cut = lines.section.as_ref().unwrap();
    let arm = cut.arm.unwrap();
    let half = RIM - BORE - 2.0 * BOLT;

    assert_eq!(lines.hatching().len(), 1);
    assert!((total_hatched_area(&lines) - 2.0 * half * THICKNESS).abs() < 1e-3);
    assert!(
        (total_hatched_area(&flat) - (2.0 * (RIM - BORE) - 2.0 * BOLT) * THICKNESS).abs() < 1e-3
    );

    for x in [-BOLT_CIRCLE - BOLT, -BOLT_CIRCLE + BOLT] {
        assert!(has_upright_at(&lines, x));
    }

    for x in [BOLT_CIRCLE - BOLT, BOLT_CIRCLE + BOLT] {
        assert!(has_upright_at(&lines, x));
        assert!(!has_upright_at(&flat, x));
    }

    for x in [-BORE, BORE, -RIM, RIM] {
        assert!(has_upright_at(&lines, x));
    }

    assert!(!lines.pieces.iter().any(|piece| upright_at(piece, 0.0)));

    let bounds = lines.bounds.unwrap();

    assert!(close(bounds.min().x, -RIM) && close(bounds.max().x, RIM));
    assert!((arm.axis - Point3::ZERO).length() < CLOSE);
    assert!((arm.leg + Vector3::X).length() < CLOSE);
    assert!((arm.arm.truncate() - turned_bolt() / BOLT_CIRCLE).length() < CLOSE);
    assert!(arm.arm.z.abs() < CLOSE && arm.look.dot(arm.arm).abs() < CLOSE);
    assert!(arm.look.dot(Vector3::Y) > 0.0);
}

#[test]
fn an_arm_turning_toward_the_viewer_or_on_the_other_side_cuts_there() {
    let plate = flange();
    let mut mirrored = through_the_bolts();

    mirrored.extent = SectionExtent::Aligned(AlignedSection {
        arm: CutHalf::Low,
        turn: ArmTurn::Toward,
        angle: Expression::number(SPOKE),
        through: AxisPlace::Centre,
    });

    let lines = lines_of(&plate, &mirrored).unwrap();
    let arm = lines.section.as_ref().unwrap().arm.unwrap();

    assert!((arm.leg - Vector3::X).length() < CLOSE);
    assert!(arm.arm.x < 0.0 && arm.arm.y < 0.0);
    assert!((total_hatched_area(&lines) - 2.0 * (RIM - BORE) * THICKNESS).abs() < 1e-3);
}

#[test]
fn the_cutting_line_of_an_aligned_section_bends_at_its_axis_on_the_parent() {
    let plate = flange();
    let mut drawing = Drawing::new(DrawingId::from_raw(0), "Drawing 1".into());
    let section = through_the_bolts();

    drawing.views = [StandardView::Top].into();
    drawing.scale = DrawingScale::Ratio(ScaleRatio::new(1, 1));
    drawing.sections = vec![section.clone()];

    let evaluation = evaluate(&plate, &mut Recompute::default());
    let bodies = drawn_bodies(&plate, &evaluation, &drawing);
    let top = drawing_view(StandardView::Top, &bodies.solids()).unwrap();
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
    let centre = parent.on_sheet(Point2::ZERO);
    let toward_bolt = turned_bolt().normalize();

    let [start, bend, end] = line.chain[..] else {
        panic!("an aligned cutting line has three points");
    };

    assert!(start.x < parent.extent.min().x && close(start.y, centre.y));
    assert!((bend - centre).length() < CLOSE);
    assert!(((end - bend).normalize() - toward_bolt).length() < CLOSE);
    assert!((end - bend).length() > RIM);
    assert_eq!(line.ends.len(), 4);
    assert!(
        line.ends
            .iter()
            .filter(|(from, _)| (*from - bend).length() < CLOSE)
            .count()
            == 2
    );
    assert_eq!(
        plan.texts.iter().filter(|text| text.content == "A").count(),
        2
    );
}

#[test]
fn an_unusable_arm_angle_is_refused_in_words() {
    let mut editor = Editor::new(flange());

    let (id, letter) = new_section(&mut editor);

    let refused = |angle: Expression| {
        editor
            .document()
            .changing_drawing(id, "Align the section", |drawing| {
                drawing.section_mut(letter).unwrap().extent =
                    SectionExtent::Aligned(AlignedSection {
                        angle: angle.clone(),
                        ..AlignedSection::default()
                    });
            })
            .unwrap_err()
    };
    let flat = refused(Expression::number(0.0));
    let folded = refused(Expression::number(MAX_ARM_ANGLE));
    let past = refused(Expression::number(-30.0));
    let length = refused(Expression::parse_stored("5 mm").unwrap());
    let missing = refused(Expression::Parameter(ParameterId::from_raw(99)));
    let far = editor
        .document()
        .changing_drawing(id, "Move the axis", |drawing| {
            drawing.section_mut(letter).unwrap().extent = SectionExtent::Aligned(AlignedSection {
                through: AxisPlace::At(f64::INFINITY),
                ..AlignedSection::default()
            });
        })
        .unwrap_err();

    for refusal in [&flat, &folded, &past, &length] {
        assert_eq!(*refusal, EditError::SectionArmAngleOutOfRange { letter });
    }

    assert_eq!(missing, EditError::MissingParameter);
    assert_eq!(far, EditError::SectionArmAxisOutOfRange { letter });
    assert!(flat.to_string().contains("between 0° and 180°"));

    let mut transaction = editor.document().transaction("Spoke");

    let spoke = transaction.add_parameter("spoke", Expression::parse_stored("190 deg").unwrap());

    editor.apply(transaction.finish()).unwrap();

    let failed = lines_of(editor.document(), &aligned(Expression::Parameter(spoke))).unwrap_err();

    assert_eq!(failed, DrawingViewError::ArmAngleOutOfRange);
    assert!(failed.to_string().contains("between 0° and 180°"));
}

#[test]
fn an_aligned_section_is_stored_undoably_follows_its_parameter_and_is_carried_by_a_scaled_model() {
    let mut editor = Editor::new(flange());

    let (id, letter) = new_section(&mut editor);

    let mut transaction = editor.document().transaction("Spoke");

    let spoke = transaction.add_parameter("spoke", Expression::parse_stored("60 deg").unwrap());

    editor.apply(transaction.finish()).unwrap();

    let chosen = AlignedSection {
        through: AxisPlace::At(5.0),
        angle: Expression::Parameter(spoke),
        ..AlignedSection::default()
    };
    let to_aligned = editor
        .document()
        .changing_drawing(id, "Align the section", |drawing| {
            let section = drawing.section_mut(letter).unwrap();

            section.parent = StandardView::Top;
            section.plane = SectionPlane::Xz;
            section.place = SectionPlace::offset(0.0);
            section.extent = SectionExtent::Aligned(chosen.clone());
        })
        .unwrap();

    editor.apply(to_aligned).unwrap();

    let stored = |document: &Document| document.drawing(id).unwrap().section(letter).cloned();
    let made = stored(editor.document()).unwrap();
    let users = editor.document().parameter_user_ids(spoke);
    let mut scaled = editor.document().clone();

    let scaling = scaled
        .scaled(&ModelScale {
            factor: 2.0,
            centre: Point3::new(10.0, 5.0, 0.0),
            values: ScaledValues::Plain,
        })
        .unwrap();

    scaled.apply(scaling.transaction).unwrap();

    let doubled = stored(&scaled).unwrap();
    let resolved = doubled
        .resolve(
            &scaled,
            &evaluate(&scaled, &mut Recompute::default()),
            &ParameterValues::evaluate(&scaled),
        )
        .unwrap();
    let inlining = editor.document().inline_parameter(spoke).unwrap();
    let mut inlined = editor.document().clone();

    inlined.apply(inlining).unwrap();
    editor.undo().unwrap();

    let undone = stored(editor.document()).unwrap();

    assert_eq!(made.extent, SectionExtent::Aligned(chosen));
    assert_eq!(users, vec![ParameterUser::Drawing(id)]);
    assert_eq!(undone.extent, SectionExtent::Full);
    assert_eq!(
        doubled.extent.aligned().map(|aligned| aligned.through),
        Some(AxisPlace::At(5.0 * 2.0 - 10.0))
    );
    assert_eq!(resolved.arm, Some(SPOKE));
    assert_eq!(
        stored(&inlined)
            .unwrap()
            .extent
            .aligned()
            .and_then(AlignedSection::constant_angle),
        Some(SPOKE)
    );
}
