use std::collections::BTreeMap;

use caditor_geometry::{Aabb2, Plane, Point2, Point3, Vector3};
use caditor_kernel::{Curve2, ViewPiece, Visibility};
use caditor_sketch::{EntityId, Sketch};

use crate::{combine_tests::evaluate, drawing_sheet::CuttingLine, *};

const CLOSE: f64 = 1e-6;
const BORE: f64 = 3.0;
const COLLAR: f64 = 10.0;
const NECK: f64 = 6.0;
const LENGTH: f64 = 30.0;

fn stepped_shaft() -> Document {
    let mut document = Document::default();
    let mut sketch = Sketch::new(Plane::XZ);
    let outline = [
        (BORE, 0.0),
        (COLLAR, 0.0),
        (COLLAR, 10.0),
        (NECK, 10.0),
        (NECK, LENGTH),
        (BORE, LENGTH),
    ];

    for (index, corner) in outline.iter().enumerate() {
        let next = outline[(index + 1) % outline.len()];

        sketch.add_line(Point2::new(corner.0, corner.1), Point2::new(next.0, next.1));
    }

    let mut transaction = document.transaction("Build");

    let profile = transaction.add_feature("Shaft profile", FeatureKind::from(sketch));

    transaction.add_feature(
        "Shaft",
        FeatureKind::Solid(SolidFeature::Revolve(Revolve {
            sketch: profile,
            regions: RegionChoice::All,
            axis: RevolveAxis::Sketch(EntityId::VERTICAL_AXIS),
            extent: RevolveExtent::Full,
            operation: BodyOperation::NewBody,
            start: None,
            other_bodies: Vec::new(),
            side: None,
            wall: None,
        })),
    );
    document.apply(transaction.finish()).unwrap();
    document
}

fn half(axis: SymmetryAxis, cut: CutHalf) -> SectionView {
    SectionView {
        letter: 'A',
        parent: StandardView::Front,
        plane: SectionPlane::Yz,
        place: SectionPlace::Centre,
        reversed: false,
        extent: SectionExtent::Half(HalfSection {
            axis,
            through: AxisPlace::Centre,
            cut,
        }),
    }
}

fn lines_of(document: &Document, section: &SectionView) -> ViewLines {
    let drawing = Drawing::new(DrawingId::from_raw(0), "Drawing 1".into());
    let evaluation = evaluate(document, &mut Recompute::default());

    let bodies = drawn_bodies(document, &evaluation, &drawing);
    let resolved = section
        .resolve(document, &evaluation, &ParameterValues::evaluate(document))
        .unwrap();
    section_view(section, resolved, &bodies.solids()).unwrap()
}

fn front_lines(document: &Document) -> ViewLines {
    let drawing = Drawing::new(DrawingId::from_raw(0), "Drawing 1".into());
    let evaluation = evaluate(document, &mut Recompute::default());

    let bodies = drawn_bodies(document, &evaluation, &drawing);
    drawing_view(StandardView::Front, &bodies.solids()).unwrap()
}

fn hatched(lines: &ViewLines) -> Aabb2 {
    Aabb2::from_points(
        lines
            .hatching()
            .iter()
            .flat_map(|region| &region.edges)
            .flat_map(|(start, end)| [*start, *end]),
    )
    .unwrap()
}

fn straight_at(piece: &ViewPiece, across: impl Fn(Point2) -> f64, at: f64) -> bool {
    let start = piece.curve.point(piece.range.start());
    let end = piece.curve.point(piece.range.end());

    matches!(piece.curve, Curve2::Line(_))
        && (across(start) - at).abs() < CLOSE
        && (across(end) - at).abs() < CLOSE
}

fn has_line_at(lines: &ViewLines, at: f64) -> bool {
    lines
        .drawn_pieces(false)
        .any(|piece| straight_at(piece, |point| point.x, at))
}

fn any_piece_at(lines: &ViewLines, at: f64) -> bool {
    lines
        .pieces
        .iter()
        .any(|piece| straight_at(piece, |point| point.x, at))
}

fn spans_parent(line: &CuttingLine, parent: &PlacedView) -> bool {
    let (low, high) = (
        line.chain[0].y.min(line.chain[1].y),
        line.chain[0].y.max(line.chain[1].y),
    );
    low < parent.extent.min().y && high > parent.extent.max().y
}

#[test]
fn a_half_section_of_a_stepped_shaft_cuts_one_half_and_shows_the_other_as_seen() {
    let shaft = stepped_shaft();
    let mut full = half(SymmetryAxis::Vertical, CutHalf::High);

    full.extent = SectionExtent::Full;

    let lines = lines_of(&shaft, &half(SymmetryAxis::Vertical, CutHalf::High));
    let whole = lines_of(&shaft, &full);
    let symmetry = lines.section.as_ref().unwrap().symmetry.unwrap();
    let cut = hatched(&lines);
    let bounds = lines.bounds.unwrap();

    assert_eq!(lines.hatching().len(), 1);
    assert!((cut.min().x - BORE).abs() < CLOSE && (cut.max().x - COLLAR).abs() < CLOSE);
    assert!(cut.min().y.abs() < CLOSE && (cut.max().y - LENGTH).abs() < CLOSE);
    assert!((hatched(&whole).min().x + COLLAR).abs() < CLOSE);

    assert_eq!(symmetry.axis, SymmetryAxis::Vertical);
    assert!(symmetry.at.abs() < CLOSE);
    assert!((symmetry.plane.normal() - Vector3::Y).length() < CLOSE);

    assert!(has_line_at(&lines, -COLLAR) && has_line_at(&lines, -NECK));
    assert!(has_line_at(&lines, BORE));
    assert!(!has_line_at(&lines, -BORE));
    assert!(!any_piece_at(&lines, 0.0));
    assert!(any_piece_at(&lines, -BORE));
    assert!(has_line_at(&whole, -BORE));
    assert!(
        lines
            .drawn_pieces(true)
            .all(|piece| piece.visibility == Visibility::Visible)
    );
    assert!((bounds.min().x + COLLAR).abs() < CLOSE && (bounds.max().x - COLLAR).abs() < CLOSE);
}

#[test]
fn switching_sides_cuts_the_other_half() {
    let shaft = stepped_shaft();

    let left = lines_of(&shaft, &half(SymmetryAxis::Vertical, CutHalf::Low));
    let cut = hatched(&left);
    let symmetry = left.section.as_ref().unwrap().symmetry.unwrap();

    assert!((cut.min().x + COLLAR).abs() < CLOSE && (cut.max().x + BORE).abs() < CLOSE);
    assert!((symmetry.plane.normal() + Vector3::Y).length() < CLOSE);
    assert!(has_line_at(&left, COLLAR) && !has_line_at(&left, BORE));
    assert!(has_line_at(&left, -BORE));
}

#[test]
fn a_horizontal_symmetry_line_cuts_the_upper_or_lower_half_at_the_chosen_height() {
    let shaft = stepped_shaft();
    let mut upper = half(SymmetryAxis::Horizontal, CutHalf::High);

    upper.extent = SectionExtent::Half(HalfSection {
        axis: SymmetryAxis::Horizontal,
        through: AxisPlace::At(20.0),
        cut: CutHalf::High,
    });

    let lines = lines_of(&shaft, &upper);
    let centred = lines_of(&shaft, &half(SymmetryAxis::Horizontal, CutHalf::Low));
    let cut = hatched(&lines);
    let below = hatched(&centred);

    assert!((cut.min().y - 20.0).abs() < CLOSE && (cut.max().y - LENGTH).abs() < CLOSE);
    assert!((cut.min().x + NECK).abs() < CLOSE && (cut.max().x - NECK).abs() < CLOSE);
    assert!(below.min().y.abs() < CLOSE && (below.max().y - LENGTH / 2.0).abs() < CLOSE);
    assert!(
        !lines
            .pieces
            .iter()
            .any(|piece| straight_at(piece, |point| point.y, 20.0))
    );
}

#[test]
fn the_symmetry_line_is_drawn_across_the_view_as_a_centre_line() {
    let shaft = stepped_shaft();

    let lines = lines_of(&shaft, &half(SymmetryAxis::Vertical, CutHalf::High));
    let placed = PlacedView::new(
        DrawnView::Section('A'),
        Point2::new(100.0, 100.0),
        2.0,
        lines.bounds.unwrap(),
    );

    let (from, to) = drawn_symmetry_line(&lines, &placed).unwrap();
    let full = lines_of(&shaft, &{
        let mut full = half(SymmetryAxis::Vertical, CutHalf::High);

        full.extent = SectionExtent::Full;
        full
    });

    assert!((from.x - 100.0).abs() < CLOSE && (to.x - 100.0).abs() < CLOSE);
    assert!((from.y - (100.0 - 2.0)).abs() < CLOSE);
    assert!((to.y - (100.0 + LENGTH * 2.0 + 2.0)).abs() < CLOSE);
    assert_eq!(drawn_symmetry_line(&full, &placed), None);
}

#[test]
fn the_cutting_line_of_a_half_section_turns_at_the_symmetry_line_on_the_parent() {
    let shaft = stepped_shaft();
    let mut drawing = Drawing::new(DrawingId::from_raw(0), "Drawing 1".into());
    let section = SectionView {
        extent: SectionExtent::Half(HalfSection {
            axis: SymmetryAxis::Horizontal,
            through: AxisPlace::Centre,
            cut: CutHalf::High,
        }),
        ..half(SymmetryAxis::Horizontal, CutHalf::High)
    };

    drawing.views = [StandardView::Front].into();
    drawing.scale = DrawingScale::Ratio(ScaleRatio::new(1, 1));
    drawing.sections = vec![section.clone()];

    let front = front_lines(&shaft);
    let lines = lines_of(&shaft, &section);

    let extents = BTreeMap::from([
        (
            DrawnView::Standard(StandardView::Front),
            front.bounds.unwrap(),
        ),
        (DrawnView::Section('A'), lines.bounds.unwrap()),
    ]);
    let cuts = BTreeMap::from([('A', lines.section.as_ref().unwrap().sheet_cut())]);
    let full_cuts = BTreeMap::from([('A', lines.section.as_ref().unwrap().cutting.into())]);

    let plan = lay_out_sheet(&drawing, &TitleFields::default(), &extents, &cuts);
    let full_plan = lay_out_sheet(&drawing, &TitleFields::default(), &extents, &full_cuts);
    let parent = plan
        .views
        .iter()
        .find(|placed| placed.view == DrawnView::Standard(StandardView::Front))
        .unwrap();
    let line = plan.cutting.first().unwrap();
    let corner = parent.on_sheet(Point2::new(0.0, LENGTH / 2.0));
    let top = parent.on_sheet(Point2::new(0.0, LENGTH));
    let letters = |plan: &SheetPlan| plan.texts.iter().filter(|text| text.content == "A").count();
    let [outer, leg] = line.ends[..] else {
        panic!("a turned cutting line has two thick strokes");
    };

    assert!((line.chain[0] - corner).length() < CLOSE);
    assert!((line.chain[1].x - top.x).abs() < CLOSE && line.chain[1].y > top.y);
    assert!((leg.0 - corner).length() < CLOSE);
    assert!((leg.1.y - corner.y).abs() < CLOSE && leg.1.x > corner.x);
    assert!((outer.0 - line.chain[1]).length() < CLOSE && outer.1.y < outer.0.y);
    assert_eq!(letters(&plan), 1);
    assert_eq!(letters(&full_plan), 2);
    assert!(spans_parent(full_plan.cutting.first().unwrap(), parent));
}

#[test]
fn a_half_section_whose_line_the_parent_sees_face_on_keeps_the_whole_cutting_line() {
    let shaft = stepped_shaft();
    let mut drawing = Drawing::new(DrawingId::from_raw(0), "Drawing 1".into());
    let section = half(SymmetryAxis::Vertical, CutHalf::High);

    drawing.views = [StandardView::Front].into();
    drawing.sections = vec![section.clone()];

    let front = front_lines(&shaft);
    let lines = lines_of(&shaft, &section);

    let extents = BTreeMap::from([
        (
            DrawnView::Standard(StandardView::Front),
            front.bounds.unwrap(),
        ),
        (DrawnView::Section('A'), lines.bounds.unwrap()),
    ]);
    let cuts = BTreeMap::from([('A', lines.section.as_ref().unwrap().sheet_cut())]);

    let plan = lay_out_sheet(&drawing, &TitleFields::default(), &extents, &cuts);
    let line = plan.cutting.first().unwrap();
    let parent = plan
        .views
        .iter()
        .find(|placed| placed.view == DrawnView::Standard(StandardView::Front))
        .unwrap();

    assert!(spans_parent(line, parent));
    assert_eq!(
        plan.texts.iter().filter(|text| text.content == "A").count(),
        2
    );
}

#[test]
fn a_half_section_is_stored_undoably_checked_and_carried_by_a_scaled_model() {
    let mut editor = Editor::new(stepped_shaft());

    let id = {
        let (transaction, id) = editor.document().adding_drawing(Vec::new()).unwrap();

        editor.apply(transaction).unwrap();
        id
    };
    let (added, letter) = editor.document().adding_section_view(id).unwrap();

    editor.apply(added).unwrap();

    let halved = SectionExtent::Half(HalfSection {
        axis: SymmetryAxis::Vertical,
        through: AxisPlace::At(4.0),
        cut: CutHalf::Low,
    });
    let to_half = editor
        .document()
        .changing_drawing(id, "Make a half section", |drawing| {
            drawing.section_mut(letter).unwrap().extent = halved.clone();
        })
        .unwrap();
    let far = editor
        .document()
        .changing_drawing(id, "Move the symmetry line", |drawing| {
            drawing.section_mut(letter).unwrap().extent = SectionExtent::Half(HalfSection {
                through: AxisPlace::At(f64::INFINITY),
                ..HalfSection::default()
            });
        })
        .unwrap_err();

    editor.apply(to_half).unwrap();

    let stored = editor
        .document()
        .drawing(id)
        .unwrap()
        .section(letter)
        .unwrap()
        .extent
        .clone();
    let mut scaled = editor.document().clone();

    let scaling = scaled
        .scaled(&ModelScale {
            factor: 2.0,
            centre: Point3::new(0.0, 5.0, 0.0),
            values: ScaledValues::Plain,
        })
        .unwrap();

    scaled.apply(scaling.transaction).unwrap();
    editor.undo().unwrap();

    let doubled = scaled
        .drawing(id)
        .unwrap()
        .section(letter)
        .unwrap()
        .extent
        .clone();

    let undone = editor
        .document()
        .drawing(id)
        .unwrap()
        .section(letter)
        .unwrap()
        .extent
        .clone();

    assert_eq!(stored, halved);
    assert_eq!(far, EditError::SectionAxisOutOfRange { letter });
    assert_eq!(undone, SectionExtent::Full);
    assert_eq!(
        doubled.half().map(|half| half.through),
        Some(AxisPlace::At(3.0))
    );
}
