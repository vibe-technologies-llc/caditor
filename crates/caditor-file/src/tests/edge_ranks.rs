use caditor_document::{
    Blend, BlendKind, BodyOperation, ChamferForm, Evaluation, Extrude, ExtrudeExtent,
    FeatureResult, ModelEvaluator, Recompute, SolidFeature,
};
use caditor_kernel::{EdgeId, EdgeReference, Solid};

use super::*;

struct Grooved {
    document: Document,
    groove: FeatureId,
    fillet: FeatureId,
    rim: EdgeReference,
}

fn evaluated(document: &Document) -> Evaluation {
    Recompute::default().run(document, &ModelEvaluator, &CancelToken::never(), &|_, _| {})
}

fn extruded(sketch: FeatureId, height: f64, operation: BodyOperation) -> FeatureKind {
    FeatureKind::Solid(SolidFeature::Extrude(Extrude {
        sketch,
        regions: RegionChoice::All,
        extent: ExtrudeExtent::one_side(Expression::Measure(height, Unit::Millimetre), false),
        operation,
        start: None,
        other_bodies: Vec::new(),
        taper: None,
        wall: None,
        direction: None,
    }))
}

fn rim_at(solid: &Solid, at: Point3) -> EdgeId {
    let found: Vec<EdgeId> = solid
        .edges()
        .filter(|(_, edge)| edge.curve().point(edge.interval().middle()).distance(at) < 1e-6)
        .map(|(id, _)| id)
        .collect();

    assert_eq!(found.len(), 1);
    found[0]
}

fn grooved() -> Grooved {
    let mut document = Document::default();

    let mut transaction = document.transaction("Build");
    let mut outline = Sketch::new(Plane::XY);
    let corners = [(0.0, 0.0), (10.0, 0.0), (10.0, 8.0), (0.0, 8.0)];

    for index in 0..4 {
        let (a, b) = (corners[index], corners[(index + 1) % 4]);

        outline.add_line(Point2::new(a.0, a.1), Point2::new(b.0, b.1));
    }

    let mut across = Sketch::new(
        Plane::from_frame(Point3::new(0.0, 9.0, 0.0), Vector3::NEG_Y, Vector3::X).unwrap(),
    );

    across.add_circle(Point2::new(5.0, 4.0), 1.5);

    let outline = transaction.add_feature("Outline", FeatureKind::from(outline));
    let rod = transaction.add_feature("Rod", FeatureKind::from(across));
    let base = transaction.add_feature("Base", extruded(outline, 4.0, BodyOperation::NewBody));

    let groove =
        transaction.add_feature("Groove", extruded(rod, 10.0, BodyOperation::Remove(base)));

    document.apply(transaction.finish()).unwrap();

    let evaluation = evaluated(&document);
    let solid = evaluation.body(base).unwrap();
    let rim = EdgeReference::capture(solid, rim_at(solid, Point3::new(3.5, 4.0, 4.0))).unwrap();

    let mut transaction = document.transaction("Fillet");

    let fillet = transaction.add_feature(
        "Fillet 1",
        FeatureKind::Blend(Blend {
            kind: BlendKind::Fillet,
            body: base,
            groups: Vec::new(),
            edges: vec![rim],
            size: Expression::Measure(0.5, Unit::Millimetre),
            form: ChamferForm::Equal,
            flipped: false,
            sizing: FilletSizing::Radius,
        }),
    );

    document.apply(transaction.finish()).unwrap();
    Grooved {
        document,
        groove,
        fillet,
        rim,
    }
}

fn filleted_edges(document: &Document, fillet: FeatureId) -> Vec<EdgeReference> {
    match &document.feature(fillet).unwrap().kind {
        FeatureKind::Blend(blend) => blend.edges.clone(),
        other => panic!("{other:?}"),
    }
}

fn without_ranks(line: &str) -> String {
    let mut kept = String::with_capacity(line.len());
    let mut rest = line;

    while let Some(at) = rest.find(",\"rank\":") {
        kept.push_str(&rest[..at]);
        rest = rest[at + ",\"rank\":".len()..].trim_start_matches(|c: char| c.is_ascii_digit());
    }

    kept.push_str(rest);
    kept
}

#[test]
fn a_rim_beside_another_alike_but_for_its_number_is_saved_with_its_rank() {
    let model = grooved();
    let lines = lines_of(&model.document);

    assert!(model.rim.rank().is_some());
    assert!(lines.iter().any(|line| line.contains("\"rank\":")));

    let loaded = decode_lines(&lines);

    assert_eq!(filleted_edges(&loaded.document, model.fillet), [model.rim]);
}

#[test]
fn a_fillet_saved_before_ranks_were_recorded_loads_and_stays_on_its_edge() {
    let model = grooved();
    let older: Vec<String> = lines_of(&model.document)
        .iter()
        .map(|line| without_ranks(line))
        .collect();

    assert!(older.iter().all(|line| !line.contains("rank")));

    let loaded = decode_lines(&older);

    assert!(loaded.issues.is_empty(), "{:?}", loaded.issues);

    let [restored] = filleted_edges(&loaded.document, model.fillet)
        .try_into()
        .unwrap();

    assert_eq!(restored.rank(), None);
    assert_eq!(restored, model.rim.with_rank(None));

    let evaluation = evaluated(&loaded.document);
    let grooved = evaluation
        .feature(model.groove)
        .and_then(|status| status.result.as_deref())
        .and_then(FeatureResult::solid)
        .map(|result| &result.solid)
        .unwrap();
    let rim = rim_at(grooved, Point3::new(3.5, 4.0, 4.0));

    assert_eq!(evaluation.failed_count(), 0);
    assert_eq!(restored.resolve(grooved), Ok(rim));
    assert_eq!(model.rim.resolve(grooved), Ok(rim));
}
