use std::{collections::BTreeSet, fs};

use caditor_document::{
    AlignedSection, AnnotationId, ArmTurn, AuxiliaryView, AxisPlace, CentreMark, CentreTarget,
    CutHalf, DetailParent, DetailScale, DetailView, DimensionDirection, DimensionMeasure,
    DimensionSet, DimensionSetKind, DimensionTolerance, Drawing, DrawingCallout, DrawingDimension,
    DrawingId, DrawingNote, DrawingRevision, DrawingScale, Drawings, DrawnView, EdgePoint,
    EdgeSpot, FaceAttachment, HalfSection, IsoFit, NoteLeader, Projection, ScaleRatio,
    SectionExtent, SectionPlace, SectionPlane, SectionStep, SectionView, SetAxis, SheetOrientation,
    SheetSize, StandardView, SymmetryAxis, ViewCrop,
};
use caditor_geometry::Point2;
use caditor_kernel::{EdgeName, FaceName, FaceReference};

use super::*;

pub(super) fn drawings_of(base: FeatureId) -> Drawings {
    let mut workshop = Drawing::new(DrawingId::from_raw(0), "Workshop".to_owned());

    workshop.size = SheetSize::A4;
    workshop.orientation = SheetOrientation::Portrait;
    workshop.projection = Projection::ThirdAngle;
    workshop.scale = DrawingScale::Ratio(ScaleRatio::new(1, 2));
    workshop.views = [StandardView::Front, StandardView::Left]
        .into_iter()
        .collect::<BTreeSet<_>>();
    workshop.bodies = vec![base];
    workshop.hidden_lines = false;

    let overview = Drawing::new(DrawingId::from_raw(3), "Overview".to_owned());
    Drawings {
        drawings: vec![workshop, overview],
        next_id: 5,
    }
}

pub(super) fn sectioned_drawings_of(base: FeatureId) -> Drawings {
    let mut drawings = drawings_of(base);

    if let Some(workshop) = drawings.drawings.first_mut() {
        workshop.sections = vec![
            SectionView {
                letter: 'A',
                parent: StandardView::Front,
                plane: SectionPlane::Yz,
                place: SectionPlace::Centre,
                reversed: false,
                extent: SectionExtent::Full,
            },
            SectionView {
                letter: 'C',
                parent: StandardView::Left,
                plane: SectionPlane::Xy,
                place: SectionPlace::offset(-2.5),
                reversed: true,
                extent: SectionExtent::Full,
            },
        ];
    }
    drawings
}

pub(super) fn detailed_drawings_of(base: FeatureId) -> Drawings {
    let mut drawings = sectioned_drawings_of(base);

    if let Some(workshop) = drawings.drawings.first_mut() {
        workshop.details = vec![
            DetailView {
                letter: 'B',
                parent: DetailParent::Standard(StandardView::Front),
                centre: Point2::new(12.5, -3.25),
                radius: 4.0,
                scale: DetailScale::Enlarged,
            },
            DetailView {
                letter: 'D',
                parent: DetailParent::Section('A'),
                centre: Point2::new(0.0, 1.5),
                radius: 0.75,
                scale: DetailScale::Ratio(ScaleRatio::new(10, 1)),
            },
        ];
    }
    drawings
}

pub(super) fn placed_drawings_of(base: FeatureId) -> Drawings {
    let mut drawings = detailed_drawings_of(base);

    if let Some(workshop) = drawings.drawings.first_mut() {
        workshop.positions = [
            (
                DrawnView::Standard(StandardView::Front),
                Point2::new(-20.5, 12.0),
            ),
            (
                DrawnView::Standard(StandardView::Left),
                Point2::new(60.0, 0.0),
            ),
            (DrawnView::Section('C'), Point2::new(40.0, -75.25)),
            (DrawnView::Detail('B'), Point2::new(-80.0, -60.0)),
        ]
        .into_iter()
        .collect();
    }
    drawings
}

pub(super) fn cropped_drawings_of(base: FeatureId) -> Drawings {
    let mut drawings = placed_drawings_of(base);

    if let Some(workshop) = drawings.drawings.first_mut() {
        workshop.crops = [
            (
                DrawnView::Standard(StandardView::Front),
                ViewCrop::spanning(Point2::new(-2.5, -1.0), Point2::new(12.0, 6.25)),
            ),
            (
                DrawnView::Section('C'),
                ViewCrop::spanning(Point2::new(0.0, 0.0), Point2::new(4.5, 3.0)),
            ),
        ]
        .into_iter()
        .collect();
    }
    drawings
}

pub(super) fn annotated_drawings_of(base: FeatureId) -> Drawings {
    let mut drawings = placed_drawings_of(base);

    if let Some(workshop) = drawings.drawings.first_mut() {
        let edge = |digest| EdgeName::from_digest(digest);

        workshop.dimensions = vec![
            DrawingDimension {
                id: AnnotationId::from_raw(0),
                view: DrawnView::Standard(StandardView::Front),
                measure: DimensionMeasure::Linear {
                    from: EdgePoint {
                        edge: edge(0xa1),
                        spot: EdgeSpot::Start,
                    },
                    to: EdgePoint {
                        edge: edge(0xa2),
                        spot: EdgeSpot::Centre,
                    },
                    direction: DimensionDirection::Horizontal,
                },
                place: Point2::new(5.0, 22.5),
                decimals: 1,
                text_offset: 0.0,
                tolerance: None,
            },
            DrawingDimension {
                id: AnnotationId::from_raw(2),
                view: DrawnView::Section('A'),
                measure: DimensionMeasure::Parallel {
                    first: edge(0xb1),
                    second: edge(0xb2),
                },
                place: Point2::new(-8.0, 0.0),
                decimals: 2,
                text_offset: 4.5,
                tolerance: None,
            },
            DrawingDimension {
                id: AnnotationId::from_raw(3),
                view: DrawnView::Detail('B'),
                measure: DimensionMeasure::Diameter(edge(0xc1)),
                place: Point2::new(14.0, -1.0),
                decimals: 3,
                text_offset: 0.0,
                tolerance: None,
            },
            DrawingDimension {
                id: AnnotationId::from_raw(4),
                view: DrawnView::Standard(StandardView::Left),
                measure: DimensionMeasure::Radius(edge(0xc2)),
                place: Point2::new(3.0, 3.0),
                decimals: 0,
                text_offset: 0.0,
                tolerance: None,
            },
            DrawingDimension {
                id: AnnotationId::from_raw(5),
                view: DrawnView::Standard(StandardView::Front),
                measure: DimensionMeasure::Angle {
                    first: edge(0xd1),
                    second: edge(0xd2),
                },
                place: Point2::new(1.0, 1.0),
                decimals: 2,
                text_offset: -2.0,
                tolerance: None,
            },
        ];
        workshop.notes = vec![
            DrawingNote {
                id: AnnotationId::from_raw(1),
                text: "Break all sharp edges".to_owned(),
                at: Point2::new(-90.0, -40.0),
                leader: None,
            },
            DrawingNote {
                id: AnnotationId::from_raw(6),
                text: "Ground face".to_owned(),
                at: Point2::new(70.0, 50.0),
                leader: Some(NoteLeader {
                    view: DrawnView::Standard(StandardView::Front),
                    edge: edge(0xe1),
                }),
            },
        ];
        workshop.next_annotation = 9;
    }
    drawings
}

pub(super) fn marked_drawings_of(base: FeatureId) -> Drawings {
    let mut drawings = annotated_drawings_of(base);

    if let Some(workshop) = drawings.drawings.first_mut() {
        let tolerances = [
            DimensionTolerance::Symmetric(0.1),
            DimensionTolerance::Deviations {
                upper: 0.02,
                lower: -0.01,
            },
            DimensionTolerance::Fit {
                fit: IsoFit::from_code("H7").unwrap(),
                deviations: true,
            },
            DimensionTolerance::Limits {
                upper: 0.5,
                lower: 0.0,
            },
        ];

        for (dimension, tolerance) in workshop.dimensions.iter_mut().zip(tolerances) {
            dimension.tolerance = Some(tolerance);
        }

        workshop.centres = vec![
            CentreMark {
                id: AnnotationId::from_raw(7),
                view: DrawnView::Standard(StandardView::Front),
                target: CentreTarget::Circle(EdgeName::from_digest(0xf1)),
            },
            CentreMark {
                id: AnnotationId::from_raw(8),
                view: DrawnView::Detail('B'),
                target: CentreTarget::Cylinder(FaceName::from_digest(0xf2)),
            },
        ];
        workshop.callouts = vec![DrawingCallout {
            id: AnnotationId::from_raw(9),
            view: DrawnView::Standard(StandardView::Left),
            feature: base,
            edge: EdgeName::from_digest(0xf3),
            at: Point2::new(-60.0, 30.5),
        }];
        workshop.next_annotation = 12;
    }
    drawings
}

pub(super) fn cylinder_diameter_drawings_of(base: FeatureId) -> Drawings {
    let mut drawings = marked_drawings_of(base);

    if let Some(workshop) = drawings.drawings.first_mut() {
        workshop.dimensions.push(DrawingDimension {
            id: AnnotationId::from_raw(12),
            view: DrawnView::Standard(StandardView::Front),
            measure: DimensionMeasure::CylinderDiameter(FaceName::from_digest(0xf4)),
            place: Point2::new(6.5, -2.0),
            decimals: 2,
            text_offset: 0.0,
            tolerance: Some(DimensionTolerance::Fit {
                fit: IsoFit::from_code("h7").unwrap(),
                deviations: false,
            }),
        });
        workshop.next_annotation = 13;
    }
    drawings
}

pub(super) fn revised_drawings_of(base: FeatureId) -> Drawings {
    let mut drawings = cylinder_diameter_drawings_of(base);

    if let Some(workshop) = drawings.drawings.first_mut() {
        workshop.revisions = vec![
            DrawingRevision {
                mark: "A".to_owned(),
                description: "First issue".to_owned(),
                date: "2026-11-02".to_owned(),
                approved: "Workshop lead".to_owned(),
            },
            DrawingRevision {
                mark: "B".to_owned(),
                description: "Bore widened to ⌀8".to_owned(),
                date: "2026-12-14".to_owned(),
                approved: String::new(),
            },
        ];
    }
    drawings
}

pub(super) fn with_revisions() -> (Document, Transaction) {
    let (document, base, _) = solid_model();
    let change = Transaction::single(
        "Revisions",
        Edit::SetDrawings {
            drawings: Box::new(revised_drawings_of(base)),
        },
    );
    (document, change)
}

pub(super) fn with_cylinder_diameters() -> (Document, Transaction) {
    let (document, base, _) = solid_model();
    let change = Transaction::single(
        "Cylinder diameters",
        Edit::SetDrawings {
            drawings: Box::new(cylinder_diameter_drawings_of(base)),
        },
    );
    (document, change)
}

pub(super) fn with_marks() -> (Document, Transaction) {
    let (document, base, _) = solid_model();
    let change = Transaction::single(
        "Centre marks, callouts and tolerances",
        Edit::SetDrawings {
            drawings: Box::new(marked_drawings_of(base)),
        },
    );
    (document, change)
}

pub(super) fn with_annotations() -> (Document, Transaction) {
    let (document, base, _) = solid_model();
    let change = Transaction::single(
        "Dimensions and notes",
        Edit::SetDrawings {
            drawings: Box::new(annotated_drawings_of(base)),
        },
    );
    (document, change)
}

pub(super) fn with_placed_views() -> (Document, Transaction) {
    let (document, base, _) = solid_model();
    let change = Transaction::single(
        "Placed views",
        Edit::SetDrawings {
            drawings: Box::new(placed_drawings_of(base)),
        },
    );
    (document, change)
}

pub(super) fn with_cropped_views() -> (Document, Transaction) {
    let (document, base, _) = solid_model();
    let change = Transaction::single(
        "Cropped views",
        Edit::SetDrawings {
            drawings: Box::new(cropped_drawings_of(base)),
        },
    );
    (document, change)
}

pub(super) fn with_detail_views() -> (Document, Transaction) {
    let (document, base, _) = solid_model();
    let change = Transaction::single(
        "Detail views",
        Edit::SetDrawings {
            drawings: Box::new(detailed_drawings_of(base)),
        },
    );
    (document, change)
}

pub(super) fn with_section_views() -> (Document, Transaction) {
    let (document, base, _) = solid_model();
    let change = Transaction::single(
        "Section views",
        Edit::SetDrawings {
            drawings: Box::new(sectioned_drawings_of(base)),
        },
    );
    (document, change)
}

pub(super) fn with_drawings() -> (Document, Transaction) {
    let (document, base, _) = solid_model();
    let change = Transaction::single(
        "Drawings",
        Edit::SetDrawings {
            drawings: Box::new(drawings_of(base)),
        },
    );
    (document, change)
}

#[test]
fn drawings_survive_saving_the_journal_and_its_snapshot() {
    let (mut document, change) = with_drawings();
    let plain = encode(&document).unwrap();

    let undo = document.apply(change.clone()).unwrap();

    let text = encode(&document).unwrap();
    let loaded = decode_text(&text);
    let journaled: format::TransactionRecord =
        through_binary(&serde_json::to_string(&format::transaction_record(&change)).unwrap());
    let undone: format::TransactionRecord =
        through_binary(&serde_json::to_string(&format::transaction_record(&undo)).unwrap());
    let recovered = journal::decode_journal(
        &journal::encode_journal(
            &journal::JournalHead {
                file: None,
                on_disk: None,
                loaded_with_problems: false,
                folded: 0,
            },
            &document,
            &[],
        )
        .unwrap(),
    )
    .unwrap();

    assert!(!plain.contains("\"drawings\""));
    assert!(text.contains("\"drawings\""), "{text}");
    assert_eq!(loaded.issues, Vec::<String>::new());
    assert_eq!(loaded.document, document);
    assert_eq!(loaded.document.drawings().next_id, 5);
    assert_eq!(format::restore_transaction(journaled), Some(change));
    assert_eq!(format::restore_transaction(undone), Some(undo));
    assert_eq!(recovered.issues, Vec::<String>::new());
    assert_eq!(recovered.base, document);
}

#[test]
fn models_saved_before_drawings_load_with_none() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus/model-1");
    let older = ["document.caditor", "bodies.caditor", "faces.caditor"];

    for name in older {
        let bytes = fs::read(folder.join(name)).unwrap();
        let loaded = decode(&bytes).unwrap();

        assert_eq!(loaded.issues, Vec::<String>::new(), "{name}");
        assert!(loaded.document.drawings().is_empty(), "{name}");
    }
}

#[test]
fn drawings_that_cannot_be_read_are_repaired_and_reported() {
    let (document, base, _) = solid_model();
    let body = base.raw();
    let drawings = format!(
        r#"{{"drawings":{{"drawings":[{{"id":1,"name":"Shop","size":"a9","orientation":"sideways","projection":"fourth_angle","scale":{{"ratio":{{"sheet":0,"model":2}}}},"views":["front","bottom"],"bodies":[{body}]}},{{"id":1,"name":"Again"}},{{"id":2,"name":"shop","scale":"warped"}},{{"id":4,"name":"  "}},{{"name":"No number"}}],"next_id":2}}}}"#
    );
    let text = format!("{}\n{drawings}", encode(&document).unwrap());

    let loaded = decode_text(&text);
    let restored = loaded.document.drawings();
    let names: Vec<&str> = restored
        .drawings
        .iter()
        .map(|drawing| drawing.name.as_str())
        .collect();
    let shop = &restored.drawings[0];

    assert_eq!(names, ["Shop", "shop 2", "Drawing 3"]);
    assert_eq!(shop.size, SheetSize::A3);
    assert_eq!(shop.orientation, SheetOrientation::Landscape);
    assert_eq!(shop.projection, Projection::FirstAngle);
    assert_eq!(shop.scale, DrawingScale::Fit);
    assert_eq!(shop.views, BTreeSet::from([StandardView::Front]));
    assert_eq!(shop.bodies, vec![base]);
    assert!(shop.hidden_lines);
    assert_eq!(restored.next_id, 5);
    assert!(issues_mention(
        &loaded,
        "The sheet size of the drawing “Shop”"
    ));
    assert!(issues_mention(
        &loaded,
        "The projection of the drawing “Shop”"
    ));
    assert!(issues_mention(
        &loaded,
        "The scale 0:2 of the drawing “Shop”"
    ));
    assert!(issues_mention(&loaded, "1 views of the drawing “Shop”"));
    assert!(issues_mention(&loaded, "Two drawings had the same number"));
    assert!(issues_mention(&loaded, "Two drawings were called “shop”"));
    assert!(issues_mention(&loaded, "The scale of the drawing “shop 2”"));
    assert!(issues_mention(&loaded, "A drawing had no name"));
    assert!(issues_mention(&loaded, "A drawing could not be read"));
}

#[test]
fn section_views_survive_saving_and_the_journal() {
    let (mut document, change) = with_section_views();

    let undo = document.apply(change.clone()).unwrap();

    let text = encode(&document).unwrap();
    let loaded = decode_text(&text);
    let journaled: format::TransactionRecord =
        through_binary(&serde_json::to_string(&format::transaction_record(&change)).unwrap());
    let undone: format::TransactionRecord =
        through_binary(&serde_json::to_string(&format::transaction_record(&undo)).unwrap());

    assert!(text.contains("\"sections\""), "{text}");
    assert!(text.contains("\"offset\":-2.5"), "{text}");
    assert_eq!(loaded.issues, Vec::<String>::new());
    assert_eq!(loaded.document, document);
    assert_eq!(format::restore_transaction(journaled), Some(change));
    assert_eq!(format::restore_transaction(undone), Some(undo));
}

#[test]
fn drawings_saved_before_section_views_load_with_none() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus/model-1");
    let bytes = fs::read(folder.join("drawings.caditor")).unwrap();

    let loaded = decode(&bytes).unwrap();

    assert_eq!(loaded.issues, Vec::<String>::new());
    assert_eq!(loaded.document.drawings().drawings.len(), 2);
    assert!(
        loaded
            .document
            .drawings()
            .drawings
            .iter()
            .all(|drawing| drawing.sections.is_empty())
    );
}

#[test]
fn section_views_that_cannot_be_read_are_repaired_and_reported() {
    let (document, _, _) = solid_model();
    let drawings = r#"{"drawings":{"drawings":[{"id":1,"name":"Shop","views":["front"],"sections":[{"letter":"A","parent":"front","plane":"xz","place":{"offset":3.0}},{"letter":"A","parent":"bottom","plane":"yz","place":"anywhere","reversed":true},{"letter":"Q","parent":"top","plane":"tilted","place":{"offset":1e300}},{"parent":"front"},7]}],"next_id":2}}"#;
    let text = format!("{}\n{drawings}", encode(&document).unwrap());

    let loaded = decode_text(&text);
    let sections = &loaded.document.drawings().drawings[0].sections;
    let letters: Vec<char> = sections.iter().map(|section| section.letter).collect();

    assert_eq!(letters, ['A', 'B', 'C']);
    assert_eq!(sections[0].plane, SectionPlane::Yz);
    assert_eq!(sections[0].place, SectionPlace::offset(3.0));
    assert_eq!(sections[1].parent, StandardView::Front);
    assert_eq!(sections[1].place, SectionPlace::Centre);
    assert!(sections[1].reversed);
    assert_eq!(sections[2].parent, StandardView::Top);
    assert_eq!(sections[2].plane, SectionPlane::Yz);
    assert_eq!(sections[2].place, SectionPlace::Centre);
    assert!(issues_mention(&loaded, "The plane of section A\u{2013}A"));
    assert!(issues_mention(&loaded, "so it is B\u{2013}B"));
    assert!(issues_mention(
        &loaded,
        "The view section B\u{2013}B is cut on"
    ));
    assert!(issues_mention(&loaded, "Where section B\u{2013}B cuts"));
    assert!(issues_mention(&loaded, "Where section C\u{2013}C cuts"));
    assert!(issues_mention(
        &loaded,
        "A section view of the drawing “Shop” could not be read"
    ));
}

pub(super) fn with_datum_sections() -> (Document, Transaction) {
    use caditor_document::{Datum, DatumPlane};

    let (mut document, base, _) = solid_model();
    let mut transaction = document.transaction("Plane");

    let plane = transaction.add_feature(
        "Middle",
        FeatureKind::Datum(Datum::Plane(DatumPlane {
            base: PlaneReference::Principal(PrincipalPlane::Yz),
            rotation: None,
            offset: Expression::Measure(3.0, Unit::Millimetre),
        })),
    );

    document.apply(transaction.finish()).unwrap();

    let mut drawings = drawings_of(base);

    if let Some(workshop) = drawings.drawings.first_mut() {
        workshop.sections = vec![
            SectionView {
                letter: 'A',
                parent: StandardView::Front,
                plane: SectionPlane::Datum(plane),
                place: SectionPlace::offset(-0.5),
                reversed: false,
                extent: SectionExtent::Full,
            },
            SectionView {
                letter: 'B',
                parent: StandardView::Top,
                plane: SectionPlane::Datum(plane),
                place: SectionPlace::Centre,
                reversed: true,
                extent: SectionExtent::Full,
            },
            SectionView {
                letter: 'C',
                parent: StandardView::Front,
                plane: SectionPlane::Xy,
                place: SectionPlace::Centre,
                reversed: false,
                extent: SectionExtent::Full,
            },
        ];
    }

    let change = Transaction::single(
        "Datum sections",
        Edit::SetDrawings {
            drawings: Box::new(drawings),
        },
    );
    (document, change)
}

#[test]
fn a_section_through_a_datum_plane_survives_saving_and_the_journal() {
    let (mut document, change) = with_datum_sections();

    let undo = document.apply(change.clone()).unwrap();

    let datum = document.drawings().drawings[0].sections[0]
        .plane
        .datum()
        .unwrap();
    let text = encode(&document).unwrap();
    let loaded = decode_text(&text);
    let journaled: format::TransactionRecord =
        through_binary(&serde_json::to_string(&format::transaction_record(&change)).unwrap());
    let undone: format::TransactionRecord =
        through_binary(&serde_json::to_string(&format::transaction_record(&undo)).unwrap());

    assert!(
        text.contains(&format!("{{\"datum\":{},\"letter\":\"A\"", datum.raw())),
        "{text}"
    );
    assert!(text.contains("\"plane\":\"datum\""), "{text}");
    assert!(text.contains("{\"letter\":\"C\""), "{text}");
    assert_eq!(loaded.issues, Vec::<String>::new());
    assert_eq!(loaded.document, document);
    assert_eq!(format::restore_transaction(journaled), Some(change));
    assert_eq!(format::restore_transaction(undone), Some(undo));
}

#[test]
fn sections_saved_before_datum_planes_read_on_their_principal_planes() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus/model-1");
    let bytes = fs::read(folder.join("section-views.caditor")).unwrap();
    let (document, _, _) = solid_model();
    let older = r#"{"drawings":{"drawings":[{"id":1,"name":"Shop","size":"a3","orientation":"landscape","projection":"first_angle","views":["front"],"sections":[{"letter":"A","parent":"front","plane":"yz","place":{"offset":2.0}},{"letter":"B","parent":"top","plane":"xz","place":"centre","reversed":true}]}],"next_id":2}}"#;
    let text = format!("{}\n{older}", encode(&document).unwrap());

    let corpus = decode(&bytes).unwrap();
    let written = decode_text(&text);
    let planes = |loaded: &Loaded| -> Vec<SectionPlane> {
        loaded.document.drawings().drawings[0]
            .sections
            .iter()
            .map(|section| section.plane.clone())
            .collect()
    };

    assert_eq!(corpus.issues, Vec::<String>::new());
    assert_eq!(planes(&corpus), [SectionPlane::Yz, SectionPlane::Xy]);
    assert_eq!(written.issues, Vec::<String>::new());
    assert_eq!(planes(&written), [SectionPlane::Yz, SectionPlane::Xz]);
}

#[test]
fn a_datum_section_that_cannot_be_read_falls_back_to_a_principal_plane() {
    let (document, _, _) = solid_model();
    let drawings = format!(
        r#"{{"drawings":{{"drawings":[{{"id":1,"name":"Shop","views":["front"],"sections":[{{"letter":"A","parent":"front","plane":"datum"}},{{"letter":"B","parent":"top","plane":"datum","datum":{}}},{{"letter":"C","parent":"front","plane":"datum","datum":40,"place":{{"offset":1.5}}}}]}}],"next_id":2}}}}"#,
        u64::MAX
    );
    let text = format!("{}\n{drawings}", encode(&document).unwrap());

    let loaded = decode_text(&text);
    let sections = &loaded.document.drawings().drawings[0].sections;
    let planes: Vec<SectionPlane> = sections
        .iter()
        .map(|section| section.plane.clone())
        .collect();

    assert_eq!(
        planes,
        [
            SectionPlane::Yz,
            SectionPlane::Yz,
            SectionPlane::Datum(FeatureId::from_raw(40))
        ]
    );
    assert_eq!(sections[2].place, SectionPlace::offset(1.5));
    assert!(loaded.document.next_feature_id() > 40);
    assert!(issues_mention(&loaded, "The plane of section A\u{2013}A"));
    assert!(issues_mention(&loaded, "The plane of section B\u{2013}B"));
    assert!(!issues_mention(&loaded, "The plane of section C\u{2013}C"));
}

pub(super) fn with_face_sections() -> (Document, Transaction) {
    let (document, base, _) = solid_model();
    let mut drawings = drawings_of(base);

    if let Some(workshop) = drawings.drawings.first_mut() {
        workshop.sections = vec![
            SectionView {
                letter: 'A',
                parent: StandardView::Front,
                plane: SectionPlane::Face(slope_face(base)),
                place: SectionPlace::offset(-1.5),
                reversed: true,
                extent: SectionExtent::Full,
            },
            SectionView {
                letter: 'B',
                parent: StandardView::Left,
                plane: SectionPlane::Face(slope_face(base)),
                place: SectionPlace::Centre,
                reversed: false,
                extent: SectionExtent::Half(HalfSection::default()),
            },
            SectionView {
                letter: 'C',
                parent: StandardView::Front,
                plane: SectionPlane::Xy,
                place: SectionPlace::Centre,
                reversed: false,
                extent: SectionExtent::Full,
            },
        ];
    }

    let change = Transaction::single(
        "Face sections",
        Edit::SetDrawings {
            drawings: Box::new(drawings),
        },
    );
    (document, change)
}

#[test]
fn a_section_through_a_face_survives_saving_and_the_journal() {
    let (mut document, change) = with_face_sections();

    let undo = document.apply(change.clone()).unwrap();

    let text = encode(&document).unwrap();
    let loaded = decode_text(&text);
    let journaled: format::TransactionRecord =
        through_binary(&serde_json::to_string(&format::transaction_record(&change)).unwrap());
    let undone: format::TransactionRecord =
        through_binary(&serde_json::to_string(&format::transaction_record(&undo)).unwrap());
    let faces = loaded.document.drawings().section_face_bodies().count();

    assert_eq!(text.matches("\"plane\":\"face\"").count(), 2, "{text}");
    assert_eq!(text.matches("\"face\":{").count(), 2, "{text}");
    assert_eq!(loaded.issues, Vec::<String>::new());
    assert_eq!(loaded.document, document);
    assert_eq!(faces, 2);
    assert_eq!(format::restore_transaction(journaled), Some(change));
    assert_eq!(format::restore_transaction(undone), Some(undo));
}

#[test]
fn sections_saved_before_face_planes_read_as_they_were() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus/model-1");

    for name in [
        "section-views.caditor",
        "section-datums.caditor",
        "half-sections.caditor",
    ] {
        let loaded = decode(&fs::read(folder.join(name)).unwrap()).unwrap();

        assert_eq!(loaded.issues, Vec::<String>::new(), "{name}");
        assert!(
            loaded
                .document
                .drawings()
                .drawings
                .iter()
                .flat_map(|drawing| &drawing.sections)
                .all(|section| section.plane.face().is_none()),
            "{name}"
        );
    }
}

#[test]
fn a_face_section_that_cannot_be_read_falls_back_to_a_principal_plane() {
    let (document, base, _) = solid_model();
    let face = serde_json::to_string(&format::attachment_record(&slope_face(base))).unwrap();
    let drawings = format!(
        r#"{{"drawings":{{"drawings":[{{"id":1,"name":"Shop","views":["front"],"sections":[{{"letter":"A","parent":"front","plane":"face"}},{{"letter":"B","parent":"top","plane":"face","face":{{"body":"x"}}}},{{"letter":"C","parent":"front","plane":"face","face":{face},"place":{{"offset":1.5}}}}]}}],"next_id":2}}}}"#
    );
    let text = format!("{}\n{drawings}", encode(&document).unwrap());

    let loaded = decode_text(&text);
    let sections = &loaded.document.drawings().drawings[0].sections;
    let planes: Vec<SectionPlane> = sections
        .iter()
        .map(|section| section.plane.clone())
        .collect();

    assert_eq!(
        planes,
        [
            SectionPlane::Yz,
            SectionPlane::Yz,
            SectionPlane::Face(slope_face(base))
        ]
    );
    assert_eq!(sections[2].place, SectionPlace::offset(1.5));
    assert!(issues_mention(&loaded, "The plane of section A\u{2013}A"));
    assert!(issues_mention(&loaded, "The plane of section B\u{2013}B"));
    assert!(!issues_mention(&loaded, "The plane of section C\u{2013}C"));
}

pub(super) fn parameter_offset_document() -> (Document, Transaction) {
    let (document, base, _) = solid_model();
    let offset = document.parse("depth + 2 mm").unwrap();
    let mut drawings = drawings_of(base);

    if let Some(workshop) = drawings.drawings.first_mut() {
        workshop.sections = vec![SectionView {
            letter: 'D',
            parent: StandardView::Top,
            plane: SectionPlane::Xz,
            place: SectionPlace::Offset(offset),
            reversed: false,
            extent: SectionExtent::Full,
        }];
    }

    let change = Transaction::single(
        "Section views",
        Edit::SetDrawings {
            drawings: Box::new(drawings),
        },
    );
    (document, change)
}

#[test]
fn a_section_offset_naming_a_parameter_survives_saving_and_the_journal() {
    let (mut document, change) = parameter_offset_document();

    let undo = document.apply(change.clone()).unwrap();

    let text = encode(&document).unwrap();
    let loaded = decode_text(&text);
    let journaled: format::TransactionRecord =
        through_binary(&serde_json::to_string(&format::transaction_record(&change)).unwrap());
    let undone: format::TransactionRecord =
        through_binary(&serde_json::to_string(&format::transaction_record(&undo)).unwrap());

    assert!(text.contains("\"expression\":\"$0 + 2 mm\""), "{text}");
    assert_eq!(loaded.issues, Vec::<String>::new());
    assert_eq!(loaded.document, document);
    assert_eq!(format::restore_transaction(journaled), Some(change));
    assert_eq!(format::restore_transaction(undone), Some(undo));
}

#[test]
fn a_section_offset_naming_a_missing_parameter_is_repaired_and_reported() {
    let (document, _, _) = solid_model();
    let drawings = r#"{"drawings":{"drawings":[{"id":1,"name":"Shop","views":["front"],"sections":[{"letter":"A","parent":"front","plane":"xz","place":{"expression":"$7 + 2 mm"}},{"letter":"B","parent":"front","plane":"xz","place":{"expression":"(("}},{"letter":"C","parent":"front","plane":"xz","place":{"expression":"$0 * 2"}}]}],"next_id":2}}"#;
    let text = format!("{}\n{drawings}", encode(&document).unwrap());

    let loaded = decode_text(&text);
    let sections = &loaded.document.drawings().drawings[0].sections;

    assert_eq!(sections[0].place, SectionPlace::Centre);
    assert_eq!(sections[1].place, SectionPlace::Centre);
    assert!(matches!(sections[2].place, SectionPlace::Offset(_)));
    assert!(issues_mention(&loaded, "Where section A\u{2013}A cuts"));
    assert!(issues_mention(&loaded, "Where section B\u{2013}B cuts"));
}

#[test]
fn detail_views_survive_saving_and_the_journal() {
    let (mut document, change) = with_detail_views();

    let undo = document.apply(change.clone()).unwrap();

    let text = encode(&document).unwrap();
    let loaded = decode_text(&text);
    let journaled: format::TransactionRecord =
        through_binary(&serde_json::to_string(&format::transaction_record(&change)).unwrap());
    let undone: format::TransactionRecord =
        through_binary(&serde_json::to_string(&format::transaction_record(&undo)).unwrap());

    assert!(text.contains("\"details\""), "{text}");
    assert_eq!(loaded.issues, Vec::<String>::new());
    assert_eq!(loaded.document, document);
    assert_eq!(format::restore_transaction(journaled), Some(change));
    assert_eq!(format::restore_transaction(undone), Some(undo));
}

#[test]
fn drawings_saved_before_detail_views_load_with_none() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus/model-1");

    for name in ["drawings.caditor", "section-views.caditor"] {
        let bytes = fs::read(folder.join(name)).unwrap();
        let loaded = decode(&bytes).unwrap();

        assert_eq!(loaded.issues, Vec::<String>::new(), "{name}");
        assert!(
            loaded
                .document
                .drawings()
                .drawings
                .iter()
                .all(|drawing| drawing.details.is_empty()),
            "{name}"
        );
    }
}

#[test]
fn detail_views_that_cannot_be_read_are_repaired_and_reported() {
    let (document, _, _) = solid_model();
    let drawings = r#"{"drawings":{"drawings":[{"id":1,"name":"Shop","views":["front"],"sections":[{"letter":"A","parent":"front","plane":"yz"}],"details":[{"letter":"A","parent":{"standard":"front"},"centre":[1.0,2.0],"radius":3.0,"scale":"warped"},{"letter":"B","parent":{"section":"A"},"centre":[0.0,0.0],"radius":1.0,"scale":{"ratio":{"sheet":0,"model":1}}},{"letter":"C","parent":{"section":"Z"},"centre":[0.0,0.0],"radius":1.0},{"letter":"D","parent":{"standard":"underneath"},"centre":[0.0,0.0],"radius":1.0},{"letter":"E","parent":{"standard":"top"},"centre":[0.0,0.0],"radius":0.0},{"letter":"F","parent":"upwards","centre":[0.0,0.0],"radius":1.0},{"letter":"G","parent":{"standard":"top"},"centre":[1e300,0.0],"radius":1.0},{"letter":"","parent":{"standard":"right"},"centre":[0.0,0.0],"radius":2.0},7]}],"next_id":2}}"#;
    let text = format!("{}\n{drawings}", encode(&document).unwrap());

    let loaded = decode_text(&text);
    let details = &loaded.document.drawings().drawings[0].details;
    let letters: Vec<char> = details.iter().map(|detail| detail.letter).collect();

    assert_eq!(letters, ['B', 'C', 'D']);
    assert_eq!(
        details[0].parent,
        DetailParent::Standard(StandardView::Front)
    );
    assert_eq!(details[0].centre, Point2::new(1.0, 2.0));
    assert_eq!(details[0].scale, DetailScale::Enlarged);
    assert_eq!(details[1].parent, DetailParent::Section('A'));
    assert_eq!(details[1].scale, DetailScale::Enlarged);
    assert_eq!(
        details[2].parent,
        DetailParent::Standard(StandardView::Right)
    );
    assert_eq!(details[2].radius, 2.0);
    assert!(issues_mention(&loaded, "so it is B"));
    assert!(issues_mention(
        &loaded,
        "The scale of detail view B was not understood"
    ));
    assert!(issues_mention(
        &loaded,
        "The scale 0:1 of detail view C cannot be used"
    ));
    assert!(issues_mention(&loaded, "so it is D"));
    assert!(issues_mention(&loaded, "The view detail"));
    assert!(issues_mention(&loaded, "The circle of detail view"));
    assert!(issues_mention(
        &loaded,
        "A detail view of the drawing “Shop” could not be read"
    ));
}

#[test]
fn view_positions_survive_saving_and_the_journal() {
    let (mut document, change) = with_placed_views();

    let undo = document.apply(change.clone()).unwrap();

    let text = encode(&document).unwrap();
    let loaded = decode_text(&text);
    let journaled: format::TransactionRecord =
        through_binary(&serde_json::to_string(&format::transaction_record(&change)).unwrap());
    let undone: format::TransactionRecord =
        through_binary(&serde_json::to_string(&format::transaction_record(&undo)).unwrap());

    assert!(text.contains("\"positions\""), "{text}");
    assert!(
        text.contains(r#"{"at":[40.0,-75.25],"view":{"section":"C"}}"#),
        "{text}"
    );
    assert_eq!(loaded.issues, Vec::<String>::new());
    assert_eq!(loaded.document, document);
    assert_eq!(loaded.document.drawings().drawings[0].positions.len(), 4);
    assert_eq!(format::restore_transaction(journaled), Some(change));
    assert_eq!(format::restore_transaction(undone), Some(undo));
}

#[test]
fn drawings_saved_before_views_were_placed_by_hand_load_laid_out_automatically() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus/model-1");

    for name in [
        "drawings.caditor",
        "section-views.caditor",
        "detail-views.caditor",
        "section-parameter-offsets.caditor",
    ] {
        let bytes = fs::read(folder.join(name)).unwrap();
        let loaded = decode(&bytes).unwrap();
        let drawings = &loaded.document.drawings().drawings;

        assert_eq!(loaded.issues, Vec::<String>::new(), "{name}");
        assert!(!drawings.is_empty(), "{name}");
        assert!(
            drawings.iter().all(|drawing| drawing.positions.is_empty()),
            "{name}"
        );
    }

    let journal = fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus/journal-1/detail-views.journal"),
    )
    .unwrap();
    let contents = journal::decode_journal(&journal).unwrap();
    let replayed = journal::replay(contents.base, contents.entries);

    assert_eq!(contents.issues, Vec::<String>::new());
    assert!(
        replayed
            .editor
            .document()
            .drawings()
            .drawings
            .iter()
            .all(|drawing| drawing.positions.is_empty())
    );
}

#[test]
fn view_positions_that_cannot_be_used_are_left_out_and_reported() {
    let (document, _, _) = solid_model();
    let drawings = r#"{"drawings":{"drawings":[{"id":1,"name":"Shop","views":["front","top"],"sections":[{"letter":"A","parent":"front","plane":"yz"}],"positions":[{"view":{"standard":"front"},"at":[10.0,-5.0]},{"view":{"section":"A"},"at":[30.0,40.0]},{"view":{"standard":"front"},"at":[1.0,1.0]},{"view":{"standard":"right"},"at":[0.0,0.0]},{"view":{"detail":"B"},"at":[0.0,0.0]},{"view":{"standard":"top"},"at":[1e300,0.0]},{"view":{"sideways":"A"},"at":[0.0,0.0]},{"view":{"section":"AA"},"at":[0.0,0.0]},7]},{"id":2,"name":"Bench","views":["front"],"positions":[{"view":{"standard":"left"},"at":[0.0,0.0]}]}],"next_id":3}}"#;
    let text = format!("{}\n{drawings}", encode(&document).unwrap());

    let loaded = decode_text(&text);
    let shop = &loaded.document.drawings().drawings[0];

    assert_eq!(
        shop.positions
            .iter()
            .map(|(view, at)| (*view, *at))
            .collect::<Vec<_>>(),
        [
            (
                DrawnView::Standard(StandardView::Front),
                Point2::new(10.0, -5.0)
            ),
            (DrawnView::Section('A'), Point2::new(30.0, 40.0)),
        ]
    );
    assert!(loaded.document.drawings().drawings[1].positions.is_empty());
    assert!(issues_mention(
        &loaded,
        "Where 7 views of the drawing “Shop” were placed could not be used"
    ));
    assert!(issues_mention(
        &loaded,
        "Where a view of the drawing “Bench” was placed could not be used"
    ));
}

#[test]
fn cropped_views_survive_saving_and_the_journal() {
    let (mut document, change) = with_cropped_views();

    let undo = document.apply(change.clone()).unwrap();

    let text = encode(&document).unwrap();
    let loaded = decode_text(&text);
    let journaled: format::TransactionRecord =
        through_binary(&serde_json::to_string(&format::transaction_record(&change)).unwrap());
    let undone: format::TransactionRecord =
        through_binary(&serde_json::to_string(&format::transaction_record(&undo)).unwrap());

    assert!(
        text.contains(r#"{"max":[4.5,3.0],"min":[0.0,0.0],"view":{"section":"C"}}"#),
        "{text}"
    );
    assert_eq!(loaded.issues, Vec::<String>::new());
    assert_eq!(loaded.document, document);
    assert_eq!(
        loaded.document.drawings().drawings[0].crop(DrawnView::Standard(StandardView::Front)),
        Some(ViewCrop::spanning(
            Point2::new(-2.5, -1.0),
            Point2::new(12.0, 6.25)
        ))
    );
    assert!(loaded.document.drawings().drawings[1].crops.is_empty());
    assert_eq!(format::restore_transaction(journaled), Some(change));
    assert_eq!(format::restore_transaction(undone), Some(undo));
}

#[test]
fn drawings_saved_before_views_were_cropped_load_with_every_view_whole() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus");
    let uncropped = |drawings: &Drawings| {
        drawings
            .drawings
            .iter()
            .all(|drawing| drawing.crops.is_empty())
    };

    for name in [
        "placed-views",
        "detail-views",
        "dimensions-and-notes",
        "centre-marks-callouts-and-tolerances",
    ] {
        let bytes = fs::read(corpus.join(format!("model-1/{name}.caditor"))).unwrap();
        let loaded = decode(&bytes).unwrap();
        let journal = fs::read(corpus.join(format!("journal-1/{name}.journal"))).unwrap();
        let contents = journal::decode_journal(&journal).unwrap();
        let replayed = journal::replay(contents.base, contents.entries);

        assert_eq!(loaded.issues, Vec::<String>::new(), "{name}");
        assert!(!loaded.document.drawings().is_empty(), "{name}");
        assert!(uncropped(loaded.document.drawings()), "{name}");
        assert_eq!(contents.issues, Vec::<String>::new(), "{name}");
        assert!(uncropped(replayed.editor.document().drawings()), "{name}");
    }

    let placed = decode(&fs::read(corpus.join("model-1/placed-views.caditor")).unwrap()).unwrap();

    assert_eq!(placed.document.drawings().drawings[0].positions.len(), 4);
}

#[test]
fn crops_that_cannot_be_used_are_left_out_and_reported() {
    let (document, _, _) = solid_model();
    let drawings = r#"{"drawings":{"drawings":[{"id":1,"name":"Shop","views":["front","top"],"sections":[{"letter":"A","parent":"front","plane":"yz"}],"details":[{"letter":"B","parent":{"standard":"front"},"centre":[0.0,0.0],"radius":2.0}],"crops":[{"view":{"standard":"front"},"min":[1.0,-2.0],"max":[8.0,3.5]},{"view":{"section":"A"},"min":[0.0,0.0],"max":[1.0,1.0]},{"view":{"standard":"front"},"min":[0.0,0.0],"max":[1.0,1.0]},{"view":{"standard":"right"},"min":[0.0,0.0],"max":[1.0,1.0]},{"view":{"detail":"B"},"min":[0.0,0.0],"max":[1.0,1.0]},{"view":{"standard":"top"},"min":[5.0,0.0],"max":[1.0,1.0]},{"view":{"standard":"top"},"min":[0.0,0.0],"max":[1e300,1.0]},{"view":{"sideways":"A"},"min":[0.0,0.0],"max":[1.0,1.0]},7]},{"id":2,"name":"Bench","views":["front"],"crops":[{"view":{"standard":"front"},"min":[0.0,0.0],"max":[0.0,1.0]}]}],"next_id":3}}"#;
    let text = format!("{}\n{drawings}", encode(&document).unwrap());

    let loaded = decode_text(&text);
    let shop = &loaded.document.drawings().drawings[0];

    assert_eq!(
        shop.crops
            .iter()
            .map(|(view, crop)| (*view, *crop))
            .collect::<Vec<_>>(),
        [
            (
                DrawnView::Standard(StandardView::Front),
                ViewCrop::spanning(Point2::new(1.0, -2.0), Point2::new(8.0, 3.5))
            ),
            (
                DrawnView::Section('A'),
                ViewCrop::spanning(Point2::ZERO, Point2::new(1.0, 1.0))
            ),
        ]
    );
    assert!(loaded.document.drawings().drawings[1].crops.is_empty());
    assert!(issues_mention(
        &loaded,
        "How 7 views of the drawing “Shop” were cropped could not be used"
    ));
    assert!(issues_mention(
        &loaded,
        "How a view of the drawing “Bench” was cropped could not be used"
    ));
}

#[test]
fn dimensions_and_notes_survive_saving_and_the_journal() {
    let (mut document, change) = with_annotations();

    let undo = document.apply(change.clone()).unwrap();

    let text = encode(&document).unwrap();
    let loaded = decode_text(&text);
    let journaled: format::TransactionRecord =
        through_binary(&serde_json::to_string(&format::transaction_record(&change)).unwrap());
    let undone: format::TransactionRecord =
        through_binary(&serde_json::to_string(&format::transaction_record(&undo)).unwrap());
    let workshop = &loaded.document.drawings().drawings[0];

    assert!(text.contains("\"dimensions\""), "{text}");
    assert!(
        text.contains(r#""measure":{"diameter":"000000000000000000000000000000c1"}"#),
        "{text}"
    );
    assert!(
        text.contains(
            r#""leader":{"edge":"000000000000000000000000000000e1","view":{"standard":"front"}}"#
        ),
        "{text}"
    );
    assert_eq!(loaded.issues, Vec::<String>::new());
    assert_eq!(loaded.document, document);
    assert_eq!(workshop.dimensions.len(), 5);
    assert_eq!(workshop.notes.len(), 2);
    assert_eq!(workshop.next_annotation, 9);
    assert!(loaded.document.drawings().drawings[1].dimensions.is_empty());
    assert_eq!(format::restore_transaction(journaled), Some(change));
    assert_eq!(format::restore_transaction(undone), Some(undo));
}

#[test]
fn a_note_of_several_lines_keeps_its_newlines_through_saving_and_the_journal() {
    let (mut document, base, _) = solid_model();
    let mut drawings = annotated_drawings_of(base);

    if let Some(note) = drawings
        .drawings
        .first_mut()
        .and_then(|drawing| drawing.notes.first_mut())
    {
        note.text = "Break all\nsharp edges\n\nPaint grey".to_owned();
    }

    let change = Transaction::single(
        "Several lines",
        Edit::SetDrawings {
            drawings: Box::new(drawings),
        },
    );

    document.apply(change.clone()).unwrap();

    let loaded = decode_text(&encode(&document).unwrap());
    let journaled: format::TransactionRecord =
        through_binary(&serde_json::to_string(&format::transaction_record(&change)).unwrap());

    assert_eq!(loaded.issues, Vec::<String>::new());
    assert_eq!(loaded.document, document);
    assert_eq!(
        loaded.document.drawings().drawings[0].notes[0].text,
        "Break all\nsharp edges\n\nPaint grey"
    );
    assert_eq!(format::restore_transaction(journaled), Some(change));
}

#[test]
fn drawings_saved_before_dimensions_load_with_none() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus/model-1");

    for name in [
        "drawings.caditor",
        "section-views.caditor",
        "detail-views.caditor",
        "placed-views.caditor",
        "section-parameter-offsets.caditor",
    ] {
        let bytes = fs::read(folder.join(name)).unwrap();
        let loaded = decode(&bytes).unwrap();
        let drawings = &loaded.document.drawings().drawings;

        assert_eq!(loaded.issues, Vec::<String>::new(), "{name}");
        assert!(!drawings.is_empty(), "{name}");
        assert!(
            drawings
                .iter()
                .all(|drawing| drawing.dimensions.is_empty() && drawing.notes.is_empty()),
            "{name}"
        );
    }

    let journal = fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus/journal-1/placed-views.journal"),
    )
    .unwrap();
    let contents = journal::decode_journal(&journal).unwrap();
    let replayed = journal::replay(contents.base, contents.entries);

    assert_eq!(contents.issues, Vec::<String>::new());
    assert!(
        replayed
            .editor
            .document()
            .drawings()
            .drawings
            .iter()
            .all(|drawing| drawing.dimensions.is_empty() && drawing.next_annotation == 0)
    );
}

#[test]
fn dimensions_and_notes_that_cannot_be_read_are_left_out_and_reported() {
    let (document, _, _) = solid_model();
    let drawings = r#"{"drawings":{"drawings":[{"id":1,"name":"Shop","views":["front"],"dimensions":[{"id":4,"view":{"standard":"front"},"measure":{"radius":"ab"},"place":[1.0,2.0],"decimals":9},{"id":4,"view":{"standard":"front"},"measure":{"radius":"cd"},"place":[0.0,0.0]},{"id":5,"view":{"sideways":"A"},"measure":{"radius":"cd"},"place":[0.0,0.0]},{"id":6,"view":{"standard":"top"},"measure":{"bend":"cd"},"place":[0.0,0.0]},{"id":7,"view":{"standard":"top"},"measure":{"radius":"not hex"},"place":[0.0,0.0]},{"id":8,"view":{"standard":"top"},"measure":{"angle":{"first":"1","second":"2"}},"place":[1e300,0.0]},{"id":9,"view":{"standard":"right"},"measure":{"linear":{"from":{"edge":"1","spot":"start"},"to":{"edge":"2","spot":"end"},"direction":"askew"}},"place":[3.0,4.0]},12],"notes":[{"id":10,"text":"  Keep\n dry ","at":[0.0,0.0],"leader":{"view":{"standard":"front"},"edge":"zz"}},{"id":11,"text":"   ","at":[0.0,0.0]},{"id":12,"text":"Far","at":[5000.0,0.0]}]}],"next_id":2}}"#;
    let text = format!("{}\n{drawings}", encode(&document).unwrap());

    let loaded = decode_text(&text);
    let shop = &loaded.document.drawings().drawings[0];

    assert_eq!(
        shop.dimensions
            .iter()
            .map(|dimension| dimension.id.raw())
            .collect::<Vec<_>>(),
        [4, 9]
    );
    assert_eq!(shop.dimensions[0].decimals, 4);
    assert_eq!(
        shop.dimensions[1].measure,
        DimensionMeasure::Linear {
            from: EdgePoint {
                edge: EdgeName::from_digest(1),
                spot: EdgeSpot::Start,
            },
            to: EdgePoint {
                edge: EdgeName::from_digest(2),
                spot: EdgeSpot::End,
            },
            direction: DimensionDirection::Aligned,
        }
    );
    assert_eq!(shop.notes.len(), 1);
    assert_eq!(shop.notes[0].text, "Keep\ndry");
    assert_eq!(shop.notes[0].leader, None);
    assert_eq!(shop.next_annotation, 11);
    assert!(issues_mention(
        &loaded,
        "6 dimensions of the drawing “Shop” could not be read"
    ));
    assert!(issues_mention(
        &loaded,
        "2 notes of the drawing “Shop” could not be read"
    ));
    assert!(issues_mention(&loaded, "asked for more than 4 decimals"));
    assert!(issues_mention(&loaded, "stands without it"));
}

#[test]
fn centre_marks_callouts_and_tolerances_survive_saving_and_the_journal() {
    let (mut document, change) = with_marks();

    let undo = document.apply(change.clone()).unwrap();

    let text = encode(&document).unwrap();
    let loaded = decode_text(&text);
    let journaled: format::TransactionRecord =
        through_binary(&serde_json::to_string(&format::transaction_record(&change)).unwrap());
    let undone: format::TransactionRecord =
        through_binary(&serde_json::to_string(&format::transaction_record(&undo)).unwrap());
    let workshop = &loaded.document.drawings().drawings[0];

    assert!(
        text.contains(r#""tolerance":{"fit":{"deviations":true,"fit":"H7"}}"#),
        "{text}"
    );
    assert!(
        text.contains(r#""target":{"cylinder":"000000000000000000000000000000f2"}"#),
        "{text}"
    );
    assert!(text.contains(r#""callouts":[{"at":[-60.0,30.5]"#), "{text}");
    assert_eq!(loaded.issues, Vec::<String>::new());
    assert_eq!(loaded.document, document);
    assert_eq!(
        workshop
            .dimensions
            .iter()
            .filter(|dimension| dimension.tolerance.is_some())
            .count(),
        4
    );
    assert_eq!(workshop.centres.len(), 2);
    assert_eq!(workshop.callouts.len(), 1);
    assert_eq!(workshop.next_annotation, 12);
    assert_eq!(format::restore_transaction(journaled), Some(change));
    assert_eq!(format::restore_transaction(undone), Some(undo));
}

#[test]
fn drawings_saved_before_centre_marks_callouts_and_tolerances_load_without_them() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus");
    let bytes = fs::read(corpus.join("model-1/dimensions-and-notes.caditor")).unwrap();
    let loaded = decode(&bytes).unwrap();
    let journal = fs::read(corpus.join("journal-1/dimensions-and-notes.journal")).unwrap();
    let contents = journal::decode_journal(&journal).unwrap();
    let replayed = journal::replay(contents.base, contents.entries);

    let unmarked = |drawings: &Drawings| {
        drawings.drawings.iter().all(|drawing| {
            drawing.centres.is_empty()
                && drawing.callouts.is_empty()
                && drawing
                    .dimensions
                    .iter()
                    .all(|dimension| dimension.tolerance.is_none())
        })
    };

    assert_eq!(loaded.issues, Vec::<String>::new());
    assert_eq!(loaded.document.drawings().drawings[0].dimensions.len(), 5);
    assert!(unmarked(loaded.document.drawings()));
    assert_eq!(contents.issues, Vec::<String>::new());
    assert_eq!(
        replayed.editor.document().drawings().drawings[0]
            .dimensions
            .len(),
        5
    );
    assert!(unmarked(replayed.editor.document().drawings()));
}

#[test]
fn centre_marks_callouts_and_tolerances_that_cannot_be_read_are_left_out_and_reported() {
    let (document, base, _) = solid_model();
    let body = base.raw();
    let drawings = format!(
        r#"{{"drawings":{{"drawings":[{{"id":1,"name":"Shop","views":["front"],"dimensions":[{{"id":1,"view":{{"standard":"front"}},"measure":{{"radius":"ab"}},"place":[1.0,2.0],"tolerance":{{"fit":{{"fit":"Q9"}}}}}},{{"id":2,"view":{{"standard":"front"}},"measure":{{"angle":{{"first":"1","second":"2"}}}},"place":[1.0,2.0],"tolerance":{{"fit":{{"fit":"H7"}}}}}},{{"id":3,"view":{{"standard":"front"}},"measure":{{"radius":"ab"}},"place":[1.0,2.0],"tolerance":{{"deviations":{{"upper":-1.0,"lower":1.0}}}}}},{{"id":4,"view":{{"standard":"front"}},"measure":{{"radius":"ab"}},"place":[1.0,2.0],"tolerance":{{"symmetric":0.05}}}}],"centres":[{{"id":5,"view":{{"standard":"front"}},"target":{{"circle":"f1"}}}},{{"id":5,"view":{{"standard":"front"}},"target":{{"circle":"f2"}}}},{{"id":6,"view":{{"standard":"front"}},"target":{{"ring":"f2"}}}},7],"callouts":[{{"id":8,"view":{{"standard":"front"}},"feature":{body},"edge":"f3","at":[1.0,1.0]}},{{"id":9,"view":{{"standard":"front"}},"feature":{body},"edge":"f3","at":[9000.0,1.0]}},{{"id":10,"view":{{"standard":"front"}},"feature":18446744073709551615,"edge":"f3","at":[1.0,1.0]}}]}}],"next_id":2}}}}"#
    );
    let text = format!(
        "{}
{drawings}",
        encode(&document).unwrap()
    );

    let loaded = decode_text(&text);
    let shop = &loaded.document.drawings().drawings[0];
    let tolerances: Vec<Option<DimensionTolerance>> = shop
        .dimensions
        .iter()
        .map(|dimension| dimension.tolerance)
        .collect();

    assert_eq!(
        tolerances,
        [None, None, None, Some(DimensionTolerance::Symmetric(0.05))]
    );
    assert_eq!(shop.centres.len(), 1);
    assert_eq!(shop.callouts.len(), 1);
    assert_eq!(shop.callouts[0].feature, base);
    assert_eq!(shop.next_annotation, 9);
    assert!(issues_mention(
        &loaded,
        "The tolerance of a dimension of the drawing “Shop” could not be read"
    ));
    assert!(issues_mention(
        &loaded,
        "3 centre marks and centrelines of the drawing “Shop” could not be read"
    ));
    assert!(issues_mention(
        &loaded,
        "2 callouts of the drawing “Shop” could not be read"
    ));
}

#[test]
fn a_diameter_across_a_cylinders_outline_survives_saving_and_the_journal() {
    let (mut document, change) = with_cylinder_diameters();

    let undo = document.apply(change.clone()).unwrap();

    let text = encode(&document).unwrap();
    let loaded = decode_text(&text);
    let journaled: format::TransactionRecord =
        through_binary(&serde_json::to_string(&format::transaction_record(&change)).unwrap());
    let undone: format::TransactionRecord =
        through_binary(&serde_json::to_string(&format::transaction_record(&undo)).unwrap());
    let workshop = &loaded.document.drawings().drawings[0];

    assert!(
        text.contains(r#""measure":{"cylinder_diameter":"000000000000000000000000000000f4"}"#),
        "{text}"
    );
    assert_eq!(loaded.issues, Vec::<String>::new());
    assert_eq!(loaded.document, document);
    assert_eq!(
        workshop
            .dimension(AnnotationId::from_raw(12))
            .map(|dimension| dimension.measure),
        Some(DimensionMeasure::CylinderDiameter(FaceName::from_digest(
            0xf4
        )))
    );
    assert_eq!(format::restore_transaction(journaled), Some(change));
    assert_eq!(format::restore_transaction(undone), Some(undo));
}

#[test]
fn drawings_saved_before_cylinder_diameters_keep_their_dimensions_as_they_were() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus");
    let bytes =
        fs::read(corpus.join("model-1/centre-marks-callouts-and-tolerances.caditor")).unwrap();
    let loaded = decode(&bytes).unwrap();
    let (_, base, _) = solid_model();

    assert_eq!(loaded.issues, Vec::<String>::new());
    assert_eq!(
        loaded.document.drawings().drawings[0].dimensions,
        marked_drawings_of(base).drawings[0].dimensions
    );
}

#[test]
fn a_cylinder_diameter_whose_face_cannot_be_read_is_left_out_and_reported() {
    let (document, _, _) = solid_model();
    let drawings = r#"{"drawings":{"drawings":[{"id":1,"name":"Shop","views":["front"],"dimensions":[{"id":1,"view":{"standard":"front"},"measure":{"cylinder_diameter":"f4"},"place":[1.0,2.0]},{"id":2,"view":{"standard":"front"},"measure":{"cylinder_diameter":"not hex"},"place":[1.0,2.0]},{"id":3,"view":{"standard":"front"},"measure":{"cylinder_diameter":{"face":"f4"}},"place":[1.0,2.0]}]}],"next_id":2}}"#;
    let text = format!("{}\n{drawings}", encode(&document).unwrap());

    let loaded = decode_text(&text);
    let shop = &loaded.document.drawings().drawings[0];

    assert_eq!(
        shop.dimensions
            .iter()
            .map(|dimension| dimension.measure)
            .collect::<Vec<_>>(),
        [DimensionMeasure::CylinderDiameter(FaceName::from_digest(
            0xf4
        ))]
    );
    assert!(issues_mention(
        &loaded,
        "2 dimensions of the drawing “Shop” could not be read"
    ));
}

#[test]
fn revisions_survive_saving_and_the_journal() {
    let (mut document, change) = with_revisions();

    let undo = document.apply(change.clone()).unwrap();

    let text = encode(&document).unwrap();
    let loaded = decode_text(&text);
    let journaled: format::TransactionRecord =
        through_binary(&serde_json::to_string(&format::transaction_record(&change)).unwrap());
    let undone: format::TransactionRecord =
        through_binary(&serde_json::to_string(&format::transaction_record(&undo)).unwrap());
    let workshop = &loaded.document.drawings().drawings[0];

    assert!(
        text.contains(r#""revisions":[{"approved":"Workshop lead","date":"2026-11-02","description":"First issue","mark":"A"},{"date":"2026-12-14","description":"Bore widened to ⌀8","mark":"B"}]"#),
        "{text}"
    );
    assert_eq!(loaded.issues, Vec::<String>::new());
    assert_eq!(loaded.document, document);
    assert_eq!(workshop.revisions.len(), 2);
    assert_eq!(workshop.revisions[1].approved, "");
    assert!(loaded.document.drawings().drawings[1].revisions.is_empty());
    assert_eq!(format::restore_transaction(journaled), Some(change));
    assert_eq!(format::restore_transaction(undone), Some(undo));
}

#[test]
fn drawings_saved_before_revisions_load_with_none() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus");
    let bytes = fs::read(corpus.join("model-1/cylinder-diameters.caditor")).unwrap();
    let loaded = decode(&bytes).unwrap();
    let journal = fs::read(corpus.join("journal-1/cylinder-diameters.journal")).unwrap();
    let contents = journal::decode_journal(&journal).unwrap();
    let replayed = journal::replay(contents.base, contents.entries);

    let unrevised = |drawings: &Drawings| {
        !drawings.is_empty()
            && drawings
                .drawings
                .iter()
                .all(|drawing| drawing.revisions.is_empty())
    };

    assert_eq!(loaded.issues, Vec::<String>::new());
    assert!(unrevised(loaded.document.drawings()));
    assert_eq!(contents.issues, Vec::<String>::new());
    assert!(unrevised(replayed.editor.document().drawings()));
}

#[test]
fn revisions_that_cannot_be_read_are_left_out_or_cut_and_reported() {
    let (document, _, _) = solid_model();
    let long = "x".repeat(250);
    let drawings = format!(
        r#"{{"drawings":{{"drawings":[{{"id":1,"name":"Shop","views":["front"],"revisions":[{{"mark":" A ","description":"First\n  issue"}},{{"mark":"   "}},{{"description":"No mark"}},7,{{"mark":"B","description":"{long}","approved":"Lead"}}]}}],"next_id":2}}}}"#
    );
    let text = format!("{}\n{drawings}", encode(&document).unwrap());

    let loaded = decode_text(&text);
    let shop = &loaded.document.drawings().drawings[0];
    let marks: Vec<&str> = shop
        .revisions
        .iter()
        .map(|revision| revision.mark.as_str())
        .collect();

    assert_eq!(marks, ["A", "B"]);
    assert_eq!(shop.revisions[0].description, "First issue");
    assert_eq!(shop.revisions[1].description.chars().count(), 200);
    assert_eq!(shop.revisions[1].approved, "Lead");
    assert!(issues_mention(
        &loaded,
        "3 revisions of the drawing “Shop” could not be read"
    ));
    assert!(issues_mention(
        &loaded,
        "The description of revision B of the drawing “Shop” was longer than 200 characters"
    ));
}

fn slope_face(base: FeatureId) -> FaceAttachment {
    FaceAttachment {
        body: base,
        face: FaceReference::new(
            FaceName::from_digest(0x0a0b_0c0d_0e0f_1011_1213_1415_1617_1819),
            None,
            [
                FaceName::from_digest(0x2021_2223_2425_2627_2829_2a2b_2c2d_2e2f),
                FaceName::from_digest(0x3031_3233_3435_3637_3839_3a3b_3c3d_3e3f),
            ],
        ),
    }
}

pub(super) fn auxiliary_drawings_of(base: FeatureId) -> Drawings {
    let mut drawings = sectioned_drawings_of(base);

    if let Some(workshop) = drawings.drawings.first_mut() {
        workshop.auxiliaries = vec![
            AuxiliaryView {
                letter: 'B',
                parent: StandardView::Front,
                face: slope_face(base),
                partial: false,
            },
            AuxiliaryView {
                letter: 'D',
                parent: StandardView::Left,
                face: slope_face(base),
                partial: false,
            },
        ];
        workshop
            .positions
            .insert(DrawnView::Auxiliary('B'), Point2::new(70.0, 40.5));
        workshop.crops.insert(
            DrawnView::Auxiliary('D'),
            ViewCrop::spanning(Point2::new(-1.0, -2.0), Point2::new(3.5, 4.0)),
        );
    }
    drawings
}

pub(super) fn with_auxiliary_views() -> (Document, Transaction) {
    let (document, base, _) = solid_model();
    let change = Transaction::single(
        "Auxiliary views",
        Edit::SetDrawings {
            drawings: Box::new(auxiliary_drawings_of(base)),
        },
    );
    (document, change)
}

#[test]
fn auxiliary_views_survive_saving_and_the_journal() {
    let (mut document, change) = with_auxiliary_views();

    let undo = document.apply(change.clone()).unwrap();

    let text = encode(&document).unwrap();
    let loaded = decode_text(&text);
    let journaled: format::TransactionRecord =
        through_binary(&serde_json::to_string(&format::transaction_record(&change)).unwrap());
    let undone: format::TransactionRecord =
        through_binary(&serde_json::to_string(&format::transaction_record(&undo)).unwrap());
    let auxiliaries = &loaded.document.drawings().drawings[0].auxiliaries;

    assert!(text.contains("\"auxiliaries\":[{"), "{text}");
    assert!(text.contains("{\"auxiliary\":\"B\"}"), "{text}");
    assert_eq!(loaded.issues, Vec::<String>::new());
    assert_eq!(loaded.document, document);
    assert_eq!(auxiliaries.len(), 2);
    assert_eq!(auxiliaries[1].parent, StandardView::Left);
    assert_eq!(format::restore_transaction(journaled), Some(change));
    assert_eq!(format::restore_transaction(undone), Some(undo));
}

pub(super) fn with_partial_auxiliary_views() -> (Document, Transaction) {
    let (document, base, _) = solid_model();
    let mut drawings = auxiliary_drawings_of(base);

    if let Some(auxiliary) = drawings
        .drawings
        .first_mut()
        .and_then(|workshop| workshop.auxiliary_mut('B'))
    {
        auxiliary.partial = true;
    }

    let change = Transaction::single(
        "Partial auxiliary views",
        Edit::SetDrawings {
            drawings: Box::new(drawings),
        },
    );
    (document, change)
}

#[test]
fn partial_auxiliary_views_survive_saving_and_the_journal() {
    let (mut document, change) = with_partial_auxiliary_views();

    let undo = document.apply(change.clone()).unwrap();

    let text = encode(&document).unwrap();
    let loaded = decode_text(&text);
    let journaled: format::TransactionRecord =
        through_binary(&serde_json::to_string(&format::transaction_record(&change)).unwrap());
    let undone: format::TransactionRecord =
        through_binary(&serde_json::to_string(&format::transaction_record(&undo)).unwrap());
    let auxiliaries = &loaded.document.drawings().drawings[0].auxiliaries;

    assert_eq!(text.matches("\"partial\":true").count(), 1, "{text}");
    assert!(!text.contains("\"partial\":false"), "{text}");
    assert_eq!(loaded.issues, Vec::<String>::new());
    assert_eq!(loaded.document, document);
    assert!(auxiliaries[0].partial && !auxiliaries[1].partial);
    assert_eq!(format::restore_transaction(journaled), Some(change));
    assert_eq!(format::restore_transaction(undone), Some(undo));
}

#[test]
fn auxiliary_views_saved_before_partial_ones_load_whole() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus");
    let model = fs::read(folder.join("model-1/auxiliary-views.caditor")).unwrap();
    let journal = fs::read(folder.join("journal-1/auxiliary-views.journal")).unwrap();

    let saved = decode(&model).unwrap();
    let logged = journal::decode_journal(&journal).unwrap();
    let replayed = journal::replay(logged.base, logged.entries);

    let auxiliaries: Vec<&AuxiliaryView> = saved
        .document
        .drawings()
        .drawings
        .iter()
        .chain(replayed.editor.document().drawings().drawings.iter())
        .flat_map(|drawing| &drawing.auxiliaries)
        .collect();

    assert_eq!(saved.issues, Vec::<String>::new());
    assert_eq!(logged.issues, Vec::<String>::new());
    assert_eq!(auxiliaries.len(), 4);
    assert!(auxiliaries.iter().all(|auxiliary| !auxiliary.partial));
}

#[test]
fn drawings_saved_before_auxiliary_views_load_with_none() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus/model-1");
    let bytes = fs::read(folder.join("cropped-views.caditor")).unwrap();

    let corpus = decode(&bytes).unwrap();
    let workshop = &corpus.document.drawings().drawings[0];

    assert_eq!(corpus.issues, Vec::<String>::new());
    assert!(workshop.auxiliaries.is_empty());
    assert!(!workshop.sections.is_empty() && !workshop.details.is_empty());
    assert!(!workshop.crops.is_empty());
}

#[test]
fn an_auxiliary_view_that_cannot_be_read_is_left_out_and_reported() {
    let (document, base, _) = solid_model();
    let face = format!(
        r#"{{"body":{},"face":"0a0b0c0d0e0f10111213141516171819","origin":null,"neighbours":[]}}"#,
        base.raw()
    );
    let drawings = format!(
        r#"{{"drawings":{{"drawings":[{{"id":1,"name":"Shop","views":["front"],"sections":[{{"letter":"A","parent":"front","plane":"yz"}}],"auxiliaries":[{{"letter":"A","parent":"front","face":{face}}},{{"letter":"C","parent":"isometric","face":{face}}},{{"letter":"D","parent":"top","face":{{"body":1}}}},{{"letter":"E","parent":"top"}},{{"letter":"F","parent":"right","face":{face}}}],"positions":[{{"view":{{"auxiliary":"F"}},"at":[10.0,5.0]}},{{"view":{{"auxiliary":"A"}},"at":[1.0,2.0]}}]}}],"next_id":2}}}}"#
    );
    let text = format!("{}\n{drawings}", encode(&document).unwrap());

    let loaded = decode_text(&text);
    let drawing = &loaded.document.drawings().drawings[0];
    let letters: Vec<char> = drawing
        .auxiliaries
        .iter()
        .map(|auxiliary| auxiliary.letter)
        .collect();

    assert_eq!(letters, ['B', 'F']);
    assert_eq!(drawing.auxiliaries[0].parent, StandardView::Front);
    assert_eq!(
        drawing.position(DrawnView::Auxiliary('F')),
        Some(Point2::new(10.0, 5.0))
    );
    assert!(issues_mention(
        &loaded,
        "had no letter of its own, so it is B"
    ));
    assert!(issues_mention(&loaded, "auxiliary view C of the drawing"));
    assert!(issues_mention(&loaded, "auxiliary view D of the drawing"));
    assert!(issues_mention(
        &loaded,
        "An auxiliary view of the drawing “Shop” could not be read"
    ));
    assert!(issues_mention(&loaded, "Where a view of the drawing"));
}

pub(super) fn dimension_set_drawings_of(base: FeatureId) -> Drawings {
    let mut drawings = auxiliary_drawings_of(base);
    let point = |digest, spot| EdgePoint {
        edge: EdgeName::from_digest(digest),
        spot,
    };

    if let Some(workshop) = drawings.drawings.first_mut() {
        workshop.dimension_sets = vec![
            DimensionSet {
                id: AnnotationId::from_raw(0),
                view: DrawnView::Standard(StandardView::Front),
                kind: DimensionSetKind::Baseline,
                axis: SetAxis::Horizontal,
                origin: point(0xf1, EdgeSpot::Start),
                members: vec![point(0xf2, EdgeSpot::End), point(0xf3, EdgeSpot::Centre)],
                place: Point2::new(10.0, -6.5),
                decimals: 1,
            },
            DimensionSet {
                id: AnnotationId::from_raw(1),
                view: DrawnView::Auxiliary('B'),
                kind: DimensionSetKind::Ordinate,
                axis: SetAxis::Vertical,
                origin: point(0xf4, EdgeSpot::End),
                members: vec![point(0xf5, EdgeSpot::Start)],
                place: Point2::new(-12.0, 3.0),
                decimals: 2,
            },
        ];
        workshop.next_annotation = 3;
    }
    drawings
}

pub(super) fn with_dimension_sets() -> (Document, Transaction) {
    let (document, base, _) = solid_model();
    let change = Transaction::single(
        "Dimension sets",
        Edit::SetDrawings {
            drawings: Box::new(dimension_set_drawings_of(base)),
        },
    );
    (document, change)
}

#[test]
fn baseline_and_ordinate_sets_survive_saving_and_the_journal() {
    let (mut document, change) = with_dimension_sets();

    let undo = document.apply(change.clone()).unwrap();

    let text = encode(&document).unwrap();
    let loaded = decode_text(&text);
    let journaled: format::TransactionRecord =
        through_binary(&serde_json::to_string(&format::transaction_record(&change)).unwrap());
    let undone: format::TransactionRecord =
        through_binary(&serde_json::to_string(&format::transaction_record(&undo)).unwrap());
    let sets = &loaded.document.drawings().drawings[0].dimension_sets;

    assert!(
        text.contains(r#""dimension_sets":[{"axis":"horizontal","decimals":1,"id":0,"kind":"baseline","members":[{"edge":"#),
        "{text}"
    );
    assert!(text.contains(r#""kind":"ordinate""#), "{text}");
    assert_eq!(loaded.issues, Vec::<String>::new());
    assert_eq!(loaded.document, document);
    assert_eq!(sets.len(), 2);
    assert_eq!(sets[0].members.len(), 2);
    assert_eq!(sets[1].axis, SetAxis::Vertical);
    assert_eq!(sets[1].view, DrawnView::Auxiliary('B'));
    assert_eq!(format::restore_transaction(journaled), Some(change));
    assert_eq!(format::restore_transaction(undone), Some(undo));
}

#[test]
fn drawings_saved_before_dimension_sets_load_with_none() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus");
    let bytes = fs::read(corpus.join("model-1/auxiliary-views.caditor")).unwrap();
    let loaded = decode(&bytes).unwrap();
    let journal = fs::read(corpus.join("journal-1/dimensions-and-notes.journal")).unwrap();
    let contents = journal::decode_journal(&journal).unwrap();
    let replayed = journal::replay(contents.base, contents.entries);

    let without_sets = |drawings: &Drawings| {
        !drawings.is_empty()
            && drawings
                .drawings
                .iter()
                .all(|drawing| drawing.dimension_sets.is_empty())
    };

    assert_eq!(loaded.issues, Vec::<String>::new());
    assert!(without_sets(loaded.document.drawings()));
    assert!(
        !loaded.document.drawings().drawings[0]
            .auxiliaries
            .is_empty()
    );
    assert_eq!(contents.issues, Vec::<String>::new());
    assert!(without_sets(replayed.editor.document().drawings()));
    assert!(
        !replayed.editor.document().drawings().drawings[0]
            .dimensions
            .is_empty()
    );
}

#[test]
fn dimension_sets_that_cannot_be_read_are_repaired_or_left_out_and_reported() {
    let (document, _, _) = solid_model();
    let point = |digest: &str| format!(r#"{{"edge":"{digest}","spot":"start"}}"#);
    let (a, b, c) = (
        point("000000000000000000000000000000a1"),
        point("000000000000000000000000000000a2"),
        point("000000000000000000000000000000a3"),
    );
    let drawings = format!(
        r#"{{"drawings":{{"drawings":[{{"id":1,"name":"Shop","views":["front"],"dimensions":[{{"id":4,"view":{{"standard":"front"}},"measure":{{"radius":"000000000000000000000000000000b1"}},"place":[0.0,0.0]}}],"dimension_sets":[{{"id":0,"view":{{"standard":"front"}},"kind":"baseline","axis":"diagonal","origin":{a},"members":[{b},{a},{b},"junk",{c}],"place":[1.0,2.0],"decimals":9}},{{"id":1,"view":{{"standard":"front"}},"kind":"chain","axis":"vertical","origin":{a},"members":[{b}],"place":[0.0,0.0]}},{{"id":2,"view":{{"standard":"front"}},"kind":"ordinate","axis":"vertical","origin":{a},"members":[{a}],"place":[0.0,0.0]}},{{"id":4,"view":{{"standard":"front"}},"kind":"ordinate","axis":"vertical","origin":{a},"members":[{b}],"place":[0.0,0.0]}},{{"id":5,"view":{{"standard":"top"}},"kind":"ordinate","origin":{a},"members":[{c}],"place":[0.0,0.0]}}]}}],"next_id":2}}}}"#
    );
    let text = format!(
        "{}
{drawings}",
        encode(&document).unwrap()
    );

    let loaded = decode_text(&text);
    let shop = &loaded.document.drawings().drawings[0];
    let ids: Vec<u64> = shop.dimension_sets.iter().map(|set| set.id.raw()).collect();

    assert_eq!(ids, [0, 5]);
    assert_eq!(shop.dimension_sets[0].axis, SetAxis::Horizontal);
    assert_eq!(shop.dimension_sets[0].members.len(), 2);
    assert_eq!(shop.dimension_sets[0].decimals, 4);
    assert_eq!(shop.dimension_sets[1].kind, DimensionSetKind::Ordinate);
    assert_eq!(shop.next_annotation, 6);
    assert!(issues_mention(
        &loaded,
        "Which way a set of dimensions of the drawing “Shop” measures was not understood"
    ));
    assert!(issues_mention(
        &loaded,
        "3 points of a set of dimensions of the drawing “Shop” could not be read"
    ));
    assert!(issues_mention(
        &loaded,
        "3 sets of dimensions of the drawing “Shop” could not be read, so they were left out."
    ));
}

pub(super) fn half_sectioned_drawings_of(base: FeatureId) -> Drawings {
    let mut drawings = dimension_set_drawings_of(base);

    if let Some(workshop) = drawings.drawings.first_mut() {
        workshop.sections.push(SectionView {
            letter: 'E',
            parent: StandardView::Front,
            plane: SectionPlane::Yz,
            place: SectionPlace::offset(1.5),
            reversed: false,
            extent: SectionExtent::Half(HalfSection {
                axis: SymmetryAxis::Horizontal,
                through: AxisPlace::At(-2.25),
                cut: CutHalf::Low,
            }),
        });

        if let Some(first) = workshop.sections.first_mut() {
            first.extent = SectionExtent::Half(HalfSection::default());
        }
    }
    drawings
}

pub(super) fn with_half_sections() -> (Document, Transaction) {
    let (document, base, _) = solid_model();
    let change = Transaction::single(
        "Half sections",
        Edit::SetDrawings {
            drawings: Box::new(half_sectioned_drawings_of(base)),
        },
    );
    (document, change)
}

#[test]
fn half_sections_survive_saving_and_the_journal() {
    let (mut document, change) = with_half_sections();

    let undo = document.apply(change.clone()).unwrap();

    let text = encode(&document).unwrap();
    let loaded = decode_text(&text);
    let journaled: format::TransactionRecord =
        through_binary(&serde_json::to_string(&format::transaction_record(&change)).unwrap());
    let undone: format::TransactionRecord =
        through_binary(&serde_json::to_string(&format::transaction_record(&undo)).unwrap());
    let sections = &loaded.document.drawings().drawings[0].sections;
    let extents: Vec<SectionExtent> = sections
        .iter()
        .map(|section| section.extent.clone())
        .collect();

    assert!(
        text.contains(r#""half":{"axis":"vertical","cut":"high"}"#),
        "{text}"
    );
    assert!(
        text.contains(r#""half":{"at":-2.25,"axis":"horizontal","cut":"low"}"#),
        "{text}"
    );
    assert_eq!(text.matches(r#""half""#).count(), 2, "{text}");
    assert_eq!(loaded.issues, Vec::<String>::new());
    assert_eq!(loaded.document, document);
    assert_eq!(
        extents,
        [
            SectionExtent::Half(HalfSection::default()),
            SectionExtent::Full,
            SectionExtent::Half(HalfSection {
                axis: SymmetryAxis::Horizontal,
                through: AxisPlace::At(-2.25),
                cut: CutHalf::Low,
            }),
        ]
    );
    assert_eq!(format::restore_transaction(journaled), Some(change));
    assert_eq!(format::restore_transaction(undone), Some(undo));
}

#[test]
fn sections_saved_before_half_sections_load_as_full_sections() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus");
    let bytes = fs::read(corpus.join("model-1/section-views.caditor")).unwrap();
    let journal = fs::read(corpus.join("journal-1/section-views.journal")).unwrap();

    let loaded = decode(&bytes).unwrap();
    let contents = journal::decode_journal(&journal).unwrap();
    let replayed = journal::replay(contents.base, contents.entries);

    let all_full = |drawings: &Drawings| {
        drawings
            .drawings
            .iter()
            .any(|drawing| !drawing.sections.is_empty())
            && drawings
                .drawings
                .iter()
                .flat_map(|drawing| &drawing.sections)
                .all(|section| section.extent == SectionExtent::Full)
    };

    assert_eq!(loaded.issues, Vec::<String>::new());
    assert!(all_full(loaded.document.drawings()));
    assert_eq!(contents.issues, Vec::<String>::new());
    assert!(all_full(replayed.editor.document().drawings()));
}

#[test]
fn half_sections_that_cannot_be_read_are_repaired_and_reported() {
    let (document, _, _) = solid_model();
    let drawings = r#"{"drawings":{"drawings":[{"id":1,"name":"Shop","size":"a3","orientation":"landscape","projection":"first_angle","views":["front"],"sections":[{"letter":"A","parent":"front","plane":"yz","half":{"axis":"slanted","cut":"middle"}},{"letter":"B","parent":"front","plane":"yz","half":{"axis":"horizontal","cut":"low","at":1e300}},{"letter":"C","parent":"front","plane":"yz","half":7},{"letter":"D","parent":"front","plane":"yz","half":{"axis":"vertical","cut":"low","at":4.5}}]}],"next_id":2}}"#;
    let text = format!("{}\n{drawings}", encode(&document).unwrap());

    let loaded = decode_text(&text);
    let extents: Vec<SectionExtent> = loaded.document.drawings().drawings[0]
        .sections
        .iter()
        .map(|section| section.extent.clone())
        .collect();

    assert_eq!(
        extents,
        [
            SectionExtent::Half(HalfSection::default()),
            SectionExtent::Half(HalfSection {
                axis: SymmetryAxis::Horizontal,
                through: AxisPlace::Centre,
                cut: CutHalf::Low,
            }),
            SectionExtent::Full,
            SectionExtent::Half(HalfSection {
                axis: SymmetryAxis::Vertical,
                through: AxisPlace::At(4.5),
                cut: CutHalf::Low,
            }),
        ]
    );
    assert!(issues_mention(
        &loaded,
        "The symmetry line of half section A\u{2013}A was not understood"
    ));
    assert!(issues_mention(
        &loaded,
        "The half of section A\u{2013}A that is cut was not understood, so it is the right half."
    ));
    assert!(issues_mention(
        &loaded,
        "The symmetry line of half section B\u{2013}B lay too far out"
    ));
    assert!(issues_mention(
        &loaded,
        "The half section of section C\u{2013}C could not be read, so it is a full section."
    ));
    assert_eq!(loaded.issues.len(), 4);
}

pub(super) fn with_stepped_sections() -> (Document, Transaction) {
    let (document, base, _) = solid_model();
    let deeper = document.parse("depth + 1 mm").unwrap();
    let mut drawings = half_sectioned_drawings_of(base);

    if let Some(workshop) = drawings.drawings.first_mut() {
        workshop.sections.push(SectionView {
            letter: 'F',
            parent: StandardView::Front,
            plane: SectionPlane::Yz,
            place: SectionPlace::offset(1.0),
            reversed: false,
            extent: SectionExtent::Stepped(vec![
                SectionStep::new(-1.5, 2.25),
                SectionStep {
                    at: 3.0,
                    offset: deeper,
                },
            ]),
        });
    }

    let change = Transaction::single(
        "Stepped sections",
        Edit::SetDrawings {
            drawings: Box::new(drawings),
        },
    );
    (document, change)
}

#[test]
fn stepped_sections_survive_saving_and_the_journal() {
    let (mut document, change) = with_stepped_sections();

    let undo = document.apply(change.clone()).unwrap();

    let text = encode(&document).unwrap();
    let loaded = decode_text(&text);
    let journaled: format::TransactionRecord =
        through_binary(&serde_json::to_string(&format::transaction_record(&change)).unwrap());
    let undone: format::TransactionRecord =
        through_binary(&serde_json::to_string(&format::transaction_record(&undo)).unwrap());
    let stepped = loaded.document.drawings().drawings[0].section('F').unwrap();

    assert!(
        text.contains(
            r#""steps":[{"at":-1.5,"offset":{"offset":2.25}},{"at":3.0,"offset":{"expression":"$0 + 1 mm"}}]"#
        ),
        "{text}"
    );
    assert_eq!(text.matches(r#""steps""#).count(), 1, "{text}");
    assert_eq!(loaded.issues, Vec::<String>::new());
    assert_eq!(loaded.document, document);
    assert_eq!(stepped.extent.steps().len(), 2);
    assert_eq!(format::restore_transaction(journaled), Some(change));
    assert_eq!(format::restore_transaction(undone), Some(undo));
}

#[test]
fn sections_saved_before_stepped_sections_read_as_they_were() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus");
    let bytes = fs::read(corpus.join("model-1/half-sections.caditor")).unwrap();
    let journal = fs::read(corpus.join("journal-1/half-sections.journal")).unwrap();

    let loaded = decode(&bytes).unwrap();
    let contents = journal::decode_journal(&journal).unwrap();
    let replayed = journal::replay(contents.base, contents.entries);

    let unstepped = |drawings: &Drawings| {
        let sections: Vec<&SectionView> = drawings
            .drawings
            .iter()
            .flat_map(|drawing| &drawing.sections)
            .collect();

        sections
            .iter()
            .any(|section| section.extent.half().is_some())
            && sections
                .iter()
                .all(|section| section.extent.steps().is_empty())
    };

    assert_eq!(loaded.issues, Vec::<String>::new());
    assert!(unstepped(loaded.document.drawings()));
    assert_eq!(contents.issues, Vec::<String>::new());
    assert!(unstepped(replayed.editor.document().drawings()));
}

#[test]
fn stepped_sections_that_cannot_be_read_are_repaired_and_reported() {
    let (document, _, _) = solid_model();
    let drawings = r#"{"drawings":{"drawings":[{"id":1,"name":"Shop","size":"a3","orientation":"landscape","projection":"first_angle","views":["front"],"sections":[{"letter":"A","parent":"front","plane":"yz","steps":[{"at":1.0,"offset":{"offset":2.0}},{"at":0.5,"offset":{"offset":3.0}},{"at":4.0,"offset":{"expression":"$9 + 1 mm"}},{"at":5.0,"offset":"centre"},{"at":6.0,"offset":{"offset":7.5}}]},{"letter":"B","parent":"front","plane":"yz","steps":[7,{"at":1e300,"offset":{"offset":1.0}}]},{"letter":"C","parent":"front","plane":"yz","half":{"axis":"vertical","cut":"low"},"steps":[{"at":1.0,"offset":{"offset":2.0}}]}]}],"next_id":2}}"#;
    let text = format!("{}\n{drawings}", encode(&document).unwrap());

    let loaded = decode_text(&text);
    let extents: Vec<SectionExtent> = loaded.document.drawings().drawings[0]
        .sections
        .iter()
        .map(|section| section.extent.clone())
        .collect();

    assert_eq!(
        extents,
        [
            SectionExtent::Stepped(vec![SectionStep::new(1.0, 2.0), SectionStep::new(6.0, 7.5)]),
            SectionExtent::Full,
            SectionExtent::Half(HalfSection {
                cut: CutHalf::Low,
                ..HalfSection::default()
            }),
        ]
    );
    assert!(issues_mention(
        &loaded,
        "3 steps of section A\u{2013}A could not be read or did not lie past the one before"
    ));
    assert!(issues_mention(
        &loaded,
        "2 steps of section B\u{2013}B could not be read"
    ));
    assert!(issues_mention(
        &loaded,
        "Section B\u{2013}B has no step left, so it is a full section."
    ));
    assert!(issues_mention(
        &loaded,
        "Section C\u{2013}C was both a half section and stepped"
    ));
    assert_eq!(loaded.issues.len(), 4);
}

pub(super) fn with_aligned_sections() -> (Document, Transaction) {
    let (document, base, _) = solid_model();
    let spoke = document.parse("depth / 1 mm * 3 deg").unwrap();
    let mut drawings = half_sectioned_drawings_of(base);

    if let Some(workshop) = drawings.drawings.first_mut() {
        workshop.sections.push(SectionView {
            letter: 'G',
            parent: StandardView::Front,
            plane: SectionPlane::Yz,
            place: SectionPlace::Centre,
            reversed: false,
            extent: SectionExtent::Aligned(AlignedSection {
                through: AxisPlace::At(2.5),
                arm: CutHalf::Low,
                turn: ArmTurn::Toward,
                angle: Expression::number(60.0),
            }),
        });
        workshop.sections.push(SectionView {
            letter: 'H',
            parent: StandardView::Front,
            plane: SectionPlane::Yz,
            place: SectionPlace::offset(0.5),
            reversed: true,
            extent: SectionExtent::Aligned(AlignedSection {
                angle: spoke,
                ..AlignedSection::default()
            }),
        });
    }

    let change = Transaction::single(
        "Aligned sections",
        Edit::SetDrawings {
            drawings: Box::new(drawings),
        },
    );
    (document, change)
}

#[test]
fn aligned_sections_survive_saving_and_the_journal() {
    let (mut document, change) = with_aligned_sections();

    let undo = document.apply(change.clone()).unwrap();

    let text = encode(&document).unwrap();
    let loaded = decode_text(&text);
    let journaled: format::TransactionRecord =
        through_binary(&serde_json::to_string(&format::transaction_record(&change)).unwrap());
    let undone: format::TransactionRecord =
        through_binary(&serde_json::to_string(&format::transaction_record(&undo)).unwrap());
    let turned = loaded.document.drawings().drawings[0].section('G').unwrap();

    assert!(
        text.contains(
            r#""aligned":{"angle":{"degrees":60.0},"arm":"low","at":2.5,"turn":"toward"}"#
        ),
        "{text}"
    );
    assert!(
        text.contains(
            r#""aligned":{"angle":{"expression":"$0 / 1 mm * 3 deg"},"arm":"high","turn":"away"}"#
        ),
        "{text}"
    );
    assert_eq!(text.matches(r#""aligned""#).count(), 2, "{text}");
    assert_eq!(loaded.issues, Vec::<String>::new());
    assert_eq!(loaded.document, document);
    assert_eq!(
        turned.extent.aligned().map(|aligned| aligned.turn),
        Some(ArmTurn::Toward)
    );
    assert_eq!(format::restore_transaction(journaled), Some(change));
    assert_eq!(format::restore_transaction(undone), Some(undo));
}

#[test]
fn sections_saved_before_aligned_sections_read_as_they_were() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus");
    let bytes = fs::read(corpus.join("model-1/stepped-sections.caditor")).unwrap();
    let journal = fs::read(corpus.join("journal-1/stepped-sections.journal")).unwrap();

    let loaded = decode(&bytes).unwrap();
    let contents = journal::decode_journal(&journal).unwrap();
    let replayed = journal::replay(contents.base, contents.entries);

    let unaligned = |drawings: &Drawings| {
        let sections: Vec<&SectionView> = drawings
            .drawings
            .iter()
            .flat_map(|drawing| &drawing.sections)
            .collect();

        sections
            .iter()
            .any(|section| !section.extent.steps().is_empty())
            && sections
                .iter()
                .all(|section| section.extent.aligned().is_none())
    };

    assert_eq!(loaded.issues, Vec::<String>::new());
    assert!(unaligned(loaded.document.drawings()));
    assert_eq!(contents.issues, Vec::<String>::new());
    assert!(unaligned(replayed.editor.document().drawings()));
}

#[test]
fn aligned_sections_that_cannot_be_read_are_repaired_and_reported() {
    let (document, _, _) = solid_model();
    let drawings = r#"{"drawings":{"drawings":[{"id":1,"name":"Shop","size":"a3","orientation":"landscape","projection":"first_angle","views":["front"],"sections":[{"letter":"A","parent":"front","plane":"yz","aligned":{"arm":"sideways","turn":"round","angle":{"degrees":200.0},"at":1e300}},{"letter":"B","parent":"front","plane":"yz","aligned":7},{"letter":"C","parent":"front","plane":"yz","half":{"axis":"vertical","cut":"low"},"aligned":{"arm":"low","turn":"away","angle":{"degrees":30.0}}},{"letter":"D","parent":"front","plane":"yz","aligned":{"arm":"low","turn":"toward","angle":{"expression":"$9 * 2 deg"}}}]}],"next_id":2}}"#;
    let text = format!("{}\n{drawings}", encode(&document).unwrap());

    let loaded = decode_text(&text);
    let extents: Vec<SectionExtent> = loaded.document.drawings().drawings[0]
        .sections
        .iter()
        .map(|section| section.extent.clone())
        .collect();

    assert_eq!(
        extents,
        [
            SectionExtent::Aligned(AlignedSection::default()),
            SectionExtent::Full,
            SectionExtent::Half(HalfSection {
                cut: CutHalf::Low,
                ..HalfSection::default()
            }),
            SectionExtent::Aligned(AlignedSection {
                arm: CutHalf::Low,
                turn: ArmTurn::Toward,
                ..AlignedSection::default()
            }),
        ]
    );
    assert!(issues_mention(
        &loaded,
        "The side of the axis aligned section A\u{2013}A turns its second plane on was not understood"
    ));
    assert!(issues_mention(
        &loaded,
        "The way the second plane of aligned section A\u{2013}A turns was not understood"
    ));
    assert!(issues_mention(
        &loaded,
        "The axis of aligned section A\u{2013}A lay too far out"
    ));
    assert!(issues_mention(
        &loaded,
        "The angle of the second plane of aligned section A\u{2013}A could not be read"
    ));
    assert!(issues_mention(
        &loaded,
        "The aligned section of section B\u{2013}B could not be read, so it is a full section."
    ));
    assert!(issues_mention(
        &loaded,
        "Section C\u{2013}C was aligned and also a half or stepped section"
    ));
    assert!(issues_mention(
        &loaded,
        "The angle of the second plane of aligned section D\u{2013}D could not be read"
    ));
    assert_eq!(loaded.issues.len(), 7);
}
