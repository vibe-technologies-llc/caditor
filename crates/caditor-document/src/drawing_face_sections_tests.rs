use caditor_expression::Expression;
use caditor_geometry::{Plane, Point2, Point3, Vector3};
use caditor_kernel::{FaceName, FaceReference, HiddenLineView};
use caditor_sketch::Sketch;

use crate::{combine_tests::evaluate, drawings_tests::total_hatched_area, *};

const CLOSE: f64 = 1e-6;
const DEPTH: f64 = 15.0;

struct Step {
    document: Document,
    outline: FeatureId,
    body: FeatureId,
}

fn stepped_block() -> Step {
    let mut document = Document::default();
    let mut sketch = Sketch::new(Plane::XZ);
    let corners = [
        (0.0, 0.0),
        (40.0, 0.0),
        (40.0, 10.0),
        (20.0, 10.0),
        (20.0, 20.0),
        (0.0, 20.0),
    ];

    for (index, corner) in corners.iter().enumerate() {
        let next = corners[(index + 1) % corners.len()];

        sketch.add_line(Point2::new(corner.0, corner.1), Point2::new(next.0, next.1));
    }

    let mut transaction = document.transaction("Build");

    let outline = transaction.add_feature("Step outline", FeatureKind::from(sketch));
    let body = transaction.add_feature(
        "Step",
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
    Step {
        document,
        outline,
        body,
    }
}

fn face_along(step: &Step, normal: Vector3) -> FaceAttachment {
    let evaluation = evaluate(&step.document, &mut Recompute::default());
    let solid = &evaluation
        .body_result(step.body)
        .unwrap()
        .solid()
        .unwrap()
        .solid;

    solid
        .faces()
        .filter_map(|(face, _)| FaceAttachment::capture(step.body, solid, face))
        .find(|(_, plane)| {
            (plane.normal() - normal).length() < CLOSE
                && plane.origin().dot(normal) > 10.0 - CLOSE
                && plane.origin().dot(normal) < 20.0 + CLOSE
        })
        .map(|(attachment, _)| attachment)
        .unwrap()
}

fn riser(step: &Step) -> FaceAttachment {
    face_along(step, Vector3::X)
}

fn tread(step: &Step) -> FaceAttachment {
    face_along(step, Vector3::Z)
}

fn through(letter: char, face: FaceAttachment, place: SectionPlace) -> SectionView {
    SectionView {
        letter,
        parent: StandardView::Front,
        plane: SectionPlane::Face(face),
        place,
        reversed: false,
        extent: SectionExtent::Full,
    }
}

fn lines_of(step: &Step, section: &SectionView) -> Result<ViewLines, DrawingViewError> {
    let drawing = Drawing::new(DrawingId::from_raw(0), "Drawing 1".into());
    let evaluation = evaluate(&step.document, &mut Recompute::default());

    let bodies = drawn_bodies(&step.document, &evaluation, &drawing);
    let resolved = section.resolve(
        &step.document,
        &evaluation,
        &ParameterValues::evaluate(&step.document),
    )?;
    section_view(section, resolved, &bodies.solids())
}

fn close(left: f64, right: f64) -> bool {
    (left - right).abs() < CLOSE
}

#[test]
fn a_section_through_a_step_face_cuts_at_its_offset_along_the_face_normal_either_way() {
    let step = stepped_block();
    let ahead = through('A', riser(&step), SectionPlace::offset(10.0));
    let turned = SectionView {
        reversed: true,
        ..ahead.clone()
    };

    let lines = lines_of(&step, &ahead).unwrap();
    let back = lines_of(&step, &turned).unwrap();
    let cut = lines.section.as_ref().unwrap();
    let cut_back = back.section.as_ref().unwrap();
    let size = lines.bounds.unwrap().size();
    let size_back = back.bounds.unwrap().size();

    assert!(close(cut.cutting.origin().x, 30.0));
    assert!((cut.cutting.normal() + Vector3::X).length() < CLOSE);
    assert!((cut_back.cutting.normal() - Vector3::X).length() < CLOSE);
    assert!(close(cut_back.cutting.origin().x, 30.0));
    assert!((total_hatched_area(&lines) - 10.0 * DEPTH).abs() < 1e-3);
    assert!((total_hatched_area(&back) - 10.0 * DEPTH).abs() < 1e-3);
    assert!(close(size.x, DEPTH) && close(size.y, 20.0));
    assert!(close(size_back.x, DEPTH) && close(size_back.y, 10.0));
}

#[test]
fn a_section_flush_with_a_step_face_cuts_along_it() {
    let step = stepped_block();
    let flush = through('A', tread(&step), SectionPlace::offset(0.0));
    let below = through('B', tread(&step), SectionPlace::offset(-5.0));

    let lines = lines_of(&step, &flush).unwrap();
    let lower = lines_of(&step, &below).unwrap();
    let cut = lines.section.as_ref().unwrap();

    assert!(close(cut.cutting.origin().z, 10.0));
    assert!((cut.cutting.normal() + Vector3::Z).length() < CLOSE);
    assert!((total_hatched_area(&lines) - 20.0 * DEPTH).abs() < 1e-3);
    assert!((total_hatched_area(&lower) - 40.0 * DEPTH).abs() < 1e-3);
}

#[test]
fn a_half_section_through_a_step_face_cuts_one_half() {
    let step = stepped_block();
    let halved = SectionView {
        extent: SectionExtent::Half(HalfSection::default()),
        ..through('A', riser(&step), SectionPlace::offset(10.0))
    };

    let lines = lines_of(&step, &halved).unwrap();
    let cut = lines.section.as_ref().unwrap();

    assert!(cut.symmetry.is_some());
    assert!((total_hatched_area(&lines) - 10.0 * DEPTH / 2.0).abs() < 1e-3);
}

#[test]
fn a_step_face_its_parent_sees_face_on_fails_in_words_and_another_view_cuts_it() {
    let mut step = stepped_block();

    let facing = SectionView {
        parent: StandardView::Top,
        ..through('A', tread(&step), SectionPlace::offset(-5.0))
    };
    let edge_on = through('B', tread(&step), SectionPlace::offset(-5.0));

    let (transaction, id) = step.document.adding_drawing(Vec::new()).unwrap();

    step.document.apply(transaction).unwrap();

    let stored = step.document.changing_drawing(id, "Sections", |drawing| {
        drawing.sections = vec![facing.clone(), edge_on.clone()];
    });
    let refused = lines_of(&step, &facing).unwrap_err();

    assert!(stored.is_ok());
    assert_eq!(
        refused,
        DrawingViewError::SectionFaceFacesParent {
            name: "Step".to_owned(),
            view: StandardView::Top,
        }
    );
    assert_eq!(
        refused.to_string(),
        "the top view sees the face of “Step” it cuts along face on rather than as a line"
    );
    assert!(lines_of(&step, &edge_on).is_ok());
}

#[test]
fn a_section_through_a_lost_face_or_body_fails_alone_in_words() {
    let mut step = stepped_block();

    let kept = through('A', riser(&step), SectionPlace::offset(10.0));
    let gone = through(
        'B',
        FaceAttachment {
            body: step.body,
            face: FaceReference::new(FaceName::from_digest(0x5eed), None, []),
        },
        SectionPlace::Centre,
    );
    let beside = SectionView {
        plane: SectionPlane::Yz,
        ..through('C', riser(&step), SectionPlace::offset(10.0))
    };

    let lost = lines_of(&step, &gone).unwrap_err();
    let drawn = lines_of(&step, &kept);
    let principal = lines_of(&step, &beside);
    let deletion = step
        .document
        .deletion(&[step.body, step.outline], "Delete step");

    step.document.apply(deletion).unwrap();

    assert_eq!(
        lost,
        DrawingViewError::SectionFaceLost {
            name: "Step".to_owned(),
        }
    );
    assert_eq!(
        lost.to_string(),
        "the face it cuts along is no longer on “Step”"
    );
    assert!(drawn.is_ok());
    assert!(principal.is_ok());
    assert_eq!(
        lines_of(&step, &kept).unwrap_err(),
        DrawingViewError::SectionBodyMissing
    );
}

#[test]
fn choosing_a_face_for_a_section_is_one_undoable_change() {
    let step = stepped_block();
    let face = riser(&step);
    let mut editor = Editor::new(step.document.clone());

    let (transaction, id) = editor.document().adding_drawing(Vec::new()).unwrap();

    editor.apply(transaction).unwrap();

    let (added, letter) = editor.document().adding_section_view(id).unwrap();

    editor.apply(added).unwrap();

    let principal = editor.document().drawing(id).unwrap().sections[0].clone();
    let chosen = editor
        .document()
        .changing_drawing(id, "Cut through a face", |drawing| {
            if let Some(section) = drawing.section_mut(letter) {
                section.plane = SectionPlane::Face(face.clone());
                section.place = SectionPlace::offset(0.0);
            }
        })
        .unwrap();

    editor.apply(chosen).unwrap();

    let cut = editor.document().drawing(id).unwrap().sections[0].clone();
    let bodies: Vec<FeatureId> = editor.document().drawings().section_face_bodies().collect();

    editor.undo().unwrap();

    let undone = editor.document().drawing(id).unwrap().sections[0].clone();

    assert_eq!(cut.plane, SectionPlane::Face(face));
    assert_eq!(bodies, [step.body]);
    assert_eq!(undone, principal);
    assert_eq!(
        editor.document().drawings().section_face_bodies().count(),
        0
    );
}

#[test]
fn scaling_the_model_keeps_a_face_section_and_its_crop_on_the_scaled_part() {
    let step = stepped_block();
    let mut document = step.document.clone();
    let crop = ViewCrop::spanning(Point2::new(-3.0, 0.5), Point2::new(4.0, 2.5));

    let (transaction, id) = document.adding_drawing(Vec::new()).unwrap();

    document.apply(transaction).unwrap();

    let change = document
        .changing_drawing(id, "Section", |drawing| {
            drawing.sections = vec![through('A', riser(&step), SectionPlace::offset(5.0))];
            drawing.crops.insert(DrawnView::Section('A'), crop);
        })
        .unwrap();

    document.apply(change).unwrap();

    let evaluation = evaluate(&document, &mut Recompute::default());
    let centre = Point3::new(1.0, 0.0, 0.0);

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

    let drawing = document.drawing(id).unwrap();
    let section = drawing.sections[0].clone();
    let scaled_step = Step {
        document: document.clone(),
        ..step
    };

    let lines = lines_of(&scaled_step, &section).unwrap();
    let frame = HiddenLineView::new(-Vector3::X, Vector3::Z).unwrap();
    let moved = frame.frame().to_local(-centre);
    let kept = drawing.crops[&DrawnView::Section('A')];

    assert_eq!(section.place, SectionPlace::offset(10.0));
    assert!(close(
        lines.section.unwrap().cutting.origin().x,
        (20.0 - 1.0) * 2.0 + 1.0 + 10.0
    ));
    assert!((kept.min - (crop.min * 2.0 + moved)).length() < 1e-9);
    assert!((kept.max - (crop.max * 2.0 + moved)).length() < 1e-9);
}

#[test]
fn a_stepped_section_flush_with_a_tread_reaching_past_its_step_hatches_what_it_cuts_beside_it() {
    let step = stepped_block();
    let stepped = SectionView {
        extent: SectionExtent::Stepped(vec![SectionStep::new(30.0, -5.0)]),
        ..through('A', tread(&step), SectionPlace::offset(0.0))
    };

    let lines = lines_of(&step, &stepped).unwrap();
    let cut = lines.section.as_ref().unwrap();

    assert_eq!(cut.steps.len(), 1);
    assert!(close(cut.steps[0].cutting.origin().z, 5.0));
    assert!((total_hatched_area(&lines) - (20.0 + 10.0) * DEPTH).abs() < 1e-3);
}
